//! Modulators of a channel strip (M4): low-frequency oscillators, envelopes and step patterns that move any setting of the strip or
//! of an effect in its rack, around where its knob or its automation lane has it.
//!
//! What a modulator gives is a function of the place on the timeline alone. So playing from the middle, looping and exporting all
//! give the same, and a pattern stays with the bars.

use crate::validate::finite_in;
use crate::{Session, Strip};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

pub const MAX_MODULATORS: usize = 16;
pub const MAX_STEPS: usize = 32;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Shape {
    Sine,
    Triangle,
    /// Falls through the cycle.
    Saw,
    Square,
    /// A new value each cycle, reached smoothly.
    Random,
    /// The steps drawn, spread over the cycle.
    Steps,
    /// Attack, decay, sustain and release, started anew by each cycle.
    Envelope,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Modulator {
    /// Unique in its strip.
    pub id: String,
    pub enabled: bool,
    pub shape: Shape,
    /// The setting it moves, by the name its lane would have. One that is not there is not moved.
    pub target: String,
    /// How far, as a share of the whole travel of the setting. Below 0 it goes the other way.
    pub amount: f64,
    /// The cycle is counted in quarter notes of the tempo, `beats`, and not in time, `hz`.
    pub sync: bool,
    pub hz: f64,
    pub beats: f64,
    /// Where in the cycle it starts, 0 to 1.
    pub phase: f64,
    /// From -1 to 1 each.
    pub steps: Vec<f64>,
    /// How much of a step goes into reaching the next, 0 to 1.
    pub glide: f64,
    pub attack_ms: f64,
    pub decay_ms: f64,
    pub sustain: f64,
    pub release_ms: f64,
    /// The share of the cycle after which the envelope lets go.
    pub hold: f64,
}

impl Default for Modulator {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: true,
            shape: Shape::Sine,
            target: String::new(),
            amount: 0.25,
            sync: true,
            hz: 1.0,
            beats: 4.0,
            phase: 0.0,
            steps: vec![1.0, 0.0, 0.5, 0.0, 1.0, 0.0, 0.5, 0.25],
            glide: 0.0,
            attack_ms: 10.0,
            decay_ms: 200.0,
            sustain: 0.5,
            release_ms: 300.0,
            hold: 0.5,
        }
    }
}

/// The tempo map as a clock: quarter notes at a frame.
#[derive(Clone, Debug)]
pub struct Clock {
    rate: f64,
    /// Where each tempo starts, the quarters before it, and frames in a quarter.
    at: Vec<(u64, f64, f64)>,
}

impl Clock {
    pub fn new(s: &Session) -> Self {
        let rate = s.sample_rate as f64;
        let mut at = vec![(0, 0.0, rate * 0.5)];
        for p in &s.tempo {
            let (start, before, quarter) = at[at.len() - 1];
            let quarters = before + (p.frame - start) as f64 / quarter;
            if p.frame == start {
                at.pop();
            }
            at.push((p.frame, quarters, rate * 60.0 / p.bpm));
        }
        Self { rate, at }
    }

    pub fn quarters(&self, frame: u64) -> f64 {
        let (start, before, quarter) = self.at[self.at.partition_point(|a| a.0 <= frame) - 1];
        before + (frame - start) as f64 / quarter
    }

    /// Frames in a quarter note at a frame.
    pub fn quarter(&self, frame: u64) -> f64 {
        self.at[self.at.partition_point(|a| a.0 <= frame) - 1].2
    }
}

