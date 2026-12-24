use crate::{config::Config, metadata::Track};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Off,
    Selected,
    Playing,
    Failed,
}

#[derive(Clone, Debug)]
pub struct Station {
    config: Config,
    state: State,
    track: Option<Track>,
}

impl Station {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            state: State::Off,
            track: None,
        }
    }
    pub fn config(&self) -> &Config {
        &self.config
    }
    pub fn state(&self) -> State {
        self.state
    }
    pub fn select(&mut self) {
        if self.state != State::Playing {
            self.state = State::Selected;
        }
    }
    pub fn playback_started(&mut self) -> Result<(), &'static str> {
        if self.state != State::Selected {
            return Err("station is not selected");
        }
        self.state = State::Playing;
        Ok(())
    }
    pub fn playback_failed(&mut self) {
        if self.state != State::Off {
            self.state = State::Failed;
            self.track = None;
        }
    }
    pub fn deselect(&mut self) {
        if !self.config.continuous_playback {
            self.state = State::Off;
        }
        self.track = None;
    }
    pub fn update_track(&mut self, track: Option<Track>) {
        if self.config.show_metadata && self.state == State::Playing {
            self.track = track;
        }
    }
    pub fn track(&self) -> Option<&Track> {
        self.track.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_and_failure() {
        let mut s = Station::new(Config::default());
        assert!(s.playback_started().is_err());
        s.select();
        s.playback_started().unwrap();
        s.update_track(Track::new("Песня", "Автор"));
        assert!(s.track().is_some());
        s.deselect();
        assert_eq!(s.state(), State::Off);
        assert!(s.track().is_none());
        s.select();
        s.playback_failed();
        assert_eq!(s.state(), State::Failed);
    }
    #[test]
    fn continuous_keeps_playback_state() {
        let mut cfg = Config::default();
        cfg.continuous_playback = true;
        let mut s = Station::new(cfg);
        s.select();
        s.playback_started().unwrap();
        s.deselect();
        assert_eq!(s.state(), State::Playing);
    }
}
