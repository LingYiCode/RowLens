//! Strict streaming conversion before CSV framing. Only the selected encoding
//! is ever tried. Decoded bytes live for a single chunk, never a second file.

use std::io::{BufRead, Seek, SeekFrom};

use encoding_rs::{Decoder, DecoderResult};

type Result<T> = std::result::Result<T, ReadError>;

#[derive(Debug, thiserror::Error)]
pub(crate) enum ReadError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("原文件第 {byte} 字节，{message}")]
    Decoding { byte: u64, message: String },
}

/// Input text encoding. GBK and GB18030 share the WHATWG decoder. Big5
/// likewise uses the WHATWG mapping, including its extended characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Encoding {
    #[default]
    Utf8,
    Gb18030,
    Big5,
    Utf16Le,
    Utf16Be,
}

impl Encoding {
    pub const ALL: [Self; 5] = [
        Self::Utf8,
        Self::Gb18030,
        Self::Big5,
        Self::Utf16Le,
        Self::Utf16Be,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Gb18030 => "GBK / GB18030",
            Self::Big5 => "Big5",
            Self::Utf16Le => "UTF-16LE",
            Self::Utf16Be => "UTF-16BE",
        }
    }

    fn decoder(self) -> Option<Decoder> {
        let encoding = match self {
            Self::Utf8 => return None,
            Self::Gb18030 => encoding_rs::GB18030,
            Self::Big5 => encoding_rs::BIG5,
            Self::Utf16Le => encoding_rs::UTF_16LE,
            Self::Utf16Be => encoding_rs::UTF_16BE,
        };
        // A decoder with BOM sniffing could silently change the user's choice.
        Some(encoding.new_decoder_without_bom_handling())
    }

    fn bom_len(self, bytes: &[u8]) -> Result<usize> {
        let (detected, len) = match bytes {
            [0xff, 0xfe, 0, 0, ..] | [0, 0, 0xfe, 0xff, ..] => {
                return Err(ReadError::Decoding {
                    byte: 1,
                    message: "可能是 UTF-32 或以空字符开头的 UTF-16，请先转换为 UTF-8".into(),
                });
            }
            [0xef, 0xbb, 0xbf, ..] => (Self::Utf8, 3),
            [0xff, 0xfe, ..] => (Self::Utf16Le, 2),
            [0xfe, 0xff, ..] => (Self::Utf16Be, 2),
            _ => return Ok(0),
        };
        if self != detected {
            return Err(ReadError::Decoding {
                byte: 1,
                message: format!("检测到 {} BOM，请选择匹配的输入编码", detected.label()),
            });
        }
        Ok(len)
    }
}

pub(crate) struct TextReader<R> {
    source: R,
    decoded: Option<Decoded>,
    /// Physical bytes consumed from the source, including the BOM. This can
    /// lead the CSV parser by at most one decoded chunk.
    pub(crate) offset: u64,
}

impl<R: BufRead + Seek> TextReader<R> {
    pub(crate) fn new(mut source: R, encoding: Encoding) -> Result<Self> {
        let first = source.fill_buf()?;
        let skip = if first.len() >= 4 {
            let skip = encoding.bom_len(first)?;
            source.consume(skip);
            skip
        } else {
            // A short read need not be EOF. Only this uncommon path revisits
            // the first bytes of the (regular, seekable) input file.
            let mut prefix = [0; 4];
            let mut n = 0;
            while n < prefix.len() {
                let bytes = source.fill_buf()?;
                if bytes.is_empty() {
                    break;
                }
                let take = bytes.len().min(prefix.len() - n);
                prefix[n..n + take].copy_from_slice(&bytes[..take]);
                source.consume(take);
                n += take;
            }
            let skip = encoding.bom_len(&prefix[..n])?;
            source.seek(SeekFrom::Start(skip as u64))?;
            skip
        };
        Ok(Self {
            source,
            decoded: encoding.decoder().map(Decoded::new),
            offset: skip as u64,
        })
    }

    pub(crate) fn fill_buf(&mut self) -> Result<&[u8]> {
        match &mut self.decoded {
            None => Ok(self.source.fill_buf()?),
            Some(state) => state.fill(&mut self.source, &mut self.offset),
        }
    }

    pub(crate) fn consume(&mut self, count: usize) {
        match &mut self.decoded {
            None => {
                self.source.consume(count);
                self.offset += count as u64;
            }
            Some(state) => state.start += count,
        }
    }
}

struct Decoded {
    decoder: Decoder,
    buffer: Box<[u8]>,
    start: usize,
    end: usize,
    finished: bool,
    malformed: Option<u64>,
}

impl Decoded {
    fn new(decoder: Decoder) -> Self {
        Self {
            decoder,
            buffer: vec![0; 64 << 10].into_boxed_slice(),
            start: 0,
            end: 0,
            finished: false,
            malformed: None,
        }
    }

    fn fill(&mut self, source: &mut impl BufRead, offset: &mut u64) -> Result<&[u8]> {
        while self.start == self.end {
            // A bad byte may follow many complete records in this buffer.
            // Expose their valid prefix before reporting it to the parser.
            if let Some(byte) = self.malformed {
                return Err(invalid_byte(byte));
            }
            if self.finished {
                return Ok(&[]);
            }
            let input = source.fill_buf()?;
            let eof = input.is_empty();
            let (result, read, written) =
                self.decoder
                    .decode_to_utf8_without_replacement(input, &mut self.buffer, eof);
            source.consume(read);
            *offset += read as u64;
            self.start = 0;
            self.end = written;
            match result {
                DecoderResult::InputEmpty => self.finished = eof,
                DecoderResult::OutputFull => debug_assert!(written != 0),
                DecoderResult::Malformed(len, after) => {
                    // Both the invalid sequence and decoder lookahead can
                    // span multiple source chunks. Subtract from the total.
                    self.malformed = Some(*offset - u64::from(len) - u64::from(after));
                }
            }
        }
        Ok(&self.buffer[self.start..self.end])
    }
}

pub(crate) fn invalid_byte(offset: u64) -> ReadError {
    ReadError::Decoding {
        byte: offset + 1,
        message: "字节序列无效，请检查输入编码".into(),
    }
}

#[cfg(test)]
mod tests;
