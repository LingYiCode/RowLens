//! The tests obtain independent file lengths. Production accounting never
//! scans the directory, even when a merge has hundreds of temporary files.
use std::fs;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use reconcile::{ColumnRules, Error, Input, Options, Phase, RuleSet, StorageMonitor};
use tempfile::tempdir;

fn inputs(dir: &Path) -> Options {
    let a = dir.join("a.csv");
    let b = dir.join("b.csv");
    for (name, value) in [(&a, "alpha"), (&b, "beta")] {
        let mut out = BufWriter::new(fs::File::create(name).unwrap());
        writeln!(out, "id,amount").unwrap();
        for n in 0..25_000 {
            writeln!(out, "{n:06},{value}").unwrap();
        }
    }
    let mut opts = Options::new(Input::new(a), Input::new(b), vec!["id".into()]);
    let scratch = dir.join("scratch");
    fs::create_dir(&scratch).unwrap();
    opts.temp_dir = Some(scratch);
    opts.memory_mib = 1;
    opts
}

fn bytes_in(directory: &Path) -> u64 {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| {
            let file = entry.unwrap();
            if file.file_type().unwrap().is_dir() {
                bytes_in(&file.path())
            } else {
                fs::metadata(file.path()).unwrap().len()
            }
        })
        .sum()
}

#[test]
fn accounts_compressed_runs_and_retained_indexes_but_not_separate_exports() {
    let dir = tempdir().unwrap();
    let opts = inputs(dir.path());
    let scratch = opts.temp_dir.as_ref().unwrap();
    let monitor = StorageMonitor::default();
    let mut sorted = 0;
    let cancel = AtomicBool::new(false);
    let profile =
        RuleSet::from_files(&opts.left, &opts.right, &opts.keys, &ColumnRules::default()).unwrap();
    let data = monitor
        .compare_with_profile(&opts, &profile, &cancel, |p| {
            if p.phase == Phase::Merge && p.done == 0 {
                sorted = bytes_in(scratch);
                assert_eq!(sorted, monitor.snapshot().temporary_bytes);
            }
        })
        .unwrap();
    assert_eq!(data.summary.changed, 25_000);
    assert!(sorted > 0);
    let retained = bytes_in(scratch);
    let usage = monitor.snapshot();
    assert_eq!(usage.temporary_bytes, retained);
    assert!(usage.peak_bytes >= retained.max(sorted));
    data.export_csv(&dir.path().join("export.csv"), None, true, &cancel, |_| {})
        .unwrap();
    assert_eq!(monitor.snapshot().temporary_bytes, retained);
    drop(data);
    assert_eq!(monitor.snapshot().temporary_bytes, 0);
    assert_eq!(monitor.snapshot().peak_bytes, usage.peak_bytes);
    assert_eq!(fs::read_dir(scratch).unwrap().count(), 0);
}

#[test]
fn cancelled_and_failed_comparisons_release_storage_and_never_reuse_a_monitor() {
    let root = tempdir().unwrap();
    let opts = inputs(root.path());
    for bad_tail in [false, true] {
        let monitor = StorageMonitor::default();
        assert_eq!(monitor.snapshot().peak_bytes, 0);
        let cancel = AtomicBool::new(false);
        if bad_tail {
            let mut file = fs::OpenOptions::new()
                .append(true)
                .open(&opts.right.path)
                .unwrap();
            file.write_all(b"1,\xff\n").unwrap();
        }
        let result = monitor.compare_with_rules(&opts, &ColumnRules::default(), &cancel, |p| {
            if !bad_tail && p.phase == Phase::ReadRight {
                cancel.store(true, Ordering::Relaxed);
            }
        });
        if bad_tail {
            assert!(matches!(result, Err(Error::Decoding { .. })));
        } else {
            assert!(matches!(result, Err(Error::Cancelled)));
        }
        let usage = monitor.snapshot();
        assert!(usage.peak_bytes > 0);
        assert_eq!(usage.temporary_bytes, 0);
        assert_eq!(
            fs::read_dir(opts.temp_dir.as_ref().unwrap())
                .unwrap()
                .count(),
            0
        );
        let retry =
            monitor
                .clone()
                .compare_with_rules(&opts, &ColumnRules::default(), &cancel, |_| {});
        assert!(matches!(retry, Err(Error::Invalid(_))));
        assert_eq!(monitor.snapshot().peak_bytes, usage.peak_bytes);
    }
}

#[test]
fn simultaneous_claims_cannot_mix_counters_between_jobs() {
    let root = tempdir().unwrap();
    let opts = inputs(root.path());
    let monitor = StorageMonitor::default();
    let barrier = std::sync::Barrier::new(2);
    let run = || {
        barrier.wait();
        monitor.compare_with_rules(
            &opts,
            &ColumnRules::default(),
            &AtomicBool::new(false),
            |_| {},
        )
    };
    let (a, b) = std::thread::scope(|scope| {
        let first = scope.spawn(run);
        let second = run();
        (first.join().unwrap(), second)
    });
    let accepted = match (a, b) {
        (Ok(result), Err(Error::Invalid(_))) | (Err(Error::Invalid(_)), Ok(result)) => result,
        _ => panic!("expected one active job"),
    };
    let bytes = monitor.snapshot().temporary_bytes;
    assert!(bytes > 0);
    assert_eq!(bytes_in(opts.temp_dir.as_ref().unwrap()), bytes);
    let other = StorageMonitor::default();
    let mut same = opts.clone();
    same.right = same.left.clone();
    let unchanged = other
        .compare_with_rules(
            &same,
            &ColumnRules::default(),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
    assert_eq!(unchanged.summary.unchanged, 25_000);
    assert_eq!(other.snapshot().temporary_bytes, 0);
    assert_eq!(monitor.snapshot().temporary_bytes, bytes);
    drop(accepted);
    assert_eq!(monitor.snapshot().temporary_bytes, 0);
}
