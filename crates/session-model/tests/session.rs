//! Gates RG-06 (round trip), RG-09 (migration) and the validation rules of the session model.

use session_model::*;

fn rich() -> Session {
    let mut s = Session::new("Album mix", "Vyomdhvani 0.1.0");
    s.id = "proj-1".into();
    s.notes = "Take 3, vocals need a de-ess.".into();
    s.media = vec![
        Media {
            id: "m1".into(),
            path: "C:\\Audio\\vox.wav".into(),
            relative: Some("Audio/vox.wav".into()),
            sample_rate: 44_100,
            channels: 1,
            frames: 441_000,
            fingerprint: Some("fnv:0123456789abcdef".into()),
            recipe: None,
        },
        Media {
            id: "m2".into(),
            path: "C:\\Audio\\gtr.flac".into(),
            relative: None,
            sample_rate: 48_000,
            channels: 2,
            frames: 0,
            fingerprint: None,
            recipe: None,
        },
    ];
    let clip = |id: &str, media: &str, start, offset, length| Clip {
        id: id.into(),
        media: media.into(),
        start,
        offset,
        length,
        gain_db: -1.5,
        fade_in: 480,
        fade_out: 960,
        mute: false,
        reversed: false,
    };
    let track = |id: &str, kind| Track {
        id: id.into(),
        name: id.to_uppercase(),
        kind,
        channels: 2,
        gain_db: 0.0,
        pan: 0.0,
        mute: false,
        solo: false,
        colour: Some("#ff5a36".into()),
        folder: None,
        frozen: None,
        place: None,
        output: None,
        sends: vec![],
        strip: Default::default(),
        clips: vec![],
    };
    let mut vox = track("vox", TrackKind::Audio);
    vox.clips = vec![
        clip("c1", "m1", 0, 0, 480_000),
        clip("c2", "m1", 480_000, 100_000, 96_000),
    ];
    vox.output = Some("bus-a".into());
    vox.sends = vec![Send {
        target: "reverb".into(),
        gain_db: -12.0,
        pre_fader: false,
    }];
    let mut gtr = track("gtr", TrackKind::Audio);
    gtr.clips = vec![clip("c3", "m2", 24_000, 0, 240_000)];
    gtr.folder = Some("bus-a".into());
    gtr.output = Some("bus-a".into());
    let mut bus = track("bus-a", TrackKind::Bus);
    bus.output = Some("master".into());
    let mut rev = track("reverb", TrackKind::Bus);
    rev.output = Some("master".into());
    s.tracks = vec![vox, gtr, bus, rev, track("master", TrackKind::Master)];
    s.automation = vec![Lane {
        target: Target {
            track: "vox".into(),
            param: "gain".into(),
        },
        points: vec![
            Point {
                frame: 0,
                value: 0.0,
                curve: Curve::Linear,
            },
            Point {
                frame: 48_000,
                value: -6.0,
                curve: Curve::Smooth,
            },
            Point {
                frame: 96_000,
                value: 0.0,
                curve: Curve::Step,
            },
        ],
    }];
    s.tempo = vec![
        TempoPoint {
            frame: 0,
            bpm: 96.0,
            numerator: 4,
            denominator: 4,
        },
        TempoPoint {
            frame: 960_000,
            bpm: 120.0,
            numerator: 7,
            denominator: 8,
        },
    ];
    s.markers = vec![Marker {
        id: "k1".into(),
        name: "Chorus".into(),
        frame: 480_000,
        end: Some(960_000),
    }];
    s.playback.queue = vec!["C:\\Music\\a.flac".into()];
    s.playback.queue_index = 0;
    s.playback.position_secs = 12.5;
    s.playback.mode = serde_json::json!({ "kind": "bypass" });
    s.playback.params = serde_json::json!({ "gainDb": 0.0 });
    s
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("vyom-sessionmodel-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_session_with_tracks_clips_routing_and_automation_round_trips_exactly() {
    let dir = scratch("rt");
    let path = dir.join("album.vydsession");
    let s = rich();
    let written = save(&path, &s).unwrap();
    let back = load(&path).unwrap();
    assert_eq!(
        back, s,
        "every track, clip, send, lane, tempo point and marker comes back"
    );
    assert_eq!(
        to_text(&back).unwrap(),
        written,
        "and writes the identical file again"
    );
    assert!(!dir.join("album.vydsession.part").exists());
    let _ = std::fs::remove_dir_all(dir);
}

const V1: &str = r#"{
  "format": "vyomdhvani-session", "version": 1, "name": "Mix A", "savedWith": "Vyomdhvani 0.1.0",
  "mode": { "kind": "bypass" }, "params": { "gainDb": -2.0, "limiterEnabled": true },
  "queue": ["C:\\Music\\a.flac", "C:\\Music\\b.wav"], "queueIndex": 1, "positionSecs": 12.5,
  "layout": null, "layoutBassManagement": true, "hrtf": "builtin:mit_kemar_normal_pinna"
}"#;

