//! The effects of a channel's rack (M4). Each takes its settings as numbers in the order of its description in the session model
//! (`session_model::rack::KINDS`) and works on stereo frames in place.
//!
//! Everything goes frame by frame, or in frames of its own that do not depend on how the caller cuts its blocks, so audio is the same
//! whatever the block size. An effect that needs to hear ahead says by how much with [`latency`]; its dry side waits as long.

mod colour;
mod dynamics;
mod eq;
pub use eq::{Svf, SvfSet};
mod pitch;
mod repair;
mod space;

use crate::Smoothed;
use std::f64::consts::PI;
use std::sync::Arc;

pub type Frame = [f32; 2];
/// The impulse response a convolution plays through, at the rate of the session.
pub use eq::{curve_gain, CURVE_BANDS};

pub type Response = Arc<Vec<Frame>>;

pub trait RackFx: Send {
    /// Take on settings. Called often while something moves, so it does no more than it must.
    fn set(&mut self, v: &[f64]);
    fn process(&mut self, buf: &mut [Frame], key: Option<&[Frame]>);
    /// How far the signal is turned down now, dB (0 or negative), for effects that do that.
    fn reduction_db(&self) -> f32 {
        0.0
    }
}

/// An effect ready to run, or none when there is no effect of that name.
pub fn make(kind: &str, rate: u32, v: &[f64], file: Option<Response>) -> Option<Box<dyn RackFx>> {
    let mut fx: Box<dyn RackFx> = match kind {
        "graphicEq" => Box::new(eq::Graphic::new(rate)),
        "dynamicEq" => Box::new(eq::Dynamic::new(rate)),
        "linearEq" => Box::new(eq::Linear::new(rate, false)),
        "curveEq" => Box::new(eq::Linear::new(rate, true)),
        "sidesEq" => Box::new(eq::Sides::new(rate)),
        "filter" => Box::new(eq::Filter::new(rate)),
        "comb" => Box::new(eq::Comb::new(rate)),
        "formant" => Box::new(eq::Formant::new(rate)),
        "dynamics" => Box::new(dynamics::Dynamics::new(rate, v)),
        "multiband" => Box::new(dynamics::Multiband::new(rate)),
        "deEsser" => Box::new(dynamics::DeEsser::new(rate)),
        "transient" => Box::new(dynamics::Transient::new(rate)),
        "clipper" => Box::new(dynamics::Clipper::new(rate)),
        "maximizer" => Box::new(dynamics::Maximizer::new(rate)),
        "autoGain" => Box::new(dynamics::AutoGain::new(rate)),
        "space" => Box::new(space::Space::new(rate)),
        "convolution" => Box::new(space::Convolution::new(rate, file)),
        "multitap" => Box::new(space::Multitap::new(rate)),
        "tapeDelay" => Box::new(space::Tape::new(rate)),
        "vibrato" => Box::new(colour::Vibrato::new(rate)),
        "tremolo" => Box::new(colour::Tremolo::new(rate)),
        "ringMod" => Box::new(colour::RingMod::new(rate)),
        "freqShift" => Box::new(colour::FreqShift::new(rate)),
        "vocoder" => Box::new(colour::Vocoder::new(rate)),
        "drive" => Box::new(colour::Drive::new(rate)),
        "crusher" => Box::new(colour::Crusher::new(rate)),
        "exciter" => Box::new(colour::Exciter::new(rate)),
        "pitch" => Box::new(pitch::Pitch::new(rate, pitch::Use::Shift)),
        "harmonizer" => Box::new(pitch::Pitch::new(rate, pitch::Use::Voices)),
        "octaver" => Box::new(pitch::Pitch::new(rate, pitch::Use::Octaves)),
        "granular" => Box::new(pitch::Granular::new(rate)),
        "denoise" => Box::new(repair::Denoise::new(rate)),
        "declick" => Box::new(repair::Mend::new(rate, repair::Fault::Click)),
        "decrackle" => Box::new(repair::Mend::new(rate, repair::Fault::Crackle)),
        "declip" => Box::new(repair::Mend::new(rate, repair::Fault::Clip)),
        _ => return None,
    };
    fx.set(v);
    Some(fx)
}

