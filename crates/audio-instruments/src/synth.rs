//! The synthesizers and the generators.

use crate::wave::{Shape, PICTURES};
use crate::{hz, pan, run, Env, Frame, Voice};
use audio_dsp::rack::{Dice, Svf, SvfSet};
use std::f64::consts::PI;

/// How often a moving filter is set anew, in frames.
const EVERY: usize = 8;
const LEVEL: f64 = 0.3;

fn semis(n: f64) -> f64 {
    2f64.powf(n / 12.0)
}

/// 0 to 1 as a resonance: from none to one that rings.
fn q_of(res: f64) -> f64 {
    0.707 * 28f64.powf(res)
}

/// A few of the same voice, a little apart in pitch and place.
struct Choir {
    /// Turns in a frame, against the pitch of the note.
    step: Vec<f64>,
    phase: Vec<f64>,
    side: Vec<[f64; 2]>,
    /// How far over the note the highest of them is.
    top: f64,
}

impl Choir {
    fn new(v: &Voice, dice: &mut Dice) -> Self {
        let n = v.get("voices").round().max(1.0) as usize;
        let (detune, spread) = (v.get("detune"), v.get("spread"));
        let place = |i: usize| {
            if n == 1 {
                0.0
            } else {
                2.0 * i as f64 / (n - 1) as f64 - 1.0
            }
        };
        let g = 1.0 / (n as f64).sqrt();
        Self {
            step: (0..n)
                .map(|i| semis(place(i) * detune / 100.0) / v.rate)
                .collect(),
            phase: (0..n)
                .map(|i| if n == 1 && i == 0 { 0.0 } else { dice.roll() })
                .collect(),
            // neighbours in pitch go to opposite sides, so neither side is sharp
            side: (0..n)
                .map(|i| {
                    let flip = if i % 2 == 0 { 1.0 } else { -1.0 };
                    pan(place(i).abs() * flip * spread).map(|x| x * g)
                })
                .collect(),
            top: semis(if n == 1 { 0.0 } else { detune / 100.0 }),
        }
    }

    /// The sum of the voices at a pitch: `wave` is asked for each of them at its phase.
    fn tick(&mut self, f: f64, wave: impl Fn(f64) -> f64) -> [f64; 2] {
        let mut out = [0.0; 2];
        for ((p, step), side) in self.phase.iter_mut().zip(&self.step).zip(&self.side) {
            let x = wave(*p);
            out[0] += x * side[0];
            out[1] += x * side[1];
            *p += f * step;
            *p -= p.floor();
        }
        out
    }
}

/// A filter for both sides, 12 or 24 dB an octave.
struct Filter {
    state: [[Svf; 2]; 2],
    set: [SvfSet; 2],
    kind: usize,
    steep: bool,
}

impl Filter {
    fn new(kind: usize, steep: bool) -> Self {
        Self {
            state: Default::default(),
            set: Default::default(),
            kind,
            steep,
        }
    }

    fn tune(&mut self, rate: f64, cutoff: f64, res: f64) {
        let f = cutoff.clamp(10.0, rate * 0.49);
        self.set = [
            SvfSet::new(rate, f, q_of(res)),
            SvfSet::new(rate, f, 0.707 + res * 0.6),
        ];
    }

    fn tick(&mut self, x: [f64; 2]) -> [f64; 2] {
        let mut out = x;
        for (side, y) in out.iter_mut().enumerate() {
            *y = self.state[side][0].tick(&self.set[0], *y)[self.kind];
            if self.steep {
                *y = self.state[side][1].tick(&self.set[1], *y)[self.kind];
            }
        }
        out
    }
}

