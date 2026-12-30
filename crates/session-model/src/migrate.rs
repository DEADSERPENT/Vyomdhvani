//! Opening older session formats. Each step upgrades one version, so a session several releases old walks the whole chain.

use crate::{Playback, Session, FORMAT, MAX_BYTES, VERSION};
use serde_json::Value;

/// Parse session text of any known version into the current model. Newer formats are refused; nothing is guessed.
pub fn migrate_text(text: &str) -> Result<Session, String> {
    if text.len() as u64 > MAX_BYTES {
        return Err("that file is too large to be a session".into());
    }
    let v: Value =
        serde_json::from_str(text).map_err(|e| format!("not a valid session file: {e}"))?;
    if v.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("this is not a Vyomdhvani session file".into());
    }
    let version = v.get("version").and_then(Value::as_u64).unwrap_or(0);
    if version == 0 {
        return Err("the session has no format version".into());
    }
    if version > VERSION as u64 {
        return Err(format!(
            "this session was saved by a newer version of Vyomdhvani (format {version})"
        ));
    }
    let mut s = match version {
        1 => from_v1(&v, text)?,
        _ => serde_json::from_value::<Session>(v)
            .map_err(|e| format!("not a valid session file: {e}"))?,
    };
    // repairs, not errors: a stale index or position is not worth refusing a project over
    let p = &mut s.playback;
    if p.queue_index < -1 || p.queue_index >= p.queue.len() as i64 {
        p.queue_index = -1;
    }
    if !p.position_secs.is_finite() || p.position_secs < 0.0 {
        p.position_secs = 0.0;
    }
    Ok(s)
}

/// Format 1 held the playback state flat at the top level. It becomes the `playback` workspace of an otherwise empty
/// session. The identity is derived from the text, so opening the same file twice gives the same project id.
fn from_v1(v: &Value, text: &str) -> Result<Session, String> {
    let mut s = Session::new(
        v.get("name").and_then(Value::as_str).unwrap_or(""),
        v.get("savedWith").and_then(Value::as_str).unwrap_or(""),
    );
    s.id = format!("migrated-{:016x}", fnv1a(text.as_bytes()));
    let get = |k: &str| v.get(k).cloned();
    let queue: Vec<String> = match get("queue") {
        Some(q) => {
            serde_json::from_value(q).map_err(|e| format!("not a valid session file: {e}"))?
        }
        None => Vec::new(),
    };
    s.playback = Playback {
        mode: get("mode").ok_or("the session has no spatial mode")?,
        params: get("params").ok_or("the session has no processing settings")?,
        queue,
        queue_index: v.get("queueIndex").and_then(Value::as_i64).unwrap_or(-1),
        position_secs: v.get("positionSecs").and_then(Value::as_f64).unwrap_or(0.0),
        layout: v.get("layout").and_then(Value::as_str).map(str::to_string),
        layout_bass_management: v
            .get("layoutBassManagement")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        hrtf: v.get("hrtf").and_then(Value::as_str).map(str::to_string),
        queue_relative: Vec::new(),
        page: None,
    };
    Ok(s)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
