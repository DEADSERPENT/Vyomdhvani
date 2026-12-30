//! Venue presets: a room character built from the real processors (reverb with early reflections,
//! EQ, stereo width, gentle dynamics). They are starting points for a sound designer, not
//! recordings or acoustic simulations of any named building.
//!
//! The reverb decay of every venue is measured in the tests (Schroeder backward integration of
//! the rendered impulse response) and must match the value declared here.

use crate::dto::FxDto;
use serde::Serialize;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Venue {
    pub name: &'static str,
    pub description: &'static str,
    /// Reverb decay measured from the rendered impulse response (RT60, seconds).
    pub measured_rt60_secs: f32,
    /// EQ gains in dB for the seven EQ bands, low to high.
    pub eq: [f32; 7],
    pub fx: FxDto,
    /// Output gain the venue sets, dB: a level match for what the venue's own processing takes away.
    pub gain_db: f32,
    /// Suggested listening setup, shown as a hint (it does not change the spatial mode).
    pub best_on: &'static str,
}

struct Spec {
    name: &'static str,
    description: &'static str,
    measured_rt60_secs: f32,
    decay: f32,
    predelay: f32,
    damping: f32,
    early: f32,
    mix: f32,
    eq: [f32; 7],
    width: f32,
    best_on: &'static str,
}

const SPECS: [Spec; 9] = [
    Spec {
        name: "Concert Hall",
        description: "Long, warm decay with a gentle high-frequency roll-off and a wide stage",
        measured_rt60_secs: 1.9,
        decay: 2.4,
        predelay: 28.0,
        damping: 0.55,
        early: 0.6,
        mix: 0.22,
        eq: [1.5, 0.5, 0.0, 0.0, -0.5, -1.0, -1.5],
        width: 1.15,
        best_on: "Speakers or headphones",
    },
    Spec {
        name: "Opera House",
        description: "Shorter decay with clear early reflections that keep voices intelligible",
        measured_rt60_secs: 1.4,
        decay: 1.8,
        predelay: 22.0,
        damping: 0.5,
        early: 0.7,
        mix: 0.18,
        eq: [0.5, 0.0, 0.0, 0.5, 1.5, 0.5, -0.5],
        width: 1.1,
        best_on: "Speakers or headphones",
    },
    Spec {
        name: "Theatre",
        description: "Controlled room with strong early reflections and clear dialogue",
        measured_rt60_secs: 0.95,
        decay: 1.2,
        predelay: 15.0,
        damping: 0.45,
        early: 0.8,
        mix: 0.15,
        eq: [-1.0, -0.5, 0.0, 1.0, 2.0, 0.5, -1.0],
        width: 1.05,
        best_on: "Speakers or headphones",
    },
    Spec {
        name: "Cinema",
        description: "Tight, dry room with weighty lows, a wide image and gentle glue compression",
        measured_rt60_secs: 0.5,
        decay: 0.6,
        predelay: 8.0,
        damping: 0.35,
        early: 0.4,
        mix: 0.10,
        eq: [3.0, 1.0, -0.5, 0.0, 1.0, 1.0, 1.5],
        width: 1.25,
        best_on: "5.1 or 7.1 speakers; virtual 7.1 on headphones",
    },
    Spec {
        name: "Jazz Club",
        description: "Small, warm room with a close, intimate stage",
        measured_rt60_secs: 0.65,
        decay: 0.85,
        predelay: 10.0,
        damping: 0.6,
        early: 0.9,
        mix: 0.16,
        eq: [2.0, 1.0, 0.5, 0.0, -0.5, -1.5, -2.0],
        width: 0.9,
        best_on: "Speakers or headphones",
    },
    Spec {
        name: "Cathedral",
        description: "Very long, dark decay with a distant source",
        measured_rt60_secs: 5.2,
        decay: 6.4,
        predelay: 45.0,
        damping: 0.7,
        early: 0.3,
        mix: 0.30,
        eq: [1.0, 0.0, -1.0, -1.0, -1.0, -2.0, -3.0],
        width: 1.3,
        best_on: "Speakers or headphones",
    },
    Spec {
        name: "Stadium",
        description: "Big open space with a slap echo, punchy lows and bright top",
        measured_rt60_secs: 2.8,
        decay: 3.5,
        predelay: 35.0,
        damping: 0.45,
        early: 0.5,
        mix: 0.20,
        eq: [4.0, 0.0, -1.0, 0.0, 1.5, 2.0, 2.0],
        width: 1.4,
        best_on: "Speakers",
    },
    Spec {
        name: "Studio Dry",
        description: "Almost no room: a tight booth for checking the source itself",
        measured_rt60_secs: 0.3,
        decay: 0.35,
        predelay: 2.0,
        damping: 0.5,
        early: 0.3,
        mix: 0.08,
        eq: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        width: 1.0,
        best_on: "Speakers or headphones",
    },
    Spec {
        name: "Headphone Natural",
        description: "Light room plus crossfeed, so headphones sound less hard-panned",
        measured_rt60_secs: 0.85,
        decay: 1.1,
        predelay: 12.0,
        damping: 0.5,
        early: 0.6,
        mix: 0.12,
        eq: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        width: 1.0,
        best_on: "Headphones only",
    },
];

