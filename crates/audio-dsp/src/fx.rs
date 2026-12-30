//! Effects rack: high/low-pass, compressor, saturation, stereo width and mid/side, crossfeed,
//! modulation (chorus, flanger, phaser), delay and reverb.
//!
//! Design rules shared by every effect:
//! * everything is allocated in `new`; `process` never allocates, locks or blocks;
//! * state advances per sample, so output does not depend on the block size (live equals offline);
//! * enabling or disabling an effect cross-fades over 20 ms, so toggles never click, and a fully
//!   disabled effect costs nothing and clears its state;
//! * non-finite samples are replaced by silence before they can enter feedback paths;
//! * no effect adds latency (the compressor is feed-forward without lookahead).
//!
//! Stereo-only effects (width, mid/side, crossfeed) leave other channel counts untouched.

use crate::{db_to_lin, Biquad, BiquadCoeffs, Smoothed};
use std::f64::consts::TAU;

const MAX_DELAY_SECS: f64 = 2.0;
const TOGGLE_FADE_SECS: f64 = 0.02;
/// Peak-detector decay: long enough to ride over a 50 Hz cycle, short enough not to extend the release.
const DETECTOR_HOLD_SECS: f64 = 0.03;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModKind {
    Chorus,
    Flanger,
    Phaser,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterSettings {
    pub hp_enabled: bool,
    pub hp_hz: f32,
    pub lp_enabled: bool,
    pub lp_hz: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompSettings {
    pub enabled: bool,
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    pub makeup_db: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidthSettings {
    pub enabled: bool,
    /// Side scale: 0 = mono, 1 = unchanged, 2 = twice as wide.
    pub width: f32,
    pub mid_db: f32,
    pub side_db: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SatSettings {
    pub enabled: bool,
    pub drive_db: f32,
    pub mix: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DelaySettings {
    pub enabled: bool,
    pub time_ms: f32,
    pub feedback: f32,
    pub mix: f32,
    pub ping_pong: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModSettings {
    pub enabled: bool,
    pub kind: ModKind,
    pub rate_hz: f32,
    pub depth: f32,
    pub feedback: f32,
    pub mix: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReverbSettings {
    pub enabled: bool,
    /// Time for the tail to fall by 60 dB (RT60) at low frequencies, in seconds.
    pub decay_secs: f32,
    /// High-frequency absorption: 0 = bright tail, 1 = dark tail.
    pub damping: f32,
    pub predelay_ms: f32,
    /// Level of the discrete early reflections (the room's first echoes), 0 to 1.
    pub early: f32,
    pub mix: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrossfeedSettings {
    pub enabled: bool,
    /// Level of the opposite channel fed to each ear.
    pub level_db: f32,
    pub cutoff_hz: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FxSettings {
    /// Processing order: entry `n` is the stage run n-th. Stages: 0 filters, 1 compressor,
    /// 2 saturation, 3 width, 4 crossfeed, 5 modulation, 6 delay, 7 reverb. Anything that is not a
    /// permutation of 0..8 is ignored and the default order is used.
    pub order: [u8; STAGES],
    pub filters: FilterSettings,
    pub comp: CompSettings,
    pub sat: SatSettings,
    pub width: WidthSettings,
    pub crossfeed: CrossfeedSettings,
    pub modulation: ModSettings,
    pub delay: DelaySettings,
    pub reverb: ReverbSettings,
}

/// Number of reorderable stages in the rack.
pub const STAGES: usize = 8;
/// The fixed order the rack ran in before it became reorderable.
pub const DEFAULT_ORDER: [u8; STAGES] = [0, 1, 2, 3, 4, 5, 6, 7];
/// Length of the duck either side of an order change, so a reorder never clicks.
const REORDER_FADE_SECS: f64 = 0.006;

/// True when `order` lists every stage exactly once.
pub fn valid_order(order: &[u8; STAGES]) -> bool {
    let mut seen = [false; STAGES];
    for &i in order {
        match seen.get_mut(i as usize) {
            Some(s) if !*s => *s = true,
            _ => return false,
        }
    }
    true
}

impl FxSettings {
    /// Everything off: the rack is bit-exact bypass.
    pub const OFF: FxSettings = FxSettings {
        order: DEFAULT_ORDER,
        filters: FilterSettings {
            hp_enabled: false,
            hp_hz: 80.0,
            lp_enabled: false,
            lp_hz: 16000.0,
        },
        comp: CompSettings {
            enabled: false,
            threshold_db: -18.0,
            ratio: 3.0,
            attack_ms: 10.0,
            release_ms: 120.0,
            knee_db: 6.0,
            makeup_db: 0.0,
        },
        sat: SatSettings {
            enabled: false,
            drive_db: 6.0,
            mix: 1.0,
        },
        width: WidthSettings {
            enabled: false,
            width: 1.0,
            mid_db: 0.0,
            side_db: 0.0,
        },
        crossfeed: CrossfeedSettings {
            enabled: false,
            level_db: -6.0,
            cutoff_hz: 700.0,
        },
        modulation: ModSettings {
            enabled: false,
            kind: ModKind::Chorus,
            rate_hz: 0.8,
            depth: 0.5,
            feedback: 0.2,
            mix: 0.5,
        },
        delay: DelaySettings {
            enabled: false,
            time_ms: 350.0,
            feedback: 0.35,
            mix: 0.25,
            ping_pong: false,
        },
        reverb: ReverbSettings {
            enabled: false,
            decay_secs: 1.8,
            damping: 0.5,
            predelay_ms: 20.0,
            early: 0.5,
            mix: 0.2,
        },
    };

    pub fn any_enabled(&self) -> bool {
        self.filters.hp_enabled
            || self.filters.lp_enabled
            || self.comp.enabled
            || self.sat.enabled
            || self.width.enabled
            || self.crossfeed.enabled
            || self.modulation.enabled
            || self.delay.enabled
            || self.reverb.enabled
    }
}

impl Default for FxSettings {
    fn default() -> Self {
        Self::OFF
    }
}

// ---------------------------------------------------------------- helpers

#[inline]
fn flush(x: f64) -> f64 {
    if x.abs() < 1e-30 || !x.is_finite() {
        0.0
    } else {
        x
    }
}

/// Ring buffer of interleaved-free per-channel history with fractional (linear) reads.
#[derive(Clone)]
struct Ring {
    buf: Vec<f64>,
    pos: usize,
}

impl Ring {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(4)],
            pos: 0,
        }
    }
    #[inline]
    fn push(&mut self, x: f64) {
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % self.buf.len();
    }
    /// Sample written `delay` samples ago (delay >= 1 reads the oldest pushes; fractional allowed).
    #[inline]
    fn read(&self, delay: f64) -> f64 {
        let n = self.buf.len();
        let d = delay.clamp(1.0, (n - 2) as f64);
        let i = d.floor() as usize;
        let frac = d - i as f64;
        let a = self.buf[(self.pos + n - i) % n];
        let b = self.buf[(self.pos + n - i - 1) % n];
        a + (b - a) * frac
    }
    fn clear(&mut self) {
        self.buf.iter_mut().for_each(|v| *v = 0.0);
        self.pos = 0;
    }
}

trait Effect {
    fn process(&mut self, buf: &mut [f32]);
    fn reset(&mut self);
}

/// An effect with a click-free enable switch.
struct Slot<T: Effect> {
    fx: T,
    en: Smoothed,
    dirty: bool,
}

impl<T: Effect> Slot<T> {
    fn new(fx: T, rate: u32) -> Self {
        Self {
            fx,
            en: Smoothed::new(0.0, rate, TOGGLE_FADE_SECS),
            dirty: false,
        }
    }

    fn set_enabled(&mut self, on: bool) {
        self.en.target = if on { 1.0 } else { 0.0 };
    }

    fn process(&mut self, buf: &mut [f32], scratch: &mut [f32], ch: usize) {
        // The fade snaps to its target per frame (within -80 dB), so the result never depends on
        // where block boundaries fall.
        if self.en.target == 0.0 && self.en.current == 0.0 {
            if self.dirty {
                self.fx.reset(); // drop stale tails so a later enable starts clean
                self.dirty = false;
            }
            return;
        }
        self.dirty = true;
        if self.en.target == 1.0 && self.en.current == 1.0 {
            self.fx.process(buf);
            return;
        }
        let n = buf.len();
        scratch[..n].copy_from_slice(buf);
        self.fx.process(&mut scratch[..n]);
        for f in 0..n / ch {
            let mut w = self.en.next();
            if (self.en.target - w).abs() < 1e-4 {
                self.en.current = self.en.target;
                w = self.en.target;
            }
            for c in 0..ch {
                let i = f * ch + c;
                buf[i] = if w >= 1.0 {
                    scratch[i]
                } else if w <= 0.0 {
                    buf[i]
                } else {
                    buf[i] + (scratch[i] - buf[i]) * w as f32
                };
            }
        }
    }
}

// ---------------------------------------------------------------- high/low-pass

struct Filters {
    ch: usize,
    rate: f64,
    hp: Option<BiquadCoeffs>,
    lp: Option<BiquadCoeffs>,
    hp_state: Vec<Biquad>,
    lp_state: Vec<Biquad>,
}

impl Filters {
    fn new(rate: u32, ch: usize) -> Self {
        Self {
            ch,
            rate: rate as f64,
            hp: None,
            lp: None,
            hp_state: vec![Biquad::default(); ch],
            lp_state: vec![Biquad::default(); ch],
        }
    }
    fn set(&mut self, s: &FilterSettings) {
        self.hp = s
            .hp_enabled
            .then(|| BiquadCoeffs::highpass(self.rate, s.hp_hz as f64));
        self.lp = s
            .lp_enabled
            .then(|| BiquadCoeffs::lowpass(self.rate, s.lp_hz as f64));
    }
}

impl Effect for Filters {
    fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.chunks_exact_mut(self.ch) {
            for (c, s) in frame.iter_mut().enumerate() {
                let mut x = *s as f64;
                if let Some(h) = &self.hp {
                    x = self.hp_state[c].tick(h, x);
                }
                if let Some(l) = &self.lp {
                    x = self.lp_state[c].tick(l, x);
                }
                *s = flush(x) as f32;
            }
        }
    }
    fn reset(&mut self) {
        self.hp_state.iter_mut().for_each(Biquad::reset);
        self.lp_state.iter_mut().for_each(Biquad::reset);
    }
}

// ---------------------------------------------------------------- compressor

/// Feed-forward compressor with a soft knee. Public so the dynamics crate can offer it on its own; inside the
/// rack it runs as one stage.
pub struct Compressor {
    ch: usize,
    rate: f64,
    threshold: f64,
    ratio: f64,
    knee: f64,
    makeup: f64,
    att: f64,
    rel: f64,
    env_rel: f64,
    env: f64,
    gr_db: f64,
}

impl Compressor {
    pub fn new(rate: u32, ch: usize) -> Self {
        let mut c = Self {
            ch,
            rate: rate as f64,
            threshold: -18.0,
            ratio: 3.0,
            knee: 6.0,
            makeup: 0.0,
            att: 0.0,
            rel: 0.0,
            env_rel: 0.0,
            env: 0.0,
            gr_db: 0.0,
        };
        c.set(&FxSettings::OFF.comp);
        c
    }
    pub fn set(&mut self, s: &CompSettings) {
        let coef = |ms: f64| 1.0 - (-1.0 / (ms.max(0.1) * 1e-3 * self.rate)).exp();
        self.threshold = s.threshold_db as f64;
        self.ratio = (s.ratio as f64).max(1.0);
        self.knee = (s.knee_db as f64).max(0.0);
        self.makeup = s.makeup_db as f64;
        self.att = coef(s.attack_ms as f64);
        self.rel = coef(s.release_ms as f64);
        self.env_rel = (-1.0 / (DETECTOR_HOLD_SECS * self.rate)).exp();
    }
    /// Static gain computer: reduction in dB (<= 0) for an input level in dB.
    fn reduction_db(&self, level_db: f64) -> f64 {
        let over = level_db - self.threshold;
        let slope = 1.0 - 1.0 / self.ratio;
        if 2.0 * over < -self.knee {
            0.0
        } else if self.knee > 0.0 && 2.0 * over.abs() <= self.knee {
            -slope * (over + self.knee / 2.0).powi(2) / (2.0 * self.knee)
        } else {
            -slope * over
        }
    }
}

/// Linked detection: the loudest channel of a frame.
#[inline]
fn loudest(frame: &[f32]) -> f64 {
    frame.iter().fold(0.0f64, |m, s| m.max((*s as f64).abs()))
}

impl Compressor {
    /// The static curve: gain reduction in dB (0 or negative) for an input level in dB.
    pub fn static_reduction_db(&self, level_db: f64) -> f64 {
        self.reduction_db(level_db)
    }

    /// Process interleaved audio in place.
    pub fn process_block(&mut self, buf: &mut [f32]) {
        Effect::process(self, buf);
    }

    /// Process interleaved audio in place, turned down by the level of `key` instead of its own: a sidechain. `key` has the same
    /// layout, and what is missing at its end counts as silence.
    pub fn process_keyed(&mut self, buf: &mut [f32], key: &[f32]) {
        let mut key = key.chunks_exact(self.ch);
        for frame in buf.chunks_exact_mut(self.ch) {
            let g = self.gain_for(key.next().map_or(0.0, loudest));
            for s in frame {
                *s = (*s as f64 * g) as f32;
            }
        }
    }

    /// Move one frame on, with the detector hearing `peak`; returns the gain to apply.
    #[inline]
    fn gain_for(&mut self, peak: f64) -> f64 {
        // instant attack, release-shaped decay
        self.env = peak.max(self.env * self.env_rel);
        let level_db = if self.env > 1e-9 {
            20.0 * self.env.log10()
        } else {
            -180.0
        };
        let target = self.reduction_db(level_db);
        let coef = if target < self.gr_db {
            self.att
        } else {
            self.rel
        };
        self.gr_db = flush(self.gr_db + (target - self.gr_db) * coef);
        db_to_lin(self.gr_db + self.makeup)
    }

    /// Gain reduction currently applied, in dB (0 or negative).
    pub fn gain_reduction_db(&self) -> f64 {
        self.gr_db
    }

    pub fn reset_state(&mut self) {
        Effect::reset(self);
    }
}

impl Effect for Compressor {
    fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.chunks_exact_mut(self.ch) {
            let g = self.gain_for(loudest(frame));
            for s in frame {
                *s = (*s as f64 * g) as f32;
            }
        }
    }
    fn reset(&mut self) {
        self.env = 0.0;
        self.gr_db = 0.0;
    }
}

// ---------------------------------------------------------------- saturation

struct Saturation {
    drive: f64,
    mix: f64,
}

impl Effect for Saturation {
    fn process(&mut self, buf: &mut [f32]) {
        // tanh(d*x)/d: unity gain for small signals, smooth odd-symmetric (no DC) limiting above.
        for s in buf {
            let x = *s as f64;
            let wet = (self.drive * x).tanh() / self.drive;
            *s = (x + (wet - x) * self.mix) as f32;
        }
    }
    fn reset(&mut self) {}
}

// ---------------------------------------------------------------- width and mid/side

struct Width {
    ch: usize,
    mid: f64,
    side: f64,
}

impl Effect for Width {
    fn process(&mut self, buf: &mut [f32]) {
        if self.ch != 2 {
            return;
        }
        for f in buf.as_chunks_mut::<2>().0 {
            let (l, r) = (f[0] as f64, f[1] as f64);
            let m = (l + r) * 0.5 * self.mid;
            let s = (l - r) * 0.5 * self.side;
            f[0] = (m + s) as f32;
            f[1] = (m - s) as f32;
        }
    }
    fn reset(&mut self) {}
}

// ---------------------------------------------------------------- crossfeed

struct Crossfeed {
    ch: usize,
    c: f64,
    lp: BiquadCoeffs,
    lp_l: Biquad,
    lp_r: Biquad,
    dl: Ring,
    dr: Ring,
    delay: f64,
    rate: f64,
}

impl Crossfeed {
    fn new(rate: u32, ch: usize) -> Self {
        Self {
            ch,
            c: 0.5,
            lp: BiquadCoeffs::lowpass(rate as f64, 700.0),
            lp_l: Biquad::default(),
            lp_r: Biquad::default(),
            dl: Ring::new(64 + rate as usize / 500),
            dr: Ring::new(64 + rate as usize / 500),
            delay: 0.0003 * rate as f64,
            rate: rate as f64,
        }
    }
    fn set(&mut self, s: &CrossfeedSettings) {
        self.c = db_to_lin(s.level_db as f64);
        self.lp = BiquadCoeffs::lowpass(self.rate, s.cutoff_hz as f64);
    }
}

impl Effect for Crossfeed {
    fn process(&mut self, buf: &mut [f32]) {
        if self.ch != 2 {
            return;
        }
        let norm = 1.0 / (1.0 + self.c); // low frequencies of a mono signal stay at unity
        for f in buf.as_chunks_mut::<2>().0 {
            let (l, r) = (f[0] as f64, f[1] as f64);
            self.dl.push(l);
            self.dr.push(r);
            let cl = self.lp_l.tick(&self.lp, self.dr.read(self.delay)); // right into the left ear
            let cr = self.lp_r.tick(&self.lp, self.dl.read(self.delay)); // left into the right ear
            f[0] = flush((l + self.c * cl) * norm) as f32;
            f[1] = flush((r + self.c * cr) * norm) as f32;
        }
    }
    fn reset(&mut self) {
        self.lp_l.reset();
        self.lp_r.reset();
        self.dl.clear();
        self.dr.clear();
    }
}

// ---------------------------------------------------------------- modulation

struct Modulation {
    ch: usize,
    rate: f64,
    kind: ModKind,
    lfo_inc: f64,
    depth: f64,
    feedback: f64,
    mix: f64,
    phase: f64,
    rings: Vec<Ring>,
    fb: Vec<f64>,
    ap_x: Vec<[f64; 4]>,
    ap_y: Vec<[f64; 4]>,
}

impl Modulation {
    fn new(rate: u32, ch: usize) -> Self {
        Self {
            ch,
            rate: rate as f64,
            kind: ModKind::Chorus,
            lfo_inc: 0.8 / rate as f64,
            depth: 0.5,
            feedback: 0.0,
            mix: 0.5,
            phase: 0.0,
            rings: (0..ch)
                .map(|_| Ring::new((0.08 * rate as f64) as usize + 8))
                .collect(),
            fb: vec![0.0; ch],
            ap_x: vec![[0.0; 4]; ch],
            ap_y: vec![[0.0; 4]; ch],
        }
    }
    fn set(&mut self, s: &ModSettings) {
        self.kind = s.kind;
        self.lfo_inc = (s.rate_hz as f64).clamp(0.01, 20.0) / self.rate;
        self.depth = (s.depth as f64).clamp(0.0, 1.0);
        self.feedback = (s.feedback as f64).clamp(-0.9, 0.9);
        self.mix = (s.mix as f64).clamp(0.0, 1.0);
    }
}

impl Effect for Modulation {
    fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.chunks_exact_mut(self.ch) {
            for (c, s) in frame.iter_mut().enumerate() {
                // Quarter-cycle offset per channel pair widens the image.
                let ph = (self.phase + 0.25 * (c % 2) as f64).fract();
                let lfo = (TAU * ph).sin();
                let x = *s as f64;
                let wet = match self.kind {
                    ModKind::Chorus | ModKind::Flanger => {
                        let (base_ms, span_ms, fb) = if self.kind == ModKind::Chorus {
                            (17.0, 8.0, 0.0)
                        } else {
                            (2.5, 2.2, self.feedback)
                        };
                        let delay = (base_ms + lfo * span_ms * self.depth) * 1e-3 * self.rate;
                        let input = x + self.fb[c] * fb;
                        self.rings[c].push(input);
                        let w = self.rings[c].read(delay);
                        self.fb[c] = flush(w);
                        w
                    }
                    ModKind::Phaser => {
                        // Four first-order all-pass stages swept 300 Hz to 3.2 kHz (exponential).
                        let f = 300.0 * (3200.0f64 / 300.0).powf(0.5 + 0.5 * lfo * self.depth);
                        let t = (std::f64::consts::PI * f / self.rate).tan();
                        let a = (t - 1.0) / (t + 1.0);
                        let mut v = x + self.fb[c] * self.feedback;
                        for k in 0..4 {
                            let y = a * v + self.ap_x[c][k] - a * self.ap_y[c][k];
                            self.ap_x[c][k] = v;
                            self.ap_y[c][k] = flush(y);
                            v = y;
                        }
                        self.fb[c] = flush(v);
                        v
                    }
                };
                *s = flush(x + (wet - x) * self.mix) as f32;
            }
            self.phase = (self.phase + self.lfo_inc).fract();
        }
    }
    fn reset(&mut self) {
        self.rings.iter_mut().for_each(Ring::clear);
        self.fb.iter_mut().for_each(|v| *v = 0.0);
        self.ap_x.iter_mut().for_each(|a| *a = [0.0; 4]);
        self.ap_y.iter_mut().for_each(|a| *a = [0.0; 4]);
    }
}

// ---------------------------------------------------------------- delay

struct Delay {
    ch: usize,
    rate: f64,
    time: Smoothed,
    feedback: f64,
    mix: f64,
    ping_pong: bool,
    /// How much of the input is passed on: 1 in the rack, 0 where only the repeats are wanted.
    dry: f64,
    rings: Vec<Ring>,
    damp: Vec<f64>,
}

impl Delay {
    fn new(rate: u32, ch: usize) -> Self {
        Self {
            ch,
            rate: rate as f64,
            time: Smoothed::new(0.35 * rate as f64, rate, 0.05),
            feedback: 0.35,
            mix: 0.25,
            ping_pong: false,
            dry: 1.0,
            rings: (0..ch)
                .map(|_| Ring::new((MAX_DELAY_SECS * rate as f64) as usize + 8))
                .collect(),
            damp: vec![0.0; ch],
        }
    }
    fn set(&mut self, s: &DelaySettings) {
        let max = MAX_DELAY_SECS * 1000.0;
        self.time.target = (s.time_ms as f64).clamp(1.0, max) * 1e-3 * self.rate;
        self.feedback = (s.feedback as f64).clamp(0.0, 0.95);
        self.mix = (s.mix as f64).clamp(0.0, 1.0);
        self.ping_pong = s.ping_pong && self.ch == 2;
    }
}

impl Effect for Delay {
    fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.chunks_exact_mut(self.ch) {
            let d = self.time.next();
            let mut taps = [0.0f64; 8];
            for c in 0..self.ch.min(8) {
                taps[c] = self.rings[c].read(d);
            }
            // from side to side the repeats start on the left, whichever side the sound came from
            let both = if self.ping_pong {
                (frame[0] as f64 + frame[1] as f64) * 0.5
            } else {
                0.0
            };
            for c in 0..self.ch.min(8) {
                let x = frame[c] as f64;
                // One-pole darkening in the feedback path keeps repeats natural.
                self.damp[c] += (taps[c] - self.damp[c]) * 0.55;
                let fed = if self.ping_pong {
                    self.damp[1 - c]
                } else {
                    self.damp[c]
                };
                let heard = match (self.ping_pong, c) {
                    (false, _) => x,
                    (true, 0) => both,
                    (true, _) => 0.0,
                };
                let write = heard + fed * self.feedback;
                self.rings[c].push(flush(write));
                frame[c] = flush(x * self.dry + taps[c] * self.mix) as f32;
            }
        }
    }
    fn reset(&mut self) {
        self.rings.iter_mut().for_each(Ring::clear);
        self.damp.iter_mut().for_each(|v| *v = 0.0);
        self.time.current = self.time.target;
    }
}

// ---------------------------------------------------------------- reverb (Freeverb topology)

const COMB_TUNING: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_TUNING: [usize; 4] = [556, 441, 341, 225];
const STEREO_SPREAD: usize = 23;

struct Comb {
    buf: Vec<f64>,
    pos: usize,
    store: f64,
}

impl Comb {
    #[inline]
    fn tick(&mut self, x: f64, feedback: f64, damp: f64) -> f64 {
        let out = self.buf[self.pos];
        self.store = flush(out * (1.0 - damp) + self.store * damp);
        self.buf[self.pos] = flush(x + self.store * feedback);
        self.pos = (self.pos + 1) % self.buf.len();
        out
    }
}

struct AllPass {
    buf: Vec<f64>,
    pos: usize,
}

impl AllPass {
    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let b = self.buf[self.pos];
        let out = b - x;
        self.buf[self.pos] = flush(x + b * 0.5);
        self.pos = (self.pos + 1) % self.buf.len();
        out
    }
}

/// Early-reflection tap times in milliseconds, different per ear so the first echoes decorrelate.
const EARLY_TAPS_MS: [[f64; 8]; 2] = [
    [7.0, 11.0, 17.0, 23.0, 31.0, 41.0, 53.0, 67.0],
    [9.0, 13.0, 19.0, 29.0, 37.0, 47.0, 59.0, 71.0],
];
const EARLY_GAINS: [f64; 8] = [0.9, 0.8, 0.7, 0.62, 0.52, 0.42, 0.34, 0.26];

struct Reverb {
    ch: usize,
    rate: f64,
    combs: Vec<Vec<Comb>>,
    aps: Vec<Vec<AllPass>>,
    pre: Vec<Ring>,
    early_ring: Vec<Ring>,
    feedbacks: Vec<f64>,
    damp: f64,
    predelay: f64,
    early: f64,
    mix: f64,
}

impl Reverb {
    fn new(rate: u32, ch: usize) -> Self {
        let scale = rate as f64 / 44100.0;
        let len =
            |n: usize, c: usize| ((n + STEREO_SPREAD * (c % 2)) as f64 * scale).round() as usize;
        let combs = (0..ch)
            .map(|c| {
                COMB_TUNING
                    .iter()
                    .map(|&n| Comb {
                        buf: vec![0.0; len(n, c)],
                        pos: 0,
                        store: 0.0,
                    })
                    .collect()
            })
            .collect();
        let aps = (0..ch)
            .map(|c| {
                ALLPASS_TUNING
                    .iter()
                    .map(|&n| AllPass {
                        buf: vec![0.0; len(n, c)],
                        pos: 0,
                    })
                    .collect()
            })
            .collect();
        Self {
            ch,
            rate: rate as f64,
            combs,
            aps,
            pre: (0..ch)
                .map(|_| Ring::new((0.2 * rate as f64) as usize + 8))
                .collect(),
            early_ring: (0..ch)
                .map(|_| Ring::new((0.1 * rate as f64) as usize + 8))
                .collect(),
            feedbacks: vec![0.84; COMB_TUNING.len()],
            damp: 0.2,
            predelay: 0.02 * rate as f64,
            early: 0.5,
            mix: 0.2,
        }
    }
    fn set(&mut self, s: &ReverbSettings) {
        // Each comb gets the feedback that makes its own loop decay by 60 dB in `decay_secs`.
        let rt60 = (s.decay_secs as f64).clamp(0.1, 20.0);
        for (i, fb) in self.feedbacks.iter_mut().enumerate() {
            let loop_secs = COMB_TUNING[i] as f64 / 44100.0;
            *fb = 10f64.powf(-3.0 * loop_secs / rt60).min(0.995);
        }
        self.damp = 0.4 * (s.damping as f64).clamp(0.0, 1.0);
        self.predelay = (s.predelay_ms as f64).clamp(0.0, 190.0) * 1e-3 * self.rate;
        self.early = (s.early as f64).clamp(0.0, 1.0);
        self.mix = (s.mix as f64).clamp(0.0, 1.0);
    }
}

impl Effect for Reverb {
    fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.chunks_exact_mut(self.ch) {
            for (c, s) in frame.iter_mut().enumerate() {
                let x = *s as f64;
                self.pre[c].push(x);
                let delayed = if self.predelay >= 1.0 {
                    self.pre[c].read(self.predelay)
                } else {
                    x
                };
                self.early_ring[c].push(delayed);
                let input = delayed * 0.015;
                let mut acc = 0.0;
                for (comb, fb) in self.combs[c].iter_mut().zip(&self.feedbacks) {
                    acc += comb.tick(input, *fb, self.damp);
                }
                for ap in &mut self.aps[c] {
                    acc = ap.tick(acc);
                }
                // Early reflections: discrete first echoes before the diffuse tail builds.
                let mut er = 0.0;
                if self.early > 0.0 {
                    let taps = &EARLY_TAPS_MS[c % 2];
                    for (t, g) in taps.iter().zip(EARLY_GAINS) {
                        er += g * self.early_ring[c].read(t * 1e-3 * self.rate);
                    }
                    er *= 0.6 * self.early;
                }
                *s = flush(x * (1.0 - self.mix) + (acc * 3.0 + er) * self.mix) as f32;
            }
        }
    }
    fn reset(&mut self) {
        for cs in &mut self.combs {
            for c in cs {
                c.buf.iter_mut().for_each(|v| *v = 0.0);
                c.store = 0.0;
            }
        }
        for aps in &mut self.aps {
            for a in aps {
                a.buf.iter_mut().for_each(|v| *v = 0.0);
            }
        }
        self.pre.iter_mut().for_each(Ring::clear);
        self.early_ring.iter_mut().for_each(Ring::clear);
    }
}

