use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crate::{Phase, Progress, Result, check_cancel};

/// Poll cancellation for every row without flooding a GUI with callbacks.
pub(crate) struct Status<'a> {
    cancel: &'a AtomicBool,
    report: &'a mut dyn FnMut(Progress),
    last: Instant,
    state: Progress,
}

impl<'a> Status<'a> {
    pub(crate) fn new(
        phase: Phase,
        total: u64,
        left_rows: u64,
        right_rows: u64,
        cancel: &'a AtomicBool,
        report: &'a mut dyn FnMut(Progress),
    ) -> Result<Self> {
        let state = Progress {
            phase,
            total,
            done: 0,
            left_rows,
            right_rows,
        };
        check_cancel(cancel)?;
        report(state);
        check_cancel(cancel)?;
        Ok(Self {
            cancel,
            report,
            last: Instant::now(),
            state,
        })
    }

    pub(crate) fn read(&mut self, offset: u64) -> Result<()> {
        match self.state.phase {
            Phase::ReadLeft => self.state.left_rows += 1,
            Phase::ReadRight => self.state.right_rows += 1,
            _ => unreachable!(),
        }
        self.state.done = offset;
        self.tick()
    }

    pub(crate) fn next(&mut self) -> Result<()> {
        self.state.done += 1;
        self.tick()
    }

    fn tick(&mut self) -> Result<()> {
        if self.last.elapsed() >= Duration::from_millis(80) {
            (self.report)(self.state);
            self.last = Instant::now();
        }
        check_cancel(self.cancel)
    }

    pub(crate) fn finish(mut self) -> Result<()> {
        check_cancel(self.cancel)?;
        self.state.done = self.state.total;
        (self.report)(self.state);
        check_cancel(self.cancel)
    }
}
