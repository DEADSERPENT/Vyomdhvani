//! Dynamics of the rack.

use super::eq::{Svf, SvfSet};
use super::{blend, clean, pole, Frame, Glide, Over, RackFx, Wait};
use crate::fx::{CompSettings, Compressor};
use crate::{db_to_lin, lin_to_db, Limiter, Lr4};

fn db_of(x: f64) -> f64 {
    lin_to_db(x.max(1e-9))
}

pub(super) fn ahead(rate: u32, v: &[f64]) -> usize {
    (v.get(7).copied().unwrap_or(0.0) * 1e-3 * rate as f64).round() as usize
}

// ------------------------------------------------------------------------------------------------ compressor and expander

pub(super) struct Dynamics {
    rate: f64,
    v: [f64; 14],
    ahead: usize,
    wait: Wait,
    cut: [SvfSet; 2],
    ears: [[Svf; 2]; 2],
    env: [f64; 2],
    fall: f64,
    attack: f64,
    release: f64,
    gain: [f64; 2],
    makeup: Glide,
    mix: Glide,
}

impl Dynamics {
    pub fn new(rate: u32, v: &[f64]) -> Self {
        let ahead = ahead(rate, v);
        Self {
            rate: rate as f64,
            v: [f64::NAN; 14],
            ahead,
            wait: Wait::new(ahead),
            cut: Default::default(),
            ears: Default::default(),
            env: [0.0; 2],
            fall: (-1.0 / (0.01 * rate as f64)).exp(),
            attack: 0.0,
            release: 0.0,
            gain: [0.0; 2],
            makeup: Glide::new(rate),
            mix: Glide::new(rate),
        }
    }

    /// Where the gain goes for a level, dB.
    fn curve(&self, level: f64) -> f64 {
        let [mode, threshold, ratio, range, knee] = [0, 1, 2, 3, 4].map(|i| self.v[i]);
        // how far past the threshold, rounded over the knee
        let past = |d: f64| {
            if 2.0 * d.abs() <= knee && knee > 0.0 {
                (d + knee / 2.0).powi(2) / (2.0 * knee)
            } else {
                d.max(0.0)
            }
        };
        let (over, under) = (past(level - threshold), past(threshold - level));
        match mode as u8 {
            0 => -(over * (1.0 - 1.0 / ratio)).min(range),
            1 => -(under * (ratio - 1.0)).min(range),
            // silence is left alone: there is nothing in it to bring up
            2 => {
                (under * (1.0 - 1.0 / ratio)).min(range) * ((level + 100.0) / 20.0).clamp(0.0, 1.0)
            }
            _ => (over * (ratio - 1.0)).min(range),
        }
    }
}

