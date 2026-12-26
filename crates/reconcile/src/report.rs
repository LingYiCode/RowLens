//! A single disk spool stores the values. Five offset streams allow seeking to
//! any page of the combined list or one category without replaying prior rows.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use tempfile::NamedTempFile;

use crate::input::PAGE_BUDGET;
use crate::pack::{self, MAX_PACKED, Packet, bad_index, right};
use crate::status::Status;
use crate::{Comparison, Difference, Error, Kind, Phase, Progress, Result, Summary, check_cancel};

pub(crate) const DUPLICATE: u8 = 1;
pub(crate) const PEER_BAD: u8 = 2;
const PREFIX: usize = 26;
const KINDS: [Kind; 4] = [Kind::Added, Kind::Removed, Kind::Changed, Kind::Conflict];

fn index(kind: Option<Kind>) -> usize {
    match kind {
        Some(Kind::Added) => 0,
        Some(Kind::Removed) => 1,
        Some(Kind::Changed) => 2,
        Some(Kind::Conflict) => 3,
        None => 4,
    }
}

fn private_file(path: std::path::PathBuf) -> std::io::Result<File> {
    let mut opts = File::options();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

pub(crate) struct Writer {
    data: BufWriter<File>,
    offsets: Vec<BufWriter<File>>,
    position: u64,
    pub(crate) summary: Summary,
}

impl Writer {
    pub(crate) fn create(dir: &Path, left_rows: u64, right_rows: u64) -> Result<Self> {
        let mut offsets = Vec::new();
        for i in 0..=4 {
            offsets.push(BufWriter::with_capacity(
                64 << 10,
                private_file(dir.join(format!("{i}.idx")))?,
            ));
        }
        Ok(Self {
            data: BufWriter::with_capacity(512 << 10, private_file(dir.join("rows"))?),
            offsets,
            position: 0,
            summary: Summary {
                left_rows,
                right_rows,
                ..Summary::default()
            },
        })
    }

    pub(crate) fn single(&mut self, packet: &Packet, conflict: bool, flags: u8) -> Result<()> {
        let is_right = right(&packet.tag);
        let kind = match (conflict, is_right) {
            (true, _) => Kind::Conflict,
            (false, true) => Kind::Added,
            (false, false) => Kind::Removed,
        };
        self.write(
            kind,
            (!is_right).then_some(packet),
            is_right.then_some(packet),
            flags,
        )
    }

    pub(crate) fn pair(&mut self, left: &Packet, right: &Packet) -> Result<()> {
        if left.cells == right.cells {
            self.summary.unchanged += 1;
            return Ok(());
        }
        self.write(Kind::Changed, Some(left), Some(right), 0)
    }

    fn write(
        &mut self,
        kind: Kind,
        left: Option<&Packet>,
        right: Option<&Packet>,
        flags: u8,
    ) -> Result<()> {
        let category = index(Some(kind));
        let left_id = left.map_or(0, Packet::record);
        let right_id = right.map_or(0, Packet::record);
        let a = left.map_or(&[][..], |p| p.cells.as_slice());
        let b = right.map_or(&[][..], |p| p.cells.as_slice());
        let pos = self.position.to_le_bytes();
        self.offsets[category].write_all(&pos)?;
        self.offsets[index(None)].write_all(&pos)?;
        self.data.write_all(&[category as u8, flags])?;
        self.data.write_all(&left_id.to_le_bytes())?;
        self.data.write_all(&right_id.to_le_bytes())?;
        self.data.write_all(&(a.len() as u32).to_le_bytes())?;
        self.data.write_all(&(b.len() as u32).to_le_bytes())?;
        self.data.write_all(a)?;
        self.data.write_all(b)?;
        self.position += (PREFIX + a.len() + b.len()) as u64;
        match kind {
            Kind::Added => self.summary.added += 1,
            Kind::Removed => self.summary.removed += 1,
            Kind::Changed => self.summary.changed += 1,
            Kind::Conflict => self.summary.conflicts += 1,
        }
        Ok(())
    }

    pub(crate) fn finish(mut self) -> Result<Summary> {
        self.data.flush()?;
        for w in &mut self.offsets {
            w.flush()?;
        }
        Ok(self.summary)
    }
}

struct Reader {
    data: BufReader<File>,
    idx: BufReader<File>,
    position: u64,
    scratch: Vec<u8>,
    columns: usize,
}

impl Reader {
    fn open(c: &Comparison, kind: Option<Kind>, offset: u64) -> Result<Self> {
        let dir = c.storage.path();
        let mut idx = File::open(dir.join(format!("{}.idx", index(kind))))?;
        idx.seek(SeekFrom::Start(
            offset.checked_mul(8).ok_or_else(bad_index)?,
        ))?;
        Ok(Self {
            data: BufReader::with_capacity(128 << 10, File::open(dir.join("rows"))?),
            idx: BufReader::with_capacity(32 << 10, idx),
            position: 0,
            scratch: Vec::new(),
            columns: c.headers.len(),
        })
    }

    fn next(&mut self) -> Result<(Difference, usize)> {
        let mut offset = [0u8; 8];
        self.idx.read_exact(&mut offset)?;
        let start = u64::from_le_bytes(offset);
        if start != self.position {
            self.data
                .seek_relative(start as i64 - self.position as i64)?;
        }
        let mut prefix = [0u8; PREFIX];
        self.data.read_exact(&mut prefix)?;
        let kind = *KINDS.get(prefix[0] as usize).ok_or_else(bad_index)?;
        let left_id = u64::from_le_bytes(prefix[2..10].try_into().unwrap());
        let right_id = u64::from_le_bytes(prefix[10..18].try_into().unwrap());
        let left_len = u32::from_le_bytes(prefix[18..22].try_into().unwrap()) as usize;
        let right_len = u32::from_le_bytes(prefix[22..26].try_into().unwrap()) as usize;
        for (id, len) in [(left_id, left_len), (right_id, right_len)] {
            if !(id == 0 && len == 0 || id > 0 && (3..=MAX_PACKED).contains(&len)) {
                return Err(bad_index());
            }
        }
        if left_len + right_len == 0 {
            return Err(bad_index());
        }
        self.scratch.resize(left_len + right_len, 0);
        self.data.read_exact(&mut self.scratch)?;
        self.position = start + (PREFIX + self.scratch.len()) as u64;
        let (a, b) = self.scratch.split_at(left_len);
        let left = (left_id != 0)
            .then(|| pack::decode(a, left_id, self.columns))
            .transpose()?;
        let right = (right_id != 0)
            .then(|| pack::decode(b, right_id, self.columns))
            .transpose()?;
        let mut changed = Vec::new();
        if let (Some(l), Some(r)) = (&left, &right) {
            for (i, (old, new)) in l.values.iter().zip(&r.values).enumerate() {
                if old != new {
                    changed.push(i);
                }
            }
        }
        let issue = if kind == Kind::Conflict {
            let raw = if a.is_empty() { b } else { a };
            describe_issue(raw, prefix[1], self.columns)
        } else {
            String::new()
        };
        let cells = left
            .iter()
            .chain(right.iter())
            .map(|r| r.values.len())
            .sum::<usize>();
        let charge = size_of::<Difference>()
            + self.scratch.len()
            + issue.len()
            + cells * size_of::<String>()
            + changed.capacity() * size_of::<usize>();
        Ok((
            Difference {
                kind,
                left,
                right,
                changed,
                issue,
            },
            charge,
        ))
    }
}

fn describe_issue(raw: &[u8], flags: u8, expected: usize) -> String {
    let mut notes = Vec::new();
    if flags & DUPLICATE != 0 {
        notes.push("重复键，无法唯一配对".to_owned());
    }
    if flags & PEER_BAD != 0 {
        notes.push("另一侧同键记录异常".to_owned());
    }
    let actual = pack::width(raw);
    if actual != expected {
        notes.push(format!("字段数异常，预期 {expected} 列，实际 {actual} 列"));
    }
    if raw[2] != 0 {
        notes.push("主键为空".to_owned());
    }
    notes.join("、")
}

pub(crate) fn page(
    c: &Comparison,
    kind: Option<Kind>,
    offset: u64,
    limit: usize,
) -> Result<Vec<Difference>> {
    let count = c
        .summary
        .count(kind)
        .saturating_sub(offset)
        .min(limit as u64);
    let mut result = Vec::new();
    if count == 0 {
        return Ok(result);
    }
    let mut reader = Reader::open(c, kind, offset)?;
    let mut budget = PAGE_BUDGET;
    for _ in 0..count {
        let (row, charge) = reader.next()?;
        if charge > budget && !result.is_empty() {
            break;
        }
        budget = budget.saturating_sub(charge);
        result.push(row);
    }
    Ok(result)
}

fn safe_value(value: &str, safe: bool) -> std::borrow::Cow<'_, str> {
    if safe
        && (value.starts_with(['\t', '\n', '\r'])
            || value
                .trim_start_matches(|c: char| {
                    c.is_whitespace() || c.is_control() || c == '\u{feff}'
                })
                .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠']))
    {
        format!("'{value}").into()
    } else {
        value.into()
    }
}

pub(crate) fn export(
    c: &Comparison,
    path: &Path,
    kind: Option<Kind>,
    safe: bool,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<()> {
    check_cancel(cancel)?;
    if path.try_exists()? {
        return Err(Error::Invalid("目标文件已存在，请选择新文件名".into()));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temporary = NamedTempFile::new_in(parent)?;
    temporary.write_all(b"\xef\xbb\xbf")?;
    let mut out = csv::WriterBuilder::new()
        .quote_style(csv::QuoteStyle::Always)
        .terminator(csv::Terminator::CRLF)
        .buffer_capacity(128 << 10)
        .from_writer(&mut temporary);
    for label in [
        "类型",
        "原因",
        "原表记录号",
        "新表记录号",
        "变更列",
        "额外字段",
    ] {
        out.write_field(label)?;
    }
    for side in ["原表", "新表"] {
        for name in &c.headers {
            out.write_field(format!("{side}.{name}"))?;
        }
    }
    out.write_record(None::<&[u8]>)?;
    let total = c.summary.count(kind);
    let mut status = Status::new(
        Phase::Export,
        total,
        c.summary.left_rows,
        c.summary.right_rows,
        cancel,
        &mut progress,
    )?;
    let mut reader = Reader::open(c, kind, 0)?;
    for _ in 0..total {
        let (diff, _) = reader.next()?;
        out.write_field(diff.kind.label())?;
        out.write_field(&diff.issue)?;
        for side in [&diff.left, &diff.right] {
            out.write_field(
                side.as_ref()
                    .map(|r| r.record.to_string())
                    .unwrap_or_default(),
            )?;
        }
        let names: Vec<_> = diff
            .changed
            .iter()
            .map(|i| c.headers[*i].as_str())
            .collect();
        out.write_field(safe_value(&names.join(" | "), safe).as_bytes())?;
        let extra = diff.left.iter().chain(diff.right.iter()).find_map(|row| {
            let more = row.values.get(c.headers.len()..)?;
            (!more.is_empty()).then_some(more)
        });
        if let Some(values) = extra {
            out.write_field(serde_json::to_string(values).map_err(|_| bad_index())?)?;
        } else {
            out.write_field("")?;
        }
        for side in [&diff.left, &diff.right] {
            for i in 0..c.headers.len() {
                let value = side.as_ref().map_or("", |row| row.values[i].as_str());
                out.write_field(safe_value(value, safe).as_bytes())?;
            }
        }
        out.write_record(None::<&[u8]>)?;
        status.next()?;
    }
    out.flush()?;
    drop(out);
    temporary.as_file().sync_all()?;
    status.finish()?;
    temporary.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}
