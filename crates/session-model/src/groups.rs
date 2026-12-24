//! Channels that are controlled together (M3: MIX-10, MIX-13).
//!
//! A VCA is a fader with no audio of its own: what it is set to is added to the fader of every member, so a balance stays as it is
//! and automation goes on moving inside it. Linked channels have no control of their own: what is done to one is done to the others.
//! (Tracks that go through one bus, MIX-09, need nothing here: that is their output.)

use crate::{Command, Lane, Session, Strip, Track, TrackKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum GroupKind {
    Vca,
    Link,
}

/// What linked channels share. A pair of tracks panned apart stays so unless pan is linked as well.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Links {
    pub level: bool,
    pub pan: bool,
    pub mute: bool,
    pub solo: bool,
    pub strip: bool,
}

impl Default for Links {
    fn default() -> Self {
        Self {
            level: true,
            pan: false,
            mute: true,
            solo: true,
            strip: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub name: String,
    pub kind: GroupKind,
    /// `#rrggbb`.
    #[serde(default)]
    pub colour: Option<String>,
    /// Audio tracks and buses, by id.
    pub members: Vec<String>,
    /// The VCA's own fader, mute and solo; a link leaves them alone.
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub links: Links,
}

const MAX_GROUPS: usize = 256;
/// The bottom of the faders, which reads as minus infinity: at or below it a fader is off.
pub const OFF_DB: f64 = -90.0;
/// The lowest level a session can hold.
const FLOOR_DB: f64 = -150.0;
/// The top of the faders: linked channels stop together when the first of them reaches it.
const TOP_DB: f64 = 6.0;

pub(crate) fn check(s: &Session, kind: &HashMap<&str, TrackKind>) -> Result<(), String> {
    if s.groups.len() > MAX_GROUPS {
        return Err("the session holds more groups than the format allows".into());
    }
    let mut ids = HashSet::new();
    let mut linked = HashSet::new();
    for g in &s.groups {
        use crate::validate::{colour_ok, finite_in, id_ok, text_ok, MAX_NAME};
        if !id_ok(&g.id)
            || kind.contains_key(g.id.as_str())
            || !ids.insert(g.id.as_str())
            || !text_ok(&g.name, MAX_NAME)
            || g.colour.as_deref().is_some_and(|c| !colour_ok(c))
            || !finite_in(g.gain_db, FLOOR_DB, 24.0)
        {
            return Err(format!("group {:?} is not valid", g.id));
        }
        let mut seen = HashSet::new();
        for m in &g.members {
            if !seen.insert(m.as_str())
                || !matches!(
                    kind.get(m.as_str()),
                    Some(TrackKind::Audio | TrackKind::Bus)
                )
            {
                return Err(format!(
                    "group {} has a member that is twice in it, or is not a track or a bus",
                    g.id
                ));
            }
            if g.kind == GroupKind::Link && !linked.insert(m.as_str()) {
                return Err(format!("track {m} is linked in two groups"));
            }
        }
        if g.members.len() < least(g.kind) {
            return Err(format!("group {} has too few members", g.id));
        }
    }
    Ok(())
}

fn least(k: GroupKind) -> usize {
    match k {
        GroupKind::Vca => 1,
        GroupKind::Link => 2,
    }
}

/// The groups as they are once these tracks are out of them; one left with too few members goes. `only`: out of groups of one kind.
pub fn without(groups: &[Group], tracks: &[String], only: Option<GroupKind>) -> Vec<Group> {
    groups
        .iter()
        .cloned()
        .filter_map(|mut g| {
            if only.is_none_or(|k| k == g.kind) {
                g.members.retain(|m| !tracks.contains(m));
            }
            (g.members.len() >= least(g.kind)).then_some(g)
        })
        .collect()
}

/// What the VCAs of a track add to its fader: decibels (minus infinity when one of them is at the bottom), and whether one mutes it.
pub fn vca_of(s: &Session, track: &str) -> (f64, bool) {
    s.groups
        .iter()
        .filter(|g| g.kind == GroupKind::Vca && g.members.iter().any(|m| m == track))
        .fold((0.0, false), |(db, mute), g| {
            let own = if g.gain_db <= OFF_DB {
                f64::NEG_INFINITY
            } else {
                g.gain_db
            };
            (db + own, mute || g.mute)
        })
}

/// Which tracks are heard alone, by their own solo or a VCA's; `None` when nothing is soloed. A soloed bus takes with it the
/// tracks that go through it.
pub fn soloed(s: &Session) -> Option<HashSet<&str>> {
    let mut set: HashSet<&str> = s
        .tracks
        .iter()
        .filter(|t| t.solo && t.kind == TrackKind::Audio)
        .map(|t| t.id.as_str())
        .collect();
    for g in s
        .groups
        .iter()
        .filter(|g| g.kind == GroupKind::Vca && g.solo)
    {
        set.extend(g.members.iter().map(String::as_str));
    }
    loop {
        let more: Vec<&str> = s
            .tracks
            .iter()
            .filter(|t| !set.contains(t.id.as_str()))
            .filter(|t| t.output.as_deref().is_some_and(|o| set.contains(o)))
            .map(|t| t.id.as_str())
            .collect();
        if more.is_empty() {
            break;
        }
        set.extend(more);
    }
    s.tracks
        .iter()
        .any(|t| t.kind == TrackKind::Audio && set.contains(t.id.as_str()))
        .then_some(set)
}

fn partners<'a>(
    s: &'a Session,
    id: &str,
    shares: impl Fn(&Links) -> bool,
) -> impl Iterator<Item = &'a Track> {
    let ids: Vec<&str> = s
        .groups
        .iter()
        .filter(|g| g.kind == GroupKind::Link && shares(&g.links))
        .filter(|g| g.members.iter().any(|m| m == id))
        .flat_map(|g| g.members.iter().map(String::as_str))
        .filter(|m| *m != id)
        .collect();
    s.tracks
        .iter()
        .filter(move |t| ids.contains(&t.id.as_str()))
}