impl RackFx for Dynamics {
    fn set(&mut self, v: &[f64]) {
        self.makeup.set(db_to_lin(v[12]));
        self.mix.set(v[13]);
        if v[5] != self.v[5] || v[6] != self.v[6] {
            self.attack = pole(self.rate, v[5] * 1e-3);
            self.release = pole(self.rate, v[6] * 1e-3);
        }
        for (k, i) in [9, 10].into_iter().enumerate() {
            if v[i] != self.v[i] {
                self.cut[k] = SvfSet::new(self.rate, v[i], std::f64::consts::FRAC_1_SQRT_2);
            }
        }
        self.v.copy_from_slice(&v[..14]);
        let now = ahead(self.rate as u32, v);
        if now != self.ahead {
            self.ahead = now;
            self.wait = Wait::new(now);
        }
    }
    fn process(&mut self, buf: &mut [Frame], key: Option<&[Frame]>) {
        let (link, listen) = (self.v[8], self.v[11] > 0.5);
        let (low, high) = (self.v[9] > 20.0, self.v[10] < 20_000.0);
        // the attack is the way the gain goes when the level rises
        let falls = matches!(self.v[0] as u8, 0 | 2);
        for (n, f) in buf.iter_mut().enumerate() {
            let mut heard = key.map_or(*f, |k| k[n]).map(|x| x as f64);
            for (h, ears) in heard.iter_mut().zip(&mut self.ears) {
                if low {
                    *h = ears[0].tick(&self.cut[0], *h)[2];
                }
                if high {
                    *h = ears[1].tick(&self.cut[1], *h)[0];
                }
            }
            for (e, h) in self.env.iter_mut().zip(heard) {
                *e = h.abs().max(*e * self.fall);
            }
            let both = self.env[0].max(self.env[1]);
            let level = self.env.map(|e| db_of(e + (both - e) * link));
            let target = level.map(|l| self.curve(l));
            for (g, t) in self.gain.iter_mut().zip(target) {
                let c = if (t < *g) == falls {
                    self.attack
                } else {
                    self.release
                };
                *g = clean(*g + (t - *g) * c);
            }
            let dry = self.wait.tick(*f);
            let (up, m) = (self.makeup.next(), self.mix.next());
            *f = if listen {
                heard.map(|h| h as f32)
            } else {
                std::array::from_fn(|c| {
                    blend(dry[c], dry[c] as f64 * db_to_lin(self.gain[c]) * up, m)
                })
            };
        }
    }
    fn reduction_db(&self) -> f32 {
        self.gain[0].min(self.gain[1]).min(0.0) as f32
    }
}

// ------------------------------------------------------------------------------------------------ multiband

pub(super) struct Multiband {
    rate: u32,
    v: [f64; 17],
    split: [[Lr4; 3]; 2],
    /// The other branch goes through the split it does not have, so both sides of the tree turn the phase alike and add up flat.
    even: [[Lr4; 2]; 2],
    comps: [Compressor; 4],
    gains: [Glide; 4],
}

impl Multiband {
    pub fn new(rate: u32) -> Self {
        let l = || Lr4::new(rate, 1000.0);
        Self {
            rate,
            v: [f64::NAN; 17],
            split: std::array::from_fn(|_| std::array::from_fn(|_| l())),
            even: std::array::from_fn(|_| std::array::from_fn(|_| l())),
            comps: std::array::from_fn(|_| Compressor::new(rate, 2)),
            gains: std::array::from_fn(|_| Glide::new(rate)),
        }
    }
}

impl RackFx for Multiband {
    fn set(&mut self, v: &[f64]) {
        if v[..3] != self.v[..3] {
            // splits keep their order, whatever the knobs say
            let x1 = v[0];
            let x2 = v[1].max(x1 * 1.5);
            let x3 = v[2].max(x2 * 1.5).min(self.rate as f64 * 0.45);
            for c in 0..2 {
                for (s, f) in self.split[c].iter_mut().zip([x1, x2, x3]) {
                    s.set_freq(self.rate, f);
                }
                self.even[c][0].set_freq(self.rate, x3);
                self.even[c][1].set_freq(self.rate, x1);
            }
        }
        for b in 0..4 {
            let k = 3 + b * 3;
            self.gains[b].set(db_to_lin(v[k + 2]));
            if v[k..k + 2] != self.v[k..k + 2] || v[15..17] != self.v[15..17] {
                self.comps[b].set(&CompSettings {
                    enabled: true,
                    threshold_db: v[k] as f32,
                    ratio: v[k + 1] as f32,
                    attack_ms: v[15] as f32,
                    release_ms: v[16] as f32,
                    knee_db: 6.0,
                    makeup_db: 0.0,
                });
            }
        }
        self.v.copy_from_slice(&v[..17]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            let mut bands = [[0.0f32; 2]; 4];
            for c in 0..2 {
                let (s, e) = (&mut self.split[c], &mut self.even[c]);
                let (low, high) = s[1].tick(f[c] as f64);
                let (a, b) = e[0].tick(low);
                let (b1, b2) = s[0].tick(a + b);
                let (a, b) = e[1].tick(high);
                let (b3, b4) = s[2].tick(a + b);
                for (band, x) in bands.iter_mut().zip([b1, b2, b3, b4]) {
                    band[c] = x as f32;
                }
            }
            let mut y = [0.0f64; 2];
            for ((band, comp), gain) in bands.iter_mut().zip(&mut self.comps).zip(&mut self.gains) {
                comp.process_block(band);
                let g = gain.next();
                for (y, x) in y.iter_mut().zip(band) {
                    *y += *x as f64 * g;
                }
            }
            *f = y.map(|v| v as f32);
        }
    }
    fn reduction_db(&self) -> f32 {
        self.comps
            .iter()
            .fold(0.0, |m, c| c.gain_reduction_db().min(m)) as f32
    }
}

