//! The audio side of the channel strips: the processors that remember something from one block to the next, and the
//! delays that keep tracks in time when a strip adds latency (ENG-04, RG-12).

use crate::MediaSource;
use audio_dsp::fx::{ChannelFx, CompSettings, Compressor, DelaySettings, ReverbSettings};
use audio_dsp::rack::{self, RackFx};
use audio_dsp::{db_to_lin, BandKind, Biquad, BiquadCoeffs, EqBand, Limiter, ParametricEq};
use session_model::rack::Insert;
use session_model::{BandShape, Strip};

const LOOKAHEAD_MS: f64 = 1.5;
/// A gate opens at its threshold and closes this far below it, so a level resting on the threshold does not chatter.
const HYSTERESIS_DB: f64 = 3.0;

/// How much each part of a strip turned the signal down at its hardest in a block, dB (0 or negative).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Reduction {
    pub gate: f32,
    pub dynamics: f32,
}

/// The signals a strip listens to in place of its own, as long as the block they are used on: its gate, its compressor, then each
/// effect of its rack.
pub(crate) type Keys<'a> = [Option<&'a [[f32; 2]]>];

struct GateState {
    env: f64,
    gain: f64,
    open: bool,
    hold: u32,
}

impl GateState {
    fn process(
        &mut self,
        g: &session_model::Gate,
        rate: f64,
        buf: &mut [[f32; 2]],
        key: Option<&[[f32; 2]]>,
    ) -> f32 {
        let coef = |ms: f64| 1.0 - (-1.0 / (ms * 1e-3 * rate)).exp();
        let (att, rel) = (coef(g.attack_ms), coef(g.release_ms));
        let env_rel = (-1.0 / (0.010 * rate)).exp();
        let (on, off) = (
            db_to_lin(g.threshold_db),
            db_to_lin(g.threshold_db - HYSTERESIS_DB),
        );
        let floor = db_to_lin(g.range_db);
        let hold = (g.hold_ms * 1e-3 * rate) as u32;
        let mut least = 1.0f64;
        for (k, f) in buf.iter_mut().enumerate() {
            let heard = key.map_or(*f, |key| key[k]);
            let peak = heard[0].abs().max(heard[1].abs()) as f64;
            self.env = peak.max(self.env * env_rel);
            if self.env >= on {
                self.open = true;
                self.hold = hold;
            } else if self.env < off {
                if self.hold > 0 {
                    self.hold -= 1;
                } else {
                    self.open = false;
                }
            }
            let target = if self.open { 1.0 } else { floor };
            let c = if target > self.gain { att } else { rel };
            self.gain += (target - self.gain) * c;
            least = least.min(self.gain);
            f[0] = (f[0] as f64 * self.gain) as f32;
            f[1] = (f[1] as f64 * self.gain) as f32;
        }
        (20.0 * least.max(1e-6).log10()) as f32
    }
}

/// One effect of the rack, running.
struct Slot {
    id: String,
    kind: String,
    media: Option<String>,
    /// Its place in the rack, switched off ones counted.
    place: usize,
    v: Vec<f64>,
    fx: Box<dyn RackFx>,
    late: usize,
    /// How far behind the strip's input the signal is when it comes here. A key waits as long.
    behind: usize,
    wait: DelayLine,
    heard: Vec<[f32; 2]>,
}

/// A strip without its rack, which is followed on its own.
fn bare(s: &Strip) -> Strip {
    Strip {
        input_gain_db: s.input_gain_db,
        balance: s.balance,
        gate: s.gate.clone(),
        eq: s.eq.clone(),
        comp: s.comp.clone(),
        rack: Vec::new(),
        delay: s.delay.clone(),
        reverb: s.reverb.clone(),
        limiter: s.limiter.clone(),
        preset: None,
        mods: Vec::new(),
    }
}

/// The running processors of one strip.
pub(crate) struct StripState {
    rate: u32,
    set: Strip,
    slots: Vec<Slot>,
    gate: GateState,
    cut: [Biquad; 2],
    cut_coeffs: BiquadCoeffs,
    eq: ParametricEq,
    comp: Compressor,
    /// Made when the delay or the reverb is first switched on.
    fx: Option<ChannelFx>,
    limiter: Limiter,
    dry: Vec<[f32; 2]>,
}

