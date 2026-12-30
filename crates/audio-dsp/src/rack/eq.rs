//! Equalisers and filters of the rack.

use super::{blend, clean, pole, Conv, Frame, Glide, Past, RackFx};
use crate::{db_to_lin, lin_to_db, Biquad, BiquadCoeffs};
use std::f64::consts::PI;

/// A state-variable filter that stays steady while its frequency moves. Gives low, band and high at once; the band peaks at 1.
#[derive(Clone, Copy, Default)]
pub struct Svf {
    a: f64,
    b: f64,
}

#[derive(Clone, Copy, Default)]
pub struct SvfSet {
    g: f64,
    k: f64,
    h: f64,
}

impl SvfSet {
    pub fn new(rate: f64, freq: f64, q: f64) -> Self {
        let g = (PI * freq.clamp(5.0, rate * 0.49) / rate).tan();
        let k = 1.0 / q;
        Self {
            g,
            k,
            h: 1.0 / (1.0 + g * (g + k)),
        }
    }
}

impl Svf {
    #[inline]
    pub fn tick(&mut self, s: &SvfSet, x: f64) -> [f64; 3] {
        let high = (x - (s.g + s.k) * self.a - self.b) * s.h;
        let band = s.g * high + self.a;
        let low = s.g * band + self.b;
        self.a = clean(s.g * high + band);
        self.b = clean(s.g * band + low);
        [low, band * s.k, high]
    }
}

// ------------------------------------------------------------------------------------------------ graphic

const TEN: [f64; 10] = [
    31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];
const GRAPHIC_Q: f64 = 1.4;

/// Neighbouring bands reach into each other. The levels the filters are given are worked out so that the curve passes through
/// what the sliders show.
pub(super) struct Graphic {
    rate: f64,
    /// Which filter levels give which curve, turned round.
    undo: [[f64; 10]; 10],
    now: [f64; 10],
    bands: [BiquadCoeffs; 10],
    state: [[Biquad; 10]; 2],
    out: Glide,
}

impl Graphic {
    pub fn new(rate: u32) -> Self {
        let r = rate as f64;
        let mut m = [[0.0; 20]; 10];
        for (i, row) in m.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().take(10).enumerate() {
                let c = BiquadCoeffs::peaking(r, TEN[j].min(r * 0.45), 6.0, GRAPHIC_Q);
                *v = lin_to_db(c.magnitude_at(r, TEN[i].min(r * 0.45))) / 6.0;
            }
            row[10 + i] = 1.0;
        }
        for i in 0..10 {
            let p = m[i][i];
            m[i].iter_mut().for_each(|v| *v /= p);
            let pivot = m[i];
            for (j, row) in m.iter_mut().enumerate().filter(|(j, _)| *j != i) {
                let f = row[i];
                debug_assert!(j != i);
                row.iter_mut().zip(pivot).for_each(|(v, p)| *v -= f * p);
            }
        }
        Self {
            rate: r,
            undo: std::array::from_fn(|i| std::array::from_fn(|j| m[i][10 + j])),
            now: [0.0; 10],
            bands: [BiquadCoeffs::IDENTITY; 10],
            state: Default::default(),
            out: Glide::new(rate),
        }
    }
}

