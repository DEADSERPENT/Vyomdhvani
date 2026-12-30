//! Every effect of the rack, measured: does it do what its name and its numbers say (M4).

use audio_dsp::rack::{latency, make, Frame, Response};
use audio_dsp::spectrum::fft;
use session_model::rack::{kind_of, Insert, KINDS};
use std::f64::consts::TAU;
use std::sync::Arc;

const RATE: u32 = 48_000;
const R: f64 = RATE as f64;

fn run_with(
    x: &Insert,
    input: &[Frame],
    key: Option<&[Frame]>,
    file: Option<Response>,
    block: usize,
) -> Vec<Frame> {
    let v = x.numbers();
    let mut fx = make(&x.kind, RATE, &v, file).unwrap();
    let late = latency(&x.kind, RATE, &v);
    // in time again: the effect is given that much more, and its start is left out
    let mut buf = input.to_vec();
    buf.resize(input.len() + late, [0.0; 2]);
    let key = key.map(|k| {
        let mut k = k.to_vec();
        k.resize(buf.len(), [0.0; 2]);
        k
    });
    for (i, part) in buf.chunks_mut(block).enumerate() {
        let k = key.as_ref().map(|k| &k[i * block..i * block + part.len()]);
        fx.process(part, k);
    }
    buf.split_off(late)
}

fn run(x: Insert, input: &[Frame]) -> Vec<Frame> {
    run_with(&x, input, None, None, 512)
}

fn fx(kind: &str) -> Insert {
    Insert::new("e-1", kind)
}

fn tone(hz: f64, db: f64, secs: f64) -> Vec<Frame> {
    let a = 10f64.powf(db / 20.0);
    (0..(secs * R) as usize)
        .map(|i| [(a * (TAU * hz * i as f64 / R).sin()) as f32; 2])
        .collect()
}

fn noise(db: f64, secs: f64, seed: u64) -> Vec<Frame> {
    let a = 10f64.powf(db / 20.0);
    let mut s = seed | 1;
    let mut next = move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        ((s >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) * a
    };
    (0..(secs * R) as usize)
        .map(|_| [next() as f32, next() as f32])
        .collect()
}

fn add(a: &[Frame], b: &[Frame]) -> Vec<Frame> {
    a.iter()
        .zip(b)
        .map(|(a, b)| [a[0] + b[0], a[1] + b[1]])
        .collect()
}

/// Level of one frequency on one side over a stretch, dB: a windowed look at exactly that frequency.
fn level_of(x: &[Frame], side: usize, hz: f64, from: f64, to: f64) -> f64 {
    let part = &x[(from * R) as usize..(to * R) as usize];
    let n = part.len() as f64;
    let (mut a, mut b, mut w) = (0.0, 0.0, 0.0);
    for (i, f) in part.iter().enumerate() {
        let win = 0.5 - 0.5 * (TAU * i as f64 / n).cos();
        let p = TAU * hz * i as f64 / R;
        a += f[side] as f64 * win * p.cos();
        b += f[side] as f64 * win * p.sin();
        w += win;
    }
    20.0 * (2.0 * a.hypot(b) / w).max(1e-12).log10()
}

fn at(x: &[Frame], hz: f64) -> f64 {
    let end = x.len() as f64 / R;
    level_of(x, 0, hz, end * 0.5, end * 0.95)
}

fn rms(x: &[Frame], from: f64, to: f64) -> f64 {
    let p = &x[(from * R) as usize..(to * R) as usize];
    10.0 * (p.iter().map(|f| (f[0] as f64).powi(2)).sum::<f64>() / p.len() as f64)
        .max(1e-24)
        .log10()
}

fn peak(x: &[Frame]) -> f64 {
    20.0 * x
        .iter()
        .flatten()
        .fold(0.0f64, |m, v| m.max(v.abs() as f64))
        .max(1e-12)
        .log10()
}

/// How far `a` is from `b`, against `b`, dB.
fn off(a: &[Frame], b: &[Frame]) -> f64 {
    let (mut e, mut s) = (1e-30, 1e-30);
    for (a, b) in a.iter().zip(b) {
        e += (a[0] as f64 - b[0] as f64).powi(2);
        s += (b[0] as f64).powi(2);
    }
    10.0 * (e / s).log10()
}

/// The loudest frequency, much finer than a bin.
fn loudest(x: &[Frame], from: f64) -> f64 {
    let n = 32_768;
    let s = (from * R) as usize;
    let mut re: Vec<f64> = (0..n)
        .map(|i| x[s + i][0] as f64 * (0.5 - 0.5 * (TAU * i as f64 / n as f64).cos()))
        .collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    let m = |k: usize| (re[k].hypot(im[k]) + 1e-15).ln();
    let k = (2..n / 2 - 1)
        .max_by(|a, b| m(*a).total_cmp(&m(*b)))
        .unwrap();
    let (a, b, c) = (m(k - 1), m(k), m(k + 1));
    (k as f64 + 0.5 * (a - c) / (a - 2.0 * b + c)) * R / n as f64
}

fn cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

#[track_caller]
fn near(what: &str, got: f64, want: f64, by: f64) {
    println!("{what}: {got:.2} for {want:.2}");
    assert!(
        (got - want).abs() <= by,
        "{what}: {got} for {want}, allowed {by}"
    );
}

