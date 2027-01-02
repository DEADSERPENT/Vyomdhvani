//! Gate RG-07: every edit command can be undone and redone, with a reliable history. The coverage test runs thousands of
//! random edits, undos and redos over a rich session and checks, after each step, that the session is valid and equal to
//! the state it should have; it fails if any command kind was never applied.

use session_model::*;
use std::collections::BTreeMap;

fn media(id: &str, frames: u64) -> Media {
    Media {
        id: id.into(),
        path: format!("C:\\Audio\\{id}.wav"),
        relative: None,
        sample_rate: 48_000,
        channels: 2,
        frames,
        fingerprint: None,
        recipe: None,
    }
}

fn track(id: &str, kind: TrackKind) -> Track {
    Track {
        id: id.into(),
        name: id.to_uppercase(),
        kind,
        channels: 2,
        gain_db: 0.0,
        pan: 0.0,
        mute: false,
        solo: false,
        colour: None,
        folder: None,
        frozen: None,
        place: None,
        output: None,
        sends: vec![],
        strip: Default::default(),
        clips: vec![],
    }
}

fn clip(id: &str, media: &str, start: u64, length: u64) -> Clip {
    Clip {
        id: id.into(),
        media: media.into(),
        start,
        offset: 0,
        length,
        gain_db: 0.0,
        fade_in: 0,
        fade_out: 0,
        mute: false,
        reversed: false,
    }
}

fn base() -> Session {
    let mut s = Session::new("Mix", "test");
    s.id = "p-1".into();
    s.media = vec![media("m1", 0), media("m2", 480_000)];
    let mut a = track("a", TrackKind::Audio);
    a.clips = vec![
        clip("c1", "m1", 0, 1000),
        clip("c2", "m1", 2000, 1000),
        clip("c3", "m2", 5000, 400_000),
    ];
    a.output = Some("bus".into());
    let b = track("b", TrackKind::Audio);
    let mut bus = track("bus", TrackKind::Bus);
    bus.output = Some("master".into());
    s.tracks = vec![a, b, bus, track("master", TrackKind::Master)];
    s.automation = vec![Lane {
        target: Target {
            track: "a".into(),
            param: "gain".into(),
        },
        points: vec![Point {
            frame: 0,
            value: 0.0,
            curve: Curve::Linear,
        }],
    }];
    s.markers = vec![Marker {
        id: "k1".into(),
        name: "A".into(),
        frame: 10,
        end: Some(20),
    }];
    s
}

#[test]
fn edits_undo_and_redo_exactly_and_the_history_lists_every_step() {
    let original = base();
    let mut s = original.clone();
    let mut h = History::default();
    assert!(!h.can_undo() && !h.can_redo() && !h.is_dirty());
    let mut a = s.tracks[0].clone();
    a.gain_db = -6.0;
    h.exec(&mut s, "Track gain", Command::SetTrack { track: a })
        .unwrap();
    h.exec(
        &mut s,
        "Add clip",
        Command::InsertClip {
            track: "b".into(),
            index: 0,
            clip: clip("c9", "m2", 0, 5000),
        },
    )
    .unwrap();
    h.exec(
        &mut s,
        "Rename",
        Command::SetMeta {
            name: "Mix 2".into(),
            notes: "n".into(),
            sample_rate: 48_000,
        },
    )
    .unwrap();
    let after3 = s.clone();
    assert_eq!(
        h.items()
            .iter()
            .map(|i| i.label.as_str())
            .collect::<Vec<_>>(),
        ["Track gain", "Add clip", "Rename"]
    );
    assert_eq!(h.undo(&mut s).unwrap().as_deref(), Some("Rename"));
    assert_eq!(h.undo(&mut s).unwrap().as_deref(), Some("Add clip"));
    assert_eq!(s.tracks[1].clips.len(), 0);
    assert_eq!(
        h.items().iter().map(|i| i.done).collect::<Vec<_>>(),
        [true, false, false]
    );
    assert_eq!(h.undo(&mut s).unwrap().as_deref(), Some("Track gain"));
    assert_eq!(s, original, "three undos return the original exactly");
    assert_eq!(h.undo(&mut s).unwrap(), None, "nothing left to undo");
    h.redo(&mut s).unwrap();
    h.redo(&mut s).unwrap();
    h.redo(&mut s).unwrap();
    assert_eq!(s, after3, "three redos return the edited session exactly");
    assert_eq!(h.redo(&mut s).unwrap(), None);
    // a new edit after an undo ends the redo branch
    h.undo(&mut s).unwrap();
    h.exec(
        &mut s,
        "Notes",
        Command::SetMeta {
            name: "Mix 2".into(),
            notes: "other".into(),
            sample_rate: 48_000,
        },
    )
    .unwrap();
    assert!(!h.can_redo());
    assert_eq!(h.items().len(), 3);
}

