use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::DecoderOptions,
    errors::Error,
    formats::FormatOptions,
    io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions},
    meta::MetadataOptions,
    probe::Hint,
};

// One engine for this DLL instance. Playback resources live in the worker.
struct Engine {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);

// A live HTTP response cannot seek. The HTTP client bounds blocking reads.
struct Stream(Box<dyn Read + Send + Sync>);
impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> { self.0.read(buf) }
}
impl io::Seek for Stream {
    fn seek(&mut self, _: io::SeekFrom) -> io::Result<u64> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "live stream"))
    }
}
impl MediaSource for Stream {
    fn is_seekable(&self) -> bool { false }
    fn byte_len(&self) -> Option<u64> { None }
}

// Streaming linear interpolation to 48 kHz stereo. Preserve phase between packets.
#[derive(Default)]
struct Resampler {
    rate: u32,
    previous: Option<[f32; 2]>,
    phase: f64,
}
impl Resampler {
    fn convert(&mut self, input: &[f32], channels: usize, rate: u32) -> Vec<f32> {
        if channels == 0 || rate == 0 { return Vec::new(); }
        if self.rate != rate { *self = Self { rate, ..Self::default() }; }
        let mut out = Vec::new();
        let step = rate as f64 / 48000.0;
        for frame in input.chunks_exact(channels) {
            let cur = [frame[0], if channels > 1 { frame[1] } else { frame[0] }];
            if let Some(prev) = self.previous {
                while self.phase < 1.0 {
                    for ch in 0..2 {
                        out.push((prev[ch] as f64 + (cur[ch] - prev[ch]) as f64 * self.phase) as f32);
                    }
                    self.phase += step;
                }
                self.phase -= 1.0;
            }
            self.previous = Some(cur);
        }
        out
    }
}

// Reload the selection periodically without doing file I/O for every PCM block.
struct Selection {
    url: Option<String>,
    next_check: Instant,
    last_error: Option<String>,
}
impl Selection {
    fn new() -> Self {
        Self { url: None, next_check: Instant::now(), last_error: None }
    }
    fn selected(&mut self) -> Option<&str> {
        if Instant::now() >= self.next_check {
            match crate::config::load() {
                Ok(config) => {
                    if self.url.as_deref() != config.selected_url() {
                        if let Some(stream) = config.streams.get(config.selected) {
                            crate::log(&format!("radio: selected stream {}", stream.name));
                        }
                    }
                    self.url = config.selected_url().map(str::to_owned);
                    self.last_error = None;
                }
                Err(error) => {
                    if self.last_error.as_ref() != Some(&error) {
                        crate::log(&format!("radio config: {error}"));
                        self.last_error = Some(error);
                    }
                    self.url = None;
                }
            }
            self.next_check = Instant::now() + Duration::from_millis(250);
        }
        self.url.as_deref()
    }
}
fn active(url: &str, stop: &AtomicBool, selection: &mut Selection) -> bool {
    !stop.load(Ordering::Acquire) && !crate::QUIT.load(Ordering::Acquire)
        && crate::link::want_now() && selection.selected() == Some(url)
}

fn wait_until(deadline: Instant, url: &str, stop: &AtomicBool, selection: &mut Selection) -> bool {
    while Instant::now() < deadline {
        if !active(url, stop, selection) { return false; }
        std::thread::sleep(deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(20)));
    }
    active(url, stop, selection)
}

pub type AudioError = Box<dyn std::error::Error + Send + Sync>;
pub type Pcm = (Vec<f32>, usize, u32);
type Format = Box<dyn symphonia::core::formats::FormatReader>;
type Decoder = Box<dyn symphonia::core::codecs::Decoder>;

pub struct MemoryDecoder {
    format: Format,
    decoder: Decoder,
    id: u32,
}
impl MemoryDecoder {
    fn from_format(format: Format) -> Result<Self, AudioError> {
        let track = format.default_track().ok_or_else(|| io::Error::other("no audio track"))?;
        let id = track.id;
        let decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;
        Ok(Self { format, decoder, id })
    }
    pub fn next_pcm(&mut self) -> Result<Option<Pcm>, AudioError> {
        let mut errors = 0;
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(Error::IoError(e)) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
                Err(e) => return Err(e.into()),
            };
            if packet.track_id() != self.id { continue; }
            let decoded = match self.decoder.decode(&packet) {
                Ok(d) => d,
                Err(Error::DecodeError(e)) => {
                    errors += 1;
                    if errors >= 32 { return Err(Error::DecodeError(e).into()); }
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let spec = *decoded.spec();
            let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
            buf.copy_interleaved_ref(decoded);
            return Ok(Some((buf.samples().to_vec(), spec.channels.count(), spec.rate)));
        }
    }
}
fn container_decoder(mss: MediaSourceStream, hint: Hint) -> Result<MemoryDecoder, AudioError> {
    let probed = symphonia::default::get_probe().format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())?;
    MemoryDecoder::from_format(probed.format)
}
pub fn memory_decoder(bytes: Vec<u8>) -> Result<MemoryDecoder, AudioError> {
    let cursor = io::Cursor::new(bytes);
    let stream = MediaSourceStream::new(Box::new(cursor), MediaSourceStreamOptions::default());
    container_decoder(stream, Hint::new())
}
fn response_decoder(response: ureq::Response) -> Result<MemoryDecoder, AudioError> {
    let content_type = response.header("Content-Type").unwrap_or("").to_ascii_lowercase();
    let mut hint = Hint::new();
    if content_type.contains("mpeg") { hint.with_extension("mp3"); }
    else if content_type.contains("aac") { hint.with_extension("aac"); }
    else if content_type.contains("ogg") { hint.with_extension("ogg"); }
    let stream = Stream(Box::new(response.into_reader()));
    let mss = MediaSourceStream::new(Box::new(stream), MediaSourceStreamOptions::default());
    container_decoder(mss, hint)
}

