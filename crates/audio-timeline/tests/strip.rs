//! Channel strips and delay compensation (M3: MIX-01, MIX-04, MIX-05, ENG-04, RG-12).

use audio_timeline::{Live, Memory, MemoryMedia, Timeline};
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
        output: None,
        sends: vec![],
        strip: Strip::default(),
        clips: vec![],
    }
}

/// One audio track per signal, each from the start of the timeline, and a master.
fn session(signals: &[Vec<f32>]) -> (Session, MemoryMedia) {
    let mut s = Session::new("Strips", "test");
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
        }];
        s.tracks.push(t);
    }
    s.tracks.push(track("master", TrackKind::Master));
    (s, mem)
}

fn tone(hz: f32, level: f32) -> Vec<f32> {
    (0..LEN)
        .flat_map(|i| {
            let v = (i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin() * level;
            [v, v]
        })
        .collect()
}

/// Something with sharp edges, so that one frame out of place is plain to see.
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

fn render(s: &Session, mem: &MemoryMedia, block: usize) -> Vec<f32> {
    validate(s).unwrap();
    Timeline::new(s).render_offline(mem, 0, LEN as u64, block)
}

/// Level of one side over the second half, dB.
fn level(x: &[f32], side: usize) -> f64 {
    let v: Vec<f64> = x[x.len() / 2..]
        .iter()
        .skip(side)
        .step_by(2)
        .map(|v| *v as f64)
        .collect();
    10.0 * (v.iter().map(|v| v * v).sum::<f64>() / v.len() as f64)
        .max(1e-30)
        .log10()
}

/// A strip that uses everything, on audio loud enough to work it.
fn busy() -> Strip {
    let mut p = Strip {
        input_gain_db: 4.0,
        balance: -0.2,
        ..Default::default()
    };
    p.gate.enabled = true;
    p.gate.threshold_db = -12.0;
    p.eq.enabled = true;
    p.eq.low_cut = true;
    p.eq.bands[1].gain_db = 5.0;
    p.eq.bands[3].gain_db = -4.0;
    p.comp.enabled = true;
    p.limiter.enabled = true;
    p.limiter.ceiling_db = -6.0;
    p
}

#[test]
fn gate_rg12_tracks_stay_sample_aligned_whatever_their_strips_delay() {
    // quiet enough that the limiters never work: all a limiter then does is hold the signal back
    let (mut s, mem) = session(&[noise(1, 0.05), noise(2, 0.05), noise(3, 0.05)]);
    let at = s.tracks.len() - 1;
    s.tracks.insert(at, track("bus", TrackKind::Bus));
    s.tracks.insert(at, track("fx", TrackKind::Bus));
    let send = |target: &str, pre_fader| Send {
        target: target.into(),
        gain_db: -6.0,
        pre_fader,
    };
    s.tracks[0].output = Some("bus".into());
    s.tracks[1].sends = vec![send("bus", true), send("fx", false)];
    s.tracks[at].output = Some("bus".into());
    s.tracks[2].gain_db = -3.0;
    // a fader that jumps has to land on the same frame of audio, too
    s.automation.push(Lane {
        target: Target {
            track: "bus".into(),
            param: "gain".into(),
        },
        points: vec![
            Point {
                frame: 0,
                value: 0.0,
                curve: Curve::Step,
            },
            Point {
                frame: 20_001,
                value: -20.0,
                curve: Curve::Step,
            },
        ],
    });
    let plain = render(&s, &mem, 512);
    assert!(level(&plain, 0) > -60.0);
    let ids: Vec<String> = s.tracks.iter().map(|t| t.id.clone()).collect();
    // every combination of the six tracks holding their signal back
    for mask in 1u32..1 << ids.len() {
        let mut d = s.clone();
        for (k, t) in d.tracks.iter_mut().enumerate() {
            t.strip.limiter.enabled = mask & (1 << k) != 0;
        }
        assert!(Timeline::new(&d).latency() > 0);
        assert!(
            render(&d, &mem, 480) == plain,
            "limiters on {mask:06b} of {ids:?} moved the audio"
        );
    }
}

#[test]
fn a_working_strip_renders_the_same_in_blocks_of_any_size() {
    let (mut s, mem) = session(&[noise(4, 0.6), tone(220.0, 0.4)]);
    s.tracks[0].strip = busy();
    s.tracks[2].strip.comp.enabled = true;
    let whole = render(&s, &mem, LEN);
    for block in [64, 441, 1024] {
        assert!(render(&s, &mem, block) == whole, "blocks of {block}");
    }
}

#[test]
fn a_strip_that_is_off_leaves_the_audio_alone() {
    let (mut s, mem) = session(&[noise(5, 0.5)]);
    let plain = render(&s, &mem, 512);
    // settings are kept while a section is off, and an EQ that is on with nothing raised changes nothing
    let st = &mut s.tracks[0].strip;
    *st = busy();
    (st.input_gain_db, st.balance) = (0.0, 0.0);
    st.gate.enabled = false;
    st.comp.enabled = false;
    st.limiter.enabled = false;
    st.eq = ChannelEq {
        enabled: true,
        ..Default::default()
    };
    assert!(render(&s, &mem, 512) == plain);
}

#[test]
fn each_section_does_its_work() {
    let (base, mem) = session(&[tone(1000.0, 0.5)]);
    let from = level(&render(&base, &mem, 512), 0);
    let with = |f: &dyn Fn(&mut Strip)| {
        let mut s = base.clone();
        f(&mut s.tracks[0].strip);
        let out = render(&s, &mem, 512);
        (level(&out, 0) - from, level(&out, 1) - from)
    };
    let near = |got: f64, want: f64, off: f64| {
        assert!((got - want).abs() <= off, "{got:.2} dB, wanted {want:.2}")
    };
    near(with(&|p| p.input_gain_db = 6.0).0, 6.0, 0.01);

    // balance turns one side down and leaves the other where it was
    let (l, r) = with(&|p| p.balance = 0.5);
    near(l, -6.02, 0.01);
    near(r, 0.0, 0.001);
    assert!(with(&|p| p.balance = -1.0).1 < -100.0);

    near(
        with(&|p| {
            p.eq.enabled = true;
            p.eq.bands[1].freq = 1000.0;
            p.eq.bands[1].gain_db = -9.0;
        })
        .0,
        -9.0,
        0.05,
    );
    assert!(
        with(&|p| {
            p.eq.enabled = true;
            p.eq.low_cut = true;
            p.eq.low_cut_hz = 1000.0;
        })
        .0 < -2.9
    );

    // the peak is 6 dB below full scale; 4:1 from -26 turns 20 dB over into 5
    near(
        with(&|p| {
            p.comp.enabled = true;
            p.comp.threshold_db = -26.0;
            p.comp.ratio = 4.0;
            p.comp.knee_db = 0.0;
        })
        .0,
        -15.0,
        0.5,
    );
    near(
        with(&|p| {
            p.limiter.enabled = true;
            p.limiter.ceiling_db = -12.0;
        })
        .0,
        -5.98,
        0.3,
    );
    near(
        with(&|p| {
            p.gate.enabled = true;
            p.gate.threshold_db = -3.0;
            p.gate.range_db = -30.0;
            p.gate.release_ms = 20.0;
        })
        .0,
        -30.0,
        0.1,
    );
    near(
        with(&|p| {
            p.gate.enabled = true;
            p.gate.threshold_db = -20.0;
        })
        .0,
        0.0,
        0.01,
    );
}

#[test]
fn a_jump_lands_on_audio_that_is_already_settled() {
    let (mut s, mem) = session(&[tone(300.0, 0.5)]);
    s.tracks[0].strip = busy();
    s.tracks[0].strip.gate.enabled = false;
    let whole = render(&s, &mem, 512);
    let tl = Timeline::new(&s);
    let mut memory = Memory::new();
    let mut out = vec![[0.0f32; 2]; 512];
    tl.render_with(&mem, &mut memory, 0, &mut out);
    tl.render_with(&mem, &mut memory, 30_000, &mut out);
    // a release still running at the jump may leave a trace: under a tenth of a decibel or so of this tone
    let worst = out
        .iter()
        .enumerate()
        .map(|(k, f)| (f[0] - whole[(30_000 + k) * 2]).abs())
        .fold(0f32, f32::max);
    let peak = whole.iter().fold(0f32, |a, v| a.max(v.abs()));
    assert!(worst < peak * 0.02, "{worst} of {peak}");
}

#[test]
fn live_playback_matches_the_export_and_reports_what_the_strips_do() {
    let (mut s, mem) = session(&[noise(6, 0.7), tone(500.0, 0.2)]);
    s.tracks[0].strip = busy();
    let want = render(&s, &mem, 512);
    let live = Live::new(s, mem);
    let mut got = Vec::new();
    let mut out = vec![[0.0f32; 2]; 480];
    for b in 0..LEN / 480 {
        live.render((b * 480) as u64, &mut out);
        got.extend(out.iter().flatten().copied());
    }
    assert!(got == want);
    let levels = live.take_levels();
    assert!(levels["t0:gr"] > 1.0, "{levels:?}");
    assert!(levels.contains_key("t0:gate") && !levels.contains_key("t1:gr"));
}

#[test]
fn strips_are_saved_checked_and_left_out_when_untouched() {
    let (mut s, _) = session(&[tone(100.0, 0.1)]);
    assert!(!to_text(&s).unwrap().contains("\"strip\""));
    s.tracks[0].strip = busy();
    assert_eq!(parse(&to_text(&s).unwrap()).unwrap(), s);
    for bad in [f64::NAN, 1000.0, -1000.0] {
        let mut b = s.clone();
        b.tracks[0].strip.eq.bands[2].gain_db = bad;
        assert!(validate(&b).unwrap_err().contains("EQ gain"));
        b = s.clone();
        b.tracks[0].strip.comp.ratio = bad;
        assert!(validate(&b).is_err());
    }
}

/// What a full strip costs, for choosing how much audio is run through it after a jump:
/// `cargo test --release -p audio-timeline --test strip strip_cost -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, not a check"]
fn strip_cost() {
    let signals: Vec<_> = (0..16).map(|k| noise(k + 1, 0.4)).collect();
    let (mut s, mem) = session(&signals);
    let time = |s: &Session, what: &str| {
        let t = std::time::Instant::now();
        std::hint::black_box(render(s, &mem, 480));
        println!(
            "{what}: {:.2} ms per track for each second of audio",
            t.elapsed().as_secs_f64() * 1000.0 / 16.0
        );
    };
    time(&s, "no strips");
    let no_limiter = {
        let mut p = busy();
        p.limiter.enabled = false;
        p
    };
    for (what, p) in [("all but the limiter", no_limiter), ("everything", busy())] {
        for t in s.tracks.iter_mut().take(16) {
            t.strip = p.clone();
        }
        time(&s, what);
    }
}

// ------------------------------------------------------------------------------------------------ effects on buses (M3: MIX-08, MIX-11)

/// One click at the start on the given sides, then silence.
fn click(sides: [f32; 2]) -> Vec<f32> {
    let mut x = vec![0.0; LEN * 2];
    x[..2].copy_from_slice(&sides);
    x
}

/// The first track goes only through a bus with this strip.
fn through_bus(x: Vec<f32>, strip: Strip) -> (Session, MemoryMedia) {
    let (mut s, mem) = session(&[x]);
    s.tracks.insert(1, track("fx", TrackKind::Bus));
    s.tracks[0].output = Some("fx".into());
    s.tracks[1].strip = strip;
    (s, mem)
}

fn echo(ping_pong: bool) -> Strip {
    let mut p = Strip::default();
    p.delay.enabled = true;
    p.delay.time_ms = 100.0;
    p.delay.feedback = 0.5;
    p.delay.ping_pong = ping_pong;
    p.delay.mix = 1.0;
    p
}

fn room(decay_secs: f64) -> Strip {
    let mut p = Strip::default();
    p.reverb.enabled = true;
    p.reverb.decay_secs = decay_secs;
    p.reverb.mix = 1.0;
    p
}

fn whole(s: &Session, mem: &MemoryMedia, block: usize) -> Vec<f32> {
    validate(s).unwrap();
    let t = Timeline::new(s);
    t.render_offline(mem, 0, t.sound_end(), block)
}

#[test]
fn a_delay_return_gives_the_repeats_alone_and_on_time() {
    let (s, mem) = through_bus(click([0.8, 0.8]), echo(false));
    let out = whole(&s, &mem, 512);
    let first = (RATE / 10) as usize;
    assert!(out[..first * 2].iter().all(|v| *v == 0.0), "no dry sound");
    assert!((out[first * 2] - 0.8).abs() < 1e-6, "{}", out[first * 2]);
    // each repeat holds half of the one before it
    let sum = |k: usize| -> f32 { (0..4000).map(|i| out[(first * k + i) * 2]).sum() };
    assert!((sum(2) / sum(1) - 0.5).abs() < 1e-3);
    assert!((sum(3) / sum(2) - 0.5).abs() < 1e-3);

    // from side to side, even for a sound that is only on the right
    let (s, mem) = through_bus(click([0.0, 0.8]), echo(true));
    let out = whole(&s, &mem, 512);
    let side =
        |k: usize, c: usize| -> f32 { (0..4000).map(|i| out[(first * k + i) * 2 + c].abs()).sum() };
    assert!(side(1, 0) > 0.1 && side(1, 1) == 0.0);
    assert!(side(2, 1) > 0.1 && side(2, 0) == 0.0);
    assert!(side(3, 0) > 0.05 && side(3, 1) == 0.0);
}

#[test]
fn a_reverb_return_decays_in_the_time_set_and_answers_on_both_sides() {
    for secs in [0.8, 2.0] {
        let mut p = room(secs);
        p.reverb.damping = 0.0;
        p.reverb.early = 0.0;
        let (s, mem) = through_bus(click([1.0, 0.0]), p);
        let out = whole(&s, &mem, 1024);
        assert_eq!(out[..2], [0.0, 0.0], "no dry sound");
        for c in 0..2 {
            // the energy still to come, falling from -5 to -35 dB, taken to 60 dB
            let mut left: Vec<f64> = out
                .iter()
                .skip(c)
                .step_by(2)
                .rev()
                .scan(0.0, |e, v| {
                    *e += (*v as f64).powi(2);
                    Some(*e)
                })
                .collect();
            left.reverse();
            let when = |db: f64| {
                let goal = left[0] * 10f64.powf(db / 10.0);
                left.iter().position(|e| *e <= goal).unwrap() as f64 / RATE as f64
            };
            let rt60 = (when(-35.0) - when(-5.0)) * 2.0;
            assert!((rt60 / secs - 1.0).abs() < 0.1, "{rt60} for {secs}");
        }
    }
    // how loud a full return is against what is sent to it
    let (s, mem) = through_bus(noise(4, 0.3), room(1.8));
    let (dry, m2) = session(&[noise(4, 0.3)]);
    let gain = level(&render(&s, &mem, 512), 0) - level(&render(&dry, &m2, 512), 0);
    println!("reverb return: {gain:.1} dB against its input");
    assert!((-15.0..3.0).contains(&gain), "{gain}");
}

#[test]
fn compression_blends_with_the_untouched_signal() {
    let with = |mix: f64| {
        let (mut s, mem) = session(&[noise(8, 0.8)]);
        s.tracks[0].strip.comp.enabled = true;
        s.tracks[0].strip.comp.threshold_db = -40.0;
        s.tracks[0].strip.comp.mix = mix;
        render(&s, &mem, 480)
    };
    let (dry, half, full) = (with(0.0), with(0.5), with(1.0));
    let (plain, mem) = session(&[noise(8, 0.8)]);
    assert!(dry == render(&plain, &mem, 480), "at 0 nothing is touched");
    assert!(level(&full, 0) < level(&dry, 0) - 6.0);
    for ((d, h), f) in dry.iter().zip(&half).zip(&full) {
        assert!((h - (d + f) / 2.0).abs() < 1e-6);
    }
}

#[test]
fn a_parallel_bus_adds_up_with_no_comb_even_when_it_looks_ahead() {
    let x = noise(9, 0.05);
    let (mut s, mem) = session(std::slice::from_ref(&x));
    s.tracks.insert(1, track("par", TrackKind::Bus));
    s.tracks[0].sends = vec![Send {
        target: "par".into(),
        gain_db: 0.0,
        pre_fader: false,
    }];
    s.tracks[1].strip.limiter.enabled = true;
    // too quiet for the limiter to work, so the bus holds the same sound: twice the track, sample for sample
    for (a, b) in render(&s, &mem, 512).iter().zip(&x) {
        assert!((a - 2.0 * b).abs() < 1e-6);
    }
}

#[test]
fn the_sound_goes_on_after_the_last_clip_only_while_there_is_some() {
    let (mut s, mem) = through_bus(noise(5, 0.8), Strip::default());
    assert_eq!(Timeline::new(&s).sound_end(), LEN as u64);
    for p in [echo(false), echo(true), room(0.5), room(3.0)] {
        s.tracks[1].strip = p;
        let t = Timeline::new(&s);
        let end = t.sound_end();
        assert!(end > LEN as u64 && t.end() == LEN as u64);
        let out = t.render_offline(&mem, 0, end + 4800, 1024);
        let peak = |from: usize, n: usize| {
            out[from * 2..(from + n) * 2]
                .iter()
                .fold(0f32, |a, v| a.max(v.abs()))
        };
        assert!(peak(LEN, 9600) > 0.01, "there is a tail");
        assert!(
            peak(end as usize, 4800) < 3e-5,
            "{}",
            peak(end as usize, 4800)
        );
    }
    // a return nothing is sent to adds nothing
    s.tracks[0].output = None;
    assert_eq!(Timeline::new(&s).sound_end(), LEN as u64);
}

#[test]
fn effects_sound_the_same_live_and_exported_in_blocks_of_any_size() {
    let mut p = echo(true);
    p.delay.mix = 0.4;
    p.reverb = room(1.0).reverb;
    p.reverb.mix = 0.6;
    p.comp.enabled = true;
    p.comp.mix = 0.5;
    let (s, mem) = through_bus(noise(7, 0.5), p);
    let want = whole(&s, &mem, 1024);
    assert!(want == whole(&s, &mem, 333));
    let live = Live::new(s, mem);
    let (_, end) = live.ends();
    let mut got = Vec::new();
    let mut out = vec![[0.0f32; 2]; 480];
    let mut at = 0;
    while at < end {
        let n = ((end - at) as usize).min(480);
        live.render(at, &mut out[..n]);
        got.extend(out[..n].iter().flatten().copied());
        at += n as u64;
    }
    assert!(got == want);
}

#[test]
fn switching_an_effect_while_it_plays_does_not_click() {
    let x = tone(110.0, 0.4);
    let steepest = |v: &[f32]| {
        v.chunks_exact(2)
            .zip(v.chunks_exact(2).skip(1))
            .map(|(a, b)| (a[0] - b[0]).abs())
            .fold(0f32, f32::max)
    };
    let natural = steepest(&x);
    let (s, mem) = session(&[x]);
    let live = Live::new(s, mem);
    let mut p = echo(false);
    p.delay.time_ms = 130.0;
    p.reverb = room(1.0).reverb;
    // the equaliser is there all along, so that the strip is
    let mut kept = Strip::default();
    kept.eq.enabled = true;
    let mut on = kept.clone();
    on.delay = p.delay;
    on.reverb = p.reverb;
    on.reverb.mix = 0.5;
    let mut got = Vec::new();
    let mut out = vec![[0.0f32; 2]; 480];
    for b in 0..80 {
        match b {
            0 => live.lock().session.tracks[0].strip = kept.clone(),
            10 => live.lock().session.tracks[0].strip = on.clone(),
            // back to a strip that does nothing at all
            60 => live.lock().session.tracks[0].strip = Strip::default(),
            _ => {}
        }
        live.render(b * 480, &mut out);
        got.extend(out.iter().flatten().copied());
    }
    // the tone starting up in the repeats and the early echoes is steeper than the tone alone, but there is no jump
    assert!(
        steepest(&got[9 * 960..]) < natural * 6.0,
        "{} of {natural}",
        steepest(&got[9 * 960..])
    );
    let last = &got[75 * 960..];
    assert!(last.iter().any(|v| v.abs() > 0.3));
}