/// `new` is what a track is to become. Carry the change over to the channels it is linked with. Level and pan move by the same
/// amount, so what they differ by stays; the whole move stops when the first of them reaches the end of its travel.
pub fn carry(s: &Session, mut new: Track) -> Vec<Track> {
    let Some(old) = s.tracks.iter().find(|t| t.id == new.id) else {
        return vec![new];
    };
    let mut others: Vec<Track> = Vec::new();
    let mut change =
        |t: &Track, f: &dyn Fn(&mut Track)| match others.iter_mut().find(|o| o.id == t.id) {
            Some(o) => f(o),
            None => {
                let mut n = t.clone();
                n.clips.clear();
                f(&mut n);
                others.push(n);
            }
        };
    if new.gain_db != old.gain_db {
        let all: Vec<&Track> = partners(s, &old.id, |l| l.level).collect();
        if !all.is_empty() {
            let mut by = new.gain_db - old.gain_db;
            for t in all.iter().copied().chain([old]) {
                by = by.min((TOP_DB - t.gain_db).max(0.0));
            }
            new.gain_db = round(old.gain_db + by);
            for t in all {
                change(t, &|n| n.gain_db = round((n.gain_db + by).max(FLOOR_DB)));
            }
        }
    }
    if new.pan != old.pan {
        let all: Vec<&Track> = partners(s, &old.id, |l| l.pan).collect();
        if !all.is_empty() {
            let mut by = new.pan - old.pan;
            for t in all.iter().copied().chain([old]) {
                by = by.clamp(-1.0 - t.pan, 1.0 - t.pan);
            }
            new.pan = round(old.pan + by).clamp(-1.0, 1.0);
            for t in all {
                change(t, &|n| n.pan = round(n.pan + by).clamp(-1.0, 1.0));
            }
        }
    }
    if new.mute != old.mute {
        for t in partners(s, &old.id, |l| l.mute) {
            change(t, &|n| n.mute = new.mute);
        }
    }
    if new.solo != old.solo && old.kind == TrackKind::Audio {
        for t in partners(s, &old.id, |l| l.solo).filter(|t| t.kind == TrackKind::Audio) {
            change(t, &|n| n.solo = new.solo);
        }
    }
    if new.strip != old.strip {
        for t in partners(s, &old.id, |l| l.strip) {
            change(t, &|n| {
                let own = (n.strip.gate.key.clone(), n.strip.comp.key.clone());
                n.strip = follow(&old.strip, &new.strip, &n.strip);
                // a channel cannot be keyed by itself: the one that is the key keeps what it had
                if n.strip.gate.key.as_ref() == Some(&n.id) {
                    n.strip.gate.key = own.0;
                }
                if n.strip.comp.key.as_ref() == Some(&n.id) {
                    n.strip.comp.key = own.1;
                }
            });
        }
    }
    others.insert(0, new);
    others
}

