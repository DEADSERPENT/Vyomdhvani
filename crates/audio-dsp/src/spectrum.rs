//! Live spectrum for the EQ display.
//!
//! The render thread writes mono samples into a lock-free ring (`SpectrumTap`); the UI thread copies the
//! ring, windows it and turns it into a log-spaced band spectrum in dBFS. Nothing here blocks or
//! allocates on the audio thread. The analysis is calibrated: a full-scale sine reads 0 dB at its
//! frequency (Hann window, coherent gain 0.5).

use std::f64::consts::PI;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Samples kept per tap and analysed per frame. 4096 at 48 kHz is 85 ms, 11.7 Hz per bin.
pub const FFT_LEN: usize = 4096;
/// Number of log-spaced bands returned to the UI.
pub const BANDS: usize = 128;
pub const LOW_HZ: f64 = 20.0;
pub const HIGH_HZ: f64 = 20000.0;
/// What an empty band reads.
pub const FLOOR_DB: f32 = -120.0;

/// Single-writer ring of mono samples. The writer stores float bit patterns with relaxed atomics, the
/// reader copies without locking; a block being written while it is read only blurs one frame of a display.
pub struct SpectrumTap {
    buf: Vec<AtomicU32>,
    pos: AtomicUsize,
}

impl SpectrumTap {
    pub fn new() -> Self {
        Self {
            buf: (0..FFT_LEN).map(|_| AtomicU32::new(0)).collect(),
            pos: AtomicUsize::new(0),
        }
    }

    /// Render thread: add a block of interleaved audio as the mean of its channels.
    pub fn push(&self, interleaved: &[f32], channels: usize) {
        if channels == 0 {
            return;
        }
        let start = self.pos.load(Ordering::Relaxed);
        let inv = 1.0 / channels as f32;
        let mut n = 0usize;
        for frame in interleaved.chunks_exact(channels) {
            let mono: f32 = frame.iter().sum::<f32>() * inv;
            self.buf[(start + n) % FFT_LEN].store(mono.to_bits(), Ordering::Relaxed);
            n += 1;
        }
        self.pos.store(start.wrapping_add(n), Ordering::Release);
    }

    /// Render thread: add one channel of a block of interleaved audio (the left or right of a stereo scope).
    pub fn push_channel(&self, interleaved: &[f32], channels: usize, channel: usize) {
        if channels == 0 || channel >= channels {
            return;
        }
        let start = self.pos.load(Ordering::Relaxed);
        let mut n = 0usize;
        for frame in interleaved.chunks_exact(channels) {
            self.buf[(start + n) % FFT_LEN].store(frame[channel].to_bits(), Ordering::Relaxed);
            n += 1;
        }
        self.pos.store(start.wrapping_add(n), Ordering::Release);
    }

    /// UI thread: the most recent `FFT_LEN` samples, oldest first.
    pub fn snapshot(&self) -> Vec<f32> {
        let end = self.pos.load(Ordering::Acquire);
        (0..FFT_LEN)
            .map(|i| {
                f32::from_bits(self.buf[(end.wrapping_add(i)) % FFT_LEN].load(Ordering::Relaxed))
            })
            .collect()
    }
}

impl Default for SpectrumTap {
    fn default() -> Self {
        Self::new()
    }
}

/// In-place radix-2 FFT. `re.len()` must be a power of two.
pub fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
}

/// Centre frequencies of the returned bands (log-spaced, 20 Hz to the lower of 20 kHz and 0.45 of the rate).
pub fn band_centres(sample_rate: u32) -> Vec<f32> {
    let hi = HIGH_HZ.min(sample_rate as f64 * 0.45);
    (0..BANDS)
        .map(|i| (LOW_HZ * (hi / LOW_HZ).powf(i as f64 / (BANDS - 1) as f64)) as f32)
        .collect()
}

