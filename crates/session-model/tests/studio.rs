//! M2 editing and grid: clip edits are commands with exact inverses that never touch the source (ENG-12, REC-04 to REC-06), and
//! the bars-and-beats and timecode views agree with each other and with the frames (ENG-13, ENG-14, REC-13).

use session_model::edit::*;
use session_model::grid::*;
use session_model::*;

fn session() -> Session {
    let mut s = Session::new("Edit", "test");
    s.id = "p-1".into();
    s.media = vec![Media {
        id: "m".into(),
        path: "C:\\a.wav".into(),
        relative: None,
        sample_rate: 48_000,
        channels: 2,
        frames: 480_000,
        fingerprint: None,
        recipe: None,
    }];
    let t = |id: &str, kind| Track {
        id: id.into(),
        name: id.into(),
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
    };
    let mut a = t("a", TrackKind::Audio);
    a.clips = vec![Clip {
        id: "c1".into(),
        media: "m".into(),
        start: 1000,
        offset: 500,
        length: 4000,
        gain_db: -3.0,
        fade_in: 100,
        fade_out: 200,
        mute: false,
        reversed: false,
    }];
    s.tracks = vec![a, t("b", TrackKind::Audio), t("master", TrackKind::Master)];
    s
}

fn clip<'a>(s: &'a Session, id: &str) -> &'a Clip {
    s.tracks
        .iter()
        .flat_map(|t| &t.clips)
        .find(|c| c.id == id)
        .unwrap()
}

macro_rules! run {
    ($s:ident, $h:ident, $label:expr, $cmd:expr) => {{
        let cmd = $cmd;
        $h.exec(&mut $s, $label, cmd).unwrap();
    }};
}

#[test]
fn a_split_plays_the_same_audio_and_undoes() {
    let original = session();
    let mut s = original.clone();
    let mut h = History::default();
    run!(s, h, "Split", split_clip(&s, "c1", 3000, "c2").unwrap());
    let (l, r) = (clip(&s, "c1"), clip(&s, "c2"));
    assert_eq!(
        (l.start, l.offset, l.length, l.fade_in, l.fade_out),
        (1000, 500, 2000, 100, 0)
    );
    assert_eq!(
        (r.start, r.offset, r.length, r.fade_in, r.fade_out),
        (3000, 2500, 2000, 0, 200)
    );
    assert_eq!(l.start + l.length, r.start, "no gap and no overlap");
    assert_eq!(
        r.offset - l.offset,
        l.length,
        "the second half carries on in the source where the first stops"
    );
    h.undo(&mut s).unwrap();
    assert_eq!(s, original);
    h.redo(&mut s).unwrap();
    assert_eq!(clip(&s, "c2").offset, 2500);
    assert!(
        split_clip(&s, "c1", 1000, "x").is_err() && split_clip(&s, "c1", 3000, "x").is_err(),
        "a cut on an edge or outside is refused"
    );
}

#[test]
fn trimming_keeps_the_audio_that_stays_in_place_and_never_passes_the_source() {
    let mut s = session();
    let mut h = History::default();
    // cut 300 frames off the front: the sound at timeline frame 2000 is still source frame 1500
    run!(s, h, "Trim", trim_clip(&s, "c1", 1300, 5000).unwrap());
    let c = clip(&s, "c1");
    assert_eq!((c.start, c.offset, c.length), (1300, 800, 3700));
    assert_eq!(
        c.start as i64 - c.offset as i64,
        500,
        "the audio keeps its place against the timeline"
    );
    // pulling the start back to the first frame of the source
    run!(s, h, "Trim", trim_clip(&s, "c1", 500, 5000).unwrap());
    assert_eq!(clip(&s, "c1").offset, 0);
    assert!(
        trim_clip(&s, "c1", 400, 5000).is_err(),
        "before the start of the audio"
    );
    assert!(
        trim_clip(&s, "c1", 500, 600_000).is_err(),
        "past the end of the audio"
    );
    assert!(trim_clip(&s, "c1", 800, 800).is_err());
    h.undo(&mut s).unwrap();
    h.undo(&mut s).unwrap();
    assert_eq!(s, session());
}

#[test]
fn move_duplicate_delete_gain_and_fades_all_revert() {
    let original = session();
    let mut s = original.clone();
    let mut h = History::default();
    run!(
        s,
        h,
        "Duplicate",
        duplicate_clip(&s, "c1", "c2", 9000, Some("b")).unwrap()
    );
    run!(s, h, "Move", move_clip(&s, "c1", 20_000, None).unwrap());
    run!(s, h, "Move", move_clip(&s, "c2", 50, Some("a")).unwrap());
    assert_eq!(
        s.tracks[0]
            .clips
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        ["c2", "c1"],
        "clips stay in order of start"
    );
    run!(s, h, "Gain", set_clip_gain(&s, "c1", 6.0).unwrap());
    run!(s, h, "Fades", set_clip_fades(&s, "c1", 1000, 1000).unwrap());
    run!(s, h, "Mute", set_clip_mute(&s, "c2", true).unwrap());
    run!(s, h, "Delete", delete_clip(&s, "c1").unwrap());
    let long = set_clip_fades(&s, "c2", 99_999, 0).unwrap();
    assert!(
        h.exec(&mut s, "Fades", long).is_err(),
        "a fade longer than the clip is refused"
    );
    while h.undo(&mut s).unwrap().is_some() {}
    assert_eq!(s, original);
}

