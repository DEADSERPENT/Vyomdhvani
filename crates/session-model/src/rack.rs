//! The effects rack of a channel strip (M4): a list of effects between the compressor and the delay, in any order.
//!
//! [`KINDS`] is the one description of every effect: its name, its settings, their ranges and what they start at. Validation,
//! automation, the engine and the interface all read it, so an effect is added in one place. The interface has it as
//! `frontend/src/lib/effects.json`; a test keeps that file the same as this table.
//!
//! A setting is stored by name and only where it differs from its default, so a session stays readable and a later version can add
//! settings to an effect without changing how older work sounds.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_INSERTS: usize = 16;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Insert {
    /// Unique in its strip; automation finds the effect by it, wherever it is moved.
    pub id: String,
    pub kind: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, f64>,
    /// The channel the effect listens to in place of its own signal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The media an effect plays through: the impulse response of a convolution reverb.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    /// The preset the settings came from: a name to show, with no part in the sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

fn yes() -> bool {
    true
}

/// One setting of an effect.
#[derive(Serialize, Clone, Copy, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub id: &'static str,
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    /// Moves by ratio and not by amount.
    pub log: bool,
    pub unit: Unit,
    /// The names of the values 0, 1, 2 and so on, when it is a choice.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub choices: &'static [&'static str],
    /// It can be automated. Choices and settings that change the delay of the effect cannot.
    pub moves: bool,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Unit {
    Db,
    Hz,
    Ms,
    Secs,
    Percent,
    Ratio,
    Semitones,
    Cents,
    Number,
}

#[derive(Serialize, Clone, Copy, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Kind {
    pub id: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    pub about: &'static str,
    /// It can listen to another channel.
    pub keyed: bool,
    /// It plays through a file.
    pub file: bool,
    pub settings: &'static [Setting],
}

pub(crate) const fn set(
    id: &'static str,
    name: &'static str,
    unit: Unit,
    min: f64,
    max: f64,
    default: f64,
) -> Setting {
    Setting {
        id,
        name,
        min,
        max,
        default,
        log: false,
        unit,
        choices: &[],
        moves: true,
    }
}

pub(crate) const fn log(s: Setting) -> Setting {
    Setting { log: true, ..s }
}

const fn fixed(s: Setting) -> Setting {
    Setting { moves: false, ..s }
}

pub(crate) const fn pick(
    id: &'static str,
    name: &'static str,
    choices: &'static [&'static str],
    default: f64,
) -> Setting {
    Setting {
        choices,
        moves: false,
        ..set(
            id,
            name,
            Unit::Number,
            0.0,
            (choices.len() - 1) as f64,
            default,
        )
    }
}

pub(crate) const fn db(
    id: &'static str,
    name: &'static str,
    min: f64,
    max: f64,
    default: f64,
) -> Setting {
    set(id, name, Unit::Db, min, max, default)
}
pub(crate) const fn hz(
    id: &'static str,
    name: &'static str,
    min: f64,
    max: f64,
    default: f64,
) -> Setting {
    log(set(id, name, Unit::Hz, min, max, default))
}
pub(crate) const fn ms(
    id: &'static str,
    name: &'static str,
    min: f64,
    max: f64,
    default: f64,
) -> Setting {
    log(set(id, name, Unit::Ms, min, max, default))
}
pub(crate) const fn pc(id: &'static str, name: &'static str, default: f64) -> Setting {
    set(id, name, Unit::Percent, 0.0, 1.0, default)
}
const fn q(id: &'static str, name: &'static str, default: f64) -> Setting {
    log(set(id, name, Unit::Number, 0.1, 18.0, default))
}

pub(crate) const OFF_ON: &[&str] = &["Off", "On"];
const MIX: Setting = pc("mix", "Mix", 1.0);
const OUTPUT: Setting = db("output", "Output", -24.0, 24.0, 0.0);

pub(crate) const fn kind(
    id: &'static str,
    name: &'static str,
    group: &'static str,
    about: &'static str,
    settings: &'static [Setting],
) -> Kind {
    Kind {
        id,
        name,
        group,
        about,
        keyed: false,
        file: false,
        settings,
    }
}

const fn keyed(k: Kind) -> Kind {
    Kind { keyed: true, ..k }
}

const EQ: &str = "EQ and filters";
const DYN: &str = "Dynamics";
const SPACE: &str = "Reverb and delay";
const MOD: &str = "Modulation";
const DRIVE: &str = "Distortion";
const PITCH: &str = "Pitch and time";
const REPAIR: &str = "Repair";

