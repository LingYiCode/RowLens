//! Expected source positions below are independent of the engine's resolver
//! and are checked against the CSV reader before comparing projected cells.
use std::fs;
use std::sync::atomic::AtomicBool;

use reconcile::{
    Cell::{self, Absent, Extra, Missing, Value},
    ColumnPair, ColumnRules, Comparison, Input,
    InputSide::{self, Left, Right},
    Kind, Options, RecordWidths, RuleSet, compare_with_profile, compare_with_rules, preview,
};

fn run(text: [&str; 2], rules: &ColumnRules, positions: [&[u16]; 2]) -> Comparison {
    let dir = tempfile::tempdir().unwrap();
    let [left, right] = ["a.csv", "b.csv"].map(|name| Input::new(dir.path().join(name)));
    fs::write(&left.path, text[0]).unwrap();
    fs::write(&right.path, text[1]).unwrap();
    let options = Options::new(left, right, vec!["id".into()]);
    let stop = AtomicBool::new(false);
    let profile = RuleSet::from_files(&options.left, &options.right, &options.keys, rules).unwrap();
    let manual = compare_with_rules(&options, rules, &stop, |_| {}).unwrap();
    let saved = compare_with_profile(&options, &profile, &stop, |_| {}).unwrap();
    let samples = [&options.left, &options.right].map(|input| preview(input, 8).unwrap());
    // Page navigation must still work when both source files are gone.
    dir.close().unwrap();
    for (i, side) in [Left, Right].into_iter().enumerate() {
        let mut csv = csv::ReaderBuilder::new()
            .flexible(true)
            .from_reader(text[i].as_bytes());
        let named = csv.headers().unwrap().len();
        let rows = csv.records().collect::<Result<Vec<_>, _>>().unwrap();
        for (sample, fields) in rows.iter().enumerate() {
            for column in 0..named.max(fields.len()) {
                let expected = match fields.get(column) {
                    None => Missing,
                    Some(value) if column < named => Value(value),
                    Some(value) => Extra(value),
                };
                assert_eq!(samples[i].cell(sample, column), expected);
            }
        }
        assert_eq!(samples[i].cell(rows.len(), 0), Absent);
        for comparison in [&manual, &saved] {
            assert_eq!(comparison.source_columns(side), positions[i]);
            let page = comparison.review_page(None, 0, 16).unwrap();
            assert_eq!(page.rows(), comparison.page(None, 0, 16).unwrap());
            assert_eq!(page.len(), page.iter().len());
            assert!(page.row(page.len()).is_none());
            let mut seen = vec![false; rows.len()];
            for (line, widths) in page.iter() {
                let row = match side {
                    Left => &line.left,
                    Right => &line.right,
                };
                let Some(row) = row else {
                    assert_eq!(widths.get(side), None);
                    assert_eq!(comparison.cell(line, widths, side, 0), Absent);
                    assert!(comparison.missing_columns(widths, side).next().is_none());
                    continue;
                };
                let index = row.record as usize - 2;
                assert!(!seen[index]);
                seen[index] = true;
                let fields = &rows[index];
                assert_eq!(widths.get(side), Some(fields.len()));
                let mut missing = Vec::new();
                for (column, &source) in positions[i].iter().enumerate() {
                    let expected = match fields.get(usize::from(source)) {
                        Some(value) => Value(value),
                        None => {
                            missing.push(column);
                            Missing
                        }
                    };
                    assert_eq!(comparison.cell(line, widths, side, column), expected);
                    assert_eq!(row.values[column], expected.value().unwrap_or(""));
                }
                assert!(comparison.missing_columns(widths, side).eq(missing));
                let retained = positions[i].len();
                assert_eq!(
                    row.values.len(),
                    retained + fields.len().saturating_sub(named)
                );
                for (extra, value) in fields.iter().skip(named).enumerate() {
                    assert_eq!(
                        comparison.cell(line, widths, side, retained + extra),
                        Extra(value)
                    );
                }
            }
            // Every synthetic source record in these fixtures differs.
            assert!(seen.iter().all(|&present| present));
        }
    }
    manual
}

fn projected<'a>(
    c: &'a Comparison,
    side: InputSide,
    row: &'a reconcile::Difference,
    widths: RecordWidths,
) -> Vec<Cell<'a>> {
    (0..c.headers.len())
        .map(|i| c.cell(row, widths, side, i))
        .collect()
}