#[test]
fn a_crossfade_overlaps_and_the_fades_match() {
    let mut s = session();
    let mut h = History::default();
    // two clips that touch: the first is lengthened into its own source by the crossfade
    run!(s, h, "Split", split_clip(&s, "c1", 3000, "c2").unwrap());
    run!(s, h, "Crossfade", crossfade(&s, "c1", "c2", 400).unwrap());
    let (a, b) = (clip(&s, "c1"), clip(&s, "c2"));
    assert_eq!(
        a.start + a.length - b.start,
        400,
        "they overlap by the crossfade"
    );
    assert_eq!((a.fade_out, b.fade_in), (400, 400));
    assert_eq!(
        b.start - b.offset,
        3000 - 2500,
        "the audio of the second clip did not move"
    );
    // clips that already overlap: the overlap becomes the fade
    let mut s2 = session();
    let mut h2 = History::default();
    run!(
        s2,
        h2,
        "Duplicate",
        duplicate_clip(&s2, "c1", "c2", 4000, None).unwrap()
    );
    run!(s2, h2, "Crossfade", crossfade(&s2, "c1", "c2", 0).unwrap());
    assert_eq!(
        (clip(&s2, "c1").fade_out, clip(&s2, "c2").fade_in),
        (1000, 1000)
    );
    assert!(
        crossfade(&s2, "c2", "c1", 100).is_err() && crossfade(&session(), "c1", "c1", 5).is_err()
    );
    h.undo(&mut s).unwrap();
    h.undo(&mut s).unwrap();
    assert_eq!(s, session());
}

#[test]
fn the_grid_follows_the_tempo_map_and_round_trips() {
    let mut s = Session::new("Grid", "test");
    // 120 bpm 4/4 from the start: a bar is two seconds, 96,000 frames; a beat 24,000
    assert_eq!(
        frame_to_bbt(&s, 0),
        Bbt {
            bar: 1,
            beat: 1,
            tick: 0
        }
    );
    assert_eq!(
        frame_to_bbt(&s, 96_000),
        Bbt {
            bar: 2,
            beat: 1,
            tick: 0
        }
    );
    assert_eq!(
        frame_to_bbt(&s, 96_000 + 24_000 * 2 + 12_000),
        Bbt {
            bar: 2,
            beat: 3,
            tick: 480
        }
    );
    // at bar 3 the tempo halves to 60 bpm in 3/4: a beat is a second, a bar three
    s.tempo.push(TempoPoint {
        frame: 192_000,
        bpm: 60.0,
        numerator: 3,
        denominator: 4,
    });
    assert_eq!(
        frame_to_bbt(&s, 192_000),
        Bbt {
            bar: 3,
            beat: 1,
            tick: 0
        }
    );
    assert_eq!(
        frame_to_bbt(&s, 192_000 + 48_000 * 3),
        Bbt {
            bar: 4,
            beat: 1,
            tick: 0
        }
    );
    assert_eq!(
        frame_to_bbt(&s, 192_000 + 48_000 * 4),
        Bbt {
            bar: 4,
            beat: 2,
            tick: 0
        }
    );
    for f in [
        0u64, 1, 23_999, 24_000, 95_999, 96_000, 191_999, 192_000, 250_000, 480_000,
    ] {
        let b = frame_to_bbt(&s, f);
        let back = bbt_to_frame(&s, b);
        // a tick is 25 frames at 120 bpm and 50 at 60 bpm: the round trip is exact to a tick
        assert!(
            back.abs_diff(f) <= 50,
            "frame {f} became {b:?} and came back as {back}"
        );
    }
    assert_eq!(
        bbt_to_frame(
            &s,
            Bbt {
                bar: 5,
                beat: 1,
                tick: 0
            }
        ),
        192_000 + 48_000 * 6
    );
}

#[test]
fn snapping_goes_to_the_nearest_line() {
    let s = Session::new("Snap", "test");
    assert_eq!(snap(&s, 25_000, Grid::Beat), 24_000);
    assert_eq!(snap(&s, 37_000, Grid::Beat), 48_000);
    assert_eq!(snap(&s, 50_000, Grid::Bar), 96_000);
    assert_eq!(snap(&s, 13_000, Grid::Subdivision(2)), 12_000);
    assert_eq!(snap(&s, 48_001, Grid::Seconds(0.5)), 48_000);
    assert_eq!(snap(&s, 777, Grid::Off), 777);
    assert_eq!(
        snap(&s, 24_000, Grid::Beat),
        24_000,
        "a position on a line stays"
    );
}

