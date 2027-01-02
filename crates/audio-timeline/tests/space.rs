//! Tracks with a place in the room: levels, sides, movement, timing and speakers (M5).

use audio_timeline::{Array, Memory, MemoryMedia, Timeline};
use session_model::space::{Listener, Place};
use session_model::{Clip, Curve, Lane, Media, Point, Session, Target, Track, TrackKind};
use std::f64::consts::TAU;

const R: usize = 48_000;

fn track(id: &str, kind: TrackKind, place: Option<Place>) -> Track {
    let clips = match kind {
        TrackKind::Audio => vec![Clip {
            id: format!("c-{id}"),
            media: "m-1".into(),
            start: 0,
            offset: 0,
            length: 2 * R as u64,
            gain_db: 0.0,
            fade_in: 0,
            fade_out: 0,
            mute: false,
            reversed: false,
        }],
        _ => vec![],
    };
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
        output: None,
        sends: vec![],
        strip: Default::default(),
        clips,
        frozen: None,
        place,
    }
}

fn session(places: &[Option<Place>]) -> Session {
    let mut s = Session::new("space", "test");
    s.id = "p".into();
    s.media.push(Media {
        id: "m-1".into(),
        sample_rate: R as u32,
        channels: 2,
        frames: 2 * R as u64,
        path: "C:\\m.wav".into(),
        relative: None,
        fingerprint: None,
        recipe: None,
    });
    s.tracks.retain(|t| t.kind != TrackKind::Master);
    for (k, p) in places.iter().enumerate() {
        s.tracks
            .push(track(&format!("t-{k}"), TrackKind::Audio, p.clone()));
    }
    s.tracks.push(track("master", TrackKind::Master, None));
    session_model::validate(&s).unwrap();
    s
}

fn media(f: impl Fn(usize) -> f32) -> MemoryMedia {
    let mut m = MemoryMedia::new();
    let x: Vec<f32> = (0..2 * R).flat_map(|i| [f(i); 2]).collect();
    m.insert("m-1", 2, &x);
    m
}

fn noise(i: usize) -> f32 {
    let mut x = (i as u32).wrapping_mul(0x9E37_79B9) ^ 0x55AA_1234;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x as f32 / u32::MAX as f32 - 0.5) * 0.5
}

fn render(s: &Session, m: &MemoryMedia, from: usize, n: usize) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0; 2]; n];
    Timeline::new(s).render(m, from as u64, &mut out);
    out
}

fn db(x: impl Iterator<Item = f32>) -> f64 {
    let (n, e) = x.fold((0, 0.0), |(n, e), v| (n + 1, e + (v as f64).powi(2)));
    10.0 * (e / n.max(1) as f64 + 1e-30).log10()
}

fn at(x: f64, y: f64, z: f64) -> Place {
    Place {
        x,
        y,
        z,
        air: false,
        ..Place::default()
    }
}

fn lane(track: &str, param: &str, points: &[(usize, f64)]) -> Lane {
    Lane {
        target: Target {
            track: track.into(),
            param: param.into(),
        },
        points: (points.iter())
            .map(|&(f, value)| Point {
                frame: f as u64,
                value,
                curve: Curve::Linear,
            })
            .collect(),
    }
}

#[test]
fn the_near_ear_is_louder_and_each_doubling_takes_6_db() {
    let m = media(noise);
    let levels = |p: Place| {
        let out = render(&session(&[Some(p)]), &m, R, R / 4);
        [db(out.iter().map(|f| f[0])), db(out.iter().map(|f| f[1]))]
    };
    let right = levels(at(2.0, 0.0, 0.0));
    assert!(right[1] > right[0] + 6.0, "{right:?}");
    let left = levels(at(-2.0, 0.0, 0.0));
    assert!(left[0] > left[1] + 6.0, "{left:?}");
    let (a, b) = (levels(at(0.0, 2.0, 0.0)), levels(at(0.0, 4.0, 0.0)));
    assert!((a[0] - b[0] - 6.02).abs() < 0.1, "{a:?} {b:?}");
    // as loud at the reference distance as it is without a place
    let plain = render(&session(&[None]), &m, R, R / 4);
    let (one, plain) = (levels(at(0.0, 1.0, 0.0)), db(plain.iter().map(|f| f[0])));
    assert!((one[0] - plain).abs() < 4.0, "{one:?} {plain}");
}

