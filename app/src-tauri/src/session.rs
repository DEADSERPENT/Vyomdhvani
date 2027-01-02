//! What the pages beside the Studio are set to, as versioned JSON: their half of a project (see [`crate::project`]).
//!
//! The document model, its validation and the migration of older formats live in the `session-model` crate. This module is
//! the application's view of it: the playback workspace (queue, spatial mode, processing parameters, speaker array, HRTF
//! choice) as the flat shape the interface uses. A session never holds audio. Files are untrusted input: the size is
//! capped, every field is range-checked, and paths are only ever stored, not followed, until the user plays them. Saves
//! are atomic. Format 1 files open and are written back as format 2.

use crate::dto::{ModeDto, ParamsDto};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[cfg(test)]
pub const FORMAT: &str = session_model::FORMAT;
#[cfg(test)]
pub const VERSION: u32 = session_model::VERSION;
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_QUEUE: usize = 2000;
const MAX_PATH_CHARS: usize = 1024;
const MAX_NAME_CHARS: usize = 128;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SessionFile {
    pub format: String,
    pub version: u32,
    /// Stable project identity; assigned on the first save and kept across saves.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub saved_with: String,
    pub mode: ModeDto,
    pub params: ParamsDto,
    #[serde(default)]
    pub queue: Vec<String>,
    /// Index of the track that was loaded, or -1.
    #[serde(default = "minus_one")]
    pub queue_index: i64,
    /// Playback position in seconds when the session was saved.
    #[serde(default)]
    pub position_secs: f64,
    /// A custom speaker array as layout-file JSON text, when one was in use.
    #[serde(default)]
    pub layout: Option<String>,
    #[serde(default)]
    pub layout_bass_management: bool,
    /// `builtin:<id>`, a SOFA file path, or none for the generic HRTF.
    #[serde(default)]
    pub hrtf: Option<String>,
}

fn minus_one() -> i64 {
    -1
}

/// Parse and validate session text of any known format. Anything that fails here never reaches the app state.
pub fn parse(text: &str) -> Result<SessionFile, String> {
    if text.len() as u64 > MAX_BYTES {
        return Err("that file is too large to be a session".into());
    }
    flat_from_model(&session_model::migrate_text(text)?)
}

/// The application's flat view of a session document: the playback workspace. A document with tracks is refused, not
/// stripped, because this version of the application has no timeline and would drop them on the next save.
pub fn flat_from_model(m: &session_model::Session) -> Result<SessionFile, String> {
    if !(m.tracks.is_empty()
        && m.media.is_empty()
        && m.automation.is_empty()
        && m.markers.is_empty())
    {
        return Err(
            "this session contains tracks, which this version of Vyomdhvani cannot open yet".into(),
        );
    }
    session_model::validate(m)?;
    let p = &m.playback;
    let mode: ModeDto = serde_json::from_value(p.mode.clone())
        .map_err(|e| format!("the session has an invalid spatial mode: {e}"))?;
    let params: ParamsDto = serde_json::from_value(p.params.clone())
        .map_err(|e| format!("the session has invalid settings: {e}"))?;
    let s = SessionFile {
        format: m.format.clone(),
        version: m.version,
        id: m.id.clone(),
        name: m.name.clone(),
        saved_with: m.saved_with.clone(),
        mode,
        params,
        queue: p.queue.clone(),
        queue_index: p.queue_index,
        position_secs: p.position_secs,
        layout: p.layout.clone(),
        layout_bass_management: p.layout_bass_management,
        hrtf: p.hrtf.clone(),
    };
    s.params
        .validate()
        .map_err(|e| format!("the session has invalid settings: {e}"))?;
    if s.queue.len() > MAX_QUEUE
        || s.name.chars().count() > MAX_NAME_CHARS
        || s.saved_with.chars().count() > MAX_NAME_CHARS
    {
        return Err("the session name is too long or the queue is too long".into());
    }
    for p in &s.queue {
        if p.is_empty() || p.chars().count() > MAX_PATH_CHARS || p.contains('\0') {
            return Err("the session contains an invalid file path".into());
        }
    }
    if let Some(text) = &s.layout {
        audio_spatial::layout_file::parse_layout(text)
            .map_err(|e| format!("the session's speaker array is invalid: {e}"))?;
    }
    Ok(s)
}

