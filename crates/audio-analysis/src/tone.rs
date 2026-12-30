//! The tone of a signal over time: how much there is of each frequency, in the middle and at the sides. From it: the frequencies that
//! stand out, moves worth making with an EQ, the curve that gives one signal the tone of another, and where one signal hides another.

use audio_dsp::rack::Fft;
use std::f64::consts::PI;

/// Bands of a tone, twelve to the octave from 20 Hz: ten octaves.
pub const BANDS: usize = 120;
/// Bands two signals are compared in for masking: a third of an octave each, about as wide as the ear's.
pub const WIDE: usize = 30;
const LOW: f64 = 20.0;
const FLOOR: f64 = 1e-14;

/// The middle of a band, Hz.
pub fn centre(i: usize) -> f64 {
    LOW * 2f64.powf((i as f64 + 0.5) / 12.0)
}

/// What a signal has in one short span, by wide band: its power.
type Moment = [f32; WIDE];

/// Listens to a signal as it comes, in blocks of any size.
pub struct Listener {
    rate: f64,
    fft: Fft,
    window: Vec<f64>,
    /// The last `n` frames, and how many are new since the last look.
    ring: Vec<[f32; 2]>,
    at: usize,
    fresh: usize,
    heard: u64,
    re: Vec<f64>,
    im: Vec<f64>,
    /// Power at each bin, added up over the looks: left, right, middle, sides.
    sum: [Vec<f64>; 4],
    looks: u64,
    /// For each bin, the wide band it is in.
    wide: Vec<usize>,
    moments: Vec<Moment>,
}

impl Listener {
    pub fn new(rate: u32) -> Self {
        // a third of a second: bins 3 Hz apart
        let n = (rate as usize / 4).next_power_of_two();
        let bins = n / 2 + 1;
        let wide = (0..bins)
            .map(|k| {
                let hz = k as f64 * rate as f64 / n as f64;
                if hz < LOW {
                    return usize::MAX;
                }
                let b = ((hz / LOW).log2() * 3.0) as usize;
                if b < WIDE {
                    b
                } else {
                    usize::MAX
                }
            })
            .collect();
        Self {
            rate: rate as f64,
            fft: Fft::new(n),
            window: (0..n)
                .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos())
                .collect(),
            ring: vec![[0.0; 2]; n],
            at: 0,
            fresh: 0,
            heard: 0,
            re: vec![0.0; n],
            im: vec![0.0; n],
            sum: std::array::from_fn(|_| vec![0.0; bins]),
            looks: 0,
            wide,
            moments: Vec::new(),
        }
    }

    pub fn hear(&mut self, block: &[[f32; 2]]) {
        let n = self.ring.len();
        for f in block {
            self.ring[self.at] = *f;
            self.at = (self.at + 1) % n;
            self.fresh += 1;
            if self.fresh == n / 2 {
                self.fresh = 0;
                self.look();
            }
        }
        self.heard += block.len() as u64;
    }

    fn look(&mut self) {
        let n = self.ring.len();
        let mut any = false;
        for i in 0..n {
            let f = self.ring[(self.at + i) % n];
            any |= f != [0.0; 2];
            self.re[i] = f[0] as f64 * self.window[i];
            self.im[i] = f[1] as f64 * self.window[i];
        }
        let mut moment = [0.0f32; WIDE];
        self.looks += 1;
        if any {
            self.fft.forward(&mut self.re, &mut self.im);
            // so that a full-scale sine adds up to a power of a half: the window's own power is 3/8
            let scale = 2.0 / (n as f64 * n as f64 * 0.375);
            for k in 1..=n / 2 {
                let m = n - k;
                let (a, b, c, d) = (self.re[k], self.im[k], self.re[m % n], self.im[m % n]);
                // the two sides went in as one: take them apart
                let l = [0.5 * (a + c), 0.5 * (b - d)];
                let r = [0.5 * (b + d), 0.5 * (c - a)];
                let p = |x: [f64; 2]| (x[0] * x[0] + x[1] * x[1]) * scale;
                let mid = [0.5 * (l[0] + r[0]), 0.5 * (l[1] + r[1])];
                let side = [0.5 * (l[0] - r[0]), 0.5 * (l[1] - r[1])];
                for (sum, x) in self.sum.iter_mut().zip([l, r, mid, side]) {
                    sum[k] += p(x);
                }
                if let Some(w) = moment.get_mut(self.wide[k]) {
                    *w += (p(l) + p(r)) as f32;
                }
            }
        }
        self.moments.push(moment);
    }

    pub fn finish(mut self) -> Tone {
        if self.fresh > 0 || self.looks == 0 {
            // what came after the last look, with silence after it
            let rest = self.ring.len() / 2 - self.fresh;
            let heard = self.heard;
            self.hear(&vec![[0.0; 2]; rest]);
            self.heard = heard;
        }
        let looks = self.looks.max(1) as f64;
        self.sum.iter_mut().flatten().for_each(|v| *v /= looks);
        Tone {
            rate: self.rate,
            sum: self.sum,
            moments: self.moments,
        }
    }
}

