//! Independent, bounded blocks for the temporary sort runs only. A block can
//! cross a packet boundary. The result spool and its seek offsets never change.

use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};

use lz4_flex::block::{compress_into, decompress_into, get_maximum_output_size};

const BLOCK: usize = 64 << 10;
const HEADER: usize = 12;

fn corrupt() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "临时排序文件损坏，请重新对账")
}

fn check_eof(err: io::Error) -> io::Error {
    match err.kind() {
        io::ErrorKind::UnexpectedEof => corrupt(),
        _ => err,
    }
}

/// Sample the start, middle and end of a run before choosing a format.
/// Poorly compressible runs keep the original, unframed sequential I/O.
pub(super) fn worthwhile(data: &[u8]) -> bool {
    if data.len() < 4096 {
        return false;
    }
    let mut encoded = vec![0; get_maximum_output_size(BLOCK)];
    let last = data.len().saturating_sub(BLOCK);
    let samples = if last == 0 { 1 } else { 3 };
    [0, last / 2, last].into_iter().take(samples).any(|start| {
        let slice = &data[start..(start + BLOCK).min(data.len())];
        compress_into(slice, &mut encoded).is_ok_and(|n| n < slice.len() * 7 / 8)
    })
}

pub(super) type Writer<W> = BufWriter<Encoder<BufWriter<W>>>;

/// Buffer packets into blocks and coalesce small compressed writes to disk.
pub(super) fn writer<W: Write>(output: W, packed: bool) -> Writer<W> {
    // Plain runs bypass the inner buffer. Keep the original 512 KiB I/O
    // buffer and check the whole stream against a checksum held in memory.
    let inner = BufWriter::with_capacity(if packed { 384 << 10 } else { 0 }, output);
    let capacity = if packed {
        get_maximum_output_size(BLOCK)
    } else {
        0
    };
    let encoder = Encoder {
        output: inner,
        encoded: vec![0; capacity],
        misses: 0,
        skip: 0,
        plain: (!packed).then(crc32fast::Hasher::new),
    };
    BufWriter::with_capacity(if packed { BLOCK } else { 512 << 10 }, encoder)
}

pub(super) fn finish<W: Write>(mut writer: Writer<W>) -> io::Result<Option<u32>> {
    writer.flush()?;
    Ok(writer.get_mut().plain.take().map(|hash| hash.finalize()))
}

pub(super) struct Encoder<W> {
    output: W,
    encoded: Vec<u8>,
    misses: u8,
    skip: u8,
    plain: Option<crc32fast::Hasher>,
}

impl<W> Encoder<W> {
    // Reprobe every 2 MiB after three poorly compressible blocks. The
    // decision affects only disk space, never which rows are compared.
    fn compress(&mut self, bytes: &[u8]) -> io::Result<Option<usize>> {
        if self.skip > 0 {
            self.skip -= 1;
            return Ok(None);
        }
        let n = compress_into(bytes, &mut self.encoded)
            .map_err(|_| io::Error::other("临时排序文件压缩失败"))?;
        if n < bytes.len() * 7 / 8 {
            self.misses = 0;
            return Ok(Some(n));
        }
        self.misses = (self.misses + 1).min(3);
        if self.misses == 3 {
            self.skip = 31;
        }
        Ok(None)
    }
}

impl<W: Write> Write for Encoder<W> {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        if input.is_empty() {
            return Ok(0);
        }
        if let Some(hash) = &mut self.plain {
            self.output.write_all(input)?;
            hash.update(input);
            return Ok(input.len());
        }
        // BufWriter can forward very wide packets directly.
        let raw = &input[..input.len().min(BLOCK)];
        let data = match self.compress(raw)? {
            Some(n) => &self.encoded[..n],
            None => raw,
        };
        let mut header = [0; HEADER];
        header[..4].copy_from_slice(&(raw.len() as u32).to_le_bytes());
        header[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
        header[8..].copy_from_slice(&crc32fast::hash(raw).to_le_bytes());
        self.output.write_all(&header)?;
        self.output.write_all(data)?;
        Ok(raw.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

struct Checked<R> {
    input: R,
    plain: Option<(crc32fast::Hasher, u32)>,
}

impl<R: Read> Read for Checked<R> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        let n = self.input.read(dst)?;
        if let Some((hash, _)) = &mut self.plain {
            hash.update(&dst[..n]);
        }
        Ok(n)
    }
}

pub(super) struct Reader<R> {
    source: BufReader<Checked<R>>,
    raw: Vec<u8>,
    start: usize,
    end: usize,
}

impl<R: Read> Reader<R> {
    pub(super) fn new(input: R, plain_crc: Option<u32>) -> Self {
        // Two buffers replace the previous 128 KiB per merge input.
        Self {
            source: BufReader::with_capacity(
                if plain_crc.is_some() {
                    2 * BLOCK
                } else {
                    BLOCK
                },
                Checked {
                    input,
                    plain: plain_crc.map(|crc| (crc32fast::Hasher::new(), crc)),
                },
            ),
            raw: vec![0; if plain_crc.is_some() { 0 } else { BLOCK }],
            start: 0,
            end: 0,
        }
    }

    pub(super) fn is_empty(&mut self) -> io::Result<bool> {
        if self.start != self.end || !self.source.fill_buf()?.is_empty() {
            return Ok(false);
        }
        if let Some((hash, crc)) = &self.source.get_ref().plain
            && hash.clone().finalize() != *crc
        {
            return Err(corrupt());
        }
        Ok(true)
    }