impl StripState {
    pub fn new(rate: u32, set: &Strip, media: &dyn MediaSource) -> Self {
        let mut s = Self {
            rate,
            set: bare(set),
            slots: Vec::new(),
            gate: GateState {
                env: 0.0,
                gain: 1.0,
                open: true,
                hold: 0,
            },
            cut: [Biquad::default(); 2],
            cut_coeffs: BiquadCoeffs::IDENTITY,
            eq: ParametricEq::new(rate, 2),
            comp: Compressor::new(rate, 2),
            fx: None,
            limiter: limiter(rate, set),
            dry: Vec::new(),
        };
        s.apply(None);
        s.follow_rack(&set.rack, media);
        s
    }

    /// Follow a changed setting without losing what the processors remember.
    pub fn follow(&mut self, set: &Strip, media: &dyn MediaSource) {
        self.follow_rack(&set.rack, media);
        self.follow_bare(&bare(set));
    }

    /// The same for all but the rack.
    pub fn follow_bare(&mut self, set: &Strip) {
        if self.set == *set {
            return;
        }
        let was = std::mem::replace(&mut self.set, set.clone());
        self.apply(Some(&was));
    }

    /// The settings the strip runs with now, all but the rack's.
    pub fn now(&self) -> &Strip {
        &self.set
    }

    fn follow_rack(&mut self, set: &[Insert], media: &dyn MediaSource) {
        let mut old = std::mem::take(&mut self.slots);
        let mut behind = 0;
        for (place, x) in set.iter().enumerate().filter(|(_, x)| x.enabled) {
            let v = x.numbers();
            let late = rack::latency(&x.kind, self.rate, &v);
            let same = |s: &Slot| s.id == x.id && s.kind == x.kind && s.media == x.media;
            let slot = match old.iter().position(same) {
                Some(k) => {
                    let mut s = old.swap_remove(k);
                    if s.behind != behind {
                        s.behind = behind;
                        s.wait = DelayLine::new(behind);
                    }
                    s.place = place;
                    s.late = late;
                    s.set(&v);
                    s
                }
                None => {
                    let file = x.media.as_deref().and_then(|m| media.whole(m));
                    let Some(fx) = rack::make(&x.kind, self.rate, &v, file) else {
                        continue;
                    };
                    Slot {
                        id: x.id.clone(),
                        kind: x.kind.clone(),
                        media: x.media.clone(),
                        place,
                        v,
                        fx,
                        late,
                        behind,
                        wait: DelayLine::new(behind),
                        heard: Vec::new(),
                    }
                }
            };
            behind += late;
            self.slots.push(slot);
        }
    }

    pub fn slots(&self) -> usize {
        self.slots.len()
    }

    /// How far behind the input the signal is at an effect; past the last one, behind the whole rack.
    pub fn behind(&self, slot: usize) -> usize {
        match self.slots.get(slot) {
            Some(s) => s.behind,
            None => self.slots.last().map_or(0, |s| s.behind + s.late),
        }
    }

    /// The place in the rack and the settings of a running effect.
    pub fn slot(&self, k: usize) -> (usize, &[f64]) {
        (self.slots[k].place, &self.slots[k].v)
    }

    pub fn set_slot(&mut self, k: usize, v: &[f64]) {
        self.slots[k].set(v);
    }

    /// How much each effect that does so turns the signal down now, dB, by id.
    pub fn rack_reduction(&self) -> impl Iterator<Item = (&str, f32)> {
        self.slots
            .iter()
            .map(|s| (s.id.as_str(), s.fx.reduction_db()))
    }

    /// The delay or the reverb is still heard, or fading out.
    pub fn sounding(&self) -> bool {
        self.fx.as_ref().is_some_and(|f| !f.idle())
    }

    /// Hand the settings to the processors: all of them at the start, then only those of the sections that changed since `was`.
    fn apply(&mut self, was: Option<&Strip>) {
        let rate = self.rate as f64;
        if was.is_none_or(|w| w.eq != self.set.eq) {
            self.apply_eq(rate);
        }
        if was.is_none_or(|w| w.comp != self.set.comp) {
            self.apply_comp();
        }
        if was.is_none_or(|w| w.limiter != self.set.limiter) {
            let l = &self.set.limiter;
            self.limiter.set_ceiling_db(l.ceiling_db);
            self.limiter.set_release_ms(self.rate, l.release_ms);
        }
        if was.is_none_or(|w| w.delay != self.set.delay || w.reverb != self.set.reverb) {
            self.apply_fx(was.is_none());
        }
    }

