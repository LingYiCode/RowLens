//! Handle temporary allocation failures during a single filesystem transfer.
//! This wrapper belongs below every buffer. Only an individual read/write
//! returning Err guarantees that the caller's position has not advanced.

use std::fs::File;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::time::Duration;

pub(crate) struct Transfer<T = File> {
    inner: T,
    context: &'static str,
    write_failure: Option<ErrorKind>,
}

impl<T> Transfer<T> {
    pub(crate) fn new(inner: T, context: &'static str) -> Self {
        Self {
            inner,
            context,
            write_failure: None,
        }
    }
}

fn transfer(
    mut size: usize,
    context: &'static str,
    mut attempt: impl FnMut(usize) -> io::Result<usize>,
) -> io::Result<usize> {
    let mut failure = match attempt(size) {
        Err(e) if e.kind() == ErrorKind::OutOfMemory => e,
        result => return result,
    };
    // A short success is progress. Let read_exact/write_all continue at the
    // next byte, even if the smaller transfer used only part of its slice.
    for (cap, delay_ms) in [(64 << 10, 1), (16 << 10, 4), (4 << 10, 16)] {
        size = size.min((size / 2).clamp(4 << 10, cap));
        std::thread::sleep(Duration::from_millis(delay_ms));
        match attempt(size) {
            Err(e) if e.kind() == ErrorKind::OutOfMemory => failure = e,
            result => return result,
        }
    }
    Err(io::Error::new(
        failure.kind(),
        format!("{context}失败，缩小读写块并重试后仍无法分配内存（{failure}）"),
    ))
}

impl<T: Read> Read for Transfer<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        transfer(buf.len(), self.context, |n| self.inner.read(&mut buf[..n]))
    }
}