// ---------------------------------------------------------------------------------------------- all of them

/// Something like music: a chord, a beat and some hiss.
fn busy(secs: f64) -> Vec<Frame> {
    let mut x = add(
        &add(&tone(110.0, -14.0, secs), &tone(659.3, -18.0, secs)),
        &noise(-40.0, secs, 7),
    );
    for (i, f) in x.iter_mut().enumerate() {
        let t = i % 12_000;
        let hit = (-(t as f64) / 900.0).exp() * (TAU * 180.0 * t as f64 / R).sin() * 0.5;
        f[0] += hit as f32;
        f[1] += hit as f32 * 0.7;
    }
    x
}

fn room() -> Response {
    let mut r = noise(-6.0, 0.8, 99);
    r.iter_mut()
        .enumerate()
        .for_each(|(i, f)| *f = f.map(|v| v * (-(i as f32) / 6000.0).exp()));
    Arc::new(r)
}

#[test]
fn every_effect_sounds_the_same_in_blocks_of_any_size() {
    let (input, key) = (busy(1.0), busy(1.0));
    for k in KINDS {
        let x = Insert::new("e-1", k.id);
        let file = k.file.then(room);
        let a = run_with(&x, &input, k.keyed.then_some(&key), file.clone(), 48_000);
        for block in [64, 480, 977] {
            let b = run_with(&x, &input, k.keyed.then_some(&key), file.clone(), block);
            assert!(a == b, "{} differs in blocks of {block}", k.id);
        }
    }
}

#[test]
fn no_setting_of_any_effect_blows_up_or_leaves_noise_behind() {
    let mut input = busy(0.7);
    input.resize((R * 1.0) as usize, [0.0; 2]);
    for k in KINDS {
        // every setting at each of its ends, one at a time and all together
        let ends = |low: bool| {
            k.settings.iter().fold(fx(k.id), |x, s| {
                x.with(s.id, if low { s.min } else { s.max })
            })
        };
        let mut all = vec![ends(true), ends(false)];
        for s in k.settings {
            all.push(fx(k.id).with(s.id, s.min));
            all.push(fx(k.id).with(s.id, s.max));
        }
        for x in all {
            session_model::rack::check(std::slice::from_ref(&x)).unwrap();
            let y = run_with(&x, &input, None, k.file.then(room), 512);
            assert!(
                y.iter().flatten().all(|v| v.is_finite()),
                "{}: {:?}",
                k.id,
                x.values
            );
            assert!(
                peak(&y) < 62.0,
                "{} reaches {:.0} dB with {:?}",
                k.id,
                peak(&y),
                x.values
            );
        }
    }
}

/// Settings that move by hand or by a lane must not click or go wrong, and silence must stay silence.
#[test]
fn moving_every_setting_at_once_is_safe_and_silence_stays_silent() {
    let input = busy(1.0);
    for k in KINDS {
        let mut v = fx(k.id).numbers();
        let mut f = make(k.id, RATE, &v, k.file.then(room)).unwrap();
        for (n, part) in input.clone().chunks_mut(8).enumerate() {
            for (s, v) in k.settings.iter().zip(&mut v).filter(|(s, _)| s.moves) {
                let t = 0.5 - 0.5 * (n as f64 / 400.0).cos();
                *v = if s.log {
                    s.min * (s.max / s.min).powf(t)
                } else {
                    s.min + (s.max - s.min) * t
                };
            }
            f.set(&v);
            f.process(part, None);
            assert!(
                part.iter()
                    .flatten()
                    .all(|v| v.is_finite() && v.abs() < 1500.0),
                "{}",
                k.id
            );
        }
        // the vocoder has a voice of its own, but says nothing when nothing is said
        let y = run_with(
            &fx(k.id),
            &vec![[0.0; 2]; 48_000],
            None,
            k.file.then(room),
            512,
        );
        assert!(
            peak(&y) < -150.0,
            "{} makes {:.0} dB out of nothing",
            k.id,
            peak(&y)
        );
    }
}

/// With nothing asked of them these give back what they got, on the same frame.
#[test]
fn effects_at_rest_change_nothing() {
    let x = busy(2.0);
    for (e, limit) in [
        (fx("graphicEq"), -120.0),
        (fx("dynamicEq"), -120.0),
        (fx("linearEq"), -100.0),
        (fx("sidesEq"), -120.0),
        (
            fx("dynamics")
                .with("threshold", 0.0)
                .with("knee", 0.0)
                .with("ahead", 5.0),
            -120.0,
        ),
        (fx("transient"), -120.0),
        (fx("maximizer").with("ceiling", 0.0), -120.0),
        // the very top of the hiss is what filtering costs
        (fx("clipper").with("ceiling", 0.0), -45.0),
        (fx("vibrato").with("depth", 0.0), -100.0),
        (fx("tremolo").with("depth", 0.0), -120.0),
        (fx("exciter").with("amount", 0.0), -120.0),
        (fx("pitch"), -100.0),
        (fx("harmonizer").with("l1", 0.0).with("l2", 0.0), -100.0),
        (fx("denoise").with("amount", 0.0), -100.0),
        (fx("declip").with("level", 0.0), -120.0),
        (fx("freqShift").with("mix", 0.0), -120.0),
    ] {
        let y = run(e.clone(), &x);
        // the ends are left out: what works in long frames has no neighbours there
        let r = 12_000..x.len() - 12_000;
        let d = off(&y[r.clone()], &x[r]);
        println!("{}: {d:.0} dB", e.kind);
        assert!(d < limit, "{}: {d:.1} dB of change", e.kind);
    }
}

