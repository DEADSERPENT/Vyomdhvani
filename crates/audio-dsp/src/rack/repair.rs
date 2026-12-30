//! Repair: steady noise, clicks, crackle and clipped peaks.
//!
//! Damage is mended with a model of the sound around it (a linear predictor): the missing samples are those that fit what comes
//! before and after best (Janssen, Veldhuis and Vries, 1986). Samples that are not damaged are not touched.

use super::{Frame, Glide, RackFx, Spectra};
use crate::db_to_lin;

// ------------------------------------------------------------------------------------------------ noise

/// The lowest level each part of the spectrum falls to is looked for over this many stretches of frames.
const STRETCHES: usize = 8;

pub(super) struct Denoise {
    spectra: Spectra,
    hush: Hush,
}

struct Hush {
    floor: f64,
    sense: f64,
    listen: bool,
    level: Vec<f64>,
    lows: Vec<[f64; STRETCHES]>,
    prior: Vec<f64>,
    frames: usize,
    per: usize,
}

impl Denoise {
    pub fn size(rate: u32) -> usize {
        match rate {
            0..=50_000 => 2048,
            50_001..=100_000 => 4096,
            _ => 8192,
        }
    }
    pub fn new(rate: u32) -> Self {
        let n = Self::size(rate);
        let bins = n / 2 + 1;
        Self {
            spectra: Spectra::new(n, 1),
            hush: Hush {
                floor: 1.0,
                sense: 1.0,
                listen: false,
                level: vec![0.0; bins],
                lows: vec![[f64::MAX; STRETCHES]; bins],
                prior: vec![0.0; bins],
                frames: 0,
                // the stretches together come to two seconds
                per: ((2.0 * rate as f64 / (n / 4) as f64 / STRETCHES as f64) as usize).max(1),
            },
        }
    }
}

impl Hush {
    fn run(&mut self, b: &mut [super::Bins; 2]) {
        let at = self.frames / self.per % STRETCHES;
        let turn = self.frames.is_multiple_of(self.per);
        // until it has heard enough to tell noise from sound it changes nothing
        let ready = self.frames >= 12;
        for k in 0..self.level.len() {
            let p: f64 = (0..2)
                .map(|c| b[c].re[k].powi(2) + b[c].im[k].powi(2))
                .sum();
            let l = &mut self.level[k];
            *l = if self.frames == 0 {
                p
            } else {
                *l * 0.85 + p * 0.15
            };
            let lows = &mut self.lows[k];
            if turn {
                lows[at] = f64::MAX;
            }
            lows[at] = lows[at].min(*l);
            // the lowest of many is under the average by about this much
            let noise = lows.iter().fold(f64::MAX, |m, v| m.min(*v)) * 1.9 * self.sense;
            let snr = p / noise.max(1e-20);
            let guess = 0.96 * self.prior[k] + 0.04 * (snr - 1.0).max(0.0);
            let g = guess / (1.0 + guess);
            self.prior[k] = g * g * snr;
            let g = if ready { g.max(self.floor) } else { 1.0 };
            let g = if self.listen { 1.0 - g } else { g };
            for side in b.iter_mut() {
                side.re[k] *= g;
                side.im[k] *= g;
            }
        }
        self.frames += 1;
    }
}

impl RackFx for Denoise {
    fn set(&mut self, v: &[f64]) {
        self.hush.floor = db_to_lin(-v[0]);
        self.hush.sense = 10f64.powf(v[1] / 10.0);
        self.hush.listen = v[2] > 0.5;
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        let Self { spectra, hush } = self;
        for f in buf {
            *f = spectra.tick(*f, |b| hush.run(b)).map(|v| v as f32);
        }
    }
}

// ------------------------------------------------------------------------------------------------ mending

const BEFORE: usize = 1024;
const WORK: usize = 1024;
const AFTER: usize = 512;
const ALL: usize = BEFORE + WORK + AFTER;
pub(super) const LATENCY: usize = WORK + AFTER;
const ORDER: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    Click,
    Crackle,
    Clip,
}

