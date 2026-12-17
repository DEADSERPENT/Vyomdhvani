//! The decoder must not change audio it did not have to. These tests write known signals, decode them and compare:
//! levels above 0 dBFS, DC, very small values, channel alignment and sample counts survive exactly; truncated files
//! never panic and never invent audio.

use audio_decode::{decode_file, inspect};
use audio_encode::{encode_wav, WavFormat};
use audio_export::{write_flac, FlacBits};
use audio_types::{AudioBuffer, AudioSpec, ChannelLayout};
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!(
        "vyom_decode_preserve_{}_{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&p);
    p
}

fn write_f32_wav(path: &PathBuf, channels: usize, rate: u32, samples: Vec<f32>) {
    let b = AudioBuffer {
        spec: AudioSpec {
            sample_rate: rate,
            channels,
            layout: ChannelLayout::from_channel_count(channels),
        },
        samples,
    };
    std::fs::write(path, encode_wav(&b, WavFormat::Float32, 0).unwrap()).unwrap();
}

#[test]
fn float_audio_is_returned_exactly_including_above_full_scale_dc_and_tiny_values() {
    let n = 4800;
    let mut s = Vec::with_capacity(n * 2);
    for i in 0..n {
        let t = i as f32 / 48000.0;
        s.push(3.0 * (2.0 * std::f32::consts::PI * 997.0 * t).sin()); // +9.5 dBFS: a float file may legitimately exceed full scale
        s.push(0.1 + 1e-30 * (i % 7) as f32); // DC offset, plus values far below the 24-bit floor
    }
    s[10] = 1e-40; // a denormal
    s[11] = -1e-40;
    s[12] = f32::MAX / 4.0; // very large but finite
    let p = scratch("exact.wav");
    write_f32_wav(&p, 2, 48000, s.clone());
    let (b, report) = decode_file(&p).unwrap();
    assert_eq!(b.spec.channels, 2);
    assert_eq!(
        b.samples, s,
        "every sample, including the denormals and the +9.5 dBFS peaks, comes back unchanged"
    );
    assert_eq!(
        report.sanitised_samples, 0,
        "valid audio is never 'sanitised'"
    );
    let mean = |x: &[f32]| x.iter().skip(1).step_by(2).map(|v| *v as f64).sum::<f64>() / n as f64;
    assert!(
        (mean(&b.samples) - mean(&s)).abs() < 1e-12,
        "DC offset preserved"
    );
    assert!(
        (mean(&b.samples) - 0.1).abs() < 3e-5,
        "and it is still the 0.1 that was written: {}",
        mean(&b.samples)
    );
    let _ = std::fs::remove_file(p);
}

#[test]
fn a_quiet_file_is_not_normalised() {
    let p = scratch("quiet.wav");
    let s: Vec<f32> = (0..9600).map(|i| 0.001 * (i as f32 * 0.1).sin()).collect();
    write_f32_wav(&p, 1, 44100, s.clone());
    let (b, _) = decode_file(&p).unwrap();
    assert_eq!(b.samples, s);
    assert!(
        b.samples.iter().fold(0.0f32, |m, v| m.max(v.abs())) <= 0.001 + 1e-9,
        "the decoder must not raise the level"
    );
    let _ = std::fs::remove_file(p);
}

#[test]
fn channels_keep_their_alignment_and_the_sample_count_is_exact() {
    for ch in [1usize, 2, 6, 8] {
        let frames = 5000;
        let mut s = vec![0.0f32; frames * ch];
        for c in 0..ch {
            s[(1000 + c * 100) * ch + c] = 1.0; // an impulse per channel at a different frame
        }
        let p = scratch(&format!("align{ch}.wav"));
        write_f32_wav(&p, ch, 48000, s);
        let info = inspect(&p).unwrap();
        assert_eq!(
            (info.channels, info.sample_rate, info.total_frames),
            (ch, 48000, Some(frames as u64)),
            "{ch} ch"
        );
        let (b, _) = decode_file(&p).unwrap();
        assert_eq!(b.frames(), frames, "{ch} ch sample count");
        for c in 0..ch {
            let at = b
                .samples
                .iter()
                .skip(c)
                .step_by(ch)
                .position(|v| *v == 1.0)
                .unwrap();
            assert_eq!(at, 1000 + c * 100, "{ch} ch: channel {c}'s impulse moved");
        }
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn a_truncated_wav_gives_the_audio_that_is_there_or_an_error_never_a_panic_or_extra_audio() {
    let frames = 20_000;
    let s: Vec<f32> = (0..frames * 2)
        .map(|i| ((i / 2) as f32 * 0.01).sin() * 0.5)
        .collect();
    let p = scratch("trunc.wav");
    write_f32_wav(&p, 2, 48000, s.clone());
    let whole = std::fs::read(&p).unwrap();
    for keep in [
        whole.len() * 9 / 10,
        whole.len() / 2,
        whole.len() / 2 + 3,
        100,
        70,
        44,
        12,
        0,
    ] {
        std::fs::write(&p, &whole[..keep]).unwrap();
        if let Ok((b, _)) = decode_file(&p) {
            assert!(
                b.frames() <= frames,
                "{keep} bytes kept: decoded {} frames from a file of {frames}",
                b.frames()
            );
            assert!(b.samples.iter().all(|v| v.is_finite()));
            let n = b.samples.len();
            assert_eq!(
                &b.samples[..n],
                &s[..n],
                "{keep} bytes kept: the audio that is returned is the real audio, not invented"
            );
        }
        let _ = inspect(&p); // must not panic either
    }
    let _ = std::fs::remove_file(p);
}

#[test]
fn a_truncated_flac_gives_the_audio_that_is_there_or_an_error() {
    let frames = 30_000;
    let s: Vec<f32> = (0..frames * 2)
        .map(|i| (((i / 2) as f32 * 0.02).sin() * 0.5 * 32768.0).round() / 32768.0)
        .collect();
    let b = AudioBuffer {
        spec: AudioSpec::new(44100, ChannelLayout::Stereo),
        samples: s.clone(),
    };
    let p = scratch("trunc.flac");
    write_flac(&p, &b, FlacBits::B16, true).unwrap();
    let whole = std::fs::read(&p).unwrap();
    for keep in [
        whole.len() * 3 / 4,
        whole.len() / 2,
        whole.len() / 4,
        200,
        42,
        8,
        0,
    ] {
        std::fs::write(&p, &whole[..keep]).unwrap();
        if let Ok((d, _)) = decode_file(&p) {
            assert!(
                d.frames() <= frames,
                "{keep} bytes kept: {} frames",
                d.frames()
            );
            let n = d.samples.len();
            let same = d
                .samples
                .iter()
                .zip(&s[..n])
                .filter(|(a, b)| a == b)
                .count();
            assert!(
                same as f64 >= n as f64 * 0.99,
                "{keep} bytes kept: only {same} of {n} samples match the original"
            );
        }
    }
    let _ = std::fs::remove_file(p);
}
