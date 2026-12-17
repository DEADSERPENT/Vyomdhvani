//! Validation of the sample-rate converter beyond tone measurements: the length rule, headroom above 0 dBFS, very
//! short and very long inputs, unusual channel counts, channel alignment, DC and determinism.
//!
//! LENGTH RULE: the output has exactly `round(input_frames x out_rate / in_rate)` frames. The filter's own delay is
//! removed from the front (the output is time-aligned with the input) and its tail is flushed at the end, then trimmed
//! to that length. `round` is `f64::round` (halves away from zero). An empty input gives an empty output.

use audio_resample::resample_buffer;
use audio_types::{AudioBuffer, AudioSpec};
use std::f64::consts::PI;

fn buffer(
    rate: u32,
    channels: usize,
    frames: usize,
    f: impl Fn(usize, usize) -> f32,
) -> AudioBuffer {
    let mut samples = Vec::with_capacity(frames * channels);
    for i in 0..frames {
        for c in 0..channels {
            samples.push(f(i, c));
        }
    }
    AudioBuffer {
        spec: AudioSpec {
            sample_rate: rate,
            channels,
            layout: None,
        },
        samples,
    }
}

fn channel(b: &AudioBuffer, c: usize) -> Vec<f32> {
    b.samples
        .iter()
        .skip(c)
        .step_by(b.spec.channels)
        .copied()
        .collect()
}

/// Amplitude of a tone at `hz` by projection.
fn amp(x: &[f32], rate: u32, hz: f64) -> f64 {
    let (mut c, mut s) = (0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate() {
        let w = 2.0 * PI * hz * i as f64 / rate as f64;
        c += *v as f64 * w.cos();
        s += *v as f64 * w.sin();
    }
    2.0 * c.hypot(s) / x.len() as f64
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-15).log10()
}

const PAIRS: &[(u32, u32)] = &[
    (44100, 48000),
    (48000, 44100),
    (48000, 96000),
    (96000, 44100),
    (192000, 48000),
    (192000, 44100),
    (44100, 192000),
    (22050, 48000),
    (8000, 48000),
];

#[test]
fn the_output_length_is_exactly_the_documented_rule_for_every_length_and_ratio() {
    for &(i, o) in PAIRS {
        for n in [
            0usize, 1, 2, 3, 5, 7, 10, 63, 100, 255, 1023, 1024, 1025, 4410, 10_001, 44_100,
        ] {
            let out = resample_buffer(&buffer(i, 1, n, |k, _| (k as f32 * 0.01).sin() * 0.5), o)
                .unwrap_or_else(|e| panic!("{i}->{o}, {n} frames: {e}"));
            let want = (n as f64 * o as f64 / i as f64).round() as usize;
            assert_eq!(
                out.samples.len(),
                want,
                "{i}->{o}: {n} frames must give round({n} x {o}/{i}) = {want}"
            );
            assert_eq!(out.spec.sample_rate, o);
            assert!(
                out.samples.iter().all(|v| v.is_finite()),
                "{i}->{o}, {n} frames: non-finite output"
            );
        }
    }
}

#[test]
fn levels_above_full_scale_survive_unclipped_and_unscaled() {
    for &(i, o) in &[
        (44100u32, 48000u32),
        (96000, 44100),
        (48000, 192000),
        (192000, 48000),
    ] {
        for peak in [1.0f64, 2.0, 4.0] {
            let x = buffer(i, 1, i as usize * 2, |k, _| {
                (peak * (2.0 * PI * 1000.0 * k as f64 / i as f64).sin()) as f32
            });
            let y = resample_buffer(&x, o).unwrap();
            let mid = &y.samples[y.samples.len() / 4..y.samples.len() * 3 / 4];
            let a = amp(mid, o, 1000.0);
            assert!(
                (db(a / peak)).abs() < 0.01,
                "{i}->{o}, peak {peak}: tone amplitude {a} ({:+.4} dB)",
                db(a / peak)
            );
            let top = mid.iter().fold(0.0f32, |m, s| m.max(s.abs())) as f64;
            assert!(top > peak * 0.99 && top < peak * 1.02, "{i}->{o}: peak {top} for an input peak of {peak}: nothing is clipped, nothing is normalised");
        }
    }
}

#[test]
fn dc_passes_unchanged_and_without_ripple() {
    for &(i, o) in &[(44100u32, 48000u32), (192000, 48000), (48000, 96000)] {
        let y = resample_buffer(&buffer(i, 1, i as usize, |_, _| 0.25), o).unwrap();
        let mid = &y.samples[y.samples.len() / 4..y.samples.len() * 3 / 4];
        let (lo, hi) = mid
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), s| (l.min(*s), h.max(*s)));
        assert!(
            (lo - 0.25).abs() < 1e-5 && (hi - 0.25).abs() < 1e-5,
            "{i}->{o}: DC drifts between {lo} and {hi}"
        );
    }
}

/// Ten minutes of audio takes minutes to convert in a debug build, so the full test is run explicitly in release:
/// `cargo test --release -p audio-resample --test validation -- --ignored`. A 40 second version runs everywhere.
#[test]
#[ignore = "ten minutes of audio: run in release with --ignored"]
fn a_ten_minute_conversion_keeps_its_length_and_stays_phase_continuous() {
    long_conversion(600);
}

#[test]
fn a_forty_second_conversion_keeps_its_length_and_stays_phase_continuous() {
    long_conversion(40);
}