impl<T: Write> Write for Transfer<T> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // A buffered writer can try to flush again during Drop. After a
        // terminal error the output is discarded, so block any such replay.
        if let Some(kind) = self.write_failure {
            return Err(kind.into());
        }
        let result = transfer(buf.len(), self.context, |n| self.inner.write(&buf[..n]));
        match &result {
            Err(e) if e.kind() != ErrorKind::Interrupted => self.write_failure = Some(e.kind()),
            Ok(0) if !buf.is_empty() => self.write_failure = Some(ErrorKind::WriteZero),
            _ => {}
        }
        result
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl<T: Seek> Seek for Transfer<T> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::io::{BufRead, BufReader, BufWriter, Cursor};

    type Step = Result<usize, ErrorKind>;
    const OOM: Step = Err(ErrorKind::OutOfMemory);
    const BLOCK: usize = 512 << 10;

    struct ScriptedFile {
        data: Cursor<Vec<u8>>,
        steps: VecDeque<Step>,
        requests: Vec<usize>,
    }

    impl ScriptedFile {
        fn new(data: Vec<u8>, steps: impl Into<VecDeque<Step>>) -> Self {
            Self {
                data: Cursor::new(data),
                steps: steps.into(),
                requests: Vec::new(),
            }
        }

        fn next(&mut self, size: usize) -> io::Result<usize> {
            self.requests.push(size);
            let step = self.steps.pop_front().unwrap_or(Ok(size));
            #[cfg(target_os = "linux")]
            if step == OOM {
                // Reproduce ENOMEM from read(2) on WSL DrvFS.
                return Err(io::Error::from_raw_os_error(12));
            }
            let limit = step?;
            Ok(size.min(limit))
        }
    }

    impl Read for ScriptedFile {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.next(buf.len())?;
            self.data.read(&mut buf[..n])
        }
    }

    impl Write for ScriptedFile {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let n = self.next(buf.len())?;
            self.data.write(&buf[..n])
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn merge_read_falls_back_from_128_kib_then_resumes_full_blocks() {
        const BUFFER: usize = 128 << 10;
        let data: Vec<_> = (0..BUFFER * 2).map(|i| (i % 251) as u8).collect();
        let mut source = ScriptedFile::new(data.clone(), [Ok(BUFFER), OOM, OOM, OOM]);
        let mut reader =
            BufReader::with_capacity(BUFFER, Transfer::new(&mut source, "临时排序文件读取"));
        let mut output = Vec::new();
        loop {
            let chunk = reader.fill_buf().unwrap();
            let n = chunk.len();
            if n == 0 {
                break;
            }
            output.extend_from_slice(chunk);
            reader.consume(n);
        }
        assert_eq!(output, data);
        assert_eq!(
            source.requests,
            [BUFFER, BUFFER, 64 << 10, 16 << 10, 4 << 10, BUFFER, BUFFER]
        );
    }

    #[test]
    fn short_reads_and_writes_resume_without_skipping_or_repeating_bytes() {
        let data: Vec<_> = (0..BLOCK + 13).map(|i| (i % 251) as u8).collect();
        let steps = [Ok(13), OOM, OOM, Ok(17), OOM];
        let requests = [
            BLOCK + 13,
            BLOCK,
            64 << 10,
            16 << 10,
            BLOCK - 17,
            64 << 10,
            BLOCK - 17 - (64 << 10),
        ];
        let mut source = ScriptedFile::new(data.clone(), steps);
        let mut output = vec![0; data.len()];
        Transfer::new(&mut source, "读取")
            .read_exact(&mut output)
            .unwrap();
        assert_eq!(output, data);
        assert_eq!(source.requests, requests);

        let mut target = ScriptedFile::new(Vec::new(), steps);
        let mut writer = BufWriter::with_capacity(BLOCK * 2, Transfer::new(&mut target, "写入"));
        writer.write_all(&data).unwrap();
        writer.flush().unwrap();
        drop(writer);
        assert_eq!(target.data.into_inner(), data);
        assert_eq!(target.requests, requests);
    }

    #[test]
    fn persistent_failure_is_bounded_even_when_buffer_is_dropped() {
        let mut target = ScriptedFile::new(Vec::new(), [Ok(9), OOM, OOM, OOM, OOM]);
        let mut writer =
            BufWriter::with_capacity(BLOCK * 2, Transfer::new(&mut target, "临时写入"));
        writer.write_all(&vec![7; BLOCK + 9]).unwrap();
        let error = writer.flush().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::OutOfMemory);
        assert!(error.to_string().contains("临时写入"));
        drop(writer);
        assert_eq!(
            target.requests,
            [BLOCK + 9, BLOCK, 64 << 10, 16 << 10, 4 << 10]
        );
        assert_eq!(target.data.into_inner(), [7; 9]);

        let mut source = ScriptedFile::new(vec![42], [OOM; 4]);
        let error = Transfer::new(&mut source, "输入读取")
            .read(&mut [0])
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::OutOfMemory);
        assert!(error.to_string().contains("输入读取"));
        assert_eq!(source.requests, [1; 4]);
        assert_eq!(source.data.position(), 0);
    }

    #[test]
    fn unrelated_errors_and_eof_are_returned_without_retry() {
        let mut source = ScriptedFile::new(vec![1], [Err(ErrorKind::PermissionDenied), Ok(0)]);
        let mut reader = Transfer::new(&mut source, "读取");
        assert_eq!(
            reader.read(&mut [0]).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        assert_eq!(reader.read(&mut [0]).unwrap(), 0);
        assert_eq!(source.requests, [1, 1]);

        let mut target = ScriptedFile::new(Vec::new(), [OOM, Err(ErrorKind::StorageFull)]);
        let error = Transfer::new(&mut target, "写入").write(b"x").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::StorageFull);
        assert_eq!(target.requests, [1, 1]);
        assert_eq!(target.data.position(), 0);
    }

    #[test]
    fn interrupted_writes_remain_retryable_by_write_all() {
        let mut target = ScriptedFile::new(Vec::new(), [Ok(1), Err(ErrorKind::Interrupted)]);
        Transfer::new(&mut target, "写入")
            .write_all(b"abc")
            .unwrap();
        assert_eq!(target.requests, [3, 2, 2]);
        assert_eq!(target.data.into_inner(), b"abc");
    }
}
