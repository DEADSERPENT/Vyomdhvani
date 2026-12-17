//! The new executor against the serial engine (`audio-graph::Graph`), which stays as the reference.
//! Same signal, same settings: the outputs must match.

mod common;
use audio_core::builtin::BuiltinFactory;
use audio_core::exec::{Executor, PrepareOptions};
use audio_core::*;
use audio_diagnostics as diag;
use audio_dsp::fx::FxSettings;
use audio_dsp::{BandKind, EqBand};
use audio_graph::{EqSettings, Graph, GraphConfig, Mode};
use audio_types::ChannelLayout;
use common::*;

fn bands() -> Vec<EqBand> {
    vec![
        EqBand {
            kind: BandKind::LowShelf,
            freq: 120.0,
            gain_db: 4.0,
            q: 0.7,
        },
        EqBand {
            kind: BandKind::Peaking,
            freq: 1800.0,
            gain_db: -5.0,
            q: 1.4,
        },
        EqBand {
            kind: BandKind::HighShelf,
            freq: 9000.0,
            gain_db: 3.0,
            q: 0.7,
        },
    ]
}

fn all_effects() -> FxSettings {
    let mut f = FxSettings::OFF;
    f.filters.hp_enabled = true;
    f.comp.enabled = true;
    f.sat.enabled = true;
    f.width.enabled = true;
    f.crossfeed.enabled = true;
    f.modulation.enabled = true;
    f.delay.enabled = true;
    f.reverb.enabled = true;
    f
}

/// The serial engine's output for bypass mode with these settings.
fn serial(
    input: &audio_types::AudioBuffer,
    rate: u32,
    fx: FxSettings,
    with_eq: bool,
    gain_db: f32,
    block: usize,
) -> Vec<f32> {
    let mut cfg = GraphConfig::new(Mode::Bypass);
    cfg.params.gain_db = gain_db;
    cfg.params.fx = fx;
    if with_eq {
        cfg.params.eq = EqSettings::from_bands(&bands());
    }
    let mut g = Graph::new(rate, 2, ChannelLayout::Stereo, cfg, block).unwrap();
    let mut out = vec![0.0; input.samples.len()];
    let mut pos = 0;
    while pos < input.samples.len() {
        let n = (block * 2).min(input.samples.len() - pos);
        g.process(&input.samples[pos..pos + n], &mut out[pos..pos + n]);
        pos += n;
    }
    out
}

/// The same chain in the new executor: input, EQ, effects rack, smoothed gain, limiter, output.
fn graph_engine(
    input: &audio_types::AudioBuffer,
    rate: u32,
    fx: FxSettings,
    with_eq: bool,
    gain_db: f32,
    block: usize,
) -> (Vec<f32>, u32) {
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let initial = if with_eq { bands() } else { Vec::new() };
    let eq = g.add_eq(&initial).unwrap();
    let fxn = g.add_fx().unwrap();
    let gain = g.add_smoothed_gain(gain_db).unwrap();
    let lim = g.add_limiter(rate, -1.0).unwrap();
    let o = g.add_output(stereo()).unwrap();
    for (a, b) in [(i, eq), (eq, fxn), (fxn, gain), (gain, lim), (lim, o)] {
        link(&mut g, a, b);
    }
    let factory = BuiltinFactory::new().with_fx(fxn, fx);
    let mut ex = Executor::prepare(
        &g.snapshot(1).unwrap(),
        &ProcessConfig::new(rate, block, 2),
        &factory,
        PrepareOptions::default(),
    )
    .unwrap();
    let latency = ex.latency().0;
    (run(&mut ex, &input.samples, block), latency)
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).fold(0.0, |m, (x, y)| m.max((x - y).abs()))
}

#[test]
fn a_serial_chain_in_the_new_engine_matches_the_serial_engine() {
    let input = diag::pink_noise(SR, 3.0, 0.5, 2);
    for (name, fx, with_eq, gain) in [
        ("flat, unity", FxSettings::OFF, false, 0.0),
        ("eq only", FxSettings::OFF, true, 0.0),
        ("eq and gain", FxSettings::OFF, true, 3.0),
        ("whole rack", all_effects(), true, 0.0),
        ("whole rack, hot", all_effects(), true, 6.0),
    ] {
        let want = serial(&input, SR, fx, with_eq, gain, 256);
        let (got, latency) = graph_engine(&input, SR, fx, with_eq, gain, 256);
        assert_eq!(want.len(), got.len());
        let d = max_diff(&want, &got);
        assert!(
            d <= 1e-6,
            "{name}: new engine differs from the serial engine by {d}"
        );
        assert!(latency > 0, "the limiter's lookahead is reported");
    }
}

#[test]
fn the_new_engine_is_as_block_size_independent_as_the_serial_one() {
    let input = diag::pink_noise(SR, 1.5, 0.5, 2);
    let (a, _) = graph_engine(&input, SR, all_effects(), true, 2.0, 64);
    let (b, _) = graph_engine(&input, SR, all_effects(), true, 2.0, 4096);
    assert_eq!(
        a, b,
        "live and offline block sizes must produce identical output"
    );
}

#[test]
fn it_matches_on_real_music_when_it_is_available() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Test Audio");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        assert!(
            std::env::var_os("VYOM_REQUIRE_TEST_AUDIO").is_none_or(|v| v != "1"),
            "Test Audio required but missing"
        );
        eprintln!("SKIPPED: no Test Audio folder");
        return;
    };
    let mut checked = 0;
    for f in rd.flatten().filter(|f| f.path().is_file()) {
        let Ok(buf) = audio_io_read(&f.path()) else {
            continue;
        };
        if buf.spec.channels != 2 {
            continue;
        }
        let rate = buf.spec.sample_rate;
        let take = (rate as usize * 20 * 2).min(buf.samples.len());
        let clip = audio_types::AudioBuffer {
            spec: buf.spec,
            samples: buf.samples[..take].to_vec(),
        };
        let want = serial(&clip, rate, all_effects(), true, 1.0, 512);
        let (got, _) = graph_engine(&clip, rate, all_effects(), true, 1.0, 512);
        let d = max_diff(&want, &got);
        assert!(d <= 1e-6, "{:?}: differs by {d}", f.file_name());
        checked += 1;
    }
    if checked == 0 {
        assert!(
            std::env::var_os("VYOM_REQUIRE_TEST_AUDIO").is_none_or(|v| v != "1"),
            "no usable stereo test audio"
        );
        eprintln!("SKIPPED: no stereo file in Test Audio");
    }
}

fn audio_io_read(p: &std::path::Path) -> Result<audio_types::AudioBuffer, String> {
    audio_decode::decode_file(p)
        .map(|(b, _)| b)
        .map_err(|e| e.to_string())
}