#[test]
fn swapped_trailing_fields_disambiguate_identical_legacy_rows() {
    assert_eq!(size_of::<RecordWidths>(), 4);
    let left = "id,金额,备注\nA,001,正常\n";
    let mut legacy = Vec::new();
    for (right, indices, expected) in [
        (
            "备注,id,金额\n,A\n",
            [1, 2, 0],
            [Value("A"), Missing, Value("")],
        ),
        (
            "金额,id,备注\n,A\n",
            [1, 0, 2],
            [Value("A"), Value(""), Missing],
        ),
    ] {
        let comparison = run(
            [left, right],
            &ColumnRules::default(),
            [&[0, 1, 2], &indices],
        );
        assert_eq!(comparison.summary.conflicts, 2);
        let second = comparison.review_page(Some(Kind::Conflict), 1, 1).unwrap();
        let (row, widths) = second.row(0).unwrap();
        assert_eq!(projected(&comparison, Right, row, widths), expected);
        assert!(
            comparison
                .review_page(None, 2, usize::MAX)
                .unwrap()
                .is_empty()
        );
        legacy.push(comparison.page(None, 0, 8).unwrap());
    }
    assert_eq!(legacy[0], legacy[1]);
}

fn exclusions() -> ColumnRules {
    ColumnRules {
        ignored_left: vec!["内部".into()],
        ignored_right: vec!["旧版".into()],
        ..ColumnRules::default()
    }
}

#[test]
fn mapped_records_keep_only_named_projection_and_true_extras_including_empty() {
    let rules = ColumnRules {
        mappings: [("id", "交易号"), ("金额", "实收"), ("备注", "附言")]
            .map(|(left, right)| ColumnPair {
                left: left.into(),
                right: right.into(),
            })
            .into(),
        ..exclusions()
    };
    let comparison = run(
        [
            "id,金额,备注,内部\nB,22.40,正常,zzsecret\nC,42.00,普通,zzsecret\n",
            "附言,交易号,旧版,实收\n,B,yysecret\n备注,C,yysecret,11.20,\"额外,字段\",\"有\n换行\",\n",
        ],
        &rules,
        [&[0, 1, 2], &[1, 3, 0]],
    );
    assert_eq!(comparison.summary.conflicts, 4);
    let page = comparison.review_page(None, 0, 4).unwrap();
    let (row, widths) = page.row(3).unwrap();
    assert_eq!(comparison.cell(row, widths, Right, 5), Extra(""));
    assert!(
        !serde_json::to_string(page.rows())
            .unwrap()
            .contains("secret")
    );
}

#[test]
fn missing_only_an_excluded_tail_is_still_a_structural_conflict() {
    let comparison = run(
        [
            "id,金额,备注,内部\nD,,正常\n",
            "id,金额,备注,旧版\nD,11,正常,yysecret\n",
        ],
        &exclusions(),
        [&[0, 1, 2]; 2],
    );
    assert_eq!(comparison.summary.conflicts, 2);
    let page = comparison.review_page(None, 0, 1).unwrap();
    let (row, widths) = page.row(0).unwrap();
    assert_eq!(
        projected(&comparison, Left, row, widths),
        [Value("D"), Value(""), Value("正常")]
    );
}

#[test]
fn missing_key_and_absent_peer_are_distinct_from_present_added_and_removed_rows() {
    let comparison = run(
        [
            "id,金额,备注\nA,1,正常\n",
            "金额,备注,id\n1,缺键\n2,新增,E\n",
        ],
        &ColumnRules::default(),
        [&[0, 1, 2], &[2, 0, 1]],
    );
    assert_eq!(comparison.summary.conflicts, 1);
    assert_eq!(comparison.summary.added, 1);
    assert_eq!(comparison.summary.removed, 1);
    let page = comparison.review_page(Some(Kind::Conflict), 0, 1).unwrap();
    let (row, widths) = page.row(0).unwrap();
    assert_eq!(comparison.cell(row, widths, Right, 0), Missing);
    assert_eq!(comparison.cell(row, widths, Left, 0), Absent);
}

#[test]
fn multiline_duplicate_records_keep_their_logical_numbers() {
    let comparison = run(
        [
            "id,金额,备注\nZ,1,\"多\n行\"\nZ,2,次行\n",
            "备注,id,金额\n原项,Z,3\n",
        ],
        &ColumnRules::default(),
        [&[0, 1, 2], &[1, 2, 0]],
    );
    assert_eq!(comparison.summary.conflicts, 3);
    assert_eq!(
        comparison.find_key(None, &["Z".into()]).unwrap(),
        Some(0..3)
    );
}

#[test]
fn both_sides_short_with_noncontiguous_projected_gaps_stay_separate() {
    let comparison = run(
        ["id,x,y,z,w\nA,\n", "w,id,y,z,x\n,A,X\n"],
        &ColumnRules::default(),
        [&[0, 1, 2, 3, 4], &[1, 4, 2, 3, 0]],
    );
    assert_eq!(comparison.summary.conflicts, 2);
}
