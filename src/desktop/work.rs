//! No table I/O on GPUI's event thread. Keep only the newest progress event.
use super::{Desk, icons as i, review::Review, setup::Source, style::*};
use gpui::{Context, Div, FontWeight, ScrollStrategy, div, prelude::*, px, relative, rgb};
use reconcile::{Comparison, Difference, Kind, Options, Phase, Progress};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub(super) const PAGE: usize = 100;

#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) enum TaskType {
    Preview,
    Compare,
    Fetch,
    Export,
}

pub(super) enum Output {
    Previews(Vec<(usize, Source)>, bool),
    Compared(Arc<Comparison>, Vec<Difference>),
    Page {
        rows: Vec<Difference>,
        kind: Option<Kind>,
        offset: u64,
        last: bool,
    },
    Export(PathBuf),
}

pub(super) struct Job {
    pub(super) mode: TaskType,
    since: Instant,
    handle: Option<JoinHandle<anyhow::Result<Output>>>,
    stop: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<Progress>>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        // On application close let the engine unwind its tempfiles before exiting.
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Desk {
    pub(super) fn launch(
        &mut self,
        mode: TaskType,
        cx: &mut Context<Self>,
        run: impl FnOnce(&AtomicBool, &mut dyn FnMut(Progress)) -> anyhow::Result<Output>
        + Send
        + 'static,
    ) {
        if self.job.is_some() {
            return;
        }
        self.notice = None;
        self.dialog = None;
        let stop = Arc::new(AtomicBool::new(false));
        let token = stop.clone();
        let latest = Arc::new(Mutex::new(None));
        let slot = latest.clone();
        let task = thread::Builder::new()
            .name("rowlens-worker".into())
            .spawn(move || {
                run(&token, &mut |p| {
                    if let Ok(mut current) = slot.try_lock() {
                        *current = Some(p);
                    }
                })
            });
        match task {
            Err(error) => self.error(error.to_string(), cx),
            Ok(handle) => {
                self.job = Some(Job {
                    mode,
                    since: Instant::now(),
                    handle: Some(handle),
                    stop,
                    latest,
                });
                cx.notify();
                cx.spawn(async move |view, cx| {
                    // No idle timer. Wake only for this job, leaving the UI free
                    // to process window moves, key presses, and cancellation.
                    loop {
                        let keep = view.update(cx, |app, cx| app.poll_job(cx));
                        if !matches!(keep, Ok(true)) {
                            break;
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(40))
                            .await;
                    }
                })
                .detach();
            }
        }
    }

    pub(super) fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &self.job {
            job.stop.store(true, Ordering::Relaxed);
            cx.notify();
        }
    }

