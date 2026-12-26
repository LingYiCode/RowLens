use std::fmt::Write as _;
use std::fs;
use std::sync::atomic::AtomicBool;

use reconcile::{
    ColumnPair, ColumnRules, ColumnScope, Error, Input, Kind, Options, ResolvedColumns, Summary,
    compare, compare_with_rules, resolve_columns,
};
use tempfile::TempDir;

fn names(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn rules(pairs: &[(&str, &str)], left: &[&str], right: &[&str]) -> ColumnRules {
    ColumnRules {
        mappings: pairs
            .iter()
            .map(|&(left, right)| ColumnPair {
                left: left.into(),
                right: right.into(),
            })
            .collect(),
        ignored_left: names(left),
        ignored_right: names(right),
    }
}

#[test]
fn defaults_stay_strict_while_previews_need_no_keys() {
    let rules = ColumnRules::default();
    assert!(rules.is_empty());
    let names_a = names(&["ID", "金额", "id", "id "]);
    let mut names_b = names_a.clone();
    names_b.reverse();
    let result = resolve_columns(&names_a, &names_b, &[], &rules).unwrap();
    assert_eq!(result.left, [0, 1, 2, 3]);
    assert_eq!(result.right, [3, 2, 1, 0]);
    assert!(result.keys.is_empty());
    for invalid in [
        vec![],
        names(&["ID", "金额", "id"]),
        names(&["ID", "金额", "id", "id"]),
        names(&["ID", "金额", "id", "  "]),
        names(&["ID", "金额", "id", "ID "]),
        names(&["ID", "金额", "id", "id ", "extra"]),
    ] {
        assert!(resolve_columns(&names_a, &invalid, &[], &rules).is_err());
        assert!(resolve_columns(&invalid, &names_a, &[], &rules).is_err());
    }
}

#[test]
fn maps_by_exact_header_then_places_composite_keys_in_user_order() {
    let rules = rules(
        &[("明细", "line=1"), ("旧,单号", "new\norder")],
        &["已废弃", "时间"],
        &["时间"],
    );
    assert!(!rules.is_empty());
    let layout = resolve_columns(
        &names(&["已废弃", "旧,单号", "时间", "金额", "明细"]),
        &names(&["line=1", "时间", "new\norder", "金额"]),
        &names(&["明细", "旧,单号"]),
        &rules,
    )
    .unwrap();
    assert_eq!(
        layout,
        ResolvedColumns {
            left: vec![1, 3, 4],
            right: vec![2, 3, 0],
            keys: vec![2, 0],
        }
    );
}

#[test]
fn explicit_swaps_are_valid_but_no_column_can_be_consumed_twice() {
    let h = names(&["a", "b", "c"]);
    let swap = rules(&[("a", "b"), ("b", "a")], &[], &[]);
    assert_eq!(
        resolve_columns(&h, &h, &names(&["a"]), &swap)
            .unwrap()
            .right,
        [1, 0, 2]
    );
    for invalid in [
        rules(&[("a", "b")], &[], &[]),
        rules(&[("b", "a")], &[], &[]),
        rules(&[("a", "a"), ("a", "b")], &[], &[]),
        rules(&[("a", "a"), ("a", "a")], &[], &[]),
        rules(&[("a", "c"), ("b", "c")], &[], &[]),
        rules(&[("a", "c")], &["a"], &[]),
        rules(&[("a", "c")], &[], &["c"]),
        rules(&[("a", "absent")], &[], &[]),
        rules(&[("absent", "a")], &[], &[]),
        rules(&[], &["a"], &[]),
        rules(&[], &[], &["a"]),
        rules(&[], &["b", "b"], &["b"]),
        rules(&[], &["b"], &["b", "b"]),
        rules(&[], &["absent"], &[]),
        rules(&[], &[], &["absent"]),
        rules(&[], &["a", "b", "c"], &["a", "b", "c"]),
    ] {
        assert!(
            resolve_columns(&h, &h, &[], &invalid).is_err(),
            "{invalid:?}"
        );
    }
}

#[test]
fn rejects_ignored_keys_on_either_side_and_uses_only_original_key_names() {
    let a = names(&["key", "value"]);
    let b = names(&["id", "value"]);
    for invalid in [
        rules(&[], &["key"], &["id"]),
        rules(&[("key", "id")], &[], &["id"]),
    ] {
        let err = resolve_columns(&a, &b, &names(&["key"]), &invalid).unwrap_err();
        assert!(err.to_string().contains("主键"));
    }
    let rename = rules(&[("key", "id")], &[], &[]);
    for bad_keys in [names(&["id"]), names(&["key", "key"]), names(&["VALUE"])] {
        assert!(resolve_columns(&a, &b, &bad_keys, &rename).is_err());
    }
}

#[test]
fn a_retired_column_on_only_one_side_needs_no_dummy_column() {
    let a = (1..=41).map(|i| format!("col{i}")).collect::<Vec<_>>();
    let b = a[..40].to_vec();
    let layout = resolve_columns(
        &a,
        &b,
        &names(&["col2"]),
        &rules(&[], &["col1", "col41"], &["col1"]),
    )
    .unwrap();
    assert_eq!(layout.left, (1..40).collect::<Vec<_>>());
    assert_eq!(layout.right, layout.left);
    assert_eq!(layout.keys, [0]);
}

#[test]
fn maximum_width_is_supported_without_truncating_long_header_names() {
    let mut a = (0..16_384)
        .map(|i| format!("原表列{i}"))
        .collect::<Vec<_>>();
    let long = "📦".repeat(300);
    a[500] = format!("{long}甲");
    a[501] = format!("{long}乙");
    let mut b = a.clone();
    b.reverse();
    let layout = resolve_columns(&a, &b, &a[500..502], &ColumnRules::default()).unwrap();
    assert_eq!(layout.keys, [500, 501]);
    assert_eq!(&layout.right[500..502], &[15883, 15882]);
    b.push("extra".into());
    assert!(resolve_columns(&a, &b, &[], &rules(&[], &[], &["extra"])).is_err());
}

fn files(left: &str, right: &str, keys: &[&str]) -> (TempDir, Options) {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("before.csv");
    let b = dir.path().join("after.csv");
    fs::write(&a, left).unwrap();
    fs::write(&b, right).unwrap();
    let mut options = Options::new(Input::new(a), Input::new(b), names(keys));
    let scratch = dir.path().join("scratch");
    fs::create_dir(&scratch).unwrap();
    options.temp_dir = Some(scratch);
    options.memory_mib = 1;
    (dir, options)
}

#[test]
fn projects_both_sides_and_retains_true_names_for_auditing_and_export() {
    let (dir, options) = files(
        "订单,废弃,明细,金额,状态,时间\n001,hidden,01,100,ok,old\n002,hidden,02,88,ok,old\n003,hidden,01,20,ok,old\n1,hidden,01,9,ok,old\n",
        "刷新,金额元,单号,状态,项\nnew,=89,002,ok,02\nnew,100,001,ok,01\nnew,99,004,ok,01\n",
        &["明细", "订单"],
    );
    let policy = rules(
        &[("明细", "项"), ("订单", "单号"), ("金额", "金额元")],
        &["废弃", "时间"],
        &["刷新"],
    );
    let cancel = AtomicBool::new(false);
    assert!(compare(&options, &cancel, |_| {}).is_err());
    let result = compare_with_rules(&options, &policy, &cancel, |_| {}).unwrap();
    assert_eq!(
        result.summary,
        Summary {
            left_rows: 4,
            right_rows: 3,
            added: 1,
            removed: 2,
            changed: 1,
            unchanged: 1,
            conflicts: 0,
        }
    );
    assert_eq!(result.headers, ["订单", "明细", "金额", "状态"]);
    assert_eq!(
        result.column_scope,
        Some(ColumnScope {
            pairs: rules(
                &[
                    ("订单", "单号"),
                    ("明细", "项"),
                    ("金额", "金额元"),
                    ("状态", "状态")
                ],
                &[],
                &[]
            )
            .mappings,
            ignored_left: policy.ignored_left,
            ignored_right: policy.ignored_right,
            keys: names(&["明细", "订单"]),
        })
    );
    // This result must stay usable through the indexes alone.
    fs::remove_file(&options.left.path).unwrap();
    fs::remove_file(&options.right.path).unwrap();
    assert_eq!(result.find_key(None, &names(&["01"])).unwrap(), Some(0..3));
    assert_eq!(result.find_key(None, &names(&["01", "001"])).unwrap(), None);
    assert_eq!(
        result.find_key(None, &names(&["01", "1"])).unwrap(),
        Some(0..1)
    );
    assert_eq!(
        result.map_position(None, 3, Some(Kind::Changed)).unwrap(),
        Some(0)
    );
    let row = result
        .page(Some(Kind::Changed), 0, 1)
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(row.changed, [2]);
    let (a, b) = (row.left.unwrap(), row.right.unwrap());
    assert_eq!((a.record, b.record), (3, 2));
    assert_eq!(a.values, ["002", "02", "88", "ok"]);
    assert_eq!(b.values, ["002", "02", "=89", "ok"]);
    let export = dir.path().join("result.csv");
    result
        .export_csv(&export, Some(Kind::Changed), true, &cancel, |_| {})
        .unwrap();
    let mut csv = csv::Reader::from_path(&export).unwrap();
    assert_eq!(
        csv.headers().unwrap().iter().skip(6).collect::<Vec<_>>(),
        [
            "原表.订单",
            "原表.明细",
            "原表.金额",
            "原表.状态",
            "新表.单号",
            "新表.项",
            "新表.金额元",
            "新表.状态"
        ]
    );
    let record = csv.records().next().unwrap().unwrap();
    assert_eq!(&record[4], "金额");
    assert_eq!(&record[12], "'=89");
    assert!(!fs::read_to_string(export).unwrap().contains("hidden"));
    drop(result);
    assert_eq!(fs::read_dir(options.temp_dir.unwrap()).unwrap().count(), 0);
}

#[test]
fn validates_original_width_even_when_only_the_ignored_tail_is_missing() {
    let (dir, opts) = files(
        "id,v,drop\na,x\nb,y,OMITTED\nc,z,OMITTED,left-extra\nd,q,OMITTED\ne,t,OMITTED\n",
        "before,value,key,after\nOMITTED,x,a,OMITTED\nOMITTED,y,b\nOMITTED,z,c,OMITTED\nOMITTED,q,d,OMITTED,right-extra,tail\nOMITTED,t,e,OMITTED\n",
        &["id"],
    );
    let policy = rules(
        &[("id", "key"), ("v", "value")],
        &["drop"],
        &["before", "after"],
    );
    let cancel = AtomicBool::new(false);
    let result = compare_with_rules(&opts, &policy, &cancel, |_| {}).unwrap();
    assert_eq!(result.summary.unchanged, 1);
    assert_eq!(result.summary.conflicts, 8);
    assert_eq!(result.summary.total_differences(), 8);
    let rows = result.page(None, 0, 8).unwrap();
    for (i, expected, actual) in [(0, 3, 2), (3, 4, 3), (4, 3, 4), (7, 4, 6)] {
        assert_eq!(
            rows[i].issue,
            format!("字段数异常，预期 {expected} 列，实际 {actual} 列")
        );
        assert!(rows[i ^ 1].issue.contains("另一侧同键记录异常"));
    }
    assert_eq!(
        rows[4].left.as_ref().unwrap().values,
        ["c", "z", "left-extra"]
    );
    assert_eq!(
        rows[7].right.as_ref().unwrap().values,
        ["d", "q", "right-extra", "tail"]
    );
    let spool = fs::read_dir(opts.temp_dir.as_ref().unwrap())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let bytes = fs::read(spool.join("rows")).unwrap();
    assert!(!bytes.windows(7).any(|s| s == b"OMITTED"));
    let file = dir.path().join("all.csv");
    result
        .export_csv(&file, None, true, &cancel, |_| {})
        .unwrap();
    let mut records = csv::Reader::from_path(file).unwrap();
    let rows = records.records().collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(&rows[4][5], r#"["left-extra"]"#);
    assert_eq!(&rows[7][5], r#"["right-extra","tail"]"#);
}

#[test]
fn validates_the_layout_before_scratch_creation_or_reading_data_rows() {
    let (dir, mut opts) = files("id,drop\n1,\"bad", "key,v\n2,\"bad", &["id"]);
    let missing = dir.path().join("absent");
    opts.temp_dir = Some(missing.clone());
    let ignored = rules(&[], &["id"], &["key"]);
    let result = compare_with_rules(&opts, &ignored, &AtomicBool::new(false), |_| {
        panic!("no data read")
    });
    assert!(matches!(result,Err(Error::Invalid(message)) if message.contains("主键")));
    assert!(!missing.exists());
    opts.keys.clear();
    assert!(
        compare_with_rules(
            &opts,
            &ColumnRules::default(),
            &AtomicBool::new(false),
            |_| {}
        )
        .is_err()
    );
}

#[test]
fn projected_runs_match_an_independently_rewritten_pair_including_duplicates() {
    let mut left = String::from("id,line,skip,v\n");
    let mut right = String::from("ignored,amount,item,order,tail\n");
    let mut old = String::from("id,line,v\n");
    let mut new = old.clone();
    let pad = "文".repeat(70);
    for i in 0..5000 {
        let id = if i % 103 == 0 {
            String::new()
        } else {
            format!("{:04}", i % 197)
        };
        let line = format!("{:02}", i % 17);
        let v = format!("{pad}{i}");
        writeln!(left, "{id},{line},private,{v}").unwrap();
        writeln!(old, "{id},{line},{v}").unwrap();
        let changed = if i % 7 == 0 { "!" } else { "" };
        writeln!(right, "private,{v}{changed},{line},{id},private").unwrap();
        writeln!(new, "{id},{line},{v}{changed}").unwrap();
    }
    let keys = &["line", "id"];
    let (_actual, opts) = files(&left, &right, keys);
    let (_expected, reference) = files(&old, &new, keys);
    let policy = rules(
        &[("id", "order"), ("line", "item"), ("v", "amount")],
        &["skip"],
        &["ignored", "tail"],
    );
    let cancel = AtomicBool::new(false);
    let actual = compare_with_rules(&opts, &policy, &cancel, |_| {}).unwrap();
    let expected = compare(&reference, &cancel, |_| {}).unwrap();
    assert!(expected.column_scope.is_none());
    assert_eq!(actual.summary, expected.summary);
    assert!(actual.summary.conflicts > 5000);
    for offset in (0..actual.summary.total_differences()).step_by(127) {
        assert_eq!(
            actual.page(None, offset, 127).unwrap(),
            expected.page(None, offset, 127).unwrap()
        );
    }
    for query in [names(&["00"]), names(&["00", ""]), names(&["01", "0001"])] {
        let filter = Some(Kind::Conflict);
        let hit = expected.find_key(filter, &query).unwrap();
        assert!(hit.is_some());
        assert_eq!(actual.find_key(filter, &query).unwrap(), hit);
    }
}
