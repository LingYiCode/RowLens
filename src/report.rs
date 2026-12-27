//! Offline HTML is a bounded review copy. Complete exports use the engine's
//! streaming CSV writer. Keep the browser template and all source data local.
use std::{
    io::{self, BufWriter, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use anyhow::{Context, Result, ensure};
use reconcile::{Comparison, Difference, InputSide, Kind, Phase, Progress, RecordWidths, Row};
use serde::Serialize;
use tempfile::NamedTempFile;

const TEMPLATE: &str = include_str!("../assets/report/index.html");
const DATA_SLOT: &str = "__ROWLENS_DATA__";
pub const MAX_REPORT_ROWS: u64 = 5_000;
pub const MAX_REPORT_BYTES: usize = 16 * 1024 * 1024;

/// Limits a *serialized* record, including escaping. A CSV field containing
/// many control characters must not expand into an unbounded JSON allocation.
struct RecordBuffer {
    data: Vec<u8>,
    remaining: usize,
}

impl Write for RecordBuffer {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut index = 0;
        for (i, b) in data.iter().enumerate() {
            // Script elements in HTML have special parsing rules, even when
            // type=application/json. Never emit the opening character of a tag.
            if *b == b'<' {
                self.push(&data[index..i])?;
                self.push(br"\u003c")?;
                index = i + 1;
            }
        }
        self.push(&data[index..])?;
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl RecordBuffer {
    fn push(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() > self.remaining {
            return Err(io::Error::other("单条记录超出 HTML 报告的容量限制"));
        }
        self.data.extend_from_slice(bytes);
        self.remaining -= bytes.len();
        Ok(())
    }
}

#[derive(Serialize)]
struct Header<'a> {
    version: u8,
    headers: &'a [String],
    keys: &'a [String],
    scope: Option<Kind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    column_scope: Option<&'a reconcile::ColumnScope>,
    summary: reconcile::Summary,
    total: u64,
}

#[derive(Serialize)]
struct ReviewSource<'a> {
    #[serde(flatten)]
    source: &'a Row,
    /// Sorted projected indices. Existing readers still get their original
    /// values array, including the empty placeholder at each missing field.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    missing: Vec<usize>,
}

#[derive(Serialize)]
struct ReviewRecord<'a> {
    kind: Kind,
    left: Option<ReviewSource<'a>>,
    right: Option<ReviewSource<'a>>,
    changed: &'a [usize],
    issue: &'a str,
}

fn write_record(
    buffer: &mut RecordBuffer,
    comparison: &Comparison,
    diff: &Difference,
    widths: RecordWidths,
) -> serde_json::Result<()> {
    // A short input record is always a conflict. All other cases can use
    // the existing serializer directly, with no per-column allocations.
    if diff.kind != Kind::Conflict {
        return serde_json::to_writer(buffer, diff);
    }
    let source = |row, side| ReviewSource {
        source: row,
        missing: comparison.missing_columns(widths, side).collect(),
    };
    serde_json::to_writer(
        buffer,
        &ReviewRecord {
            kind: diff.kind,
            left: diff.left.as_ref().map(|row| source(row, InputSide::Left)),
            right: diff.right.as_ref().map(|row| source(row, InputSide::Right)),
            changed: &diff.changed,
            issue: &diff.issue,
        },
    )
}

fn header_buffer(comparison: &Comparison, scope: Option<Kind>) -> Result<RecordBuffer> {
    // Reserve space for the array delimiters and final truncation flag.
    let mut buf = RecordBuffer {
        data: Vec::new(),
        remaining: MAX_REPORT_BYTES - 64,
    };
    let summary = comparison.summary;
    serde_json::to_writer(
        &mut buf,
        &Header {
            version: 1,
            headers: &comparison.headers,
            keys: &comparison.keys,
            scope,
            column_scope: comparison.column_scope.as_ref(),
            summary,
            total: summary.count(scope),
        },
    )
    .context("HTML 报告表头或列范围超出 16 MiB 数据限额，请使用 CSV 导出")?;
    Ok(buf)
}

/// Validate the escaped header against the same budget used for the rows.
pub fn validate_html_header(comparison: &Comparison, scope: Option<Kind>) -> Result<()> {
    header_buffer(comparison, scope).map(drop)
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(reconcile::Error::Cancelled.into());
    }
    Ok(())
}

/// Fix the selected scope in the report. The report cannot query the source
/// files, and never contains either source's filesystem path.
/// Progress counts encoded records. Its initial total is an upper bound. The
/// final count is the number that fit before synchronization and publication.
pub fn export_html(
    comparison: &Comparison,
    path: &Path,
    scope: Option<Kind>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<()> {
    check(cancel)?;
    let (before, after) = TEMPLATE.split_once(DATA_SLOT).context("缺少报告数据插槽")?;
    ensure!(!path.try_exists()?, "文件已存在，请选择其他文件名");
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut buf = header_buffer(comparison, scope)?;
    let mut temp = NamedTempFile::new_in(folder).context("无法在所选目录创建报告")?;
    let summary = comparison.summary;
    let total = summary.count(scope);
    let limit = total.min(MAX_REPORT_ROWS);
    let notify = |done, total| Progress {
        phase: Phase::Export,
        left_rows: summary.left_rows,
        right_rows: summary.right_rows,
        done,
        total,
    };
    progress(notify(0, limit));
    check(cancel)?;
    {
        let mut out = BufWriter::new(temp.as_file_mut());
        out.write_all(before.as_bytes())?;
        // Append the records to the serialized object without building an
        // in-memory copy of the whole report.
        ensure!(buf.data.pop() == Some(b'}'), "报告结构错误");
        out.write_all(&buf.data)?;
        out.write_all(br#","rows":["#)?;
        let mut offset = 0;
        'pages: while offset < limit {
            check(cancel)?;
            let page = comparison.review_page(scope, offset, (limit - offset).min(128) as usize)?;
            ensure!(!page.is_empty(), "未能读取完整的差异列表");
            for (diff, widths) in page.iter() {
                check(cancel)?;
                buf.data.clear();
                if offset != 0 && buf.push(b",").is_err() {
                    break 'pages;
                }
                if let Err(err) = write_record(&mut buf, comparison, diff, widths) {
                    if err.is_io() && offset > 0 {
                        break 'pages;
                    }
                    return Err(err).context("记录过大，无法嵌入 HTML，请改用 CSV 导出");
                }
                out.write_all(&buf.data)?;
                offset += 1;
            }
            if offset < limit {
                progress(notify(offset, limit));
            }
        }
        if limit > 0 {
            // A byte-limited preview can end partway through a page.
            progress(notify(offset, offset));
            check(cancel)?;
        }
        write!(out, r#"],"truncated":{}}}"#, offset < total)?;
        out.write_all(after.as_bytes())?;
        out.flush()?;
    }
    check(cancel)?;
    temp.as_file().sync_all()?;
    check(cancel)?;
    temp.persist_noclobber(path)
        .map_err(|err| err.error)
        .context("无法保存报告，请检查写入权限或使用新文件名")?;
    Ok(())
}
