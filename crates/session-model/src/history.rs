//! Undo and redo (ENG-03): every edit to a session is a [`Command`]. Applying a command returns its exact inverse, so undo is
//! never a guess. After each edit the session is validated; an edit that would leave it invalid is rolled back and refused,
//! so the history only ever holds steps between valid states.
//!
//! An insert refuses an id that is already present, so the inverse of an insert (a remove by id) can only ever remove
//! the thing it inserted.
//!
//! Compound edits (delete a track together with its automation and the sends that point at it, split a clip) are a
//! [`Command::Batch`]: one history step, all or nothing.

use crate::{
    validate, Clip, Group, Lane, Marker, Media, Playback, Playlist, Point, Scene, Session, Target,
    TempoPoint, Track,
};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", tag = "do")]
pub enum Command {
    SetMeta {
        name: String,
        notes: String,
        sample_rate: u32,
    },
    InsertMedia {
        index: usize,
        media: Media,
    },
    RemoveMedia {
        id: String,
    },
    /// Replace a media record by id: a relink, or a refreshed length.
    SetMedia {
        media: Media,
    },
    InsertTrack {
        index: usize,
        track: Track,
    },
    RemoveTrack {
        id: String,
    },
    /// Replace everything about a track except its clips: name, gain, pan, mute, solo, colour, folder, output, sends, strip.
    SetTrack {
        track: Track,
    },
    InsertClip {
        track: String,
        index: usize,
        clip: Clip,
    },
    RemoveClip {
        id: String,
    },
    SetClip {
        clip: Clip,
    },
    /// Take a clip off its track and put it at `index` of `track` (the index counts the clips left after it is taken off).
    MoveClip {
        id: String,
        track: String,
        index: usize,
    },
    InsertLane {
        index: usize,
        lane: Lane,
    },
    RemoveLane {
        target: Target,
    },
    SetLanePoints {
        target: Target,
        points: Vec<Point>,
    },
    SetTempo {
        points: Vec<TempoPoint>,
    },
    SetMarkers {
        markers: Vec<Marker>,
    },
    SetPlaylists {
        playlists: Vec<Playlist>,
    },
    SetGroups {
        groups: Vec<Group>,
    },
    SetScenes {
        scenes: Vec<Scene>,
    },
    SetListener {
        listener: crate::space::Listener,
    },
    SetStandings {
        standings: Vec<crate::space::Standing>,
    },
    SetPlayback {
        playback: Playback,
    },
    Batch {
        commands: Vec<Command>,
    },
}

impl Command {
    /// Every command kind has a name; the coverage test checks that each one is exercised.
    pub fn name(&self) -> &'static str {
        match self {
            Command::SetMeta { .. } => "SetMeta",
            Command::InsertMedia { .. } => "InsertMedia",
            Command::RemoveMedia { .. } => "RemoveMedia",
            Command::SetMedia { .. } => "SetMedia",
            Command::InsertTrack { .. } => "InsertTrack",
            Command::RemoveTrack { .. } => "RemoveTrack",
            Command::SetTrack { .. } => "SetTrack",
            Command::InsertClip { .. } => "InsertClip",
            Command::RemoveClip { .. } => "RemoveClip",
            Command::SetClip { .. } => "SetClip",
            Command::MoveClip { .. } => "MoveClip",
            Command::InsertLane { .. } => "InsertLane",
            Command::RemoveLane { .. } => "RemoveLane",
            Command::SetLanePoints { .. } => "SetLanePoints",
            Command::SetTempo { .. } => "SetTempo",
            Command::SetMarkers { .. } => "SetMarkers",
            Command::SetPlaylists { .. } => "SetPlaylists",
            Command::SetGroups { .. } => "SetGroups",
            Command::SetScenes { .. } => "SetScenes",
            Command::SetListener { .. } => "SetListener",
            Command::SetStandings { .. } => "SetStandings",
            Command::SetPlayback { .. } => "SetPlayback",
            Command::Batch { .. } => "Batch",
        }
    }

    pub const NAMES: [&'static str; 23] = [
        "SetMeta",
        "InsertMedia",
        "RemoveMedia",
        "SetMedia",
        "InsertTrack",
        "RemoveTrack",
        "SetTrack",
        "InsertClip",
        "RemoveClip",
        "SetClip",
        "MoveClip",
        "InsertLane",
        "RemoveLane",
        "SetLanePoints",
        "SetTempo",
        "SetMarkers",
        "SetPlaylists",
        "SetGroups",
        "SetScenes",
        "SetListener",
        "SetStandings",
        "SetPlayback",
        "Batch",
    ];

    /// A command that sets a value outright can be merged with the one before it when they edit the same thing: dragging a
    /// fader is one undo step, not two hundred.
    fn is_absolute(&self) -> bool {
        matches!(
            self,
            Command::SetMeta { .. }
                | Command::SetMedia { .. }
                | Command::SetTrack { .. }
                | Command::SetClip { .. }
                | Command::SetLanePoints { .. }
                | Command::SetTempo { .. }
                | Command::SetMarkers { .. }
                | Command::SetGroups { .. }
                | Command::SetScenes { .. }
                | Command::SetListener { .. }
                | Command::SetStandings { .. }
                | Command::SetPlayback { .. }
        )
    }
}

