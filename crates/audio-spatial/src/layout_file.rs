//! Reads the speaker-layout files the editor writes (`frontend/src/lib/layout.ts`). The same format
//! feeds the app's export and the `audio-lab layout-render` command. Input is treated as hostile:
//! sizes are bounded, unknown fields are ignored, and bad numbers fall back to safe defaults exactly as
//! the editor does, so a hand-edited file cannot crash a render.

use crate::vbap::{Role, Speaker, MAX_SPEAKERS};
use serde_json::Value;

pub const FORMAT: &str = "vyomdhvani-speaker-layout";
pub const VERSION: u64 = 1;
/// Largest file accepted, in bytes.
pub const MAX_BYTES: usize = 2_000_000;

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutFile {
    pub name: String,
    pub speakers: Vec<Speaker>,
}

fn num(v: Option<&Value>, fallback: f64) -> f64 {
    v.and_then(Value::as_f64)
        .filter(|x| x.is_finite())
        .unwrap_or(fallback)
}

fn wrap(a: f64) -> f64 {
    crate::model::wrap_deg(a)
}

pub fn parse_layout(text: &str) -> Result<LayoutFile, String> {
    if text.len() > MAX_BYTES {
        return Err("that file is too large to be a speaker layout".into());
    }
    let root: Value = serde_json::from_str(text)
        .map_err(|_| "that is not a valid speaker-layout file (not JSON)".to_string())?;
    if root.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("that file is not a Vyomdhvani speaker layout".into());
    }
    match root.get("version").and_then(Value::as_u64) {
        Some(v) if v <= VERSION => {}
        _ => return Err("that layout was made by a newer version of Vyomdhvani".into()),
    }
    let layout = root.get("layout").ok_or("the layout file has no layout")?;
    let list = layout
        .get("speakers")
        .and_then(Value::as_array)
        .ok_or("the layout file has no speakers")?;
    if list.len() > MAX_SPEAKERS {
        return Err(format!("the layout has more than {MAX_SPEAKERS} speakers"));
    }
    let speakers = list
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let name = s
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(|n| n.chars().take(24).collect::<String>())
                .unwrap_or_else(|| format!("S{}", i + 1));
            let kind = s.get("kind").and_then(Value::as_str);
            Speaker {
                name,
                azimuth_deg: wrap(num(s.get("azimuthDeg"), 0.0)),
                elevation_deg: num(s.get("elevationDeg"), 0.0).clamp(-90.0, 90.0),
                distance_m: num(s.get("distanceM"), 3.0).max(0.1),
                output: num(s.get("output"), i as f64).max(0.0).floor() as usize,
                role: if kind == Some("sub") {
                    Role::Sub
                } else {
                    Role::Main
                },
                gain_db: num(s.get("gainDb"), 0.0).clamp(-60.0, 24.0),
                delay_ms: num(s.get("delayMs"), 0.0).max(0.0),
                mute: s.get("mute").and_then(Value::as_bool).unwrap_or(false),
            }
        })
        .collect();
    let name = layout
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().take(60).collect())
        .unwrap_or_else(|| "Imported layout".to_string());
    Ok(LayoutFile { name, speakers })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `layoutToJson` writes for a 7.1.4-style layout, trimmed.
    const EDITOR_FILE: &str = r#"{
      "format": "vyomdhvani-speaker-layout", "version": 1,
      "layout": { "name": "Studio B", "speakers": [
        { "id": "a", "name": "FL", "azimuthDeg": -30, "elevationDeg": 0, "distanceM": 3, "output": 0, "kind": "full", "gainDb": -1.5, "delayMs": 2.5, "mute": false },
        { "id": "b", "name": "TFR", "azimuthDeg": 45, "elevationDeg": 45, "distanceM": 2.8, "output": 7, "kind": "height", "gainDb": 0, "delayMs": 0, "mute": false },
        { "id": "c", "name": "LFE", "azimuthDeg": 0, "elevationDeg": 0, "distanceM": 1.5, "output": 3, "kind": "sub", "gainDb": 0, "delayMs": 0, "mute": true }
      ] } }"#;

    #[test]
    fn reads_what_the_editor_writes() {
        let f = parse_layout(EDITOR_FILE).unwrap();
        assert_eq!(f.name, "Studio B");
        assert_eq!(f.speakers.len(), 3);
        let fl = &f.speakers[0];
        assert_eq!(
            (
                fl.name.as_str(),
                fl.azimuth_deg,
                fl.output,
                fl.gain_db,
                fl.delay_ms,
                fl.role
            ),
            ("FL", -30.0, 0, -1.5, 2.5, Role::Main)
        );
        assert_eq!(
            f.speakers[1].role,
            Role::Main,
            "height speakers are main speakers"
        );
        assert_eq!((f.speakers[2].role, f.speakers[2].mute), (Role::Sub, true));
    }

    #[test]
    fn rejects_the_wrong_format_newer_versions_and_damaged_json() {
        assert!(parse_layout("not json").unwrap_err().contains("not JSON"));
        assert!(parse_layout(r#"{"format":"other","version":1}"#)
            .unwrap_err()
            .contains("not a Vyomdhvani"));
        assert!(
            parse_layout(r#"{"format":"vyomdhvani-speaker-layout","version":99,"layout":{}}"#)
                .unwrap_err()
                .contains("newer")
        );
        assert!(
            parse_layout(r#"{"format":"vyomdhvani-speaker-layout","version":1,"layout":{}}"#)
                .unwrap_err()
                .contains("no speakers")
        );
    }

    #[test]
    fn sanitises_bad_values_the_way_the_editor_does() {
        let f = parse_layout(
            r#"{"format":"vyomdhvani-speaker-layout","version":1,"layout":{"name":"  ","speakers":[
              {"name":"","azimuthDeg":"left","elevationDeg":1e9,"distanceM":0,"output":-4,"kind":"weird","gainDb":500,"delayMs":-9,"evil":"<script>"},
              null, {"azimuthDeg":190}]}}"#,
        )
        .unwrap();
        assert_eq!(f.name, "Imported layout");
        let a = &f.speakers[0];
        assert_eq!(
            (
                a.name.as_str(),
                a.azimuth_deg,
                a.elevation_deg,
                a.distance_m,
                a.output,
                a.role,
                a.gain_db,
                a.delay_ms
            ),
            ("S1", 0.0, 90.0, 0.1, 0, Role::Main, 24.0, 0.0)
        );
        assert_eq!(f.speakers[1].name, "S2");
        assert_eq!(f.speakers[2].azimuth_deg, -170.0, "angles wrap");
    }

    #[test]
    fn bounds_the_size_and_the_speaker_count() {
        assert!(parse_layout(&" ".repeat(MAX_BYTES + 1))
            .unwrap_err()
            .contains("too large"));
        let many: Vec<String> = (0..=MAX_SPEAKERS)
            .map(|i| format!(r#"{{"name":"S{i}","output":{i}}}"#))
            .collect();
        let text = format!(
            r#"{{"format":"vyomdhvani-speaker-layout","version":1,"layout":{{"speakers":[{}]}}}}"#,
            many.join(",")
        );
        assert!(parse_layout(&text).unwrap_err().contains("more than"));
    }
}
