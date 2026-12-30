//! Modulation and distortion of the rack.

use super::eq::{Svf, SvfSet};
use super::{blend, clean, pole, Dice, Frame, Glide, Over, Past, RackFx, Wait, OVER_LATENCY};
use crate::db_to_lin;
use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};

// ------------------------------------------------------------------------------------------------ vibrato and tremolo

const SWAY_SECS: f64 = 0.02;

pub(super) struct Vibrato {
    rate: f64,
    past: [Past; 2],
    phase: f64,
    step: Glide,
    reach: Glide,
}

impl Vibrato {
    pub fn latency(rate: u32) -> usize {
        (SWAY_SECS * rate as f64) as usize
    }
    pub fn new(rate: u32) -> Self {
        let past = || Past::new(Self::latency(rate) * 2 + 8);
        Self {
            rate: rate as f64,
            past: [past(), past()],
            phase: 0.0,
            step: Glide::new(rate),
            reach: Glide::over(rate, 0.03),
        }
    }
}

impl RackFx for Vibrato {
    fn set(&mut self, v: &[f64]) {
        self.step.set(v[0] / self.rate);
        // how far the reading point must swing for the pitch to move this much at this speed
        let swing = (2f64.powf(v[1] / 1200.0) - 1.0) * self.rate / (TAU * v[0]);
        self.reach.set(swing.min(SWAY_SECS * self.rate - 4.0));
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        let middle = Self::latency(self.rate as u32) as f64;
        for f in buf {
            self.phase = (self.phase + self.step.next()).fract();
            let at = middle + self.reach.next() * (TAU * self.phase).sin();
            for (x, p) in f.iter_mut().zip(&mut self.past) {
                p.push(*x as f64);
                *x = p.read(at) as f32;
            }
        }
    }
}

pub(super) struct Tremolo {
    rate: f64,
    phase: f64,
    step: Glide,
    depth: Glide,
    square: Glide,
    spread: Glide,
}

impl Tremolo {
    pub fn new(rate: u32) -> Self {
        let g = || Glide::new(rate);
        Self {
            rate: rate as f64,
            phase: 0.0,
            step: g(),
            depth: g(),
            square: g(),
            spread: g(),
        }
    }
}

impl RackFx for Tremolo {
    fn set(&mut self, v: &[f64]) {
        self.step.set(v[0] / self.rate);
        self.depth.set(v[1]);
        self.square.set(v[2]);
        self.spread.set(v[3]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            let (d, s, w) = (self.depth.next(), self.square.next(), self.spread.next());
            // from a sine to nearly a switch
            let hard = 1e-3 + 12.0 * s * s;
            for (c, x) in f.iter_mut().enumerate() {
                let sine = (TAU * (self.phase + 0.5 * w * c as f64)).cos();
                let shape = (hard * sine).tanh() / hard.tanh();
                *x = (*x as f64 * (1.0 - d * (0.5 - 0.5 * shape))) as f32;
            }
            self.phase = (self.phase + self.step.next()).fract();
        }
    }
}

// ------------------------------------------------------------------------------------------------ ring modulator and frequency shifter

pub(super) struct RingMod {
    rate: f64,
    phase: f64,
    step: Glide,
    mix: Glide,
}

impl RingMod {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate as f64,
            phase: 0.0,
            step: Glide::new(rate),
            mix: Glide::new(rate),
        }
    }
}

impl RackFx for RingMod {
    fn set(&mut self, v: &[f64]) {
        self.step.set(v[0] / self.rate);
        self.mix.set(v[1]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            self.phase = (self.phase + self.step.next()).fract();
            let (tone, m) = ((TAU * self.phase).sin(), self.mix.next());
            *f = f.map(|x| blend(x, x as f64 * tone, m));
        }
    }
}

/// Two chains of all-passes whose outputs stay a quarter turn apart over almost the whole range of hearing.
const QUARTER: [[f64; 4]; 2] = [
    [
        0.692_387_8,
        0.936_065_432_295_9,
        0.988_229_522_686,
        0.998_748_845_273_7,
    ],
    [
        0.402_192_116_242_6,
        0.856_171_088_242,
        0.972_290_954_565_1,
        0.995_288_479_127_8,
    ],
];

