use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use reconcile::{Comparison, Error, Input, Kind, Options, Phase, compare};
use rowlens::report::{MAX_REPORT_BYTES, MAX_REPORT_ROWS, export_html};
use tempfile::tempdir;

fn additions(dir: &Path, count: u64, value: &str) -> Comparison {
    let a = dir.join("a");
    let b = dir.join("b");
    fs::write(&a, "id,value\n").unwrap();
    let mut file = fs::File::create(&b).unwrap();
    writeln!(file, "id,value").unwrap();
    for i in 0..count {
        writeln!(file, "{i},{value}").unwrap();
    }
    drop(file);
    let mut options = Options::new(Input::new(a), Input::new(b), vec!["id".into()]);
    options.temp_dir = Some(dir.to_owned());
    options.memory_mib = 1;
    compare(&options, &AtomicBool::new(false), |_| {}).unwrap()
}

#[test]
fn html_counts_only_rows_that_fit_the_byte_or_row_limit() {
    // Escaping each '<' into a six-byte sequence fills the report budget
    // between page boundaries, before reaching the limit on row count.
    for (count, value) in [(200, "<".repeat(17_000)), (MAX_REPORT_ROWS + 1, "x".into())] {
        let dir = tempdir().unwrap();
        let data = additions(dir.path(), count, &value);
        let file = dir.path().join("preview.html");
        let mut events = Vec::new();
        export_html(&data, &file, None, &AtomicBool::new(false), |event| {
            assert_eq!(event.phase, Phase::Export);
            assert!(event.done <= event.total);
            assert!(!file.exists());
            events.push(event);
        })
        .unwrap();
        let page = fs::read_to_string(file).unwrap();
        let (_, body) = page
            .split_once(r#"<script id="rowlens-data" type="application/json">"#)
            .unwrap();
        let (json, _) = body.split_once("</script>").unwrap();
        assert!(json.len() <= MAX_REPORT_BYTES);
        let report: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(report["truncated"], true);
        assert_eq!(report["total"], count);
        let written = report["rows"].as_array().unwrap().len() as u64;
        assert!(written > 0 && written < count);
        assert!(events.windows(2).all(|p| p[0].done <= p[1].done));
        assert_eq!(events[0].total, count.min(MAX_REPORT_ROWS));
        let last = events.last().unwrap();
        assert_eq!((last.done, last.total), (written, written));
    }
}

#[test]
fn zero_and_nonempty_exports_can_be_cancelled_before_publication() {
    let root = tempdir().unwrap();
    let data = additions(root.path(), 1, "x");
    let dir = tempdir().unwrap();
    for scope in [None, Some(Kind::Changed)] {
        let total = data.summary.count(scope);
        let path = dir.path().join("result.html");
        let stop = AtomicBool::new(false);
        let result = export_html(&data, &path, scope, &stop, |p| {
            if p.done == p.total {
                assert_eq!(p.done, total);
                stop.store(true, Ordering::Relaxed);
            }
        });
        assert!(matches!(
            result.unwrap_err().downcast_ref::<Error>(),
            Some(Error::Cancelled)
        ));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);

        let path = dir.path().join("result.csv");
        let stop = AtomicBool::new(false);
        let result = data.export_csv(&path, scope, true, &stop, |p| {
            if p.done == p.total {
                assert_eq!(p.done, total);
                stop.store(true, Ordering::Relaxed);
            }
        });
        assert!(matches!(result, Err(Error::Cancelled)));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
