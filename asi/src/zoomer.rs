//! The stations of radio.toml, one wheel entry each. A control thread follows the game (link::poll_want), plays the
//! station the player is tuned to, skips MP3 files (d-pad left + B / X, pad.rs) and feeds the hook's ring (inject::push_pcm). Each file or stream is
//! decoded by Symphonia (HTTP) or Media Foundation (local audio) on its own thread, so a slow network never holds up the controls.
pub mod audio;
use crate::config;
mod icy;
pub mod metadata;
mod now;
pub mod source;
pub mod tags;

use crate::{log, songs};
use config::Config;
use metadata::Track;
use source::Source;
use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

/// Frames kept queued in the ring: 150 ms (inject.rs skips ahead above 300 ms).
const TARGET: usize = 7200;
const RETRY: Duration = Duration::from_secs(5);

static STOP: AtomicBool = AtomicBool::new(false);
static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static DECODERS: AtomicU32 = AtomicU32::new(0);

enum Msg {
    Pcm(Vec<f32>),
    End,
    Failed(String),
}

pub fn start() {
    let Ok(mut t) = THREAD.lock() else { return };
    if t.is_some() || crate::QUIT.load(Ordering::SeqCst) {
        return;
    }
    STOP.store(false, Ordering::SeqCst);
    match std::thread::Builder::new()
        .name("zoomer player".into())
        .spawn(run)
    {
        Ok(h) => *t = Some(h),
        Err(e) => log(&format!("zoomer: thread spawn failed: {e}")),
    }
}

/// Stop for an unload. false = a thread still runs (a decoder stuck in the network): do not unload.
pub fn stop() -> bool {
    STOP.store(true, Ordering::SeqCst);
    let Ok(mut t) = THREAD.lock() else {
        return false;
    };
    let t0 = Instant::now();
    while t.as_ref().is_some_and(|h| !h.is_finished()) || DECODERS.load(Ordering::SeqCst) != 0 {
        if t0.elapsed() > Duration::from_secs(5) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    *t = None;
    true
}

/// The stations of radio.toml, read once: the wheel is built from them at start-up (at most setup::MAX_STATIONS).
pub fn stations() -> &'static [Config] {
    static STATIONS: OnceLock<Vec<Config>> = OnceLock::new();
    STATIONS.get_or_init(|| {
        let path = crate::our_dir().join("radio.toml");
        let result = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| Config::parse_all(&t));
        match result {
            Ok(stations) => {
                log(&format!(
                    "zoomer: {} station(s) in radio.toml",
                    stations.len()
                ));
                stations
            }
            Err(e) => {
                log(&format!("zoomer: radio.toml: {e}"));
                Vec::new()
            }
        }
    })
}

/// ID3v2 title and artist of a local file, else its file name.
fn file_tags(path: &Path) -> (String, String) {
    let mut head = Vec::new();
    if let Ok(f) = std::fs::File::open(path) {
        let _ = f.take(256 * 1024).read_to_end(&mut head);
    }
    match tags::id3(&head) {
        Some(t) => (t.title, t.artist),
        None => (
            path.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            String::new(),
        ),
    }
}

/// A folder station left in the middle of a file: its decoder waits on the full channel until the player returns.
struct Parked {
    rx: Receiver<Msg>,
    pending: VecDeque<f32>,
    /// Title and artist on the wheel.
    now: (String, String),
}

/// Where each folder starts after a game launch, so it is not the first file every time.
fn first_tracks(n: usize) -> Vec<isize> {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    (0..n as u32)
        .map(|i| ((seed / 100 / 7u128.pow(i)) % 100_003) as isize)
        .collect()
}

struct Player {
    analyzer: crate::beat::Analyzer,
    stations: Vec<Config>,
    station: usize,
    /// Next file of each folder station (taken modulo its file count).
    track: Vec<isize>,
    rx: Option<Receiver<Msg>>,
    network_stop: Option<Arc<AtomicBool>>,
    /// Titles of the current stream.
    titles: Option<icy::Titles>,
    live: bool,
    pending: VecDeque<f32>,
    retry_at: Instant,
    parked: Vec<Option<Parked>>,
    /// Title and artist of the file playing.
    now: (String, String),
}

impl Player {
    fn text(title: &str, artist: &str) {
        unsafe { songs::set_song(title, artist) }
    }