// ---------------------------------------------------------------------------------------------- EQ and filters

#[test]
fn the_graphic_eq_passes_through_its_sliders() {
    let mut e = fx("graphicEq");
    let want = [6.0, 6.0, -4.0, 0.0, 9.0, -9.0, 3.0, 3.0, -6.0, 4.0];
    for (i, g) in want.iter().enumerate() {
        e = e.with(&format!("b{}", i + 1), *g);
    }
    for (i, g) in want.iter().enumerate() {
        let hz = 31.25 * 2f64.powi(i as i32);
        near(
            &format!("{hz} Hz"),
            at(&run(e.clone(), &tone(hz, -20.0, 2.0)), hz) + 20.0,
            *g,
            0.8,
        );
    }
}

#[test]
fn the_dynamic_eq_moves_only_when_its_band_is_loud() {
    let e = fx("dynamicEq")
        .with("f3", 3000.0)
        .with("t3", -30.0)
        .with("r3", -9.0);
    near(
        "loud",
        at(&run(e.clone(), &tone(3000.0, -10.0, 2.0)), 3000.0),
        -19.0,
        0.3,
    );
    near(
        "quiet",
        at(&run(e.clone(), &tone(3000.0, -36.0, 2.0)), 3000.0),
        -36.0,
        0.1,
    );
    near(
        "loud elsewhere",
        at(
            &run(e, &add(&tone(200.0, -10.0, 2.0), &tone(3000.0, -40.0, 2.0))),
            3000.0,
        ),
        -40.0,
        0.5,
    );
}

#[test]
fn the_linear_phase_eq_has_its_curve_and_no_phase() {
    let e = fx("linearEq")
        .with("f3", 1000.0)
        .with("g3", 9.0)
        .with("q3", 2.0)
        .with("cut", 100.0);
    near(
        "peak",
        at(&run(e.clone(), &tone(1000.0, -20.0, 3.0)), 1000.0),
        -11.0,
        0.1,
    );
    near(
        "cut",
        at(&run(e.clone(), &tone(50.0, -20.0, 3.0)), 50.0),
        -44.6,
        1.0,
    );
    // an impulse comes out the same forwards and backwards around its own place
    let mut x = vec![[0.0f32; 2]; 48_000];
    x[24_000] = [1.0; 2];
    let y = run(e, &x);
    let worst = (1..4000)
        .map(|i| (y[24_000 - i][0] - y[24_000 + i][0]).abs())
        .fold(0.0, f32::max);
    assert!(worst < 1e-5, "not symmetric: {worst}");
}

#[test]
fn the_two_sided_eq_keeps_its_sides_apart() {
    let mono = tone(1000.0, -20.0, 1.0);
    let side: Vec<Frame> = mono.iter().map(|f| [f[0], -f[1]]).collect();
    let ms = fx("sidesEq").with("ag2", 6.0).with("bg2", -6.0);
    near("mid", at(&run(ms.clone(), &mono), 1000.0), -14.0, 0.05);
    near("side", at(&run(ms.clone(), &side), 1000.0), -26.0, 0.05);
    let y = run(ms.with("mode", 1.0), &mono);
    near("left", level_of(&y, 0, 1000.0, 0.5, 0.9), -14.0, 0.05);
    near("right", level_of(&y, 1, 1000.0, 0.5, 0.9), -26.0, 0.05);
}

#[test]
fn the_filter_has_its_shapes_slopes_and_resonance() {
    let f = |kind: f64, slope: f64, hz: f64| {
        at(
            &run(
                fx("filter").with("type", kind).with("slope", slope),
                &tone(hz, 0.0, 1.0),
            ),
            hz,
        )
    };
    for slope in [0.0, 1.0] {
        near("low-pass corner", f(0.0, slope, 1000.0), -3.0, 0.1);
        near("high-pass corner", f(1.0, slope, 1000.0), -3.0, 0.1);
        let fall = 24.0 * (slope + 1.0);
        near(
            "low-pass, two octaves up",
            f(0.0, slope, 4000.0),
            -fall,
            1.5,
        );
        near(
            "high-pass, two octaves down",
            f(1.0, slope, 250.0),
            -fall,
            1.5,
        );
        near("band-pass middle", f(2.0, slope, 1000.0), 0.0, 0.05);
        assert!(
            f(3.0, slope, 1000.0) < -60.0,
            "the notch lets its frequency through"
        );
        near("notch, far off", f(3.0, slope, 60.0), 0.0, 0.2);
    }
    let ring = at(
        &run(fx("filter").with("res", 1.0), &tone(1000.0, -40.0, 1.0)),
        1000.0,
    ) + 40.0;
    near("resonance", ring, 30.0, 1.0);
}

