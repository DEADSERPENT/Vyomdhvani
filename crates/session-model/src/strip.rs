//! The channel strip of a track, bus or master (M3, MIX-01, MIX-04, MIX-05): what happens to its signal before the fader.
//! The order is fixed: input gain, gate, low cut and EQ, compressor, the rack of effects, delay, reverb, limiter, balance. A strip left at its defaults is
//! not written to the file and does not touch the audio.

use crate::modulation::{self, Modulator};
use crate::rack::{self, Insert};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Strip {
    /// Level into the strip, dB: what the gate, compressor and limiter see.
    pub input_gain_db: f64,
    /// Stereo balance: turns down the side it moves away from, and never raises the other. -1 left only, +1 right only.
    pub balance: f64,
    pub gate: Gate,
    pub eq: ChannelEq,
    pub comp: Comp,
    /// Effects in the order the signal goes through them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rack: Vec<Insert>,
    pub delay: ChannelDelay,
    pub reverb: ChannelReverb,
    pub limiter: ChannelLimiter,
    /// What moves settings of this strip by itself.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mods: Vec<Modulator>,
    /// The preset the settings came from: a name to show, with no part in the sound.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

impl Strip {
    pub fn is_default(&self) -> bool {
        self.preset.is_none() && *self == Self::default()
            || self.preset.is_some()
                && Self {
                    preset: None,
                    ..self.clone()
                } == Self::default()
    }

    /// The channels that control this strip's gate, compressor and effects in place of its own signal, whether or not those are on.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        [&self.gate.key, &self.comp.key]
            .into_iter()
            .chain(self.rack.iter().map(|x| &x.key))
            .filter_map(|k| k.as_deref())
    }

    /// Let go of a channel that is about to be deleted. What it controlled is switched off: left on, it would start to act on
    /// the strip's own signal instead, which nobody asked for. True when there was something to let go of.
    pub fn release_key(&mut self, id: &str) -> bool {
        let mut any = false;
        let own = [
            (&mut self.gate.key, &mut self.gate.enabled),
            (&mut self.comp.key, &mut self.comp.enabled),
        ];
        let rack = self.rack.iter_mut().map(|x| (&mut x.key, &mut x.enabled));
        for (key, enabled) in own.into_iter().chain(rack) {
            if key.as_deref() == Some(id) {
                *key = None;
                *enabled = false;
                any = true;
            }
        }
        any
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Gate {
    pub enabled: bool,
    pub threshold_db: f64,
    /// How far a closed gate turns the signal down, dB (0 or negative).
    pub range_db: f64,
    pub attack_ms: f64,
    pub hold_ms: f64,
    pub release_ms: f64,
    /// The channel whose signal opens the gate (its sidechain, MIX-12); none is the strip's own.
    pub key: Option<String>,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_db: -50.0,
            range_db: -40.0,
            attack_ms: 1.0,
            hold_ms: 50.0,
            release_ms: 150.0,
            key: None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BandShape {
    Bell,
    LowShelf,
    HighShelf,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Band {
    pub shape: BandShape,
    pub freq: f64,
    pub gain_db: f64,
    pub q: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ChannelEq {
    pub enabled: bool,
    pub low_cut: bool,
    pub low_cut_hz: f64,
    pub bands: [Band; 4],
}

impl Default for ChannelEq {
    fn default() -> Self {
        let band = |shape, freq, q| Band {
            shape,
            freq,
            gain_db: 0.0,
            q,
        };
        Self {
            enabled: false,
            low_cut: false,
            low_cut_hz: 80.0,
            bands: [
                band(BandShape::LowShelf, 100.0, 0.7),
                band(BandShape::Bell, 400.0, 1.0),
                band(BandShape::Bell, 2500.0, 1.0),
                band(BandShape::HighShelf, 8000.0, 0.7),
            ],
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Comp {
    pub enabled: bool,
    pub threshold_db: f64,
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub knee_db: f64,
    pub makeup_db: f64,
    /// How much of the output is compressed: 1 all of it, less leaves some of the untouched signal in (parallel compression).
    pub mix: f64,
    /// The channel whose level the compressor answers to (its sidechain, MIX-12); none is the strip's own.
    pub key: Option<String>,
}

impl Default for Comp {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_db: -18.0,
            ratio: 3.0,
            attack_ms: 10.0,
            release_ms: 120.0,
            knee_db: 6.0,
            makeup_db: 0.0,
            mix: 1.0,
            key: None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ChannelDelay {
    pub enabled: bool,
    pub time_ms: f64,
    /// Level of each repeat against the one before it, 0 to 0.9.
    pub feedback: f64,
    /// Repeats go from side to side.
    pub ping_pong: bool,
    /// 0 the signal alone, 1 the repeats alone (a return).
    pub mix: f64,
}

impl Default for ChannelDelay {
    fn default() -> Self {
        Self {
            enabled: false,
            time_ms: 375.0,
            feedback: 0.35,
            ping_pong: false,
            mix: 0.25,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ChannelReverb {
    pub enabled: bool,
    /// Time for the tail to fall by 60 dB, seconds.
    pub decay_secs: f64,
    /// 0 a bright tail, 1 a dark one.
    pub damping: f64,
    pub predelay_ms: f64,
    /// Level of the first separate echoes, 0 to 1.
    pub early: f64,
    /// 0 the signal alone, 1 the room alone (a return).
    pub mix: f64,
}

impl Default for ChannelReverb {
    fn default() -> Self {
        Self {
            enabled: false,
            decay_secs: 1.8,
            damping: 0.5,
            predelay_ms: 20.0,
            early: 0.5,
            mix: 0.25,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ChannelLimiter {
    pub enabled: bool,
    pub ceiling_db: f64,
    pub release_ms: f64,
}

impl Default for ChannelLimiter {
    fn default() -> Self {
        Self {
            enabled: false,
            ceiling_db: -1.0,
            release_ms: 100.0,
        }
    }
}

/// Every number in range and every effect sound, or what is not.
pub fn check(s: &Strip) -> Result<(), String> {
    let g = &s.gate;
    let c = &s.comp;
    let l = &s.limiter;
    let mut ranges = vec![
        ("input gain", s.input_gain_db, -60.0, 24.0),
        ("balance", s.balance, -1.0, 1.0),
        ("gate threshold", g.threshold_db, -90.0, 0.0),
        ("gate range", g.range_db, -90.0, 0.0),
        ("gate attack", g.attack_ms, 0.05, 100.0),
        ("gate hold", g.hold_ms, 0.0, 2000.0),
        ("gate release", g.release_ms, 5.0, 4000.0),
        ("low cut", s.eq.low_cut_hz, 20.0, 1000.0),
        ("compressor threshold", c.threshold_db, -60.0, 0.0),
        ("compressor ratio", c.ratio, 1.0, 20.0),
        ("compressor attack", c.attack_ms, 0.1, 200.0),
        ("compressor release", c.release_ms, 5.0, 4000.0),
        ("compressor knee", c.knee_db, 0.0, 24.0),
        ("compressor makeup", c.makeup_db, -24.0, 24.0),
        ("compressor mix", c.mix, 0.0, 1.0),
        ("delay time", s.delay.time_ms, 1.0, 2000.0),
        ("delay feedback", s.delay.feedback, 0.0, 0.9),
        ("delay mix", s.delay.mix, 0.0, 1.0),
        ("reverb decay", s.reverb.decay_secs, 0.1, 20.0),
        ("reverb damping", s.reverb.damping, 0.0, 1.0),
        ("reverb pre-delay", s.reverb.predelay_ms, 0.0, 190.0),
        ("reverb early echoes", s.reverb.early, 0.0, 1.0),
        ("reverb mix", s.reverb.mix, 0.0, 1.0),
        ("limiter ceiling", l.ceiling_db, -24.0, 0.0),
        ("limiter release", l.release_ms, 5.0, 1000.0),
    ];
    for b in &s.eq.bands {
        ranges.push(("EQ frequency", b.freq, 20.0, 20_000.0));
        ranges.push(("EQ gain", b.gain_db, -24.0, 24.0));
        ranges.push(("EQ width", b.q, 0.1, 18.0));
    }
    for (name, v, lo, hi) in ranges {
        if !v.is_finite() || v < lo || v > hi {
            return Err(format!("{name} is out of range"));
        }
    }
    modulation::check(s)?;
    rack::check(&s.rack)
}
