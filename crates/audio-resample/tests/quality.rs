//! Measured quality of the sample-rate converter, the thing that decides how good an export at a different
//! rate sounds. Every figure is from rendering a pure tone through the real resampler and projecting the
//! result onto sine and cosine at the frequency of interest, so the numbers are not estimates.
//!
//! `cargo test -p audio-resample --test quality -- --nocapture` prints the full table.

use audio_resample::resample_buffer;
use audio_types::{AudioBuffer, AudioSpec, ChannelLayout};
use std::f64::consts::PI;

const AMP: f64 = 0.5;

fn tone(rate: u32, hz: f64, secs: f64) -> AudioBuffer {
    let n = (rate as f64 * secs) as usize;
    let samples = (0..n)
        .map(|i| (AMP * (2.0 * PI * hz * i as f64 / rate as f64).sin()) as f32)
        .collect();
    AudioBuffer {
        spec: AudioSpec {
            sample_rate: rate,
            channels: 1,
            layout: Some(ChannelLayout::Mono),
        },
        samples,
    }
}

/// Amplitude and phase-free power of `x` at `hz`, by projection (exact for a steady tone, ignores everything else).
fn amplitude_at(x: &[f32], rate: u32, hz: f64) -> f64 {
    let (mut c, mut s) = (0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate() {
        let w = 2.0 * PI * hz * i as f64 / rate as f64;
        c += *v as f64 * w.cos();
        s += *v as f64 * w.sin();
    }
    2.0 * c.hypot(s) / x.len() as f64
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

/// The steady middle of a conversion, away from the filter's start-up and tail.
fn middle(b: &AudioBuffer) -> &[f32] {
    let n = b.samples.len();
    &b.samples[n / 4..n - n / 4]
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// (gain in dB at the tone, distortion plus noise below the tone in dB relative to it)
fn passband(in_rate: u32, out_rate: u32, hz: f64) -> (f64, f64) {
    let out = resample_buffer(&tone(in_rate, hz, 2.0), out_rate).unwrap();
    let m = middle(&out);
    let a = amplitude_at(m, out_rate, hz);
    // Remove the fitted tone; what is left is distortion, aliases and noise.
    let (mut c, mut s) = (0.0f64, 0.0f64);
    for (i, v) in m.iter().enumerate() {
        let w = 2.0 * PI * hz * i as f64 / out_rate as f64;
        c += *v as f64 * w.cos();
        s += *v as f64 * w.sin();
    }
    let (c, s) = (2.0 * c / m.len() as f64, 2.0 * s / m.len() as f64);
    let resid: Vec<f32> = m
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let w = 2.0 * PI * hz * i as f64 / out_rate as f64;
            (*v as f64 - (c * w.cos() + s * w.sin())) as f32
        })
        .collect();
    (
        db(a / AMP),
        db(rms(&resid) / (a / std::f64::consts::SQRT_2)),
    )
}

/// Level (dB relative to the input tone) of the alias a tone above the output's Nyquist leaves behind.
fn alias_level(in_rate: u32, out_rate: u32, hz: f64) -> f64 {
    let out = resample_buffer(&tone(in_rate, hz, 2.0), out_rate).unwrap();
    let alias = out_rate as f64 - hz;
    db(amplitude_at(middle(&out), out_rate, alias) / AMP)
}

/// Level of the spectral image of a tone that a rate increase must remove.
fn image_level(in_rate: u32, out_rate: u32, hz: f64) -> f64 {
    let out = resample_buffer(&tone(in_rate, hz, 2.0), out_rate).unwrap();
    let image = in_rate as f64 - hz;
    db(amplitude_at(middle(&out), out_rate, image) / AMP)
}

const CONVERSIONS: &[(u32, u32)] = &[
    (44100, 48000),
    (48000, 44100),
    (44100, 96000),
    (96000, 44100),
    (48000, 96000),
    (96000, 48000),
    (44100, 88200),
    (44100, 192000),
    (192000, 48000),
    (192000, 44100),
    (48000, 192000),
];

#[test]
fn print_the_quality_table() {
    println!("\nconversion        tone      gain dB   THD+N dB");
    for &(i, o) in CONVERSIONS {
        let top = (i.min(o) as f64 / 2.0 * 0.95).min(21000.0);
        for hz in [100.0, 1000.0, 10000.0, 15000.0, 18000.0, 20000.0, 21000.0] {
            if hz > top {
                continue;
            }
            let (g, n) = passband(i, o, hz);
            println!("{i:>6} -> {o:>6}  {hz:>7.0}   {g:+7.3}   {n:7.1}");
        }
    }
    println!("\nrejection (dB relative to the tone; lower is better)");
    for &(i, o) in &[(48000u32, 44100u32), (96000, 44100), (96000, 48000)] {
        let hz = o as f64 / 2.0 + (i as f64 / 2.0 - o as f64 / 2.0).min(1500.0);
        println!(
            "alias   {i:>6} -> {o:>6}  tone {hz:>7.0}: {:7.1}",
            alias_level(i, o, hz)
        );
    }
    for &(i, o) in &[(44100u32, 96000u32), (44100, 88200), (44100, 192000)] {
        println!(
            "image   {i:>6} -> {o:>6}  tone  19000: {:7.1}",
            image_level(i, o, 19000.0)
        );
    }
}

/// The standard this converter has to meet for a maximum-quality export.
#[test]
fn meets_the_export_quality_bar() {
    // Flat across the whole audible band, and clean.
    for &(i, o) in CONVERSIONS {
        for hz in [
            20.0, 100.0, 1000.0, 5000.0, 10000.0, 15000.0, 18000.0, 20000.0,
        ] {
            if hz > i.min(o) as f64 / 2.0 * 0.95 {
                continue;
            }
            let (g, n) = passband(i, o, hz);
            assert!(
                g.abs() < 0.01,
                "{i}->{o} at {hz} Hz: gain {g:+.3} dB, must be within 0.01 dB"
            );
            assert!(
                n < -110.0,
                "{i}->{o} at {hz} Hz: distortion plus noise {n:.1} dB, must be below -110 dB"
            );
        }
    }
    // What is above the output's Nyquist must not fold back into the audible band.
    for &(i, o) in &[
        (48000u32, 44100u32),
        (96000, 44100),
        (96000, 48000),
        (192000, 48000),
        (192000, 44100),
    ] {
        let hz = o as f64 / 2.0 + (i as f64 / 2.0 - o as f64 / 2.0).min(1500.0);
        let a = alias_level(i, o, hz);
        assert!(
            a < -100.0,
            "{i}->{o}: a {hz} Hz tone aliases at {a:.1} dB, must be below -100 dB"
        );
    }
    // Rate increases must not leave images of the content above the old Nyquist.
    for &(i, o) in &[(44100u32, 96000u32), (44100, 88200), (44100, 192000)] {
        let a = image_level(i, o, 19000.0);
        assert!(
            a < -100.0,
            "{i}->{o}: the image of a 19 kHz tone is at {a:.1} dB, must be below -100 dB"
        );
    }
}