#[test]
fn the_saved_state_is_tracked_through_undo_redo_and_new_edits() {
    let mut s = base();
    let mut h = History::default();
    let edit = |n: &str| Command::SetMeta {
        name: n.into(),
        notes: String::new(),
        sample_rate: 48_000,
    };
    h.exec(&mut s, "one", edit("one")).unwrap();
    assert!(h.is_dirty());
    h.mark_saved();
    assert!(!h.is_dirty());
    h.exec(&mut s, "two", edit("two")).unwrap();
    assert!(h.is_dirty());
    h.undo(&mut s).unwrap();
    assert!(!h.is_dirty(), "undoing back to the saved state is clean");
    h.redo(&mut s).unwrap();
    assert!(h.is_dirty());
    h.undo(&mut s).unwrap();
    h.undo(&mut s).unwrap();
    assert!(h.is_dirty(), "before the saved state is dirty");
    // saved at "one", undone, then a different edit replaces the branch: the saved state can no longer be reached
    h.redo(&mut s).unwrap();
    assert!(!h.is_dirty());
    h.undo(&mut s).unwrap();
    h.exec(&mut s, "three", edit("three")).unwrap();
    h.undo(&mut s).unwrap();
    h.redo(&mut s).unwrap();
    assert!(h.is_dirty());
    // a merged edit after a save is dirty even though it is the same step
    let mut s2 = base();
    let mut h2 = History::default();
    let mut t = s2.tracks[0].clone();
    t.gain_db = -1.0;
    h2.exec_merged(
        &mut s2,
        "a:gain",
        "Gain",
        Command::SetTrack { track: t.clone() },
    )
    .unwrap();
    h2.mark_saved();
    t.gain_db = -2.0;
    h2.exec_merged(&mut s2, "a:gain", "Gain", Command::SetTrack { track: t })
        .unwrap();
    assert!(h2.is_dirty());
}

#[test]
fn dragging_a_value_is_one_undo_step() {
    let original = base();
    let mut s = original.clone();
    let mut h = History::default();
    for i in 1..=200 {
        let mut t = s.tracks[0].clone();
        t.gain_db = -(i as f64) / 10.0;
        h.exec_merged(
            &mut s,
            "a:gain",
            "Track gain",
            Command::SetTrack { track: t },
        )
        .unwrap();
    }
    assert_eq!(h.items().len(), 1);
    assert_eq!(s.tracks[0].gain_db, -20.0);
    // a different value is a new step, and so is the same value after something else
    let mut t = s.tracks[0].clone();
    t.pan = 0.5;
    h.exec_merged(&mut s, "a:pan", "Track pan", Command::SetTrack { track: t })
        .unwrap();
    assert_eq!(h.items().len(), 2);
    h.undo(&mut s).unwrap();
    assert_eq!(s.tracks[0].pan, 0.0);
    h.undo(&mut s).unwrap();
    assert_eq!(s, original);
    // redo of the merged step restores the final value of the drag
    h.redo(&mut s).unwrap();
    assert_eq!(s.tracks[0].gain_db, -20.0);
}

