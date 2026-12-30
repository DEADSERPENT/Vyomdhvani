//! Clip editing (M2, REC-04 to REC-06, ENG-12): each edit builds a [`Command`] from the session as it is now, so it goes
//! through the history like any other edit and has an exact inverse. Nothing here touches a source file: a clip only
//! says which part of its media to play (`offset`, `length`), so every edit can be reverted.

use crate::{Clip, Command, Session, TrackKind};

fn locate<'a>(s: &'a Session, id: &str) -> Result<(usize, usize, &'a Clip), String> {
    for (ti, t) in s.tracks.iter().enumerate() {
        if let Some((ci, c)) = t.clips.iter().enumerate().find(|(_, c)| c.id == id) {
            return Ok((ti, ci, c));
        }
    }
    Err(format!("there is no clip {id}"))
}

/// Session frames of the media that a clip may reach, or `u64::MAX` when the length of the media is not known yet.
fn available(s: &Session, media: &str) -> u64 {
    match s.media.iter().find(|m| m.id == media) {
        Some(m) if m.frames > 0 && m.sample_rate > 0 => {
            (m.frames as u128 * s.sample_rate as u128 / m.sample_rate as u128) as u64
        }
        _ => u64::MAX,
    }
}

/// Where a clip starting at `start` goes among the clips of a track, which are kept in order of start.
fn index_for(clips: &[Clip], skip: Option<&str>, start: u64) -> usize {
    clips
        .iter()
        .filter(|c| Some(c.id.as_str()) != skip)
        .take_while(|c| c.start <= start)
        .count()
}

/// Put a new clip on a track at the place its start gives it.
pub fn add_clip(s: &Session, track: &str, clip: Clip) -> Result<Command, String> {
    let t = s
        .tracks
        .iter()
        .find(|t| t.id == track)
        .ok_or_else(|| format!("there is no track {track}"))?;
    if t.kind != TrackKind::Audio {
        return Err("only audio tracks hold clips".into());
    }
    let index = index_for(&t.clips, None, clip.start);
    Ok(Command::InsertClip {
        track: track.into(),
        index,
        clip,
    })
}

/// Cut a clip in two at a timeline frame. Both halves keep playing the same part of the source, so together they sound as the
/// clip did; the fade-in stays on the first half and the fade-out on the second.
pub fn split_clip(s: &Session, id: &str, at: u64, new_id: &str) -> Result<Command, String> {
    let (ti, ci, c) = locate(s, id)?;
    if at <= c.start || at >= c.start + c.length {
        return Err("the cut has to fall inside the clip".into());
    }
    let first = at - c.start;
    let mut left = c.clone();
    left.length = first;
    left.fade_out = 0;
    left.fade_in = c.fade_in.min(first);
    let mut right = c.clone();
    right.id = new_id.into();
    right.start = at;
    right.offset = c.offset + first;
    right.length = c.length - first;
    right.fade_in = 0;
    right.fade_out = c.fade_out.min(right.length);
    if c.reversed {
        // the first half on the timeline is the last half of the source
        left.offset = c.offset + right.length;
        right.offset = c.offset;
    }
    Ok(Command::Batch {
        commands: vec![
            Command::SetClip { clip: left },
            Command::InsertClip {
                track: s.tracks[ti].id.clone(),
                index: ci + 1,
                clip: right,
            },
        ],
    })
}

/// Move the start and end of a clip. The part of the source that plays moves with the edges, so the audio that stays does not
/// shift against the timeline. The start cannot go before the beginning of the source.
pub fn trim_clip(s: &Session, id: &str, new_start: u64, new_end: u64) -> Result<Command, String> {
    let (_, _, c) = locate(s, id)?;
    if new_end <= new_start {
        return Err("a clip needs a length".into());
    }
    // backwards, the start of the audio is where the clip ends
    let before = if c.reversed {
        available(s, &c.media).saturating_sub(c.offset + c.length)
    } else {
        c.offset
    };
    if new_start < c.start.saturating_sub(before) {
        return Err("that is before the start of the audio".into());
    }
    let length = new_end - new_start;
    let offset = if c.reversed {
        (c.offset + c.start + c.length).checked_sub(new_end)
    } else {
        Some(c.offset + new_start - c.start)
    };
    let Some(offset) = offset.filter(|o| o.saturating_add(length) <= available(s, &c.media)) else {
        return Err("that is past the end of the audio".into());
    };
    let mut n = c.clone();
    n.start = new_start;
    n.offset = offset;
    n.length = length;
    n.fade_in = c.fade_in.min(length);
    n.fade_out = c.fade_out.min(length);
    Ok(Command::SetClip { clip: n })
}

