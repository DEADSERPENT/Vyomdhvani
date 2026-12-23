//! Clock drift handling (ENG-21, gate RG-03): a controller that holds the buffer between two free-running clocks at a
//! target level by trimming the resampling ratio, and a converter that takes the trim without a click.
//! The clocks are simulated: the producer runs at the nominal rate times (1 + offset), the consumer at the nominal rate.

use audio_resample::{DriftController, StreamResampler};
use std::f64::consts::PI;

const RATE: f64 = 48_000.0;
const STEP_SECS: f64 = 0.01;

/// Fill level in frames after `secs` of simulated time; `control` switches the controller on or off.
fn simulate(offset_ppm: f64, secs: f64, control: bool) -> (f64, f64) {
    let target = 2400.0; // 50 ms
    let mut fill = target;
    let mut ctl = DriftController::new(target, 500.0);
    let mut worst = 0f64;
    let mut trim = 1.0;
    for _ in 0..(secs / STEP_SECS) as u64 {
        // the producer delivers more or fewer frames per step; the consumer takes what the converter needs for its fixed
        // number of output frames, which is the output count divided by the ratio
        let produced = RATE * STEP_SECS * (1.0 + offset_ppm * 1e-6);
        let consumed = RATE * STEP_SECS / trim;
        fill += produced - consumed;
        worst = worst.max((fill - target).abs());
        if control {
            trim = ctl.update(fill, STEP_SECS);
        }
    }
    (fill - target, worst)
}

#[test]
fn without_a_controller_two_clocks_a_hundred_ppm_apart_run_the_buffer_empty_within_a_few_minutes() {
    let (end, worst) = simulate(100.0, 600.0, false);
    // 100 ppm of 48 kHz is 4.8 frames a second: ten minutes is 2880 frames, more than the whole 2400 frame cushion
    assert!(end > 2400.0 && worst > 2400.0, "{end} {worst}");
}

#[test]
fn the_controller_holds_the_buffer_at_its_target_for_offsets_either_way_over_two_hours() {
    for ppm in [-300.0, -100.0, -20.0, 20.0, 100.0, 300.0] {
        let (end, worst) = simulate(ppm, 7200.0, true);
        assert!(
            worst < 2400.0,
            "{ppm} ppm: the level swung {worst} frames from target"
        );
        assert!(
            end.abs() < 24.0,
            "{ppm} ppm: ended {end} frames from target (half a millisecond is 24)"
        );
    }
}

#[test]
fn the_trim_is_limited_so_a_glitch_cannot_bend_the_pitch() {
    let mut c = DriftController::new(2400.0, 500.0);
    let t = c.update(1.0e9, 0.01);
    assert!((1.0 - t).abs() <= 500e-6 + 1e-12, "{t}");
    let t = c.update(-1.0e9, 0.01);
    assert!((1.0 - t).abs() <= 500e-6 + 1e-12, "{t}");
}

#[test]
fn a_plain_converter_refuses_a_trim_and_an_adaptive_one_with_equal_rates_still_converts() {
    let mut plain = StreamResampler::new(48_000, 48_000, 1).unwrap();
    assert!(plain.set_drift_trim(1.0001).is_err());
    let mut a = StreamResampler::new_adaptive(48_000, 48_000, 1).unwrap();
    assert!(!a.is_passthrough());
    a.set_drift_trim(1.0001).unwrap();
}

#[test]
fn trimming_the_ratio_while_streaming_changes_the_output_count_by_the_trim_and_adds_no_click() {
    let mut r = StreamResampler::new_adaptive(48_000, 48_000, 1).unwrap();
    let tone = |n: usize| (0.5 * (2.0 * PI * 1000.0 * n as f64 / RATE).sin()) as f32;
    let (mut out, mut n) = (Vec::new(), 0usize);
    let feed = |r: &mut StreamResampler, out: &mut Vec<f32>, n: &mut usize, frames: usize| {
        let chunk: Vec<f32> = (*n..*n + frames).map(tone).collect();
        *n += frames;
        r.process(&chunk, out).unwrap();
    };
    // 10 s untrimmed, then 20 s trimmed by +1 % (more output per input frame; a trim this large shows in the count, which a few ppm would not within one chunk)
    for _ in 0..480 {
        feed(&mut r, &mut out, &mut n, 1000);
    }
    let before = out.len();
    r.set_drift_trim(1.01).unwrap();
    for _ in 0..960 {
        feed(&mut r, &mut out, &mut n, 1000);
    }
    let trimmed_in = 960_000.0;
    let trimmed_out = (out.len() - before) as f64;
    let expected = trimmed_in * 1.01;
    // the converter holds back up to one chunk (1024 frames) of input, so the count is right to within a chunk
    assert!(
        (trimmed_out - expected).abs() < 1100.0,
        "out {trimmed_out}, expected about {expected}"
    );
    // a 1 kHz tone at 0.5 changes by at most 0.5 * 2 pi 1000 / 48000 = 0.065 per frame; a click would be far larger
    let worst = out
        .windows(2)
        .skip(2000)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0f32, f32::max);
    assert!(worst < 0.07, "largest step {worst}");
}
