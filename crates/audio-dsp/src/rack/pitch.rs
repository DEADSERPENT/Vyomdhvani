//! Pitch and grains.
//!
//! The pitch voices work on spectra: every peak, with the bins around it, is moved as one piece to its new frequency and turned so
//! that it runs on smoothly from the frame before (Laroche and Dolson, 1999). Both sides are moved alike, so the stereo image stays.

use super::{Bins, Dice, Frame, Glide, Past, RackFx, Spectra, Wait};
use std::f64::consts::{FRAC_PI_4, PI, SQRT_2, TAU};

/// The length of a frame of analysis: 85 ms or a little less.
pub(super) fn size(rate: u32) -> usize {
    match rate {
        0..=50_000 => 4096,
        50_001..=100_000 => 8192,
        _ => 16_384,
    }
}

/// Spectra are worked out this much finer than the frame needs, so a peak can be moved in smaller steps.
const FINER: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Use {
    Shift,
    Voices,
    Octaves,
}

struct Voice {
    ratio: f64,
    gain: [f64; 2],
    /// How far each bin of the last frame had been turned.
    turned: Vec<f64>,
}

struct Mover {
    size: usize,
    bins: usize,
    before: [Bins; 2],
    power: Vec<f64>,
    peaks: Vec<(usize, f64)>,
    out: [Bins; 2],
    next: Vec<f64>,
}

impl Mover {
    fn new(size: usize) -> Self {
        let bins = size * FINER / 2 + 1;
        Self {
            size,
            bins,
            before: [Bins::new(bins), Bins::new(bins)],
            power: vec![0.0; bins],
            peaks: Vec::with_capacity(bins / 4),
            out: [Bins::new(bins), Bins::new(bins)],
            next: vec![0.0; bins],
        }
    }

    fn run(&mut self, b: &mut [Bins; 2], voices: &mut [Voice]) {
        let (n, full, hop) = (
            self.bins,
            (self.size * FINER) as f64,
            (self.size / 4) as f64,
        );
        for k in 0..n {
            self.power[k] = (0..2)
                .map(|c| b[c].re[k].powi(2) + b[c].im[k].powi(2))
                .sum();
        }
        self.peaks.clear();
        let reach = 2 * FINER;
        for k in 1..n - 1 {
            let p = self.power[k];
            let around = self.power[k.saturating_sub(reach)..(k + reach + 1).min(n)].iter();
            if p > 1e-20
                && around.fold(0.0f64, |m, v| m.max(*v)) <= p
                && self.peaks.last().is_none_or(|l| k - l.0 > reach)
            {
                // how far it turned since the last frame gives its frequency, much finer than a bin
                let (mut re, mut im) = (0.0, 0.0);
                for c in 0..2 {
                    let (x, y, u, v) = (
                        b[c].re[k],
                        b[c].im[k],
                        self.before[c].re[k],
                        self.before[c].im[k],
                    );
                    re += x * u + y * v;
                    im += y * u - x * v;
                }
                let due = TAU * k as f64 * hop / full;
                let off = im.atan2(re) - due;
                let off = off - TAU * (off / TAU).round();
                // a peak that has only just begun has no past to go by; its bin is close enough
                let off = if off.abs() > PI * 0.75 { 0.0 } else { off };
                self.peaks.push((k, (due + off) / hop));
            }
        }
        for c in 0..2 {
            self.out[c].clear();
        }
        for voice in voices.iter_mut().filter(|v| v.gain != [0.0; 2]) {
            let mut from = 0;
            for (i, &(k, w)) in self.peaks.iter().enumerate() {
                // a peak owns the bins up to the lowest point on the way to the next
                let to = match self.peaks.get(i + 1) {
                    Some(&(next, _)) => {
                        (k..next)
                            .min_by(|a, b| self.power[*a].total_cmp(&self.power[*b]))
                            .unwrap_or(k)
                            + 1
                    }
                    None => n,
                };
                let move_by = w * (voice.ratio - 1.0);
                let turn = (voice.turned[k] + move_by * hop).rem_euclid(TAU);
                let bins = (move_by * full / TAU).round() as i64;
                // moving by whole bins turns the middle of the frame by itself: that part is taken back
                let (s, c) = (turn - PI * bins as f64 / FINER as f64).sin_cos();
                for j in from..to {
                    self.next[j] = turn;
                    let d = j as i64 + bins;
                    if d < 0 || d >= n as i64 {
                        continue;
                    }
                    for side in 0..2 {
                        let (x, y, g) = (b[side].re[j], b[side].im[j], voice.gain[side]);
                        self.out[side].re[d as usize] += (x * c - y * s) * g;
                        self.out[side].im[d as usize] += (x * s + y * c) * g;
                    }
                }
                from = to;
            }
            voice.turned[from..].fill(0.0);
            voice.turned[..from].copy_from_slice(&self.next[..from]);
        }
        for c in 0..2 {
            self.before[c].re.copy_from_slice(&b[c].re);
            self.before[c].im.copy_from_slice(&b[c].im);
        }
        std::mem::swap(b, &mut self.out);
    }
}

pub(super) struct Pitch {
    how: Use,
    spectra: Spectra,
    mover: Mover,
    voices: Vec<Voice>,
    wait: Wait,
    dry: Glide,
    wet: Glide,
}