    fn apply_eq(&mut self, rate: f64) {
        // a filter may not sit at or above half the sample rate
        let top = rate * 0.45;
        let e = &self.set.eq;
        self.cut_coeffs = BiquadCoeffs::highpass(rate, e.low_cut_hz.min(top));
        self.eq.set_bands(&e.bands.map(|b| EqBand {
            kind: match b.shape {
                BandShape::Bell => BandKind::Peaking,
                BandShape::LowShelf => BandKind::LowShelf,
                BandShape::HighShelf => BandKind::HighShelf,
            },
            freq: b.freq.min(top),
            gain_db: b.gain_db,
            q: b.q,
        }));
    }

    fn apply_comp(&mut self) {
        let c = &self.set.comp;
        self.comp.set(&CompSettings {
            enabled: c.enabled,
            threshold_db: c.threshold_db as f32,
            ratio: c.ratio as f32,
            attack_ms: c.attack_ms as f32,
            release_ms: c.release_ms as f32,
            knee_db: c.knee_db as f32,
            makeup_db: c.makeup_db as f32,
        });
    }

    fn apply_fx(&mut self, fresh: bool) {
        let (d, r) = (&self.set.delay, &self.set.reverb);
        let delay = DelaySettings {
            enabled: d.enabled,
            time_ms: d.time_ms as f32,
            feedback: d.feedback as f32,
            mix: d.mix as f32,
            ping_pong: d.ping_pong,
        };
        let reverb = ReverbSettings {
            enabled: r.enabled,
            decay_secs: r.decay_secs as f32,
            damping: r.damping as f32,
            predelay_ms: r.predelay_ms as f32,
            early: r.early as f32,
            mix: r.mix as f32,
        };
        if let Some(fx) = &mut self.fx {
            fx.set(&delay, &reverb);
        } else if d.enabled || r.enabled {
            self.fx = Some(ChannelFx::new(self.rate, &delay, &reverb, fresh));
        }
    }

    pub fn process(&mut self, buf: &mut [[f32; 2]], keys: &Keys) -> Reduction {
        let mut red = self.before_rack(buf, keys);
        for k in 0..self.slots.len() {
            let key = keys.get(2 + self.slots[k].place).copied().flatten();
            self.through(k, buf, key);
        }
        red.dynamics += self.after_rack(buf);
        red
    }

    /// Through one effect. Its key comes as it is at the strip's input.
    pub fn through(&mut self, k: usize, buf: &mut [[f32; 2]], key: Option<&[[f32; 2]]>) {
        let s = &mut self.slots[k];
        let key = match key {
            Some(key) if s.behind > 0 => {
                s.heard.clear();
                s.heard.extend(key.iter().map(|f| s.wait.tick(*f)));
                Some(s.heard.as_slice())
            }
            k => k,
        };
        s.fx.process(buf, key);
    }

    /// Input level, gate, EQ and compressor.
    pub fn before_rack(&mut self, buf: &mut [[f32; 2]], keys: &Keys) -> Reduction {
        let mut red = Reduction::default();
        let key = |k: usize| keys.get(k).copied().flatten();
        let s = &self.set;
        if s.input_gain_db != 0.0 {
            let g = db_to_lin(s.input_gain_db) as f32;
            buf.as_flattened_mut().iter_mut().for_each(|v| *v *= g);
        }
        if s.gate.enabled {
            red.gate = self.gate.process(&s.gate, self.rate as f64, buf, key(0));
        }
        if s.eq.enabled {
            if s.eq.low_cut {
                for f in buf.iter_mut() {
                    for (v, b) in f.iter_mut().zip(&mut self.cut) {
                        *v = b.tick(&self.cut_coeffs, *v as f64) as f32;
                    }
                }
            }
            self.eq.process(buf.as_flattened_mut());
        }
        if s.comp.enabled {
            let mix = s.comp.mix;
            if mix < 1.0 {
                self.dry.clear();
                self.dry.extend_from_slice(buf);
            }
            match key(1) {
                Some(key) => self
                    .comp
                    .process_keyed(buf.as_flattened_mut(), key.as_flattened()),
                None => self.comp.process_block(buf.as_flattened_mut()),
            }
            if mix < 1.0 {
                let wet = buf.as_flattened_mut().iter_mut();
                for (w, d) in wet.zip(self.dry.as_flattened()) {
                    *w = (*d as f64 * (1.0 - mix) + *w as f64 * mix) as f32;
                }
            }
            red.dynamics += self.comp.gain_reduction_db() as f32;
        }
        red
    }

