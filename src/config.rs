use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub name: String,
    pub icon_path: PathBuf,
    pub show_metadata: bool,
    pub continuous_playback: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            name: "Zoomer Radio".into(),
            icon_path: "assets/icon-round.png".into(),
            show_metadata: true,
            continuous_playback: false,
        }
    }
}

impl Config {
    /// Parse the supported flat TOML subset: quoted strings and booleans.
    pub fn parse(input: &str) -> Result<Self, String> {
        let mut config = Self::default();
        let mut seen = std::collections::HashSet::new();
        for (index, raw) in input.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let err = |message: &str| format!("line {}: {}", index + 1, message);
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| err("expected key = value"))?;
            let key = key.trim();
            let value = value.trim();
            if !seen.insert(key.to_owned()) {
                return Err(err("duplicate key"));
            }
            let string = || -> Result<String, String> {
                let s = value
                    .strip_prefix('"')
                    .and_then(|v| v.strip_suffix('"'))
                    .ok_or_else(|| err("expected quoted string"))?;
                if s.is_empty() || s.contains(['"', '\\']) || s.chars().any(char::is_control) {
                    return Err(err("empty or escaped strings are unsupported"));
                }
                Ok(s.to_owned())
            };
            let boolean = || match value {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err(err("expected boolean")),
            };
            match key {
                "name" => config.name = string()?,
                "icon_path" => config.icon_path = string()?.into(),
                "show_metadata" => config.show_metadata = boolean()?,
                "continuous_playback" => config.continuous_playback = boolean()?,
                _ => return Err(err("unknown key")),
            }
        }
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_config_file_parses() {
        assert_eq!(
            Config::parse(include_str!("../zoomer_radio.toml")).unwrap(),
            Config::default()
        );
    }
    #[test]
    fn rejects_invalid_and_duplicate_keys() {
        assert!(Config::parse("show_metadata = maybe").is_err());
        assert!(Config::parse("name = \"A\"\nname = \"B\"").is_err());
        assert!(Config::parse("unknown = true").is_err());
    }
}
