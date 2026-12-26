//! External merge sort. Only the sort tags are held for the heap heads, not
//! whole records. A single very wide key reduces the merge fan-in.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use tempfile::{NamedTempFile, TempPath};

use crate::pack::{MAX_PACKED, Packet, TAG_SUFFIX, bad_index};
use crate::transfer::Transfer;
use crate::{Error, Result, check_cancel};

const RUN_BUFFER: usize = 128 * 1024;
const MAX_FAN_IN: usize = 48;

pub(crate) struct Run {
    path: TempPath,
    rows: u64,
}

fn new_file(dir: &Path, rows: u64) -> Result<(BufWriter<Transfer>, Run)> {
    let (file, path) = NamedTempFile::new_in(dir)?.into_parts();
    Ok((
        BufWriter::with_capacity(512 * 1024, Transfer::new(file, "临时排序文件写入")),
        Run { path, rows },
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
            let (mut writer, run) = new_file(self.dir, 1)?;
            write_packet(&mut writer, packet)?;
            writer.flush()?;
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
        let (mut writer, run) = new_file(self.dir, self.slots.len() as u64)?;
        for chunk in self.slots.chunks(1024) {
            check_cancel(cancel)?;
            for slot in chunk {
                writer.write_all(&self.arena[slot.start as usize..slot.end as usize])?;
            }
        }
        writer.flush()?;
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
            let (mut output, run) = new_file(dir, inputs.iter().map(|r| r.rows).sum())?;
            let mut stream = Stream::open(inputs)?;
            while stream.read(&mut record)? {
                next()?;
                write_packet(&mut output, &record)?;
            }
            output.flush()?;
            self.runs.push_back(run);
        }
        Stream::open(self.runs.into())
    }
}

type Head = Reverse<(Vec<u8>, usize, usize)>;

pub(crate) struct Stream {
    heap: BinaryHeap<Head>,
    readers: Vec<BufReader<Transfer>>,
    // Delete run files after the readers close, including on cancellation.
    _runs: Vec<Run>,
}

impl Stream {
    fn open(runs: Vec<Run>) -> Result<Self> {
        let mut s = Self {
            heap: BinaryHeap::new(),
            readers: Vec::new(),
            _runs: runs,
        };
        for i in 0..s._runs.len() {
            s.readers.push(BufReader::with_capacity(
                RUN_BUFFER,
                Transfer::new(File::open(&s._runs[i].path)?, "临时排序文件读取"),
            ));
            s.read_head(i, Vec::new())?;
        }
        Ok(s)
    }

    fn read_head(&mut self, idx: usize, mut tag: Vec<u8>) -> Result<()> {
        let reader = &mut self.readers[idx];
        if reader.fill_buf()?.is_empty() {
            return Ok(());
        }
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
        self.readers[idx].read_exact(&mut packet.cells)?;
        let old = std::mem::replace(&mut packet.tag, tag);
        self.read_head(idx, old)?;
        Ok(true)
    }
}