/// Which part of a stereo signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Both sides together.
    Stereo,
    /// The sum to one channel.
    Mono,
    Side,
    Left,
    Right,
}

pub struct Tone {
    rate: f64,
    sum: [Vec<f64>; 4],
    moments: Vec<Moment>,
}

/// A frequency that stands out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Peak {
    pub hz: f64,
    /// Its level, dBFS of a sine.
    pub db: f64,
    /// How far it is over what is around it, dB.
    pub over: f64,
}

/// An EQ move worth trying.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub what: What,
    pub hz: f64,
    pub gain_db: f64,
    pub q: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// Sound under the music that only takes up room: a low cut.
    Rumble,
    /// One narrow frequency that rings.
    Ring,
    /// A wide range with more, or less, than the rest of this signal leads to expect.
    TooMuch,
    TooLittle,
}

impl Tone {
    fn power(&self, part: Part, k: usize) -> f64 {
        match part {
            Part::Stereo => self.sum[0][k] + self.sum[1][k],
            Part::Mono => self.sum[2][k],
            Part::Side => self.sum[3][k],
            Part::Left => self.sum[0][k],
            Part::Right => self.sum[1][k],
        }
    }

    fn hz(&self, k: f64) -> f64 {
        k * self.rate / (2.0 * (self.sum[0].len() - 1) as f64)
    }

    /// The power between two frequencies. A bin the edge falls in counts by the part that is inside.
    fn between(&self, part: Part, a: f64, b: f64) -> f64 {
        let per = self.hz(1.0);
        let top = self.sum[0].len() - 1;
        let (a, b) = (a / per, (b / per).min(top as f64 + 0.5));
        if b <= a {
            return 0.0;
        }
        let (from, to) = ((a + 0.5) as usize, ((b + 0.5) as usize).min(top));
        (from..=to)
            .map(|k| {
                let inside = (b.min(k as f64 + 0.5) - a.max(k as f64 - 0.5)).clamp(0.0, 1.0);
                self.power(part, k) * inside
            })
            .sum()
    }

    /// The level in each band, dB; 0 is a full-scale sine on one side.
    pub fn levels(&self, part: Part) -> Vec<f64> {
        (0..BANDS)
            .map(|i| {
                let (a, b) = (
                    LOW * 2f64.powf(i as f64 / 12.0),
                    LOW * 2f64.powf((i + 1) as f64 / 12.0),
                );
                10.0 * (2.0 * self.between(part, a, b) + FLOOR).log10()
            })
            .collect()
    }

