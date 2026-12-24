#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    pub title: String,
    pub artist: String,
}

impl Track {
    /// Reject empty titles and strip control characters before UI display.
    pub fn new(title: &str, artist: &str) -> Option<Self> {
        fn clean(s: &str) -> String {
            s.chars()
                .filter(|c| !c.is_control())
                .take(256)
                .collect::<String>()
                .trim()
                .to_owned()
        }
        let title = clean(title);
        if title.is_empty() {
            return None;
        }
        Some(Self {
            title,
            artist: clean(artist),
        })
    }
}

/// Optional metadata supplied by an authorized integration.
pub trait MetadataSource {
    fn current_track(&self) -> Option<Track>;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sanitizes_unicode_and_controls() {
        let track = Track::new("  Песня\n ", "Автор\0").unwrap();
        assert_eq!(track.title, "Песня");
        assert_eq!(track.artist, "Автор");
        assert!(Track::new(" \n", "x").is_none());
    }
}
