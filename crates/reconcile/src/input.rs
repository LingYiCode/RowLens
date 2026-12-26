//! Bounded, strict reader. A malformed quote can swallow subsequent records,
//! so ambiguous framing is a file error. A wrong field count is a row issue.

use std::fs::File;
use std::io::BufReader;
use std::ops::Range;
use std::time::SystemTime;

use memchr::{memchr, memchr_iter, memchr3};

use crate::encoding::{Encoding, ReadError, TextReader, invalid_byte};
use crate::transfer::Transfer;
use crate::{Error, Input, InputSide, Preview, Result, Row};

/// Logical size in UTF-8, before unescaping fields and excluding the line ending.
pub(crate) const MAX_BYTES: usize = 4 << 20;
pub(crate) const MAX_COLUMNS: usize = 16_384;
pub(crate) const PAGE_BUDGET: usize = 16 << 20;
const DELIMITERS: [u8; 4] = *b",\t;|";

pub(crate) struct Table {
    reader: TextReader<BufReader<Transfer>>,
    path: std::path::PathBuf,
    source: Source,
    pub(crate) headers: Vec<String>,
    pub(crate) bytes: u64,
    pub(crate) record: u64,
    modified: Option<SystemTime>,
    delimiter: u8,
    data: Vec<u8>,
    fields: Vec<Range<usize>>,
}

struct Source {
    side: Option<InputSide>,
    name: String,
    encoding: Encoding,
}

impl Source {
    fn error(&self, record: u64, error: ReadError) -> Error {
        match error {
            ReadError::Io(io) => Error::Io(io),
            ReadError::Decoding { byte, message } => Error::Decoding {
                side: self.side,
                encoding: self.encoding,
                name: self.name.clone(),
                record,
                byte,
                message,
            },
        }
    }
}

