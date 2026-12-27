//! No table I/O on GPUI's event thread. Keep only the newest progress event.
use super::{Desk, dialogs::Dialog, icons as i, review::Review, setup::Source};
use gpui::{Context, Window};
use reconcile::{Comparison, Difference, Kind, Options, Progress, StorageMonitor};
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
    SaveRule,
    Compare,
    Fetch,
    Search,
    Export { html: bool, all: bool },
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
            // Defer page I/O until the UI has folded every queued keystroke
            // into the final destination in this range.
            Self::Find { values, backwards } => Ok(Output::Found {
                hits: comparison.find_key(kind, &values)?.unwrap_or(0..0),
                backwards,
            }),
        }
    }
}

pub(super) enum Output {
    Previews(Vec<(usize, Source)>, bool),
    Rule(Box<super::rule_flow::RuleDraft>),
    SavedRule(PathBuf),
    Reformatted(usize, Box<Source>),
    Compared(Arc<Comparison>, Vec<Difference>),
    Page {
        rows: Vec<Difference>,
        kind: Option<Kind>,
        offset: u64,
        index: usize,
        hits: Option<Range<u64>>,
    },
    Found {
        hits: Range<u64>,
        backwards: bool,
    },
    Export(PathBuf),
}

fn shifted_hit(hits: &Range<u64>, base: u64, steps: i64) -> Option<u64> {
    if !hits.contains(&base) {
        return None;
    }
    let offset = i128::from(base - hits.start) + i128::from(steps);
    Some(hits.start + offset.rem_euclid(i128::from(hits.end - hits.start)) as u64)
}

pub(super) struct Job {
    pub(super) mode: TaskType,
    pub(super) storage: Option<StorageMonitor>,
    since: Instant,
    handle: Option<JoinHandle<anyhow::Result<Output>>>,
    stop: Arc<AtomicBool>,
    exit_after_cleanup: bool,
    latest: Arc<Mutex<Option<Progress>>>,
}

impl Job {
    pub(super) fn latest(&self) -> Option<Progress> {
        self.latest.lock().ok().and_then(|state| *state)
    }

    pub(super) fn elapsed(&self) -> Duration {
        self.since.elapsed()
    }

    pub(super) fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub(super) fn long_task(&self) -> bool {
        matches!(
            self.mode,
            TaskType::Compare | TaskType::Export { .. } | TaskType::SaveRule
        )
    }

    /// A read has no work to lose. Only ask when a comparison or write
    /// would be interrupted for the first time.
    fn confirm_before_exit(&self) -> bool {
        self.long_task() && !self.stopping()
    }

    // A local comparison often finishes within one or two frames.
    pub(super) fn show_progress(&self) -> bool {
        self.long_task() && self.elapsed() >= Duration::from_millis(175)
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
                    storage: None,
                    since: Instant::now(),
                    handle: Some(handle),
                    stop,
                    exit_after_cleanup: false,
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

    /// Native close, window close and application quit share this guard.
    /// Let the worker unwind in the background, including after a second
    /// close request while it is deleting temporary files.
    pub(super) fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.native_dialog || self.finishing_exit {
            return false;
        }
        let Some(job) = self.job.as_mut() else {
            if self.review.is_some() || self.sample.is_some() {
                self.finish_exit(None, cx);
                return false;
            }
            return true;
        };
        if !job.confirm_before_exit() {
            job.exit_after_cleanup = true;
            self.cancel(cx);
        } else if !matches!(self.dialog, Some(Dialog::Exit(_))) {
            self.dialog = Some(Dialog::Exit(job.mode));
            self.modal_focus.focus(window, cx);
            cx.notify();
        }
        false
    }

    // Dropping the last comparison removes its on-disk workspace. Keep
    // the window responsive even when it lives on a slow network share.
    fn finish_exit(&mut self, pending: Option<anyhow::Result<Output>>, cx: &mut Context<Self>) {
        self.finishing_exit = true;
        let review = self.review.take().map(|r| (r.comparison, r.rows));
        let sample = self.sample.take();
        let cleanup = cx.background_executor().spawn(async move {
            drop((pending, review, sample));
        });
        cx.spawn(async move |_, cx| {
            cleanup.await;
            cx.update(|cx| cx.quit());
        })
        .detach();
        cx.notify();
    }

