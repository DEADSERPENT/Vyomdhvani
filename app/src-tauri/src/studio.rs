//! The production studio (M2): the multitrack session being edited, its undo history, and the commands the interface calls.
//!
//! The session and the audio its clips read live in one `Live` that is shared with the audio engine: an edit changes it under a
//! lock and the engine, which renders from it, is told to re-render what it has buffered, so an edit is heard while the work plays.
//! Every edit is a session-model command with an exact inverse, so undo restores the audio exactly. Source files are only read.

use crate::dto::TrackDto;
use crate::state::AppState;
use audio_engine::Live;
use audio_timeline::MemoryMedia;
use serde::{Deserialize, Serialize};
use session_model::{
    edit, Clip, Command, GroupKind, History, Lane, Marker, Media, Playlist, Point,
    Send as TrackSend, Session, Target, TempoPoint, Track, TrackKind,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{Manager, State};

type CmdResult<T> = Result<T, String>;

/// Every studio session is made at this rate; imported audio is converted to it once, on import.
pub const RATE: u32 = 48_000;

/// Track colours: warm and cool in turn, all readable on the graphite of the interface.
pub(crate) const PALETTE: [&str; 8] = [
    "#f0b84a", "#6fcdbf", "#ff7a52", "#9cb4ff", "#d98fd0", "#b7d46a", "#e6c9a0", "#7fd1e8",
];

pub struct Studio {
    live: Arc<Live>,
    pub(crate) history: History,
    /// Where the session was last saved or opened from.
    path: Option<PathBuf>,
    counter: u64,
    /// Media that could not be read when the session was opened (id, reason).
    missing: Vec<(String, String)>,
    /// Counts every change to the session's content, so the autosave knows when there is something new to keep.
    pub(crate) rev: u64,
    /// The highest number given to audio that was worked out: a name is never used for two different sounds.
    pub(crate) worked: u64,
    pub(crate) tones: crate::sound::Tones,
    /// Work recovered from a run that did not close cleanly, held until the user restores or discards it.
    pending: Option<Pending>,
    /// Restored work counts as unsaved until it is saved.
    unsaved: bool,
    recovery: Option<session_model::recovery::Recovery>,
    sched: session_model::recovery::Scheduler,
}

/// What the last run left behind.
pub struct Pending {
    session: Session,
    path: Option<String>,
    saved_at: u64,
}

/// How long after a change the autosave is written, at the latest.
pub const AUTOSAVE_MS: u64 = 3_000;

fn fresh_session(name: &str) -> Session {
    let mut s = Session::new(name, concat!("Vyomdhvani ", env!("CARGO_PKG_VERSION")));
    s.sample_rate = RATE;
    s.id = format!(
        "s-{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    s.tracks.push(Track {
        id: "master".into(),
        name: "Master".into(),
        kind: TrackKind::Master,
        channels: 2,
        gain_db: 0.0,
        pan: 0.0,
        mute: false,
        solo: false,
        colour: None,
        folder: None,
        frozen: None,
        place: None,
        output: None,
        sends: vec![],
        strip: Default::default(),
        clips: vec![],
    });
    s
}

/// A file read, converted to the session rate, and ready to become a track.
pub struct Prepared {
    pub name: String,
    pub path: String,
    pub rate: u32,
    pub channels: usize,
    pub frames: u64,
    pub fingerprint: Option<String>,
    pub samples: Vec<f32>,
}

impl Prepared {
    /// How the session speaks of it.
    pub fn media(&self, id: String) -> Media {
        Media {
            id,
            path: self.path.clone(),
            relative: None,
            sample_rate: self.rate,
            channels: self.channels.min(u16::MAX as usize) as u16,
            frames: self.frames,
            fingerprint: self.fingerprint.clone(),
            recipe: None,
        }
    }
}

/// Read a file for the studio. Heavy: call off the interface's thread.
pub fn prepare_file(path: &str) -> CmdResult<Prepared> {
    let p = Path::new(path);
    let (buf, _) = audio_decode::decode_file(p).map_err(|e| {
        format!(
            "{}: {e}",
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        )
    })?;
    let (rate, channels, frames) = (buf.spec.sample_rate, buf.spec.channels, buf.frames() as u64);
    let buf = if rate == RATE {
        buf
    } else {
        audio_resample::resample_buffer(&buf, RATE)?
    };
    Ok(Prepared {
        name: p
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Audio".into()),
        path: path.to_string(),
        rate,
        channels,
        frames,
        fingerprint: session_model::media::fingerprint(p).ok(),
        samples: buf.samples,
    })
}

/// Read several files at once, a few at a time (each holds its decoded audio in memory while it is converted), keeping their order.
pub fn prepare_files(paths: &[String]) -> CmdResult<Vec<Prepared>> {
    const AT_ONCE: usize = 4;
    let mut out = Vec::with_capacity(paths.len());
    for group in paths.chunks(AT_ONCE) {
        let results: Vec<CmdResult<Prepared>> = std::thread::scope(|sc| {
            let handles: Vec<_> = group
                .iter()
                .map(|p| sc.spawn(move || prepare_file(p)))
                .collect();
            handles
                .into_iter()
                .map(|h| {
                    h.join()
                        .unwrap_or_else(|_| Err("reading a file failed unexpectedly".into()))
                })
                .collect()
        });
        for r in results {
            out.push(r?);
        }
    }
    Ok(out)
}

/// Recorded audio to put on the timeline.
pub struct Take {
    /// None, or a track that is no longer there, gets a new track.
    pub track: Option<String>,
    pub name: String,
    pub audio: Prepared,
    /// What of the file is used, and where: in order, and more than one where the playback slipped while recording.
    pub parts: Vec<Part>,
}

/// A stretch of a recorded file and its place on the timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub start: u64,
    /// The first frame of the file that is used.
    pub offset: u64,
    pub length: u64,
}

impl Take {
    /// The clips that play it, crossing over where one part goes on from another.
    fn clips(&self, media: &str) -> Vec<Clip> {
        use session_model::comp::SEAM;
        let f = &self.audio;
        let frames = (f.samples.len() / f.channels.max(1)) as u64;
        let avail = frames.min((f.frames as u128 * RATE as u128 / f.rate.max(1) as u128) as u64);
        let mut out: Vec<Clip> = Vec::new();
        for p in &self.parts {
            let mut c = Clip {
                id: String::new(),
                media: media.into(),
                start: p.start,
                offset: p.offset,
                length: p.length.min(avail.saturating_sub(p.offset)),
                gain_db: 0.0,
                fade_in: 0,
                fade_out: 0,
                mute: false,
                reversed: false,
            };
            if c.length == 0 {
                continue;
            }
            if let Some(b) = out.last_mut() {
                // both read on past the seam, where there is audio to do it
                let over = SEAM.min(b.length / 2).min(c.length / 2);
                let over = over.min(c.offset).min(avail - (b.offset + b.length));
                if b.start + b.length == c.start && over > 0 {
                    b.length += over;
                    b.fade_out = over * 2;
                    c.start -= over;
                    c.offset -= over;
                    c.length += over;
                    c.fade_in = over * 2;
                }
            }
            out.push(c);
        }
        out
    }
}

