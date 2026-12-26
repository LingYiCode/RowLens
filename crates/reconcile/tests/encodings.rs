use std::fmt::Write as _;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};

use reconcile::Encoding::{self, Big5, Gb18030, Utf8, Utf16Be, Utf16Le};
use reconcile::{
    ColumnPair, ColumnRules, Error, Input, InputSide, Kind, Options, Phase, Summary, compare,
    compare_with_rules, preview,
};
use tempfile::TempDir;

fn write(dir: &TempDir, name: &str, encoding: Encoding, bytes: impl AsRef<[u8]>) -> Input {
    let mut input = Input::new(dir.path().join(name));
    input.encoding = encoding;
    fs::write(&input.path, bytes).unwrap();
    input
}

fn utf16(encoding: Encoding, text: &str) -> Vec<u8> {
    std::iter::once(0xfeff)
        .chain(text.encode_utf16())
        .flat_map(|unit| match encoding {
            Utf16Le => unit.to_le_bytes(),
            Utf16Be => unit.to_be_bytes(),
            _ => unreachable!(),
        })
        .collect()
}

fn options(dir: &TempDir, a: Input, b: Input) -> Options {
    let mut opts = Options::new(a, b, vec!["id".into()]);
    let scratch = dir.path().join("scratch");
    fs::create_dir_all(&scratch).unwrap();
    opts.temp_dir = Some(scratch);
    opts.memory_mib = 1;
    opts
}

fn clean(opts: &Options) {
    assert_eq!(
        opts.temp_dir.as_ref().unwrap().read_dir().unwrap().count(),
        0
    );
}

#[test]
fn decodes_before_scoring_separators_or_framing_quotes_and_newlines() {
    let dir = tempfile::tempdir().unwrap();
    for delim in *b",\t;|" {
        // Both Chinese encodings use 7C as a trail byte. 丢, 上 and 不
        // contain 22, 0A and 0D respectively in the UTF-16 code units.
        for (encoding, raw, title) in [
            (Gb18030, b"\x81|\x81|\x81|".as_slice(), "亅亅亅"),
            (Big5, b"\xa1|\xa1|\xa1|".as_slice(), "﹄﹄﹄"),
            (Utf16Le, &[], "丢上不"),
            (Utf16Be, &[], "丢上不"),
        ] {
            let d = char::from(delim);
            let tail = format!("{d}id\r\n\"q\"\"q\r\nr\"{d}001\r\n");
            let bytes = if raw.is_empty() {
                utf16(encoding, &format!("{title}{tail}"))
            } else {
                [raw, tail.as_bytes()].concat()
            };
            let input = write(&dir, "sample", encoding, &bytes);
            let sample = preview(&input, 1).unwrap();
            assert_eq!(sample.bytes, bytes.len() as u64);
            assert_eq!(sample.delimiter, delim);
            assert_eq!(sample.headers, [title, "id"]);
            assert_eq!(sample.rows[0].record, 2);
            assert_eq!(sample.rows[0].values, ["q\"q\r\nr", "001"]);
        }
    }
}

#[test]
fn strips_one_initial_bom_only_and_never_guesses_from_embedded_nuls() {
    let dir = tempfile::tempdir().unwrap();
    let text = "\u{feff}id,value\n01,a\0b\u{feff}\u{fffd}\n";
    for encoding in [Utf8, Utf16Le, Utf16Be] {
        let raw = match encoding {
            Utf8 => format!("\u{feff}{text}").into_bytes(),
            _ => utf16(encoding, text),
        };
        let input = write(&dir, "two", encoding, &raw);
        let sample = preview(&input, 1).unwrap();
        assert_eq!(sample.headers, ["\u{feff}id", "value"]);
        assert_eq!(sample.rows[0].values, ["01", "a\0b\u{feff}\u{fffd}"]);
        let other = write(&dir, "other", Big5, raw);
        let error = preview(&other, 0).unwrap_err().to_string();
        assert!(error.contains("BOM") && error.contains(encoding.label()));
    }
    let input = write(&dir, "raw", Utf8, b"i\0d\0\n");
    assert_eq!(preview(&input, 0).unwrap().headers, ["i\0d\0"]);
    for invalid in [
        b"\xef".as_slice(),
        b"\xef\xbb",
        b"\xff",
        b"\xfe",
        b"\xd6\xd0",
    ] {
        fs::write(&input.path, invalid).unwrap();
        let error = preview(&Input::new(&input.path), 1)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("UTF-8") && error.contains("第 1 字节"),
            "{error}"
        );
    }
}

