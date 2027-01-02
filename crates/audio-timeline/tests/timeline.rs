//! M2 timeline renderer (REC-01, REC-05, REC-06, ENG-12, RG-11): tracks and clips mix as the session says, the output does
//! not depend on how it is cut into blocks, edits and undo leave it exact, and a saved session renders the same when reopened.

use audio_timeline::{MemoryMedia, Timeline};
use session_model::edit::*;
use session_model::*;

const RATE: u32 = 48_000;

fn track(id: &str, kind: TrackKind) -> Track {
    Track {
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

/// A deterministic non-trivial signal: different on each side and on each media.
fn signal(seed: u32, frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| {
            [
                ((i as f32 * 0.013 + seed as f32).sin()) * 0.5,
                ((i as f32 * 0.021 + seed as f32 * 2.0).cos()) * 0.4,
            ]
        })
        .collect()
}

fn setup() -> (Session, MemoryMedia) {
    let mut s = Session::new("Mix", "test");
    s.id = "p".into();
    let mut mem = MemoryMedia::new();
    for (id, seed) in [("m1", 1u32), ("m2", 2)] {
        mem.insert(id, 2, &signal(seed, 20_000));
        s.media.push(Media {
            id: id.into(),
            path: format!("C:\\{id}.wav"),
            relative: None,
            sample_rate: RATE,
            channels: 2,
            frames: 20_000,
            fingerprint: None,
            recipe: None,
        });
    }
    let mut a = track("a", TrackKind::Audio);
    a.clips = vec![clip("c1", "m1", 0, 8000), clip("c2", "m1", 10_000, 6000)];
    let mut b = track("b", TrackKind::Audio);
    b.clips = vec![clip("c3", "m2", 2000, 12_000)];
    s.tracks = vec![a, b, track("master", TrackKind::Master)];
    (s, mem)
}

fn render(s: &Session, mem: &MemoryMedia, block: usize) -> Vec<f32> {
    let t = Timeline::new(s);
    t.render_offline(mem, 0, t.end() + 2000, block)
}

fn at(buf: &[f32], frame: usize) -> [f32; 2] {
    [buf[frame * 2], buf[frame * 2 + 1]]
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn tracks_sum_at_unity_and_gaps_are_silent() {
    let (s, mem) = setup();
    let out = render(&s, &mem, 512);
    let (m1, m2) = (signal(1, 20_000), signal(2, 20_000));
    // frame 100: only track a; frame 5000: both; frame 9000: neither; frame 12_000: both again
    for (f, a_frame, b_frame) in [
        (100usize, Some(100usize), None),
        (5000, Some(5000), Some(3000)),
        (9000, None, Some(7000)),
        (12_000, Some(2000), Some(10_000)),
    ] {
        let mut want = [0.0f32; 2];
        for (src, fr) in [(&m1, a_frame), (&m2, b_frame)] {
            if let Some(fr) = fr {
                want[0] += src[fr * 2];
                want[1] += src[fr * 2 + 1];
            }
        }
        let got = at(&out, f);
        assert!(
            close(got[0], want[0]) && close(got[1], want[1]),
            "frame {f}: {got:?} vs {want:?}"
        );
    }
    assert_eq!(at(&out, 16_500), [0.0, 0.0], "after the last clip");
}

#[test]
fn the_output_does_not_depend_on_the_block_size() {
    let (mut s, mem) = setup();
    s.tracks[0].gain_db = -4.0;
    s.tracks[0].pan = -0.3;
    s.tracks[0].clips[0].fade_in = 700;
    s.tracks[0].clips[0].fade_out = 900;
    s.tracks[1].sends = vec![Send {
        target: "bus".into(),
        gain_db: -6.0,
        pre_fader: true,
    }];
    s.tracks.insert(2, track("bus", TrackKind::Bus));
    s.automation = vec![Lane {
        target: Target {
            track: "b".into(),
            param: "gain".into(),
        },
        points: vec![
            Point {
                frame: 0,
                value: 0.0,
                curve: Curve::Smooth,
            },
            Point {
                frame: 9000,
                value: -12.0,
                curve: Curve::Linear,
            },
        ],
    }];
    validate(&s).unwrap();
    let whole = render(&s, &mem, 1 << 20);
    for block in [1usize, 7, 32, 480, 1024, 4096] {
        assert_eq!(render(&s, &mem, block), whole, "block size {block}");
    }
}

#[test]
fn gain_pan_mute_and_solo() {
    let (mut s, mem) = setup();
    s.tracks[1].mute = true;
    s.tracks[0].gain_db = -6.0;
    let out = render(&s, &mem, 256);
    let m1 = signal(1, 20_000);
    let g = 10f32.powf(-6.0 / 20.0);
    assert!(
        close(at(&out, 300)[0], m1[600] * g) && close(at(&out, 300)[1], m1[601] * g),
        "gain, and the muted track is not heard"
    );

    s.tracks[1].mute = false;
    s.tracks[0].gain_db = 0.0;
    s.tracks[0].pan = 1.0; // hard right
    let out = render(&s, &mem, 256);
    assert!(
        at(&out, 300)[0].abs() < 1e-5,
        "hard right leaves nothing on the left"
    );
    assert!(close(at(&out, 300)[1], m1[601] * std::f32::consts::SQRT_2), "a hard-right track plays its right side 3 dB up: the pan law is 3 dB down at the centre and the track is scaled to pass the centre at unity");

    s.tracks[0].pan = 0.0;
    s.tracks[0].solo = true;
    let out = render(&s, &mem, 256);
    let m2 = signal(2, 20_000);
    assert!(
        close(at(&out, 5000)[0], m1[10_000]),
        "the soloed track alone: {:?} {}",
        at(&out, 5000),
        m2[6000]
    );
}

#[test]
fn automation_moves_the_fader_and_the_sends_reach_the_bus() {
    let (mut s, mem) = setup();
    s.tracks[1].clips.clear();
    s.tracks.insert(2, track("bus", TrackKind::Bus));
    s.tracks[0].output = Some("bus".into());
    s.tracks[2].gain_db = -6.0;
    s.automation = vec![Lane {
        target: Target {
            track: "a".into(),
            param: "gain".into(),
        },
        points: vec![
            Point {
                frame: 0,
                value: 0.0,
                curve: Curve::Linear,
            },
            Point {
                frame: 4000,
                value: -20.0,
                curve: Curve::Linear,
            },
        ],
    }];
    let out = render(&s, &mem, 300);
    let m1 = signal(1, 20_000);
    // halfway along the ramp the fader is at -10 dB, then the bus is at -6 dB
    let want = m1[2000 * 2] * 10f32.powf(-10.0 / 20.0) * 10f32.powf(-6.0 / 20.0);
    assert!(
        close(at(&out, 2000)[0], want),
        "{} vs {want}",
        at(&out, 2000)[0]
    );
    // a post-fader send adds to the bus on top of the direct route
    s.tracks[0].sends = vec![Send {
        target: "bus".into(),
        gain_db: -6.0,
        pre_fader: false,
    }];
    s.automation.clear();
    let with_send = render(&s, &mem, 300);
    let direct = m1[100 * 2] * 10f32.powf(-6.0 / 20.0);
    assert!(close(
        at(&with_send, 100)[0],
        direct * (1.0 + 10f32.powf(-6.0 / 20.0))
    ));
}

#[test]
fn a_crossfade_between_halves_of_one_clip_is_inaudible() {
    let (mut s, mem) = setup();
    let whole = render(&s, &mem, 480);
    let mut h = History::default();
    let cmd = split_clip(&s, "c1", 3000, "c1b").unwrap();
    h.exec(&mut s, "Split", cmd).unwrap();
    assert_eq!(
        render(&s, &mem, 480),
        whole,
        "a split alone changes nothing"
    );
    let cmd = crossfade(&s, "c1", "c1b", 600).unwrap();
    h.exec(&mut s, "Crossfade", cmd).unwrap();
    let faded = render(&s, &mem, 480);
    let worst = whole
        .iter()
        .zip(&faded)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(
        worst < 1e-5,
        "the crossfade of the same audio plays it at its own level; largest difference {worst}"
    );
}

#[test]
fn edits_and_undo_leave_the_render_exact_and_the_media_untouched() {
    let (mut s, mem) = setup();
    let before = render(&s, &mem, 480);
    let media_before = signal(1, 20_000);
    let mut h = History::default();
    let cmd = trim_clip(&s, "c1", 500, 6000).unwrap();
    h.exec(&mut s, "Trim", cmd).unwrap();
    let cmd = set_clip_gain(&s, "c3", -9.0).unwrap();
    h.exec(&mut s, "Gain", cmd).unwrap();
    let cmd = move_clip(&s, "c2", 3000, Some("b")).unwrap();
    h.exec(&mut s, "Move", cmd).unwrap();
    let cmd = delete_clip(&s, "c1").unwrap();
    h.exec(&mut s, "Delete", cmd).unwrap();
    assert_ne!(render(&s, &mem, 480), before, "the edits are heard");
    while h.undo(&mut s).unwrap().is_some() {}
    assert_eq!(
        render(&s, &mem, 480),
        before,
        "undo restores the exact output"
    );
    assert_eq!(signal(1, 20_000), media_before);
}

#[test]
fn a_saved_session_renders_the_same_after_reopening() {
    let (mut s, mem) = setup();
    s.tracks[0].gain_db = -2.5;
    s.tracks[0].clips[0].fade_in = 400;
    s.tracks[1].pan = 0.35;
    s.automation = vec![Lane {
        target: Target {
            track: "b".into(),
            param: "pan".into(),
        },
        points: vec![
            Point {
                frame: 0,
                value: -1.0,
                curve: Curve::Smooth,
            },
            Point {
                frame: 12_000,
                value: 1.0,
                curve: Curve::Step,
            },
        ],
    }];
    let first = render(&s, &mem, 480);
    let dir = std::env::temp_dir().join(format!("vyom-timeline-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("mix.vydsession");
    save(&file, &s).unwrap();
    let reopened = load(&file).unwrap();
    assert_eq!(reopened, s);
    assert_eq!(
        render(&reopened, &mem, 777),
        first,
        "reopened, it renders bit for bit the same"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn files_load_at_the_session_rate_and_a_missing_one_is_reported() {
    let dir = std::env::temp_dir().join(format!("vyom-timeline-load-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // one second of a 441 Hz tone, mono, 16-bit, at 44.1 kHz
    let pcm: Vec<u8> = (0..44_100)
        .flat_map(|i| {
            (((i as f32 * 441.0 * std::f32::consts::TAU / 44_100.0).sin() * 12_000.0) as i16)
                .to_le_bytes()
        })
        .collect();
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + pcm.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1u8, 0, 1, 0]);
    wav.extend(44_100u32.to_le_bytes());
    wav.extend((44_100u32 * 2).to_le_bytes());
    wav.extend([2u8, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend((pcm.len() as u32).to_le_bytes());
    wav.extend(&pcm);
    let path = dir.join("tone.wav");
    std::fs::write(&path, wav).unwrap();

    let mut s = Session::new("Load", "test");
    s.media = vec![
        Media {
            id: "tone".into(),
            path: path.display().to_string(),
            relative: None,
            sample_rate: 44_100,
            channels: 1,
            frames: 44_100,
            fingerprint: None,
            recipe: None,
        },
        Media {
            id: "gone".into(),
            path: dir.join("gone.wav").display().to_string(),
            relative: None,
            sample_rate: 44_100,
            channels: 1,
            frames: 44_100,
            fingerprint: None,
            recipe: None,
        },
    ];
    let (mem, failed) = audio_timeline::load_media(&s, None);
    let n = mem.frames("tone").unwrap();
    assert!(
        n.abs_diff(RATE as u64) <= 2,
        "one second at 44.1 kHz becomes one second at 48 kHz, got {n} frames"
    );
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].0, "gone");
    let _ = std::fs::remove_dir_all(dir);
}

/// The mixer's meters: each track reports the loudest sample it delivered, after its fader, and the count starts again once taken.
#[test]
fn levels_report_each_tracks_peak_after_its_fader_and_reset_when_taken() {
    let (mut s, mem) = setup();
    s.tracks[1].gain_db = -6.0;
    let live = audio_timeline::Live::new(s, mem);
    let mut out = vec![[0.0f32; 2]; 12_000];
    live.render(2000, &mut out);
    let levels = live.take_levels();
    let (m1, m2) = (signal(1, 20_000), signal(2, 20_000));
    let peak = |sig: &[f32], from: usize, to: usize, g: f32| {
        sig[from * 2..to * 2]
            .iter()
            .fold(0f32, |a, v| a.max(v.abs()))
            * g
    };
    // track a plays media 1 over frames 2000..8000 and 10_000..14_000 of this span; track b is 6 dB down
    let want_a = peak(&m1, 2000, 8000, 1.0).max(peak(&m1, 0, 4000, 1.0));
    let want_b = peak(&m2, 0, 12_000, 10f32.powf(-6.0 / 20.0));
    assert!(
        (levels["a"] - want_a).abs() < 1e-4,
        "a {} vs {}",
        levels["a"],
        want_a
    );
    assert!(
        (levels["b"] - want_b).abs() < 1e-4,
        "b {} vs {}",
        levels["b"],
        want_b
    );
    assert!(levels.contains_key("master"));
    assert_eq!(
        levels["a"],
        levels["a:l"].max(levels["a:r"]),
        "the two sides are reported too"
    );
    assert!(levels["a:l"] != levels["a:r"]);
    assert!(
        live.take_levels().is_empty(),
        "taking the levels starts the count again"
    );
}

#[test]
fn a_track_nothing_is_done_to_comes_out_bit_for_bit_and_two_add_up_exactly() {
    let noise = |mut x: u32| -> Vec<f32> {
        (0..9_600)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                x as f32 / u32::MAX as f32 * 1.9 - 0.95
            })
            .collect()
    };
    let (a, b) = (noise(1), noise(2));
    let mut media = MemoryMedia::new();
    media.insert("a", 2, &a);
    media.insert("b", 2, &b);
    let mut s = Session::new("exact", "test");
    s.tracks.clear();
    for id in ["a", "b"] {
        let mut t = track(id, TrackKind::Audio);
        t.clips.push(clip(id, id, 0, 4_800));
        s.tracks.push(t);
    }
    s.tracks.push(track("master", TrackKind::Master));
    let sum: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y).collect();
    assert!(Timeline::new(&s).render_offline(&media, 0, 4_800, 512) == sum);
    s.tracks[1].mute = true;
    assert!(Timeline::new(&s).render_offline(&media, 0, 4_800, 512) == a);
}

#[test]
fn a_reversed_clip_plays_its_part_from_the_end() {
    let (mut s, mem) = setup();
    s.tracks[1].clips.clear();
    s.tracks[0].clips = vec![clip("c1", "m1", 1000, 6000)];
    s.tracks[0].clips[0].offset = 3000;
    let forward = render(&s, &mem, 512);
    let c = session_model::edit::reverse_clip(&s, "c1").unwrap();
    let mut h = session_model::History::default();
    h.exec(&mut s, "Reverse", c).unwrap();
    let back = render(&s, &mem, 512);
    for k in 0..6000 {
        assert_eq!(at(&back, 1000 + k), at(&forward, 6999 - k), "frame {k}");
    }
    assert_eq!(back, render(&s, &mem, 37), "blocks do not matter");
    // cut in two it sounds the same, and each half can be drawn out into the audio beside it
    let split = session_model::edit::split_clip(&s, "c1", 3500, "c1b").unwrap();
    h.exec(&mut s, "Split", split).unwrap();
    assert_eq!(render(&s, &mem, 512), back);
    let trim = session_model::edit::trim_clip(&s, "c1", 2000, 3000).unwrap();
    h.exec(&mut s, "Trim", trim).unwrap();
    let less = render(&s, &mem, 512);
    for f in 2000..3000 {
        assert_eq!(at(&less, f), at(&back, f));
    }
    assert_eq!(at(&less, 1999), [0.0; 2]);
    let whole = session_model::edit::trim_clip(&s, "c1", 1000, 3500).unwrap();
    h.exec(&mut s, "Trim", whole).unwrap();
    assert_eq!(render(&s, &mem, 512), back);
}
