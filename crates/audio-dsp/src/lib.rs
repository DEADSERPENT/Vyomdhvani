//! Real-time-safe DSP primitives: smoothing, biquads, parametric EQ, LR4 crossover,
//! lookahead limiter and meters. Everything allocates in `new`, never in `process`.

pub mod fx;
pub mod rack;
pub mod spectrum;

use std::f64::consts::PI;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

pub fn db_to_lin(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

pub fn lin_to_db(x: f64) -> f64 {
    if x <= 0.0 {
        f64::NEG_INFINITY
    } else {
        20.0 * x.log10()
    }
}

/// One-pole smoothed parameter.
#[derive(Clone, Copy, Debug)]
pub struct Smoothed {
    pub current: f64,
    pub target: f64,
    coeff: f64,
}

impl Smoothed {
    pub fn new(value: f64, sample_rate: u32, time_secs: f64) -> Self {
        Self {
            current: value,
            target: value,
            coeff: 1.0 - (-1.0 / (time_secs * sample_rate as f64)).exp(),
        }
    }
    #[inline]
    #[allow(clippy::should_implement_trait)] // a smoother is stepped per sample, not an iterator
    pub fn next(&mut self) -> f64 {
        self.current += (self.target - self.current) * self.coeff;
        self.current
    }
    pub fn is_settled(&self) -> bool {
        (self.target - self.current).abs() < 1e-9
    }
}

// ---------------------------------------------------------------- biquad

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiquadCoeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl BiquadCoeffs {
    pub const IDENTITY: Self = Self {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    fn norm(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    fn parts(rate: f64, freq: f64, q: f64) -> (f64, f64, f64) {
        let f = freq.clamp(10.0, rate * 0.49);
        let w0 = 2.0 * PI * f / rate;
        (w0.cos(), w0.sin(), w0.sin() / (2.0 * q.max(0.05)))
    }

    pub fn peaking(rate: f64, freq: f64, gain_db: f64, q: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let (c, _, al) = Self::parts(rate, freq, q);
        Self::norm(
            1.0 + al * a,
            -2.0 * c,
            1.0 - al * a,
            1.0 + al / a,
            -2.0 * c,
            1.0 - al / a,
        )
    }

    pub fn low_shelf(rate: f64, freq: f64, gain_db: f64, q: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let (c, _, al) = Self::parts(rate, freq, q);
        let s = 2.0 * a.sqrt() * al;
        Self::norm(
            a * ((a + 1.0) - (a - 1.0) * c + s),
            2.0 * a * ((a - 1.0) - (a + 1.0) * c),
            a * ((a + 1.0) - (a - 1.0) * c - s),
            (a + 1.0) + (a - 1.0) * c + s,
            -2.0 * ((a - 1.0) + (a + 1.0) * c),
            (a + 1.0) + (a - 1.0) * c - s,
        )
    }

    pub fn high_shelf(rate: f64, freq: f64, gain_db: f64, q: f64) -> Self {
        let a = 10f64.powf(gain_db / 40.0);
        let (c, _, al) = Self::parts(rate, freq, q);
        let s = 2.0 * a.sqrt() * al;
        Self::norm(
            a * ((a + 1.0) + (a - 1.0) * c + s),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
            a * ((a + 1.0) + (a - 1.0) * c - s),
            (a + 1.0) - (a - 1.0) * c + s,
            2.0 * ((a - 1.0) - (a + 1.0) * c),
            (a + 1.0) - (a - 1.0) * c - s,
        )
    }

    /// 2nd-order high-pass with a chosen Q (the BS.1770 RLB stage uses Q 0.5).
    pub fn highpass_q(rate: f64, freq: f64, q: f64) -> Self {
        let (c, _, al) = Self::parts(rate, freq, q);
        Self::norm(
            (1.0 + c) / 2.0,
            -(1.0 + c),
            (1.0 + c) / 2.0,
            1.0 + al,
            -2.0 * c,
            1.0 - al,
        )
    }

    /// Band-pass with constant 0 dB peak gain (RBJ). Used to solo what an EQ band acts on.
    pub fn bandpass(rate: f64, freq: f64, q: f64) -> Self {
        let (c, _, al) = Self::parts(rate, freq, q);
        Self::norm(al, 0.0, -al, 1.0 + al, -2.0 * c, 1.0 - al)
    }

    /// 2nd-order Butterworth low-pass.
    pub fn lowpass(rate: f64, freq: f64) -> Self {
        let (c, _, al) = Self::parts(rate, freq, std::f64::consts::FRAC_1_SQRT_2);
        Self::norm(
            (1.0 - c) / 2.0,
            1.0 - c,
            (1.0 - c) / 2.0,
            1.0 + al,
            -2.0 * c,
            1.0 - al,
        )
    }

    /// 2nd-order Butterworth high-pass.
    pub fn highpass(rate: f64, freq: f64) -> Self {
        let (c, _, al) = Self::parts(rate, freq, std::f64::consts::FRAC_1_SQRT_2);
        Self::norm(
            (1.0 + c) / 2.0,
            -(1.0 + c),
            (1.0 + c) / 2.0,
            1.0 + al,
            -2.0 * c,
            1.0 - al,
        )
    }

    /// Magnitude response at `freq`.
    pub fn magnitude_at(&self, rate: f64, freq: f64) -> f64 {
        let w = 2.0 * PI * freq / rate;
        let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
        let (nr, ni) = (
            self.b0 + self.b1 * c1 + self.b2 * c2,
            -(self.b1 * s1 + self.b2 * s2),
        );
        let (dr, di) = (
            1.0 + self.a1 * c1 + self.a2 * c2,
            -(self.a1 * s1 + self.a2 * s2),
        );
        ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt()
    }
}

/// Transposed direct form II state for one channel.
#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad {
    z1: f64,
    z2: f64,
}

impl Biquad {
    #[inline]
    pub fn tick(&mut self, c: &BiquadCoeffs, x: f64) -> f64 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

// ---------------------------------------------------------------- EQ

pub const MAX_EQ_BANDS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BandKind {
    Peaking,
    LowShelf,
    HighShelf,
    /// Not an EQ band: a band-pass at the band's frequency and Q, used to solo a band. Gain is ignored.
    BandPass,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqBand {
    pub kind: BandKind,
    pub freq: f64,
    pub gain_db: f64,
    pub q: f64,
}

/// How much louder (+) or quieter (-) the EQ makes pink noise as the BS.1770 meter hears it, in dB: the
/// K-weighted mean power of the combined response across 20 Hz to 20 kHz with equal weight per octave,
/// which is what pink noise has. Used by the EQ's auto-gain. Bands at 0 dB contribute nothing.
pub fn eq_loudness_change_db(bands: &[EqBand], rate: f64) -> f64 {
    const POINTS: usize = 512;
    let hi = 20000f64.min(rate * 0.45);
    let coeffs: Vec<BiquadCoeffs> = bands
        .iter()
        .take(MAX_EQ_BANDS)
        .filter(|b| b.gain_db.abs() >= 1e-6)
        .map(|b| match b.kind {
            BandKind::Peaking => BiquadCoeffs::peaking(rate, b.freq, b.gain_db, b.q),
            BandKind::LowShelf => BiquadCoeffs::low_shelf(rate, b.freq, b.gain_db, b.q),
            BandKind::HighShelf => BiquadCoeffs::high_shelf(rate, b.freq, b.gain_db, b.q),
            BandKind::BandPass => BiquadCoeffs::bandpass(rate, b.freq, b.q),
        })
        .collect();
    if coeffs.is_empty() {
        return 0.0;
    }
    // BS.1770 K-weighting: a high shelf (+4 dB above ~1.7 kHz) and the 38 Hz RLB high-pass.
    let k = [
        BiquadCoeffs::high_shelf(rate, 1681.97, 3.99984, 0.70717),
        BiquadCoeffs::highpass_q(rate, 38.135, 0.5003),
    ];
    let (mut num, mut den) = (0.0f64, 0.0f64);
    for i in 0..POINTS {
        let f = 20.0 * (hi / 20.0).powf(i as f64 / (POINTS - 1) as f64);
        let w = k
            .iter()
            .map(|c| c.magnitude_at(rate, f))
            .product::<f64>()
            .powi(2);
        let p = coeffs
            .iter()
            .map(|c| c.magnitude_at(rate, f))
            .product::<f64>()
            .powi(2);
        num += w * p;
        den += w;
    }
    let mean_power = num / den;
    10.0 * mean_power.max(1e-12).log10()
}

/// Multichannel parametric EQ. Bands at 0 dB are skipped, so a flat EQ is bit-exact.
pub struct ParametricEq {
    rate: f64,
    channels: usize,
    curve: Curve,
    /// Channels with a curve of their own in place of the common one.
    own: Vec<Option<Curve>>,
    state: Vec<Biquad>, // channels * MAX_EQ_BANDS
}

/// The filters of one set of bands.
#[derive(Clone, Copy)]
struct Curve {
    coeffs: [BiquadCoeffs; MAX_EQ_BANDS],
    active: [bool; MAX_EQ_BANDS],
}

impl Curve {
    const FLAT: Self = Self {
        coeffs: [BiquadCoeffs::IDENTITY; MAX_EQ_BANDS],
        active: [false; MAX_EQ_BANDS],
    };

    fn set(&mut self, rate: f64, bands: &[EqBand]) {
        self.active = [false; MAX_EQ_BANDS];
        for (i, b) in bands.iter().take(MAX_EQ_BANDS).enumerate() {
            if b.gain_db.abs() < 1e-6 && b.kind != BandKind::BandPass {
                continue;
            }
            self.coeffs[i] = match b.kind {
                BandKind::Peaking => BiquadCoeffs::peaking(rate, b.freq, b.gain_db, b.q),
                BandKind::LowShelf => BiquadCoeffs::low_shelf(rate, b.freq, b.gain_db, b.q),
                BandKind::HighShelf => BiquadCoeffs::high_shelf(rate, b.freq, b.gain_db, b.q),
                BandKind::BandPass => BiquadCoeffs::bandpass(rate, b.freq, b.q),
            };
            self.active[i] = true;
        }
    }

    fn is_flat(&self) -> bool {
        !self.active.iter().any(|a| *a)
    }
}

impl ParametricEq {
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        Self {
            rate: sample_rate as f64,
            channels,
            curve: Curve::FLAT,
            own: vec![None; channels],
            state: vec![Biquad::default(); channels * MAX_EQ_BANDS],
        }
    }

    /// Replace the band set (extra bands beyond `MAX_EQ_BANDS` are ignored). Filter state is kept.
    pub fn set_bands(&mut self, bands: &[EqBand]) {
        self.curve.set(self.rate, bands);
    }

    /// Give a channel bands of its own, or let it go back to the common ones.
    pub fn set_own(&mut self, channel: usize, bands: Option<&[EqBand]>) {
        if let Some(own) = self.own.get_mut(channel) {
            *own = bands.map(|b| {
                let mut c = Curve::FLAT;
                c.set(self.rate, b);
                c
            });
        }
    }

    pub fn is_flat(&self) -> bool {
        self.curve.is_flat() && self.own.iter().flatten().all(Curve::is_flat)
    }

    pub fn process(&mut self, interleaved: &mut [f32]) {
        if self.is_flat() {
            return;
        }
        for frame in interleaved.chunks_exact_mut(self.channels) {
            for (ch, s) in frame.iter_mut().enumerate() {
                let c = self.own[ch].as_ref().unwrap_or(&self.curve);
                let mut x = *s as f64;
                for b in 0..MAX_EQ_BANDS {
                    if c.active[b] {
                        x = self.state[ch * MAX_EQ_BANDS + b].tick(&c.coeffs[b], x);
                    }
                }
                *s = x as f32;
            }
        }
    }

    pub fn reset(&mut self) {
        self.state.iter_mut().for_each(Biquad::reset);
    }
}

// ---------------------------------------------------------------- crossover

#[inline]
fn cascade(s: &mut [Biquad; 2], c: &BiquadCoeffs, x: f64) -> f64 {
    let y = s[0].tick(c, x);
    s[1].tick(c, y)
}

/// Linkwitz-Riley 4th-order crossover (two cascaded Butterworth stages per branch).
/// Low + high outputs sum to an all-pass, so the crossover region is flat.
#[derive(Clone, Debug)]
pub struct Lr4 {
    lp: BiquadCoeffs,
    hp: BiquadCoeffs,
    lp_s: [Biquad; 2],
    hp_s: [Biquad; 2],
}

impl Lr4 {
    pub fn new(sample_rate: u32, freq: f64) -> Self {
        let r = sample_rate as f64;
        Self {
            lp: BiquadCoeffs::lowpass(r, freq),
            hp: BiquadCoeffs::highpass(r, freq),
            lp_s: Default::default(),
            hp_s: Default::default(),
        }
    }

    /// Returns (low, high).
    #[inline]
    pub fn tick(&mut self, x: f64) -> (f64, f64) {
        let l = cascade(&mut self.lp_s, &self.lp, x);
        let h = cascade(&mut self.hp_s, &self.hp, x);
        (l, h)
    }

    #[inline]
    pub fn low(&mut self, x: f64) -> f64 {
        cascade(&mut self.lp_s, &self.lp, x)
    }

    #[inline]
    pub fn high(&mut self, x: f64) -> f64 {
        cascade(&mut self.hp_s, &self.hp, x)
    }

    /// Move the crossover without clearing the filter state, so a live change does not click.
    pub fn set_freq(&mut self, sample_rate: u32, freq: f64) {
        let r = sample_rate as f64;
        self.lp = BiquadCoeffs::lowpass(r, freq);
        self.hp = BiquadCoeffs::highpass(r, freq);
    }

    /// Forget the signal history (the coefficients stay).
    pub fn reset(&mut self) {
        self.lp_s = Default::default();
        self.hp_s = Default::default();
    }
}

// ---------------------------------------------------------------- limiter

const TP_TAPS: usize = 16; // interpolation context on each side of a sample
const TP_WIDTH: usize = 2 * TP_TAPS;

/// 4x-oversampling interpolation kernels (phases 1..3), 32-tap Blackman-windowed sinc.
fn tp_kernels() -> [[f32; TP_WIDTH]; 3] {
    let mut k = [[0.0f32; TP_WIDTH]; 3];
    for (p, row) in k.iter_mut().enumerate() {
        let frac = (p + 1) as f64 / 4.0;
        for (i, tap) in row.iter_mut().enumerate() {
            let x = (i as f64 - TP_TAPS as f64 + 1.0) - frac;
            let sinc = if x.abs() < 1e-12 {
                1.0
            } else {
                (PI * x).sin() / (PI * x)
            };
            let t = PI * x / TP_TAPS as f64;
            let w = 0.42 + 0.5 * t.cos() + 0.08 * (2.0 * t).cos();
            *tap = (sinc * w) as f32;
        }
    }
    k
}

/// When the limiter acts it aims this far under its ceiling (0.2 dB). A moving gain reshapes the wave between samples a little, and
/// four points between samples can miss the very top of a peak; measured on loud music, that came to 0.17 dB at the most.
const AIM: f64 = 0.977_237_220_955_810_7;

/// True-peak lookahead brickwall limiter.
///
/// Detection runs on a 4x-oversampled signal, so inter-sample peaks are held to the ceiling, not
/// just sample peaks. The required gain is window-minimised and box-averaged over the lookahead
/// length, which guarantees every output sample sits at or below the ceiling. Adds
/// `latency_frames()` of delay (lookahead + interpolation context).
pub struct Limiter {
    channels: usize,
    ceiling: f64,
    n: usize, // lookahead window
    delay_frames: usize,
    delay: Vec<f32>, // delay_frames * channels
    delay_pos: usize,
    hist: Vec<f32>, // TP_WIDTH * channels, circular (frame-major)
    hist_pos: usize,
    /// For each place in the window, its weight in the three interpolated points (the fourth is unused).
    kernels: [[f32; 4]; TP_WIDTH],
    /// The requirements that can still become the window's minimum, oldest first and rising: (frame, gain). Its front is the
    /// minimum of the last `n`, found without looking through them all.
    req: std::collections::VecDeque<(u64, f64)>,
    frame: u64,
    mins: Vec<f64>, // n
    pos: usize,
    sum_mins: f64,
    release: f64,
    held_gain: f64,
    enabled: bool,
    pub gain_reduction_db: f64,
}

impl Limiter {
    pub fn new(
        sample_rate: u32,
        channels: usize,
        ceiling_db: f64,
        lookahead_ms: f64,
        release_ms: f64,
    ) -> Self {
        let n = ((lookahead_ms * 0.001 * sample_rate as f64).round() as usize).max(2);
        let delay_frames = n + TP_TAPS - 1;
        Self {
            channels,
            ceiling: db_to_lin(ceiling_db),
            n,
            delay_frames,
            delay: vec![0.0; delay_frames * channels],
            delay_pos: 0,
            hist: vec![0.0; TP_WIDTH * channels],
            hist_pos: 0,
            kernels: {
                let k = tp_kernels();
                std::array::from_fn(|i| [k[0][i], k[1][i], k[2][i], 0.0])
            },
            req: std::collections::VecDeque::with_capacity(n + 1),
            frame: 0,
            mins: vec![1.0; n],
            pos: 0,
            sum_mins: n as f64,
            release: (-1.0 / (release_ms * 0.001 * sample_rate as f64)).exp(),
            held_gain: 1.0,
            enabled: true,
            gain_reduction_db: 0.0,
        }
    }

    pub fn latency_frames(&self) -> usize {
        self.delay_frames
    }

    pub fn set_ceiling_db(&mut self, db: f64) {
        self.ceiling = db_to_lin(db);
    }

    pub fn set_release_ms(&mut self, sample_rate: u32, ms: f64) {
        self.release = (-1.0 / (ms * 0.001 * sample_rate as f64)).exp();
    }

    /// A disabled limiter is a true bypass: no gain and no latency. Re-enabling clears its state.
    pub fn set_enabled(&mut self, on: bool) {
        if on && !self.enabled {
            self.reset();
        }
        self.enabled = on;
    }

    /// True peak (over all channels) of the frame at the centre of the history window: the sample
    /// itself and the three interpolated points between it and the next sample.
    fn centre_true_peak(&self) -> f64 {
        let ch = self.channels;
        let mut peak = 0.0f32;
        // oldest frame first; the three points are summed side by side
        let (new, old) = self.hist.split_at(self.hist_pos * ch);
        for c in 0..ch {
            let mut acc = [0.0f32; 4];
            let mut centre = 0.0f32;
            let mut i = 0;
            for part in [old, new] {
                for frame in part.chunks_exact(ch) {
                    let x = frame[c];
                    if i == TP_TAPS - 1 {
                        centre = x;
                    }
                    let k = &self.kernels[i];
                    for (a, k) in acc.iter_mut().zip(k) {
                        *a += x * k;
                    }
                    i += 1;
                }
            }
            peak = acc
                .iter()
                .fold(peak.max(centre.abs()), |p, a| p.max(a.abs()));
        }
        peak as f64
    }

    pub fn process(&mut self, interleaved: &mut [f32]) {
        if !self.enabled {
            self.gain_reduction_db = 0.0;
            return;
        }
        let ch = self.channels;
        let mut worst = 1.0f64;
        for frame in interleaved.chunks_exact_mut(ch) {
            // 1. push the new frame into the interpolation history (oldest frame is overwritten)
            let base = self.hist_pos * ch;
            self.hist[base..base + ch].copy_from_slice(frame);
            self.hist_pos = (self.hist_pos + 1) % TP_WIDTH;

            // 2. true peak at the window centre (TP_TAPS frames behind the newest sample)
            let peak = self.centre_true_peak();
            let needed = if peak > self.ceiling {
                self.ceiling * AIM / peak
            } else {
                1.0
            };

            // 3. attack is instant in `req`; release recovers toward unity but never above `needed`
            self.held_gain =
                needed.min(self.held_gain + (1.0 - self.held_gain) * (1.0 - self.release));
            while self.req.back().is_some_and(|r| r.1 >= self.held_gain) {
                self.req.pop_back();
            }
            self.req.push_back((self.frame, self.held_gain));
            if self.req[0].0 + self.n as u64 <= self.frame {
                self.req.pop_front();
            }
            self.frame += 1;

            // 4. window-minimum of the requirement over the lookahead, then a box average
            let m = self.req[0].1;
            self.sum_mins += m - self.mins[self.pos];
            self.mins[self.pos] = m;
            let gain = (self.sum_mins / self.n as f64).min(1.0);
            worst = worst.min(gain);

            // 5. emit the delayed frame with the gain
            let d = self.delay_pos * ch;
            for c in 0..ch {
                let delayed = self.delay[d + c];
                self.delay[d + c] = frame[c];
                frame[c] = (delayed as f64 * gain) as f32;
            }
            self.delay_pos = (self.delay_pos + 1) % self.delay_frames;
            self.pos = (self.pos + 1) % self.n;
            if self.pos == 0 {
                // The running sum picks up a rounding error with every update; once per lap of the window, recompute it exactly so
                // it cannot drift over a long session.
                self.sum_mins = self.mins.iter().sum();
            }
        }
        self.gain_reduction_db = -lin_to_db(worst);
    }

    pub fn reset(&mut self) {
        self.delay.fill(0.0);
        self.hist.fill(0.0);
        self.req.clear();
        self.frame = 0;
        self.mins.fill(1.0);
        self.sum_mins = self.n as f64;
        self.held_gain = 1.0;
        self.gain_reduction_db = 0.0;
    }
}

// ---------------------------------------------------------------- meters

/// Lock-free meter shared between the render thread (writer) and UI (reader).
/// Floats are stored as bit patterns; for non-negative values bit order equals numeric order,
/// so `fetch_max` keeps the true peak.
pub struct Meters {
    peaks: Vec<AtomicU32>,
    gain_reduction: AtomicU32,
    /// Compressor gain reduction in dB (positive), maximum since the last read.
    comp_reduction: AtomicU32,
    /// Per-channel sum of squares (f64 bits) and frame count since the last read, for RMS.
    sumsq: Vec<AtomicU64>,
    rms_frames: AtomicU64,
    /// Peak of the source signal before any processing (max over channels, since last read).
    input_peak: AtomicU32,
    /// Output samples at or beyond full scale since the track was loaded (cumulative).
    clipped: AtomicU32,
    /// Orbit phase (radians) published by the active spatial processor; NaN when none.
    phase: AtomicU32,
    /// Source signal before any processing, and the final output, as mono rings for the spectrum display.
    pre_tap: spectrum::SpectrumTap,
    post_tap: spectrum::SpectrumTap,
    /// The first two output channels on their own, for the stereo scope.
    scope_l: spectrum::SpectrumTap,
    scope_r: spectrum::SpectrumTap,
    sample_rate: AtomicU32,
}

impl Meters {
    pub fn new(channels: usize) -> Arc<Self> {
        Arc::new(Self {
            peaks: (0..channels).map(|_| AtomicU32::new(0)).collect(),
            gain_reduction: AtomicU32::new(0),
            comp_reduction: AtomicU32::new(0),
            sumsq: (0..channels).map(|_| AtomicU64::new(0)).collect(),
            rms_frames: AtomicU64::new(0),
            input_peak: AtomicU32::new(0),
            clipped: AtomicU32::new(0),
            phase: AtomicU32::new(f32::NAN.to_bits()),
            pre_tap: spectrum::SpectrumTap::new(),
            post_tap: spectrum::SpectrumTap::new(),
            scope_l: spectrum::SpectrumTap::new(),
            scope_r: spectrum::SpectrumTap::new(),
            sample_rate: AtomicU32::new(0),
        })
    }

    pub fn set_sample_rate(&self, rate: u32) {
        self.sample_rate.store(rate, Ordering::Relaxed);
    }

    /// Render thread: feed the spectrum taps (source before processing, output after the limiter).
    pub fn tap_pre(&self, interleaved: &[f32], channels: usize) {
        self.pre_tap.push(interleaved, channels);
    }

    pub fn tap_post(&self, interleaved: &[f32], channels: usize) {
        self.post_tap.push(interleaved, channels);
        self.scope_l.push_channel(interleaved, channels, 0);
        self.scope_r
            .push_channel(interleaved, channels, if channels > 1 { 1 } else { 0 });
    }

    /// UI thread: the most recent output samples of the left and right channels (the same signal twice for mono).
    pub fn scope(&self) -> (Vec<f32>, Vec<f32>) {
        (self.scope_l.snapshot(), self.scope_r.snapshot())
    }

    /// UI thread: band spectra in dBFS of the source and of the output, and the sample rate (0 when unknown).
    pub fn spectra(&self) -> (Vec<f32>, Vec<f32>, u32) {
        let rate = self.sample_rate.load(Ordering::Relaxed);
        (
            spectrum::analyse(&self.pre_tap.snapshot(), rate),
            spectrum::analyse(&self.post_tap.snapshot(), rate),
            rate,
        )
    }

    pub fn update(&self, interleaved: &[f32], gain_reduction_db: f64) {
        let ch = self.peaks.len();
        let mut local = [0.0f32; 16];
        let mut energy = [0.0f64; 16];
        let mut clipped = 0u32;
        for frame in interleaved.chunks_exact(ch) {
            for (c, s) in frame.iter().enumerate().take(16) {
                local[c] = local[c].max(s.abs());
                energy[c] += (*s as f64) * (*s as f64);
                clipped += (s.abs() >= 1.0) as u32;
            }
        }
        if clipped > 0 {
            self.clipped.fetch_add(clipped, Ordering::Relaxed);
        }
        for c in 0..ch.min(16) {
            self.peaks[c].fetch_max(local[c].to_bits(), Ordering::Relaxed);
        }
        self.gain_reduction.fetch_max(
            (gain_reduction_db as f32).max(0.0).to_bits(),
            Ordering::Relaxed,
        );
        // Sums are accumulated with a compare-and-swap so a UI read between the load and the store cannot be lost or doubled.
        for c in 0..ch.min(16) {
            let cell = &self.sumsq[c];
            let mut cur = cell.load(Ordering::Relaxed);
            loop {
                let next = (f64::from_bits(cur) + energy[c]).to_bits();
                match cell.compare_exchange_weak(cur, next, Ordering::Relaxed, Ordering::Relaxed) {
                    Ok(_) => break,
                    Err(seen) => cur = seen,
                }
            }
        }
        self.rms_frames
            .fetch_add((interleaved.len() / ch) as u64, Ordering::Relaxed);
    }

    /// Render thread: the compressor's current reduction (the value is 0 or negative, as the chain reports it).
    pub fn update_compressor(&self, gain_reduction_db: f32) {
        self.comp_reduction
            .fetch_max((-gain_reduction_db).max(0.0).to_bits(), Ordering::Relaxed);
    }

    /// Compressor reduction in dB (positive) since the last call, then resets.
    pub fn take_compressor_reduction_db(&self) -> f32 {
        f32::from_bits(self.comp_reduction.swap(0, Ordering::Relaxed))
    }

    /// RMS per channel since the last call (linear), then resets. Averaged over every frame rendered in that time.
    pub fn take_rms(&self) -> Vec<f32> {
        let frames = self.rms_frames.swap(0, Ordering::Relaxed).max(1) as f64;
        self.sumsq
            .iter()
            .map(|s| (f64::from_bits(s.swap(0, Ordering::Relaxed)) / frames).sqrt() as f32)
            .collect()
    }

    /// Record the source level before processing.
    pub fn update_input(&self, interleaved: &[f32]) {
        let peak = interleaved.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        self.input_peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
    }

    /// Source peak since the last call (linear), then resets.
    pub fn take_input_peak(&self) -> f32 {
        f32::from_bits(self.input_peak.swap(0, Ordering::Relaxed))
    }

    /// Output samples at or beyond full scale so far (cumulative; clear with `reset_clipped`).
    pub fn clipped_samples(&self) -> u32 {
        self.clipped.load(Ordering::Relaxed)
    }

    pub fn reset_clipped(&self) {
        self.clipped.store(0, Ordering::Relaxed);
    }

    /// Peak per channel since the last call (linear), then resets.
    pub fn take_peaks(&self) -> Vec<f32> {
        self.peaks
            .iter()
            .map(|p| f32::from_bits(p.swap(0, Ordering::Relaxed)))
            .collect()
    }

    pub fn set_phase(&self, radians: Option<f32>) {
        self.phase
            .store(radians.unwrap_or(f32::NAN).to_bits(), Ordering::Relaxed);
    }

    pub fn phase(&self) -> Option<f32> {
        let v = f32::from_bits(self.phase.load(Ordering::Relaxed));
        v.is_finite().then_some(v)
    }

    pub fn take_gain_reduction_db(&self) -> f32 {
        f32::from_bits(self.gain_reduction.swap(0, Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pink_noise_loudness_change_has_the_right_sign_and_cancels_when_compensated() {
        let eq = |kind, f, g| EqBand {
            kind,
            freq: f,
            gain_db: g,
            q: 1.0,
        };
        assert_eq!(eq_loudness_change_db(&[], 48000.0), 0.0);
        assert_eq!(
            eq_loudness_change_db(&[eq(BandKind::Peaking, 1000.0, 0.0)], 48000.0),
            0.0
        );
        let boost = eq_loudness_change_db(&[eq(BandKind::Peaking, 1000.0, 6.0)], 48000.0);
        let cut = eq_loudness_change_db(&[eq(BandKind::Peaking, 1000.0, -6.0)], 48000.0);
        assert!(
            boost > 0.2 && boost < 6.0,
            "a narrow +6 dB boost adds a little loudness, got {boost}"
        );
        assert!(cut < -0.2 && cut > -6.0, "got {cut}");
        // A wide boost adds more than a narrow one.
        let wide = eq_loudness_change_db(
            &[EqBand {
                kind: BandKind::Peaking,
                freq: 1000.0,
                gain_db: 6.0,
                q: 0.3,
            }],
            48000.0,
        );
        assert!(wide > boost + 0.5, "wide {wide} vs narrow {boost}");
        let two = eq_loudness_change_db(
            &[
                eq(BandKind::LowShelf, 100.0, 4.0),
                eq(BandKind::Peaking, 3000.0, 3.0),
            ],
            48000.0,
        );
        assert!(two > 0.5, "two boosts add loudness, got {two}");
    }

    #[test]
    fn the_scope_tap_keeps_left_and_right_apart_and_in_order() {
        let m = Meters::new(2);
        let block: Vec<f32> = (0..spectrum::FFT_LEN + 50)
            .flat_map(|i| [i as f32, -(i as f32)])
            .collect();
        m.tap_post(&block, 2);
        let (l, r) = m.scope();
        assert_eq!((l.len(), r.len()), (spectrum::FFT_LEN, spectrum::FFT_LEN));
        assert_eq!(l[spectrum::FFT_LEN - 1], (spectrum::FFT_LEN + 49) as f32);
        assert!(
            l.iter().zip(&r).all(|(a, b)| *a == -*b),
            "right is the negated left, sample for sample"
        );
        assert!(
            l.windows(2).all(|w| w[1] == w[0] + 1.0),
            "oldest first, contiguous"
        );
        let mono = Meters::new(1);
        mono.tap_post(&[0.5, -0.5, 0.25], 1);
        let (ml, mr) = mono.scope();
        assert_eq!(ml, mr, "a mono output feeds both sides");
    }

    #[test]
    fn bandpass_passes_its_centre_and_rejects_far_away() {
        let c = BiquadCoeffs::bandpass(48000.0, 1000.0, 2.0);
        assert!(
            (c.magnitude_at(48000.0, 1000.0) - 1.0).abs() < 1e-6,
            "unity at the centre"
        );
        assert!(c.magnitude_at(48000.0, 100.0) < 0.1, "100 Hz is rejected");
        assert!(c.magnitude_at(48000.0, 10000.0) < 0.2, "10 kHz is rejected");
        let narrow = BiquadCoeffs::bandpass(48000.0, 1000.0, 8.0);
        assert!(
            narrow.magnitude_at(48000.0, 1500.0) < c.magnitude_at(48000.0, 1500.0),
            "a higher Q is narrower"
        );
    }

    #[test]
    fn a_solo_band_is_applied_even_at_zero_gain() {
        let mut eq = ParametricEq::new(48000, 1);
        eq.set_bands(&[EqBand {
            kind: BandKind::BandPass,
            freq: 1000.0,
            gain_db: 0.0,
            q: 2.0,
        }]);
        assert!(!eq.is_flat());
        let mut quiet_low: Vec<f32> = (0..4800)
            .map(|i| (2.0 * PI * 100.0 * i as f64 / 48000.0).sin() as f32)
            .collect();
        let before: f64 = quiet_low.iter().map(|x| (*x as f64).powi(2)).sum();
        eq.process(&mut quiet_low);
        let after: f64 = quiet_low[2400..]
            .iter()
            .map(|x| (*x as f64).powi(2))
            .sum::<f64>()
            * 2.0;
        assert!(
            after < before * 0.02,
            "100 Hz is cut hard by a 1 kHz band-pass"
        );
    }

    #[test]
    fn meters_publish_pre_and_post_spectra_of_what_the_render_thread_wrote() {
        let m = Meters::new(2);
        m.set_sample_rate(48000);
        let tone = |f: f64, a: f64| -> Vec<f32> {
            (0..spectrum::FFT_LEN * 2)
                .flat_map(|i| {
                    let v = (a * (2.0 * PI * f * i as f64 / 48000.0).sin()) as f32;
                    [v, v]
                })
                .collect()
        };
        m.tap_pre(&tone(1000.0, 0.5), 2);
        m.tap_post(&tone(4000.0, 0.25), 2);
        let (pre, post, rate) = m.spectra();
        assert_eq!(rate, 48000);
        let top = |s: &[f32]| {
            s.iter()
                .cloned()
                .enumerate()
                .fold(
                    (0usize, f32::MIN),
                    |a, (i, v)| if v > a.1 { (i, v) } else { a },
                )
                .0
        };
        let c = spectrum::band_centres(48000);
        assert!(
            (c[top(&pre)] as f64 / 1000.0).log2().abs() < 0.12
                && (c[top(&post)] as f64 / 4000.0).log2().abs() < 0.12
        );
        // Unknown rate gives an empty display rather than a wrong one.
        assert!(Meters::new(2).spectra().0.iter().all(|v| *v <= -100.0));
    }

    fn sine(rate: f64, f: f64, amp: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (amp * (2.0 * PI * f * i as f64 / rate).sin()) as f32)
            .collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    #[test]
    fn a_channel_with_its_own_curve_leaves_the_others_as_they_are() {
        let band = |gain_db| {
            [EqBand {
                kind: BandKind::Peaking,
                freq: 1000.0,
                gain_db,
                q: 1.0,
            }]
        };
        let input: Vec<f32> = (0..6 * 4800)
            .map(|i| ((i / 6) as f32 * 0.13).sin() * 0.4)
            .collect();
        let run = |common: f64, own: Option<f64>| {
            let mut eq = ParametricEq::new(48_000, 6);
            eq.set_bands(&band(common));
            eq.set_own(4, own.map(band).as_ref().map(|b| &b[..]));
            let mut x = input.clone();
            eq.process(&mut x);
            x
        };
        let (six, three) = (run(6.0, None), run(-3.0, None));
        let mixed = run(6.0, Some(-3.0));
        for (i, v) in mixed.iter().enumerate() {
            let want = if i % 6 == 4 { three[i] } else { six[i] };
            assert_eq!(*v, want, "sample {i}");
        }
        // one flat channel among the others is untouched, and a flat EQ with a flat channel is no EQ
        assert!((run(6.0, Some(0.0)).iter().zip(&input).skip(4).step_by(6)).all(|(a, b)| a == b));
        assert_eq!(run(0.0, Some(0.0)), input);
    }

    #[test]
    fn flat_eq_is_bit_exact() {
        let mut eq = ParametricEq::new(48000, 2);
        eq.set_bands(&[EqBand {
            kind: BandKind::Peaking,
            freq: 1000.0,
            gain_db: 0.0,
            q: 1.0,
        }]);
        let orig = sine(48000.0, 440.0, 0.5, 2000);
        let mut x = orig.clone();
        eq.process(&mut x);
        assert_eq!(x, orig);
    }

    #[test]
    fn peaking_eq_gain_matches_design() {
        let mut eq = ParametricEq::new(48000, 1);
        eq.set_bands(&[EqBand {
            kind: BandKind::Peaking,
            freq: 1000.0,
            gain_db: 6.0,
            q: 1.0,
        }]);
        let mut x = sine(48000.0, 1000.0, 0.1, 48000);
        eq.process(&mut x);
        let g = lin_to_db(rms(&x[24000..]) / rms(&sine(48000.0, 1000.0, 0.1, 24000)));
        assert!((g - 6.0).abs() < 0.05, "gain {g}");
    }

    #[test]
    fn shelves_have_designed_gain() {
        let c = BiquadCoeffs::low_shelf(48000.0, 200.0, 6.0, 0.707);
        assert!((lin_to_db(c.magnitude_at(48000.0, 20.0)) - 6.0).abs() < 0.1);
        assert!(lin_to_db(c.magnitude_at(48000.0, 10000.0)).abs() < 0.1);
        let c = BiquadCoeffs::high_shelf(48000.0, 4000.0, -6.0, 0.707);
        assert!((lin_to_db(c.magnitude_at(48000.0, 18000.0)) + 6.0).abs() < 0.2);
    }

    #[test]
    fn lr4_sums_flat() {
        // Magnitude of (LP + HP) of an LR4 pair is unity at all frequencies.
        for f in [50.0, 100.0, 200.0, 1000.0] {
            let mut x = Lr4::new(48000, 100.0);
            let input = sine(48000.0, f, 0.5, 48000);
            let out: Vec<f32> = input
                .iter()
                .map(|s| {
                    let (l, h) = x.tick(*s as f64);
                    (l + h) as f32
                })
                .collect();
            let g = lin_to_db(rms(&out[24000..]) / rms(&input[24000..]));
            assert!(g.abs() < 0.1, "sum at {f} Hz: {g} dB");
        }
    }

    #[test]
    fn limiter_never_exceeds_ceiling_and_passes_quiet_audio() {
        let mut lim = Limiter::new(48000, 2, -1.0, 1.5, 50.0);
        let ceil = db_to_lin(-1.0) as f32;
        let mut loud: Vec<f32> = sine(48000.0, 300.0, 2.0, 48000)
            .iter()
            .flat_map(|s| [*s, *s])
            .collect();
        // Sudden burst after silence stresses the attack.
        loud[..2000].fill(0.0);
        lim.process(&mut loud);
        let peak = loud.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak <= ceil * 1.0001, "peak {peak} > {ceil}");
        assert!(lim.gain_reduction_db > 3.0);

        let mut lim = Limiter::new(48000, 1, -1.0, 1.5, 50.0);
        let orig = sine(48000.0, 440.0, 0.3, 4800);
        let mut x = orig.clone();
        lim.process(&mut x);
        let d = lim.latency_frames();
        assert_eq!(&x[d..], &orig[..orig.len() - d]);
        assert_eq!(lim.gain_reduction_db, 0.0);
    }

    /// Independent 4x true-peak estimate (windowed sinc on a zero-padded copy) used only by tests.
    fn true_peak_of(x: &[f32]) -> f64 {
        let k = tp_kernels();
        let mut p = vec![0.0f32; x.len() + 2 * TP_TAPS];
        p[TP_TAPS..TP_TAPS + x.len()].copy_from_slice(x);
        let mut best = 0.0f32;
        for n in 0..x.len() {
            best = best.max(x[n].abs());
            let w = &p[n + 1..n + 1 + TP_WIDTH];
            for row in &k {
                best = best.max(w.iter().zip(row).map(|(a, b)| a * b).sum::<f32>().abs());
            }
        }
        best as f64
    }

    #[test]
    fn limiter_holds_inter_sample_peaks_to_the_ceiling() {
        // fs/4 sine at 45 degrees: every sample is +-0.7071 but the reconstructed waveform reaches 1.0.
        // A sample-peak limiter with a 0.8 ceiling would leave it alone; a true-peak limiter must not.
        let n = 48000;
        let sig: Vec<f32> = (0..n)
            .map(|i| {
                let env = ((i as f64).min((n - 1 - i) as f64) / 800.0).min(1.0);
                (env * (2.0 * PI * 0.25 * i as f64 + PI / 4.0).sin()) as f32
            })
            .collect();
        let mut lim = Limiter::new(48000, 1, lin_to_db(0.8), 1.5, 50.0);
        let mut out = sig.clone();
        lim.process(&mut out);
        let tp = true_peak_of(&out);
        assert!(tp <= 0.8 * 1.003, "true peak {tp} exceeds the 0.8 ceiling");
        assert!(
            out.iter().fold(0f32, |m, v| m.max(v.abs())) < 0.8,
            "sample peaks should sit below the ceiling too"
        );
        assert!(lim.gain_reduction_db > 1.5, "limiter should have engaged");
    }

    #[test]
    fn limiter_true_peak_guarantee_holds_on_loud_noise_and_bursts() {
        let mut s = 0x9E37_79B9_7F4A_7C15u64;
        let mut noise = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            ((s >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
        };
        let ch = 2;
        let mut x: Vec<f32> = (0..48000 * 2 * ch).map(|_| noise() * 1.8).collect(); // heavily over full scale
        x[..4000].fill(0.0); // silence then a sudden loud onset
        let mut lim = Limiter::new(48000, ch, -1.0, 1.5, 80.0);
        lim.process(&mut x);
        let ceil = db_to_lin(-1.0);
        for c in 0..ch {
            let chan: Vec<f32> = x.iter().skip(c).step_by(ch).copied().collect();
            let tp = true_peak_of(&chan);
            assert!(
                tp <= ceil * 1.003,
                "channel {c}: true peak {tp} > ceiling {ceil}"
            );
        }
    }

    #[test]
    fn limiter_latency_matches_lookahead_plus_interpolation_context() {
        let lim = Limiter::new(48000, 2, -1.0, 1.5, 50.0);
        assert_eq!(lim.latency_frames(), 72 + TP_TAPS - 1);
    }

    #[test]
    fn meters_keep_true_peak() {
        let m = Meters::new(2);
        m.update(&[0.1, -0.2, 0.7, 0.1], 0.0);
        m.update(&[0.3, -0.9, 0.0, 0.0], 2.5);
        assert_eq!(m.take_peaks(), vec![0.7, 0.9]);
        assert_eq!(m.take_gain_reduction_db(), 2.5);
        assert_eq!(m.take_peaks(), vec![0.0, 0.0]);
    }

    #[test]
    fn meters_report_rms_and_compressor_reduction() {
        let m = Meters::new(2);
        // a +/-0.5 square wave on the left and silence on the right
        m.update(&[0.5, 0.0, -0.5, 0.0, 0.5, 0.0, -0.5, 0.0], 0.0);
        let rms = m.take_rms();
        assert!((rms[0] - 0.5).abs() < 1e-6, "left rms {}", rms[0]);
        assert_eq!(rms[1], 0.0);
        assert_eq!(m.take_rms(), vec![0.0, 0.0], "read resets");
        m.update_compressor(-4.0);
        m.update_compressor(-1.0);
        m.update_compressor(0.0);
        assert_eq!(m.take_compressor_reduction_db(), 4.0);
        assert_eq!(m.take_compressor_reduction_db(), 0.0);
    }

    #[test]
    fn meters_track_input_peak_and_count_clipped_samples() {
        let m = Meters::new(2);
        m.update_input(&[0.2, -0.6, 0.4, 0.1]);
        m.update_input(&[0.0, 0.3]);
        assert_eq!(m.take_input_peak(), 0.6);
        assert_eq!(m.take_input_peak(), 0.0, "read resets");
        m.update(&[0.5, 1.0, -1.2, 0.99], 0.0);
        assert_eq!(
            m.clipped_samples(),
            2,
            "1.0 and -1.2 are at or beyond full scale"
        );
        m.update(&[1.5, 0.0], 0.0);
        assert_eq!(m.clipped_samples(), 3);
        m.reset_clipped();
        assert_eq!(m.clipped_samples(), 0);
    }
}