    fn poll_job(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(mut job) = self.job.take() else {
            return false;
        };
        if job
            .handle
            .as_ref()
            .is_some_and(|handle| !handle.is_finished())
        {
            self.job = Some(job);
            cx.notify();
            return true;
        }
        let result = job
            .handle
            .take()
            .expect("active worker")
            .join()
            .unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "处理文件时发生意外错误，请检查数据后重试。"
                ))
            });
        let stopped = job.stop.load(Ordering::Relaxed);
        let took = job.since.elapsed();
        drop(job);
        match result {
            Ok(Output::Export(path)) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.notice(format!("已导出 {name}"), Some(path), cx);
            }
            _ if stopped => self.notice("已取消，原文件未改动", None, cx),
            Err(error) => self.error(format!("{error:#}"), cx),
            Ok(Output::Previews(sources, auto)) => self.ready(sources, auto, cx),
            Ok(Output::Compared(comparison, rows)) => {
                self.review = Some(Review::new(comparison, rows, took));
            }
            Ok(Output::Page {
                rows,
                kind,
                offset,
                last,
            }) => {
                if let Some(r) = self.review.as_mut() {
                    r.set_page(rows, kind, offset);
                    if last {
                        r.selected = r.rows.len().saturating_sub(1);
                        r.scroll.scroll_to_item(r.selected, ScrollStrategy::Bottom);
                    }
                }
            }
        }
        cx.notify();
        false
    }

    pub(super) fn compare(&mut self, cx: &mut Context<Self>) {
        if !self.ready_to_compare() {
            return;
        }
        let [Some(left), Some(right)] = &self.sources else {
            return;
        };
        let keys = self.key_names();
        let mut options = Options::new(left.input.clone(), right.input.clone(), keys);
        options.memory_mib = self.settings.memory_mib;
        options.temp_dir = self.settings.temp_dir.clone();
        self.launch(TaskType::Compare, cx, move |cancel, progress| {
            let answer = reconcile::compare(&options, cancel, progress)?;
            let first = answer.page(None, 0, PAGE)?;
            Ok(Output::Compared(Arc::new(answer), first))
        });
    }

    pub(super) fn fetch(
        &mut self,
        kind: Option<Kind>,
        offset: u64,
        last: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = &self.review else { return };
        if self.job.is_some() || (kind == view.kind && view.offset == offset) {
            return;
        }
        let comparison = view.comparison.clone();
        self.launch(TaskType::Fetch, cx, move |_, _| {
            let rows = comparison.page(kind, offset, PAGE)?;
            Ok(Output::Page {
                rows,
                kind,
                offset,
                last,
            })
        });
    }

    pub(super) fn progress_view(&self, job: &Job, cx: &mut Context<Self>) -> Div {
        let exporting = job.mode == TaskType::Export;
        let latest = job.latest.lock().ok().and_then(|l| *l).unwrap_or(Progress {
            phase: if exporting {
                Phase::Export
            } else {
                Phase::ReadLeft
            },
            done: 0,
            total: 0,
            left_rows: 0,
            right_rows: 0,
        });
        let (stage, offset, span) = match latest.phase {
            Phase::ReadLeft => ("正在整理原表", 0., 0.3),
            Phase::ReadRight => ("正在整理新表", 0.3, 0.3),
            Phase::Merge => ("正在比对记录", 0.6, 0.4),
            Phase::Export => ("正在导出", 0., 1.),
        };
        let stopped = job.stop.load(Ordering::Relaxed);
        let fraction: f32 = offset + span * latest.fraction();
        let hint = if exporting {
            format!(
                "已写入 {} / {} 项",
                number(latest.done),
                number(latest.total)
            )
        } else {
            format!(
                "原表 {} 条记录     新表 {} 条记录",
                number(latest.left_rows),
                number(latest.right_rows)
            )
        };
        col()
            .flex_1()
            .w_full()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(
                col()
                    .w_full()
                    .max_w(px(550.))
                    .rounded(px(18.))
                    .bg(rgb(PAPER))
                    .border_1()
                    .border_color(rgb(LINE))
                    .p(px(32.))
                    .gap(px(20.))
                    .child(
                        row()
                            .justify_between()
                            .child(title(if stopped { "正在取消" } else { stage }, 21.))
                            .child(
                                text(format!("{:.0}%", fraction * 100.), 20., GREEN)
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                    )
                    .child(
                        div()
                            .h(px(7.))
                            .w_full()
                            .rounded_full()
                            .bg(rgb(FAINT))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(rgb(GREEN))
                                    .w(relative(fraction)),
                            ),
                    )
                    .child(text(hint, 14., TEXT))
                    .child(
                        row()
                            .justify_between()
                            .mt(px(6.))
                            .child(
                                row()
                                    .gap(px(6.))
                                    .text_color(rgb(MUTED))
                                    .child(icon(i::CLOCK3, 15.))
                                    .child(text(elapsed(job.since.elapsed()), 13., MUTED)),
                            )
                            .when(!stopped, |row| {
                                row.child(
                                    button("cancel-progress")
                                        .child("取消")
                                        .child(keycap("Esc"))
                                        .on_click(cx.listener(|app, _, _, cx| app.cancel(cx))),
                                )
                            }),
                    ),
            )
    }
}
