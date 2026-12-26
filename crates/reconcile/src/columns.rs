//! Resolve names once per header, before allocating scratch files or reading data.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::input::MAX_COLUMNS;
use crate::{Error, Result};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnPair {
    pub left: String,
    pub right: String,
}

/// Explicit exceptions to exact, one-to-one name matching. Each ignored name
/// belongs to just one input. An empty set of rules requires identical names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnRules {
    pub mappings: Vec<ColumnPair>,
    pub ignored_left: Vec<String>,
    pub ignored_right: Vec<String>,
}

impl ColumnRules {
    pub fn is_empty(&self) -> bool {
        self.mappings.is_empty() && self.ignored_left.is_empty() && self.ignored_right.is_empty()
    }
}

/// Complete, auditable scope for a comparison with explicit rules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ColumnScope {
    /// Includes automatically paired columns in retained left-header order.
    pub pairs: Vec<ColumnPair>,
    pub ignored_left: Vec<String>,
    pub ignored_right: Vec<String>,
    /// Left names in the user's key order.
    pub keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedColumns {
    /// Original zero-based positions of the retained columns in the left file.
    pub left: Vec<usize>,
    /// Original right positions corresponding one-to-one with left.
    pub right: Vec<usize>,
    /// Zero-based positions in the projected row, in user-specified order.
    pub keys: Vec<usize>,
}

type Index<'a> = HashMap<&'a str, usize>;

fn label(name: &str) -> String {
    name.chars().take(80).collect()
}

pub(crate) fn header_index(headers: &[String]) -> std::result::Result<Index<'_>, String> {
    if headers.is_empty() {
        return Err("没有表头".into());
    }
    if headers.len() > MAX_COLUMNS {
        return Err("字段数超过 16,384".into());
    }
    let mut index = Index::with_capacity(headers.len());
    for (i, name) in headers.iter().enumerate() {
        if name.trim().is_empty() {
            return Err(format!("第 {} 列缺少列名", i + 1));
        }
        if index.insert(name, i).is_some() {
            return Err(format!("列名重复「{}」", label(name)));
        }
    }
    Ok(index)
}

fn position(index: &Index<'_>, name: &str, side: &str) -> Result<usize> {
    index
        .get(name)
        .copied()
        .ok_or_else(|| Error::Invalid(format!("找不到{side}列「{}」", label(name))))
}

fn ignored(index: &Index<'_>, names: &[String], side: &str) -> Result<Vec<bool>> {
    let mut flags = vec![false; index.len()];
    for name in names {
        let i = position(index, name, side)?;
        if flags[i] {
            return Err(Error::Invalid(format!(
                "{side}列「{}」被重复忽略",
                label(name)
            )));
        }
        flags[i] = true;
    }
    Ok(flags)
}

/// Resolve a complete bijection between the retained columns. Names match
/// exactly, including punctuation, whitespace and case. A preview may pass
/// no keys while the user is editing the layout. Comparison requires a key.
pub fn resolve_columns(
    left: &[String],
    right: &[String],
    keys: &[String],
    rules: &ColumnRules,
) -> Result<ResolvedColumns> {
    let a = header_index(left).map_err(|e| Error::Invalid(format!("原表{e}")))?;
    let b = header_index(right).map_err(|e| Error::Invalid(format!("新表{e}")))?;
    let skip_a = ignored(&a, &rules.ignored_left, "原表")?;
    let skip_b = ignored(&b, &rules.ignored_right, "新表")?;

    let mut key_order = vec![None; left.len()];
    for (order, name) in keys.iter().enumerate() {
        let i = position(&a, name, "主键")?;
        if key_order[i].replace(order).is_some() {
            return Err(Error::Invalid("同一主键列不能选择两次".into()));
        }
        if skip_a[i] {
            return Err(Error::Invalid(format!("主键列「{}」不能忽略", label(name))));
        }
    }

    let mut targets = vec![None; left.len()];
    for pair in &rules.mappings {
        let i = position(&a, &pair.left, "原表")?;
        let j = position(&b, &pair.right, "新表")?;
        if targets[i].replace(j).is_some() {
            return Err(Error::Invalid(format!(
                "原表列「{}」不能重复指定对应列",
                label(&pair.left)
            )));
        }
        if skip_a[i] {
            return Err(Error::Invalid(format!(
                "原表列「{}」已指定对应列，不能忽略",
                label(&pair.left)
            )));
        }
    }

    let mut columns = ResolvedColumns {
        left: Vec::with_capacity(left.len()),
        right: Vec::with_capacity(left.len()),
        keys: vec![0; keys.len()],
    };
    let mut used = vec![false; right.len()];
    for (i, name) in left.iter().enumerate() {
        if skip_a[i] {
            continue;
        }
        let j = targets[i]
            .or_else(|| b.get(name.as_str()).copied())
            .ok_or_else(|| {
                Error::Invalid(format!("新表缺少列「{}」，请核对列名和分隔符", label(name)))
            })?;
        if skip_b[j] {
            let kind = if key_order[i].is_some() {
                "主键"
            } else {
                "原表"
            };
            return Err(Error::Invalid(format!(
                "{kind}列「{}」对应的新表列「{}」不能忽略",
                label(name),
                label(&right[j])
            )));
        }
        if used[j] {
            return Err(Error::Invalid(format!(
                "新表列「{}」不能对应多个原表列",
                label(&right[j])
            )));
        }
        used[j] = true;
        if let Some(order) = key_order[i] {
            columns.keys[order] = columns.left.len();
        }
        columns.left.push(i);
        columns.right.push(j);
    }
    if let Some(j) = (0..right.len()).find(|&j| !used[j] && !skip_b[j]) {
        if rules.is_empty() {
            return Err(Error::Invalid(format!(
                "原表有 {} 列，新表有 {} 列，请先对齐列名",
                left.len(),
                right.len()
            )));
        }
        return Err(Error::Invalid(format!(
            "新表列「{}」尚未对应，请指定对应列或明确忽略",
            label(&right[j])
        )));
    }
    if columns.left.is_empty() {
        return Err(Error::Invalid("至少保留一列用于对账".into()));
    }
    Ok(columns)
}
