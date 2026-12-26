//! Title and artist from ID3v2, ICY stream metadata and playlist titles.
use super::metadata::Track;
use std::io::{self, Read};

/// Split the common "Artist - Title" form.
pub fn split_title(text: &str) -> Option<Track> {
    match text.split_once(" - ") {
        Some((artist, title)) => Track::new(title, artist),
        None => Track::new(text, ""),
    }
}

/// ID3v2.3/2.4 TIT2 and TPE1. Also usable for HLS timed ID3 payloads.
/// Unsynchronised and extended-header tags are not supported.
pub fn id3(data: &[u8]) -> Option<Track> {
    if data.len() < 10 || &data[..3] != b"ID3" || !(3..=4).contains(&data[3]) || data[5] & 0xC0 != 0
    {
        return None;
    }
    let version = data[3];
    let end = data.len().min(10 + size(&data[6..10], true));
    let (mut pos, mut title, mut artist) = (10, String::new(), String::new());
    while pos + 10 <= end {
        let id = &data[pos..pos + 4];
        let len = size(&data[pos + 4..pos + 8], version == 4);
        pos += 10;
        if len == 0 || len > end - pos {
            break;
        }
        let body = &data[pos..pos + len];
        if id == b"TIT2" {
            title = text(body);
        } else if id == b"TPE1" {
            artist = text(body);
        }
        pos += len;
    }
    Track::new(&title, &artist)
}

fn size(bytes: &[u8], syncsafe: bool) -> usize {
    let shift = if syncsafe { 7 } else { 8 };
    bytes.iter().fold(0, |n, &b| (n << shift) | usize::from(b))
}

fn text(body: &[u8]) -> String {
    let (encoding, mut raw) = (body[0], &body[1..]);
    let decoded = match encoding {
        1 | 2 => {
            let mut big = encoding == 2;
            if raw.starts_with(&[0xFF, 0xFE]) {
                (big, raw) = (false, &raw[2..]);
            } else if raw.starts_with(&[0xFE, 0xFF]) {
                (big, raw) = (true, &raw[2..]);
            }
            let units: Vec<u16> = raw
                .chunks_exact(2)
                .map(|c| {
                    let pair = [c[0], c[1]];
                    if big {
                        u16::from_be_bytes(pair)
                    } else {
                        u16::from_le_bytes(pair)
                    }
                })
                .collect();
            String::from_utf16_lossy(&units)
        }
        3 => String::from_utf8_lossy(raw).into_owned(),
        _ => raw.iter().map(|&b| char::from(b)).collect(),
    };
    decoded.split('\0').next().unwrap_or("").to_owned()
}

/// Removes ICY metadata blocks from a stream and remembers the last title.
/// Create it only when the server sent `icy-metaint`.
pub struct IcyReader<R> {
    inner: R,
    interval: usize,
    left: usize,
    track: Option<Track>,
}

impl<R: Read> IcyReader<R> {
    pub fn new(inner: R, interval: usize) -> Option<Self> {
        (interval > 0).then_some(Self {
            inner,
            interval,
            left: interval,
            track: None,
        })
    }

    pub fn track(&self) -> Option<&Track> {
        self.track.as_ref()
    }

    /// Returns false if the stream ended on a block boundary.
    fn read_block(&mut self) -> io::Result<bool> {
        let mut length = [0];
        if self.inner.read(&mut length)? == 0 {
            return Ok(false);
        }
        if length[0] == 0 {
            return Ok(true); // unchanged
        }
        let mut block = vec![0; usize::from(length[0]) * 16];
        self.inner.read_exact(&mut block)?;
        let block = decode_icy(&block);
        if let Some((_, rest)) = block.split_once("StreamTitle='") {
            if let Some((value, _)) = rest.split_once("';") {
                self.track = split_title(value);
            }
        }
        Ok(true)
    }
}

/// UTF-8, else Windows-1251 (common with Russian stations).
fn decode_icy(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    bytes
        .iter()
        .map(|&b| match b {
            0xC0..=0xFF => char::from_u32(0x410 + u32::from(b - 0xC0)).unwrap_or('?'),
            0xA8 => '\u{401}',
            0xB8 => '\u{451}',
            0xB9 => '\u{2116}',
            0x92 => '\u{2019}',
            0x96 => '\u{2013}',
            0x97 => '\u{2014}',
            _ => char::from(b),
        })
        .collect()
}

impl<R: Read> Read for IcyReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.left == 0 {
            if !self.read_block()? {
                return Ok(0);
            }
            self.left = self.interval;
        }
        let max = buf.len().min(self.left);
        let count = self.inner.read(&mut buf[..max])?;
        self.left -= count;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strips_icy_blocks() {
        let mut data = b"abcd".to_vec();
        data.push(2);
        let mut block = b"StreamTitle='Band - Song';".to_vec();
        block.resize(32, 0);
        data.extend(block);
        data.extend(b"efgh");
        let mut reader = IcyReader::new(data.as_slice(), 4).unwrap();
        let mut audio = Vec::new();
        reader.read_to_end(&mut audio).unwrap();
        assert_eq!(audio, b"abcdefgh");
        assert_eq!(reader.track(), Track::new("Song", "Band").as_ref());
    }
    #[test]
    fn decodes_utf8_and_cp1251() {
        assert_eq!(decode_icy("Кино - Пачка".as_bytes()), "Кино - Пачка");
        assert_eq!(decode_icy(b"\xCA\xE8\xED\xEE \x97 \xB8"), "Кино — ё");
    }
    #[test]
    fn reads_id3() {
        let mut tag = b"ID3\x03\x00\x00\x00\x00\x00\x0f".to_vec();
        tag.extend(b"TIT2\x00\x00\x00\x05\x00\x00\x03Song");
        assert_eq!(id3(&tag), Track::new("Song", ""));
        assert!(id3(b"ID3").is_none());
    }
}