    /// Delay, reverb, limiter and balance. Gives how far the limiter turned it down.
    pub fn after_rack(&mut self, buf: &mut [[f32; 2]]) -> f32 {
        let s = &self.set;
        let mut red = 0.0;
        if let Some(fx) = &mut self.fx {
            fx.process(buf.as_flattened_mut());
        }
        if s.limiter.enabled {
            self.limiter.process(buf.as_flattened_mut());
            red -= self.limiter.gain_reduction_db.abs() as f32;
        }
        if s.balance != 0.0 {
            let (l, r) = (
                (1.0 - s.balance).min(1.0) as f32,
                (1.0 + s.balance).min(1.0) as f32,
            );
            for f in buf {
                f[0] *= l;
                f[1] *= r;
            }
        }
        red
    }
}

impl Slot {
    fn set(&mut self, v: &[f64]) {
        if self.v != v {
            self.v.clear();
            self.v.extend_from_slice(v);
            self.fx.set(v);
        }
    }
}

fn limiter(rate: u32, s: &Strip) -> Limiter {
    Limiter::new(
        rate,
        2,
        s.limiter.ceiling_db,
        LOOKAHEAD_MS,
        s.limiter.release_ms,
    )
}

/// The frames a strip holds its signal back.
pub(crate) fn latency(rate: u32, s: &Strip) -> usize {
    let rack: usize = on(s)
        .map(|x| rack::latency(&x.kind, rate, &x.numbers()))
        .sum();
    if s.limiter.enabled {
        rack + limiter(rate, s).latency_frames()
    } else {
        rack
    }
}

/// The effects of a rack that are switched on.
fn on(s: &Strip) -> impl Iterator<Item = &Insert> {
    s.rack.iter().filter(|x| x.enabled)
}

/// Whether a strip has anything to remember between blocks.
pub(crate) fn has_memory(s: &Strip) -> bool {
    s.gate.enabled
        || s.eq.enabled
        || s.comp.enabled
        || s.delay.enabled
        || s.reverb.enabled
        || s.limiter.enabled
        || on(s).next().is_some()
}

/// A tail counts as over once it is this far below the sound that caused it.
const TAIL_DB: f64 = 96.0;
const LONGEST_TAIL_SECS: f64 = 60.0;

/// How long a strip goes on sounding after its input stops, in frames. `length` tells how long a file of the session is, in seconds.
pub(crate) fn tail(rate: u32, s: &Strip, length: impl Fn(&str) -> f64) -> usize {
    let mut secs: f64 = on(s)
        .map(|x| {
            let file = x.media.as_deref().map_or(0.0, &length);
            rack::tail_secs(&x.kind, &x.numbers(), file)
        })
        .sum();
    if s.delay.enabled && s.delay.mix > 0.0 {
        let repeats = if s.delay.feedback > 0.0 {
            (-TAIL_DB / 20.0 / s.delay.feedback.log10()).ceil()
        } else {
            0.0
        };
        secs += s.delay.time_ms * 1e-3 * (1.0 + repeats);
    }
    if s.reverb.enabled && s.reverb.mix > 0.0 {
        // the first echoes and the diffusers take about a tenth of a second of their own
        secs += s.reverb.decay_secs * TAIL_DB / 60.0 + s.reverb.predelay_ms * 1e-3 + 0.1;
    }
    (secs.min(LONGEST_TAIL_SECS) * rate as f64).ceil() as usize
}

/// A fixed delay of whole frames.
pub(crate) struct DelayLine {
    buf: Vec<[f32; 2]>,
    at: usize,
}

impl DelayLine {
    pub fn new(frames: usize) -> Self {
        Self {
            buf: vec![[0.0; 2]; frames],
            at: 0,
        }
    }

    pub fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        if self.buf.is_empty() {
            return x;
        }
        let out = std::mem::replace(&mut self.buf[self.at], x);
        self.at = (self.at + 1) % self.buf.len();
        out
    }
}