#[test]
fn an_edit_that_would_break_the_session_is_refused_and_changes_nothing() {
    let mut s = base();
    let before = s.clone();
    let mut h = History::default();
    let bad: Vec<(&str, Command)> = vec![
        (
            "removing a bus that tracks output to",
            Command::RemoveTrack { id: "bus".into() },
        ),
        (
            "removing media a clip uses",
            Command::RemoveMedia { id: "m1".into() },
        ),
        (
            "a clip of missing media",
            Command::InsertClip {
                track: "b".into(),
                index: 0,
                clip: clip("x", "nope", 0, 10),
            },
        ),
        (
            "a clip position past the end",
            Command::InsertClip {
                track: "b".into(),
                index: 9,
                clip: clip("x", "m1", 0, 10),
            },
        ),
        (
            "a clip on a bus",
            Command::InsertClip {
                track: "bus".into(),
                index: 0,
                clip: clip("x", "m1", 0, 10),
            },
        ),
        ("a missing clip", Command::RemoveClip { id: "zz".into() }),
        (
            "moving a clip to a missing track",
            Command::MoveClip {
                id: "c1".into(),
                track: "zz".into(),
                index: 0,
            },
        ),
        (
            "moving a clip past the end",
            Command::MoveClip {
                id: "c1".into(),
                track: "b".into(),
                index: 5,
            },
        ),
        (
            "a duplicate track id",
            Command::InsertTrack {
                index: 0,
                track: track("a", TrackKind::Audio),
            },
        ),
        (
            "a pan of 9",
            Command::SetTrack {
                track: Track {
                    pan: 9.0,
                    ..track("a", TrackKind::Audio)
                },
            },
        ),
        (
            "a rate that puts a clip past its media",
            Command::SetMeta {
                name: "x".into(),
                notes: String::new(),
                sample_rate: 8_000,
            },
        ),
        (
            "removing a lane that is not there",
            Command::RemoveLane {
                target: Target {
                    track: "b".into(),
                    param: "pan".into(),
                },
            },
        ),
        (
            "a second lane for one parameter",
            Command::InsertLane {
                index: 0,
                lane: s.automation[0].clone(),
            },
        ),
        (
            "a tempo map not starting at 0",
            Command::SetTempo {
                points: vec![TempoPoint {
                    frame: 9,
                    bpm: 120.0,
                    numerator: 4,
                    denominator: 4,
                }],
            },
        ),
        (
            "a batch whose second step fails",
            Command::Batch {
                commands: vec![
                    Command::InsertTrack {
                        index: 0,
                        track: track("n", TrackKind::Audio),
                    },
                    Command::RemoveClip { id: "zz".into() },
                ],
            },
        ),
        (
            "a batch that is valid step by step but not at the end",
            Command::Batch {
                commands: vec![
                    Command::InsertTrack {
                        index: 0,
                        track: track("n", TrackKind::Audio),
                    },
                    Command::SetTrack {
                        track: Track {
                            output: Some("n".into()),
                            ..track("n", TrackKind::Audio)
                        },
                    },
                ],
            },
        ),
    ];
    for (what, cmd) in bad {
        assert!(h.exec(&mut s, what, cmd).is_err(), "{what} was accepted");
        assert_eq!(s, before, "{what} changed the session");
        assert!(!h.can_undo(), "{what} left a history step");
    }
}

#[test]
fn deleting_a_track_with_everything_that_refers_to_it_is_one_step_and_undoes_completely() {
    let original = base();
    let mut s = original.clone();
    let mut h = History::default();
    let mut a = s.tracks[0].clone();
    a.output = None;
    h.exec(
        &mut s,
        "Delete bus",
        Command::Batch {
            commands: vec![
                Command::SetTrack { track: a },
                Command::RemoveTrack { id: "bus".into() },
            ],
        },
    )
    .unwrap();
    assert!(s.tracks.iter().all(|t| t.id != "bus"));
    // and the track that owns lane and clips, in one go
    h.exec(
        &mut s,
        "Delete track a",
        Command::Batch {
            commands: vec![
                Command::RemoveLane {
                    target: Target {
                        track: "a".into(),
                        param: "gain".into(),
                    },
                },
                Command::RemoveTrack { id: "a".into() },
            ],
        },
    )
    .unwrap();
    assert_eq!(s.tracks.len(), 2);
    assert!(s.automation.is_empty());
    h.undo(&mut s).unwrap();
    assert_eq!(s.tracks.len(), 3);
    h.undo(&mut s).unwrap();
    assert_eq!(s, original, "clips, lane, sends and order all come back");
}

