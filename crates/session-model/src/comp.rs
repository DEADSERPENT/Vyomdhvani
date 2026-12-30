//! Takes and comping (M2, REC-06 to REC-09): replace a range of a track with a range of other audio. Used by punch and loop
//! recording and to build one performance from the best parts of several takes. No source file is changed.
//!
//! At a seam the clip that ends fades out over the frames in which the next one fades in. Fades are linear, so a seam between
//! two pieces of the same audio plays that audio exactly.

use crate::{Clip, Command, Session, TrackKind};

/// Length of the crossfade at a seam, in session frames (5 ms at 48 kHz).
pub const SEAM: u64 = 240;

fn end(c: &Clip) -> u64 {
    c.start + c.length
}

/// The part of a clip between two timeline frames. A fade goes with the edge it belongs to.
fn part(c: &Clip, from: u64, to: u64) -> Option<Clip> {
    let (a, b) = (from.max(c.start), to.min(end(c)));
    if a >= b {
        return None;
    }
    let mut n = c.clone();
    n.start = a;
    n.length = b - a;
    n.offset = c.offset + if c.reversed { end(c) - b } else { a - c.start };
    n.fade_in = if a == c.start {
        c.fade_in.min(n.length)
    } else {
        0
    };
    n.fade_out = if b == end(c) {
        c.fade_out.min(n.length)
    } else {
        0
    };
    Some(n)
}

/// `clips` with nothing left in `a..b`.
pub fn clear(clips: &[Clip], a: u64, b: u64, new_id: &mut dyn FnMut() -> String) -> Vec<Clip> {
    let mut out = Vec::with_capacity(clips.len() + 1);
    for c in clips {
        if end(c) <= a || c.start >= b {
            out.push(c.clone());
            continue;
        }
        // what is left of a clip that was only crossing over at an earlier seam goes with it
        let left = part(c, 0, a).filter(|l| l.length > l.fade_in.min(SEAM));
        let right = part(c, b, u64::MAX).filter(|r| r.length > r.fade_out.min(SEAM));
        let both = left.is_some() && right.is_some();
        if let Some(mut l) = left {
            l.fade_out = SEAM.min(l.length);
            out.push(l);
        }
        if let Some(mut r) = right {
            r.fade_in = SEAM.min(r.length);
            if both {
                r.id = new_id();
            }
            out.push(r);
        }
    }
    out
}

/// What `clips` hold in `a..b`, under new ids, reaching past both ends by the length of a seam where there is audio to do it.
pub fn section(clips: &[Clip], a: u64, b: u64, new_id: &mut dyn FnMut() -> String) -> Vec<Clip> {
    clips
        .iter()
        .filter(|c| end(c) > a && c.start < b)
        .filter_map(|c| {
            let mut n = part(c, a.saturating_sub(SEAM), b.saturating_add(SEAM))?;
            if n.start > c.start {
                n.fade_in = SEAM.min(n.length);
            }
            if end(&n) < end(c) {
                n.fade_out = SEAM.min(n.length);
            }
            n.id = new_id();
            Some(n)
        })
        .collect()
}

/// Two pieces of the same audio, in line and joined by a full crossfade, are one clip again.
fn heal(clips: &mut Vec<Clip>) {
    let mut i = 0;
    while i + 1 < clips.len() {
        let (p, q) = (&clips[i], &clips[i + 1]);
        let over = end(p).saturating_sub(q.start);
        let one = p.media == q.media
            && !p.reversed
            && !q.reversed
            && p.gain_db == q.gain_db
            && p.mute == q.mute
            && p.start + q.offset == q.start + p.offset
            && end(p) >= q.start
            && end(q) >= end(p)
            && p.fade_out == over
            && q.fade_in == over;
        if one {
            let q = clips.remove(i + 1);
            let p = &mut clips[i];
            p.length = end(&q) - p.start;
            p.fade_out = q.fade_out;
        } else {
            i += 1;
        }
    }
}

/// `clips` with `new` in place of what they held in `a..b`, in order of start.
pub fn replace(
    clips: &[Clip],
    new: Vec<Clip>,
    a: u64,
    b: u64,
    new_id: &mut dyn FnMut() -> String,
) -> Vec<Clip> {
    let mut out = clear(clips, a, b, new_id);
    out.extend(new);
    out.sort_by_key(|c| (c.start, end(c)));
    heal(&mut out);
    out
}

/// Give a track a new set of clips.
pub fn set_clips(s: &Session, track: &str, clips: Vec<Clip>) -> Result<Vec<Command>, String> {
    let t = s
        .tracks
        .iter()
        .find(|t| t.id == track && t.kind == TrackKind::Audio)
        .ok_or("only audio tracks hold clips")?;
    let mut out: Vec<Command> = t
        .clips
        .iter()
        .map(|c| Command::RemoveClip { id: c.id.clone() })
        .collect();
    out.extend(
        clips
            .into_iter()
            .enumerate()
            .map(|(index, clip)| Command::InsertClip {
                track: track.into(),
                index,
                clip,
            }),
    );
    Ok(out)
}

