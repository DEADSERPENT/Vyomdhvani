//! The shared project and session model (milestone M1, ENG-02): one document that holds tracks, clips, routing, automation,
//! media and workspace state, so every workspace reads and writes the same thing. It holds no audio and no engine types;
//! the engine and the interface translate to and from it.
//!
//! Files are untrusted input. `parse` migrates older formats, then validates every field, reference and range before the
//! document is returned; `save` is atomic (write, flush, rename). Times on the timeline are frames at the session rate.
//!
//! Format history
//! * 1: the first release: queue, spatial mode, processing parameters, speaker array, HRTF choice (no tracks).
//! * 2: adds media, tracks with clips, sends and outputs, automation lanes, tempo map, markers, notes. The v1 fields move
//!   into `playback`.

pub mod automation;
pub mod backup;
pub mod comp;
pub mod edit;
pub mod freeze;
pub mod grid;
pub mod groups;
mod history;
pub mod instrument;
pub mod media;
mod migrate;
pub mod modulation;
pub mod rack;
pub mod recovery;
pub mod scenes;
pub mod space;
mod strip;
mod validate;

pub use groups::{Group, GroupKind, Links};
pub use history::{apply, Command, History, HistoryItem};
pub use migrate::migrate_text;
pub use scenes::{Scene, SceneChannel};
pub use strip::check as check_strip;
pub use strip::{
    Band, BandShape, ChannelDelay, ChannelEq, ChannelLimiter, ChannelReverb, Comp, Gate, Strip,
};
pub use validate::validate;

use serde::{Deserialize, Serialize};
use std::path::Path;

pub const FORMAT: &str = "vyomdhvani-session";
pub const VERSION: u32 = 2;
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub format: String,
    pub version: u32,
    /// Stable identity of the project across saves, backups and renames.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub saved_with: String,
    #[serde(default = "default_rate")]
    pub sample_rate: u32,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub media: Vec<Media>,
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// VCAs and linked channels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    /// Mixer settings kept under a name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scenes: Vec<Scene>,
    #[serde(default)]
    pub automation: Vec<Lane>,
    #[serde(default)]
    pub tempo: Vec<TempoPoint>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    /// Alternate versions of a track's clips. The playlist marked active is the one the track holds now (its own `clips` stay empty);
    /// the others keep their clips here until they are switched in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub playlists: Vec<Playlist>,
    /// The loop range in session frames, when one is set. Saved with the work; it is a transport setting, not an edit, so it has no undo step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_range: Option<(u64, u64)>,
    /// Where the listener is and which way they look.
    #[serde(default, skip_serializing_if = "space::Listener::is_default")]
    pub listener: space::Listener,
    /// Places to listen from and ways the room can stand, kept under a name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub standings: Vec<space::Standing>,
    /// The single-chain playback workspace: what a v1 session held.
    #[serde(default)]
    pub playback: Playback,
}

fn default_rate() -> u32 {
    48_000
}

impl Session {
    pub fn new(name: &str, saved_with: &str) -> Self {
        Self {
            format: FORMAT.into(),
            version: VERSION,
            id: String::new(),
            name: name.into(),
            saved_with: saved_with.into(),
            sample_rate: default_rate(),
            notes: String::new(),
            media: Vec::new(),
            tracks: Vec::new(),
            groups: Vec::new(),
            scenes: Vec::new(),
            automation: Vec::new(),
            tempo: vec![TempoPoint {
                frame: 0,
                bpm: 120.0,
                numerator: 4,
                denominator: 4,
            }],
            markers: Vec::new(),
            playlists: Vec::new(),
            loop_range: None,
            listener: space::Listener::default(),
            standings: Vec::new(),
            playback: Playback::default(),
        }
    }
}

/// The workspace state of the playback and spatial application. `mode` and `params` are the application's own JSON; the
/// application validates them, this crate only carries them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Playback {
    #[serde(default)]
    pub mode: serde_json::Value,
    #[serde(default)]
    pub params: serde_json::Value,
    #[serde(default)]
    pub queue: Vec<String>,
    /// Index of the loaded track, or -1.
    #[serde(default = "minus_one")]
    pub queue_index: i64,
    #[serde(default)]
    pub position_secs: f64,
    /// A custom speaker array as layout-file JSON text.
    #[serde(default)]
    pub layout: Option<String>,
    #[serde(default)]
    pub layout_bass_management: bool,
    /// `builtin:<id>`, a SOFA file path, or none for the generic HRTF.
    #[serde(default)]
    pub hrtf: Option<String>,
    /// For each queue entry, its path relative to the session file when it lies inside the session's folder (parallel to
    /// `queue`, possibly shorter). A moved project folder still finds its files through these.
    #[serde(default)]
    pub queue_relative: Vec<Option<String>>,
    /// The page that was open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
}