impl RackFx for Graphic {
    fn set(&mut self, v: &[f64]) {
        self.out.set(db_to_lin(v[10]));
        for i in 0..10 {
            let g: f64 = self.undo[i].iter().zip(v).map(|(u, g)| u * g).sum();
            if g != self.now[i] {
                self.now[i] = g;
                self.bands[i] =
                    BiquadCoeffs::peaking(self.rate, TEN[i].min(self.rate * 0.45), g, GRAPHIC_Q);
            }
        }
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            let g = self.out.next();
            for (x, st) in f.iter_mut().zip(&mut self.state) {
                let mut y = *x as f64;
                for (b, s) in self.bands.iter().zip(st) {
                    if *b != BiquadCoeffs::IDENTITY {
                        y = s.tick(b, y);
                    }
                }
                *x = (y * g) as f32;
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ dynamic

/// The band reaches its whole range this far over the threshold.
const FULL_DB: f64 = 12.0;

#[derive(Clone, Copy, Default)]
struct Moving {
    band: SvfSet,
    threshold: f64,
    range: f64,
    hear: [Svf; 2],
    act: [Svf; 2],
    env: f64,
    gain: f64,
}

pub(super) struct Dynamic {
    rate: f64,
    v: [f64; 18],
    bands: [Moving; 4],
    attack: f64,
    release: f64,
    fall: f64,
}

impl Dynamic {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate as f64,
            v: [f64::NAN; 18],
            bands: Default::default(),
            attack: 0.0,
            release: 0.0,
            fall: (-1.0 / (0.02 * rate as f64)).exp(),
        }
    }
}

impl RackFx for Dynamic {
    fn set(&mut self, v: &[f64]) {
        for (i, b) in self.bands.iter_mut().enumerate() {
            let k = i * 4;
            if v[k] != self.v[k] || v[k + 1] != self.v[k + 1] {
                b.band = SvfSet::new(self.rate, v[k], v[k + 1]);
            }
            b.threshold = v[k + 2];
            b.range = v[k + 3];
        }
        if v[16] != self.v[16] || v[17] != self.v[17] {
            self.attack = pole(self.rate, v[16] * 1e-3);
            self.release = pole(self.rate, v[17] * 1e-3);
        }
        self.v.copy_from_slice(&v[..18]);
    }
    fn process(&mut self, buf: &mut [Frame], key: Option<&[Frame]>) {
        for (n, f) in buf.iter_mut().enumerate() {
            let heard = key.map_or(*f, |k| k[n]);
            let mut y = f.map(|x| x as f64);
            for b in &mut self.bands {
                let mut level = 0.0f64;
                for (h, s) in heard.iter().zip(&mut b.hear) {
                    level = level.max(s.tick(&b.band, *h as f64)[1].abs());
                }
                b.env = level.max(b.env * self.fall);
                let over = lin_to_db(b.env.max(1e-9)) - b.threshold;
                let target = b.range * (over / FULL_DB).clamp(0.0, 1.0);
                let c = if target.abs() > b.gain.abs() {
                    self.attack
                } else {
                    self.release
                };
                b.gain = clean(b.gain + (target - b.gain) * c);
                let g = db_to_lin(b.gain) - 1.0;
                for (y, s) in y.iter_mut().zip(&mut b.act) {
                    let band = s.tick(&b.band, *y)[1];
                    *y += g * band;
                }
            }
            *f = y.map(|v| v as f32);
        }
    }
    fn reduction_db(&self) -> f32 {
        self.bands.iter().fold(0.0, |m, b| b.gain.min(m)) as f32
    }
}

// ------------------------------------------------------------------------------------------------ linear phase

const LINEAR_PART: usize = 512;

/// The curve of ordinary filters without the way they turn the phase: a symmetric response, so every frequency is late by the same
/// time and that time is made up for.
pub(super) struct Linear {
    rate: f64,
    /// Its settings are a curve, a level every third of an octave, and not bands.
    drawn: bool,
    v: Vec<f64>,
    now: Option<Conv>,
    /// What it was before the last change, fading out.
    was: Option<(Conv, f64)>,
}

impl Linear {
    fn taps(rate: u32) -> usize {
        ((rate as usize / 6).next_power_of_two()).max(4096)
    }
    pub fn latency(rate: u32) -> usize {
        Self::taps(rate) / 2 + LINEAR_PART
    }
    pub fn new(rate: u32, drawn: bool) -> Self {
        Self {
            rate: rate as f64,
            drawn,
            v: Vec::new(),
            now: None,
            was: None,
        }
    }

