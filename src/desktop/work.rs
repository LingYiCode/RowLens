//! No table I/O on GPUI's event thread. Keep only the newest progress event.
use super::{Desk, icons as i, review::Review, setup::Source, style::*};
use gpui::{Context, Div, FontWeight, div, prelude::*, px, relative};
use reconcile::{Comparison, Difference, Kind, Options, Phase, Progress};
use std::{
    ops::Range,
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
    Search,
    Export,
}

/// Only one worker and the most recent waiting navigation can hold state.
/// Superseding a seek never blocks the event thread or spawns a second reader.
pub(super) enum Navigation {
    Page {
        target: u64,
        first: bool,
    },
    Filter {
        kind: Option<Kind>,
        query: Option<Vec<String>>,
    },
    Find {
        values: Vec<String>,
        backwards: bool,
    },
    Hit(u64),
}

impl Navigation {
    fn mode(&self) -> TaskType {
        match self {
            Self::Find { .. } | Self::Hit(_) => TaskType::Search,
            _ => TaskType::Fetch,
        }
    }

    fn local_target(&self) -> Option<u64> {
        match self {
            Self::Page { target, .. } | Self::Hit(target) => Some(*target),
            _ => None,
        }
    }

    pub(super) fn resolve(
        self,
        comparison: &Comparison,
        kind: Option<Kind>,
        current: u64,
        visible: Range<u64>,
        stop: &AtomicBool,
    ) -> anyhow::Result<Output> {
        match self {
            Self::Page { target, first } => load_page(comparison, kind, target, first, None, stop),
            Self::Hit(target) => load_page(comparison, kind, target, false, None, stop),
            Self::Filter {
                kind: new_kind,
                query,
            } => {
                let target = comparison
                    .map_position(kind, current, new_kind)?
                    .unwrap_or(0);
                let hits = match query {
                    Some(values) if !stop.load(Ordering::Relaxed) => {
                        Some(comparison.find_key(new_kind, &values)?.unwrap_or(0..0))
                    }
                    _ => None,
                };
                load_page(comparison, new_kind, target, false, hits, stop)
            }
            Self::Find { values, backwards } => {
                let Some(hits) = comparison.find_key(kind, &values)? else {
                    return Ok(Output::NoMatch);
                };
                let target = if backwards { hits.end - 1 } else { hits.start };
                if visible.contains(&target) {
                    return Ok(Output::Located {
                        index: (target - visible.start) as usize,
                        hits,
                    });
                }
                load_page(comparison, kind, target, false, Some(hits), stop)
            }
        }
    }
}

pub(super) enum Output {
    Previews(Vec<(usize, Source)>, bool),
    Compared(Arc<Comparison>, Vec<Difference>),
    Page {
        rows: Vec<Difference>,
        kind: Option<Kind>,
        offset: u64,
        index: usize,
        hits: Option<Range<u64>>,
    },
    Located {
        index: usize,
        hits: Range<u64>,
    },
    NoMatch,
    Export(PathBuf),
}

pub(super) struct Job {
    pub(super) mode: TaskType,
    since: Instant,
    handle: Option<JoinHandle<anyhow::Result<Output>>>,
    stop: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<Progress>>>,
}

