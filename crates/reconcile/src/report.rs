//! A single disk spool stores the values. Five offset streams allow seeking to
//! any page of the combined list or one category without replaying prior rows.

use std::cmp::Ordering;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use tempfile::NamedTempFile;

use crate::input::PAGE_BUDGET;
use crate::monitor::{Measured, StorageMonitor};
use crate::pack::{self, MAX_PACKED, Packet, bad_index, right};
use crate::status::Status;
use crate::transfer::Transfer;
use crate::{
    Comparison, Difference, Error, Kind, Phase, Progress, RecordWidths, Result, Summary,
    check_cancel,
};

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

fn private_file(
    path: std::path::PathBuf,
    monitor: Option<&StorageMonitor>,
) -> std::io::Result<Measured> {
    let mut opts = File::options();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    Ok(Measured::new(
        Transfer::new(opts.open(path)?, "临时结果索引写入"),
        monitor,
    ))
}

pub(crate) struct Writer {
    data: BufWriter<Measured>,
    offsets: Vec<BufWriter<Measured>>,
    position: u64,
    pub(crate) summary: Summary,
}

impl Writer {
    pub(crate) fn create(
        dir: &Path,
        left_rows: u64,
        right_rows: u64,
        monitor: Option<&StorageMonitor>,
    ) -> Result<Self> {
        let mut offsets = Vec::new();
        for i in 0..=4 {
            offsets.push(BufWriter::with_capacity(
                64 << 10,
                private_file(dir.join(format!("{i}.idx")), monitor)?,
            ));
        }
        Ok(Self {
            data: BufWriter::with_capacity(512 << 10, private_file(dir.join("rows"), monitor)?),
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
        if left.same_values(right) {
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

fn open_index(c: &Comparison, kind: Option<Kind>) -> Result<Transfer> {
    let path = c.storage.path()?.join(format!("{}.idx", index(kind)));
    Ok(Transfer::new(File::open(path)?, "临时索引读取"))
}

fn seek_index(file: &mut impl Seek, position: u64) -> Result<()> {
    file.seek(SeekFrom::Start(
        position.checked_mul(8).ok_or_else(bad_index)?,
    ))?;
    Ok(())
}

fn read_offset(file: &mut impl Read) -> Result<u64> {
    let mut raw = [0; 8];
    file.read_exact(&mut raw)?;
    Ok(u64::from_le_bytes(raw))
}

pub(crate) fn map_position(
    c: &Comparison,
    from: Option<Kind>,
    position: u64,
    to: Option<Kind>,
) -> Result<Option<u64>> {
    let mut hi = c.summary.count(to);
    if position >= c.summary.count(from) || hi == 0 {
        return Ok(None);
    }
    if from == to {
        return Ok(Some(position));
    }
    if from.is_some() && to.is_some() {
        return Ok(None);
    }

    // Writer appends the same strictly increasing spool offset to the global
    // and category indexes. An offset identifies one record, not a key group.
    let mut source = open_index(c, from)?;
    seek_index(&mut source, position)?;
    let target = read_offset(&mut source)?;
    let mut dest = open_index(c, to)?;
    let mut lo = 0;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        seek_index(&mut dest, mid)?;
        match read_offset(&mut dest)?.cmp(&target) {
            Ordering::Less => lo = mid + 1,
            Ordering::Greater => hi = mid,
            Ordering::Equal => return Ok(Some(mid)),
        }
    }
    Ok(None)
}

struct Reader {
    data: BufReader<Transfer>,
    idx: BufReader<Transfer>,
    position: u64,
    scratch: Vec<u8>,
    columns: usize,
    source_widths: [usize; 2],
}

struct Entry {
    kind: Kind,
    flags: u8,
    left_id: u64,
    right_id: u64,
    left_len: usize,
    right_len: usize,
}

impl Reader {
    fn open(c: &Comparison, kind: Option<Kind>, offset: u64) -> Result<Self> {
        let mut reader = Self::with_buffers(c, kind, 128 << 10, 32 << 10)?;
        reader.seek(offset)?;
        Ok(reader)
    }

    fn with_buffers(c: &Comparison, kind: Option<Kind>, data: usize, idx: usize) -> Result<Self> {
        let dir = c.storage.path()?;
        Ok(Self {
            data: BufReader::with_capacity(
                data,
                Transfer::new(File::open(dir.join("rows"))?, "临时结果读取"),
            ),
            idx: BufReader::with_capacity(idx, open_index(c, kind)?),
            position: 0,
            scratch: Vec::new(),
            columns: c.headers.len(),
            source_widths: c.source_widths,
        })
    }

    fn seek(&mut self, offset: u64) -> Result<()> {
        seek_index(&mut self.idx, offset)
    }

    fn read_entry(&mut self) -> Result<Entry> {
        let start = read_offset(&mut self.idx)?;
        if start != self.position {
            let distance = i64::try_from(i128::from(start) - i128::from(self.position))
                .map_err(|_| bad_index())?;
            self.data.seek_relative(distance)?;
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
        self.position = start + PREFIX as u64;
        Ok(Entry {
            kind,
            flags: prefix[1],
            left_id,
            right_id,
            left_len,
            right_len,
        })
    }

    fn read_cells(&mut self, len: usize) -> Result<()> {
        self.scratch.resize(len, 0);
        self.data.read_exact(&mut self.scratch)?;
        self.position += len as u64;
        Ok(())
    }

    fn next(&mut self) -> Result<(Difference, RecordWidths, usize)> {
        let Entry {
            kind,
            flags,
            left_id,
            right_id,
            left_len,
            right_len,
        } = self.read_entry()?;
        self.read_cells(left_len + right_len)?;
        let (a, b) = self.scratch.split_at(left_len);
        let left = (left_id != 0)
            .then(|| pack::decode(a, left_id, self.columns, self.source_widths[0]))
            .transpose()?;
        let right = (right_id != 0)
            .then(|| pack::decode(b, right_id, self.columns, self.source_widths[1]))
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
            if a.is_empty() {
                describe_issue(b, flags, self.source_widths[1])
            } else {
                describe_issue(a, flags, self.source_widths[0])
            }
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
            RecordWidths::from_cells(a, b),
            charge,
        ))
    }
}

pub(crate) fn find_key(
    c: &Comparison,
    kind: Option<Kind>,
    values: &[String],
) -> Result<Option<Range<u64>>> {
    if values.is_empty() || values.len() > c.key_columns.len() {
        return Err(Error::Invalid(format!(
            "请按主键顺序提供 1 至 {} 个值",
            c.key_columns.len()
        )));
    }
    let count = c.summary.count(kind);
    if count == 0 {
        return Ok(None);
    }
    // Random probes need a single offset and one side of a row. Both sides
    // of a changed pair have the same key, and additions have no left bytes.
    let mut reader = Reader::with_buffers(c, kind, 4096, 8)?;
    equal_range(count, |index| {
        reader.seek(index)?;
        let entry = reader.read_entry()?;
        let len = if entry.left_len > 0 {
            entry.left_len
        } else {
            entry.right_len
        };
        // Most keys fit in the page already read with the header. Avoid
        // fetching megabytes of unrelated trailing columns on every probe.
        let buf = reader.data.fill_buf()?;
        let available = &buf[..len.min(buf.len())];
        if let Some(order) = pack::compare_key(available, &c.key_columns, values) {
            return Ok(order);
        }
        reader.read_cells(len)?;
        pack::compare_key(&reader.scratch, &c.key_columns, values).ok_or_else(bad_index)
    })
}

fn equal_range(
    count: u64,
    mut compare: impl FnMut(u64) -> Result<Ordering>,
) -> Result<Option<Range<u64>>> {
    let mut lo = 0;
    let mut hi = count;
    let mut upper = None;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match compare(mid)? {
            Ordering::Less => lo = mid + 1,
            Ordering::Greater => hi = mid,
            Ordering::Equal => {
                // The first hit splits the remaining work into disjoint
                // searches for the two boundaries, even for huge groups.
                upper.get_or_insert(mid + 1..hi);
                hi = mid;
            }
        }
    }
    let Some(mut bounds) = upper else {
        return Ok(None);
    };
    while bounds.start < bounds.end {
        let mid = bounds.start + (bounds.end - bounds.start) / 2;
        if compare(mid)?.is_gt() {
            bounds.end = mid;
        } else {
            bounds.start = mid + 1;
        }
    }
    Ok(Some(lo..bounds.start))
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
    if pack::empty_key(raw) {
        notes.push("主键为空".to_owned());
    }
    notes.join("、")
}

pub(crate) fn page(
    c: &Comparison,
    kind: Option<Kind>,
    offset: u64,
    limit: usize,
    mut widths: Option<&mut Vec<RecordWidths>>,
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
        let (row, actual, charge) = reader.next()?;
        let charge = charge + usize::from(widths.is_some()) * size_of::<RecordWidths>();
        if charge > budget && !result.is_empty() {
            break;
        }
        budget = budget.saturating_sub(charge);
        result.push(row);
        if let Some(sidecar) = &mut widths {
            sidecar.push(actual);
        }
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
    let mut file = Transfer::new(temporary.as_file_mut(), "导出文件写入");
    file.write_all(b"\xef\xbb\xbf")?;
    let mut out = csv::WriterBuilder::new()
        .quote_style(csv::QuoteStyle::Always)
        .terminator(csv::Terminator::CRLF)
        .buffer_capacity(128 << 10)
        .from_writer(file);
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
    for name in &c.headers {
        out.write_field(format!("原表.{name}"))?;
    }
    for (i, name) in c.headers.iter().enumerate() {
        let right = match &c.column_scope {
            Some(scope) => &scope.pairs.get(i).ok_or_else(bad_index)?.right,
            None => name,
        };
        out.write_field(format!("新表.{right}"))?;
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
        let (diff, _, _) = reader.next()?;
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
    // The counters measure encoded rows. Sync and publication can still fail.
    status.finish()?;
    out.flush()?;
    drop(out);
    check_cancel(cancel)?;
    temporary.as_file().sync_all()?;
    check_cancel(cancel)?;
    temporary.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_boundaries_need_only_logarithmic_probes_for_huge_groups() {
        let count = 1_000_000_000_000;
        for group in [
            0..count,
            17..count - 5,
            0..1,
            count - 1..count,
            count..count,
        ] {
            let mut probes = 0;
            let result = equal_range(count, |index| {
                probes += 1;
                assert!(index < count && probes <= 80);
                Ok(if index < group.start {
                    Ordering::Less
                } else if index >= group.end {
                    Ordering::Greater
                } else {
                    Ordering::Equal
                })
            })
            .unwrap();
            assert_eq!(result, (!group.is_empty()).then_some(group));
        }
    }
}
