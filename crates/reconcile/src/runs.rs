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
use crate::pack::{MAX_PACKED, Packet, TAG_SUFFIX, bad_index};
use crate::transfer::Transfer;
use crate::{Error, Result, check_cancel};

const MAX_FAN_IN: usize = 48;

pub(crate) struct Run {
    path: TempPath,
    rows: u64,
    plain_crc: Option<u32>,
}

fn new_file(dir: &Path, rows: u64, packed: bool) -> Result<(blocks::Writer<Transfer>, Run)> {
    let (file, path) = NamedTempFile::new_in(dir)?.into_parts();
    Ok((
        blocks::writer(Transfer::new(file, "临时排序文件写入"), packed),
        Run {
            path,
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

// Sort compact offsets instead of moving strings between comparisons.
struct Slot {
    start: u32,
    split: u32,
    end: u32,
}

impl Slot {
    fn key<'a>(&self, arena: &'a [u8]) -> &'a [u8] {
        &arena[self.start as usize + 8..self.split as usize]
    }
}

pub(crate) struct Sorter<'a> {
    dir: &'a Path,
    arena: Vec<u8>,
    slots: Vec<Slot>,
    runs: VecDeque<Run>,
    max_tag: usize,
}

impl<'a> Sorter<'a> {
    pub(crate) fn new(dir: &'a Path, memory_mib: usize) -> Result<Self> {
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
            arena,
            slots,
            runs: VecDeque::new(),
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
            let (mut writer, mut run) = new_file(self.dir, 1, blocks::worthwhile(&packet.cells))?;
            write_packet(&mut writer, packet)?;
            run.plain_crc = blocks::finish(writer)?;
            self.runs.push_back(run);
            return Ok(());
        }
        let start = self.arena.len() as u32;
        write_packet(&mut self.arena, packet)?;
        self.slots.push(Slot {
            start,
            split: start + 8 + packet.tag.len() as u32,
            end: self.arena.len() as u32,
        });
        Ok(())
    }

    fn flush(&mut self, cancel: &AtomicBool) -> Result<()> {
        if self.slots.is_empty() {
            return Ok(());
        }
        check_cancel(cancel)?;
        self.slots
            .sort_unstable_by(|a, b| a.key(&self.arena).cmp(b.key(&self.arena)));
        let (mut writer, mut run) = new_file(
            self.dir,
            self.slots.len() as u64,
            blocks::worthwhile(&self.arena),
        )?;
        for chunk in self.slots.chunks(1024) {
            check_cancel(cancel)?;
            for slot in chunk {
                writer.write_all(&self.arena[slot.start as usize..slot.end as usize])?;
            }
        }
        run.plain_crc = blocks::finish(writer)?;
        self.runs.push_back(run);
        self.slots.clear();
        self.arena.clear();
        Ok(())
    }

    pub(crate) fn finish(mut self, cancel: &AtomicBool) -> Result<Plan> {
        self.flush(cancel)?;
        let fan_in = ((16 << 20) / self.max_tag.max(1)).clamp(2, MAX_FAN_IN);
        Ok(Plan {
            runs: self.runs,
            fan_in,
        })
    }
}

pub(crate) struct Plan {
    runs: VecDeque<Run>,
    fan_in: usize,
}

impl Plan {
    // Simulate the same queue as compact() so progress is monotonic, even
    // when many small chunks must make additional passes.
    pub(crate) fn total_work(&self) -> u64 {
        let mut sizes: VecDeque<_> = self.runs.iter().map(|r| r.rows).collect();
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
        mut next: impl FnMut() -> Result<()>,
    ) -> Result<Stream> {
        let mut record = Packet::default();
        while self.runs.len() > self.fan_in {
            let count = self.fan_in.min(self.runs.len() - self.fan_in + 1);
            let inputs: Vec<_> = self.runs.drain(..count).collect();
            let (mut output, mut run) = new_file(
                dir,
                inputs.iter().map(|r| r.rows).sum(),
                inputs.iter().any(|r| r.plain_crc.is_none()),
            )?;
            let mut stream = Stream::open(inputs)?;
            while stream.read(&mut record)? {
                next()?;
                write_packet(&mut output, &record)?;
            }
            run.plain_crc = blocks::finish(output)?;
            self.runs.push_back(run);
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
}

impl Stream {
    fn open(runs: Vec<Run>) -> Result<Self> {
        let mut s = Self {
            heap: BinaryHeap::new(),
            sources: Vec::with_capacity(runs.len()),
        };
        for (i, run) in runs.into_iter().enumerate() {
            s.sources.push(Some(Source::open(run)?));
            s.read_head(i, Vec::new())?;
        }
        Ok(s)
    }

    fn read_head(&mut self, idx: usize, mut tag: Vec<u8>) -> Result<()> {
        let source = self.sources[idx].as_mut().ok_or_else(bad_index)?;
        // Release only after consuming every expected packet and verifying the
        // stream checksum and end of file, including a trailing partial block.
        if source.run.rows == 0 {
            if !source.reader.is_empty()? {
                return Err(bad_index());
            }
            self.sources[idx] = None;
            return Ok(());
        }
        source.run.rows -= 1;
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
        let (mut writer, mut run) = new_file(dir, 1, packed).unwrap();
        let packet = Packet {
            tag: vec![value; TAG_SUFFIX + 5],
            cells: vec![value; 70_000],
        };
        write_packet(&mut writer, &packet).unwrap();
        run.plain_crc = blocks::finish(writer).unwrap();
        run
    }

    #[test]
    fn exhausts_and_closes_each_source_before_releasing_its_own_file() {
        let dir = tempfile::tempdir().unwrap();
        let keep = dir.path().join("unrelated");
        std::fs::write(&keep, b"untouched").unwrap();
        let runs = [3, 1, 2].map(|id| one(dir.path(), id, id % 2 == 1));
        let paths = runs.each_ref().map(|run| run.path.to_path_buf());
        let mut stream = Stream::open(runs.into()).unwrap();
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
        let mut stream = Stream::open(vec![bad, one(dir.path(), 2, true)]).unwrap();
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
                let result =
                    Stream::open(vec![run]).and_then(|mut s| s.read(&mut Packet::default()));
                assert!(result.is_err());
                assert_eq!(dir.path().read_dir().unwrap().count(), 0);
            }
        }
    }

    #[test]
    fn mixed_formats_merge_in_order_and_cancelled_compaction_releases_all_files() {
        for cancel in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let plan = Plan {
                runs: [3, 1, 2, 5, 4]
                    .map(|id| one(dir.path(), id, id % 2 == 1))
                    .into(),
                fan_in: 2,
            };
            let mut done = 0;
            let expected = plan.total_work();
            let result = plan.compact(dir.path(), || {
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
