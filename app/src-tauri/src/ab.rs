//! Loudness-matched A/B comparison.
//!
//! Comparing a processed signal with the original is only honest when both play at the same loudness:
//! a boost always sounds "better". This renders a stretch of the programme twice through the same
//! engine graph, once as set and once with the EQ, effects and gain off, measures both with the
//! BS.1770 meter and returns the gain that makes the raw version as loud as the processed one.
//! The spatial mode and bass management are the same in both, so only the chain differs. The limiter
//! is left out of both renders so peaks do not hide a level difference.

use audio_engine::{EqSettings, GraphParams, SpatialMode};
use audio_graph::GraphConfig;
use audio_types::{AudioBuffer, ChannelLayout};
use serde::Serialize;

/// How much of the programme is measured. Long enough for a stable integrated figure.
const WINDOW_SECS: f64 = 45.0;
/// Programmes longer than this are measured from 30 s in, to skip an intro.
const SKIP_INTRO_IF_LONGER_SECS: f64 = 90.0;
const INTRO_SECS: f64 = 30.0;
/// The compensation is limited to what the output gain control can apply.
pub const MAX_MATCH_DB: f64 = 24.0;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AbMatch {
    pub processed_lufs: f64,
    pub raw_lufs: f64,
    /// Gain to add to the raw version so it is as loud as the processed one (clamped to ±24 dB).
    pub match_db: f64,
    /// Seconds of programme that were measured.
    pub measured_secs: f64,
}

/// The measured stretch of `src`: up to 45 s, from 30 s in when the programme is long.
pub fn window(src: &AudioBuffer) -> AudioBuffer {
    let rate = src.spec.sample_rate as f64;
    let ch = src.spec.channels.max(1);
    let frames = src.samples.len() / ch;
    let start = if frames as f64 / rate > SKIP_INTRO_IF_LONGER_SECS {
        (INTRO_SECS * rate) as usize
    } else {
        0
    };
    let len = ((WINDOW_SECS * rate) as usize).min(frames - start);
    AudioBuffer {
        spec: src.spec,
        samples: src.samples[start * ch..(start + len) * ch].to_vec(),
    }
}

fn raw_params(p: &GraphParams) -> GraphParams {
    GraphParams {
        gain_db: 0.0,
        eq: EqSettings::FLAT,
        fx: audio_dsp::fx::FxSettings::OFF,
        limiter_enabled: false,
        ..*p
    }
}