impl Pitch {
    pub fn new(rate: u32, how: Use) -> Self {
        let n = size(rate);
        let voices = if how == Use::Shift { 1 } else { 3 };
        Self {
            how,
            spectra: Spectra::new(n, FINER),
            mover: Mover::new(n),
            voices: (0..voices)
                .map(|_| Voice {
                    ratio: 1.0,
                    gain: [0.0; 2],
                    turned: vec![0.0; n * FINER / 2 + 1],
                })
                .collect(),
            wait: Wait::new(n),
            dry: Glide::new(rate),
            wet: Glide::new(rate),
        }
    }
}

impl RackFx for Pitch {
    fn set(&mut self, v: &[f64]) {
        let ratio = |semitones: f64| 2f64.powf(semitones / 12.0);
        match self.how {
            Use::Shift => {
                self.voices[0].ratio = ratio(v[0] + v[1] / 100.0);
                self.voices[0].gain = [1.0; 2];
                self.wet.set(v[2]);
                self.dry.set(1.0 - v[2]);
            }
            Use::Voices => {
                for (i, x) in self.voices.iter_mut().enumerate() {
                    x.ratio = ratio(v[i * 3]);
                    let a = (v[i * 3 + 2] + 1.0) * FRAC_PI_4;
                    x.gain = [a.cos(), a.sin()].map(|g| g * SQRT_2 * v[i * 3 + 1]);
                }
                self.wet.set(1.0);
                self.dry.set(v[9]);
            }
            Use::Octaves => {
                for (x, (r, g)) in
                    self.voices
                        .iter_mut()
                        .zip([(0.5, v[0]), (0.25, v[1]), (2.0, v[2])])
                {
                    x.ratio = r;
                    x.gain = [g; 2];
                }
                self.wet.set(1.0);
                self.dry.set(v[3]);
            }
        }
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        let Self {
            spectra,
            mover,
            voices,
            ..
        } = self;
        for f in buf {
            let y = spectra.tick(*f, |b| mover.run(b, voices));
            let old = self.wait.tick(*f);
            let (d, w) = (self.dry.next(), self.wet.next());
            *f = std::array::from_fn(|c| (old[c] as f64 * d + y[c] * w) as f32);
        }
    }
}

// ------------------------------------------------------------------------------------------------ grains

const MOST: usize = 40;

#[derive(Clone, Copy, Default)]
struct Grain {
    /// Frames left; 0 is free.
    left: usize,
    len: f64,
    at: f64,
    step: f64,
    gain: [f64; 2],
}

pub(super) struct Granular {
    rate: f64,
    v: [f64; 7],
    past: [Past; 2],
    grains: [Grain; MOST],
    due: f64,
    dice: Dice,
    mix: Glide,
}

impl Granular {
    pub fn new(rate: u32) -> Self {
        let past = || Past::new(rate as usize * 5);
        Self {
            rate: rate as f64,
            v: [0.0; 7],
            past: [past(), past()],
            grains: [Grain::default(); MOST],
            due: 0.0,
            dice: Dice::new(0x6a11),
            mix: Glide::new(rate),
        }
    }

    fn start(&mut self) {
        let [size, density, reach, scatter, pitch, reverse, spread] = self.v;
        let len = (size * 1e-3 * self.rate).max(16.0);
        let ratio = 2f64.powf(pitch / 12.0);
        let back = self.dice.roll() < reverse;
        // how fast its distance from now grows
        let step = if back { 1.0 + ratio } else { 1.0 - ratio };
        let far = reach * 1e-3 * self.rate * (1.0 - scatter * self.dice.roll());
        // a grain that plays faster than time must start far enough back not to run into the present
        let at = far.max(2.0 - step.min(0.0) * len);
        let a = ((self.dice.roll() * 2.0 - 1.0) * spread + 1.0) * FRAC_PI_4;
        let level = 1.0 / (0.375 * density).max(1.0).sqrt();
        if let Some(g) = self.grains.iter_mut().find(|g| g.left == 0) {
            *g = Grain {
                left: len as usize,
                len,
                at,
                step,
                gain: [a.cos(), a.sin()].map(|g| g * SQRT_2 * level),
            };
        }
    }
}

impl RackFx for Granular {
    fn set(&mut self, v: &[f64]) {
        self.v.copy_from_slice(&v[..7]);
        self.mix.set(v[7]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            for (p, x) in self.past.iter_mut().zip(*f) {
                p.push(x as f64);
            }
            self.due -= 1.0;
            if self.due <= 0.0 {
                self.start();
                self.due += (self.v[0] * 1e-3 * self.rate / self.v[1]).max(1.0);
            }
            let mut y = [0.0; 2];
            for g in self.grains.iter_mut().filter(|g| g.left > 0) {
                let w = 0.5 - 0.5 * (TAU * g.left as f64 / g.len).cos();
                for c in 0..2 {
                    y[c] += self.past[c].read(g.at) * w * g.gain[c];
                }
                g.at += g.step;
                g.left -= 1;
            }
            let m = self.mix.next();
            *f = std::array::from_fn(|c| super::blend(f[c], y[c], m));
        }
    }
}