/// The document model for a flat session, with the given project id.
pub fn to_model(s: &SessionFile, id: String) -> Result<session_model::Session, String> {
    let mut m = session_model::Session::new(&s.name, &s.saved_with);
    m.id = id;
    m.playback = session_model::Playback {
        mode: serde_json::to_value(&s.mode).map_err(|e| e.to_string())?,
        params: serde_json::to_value(&s.params).map_err(|e| e.to_string())?,
        queue: s.queue.clone(),
        queue_index: s.queue_index,
        position_secs: s.position_secs,
        layout: s.layout.clone(),
        layout_bass_management: s.layout_bass_management,
        hrtf: s.hrtf.clone(),
        queue_relative: Vec::new(),
        page: None,
    };
    Ok(m)
}

/// Queue entries that no longer exist on disk, for the "missing files" notice.
pub fn missing_files(s: &SessionFile) -> Vec<String> {
    s.queue
        .iter()
        .filter(|p| !Path::new(p).is_file())
        .cloned()
        .collect()
}

/// Like `save`, but when it replaces an existing session file the file as it was is first kept as a new backup version.
/// A backup that cannot be made does not stop the save; the reason is returned beside the text.
#[cfg(test)]
pub fn save_with_backup(
    path: &Path,
    text: &str,
    backups: &session_model::backup::Backups,
) -> Result<(String, Option<String>), String> {
    let warning = keep_last(path, backups);
    save(path, text).map(|t| (t, warning))
}

/// Keep the version that a save is about to replace. What stood in the way of that is returned, and stops nothing.
pub fn keep_last(path: &Path, backups: &session_model::backup::Backups) -> Option<String> {
    let mut warning = None;
    if path.is_file() {
        match session_model::load(path) {
            Ok(old) => {
                if let Err(e) = backups.create(&old) {
                    warning = Some(format!("the previous version could not be backed up: {e}"));
                }
            }
            Err(e) => {
                warning = Some(format!(
                    "the existing file could not be read, so it was not backed up: {e}"
                ))
            }
        }
    }
    warning
}

/// A new project identity: the time and the process, which is unique enough for files on one person's machine.
pub fn new_id() -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("p-{t:x}-{:x}", std::process::id())
}

/// Validate, then write atomically in the current format. The project id of an existing file at `path` is kept.
/// Returns the text that was written.
#[cfg(test)]
pub fn save(path: &Path, text: &str) -> Result<String, String> {
    let s = parse(text)?;
    // the interface does not carry the id; a document parsed from it has none, or one derived from its text by migration
    let id = if !s.id.is_empty() && !s.id.starts_with("migrated-") {
        s.id.clone()
    } else {
        session_model::load(path)
            .ok()
            .map(|old| old.id)
            .filter(|i| !i.is_empty())
            .unwrap_or_else(new_id)
    };
    let mut m = to_model(&s, id)?;
    // files inside the session's own folder are also stored relative to it, so the folder can be moved
    if let Some(dir) = path.parent() {
        m.playback.queue_relative = session_model::media::relative_queue(&m.playback.queue, dir);
    }
    session_model::save(path, &m)
}

/// Whether the files that a session names may be looked at.
pub type Ask<'a> = &'a dyn Fn(&mut dyn Iterator<Item = &str>) -> Result<(), String>;