/// Rounded to a millionth, so that moving up and back down ends exactly where it began.
fn round(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// `other` with every setting that differs between `old` and `new` put to what it is in `new`; its other settings stay its own.
fn follow(old: &Strip, new: &Strip, other: &Strip) -> Strip {
    fn merge(old: &Value, new: &Value, other: &mut Value) {
        match (old, new, other) {
            (Value::Object(a), Value::Object(b), Value::Object(o)) => {
                for (k, v) in b {
                    if let (Some(a), Some(o)) = (a.get(k), o.get_mut(k)) {
                        merge(a, v, o);
                    }
                }
            }
            (Value::Array(a), Value::Array(b), Value::Array(o)) if a.len() == b.len() => {
                for ((a, b), o) in a.iter().zip(b).zip(o) {
                    merge(a, b, o);
                }
            }
            (a, b, o) => {
                if a != b {
                    *o = b.clone();
                }
            }
        }
    }
    let as_value = |s: &Strip| serde_json::to_value(s).unwrap_or(Value::Null);
    let mut out = as_value(other);
    merge(&as_value(old), &as_value(new), &mut out);
    serde_json::from_value(out).unwrap_or_else(|_| other.clone())
}

/// The edits that take a group away and leave the sound as it is: a VCA hands its level and its mute to its members.
pub fn dissolve(s: &Session, id: &str) -> Result<Vec<Command>, String> {
    let g = s
        .groups
        .iter()
        .find(|g| g.id == id)
        .ok_or_else(|| format!("there is no group {id}"))?;
    let mut commands = Vec::new();
    if g.kind == GroupKind::Vca && (g.gain_db != 0.0 || g.mute) {
        let add = |db: f64| {
            if g.gain_db <= OFF_DB || db <= OFF_DB {
                FLOOR_DB
            } else {
                round(db + g.gain_db).clamp(FLOOR_DB, 24.0)
            }
        };
        for t in s.tracks.iter().filter(|t| g.members.contains(&t.id)) {
            let mut n = t.clone();
            n.clips.clear();
            n.gain_db = add(n.gain_db);
            n.mute |= g.mute;
            commands.push(Command::SetTrack { track: n });
            let lane = |p: &str| -> Option<&Lane> {
                s.automation
                    .iter()
                    .find(|l| l.target.track == t.id && l.target.param == p)
            };
            if let Some(l) = lane("gain") {
                let mut points = l.points.clone();
                points.iter_mut().for_each(|p| p.value = add(p.value));
                commands.push(Command::SetLanePoints {
                    target: l.target.clone(),
                    points,
                });
            }
            if let (Some(l), true) = (lane("mute"), g.mute) {
                commands.push(Command::RemoveLane {
                    target: l.target.clone(),
                });
            }
        }
    }
    commands.push(Command::SetGroups {
        groups: s.groups.iter().filter(|x| x.id != id).cloned().collect(),
    });
    Ok(commands)
}
