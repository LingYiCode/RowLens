//! External merge sort. Only the sort tags are held for the heap heads, not
//! whole records. A single very wide key reduces the merge fan-in.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use tempfile::{NamedTempFile, TempPath};

use crate::blocks;
use crate::monitor::{Charge, Measured, StorageMonitor};
use crate::pack::{MAX_PACKED, Packet, TAG_SUFFIX, bad_index};
use crate::transfer::Transfer;
use crate::{Error, Result, check_cancel};

mod slot;
use slot::Slot;

const MAX_FAN_IN: usize = 48;

struct Run {
    path: TempPath,
    charge: Charge,
    rows: u64,
    plain_crc: Option<u32>,
}

// Disjoint sorted files are already one ordered sequence. Keep at most
// two endpoint tags for the latest sequence, regardless of the file count.
type Chain = VecDeque<Run>;
const MAX_ENDPOINT: usize = 64 << 10;

#[derive(Default)]
struct Schedule {
    chains: VecDeque<Chain>,
    endpoints: Option<(Vec<u8>, Vec<u8>)>,
}

impl Schedule {
    fn add(&mut self, run: Run, first: &[u8], last: &[u8]) {
        if first.len().max(last.len()) > MAX_ENDPOINT {
            self.endpoints = None;
        } else {
            // Compare complete tags, including side and record number. This
            // keeps duplicate keys contiguous and source rows in stable order.
            if let (Some(chain), Some((lo, hi))) = (self.chains.back_mut(), self.endpoints.as_mut())
            {
                if first > hi.as_slice() {
                    chain.push_back(run);
                    *hi = last.to_vec();
                    return;
                }
                if last < lo.as_slice() {
                    chain.push_front(run);
                    *lo = first.to_vec();
                    return;
                }
            }
            self.endpoints = Some((first.to_vec(), last.to_vec()));
        }
        self.chains.push_back([run].into());
    }
}

fn new_file(
    dir: &Path,
    rows: u64,
    packed: bool,
    monitor: Option<&StorageMonitor>,
) -> Result<(blocks::Writer<Measured>, Run)> {
    let (file, path) = NamedTempFile::new_in(dir)?.into_parts();
    let output = Measured::new(Transfer::new(file, "临时排序文件写入"), monitor);
    let charge = output.charge.clone();
    Ok((
        blocks::writer(output, packed),
        Run {
            path,
            charge,
            rows,
            plain_crc: None,
        },
    ))
}

fn write_packet(target: &mut impl Write, packet: &Packet) -> std::io::Result<()> {
    target.write_all(&(packet.tag.len() as u32).to_le_bytes())?;
    target.write_all(&(packet.cells.len() as u32).to_le_bytes())?;
    target.write_all(&packet.tag)?;
    target.write_all(&packet.cells)
}

pub(crate) struct Sorter<'a> {
    dir: &'a Path,
    monitor: Option<&'a StorageMonitor>,
    arena: Vec<u8>,
    slots: Vec<Slot>,
    schedule: Schedule,
    max_tag: usize,
}

impl<'a> Sorter<'a> {
    pub(crate) fn new(
        dir: &'a Path,
        memory_mib: usize,
        monitor: Option<&'a StorageMonitor>,
    ) -> Result<Self> {
        if !(1..=1024).contains(&memory_mib) {
            return Err(Error::Invalid("排序缓冲须为 1 至 1024 MiB".into()));
        }
        let budget = memory_mib * 1024 * 1024;
        let mut arena = Vec::new();
        let mut slots = Vec::new();
        let fail = |_| Error::Invalid("无法分配排序缓冲，请调低内存预算".into());
        arena.try_reserve_exact(budget / 5 * 4).map_err(fail)?;
        slots
            .try_reserve_exact(budget / 5 / size_of::<Slot>())
            .map_err(fail)?;
        Ok(Self {
            dir,
            monitor,
            arena,
            slots,
            schedule: Schedule::default(),
            max_tag: 0,
        })
    }

    pub(crate) fn push(&mut self, packet: &Packet, cancel: &AtomicBool) -> Result<()> {
        self.max_tag = self.max_tag.max(packet.tag.len());
        let size = 8 + packet.tag.len() + packet.cells.len();
        if self.arena.len() + size > self.arena.capacity()
            || self.slots.len() == self.slots.capacity()
        {
            self.flush(cancel)?;
        }
        if size > self.arena.capacity() {
            let (mut writer, mut run) =
                new_file(self.dir, 1, blocks::worthwhile(&packet.cells), self.monitor)?;
            write_packet(&mut writer, packet)?;
            run.plain_crc = blocks::finish(writer)?;
            self.schedule.add(run, &packet.tag, &packet.tag);
            return Ok(());
        }
        let start = self.arena.len();
        write_packet(&mut self.arena, packet)?;
        self.slots.push(Slot::new(start));
        Ok(())
    }

