//! Regression tests on real, commercially mastered music. Every audio file in the repository's
//! `Test Audio/` folder is used (the files are supplied locally, are copyrighted, and are never
//! committed). Tests skip when the folder is empty unless `VYOM_REQUIRE_TEST_AUDIO=1`.
//!
//! Run in release mode, the debug build is far too slow for full-length decoding:
//!     cargo test --release -p audio-engine --test real_audio
//!
//! The material is deliberately adversarial: hot masters (RMS about -9 dBFS) whose decoded sample
//! peaks exceed 0 dBFS, in different codecs (MP3 and AAC, in files that are not all named for their
//! content) and at both 44.1 and 48 kHz.

use audio_diagnostics as diag;
use audio_engine::{BinauralOrbitParams, Engine, GraphParams, PlayState, SinkKind, SpatialMode};
use audio_export::{render_offline, write_flac, write_wav, FlacBits, WavFormat};
use audio_graph::{GraphConfig, Mode};
use audio_types::{AudioBuffer, ChannelLayout};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const EXCERPT_SECS: usize = 20;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Test Audio")
}

/// All audio files in `Test Audio/`, sorted. Empty (skip) when absent, or a hard failure if required.
fn tracks() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(folder())
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        ["mp3", "flac", "wav", "m4a", "ogg", "aac"]
                            .contains(&e.to_lowercase().as_str())
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    if v.is_empty() {
        if std::env::var_os("VYOM_REQUIRE_TEST_AUDIO").is_some_and(|v| v == "1") {
            panic!(
                "test audio required but {} is empty or missing",
                folder().display()
            );
        }
        eprintln!("SKIPPED: no test audio present");
    }
    v
}

fn short(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().chars().take(28).collect())
        .unwrap_or_default()
}

/// A 20 s excerpt from 45% into the file (the body of the song, not the intro), decoded once per file.
fn excerpt(p: &Path) -> Arc<AudioBuffer> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<AudioBuffer>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(b) = cache.lock().unwrap().get(p) {
        return b.clone();
    }
    let (full, _) =
        audio_decode::decode_file(p).unwrap_or_else(|e| panic!("{} must decode: {e}", short(p)));
    let rate = full.spec.sample_rate as usize;
    let ch = full.spec.channels;
    let from = (full.frames() * 45 / 100).min(full.frames().saturating_sub(EXCERPT_SECS * rate));
    let to = (from + EXCERPT_SECS * rate).min(full.frames());
    let b = Arc::new(AudioBuffer {
        spec: full.spec,
        samples: full.samples[from * ch..to * ch].to_vec(),
    });
    cache.lock().unwrap().insert(p.to_path_buf(), b.clone());
    b
}

fn max_true_peak(b: &AudioBuffer) -> f64 {
    diag::true_peak(b).into_iter().fold(0.0, f64::max)
}