/// How far an effect holds the signal back, in frames.
pub fn latency(kind: &str, rate: u32, v: &[f64]) -> usize {
    match kind {
        "linearEq" | "curveEq" => eq::Linear::latency(rate),
        "dynamics" => dynamics::ahead(rate, v),
        "clipper" => dynamics::Clipper::latency(rate),
        "drive" | "exciter" => OVER_LATENCY,
        "maximizer" => dynamics::Maximizer::latency(rate),
        "convolution" => space::PART,
        "vibrato" => colour::Vibrato::latency(rate),
        "pitch" | "harmonizer" | "octaver" => pitch::size(rate),
        "denoise" => repair::Denoise::size(rate),
        "declick" | "decrackle" | "declip" => repair::LATENCY,
        _ => 0,
    }
}

/// How long an effect goes on sounding after its input stops, in seconds.
pub fn tail_secs(kind: &str, v: &[f64], file_secs: f64) -> f64 {
    let at = |i: usize| v.get(i).copied().unwrap_or(0.0);
    // until repeats are 96 dB down
    let repeats = |secs: f64, fb: f64| {
        let n = if fb > 0.0 {
            (-4.8 / fb.min(0.999).log10()).ceil()
        } else {
            0.0
        };
        (secs * (1.0 + n)).min(30.0)
    };
    match kind {
        "space" => at(1) * 1.6 + at(3) * 1e-3 + 0.1,
        "convolution" => at(0) * 1e-3 + file_secs * at(1),
        "multitap" => {
            let last = [0, 3, 6, 9].map(at).into_iter().fold(0.0, f64::max) * 1e-3;
            repeats(last, at(12))
        }
        "tapeDelay" => repeats(at(0) * 1e-3 * 1.05, at(1)),
        "comb" => repeats(1.0 / at(0).max(20.0), at(1).abs()),
        "granular" => (at(2) + at(0) * 2.0) * 1e-3,
        "linearEq" | "curveEq" | "pitch" | "harmonizer" | "octaver" | "denoise" => 0.1,
        "filter" | "formant" | "vocoder" => 0.3,
        _ => 0.0,
    }
}

// ------------------------------------------------------------------------------------------------ small tools

#[inline]
pub(crate) fn clean(x: f64) -> f64 {
    if x.abs() < 1e-25 || !x.is_finite() {
        0.0
    } else {
        x
    }
}

/// 1 - e^(-1/n): how far a one-pole follower goes in one frame.
pub(crate) fn pole(rate: f64, secs: f64) -> f64 {
    1.0 - (-1.0 / (secs.max(1e-6) * rate)).exp()
}

/// A number that glides to where it is set in a few milliseconds, and starts where it is first set.
pub(crate) struct Glide {
    s: Smoothed,
    fresh: bool,
}

impl Glide {
    pub fn new(rate: u32) -> Self {
        Self::over(rate, 0.005)
    }
    pub fn over(rate: u32, secs: f64) -> Self {
        Self {
            s: Smoothed::new(0.0, rate, secs),
            fresh: true,
        }
    }
    pub fn set(&mut self, v: f64) {
        self.s.target = v;
        if self.fresh {
            self.s.current = v;
            self.fresh = false;
        }
    }
    #[inline]
    pub fn next(&mut self) -> f64 {
        if self.s.current != self.s.target {
            self.s.next();
            if (self.s.current - self.s.target).abs() < 1e-7 * (1.0 + self.s.target.abs()) {
                self.s.current = self.s.target;
            }
        }
        self.s.current
    }
}

/// The last while of a signal, read any distance back.
pub(crate) struct Past {
    buf: Vec<f64>,
    at: usize,
}

