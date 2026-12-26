use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use reconcile::{
    Comparison, Difference, Error, Input, Kind, Options, Phase, Row, Summary, compare, preview,
};
use tempfile::TempDir;

struct Fixture {
    dir: TempDir,
    opts: Options,
}

impl Fixture {
    fn with_keys(left: impl AsRef<[u8]>, right: impl AsRef<[u8]>, keys: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("旧表.csv");
        let b = dir.path().join("新表.csv");
        fs::write(&a, left).unwrap();
        fs::write(&b, right).unwrap();
        let mut opts = Options::new(
            Input::new(a),
            Input::new(b),
            keys.iter().map(|s| s.to_string()).collect(),
        );
        let workspace = dir.path().join("work");
        fs::create_dir(&workspace).unwrap();
        opts.temp_dir = Some(workspace);
        opts.memory_mib = 1;
        Self { dir, opts }
    }

    fn new(left: impl AsRef<[u8]>, right: impl AsRef<[u8]>) -> Self {
        Self::with_keys(left, right, &["id"])
    }

    fn run(&self) -> Comparison {
        compare(&self.opts, &AtomicBool::new(false), |_| {}).unwrap()
    }

    fn ensure_clean(&self) {
        assert_eq!(
            fs::read_dir(self.opts.temp_dir.as_ref().unwrap())
                .unwrap()
                .count(),
            0
        );
    }

    fn out(&self) -> PathBuf {
        self.dir.path().join("核对结果.csv")
    }
}

fn row(record: u64, values: &[&str]) -> Row {
    Row {
        record,
        values: values.iter().map(|s| s.to_string()).collect(),
    }
}

#[test]
fn disk_space_diagnostics_cover_io_and_csv_errors_without_confusing_memory_limits() {
    use std::io::{Error as IoError, ErrorKind};
    for (kind, full) in [
        (ErrorKind::StorageFull, true),
        (ErrorKind::QuotaExceeded, true),
        (ErrorKind::PermissionDenied, false),
        (ErrorKind::OutOfMemory, false),
    ] {
        let file_error = Error::from(IoError::from(kind));
        let csv_error = Error::from(csv::Error::from(IoError::from(kind)));
        assert_eq!(reconcile::storage_full(&file_error), full);
        assert_eq!(reconcile::storage_full(&csv_error), full);
    }
}

#[test]
fn compares_reordered_columns_and_distinct_composite_keys_as_text() {
    let f = Fixture::with_keys(
        "\u{feff}id,line,value,city\r\n001,2,\"a,b\",宁波\r\n1,2,13,北京\r\n1,23,4,合肥\r\n12,3,5,上海\r\n9,1,4,深圳",
        "city;line;id;value\n厦门;1;4;12\n宁波;2;001;a,b\n杭州;2;1;23\n上海;3;12;5\n合肥;23;1;4\n",
        &["id", "line"],
    );
    let result = f.run();
    assert_eq!(result.headers, ["id", "line", "value", "city"]);
    assert_eq!(
        result.summary,
        Summary {
            left_rows: 5,
            right_rows: 5,
            added: 1,
            removed: 1,
            changed: 1,
            unchanged: 3,
            conflicts: 0
        }
    );
    let changes = result.page(Some(Kind::Changed), 0, 5).unwrap();
    assert_eq!(
        changes,
        vec![Difference {
            kind: Kind::Changed,
            left: Some(row(3, &["1", "2", "13", "北京"])),
            right: Some(row(4, &["1", "2", "23", "杭州"])),
            changed: vec![2, 3],
            issue: String::new(),
        }]
    );
    assert_eq!(
        result.page(Some(Kind::Added), 0, 5).unwrap()[0].right,
        Some(row(2, &["4", "1", "12", "厦门"]))
    );
    assert_eq!(
        result.page(Some(Kind::Removed), 0, 5).unwrap()[0].left,
        Some(row(6, &["9", "1", "4", "深圳"]))
    );
    assert!(result.page(None, u64::MAX, usize::MAX).unwrap().is_empty());
    assert!(result.page(None, 0, 0).unwrap().is_empty());
    drop(result);
    f.ensure_clean();
}

