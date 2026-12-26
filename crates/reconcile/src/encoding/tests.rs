use std::io::{BufReader, Cursor};

use super::{Encoding, TextReader};
use Encoding::{Big5, Gb18030, Utf8, Utf16Be, Utf16Le};

fn check_splits(encoding: Encoding, source: &[u8], expected: &str, bad_byte: Option<usize>) {
    for chunk in 1..=source.len() + 1 {
        let raw = BufReader::with_capacity(chunk, Cursor::new(source));
        let mut reader = TextReader::new(raw, encoding).unwrap();
        if let Some(decoded) = &mut reader.decoded {
            // Exercise repeated OutputFull, even for a single four-byte scalar.
            decoded.buffer = vec![0; 5].into_boxed_slice();
        }
        let mut output = Vec::new();
        let mut last = 0;
        loop {
            match reader.fill_buf() {
                Ok([]) => {
                    assert!(bad_byte.is_none());
                    assert_eq!(reader.offset as usize, source.len());
                    assert!(reader.fill_buf().unwrap().is_empty());
                    break;
                }
                Ok(bytes) => {
                    // Leave part of the output unconsumed on each call.
                    let n = bytes.len().min(2);
                    output.extend_from_slice(&bytes[..n]);
                    reader.consume(n);
                    assert!((last..=source.len() as u64).contains(&reader.offset));
                    last = reader.offset;
                }
                Err(error) => {
                    let msg = error.to_string();
                    assert!(
                        msg.contains(&format!("第 {} 字节", bad_byte.unwrap())),
                        "{msg}"
                    );
                    assert_eq!(reader.fill_buf().unwrap_err().to_string(), msg);
                    break;
                }
            }
        }
        assert_eq!(output, expected.as_bytes(), "{encoding:?}, chunk={chunk}");
    }
}

#[test]
fn splits_multibyte_text_code_units_and_surrogates_without_replacement() {
    check_splits(Utf8, b"\xef\xbb\xbf\xef\xbb\xbf\0", "\u{feff}\0", None);
    check_splits(
        Gb18030,
        b"\x81\x7c\x94\x39\xb4\x38\x95\x32\x82\x36\xd6\xd0\xce\xc4\x84\x31\xa4\x37\x84\x31\x95\x33\0",
        "亅🌲𠀀中文\u{fffd}\u{feff}\0",
        None,
    );
    // Big5 88 62 maps to two scalars, which must stay decomposed.
    check_splits(Big5, b"\xa1|\xa5x\xc6W\x88b", "﹄台灣Ê\u{304}", None);
    check_splits(
        Utf16Le,
        b"\xff\xfe\x22\x4e\x3c\xd8\x32\xdf\xff\xfe\xfd\xff\0\0",
        "丢🌲\u{feff}\u{fffd}\0",
        None,
    );
    check_splits(
        Utf16Be,
        b"\xfe\xff\x4e\x22\xd8\x3c\xdf\x32\xfe\xff\xff\xfd\0\0",
        "丢🌲\u{feff}\u{fffd}\0",
        None,
    );
    check_splits(Utf16Le, b"a\0", "a", None);
    check_splits(Utf16Be, b"\0a", "a", None);
    // An incomplete UTF-8 signature is valid text in both of these encodings.
    check_splits(Gb18030, b"\xef\xbb", "\u{9518}", None);
    check_splits(Big5, b"\xef\xbb", "\u{569c}", None);
}

#[test]
fn reports_the_first_bad_source_byte_after_delivering_the_valid_prefix() {
    for tail in [
        b"\xff".as_slice(),
        b"\x81",
        b"\x81\x30",
        b"\x81\x30\x81",
        b"\x81\x30\x81!",
    ] {
        check_splits(
            Gb18030,
            &[b"a\nb\r\n".as_slice(), tail].concat(),
            "a\nb\r\n",
            Some(6),
        );
    }
    check_splits(Big5, b"1,\xa5x\n2,\xa1,", "1,台\n2,", Some(8));
    check_splits(Utf16Le, b"\xff\xfe\0", "", Some(3));
    check_splits(Utf16Le, b"\xff\xfea\0\0\xd8b\0", "a", Some(5));
    check_splits(Utf16Be, b"\xfe\xff\0a\xdc\0", "a", Some(5));
    check_splits(Utf16Be, b"\x00a\xd8\x00", "a", Some(3));
}

#[test]
fn reads_complete_signatures_even_when_the_first_read_is_short() {
    for selected in Encoding::ALL {
        for chunk in 1..=5 {
            for (source, actual) in [
                (b"\xef\xbb\xbfA".as_slice(), Some(Utf8)),
                (b"\xff\xfeA\0", Some(Utf16Le)),
                (b"\xfe\xff\0A", Some(Utf16Be)),
                (b"\xff\xfe\0\0", None),
                (b"\0\0\xfe\xff", None),
            ] {
                let raw = BufReader::with_capacity(chunk, Cursor::new(source));
                let result = TextReader::new(raw, selected);
                if actual == Some(selected) {
                    assert!(result.is_ok());
                } else {
                    let message = result.err().unwrap().to_string();
                    assert!(message.contains(actual.map_or("UTF-32", Encoding::label)));
                }
            }
        }
    }
}

#[test]
fn utf8_is_borrowed_directly_from_the_input_buffer() {
    let text = b"\xef\xbb\xbfid,value\n";
    let mut reader = TextReader::new(Cursor::new(text), Utf8).unwrap();
    assert!(reader.decoded.is_none());
    assert_eq!(reader.fill_buf().unwrap().as_ptr(), text[3..].as_ptr());
    assert_eq!(reader.offset, 3);
}
