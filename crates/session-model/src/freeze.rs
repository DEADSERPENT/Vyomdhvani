//! Frozen tracks (ENG-16). A frozen track plays a finished take of its clips and its strip. Its fader, pan, mute, sends and output stay
//! free; what went into the take cannot change until the track is unfrozen. The name of a take is never used twice, so going back
//! and forward through the history always meets the take that belongs to the state it lands on.

use crate::{Command, Session, Track};

/// The lanes of a track that were part of its take.
fn lanes<'a>(s: &'a Session, t: &'a Track) -> impl Iterator<Item = &'a crate::Lane> {
    let on = |p: &str| p.starts_with("fx.") || p.starts_with("rack.");
    s.automation
        .iter()
        .filter(move |l| l.target.track == t.id && on(&l.target.param) && !l.points.is_empty())
}

/// The files and parts a track plays, through its clips and its effects.
pub fn plays<'a>(s: &'a Session, t: &'a Track) -> impl Iterator<Item = &'a str> {
    let clips = t.clips.iter().map(|c| c.media.as_str());
    let rack = t.strip.rack.iter().filter_map(|x| x.media.as_deref());
    clips.chain(rack).flat_map(move |id| {
        let m = s.media.iter().find(|m| m.id == id);
        let recipe = m.and_then(|m| m.recipe.as_deref());
        recipe
            .into_iter()
            .flat_map(|r| r.files())
            .chain(std::iter::once(id))
    })
}

/// Whether an edit leaves alone what is frozen, or which track it would have changed.
pub fn check(before: &Session, after: &Session) -> Result<(), String> {
    for t in after.tracks.iter().filter(|t| t.frozen.is_some()) {
        let Some(old) = before.tracks.iter().find(|o| o.id == t.id) else {
            continue;
        };
        // thawed and frozen anew, or frozen by this very edit
        if old.frozen != t.frozen {
            continue;
        }
        let same = old.clips == t.clips
            && old.strip == t.strip
            && before.tempo == after.tempo
            && lanes(before, old).eq(lanes(after, t));
        if !same {
            return Err(format!("{} is frozen. Unfreeze it to change it", t.name));
        }
    }
    Ok(())
}

/// A name for a take that nothing in the session has. `taken` tells of names used before, still in the history.
fn fresh(s: &Session, taken: &dyn Fn(&str) -> bool) -> impl FnMut() -> String {
    let mut n = 0u64;
    let used: Vec<String> = s.tracks.iter().filter_map(|t| t.frozen.clone()).collect();
    let used: Vec<String> = (s.media.iter().map(|m| m.id.clone())).chain(used).collect();
    let mut free = Vec::new();
    while free.len() < s.tracks.len() + 1 {
        n += 1;
        let id = format!("f-{n}");
        if !used.contains(&id) && !taken(&id) {
            free.push(id);
        }
    }
    free.reverse();
    move || free.pop().expect("one for every track")
}

pub fn freeze(s: &Session, track: &str, taken: &dyn Fn(&str) -> bool) -> Result<Command, String> {
    let t = (s.tracks.iter().find(|t| t.id == track)).ok_or("there is no such track")?;
    if t.kind != crate::TrackKind::Audio || t.clips.is_empty() {
        return Err("only a track with clips can be frozen".into());
    }
    if t.frozen.is_some() {
        return Err(format!("{} is frozen already", t.name));
    }
    if t.strip.keys().next().is_some() {
        return Err(format!(
            "{} answers to another channel through a key. Bounce it instead",
            t.name
        ));
    }
    let mut n = t.clone();
    n.frozen = Some(fresh(s, taken)());
    Ok(Command::SetTrack { track: n })
}

pub fn thaw(s: &Session, track: &str) -> Result<Command, String> {
    let t = (s.tracks.iter().find(|t| t.id == track)).ok_or("there is no such track")?;
    if t.frozen.is_none() {
        return Err(format!("{} is not frozen", t.name));
    }
    let mut n = t.clone();
    n.frozen = None;
    Ok(Command::SetTrack { track: n })
}

/// New takes for the frozen tracks an edit goes under: `changed` names them.
pub fn again(
    s: &Session,
    taken: &dyn Fn(&str) -> bool,
    changed: &dyn Fn(&Track) -> bool,
) -> Vec<Command> {
    let mut name = fresh(s, taken);
    (s.tracks.iter())
        .filter(|t| t.frozen.is_some() && changed(t))
        .map(|t| {
            let mut n = t.clone();
            n.frozen = Some(name());
            Command::SetTrack { track: n }
        })
        .collect()
}
