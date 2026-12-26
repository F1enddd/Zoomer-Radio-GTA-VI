use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use url::Url;

type E = Box<dyn std::error::Error + Send + Sync>;
const PLAYLIST_LIMIT: u64 = 1024 * 1024;
const SEGMENT_LIMIT: u64 = 32 * 1024 * 1024;

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(3)).build()
}
fn url(s: &str) -> Result<Url, E> {
    let u = Url::parse(s)?;
    if !matches!(u.scheme(), "http" | "https") { return Err("only HTTP(S) URLs are supported".into()); }
    Ok(u)
}
fn relative(base: &Url, s: &str) -> Result<Url, E> {
    let u = base.join(s)?;
    url(u.as_str())
}
fn fetch(u: &Url) -> Result<(Url, ureq::Response), E> {
    let response = agent().get(u.as_str()).set("Icy-MetaData", "0").call()
        .map_err(|e| io::Error::other(match e {
            ureq::Error::Status(code, _) => format!("HTTP {code}"),
            ureq::Error::Transport(t) => format!("HTTP transport: {:?}", t.kind()),
        }))?;
    let final_url = url(response.get_url())?;
    Ok((final_url, response))
}
fn body(response: ureq::Response, limit: u64) -> Result<Vec<u8>, E> {
    let mut bytes = Vec::new();
    response.into_reader().take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit { return Err("response exceeds size limit".into()); }
    Ok(bytes)
}

#[derive(Debug)]
enum Playlist {
    Links(Vec<Url>),
    Media { sequence: u64, target: Duration, segments: Vec<MediaSegment>, ended: bool },
}
#[derive(Debug)]
struct MediaSegment {
    url: Url,
    init: Option<Url>,
}
fn parse(base: &Url, text: &str) -> Result<Playlist, E> {
    let mut links = Vec::new();
    let mut segments = Vec::new();
    let mut sequence = 0u64;
    let mut target = Duration::from_secs(4);
    let mut media = false;
    let mut master = false;
    let mut ended = false;
    let mut init = None;
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let line = raw.trim();
        if line.is_empty() { continue; }
        if line.starts_with("#EXT-X-STREAM-INF:") { master = true; continue; }
        if line.starts_with("#EXT-X-MEDIA-SEQUENCE:") {
            media = true;
            sequence = line.split_once(':').unwrap().1.parse()?;
        } else if line.starts_with("#EXT-X-TARGETDURATION:") {
            media = true;
            let seconds: u64 = line.split_once(':').unwrap().1.parse()?;
            target = Duration::from_secs(seconds.clamp(1, 120));
        } else if line == "#EXT-X-ENDLIST" {
            media = true; ended = true;
        } else if line.starts_with("#EXT-X-KEY:") {
            media = true;
            if !line.split_once(':').unwrap().1.split(',').any(|v| v.trim() == "METHOD=NONE") {
                return Err("encrypted HLS is unsupported".into());
            }
        } else if let Some(attrs) = line.strip_prefix("#EXT-X-MAP:") {
            if attrs.contains("BYTERANGE=") { return Err("HLS map byte ranges are unsupported".into()); }
            let uri = attrs.split("URI=\"").nth(1).and_then(|v| v.split('"').next())
                .ok_or("HLS map has no URI")?;
            init = Some(relative(base, uri)?);
            media = true;
        } else if line.starts_with("#EXT-X-BYTERANGE:") || line.starts_with("#EXT-X-SESSION-KEY:") {
            return Err("HLS byte ranges and session keys are unsupported".into());
        } else if line == "#EXT-X-DISCONTINUITY" {
            media = true;
        } else if !line.starts_with('#') {
            let url = relative(base, line)?;
            segments.push(MediaSegment { url: url.clone(), init: init.clone() });
            links.push(url);
        }
    }
    if master || !media { return Ok(Playlist::Links(links)); }
    Ok(Playlist::Media { sequence, target, segments, ended })
}

pub enum Input { Direct(ureq::Response), Hls(Hls) }
pub fn resolve(s: &str) -> Result<Input, E> {
    let mut next = url(s)?;
    for _ in 0..6 {
        let (base, response) = fetch(&next)?;
        let ct = response.header("Content-Type").unwrap_or("").to_ascii_lowercase();
        let path = base.path().to_ascii_lowercase();
        if !(ct.contains("mpegurl") || ct.contains("m3u") || path.ends_with(".m3u") || path.ends_with(".m3u8")) {
            return Ok(Input::Direct(response));
        }
        let bytes = body(response, PLAYLIST_LIMIT)?;
        let text = std::str::from_utf8(&bytes)?;
        match parse(&base, text)? {
            Playlist::Links(links) => next = links.into_iter().next().ok_or("empty playlist")?,
            Playlist::Media { sequence, target, segments, ended } => {
                let first = if ended { sequence } else { sequence.saturating_add(segments.len().saturating_sub(3) as u64) };
                return Ok(Input::Hls(Hls { base, next: first, target, ended, sequence, segments, init_cache: None }));
            }
        }
    }
    Err("playlist nesting limit exceeded".into())
}

