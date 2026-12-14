//! Dynamics processors on their own: the feed-forward compressor with soft knee, and the look-ahead true-peak
//! limiter. These are the same implementations the effects rack and the output stage run, offered here without
//! the rest of the engine so they can be used, measured and tested in isolation.

pub use audio_dsp::fx::{CompSettings, Compressor};
pub use audio_dsp::{db_to_lin, Limiter};

/// The compressor's static transfer curve: output level in dB for an input level in dB, make-up gain included.
/// This is what the DSP page draws.
pub fn static_curve_db(input_db: f64, settings: &CompSettings) -> f64 {
    let mut c = Compressor::new(48000, 1);
    c.set(settings);
    input_db + c.static_reduction_db(input_db) + settings.makeup_db as f64
}

/// Peak level of an interleaved buffer in dBFS (-inf for silence).
pub fn peak_dbfs(interleaved: &[f32]) -> f64 {
    let p = interleaved.iter().fold(0.0f32, |m, s| m.max(s.abs())) as f64;
    if p <= 0.0 { f64::NEG_INFINITY } else { 20.0 * p.log10() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn comp(threshold: f32, ratio: f32, knee: f32, makeup: f32) -> CompSettings {
        CompSettings { enabled: true, threshold_db: threshold, ratio, attack_ms: 1.0, release_ms: 50.0, knee_db: knee, makeup_db: makeup }
    }

    fn sine(amp: f64, secs: f64) -> Vec<f32> {
        (0..(48000.0 * secs) as usize).map(|i| (amp * (2.0 * PI * 1000.0 * i as f64 / 48000.0).sin()) as f32).collect()
    }

    #[test]
    fn the_static_curve_has_the_textbook_values() {
        let c = comp(-20.0, 4.0, 0.0, 0.0);
        assert_eq!(static_curve_db(-40.0, &c), -40.0);
        assert!((static_curve_db(-20.0, &c) + 20.0).abs() < 1e-9);
        assert!((static_curve_db(-10.0, &c) + 17.5).abs() < 1e-9, "10 dB over a 4:1 compressor is 2.5 dB over");
        assert!((static_curve_db(0.0, &comp(-20.0, 1000.0, 0.0, 0.0)) + 20.0).abs() < 0.05, "a huge ratio is a limiter at the threshold");
        assert_eq!(static_curve_db(-40.0, &comp(-20.0, 4.0, 0.0, 6.0)), -34.0, "make-up gain lifts the curve");
        // a soft knee bends before the threshold and is continuous across it
        let k = comp(-20.0, 4.0, 12.0, 0.0);
        assert_eq!(static_curve_db(-27.0, &k), -27.0);
        assert!(static_curve_db(-20.0, &k) < -20.0);
        let mut prev = static_curve_db(-60.0, &k);
        for i in 1..=600 {
            let y = static_curve_db(-60.0 + i as f64 * 0.1, &k);
            assert!((y - prev).abs() < 0.2, "jump at {i}");
            prev = y;
        }
    }

    #[test]
    fn a_steady_tone_settles_to_the_static_curve() {
        let s = comp(-20.0, 4.0, 0.0, 0.0);
        let mut c = Compressor::new(48000, 1);
        c.set(&s);
        let mut x = sine(0.316, 1.0); // -10 dBFS peak
        c.process_block(&mut x);
        let out_peak = peak_dbfs(&x[x.len() / 2..]);
        let want = static_curve_db(-10.0, &s);
        assert!((out_peak - want).abs() < 0.3, "{out_peak} dB vs the curve's {want} dB");
        assert!(c.gain_reduction_db() < -6.0, "reduction reported: {}", c.gain_reduction_db());
        c.reset_state();
        assert_eq!(c.gain_reduction_db(), 0.0);
    }

    #[test]
    fn below_the_threshold_the_signal_is_untouched_apart_from_make_up() {
        let mut c = Compressor::new(48000, 1);
        c.set(&comp(-10.0, 4.0, 0.0, 0.0));
        let src = sine(0.1, 0.5); // -20 dBFS, below the threshold
        let mut x = src.clone();
        c.process_block(&mut x);
        let worst = x.iter().zip(&src).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-4, "difference {worst}");
    }

    #[test]
    fn the_limiter_holds_its_ceiling_on_a_hot_signal() {
        let mut l = Limiter::new(48000, 1, -1.0, 1.5, 80.0);
        let mut x = sine(1.8, 1.0);
        x.extend(std::iter::repeat(0.0).take(4800)); // flush the lookahead
        l.process(&mut x);
        assert!(peak_dbfs(&x) <= -1.0 + 0.05, "peak {} dBFS must not exceed the -1 dB ceiling", peak_dbfs(&x));
        assert!(l.gain_reduction_db > 3.0, "a 1.8 peak needs more than 3 dB of reduction: {}", l.gain_reduction_db);
        assert_eq!(peak_dbfs(&[0.0, 0.0]), f64::NEG_INFINITY);
        assert!((db_to_lin(6.0206) - 2.0).abs() < 1e-3);
    }
}
