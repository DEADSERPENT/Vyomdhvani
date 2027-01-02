//! Automation of strips and sends (M4: SYS-08, ENG-07, RG-14).

use audio_timeline::{Live, Memory, MemoryMedia, Timeline};
use session_model::automation::{value_at, PARAMS};
use session_model::*;

const RATE: u32 = 48_000;
const LEN: usize = 48_000;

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
        strip: Strip::default(),
        clips: vec![],
    }
}

/// One audio track per signal, a bus and a master.
fn session(signals: &[Vec<f32>]) -> (Session, MemoryMedia) {
    let mut s = Session::new("Automation", "test");
    s.id = "p".into();
    let mut mem = MemoryMedia::new();
    for (k, x) in signals.iter().enumerate() {
        let (m, frames) = (format!("m{k}"), x.len() as u64 / 2);
        mem.insert(&m, 2, x);
        s.media.push(Media {
            id: m.clone(),
            path: format!("C:\\{m}.wav"),
            relative: None,
            sample_rate: RATE,
            channels: 2,
            frames,
            fingerprint: None,
            recipe: None,
        });
        let mut t = track(&format!("t{k}"), TrackKind::Audio);
        t.clips = vec![Clip {
            id: format!("c{k}"),
            media: m,
            start: 0,
            offset: 0,
            length: frames,
            gain_db: 0.0,
            fade_in: 0,
            fade_out: 0,
            mute: false,
            reversed: false,
        }];
        s.tracks.push(t);
    }
    s.tracks.push(track("bus", TrackKind::Bus));
    s.tracks.push(track("master", TrackKind::Master));
    (s, mem)
}

fn tone(hz: f64, level: f64) -> Vec<f32> {
    (0..LEN)
        .flat_map(|i| {
            let v = (i as f64 * hz * std::f64::consts::TAU / RATE as f64).sin() * level;
            [v as f32; 2]
        })
        .collect()
}

fn noise(seed: u32, level: f32) -> Vec<f32> {
    let mut x = seed.wrapping_mul(2_654_435_761) | 1;
    (0..LEN * 2)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32 * 2.0 - 1.0) * level
        })
        .collect()
}

/// Everything on, at settings that work on noise.
fn busy() -> Strip {
    let mut s = Strip::default();
    s.gate.enabled = true;
    s.gate.threshold_db = -14.0;
    s.gate.hold_ms = 1.0;
    s.eq.enabled = true;
    s.eq.low_cut = true;
    for b in &mut s.eq.bands {
        b.gain_db = 5.0;
    }
    s.comp.enabled = true;
    s.comp.threshold_db = -24.0;
    s.delay.enabled = true;
    s.delay.time_ms = 40.0;
    s.reverb.enabled = true;
    s.limiter.enabled = true;
    s.limiter.ceiling_db = -8.0;
    s
}

fn lane(track: &str, param: &str, points: &[(u64, f64, Curve)]) -> Lane {
    Lane {
        target: Target {
            track: track.into(),
            param: param.into(),
        },
        points: points
            .iter()
            .map(|&(frame, value, curve)| Point {
                frame,
                value,
                curve,
            })
            .collect(),
    }
}

fn render(s: &Session, mem: &MemoryMedia, block: usize) -> Vec<f32> {
    validate(s).unwrap();
    Timeline::new(s).render_offline(mem, 0, LEN as u64, block)
}

fn first_difference(a: &[f32], b: &[f32]) -> Option<usize> {
    a.iter().zip(b).position(|(a, b)| a != b).map(|i| i / 2)
}

/// Two settings of a parameter that sound different on `busy`.
fn two(min: f64, max: f64, log: bool) -> (f64, f64) {
    let at = |t: f64| {
        if log {
            min * (max / min).powf(t)
        } else {
            min + (max - min) * t
        }
    };
    (at(0.4), at(0.7))
}