/// One edit, as the interface sends it.
#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Op {
    #[serde(rename_all = "camelCase")]
    Split {
        clip: String,
        at: u64,
    },
    #[serde(rename_all = "camelCase")]
    Trim {
        clip: String,
        start: u64,
        end: u64,
    },
    #[serde(rename_all = "camelCase")]
    Move {
        clip: String,
        start: u64,
        track: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Duplicate {
        clip: String,
        at: u64,
        track: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Delete {
        clip: String,
    },
    #[serde(rename_all = "camelCase")]
    Gain {
        clip: String,
        db: f64,
    },
    #[serde(rename_all = "camelCase")]
    Fades {
        clip: String,
        fade_in: u64,
        fade_out: u64,
    },
    #[serde(rename_all = "camelCase")]
    Mute {
        clip: String,
        mute: bool,
    },
    /// Play a clip the other way round.
    #[serde(rename_all = "camelCase")]
    Reverse {
        clip: String,
    },
    /// Play a track from a finished take of its clips and its strip, or go back to working it out.
    #[serde(rename_all = "camelCase")]
    Freeze {
        id: String,
        on: bool,
    },
    #[serde(rename_all = "camelCase")]
    Crossfade {
        first: String,
        second: String,
        length: u64,
    },
    #[serde(rename_all = "camelCase")]
    AddTrack {
        name: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    SetTrack {
        id: String,
        name: Option<String>,
        gain_db: Option<f64>,
        pan: Option<f64>,
        mute: Option<bool>,
        solo: Option<bool>,
    },
    /// The whole channel strip of a track, bus or the master.
    #[serde(rename_all = "camelCase")]
    SetStrip {
        id: String,
        strip: Box<session_model::Strip>,
    },
    /// Where a track or bus is in the room; `None` takes it out of the room, and its pan is used again.
    #[serde(rename_all = "camelCase")]
    SetPlace {
        id: String,
        place: Option<session_model::space::Place>,
    },
    /// Where the listener is and which way they look.
    #[serde(rename_all = "camelCase")]
    SetListener {
        listener: session_model::space::Listener,
    },
    /// Keep where the listener is at a frame, or with `all` where everything is, under a name or over one that is there.
    StandingSave {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        id: Option<String>,
        all: bool,
        frame: u64,
    },
    /// Go there at once, or from a frame on over `glide` frames.
    StandingGo {
        id: String,
        frame: u64,
        glide: u64,
    },
    StandingRename {
        id: String,
        name: String,
    },
    StandingRemove {
        id: String,
    },
    #[serde(rename_all = "camelCase")]
    RemoveTrack {
        id: String,
    },
    #[serde(rename_all = "camelCase")]
    Tempo {
        bpm: f64,
        numerator: u8,
        denominator: u8,
    },
    #[serde(rename_all = "camelCase")]
    AddBus {
        name: Option<String>,
        /// What it comes with: nothing, or an effect ready to be sent to.
        fx: Option<BusFx>,
    },
    #[serde(rename_all = "camelCase")]
    RemoveBus {
        id: String,
    },
    /// Where a track's signal goes: a bus, or `None` for the master.
    #[serde(rename_all = "camelCase")]
    SetRoute {
        id: String,
        output: Option<String>,
    },
    /// Create a send to a bus, or change the one there is.
    #[serde(rename_all = "camelCase")]
    SetSend {
        id: String,
        target: String,
        gain_db: Option<f64>,
        pre_fader: Option<bool>,
    },
    #[serde(rename_all = "camelCase")]
    RemoveSend {
        id: String,
        target: String,
    },
    /// The points of one automation lane; no points removes the lane.
    #[serde(rename_all = "camelCase")]
    Lane {
        track: String,
        param: String,
        points: Vec<Point>,
    },
    /// Several lanes at once, as one pass of recording leaves them.
    #[serde(rename_all = "camelCase")]
    Lanes {
        lanes: Vec<LaneEdit>,
    },
    #[serde(rename_all = "camelCase")]
    AddMarker {
        name: Option<String>,
        frame: u64,
        /// Given, it is a region from `frame` to here.
        #[serde(default)]
        end: Option<u64>,
    },
    #[serde(rename_all = "camelCase")]
    MoveMarker {
        id: String,
        frame: u64,
        /// A new end for a region; without one it keeps its length.
        #[serde(default)]
        end: Option<u64>,
    },
    #[serde(rename_all = "camelCase")]
    RenameMarker {
        id: String,
        name: String,
    },
    #[serde(rename_all = "camelCase")]
    RemoveMarker {
        id: String,
    },
    /// Put channels together: through a new bus, under a new VCA, or linked.
    #[serde(rename_all = "camelCase")]
    GroupNew {
        kind: GroupAs,
        tracks: Vec<String>,
        name: Option<String>,
    },
    /// Change a VCA or a link; what is not given stays.
    #[serde(rename_all = "camelCase")]
    GroupSet {
        id: String,
        name: Option<String>,
        colour: Option<String>,
        members: Option<Vec<String>>,
        gain_db: Option<f64>,
        mute: Option<bool>,
        solo: Option<bool>,
        links: Option<session_model::Links>,
    },
    /// Take a VCA or a link away. The sound stays: a VCA hands its level to its members.
    #[serde(rename_all = "camelCase")]
    GroupRemove {
        id: String,
    },
    /// Keep the mixer as it stands under a new name, or under the scene `id`.
    #[serde(rename_all = "camelCase")]
    SceneSave {
        name: Option<String>,
        id: Option<String>,
    },
    /// Bring a scene back.
    #[serde(rename_all = "camelCase")]
    SceneRecall {
        id: String,
    },
    #[serde(rename_all = "camelCase")]
    SceneRename {
        id: String,
        name: String,
    },
    #[serde(rename_all = "camelCase")]
    SceneRemove {
        id: String,
    },
    /// The colour of a track, `#rrggbb`; its clips are drawn in it. `None` returns the track to its own colour.
    #[serde(rename_all = "camelCase")]
    Colour {
        id: String,
        colour: Option<String>,
    },
    /// Put a track in the folder of a bus (it only groups them in the arrangement; the audio goes where its output says), or take it out.
    #[serde(rename_all = "camelCase")]
    Folder {
        id: String,
        folder: Option<String>,
    },
    /// The notes kept with the session.
    #[serde(rename_all = "camelCase")]
    Notes {
        text: String,
    },
    /// A new version of a track: what it holds now is kept under the old one, and the new one starts as a copy of it.
    #[serde(rename_all = "camelCase")]
    PlaylistNew {
        track: String,
        name: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    PlaylistSwitch {
        track: String,
        id: String,
    },
    #[serde(rename_all = "camelCase")]
    PlaylistDelete {
        track: String,
        id: String,
    },
    /// Use a range of another version in the one the track plays. A take is never changed: the first part used starts a
    /// version made up of parts, the comp, and the ones after go into it.
    #[serde(rename_all = "camelCase")]
    Comp {
        track: String,
        from: String,
        start: u64,
        end: u64,
    },
}

/// How many versions a track keeps.
pub const MAX_VERSIONS: usize = 64;

/// The name of work that has none.
pub const UNTITLED: &str = "Untitled";

impl Studio {
    pub fn new() -> Self {
        Self {
            live: Live::new(fresh_session(UNTITLED), MemoryMedia::new()),
            history: History::default(),
            path: None,
            counter: 0,
            missing: Vec::new(),
            rev: 0,
            worked: 0,
            tones: Default::default(),
            pending: None,
            unsaved: false,
            recovery: None,
            sched: session_model::recovery::Scheduler::new(AUTOSAVE_MS),
        }
    }

    pub fn live(&self) -> Arc<Live> {
        self.live.clone()
    }

    pub(crate) fn media_ids(&self) -> Vec<String> {
        let g = self.live.lock();
        g.session.media.iter().map(|m| m.id.clone()).collect()
    }

    pub(crate) fn fresh_id(&mut self, prefix: &str) -> String {
        loop {
            self.counter += 1;
            let id = format!("{prefix}-{}", self.counter);
            let g = self.live.lock();
            let used = g.session.media.iter().any(|m| m.id == id)
                || g.session
                    .tracks
                    .iter()
                    .any(|t| t.id == id || t.clips.iter().any(|c| c.id == id))
                || g.session.scenes.iter().any(|x| {
                    x.id == id
                        || x.channels.iter().any(|c| c.track == id)
                        || x.groups.iter().any(|y| y.id == id)
                });
            if !used {
                return id;
            }
        }
    }

    /// Put files on new tracks, each at `at` (the start of the work when none is given). One undo step.
    pub fn import(&mut self, files: Vec<Prepared>, at: Option<u64>) -> CmdResult<()> {
        self.rev += 1;
        if files.is_empty() {
            return Err("there is nothing to import".into());
        }
        let mut commands = Vec::new();
        let mut names = Vec::new();
        for (k, f) in files.into_iter().enumerate() {
            let (mid, tid, cid) = (self.fresh_id("m"), self.fresh_id("t"), self.fresh_id("c"));
            let g_len = f.samples.len() / f.channels.max(1);
            // the clip may not reach past the end of the media measured the way the session measures it
            let avail = (f.frames as u128 * RATE as u128 / f.rate.max(1) as u128) as u64;
            let length = (g_len as u64).min(avail);
            if length == 0 {
                return Err(format!("{} holds no audio", f.name));
            }
            let (media_index, track_index, colour) = {
                let mut g = self.live.lock();
                g.media.insert(&mid, f.channels, &f.samples);
                let audio = g
                    .session
                    .tracks
                    .iter()
                    .filter(|t| t.kind == TrackKind::Audio)
                    .count();
                (
                    g.session.media.len() + k,
                    audio + k,
                    PALETTE[(audio + k) % PALETTE.len()],
                )
            };
            commands.push(Command::InsertMedia {
                index: media_index,
                media: Media {
                    id: mid.clone(),
                    path: f.path.clone(),
                    relative: None,
                    sample_rate: f.rate,
                    channels: f.channels.min(u16::MAX as usize) as u16,
                    frames: f.frames,
                    fingerprint: f.fingerprint.clone(),
                    recipe: None,
                },
            });
            commands.push(Command::InsertTrack {
                index: track_index,
                track: Track {
                    id: tid,
                    name: f.name.clone(),
                    kind: TrackKind::Audio,
                    channels: 2,
                    gain_db: 0.0,
                    pan: 0.0,
                    mute: false,
                    solo: false,
                    colour: Some(colour.into()),
                    folder: None,
                    frozen: None,
                    place: None,
                    output: None,
                    sends: vec![],
                    strip: Default::default(),
                    clips: vec![Clip {
                        id: cid,
                        media: mid,
                        start: at.unwrap_or(0),
                        offset: 0,
                        length,
                        gain_db: 0.0,
                        fade_in: 0,
                        fade_out: 0,
                        mute: false,
                        reversed: false,
                    }],
                },
            });
            names.push(f.name);
        }
        let label = if names.len() == 1 {
            format!("Import {}", names[0])
        } else {
            format!("Import {} files", names.len())
        };
        let mut g = self.live.lock();
        self.history
            .exec(&mut g.session, &label, Command::Batch { commands })
    }

    /// Where recordings go once the session has a file: a folder beside it.
    pub fn recordings_beside_session(&self) -> Option<PathBuf> {
        self.path
            .as_deref()
            .and_then(Path::parent)
            .map(|d| d.join("Recordings"))
    }

    /// Check the armed tracks and name each take after its track.
    pub fn name_arms(
        &self,
        arms: Vec<crate::record::Arm>,
    ) -> CmdResult<Vec<(crate::record::Arm, String)>> {
        let g = self.live.lock();
        arms.into_iter()
            .map(|a| {
                let name = match &a.track {
                    Some(id) => g
                        .session
                        .tracks
                        .iter()
                        .find(|t| t.id == *id && t.kind == TrackKind::Audio)
                        .ok_or_else(|| format!("there is no audio track {id}"))
                        .and_then(|t| match t.frozen {
                            Some(_) => {
                                Err(format!("{} is frozen. Unfreeze it to record on it", t.name))
                            }
                            None => Ok(t.name.clone()),
                        })?,
                    None => "Recording".to_string(),
                };
                Ok((a, name))
            })
            .collect()
    }

    /// Put recorded takes on their tracks. One undo step.
    pub fn add_takes(&mut self, takes: Vec<Take>) -> CmdResult<()> {
        self.place("Record", takes)
    }

    /// Put a recording that began at `at` on its tracks, the way its shape asks. One undo step. Returns what the user should know.
    pub fn add_recording(
        &mut self,
        takes: Vec<Take>,
        at: u64,
        shape: Option<crate::record::Shape>,
    ) -> CmdResult<Vec<String>> {
        use crate::record::Shape;
        use session_model::comp;
        let Some(shape) = shape else {
            return self.add_takes(takes).map(|_| vec![]);
        };
        let s = self.live.lock().session.clone();
        let usable = |id: &Option<String>| {
            s.tracks.iter().any(|t| {
                Some(&t.id) == id.as_ref() && t.kind == TrackKind::Audio && t.frozen.is_none()
            })
        };
        if !takes.iter().all(|t| usable(&t.track)) {
            self.add_takes(takes)?;
            return Ok(vec![
                "a track that was recorded on is gone or frozen, so everything recorded was put on the timeline as it was made".into(),
            ]);
        }
        self.rev += 1;
        // what was recorded on each track, counted from the start of the recording
        let mut by_track: Vec<(String, Vec<Clip>)> = Vec::new();
        let mut media = Vec::new();
        for t in takes {
            let mid = self.fresh_id("m");
            let mut clips = t.clips(&mid);
            if clips.is_empty() {
                continue;
            }
            clips
                .iter_mut()
                .for_each(|c| c.start = c.start.saturating_sub(at));
            let f = t.audio;
            self.live
                .lock()
                .media
                .insert_frames(&mid, audio_timeline::stereo(f.channels, &f.samples));
            media.push(Command::InsertMedia {
                index: s.media.len() + media.len(),
                media: f.media(mid),
            });
            let track = t.track.unwrap_or_default();
            match by_track.iter_mut().find(|(id, _)| *id == track) {
                Some((_, v)) => v.append(&mut clips),
                None => by_track.push((track, clips)),
            }
        }
        // new clip ids, never one the session or this recording has used
        let mut last = self.counter;
        let mut new_id = || {
            let id = id_after(&s, "c", last);
            last = id[2..].parse().unwrap_or(last + 1);
            id
        };
        let mut commands = Vec::new();
        let mut playlists = s.playlists.clone();
        let mut notes = Vec::new();
        let mut most = 0;
        let (start, end) = shape.range();
        for (track, pieces) in &by_track {
            let t = s
                .tracks
                .iter()
                .find(|t| t.id == *track)
                .ok_or("there is no such track")?;
            let total = pieces.iter().map(|p| p.start + p.length).max().unwrap_or(0);
            let base = start - at; // where the range begins in the recording
                                   // everything recorded in one time round, laid over the clips the track had
                                   // with `own`, under ids of its own, as another version
            let mut pass = |k: u64, clips: &[Clip], own: bool| {
                let from = base + k * (end - start);
                let to = (from + end - start).min(total);
                // read past the range on both sides so the seams cross over
                let mut new = comp::section(pieces, from, to, &mut new_id);
                for c in &mut new {
                    let early = from.saturating_sub(c.start);
                    let late = c.start.saturating_sub(from);
                    let want = start + late;
                    if want >= early {
                        c.start = want - early;
                    } else {
                        // the range begins at the start of the timeline: nothing can come before it
                        let lose = early - want;
                        c.start = 0;
                        c.offset += lose;
                        c.length -= lose;
                        c.fade_in = c.fade_in.saturating_sub(lose);
                    }
                }
                let mut out = comp::replace(clips, new, start, start + (to - from), &mut new_id);
                for c in out
                    .iter_mut()
                    .filter(|c| own && clips.iter().any(|o| o.id == c.id))
                {
                    c.id = new_id();
                }
                out
            };
            if total <= base {
                notes.push(format!(
                    "{}: the recording stopped before its range began, so nothing was put on the track",
                    t.name
                ));
                continue;
            }
            let round = end - start;
            // a last time round that was only just begun is not a take
            let rounds = match shape {
                Shape::Punch { .. } => 1,
                Shape::Loop { .. } => {
                    let left = total % round;
                    (total / round + u64::from(left >= RATE as u64 / 2)).max(1)
                }
            };
            if rounds == 1 {
                commands.extend(comp::set_clips(&s, track, pass(0, &t.clips, false))?);
                continue;
            }
            // what the track held is kept as a version, and each time round becomes one
            let had = playlists.iter().filter(|p| p.track == *track).count();
            if had == 0 && !t.clips.is_empty() {
                playlists.push(Playlist {
                    id: String::new(),
                    track: track.clone(),
                    name: "Original".into(),
                    clips: t.clips.clone(),
                    active: false,
                });
            }
            for p in playlists
                .iter_mut()
                .filter(|p| p.track == *track && p.active)
            {
                p.clips = t.clips.clone();
                p.active = false;
            }
            let have = playlists.iter().filter(|p| p.track == *track).count() as u64;
            let first = rounds.saturating_sub((MAX_VERSIONS as u64).saturating_sub(have).max(1));
            if first > 0 {
                notes.push(format!(
                    "{}: a track keeps up to {MAX_VERSIONS} versions, so the first {first} takes are only in the recorded file",
                    t.name
                ));
            }
            // the last one that is whole is the one that plays
            let active = (total / round).clamp(1, rounds) - 1;
            let active = active.max(first);
            let number = playlists
                .iter()
                .filter(|p| p.track == *track)
                .filter_map(|p| p.name.strip_prefix("Take ")?.parse::<u64>().ok())
                .max()
                .unwrap_or(0);
            let old: Vec<Clip> = t.clips.clone();
            for k in first..rounds {
                let clips = pass(k, &old, true);
                let on = k == active;
                playlists.push(Playlist {
                    id: String::new(),
                    track: track.clone(),
                    name: format!("Take {}", number + 1 + k),
                    clips: if on { vec![] } else { clips.clone() },
                    active: on,
                });
                if on {
                    commands.extend(comp::set_clips(&s, track, clips)?);
                }
            }
            most = most.max(rounds - first);
        }
        let blank = playlists.iter().filter(|p| p.id.is_empty()).count();
        if blank > 0 {
            let mut ids = fresh_ids(&s, "pl", self.counter, blank).into_iter();
            for p in playlists.iter_mut().filter(|p| p.id.is_empty()) {
                p.id = ids.next().unwrap_or_default();
            }
            commands.push(Command::SetPlaylists { playlists });
        }
        self.counter = last.max(self.counter) + 1;
        if commands.is_empty() {
            return Ok(notes);
        }
        media.extend(commands);
        let label = match shape {
            Shape::Punch { .. } => "Punch in".to_string(),
            Shape::Loop { .. } if most > 1 => format!("Record {most} takes"),
            Shape::Loop { .. } => "Record".to_string(),
        };
        let mut g = self.live.lock();
        self.history
            .exec(&mut g.session, &label, Command::Batch { commands: media })?;
        Ok(notes)
    }

    /// Put files on a track one after the other from `at`, or on tracks of their own when that one is gone or frozen.
    pub fn import_on(&mut self, files: Vec<Prepared>, track: &str, at: u64) -> CmdResult<()> {
        let label = match &files[..] {
            [f] => format!("Import {}", f.name),
            _ => format!("Import {} files", files.len()),
        };
        let mut start = at;
        let takes = files.into_iter().map(|audio| {
            let frames = (audio.samples.len() / audio.channels.max(1)) as u64;
            let take = Take {
                track: Some(track.into()),
                name: audio.name.clone(),
                audio,
                parts: vec![Part {
                    start,
                    offset: 0,
                    length: frames,
                }],
            };
            start += frames;
            take
        });
        let takes = takes.collect();
        self.place(&label, takes)
    }

    fn place(&mut self, label: &str, takes: Vec<Take>) -> CmdResult<()> {
        self.rev += 1;
        let mut commands = Vec::new();
        // tracks as they will be, so several takes on one track add up
        let mut tracks: Vec<Track> = self.live.lock().session.tracks.clone();
        let mut media_count = self.live.lock().session.media.len();
        let mut made: Vec<(String, String)> = Vec::new();
        for t in takes {
            let mid = self.fresh_id("m");
            let mut clips = t.clips(&mid);
            if clips.is_empty() {
                continue;
            }
            for c in &mut clips {
                c.id = self.fresh_id("c");
            }
            let f = t.audio;
            let audio = audio_timeline::stereo(f.channels, &f.samples);
            self.live.lock().media.insert_frames(&mid, audio);
            commands.push(Command::InsertMedia {
                index: media_count,
                media: Media {
                    id: mid.clone(),
                    path: f.path.clone(),
                    relative: None,
                    sample_rate: f.rate,
                    channels: f.channels.min(u16::MAX as usize) as u16,
                    frames: f.frames,
                    fingerprint: f.fingerprint.clone(),
                    recipe: None,
                },
            });
            media_count += 1;
            // the armed track, or the new track already made for this take's earlier file
            let wanted = t.track.clone().or_else(|| {
                made.iter()
                    .find(|(n, _)| *n == t.name)
                    .map(|(_, id)| id.clone())
            });
            if let Some(track) = wanted.and_then(|id| {
                tracks
                    .iter_mut()
                    .find(|x| x.id == id && x.kind == TrackKind::Audio && x.frozen.is_none())
            }) {
                for clip in clips {
                    commands.push(Command::InsertClip {
                        track: track.id.clone(),
                        index: track.clips.len(),
                        clip: clip.clone(),
                    });
                    track.clips.push(clip);
                }
            } else {
                let id = self.fresh_id("t");
                let audio = tracks.iter().filter(|x| x.kind == TrackKind::Audio).count();
                let track = Track {
                    id: id.clone(),
                    name: format!("Track {}", audio + 1),
                    kind: TrackKind::Audio,
                    channels: 2,
                    gain_db: 0.0,
                    pan: 0.0,
                    mute: false,
                    solo: false,
                    colour: Some(PALETTE[audio % PALETTE.len()].into()),
                    folder: None,
                    frozen: None,
                    place: None,
                    output: None,
                    sends: vec![],
                    strip: Default::default(),
                    clips,
                };
                made.push((t.name.clone(), id));
                commands.push(Command::InsertTrack {
                    index: audio,
                    track: track.clone(),
                });
                tracks.insert(audio, track);
            }
        }
        if commands.is_empty() {
            return Ok(());
        }
        let mut g = self.live.lock();
        self.history
            .exec(&mut g.session, label, Command::Batch { commands })
    }

    /// Apply one edit as one undo step.
    pub fn do_op(&mut self, op: Op) -> CmdResult<()> {
        self.rev += 1;
        let (label, cmd) = {
            let g = self.live.lock();
            let s = &g.session;
            match op.clone() {
                Op::Split { clip, at } => {
                    let id = id_after(s, "c", self.counter);
                    (
                        "Split clip".to_string(),
                        edit::split_clip(s, &clip, at, &id)?,
                    )
                }
                Op::Trim { clip, start, end } => {
                    ("Trim clip".into(), edit::trim_clip(s, &clip, start, end)?)
                }
                Op::Move { clip, start, track } => (
                    "Move clip".into(),
                    edit::move_clip(s, &clip, start, track.as_deref())?,
                ),
                Op::Duplicate { clip, at, track } => {
                    let id = id_after(s, "c", self.counter);
                    (
                        "Duplicate clip".into(),
                        edit::duplicate_clip(s, &clip, &id, at, track.as_deref())?,
                    )
                }
                Op::Delete { clip } => ("Delete clip".into(), edit::delete_clip(s, &clip)?),
                Op::Gain { clip, db } => (
                    format!("Clip gain {db:+.1} dB"),
                    edit::set_clip_gain(s, &clip, db.clamp(-150.0, 24.0))?,
                ),
                Op::Fades {
                    clip,
                    fade_in,
                    fade_out,
                } => (
                    "Clip fades".into(),
                    edit::set_clip_fades(s, &clip, fade_in, fade_out)?,
                ),
                Op::Mute { clip, mute } => (
                    if mute { "Mute clip" } else { "Unmute clip" }.into(),
                    edit::set_clip_mute(s, &clip, mute)?,
                ),
                Op::Reverse { clip } => ("Reverse clip".into(), edit::reverse_clip(s, &clip)?),
                Op::Freeze { id, on } => (
                    if on { "Freeze track" } else { "Unfreeze track" }.into(),
                    self.frozen(s, &id, on)?,
                ),
                Op::Crossfade {
                    first,
                    second,
                    length,
                } => (
                    "Crossfade".into(),
                    edit::crossfade(s, &first, &second, length)?,
                ),
                Op::AddTrack { name } => {
                    let id = id_after(s, "t", self.counter);
                    let audio = s
                        .tracks
                        .iter()
                        .filter(|t| t.kind == TrackKind::Audio)
                        .count();
                    let n = audio + 1;
                    let track = Track {
                        id,
                        name: name.unwrap_or_else(|| format!("Track {n}")),
                        kind: TrackKind::Audio,
                        channels: 2,
                        gain_db: 0.0,
                        pan: 0.0,
                        mute: false,
                        solo: false,
                        colour: Some(PALETTE[audio % PALETTE.len()].into()),
                        folder: None,
                        frozen: None,
                        place: None,
                        output: None,
                        sends: vec![],
                        strip: Default::default(),
                        clips: vec![],
                    };
                    (
                        "Add track".into(),
                        Command::InsertTrack {
                            index: audio,
                            track,
                        },
                    )
                }
                Op::SetTrack {
                    id,
                    name,
                    gain_db,
                    pan,
                    mute,
                    solo,
                } => {
                    let mut t = s
                        .tracks
                        .iter()
                        .find(|t| t.id == id)
                        .cloned()
                        .ok_or_else(|| format!("there is no track {id}"))?;
                    let label = match (&name, gain_db, pan, mute, solo) {
                        (Some(_), ..) => "Rename track",
                        (_, Some(_), ..) => "Track level",
                        (_, _, Some(_), ..) => "Track pan",
                        (_, _, _, Some(m), _) => {
                            if m {
                                "Mute track"
                            } else {
                                "Unmute track"
                            }
                        }
                        (_, _, _, _, Some(v)) => {
                            if v {
                                "Solo track"
                            } else {
                                "Unsolo track"
                            }
                        }
                        _ => "Change track",
                    };
                    if let Some(n) = name {
                        t.name = n;
                    }
                    if let Some(g) = gain_db {
                        t.gain_db = g.clamp(-150.0, 24.0);
                    }
                    if let Some(p) = pan {
                        t.pan = p.clamp(-1.0, 1.0);
                    }
                    if let Some(m) = mute {
                        t.mute = m;
                    }
                    if let Some(v) = solo {
                        t.solo = v;
                    }
                    (label.into(), linked(s, t))
                }
                Op::SetStrip { id, strip } => {
                    let mut t = s
                        .tracks
                        .iter()
                        .find(|t| t.id == id)
                        .cloned()
                        .ok_or_else(|| format!("there is no track {id}"))?;
                    t.strip = *strip;
                    ("Channel strip".into(), linked(s, t))
                }
                Op::SetPlace { id, place } => {
                    let mut t = (s.tracks.iter().find(|t| t.id == id).cloned())
                        .ok_or_else(|| format!("there is no track {id}"))?;
                    if t.kind == TrackKind::Master {
                        return Err("The master is where everything is heard, so it has no place in the room".into());
                    }
                    let label = match (&t.place, &place) {
                        (None, None) => return Ok(()),
                        (None, _) => "Place in the room",
                        (_, None) => "Take out of the room",
                        _ => "Move in the room",
                    };
                    // what moved it has nothing left to move
                    let mut commands = match place {
                        None => drop_lanes(s, |l| l.track == id && l.param.starts_with("space.")),
                        Some(_) => vec![],
                    };
                    t.place = place;
                    commands.push(Command::SetTrack { track: t });
                    (label.into(), Command::Batch { commands })
                }
                Op::SetListener { listener } => (
                    "Move the listener".into(),
                    Command::SetListener { listener },
                ),
                Op::StandingSave {
                    name,
                    id,
                    all,
                    frame,
                } => {
                    use session_model::space::stand;
                    let mut standings = s.standings.clone();
                    let name = name.map(|n| n.trim().to_string());
                    let label = if let Some(id) = id {
                        let x = (standings.iter_mut().find(|x| x.id == id))
                            .ok_or("there is no such position")?;
                        let name = name.unwrap_or_else(|| x.name.clone());
                        *x = stand(s, id, name, all, frame);
                        "Update position"
                    } else {
                        let kind = if all { "Room" } else { "Listener" };
                        let name = name.filter(|n| !n.is_empty()).unwrap_or_else(|| {
                            (1..)
                                .map(|k| format!("{kind} {k}"))
                                .find(|n| standings.iter().all(|x| x.name != *n))
                                .unwrap_or_default()
                        });
                        let id = id_after(s, "v", self.counter);
                        standings.push(stand(s, id, name, all, frame));
                        "Keep position"
                    };
                    (label.into(), Command::SetStandings { standings })
                }
                Op::StandingGo { id, frame, glide } => {
                    let x = (s.standings.iter().find(|x| x.id == id))
                        .ok_or("there is no such position")?;
                    let commands = session_model::space::go(s, x, frame, glide);
                    if commands.is_empty() {
                        return Ok(());
                    }
                    (format!("Go to {}", x.name), Command::Batch { commands })
                }
                Op::StandingRename { id, name } => {
                    let mut standings = s.standings.clone();
                    (standings.iter_mut().find(|x| x.id == id))
                        .ok_or("there is no such position")?
                        .name = name.trim().to_string();
                    let c = Command::SetStandings { standings };
                    ("Rename position".into(), c)
                }
                Op::StandingRemove { id } => {
                    let mut standings = s.standings.clone();
                    standings.retain(|x| x.id != id);
                    let c = Command::SetStandings { standings };
                    ("Delete position".into(), c)
                }
                Op::RemoveTrack { id } => {
                    if s.tracks
                        .iter()
                        .find(|t| t.id == id)
                        .is_none_or(|t| t.kind != TrackKind::Audio)
                    {
                        return Err("only audio tracks can be removed here".into());
                    }
                    // its automation and the versions it kept go with it
                    let mut commands = drop_lanes(s, |l| l.track == id);
                    if s.playlists.iter().any(|p| p.track == id) {
                        commands.push(Command::SetPlaylists {
                            playlists: s
                                .playlists
                                .iter()
                                .filter(|p| p.track != id)
                                .cloned()
                                .collect(),
                        });
                    }
                    commands.extend(release_keys(s, &id));
                    commands.extend(leave_groups(s, &id));
                    commands.push(Command::RemoveTrack { id });
                    (
                        "Delete track".into(),
                        if commands.len() == 1 {
                            commands.remove(0)
                        } else {
                            Command::Batch { commands }
                        },
                    )
                }
                Op::AddBus { name, fx } => {
                    let id = id_after(s, "b", self.counter);
                    let audio = s
                        .tracks
                        .iter()
                        .filter(|t| t.kind == TrackKind::Audio)
                        .count();
                    let buses = s.tracks.iter().filter(|t| t.kind == TrackKind::Bus).count();
                    let track = Track {
                        id,
                        name: name.unwrap_or_else(|| match fx {
                            None => format!("Bus {}", buses + 1),
                            Some(fx) => fx.name(s),
                        }),
                        kind: TrackKind::Bus,
                        channels: 2,
                        gain_db: 0.0,
                        pan: 0.0,
                        mute: false,
                        solo: false,
                        colour: Some(PALETTE[(buses + 4) % PALETTE.len()].into()),
                        folder: None,
                        frozen: None,
                        place: None,
                        output: None,
                        sends: vec![],
                        strip: fx.map(BusFx::strip).unwrap_or_default(),
                        clips: vec![],
                    };
                    (
                        "Add bus".into(),
                        Command::InsertTrack {
                            index: audio + buses,
                            track,
                        },
                    )
                }
                Op::RemoveBus { id } => {
                    if s.tracks
                        .iter()
                        .find(|t| t.id == id)
                        .is_none_or(|t| t.kind != TrackKind::Bus)
                    {
                        return Err("that is not a bus".into());
                    }
                    // tracks that went to the bus go to the master, its sends are dropped, its lanes go with it
                    let mut commands = Vec::new();
                    for t in s.tracks.iter().filter(|t| {
                        t.output.as_deref() == Some(id.as_str())
                            || t.sends.iter().any(|x| x.target == id)
                            || t.folder.as_deref() == Some(id.as_str())
                            || t.strip.keys().any(|k| k == id)
                    }) {
                        let mut n = t.clone();
                        n.strip.release_key(&id);
                        n.folder = n.folder.filter(|f| *f != id);
                        if n.output.as_deref() == Some(id.as_str()) {
                            n.output = None;
                        }
                        n.sends.retain(|x| x.target != id);
                        commands.push(Command::SetTrack { track: n });
                    }
                    let sent = session_model::automation::send(&id);
                    commands.extend(drop_lanes(s, |l| l.track == id || l.param == sent));
                    commands.extend(leave_groups(s, &id));
                    commands.push(Command::RemoveTrack { id });
                    ("Delete bus".into(), Command::Batch { commands })
                }
                Op::SetRoute { id, output } => {
                    let mut t = s
                        .tracks
                        .iter()
                        .find(|t| t.id == id)
                        .cloned()
                        .ok_or_else(|| format!("there is no track {id}"))?;
                    if t.kind == TrackKind::Master {
                        return Err("the master has nowhere to go".into());
                    }
                    if let Some(o) = &output {
                        if s.tracks
                            .iter()
                            .find(|x| x.id == *o)
                            .is_none_or(|x| x.kind != TrackKind::Bus)
                        {
                            return Err("a track can only go to a bus or the master".into());
                        }
                    }
                    t.output = output;
                    ("Change output".into(), Command::SetTrack { track: t })
                }
                Op::SetSend {
                    id,
                    target,
                    gain_db,
                    pre_fader,
                } => {
                    let mut t = s
                        .tracks
                        .iter()
                        .find(|t| t.id == id)
                        .cloned()
                        .ok_or_else(|| format!("there is no track {id}"))?;
                    if s.tracks
                        .iter()
                        .find(|x| x.id == target)
                        .is_none_or(|x| x.kind != TrackKind::Bus)
                    {
                        return Err("a send goes to a bus".into());
                    }
                    let label = if gain_db.is_some() {
                        "Send level"
                    } else {
                        "Send"
                    };
                    match t.sends.iter_mut().find(|x| x.target == target) {
                        Some(x) => {
                            if let Some(g) = gain_db {
                                x.gain_db = g.clamp(-150.0, 24.0);
                            }
                            if let Some(p) = pre_fader {
                                x.pre_fader = p;
                            }
                        }
                        None => t.sends.push(TrackSend {
                            target,
                            gain_db: gain_db.unwrap_or(-6.0).clamp(-150.0, 24.0),
                            pre_fader: pre_fader.unwrap_or(false),
                        }),
                    }
                    (label.into(), Command::SetTrack { track: t })
                }
                Op::RemoveSend { id, target } => {
                    let mut t = s
                        .tracks
                        .iter()
                        .find(|t| t.id == id)
                        .cloned()
                        .ok_or_else(|| format!("there is no track {id}"))?;
                    t.sends.retain(|x| x.target != target);
                    let param = session_model::automation::send(&target);
                    let mut commands = drop_lanes(s, |l| l.track == id && l.param == param);
                    commands.push(Command::SetTrack { track: t });
                    ("Remove send".into(), Command::Batch { commands })
                }
                Op::Lane {
                    track,
                    param,
                    points,
                } => match lane_edit(s, track, param, points, 0)? {
                    Some(c) => ("Automation".to_string(), c),
                    None => return Ok(()),
                },
                Op::Lanes { lanes } => {
                    let mut commands = Vec::new();
                    let mut new = 0;
                    for l in lanes {
                        let c = lane_edit(s, l.track, l.param, l.points, new)?;
                        new += matches!(c, Some(Command::InsertLane { .. })) as usize;
                        commands.extend(c);
                    }
                    if commands.is_empty() {
                        return Ok(());
                    }
                    ("Record automation".into(), Command::Batch { commands })
                }
                Op::AddMarker { name, frame, end } => {
                    let mut n = 1;
                    let id = loop {
                        let id = format!("k-{n}");
                        if !s.markers.iter().any(|m| m.id == id) {
                            break id;
                        }
                        n += 1;
                    };
                    let mut markers = s.markers.clone();
                    let name = name.unwrap_or_else(|| {
                        let alike = markers.iter().filter(|m| m.end.is_some() == end.is_some());
                        let kind = if end.is_some() { "Region" } else { "Marker" };
                        format!("{kind} {}", alike.count() + 1)
                    });
                    let label = if end.is_some() {
                        "Add region"
                    } else {
                        "Add marker"
                    };
                    markers.push(Marker {
                        id,
                        name,
                        frame,
                        end,
                    });
                    markers.sort_by_key(|m| m.frame);
                    (label.into(), Command::SetMarkers { markers })
                }
                Op::MoveMarker { id, frame, end } => {
                    let mut markers = s.markers.clone();
                    let m = markers
                        .iter_mut()
                        .find(|m| m.id == id)
                        .ok_or_else(|| "there is no such marker".to_string())?;
                    m.end = m.end.map(|e| end.unwrap_or(frame + (e - m.frame)));
                    m.frame = frame;
                    markers.sort_by_key(|m| m.frame);
                    ("Move marker".into(), Command::SetMarkers { markers })
                }
                Op::RenameMarker { id, name } => {
                    let mut markers = s.markers.clone();
                    markers
                        .iter_mut()
                        .find(|m| m.id == id)
                        .ok_or_else(|| "there is no such marker".to_string())?
                        .name = name;
                    ("Rename marker".into(), Command::SetMarkers { markers })
                }
                Op::RemoveMarker { id } => {
                    let mut markers = s.markers.clone();
                    markers.retain(|m| m.id != id);
                    ("Delete marker".into(), Command::SetMarkers { markers })
                }
                Op::Colour { id, colour } => {
                    let mut t = s
                        .tracks
                        .iter()
                        .find(|t| t.id == id)
                        .cloned()
                        .ok_or_else(|| format!("there is no track {id}"))?;
                    if let Some(c) = &colour {
                        let ok = c.len() == 7
                            && c.starts_with('#')
                            && c[1..].bytes().all(|b| b.is_ascii_hexdigit());
                        if !ok {
                            return Err("a colour is written #rrggbb".into());
                        }
                    }
                    t.colour = colour.map(|c| c.to_lowercase());
                    ("Track colour".into(), Command::SetTrack { track: t })
                }
                Op::Folder { id, folder } => {
                    let mut t = s
                        .tracks
                        .iter()
                        .find(|t| t.id == id)
                        .cloned()
                        .ok_or_else(|| format!("there is no track {id}"))?;
                    if t.kind == TrackKind::Master {
                        return Err("the master has no folder".into());
                    }
                    if let Some(f) = &folder {
                        if *f == id
                            || s.tracks
                                .iter()
                                .find(|x| x.id == *f)
                                .is_none_or(|x| x.kind != TrackKind::Bus)
                        {
                            return Err("a folder is a bus".into());
                        }
                    }
                    t.folder = folder;
                    ("Change folder".into(), Command::SetTrack { track: t })
                }
                Op::GroupNew { kind, tracks, name } => {
                    group_new(s, kind, &tracks, name, self.counter)?
                }
                Op::GroupSet {
                    id,
                    name,
                    colour,
                    members,
                    gain_db,
                    mute,
                    solo,
                    links,
                } => {
                    let mut groups = s.groups.clone();
                    let i = groups
                        .iter()
                        .position(|g| g.id == id)
                        .ok_or_else(|| format!("there is no group {id}"))?;
                    let mut g = groups[i].clone();
                    let what = match g.kind {
                        GroupKind::Vca => "VCA",
                        GroupKind::Link => "Link",
                    };
                    let label = match (gain_db, mute, solo, &members, &name) {
                        (Some(_), ..) => format!("{what} level"),
                        (_, Some(on), ..) => {
                            format!("{} {what}", if on { "Mute" } else { "Unmute" })
                        }
                        (_, _, Some(on), ..) => {
                            format!("{} {what}", if on { "Solo" } else { "Unsolo" })
                        }
                        (_, _, _, Some(_), _) => format!("{what} members"),
                        (_, _, _, _, Some(_)) => format!("Rename {what}"),
                        _ => format!("Change {what}"),
                    };
                    g.name = name.unwrap_or(g.name);
                    g.colour = colour.or(g.colour);
                    g.gain_db = gain_db.map_or(g.gain_db, |v| v.clamp(-150.0, 24.0));
                    g.mute = mute.unwrap_or(g.mute);
                    g.solo = solo.unwrap_or(g.solo);
                    g.links = links.unwrap_or(g.links);
                    if let Some(m) = members {
                        // a channel is linked in one place only: it leaves the link it was in
                        if g.kind == GroupKind::Link {
                            let own = groups.remove(i);
                            groups = session_model::groups::without(&groups, &m, Some(g.kind));
                            groups.insert(i.min(groups.len()), own);
                        }
                        g.members = m;
                    }
                    if let Some(x) = groups.iter_mut().find(|x| x.id == id) {
                        *x = g;
                    }
                    (label, Command::SetGroups { groups })
                }
                Op::GroupRemove { id } => {
                    let commands = session_model::groups::dissolve(s, &id)?;
                    ("Ungroup".into(), Command::Batch { commands })
                }
                Op::SceneSave { name, id } => {
                    let mut scenes = s.scenes.clone();
                    let name = name.map(|n| n.trim().to_string());
                    match id {
                        // keep the mixer under a scene that is there
                        Some(id) => {
                            let x = scenes
                                .iter_mut()
                                .find(|x| x.id == id)
                                .ok_or("there is no such scene")?;
                            let name = name.unwrap_or_else(|| x.name.clone());
                            *x = session_model::scenes::take(s, id, name);
                            ("Update scene".to_string(), Command::SetScenes { scenes })
                        }
                        None => {
                            let name = name.filter(|n| !n.is_empty()).unwrap_or_else(|| {
                                (1..)
                                    .map(|k| format!("Scene {k}"))
                                    .find(|n| scenes.iter().all(|x| x.name != *n))
                                    .unwrap_or_default()
                            });
                            let id = id_after(s, "s", self.counter);
                            scenes.push(session_model::scenes::take(s, id, name));
                            ("Keep scene".to_string(), Command::SetScenes { scenes })
                        }
                    }
                }
                Op::SceneRecall { id } => {
                    let x = s
                        .scenes
                        .iter()
                        .find(|x| x.id == id)
                        .ok_or("there is no such scene")?;
                    let commands = session_model::scenes::recall(s, x);
                    if commands.is_empty() {
                        return Ok(());
                    }
                    (format!("Recall {}", x.name), Command::Batch { commands })
                }
                Op::SceneRename { id, name } => {
                    let mut scenes = s.scenes.clone();
                    scenes
                        .iter_mut()
                        .find(|x| x.id == id)
                        .ok_or("there is no such scene")?
                        .name = name.trim().to_string();
                    ("Rename scene".into(), Command::SetScenes { scenes })
                }
                Op::SceneRemove { id } => {
                    let mut scenes = s.scenes.clone();
                    scenes.retain(|x| x.id != id);
                    ("Delete scene".into(), Command::SetScenes { scenes })
                }
                Op::Notes { text } => {
                    if text.chars().count() > 20_000 {
                        return Err("the notes are too long".into());
                    }
                    (
                        "Edit notes".into(),
                        Command::SetMeta {
                            name: s.name.clone(),
                            notes: text,
                            sample_rate: s.sample_rate,
                        },
                    )
                }
                Op::PlaylistNew { track, name } => {
                    let t = s
                        .tracks
                        .iter()
                        .find(|t| t.id == track && t.kind == TrackKind::Audio)
                        .ok_or("playlists belong to audio tracks")?;
                    let mut pls = s.playlists.clone();
                    let mine = pls.iter().filter(|p| p.track == track).count();
                    if mine >= MAX_VERSIONS {
                        return Err(format!("a track keeps up to {MAX_VERSIONS} versions"));
                    }
                    let ids = fresh_ids(s, "pl", self.counter, 2);
                    if mine == 0 {
                        pls.push(Playlist {
                            id: ids[0].clone(),
                            track: track.clone(),
                            name: "Playlist 1".into(),
                            clips: vec![],
                            active: true,
                        });
                    }
                    // the version the track held is kept with copies of its clips under fresh ids; the track goes on holding the originals as the new version
                    let clip_ids = fresh_ids(s, "c", self.counter, t.clips.len());
                    for p in pls.iter_mut().filter(|p| p.track == track && p.active) {
                        p.clips = t
                            .clips
                            .iter()
                            .zip(&clip_ids)
                            .map(|(c, id)| Clip {
                                id: id.clone(),
                                ..c.clone()
                            })
                            .collect();
                        p.active = false;
                    }
                    let new_id = ids[1].clone();
                    let label = name.unwrap_or_else(|| {
                        format!(
                            "Playlist {}",
                            pls.iter().filter(|p| p.track == track).count() + 1
                        )
                    });
                    pls.push(Playlist {
                        id: new_id,
                        track,
                        name: label,
                        clips: vec![],
                        active: true,
                    });
                    (
                        "New playlist".into(),
                        Command::SetPlaylists { playlists: pls },
                    )
                }
                Op::PlaylistSwitch { track, id } => {
                    let t = s
                        .tracks
                        .iter()
                        .find(|t| t.id == track && t.kind == TrackKind::Audio)
                        .ok_or("playlists belong to audio tracks")?;
                    let target = s
                        .playlists
                        .iter()
                        .find(|p| p.id == id && p.track == track)
                        .ok_or("there is no such playlist")?;
                    if target.active {
                        return Ok(());
                    }
                    let mut pls = s.playlists.clone();
                    for p in pls.iter_mut().filter(|p| p.track == track) {
                        if p.active {
                            p.clips = t.clips.clone();
                            p.active = false;
                        } else if p.id == id {
                            p.clips.clear();
                            p.active = true;
                        }
                    }
                    let mut commands: Vec<Command> = t
                        .clips
                        .iter()
                        .map(|c| Command::RemoveClip { id: c.id.clone() })
                        .collect();
                    for (i, c) in target.clips.iter().enumerate() {
                        commands.push(Command::InsertClip {
                            track: track.clone(),
                            index: i,
                            clip: c.clone(),
                        });
                    }
                    commands.push(Command::SetPlaylists { playlists: pls });
                    ("Switch playlist".into(), Command::Batch { commands })
                }
                Op::PlaylistDelete { track, id } => {
                    let target = s
                        .playlists
                        .iter()
                        .find(|p| p.id == id && p.track == track)
                        .ok_or("there is no such playlist")?;
                    if target.active {
                        return Err("switch to another version before deleting this one".into());
                    }
                    let mut pls = s.playlists.clone();
                    pls.retain(|p| p.id != id);
                    // one version left is the track itself: no list is kept
                    if pls.iter().filter(|p| p.track == track).count() == 1 {
                        pls.retain(|p| p.track != track);
                    }
                    (
                        "Delete playlist".into(),
                        Command::SetPlaylists { playlists: pls },
                    )
                }
                Op::Comp {
                    track,
                    from,
                    start,
                    end,
                } => {
                    let mut last = self.counter;
                    let mut new_id = || {
                        let id = id_after(s, "c", last);
                        last = id[2..].parse().unwrap_or(last + 1);
                        id
                    };
                    let name = s.playlists.iter().find(|p| p.id == from);
                    let label = format!("Use {}", name.map_or("version", |p| p.name.as_str()));
                    let cmd = session_model::comp::comp(s, &track, &from, start, end, &mut new_id)?;
                    let mine = || s.playlists.iter().filter(|p| p.track == track);
                    let taking = mine().any(|p| p.active && !p.name.starts_with("Comp"));
                    let cmd = match cmd {
                        Command::Batch { mut commands }
                            if taking && mine().count() < MAX_VERSIONS =>
                        {
                            // the take that was playing keeps its clips, so the comp has all its own
                            for c in &mut commands {
                                if let Command::InsertClip { clip, .. } = c {
                                    clip.id = new_id();
                                }
                            }
                            let number = mine().filter(|p| p.name.starts_with("Comp")).count() + 1;
                            let held = s.tracks.iter().find(|t| t.id == track);
                            let held = held.map(|t| t.clips.clone()).unwrap_or_default();
                            let mut playlists = s.playlists.clone();
                            for p in playlists
                                .iter_mut()
                                .filter(|p| p.track == track && p.active)
                            {
                                p.clips = held.clone();
                                p.active = false;
                            }
                            playlists.push(Playlist {
                                id: id_after(s, "pl", self.counter),
                                track: track.clone(),
                                name: format!("Comp {number}"),
                                clips: vec![],
                                active: true,
                            });
                            commands.push(Command::SetPlaylists { playlists });
                            Command::Batch { commands }
                        }
                        cmd => cmd,
                    };
                    (label, cmd)
                }
                Op::Tempo {
                    bpm,
                    numerator,
                    denominator,
                } => {
                    if !(20.0..=400.0).contains(&bpm)
                        || numerator == 0
                        || !matches!(denominator, 1 | 2 | 4 | 8 | 16)
                    {
                        return Err("that tempo or time signature is not valid".into());
                    }
                    let mut pts = s.tempo.clone();
                    match pts.first_mut() {
                        Some(p) => {
                            p.bpm = bpm;
                            p.numerator = numerator;
                            p.denominator = denominator;
                        }
                        None => pts.push(TempoPoint {
                            frame: 0,
                            bpm,
                            numerator,
                            denominator,
                        }),
                    }
                    ("Change tempo".into(), Command::SetTempo { points: pts })
                }
            }
        };
        self.counter += 1;
        let mut cmd = without_orphans(&self.live.lock().session, cmd);
        if let Op::Tempo { bpm, .. } = op {
            let mut commands = self.at_tempo(bpm)?;
            if !commands.is_empty() {
                commands.push(cmd);
                cmd = Command::Batch { commands };
            }
        }
        self.commit(&label, cmd)
    }

    /// Give an effect the file it plays through: the impulse response of a convolution reverb. One undo step.
    pub fn load_into(&mut self, track: &str, insert: &str, f: Prepared) -> CmdResult<()> {
        let id = self.fresh_id("m");
        self.rev += 1;
        let mut g = self.live.lock();
        let s = &g.session;
        let mut t = s
            .tracks
            .iter()
            .find(|t| t.id == track)
            .cloned()
            .ok_or_else(|| format!("there is no track {track}"))?;
        let x = (t.strip.rack.iter_mut())
            .find(|x| x.id == insert)
            .ok_or("that effect is no longer on the channel")?;
        let mut commands = Vec::new();
        // the same file is held once however many effects play through it
        let held = s
            .media
            .iter()
            .find(|m| m.path == f.path && m.fingerprint == f.fingerprint && g.media.contains(&m.id))
            .map(|m| m.id.clone());
        let label = format!("Impulse response {}", f.name);
        x.media = Some(held.clone().unwrap_or_else(|| id.clone()));
        if held.is_none() {
            commands.push(Command::InsertMedia {
                index: s.media.len(),
                media: Media {
                    id: id.clone(),
                    path: f.path,
                    relative: None,
                    sample_rate: f.rate,
                    channels: f.channels.min(u16::MAX as usize) as u16,
                    frames: f.frames,
                    fingerprint: f.fingerprint,
                    recipe: None,
                },
            });
        }
        commands.push(linked(s, t));
        if held.is_none() {
            g.media.insert(&id, f.channels, &f.samples);
        }
        drop(g);
        self.commit(&label, Command::Batch { commands })
    }

    /// See [`studio_ride`].
    pub fn ride(&self, what: Option<(String, String)>, value: Option<f64>) -> CmdResult<()> {
        let target = what.map(|(track, param)| Target { track, param });
        match (target, value) {
            (Some(target), Some(v)) => {
                let (lo, hi) = {
                    let g = self.live.lock();
                    session_model::automation::range(&g.session, &target.track, &target.param)?
                };
                if !v.is_finite() {
                    return Err("that is not a value".into());
                }
                self.live.ride(target, v.clamp(lo, hi));
            }
            (target, _) => self.live.let_go(target.as_ref()),
        }
        Ok(())
    }

    pub fn undo(&mut self) -> CmdResult<()> {
        self.rev += 1;
        self.history.undo(&mut self.live.lock().session)?;
        self.complete();
        Ok(())
    }

    pub fn redo(&mut self) -> CmdResult<()> {
        self.rev += 1;
        self.history.redo(&mut self.live.lock().session)?;
        self.complete();
        Ok(())
    }

    /// Start an empty session.
    /// Set or clear the loop range. It is saved with the work and marks it changed, but it is not an edit: no undo step.
    pub fn set_loop(&mut self, range: Option<(u64, u64)>) {
        let range = range.filter(|&(a, b)| b > a);
        self.live.lock().session.loop_range = range;
        self.live.set_loop(range);
        self.unsaved = true;
    }

    pub fn reset(&mut self) {
        self.rev += 1;
        self.live.let_go(None);
        self.unsaved = false;
        let mut g = self.live.lock();
        g.session = fresh_session("Untitled");
        g.media = MemoryMedia::new();
        drop(g);
        self.live.set_loop(None);
        self.history = History::default();
        self.path = None;
        self.missing.clear();
        self.counter = 0;
        self.forget_autosaves();
        self.note_path();
    }

    /// What was autosaved is in a file now, or was let go: a later crash must not bring it back. Work still being offered stays.
    fn forget_autosaves(&self) {
        if self.pending.is_none() {
            if let Some(r) = &self.recovery {
                r.clear_autosaves();
            }
        }
    }

    /// Take over a session opened elsewhere, keeping the `Live` the engine holds and without copying the audio.
    pub fn take_over(&mut self, opened: Studio) {
        self.live.swap_with(&opened.live);
        self.rev += 1;
        self.unsaved = false;
        self.history = History::default();
        self.path = opened.path.clone();
        self.missing = opened.missing.clone();
        self.counter = 0;
        self.forget_autosaves();
        self.note_path();
    }

    /// Save to `path`. Each file's place relative to the session file is recorded so the folder can be moved.
    pub fn save(&mut self, path: &Path) -> CmdResult<()> {
        let mut g = self.live.lock();
        if let Some(dir) = path.parent() {
            for m in g.session.media.iter_mut().filter(|m| m.recipe.is_none()) {
                m.relative = session_model::media::relative_to(Path::new(&m.path), dir);
            }
        }
        if let Some(stem) = path.file_stem() {
            g.session.name = stem.to_string_lossy().into_owned();
        }
        session_model::save(path, &g.session)?;
        drop(g);
        self.history.mark_saved();
        self.unsaved = false;
        self.path = Some(path.to_path_buf());
        self.forget_autosaves();
        self.note_path();
        Ok(())
    }

    /// Open a saved session: its media are read again (converted to the session rate); files that cannot be found are listed.
    #[cfg(test)]
    pub fn open(&mut self, path: &Path) -> CmdResult<()> {
        self.open_asking(path, &|_| Ok(()))
    }

    /// As [`Studio::open`]; `ask` hears of every file the session names before any is touched.
    pub fn open_asking(&mut self, path: &Path, ask: crate::session::Ask) -> CmdResult<()> {
        let session = session_model::load(path)?;
        ask(&mut session.media.iter().map(|m| m.path.as_str()))?;
        self.adopt(session, path.parent())?;
        self.lives_at(path);
        Ok(())
    }

    /// Take up a session that was read: its audio is read again, beside `base` where it is no longer where it was.
    pub fn adopt(&mut self, mut session: Session, base: Option<&Path>) -> CmdResult<()> {
        self.rev += 1;
        self.unsaved = false;
        if session.tracks.is_empty() {
            // a file from before the Studio had anything to do with it
            session.tracks = fresh_session(UNTITLED).tracks;
        }
        if session.tracks.iter().all(|t| t.kind != TrackKind::Master) {
            return Err("that session has no master track".into());
        }
        let (media, missing) = audio_timeline::load_media(&session, base);
        let looped = session.loop_range;
        let mut g = self.live.lock();
        g.session = session;
        g.media = media;
        drop(g);
        self.live.set_loop(looped);
        self.history = History::default();
        self.path = None;
        self.missing = missing;
        Ok(())
    }

    /// The file the work is in.
    pub fn lives_at(&mut self, path: &Path) {
        self.path = Some(path.to_path_buf());
        self.note_path();
    }

    /// The work is in no file, as when it comes back from a backup.
    pub fn not_in_a_file(&mut self) {
        self.path = None;
        self.unsaved = true;
        self.note_path();
    }

    /// Save the whole project: the Studio, and what the other pages are set to.
    pub fn save_project(
        &mut self,
        path: &Path,
        mut playback: session_model::Playback,
    ) -> CmdResult<()> {
        if let Some(dir) = path.parent() {
            playback.queue_relative = session_model::media::relative_queue(&playback.queue, dir);
        }
        {
            let mut g = self.live.lock();
            g.session.playback = playback;
            if g.session.id.is_empty() {
                g.session.id = crate::session::new_id();
            }
        }
        self.save(path)
    }

    // ------------------------------------------------------------------------------------------ autosave and recovery

    /// Look at what a previous run left in `dir`, then start watching this run. Called once at start-up.
    pub fn start_recovery(&mut self, dir: PathBuf) {
        let r = session_model::recovery::Recovery::new(dir);
        let found = match r.find() {
            Ok(Some(f)) => {
                crate::logging::log(&format!(
                    "studio recovery: found an autosave from {} (skipped {} damaged)",
                    f.saved_at, f.skipped
                ));
                Some(Pending {
                    path: f.marker.and_then(|m| m.path),
                    session: f.session,
                    saved_at: f.saved_at,
                })
            }
            Ok(None) => None,
            Err(e) => {
                crate::logging::log(&format!(
                    "studio recovery: could not look for an autosave: {e}"
                ));
                None
            }
        };
        if found.is_none() && r.was_interrupted() {
            r.clear_autosaves();
        }
        if let Err(e) = r.begin("studio", self.path.as_ref().and_then(|p| p.to_str())) {
            crate::logging::log(&format!("studio recovery: could not start watching: {e}"));
        }
        self.pending = found;
        self.recovery = Some(r);
    }

    /// Tell the crash marker where the session lives now, so recovered work knows where it was saved.
    fn note_path(&self) {
        if let Some(r) = &self.recovery {
            let _ = r.begin("studio", self.path.as_ref().and_then(|p| p.to_str()));
        }
    }

    /// The work from the last run, for the prompt: its name, size and when it was kept.
    pub fn pending_dto(&self) -> Option<StudioRecoveryDto> {
        let p = self.pending.as_ref()?;
        let audio: Vec<&Track> = p
            .session
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .collect();
        Some(StudioRecoveryDto {
            name: p.session.name.clone(),
            tracks: audio.len(),
            clips: audio.iter().map(|t| t.clips.len()).sum(),
            saved_at: p.saved_at,
            path: p.path.clone(),
            missing: p
                .session
                .media
                .iter()
                .filter(|m| m.recipe.is_none() && !Path::new(&m.path).is_file())
                .count(),
        })
    }

    /// Bring the recovered work back (its audio is read again from where the session says it is), or throw it away.
    pub fn resolve_recovery(&mut self, restore: bool) -> CmdResult<()> {
        let Some(p) = self.pending.take() else {
            return Ok(());
        };
        if restore {
            let parent = p
                .path
                .as_deref()
                .and_then(|x| Path::new(x).parent().map(Path::to_path_buf));
            let (media, missing) = audio_timeline::load_media(&p.session, parent.as_deref());
            let looped = p.session.loop_range;
            let mut g = self.live.lock();
            g.session = p.session;
            g.media = media;
            drop(g);
            self.live.set_loop(looped);
            self.history = History::default();
            self.path = p.path.map(PathBuf::from);
            self.missing = missing;
            self.unsaved = true;
            self.rev += 1;
        }
        if let Some(r) = &self.recovery {
            r.clear_autosaves();
        }
        self.note_path();
        Ok(())
    }

    /// Write an autosave if the work changed and the last one is old enough. Never touches the saved session file.
    pub fn autosave_tick(&mut self, now_ms: u64) {
        if self.pending.is_some() || !self.sched.due(now_ms, self.rev) {
            return;
        }
        let Some(r) = &self.recovery else { return };
        // an empty studio, or one that is in its file, has nothing worth keeping
        if !self.unsaved_work() {
            self.sched.done(now_ms, self.rev);
            return;
        }
        let session = self.live.lock().session.clone();
        match r.autosave(&session) {
            Ok(_) => self.sched.done(now_ms, self.rev),
            Err(e) => crate::logging::log(&format!("studio recovery: autosave failed: {e}")),
        }
    }

    /// True while there is work in the studio that is not in a saved file.
    pub fn unsaved_work(&self) -> bool {
        (self.history.is_dirty() || self.unsaved)
            && self
                .live
                .lock()
                .session
                .tracks
                .iter()
                .any(|t| t.kind == TrackKind::Audio)
    }

    /// Keep the unsaved work now, whatever the autosave clock says: the user is being asked about it, and the application may be
    /// ended before they answer.
    pub fn keep_now(&self) {
        if self.pending.is_some() {
            return;
        }
        if let Some(r) = &self.recovery {
            let session = self.live.lock().session.clone();
            let _ = r.autosave(&session);
        }
    }

    /// The application is closing normally. Saved or empty work needs no recovery; unsaved work is kept for the next start.
    pub fn end_recovery(&mut self) {
        let Some(r) = &self.recovery else { return };
        if self.pending.is_some() {
            return;
        }
        if self.unsaved_work() {
            let session = self.live.lock().session.clone();
            let _ = r.autosave(&session);
        } else {
            r.end();
        }
    }

    pub fn dto(&self) -> StudioDto {
        let g = self.live.lock();
        let s = &g.session;
        let end = s
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(|c| c.start + c.length)
            .max()
            .unwrap_or(0);
        StudioDto {
            name: s.name.clone(),
            sample_rate: s.sample_rate,
            tracks: s.tracks.clone(),
            groups: s.groups.clone(),
            scenes: s
                .scenes
                .iter()
                .map(|x| SceneDto {
                    id: x.id.clone(),
                    name: x.name.clone(),
                    current: session_model::scenes::recall(s, x).is_empty(),
                })
                .collect(),
            media: s.media.clone(),
            tempo: s.tempo.clone(),
            markers: s.markers.clone(),
            playlists: s.playlists.clone(),
            notes: s.notes.clone(),
            automation: s.automation.clone(),
            listener: s.listener,
            standings: s.standings.clone(),
            loop_range: s.loop_range,
            end,
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
            dirty: self.history.is_dirty() || self.unsaved,
            history: self
                .history
                .items()
                .into_iter()
                .map(|h| HistoryDto {
                    label: h.label,
                    done: h.done,
                })
                .collect(),
            path: self.path.as_ref().map(|p| p.display().to_string()),
            missing: self
                .missing
                .iter()
                .map(|(id, why)| MissingDto {
                    media: id.clone(),
                    reason: why.clone(),
                })
                .chain(
                    s.media
                        .iter()
                        .filter(|m| {
                            !g.media.contains(&m.id)
                                && !self.missing.iter().any(|(i, _)| *i == m.id)
                        })
                        .map(|m| MissingDto {
                            media: m.id.clone(),
                            reason: "not loaded".into(),
                        }),
                )
                .collect(),
        }
    }
}

/// The points of one lane.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LaneEdit {
    pub track: String,
    pub param: String,
    pub points: Vec<Point>,
}

/// How channels are put together.
#[derive(serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum GroupAs {
    /// They go through one bus: one strip and one fader on their sum.
    Bus,
    Vca,
    Link,
}

/// A track as it is to become, and the channels linked with it, as one edit.
fn linked(s: &Session, t: Track) -> Command {
    let mut all: Vec<Command> = session_model::groups::carry(s, t)
        .into_iter()
        .map(|track| Command::SetTrack { track })
        .collect();
    if all.len() == 1 {
        all.remove(0)
    } else {
        Command::Batch { commands: all }
    }
}

/// The edits that let go of a track as the key of others before it is deleted.
fn release_keys(s: &Session, id: &str) -> Vec<Command> {
    s.tracks
        .iter()
        .filter(|t| t.id != id)
        .filter_map(|t| {
            let mut strip = t.strip.clone();
            strip.release_key(id).then(|| {
                let mut track = t.clone();
                track.clips.clear();
                track.strip = strip;
                Command::SetTrack { track }
            })
        })
        .collect()
}

/// The edit that gives a lane its points: none when nothing changes. `new` lanes have been added before it in the same step.
fn lane_edit(
    s: &Session,
    track: String,
    param: String,
    mut points: Vec<Point>,
    new: usize,
) -> CmdResult<Option<Command>> {
    let (lo, hi) = session_model::automation::range(s, &track, &param)?;
    points.sort_by_key(|p| p.frame);
    points.dedup_by_key(|p| p.frame);
    for p in &mut points {
        p.value = p.value.clamp(lo, hi);
        if param == "mute" {
            p.value = p.value.round();
        }
    }
    let target = Target { track, param };
    let has = s.automation.iter().any(|l| l.target == target);
    Ok(match (has, points.is_empty()) {
        (false, true) => None,
        (true, true) => Some(Command::RemoveLane { target }),
        (true, false) => Some(Command::SetLanePoints { target, points }),
        (false, false) => Some(Command::InsertLane {
            index: s.automation.len() + new,
            lane: Lane { target, points },
        }),
    })
}

/// The edits that take away the automation lanes `gone` picks out.
fn drop_lanes(s: &Session, gone: impl Fn(&Target) -> bool) -> Vec<Command> {
    s.automation
        .iter()
        .filter(|l| gone(&l.target))
        .map(|l| Command::RemoveLane {
            target: l.target.clone(),
        })
        .collect()
}

/// An edit together with the end of the lanes it leaves without anything to move: those of effects that are gone from a rack.
fn without_orphans(s: &Session, cmd: Command) -> Command {
    fn strips<'a>(c: &'a Command, out: &mut Vec<&'a Track>) {
        match c {
            Command::SetTrack { track } => out.push(track),
            Command::Batch { commands } => commands.iter().for_each(|c| strips(c, out)),
            _ => {}
        }
    }
    let mut tracks = Vec::new();
    strips(&cmd, &mut tracks);
    let mut commands = drop_lanes(s, |l| {
        // of several edits of one track the last one stays
        l.param.starts_with("rack.")
            && (tracks.iter().rev().find(|t| t.id == l.track))
                .is_some_and(|t| session_model::rack::find(&t.strip.rack, &l.param).is_none())
    });
    if commands.is_empty() {
        return cmd;
    }
    commands.push(cmd);
    Command::Batch { commands }
}