pub(super) struct Mend {
    fault: Fault,
    /// What was, what is worked on now, and what comes; mended as it goes.
    sound: [Vec<f64>; 2],
    ready: [Vec<f64>; 2],
    fill: usize,
    window: Vec<f64>,
    amount: f64,
    listen: bool,
    out: Glide,
}

impl Mend {
    pub fn new(rate: u32, fault: Fault) -> Self {
        Self {
            fault,
            sound: [vec![0.0; ALL], vec![0.0; ALL]],
            ready: [vec![0.0; WORK], vec![0.0; WORK]],
            fill: 0,
            window: (0..ALL)
                .map(|i| {
                    (std::f64::consts::PI * (i as f64 + 0.5) / ALL as f64)
                        .sin()
                        .powi(2)
                })
                .collect(),
            amount: 0.5,
            listen: false,
            out: Glide::new(rate),
        }
    }

    fn turn_over(&mut self) {
        for c in 0..2 {
            let x = &mut self.sound[c];
            let was: Vec<f64> = x[BEFORE..BEFORE + WORK].to_vec();
            mend(self.fault, self.amount, &self.window, x);
            for (i, r) in self.ready[c].iter_mut().enumerate() {
                *r = if self.listen {
                    was[i] - x[BEFORE + i]
                } else {
                    x[BEFORE + i]
                };
            }
            x.copy_within(WORK.., 0);
        }
    }
}

impl RackFx for Mend {
    fn set(&mut self, v: &[f64]) {
        self.amount = if self.fault == Fault::Clip {
            db_to_lin(v[0])
        } else {
            v[0]
        };
        self.listen = self.fault != Fault::Clip && v[1] > 0.5;
        self.out.set(if self.fault == Fault::Clip {
            db_to_lin(v[1])
        } else {
            1.0
        });
    }
    fn process(&mut self, buf: &mut [Frame], _: Option<&[Frame]>) {
        for f in buf {
            let g = self.out.next();
            for c in 0..2 {
                self.sound[c][ALL - WORK + self.fill] = f[c] as f64;
                f[c] = (self.ready[c][self.fill] * g) as f32;
            }
            self.fill += 1;
            if self.fill == WORK {
                self.fill = 0;
                self.turn_over();
            }
        }
    }
}

fn mend(fault: Fault, amount: f64, window: &[f64], x: &mut [f64]) {
    let loud = x.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    if loud < 1e-5 || (fault == Fault::Clip && loud < amount * 0.98) {
        return;
    }
    let was = (fault == Fault::Clip).then(|| x.to_vec());
    // the damage is also in the model of the sound; a second look, with most of it gone, does better
    let mut hurt = Vec::new();
    for round in 0..2 {
        let Some(a) = predictor(window, x) else {
            return;
        };
        if fault != Fault::Clip {
            hurt = odd_ones(fault, amount, &a, x);
        } else if round == 0 {
            hurt = clipped(amount, x);
        }
        if hurt.is_empty() {
            return;
        }
        fill_in(&a, x, &hurt);
        if let Some(was) = &was {
            // a peak that was cut off can only have been higher
            for &i in &hurt {
                if x[i] * was[i].signum() < was[i].abs() {
                    x[i] = was[i];
                }
            }
        }
    }
}

/// The filter that takes out of a sound all that could be foretold from what came before it. The first number is 1.
fn predictor(window: &[f64], x: &[f64]) -> Option<[f64; ORDER + 1]> {
    let w: Vec<f64> = x.iter().zip(window).map(|(x, w)| x * w).collect();
    let mut r = [0.0; ORDER + 1];
    for (k, r) in r.iter_mut().enumerate() {
        *r = w[k..].iter().zip(&w).map(|(a, b)| a * b).sum();
    }
    if r[0] <= 1e-12 {
        return None;
    }
    r[0] *= 1.0 + 1e-9;
    let mut a = [0.0; ORDER + 1];
    a[0] = 1.0;
    let mut e = r[0];
    for i in 1..=ORDER {
        let k = -(0..i).map(|j| a[j] * r[i - j]).sum::<f64>() / e;
        let was = a;
        for j in 1..=i {
            a[j] = was[j] + k * was[i - j];
        }
        e *= 1.0 - k * k;
        if e <= r[0] * 1e-13 {
            break;
        }
    }
    Some(a)
}