pub fn venues() -> Vec<Venue> {
    SPECS
        .iter()
        .map(|s| {
            let mut fx = FxDto::default();
            fx.reverb.enabled = true;
            fx.reverb.decay_secs = s.decay;
            fx.reverb.predelay_ms = s.predelay;
            fx.reverb.damping = s.damping;
            fx.reverb.early = s.early;
            fx.reverb.mix = s.mix;
            if s.width != 1.0 {
                fx.width.enabled = true;
                fx.width.width = s.width;
            }
            match s.name {
                "Cinema" => {
                    fx.comp.enabled = true;
                    fx.comp.threshold_db = -6.0;
                    fx.comp.ratio = 1.5;
                    fx.comp.attack_ms = 30.0;
                    fx.comp.release_ms = 300.0;
                    fx.comp.knee_db = 10.0;
                    fx.comp.makeup_db = 0.5;
                }
                "Stadium" => {
                    fx.comp.enabled = true;
                    fx.comp.threshold_db = -6.0;
                    fx.comp.ratio = 2.0;
                    fx.comp.attack_ms = 20.0;
                    fx.comp.release_ms = 200.0;
                    fx.comp.knee_db = 8.0;
                    fx.comp.makeup_db = 1.0;
                    fx.delay.enabled = true;
                    fx.delay.time_ms = 220.0;
                    fx.delay.feedback = 0.25;
                    fx.delay.mix = 0.12;
                }
                "Headphone Natural" => {
                    fx.crossfeed.enabled = true;
                    fx.crossfeed.level_db = -6.0;
                    fx.crossfeed.cutoff_hz = 700.0;
                }
                _ => {}
            }
            // The crossfeed keeps the low end at unity, which takes about 3.5 dB off everything above its cutoff, and that is where
            // loudness is heard (-2 to -3 LU on real music). The venue level-matches it with +2 dB on the output stage, where the
            // user can see it, rather than with a stage that is switched on only to add gain.
            let gain_db = if s.name == "Headphone Natural" {
                2.0
            } else {
                0.0
            };
            Venue {
                name: s.name,
                description: s.description,
                measured_rt60_secs: s.measured_rt60_secs,
                eq: s.eq,
                fx,
                gain_db,
                best_on: s.best_on,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_dsp::fx::FxChain;

    const RATE: u32 = 48000;

    /// RT60 from the impulse response of the venue's reverb alone (T20 extrapolated to 60 dB).
    fn measured_rt60(v: &Venue) -> f64 {
        let mut s = v.fx.to_settings();
        // Isolate the room: no other effect colours the measurement.
        let mut only = audio_dsp::fx::FxSettings::OFF;
        only.reverb = s.reverb;
        only.reverb.mix = 1.0;
        s = only;
        let secs = (v.measured_rt60_secs as f64 * 3.0 + 1.0).max(2.0);
        let mut ir = vec![0.0f32; (RATE as f64 * secs) as usize];
        ir[0] = 1.0;
        let mut fx = FxChain::new(RATE, 1, 4096);
        fx.set(&s);
        let mut warm = vec![0.0f32; 14400];
        fx.process(&mut warm);
        fx.process(&mut ir);
        let mut energy = vec![0.0f64; ir.len()];
        let mut acc = 0.0;
        for i in (0..ir.len()).rev() {
            acc += (ir[i] as f64).powi(2);
            energy[i] = acc;
        }
        let db = |i: usize| 10.0 * (energy[i] / energy[0]).log10();
        let t5 = (0..ir.len()).find(|&i| db(i) <= -5.0).unwrap();
        let t25 = (0..ir.len()).find(|&i| db(i) <= -25.0).unwrap();
        (t25 - t5) as f64 / RATE as f64 * 3.0
    }

    #[test]
    fn every_venue_is_valid_and_distinct() {
        let all = venues();
        assert_eq!(all.len(), 9);
        let mut names: Vec<_> = all.iter().map(|v| v.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 9);
        for v in &all {
            v.fx.validate()
                .unwrap_or_else(|e| panic!("{}: {e}", v.name));
            assert!(
                v.eq.iter().all(|g| g.abs() <= 6.0),
                "{}: EQ moves are moderate",
                v.name
            );
        }
    }

    #[test]
    fn declared_decay_times_match_what_the_reverb_actually_renders() {
        for v in venues() {
            let rt = measured_rt60(&v);
            println!(
                "{:<18} declared {:>4.1} s   measured {:>5.2} s",
                v.name, v.measured_rt60_secs, rt
            );
            assert!(
                (rt / v.measured_rt60_secs as f64 - 1.0).abs() < 0.15,
                "{}: declared {} s, measured {rt:.2} s",
                v.name,
                v.measured_rt60_secs
            );
        }
    }

    #[test]
    fn venues_are_ordered_by_size_as_a_listener_would_expect() {
        let rt = |n: &str| measured_rt60(venues().iter().find(|v| v.name == n).unwrap());
        assert!(rt("Studio Dry") < rt("Cinema"));
        assert!(rt("Cinema") < rt("Jazz Club"));
        assert!(rt("Jazz Club") < rt("Theatre"));
        assert!(rt("Theatre") < rt("Opera House"));
        assert!(rt("Opera House") < rt("Concert Hall"));
        assert!(rt("Concert Hall") < rt("Stadium"));
        assert!(rt("Stadium") < rt("Cathedral"));
    }

    /// Every venue on real programme material: the limiter ceiling must hold and nothing may go
    /// non-finite, and the loudness change is reported so a designer knows what a venue costs.
    #[test]
    fn every_venue_holds_the_ceiling_on_real_music() {
        use crate::dto::{BandDto, ParamsDto};
        use audio_graph::{GraphConfig, Mode};
        use audio_types::ChannelLayout;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Test Audio");
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .map(|d| {
                d.filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| p.is_file())
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        if files.is_empty() {
            assert!(
                std::env::var("VYOM_REQUIRE_TEST_AUDIO")
                    .map(|v| v != "1")
                    .unwrap_or(true),
                "Test Audio is missing"
            );
            return;
        }
        let kinds = [
            "lowShelf",
            "peaking",
            "peaking",
            "peaking",
            "peaking",
            "peaking",
            "highShelf",
        ];
        let freqs = [80.0, 200.0, 500.0, 1000.0, 2500.0, 6000.0, 12000.0];
        for path in files {
            let (full, _) = audio_decode::decode_file(&path).unwrap();
            // 25 s from the middle of the track (the loud part), to keep the run short.
            let rate = full.spec.sample_rate as usize;
            let ch = full.spec.channels;
            let start = (full.frames() / 2).min(full.frames().saturating_sub(25 * rate)) * ch;
            let end = (start + 25 * rate * ch).min(full.samples.len());
            let mut src = audio_types::AudioBuffer::new(full.spec);
            src.samples = full.samples[start..end].to_vec();
            let dry = audio_analysis::measure_loudness(
                &audio_export::render_offline(
                    &src,
                    GraphConfig::new(Mode::Bypass),
                    ChannelLayout::Stereo,
                )
                .unwrap(),
            );
            let short = path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .chars()
                .take(18)
                .collect::<String>();
            for v in venues() {
                let eq = (0..7)
                    .map(|i| BandDto {
                        kind: kinds[i].into(),
                        freq: freqs[i],
                        gain_db: v.eq[i] as f64,
                        q: if i == 0 || i == 6 { 0.71 } else { 1.0 },
                        enabled: true,
                    })
                    .collect();
                let params = ParamsDto {
                    eq_channels: vec![],
                    gain_db: v.gain_db,
                    limiter_enabled: true,
                    limiter_ceiling_db: -1.0,
                    bass_management: false,
                    eq,
                    fx: v.fx.clone(),
                    eq_solo: None,
                    eq_auto_gain: false,
                    downmix: Default::default(),
                }
                .to_params()
                .unwrap();
                let mut cfg = GraphConfig::new(Mode::Bypass);
                cfg.params = params;
                let out = audio_export::render_offline(&src, cfg, ChannelLayout::Stereo).unwrap();
                assert!(
                    out.samples.iter().all(|x| x.is_finite()),
                    "{short} / {}: non-finite",
                    v.name
                );
                let l = audio_analysis::measure_loudness(&out);
                println!("{short:<18} {:<18} loudness {:>6.1} LUFS ({:+.1} LU vs dry)   true peak {:>5.2} dBTP", v.name, l.integrated.unwrap_or(f64::NAN), l.integrated.unwrap_or(f64::NAN) - dry.integrated.unwrap_or(f64::NAN), l.true_peak_dbtp);
                let delta = l.integrated.unwrap() - dry.integrated.unwrap();
                assert!(delta.abs() <= 3.0, "{short} / {}: a venue must not change loudness by more than 3 LU (got {delta:+.1})", v.name);
                assert!(
                    l.true_peak_dbtp <= -0.9,
                    "{short} / {}: true peak {:.2} dBTP exceeds the -1 dBTP ceiling",
                    v.name,
                    l.true_peak_dbtp
                );
            }
        }
    }
}