/// The edit that takes a track out of its groups before it is deleted.
fn leave_groups(s: &Session, id: &str) -> Option<Command> {
    let groups = session_model::groups::without(&s.groups, &[id.to_string()], None);
    (groups != s.groups).then_some(Command::SetGroups { groups })
}

fn group_new(
    s: &Session,
    kind: GroupAs,
    tracks: &[String],
    name: Option<String>,
    counter: u64,
) -> CmdResult<(String, Command)> {
    let mut members: Vec<&Track> = Vec::new();
    for t in s.tracks.iter().filter(|t| tracks.contains(&t.id)) {
        if t.kind == TrackKind::Master {
            return Err("the master cannot be in a group".into());
        }
        members.push(t);
    }
    let least = if kind == GroupAs::Link { 2 } else { 1 };
    if members.len() < least {
        return Err(format!(
            "pick {} to group",
            if least == 2 {
                "at least two channels"
            } else {
                "a channel"
            }
        ));
    }
    let named = |base: &str| {
        let taken =
            |n: &str| s.tracks.iter().any(|t| t.name == n) || s.groups.iter().any(|g| g.name == n);
        (1..)
            .map(|k| format!("{base} {k}"))
            .find(|n| !taken(n))
            .unwrap_or_default()
    };
    let name = name.filter(|n| !n.trim().is_empty());
    if kind == GroupAs::Bus {
        let id = id_after(s, "b", counter);
        let buses = s.tracks.iter().filter(|t| t.kind == TrackKind::Bus).count();
        // where they all went already is where the group goes on to
        let onward = members[0].output.clone();
        let output = members
            .iter()
            .all(|t| t.output == onward)
            .then_some(onward)
            .flatten();
        let bus = Track {
            id: id.clone(),
            name: name.unwrap_or_else(|| named("Group")),
            kind: TrackKind::Bus,
            channels: 2,
            gain_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            colour: Some(PALETTE[(buses + 4) % PALETTE.len()].into()),
            folder: None,
            frozen: None,
            place: None,
            output,
            sends: vec![],
            strip: Default::default(),
            clips: vec![],
        };
        let mut commands = vec![Command::InsertTrack {
            index: s
                .tracks
                .iter()
                .position(|t| t.kind == TrackKind::Master)
                .unwrap_or(s.tracks.len()),
            track: bus,
        }];
        for t in members {
            let mut n = t.clone();
            n.clips.clear();
            n.output = Some(id.clone());
            if n.kind == TrackKind::Audio {
                n.folder = Some(id.clone());
            }
            commands.push(Command::SetTrack { track: n });
        }
        return Ok(("Group tracks".into(), Command::Batch { commands }));
    }
    let (kind, base, label) = if kind == GroupAs::Vca {
        (GroupKind::Vca, "VCA", "Add VCA")
    } else {
        (GroupKind::Link, "Link", "Link channels")
    };
    let members: Vec<String> = members.iter().map(|t| t.id.clone()).collect();
    let mut groups = if kind == GroupKind::Link {
        session_model::groups::without(&s.groups, &members, Some(kind))
    } else {
        s.groups.clone()
    };
    groups.push(session_model::Group {
        id: id_after(s, "g", counter),
        name: name.unwrap_or_else(|| named(base)),
        kind,
        colour: Some(PALETTE[(groups.len() + 2) % PALETTE.len()].into()),
        members,
        gain_db: 0.0,
        mute: false,
        solo: false,
        links: Default::default(),
    });
    Ok((label.into(), Command::SetGroups { groups }))
}

