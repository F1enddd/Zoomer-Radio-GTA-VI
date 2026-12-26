//! What each station plays while the player is not listening to it, for the wheel. One thread of ours: a folder's next
//! file is read from disk; a stream is asked for its title now and then (icy::peek), without playing it.
use super::{
    config::Config,
    file_tags, icy,
    metadata::Track,
    source::{self, Source},
    DECODERS, STOP,
};
use crate::log;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const STREAM_EVERY: Duration = Duration::from_secs(20);
const FOLDER_EVERY: Duration = Duration::from_secs(2);

static TRACKS: Mutex<[Option<Track>; crate::setup::MAX_STATIONS]> =
    Mutex::new([const { None }; crate::setup::MAX_STATIONS]);
/// The player's next file of each folder station.
static NEXT: Mutex<Vec<isize>> = Mutex::new(Vec::new());

pub fn set(station: usize, track: Option<Track>) {
    if let Ok(mut t) = TRACKS.lock() {
        if let Some(slot) = t.get_mut(station) {
            *slot = track;
        }
    }
}

pub fn get(station: usize) -> Option<Track> {
    TRACKS.lock().ok()?.get(station)?.clone()
}

pub fn set_tracks(next: &[isize]) {
    if let Ok(mut n) = NEXT.lock() {
        if n.as_slice() != next {
            *n = next.to_vec();
        }
    }
}

/// Ends with STOP; counted in DECODERS, so an unload waits for it.
pub fn start(stations: Vec<Config>, next: Vec<isize>) {
    set_tracks(&next);
    DECODERS.fetch_add(1, Ordering::SeqCst);
    let spawned = std::thread::Builder::new()
        .name("zoomer now".into())
        .spawn(move || {
            run(&stations);
            DECODERS.fetch_sub(1, Ordering::SeqCst);
        });
    if let Err(e) = spawned {
        DECODERS.fetch_sub(1, Ordering::SeqCst);
        log(&format!("zoomer: wheel titles thread: {e}"));
    }
}

fn run(stations: &[Config]) {
    let mut due = vec![Instant::now(); stations.len()];
    let mut read: Vec<Option<PathBuf>> = vec![None; stations.len()];
    while !STOP.load(Ordering::SeqCst) {
        for (i, station) in stations.iter().enumerate() {
            if STOP.load(Ordering::SeqCst) {
                return;
            }
            if !station.show_metadata || Instant::now() < due[i] {
                continue;
            }
            match Source::detect(&station.source, &crate::our_dir()) {
                Source::Playlist(_) => continue,
                Source::Stream(url) => {
                    // the station playing has its titles from the player (show_title)
                    if crate::inject::ACTIVE.load(Ordering::Relaxed) == i
                        && crate::dance::MUSIC.load(Ordering::Relaxed)
                    {
                        continue;
                    }
                    set(i, icy::peek(&url));
                    due[i] = Instant::now() + STREAM_EVERY;
                }
                Source::Local(dir) => {
                    let files = source::list_mp3(&dir).unwrap_or_default();
                    let index = NEXT
                        .lock()
                        .ok()
                        .and_then(|n| n.get(i).copied())
                        .unwrap_or(0);
                    let file = (!files.is_empty())
                        .then(|| files[index.rem_euclid(files.len() as isize) as usize].clone());
                    if file != read[i] {
                        set(
                            i,
                            file.as_deref().and_then(|f| {
                                let (title, artist) = file_tags(f);
                                Track::new(&title, &artist)
                            }),
                        );
                        read[i] = file;
                    }
                    due[i] = Instant::now() + FOLDER_EVERY;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