    fn response(&self, v: &[f64]) -> Vec<[f64; 2]> {
        let (r, n) = (self.rate, Self::taps(self.rate as u32));
        if self.drawn {
            return Self::impulse(n, |k| curve_gain(v, k as f64 * r / n as f64));
        }
        let f = |hz: f64| hz.min(r * 0.45);
        let bands = [
            BiquadCoeffs::low_shelf(r, f(v[1]), v[2], 0.7),
            BiquadCoeffs::peaking(r, f(v[3]), v[4], v[5]),
            BiquadCoeffs::peaking(r, f(v[6]), v[7], v[8]),
            BiquadCoeffs::peaking(r, f(v[9]), v[10], v[11]),
            BiquadCoeffs::high_shelf(r, f(v[12]), v[13], 0.7),
        ];
        let cut = BiquadCoeffs::highpass(r, v[0]);
        Self::impulse(n, |k| {
            let hz = (k as f64 * r / n as f64).max(1e-3);
            let mut m: f64 = bands.iter().map(|b| b.magnitude_at(r, hz)).product();
            if v[0] > 10.0 {
                m *= cut.magnitude_at(r, hz).powi(2);
            }
            m
        })
    }

    /// The symmetric impulse response with the given level at each bin.
    fn impulse(n: usize, gain: impl Fn(usize) -> f64) -> Vec<[f64; 2]> {
        let fft = super::Fft::new(n);
        let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]);
        for k in 0..=n / 2 {
            let m = gain(k);
            re[k] = m;
            re[(n - k) % n] = m;
        }
        fft.inverse(&mut re, &mut im);
        (0..n)
            .map(|i| {
                let x = 2.0 * PI * i as f64 / n as f64;
                let w = 0.42 - 0.5 * x.cos() + 0.08 * (2.0 * x).cos();
                [re[(i + n / 2) % n] * w; 2]
            })
            .collect()
    }
}

/// Bands of the drawn curve, a third of an octave apart from 20 Hz.
pub const CURVE_BANDS: usize = 31;

/// The level a drawn curve gives at a frequency: smooth through its points, level past its ends. The last setting is how much of it.
pub fn curve_gain(v: &[f64], hz: f64) -> f64 {
    let at = |i: isize| v[i.clamp(0, CURVE_BANDS as isize - 1) as usize];
    let x = ((hz.max(1.0) / 20.0).log2() * 3.0).clamp(0.0, (CURVE_BANDS - 1) as f64);
    let (i, t) = (x.floor() as isize, x.fract());
    let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
    let db =
        b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)));
    db_to_lin(db * v[CURVE_BANDS])
}

impl RackFx for Linear {
    fn set(&mut self, v: &[f64]) {
        if self.v == v {
            return;
        }
        self.v = v.to_vec();
        let mut next = Conv::new(LINEAR_PART, &self.response(v));
        if let Some(old) = self.now.take() {
            // the new one takes over what has been heard so far
            next.seen.clone_from(&old.seen);
            next.at = old.at;
            next.input.clone_from(&old.input);
            next.output.clone_from(&old.output);
            next.fill = old.fill;
            self.was = Some((old, 1.0));
        }
        self.now = Some(next);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        let Some(now) = &mut self.now else { return };
        let step = 1.0 / (0.02 * self.rate);
        for f in buf {
            let x = f.map(|v| v as f64);
            let mut y = now.tick(x);
            if let Some((was, left)) = &mut self.was {
                let old = was.tick(x);
                for (y, o) in y.iter_mut().zip(old) {
                    *y += (o - *y) * *left;
                }
                *left -= step;
                if *left <= 0.0 {
                    self.was = None;
                }
            }
            *f = y.map(|v| v as f32);
        }
    }
}

// ------------------------------------------------------------------------------------------------ two sides