pub fn measure_match(
    src: &AudioBuffer,
    mode: SpatialMode,
    layout: ChannelLayout,
    params: GraphParams,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<AbMatch, String> {
    let win = window(src);
    if win.samples.is_empty() {
        return Err("there is no audio to measure".into());
    }
    let render = |p: GraphParams| -> Result<f64, String> {
        let mut cfg = GraphConfig::new(mode);
        cfg.params = GraphParams {
            limiter_enabled: false,
            ..p
        };
        let out = audio_export::render_offline_ctl(&win, cfg, layout, cancel, &mut |_| {})
            .map_err(|e| e.to_string())?;
        audio_analysis::measure_loudness(&out)
            .integrated
            .ok_or_else(|| {
                "the programme is too quiet or too short to measure loudness".to_string()
            })
    };
    let processed_lufs = render(params)?;
    let raw_lufs = render(raw_params(&params))?;
    Ok(AbMatch {
        processed_lufs,
        raw_lufs,
        match_db: (processed_lufs - raw_lufs).clamp(-MAX_MATCH_DB, MAX_MATCH_DB),
        measured_secs: win.samples.len() as f64
            / win.spec.channels.max(1) as f64
            / win.spec.sample_rate as f64,
    })
}

/// The gain that makes the untouched programme as loud as `mode` makes it, so a spatial mode can be compared with the
/// original by what it does rather than by how loud it is. The sound settings are the same in both.
pub fn measure_mode_match(
    src: &AudioBuffer,
    mode: SpatialMode,
    layout: ChannelLayout,
    bypass_layout: ChannelLayout,
    params: GraphParams,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<AbMatch, String> {
    let win = window(src);
    if win.samples.is_empty() {
        return Err("there is no audio to measure".into());
    }
    let render = |mode: SpatialMode, layout: ChannelLayout| -> Result<f64, String> {
        let mut cfg = GraphConfig::new(mode);
        cfg.params = GraphParams {
            limiter_enabled: false,
            ..params
        };
        let out = audio_export::render_offline_ctl(&win, cfg, layout, cancel, &mut |_| {})
            .map_err(|e| e.to_string())?;
        audio_analysis::measure_loudness(&out)
            .integrated
            .ok_or_else(|| {
                "the programme is too quiet or too short to measure loudness".to_string()
            })
    };
    let processed_lufs = render(mode, layout)?;
    let raw_lufs = render(SpatialMode::Bypass, bypass_layout)?;
    Ok(AbMatch {
        processed_lufs,
        raw_lufs,
        match_db: (processed_lufs - raw_lufs).clamp(-MAX_MATCH_DB, MAX_MATCH_DB),
        measured_secs: win.samples.len() as f64
            / win.spec.channels.max(1) as f64
            / win.spec.sample_rate as f64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn music_like(secs: f64) -> AudioBuffer {
        audio_diagnostics::pink_noise(48000, secs, 0.2, 2)
    }

    fn stereo_params(f: impl FnOnce(&mut GraphParams)) -> GraphParams {
        let mut p = GraphParams::default();
        f(&mut p);
        p
    }

    #[test]
    fn a_plain_gain_change_is_matched_by_exactly_that_gain() {
        let cancel = AtomicBool::new(false);
        let src = music_like(6.0);
        for gain in [6.0f32, -9.0, 0.0] {
            let r = measure_match(
                &src,
                SpatialMode::Bypass,
                ChannelLayout::Stereo,
                stereo_params(|p| p.gain_db = gain),
                &cancel,
            )
            .unwrap();
            assert!(
                (r.match_db - gain as f64).abs() < 0.05,
                "gain {gain}: matched by {}",
                r.match_db
            );
        }
    }

    #[test]
    fn nothing_on_means_no_compensation() {
        let cancel = AtomicBool::new(false);
        let r = measure_match(
            &music_like(5.0),
            SpatialMode::Bypass,
            ChannelLayout::Stereo,
            GraphParams::default(),
            &cancel,
        )
        .unwrap();
        assert!(r.match_db.abs() < 0.01, "{}", r.match_db);
        assert_eq!(r.processed_lufs, r.raw_lufs);
    }

    #[test]
    fn an_eq_boost_raises_the_measured_loudness_by_less_than_its_peak_gain() {
        use audio_dsp::{BandKind, EqBand};
        let cancel = AtomicBool::new(false);
        let eq = EqSettings::from_bands(&[EqBand {
            kind: BandKind::LowShelf,
            freq: 120.0,
            gain_db: 6.0,
            q: 0.71,
        }]);
        let r = measure_match(
            &music_like(8.0),
            SpatialMode::Bypass,
            ChannelLayout::Stereo,
            stereo_params(|p| p.eq = eq),
            &cancel,
        )
        .unwrap();
        assert!(
            r.match_db > 0.3 && r.match_db < 6.0,
            "a low shelf of +6 dB on broadband noise adds between 0 and 6 LU, got {}",
            r.match_db
        );
    }

    #[test]
    fn effects_are_part_of_what_is_matched() {
        let cancel = AtomicBool::new(false);
        let mut fx = audio_dsp::fx::FxSettings::OFF;
        fx.sat.enabled = true;
        fx.sat.drive_db = 24.0;
        let r = measure_match(
            &music_like(6.0),
            SpatialMode::Bypass,
            ChannelLayout::Stereo,
            stereo_params(|p| p.fx = fx),
            &cancel,
        )
        .unwrap();
        assert!(
            r.match_db.abs() > 0.2,
            "heavy saturation changes loudness, got {}",
            r.match_db
        );
    }

    #[test]
    fn long_programmes_are_measured_from_after_the_intro_and_capped() {
        let rate = 8000u32;
        let spec = audio_types::AudioSpec::new(rate, ChannelLayout::Stereo);
        let secs = 200usize;
        let src = AudioBuffer {
            spec,
            samples: vec![0.1; rate as usize * secs * 2],
        };
        let w = window(&src);
        assert_eq!(w.samples.len() / 2, (WINDOW_SECS * rate as f64) as usize);
        let short = AudioBuffer {
            spec,
            samples: vec![0.1; rate as usize * 10 * 2],
        };
        assert_eq!(window(&short).samples.len(), short.samples.len());
    }

    #[test]
    fn silence_is_reported_not_guessed() {
        let cancel = AtomicBool::new(false);
        let spec = audio_types::AudioSpec::new(48000, ChannelLayout::Stereo);
        let silent = AudioBuffer {
            spec,
            samples: vec![0.0; 48000 * 3 * 2],
        };
        assert!(measure_match(
            &silent,
            SpatialMode::Bypass,
            ChannelLayout::Stereo,
            GraphParams::default(),
            &cancel
        )
        .is_err());
    }

    #[test]
    fn auto_gain_makes_an_eq_boost_measure_as_loud_as_the_original_on_pink_noise() {
        use crate::dto::{BandDto, FxDto, ParamsDto};
        let cancel = AtomicBool::new(false);
        let params = |auto: bool, gain: f64| ParamsDto {
            eq_channels: vec![],
            gain_db: 0.0,
            limiter_enabled: false,
            limiter_ceiling_db: -1.0,
            bass_management: false,
            eq: vec![
                BandDto {
                    kind: "lowShelf".into(),
                    freq: 120.0,
                    gain_db: gain,
                    q: 0.71,
                    enabled: true,
                },
                BandDto {
                    kind: "peaking".into(),
                    freq: 3000.0,
                    gain_db: gain,
                    q: 0.7,
                    enabled: true,
                },
            ],
            fx: FxDto::default(),
            eq_solo: None,
            eq_auto_gain: auto,
            downmix: Default::default(),
        };
        let src = music_like(10.0);
        let measure = |p: ParamsDto| {
            measure_match(
                &src,
                SpatialMode::Bypass,
                ChannelLayout::Stereo,
                p.to_params().unwrap(),
                &cancel,
            )
            .unwrap()
        };
        let without = measure(params(false, 6.0));
        let with = measure(params(true, 6.0));
        assert!(
            without.match_db > 1.0,
            "a +6 dB shelf and bell is clearly louder: {}",
            without.match_db
        );
        assert!(
            with.match_db.abs() < 0.5,
            "with auto-gain the loudness difference is {} LU",
            with.match_db
        );
        let cut = measure(params(true, -6.0));
        assert!(
            cut.match_db.abs() < 0.5,
            "and for a cut: {} LU",
            cut.match_db
        );
        // A bypassed band does not count, and soloing turns auto-gain off (the solo is a listening aid).
        let mut p = params(true, 6.0);
        for b in &mut p.eq {
            b.enabled = false;
        }
        assert!(measure(p).match_db.abs() < 0.01);
        let mut p = params(true, 6.0);
        p.eq_solo = Some(0);
        assert_eq!(p.to_params().unwrap().gain_db, 0.0);
    }
}
