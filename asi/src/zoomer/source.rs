//! Source classification and local folder scanning. No network access.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Stream(String),
    /// .m3u or .m3u8; the playback side decides by content whether it is HLS.
    Playlist(String),
    Local(PathBuf),
}

impl Source {
    /// `base` is the directory of the config file, used for relative folders.
    pub fn detect(value: &str, base: &Path) -> Self {
        let lower = value.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            let path = lower.split(['?', '#']).next().unwrap_or("");
            if path.ends_with(".m3u") || path.ends_with(".m3u8") {
                Self::Playlist(value.into())
            } else {
                Self::Stream(value.into())
            }
        } else {
            Self::Local(base.join(value))
        }
    }
}

/// (https, host, port, path with query) of an http(s) URL. User names and IPv6 hosts are not supported.
pub fn split_url(url: &str) -> Option<(bool, &str, u16, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let secure = if scheme.eq_ignore_ascii_case("https") {
        true
    } else if scheme.eq_ignore_ascii_case("http") {
        false
    } else {
        return None;
    };
    let rest = rest.split('#').next()?;
    let (authority, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (authority, if secure { 443 } else { 80 }),
    };
    if host.is_empty() || host.contains(['@', '[']) {
        return None;
    }
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    Some((secure, host, port, path))
}

/// Stream descriptor files are *data*. Never invoke a shell or open local
/// paths from a playlist. For a live HLS stream use the remote manifest URL.
pub fn stream_link(input: &str) -> Option<String> {
    let mut first = None;
    for raw in input.trim_start_matches('\u{feff}').lines() {
        let line = raw.trim();
        if line.starts_with("#EXT-X-TARGETDURATION") || line.starts_with("#EXT-X-MEDIA-SEQUENCE") {
            return None;
        }
        let mut candidate = line;
        if let Some((key, value)) = line.split_once('=') {
            let k = key.trim().to_ascii_lowercase();
            if k == "url"
                || k.strip_prefix("file")
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            {
                candidate = value.trim();
            }
        }
        if first.is_none() && crate::config::is_http(candidate) {
            first = Some(candidate.to_owned());
        }
    }
    first
}

pub fn resolve_file(value: &str, base: &Path) -> Result<Option<String>, String> {
    use std::io::Read;
    if value.contains("://") {
        return Ok(None);
    }
    let path = base.join(value);
    if path.is_dir() || audio_file(&path) {
        return Ok(None);
    }
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "m3u" | "m3u8" | "pls" | "strm" | "url" | "txt"
    ) {
        return Ok(None);
    }
    let mut text = String::new();
    let f = fs::File::open(path).map_err(|e| e.to_string())?;
    f.take(1_048_577)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() > 1_048_576 {
        return Err("playlist exceeds 1 MiB".into());
    }
    stream_link(&text)
        .map(Some)
        .ok_or_else(|| "expected stream URL in playlist; use a remote URL for live HLS".into())
}

fn audio_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp3") || e.eq_ignore_ascii_case("aac"))
}

/// One audio file, or MP3 files directly inside `dir`, sorted by path.
pub fn list_mp3(dir: &Path) -> io::Result<Vec<PathBuf>> {
    if audio_file(dir) && dir.is_file() {
        return Ok(vec![dir.to_owned()]);
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let is_mp3 = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mp3"));
        if is_mp3 && path.is_file() {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_stream_descriptors() {
        let expected = Some("https://a/live?x=y".to_owned());
        for text in [
            "\u{feff}#EXTM3U\n#EXTINF:-1,Station\nhttps://a/live?x=y\nhttps://b",
            "[playlist]\nFile1=https://a/live?x=y",
            "[InternetShortcut]\nURL=https://a/live?x=y",
            " https://a/live?x=y ",
        ] {
            assert_eq!(stream_link(text), expected);
        }
        assert!(stream_link("file:///C:/bad\nftp://a").is_none());
        assert!(stream_link("#EXT-X-TARGETDURATION:5\nhttps://a/seg.ts").is_none());
    }

    #[test]
    fn local_inputs() {
        let dir = std::env::temp_dir().join(format!("zr-local-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let audio = dir.join("01.MP3");
        fs::write(&audio, b"").unwrap();
        fs::write(
            dir.join("live.pls"),
            "[playlist]\nFile1=https://example.com/live",
        )
        .unwrap();
        assert_eq!(
            resolve_file("live.pls", &dir).unwrap().as_deref(),
            Some("https://example.com/live")
        );
        assert_eq!(list_mp3(&dir).unwrap(), list_mp3(&audio).unwrap());
        fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn splits_urls() {
        assert_eq!(
            split_url("http://a.ru:8000/live?x=1"),
            Some((false, "a.ru", 8000, "/live?x=1".into()))
        );
        assert_eq!(
            split_url("HTTPS://a.ru"),
            Some((true, "a.ru", 443, "/".into()))
        );
        assert_eq!(split_url("ftp://a.ru/"), None);
        assert_eq!(split_url("http://u@a.ru/"), None);
    }
    #[test]
    fn detects_kinds() {
        let base = Path::new("base");
        assert!(matches!(
            Source::detect("https://a/x.M3U8?t=1", base),
            Source::Playlist(_)
        ));
        assert!(matches!(
            Source::detect("http://a/live", base),
            Source::Stream(_)
        ));
        assert_eq!(
            Source::detect("music", base),
            Source::Local(base.join("music"))
        );
    }
}