pub fn analog(v: &Voice) -> Vec<Frame> {
    let mut dice = Dice::new(v.seed * 2_654_435_761 + 1);
    let shape = |n: f64| [Shape::Saw, Shape::Saw, Shape::Triangle, Shape::Sine][n as usize];
    let (w1, w2) = (v.get("wave1"), v.get("wave2"));
    let f1 = hz(v.pitch);
    let ratio2 = semis(v.get("tune2") + v.get("fine2") / 100.0);
    let mut a = Choir::new(v, &mut dice);
    let mut b = Choir::new(v, &mut dice);
    let sway = v.get("lfoPitch") / 100.0;
    let top = f1 * a.top * semis(sway);
    let t1 = v.waves.get(shape(w1), v.rate, top);
    let t2 = v.waves.get(shape(w2), v.rate, top * ratio2);
    let sine = v.waves.get(Shape::Sine, v.rate, f1);
    let (blend, width) = (v.get("blend"), v.get("width"));
    let (g1, g2) = ((blend * PI / 2.0).cos(), (blend * PI / 2.0).sin());
    let (sub, hiss) = (v.get("sub"), v.get("noise"));
    let mut filter = Filter::new([0, 1, 2][v.get("filter") as usize], v.get("slope") > 0.5);
    let cutoff = v.get("cutoff") * semis((v.pitch - 60.0) * v.get("track"));
    let (res, amount, wah) = (v.get("res"), v.get("fAmount"), v.get("lfoCutoff"));
    let mut fenv = Env::new(
        v.rate,
        [
            v.get("fAttack"),
            v.get("fDecay"),
            v.get("fSustain"),
            v.get("release"),
        ],
        v.held,
    );
    let lfo = v.get("lfoRate") / v.rate;
    let mut low = 0.0;
    // a pulse is a saw less the same saw a little later
    let osc = |t: &crate::wave::Table, w: f64, p: f64| {
        if w == 1.0 {
            t.at(p) - t.at(p + width)
        } else {
            t.at(p)
        }
    };
    run(v, |e, i| {
        let swing = (2.0 * PI * lfo * i as f64).sin();
        let fe = fenv.next();
        if i % EVERY == 0 {
            filter.tune(v.rate, cutoff * semis(amount * fe + wah * swing), res);
        }
        let f = if sway > 0.0 {
            f1 * semis(sway * swing)
        } else {
            f1
        };
        let x = a.tick(f, |p| osc(&t1, w1, p));
        let y = b.tick(f * ratio2, |p| osc(&t2, w2, p));
        let s = sine.at(low) * sub;
        low += f * 0.5 / v.rate;
        let z = [0, 1].map(|k| {
            let n = if hiss > 0.0 {
                (dice.roll() * 2.0 - 1.0) * hiss * 0.6
            } else {
                0.0
            };
            x[k] * g1 + y[k] * g2 + s + n
        });
        filter.tick(z).map(|x| x * e * LEVEL)
    })
}

pub fn wavetable(v: &Voice) -> Vec<Frame> {
    let mut dice = Dice::new(v.seed * 2_654_435_761 + 3);
    let f = hz(v.pitch);
    let mut all = Choir::new(v, &mut dice);
    let table = v.get("table") as u8;
    let note = if table == 2 { (f * 10.0) as u32 } else { 0 };
    let pictures: Vec<_> = (0..PICTURES)
        .map(|k| {
            let s = Shape::Moving(table, k as u8, note);
            v.waves.get(s, v.rate, f * all.top)
        })
        .collect();
    let (start, moves, sway) = (v.get("position"), v.get("move"), v.get("lfoMove"));
    let fall = (-4.6 / (v.get("mDecay") * 1e-3 * v.rate)).exp();
    let lfo = v.get("lfoRate") / v.rate;
    let mut filter = Filter::new(0, false);
    filter.tune(v.rate, v.get("cutoff"), v.get("res"));
    let mut m = moves;
    run(v, |e, i| {
        let swing = 0.5 * (2.0 * PI * lfo * i as f64).sin();
        let at = (start + m + sway * swing).clamp(0.0, 1.0) * (PICTURES - 1) as f64;
        m *= fall;
        let k = (at as usize).min(PICTURES - 2);
        let t = at - k as f64;
        let x = all.tick(f, |p| {
            pictures[k].at(p) * (1.0 - t) + pictures[k + 1].at(p) * t
        });
        filter.tick(x).map(|x| x * e * LEVEL * 1.6)
    })
}

/// FM runs this many times over the rate.
const OVER: usize = 4;
/// Half the length of the filter that brings it back down.
const REACH: usize = 160;

