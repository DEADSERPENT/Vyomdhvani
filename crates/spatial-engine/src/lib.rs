//! The spatial engine as one crate: where the placement pieces meet.
//!
//! `audio-spatial` pans (VBAP) and renders beds to speaker arrays, `audio-upmix` makes surround from stereo,
//! `audio-hrtf` renders binaurally and `ambisonics` carries a scene independent of any speaker layout. This crate
//! adds the one thing none of them has: a **scene** of individual sources, each with its own position and gain,
//! rendered to a speaker array directly (VBAP) or through Ambisonics, with the listener able to turn. The
//! building blocks are re-exported so a caller needs only this crate.

pub use ambisonics;
pub use audio_hrtf::{
    current_hrtf, select_default_hrtf, select_sofa, BinauralOrbitParams, HrtfChoice,
};
pub use audio_spatial::vbap::{
    limit_true_peak, render_layout, Panner, RenderOptions, Role, Speaker,
};
pub use audio_upmix::{UpmixParams, Upmixer};

use ambisonics::{AmbiBuffer, Decoder, Weighting};
use audio_types::{AudioBuffer, AudioSpec};

/// One placed source: a mono signal at a position.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub name: String,
    pub audio: Vec<f32>,
    /// Degrees, clockwise from the front.
    pub azimuth_deg: f64,
    /// Degrees, up positive.
    pub elevation_deg: f64,
    pub gain_db: f32,
    pub mute: bool,
}

impl Source {
    pub fn new(name: &str, audio: Vec<f32>, azimuth_deg: f64, elevation_deg: f64) -> Self {
        Self {
            name: name.to_string(),
            audio,
            azimuth_deg,
            elevation_deg,
            gain_db: 0.0,
            mute: false,
        }
    }

    fn gain(&self) -> f32 {
        if self.mute {
            0.0
        } else {
            10f32.powf(self.gain_db / 20.0)
        }
    }
}

pub const MAX_SOURCES: usize = 256;

/// Sources placed around a listener.
#[derive(Clone, Debug)]
pub struct Scene {
    pub sample_rate: u32,
    pub sources: Vec<Source>,
    /// Which way the listener faces, degrees clockwise from the scene's front. Turning right makes the world
    /// swing to the left, so each source is rendered at its azimuth minus this.
    pub listener_yaw_deg: f64,
}

