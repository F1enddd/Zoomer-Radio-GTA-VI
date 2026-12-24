/// Lifecycle contract for a separately supplied playback implementation.
/// Methods should return promptly; implementations own their workers and resources.
/// This crate does not provide an audio or network backend.
pub trait PlaybackControl {
    fn start(&mut self) -> Result<(), String>;
    fn stop(&mut self);
}
