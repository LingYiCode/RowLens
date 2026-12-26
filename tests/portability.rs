//! Exercise filesystem and serialization behavior through the native CLI.
use std::{fs, process::Command};

use tempfile::tempdir;

const CLI: &str = env!("CARGO_BIN_EXE_rowlens");

fn rejects_alias_before_writing(csv: &str, html: &str) {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    let child = Command::new(CLI)
        .args(["demo", "--csv", csv, "--html", html])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(child.status.code(), Some(2));
    assert!(!dir.path().join(csv).exists(), "partial export at {csv}");
    assert!(!dir.path().join(html).exists(), "partial export at {html}");
}

#[test]
fn resolves_parent_directories_before_checking_output_names() {
    rejects_alias_before_writing("核对.csv", "./核对.csv");
    rejects_alias_before_writing("核对.csv", "sub/../核对.csv");
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn rejects_output_names_that_differ_only_in_case() {
    rejects_alias_before_writing("Report.csv", "report.CSV");
}

#[cfg(unix)]
#[test]
fn rejects_named_pipes_without_waiting_for_a_writer() {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let dir = tempdir().unwrap();
    let pipe = dir.path().join("named pipe.csv");
    assert!(
        Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    let mut child = Command::new(CLI)
        .arg("inspect")
        .arg(pipe)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() >= Duration::from_secs(5) {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("inspect blocked while opening a named pipe");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let result = child.wait_with_output().unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("普通文件"));
}

#[test]
fn exports_identically_across_sort_budgets_and_line_endings() {
    use std::fmt::Write;

    // Put the same key at opposite ends of the file, across a spill boundary
    // with 1 MiB and in a single run with 8 MiB.
    let dir = tempdir().unwrap();
    let root = dir.path();
    let mut original = String::from("编号,值\n05999,重复\n");
    let mut updated = String::from("值,编号\n");
    let padding = "单".repeat(40);
    for i in 0..6000 {
        writeln!(original, "{i:05},{padding}").unwrap();
        let value = if i == 1 { "已核销" } else { &padding };
        writeln!(updated, "{value},{i:05}").unwrap();
    }
    let mut previous = None;
    for (budget, ending) in [("1", "\r\n"), ("8", "\n")] {
        fs::write(root.join("a.csv"), original.replace('\n', ending)).unwrap();
        fs::write(root.join("b.csv"), updated.replace('\n', ending)).unwrap();
        let csv = format!("{budget}.csv");
        let html = format!("{budget}.html");
        let result = Command::new(CLI)
            .current_dir(root)
            .args([
                "compare",
                "a.csv",
                "b.csv",
                "-k",
                "编号",
                "--memory-mib",
                budget,
                "--csv",
                &csv,
                "--html",
                &html,
                "--json",
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let summary: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(summary["conflicts"], 3);
        assert_eq!(summary["unchanged"], 5998);
        assert_eq!(summary["changed"], 1);
        let current = [
            fs::read(root.join(csv)).unwrap(),
            fs::read(root.join(html)).unwrap(),
        ];
        if let Some(baseline) = previous {
            assert!(
                current == baseline,
                "a native export changed with the run layout"
            );
        }
        previous = Some(current);
    }
}
