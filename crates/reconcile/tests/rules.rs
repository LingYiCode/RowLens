use std::fs;
use std::sync::Barrier;
use std::sync::atomic::AtomicBool;

use reconcile::{ColumnPair, ColumnRules, Encoding, Error, Input, InputSide, RuleSet};
use serde_json::{Value, json};
use tempfile::tempdir;

fn names(values: &[&str]) -> Vec<String> {
    values.iter().map(|s| s.to_string()).collect()
}

fn fixture() -> Value {
    json!({
        "version":1,
        "left":{"encoding":"gb18030","delimiter":"auto","headers":["主键","01","额","旧"]},
        "right":{"encoding":"utf-16be","delimiter":"tab","headers":["新","值","01","ID"]},
        "keys":["01","主键"],
        "mappings":[{"left":"主键","right":"ID"},{"left":"额","right":"值"}],
        "ignored_left":["旧"],"ignored_right":["新"]
    })
}

fn load(bytes: impl AsRef<[u8]>) -> reconcile::Result<RuleSet> {
    let dir = tempdir().unwrap();
    let path = dir.path().join("未命名.rowlens.json");
    fs::write(&path, bytes).unwrap();
    RuleSet::load(&path)
}

#[test]
fn captures_only_header_names_keys_and_format_and_restores_onto_other_sources() {
    let dir = tempdir().unwrap();
    let mut a = Input::new(dir.path().join("not-stored.one"));
    a.encoding = Encoding::Gb18030;
    let mut b = Input::new(dir.path().join("not-stored.two"));
    b.encoding = Encoding::Utf16Be;
    b.delimiter = Some(b'\t');
    let columns = ColumnRules {
        mappings: vec![
            ColumnPair {
                left: "主键".into(),
                right: "ID".into(),
            },
            ColumnPair {
                left: "额".into(),
                right: "值".into(),
            },
        ],
        ignored_left: names(&["旧"]),
        ignored_right: names(&["新"]),
    };
    let rule = RuleSet::capture(
        &a,
        &b,
        &names(&["主键", "01", "额", "旧"]),
        &names(&["新", "值", "01", "ID"]),
        &names(&["01", "主键"]),
        &columns,
    )
    .unwrap();
    let path = dir.path().join("月度 1.rowlens.json");
    rule.save(&path).unwrap();
    let json = fs::read(&path).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&json).unwrap(), fixture());
    assert_eq!(RuleSet::load(&path).unwrap(), rule);
    assert_eq!(
        load([b"\xef\xbb\xbf".as_slice(), &json].concat()).unwrap(),
        rule
    );
    let (a, b) = rule.inputs("other-left", "other-right");
    assert_eq!(a.path.to_str(), Some("other-left"));
    assert_eq!(b.path.to_str(), Some("other-right"));
    assert_eq!((a.encoding, a.delimiter), (Encoding::Gb18030, None));
    assert_eq!((b.encoding, b.delimiter), (Encoding::Utf16Be, Some(b'\t')));
    assert_eq!(rule.encoding(InputSide::Right), b.encoding);
    assert_eq!(rule.delimiter(InputSide::Left), a.delimiter);
    assert_eq!(rule.keys(), ["01", "主键"]);
    assert_eq!(rule.columns(), &columns);
}

#[test]
fn all_read_formats_and_literal_column_names_survive_roundtrip() {
    let dir = tempdir().unwrap();
    let fields = names(&[
        "001",
        "1",
        "Name",
        "name",
        " C:/订单.01 ",
        "U,\n\"K\"",
        "＝A1",
        "é",
        "e\u{301}",
    ]);
    for (index, encoding) in Encoding::ALL.into_iter().enumerate() {
        for (i, delimiter) in [None, Some(b','), Some(b'\t'), Some(b';'), Some(b'|')]
            .into_iter()
            .enumerate()
        {
            let input = Input {
                encoding,
                delimiter,
                ..Input::new("absent")
            };
            let rule = RuleSet::capture(
                &input,
                &input,
                &fields,
                &fields,
                &fields,
                &ColumnRules::default(),
            )
            .unwrap();
            let path = dir.path().join(format!("{i}-{index}"));
            rule.save(&path).unwrap();
            assert_eq!(RuleSet::load(&path).unwrap(), rule);
        }
    }
}

#[test]
fn reports_drift_on_both_sides_but_accepts_a_column_permutation() {
    let rule = load(fixture().to_string()).unwrap();
    let left = names(&["旧", "额", "01", "主键"]);
    let right = names(&["ID", "新", "值", "01"]);
    rule.check_headers(&left, &right).unwrap();
    let mut duplicate = left.clone();
    duplicate.push("01".into());
    assert!(rule.check_headers(&duplicate, &right).is_err());
    let err = rule
        .check_headers(
            &names(&["主键", "1", "额", "备注"]),
            &names(&["id", "值", "01", "新", "备注"]),
        )
        .unwrap_err();
    let Error::RuleHeaders(changes) = err else {
        panic!("{err}")
    };
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].side, InputSide::Left);
    assert_eq!(changes[0].missing, ["01", "旧"]);
    assert_eq!(changes[0].added, ["1", "备注"]);
    assert_eq!(changes[1].side, InputSide::Right);
    assert_eq!(changes[1].missing, ["ID"]);
    assert_eq!(changes[1].added, ["id", "备注"]);
}

