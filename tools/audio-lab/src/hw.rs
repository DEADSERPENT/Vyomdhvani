//! `audio-lab measure ...`: prints the structured reports from `audio-hwtest`. Windows only.

use crate::Args;
use audio_export::{write_wav, WavFormat};
use audio_hwtest as hw;
use audio_types::{AudioBuffer, AudioSpec, ChannelLayout};
use std::path::Path;
use std::time::{Duration, Instant};

fn opts(a: &Args) -> hw::Opts {
    hw::Opts {
        device: a.get("device").map(str::to_string),
        input: a.get("input").map(str::to_string),
        exclusive: a.flag("exclusive"),
    }
}

fn path(p: &hw::PathInfo) {
    println!(
        "output:  {} | {} | buffer {} fr, period {:.2} ms{}",
        p.output_device,
        p.output_format,
        p.buffer_frames,
        p.period_ms,
        if p.exclusive { " | EXCLUSIVE" } else { "" }
    );
    println!(
        "capture: {} | {}",
        if p.capture_kind == "loopback" {
            "loopback (digital, post-mixer)"
        } else {
            "input endpoint"
        },
        p.capture_format
    );
}

fn parse_layout(s: &str) -> Result<ChannelLayout, String> {
    Ok(match s {
        "stereo" => ChannelLayout::Stereo,
        "5.1" => ChannelLayout::Surround51,
        "7.1" => ChannelLayout::Surround71,
        "7.1wide" => ChannelLayout::Surround71Wide,
        o => return Err(format!("unknown layout {o} (stereo, 5.1, 7.1, 7.1wide)")),
    })
}

fn show(report: hw::Report, a: &Args) -> Result<(), String> {
    match report {
        hw::Report::Latency(r) => {
            path(&r.path);
            println!(
                "{} latency, write -> capture, {} impulses: min {:.2} ms, median {:.2} ms, max {:.2} ms",
                if r.path.capture_kind == "loopback" { "engine path" } else { "round-trip" },
                r.impulses, r.min_ms, r.median_ms, r.max_ms
            );
            if let Some(c) = r.clock_latency_ms {
                println!("IAudioClock output latency (written - played): {c:.2} ms");
            }
            if r.discontinuities > 0 {
                println!("warning: {} capture discontinuities", r.discontinuities);
            }
            Ok(())
        }
        hw::Report::Polarity(r) => {
            path(&r.path);
            println!("{:<5} {:<10} {:<10} level", "out", "heard on", "polarity");
            for x in &r.rows {
                println!(
                    "{:<5} {:<10} {:<10} {:+.3} {}",
                    x.output,
                    x.heard_on.as_deref().unwrap_or("-"),
                    x.polarity,
                    x.level,
                    if x.ok { "ok" } else { "<-- check" }
                );
            }
            if r.pass {
                println!("polarity and routing: all channels pass");
                Ok(())
            } else {
                Err("polarity/routing failures".into())
            }
        }
        hw::Report::Sweep(r) => {
            path(&r.path);
            println!(
                "channel {} | IR peak {:+.3} at +{} samples",
                r.channel, r.ir_peak, r.ir_peak_offset
            );
            for b in &r.bands {
                println!(
                    "  {:>7.0} Hz {:+6.1} dB  {}",
                    b.centre_hz,
                    b.db,
                    "#".repeat(((b.db + 12.0).clamp(0.0, 24.0) / 1.5) as usize)
                );
            }
            if let (Some(lo), Some(hi)) = (r.usable_lo_hz, r.usable_hi_hz) {
                println!("within 3 dB of 1 kHz: {lo:.0} Hz .. {hi:.0} Hz");
            }
            if let Some(out) = a.get("output") {
                let buf = AudioBuffer {
                    spec: AudioSpec::new(r.sample_rate, ChannelLayout::Mono),
                    samples: r.ir.clone(),
                };
                let info = write_wav(Path::new(out), &buf, WavFormat::Float32, a.flag("force"))
                    .map_err(|e| e.to_string())?;
                println!("wrote impulse response {out}: {info:?}");
            }
            Ok(())
        }
        hw::Report::Program(r) => {
            path(&r.path);
            println!("program: {} ({:.1} s)", r.file, r.seconds);
            for x in &r.rows {
                println!(
                    "  {:<4} correlation {:+.4}  {:<9} gain {:+.1} dB  {}",
                    x.channel, x.correlation, x.polarity, x.level_db, x.verdict
                );
            }
            if let Some(l) = r.latency_ms {
                println!("write -> capture latency of the music: {l:.2} ms");
            }
            if r.pass {
                println!(
                    "program material arrived{}: PASS",
                    if r.rows.iter().all(|x| x.verdict == "intact") {
                        " intact"
                    } else {
                        " but the path changed the sound (driver or Windows effects)"
                    }
                );
                Ok(())
            } else {
                Err("program material did not match".into())
            }
        }
        hw::Report::Exclusive(r) => {
            println!("exclusive stream on '{}'\n  format {} written as {}, buffer {} frames, period {:.2} ms", r.device, r.format, r.endpoint_kind, r.buffer_frames, r.period_ms);
            if let (Some(p), Some(wr), Some(l)) =
                (r.played_frames, r.written_frames, r.clock_latency_ms)
            {
                println!("  IAudioClock: played {p}, written {wr}, latency {l:.2} ms");
            }
            println!(
                "  rendered {} of ~{} frames, underruns {}",
                r.rendered_frames, r.expected_frames, r.underruns
            );
            if r.pass {
                println!("exclusive mode: PASS");
                Ok(())
            } else {
                Err("the device cannot sustain this period".into())
            }
        }
    }
}