/// A number from -1 to 1 for a cycle, the same whenever it is asked for.
fn dice(seed: u64, n: i64) -> f64 {
    let mut x = seed ^ (n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (x ^ (x >> 31)) as f64 / u64::MAX as f64 * 2.0 - 1.0
}

fn ease(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

impl Modulator {
    /// What it gives at a frame: -1 to 1, and 0 to 1 for an envelope.
    pub fn value(&self, clock: &Clock, frame: u64) -> f64 {
        let cycles = if self.sync {
            clock.quarters(frame) / self.beats
        } else {
            frame as f64 / clock.rate * self.hz
        } + self.phase;
        let n = cycles.floor();
        let t = cycles - n;
        match self.shape {
            Shape::Sine => (TAU * t).sin(),
            Shape::Triangle => 1.0 - 4.0 * ((t + 0.25).fract() - 0.5).abs(),
            Shape::Saw => 1.0 - 2.0 * t,
            Shape::Square => {
                if t < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            Shape::Random => {
                let seed = self
                    .id
                    .bytes()
                    .fold(7, |a: u64, b| a.wrapping_mul(31).wrapping_add(b as u64));
                let (a, b) = (dice(seed, n as i64), dice(seed, n as i64 + 1));
                a + (b - a) * ease(t)
            }
            Shape::Steps => {
                let count = self.steps.len().max(1);
                let x = t * count as f64;
                let i = (x as usize).min(count - 1);
                let step = |i: usize| self.steps.get(i % count).copied().unwrap_or(0.0);
                let into = (x - i as f64 - (1.0 - self.glide)).max(0.0) / self.glide.max(1e-9);
                step(i) + (step(i + 1) - step(i)) * ease(into.min(1.0))
            }
            Shape::Envelope => {
                let cycle_ms = if self.sync {
                    self.beats * clock.quarter(frame) / clock.rate
                } else {
                    1.0 / self.hz
                } * 1000.0;
                let (ms, off) = (t * cycle_ms, self.hold * cycle_ms);
                let held = |ms: f64| {
                    if ms < self.attack_ms {
                        return ms / self.attack_ms;
                    }
                    let d = ((ms - self.attack_ms) / self.decay_ms.max(1e-3)).min(1.0);
                    self.sustain + (1.0 - self.sustain) * (1.0 - d) * (1.0 - d)
                };
                if ms <= off {
                    held(ms)
                } else {
                    let r = ((ms - off) / self.release_ms.max(1e-3)).min(1.0);
                    held(off) * (1.0 - r) * (1.0 - r)
                }
            }
        }
    }
}

/// `v` moved by a share of the travel from `min` to `max`, by ratio where the setting moves so.
pub fn moved(v: f64, by: f64, min: f64, max: f64, log: bool) -> f64 {
    if log {
        (v * (max / min).powf(by)).clamp(min, max)
    } else {
        (v + (max - min) * by).clamp(min, max)
    }
}

pub fn check(s: &Strip) -> Result<(), String> {
    if s.mods.len() > MAX_MODULATORS {
        return Err(format!(
            "a channel holds at most {MAX_MODULATORS} modulators"
        ));
    }
    for (i, m) in s.mods.iter().enumerate() {
        let plain = |c: u8| c.is_ascii_alphanumeric() || c == b'-' || c == b'.';
        if m.id.is_empty()
            || m.id.len() > 32
            || !m.id.bytes().all(plain)
            || s.mods[..i].iter().any(|o| o.id == m.id)
        {
            return Err("a modulator has a bad id".into());
        }
        if m.target.len() > 96 || !m.target.bytes().all(plain) {
            return Err("a modulator has a bad target".into());
        }
        let ok = finite_in(m.amount, -1.0, 1.0)
            && finite_in(m.hz, 0.01, 40.0)
            && finite_in(m.beats, 0.0625, 128.0)
            && finite_in(m.phase, 0.0, 1.0)
            && finite_in(m.glide, 0.0, 1.0)
            && finite_in(m.attack_ms, 0.0, 10_000.0)
            && finite_in(m.decay_ms, 0.0, 10_000.0)
            && finite_in(m.sustain, 0.0, 1.0)
            && finite_in(m.release_ms, 0.0, 10_000.0)
            && finite_in(m.hold, 0.0, 1.0)
            && (1..=MAX_STEPS).contains(&m.steps.len())
            && m.steps.iter().all(|v| finite_in(*v, -1.0, 1.0));
        if !ok {
            return Err("a setting of a modulator is out of range".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TempoPoint;

    fn clock(tempo: &[(u64, f64)]) -> Clock {
        let mut s = Session::new("Clock", "test");
        s.tempo = tempo
            .iter()
            .map(|&(frame, bpm)| TempoPoint {
                frame,
                bpm,
                numerator: 4,
                denominator: 4,
            })
            .collect();
        Clock::new(&s)
    }

    #[test]
    fn the_clock_follows_every_tempo() {
        let c = clock(&[(0, 60.0), (96_000, 120.0)]);
        assert_eq!((c.quarters(48_000), c.quarters(96_000)), (1.0, 2.0));
        assert_eq!(c.quarters(120_000), 3.0);
        assert_eq!(clock(&[]).quarters(24_000), 1.0);
    }

    #[test]
    fn the_shapes_go_where_they_should() {
        // one cycle of four beats at 120: 96000 frames
        let c = clock(&[(0, 120.0)]);
        let at = |shape: Shape, t: f64| {
            let m = Modulator {
                shape,
                ..Default::default()
            };
            m.value(&c, 96_000 * 5 + (96_000.0 * t) as u64)
        };
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-3, "{a} for {b}");
        near(at(Shape::Sine, 0.25), 1.0);
        near(at(Shape::Sine, 0.75), -1.0);
        near(at(Shape::Triangle, 0.0), 0.0);
        near(at(Shape::Triangle, 0.25), 1.0);
        near(at(Shape::Triangle, 0.75), -1.0);
        near(at(Shape::Saw, 0.0), 1.0);
        near(at(Shape::Saw, 0.999), -0.998);
        near(at(Shape::Square, 0.3), 1.0);
        near(at(Shape::Square, 0.6), -1.0);
        for (i, v) in Modulator::default().steps.iter().enumerate() {
            near(at(Shape::Steps, (i as f64 + 0.5) / 8.0), *v);
        }
        // 2 s a cycle, let go after 1 s: up in 10 ms, half by 210, gone 300 ms after
        near(at(Shape::Envelope, 0.0025), 0.5);
        near(at(Shape::Envelope, 0.005), 1.0);
        near(at(Shape::Envelope, 0.3), 0.5);
        near(at(Shape::Envelope, 0.7), 0.0);
        // chance stays the same, inside its bounds, without a jump
        let all: Vec<f64> = (0..5000)
            .map(|i| at(Shape::Random, i as f64 / 500.0))
            .collect();
        assert!(all.iter().all(|v| v.abs() <= 1.0));
        assert!(all.windows(2).all(|w| (w[0] - w[1]).abs() < 0.01));
        assert!(all.iter().fold(0.0f64, |m, v| m.max(*v)) > 0.3);
        assert_eq!(at(Shape::Random, 0.4), at(Shape::Random, 0.4));
    }

    #[test]
    fn a_setting_moves_by_its_own_scale_and_stays_in_range() {
        assert!((moved(200.0, 0.5, 20.0, 20_000.0, true) - 200.0 * 1000f64.sqrt()).abs() < 1e-6);
        assert_eq!(moved(0.0, 0.25, -12.0, 12.0, false), 6.0);
        assert_eq!(moved(10.0, 1.0, -12.0, 12.0, false), 12.0);
    }
}
