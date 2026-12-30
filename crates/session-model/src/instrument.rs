//! Parts: audio that is played by an instrument instead of read from a file (M4). A [`Recipe`] says which sounds play which notes; the
//! `audio-instruments` crate turns it into audio, the same every time, so a session keeps the recipe and never the sound. The result
//! stands in the session as [`crate::Media`], so clips, fades, effects and exports treat it like any other audio.
//!
//! [`KINDS`] describes every instrument the way [`crate::rack::KINDS`] describes the effects. The interface has it as
//! `frontend/src/lib/instruments.json`; a test keeps the two the same.

use crate::rack::{hz, kind, log, ms, pc, pick, set, Kind, Setting, Unit, OFF_ON};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_LAYERS: usize = 16;
pub const MAX_ZONES: usize = 128;
pub const MAX_NOTES: usize = 4096;
pub const MAX_STEPS: u32 = 256;
pub const MAX_REPEATS: u32 = 256;
/// The longest a part may play, seconds, before what rings after it.
pub const MAX_SECS: f64 = 1200.0;

/// How long all the notes of a part may sound, laid end to end, seconds: each different one worked out, and each time one is heard.
const MAX_MADE: f64 = 60_000.0;
const MAX_HEARD: f64 = 250_000.0;

/// What a part plays: a pattern, on one or several sounds at once.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Recipe {
    #[serde(default)]
    pub name: String,
    /// The tempo it is played at: that of the session.
    pub bpm: f64,
    pub pattern: Pattern,
    /// Sounds laid over each other. Each plays the notes in its range.
    pub layers: Vec<Layer>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Pattern {
    pub steps: u32,
    /// Steps in a beat: 4 are sixteenths where the beat is a quarter.
    pub per_beat: u32,
    #[serde(default = "one")]
    pub repeats: u32,
    /// How late every second step comes, as a part of a step.
    #[serde(default)]
    pub swing: f64,
    #[serde(default)]
    pub notes: Vec<Note>,
}