impl Scene {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            sources: Vec::new(),
            listener_yaw_deg: 0.0,
        }
    }

    fn validate(&self) -> Result<usize, String> {
        if self.sources.is_empty() {
            return Err("the scene has no sources".into());
        }
        if self.sources.len() > MAX_SOURCES {
            return Err(format!(
                "{} sources is more than the limit of {MAX_SOURCES}",
                self.sources.len()
            ));
        }
        for s in &self.sources {
            if !(s.azimuth_deg.is_finite() && s.elevation_deg.is_finite() && s.gain_db.is_finite())
            {
                return Err(format!(
                    "source '{}' has a non-finite position or gain",
                    s.name
                ));
            }
            if !(-90.0..=90.0).contains(&s.elevation_deg) {
                return Err(format!(
                    "source '{}': elevation must be within -90 to 90 degrees",
                    s.name
                ));
            }
        }
        Ok(self
            .sources
            .iter()
            .map(|s| s.audio.len())
            .max()
            .unwrap_or(0))
    }

    fn view_azimuth(&self, s: &Source) -> f64 {
        s.azimuth_deg - self.listener_yaw_deg
    }

    /// Render each source directly to the main speakers by amplitude panning, with each speaker's trim and mute.
    /// The result has `max(output) + 1` channels and no standard layout.
    pub fn render_speakers(&self, speakers: &[Speaker]) -> Result<AudioBuffer, String> {
        let frames = self.validate()?;
        let mains: Vec<&Speaker> = speakers.iter().filter(|s| s.role == Role::Main).collect();
        if mains.is_empty() {
            return Err("the layout needs at least one main speaker".into());
        }
        let panner = Panner::new(
            &mains
                .iter()
                .map(|s| (s.azimuth_deg, s.elevation_deg))
                .collect::<Vec<_>>(),
        )?;
        let channels = speakers.iter().map(|s| s.output).max().unwrap_or(0) + 1;
        let mut out = vec![0.0f32; frames * channels];
        for src in &self.sources {
            let g = src.gain();
            if g == 0.0 {
                continue;
            }
            let gains = panner.gains(self.view_azimuth(src), src.elevation_deg);
            for (spk, pg) in mains.iter().zip(&gains) {
                if spk.mute {
                    continue;
                }
                let k = g * *pg as f32 * 10f32.powf(spk.gain_db as f32 / 20.0);
                for (f, s) in src.audio.iter().enumerate() {
                    out[f * channels + spk.output] += s * k;
                }
            }
        }
        Ok(AudioBuffer {
            spec: AudioSpec {
                sample_rate: self.sample_rate,
                channels,
                layout: audio_types::ChannelLayout::from_channel_count(channels),
            },
            samples: out,
        })
    }

    /// Encode the whole scene to Ambisonics of `order`, with the listener's turn applied as a rotation.
    pub fn render_ambisonics(&self, order: usize) -> Result<AmbiBuffer, String> {
        let frames = self.validate()?;
        let mut scene = AmbiBuffer::silent(order, self.sample_rate, frames);
        for src in &self.sources {
            scene.add_mono(&src.audio, src.azimuth_deg, src.elevation_deg, src.gain());
        }
        if self.listener_yaw_deg != 0.0 {
            scene = ambisonics::rotate(
                &scene,
                &ambisonics::Rotation::clockwise_deg(-self.listener_yaw_deg),
            );
        }
        Ok(scene)
    }

    /// Render through Ambisonics to a speaker array: encode, rotate for the listener, decode to the main speakers.
    pub fn render_via_ambisonics(
        &self,
        order: usize,
        speakers: &[Speaker],
        weighting: Weighting,
    ) -> Result<AudioBuffer, String> {
        let scene = self.render_ambisonics(order)?;
        let mains: Vec<&Speaker> = speakers.iter().filter(|s| s.role == Role::Main).collect();
        let dec = Decoder::new(
            order,
            &mains
                .iter()
                .map(|s| (s.azimuth_deg, s.elevation_deg))
                .collect::<Vec<_>>(),
            weighting,
        )
        .ok_or("the layout needs at least one main speaker")?;
        let feeds = dec.decode(&scene);
        let channels = speakers.iter().map(|s| s.output).max().unwrap_or(0) + 1;
        let frames = scene.frames();
        let mut out = vec![0.0f32; frames * channels];
        for (i, spk) in mains.iter().enumerate() {
            if spk.mute {
                continue;
            }
            let k = 10f32.powf(spk.gain_db as f32 / 20.0);
            for f in 0..frames {
                out[f * channels + spk.output] += feeds[f * mains.len() + i] * k;
            }
        }
        Ok(AudioBuffer {
            spec: AudioSpec {
                sample_rate: self.sample_rate,
                channels,
                layout: audio_types::ChannelLayout::from_channel_count(channels),
            },
            samples: out,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spk(name: &str, az: f64, el: f64, out: usize) -> Speaker {
        Speaker {
            name: name.into(),
            azimuth_deg: az,
            elevation_deg: el,
            distance_m: 3.0,
            output: out,
            role: Role::Main,
            gain_db: 0.0,
            delay_ms: 0.0,
            mute: false,
        }
    }

    fn ring(n: usize) -> Vec<Speaker> {
        (0..n)
            .map(|i| {
                spk(
                    &format!("S{i}"),
                    -180.0 + i as f64 * 360.0 / n as f64,
                    0.0,
                    i,
                )
            })
            .collect()
    }

    fn tone(frames: usize) -> Vec<f32> {
        (0..frames).map(|i| (i as f32 * 0.07).sin() * 0.5).collect()
    }

    fn rms(buf: &AudioBuffer, ch: usize) -> f64 {
        let n = buf.spec.channels;
        (buf.samples
            .chunks_exact(n)
            .map(|f| (f[ch] as f64).powi(2))
            .sum::<f64>()
            / (buf.samples.len() / n) as f64)
            .sqrt()
    }

    fn loudest(buf: &AudioBuffer) -> usize {
        (0..buf.spec.channels)
            .max_by(|a, b| rms(buf, *a).total_cmp(&rms(buf, *b)))
            .unwrap()
    }

    #[test]
    fn a_source_at_a_speaker_plays_from_that_speaker_alone() {
        let spks = ring(8);
        for (k, s) in spks.iter().enumerate() {
            let mut scene = Scene::new(48000);
            scene
                .sources
                .push(Source::new("a", tone(480), s.azimuth_deg, 0.0));
            let out = scene.render_speakers(&spks).unwrap();
            assert_eq!(out.spec.channels, 8);
            assert_eq!(loudest(&out), k);
            for c in (0..8).filter(|c| *c != k) {
                assert!(
                    rms(&out, c) < 1e-4 * rms(&out, k),
                    "speaker {k}: leaks into {c}"
                );
            }
        }
    }

    #[test]
    fn between_two_speakers_the_power_is_shared_and_constant() {
        let spks = ring(4); // -180, -90, 0, 90
        let mut powers = Vec::new();
        for az in [0.0, 15.0, 45.0, 75.0, 90.0] {
            let mut scene = Scene::new(48000);
            scene.sources.push(Source::new("a", tone(960), az, 0.0));
            let out = scene.render_speakers(&spks).unwrap();
            powers.push((0..4).map(|c| rms(&out, c).powi(2)).sum::<f64>());
        }
        let (lo, hi) = (
            powers.iter().cloned().fold(f64::MAX, f64::min),
            powers.iter().cloned().fold(0.0, f64::max),
        );
        assert!(
            hi / lo < 1.01,
            "power varies by {} dB between positions",
            10.0 * (hi / lo).log10()
        );
    }

    #[test]
    fn sources_mix_linearly_and_gain_and_mute_apply() {
        let spks = ring(8);
        let a = Source::new("a", tone(480), spks[2].azimuth_deg, 0.0);
        let mut b = Source::new("b", tone(480), spks[6].azimuth_deg, 0.0);
        let one = |srcs: Vec<Source>| {
            let mut s = Scene::new(48000);
            s.sources = srcs;
            s.render_speakers(&spks).unwrap()
        };
        let both = one(vec![a.clone(), b.clone()]);
        let only_a = one(vec![a.clone()]);
        let only_b = one(vec![b.clone()]);
        assert!(both
            .samples
            .iter()
            .zip(only_a.samples.iter().zip(&only_b.samples))
            .all(|(x, (p, q))| (x - (p + q)).abs() < 1e-6));
        b.gain_db = -6.0206;
        let quiet = one(vec![b.clone()]);
        assert!((rms(&quiet, 6) / rms(&only_b, 6) - 0.5).abs() < 1e-3);
        b.mute = true;
        assert!(
            one(vec![a, b])
                .samples
                .iter()
                .zip(&only_a.samples)
                .all(|(x, y)| (x - y).abs() < 1e-7),
            "a muted source is silent"
        );
    }

    #[test]
    fn the_listener_turning_moves_the_world_the_other_way() {
        let spks = ring(8);
        let mut scene = Scene::new(48000);
        scene
            .sources
            .push(Source::new("front", tone(480), 0.0, 0.0));
        let ahead = loudest(&scene.render_speakers(&spks).unwrap());
        assert_eq!(spks[ahead].azimuth_deg, 0.0);
        scene.listener_yaw_deg = 90.0; // listener turns to face right: the source is now on their left
        let after = loudest(&scene.render_speakers(&spks).unwrap());
        assert_eq!(spks[after].azimuth_deg, -90.0);
    }

    #[test]
    fn per_speaker_trim_mute_and_unassigned_outputs_are_respected() {
        let mut spks = ring(4);
        spks[2].gain_db = -6.0206;
        let mut scene = Scene::new(48000);
        scene
            .sources
            .push(Source::new("a", tone(480), spks[2].azimuth_deg, 0.0));
        let half = scene.render_speakers(&spks).unwrap();
        let full = scene.render_speakers(&ring(4)).unwrap();
        assert!((rms(&half, 2) / rms(&full, 2) - 0.5).abs() < 1e-3);
        spks[2].mute = true;
        assert!(rms(&scene.render_speakers(&spks).unwrap(), 2) < 1e-9);
        let gapped = vec![spk("L", -30.0, 0.0, 0), spk("R", 30.0, 0.0, 5)];
        assert_eq!(
            scene.render_speakers(&gapped).unwrap().spec.channels,
            6,
            "outputs 1 to 4 exist and are silent"
        );
    }

    #[test]
    fn the_ambisonic_route_agrees_with_direct_panning_on_where_a_source_is() {
        let spks = ring(16);
        for az in [-170.0, -120.0, -60.0, -10.0, 0.0, 35.0, 80.0, 140.0] {
            let mut scene = Scene::new(48000);
            scene.sources.push(Source::new("a", tone(960), az, 0.0));
            let direct = scene.render_speakers(&spks).unwrap();
            let amb = scene
                .render_via_ambisonics(3, &spks, Weighting::MaxRe)
                .unwrap();
            let (d, a) = (loudest(&direct), loudest(&amb));
            let off = ((spks[d].azimuth_deg - spks[a].azimuth_deg + 540.0) % 360.0 - 180.0).abs();
            assert!(
                off <= 22.5,
                "{az} degrees: direct peaks at {} and Ambisonics at {} ({off} apart)",
                spks[d].azimuth_deg,
                spks[a].azimuth_deg
            );
        }
        // the listener's turn is applied in the Ambisonic scene too
        let mut scene = Scene::new(48000);
        scene
            .sources
            .push(Source::new("front", tone(960), 0.0, 0.0));
        scene.listener_yaw_deg = 90.0;
        let a = loudest(
            &scene
                .render_via_ambisonics(3, &spks, Weighting::MaxRe)
                .unwrap(),
        );
        assert!(
            (spks[a].azimuth_deg + 90.0).abs() <= 12.0,
            "peaks at {}",
            spks[a].azimuth_deg
        );
    }

    #[test]
    fn a_scene_encodes_to_ambisonics_with_the_expected_channels() {
        let mut scene = Scene::new(44100);
        scene.sources.push(Source::new("a", tone(100), 0.0, 0.0));
        let b = scene.render_ambisonics(2).unwrap();
        assert_eq!((b.channels(), b.frames(), b.sample_rate), (9, 100, 44100));
    }

    #[test]
    fn bad_scenes_are_refused_with_reasons() {
        let spks = ring(4);
        assert!(Scene::new(48000)
            .render_speakers(&spks)
            .unwrap_err()
            .contains("no sources"));
        let mut s = Scene::new(48000);
        s.sources.push(Source::new("x", tone(10), f64::NAN, 0.0));
        assert!(s.render_speakers(&spks).unwrap_err().contains("non-finite"));
        s.sources[0] = Source::new("y", tone(10), 0.0, 120.0);
        assert!(s.render_speakers(&spks).unwrap_err().contains("elevation"));
        s.sources[0] = Source::new("z", tone(10), 0.0, 0.0);
        assert!(s.render_speakers(&[]).is_err());
        let subs_only = vec![Speaker {
            role: Role::Sub,
            ..spk("sub", 0.0, 0.0, 0)
        }];
        assert!(s
            .render_speakers(&subs_only)
            .unwrap_err()
            .contains("main speaker"));
        s.sources = (0..MAX_SOURCES + 1)
            .map(|i| Source::new(&i.to_string(), vec![0.0; 4], 0.0, 0.0))
            .collect();
        assert!(s.render_speakers(&spks).unwrap_err().contains("limit"));
    }
}