#[test]
fn mixed_sources_support_remapped_composite_keys_and_preserve_source_records() {
    let dir = tempfile::tempdir().unwrap();
    // Independent GB18030 and Big5 bytes for 訂單, 單號, 金額, 台灣, 甲 and 乙.
    let left = write(
        &dir,
        "a",
        Gb18030,
        b"\xd3\x86\x86\xce;line;\xbd\xf0\xee\x7e;old\r\n\
        001;01;\"\xcc\xa8\x9e\xb3\r\n\xbc\xd7\";secretA\r\n\
        001;02;\xbc\xd7;secretA\r\n1;02;123;secretA\r\n\
        004;01;7;secretA;extra\r\n005;;9;secretA\r\n",
    );
    let right = write(
        &dir,
        "b",
        Big5,
        b"new|\xaa\xf7\xc3\x42|\xb3\xe6\xb8\xb9|line\r\n\
        secretB|\xa4\x41|001|02\r\nsecretB|\"\xa5\x78\xc6\x57\r\n\xa5\xd2\"|001|01\r\n\
        secretB|8|003|01\r\nsecretB|7|004|01\r\n",
    );
    let mut opts = options(&dir, left, right);
    opts.keys = vec!["訂單".into(), "line".into()];
    let rules = ColumnRules {
        mappings: vec![ColumnPair {
            left: "訂單".into(),
            right: "單號".into(),
        }],
        ignored_left: vec!["old".into()],
        ignored_right: vec!["new".into()],
    };
    let cancel = AtomicBool::new(false);
    let result = compare_with_rules(&opts, &rules, &cancel, |_| {}).unwrap();
    assert_eq!(result.headers, ["訂單", "line", "金額"]);
    assert_eq!(
        result.summary,
        Summary {
            left_rows: 5,
            right_rows: 4,
            added: 1,
            removed: 1,
            changed: 1,
            conflicts: 3,
            unchanged: 1,
        }
    );
    let changed = Some(Kind::Changed);
    assert_eq!(
        result
            .find_key(changed, &["001".into(), "02".into()])
            .unwrap(),
        Some(0..1)
    );
    assert_eq!(
        result
            .find_key(changed, &["1".into(), "02".into()])
            .unwrap(),
        None
    );
    let row = result.page(changed, 0, 1).unwrap().pop().unwrap();
    let (a, b) = (row.left.unwrap(), row.right.unwrap());
    assert_eq!((a.record, b.record), (3, 2));
    assert_eq!(a.values, ["001", "02", "甲"]);
    assert_eq!(b.values, ["001", "02", "乙"]);
    let csv = dir.path().join("changes.csv");
    result
        .export_csv(&csv, None, true, &cancel, |_| {})
        .unwrap();
    let exported = fs::read_to_string(csv).unwrap();
    assert!(exported.starts_with('\u{feff}') && exported.contains("原表.訂單"));
    assert!(exported.contains("新表.單號") && exported.contains("extra"));
    assert!(!exported.contains("secret"));
    drop(result);
    clean(&opts);
}

#[test]
fn deferred_errors_report_exact_physical_byte_side_and_logical_record() {
    let dir = tempfile::tempdir().unwrap();
    let text = "id,v\r\n\r\n1,\"a\r\nb\"\r\n2,";
    for (encoding, tail) in [
        (Utf8, b"\xf0\x9f\x8c".as_slice()),
        (Gb18030, b"\x81\x30\x81!"),
        (Big5, b"\xa1,"),
        (Utf16Le, b"\0\xd8b\0"),
        (Utf16Be, b"\0"),
    ] {
        let mut bytes = match encoding {
            Utf16Le | Utf16Be => utf16(encoding, text),
            Utf8 => format!("\u{feff}{text}").into_bytes(),
            _ => text.as_bytes().to_vec(),
        };
        let byte = bytes.len() + 1;
        bytes.extend_from_slice(tail);
        let invalid = write(&dir, "invalid", encoding, bytes);
        let valid = write(&dir, "valid", Utf8, "id,v\n1,ok");
        let sample = preview(&invalid, 1).unwrap();
        assert_eq!(sample.rows[0].values, ["1", "a\r\nb"]);
        let mut opts = options(&dir, invalid, valid);
        for (side, expected) in [("原表", InputSide::Left), ("新表", InputSide::Right)] {
            let failure = compare(&opts, &AtomicBool::new(false), |_| {}).unwrap_err();
            assert!(matches!(failure, Error::Decoding {
                side: Some(actual), encoding: codec, record: 3, byte: pos, ..
            } if actual == expected && codec == encoding && pos == byte as u64));
            let error = failure.to_string();
            assert!(!error.contains(dir.path().to_string_lossy().as_ref()));
            for hint in [
                side,
                encoding.label(),
                "第 3 条记录",
                &format!("第 {byte} 字节"),
            ] {
                assert!(error.contains(hint), "{hint} missing from {error}");
            }
            clean(&opts);
            std::mem::swap(&mut opts.left, &mut opts.right);
        }
    }
}