/// RG-14: a change drawn at a frame happens at that frame, for every parameter there is, live and exported.
#[test]
fn gate_rg14_automation_lands_on_its_own_sample_live_and_offline() {
    // not on any grid or block edge
    const AT: u64 = 20_011;
    // loud and quiet in turn, so that a gate has something to open and close on
    let mut x = noise(7, 0.5);
    for (i, v) in x.iter_mut().enumerate() {
        if (i / 2 / 1_500) % 2 == 1 {
            *v *= 0.04;
        }
    }
    let (mut s, mem) = session(&[x]);
    s.tracks[0].strip = busy();
    s.tracks[0].sends = vec![Send {
        target: "bus".into(),
        gain_db: 0.0,
        pre_fader: false,
    }];
    let mut names: Vec<(&str, f64, f64)> = PARAMS
        .iter()
        .map(|p| {
            let (a, b) = two(p.min, p.max, p.log);
            (p.name, a, b)
        })
        .collect();
    names.extend([
        ("gain", -3.0, -9.0),
        ("pan", 0.0, 0.5),
        ("mute", 0.0, 1.0),
        ("send.bus", 0.0, -12.0),
    ]);
    // what acts on the very sample it hears; the others need a moment to be heard (a delay's next repeat, a detector's release)
    let direct = |n: &str| {
        n.starts_with("fx.eq")
            || ["gain", "pan", "mute", "send.bus", "fx.input", "fx.balance"].contains(&n)
            || ["fx.comp.makeup", "fx.comp.mix"].contains(&n)
    };
    for (name, a, b) in names {
        let mut s = s.clone();
        if name.ends_with("lowCut") || name == "fx.input" || name.starts_with("fx.eq") {
            // with nothing after it that looks ahead or reacts, the sample is plain to see
            let eq = s.tracks[0].strip.eq.clone();
            s.tracks[0].strip = Strip {
                eq,
                ..Strip::default()
            };
        }
        if name.starts_with("fx.gate") {
            // the gate alone, on a signal that keeps crossing its threshold
            let gate = s.tracks[0].strip.gate.clone();
            s.tracks[0].strip = Strip {
                gate,
                ..Strip::default()
            };
        }
        if name.starts_with("fx.limiter") {
            let limiter = s.tracks[0].strip.limiter.clone();
            s.tracks[0].strip = Strip {
                limiter,
                ..Strip::default()
            };
        }
        if name.starts_with("fx.comp") {
            // the compressor alone, with the loud parts just over its threshold
            let mut comp = s.tracks[0].strip.comp.clone();
            comp.threshold_db = -10.0;
            s.tracks[0].strip = Strip {
                comp,
                ..Strip::default()
            };
        }
        if name.starts_with("fx.comp")
            || name.starts_with("fx.delay")
            || name.starts_with("fx.reverb")
        {
            s.tracks[0].strip.limiter.enabled = false;
        }
        let (a, b) = match name {
            "fx.gate.threshold" => (-20.0, -3.0),
            "fx.gate.hold" => (0.0, 20.0),
            "fx.delay.time" => (20.0, 60.0),
            "fx.limiter.ceiling" => (-8.0, -14.0),
            _ => (a, b),
        };
        s.automation = vec![lane("t0", name, &[(0, a, Curve::Step)])];
        let before = render(&s, &mem, 480);
        s.automation = vec![lane(
            "t0",
            name,
            &[(0, a, Curve::Step), (AT, b, Curve::Step)],
        )];
        let changed = render(&s, &mem, 480);
        let at = first_difference(&before, &changed).unwrap_or_else(|| panic!("{name} did nothing"))
            as u64;
        let look = Timeline::new(&s).latency() as u64;
        if name.starts_with("fx.limiter") {
            // a limiter turns down ahead of what it hears, by its look-ahead and no more
            assert!(at + look >= AT && at < AT + 1_500, "{name}: {at}");
        } else if direct(name) {
            assert_eq!(at, AT, "{name}");
        } else {
            assert!((AT..AT + 4_800).contains(&at), "{name}: {at}");
        }
        for block in [64, 977] {
            assert_eq!(
                first_difference(&changed, &render(&s, &mem, block)),
                None,
                "{name} in {block}"
            );
        }
        let live = Live::new(s, mem.clone());
        let mut played = vec![[0f32; 2]; LEN];
        for (k, b) in played.chunks_mut(480).enumerate() {
            live.render(k as u64 * 480, b);
        }
        assert_eq!(
            first_difference(&changed, played.as_flattened()),
            None,
            "{name} live"
        );
    }
}