impl Past {
    pub fn new(frames: usize) -> Self {
        Self {
            buf: vec![0.0; (frames + 8).next_power_of_two()],
            at: 0,
        }
    }
    #[inline]
    pub fn push(&mut self, x: f64) {
        self.at = (self.at + 1) & (self.buf.len() - 1);
        self.buf[self.at] = clean(x);
    }
    /// What was pushed `d` frames before the newest.
    #[inline]
    pub fn whole(&self, d: usize) -> f64 {
        self.buf[self.at.wrapping_sub(d) & (self.buf.len() - 1)]
    }
    /// The same at any distance of at least 1, through four points.
    #[inline]
    pub fn read(&self, d: f64) -> f64 {
        let d = d.clamp(1.0, (self.buf.len() - 4) as f64);
        let (i, t) = (d as usize, d.fract());
        let [a, b, c, e] = [i - 1, i, i + 1, i + 2].map(|k| self.whole(k));
        let (p, q, r) = (
            0.5 * (c - a),
            a - 2.5 * b + 2.0 * c - 0.5 * e,
            0.5 * (e - a) + 1.5 * (b - c),
        );
        ((r * t + q) * t + p) * t + b
    }
}

/// Holds a stereo signal back by whole frames: the dry side of an effect with latency.
pub(crate) struct Wait {
    buf: Vec<Frame>,
    at: usize,
}

impl Wait {
    pub fn new(frames: usize) -> Self {
        Self {
            buf: vec![[0.0; 2]; frames],
            at: 0,
        }
    }
    #[inline]
    pub fn tick(&mut self, x: Frame) -> Frame {
        if self.buf.is_empty() {
            return x;
        }
        let out = std::mem::replace(&mut self.buf[self.at], x);
        self.at += 1;
        if self.at == self.buf.len() {
            self.at = 0;
        }
        out
    }
}

#[inline]
pub(crate) fn blend(dry: f32, wet: f64, mix: f64) -> f32 {
    if mix >= 1.0 {
        wet as f32
    } else if mix <= 0.0 {
        dry
    } else {
        (dry as f64 + (wet - dry as f64) * mix) as f32
    }
}

/// The same numbers every time: scatter that sounds random and exports alike.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
    /// 0 to 1.
    #[inline]
    pub fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

// ------------------------------------------------------------------------------------------------ frequency domain

/// A Fourier transform of one size, with its tables worked out once.
pub struct Fft {
    n: usize,
    turn: Vec<(f64, f64)>,
    swap: Vec<u32>,
}

impl Fft {
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two() && n >= 4);
        let bits = n.trailing_zeros();
        Self {
            n,
            turn: (0..n / 2)
                .map(|k| {
                    let a = -2.0 * PI * k as f64 / n as f64;
                    (a.cos(), a.sin())
                })
                .collect(),
            swap: (0..n as u32)
                .map(|i| i.reverse_bits() >> (32 - bits))
                .collect(),
        }
    }

    pub fn forward(&self, re: &mut [f64], im: &mut [f64]) {
        let n = self.n;
        let (re, im) = (&mut re[..n], &mut im[..n]);
        for i in 0..n {
            let j = self.swap[i] as usize;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut half = 1;
        while half < n {
            let step = n / (2 * half);
            for (r, i) in re
                .chunks_exact_mut(2 * half)
                .zip(im.chunks_exact_mut(2 * half))
            {
                let (ra, rb) = r.split_at_mut(half);
                let (ia, ib) = i.split_at_mut(half);
                for k in 0..half {
                    let (c, s) = self.turn[k * step];
                    let (tr, ti) = (rb[k] * c - ib[k] * s, rb[k] * s + ib[k] * c);
                    rb[k] = ra[k] - tr;
                    ib[k] = ia[k] - ti;
                    ra[k] += tr;
                    ia[k] += ti;
                }
            }
            half *= 2;
        }
    }

    pub fn inverse(&self, re: &mut [f64], im: &mut [f64]) {
        self.forward(im, re);
        let g = 1.0 / self.n as f64;
        re.iter_mut().chain(im.iter_mut()).for_each(|v| *v *= g);
    }
}