fn cmd_resume(a: &Args) -> Result<(), String> {
    let minutes: f64 = a.num("minutes", 10.0)?;
    let mut watch =
        hw::ResumeWatch::start(a.get("device").map(str::to_string), a.num("rate", 48000)?)?;
    println!(">>> Put the PC to sleep now, wake it, and leave this window running. Watching for up to {minutes} min. <<<");
    let end = Instant::now() + Duration::from_secs_f64(minutes * 60.0);
    let mut shown = 0;
    while Instant::now() < end && watch.status().running {
        std::thread::sleep(Duration::from_millis(500));
        let s = watch.status();
        for e in s.events.iter().skip(shown) {
            println!("{e}");
        }
        shown = s.events.len();
    }
    let s = watch.stop();
    println!(
        "sleep/resume: {} resume(s), {} recovery(ies), slowest {:.0} ms",
        s.resumes, s.recoveries, s.slowest_ms
    );
    if let Some(e) = s.error {
        return Err(e);
    }
    if s.resumes == 0 {
        return Err("no sleep/resume happened during the run, so recovery was not tested".into());
    }
    if s.recoveries < s.resumes {
        return Err("a resume was not recovered".into());
    }
    Ok(())
}

pub fn run(a: &Args) -> Result<(), String> {
    let o = opts(a);
    match a.pos.get(1).map(String::as_str) {
        Some("latency") => show(hw::latency(&o, a.num("runs", 6)?)?, a),
        Some("polarity") => show(hw::polarity(&o)?, a),
        Some("sweep") => show(hw::sweep(&o, a.num("channel", 0)?, a.num("secs", 3.0)?)?, a),
        Some("program") => show(hw::program(&o, Path::new(a.pos.get(2).ok_or("measure program <file>")?), a.num("secs", 6.0)?)?, a),
        Some("exclusive") => show(hw::exclusive(o.device.clone(), parse_layout(a.get("layout").unwrap_or("stereo"))?, a.num("rate", 48000)?, a.flag("low-latency"))?, a),
        Some("resume") => cmd_resume(a),
        _ => Err("usage: measure latency|polarity|sweep|program <file>|exclusive|resume (see --help text)".into()),
    }
}