#[test]
fn previews_embedded_newlines_empty_values_and_escaped_quotes() {
    let f = Fixture::new(
        "\u{feff}id\t\"name,;|\"\tvalue\r\n\r\n1\t\"a\r\nb\"\"2\"\t\r\n2\t\t3\r\n3\t\"\"\t4",
        "",
    );
    let p = preview(&f.opts.left, 2).unwrap();
    assert_eq!(p.delimiter, b'\t');
    assert_eq!(p.headers, ["id", "name,;|", "value"]);
    assert_eq!(p.bytes, fs::metadata(&f.opts.left.path).unwrap().len());
    assert_eq!(
        p.rows,
        [row(2, &["1", "a\r\nb\"2", ""]), row(3, &["2", "", "3"])]
    );
    assert!(preview(&f.opts.left, 0).unwrap().rows.is_empty());
}

#[test]
fn handles_escaped_quotes_and_crlf_across_read_buffers() {
    let mut input = "id,value\r\n1,\"".to_string();
    let letters = 256 * 1024 - 1 - input.len();
    input.push_str(&"x".repeat(letters));
    input.push_str("\"\"y\r\nend\"\r\n2,plain\r\n");
    let f = Fixture::new(&input, &input);
    let p = preview(&f.opts.left, 2).unwrap();
    assert_eq!(p.rows.len(), 2);
    assert_eq!(
        p.rows[0].values[1],
        format!("{}\"y\r\nend", "x".repeat(letters))
    );
    assert_eq!(p.rows[1], row(3, &["2", "plain"]));
    assert_eq!(f.run().summary.unchanged, 2);
}

#[test]
fn handles_independent_delimiters_literal_separator_in_header_and_legacy_cr() {
    let mut f = Fixture::new("id;name,x\r1;a\r2;b\r", "name,x|id\rb|2\ra|1\r");
    f.opts.left.delimiter = Some(b';');
    f.opts.right.delimiter = Some(b'|');
    assert_eq!(f.run().summary.unchanged, 2);
    f.opts.left.delimiter = Some(b'"');
    assert!(preview(&f.opts.left, 3).is_err());
}

#[test]
fn isolates_duplicate_blank_and_bad_width_rows_including_valid_peers() {
    let f = Fixture::new(
        "id,v\n1,x\n1,y\n2,z\n3,wrong\n4\n,empty\n5,good\n6,ok\n7,ok\n8,ok",
        "v,id\nx,1\ny,2\nz,2\nwrong,3,EXTRA\n4,4\nempty,\nvalid,5\nok,6\nblank,   \nmore,8\nmore,8",
    );
    let r = f.run();
    let rows = r.page(Some(Kind::Conflict), 0, usize::MAX).unwrap();
    assert_eq!(
        r.summary,
        Summary {
            left_rows: 10,
            right_rows: 11,
            added: 0,
            removed: 1,
            changed: 1,
            conflicts: 16,
            unchanged: 1
        }
    );
    assert_eq!(rows.len(), 16);
    assert!(
        rows.iter()
            .all(|r| (r.left.is_none() ^ r.right.is_none()) && !r.issue.is_empty())
    );
    assert_eq!(
        rows.iter().filter(|r| r.issue.contains("重复键")).count(),
        9
    );
    assert_eq!(
        rows.iter().filter(|r| r.issue.contains("主键为空")).count(),
        3
    );
    assert_eq!(
        rows.iter().filter(|r| r.issue.contains("另一侧")).count(),
        2
    );
    assert!(rows.iter().any(
        |r| r.right == Some(row(5, &["3", "wrong", "EXTRA"])) && r.issue.contains("实际 3 列")
    ));
    assert!(
        rows.iter()
            .any(|r| r.left == Some(row(6, &["4", ""])) && r.issue.contains("实际 1 列"))
    );
}

#[test]
fn rejects_invalid_headers_invalid_utf8_and_ambiguous_quote_framing() {
    for (bad, hint) in [
        (b"".as_slice(), "没有表头"),
        (b"id,id\n1,2", "列名重复"),
        (b"id,   \n1,2", "缺少列名"),
        (b"id,v\n1,\"open", "引号未闭合"),
        (b"id,v\n1,\"a\"x", "引号"),
        (b"id,v\n1,a\"x\"", "引号"),
        (b"id,v\n1,\xff", "UTF-8"),
        (b"id,k\n1,x", "缺少列"),
        (b"id,v,extra\n1,x,l", "请先对齐列名"),
    ] {
        let f = Fixture::new("id,v\n1,ok", bad);
        let e = compare(&f.opts, &AtomicBool::new(false), |_| {}).unwrap_err();
        assert!(e.to_string().contains(hint), "{e}");
        f.ensure_clean();
    }
}

