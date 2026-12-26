//! Versioned JSON wire format. Decode directly from the token stream so that
//! duplicate object members are rejected before they can overwrite each other.

use std::fmt;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::marker::PhantomData;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use serde::de::{self, MapAccess, SeqAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer, Serialize};
use tempfile::NamedTempFile;

use super::{RuleSet, Source, validate};
use crate::input::MAX_COLUMNS;
use crate::transfer::Transfer;
use crate::{ColumnPair, ColumnRules, Encoding, Error, Result, check_cancel};

const VERSION: u32 = 1;
const LIMIT: usize = 16 << 20;
const ENCODINGS: [(&str, Encoding); 5] = [
    ("utf-8", Encoding::Utf8),
    ("gb18030", Encoding::Gb18030),
    ("big5", Encoding::Big5),
    ("utf-16le", Encoding::Utf16Le),
    ("utf-16be", Encoding::Utf16Be),
];
const DELIMITERS: [(&str, Option<u8>); 5] = [
    ("auto", None),
    ("comma", Some(b',')),
    ("tab", Some(b'\t')),
    ("semicolon", Some(b';')),
    ("pipe", Some(b'|')),
];

// Share one schema between borrowed output slices and bounded input lists.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document<Names, Pairs> {
    version: u32,
    #[serde(deserialize_with = "object")]
    left: Side<Names>,
    #[serde(deserialize_with = "object")]
    right: Side<Names>,
    keys: Names,
    mappings: Pairs,
    ignored_left: Names,
    ignored_right: Names,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Side<Names> {
    encoding: String,
    delimiter: String,
    headers: Names,
}

// Serde structs normally also accept positional arrays. Require JSON objects
// for the document, each source, and each named mapping.
fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> std::result::Result<T, D::Error> {
    struct Object<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a JSON object")
        }
        fn visit_map<A: MapAccess<'de>>(self, map: A) -> std::result::Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }
    input.deserialize_map(Object(PhantomData))
}

#[derive(Deserialize)]
#[serde(transparent)]
struct Pair(#[serde(deserialize_with = "object")] ColumnPair);

struct List<T>(Vec<T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for List<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> std::result::Result<Self, D::Error> {
        struct Items<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Items<T> {
            type Value = List<T>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a bounded list of columns")
            }
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element()? {
                    if items.len() == MAX_COLUMNS {
                        return Err(de::Error::custom("too many columns"));
                    }
                    items.push(item);
                }
                Ok(List(items))
            }
        }
        input.deserialize_seq(Items(PhantomData))
    }
}

fn lookup<T: Copy>(choices: &[(&str, T)], name: &str) -> Option<T> {
    choices
        .iter()
        .find_map(|&(label, value)| (name == label).then_some(value))
}

fn name<T: PartialEq>(choices: &[(&str, T)], value: T) -> String {
    choices
        .iter()
        .find(|(_, v)| *v == value)
        .expect("validated format")
        .0
        .to_owned()
}

impl Side<List<String>> {
    fn source(self) -> Result<Source> {
        Ok(Source {
            encoding: lookup(&ENCODINGS, &self.encoding)
                .ok_or_else(|| Error::Invalid("规则包含不支持的输入编码".into()))?,
            delimiter: lookup(&DELIMITERS, &self.delimiter)
                .ok_or_else(|| Error::Invalid("规则包含不支持的分隔符".into()))?,
            headers: self.headers.0,
        })
    }
}

fn source_ref(source: &Source) -> Side<&[String]> {
    Side {
        encoding: name(&ENCODINGS, source.encoding),
        delimiter: name(&DELIMITERS, source.delimiter),
        headers: &source.headers,
    }
}

fn too_large() -> Error {
    Error::Invalid("规则 JSON 超过 16 MiB，请减少列数或缩短列名".into())
}

fn invalid_json(error: serde_json::Error) -> Error {
    // The raw JSON error may echo an untrusted key, value or path.
    Error::Invalid(format!(
        "规则 JSON 无效（第 {} 行，第 {} 列），请检查字段、重复项及每组最多 16,384 列的限制",
        error.line(),
        error.column()
    ))
}

pub(super) fn load(path: &Path) -> Result<RuleSet> {
    if !path.metadata()?.is_file() {
        return Err(Error::Invalid("请选择普通的规则文件".into()));
    }
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(Error::Invalid("请选择普通的规则文件".into()));
    }
    if meta.len() > LIMIT as u64 {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize + 1);
    Transfer::new(file, "读取规则")
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err(too_large());
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let mut parser = serde_json::Deserializer::from_slice(bytes);
    let doc: Document<List<String>, List<Pair>> = object(&mut parser).map_err(invalid_json)?;
    parser.end().map_err(invalid_json)?;
    if doc.version != VERSION {
        return Err(Error::Invalid(format!(
            "不支持规则版本 {}，请使用版本 {VERSION}",
            doc.version
        )));
    }
    let left = doc.left.source()?;
    let right = doc.right.source()?;
    let keys = doc.keys.0;
    let columns = ColumnRules {
        mappings: doc.mappings.0.into_iter().map(|p| p.0).collect(),
        ignored_left: doc.ignored_left.0,
        ignored_right: doc.ignored_right.0,
    };
    validate(&left.headers, &right.headers, &keys, &columns)?;
    Ok(RuleSet {
        left,
        right,
        keys,
        columns,
    })
}

struct Limited<W> {
    output: W,
    remaining: usize,
}

impl<W: Write> Write for Limited<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.remaining {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let written = self.output.write(bytes)?;
        self.remaining -= written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

pub(super) fn save(rules: &RuleSet, path: &Path, cancel: &AtomicBool) -> Result<()> {
    check_cancel(cancel)?;
    if path.file_name().is_none() || path.try_exists()? || path.is_symlink() {
        return Err(Error::Invalid(
            "请使用不存在的规则文件名，不会覆盖已有文件".into(),
        ));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let doc = Document {
        version: VERSION,
        left: source_ref(&rules.left),
        right: source_ref(&rules.right),
        keys: &rules.keys,
        mappings: &rules.columns.mappings,
        ignored_left: &rules.columns.ignored_left,
        ignored_right: &rules.columns.ignored_right,
    };
    let mut file = NamedTempFile::new_in(parent)?;
    {
        let mut writer = Limited {
            output: BufWriter::new(Transfer::new(file.as_file_mut(), "写入规则")),
            remaining: LIMIT,
        };
        serde_json::to_writer_pretty(&mut writer, &doc)
            .map_err(io::Error::from)
            .and_then(|()| writer.write_all(b"\n"))
            .and_then(|()| writer.flush())
            .map_err(|error| match error.kind() {
                io::ErrorKind::FileTooLarge => too_large(),
                _ => Error::Io(error),
            })?;
    }
    check_cancel(cancel)?;
    file.persist_noclobber(path).map_err(|error| error.error)?;
    Ok(())
}