    fn drop_source(&mut self) {
        if let Some(flag) = self.network_stop.take() {
            flag.store(true, Ordering::Release);
        }
        crate::inject::reset_pcm();
        self.rx = None; // the decoder's next send fails and it ends
        self.pending.clear();
        self.titles = None;
    }

    fn switch(&mut self, station: usize) {
        if !self.live {
            if let Some(rx) = self.rx.take() {
                let pending = std::mem::take(&mut self.pending);
                self.parked[self.station] = Some(Parked {
                    rx,
                    pending,
                    now: self.now.clone(),
                });
            }
        }
        self.drop_source();
        self.analyzer = crate::beat::Analyzer::new();
        self.station = station;
        crate::inject::ACTIVE.store(station, Ordering::Relaxed);
        self.retry_at = Instant::now();
        let name = self.stations[station].name.clone();
        log(&format!("zoomer: station {name}"));
        if let Some(parked) = self.parked[station].take() {
            Self::text(&parked.now.0, &parked.now.1);
            (self.rx, self.pending, self.now, self.live) =
                (Some(parked.rx), parked.pending, parked.now, false);
        } else {
            Self::text(&name, "Zoomer Radio");
        }
    }

    /// Next or previous file of a folder station; a live stream has nothing to skip.
    fn skip(&mut self, step: isize) {
        if matches!(
            Source::detect(&self.stations[self.station].source, &crate::our_dir()),
            Source::Local(_)
        ) {
            self.drop_source();
            self.track[self.station] += step;
            self.retry_at = Instant::now();
        }
    }

    fn open(&mut self) {
        let station = self.stations[self.station].clone();
        let (url, live) = match Source::detect(&station.source, &crate::our_dir()) {
            Source::Stream(url) | Source::Playlist(url) => {
                Self::text(&station.name, "LIVE");
                if station.show_metadata
                    && matches!(Source::detect(&url, &crate::our_dir()), Source::Stream(_))
                {
                    self.titles = Some(icy::watch(url.clone()));
                }
                (url, true)
            }
            Source::Local(dir) => {
                let files: Vec<PathBuf> = source::list_mp3(&dir).unwrap_or_default();
                if files.is_empty() {
                    log(&format!(
                        "zoomer: {}: no mp3 files in {}",
                        station.name,
                        crate::log_path(&dir)
                    ));
                    Self::text(&station.name, "No MP3 files");
                    self.retry_at = Instant::now() + RETRY;
                    return;
                }
                let file =
                    &files[self.track[self.station].rem_euclid(files.len() as isize) as usize];
                let (title, artist) = if station.show_metadata {
                    file_tags(file)
                } else {
                    (station.name.clone(), String::new())
                };
                let artist = if artist.is_empty() {
                    station.name.clone()
                } else {
                    artist
                };
                Self::text(&title, &artist);
                self.now = (title, artist);
                (file.to_string_lossy().into_owned(), false)
            }
        };
        let (tx, rx) = sync_channel(16);
        let gain = station.volume_db;
        let cancel = Arc::new(AtomicBool::new(false));
        self.network_stop = live.then(|| cancel.clone());
        DECODERS.fetch_add(1, Ordering::SeqCst);
        let spawned = std::thread::Builder::new()
            .name("zoomer decode".into())
            .spawn(move || {
                struct Count;
                impl Drop for Count {
                    fn drop(&mut self) {
                        DECODERS.fetch_sub(1, Ordering::SeqCst);
                    }
                }
                let _count = Count;
                if live {
                    let result = crate::http_audio::play(&url, gain, &cancel, |pcm| {
                        tx.send(Msg::Pcm(pcm)).is_ok()
                    });
                    let _ = tx.send(match result {
                        Ok(()) => Msg::End,
                        Err(e) => Msg::Failed(e.to_string()),
                    });
                } else {
                    unsafe { decoder(&url, gain, tx) }
                }
            });
        match spawned {
            Ok(_) => {
                self.rx = Some(rx);
                self.live = live;
            }
            Err(e) => {
                DECODERS.fetch_sub(1, Ordering::SeqCst);
                log(&format!("zoomer: decoder thread: {e}"));
                self.retry_at = Instant::now() + RETRY;
            }
        }
    }

