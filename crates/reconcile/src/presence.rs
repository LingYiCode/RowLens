//! Preserve field presence after column reordering and exclusions. The spool
//! already stores the original width, including ignored fields, for each row.
use crate::{Comparison, Difference, InputSide, Kind, Preview, Result, Row, pack, report};

/// A value can be present and still have zero bytes, including an unnamed
/// field beyond the original header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell<'a> {
    /// This side of the difference has no record, or the sample does not exist.
    Absent,
    /// The record exists but does not contain the requested field.
    Missing,
    Value(&'a str),
    Extra(&'a str),
}

impl<'a> Cell<'a> {
    pub fn value(self) -> Option<&'a str> {
        match self {
            Self::Value(value) | Self::Extra(value) => Some(value),
            Self::Missing | Self::Absent => None,
        }
    }
}

impl InputSide {
    fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }
}

/// Original field counts, before mapping or excluding columns. Every parsed
/// record has at least one field, leaving zero for the absent side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordWidths([u16; 2]);

impl RecordWidths {
    pub(crate) fn from_cells(left: &[u8], right: &[u8]) -> Self {
        // Called after pack::decode has validated each nonempty payload.
        Self([left, right].map(|cells| {
            if cells.is_empty() {
                0
            } else {
                pack::width(cells) as u16
            }
        }))
    }

    pub fn get(self, side: InputSide) -> Option<usize> {
        let width = self.0[side.index()];
        (width != 0).then_some(usize::from(width))
    }
}

/// A bounded page with immutable, paired row and width metadata.
#[derive(Debug, Default)]
pub struct ReviewPage {
    rows: Vec<Difference>,
    widths: Vec<RecordWidths>,
}

impl ReviewPage {
    pub fn rows(&self) -> &[Difference] {
        &self.rows
    }

    pub fn row(&self, index: usize) -> Option<(&Difference, RecordWidths)> {
        Some((self.rows.get(index)?, *self.widths.get(index)?))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&Difference, RecordWidths)> {
        self.rows.iter().zip(self.widths.iter().copied())
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

fn field(row: &Row, index: usize, named: usize) -> Cell<'_> {
    match row.values.get(index) {
        None => Cell::Missing,
        Some(value) if index < named => Cell::Value(value),
        Some(value) => Cell::Extra(value),
    }
}

impl Preview {
    /// Both indices are zero-based, in the original sample and header order.
    pub fn cell(&self, sample: usize, column: usize) -> Cell<'_> {
        self.rows
            .get(sample)
            .map_or(Cell::Absent, |row| field(row, column, self.headers.len()))
    }
}

impl Comparison {
    /// Like [Self::page], retaining source widths for [Self::cell]. Consume
    /// the actual page length before requesting the next offset.
    pub fn review_page(&self, kind: Option<Kind>, offset: u64, limit: usize) -> Result<ReviewPage> {
        let mut widths = Vec::new();
        let rows = report::page(self, kind, offset, limit, Some(&mut widths))?;
        Ok(ReviewPage { rows, widths })
    }

    /// Original zero-based source indices in the retained header order.
    pub fn source_columns(&self, side: InputSide) -> &[u16] {
        &self.source_columns[side.index()]
    }

    /// Missing retained columns in ascending projected order. An absent side
    /// has no record to annotate. Full or oversized records need no scan.
    pub fn missing_columns(
        &self,
        widths: RecordWidths,
        side: InputSide,
    ) -> impl Iterator<Item = usize> + '_ {
        let actual = widths.get(side).unwrap_or(usize::MAX);
        let indices = if actual < self.source_widths[side.index()] {
            self.source_columns(side)
        } else {
            &[]
        };
        indices
            .iter()
            .enumerate()
            .filter_map(move |(column, &source)| (usize::from(source) >= actual).then_some(column))
    }

    /// Read a projected field with the paired metadata from [ReviewPage::row].
    /// Unnamed extras follow the retained columns in source order.
    pub fn cell<'a>(
        &self,
        row: &'a Difference,
        widths: RecordWidths,
        side: InputSide,
        column: usize,
    ) -> Cell<'a> {
        let record = match side {
            InputSide::Left => &row.left,
            InputSide::Right => &row.right,
        };
        let (Some(record), Some(actual)) = (record, widths.get(side)) else {
            return Cell::Absent;
        };
        if self
            .source_columns(side)
            .get(column)
            .is_some_and(|&i| usize::from(i) >= actual)
        {
            return Cell::Missing;
        }
        field(record, column, self.headers.len())
    }
}