    /// How alike the two sides are in each band: 1 the same, 0 unrelated, -1 opposite.
    pub fn alike(&self) -> Vec<f64> {
        (0..BANDS)
            .map(|i| {
                let (a, b) = (
                    LOW * 2f64.powf(i as f64 / 12.0),
                    LOW * 2f64.powf((i + 1) as f64 / 12.0),
                );
                let (l, r) = (
                    self.between(Part::Left, a, b),
                    self.between(Part::Right, a, b),
                );
                let (m, s) = (
                    self.between(Part::Mono, a, b),
                    self.between(Part::Side, a, b),
                );
                if l * r < FLOOR * FLOOR {
                    return 1.0;
                }
                // the middle has a quarter of (l + r)²: what is left over is what they share
                ((m - s) / (l * r).sqrt()).clamp(-1.0, 1.0)
            })
            .collect()
    }

    pub fn is_silent(&self) -> bool {
        self.between(Part::Stereo, LOW, 20_000.0) < 1e-11
    }

    /// The frequencies that stand out most, loudest first.
    pub fn peaks(&self, part: Part, most: usize) -> Vec<Peak> {
        let top = self.sum[0].len() - 1;
        let last = ((20_000.0 / self.hz(1.0)) as usize).min(top - 2);
        let first = (LOW / self.hz(1.0)).ceil() as usize + 1;
        // the total up to each bin, for quick means
        let mut run = vec![0.0; top + 2];
        for k in 0..=top {
            run[k + 1] = run[k] + self.power(part, k);
        }
        let mean = |a: usize, b: usize| (run[b + 1] - run[a]) / (b + 1 - a) as f64;
        let mut found: Vec<Peak> = (first..last)
            .filter_map(|k| {
                let p = |k| self.power(part, k);
                let y = p(k);
                if y < 1e-10 || y < p(k - 1) || y <= p(k + 1) || y < p(k - 2) || y < p(k + 2) {
                    return None;
                }
                // what is around it: half an octave to each side, without the peak itself
                let (a, b) = (
                    (k as f64 / 1.42) as usize,
                    ((k as f64 * 1.42) as usize).min(top),
                );
                let low = mean(a.min(k - 3), k - 3);
                let high = mean(k + 3, b.max(k + 3).min(top));
                let around = (low * high).sqrt().max(1e-13);
                let over = 10.0 * (y / around).log10();
                if over < 6.0 {
                    return None;
                }
                // between the bins, from the levels beside it
                let l = [p(k - 1), y, p(k + 1)].map(|v| (v + 1e-300).ln());
                let bend = l[0] - 2.0 * l[1] + l[2];
                let off = if bend < 0.0 {
                    0.5 * (l[0] - l[2]) / bend
                } else {
                    0.0
                };
                let whole: f64 = (k - 2..=k + 2).map(p).sum();
                Some(Peak {
                    hz: self.hz(k as f64 + off.clamp(-0.5, 0.5)),
                    db: 10.0 * (2.0 * whole).log10(),
                    over,
                })
            })
            .collect();
        found.sort_by(|a, b| b.db.total_cmp(&a.db));
        // one for each semitone or so
        let mut out: Vec<Peak> = Vec::new();
        for p in found {
            if out.len() < most && out.iter().all(|o| (o.hz / p.hz).log2().abs() > 1.0 / 14.0) {
                out.push(p);
            }
        }
        out
    }