#[test]
fn the_comb_rings_at_its_note_and_the_formants_speak() {
    let e = fx("comb")
        .with("freq", 220.0)
        .with("feedback", 0.95)
        .with("damping", 0.0)
        .with("mix", 1.0);
    let y = run(e, &noise(-20.0, 3.0, 5));
    let (on, between) = (
        level_of(&y, 0, 220.0, 0.5, 2.9),
        level_of(&y, 0, 330.0, 0.5, 2.9),
    );
    println!("comb {on:.1} and {between:.1} dB");
    assert!(on > between + 12.0);
    // each vowel puts its first resonance over the others' place
    for (v, hz) in [(0.0, 650.0), (2.0, 290.0)] {
        let l = |f: f64| {
            at(
                &run(fx("formant").with("vowel", v), &tone(f, -20.0, 1.0)),
                f,
            )
        };
        assert!(l(hz) > l(hz * 2.6) + 9.0, "vowel {v}");
    }
}

// ---------------------------------------------------------------------------------------------- dynamics

fn steady(e: Insert, db: f64) -> f64 {
    // a square wave has one level however it is measured
    let a = 10f32.powf(db as f32 / 20.0);
    let x: Vec<Frame> = (0..144_000)
        .map(|i| [if i / 60 % 2 == 0 { a } else { -a }; 2])
        .collect();
    rms(&run(e, &x), 2.0, 2.9)
}

#[test]
fn the_four_ways_of_the_dynamics_follow_their_ratio() {
    let e = |mode: f64| {
        fx("dynamics")
            .with("mode", mode)
            .with("threshold", -30.0)
            .with("ratio", 3.0)
            .with("knee", 0.0)
    };
    near("compress", steady(e(0.0), -12.0), -24.0, 0.1);
    near("compress, under", steady(e(0.0), -36.0), -36.0, 0.05);
    near("expand down", steady(e(1.0), -36.0), -48.0, 0.1);
    near("expand down, over", steady(e(1.0), -20.0), -20.0, 0.05);
    near("compress up", steady(e(2.0), -48.0), -36.0, 0.1);
    near("compress up, over", steady(e(2.0), -20.0), -20.0, 0.05);
    near("expand up", steady(e(3.0), -26.0), -18.0, 0.1);
    near(
        "range holds",
        steady(e(1.0).with("range", 6.0), -45.0),
        -51.0,
        0.1,
    );
}

#[test]
fn link_look_ahead_and_the_key_filter_do_what_they_say() {
    // a loud left and a quiet right
    let x: Vec<Frame> = tone(500.0, -6.0, 2.0)
        .iter()
        .map(|f| [f[0], f[1] * 0.1])
        .collect();
    let e = fx("dynamics")
        .with("threshold", -30.0)
        .with("ratio", 4.0)
        .with("knee", 0.0);
    let right = |link: f64| level_of(&run(e.clone().with("link", link), &x), 1, 500.0, 1.0, 1.9);
    near("linked", right(1.0), -26.0 - 18.0, 0.5);
    near("apart", right(0.0), -26.0 - 3.0, 0.5);

    // a sudden start: with look-ahead the gain is down before it comes
    let mut hit = vec![[0.0f32; 2]; 24_000];
    hit.extend(tone(1000.0, 0.0, 0.5));
    let e = fx("dynamics")
        .with("threshold", -20.0)
        .with("ratio", 20.0)
        .with("range", 60.0)
        .with("attack", 1.0);
    let first = |ahead: f64| peak(&run(e.clone().with("ahead", ahead), &hit)[24_000..24_200]);
    let (without, with) = (first(0.0), first(10.0));
    println!("first peak {without:.1} dB, with look-ahead {with:.1} dB");
    assert!(with < without - 10.0);

    // bass keyed out of the detector
    let e = fx("dynamics").with("threshold", -30.0).with("ratio", 4.0);
    let bass = tone(60.0, -6.0, 2.0);
    let (all, cut) = (
        at(&run(e.clone(), &bass), 60.0),
        at(&run(e.with("keyLow", 1000.0), &bass), 60.0),
    );
    println!("bass {all:.1} dB, not heard by the key {cut:.1} dB");
    assert!(cut > -6.2 && all < -20.0);
    // and another channel can be the key
    let quiet = vec![[0.0f32; 2]; bass.len()];
    let e = fx("dynamics").with("threshold", -30.0).with("ratio", 4.0);
    near(
        "keyed by silence",
        at(&run_with(&e, &bass, Some(&quiet), None, 512), 60.0),
        -6.0,
        0.05,
    );
}

#[test]
fn the_multiband_is_flat_at_rest_and_turns_down_one_band() {
    let rest = (1..=4).fold(fx("multiband"), |e, b| e.with(&format!("t{b}"), 0.0));
    for hz in [50.0, 120.0, 300.0, 800.0, 2000.0, 5000.0, 12_000.0] {
        near(
            &format!("{hz} Hz at rest"),
            at(&run(rest.clone(), &tone(hz, -20.0, 1.5)), hz),
            -20.0,
            0.1,
        );
    }
    let e = rest.with("t1", -40.0).with("r1", 4.0);
    let y = run(e, &add(&tone(50.0, -16.0, 2.0), &tone(2000.0, -16.0, 2.0)));
    // a little of 50 Hz is let through by the band above, whatever this one does
    near("low band", at(&y, 50.0), -33.0, 1.5);
    near("the rest", at(&y, 2000.0), -16.0, 0.1);
}

