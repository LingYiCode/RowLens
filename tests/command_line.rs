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
fn inspect_uses_source_order_and_html_marks_only_missing_projected_cells() {
    let folder = tempdir().unwrap();
    let p = folder.path();
    fs::write(p.join("a"), "id,x,y,z,w,内部\nA,\nB,,2,3,4,left-secret\n").unwrap();
    fs::write(
        p.join("b"),
        "w,key,y,旧版,z,x\n,A,X,right-secret\nW,B,Y,right-secret,Z,,\"多\n行\",\n",
    )
    .unwrap();
    // Inspect is a raw sample. Neither missing fields nor unnamed extras
    // should be padded away before any mapping rules have been supplied.
    let sample = stdout(cli(p, &["inspect", "b"]), 0);
    assert_eq!(
        sample["rows"],
        json!([
            {"record":2,"values":["","A","X","right-secret"]},
            {"record":3,"values":["W","B","Y","right-secret","Z","","多\n行",""]},
        ])
    );
    let result = stdout(
        cli(
            p,
            &[
                "compare",
                "a",
                "b",
                "-k",
                "id",
                "--map",
                "id",
                "key",
                "--ignore-left",
                "内部",
                "--ignore-right",
                "旧版",
                "--json",
                "--html",
                "report.html",
                "--csv",
                "out.csv",
            ],
        ),
        0,
    );
    assert_eq!(result["conflicts"], 4);
    assert!(result.get("rows").is_none());
    let report = report_data(&p.join("report.html"));
    assert_eq!(report["version"], 1);
    assert_eq!(report["truncated"], false);
    let rows = &report["rows"];
    assert_eq!(
        rows[0]["left"],
        json!({"record":2,"values":["A","","","",""],"missing":[2,3,4]})
    );
    assert_eq!(
        rows[1]["right"],
        json!({"record":2,"values":["A","","X","",""],"missing":[1,3]})
    );
    assert!(rows[0]["right"].is_null() && rows[1]["left"].is_null());
    assert_eq!(
        rows[2]["left"],
        json!({"record":3,"values":["B","","2","3","4"]})
    );
    assert_eq!(
        rows[3]["right"],
        json!({"record":3,"values":["B","","Y","Z","W","多\n行",""]})
    );
    assert!(!report.to_string().contains("secret"));
    let csv = fs::read_to_string(p.join("out.csv")).unwrap();
    assert!(!csv.contains("secret"));
    assert!(!csv.contains("缺少字段"));
}

#[test]
fn wide_missing_arrays_cannot_publish_a_partial_record_at_the_html_byte_limit() {
    let folder = tempdir().unwrap();
    let p = folder.path();
    // The header is legal CSV. Its escaped representation leaves room for
    // both placeholder arrays but only one complete list of missing indices.
    let mut header = String::from("id,");
    for i in 1..16_383 {
        header.push_str(&format!("f{i},"));
    }
    header.push_str(&"<".repeat(2_735_000));
    header.push('\n');
    fs::write(p.join("a"), &header).unwrap();
    header.push_str("A\nB\n");
    fs::write(p.join("b"), header).unwrap();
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
                "--html",
                "report.html",
            ],
        ),
        0,
    );
    assert_eq!(result["conflicts"], 2);
    let report = report_data(&p.join("report.html"));
    assert_eq!(report["truncated"], true);
    assert_eq!(report["total"], 2);
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let right = &rows[0]["right"];
    assert_eq!(right["values"][0], "A");
    assert_eq!(right["values"].as_array().unwrap().len(), 16_384);
    assert_eq!(right["missing"], json!((1..16_384).collect::<Vec<_>>()));
}