pub(super) struct Sides {
    rate: f64,
    v: [f64; 15],
    mid_side: bool,
    bands: [[BiquadCoeffs; 3]; 2],
    state: [[Biquad; 3]; 2],
}

impl Sides {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate as f64,
            v: [f64::NAN; 15],
            mid_side: true,
            bands: [[BiquadCoeffs::IDENTITY; 3]; 2],
            state: Default::default(),
        }
    }
}

impl RackFx for Sides {
    fn set(&mut self, v: &[f64]) {
        let r = self.rate;
        self.mid_side = v[0] < 0.5;
        for s in 0..2 {
            let k = 1 + s * 7;
            let part = &v[k..k + 7];
            if part == &self.v[k..k + 7] {
                continue;
            }
            let f = |hz: f64| hz.min(r * 0.45);
            self.bands[s] = [
                BiquadCoeffs::low_shelf(r, f(part[0]), part[1], 0.7),
                BiquadCoeffs::peaking(r, f(part[2]), part[3], part[4]),
                BiquadCoeffs::high_shelf(r, f(part[5]), part[6], 0.7),
            ];
        }
        self.v.copy_from_slice(&v[..15]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            let [l, r] = f.map(|v| v as f64);
            let mut p = if self.mid_side {
                [(l + r) * 0.5, (l - r) * 0.5]
            } else {
                [l, r]
            };
            for ((x, bands), st) in p.iter_mut().zip(&self.bands).zip(&mut self.state) {
                for (b, s) in bands.iter().zip(st) {
                    *x = s.tick(b, *x);
                }
            }
            let [a, b] = p;
            *f = if self.mid_side {
                [(a + b) as f32, (a - b) as f32]
            } else {
                [a as f32, b as f32]
            };
        }
    }
}

// ------------------------------------------------------------------------------------------------ filter

pub(super) struct Filter {
    rate: f64,
    v: [f64; 4],
    set: [SvfSet; 2],
    state: [[Svf; 2]; 2],
    mix: Glide,
}

impl Filter {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate as f64,
            v: [f64::NAN; 4],
            set: Default::default(),
            state: Default::default(),
            mix: Glide::new(rate),
        }
    }
}

