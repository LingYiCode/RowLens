use std::sync::atomic::AtomicBool;

use crate::input::Table;
use crate::pack::{Packet, key, right};
use crate::report::{DUPLICATE, PEER_BAD, Writer};
use crate::runs::{Sorter, Stream};
use crate::status::Status;
use crate::{
    ColumnPair, ColumnRules, ColumnScope, Comparison, Error, InputSide, Options, Phase, Progress,
    Result, RuleSet, check_cancel, resolve_columns,
};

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

pub(crate) enum Binding<'a> {
    Manual(&'a ColumnRules),
    Saved(&'a RuleSet),
}

pub(crate) fn compare(
    options: &Options,
    binding: Binding<'_>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<Comparison> {
    check_cancel(cancel)?;
    if options.keys.is_empty() {
        return Err(Error::Invalid("请至少选择一列作为主键".into()));
    }
    if let Binding::Saved(profile) = binding {
        profile.check_options(options)?;
    }
    let mut left = Table::open(&options.left, Some(InputSide::Left))?;
    let mut right = Table::open(&options.right, Some(InputSide::Right))?;
    let rules = match binding {
        Binding::Manual(rules) => rules,
        Binding::Saved(profile) => {
            profile.check_headers(&left.headers, &right.headers)?;
            profile.columns()
        }
    };
    let layout = resolve_columns(&left.headers, &right.headers, &options.keys, rules)?;
    let source_widths = [left.headers.len(), right.headers.len()];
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
            status.read(table.offset())?;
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
        reconcile(&mut stream, &mut out, &mut status)?;
    }
    let summary = out.finish()?;
    left.verify_unchanged()?;
    right.verify_unchanged()?;
    status.finish()?;
    // Build the audit metadata only after releasing merge buffers. The
    // default path reuses the complete left header without cloning it.
    let column_scope = (!rules.is_empty()).then(|| ColumnScope {
        pairs: layout
            .left
            .iter()
            .zip(&layout.right)
            .map(|(&i, &j)| ColumnPair {
                left: std::mem::take(&mut left.headers[i]),
                right: std::mem::take(&mut right.headers[j]),
            })
            .collect(),
        ignored_left: rules.ignored_left.clone(),
        ignored_right: rules.ignored_right.clone(),
        keys: options.keys.clone(),
    });
    let headers = match &column_scope {
        Some(scope) => scope.pairs.iter().map(|p| p.left.clone()).collect(),
        None => left.headers,
    };
    Ok(Comparison {
        headers,
        keys: options.keys.clone(),
        key_columns: layout.keys,
        summary,
        column_scope,
        source_widths,
        storage,
    })
}

/// The total order is (key tuple, side, source record). At most two records
/// are needed to distinguish a match from a many-to-many group. Stream every
/// duplicate to review instead of buffering it or inventing a pairing.
fn reconcile(stream: &mut Stream, out: &mut Writer, status: &mut Status<'_>) -> Result<()> {
    let mut first = Packet::default();
    let mut next = Packet::default();
    while stream.read(&mut first)? {
        status.next()?;
        let group = key(&first.tag);
        let Some(tag) = stream.peek().filter(|t| key(t) == group) else {
            out.single(&first, first.invalid(), 0)?;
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
        } else if first.invalid() || next.invalid() {
            for packet in [&first, &next] {
                let reason = if packet.invalid() { 0 } else { PEER_BAD };
                out.single(packet, true, reason)?;
            }
        } else {
            out.pair(&first, &next)?;
        }
    }
    Ok(())
}
