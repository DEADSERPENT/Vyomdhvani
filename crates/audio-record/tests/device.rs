//! A recording through a real Windows audio device. Not run by default: it opens a device.
//!
//! It plays a very quiet tone (-60 dBFS) on the output named by `VYOM_DEVICE` and records that output's loopback, so no
//! microphone is opened and nothing outside the application's own signal path is needed. `VYOM_RECORD_SECS` sets the length
//! (default 10).
//!
//! `VYOM_DEVICE=Realtek cargo test --release -p audio-record --test device -- --ignored --nocapture --test-threads=1`
#![cfg(windows)]

use audio_output_wasapi::{
    open_capture_stream, open_stream, CapturePacket, CaptureSink, CaptureSource, FormatInfo,
    StreamOptions,
};
use audio_record::{take, DiskWorker, TakeSpec};
use audio_types::ChannelLayout;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Record the loopback for `secs` while the tone plays, holding up the capture thread once for `stall`.
fn record(secs: u64, stall: Duration) -> (audio_record::TakeReport, FormatInfo, f64, Vec<f32>) {
    let device = std::env::var("VYOM_DEVICE").expect("name the output device in VYOM_DEVICE");
    let rate = 48_000u32;
    let mut phase = 0u64;
    let mut tone = open_stream(
        StreamOptions {
            device: Some(device.clone()),
            layout: ChannelLayout::Stereo,
            sample_rate: rate,
            allow_engine_convert: true,
            low_latency: false,
            exclusive: false,
            raw: false,
        },
        Box::new(move |out: &mut [f32]| {
            for frame in out.chunks_mut(2) {
                let s = 0.001
                    * (std::f64::consts::TAU * 1000.0 * phase as f64 / rate as f64).sin() as f32;
                frame.fill(s);
                phase += 1;
            }
        }),
    )
    .expect("open the output");
    std::thread::sleep(Duration::from_millis(500));

    let dir = std::env::temp_dir().join(format!(
        "vyom-record-device-{}-{}",
        std::process::id(),
        stall.as_millis()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("loopback.wav");
    let (tx, rx) = mpsc::channel();
    let mut capture = open_capture_stream(
        CaptureSource::Loopback(Some(device)),
        Box::new(move |format| {
            let mut spec = TakeSpec::new(path, format.sample_rate, format.channels);
            spec.channel_mask = format.channel_mask;
            let (mut feed, writer) = take(spec).map_err(|e| e.to_string())?;
            tx.send(writer).map_err(|e| e.to_string())?;
            let (mut packets, mut stall) = (0u32, Some(stall).filter(|s| !s.is_zero()));
            Ok(Box::new(move |p: CapturePacket<'_>| {
                packets += 1;
                if packets == 200 {
                    if let Some(s) = stall.take() {
                        std::thread::sleep(s);
                    }
                }
                if p.discontinuity {
                    feed.glitch(p.lost_frames);
                }
                match p.samples {
                    Some(x) => feed.push(x),
                    None => feed.push_silence(p.frames),
                }
            }) as CaptureSink)
        }),
    )
    .expect("open the loopback");
    let format = capture.format;
    let worker = DiskWorker::start(vec![rx.recv().unwrap()]).unwrap();
    let started = Instant::now();
    std::thread::sleep(Duration::from_secs(secs));
    let elapsed = started.elapsed().as_secs_f64();
    assert_eq!(capture.error(), None);
    capture.stop();
    drop(capture);
    let report = worker.stop().unwrap().remove(0);
    tone.stop();

    let expected = elapsed * format.sample_rate as f64;
    println!(
        "{format}\n{elapsed:.3} s: {} frames ({:.1} expected), {} written, {} dropped, {} glitches",
        report.captured_frames,
        expected,
        report.written_frames,
        report.dropped_frames,
        report.glitches
    );
    let b = std::fs::read(&report.files[0]).unwrap();
    let ch = format.channels as usize;
    let left: Vec<f32> = b[68..]
        .chunks_exact(4 * ch)
        .map(|f| f32::from_le_bytes(f[..4].try_into().unwrap()))
        .collect();
    // the take holds whatever the output was playing: remove it
    let _ = std::fs::remove_dir_all(dir);
    (report, format, expected, left)
}

#[test]
#[ignore = "opens an audio device"]
fn loopback_of_a_real_device_records_without_gaps() {
    let secs: u64 = std::env::var("VYOM_RECORD_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(10);
    let (report, format, expected, left) = record(secs, Duration::ZERO);
    assert!(report.is_complete(), "{report:?}");
    assert_eq!(report.glitches, 0);
    assert!((report.captured_frames as f64 - expected).abs() < 0.1 * format.sample_rate as f64);
    let peak = left.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    // the largest step a 1 kHz sine of this level can take; a lost or repeated block would take a bigger one.
    // Anything else playing on the output also shows up here, so the check needs a quiet machine.
    let settled = &left[format.sample_rate as usize / 2..];
    let limit = peak * (std::f32::consts::TAU * 1000.0 / format.sample_rate as f32) * 1.2;
    let worst = settled
        .windows(2)
        .fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    println!("peak {peak:.6}, worst step {worst:.7}, limit {limit:.7}");
    assert!(peak > 0.0005, "the tone was not captured");
    if peak > 0.1 {
        println!("tone continuity NOT CHECKED: something else is playing on this output");
        return;
    }
    assert!(worst <= limit, "a break in the tone");
}

#[test]
#[ignore = "opens an audio device"]
fn input_the_device_loses_is_counted_and_keeps_its_place() {
    let (report, format, expected, left) = record(8, Duration::from_millis(2500));
    assert!(
        report.glitches >= 1,
        "the stall was longer than the device buffer"
    );
    assert!(
        report.dropped_frames >= format.sample_rate as u64,
        "{report:?}"
    );
    assert!(!report.is_complete());
    assert_eq!(report.written_frames, report.captured_frames);
    assert_eq!(left.len() as u64, report.written_frames);
    assert!(
        (report.captured_frames as f64 - expected).abs() < 0.1 * format.sample_rate as f64,
        "the take kept its length"
    );
}