#[test]
fn everything_moving_at_once_sounds_the_same_in_blocks_of_any_size() {
    let (mut s, mem) = session(&[noise(3, 0.4), noise(5, 0.3)]);
    s.tracks[0].strip = busy();
    s.tracks[1].sends = vec![Send {
        target: "bus".into(),
        gain_db: -6.0,
        pre_fader: true,
    }];
    let bus = s.tracks.iter_mut().find(|t| t.id == "bus").unwrap();
    bus.strip.eq.enabled = true;
    bus.strip.comp.enabled = true;
    // the second track keys the first one's compressor, and both ends move
    s.tracks[0].strip.comp.key = Some("t1".into());
    for (k, p) in PARAMS.iter().enumerate() {
        let (a, b) = two(p.min, p.max, p.log);
        let k = k as u64;
        for t in ["t0", "bus", "master"] {
            s.automation.push(lane(
                t,
                p.name,
                &[
                    (1_000 + k * 37, a, Curve::Linear),
                    (15_003 + k * 91, b, Curve::Smooth),
                    (31_000 + k * 13, a, Curve::Step),
                    (40_001 + k * 7, b, Curve::Linear),
                ],
            ));
        }
    }
    s.automation.push(lane(
        "t1",
        "send.bus",
        &[(500, -40.0, Curve::Smooth), (30_007, 3.0, Curve::Linear)],
    ));
    let whole = render(&s, &mem, LEN);
    assert!(whole.iter().any(|v| v.abs() > 0.01) && whole.iter().all(|v| v.is_finite()));
    for block in [61, 480, 4096] {
        assert_eq!(
            first_difference(&whole, &render(&s, &mem, block)),
            None,
            "blocks of {block}"
        );
    }
}

#[test]
fn levels_move_exactly_as_drawn_even_behind_a_limiter() {
    let ones = vec![0.25f32; LEN * 2];
    let (mut s, mem) = session(&[ones]);
    let ramp = [
        (4_800, -12.0, Curve::Linear),
        (28_800, 0.0, Curve::Smooth),
        (43_200, -6.0, Curve::Linear),
    ];
    let want = |l: &Lane, f: usize| 0.25 * 10f64.powf(value_at(&l.points, f as u64, false) / 20.0);
    let close = |out: &[f32], l: &Lane, what: &str| {
        for f in 0..LEN {
            let (got, want) = (out[f * 2] as f64, want(l, f));
            assert!(
                (got - want).abs() < 2e-6,
                "{what} at {f}: {got} and not {want}"
            );
        }
    };
    let input = lane("t0", "fx.input", &ramp);
    s.automation = vec![input.clone()];
    close(&render(&s, &mem, 480), &input, "input level");

    // heard through the send only
    s.tracks[0].sends = vec![Send {
        target: "bus".into(),
        gain_db: 0.0,
        pre_fader: true,
    }];
    s.tracks[0].mute = true;
    let send = lane("t0", "send.bus", &ramp);
    s.automation = vec![send.clone()];
    close(&render(&s, &mem, 480), &send, "send level");

    // the balance comes after the limiter and is still in time
    s.tracks[0].mute = false;
    s.tracks[0].sends.clear();
    s.tracks[0].strip.limiter.enabled = true;
    s.tracks[0].strip.limiter.ceiling_db = 0.0;
    s.automation = vec![lane(
        "t0",
        "fx.balance",
        &[(0, 0.0, Curve::Step), (9_001, 1.0, Curve::Step)],
    )];
    let out = render(&s, &mem, 480);
    assert!(out[9_000 * 2] > 0.24 && out[9_001 * 2] == 0.0 && out[9_001 * 2 + 1] > 0.24);
}