#[test]
fn air_and_a_back_turned_take_highs_away() {
    let m = media(noise);
    let highs = |p: Place| {
        let out = render(&session(&[Some(p)]), &m, R, R / 4);
        db(out.windows(2).map(|w| w[1][0] - w[0][0])) - db(out.iter().map(|f| f[0]))
    };
    let near = highs(Place {
        air: true,
        ..at(0.0, 1.0, 0.0)
    });
    let far = highs(Place {
        air: true,
        ..at(0.0, 60.0, 0.0)
    });
    assert!(far < near - 3.0, "{near} {far}");
    let away = highs(Place {
        facing: 0.0,
        directivity: 1.0,
        ..at(0.0, 1.0, 0.0)
    });
    assert!(away < near - 5.0, "{near} {away}");
}

#[test]
fn blocks_of_any_size_give_the_same_and_moving_makes_no_steps() {
    let m = media(|i| ((i as f64 * 300.0 / R as f64 * TAU).sin() * 0.4) as f32);
    let mut s = session(&[Some(at(-3.0, 1.0, 0.0))]);
    s.automation = vec![
        lane("t-0", "space.x", &[(0, -3.0), (R, 3.0)]),
        lane("t-0", "space.size", &[(0, 0.0), (R, 4.0)]),
        lane("master", "listener.yaw", &[(0, 0.0), (R, 720.0)]),
    ];
    session_model::validate(&s).unwrap();
    let t = Timeline::new(&s);
    let whole = t.render_offline(&m, 0, R as u64, 4096);
    assert_eq!(
        whole,
        t.render_offline(&m, 0, R as u64, 333),
        "the same in any blocks"
    );
    // a 300 Hz tone this loud moves by 0.016 a sample; the head model and the turn may bend that, a step would be far more
    let step = (1..R)
        .map(|i| (whole[i * 2] - whole[i * 2 - 2]).abs())
        .fold(0.0, f32::max);
    assert!(step < 0.05, "{step}");
    let (a, b) = (whole[R / 5], whole[R]);
    assert!(a.is_finite() && b.is_finite());
}

#[test]
fn something_that_passes_changes_its_pitch_and_something_still_does_not() {
    let m = media(|i| ((i as f64 * 1000.0 / R as f64 * TAU).sin() * 0.4) as f32);
    let pitch = |doppler: f64, from: usize| {
        let mut s = session(&[Some(Place {
            doppler,
            rolloff: 0.0,
            ..at(0.0, 60.0, 0.0)
        })]);
        // 30 m/s towards the listener, past them, and away
        s.automation = vec![lane("t-0", "space.y", &[(0, 30.0), (2 * R, -30.0)])];
        let out = render(&s, &m, from, R / 4);
        let ups: Vec<f64> = (1..out.len())
            .filter(|&i| out[i - 1][0] <= 0.0 && out[i][0] > 0.0)
            .map(|i| i as f64 - out[i][0] as f64 / (out[i][0] - out[i - 1][0]) as f64)
            .collect();
        R as f64 * (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0])
    };
    assert!((pitch(0.0, R / 4) - 1000.0).abs() < 1.0);
    let (near, away) = (pitch(1.0, R / 4), pitch(1.0, R * 3 / 2));
    assert!((near - 1000.0 * (1.0 + 30.0 / 343.0)).abs() < 4.0, "{near}");
    assert!((away - 1000.0 * (1.0 - 30.0 / 343.0)).abs() < 4.0, "{away}");
}

#[test]
fn a_placed_track_stays_in_time_with_the_others() {
    // one click, in a track with a place and in one without
    let m = media(|i| if i == R { 0.5 } else { 0.0 });
    let first = |p: Option<Place>| {
        let out = render(
            &session(&[p, Some(at(0.0, 2.0, 0.0))]),
            &m,
            R - 2_000,
            4_000,
        );
        out.iter()
            .position(|f| f[0].abs() > 0.2)
            .map(|k| k as i64 - 2_000)
    };
    assert_eq!(first(None), Some(0), "the delay of placing is made up for");
    let placed = render(&session(&[Some(at(0.0, 1.0, 0.0))]), &m, R - 2_000, 4_000);
    let loudest = placed.iter().map(|f| f[0].abs()).fold(0.0, f32::max);
    let begins = placed
        .iter()
        .position(|f| f[0].abs() > loudest * 0.1)
        .unwrap() as i64
        - 2_000;
    // measured by itself, the built-in head model gives its first sound 68 frames after the click
    assert!(
        (60..76).contains(&begins),
        "{begins}: only what the head model itself takes"
    );
}