#[test]
fn the_de_esser_takes_the_s_and_leaves_the_voice() {
    let e = fx("deEsser").with("range", 10.0);
    let y = run(e, &add(&tone(300.0, -12.0, 2.0), &tone(8000.0, -15.0, 2.0)));
    near("voice", at(&y, 300.0), -12.0, 0.1);
    near("s", at(&y, 8000.0), -23.4, 0.8);
}

#[test]
fn the_transient_designer_shapes_hits_and_tails() {
    let x: Vec<Frame> = (0..96_000)
        .map(|i| {
            let t = (i % 24_000) as f64;
            [(0.2 * (-t / 5000.0).exp() * (TAU * 400.0 * t / R).sin()) as f32; 2]
        })
        .collect();
    let part = |y: &[Frame], a: f64, b: f64| rms(y, 1.0 + a, 1.0 + b);
    let (hit, tail) = (part(&x, 0.0, 0.008), part(&x, 0.2, 0.3));
    let y = run(fx("transient").with("attack", 12.0), &x);
    println!(
        "attack: hit {:+.1}, tail {:+.1} dB",
        part(&y, 0.0, 0.008) - hit,
        part(&y, 0.2, 0.3) - tail
    );
    assert!(part(&y, 0.0, 0.008) - hit > 4.0 && (part(&y, 0.2, 0.3) - tail).abs() < 1.5);
    let y = run(fx("transient").with("sustain", -18.0), &x);
    println!(
        "sustain: hit {:+.1}, tail {:+.1} dB",
        part(&y, 0.0, 0.008) - hit,
        part(&y, 0.2, 0.3) - tail
    );
    assert!((part(&y, 0.0, 0.008) - hit).abs() < 1.5 && part(&y, 0.2, 0.3) - tail < -8.0);
}

#[test]
fn clipper_and_maximizer_stay_under_their_ceiling() {
    for soft in [0.0, 0.5, 1.0] {
        let y = run(
            fx("clipper")
                .with("drive", 12.0)
                .with("ceiling", -3.0)
                .with("soft", soft),
            &busy(1.0),
        );
        assert!(peak(&y) <= -2.999, "clipper at {:.3} dB", peak(&y));
    }
    let x = tone(5000.0, -12.0, 1.0);
    let d = off(&run(fx("clipper"), &x)[4800..40_000], &x[4800..40_000]);
    println!("clipper on a quiet tone: {d:.0} dB");
    assert!(d < -70.0);
    // four times the rate: a hard-clipped high tone leaves next to nothing where it does not belong
    let hz = 7000.0;
    let y = run(
        fx("clipper").with("drive", 12.0).with("ceiling", -6.0),
        &tone(hz, -3.0, 1.0),
    );
    let false_tone = at(&y, R - 5.0 * hz);
    println!("false tone {false_tone:.0} dB");
    assert!(false_tone < -60.0);
    let x = busy(2.0);
    let y = run(fx("maximizer").with("gain", 12.0).with("ceiling", -1.0), &x);
    println!(
        "maximizer: peak {:.2} dB, {:+.1} dB louder",
        peak(&y),
        rms(&y, 0.5, 1.5) - rms(&x, 0.5, 1.5)
    );
    assert!(peak(&y) <= -1.0 && rms(&y, 0.5, 1.5) - rms(&x, 0.5, 1.5) > 6.0);
}

#[test]
fn automatic_gain_brings_quiet_and_loud_to_one_level() {
    let e = fx("autoGain").with("target", -20.0).with("speed", 0.3);
    for db in [-30.0, -20.0, -12.0] {
        near(&format!("from {db}"), steady(e.clone(), db), -20.0, 0.2);
    }
    near("a pause is left alone", steady(e, -60.0), -60.0, 0.1);
}

// ---------------------------------------------------------------------------------------------- reverb and delay

fn impulse(secs: f64) -> Vec<Frame> {
    let mut x = vec![[0.0f32; 2]; (secs * R) as usize];
    x[0] = [1.0; 2];
    x
}

/// Seconds for the sound to fall by 60 dB, from its fall between -5 and -35 dB (as rooms are measured, ISO 3382).
fn rt60(y: &[Frame]) -> f64 {
    // in the octave around 1 kHz, as rooms are given
    let y = &run(fx("filter").with("type", 2.0).with("slope", 1.0), y);
    let mut left: f64 = y.iter().map(|f| (f[0] as f64).powi(2)).sum();
    let all = left;
    let (mut a, mut b) = (0, 0);
    for (i, f) in y.iter().enumerate() {
        left -= (f[0] as f64).powi(2);
        let db = 10.0 * (left.max(1e-30) / all).log10();
        if a == 0 && db < -5.0 {
            a = i;
        }
        if b == 0 && db < -35.0 {
            b = i;
        }
    }
    2.0 * (b - a) as f64 / R
}

