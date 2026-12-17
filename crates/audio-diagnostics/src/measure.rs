//! Capture-side measurements: polarity, impulse-response deconvolution, frequency response and
//! latency alignment. Pure functions over sample slices; the OS capture lives in the WASAPI crate.

use std::f64::consts::PI;

#[derive(Clone, Copy, Debug)]
struct C(f64, f64);

fn fft(buf: &mut [C], inverse: bool) {
    let n = buf.len();
    assert!(n.is_power_of_two());
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            buf.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = 2.0 * PI / len as f64 * if inverse { 1.0 } else { -1.0 };
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (a, b) = (buf[start + k], buf[start + k + len / 2]);
                let t = C(b.0 * cr - b.1 * ci, b.0 * ci + b.1 * cr);
                buf[start + k] = C(a.0 + t.0, a.1 + t.1);
                buf[start + k + len / 2] = C(a.0 - t.0, a.1 - t.1);
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
    if inverse {
        for v in buf.iter_mut() {
            v.0 /= n as f64;
            v.1 /= n as f64;
        }
    }
}

fn to_complex(x: &[f32], n: usize) -> Vec<C> {
    let mut v: Vec<C> = x.iter().map(|&s| C(s as f64, 0.0)).collect();
    v.resize(n, C(0.0, 0.0));
    v
}

/// Index and signed value of the largest-magnitude sample.
pub fn peak(x: &[f32]) -> Option<(usize, f32)> {
    x.iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .filter(|p| p.1 != 0.0)
}

