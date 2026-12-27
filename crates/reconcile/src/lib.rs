//! Local, bounded-memory reconciliation for two text tables.
//!
//! Records are compared as text. In particular, `001` and `1` are distinct.
//! Dropping the final owner of a comparison removes its temporary index.

mod blocks;
mod columns;
mod encoding;
mod input;
mod merge;
mod monitor;
mod pack;
mod presence;
mod report;
mod rules;
mod runs;
mod space;
mod status;
mod transfer;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub use columns::{ColumnPair, ColumnRules, ColumnScope, ResolvedColumns, resolve_columns};
pub use encoding::Encoding;
pub use monitor::{StorageMonitor, StorageUsage};
pub use presence::{Cell, RecordWidths, ReviewPage};
pub use rules::{HeaderChange, RuleSet};
use serde::Serialize;
pub use space::{available_space, temporary_space};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputSide {
    Left,
    Right,
}

impl InputSide {
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "原表",
            Self::Right => "新表",
        }
    }
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("操作已取消")]
    Cancelled,
    #[error("{0}")]
    Invalid(String),
    /// Invalid source encoding. The record and physical byte are one-based.
    #[error("{name} 第 {record} 条记录，原文件第 {byte} 字节，{message}")]
    Decoding {
        /// Present for comparisons. A standalone preview has no side.
        side: Option<InputSide>,
        encoding: Encoding,
        record: u64,
        byte: u64,
        name: String,
        /// A short explanation without the file name or source text.
        message: String,
    },
    #[error("表头与规则不符，{}", rules::describe(.0))]
    RuleHeaders(Vec<HeaderChange>),
    #[error("文件操作失败：{0}")]
    Io(#[from] std::io::Error),
    #[error("CSV 读写失败：{0}")]
    Csv(#[from] csv::Error),
}

/// Recognize a full volume through application, filesystem and CSV error layers.
/// The CSV writer keeps its underlying I/O error in its kind, outside source().
pub fn storage_full(error: &(dyn std::error::Error + 'static)) -> bool {
    use std::io::ErrorKind;
    std::iter::successors(Some(error), |e| e.source()).any(|e| {
        let kind = if let Some(io) = e.downcast_ref::<std::io::Error>() {
            io.kind()
        } else if let Some(csv::ErrorKind::Io(io)) =
            e.downcast_ref::<csv::Error>().map(csv::Error::kind)
        {
            io.kind()
        } else {
            return false;
        };
        matches!(kind, ErrorKind::StorageFull | ErrorKind::QuotaExceeded)
    })
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Input {
    pub path: PathBuf,
    /// Comma, TAB, semicolon, or vertical bar. None detects from the header.
    pub delimiter: Option<u8>,
    /// Explicit per-file encoding. A BOM must agree with this selection.
    pub encoding: Encoding,
}

impl Input {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            delimiter: None,
            encoding: Encoding::Utf8,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub left: Input,
    pub right: Input,
    pub keys: Vec<String>,
    /// Approximate sort buffer budget in MiB. Excludes I/O and the current row.
    pub memory_mib: usize,
    pub temp_dir: Option<PathBuf>,
}

impl Options {
    pub fn new(left: Input, right: Input, keys: Vec<String>) -> Self {
        Self {
            left,
            right,
            keys,
            memory_mib: 48,
            temp_dir: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    /// Logical CSV record number. Headers are record 1.
    pub record: u64,
    /// Projected results keep empty placeholders for missing source fields.
    /// Use [Comparison::review_page] and [Comparison::cell] to distinguish
    /// them from present empty text. Previews keep the original field order.
    pub values: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Preview {
    pub headers: Vec<String>,
    pub rows: Vec<Row>,
    pub delimiter: u8,
    /// Original file size in bytes, including any BOM.
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum Kind {
    Added,
    Removed,
    Changed,
    Conflict,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Added => "新增",
            Self::Removed => "删除",
            Self::Changed => "修改",
            Self::Conflict => "待确认",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Difference {
    pub kind: Kind,
    pub left: Option<Row>,
    pub right: Option<Row>,
    /// Zero-based positions in Comparison::headers. Populated for Changed.
    pub changed: Vec<usize>,
    pub issue: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub left_rows: u64,
    pub right_rows: u64,
    pub added: u64,
    pub removed: u64,
    pub changed: u64,
    /// Number of individual source records requiring review, not key groups.
    pub conflicts: u64,
    pub unchanged: u64,
}

impl Summary {
    pub fn total_differences(&self) -> u64 {
        self.added + self.removed + self.changed + self.conflicts
    }

    pub fn count(&self, kind: Option<Kind>) -> u64 {
        match kind {
            None => self.total_differences(),
            Some(Kind::Added) => self.added,
            Some(Kind::Removed) => self.removed,
            Some(Kind::Changed) => self.changed,
            Some(Kind::Conflict) => self.conflicts,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Phase {
    ReadLeft,
    ReadRight,
    Merge,
    Export,
}

/// Per-phase counters, not a wall-clock estimate. Reads count original input
/// bytes. Merge counts record visits, including intermediate passes. Export
/// counts encoded records. Reaching the total can precede flush, verification
/// and publication. Only a successful return confirms completion.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Progress {
    pub phase: Phase,
    pub done: u64,
    pub total: u64,
    pub left_rows: u64,
    pub right_rows: u64,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.done as f64 / self.total as f64).min(1.0) as f32
        }
    }
}

#[derive(Debug)]
pub struct Comparison {
    /// Retained left names. Both sides use this projected column order.
    pub headers: Vec<String>,
    pub keys: Vec<String>,
    pub summary: Summary,
    /// Present only when explicit column rules were supplied.
    pub column_scope: Option<ColumnScope>,
    key_columns: Vec<usize>,
    source_widths: [usize; 2],
    source_columns: [Vec<u16>; 2],
    storage: monitor::Workspace,
}

/// Read only the header and a bounded sample of data records.
pub fn preview(input: &Input, limit: usize) -> Result<Preview> {
    input::preview(input, limit)
}

pub fn compare(
    options: &Options,
    cancel: &AtomicBool,
    progress: impl FnMut(Progress),
) -> Result<Comparison> {
    compare_with_rules(options, &ColumnRules::default(), cancel, progress)
}

/// Compare using explicit one-to-one mappings and per-input exclusions.
/// Keys always use original left names. Malformed rows retain any unnamed
/// extra fields for manual review, so exclusions do not provide redaction.
pub fn compare_with_rules(
    options: &Options,
    rules: &ColumnRules,
    cancel: &AtomicBool,
    progress: impl FnMut(Progress),
) -> Result<Comparison> {
    merge::compare(
        options,
        merge::Binding::Manual(rules),
        None,
        cancel,
        progress,
    )
}

/// Require the saved key order and input formats. Compare by exact column
/// names after rechecking the full headers on the same open file handles.
pub fn compare_with_profile(
    options: &Options,
    profile: &RuleSet,
    cancel: &AtomicBool,
    progress: impl FnMut(Progress),
) -> Result<Comparison> {
    merge::compare(
        options,
        merge::Binding::Saved(profile),
        None,
        cancel,
        progress,
    )
}

impl Comparison {
    /// None includes all differences. The offset is zero-based within the filter.
    /// Pages stop at the requested size or the page memory limit, whichever comes first.
    pub fn page(&self, kind: Option<Kind>, offset: u64, limit: usize) -> Result<Vec<Difference>> {
        report::page(self, kind, offset, limit, None)
    }

    /// Translate a zero-based list position between filters, keeping the exact
    /// record even when its key occurs more than once. Returns None for an
    /// out-of-range position or a record excluded by the destination filter.
    /// Reads only the offset indexes, never row data or source files.
    pub fn map_position(
        &self,
        from: Option<Kind>,
        position: u64,
        to: Option<Kind>,
    ) -> Result<Option<u64>> {
        report::map_position(self, from, position, to)
    }

    /// Locate exact text values for one or more leading columns of [Self::keys].
    /// Empty strings match empty fields. Omitted trailing columns match any value.
    /// The returned half-open range uses the same filter and offsets as [Self::page].
    /// Returns `None` for no match and an error for zero or too many columns.
    pub fn find_key(
        &self,
        kind: Option<Kind>,
        values: &[String],
    ) -> Result<Option<std::ops::Range<u64>>> {
        report::find_key(self, kind, values)
    }

    /// Stream records to a new UTF-8 BOM CSV. Refuses to overwrite existing paths.
    /// Set safe to prefix spreadsheet formula-like cells with an apostrophe.
    pub fn export_csv(
        &self,
        path: &Path,
        kind: Option<Kind>,
        safe: bool,
        cancel: &AtomicBool,
        progress: impl FnMut(Progress),
    ) -> Result<()> {
        report::export(self, path, kind, safe, cancel, progress)
    }
}
