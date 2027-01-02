//! Where a track is in the room, and where the listener is (M5, SP-07 to SP-10).
//!
//! Metres, as one faces the front: `x` to the right, `y` ahead, `z` up. The listener begins in the middle, at 0, 0, 0. A track with a
//! place is an object: it is heard from there, and its pan is not used. Every number here can have an automation lane, which is how
//! objects and the listener move.

use crate::{automation, Command, Curve, Lane, Point, Session, Target, Track, TrackKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The furthest anything can be from the middle along each axis.
pub const FAR: f64 = 100.0;
/// The distance at which an object is as loud as it is.
pub const REFERENCE: f64 = 1.0;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// How large it is, across, in metres: it looks wider the nearer it is.
    pub size: f64,
    /// How far it is spread around the listener whatever its distance: 0 is a point, 1 is all round.
    pub spread: f64,
    /// The way it faces, in degrees clockwise from the front.
    pub facing: f64,
    /// How much of its sound goes the way it faces: 0 sounds the same from every side.
    pub directivity: f64,
    /// How fast it gets quieter with distance: 1 is 6 dB for each doubling, as in open air.
    pub rolloff: f64,
    /// How much of the change of pitch of something that moves is heard: 1 is as in air.
    pub doppler: f64,
    /// Let the air take the highs away over distance.
    pub air: bool,
    /// It stays where it is around the head, however the listener moves and turns.
    pub head_locked: bool,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 2.0,
            z: 0.0,
            size: 0.0,
            spread: 0.0,
            facing: 180.0,
            directivity: 0.0,
            rolloff: 1.0,
            doppler: 0.0,
            air: true,
            head_locked: false,
        }
    }
}

/// Where the listener is and which way they look: degrees clockwise, up, and leaning to the right.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Listener {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
}

impl Listener {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Where the listener is, or where everything is, kept under a name to go back to.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Standing {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub listener: Listener,
    /// Where each track was. Empty for a place to listen from, which moves nothing but the listener.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub places: BTreeMap<String, [f64; 3]>,
}

pub const MAX_STANDINGS: usize = 128;

/// A number of a place that a lane can move.
pub struct Move<T> {
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    pub of: fn(&mut T) -> &mut f64,
}

/// The interface has the same list in `frontend/src/lib/space.ts`; a test compares the two.
pub const OF_PLACE: &[Move<Place>] = &[
    Move {
        name: "space.x",
        min: -FAR,
        max: FAR,
        of: |p| &mut p.x,
    },
    Move {
        name: "space.y",
        min: -FAR,
        max: FAR,
        of: |p| &mut p.y,
    },
    Move {
        name: "space.z",
        min: -FAR,
        max: FAR,
        of: |p| &mut p.z,
    },
    Move {
        name: "space.size",
        min: 0.0,
        max: 50.0,
        of: |p| &mut p.size,
    },
    Move {
        name: "space.spread",
        min: 0.0,
        max: 1.0,
        of: |p| &mut p.spread,
    },
    Move {
        name: "space.facing",
        min: -3600.0,
        max: 3600.0,
        of: |p| &mut p.facing,
    },
    Move {
        name: "space.directivity",
        min: 0.0,
        max: 1.0,
        of: |p| &mut p.directivity,
    },
];

/// The listener's lanes are on the master, where everything is heard.
pub const OF_LISTENER: &[Move<Listener>] = &[
    Move {
        name: "listener.x",
        min: -FAR,
        max: FAR,
        of: |l| &mut l.x,
    },
    Move {
        name: "listener.y",
        min: -FAR,
        max: FAR,
        of: |l| &mut l.y,
    },
    Move {
        name: "listener.z",
        min: -FAR,
        max: FAR,
        of: |l| &mut l.z,
    },
    Move {
        name: "listener.yaw",
        min: -3600.0,
        max: 3600.0,
        of: |l| &mut l.yaw,
    },
    Move {
        name: "listener.pitch",
        min: -90.0,
        max: 90.0,
        of: |l| &mut l.pitch,
    },
    Move {
        name: "listener.roll",
        min: -180.0,
        max: 180.0,
        of: |l| &mut l.roll,
    },
];

/// The range of a lane of a place or of the listener, or None when this track has no such thing.
pub fn range(t: &Track, name: &str) -> Option<(f64, f64)> {
    if t.kind == TrackKind::Master {
        let m = OF_LISTENER.iter().find(|m| m.name == name)?;
        return Some((m.min, m.max));
    }
    t.place.as_ref()?;
    let m = OF_PLACE.iter().find(|m| m.name == name)?;
    Some((m.min, m.max))
}

fn lane<'a>(s: &'a Session, track: &str, param: &str) -> Option<&'a Lane> {
    (s.automation.iter())
        .find(|l| l.target.track == track && l.target.param == param && !l.points.is_empty())
}