/// Every effect. The engine reads the settings by their place in this list, so a new one goes at the end of its effect.
#[rustfmt::skip]
pub const KINDS: &[Kind] = &[
    kind("graphicEq", "Graphic EQ", EQ, "Ten bands an octave apart, each with its own level.", &[
        db("b1", "31 Hz", -12.0, 12.0, 0.0), db("b2", "63 Hz", -12.0, 12.0, 0.0), db("b3", "125 Hz", -12.0, 12.0, 0.0),
        db("b4", "250 Hz", -12.0, 12.0, 0.0), db("b5", "500 Hz", -12.0, 12.0, 0.0), db("b6", "1 kHz", -12.0, 12.0, 0.0),
        db("b7", "2 kHz", -12.0, 12.0, 0.0), db("b8", "4 kHz", -12.0, 12.0, 0.0), db("b9", "8 kHz", -12.0, 12.0, 0.0),
        db("b10", "16 kHz", -12.0, 12.0, 0.0), OUTPUT,
    ]),
    keyed(kind("dynamicEq", "Dynamic EQ", EQ, "Four bands that move only while the sound in them passes a threshold.", &[
        hz("f1", "Freq 1", 20.0, 20000.0, 120.0), q("q1", "Q 1", 1.0), db("t1", "Threshold 1", -60.0, 0.0, -24.0), db("r1", "Range 1", -18.0, 18.0, 0.0),
        hz("f2", "Freq 2", 20.0, 20000.0, 500.0), q("q2", "Q 2", 1.0), db("t2", "Threshold 2", -60.0, 0.0, -24.0), db("r2", "Range 2", -18.0, 18.0, 0.0),
        hz("f3", "Freq 3", 20.0, 20000.0, 2500.0), q("q3", "Q 3", 1.0), db("t3", "Threshold 3", -60.0, 0.0, -24.0), db("r3", "Range 3", -18.0, 18.0, 0.0),
        hz("f4", "Freq 4", 20.0, 20000.0, 8000.0), q("q4", "Q 4", 1.0), db("t4", "Threshold 4", -60.0, 0.0, -24.0), db("r4", "Range 4", -18.0, 18.0, 0.0),
        ms("attack", "Attack", 0.5, 200.0, 10.0), ms("release", "Release", 5.0, 2000.0, 120.0),
    ])),
    kind("linearEq", "Linear-phase EQ", EQ, "Five bands that change level and leave the phase alone.", &[
        fixed(hz("cut", "Low cut", 10.0, 1000.0, 10.0)),
        fixed(hz("f1", "Low freq", 20.0, 20000.0, 100.0)), fixed(db("g1", "Low gain", -18.0, 18.0, 0.0)),
        fixed(hz("f2", "Low mid freq", 20.0, 20000.0, 400.0)), fixed(db("g2", "Low mid gain", -18.0, 18.0, 0.0)), fixed(q("q2", "Low mid Q", 1.0)),
        fixed(hz("f3", "Mid freq", 20.0, 20000.0, 1200.0)), fixed(db("g3", "Mid gain", -18.0, 18.0, 0.0)), fixed(q("q3", "Mid Q", 1.0)),
        fixed(hz("f4", "High mid freq", 20.0, 20000.0, 3500.0)), fixed(db("g4", "High mid gain", -18.0, 18.0, 0.0)), fixed(q("q4", "High mid Q", 1.0)),
        fixed(hz("f5", "High freq", 20.0, 20000.0, 9000.0)), fixed(db("g5", "High gain", -18.0, 18.0, 0.0)),
    ]),
    kind("curveEq", "Curve EQ", EQ, "A level for every third of an octave, with the phase left alone. Matching a reference draws it.", &[
        fixed(db("b1", "20 Hz", -18.0, 18.0, 0.0)), fixed(db("b2", "25 Hz", -18.0, 18.0, 0.0)), fixed(db("b3", "32 Hz", -18.0, 18.0, 0.0)), fixed(db("b4", "40 Hz", -18.0, 18.0, 0.0)),
        fixed(db("b5", "50 Hz", -18.0, 18.0, 0.0)), fixed(db("b6", "63 Hz", -18.0, 18.0, 0.0)), fixed(db("b7", "80 Hz", -18.0, 18.0, 0.0)), fixed(db("b8", "100 Hz", -18.0, 18.0, 0.0)),
        fixed(db("b9", "125 Hz", -18.0, 18.0, 0.0)), fixed(db("b10", "160 Hz", -18.0, 18.0, 0.0)), fixed(db("b11", "200 Hz", -18.0, 18.0, 0.0)), fixed(db("b12", "250 Hz", -18.0, 18.0, 0.0)),
        fixed(db("b13", "315 Hz", -18.0, 18.0, 0.0)), fixed(db("b14", "400 Hz", -18.0, 18.0, 0.0)), fixed(db("b15", "500 Hz", -18.0, 18.0, 0.0)), fixed(db("b16", "630 Hz", -18.0, 18.0, 0.0)),
        fixed(db("b17", "800 Hz", -18.0, 18.0, 0.0)), fixed(db("b18", "1 kHz", -18.0, 18.0, 0.0)), fixed(db("b19", "1.25 kHz", -18.0, 18.0, 0.0)), fixed(db("b20", "1.6 kHz", -18.0, 18.0, 0.0)),
        fixed(db("b21", "2 kHz", -18.0, 18.0, 0.0)), fixed(db("b22", "2.5 kHz", -18.0, 18.0, 0.0)), fixed(db("b23", "3.15 kHz", -18.0, 18.0, 0.0)), fixed(db("b24", "4 kHz", -18.0, 18.0, 0.0)),
        fixed(db("b25", "5 kHz", -18.0, 18.0, 0.0)), fixed(db("b26", "6.3 kHz", -18.0, 18.0, 0.0)), fixed(db("b27", "8 kHz", -18.0, 18.0, 0.0)), fixed(db("b28", "10 kHz", -18.0, 18.0, 0.0)),
        fixed(db("b29", "12.5 kHz", -18.0, 18.0, 0.0)), fixed(db("b30", "16 kHz", -18.0, 18.0, 0.0)), fixed(db("b31", "20 kHz", -18.0, 18.0, 0.0)),
        fixed(pc("amount", "Amount", 1.0)),
    ]),
    kind("sidesEq", "Two-sided EQ", EQ, "A curve for each side: left and right, or mid and side.", &[
        pick("mode", "Sides", &["Mid / Side", "Left / Right"], 0.0),
        hz("af1", "A low freq", 20.0, 20000.0, 120.0), db("ag1", "A low gain", -18.0, 18.0, 0.0),
        hz("af2", "A mid freq", 20.0, 20000.0, 1000.0), db("ag2", "A mid gain", -18.0, 18.0, 0.0), q("aq2", "A mid Q", 1.0),
        hz("af3", "A high freq", 20.0, 20000.0, 8000.0), db("ag3", "A high gain", -18.0, 18.0, 0.0),
        hz("bf1", "B low freq", 20.0, 20000.0, 120.0), db("bg1", "B low gain", -18.0, 18.0, 0.0),
        hz("bf2", "B mid freq", 20.0, 20000.0, 1000.0), db("bg2", "B mid gain", -18.0, 18.0, 0.0), q("bq2", "B mid Q", 1.0),
        hz("bf3", "B high freq", 20.0, 20000.0, 8000.0), db("bg3", "B high gain", -18.0, 18.0, 0.0),
    ]),
    kind("filter", "Filter", EQ, "Low-pass, high-pass, band-pass or notch, with resonance.", &[
        pick("type", "Type", &["Low-pass", "High-pass", "Band-pass", "Notch"], 0.0),
        pick("slope", "Slope", &["12 dB", "24 dB"], 0.0),
        hz("freq", "Freq", 20.0, 20000.0, 1000.0), pc("res", "Resonance", 0.0), MIX,
    ]),
    kind("comb", "Comb filter", EQ, "A short tuned echo that makes a sound ring at a note.", &[
        hz("freq", "Note", 20.0, 5000.0, 220.0), set("feedback", "Feedback", Unit::Percent, -0.98, 0.98, 0.7), pc("damping", "Damping", 0.2), pc("mix", "Mix", 0.5),
    ]),
    kind("formant", "Formant filter", EQ, "The vowels of a voice, and everything between them.", &[
        set("vowel", "Vowel", Unit::Number, 0.0, 4.0, 0.0), set("shift", "Shift", Unit::Semitones, -12.0, 12.0, 0.0), pc("sharp", "Sharpness", 0.5), MIX,
    ]),

    keyed(kind("dynamics", "Compressor / Expander", DYN, "Turns down or up, above or below the threshold, with look-ahead and a filtered key.", &[
        pick("mode", "Mode", &["Compress", "Expand down", "Compress up", "Expand up"], 0.0),
        db("threshold", "Threshold", -80.0, 0.0, -24.0), log(set("ratio", "Ratio", Unit::Ratio, 1.0, 20.0, 3.0)),
        db("range", "Range", 0.0, 60.0, 24.0), db("knee", "Knee", 0.0, 24.0, 6.0),
        ms("attack", "Attack", 0.05, 200.0, 5.0), ms("release", "Release", 5.0, 4000.0, 120.0),
        fixed(set("ahead", "Look-ahead", Unit::Ms, 0.0, 20.0, 0.0)),
        set("link", "Stereo link", Unit::Percent, 0.0, 1.0, 1.0),
        hz("keyLow", "Key low cut", 20.0, 2000.0, 20.0), hz("keyHigh", "Key high cut", 200.0, 20000.0, 20000.0),
        pick("listen", "Hear the key", OFF_ON, 0.0),
        db("makeup", "Makeup", -24.0, 24.0, 0.0), MIX,
    ])),
    kind("multiband", "Multiband compressor", DYN, "Four bands, each with a compressor of its own.", &[
        hz("x1", "Split 1", 30.0, 500.0, 120.0), hz("x2", "Split 2", 200.0, 4000.0, 800.0), hz("x3", "Split 3", 1500.0, 16000.0, 5000.0),
        db("t1", "Low threshold", -60.0, 0.0, -20.0), log(set("r1", "Low ratio", Unit::Ratio, 1.0, 20.0, 2.0)), db("g1", "Low gain", -18.0, 18.0, 0.0),
        db("t2", "Low mid threshold", -60.0, 0.0, -20.0), log(set("r2", "Low mid ratio", Unit::Ratio, 1.0, 20.0, 2.0)), db("g2", "Low mid gain", -18.0, 18.0, 0.0),
        db("t3", "High mid threshold", -60.0, 0.0, -20.0), log(set("r3", "High mid ratio", Unit::Ratio, 1.0, 20.0, 2.0)), db("g3", "High mid gain", -18.0, 18.0, 0.0),
        db("t4", "High threshold", -60.0, 0.0, -20.0), log(set("r4", "High ratio", Unit::Ratio, 1.0, 20.0, 2.0)), db("g4", "High gain", -18.0, 18.0, 0.0),
        ms("attack", "Attack", 0.1, 200.0, 15.0), ms("release", "Release", 5.0, 4000.0, 150.0),
    ]),
    kind("deEsser", "De-esser", DYN, "Turns down sharp S and T sounds and nothing else.", &[
        hz("freq", "Freq", 2000.0, 16000.0, 6000.0), db("threshold", "Threshold", -60.0, 0.0, -30.0), db("range", "Range", 0.0, 24.0, 8.0),
        pick("listen", "Hear the S", OFF_ON, 0.0),
    ]),
    kind("transient", "Transient designer", DYN, "More or less of the hit, and more or less of what rings after it.", &[
        db("attack", "Attack", -15.0, 15.0, 0.0), db("sustain", "Sustain", -24.0, 24.0, 0.0), OUTPUT,
    ]),
    kind("clipper", "Clipper", DYN, "Cuts peaks off at the ceiling, hard or rounded.", &[
        db("drive", "Drive", 0.0, 24.0, 0.0), db("ceiling", "Ceiling", -24.0, 0.0, -1.0), pc("soft", "Softness", 0.0),
    ]),
    kind("maximizer", "Loudness maximizer", DYN, "Makes a mix louder and keeps its true peaks under the ceiling.", &[
        db("gain", "Loudness", 0.0, 24.0, 0.0), db("ceiling", "Ceiling", -12.0, 0.0, -1.0), ms("release", "Release", 5.0, 1000.0, 80.0),
    ]),
    kind("autoGain", "Automatic gain", DYN, "Holds a level that wanders: quiet parts come up and loud parts go down.", &[
        db("target", "Target", -40.0, -6.0, -18.0), db("most", "Most", 0.0, 24.0, 12.0), log(set("speed", "Speed", Unit::Secs, 0.1, 10.0, 1.5)), db("floor", "Ignore below", -80.0, -20.0, -50.0),
    ]),

    kind("space", "Plate, spring or chamber", SPACE, "Three reverbs built like the real ones.", &[
        pick("type", "Type", &["Chamber", "Plate", "Spring"], 1.0),
        log(set("decay", "Decay", Unit::Secs, 0.2, 12.0, 2.0)), pc("damping", "Damping", 0.4),
        set("predelay", "Pre-delay", Unit::Ms, 0.0, 200.0, 10.0), hz("lowCut", "Low cut", 20.0, 1000.0, 120.0), pc("mix", "Mix", 0.25),
    ]),
    Kind { file: true, ..kind("convolution", "Convolution reverb", SPACE, "The sound of a real place or device, from a recording of its response.", &[
        fixed(set("predelay", "Pre-delay", Unit::Ms, 0.0, 200.0, 0.0)), fixed(pc("length", "Length", 1.0)), db("level", "Level", -24.0, 24.0, 0.0), pc("mix", "Mix", 0.3),
    ]) },
    kind("multitap", "Multitap delay", SPACE, "Four echoes, each with its own time, level and place.", &[
        ms("t1", "Time 1", 1.0, 2000.0, 125.0), pc("l1", "Level 1", 0.8), set("p1", "Pan 1", Unit::Number, -1.0, 1.0, -0.6),
        ms("t2", "Time 2", 1.0, 2000.0, 250.0), pc("l2", "Level 2", 0.6), set("p2", "Pan 2", Unit::Number, -1.0, 1.0, 0.6),
        ms("t3", "Time 3", 1.0, 2000.0, 375.0), pc("l3", "Level 3", 0.45), set("p3", "Pan 3", Unit::Number, -1.0, 1.0, -0.3),
        ms("t4", "Time 4", 1.0, 2000.0, 500.0), pc("l4", "Level 4", 0.3), set("p4", "Pan 4", Unit::Number, -1.0, 1.0, 0.3),
        set("feedback", "Feedback", Unit::Percent, 0.0, 0.9, 0.0), pc("mix", "Mix", 0.35),
    ]),
    kind("tapeDelay", "Tape delay", SPACE, "Echoes that darken, saturate and drift. Short times with no feedback give a slapback.", &[
        ms("time", "Time", 20.0, 1500.0, 110.0), set("feedback", "Feedback", Unit::Percent, 0.0, 1.0, 0.0), pc("wear", "Wear", 0.4), pc("drift", "Drift", 0.2), pc("drive", "Drive", 0.3), pc("mix", "Mix", 0.35),
    ]),

    kind("vibrato", "Vibrato", MOD, "Pitch that sways up and down.", &[
        log(set("rate", "Rate", Unit::Hz, 0.5, 14.0, 5.0)), set("depth", "Depth", Unit::Cents, 0.0, 100.0, 25.0),
    ]),
    kind("tremolo", "Tremolo", MOD, "Level that sways, in both sides together or from side to side.", &[
        log(set("rate", "Rate", Unit::Hz, 0.1, 20.0, 5.0)), pc("depth", "Depth", 0.5), pc("square", "Shape", 0.0), pc("spread", "Side to side", 0.0),
    ]),
    kind("ringMod", "Ring modulator", MOD, "Multiplies the sound by a tone: bells and robots.", &[
        hz("freq", "Freq", 1.0, 8000.0, 440.0), pc("mix", "Mix", 0.5),
    ]),
    kind("freqShift", "Frequency shifter", MOD, "Moves every frequency by the same amount.", &[
        set("shift", "Shift", Unit::Hz, -2000.0, 2000.0, 20.0), pc("mix", "Mix", 1.0),
    ]),
    keyed(kind("vocoder", "Vocoder", MOD, "The words of this channel spoken by a synthesizer, or by the channel chosen as its key.", &[
        hz("note", "Note", 40.0, 880.0, 110.0), pc("noise", "Breath", 0.2), ms("speed", "Response", 2.0, 200.0, 15.0), set("shift", "Shift", Unit::Semitones, -12.0, 12.0, 0.0), db("level", "Level", -24.0, 24.0, 0.0), MIX,
    ])),

    kind("drive", "Drive", DRIVE, "Overdrive, fuzz and a curve you shape yourself.", &[
        pick("type", "Type", &["Overdrive", "Fuzz", "Waveshaper"], 0.0),
        db("drive", "Drive", 0.0, 48.0, 12.0), hz("tone", "Tone", 500.0, 20000.0, 8000.0),
        set("c1", "Curve at 25%", Unit::Percent, -1.0, 1.0, 0.25), set("c2", "Curve at 50%", Unit::Percent, -1.0, 1.0, 0.5), set("c3", "Curve at 75%", Unit::Percent, -1.0, 1.0, 0.75), set("c4", "Curve at 100%", Unit::Percent, -1.0, 1.0, 1.0),
        db("output", "Output", -36.0, 12.0, -6.0), MIX,
    ]),
    kind("crusher", "Bitcrusher", DRIVE, "Fewer bits and fewer samples, like early digital machines.", &[
        set("bits", "Bits", Unit::Number, 1.0, 16.0, 8.0), hz("rate", "Rate", 200.0, 48000.0, 12000.0), MIX,
    ]),
    kind("exciter", "Exciter", DRIVE, "New harmonics above a frequency, for air and presence.", &[
        hz("freq", "Freq", 1000.0, 12000.0, 4000.0), pc("amount", "Amount", 0.3), pc("even", "Warmth", 0.5),
    ]),

    kind("pitch", "Pitch shifter", PITCH, "Moves the pitch and keeps the time.", &[
        set("shift", "Pitch", Unit::Semitones, -24.0, 24.0, 0.0), set("fine", "Fine", Unit::Cents, -100.0, 100.0, 0.0), MIX,
    ]),
    kind("harmonizer", "Harmonizer", PITCH, "Up to three voices beside the original.", &[
        set("s1", "Voice 1", Unit::Semitones, -24.0, 24.0, 4.0), pc("l1", "Level 1", 0.6), set("p1", "Pan 1", Unit::Number, -1.0, 1.0, -0.5),
        set("s2", "Voice 2", Unit::Semitones, -24.0, 24.0, 7.0), pc("l2", "Level 2", 0.6), set("p2", "Pan 2", Unit::Number, -1.0, 1.0, 0.5),
        set("s3", "Voice 3", Unit::Semitones, -24.0, 24.0, 12.0), pc("l3", "Level 3", 0.0), set("p3", "Pan 3", Unit::Number, -1.0, 1.0, 0.0),
        pc("dry", "Original", 1.0),
    ]),
    kind("octaver", "Octave generator", PITCH, "One and two octaves below, and one above.", &[
        pc("down1", "Octave down", 0.5), pc("down2", "Two down", 0.0), pc("up", "Octave up", 0.0), pc("dry", "Original", 1.0),
    ]),
    kind("granular", "Granular", PITCH, "Cuts the sound into grains and scatters them in time and pitch.", &[
        ms("size", "Grain", 10.0, 500.0, 90.0), log(set("density", "Density", Unit::Number, 1.0, 16.0, 4.0)), ms("reach", "Reach back", 10.0, 2000.0, 300.0), pc("scatter", "Scatter", 0.3),
        set("pitch", "Pitch", Unit::Semitones, -24.0, 24.0, 0.0), pc("reverse", "Reverse", 0.0), pc("spread", "Spread", 0.5), pc("mix", "Mix", 0.5),
    ]),

    kind("denoise", "Noise reduction", REPAIR, "Finds the steady noise under a recording and takes it away.", &[
        db("amount", "Reduction", 0.0, 40.0, 12.0), db("sense", "Sensitivity", -12.0, 12.0, 0.0), pick("listen", "Hear the noise", OFF_ON, 0.0),
    ]),
    kind("declick", "De-click", REPAIR, "Removes clicks and pops and mends the gap.", &[
        pc("sense", "Sensitivity", 0.5), pick("listen", "Hear the clicks", OFF_ON, 0.0),
    ]),
    kind("decrackle", "De-crackle", REPAIR, "Smooths dense small crackle, as on an old record.", &[
        pc("amount", "Amount", 0.5), pick("listen", "Hear the crackle", OFF_ON, 0.0),
    ]),
    kind("declip", "De-clip", REPAIR, "Rebuilds peaks that were cut off when the sound was recorded.", &[
        fixed(db("level", "Clipped at", -24.0, 0.0, -0.5)), OUTPUT,
    ]),
];

