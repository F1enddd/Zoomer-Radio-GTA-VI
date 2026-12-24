
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use crate::log;
use std::time::Instant;

pub fn now_s() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}
// No desktop capture is needed for network audio.
static BPM: AtomicU32 = AtomicU32::new(0);
static BEAT_AT: AtomicU64 = AtomicU64::new(0);
static UPDATED: AtomicU64 = AtomicU64::new(0);
pub fn current() -> Option<(f32, f64)> {
    let bpm = f32::from_bits(BPM.load(Ordering::Relaxed));
    if bpm > 0.0 && now_s() - f64::from_bits(UPDATED.load(Ordering::Relaxed)) < 10.0 {
        Some((bpm, f64::from_bits(BEAT_AT.load(Ordering::Relaxed))))
    } else { None }
}
const SR: u32 = 48000;
const N: usize = 1024;
const HOP: usize = 240;
const FPS: f64 = SR as f64 / HOP as f64;
const KMAX: usize = 214;
const MID: (usize, usize) = (7, 64);
const W: usize = 1600;
const MIN_FRAMES: usize = 800;
const EVERY: u64 = 50;
const BPM_LO: f64 = 60.0;
const BPM_HI: f64 = 190.0;
const PRIOR_BPM: f64 = 130.0;
const PRIOR_OCT: f64 = 1.0;
pub struct Analyzer(Dsp);
impl Analyzer {
    pub fn new() -> Self { Self(Dsp::new()) }
    pub fn push(&mut self, stereo: &[f32], time: f64) {
        let mono: Vec<f32> = stereo.chunks_exact(2).map(|p| (p[0] + p[1]) * 0.5).collect();
        self.0.push(&mono, time, false);
    }
}

pub fn available() -> bool { true }
pub fn session_gain() -> f32 { 1.0 }
pub fn stop() -> bool { true }

struct Fft { cos: Vec<f32>, sin: Vec<f32>, rev: Vec<usize> }
impl Fft {
    fn new(n: usize) -> Fft {
        let bits = n.trailing_zeros();
        let rev = (0..n).map(|i| i.reverse_bits() >> (usize::BITS - bits)).collect();
        let cos = (0..n / 2).map(|i| (-2.0 * std::f64::consts::PI * i as f64 / n as f64).cos() as f32).collect();
        let sin = (0..n / 2).map(|i| (-2.0 * std::f64::consts::PI * i as f64 / n as f64).sin() as f32).collect();
        Fft { cos, sin, rev }
    }
    fn run(&self, re: &mut [f32], im: &mut [f32]) {
        let n = re.len();
        for i in 0..n { let j = self.rev[i]; if j > i { re.swap(i, j); im.swap(i, j); } }
        let mut len = 2;
        while len <= n {
            let step = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..len / 2 {
                    let (wr, wi) = (self.cos[k * step], self.sin[k * step]);
                    let (a, b) = (start + k, start + k + len / 2);
                    let tr = re[b] * wr - im[b] * wi; let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr; im[b] = im[a] - ti; re[a] += tr; im[a] += ti;
                }
            }
            len <<= 1;
        }
    }
}

struct Dsp {
    fft: Fft,
    win: Vec<f32>,
    ring: Vec<f32>, pos: usize,
    since_hop: usize,
    prev: [Vec<f32>; 2],
    env: std::collections::VecDeque<f32>,
    env_mid: std::collections::VecDeque<f32>,
    samples: u64,                 // samples received since the last reset
    anchor: (u64, f64),           // (sample index, QPC seconds) of the latest packet
    frames: u64,
    rms_acc: f64, rms_n: u64, loud: f64,
    // tracker
    bpm: f64, beat: f64,          // smoothed tempo and the time of one beat (QPC s); bpm 0 = none
    cand: f64, cand_n: u32,       // a tempo that disagrees with `bpm`, and for how many estimates in a row
    miss_n: u32,                  // phase errors over a quarter beat in a row
    last_log: f64, logged_bpm: f64,
    re: Vec<f32>, im: Vec<f32>, mag: Vec<f32>,
}