impl Job {
    // A local comparison often finishes within one or two frames.
    pub(super) fn show_progress(&self) -> bool {
        matches!(self.mode, TaskType::Compare | TaskType::Export)
            && self.since.elapsed() >= Duration::from_millis(175)
    }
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
        if stopped && matches!(job.mode, TaskType::Fetch | TaskType::Search) {
            // Even a completed read can arrive after a newer query, category,
            // row click or jump. Discard the entire result, including errors.
            if let Some(next) = self.pending_navigation.take() {
                self.navigate(next, cx);
            }
            cx.notify();
            return false;
        }
        let exporting = job.mode == TaskType::Export;
        drop(job);
        match result {
            Ok(Output::Export(path)) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.notice(i::CIRCLE_CHECK, format!("已导出 {name}"), Some(path), cx);
            }
            _ if stopped => self.notice(i::CIRCLE_CHECK, "已取消，原文件未改动", None, cx),
            Err(error) if reconcile::storage_full(error.as_ref()) => {
                let message = if exporting {
                    "导出位置的磁盘空间或配额不足。请释放空间，或将结果保存到其他磁盘。"
                } else {
                    "临时磁盘空间或配额不足。请释放空间，或在设置中将临时文件位置改到其他磁盘。"
                };
                self.error(message, cx);
            }
            Err(error) => self.error(format!("{error:#}"), cx),
            Ok(Output::Previews(sources, auto)) => {
                if !auto {
                    self.begin_transition();
                }
                self.ready(sources, auto, cx);
            }
            Ok(Output::Compared(comparison, rows)) => {
                self.begin_transition();
                self.field_query = super::lookup::Query::new(self.field_query.focus.clone());
                self.review = Some(Review::new(comparison, rows, took));
            }
            Ok(Output::Page {
                rows,
                kind,
                offset,
                index,
                hits,
            }) => {
                if let Some(r) = &mut self.review {
                    // A filter read may finish after the user edits or closes
                    // the query. In that case only the page remains relevant.
                    let accept_hits = r.kind == kind || r.hits.is_some();
                    r.set_page(rows, kind, offset, index);
                    if accept_hits && hits.is_some() {
                        r.hits = hits;
                    }
                }
            }
            Ok(Output::Located { index, hits }) => {
                if let Some(r) = &mut self.review {
                    r.hits = Some(hits);
                    r.select(index);
                }
            }
            Ok(Output::NoMatch) => {
                if let Some(r) = &mut self.review {
                    r.hits = Some(0..0);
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

    pub(super) fn blocking_job(&self) -> bool {
        self.job
            .as_ref()
            .is_some_and(|j| !matches!(j.mode, TaskType::Fetch | TaskType::Search))
    }

    pub(super) fn searching(&self) -> bool {
        self.pending_navigation
            .as_ref()
            .is_some_and(|q| q.mode() == TaskType::Search)
            || self
                .job
                .as_ref()
                .is_some_and(|j| j.mode == TaskType::Search && !j.stop.load(Ordering::Relaxed))
    }

    pub(super) fn cancel_navigation(&mut self) {
        self.pending_navigation = None;
        if let Some(job) = &self.job
            && matches!(job.mode, TaskType::Fetch | TaskType::Search)
        {
            job.stop.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn navigate(&mut self, request: Navigation, cx: &mut Context<Self>) {
        if self.blocking_job() || self.native_dialog {
            return;
        }
        self.cancel_navigation();
        let Some(r) = &mut self.review else {
            return;
        };
        let kind = r.kind;
        let visible = r.offset..r.offset + r.rows.len() as u64;
        if let Some(target) = request.local_target()
            && visible.contains(&target)
        {
            r.select((target - visible.start) as usize);
            cx.notify();
            return;
        }
        if let Navigation::Filter { kind: to, .. } = request
            && to == kind
        {
            cx.notify();
            return;
        }
        if self.job.is_some() {
            self.pending_navigation = Some(request);
            cx.notify();
            return;
        }
        let comparison = r.comparison.clone();
        let current = r.position();
        self.launch(request.mode(), cx, move |stop, _| {
            request.resolve(&comparison, kind, current, visible, stop)
        });
    }

    pub(super) fn fetch(&mut self, target: u64, first: bool, cx: &mut Context<Self>) {
        self.navigate(Navigation::Page { target, first }, cx);
    }

    pub(super) fn filter(&mut self, kind: Option<Kind>, cx: &mut Context<Self>) {
        let query = self
            .review
            .as_ref()
            .filter(|r| r.hits.is_some())
            .and_then(|r| super::lookup::key_parts(&self.query.value, r.comparison.keys.len()));
        self.navigate(Navigation::Filter { kind, query }, cx);
    }

    pub(super) fn progress_view(&self, job: &Job, cx: &mut Context<Self>) -> Div {
        let ui = self.theme;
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
                    .bg(ui.paint(PAPER))
                    .border_1()
                    .border_color(ui.paint(LINE))
                    .p(px(32.))
                    .gap(px(20.))
                    .child(
                        row()
                            .justify_between()
                            .child(ui.title(if stopped { "正在取消" } else { stage }, 21.))
                            .child(
                                ui.text(format!("{:.0}%", fraction * 100.), 20., GREEN)
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                    )
                    .child(
                        div()
                            .h(px(7.))
                            .w_full()
                            .rounded_full()
                            .bg(ui.paint(FAINT))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(ui.paint(GREEN))
                                    .w(relative(fraction)),
                            ),
                    )
                    .child(ui.text(hint, 14., TEXT))
                    .child(
                        row()
                            .justify_between()
                            .mt(px(6.))
                            .child(
                                row()
                                    .gap(px(6.))
                                    .text_color(ui.paint(MUTED))
                                    .child(ui.icon(i::CLOCK3, 15.))
                                    .child(ui.text(elapsed(job.since.elapsed()), 13., MUTED)),
                            )
                            .when(!stopped, |row| {
                                row.child(
                                    ui.button("cancel-progress")
                                        .child("取消")
                                        .child(ui.keycap("Esc"))
                                        .on_click(cx.listener(|app, _, _, cx| app.cancel(cx))),
                                )
                            }),
                    ),
            )
    }
}

fn load_page(
    comparison: &Comparison,
    kind: Option<Kind>,
    target: u64,
    page_start: bool,
    hits: Option<Range<u64>>,
    stop: &AtomicBool,
) -> anyhow::Result<Output> {
    let (offset, rows) = page_containing(target, |start, limit| {
        if stop.load(Ordering::Relaxed) {
            return Err(reconcile::Error::Cancelled.into());
        }
        Ok(comparison.page(kind, start, limit)?)
    })?;
    let index = if page_start {
        0
    } else {
        (target - offset) as usize
    };
    Ok(Output::Page {
        rows,
        kind,
        offset,
        index,
        hits,
    })
}

// Every page starts in a fixed block of at most PAGE records. If wide records
// hit the engine's byte budget first, step through only that block's shorter
// segments until we reach the target. This makes both direct seeks and reverse
// navigation work without accumulating a history proportional to file size.
fn page_containing<T>(
    target: u64,
    mut read: impl FnMut(u64, usize) -> anyhow::Result<Vec<T>>,
) -> anyhow::Result<(u64, Vec<T>)> {
    let block = target - target % PAGE as u64;
    let mut offset = block;
    loop {
        let rows = read(offset, PAGE - (offset - block) as usize)?;
        if rows.is_empty() || target - offset < rows.len() as u64 {
            return Ok((offset, rows));
        }
        offset += rows.len() as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbitrary_seeks_and_previous_pages_respect_short_segments() {
        let page = |n| {
            page_containing(n, |offset, limit| {
                Ok((offset..offset + limit.min(27) as u64).collect())
            })
            .unwrap()
        };
        assert_eq!(page(999_999).0, 999_981);
        assert_eq!(page(999_999).1.len(), 19);
        assert_eq!(page(999_980).0, 999_954);
        assert_eq!(page(1_000_000).0, 1_000_000);
        assert_eq!(page(0).0, 0);
    }
}