#[test]
fn rejects_unknown_missing_duplicate_or_positional_json_members() {
    let original = fixture().to_string();
    for invalid in [
        original.replace("\"version\":1","\"version\":1,\"version\":2"),
        original.replace("\"encoding\":\"gb18030\"","\"encoding\":\"gb18030\",\"encoding\":\"big5\""),
        original.replace("\"left\":\"额\"",r#""left":"额","\u006ceft":"额""#),
        original.replace("\"version\":1","\"version\":1,\"path\":\"SENSITIVE\""),
        original.replace("\"delimiter\":\"auto\"","\"delimiter\":\"auto\",\"password\":\"SENSITIVE\""),
        original.replace("\"left\":\"额\"","\"left\":\"额\",\"output\":\"SENSITIVE\""),
        format!("{original} {{}}"),
        format!("[{}]",original),
        r#"[1,{"headers":["a"],"encoding":"utf-8","delimiter":"auto"},{"headers":["a"],"encoding":"utf-8","delimiter":"auto"},["a"],[],[],[]]"#.to_string(),
    ]{
        assert_ne!(invalid,original);
        let err=load(invalid).unwrap_err().to_string();
        assert!(err.contains("JSON") && !err.contains("SENSITIVE"),"{err}");
    }
    for (pointer, replacement) in [
        ("/version", json!(0)),
        ("/version", json!(2)),
        ("/version", json!("1")),
        ("/left/encoding", json!("gbk")),
        ("/right/delimiter", json!(",")),
        ("/right/encoding", json!({"utf-8":null})),
        ("/mappings/0", json!(["主键", "ID"])),
        (
            "/left",
            json!(["gb18030", "auto", ["主键", "01", "额", "旧"]]),
        ),
        ("/keys", json!([])),
        ("/keys", json!(["01", "01"])),
        ("/left/headers/1", json!("主键")),
        ("/mappings/0/right", json!("值")),
        ("/ignored_left", json!(["主键"])),
        ("/ignored_right", json!(["ID"])),
    ] {
        let mut f = fixture();
        *f.pointer_mut(pointer).unwrap() = replacement;
        assert!(load(f.to_string()).is_err(), "{pointer}");
    }
    for key in fixture().as_object().unwrap().keys() {
        let mut f = fixture();
        f.as_object_mut().unwrap().remove(key);
        assert!(load(f.to_string()).is_err(), "{key}");
    }
    assert!(load(b"{\xff}").is_err());
}

#[test]
fn enforces_wire_size_and_array_limits_without_publishing_partial_files() {
    const LIMIT: usize = 16 << 20;
    let dir = tempdir().unwrap();
    let input = Input::new("dummy");
    let fields: Vec<_> = (0..16384).map(|i| format!("列{i}")).collect();
    let rules = RuleSet::capture(
        &input,
        &input,
        &fields,
        &fields,
        &fields,
        &ColumnRules::default(),
    )
    .unwrap();
    let path = dir.path().join("wide");
    rules.save(&path).unwrap();
    assert_eq!(RuleSet::load(&path).unwrap(), rules);
    let mut doc = fixture();
    doc["keys"] = json!(vec!["ignored"; 16385]);
    assert!(
        load(doc.to_string())
            .unwrap_err()
            .to_string()
            .contains("16,384")
    );
    let mut bytes = fixture().to_string().into_bytes();
    bytes.resize(LIMIT, b' ');
    assert!(load(&bytes).is_ok());
    bytes.push(b' ');
    assert!(load(bytes).unwrap_err().to_string().contains("16 MiB"));
    // Capturing a valid in-memory comparison must still work when escaping
    // the column name three times makes the portable representation too large.
    let escaped = vec!["\u{1}".repeat(1 << 20)];
    let large = RuleSet::capture(
        &input,
        &input,
        &escaped,
        &escaped,
        &escaped,
        &ColumnRules::default(),
    )
    .unwrap();
    let error = large.save(&dir.path().join("too-big")).unwrap_err();
    assert!(error.to_string().contains("16 MiB"), "{error}");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn concurrent_saves_publish_exactly_one_complete_rule_and_preserve_existing_files() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("rule.json");
    let rule = load(fixture().to_string()).unwrap();
    let gate = Barrier::new(2);
    std::thread::scope(|scope| {
        let save = || {
            gate.wait();
            rule.save(&path).is_ok()
        };
        let a = scope.spawn(save);
        let b = scope.spawn(save);
        assert_ne!(a.join().unwrap(), b.join().unwrap());
    });
    assert_eq!(RuleSet::load(&path).unwrap(), rule);
    fs::write(&path, b"preserve").unwrap();
    assert!(rule.save(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"preserve");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    assert!(RuleSet::load(dir.path()).is_err());
}

#[test]
fn cancelled_save_leaves_no_rules_and_can_be_retried() {
    let dir = tempdir().unwrap();
    let rule = load(fixture().to_string()).unwrap();
    let path = dir.path().join("monthly.json");
    let cancelled = AtomicBool::new(true);
    assert!(matches!(
        rule.save_with_cancel(&path, &cancelled),
        Err(Error::Cancelled)
    ));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);

    rule.save_with_cancel(&path, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(RuleSet::load(&path).unwrap(), rule);
}