#[test]
fn the_three_spaces_die_away_in_the_time_set() {
    for kind in 0..3 {
        for secs in [0.8, 2.0, 4.0] {
            let e = fx("space")
                .with("type", kind as f64)
                .with("decay", secs)
                .with("damping", 0.0)
                .with("lowCut", 20.0)
                .with("mix", 1.0)
                .with("predelay", 0.0);
            let y = run(e, &impulse(secs * 1.5));
            near(
                &format!("space {kind}, {secs} s"),
                rt60(&y),
                secs,
                secs * 0.12,
            );
        }
    }
}

#[test]
fn the_convolution_is_the_sum_it_stands_for() {
    // against the sum worked out the long way, over the join of its small and big parts
    let mut ir: Vec<Frame> = noise(0.0, 0.3, 3);
    ir.iter_mut()
        .enumerate()
        .for_each(|(i, f)| *f = f.map(|v| v * (-(i as f32) / 5000.0).exp()));
    let power = |c: usize| ir.iter().map(|f| (f[c] as f64).powi(2)).sum::<f64>();
    let g = 1.0 / power(0).max(power(1)).sqrt();
    let x = noise(-20.0, 0.6, 4);
    let y = run_with(
        &fx("convolution").with("mix", 1.0),
        &x,
        None,
        Some(Arc::new(ir.clone())),
        512,
    );
    let mut worst = 0.0f64;
    for i in (0..x.len()).step_by(371) {
        for c in 0..2 {
            let want: f64 = (0..ir.len().min(i + 1))
                .map(|k| x[i - k][c] as f64 * ir[k][c] as f64)
                .sum::<f64>()
                * g;
            worst = worst.max((want - y[i][c] as f64).abs());
        }
    }
    println!("worst difference {worst:.1e}");
    assert!(worst < 1e-6);
    // with no file it passes the sound on
    let y = run(fx("convolution").with("mix", 1.0), &x);
    assert!(off(&y, &x) < -140.0);
}

#[test]
fn echoes_land_on_their_times() {
    let e = fx("multitap").with("mix", 1.0);
    let y = run(e, &impulse(1.0));
    for (ms, level, pan) in [
        (125.0, 0.8, -0.6),
        (250.0, 0.6, 0.6),
        (375.0, 0.45, -0.3),
        (500.0, 0.3, 0.3),
    ] {
        let i = (ms * 48.0) as usize;
        let a = (pan + 1.0) * std::f64::consts::FRAC_PI_4;
        near(
            &format!("{ms} ms left"),
            y[i][0] as f64,
            level * a.cos() * 2f64.sqrt(),
            1e-3,
        );
        near(
            &format!("{ms} ms right"),
            y[i][1] as f64,
            level * a.sin() * 2f64.sqrt(),
            1e-3,
        );
    }
    let e = fx("tapeDelay")
        .with("time", 110.0)
        .with("drift", 0.0)
        .with("mix", 1.0)
        .with("feedback", 0.5);
    let y = run(e, &impulse(1.0));
    for n in 1..4 {
        let c = n * 5280;
        let i = (c - 1000..c + 1000)
            .max_by(|a, b| y[*a][0].abs().total_cmp(&y[*b][0].abs()))
            .unwrap();
        assert!(i.abs_diff(c) < 12 * n, "echo {n} at {i}, due at {c}");
    }
    // at full feedback it goes on for ever and never runs away
    let y = run(
        fx("tapeDelay").with("feedback", 1.0).with("mix", 1.0),
        &busy(4.0),
    );
    assert!(peak(&y) < 6.0, "{}", peak(&y));
}

// ---------------------------------------------------------------------------------------------- modulation and distortion

#[test]
fn vibrato_and_tremolo_sway_as_far_as_they_are_set() {
    let y = run(
        fx("vibrato").with("rate", 2.0).with("depth", 50.0),
        &tone(1000.0, -10.0, 3.0),
    );
    // the pitch from one upward crossing to the next
    let mut last = 0.0;
    let mut most = 0.0f64;
    for i in 24_000..120_000 {
        let (a, b) = (y[i - 1][0] as f64, y[i][0] as f64);
        if a < 0.0 && b >= 0.0 {
            let t = i as f64 - b / (b - a);
            if last > 0.0 {
                most = most.max(cents(R / (t - last), 1000.0));
            }
            last = t;
        }
    }
    near("vibrato, cents", most, 50.0, 3.0);
    let y = run(
        fx("tremolo").with("depth", 0.75).with("rate", 2.0),
        &tone(1000.0, 0.0, 2.0),
    );
    let around = |t: f64| level_of(&y, 0, 1000.0, t - 0.01, t + 0.01);
    near("tremolo, loudest", around(1.0), 0.0, 0.2);
    near("tremolo, quietest", around(1.25), -12.04, 0.3);
}