/// First sample whose magnitude exceeds `threshold`.
pub fn onset(x: &[f32], threshold: f32) -> Option<usize> {
    x.iter().position(|s| s.abs() > threshold)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Polarity {
    Normal,
    Inverted,
    /// No usable signal on this channel.
    Silent,
}

/// Polarity of a captured channel relative to a positive-going test impulse: the sign of the
/// largest excursion. `min_level` is the smallest peak accepted as a real signal.
pub fn impulse_polarity(captured: &[f32], min_level: f32) -> (Polarity, f32) {
    match peak(captured) {
        Some((_, v)) if v.abs() >= min_level => (
            if v > 0.0 {
                Polarity::Normal
            } else {
                Polarity::Inverted
            },
            v,
        ),
        _ => (Polarity::Silent, 0.0),
    }
}

/// Polarity from the cross-correlation of the played and captured signals (works for any
/// broadband stimulus, not just an impulse). Returns the peak normalised correlation, signed,
/// and its lag in samples.
pub fn correlation_polarity(reference: &[f32], captured: &[f32]) -> (f64, usize) {
    let n = (reference.len() + captured.len()).next_power_of_two();
    let (mut a, mut b) = (to_complex(reference, n), to_complex(captured, n));
    fft(&mut a, false);
    fft(&mut b, false);
    let mut x: Vec<C> = a
        .iter()
        .zip(&b)
        .map(|(r, c)| C(c.0 * r.0 + c.1 * r.1, c.1 * r.0 - c.0 * r.1))
        .collect();
    fft(&mut x, true);
    let er: f64 = reference.iter().map(|&s| (s as f64).powi(2)).sum();
    let ec: f64 = captured.iter().map(|&s| (s as f64).powi(2)).sum();
    let norm = (er * ec).sqrt().max(1e-30);
    let (mut best, mut lag) = (0.0f64, 0usize);
    for (i, v) in x.iter().take(captured.len()).enumerate() {
        if v.0.abs() > best.abs() {
            best = v.0;
            lag = i;
        }
    }
    (best / norm, lag)
}

/// Impulse response from a captured log-sweep recording: Farina deconvolution, i.e. convolution
/// with the time-reversed sweep carrying a -6 dB/octave amplitude correction. Returns the IR
/// normalised so a unity-gain, zero-delay path would peak at 1.0, with the peak at the returned
/// index (the path delay in samples).
pub fn sweep_impulse_response(
    rate: u32,
    secs: f64,
    f0: f64,
    f1: f64,
    captured: &[f32],
) -> (Vec<f32>, usize) {
    let sweep = crate::log_sweep(rate, secs, f0, f1, 1.0, 1).samples;
    let k = (f1 / f0).ln();
    let n_s = sweep.len();
    // Inverse filter: reversed sweep (high frequencies first), amplitude falling 6 dB/octave over its
    // own time axis so the low-frequency-heavy log sweep is flattened.
    let inv: Vec<f32> = (0..n_s)
        .map(|i| {
            let t = i as f64 / rate as f64;
            sweep[n_s - 1 - i] * (-(t / secs) * k).exp() as f32
        })
        .collect();
    let n = (captured.len() + inv.len()).next_power_of_two();
    let (mut a, mut b) = (to_complex(captured, n), to_complex(&inv, n));
    fft(&mut a, false);
    fft(&mut b, false);
    let mut p: Vec<C> = a
        .iter()
        .zip(&b)
        .map(|(x, y)| C(x.0 * y.0 - x.1 * y.1, x.0 * y.1 + x.1 * y.0))
        .collect();
    fft(&mut p, true);
    // Calibrate with the sweep deconvolved against itself.
    let mut s = to_complex(&sweep, n);
    fft(&mut s, false);
    let mut q: Vec<C> = s
        .iter()
        .zip(&b)
        .map(|(x, y)| C(x.0 * y.0 - x.1 * y.1, x.0 * y.1 + x.1 * y.0))
        .collect();
    fft(&mut q, true);
    let cal = q.iter().map(|v| v.0.abs()).fold(0.0, f64::max).max(1e-30);
    let ir: Vec<f32> = p.iter().map(|v| (v.0 / cal) as f32).collect();
    let center = n_s - 1;
    let (pk, _) = ir
        .iter()
        .copied()
        .enumerate()
        .skip(center.saturating_sub(rate as usize / 20))
        .fold((0, 0.0f32), |acc, (i, v)| {
            if v.abs() > acc.1.abs() {
                (i, v)
            } else {
                acc
            }
        });
    (ir, pk.saturating_sub(center))
}

#[derive(Clone, Debug)]
pub struct BandLevel {
    pub centre_hz: f64,
    pub db: f64,
}

/// Magnitude response of an impulse response in octave bands relative to the 1 kHz band.
/// `ir` should start at the direct arrival (trim the delay first) and be a few hundred ms long.
pub fn octave_response(ir: &[f32], rate: u32) -> Vec<BandLevel> {
    let n = ir.len().next_power_of_two().max(4096);
    let mut x = to_complex(ir, n);
    fft(&mut x, false);
    let df = rate as f64 / n as f64;
    let mut out = Vec::new();
    let mut c = 31.25;
    while c < rate as f64 / 2.0 / 1.4 {
        let (lo, hi) = (c / 2f64.sqrt(), c * 2f64.sqrt());
        let (mut sum, mut cnt) = (0.0, 0);
        for (i, v) in x.iter().enumerate().take(n / 2) {
            let f = i as f64 * df;
            if f >= lo && f < hi {
                sum += v.0 * v.0 + v.1 * v.1;
                cnt += 1;
            }
        }
        if cnt > 0 {
            out.push(BandLevel {
                centre_hz: c,
                db: 10.0 * (sum / cnt as f64).max(1e-30).log10(),
            });
        }
        c *= 2.0;
    }
    let reference = out
        .iter()
        .min_by(|a, b| {
            (a.centre_hz - 1000.0)
                .abs()
                .total_cmp(&(b.centre_hz - 1000.0).abs())
        })
        .map(|b| b.db)
        .unwrap_or(0.0);
    for b in &mut out {
        b.db -= reference;
    }
    out
}

/// The `-3 dB` low/high corner of a response relative to 1 kHz, as the outermost bands within
/// 3 dB (octave resolution).
pub fn usable_range(bands: &[BandLevel]) -> Option<(f64, f64)> {
    let ok: Vec<&BandLevel> = bands.iter().filter(|b| b.db >= -3.0).collect();
    Some((ok.first()?.centre_hz, ok.last()?.centre_hz))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delayed(x: &[f32], d: usize, gain: f32) -> Vec<f32> {
        let mut o = vec![0.0; d];
        o.extend(x.iter().map(|s| s * gain));
        o
    }

    #[test]
    fn impulse_polarity_detects_inversion_and_silence() {
        let mut v = vec![0.0f32; 100];
        v[10] = 0.5;
        assert_eq!(impulse_polarity(&v, 0.01).0, Polarity::Normal);
        v[10] = -0.5;
        assert_eq!(impulse_polarity(&v, 0.01).0, Polarity::Inverted);
        assert_eq!(impulse_polarity(&vec![0.0; 100], 0.01).0, Polarity::Silent);
    }

    #[test]
    fn correlation_polarity_sign_and_lag() {
        let r = crate::pink_noise(48000, 0.5, 0.5, 1).samples;
        let (c, lag) = correlation_polarity(&r, &delayed(&r, 123, 0.5));
        assert!(c > 0.95 && lag == 123, "{c} {lag}");
        let (c, lag) = correlation_polarity(&r, &delayed(&r, 77, -0.5));
        assert!(c < -0.95 && lag == 77, "{c} {lag}");
    }

    #[test]
    fn deconvolution_recovers_delay_and_gain() {
        let (rate, secs) = (48000, 1.0);
        let sweep = crate::log_sweep(rate, secs, 20.0, 20000.0, 0.5, 1).samples;
        let cap = delayed(&sweep, 480, 0.5);
        let (ir, delay) = sweep_impulse_response(rate, secs, 20.0, 20000.0, &cap);
        assert!((delay as i64 - 480).abs() <= 1, "delay {delay}");
        let peak = ir.iter().fold(0.0f32, |a, &v| a.max(v.abs()));
        assert!((peak - 0.25).abs() < 0.05, "peak {peak}"); // 0.5 sweep amp * 0.5 gain
    }

    #[test]
    fn flat_path_has_flat_octave_response() {
        let (rate, secs) = (48000, 1.0);
        let sweep = crate::log_sweep(rate, secs, 20.0, 20000.0, 0.5, 1).samples;
        let (ir, d) = sweep_impulse_response(rate, secs, 20.0, 20000.0, &delayed(&sweep, 100, 1.0));
        let start = (sweep.len() - 1 + d).saturating_sub(16);
        let bands = octave_response(&ir[start..start + 8192], rate);
        for b in &bands {
            if b.centre_hz > 60.0 && b.centre_hz < 12000.0 {
                assert!(b.db.abs() < 1.5, "{} Hz {:.2} dB", b.centre_hz, b.db);
            }
        }
    }
}