#[test]
fn rejects_empty_missing_or_repeated_keys_and_invalid_memory_budget() {
    let mut f = Fixture::new("id,v\n", "id,v\n");
    for keys in [
        vec![],
        vec!["absent".to_string()],
        vec!["id".to_string(), "id".to_string()],
    ] {
        f.opts.keys = keys;
        assert!(compare(&f.opts, &AtomicBool::new(false), |_| {}).is_err());
        f.ensure_clean();
    }
    f.opts.keys = vec!["id".into()];
    f.opts.memory_mib = 0;
    assert!(compare(&f.opts, &AtomicBool::new(false), |_| {}).is_err());
    f.ensure_clean();
}

#[test]
fn recognizes_header_only_files_and_exports_just_the_schema() {
    let f = Fixture::new("id", "id\n");
    let r = f.run();
    assert_eq!(r.summary, Summary::default());
    assert!(r.page(None, 0, 100).unwrap().is_empty());
    r.export_csv(&f.out(), None, true, &AtomicBool::new(false), |_| {})
        .unwrap();
    let mut reader = csv::Reader::from_path(f.out()).unwrap();
    assert_eq!(reader.headers().unwrap().len(), 8);
    assert_eq!(reader.records().count(), 0);
}

#[test]
fn supports_quoted_empty_single_column_keys_without_ignoring_them() {
    let f = Fixture::new("id\r\n\"\"\r\n01\r\n", "id\r\n1\r\n");
    let result = f.run();
    assert_eq!(result.summary.conflicts, 1);
    assert_eq!(result.summary.added, 1);
    assert_eq!(result.summary.removed, 1);
    assert_eq!(result.summary.unchanged, 0);
}

#[test]
fn finds_empty_and_repeated_keys_but_rejects_invalid_query_width() {
    let f = Fixture::new(
        "id,v\n,one\n ,space\nx,1\nx,2\ny,3",
        "v,id\nmissing\n3,x\n3,y\nadded,z",
    );
    let r = f.run();
    assert!(matches!(r.find_key(None, &[]), Err(Error::Invalid(_))));
    assert!(matches!(
        r.find_key(None, &["x".into(), "".into()]),
        Err(Error::Invalid(_))
    ));
    let find = |kind, text: &str| r.find_key(kind, &[text.to_owned()]).unwrap();
    assert_eq!(find(None, ""), Some(0..2));
    assert_eq!(find(None, " "), Some(2..3));
    assert_eq!(find(Some(Kind::Conflict), "x"), Some(3..6));
    assert_eq!(find(None, "x"), Some(3..6));
    assert_eq!(find(None, "y"), None); // Unchanged rows have no result offset.
    assert_eq!(find(None, "z"), Some(6..7));
    assert_eq!(find(Some(Kind::Added), "z"), Some(0..1));
    assert_eq!(find(Some(Kind::Removed), "x"), None);
    assert_eq!(find(Some(Kind::Conflict), "z"), None);
    let empty_files = Fixture::new("id", "id");
    let empty = empty_files.run();
    assert_eq!(empty.find_key(None, &["x".into()]).unwrap(), None);
}

#[test]
fn maps_the_exact_duplicate_across_category_filters_in_both_directions() {
    let f = Fixture::with_keys(
        "id,line,n\n01,1,old\n02,1,only-left\n04,2,same\n05,1,same\n06,1,other",
        "line,n,id\n1,new,01\n1,only-right,03\n2,same,04\n2,same,04\n1,same,05\n1,different,06",
        &["id", "line"],
    );
    let r = f.run();
    fs::remove_file(&f.opts.left.path).unwrap();
    fs::remove_file(&f.opts.right.path).unwrap();
    let all = r.page(None, 0, 100).unwrap();
    assert_eq!(all.len(), 7);
    let conflict = Some(Kind::Conflict);
    assert_eq!(
        r.find_key(None, &["04".into(), "2".into()]).unwrap(),
        Some(3..6)
    );
    assert_eq!(r.map_position(None, 5, conflict).unwrap(), Some(2));
    assert_eq!(r.map_position(conflict, 2, None).unwrap(), Some(5));
    assert_eq!(
        r.page(conflict, 2, 1).unwrap()[0]
            .right
            .as_ref()
            .unwrap()
            .record,
        5
    );

    for kind in [Kind::Changed, Kind::Added, Kind::Removed, Kind::Conflict] {
        let filter = Some(kind);
        let mut seen = 0;
        for (index, row) in all.iter().enumerate() {
            let index = index as u64;
            assert_eq!(r.map_position(None, index, None).unwrap(), Some(index));
            let expected = (row.kind == kind).then_some(seen);
            assert_eq!(r.map_position(None, index, filter).unwrap(), expected);
            assert_eq!(
                r.map_position(Some(row.kind), 0, filter).unwrap(),
                (row.kind == kind).then_some(0)
            );
            if row.kind == kind {
                assert_eq!(r.map_position(filter, seen, None).unwrap(), Some(index));
                seen += 1;
            }
        }
        assert_eq!(r.map_position(filter, seen, None).unwrap(), None);
    }
    assert_eq!(r.map_position(None, u64::MAX, conflict).unwrap(), None);
}

