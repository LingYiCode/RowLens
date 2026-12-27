//! Optional workspace accounting. Observe successful filesystem writes below
//! buffering and compression, never logical CSV rows or directory listings.

use std::cell::Cell;
use std::io::{self, Write};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use tempfile::{TempDir, TempPath};

use crate::merge::{self, Binding};
use crate::transfer::Transfer;
use crate::{ColumnRules, Comparison, Error, Options, Progress, Result, RuleSet, available_space};

/// Logical file lengths in the comparison workspace. Filesystem allocation,
/// compression, metadata, in-memory buffers and separate exports are excluded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StorageUsage {
    /// Bytes written to this workspace, less successfully deleted runs.
    pub temporary_bytes: u64,
    /// Largest observed sum of retained run, result and index file lengths.
    pub peak_bytes: u64,
    /// A recent volume reading. None if unavailable, stale or still pending.
    pub available_bytes: Option<u64>,
}

#[derive(Debug, Default)]
struct State {
    started: AtomicBool,
    bytes: AtomicU64,
    peak: AtomicU64,
    available: Mutex<Option<(Instant, u64)>>,
}

/// Create a fresh monitor for each comparison. Clones observe the same task
/// and cannot start another one, including after cancellation or failure.
/// The ordinary comparison functions do not start a monitor or a sampler.
#[derive(Clone, Debug, Default)]
pub struct StorageMonitor(Arc<State>);

impl StorageMonitor {
    /// Read the latest counters without performing I/O or waiting for a lock.
    pub fn snapshot(&self) -> StorageUsage {
        let temporary_bytes = self.0.bytes.load(Ordering::Relaxed);
        let available_bytes = self.0.available.try_lock().ok().and_then(|sample| {
            sample.and_then(|(time, bytes)| {
                (time.elapsed() < Duration::from_secs(3)).then_some(bytes)
            })
        });
        StorageUsage {
            temporary_bytes,
            peak_bytes: self.0.peak.load(Ordering::Relaxed).max(temporary_bytes),
            available_bytes,
        }
    }

    /// Equivalent to the standalone compare_with_rules, with observation.
    pub fn compare_with_rules(
        &self,
        options: &Options,
        rules: &ColumnRules,
        cancel: &AtomicBool,
        progress: impl FnMut(Progress),
    ) -> Result<Comparison> {
        self.claim()?;
        merge::compare(
            options,
            Binding::Manual(rules),
            Some(self),
            cancel,
            progress,
        )
    }

    /// Equivalent to the standalone compare_with_profile, with observation.
    pub fn compare_with_profile(
        &self,
        options: &Options,
        profile: &RuleSet,
        cancel: &AtomicBool,
        progress: impl FnMut(Progress),
    ) -> Result<Comparison> {
        self.claim()?;
        merge::compare(
            options,
            Binding::Saved(profile),
            Some(self),
            cancel,
            progress,
        )
    }

    fn claim(&self) -> Result<()> {
        if self.0.started.swap(true, Ordering::Relaxed) {
            return Err(Error::Invalid("每次对账须新建独立的空间监视器".into()));
        }
        Ok(())
    }

    // Dropping the sender ends sampling. Never wait for a blocked network
    // filesystem call when cancelling a task or returning its result.
    pub(crate) fn sample(&self, directory: &Path) -> Option<mpsc::Sender<()>> {
        let directory = directory.to_owned();
        self.sample_with(move || available_space(&directory))
    }

    fn sample_with(
        &self,
        probe: impl Fn() -> io::Result<u64> + Send + 'static,
    ) -> Option<mpsc::Sender<()>> {
        let permit = Permit::acquire()?;
        let state = Arc::downgrade(&self.0);
        let (stop, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("rowlens-space".into())
            .spawn(move || {
                let _permit = permit;
                while matches!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                    let bytes = probe().ok();
                    let Some(state) = state.upgrade() else { break };
                    if !matches!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                        break;
                    }
                    if let Ok(mut last) = state.available.lock() {
                        *last = bytes.map(|n| (Instant::now(), n));
                    }
                    if receiver.recv_timeout(Duration::from_secs(1))
                        != Err(mpsc::RecvTimeoutError::Timeout)
                    {
                        break;
                    }
                }
            })
            .ok()?;
        Some(stop)
    }
}

// Bound optional probes even if several disconnected volumes never respond.
static SAMPLERS: AtomicUsize = AtomicUsize::new(0);
struct Permit;

