//! Portable, header-bound reconciliation settings. No paths or source rows
//! belong to the model. The on-disk format is isolated in wire.

mod wire;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::columns::header_index;
use crate::input::{MAX_BYTES, Table};
use crate::{ColumnRules, Encoding, Error, Input, InputSide, Options, Result, resolve_columns};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Source {
    encoding: Encoding,
    delimiter: Option<u8>,
    headers: Vec<String>,
}

impl Source {
    fn input(&self, path: PathBuf) -> Input {
        Input {
            path,
            delimiter: self.delimiter,
            encoding: self.encoding,
        }
    }
}

/// A validated, reusable comparison setup. Header order may change between runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleSet {
    left: Source,
    right: Source,
    keys: Vec<String>,
    columns: ColumnRules,
}

/// Names are complete, in template order for missing columns and current file
/// order for additions. Both sides can change in the same comparison.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderChange {
    pub side: InputSide,
    pub missing: Vec<String>,
    pub added: Vec<String>,
}

impl RuleSet {
    /// Capture the selected formats and decoded headers, never the file paths.
    /// The JSON file limit applies to load and save, not in-memory settings.
    pub fn capture(
        left: &Input,
        right: &Input,
        left_headers: &[String],
        right_headers: &[String],
        keys: &[String],
        columns: &ColumnRules,
    ) -> Result<Self> {
        validate(left_headers, right_headers, keys, columns)?;
        let source = |input: &Input, headers: &[String]| -> Result<Source> {
            if input.delimiter.is_some_and(|d| !b",\t;|".contains(&d)) {
                return Err(Error::Invalid("规则分隔符无效".into()));
            }
            Ok(Source {
                encoding: input.encoding,
                delimiter: input.delimiter,
                headers: headers.to_vec(),
            })
        };
        Ok(Self {
            left: source(left, left_headers)?,
            right: source(right, right_headers)?,
            keys: keys.to_vec(),
            columns: columns.clone(),
        })
    }

    /// Save settings from decoded headers without reading the data records.
    pub fn from_files(
        left: &Input,
        right: &Input,
        keys: &[String],
        columns: &ColumnRules,
    ) -> Result<Self> {
        let a = Table::open(left, Some(InputSide::Left))?.headers;
        let b = Table::open(right, Some(InputSide::Right))?.headers;
        Self::capture(left, right, &a, &b, keys, columns)
    }

    /// Read and check the two headers only. A later comparison must recheck
    /// its own handles because either file can change after this preflight.
    pub fn check_files(&self, left: impl Into<PathBuf>, right: impl Into<PathBuf>) -> Result<()> {
        let (left, right) = self.inputs(left, right);
        let a = Table::open(&left, Some(InputSide::Left))?.headers;
        let b = Table::open(&right, Some(InputSide::Right))?.headers;
        self.check_headers(&a, &b)
    }

    /// Identical name sets cannot distinguish a reversal of the two files.
    pub fn same_headers(&self) -> bool {
        if self.left.headers.len() != self.right.headers.len() {
            return false;
        }
        let left: HashSet<_> = self.left.headers.iter().collect();
        self.right.headers.iter().all(|name| left.contains(name))
    }

    pub(crate) fn check_options(&self, options: &Options) -> Result<()> {
        if options.keys != self.keys {
            return Err(Error::Invalid("主键或键顺序与规则不符".into()));
        }
        for (side, input) in [
            (InputSide::Left, &options.left),
            (InputSide::Right, &options.right),
        ] {
            if self.encoding(side) != input.encoding || self.delimiter(side) != input.delimiter {
                return Err(Error::Invalid(format!(
                    "{}编码或分隔符与规则不符",
                    side.label()
                )));
            }
        }
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self> {
        wire::load(path)
    }

    /// Publish a complete UTF-8 JSON file without replacing an existing path.
    pub fn save(&self, path: &Path) -> Result<()> {
        self.save_with_cancel(path, &AtomicBool::new(false))
    }

    /// A cancellation observed before publication discards the temporary file.
    pub fn save_with_cancel(&self, path: &Path, cancel: &AtomicBool) -> Result<()> {
        wire::save(self, path, cancel)
    }

    pub fn inputs(&self, left: impl Into<PathBuf>, right: impl Into<PathBuf>) -> (Input, Input) {
        (self.left.input(left.into()), self.right.input(right.into()))
    }

    pub fn keys(&self) -> &[String] {
        &self.keys
    }

    pub fn columns(&self) -> &ColumnRules {
        &self.columns
    }

    fn side(&self, side: InputSide) -> &Source {
        match side {
            InputSide::Left => &self.left,
            InputSide::Right => &self.right,
        }
    }

    pub fn encoding(&self, side: InputSide) -> Encoding {
        self.side(side).encoding
    }

    pub fn delimiter(&self, side: InputSide) -> Option<u8> {
        self.side(side).delimiter
    }

    pub fn headers(&self, side: InputSide) -> &[String] {
        &self.side(side).headers
    }

    /// Check the complete input schemas, including ignored and automatically
    /// matched fields. A newly added name on both sides still changes scope.
    pub fn check_headers(&self, left: &[String], right: &[String]) -> Result<()> {
        let mut changes = Vec::new();
        for (side, actual) in [(InputSide::Left, left), (InputSide::Right, right)] {
            let expected = self.headers(side);
            if actual == expected {
                continue;
            }
            let current = header_index(actual)
                .map_err(|message| Error::Invalid(format!("{}{message}", side.label())))?;
            let saved: HashSet<_> = expected.iter().map(String::as_str).collect();
            let missing: Vec<_> = expected
                .iter()
                .filter(|s| !current.contains_key(s.as_str()))
                .cloned()
                .collect();
            let added: Vec<_> = actual
                .iter()
                .filter(|s| !saved.contains(s.as_str()))
                .cloned()
                .collect();
            if !missing.is_empty() || !added.is_empty() {
                changes.push(HeaderChange {
                    side,
                    missing,
                    added,
                });
            }
        }
        if changes.is_empty() {
            Ok(())
        } else {
            Err(Error::RuleHeaders(changes))
        }
    }
}

fn validate(
    left: &[String],
    right: &[String],
    keys: &[String],
    columns: &ColumnRules,
) -> Result<()> {
    if keys.is_empty() {
        return Err(Error::Invalid("规则必须包含至少一列主键".into()));
    }
    for names in [left, right] {
        let bytes = names.iter().map(String::len).sum::<usize>() + names.len().saturating_sub(1);
        if bytes > MAX_BYTES {
            return Err(Error::Invalid("规则中的单侧表头超过 4 MiB".into()));
        }
    }
    resolve_columns(left, right, keys, columns)?;
    Ok(())
}

pub(crate) fn describe(changes: &[HeaderChange]) -> String {
    let mut parts = Vec::new();
    for change in changes {
        for (label, names) in [("缺少", &change.missing), ("新增", &change.added)] {
            if let Some(first) = names.first() {
                let sample: String = first.chars().take(80).collect();
                parts.push(format!(
                    "{}{label} {} 列（如「{sample}」）",
                    change.side.label(),
                    names.len()
                ));
            }
        }
    }
    parts.join("，")
}