impl Table {
    pub(crate) fn open(input: &Input, side: Option<InputSide>) -> Result<Self> {
        let path = &input.path;
        let encoding = input.encoding;
        let label = match side {
            Some(InputSide::Left) => "原表 ",
            Some(InputSide::Right) => "新表 ",
            None => "",
        };
        let filename = path.file_name().unwrap_or_default().to_string_lossy();
        let name = format!("{label}{filename}（{}）", encoding.label());
        if input.delimiter.is_some_and(|d| !DELIMITERS.contains(&d)) {
            return Err(Error::Invalid("分隔符须为逗号、制表符、分号或竖线".into()));
        }
        // Opening a FIFO for reading can block before we get a file handle.
        // Check the path first, then validate the actual handle as well.
        let info = path
            .metadata()
            .map_err(|e| Error::Invalid(format!("无法打开 {name}，{e}")))?;
        if !info.is_file() {
            return Err(Error::Invalid(format!("{name} 不是普通文件")));
        }
        let file = File::open(path).map_err(|e| Error::Invalid(format!("无法打开 {name}，{e}")))?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(Error::Invalid(format!("{name} 不是普通文件")));
        }
        let source = Source {
            side,
            name,
            encoding,
        };
        let file = BufReader::with_capacity(256 * 1024, Transfer::new(file, "输入文件读取"));
        let reader = TextReader::new(file, encoding).map_err(|error| source.error(1, error))?;
        let mut t = Self {
            reader,
            source,
            path: path.clone(),
            headers: Vec::new(),
            bytes: meta.len(),
            record: 0,
            modified: meta.modified().ok(),
            delimiter: input.delimiter.unwrap_or_default(),
            data: Vec::new(),
            fields: Vec::new(),
        };
        if !t.next()? {
            return Err(Error::Invalid(format!("{} 没有表头", t.source.name)));
        }
        t.headers = t.row().values;
        crate::columns::header_index(&t.headers).map_err(|e| t.invalid(e))?;
        Ok(t)
    }

    pub(crate) fn offset(&self) -> u64 {
        self.reader.offset
    }

    pub(crate) fn verify_unchanged(&self) -> Result<()> {
        let meta = self.path.metadata()?;
        if self.bytes != meta.len()
            || self.modified != meta.modified().ok()
            || self.bytes != self.offset()
        {
            return Err(Error::Invalid(format!(
                "{} 在读取期间发生变化，请重新对账",
                self.source.name
            )));
        }
        Ok(())
    }

    fn invalid(&self, message: impl std::fmt::Display) -> Error {
        Error::Invalid(format!(
            "{} 第 {} 条记录，{message}",
            self.source.name, self.record
        ))
    }

    /// Read a complete logical record, skipping physical blank lines. Runs of
    /// doubled quotes toggle twice, including when they cross buffer boundaries.
    fn read_record(&mut self) -> Result<bool> {
        self.data.clear();
        let mut in_quotes = false;
        let mut start = self.offset();
        loop {
            let buf = self
                .reader
                .fill_buf()
                .map_err(|error| self.source.error(self.record, error))?;
            if buf.is_empty() {
                break;
            }
            let mut end = 0;
            while let Some(hit) = memchr3(b'"', b'\r', b'\n', &buf[end..]) {
                end += hit;
                if buf[end] == b'"' {
                    in_quotes = !in_quotes;
                } else if !in_quotes {
                    break;
                }
                end += 1;
            }
            let complete = end < buf.len() && !in_quotes && matches!(buf[end], b'\r' | b'\n');
            if !complete {
                end = buf.len();
            }
            if self.data.len() + end > MAX_BYTES {
                return Err(self.invalid("单条记录按 UTF-8 计超过 4 MiB，请检查引号或拆分长字段"));
            }
            self.data.extend_from_slice(&buf[..end]);
            let mut n = end;
            if complete {
                n += 1;
                if buf[end] == b'\r' && buf.get(n) == Some(&b'\n') {
                    n += 1;
                }
            }
            self.reader.consume(n);
            if complete {
                if !self.data.is_empty() {
                    break;
                }
                start = self.offset();
            }
        }
        if self.source.encoding == Encoding::Utf8
            && let Err(error) = std::str::from_utf8(&self.data)
        {
            return Err(self.source.error(
                self.record,
                invalid_byte(start + error.valid_up_to() as u64),
            ));
        }
        if in_quotes {
            return Err(self.invalid("引号未闭合，无法确定记录边界"));
        }
        Ok(!self.data.is_empty())
    }

    pub(crate) fn next(&mut self) -> Result<bool> {
        self.record += 1;
        if !self.read_record()? {
            self.record -= 1;
            return Ok(false);
        }
        if self.delimiter == 0 {
            self.delimiter = detect(&self.data);
        }
        self.fields.clear();
        if memchr(b'"', &self.data).is_some() {
            self.quoted_fields()?;
        } else {
            let mut start = 0;
            for end in memchr_iter(self.delimiter, &self.data) {
                if self.fields.len() == MAX_COLUMNS - 1 {
                    return Err(self.invalid("字段数超过 16,384"));
                }
                self.fields.push(start..end);
                start = end + 1;
            }
            self.fields.push(start..self.data.len());
        }
        Ok(true)
    }

    /// Remove enclosing quotes and undo doubled quotes in place. Field slices
    /// remain valid until next() replaces the reusable record buffer.
    fn quoted_fields(&mut self) -> Result<()> {
        let mut start = 0;
        loop {
            if self.fields.len() == MAX_COLUMNS {
                return Err(self.invalid("字段数超过 16,384"));
            }
            let end;
            if self.data.get(start) == Some(&b'"') {
                let mut read = start + 1;
                let mut write = start;
                loop {
                    let Some(n) = memchr(b'"', &self.data[read..]) else {
                        return Err(self.invalid("引号未闭合"));
                    };
                    self.data.copy_within(read..read + n, write);
                    read += n + 1;
                    write += n;
                    if self.data.get(read) == Some(&b'"') {
                        self.data[write] = b'"';
                        write += 1;
                        read += 1;
                    } else {
                        break;
                    }
                }
                if read < self.data.len() && self.data[read] != self.delimiter {
                    return Err(self.invalid("字段结束引号后应为分隔符或行尾"));
                }
                end = read;
                self.fields.push(start..write);
            } else {
                end = memchr(self.delimiter, &self.data[start..])
                    .map_or(self.data.len(), |n| n + start);
                if memchr(b'"', &self.data[start..end]).is_some() {
                    return Err(self.invalid("未加引号的字段中包含双引号"));
                }
                self.fields.push(start..end);
            }
            if end == self.data.len() {
                break;
            }
            start = end + 1;
        }
        Ok(())
    }

    pub(crate) fn len(&self) -> usize {
        self.fields.len()
    }

    pub(crate) fn field(&self, index: usize) -> &[u8] {
        self.fields
            .get(index)
            .map_or(&[], |r| &self.data[r.clone()])
    }

    fn row(&self) -> Row {
        let values = self
            .fields
            .iter()
            .map(|r| {
                // Only ASCII quote escapes have changed since UTF-8 validation.
                String::from_utf8(self.data[r.clone()].to_vec()).expect("validated field")
            })
            .collect();
        Row {
            record: self.record,
            values,
        }
    }
}

fn detect(record: &[u8]) -> u8 {
    let mut quoted = false;
    let mut scores = [0usize; DELIMITERS.len()];
    for byte in record {
        if *byte == b'"' {
            quoted = !quoted;
        } else if !quoted && let Some(index) = DELIMITERS.iter().position(|d| d == byte) {
            scores[index] += 1;
        }
    }
    let best = *scores.iter().max().unwrap();
    DELIMITERS[scores.iter().position(|n| *n == best).unwrap()]
}

pub(crate) fn preview(input: &Input, limit: usize) -> Result<Preview> {
    let mut t = Table::open(input, None)?;
    let mut rows = Vec::new();
    let mut budget = PAGE_BUDGET;
    while rows.len() < limit && t.next()? {
        let size = size_of::<Row>() + t.data.len() + t.fields.len() * size_of::<String>();
        if size > budget {
            break;
        }
        rows.push(t.row());
        budget -= size;
    }
    Ok(Preview {
        headers: t.headers,
        rows,
        delimiter: t.delimiter,
        bytes: t.bytes,
    })
}