fn minus_one() -> i64 {
    -1
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            mode: serde_json::Value::Null,
            params: serde_json::Value::Null,
            queue: Vec::new(),
            queue_index: -1,
            position_secs: 0.0,
            layout: None,
            layout_bass_management: false,
            hrtf: None,
            queue_relative: Vec::new(),
            page: None,
        }
    }
}

/// A source file the session refers to. The absolute `path` is where it was last found; `relative` is its place relative
/// to the session file, tried first when the project is moved; `fingerprint` lets a relink confirm it is the same audio.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    pub id: String,
    pub path: String,
    #[serde(default)]
    pub relative: Option<String>,
    pub sample_rate: u32,
    pub channels: u16,
    /// Length in frames at the file's own rate; 0 when not yet known.
    #[serde(default)]
    pub frames: u64,
    #[serde(default)]
    pub fingerprint: Option<String>,
    /// Audio that an instrument plays and no file holds. Its `path` is empty and its rate is that of the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<Box<instrument::Recipe>>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TrackKind {
    Audio,
    Bus,
    Master,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub name: String,
    pub kind: TrackKind,
    #[serde(default = "two")]
    pub channels: u16,
    #[serde(default)]
    pub gain_db: f64,
    /// -1 hard left, 0 centre, +1 hard right.
    #[serde(default)]
    pub pan: f64,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    /// `#rrggbb`.
    #[serde(default)]
    pub colour: Option<String>,
    /// Id of the track (a bus) this one is grouped under in the interface; it carries no audio.
    #[serde(default)]
    pub folder: Option<String>,
    /// Where the track's signal goes: a bus or the master. None means the master.
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub sends: Vec<Send>,
    /// What happens to the signal before the fader.
    #[serde(default, skip_serializing_if = "Strip::is_default")]
    pub strip: Strip,
    #[serde(default)]
    pub clips: Vec<Clip>,
    /// While a track is frozen it plays what its clips and its strip came to when it was, and neither can be changed. This names that
    /// audio; it is worked out again when the session is opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<String>,
    /// Where the track is in the room. Without it, it is panned between left and right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<space::Place>,
}

fn two() -> u16 {
    2
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Send {
    /// A bus.
    pub target: String,
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub pre_fader: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub media: String,
    /// Where the clip starts on the timeline, in session frames.
    pub start: u64,
    /// Where in the source it starts, in session frames: editing never changes the source file.
    #[serde(default)]
    pub offset: u64,
    pub length: u64,
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub fade_in: u64,
    #[serde(default)]
    pub fade_out: u64,
    #[serde(default)]
    pub mute: bool,
    /// It plays its part of the source from the end to the start.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reversed: bool,
}

fn is_false(v: &bool) -> bool {
    !v
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Lane {
    pub target: Target,
    #[serde(default)]
    pub points: Vec<Point>,
}

/// What a lane controls: a parameter of a track (`gain`, `pan`, `mute`), a send (`send.<bus>`) or a number of its channel strip
/// (`fx.<section>.<name>`). The names are in [`automation`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub track: String,
    pub param: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Curve {
    Linear,
    Step,
    Smooth,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    pub frame: u64,
    pub value: f64,
    pub curve: Curve,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TempoPoint {
    pub frame: u64,
    pub bpm: f64,
    pub numerator: u8,
    pub denominator: u8,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub id: String,
    /// The audio track this is a version of.
    pub track: String,
    pub name: String,
    #[serde(default)]
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub active: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Marker {
    pub id: String,
    pub name: String,
    pub frame: u64,
    /// Where a region ends; a marker that names one place has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<u64>,
}

/// Read, migrate to the current format, and validate. Anything that fails here never reaches the application.
pub fn parse(text: &str) -> Result<Session, String> {
    let s = migrate_text(text)?;
    validate(&s)?;
    Ok(s)
}

/// Serialise in the canonical form used on disk.
pub fn to_text(s: &Session) -> Result<String, String> {
    validate(s)?;
    serde_json::to_string_pretty(s).map_err(|e| e.to_string())
}

/// Validate, then write atomically: the new text is written and flushed to a temporary file beside the target and renamed
/// over it, so a crash leaves either the old file or the new one, never half of one.
pub fn save(path: &Path, s: &Session) -> Result<String, String> {
    use std::io::Write;
    let text = to_text(s)?;
    let mut tmp_name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    tmp_name.push(".part");
    let tmp = path.with_file_name(tmp_name);
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("cannot save the session file: {e}")
    })?;
    Ok(text)
}

pub fn load(path: &Path) -> Result<Session, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read the session file: {e}"))?;
    if !meta.is_file() {
        return Err("that is not a file".into());
    }
    if meta.len() > MAX_BYTES {
        return Err("that file is too large to be a session".into());
    }
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("cannot read the session file: {e}"))?;
    parse(&text)
}