fn track_at(s: &Session, id: &str) -> Result<usize, String> {
    s.tracks
        .iter()
        .position(|t| t.id == id)
        .ok_or_else(|| format!("there is no track {id}"))
}

fn clip_at(s: &Session, id: &str) -> Result<(usize, usize), String> {
    for (ti, t) in s.tracks.iter().enumerate() {
        if let Some(ci) = t.clips.iter().position(|c| c.id == id) {
            return Ok((ti, ci));
        }
    }
    Err(format!("there is no clip {id}"))
}

fn lane_at(s: &Session, target: &Target) -> Result<usize, String> {
    s.automation
        .iter()
        .position(|l| &l.target == target)
        .ok_or_else(|| {
            format!(
                "there is no automation lane for {} {}",
                target.track, target.param
            )
        })
}

/// Apply `cmd` to `s` and return the command that undoes it. On error `s` is unchanged.
pub fn apply(s: &mut Session, cmd: &Command) -> Result<Command, String> {
    match cmd {
        Command::SetMeta {
            name,
            notes,
            sample_rate,
        } => {
            let inv = Command::SetMeta {
                name: std::mem::replace(&mut s.name, name.clone()),
                notes: std::mem::replace(&mut s.notes, notes.clone()),
                sample_rate: std::mem::replace(&mut s.sample_rate, *sample_rate),
            };
            Ok(inv)
        }
        Command::InsertMedia { index, media } => {
            if *index > s.media.len() {
                return Err("the media position is past the end of the list".into());
            }
            if s.media.iter().any(|m| m.id == media.id) {
                return Err(format!("media {} is already in the session", media.id));
            }
            s.media.insert(*index, media.clone());
            Ok(Command::RemoveMedia {
                id: media.id.clone(),
            })
        }
        Command::RemoveMedia { id } => {
            let i = s
                .media
                .iter()
                .position(|m| &m.id == id)
                .ok_or_else(|| format!("there is no media {id}"))?;
            let media = s.media.remove(i);
            Ok(Command::InsertMedia { index: i, media })
        }
        Command::SetMedia { media } => {
            let i = s
                .media
                .iter()
                .position(|m| m.id == media.id)
                .ok_or_else(|| format!("there is no media {}", media.id))?;
            Ok(Command::SetMedia {
                media: std::mem::replace(&mut s.media[i], media.clone()),
            })
        }
        Command::InsertTrack { index, track } => {
            if *index > s.tracks.len() {
                return Err("the track position is past the end of the list".into());
            }
            if s.tracks.iter().any(|t| t.id == track.id) {
                return Err(format!("track {} is already in the session", track.id));
            }
            s.tracks.insert(*index, track.clone());
            Ok(Command::RemoveTrack {
                id: track.id.clone(),
            })
        }
        Command::RemoveTrack { id } => {
            let i = track_at(s, id)?;
            let track = s.tracks.remove(i);
            Ok(Command::InsertTrack { index: i, track })
        }
        Command::SetTrack { track } => {
            let i = track_at(s, &track.id)?;
            let mut header = track.clone();
            header.clips = std::mem::take(&mut s.tracks[i].clips);
            let mut old = std::mem::replace(&mut s.tracks[i], header);
            old.clips = Vec::new();
            Ok(Command::SetTrack { track: old })
        }
        Command::InsertClip { track, index, clip } => {
            let t = track_at(s, track)?;
            if *index > s.tracks[t].clips.len() {
                return Err("the clip position is past the end of the track".into());
            }
            if clip_at(s, &clip.id).is_ok() {
                return Err(format!("clip {} is already in the session", clip.id));
            }
            s.tracks[t].clips.insert(*index, clip.clone());
            Ok(Command::RemoveClip {
                id: clip.id.clone(),
            })
        }
        Command::RemoveClip { id } => {
            let (t, c) = clip_at(s, id)?;
            let clip = s.tracks[t].clips.remove(c);
            Ok(Command::InsertClip {
                track: s.tracks[t].id.clone(),
                index: c,
                clip,
            })
        }
        Command::SetClip { clip } => {
            let (t, c) = clip_at(s, &clip.id)?;
            Ok(Command::SetClip {
                clip: std::mem::replace(&mut s.tracks[t].clips[c], clip.clone()),
            })
        }
        Command::MoveClip { id, track, index } => {
            let (t, c) = clip_at(s, id)?;
            let dest = track_at(s, track)?;
            let after = s.tracks[dest].clips.len() - (dest == t) as usize;
            if *index > after {
                return Err("the clip position is past the end of the track".into());
            }
            let clip = s.tracks[t].clips.remove(c);
            let from = s.tracks[t].id.clone();
            s.tracks[dest].clips.insert(*index, clip);
            Ok(Command::MoveClip {
                id: id.clone(),
                track: from,
                index: c,
            })
        }
        Command::InsertLane { index, lane } => {
            if *index > s.automation.len() {
                return Err("the lane position is past the end of the list".into());
            }
            if lane_at(s, &lane.target).is_ok() {
                return Err(format!(
                    "{} {} already has an automation lane",
                    lane.target.track, lane.target.param
                ));
            }
            s.automation.insert(*index, lane.clone());
            Ok(Command::RemoveLane {
                target: lane.target.clone(),
            })
        }
        Command::RemoveLane { target } => {
            let i = lane_at(s, target)?;
            let lane = s.automation.remove(i);
            Ok(Command::InsertLane { index: i, lane })
        }
        Command::SetLanePoints { target, points } => {
            let i = lane_at(s, target)?;
            Ok(Command::SetLanePoints {
                target: target.clone(),
                points: std::mem::replace(&mut s.automation[i].points, points.clone()),
            })
        }
        Command::SetTempo { points } => Ok(Command::SetTempo {
            points: std::mem::replace(&mut s.tempo, points.clone()),
        }),
        Command::SetMarkers { markers } => Ok(Command::SetMarkers {
            markers: std::mem::replace(&mut s.markers, markers.clone()),
        }),
        Command::SetPlaylists { playlists } => Ok(Command::SetPlaylists {
            playlists: std::mem::replace(&mut s.playlists, playlists.clone()),
        }),
        Command::SetGroups { groups } => Ok(Command::SetGroups {
            groups: std::mem::replace(&mut s.groups, groups.clone()),
        }),
        Command::SetScenes { scenes } => Ok(Command::SetScenes {
            scenes: std::mem::replace(&mut s.scenes, scenes.clone()),
        }),
        Command::SetListener { listener } => Ok(Command::SetListener {
            listener: std::mem::replace(&mut s.listener, *listener),
        }),
        Command::SetStandings { standings } => Ok(Command::SetStandings {
            standings: std::mem::replace(&mut s.standings, standings.clone()),
        }),
        Command::SetPlayback { playback } => Ok(Command::SetPlayback {
            playback: std::mem::replace(&mut s.playback, playback.clone()),
        }),
        Command::Batch { commands } => {
            let mut inverses: Vec<Command> = Vec::with_capacity(commands.len());
            for c in commands {
                match apply(s, c) {
                    Ok(inv) => inverses.push(inv),
                    Err(e) => {
                        // undo what was done, newest first, so a failing batch changes nothing
                        for inv in inverses.iter().rev() {
                            apply(s, inv)
                                .map_err(|e2| format!("{e}; and rolling back failed: {e2}"))?;
                        }
                        return Err(e);
                    }
                }
            }
            inverses.reverse();
            Ok(Command::Batch { commands: inverses })
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Entry {
    id: u64,
    label: String,
    key: Option<String>,
    forward: Command,
    inverse: Command,
}

/// One line of the visible history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryItem {
    pub label: String,
    /// False for steps that have been undone and can be redone.
    pub done: bool,
}

pub struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    limit: usize,
    next_id: u64,
    /// Id of the entry on top of the undo stack when the session was last saved (0 for none).
    saved: Option<u64>,
}

impl Default for History {
    fn default() -> Self {
        Self::new(1000)
    }
}

impl History {
    /// `limit` is how many steps are kept; the oldest are forgotten beyond it.
    pub fn new(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
            next_id: 1,
            saved: Some(0),
        }
    }

    fn top(&self) -> u64 {
        self.undo.last().map_or(0, |e| e.id)
    }

    /// Run an edit as one undo step. On error the session and the history are unchanged.
    pub fn exec(&mut self, s: &mut Session, label: &str, cmd: Command) -> Result<(), String> {
        self.run(s, label, None, cmd)
    }

    /// Like `exec`, but successive absolute edits with the same `key` (the same value being dragged) share one undo step.
    pub fn exec_merged(
        &mut self,
        s: &mut Session,
        key: &str,
        label: &str,
        cmd: Command,
    ) -> Result<(), String> {
        self.run(s, label, Some(key), cmd)
    }

    fn run(
        &mut self,
        s: &mut Session,
        label: &str,
        key: Option<&str>,
        cmd: Command,
    ) -> Result<(), String> {
        let inverse = apply(s, &cmd)?;
        if let Err(e) = validate(s) {
            apply(s, &inverse).map_err(|e2| format!("{e}; and rolling back failed: {e2}"))?;
            return Err(e);
        }
        // the same gesture as the step on top: keep its original inverse, replace what it does
        if let (Some(k), Some(top)) = (key, self.undo.last_mut()) {
            if cmd.is_absolute()
                && top.key.as_deref() == Some(k)
                && std::mem::discriminant(&top.forward) == std::mem::discriminant(&cmd)
                && self.redo.is_empty()
            {
                top.forward = cmd;
                // the state is no longer the one that was saved, even though this is still the top step
                top.id = self.next_id;
                self.next_id += 1;
                return Ok(());
            }
        }
        // a new edit ends the redo branch; a save point on it can no longer be reached
        if let Some(saved) = self.saved {
            if self.redo.iter().any(|e| e.id == saved) {
                self.saved = None;
            }
        }
        self.redo.clear();
        let id = self.next_id;
        self.next_id += 1;
        self.undo.push(Entry {
            id,
            label: label.to_string(),
            key: key.map(str::to_string),
            forward: cmd,
            inverse,
        });
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
        Ok(())
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Undo the last step; returns its label, or None when there is nothing to undo.
    pub fn undo(&mut self, s: &mut Session) -> Result<Option<String>, String> {
        let Some(e) = self.undo.pop() else {
            return Ok(None);
        };
        match apply(s, &e.inverse) {
            Ok(_) => {
                let label = e.label.clone();
                self.redo.push(e);
                Ok(Some(label))
            }
            Err(err) => {
                self.undo.push(e);
                Err(err)
            }
        }
    }

    pub fn redo(&mut self, s: &mut Session) -> Result<Option<String>, String> {
        let Some(e) = self.redo.pop() else {
            return Ok(None);
        };
        match apply(s, &e.forward) {
            Ok(_) => {
                let label = e.label.clone();
                self.undo.push(e);
                Ok(Some(label))
            }
            Err(err) => {
                self.redo.push(e);
                Err(err)
            }
        }
    }

    /// The visible history, oldest first: the steps done, then the steps that were undone and can be redone.
    pub fn items(&self) -> Vec<HistoryItem> {
        self.undo
            .iter()
            .map(|e| HistoryItem {
                label: e.label.clone(),
                done: true,
            })
            .chain(self.redo.iter().rev().map(|e| HistoryItem {
                label: e.label.clone(),
                done: false,
            }))
            .collect()
    }

    /// Call after a successful save.
    pub fn mark_saved(&mut self) {
        self.saved = Some(self.top());
    }

    /// True when the session differs from the last saved state (or was never saved).
    pub fn is_dirty(&self) -> bool {
        self.saved != Some(self.top())
    }
}