#[test]
fn several_objects_move_at_once_over_speakers_and_stay_in_time() {
    // 7.1.4: FL FR FC LFE BL BR SL SR and four above
    let dirs = [
        Some((-30.0, 0.0)),
        Some((30.0, 0.0)),
        Some((0.0, 0.0)),
        None,
        Some((-150.0, 0.0)),
        Some((150.0, 0.0)),
        Some((-90.0, 0.0)),
        Some((90.0, 0.0)),
        Some((-45.0, 45.0)),
        Some((45.0, 45.0)),
        Some((-135.0, 45.0)),
        Some((135.0, 45.0)),
    ];
    let array = Array::new(&dirs).unwrap();
    let m = media(noise);
    let mut s = session(&[Some(at(1.0, 0.0, 0.0)), Some(at(-1.0, 0.0, 0.0))]);
    s.automation = vec![
        lane("t-0", "space.x", &[(R / 2, 1.0), (R, 0.0)]),
        lane("t-0", "space.y", &[(R / 2, 0.0), (R, 1.0)]),
    ];
    let render = |s: &Session, from: usize| {
        let mut out = vec![0.0f32; 12 * R / 4];
        Timeline::new(s).render_speakers(
            &m,
            &mut Memory::new(),
            from as u64,
            &array,
            [0, 1],
            &mut out,
        );
        out
    };
    let loud = |x: &[f32]| -> Vec<f64> {
        (0..12)
            .map(|c| db(x.iter().skip(c).step_by(12).copied()))
            .collect()
    };
    let before = loud(&render(&s, R / 8));
    assert!(
        before[7] > -20.0 && before[6] > -20.0 && before[2] < -100.0,
        "{before:?}"
    );
    let after = loud(&render(&s, R + R / 4));
    assert!(
        after[2] > -20.0 && after[6] > -20.0 && after[7] < -100.0,
        "{after:?}"
    );
    assert!(after[3] < -200.0, "nothing goes to the subwoofer");
    // the sound itself, on time, at its own level
    let one = session(&[Some(at(0.0, 1.0, 0.0))]);
    let out = render(&one, R / 2);
    for k in 0..1000 {
        assert!(
            (out[k * 12 + 2] - noise(R / 2 + k)).abs() < 1e-5,
            "frame {k}"
        );
    }
    // the master fader is over the objects too, and a track without a place is in the front pair
    let mut quiet = session(&[Some(at(0.0, 1.0, 0.0)), None]);
    quiet.tracks.last_mut().unwrap().gain_db = -20.0;
    let out = render(&quiet, R / 2);
    let x = noise(R / 2 + 500);
    assert!((out[500 * 12 + 2] - x * 0.1).abs() < 1e-5 && (out[500 * 12] - x * 0.1).abs() < 1e-5);
}

#[test]
fn the_listener_turns_the_whole_room_but_not_what_is_locked_to_the_head() {
    let m = media(noise);
    let sides = |locked: bool| {
        let mut s = session(&[Some(Place {
            head_locked: locked,
            ..at(0.0, 2.0, 0.0)
        })]);
        s.listener = Listener {
            yaw: 90.0,
            ..Listener::default()
        };
        let out = render(&s, &m, R, R / 4);
        db(out.iter().map(|f| f[0])) - db(out.iter().map(|f| f[1]))
    };
    assert!(sides(false) > 6.0, "what was ahead is now to the left");
    // the two ears of the built-in head model are 2 dB apart for what is straight ahead
    assert!(sides(true).abs() < 3.0, "{}", sides(true));
}

/// `cargo test --release -p audio-timeline --test space budget -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn budget() {
    let m = media(noise);
    let p: Vec<_> = (0..32)
        .map(|k| Some(at(k as f64 / 4.0 - 4.0, 1.0, 0.5)))
        .collect();
    let mut s = session(&p);
    for k in 0..32 {
        s.automation.push(lane(
            &format!("t-{k}"),
            "space.y",
            &[(0, -5.0), (2 * R, 5.0)],
        ));
    }
    let t = std::time::Instant::now();
    let first = render(&s, &m, 0, 480);
    let started = t.elapsed();
    let t = std::time::Instant::now();
    let _ = Timeline::new(&s).render_offline(&m, 0, R as u64, 480);
    println!(
        "32 moving objects: first block {started:?}, then {:.1} % of real time",
        t.elapsed().as_secs_f64() * 100.0
    );
    assert!(first[0][0].is_finite());
}
