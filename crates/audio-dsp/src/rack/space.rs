//! Reverbs and delays of the rack.

use super::eq::{Svf, SvfSet};
use super::{blend, clean, pole, Conv, Frame, Glide, Past, RackFx, Response, Wait};
use crate::db_to_lin;
use std::f64::consts::{FRAC_PI_4, PI, SQRT_2, TAU};

// ------------------------------------------------------------------------------------------------ plate, spring, chamber

/// A delay with an all-pass around it: spreads a sound out in time and leaves its colour alone.
struct Spread {
    past: Past,
    len: usize,
    g: f64,
}

impl Spread {
    fn new(len: usize, g: f64) -> Self {
        Self {
            past: Past::new(len),
            len,
            g,
        }
    }
    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let old = self.past.whole(self.len - 1);
        let v = x - self.g * old;
        self.past.push(v);
        old + self.g * v
    }
}

/// The line lengths of the three spaces in milliseconds, with no common measure, so their echoes do not fall together.
const LINES: [[f64; 8]; 3] = [
    [31.71, 37.11, 40.23, 44.14, 48.37, 52.61, 57.93, 63.29],
    [11.17, 13.61, 15.73, 17.89, 20.51, 23.03, 26.21, 29.33],
    [33.31, 35.93, 38.87, 41.23, 43.61, 46.07, 49.33, 52.21],
];
const SPREADS: [[f64; 4]; 3] = [
    [4.77, 7.93, 12.73, 19.31],
    [1.13, 1.73, 3.37, 4.71],
    [0.61, 0.97, 1.31, 1.71],
];
/// All-pass steps in a spring: high notes run ahead of low ones along the wire, which is the chirp it is known by.
const COILS: usize = 48;

pub(super) struct Space {
    rate: f64,
    v: [f64; 6],
    kind: usize,
    pre: Past,
    predelay: Glide,
    spread: Vec<Spread>,
    lines: Vec<Past>,
    lens: [f64; 8],
    keep: [f64; 8],
    dull: [f64; 8],
    damp: f64,
    phase: f64,
    coils: [[[f64; 2]; COILS]; 2],
    cut: SvfSet,
    top: SvfSet,
    ends: [[Svf; 2]; 2],
    mix: Glide,
}

impl Space {
    pub fn new(rate: u32) -> Self {
        let mut s = Self {
            rate: rate as f64,
            v: [f64::NAN; 6],
            kind: usize::MAX,
            pre: Past::new((rate as usize * 21) / 100),
            predelay: Glide::over(rate, 0.05),
            spread: Vec::new(),
            lines: Vec::new(),
            lens: [1.0; 8],
            keep: [0.0; 8],
            dull: [0.0; 8],
            damp: 0.0,
            phase: 0.0,
            coils: [[[0.0; 2]; COILS]; 2],
            cut: SvfSet::new(rate as f64, 120.0, 0.7),
            top: SvfSet::new(rate as f64, 4800.0, 0.8),
            ends: Default::default(),
            mix: Glide::new(rate),
        };
        s.build(1);
        s
    }

    fn build(&mut self, kind: usize) {
        self.kind = kind;
        let len = |ms: f64| ms * 1e-3 * self.rate;
        self.spread = SPREADS[kind]
            .iter()
            .map(|ms| Spread::new((len(*ms) as usize).max(2), 0.65))
            .collect();
        self.lens = LINES[kind].map(len);
        self.lines = self
            .lens
            .iter()
            .map(|l| Past::new(*l as usize + 64))
            .collect();
        self.dull = [0.0; 8];
        self.coils = [[[0.0; 2]; COILS]; 2];
    }
}