/// Level of one frequency over a span, dB, through a window whose skirts are far below what is looked for.
fn line(x: &[f32], from: usize, n: usize, hz: f64) -> f64 {
    let (mut re, mut im, mut sum) = (0.0, 0.0, 0.0);
    for k in 0..n {
        let p = std::f64::consts::TAU * k as f64 / n as f64;
        let w = 0.35875 - 0.48829 * p.cos() + 0.14128 * (2.0 * p).cos() - 0.01168 * (3.0 * p).cos();
        let a = std::f64::consts::TAU * hz * k as f64 / RATE as f64;
        let v = x[(from + k) * 2] as f64 * w;
        re += v * a.cos();
        im += v * a.sin();
        sum += w;
    }
    20.0 * (2.0 * (re * re + im * im).sqrt() / sum).max(1e-12).log10()
}

#[test]
fn a_moving_filter_adds_no_tones_of_its_own() {
    let (mut s, mem) = session(&[tone(1_000.0, 0.25)]);
    s.tracks[0].strip.eq.enabled = true;
    // 12 dB in a tenth of a second: a quick move of the hand
    s.automation = vec![lane(
        "t0",
        "fx.eq.2.gain",
        &[(12_000, 0.0, Curve::Linear), (16_800, 12.0, Curve::Linear)],
    )];
    s.tracks[0].strip.eq.bands[1].freq = 1_000.0;
    let out = render(&s, &mem, 480);
    let carrier = line(&out, 12_000, 4_800, 1_000.0);
    // the settings change 6000 times a second: what that adds sits 1 kHz to either side of it
    let worst = [5_000.0, 7_000.0, 11_000.0, 13_000.0]
        .map(|hz| line(&out, 12_000, 4_800, hz) - carrier)
        .into_iter()
        .fold(f64::MIN, f64::max);
    println!("moving EQ: worst added tone {worst:.1} dB below the signal");
    assert!(worst < -60.0, "{worst}");
}

#[test]
fn a_jump_into_the_middle_lands_on_the_settings_of_that_place() {
    let (mut s, mem) = session(&[noise(9, 0.3)]);
    s.tracks[0].strip.eq.enabled = true;
    s.tracks[0].strip.comp.enabled = true;
    s.automation = vec![
        lane(
            "t0",
            "fx.eq.2.gain",
            &[(0, -12.0, Curve::Linear), (48_000, 12.0, Curve::Linear)],
        ),
        lane(
            "t0",
            "fx.comp.threshold",
            &[(0, 0.0, Curve::Linear), (48_000, -40.0, Curve::Linear)],
        ),
    ];
    let through = render(&s, &mem, 480);
    let mut there = vec![[0f32; 2]; 2_000];
    Timeline::new(&s).render_with(&mem, &mut Memory::new(), 36_001, &mut there);
    let worst = there
        .as_flattened()
        .iter()
        .zip(&through[36_001 * 2..])
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(worst < 1e-3, "{worst}");
}

#[test]
fn a_repeat_that_grows_by_automation_is_let_out_to_its_end() {
    let (mut s, _) = session(&[noise(1, 0.2)]);
    s.tracks[0].strip.delay.enabled = true;
    s.tracks[0].strip.delay.feedback = 0.0;
    let short = Timeline::new(&s).sound_end();
    s.automation = vec![lane(
        "t0",
        "fx.delay.feedback",
        &[(0, 0.0, Curve::Linear), (47_000, 0.8, Curve::Linear)],
    )];
    assert!(Timeline::new(&s).sound_end() > short + RATE as u64);
}

/// What a fully automated strip costs (RG-04 budget). Meaningful in release only.
#[test]
fn automated_strip_cost() {
    if cfg!(debug_assertions) {
        return;
    }
    let (mut s, mem) = session(&[noise(2, 0.3)]);
    s.tracks[0].strip = busy();
    let time = |s: &Session| {
        let t = std::time::Instant::now();
        std::hint::black_box(render(s, &mem, 480));
        t.elapsed().as_secs_f64() * 100.0 // of one second of audio, in percent
    };
    let still = (0..3).map(|_| time(&s)).fold(f64::MAX, f64::min);
    for p in PARAMS {
        let (a, b) = two(p.min, p.max, p.log);
        s.automation.push(lane(
            "t0",
            p.name,
            &[(0, a, Curve::Linear), (47_999, b, Curve::Linear)],
        ));
    }
    let moving = (0..3).map(|_| time(&s)).fold(f64::MAX, f64::min);
    println!("one full strip: {still:.2} % of real time still, {moving:.2} % with all {} settings moving", PARAMS.len());
    assert!(moving < 10.0, "{moving}");
}