#[test]
fn a_session_saved_by_the_previous_release_opens_migrates_and_keeps_everything_it_held() {
    let s = parse(V1).unwrap();
    assert_eq!(s.version, VERSION);
    assert_eq!(s.name, "Mix A");
    assert_eq!(s.saved_with, "Vyomdhvani 0.1.0");
    let p = &s.playback;
    assert_eq!(p.queue, ["C:\\Music\\a.flac", "C:\\Music\\b.wav"]);
    assert_eq!(
        (p.queue_index, p.position_secs, p.layout_bass_management),
        (1, 12.5, true)
    );
    assert_eq!(p.hrtf.as_deref(), Some("builtin:mit_kemar_normal_pinna"));
    assert_eq!(p.mode, serde_json::json!({ "kind": "bypass" }));
    assert_eq!(p.params["gainDb"], -2.0);
    assert!(
        s.tracks.is_empty() && s.media.is_empty(),
        "a v1 session had no tracks"
    );
    // the identity is stable, and the migrated file is a fixed point: saving and reopening changes nothing
    assert_eq!(parse(V1).unwrap().id, s.id);
    assert!(s.id.starts_with("migrated-"));
    let again = parse(&to_text(&s).unwrap()).unwrap();
    assert_eq!(again, s);
}

#[test]
fn newer_unknown_and_foreign_files_are_refused() {
    assert!(parse(&V1.replace("\"version\": 1", "\"version\": 3"))
        .unwrap_err()
        .contains("newer"));
    assert!(parse(&V1.replace("\"version\": 1", "\"version\": 0")).is_err());
    assert!(parse(&V1.replace("vyomdhvani-session", "other")).is_err());
    assert!(
        parse("").is_err()
            && parse("not json").is_err()
            && parse("{}").is_err()
            && parse("[]").is_err()
    );
    assert!(parse(&" ".repeat(MAX_BYTES as usize + 1)).is_err());
    // a v1 file without its processing settings is not a session
    assert!(parse(r#"{"format":"vyomdhvani-session","version":1,"mode":{}}"#).is_err());
}

#[test]
fn a_stale_queue_index_or_position_is_repaired_not_refused() {
    let s = parse(
        &V1.replace("\"queueIndex\": 1", "\"queueIndex\": 77")
            .replace("12.5", "-4.0"),
    )
    .unwrap();
    assert_eq!(
        (s.playback.queue_index, s.playback.position_secs),
        (-1, 0.0)
    );
}

fn refused(what: &str, edit: impl FnOnce(&mut Session)) {
    let mut s = rich();
    edit(&mut s);
    assert!(validate(&s).is_err(), "{what} was accepted");
}

#[test]
fn the_rich_session_is_valid_and_each_kind_of_damage_is_refused() {
    validate(&rich()).unwrap();
    refused("a duplicate track id", |s| s.tracks[1].id = "vox".into());
    refused("an id with a path separator", |s| {
        s.tracks[0].id = "a/b".into()
    });
    refused("a duplicate clip id", |s| {
        s.tracks[1].clips[0].id = "c1".into()
    });
    refused("a clip of missing media", |s| {
        s.tracks[0].clips[0].media = "nope".into()
    });
    refused("a clip longer than its media", |s| {
        s.tracks[0].clips[1].length = 1_000_000
    });
    refused("a zero length clip", |s| s.tracks[0].clips[0].length = 0);
    refused("a fade longer than the clip", |s| {
        s.tracks[0].clips[0].fade_in = 480_001
    });
    refused("clips on a bus", |s| {
        s.tracks[2].clips = s.tracks[0].clips.clone()
    });
    refused("two masters", |s| s.tracks[3].kind = TrackKind::Master);
    refused("a send to an audio track", |s| {
        s.tracks[0].sends[0].target = "gtr".into()
    });
    refused("a track sending to itself", |s| {
        s.tracks[0].sends[0].target = "vox".into()
    });
    refused("an output to an audio track", |s| {
        s.tracks[0].output = Some("gtr".into())
    });
    refused("a folder that is not a bus", |s| {
        s.tracks[1].folder = Some("vox".into())
    });
    refused("a master that sends", |s| {
        s.tracks[4].output = Some("bus-a".into())
    });
    refused("a pan out of range", |s| s.tracks[0].pan = 1.5);
    refused("a NaN gain", |s| s.tracks[0].gain_db = f64::NAN);
    refused("a gain above +24 dB", |s| s.tracks[0].gain_db = 25.0);
    refused("a bad colour", |s| s.tracks[0].colour = Some("red".into()));
    refused("a zero channel track", |s| s.tracks[0].channels = 0);
    refused("automation for a missing track", |s| {
        s.automation[0].target.track = "ghost".into()
    });
    refused("unordered automation points", |s| {
        s.automation[0].points.swap(0, 1)
    });
    refused("an infinite automation value", |s| {
        s.automation[0].points[1].value = f64::INFINITY
    });
    refused("two lanes for one parameter", |s| {
        s.automation.push(s.automation[0].clone())
    });
    refused("a tempo map not starting at frame 0", |s| {
        s.tempo[0].frame = 5
    });
    refused("a tempo of 5 bpm", |s| s.tempo[0].bpm = 5.0);
    refused("a 5/3 time signature", |s| {
        (s.tempo[0].numerator, s.tempo[0].denominator) = (5, 3)
    });
    refused("a duplicate marker", |s| {
        s.markers.push(s.markers[0].clone())
    });
    refused("a session rate of 100 Hz", |s| s.sample_rate = 100);
    refused("media with a NUL in its path", |s| {
        s.media[0].path = "a\0b".into()
    });
    refused("a queue index past the queue", |s| {
        s.playback.queue_index = 5
    });
    refused("a negative position", |s| s.playback.position_secs = -1.0);
}

#[test]
fn a_routing_loop_is_found_wherever_it_hides() {
    // bus-a -> reverb -> bus-a through outputs
    refused("an output loop", |s| {
        s.tracks[2].output = Some("reverb".into());
        s.tracks[3].output = Some("bus-a".into());
    });
    // a send that closes the loop: reverb sends back to bus-a, which outputs to the master and also to reverb
    refused("a send loop", |s| {
        s.tracks[2].sends.push(Send {
            target: "reverb".into(),
            gain_db: 0.0,
            pre_fader: false,
        });
        s.tracks[3].sends.push(Send {
            target: "bus-a".into(),
            gain_db: 0.0,
            pre_fader: true,
        });
    });
    // many buses in a long chain are fine
    let mut s = Session::new("chain", "t");
    for i in 0..200 {
        s.tracks.push(Track {
            id: format!("b{i}"),
            name: format!("B{i}"),
            kind: TrackKind::Bus,
            channels: 2,
            gain_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            colour: None,
            folder: None,
            frozen: None,
            place: None,
            output: (i < 199).then(|| format!("b{}", i + 1)),
            sends: vec![],
            strip: Default::default(),
            clips: vec![],
        });
    }
    validate(&s).unwrap();
    s.tracks[199].output = Some("b0".into());
    assert!(validate(&s).unwrap_err().contains("loop"));
}

#[test]
fn saving_an_invalid_session_leaves_the_existing_file_untouched() {
    let dir = scratch("atomic");
    let path = dir.join("keep.vydsession");
    let good = rich();
    save(&path, &good).unwrap();
    let before = std::fs::read(&path).unwrap();
    let mut bad = rich();
    bad.tracks[0].pan = 9.0;
    assert!(save(&path, &bad).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(!dir.join("keep.vydsession.part").exists());
    // a path that cannot be written reports an error and leaves no temporary file
    assert!(save(&dir.join("missing-folder").join("x.vydsession"), &good).is_err());
    // overwriting replaces the file
    let mut next = rich();
    next.name = "Second save".into();
    save(&path, &next).unwrap();
    assert_eq!(load(&path).unwrap().name, "Second save");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_over_the_limit_and_a_folder_are_not_read() {
    let dir = scratch("big");
    let big = dir.join("big.vydsession");
    std::fs::write(&big, vec![b' '; MAX_BYTES as usize + 10]).unwrap();
    assert!(load(&big).unwrap_err().contains("too large"));
    assert!(load(&dir).is_err());
    let _ = std::fs::remove_dir_all(dir);
}