/// Everything as it is at a frame, or the listener alone.
pub fn stand(s: &Session, id: String, name: String, all: bool, frame: u64) -> Standing {
    let at = |track: &str, param: &str, still: f64| {
        lane(s, track, param).map_or(still, |l| automation::value_at(&l.points, frame, false))
    };
    let mut listener = s.listener;
    if let Some(m) = s.tracks.iter().find(|t| t.kind == TrackKind::Master) {
        for q in OF_LISTENER {
            let v = (q.of)(&mut listener);
            *v = at(&m.id, q.name, *v);
        }
    }
    let placed = (s.tracks.iter()).filter_map(|t| Some((t, t.place.as_ref()?)));
    let places = (placed.filter(|_| all))
        .map(|(t, p)| {
            let p = [
                at(&t.id, "space.x", p.x),
                at(&t.id, "space.y", p.y),
                at(&t.id, "space.z", p.z),
            ];
            (t.id.clone(), p)
        })
        .collect();
    Standing {
        id,
        name,
        listener,
        places,
    }
}

/// The edits that take the room to where it was kept: at once, or from `frame` on over `glide` frames. What does not move with the
/// music is set; what does, and everything that glides, goes there in its lane, and after that as its lane has it.
pub fn go(s: &Session, to: &Standing, frame: u64, glide: u64) -> Vec<Command> {
    let (mut out, mut new) = (Vec::new(), s.automation.len());
    let mut lead = |track: &str, name: &str, still: f64, to: f64, turns: bool| -> Option<f64> {
        let old = lane(s, track, name);
        let Some(points) = old.map(|l| &l.points[..]).or((glide > 0).then_some(&[])) else {
            return Some(to);
        };
        let from = if points.is_empty() {
            still
        } else {
            automation::value_at(points, frame, false)
        };
        // the short way round
        let near = from + (to - from + 180.0).rem_euclid(360.0) - 180.0;
        let to = if turns && near.abs() <= 3600.0 {
            near
        } else {
            to
        };
        if (to - from).abs() < 1e-9 {
            return None;
        }
        let end = frame + glide;
        let mut line: Vec<Point> = (points.iter().filter(|p| p.frame < frame).copied()).collect();
        let mut add = |frame, value, curve| {
            line.retain(|p| p.frame != frame);
            line.push(Point {
                frame,
                value,
                curve,
            });
        };
        if glide > 0 {
            add(frame, from, Curve::Smooth);
        } else if frame > 0 {
            add(frame - 1, from, Curve::Step);
        }
        add(end, to, Curve::Linear);
        line.extend(points.iter().filter(|p| p.frame > end));
        let target = Target {
            track: track.into(),
            param: name.into(),
        };
        out.push(if s.automation.iter().any(|l| l.target == target) {
            Command::SetLanePoints {
                target,
                points: line,
            }
        } else {
            new += 1;
            Command::InsertLane {
                index: new - 1,
                lane: Lane {
                    target,
                    points: line,
                },
            }
        });
        None
    };
    let (mut listener, mut there) = (s.listener, to.listener);
    if let Some(m) = s.tracks.iter().find(|t| t.kind == TrackKind::Master) {
        for q in OF_LISTENER {
            let (v, t) = ((q.of)(&mut listener), *(q.of)(&mut there));
            if let Some(t) = lead(&m.id, q.name, *v, t, q.name == "listener.yaw") {
                *v = t;
            }
        }
    }
    let mut tracks = Vec::new();
    for t in &s.tracks {
        let (Some(p), Some(at)) = (&t.place, to.places.get(&t.id)) else {
            continue;
        };
        let mut p = p.clone();
        for (q, &at) in OF_PLACE.iter().zip(at) {
            let v = (q.of)(&mut p);
            if let Some(t) = lead(&t.id, q.name, *v, at, false) {
                *v = t;
            }
        }
        if t.place.as_ref() != Some(&p) {
            let mut track = t.clone();
            track.place = Some(p);
            tracks.push(Command::SetTrack { track });
        }
    }
    if listener != s.listener {
        out.push(Command::SetListener { listener });
    }
    out.extend(tracks);
    out
}

