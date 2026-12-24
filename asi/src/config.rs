use serde::Deserialize;
use std::path::PathBuf;

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct RadioConfig {
    pub name: String,
    pub cover: PathBuf,
    pub selected: usize,
    pub streams: Vec<StreamConfig>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct StreamConfig {
    #[serde(default)]
    pub name: String,
    pub url: String,
}

impl Default for RadioConfig {
    fn default() -> Self {
        Self {
            name: "Custom Radio".into(),
            cover: "icon_rgba.bin".into(),
            selected: 0,
            streams: Vec::new(),
        }
    }
}

impl RadioConfig {
    pub fn selected_url(&self) -> Option<&str> {
        self.streams.get(self.selected).map(|s| s.url.as_str())
            .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
    }
}

pub fn load() -> Result<RadioConfig, String> {
    let path = crate::our_dir().join("radio.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn parse(text: &str) -> Result<RadioConfig, String> {
    let value: toml::Value = toml::from_str(text).map_err(|e| e.to_string())?;
    let config: RadioConfig = if let Some(stations) = value.get("stations") {
        let table = value.as_table().ok_or("expected TOML table")?;
        if ["name", "cover", "selected", "streams"].iter().any(|k| table.contains_key(*k)) {
            return Err("cannot mix stations with top-level station settings".into());
        }
        let mut stations: Vec<RadioConfig> = stations.clone().try_into().map_err(|e: toml::de::Error| e.to_string())?;
        if stations.len() != 1 {
            return Err("this build supports exactly one game station; use one [[stations]] entry".into());
        }
        stations.remove(0)
    } else {
        value.try_into().map_err(|e: toml::de::Error| e.to_string())?
    };
    if config.name.trim().is_empty() || config.name.len() >= 0x100 {
        return Err("station name must contain 1-255 UTF-8 bytes".into());
    }
    if !config.streams.is_empty() && config.selected >= config.streams.len() {
        return Err("selected stream index is out of range".into());
    }
    if config.streams.iter().any(|s| !s.url.starts_with("https://") && !s.url.starts_with("http://")) {
        return Err("stream URLs must use HTTP or HTTPS".into());
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_and_single_station_configs() {
        let legacy = parse("name = 'One'\n[[streams]]\nurl = 'http://localhost/a'").unwrap();
        let station = parse("[[stations]]\nname = 'One'\n[[stations.streams]]\nurl = 'http://localhost/a'").unwrap();
        assert_eq!(legacy.name, station.name);
        assert_eq!(legacy.selected_url(), station.selected_url());
        assert!(parse("[[stations]]\nname = 'One'\n[[stations]]\nname = 'Two'").is_err());
    }
}