    pub(super) fn confirm_exit(&mut self, cx: &mut Context<Self>) {
        if let Some(Dialog::Exit(mode)) = self.dialog
            && let Some(job) = &mut self.job
            && job.mode == mode
        {
            self.dialog = None;
            job.exit_after_cleanup = true;
            self.cancel(cx);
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
        if job.exit_after_cleanup {
            self.finish_exit(Some(result), cx);
            return false;
        }
        // Completion won the race with the prompt. Display the result and
        // invalidate its buttons before they can act on another job.
        if matches!(self.dialog, Some(Dialog::Exit(_))) {
            self.dialog = None;
        }
        if stopped && matches!(job.mode, TaskType::Fetch | TaskType::Search) {
            // Even a completed read can arrive after a newer query, category,
            // row click or jump. Discard the entire result, including errors.
            if let Some(next) = self.pending_navigation.take() {
                self.resume_navigation(next, cx);
                if !self.searching() {
                    self.search = None;
                }
            }
            cx.notify();
            return false;
        }
        let mode = job.mode;
        drop(job);
        let mut search = self.search.take();
        let steps = search.as_mut().map_or(0, |s| std::mem::take(&mut s.steps));
        let mut follow = None;
        match result {
            Ok(Output::SavedRule(path)) => {
                let file = super::rule_flow::filename(&path);
                self.notice(
                    i::CIRCLE_CHECK,
                    format!("已保存规则 {file}"),
                    Some(path),
                    cx,
                );
            }
            Ok(Output::Export(path)) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.notice(i::CIRCLE_CHECK, format!("已导出 {name}"), Some(path), cx);
            }
            _ if stopped => self.notice(i::CIRCLE_CHECK, "已取消，原文件未改动", None, cx),
            Err(error) if reconcile::storage_full(error.as_ref()) => match mode {
                TaskType::Compare => {
                    self.dialog = Some(Dialog::WorkspaceFull);
                    self.check_capacity(cx);
                }
                TaskType::Export { .. } | TaskType::SaveRule => {
                    self.dialog = Some(Dialog::OutputFull(mode));
                }
                _ => self.error("磁盘空间或配额不足，请释放空间后重试。", cx),
            },
            Err(error) => self.retry_error(error, cx),
            Ok(Output::Rule(draft)) => self.dialog = Some(super::dialogs::Dialog::Rule(draft)),
            Ok(Output::Reformatted(side, source)) => self.reformatted(side, *source, cx),
            Ok(Output::Previews(sources, auto)) => {
                if !auto {
                    self.begin_transition();
                }
                self.ready(sources, auto, cx);
            }
            Ok(Output::Compared(comparison, rows)) => {
                if self.guide.step == super::guide::Step::Compare {
                    self.guide.step = super::guide::Step::Difference;
                }
                self.begin_transition();
                self.field_query = super::lookup::Query::new(self.field_query.focus.clone());
                self.review = Some(Review::new(comparison, rows, took));
            }
            Ok(Output::Page {
                rows,
                kind,
                offset,
                mut index,
                hits,
            }) => {
                if let Some(r) = &mut self.review {
                    if steps != 0
                        && let Some(range) = &r.hits
                        && let Some(target) = shifted_hit(range, offset + index as u64, steps)
                    {
                        if (offset..offset + rows.len() as u64).contains(&target) {
                            index = (target - offset) as usize;
                        } else {
                            follow = Some(target);
                        }
                    }
                    // A filter read may finish after the user edits or closes
                    // the query. In that case only the page remains relevant.
                    if follow.is_none() {
                        let accept_hits = r.kind == kind || r.hits.is_some();
                        r.set_page(rows, kind, offset, index);
                        if self.guide.step == super::guide::Step::Price
                            && kind != Some(Kind::Changed)
                        {
                            self.guide.step = super::guide::Step::Difference;
                        }
                        if self.guide.step == super::guide::Step::Difference
                            && kind == Some(Kind::Changed)
                            && !r.rows.is_empty()
                        {
                            r.select(0);
                            self.guide.step = super::guide::Step::Price;
                            r.fields
                                .scroll
                                .scroll_to_item(super::guide::PRICE, gpui::ScrollStrategy::Nearest);
                        }
                        if accept_hits && hits.is_some() {
                            r.hits = hits;
                        }
                    }
                }
            }
            Ok(Output::Found { hits, backwards }) => {
                if let Some(r) = &mut self.review {
                    let base = if backwards {
                        hits.end.saturating_sub(1)
                    } else {
                        hits.start
                    };
                    follow = shifted_hit(&hits, base, steps);
                    r.hits = Some(hits);
                }
            }
        }
        if let Some(target) = follow {
            self.resume_navigation(Navigation::Hit(target), cx);
            if self.searching() {
                self.search = search;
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
        // Bind the current choices to the two previews. The comparison opens
        // the files again, so it must reject drift even after a successful load.
        let profile = match self.current_rule() {
            Ok(rule) => rule,
            Err(error) => return self.error(error.to_string(), cx),
        };
        let mut options = Options::new(
            left.input.clone(),
            right.input.clone(),
            profile.keys().to_vec(),
        );
        options.memory_mib = self.settings.memory_mib;
        options.temp_dir = self.settings.temp_dir.clone();
        let monitor = StorageMonitor::default();
        let worker = monitor.clone();
        self.launch(TaskType::Compare, cx, move |cancel, progress| {
            let answer = worker.compare_with_profile(&options, &profile, cancel, progress)?;
            let first = answer.page(None, 0, PAGE)?;
            Ok(Output::Compared(Arc::new(answer), first))
        });
        if let Some(job) = &mut self.job {
            job.storage = Some(monitor);
        }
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
        self.search = None;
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
        self.resume_navigation(request, cx);
    }

    // A queued request supersedes a stopped worker. Its own accumulated
    // steps remain valid and must not be cleared a second time.
    fn resume_navigation(&mut self, request: Navigation, cx: &mut Context<Self>) {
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
            request.resolve(&comparison, kind, current, stop)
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
    fn only_uninterrupted_comparisons_and_writes_need_confirmation() {
        let mut job = Job {
            storage: None,
            mode: TaskType::Compare,
            since: Instant::now(),
            handle: None,
            stop: Arc::default(),
            exit_after_cleanup: false,
            latest: Arc::default(),
        };
        for mode in [
            TaskType::Compare,
            TaskType::SaveRule,
            TaskType::Export {
                html: false,
                all: true,
            },
        ] {
            job.mode = mode;
            job.stop.store(false, Ordering::Relaxed);
            assert!(job.confirm_before_exit());
            job.stop.store(true, Ordering::Relaxed);
            assert!(!job.confirm_before_exit());
        }
        job.stop.store(false, Ordering::Relaxed);
        for mode in [TaskType::Preview, TaskType::Fetch, TaskType::Search] {
            job.mode = mode;
            assert!(!job.confirm_before_exit());
        }
    }

    #[test]
    fn queued_hits_wrap_inside_the_matching_range_without_overflow() {
        let hits = 99..245;
        assert_eq!(shifted_hit(&hits, 99, 2), Some(101));
        assert_eq!(shifted_hit(&hits, 244, -145), Some(99));
        assert_eq!(shifted_hit(&hits, 99, -1), Some(244));
        assert_eq!(shifted_hit(&hits, 244, 292), Some(244));
        assert_eq!(shifted_hit(&(0..0), 0, 1), None);
        assert_eq!(shifted_hit(&(2..3), 2, i64::MIN), Some(2));
        assert_eq!(shifted_hit(&(0..u64::MAX), u64::MAX - 1, 2), Some(1));
        assert_eq!(shifted_hit(&(5..7), 5, i64::MAX), Some(6));
    }

    #[test]
    fn a_single_range_lookup_can_land_on_other_pages_in_both_directions() {
        use reconcile::Input;
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.csv");
        let b = dir.path().join("b.csv");
        std::fs::write(&a, format!("id,value\n{}", "same,old\n".repeat(231))).unwrap();
        std::fs::write(&b, "id,value\n").unwrap();
        let opts = Options::new(Input::new(a), Input::new(b), vec!["id".into()]);
        let stop = AtomicBool::new(false);
        let result = reconcile::compare(&opts, &stop, |_| {}).unwrap();
        let Output::Found { hits, .. } = (Navigation::Find {
            values: vec!["same".into()],
            backwards: false,
        })
        .resolve(&result, None, 0, &stop)
        .unwrap() else {
            panic!("missing range")
        };
        assert_eq!(hits, 0..231);
        for (base, steps, expected) in [(0, 102, 102), (102, -103, 230), (230, 3, 2)] {
            let target = shifted_hit(&hits, base, steps).unwrap();
            let Output::Page {
                rows,
                offset,
                index,
                ..
            } = Navigation::Hit(target)
                .resolve(&result, None, 0, &stop)
                .unwrap()
            else {
                panic!("missing page")
            };
            assert_eq!(offset + index as u64, expected);
            assert_eq!(rows[index].left.as_ref().unwrap().record, expected + 2);
        }
    }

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