#[test]
fn finds_leading_key_columns_in_user_order_with_filter_relative_offsets() {
    let f = Fixture::with_keys(
        "行号,金额,订单\n1,旧,1\n2,旧,1\n3,旧,001\n1,旧,北京\n23,旧,1\n3,旧,12\n1,旧,京",
        "订单,行号,金额\n1,1,新\n1,3,新\n北京,1,新\n京,2,新\n1,10,新\n001,4,新",
        &["订单", "行号"],
    );
    let r = f.run();
    fs::remove_file(&f.opts.left.path).unwrap();
    fs::remove_file(&f.opts.right.path).unwrap();
    let find = |kind, text: &[&str]| {
        let values: Vec<_> = text.iter().map(|s| s.to_string()).collect();
        r.find_key(kind, &values).unwrap()
    };
    // Byte length precedes byte order: 1, 12, 001, 京, 北京. The second
    // component likewise orders line 3 before line 10.
    assert_eq!(find(None, &["1"]), Some(0..5));
    assert_eq!(find(None, &["1", "3"]), Some(2..3));
    assert_eq!(find(None, &["1", "10"]), Some(3..4));
    assert_eq!(find(None, &["1", "23"]), Some(4..5));
    assert_eq!(find(None, &["12", "3"]), Some(5..6));
    assert_eq!(find(None, &["001"]), Some(6..8));
    assert_eq!(find(None, &["001", "3"]), Some(6..7));
    assert_eq!(find(None, &["京"]), Some(8..10));
    assert_eq!(find(None, &["北京"]), Some(10..11));
    assert_eq!(find(None, &["北"]), None);
    assert_eq!(find(None, &["1", "01"]), None);
    assert_eq!(find(None, &["1", "001"]), None);
    assert_eq!(find(Some(Kind::Changed), &["北京"]), Some(1..2));
    assert_eq!(find(Some(Kind::Removed), &["1"]), Some(0..2));
    assert_eq!(find(Some(Kind::Added), &["1"]), Some(0..2));
    assert_eq!(find(Some(Kind::Added), &["京", "2"]), Some(3..4));
    let page = r.page(Some(Kind::Added), 3, 1).unwrap();
    assert_eq!(page[0].right, Some(row(5, &["2", "新", "京"])));
}

#[test]
fn finds_groups_split_across_many_sort_runs() {
    use std::fmt::Write;
    let mut right = String::from("line,id\n");
    for line in (0..8).rev() {
        for id in (0..8192).rev() {
            writeln!(right, "{line},{id:04}").unwrap();
        }
    }
    let f = Fixture::with_keys("id,line\n", right, &["id", "line"]);
    let r = f.run();
    assert_eq!(r.summary.added, 65_536);
    for offset in [0, 1, 32_769, 65_535] {
        assert_eq!(
            r.map_position(None, offset, Some(Kind::Added)).unwrap(),
            Some(offset)
        );
        assert_eq!(
            r.map_position(Some(Kind::Added), offset, None).unwrap(),
            Some(offset)
        );
        assert_eq!(
            r.map_position(None, offset, Some(Kind::Removed)).unwrap(),
            None
        );
    }
    for id in [0, 1, 127, 4095, 4096, 4097, 7500, 8191] {
        let key = [format!("{id:04}"), "7".into()];
        let offset = id * 8;
        assert_eq!(
            r.find_key(None, &key[..1]).unwrap(),
            Some(offset..offset + 8)
        );
        assert_eq!(
            r.find_key(Some(Kind::Added), &key).unwrap(),
            Some(offset + 7..offset + 8)
        );
    }
    assert_eq!(r.find_key(None, &["8192".into()]).unwrap(), None);
    drop(r);
    f.ensure_clean();
}

