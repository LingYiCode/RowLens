//! Temporary records use a sort tag (length-prefixed composite key, side,
//! record number) and a separate payload (source width, flags, field bytes).
//! Equality compares complete encoded payloads, never a digest.

use crate::input::{MAX_BYTES, MAX_COLUMNS, Table};
use crate::{Error, Result, Row};

pub(crate) const TAG_SUFFIX: usize = 9;
const EMPTY_KEY: u8 = 1;
const WRONG_WIDTH: u8 = 2;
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
        // Validate the original row first. Even a missing ignored column
        // makes the source record structurally invalid.
        let mut flags = if t.len() == t.headers.len() {
            0
        } else {
            WRONG_WIDTH
        };
        self.tag.clear();
        for &index in keys {
            let value = t.field(columns[index]);
            if value.is_empty()
                || (value[0] <= b' ' || !value[0].is_ascii())
                    && std::str::from_utf8(value).is_ok_and(|s| s.trim().is_empty())
            {
                flags |= EMPTY_KEY;
            }
            self.tag
                .extend_from_slice(&(value.len() as u32).to_be_bytes());
            self.tag.extend_from_slice(value);
        }
        self.tag.push(is_right as u8);
        self.tag.extend_from_slice(&t.record.to_be_bytes());
        self.cells.clear();
        self.cells
            .extend_from_slice(&(t.len() as u16).to_le_bytes());
        self.cells.push(flags);
        for &index in columns {
            put_field(&mut self.cells, t.field(index));
        }
        // Only fields beyond the original header are unnamed extras.
        // Starting at the projected width would reintroduce ignored values.
        for extra in t.headers.len()..t.len() {
            put_field(&mut self.cells, t.field(extra));
        }
    }

    pub(crate) fn record(&self) -> u64 {
        u64::from_be_bytes(self.tag[self.tag.len() - 8..].try_into().unwrap())
    }

    pub(crate) fn invalid(&self) -> bool {
        self.cells[2] != 0
    }

    pub(crate) fn same_values(&self, other: &Self) -> bool {
        // Original widths can differ even for two valid rows. Only compare
        // the projected length-prefixed text, after the two widths and flags.
        self.cells[3..] == other.cells[3..]
    }
}

pub(crate) fn empty_key(cells: &[u8]) -> bool {
    cells[2] & EMPTY_KEY != 0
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

fn take_field<'a>(buf: &mut &'a [u8]) -> Option<&'a [u8]> {
    let mut len = 0usize;
    for shift in [0, 7, 14, 21] {
        let (&b, rest) = buf.split_first()?;
        *buf = rest;
        len |= ((b & 127) as usize) << shift;
        if b & 128 == 0 {
            let (value, rest) = buf.split_at_checked(len)?;
            *buf = rest;
            return Some(value);
        }
    }
    None
}

/// A partial row can suffice for a decision. Return None if a required field
/// is incomplete so the caller can retry with the entire payload.
pub(crate) fn compare_key(
    cells: &[u8],
    columns: &[usize],
    values: &[String],
) -> Option<std::cmp::Ordering> {
    // Columns may appear in a different order from the sort key. Borrow fields
    // up to the last requested column without decoding the rest of the row.
    let mut buf = cells.get(3..)?;
    let mut fields = Vec::new();
    for (&column, value) in columns.iter().zip(values) {
        while fields.len() <= column {
            fields.push(take_field(&mut buf)?);
        }
        let field = fields[column];
        // Packet::encode orders each component by big-endian byte length first.
        let order = field
            .len()
            .cmp(&value.len())
            .then_with(|| field.cmp(value.as_bytes()));
        if !order.is_eq() {
            return Some(order);
        }
    }
    Some(std::cmp::Ordering::Equal)
}

pub(crate) fn decode(
    cells: &[u8],
    record: u64,
    projected: usize,
    source_width: usize,
) -> Result<Row> {
    // Missing projected fields have empty placeholders. Extras belong only
    // to records wider than this particular input's original header.
    let actual = width(cells);
    if !(1..=MAX_COLUMNS).contains(&actual)
        || projected > source_width
        || source_width > MAX_COLUMNS
    {
        return Err(bad_index());
    }
    let count = projected + actual.saturating_sub(source_width);
    let mut buf = &cells[3..];
    let mut values = Vec::with_capacity(count);
    for _ in 0..count {
        let value = take_field(&mut buf).ok_or_else(bad_index)?;
        values.push(String::from_utf8(value.to_vec()).map_err(|_| bad_index())?);
    }
    if !buf.is_empty() {
        return Err(bad_index());
    }
    Ok(Row { record, values })
}
