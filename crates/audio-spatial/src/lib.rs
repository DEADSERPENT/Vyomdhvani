//! 8D orbit effect. Stereo equal-power panning backend; the HRTF backend plugs in later
//! behind the same trajectory (blueprint sections 7.2 and 7.3).

pub mod layout_file;
pub mod model;
pub mod vbap;

use audio_types::AudioBuffer;
use std::f64::consts::{PI, SQRT_2};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitParams {
    /// Seconds per revolution (6-60).
    pub period_secs: f32,
    /// Wet/dry blend, 0..1.
    pub mix: f32,
    /// Lateral excursion, 0..1.
    pub depth: f32,
    /// Initial phase in radians.
    pub phase0: f32,
}

impl Default for OrbitParams {
    fn default() -> Self {
        Self {
            period_secs: 20.0,
            mix: 0.5,
            depth: 0.5,
            phase0: 0.0,
        }
    }
}

impl OrbitParams {
    pub fn clamped(self) -> Self {
        Self {
            period_secs: self.period_secs.clamp(6.0, 60.0),
            mix: self.mix.clamp(0.0, 1.0),
            depth: self.depth.clamp(0.0, 1.0),
            phase0: self.phase0,
        }
    }
}

/// Equal-power gains for azimuth `p` in [-1, 1], scaled so a centred source keeps unity gain.
#[inline]
pub fn equal_power_gains(p: f64) -> (f64, f64) {
    let a = (p.clamp(-1.0, 1.0) + 1.0) * PI / 4.0;
    (a.cos() * SQRT_2, a.sin() * SQRT_2)
}

/// Streaming orbit processor. `process` does not allocate.
pub struct OrbitProcessor {
    sample_rate: f64,
    target: OrbitParams,
    cur_period: f64,
    cur_mix: f64,
    cur_depth: f64,
    phase: f64,
    smooth: f64,
}

impl OrbitProcessor {
    pub fn new(sample_rate: u32, params: OrbitParams) -> Self {
        let p = params.clamped();
        Self {
            sample_rate: sample_rate as f64,
            target: p,
            cur_period: p.period_secs as f64,
            cur_mix: p.mix as f64,
            cur_depth: p.depth as f64,
            phase: p.phase0 as f64,
            // About 50 ms one-pole smoothing for parameter changes.
            smooth: 1.0 - (-1.0 / (0.05 * sample_rate as f64)).exp(),
        }
    }

    pub fn set_params(&mut self, params: OrbitParams) {
        self.target = params.clamped();
    }

    pub fn reset(&mut self) {
        self.phase = self.target.phase0 as f64;
    }

    /// Current orbit phase in radians (0 = front, increasing clockwise).
    pub fn phase(&self) -> f64 {
        self.phase
    }

    /// Process interleaved stereo in place.
    pub fn process(&mut self, interleaved: &mut [f32]) {
        for f in interleaved.as_chunks_mut::<2>().0 {
            self.cur_period += (self.target.period_secs as f64 - self.cur_period) * self.smooth;
            self.cur_mix += (self.target.mix as f64 - self.cur_mix) * self.smooth;
            self.cur_depth += (self.target.depth as f64 - self.cur_depth) * self.smooth;

            let p = self.cur_depth * self.phase.sin();
            let (gl, gr) = equal_power_gains(p);
            let (l, r) = (f[0] as f64, f[1] as f64);
            let m = 0.5 * (l + r);
            let s = 0.5 * (l - r);
            // Moving mid component plus the untouched side component.
            let wet_l = m * gl + s;
            let wet_r = m * gr - s;
            f[0] = (l + (wet_l - l) * self.cur_mix) as f32;
            f[1] = (r + (wet_r - r) * self.cur_mix) as f32;

            self.phase += 2.0 * PI / (self.cur_period * self.sample_rate);
            if self.phase > 2.0 * PI {
                self.phase -= 2.0 * PI;
            }
        }
    }
}

/// Offline convenience: render a whole stereo buffer.
pub fn render_orbit(input: &AudioBuffer, params: OrbitParams) -> Result<AudioBuffer, String> {
    if input.spec.channels != 2 {
        return Err(format!(
            "orbit requires stereo input, got {} channels",
            input.spec.channels
        ));
    }
    let mut out = input.clone();
    OrbitProcessor::new(input.spec.sample_rate, params).process(&mut out.samples);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_types::{AudioSpec, ChannelLayout};

    fn test_signal(n: usize) -> AudioBuffer {
        AudioBuffer {
            spec: AudioSpec::new(48000, ChannelLayout::Stereo),
            samples: (0..n * 2)
                .map(|i| ((i / 2) as f32 * 0.05).sin() * 0.5)
                .collect(),
        }
    }

    #[test]
    fn centre_gain_is_unity() {
        let (l, r) = equal_power_gains(0.0);
        assert!((l - 1.0).abs() < 1e-12 && (r - 1.0).abs() < 1e-12);
    }

    #[test]
    fn gains_are_equal_power() {
        for i in -10..=10 {
            let (l, r) = equal_power_gains(i as f64 / 10.0);
            assert!((l * l + r * r - 2.0).abs() < 1e-9);
        }
    }

    #[test]
    fn zero_mix_is_bit_identical() {
        let input = test_signal(4800);
        let out = render_orbit(
            &input,
            OrbitParams {
                mix: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(input.samples, out.samples);
    }

    #[test]
    fn deterministic_and_finite() {
        let input = test_signal(48000);
        let a = render_orbit(&input, OrbitParams::default()).unwrap();
        let b = render_orbit(&input, OrbitParams::default()).unwrap();
        assert_eq!(a.samples, b.samples);
        assert_eq!(a.non_finite_count(), 0);
    }

    #[test]
    fn param_jump_has_no_discontinuity() {
        let input = test_signal(48000);
        let mut p = OrbitProcessor::new(
            48000,
            OrbitParams {
                mix: 0.0,
                ..Default::default()
            },
        );
        let mut buf = input.samples.clone();
        let (a, b) = buf.split_at_mut(48000);
        p.process(a);
        p.set_params(OrbitParams {
            mix: 1.0,
            depth: 1.0,
            ..Default::default()
        });
        p.process(b);
        let seam = (buf[48000] - buf[47998]).abs();
        assert!(seam < 0.1, "seam step {seam}");
    }

    #[test]
    fn rejects_non_stereo() {
        let b = AudioBuffer {
            spec: AudioSpec::new(48000, ChannelLayout::Mono),
            samples: vec![0.0; 10],
        };
        assert!(render_orbit(&b, OrbitParams::default()).is_err());
    }
}