/// Use `a..b` of another version of a track in the one it holds now.
pub fn comp(
    s: &Session,
    track: &str,
    from: &str,
    a: u64,
    b: u64,
    new_id: &mut dyn FnMut() -> String,
) -> Result<Command, String> {
    if a >= b {
        return Err("choose a range to take".into());
    }
    let t = s
        .tracks
        .iter()
        .find(|t| t.id == track && t.kind == TrackKind::Audio)
        .ok_or("versions belong to audio tracks")?;
    let source = s
        .playlists
        .iter()
        .find(|p| p.id == from && p.track == track)
        .ok_or("there is no such version")?;
    if source.active {
        return Err("the track is already playing that version".into());
    }
    let new = section(&source.clips, a, b, new_id);
    let clips = replace(&t.clips, new, a, b, new_id);
    Ok(Command::Batch {
        commands: set_clips(s, track, clips)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(id: &str, media: &str, start: u64, offset: u64, length: u64) -> Clip {
        Clip {
            id: id.into(),
            media: media.into(),
            start,
            offset,
            length,
            gain_db: 0.0,
            fade_in: 0,
            fade_out: 0,
            mute: false,
            reversed: false,
        }
    }
    fn ids() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("n-{n}")
        }
    }
    /// Which source frame is heard at a timeline frame, and how loud: (media, source frame, weight).
    fn at(clips: &[Clip], f: u64) -> Vec<(String, u64, f64)> {
        let mut out: Vec<(String, u64, f64)> = Vec::new();
        for c in clips.iter().filter(|c| c.start <= f && f < end(c)) {
            let rel = f - c.start;
            let left = c.length - rel;
            let mut g = 1.0;
            if rel < c.fade_in {
                g *= (rel as f64 + 0.5) / c.fade_in as f64;
            }
            if left <= c.fade_out {
                g *= (left as f64 - 0.5) / c.fade_out as f64;
            }
            let src = c.offset + if c.reversed { left - 1 } else { rel };
            match out.iter_mut().find(|x| x.0 == c.media && x.1 == src) {
                Some(x) => x.2 += g,
                None => out.push((c.media.clone(), src, g)),
            }
        }
        out
    }

    #[test]
    fn a_replaced_range_plays_the_new_audio_inside_and_the_old_outside() {
        let mut id = ids();
        for reversed in [false, true] {
            let mut old = clip("a", "old", 1_000, 500, 20_000);
            old.reversed = reversed;
            let take = clip("b", "new", 0, 0, 40_000);
            let got = replace(
                &[old.clone()],
                section(&[take], 6_000, 9_000, &mut id),
                6_000,
                9_000,
                &mut id,
            );
            for f in (1_000..21_000).step_by(37) {
                let here = at(&got, f);
                let sum: f64 = here.iter().map(|x| x.2).sum();
                assert!((sum - 1.0).abs() < 1e-9, "frame {f}: {here:?}");
                if (6_000..9_000).contains(&f) {
                    assert_eq!(here, vec![("new".into(), f, 1.0)]);
                } else if !(6_000 - SEAM..9_000 + SEAM).contains(&f) {
                    assert_eq!(here, at(&[old.clone()], f));
                }
            }
        }
    }

    #[test]
    fn taking_the_same_audio_back_leaves_one_whole_clip() {
        let mut id = ids();
        let a = clip("a", "one", 0, 0, 48_000);
        let b = clip("b", "two", 0, 0, 48_000);
        let part = section(&[b], 10_000, 20_000, &mut id);
        let mixed = replace(std::slice::from_ref(&a), part, 10_000, 20_000, &mut id);
        assert_eq!(mixed.len(), 3);
        let back = section(std::slice::from_ref(&a), 10_000, 20_000, &mut id);
        let whole = replace(&mixed, back, 10_000, 20_000, &mut id);
        assert_eq!(whole, vec![a]);
    }

    #[test]
    fn an_empty_part_of_a_take_leaves_silence_and_edges_are_safe() {
        let mut id = ids();
        let a = clip("a", "one", 0, 0, 1_000);
        assert!(replace(std::slice::from_ref(&a), vec![], 0, 1_000, &mut id).is_empty());
        // shorter than a seam on both sides
        let got = replace(&[a], vec![], 100, 900, &mut id);
        assert_eq!(got.len(), 2);
        assert!(got
            .iter()
            .all(|c| c.fade_in <= c.length && c.fade_out <= c.length));
        assert!(got[0].id != got[1].id);
        assert!(section(&[], 0, 10, &mut id).is_empty());
    }
}