#[test]
fn the_history_keeps_at_most_its_limit_of_steps() {
    let mut s = base();
    let mut h = History::new(5);
    for i in 0..20 {
        h.exec(
            &mut s,
            &format!("e{i}"),
            Command::SetMeta {
                name: format!("n{i}"),
                notes: String::new(),
                sample_rate: 48_000,
            },
        )
        .unwrap();
    }
    assert_eq!(h.items().len(), 5);
    for _ in 0..5 {
        h.undo(&mut s).unwrap();
    }
    assert_eq!(s.name, "n14");
    assert!(!h.can_undo());
}

#[test]
fn every_command_survives_being_written_and_read_back() {
    let c = vec![
        Command::SetMeta {
            name: "a".into(),
            notes: "b".into(),
            sample_rate: 44_100,
        },
        Command::InsertMedia {
            index: 0,
            media: media("mx", 5),
        },
        Command::InsertTrack {
            index: 0,
            track: track("t", TrackKind::Bus),
        },
        Command::InsertClip {
            track: "a".into(),
            index: 0,
            clip: clip("cx", "m1", 1, 2),
        },
        Command::SetLanePoints {
            target: Target {
                track: "a".into(),
                param: "gain".into(),
            },
            points: vec![Point {
                frame: 1,
                value: 0.5,
                curve: Curve::Smooth,
            }],
        },
        Command::Batch {
            commands: vec![
                Command::RemoveClip { id: "c1".into() },
                Command::MoveClip {
                    id: "c2".into(),
                    track: "b".into(),
                    index: 0,
                },
            ],
        },
    ];
    for cmd in c {
        let text = serde_json::to_string(&cmd).unwrap();
        assert_eq!(
            serde_json::from_str::<Command>(&text).unwrap(),
            cmd,
            "{text}"
        );
    }
}

/// Deterministic pseudo-random numbers, so a failure can be replayed.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() as usize) % n.max(1)
    }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> Option<&'a T> {
        if v.is_empty() {
            None
        } else {
            Some(&v[self.below(v.len())])
        }
    }
}