    /// The source ended (error = None) or failed.
    fn finished(&mut self, error: Option<String>) {
        let name = &self.stations[self.station].name;
        let wait = if let Some(e) = &error {
            log(&format!("zoomer: {name}: {e}"));
            if self.live {
                RETRY
            } else {
                Duration::from_secs(1)
            }
        } else if self.live {
            RETRY
        } else {
            Duration::ZERO
        };
        if !self.live {
            self.track[self.station] += 1;
        }
        self.rx = None;
        self.titles = None;
        self.retry_at = Instant::now() + wait;
    }

    /// Put the stream's latest title on the wheel.
    fn show_title(&mut self) {
        let Some(titles) = &self.titles else { return };
        let Some(track) = titles.rx.try_iter().last() else {
            return;
        };
        now::set(self.station, track.clone());
        let name = &self.stations[self.station].name;
        match track {
            Some(t) if t.artist.is_empty() => Self::text(&t.title, name),
            Some(t) => Self::text(&t.title, &t.artist),
            None => Self::text(name, "LIVE"),
        }
    }

    /// The labels of the stations on the wheel: the name, with the track for every station the player is not tuned to,
    /// so it shows when the wheel is moved onto it.
    fn label(&self, tuned: Option<usize>, shown: &mut [String]) {
        for (i, station) in self.stations.iter().enumerate() {
            let track = if tuned == Some(i) || !station.show_metadata {
                None
            } else if i == self.station && self.rx.is_some() && !self.live {
                // a folder stopped in the middle of a file
                Track::new(&self.now.0, &self.now.1)
            } else if let Some(parked) = &self.parked[i] {
                Track::new(&parked.now.0, &parked.now.1)
            } else {
                now::get(i)
            };
            let label =
                metadata::wheel_name(&station.name, track.as_ref(), crate::setup::NAME_MAX - 1);
            let clone = crate::setup::CLONES[i].load(Ordering::SeqCst);
            if clone != 0 && label != shown[i] {
                unsafe { crate::setup::write_name(clone + crate::setup::NAME_OFF, &label) }
                shown[i] = label;
            }
        }
    }

    fn feed(&mut self) {
        if self.rx.is_none() {
            if Instant::now() < self.retry_at {
                return;
            }
            self.open();
        }
        loop {
            let room = TARGET.saturating_sub(crate::inject::queued()) * 2;
            if room == 0 {
                return;
            }
            if !self.pending.is_empty() {
                let n = room.min(self.pending.len());
                let chunk: Vec<f32> = self.pending.drain(..n).collect();
                self.analyzer.push(&chunk, crate::beat::now_s());
                crate::inject::push_pcm(&chunk);
                continue;
            }
            let Some(rx) = &self.rx else { return };
            match rx.try_recv() {
                Ok(Msg::Pcm(p)) => self.pending.extend(p),
                Ok(Msg::End) => return self.finished(None),
                Ok(Msg::Failed(e)) => return self.finished(Some(e)),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    return self.finished(Some("decoder stopped".into()))
                }
            }
        }
    }
}

fn run() {
    // the wheel's entries: only the stations that were added
    let added = crate::setup::COUNT.load(Ordering::SeqCst);
    let mut stations: Vec<Config> = stations().iter().take(added).cloned().collect();
    for station in &mut stations {
        match source::resolve_file(&station.source, &crate::our_dir()) {
            Ok(Some(url)) => station.source = url,
            Ok(None) => {}
            Err(e) => log(&format!("zoomer: {}: playlist: {e}", station.name)),
        }
    }
    if stations.is_empty() {
        return;
    }
    let n = stations.len();
    let mut p = Player {
        analyzer: crate::beat::Analyzer::new(),
        stations,
        station: 0,
        track: first_tracks(n),
        rx: None,
        network_stop: None,
        titles: None,
        live: false,
        pending: VecDeque::new(),
        retry_at: Instant::now(),
        parked: (0..n).map(|_| None).collect(),
        now: Default::default(),
    };
    crate::pad::start();
    p.switch(0);
    let mut shown: Vec<String> = p.stations.iter().map(|s| s.name.clone()).collect();
    let mut labelled = Instant::now();
    let mut was_tuned = None;
    now::start(p.stations.clone(), p.track.clone());
    while !STOP.load(Ordering::SeqCst) {
        let tuned = crate::link::poll_want().filter(|&i| i < n && crate::inject::installed());
        if let Some(i) = tuned {
            if i != p.station {
                p.switch(i);
            }
        }
        let want = tuned.is_some();
        if tuned != was_tuned {
            crate::inject::network_feed(want);
        }
        crate::dance::MUSIC.store(want && p.rx.is_some(), Ordering::Relaxed);
        for (at, key) in crate::pad::take() {
            if want && crate::pad::fresh(at) {
                p.skip(if key == crate::pad::Skip::Next { 1 } else { -1 });
            }
        }
        if want {
            p.feed();
            p.show_title();
        } else if p.live && p.rx.is_some() {
            // a stream is live: reconnect on return instead of playing what was buffered
            p.drop_source();
        }
        // at once on a station change, else a few times a second
        if tuned != was_tuned || labelled.elapsed() >= Duration::from_millis(250) {
            now::set_tracks(&p.track);
            p.label(tuned, &mut shown);
            (was_tuned, labelled) = (tuned, Instant::now());
        }
        songs::report();
        std::thread::sleep(Duration::from_millis(10));
    }
    crate::inject::network_feed(false);
    p.drop_source();
    p.parked.clear(); // their decoders end
    crate::pad::stop();
}