impl RackFx for Space {
    fn set(&mut self, v: &[f64]) {
        let kind = (v[0] as usize).min(2);
        if kind != self.kind {
            self.build(kind);
            self.v[1] = f64::NAN;
        }
        self.predelay.set((v[3] * 1e-3 * self.rate).max(1.0));
        self.mix.set(v[5]);
        if v[1] != self.v[1] {
            for (k, l) in self.keep.iter_mut().zip(self.lens) {
                *k = 10f64.powf(-3.0 * l / (v[1] * self.rate));
            }
        }
        if v[2] != self.v[2] {
            // what a line keeps of its highs on each round; 0 keeps them all
            let hz = 18_000.0 * (900.0f64 / 18_000.0).powf(v[2]);
            self.damp = (-2.0 * PI * hz / self.rate).exp();
        }
        if v[4] != self.v[4] {
            self.cut = SvfSet::new(self.rate, v[4], std::f64::consts::FRAC_1_SQRT_2);
        }
        self.v.copy_from_slice(&v[..6]);
    }

    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        let sway = if self.kind == 1 { 6.0 } else { 3.0 } * self.rate / 48_000.0;
        let turn = 0.7 / self.rate;
        for f in buf {
            let m = self.mix.next();
            self.pre.push((f[0] as f64 + f[1] as f64) * 0.5);
            let mut x = self.pre.read(self.predelay.next());
            for s in &mut self.spread {
                x = s.tick(x);
            }
            self.phase = (self.phase + turn).fract();
            let mut out: [f64; 8] = std::array::from_fn(|i| {
                // the lines breathe a little, each at its own moment, so no note hangs in the tail
                let at = self.lens[i] + sway * (TAU * (self.phase + i as f64 / 8.0)).sin();
                self.lines[i].read(at) * self.keep[i]
            });
            for (o, d) in out.iter_mut().zip(&mut self.dull) {
                *d = clean(*o + (*d - *o) * self.damp);
                *o = *d;
            }
            let share = out.iter().sum::<f64>() * 0.25;
            for (i, line) in self.lines.iter_mut().enumerate() {
                // every line hears all the others, and none is louder for it
                line.push(x * if i % 2 == 0 { 0.5 } else { -0.5 } + out[i] - share);
            }
            let mut wet = [0.0; 2];
            for (i, o) in out.iter().enumerate() {
                wet[i / 2 % 2] += if i % 4 < 2 { *o } else { -*o } * if i < 4 { 1.0 } else { -1.0 };
            }
            for (c, w) in wet.iter_mut().enumerate() {
                if self.kind == 2 {
                    for s in &mut self.coils[c] {
                        let y = 0.62 * (*w - s[1]) + s[0];
                        s[0] = clean(*w);
                        s[1] = clean(y);
                        *w = y;
                    }
                    *w = self.ends[c][1].tick(&self.top, *w)[0];
                }
                *w = self.ends[c][0].tick(&self.cut, *w)[2];
                f[c] = blend(f[c], *w, m);
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ convolution

/// The first part is this long, and that is what the effect holds the signal back by.
pub(super) const PART: usize = 512;
/// What comes later in the response is done in bigger parts: the same sound for far less work.
const BIG: usize = 8192;

pub(super) struct Convolution {
    rate: f64,
    file: Option<Response>,
    shape: [f64; 2],
    near: Option<Conv>,
    far: Option<Conv>,
    dry: Wait,
    level: Glide,
    mix: Glide,
}

impl Convolution {
    pub fn new(rate: u32, file: Option<Response>) -> Self {
        Self {
            rate: rate as f64,
            file,
            shape: [f64::NAN; 2],
            near: None,
            far: None,
            dry: Wait::new(PART),
            level: Glide::new(rate),
            mix: Glide::new(rate),
        }
    }

    fn build(&mut self) {
        let Some(ir) = self.file.as_ref().filter(|r| !r.is_empty()) else {
            return;
        };
        let keep = ((ir.len() as f64 * self.shape[1]) as usize).clamp(64.min(ir.len()), ir.len());
        let fade = if keep < ir.len() { keep / 4 } else { 0 };
        // a response is as loud as the sound put in, whatever level it was recorded at
        let power = |c: usize| {
            ir[..keep]
                .iter()
                .map(|f| (f[c] as f64).powi(2))
                .sum::<f64>()
        };
        let g = 1.0 / power(0).max(power(1)).sqrt().max(1e-9);
        let wait = (self.shape[0] * 1e-3 * self.rate) as usize;
        let mut k = vec![[0.0; 2]; wait + keep];
        for i in 0..keep {
            let left = keep - i;
            let w = if left < fade {
                (left as f64 / fade as f64).powi(2)
            } else {
                1.0
            };
            k[wait + i] = ir[i].map(|x| x as f64 * g * w);
        }
        let turn = BIG - PART;
        self.near = Some(Conv::new(PART, &k[..k.len().min(turn)]));
        self.far = (k.len() > turn).then(|| Conv::new(BIG, &k[turn..]));
    }
}

impl RackFx for Convolution {
    fn set(&mut self, v: &[f64]) {
        if self.shape != v[..2] {
            self.shape = [v[0], v[1]];
            self.build();
        }
        self.level.set(db_to_lin(v[2]));
        self.mix.set(v[3]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            let x = f.map(|v| v as f64);
            let mut y = [0.0; 2];
            for part in [&mut self.near, &mut self.far].into_iter().flatten() {
                let o = part.tick(x);
                y = [y[0] + o[0], y[1] + o[1]];
            }
            let dry = self.dry.tick(*f);
            let (g, m) = (self.level.next(), self.mix.next());
            // with no response chosen it passes the sound on
            let m = if self.near.is_some() { m } else { 0.0 };
            *f = std::array::from_fn(|c| blend(dry[c], y[c] * g, m));
        }
    }
}

// ------------------------------------------------------------------------------------------------ delays

const LONGEST_MS: f64 = 2000.0;

pub(super) struct Multitap {
    rate: f64,
    past: Past,
    side: Past,
    time: [Glide; 4],
    gain: [[Glide; 2]; 4],
    feedback: Glide,
    mix: Glide,
}

impl Multitap {
    pub fn new(rate: u32) -> Self {
        let len = (LONGEST_MS * 1e-3 * rate as f64) as usize + 8;
        Self {
            rate: rate as f64,
            past: Past::new(len),
            side: Past::new(len),
            time: std::array::from_fn(|_| Glide::over(rate, 0.05)),
            gain: std::array::from_fn(|_| std::array::from_fn(|_| Glide::new(rate))),
            feedback: Glide::new(rate),
            mix: Glide::new(rate),
        }
    }
}

impl RackFx for Multitap {
    fn set(&mut self, v: &[f64]) {
        for i in 0..4 {
            self.time[i].set((v[i * 3] * 1e-3 * self.rate - 1.0).max(1.0));
            let a = (v[i * 3 + 2] + 1.0) * FRAC_PI_4;
            self.gain[i][0].set(v[i * 3 + 1] * a.cos() * SQRT_2);
            self.gain[i][1].set(v[i * 3 + 1] * a.sin() * SQRT_2);
        }
        self.feedback.set(v[12]);
        self.mix.set(v[13]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            let mut y = [0.0; 2];
            let mut back = [0.0; 2];
            let mut last = 0.0;
            for (t, g) in self.time.iter_mut().zip(&mut self.gain) {
                let t = t.next();
                let x = [self.past.read(t), self.side.read(t)];
                for c in 0..2 {
                    y[c] += x[c] * g[c].next();
                }
                if t > last {
                    last = t;
                    back = x;
                }
            }
            let (fb, m) = (self.feedback.next(), self.mix.next());
            self.past.push(f[0] as f64 + back[0] * fb);
            self.side.push(f[1] as f64 + back[1] * fb);
            // the original stays whole and the echoes come in beside it, until the mix passes the middle
            let (dry, wet) = ((2.0 - 2.0 * m).min(1.0), (2.0 * m).min(1.0));
            *f = std::array::from_fn(|c| (f[c] as f64 * dry + y[c] * wet) as f32);
        }
    }
}

pub(super) struct Tape {
    rate: f64,
    past: [Past; 2],
    time: Glide,
    feedback: Glide,
    drift: Glide,
    drive: Glide,
    mix: Glide,
    wear: f64,
    dark: f64,
    dull: [f64; 2],
    thin: [f64; 2],
    hum: f64,
    wow: f64,
    flutter: f64,
}

impl Tape {
    pub fn new(rate: u32) -> Self {
        let past = || Past::new((1.6 * rate as f64) as usize);
        let g = || Glide::new(rate);
        Self {
            rate: rate as f64,
            past: [past(), past()],
            // a tape machine changes speed; it does not jump
            time: Glide::over(rate, 0.15),
            feedback: g(),
            drift: g(),
            drive: g(),
            mix: g(),
            wear: f64::NAN,
            dark: 1.0,
            dull: [0.0; 2],
            thin: [0.0; 2],
            hum: pole(rate as f64, 1.0 / (TAU * 90.0)),
            wow: 0.0,
            flutter: 0.0,
        }
    }
}

impl RackFx for Tape {
    fn set(&mut self, v: &[f64]) {
        self.time.set(v[0] * 1e-3 * self.rate);
        self.feedback.set(v[1]);
        if self.wear != v[2] {
            self.wear = v[2];
            let hz = 14_000.0 * (1800.0f64 / 14_000.0).powf(v[2]);
            self.dark = pole(self.rate, 1.0 / (TAU * hz));
        }
        self.drift.set(v[3]);
        self.drive.set(1.0 + 5.0 * v[4]);
        self.mix.set(v[5]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            self.wow = (self.wow + 0.6 / self.rate).fract();
            self.flutter = (self.flutter + 6.3 / self.rate).fract();
            let sway = 0.0012 * (TAU * self.wow).sin() + 0.00006 * (TAU * self.flutter).sin();
            let at = (self.time.next() + self.drift.next() * sway * self.rate - 1.0).max(1.0);
            let (fb, drive, m) = (self.feedback.next(), self.drive.next(), self.mix.next());
            let (dry, wet) = ((2.0 - 2.0 * m).min(1.0), (2.0 * m).min(1.0));
            for c in 0..2 {
                let y = self.past[c].read(at);
                // each time round it loses a little top and bottom, and a loud one is rounded off
                self.dull[c] = clean(self.dull[c] + (y - self.dull[c]) * self.dark);
                self.thin[c] = clean(self.thin[c] + (self.dull[c] - self.thin[c]) * self.hum);
                let y = self.dull[c] - self.thin[c];
                let x = f[c] as f64;
                self.past[c].push(((x + y * fb) * drive).tanh() / drive);
                f[c] = (x * dry + y * wet) as f32;
            }
        }
    }
}
