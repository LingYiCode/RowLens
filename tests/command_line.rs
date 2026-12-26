//! Cross-platform acceptance tests for the two-file workflow. All inputs are
//! synthetic and all output goes to a fresh folder, including the temp runs.
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};
use tempfile::tempdir;

fn cli(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rowlens"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run the rowlens executable")
}

fn stdout(output: Output, code: i32) -> Value {
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("expected JSON output")
}

fn report_data(path: &Path) -> Value {
    let page = fs::read_to_string(path).unwrap();
    let (_, payload) = page
        .split_once(r#"<script id="rowlens-data" type="application/json">"#)
        .unwrap();
    let (raw, _) = payload.split_once("</script>").unwrap();
    assert!(!raw.contains('<'));
    serde_json::from_str(raw).unwrap()
}

#[test]
fn demo_exports_matching_json_csv_and_html_in_a_unicode_path() {
    let root = tempdir().unwrap();
    let dir = root.path().join("12 月账单");
    fs::create_dir(&dir).unwrap();
    let result = stdout(
        cli(
            &dir,
            &[
                "demo",
                "--json",
                "--csv",
                "核对结果.csv",
                "--html",
                "预览.html",
                "--temp-dir",
                ".",
                "--fail-on-diff",
            ],
        ),
        1,
    );
    assert_eq!(
        result,
        json!({"left_rows":22,"right_rows":24,"added":3,"removed":2,
        "changed":6,"conflicts":3,"unchanged":13})
    );
    let document = report_data(&dir.join("预览.html"));
    assert_eq!(document["version"], 1);
    assert_eq!(document["summary"], result);
    assert_eq!(document["scope"], Value::Null);
    assert_eq!(document["total"], 14);
    assert_eq!(document["rows"].as_array().unwrap().len(), 14);
    assert_eq!(document["rows"][0]["changed"], json!([4, 5, 6]));
    assert_eq!(document["rows"][0]["right"]["values"][2], "白瓷手冲壶");
    assert_eq!(document["keys"], json!(["订单号", "明细编号"]));
    assert_eq!(document["truncated"], false);
    let csv = fs::read_to_string(dir.join("核对结果.csv")).unwrap();
    assert!(csv.starts_with('\u{feff}'));
    assert_eq!(csv.split_terminator("\r\n").count(), 15);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
}

#[test]
fn respects_column_order_text_keys_and_selected_scope() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join("before.tsv"), "sku\t编号\n01\tA\n2\tB\n3\tC\n").unwrap();
    fs::write(dir.join("after.csv"), "编号;sku\r\nC;3\r\nA;1\r\nB2;2\r\n").unwrap();
    let result = stdout(
        cli(
            dir,
            &[
                "compare",
                "before.tsv",
                "after.csv",
                "--key",
                "sku",
                "--json",
                "--kind",
                "changed",
                "--html",
                "review.html",
                "--left-delimiter",
                "tab",
                "--right-delimiter",
                "semicolon",
            ],
        ),
        0,
    );
    assert_eq!(
        result,
        json!({"left_rows":3,"right_rows":3,"added":1,"removed":1,"changed":1,"conflicts":0,"unchanged":1})
    );
    let doc = report_data(&dir.join("review.html"));
    assert_eq!(doc["total"], 1);
    assert_eq!(doc["scope"], "Changed");
    assert_eq!(doc["rows"][0]["right"]["values"], json!(["2", "B2"]));
    assert_eq!(doc["rows"][0]["right"]["record"], 4);
    assert_eq!(doc["rows"][0]["left"]["record"], 3);
    let inspected = stdout(cli(dir, &["inspect", "after.csv", "--rows", "1"]), 0);
    assert_eq!(inspected["headers"], json!(["编号", "sku"]));
    assert_eq!(inspected["rows"].as_array().unwrap().len(), 1);
}

#[test]
fn treats_html_like_source_text_as_data_and_avoids_source_paths() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let malicious = "</script><script>throw 42</script>";
    let left = format!("id,{malicious}\n0001,first\n");
    let right = format!("id,{malicious}\n0001,{malicious}\n");
    fs::write(dir.join("PRIVATE_A.csv"), &left).unwrap();
    fs::write(dir.join("PRIVATE_B.csv"), &right).unwrap();
    let output = cli(
        dir,
        &[
            "compare",
            "PRIVATE_A.csv",
            "PRIVATE_B.csv",
            "-k",
            "id",
            "--html",
            "result.html",
        ],
    );
    assert!(output.status.success());
    let page = fs::read_to_string(dir.join("result.html")).unwrap();
    assert!(!page.contains(malicious));
    assert!(!page.contains("PRIVATE_A.csv"));
    let doc = report_data(&dir.join("result.html"));
    assert_eq!(doc["headers"][1], malicious);
    assert_eq!(doc["rows"][0]["right"]["values"][1], malicious);
    assert_eq!(fs::read_to_string(dir.join("PRIVATE_A.csv")).unwrap(), left);
    assert_eq!(
        fs::read_to_string(dir.join("PRIVATE_B.csv")).unwrap(),
        right
    );
}

#[test]
fn existing_files_are_preserved_and_errors_are_distinct_from_differences() {
    let dir = tempdir().unwrap();
    let p = dir.path();
    fs::write(p.join("keep.html"), "keep this").unwrap();
    let result = cli(p, &["demo", "--csv", "unused.csv", "--html", "keep.html"]);
    assert_eq!(result.status.code(), Some(2));
    assert!(!p.join("unused.csv").exists());
    assert_eq!(
        fs::read_to_string(p.join("keep.html")).unwrap(),
        "keep this"
    );
    fs::write(p.join("one.csv"), "id\n100\n").unwrap();
    let result = stdout(
        cli(
            p,
            &[
                "compare",
                "one.csv",
                "one.csv",
                "-k",
                "id",
                "--json",
                "--fail-on-diff",
            ],
        ),
        0,
    );
    assert_eq!(result["unchanged"], 1);
    let result = cli(
        p,
        &["compare", "one.csv", "one.csv", "-k", "unknown", "--json"],
    );
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
}

#[test]
fn truncates_only_the_html_preview() {
    let dir = tempdir().unwrap();
    let p = dir.path();
    fs::write(p.join("a"), "id,value\n").unwrap();
    let mut text = String::from("id,value\n");
    for n in 0..5003 {
        text.push_str(&format!("{n},item\n"));
    }
    fs::write(p.join("b"), text).unwrap();
    let result = stdout(
        cli(
            p,
            &[
                "compare",
                "a",
                "b",
                "-k",
                "id",
                "--json",
                "--csv",
                "full.csv",
                "--html",
                "review.html",
            ],
        ),
        0,
    );
    assert_eq!(result["added"], 5003);
    let doc = report_data(&p.join("review.html"));
    assert_eq!(doc["total"], 5003);
    assert_eq!(doc["truncated"], true);
    assert_eq!(doc["rows"].as_array().unwrap().len(), 5000);
    assert_eq!(
        fs::read_to_string(p.join("full.csv"))
            .unwrap()
            .lines()
            .count(),
        5004
    );
}
