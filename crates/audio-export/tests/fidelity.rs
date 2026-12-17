//! Bit-depth fidelity. Audio that is already on the target bit depth's grid must come back out of the writer
//! unchanged, sample for sample: no gain error, no added noise. This is what lets a 24-bit or 16-bit source
//! pass through an export with processing off as an exact copy.

use audio_export::{write_flac, write_wav, FlacBits, WavFormat};
use audio_types::{AudioBuffer, AudioSpec, ChannelLayout};
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("vyom_fidelity_{}_{name}", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

/// Deterministic pseudo-random integers across the full range, including both extremes.
fn grid_buffer(bits: u32, channels: usize, frames: usize) -> AudioBuffer {
    let scale = (1i64 << (bits - 1)) as f64;
    let layout = ChannelLayout::from_channel_count(channels).unwrap();
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut samples = Vec::with_capacity(frames * channels);
    for i in 0..frames * channels {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let k = match i {
            0 => -(scale as i64),
            1 => scale as i64 - 1,
            2 => 0,
            3 => 1,
            4 => -1,
            _ => ((x >> 11) as i64 % (2 * scale as i64)) - scale as i64,
        };
        samples.push((k as f64 / scale) as f32);
    }
    AudioBuffer {
        spec: AudioSpec::new(48000, layout),
        samples,
    }
}

fn same(a: &[f32], b: &[f32], what: &str) {
    assert_eq!(a.len(), b.len(), "{what}: length");
    let bad = a.iter().zip(b).filter(|(x, y)| x != y).count();
    let worst = a
        .iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0f32, f32::max);
    assert_eq!(
        bad,
        0,
        "{what}: {bad} of {} samples differ (largest difference {worst:e})",
        a.len()
    );
}

#[test]
fn wav_16_and_24_bit_pass_on_grid_audio_through_exactly() {
    for (fmt, bits) in [(WavFormat::Pcm16, 16u32), (WavFormat::Pcm24, 24)] {
        for channels in [1usize, 2, 6] {
            let buf = grid_buffer(bits, channels, 20000);
            let path = scratch(&format!("wav{bits}_{channels}.wav"));
            write_wav(&path, &buf, fmt, true).unwrap();
            let (back, _) = audio_decode::decode_file(&path).unwrap();
            same(
                &buf.samples,
                &back.samples,
                &format!("WAV {bits}-bit, {channels} ch"),
            );
            let _ = std::fs::remove_file(path);
        }
    }
}

#[test]
fn flac_16_and_24_bit_pass_on_grid_audio_through_exactly() {
    for (fmt, bits) in [(FlacBits::B16, 16u32), (FlacBits::B24, 24)] {
        for channels in [1usize, 2, 6] {
            let buf = grid_buffer(bits, channels, 20000);
            let path = scratch(&format!("flac{bits}_{channels}.flac"));
            write_flac(&path, &buf, fmt, true).unwrap();
            let (back, _) = audio_decode::decode_file(&path).unwrap();
            same(
                &buf.samples,
                &back.samples,
                &format!("FLAC {bits}-bit, {channels} ch"),
            );
            let _ = std::fs::remove_file(path);
        }
    }
}

#[test]
fn float32_and_32_bit_integer_keep_every_sample() {
    // A float file is the samples themselves.
    let buf = grid_buffer(24, 2, 20000);
    let path = scratch("f32.wav");
    write_wav(&path, &buf, WavFormat::Float32, true).unwrap();
    let (back, _) = audio_decode::decode_file(&path).unwrap();
    same(&buf.samples, &back.samples, "float32 WAV");
    let _ = std::fs::remove_file(&path);
    // A 32-bit integer file holds the 24-bit audio exactly.
    let path = scratch("i32.wav");
    write_wav(&path, &buf, WavFormat::Pcm32, true).unwrap();
    let (back, _) = audio_decode::decode_file(&path).unwrap();
    same(&buf.samples, &back.samples, "32-bit integer WAV");
    let _ = std::fs::remove_file(path);
}

/// Audio that is not on the grid is dithered, which must not add a tone, DC or more than TPDF's noise.
#[test]
fn off_grid_audio_is_dithered_without_dc_or_gain_error() {
    let frames = 200_000;
    let samples: Vec<f32> = (0..frames)
        .map(|i| (0.4 * (2.0 * std::f64::consts::PI * 997.0 * i as f64 / 48000.0).sin()) as f32)
        .collect();
    let buf = AudioBuffer {
        spec: AudioSpec::new(48000, ChannelLayout::Mono),
        samples,
    };
    for (fmt, bits) in [(WavFormat::Pcm16, 16u32), (WavFormat::Pcm24, 24)] {
        let path = scratch(&format!("dither{bits}.wav"));
        write_wav(&path, &buf, fmt, true).unwrap();
        let (back, _) = audio_decode::decode_file(&path).unwrap();
        let n = buf.samples.len() as f64;
        let err: Vec<f64> = buf
            .samples
            .iter()
            .zip(&back.samples)
            .map(|(a, b)| (*b - *a) as f64)
            .collect();
        let mean = err.iter().sum::<f64>() / n;
        let rms = (err.iter().map(|e| e * e).sum::<f64>() / n).sqrt();
        let lsb = 1.0 / (1i64 << (bits - 1)) as f64;
        // TPDF of +-1 LSB (variance LSB^2/6) plus rounding (LSB^2/12) gives an error RMS of LSB / sqrt(4) = 0.5 LSB... bound generously.
        assert!(
            mean.abs() < 0.02 * lsb,
            "{bits}-bit: DC offset {mean:e} ({} LSB)",
            mean / lsb
        );
        assert!(
            rms < 1.0 * lsb,
            "{bits}-bit: error RMS {} LSB, TPDF should stay under 1",
            rms / lsb
        );
        assert!(
            rms > 0.2 * lsb,
            "{bits}-bit: no dither was applied (error RMS {} LSB)",
            rms / lsb
        );
        let _ = std::fs::remove_file(path);
    }
}