    fn flush(&mut self, cancel: &AtomicBool) -> Result<()> {
        if self.slots.is_empty() {
            return Ok(());
        }
        check_cancel(cancel)?;
        Slot::sort(&mut self.slots, &self.arena);
        let (mut writer, mut run) = new_file(
            self.dir,
            self.slots.len() as u64,
            blocks::worthwhile(&self.arena),
            self.monitor,
        )?;
        for chunk in self.slots.chunks(1024) {
            check_cancel(cancel)?;
            for slot in chunk {
                writer.write_all(slot.bytes(&self.arena))?;
            }
        }
        run.plain_crc = blocks::finish(writer)?;
        self.schedule.add(
            run,
            self.slots[0].key(&self.arena),
            self.slots[self.slots.len() - 1].key(&self.arena),
        );
        self.slots.clear();
        self.arena.clear();
        Ok(())
    }

    pub(crate) fn finish(mut self, cancel: &AtomicBool) -> Result<Plan> {
        self.flush(cancel)?;
        let fan_in = ((16 << 20) / self.max_tag.max(1)).clamp(2, MAX_FAN_IN);
        let mut runs = self.schedule.chains;
        if runs.len() > fan_in {
            // Prefer compacting short sequences before rewriting a long,
            // already sorted input alongside a disordered peer.
            runs.make_contiguous().sort_unstable_by_key(Chain::len);
        }
        Ok(Plan { runs, fan_in })
    }
}

pub(crate) struct Plan {
    runs: VecDeque<Chain>,
    fan_in: usize,
}

impl Plan {
    // Simulate the same queue as compact() so progress is monotonic, even
    // when many small chunks must make additional passes.
    pub(crate) fn total_work(&self) -> u64 {
        let mut sizes: VecDeque<_> = self
            .runs
            .iter()
            .map(|chain| chain.iter().map(|r| r.rows).sum::<u64>())
            .collect();
        let mut work = sizes.iter().sum::<u64>();
        while sizes.len() > self.fan_in {
            let count = self.fan_in.min(sizes.len() - self.fan_in + 1);
            let rows = sizes.drain(..count).sum();
            sizes.push_back(rows);
            work += rows;
        }
        work
    }

    pub(crate) fn compact(
        mut self,
        dir: &Path,
        monitor: Option<&StorageMonitor>,
        mut next: impl FnMut() -> Result<()>,
    ) -> Result<Stream> {
        let mut record = Packet::default();
        while self.runs.len() > self.fan_in {
            let count = self.fan_in.min(self.runs.len() - self.fan_in + 1);
            let inputs: Vec<_> = self.runs.drain(..count).collect();
            let (mut output, mut run) = new_file(
                dir,
                inputs.iter().flatten().map(|r| r.rows).sum(),
                inputs.iter().flatten().any(|r| r.plain_crc.is_none()),
                monitor,
            )?;
            let mut stream = Stream::open(inputs)?;
            while stream.read(&mut record)? {
                next()?;
                write_packet(&mut output, &record)?;
            }
            run.plain_crc = blocks::finish(output)?;
            self.runs.push_back([run].into());
        }
        Stream::open(self.runs.into())
    }
}

type Head = Reverse<(Vec<u8>, usize, usize)>;

// Field order matters on Windows: close the file before removing its TempPath,
// including when the merge exits early after cancellation or an I/O error.
struct Source {
    reader: blocks::Reader<Transfer>,
    run: Run,
}

impl Source {
    fn open(run: Run) -> Result<Self> {
        let file = Transfer::new(File::open(&run.path)?, "临时排序文件读取");
        Ok(Self {
            reader: blocks::Reader::new(file, run.plain_crc),
            run,
        })
    }
}

pub(crate) struct Stream {
    heap: BinaryHeap<Head>,
    // Heap entries use stable slot indices even after a source is exhausted.
    sources: Vec<Option<Source>>,
    pending: Vec<Chain>,
}

impl Stream {
    fn open(runs: Vec<Chain>) -> Result<Self> {
        let mut s = Self {
            heap: BinaryHeap::new(),
            sources: Vec::with_capacity(runs.len()),
            pending: runs,
        };
        for i in 0..s.pending.len() {
            s.sources.push(None);
            s.read_head(i, Vec::new())?;
        }
        Ok(s)
    }