    #[inline]
    pub(super) fn read_exact(&mut self, dst: &mut [u8]) -> io::Result<()> {
        if self.raw.is_empty() {
            return self.source.read_exact(dst).map_err(check_eof);
        }
        if dst.len() <= self.end - self.start {
            let end = self.start + dst.len();
            dst.copy_from_slice(&self.raw[self.start..end]);
            self.start = end;
            return Ok(());
        }
        self.read_boundary(dst)
    }

    fn read_boundary(&mut self, mut dst: &mut [u8]) -> io::Result<()> {
        while !dst.is_empty() {
            if self.start == self.end {
                self.refill().map_err(check_eof)?;
            }
            let n = dst.len().min(self.end - self.start);
            dst[..n].copy_from_slice(&self.raw[self.start..self.start + n]);
            self.start += n;
            dst = &mut dst[n..];
        }
        Ok(())
    }

    fn refill(&mut self) -> io::Result<()> {
        let mut header = [0; HEADER];
        self.source.read_exact(&mut header)?;
        let len = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
        let stored = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        let checksum = u32::from_le_bytes(header[8..].try_into().unwrap());
        if !(1..=BLOCK).contains(&len) || !(1..=len).contains(&stored) {
            return Err(corrupt());
        }
        let raw = &mut self.raw[..len];
        if stored == len {
            self.source.read_exact(raw)?;
        } else {
            // Only a compressed block straddling two reads needs a temporary
            // copy. Drop it before decoding the next stream, even at 48-way fan-in.
            let buffer = self.source.fill_buf()?;
            let decoded = if buffer.len() >= stored {
                let result = decompress_into(&buffer[..stored], raw);
                self.source.consume(stored);
                result
            } else {
                let mut data = vec![0; stored];
                self.source.read_exact(&mut data)?;
                decompress_into(&data, raw)
            };
            if decoded.map_err(|_| corrupt())? != len {
                return Err(corrupt());
            }
        }
        if crc32fast::hash(raw) != checksum {
            return Err(corrupt());
        }
        self.start = 0;
        self.end = len;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(len: usize) -> Vec<u8> {
        let mut x = 0x12345678_u32;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect()
    }

    fn encode(data: &[u8], packed: bool) -> (Vec<u8>, Option<u32>) {
        let mut result = Vec::new();
        let mut out = writer(&mut result, packed);
        out.write_all(data).unwrap();
        let checksum = finish(out).unwrap();
        (result, checksum)
    }

    struct Short<'a>(&'a [u8]);

    impl Read for Short<'_> {
        fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
            let n = dst.len().min(13);
            self.0.read(&mut dst[..n])
        }
    }

    #[test]
    fn short_reads_and_wide_packets_cross_block_boundaries_losslessly() {
        let mut data = noise(BLOCK + 3);
        data.extend_from_slice("华东,\"一级\"\n仓库".repeat(13_000).as_bytes());
        data.extend(noise(BLOCK + 17));
        for packed in [true, false] {
            let (disk, crc) = encode(&data, packed);
            assert_eq!(crc.is_none(), packed);
            let mut input = Reader::new(Short(&disk), crc);
            assert!(!input.is_empty().unwrap());
            let mut restored = vec![0; data.len()];
            for buf in restored.chunks_mut(BLOCK + 19) {
                input.read_exact(buf).unwrap();
            }
            assert_eq!(restored, data);
            assert!(input.is_empty().unwrap());
        }
    }

    #[test]
    fn incompressible_runs_stay_plain_and_mixed_runs_resume_compression() {
        assert!(!worthwhile(&[0; 2048]));
        let random = noise(34 * BLOCK);
        assert!(!worthwhile(&random));
        assert_eq!(encode(&random, false).0, random);
        let mut mixed = random;
        mixed.extend(vec![42; BLOCK]);
        assert!(worthwhile(&mixed));
        let (disk, crc) = encode(&mixed, true);
        assert!(disk.len() < mixed.len() - BLOCK / 2);
        let mut input = Reader::new(disk.as_slice(), crc);
        let mut out = vec![0; mixed.len()];
        input.read_exact(&mut out).unwrap();
        assert_eq!(out, mixed);
        assert!(input.is_empty().unwrap());
    }

    #[test]
    fn rejects_forged_sizes_corrupt_data_and_short_frames() {
        let original = vec![b'x'; BLOCK - 2];
        let (bytes, _) = encode(&original, true);
        let mut out = vec![0; original.len()];
        let mut reject = |data: &[u8]| {
            let err = Reader::new(data, None).read_exact(&mut out).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        };
        for n in [0, 1, HEADER - 1, HEADER, bytes.len() - 1] {
            reject(&bytes[..n]);
        }
        for (offset, n) in [
            (0, 0),
            (0, u32::MAX),
            (0, BLOCK as u32),
            (4, 0),
            (4, u32::MAX),
        ] {
            let mut data = bytes.clone();
            data[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
            reject(&data);
        }
        for index in [8, HEADER, bytes.len() - 1] {
            let mut data = bytes.clone();
            data[index] ^= 1;
            reject(&data);
        }
        let (mut raw, _) = encode(&noise(original.len()), true);
        raw[HEADER] ^= 1;
        reject(&raw);
        let (mut plain, crc) = encode(&original, false);
        plain[0] ^= 1;
        let mut input = Reader::new(plain.as_slice(), crc);
        input.read_exact(&mut out).unwrap();
        assert_eq!(
            input.is_empty().unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