#[test]
fn finds_multiline_key_after_a_wide_column_across_read_buffers() {
    let value = "跨行\n单号".repeat(600);
    let f = Fixture::new(
        "note,id\n",
        format!("id,note\n\"{value}\",{}\n1,a\n", "x".repeat(32_768)),
    );
    let r = f.run();
    assert_eq!(r.find_key(None, &[value]).unwrap(), Some(1..2));
}

fn read_csv(path: &Path) -> Vec<csv::StringRecord> {
    csv::Reader::from_path(path)
        .unwrap()
        .records()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

#[test]
fn exports_safe_and_verbatim_modes_without_touching_inputs() {
    let f = Fixture::new(
        "id,备注,qty\n1,\"=A1+B1\",+5\n2, @sum,-20\n4,\tcmd,0\n",
        "qty,备注,id\n+5,\"一,二\n三\",1\n7,＋1,2\n1,added,3\n",
    );
    let r = f.run();
    let before = fs::read(&f.opts.left.path).unwrap();
    let save =
        |p: &Path, filter, safe| r.export_csv(p, filter, safe, &AtomicBool::new(false), |_| {});
    assert!(save(&f.opts.left.path, None, true).is_err());
    assert_eq!(fs::read(&f.opts.left.path).unwrap(), before);
    save(&f.out(), None, true).unwrap();
    let output = fs::read(f.out()).unwrap();
    assert!(output.starts_with(b"\xef\xbb\xbf"));
    assert!(output.ends_with(b"\r\n"));
    let rows = read_csv(&f.out());
    assert_eq!(rows.len(), 4);
    assert_eq!(&rows[0][7], "'=A1+B1");
    assert_eq!(&rows[0][8], "'+5");
    assert_eq!(&rows[0][10], "一,二\n三");
    assert_eq!(&rows[1][7], "' @sum");
    assert_eq!(&rows[1][8], "'-20");
    assert_eq!(&rows[1][10], "'＋1");
    assert_eq!(&rows[3][7], "'\tcmd");
    assert!(save(&f.out(), Some(Kind::Changed), false).is_err());
    assert_eq!(fs::read(f.out()).unwrap(), output);

    let raw = f.dir.path().join("raw.csv");
    save(&raw, Some(Kind::Changed), false).unwrap();
    let raw = read_csv(&raw);
    assert_eq!(raw.len(), 2);
    assert_eq!(&raw[0][7], "=A1+B1");
    assert_eq!(&raw[1][8], "-20");
}

#[test]
fn reports_progress_and_cancels_cleanly_at_each_phase() {
    let f = Fixture::new("id,v\n1,x\n2,a\n", "id,v\n1,y\n3,b\n");
    for phase in [Phase::ReadLeft, Phase::ReadRight, Phase::Merge] {
        let stop = AtomicBool::new(false);
        let r = compare(&f.opts, &stop, |p| {
            if p.phase == phase {
                stop.store(true, Ordering::Relaxed);
            }
        });
        assert!(matches!(r, Err(Error::Cancelled)));
        f.ensure_clean();
    }
    let mut progress = Vec::new();
    let result = compare(&f.opts, &AtomicBool::new(false), |p| progress.push(p)).unwrap();
    for phase in [Phase::ReadLeft, Phase::ReadRight, Phase::Merge] {
        let events: Vec<_> = progress.iter().filter(|p| p.phase == phase).collect();
        assert_eq!(events[0].done, 0);
        assert_eq!(events.last().unwrap().fraction(), 1.);
        assert!(events.windows(2).all(|p| p[0].done <= p[1].done));
    }
    let stop = AtomicBool::new(false);
    let before = fs::read_dir(f.dir.path()).unwrap().count();
    let attempt = result.export_csv(&f.out(), None, true, &stop, |p| {
        assert_eq!(p.phase, Phase::Export);
        if p.done > 0 {
            stop.store(true, Ordering::Relaxed);
        }
    });
    assert!(matches!(attempt, Err(Error::Cancelled)));
    assert!(!f.out().exists());
    assert_eq!(before, fs::read_dir(f.dir.path()).unwrap().count());
    drop(result);
    f.ensure_clean();
}

#[test]
fn source_changes_mid_run_are_detected() {
    let f = Fixture::new("id,v\n1,a\n", "id,v\n1,a\n");
    let result = compare(&f.opts, &AtomicBool::new(false), |p| {
        if p.phase == Phase::ReadRight && p.done == 0 {
            fs::write(&f.opts.left.path, "id,v\n1,changed").unwrap();
        }
    });
    assert!(result.unwrap_err().to_string().contains("发生变化"));
    f.ensure_clean();
}

#[test]
fn pages_independently_from_multiple_threads_after_sources_disappear() {
    let f = Fixture::new("id,v\n1,a\n3,d\n", "id,v\n1,b\n2,c\n");
    let result = Arc::new(f.run());
    fs::remove_file(&f.opts.left.path).unwrap();
    fs::remove_file(&f.opts.right.path).unwrap();
    let handles: Vec<_> = [Kind::Added, Kind::Removed, Kind::Changed]
        .into_iter()
        .map(|kind| {
            let result = result.clone();
            std::thread::spawn(move || {
                let rows = result.page(Some(kind), 0, 10).unwrap();
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].kind, kind);
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    drop(result);
    f.ensure_clean();
}

#[cfg(unix)]
#[test]
fn scratch_data_is_not_world_readable() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new("id,v\n1,x\n", "id,v\n1,y\n");
    let result = f.run();
    let dir = fs::read_dir(f.opts.temp_dir.as_ref().unwrap())
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    for entry in fs::read_dir(dir.path()).unwrap() {
        assert_eq!(
            entry.unwrap().metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    drop(result);
    f.ensure_clean();
}

#[test]
fn removes_spilled_runs_after_malformed_input() {
    let f = Fixture::new(
        format!("id,v\n{}", "1,foo\n".repeat(40_000)),
        "id,v\n1,\"unclosed",
    );
    let result = compare(&f.opts, &AtomicBool::new(false), |p| {
        if p.phase == Phase::ReadRight {
            let dir = fs::read_dir(f.opts.temp_dir.as_ref().unwrap())
                .unwrap()
                .next()
                .unwrap()
                .unwrap();
            assert!(fs::read_dir(dir.path()).unwrap().count() > 0);
        }
    });
    assert!(result.unwrap_err().to_string().contains("引号未闭合"));
    f.ensure_clean();
}

#[test]
fn cancellation_after_spilling_and_failed_export_do_not_leave_partial_files() {
    let f = Fixture::new(format!("id,v\n{}", "1,foo\n".repeat(28_000)), "id,v\n1,x\n");
    let stop = AtomicBool::new(false);
    let result = compare(&f.opts, &stop, |p| {
        if p.phase == Phase::Merge {
            stop.store(true, Ordering::Relaxed)
        }
    });
    assert!(matches!(result, Err(Error::Cancelled)));
    f.ensure_clean();
    let result = f.run();
    assert_eq!(result.summary.conflicts, 28_001);
    assert_eq!(
        result.find_key(None, &["1".into()]).unwrap(),
        Some(0..28_001)
    );
    assert_eq!(
        result.page(None, 28_000, 1).unwrap()[0].right,
        Some(row(2, &["1", "x"]))
    );
    let initial = fs::read_dir(f.dir.path()).unwrap().count();
    let export = result.export_csv(&f.out(), None, true, &AtomicBool::new(false), |p| {
        if p.done == 0 {
            fs::write(f.out(), b"do not clobber").unwrap();
        }
    });
    assert!(export.is_err());
    assert_eq!(fs::read(f.out()).unwrap(), b"do not clobber");
    assert_eq!(fs::read_dir(f.dir.path()).unwrap().count(), initial + 1);
    drop(result);
    f.ensure_clean();
}

#[test]
fn wide_fields_with_multiple_runs_are_exact_and_pages_are_bounded() {
    let wide = "a".repeat(2_100_000);
    let text = format!(
        "id,v\n{}",
        (0..9).map(|i| format!("{i},{wide}\n")).collect::<String>()
    );
    let f = Fixture::new("id,v", text);
    let result = f.run();
    assert_eq!(result.summary.added, 9);
    assert_eq!(result.find_key(None, &["8".into()]).unwrap(), Some(8..9));
    let first = result.page(None, 0, usize::MAX).unwrap();
    assert!(!first.is_empty() && first.len() < 9);
    let rest = result.page(None, first.len() as u64, 9).unwrap();
    assert_eq!(first.len() + rest.len(), 9);
    assert_eq!(rest.last().unwrap().right.as_ref().unwrap().values[1], wide);
}

#[test]
fn limits_record_size_and_column_count() {
    for data in [
        format!("id,v\n1,{}", "x".repeat(4 << 20)),
        format!("id,v\n{}", ",".repeat(16384)),
    ] {
        let f = Fixture::new(data, "id,v\n");
        assert!(preview(&f.opts.left, 3).is_err());
        assert!(compare(&f.opts, &AtomicBool::new(false), |_| {}).is_err());
        f.ensure_clean();
    }
}

#[test]
fn ordered_reversed_and_shuffled_runs_preserve_both_source_positions() {
    use std::fmt::Write;

    const N: usize = 3600;
    let text = "茶".repeat(92); // Multiple runs per input at the 1 MiB test budget.
    for (interleaved, descending) in [(true, false), (false, true), (false, false)] {
        let mut left = String::from("订单,行号,值\n");
        let mut right = String::from("值,行号,订单\n");
        // Index directly by the known numeric key, independent of the external sort.
        let mut expected = vec![(None, None); if interleaved { N * 2 } else { N }];
        for i in 0..N {
            let (l, r) = if interleaved {
                (i * 2, i * 2 + 1)
            } else if descending {
                (N - 1 - i, N - 1 - i)
            } else {
                (i, i * 797 % N)
            };
            writeln!(left, "{:05},{},原{text}", l / 4, l % 4).unwrap();
            writeln!(right, "新{text},{},{:05}", r % 4, r / 4).unwrap();
            expected[l].0 = Some(i as u64 + 2);
            expected[r].1 = Some(i as u64 + 2);
        }
        let f = Fixture::with_keys(left, right, &["订单", "行号"]);
        let c = f.run();
        assert_eq!(c.summary.total_differences(), expected.len() as u64);
        let mut offset = 0;
        while offset < expected.len() {
            let page = c.page(None, offset as u64, 256).unwrap();
            assert!(!page.is_empty());
            for diff in page {
                let (l, r) = expected[offset];
                assert_eq!(diff.left.map(|row| row.record), l);
                assert_eq!(diff.right.map(|row| row.record), r);
                let kind = match (l, r) {
                    (Some(_), Some(_)) => Kind::Changed,
                    (Some(_), None) => Kind::Removed,
                    (None, Some(_)) => Kind::Added,
                    _ => unreachable!(),
                };
                assert_eq!(diff.kind, kind);
                offset += 1;
            }
        }
        for id in [0, 257, 888] {
            let key = [format!("{id:05}"), "2".to_string()];
            assert_eq!(
                c.find_key(None, &key[..1]).unwrap(),
                Some(id * 4..id * 4 + 4)
            );
            assert_eq!(
                c.find_key(None, &key).unwrap(),
                Some(id * 4 + 2..id * 4 + 3)
            );
        }
        drop(c);
        f.ensure_clean();
    }
}

#[test]
fn duplicate_composite_key_spans_ordered_files_with_blank_and_bad_width_neighbors() {
    let duplicates = format!("001,2,{}\n", "a".repeat(300)).repeat(4200);
    let f = Fixture::with_keys(
        format!("订单,行号,值\n,0,x\n{duplicates}002,2\n003,2,z\n"),
        "值,行号,订单\ny,0,\nq,2,001\nv,2,002\nz,2,003\n",
        &["订单", "行号"],
    );
    let c = f.run();
    assert_eq!(c.summary.conflicts, 4205);
    assert_eq!(c.summary.unchanged, 1);
    let kind = Some(Kind::Conflict);
    assert_eq!(c.find_key(kind, &[String::new()]).unwrap(), Some(0..2));
    assert_eq!(
        c.find_key(kind, &["001".into(), "2".into()]).unwrap(),
        Some(2..4203)
    );
    assert_eq!(c.find_key(kind, &["002".into()]).unwrap(), Some(4203..4205));
    for offset in [2, 2100, 2500, 4201] {
        let row = c.page(kind, offset, 1).unwrap().pop().unwrap();
        assert_eq!(row.left.unwrap().record, offset + 1);
    }
    let peer = c.page(kind, 4202, 1).unwrap().pop().unwrap();
    assert_eq!(peer.right.unwrap().record, 3);
    drop(c);
    f.ensure_clean();
}