fn one() -> u32 {
    1
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub step: u32,
    /// In steps.
    pub length: f64,
    /// 60 is middle C, 69 is 440 Hz.
    pub pitch: u8,
    /// 0 to 1.
    pub velocity: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Layer {
    pub kind: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub pan: f64,
    /// Semitones.
    #[serde(default)]
    pub transpose: i32,
    /// The notes it answers to, so that a kit can hold a sound for each.
    #[serde(default)]
    pub low: u8,
    #[serde(default = "top")]
    pub high: u8,
    /// Only what differs from its default.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, f64>,
    /// The recordings a sampler plays, each over its own notes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<Zone>,
    /// The preset the settings came from: a name to show, with no part in the sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

fn yes() -> bool {
    true
}

fn top() -> u8 {
    127
}

/// A recording, and the notes and strengths it is for.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Zone {
    pub media: String,
    /// The note at which it plays as it was recorded.
    pub root: u8,
    pub low: u8,
    pub high: u8,
    #[serde(default)]
    pub soft: f64,
    #[serde(default = "full")]
    pub loud: f64,
    #[serde(default)]
    pub gain_db: f64,
}

fn full() -> f64 {
    1.0
}

const SYNTH: &str = "Synthesizers";
const SAMPLE: &str = "Samplers";
const SOURCE: &str = "Generators";
const WAVES: &[&str] = &["Saw", "Pulse", "Triangle", "Sine"];

const ATTACK: Setting = log(set("attack", "Attack", Unit::Ms, 0.5, 10000.0, 4.0));
const DECAY: Setting = log(set("decay", "Decay", Unit::Ms, 1.0, 20000.0, 300.0));
const RELEASE: Setting = log(set("release", "Release", Unit::Ms, 1.0, 20000.0, 200.0));
const fn sustain(default: f64) -> Setting {
    pc("sustain", "Sustain", default)
}
const fn from(s: Setting, default: f64) -> Setting {
    Setting { default, ..s }
}
const VELOCITY: Setting = pc("velocity", "Velocity", 0.7);

/// Every instrument. The synthesizer reads the settings by name.
#[rustfmt::skip]
pub const KINDS: &[Kind] = &[
    kind("analog", "Subtractive synthesizer", SYNTH, "Two oscillators, a sub and noise, shaped by a filter with an envelope of its own.", &[
        pick("wave1", "Wave 1", WAVES, 0.0), pick("wave2", "Wave 2", WAVES, 0.0), pc("blend", "1 to 2", 0.4),
        set("tune2", "Tune 2", Unit::Semitones, -24.0, 24.0, 0.0), set("fine2", "Fine 2", Unit::Cents, -50.0, 50.0, 7.0), set("width", "Pulse width", Unit::Percent, 0.05, 0.95, 0.5),
        pc("sub", "Sub", 0.0), pc("noise", "Noise", 0.0),
        set("voices", "Voices", Unit::Number, 1.0, 7.0, 1.0), set("detune", "Detune", Unit::Cents, 0.0, 60.0, 14.0), pc("spread", "Spread", 0.7),
        pick("filter", "Filter", &["Low-pass", "Band-pass", "High-pass"], 0.0), pick("slope", "Slope", &["12 dB", "24 dB"], 1.0),
        hz("cutoff", "Cutoff", 20.0, 20000.0, 4000.0), pc("res", "Resonance", 0.15), pc("track", "Follow note", 0.4),
        set("fAmount", "Envelope", Unit::Semitones, -72.0, 72.0, 24.0), log(set("fAttack", "F attack", Unit::Ms, 0.5, 10000.0, 2.0)), log(set("fDecay", "F decay", Unit::Ms, 1.0, 20000.0, 350.0)), pc("fSustain", "F sustain", 0.3),
        log(set("lfoRate", "LFO rate", Unit::Hz, 0.05, 30.0, 5.0)), set("lfoPitch", "To pitch", Unit::Cents, 0.0, 200.0, 0.0), set("lfoCutoff", "To cutoff", Unit::Semitones, 0.0, 36.0, 0.0),
        ATTACK, DECAY, sustain(0.7), RELEASE, VELOCITY,
    ]),
    kind("fm", "FM synthesizer", SYNTH, "Sines that bend each other: bells, electric pianos, basses and metal.", &[
        pick("shape", "Routing", &["3 into 2 into 1", "2 and 3 into 1", "2 into 1, 3 beside"], 0.0),
        set("ratio2", "Ratio 2", Unit::Number, 0.25, 16.0, 1.0), set("ratio3", "Ratio 3", Unit::Number, 0.25, 16.0, 2.0), set("fine2", "Fine 2", Unit::Cents, -50.0, 50.0, 0.0),
        set("amount2", "Amount 2", Unit::Number, 0.0, 12.0, 2.0), set("amount3", "Amount 3", Unit::Number, 0.0, 12.0, 0.0), pc("feedback", "Feedback", 0.0),
        log(set("mDecay", "Tone decay", Unit::Ms, 1.0, 20000.0, 600.0)), pc("mSustain", "Tone sustain", 0.2), pc("bright", "Velocity to tone", 0.5),
        ATTACK, from(DECAY, 1500.0), sustain(0.0), from(RELEASE, 300.0), VELOCITY,
    ]),
    kind("wavetable", "Wavetable synthesizer", SYNTH, "One wave that turns into another as it plays.", &[
        pick("table", "Table", &["Sine to saw", "Hollow to bright", "Vowels", "Pulse sweep", "Glass"], 0.0),
        pc("position", "Position", 0.3), set("move", "Envelope", Unit::Percent, -1.0, 1.0, 0.4), log(set("mDecay", "Env decay", Unit::Ms, 1.0, 20000.0, 900.0)),
        log(set("lfoRate", "LFO rate", Unit::Hz, 0.05, 30.0, 0.4)), pc("lfoMove", "To position", 0.0),
        set("voices", "Voices", Unit::Number, 1.0, 7.0, 3.0), set("detune", "Detune", Unit::Cents, 0.0, 60.0, 10.0), pc("spread", "Spread", 0.7),
        hz("cutoff", "Cutoff", 20.0, 20000.0, 16000.0), pc("res", "Resonance", 0.0),
        from(ATTACK, 20.0), from(DECAY, 800.0), sustain(0.8), from(RELEASE, 500.0), VELOCITY,
    ]),
    kind("sampler", "Sampler", SAMPLE, "Plays recordings at any pitch. Give each its own notes for a kit or a real instrument.", &[
        pc("start", "Start", 0.0), pc("end", "End", 1.0),
        pick("loop", "Loop", OFF_ON, 0.0), pc("loopStart", "Loop from", 0.2), pc("loopEnd", "Loop to", 0.9),
        pick("reverse", "Reverse", OFF_ON, 0.0), pick("whole", "Play it whole", OFF_ON, 0.0), pick("fixed", "Keep pitch", OFF_ON, 0.0),
        set("tune", "Tune", Unit::Cents, -100.0, 100.0, 0.0), hz("cutoff", "Cutoff", 20.0, 20000.0, 20000.0), pc("res", "Resonance", 0.0),
        from(ATTACK, 0.5), from(DECAY, 1000.0), sustain(1.0), from(RELEASE, 60.0), VELOCITY,
    ]),
    kind("grains", "Granular synthesizer", SAMPLE, "Builds a held sound out of small pieces of a recording.", &[
        pc("position", "Position", 0.3), set("travel", "Travel", Unit::Percent, -2.0, 2.0, 0.2), pc("spray", "Spray", 0.08),
        ms("size", "Grain", 5.0, 500.0, 80.0), log(set("density", "Density", Unit::Hz, 2.0, 200.0, 40.0)),
        set("scatter", "Pitch scatter", Unit::Semitones, 0.0, 12.0, 0.0), pc("backwards", "Backwards", 0.0), pc("spread", "Spread", 0.6),
        hz("cutoff", "Cutoff", 20.0, 20000.0, 20000.0),
        from(ATTACK, 80.0), from(DECAY, 1000.0), sustain(1.0), from(RELEASE, 600.0), VELOCITY,
    ]),
    kind("tone", "Oscillator", SOURCE, "A plain wave, at the note or at a frequency you set.", &[
        pick("wave", "Wave", &["Sine", "Triangle", "Saw", "Square"], 0.0), pick("fixed", "Pitch", &["The note", "Set below"], 0.0),
        hz("freq", "Freq", 10.0, 20000.0, 1000.0), hz("to", "Glide to", 10.0, 20000.0, 1000.0), pick("glide", "Glide", &["Off", "With the decay", "Over the note"], 0.0),
        ATTACK, DECAY, sustain(1.0), from(RELEASE, 20.0), from(VELOCITY, 1.0),
    ]),
    kind("noise", "Noise", SOURCE, "White, pink, brown, blue or violet noise, cut to the range you want.", &[
        pick("colour", "Colour", &["White", "Pink", "Brown", "Blue", "Violet"], 1.0), pick("sides", "Sides", &["Together", "Apart"], 1.0),
        hz("low", "Low cut", 20.0, 20000.0, 20.0), hz("high", "High cut", 20.0, 20000.0, 20000.0), pc("res", "Resonance", 0.0),
        set("fAmount", "Envelope", Unit::Semitones, -72.0, 72.0, 0.0), log(set("fDecay", "F decay", Unit::Ms, 1.0, 20000.0, 200.0)),
        ATTACK, DECAY, sustain(1.0), from(RELEASE, 100.0), VELOCITY,
    ]),
];

pub fn kind_of(id: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.id == id)
}

