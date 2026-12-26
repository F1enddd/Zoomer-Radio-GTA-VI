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

/// Longest "artist - title" put next to a station's name, in characters.
const WHEEL_TRACK: usize = 60;

/// The station's label on the wheel: "Name | Artist - Title", at most `max` bytes. `~` starts a formatting code in the
/// game's texts, so it is replaced.
pub fn wheel_name(name: &str, track: Option<&Track>, max: usize) -> String {
    let mut out = name.to_owned();
    if let Some(t) = track {
        let mut text = if t.artist.is_empty() {
            t.title.clone()
        } else {
            format!("{} - {}", t.artist, t.title)
        };
        if text.chars().count() > WHEEL_TRACK {
            text = text.chars().take(WHEEL_TRACK - 3).collect::<String>() + "...";
        }
        out = format!("{name} | {}", text.replace('~', "-"));
    }
    let mut n = out.len().min(max);
    while !out.is_char_boundary(n) {
        n -= 1;
    }
    out.truncate(n);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels_the_wheel() {
        let t = Track::new("Song~n~", "Band").unwrap();
        assert_eq!(wheel_name("FM", Some(&t), 255), "FM | Band - Song-n-");
        assert_eq!(wheel_name("FM", None, 255), "FM");
        let long = Track::new(&"я".repeat(200), "").unwrap();
        let label = wheel_name("FM", Some(&long), 255);
        assert_eq!(label.chars().count(), 5 + WHEEL_TRACK);
        assert!(label.ends_with("..."));
        assert_eq!(wheel_name("яяя", None, 5), "яя");
    }
    #[test]
    fn sanitizes_unicode_and_controls() {
        let track = Track::new("  Песня\n ", "Автор\0").unwrap();
        assert_eq!(track.title, "Песня");
        assert_eq!(track.artist, "Автор");
        assert!(Track::new(" \n", "x").is_none());
    }
}
