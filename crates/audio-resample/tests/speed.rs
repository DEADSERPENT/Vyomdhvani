//! Resampler throughput. The decoder thread resamples in real time, so the converter must run far faster than
//! real time even for many channels. Run with `-- --nocapture` to see the figures.

use audio_resample::resample_buffer;
use audio_types::{AudioBuffer, AudioSpec};
use std::time::Instant;

fn noise(rate: u32, channels: usize, secs: usize) -> AudioBuffer {
    let mut x = 0x1234_5678_9ABC_DEF0u64;
    let samples = (0..rate as usize * secs * channels)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            ((x >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 0.5
        })
        .collect();
    AudioBuffer {
        spec: AudioSpec {
            sample_rate: rate,
            channels,
            layout: None,
        },
        samples,
    }
}

#[test]
fn the_converter_runs_much_faster_than_real_time_for_stereo_and_surround() {
    if cfg!(debug_assertions) {
        eprintln!("SKIPPED: speed is only meaningful in a release build");
        return;
    }
    let mut report = Vec::new();
    for (rate_in, rate_out, ch) in [
        (44100u32, 48000u32, 2usize),
        (44100, 48000, 8),
        (96000, 48000, 2),
        (48000, 192000, 2),
    ] {
        let secs = 20;
        let x = noise(rate_in, ch, secs);
        let t = Instant::now();
        let y = resample_buffer(&x, rate_out).unwrap();
        let took = t.elapsed().as_secs_f64();
        let speed = secs as f64 / took;
        report.push(format!("{rate_in} -> {rate_out}, {ch} ch: {speed:.1}x real time ({:.1}% of one core at real time)", 100.0 / speed));
        assert_eq!(y.spec.channels, ch);
        assert!(speed > 6.0, "{rate_in}->{rate_out} {ch} ch runs at only {speed:.1}x real time; live playback needs headroom");
    }
    println!("{}", report.join("\n"));
}
