//! Channel presets (M3, MIX-16): a whole channel strip kept under a name, for any channel of any session. Each is a small JSON file in
//! the application's data folder. A key belongs to one session's channels and an impulse
//! response to its media, so those are not kept.

use crate::presets::sanitize;
use serde::{Deserialize, Serialize};
use session_model::Strip;
use std::fs;
use std::path::{Path, PathBuf};

const VERSION: u32 = 1;
const ENDING: &str = ".vyomstrip.json";
const MAX_BYTES: u64 = 256 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StripPreset {
    #[serde(default)]
    pub version: u32,
    pub name: String,
    pub strip: Strip,
}

/// Take out what only means something in the session the strip came from: its keys and its files.
fn leave_session(s: &mut Strip) {
    s.gate.key = None;
    s.comp.key = None;
    for x in &mut s.rack {
        x.key = None;
        x.media = None;
    }
}

fn path_for(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{ENDING}"))
}

pub fn save(dir: &Path, name: &str, mut strip: Strip, overwrite: bool) -> Result<(), String> {
    let name = sanitize(name)?;
    leave_session(&mut strip);
    session_model::check_strip(&strip)?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = path_for(dir, &name);
    if path.exists() && !overwrite {
        return Err(format!("a preset named '{name}' already exists"));
    }
    let json = serde_json::to_string_pretty(&StripPreset {
        version: VERSION,
        name,
        strip,
    })
    .map_err(|e| e.to_string())?;
    // written beside it and moved over it, so a failed write never costs the one that was there
    let tmp = path.with_extension("json.part");
    fs::write(&tmp, json)
        .and_then(|_| fs::rename(&tmp, &path))
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("could not save the preset: {e}")
        })
}

fn read(path: &Path) -> Option<StripPreset> {
    if fs::metadata(path).ok()?.len() > MAX_BYTES {
        return None;
    }
    let mut p: StripPreset = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;
    p.name = path
        .file_name()?
        .to_str()?
        .strip_suffix(ENDING)?
        .to_string();
    leave_session(&mut p.strip);
    (p.version <= VERSION && session_model::check_strip(&p.strip).is_ok()).then_some(p)
}

/// Every preset that can be used, by name. A file that is damaged or from a newer version is passed over.
pub fn list(dir: &Path) -> Vec<StripPreset> {
    let mut out: Vec<StripPreset> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| read(&e.path()))
        .collect();
    out.sort_by_key(|p| p.name.to_lowercase());
    out
}

pub fn delete(dir: &Path, name: &str) -> Result<(), String> {
    let name = sanitize(name)?;
    fs::remove_file(path_for(dir, &name))
        .map_err(|e| format!("could not delete preset '{name}': {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_presets_come_back_as_they_were_kept_and_bad_files_are_passed_over() {
        let dir = std::env::temp_dir().join(format!("vyom_strips_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert!(list(&dir).is_empty());
        let mut s = Strip {
            input_gain_db: 3.0,
            ..Default::default()
        };
        s.comp.enabled = true;
        s.comp.ratio = 6.0;
        s.comp.key = Some("t-9".into());
        s.eq.bands[1].gain_db = -4.5;
        let mut x = session_model::rack::Insert::new("e-1", "convolution").with("mix", 0.6);
        x.media = Some("m-1".into());
        s.rack = vec![x];
        save(&dir, "Lead vocal", s.clone(), false).unwrap();
        save(&dir, "bass", Strip::default(), false).unwrap();
        let all = list(&dir);
        assert_eq!(
            all.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["bass", "Lead vocal"]
        );
        s.comp.key = None;
        s.rack[0].media = None;
        assert_eq!(all[1].strip, s, "all of it but the key and the file");

        assert!(save(&dir, "Lead vocal", s.clone(), false)
            .unwrap_err()
            .contains("already exists"));
        s.comp.ratio = 2.0;
        save(&dir, "Lead vocal", s.clone(), true).unwrap();
        assert_eq!(list(&dir)[1].strip.comp.ratio, 2.0);
        assert!(save(&dir, "../out", s.clone(), false).is_err());
        s.comp.ratio = 900.0;
        assert!(save(&dir, "Wild", s, false).unwrap_err().contains("ratio"));

        fs::write(path_for(&dir, "broken"), "{").unwrap();
        fs::write(
            path_for(&dir, "newer"),
            r#"{"version":99,"name":"newer","strip":{}}"#,
        )
        .unwrap();
        fs::write(
            path_for(&dir, "loud"),
            r#"{"version":1,"name":"loud","strip":{"inputGainDb":500}}"#,
        )
        .unwrap();
        assert_eq!(list(&dir).len(), 2);
        delete(&dir, "bass").unwrap();
        assert!(delete(&dir, "bass").is_err());
        assert_eq!(list(&dir).len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