impl Permit {
    fn acquire() -> Option<Self> {
        SAMPLERS
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 4).then_some(n + 1)
            })
            .ok()
            .map(|_| Self)
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        SAMPLERS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Keep the result and its counters alive together, including while the UI
/// is browsing or exporting a completed comparison.
#[derive(Debug)]
pub(crate) struct Workspace {
    dir: Option<TempDir>,
    monitor: Option<StorageMonitor>,
}

impl Workspace {
    pub(crate) fn new(root: Option<&Path>, monitor: Option<&StorageMonitor>) -> Result<Self> {
        Ok(Self {
            dir: Some(crate::space::workspace(root)?),
            monitor: monitor.cloned(),
        })
    }

    pub(crate) fn path(&self) -> Result<&Path> {
        self.dir
            .as_ref()
            .map(TempDir::path)
            .ok_or_else(|| Error::Invalid("临时工作区已关闭".into()))
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if let Some(dir) = self.dir.take()
            && dir.close().is_ok()
            && let Some(monitor) = &self.monitor
        {
            monitor.0.bytes.store(0, Ordering::Relaxed);
        }
    }
}

// Only the comparison thread owns a run's counter. Its aggregate is shared
// across threads. An unmonitored file allocates no additional state.
struct FileBytes {
    monitor: StorageMonitor,
    written: Cell<u64>,
}

#[derive(Clone)]
pub(crate) struct Charge(Option<Rc<FileBytes>>);

impl Charge {
    pub(crate) fn remove(self, path: TempPath) {
        if let Some(file) = self.0
            && path.close().is_ok()
        {
            file.monitor
                .0
                .bytes
                .fetch_sub(file.written.get(), Ordering::Relaxed);
        }
        // Without a monitor TempPath drops as usual. A failed explicit
        // removal stays charged until the enclosing workspace is removed.
    }
}

pub(crate) struct Measured<W = Transfer> {
    output: W,
    pub(crate) charge: Charge,
}

impl<W> Measured<W> {
    pub(crate) fn new(output: W, monitor: Option<&StorageMonitor>) -> Self {
        let file = monitor.map(|monitor| {
            Rc::new(FileBytes {
                monitor: monitor.clone(),
                written: Cell::new(0),
            })
        });
        Self {
            output,
            charge: Charge(file),
        }
    }
}

impl<W: Write> Write for Measured<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.output.write(bytes)?;
        if let Some(file) = &self.charge.0 {
            file.written.set(file.written.get() + n as u64);
            let state = &file.monitor.0;
            let current = state.bytes.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
            state.peak.fetch_max(current, Ordering::Relaxed);
        }
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_short_writes_and_excludes_failed_transfers() {
        let monitor = StorageMonitor::default();
        let mut target = [0; 3];
        let mut file = Measured::new(&mut target[..], Some(&monitor));
        assert_eq!(file.write(b"123456").unwrap(), 3);
        assert!(file.write_all(b"more").is_err());
        let usage = monitor.snapshot();
        assert_eq!((usage.temporary_bytes, usage.peak_bytes), (3, 3));
    }

    #[test]
    fn stale_or_locked_capacity_is_unknown_without_waiting() {
        let monitor = StorageMonitor::default();
        let mut reading = monitor.0.available.lock().unwrap();
        *reading = Some((Instant::now(), 0));
        assert_eq!(monitor.snapshot().available_bytes, None);
        drop(reading);
        assert_eq!(monitor.snapshot().available_bytes, Some(0));
        *monitor.0.available.lock().unwrap() = Some((Instant::now() - Duration::from_secs(5), 888));
        assert_eq!(monitor.snapshot().available_bytes, None);
    }

    #[test]
    fn a_blocked_space_query_neither_delays_shutdown_nor_publishes_afterwards() {
        let monitor = StorageMonitor::default();
        let (ready, started) = mpsc::channel();
        let (resume, hold) = mpsc::channel();
        let (released, finished) = mpsc::channel::<()>();
        let timeout = Duration::from_secs(5);
        let stop = monitor
            .sample_with(move || {
                let _guard = &released;
                ready.send(()).unwrap();
                hold.recv_timeout(timeout).unwrap();
                Ok(9000)
            })
            .unwrap();

        started.recv_timeout(timeout).unwrap();
        drop(stop);
        assert_eq!(monitor.snapshot().available_bytes, None);
        resume.send(()).unwrap();
        assert_eq!(
            finished.recv_timeout(timeout),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        assert_eq!(monitor.snapshot().available_bytes, None);
    }
}
