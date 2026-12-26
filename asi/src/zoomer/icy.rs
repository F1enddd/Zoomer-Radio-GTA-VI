//! The audio decoder requests raw audio. A second connection asks for
//! ICY metadata (`Icy-MetaData: 1`) and reads the titles out of it, the audio bytes being thrown away.
use super::{metadata::Track, source::split_url, tags::IcyReader, DECODERS, STOP};
use crate::log;
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

/// Dropping it ends the thread.
pub struct Titles {
    pub rx: Receiver<Option<Track>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Titles {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

pub fn watch(url: String) -> Titles {
    let (tx, rx) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    DECODERS.fetch_add(1, Ordering::SeqCst);
    let spawned = std::thread::Builder::new()
        .name("zoomer titles".into())
        .spawn(move || {
            run(&url, &flag, &tx);
            DECODERS.fetch_sub(1, Ordering::SeqCst);
        });
    if let Err(e) = spawned {
        DECODERS.fetch_sub(1, Ordering::SeqCst);
        log(&format!("zoomer: titles thread: {e}"));
    }
    Titles { rx, stop }
}

fn stopped(stop: &AtomicBool) -> bool {
    stop.load(Ordering::SeqCst) || STOP.load(Ordering::SeqCst)
}

fn run(url: &str, stop: &AtomicBool, tx: &Sender<Option<Track>>) {
    let mut said = String::new();
    while !stopped(stop) {
        match unsafe { read_titles(url, stop, tx) } {
            Ok(()) => {}
            Err(e) => {
                if e != said {
                    log(&format!("zoomer: titles: {e}"));
                    said = e;
                }
            }
        }
        // the server closed or failed: ask again in 5 s
        for _ in 0..50 {
            if stopped(stop) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

struct Handle(*mut core::ffi::c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// Fields close in this order: the request, then what it was made from.
struct Connection {
    request: Body,
    _connection: Handle,
    _session: Handle,
}
impl Read for Connection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.request.read(buf)
    }
}

struct Body(Handle);
impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut n = 0u32;
        unsafe {
            WinHttpReadData(
                self.0 .0,
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                buf.len() as u32,
                &mut n,
            )
        }
        .map_err(|e| io::Error::other(e.to_string()))?;
        Ok(n as usize)
    }
}

/// The title the stream plays now, without listening to it: connect, read up to its first title, hang up.
pub fn peek(url: &str) -> Option<Track> {
    unsafe {
        let (mut reader, interval) = connect(url, 4_000).ok()?;
        let mut buf = [0u8; 4096];
        let (mut total, t0) = (0usize, Instant::now());
        // a title normally comes in the first block; give up after a few (or 8 s of a trickling server)
        while !STOP.load(Ordering::SeqCst)
            && total <= interval.saturating_mul(3)
            && t0.elapsed() < Duration::from_secs(8)
        {
            let n = reader.read(&mut buf).ok()?;
            if let Some(track) = reader.track() {
                return Some(track.clone());
            }
            if n == 0 {
                break;
            }
            total += n;
        }
        None
    }
}

/// An open stream that sends titles, and the audio bytes between two of them.
unsafe fn connect(url: &str, timeout_ms: i32) -> Result<(IcyReader<Connection>, usize), String> {
    let (secure, host, port, path) = split_url(url).ok_or("unsupported address")?;
    let session = Handle(WinHttpOpen(
        &HSTRING::from("zoomer_radio"),
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        PCWSTR::null(),
        PCWSTR::null(),
        0,
    ));
    if session.0.is_null() {
        return Err("WinHttpOpen failed".into());
    }
    let _ = WinHttpSetTimeouts(session.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms);
    let connection = Handle(WinHttpConnect(session.0, &HSTRING::from(host), port, 0));
    if connection.0.is_null() {
        return Err("WinHttpConnect failed".into());
    }
    let flags = if secure {
        WINHTTP_FLAG_SECURE
    } else {
        WINHTTP_OPEN_REQUEST_FLAGS(0)
    };
    let request = Handle(WinHttpOpenRequest(
        connection.0,
        &HSTRING::from("GET"),
        &HSTRING::from(path.as_str()),
        PCWSTR::null(),
        PCWSTR::null(),
        std::ptr::null(),
        flags,
    ));
    if request.0.is_null() {
        return Err("WinHttpOpenRequest failed".into());
    }
    let headers: Vec<u16> = "Icy-MetaData: 1\r\n".encode_utf16().collect();
    WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0)
        .map_err(|e| format!("request: {e}"))?;
    WinHttpReceiveResponse(request.0, std::ptr::null_mut())
        .map_err(|e| format!("response: {e}"))?;
    let mut value = [0u16; 32];
    let mut len = std::mem::size_of_val(&value) as u32;
    WinHttpQueryHeaders(
        request.0,
        WINHTTP_QUERY_CUSTOM,
        &HSTRING::from("icy-metaint"),
        Some(value.as_mut_ptr() as *mut core::ffi::c_void),
        &mut len,
        std::ptr::null_mut(),
    )
    .map_err(|_| "the server sends no titles (no icy-metaint)".to_string())?;
    let interval: usize = String::from_utf16_lossy(&value[..(len as usize / 2).min(value.len())])
        .trim()
        .parse()
        .map_err(|_| "bad icy-metaint".to_string())?;
    let body = Connection {
        request: Body(request),
        _connection: connection,
        _session: session,
    };
    let reader = IcyReader::new(body, interval).ok_or("icy-metaint is 0")?;
    Ok((reader, interval))
}

unsafe fn read_titles(
    url: &str,
    stop: &AtomicBool,
    tx: &Sender<Option<Track>>,
) -> Result<(), String> {
    let (mut reader, _) = connect(url, 15_000)?;
    let mut buf = [0u8; 4096];
    let mut last = None;
    while !stopped(stop) {
        if reader.read(&mut buf).map_err(|e| format!("reading: {e}"))? == 0 {
            break;
        }
        let track = reader.track().cloned();
        if track != last {
            last = track.clone();
            if tx.send(track).is_err() {
                break;
            }
        }
    }
    Ok(())
}