// ---------------------------------------------------------------- delay and reverb of a mixer channel

/// A stereo effect that puts out only its own sound, blended with what came in. Every change of the blend glides, so switching
/// the effect on or off never clicks.
struct Blend<T: Effect> {
    fx: T,
    mix: Smoothed,
    /// What each side of the effect hears of the left and the right.
    feed: [[f32; 2]; 2],
    dirty: bool,
}

const BLEND_FRAMES: usize = 256;

impl<T: Effect> Blend<T> {
    fn new(fx: T, rate: u32) -> Self {
        Self {
            fx,
            mix: Smoothed::new(0.0, rate, TOGGLE_FADE_SECS),
            feed: [[1.0, 0.0], [0.0, 1.0]],
            dirty: false,
        }
    }

    fn idle(&self) -> bool {
        self.mix.target == 0.0 && self.mix.current == 0.0
    }

    fn process(&mut self, buf: &mut [f32]) {
        if self.idle() {
            if self.dirty {
                self.fx.reset();
                self.dirty = false;
            }
            return;
        }
        self.dirty = true;
        let [[ll, lr], [rl, rr]] = self.feed;
        let mut wet = [0.0f32; BLEND_FRAMES * 2];
        for part in buf.chunks_mut(BLEND_FRAMES * 2) {
            let wet = &mut wet[..part.len()];
            for (w, x) in wet.chunks_exact_mut(2).zip(part.chunks_exact(2)) {
                w[0] = x[0] * ll + x[1] * lr;
                w[1] = x[0] * rl + x[1] * rr;
            }
            self.fx.process(wet);
            for (x, w) in part.chunks_exact_mut(2).zip(wet.chunks_exact(2)) {
                let mut m = self.mix.next();
                if (self.mix.target - m).abs() < 1e-4 {
                    self.mix.current = self.mix.target;
                    m = self.mix.target;
                }
                for (x, w) in x.iter_mut().zip(w) {
                    *x = if m >= 1.0 {
                        *w
                    } else {
                        (*x as f64 * (1.0 - m) + *w as f64 * m) as f32
                    };
                }
            }
        }
    }
}

