//! Validation of a session document: ranges, counts, unique ids, every reference, the timeline, and routing loops.

use crate::{Session, TrackKind, FORMAT, VERSION};
use std::collections::{HashMap, HashSet};

/// All parts together: they are held in memory.
const MAX_PARTS_SECS: f64 = 4.0 * 3600.0;
const MAX_TRACKS: usize = 1024;
const MAX_MEDIA: usize = 100_000;
const MAX_CLIPS: usize = 1_000_000;
const MAX_LANES: usize = 100_000;
const MAX_POINTS: usize = 1_000_000;
const MAX_MARKERS: usize = 100_000;
const MAX_TEMPO: usize = 10_000;
const MAX_SENDS: usize = 256;
const MAX_QUEUE: usize = 2000;
pub(crate) const MAX_NAME: usize = 128;
const MAX_PATH: usize = 1024;
const MAX_NOTES: usize = 65_536;
const MAX_LAYOUT: usize = 4 * 1024 * 1024;
/// 2^48 frames is nine centuries at 48 kHz; anything beyond is corruption, and it keeps the arithmetic below from overflowing.
const MAX_FRAME: u64 = 1 << 48;

pub(crate) fn id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
}

pub(crate) fn text_ok(s: &str, max: usize) -> bool {
    s.chars().count() <= max && !s.contains('\0')
}

fn path_ok(s: &str) -> bool {
    !s.is_empty() && text_ok(s, MAX_PATH)
}

pub(crate) fn finite_in(v: f64, lo: f64, hi: f64) -> bool {
    v.is_finite() && v >= lo && v <= hi
}

