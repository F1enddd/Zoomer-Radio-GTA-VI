//! Converts decoded PCM (mono or stereo, any rate) to 48 kHz stereo.

pub const RATE: u32 = 48_000;

pub struct Resampler {
    step: f64,
    channels: usize,
    gain: f32,
    /// Position of the next output frame; 0.0 is `prev`, 1.0 the first new frame.
    pos: f64,
    prev: [f32; 2],
}

impl Resampler {
    pub fn new(rate: u32, channels: usize, gain_db: i8) -> Self {
        Self {
            step: f64::from(rate) / f64::from(RATE),
            channels,
            gain: 10f32.powf(f32::from(gain_db) / 20.0),
            pos: 1.0,
            prev: [0.0; 2],
        }
    }

    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let ch = self.channels;
        let frames = input.len() / ch;
        if frames == 0 {
            return;
        }
        let gain = self.gain;
        let frame = |i: usize| {
            let f = &input[i * ch..(i + 1) * ch];
            [f[0] * gain, f[ch - 1] * gain]
        };
        while self.pos < frames as f64 {
            let i = self.pos as usize;
            let t = (self.pos - i as f64) as f32;
            let a = if i == 0 { self.prev } else { frame(i - 1) };
            let b = frame(i);
            out.push(a[0] + (b[0] - a[0]) * t);
            out.push(a[1] + (b[1] - a[1]) * t);
            self.pos += self.step;
        }
        self.pos -= frames as f64;
        self.prev = frame(frames - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn converts_rate_and_channels() {
        let input: Vec<f32> = (0..44_100).map(|i| (i % 100) as f32 / 100.0).collect();
        let mut r = Resampler::new(44_100, 1, 0);
        let mut out = Vec::new();
        for part in input.chunks(1000) {
            r.push(part, &mut out);
        }
        assert!((out.len() as i64 / 2 - 48_000).abs() <= 2);
        assert!(out
            .chunks_exact(2)
            .all(|f| f[0] == f[1] && (0.0..1.0).contains(&f[0])));
    }
    #[test]
    fn same_rate_is_unchanged_across_chunks() {
        let input: Vec<f32> = (0..20).map(|i| i as f32).collect();
        let mut r = Resampler::new(48_000, 2, 0);
        let mut out = Vec::new();
        r.push(&input[..6], &mut out);
        r.push(&input[6..], &mut out);
        // one frame is held back for interpolation
        assert_eq!(out, input[..18]);
    }
}
