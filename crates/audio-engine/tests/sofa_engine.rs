//! A SOFA HRTF chosen while playing reaches the live engine and the offline render. Own test
//! process: the HRTF selection is global. Uses `Test Audio/SOFA/` (git-ignored); skips without it
//! unless `VYOM_REQUIRE_TEST_AUDIO=1`.

use audio_engine::{select_default_hrtf, select_sofa, Engine, GraphParams, SinkKind, SpatialMode};
use audio_export::{render_offline, write_wav, WavFormat};
use audio_graph::GraphConfig;
use audio_types::ChannelLayout;
use std::time::Duration;

const RATE: u32 = 48000;

fn pump(e: &mut Engine, frames: usize) -> Vec<f32> {
    let mut out = Vec::new();
    let mut block = vec![0.0f32; 480 * 2];
    while out.len() < frames * 2 {
        e.render_manual(&mut block).unwrap();
        out.extend_from_slice(&block);
        std::thread::sleep(Duration::from_micros(500));
    }
    out
}

fn energy_diff(a: &[f32], b: &[f32]) -> f64 {
    let n = a.len().min(b.len());
    (0..n).map(|i| ((a[i] - b[i]) as f64).powi(2)).sum::<f64>() / n.max(1) as f64
}

#[test]
fn a_sofa_choice_reaches_live_playback_and_export() {
    let required = |v: &str| std::env::var_os(v).is_some_and(|x| x == "1");
    if !audio_engine::hrtf_availability().available {
        assert!(
            !required("VYOM_REQUIRE_SDK"),
            "Steam Audio SDK required but missing"
        );
        return;
    }
    let sofa = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../Test Audio/SOFA/mit_kemar_normal_pinna.sofa");
    let Ok(bytes) = std::fs::read(&sofa) else {
        assert!(!required("VYOM_REQUIRE_TEST_AUDIO"), "{sofa:?} missing");
        return;
    };

    let src = audio_diagnostics::pink_noise(RATE, 3.0, 0.3, 2);
    let mut path = std::env::temp_dir();
    path.push(format!("vyom_sofa_engine_{}.wav", std::process::id()));
    write_wav(&path, &src, WavFormat::Float32, false).unwrap();

    let mode = SpatialMode::VirtualSurround(Default::default());
    select_default_hrtf();
    let offline_default =
        render_offline(&src, GraphConfig::new(mode), ChannelLayout::Stereo).unwrap();

    let mut e = Engine::new(SinkKind::Manual { sample_rate: RATE });
    e.set_volume(1.0);
    e.set_params(GraphParams {
        limiter_enabled: false,
        ..Default::default()
    })
    .unwrap();
    e.load(&path).unwrap();
    e.set_mode(mode).unwrap();
    e.play().unwrap();
    pump(&mut e, 12_000);

    // Choose the SOFA file while playing: the live renderer is swapped without stopping.
    let info = select_sofa(bytes).unwrap();
    assert_eq!(info.measurements, 710);
    e.refresh_hrtf().unwrap();
    let live = pump(&mut e, 24_000);
    assert!(live.iter().all(|v| v.is_finite()) && live.iter().any(|v| v.abs() > 0.01));
    let s = e.status().unwrap();
    assert_eq!(s.underruns, 0, "swapping the HRTF must not underrun");

    // Export uses the same selection, and the result differs from the generic HRTF.
    let offline_sofa = render_offline(&src, GraphConfig::new(mode), ChannelLayout::Stereo).unwrap();
    assert!(offline_sofa.samples.iter().all(|v| v.is_finite()));
    assert!(
        energy_diff(&offline_sofa.samples, &offline_default.samples) > 1e-6,
        "export ignored the SOFA HRTF"
    );

    // Back to the default: export returns to exactly the generic-HRTF result.
    select_default_hrtf();
    e.refresh_hrtf().unwrap();
    pump(&mut e, 4_800);
    let back = render_offline(&src, GraphConfig::new(mode), ChannelLayout::Stereo).unwrap();
    assert_eq!(
        back.samples, offline_default.samples,
        "default HRTF render must be repeatable"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn refresh_is_a_no_op_for_modes_without_an_hrtf() {
    let mut e = Engine::new(SinkKind::Manual { sample_rate: RATE });
    e.refresh_hrtf().unwrap();
}