impl Layer {
    pub fn new(kind: &str) -> Self {
        Self {
            kind: kind.into(),
            enabled: true,
            gain_db: 0.0,
            pan: 0.0,
            transpose: 0,
            low: 0,
            high: 127,
            values: BTreeMap::new(),
            zones: Vec::new(),
            preset: None,
        }
    }

    pub fn with(mut self, name: &str, value: f64) -> Self {
        self.values.insert(name.into(), value);
        self
    }

    /// A setting by its name. One that does not exist is a mistake in the program.
    pub fn get(&self, name: &str) -> f64 {
        self.values.get(name).copied().unwrap_or_else(|| {
            let all = kind_of(&self.kind).map_or(&[][..], |k| k.settings);
            let s = all.iter().find(|s| s.id == name);
            debug_assert!(s.is_some(), "{} has no setting {name}", self.kind);
            s.map_or(0.0, |s| s.default)
        })
    }
}

/// Whether an instrument plays recordings, so that it needs zones.
pub fn plays_files(kind: &str) -> bool {
    kind_of(kind).is_some_and(|k| k.group == SAMPLE)
}

impl Recipe {
    pub fn step_secs(&self) -> f64 {
        60.0 / self.bpm / self.pattern.per_beat.max(1) as f64
    }

    /// How long the notes play, repeats and all, in seconds. What rings on comes after.
    pub fn secs(&self) -> f64 {
        self.step_secs() * self.pattern.steps as f64 * self.pattern.repeats as f64
    }