/// The spectrum of one side, from 0 to half the rate.
#[derive(Clone, Default)]
pub(crate) struct Bins {
    pub re: Vec<f64>,
    pub im: Vec<f64>,
}

impl Bins {
    pub fn new(n: usize) -> Self {
        Self {
            re: vec![0.0; n],
            im: vec![0.0; n],
        }
    }
    fn clear(&mut self) {
        self.re.fill(0.0);
        self.im.fill(0.0);
    }
}

/// Two real signals went through one transform as its two halves: take their spectra apart.
fn part_sides(re: &[f64], im: &[f64], out: &mut [Bins; 2]) {
    let n = re.len();
    for k in 0..=n / 2 {
        let m = (n - k) % n;
        out[0].re[k] = 0.5 * (re[k] + re[m]);
        out[0].im[k] = 0.5 * (im[k] - im[m]);
        out[1].re[k] = 0.5 * (im[k] + im[m]);
        out[1].im[k] = 0.5 * (re[m] - re[k]);
    }
}

fn join_sides(b: &[Bins; 2], re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    for k in 0..=n / 2 {
        let (lr, li, rr, ri) = (b[0].re[k], b[0].im[k], b[1].re[k], b[1].im[k]);
        re[k] = lr - ri;
        im[k] = li + rr;
        let m = (n - k) % n;
        if m != k {
            re[m] = lr + ri;
            im[m] = rr - li;
        }
    }
}

/// Works on a signal as overlapping spectra, four over every frame. Holds it back by its size.
pub(crate) struct Spectra {
    fft: Fft,
    window: Vec<f64>,
    input: [Vec<f64>; 2],
    output: [Vec<f64>; 2],
    at: usize,
    re: Vec<f64>,
    im: Vec<f64>,
    bins: [Bins; 2],
}

impl Spectra {
    /// `finer`: how many times more bins than the frame needs, a power of two.
    pub fn new(n: usize, finer: usize) -> Self {
        let z = || vec![0.0; n];
        let full = n * finer;
        Self {
            fft: Fft::new(full),
            window: (0..n)
                .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos())
                .collect(),
            input: [z(), z()],
            output: [z(), z()],
            at: 0,
            re: vec![0.0; full],
            im: vec![0.0; full],
            bins: [Bins::new(full / 2 + 1), Bins::new(full / 2 + 1)],
        }
    }

    /// Put a frame in and get the one from `size` frames ago, changed by `edit`.
    #[inline]
    pub fn tick(&mut self, x: Frame, edit: impl FnOnce(&mut [Bins; 2])) -> [f64; 2] {
        let (n, p) = (self.window.len(), self.at);
        let mut y = [0.0; 2];
        for c in 0..2 {
            self.input[c][p] = x[c] as f64;
            y[c] = std::mem::take(&mut self.output[c][p]);
        }
        self.at = (p + 1) % n;
        if self.at.is_multiple_of(n / 4) {
            let at = self.at;
            for i in 0..n {
                let (j, w) = ((at + i) % n, self.window[i]);
                self.re[i] = self.input[0][j] * w;
                self.im[i] = self.input[1][j] * w;
            }
            self.re[n..].fill(0.0);
            self.im[n..].fill(0.0);
            self.fft.forward(&mut self.re, &mut self.im);
            part_sides(&self.re, &self.im, &mut self.bins);
            edit(&mut self.bins);
            join_sides(&self.bins, &mut self.re, &mut self.im);
            self.fft.inverse(&mut self.re, &mut self.im);
            for i in 0..n {
                let (j, w) = ((at + i) % n, self.window[i] / 1.5);
                self.output[0][j] += self.re[i] * w;
                self.output[1][j] += self.im[i] * w;
            }
        }
        y
    }
}