unsafe fn decoder(url: &str, gain: i8, tx: SyncSender<Msg>) {
    if let Err(e) = CoInitializeEx(None, COINIT_MULTITHREADED).ok() {
        let _ = tx.send(Msg::Failed(format!("COM: {e}")));
        return;
    }
    match MFStartup(MF_VERSION, MFSTARTUP_FULL) {
        Ok(()) => {
            let end = match decode(url, gain, &tx) {
                Ok(()) => Msg::End,
                Err(e) => Msg::Failed(e),
            };
            let _ = tx.send(end);
            let _ = MFShutdown();
        }
        Err(e) => {
            let _ = tx.send(Msg::Failed(format!("Media Foundation: {e}")));
        }
    }
    CoUninitialize();
}

unsafe fn decode(url: &str, gain: i8, tx: &SyncSender<Msg>) -> Result<(), String> {
    let e = |what: &'static str| move |x: windows::core::Error| format!("{what}: {x}");
    let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let r = MFCreateSourceReaderFromURL(&HSTRING::from(url), None).map_err(e("open"))?;
    r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
        .map_err(e("select"))?;
    r.SetStreamSelection(stream, true).map_err(e("select"))?;
    let want = MFCreateMediaType().map_err(e("type"))?;
    want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
        .map_err(e("type"))?;
    want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)
        .map_err(e("type"))?;
    r.SetCurrentMediaType(stream, None, &want)
        .map_err(e("decoder"))?;
    let cur = r.GetCurrentMediaType(stream).map_err(e("type"))?;
    let rate = cur
        .GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
        .map_err(e("rate"))?;
    let ch = cur
        .GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)
        .map_err(e("channels"))?;
    if !(8000..=192_000).contains(&rate) || !(1..=2).contains(&ch) {
        return Err(format!("{ch} channels at {rate} Hz"));
    }
    let mut resampler = audio::Resampler::new(rate, ch as usize, gain);
    while !STOP.load(Ordering::SeqCst) {
        let (mut flags, mut sample) = (0u32, None::<IMFSample>);
        r.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))
            .map_err(e("decode"))?;
        let bad =
            MF_SOURCE_READERF_ERROR.0 as u32 | MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32;
        if flags & bad != 0 {
            return Err(format!("decode: flags {flags:#x}"));
        }
        if let Some(s) = sample {
            let buf = s.ConvertToContiguousBuffer().map_err(e("buffer"))?;
            let (mut p, mut len) = (std::ptr::null_mut::<u8>(), 0u32);
            buf.Lock(&mut p, None, Some(&mut len))
                .map_err(e("buffer"))?;
            let mut out = Vec::new();
            if !p.is_null() && p as usize % std::mem::align_of::<f32>() == 0 {
                resampler.push(
                    std::slice::from_raw_parts(p as *const f32, len as usize / 4),
                    &mut out,
                );
            }
            buf.Unlock().map_err(e("unlock"))?;
            for x in out.iter_mut() {
                *x = if x.is_finite() {
                    x.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
            }
            if !out.is_empty() && tx.send(Msg::Pcm(out)).is_err() {
                return Ok(());
            }
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
    }
    Ok(())
}
