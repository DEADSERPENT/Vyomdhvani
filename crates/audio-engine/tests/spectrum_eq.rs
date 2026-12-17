//! The live spectrum, measured from a running engine: what the EQ display shows is what the engine
//! produced. A tone is played through the real decoder, ring buffer and render core; the EQ is changed;
//! the output spectrum must move by the gain that was set, and the source spectrum must not.

use audio_dsp::spectrum::{band_centres, BANDS};
use audio_dsp::{BandKind, EqBand};
use audio_engine::{Engine, EqSettings, GraphParams, SinkKind};
use audio_export::{write_wav, WavFormat};
use audio_types::{AudioBuffer, AudioSpec, ChannelLayout};
use std::f64::consts::PI;
use std::path::PathBuf;
use std::time::Duration;

const RATE: u32 = 48000;

fn tone_file(freq: f64, amp: f64, secs: f64) -> PathBuf {
    let n = (secs * RATE as f64) as usize;
    let samples: Vec<f32> = (0..n)
        .flat_map(|i| {
            let v = (amp * (2.0 * PI * freq * i as f64 / RATE as f64).sin()) as f32;
            [v, v]
        })
        .collect();
    let mut p = std::env::temp_dir();
    p.push(format!("vyom_spec_{}_{freq}.wav", std::process::id()));
    write_wav(
        &p,
        &AudioBuffer {
            spec: AudioSpec::new(RATE, ChannelLayout::Stereo),
            samples,
        },
        WavFormat::Float32,
        true,
    )
    .unwrap();
    p
}

fn pump(e: &mut Engine, frames: usize) {
    let mut block = vec![0.0f32; 480 * 2];
    let mut done = 0;
    while done < frames {
        e.render_manual(&mut block).unwrap();
        done += 480;
        std::thread::sleep(Duration::from_micros(500));
    }
}

fn level_at(spec: &[f32], hz: f64) -> f32 {
    let c = band_centres(RATE);
    let i = (0..BANDS)
        .min_by(|a, b| {
            ((c[*a] as f64 / hz).ln().abs())
                .partial_cmp(&((c[*b] as f64 / hz).ln().abs()))
                .unwrap()
        })
        .unwrap();
    // the strongest of the neighbouring bands, so a tone between two centres is still found
    spec[i.saturating_sub(1)..(i + 2).min(BANDS)]
        .iter()
        .cloned()
        .fold(f32::MIN, f32::max)
}

#[test]
fn the_live_spectrum_shows_what_the_eq_does() {
    let path = tone_file(1000.0, 0.25, 6.0);
    let mut e = Engine::new(SinkKind::Manual { sample_rate: RATE });
    e.set_volume(1.0);
    e.set_params(GraphParams {
        limiter_enabled: false,
        ..Default::default()
    })
    .unwrap();
    e.load(&path).unwrap();
    e.play().unwrap();

    pump(&mut e, RATE as usize); // flat
    let (pre0, post0, rate) = e.spectra().unwrap();
    assert_eq!(rate, RATE);
    let flat_pre = level_at(&pre0, 1000.0);
    let flat_post = level_at(&post0, 1000.0);
    // a 0.25 sine is -12 dB; stereo-to-mono mean of identical channels keeps the level
    assert!(
        (flat_pre + 12.04).abs() < 1.2,
        "source reads {flat_pre} dB, expected about -12"
    );
    assert!(
        (flat_post - flat_pre).abs() < 0.3,
        "flat EQ must not change the output spectrum: {flat_post} vs {flat_pre}"
    );

    for gain in [6.0f64, -9.0] {
        let eq = EqSettings::from_bands(&[EqBand {
            kind: BandKind::Peaking,
            freq: 1000.0,
            gain_db: gain,
            q: 1.0,
        }]);
        e.set_params(GraphParams {
            eq,
            limiter_enabled: false,
            ..Default::default()
        })
        .unwrap();
        pump(&mut e, RATE as usize * 3 / 4); // let the new filter settle and the 85 ms window fill with it
        let (pre, post, _) = e.spectra().unwrap();
        let moved = level_at(&post, 1000.0) - level_at(&post0, 1000.0);
        assert!(
            (moved as f64 - gain).abs() < 1.0,
            "a {gain} dB band moved the output by {moved} dB"
        );
        assert!(
            (level_at(&pre, 1000.0) - flat_pre).abs() < 0.3,
            "the source spectrum must not change with the EQ"
        );
    }

    // Solo: only what a band acts on is heard. A 100 Hz band-pass removes the 1 kHz tone.
    let solo = EqSettings::from_bands(&[EqBand {
        kind: BandKind::BandPass,
        freq: 100.0,
        gain_db: 0.0,
        q: 4.0,
    }]);
    e.set_params(GraphParams {
        eq: solo,
        limiter_enabled: false,
        ..Default::default()
    })
    .unwrap();
    pump(&mut e, RATE as usize * 3 / 4);
    let (_, post, _) = e.spectra().unwrap();
    assert!(
        level_at(&flat_post_vec(&post0), 1000.0) - level_at(&post, 1000.0) > 20.0,
        "soloing 100 Hz should remove a 1 kHz tone"
    );
    let _ = std::fs::remove_file(path);
}

fn flat_post_vec(v: &[f32]) -> Vec<f32> {
    v.to_vec()
}