/// Keeps what is under 20 kHz at 48 kHz, and nothing that would fold back under it.
fn down() -> Vec<f64> {
    let cut = 0.456 / OVER as f64; // of the high rate: over before half the low rate
    let bessel = |x: f64| {
        let (mut sum, mut term) = (1.0, 1.0);
        for k in 1..40 {
            term *= (x / (2.0 * k as f64)).powi(2);
            sum += term;
        }
        sum
    };
    let mut h: Vec<f64> = (0..=2 * REACH)
        .map(|i| {
            let x = i as f64 - REACH as f64;
            let s = if x == 0.0 {
                2.0 * cut
            } else {
                (2.0 * PI * cut * x).sin() / (PI * x)
            };
            s * bessel(10.0 * (1.0 - (x / (REACH + 1) as f64).powi(2)).sqrt()) / bessel(10.0)
        })
        .collect();
    let sum: f64 = h.iter().sum();
    h.iter_mut().for_each(|v| *v /= sum);
    h
}

pub fn fm(v: &Voice) -> Vec<Frame> {
    let fast = v.rate * OVER as f64;
    let f = hz(v.pitch);
    let shape = v.get("shape") as usize;
    let f2 = f * v.get("ratio2") * semis(v.get("fine2") / 100.0);
    let f3 = f * v.get("ratio3");
    let bright = v.get("bright");
    let hard = 1.0 - bright + bright * v.velocity;
    // a bend this deep reaches this far up: no further than what the high rate holds
    let room = |of: f64, on: f64, a: f64| a.min(((0.42 * fast - on) / of - 1.0).max(0.0));
    let a2 = room(f2, f, v.get("amount2") * hard);
    let on3 = if shape == 0 { f2 } else { f };
    let a3 = room(f3, on3, v.get("amount3") * hard);
    // a sine that bends itself gets rough where its harmonics run out of room
    let top = if shape == 0 { f3 } else { f2 };
    let feed = v.get("feedback") * 1.2 * (1.0 - (top * 10.0 / fast).min(1.0));
    let fall = (-4.6 / (v.get("mDecay") * 1e-3 * fast)).exp();
    let rest = v.get("mSustain");
    let mut bend = 1.0;
    let mut phase = [0.0f64; 3];
    let mut last = [0.0f64; 2];
    let step = [f / fast, f2 / fast, f3 / fast];
    let sin = |p: f64| (2.0 * PI * p).sin();
    let mut one = || {
        let own = feed * 0.5 * (last[0] + last[1]) / (2.0 * PI);
        let (o2, o3);
        if shape == 0 {
            o3 = sin(phase[2] + own);
            o2 = sin(phase[1] + a3 * bend * o3 / (2.0 * PI));
            last = [o3, last[0]];
        } else {
            o3 = sin(phase[2]);
            o2 = sin(phase[1] + own);
            last = [o2, last[0]];
        }
        let push = match shape {
            0 => a2 * o2,
            1 => a2 * o2 + a3 * o3,
            _ => a2 * o2,
        };
        let mut y = sin(phase[0] + push * bend / (2.0 * PI));
        if shape == 2 {
            y = 0.75 * y + o3 * (a3 / 12.0) * bend;
        }
        bend = rest + (bend - rest) * fall;
        for (p, s) in phase.iter_mut().zip(step) {
            *p += s;
            *p -= p.floor();
        }
        y
    };
    let h = down();
    // what the filter looks at, with the frame it gives in the middle
    let mut past = vec![0.0; 2 * REACH + 1];
    let mut at = 0;
    for _ in 0..=REACH {
        past[at] = one();
        at = (at + 1) % past.len();
    }
    run(v, |e, _| {
        let n = past.len();
        let (new, old) = past.split_at(at);
        let y: f64 = old.iter().chain(new).zip(&h).map(|(x, h)| x * h).sum();
        for _ in 0..OVER {
            past[at] = one();
            at = (at + 1) % n;
        }
        [y * e * LEVEL; 2]
    })
}