fn random_command(r: &mut Rng, s: &Session, n: &mut u64) -> Command {
    *n += 1;
    let id = |p: &str| format!("{p}{n}");
    let audio: Vec<&Track> = s
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio)
        .collect();
    let buses: Vec<&Track> = s
        .tracks
        .iter()
        .filter(|t| t.kind != TrackKind::Audio)
        .collect();
    let clips: Vec<&Clip> = s.tracks.iter().flat_map(|t| t.clips.iter()).collect();
    let nothing = || Command::SetMeta {
        name: "same".into(),
        notes: String::new(),
        sample_rate: 48_000,
    };
    match r.below(23) {
        0 => Command::SetMeta {
            name: format!("name{}", r.below(50)),
            notes: format!("note{}", r.below(9)),
            sample_rate: *r.pick(&[44_100u32, 48_000, 96_000]).unwrap(),
        },
        1 => Command::InsertMedia {
            index: r.below(s.media.len() + 1),
            media: media(&id("m"), if r.below(2) == 0 { 0 } else { 1_000_000 }),
        },
        2 => r
            .pick(&s.media)
            .map_or_else(nothing, |m| Command::RemoveMedia { id: m.id.clone() }),
        3 => r
            .pick(&s.media)
            .map_or_else(nothing, |m| Command::SetMedia {
                media: Media {
                    path: format!("D:\\moved\\{}.wav", r.below(9)),
                    ..m.clone()
                },
            }),
        4 => Command::InsertTrack {
            index: r.below(s.tracks.len() + 1),
            track: track(
                &id("t"),
                if r.below(3) == 0 {
                    TrackKind::Bus
                } else {
                    TrackKind::Audio
                },
            ),
        },
        5 => r
            .pick(&s.tracks)
            .map_or_else(nothing, |t| Command::RemoveTrack { id: t.id.clone() }),
        6 => r.pick(&s.tracks).map_or_else(nothing, |t| {
            let mut t = t.clone();
            t.gain_db = -(r.below(60) as f64);
            t.pan = (r.below(21) as f64 - 10.0) / 10.0;
            t.mute = r.below(2) == 0;
            t.colour = (r.below(2) == 0).then(|| "#ff5a36".to_string());
            if t.kind != TrackKind::Master {
                t.output = r
                    .pick(&buses)
                    .filter(|b| b.id != t.id)
                    .map(|b| b.id.clone());
                t.sends = r
                    .pick(&buses)
                    .filter(|b| b.kind == TrackKind::Bus && b.id != t.id)
                    .map(|b| Send {
                        target: b.id.clone(),
                        gain_db: -3.0,
                        pre_fader: r.below(2) == 0,
                    })
                    .into_iter()
                    .collect();
            }
            Command::SetTrack { track: t }
        }),
        7 => match (r.pick(&audio), r.pick(&s.media)) {
            (Some(t), Some(m)) => Command::InsertClip {
                track: t.id.clone(),
                index: r.below(t.clips.len() + 1),
                clip: clip(
                    &id("c"),
                    &m.id,
                    r.below(100_000) as u64,
                    1 + r.below(900) as u64,
                ),
            },
            _ => nothing(),
        },
        8 => r
            .pick(&clips)
            .map_or_else(nothing, |c| Command::RemoveClip { id: c.id.clone() }),
        9 => r.pick(&clips).map_or_else(nothing, |c| Command::SetClip {
            clip: Clip {
                start: r.below(50_000) as u64,
                gain_db: -(r.below(12) as f64),
                fade_in: r.below(50) as u64,
                ..(*c).clone()
            },
        }),
        10 => match (r.pick(&clips), r.pick(&audio)) {
            (Some(c), Some(t)) => Command::MoveClip {
                id: c.id.clone(),
                track: t.id.clone(),
                index: r.below(3),
            },
            _ => nothing(),
        },
        11 => match r.pick(&s.tracks) {
            Some(t) => Command::InsertLane {
                index: r.below(s.automation.len() + 1),
                lane: Lane {
                    target: Target {
                        track: t.id.clone(),
                        param: r
                            .pick(&["gain", "pan", "mute", "fx.eq.freq"])
                            .unwrap()
                            .to_string(),
                    },
                    points: vec![
                        Point {
                            frame: 0,
                            value: 0.5,
                            curve: Curve::Step,
                        },
                        Point {
                            frame: 100 + r.below(900) as u64,
                            value: -0.5,
                            curve: Curve::Linear,
                        },
                    ],
                },
            },
            None => nothing(),
        },
        12 => r
            .pick(&s.automation)
            .map_or_else(nothing, |l| Command::RemoveLane {
                target: l.target.clone(),
            }),
        13 => r
            .pick(&s.automation)
            .map_or_else(nothing, |l| Command::SetLanePoints {
                target: l.target.clone(),
                points: (0..r.below(4))
                    .map(|i| Point {
                        frame: i as u64 * 100,
                        value: r.below(10) as f64,
                        curve: Curve::Smooth,
                    })
                    .collect(),
            }),
        14 => Command::SetTempo {
            points: (0..1 + r.below(3))
                .map(|i| TempoPoint {
                    frame: i as u64 * 48_000,
                    bpm: 60.0 + r.below(100) as f64,
                    numerator: 4,
                    denominator: 4,
                })
                .collect(),
        },
        15 => Command::SetMarkers {
            markers: (0..r.below(4))
                .map(|i| Marker {
                    id: format!("k{i}"),
                    name: format!("m{}", r.below(9)),
                    frame: r.below(9999) as u64,
                    end: (i % 2 == 0).then_some(10_000 + i as u64),
                })
                .collect(),
        },
        18 => Command::SetGroups {
            groups: s
                .tracks
                .iter()
                .filter(|t| t.kind != TrackKind::Master)
                .take(1 + r.below(3))
                .map(|t| Group {
                    id: format!("g{}", t.id),
                    name: format!("VCA {}", r.below(9)),
                    kind: GroupKind::Vca,
                    colour: None,
                    members: vec![t.id.clone()],
                    gain_db: -(r.below(40) as f64),
                    mute: r.below(2) == 0,
                    solo: false,
                    links: Links::default(),
                })
                .collect(),
        },
        19 => Command::SetScenes {
            scenes: (0..r.below(3))
                .map(|i| scenes::take(s, format!("s{i}"), format!("scene {}", r.below(9))))
                .collect(),
        },
        17 => Command::SetPlaylists {
            playlists: s
                .tracks
                .iter()
                .filter(|t| t.kind == TrackKind::Audio)
                .take(1)
                .map(|t| Playlist {
                    id: format!("pl{}", r.below(4)),
                    track: t.id.clone(),
                    name: format!("take {}", r.below(9)),
                    clips: vec![],
                    active: true,
                })
                .collect(),
        },
        21 => Command::SetStandings {
            standings: (0..r.below(3))
                .map(|k| {
                    let all = r.below(2) == 0;
                    session_model::space::stand(s, format!("v{k}"), format!("Spot {k}"), all, 0)
                })
                .collect(),
        },
        20 => Command::SetListener {
            listener: session_model::space::Listener {
                x: r.below(200) as f64 - 100.0,
                // past the end of the range now and then
                yaw: r.below(8000) as f64 - 4000.0,
                ..Default::default()
            },
        },
        16 => Command::SetPlayback {
            playback: Playback {
                position_secs: r.below(300) as f64,
                queue: vec!["C:\\a.wav".into()],
                queue_index: 0,
                ..s.playback.clone()
            },
        },
        _ => {
            // a batch of two or three of the above, which may or may not hold together
            let k = 2 + r.below(2);
            Command::Batch {
                commands: (0..k).map(|_| random_command(r, s, n)).collect(),
            }
        }
    }
}

