//! Waves as tables of one turn, built from their harmonics: a table holds only those that fit under half the rate at the pitch it is
//! played at, so nothing folds back.

use audio_dsp::rack::Fft;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::{Arc, Mutex};

const N: usize = 16_384;
/// The most harmonics a table takes with its shape still smooth between the points.
const MOST: usize = N / 8;
/// The pictures a moving table is made of.
pub const PICTURES: usize = 17;

pub struct Table(Vec<f64>);

impl Table {
    /// `amount(h)` of the sine of each harmonic from 1 to `top`.
    fn of(fft: &Fft, top: usize, amount: impl Fn(usize) -> f64) -> Self {
        let (mut re, mut im) = (vec![0.0; N], vec![0.0; N]);
        for h in 1..=top.clamp(1, MOST) {
            let a = amount(h);
            im[h] = -a / 2.0;
            im[N - h] = a / 2.0;
        }
        fft.inverse(&mut re, &mut im);
        re.iter_mut().for_each(|v| *v *= N as f64);
        Self(re)
    }

    /// At a phase counted in turns.
    #[inline]
    pub fn at(&self, phase: f64) -> f64 {
        let x = (phase - phase.floor()) * N as f64;
        let i = x as usize;
        let t = x - i as f64;
        let p = |k: usize| self.0[(i + N + k - 1) & (N - 1)];
        let (a, b, c, d) = (p(0), p(1), p(2), p(3));
        // through four points
        let c1 = (c - a) * 0.5;
        let c3 = (d - a) * 0.5 + 1.5 * (b - c);
        let c2 = c - b - c1 - c3;
        ((c3 * t + c2) * t + c1) * t + b
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Shape {
    Saw,
    Triangle,
    Square,
    Sine,
    /// A picture of a moving table, by the table and its place. Vowels depend on the note too, in tenths of a hertz.
    Moving(u8, u8, u32),
}

/// The tables made so far.
pub struct Waves {
    fft: Fft,
    made: Mutex<HashMap<(Shape, usize), Arc<Table>>>,
}

impl Default for Waves {
    fn default() -> Self {
        Self {
            fft: Fft::new(N),
            made: Mutex::default(),
        }
    }
}

impl Waves {
    /// The table for a wave whose pitch never goes over `hz`.
    pub fn get(&self, shape: Shape, rate: f64, hz: f64) -> Arc<Table> {
        let top = ((rate * 0.5 / hz) as usize).clamp(1, MOST);
        let key = (shape, if shape == Shape::Sine { 1 } else { top });
        let held = |m: &Mutex<HashMap<_, Arc<Table>>>| {
            m.lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&key)
                .cloned()
        };
        if let Some(t) = held(&self.made) {
            return t;
        }
        let odd = |h: usize| h % 2 == 1;
        let t = Arc::new(match shape {
            Shape::Sine => Table::of(&self.fft, 1, |_| 1.0),
            Shape::Saw => Table::of(&self.fft, top, |h| 2.0 / (PI * h as f64)),
            Shape::Square => Table::of(&self.fft, top, |h| {
                if odd(h) {
                    4.0 / (PI * h as f64)
                } else {
                    0.0
                }
            }),
            Shape::Triangle => Table::of(&self.fft, top, |h| {
                let sign = if h % 4 == 1 { 1.0 } else { -1.0 };
                if odd(h) {
                    sign * 8.0 / (PI * PI * (h * h) as f64)
                } else {
                    0.0
                }
            }),
            Shape::Moving(table, place, note) => {
                let t = place as f64 / (PICTURES - 1) as f64;
                let f = note as f64 / 10.0;
                let amount = |h: usize| moving(table, t, h as f64, f);
                // every picture as loud as the next
                let power: f64 = (1..=top).map(|h| amount(h).powi(2) * 0.5).sum();
                let g = 0.45 / power.max(1e-12).sqrt();
                Table::of(&self.fft, top, |h| amount(h) * g)
            }
        });
        let mut m = self.made.lock().unwrap_or_else(|e| e.into_inner());
        m.entry(key).or_insert(t).clone()
    }
}

/// How much of harmonic `h` a moving table has at the place `t`, on a note of `f` Hz.
fn moving(table: u8, t: f64, h: f64, f: f64) -> f64 {
    match table {
        0 => h.powf(-1.0 - 6.0 * (1.0 - t).powi(2)),
        1 => {
            let even = (h as u64).is_multiple_of(2);
            (if even { t } else { 1.0 }) * h.powf(-1.8 + t)
        }
        2 => {
            // the first three resonances of a mouth saying A, E, I, O, U
            const MOUTH: [[f64; 3]; 5] = [
                [800.0, 1150.0, 2900.0],
                [400.0, 1700.0, 2600.0],
                [300.0, 2200.0, 3000.0],
                [450.0, 800.0, 2830.0],
                [325.0, 700.0, 2530.0],
            ];
            let x = t * 4.0;
            let i = (x as usize).min(3);
            let y = h * f;
            let voice: f64 = (0..3)
                .map(|k| {
                    let (a, b) = (MOUTH[i][k], MOUTH[i + 1][k]);
                    let c = a * (b / a).powf(x - i as f64);
                    let wide = 60.0 + c * 0.06;
                    [1.0, 0.6, 0.25][k] / (1.0 + ((y - c) / wide).powi(2))
                })
                .sum();
            (voice + 0.02) / h.sqrt()
        }
        3 => (PI * h * (0.5 - 0.46 * t)).sin() / h,
        _ => {
            // only harmonics 1, 4, 9, 16: far apart, like glass
            let root = h.sqrt().round();
            if root * root == h {
                (-(root - 1.0 - 5.0 * t).abs() * 0.9).exp()
            } else {
                0.0
            }
        }
    }
}