    fn read_head(&mut self, idx: usize, mut tag: Vec<u8>) -> Result<()> {
        let slot = &mut self.sources[idx];
        // Release only after consuming every expected packet and verifying the
        // stream checksum and end of file, including a trailing partial block.
        if let Some(source) = slot
            && source.run.rows == 0
        {
            if !source.reader.is_empty()? {
                return Err(bad_index());
            }
            let Source { reader, run } = slot.take().ok_or_else(bad_index)?;
            drop(reader);
            run.charge.remove(run.path);
        }
        if slot.is_none() {
            let Some(run) = self.pending[idx].pop_front() else {
                return Ok(());
            };
            *slot = Some(Source::open(run)?);
        }
        let source = slot.as_mut().ok_or_else(bad_index)?;
        source.run.rows = source.run.rows.checked_sub(1).ok_or_else(bad_index)?;
        let reader = &mut source.reader;
        let mut sizes = [0u8; 8];
        reader.read_exact(&mut sizes)?;
        let tag_len = u32::from_le_bytes(sizes[..4].try_into().unwrap()) as usize;
        let payload_len = u32::from_le_bytes(sizes[4..].try_into().unwrap()) as usize;
        if !(TAG_SUFFIX..=MAX_PACKED).contains(&tag_len) || !(3..=MAX_PACKED).contains(&payload_len)
        {
            return Err(bad_index());
        }
        tag.resize(tag_len, 0);
        reader.read_exact(&mut tag)?;
        self.heap.push(Reverse((tag, idx, payload_len)));
        Ok(())
    }

    pub(crate) fn peek(&self) -> Option<&[u8]> {
        self.heap.peek().map(|Reverse((tag, _, _))| tag.as_slice())
    }

    pub(crate) fn read(&mut self, packet: &mut Packet) -> Result<bool> {
        let Some(Reverse((tag, idx, payload_len))) = self.heap.pop() else {
            return Ok(false);
        };
        packet.cells.resize(payload_len, 0);
        self.sources[idx]
            .as_mut()
            .ok_or_else(bad_index)?
            .reader
            .read_exact(&mut packet.cells)?;
        let old = std::mem::replace(&mut packet.tag, tag);
        self.read_head(idx, old)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(dir: &Path, value: u8, packed: bool) -> Run {
        let (mut writer, mut run) = new_file(dir, 1, packed, None).unwrap();
        let packet = Packet {
            tag: vec![value; TAG_SUFFIX + 5],
            cells: vec![value; 70_000],
        };
        write_packet(&mut writer, &packet).unwrap();
        run.plain_crc = blocks::finish(writer).unwrap();
        run
    }

    #[test]
    fn chains_only_nonoverlapping_intervals_and_opens_one_file_per_chain() {
        let dir = tempfile::tempdir().unwrap();
        let mut schedule = Schedule::default();
        for id in [3, 5, 4, 2, 1] {
            let tag = [id; TAG_SUFFIX + 5];
            schedule.add(one(dir.path(), id, id % 2 == 0), &tag, &tag);
        }
        assert_eq!(
            schedule.chains.iter().map(Chain::len).collect::<Vec<_>>(),
            [2, 3]
        );
        let plan = Plan {
            runs: schedule.chains,
            fan_in: 2,
        };
        assert_eq!(plan.total_work(), 5);
        let mut stream = plan
            .compact(dir.path(), None, || {
                panic!("disjoint files should not be rewritten")
            })
            .unwrap();
        assert_eq!(stream.sources.len(), 2);
        let mut packet = Packet::default();
        for id in 1..=5 {
            assert!(stream.read(&mut packet).unwrap());
            assert_eq!(packet.cells[0], id);
            assert_eq!(dir.path().read_dir().unwrap().count(), (5 - id) as usize);
        }
        assert!(!stream.read(&mut packet).unwrap());
    }

    #[test]
    fn a_wide_endpoint_closes_the_sequence_without_retaining_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let mut schedule = Schedule::default();
        schedule.add(one(dir.path(), 1, true), &[1], &[1]);
        let long = vec![2; MAX_ENDPOINT + 1];
        schedule.add(one(dir.path(), 2, false), &long, &long);
        assert!(schedule.endpoints.is_none());
        schedule.add(one(dir.path(), 3, false), &[3], &[3]);
        assert_eq!(schedule.chains.len(), 3);
        drop(schedule);
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }

