//! Non-musical stereo PCM test signal. Does not open an audio device.
pub struct TestTone {
    step: f64,
    amplitude: f64,
    phase: f64,
}

impl TestTone {
    pub fn new(rate: u32, hz: f64, amplitude: f64) -> Result<Self, &'static str> {
        if rate == 0 || !hz.is_finite() || hz <= 0.0 || hz >= f64::from(rate) / 2.0 {
            return Err("invalid sample rate or frequency");
        }
        if !amplitude.is_finite() || !(0.0..=1.0).contains(&amplitude) {
            return Err("invalid amplitude");
        }
        Ok(Self {
            step: hz / f64::from(rate),
            amplitude,
            phase: 0.0,
        })
    }

    /// Fill interleaved stereo frames, preserving phase between calls.
    pub fn fill(&mut self, samples: &mut [f32]) -> Result<(), &'static str> {
        if samples.len() % 2 != 0 {
            return Err("incomplete stereo frame");
        }
        for frame in samples.chunks_exact_mut(2) {
            let value = (self.phase * std::f64::consts::TAU).sin() * self.amplitude;
            frame.fill(value as f32);
            self.phase = (self.phase + self.step).fract();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_parameters() {
        assert!(TestTone::new(0, 440.0, 0.1).is_err());
        assert!(TestTone::new(48000, 24000.0, 0.1).is_err());
        assert!(TestTone::new(48000, f64::NAN, 0.1).is_err());
        assert!(TestTone::new(48000, 440.0, 1.1).is_err());
    }
    #[test]
    fn preserves_phase_across_buffers() {
        let mut a = TestTone::new(48000, 440.0, 0.1).unwrap();
        let mut b = TestTone::new(48000, 440.0, 0.1).unwrap();
        let mut split = [0.0; 1024];
        let mut whole = [0.0; 1024];
        a.fill(&mut split[..400]).unwrap();
        a.fill(&mut split[400..]).unwrap();
        b.fill(&mut whole).unwrap();
        assert_eq!(split, whole);
        assert!(whole
            .chunks_exact(2)
            .all(|f| f[0] == f[1] && f[0].abs() <= 0.1));
    }
    #[test]
    fn incomplete_frame_does_not_advance() {
        let mut tone = TestTone::new(48000, 440.0, 0.1).unwrap();
        assert!(tone.fill(&mut [0.0; 3]).is_err());
        let mut frame = [1.0; 2];
        tone.fill(&mut frame).unwrap();
        assert_eq!(frame, [0.0; 2]);
    }
}
