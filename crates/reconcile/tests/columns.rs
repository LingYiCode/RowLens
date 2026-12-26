use reconcile::{ColumnPair, ColumnRules, ResolvedColumns, resolve_columns};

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