enum Source {
    Direct(MemoryDecoder),
    Hls(crate::hls::Hls),
}
fn play(url: &str, stop: &AtomicBool, selection: &mut Selection) -> Result<(), AudioError> {
    let mut source = match crate::hls::resolve(url)? {
        crate::hls::Input::Direct(response) => Source::Direct(response_decoder(response)?),
        crate::hls::Input::Hls(hls) => Source::Hls(hls),
    };
    let mut segment = None;
    let mut resampler = Resampler::default();
    let mut analyzer = crate::beat::Analyzer::new();
    let mut deadline = Instant::now();
    while active(url, stop, selection) {
        let frame = match &mut source {
            Source::Direct(d) => d.next_pcm()?,
            Source::Hls(hls) => {
                if segment.is_none() { segment = hls.next_decoder(stop)?; }
                match segment.as_mut() {
                    Some(d) => {
                        let frame = d.next_pcm()?;
                        if frame.is_none() { segment = None; }
                        frame
                    }
                    None if hls.finished() => break,
                    None => continue,
                }
            }
        };
        let Some((samples, channels, rate)) = frame else {
            if matches!(source, Source::Direct(_)) { return Err("audio stream ended".into()); }
            continue;
        };
        crate::dance::MUSIC.store(true, Ordering::Relaxed);
        let pcm = resampler.convert(&samples, channels, rate);
        for block in pcm.chunks(960 * 2) {
            if !wait_until(deadline, url, stop, selection) { return Ok(()); }
            let now = crate::beat::now_s();
            analyzer.push(block, now);
            crate::inject::push(Some(block), block.len() / 2, now);
            deadline += Duration::from_secs_f64((block.len() / 2) as f64 / 48000.0);
            if deadline.elapsed() > Duration::from_millis(300) { deadline = Instant::now(); }
        }
    }
    Ok(())
}

fn run(stop: &AtomicBool) {
    let mut selection = Selection::new();
    let mut retry = Duration::from_secs(1);
    while !stop.load(Ordering::Acquire) && !crate::QUIT.load(Ordering::Acquire) {
        if crate::link::want_now() {
            if let Some(url) = selection.selected().map(str::to_owned) {
                let started = Instant::now();
                crate::inject::network_feed(true);
                let result = play(&url, stop, &mut selection);
                // play owns the response, decoder and resampler. They have all
                // been dropped before another connection can be opened.
                crate::inject::network_feed(false);
                crate::dance::MUSIC.store(false, Ordering::Relaxed);
                if let Err(e) = result { crate::log(&format!("radio: stream ended: {e}")); }
                if started.elapsed() >= Duration::from_secs(15) { retry = Duration::from_secs(1); }
                let until = Instant::now() + retry;
                while Instant::now() < until && active(&url, stop, &mut selection) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                retry = if active(&url, stop, &mut selection) {
                    (retry * 2).min(Duration::from_secs(30))
                } else { Duration::from_secs(1) };
                continue;
            }
        }
        retry = Duration::from_secs(1);
        crate::inject::network_feed(false);
        std::thread::sleep(Duration::from_millis(100));
    }
    crate::inject::network_feed(false);
    crate::dance::MUSIC.store(false, Ordering::Relaxed);
}

pub fn start() {
    let Ok(mut engine) = ENGINE.lock() else { return };
    if engine.is_some() { return; }
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = Arc::clone(&stop);
    match std::thread::Builder::new().name("radio HTTP".into()).spawn(move || run(&worker_stop)) {
        Ok(thread) => *engine = Some(Engine { stop, thread }),
        Err(e) => crate::log(&format!("radio: cannot start worker: {e}")),
    }
}

pub fn stop() -> bool {
    let Ok(mut engine) = ENGINE.lock() else { return false };
    let Some(e) = engine.as_ref() else { return true };
    e.stop.store(true, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !e.thread.is_finished() {
        if Instant::now() >= deadline { return false; }
        std::thread::sleep(Duration::from_millis(20));
    }
    engine.take().is_none_or(|e| e.thread.join().is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn http_wave_decode() {
        use std::io::Write;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + 960u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&48000u32.to_le_bytes());
        wav.extend_from_slice(&96000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&960u32.to_le_bytes());
        wav.resize(wav.len() + 960, 0);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0u8; 2048];
            let _ = socket.read(&mut request);
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", wav.len()).unwrap();
            socket.write_all(&wav).unwrap();
        });
        let response = ureq::get(&format!("http://{addr}/test.wav")).call().unwrap();
        let mut decoder = response_decoder(response).unwrap();
        let (samples, channels, rate) = decoder.next_pcm().unwrap().unwrap();
        assert_eq!(rate, 48000);
        assert_eq!(channels, 1);
        assert!(!samples.is_empty());
        server.join().unwrap();
    }
    #[test]
    fn mono_and_stereo_preserve_phase_across_packets() {
        let mut a = Resampler::default();
        let mut b = Resampler::default();
        let mut split = a.convert(&[0.0, 0.5], 1, 24000);
        split.extend(a.convert(&[1.0, 0.5], 1, 24000));
        assert_eq!(split, b.convert(&[0.0, 0.5, 1.0, 0.5], 1, 24000));
        assert!(split.chunks_exact(2).all(|p| p[0] == p[1]));
        let mut stereo = Resampler::default();
        assert_eq!(stereo.convert(&[1.0, 0.0, 0.5, -0.5], 2, 48000), vec![1.0, 0.0]);
    }
}