/// Move a clip to a new start, and to another track when `to_track` is given.
pub fn move_clip(
    s: &Session,
    id: &str,
    new_start: u64,
    to_track: Option<&str>,
) -> Result<Command, String> {
    let (ti, _, c) = locate(s, id)?;
    let mut n = c.clone();
    n.start = new_start;
    let target = match to_track {
        Some(t) => s
            .tracks
            .iter()
            .find(|x| x.id == t)
            .ok_or_else(|| format!("there is no track {t}"))?,
        None => &s.tracks[ti],
    };
    let set = Command::SetClip { clip: n };
    let index = index_for(&target.clips, Some(id), new_start);
    let current = s.tracks[ti].clips.iter().position(|x| x.id == id);
    if target.id == s.tracks[ti].id && current == Some(index) {
        return Ok(set);
    }
    Ok(Command::Batch {
        commands: vec![
            set,
            Command::MoveClip {
                id: id.into(),
                track: target.id.clone(),
                index,
            },
        ],
    })
}

/// A copy of a clip placed at `at` on the same track (or on `to_track`).
pub fn duplicate_clip(
    s: &Session,
    id: &str,
    new_id: &str,
    at: u64,
    to_track: Option<&str>,
) -> Result<Command, String> {
    let (ti, _, c) = locate(s, id)?;
    let mut n = c.clone();
    n.id = new_id.into();
    n.start = at;
    let track = to_track.unwrap_or(&s.tracks[ti].id);
    add_clip(s, track, n)
}

pub fn delete_clip(s: &Session, id: &str) -> Result<Command, String> {
    locate(s, id)?;
    Ok(Command::RemoveClip { id: id.into() })
}

/// Independent gain for one clip, in dB.
pub fn set_clip_gain(s: &Session, id: &str, gain_db: f64) -> Result<Command, String> {
    let (_, _, c) = locate(s, id)?;
    let mut n = c.clone();
    n.gain_db = gain_db;
    Ok(Command::SetClip { clip: n })
}

pub fn set_clip_fades(
    s: &Session,
    id: &str,
    fade_in: u64,
    fade_out: u64,
) -> Result<Command, String> {
    let (_, _, c) = locate(s, id)?;
    let mut n = c.clone();
    n.fade_in = fade_in;
    n.fade_out = fade_out;
    Ok(Command::SetClip { clip: n })
}

/// Turn a clip round: the same part of its source, from the end to the start. Its fades stay where they are on the timeline.
pub fn reverse_clip(s: &Session, id: &str) -> Result<Command, String> {
    let (_, _, c) = locate(s, id)?;
    let mut n = c.clone();
    n.reversed = !c.reversed;
    Ok(Command::SetClip { clip: n })
}

pub fn set_clip_mute(s: &Session, id: &str, mute: bool) -> Result<Command, String> {
    let (_, _, c) = locate(s, id)?;
    let mut n = c.clone();
    n.mute = mute;
    Ok(Command::SetClip { clip: n })
}

/// A crossfade between two clips of one track, the first before the second. Where they overlap, the overlap is the crossfade:
/// the first fades out and the second fades in over it, so the level stays even. Where they only touch, the first clip is
/// lengthened by `length` frames of its own source to make the overlap, and the audio of neither clip moves.
pub fn crossfade(s: &Session, first: &str, second: &str, length: u64) -> Result<Command, String> {
    let (t1, _, a) = locate(s, first)?;
    let (t2, _, b) = locate(s, second)?;
    if t1 != t2 {
        return Err("a crossfade needs two clips on one track".into());
    }
    if a.start >= b.start {
        return Err("choose the earlier clip first".into());
    }
    let a_end = a.start + a.length;
    let (mut na, mut nb) = (a.clone(), b.clone());
    let overlap = if a_end > b.start {
        a_end.min(b.start + b.length) - b.start
    } else if a_end == b.start {
        if length == 0 {
            return Err("give the crossfade a length".into());
        }
        let want = length.min(b.length);
        let more = if na.reversed {
            na.offset
        } else {
            available(s, &a.media).saturating_sub(na.offset + na.length)
        };
        if want > more {
            return Err("the first clip has no more audio to fade into".into());
        }
        if na.reversed {
            na.offset -= want;
        }
        na.length += want;
        want
    } else {
        return Err("the clips do not touch".into());
    };
    na.fade_out = overlap;
    nb.fade_in = overlap;
    Ok(Command::Batch {
        commands: vec![Command::SetClip { clip: na }, Command::SetClip { clip: nb }],
    })
}