pub(crate) fn check(s: &Session) -> Result<(), String> {
    if s.standings.len() > MAX_STANDINGS {
        return Err("too many kept positions".into());
    }
    let mut seen = std::collections::HashSet::new();
    for x in &s.standings {
        let mut l = x.listener;
        let fine = (OF_LISTENER.iter()).all(|m| {
            let v = *(m.of)(&mut l);
            v.is_finite() && (m.min..=m.max).contains(&v)
        }) && (x.places.values().flatten()).all(|v| v.is_finite() && v.abs() <= FAR);
        if !fine || !seen.insert(&x.id) {
            return Err(format!("the kept position {} is not valid", x.id));
        }
    }
    for t in &s.tracks {
        let Some(p) = &t.place else { continue };
        if t.kind == TrackKind::Master {
            return Err("the master has no place in the room".into());
        }
        let mut p = p.clone();
        let fine = |v: f64, lo: f64, hi: f64| v.is_finite() && (lo..=hi).contains(&v);
        let held = OF_PLACE.iter().all(|m| fine(*(m.of)(&mut p), m.min, m.max));
        if !held || !fine(p.rolloff, 0.0, 4.0) || !fine(p.doppler, 0.0, 4.0) {
            return Err(format!("track {} has a place that is out of range", t.id));
        }
    }
    let mut l = s.listener;
    let held = (OF_LISTENER.iter()).all(|m| {
        let v = *(m.of)(&mut l);
        v.is_finite() && (m.min..=m.max).contains(&v)
    });
    if !held {
        return Err("the listener is out of range".into());
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------------ what is heard

/// An object as the listener has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    /// Clockwise from straight ahead, and up, in degrees.
    pub azimuth: f64,
    pub elevation: f64,
    /// Metres.
    pub distance: f64,
    /// Level from distance and facing, linear.
    pub gain: f64,
    /// Half of the angle it covers, in degrees.
    pub half_width: f64,
    /// How far it is turned away, 0 to 1, times its directivity: this much of its highs is gone.
    pub away: f64,
}

/// What the listener hears of an object.
pub fn heard(p: &Place, l: &Listener) -> Heard {
    let (mut v, distance) = if p.head_locked {
        ([p.x, p.y, p.z], (p.x * p.x + p.y * p.y + p.z * p.z).sqrt())
    } else {
        let d = [p.x - l.x, p.y - l.y, p.z - l.z];
        (d, (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
    };
    let world = v;
    if !p.head_locked {
        v = turned(v, l);
    }
    let level = (v[0] * v[0] + v[1] * v[1]).sqrt();
    // straight above there is no side: keep to the front
    let azimuth = if level < 1e-9 {
        0.0
    } else {
        v[0].atan2(v[1]).to_degrees()
    };
    let elevation = if distance < 1e-9 {
        0.0
    } else {
        v[2].atan2(level).to_degrees()
    };
    // closer than this it gets no louder: inside the head there is no distance to speak of
    let near = distance.max(0.25);
    let fall = (REFERENCE / near).powf(p.rolloff);
    // which way the listener is from it, against the way it faces
    let away = if p.directivity > 0.0 && distance > 1e-9 {
        let f = p.facing.to_radians();
        let cos = -(world[0] * f.sin() + world[1] * f.cos()) / distance;
        p.directivity * (1.0 - cos.clamp(-1.0, 1.0)) / 2.0
    } else {
        0.0
    };
    let by_size = (p.size / 2.0).atan2(distance.max(1e-3)).to_degrees();
    Heard {
        azimuth,
        elevation,
        distance,
        gain: fall * (1.0 - 0.75 * away),
        half_width: (by_size + p.spread * 180.0).min(180.0),
        away,
    }
}

/// A direction as it is for a listener who has turned.
fn turned(v: [f64; 3], l: &Listener) -> [f64; 3] {
    let (ys, yc) = l.yaw.to_radians().sin_cos();
    let (x, y, z) = (v[0] * yc - v[1] * ys, v[0] * ys + v[1] * yc, v[2]);
    let (ps, pc) = l.pitch.to_radians().sin_cos();
    let (y, z) = (y * pc + z * ps, z * pc - y * ps);
    let (rs, rc) = l.roll.to_radians().sin_cos();
    [x * rc - z * rs, y, z * rc + x * rs]
}

/// The coefficient of the one-pole low-pass that air of this many metres, or a source turned away, comes to. 1 leaves all through.
pub fn dulled(rate: u32, metres: f64, away: f64) -> f64 {
    // about what ISO 9613-1 gives at 20 degrees and 50 % humidity: 3 dB are gone at 10 kHz after 19 m, and at 2 kHz after 300 m
    let by_air = 10_000.0 * (19.0 / metres.max(0.01)).powf(0.58);
    let by_turn = if away > 0.0 {
        40_000.0 * 0.03f64.powf(away)
    } else {
        f64::INFINITY
    };
    let hz = 1.0 / (1.0 / by_air.powi(2) + 1.0 / by_turn.powi(2)).sqrt();
    if hz >= rate as f64 * 0.45 {
        1.0
    } else {
        1.0 - (-std::f64::consts::TAU * hz / rate as f64).exp()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, y: f64, z: f64) -> Place {
        Place {
            x,
            y,
            z,
            ..Place::default()
        }
    }

    #[test]
    fn the_room_goes_to_where_it_was_kept_at_once_or_over_time() {
        let mut s = Session::new("t", "t");
        let track = |id: &str, kind: &str, place: Option<Place>| -> Track {
            let mut t: Track =
                serde_json::from_value(serde_json::json!({ "id": id, "name": id, "kind": kind }))
                    .unwrap();
            t.place = place;
            t
        };
        s.tracks = vec![
            track("a", "audio", Some(at(1.0, 2.0, 0.0))),
            track("master", "master", None),
        ];
        s.listener.yaw = 170.0;
        let here = stand(&s, "1".into(), "Here".into(), true, 0);
        let mut there = here.clone();
        there.listener.yaw = -170.0;
        there.places.insert("a".into(), [-3.0, 2.0, 1.0]);
        let run = |s: &mut Session, c: Vec<Command>| {
            crate::apply(s, &Command::Batch { commands: c }).unwrap()
        };
        let as_kept = |s: &Session, f: u64| stand(s, "1".into(), "Here".into(), true, f);

        // nothing moves with the music: it is set, and one step brings it back
        let mut one = s.clone();
        let back = run(&mut one, go(&s, &there, 500, 0));
        assert!(one.automation.is_empty() && as_kept(&one, 0) == there);
        crate::apply(&mut one, &back).unwrap();
        assert!(one == s && go(&s, &here, 500, 0).is_empty());

        // over time: still before, there after, the short way round, and only what moves has a lane
        run(&mut one, go(&s, &there, 1000, 1000));
        assert_eq!(one.automation.len(), 3);
        assert_eq!(as_kept(&one, 1000), here);
        assert_eq!(as_kept(&one, 2000).places, there.places);
        assert!((as_kept(&one, 1500).listener.yaw - 180.0).abs() < 1e-9);
        assert!((as_kept(&one, 1500).places["a"][0] + 1.0).abs() < 1e-9);

        // what has a lane by now is cut to in it, and is as it was up to then
        let c = go(&one, &here, 3000, 0);
        run(&mut one, c);
        assert_eq!(as_kept(&one, 2999).places, there.places);
        assert_eq!(as_kept(&one, 3000).places, here.places);
        crate::validate(&one).unwrap();
    }

    #[test]
    fn a_place_is_heard_from_its_side_and_its_distance() {
        let l = Listener::default();
        for (p, az, el, d) in [
            (at(0.0, 2.0, 0.0), 0.0, 0.0, 2.0),
            (at(3.0, 0.0, 0.0), 90.0, 0.0, 3.0),
            (at(-1.0, 1.0, 0.0), -45.0, 0.0, 2f64.sqrt()),
            (at(0.0, 1.0, 1.0), 0.0, 45.0, 2f64.sqrt()),
            (at(0.0, 0.0, 5.0), 0.0, 90.0, 5.0),
        ] {
            let h = heard(&p, &l);
            assert!(
                (h.azimuth - az).abs() < 1e-9 && (h.elevation - el).abs() < 1e-9,
                "{h:?}"
            );
            assert!((h.distance - d).abs() < 1e-9);
        }
        // 6 dB for each doubling, and no louder inside the head
        let g = |y: f64| heard(&at(0.0, y, 0.0), &l).gain;
        assert!(
            (g(1.0) - 1.0).abs() < 1e-12
                && (g(2.0) - 0.5).abs() < 1e-12
                && (g(4.0) - 0.25).abs() < 1e-12
        );
        assert_eq!(g(0.0), g(0.2));
    }

    #[test]
    fn the_listener_turns_and_walks_and_what_is_locked_to_the_head_stays() {
        let mut p = at(0.0, 2.0, 0.0);
        let to_the_right = Listener {
            yaw: 90.0,
            ..Listener::default()
        };
        assert!((heard(&p, &to_the_right).azimuth + 90.0).abs() < 1e-9);
        let looking_up = Listener {
            pitch: 90.0,
            ..Listener::default()
        };
        assert!((heard(&p, &looking_up).elevation + 90.0).abs() < 1e-9);
        // leaning to the right brings the right ear down: what is above is then to the left
        let leaning = Listener {
            roll: 90.0,
            ..Listener::default()
        };
        assert!((heard(&at(0.0, 0.0, 1.0), &leaning).azimuth + 90.0).abs() < 1e-9);
        let walked = Listener {
            y: 4.0,
            ..Listener::default()
        };
        assert!((heard(&p, &walked).azimuth.abs() - 180.0).abs() < 1e-9);
        p.head_locked = true;
        assert!(
            heard(&p, &walked).azimuth.abs() < 1e-9
                && heard(&p, &to_the_right).azimuth.abs() < 1e-9
        );
    }

    #[test]
    fn size_is_wider_near_by_and_a_source_turned_away_is_quieter_and_duller() {
        let l = Listener::default();
        let wide = |y: f64| {
            heard(
                &Place {
                    size: 2.0,
                    ..at(0.0, y, 0.0)
                },
                &l,
            )
            .half_width
        };
        assert!((wide(1.0) - 45.0).abs() < 1e-9 && wide(10.0) < 6.0);
        assert_eq!(
            heard(
                &Place {
                    spread: 1.0,
                    ..at(0.0, 9.0, 0.0)
                },
                &l
            )
            .half_width,
            180.0
        );
        let facing = |f: f64| {
            heard(
                &Place {
                    facing: f,
                    directivity: 1.0,
                    ..at(0.0, 1.0, 0.0)
                },
                &l,
            )
        };
        let (to, from) = (facing(180.0), facing(0.0));
        assert!(to.away.abs() < 1e-9 && (from.away - 1.0).abs() < 1e-9);
        assert!((to.gain - 1.0).abs() < 1e-9 && from.gain < 0.3);
        assert_eq!(dulled(48_000, 1.0, 0.0), 1.0);
        assert!(dulled(48_000, 50.0, 0.0) < 0.65 && dulled(48_000, 1.0, 1.0) < 0.2);
    }
}
