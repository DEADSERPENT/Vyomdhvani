//! Instruments that play recordings.

use crate::{pan, run, Audio, Frame, Voice};
use audio_dsp::db_to_lin;
use audio_dsp::rack::{Dice, Svf, SvfSet};
use session_model::instrument::Zone;
use std::f64::consts::PI;
use std::sync::OnceLock;

/// Zero crossings of the sinc to each side, and points between two of them.
const WINGS: usize = 24;
const FINE: usize = 1024;

fn sinc() -> &'static [f64] {
    static T: OnceLock<Vec<f64>> = OnceLock::new();
    T.get_or_init(|| {
        (0..=WINGS * FINE + 1)
            .map(|i| {
                let x = i as f64 / FINE as f64;
                if i == 0 {
                    return 1.0;
                }
                if x >= WINGS as f64 {
                    return 0.0;
                }
                let a = PI * x / WINGS as f64;
                // Blackman-Harris: what it lets through beside the band is 90 dB down
                let w = 0.358_75
                    + 0.488_29 * a.cos()
                    + 0.141_28 * (2.0 * a).cos()
                    + 0.011_68 * (3.0 * a).cos();
                if i % FINE == 0 {
                    0.0
                } else {
                    (PI * x).sin() / (PI * x) * w
                }
            })
            .collect()
    })
}

/// A recording at a place between its frames, for a playing speed: faster than recorded, what would not fit is left out.
fn read(a: &[Frame], at: f64, speed: f64) -> [f64; 2] {
    let whole = at.floor();
    let part = at - whole;
    if part < 1e-9 && speed <= 1.0 {
        let k = whole as i64;
        return if k >= 0 && (k as usize) < a.len() {
            a[k as usize].map(|x| x as f64)
        } else {
            [0.0; 2]
        };
    }
    let t = sinc();
    // cut a little under half the rate, so that the slope of the filter falls outside
    let cut = if speed > 1.0 { 0.92 / speed } else { 1.0 };
    let reach = (WINGS as f64 / cut) as i64;
    let mid = whole as i64;
    let mut out = [0.0; 2];
    for k in (mid - reach + 1).max(0)..=(mid + reach).min(a.len() as i64 - 1) {
        let x = (at - k as f64).abs() * cut * FINE as f64;
        let i = x as usize;
        if i >= WINGS * FINE {
            continue;
        }
        let f = x - i as f64;
        let w = (t[i] * (1.0 - f) + t[i + 1] * f) * cut;
        let s = a[k as usize];
        out[0] += s[0] as f64 * w;
        out[1] += s[1] as f64 * w;
    }
    out
}