/// A wave that may sweep: tables for every octave it passes, blended so that none is heard to change.
pub fn tone(v: &Voice) -> Vec<Frame> {
    let shape = [Shape::Sine, Shape::Triangle, Shape::Saw, Shape::Square][v.get("wave") as usize];
    let (from, to) = if v.get("fixed") > 0.5 {
        (v.get("freq"), v.get("to"))
    } else {
        let f = hz(v.pitch);
        (f, f * v.get("to") / v.get("freq"))
    };
    let glide = v.get("glide") as usize;
    let most = v.rate * 0.499;
    let (from, to) = (from.min(most), to.min(most));
    let octaves: Vec<_> = if glide == 0 {
        vec![v.waves.get(shape, v.rate, from)]
    } else {
        (0..13)
            .map(|k| v.waves.get(shape, v.rate, 10.0 * 2f64.powi(k)))
            .collect()
    };
    let fall = (-4.6 / (v.get("decay") * 1e-3 * v.rate)).exp();
    let over = (v.held * v.rate).max(1.0);
    let mut left = 1.0;
    let mut phase = 0.0;
    run(v, |e, i| {
        let f = match glide {
            0 => from,
            1 => to * (from / to).powf(left),
            _ => from * (to / from).powf((i as f64 / over).min(1.0)),
        };
        left *= fall;
        let x = if glide == 0 {
            octaves[0].at(phase)
        } else {
            let o = (f / 10.0).log2().max(0.0);
            let k = (o as usize + 1).min(11);
            let t = (o - (k - 1) as f64).clamp(0.0, 1.0);
            octaves[k].at(phase) * (1.0 - t) + octaves[k + 1].at(phase) * t
        };
        phase += f / v.rate;
        phase -= phase.floor();
        [x * e; 2]
    })
}

/// One stream of noise of a colour.
struct Hiss {
    dice: Dice,
    pink: [f64; 7],
    brown: f64,
    last: f64,
}

impl Hiss {
    fn new(seed: u64) -> Self {
        let mut dice = Dice::new(seed);
        // the first numbers of a small seed are small
        (0..32).for_each(|_| {
            dice.roll();
        });
        Self {
            dice,
            pink: [0.0; 7],
            brown: 0.0,
            last: 0.0,
        }
    }

    fn pink(&mut self, w: f64) -> f64 {
        // Paul Kellet's filter: within 0.05 dB of 3 dB an octave over 10 Hz
        let b = &mut self.pink;
        b[0] = 0.998_86 * b[0] + w * 0.055_517_9;
        b[1] = 0.993_32 * b[1] + w * 0.075_075_9;
        b[2] = 0.969 * b[2] + w * 0.153_852;
        b[3] = 0.8665 * b[3] + w * 0.310_485_6;
        b[4] = 0.55 * b[4] + w * 0.532_952_2;
        b[5] = -0.7616 * b[5] - w * 0.016_898;
        let y = b[..6].iter().sum::<f64>() + b[6] + w * 0.5362;
        b[6] = w * 0.115_926;
        y
    }

    /// About as loud in every colour.
    fn next(&mut self, colour: usize) -> f64 {
        let w = self.dice.roll() * 2.0 - 1.0;
        match colour {
            0 => w * 0.43,
            1 => self.pink(w) * 0.2,
            2 => {
                self.brown = self.brown * 0.999 + w * 0.02;
                self.brown * 0.95
            }
            3 => {
                let p = self.pink(w);
                let y = p - self.last;
                self.last = p;
                y * 0.27
            }
            _ => {
                let y = w - self.last;
                self.last = w;
                y * 0.3
            }
        }
    }
}

pub fn noise(v: &Voice) -> Vec<Frame> {
    let colour = v.get("colour") as usize;
    let apart = v.get("sides") > 0.5;
    let mut l = Hiss::new(v.seed * 6_364_136_223 + 5);
    let mut r = Hiss::new(v.seed * 1_442_695_041 + 11);
    let (low, high) = (v.get("low"), v.get("high"));
    let (res, amount) = (v.get("res"), v.get("fAmount"));
    let fall = (-4.6 / (v.get("fDecay") * 1e-3 * v.rate)).exp();
    let mut left = 1.0;
    let mut cut = Filter::new(2, false);
    let mut top = Filter::new(0, false);
    // open to the end, a filter is no filter
    let (cuts, tops) = (low > 20.5 || amount != 0.0, high < 19_900.0 || amount < 0.0);
    run(v, |e, i| {
        if i % EVERY == 0 && (i == 0 || amount != 0.0) {
            let by = semis(amount * left);
            cut.tune(v.rate, low * by, res);
            top.tune(v.rate, high * by, res);
        }
        left *= fall;
        let a = l.next(colour);
        let mut x = [a, if apart { r.next(colour) } else { a }];
        if cuts {
            x = cut.tick(x);
        }
        if tops {
            x = top.tick(x);
        }
        x.map(|x| x * e)
    })
}