impl RackFx for Filter {
    fn set(&mut self, v: &[f64]) {
        self.mix.set(v[4]);
        if self.v == v[..4] {
            return;
        }
        self.v.copy_from_slice(&v[..4]);
        // from no peak at all to one 30 dB high
        let peak = 45f64.powf(v[3]);
        let flat = std::f64::consts::FRAC_1_SQRT_2;
        let q = if v[1] < 0.5 {
            [flat * peak, flat]
        } else if v[0] < 1.5 {
            [0.541_196, 1.306_563 * peak]
        } else {
            [flat * peak.sqrt(); 2]
        };
        self.set = q.map(|q| SvfSet::new(self.rate, v[2], q));
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        let stages = if self.v[1] < 0.5 { 1 } else { 2 };
        let kind = self.v[0] as usize;
        for f in buf {
            let m = self.mix.next();
            for (x, st) in f.iter_mut().zip(&mut self.state) {
                let mut y = *x as f64;
                for (set, s) in self.set.iter().zip(st).take(stages) {
                    let [low, band, high] = s.tick(set, y);
                    y = match kind {
                        0 => low,
                        1 => high,
                        2 => band,
                        _ => y - band,
                    };
                }
                *x = blend(*x, y, m);
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ comb

pub(super) struct Comb {
    rate: f64,
    past: [Past; 2],
    dull: [f64; 2],
    period: Glide,
    feedback: Glide,
    damping: Glide,
    mix: Glide,
}

impl Comb {
    pub fn new(rate: u32) -> Self {
        let past = || Past::new(rate as usize / 20 + 8);
        Self {
            rate: rate as f64,
            past: [past(), past()],
            dull: [0.0; 2],
            period: Glide::new(rate),
            feedback: Glide::new(rate),
            damping: Glide::new(rate),
            mix: Glide::new(rate),
        }
    }
}

impl RackFx for Comb {
    fn set(&mut self, v: &[f64]) {
        self.period.set(self.rate / v[0]);
        self.feedback.set(v[1]);
        self.damping.set(v[2] * 0.7);
        self.mix.set(v[3]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            let (p, fb, d, m) = (
                self.period.next(),
                self.feedback.next(),
                self.damping.next(),
                self.mix.next(),
            );
            // the darkening is itself a small delay; the loop is that much shorter, so the note stays where it is set
            let delay = (p - 1.0 - d / (1.0 - d)).max(1.0);
            let level = (1.0 - fb * fb).sqrt();
            for ((x, past), dull) in f.iter_mut().zip(&mut self.past).zip(&mut self.dull) {
                let back = past.read(delay);
                *dull = clean(back + (*dull - back) * d);
                let y = *x as f64 + *dull * fb;
                past.push(y);
                *x = blend(*x, y * level, m);
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ formant

/// Four resonances of a sung A, E, I, O and U: frequency, width and level (dB).
const VOWELS: [[[f64; 3]; 4]; 5] = [
    [
        [650.0, 80.0, 0.0],
        [1080.0, 90.0, -6.0],
        [2650.0, 120.0, -7.0],
        [2900.0, 130.0, -8.0],
    ],
    [
        [400.0, 70.0, 0.0],
        [1700.0, 80.0, -14.0],
        [2600.0, 100.0, -12.0],
        [3200.0, 120.0, -14.0],
    ],
    [
        [290.0, 40.0, 0.0],
        [1870.0, 90.0, -15.0],
        [2800.0, 100.0, -18.0],
        [3250.0, 120.0, -20.0],
    ],
    [
        [400.0, 70.0, 0.0],
        [800.0, 80.0, -10.0],
        [2600.0, 100.0, -12.0],
        [2800.0, 130.0, -12.0],
    ],
    [
        [350.0, 40.0, 0.0],
        [600.0, 60.0, -20.0],
        [2700.0, 100.0, -17.0],
        [2900.0, 120.0, -14.0],
    ],
];

pub(super) struct Formant {
    rate: f64,
    v: [f64; 3],
    set: [SvfSet; 4],
    level: [f64; 4],
    state: [[Svf; 4]; 2],
    mix: Glide,
}

impl Formant {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate as f64,
            v: [f64::NAN; 3],
            set: Default::default(),
            level: [0.0; 4],
            state: Default::default(),
            mix: Glide::new(rate),
        }
    }
}

impl RackFx for Formant {
    fn set(&mut self, v: &[f64]) {
        self.mix.set(v[3]);
        if self.v == v[..3] {
            return;
        }
        self.v.copy_from_slice(&v[..3]);
        let (i, t) = ((v[0] as usize).min(3), v[0] - (v[0] as usize).min(3) as f64);
        let shift = 2f64.powf(v[1] / 12.0);
        let wide = 8f64.powf(0.5 - v[2]) * 1.5;
        for k in 0..4 {
            let (a, b) = (VOWELS[i][k], VOWELS[i + 1][k]);
            let hz = a[0] * (b[0] / a[0]).powf(t) * shift;
            let width = (a[1] + (b[1] - a[1]) * t) * wide * shift;
            self.set[k] = SvfSet::new(self.rate, hz.min(self.rate * 0.45), (hz / width).max(0.5));
            // narrow bands let little through: the level is made up for
            self.level[k] = db_to_lin(a[2] + (b[2] - a[2]) * t) * 2.0;
        }
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            let m = self.mix.next();
            for (x, st) in f.iter_mut().zip(&mut self.state) {
                let y: f64 = (0..4)
                    .map(|k| st[k].tick(&self.set[k], *x as f64)[1] * self.level[k])
                    .sum();
                *x = blend(*x, y, m);
            }
        }
    }
}
