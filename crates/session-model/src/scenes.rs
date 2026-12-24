//! Mixer scenes (M3, MIX-14): the whole mixer kept under a name and brought back later. A scene holds what is set on every channel
//! (fader, pan, mute, solo, strip, output and sends) and the VCAs and links. It holds no clips, names or automation: recalling
//! one never touches the arrangement.

use crate::{Command, Group, Send, Session, Strip, TrackKind};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Scene {
    pub id: String,
    pub name: String,
    pub channels: Vec<SceneChannel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SceneChannel {
    /// The track, bus or master it belongs to.
    pub track: String,
    pub gain_db: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<Send>,
    #[serde(default, skip_serializing_if = "Strip::is_default")]
    pub strip: Strip,
}

pub const MAX_SCENES: usize = 128;

/// The mixer as it stands now.
pub fn take(s: &Session, id: String, name: String) -> Scene {
    Scene {
        id,
        name,
        channels: s
            .tracks
            .iter()
            .map(|t| SceneChannel {
                track: t.id.clone(),
                gain_db: t.gain_db,
                pan: t.pan,
                mute: t.mute,
                solo: t.solo,
                output: t.output.clone(),
                sends: t.sends.clone(),
                strip: t.strip.clone(),
            })
            .collect(),
        groups: s.groups.clone(),
    }
}

/// The edits that bring a scene back; none when the mixer already stands that way. Channels made since the scene was kept are left
/// alone, and what it says about channels that are gone is left out.
pub fn recall(s: &Session, scene: &Scene) -> Vec<Command> {
    let is_bus = |id: &str| {
        s.tracks
            .iter()
            .any(|t| t.id == id && t.kind == TrackKind::Bus)
    };
    let mut commands = Vec::new();
    for c in &scene.channels {
        let Some(now) = s.tracks.iter().find(|t| t.id == c.track) else {
            continue;
        };
        let mut t = now.clone();
        t.clips = Vec::new();
        let before = t.clone();
        t.gain_db = c.gain_db;
        t.pan = c.pan;
        t.mute = c.mute;
        t.solo = c.solo;
        t.output = c.output.clone().filter(|o| is_bus(o));
        t.sends = c
            .sends
            .iter()
            .filter(|x| is_bus(&x.target))
            .cloned()
            .collect();
        t.strip = c.strip.clone();
        let gone: Vec<String> = t
            .strip
            .keys()
            .filter(|k| !s.tracks.iter().any(|t| t.id == *k))
            .map(str::to_string)
            .collect();
        for k in gone {
            t.strip.release_key(&k);
        }
        if t != before {
            commands.push(Command::SetTrack { track: t });
        }
    }

    // the groups of the scene, and those made since for channels it knows nothing of
    let known: Vec<String> = scene.channels.iter().map(|c| c.track.clone()).collect();
    let gone: Vec<String> = known
        .iter()
        .filter(|id| !s.tracks.iter().any(|t| t.id == **id))
        .cloned()
        .collect();
    let mut groups = crate::groups::without(&scene.groups, &gone, None);
    let since: Vec<Group> = s
        .groups
        .iter()
        .filter(|g| !scene.groups.iter().any(|x| x.id == g.id))
        .cloned()
        .collect();
    groups.extend(crate::groups::without(&since, &known, None));
    if groups != s.groups {
        commands.push(Command::SetGroups { groups });
    }
    commands
}

pub(crate) fn check(s: &Session) -> Result<(), String> {
    use crate::validate::{finite_in, id_ok, text_ok, MAX_NAME};
    if s.scenes.len() > MAX_SCENES {
        return Err("the session holds more scenes than the format allows".into());
    }
    let mut ids = HashSet::new();
    for x in &s.scenes {
        let mut seen = HashSet::new();
        let ok = id_ok(&x.id)
            && ids.insert(x.id.as_str())
            && !x.name.trim().is_empty()
            && text_ok(&x.name, MAX_NAME)
            && x.channels.iter().all(|c| {
                seen.insert(c.track.as_str())
                    && finite_in(c.gain_db, -150.0, 24.0)
                    && finite_in(c.pan, -1.0, 1.0)
                    && crate::strip::check(&c.strip).is_ok()
            });
        if !ok {
            return Err(format!("scene {:?} is not valid", x.name));
        }
    }
    Ok(())
}
