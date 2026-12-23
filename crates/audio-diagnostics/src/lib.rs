//! Deterministic test signals and numerical metrics (blueprint section 10).

pub mod measure;

use audio_types::{AudioBuffer, AudioSpec, ChannelLayout, SpeakerPosition};
use std::f64::consts::PI;

fn mono_to_buffer(rate: u32, mono: Vec<f32>, channels: usize) -> AudioBuffer {
    let mut samples = Vec::with_capacity(mono.len() * channels);
    for s in mono {
        for _ in 0..channels {
            samples.push(s);
        }
    }
    AudioBuffer {
        spec: AudioSpec {
            sample_rate: rate,
            channels,
            layout: ChannelLayout::from_channel_count(channels),
        },
        samples,
    }
}

pub fn silence(rate: u32, secs: f64, channels: usize) -> AudioBuffer {
    mono_to_buffer(rate, vec![0.0; (secs * rate as f64) as usize], channels)
}

pub fn sine(rate: u32, secs: f64, freq: f64, amp: f32, channels: usize) -> AudioBuffer {
    let n = (secs * rate as f64) as usize;
    let v = (0..n)
        .map(|i| (amp as f64 * (2.0 * PI * freq * i as f64 / rate as f64).sin()) as f32)
        .collect();
    mono_to_buffer(rate, v, channels)
}

pub fn impulse(rate: u32, secs: f64, channels: usize) -> AudioBuffer {
    let n = ((secs * rate as f64) as usize).max(1);
    let mut v = vec![0.0; n];
    v[0] = 1.0;
    mono_to_buffer(rate, v, channels)
}

/// Logarithmic sweep f0 -> f1 over `secs`.
pub fn log_sweep(rate: u32, secs: f64, f0: f64, f1: f64, amp: f32, channels: usize) -> AudioBuffer {
    let n = (secs * rate as f64) as usize;
    let k = (f1 / f0).ln();
    let v = (0..n)
        .map(|i| {
            let t = i as f64 / rate as f64;
            let phase = 2.0 * PI * f0 * secs / k * ((t / secs * k).exp() - 1.0);
            (amp as f64 * phase.sin()) as f32
        })
        .collect();
    mono_to_buffer(rate, v, channels)
}