fn ffmpeg() -> Option<PathBuf> {
    [
        PathBuf::from("C:/ffmpeg/ffmpeg.exe"),
        PathBuf::from("ffmpeg"),
    ]
    .into_iter()
    .find(|p| {
        std::process::Command::new(p)
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

// ------------------------------------------------------------------------------------------------
// Decoding
// ------------------------------------------------------------------------------------------------

#[test]
fn every_file_decodes_completely_and_consistently_with_its_header() {
    for p in tracks() {
        let info = audio_decode::inspect(&p).unwrap();
        let (b, report) = audio_decode::decode_file(&p).unwrap();
        assert_eq!(
            report.skipped_packets,
            0,
            "{}: packets dropped while decoding a healthy file",
            short(&p)
        );
        assert_eq!(
            report.sanitised_samples,
            0,
            "{}: decoder produced non-finite samples",
            short(&p)
        );
        assert_eq!(
            (b.spec.channels, b.spec.sample_rate),
            (info.channels, info.sample_rate),
            "{}",
            short(&p)
        );
        if let Some(total) = info.total_frames {
            let diff = (b.frames() as i64 - total as i64).abs();
            assert!(
                diff <= 4096,
                "{}: decoded {} frames, header says {total}",
                short(&p),
                b.frames()
            );
        }
        let m = diag::measure(&b);
        assert_eq!(m.non_finite, 0);
        let loudest = m
            .channels
            .iter()
            .map(|c| diag::dbfs(c.rms))
            .fold(f64::MIN, f64::max);
        assert!(
            loudest > -25.0 && loudest < 0.0,
            "{}: implausible level {loudest:.1} dBFS RMS",
            short(&p)
        );
        let corr = diag::correlation(&b, 0, 1);
        assert!(
            corr > 0.0 && corr < 0.999,
            "{}: stereo image looks wrong (correlation {corr:.3})",
            short(&p)
        );
        println!(
            "{:<30} {} {:>6} Hz {:>7.1}s  RMS {:>6.1} dBFS  true peak {:>5.2} dBTP  corr {:.2}",
            short(&p),
            audio_decode::inspect(&p).unwrap().codec,
            info.sample_rate,
            b.duration_secs(),
            loudest,
            diag::dbfs(max_true_peak(&b)),
            corr
        );
    }
}

/// Independent verification of our MP3/AAC decoders against ffmpeg: sample-for-sample after
/// aligning for any priming-delay difference.
#[test]
fn decoders_agree_with_ffmpeg_on_every_file() {
    let Some(ff) = ffmpeg() else {
        eprintln!("SKIPPED: ffmpeg not available");
        return;
    };
    for p in tracks() {
        let (ours, _) = audio_decode::decode_file(&p).unwrap();
        let raw = std::env::temp_dir().join(format!(
            "vyom_ff_{}_{}.f32",
            std::process::id(),
            short(&p).replace(' ', "_")
        ));
        let status = std::process::Command::new(&ff)
            .args(["-v", "error", "-y", "-i"])
            .arg(&p)
            .args(["-f", "f32le", "-ac", "2", "-ar"])
            .arg(ours.spec.sample_rate.to_string())
            .arg(&raw)
            .status()
            .unwrap();
        assert!(status.success(), "ffmpeg failed on {}", short(&p));
        let bytes = std::fs::read(&raw).unwrap();
        let _ = std::fs::remove_file(&raw);
        let theirs: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();

        // Align: find the lag (frames) that minimises the error over a 1 s window in the middle.
        let ch = 2;
        let mid = ours.frames() / 2;
        let win = ours.spec.sample_rate as usize;
        let err_at = |lag: i64| -> f64 {
            let mut e = 0.0f64;
            for f in mid..mid + win {
                let g = (f as i64 + lag) as usize;
                for c in 0..ch {
                    let d = ours.samples[f * ch + c] as f64 - theirs[g * ch + c] as f64;
                    e += d * d;
                }
            }
            e
        };
        let (lag, _) = (-4096i64..=4096)
            .map(|l| (l, err_at(l)))
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
            .unwrap();

        // SNR over the whole overlapping region.
        let (mut sig, mut err) = (0.0f64, 0.0f64);
        let start = 4096usize;
        let end = ours.frames().min((theirs.len() / ch).saturating_sub(4096));
        for f in start..end {
            let g = (f as i64 + lag) as usize;
            for c in 0..ch {
                let (a, b) = (ours.samples[f * ch + c] as f64, theirs[g * ch + c] as f64);
                sig += b * b;
                err += (a - b) * (a - b);
            }
        }
        let snr = 10.0 * (sig / err.max(1e-30)).log10();
        println!(
            "{:<30} lag {:>4} frames  SNR vs ffmpeg {:>6.1} dB",
            short(&p),
            lag,
            snr
        );
        assert!(
            snr > 60.0,
            "{}: our decoder deviates from ffmpeg (SNR {snr:.1} dB, lag {lag})",
            short(&p)
        );
    }
}

// ------------------------------------------------------------------------------------------------
// Processing quality on real music
// ------------------------------------------------------------------------------------------------

#[test]
fn limiter_holds_the_true_peak_ceiling_on_every_file_in_every_mode() {
    let hrtf = audio_engine::hrtf_availability().available;
    for p in tracks() {
        let src = excerpt(&p);
        let before = diag::dbfs(max_true_peak(&src));
        let modes: Vec<(Mode, ChannelLayout)> = vec![
            (Mode::Bypass, ChannelLayout::Stereo),
            (Mode::Orbit(Default::default()), ChannelLayout::Stereo),
            (
                Mode::Upmix(audio_upmix::UpmixParams::ambient()),
                ChannelLayout::Surround51,
            ),
            (
                Mode::Upmix(audio_upmix::UpmixParams::ambient()),
                ChannelLayout::Surround71,
            ),
            (
                Mode::BinauralOrbit(BinauralOrbitParams {
                    mix: 1.0,
                    ..Default::default()
                }),
                ChannelLayout::Stereo,
            ),
            (
                Mode::VirtualSurround(audio_upmix::UpmixParams::ambient()),
                ChannelLayout::Stereo,
            ),
            (
                Mode::VirtualSurround71(audio_upmix::UpmixParams::ambient()),
                ChannelLayout::Stereo,
            ),
        ];
        for (mode, layout) in modes {
            if matches!(
                mode,
                Mode::BinauralOrbit(_) | Mode::VirtualSurround(_) | Mode::VirtualSurround71(_)
            ) && !hrtf
            {
                continue;
            }
            for ceiling in [-1.0f32, -3.0] {
                let mut cfg = GraphConfig::new(mode);
                cfg.params.limiter_ceiling_db = ceiling;
                let out = render_offline(&src, cfg, layout).unwrap();
                assert_eq!(
                    out.frames(),
                    src.frames(),
                    "{} {mode:?}: length changed",
                    short(&p)
                );
                assert_eq!(out.non_finite_count(), 0);
                let tp = diag::dbfs(max_true_peak(&out));
                assert!(tp <= ceiling as f64 + 0.02, "{} {mode:?}: true peak {tp:.2} dBTP exceeds the {ceiling} dB ceiling (source {before:.2})", short(&p));
            }
        }
    }
}

#[test]
fn limiter_is_transparent_when_the_signal_is_below_the_ceiling() {
    for p in tracks() {
        let src = excerpt(&p);
        let quiet = AudioBuffer {
            spec: src.spec,
            samples: src.samples.iter().map(|s| s * 0.4).collect(),
        };
        assert!(
            diag::dbfs(max_true_peak(&quiet)) < -1.0,
            "{}: fixture still too loud",
            short(&p)
        );
        let out = render_offline(
            &quiet,
            GraphConfig::new(Mode::Bypass),
            ChannelLayout::Stereo,
        )
        .unwrap();
        assert_eq!(
            out.samples,
            quiet.samples,
            "{}: a limiter that is not limiting must not touch the audio",
            short(&p)
        );
    }
}

#[test]
fn upmix_keeps_real_music_in_the_front_and_lfe_silent() {
    for p in tracks() {
        let src = excerpt(&p);
        let out = render_offline(
            &src,
            GraphConfig::new(Mode::Upmix(audio_upmix::UpmixParams::clean())),
            ChannelLayout::Surround51,
        )
        .unwrap();
        let m = diag::measure(&out);
        let db = |c: usize| diag::dbfs(m.channels[c].rms);
        let rms = |f: fn(f32, f32) -> f32| {
            let v = src
                .samples
                .chunks_exact(2)
                .map(|x| (f(x[0], x[1]) as f64).powi(2));
            10.0 * (v.sum::<f64>() / src.frames() as f64).log10()
        };
        let (mid, side) = (rms(|l, r| (l + r) / 2.0), rms(|l, r| (l - r) / 2.0));
        assert!(
            m.channels[3].peak == 0.0,
            "{}: LFE must be silent by default",
            short(&p)
        );
        // the centre takes what both sides share: nearly all of it when that clearly leads, less when a mix is about as wide as
        // it is centred
        let below = if mid - side > 3.0 { 3.0 } else { 12.0 };
        assert!(
            db(2) > mid - below,
            "{}: centre channel at {:.1} dBFS, the mix has {mid:.1} in the middle and {side:.1} at the sides",
            short(&p),
            db(2)
        );
        let front = db(0).max(db(1));
        let rear = db(4).max(db(5));
        assert!(
            rear < front,
            "{}: rears ({rear:.1}) louder than fronts ({front:.1})",
            short(&p)
        );
        println!(
            "{:<30} 5.1 RMS dBFS: FL {:>6.1} FR {:>6.1} FC {:>6.1} BL {:>6.1} BR {:>6.1}",
            short(&p),
            db(0),
            db(1),
            db(2),
            db(4),
            db(5)
        );
    }
}

#[test]
fn flac_and_wav_exports_of_every_file_are_lossless_and_agree() {
    for p in tracks() {
        let src = excerpt(&p);
        let out =
            render_offline(&src, GraphConfig::new(Mode::Bypass), ChannelLayout::Stereo).unwrap();
        let dir = std::env::temp_dir();
        let tag = format!("{}_{}", std::process::id(), short(&p).replace(' ', "_"));
        let (w, f) = (
            dir.join(format!("vyom_real_{tag}.wav")),
            dir.join(format!("vyom_real_{tag}.flac")),
        );
        let _ = (std::fs::remove_file(&w), std::fs::remove_file(&f));
        write_wav(&w, &out, WavFormat::Pcm24, false).unwrap();
        write_flac(&f, &out, FlacBits::B24, false).unwrap();
        let (a, _) = audio_decode::decode_file(&w).unwrap();
        let (b, _) = audio_decode::decode_file(&f).unwrap();
        assert_eq!(a.frames(), src.frames());
        let worst = a
            .samples
            .iter()
            .zip(&b.samples)
            .fold(0f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(
            worst < 2e-6,
            "{}: wav24 and flac24 renders differ by {worst}",
            short(&p)
        );
        let (fb, wb) = (
            std::fs::metadata(&f).unwrap().len(),
            std::fs::metadata(&w).unwrap().len(),
        );
        assert!(
            fb < wb,
            "{}: FLAC should compress real music ({fb} vs {wb})",
            short(&p)
        );
        let _ = (std::fs::remove_file(w), std::fs::remove_file(f));
    }
}

// ------------------------------------------------------------------------------------------------
// Sample-rate conversion on the full files
// ------------------------------------------------------------------------------------------------

#[test]
fn full_length_resampling_between_44k1_and_48k_is_exact_in_duration_and_level() {
    for p in tracks() {
        let (full, _) = audio_decode::decode_file(&p).unwrap();
        let from = full.spec.sample_rate;
        let to = if from == 44100 { 48000 } else { 44100 };
        let out = audio_resample::resample_buffer(&full, to).unwrap();
        let expected = (full.frames() as f64 * to as f64 / from as f64).round() as usize;
        assert_eq!(out.frames(), expected, "{}: {from}->{to} length", short(&p));
        let (a, b) = (diag::measure(&full), diag::measure(&out));
        let lvl = |m: &diag::Metrics| {
            m.channels
                .iter()
                .map(|c| diag::dbfs(c.rms))
                .fold(f64::MIN, f64::max)
        };
        assert!(
            (lvl(&a) - lvl(&b)).abs() < 0.1,
            "{}: level changed {:.2} -> {:.2} dB",
            short(&p),
            lvl(&a),
            lvl(&b)
        );
        assert_eq!(b.non_finite, 0);
    }
}

// ------------------------------------------------------------------------------------------------
// The live engine on real files
// ------------------------------------------------------------------------------------------------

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

/// Play until the ring is well filled. Taking audio faster than real time leaves the decoder only a part of the time the ring stands
/// for, so it gets a start. The level of the ring is told by the render side, so blocks are taken while waiting.
fn filled(e: &mut Engine) {
    let mut block = [0.0f32; 960];
    for _ in 0..1000 {
        e.render_manual(&mut block).unwrap();
        if e.status().unwrap().buffered_ms >= 200.0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the ring never filled");
}

/// As [`pump`], at no more than four times real time: a ring of half a second then rides out a stall of an eighth of one.
fn pump_paced(e: &mut Engine, frames: usize) -> Vec<f32> {
    let started = std::time::Instant::now();
    let mut out = Vec::with_capacity(frames * 2);
    let mut block = vec![0.0f32; 960];
    while out.len() < frames * 2 {
        e.render_manual(&mut block).unwrap();
        out.extend_from_slice(&block);
        let due = Duration::from_secs_f64(out.len() as f64 / 2.0 / 48_000.0 / 4.0);
        std::thread::sleep(due.saturating_sub(started.elapsed()));
    }
    out
}

/// Calibration on real songs: the output is the plain one, level, delay and polarity aside, and the meters do not move.
#[test]
fn speaker_calibration_changes_only_what_is_heard() {
    for p in tracks().into_iter().take(3) {
        let run = |s: audio_engine::Speakers| {
            let mut e = Engine::new(SinkKind::Manual {
                sample_rate: 48_000,
            });
            e.set_volume(1.0);
            e.set_speakers(s).unwrap();
            let info = e.load(&p).unwrap();
            e.seek(info.duration_secs.unwrap() * 0.5).unwrap();
            e.play().unwrap();
            // taking nothing while the ring fills makes both runs start on the same frame
            std::thread::sleep(Duration::from_millis(400));
            let out = pump_paced(&mut e, 48_000 * 2);
            assert_eq!(e.status().unwrap().underruns, 0);
            (out, e.status().unwrap().peaks)
        };
        let mut s = audio_engine::Speakers::FLAT;
        s.trim_db[0] = -4.0;
        s.delay_ms[1] = 5.0;
        s.invert = 2;
        let (plain, peaks) = run(audio_engine::Speakers::FLAT);
        let (out, same) = run(s);
        assert_eq!(peaks, same, "{}: the meters moved", short(&p));
        let g = 10f32.powf(-4.0 / 20.0);
        // past the fade-in of playback, which comes after the delay
        for f in 4800..plain.len() / 2 {
            assert!((out[f * 2] - plain[f * 2] * g).abs() < 1e-5);
            assert_eq!(out[f * 2 + 1], -plain[(f - 240) * 2 + 1]);
        }
        assert!(plain.iter().any(|v| v.abs() > 0.1), "{}: silent", short(&p));
    }
}

#[test]
fn engine_plays_seeks_and_switches_modes_on_every_file_at_both_endpoint_rates() {
    let ceil = 10f32.powf(-1.0 / 20.0);
    for p in tracks() {
        for endpoint in [48000u32, 44100] {
            let mut e = Engine::new(SinkKind::Manual {
                sample_rate: endpoint,
            });
            e.set_volume(1.0);
            e.set_params(GraphParams::default()).unwrap();
            let info = e.load(&p).unwrap();
            assert_eq!(info.output_rate, endpoint);
            e.play().unwrap();
            filled(&mut e);
            let out = pump(&mut e, endpoint as usize * 3, 2);
            assert!(
                out.iter().all(|v| v.is_finite()) && out.iter().any(|v| v.abs() > 0.1),
                "{} @{endpoint}: silent or non-finite",
                short(&p)
            );
            assert!(
                out.iter().all(|v| v.abs() <= ceil * 1.0001),
                "{} @{endpoint}: live output exceeds the limiter ceiling",
                short(&p)
            );

            // Seek deep into the file and keep playing.
            let target = info.duration_secs.unwrap() * 0.7;
            e.seek(target).unwrap();
            pump(&mut e, endpoint as usize, 2);
            let pos = e.status().unwrap().position_secs;
            assert!(
                (target..target + 3.0).contains(&pos),
                "{} @{endpoint}: seek to {target:.1}s landed at {pos:.2}s",
                short(&p)
            );

            for mode in [
                SpatialMode::Orbit(Default::default()),
                SpatialMode::Upmix(Default::default()),
                SpatialMode::Bypass,
            ] {
                e.set_mode(mode).unwrap();
                let ch = e.output_channels();
                let out = pump(&mut e, endpoint as usize / 2, ch);
                assert!(out.iter().all(|v| v.is_finite()), "{} {mode:?}", short(&p));
            }
            let s = e.status().unwrap();
            assert_eq!(
                s.underruns,
                0,
                "{} @{endpoint}: decoder could not keep up in real time",
                short(&p)
            );
            assert_eq!(s.state, PlayState::Playing);
        }
    }
}

#[test]
fn hrtf_modes_play_every_file_live() {
    if !audio_engine::hrtf_availability().available {
        eprintln!("SKIPPED: Steam Audio SDK not available");
        return;
    }
    let ceil = 10f32.powf(-1.0 / 20.0);
    for p in tracks() {
        let mut e = Engine::new(SinkKind::Manual { sample_rate: 48000 });
        e.set_volume(1.0);
        e.load(&p).unwrap();
        e.play().unwrap();
        filled(&mut e);
        for mode in [
            SpatialMode::BinauralOrbit(BinauralOrbitParams {
                period_secs: 6.0,
                mix: 1.0,
                elevation_deg: 10.0,
            }),
            SpatialMode::VirtualSurround(audio_upmix::UpmixParams::ambient()),
            SpatialMode::VirtualSurround71(audio_upmix::UpmixParams::ambient()),
        ] {
            e.set_mode(mode).unwrap();
            let out = pump_paced(&mut e, 48000 * 2);
            assert!(
                out.iter()
                    .all(|v| v.is_finite() && v.abs() <= ceil * 1.0001),
                "{} {mode:?}",
                short(&p)
            );
            assert!(
                out.iter().any(|v| v.abs() > 0.05),
                "{} {mode:?}: silent",
                short(&p)
            );
        }
        assert_eq!(e.status().unwrap().underruns, 0, "{}", short(&p));
    }
}

#[test]
fn rapid_track_switching_across_all_files_is_stable() {
    let files = tracks();
    if files.is_empty() {
        return;
    }
    let mut e = Engine::new(SinkKind::Manual { sample_rate: 48000 });
    e.set_volume(1.0);
    for i in 0..30 {
        let p = &files[i % files.len()];
        e.load(p).unwrap();
        e.play().unwrap();
        pump(&mut e, 4800, 2);
        if i % 3 == 0 {
            e.seek(30.0 + i as f64).unwrap();
        }
    }
    let s = e.status().unwrap();
    assert!(s.error.is_none(), "{:?}", s.error);
}

#[test]
fn upmix_7_1_on_real_music_has_separate_side_and_back_channels_and_a_silent_lfe() {
    for p in tracks() {
        let src = excerpt(&p);
        let out = render_offline(
            &src,
            GraphConfig::new(Mode::Upmix(audio_upmix::UpmixParams::ambient())),
            ChannelLayout::Surround71,
        )
        .unwrap();
        assert_eq!(out.spec.channels, 8);
        let m = diag::measure(&out);
        assert!(
            m.channels[3].peak == 0.0,
            "{}: LFE must be silent",
            short(&p)
        );
        // Order FL FR FC LFE BL BR SL SR: back and side feeds must not be copies of each other.
        assert!(
            diag::correlation(&out, 4, 6).abs() < 0.95,
            "{}: back-left and side-left are near-identical",
            short(&p)
        );
        assert!(
            diag::correlation(&out, 5, 7).abs() < 0.95,
            "{}: back-right and side-right are near-identical",
            short(&p)
        );
        let db = |c: usize| diag::dbfs(m.channels[c].rms);
        println!("{:<30} 7.1 RMS dBFS: FL {:>6.1} FC {:>6.1} SL {:>6.1} SR {:>6.1} BL {:>6.1} BR {:>6.1}", short(&p), db(0), db(2), db(6), db(7), db(4), db(5));
    }
}