/// An effect a new bus comes with. Tracks send to it, and it returns only the effect.
#[derive(serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BusFx {
    Reverb,
    Delay,
    /// Heavy compression to blend in under the untouched tracks.
    Parallel,
}

impl BusFx {
    /// Its name, numbered when there is one already.
    fn name(self, s: &Session) -> String {
        let base = match self {
            Self::Reverb => "Reverb",
            Self::Delay => "Delay",
            Self::Parallel => "Parallel",
        };
        let taken = |n: &str| s.tracks.iter().any(|t| t.name == n);
        if !taken(base) {
            return base.into();
        }
        (2..)
            .map(|k| format!("{base} {k}"))
            .find(|n| !taken(n))
            .unwrap_or_default()
    }

    fn strip(self) -> session_model::Strip {
        let mut p = session_model::Strip::default();
        match self {
            Self::Reverb => {
                p.reverb.enabled = true;
                p.reverb.mix = 1.0;
            }
            Self::Delay => {
                p.delay.enabled = true;
                p.delay.mix = 1.0;
            }
            Self::Parallel => {
                p.comp.enabled = true;
                p.comp.threshold_db = -35.0;
                p.comp.ratio = 8.0;
                p.comp.attack_ms = 3.0;
                p.comp.release_ms = 100.0;
                p.comp.makeup_db = 8.0;
            }
        }
        p
    }
}