// ------------------------------------------------------------------------------------------------ the rack

fn insert(id: &str, kind: &str) -> session_model::rack::Insert {
    session_model::rack::Insert::new(id, kind)
}

fn hold(track: &str, param: &str, at: u64, a: f64, b: f64) -> Lane {
    let p = |frame, value| Point {
        frame,
        value,
        curve: Curve::Step,
    };
    Lane {
        target: Target {
            track: track.into(),
            param: param.into(),
        },
        points: vec![p(0, a), p(at, b)],
    }
}

fn all_of(s: &Session, mem: &MemoryMedia, block: usize) -> Vec<f32> {
    validate(s).unwrap();
    Timeline::new(s).render_offline(mem, 0, LEN as u64, block)
}

/// The first frame that differs by more than `by`.
fn parts(a: &[f32], b: &[f32], by: f32) -> usize {
    a.iter()
        .zip(b)
        .position(|(a, b)| (a - b).abs() > by)
        .unwrap()
        / 2
}

#[test]
fn a_lane_lands_on_its_frame_however_late_the_signal_reaches_the_effect() {
    const AT: u64 = 20_011;
    let (mut s, mem) = session(&[noise(1, 0.2)]);
    // three effects that hold the signal back, and one after them that does not; then the delay, behind the rack
    s.tracks[0].strip.rack = vec![
        insert("e-1", "pitch"),
        insert("e-2", "linearEq"),
        insert("e-3", "maximizer"),
        insert("e-4", "ringMod").with("mix", 0.0),
    ];
    let still = all_of(&s, &mem, 480);
    for block in [64, 480, 977, LEN] {
        s.automation = vec![hold("t0", "rack.e-4.mix", AT, 0.0, 1.0)];
        let at = parts(&all_of(&s, &mem, block), &still, 0.0) as u64;
        assert!((AT..AT + 4).contains(&at), "in blocks of {block}: {at}");
    }
    s.tracks[0].strip.delay.enabled = true;
    s.tracks[0].strip.delay.mix = 0.0;
    s.automation = vec![hold("t0", "fx.delay.mix", AT, 0.0, 1.0)];
    let at = parts(&all_of(&s, &mem, 480), &still, 0.0) as u64;
    assert!((AT..AT + 4).contains(&at), "behind the rack: {at}");
}

#[test]
fn every_effect_with_everything_moving_is_the_same_in_blocks_of_any_size() {
    use session_model::rack::KINDS;
    let (mut s, mem) = session(&[noise(1, 0.2), noise(2, 0.2)]);
    for k in KINDS {
        let mut x = insert("e-1", k.id);
        x.key = k.keyed.then(|| "t1".into());
        x.media = k.file.then(|| "m1".into());
        // one that holds back comes first, so the key has to wait too
        s.tracks[0].strip.rack = vec![insert("e-0", "maximizer"), x];
        s.automation = k
            .settings
            .iter()
            .filter(|x| x.moves)
            .map(|x| Lane {
                target: Target {
                    track: "t0".into(),
                    param: format!("rack.e-1.{}", x.id),
                },
                points: (0..5)
                    .map(|i| Point {
                        frame: i * 9_001,
                        value: if i % 2 == 0 { x.min } else { x.max },
                        curve: [Curve::Linear, Curve::Smooth, Curve::Step][i as usize % 3],
                    })
                    .collect(),
            })
            .collect();
        let a = all_of(&s, &mem, 480);
        for block in [64, 977] {
            assert!(
                a == all_of(&s, &mem, block),
                "{} in blocks of {block}",
                k.id
            );
        }
        assert!(a.iter().all(|v| v.is_finite()), "{}", k.id);
    }
}