/// Convolution with a long response, in parts of one size. Holds the signal back by one part.
pub(crate) struct Conv {
    part: usize,
    fft: Arc<Fft>,
    /// The response, part by part, a spectrum for each side.
    kernel: Arc<Vec<[Bins; 2]>>,
    /// The spectra of the input so far, newest at `at`.
    seen: Vec<[Bins; 2]>,
    at: usize,
    input: [Vec<f64>; 2],
    output: [Vec<f64>; 2],
    fill: usize,
    sum: [Bins; 2],
    re: Vec<f64>,
    im: Vec<f64>,
}

impl Conv {
    pub fn new(part: usize, response: &[[f64; 2]]) -> Self {
        let fft = Arc::new(Fft::new(part * 2));
        let kernel = Self::spectra(&fft, part, response);
        let z = || vec![0.0; part * 2];
        let empty = || [Bins::new(part + 1), Bins::new(part + 1)];
        Self {
            part,
            seen: (0..kernel.len()).map(|_| empty()).collect(),
            fft,
            kernel: Arc::new(kernel),
            at: 0,
            input: [z(), z()],
            output: [vec![0.0; part], vec![0.0; part]],
            fill: 0,
            sum: empty(),
            re: z(),
            im: z(),
        }
    }

    fn spectra(fft: &Fft, part: usize, response: &[[f64; 2]]) -> Vec<[Bins; 2]> {
        response
            .chunks(part)
            .map(|c| {
                let (mut re, mut im) = (vec![0.0; part * 2], vec![0.0; part * 2]);
                for (i, f) in c.iter().enumerate() {
                    re[i] = f[0];
                    im[i] = f[1];
                }
                fft.forward(&mut re, &mut im);
                let mut b = [Bins::new(part + 1), Bins::new(part + 1)];
                part_sides(&re, &im, &mut b);
                b
            })
            .collect()
    }

    #[inline]
    pub fn tick(&mut self, x: [f64; 2]) -> [f64; 2] {
        let p = self.part;
        let y = [self.output[0][self.fill], self.output[1][self.fill]];
        for c in 0..2 {
            self.input[c][p + self.fill] = x[c];
        }
        self.fill += 1;
        if self.fill == p {
            self.fill = 0;
            self.turn_over();
        }
        y
    }

    fn turn_over(&mut self) {
        let p = self.part;
        if self.kernel.is_empty() {
            return;
        }
        self.re.copy_from_slice(&self.input[0]);
        self.im.copy_from_slice(&self.input[1]);
        for c in 0..2 {
            self.input[c].copy_within(p.., 0);
        }
        self.fft.forward(&mut self.re, &mut self.im);
        let n = self.seen.len();
        self.at = (self.at + n - 1) % n;
        part_sides(&self.re, &self.im, &mut self.seen[self.at]);
        for (c, sum) in self.sum.iter_mut().enumerate() {
            sum.clear();
            for (k, h) in self.kernel.iter().enumerate() {
                let (x, h) = (&self.seen[(self.at + k) % n][c], &h[c]);
                let of = x.re.iter().zip(&x.im).zip(h.re.iter().zip(&h.im));
                for ((sr, si), ((a, b), (c, d))) in sum.re.iter_mut().zip(&mut sum.im).zip(of) {
                    *sr += a * c - b * d;
                    *si += a * d + b * c;
                }
            }
        }
        join_sides(&self.sum, &mut self.re, &mut self.im);
        self.fft.inverse(&mut self.re, &mut self.im);
        self.output[0].copy_from_slice(&self.re[p..]);
        self.output[1].copy_from_slice(&self.im[p..]);
    }
}

// ------------------------------------------------------------------------------------------------ oversampling

const OVER_TAPS: usize = 129;
/// How far going up to four times the rate and back holds the signal back.
pub(crate) const OVER_LATENCY: usize = (OVER_TAPS - 1) / 4;

const UP_TAPS: usize = OVER_TAPS / 4 + 1;