/// What an export is given in place of a file's path to mean the Studio's mix.
pub const MIX_INPUT: &str = "studio:mix";

/// The work as it stood when an export was asked for. It shares the audio but nothing else with the Studio, so playing and editing
/// go on while it is rendered.
pub struct Mix {
    pub name: String,
    session: Session,
    media: audio_timeline::MemoryMedia,
}

impl Studio {
    /// Take the mix for an export. A clip that would be heard but whose audio is not here stops it: a file with a hole is not the mix.
    pub fn mix(&self) -> CmdResult<Mix> {
        let g = self.live.lock();
        if audio_timeline::Timeline::new(&g.session).end() == 0 {
            return Err("The Studio has no clips to export".into());
        }
        for t in g.session.tracks.iter().filter(|t| !t.mute) {
            let gone = |id: &str| !g.media.contains(id);
            let part = |id: &str| {
                let m = g.session.media.iter().find(|m| m.id == id);
                m.and_then(|m| m.recipe.as_deref())
                    .is_some_and(|r| r.files().any(gone))
            };
            if (t.clips.iter()).any(|c| !c.mute && (gone(&c.media) || part(&c.media))) {
                return Err(format!(
                    "An audio file on track \"{}\" is missing. Find it again or mute the clip, then export",
                    t.name
                ));
            }
        }
        for t in g.session.tracks.iter().filter(|t| !t.mute) {
            let gone = |m: &String| !g.media.contains(m);
            if (t.strip.rack.iter()).any(|x| x.enabled && x.media.as_ref().is_some_and(gone)) {
                return Err(format!(
                    "The impulse response of the convolution reverb on \"{}\" is missing. Load it again or switch the effect off, then export",
                    t.name
                ));
            }
        }
        Ok(Mix {
            name: g.session.name.clone(),
            session: g.session.clone(),
            media: g.media.clone(),
        })
    }
}

impl Mix {
    /// What its files are called: the session's name and "mix", with nothing a file name cannot hold.
    pub fn file_name(&self) -> String {
        format!("{} mix", crate::stems::file_safe(&self.name, "Untitled"))
    }

    /// Whether the session reads its audio from this file, which an export may then not write over.
    pub fn reads(&self, path: &Path) -> bool {
        let same = |p: &Path| match (p.canonicalize(), path.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => p == path,
        };
        self.session.media.iter().any(|m| same(Path::new(&m.path)))
    }

    pub fn sample_rate(&self) -> u32 {
        self.session.sample_rate
    }

    /// Whether a track that is heard has a place in the room.
    pub fn has_places(&self) -> bool {
        (self.session.tracks.iter()).any(|t| t.place.is_some() && !t.mute)
    }

    /// The master output from the first frame to the end of the last clip and of the repeats and reverb that follow it, at the
    /// session's rate, in 32-bit float. What has a place is heard from there on headphones.
    pub fn render(
        &self,
        cancel: &std::sync::atomic::AtomicBool,
        progress: &mut dyn FnMut(f32),
    ) -> CmdResult<audio_types::AudioBuffer> {
        let mut out = audio_types::AudioBuffer::new(audio_types::AudioSpec::new(
            self.session.sample_rate,
            audio_types::ChannelLayout::Stereo,
        ));
        out.samples = self.render_as(2, cancel, progress, |line, memory, at, block| {
            line.render_with(&self.media, memory, at, block.as_chunks_mut().0)
        })?;
        Ok(out)
    }

    /// The same for the speakers of a layout: what has a place comes from there, and the rest from the front pair.
    pub fn render_for(
        &self,
        layout: audio_types::ChannelLayout,
        cancel: &std::sync::atomic::AtomicBool,
        progress: &mut dyn FnMut(f32),
    ) -> CmdResult<audio_types::AudioBuffer> {
        let dirs: Vec<_> = (layout.positions().iter())
            .map(|p| audio_spatial::model::speaker_direction(*p, layout))
            .map(|d| d.map(|d| (d.azimuth_deg, d.elevation_deg)))
            .collect();
        let mut out = audio_types::AudioBuffer::new(audio_types::AudioSpec::new(
            self.session.sample_rate,
            layout,
        ));
        out.samples = self.render_on(&dirs, [0, 1], cancel, progress)?;
        Ok(out)
    }

    /// Interleaved channels for speakers in these directions; `front` are the two that get what has no place.
    pub fn render_on(
        &self,
        speakers: &[Option<(f64, f64)>],
        front: [usize; 2],
        cancel: &std::sync::atomic::AtomicBool,
        progress: &mut dyn FnMut(f32),
    ) -> CmdResult<Vec<f32>> {
        let array = audio_timeline::Array::new(speakers)?;
        self.render_as(
            array.channels,
            cancel,
            progress,
            |line, memory, at, block| {
                line.render_speakers(&self.media, memory, at, &array, front, block)
            },
        )
    }

    fn render_as(
        &self,
        channels: usize,
        cancel: &std::sync::atomic::AtomicBool,
        progress: &mut dyn FnMut(f32),
        render: impl Fn(&audio_timeline::Timeline, &mut audio_timeline::Memory, u64, &mut [f32]),
    ) -> CmdResult<Vec<f32>> {
        let line = audio_timeline::Timeline::new(&self.session);
        let clips = line.end();
        let end = line.sound_end();
        let mut memory = audio_timeline::Memory::new();
        let mut samples: Vec<f32> = Vec::with_capacity(end as usize * channels);
        let mut block = vec![0.0f32; 4096 * channels];
        let mut at = 0;
        while at < end {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err("cancelled".into());
            }
            let n = ((end - at) as usize).min(4096);
            render(&line, &mut memory, at, &mut block[..n * channels]);
            samples.extend(&block[..n * channels]);
            at += n as u64;
            progress(at as f32 / end as f32);
        }
        // of what follows the last clip, keep what can be heard
        const SILENT: f32 = 1e-5; // -100 dBFS
        let heard = samples[clips as usize * channels..]
            .chunks_exact(channels)
            .rposition(|f| f.iter().any(|v| v.abs() > SILENT))
            .map_or(0, |k| k + 1);
        samples.truncate((clips as usize + heard) * channels);
        // and let it go gently
        let fade = heard.min(self.session.sample_rate as usize / 50);
        let from = samples.len() - fade * channels;
        for (k, f) in samples[from..].chunks_exact_mut(channels).enumerate() {
            let g = (fade - k) as f32 / (fade + 1) as f32;
            f.iter_mut().for_each(|v| *v *= g);
        }
        Ok(samples)
    }
}

/// `k` ids with the prefix that are all unused in the session, found from a starting number.
fn fresh_ids(s: &Session, prefix: &str, from: u64, k: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(k);
    let mut n = from;
    while out.len() < k {
        let id = id_after(s, prefix, n);
        n = id
            .rsplit('-')
            .next()
            .and_then(|x| x.parse().ok())
            .unwrap_or(n + 1);
        out.push(id);
    }
    out
}