#[test]
fn tracks_stay_in_time_with_each_other_and_with_their_keys_behind_a_slow_rack() {
    let x = noise(3, 0.2);
    let (mut s, mem) = session(&[x.clone(), x.iter().map(|v| -v).collect()]);
    // the same sound turned over: with both in time nothing is left
    s.tracks[0].strip.rack = vec![
        insert("e-1", "pitch"),
        insert("e-2", "vibrato").with("depth", 0.0),
    ];
    let left = all_of(&s, &mem, 480)[12_000..LEN * 2 - 12_000]
        .iter()
        .fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(left < 1e-4, "{left} is left");

    // a key that sounds from one frame on turns the other down from that frame on, though its strip is slow
    const AT: usize = 24_000;
    let mut key = noise(4, 0.8);
    key[..AT * 2].fill(0.0);
    let (mut s, mem) = session(&[tone(440.0, 0.3), key]);
    s.tracks[1].output = Some("bus".into());
    s.tracks[2].mute = true;
    let mut duck = insert("e-2", "dynamics")
        .with("threshold", -40.0)
        .with("ratio", 20.0)
        .with("attack", 0.05);
    let free = {
        s.tracks[0].strip.rack = vec![
            insert("e-1", "pitch"),
            insert("e-2", "dynamics").with("threshold", 0.0),
        ];
        all_of(&s, &mem, 480)
    };
    duck.key = Some("t1".into());
    s.tracks[0].strip.rack[1] = duck;
    let at = parts(&all_of(&s, &mem, 480), &free, 1e-3);
    assert!((AT..AT + 40).contains(&at), "the key is heard at {at}");
}

#[test]
fn a_convolution_plays_through_media_of_the_session_and_rings_to_its_end() {
    let mut hit = vec![0.0f32; LEN * 2];
    hit[0] = 1.0;
    hit[1] = 1.0;
    // a response with one late echo
    let mut ir = vec![0.0f32; LEN * 2];
    ir[30_000 * 2] = 0.5;
    ir[30_000 * 2 + 1] = 0.5;
    let (mut s, mem) = session(&[hit, ir]);
    s.tracks[1].clips.clear();
    let mut x = insert("e-1", "convolution").with("mix", 1.0);
    x.media = Some("m1".into());
    s.tracks[0].strip.rack = vec![x];
    let y = all_of(&s, &mem, 480);
    let top = (0..LEN)
        .max_by(|a, b| y[a * 2].abs().total_cmp(&y[b * 2].abs()))
        .unwrap();
    assert_eq!(top, 30_000);
    assert!((y[top * 2] - 1.0).abs() < 1e-4, "{}", y[top * 2]);
    let t = Timeline::new(&s);
    assert!(t.sound_end() >= t.end() + LEN as u64);
    s.tracks[0].strip.rack[0].media = Some("gone".into());
    assert!(validate(&s).is_err());
}

#[test]
fn effects_switched_moved_and_taken_out_while_playing_never_break_the_sound() {
    let (mut s, mem) = session(&[tone(300.0, 0.3)]);
    let live = Live::new(s.clone(), mem.clone());
    let mut buf = vec![[0.0f32; 2]; 480];
    let kinds = session_model::rack::KINDS;
    for n in 0..LEN / 480 {
        let (a, b) = (
            kinds[n % kinds.len()].id,
            kinds[(n * 7 + 3) % kinds.len()].id,
        );
        let rack = &mut s.tracks[0].strip.rack;
        match n % 5 {
            0 => *rack = vec![insert("e-1", a), insert("e-2", b), insert("e-3", "filter")],
            1 => rack.reverse(),
            2 => rack[0].enabled = false,
            3 => {
                rack.remove(1);
            }
            _ => rack.clear(),
        }
        live.lock().session = s.clone();
        live.render((n * 480) as u64, &mut buf);
        assert!(
            buf.as_flattened()
                .iter()
                .all(|v| v.is_finite() && v.abs() < 20.0),
            "{a} and {b}"
        );
    }
    assert!(buf.as_flattened().iter().any(|v| v.abs() > 0.2));
}

// ------------------------------------------------------------------------------------------------ modulators

