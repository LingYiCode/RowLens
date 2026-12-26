//! Temporary records use a sort tag (length-prefixed composite key, side,
//! record number) and a separate payload (width, key validity, field bytes).
//! Equality compares complete encoded payloads, never a digest.

use crate::input::{MAX_BYTES, MAX_COLUMNS, Table};
use crate::{Error, Result, Row};

pub(crate) const TAG_SUFFIX: usize = 9;
pub(crate) const MAX_PACKED: usize = MAX_BYTES + 4 * MAX_COLUMNS + 16;

#[derive(Default)]
pub(crate) struct Packet {
    pub(crate) tag: Vec<u8>,
    pub(crate) cells: Vec<u8>,
}

pub(crate) fn bad_index() -> Error {
    Error::Invalid("临时索引无效，请重新对账".into())
}

pub(crate) fn key(tag: &[u8]) -> &[u8] {
    &tag[..tag.len() - TAG_SUFFIX]
}

pub(crate) fn right(tag: &[u8]) -> bool {
    tag[tag.len() - TAG_SUFFIX] == 1
}

impl Packet {
    pub(crate) fn encode(&mut self, t: &Table, columns: &[usize], keys: &[usize], is_right: bool) {
        self.tag.clear();
        let mut missing_key = false;
        for &index in keys {
            let value = t.field(columns[index]);
            missing_key |= value.is_empty()
                || (value[0] <= b' ' || !value[0].is_ascii())
                    && std::str::from_utf8(value).is_ok_and(|s| s.trim().is_empty());
            self.tag
                .extend_from_slice(&(value.len() as u32).to_be_bytes());
            self.tag.extend_from_slice(value);
        }
        self.tag.push(is_right as u8);
        self.tag.extend_from_slice(&t.record.to_be_bytes());
        self.cells.clear();
        self.cells
            .extend_from_slice(&(t.len() as u16).to_le_bytes());
        self.cells.push(missing_key as u8);
        for &index in columns {
            put_field(&mut self.cells, t.field(index));
        }
        // Preserve over-wide records for manual review after the named columns.
        for extra in columns.len()..t.len() {
            put_field(&mut self.cells, t.field(extra));
        }
    }

    pub(crate) fn record(&self) -> u64 {
        u64::from_be_bytes(self.tag[self.tag.len() - 8..].try_into().unwrap())
    }

    pub(crate) fn invalid(&self, expected: usize) -> bool {
        width(&self.cells) != expected || self.cells[2] != 0
    }
}

fn put_field(data: &mut Vec<u8>, value: &[u8]) {
    let mut len = value.len();
    while len >= 128 {
        data.push((len as u8) | 128);
        len >>= 7;
    }
    data.push(len as u8);
    data.extend_from_slice(value);
}

pub(crate) fn width(cells: &[u8]) -> usize {
    u16::from_le_bytes([cells[0], cells[1]]) as usize
}

pub(crate) fn decode(cells: &[u8], record: u64, expected: usize) -> Result<Row> {
    let count = width(cells).max(expected);
    if count > MAX_COLUMNS {
        return Err(bad_index());
    }
    let mut buf = &cells[3..];
    let mut values = Vec::with_capacity(count);
    for _ in 0..count {
        let mut len = 0usize;
        let mut shift = 0;
        loop {
            let Some((&b, rest)) = buf.split_first() else {
                return Err(bad_index());
            };
            buf = rest;
            len |= ((b & 127) as usize) << shift;
            if b & 128 == 0 {
                break;
            }
            shift += 7;
            if shift > 21 {
                return Err(bad_index());
            }
        }
        let (value, rest) = buf.split_at_checked(len).ok_or_else(bad_index)?;
        values.push(String::from_utf8(value.to_vec()).map_err(|_| bad_index())?);
        buf = rest;
    }
    if !buf.is_empty() {
        return Err(bad_index());
    }
    Ok(Row { record, values })
}