/// The last `N` numbers in one piece, newest last.
struct Run<const N: usize> {
    buf: Vec<f64>,
    at: usize,
}

impl<const N: usize> Run<N> {
    fn new() -> Self {
        Self {
            buf: vec![0.0; N * 2],
            at: 0,
        }
    }
    #[inline]
    fn push(&mut self, x: f64) {
        let x = clean(x);
        self.buf[self.at] = x;
        self.buf[self.at + N] = x;
        self.at = (self.at + 1) % N;
    }
    #[inline]
    fn dot(&self, k: &[f64; N]) -> f64 {
        let x = &self.buf[self.at..self.at + N];
        let mut sum = [0.0; 8];
        let (a, b) = (x.chunks_exact(8), k.chunks_exact(8));
        let rest: f64 = a
            .remainder()
            .iter()
            .zip(b.remainder())
            .map(|(x, k)| x * k)
            .sum();
        for (x, k) in a.zip(b) {
            for i in 0..8 {
                sum[i] += x[i] * k[i];
            }
        }
        sum.iter().sum::<f64>() + rest
    }
}

/// Runs a curve at four times the rate, so the new harmonics that would fold back as false tones are filtered out instead.
pub(crate) struct Over {
    /// Turned round, to lie along the oldest first.
    up_taps: [[f64; UP_TAPS]; 4],
    down_taps: [f64; OVER_TAPS],
    up: [Run<UP_TAPS>; 2],
    down: [Run<OVER_TAPS>; 2],
}

impl Over {
    /// `held`: how far the curve itself holds the signal back, in quarter frames; the way down makes up for it.
    pub fn new(held: f64) -> Self {
        // a windowed sinc (Kaiser, 80 dB) with its corner at half the original rate
        let bessel = |x: f64| {
            let (mut sum, mut term) = (1.0, 1.0);
            for k in 1..32 {
                term *= (x / (2.0 * k as f64)).powi(2);
                sum += term;
            }
            sum
        };
        let kernel = |shift: f64| {
            let mid = (OVER_TAPS / 2) as f64;
            let mut taps: [f64; OVER_TAPS] = std::array::from_fn(|i| {
                let x = i as f64 - mid + shift;
                let sinc = if x == 0.0 {
                    1.0
                } else {
                    (PI * x / 4.0).sin() / (PI * x / 4.0)
                };
                sinc * bessel(7.86 * (1.0 - (x / mid).powi(2)).max(0.0).sqrt()) / bessel(7.86)
            });
            let sum: f64 = taps.iter().sum();
            taps.iter_mut().for_each(|t| *t /= sum);
            taps
        };
        let (up, mut down) = (kernel(0.0), kernel(held));
        if held > 0.0 {
            // averaging two neighbours also dulls the very top a little: lift it by as much
            let was = down;
            for (i, t) in down.iter_mut().enumerate() {
                let near = |k: usize| was.get(k).copied().unwrap_or(0.0);
                *t = 1.25 * was[i] - 0.125 * (near(i.wrapping_sub(1)) + near(i + 1));
            }
        }
        down.reverse();
        Self {
            up_taps: std::array::from_fn(|p| {
                std::array::from_fn(|i| up.get(p + 4 * (UP_TAPS - 1 - i)).map_or(0.0, |t| t * 4.0))
            }),
            down_taps: down,
            up: [Run::new(), Run::new()],
            down: [Run::new(), Run::new()],
        }
    }

    /// One frame of one side through `curve`, `OVER_LATENCY` frames late.
    #[inline]
    pub fn tick(&mut self, side: usize, x: f64, mut curve: impl FnMut(f64) -> f64) -> f64 {
        let (up, down) = (&mut self.up[side], &mut self.down[side]);
        up.push(x);
        let mut y = 0.0;
        for (phase, taps) in self.up_taps.iter().enumerate() {
            down.push(curve(up.dot(taps)));
            if phase == 0 {
                y = down.dot(&self.down_taps);
            }
        }
        y
    }
}