    #[test]
    fn exhausts_and_closes_each_source_before_releasing_its_own_file() {
        let dir = tempfile::tempdir().unwrap();
        let keep = dir.path().join("unrelated");
        std::fs::write(&keep, b"untouched").unwrap();
        let runs = [3, 1, 2].map(|id| one(dir.path(), id, id % 2 == 1));
        let paths = runs.each_ref().map(|run| run.path.to_path_buf());
        let mut stream = Stream::open(runs.map(|run| [run].into()).into()).unwrap();
        let mut packet = Packet::default();
        assert!(paths.iter().all(|p| p.exists()));
        for (i, idx) in [1, 2, 0].into_iter().enumerate() {
            assert!(stream.read(&mut packet).unwrap());
            assert_eq!(packet.cells[0], i as u8 + 1);
            assert!(!paths[idx].exists());
            assert_eq!(paths.iter().filter(|p| p.exists()).count(), 2 - i);
        }
        assert!(!stream.read(&mut packet).unwrap());
        assert_eq!(std::fs::read(keep).unwrap(), b"untouched");
    }

    #[test]
    fn failed_verification_does_not_release_an_active_source_as_consumed() {
        let dir = tempfile::tempdir().unwrap();
        let mut bad = one(dir.path(), 1, false);
        bad.plain_crc = bad.plain_crc.map(|crc| crc ^ 1);
        let mut stream =
            Stream::open(vec![[bad].into(), [one(dir.path(), 2, true)].into()]).unwrap();
        assert!(stream.read(&mut Packet::default()).is_err());
        assert_eq!(dir.path().read_dir().unwrap().count(), 2);
        drop(stream);
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }

    #[test]
    fn missing_or_extra_complete_packets_cannot_change_the_summary() {
        for packed in [true, false] {
            for claimed in [0, 2] {
                let dir = tempfile::tempdir().unwrap();
                let mut run = one(dir.path(), 7, packed);
                run.rows = claimed;
                let result = Stream::open(vec![[run].into()])
                    .and_then(|mut s| s.read(&mut Packet::default()));
                assert!(result.is_err());
                assert_eq!(dir.path().read_dir().unwrap().count(), 0);
            }
        }
    }

    #[test]
    fn monitored_compaction_releases_plain_and_compressed_files_once() {
        let dir = tempfile::tempdir().unwrap();
        let monitor = StorageMonitor::default();
        let bytes = || {
            dir.path()
                .read_dir()
                .unwrap()
                .map(|f| f.unwrap().metadata().unwrap().len())
                .sum::<u64>()
        };
        let runs = [3u8, 1, 2, 5, 4].map(|id| {
            let (mut file, mut run) = new_file(dir.path(), 1, id % 2 == 1, Some(&monitor)).unwrap();
            let packet = Packet {
                tag: vec![id; TAG_SUFFIX + 5],
                cells: vec![id; 70_000],
            };
            write_packet(&mut file, &packet).unwrap();
            run.plain_crc = blocks::finish(file).unwrap();
            [run].into()
        });
        let plan = Plan {
            runs: runs.into(),
            fan_in: 2,
        };
        let initial = bytes();
        assert!(initial > 0 && initial < 5 * 70_000);
        assert_eq!(monitor.snapshot().temporary_bytes, initial);

        let mut stream = plan.compact(dir.path(), Some(&monitor), || Ok(())).unwrap();
        assert_eq!(monitor.snapshot().temporary_bytes, bytes());
        let mut packet = Packet::default();
        while stream.read(&mut packet).unwrap() {
            assert_eq!(monitor.snapshot().temporary_bytes, bytes());
        }
        let final_usage = monitor.snapshot();
        assert_eq!(final_usage.temporary_bytes, 0);
        assert!(final_usage.peak_bytes >= initial);
    }

    #[test]
    fn mixed_formats_merge_in_order_and_cancelled_compaction_releases_all_files() {
        for cancel in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let plan = Plan {
                runs: [3, 1, 2, 5, 4]
                    .map(|id| [one(dir.path(), id, id % 2 == 1)].into())
                    .into(),
                fan_in: 2,
            };
            let mut done = 0;
            let expected = plan.total_work();
            let result = plan.compact(dir.path(), None, || {
                done += 1;
                if cancel && done == 2 {
                    Err(Error::Cancelled)
                } else {
                    Ok(())
                }
            });
            if cancel {
                assert!(matches!(result, Err(Error::Cancelled)));
            } else {
                let mut stream = result.unwrap();
                let mut packet = Packet::default();
                for id in 1..=5 {
                    assert!(stream.read(&mut packet).unwrap());
                    assert_eq!(packet.cells, vec![id; 70_000]);
                    done += 1;
                }
                assert!(!stream.read(&mut packet).unwrap());
                assert_eq!(done, expected);
            }
            assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        }
    }
}