pub(crate) fn colour_ok(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn rate_ok(r: u32) -> bool {
    (8_000..=384_000).contains(&r)
}

pub fn validate(s: &Session) -> Result<(), String> {
    if s.format != FORMAT {
        return Err("this is not a Vyomdhvani session file".into());
    }
    if s.version != VERSION {
        return Err(format!(
            "session format {} is not the current format {VERSION}",
            s.version
        ));
    }
    if !text_ok(&s.id, 64) || !text_ok(&s.name, MAX_NAME) || !text_ok(&s.saved_with, MAX_NAME) {
        return Err("the session name or identity is too long".into());
    }
    if s.notes.chars().count() > MAX_NOTES {
        return Err("the session notes are too long".into());
    }
    if !rate_ok(s.sample_rate) {
        return Err(format!(
            "the session rate {} Hz is outside 8 kHz to 384 kHz",
            s.sample_rate
        ));
    }
    if s.media.len() > MAX_MEDIA
        || s.tracks.len() > MAX_TRACKS
        || s.automation.len() > MAX_LANES
        || s.markers.len() > MAX_MARKERS
        || s.tempo.len() > MAX_TEMPO
    {
        return Err("the session holds more items than the format allows".into());
    }

    // media
    let mut media: HashMap<&str, (u32, u64)> = HashMap::new();
    for m in &s.media {
        if !id_ok(&m.id) {
            return Err(format!("media id {:?} is not valid", m.id));
        }
        if let Some(r) = &m.recipe {
            crate::instrument::check(r).map_err(|e| format!("part {}: {e}", m.id))?;
            for f in r.files() {
                if !s.media.iter().any(|x| x.id == f && x.recipe.is_none()) {
                    return Err(format!("part {} plays a recording that is not there", m.id));
                }
            }
            if !m.path.is_empty() || m.sample_rate != s.sample_rate || m.frames == 0 {
                return Err(format!("part {} has an invalid format", m.id));
            }
        }
        if (m.recipe.is_none() && !path_ok(&m.path))
            || m.relative.as_deref().is_some_and(|r| !path_ok(r))
        {
            return Err(format!("media {} has an invalid path", m.id));
        }
        if !rate_ok(m.sample_rate) || m.channels == 0 || m.channels > 256 || m.frames > MAX_FRAME {
            return Err(format!("media {} has an invalid format", m.id));
        }
        if m.fingerprint.as_deref().is_some_and(|f| !text_ok(f, 128)) {
            return Err(format!("media {} has an invalid fingerprint", m.id));
        }
        if media.insert(&m.id, (m.sample_rate, m.frames)).is_some() {
            return Err(format!("media id {} is used twice", m.id));
        }
    }

    let parts = s.media.iter().filter_map(|m| m.recipe.as_deref());
    if parts.map(|r| r.secs()).sum::<f64>() > MAX_PARTS_SECS {
        return Err("the parts of the session are longer than the format allows".into());
    }

    // tracks
    let mut kind: HashMap<&str, TrackKind> = HashMap::new();
    let mut masters = 0;
    for t in &s.tracks {
        if !id_ok(&t.id) {
            return Err(format!("track id {:?} is not valid", t.id));
        }
        if kind.insert(&t.id, t.kind).is_some() {
            return Err(format!("track id {} is used twice", t.id));
        }
        masters += (t.kind == TrackKind::Master) as usize;
    }
    if masters > 1 {
        return Err("a session can have only one master track".into());
    }
    let mut clip_ids: HashSet<&str> = HashSet::new();
    let mut clips = 0usize;
    let mut frozen: HashSet<&str> = HashSet::new();
    for t in &s.tracks {
        if !text_ok(&t.name, MAX_NAME) || t.channels == 0 || t.channels > 256 {
            return Err(format!(
                "track {} has an invalid name or channel count",
                t.id
            ));
        }
        if !finite_in(t.gain_db, -150.0, 24.0) || !finite_in(t.pan, -1.0, 1.0) {
            return Err(format!("track {} has a gain or pan out of range", t.id));
        }
        if let Err(what) = crate::strip::check(&t.strip) {
            return Err(format!("track {}: {what}", t.id));
        }
        for m in t.strip.rack.iter().filter_map(|x| x.media.as_deref()) {
            if !s.media.iter().any(|x| x.id == m) {
                return Err(format!(
                    "an effect of track {} uses media {m} that is not in the session",
                    t.id
                ));
            }
        }
        for k in t.strip.keys() {
            // everything ends in the master, so a key from it would always be a loop
            if k == t.id || !matches!(kind.get(k), Some(TrackKind::Audio | TrackKind::Bus)) {
                return Err(format!(
                    "track {} is keyed by something that is not another track or bus",
                    t.id
                ));
            }
        }
        if let Some(f) = &t.frozen {
            if t.kind != TrackKind::Audio || t.clips.is_empty() || t.strip.keys().next().is_some() {
                return Err(format!("track {} cannot be frozen", t.id));
            }
            if !id_ok(f) || media.contains_key(f.as_str()) || !frozen.insert(f.as_str()) {
                return Err(format!("track {} has a bad frozen id", t.id));
            }
        }
        if t.colour.as_deref().is_some_and(|c| !colour_ok(c)) {
            return Err(format!("track {} has an invalid colour", t.id));
        }
        if let Some(f) = &t.folder {
            if f == &t.id || kind.get(f.as_str()) != Some(&TrackKind::Bus) {
                return Err(format!("track {} sits in a folder that is not a bus", t.id));
            }
        }
        if let Some(o) = &t.output {
            match kind.get(o.as_str()) {
                Some(TrackKind::Bus | TrackKind::Master) if o != &t.id => {}
                _ => {
                    return Err(format!(
                        "track {} outputs to something that is not a bus or the master",
                        t.id
                    ))
                }
            }
        }
        if t.kind == TrackKind::Master && (t.output.is_some() || !t.sends.is_empty()) {
            return Err("the master track has nowhere to send to".into());
        }
        if t.sends.len() > MAX_SENDS {
            return Err(format!("track {} has too many sends", t.id));
        }
        for sd in &t.sends {
            if sd.target == t.id
                || kind.get(sd.target.as_str()) != Some(&TrackKind::Bus)
                || !finite_in(sd.gain_db, -150.0, 24.0)
            {
                return Err(format!("track {} has an invalid send", t.id));
            }
        }
        if t.kind != TrackKind::Audio && !t.clips.is_empty() {
            return Err(format!(
                "track {} is a bus or master and cannot hold clips",
                t.id
            ));
        }
        for c in &t.clips {
            clips += 1;
            if clips > MAX_CLIPS {
                return Err("the session holds more clips than the format allows".into());
            }
            if !id_ok(&c.id) || !clip_ids.insert(&c.id) {
                return Err(format!("clip id {:?} is not valid or is used twice", c.id));
            }
            let Some(&(mrate, mframes)) = media.get(c.media.as_str()) else {
                return Err(format!(
                    "clip {} refers to media {} that is not in the session",
                    c.id, c.media
                ));
            };
            if c.length == 0 || c.start > MAX_FRAME || c.offset > MAX_FRAME || c.length > MAX_FRAME
            {
                return Err(format!("clip {} has an invalid position or length", c.id));
            }
            if c.fade_in > c.length || c.fade_out > c.length || !finite_in(c.gain_db, -150.0, 24.0)
            {
                return Err(format!("clip {} has an invalid fade or gain", c.id));
            }
            if mframes > 0 {
                // the source length in session frames, rounded down
                let avail = (mframes as u128 * s.sample_rate as u128 / mrate as u128) as u64;
                if c.offset + c.length > avail {
                    return Err(format!("clip {} reaches past the end of its media", c.id));
                }
            }
        }
    }

    routing_has_no_loop(s)?;
    crate::groups::check(s, &kind)?;
    crate::scenes::check(s)?;
    crate::space::check(s)?;

    // automation
    let mut lanes: HashSet<(&str, &str)> = HashSet::new();
    for l in &s.automation {
        if !kind.contains_key(l.target.track.as_str()) {
            return Err(format!(
                "automation targets track {} that is not in the session",
                l.target.track
            ));
        }
        let p = &l.target.param;
        if p.is_empty()
            || !text_ok(p, MAX_NAME)
            || !p
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
        {
            return Err("an automation lane has an invalid parameter name".into());
        }
        if !lanes.insert((&l.target.track, p)) {
            return Err(format!(
                "track {} has two automation lanes for {}",
                l.target.track, p
            ));
        }
        if l.points.len() > MAX_POINTS {
            return Err("an automation lane has too many points".into());
        }
        let mut last: Option<u64> = None;
        for pt in &l.points {
            if !pt.value.is_finite() || pt.frame > MAX_FRAME || last.is_some_and(|f| pt.frame <= f)
            {
                return Err(format!(
                    "automation for {} {} has a bad or unordered point",
                    l.target.track, p
                ));
            }
            last = Some(pt.frame);
        }
    }

    // tempo map and markers
    if let Some(first) = s.tempo.first() {
        if first.frame != 0 {
            return Err("the tempo map must start at frame 0".into());
        }
    }
    let mut last: Option<u64> = None;
    for t in &s.tempo {
        if t.frame > MAX_FRAME
            || last.is_some_and(|f| t.frame <= f)
            || !finite_in(t.bpm, 20.0, 999.0)
        {
            return Err(
                "the tempo map has an unordered point or a tempo outside 20 to 999 bpm".into(),
            );
        }
        if !(1..=32).contains(&t.numerator) || ![1, 2, 4, 8, 16, 32].contains(&t.denominator) {
            return Err("the tempo map has an invalid time signature".into());
        }
        last = Some(t.frame);
    }
    let mut marker_ids = HashSet::new();
    for m in &s.markers {
        if !id_ok(&m.id)
            || !marker_ids.insert(m.id.as_str())
            || !text_ok(&m.name, MAX_NAME)
            || m.frame > MAX_FRAME
            || m.end.is_some_and(|e| e <= m.frame || e > MAX_FRAME)
        {
            return Err(format!("marker {:?} is not valid", m.id));
        }
    }

    // playlists: alternate versions of an audio track's clips; the active one is the one the track holds, so it keeps none here
    let mut playlist_ids = HashSet::new();
    let mut active_of: HashSet<&str> = HashSet::new();
    for pl in &s.playlists {
        if !id_ok(&pl.id) || !playlist_ids.insert(pl.id.as_str()) || !text_ok(&pl.name, MAX_NAME) {
            return Err(format!("playlist {:?} is not valid", pl.id));
        }
        if kind.get(pl.track.as_str()) != Some(&TrackKind::Audio) {
            return Err(format!(
                "playlist {} belongs to a track that is not an audio track",
                pl.id
            ));
        }
        if pl.active && (!active_of.insert(pl.track.as_str()) || !pl.clips.is_empty()) {
            return Err(format!(
                "track {} has a second active playlist, or an active one that keeps clips",
                pl.track
            ));
        }
        for c in &pl.clips {
            clips += 1;
            if clips > MAX_CLIPS {
                return Err("the session holds more clips than the format allows".into());
            }
            if !id_ok(&c.id) || !clip_ids.insert(&c.id) {
                return Err(format!("clip id {:?} is not valid or is used twice", c.id));
            }
            let Some(&(mrate, mframes)) = media.get(c.media.as_str()) else {
                return Err(format!(
                    "playlist clip {} refers to media {} that is not in the session",
                    c.id, c.media
                ));
            };
            if c.length == 0
                || c.start > MAX_FRAME
                || c.offset > MAX_FRAME
                || c.length > MAX_FRAME
                || c.fade_in > c.length
                || c.fade_out > c.length
                || !finite_in(c.gain_db, -150.0, 24.0)
            {
                return Err(format!("playlist clip {} is not valid", c.id));
            }
            if mframes > 0
                && c.offset + c.length
                    > (mframes as u128 * s.sample_rate as u128 / mrate as u128) as u64
            {
                return Err(format!(
                    "playlist clip {} reaches past the end of its media",
                    c.id
                ));
            }
        }
    }

    // the playback workspace
    let p = &s.playback;
    if (p.page.as_deref())
        .is_some_and(|x| x.len() > 32 || !x.bytes().all(|b| b.is_ascii_lowercase()))
    {
        return Err("the session names a page that cannot be".into());
    }
    if p.queue.len() > MAX_QUEUE || p.queue.iter().any(|q| !path_ok(q)) {
        return Err("the playback queue has an invalid path or too many tracks".into());
    }
    if p.queue_relative.len() > p.queue.len()
        || p.queue_relative.iter().flatten().any(|r| !path_ok(r))
    {
        return Err("the playback queue has invalid relative paths".into());
    }
    if p.queue_index < -1
        || p.queue_index >= p.queue.len() as i64
        || !p.position_secs.is_finite()
        || p.position_secs < 0.0
    {
        return Err("the playback position is invalid".into());
    }
    if p.layout.as_deref().is_some_and(|l| l.len() > MAX_LAYOUT)
        || p.hrtf.as_deref().is_some_and(|h| !path_ok(h))
    {
        return Err("the playback speaker array or HRTF reference is invalid".into());
    }
    Ok(())
}

/// Tracks send to buses and the master, and key each other's gates and compressors; a loop in that graph would make a signal
/// wait for itself. Depth-first search over the outputs, sends and keys, with the three standard colours.
fn routing_has_no_loop(s: &Session) -> Result<(), String> {
    let index: HashMap<&str, usize> = s
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.id.as_str(), i))
        .collect();
    let mut edges: Vec<Vec<usize>> = s
        .tracks
        .iter()
        .map(|t| {
            t.output
                .iter()
                .map(|o| o.as_str())
                .chain(t.sends.iter().map(|x| x.target.as_str()))
                .filter_map(|id| index.get(id).copied())
                .collect()
        })
        .collect();
    for (i, t) in s.tracks.iter().enumerate() {
        for from in t.strip.keys().filter_map(|k| index.get(k)) {
            edges[*from].push(i);
        }
    }
    // 0 = unvisited, 1 = on the current path, 2 = done
    let mut state = vec![0u8; s.tracks.len()];
    for start in 0..s.tracks.len() {
        if state[start] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
        state[start] = 1;
        while let Some(&mut (node, ref mut next)) = stack.last_mut() {
            if *next < edges[node].len() {
                let to = edges[node][*next];
                *next += 1;
                match state[to] {
                    1 => {
                        return Err(format!(
                            "that would make a routing loop: {} would feed back into itself",
                            s.tracks[to].name
                        ))
                    }
                    0 => {
                        state[to] = 1;
                        stack.push((to, 0));
                    }
                    _ => {}
                }
            } else {
                state[node] = 2;
                stack.pop();
            }
        }
    }
    Ok(())
}