/// Log-spaced band spectrum of `samples` (length `FFT_LEN`) in dBFS, 0 dB being a full-scale sine.
pub fn analyse(samples: &[f32], sample_rate: u32) -> Vec<f32> {
    if samples.len() != FFT_LEN || sample_rate == 0 {
        return vec![FLOOR_DB; BANDS];
    }
    let mut re: Vec<f64> = samples
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / FFT_LEN as f64).cos();
            if s.is_finite() {
                *s as f64 * w
            } else {
                0.0
            }
        })
        .collect();
    let mut im = vec![0.0f64; FFT_LEN];
    fft(&mut re, &mut im);
    // Amplitude of a sine of peak A is A * N / 4 under a Hann window.
    let bins: Vec<f64> = (0..=FFT_LEN / 2)
        .map(|k| (re[k].hypot(im[k]) * 4.0 / FFT_LEN as f64).max(1e-9))
        .collect();
    let db = |a: f64| (20.0 * a.log10()).max(FLOOR_DB as f64);
    let bin_hz = sample_rate as f64 / FFT_LEN as f64;
    let centres = band_centres(sample_rate);
    let ratio = (centres[BANDS - 1] as f64 / centres[0] as f64).powf(1.0 / (BANDS - 1) as f64);
    centres
        .iter()
        .map(|&c| {
            let c = c as f64;
            let (lo, hi) = (c / ratio.sqrt() / bin_hz, c * ratio.sqrt() / bin_hz);
            let (a, b) = (lo.ceil() as usize, (hi.floor() as usize).min(FFT_LEN / 2));
            if b >= a && a >= 1 {
                // The band spans whole bins: its level is the strongest of them.
                db(bins[a..=b].iter().cloned().fold(0.0, f64::max)) as f32
            } else {
                // Narrower than a bin (low frequencies): interpolate between the neighbours.
                let p = (c / bin_hz).clamp(1.0, (FFT_LEN / 2 - 1) as f64);
                let (i, f) = (p.floor() as usize, p.fract());
                (db(bins[i]) * (1.0 - f) + db(bins[i + 1]) * f) as f32
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f64, amp: f64, rate: u32) -> Vec<f32> {
        (0..FFT_LEN)
            .map(|i| (amp * (2.0 * PI * freq * i as f64 / rate as f64).sin()) as f32)
            .collect()
    }

    fn peak_band(spec: &[f32]) -> (usize, f32) {
        spec.iter()
            .cloned()
            .enumerate()
            .fold((0, f32::MIN), |m, (i, v)| if v > m.1 { (i, v) } else { m })
    }

    #[test]
    fn fft_matches_a_direct_dft() {
        let n = 64;
        let x: Vec<f64> = (0..n).map(|i| ((i * 7 % 13) as f64 - 6.0) * 0.1).collect();
        let (mut re, mut im) = (x.clone(), vec![0.0; n]);
        fft(&mut re, &mut im);
        for k in 0..n {
            let (mut dr, mut di) = (0.0, 0.0);
            for (t, v) in x.iter().enumerate() {
                let a = -2.0 * PI * (k * t) as f64 / n as f64;
                dr += v * a.cos();
                di += v * a.sin();
            }
            assert!(
                (re[k] - dr).abs() < 1e-9 && (im[k] - di).abs() < 1e-9,
                "bin {k}"
            );
        }
    }

    #[test]
    fn a_full_scale_sine_reads_zero_db_at_its_frequency() {
        for (f, amp, want) in [
            (1000.0, 1.0, 0.0f32),
            (1000.0, 0.5, -6.02),
            (4000.0, 0.1, -20.0),
            (150.0, 0.25, -12.04),
        ] {
            let spec = analyse(&sine(f, amp, 48000), 48000);
            let (i, v) = peak_band(&spec);
            let centre = band_centres(48000)[i] as f64;
            assert!(
                (centre / f).log2().abs() < 0.12,
                "{f} Hz peaks at {centre} Hz"
            );
            assert!(
                (v - want).abs() < 1.0,
                "{f} Hz at {amp}: {v} dB, want {want}"
            );
        }
    }

    #[test]
    fn silence_and_garbage_are_safe() {
        assert!(analyse(&vec![0.0; FFT_LEN], 48000)
            .iter()
            .all(|v| *v <= -100.0));
        let mut s = sine(1000.0, 0.5, 48000);
        s[10] = f32::NAN;
        s[11] = f32::INFINITY;
        assert!(analyse(&s, 48000).iter().all(|v| v.is_finite()));
        assert_eq!(analyse(&[0.0; 10], 48000), vec![FLOOR_DB; BANDS]);
        assert_eq!(analyse(&vec![0.0; FFT_LEN], 0), vec![FLOOR_DB; BANDS]);
    }

    #[test]
    fn the_tap_returns_the_latest_samples_in_order_and_mixes_channels_to_mono() {
        let tap = SpectrumTap::new();
        let n = FFT_LEN + 100;
        let block: Vec<f32> = (0..n).flat_map(|i| [i as f32, i as f32 + 2.0]).collect();
        tap.push(&block, 2);
        let snap = tap.snapshot();
        assert_eq!(snap.len(), FFT_LEN);
        // mean of (i, i+2) is i+1; the last FFT_LEN of n samples, oldest first
        assert_eq!(snap[0], (n - FFT_LEN) as f32 + 1.0);
        assert_eq!(snap[FFT_LEN - 1], (n - 1) as f32 + 1.0);
    }

    #[test]
    fn bands_cover_the_audible_range_and_follow_the_sample_rate() {
        let c = band_centres(48000);
        assert_eq!(c.len(), BANDS);
        assert!((c[0] - 20.0).abs() < 0.01 && (c[BANDS - 1] - 20000.0).abs() < 1.0);
        assert!(band_centres(32000)[BANDS - 1] <= 32000.0 * 0.45 + 1.0);
        assert!(c.windows(2).all(|w| w[1] > w[0]));
    }
}