#[test]
fn ring_and_shift_move_frequencies_where_they_should() {
    let x = tone(1000.0, -10.0, 2.0);
    let y = run(fx("ringMod").with("freq", 300.0).with("mix", 1.0), &x);
    near("ring, below", at(&y, 700.0), -16.0, 0.1);
    near("ring, above", at(&y, 1300.0), -16.0, 0.1);
    assert!(at(&y, 1000.0) < -80.0);
    for shift in [150.0, -150.0] {
        let y = run(fx("freqShift").with("shift", shift), &x);
        near("shifted", at(&y, 1000.0 + shift), -10.0, 0.1);
        let other = at(&y, 1000.0 - shift);
        println!("its mirror {other:.0} dB");
        assert!(other < -50.0);
    }
}

#[test]
fn the_vocoder_says_what_it_hears() {
    // words that are only high, then only low
    let mut x = tone(2500.0, -10.0, 1.0);
    x.extend(tone(300.0, -10.0, 1.0));
    let y = run(fx("vocoder").with("note", 100.0), &x);
    let high = level_of(&y, 0, 2500.0, 0.3, 0.9) - level_of(&y, 0, 300.0, 0.3, 0.9);
    let low = level_of(&y, 0, 300.0, 1.3, 1.9) - level_of(&y, 0, 2500.0, 1.3, 1.9);
    println!("high words {high:.0} dB, low words {low:.0} dB");
    assert!(high > 15.0 && low > 15.0);
}

#[test]
fn drives_add_harmonics_and_the_waveshaper_draws_its_curve() {
    let x = tone(500.0, -12.0, 1.0);
    for kind in [0.0, 1.0] {
        let y = run(fx("drive").with("type", kind).with("drive", 24.0), &x);
        println!(
            "type {kind}: 2nd {:.0} dB, 3rd {:.0} dB",
            at(&y, 1000.0),
            at(&y, 1500.0)
        );
        assert!(at(&y, 1500.0) > -40.0 && at(&y, 1000.0) > -45.0);
        let dc = y[24_000..].iter().map(|f| f[0] as f64).sum::<f64>() / 24_000.0;
        assert!(dc.abs() < 1e-3, "offset {dc}");
    }
    // a straight curve is a wire
    let e = fx("drive")
        .with("type", 2.0)
        .with("drive", 0.0)
        .with("output", 0.0)
        .with("tone", 20_000.0);
    near(
        "a straight curve",
        at(&run(e.clone(), &x), 500.0),
        -12.0,
        0.05,
    );
    assert!(at(&run(e.clone(), &x), 1500.0) < -90.0);
    // flat from half way up: the top of a full tone is cut there
    let y = run(e.with("c3", 0.5).with("c4", 0.5), &tone(100.0, 0.0, 1.0));
    near("a flat top", peak(&y[24_000..]), -6.0, 0.8);
}

#[test]
fn the_crusher_and_the_exciter() {
    let y = run(
        fx("crusher").with("bits", 3.0).with("rate", 48_000.0),
        &busy(0.5),
    );
    assert!(
        y.iter().flatten().all(|v| (v * 4.0).fract() == 0.0),
        "not on eight steps"
    );
    let y = run(fx("crusher").with("rate", 6000.0), &busy(0.5));
    assert!(
        y.chunks_exact(8)
            .filter(|c| c.windows(2).filter(|w| w[0] != w[1]).count() > 1)
            .count()
            == 0
    );
    let x = tone(4500.0, -12.0, 1.0);
    let y = run(fx("exciter").with("freq", 3000.0).with("amount", 1.0), &x);
    println!(
        "exciter: 9 kHz {:.0} dB, 13.5 kHz {:.0} dB",
        at(&y, 9000.0),
        at(&y, 13_500.0)
    );
    assert!(at(&x, 9000.0) < -100.0 && at(&y, 9000.0) > -45.0 && at(&y, 13_500.0) > -50.0);
    // nothing new under its frequency
    let low = tone(150.0, -12.0, 1.0);
    assert!(off(&run(fx("exciter").with("amount", 1.0), &low), &low) < -35.0);
}

// ---------------------------------------------------------------------------------------------- pitch

#[test]
fn pitch_lands_on_the_note_and_time_stays() {
    for hz in [82.4, 440.0, 1760.0] {
        for by in [-12.0, -5.0, 0.5, 7.0, 12.0] {
            let y = run(fx("pitch").with("shift", by), &tone(hz, -12.0, 2.0));
            let want = hz * 2f64.powf(by / 12.0);
            let c = cents(loudest(&y, 0.6), want);
            let l = level_of(&y, 0, want, 0.6, 1.6);
            println!("{hz} Hz by {by}: {c:+.2} cents, {l:.2} dB");
            assert!(c.abs() < 3.0, "{hz} by {by}: {c} cents off");
            assert!((l + 12.0).abs() < 1.0, "{hz} by {by}: {l} dB");
        }
    }
    // a tone that starts in the middle starts there still
    let mut x = vec![[0.0f32; 2]; 48_000];
    x.extend(tone(440.0, -12.0, 1.0));
    let y = run(fx("pitch").with("shift", 5.0), &x);
    near("starts with", rms(&y, 1.05, 1.2), -15.0, 1.0);
    assert!(rms(&y, 0.5, 0.9) < -90.0);
}