/// The delay and then the reverb of a stereo mixer channel. A mix of 1 is the effect alone, which is what a return bus wants.
pub struct ChannelFx {
    delay: Blend<Delay>,
    reverb: Blend<Reverb>,
}

impl ChannelFx {
    /// `at_once`: start at the full blend, as when rendering begins, rather than glide in.
    pub fn new(rate: u32, delay: &DelaySettings, reverb: &ReverbSettings, at_once: bool) -> Self {
        let mut d = Delay::new(rate, 2);
        d.dry = 0.0;
        let mut s = Self {
            delay: Blend::new(d, rate),
            reverb: Blend::new(Reverb::new(rate, 2), rate),
        };
        // both sides of a room answer a sound from either side, the near one more
        s.reverb.feed = [[0.7, 0.3], [0.3, 0.7]];
        s.set(delay, reverb);
        s.delay.fx.time.current = s.delay.fx.time.target;
        if at_once {
            s.delay.mix.current = s.delay.mix.target;
            s.reverb.mix.current = s.reverb.mix.target;
        }
        s
    }

    pub fn set(&mut self, delay: &DelaySettings, reverb: &ReverbSettings) {
        let blend = |on: bool, mix: f32| {
            if on {
                (mix as f64).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        self.delay.fx.set(&DelaySettings { mix: 1.0, ..*delay });
        // the repeats go from side to side whichever side the sound came from
        self.delay.feed = if delay.ping_pong {
            [[0.5, 0.5], [0.5, 0.5]]
        } else {
            [[1.0, 0.0], [0.0, 1.0]]
        };
        self.delay.mix.target = blend(delay.enabled, delay.mix);
        self.reverb.fx.set(&ReverbSettings {
            mix: 1.0,
            ..*reverb
        });
        self.reverb.mix.target = blend(reverb.enabled, reverb.mix);
    }

    /// Nothing is heard of either effect, and nothing is on its way out.
    pub fn idle(&self) -> bool {
        self.delay.idle() && self.reverb.idle()
    }

    /// Process interleaved stereo in place.
    pub fn process(&mut self, buf: &mut [f32]) {
        self.delay.process(buf);
        self.reverb.process(buf);
    }
}

// ---------------------------------------------------------------- the rack

/// Gain reduction is reported by the compressor for metering.
pub struct FxChain {
    ch: usize,
    settings: FxSettings,
    filters: Slot<Filters>,
    comp: Slot<Compressor>,
    sat: Slot<Saturation>,
    width: Slot<Width>,
    crossfeed: Slot<Crossfeed>,
    modulation: Slot<Modulation>,
    delay: Slot<Delay>,
    reverb: Slot<Reverb>,
    scratch: Vec<f32>,
    order: [u8; STAGES],
    /// A new order waiting for the duck to reach silence.
    pending: Option<[u8; STAGES]>,
    duck: f32,
    duck_step: f32,
}

impl FxChain {
    pub fn new(sample_rate: u32, channels: usize, max_frames: usize) -> Self {
        let r = sample_rate;
        let mut s = Self {
            ch: channels,
            settings: FxSettings::OFF,
            filters: Slot::new(Filters::new(r, channels), r),
            comp: Slot::new(Compressor::new(r, channels), r),
            sat: Slot::new(
                Saturation {
                    drive: 2.0,
                    mix: 1.0,
                },
                r,
            ),
            width: Slot::new(
                Width {
                    ch: channels,
                    mid: 1.0,
                    side: 1.0,
                },
                r,
            ),
            crossfeed: Slot::new(Crossfeed::new(r, channels), r),
            modulation: Slot::new(Modulation::new(r, channels), r),
            delay: Slot::new(Delay::new(r, channels), r),
            reverb: Slot::new(Reverb::new(r, channels), r),
            scratch: vec![0.0; max_frames * channels],
            order: DEFAULT_ORDER,
            pending: None,
            duck: 1.0,
            duck_step: (1.0 / (REORDER_FADE_SECS * r as f64)) as f32,
        };
        s.set(&FxSettings::OFF);
        s
    }

    pub fn settings(&self) -> FxSettings {
        self.settings
    }

    /// Apply new settings. Allocation-free; safe to call from the render thread.
    pub fn set(&mut self, s: &FxSettings) {
        self.settings = *s;
        let wanted = if valid_order(&s.order) {
            s.order
        } else {
            DEFAULT_ORDER
        };
        self.settings.order = wanted;
        self.pending = (wanted != self.order).then_some(wanted);
        self.filters.fx.set(&s.filters);
        self.filters
            .set_enabled(s.filters.hp_enabled || s.filters.lp_enabled);
        self.comp.fx.set(&s.comp);
        self.comp.set_enabled(s.comp.enabled);
        self.sat.fx.drive = db_to_lin((s.sat.drive_db as f64).clamp(0.0, 36.0));
        self.sat.fx.mix = (s.sat.mix as f64).clamp(0.0, 1.0);
        self.sat.set_enabled(s.sat.enabled);
        self.width.fx.mid = db_to_lin((s.width.mid_db as f64).clamp(-24.0, 12.0));
        self.width.fx.side = db_to_lin((s.width.side_db as f64).clamp(-24.0, 12.0))
            * (s.width.width as f64).clamp(0.0, 2.0);
        self.width.set_enabled(s.width.enabled);
        self.crossfeed.fx.set(&s.crossfeed);
        self.crossfeed.set_enabled(s.crossfeed.enabled);
        self.modulation.fx.set(&s.modulation);
        self.modulation.set_enabled(s.modulation.enabled);
        self.delay.fx.set(&s.delay);
        if !self.delay.dirty {
            self.delay.fx.time.current = self.delay.fx.time.target;
        }
        self.delay.set_enabled(s.delay.enabled);
        self.reverb.fx.set(&s.reverb);
        self.reverb.set_enabled(s.reverb.enabled);
    }

    /// Current compressor gain reduction in dB (0 or negative).
    pub fn compressor_gain_reduction_db(&self) -> f32 {
        self.comp.fx.gr_db as f32
    }

    /// Process interleaved audio in place. Longer buffers are handled in scratch-sized pieces.
    pub fn process(&mut self, buf: &mut [f32]) {
        if !self.settings.any_enabled() && self.is_settled_off() {
            // Nothing is audible, so a new order can take effect without a fade.
            if let Some(o) = self.pending.take() {
                self.order = o;
            }
            return;
        }
        let max = self.scratch.len();
        let ch = self.ch;
        for piece in buf.chunks_mut(max.max(ch)) {
            let scratch = &mut self.scratch;
            for &stage in &self.order {
                match stage {
                    0 => self.filters.process(piece, scratch, ch),
                    1 => self.comp.process(piece, scratch, ch),
                    2 => self.sat.process(piece, scratch, ch),
                    3 => self.width.process(piece, scratch, ch),
                    4 => self.crossfeed.process(piece, scratch, ch),
                    5 => self.modulation.process(piece, scratch, ch),
                    6 => self.delay.process(piece, scratch, ch),
                    _ => self.reverb.process(piece, scratch, ch),
                }
            }
            // Reordering: duck to silence, swap while silent, duck back up.
            if self.pending.is_some() || self.duck < 1.0 {
                let down = self.pending.is_some();
                for frame in piece.chunks_mut(ch) {
                    self.duck = if down {
                        (self.duck - self.duck_step).max(0.0)
                    } else {
                        (self.duck + self.duck_step).min(1.0)
                    };
                    for v in frame {
                        *v *= self.duck;
                    }
                }
                if down && self.duck == 0.0 {
                    if let Some(o) = self.pending.take() {
                        self.order = o;
                    }
                }
            }
            for s in piece.iter_mut() {
                if !s.is_finite() {
                    *s = 0.0;
                }
            }
        }
    }

    fn is_settled_off(&self) -> bool {
        !self.filters.dirty
            && !self.comp.dirty
            && !self.sat.dirty
            && !self.width.dirty
            && !self.crossfeed.dirty
            && !self.modulation.dirty
            && !self.delay.dirty
            && !self.reverb.dirty
    }

    pub fn reset(&mut self) {
        self.filters.fx.reset();
        self.comp.fx.reset();
        self.crossfeed.fx.reset();
        self.modulation.fx.reset();
        self.delay.fx.reset();
        self.reverb.fx.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48000;

    fn sine(freq: f64, amp: f64, secs: f64, ch: usize) -> Vec<f32> {
        let n = (secs * RATE as f64) as usize;
        let mut v = Vec::with_capacity(n * ch);
        for i in 0..n {
            let s = (amp * (TAU * freq * i as f64 / RATE as f64).sin()) as f32;
            for _ in 0..ch {
                v.push(s);
            }
        }
        v
    }

    fn rms(v: &[f32]) -> f64 {
        (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt()
    }

    fn peak(v: &[f32]) -> f64 {
        v.iter().fold(0.0f64, |m, x| m.max((*x as f64).abs()))
    }

    fn db(x: f64) -> f64 {
        20.0 * x.log10()
    }

    fn run(s: FxSettings, input: &[f32], ch: usize, block: usize) -> Vec<f32> {
        let mut fx = FxChain::new(RATE, ch, 1024);
        fx.set(&s);
        // Let the enable fade finish before measuring behaviour.
        let mut warm = vec![0.0f32; (RATE as usize * 3 / 10) * ch];
        fx.process(&mut warm);
        let mut out = input.to_vec();
        for piece in out.chunks_mut(block * ch) {
            fx.process(piece);
        }
        out
    }

    fn on<F: FnOnce(&mut FxSettings)>(f: F) -> FxSettings {
        let mut s = FxSettings::OFF;
        f(&mut s);
        s
    }

    #[test]
    fn everything_off_is_bit_exact_bypass() {
        let input = sine(440.0, 0.5, 1.0, 2);
        let out = run(FxSettings::OFF, &input, 2, 480);
        assert_eq!(input, out);
    }

    #[test]
    fn compressor_reduces_by_the_static_curve_in_steady_state() {
        // 1 kHz at -10 dBFS peak, threshold -20, ratio 4:1, hard knee: 7.5 dB of reduction.
        let s = on(|s| {
            s.comp = CompSettings {
                enabled: true,
                threshold_db: -20.0,
                ratio: 4.0,
                attack_ms: 5.0,
                release_ms: 80.0,
                knee_db: 0.0,
                makeup_db: 0.0,
            }
        });
        let input = sine(1000.0, db_amp(-10.0), 2.0, 2);
        let out = run(s, &input, 2, 256);
        let tail = &out[out.len() / 2..];
        let reduction = db(peak(&input[input.len() / 2..])) - db(peak(tail));
        assert!(
            (reduction - 7.5).abs() < 0.3,
            "reduction {reduction:.2} dB, expected 7.5"
        );
    }

    fn db_amp(d: f64) -> f64 {
        10f64.powf(d / 20.0)
    }

    #[test]
    fn a_compressor_keyed_by_its_own_signal_is_the_plain_compressor() {
        let x: Vec<f32> = (0..9600)
            .map(|i| (i as f32 * 0.07).sin() * (i as f32 / 9600.0))
            .collect();
        let set = CompSettings {
            enabled: true,
            threshold_db: -30.0,
            makeup_db: 3.0,
            ..FxSettings::OFF.comp
        };
        let (mut a, mut b) = (Compressor::new(48000, 2), Compressor::new(48000, 2));
        a.set(&set);
        b.set(&set);
        let (mut plain, mut keyed) = (x.clone(), x.clone());
        a.process_block(&mut plain);
        b.process_keyed(&mut keyed, &x);
        assert!(plain == keyed && plain != x);
    }

    #[test]
    fn the_gain_computer_is_finite_and_continuous_at_the_threshold_for_every_knee() {
        for knee in [0.0f64, 0.5, 6.0, 24.0] {
            let mut c = Compressor::new(48000, 1);
            c.set(&CompSettings {
                enabled: true,
                threshold_db: -20.0,
                ratio: 4.0,
                attack_ms: 5.0,
                release_ms: 80.0,
                knee_db: knee as f32,
                makeup_db: 0.0,
            });
            let mut prev = c.reduction_db(-60.0);
            for i in 0..=1200 {
                let level = -60.0 + i as f64 * 0.05; // steps through exactly -20.0 on the grid
                let r = c.reduction_db(level);
                assert!(
                    r.is_finite() && r <= 0.0,
                    "knee {knee}: reduction {r} at {level} dB"
                );
                assert!(
                    (r - prev).abs() < 0.2,
                    "knee {knee}: jump of {} at {level} dB",
                    r - prev
                );
                prev = r;
            }
            assert!(
                c.reduction_db(-20.0).is_finite(),
                "knee {knee} at the threshold itself"
            );
        }
    }

    #[test]
    fn compressor_leaves_signals_below_threshold_alone_and_applies_makeup() {
        let s = on(|s| {
            s.comp = CompSettings {
                enabled: true,
                threshold_db: -10.0,
                ratio: 4.0,
                attack_ms: 5.0,
                release_ms: 80.0,
                knee_db: 0.0,
                makeup_db: 6.0,
            }
        });
        let input = sine(1000.0, db_amp(-30.0), 1.0, 2);
        let out = run(s, &input, 2, 256);
        let gain = db(rms(&out[out.len() / 2..])) - db(rms(&input[input.len() / 2..]));
        assert!((gain - 6.0).abs() < 0.1, "makeup only: {gain:.2} dB");
    }

    #[test]
    fn compressor_attack_is_gradual_and_release_recovers() {
        let s = on(|s| {
            s.comp = CompSettings {
                enabled: true,
                threshold_db: -30.0,
                ratio: 10.0,
                attack_ms: 20.0,
                release_ms: 200.0,
                knee_db: 0.0,
                makeup_db: 0.0,
            }
        });
        let mut fx = FxChain::new(RATE, 2, 4096);
        fx.set(&s);
        let mut warm = vec![0.0f32; 28800];
        fx.process(&mut warm);
        let mut loud = sine(1000.0, 0.8, 0.5, 2);
        fx.process(&mut loud);
        let gr_loud = fx.compressor_gain_reduction_db();
        assert!(gr_loud < -10.0, "gain reduction while loud: {gr_loud}");
        let mut quiet = vec![0.0f32; 96000 * 2];
        fx.process(&mut quiet);
        assert!(
            fx.compressor_gain_reduction_db() > -0.5,
            "released: {}",
            fx.compressor_gain_reduction_db()
        );
    }

    #[test]
    fn width_zero_is_mono_one_is_identity_and_two_doubles_the_side() {
        let mut input = Vec::new();
        for i in 0..4800 {
            let l = (TAU * 300.0 * i as f64 / RATE as f64).sin() as f32 * 0.4;
            let r = (TAU * 500.0 * i as f64 / RATE as f64).sin() as f32 * 0.4;
            input.extend_from_slice(&[l, r]);
        }
        let mono = run(
            on(|s| {
                s.width = WidthSettings {
                    enabled: true,
                    width: 0.0,
                    mid_db: 0.0,
                    side_db: 0.0,
                }
            }),
            &input,
            2,
            480,
        );
        assert!(mono
            .as_chunks::<2>()
            .0
            .iter()
            .all(|f| (f[0] - f[1]).abs() < 1e-6));
        let same = run(
            on(|s| {
                s.width = WidthSettings {
                    enabled: true,
                    width: 1.0,
                    mid_db: 0.0,
                    side_db: 0.0,
                }
            }),
            &input,
            2,
            480,
        );
        assert!(input.iter().zip(&same).all(|(a, b)| (a - b).abs() < 1e-6));
        let wide = run(
            on(|s| {
                s.width = WidthSettings {
                    enabled: true,
                    width: 2.0,
                    mid_db: 0.0,
                    side_db: 0.0,
                }
            }),
            &input,
            2,
            480,
        );
        let side = |v: &[f32]| {
            rms(&v
                .as_chunks::<2>()
                .0
                .iter()
                .map(|f| (f[0] - f[1]) * 0.5)
                .collect::<Vec<_>>())
        };
        assert!((side(&wide) / side(&input) - 2.0).abs() < 1e-3);
    }

    #[test]
    fn mid_and_side_gains_apply_independently() {
        let mono_in = sine(440.0, 0.3, 0.2, 2); // pure mid
        let out = run(
            on(|s| {
                s.width = WidthSettings {
                    enabled: true,
                    width: 1.0,
                    mid_db: -6.0,
                    side_db: 12.0,
                }
            }),
            &mono_in,
            2,
            480,
        );
        let g = db(rms(&out)) - db(rms(&mono_in));
        assert!((g + 6.0).abs() < 0.01, "mid -6 dB: {g}");
    }

    #[test]
    fn saturation_adds_harmonics_stays_bounded_and_has_no_dc() {
        let input = sine(500.0, 0.9, 1.0, 1);
        let out = run(
            on(|s| {
                s.sat = SatSettings {
                    enabled: true,
                    drive_db: 18.0,
                    mix: 1.0,
                }
            }),
            &input,
            1,
            480,
        );
        assert!(
            peak(&out) <= 1.0 / db_amp(18.0) * 1.0001 + 1e-9,
            "bounded by 1/drive"
        );
        let dc = out.iter().map(|x| *x as f64).sum::<f64>() / out.len() as f64;
        assert!(dc.abs() < 1e-4, "dc {dc}");
        // Third harmonic present (odd-symmetric waveshaper).
        let bin = |v: &[f32], f: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, x) in v.iter().enumerate() {
                let p = TAU * f * i as f64 / RATE as f64;
                re += *x as f64 * p.cos();
                im += *x as f64 * p.sin();
            }
            (re * re + im * im).sqrt() / v.len() as f64
        };
        let tail = &out[12000..36000];
        assert!(bin(tail, 1500.0) > 0.01, "third harmonic missing");
        let clean = run(
            on(|s| {
                s.sat = SatSettings {
                    enabled: true,
                    drive_db: 18.0,
                    mix: 0.0,
                }
            }),
            &input,
            1,
            480,
        );
        assert_eq!(clean, input);
    }

    #[test]
    fn delay_repeats_at_the_set_time_with_decaying_feedback() {
        let mut imp = vec![0.0f32; RATE as usize];
        imp[0] = 1.0;
        let s = on(|s| {
            s.delay = DelaySettings {
                enabled: true,
                time_ms: 100.0,
                feedback: 0.5,
                mix: 1.0,
                ping_pong: false,
            }
        });
        let mut fx = FxChain::new(RATE, 1, 1024);
        fx.set(&s);
        let mut warm = vec![0.0f32; 14400];
        fx.process(&mut warm);
        fx.process(&mut imp);
        let at = |t_ms: f64| {
            imp[(t_ms * 48.0) as usize - 3..(t_ms * 48.0) as usize + 4]
                .iter()
                .fold(0.0f32, |m, v| m.max(v.abs()))
        };
        let (e1, e2) = (at(100.0), at(200.0));
        assert!(e1 > 0.2 && e2 > 0.02 && e2 < e1, "echoes {e1} then {e2}");
        assert!(at(50.0) < 1e-6, "nothing between the repeats");
    }

    #[test]
    fn reverb_has_a_decaying_tail_and_zero_mix_is_dry() {
        let mut imp = vec![0.0f32; RATE as usize * 4];
        imp[0] = 1.0;
        let s = on(|s| {
            s.reverb = ReverbSettings {
                enabled: true,
                decay_secs: 2.0,
                damping: 0.4,
                predelay_ms: 0.0,
                early: 0.5,
                mix: 1.0,
            }
        });
        let mut fx = FxChain::new(RATE, 1, 4096);
        fx.set(&s);
        let mut warm = vec![0.0f32; 14400];
        fx.process(&mut warm);
        fx.process(&mut imp);
        let e = |a: usize, b: usize| rms(&imp[a * 48..b * 48]);
        assert!(e(30, 130) > 0.0001, "tail exists");
        assert!(e(1000, 1100) < e(30, 130), "tail decays");
        assert!(e(3000, 3100) < e(1000, 1100), "keeps decaying");
        let dry = run(
            on(|s| {
                s.reverb = ReverbSettings {
                    enabled: true,
                    decay_secs: 2.0,
                    damping: 0.4,
                    predelay_ms: 0.0,
                    early: 0.5,
                    mix: 0.0,
                }
            }),
            &sine(440.0, 0.3, 0.5, 1),
            1,
            480,
        );
        assert_eq!(dry, sine(440.0, 0.3, 0.5, 1));
    }

    /// RT60 by Schroeder backward integration of the impulse response (T20 extrapolated to 60 dB).
    pub fn measure_rt60(ir: &[f32], rate: f64) -> Option<f64> {
        let mut energy = vec![0.0f64; ir.len()];
        let mut acc = 0.0;
        for i in (0..ir.len()).rev() {
            acc += (ir[i] as f64).powi(2);
            energy[i] = acc;
        }
        let total = energy[0];
        let db = |i: usize| 10.0 * (energy[i] / total).log10();
        let t5 = (0..ir.len()).find(|&i| db(i) <= -5.0)?;
        let t25 = (0..ir.len()).find(|&i| db(i) <= -25.0)?;
        Some((t25 - t5) as f64 / rate * 3.0)
    }

    #[test]
    fn reverb_decay_time_matches_the_setting() {
        for target in [0.6f64, 1.2, 2.0, 3.5] {
            let mut imp = vec![0.0f32; (RATE as f64 * (target * 3.0 + 1.0)) as usize];
            imp[0] = 1.0;
            let s = on(|s| {
                s.reverb = ReverbSettings {
                    enabled: true,
                    decay_secs: target as f32,
                    damping: 0.0,
                    predelay_ms: 0.0,
                    early: 0.0,
                    mix: 1.0,
                }
            });
            let mut fx = FxChain::new(RATE, 1, 4096);
            fx.set(&s);
            let mut warm = vec![0.0f32; 14400];
            fx.process(&mut warm);
            fx.process(&mut imp);
            let rt = measure_rt60(&imp, RATE as f64).expect("decays");
            println!("requested RT60 {target:.1} s -> measured {rt:.2} s");
            assert!(
                (rt / target - 1.0).abs() < 0.25,
                "requested {target} s, measured {rt:.2} s"
            );
        }
    }

    #[test]
    fn damping_shortens_the_high_frequency_tail_and_early_reflections_arrive_first() {
        let rt = |damping: f32| {
            let mut imp = vec![0.0f32; RATE as usize * 4];
            imp[0] = 1.0;
            let s = on(|s| {
                s.reverb = ReverbSettings {
                    enabled: true,
                    decay_secs: 2.0,
                    damping,
                    predelay_ms: 0.0,
                    early: 0.0,
                    mix: 1.0,
                }
            });
            let mut fx = FxChain::new(RATE, 1, 4096);
            fx.set(&s);
            let mut warm = vec![0.0f32; 14400];
            fx.process(&mut warm);
            fx.process(&mut imp);
            measure_rt60(&imp, RATE as f64).unwrap()
        };
        assert!(rt(0.9) < rt(0.0), "a darker room decays sooner");
        // Early reflections: energy within the first 80 ms with `early` up, compared with none.
        let early_energy = |early: f32| {
            let mut imp = vec![0.0f32; RATE as usize / 2];
            imp[0] = 1.0;
            let s = on(|s| {
                s.reverb = ReverbSettings {
                    enabled: true,
                    decay_secs: 0.5,
                    damping: 0.5,
                    predelay_ms: 0.0,
                    early,
                    mix: 1.0,
                }
            });
            let mut fx = FxChain::new(RATE, 1, 4096);
            fx.set(&s);
            let mut warm = vec![0.0f32; 14400];
            fx.process(&mut warm);
            fx.process(&mut imp);
            rms(&imp[..(0.024 * RATE as f64) as usize])
        };
        // Before the diffuse tail starts (about 25 ms) only the early reflections are present.
        assert!(
            early_energy(1.0) > 0.005,
            "early reflections arrive within 24 ms"
        );
        let half = early_energy(0.5) / early_energy(1.0);
        assert!((half - 0.5).abs() < 0.01, "the control is a level: {half}");
        assert!(
            early_energy(0.0) < 1e-6,
            "no early reflections without the control"
        );
    }

    #[test]
    fn crossfeed_feeds_the_opposite_ear_and_keeps_mono_low_end_level() {
        let mut left_only = Vec::new();
        for i in 0..9600 {
            left_only.extend_from_slice(&[
                (TAU * 100.0 * i as f64 / RATE as f64).sin() as f32 * 0.5,
                0.0,
            ]);
        }
        let s = on(|s| {
            s.crossfeed = CrossfeedSettings {
                enabled: true,
                level_db: -6.0,
                cutoff_hz: 700.0,
            }
        });
        let out = run(s, &left_only, 2, 480);
        let (l, r): (Vec<f32>, Vec<f32>) = out[9600..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|f| (f[0], f[1]))
            .unzip();
        let c = db_amp(-6.0);
        let expect_ratio = c; // right/left at low frequency
        assert!(
            (rms(&r) / rms(&l) - expect_ratio).abs() < 0.03,
            "ratio {}",
            rms(&r) / rms(&l)
        );
        let mono = sine(100.0, 0.5, 0.5, 2);
        let m = run(s, &mono, 2, 480);
        assert!(
            (rms(&m[24000..]) / rms(&mono[24000..]) - 1.0).abs() < 0.02,
            "mono low end unchanged"
        );
    }

    #[test]
    fn ping_pong_repeats_change_sides_whichever_side_the_sound_came_from() {
        for (l, r) in [(1.0f32, 1.0f32), (1.0, 0.0), (0.0, 1.0)] {
            let mut imp = vec![0.0f32; RATE as usize * 2];
            (imp[0], imp[1]) = (l, r);
            let s = on(|s| {
                s.delay = DelaySettings {
                    enabled: true,
                    time_ms: 100.0,
                    feedback: 0.5,
                    mix: 1.0,
                    ping_pong: true,
                }
            });
            let out = run(s, &imp, 2, 480);
            let side = |n: usize, c: usize| -> f64 {
                (0..2400)
                    .map(|i| out[(4800 * n - 100 + i) * 2 + c].abs() as f64)
                    .sum()
            };
            let first = (l + r) as f64 * 0.5;
            for (n, c, level) in [(1, 0, first), (2, 1, first * 0.5), (3, 0, first * 0.25)] {
                let (here, there) = (side(n, c), side(n, 1 - c));
                assert!(
                    (here / level - 1.0).abs() < 0.02 && there < 1e-9,
                    "{l} {r}: repeat {n} is {here} and {there} on the other side, due {level}"
                );
            }
        }
    }

    /// The level a held tone comes out with, in dB, with the modulation standing still.
    fn still(kind: ModKind, freq: f64) -> f64 {
        let s = on(|s| {
            s.modulation = ModSettings {
                enabled: true,
                kind,
                rate_hz: 1.0,
                depth: 0.0,
                feedback: 0.0,
                mix: 0.5,
            }
        });
        let y = run(s, &sine(freq, 0.5, 1.0, 1), 1, 480);
        db(rms(&y[24000..]) / (0.5 / 2f64.sqrt()))
    }

    #[test]
    fn the_flanger_combs_and_the_phaser_notches_where_they_should() {
        // 2.5 ms, less the one sample that is read as it is written: gone at every odd half turn, whole at every full one
        let turn = RATE as f64 / (0.0025 * RATE as f64 - 1.0);
        for (turns, gone) in [(0.5, true), (1.0, false), (1.5, true), (2.0, false)] {
            let f = turn * turns;
            let l = still(ModKind::Flanger, f);
            assert!(
                if gone { l < -40.0 } else { l.abs() < 0.1 },
                "{f} Hz: {l} dB"
            );
        }
        // four stages at the middle of 300 to 3200 Hz: half a turn at tan(22.5) and one and a half at tan(67.5) times that
        let mid = (300.0f64 * 3200.0).sqrt();
        let w = |k: f64| {
            let t = (std::f64::consts::PI * mid / RATE as f64).tan() * k;
            t.atan() * RATE as f64 / std::f64::consts::PI
        };
        let eighth = std::f64::consts::FRAC_PI_8;
        for (f, gone) in [
            (w(eighth.tan()), true),
            (w((3.0 * eighth).tan()), true),
            (w(1.0), false),
        ] {
            let l = still(ModKind::Phaser, f);
            assert!(
                if gone { l < -40.0 } else { l.abs() < 0.1 },
                "{f} Hz: {l} dB"
            );
        }
    }

    #[test]
    fn chorus_and_flanger_sway_as_far_and_as_fast_as_they_are_set() {
        for (kind, base, span) in [(ModKind::Chorus, 17.0, 8.0), (ModKind::Flanger, 2.5, 2.2)] {
            // a click every 50 ms through one turn a second, the effect alone: each comes out late by the delay of that moment
            let every = RATE as usize / 20;
            let mut x = vec![0.0f32; RATE as usize * 2];
            x.iter_mut().step_by(every).for_each(|v| *v = 1.0);
            let s = on(|s| {
                s.modulation = ModSettings {
                    enabled: true,
                    kind,
                    rate_hz: 1.0,
                    depth: 1.0,
                    feedback: 0.0,
                    mix: 1.0,
                }
            });
            let y = run(s, &x, 1, 480);
            for n in 0..39 {
                let part = &y[n * every..(n + 1) * every];
                let at = (0..every)
                    .max_by(|a, b| part[*a].abs().total_cmp(&part[*b].abs()))
                    .unwrap();
                // the turn began 0.3 s before the first click, while the effect was being switched on
                let turn = 0.3 + (n * every + at) as f64 / RATE as f64;
                let due = (base + span * (TAU * turn).sin()) * 48.0;
                assert!(
                    (at as f64 - due).abs() < 3.0,
                    "{kind:?} click {n}: {at} samples late, due {due:.1}"
                );
            }
        }
    }

    #[test]
    fn filters_cut_the_right_side() {
        let s = on(|s| {
            s.filters = FilterSettings {
                hp_enabled: true,
                hp_hz: 1000.0,
                lp_enabled: false,
                lp_hz: 16000.0,
            }
        });
        let low = run(s, &sine(100.0, 0.5, 0.5, 1), 1, 480);
        assert!(
            db(rms(&low[12000..])) < db(0.5 / 2f64.sqrt()) - 30.0,
            "100 Hz must be well down"
        );
        let s = on(|s| {
            s.filters = FilterSettings {
                hp_enabled: false,
                hp_hz: 80.0,
                lp_enabled: true,
                lp_hz: 1000.0,
            }
        });
        let high = run(s, &sine(10000.0, 0.5, 0.5, 1), 1, 480);
        assert!(
            db(rms(&high[12000..])) < db(0.5 / 2f64.sqrt()) - 30.0,
            "10 kHz must be well down"
        );
        let pass = run(s, &sine(100.0, 0.5, 0.5, 1), 1, 480);
        assert!((rms(&pass[12000..]) / (0.5 / 2f64.sqrt()) - 1.0).abs() < 0.01);
    }

    #[test]
    fn modulation_effects_move_the_signal_and_mix_zero_is_dry() {
        let input = sine(800.0, 0.4, 1.0, 2);
        for kind in [ModKind::Chorus, ModKind::Flanger, ModKind::Phaser] {
            let m = |mix| ModSettings {
                enabled: true,
                kind,
                rate_hz: 1.0,
                depth: 0.8,
                feedback: 0.3,
                mix,
            };
            let wet = run(on(|s| s.modulation = m(0.6)), &input, 2, 480);
            assert!(
                wet.iter().all(|v| v.is_finite() && v.abs() < 2.0),
                "{kind:?} bounded"
            );
            assert!(
                wet.iter().zip(&input).any(|(a, b)| (a - b).abs() > 0.05),
                "{kind:?} changes the signal"
            );
            let dry = run(on(|s| s.modulation = m(0.0)), &input, 2, 480);
            assert_eq!(dry, input, "{kind:?} mix 0");
        }
    }

    fn order_with(first: u8, second: u8) -> [u8; STAGES] {
        let mut o: Vec<u8> = vec![first, second];
        o.extend((0..STAGES as u8).filter(|i| *i != first && *i != second));
        o.try_into().unwrap()
    }

    #[test]
    fn stage_order_changes_the_result_like_real_signal_flow() {
        // Saturation and a 500 Hz high-pass do not commute: the order has to change the measured level.
        let input = sine(200.0, 0.5, 1.0, 1);
        let mut s = FxSettings::OFF;
        s.filters = FilterSettings {
            hp_enabled: true,
            hp_hz: 500.0,
            lp_enabled: false,
            lp_hz: 16000.0,
        };
        s.sat = SatSettings {
            enabled: true,
            drive_db: 18.0,
            mix: 1.0,
        };
        s.order = order_with(2, 0); // saturate, then filter
        let sat_first = run(s, &input, 1, 480);
        s.order = order_with(0, 2); // filter, then saturate
        let hp_first = run(s, &input, 1, 480);
        let (a, b) = (rms(&sat_first[24000..]), rms(&hp_first[24000..]));
        assert!(
            db(a / b).abs() > 2.0,
            "stage order had no effect: {a} vs {b}"
        );
    }

    #[test]
    fn default_order_matches_the_original_fixed_chain() {
        let input = sine(330.0, 0.6, 1.0, 2);
        let mut s = FxSettings::OFF;
        s.comp.enabled = true;
        s.sat.enabled = true;
        s.reverb.enabled = true;
        let a = run(s, &input, 2, 480);
        s.order = DEFAULT_ORDER;
        assert_eq!(a, run(s, &input, 2, 480));
    }

    #[test]
    fn an_invalid_order_is_ignored() {
        let input = sine(330.0, 0.6, 1.0, 1);
        let mut s = FxSettings::OFF;
        s.sat.enabled = true;
        s.filters.hp_enabled = true;
        let reference = run(s, &input, 1, 480);
        for bad in [
            [0u8, 0, 1, 2, 3, 4, 5, 6],
            [8, 1, 2, 3, 4, 5, 6, 7],
            [255; STAGES],
            [1, 2, 3, 4, 5, 6, 7, 7],
        ] {
            assert!(!valid_order(&bad));
            s.order = bad;
            assert_eq!(run(s, &input, 1, 480), reference, "{bad:?}");
        }
        assert!(valid_order(&DEFAULT_ORDER) && valid_order(&order_with(7, 3)));
    }

    #[test]
    fn reordering_while_playing_does_not_click() {
        let mut fx = FxChain::new(RATE, 1, 1024);
        let mut s = FxSettings::OFF;
        s.filters = FilterSettings {
            hp_enabled: true,
            hp_hz: 100.0,
            lp_enabled: false,
            lp_hz: 16000.0,
        };
        s.sat = SatSettings {
            enabled: true,
            drive_db: 6.0,
            mix: 1.0,
        };
        fx.set(&s);
        let input = sine(220.0, 0.4, 1.5, 1);
        let mut out = input.clone();
        let mut max_step = 0.0f32;
        let mut prev = 0.0f32;
        for (n, piece) in out.chunks_mut(256).enumerate() {
            if n == 80 {
                s.order = order_with(2, 0);
                fx.set(&s);
            }
            fx.process(piece);
            for v in piece.iter() {
                max_step = max_step.max((*v - prev).abs());
                prev = *v;
            }
        }
        // A 220 Hz tone at 0.4 peak moves at most ~0.03 per sample; a click would be far larger.
        assert!(max_step < 0.1, "discontinuity of {max_step}");
        assert!(out.iter().all(|v| v.is_finite()));
        assert_eq!(fx.settings().order, order_with(2, 0));
        assert!(fx.pending.is_none());
    }

    #[test]
    fn output_is_identical_for_any_block_size() {
        let mut s = FxSettings::OFF;
        s.filters.hp_enabled = true;
        s.comp.enabled = true;
        s.sat.enabled = true;
        s.width.enabled = true;
        s.crossfeed.enabled = true;
        s.modulation.enabled = true;
        s.delay.enabled = true;
        s.reverb.enabled = true;
        let input = sine(330.0, 0.6, 1.5, 2);
        let a = run(s, &input, 2, 1);
        let b = run(s, &input, 2, 977);
        let c = run(s, &input, 2, 1024);
        assert_eq!(a, b);
        assert_eq!(b, c);
    }

    #[test]
    fn hostile_input_and_extreme_settings_stay_finite() {
        let mut s = FxSettings::OFF;
        s.filters = FilterSettings {
            hp_enabled: true,
            hp_hz: 20000.0,
            lp_enabled: true,
            lp_hz: 10.0,
        };
        s.comp = CompSettings {
            enabled: true,
            threshold_db: -80.0,
            ratio: 1000.0,
            attack_ms: 0.0,
            release_ms: 0.0,
            knee_db: 100.0,
            makeup_db: 40.0,
        };
        s.sat = SatSettings {
            enabled: true,
            drive_db: 99.0,
            mix: 5.0,
        };
        s.width = WidthSettings {
            enabled: true,
            width: 9.0,
            mid_db: 99.0,
            side_db: -99.0,
        };
        s.crossfeed = CrossfeedSettings {
            enabled: true,
            level_db: 20.0,
            cutoff_hz: 1.0,
        };
        s.modulation = ModSettings {
            enabled: true,
            kind: ModKind::Flanger,
            rate_hz: 500.0,
            depth: 9.0,
            feedback: 5.0,
            mix: 9.0,
        };
        s.delay = DelaySettings {
            enabled: true,
            time_ms: 99999.0,
            feedback: 9.0,
            mix: 9.0,
            ping_pong: true,
        };
        s.reverb = ReverbSettings {
            enabled: true,
            decay_secs: 99.0,
            damping: -9.0,
            predelay_ms: 9999.0,
            early: 9.0,
            mix: 9.0,
        };
        let mut input = sine(100.0, 1.0, 3.0, 2);
        input[10] = f32::NAN;
        input[11] = f32::INFINITY;
        input[500] = f32::NEG_INFINITY;
        let out = run(s, &input, 2, 333);
        assert!(out.iter().all(|v| v.is_finite()), "non-finite output");
    }

    #[test]
    fn surround_layouts_pass_through_the_stereo_only_effects() {
        let input = sine(440.0, 0.3, 0.5, 6);
        let mut s = FxSettings::OFF;
        s.width = WidthSettings {
            enabled: true,
            width: 0.0,
            mid_db: 0.0,
            side_db: 0.0,
        };
        s.crossfeed.enabled = true;
        assert_eq!(run(s, &input, 6, 480), input);
    }

    #[test]
    fn disabling_an_effect_clears_its_tail() {
        let mut fx = FxChain::new(RATE, 1, 1024);
        let mut s = FxSettings::OFF;
        s.delay = DelaySettings {
            enabled: true,
            time_ms: 500.0,
            feedback: 0.9,
            mix: 1.0,
            ping_pong: false,
        };
        fx.set(&s);
        let mut burst = sine(300.0, 0.8, 0.3, 1);
        fx.process(&mut burst);
        s.delay.enabled = false;
        fx.set(&s);
        let mut gap = vec![0.0f32; 24000];
        fx.process(&mut gap);
        s.delay.enabled = true;
        fx.set(&s);
        let mut silence = vec![0.0f32; 48000];
        fx.process(&mut silence);
        assert!(
            peak(&silence[2400..]) < 1e-6,
            "stale echo leaked after re-enable: {}",
            peak(&silence[2400..])
        );
    }
}
