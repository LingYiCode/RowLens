use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;

use crate::input::Table;
use crate::pack::{Packet, key, right};
use crate::report::{DUPLICATE, PEER_BAD, Writer};
use crate::runs::{Sorter, Stream};
use crate::status::Status;
use crate::{Comparison, Error, Options, Phase, Progress, Result, check_cancel};

struct Layout {
    left: Vec<usize>,
    right: Vec<usize>,
    keys: Vec<usize>,
}

impl Layout {
    fn new(left: &[String], right: &[String], keys: &[String]) -> Result<Self> {
        let by_name: HashMap<_, _> = right
            .iter()
            .enumerate()
            .map(|(idx, name)| (name, idx))
            .collect();
        let mut columns = Vec::with_capacity(left.len());
        for name in left {
            let Some(&idx) = by_name.get(name) else {
                return Err(Error::Invalid(format!(
                    "新表缺少列「{}」，请核对列名和分隔符",
                    name.chars().take(80).collect::<String>()
                )));
            };
            columns.push(idx);
        }
        if left.len() != right.len() {
            return Err(Error::Invalid(format!(
                "原表有 {} 列，新表有 {} 列，请先对齐列名",
                left.len(),
                right.len()
            )));
        }
        let mut unique = HashSet::new();
        let mut key_indices = Vec::with_capacity(keys.len());
        let left_by_name: HashMap<_, _> = left
            .iter()
            .enumerate()
            .map(|(idx, name)| (name, idx))
            .collect();
        for name in keys {
            if !unique.insert(name) {
                return Err(Error::Invalid("同一主键列不能选择两次".into()));
            }
            let Some(&idx) = left_by_name.get(name) else {
                return Err(Error::Invalid(format!(
                    "找不到主键列「{}」",
                    name.chars().take(80).collect::<String>()
                )));
            };
            key_indices.push(idx);
        }
        Ok(Self {
            left: (0..left.len()).collect(),
            right: columns,
            keys: key_indices,
        })
    }
}

fn workspace(options: &Options) -> Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("rowlens-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    if let Some(path) = &options.temp_dir {
        return Ok(builder.tempdir_in(path)?);
    }
    // /tmp is often a RAM-backed filesystem on Linux. Honor explicit TMPDIR
    // first, and fall back to the system default if /var/tmp is unavailable.
    #[cfg(target_os = "linux")]
    if std::env::var_os("TMPDIR").is_none()
        && let Ok(dir) = builder.tempdir_in("/var/tmp")
    {
        return Ok(dir);
    }
    Ok(builder.tempdir()?)
}

pub(crate) fn compare(
    options: &Options,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<Comparison> {
    check_cancel(cancel)?;
    if options.keys.is_empty() {
        return Err(Error::Invalid("请至少选择一列作为主键".into()));
    }
    let mut left = Table::open(&options.left)?;
    let mut right = Table::open(&options.right)?;
    let layout = Layout::new(&left.headers, &right.headers, &options.keys)?;
    let storage = workspace(options)?;
    let dir = storage.path();
    let mut sorter = Sorter::new(dir, options.memory_mib)?;
    let mut left_rows = 0;
    let mut right_rows = 0;
    for (table, is_right, columns) in [
        (&mut left, false, &layout.left),
        (&mut right, true, &layout.right),
    ] {
        let phase = if is_right {
            Phase::ReadRight
        } else {
            Phase::ReadLeft
        };
        let mut status = Status::new(
            phase,
            table.bytes,
            left_rows,
            right_rows,
            cancel,
            &mut progress,
        )?;
        let mut packet = Packet::default();
        while table.next()? {
            packet.encode(table, columns, &layout.keys, is_right);
            sorter.push(&packet, cancel)?;
            status.read(table.offset)?;
        }
        table.verify_unchanged()?;
        if is_right {
            right_rows = table.record - 1;
        } else {
            left_rows = table.record - 1;
        }
        status.finish()?;
    }
    let plan = sorter.finish(cancel)?;
    let mut status = Status::new(
        Phase::Merge,
        plan.total_work(),
        left_rows,
        right_rows,
        cancel,
        &mut progress,
    )?;
    let mut out = Writer::create(dir, left_rows, right_rows)?;
    // Release run readers and their temporary files before handing results to the UI.
    {
        let mut stream = plan.compact(dir, || status.next())?;
        reconcile(&mut stream, &mut out, &mut status, left.headers.len())?;
    }
    let summary = out.finish()?;
    left.verify_unchanged()?;
    right.verify_unchanged()?;
    status.finish()?;
    Ok(Comparison {
        headers: left.headers,
        keys: options.keys.clone(),
        key_columns: layout.keys,
        summary,
        storage,
    })
}

/// The total order is (key tuple, side, source record). At most two records
/// are needed to distinguish a match from a many-to-many group. Stream every
/// duplicate to review instead of buffering it or inventing a pairing.
fn reconcile(
    stream: &mut Stream,
    out: &mut Writer,
    status: &mut Status<'_>,
    columns: usize,
) -> Result<()> {
    let mut first = Packet::default();
    let mut next = Packet::default();
    while stream.read(&mut first)? {
        status.next()?;
        let group = key(&first.tag);
        let Some(tag) = stream.peek().filter(|t| key(t) == group) else {
            out.single(&first, first.invalid(columns), 0)?;
            continue;
        };
        let same_side = right(&first.tag) == right(tag);
        stream.read(&mut next)?;
        status.next()?;
        if same_side || stream.peek().is_some_and(|t| key(t) == group) {
            out.single(&first, true, DUPLICATE)?;
            out.single(&next, true, DUPLICATE)?;
            while stream.peek().is_some_and(|t| key(t) == group) {
                stream.read(&mut next)?;
                status.next()?;
                out.single(&next, true, DUPLICATE)?;
            }
        } else if first.invalid(columns) || next.invalid(columns) {
            for packet in [&first, &next] {
                let reason = if packet.invalid(columns) { 0 } else { PEER_BAD };
                out.single(packet, true, reason)?;
            }
        } else {
            out.pair(&first, &next)?;
        }
    }
    Ok(())
}