// ------------------------------------------------------------------------------------------------ de-esser

pub(super) struct DeEsser {
    rate: u32,
    v: [f64; 4],
    /// What it listens to.
    split: [Lr4; 2],
    /// What it turns down: a shelf that is the signal itself while it is flat.
    shelf: SvfSet,
    act: [Svf; 2],
    env: f64,
    gain: f64,
    fall: f64,
    attack: f64,
    release: f64,
}

impl DeEsser {
    pub fn new(rate: u32) -> Self {
        let r = rate as f64;
        Self {
            rate,
            v: [f64::NAN; 4],
            split: std::array::from_fn(|_| Lr4::new(rate, 6000.0)),
            shelf: SvfSet::new(r, 4500.0, std::f64::consts::FRAC_1_SQRT_2),
            act: Default::default(),
            env: 0.0,
            gain: 0.0,
            fall: (-1.0 / (0.004 * r)).exp(),
            attack: pole(r, 0.0005),
            release: pole(r, 0.04),
        }
    }
}

impl RackFx for DeEsser {
    fn set(&mut self, v: &[f64]) {
        if v[0] != self.v[0] {
            // split somewhat under it, so what is there goes to the upper side whole
            let f = (v[0] * 0.75).min(self.rate as f64 * 0.45);
            self.split.iter_mut().for_each(|s| s.set_freq(self.rate, f));
            self.shelf = SvfSet::new(self.rate as f64, f, std::f64::consts::FRAC_1_SQRT_2);
        }
        self.v.copy_from_slice(&v[..4]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        let [_, threshold, range, listen] = self.v;
        for f in buf {
            let parts: [(f64, f64); 2] = std::array::from_fn(|c| self.split[c].tick(f[c] as f64));
            let level = parts[0].1.abs().max(parts[1].1.abs());
            self.env = level.max(self.env * self.fall);
            let target = -((db_of(self.env) - threshold).max(0.0) * 0.75).min(range);
            let c = if target < self.gain {
                self.attack
            } else {
                self.release
            };
            self.gain = clean(self.gain + (target - self.gain) * c);
            let g = db_to_lin(self.gain);
            for (c, x) in f.iter_mut().enumerate() {
                let [low, band, high] = self.act[c].tick(&self.shelf, *x as f64);
                *x = if listen > 0.5 {
                    parts[c].1 as f32
                } else {
                    (low + band * g.sqrt() + high * g) as f32
                };
            }
        }
    }
    fn reduction_db(&self) -> f32 {
        self.gain as f32
    }
}

// ------------------------------------------------------------------------------------------------ transient designer

/// Compares a quick follower with a slow one: where the quick one leads is a hit, where the slow one lags behind is what rings after.
pub(super) struct Transient {
    v: [f64; 2],
    quick: f64,
    slow: f64,
    short: f64,
    long: f64,
    gain: f64,
    up: [f64; 2],
    down: [f64; 2],
    ease: f64,
    out: Glide,
}

impl Transient {
    pub fn new(rate: u32) -> Self {
        let r = rate as f64;
        Self {
            v: [0.0; 2],
            quick: 0.0,
            slow: 0.0,
            short: 0.0,
            long: 0.0,
            gain: 0.0,
            up: [pole(r, 0.0005), pole(r, 0.02)],
            down: [pole(r, 0.03), pole(r, 0.4)],
            ease: pole(r, 0.0003),
            out: Glide::new(rate),
        }
    }
}

impl RackFx for Transient {
    fn set(&mut self, v: &[f64]) {
        self.v = [v[0], v[1]];
        self.out.set(db_to_lin(v[2]));
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        let [up_quick, up_slow] = self.up;
        let [down_short, down_long] = self.down;
        for f in buf {
            let x = f[0].abs().max(f[1].abs()) as f64;
            let go = |e: &mut f64, up: f64, down: f64| {
                let c = if x > *e { up } else { down };
                *e = clean(*e + (x - *e) * c);
            };
            go(&mut self.quick, up_quick, down_short);
            go(&mut self.slow, up_slow, down_short);
            go(&mut self.short, up_quick, down_short);
            go(&mut self.long, up_quick, down_long);
            // a floor 80 dB down keeps hiss from counting as a hit
            let apart =
                |a: f64, b: f64| ((db_of(a + 1e-4) - db_of(b + 1e-4)) / 9.0).clamp(0.0, 1.0);
            let target =
                self.v[0] * apart(self.quick, self.slow) + self.v[1] * apart(self.long, self.short);
            self.gain += (target - self.gain) * self.ease;
            let g = db_to_lin(self.gain) * self.out.next();
            *f = f.map(|v| (v as f64 * g) as f32);
        }
    }
}

// ------------------------------------------------------------------------------------------------ clipper and maximizer

pub(super) struct Clipper {
    rate: u32,
    over: Over,
    /// Filtering back down swings a little past the ceiling. Cutting that off would bring the false tones back; this holds it.
    hold: Limiter,
    /// The last point of each side against the ceiling, and the area under the curve up to it.
    last: [[f64; 2]; 2],
    drive: Glide,
    ceiling: Glide,
    soft: Glide,
}

impl Clipper {
    fn holder(rate: u32) -> Limiter {
        Limiter::new(rate, 2, -1.0, 1.0, 20.0)
    }
    pub fn latency(rate: u32) -> usize {
        super::OVER_LATENCY + limiter_latency(rate, 1.0)
    }
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            over: Over::new(0.5),
            hold: Self::holder(rate),
            last: [[0.0; 2]; 2],
            drive: Glide::new(rate),
            ceiling: Glide::new(rate),
            soft: Glide::new(rate),
        }
    }
}