/// Frames that do not follow from what came before: far more surprising than the rest.
fn odd_ones(fault: Fault, amount: f64, a: &[f64], x: &[f64]) -> Vec<usize> {
    let surprise = |i: usize| (0..=ORDER).map(|k| a[k] * x[i - k]).sum::<f64>().abs();
    let e: Vec<f64> = (0..ALL)
        .map(|i| if i < ORDER { 0.0 } else { surprise(i) })
        .collect();
    let mut sorted = e[ORDER..].to_vec();
    let mid = sorted.len() / 2;
    let usual = *sorted.select_nth_unstable_by(mid, f64::total_cmp).1 / 0.6745;
    let (limit, wide, longest) = match fault {
        Fault::Click => (30.0 * (6.0f64 / 30.0).powf(amount), 5, 110),
        _ => (12.0 * (3.0f64 / 12.0).powf(amount), 1, 14),
    };
    let limit = usual.max(1e-7) * limit;
    let mut out: Vec<usize> = Vec::new();
    let mut i = BEFORE;
    while i < BEFORE + WORK {
        if e[i] <= limit {
            i += 1;
            continue;
        }
        // from the first surprise to the last with no long quiet between them
        let (from, mut to) = (i, i);
        while let Some(next) = (to + 1..=(to + 2 * wide + 2).min(ALL - ORDER - 8))
            .rev()
            .find(|j| e[*j] > limit)
        {
            to = next;
        }
        i = to + 1;
        // a click is short. What goes on longer is a drum or a consonant, and stays.
        if to - from < longest {
            let start = from
                .saturating_sub(wide)
                .max(out.last().map_or(0, |l| l + 1));
            out.extend(start..(to + wide + 1).min(ALL - ORDER));
        }
    }
    out
}

fn clipped(level: f64, x: &[f64]) -> Vec<usize> {
    let at = level * 0.985;
    let over = |i: usize| x[i].abs() >= at;
    (BEFORE..ALL - ORDER)
        .filter(|&i| {
            over(i)
                && ((over(i - 1) && x[i] * x[i - 1] > 0.0)
                    || (over(i + 1) && x[i] * x[i + 1] > 0.0))
        })
        .take_while(|&i| i < BEFORE + WORK || over(i - 1))
        .collect()
}

/// Put in place of the samples `at` (in rising order) those that make the prediction error least.
fn fill_in(a: &[f64], x: &mut [f64], at: &[usize]) {
    const P: usize = ORDER;
    let b: [f64; P + 1] = std::array::from_fn(|l| (0..=P - l).map(|i| a[i] * a[i + l]).sum());
    at.iter().for_each(|&i| x[i] = 0.0);
    let m = at.len();
    // the equations reach only `P` samples to either side, so the matrix is a narrow band and is solved as one
    let mut low = vec![[0.0f64; P + 1]; m];
    let mut y: Vec<f64> = at
        .iter()
        .map(|&u| {
            let (from, to) = (u.saturating_sub(P), (u + P).min(x.len() - 1));
            -(from..=to).map(|k| b[u.abs_diff(k)] * x[k]).sum::<f64>()
        })
        .collect();
    for i in 0..m {
        for j in i.saturating_sub(P)..=i {
            let d = at[i] - at[j];
            let mut v = if d <= P { b[d] } else { 0.0 };
            for k in i.saturating_sub(P)..j {
                if j - k <= P {
                    v -= low[i][i - k] * low[j][j - k];
                }
            }
            low[i][i - j] = if i == j {
                v.max(1e-12).sqrt()
            } else {
                v / low[j][0]
            };
        }
    }
    for i in 0..m {
        for k in i.saturating_sub(P)..i {
            y[i] -= low[i][i - k] * y[k];
        }
        y[i] /= low[i][0];
    }
    for i in (0..m).rev() {
        for k in i + 1..(i + P + 1).min(m) {
            y[i] -= low[k][k - i] * y[k];
        }
        y[i] /= low[i][0];
    }
    for (&i, v) in at.iter().zip(y) {
        x[i] = v.clamp(-8.0, 8.0);
    }
}