pub fn kind_of(id: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.id == id)
}

impl Insert {
    pub fn new(id: &str, kind: &str) -> Self {
        Self {
            id: id.into(),
            kind: kind.into(),
            enabled: true,
            values: BTreeMap::new(),
            key: None,
            media: None,
            preset: None,
        }
    }

    pub fn with(mut self, name: &str, value: f64) -> Self {
        self.values.insert(name.into(), value);
        self
    }

    /// Its settings in the order of its description.
    pub fn numbers(&self) -> Vec<f64> {
        kind_of(&self.kind).map_or_else(Vec::new, |k| {
            k.settings
                .iter()
                .map(|s| self.values.get(s.id).copied().unwrap_or(s.default))
                .collect()
        })
    }
}

/// The name of the lane that moves a setting of an effect.
pub fn lane(insert: &str, setting: &str) -> String {
    format!("rack.{insert}.{setting}")
}

/// The effect and the setting a lane moves: their places in the rack and in the description.
pub fn find(rack: &[Insert], param: &str) -> Option<(usize, usize, &'static Setting)> {
    let (insert, setting) = param.strip_prefix("rack.")?.split_once('.')?;
    let i = rack.iter().position(|x| x.id == insert)?;
    let settings = kind_of(&rack[i].kind)?.settings;
    let k = settings.iter().position(|s| s.id == setting && s.moves)?;
    Some((i, k, &settings[k]))
}