impl RackFx for Clipper {
    fn set(&mut self, v: &[f64]) {
        self.drive.set(db_to_lin(v[0]));
        self.ceiling.set(db_to_lin(v[1]));
        self.hold.set_ceiling_db(v[1]);
        self.hold.set_release_ms(self.rate, 20.0);
        self.soft.set(v[2]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf.iter_mut() {
            let (d, c, s) = (self.drive.next(), self.ceiling.next(), self.soft.next());
            // straight up to `knee`, then rounded into the ceiling
            let knee = 1.0 - 0.9 * s;
            let bend = 1.0 - knee;
            let curve = |x: f64| {
                let a = x.abs();
                let y = if a <= knee {
                    a
                } else if bend < 1e-6 {
                    1.0
                } else {
                    knee + bend * ((a - knee) / bend).tanh()
                };
                y.copysign(x)
            };
            let area = |x: f64| {
                let a = x.abs();
                if a <= knee {
                    return a * a / 2.0;
                }
                let over = a - knee;
                let round = if bend < 1e-6 {
                    over * bend
                } else {
                    // ln cosh, in a form that does not run over
                    let t = over / bend;
                    bend * bend * (t + (-2.0 * t).exp().ln_1p() - std::f64::consts::LN_2)
                };
                knee * knee / 2.0 + knee * over + round
            };
            for (side, x) in f.iter_mut().enumerate() {
                let last = &mut self.last[side];
                // The mean of the curve between two points and not its value at one: a hard corner has harmonics without end, and
                // this takes down those that even four times the rate cannot hold (Parker and others, 2016).
                let y = self.over.tick(side, *x as f64 * d / c, |x| {
                    let now = [x, area(x)];
                    let was = std::mem::replace(last, now);
                    let step = x - was[0];
                    if step.abs() < 1e-5 {
                        curve((x + was[0]) / 2.0)
                    } else {
                        (now[1] - was[1]) / step
                    }
                });
                *x = (y * c) as f32;
            }
        }
        self.hold.process(buf.as_flattened_mut());
    }
}

const MAX_AHEAD_MS: f64 = 4.0;

/// As the limiter works it out: its window and half of its interpolation.
fn limiter_latency(rate: u32, ahead_ms: f64) -> usize {
    ((ahead_ms * 0.001 * rate as f64).round() as usize).max(2) + crate::TP_TAPS - 1
}

pub(super) struct Maximizer {
    rate: u32,
    gain: Glide,
    limiter: Limiter,
}

impl Maximizer {
    fn limiter(rate: u32) -> Limiter {
        Limiter::new(rate, 2, -1.0, MAX_AHEAD_MS, 80.0)
    }
    pub fn latency(rate: u32) -> usize {
        limiter_latency(rate, MAX_AHEAD_MS)
    }
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            gain: Glide::new(rate),
            limiter: Self::limiter(rate),
        }
    }
}

