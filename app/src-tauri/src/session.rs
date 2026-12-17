//! Session files (`.vydsession`): everything needed to reopen a piece of work, as versioned JSON.
//!
//! A session holds the queue, the spatial mode, the processing parameters (EQ, effects and their
//! order, gain, limiter), an optional custom speaker array and the HRTF choice. It never holds audio.
//! Files are untrusted input: the size is capped, every field is range-checked, and paths are only
//! ever stored, not followed, until the user plays them. Saves are atomic (temp file + rename).

use crate::dto::{ModeDto, ParamsDto};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const FORMAT: &str = "vyomdhvani-session";
pub const VERSION: u32 = 1;
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_QUEUE: usize = 2000;
const MAX_PATH_CHARS: usize = 1024;
const MAX_NAME_CHARS: usize = 128;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SessionFile {
    pub format: String,
    pub version: u32,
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

/// Parse and validate session text. Anything that fails here never reaches the app state.
pub fn parse(text: &str) -> Result<SessionFile, String> {
    if text.len() as u64 > MAX_BYTES {
        return Err("that file is too large to be a session".into());
    }
    let mut s: SessionFile =
        serde_json::from_str(text).map_err(|e| format!("not a valid session file: {e}"))?;
    if s.format != FORMAT {
        return Err("this is not a Vyomdhvani session file".into());
    }
    if s.version == 0 || s.version > VERSION {
        return Err(format!(
            "this session was saved by a newer version of Vyomdhvani (format {})",
            s.version
        ));
    }
    s.params
        .validate()
        .map_err(|e| format!("the session has invalid settings: {e}"))?;
    if s.name.chars().count() > MAX_NAME_CHARS || s.saved_with.chars().count() > MAX_NAME_CHARS {
        return Err("the session name is too long".into());
    }
    if s.queue.len() > MAX_QUEUE {
        return Err(format!("the session lists more than {MAX_QUEUE} tracks"));
    }
    for p in &s.queue {
        if p.is_empty() || p.chars().count() > MAX_PATH_CHARS || p.contains('\0') {
            return Err("the session contains an invalid file path".into());
        }
    }
    if s.queue_index < -1 || s.queue_index >= s.queue.len() as i64 {
        s.queue_index = -1;
    }
    if !s.position_secs.is_finite() || s.position_secs < 0.0 {
        s.position_secs = 0.0;
    }
    if let Some(h) = &s.hrtf {
        if h.chars().count() > MAX_PATH_CHARS || h.contains('\0') {
            return Err("the session contains an invalid HRTF reference".into());
        }
    }
    if let Some(text) = &s.layout {
        audio_spatial::layout_file::parse_layout(text)
            .map_err(|e| format!("the session's speaker array is invalid: {e}"))?;
    }
    Ok(s)
}

/// Queue entries that no longer exist on disk, for the "missing files" notice.
pub fn missing_files(s: &SessionFile) -> Vec<String> {
    s.queue
        .iter()
        .filter(|p| !Path::new(p).is_file())
        .cloned()
        .collect()
}

/// Validate, then write atomically. Returns the normalised text that was written.
pub fn save(path: &Path, text: &str) -> Result<String, String> {
    let s = parse(text)?;
    let json = serde_json::to_string_pretty(&s).map_err(|e| e.to_string())?;
    let mut tmp_name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    tmp_name.push(".part");
    let tmp = path.with_file_name(tmp_name);
    std::fs::write(&tmp, json.as_bytes())
        .map_err(|e| format!("cannot write the session file: {e}"))?;
    if path.exists() {
        std::fs::remove_file(path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("cannot replace the existing file: {e}")
        })?;
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("cannot save the session file: {e}")
    })?;
    Ok(json)
}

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
    parse(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> crate::dto::ParamsDto {
        crate::dto::ParamsDto {
            gain_db: 0.0,
            limiter_enabled: true,
            limiter_ceiling_db: -1.0,
            bass_management: false,
            eq: Vec::new(),
            fx: crate::dto::FxDto::default(),
            eq_solo: None,
            eq_auto_gain: false,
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
        assert_eq!(serde_json::to_string_pretty(&back).unwrap(), written);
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