pub struct Hls {
    base: Url,
    next: u64,
    sequence: u64,
    target: Duration,
    segments: Vec<MediaSegment>,
    ended: bool,
    init_cache: Option<(Url, Vec<u8>)>,
}
impl Hls {
    fn segment(&mut self, stop: &AtomicBool) -> Result<Option<Vec<u8>>, E> {
        loop {
            if stop.load(Ordering::Acquire) || crate::QUIT.load(Ordering::Acquire) { return Ok(None); }
            if self.next < self.sequence { self.next = self.sequence; }
            let index = self.next.saturating_sub(self.sequence) as usize;
            if let Some(segment) = self.segments.get(index) {
                let mut bytes = Vec::new();
                if let Some(init) = &segment.init {
                    if self.init_cache.as_ref().is_none_or(|(u, _)| u != init) {
                        let (_, response) = fetch(init)?;
                        self.init_cache = Some((init.clone(), body(response, PLAYLIST_LIMIT)?));
                    }
                    bytes.extend_from_slice(&self.init_cache.as_ref().unwrap().1);
                }
                let (_, response) = fetch(&segment.url)?;
                bytes.extend_from_slice(&body(response, SEGMENT_LIMIT)?);
                self.next = self.next.checked_add(1).ok_or("invalid HLS sequence")?;
                return Ok(Some(bytes));
            }
            if self.ended { return Ok(None); }
            let until = Instant::now() + (self.target / 2).min(Duration::from_secs(2));
            while Instant::now() < until {
                if stop.load(Ordering::Acquire) || crate::QUIT.load(Ordering::Acquire) { return Ok(None); }
                std::thread::sleep(Duration::from_millis(50));
            }
            let (base, response) = fetch(&self.base)?;
            let bytes = body(response, PLAYLIST_LIMIT)?;
            match parse(&base, std::str::from_utf8(&bytes)?)? {
                Playlist::Media { sequence, target, segments, ended } => {
                    if sequence < self.sequence {
                        self.next = sequence;
                        self.init_cache = None;
                    }
                    self.base = base; self.sequence = sequence; self.target = target;
                    self.segments = segments; self.ended = ended;
                }
                _ => return Err("HLS media playlist changed type".into()),
            }
            // Return to the caller so source changes are checked between reloads.
            return Ok(None);
        }
    }
    pub fn finished(&self) -> bool {
        self.ended && self.next >= self.sequence.saturating_add(self.segments.len() as u64)
    }
    pub fn next_decoder(&mut self, stop: &AtomicBool) -> Result<Option<Segment>, E> {
        let Some(mut bytes) = self.segment(stop)? else { return Ok(None) };
        if bytes.first() == Some(&0x47) && bytes.len() >= 188 { bytes = ts_audio(&bytes)?; }
        if bytes.starts_with(b"ID3") && bytes.len() >= 10 {
            let size = bytes[6..10].iter().fold(0usize, |n, b| (n << 7) | (b & 0x7f) as usize);
            let end = 10usize.saturating_add(size);
            if end > bytes.len() { return Err("truncated ID3 tag".into()); }
            bytes.drain(..end);
        }
        if bytes.len() >= 2 && bytes[0] == 0xff && bytes[1] & 0xf6 == 0xf0 {
            Ok(Some(Segment::Adts(Adts::new(bytes)?)))
        } else {
            Ok(Some(Segment::Container(crate::http_audio::memory_decoder(bytes)?)))
        }
    }
}

// Extract one MPEG audio PES stream from 188-byte transport packets.
fn ts_audio(bytes: &[u8]) -> Result<Vec<u8>, E> {
    let mut pid = None;
    let mut out = Vec::new();
    for pkt in bytes.chunks_exact(188) {
        if pkt[0] != 0x47 { return Err("invalid MPEG-TS sync".into()); }
        let p = ((pkt[1] as u16 & 0x1f) << 8) | pkt[2] as u16;
        let start = pkt[1] & 0x40 != 0;
        let control = (pkt[3] >> 4) & 3;
        if control == 0 || control == 2 { continue; }
        let off = if control == 3 { 5 + pkt[4] as usize } else { 4 };
        if off >= 188 { continue; }
        let payload = &pkt[off..];
        if start {
            if payload.len() >= 9 && payload[..3] == [0, 0, 1] && (0xc0..=0xdf).contains(&payload[3]) {
                if pid.is_none() { pid = Some(p); }
                if pid == Some(p) {
                    let h = 9 + payload[8] as usize;
                    if h > payload.len() { return Err("split PES header unsupported".into()); }
                    out.extend_from_slice(&payload[h..]);
                }
            } else if pid == Some(p) { return Err("invalid audio PES header".into()); }
        } else if pid == Some(p) { out.extend_from_slice(payload); }
    }
    if out.is_empty() { return Err("no supported audio PES stream in TS".into()); }
    Ok(out)
}