/// Onset envelope -> high-passed (minus a 0.2 s moving average), half-wave rectified, unit mean; None if all zero.
fn prep(env: &std::collections::VecDeque<f32>) -> Option<Vec<f64>> {
    let m = env.len();
    let h = 20usize;
    let mut pre = vec![0f64; m + 1];
    for (i, v) in env.iter().enumerate() { pre[i + 1] = pre[i] + *v as f64; }
    let mut o: Vec<f64> = env.iter().enumerate().map(|(i, v)| {
        let (a, b) = (i.saturating_sub(h), (i + h + 1).min(m));
        (*v as f64 - (pre[b] - pre[a]) / (b - a) as f64).max(0.0)
    }).collect();
    let mean = o.iter().sum::<f64>() / m.max(1) as f64;
    if mean <= 0.0 { return None; }
    o.iter_mut().for_each(|v| *v /= mean);
    Some(o)
}

impl Dsp {
    fn new() -> Dsp {
        let win = (0..N).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos()) as f32).collect();
        Dsp { fft: Fft::new(N), win, ring: vec![0.0; N], pos: 0, since_hop: 0, prev: [vec![0.0; KMAX], vec![0.0; KMAX]],
              env: std::collections::VecDeque::with_capacity(W + 1), env_mid: std::collections::VecDeque::with_capacity(W + 1), samples: 0, anchor: (0, 0.0), frames: 0,
              rms_acc: 0.0, rms_n: 0, loud: 0.0, bpm: 0.0, beat: 0.0, cand: 0.0, cand_n: 0, miss_n: 0, last_log: 0.0,
              logged_bpm: 0.0, re: vec![0.0; N], im: vec![0.0; N], mag: vec![0.0; KMAX] }
    }

    fn time_of_sample(&self, s: u64) -> f64 { self.anchor.1 + (s as f64 - self.anchor.0 as f64) / SR as f64 }

    /// New samples; `t` = QPC seconds of the first one.
    fn push(&mut self, x: &[f32], t: f64, discontinuity: bool) {
        if self.samples > 0 {
            let expect = self.time_of_sample(self.samples);
            if discontinuity || (t - expect).abs() > 0.1 { self.reset_envelope(); }
        }
        self.anchor = (self.samples, t);
        for &v in x {
            let v = if v.is_finite() { v } else { 0.0 }; // a NaN would spread through every estimate after it
            self.ring[self.pos] = v; self.pos = (self.pos + 1) % N;
            self.samples += 1; self.since_hop += 1;
            self.rms_acc += (v * v) as f64; self.rms_n += 1;
            if self.since_hop >= HOP { self.since_hop = 0; self.frame(); }
        }
    }

    fn reset_envelope(&mut self) {
        self.env.clear(); self.env_mid.clear(); self.samples = 0; self.since_hop = 0; self.frames = 0;
        for p in self.prev.iter_mut() { p.iter_mut().for_each(|v| *v = 0.0); }
        self.ring.iter_mut().for_each(|v| *v = 0.0);
    }

    fn frame(&mut self) {
        for i in 0..N { self.re[i] = self.ring[(self.pos + i) % N] * self.win[i]; self.im[i] = 0.0; }
        self.fft.run(&mut self.re, &mut self.im);
        let (mut flux, mut flux_mid) = (0.0f32, 0.0f32);
        for k in 1..KMAX {
            let m = (1.0 + 100.0 * (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt()).ln();
            let d = m - self.prev[1][k];       // against the frame two hops back (10 ms)
            if d > 0.0 { flux += d; if k >= MID.0 && k < MID.1 { flux_mid += d; } }
            self.mag[k] = m;
        }
        // prev[0] = one frame back, prev[1] = two back: shift, then the current frame becomes "one back"
        self.prev.swap(0, 1);
        self.prev[0].copy_from_slice(&self.mag);
        self.env.push_back(flux);
        self.env_mid.push_back(flux_mid);
        if self.env.len() > W { self.env.pop_front(); self.env_mid.pop_front(); }
        self.frames += 1;
        if self.rms_n >= SR as u64 { self.loud = (self.rms_acc / self.rms_n as f64).sqrt(); self.rms_acc = 0.0; self.rms_n = 0; }
        if self.env.len() >= MIN_FRAMES && self.frames % EVERY == 0 { self.estimate(); }
    }

    fn estimate(&mut self) {
        if self.loud < 0.003 { return; } // near silence: keep the last tempo
        let m = self.env.len();
        let Some(o) = prep(&self.env) else { return };
        let Some(om) = prep(&self.env_mid) else { return };
        // tempo: autocorrelation r; a candidate period L scores r at L/2, L, 2L and 4L (eighths, beat, two beats, bar;
        // each the best value within a few frames, the peaks are 1-2 frames wide), times a prior around 130 BPM.
        // On 16 test renders (90-160 BPM) this picked the real tempo in 380 of 392 estimates; scoring
        // only L and 2L locked trap beats to 2/3 of the tempo (dotted rhythms).
        let lmin = (60.0 * FPS / BPM_HI).floor() as usize;
        let lmax = (60.0 * FPS / BPM_LO).ceil() as usize;
        let nr = (4 * lmax + 8).min(m - 1);
        let r: Vec<f64> = (0..=nr).map(|l| if l < lmin / 2 - 2 { 0.0 } else { (l..m).map(|i| o[i] * o[i - l]).sum::<f64>() / (m - l) as f64 }).collect();
        let rh = |x: f64, tol: usize| -> f64 {
            let i = x.round() as usize;
            if i + tol > nr { return 0.0; }
            r[i.saturating_sub(tol)..=i + tol].iter().cloned().fold(0.0, f64::max)
        };
        let score = |l: usize| -> f64 {
            let lf = l as f64;
            let z = (60.0 * FPS / lf / PRIOR_BPM).log2() / PRIOR_OCT;
            (rh(lf / 2.0, 1) + rh(lf, 1) + rh(2.0 * lf, 2) + rh(4.0 * lf, 3)) * (-0.5 * z * z).exp()
        };
        let mut best = lmin; let mut bs = f64::MIN;
        for l in lmin..=lmax { let s = score(l); if s > bs { bs = s; best = l; } }
        // the period between frames: the r peak near 4L (bar) divided by 4, else the peak near L
        let peak_near = |c: usize, tol: usize| -> Option<f64> {
            if c + tol + 1 > nr || c < tol + 1 { return None; }
            let i = (c - tol..=c + tol).max_by(|a, b| r[*a].total_cmp(&r[*b]))?;
            let (a, b, cc) = (r[i - 1], r[i], r[i + 1]);
            let d = a - 2.0 * b + cc;
            // the vertex of the parabola through the three, only when b is their top, and within half a frame of i: at
            // the window's edge a neighbour can be higher, and a near-straight run (d close to 0) put the vertex
            // anywhere, thousands of frames off or below 0 (v0.3.1: an empty phase list, a panic, the game gone)
            let off = if d < 0.0 && b >= a && b >= cc { (0.5 * (a - cc) / d).clamp(-0.5, 0.5) } else { 0.0 };
            Some(i as f64 + off)
        };
        let mean_r = r[lmin..=lmax].iter().sum::<f64>() / (lmax - lmin + 1) as f64;
        let lf = match peak_near(4 * best, 4) {
            Some(p4) if r[p4.round() as usize] > mean_r => p4 / 4.0,
            _ => peak_near(best, 1).unwrap_or(best as f64),
        };
        if !lf.is_finite() || lf < (lmin / 2).max(1) as f64 || lf > (2 * lmax) as f64 { return; } // no usable period
        let bpm_m = 60.0 * FPS / lf;
        // phase: comb at the period over the snare/clap band, newest beats weighted most (on the renders: on the beat
        // in 90% of estimates, against 84% for the full band, which locked two tracks half a beat off)
        let p = lf;
        let interp = |x: f64| -> f64 { if x < 0.0 { return 0.0; } let i = x.floor() as usize; if i + 1 >= m { return om[m - 1]; } let f = x - i as f64; om[i] * (1.0 - f) + om[i + 1] * f };
        let phase_score = |phi: f64| -> f64 {
            let mut s = 0.0; let mut w = 1.0; let mut x = (m - 1) as f64 - phi;
            while x >= 0.0 { s += w * (interp(x - 1.0) * 0.5 + interp(x) + interp(x + 1.0) * 0.5); w *= 0.85; x -= p; }
            s
        };
        let np = p.ceil() as usize;
        let ps: Vec<f64> = (0..np).map(|i| phase_score(i as f64)).collect();
        let Some((bi, &pb)) = ps.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)) else { return };
        let pm = ps.iter().sum::<f64>() / np as f64;
        let conf = if pm > 0.0 { pb / pm } else { 0.0 };
        let (a, c) = (ps[(bi + np - 1) % np], ps[(bi + 1) % np]);
        let d = a - 2.0 * pb + c;
        let phi = bi as f64 + if d < 0.0 { 0.5 * (a - c) / d } else { 0.0 };
        // the frame (m - 1 - phi) is the newest beat; frame j ends at sample (samples - (m - 1 - j) * HOP), onset ~8 ms earlier (Hann window)
        let end_sample = self.samples as f64 - self.since_hop as f64;
        let beat_t = self.anchor.1 + (end_sample - phi * HOP as f64 - self.anchor.0 as f64) / SR as f64 - 0.008;
        self.track(bpm_m, beat_t, conf);
    }

    fn track(&mut self, bpm_m: f64, beat_t: f64, conf: f64) {
        if conf < 1.15 { return; } // no clear pulse
        if self.bpm == 0.0 {
            self.bpm = bpm_m; self.beat = beat_t;
        } else {
            let ratio = bpm_m / self.bpm;
            let near = |x: f64| (ratio / x - 1.0).abs() < 0.04;
            if near(1.0) {
                self.bpm += 0.2 * (bpm_m - self.bpm); self.cand_n = 0;
            } else {
                if self.cand_n > 0 && (bpm_m / self.cand - 1.0).abs() < 0.04 { self.cand_n += 1; } else { self.cand = bpm_m; self.cand_n = 1; }
                let octave = near(2.0) || near(0.5) || near(1.5) || near(2.0 / 3.0);
                if self.cand_n >= if octave { 12 } else { 4 } {
                    log(&format!("beat: tempo {:.1} -> {:.1} BPM", self.bpm, self.cand));
                    self.bpm = self.cand; self.beat = beat_t; self.cand_n = 0; self.miss_n = 0;
                }
            }
            // phase: pull the grid toward the measured beat when they measure the same tempo
            if near(1.0) {
                let per = 60.0 / self.bpm;
                let k = ((beat_t - self.beat) / per).round();
                let pred = self.beat + k * per;
                let e = beat_t - pred;
                if e.abs() < 0.25 * per { self.beat = pred + 0.3 * e; self.miss_n = 0; }
                else { self.miss_n += 1; if self.miss_n >= 4 { self.beat = beat_t; self.miss_n = 0; } }
            }
        }
        BPM.store((self.bpm as f32).to_bits(), Ordering::Relaxed);
        BEAT_AT.store(self.beat.to_bits(), Ordering::Relaxed);
        UPDATED.store(now_s().to_bits(), Ordering::Relaxed);
        let now = now_s();
        if (self.bpm - self.logged_bpm).abs() > 1.0 || now - self.last_log > 15.0 {
            log(&format!("beat: {:.1} BPM (measured {:.1}, pulse {:.2}, level {:.3})", self.bpm, bpm_m, conf, self.loud));
            self.logged_bpm = self.bpm; self.last_log = now;
        }
    }
}