    /// EQ moves worth trying, the most telling first.
    pub fn suggest(&self) -> Vec<Move> {
        if self.is_silent() {
            return Vec::new();
        }
        let levels = self.levels(Part::Stereo);
        let mut out = Vec::new();
        // under 30 Hz there is nothing most speakers can play: worth cutting once it is close to the bass above it
        let (under, bass) = (
            self.between(Part::Stereo, 20.0, 28.0),
            self.between(Part::Stereo, 40.0, 120.0),
        );
        let all = self.between(Part::Stereo, LOW, 20_000.0);
        if under > bass * 0.1 && under > all * 1e-3 {
            out.push(Move {
                what: What::Rumble,
                hz: 30.0,
                gain_db: 0.0,
                q: 0.7,
            });
        }
        // the signal's own shape: a gentle bend through the bands that sound, so a bass is not told to be a cymbal
        let loudest = levels.iter().copied().fold(f64::MIN, f64::max);
        let near = |i: usize, by: usize| {
            let (a, b) = (i.saturating_sub(by), (i + by).min(BANDS - 1));
            levels[a..=b].iter().sum::<f64>() / (b + 1 - a) as f64
        };
        let sounding: Vec<usize> = (0..BANDS)
            .filter(|&i| near(i, 6) > loudest - 45.0)
            .collect();
        if sounding.len() >= 48 {
            let x = |i: usize| i as f64 / BANDS as f64 * 2.0 - 1.0;
            let pts: Vec<(f64, f64)> = sounding.iter().map(|&i| (x(i), levels[i])).collect();
            let c = parabola(&pts);
            let off = |i: usize| near(i, 5) - (c[0] + c[1] * x(i) + c[2] * x(i) * x(i));
            // the places furthest from it, one an octave
            let inner = &sounding[6..sounding.len() - 6];
            let mut far: Vec<(usize, f64)> = inner
                .iter()
                // where nearly every signal rolls off, being low is no fault
                .filter(|&&i| (55.0..13_000.0).contains(&centre(i)))
                .map(|&i| (i, off(i)))
                .collect();
            far.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
            let mut kept: Vec<usize> = Vec::new();
            for (i, d) in far {
                if d.abs() < 3.0 || kept.len() == 3 {
                    break;
                }
                if kept.iter().any(|&k| k.abs_diff(i) < 14) {
                    continue;
                }
                kept.push(i);
                // as wide as it is off by half
                let wide = inner
                    .iter()
                    .filter(|&&j| j.abs_diff(i) < 18 && off(j) * d.signum() > d.abs() * 0.5)
                    .count();
                let octaves = (wide as f64 / 12.0).clamp(0.4, 2.0);
                out.push(Move {
                    what: if d > 0.0 {
                        What::TooMuch
                    } else {
                        What::TooLittle
                    },
                    hz: centre(i),
                    gain_db: (-d * 0.6).clamp(-6.0, 4.0),
                    q: 2f64.powf(octaves / 2.0) / (2f64.powf(octaves) - 1.0),
                });
            }
        }
        // a note is not a fault: only what rings nearly all the time, far over what is around it, and high enough to hurt
        for p in self.peaks(Part::Stereo, 24) {
            let near =
                10.0 * (2.0 * self.between(Part::Stereo, p.hz / 1.3, p.hz * 1.3) + FLOOR).log10();
            if p.hz > 180.0
                && p.over > 14.0
                && p.db > near - 3.0
                && out.iter().filter(|m| m.what == What::Ring).count() < 3
            {
                out.push(Move {
                    what: What::Ring,
                    hz: p.hz,
                    gain_db: -(p.over * 0.4).clamp(3.0, 9.0),
                    q: 8.0,
                });
            }
        }
        out
    }

    /// The levels, a third of an octave apart from 20 Hz, that give this signal the tone of `like`. Both count as equally loud, and
    /// where either has nothing there is nothing to match. `most` is the furthest any band goes, dB.
    pub fn match_to(&self, like: &Tone, most: f64) -> Vec<f64> {
        let third = |t: &Tone, i: usize| {
            let c = LOW * 2f64.powf(i as f64 / 3.0);
            10.0 * (t.between(
                Part::Stereo,
                c * 2f64.powf(-1.0 / 6.0),
                c * 2f64.powf(1.0 / 6.0),
            ) + FLOOR)
                .log10()
        };
        let n = audio_dsp::rack::CURVE_BANDS;
        let (a, b): (Vec<f64>, Vec<f64>) = (0..n).map(|i| (third(self, i), third(like, i))).unzip();
        let max = |v: &[f64]| v.iter().copied().fold(f64::MIN, f64::max);
        let (ma, mb) = (max(&a), max(&b));
        let both: Vec<bool> = (0..n)
            .map(|i| a[i] > ma - 60.0 && b[i] > mb - 60.0)
            .collect();
        // the levels differ by the middle of the differences where the ear is keenest
        let mut mid: Vec<f64> = (6..27).filter(|&i| both[i]).map(|i| b[i] - a[i]).collect();
        if mid.is_empty() {
            return vec![0.0; n];
        }
        mid.sort_by(f64::total_cmp);
        let by = mid[mid.len() / 2];
        let raw: Vec<f64> = (0..n)
            .map(|i| if both[i] { b[i] - a[i] - by } else { 0.0 })
            .collect();
        (0..n)
            .map(|i| {
                // where there is nothing to match, the curve comes back to 0 and does not jump
                let (l, r) = (raw[i.saturating_sub(1)], raw[(i + 1).min(n - 1)]);
                let v = if both[i] {
                    0.15 * l + 0.7 * raw[i] + 0.15 * r
                } else {
                    0.0
                };
                (v.clamp(-most, most) * 10.0).round() / 10.0
            })
            .collect()
    }
}