/// The recordings for this note and strength.
fn zones<'a>(
    v: &'a Voice,
    file: &'a dyn Fn(&str) -> Option<Audio>,
) -> impl Iterator<Item = (&'a Zone, Audio)> + 'a {
    let note = (v.pitch - v.layer.transpose as f64).round() as u8;
    v.layer
        .zones
        .iter()
        .filter(move |z| {
            (z.low..=z.high).contains(&note) && v.velocity >= z.soft && v.velocity <= z.loud
        })
        .filter_map(move |z| Some((z, file(&z.media).filter(|a| a.len() > 1)?)))
}

fn low_pass(v: &Voice, res: f64) -> Option<SvfSet> {
    let f = v.get("cutoff");
    (f < 19_900.0 || res > 0.0).then(|| SvfSet::new(v.rate, f, 0.707 * 28f64.powf(res)))
}

fn add(out: &mut Vec<Frame>, more: Vec<Frame>, z: &Zone) {
    let g = db_to_lin(z.gain_db) as f32;
    if out.len() < more.len() {
        out.resize(more.len(), [0.0; 2]);
    }
    for (o, x) in out.iter_mut().zip(more) {
        o[0] += x[0] * g;
        o[1] += x[1] * g;
    }
}

pub fn sampler(v: &Voice, file: &dyn Fn(&str) -> Option<Audio>) -> Vec<Frame> {
    let mut out = Vec::new();
    let (looped, whole) = (v.get("loop") > 0.5, v.get("whole") > 0.5);
    let back = v.get("reverse") > 0.5;
    for (z, a) in zones(v, file) {
        let n = a.len() as f64;
        let (s, e) = (v.get("start"), v.get("end"));
        let (from, to) = (s.min(e) * n, (s.max(e) * n).max(s.min(e) * n + 2.0).min(n));
        let semis = if v.get("fixed") > 0.5 {
            v.layer.transpose as f64
        } else {
            v.pitch - z.root as f64
        };
        let speed = 2f64.powf((semis + v.get("tune") / 100.0) / 12.0);
        let (ls, le) = (v.get("loopStart"), v.get("loopEnd"));
        let loop_from = from + (to - from) * ls.min(le);
        let loop_to = (from + (to - from) * ls.max(le)).max(loop_from + 64.0);
        let turn = loop_to - loop_from;
        // one turn runs into the next over up to 10 ms
        let blend = (v.rate * 0.01).min(turn * 0.5).min(loop_from - from);
        let set = low_pass(v, v.get("res"));
        let mut filter = [Svf::default(); 2];
        let mut at = from;
        // played whole, it is held for as long as it lasts
        let secs = (to - from) / speed / v.rate;
        let voice = Voice {
            held: if whole && !looped { secs } else { v.held },
            ..*v
        };
        let mirror = |p: f64| if back { from + to - 1.0 - p } else { p };
        let mut more = run(&voice, |env, _| {
            if at >= to {
                return [0.0; 2];
            }
            let mut x = read(&a, mirror(at), speed);
            if looped && blend > 1.0 && at > loop_to - blend {
                let t = (at - (loop_to - blend)) / blend;
                let y = read(&a, mirror(at - turn), speed);
                x = [0, 1].map(|k| x[k] * (1.0 - t) + y[k] * t);
            }
            // the last of it is let go gently
            let left = ((to - at) / speed / (v.rate * 0.001)).min(1.0);
            at += speed;
            if looped && at >= loop_to {
                at -= turn;
            }
            if let Some(s) = &set {
                x = [0, 1].map(|k| filter[k].tick(s, x[k])[0]);
            }
            x.map(|x| x * env * left)
        });
        if !looped {
            more.truncate((secs * v.rate) as usize + 1);
        }
        add(&mut out, more, z);
    }
    out
}

pub fn grains(v: &Voice, file: &dyn Fn(&str) -> Option<Audio>) -> Vec<Frame> {
    struct Grain {
        at: f64,
        speed: f64,
        age: f64,
        side: [f64; 2],
    }
    let mut out = Vec::new();
    for (i, (z, a)) in zones(v, file).enumerate() {
        let mut dice = Dice::new(v.seed * 2_862_933_555 + 17 + i as u64);
        (0..32).for_each(|_| {
            dice.roll();
        });
        let n = a.len() as f64;
        let size = (v.get("size") * 1e-3 * v.rate).max(16.0);
        let gap = v.rate / v.get("density");
        let (position, travel) = (v.get("position"), v.get("travel") / v.rate);
        let (spray, scatter) = (v.get("spray"), v.get("scatter"));
        let (backwards, spread) = (v.get("backwards"), v.get("spread"));
        let base = v.pitch - z.root as f64;
        // as loud as the recording however many sound at once: they add up like strangers
        let level = 1.0 / (size / gap * 0.375).max(0.375).sqrt();
        let set = low_pass(v, 0.0);
        let mut filter = [Svf::default(); 2];
        let mut live: Vec<Grain> = Vec::new();
        let mut wait = 0.0;
        let more = run(v, |env, t| {
            while wait <= 0.0 {
                let mut any = || dice.roll() * 2.0 - 1.0;
                let place = position + travel * t as f64 + spray * any();
                let speed = 2f64.powf((base + scatter * any()) / 12.0);
                let side = pan(spread * any());
                let back = dice.roll() < backwards;
                // the piece stays inside the recording
                let long = size * speed;
                let at = place.rem_euclid(1.0) * (n - long).max(1.0);
                live.push(Grain {
                    at: if back { at + long } else { at },
                    speed: if back { -speed } else { speed },
                    age: 0.0,
                    side,
                });
                wait += gap * (0.6 + 0.8 * dice.roll());
            }
            wait -= 1.0;
            let mut x = [0.0; 2];
            for g in &mut live {
                let w = 0.5 - 0.5 * (2.0 * PI * g.age / size).cos();
                let s = read(&a, g.at, g.speed.abs());
                x[0] += s[0] * w * g.side[0];
                x[1] += s[1] * w * g.side[1];
                g.at += g.speed;
                g.age += 1.0;
            }
            live.retain(|g| g.age < size);
            if let Some(s) = &set {
                x = [0, 1].map(|k| filter[k].tick(s, x[k])[0]);
            }
            x.map(|x| x * env * level)
        });
        add(&mut out, more, z);
    }
    out
}