#[cfg(test)]
pub fn load(path: &Path) -> Result<SessionFile, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read the session file: {e}"))?;
    if !meta.is_file() {
        return Err("that is not a file".into());
    }
    if meta.len() > MAX_BYTES {
        return Err("that file is too large to be a session".into());
    }
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("cannot read the session file: {e}"))?;
    if text.len() as u64 > MAX_BYTES {
        return Err("that file is too large to be a session".into());
    }
    let mut m = session_model::migrate_text(&text)?;
    // a queue file that is not where it was is looked for beside the session file, so a moved project folder still opens whole
    if let Some(dir) = path.parent() {
        m.playback.queue = session_model::media::resolve_queue(&m.playback, dir).0;
    }
    flat_from_model(&m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> crate::dto::ParamsDto {
        crate::dto::ParamsDto {
            eq_channels: vec![],
            gain_db: 0.0,
            limiter_enabled: true,
            limiter_ceiling_db: -1.0,
            bass_management: false,
            eq: Vec::new(),
            fx: crate::dto::FxDto::default(),
            eq_solo: None,
            eq_auto_gain: false,
            downmix: Default::default(),
        }
    }

    fn sample() -> String {
        let params = serde_json::to_value(params()).unwrap();
        serde_json::json!({
            "format": FORMAT, "version": 1, "name": "Mix A", "savedWith": "Vyomdhvani 0.1.0",
            "mode": { "kind": "bypass" },
            "params": params,
            "queue": ["C:\\Music\\a.flac", "C:\\Music\\b.wav"], "queueIndex": 1, "positionSecs": 12.5,
            "layout": null, "layoutBassManagement": false, "hrtf": "builtin:mit_kemar_normal_pinna"
        })
        .to_string()
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let d =
            std::env::temp_dir().join(format!("vyom-session-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_session_round_trips_through_disk_unchanged() {
        let dir = scratch("roundtrip");
        let path = dir.join("mix.vydsession");
        let written = save(&path, &sample()).unwrap();
        let back = load(&path).unwrap();
        // the file on disk is the current format, with the playback workspace inside it
        let on_disk: serde_json::Value = serde_json::from_str(&written).unwrap();
        assert_eq!(on_disk["version"], VERSION);
        assert_eq!(on_disk["playback"]["queue"].as_array().unwrap().len(), 2);
        assert_eq!(back.version, VERSION);
        assert_eq!(back.queue.len(), 2);
        assert_eq!(back.queue_index, 1);
        assert_eq!(back.position_secs, 12.5);
        assert_eq!(back.hrtf.as_deref(), Some("builtin:mit_kemar_normal_pinna"));
        assert!(
            !dir.join("mix.vydsession.part").exists(),
            "no temp file is left behind"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_project_id_is_assigned_once_and_survives_further_saves() {
        let dir = scratch("id");
        let path = dir.join("mix.vydsession");
        save(&path, &sample()).unwrap();
        let first = load(&path).unwrap().id;
        assert!(first.starts_with("p-"), "{first}");
        // the interface sends a document without an id; the file keeps the one it has
        save(&path, &sample()).unwrap();
        assert_eq!(load(&path).unwrap().id, first);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_autosave_of_the_interface_text_comes_back_as_the_same_session_after_a_crash() {
        let dir = scratch("autosave");
        let flat = parse(&sample()).unwrap();
        let r = session_model::recovery::Recovery::new(&dir);
        r.begin("workstation", None).unwrap();
        r.autosave(&to_model(&flat, "w-1".into()).unwrap()).unwrap();
        // the next start: the marker is still there, so there is work to recover
        let again = session_model::recovery::Recovery::new(&dir);
        let found = again.find().unwrap().expect("an autosave to recover");
        let back = flat_from_model(&found.session).unwrap();
        assert_eq!(back.id, "w-1");
        assert_eq!(
            serde_json::to_value(&back.mode).unwrap(),
            serde_json::to_value(&flat.mode).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&back.params).unwrap(),
            serde_json::to_value(&flat.params).unwrap()
        );
        assert_eq!(
            (back.queue, back.queue_index, back.position_secs, back.hrtf),
            (flat.queue, flat.queue_index, flat.position_secs, flat.hrtf)
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn saving_over_a_session_file_keeps_the_previous_version_as_a_backup_that_restores_whole() {
        let dir = scratch("versions");
        let backups = session_model::backup::Backups::new(dir.join("backups"));
        let path = dir.join("mix.vydsession");
        let first = save_with_backup(&path, &sample(), &backups).unwrap();
        assert!(
            first.1.is_none() && backups.list(None).is_empty(),
            "nothing to back up the first time"
        );
        let mut v: serde_json::Value = serde_json::from_str(&sample()).unwrap();
        v["name"] = serde_json::json!("Mix B");
        v["positionSecs"] = serde_json::json!(99.0);
        save_with_backup(&path, &v.to_string(), &backups).unwrap();
        let list = backups.list(None);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Mix A");
        // the backup is the first save exactly, and the file on disk is the second
        let old = flat_from_model(&backups.restore(&list[0].path).unwrap()).unwrap();
        assert_eq!(
            (old.name.as_str(), old.position_secs, old.queue.len()),
            ("Mix A", 12.5, 2)
        );
        assert_eq!(load(&path).unwrap().name, "Mix B");
        // saving again keeps the file as it was (Mix B); saving once more with nothing changed adds no version
        save_with_backup(&path, &v.to_string(), &backups).unwrap();
        assert_eq!(
            backups
                .list(None)
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>(),
            ["Mix B", "Mix A"]
        );
        save_with_backup(&path, &v.to_string(), &backups).unwrap();
        assert_eq!(
            backups.list(None).len(),
            2,
            "an identical file is not backed up twice"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_template_made_from_the_work_starts_a_new_project_without_its_queue() {
        let dir = scratch("templates");
        let templates = session_model::backup::Templates::new(&dir);
        let flat = parse(&sample()).unwrap();
        templates
            .save(
                "Club night",
                &to_model(&flat, "workspace".into()).unwrap(),
                false,
            )
            .unwrap();
        let t = templates.load("Club night").unwrap();
        let fresh =
            session_model::backup::new_from_template(&t, "Club night", "p-new", "Vyomdhvani 0.1.0");
        let new = flat_from_model(&fresh).unwrap();
        assert_eq!(new.id, "p-new");
        assert!(new.queue.is_empty() && new.queue_index == -1 && new.position_secs == 0.0);
        assert_eq!(
            serde_json::to_value(&new.mode).unwrap(),
            serde_json::to_value(&flat.mode).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&new.params).unwrap(),
            serde_json::to_value(&flat.params).unwrap()
        );
        assert_eq!(new.hrtf, flat.hrtf);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_project_folder_that_was_moved_still_opens_with_its_queue_found() {
        let dir = scratch("portable");
        let home = dir.join("Song");
        std::fs::create_dir_all(home.join("Media")).unwrap();
        let (a, b) = (home.join("Media").join("a.flac"), dir.join("outside.wav"));
        std::fs::write(&a, b"audio a").unwrap();
        std::fs::write(&b, b"audio b").unwrap();
        let mut v: serde_json::Value = serde_json::from_str(&sample()).unwrap();
        v["queue"] = serde_json::json!([a.display().to_string(), b.display().to_string()]);
        v["queueIndex"] = serde_json::json!(0);
        let file = home.join("song.vydsession");
        save(&file, &v.to_string()).unwrap();
        // the folder is moved: the stored absolute paths are stale, the one inside the folder is found again
        let moved = dir.join("Moved Song");
        std::fs::rename(&home, &moved).unwrap();
        std::fs::remove_file(&b).unwrap();
        let opened = load(&moved.join("song.vydsession")).unwrap();
        assert_eq!(
            opened.queue[0],
            moved.join("Media").join("a.flac").display().to_string()
        );
        assert_eq!(
            opened.queue[1],
            b.display().to_string(),
            "a file outside the folder keeps its path"
        );
        assert_eq!(
            missing_files(&opened).len(),
            1,
            "and is reported missing, because it is"
        );
        // saving it again records the new place
        // (the interface always sends the flat document, which it labels format 1)
        let mut again = serde_json::to_value(&opened).unwrap();
        again["version"] = serde_json::json!(1);
        save(&moved.join("song.vydsession"), &again.to_string()).unwrap();
        assert_eq!(
            load(&moved.join("song.vydsession")).unwrap().queue[0],
            opened.queue[0]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_session_with_tracks_is_refused_rather_than_stripped() {
        let m = {
            let mut m = session_model::Session::new("t", "x");
            m.tracks.push(session_model::Track {
                id: "t1".into(),
                name: "T1".into(),
                kind: session_model::TrackKind::Audio,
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
            m.playback.mode = serde_json::json!({ "kind": "bypass" });
            m.playback.params = serde_json::to_value(params()).unwrap();
            m
        };
        let text = session_model::to_text(&m).unwrap();
        assert!(parse(&text).unwrap_err().contains("tracks"));
    }

    #[test]
    fn effect_order_and_settings_survive_a_save() {
        let mut p = params();
        p.fx.order = [2, 0, 1, 3, 4, 5, 7, 6];
        p.fx.delay.enabled = true;
        p.fx.delay.time_ms = 420.0;
        let v: serde_json::Value = serde_json::from_str(&sample()).unwrap();
        let mut v = v;
        v["params"] = serde_json::to_value(&p).unwrap();
        let s = parse(&v.to_string()).unwrap();
        assert_eq!(s.params.fx.order, [2, 0, 1, 3, 4, 5, 7, 6]);
        assert!(s.params.fx.delay.enabled && s.params.fx.delay.time_ms == 420.0);
    }

    #[test]
    fn hostile_files_are_refused_not_trusted() {
        assert!(parse("").is_err());
        assert!(parse("not json").is_err());
        assert!(parse("{}").is_err());
        assert!(parse(&sample().replace(FORMAT, "something-else")).is_err());
        assert!(parse(&sample().replace("\"version\":1", "\"version\":99")).is_err());
        assert!(parse(&sample().replace("\"version\":1", "\"version\":0")).is_err());
        // out-of-range processing values
        let mut v: serde_json::Value = serde_json::from_str(&sample()).unwrap();
        v["params"]["gainDb"] = serde_json::json!(9999.0);
        assert!(parse(&v.to_string()).is_err());
        // an invalid effect order
        let mut v: serde_json::Value = serde_json::from_str(&sample()).unwrap();
        v["params"]["fx"]["order"] = serde_json::json!([0, 0, 1, 2, 3, 4, 5, 6]);
        assert!(parse(&v.to_string()).is_err());
        // path garbage and a broken speaker array
        let mut v: serde_json::Value = serde_json::from_str(&sample()).unwrap();
        v["queue"] = serde_json::json!(["a\u{0}b"]);
        assert!(parse(&v.to_string()).is_err());
        let mut v: serde_json::Value = serde_json::from_str(&sample()).unwrap();
        v["layout"] = serde_json::json!("{\"format\":\"nope\"}");
        assert!(parse(&v.to_string()).is_err());
        let mut v: serde_json::Value = serde_json::from_str(&sample()).unwrap();
        v["queue"] = serde_json::json!(vec!["x"; MAX_QUEUE + 1]);
        assert!(parse(&v.to_string()).is_err());
        // oversized
        assert!(parse(&" ".repeat(MAX_BYTES as usize + 1)).is_err());
    }

    #[test]
    fn nonsense_positions_and_indexes_are_repaired() {
        let mut v: serde_json::Value = serde_json::from_str(&sample()).unwrap();
        v["queueIndex"] = serde_json::json!(77);
        v["positionSecs"] = serde_json::json!(-5.0);
        let s = parse(&v.to_string()).unwrap();
        assert_eq!(s.queue_index, -1);
        assert_eq!(s.position_secs, 0.0);
    }

    #[test]
    fn missing_tracks_are_reported() {
        let dir = scratch("missing");
        let real = dir.join("real.wav");
        std::fs::write(&real, b"x").unwrap();
        let mut v: serde_json::Value = serde_json::from_str(&sample()).unwrap();
        v["queue"] = serde_json::json!([
            real.display().to_string(),
            dir.join("gone.wav").display().to_string()
        ]);
        let s = parse(&v.to_string()).unwrap();
        let missing = missing_files(&s);
        assert_eq!(missing.len(), 1);
        assert!(missing[0].ends_with("gone.wav"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_over_the_limit_is_not_read() {
        let dir = scratch("big");
        let path = dir.join("big.vydsession");
        std::fs::write(&path, vec![b' '; MAX_BYTES as usize + 10]).unwrap();
        assert!(load(&path).unwrap_err().contains("too large"));
        assert!(load(&dir).is_err(), "a folder is not a session");
        let _ = std::fs::remove_dir_all(dir);
    }
}