/// The parabola `c0 + c1 x + c2 x²` that most of the points are near. The ones far from it, where a signal rolls off or has a hole,
/// hardly pull on it.
fn parabola(p: &[(f64, f64)]) -> [f64; 3] {
    let mut c = [0.0; 3];
    for turn in 0..8 {
        c = fit(p, |x, y| {
            let off = y - (c[0] + c[1] * x + c[2] * x * x);
            if turn == 0 {
                1.0
            } else {
                1.0 / (1.0 + (off / 2.0).powi(2))
            }
        });
    }
    c
}

fn fit(p: &[(f64, f64)], weight: impl Fn(f64, f64) -> f64) -> [f64; 3] {
    let mut m = [[0.0; 4]; 3];
    for &(x, y) in p {
        let w = weight(x, y);
        let pw = [1.0, x, x * x];
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += w * pw[i] * pw[j];
            }
            m[i][3] += w * pw[i] * y;
        }
    }
    for i in 0..3 {
        let d = m[i][i];
        m[i].iter_mut().for_each(|v| *v /= d);
        let row = m[i];
        for (j, other) in m.iter_mut().enumerate() {
            if j != i {
                let f = other[i];
                other.iter_mut().zip(row).for_each(|(v, r)| *v -= f * r);
            }
        }
    }
    [m[0][3], m[1][3], m[2][3]]
}

/// A range where one signal hides another.
#[derive(Clone, Debug, PartialEq)]
pub struct Clash {
    pub from_hz: f64,
    pub to_hz: f64,
    /// The share of the time the hidden signal sounds there in which it cannot be told apart, 0 to 1.
    pub share: f64,
    /// How far the other is over it in that time, dB.
    pub over: f64,
}