    /// How long its notes sound laid end to end, seconds, as (worked out, heard): what it takes to play it.
    fn work(&self) -> (f64, f64) {
        let step = self.step_secs();
        let notes = &self.pattern.notes;
        let one = |l: &Layer| {
            let rings = (l.get("release") * 2.5e-3).min(30.0);
            let mine = notes.iter().filter(|n| (l.low..=l.high).contains(&n.pitch));
            mine.map(|n| n.length * step + rings).sum::<f64>()
        };
        let made = self.layers.iter().filter(|l| l.enabled).map(one).sum();
        (made, made * self.pattern.repeats as f64)
    }

    /// The recordings it plays.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.layers
            .iter()
            .flat_map(|l| &l.zones)
            .map(|z| z.media.as_str())
    }
}

/// Every number in range, or what is wrong.
pub fn check(r: &Recipe) -> Result<(), String> {
    let within = |v: f64, lo: f64, hi: f64| crate::validate::finite_in(v, lo, hi);
    let p = &r.pattern;
    if !crate::validate::text_ok(&r.name, crate::validate::MAX_NAME) {
        return Err("the name of a part is too long".into());
    }
    if !within(r.bpm, 1.0, 1000.0)
        || !(1..=MAX_STEPS).contains(&p.steps)
        || !(1..=16).contains(&p.per_beat)
        || !(1..=MAX_REPEATS).contains(&p.repeats)
        || !within(p.swing, 0.0, 0.75)
    {
        return Err("a pattern has a length, a grid or a swing out of range".into());
    }
    if r.secs() > MAX_SECS {
        return Err("a part can be 20 minutes long at most".into());
    }
    if p.notes.len() > MAX_NOTES {
        return Err(format!("a pattern holds at most {MAX_NOTES} notes"));
    }
    for n in &p.notes {
        if n.step >= p.steps
            || n.pitch > 127
            || !within(n.length, 0.05, MAX_STEPS as f64)
            || !within(n.velocity, 0.0, 1.0)
        {
            return Err("a note is out of range".into());
        }
    }
    if r.layers.is_empty() || r.layers.len() > MAX_LAYERS {
        return Err(format!("a part has one to {MAX_LAYERS} sounds"));
    }
    for l in &r.layers {
        let k = kind_of(&l.kind).ok_or_else(|| format!("there is no instrument {}", l.kind))?;
        if !within(l.gain_db, -60.0, 24.0)
            || !within(l.pan, -1.0, 1.0)
            || !(-48..=48).contains(&l.transpose)
            || l.high > 127
            || l.low > l.high
        {
            return Err(format!("{}: level, pan or pitch is out of range", k.name));
        }
        for (name, v) in &l.values {
            let s = (k.settings.iter().find(|s| s.id == name))
                .ok_or_else(|| format!("{} has no setting {name}", k.name))?;
            let whole = s.choices.is_empty() || v.fract() == 0.0;
            if !within(*v, s.min, s.max) || !whole {
                return Err(format!("{}: {} is out of range", k.name, s.name));
            }
        }
        if l.zones.len() > MAX_ZONES || (!l.zones.is_empty() && !plays_files(&l.kind)) {
            return Err(format!("{} cannot play that many recordings", k.name));
        }
        for z in &l.zones {
            if z.root > 127
                || z.high > 127
                || z.low > z.high
                || !within(z.soft, 0.0, 1.0)
                || !within(z.loud, 0.0, 1.0)
                || z.soft > z.loud
                || !within(z.gain_db, -60.0, 24.0)
            {
                return Err(format!("{}: a recording has bad limits", k.name));
            }
        }
    }
    let (made, heard) = r.work();
    if made > MAX_MADE || heard > MAX_HEARD {
        return Err("that is more notes at once than a part can hold. Shorten them, or spread them over several parts".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sound() {
        for (i, k) in KINDS.iter().enumerate() {
            assert!(KINDS[..i].iter().all(|o| o.id != k.id), "{} twice", k.id);
            for (j, s) in k.settings.iter().enumerate() {
                let at = format!("{}.{}", k.id, s.id);
                assert!(k.settings[..j].iter().all(|o| o.id != s.id), "{at} twice");
                assert!(
                    s.min < s.max && s.default >= s.min && s.default <= s.max,
                    "{at}"
                );
                assert!(!s.log || s.min > 0.0, "{at} cannot move by ratio");
            }
        }
    }

    /// `VYOM_WRITE=1` writes the file anew after the table has changed.
    #[test]
    fn the_interface_has_the_same_table() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../frontend/src/lib/instruments.json"
        );
        let now = serde_json::to_string_pretty(KINDS).unwrap() + "\n";
        if std::env::var("VYOM_WRITE").is_ok_and(|v| v == "1") {
            std::fs::write(path, &now).unwrap();
        }
        let file = std::fs::read_to_string(path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            file == now,
            "instruments.json is behind the table: run this test with VYOM_WRITE=1"
        );
    }

    #[test]
    fn a_recipe_is_checked() {
        let good = Recipe {
            name: "Part".into(),
            bpm: 120.0,
            pattern: Pattern {
                steps: 16,
                per_beat: 4,
                repeats: 2,
                swing: 0.1,
                notes: vec![Note {
                    step: 0,
                    length: 1.0,
                    pitch: 60,
                    velocity: 0.8,
                }],
            },
            layers: vec![Layer::new("analog").with("cutoff", 800.0)],
        };
        check(&good).unwrap();
        assert_eq!(good.secs(), 4.0);
        assert_eq!(good.layers[0].get("cutoff"), 800.0);
        assert_eq!(good.layers[0].get("attack"), 4.0);
        let bad: [fn(&mut Recipe); 10] = [
            |r| r.bpm = f64::NAN,
            |r| r.pattern.steps = 0,
            |r| r.pattern.notes[0].step = 16,
            |r| r.pattern.notes[0].pitch = 128,
            |r| r.pattern.notes[0].velocity = 1.5,
            |r| r.layers.clear(),
            |r| r.layers[0].kind = "organ".into(),
            |r| *r.layers[0].values.get_mut("cutoff").unwrap() = 5.0,
            |r| {
                r.bpm = 1.0;
                r.pattern.repeats = 256;
            },
            // every step full of notes on every sound: a file made to keep the processor busy for hours
            |r| {
                r.bpm = 20.0;
                r.pattern.steps = 64;
                r.pattern.repeats = 8;
                let n = r.pattern.notes[0];
                r.pattern.notes = (0..64 * 30)
                    .map(|i| Note {
                        step: i % 64,
                        length: 64.0 - (i % 64) as f64,
                        pitch: (30 + i / 64) as u8,
                        ..n
                    })
                    .collect();
                r.layers = vec![r.layers[0].clone(); 8];
            },
        ];
        for (i, spoil) in bad.iter().enumerate() {
            let mut r = good.clone();
            spoil(&mut r);
            assert!(check(&r).is_err(), "case {i}");
        }
    }
}