impl RackFx for Maximizer {
    fn set(&mut self, v: &[f64]) {
        self.gain.set(db_to_lin(v[0]));
        self.limiter.set_ceiling_db(v[1]);
        self.limiter.set_release_ms(self.rate, v[2]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf.iter_mut() {
            let g = self.gain.next();
            *f = f.map(|x| (x as f64 * g) as f32);
        }
        self.limiter.process(buf.as_flattened_mut());
    }
    fn reduction_db(&self) -> f32 {
        -self.limiter.gain_reduction_db.abs() as f32
    }
}

// ------------------------------------------------------------------------------------------------ automatic gain

pub(super) struct AutoGain {
    rate: f64,
    v: [f64; 4],
    power: f64,
    hear: f64,
    move_: f64,
    gain: f64,
    guard: f64,
}

impl AutoGain {
    pub fn new(rate: u32) -> Self {
        let r = rate as f64;
        Self {
            rate: r,
            v: [f64::NAN; 4],
            power: 0.0,
            hear: pole(r, 0.3),
            move_: 0.0,
            gain: 0.0,
            guard: 0.0,
        }
    }
}

impl RackFx for AutoGain {
    fn set(&mut self, v: &[f64]) {
        if v[2] != self.v[2] {
            self.move_ = pole(self.rate, v[2]);
        }
        self.v.copy_from_slice(&v[..4]);
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        let [target, most, _, floor] = self.v;
        for f in buf {
            let [l, r] = f.map(|v| v as f64);
            self.power = clean(self.power + ((l * l + r * r) * 0.5 - self.power) * self.hear);
            let level = db_of(self.power.sqrt());
            // in a pause the gain stays where it is, so the noise of the room does not come up
            if level > floor {
                self.gain += ((target - level).clamp(-most, most) - self.gain) * self.move_;
            }
            // a sudden peak is held at full scale rather than sent over it
            let g = db_to_lin(self.gain);
            let peak = l.abs().max(r.abs()) * g;
            let need = if peak > 0.98 {
                lin_to_db(0.98 / peak)
            } else {
                0.0
            };
            self.guard = need.min(self.guard + (0.0 - self.guard) * self.hear);
            let g = g * db_to_lin(self.guard);
            *f = [(l * g) as f32, (r * g) as f32];
        }
    }
    fn reduction_db(&self) -> f32 {
        (self.gain + self.guard).min(0.0) as f32
    }
}