#[derive(Clone, Copy, Default)]
struct Turner {
    x: [[[f64; 2]; 4]; 2],
    y: [[[f64; 2]; 4]; 2],
    held: f64,
}

impl Turner {
    #[inline]
    fn tick(&mut self, input: f64) -> [f64; 2] {
        let mut out = [input; 2];
        for (b, v) in out.iter_mut().enumerate() {
            for k in 0..4 {
                let a = QUARTER[b][k] * QUARTER[b][k];
                let (x, y) = (&mut self.x[b][k], &mut self.y[b][k]);
                let o = clean(a * (*v + y[1]) - x[1]);
                *x = [*v, x[0]];
                *y = [o, y[0]];
                *v = o;
            }
        }
        [std::mem::replace(&mut self.held, out[0]), out[1]]
    }
}

pub(super) struct FreqShift {
    rate: f64,
    turn: [Turner; 2],
    phase: f64,
    step: Glide,
    mix: Glide,
}

impl FreqShift {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate as f64,
            turn: Default::default(),
            phase: 0.0,
            step: Glide::new(rate),
            mix: Glide::new(rate),
        }
    }
}

impl RackFx for FreqShift {
    fn set(&mut self, v: &[f64]) {
        self.step.set(v[0] / self.rate);
        self.mix.set(v[1]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            self.phase = (self.phase + self.step.next()).rem_euclid(1.0);
            let (s, c) = (TAU * self.phase).sin_cos();
            let m = self.mix.next();
            for (x, t) in f.iter_mut().zip(&mut self.turn) {
                let [i, q] = t.tick(*x as f64);
                *x = blend(*x, i * c + q * s, m);
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ vocoder

const VOICES: usize = 20;

pub(super) struct Vocoder {
    rate: f64,
    v: [f64; 4],
    hear: [SvfSet; VOICES],
    speak: [SvfSet; VOICES],
    ears: [[Svf; 2]; VOICES],
    mouth: [[[Svf; 2]; VOICES]; 2],
    env: [f64; VOICES],
    follow: f64,
    step: Glide,
    breath: Glide,
    level: Glide,
    mix: Glide,
    phase: f64,
    dice: Dice,
}

impl Vocoder {
    pub fn new(rate: u32) -> Self {
        let g = || Glide::new(rate);
        Self {
            rate: rate as f64,
            v: [f64::NAN; 4],
            hear: [SvfSet::default(); VOICES],
            speak: [SvfSet::default(); VOICES],
            ears: Default::default(),
            mouth: [[[Svf::default(); 2]; VOICES]; 2],
            env: [0.0; VOICES],
            follow: 0.0,
            step: Glide::over(rate, 0.02),
            breath: g(),
            level: g(),
            mix: g(),
            phase: 0.0,
            dice: Dice::new(0x5eed),
        }
    }
}

impl RackFx for Vocoder {
    fn set(&mut self, v: &[f64]) {
        self.step.set(v[0] / self.rate);
        self.breath.set(v[1]);
        self.level.set(db_to_lin(v[4]));
        self.mix.set(v[5]);
        if self.v[2] != v[2] {
            self.follow = pole(self.rate, v[2] * 1e-3);
        }
        if self.v[3] != v[3] {
            let shift = 2f64.powf(v[3] / 12.0);
            for k in 0..VOICES {
                let hz = 90.0 * (10_000.0f64 / 90.0).powf(k as f64 / (VOICES - 1) as f64);
                self.hear[k] = SvfSet::new(self.rate, hz.min(self.rate * 0.45), 4.5);
                self.speak[k] = SvfSet::new(self.rate, (hz * shift).min(self.rate * 0.45), 4.5);
            }
        }
        self.v.copy_from_slice(&v[..4]);
    }
    fn process(&mut self, buf: &mut [Frame], key: Option<&[Frame]>) {
        for (n, f) in buf.iter_mut().enumerate() {
            let step = self.step.next();
            self.phase += step;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            // a sawtooth with its corner rounded over two samples, so it has no false tones
            let edge = |p: f64| {
                if p < step {
                    let t = p / step;
                    t + t - t * t - 1.0
                } else if p > 1.0 - step {
                    let t = (p - 1.0) / step;
                    t * t + t + t + 1.0
                } else {
                    0.0
                }
            };
            let saw = 2.0 * self.phase - 1.0 - edge(self.phase);
            let hiss = self.dice.roll() * 2.0 - 1.0;
            let b = self.breath.next();
            let carrier = match key {
                Some(k) => k[n].map(|x| x as f64 * 2.0),
                None => [saw * (1.0 - b) + hiss * b; 2],
            };
            let words = (f[0] as f64 + f[1] as f64) * 0.5;
            let mut y = [0.0; 2];
            for k in 0..VOICES {
                let a = self.ears[k][0].tick(&self.hear[k], words)[1];
                let a = self.ears[k][1].tick(&self.hear[k], a)[1].abs();
                self.env[k] = clean(self.env[k] + (a - self.env[k]) * self.follow);
                for c in 0..2 {
                    let m = &mut self.mouth[c][k];
                    let s = m[0].tick(&self.speak[k], carrier[c])[1];
                    y[c] += m[1].tick(&self.speak[k], s)[1] * self.env[k];
                }
            }
            let (g, m) = (self.level.next() * 10.0, self.mix.next());
            *f = std::array::from_fn(|c| blend(f[c], y[c] * g, m));
        }
    }
}

// ------------------------------------------------------------------------------------------------ drive

/// Takes away what an uneven curve adds at 0 Hz.
#[derive(Clone, Copy, Default)]
struct NoDc {
    x: f64,
    y: f64,
}

impl NoDc {
    #[inline]
    fn tick(&mut self, x: f64, keep: f64) -> f64 {
        self.y = clean(x - self.x + keep * self.y);
        self.x = x;
        self.y
    }
}

pub(super) struct Drive {
    rate: f64,
    kind: usize,
    over: Over,
    dry: Wait,
    gain: Glide,
    points: [Glide; 4],
    hz: f64,
    tone: SvfSet,
    tones: [Svf; 2],
    dc: [NoDc; 2],
    out: Glide,
    mix: Glide,
}

impl Drive {
    pub fn new(rate: u32) -> Self {
        let g = || Glide::new(rate);
        Self {
            rate: rate as f64,
            kind: 0,
            over: Over::new(0.0),
            dry: Wait::new(OVER_LATENCY),
            gain: g(),
            points: [g(), g(), g(), g()],
            hz: f64::NAN,
            tone: SvfSet::default(),
            tones: Default::default(),
            dc: Default::default(),
            out: g(),
            mix: g(),
        }
    }
}

/// A curve through 0 and four points a quarter apart, without overshoot between them; it holds past the last.
fn bent(p: &[f64; 4], x: f64) -> f64 {
    let a = (x.abs() * 4.0).min(4.0);
    let i = (a as usize).min(3);
    let at = |i: usize| if i == 0 { 0.0 } else { p[(i - 1).min(3)] };
    let (lo, hi) = (at(i), at(i + 1));
    // slopes that never pass the smaller neighbour keep the curve between its points
    let slope = |k: usize| {
        let (d, e) = if k == 0 {
            (at(1), at(1))
        } else {
            (at(k) - at(k - 1), at(k + 1) - at(k))
        };
        if k >= 4 || d * e <= 0.0 {
            0.0
        } else {
            2.0 * d * e / (d + e)
        }
    };
    let (m0, m1, t) = (slope(i), slope(i + 1), a - i as f64);
    let (t2, t3) = (t * t, t * t * t);
    let y = (2.0 * t3 - 3.0 * t2 + 1.0) * lo
        + (t3 - 2.0 * t2 + t) * m0
        + (3.0 * t2 - 2.0 * t3) * hi
        + (t3 - t2) * m1;
    y * x.signum()
}

impl RackFx for Drive {
    fn set(&mut self, v: &[f64]) {
        self.kind = v[0] as usize;
        self.gain.set(db_to_lin(v[1]));
        if v[2] != self.hz {
            self.hz = v[2];
            self.tone = SvfSet::new(self.rate, v[2].min(self.rate * 0.45), FRAC_1_SQRT_2);
        }
        for (p, v) in self.points.iter_mut().zip(&v[3..7]) {
            p.set(*v);
        }
        self.out.set(db_to_lin(v[7]));
        self.mix.set(v[8]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        let keep = 1.0 - TAU * 8.0 / self.rate;
        for f in buf {
            let (g, o, m) = (self.gain.next(), self.out.next(), self.mix.next());
            let p: [f64; 4] = std::array::from_fn(|i| self.points[i].next());
            let dry = self.dry.tick(*f);
            for c in 0..2 {
                let x = f[c] as f64 * g;
                let y = match self.kind {
                    // one side gives in before the other, as in a valve
                    0 => self.over.tick(c, x, |x| {
                        ((x + 0.2).tanh() - 0.197_375_3) * if x > 0.0 { 1.1 } else { 0.95 }
                    }),
                    1 => self.over.tick(c, x, |x| {
                        // off its middle, so one half lasts longer than the other: that is where the even harmonics come from
                        let f = |x: f64| {
                            let y = 1.0 - (-(x * 4.0).abs()).exp();
                            if x > 0.0 {
                                y
                            } else {
                                -0.8 * y
                            }
                        };
                        f(x + 0.12) - f(0.12)
                    }),
                    _ => self.over.tick(c, x, |x| bent(&p, x)),
                };
                let y = self.dc[c].tick(y, keep);
                let y = self.tones[c].tick(&self.tone, y)[0] * o;
                f[c] = blend(dry[c], y, m);
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ bitcrusher

pub(super) struct Crusher {
    rate: f64,
    levels: Glide,
    step: Glide,
    mix: Glide,
    phase: f64,
    held: [f64; 2],
}

impl Crusher {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate as f64,
            levels: Glide::new(rate),
            step: Glide::new(rate),
            mix: Glide::new(rate),
            phase: 1.0,
            held: [0.0; 2],
        }
    }
}

impl RackFx for Crusher {
    fn set(&mut self, v: &[f64]) {
        self.levels.set(2f64.powf(v[0] - 1.0));
        self.step.set((v[1] / self.rate).min(1.0));
        self.mix.set(v[2]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            let (l, m) = (self.levels.next(), self.mix.next());
            self.phase += self.step.next();
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                self.held = f.map(|x| (x as f64 * l).round() / l);
            }
            *f = std::array::from_fn(|c| blend(f[c], self.held[c], m));
        }
    }
}

// ------------------------------------------------------------------------------------------------ exciter

pub(super) struct Exciter {
    rate: f64,
    hz: f64,
    set: SvfSet,
    before: [Svf; 2],
    after: [Svf; 2],
    over: Over,
    dry: Wait,
    amount: Glide,
    even: Glide,
}

impl Exciter {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate as f64,
            hz: f64::NAN,
            set: SvfSet::default(),
            before: Default::default(),
            after: Default::default(),
            over: Over::new(0.0),
            dry: Wait::new(OVER_LATENCY),
            amount: Glide::new(rate),
            even: Glide::new(rate),
        }
    }
}

impl RackFx for Exciter {
    fn set(&mut self, v: &[f64]) {
        if v[0] != self.hz {
            self.hz = v[0];
            self.set = SvfSet::new(self.rate, v[0], FRAC_1_SQRT_2);
        }
        self.amount.set(v[1]);
        self.even.set(v[2]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            let (a, e) = (self.amount.next(), self.even.next());
            let dry = self.dry.tick(*f);
            for c in 0..2 {
                let high = self.before[c].tick(&self.set, f[c] as f64)[2];
                // only what the curve adds: its harmonics, without the part that was there already
                let new = self.over.tick(c, high, |x| {
                    let d = x * 6.0;
                    let odd = d.tanh();
                    odd * (1.0 - e) + (d.abs().min(PI) * odd.abs() * 0.7) * e
                });
                let new = self.after[c].tick(&self.set, new)[2];
                f[c] = (dry[c] as f64 + new * a * 0.35) as f32;
            }
        }
    }
}
