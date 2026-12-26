//! A preflight is advisory. The engine must validate the files it actually reads.

use std::fs;
use std::sync::atomic::AtomicBool;

use reconcile::{
    ColumnRules, Encoding, Error, Input, InputSide, Options, RuleSet, compare_with_profile,
    compare_with_rules,
};
use tempfile::TempDir;

fn pair() -> (TempDir, Options) {
    let dir = tempfile::tempdir().unwrap();
    let left = Input::new(dir.path().join("a.csv"));
    let right = Input::new(dir.path().join("b.csv"));
    fs::write(&left.path, "id,line,v\n001,01,before\n").unwrap();
    fs::write(&right.path, "line;v;id\n01;after;001\n").unwrap();
    let mut options = Options::new(left, right, vec!["id".into(), "line".into()]);
    options.temp_dir = Some(dir.path().join("not-created"));
    (dir, options)
}

#[test]
fn reopens_both_sources_and_rejects_header_drift_before_allocating_scratch() {
    let (_dir, opts) = pair();
    let profile =
        RuleSet::from_files(&opts.left, &opts.right, &opts.keys, &ColumnRules::default()).unwrap();
    assert!(profile.same_headers());
    profile
        .check_files(&opts.left.path, &opts.right.path)
        .unwrap();
    // A new field in BOTH files would be silently included by a normal
    // manual comparison, even though it did not exist during review.
    fs::write(&opts.left.path, "id,line,v,added\n001,01,a,0\n").unwrap();
    fs::write(&opts.right.path, "id,line,v,added\n001,01,b,1\n").unwrap();
    let failure = compare_with_profile(&opts, &profile, &AtomicBool::new(false), |_| {
        panic!("started comparison")
    })
    .unwrap_err();
    let Error::RuleHeaders(changes) = failure else {
        panic!("{failure}")
    };
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].added, ["added"]);
    assert_eq!(changes[1].added, ["added"]);
    assert!(!opts.temp_dir.as_ref().unwrap().exists());
}

#[test]
fn refuses_any_out_of_band_override_and_honors_early_cancellation() {
    let (_dir, mut opts) = pair();
    let profile =
        RuleSet::from_files(&opts.left, &opts.right, &opts.keys, &ColumnRules::default()).unwrap();
    fs::remove_file(&opts.left.path).unwrap();
    let reject = |opts: &Options| {
        let failure =
            compare_with_profile(opts, &profile, &AtomicBool::new(false), |_| {}).unwrap_err();
        assert!(failure.to_string().contains("与规则不符"), "{failure}");
    };
    opts.keys.reverse();
    reject(&opts);
    opts.keys.reverse();
    opts.left.delimiter = Some(b',');
    reject(&opts);
    opts.left.delimiter = None;
    opts.right.encoding = Encoding::Big5;
    reject(&opts);
    assert!(matches!(
        compare_with_profile(&opts, &profile, &AtomicBool::new(true), |_| {}),
        Err(Error::Cancelled)
    ));
}

#[test]
fn creating_and_checking_rules_does_not_validate_later_records() {
    let (dir, mut opts) = pair();
    opts.right.encoding = Encoding::Big5;
    fs::write(&opts.right.path, b"line;v;id\n01;\xa5x;001\n02;\xa1").unwrap();
    let profile =
        RuleSet::from_files(&opts.left, &opts.right, &opts.keys, &ColumnRules::default()).unwrap();
    profile
        .check_files(&opts.left.path, &opts.right.path)
        .unwrap();
    opts.temp_dir = Some(dir.path().to_owned());
    let failure =
        compare_with_profile(&opts, &profile, &AtomicBool::new(false), |_| {}).unwrap_err();
    assert!(matches!(
        failure,
        Error::Decoding {
            side: Some(InputSide::Right),
            encoding: Encoding::Big5,
            record: 3,
            ..
        }
    ));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn compares_new_paths_with_reordered_columns_and_reapplies_explicit_settings() {
    let (dir, mut opts) = pair();
    opts.left.encoding = Encoding::Gb18030;
    opts.right.encoding = Encoding::Big5;
    opts.right.delimiter = Some(b'|');
    fs::write(&opts.left.path, b"id,line,v,skipA\n").unwrap();
    fs::write(&opts.right.path, b"line|amount|id|skipB\n").unwrap();
    let exceptions = ColumnRules {
        mappings: vec![reconcile::ColumnPair {
            left: "v".into(),
            right: "amount".into(),
        }],
        ignored_left: vec!["skipA".into()],
        ignored_right: vec!["skipB".into()],
    };
    let original = RuleSet::from_files(&opts.left, &opts.right, &opts.keys, &exceptions).unwrap();
    assert!(!original.same_headers());
    let path = dir.path().join("monthly.json");
    original.save(&path).unwrap();
    let profile = RuleSet::load(&path).unwrap();
    let (a, b) = profile.inputs(dir.path().join("new a"), dir.path().join("new b"));
    fs::write(&a.path, b"v;line;id;skipA\n\xd6\xd0;01;001;ignored\n").unwrap();
    fs::write(&b.path, b"skipB|id|amount|line\nomit|001|\xa5\x78|01\n").unwrap();
    profile.check_files(&a.path, &b.path).unwrap();
    let mut actual = Options::new(a, b, profile.keys().to_vec());
    actual.temp_dir = Some(dir.path().to_owned());
    let cancel = AtomicBool::new(false);
    let manual = compare_with_rules(&actual, &exceptions, &cancel, |_| {}).unwrap();
    let replay = compare_with_profile(&actual, &profile, &cancel, |_| {}).unwrap();
    assert_eq!(replay.summary.changed, 1);
    assert_eq!(replay.summary, manual.summary);
    assert_eq!(replay.column_scope, manual.column_scope);
    assert_eq!(replay.headers, ["v", "line", "id"]);
    assert_eq!(replay.keys, ["id", "line"]);
    assert_eq!(
        replay.page(None, 0, 10).unwrap(),
        manual.page(None, 0, 10).unwrap()
    );
    let changes = replay.page(None, 0, 1).unwrap();
    assert_eq!(
        changes[0].left.as_ref().unwrap().values,
        ["中", "01", "001"]
    );
    assert_eq!(
        changes[0].right.as_ref().unwrap().values,
        ["台", "01", "001"]
    );
}