#[test]
fn harmonies_and_octaves_come_beside_the_original() {
    let x = tone(440.0, -20.0, 2.0);
    let y = run(fx("harmonizer").with("p1", 0.0).with("p2", 0.0), &x);
    near("original", at(&y, 440.0), -20.0, 0.3);
    near("third", at(&y, 440.0 * 2f64.powf(4.0 / 12.0)), -24.4, 1.0);
    near("fifth", at(&y, 440.0 * 2f64.powf(7.0 / 12.0)), -24.4, 1.0);
    let y = run(
        fx("octaver")
            .with("down1", 1.0)
            .with("down2", 0.5)
            .with("up", 0.5)
            .with("dry", 0.0),
        &x,
    );
    near("octave down", at(&y, 220.0), -20.0, 1.0);
    near("two down", at(&y, 110.0), -26.0, 1.0);
    near("octave up", at(&y, 880.0), -26.0, 1.0);
    assert!(at(&y, 440.0) < -60.0);
}

#[test]
fn grains_keep_the_level_and_take_the_pitch() {
    let x = noise(-20.0, 4.0, 8);
    let y = run(
        fx("granular")
            .with("mix", 1.0)
            .with("scatter", 1.0)
            .with("spread", 0.0)
            .with("size", 60.0),
        &x,
    );
    near("level", rms(&y, 1.0, 3.9), rms(&x, 1.0, 3.9), 2.0);
    let e = fx("granular")
        .with("mix", 1.0)
        .with("pitch", 12.0)
        .with("scatter", 0.0)
        .with("size", 200.0)
        .with("spread", 0.0);
    near(
        "pitch",
        cents(loudest(&run(e, &tone(500.0, -12.0, 2.0)), 0.8), 1000.0),
        0.0,
        25.0,
    );
}

// ---------------------------------------------------------------------------------------------- repair

#[test]
fn noise_goes_and_the_sound_stays() {
    // music with rests in it over a steady hiss
    let clean: Vec<Frame> = tone(440.0, -14.0, 6.0)
        .iter()
        .enumerate()
        .map(|(i, f)| if i / 24_000 % 2 == 0 { *f } else { [0.0; 2] })
        .collect();
    let x = add(&clean, &noise(-45.0, 6.0, 11));
    let y = run(fx("denoise").with("amount", 24.0), &x);
    let (was, is) = (rms(&x, 5.6, 5.9), rms(&y, 5.6, 5.9));
    println!("hiss {was:.1} to {is:.1} dB");
    assert!(is < was - 18.0);
    near("the tone", level_of(&y, 0, 440.0, 5.1, 5.4), -14.0, 0.3);
}

#[test]
fn clicks_and_crackle_are_mended_and_drums_are_not() {
    let x = busy(4.0);
    let mut hurt = x.clone();
    for (n, i) in (5000..x.len() - 5000).step_by(7919).enumerate() {
        for (k, f) in hurt[i..i + 12].iter_mut().enumerate() {
            f[0] += if (n + k / 4) % 2 == 0 { 0.6 } else { -0.5 };
        }
    }
    let y = run(fx("declick"), &hurt);
    let (before, after) = (off(&hurt, &x), off(&y, &x));
    println!(
        "clicks {before:.0} to {after:.0} dB; without any {:.0} dB",
        off(&run(fx("declick"), &x), &x)
    );
    assert!(after < before - 18.0);
    assert!(
        off(&run(fx("declick"), &x), &x) < -45.0,
        "it hurts what is whole"
    );

    let mut hurt = x.clone();
    let r = noise(0.0, 4.0, 77);
    for (f, r) in hurt.iter_mut().zip(&r) {
        if r[0].abs() > 0.995 {
            f[0] += r[1] * 0.08;
        }
    }
    let y = run(fx("decrackle").with("amount", 0.7), &hurt);
    let (before, after) = (off(&hurt, &x), off(&y, &x));
    println!("crackle {before:.0} to {after:.0} dB");
    assert!(after < before - 5.0);
}

#[test]
fn clipped_peaks_are_rebuilt() {
    let x: Vec<Frame> = add(
        &add(&tone(220.0, -8.0, 2.0), &tone(700.0, -14.0, 2.0)),
        &tone(1900.0, -22.0, 2.0),
    );
    let top = 10f32.powf(-6.0 / 20.0);
    let cut: Vec<Frame> = x.iter().map(|f| f.map(|v| v.clamp(-top, top))).collect();
    let y = run(fx("declip").with("level", -6.0), &cut);
    let (before, after) = (off(&cut, &x), off(&y, &x));
    println!(
        "clipping {before:.0} to {after:.0} dB, peak {:.1} for {:.1} dB",
        peak(&y),
        peak(&x)
    );
    assert!(after < before - 8.0);
}

// ---------------------------------------------------------------------------------------------- cost

/// Run with `--ignored --nocapture`: how much of one core each effect takes.
#[test]
#[ignore]
fn what_each_effect_costs() {
    let x = busy(4.0);
    for k in KINDS {
        let e = fx(k.id);
        let t = std::time::Instant::now();
        let long: Response = Arc::new(noise(-10.0, 4.0, 1));
        run_with(&e, &x, None, k.file.then_some(long), 512);
        println!(
            "{:>12} {:5.2} %",
            kind_of(k.id).unwrap().id,
            t.elapsed().as_secs_f64() / 4.0 * 100.0
        );
    }
}
