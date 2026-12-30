//! Named processing presets: spatial mode + output-stage parameters (including EQ), stored as
//! versioned JSON in the app data folder. Writes are atomic (temp file + rename), names are
//! sanitised so they can never escape the folder, and loaded presets are range-validated.

use crate::dto::{ModeDto, ParamsDto};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const FORMAT_VERSION: u32 = 1;
const MAX_NAME: usize = 64;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PresetFile {
    pub version: u32,
    pub name: String,
    pub mode: ModeDto,
    pub params: ParamsDto,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PresetSummary {
    pub name: String,
    pub mode_kind: String,
}

/// Names may contain letters, digits, spaces and `_ - . ( )`; no path separators, no leading dot.
pub fn sanitize(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("preset name is empty".into());
    }
    if n.chars().count() > MAX_NAME {
        return Err(format!("preset name is longer than {MAX_NAME} characters"));
    }
    if n.starts_with('.') || n.ends_with('.') {
        return Err("preset name cannot start or end with a dot".into());
    }
    if !n
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-' | '.' | '(' | ')'))
    {
        return Err("preset name may only contain letters, digits, spaces and _ - . ( )".into());
    }
    // Windows reserved device names.
    let stem = n.split('.').next().unwrap_or("").to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
    {
        return Err("preset name is reserved by Windows".into());
    }
    Ok(n.to_string())
}

fn path_for(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.vyompreset.json"))
}