#[test]
fn thousands_of_random_edits_undos_and_redos_always_land_on_the_right_valid_state() {
    for seed in [1u64, 7, 2026] {
        let mut r = Rng(seed);
        let mut s = base();
        let mut h = History::new(100_000);
        // states[i] is the session after i steps along the current undo path
        let mut states = vec![s.clone()];
        let mut cursor = 0usize;
        let mut applied: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut counter = 0u64;
        for step in 0..4000 {
            match r.below(10) {
                0..=6 => {
                    let cmd = random_command(&mut r, &s, &mut counter);
                    let name = cmd.name();
                    if h.exec(&mut s, name, cmd).is_ok() {
                        *applied.entry(name).or_default() += 1;
                        // nested kinds inside a batch count as exercised too
                        cursor += 1;
                        states.truncate(cursor);
                        states.push(s.clone());
                    }
                }
                7 | 8 => {
                    if h.undo(&mut s).unwrap().is_some() {
                        cursor -= 1;
                    }
                }
                _ => {
                    if h.redo(&mut s).unwrap().is_some() {
                        cursor += 1;
                    }
                }
            }
            validate(&s)
                .unwrap_or_else(|e| panic!("seed {seed} step {step}: invalid session: {e}"));
            assert_eq!(
                s, states[cursor],
                "seed {seed} step {step}: the session is not the state the history says"
            );
        }
        // walk all the way back and all the way forward
        while h.undo(&mut s).unwrap().is_some() {}
        assert_eq!(
            s, states[0],
            "seed {seed}: undoing everything does not give the original"
        );
        while h.redo(&mut s).unwrap().is_some() {}
        assert_eq!(
            s,
            *states.last().unwrap(),
            "seed {seed}: redoing everything does not give the last state"
        );
        println!("seed {seed}: applied {applied:?}");
        for name in Command::NAMES {
            assert!(
                applied.get(name).copied().unwrap_or(0) > 0,
                "seed {seed}: command {name} was never applied"
            );
        }
    }
}