fn long_conversion(secs: usize) {
    // Any clock drift or dropped or repeated frame would bend a pure tone's phase over the length of the file.
    let (i, o) = (44100u32, 48000u32);
    let n = i as usize * secs;
    let x = buffer(i, 1, n, |k, _| {
        (0.5 * (2.0 * PI * 1000.0 * k as f64 / i as f64).sin()) as f32
    });
    let y = resample_buffer(&x, o).unwrap();
    assert_eq!(
        y.samples.len(),
        (n as f64 * o as f64 / i as f64).round() as usize
    );
    // Fit a steady sinusoid to ten seconds near the start, then measure how well that same sinusoid predicts every
    // later minute. A converter whose clock drifts, or that drops or repeats frames, bends the phase and the error grows.
    let fit_from = o as usize;
    let fit_to = fit_from + 10 * o as usize;
    let phase = |k: usize| 2.0 * PI * 1000.0 * k as f64 / o as f64;
    let (mut c, mut s) = (0.0f64, 0.0f64);
    for k in fit_from..fit_to {
        let v = y.samples[k] as f64;
        c += v * phase(k).cos();
        s += v * phase(k).sin();
    }
    let n_fit = (fit_to - fit_from) as f64;
    let (c, s) = (2.0 * c / n_fit, 2.0 * s / n_fit);
    let block = (secs / 10).clamp(2, 60) * o as usize;
    let mut worst = f64::MIN;
    let mut first = None;
    let mut last = 0.0;
    for start in (fit_from..y.samples.len() - block).step_by(block) {
        // rotate a phasor instead of calling sin and cos for every sample; re-seeded exactly at the start of each block
        let (dc, ds) = (
            (2.0 * PI * 1000.0 / o as f64).cos(),
            (2.0 * PI * 1000.0 / o as f64).sin(),
        );
        let (mut pc, mut ps) = (phase(start).cos(), phase(start).sin());
        let mut r = 0.0f64;
        for k in start..start + block {
            r += (y.samples[k] as f64 - (c * pc + s * ps)).powi(2);
            let (nc, ns) = (pc * dc - ps * ds, ps * dc + pc * ds);
            pc = nc;
            ps = ns;
        }
        let rel = db((r / block as f64).sqrt() / (0.5 / 2f64.sqrt()));
        first.get_or_insert(rel);
        last = rel;
        worst = worst.max(rel);
    }
    println!("residual of the extrapolated fit: first minute {:.1} dB, last minute {:.1} dB, worst {:.1} dB", first.unwrap_or(0.0), last, worst);
    assert!(
        worst < -100.0,
        "{secs} s of 1 kHz: worst residual {worst:.1} dB, so the clock drifted or frames were lost"
    );
    assert!(
        last < first.unwrap_or(0.0) + 6.0,
        "the error grows along the file: {:.1} dB at the start, {last:.1} dB at the end",
        first.unwrap_or(0.0)
    );
    assert!((c.hypot(s) - 0.5).abs() < 1e-4, "amplitude {}", c.hypot(s));
}

#[test]
fn every_channel_count_keeps_each_channel_to_itself() {
    // channel k carries its own tone; nothing may leak into a neighbour
    for ch in [1usize, 2, 3, 5, 6, 8, 13] {
        let freqs: Vec<f64> = (0..ch).map(|k| 500.0 + 1300.0 * k as f64).collect();
        let x = buffer(44100, ch, 44100, |i, c| {
            (0.5 * (2.0 * PI * freqs[c] * i as f64 / 44100.0).sin()) as f32
        });
        let y = resample_buffer(&x, 48000).unwrap();
        assert_eq!(y.spec.channels, ch);
        for c in 0..ch {
            let part = channel(&y, c);
            let mid = &part[part.len() / 4..part.len() * 3 / 4];
            assert!(
                db(amp(mid, 48000, freqs[c]) / 0.5).abs() < 0.02,
                "{ch} ch: channel {c} lost its own tone"
            );
            for other in (0..ch).filter(|o| *o != c) {
                let leak = db(amp(mid, 48000, freqs[other]) / 0.5);
                assert!(
                    leak < -120.0,
                    "{ch} ch: channel {other}'s tone appears in channel {c} at {leak:.1} dB"
                );
            }
        }
    }
}

#[test]
fn channels_stay_aligned_in_time_with_each_other_and_with_the_input() {
    for &(i, o) in &[
        (44100u32, 48000u32),
        (48000, 44100),
        (96000, 48000),
        (44100, 96000),
    ] {
        let at = 20_000usize;
        let x = buffer(i, 6, 40_000, |k, _| if k == at { 1.0 } else { 0.0 });
        let y = resample_buffer(&x, o).unwrap();
        let peaks: Vec<usize> = (0..6)
            .map(|c| {
                channel(&y, c)
                    .iter()
                    .enumerate()
                    .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
                    .unwrap()
                    .0
            })
            .collect();
        assert!(
            peaks.windows(2).all(|w| w[0] == w[1]),
            "{i}->{o}: channels peak at different frames {peaks:?}"
        );
        let expected = at as f64 * o as f64 / i as f64;
        assert!(
            (peaks[0] as f64 - expected).abs() <= 1.0,
            "{i}->{o}: an impulse at {at} should land at {expected:.1}, landed at {}",
            peaks[0]
        );
    }
}

#[test]
fn conversion_is_deterministic() {
    let x = buffer(44100, 2, 30_000, |i, c| {
        ((i * 7 + c * 3) as f32 * 0.013).sin() * 0.6
    });
    let (a, b) = (
        resample_buffer(&x, 48000).unwrap(),
        resample_buffer(&x, 48000).unwrap(),
    );
    assert_eq!(a.samples, b.samples);
}