/// Where `of` is hidden by `by`. Both were listened to from the same moment on.
pub fn hidden(of: &Tone, by: &Tone) -> Vec<Clash> {
    let mut time = [0u32; WIDE];
    let mut lost = [0u32; WIDE];
    let mut over = [0.0f64; WIDE];
    let loud = |m: &Moment| m.iter().copied().fold(0.0f32, f32::max);
    let top = of.moments.iter().map(loud).fold(0.0, f32::max);
    for (a, b) in of.moments.iter().zip(&by.moments) {
        // what the other covers: its own band, and less and less of the ones above and, faster, below it
        let mut cover = [0.0f64; WIDE];
        for (i, c) in cover.iter_mut().enumerate() {
            for (j, &p) in b.iter().enumerate() {
                let slope = if j <= i {
                    9.0 * (i - j) as f64
                } else {
                    22.0 * (j - i) as f64
                };
                *c += p as f64 * 10f64.powf(-slope / 10.0);
            }
        }
        let here = loud(a);
        for i in 0..WIDE {
            // it sounds here: not far under its own loudest band now, nor under the loudest it ever is
            if a[i] < here * 0.01 || a[i] < top * 1e-4 || a[i] <= 0.0 {
                continue;
            }
            time[i] += 1;
            let d = 10.0 * (cover[i].max(1e-30) / a[i] as f64).log10();
            // it is lost once the other is this much louder in the same place
            if d > 5.0 {
                lost[i] += 1;
                over[i] += d;
            }
        }
    }
    let enough = (of.moments.len() / 50).max(3) as u32;
    let bad = |i: usize| time[i] >= enough && lost[i] as f64 > time[i] as f64 * 0.35;
    let mut out = Vec::new();
    let mut i = 0;
    while i < WIDE {
        if !bad(i) {
            i += 1;
            continue;
        }
        let from = i;
        while i < WIDE && bad(i) && i - from < 4 {
            i += 1;
        }
        let sum = |v: &[u32; WIDE]| v[from..i].iter().sum::<u32>() as f64;
        out.push(Clash {
            from_hz: LOW * 2f64.powf(from as f64 / 3.0),
            to_hz: LOW * 2f64.powf(i as f64 / 3.0),
            share: sum(&lost) / sum(&time),
            over: over[from..i].iter().sum::<f64>() / sum(&lost),
        });
    }
    out.sort_by(|a, b| (b.share * b.over).total_cmp(&(a.share * a.over)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    const RATE: u32 = 48_000;

    fn tone_of(n: usize, f: impl Fn(f64) -> [f64; 2]) -> Tone {
        let mut l = Listener::new(RATE);
        let x: Vec<[f32; 2]> = (0..n)
            .map(|i| f(i as f64 / RATE as f64).map(|v| v as f32))
            .collect();
        x.chunks(777).for_each(|b| l.hear(b));
        l.finish()
    }
    fn sine(hz: f64, t: f64) -> f64 {
        (2.0 * PI * hz * t).sin()
    }
    /// Noise with the same power in every octave, and a level for each frequency on top.
    fn noise(seed: u64, n: usize, shape: impl Fn(f64) -> f64) -> Vec<[f32; 2]> {
        let len = n.next_power_of_two();
        let mut s = seed | 1;
        let mut dice = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1u64 << 53) as f64
        };
        let (mut re, mut im) = (vec![0.0; len], vec![0.0; len]);
        for k in 1..len / 2 {
            let hz = k as f64 * RATE as f64 / len as f64;
            if hz < 20.0 {
                continue;
            }
            let g = 40.0 * 10f64.powf(shape(hz) / 20.0) / (k as f64).sqrt();
            let a = dice() * 2.0 * PI;
            (re[k], im[k]) = (g * a.cos(), g * a.sin());
        }
        Fft::new(len).inverse(&mut im, &mut re);
        re[..n].iter().map(|&v| [(v * 60.0) as f32; 2]).collect()
    }
    fn hear(x: &[[f32; 2]]) -> Tone {
        let mut l = Listener::new(RATE);
        l.hear(x);
        l.finish()
    }

    #[test]
    fn a_sine_reads_its_level_in_its_band_and_its_frequency_to_a_fraction_of_a_hertz() {
        let t = tone_of(96_000, |t| [0.5 * sine(1000.0, t); 2]);
        let l = t.levels(Part::Left);
        let (at, db) = l
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, v)| (i, *v))
            .unwrap();
        assert!((centre(at) / 1000.0).log2().abs() < 1.0 / 12.0);
        assert!((db + 6.02).abs() < 0.3, "{db}");
        let p = t.peaks(Part::Stereo, 5);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!((p[0].hz - 1000.0).abs() < 0.3, "{p:?}");
    }

    #[test]
    fn middle_and_sides_are_told_apart() {
        let t = tone_of(96_000, |t| {
            let (a, b, c) = (sine(200.0, t), sine(2000.0, t), sine(6000.0, t));
            [0.2 * (a + b + c), 0.2 * (a - b)]
        });
        let at = |hz: f64| ((hz / LOW).log2() * 12.0) as usize;
        let (m, s, k) = (t.levels(Part::Mono), t.levels(Part::Side), t.alike());
        assert!(m[at(200.0)] > s[at(200.0)] + 60.0 && k[at(200.0)] > 0.99);
        assert!(s[at(2000.0)] > m[at(2000.0)] + 60.0 && k[at(2000.0)] < -0.99);
        assert!((m[at(6000.0)] - s[at(6000.0)]).abs() < 0.01);
    }

    #[test]
    fn matching_finds_the_difference_that_is_there() {
        let want = |hz: f64| {
            6.0 * (-((hz / 200.0f64).log2().powi(2))).exp()
                - 5.0 * (-((hz / 5000.0f64).log2().powi(2))).exp()
        };
        let (a, b) = (
            hear(&noise(3, 480_000, |_| 0.0)),
            hear(&noise(9, 480_000, |hz| want(hz) - 11.0)),
        );
        let c = a.match_to(&b, 12.0);
        for (i, g) in c.iter().enumerate().take(29).skip(2) {
            let hz = LOW * 2f64.powf(i as f64 / 3.0);
            assert!(
                (g - want(hz)).abs() < 1.2,
                "{hz:.0} Hz: {g} for {:.1}",
                want(hz)
            );
        }
        assert!(a.match_to(&a, 12.0).iter().all(|g| *g == 0.0));
    }

    #[test]
    fn suggestions_point_at_what_was_put_in_and_leave_an_even_signal_alone() {
        assert_eq!(
            hear(&noise(5, 480_000, |hz| if hz < 32.0 { -30.0 } else { 0.0 })).suggest(),
            vec![]
        );
        let bump = |hz: f64| 9.0 * (-((hz / 320.0f64).log2() * 1.6).powi(2)).exp();
        let mud = hear(&noise(5, 480_000, |hz| {
            bump(hz) - if hz < 32.0 { 30.0 } else { 0.0 }
        }))
        .suggest();
        assert!(
            mud[0].what == What::TooMuch
                && (mud[0].hz / 320.0).log2().abs() < 0.3
                && mud[0].gain_db < -2.0,
            "{mud:?}"
        );
        let mut x = noise(5, 480_000, |hz| if hz < 32.0 { -30.0 } else { 0.0 });
        for (i, f) in x.iter_mut().enumerate() {
            let v = 0.12 * sine(2750.0, i as f64 / RATE as f64) as f32;
            *f = [f[0] + v, f[1] + v];
        }
        let ring = hear(&x).suggest();
        assert!(
            ring.iter()
                .any(|m| m.what == What::Ring && (m.hz - 2750.0).abs() < 2.0),
            "{ring:?}"
        );
        assert!(
            hear(&noise(7, 240_000, |hz| if hz < 28.0 { 12.0 } else { 0.0 }))
                .suggest()
                .iter()
                .any(|m| m.what == What::Rumble)
        );
        assert!(tone_of(48_000, |_| [0.0; 2]).suggest().is_empty());
    }

    #[test]
    fn hiding_is_found_where_it_is_and_only_there() {
        let only =
            |a: f64, b: f64, db: f64| move |hz: f64| if hz > a && hz < b { db } else { -90.0 };
        let quiet = hear(&noise(3, 240_000, only(250.0, 2000.0, 0.0)));
        let loud = hear(&noise(8, 240_000, only(300.0, 600.0, 14.0)));
        let c = hidden(&quiet, &loud);
        assert!(!c.is_empty() && c[0].share > 0.8, "{c:?}");
        assert!(
            c.iter().all(|c| c.from_hz > 230.0 && c.to_hz < 1300.0),
            "{c:?}"
        );
        // the loud one is not hidden by the quiet one, nor either by something elsewhere
        assert!(hidden(&loud, &quiet).is_empty());
        let far = hear(&noise(8, 240_000, only(6000.0, 9000.0, 14.0)));
        assert!(hidden(&quiet, &far).is_empty());
    }
}