pub fn save(
    dir: &Path,
    name: &str,
    mode: ModeDto,
    params: ParamsDto,
    overwrite: bool,
) -> Result<(), String> {
    let name = sanitize(name)?;
    params.validate()?; // refuse out-of-range values before they reach disk
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = path_for(dir, &name);
    if path.exists() && !overwrite {
        return Err(format!("a preset named '{name}' already exists"));
    }
    let json = serde_json::to_string_pretty(&PresetFile {
        version: FORMAT_VERSION,
        name: name.clone(),
        mode,
        params,
    })
    .map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.part");
    fs::write(&tmp, json).map_err(|e| e.to_string())?;
    if path.exists() {
        fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

/// No preset comes near this.
const MAX_BYTES: u64 = 8 << 20;

pub fn load(dir: &Path, name: &str) -> Result<PresetFile, String> {
    let name = sanitize(name)?;
    let text = crate::guard::read_small(&path_for(dir, &name), MAX_BYTES)
        .map_err(|e| format!("could not read preset '{name}': {e}"))?;
    let file: PresetFile =
        serde_json::from_str(&text).map_err(|e| format!("preset '{name}' is damaged: {e}"))?;
    if file.version == 0 || file.version > FORMAT_VERSION {
        return Err(format!(
            "preset '{name}' was saved by a newer version of Vyomdhvani (format {})",
            file.version
        ));
    }
    file.params
        .validate()
        .map_err(|e| format!("preset '{name}' has invalid values: {e}"))?;
    Ok(file)
}

pub fn list(dir: &Path) -> Vec<PresetSummary> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PresetSummary> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let file_name = e.file_name().to_string_lossy().into_owned();
            let name = file_name.strip_suffix(".vyompreset.json")?.to_string();
            let file = load(dir, &name).ok()?; // skip unreadable or invalid files
            let kind = match file.mode {
                ModeDto::Bypass => "bypass",
                ModeDto::Orbit { .. } => "orbit",
                ModeDto::Upmix { .. } => "upmix",
                ModeDto::BinauralOrbit { .. } => "binauralOrbit",
                ModeDto::VirtualSurround { .. } => "virtualSurround",
                ModeDto::Objects { .. } => "objects",
                ModeDto::Space3d { .. } => "space3d",
            };
            Some(PresetSummary {
                name,
                mode_kind: kind.into(),
            })
        })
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
    use crate::dto::BandDto;

    fn dir(tag: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("vyom_presets_{}_{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        p
    }

    fn params() -> ParamsDto {
        ParamsDto {
            eq_channels: vec![],
            gain_db: -2.5,
            limiter_enabled: true,
            limiter_ceiling_db: -1.5,
            bass_management: true,
            eq: vec![BandDto {
                kind: "peaking".into(),
                freq: 1000.0,
                gain_db: 3.0,
                q: 1.2,
                enabled: true,
            }],
            fx: Default::default(),
            eq_solo: None,
            eq_auto_gain: false,
            downmix: Default::default(),
        }
    }

    #[test]
    fn save_load_list_delete_roundtrip() {
        let d = dir("rt");
        save(
            &d,
            "Vocal Warmth (v2)",
            ModeDto::Orbit {
                period_secs: 12.0,
                mix: 0.4,
                depth: 0.7,
            },
            params(),
            false,
        )
        .unwrap();
        save(&d, "alpha", ModeDto::Bypass, params(), false).unwrap();
        let list = list(&d);
        assert_eq!(
            list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["alpha", "Vocal Warmth (v2)"]
        );
        assert_eq!(list[1].mode_kind, "orbit");
        let f = load(&d, "Vocal Warmth (v2)").unwrap();
        assert_eq!(f.version, FORMAT_VERSION);
        assert_eq!(f.params.gain_db, -2.5);
        assert!(matches!(f.mode, ModeDto::Orbit { period_secs, .. } if period_secs == 12.0));
        delete(&d, "alpha").unwrap();
        assert_eq!(super::list(&d).len(), 1);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_preset_keeps_the_curves_of_single_channels() {
        let d = dir("own");
        let mut p = params();
        let mut own = p.eq.clone();
        own[0].gain_db = -4.0;
        p.eq_channels = vec![None, None, Some(own)];
        save(&d, "own", ModeDto::Bypass, p.clone(), false).unwrap();
        let back = load(&d, "own").unwrap().params;
        assert_eq!(back.eq_channels.len(), 3);
        assert!(back.eq_channels[0].is_none());
        assert_eq!(back.eq_channels[2].as_ref().unwrap()[0].gain_db, -4.0);
        // one from before there were any still loads, with none
        let mut old = serde_json::to_value(params()).unwrap();
        assert!(old.as_object().unwrap().get("eqChannels").is_none());
        old.as_object_mut().unwrap().remove("eqChannels");
        let old: ParamsDto = serde_json::from_value(old).unwrap();
        assert!(old.eq_channels.is_empty());
        // and neither too many nor a broken one is taken
        p.eq_channels = vec![None; audio_graph::MAX_OWN_EQ + 1];
        assert!(p.validate().is_err());
        let mut bad = params().eq;
        bad[0].freq = f64::NAN as _;
        p.eq_channels = vec![Some(bad)];
        assert!(p.validate().is_err());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn refuses_silent_overwrite_and_leaves_no_temp_files() {
        let d = dir("ow");
        save(&d, "one", ModeDto::Bypass, params(), false).unwrap();
        assert!(save(&d, "one", ModeDto::Bypass, params(), false).is_err());
        assert!(save(
            &d,
            "one",
            ModeDto::Orbit {
                period_secs: 8.0,
                mix: 1.0,
                depth: 1.0
            },
            params(),
            true
        )
        .is_ok());
        assert!(fs::read_dir(&d).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".part")));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn names_cannot_escape_the_folder_or_hit_reserved_names() {
        for bad in [
            "",
            "   ",
            "../evil",
            "a/b",
            "a\\b",
            ".hidden",
            "trailing.",
            "C:evil",
            "con",
            "COM1",
            "nul.txt",
            &"x".repeat(65),
            "tab\there",
            "semi;colon",
        ] {
            assert!(sanitize(bad).is_err(), "{bad:?} should be rejected");
        }
        for good in [
            "Warm",
            "Mix 01",
            "a-b_c.d",
            "(draft) 2",
            "Vocal Warmth (v2)",
            "Ünïcode",
        ] {
            assert_eq!(sanitize(good).unwrap(), good);
        }
    }

    #[test]
    fn invalid_damaged_and_future_presets_are_rejected_cleanly() {
        let d = dir("bad");
        fs::create_dir_all(&d).unwrap();
        fs::write(path_for(&d, "garbage"), "{ not json").unwrap();
        assert!(load(&d, "garbage").unwrap_err().contains("damaged"));
        let mut p = params();
        p.gain_db = 99.0; // out of range
        assert!(save(&d, "toolong", ModeDto::Bypass, p.clone(), false).is_err());
        let future = PresetFile {
            version: FORMAT_VERSION + 1,
            name: "future".into(),
            mode: ModeDto::Bypass,
            params: params(),
        };
        fs::write(
            path_for(&d, "future"),
            serde_json::to_string(&future).unwrap(),
        )
        .unwrap();
        assert!(load(&d, "future").unwrap_err().contains("newer version"));
        let bad_values = PresetFile {
            version: 1,
            name: "badvals".into(),
            mode: ModeDto::Bypass,
            params: p,
        };
        fs::write(
            path_for(&d, "badvals"),
            serde_json::to_string(&bad_values).unwrap(),
        )
        .unwrap();
        assert!(load(&d, "badvals").unwrap_err().contains("invalid values"));
        // Damaged/invalid files are skipped by the listing instead of breaking it.
        assert!(list(&d).is_empty());
        assert!(load(&d, "missing").is_err());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn effects_settings_roundtrip_and_old_presets_without_them_still_load() {
        let d = dir("fx");
        let mut p = params();
        p.fx.reverb.enabled = true;
        p.fx.reverb.decay_secs = 2.4;
        p.fx.modulation.kind = "phaser".into();
        save(&d, "Hall", ModeDto::Bypass, p.clone(), false).unwrap();
        let loaded = load(&d, "Hall").unwrap();
        assert_eq!(loaded.params.fx, p.fx);

        // A preset file written before the rack existed has no "fx" key.
        let mut v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(d.join("Hall.vyompreset.json")).unwrap())
                .unwrap();
        v["params"].as_object_mut().unwrap().remove("fx");
        std::fs::write(
            d.join("Old.vyompreset.json"),
            serde_json::to_string(&v).unwrap(),
        )
        .unwrap();
        let old = load(&d, "Old").unwrap();
        assert_eq!(old.params.fx, crate::dto::FxDto::default());
        assert!(!old.params.fx.reverb.enabled);
    }

    #[test]
    fn out_of_range_effect_values_are_rejected_when_saving() {
        let d = dir("fxbad");
        for tweak in [
            (|p: &mut ParamsDto| p.fx.reverb.decay_secs = 99.0) as fn(&mut ParamsDto),
            |p| p.fx.comp.ratio = f32::NAN,
            |p| p.fx.delay.feedback = 1.5,
            |p| p.fx.modulation.kind = "wobble".into(),
            |p| p.fx.width.width = -1.0,
        ] {
            let mut p = params();
            tweak(&mut p);
            assert!(save(&d, "Bad", ModeDto::Bypass, p, false).is_err());
        }
    }
}