/// Every effect known, every number in range, or what is wrong.
pub fn check(rack: &[Insert]) -> Result<(), String> {
    if rack.len() > MAX_INSERTS {
        return Err(format!("a channel holds at most {MAX_INSERTS} effects"));
    }
    for (i, x) in rack.iter().enumerate() {
        // a dot would make the name of its lanes ambiguous
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
        if x.id.is_empty() || x.id.len() > 32 || !x.id.chars().all(plain) {
            return Err("an effect has a bad id".into());
        }
        if rack[..i].iter().any(|y| y.id == x.id) {
            return Err(format!("two effects have the id {}", x.id));
        }
        let k = kind_of(&x.kind).ok_or_else(|| format!("there is no effect {}", x.kind))?;
        if x.key.is_some() && !k.keyed {
            return Err(format!("{} does not take a key", k.name));
        }
        if x.media.is_some() && !k.file {
            return Err(format!("{} does not take a file", k.name));
        }
        for (name, v) in &x.values {
            let s = k
                .settings
                .iter()
                .find(|s| s.id == name)
                .ok_or_else(|| format!("{} has no setting {name}", k.name))?;
            let whole = s.choices.is_empty() || v.fract() == 0.0;
            if !v.is_finite() || *v < s.min || *v > s.max || !whole {
                return Err(format!("{}: {} is out of range", k.name, s.name));
            }
        }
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
                assert!(
                    s.choices.is_empty() || (!s.moves && s.max as usize == s.choices.len() - 1),
                    "{at}"
                );
            }
            check(&[Insert::new("e-1", k.id)]).unwrap();
        }
    }

    /// `VYOM_WRITE=1` writes the file anew after the table has changed.
    #[test]
    fn the_interface_has_the_same_table() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../frontend/src/lib/effects.json"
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
            "effects.json is behind the table: run this test with VYOM_WRITE=1"
        );
    }

    #[test]
    fn a_rack_is_checked_and_its_lanes_are_found() {
        let rack = [
            Insert::new("e-1", "filter").with("freq", 500.0),
            Insert::new("e-2", "pitch"),
        ];
        check(&rack).unwrap();
        assert_eq!(rack[0].numbers(), [0.0, 0.0, 500.0, 0.0, 1.0]);
        let (i, k, s) = find(&rack, &lane("e-2", "fine")).unwrap();
        assert_eq!((i, k, s.max), (1, 1, 100.0));
        assert!(
            find(&rack, "rack.e-1.type").is_none(),
            "a choice does not move"
        );
        assert!(find(&rack, "rack.e-9.freq").is_none());
        for bad in [
            Insert::new("e-1", "nothing"),
            Insert::new("e.1", "filter"),
            Insert::new("e-1", "filter").with("freq", 5.0),
            Insert::new("e-1", "filter").with("freq", f64::NAN),
            Insert::new("e-1", "filter").with("type", 0.5),
            Insert::new("e-1", "filter").with("size", 1.0),
            Insert {
                key: Some("t-1".into()),
                ..Insert::new("e-1", "filter")
            },
            Insert {
                media: Some("m-1".into()),
                ..Insert::new("e-1", "filter")
            },
        ] {
            assert!(check(std::slice::from_ref(&bad)).is_err(), "{bad:?}");
        }
        assert!(check(&[rack[0].clone(), rack[0].clone()]).is_err());
    }
}