fn modulator(id: &str, target: &str, amount: f64) -> session_model::modulation::Modulator {
    session_model::modulation::Modulator {
        id: id.into(),
        target: target.into(),
        amount,
        beats: 1.0,
        ..Default::default()
    }
}

#[test]
fn a_modulator_does_what_the_same_lane_would() {
    use session_model::modulation::Shape;
    let (mut s, mem) = session(&[tone(1000.0, 0.25)]);
    // a square of one beat, 24000 frames at 120: up for the first half, down for the second. The setting is in the middle
    s.tracks[0].strip.rack = vec![insert("e-1", "ringMod").with("mix", 0.5)];
    let mut m = modulator("m-1", "rack.e-1.mix", 0.25);
    m.shape = Shape::Square;
    s.tracks[0].strip.mods = vec![m];
    let a = all_of(&s, &mem, 480);
    s.tracks[0].strip.mods.clear();
    let p = |frame, value| Point {
        frame,
        value,
        curve: Curve::Step,
    };
    let mut lane = hold("t0", "rack.e-1.mix", 12_000, 0.75, 0.25);
    lane.points.extend([p(24_000, 0.75), p(36_000, 0.25)]);
    s.automation = vec![lane];
    assert!(a == all_of(&s, &mem, 480));
}

#[test]
fn a_modulator_moves_around_a_lane_and_on_the_input_and_the_balance() {
    let (mut s, mem) = session(&[vec![0.25; LEN * 2]]);
    let mut m = modulator("m-1", "fx.input", 0.1);
    let mut b = modulator("m-2", "fx.balance", 0.5);
    m.sync = false;
    m.hz = 2.0;
    b.sync = false;
    b.hz = 1.0;
    s.tracks[0].strip.mods = vec![m, b];
    let p = |frame, value| Point {
        frame,
        value,
        curve: Curve::Linear,
    };
    s.automation = vec![Lane {
        target: Target {
            track: "t0".into(),
            param: "fx.input".into(),
        },
        points: vec![p(0, -12.0), p(LEN as u64, 0.0)],
    }];
    let y = all_of(&s, &mem, 977);
    for n in (0..LEN).step_by(101) {
        let t = n as f64 / RATE as f64;
        let turn = |hz: f64| (t * hz * std::f64::consts::TAU).sin();
        let gain = 10f64.powf((-12.0 + 12.0 * t + 8.4 * turn(2.0)) / 20.0) * 0.25;
        let side = turn(1.0);
        let want = [gain * (1.0 - side).min(1.0), gain * (1.0 + side).min(1.0)];
        for (c, want) in want.into_iter().enumerate() {
            let got = y[n * 2 + c] as f64;
            assert!((got - want).abs() < 1e-5, "{n}: {got} for {want}");
        }
    }
}

#[test]
fn modulators_are_the_same_in_blocks_of_any_size_and_from_any_place() {
    use session_model::modulation::Shape::*;
    let (mut s, mem) = session(&[noise(5, 0.2)]);
    s.tracks[0].strip = busy();
    s.tracks[0].strip.rack = vec![
        insert("e-1", "pitch"),
        insert("e-2", "filter"),
        insert("e-3", "tremolo"),
    ];
    let on = [
        (Sine, "rack.e-2.freq"),
        (Triangle, "rack.e-1.shift"),
        (Saw, "fx.eq.2.gain"),
        (Random, "fx.comp.threshold"),
        (Steps, "rack.e-2.res"),
        (Envelope, "rack.e-3.depth"),
        (Sine, "fx.delay.mix"),
        (Random, "rack.e-2.freq"),
        (Sine, "rack.gone.freq"),
    ];
    s.tracks[0].strip.mods = on
        .iter()
        .enumerate()
        .map(|(i, (shape, target))| {
            let mut m = modulator(&format!("m-{i}"), target, 0.2);
            m.shape = *shape;
            m.glide = 0.3;
            m
        })
        .collect();
    let a = all_of(&s, &mem, 480);
    for block in [64, 977, LEN] {
        assert!(a == all_of(&s, &mem, block), "in blocks of {block}");
    }
    s.tracks[0].strip.mods.clear();
    assert!(a != all_of(&s, &mem, 480));
}