/// An id with the prefix that is not used in the session, found from a starting number.
fn id_after(s: &Session, prefix: &str, from: u64) -> String {
    let mut n = from + 1;
    loop {
        let id = format!("{prefix}-{n}");
        let used = s.media.iter().any(|m| m.id == id)
            || s.tracks
                .iter()
                .any(|t| t.id == id || t.clips.iter().any(|c| c.id == id))
            || s.groups.iter().any(|g| g.id == id)
            // a scene may still speak of a channel that is gone: a new one must not be taken for it
            || s.scenes.iter().any(|x| {
                x.id == id
                    || x.channels.iter().any(|c| c.track == id)
                    || x.groups.iter().any(|g| g.id == id)
            })
            // and so may a kept position
            || (s.standings.iter()).any(|x| x.id == id || x.places.contains_key(&id))
            || s.playlists
                .iter()
                .any(|p| p.id == id || p.clips.iter().any(|c| c.id == id));
        if !used {
            return id;
        }
        n += 1;
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct HistoryDto {
    pub label: String,
    pub done: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MissingDto {
    pub media: String,
    pub reason: String,
}

/// A mixer scene, as the interface lists it.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SceneDto {
    pub id: String,
    pub name: String,
    /// The mixer stands as this scene has it.
    pub current: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StudioDto {
    pub name: String,
    pub sample_rate: u32,
    pub tracks: Vec<Track>,
    pub groups: Vec<session_model::Group>,
    pub scenes: Vec<SceneDto>,
    pub media: Vec<Media>,
    pub tempo: Vec<TempoPoint>,
    pub markers: Vec<Marker>,
    pub playlists: Vec<Playlist>,
    pub notes: String,
    pub automation: Vec<Lane>,
    pub listener: session_model::space::Listener,
    pub standings: Vec<session_model::space::Standing>,
    /// The loop range in session frames, when one is set.
    pub loop_range: Option<(u64, u64)>,
    /// The end of the last clip, in session frames.
    pub end: u64,
    pub can_undo: bool,
    pub can_redo: bool,
    pub dirty: bool,
    pub history: Vec<HistoryDto>,
    pub path: Option<String>,
    pub missing: Vec<MissingDto>,
}

/// What a project archive holds: the session and a copy of every audio file it uses, in one folder that can be moved or stored.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveDto {
    pub session: String,
    pub files: usize,
    pub bytes: u64,
}

fn safe_name(s: &str) -> String {
    let n: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let n = n.trim().trim_matches('.').to_string();
    if n.is_empty() {
        "Session".into()
    } else {
        n
    }
}

/// Copy the session and its media into `dir`. The media are found where the session says, or beside the saved session; a file that
/// cannot be found stops the archive (an archive with holes would be worse than none). The copy's paths point into the archive.
pub fn write_archive(
    mut session: Session,
    base: Option<&Path>,
    dir: &Path,
) -> CmdResult<ArchiveDto> {
    let media_dir = dir.join("media");
    std::fs::create_dir_all(&media_dir)
        .map_err(|e| format!("cannot create the archive folder: {e}"))?;
    let (mut files, mut bytes) = (0usize, 0u64);
    for m in session.media.iter_mut().filter(|m| m.recipe.is_none()) {
        let direct = PathBuf::from(&m.path);
        // the stored relative path may only lead into the session's folder, never out of it
        let beside = m
            .relative
            .as_deref()
            .and_then(|r| base.and_then(|b| session_model::media::join_relative(b, r)));
        let src = if direct.is_file() {
            direct
        } else if let Some(b) = beside.filter(|b| b.is_file()) {
            b
        } else {
            return Err(format!(
                "the audio file {} cannot be found, so the project cannot be archived",
                m.path
            ));
        };
        crate::commands::ensure_audio(&src)?;
        let name = format!(
            "{}_{}",
            m.id,
            safe_name(
                &src.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            )
        );
        let dest = media_dir.join(&name);
        bytes += std::fs::copy(&src, &dest)
            .map_err(|e| format!("cannot copy {}: {e}", src.display()))?;
        files += 1;
        m.path = dest.display().to_string();
        m.relative = Some(format!("media/{name}"));
    }
    let file = dir.join(format!("{}.vyom", safe_name(&session.name)));
    session_model::save(&file, &session)?;
    Ok(ArchiveDto {
        session: file.display().to_string(),
        files,
        bytes,
    })
}

// ------------------------------------------------------------------------------------------------ commands

/// Package the work for storage: a folder with the session and a copy of its audio.
#[tauri::command]
pub async fn studio_archive(state: State<'_, AppState>, dir: String) -> CmdResult<ArchiveDto> {
    let (session, base) = with_studio(&state, |s| {
        let g = s.live.lock();
        Ok((
            g.session.clone(),
            s.path
                .as_ref()
                .and_then(|p| p.parent().map(Path::to_path_buf)),
        ))
    })?;
    tauri::async_runtime::spawn_blocking(move || {
        write_archive(session, base.as_deref(), Path::new(&dir))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn with_studio<T>(
    state: &State<'_, AppState>,
    f: impl FnOnce(&mut Studio) -> CmdResult<T>,
) -> CmdResult<T> {
    let mut s = state
        .studio
        .lock()
        .map_err(|_| "studio lock poisoned".to_string())?;
    f(&mut s)
}

/// Loop playback over a range of the work, or no loop. The engine wraps at the end of the range exactly.
#[tauri::command]
pub async fn studio_set_loop(
    state: State<'_, AppState>,
    range: Option<(u64, u64)>,
) -> CmdResult<StudioDto> {
    with_studio(&state, |s| {
        s.set_loop(range);
        Ok(s.dto())
    })
}

/// Hold a setting at a value while a hand moves it, over whatever its lane says; no value lets it go, and no setting lets all go.
#[tauri::command]
pub async fn studio_ride(
    state: State<'_, AppState>,
    track: Option<String>,
    param: Option<String>,
    value: Option<f64>,
) -> CmdResult<()> {
    with_studio(&state, |s| s.ride(track.zip(param), value))
}

#[tauri::command]
pub async fn studio_state(state: State<'_, AppState>) -> CmdResult<StudioDto> {
    with_studio(&state, |s| Ok(s.dto()))
}

#[tauri::command]
pub async fn studio_import(
    state: State<'_, AppState>,
    paths: Vec<String>,
    at: Option<u64>,
    track: Option<String>,
) -> CmdResult<StudioDto> {
    let prepared = tauri::async_runtime::spawn_blocking(move || prepare_files(&paths))
        .await
        .map_err(|e| e.to_string())??;
    let dto = with_studio(&state, |s| {
        match track {
            Some(t) => s.import_on(prepared, &t, at.unwrap_or(0))?,
            None => s.import(prepared, at)?,
        }
        Ok(s.dto())
    })?;
    Ok(dto)
}

/// Load a file into an effect of a channel's rack.
#[tauri::command]
pub async fn studio_load_into(
    state: State<'_, AppState>,
    track: String,
    insert: String,
    path: String,
) -> CmdResult<StudioDto> {
    let f = tauri::async_runtime::spawn_blocking(move || prepare_file(&path))
        .await
        .map_err(|e| e.to_string())??;
    let dto = with_studio(&state, |s| {
        s.load_into(&track, &insert, f)?;
        Ok(s.dto())
    })?;
    Ok(dto)
}

#[tauri::command]
pub async fn studio_do(app: tauri::AppHandle, op: Op) -> CmdResult<StudioDto> {
    tauri::async_runtime::spawn_blocking(move || {
        with_studio(&app.state::<AppState>(), |s| {
            s.do_op(op)?;
            Ok(s.dto())
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn studio_undo(app: tauri::AppHandle) -> CmdResult<StudioDto> {
    tauri::async_runtime::spawn_blocking(move || {
        with_studio(&app.state::<AppState>(), |s| {
            s.undo()?;
            Ok(s.dto())
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn studio_redo(app: tauri::AppHandle) -> CmdResult<StudioDto> {
    tauri::async_runtime::spawn_blocking(move || {
        with_studio(&app.state::<AppState>(), |s| {
            s.redo()?;
            Ok(s.dto())
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// What a run that did not close cleanly left in the studio, for the interface to offer back.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StudioRecoveryDto {
    pub name: String,
    pub tracks: usize,
    pub clips: usize,
    /// Unix seconds when the autosave was written.
    pub saved_at: u64,
    /// Where the session was saved before, if it ever was.
    pub path: Option<String>,
    /// Audio files the session refers to that are no longer where it says.
    pub missing: usize,
}

#[tauri::command]
pub async fn studio_recovery_pending(
    state: State<'_, AppState>,
) -> CmdResult<Option<StudioRecoveryDto>> {
    with_studio(&state, |s| Ok(s.pending_dto()))
}

/// Restore the recovered work (its audio is read again from where the session says it is) or discard it.
#[tauri::command]
pub async fn studio_recovery_resolve(
    state: State<'_, AppState>,
    restore: bool,
) -> CmdResult<StudioDto> {
    let dto = with_studio(&state, |s| {
        s.resolve_recovery(restore)?;
        Ok(s.dto())
    })?;
    Ok(dto)
}

/// Peaks of a media file over frames `[from, to)` in `buckets` parts, as flat `min, max` pairs, for drawing a waveform.
#[tauri::command]
pub async fn studio_waveform(
    state: State<'_, AppState>,
    media: String,
    from: u64,
    to: u64,
    buckets: usize,
) -> CmdResult<Vec<f32>> {
    let live = with_studio(&state, |s| Ok(s.live()))?;
    let buckets = buckets.clamp(1, 65_536);
    tauri::async_runtime::spawn_blocking(move || {
        // a look at the whole of a long file takes a while: the player does not wait for it
        let audio = live.lock().media.clone();
        audio.peaks(&media, from, to, buckets)
    })
    .await
    .map_err(|e| e.to_string())
}

/// The peak of every track since the last call, linear, for the mixer's meters.
#[tauri::command]
pub async fn studio_levels(
    state: State<'_, AppState>,
) -> CmdResult<std::collections::HashMap<String, f32>> {
    let live = with_studio(&state, |s| Ok(s.live()))?;
    Ok(live.take_levels())
}

/// Make the engine play the studio's timeline (paused, at the start) unless it already is, and describe what it now holds.
#[tauri::command]
pub async fn studio_prepare(state: State<'_, AppState>) -> CmdResult<TrackDto> {
    let (live, name) = with_studio(&state, |s| {
        Ok((s.live(), s.live().lock().session.name.clone()))
    })?;
    let mut e = state
        .engine
        .lock()
        .map_err(|_| "engine lock poisoned".to_string())?;
    if !e.is_timeline() {
        e.load_timeline(live)?;
    }
    let mut dto = e
        .track()
        .map(TrackDto::from)
        .ok_or("the studio could not be loaded")?;
    dto.name = name;
    Ok(dto)
}

#[tauri::command]
pub async fn studio_new(state: State<'_, AppState>) -> CmdResult<StudioDto> {
    refuse_while_recording(&state)?;
    let dto = with_studio(&state, |s| {
        s.reset();
        Ok(s.dto())
    })?;
    reload_engine(&state);
    Ok(dto)
}

#[tauri::command]
pub async fn studio_save(state: State<'_, AppState>, path: String) -> CmdResult<StudioDto> {
    with_studio(&state, |s| {
        s.save(Path::new(&path))?;
        Ok(s.dto())
    })
}

#[tauri::command]
pub async fn studio_open(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<StudioDto> {
    refuse_while_recording(&state)?;
    let p = PathBuf::from(&path);
    // reading and converting every file takes a while: do it without holding anything the interface waits on
    let mut fresh = Studio::new();
    let opened = tauri::async_runtime::spawn_blocking(move || {
        fresh
            .open_asking(&p, &|named| crate::guard::ask_first(&app, &p, named))
            .map(|_| fresh)
    })
    .await
    .map_err(|e| e.to_string())??;
    let dto = with_studio(&state, |s| {
        s.take_over(opened);
        Ok(s.dto())
    })?;
    reload_engine(&state);
    Ok(dto)
}

/// The session must not be replaced while takes are being recorded into it.
pub(crate) fn refuse_while_recording(state: &State<'_, AppState>) -> CmdResult<()> {
    match state.recording.lock() {
        Ok(r) if r.is_none() => Ok(()),
        _ => Err("stop the recording first".into()),
    }
}

/// The engine is playing a timeline whose rate or content was replaced wholesale: load it again from the start.
pub(crate) fn reload_engine(state: &State<'_, AppState>) {
    let live = state.studio.lock().ok().map(|s| s.live());
    if let (Some(live), Ok(mut e)) = (live, state.engine.lock()) {
        if e.is_timeline() {
            let _ = e.load_timeline(live);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_timeline::MediaSource;

    /// Audio standing in for an imported file: `frames` frames of a ramp, stereo, at the session rate.
    fn prepared(name: &str, frames: usize) -> Prepared {
        let samples: Vec<f32> = (0..frames)
            .flat_map(|i| {
                let v = i as f32 / frames as f32;
                [v, -v]
            })
            .collect();
        Prepared {
            name: name.into(),
            path: format!("C:\\Audio\\{name}.wav"),
            rate: RATE,
            channels: 2,
            frames: frames as u64,
            fingerprint: None,
            samples,
        }
    }

    fn clips(s: &Studio) -> Vec<(String, u64, u64, u64)> {
        s.dto()
            .tracks
            .iter()
            .flat_map(|t| {
                t.clips
                    .iter()
                    .map(|c| (c.id.clone(), c.start, c.offset, c.length))
            })
            .collect()
    }

    #[test]
    fn importing_makes_a_track_and_one_undo_step_and_the_audio_is_readable() {
        let mut s = Studio::new();
        s.import(
            vec![prepared("Pink", 96_000), prepared("Brown", 48_000)],
            None,
        )
        .unwrap();
        let d = s.dto();
        assert_eq!(
            d.tracks
                .iter()
                .filter(|t| t.kind == TrackKind::Audio)
                .count(),
            2
        );
        assert_eq!(
            d.tracks.last().unwrap().kind,
            TrackKind::Master,
            "audio tracks come before the master"
        );
        assert_eq!(d.end, 96_000);
        assert_eq!(d.history.len(), 1, "two files, one step");
        let g = s.live.lock();
        let mut out = [[0.0f32; 2]; 4];
        g.media.read(&d.media[0].id, 48_000, &mut out);
        assert!((out[0][0] - 0.5).abs() < 1e-3 && (out[0][1] + 0.5).abs() < 1e-3);
        drop(g);
        s.undo().unwrap();
        assert!(
            s.dto().tracks.iter().all(|t| t.kind == TrackKind::Master) && s.dto().media.is_empty()
        );
        s.redo().unwrap();
        assert_eq!(s.dto().tracks.len(), 3);
    }

    #[test]
    fn files_go_on_a_track_one_after_the_other_in_one_step() {
        let mut s = Studio::new();
        s.import(vec![prepared("a", 48_000)], None).unwrap();
        let before = s.dto();
        let track = before.tracks[0].id.clone();
        let two = || vec![prepared("b", 1000), prepared("c", 500)];
        s.import_on(two(), &track, 60_000).unwrap();
        let d = s.dto();
        let at: Vec<_> = (d.tracks[0].clips.iter())
            .map(|c| (c.start, c.length))
            .collect();
        assert_eq!(at, [(0, 48_000), (60_000, 1000), (61_000, 500)]);
        s.undo().unwrap();
        assert_eq!(s.dto().tracks, before.tracks);
        // a track that is gone or frozen is left alone: they get one of their own
        s.do_op(Op::Freeze {
            id: track.clone(),
            on: true,
        })
        .unwrap();
        s.import_on(two(), &track, 0).unwrap();
        let d = s.dto();
        assert_eq!(d.tracks[0].clips.len(), 1);
        assert_eq!(d.tracks[1].clips.len() + d.tracks[2].clips.len(), 2);
    }

    #[test]
    fn every_edit_is_one_step_and_undoes_the_whole_session_back() {
        let mut s = Studio::new();
        s.import(vec![prepared("Take", 480_000)], None).unwrap();
        let start = s.dto();
        let clip = clips(&s)[0].0.clone();
        let track = s.dto().tracks[0].id.clone();
        s.do_op(Op::Split {
            clip: clip.clone(),
            at: 100_000,
        })
        .unwrap();
        assert_eq!(clips(&s).len(), 2);
        let right = clips(&s)[1].0.clone();
        s.do_op(Op::Move {
            clip: right.clone(),
            start: 200_000,
            track: None,
        })
        .unwrap();
        s.do_op(Op::Trim {
            clip: right.clone(),
            start: 210_000,
            end: 400_000,
        })
        .unwrap();
        s.do_op(Op::Gain {
            clip: right.clone(),
            db: -6.0,
        })
        .unwrap();
        s.do_op(Op::Fades {
            clip: right.clone(),
            fade_in: 480,
            fade_out: 960,
        })
        .unwrap();
        s.do_op(Op::Mute {
            clip: right.clone(),
            mute: true,
        })
        .unwrap();
        s.do_op(Op::Duplicate {
            clip: clip.clone(),
            at: 450_000,
            track: None,
        })
        .unwrap();
        s.do_op(Op::AddTrack {
            name: Some("Second".into()),
        })
        .unwrap();
        s.do_op(Op::SetTrack {
            id: track.clone(),
            name: None,
            gain_db: Some(-3.0),
            pan: Some(0.25),
            mute: None,
            solo: None,
        })
        .unwrap();
        s.do_op(Op::Tempo {
            bpm: 96.0,
            numerator: 6,
            denominator: 8,
        })
        .unwrap();
        s.do_op(Op::Delete { clip: right }).unwrap();
        assert_eq!(
            s.dto().history.len(),
            12,
            "the import and eleven edits, one step each"
        );
        assert!(
            s.do_op(Op::Split {
                clip: clip.clone(),
                at: 0
            })
            .is_err(),
            "a cut at the clip's edge is refused and leaves nothing behind"
        );
        assert!(s
            .do_op(Op::Trim {
                clip: clip.clone(),
                start: 10,
                end: 5
            })
            .is_err());
        assert_eq!(s.dto().history.len(), 12);
        for _ in 0..11 {
            s.undo().unwrap();
        }
        let back = s.dto();
        assert_eq!(
            (back.tracks, back.tempo),
            (start.tracks, start.tempo),
            "undo restores everything the edits changed"
        );
    }

    #[test]
    fn a_channel_strip_is_an_edit_that_undoes_saves_and_is_heard() {
        let mut s = Studio::new();
        s.import(vec![prepared("a", 48_000)], None).unwrap();
        let id = s.dto().tracks[0].id.clone();
        let heard = |s: &Studio| {
            let mut out = vec![[0.0f32; 2]; 4800];
            s.live().render(9600, &mut out);
            out
        };
        let before = heard(&s);
        // as the interface sends it
        let op = |balance: f64| {
            let mut strip = serde_json::to_value(session_model::Strip::default()).unwrap();
            strip["balance"] = balance.into();
            strip["comp"]["enabled"] = true.into();
            strip["comp"]["thresholdDb"] = (-50.0).into();
            serde_json::from_value::<Op>(
                serde_json::json!({ "op": "setStrip", "id": id, "strip": strip }),
            )
            .unwrap()
        };
        s.do_op(op(0.5)).unwrap();
        assert!(heard(&s) != before);
        let text = session_model::to_text(&s.live().lock().session).unwrap();
        assert_eq!(
            session_model::parse(&text).unwrap().tracks,
            s.dto().tracks,
            "the strip is saved with the work"
        );
        assert!(s.do_op(op(7.0)).is_err(), "out of range is refused");
        s.undo().unwrap();
        assert!(heard(&s) == before, "undo gives back the exact audio");
        assert!(s.dto().tracks[0].strip.is_default());
    }

    #[test]
    fn a_scene_is_kept_recalled_undone_and_saved_with_the_session() {
        let mut s = Studio::new();
        s.import(vec![prepared("a", 48_000), prepared("b", 48_000)], Some(0))
            .unwrap();
        let op = |v: serde_json::Value| serde_json::from_value::<Op>(v).unwrap();
        let render = |s: &Studio| {
            let mut out = vec![[0.0f32; 2]; 4800];
            s.live().render(0, &mut out);
            out
        };
        let id = s.dto().tracks[0].id.clone();
        let fader = |db: f64| serde_json::json!({ "op": "setTrack", "id": id, "gainDb": db, "pan": db / 24.0 });
        s.do_op(op(fader(-6.0))).unwrap();
        s.do_op(op(serde_json::json!({ "op": "sceneSave" })))
            .unwrap();
        let verse = render(&s);
        s.do_op(op(fader(-12.0))).unwrap();
        s.do_op(op(
            serde_json::json!({ "op": "sceneSave", "name": " Chorus " }),
        ))
        .unwrap();
        let chorus = render(&s);
        assert!(verse != chorus);
        let list = s.dto().scenes;
        let names: Vec<_> = list.iter().map(|x| (x.name.as_str(), x.current)).collect();
        assert_eq!(names, vec![("Scene 1", false), ("Chorus", true)]);

        let recall = |s: &mut Studio, k: usize| {
            s.do_op(op(
                serde_json::json!({ "op": "sceneRecall", "id": list[k].id }),
            ))
        };
        recall(&mut s, 0).unwrap();
        assert!(render(&s) == verse, "the sound of the first scene is back");
        let steps = s.dto().history.len();
        recall(&mut s, 0).unwrap();
        assert_eq!(s.dto().history.len(), steps, "nothing to do is no step");
        s.undo().unwrap();
        assert!(render(&s) == chorus);

        // keeping it again under the same scene, then a rename and a delete
        s.do_op(op(
            serde_json::json!({ "op": "sceneSave", "id": list[0].id }),
        ))
        .unwrap();
        assert!(s.dto().scenes[0].current && s.dto().scenes[0].name == "Scene 1");
        s.do_op(op(
            serde_json::json!({ "op": "sceneRename", "id": list[0].id, "name": "Verse" }),
        ))
        .unwrap();
        assert!(s
            .do_op(op(
                serde_json::json!({ "op": "sceneRename", "id": list[0].id, "name": "  " })
            ))
            .is_err());
        s.do_op(op(
            serde_json::json!({ "op": "sceneRemove", "id": list[1].id }),
        ))
        .unwrap();
        assert_eq!(s.dto().scenes.len(), 1);
        assert_eq!(s.dto().scenes[0].name, "Verse");
        assert!(recall(&mut s, 1).is_err());
    }

    /// RG-13: a loop is refused with a message that names the channel, and what plays goes on exactly as it was.
    #[test]
    fn gate_rg13_a_loop_is_refused_and_the_sound_goes_on() {
        let mut s = Studio::new();
        s.import(vec![prepared("a", 48_000)], Some(0)).unwrap();
        for n in ["Drums", "Room"] {
            s.do_op(Op::AddBus {
                name: Some(n.into()),
                fx: None,
            })
            .unwrap();
        }
        let id = |s: &Studio, i: usize| s.dto().tracks[i].id.clone();
        let (a, drums, room) = (id(&s, 0), id(&s, 1), id(&s, 2));
        let op = |v: serde_json::Value| serde_json::from_value::<Op>(v).unwrap();
        s.do_op(op(
            serde_json::json!({ "op": "setRoute", "id": a, "output": drums }),
        ))
        .unwrap();
        s.do_op(op(
            serde_json::json!({ "op": "setSend", "id": drums, "target": room }),
        ))
        .unwrap();
        let mut keyed = session_model::Strip::default();
        keyed.comp.key = Some(room.clone());
        let live = s.live();
        let block = |at: u64| {
            let mut out = vec![[0.0f32; 2]; 480];
            live.render(at, &mut out);
            out
        };
        let whole: Vec<_> = (0..12).map(|b| block(b * 480)).collect();
        assert!(whole[5].iter().any(|f| f[0] != 0.0));
        let before = s.dto();
        for (b, v) in [
            serde_json::json!({ "op": "setRoute", "id": room, "output": drums }),
            serde_json::json!({ "op": "setSend", "id": room, "target": drums }),
            serde_json::json!({ "op": "setStrip", "id": a, "strip": keyed }),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(block(b as u64 * 480) == whole[b]);
            let e = s.do_op(op(v)).unwrap_err();
            assert!(e.contains("loop"), "{e}");
            assert!(!e.contains(&drums) && !e.contains(&room), "no ids: {e}");
        }
        for b in 3..12 {
            assert!(block(b as u64 * 480) == whole[b], "block {b}");
        }
        assert_eq!(s.dto().tracks, before.tracks);
        assert_eq!(s.dto().history.len(), before.history.len());
    }

    #[test]
    fn a_key_is_an_edit_and_is_let_go_when_its_channel_is_deleted() {
        let mut s = Studio::new();
        s.import(["a", "b", "c"].map(|n| prepared(n, 48_000)).into(), Some(0))
            .unwrap();
        // the three tracks; the master comes after them
        let ids: Vec<String> = s.dto().tracks[..3].iter().map(|t| t.id.clone()).collect();
        let keyed = |id: &str, key: &str| {
            let mut strip = session_model::Strip::default();
            strip.comp.enabled = true;
            strip.comp.key = Some(key.into());
            strip.gate.enabled = true;
            serde_json::from_value::<Op>(
                serde_json::json!({ "op": "setStrip", "id": id, "strip": strip }),
            )
            .unwrap()
        };
        let strip = |s: &Studio, i: usize| s.dto().tracks[i].strip.clone();
        s.do_op(keyed(&ids[1], &ids[0])).unwrap();
        assert!(s.do_op(keyed(&ids[0], &ids[1])).is_err(), "a loop");
        assert!(s.do_op(keyed(&ids[1], &ids[1])).is_err(), "itself");
        let before = s.dto().tracks;
        // the compressor is off, not left to work on its own signal; the gate had no key and stays
        s.do_op(Op::RemoveTrack { id: ids[0].clone() }).unwrap();
        let after = strip(&s, 0);
        assert!(after.comp.key.is_none() && !after.comp.enabled && after.gate.enabled);
        s.undo().unwrap();
        assert_eq!(s.dto().tracks, before, "one undo brings both back");
        // the same with a bus
        s.do_op(Op::AddBus {
            name: None,
            fx: None,
        })
        .unwrap();
        let bus = s.dto().tracks[3].id.clone();
        s.do_op(keyed(&ids[2], &bus)).unwrap();
        s.do_op(Op::RemoveBus { id: bus }).unwrap();
        assert!(strip(&s, 2).comp.key.is_none() && !strip(&s, 2).comp.enabled);
        // linked channels take the key over, except the one that is the key
        s.do_op(Op::GroupNew {
            kind: GroupAs::Link,
            tracks: ids.clone(),
            name: None,
        })
        .unwrap();
        s.do_op(Op::SetStrip {
            id: ids[1].clone(),
            strip: Default::default(),
        })
        .unwrap();
        s.do_op(keyed(&ids[1], &ids[0])).unwrap();
        assert_eq!(strip(&s, 2).comp.key.as_ref(), Some(&ids[0]));
        assert_eq!(strip(&s, 0).comp.key, None);
    }

    #[test]
    fn an_effect_takes_its_lanes_with_it_and_undo_brings_both_back() {
        use session_model::rack::Insert;
        let mut s = Studio::new();
        s.import(vec![prepared("a", 48_000)], None).unwrap();
        let id = s.dto().tracks[0].id.clone();
        let rack = |s: &mut Studio, rack: Vec<Insert>| {
            let strip = Box::new(session_model::Strip {
                rack,
                ..Default::default()
            });
            let id = s.dto().tracks[0].id.clone();
            s.do_op(Op::SetStrip { id, strip })
        };
        s.do_op(Op::SceneSave {
            name: None,
            id: None,
        })
        .unwrap();
        rack(
            &mut s,
            vec![
                Insert::new("e-1", "filter"),
                Insert::new("e-2", "convolution"),
            ],
        )
        .unwrap();
        for param in ["rack.e-1.freq", "rack.e-2.mix", "gain"] {
            let points = vec![Point {
                frame: 0,
                value: 0.0,
                curve: session_model::Curve::Linear,
            }];
            s.do_op(Op::Lane {
                track: id.clone(),
                param: param.into(),
                points,
            })
            .unwrap();
        }
        assert_eq!(s.dto().automation.len(), 3);
        // in another place the effect keeps its lane; gone, it takes it along
        rack(
            &mut s,
            vec![
                Insert::new("e-2", "convolution"),
                Insert::new("e-1", "filter"),
            ],
        )
        .unwrap();
        assert_eq!(s.dto().automation.len(), 3);
        rack(&mut s, vec![Insert::new("e-2", "convolution")]).unwrap();
        assert_eq!(s.dto().automation.len(), 2);
        s.undo().unwrap();
        assert_eq!(s.dto().automation.len(), 3);

        // a scene from before the effects does the same
        let scene = s.dto().scenes[0].id.clone();
        s.do_op(Op::SceneRecall { id: scene }).unwrap();
        assert_eq!(s.dto().automation.len(), 1);
        s.undo().unwrap();

        // the file of a convolution is media of the session, held once
        s.load_into(&id, "e-2", prepared("hall", 4800)).unwrap();
        assert_eq!(s.dto().media.len(), 2);
        let media = |s: &Studio| s.dto().tracks[0].strip.rack[0].media.clone();
        assert_eq!(media(&s), Some(s.dto().media[1].id.clone()));
        s.load_into(&id, "e-2", prepared("hall", 4800)).unwrap();
        assert_eq!(s.dto().media.len(), 2);
        s.undo().unwrap();
        s.undo().unwrap();
        assert_eq!((media(&s), s.dto().media.len()), (None, 1));
        assert!(s.load_into(&id, "e-9", prepared("hall", 4800)).is_err());
        assert!(s.mix().is_ok());
    }

    #[test]
    fn a_recorded_pass_is_one_step_and_a_ride_is_held_until_let_go() {
        let mut s = Studio::new();
        s.import(vec![prepared("a", 48_000)], None).unwrap();
        let id = s.dto().tracks[0].id.clone();
        let edit = |param: &str, value: f64| LaneEdit {
            track: id.clone(),
            param: param.into(),
            points: vec![Point {
                frame: 0,
                value,
                curve: session_model::Curve::Linear,
            }],
        };
        s.do_op(Op::Lanes {
            lanes: vec![edit("gain", -6.0), edit("pan", 0.0), edit("fx.input", 99.0)],
        })
        .unwrap();
        assert_eq!(s.dto().automation.len(), 3);
        assert_eq!(s.dto().automation[2].points[0].value, 24.0);
        s.undo().unwrap();
        assert!(s.dto().automation.is_empty());
        s.redo().unwrap();

        let level = |s: &Studio| {
            let mut out = vec![[0.0f32; 2]; 480];
            s.live().render(24_000, &mut out);
            out[0][0]
        };
        let what = |p: &str| Some((id.clone(), p.to_string()));
        let lane = level(&s);
        s.ride(what("gain"), Some(0.0)).unwrap();
        assert!((level(&s) / lane - 10f32.powf(0.3)).abs() < 1e-3);
        s.ride(what("gain"), None).unwrap();
        assert_eq!(level(&s), lane);
        s.ride(what("fx.input"), Some(-60.0)).unwrap();
        assert!(level(&s) < lane * 0.01);
        s.ride(None, None).unwrap();
        assert_eq!(level(&s), lane);
        assert!(s.ride(what("nothing"), Some(1.0)).is_err());
        assert!(s.ride(what("gain"), Some(f64::NAN)).is_err());
    }

    #[test]
    fn channels_are_grouped_through_a_bus_under_a_vca_and_by_a_link() {
        let mut s = Studio::new();
        for _ in 0..4 {
            s.do_op(Op::AddTrack { name: None }).unwrap();
        }
        let ids: Vec<String> = s.dto().tracks[..4].iter().map(|t| t.id.clone()).collect();
        let op = |s: &mut Studio, v: serde_json::Value| s.do_op(serde_json::from_value(v).unwrap());
        // a bus group: both go through it and sit in its folder; deleting it sends them back to the master
        op(&mut s, serde_json::json!({ "op": "groupNew", "kind": "bus", "tracks": ids[..2], "name": "Drums" })).unwrap();
        let bus = s
            .dto()
            .tracks
            .iter()
            .find(|t| t.name == "Drums")
            .unwrap()
            .id
            .clone();
        assert!(s.dto().tracks[..2]
            .iter()
            .all(|t| t.output.as_ref() == Some(&bus) && t.folder.as_ref() == Some(&bus)));
        op(&mut s, serde_json::json!({ "op": "removeBus", "id": bus })).unwrap();
        assert!(s.dto().tracks[..2]
            .iter()
            .all(|t| t.output.is_none() && t.folder.is_none()));
        s.undo().unwrap();
        // a VCA over the bus and a track, and a link; a second link takes its channels out of the first
        op(
            &mut s,
            serde_json::json!({ "op": "groupNew", "kind": "vca", "tracks": [bus, ids[2]] }),
        )
        .unwrap();
        op(
            &mut s,
            serde_json::json!({ "op": "groupNew", "kind": "link", "tracks": ids[..3] }),
        )
        .unwrap();
        op(
            &mut s,
            serde_json::json!({ "op": "groupNew", "kind": "link", "tracks": ids[2..] }),
        )
        .unwrap();
        let g = s.dto().groups;
        assert_eq!(
            g.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(),
            ["VCA 1", "Link 1", "Link 2"]
        );
        assert_eq!(g[1].members, ids[..2]);
        op(
            &mut s,
            serde_json::json!({ "op": "setTrack", "id": ids[0], "gainDb": -3.0 }),
        )
        .unwrap();
        assert_eq!(s.dto().tracks[1].gain_db, -3.0);
        op(
            &mut s,
            serde_json::json!({ "op": "groupSet", "id": g[0].id, "gainDb": -5.0 }),
        )
        .unwrap();
        assert_eq!(s.dto().groups[0].gain_db, -5.0);
        // a deleted track leaves its groups; a link of one is no link
        op(
            &mut s,
            serde_json::json!({ "op": "removeTrack", "id": ids[3] }),
        )
        .unwrap();
        assert_eq!(s.dto().groups.len(), 2);
        s.undo().unwrap();
        assert_eq!(s.dto().groups.len(), 3);
        op(
            &mut s,
            serde_json::json!({ "op": "groupRemove", "id": g[0].id }),
        )
        .unwrap();
        assert_eq!(
            s.dto()
                .tracks
                .iter()
                .find(|t| t.id == ids[2])
                .unwrap()
                .gain_db,
            -5.0
        );
        // refused, and nothing is changed
        for bad in [
            serde_json::json!({ "op": "groupNew", "kind": "link", "tracks": [ids[0]] }),
            serde_json::json!({ "op": "groupNew", "kind": "vca", "tracks": ["master"] }),
            serde_json::json!({ "op": "groupSet", "id": g[1].id, "members": [ids[0]] }),
        ] {
            let was = s.dto().groups;
            assert!(op(&mut s, bad).is_err());
            assert_eq!(s.dto().groups, was);
        }
    }

    #[test]
    fn strips_and_sends_are_automated_and_lanes_go_with_what_they_move() {
        let point = |frame, value| session_model::Point {
            frame,
            value,
            curve: session_model::Curve::Linear,
        };
        let lane = |track: &str, param: &str, v: f64| Op::Lane {
            track: track.into(),
            param: param.into(),
            points: vec![point(0, 0.0), point(48_000, v)],
        };
        let mut s = Studio::new();
        s.import(vec![prepared("Take", 96_000)], None).unwrap();
        let track = s.dto().tracks[0].id.clone();
        s.do_op(Op::AddBus {
            name: None,
            fx: None,
        })
        .unwrap();
        let bus = s.dto().tracks[1].id.clone();
        let send = format!("send.{bus}");

        assert!(
            s.do_op(lane(&track, &send, -6.0)).is_err(),
            "there is no send to move yet"
        );
        s.do_op(Op::SetSend {
            id: track.clone(),
            target: bus.clone(),
            gain_db: Some(0.0),
            pre_fader: None,
        })
        .unwrap();
        s.do_op(lane(&track, &send, -6.0)).unwrap();
        s.do_op(lane(&track, "fx.eq.2.gain", 99.0)).unwrap();
        s.do_op(lane("master", "fx.input", -6.0)).unwrap();
        assert_eq!(
            s.dto().automation[1].points[1].value,
            24.0,
            "held to its range"
        );
        assert!(s.do_op(lane(&track, "fx.eq.2.nothing", 1.0)).is_err());

        // a send takes its lane with it, and undo brings both back
        let all = s.dto().automation;
        s.do_op(Op::RemoveSend {
            id: track.clone(),
            target: bus.clone(),
        })
        .unwrap();
        assert_eq!(s.dto().automation.len(), 2);
        s.undo().unwrap();
        assert_eq!(s.dto().automation.len(), all.len());
        // so does the bus it goes to, and a track that is automated can be deleted
        s.do_op(Op::RemoveBus { id: bus }).unwrap();
        assert_eq!(s.dto().automation.len(), 2);
        s.undo().unwrap();
        s.do_op(Op::RemoveTrack { id: track }).unwrap();
        assert_eq!(s.dto().automation.len(), 1, "the master's stays");
        s.undo().unwrap();
        assert_eq!(s.dto().automation.len(), all.len());
        assert_eq!(s.dto().tracks.len(), 3);
    }

    #[test]
    fn buses_sends_routes_lanes_and_markers_are_edits_that_undo_and_that_the_engine_hears() {
        let mut s = Studio::new();
        s.import(vec![prepared("Take", 96_000)], None).unwrap();
        let track = s.dto().tracks[0].id.clone();
        s.do_op(Op::AddBus {
            name: Some("Verb".into()),
            fx: None,
        })
        .unwrap();
        let bus = s
            .dto()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Bus)
            .unwrap()
            .id
            .clone();
        let order: Vec<_> = s.dto().tracks.iter().map(|t| t.kind).collect();
        assert_eq!(
            order,
            [TrackKind::Audio, TrackKind::Bus, TrackKind::Master],
            "a bus sits after the audio tracks and before the master"
        );

        // a send of -6 dB, post-fader, from the track to the bus: the master hears the track and its send, summed
        let live = s.live();
        let mut plain = vec![[0.0f32; 2]; 2];
        live.render(48_000, &mut plain);
        s.do_op(Op::SetSend {
            id: track.clone(),
            target: bus.clone(),
            gain_db: Some(-6.0206),
            pre_fader: Some(false),
        })
        .unwrap();
        let mut with_send = vec![[0.0f32; 2]; 2];
        live.render(48_000, &mut with_send);
        assert!(
            (with_send[0][0] - plain[0][0] * 1.5).abs() < 3e-3,
            "{plain:?} {with_send:?}"
        );
        assert!(
            s.do_op(Op::SetSend {
                id: track.clone(),
                target: "master".into(),
                gain_db: None,
                pre_fader: None
            })
            .is_err(),
            "a send goes to a bus only"
        );

        // the track goes to the bus instead of the master: its direct path is gone, the send still feeds the bus
        s.do_op(Op::SetRoute {
            id: track.clone(),
            output: Some(bus.clone()),
        })
        .unwrap();
        assert_eq!(s.dto().tracks[0].output.as_deref(), Some(bus.as_str()));
        s.do_op(Op::SetRoute {
            id: track.clone(),
            output: None,
        })
        .unwrap();

        // automation: the level of the track falls to silence, the master follows
        s.do_op(Op::RemoveSend {
            id: track.clone(),
            target: bus.clone(),
        })
        .unwrap();
        s.do_op(Op::Lane {
            track: track.clone(),
            param: "gain".into(),
            points: vec![
                session_model::Point {
                    frame: 0,
                    value: 0.0,
                    curve: session_model::Curve::Linear,
                },
                session_model::Point {
                    frame: 96_000,
                    value: -150.0,
                    curve: session_model::Curve::Linear,
                },
            ],
        })
        .unwrap();
        assert_eq!(s.dto().automation.len(), 1);
        let mut faded = vec![[0.0f32; 2]; 2];
        live.render(72_000, &mut faded);
        let mut level = vec![[0.0f32; 2]; 2];
        s.undo().unwrap();
        live.render(72_000, &mut level);
        assert!(
            faded[0][0].abs() < level[0][0].abs() * 0.5,
            "automation lowers the level late in the clip: {faded:?} {level:?}"
        );
        s.redo().unwrap();
        assert!(s
            .do_op(Op::Lane {
                track: track.clone(),
                param: "reverb".into(),
                points: vec![]
            })
            .is_err());
        s.do_op(Op::Lane {
            track: track.clone(),
            param: "gain".into(),
            points: vec![],
        })
        .unwrap();
        assert!(s.dto().automation.is_empty(), "no points removes the lane");

        // markers stay in order
        s.do_op(Op::AddMarker {
            name: None,
            frame: 48_000,
            end: None,
        })
        .unwrap();
        s.do_op(Op::AddMarker {
            name: Some("Start".into()),
            frame: 0,
            end: None,
        })
        .unwrap();
        let names: Vec<_> = s.dto().markers.iter().map(|m| m.name.clone()).collect();
        assert_eq!(names, ["Start", "Marker 1"]);
        let id = s.dto().markers[1].id.clone();
        s.do_op(Op::MoveMarker {
            id: id.clone(),
            frame: 10,
            end: None,
        })
        .unwrap();
        assert_eq!(s.dto().markers[1].frame, 10);
        s.do_op(Op::RemoveMarker { id }).unwrap();
        assert_eq!(s.dto().markers.len(), 1);

        // deleting the bus sends what went to it to the master and leaves a valid session
        s.do_op(Op::SetRoute {
            id: track.clone(),
            output: Some(bus.clone()),
        })
        .unwrap();
        s.do_op(Op::RemoveBus { id: bus.clone() }).unwrap();
        assert!(
            s.dto().tracks.iter().all(|t| t.kind != TrackKind::Bus)
                && s.dto().tracks[0].output.is_none()
        );
        s.undo().unwrap();
        assert_eq!(
            s.dto().tracks[0].output.as_deref(),
            Some(bus.as_str()),
            "undo brings the bus and the route back"
        );
    }

    #[test]
    fn the_loop_range_is_saved_with_the_work_and_comes_back() {
        let dir = std::env::temp_dir().join(format!("vyom-loop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Studio::new();
        s.import(vec![prepared("Take", 96_000)], None).unwrap();
        s.set_loop(Some((12_000, 48_000)));
        assert_eq!(s.dto().loop_range, Some((12_000, 48_000)));
        assert_eq!(s.live().loop_range(), Some((12_000, 48_000)));
        assert_eq!(s.dto().history.len(), 1, "the loop is not an edit");
        // a range may reach past the work, to record there
        s.set_loop(Some((48_000, 900_000)));
        assert_eq!(s.dto().loop_range, Some((48_000, 900_000)));
        s.set_loop(Some((300_000, 300_000)));
        assert_eq!(s.dto().loop_range, None);
        s.set_loop(Some((12_000, 48_000)));
        let file = dir.join("loop.vydsession");
        s.save(&file).unwrap();
        let mut t = Studio::new();
        t.open(&file).unwrap();
        assert_eq!(t.dto().loop_range, Some((12_000, 48_000)));
        assert_eq!(t.live().loop_range(), Some((12_000, 48_000)));
        t.reset();
        assert_eq!(t.dto().loop_range, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn colour_folder_notes_and_versions_of_a_track_are_edits_that_undo() {
        let mut s = Studio::new();
        s.import(vec![prepared("Take", 96_000)], None).unwrap();
        let track = s.dto().tracks[0].id.clone();
        s.do_op(Op::Colour {
            id: track.clone(),
            colour: Some("#AABBCC".into()),
        })
        .unwrap();
        assert_eq!(s.dto().tracks[0].colour.as_deref(), Some("#aabbcc"));
        assert!(s
            .do_op(Op::Colour {
                id: track.clone(),
                colour: Some("red".into())
            })
            .is_err());
        s.do_op(Op::AddBus {
            name: Some("Drums".into()),
            fx: None,
        })
        .unwrap();
        let bus = s
            .dto()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Bus)
            .unwrap()
            .id
            .clone();
        s.do_op(Op::Folder {
            id: track.clone(),
            folder: Some(bus.clone()),
        })
        .unwrap();
        assert_eq!(s.dto().tracks[0].folder.as_deref(), Some(bus.as_str()));
        assert!(
            s.do_op(Op::Folder {
                id: track.clone(),
                folder: Some(track.clone())
            })
            .is_err(),
            "a folder is a bus"
        );
        s.do_op(Op::Notes {
            text: "Tracked in room B".into(),
        })
        .unwrap();
        assert_eq!(s.dto().notes, "Tracked in room B");

        // versions: a second one starts as a copy; changing it leaves the first as it was; switching back brings the first back
        let clip = clips(&s)[0].0.clone();
        s.do_op(Op::PlaylistNew {
            track: track.clone(),
            name: Some("Alt".into()),
        })
        .unwrap();
        assert_eq!(s.dto().playlists.len(), 2);
        s.do_op(Op::Delete { clip }).unwrap();
        assert!(clips(&s).is_empty());
        let first = s
            .dto()
            .playlists
            .iter()
            .find(|p| !p.active)
            .unwrap()
            .id
            .clone();
        s.do_op(Op::PlaylistSwitch {
            track: track.clone(),
            id: first.clone(),
        })
        .unwrap();
        assert_eq!(clips(&s).len(), 1, "the first version is back");
        assert!(
            s.do_op(Op::PlaylistDelete {
                track: track.clone(),
                id: first.clone()
            })
            .is_err(),
            "the version in use is not deleted"
        );
        let other = s
            .dto()
            .playlists
            .iter()
            .find(|p| !p.active)
            .unwrap()
            .id
            .clone();
        s.do_op(Op::PlaylistSwitch {
            track: track.clone(),
            id: other.clone(),
        })
        .unwrap();
        assert!(clips(&s).is_empty(), "the alternate version has no clips");
        s.undo().unwrap();
        assert_eq!(clips(&s).len(), 1, "undo puts the first version back");
        // deleting the track takes its versions with it and leaves a valid session
        s.do_op(Op::RemoveTrack { id: track }).unwrap();
        assert!(s.dto().playlists.is_empty());
    }

    #[test]
    fn a_project_archive_holds_the_session_and_its_audio_and_opens_without_the_originals() {
        let root = std::env::temp_dir().join(format!("vyom-arch-{}", std::process::id()));
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let wav = src.join("tone.wav");
        let n = 24_000usize;
        let buf = audio_types::AudioBuffer {
            spec: audio_types::AudioSpec::new(RATE, audio_types::ChannelLayout::Stereo),
            samples: (0..n)
                .flat_map(|i| {
                    let v = 0.4 * (i as f32 * 0.05).sin();
                    [v, v]
                })
                .collect(),
        };
        audio_export::write_wav(&wav, &buf, audio_export::WavFormat::Float32, false).unwrap();
        let mut s = Studio::new();
        s.import(
            vec![prepare_file(&wav.display().to_string()).unwrap()],
            None,
        )
        .unwrap();
        let mut before = vec![[0.0f32; 2]; 2_000];
        s.live().render(1_000, &mut before);
        let session = s.live().lock().session.clone();
        let dest = root.join("archive");
        let made = write_archive(session, None, &dest).unwrap();
        assert_eq!(made.files, 1);
        assert!(made.bytes > 0 && dest.join("media").is_dir());
        // the originals go; the archive stands alone
        std::fs::remove_dir_all(&src).unwrap();
        let mut t = Studio::new();
        t.open(Path::new(&made.session)).unwrap();
        assert!(t.dto().missing.is_empty(), "every file is in the archive");
        let mut after = vec![[0.0f32; 2]; 2_000];
        t.live().render(1_000, &mut after);
        assert_eq!(before, after, "the archived work renders exactly the same");
        // an audio file that cannot be found stops the archive
        let mut broken = t.live().lock().session.clone();
        broken.media[0].path = root.join("gone.wav").display().to_string();
        broken.media[0].relative = None;
        assert!(write_archive(broken, None, &root.join("archive2")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_archive_never_copies_a_file_that_is_not_audio_or_lies_outside_the_project() {
        let root = std::env::temp_dir().join(format!("vyom-arch-leak-{}", std::process::id()));
        let project = root.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let wav = project.join("tone.wav");
        let buf = audio_types::AudioBuffer {
            spec: audio_types::AudioSpec::new(RATE, audio_types::ChannelLayout::Stereo),
            samples: vec![0.1; 4_800],
        };
        audio_export::write_wav(&wav, &buf, audio_export::WavFormat::Float32, false).unwrap();
        // a private file beside the project, which a session someone else wrote could name as its "media"
        let secret = root.join("secret.txt");
        std::fs::write(&secret, b"private key material").unwrap();
        let mut s = Studio::new();
        s.import(
            vec![prepare_file(&wav.display().to_string()).unwrap()],
            None,
        )
        .unwrap();
        let good = s.live().lock().session.clone();

        let mut direct = good.clone();
        direct.media[0].path = secret.display().to_string();
        let e = write_archive(direct, None, &root.join("a1")).unwrap_err();
        assert!(e.contains("not an audio file"), "{e}");
        assert!(
            !root
                .join("a1")
                .join("media")
                .read_dir()
                .unwrap()
                .any(|_| true),
            "nothing was copied"
        );

        let mut escaping = good.clone();
        escaping.media[0].path = root.join("gone.wav").display().to_string();
        escaping.media[0].relative = Some("../secret.txt".into());
        assert!(
            write_archive(escaping, Some(&project), &root.join("a2")).is_err(),
            "a relative path cannot leave the project folder"
        );
        assert!(!root
            .join("a2")
            .join("media")
            .read_dir()
            .unwrap()
            .any(|_| true));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn gate_rg06_a_saved_and_reopened_session_renders_identically_with_routing_automation_and_versions(
    ) {
        let root = std::env::temp_dir().join(format!("vyom-rg06-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let wav = root.join("tone.wav");
        let n = 96_000usize;
        let buf = audio_types::AudioBuffer {
            spec: audio_types::AudioSpec::new(RATE, audio_types::ChannelLayout::Stereo),
            samples: (0..n)
                .flat_map(|i| {
                    let v = 0.5 * (i as f32 * 0.031).sin();
                    [v, -v * 0.7]
                })
                .collect(),
        };
        audio_export::write_wav(&wav, &buf, audio_export::WavFormat::Float32, false).unwrap();
        let mut s = Studio::new();
        s.import(
            vec![
                prepare_file(&wav.display().to_string()).unwrap(),
                prepare_file(&wav.display().to_string()).unwrap(),
            ],
            None,
        )
        .unwrap();
        let (t1, t2) = (s.dto().tracks[0].id.clone(), s.dto().tracks[1].id.clone());
        s.do_op(Op::AddBus {
            name: Some("Verb".into()),
            fx: None,
        })
        .unwrap();
        let bus = s
            .dto()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Bus)
            .unwrap()
            .id
            .clone();
        s.do_op(Op::SetSend {
            id: t1.clone(),
            target: bus.clone(),
            gain_db: Some(-9.0),
            pre_fader: Some(true),
        })
        .unwrap();
        s.do_op(Op::SetRoute {
            id: t2.clone(),
            output: Some(bus.clone()),
        })
        .unwrap();
        s.do_op(Op::SetTrack {
            id: t2.clone(),
            name: None,
            gain_db: Some(-4.0),
            pan: Some(0.35),
            mute: None,
            solo: None,
        })
        .unwrap();
        s.do_op(Op::Lane {
            track: t1.clone(),
            param: "pan".into(),
            points: vec![
                session_model::Point {
                    frame: 0,
                    value: -1.0,
                    curve: session_model::Curve::Smooth,
                },
                session_model::Point {
                    frame: 80_000,
                    value: 1.0,
                    curve: session_model::Curve::Linear,
                },
            ],
        })
        .unwrap();
        let clip = clips(&s)[0].0.clone();
        s.do_op(Op::Split {
            clip: clip.clone(),
            at: 30_000,
        })
        .unwrap();
        s.do_op(Op::PlaylistNew {
            track: t1.clone(),
            name: None,
        })
        .unwrap();
        s.do_op(Op::AddMarker {
            name: Some("A".into()),
            frame: 1_000,
            end: None,
        })
        .unwrap();
        s.set_loop(Some((10_000, 60_000)));
        let render = |st: &Studio| {
            let mut out = vec![[0.0f32; 2]; 96_000];
            for k in 0..(96_000 / 4_000) {
                st.live()
                    .render(k as u64 * 4_000, &mut out[k * 4_000..(k + 1) * 4_000]);
            }
            out
        };
        let before = render(&s);
        assert!(
            before.iter().any(|f| f[0].abs() > 0.05),
            "there is sound to compare"
        );
        let file = root.join("round.vydsession");
        s.save(&file).unwrap();
        let mut t = Studio::new();
        t.open(&file).unwrap();
        assert_eq!(t.dto().tracks, s.dto().tracks);
        assert_eq!(t.dto().automation, s.dto().automation);
        assert_eq!(t.dto().playlists, s.dto().playlists);
        assert_eq!(t.dto().markers, s.dto().markers);
        assert_eq!(t.dto().loop_range, s.dto().loop_range);
        assert_eq!(
            render(&t),
            before,
            "the reopened work renders sample for sample the same"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_engine_renders_what_the_edits_say() {
        let mut s = Studio::new();
        s.import(vec![prepared("Take", 96_000)], None).unwrap();
        let clip = clips(&s)[0].0.clone();
        s.do_op(Op::Gain { clip, db: -6.0206 }).unwrap();
        let live = s.live();
        let mut out = vec![[0.0f32; 2]; 4];
        live.render(48_000, &mut out);
        // the ramp is 0.5 at the middle, the clip is 6 dB down: 0.25 on the left
        assert!((out[0][0] - 0.25).abs() < 2e-3, "{:?}", out[0]);
    }

    #[test]
    fn a_saved_session_reopens_the_same_and_reports_missing_files() {
        let dir = std::env::temp_dir().join(format!("vyom-studio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // a real file: a short stereo WAV written with the engine's own writer
        let wav = dir.join("tone.wav");
        let n = 24_000usize;
        let buf = audio_types::AudioBuffer {
            spec: audio_types::AudioSpec::new(RATE, audio_types::ChannelLayout::Stereo),
            samples: (0..n)
                .flat_map(|i| {
                    let v = 0.4 * (i as f32 * 0.05).sin();
                    [v, v]
                })
                .collect(),
        };
        audio_export::write_wav(&wav, &buf, audio_export::WavFormat::Float32, false).unwrap();

        let mut s = Studio::new();
        s.import(
            vec![prepare_file(&wav.display().to_string()).unwrap()],
            None,
        )
        .unwrap();
        let clip = clips(&s)[0].0.clone();
        s.do_op(Op::Split { clip, at: 8000 }).unwrap();
        let file = dir.join("work.vydsession");
        s.save(&file).unwrap();
        let before = s.dto();
        let mut first = vec![[0.0f32; 2]; 24_000];
        s.live().render(0, &mut first);

        let mut t = Studio::new();
        t.open(&file).unwrap();
        let after = t.dto();
        assert_eq!(after.tracks, before.tracks);
        assert!(after.missing.is_empty());
        let mut second = vec![[0.0f32; 2]; 24_000];
        t.live().render(0, &mut second);
        assert_eq!(
            first, second,
            "playback after reopening matches what was saved"
        );
        // the folder is moved: the media are found through the relative path
        let moved = std::env::temp_dir().join(format!("vyom-studio-moved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&moved);
        std::fs::rename(&dir, &moved).unwrap();
        let mut u = Studio::new();
        u.open(&moved.join("work.vydsession")).unwrap();
        assert!(
            u.dto().missing.is_empty(),
            "a moved project folder still finds its audio"
        );
        // and a missing file is reported, not fatal
        std::fs::remove_file(moved.join("tone.wav")).unwrap();
        let mut v = Studio::new();
        v.open(&moved.join("work.vydsession")).unwrap();
        assert_eq!(v.dto().missing.len(), 1);
        let _ = std::fs::remove_dir_all(moved);
    }

    // ------------------------------------------------------------------------------------------ autosave and recovery

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vyom-studio-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn autosaves(dir: &Path) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("autosave-")
            })
            .collect();
        v.sort();
        v
    }

    /// A studio with real edits in it: two tracks, a cut, a move, fades, a mute, a pan, a tempo change.
    fn worked(dir: &Path) -> Studio {
        let mut s = Studio::new();
        s.start_recovery(dir.to_path_buf());
        s.import(
            vec![prepared("Drums", 480_000), prepared("Bass", 240_000)],
            None,
        )
        .unwrap();
        let first = clips(&s)[0].0.clone();
        s.do_op(Op::Split {
            clip: first.clone(),
            at: 100_000,
        })
        .unwrap();
        let right = clips(&s).iter().find(|c| c.1 == 100_000).unwrap().0.clone();
        s.do_op(Op::Move {
            clip: right.clone(),
            start: 150_000,
            track: None,
        })
        .unwrap();
        s.do_op(Op::Fades {
            clip: right.clone(),
            fade_in: 480,
            fade_out: 960,
        })
        .unwrap();
        s.do_op(Op::Gain {
            clip: right.clone(),
            db: -4.5,
        })
        .unwrap();
        s.do_op(Op::Mute {
            clip: first,
            mute: true,
        })
        .unwrap();
        let track = s.dto().tracks[1].id.clone();
        s.do_op(Op::SetTrack {
            id: track,
            name: Some("Low end".into()),
            gain_db: Some(-3.0),
            pan: Some(-0.4),
            mute: None,
            solo: Some(true),
        })
        .unwrap();
        s.do_op(Op::Tempo {
            bpm: 96.0,
            numerator: 6,
            denominator: 8,
        })
        .unwrap();
        s
    }

    #[test]
    fn work_in_progress_comes_back_exactly_after_the_app_is_killed() {
        let dir = scratch("crash");
        let mut s = worked(&dir);
        s.autosave_tick(10_000);
        let before = s.dto();
        drop(s); // killed: no end_recovery

        let mut next = Studio::new();
        next.start_recovery(dir.clone());
        let offer = next.pending_dto().expect("the work is offered back");
        assert_eq!((offer.tracks, offer.clips), (2, 3));
        next.resolve_recovery(true).unwrap();
        let after = next.dto();
        assert_eq!(
            serde_json::to_string(&after.tracks).unwrap(),
            serde_json::to_string(&before.tracks).unwrap(),
            "every clip, fade, gain, mute, pan and track setting"
        );
        assert_eq!(
            serde_json::to_string(&after.tempo).unwrap(),
            serde_json::to_string(&before.tempo).unwrap()
        );
        assert_eq!(
            serde_json::to_string(&after.media).unwrap(),
            serde_json::to_string(&before.media).unwrap(),
            "the references to the original audio files"
        );
        assert!(after.dirty, "restored work is unsaved until it is saved");
        assert!(
            autosaves(&dir).is_empty(),
            "the recovered copies are cleared once restored"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_autosave_waits_for_a_change_and_for_its_interval() {
        let dir = scratch("interval");
        let mut s = worked(&dir);
        s.autosave_tick(0);
        assert_eq!(autosaves(&dir).len(), 1);
        s.autosave_tick(1_000);
        assert_eq!(autosaves(&dir).len(), 1, "nothing changed");
        let track = s.dto().tracks[0].id.clone();
        s.do_op(Op::SetTrack {
            id: track,
            name: None,
            gain_db: Some(-1.0),
            pan: None,
            mute: None,
            solo: None,
        })
        .unwrap();
        s.autosave_tick(2_000);
        assert_eq!(
            autosaves(&dir).len(),
            1,
            "changed, but the last autosave is too recent"
        );
        s.autosave_tick(3_000);
        assert_eq!(autosaves(&dir).len(), 2);
        for t in [7_000, 9_000, 12_000] {
            let id = s.dto().tracks[0].id.clone();
            s.do_op(Op::SetTrack {
                id,
                name: None,
                gain_db: Some(t as f64 / -10_000.0),
                pan: None,
                mute: None,
                solo: None,
            })
            .unwrap();
            s.autosave_tick(t);
        }
        assert_eq!(
            autosaves(&dir).len(),
            session_model::recovery::KEEP,
            "only the newest few are kept"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_newest_autosave_is_passed_over_for_the_one_before() {
        let dir = scratch("damaged");
        let mut s = worked(&dir);
        s.autosave_tick(0);
        let clip = clips(&s)[0].0.clone();
        s.do_op(Op::Delete { clip }).unwrap();
        s.autosave_tick(5_000);
        drop(s);
        let files = autosaves(&dir);
        assert_eq!(files.len(), 2);
        let newest = files.last().unwrap();
        let bytes = std::fs::read(newest).unwrap();
        std::fs::write(newest, &bytes[..bytes.len() / 2]).unwrap(); // cut off mid-write

        let mut next = Studio::new();
        next.start_recovery(dir.clone());
        assert_eq!(
            next.pending_dto()
                .expect("the earlier autosave is offered")
                .clips,
            3,
            "the state before the delete"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_normal_exit_keeps_unsaved_work_and_forgets_saved_work() {
        let dir = scratch("exit");
        let mut s = worked(&dir);
        s.autosave_tick(0);
        s.end_recovery(); // closed with unsaved edits
        let mut next = Studio::new();
        next.start_recovery(dir.clone());
        assert!(
            next.pending_dto().is_some(),
            "unsaved work survives a normal close"
        );
        next.resolve_recovery(false).unwrap();
        assert!(autosaves(&dir).is_empty(), "discarding clears it");

        let mut s = worked(&dir);
        s.save(&dir.join("Song.vydsession")).unwrap();
        s.end_recovery(); // closed with everything saved
        let mut next = Studio::new();
        next.start_recovery(dir.clone());
        assert!(
            next.pending_dto().is_none(),
            "nothing to recover after a save and a normal close"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the next launch would offer after a crash, with the studio left as it is.
    fn after_a_crash(dir: &Path) -> Option<StudioRecoveryDto> {
        let mut next = Studio::new();
        next.start_recovery(dir.to_path_buf());
        next.pending_dto()
    }

    #[test]
    fn work_that_was_saved_or_let_go_does_not_come_back() {
        // saved
        let dir = scratch("gone-saved");
        let mut s = worked(&dir);
        assert!(s.unsaved_work());
        s.autosave_tick(10_000);
        let song = dir.join("Song.vydsession");
        s.save(&song).unwrap();
        assert!(!s.unsaved_work());
        s.autosave_tick(900_000);
        assert!(after_a_crash(&dir).is_none(), "it is in its file");

        // discarded for a new session
        let dir = scratch("gone-new");
        let mut s = worked(&dir);
        s.keep_now();
        s.reset();
        assert!(!s.unsaved_work());
        s.autosave_tick(900_000);
        assert!(after_a_crash(&dir).is_none(), "it was discarded");

        // discarded for another session, after having been recovered once
        let dir = scratch("gone-open");
        let s = worked(&dir);
        s.keep_now();
        drop(s);
        let mut s = Studio::new();
        s.start_recovery(dir.clone());
        s.resolve_recovery(true).unwrap();
        assert!(s.unsaved_work());
        let mut other = Studio::new();
        other.open(&song).unwrap();
        s.take_over(other);
        assert!(
            !s.unsaved_work(),
            "the opened session is as it is in its file"
        );
        s.autosave_tick(900_000);
        assert!(after_a_crash(&dir).is_none());
    }

    #[test]
    fn work_the_user_is_asked_about_is_kept_until_they_answer() {
        let dir = scratch("asked");
        let s = worked(&dir);
        // the autosave clock has not come round yet
        s.keep_now();
        drop(s);
        assert!(after_a_crash(&dir).is_some());
    }

    #[test]
    fn recovering_never_touches_the_last_saved_session() {
        let dir = scratch("saved");
        let song = dir.join("Song.vydsession");
        let mut s = worked(&dir);
        s.save(&song).unwrap();
        let saved_bytes = std::fs::read(&song).unwrap();
        let clip = clips(&s)[1].0.clone();
        s.do_op(Op::Delete { clip }).unwrap();
        s.autosave_tick(10_000);
        drop(s);

        let mut next = Studio::new();
        next.start_recovery(dir.clone());
        let offer = next.pending_dto().unwrap();
        assert_eq!(
            offer.path.as_deref(),
            song.to_str(),
            "it knows where the work was saved before"
        );
        assert_eq!(
            offer.clips, 2,
            "the unsaved delete is in the recovered copy"
        );
        next.resolve_recovery(true).unwrap();
        assert_eq!(
            std::fs::read(&song).unwrap(),
            saved_bytes,
            "the saved file is exactly as it was"
        );
        assert_eq!(next.dto().path.as_deref(), song.to_str());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
