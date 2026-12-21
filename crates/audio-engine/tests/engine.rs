//! Headless engine tests: real decoder thread + ring buffer + render core, driven by hand.

use audio_engine::{Engine, GraphParams, PlayState, SinkKind, SpatialMode};
use audio_export::{write_wav, WavFormat};
use audio_types::{AudioBuffer, AudioSpec, ChannelLayout};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const RATE: u32 = 48000;

fn tmp(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("vyom_engine_{}_{name}", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

/// Stereo ramp 0 -> 0.8 over `secs`: the sample value encodes the playback time.
fn ramp_file(name: &str, secs: f64, rate: u32) -> PathBuf {
    let n = (secs * rate as f64) as usize;
    let samples = (0..n).flat_map(|i| {
        let v = 0.8 * i as f32 / n as f32;
        [v, v]
    });
    let buf = AudioBuffer {
        spec: AudioSpec::new(rate, ChannelLayout::Stereo),
        samples: samples.collect(),
    };
    let p = tmp(name);
    write_wav(&p, &buf, WavFormat::Float32, false).unwrap();
    p
}

fn exact_engine() -> Engine {
    let mut e = Engine::new(SinkKind::Manual { sample_rate: RATE });
    e.set_volume(1.0);
    e.set_params(GraphParams {
        limiter_enabled: false,
        ..Default::default()
    })
    .unwrap();
    e
}

/// The tests that watch how soon audio starts after `play` are about real scheduling: `pump` renders faster than real time, so when
/// sixteen tests share the machine the decoder thread can be starved for a while and a block is rendered before it has produced any.
/// Those tests take this lock so they run one at a time.
static TIMING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn timing_guard() -> std::sync::MutexGuard<'static, ()> {
    TIMING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Render `frames` of output in 480-frame blocks, giving the decoder thread time to run.
fn pump(e: &mut Engine, frames: usize, channels: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames * channels);
    let mut block = vec![0.0f32; 480 * channels];
    while out.len() < frames * channels {
        e.render_manual(&mut block).unwrap();
        out.extend_from_slice(&block);
        std::thread::sleep(Duration::from_micros(500));
    }
    out
}

fn pump_until(
    e: &mut Engine,
    channels: usize,
    timeout: Duration,
    mut done: impl FnMut(&mut Engine) -> bool,
) -> bool {
    let start = Instant::now();
    let mut block = vec![0.0f32; 480 * channels];
    while start.elapsed() < timeout {
        e.render_manual(&mut block).unwrap();
        if done(e) {
            return true;
        }
        std::thread::sleep(Duration::from_micros(500));
    }
    false
}

#[test]
fn plays_a_track_to_the_end_without_underruns() {
    let _timing = timing_guard();
    let path = ramp_file("end.wav", 1.5, RATE);
    let mut e = exact_engine();
    let info = e.load(&path).unwrap();
    assert_eq!(info.output_layout, ChannelLayout::Stereo);
    e.play().unwrap();
    let mut block = vec![0.0f32; 960];
    let finished = pump_until(&mut e, 2, Duration::from_secs(20), |e| {
        e.status().map(|s| s.finished).unwrap_or(false)
    });
    assert!(finished, "track never finished");
    let s = e.status().unwrap();
    assert_eq!(s.underruns, 0, "underruns during playback");
    assert!(
        s.position_secs > 1.4 && s.position_secs <= 1.51,
        "position {}",
        s.position_secs
    );
    assert_eq!(s.state, PlayState::Stopped);
    e.render_manual(&mut block).unwrap();
    assert!(
        block.iter().all(|v| *v == 0.0),
        "output must be silent after the end"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn output_matches_the_source_after_the_fade_in() {
    let _timing = timing_guard();
    let path = ramp_file("match.wav", 3.0, RATE);
    let mut e = exact_engine();
    e.load(&path).unwrap();
    e.play().unwrap();
    let out = pump(&mut e, RATE as usize, 2);
    // Find where full gain is reached, then each frame must equal the ramp at its source index.
    let first = out
        .as_chunks::<2>()
        .0
        .iter()
        .position(|f| f[0] > 0.0)
        .unwrap_or(usize::MAX);
    assert!(
        first < 12000,
        "audio never started (first nonzero frame {first})"
    );
    let total = (3.0 * RATE as f64) as f32;
    let mut matched = 0;
    for (i, f) in out.as_chunks::<2>().0.iter().enumerate().skip(first + 1000) {
        let src_index = (i - first) as f32; // ramp index relative to the start of playback
        let expected = 0.8 * src_index / total;
        assert!(
            (f[0] - expected).abs() < 2e-4 && f[0] == f[1],
            "frame {i}: {} vs {expected}",
            f[0]
        );
        matched += 1;
    }
    assert!(matched > 20000);
    let _ = std::fs::remove_file(path);
}

#[test]
fn pause_fades_to_silence_and_resume_continues_from_the_same_position() {
    let path = ramp_file("pause.wav", 4.0, RATE);
    let mut e = exact_engine();
    e.load(&path).unwrap();
    e.play().unwrap();
    pump(&mut e, 24000, 2);
    e.pause().unwrap();
    let fade = pump(&mut e, 960, 2); // 20 ms: the 10 ms fade completes
    let tail = &fade[fade.len() - 200..];
    assert!(
        tail.iter().all(|v| *v == 0.0),
        "not silent after pause fade"
    );
    let pos1 = e.status().unwrap().position_secs;
    pump(&mut e, 24000, 2);
    let pos2 = e.status().unwrap().position_secs;
    assert!(
        (pos2 - pos1).abs() < 1e-9,
        "position advanced while paused: {pos1} -> {pos2}"
    );
    e.play().unwrap();
    pump(&mut e, 4800, 2);
    assert!(e.status().unwrap().position_secs > pos2 + 0.05);
    let _ = std::fs::remove_file(path);
}

#[test]
fn seek_discards_stale_audio_and_lands_on_target() {
    let path = ramp_file("seek.wav", 4.0, RATE);
    let mut e = exact_engine();
    e.load(&path).unwrap();
    e.play().unwrap();
    pump(&mut e, 24000, 2); // play ~0.5 s: ramp value ~0.1
    e.seek(2.0).unwrap(); // target ramp value 0.4
    let out = pump(&mut e, RATE as usize / 2, 2);
    let first = out
        .as_chunks::<2>()
        .0
        .iter()
        .position(|f| f[0] > 0.01)
        .expect("audio never resumed");
    // 20 ms past the first audible frame the fade-in is complete; nothing from before the seek
    // (values near 0.1) may appear from then on.
    // The ramp keeps rising (0.2/s), so require: never below the target value, monotonic, and an
    // exact landing value right after the fade-in.
    let settled: Vec<f32> = out
        .as_chunks::<2>()
        .0
        .iter()
        .skip(first + 960)
        .map(|f| f[0])
        .collect();
    assert!(
        (settled[0] - 0.4).abs() < 0.01,
        "landed at {} instead of ~0.4",
        settled[0]
    );
    for (i, w) in settled.windows(2).enumerate() {
        assert!(
            w[1] >= w[0] && w[0] > 0.395,
            "frame {i}: stale or misplaced sample {} -> {}",
            w[0],
            w[1]
        );
    }
    let pos = e.status().unwrap().position_secs;
    assert!(pos > 2.0 && pos < 2.7, "position {pos}");
    let _ = std::fs::remove_file(path);
}

#[test]
fn rapid_seeks_converge_on_the_last_target() {
    let path = ramp_file("rapid.wav", 6.0, RATE);
    let mut e = exact_engine();
    e.load(&path).unwrap();
    e.play().unwrap();
    pump(&mut e, 4800, 2);
    for t in [0.5, 4.0, 1.0, 3.0, 5.0, 2.0] {
        e.seek(t).unwrap();
        pump(&mut e, 96, 2);
    }
    let out = pump(&mut e, RATE as usize, 2);
    let first = out
        .as_chunks::<2>()
        .0
        .iter()
        .position(|f| f[0] > 0.01)
        .expect("audio never resumed");
    let settled: Vec<f32> = out
        .as_chunks::<2>()
        .0
        .iter()
        .skip(first + 960)
        .map(|f| f[0])
        .collect();
    assert!(
        (settled[0] - 0.267).abs() < 0.01,
        "settled on {} instead of the last target (~0.267)",
        settled[0]
    );
    assert!(
        settled.windows(2).all(|w| w[1] >= w[0]),
        "output jumped backwards"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn live_mode_switch_and_layout_change_keep_playing() {
    let path = ramp_file("mode.wav", 6.0, RATE);
    let mut e = exact_engine();
    e.load(&path).unwrap();
    e.play().unwrap();
    pump(&mut e, 9600, 2);
    e.set_mode(SpatialMode::Orbit(audio_spatial::OrbitParams::default()))
        .unwrap();
    pump(&mut e, 9600, 2);
    assert_eq!(e.track().unwrap().output_layout, ChannelLayout::Stereo);
    // Layout change (stereo -> 5.1) rebuilds the pipeline at the same position.
    let before = e.status().unwrap().position_secs;
    e.set_mode(SpatialMode::Upmix(Default::default())).unwrap();
    assert_eq!(e.track().unwrap().output_layout, ChannelLayout::Surround51);
    let out = pump(&mut e, RATE as usize / 2, 6);
    assert!(
        out.iter().any(|v| v.abs() > 0.01),
        "no audio after layout change"
    );
    assert!(out.iter().all(|v| v.is_finite()));
    let after = e.status().unwrap().position_secs;
    assert!(
        after >= before - 0.05,
        "position went backwards: {before} -> {after}"
    );
    // LFE (index 3) is silent by default.
    assert!(
        out.as_chunks::<6>().0.iter().all(|f| f[3] == 0.0),
        "LFE must be silent by default"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn one_hundred_open_play_stop_close_cycles() {
    let path = ramp_file("cycles.wav", 2.0, RATE);
    let start = Instant::now();
    for i in 0..100 {
        let mut e = exact_engine();
        e.load(&path).unwrap();
        e.play().unwrap();
        pump(&mut e, 960, 2);
        if i % 3 == 0 {
            e.seek(0.5).unwrap();
        }
        e.stop().unwrap();
        drop(e); // joins the decoder thread
    }
    assert!(
        start.elapsed() < Duration::from_secs(60),
        "cycles too slow: {:?}",
        start.elapsed()
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn bad_files_fail_cleanly() {
    let mut e = exact_engine();
    let p = tmp("garbage.wav");
    std::fs::write(&p, b"this is not audio").unwrap();
    assert!(e.load(&p).is_err());
    assert!(e.load(&tmp("missing.wav")).is_err());
    assert!(e.play().is_err());
    let _ = std::fs::remove_file(p);
}

#[test]
fn resamples_to_the_output_rate() {
    let path = ramp_file("rate.wav", 2.0, 44100);
    let mut e = exact_engine();
    let info = e.load(&path).unwrap();
    assert_eq!(info.source.sample_rate, 44100);
    assert_eq!(info.output_rate, RATE);
    e.play().unwrap();
    assert!(pump_until(&mut e, 2, Duration::from_secs(20), |e| e
        .status()
        .unwrap()
        .finished));
    let s = e.status().unwrap();
    assert!(
        (s.position_secs - 2.0).abs() < 0.05,
        "duration drifted: {}",
        s.position_secs
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn live_and_offline_graph_outputs_match() {
    use audio_graph::{GraphConfig, Mode};
    // Pink noise through the 5.1 upmix: stateful DSP (correlation, all-pass decorrelators, limiter).
    let src = audio_diagnostics::pink_noise(RATE, 1.5, 0.4, 2);
    let path = tmp("parity.wav");
    write_wav(&path, &src, WavFormat::Float32, false).unwrap();

    let mode = Mode::Upmix(audio_upmix_params());
    let mut cfg = GraphConfig::new(mode);
    cfg.params.limiter_enabled = true;
    let (offline, _lat) =
        audio_export::render_offline_raw(&src, cfg, ChannelLayout::Surround51).unwrap();

    let mut e = Engine::new(SinkKind::Manual { sample_rate: RATE });
    e.set_volume(1.0);
    e.set_mode(mode).unwrap();
    e.load(&path).unwrap();
    e.play().unwrap();
    let live = pump(&mut e, (RATE as usize * 3) / 2 + 12000, 6);

    // Align on the first non-silent frame of each stream, skip the 10 ms transport fade-in.
    let first = |v: &[f32]| {
        v.as_chunks::<6>()
            .0
            .iter()
            .position(|f| f.iter().any(|s| *s != 0.0))
            .unwrap()
    };
    let (fl, fo) = (first(&live), first(&offline));
    let mut max_diff = 0f32;
    for k in 600..40000 {
        let (a, b) = (
            &live[(fl + k) * 6..(fl + k + 1) * 6],
            &offline[(fo + k) * 6..(fo + k + 1) * 6],
        );
        for c in 0..6 {
            max_diff = max_diff.max((a[c] - b[c]).abs());
        }
    }
    println!("RG-05 max live-vs-offline difference: {max_diff:e} (tolerance 1e-6, 6 channels, frames 600..40000)");
    assert!(max_diff < 1e-6, "live vs offline differ by {max_diff}");
    let _ = std::fs::remove_file(path);
}

fn audio_upmix_params() -> audio_upmix::UpmixParams {
    audio_upmix::UpmixParams::ambient()
}

#[test]
fn hrtf_modes_switch_live_without_gaps_or_rebuilds() {
    use audio_engine::BinauralOrbitParams;
    if !audio_engine::hrtf_availability().available {
        assert!(
            std::env::var_os("VYOM_REQUIRE_SDK").is_none_or(|v| v != "1"),
            "Steam Audio SDK required but missing"
        );
        eprintln!("SKIPPED: Steam Audio SDK not available");
        return;
    }
    let src = audio_diagnostics::pink_noise(RATE, 4.0, 0.3, 2);
    let path = tmp("hrtf_live.wav");
    write_wav(&path, &src, WavFormat::Float32, false).unwrap();
    let mut e = exact_engine();
    e.load(&path).unwrap();
    e.play().unwrap();
    pump(&mut e, 9600, 2);
    for mode in [
        SpatialMode::BinauralOrbit(BinauralOrbitParams {
            mix: 1.0,
            ..Default::default()
        }),
        SpatialMode::VirtualSurround(Default::default()),
        SpatialMode::Bypass,
    ] {
        e.set_mode(mode).unwrap();
        assert_eq!(
            e.track().unwrap().output_layout,
            ChannelLayout::Stereo,
            "headphone modes keep a stereo stream"
        );
        let out = pump(&mut e, 14400, 2);
        assert!(
            out.iter().all(|v| v.is_finite()),
            "{mode:?}: non-finite output"
        );
        assert!(
            out.iter().any(|v| v.abs() > 0.01),
            "{mode:?}: silent output"
        );
    }
    let s = e.status().unwrap();
    assert_eq!(s.underruns, 0);
    // Latency is reported (limiter disabled in exact_engine, so this is the compensation pad).
    assert_eq!(s.latency_frames, audio_graph::HRTF_BLOCK_LATENCY);
    let _ = std::fs::remove_file(path);
}

#[test]
fn stereo_upmix_can_target_7_1_with_eight_channels_and_a_silent_lfe() {
    let path = ramp_file("up71.wav", 4.0, RATE);
    let mut e = exact_engine();
    e.set_surround_layout(ChannelLayout::Surround71).unwrap();
    e.set_mode(SpatialMode::Upmix(Default::default())).unwrap();
    let info = e.load(&path).unwrap();
    assert_eq!(info.output_layout, ChannelLayout::Surround71);
    assert_eq!(e.output_channels(), 8);
    e.play().unwrap();
    let out = pump(&mut e, 24000, 8);
    assert!(out.iter().all(|v| v.is_finite()) && out.iter().any(|v| v.abs() > 0.01));
    assert!(
        out.as_chunks::<8>().0.iter().all(|f| f[3] == 0.0),
        "LFE must be silent by default"
    );
    // Live switch to 5.1 rebuilds the stream at the same position.
    let before = e.status().unwrap().position_secs;
    e.set_surround_layout(ChannelLayout::Surround51).unwrap();
    assert_eq!(e.track().unwrap().output_layout, ChannelLayout::Surround51);
    let out = pump(&mut e, 9600, 6);
    assert!(out.iter().any(|v| v.abs() > 0.01));
    assert!(e.status().unwrap().position_secs >= before - 0.05);
    assert!(e.set_surround_layout(ChannelLayout::Stereo).is_err());
    let _ = std::fs::remove_file(path);
}

#[test]
fn the_diagnostics_worker_times_every_render_block_and_rapid_mode_changes_stay_clean() {
    let path = ramp_file("telemetry.wav", 4.0, RATE);
    let mut e = exact_engine();
    e.load(&path).unwrap();
    e.play().unwrap();
    // switch modes back and forth without ever calling status(): the controller reclaims retired chains itself before each
    // install, and the render core holds them rather than dropping them, so the audio stays clean
    let mut all = Vec::new();
    for i in 0..40 {
        let mode = if i % 2 == 0 {
            SpatialMode::Orbit(audio_spatial::OrbitParams::default())
        } else {
            SpatialMode::Bypass
        };
        e.set_mode(mode).unwrap();
        all.extend(pump(&mut e, 2400, 2));
    }
    assert!(all.iter().all(|v| v.is_finite()));
    assert!(e.status().is_some()); // drains the return queue
    all.extend(pump(&mut e, 4800, 2));
    assert!(all.iter().all(|v| v.is_finite()));
    e.telemetry().flush();
    let r = e.telemetry().report();
    assert!(
        r.blocks >= 40 * 5,
        "every render call is timed: {}",
        r.blocks
    );
    assert_eq!(r.dropped_critical, 0);
    assert!(r.block_max_us > 0.0 && r.block_p99_us >= r.block_p50_us);
    let _ = std::fs::remove_file(path);
}

fn peak(v: &[f32]) -> f32 {
    v.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

/// Pause silences the source, not the graph: a reverb's tail rings out and decays, then the graph parks itself.
#[test]
fn pause_lets_the_reverb_tail_decay_instead_of_cutting_it() {
    let run = |reverb: bool| {
        let file = ramp_file(
            if reverb {
                "tail_on.wav"
            } else {
                "tail_off.wav"
            },
            20.0,
            RATE,
        );
        let mut e = Engine::new(SinkKind::Manual { sample_rate: RATE });
        e.set_volume(1.0);
        let mut params = GraphParams {
            limiter_enabled: false,
            ..Default::default()
        };
        params.fx.reverb.enabled = reverb;
        params.fx.reverb.decay_secs = 1.5;
        params.fx.reverb.mix = 0.8;
        e.set_params(params).unwrap();
        e.load(&file).unwrap();
        e.play().unwrap();
        let playing = pump(&mut e, RATE as usize * 4, 2);
        assert!(peak(&playing) > 0.1, "the source is audible while playing");
        let pos = e.status().unwrap().position_secs;
        e.pause().unwrap();
        pump(&mut e, RATE as usize / 20, 2); // the 10 ms source fade, with margin
        let early = pump(&mut e, RATE as usize / 4, 2);
        let late = pump(&mut e, RATE as usize * 6, 2);
        let after = e.status().unwrap().position_secs;
        (
            peak(&early),
            peak(&late[late.len() - RATE as usize..]),
            pos,
            after,
        )
    };
    let (early, late, pos, after) = run(true);
    assert!(
        early > 1e-3,
        "the reverb tail is still ringing a quarter second after the pause: {early}"
    );
    assert!(late < 1e-3, "and has decayed to silence: {late}");
    assert!(
        after - pos < 0.1,
        "the position holds while paused: {pos} -> {after}"
    );
    let (dry, _, _, _) = run(false);
    assert!(dry < 1e-4, "with no effect there is no tail: {dry}");
}

fn surround_file(name: &str, secs: f64) -> PathBuf {
    let n = (secs * RATE as f64) as usize;
    let samples: Vec<f32> = (0..n)
        .flat_map(|i| (0..6).map(move |c| 0.2 * ((i as f32) * 0.01 * (c as f32 + 1.0)).sin()))
        .collect();
    let p = tmp(name);
    write_wav(
        &p,
        &AudioBuffer {
            spec: AudioSpec::new(RATE, ChannelLayout::Surround51),
            samples,
        },
        WavFormat::Float32,
        false,
    )
    .unwrap();
    p
}

#[test]
fn visiting_a_headphone_mode_does_not_fold_a_surround_choice_down_for_good() {
    let path = surround_file("downgrade.wav", 3.0);
    let mut e = exact_engine();
    e.set_output(ChannelLayout::Surround51).unwrap();
    e.load(&path).unwrap();
    assert_eq!(
        e.output_channels(),
        6,
        "a 5.1 file in Bypass with a 5.1 output stays 5.1"
    );
    e.set_mode(SpatialMode::VirtualSurround(Default::default()))
        .unwrap();
    assert_eq!(
        e.output_channels(),
        2,
        "virtual surround renders to headphones"
    );
    e.set_mode(SpatialMode::Bypass).unwrap();
    assert_eq!(
        e.output_channels(),
        6,
        "back in Bypass the chosen 5.1 output returns"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_switch_that_cannot_be_built_keeps_the_loaded_track_and_the_previous_settings() {
    let _timing = timing_guard();
    let path = ramp_file("rollback.wav", 3.0, RATE);
    let mut e = exact_engine();
    e.load(&path).unwrap();
    e.play().unwrap();
    pump(&mut e, 4800, 2);
    // an endpoint that does not exist cannot be opened (and on other platforms device output is refused outright)
    let err = e.set_sink(SinkKind::Device(Some("no such endpoint, ever".into())));
    assert!(err.is_err(), "opening a missing endpoint must fail");
    assert!(
        matches!(e.sink(), SinkKind::Manual { .. }),
        "the previous sink is restored"
    );
    let status = e
        .status()
        .expect("the track must still be loaded after the failed switch");
    assert_ne!(
        status.state,
        PlayState::Stopped,
        "playback continues where it was"
    );
    let out = pump(&mut e, 4800, 2);
    assert!(out.iter().any(|v| v.abs() > 0.01), "and it is audible");
    let _ = std::fs::remove_file(path);
}