pub enum Segment {
    Container(crate::http_audio::MemoryDecoder),
    Adts(Adts),
}
pub struct Adts {
    bytes: Vec<u8>,
    pos: usize,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    timestamp: u64,
}
impl Adts {
    fn new(bytes: Vec<u8>) -> Result<Self, E> {
        use symphonia::core::codecs::{CodecParameters, DecoderOptions, CODEC_TYPE_AAC};
        if bytes.len() < 7 { return Err("truncated ADTS header".into()); }
        let object = (bytes[2] >> 6) + 1;
        let freq = (bytes[2] >> 2) & 15;
        let channels = ((bytes[2] & 1) << 2) | (bytes[3] >> 6);
        if object != 2 || freq >= 13 || !(1..=2).contains(&channels) {
            return Err("only mono/stereo AAC-LC ADTS is supported".into());
        }
        let asc = ((object as u16) << 11) | ((freq as u16) << 7) | ((channels as u16) << 3);
        let mut params = CodecParameters::new();
        params.for_codec(CODEC_TYPE_AAC).with_extra_data(asc.to_be_bytes().to_vec().into_boxed_slice());
        let decoder = symphonia::default::get_codecs().make(&params, &DecoderOptions::default())?;
        Ok(Self { bytes, pos: 0, decoder, timestamp: 0 })
    }
    fn next_pcm(&mut self) -> Result<Option<crate::http_audio::Pcm>, E> {
        use symphonia::core::{audio::SampleBuffer, formats::Packet};
        if self.pos >= self.bytes.len() { return Ok(None); }
        let b = &self.bytes[self.pos..];
        if b.len() < 7 || b[0] != 0xff || b[1] & 0xf6 != 0xf0 || b[6] & 3 != 0 {
            return Err("invalid or unsupported ADTS frame".into());
        }
        let header = if b[1] & 1 != 0 { 7 } else { 9 };
        let len = (((b[3] & 3) as usize) << 11) | ((b[4] as usize) << 3) | ((b[5] as usize) >> 5);
        if len <= header || len > b.len() { return Err("truncated ADTS frame".into()); }
        let packet = Packet::new_from_slice(0, self.timestamp, 1024, &b[header..len]);
        self.pos += len; self.timestamp += 1024;
        let decoded = self.decoder.decode(&packet)?;
        let spec = *decoded.spec();
        let mut samples = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        samples.copy_interleaved_ref(decoded);
        Ok(Some((samples.samples().to_vec(), spec.channels.count(), spec.rate)))
    }
}
impl Segment {
    pub fn next_pcm(&mut self) -> Result<Option<crate::http_audio::Pcm>, E> {
        match self {
            Self::Container(d) => d.next_pcm(),
            Self::Adts(d) => d.next_pcm(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reconnect_and_reopen_alternating_sources() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let mut first = true;
            for stream in listener.incoming().take(7) {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap();
                let (status, data): (&str, &[u8]) = if first {
                    first = false;
                    ("503 Service Unavailable", b"")
                } else {
                    match path {
                        "/a.m3u8" => ("200 OK", b"#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\na.ts\n#EXT-X-ENDLIST\n"),
                        "/b.m3u8" => ("200 OK", b"#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\nb.ts\n#EXT-X-ENDLIST\n"),
                        "/a.ts" | "/b.ts" => ("200 OK", include_bytes!("../tests/fixtures/segment0.ts")),
                        _ => panic!("unexpected {path}"),
                    }
                };
                write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len()).unwrap();
                stream.write_all(data).unwrap();
            }
        });
        assert!(resolve(&format!("http://{addr}/a.m3u8")).is_err());
        for path in ["a", "b", "a"] {
            let Input::Hls(mut hls) = resolve(&format!("http://{addr}/{path}.m3u8")).unwrap() else { panic!("expected HLS") };
            let mut segment = hls.next_decoder(&AtomicBool::new(false)).unwrap().unwrap();
            assert!(segment.next_pcm().unwrap().is_some());
        }
        server.join().unwrap();
    }
    #[test]
    fn fragmented_mp4_with_init_map() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for stream in listener.incoming().take(3) {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                let data: &[u8] = match line.split_whitespace().nth(1).unwrap() {
                    "/list.m3u8" => b"#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:1,\nsegment.m4s\n#EXT-X-ENDLIST\n",
                    "/init.mp4" => include_bytes!("../tests/fixtures/init.mp4"),
                    "/segment.m4s" => include_bytes!("../tests/fixtures/segment0.m4s"),
                    p => panic!("unexpected {p}"),
                };
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len()).unwrap();
                stream.write_all(data).unwrap();
            }
        });
        let Input::Hls(mut hls) = resolve(&format!("http://{addr}/list.m3u8")).unwrap() else { panic!("expected HLS") };
        let mut segment = hls.next_decoder(&AtomicBool::new(false)).unwrap().unwrap();
        assert!(segment.next_pcm().unwrap().is_some());
        server.join().unwrap();
    }
    #[test]
    fn live_aac_ts_redirect_and_refresh() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let mut polls = 0;
            for stream in listener.incoming().take(6) {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap();
                let (status, content_type, extra, data): (&str, &str, &str, &[u8]) = match path {
                    "/redirect" => ("302 Found", "text/plain", "Location: /master.m3u8\r\n", b""),
                    "/master.m3u8" => ("200 OK", "application/vnd.apple.mpegurl", "",
                        b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=64000\nlive.m3u8\n"),
                    "/live.m3u8" => {
                        polls += 1;
                        if polls == 1 {
                            ("200 OK", "application/vnd.apple.mpegurl", "",
                             b"#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:1,\nsegment0.ts\n")
                        } else {
                            ("200 OK", "application/vnd.apple.mpegurl", "",
                             b"#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:1\n#EXTINF:1,\nsegment1.ts\n#EXT-X-ENDLIST\n")
                        }
                    }
                    "/segment0.ts" => ("200 OK", "video/mp2t", "", include_bytes!("../tests/fixtures/segment0.ts")),
                    "/segment1.ts" => ("200 OK", "video/mp2t", "", include_bytes!("../tests/fixtures/segment1.ts")),
                    _ => panic!("unexpected path {path}"),
                };
                write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n", data.len()).unwrap();
                stream.write_all(data).unwrap();
            }
        });
        let Input::Hls(mut hls) = resolve(&format!("http://{addr}/redirect")).unwrap() else { panic!("expected HLS") };
        let stop = AtomicBool::new(false);
        let mut frames = 0;
        for _ in 0..2 {
            let mut segment = loop {
                if let Some(s) = hls.next_decoder(&stop).unwrap() { break s; }
                assert!(!hls.finished());
            };
            while let Some((pcm, channels, rate)) = segment.next_pcm().unwrap() {
                assert_eq!(channels, 2);
                assert_eq!(rate, 48000);
                frames += pcm.len() / channels;
            }
        }
        assert!(frames > 0);
        assert!(hls.finished());
        server.join().unwrap();
    }
    #[test]
    fn relative_urls_and_live_sequence() {
        let base = url("http://127.0.0.1:8000/path/list.m3u8").unwrap();
        let p = parse(&base, "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-MEDIA-SEQUENCE:42\n#EXTINF:4,\na.ts\n#EXTINF:4,\n../b.ts\n").unwrap();
        match p {
            Playlist::Media { sequence, segments, ended, .. } => {
                assert_eq!(sequence, 42); assert!(!ended);
                assert_eq!(segments[0].url.as_str(), "http://127.0.0.1:8000/path/a.ts");
                assert_eq!(segments[1].url.as_str(), "http://127.0.0.1:8000/b.ts");
            }
            _ => panic!("expected media"),
        }
    }
    #[test]
    fn m3u_and_unsupported_encryption() {
        let base = url("http://localhost/list.m3u").unwrap();
        assert!(matches!(parse(&base, "#EXTM3U\n#EXTINF:-1,Radio\nstream\n"), Ok(Playlist::Links(_))));
        assert!(matches!(parse(&base, "stream\n"), Ok(Playlist::Links(_))));
        assert!(parse(&base, "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key\"\n").is_err());
    }
    #[test]
    fn transport_stream_pes_extraction() {
        let mut pkt = [0xffu8; 188];
        pkt[0..4].copy_from_slice(&[0x47, 0x40, 0x42, 0x10]);
        pkt[4..13].copy_from_slice(&[0, 0, 1, 0xc0, 0, 0, 0x80, 0, 0]);
        pkt[13..16].copy_from_slice(&[0xff, 0xf1, 0x50]);
        assert_eq!(&ts_audio(&pkt).unwrap()[..3], &[0xff, 0xf1, 0x50]);
    }
}