#[test]
fn progress_is_opt_in_and_preserves_stdout_status_and_exports() {
    let base = tempdir().unwrap();
    let logged = tempdir().unwrap();
    let args = [
        "demo",
        "--json",
        "--fail-on-diff",
        "--temp-dir",
        ".",
        "--csv",
        "private.csv",
        "--html",
        "private.html",
    ];
    let original = cli(base.path(), &args);
    let mut with_progress = args.to_vec();
    with_progress.push("--progress");
    let observed = cli(logged.path(), &with_progress);
    assert!(original.stderr.is_empty());
    assert_eq!(observed.status.code(), Some(1));
    assert_eq!(observed.stdout, original.stdout);
    let log = String::from_utf8(observed.stderr).unwrap();
    for event in [
        "读取原表",
        "读取新表",
        "对齐记录 46/46 次记录访问",
        "原表 22 行  新表 24 行",
        "写入 CSV 14/14 条",
        "写入 HTML 14/14 条",
        "对账完成  临时峰值",
    ] {
        assert!(log.contains(event), "{log}");
    }
    for private in ["\r", "SO-", "白瓷手冲壶", "订单号", "private.", "rowlens-"] {
        assert!(!log.contains(private), "{log}");
    }
    assert_eq!(log.matches("对账完成").count(), 1);
    for name in ["private.csv", "private.html"] {
        assert_eq!(
            fs::read(base.path().join(name)).unwrap(),
            fs::read(logged.path().join(name)).unwrap()
        );
    }
    assert_eq!(fs::read_dir(logged.path()).unwrap().count(), 2);
}

#[test]
fn progress_handles_empty_inputs_and_distinguishes_truncated_html() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("a"), "id\n").unwrap();
    fs::write(dir.join("b"), "id\n").unwrap();
    let args = [
        "compare",
        "a",
        "b",
        "-k",
        "id",
        "--json",
        "--progress",
        "--temp-dir",
        ".",
        "--html",
        "out.html",
        "--csv",
        "out.csv",
    ];
    let empty = cli(dir, &args);
    assert!(empty.status.success());
    let log = String::from_utf8(empty.stderr).unwrap();
    for label in ["对齐记录", "写入 CSV", "写入 HTML"] {
        assert_eq!(log.matches(&format!("{label} 0/0")).count(), 1, "{log}");
    }
    fs::remove_file(dir.join("out.html")).unwrap();
    fs::remove_file(dir.join("out.csv")).unwrap();
    let rows = (0..5001).fold(String::from("id\n"), |mut rows, n| {
        use std::fmt::Write;
        writeln!(&mut rows, "{n}").unwrap();
        rows
    });
    fs::write(dir.join("b"), rows).unwrap();
    let full = cli(dir, &args);
    assert!(full.status.success());
    let log = String::from_utf8(full.stderr).unwrap();
    assert!(log.contains("写入 CSV 5001/5001 条"), "{log}");
    assert!(log.contains("写入 HTML 5000/5000 条"), "{log}");
    assert!(log.contains("共 5001 条，仅收录前 5000 条"), "{log}");
    assert_eq!(report_data(&dir.join("out.html"))["truncated"], true);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 4);
}

#[test]
fn progress_does_not_claim_success_if_input_fails() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("left"), "id\n1\n").unwrap();
    fs::write(dir.join("right"), b"id\n1\n\xff\n").unwrap();
    let result = cli(
        dir,
        &[
            "compare",
            "left",
            "right",
            "-k",
            "id",
            "--progress",
            "--temp-dir",
            ".",
            "--csv",
            "out",
        ],
    );
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    let log = String::from_utf8(result.stderr).unwrap();
    assert!(log.contains("读取新表"), "{log}");
    assert!(!log.contains("对账完成"));
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
}