#[test]
fn bom_and_header_errors_keep_the_selected_encoding_and_input_identity() {
    let dir = tempfile::tempdir().unwrap();
    let valid = write(&dir, "ok", Utf8, "id,v");
    for raw in [b"\xff\xfeX\0".as_slice(), b"\0\0\xfe\xff", b"\xef\xbb"] {
        // The filename looks like a side label but must not determine the side.
        let file = write(&dir, "原表.csv", Utf8, raw);
        let mut opts = options(&dir, file, valid.clone());
        let check = |error: Error, expected| {
            assert!(matches!(error, Error::Decoding {
                side, encoding: Utf8, record: 1, byte: 1, ref message, ..
            } if side == expected && !message.contains("原表.csv")));
            let text = error.to_string();
            assert!(text.contains("原表.csv"));
            assert!(!text.contains(dir.path().to_string_lossy().as_ref()));
        };
        check(preview(&opts.left, 0).unwrap_err(), None);
        for side in [InputSide::Left, InputSide::Right] {
            check(
                compare(&opts, &AtomicBool::new(false), |_| {}).unwrap_err(),
                Some(side),
            );
            std::mem::swap(&mut opts.left, &mut opts.right);
        }
    }
}

#[test]
fn measures_the_decoded_logical_record_before_unescaping() {
    const LIMIT: usize = 4 << 20;
    let dir = tempfile::tempdir().unwrap();
    // Two source bytes expand to three UTF-8 bytes. Include both quotes
    // in the boundary and exclude the trailing CRLF.
    let mut raw = b"v\n\"".to_vec();
    for _ in 0..(LIMIT - 2) / 3 {
        raw.extend_from_slice(b"\xd6\xd0");
    }
    raw.extend_from_slice(b"xx\"\r\n");
    let input = write(&dir, "expanded", Gb18030, &raw);
    assert_eq!(
        preview(&input, 1).unwrap().rows[0].values[0].len(),
        LIMIT - 2
    );
    raw.insert(raw.len() - 3, b'x');
    fs::write(&input.path, raw).unwrap();
    assert!(
        preview(&input, 1)
            .unwrap_err()
            .to_string()
            .contains("4 MiB")
    );
    // More than 4 MiB on disk can be well within the decoded record limit.
    let text = format!("id\n{}", "0".repeat(LIMIT / 2 + 1));
    let input = write(&dir, "wide", Utf16Le, utf16(Utf16Le, &text));
    assert_eq!(
        preview(&input, 1).unwrap().rows[0].values[0].len(),
        LIMIT / 2 + 1
    );
}

#[test]
fn split_surrogates_cross_the_real_input_buffer_and_keep_progress_in_source_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let mut text = String::from("id,v\n1,");
    // After the BOM the high surrogate ends at exactly 256 KiB.
    text.push_str(&"x".repeat((256 << 10) / 2 - 2 - text.len()));
    text.push_str("🌲\r\n2,quoted\n");
    let a = write(&dir, "a", Utf16Le, utf16(Utf16Le, &text));
    let b = write(&dir, "b", Utf16Be, utf16(Utf16Be, &text));
    let opts = options(&dir, a, b);
    let mut progress = vec![];
    let result = compare(&opts, &AtomicBool::new(false), |p| progress.push(p)).unwrap();
    assert_eq!(result.summary.unchanged, 2);
    for (phase, input) in [
        (Phase::ReadLeft, &opts.left),
        (Phase::ReadRight, &opts.right),
    ] {
        let size = input.path.metadata().unwrap().len();
        let mut previous = 0;
        for p in progress.iter().filter(|p| p.phase == phase) {
            assert_eq!(p.total, size);
            assert!((previous..=size).contains(&p.done));
            previous = p.done;
        }
        assert_eq!(previous, size);
        assert!(preview(input, 1).unwrap().rows[0].values[1].ends_with('🌲'));
    }
}

#[test]
fn cleans_low_memory_runs_on_cancellation_and_malformed_final_units() {
    let dir = tempfile::tempdir().unwrap();
    let mut text = String::from("id,v\n");
    for i in (0..22000).rev() {
        writeln!(text, "{i:06},港口台灣🌲明細").unwrap();
    }
    let a = write(&dir, "a", Utf16Le, utf16(Utf16Le, &text));
    let mut bytes = utf16(Utf16Be, &text);
    let byte = bytes.len() + 1;
    bytes.push(0);
    let b = write(&dir, "b", Utf16Be, &bytes);
    let opts = options(&dir, a, b);
    let cancel = AtomicBool::new(false);
    let error = compare(&opts, &cancel, |p| {
        if p.phase == Phase::ReadRight {
            cancel.store(true, Ordering::Relaxed);
        }
    })
    .unwrap_err();
    assert!(matches!(error, Error::Cancelled));
    clean(&opts);
    cancel.store(false, Ordering::Relaxed);
    let message = compare(&opts, &cancel, |_| {}).unwrap_err().to_string();
    assert!(
        message.contains("第 22002 条记录") && message.contains(&format!("第 {byte} 字节")),
        "{message}"
    );
    clean(&opts);
    bytes.pop();
    fs::write(&opts.right.path, bytes).unwrap();
    let result = compare(&opts, &cancel, |_| {}).unwrap();
    assert_eq!(result.summary.unchanged, 22000);
    drop(result);
    clean(&opts);
}
