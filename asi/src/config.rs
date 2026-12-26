use serde::Deserialize;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub name: String,
    pub source: String,
    pub icon_path: PathBuf,
    pub show_metadata: bool,
    pub volume_db: i8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stations {
    stations: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: Option<String>,
    source: Option<String>,
    #[serde(alias = "icon_path", alias = "cover")]
    icon: Option<PathBuf>,
    show_metadata: Option<bool>,
    #[serde(rename = "continuous_playback")]
    _continuous: Option<bool>,
    volume_db: Option<i8>,
    selected: Option<usize>,
    #[serde(default)]
    streams: Vec<Stream>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stream {
    #[serde(rename = "name")]
    _name: Option<String>,
    url: String,
}

fn valid_text(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}

pub fn is_http(value: &str) -> bool {
    !value.contains(char::is_whitespace)
        && url::Url::parse(value).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
        })
        && value
            .split_once("://")
            .is_some_and(|(_, rest)| !rest.starts_with('/'))
}

impl Entry {
    fn resolve(self) -> Result<Config, &'static str> {
        let legacy = self.source.is_none() && !self.streams.is_empty();
        let name = match self.name {
            Some(s) => s,
            None if legacy => "Zoomer Radio".into(),
            _ => return Err("name is required"),
        };
        if !valid_text(&name) || name.len() >= crate::setup::NAME_MAX {
            return Err("name must contain 1–255 UTF-8 bytes");
        }
        let source = match self.source {
            Some(s) if self.selected.is_none() && self.streams.is_empty() => s,
            Some(_) => return Err("cannot mix source with streams or selected"),
            None if legacy => {
                let item = self
                    .streams
                    .get(self.selected.unwrap_or(0))
                    .ok_or("invalid selected index")?;
                if !is_http(&item.url) {
                    return Err("invalid stream URL");
                }
                item.url.clone()
            }
            None => return Err("source is required"),
        };
        if !valid_text(&source) || (source.contains("://") && !is_http(&source)) {
            return Err("expected HTTP(S) URL or local path");
        }
        let volume_db = self.volume_db.unwrap_or(-5);
        if !(-20..=10).contains(&volume_db) {
            return Err("volume_db must be between -20 and 10");
        }
        Ok(Config {
            name,
            source,
            icon_path: self.icon.unwrap_or_default(),
            show_metadata: self.show_metadata.unwrap_or(true),
            volume_db,
        })
    }
}

impl Config {
    pub fn parse_all(text: &str) -> Result<Vec<Self>, String> {
        let value: toml::Value = toml::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("invalid TOML: {}", e.message()))?;
        let entries = if value.get("stations").is_some() {
            value
                .try_into::<Stations>()
                .map_err(|e| e.message().to_owned())?
                .stations
        } else {
            vec![value
                .try_into::<Entry>()
                .map_err(|e| e.message().to_owned())?]
        };
        if entries.len() > crate::setup::MAX_STATIONS {
            return Err("at most 8 stations are supported".into());
        }
        entries
            .into_iter()
            .enumerate()
            .map(|(i, entry)| {
                entry
                    .resolve()
                    .map_err(|e| format!("station {}: {e}", i + 1))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_selected_and_nested_streams() {
        let text = "name='One'\ncover='a.png'\nselected=1\n[[streams]]\nurl='http://a'\n[[streams]]\nurl='https://b'";
        let one = Config::parse_all(text).unwrap();
        assert_eq!(one[0].source, "https://b");
        assert_eq!(one[0].icon_path, PathBuf::from("a.png"));
        let nested = format!(
            "[[stations]]\n{}",
            text.replace("[[streams]]", "[[stations.streams]]")
        );
        assert_eq!(Config::parse_all(&nested).unwrap(), one);
    }

    #[test]
    fn limits_and_paths() {
        let entry = "[[stations]]\nname='Маяк #2'\nsource='D:\\Моя музыка'\nicon='icons/x.png'\nvolume_db=-20\n";
        let eight = Config::parse_all(&entry.repeat(8)).unwrap();
        assert_eq!(eight[7].source, "D:\\Моя музыка");
        assert!(Config::parse_all(&entry.repeat(9)).is_err());
        assert!(Config::parse_all(&entry.replace("-20", "11")).is_err());
        assert!(Config::parse_all(&format!("{entry}icon_path='x'")).is_err());
        assert!(Config::parse_all("stations=[]").unwrap().is_empty());
        assert!(Config::parse_all("[[stations]]\nname='X'\nsource='ftp://site'").is_err());
    }

    #[test]
    #[ignore = "requires the config emitted by LauncherTests"]
    fn launcher_round_trip() {
        let path = std::env::var("ZOOMER_LAUNCHER_CONFIG").unwrap();
        let data = std::fs::read_to_string(path).unwrap();
        let config = Config::parse_all(&data).unwrap();
        assert_eq!(config.len(), 8);
        assert_eq!(config[0].name, "Радио \"Тест\" #1 '");
        assert_eq!(config[0].volume_db, -20);
        assert!(!config[0].show_metadata);
        assert!(config[0].icon_path.starts_with("ZoomerRadio/icons"));
        assert_eq!(config[1].source, "Эфир.pls");
        assert_eq!(config[3].source, r"Rock'n'Roll\test.MP3");
    }

    #[test]
    fn sample_config() {
        let config = Config::parse_all(include_str!("../../radio.toml")).unwrap();
        assert!(!config.is_empty());
    }
}
