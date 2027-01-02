//! What can be automated (M4, SYS-08): the names of the parameters a lane can control, their ranges, and how a lane is read.
//!
//! A channel has `gain`, `pan` and `mute`; a send has `send.<bus>`, its level; everything in the channel strip is `fx.` and a name
//! from [`PARAMS`]; a setting of an effect in its rack is `rack.<effect>.<setting>`. Switches of sections and settings that would jump (the pre-delay of a reverb) are not automated: the level or
//! the mix of a section does that without a click.

use crate::{Curve, Point, Session, Strip};

/// A number in the channel strip that a lane can move.
pub struct Param {
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    /// Moves by ratio and not by amount: a sweep takes as long for each octave.
    pub log: bool,
    pub of: fn(&mut Strip) -> &mut f64,
}

const fn lin(name: &'static str, min: f64, max: f64, of: fn(&mut Strip) -> &mut f64) -> Param {
    Param {
        name,
        min,
        max,
        log: false,
        of,
    }
}

const fn log(name: &'static str, min: f64, max: f64, of: fn(&mut Strip) -> &mut f64) -> Param {
    Param {
        name,
        min,
        max,
        log: true,
        of,
    }
}

pub const INPUT: &str = "fx.input";
pub const BALANCE: &str = "fx.balance";

/// The ranges are those `strip::check` allows. The interface has the same list in `frontend/src/lib/automation.ts`; a test there
/// compares the two.
pub const PARAMS: &[Param] = &[
    lin(INPUT, -60.0, 24.0, |s| &mut s.input_gain_db),
    lin(BALANCE, -1.0, 1.0, |s| &mut s.balance),
    lin("fx.gate.threshold", -90.0, 0.0, |s| {
        &mut s.gate.threshold_db
    }),
    lin("fx.gate.range", -90.0, 0.0, |s| &mut s.gate.range_db),
    log("fx.gate.attack", 0.05, 100.0, |s| &mut s.gate.attack_ms),
    lin("fx.gate.hold", 0.0, 2000.0, |s| &mut s.gate.hold_ms),
    log("fx.gate.release", 5.0, 4000.0, |s| &mut s.gate.release_ms),
    log("fx.eq.lowCut", 20.0, 1000.0, |s| &mut s.eq.low_cut_hz),
    log("fx.eq.1.freq", 20.0, 20000.0, |s| &mut s.eq.bands[0].freq),
    lin("fx.eq.1.gain", -24.0, 24.0, |s| &mut s.eq.bands[0].gain_db),
    log("fx.eq.1.q", 0.1, 18.0, |s| &mut s.eq.bands[0].q),
    log("fx.eq.2.freq", 20.0, 20000.0, |s| &mut s.eq.bands[1].freq),
    lin("fx.eq.2.gain", -24.0, 24.0, |s| &mut s.eq.bands[1].gain_db),
    log("fx.eq.2.q", 0.1, 18.0, |s| &mut s.eq.bands[1].q),
    log("fx.eq.3.freq", 20.0, 20000.0, |s| &mut s.eq.bands[2].freq),
    lin("fx.eq.3.gain", -24.0, 24.0, |s| &mut s.eq.bands[2].gain_db),
    log("fx.eq.3.q", 0.1, 18.0, |s| &mut s.eq.bands[2].q),
    log("fx.eq.4.freq", 20.0, 20000.0, |s| &mut s.eq.bands[3].freq),
    lin("fx.eq.4.gain", -24.0, 24.0, |s| &mut s.eq.bands[3].gain_db),
    log("fx.eq.4.q", 0.1, 18.0, |s| &mut s.eq.bands[3].q),
    lin("fx.comp.threshold", -60.0, 0.0, |s| {
        &mut s.comp.threshold_db
    }),
    lin("fx.comp.ratio", 1.0, 20.0, |s| &mut s.comp.ratio),
    log("fx.comp.attack", 0.1, 200.0, |s| &mut s.comp.attack_ms),
    log("fx.comp.release", 5.0, 4000.0, |s| &mut s.comp.release_ms),
    lin("fx.comp.knee", 0.0, 24.0, |s| &mut s.comp.knee_db),
    lin("fx.comp.makeup", -24.0, 24.0, |s| &mut s.comp.makeup_db),
    lin("fx.comp.mix", 0.0, 1.0, |s| &mut s.comp.mix),
    lin("fx.delay.time", 1.0, 2000.0, |s| &mut s.delay.time_ms),
    lin("fx.delay.feedback", 0.0, 0.9, |s| &mut s.delay.feedback),
    lin("fx.delay.mix", 0.0, 1.0, |s| &mut s.delay.mix),
    log("fx.reverb.decay", 0.1, 20.0, |s| &mut s.reverb.decay_secs),
    lin("fx.reverb.damping", 0.0, 1.0, |s| &mut s.reverb.damping),
    lin("fx.reverb.early", 0.0, 1.0, |s| &mut s.reverb.early),
    lin("fx.reverb.mix", 0.0, 1.0, |s| &mut s.reverb.mix),
    lin("fx.limiter.ceiling", -24.0, 0.0, |s| {
        &mut s.limiter.ceiling_db
    }),
    log("fx.limiter.release", 5.0, 1000.0, |s| {
        &mut s.limiter.release_ms
    }),
];

pub fn param(name: &str) -> Option<&'static Param> {
    PARAMS.iter().find(|p| p.name == name)
}

/// The name of the lane that moves the level of a send.
pub fn send(bus: &str) -> String {
    format!("send.{bus}")
}

/// The range of a parameter of a channel, or why it cannot be automated.
pub fn range(s: &Session, track: &str, name: &str) -> Result<(f64, f64), String> {
    let t = s
        .tracks
        .iter()
        .find(|t| t.id == track)
        .ok_or_else(|| format!("there is no track {track}"))?;
    if let Some(bus) = name.strip_prefix("send.") {
        return if t.sends.iter().any(|x| x.target == bus) {
            Ok((-150.0, 24.0))
        } else {
            Err(format!("{} has no send to {bus}", t.name))
        };
    }
    if name.starts_with("rack.") {
        return crate::rack::find(&t.strip.rack, name)
            .map(|(_, _, s)| (s.min, s.max))
            .ok_or_else(|| format!("{name} cannot be automated"));
    }
    match name {
        "gain" => Ok((-150.0, 24.0)),
        "pan" => Ok((-1.0, 1.0)),
        "mute" => Ok((0.0, 1.0)),
        _ if name.starts_with("space.") || name.starts_with("listener.") => {
            crate::space::range(t, name)
                .ok_or_else(|| format!("{} has no place in the room", t.name))
        }
        _ => param(name)
            .map(|p| (p.min, p.max))
            .ok_or_else(|| format!("{name} cannot be automated")),
    }
}

/// The value of a lane at a frame: held before the first point and after the last, shaped between them.
pub fn value_at(points: &[Point], frame: u64, log: bool) -> f64 {
    let i = points.partition_point(|x| x.frame <= frame);
    if i == 0 {
        return points.first().map_or(0.0, |p| p.value);
    }
    let a = &points[i - 1];
    let Some(b) = points.get(i) else {
        return a.value;
    };
    let t = (frame - a.frame) as f64 / (b.frame - a.frame).max(1) as f64;
    let t = match a.curve {
        Curve::Step => return a.value,
        Curve::Linear => t,
        Curve::Smooth => t * t * (3.0 - 2.0 * t),
    };
    if log && a.value > 0.0 && b.value > 0.0 {
        a.value * (b.value / a.value).powf(t)
    } else {
        a.value + (b.value - a.value) * t
    }
}