#[test]
fn closed_stderr_does_not_abort_export_or_skip_cleanup() {
    let dir = tempdir().unwrap();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let result = Command::new(env!("CARGO_BIN_EXE_rowlens"))
        .args([
            "demo",
            "--progress",
            "--json",
            "--temp-dir",
            ".",
            "--csv",
            "out.csv",
        ])
        .current_dir(dir.path())
        .stderr(writer)
        .output()
        .unwrap();
    assert_eq!(stdout(result, 0)["changed"], 6);
    assert!(dir.path().join("out.csv").is_file());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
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
    assert!(document.get("column_scope").is_none());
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

#[test]
fn custom_column_scope_is_identical_in_json_and_html_with_real_csv_names() {
    let dir = tempdir().unwrap();
    let p = dir.path();
    fs::write(
        p.join("a.csv"),
        "\"旧,键\",明细,金额,状态,废弃,跟踪\n001,01,=1,ok,HIDDEN,A\n002,01,8,ok,HIDDEN,B\n",
    )
    .unwrap();
    fs::write(p.join("b.csv"), "刷新;状态;项;</script>金额;-新=键;序号\nHIDDEN;ok;01;+2;001;1\nHIDDEN;ok;01;8;002;2\nHIDDEN;ok;01;9;003;3\n").unwrap();
    let args = [
        "compare",
        "a.csv",
        "b.csv",
        "-k",
        "明细",
        "-k",
        "旧,键",
        "--map",
        "旧,键",
        "-新=键",
        "--map",
        "金额",
        "</script>金额",
        "--map",
        "明细",
        "项",
        "--ignore-left",
        "跟踪",
        "--ignore-left",
        "废弃",
        "--ignore-right",
        "刷新",
        "--ignore-right",
        "序号",
        "--temp-dir",
        ".",
    ];
    let plain = cli(p, &args);
    assert!(plain.status.success());
    let plain = String::from_utf8(plain.stdout).unwrap();
    assert!(plain.contains("比较 4 列") && plain.contains("改名匹配 3 列"));
    let mut args = args.to_vec();
    args.extend([
        "--json",
        "--fail-on-diff",
        "--kind",
        "changed",
        "--csv",
        "result.csv",
        "--html",
        "report.html",
    ]);
    let output = stdout(cli(p, &args), 1);
    let scope = json!({
        "pairs":[
            {"left":"旧,键","right":"-新=键"},
            {"left":"明细","right":"项"},
            {"left":"金额","right":"</script>金额"},
            {"left":"状态","right":"状态"},
        ],
        "ignored_left":["跟踪","废弃"],
        "ignored_right":["刷新","序号"],
        "keys":["明细","旧,键"],
    });
    assert_eq!(output["column_scope"], scope);
    assert_eq!(output["changed"], 1);
    assert_eq!(output["unchanged"], 1);
    assert_eq!(output["added"], 1);
    assert!(output.get("summary").is_none());
    let doc = report_data(&p.join("report.html"));
    assert_eq!(doc["scope"], "Changed");
    assert_eq!(doc["column_scope"], scope);
    assert_eq!(doc["headers"], json!(["旧,键", "明细", "金额", "状态"]));
    assert_eq!(doc["total"], 1);
    assert_eq!(doc["rows"][0]["changed"], json!([2]));
    assert_eq!(
        doc["rows"][0]["right"]["values"],
        json!(["001", "01", "+2", "ok"])
    );
    assert!(!doc.to_string().contains("HIDDEN"));
    let csv = fs::read_to_string(p.join("result.csv")).unwrap();
    assert!(csv.contains("\"原表.旧,键\"") && csv.contains("新表.-新=键"));
    assert!(csv.contains("新表.</script>金额") && csv.contains("'=1") && csv.contains("'+2"));
    assert!(!csv.contains("HIDDEN"));
    assert_eq!(fs::read_dir(p).unwrap().count(), 4);
}

#[test]
fn scoped_comparison_without_differences_still_describes_the_retained_columns() {
    let dir = tempdir().unwrap();
    let p = dir.path();
    fs::write(p.join("a"), "id,stamp\n01,yesterday\n").unwrap();
    fs::write(p.join("b"), "id,stamp\n01,today\n").unwrap();
    let strict = cli(p, &["compare", "a", "b", "-k", "id", "--json"]);
    assert!(strict.status.success());
    let expected = concat!(
        r#"{"left_rows":1,"right_rows":1,"added":0,"removed":0,"#,
        r#""changed":1,"conflicts":0,"unchanged":0}"#,
        "\n",
    );
    assert_eq!(strict.stdout, expected.as_bytes());
    let out = stdout(
        cli(
            p,
            &[
                "compare",
                "a",
                "b",
                "-k",
                "id",
                "--ignore-left",
                "stamp",
                "--ignore-right",
                "stamp",
                "--json",
                "--fail-on-diff",
                "--html",
                "result.html",
                "--csv",
                "changes.csv",
            ],
        ),
        0,
    );
    assert_eq!(out["unchanged"], 1);
    assert_eq!(
        out["column_scope"]["pairs"],
        json!([{"left":"id","right":"id"}])
    );
    assert_eq!(out["column_scope"]["ignored_left"], json!(["stamp"]));
    let doc = report_data(&p.join("result.html"));
    assert_eq!(doc["column_scope"], out["column_scope"]);
    assert_eq!(doc["rows"], json!([]));
    let csv = fs::read_to_string(p.join("changes.csv")).unwrap();
    assert!(csv.contains(r#""原表.id","新表.id""#));
    assert_eq!(csv.lines().count(), 1);
}

#[test]
fn invalid_column_arguments_never_publish_an_export() {
    let dir = tempdir().unwrap();
    let p = dir.path();
    fs::write(p.join("a"), "id,v\n1,x\n").unwrap();
    fs::write(p.join("b"), "id,v\n1,y\n").unwrap();
    for bad in [
        &["--map", "id"][..],
        &["--map", "id", "v"],
        &["--map", "id", "id", "--map", "id", "id"],
        &["--ignore-left", "id", "--ignore-right", "id"],
        &["--ignore-right", "unknown"],
        &["--ignore-left", "v"],
        &["--ignore-right", "v"],
    ] {
        let mut args = vec![
            "compare",
            "a",
            "b",
            "-k",
            "id",
            "--json",
            "--temp-dir",
            ".",
            "--csv",
            "out.csv",
            "--html",
            "out.html",
        ];
        args.extend(bad);
        let result = cli(p, &args);
        assert_eq!(result.status.code(), Some(2), "{bad:?}");
        assert!(result.stdout.is_empty());
        assert_eq!(fs::read_dir(p).unwrap().count(), 2);
    }
}

#[test]
fn escaped_column_metadata_must_fit_the_html_budget_before_publishing() {
    let dir = tempdir().unwrap();
    let p = dir.path();
    // A million '<' characters expand to six million bytes in the script
    // element. The header alone fits, but both names in the pair do not.
    let name = "<".repeat(1_000_000);
    fs::write(p.join("a"), format!("id,{name}\n1,ok\n")).unwrap();
    fs::write(p.join("b"), format!("code,{name}\n1,ok\n")).unwrap();
    let mut args = vec![
        "compare",
        "a",
        "b",
        "-k",
        "id",
        "--map",
        "id",
        "code",
        "--html",
        "out.html",
        "--temp-dir",
        ".",
        "--json",
    ];
    for csv in [false, true] {
        if csv {
            args.extend(["--csv", "out.csv"]);
        }
        let out = cli(p, &args);
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("16 MiB") && err.contains("列范围"), "{err}");
        assert_eq!(fs::read_dir(p).unwrap().count(), 2);
    }
}

#[test]
fn inspect_decodes_only_the_chosen_encoding_and_preserves_physical_size() {
    let dir = tempdir().unwrap();
    for (choice, bytes, text) in [
        ("GBK", b"id\n\xd6\xd0".as_slice(), "中"),
        ("gb18030", b"id\n\x94\x39\xb4\x38", "🌲"),
        ("Big5", b"id\n\xa5\x78", "台"),
        ("utf16le", b"\xff\xfei\0d\0\n\0\x22\x4e", "丢"),
        ("UTF-16BE", b"\0i\0d\0\n\x4e\x22", "丢"),
        ("utf8", "id\n茶".as_bytes(), "茶"),
    ] {
        fs::write(dir.path().join("sample"), bytes).unwrap();
        let sample = stdout(
            cli(dir.path(), &["inspect", "sample", "--encoding", choice]),
            0,
        );
        assert_eq!(sample["bytes"], bytes.len());
        assert_eq!(sample["headers"], json!(["id"]));
        assert_eq!(sample["rows"], json!([{"record":2,"values":[text]}]));
    }
    fs::write(dir.path().join("sample"), b"id\n\xd6\xd0").unwrap();
    for args in [
        &["inspect", "sample"][..],
        &["inspect", "sample", "--encoding", "auto"],
        &["inspect", "sample", "--encoding", "utf-16"],
    ] {
        let output = cli(dir.path(), args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn compare_accepts_per_side_encodings_and_rejects_a_late_error_before_any_export() {
    let root = tempdir().unwrap();
    let directory = root.path();
    fs::write(
        directory.join("a"),
        b"id;line;v;old\n001;01;\xd6\xd0;ignored\n",
    )
    .unwrap();
    let mut right: Vec<_> = "\u{feff}new|v|item|key\r\nomitted|=6|01|001\r\n"
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    let mut args = vec![
        "compare",
        "a",
        "b",
        "-k",
        "id",
        "-k",
        "line",
        "--map",
        "id",
        "key",
        "--map",
        "line",
        "item",
        "--ignore-left",
        "old",
        "--ignore-right",
        "new",
        "--left-encoding",
        "gbk",
        "--right-encoding",
        "utf16be",
        "--json",
        "--csv",
        "out.csv",
        "--html",
        "out.html",
        "--temp-dir",
        ".",
    ];
    let byte = right.len() + 1;
    right.push(0);
    fs::write(directory.join("b"), &right).unwrap();
    let rejected = cli(directory, &args);
    assert_eq!(rejected.status.code(), Some(2));
    assert!(rejected.stdout.is_empty());
    let error = String::from_utf8(rejected.stderr).unwrap();
    for expected in [
        "新表",
        "UTF-16BE",
        "第 3 条记录",
        &format!("第 {byte} 字节"),
    ] {
        assert!(error.contains(expected), "{error}");
    }
    assert_eq!(fs::read_dir(directory).unwrap().count(), 2);
    right.pop();
    fs::write(directory.join("b"), &right).unwrap();
    args.push("--fail-on-diff");
    let result = stdout(cli(directory, &args), 1);
    assert_eq!(result["changed"], 1);
    assert_eq!(result["column_scope"]["keys"], json!(["id", "line"]));
    let report = report_data(&directory.join("out.html"));
    assert_eq!(
        report["rows"][0]["left"]["values"],
        json!(["001", "01", "中"])
    );
    assert_eq!(
        report["rows"][0]["right"]["values"],
        json!(["001", "01", "=6"])
    );
    let csv = fs::read_to_string(directory.join("out.csv")).unwrap();
    assert!(csv.starts_with('\u{feff}') && csv.contains("'=6") && csv.contains("新表.key"));
    assert!(!csv.contains("ignored") && !csv.contains("omitted"));
}

fn rule_status(dir: &Path, args: &[&str]) -> String {
    let result = cli(dir, args);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(text.contains("仅核对表头和规则，未检查数据记录"));
    text
}

#[test]
fn saved_rules_preserve_formats_key_order_and_all_export_bytes() {
    let folder = tempdir().unwrap();
    let dir = folder.path();
    fs::write(
        dir.join("原始.csv"),
        b"old;line;id;v\nsecret;02;001;\xd6\xd0\n",
    )
    .unwrap();
    let right: Vec<_> = "\u{feff}key|v|new|item\r\n001|=5|omitted|02\r\n"
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    fs::write(dir.join("新表.txt"), right).unwrap();
    let inputs = ["原始.csv", "新表.txt"];
    let flags = [
        "-k",
        "id",
        "-k",
        "line",
        "--map",
        "id",
        "key",
        "--map",
        "line",
        "item",
        "--ignore-left",
        "old",
        "--ignore-right",
        "new",
        "--left-encoding",
        "GBK",
        "--right-encoding",
        "utf16be",
        "--left-delimiter",
        "semicolon",
        "--right-delimiter",
        "pipe",
    ];
    let mut save = vec!["rules", "save"];
    save.extend(inputs);
    save.extend(flags);
    save.extend(["--out", "月结.rowlens.json"]);
    let status = rule_status(dir, &save);
    assert!(!status.contains("两侧列名相同"));
    let path = dir.join("月结.rowlens.json");
    let bytes = fs::read(&path).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!({
            "version":1,
            "left":{"encoding":"gb18030","delimiter":"semicolon","headers":["old","line","id","v"]},
            "right":{"encoding":"utf-16be","delimiter":"pipe","headers":["key","v","new","item"]},
            "keys":["id","line"],
            "mappings":[{"left":"id","right":"key"},{"left":"line","right":"item"}],
            "ignored_left":["old"],"ignored_right":["new"]
        })
    );
    let rejected = cli(dir, &save);
    assert_eq!(rejected.status.code(), Some(2));
    assert!(
        String::from_utf8(rejected.stderr)
            .unwrap()
            .contains("不会覆盖")
    );
    assert_eq!(bytes, fs::read(path).unwrap());

    let saved = ["--rules", "月结.rowlens.json"];
    let mut check = vec!["rules", "check"];
    check.extend(inputs);
    check.extend(saved);
    assert!(rule_status(dir, &check).contains("规则与表头匹配"));
    let compare = |settings: &[&str], csv: &str, html: &str| {
        let mut args = vec!["compare"];
        args.extend(inputs);
        args.extend_from_slice(settings);
        args.extend([
            "--json",
            "--memory-mib",
            "1",
            "--temp-dir",
            ".",
            "--csv",
            csv,
            "--html",
            html,
            "--fail-on-diff",
            "--kind",
            "changed",
        ]);
        let result = cli(dir, &args);
        assert_eq!(
            result.status.code(),
            Some(1),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        (
            result.stdout,
            fs::read(dir.join(csv)).unwrap(),
            fs::read(dir.join(html)).unwrap(),
        )
    };
    let manual = compare(&flags, "manual.csv", "manual.html");
    let profile = compare(&saved, "saved.csv", "saved.html");
    assert_eq!(manual.0, profile.0);
    assert!(manual.1 == profile.1);
    assert!(manual.2 == profile.2);
    let report = report_data(&dir.join("saved.html"));
    assert_eq!(report["keys"], json!(["id", "line"]));
    assert_eq!(
        report["rows"][0]["left"]["values"],
        json!(["02", "001", "中"])
    );
    assert_eq!(
        report["rows"][0]["right"]["values"],
        json!(["02", "001", "=5"])
    );
    assert_eq!(fs::read_dir(dir).unwrap().count(), 7);
}

#[test]
fn rules_never_mix_with_manual_choices_even_if_they_repeat_defaults() {
    let folder = tempdir().unwrap();
    let dir = folder.path();
    fs::write(dir.join("a"), "id,v\n001,1\n").unwrap();
    rule_status(
        dir,
        &["rules", "save", "a", "a", "-k", "id", "--out", "rules.json"],
    );
    for option in [
        &["-k", "id"][..],
        &["--map", "id", "id"],
        &["--ignore-left", "v"],
        &["--ignore-right", "v"],
        &["--left-encoding", "utf-8"],
        &["--right-encoding", "utf-8"],
        &["--left-delimiter", "auto"],
        &["--right-delimiter", "auto"],
    ] {
        let mut args = vec![
            "compare",
            "a",
            "a",
            "--rules",
            "rules.json",
            "--json",
            "--csv",
            "x.csv",
        ];
        args.extend_from_slice(option);
        let result = cli(dir, &args);
        assert_eq!(result.status.code(), Some(2), "{option:?}");
        assert!(result.stdout.is_empty());
        assert!(
            String::from_utf8(result.stderr)
                .unwrap()
                .contains("--rules")
        );
    }
    assert_eq!(cli(dir, &["compare", "a", "a"]).status.code(), Some(2));
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
}

#[test]
fn check_accepts_reordered_headers_but_compare_rechecks_schema_and_all_rows() {
    let folder = tempdir().unwrap();
    let dir = folder.path();
    fs::write(dir.join("a"), "id,v\n001,1\n").unwrap();
    fs::write(dir.join("b"), b"id,v\n001,\xff\n").unwrap();
    let save = rule_status(
        dir,
        &["rules", "save", "a", "b", "-k", "id", "--out", "rules.json"],
    );
    assert!(save.contains("两侧列名相同"));
    fs::write(dir.join("a"), "v,id\n1,001\n").unwrap();
    let check = ["rules", "check", "a", "b", "--rules", "rules.json"];
    assert!(rule_status(dir, &check).contains("核对 A 是原表、B 是新表"));
    let compare = [
        "compare",
        "a",
        "b",
        "--rules",
        "rules.json",
        "--temp-dir",
        ".",
        "--json",
        "--csv",
        "x.csv",
        "--html",
        "x.html",
    ];
    let error = |args: &[&str]| {
        let result = cli(dir, args);
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stdout.is_empty());
        assert_eq!(fs::read_dir(dir).unwrap().count(), 3);
        String::from_utf8(result.stderr).unwrap()
    };
    let failed = error(&compare);
    assert!(
        failed.contains("新表") && failed.contains("第 2 条记录"),
        "{failed}"
    );
    for side in ["a", "b"] {
        fs::write(dir.join(side), "id,v,new\n001,1,sensitive\n").unwrap();
    }
    for args in [&check[..], &compare[..]] {
        let failed = error(args);
        assert!(
            failed.contains("原表新增") && failed.contains("新表新增"),
            "{failed}"
        );
        assert!(!failed.contains("sensitive"));
    }
    fs::write(dir.join("rules.json"), r#"{"version":1,"version":1}"#).unwrap();
    assert!(error(&compare).contains("规则 JSON 无效"));
}

#[test]
fn control_codes_in_headers_are_literal_in_rules_but_escaped_in_diagnostics() {
    let folder = tempdir().unwrap();
    let dir = folder.path();
    let key = "id\r\n\u{1b}[31m\u{202e}列";
    let quoted = format!("\"{key}\",v\r\n001,x\r\n");
    fs::write(dir.join("a"), quoted).unwrap();
    let status = rule_status(
        dir,
        &["rules", "save", "a", "a", "-k", key, "--out", "rules.json"],
    );
    let escaped = r"id\r\n\u{1b}[31m\u{202e}列";
    assert!(status.contains(escaped), "{status:?}");
    let bytes = fs::read(dir.join("rules.json")).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["keys"],
        json!([key])
    );
    assert_eq!(
        stdout(
            cli(
                dir,
                &["compare", "a", "a", "--rules", "rules.json", "--json"]
            ),
            0
        )["unchanged"],
        1
    );
    fs::write(dir.join("b"), "id,v\n").unwrap();
    let result = cli(dir, &["rules", "check", "a", "b", "--rules", "rules.json"]);
    assert_eq!(result.status.code(), Some(2));
    let error = String::from_utf8(result.stderr).unwrap();
    assert_eq!(error.lines().count(), 1);
    assert!(error.contains(escaped), "{error:?}");
}