#[test]
fn timecode_matches_the_clock_and_drop_frame_stays_in_step() {
    let s = Session::new("TC", "test");
    assert_eq!(frame_to_timecode(&s, 0, Fps::F25), "00:00:00:00");
    assert_eq!(
        frame_to_timecode(&s, 48_000 * 61 + 23_040, Fps::F25),
        "00:01:01:12"
    );
    assert_eq!(
        timecode_to_frame(&s, "00:01:01:12", Fps::F25).unwrap(),
        48_000 * 61 + 23_040
    );
    for fps in [Fps::F24, Fps::F25, Fps::F30, Fps::F2997Drop] {
        for f in [
            0u64,
            1000,
            48_000,
            48_000 * 59,
            48_000 * 60,
            48_000 * 61,
            48_000 * 600,
            48_000 * 3601,
            48_000 * 7200 + 17,
        ] {
            let tc = frame_to_timecode(&s, f, fps);
            let back = timecode_to_frame(&s, &tc, fps).unwrap();
            // within one timecode frame
            assert!(
                back <= f && f - back < 48_000 / 23,
                "{fps:?} frame {f}: {tc} came back as {back}"
            );
        }
    }
    // drop-frame: frame numbers 00 and 01 do not exist at the start of minute one, so the clock after one minute reads ;02
    assert_eq!(
        frame_to_timecode(&s, (48_000.0 * 60.0 * 1.001) as u64 + 100, Fps::F2997Drop),
        "00:01:00;02"
    );
    assert!(timecode_to_frame(&s, "00:01:00;00", Fps::F2997Drop).is_err());
    assert!(
        timecode_to_frame(&s, "00:10:00;00", Fps::F2997Drop).is_ok(),
        "every tenth minute keeps them"
    );
    assert!(
        timecode_to_frame(&s, "00:00:00:30", Fps::F30).is_err()
            && timecode_to_frame(&s, "x", Fps::F30).is_err()
    );
}

#[test]
fn linked_channels_follow_each_others_rack_and_keep_their_own_effects() {
    use session_model::rack::Insert;
    let strip = |rack: Vec<Insert>| Strip {
        rack,
        ..Strip::default()
    };
    let e = |id: &str, kind: &str| Insert::new(id, kind);
    let mut s = Session::new("Links", "test");
    s.id = "p".into();
    for id in ["t1", "t2"] {
        let t = serde_json::json!({ "id": id, "name": id, "kind": "audio" });
        s.tracks.push(serde_json::from_value(t).unwrap());
    }
    s.tracks[0].strip = strip(vec![e("a", "filter"), e("b", "drive")]);
    s.tracks[1].strip = strip(vec![
        e("own", "comb"),
        e("a", "filter").with("freq", 300.0),
        e("b", "drive"),
    ]);
    s.groups = vec![serde_json::from_value(serde_json::json!({
        "id": "g1", "name": "Pair", "kind": "link", "members": ["t1", "t2"]
    }))
    .unwrap()];
    validate(&s).unwrap();
    let after = |s: &Session, rack: Vec<Insert>| {
        let mut t = s.tracks[0].clone();
        t.strip.rack = rack;
        session_model::groups::carry(s, t)[1].strip.rack.clone()
    };
    let ids = |r: &[Insert]| r.iter().map(|x| x.id.clone()).collect::<Vec<_>>().join(" ");
    // one setting changes: only that one, and what the other had set differently stays
    let r = after(&s, vec![e("a", "filter").with("res", 0.5), e("b", "drive")]);
    assert_eq!(ids(&r), "own a b");
    assert_eq!((r[1].values["freq"], r[1].values["res"]), (300.0, 0.5));
    // added after `a`, taken out, turned round
    assert_eq!(
        ids(&after(
            &s,
            vec![e("a", "filter"), e("c", "pitch"), e("b", "drive")]
        )),
        "own a c b"
    );
    assert_eq!(ids(&after(&s, vec![e("b", "drive")])), "own b");
    assert_eq!(
        ids(&after(&s, vec![e("b", "drive"), e("a", "filter")])),
        "own b a"
    );
}

#[test]
fn a_rack_is_saved_and_its_keys_are_let_go() {
    use session_model::rack::Insert;
    let mut s = Session::new("Rack", "test");
    s.id = "p".into();
    for id in ["t1", "t2"] {
        let t = serde_json::json!({ "id": id, "name": id, "kind": "audio" });
        s.tracks.push(serde_json::from_value(t).unwrap());
    }
    let mut x = Insert::new("e-1", "vocoder").with("note", 220.0);
    x.key = Some("t2".into());
    s.tracks[0].strip.rack = vec![x];
    assert_eq!(parse(&to_text(&s).unwrap()).unwrap(), s);
    // keyed in a ring
    let mut y = Insert::new("e-2", "dynamics");
    y.key = Some("t1".into());
    s.tracks[1].strip.rack = vec![y];
    assert!(validate(&s).is_err());
    assert!(s.tracks[0].strip.release_key("t2"));
    assert_eq!(
        (
            s.tracks[0].strip.rack[0].key.as_ref(),
            s.tracks[0].strip.rack[0].enabled
        ),
        (None, false)
    );
    validate(&s).unwrap();
}