struct XorShift(u64);
impl XorShift {
    fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

/// Deterministic white noise (fixed seed).
pub fn white_noise(rate: u32, secs: f64, amp: f32, channels: usize) -> AudioBuffer {
    let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
    let n = (secs * rate as f64) as usize;
    mono_to_buffer(
        rate,
        (0..n).map(|_| rng.next_f32() * amp).collect(),
        channels,
    )
}

/// Deterministic pink noise (Paul Kellet filter).
pub fn pink_noise(rate: u32, secs: f64, amp: f32, channels: usize) -> AudioBuffer {
    let mut rng = XorShift(0xD1B5_4A32_D192_ED03);
    let (mut b0, mut b1, mut b2, mut b3, mut b4, mut b5, mut b6) =
        (0f32, 0f32, 0f32, 0f32, 0f32, 0f32, 0f32);
    let n = (secs * rate as f64) as usize;
    let v = (0..n)
        .map(|_| {
            let w = rng.next_f32();
            b0 = 0.99886 * b0 + w * 0.0555179;
            b1 = 0.99332 * b1 + w * 0.0750759;
            b2 = 0.96900 * b2 + w * 0.153_852;
            b3 = 0.86650 * b3 + w * 0.3104856;
            b4 = 0.55000 * b4 + w * 0.5329522;
            b5 = -0.7616 * b5 - w * 0.0168980;
            let p = b0 + b1 + b2 + b3 + b4 + b5 + b6 + w * 0.5362;
            b6 = w * 0.115926;
            p * 0.11 * amp
        })
        .collect();
    mono_to_buffer(rate, v, channels)
}

/// Stereo fixture where L and R use independent frequencies (0 Hz = silent).
pub fn stereo_tones(rate: u32, secs: f64, left_hz: f64, right_hz: f64, amp: f32) -> AudioBuffer {
    let n = (secs * rate as f64) as usize;
    let tone = |f: f64, i: usize| {
        if f == 0.0 {
            0.0
        } else {
            (amp as f64 * (2.0 * PI * f * i as f64 / rate as f64).sin()) as f32
        }
    };
    let mut samples = Vec::with_capacity(n * 2);
    for i in 0..n {
        samples.push(tone(left_hz, i));
        samples.push(tone(right_hz, i));
    }
    AudioBuffer {
        spec: AudioSpec::new(rate, ChannelLayout::Stereo),
        samples,
    }
}

/// Phase-inverted stereo (L = -R) fixture.
pub fn phase_inverted(rate: u32, secs: f64, freq: f64, amp: f32) -> AudioBuffer {
    let mut b = stereo_tones(rate, secs, freq, freq, amp);
    for f in b.samples.as_chunks_mut::<2>().0 {
        f[1] = -f[0];
    }
    b
}

/// Identification tone per logical channel (blueprint section 10.3).
pub fn channel_tone_hz(p: SpeakerPosition) -> f64 {
    match p {
        SpeakerPosition::FrontLeft => 400.0,
        SpeakerPosition::FrontRight => 500.0,
        SpeakerPosition::FrontCenter => 600.0,
        SpeakerPosition::Lfe => 80.0,
        SpeakerPosition::BackLeft => 700.0,
        SpeakerPosition::BackRight => 800.0,
        SpeakerPosition::SideLeft => 900.0,
        SpeakerPosition::SideRight => 1000.0,
        SpeakerPosition::FrontLeftOfCenter => 1100.0,
        SpeakerPosition::FrontRightOfCenter => 1200.0,
        SpeakerPosition::TopFrontLeft => 1300.0,
        SpeakerPosition::TopFrontRight => 1400.0,
        SpeakerPosition::TopBackLeft => 1500.0,
        SpeakerPosition::TopBackRight => 1600.0,
    }
}

/// Sequential per-channel ID signal: each channel plays its tone alone for `secs_each`,
/// with a short fade to avoid clicks. Level is deliberately low (-30 dBFS).
pub fn channel_id(rate: u32, layout: ChannelLayout, secs_each: f64) -> AudioBuffer {
    let amp = 0.0316_f64;
    let seg = (secs_each * rate as f64) as usize;
    let ch = layout.channel_count();
    let fade = ((0.01 * rate as f64) as usize).max(1);
    let mut samples = vec![0.0f32; seg * ch * ch];
    for (c, pos) in layout.positions().iter().enumerate() {
        let f = channel_tone_hz(*pos);
        // The LFE test is time-limited to 1 s.
        let len = if *pos == SpeakerPosition::Lfe {
            seg.min(rate as usize)
        } else {
            seg
        };
        for i in 0..len {
            let env = (i.min(len - 1 - i).min(fade) as f64 / fade as f64).min(1.0);
            let v = amp * env * (2.0 * PI * f * i as f64 / rate as f64).sin();
            samples[(c * seg + i) * ch + c] = v as f32;
        }
    }
    AudioBuffer {
        spec: AudioSpec::new(rate, layout),
        samples,
    }
}

#[derive(Clone, Debug)]
pub struct ChannelMetrics {
    pub rms: f64,
    pub peak: f64,
    pub dc: f64,
}

#[derive(Clone, Debug)]
pub struct Metrics {
    pub frames: usize,
    pub non_finite: usize,
    pub channels: Vec<ChannelMetrics>,
}

pub fn dbfs(x: f64) -> f64 {
    if x <= 0.0 {
        f64::NEG_INFINITY
    } else {
        20.0 * x.log10()
    }
}

pub fn measure(buf: &AudioBuffer) -> Metrics {
    let ch = buf.spec.channels;
    let frames = buf.frames();
    let mut sum = vec![0.0f64; ch];
    let mut sq = vec![0.0f64; ch];
    let mut peak = vec![0.0f64; ch];
    let mut non_finite = 0;
    for f in buf.samples.chunks_exact(ch) {
        for (c, &s) in f.iter().enumerate() {
            if !s.is_finite() {
                non_finite += 1;
                continue;
            }
            let s = s as f64;
            sum[c] += s;
            sq[c] += s * s;
            peak[c] = peak[c].max(s.abs());
        }
    }
    let n = frames.max(1) as f64;
    Metrics {
        frames,
        non_finite,
        channels: (0..ch)
            .map(|c| ChannelMetrics {
                rms: (sq[c] / n).sqrt(),
                peak: peak[c],
                dc: sum[c] / n,
            })
            .collect(),
    }
}

/// Pearson-style correlation between channels `a` and `b` (-1..1); 0 if either is silent.
pub fn correlation(buf: &AudioBuffer, a: usize, b: usize) -> f64 {
    let ch = buf.spec.channels;
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for f in buf.samples.chunks_exact(ch) {
        let (x, y) = (f[a] as f64, f[b] as f64);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    if aa == 0.0 || bb == 0.0 {
        0.0
    } else {
        ab / (aa * bb).sqrt()
    }
}

/// Inter-sample (true) peak estimate per channel using 4x oversampling with a 32-tap
/// Blackman-windowed sinc interpolator. Measured error on the fs/4 worst case is under 0.1 dB.
pub fn true_peak(buf: &AudioBuffer) -> Vec<f64> {
    const TAPS: usize = 16; // samples each side
    const WIDTH: usize = 2 * TAPS;
    const PHASES: usize = 4;
    let ch = buf.spec.channels;
    let frames = buf.frames();

    // Interpolation kernels for the three in-between phases (phase 0 is the sample itself).
    let mut kernels = [[0.0f32; WIDTH]; PHASES];
    for (p, k) in kernels.iter_mut().enumerate().skip(1) {
        let frac = p as f64 / PHASES as f64;
        for (i, tap) in k.iter_mut().enumerate() {
            let x = (i as f64 - TAPS as f64 + 1.0) - frac; // distance from the interpolation point
            let sinc = if x.abs() < 1e-12 {
                1.0
            } else {
                (PI * x).sin() / (PI * x)
            };
            let t = PI * x / TAPS as f64;
            let w = 0.42 + 0.5 * t.cos() + 0.08 * (2.0 * t).cos();
            *tap = (sinc * w) as f32;
        }
    }

    let mut peaks = vec![0.0f64; ch];
    // De-interleave each channel once into a zero-padded buffer so the inner loop is a fixed-width,
    // branch-free dot product that the compiler can vectorise.
    let mut x = vec![0.0f32; frames + 2 * TAPS];
    for (c, peak) in peaks.iter_mut().enumerate() {
        x.fill(0.0);
        for (n, frame) in buf.samples.chunks_exact(ch).enumerate() {
            x[TAPS + n] = frame[c];
        }
        let mut best = 0.0f32;
        for n in 0..frames {
            best = best.max(x[TAPS + n].abs());
            let win: &[f32; WIDTH] = x[n + 1..n + 1 + WIDTH].try_into().expect("window width");
            for k in &kernels[1..] {
                let mut acc = 0.0f32;
                for i in 0..WIDTH {
                    acc += win[i] * k[i];
                }
                best = best.max(acc.abs());
            }
        }
        *peak = best as f64;
    }
    peaks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn true_peak_finds_intersample_overshoot() {
        // fs/4 sine at 45 degrees: every sample sits at +-0.707 but the waveform reaches 1.0.
        let n = 4000;
        // Faded in/out: an abruptly truncated sine would genuinely overshoot at its edges (Gibbs).
        let fade = 400.0;
        let samples: Vec<f32> = (0..n)
            .map(|i| {
                let env = ((i as f64).min((n - 1 - i) as f64) / fade).min(1.0);
                let env = 0.5 - 0.5 * (PI * env).cos();
                (env * (2.0 * PI * 0.25 * i as f64 + PI / 4.0).sin()) as f32
            })
            .collect();
        let b = AudioBuffer {
            spec: AudioSpec {
                sample_rate: 48000,
                channels: 1,
                layout: Some(ChannelLayout::Mono),
            },
            samples,
        };
        assert!(
            (measure(&b).channels[0].peak - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-3,
            "sample peak should sit at 0.707"
        );
        let tp = true_peak(&b)[0];
        assert!(tp > 0.995 && tp < 1.005, "true peak {tp}");
    }

    #[test]
    fn sine_rms_is_amp_over_sqrt2() {
        let m = measure(&sine(48000, 1.0, 1000.0, 0.5, 1));
        assert!((m.channels[0].rms - 0.5 / 2f64.sqrt()).abs() < 1e-3);
    }

    #[test]
    fn noise_is_deterministic_and_finite() {
        let a = pink_noise(48000, 0.5, 0.5, 2);
        let b = pink_noise(48000, 0.5, 0.5, 2);
        assert_eq!(a.samples, b.samples);
        assert_eq!(measure(&a).non_finite, 0);
    }

    #[test]
    fn channel_id_isolates_channels() {
        let b = channel_id(48000, ChannelLayout::Surround51, 0.2);
        let ch = 6;
        let seg = b.frames() / ch;
        for c in 0..ch {
            for (i, f) in b.samples.chunks_exact(ch).enumerate() {
                if i / seg != c {
                    assert_eq!(f[c], 0.0, "channel {c} leaked in segment {}", i / seg);
                }
            }
        }
    }

    #[test]
    fn phase_inverted_correlates_negative() {
        assert!(correlation(&phase_inverted(48000, 0.5, 440.0, 0.5), 0, 1) < -0.999);
    }
}
