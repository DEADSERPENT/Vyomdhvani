//! Hardware measurements over WASAPI with structured results, shared by the `audio-lab` CLI and the
//! app's Devices page: latency, polarity and routing, sweep and impulse response, program-material
//! check with a real audio file, exclusive mode, and a sleep/resume recovery watch. Windows only.

#![cfg(windows)]

use audio_diagnostics::measure as m;
use audio_output_wasapi as w;
use audio_types::ChannelLayout;
use serde::Serialize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const HNS: f64 = 1e7;

/// Where to play and what to listen to.
#[derive(Clone, Debug, Default)]
pub struct Opts {
    /// Render endpoint (`None` = default).
    pub device: Option<String>,
    /// A real capture endpoint (cable round trip). `None` = loopback of the render endpoint.
    pub input: Option<String>,
    pub exclusive: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PathInfo {
    pub output_device: String,
    pub output_format: String,
    pub buffer_frames: u32,
    pub period_ms: f64,
    pub exclusive: bool,
    /// "loopback" (digital, post-mixer) or "input" (a real capture endpoint).
    pub capture_kind: &'static str,
    pub capture_format: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LatencyReport {
    pub path: PathInfo,
    pub impulses: usize,
    pub min_ms: f64,
    pub median_ms: f64,
    pub max_ms: f64,
    pub clock_latency_ms: Option<f64>,
    pub discontinuities: u32,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PolarityRow {
    pub output: String,
    pub heard_on: Option<String>,
    /// "normal", "inverted" or "silent".
    pub polarity: &'static str,
    pub level: f32,
    pub ok: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PolarityReport {
    pub path: PathInfo,
    pub rows: Vec<PolarityRow>,
    pub pass: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BandRow {
    pub centre_hz: f64,
    pub db: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SweepReport {
    pub path: PathInfo,
    pub channel: String,
    pub bands: Vec<BandRow>,
    pub usable_lo_hz: Option<f64>,
    pub usable_hi_hz: Option<f64>,
    pub ir_peak: f32,
    pub ir_peak_offset: usize,
    pub sample_rate: u32,
    /// Impulse response, 1024 points of the first 40 ms, peak-normalised, for plotting.
    pub ir: Vec<f32>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProgramRow {
    pub channel: String,
    /// Normalised correlation of the captured channel against the file's own samples.
    pub correlation: f64,
    pub polarity: &'static str,
    /// Captured level relative to what was played, dB.
    pub level_db: f64,
    /// "intact" (>= 0.98), "processed" (the path changed the sound, e.g. driver effects) or "failed".
    pub verdict: &'static str,
    pub ok: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProgramReport {
    pub path: PathInfo,
    pub file: String,
    pub seconds: f64,
    pub rows: Vec<ProgramRow>,
    pub latency_ms: Option<f64>,
    pub discontinuities: u32,
    pub pass: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExclusiveReport {
    pub device: String,
    pub format: String,
    pub endpoint_kind: String,
    pub buffer_frames: u32,
    pub period_ms: f64,
    pub played_frames: Option<u64>,
    pub written_frames: Option<u64>,
    pub clock_latency_ms: Option<f64>,
    pub rendered_frames: u64,
    pub expected_frames: u64,
    pub underruns: u32,
    pub pass: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Report {
    Latency(LatencyReport),
    Polarity(PolarityReport),
    Sweep(SweepReport),
    Program(ProgramReport),
    Exclusive(ExclusiveReport),
}

// ------------------------------------------------------------------ capture + play plumbing

struct Run {
    rate: u32,
    channels: usize,
    capture: w::CaptureData,
    /// Performance-counter time (100 ns) at which each marked stimulus frame was written.
    submit: Vec<u64>,
    clock_latency_ms: Option<f64>,
    path: PathInfo,
}

fn source(o: &Opts) -> w::CaptureSource {
    match &o.input {
        Some(i) => w::CaptureSource::Input(if i == "default" {
            None
        } else {
            Some(i.clone())
        }),
        None => w::CaptureSource::Loopback(o.device.clone()),
    }
}

/// Capture format of the chosen source: (sample rate, channels).
fn capture_shape(o: &Opts) -> Result<(u32, usize), String> {
    let mut cap = w::open_capture(source(o)).map_err(|e| e.to_string())?;
    let r = (cap.format.sample_rate, cap.format.channels as usize);
    cap.stop();
    Ok(r)
}

/// Plays `stim` (interleaved, `channels` wide) while capturing, stamping the write time of `marks`.
fn play_and_capture(
    o: &Opts,
    channels: usize,
    stim: Vec<f32>,
    marks: Vec<usize>,
    tail_secs: f64,
) -> Result<Run, String> {
    let src = source(o);
    let loopback = matches!(src, w::CaptureSource::Loopback(_));
    let mut cap = w::open_capture(src).map_err(|e| e.to_string())?;
    let rate = cap.format.sample_rate;
    if cap.format.channels as usize != channels {
        return Err(format!(
            "capture has {} channels but the stimulus has {channels}",
            cap.format.channels
        ));
    }
    let layout = ChannelLayout::from_channel_count(channels).ok_or("unsupported channel count")?;
    let total_frames = stim.len() / channels;
    let stamps: Arc<Vec<AtomicU64>> = Arc::new(marks.iter().map(|_| AtomicU64::new(0)).collect());
    let (cb_stamps, cb_marks) = (stamps.clone(), marks.clone());
    let pos = Arc::new(AtomicUsize::new(0));
    let cb_pos = pos.clone();
    let mut p = 0usize;
    let mut stream = w::open_stream(
        w::StreamOptions {
            device: o.device.clone(),
            layout,
            sample_rate: rate,
            allow_engine_convert: false,
            low_latency: false,
            exclusive: o.exclusive,
            raw: false,
        },
        Box::new(move |out: &mut [f32]| {
            let n = out.len() / channels;
            let now = w::qpc_now_100ns();
            for (i, &mk) in cb_marks.iter().enumerate() {
                if mk >= p && mk < p + n {
                    cb_stamps[i].store(now, Ordering::Relaxed);
                }
            }
            for (i, o) in out.iter_mut().enumerate() {
                *o = stim.get(p * channels + i).copied().unwrap_or(0.0);
            }
            p += n;
            cb_pos.store(p, Ordering::Relaxed);
        }),
    )
    .map_err(|e| e.to_string())?;
    let info = stream.info.clone();
    let deadline =
        Instant::now() + Duration::from_secs_f64(total_frames as f64 / rate as f64 + tail_secs);
    let mut clock_latency_ms = None;
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        if stream.device_lost() || !stream.is_running() {
            return Err(stream
                .error()
                .unwrap_or_else(|| "output stream stopped".into()));
        }
        if pos.load(Ordering::Relaxed) > total_frames / 2 {
            if let Some(c) = stream.clock() {
                clock_latency_ms = Some(c.latency_ms);
            }
        }
    }
    stream.stop();
    let capture_format = cap.format.to_string();
    let capture = cap.stop();
    let submit = stamps.iter().map(|s| s.load(Ordering::Relaxed)).collect();
    let path = PathInfo {
        output_device: info.device_name,
        output_format: info.stream_format.to_string(),
        buffer_frames: info.buffer_frames,
        period_ms: info.period_ms,
        exclusive: info.exclusive,
        capture_kind: if loopback { "loopback" } else { "input" },
        capture_format,
    };
    Ok(Run {
        rate,
        channels,
        capture,
        submit,
        clock_latency_ms,
        path,
    })
}

fn channel_of(c: usize, ch: usize, v: &[f32]) -> Vec<f32> {
    v.chunks_exact(ch).map(|f| f[c]).collect()
}

fn impulse_train(
    rate: u32,
    channels: usize,
    which: &[usize],
    spacing_secs: f64,
    lead_secs: f64,
    amp: f32,
) -> (Vec<f32>, Vec<usize>) {
    let sp = (spacing_secs * rate as f64) as usize;
    let lead = (lead_secs * rate as f64) as usize;
    let total = lead + sp * which.len() + sp;
    let mut v = vec![0.0f32; total * channels];
    let mut marks = Vec::new();
    for (k, &c) in which.iter().enumerate() {
        let at = lead + k * sp;
        v[at * channels + c] = amp;
        marks.push(at);
    }
    (v, marks)
}

fn onsets(x: &[f32], thr: f32, gap: usize) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for (i, s) in x.iter().enumerate() {
        if s.abs() > thr && out.last().is_none_or(|&l| i - l > gap) {
            out.push(i);
        }
    }
    out
}

fn pos_name(ch: usize, c: usize) -> String {
    ChannelLayout::from_channel_count(ch)
        .and_then(|l| l.positions().get(c).map(|p| p.short_name().to_string()))
        .unwrap_or_else(|| format!("ch{}", c + 1))
}

fn pol_name(p: m::Polarity) -> &'static str {
    match p {
        m::Polarity::Normal => "normal",
        m::Polarity::Inverted => "inverted",
        m::Polarity::Silent => "silent",
    }
}

// ------------------------------------------------------------------ measurements

pub fn latency(o: &Opts, runs: usize) -> Result<Report, String> {
    let (rate, ch) = capture_shape(o)?;
    let which = vec![0usize; runs];
    let (stim, marks) = impulse_train(rate, ch, &which, 0.5, 0.6, 0.5);
    let r = play_and_capture(o, ch, stim, marks, 0.5)?;
    let cap0 = channel_of(0, r.channels, &r.capture.samples);
    let found = onsets(&cap0, 0.05, (0.25 * r.rate as f64) as usize);
    if found.len() < runs {
        return Err(format!(
            "heard {} of {runs} impulses: is the output muted, or is the capture source wrong?",
            found.len()
        ));
    }
    let mut ms: Vec<f64> = Vec::new();
    for (i, &f) in found.iter().take(runs).enumerate() {
        if let Some(q) = r.capture.qpc_of_frame(f) {
            if r.submit[i] != 0 && q > r.submit[i] {
                ms.push((q - r.submit[i]) as f64 / HNS * 1000.0);
            }
        }
    }
    if ms.is_empty() {
        return Err("no usable timestamps".into());
    }
    ms.sort_by(|a, b| a.total_cmp(b));
    Ok(Report::Latency(LatencyReport {
        path: r.path,
        impulses: ms.len(),
        min_ms: ms[0],
        median_ms: ms[ms.len() / 2],
        max_ms: ms[ms.len() - 1],
        clock_latency_ms: r.clock_latency_ms,
        discontinuities: r.capture.discontinuities,
    }))
}

pub fn polarity(o: &Opts) -> Result<Report, String> {
    let (rate, ch) = capture_shape(o)?;
    let which: Vec<usize> = (0..ch).collect();
    let (stim, marks) = impulse_train(rate, ch, &which, 0.5, 0.6, 0.5);
    let r = play_and_capture(o, ch, stim, marks, 0.5)?;
    let layout = ChannelLayout::from_channel_count(ch).ok_or("unsupported channel count")?;
    let chans: Vec<Vec<f32>> = (0..ch)
        .map(|c| channel_of(c, ch, &r.capture.samples))
        .collect();
    let first = chans
        .iter()
        .filter_map(|c| m::onset(c, 0.05))
        .min()
        .ok_or("nothing was captured: is the output muted?")?;
    let sp = (0.5 * r.rate as f64) as usize;
    let mut rows = Vec::new();
    for (k, pos) in layout.positions().iter().enumerate() {
        let lo = (first + k * sp).saturating_sub(sp / 4);
        let hi = (first + k * sp + sp * 3 / 4).min(r.capture.frames());
        let (mut best_c, mut best_v, mut best_pol) = (usize::MAX, 0.0f32, m::Polarity::Silent);
        for (c, data) in chans.iter().enumerate() {
            let (pol, v) = m::impulse_polarity(&data[lo.min(hi)..hi], 0.02);
            if v.abs() > best_v.abs() {
                (best_c, best_v, best_pol) = (c, v, pol);
            }
        }
        let heard = (best_pol != m::Polarity::Silent)
            .then(|| layout.positions()[best_c].short_name().to_string());
        let ok = heard.as_deref() == Some(pos.short_name()) && best_pol == m::Polarity::Normal;
        rows.push(PolarityRow {
            output: pos.short_name().to_string(),
            heard_on: heard,
            polarity: pol_name(best_pol),
            level: best_v,
            ok,
        });
    }
    let pass = rows.iter().all(|r| r.ok);
    Ok(Report::Polarity(PolarityReport {
        path: r.path,
        rows,
        pass,
    }))
}

pub fn sweep(o: &Opts, channel: usize, secs: f64) -> Result<Report, String> {
    let (rate, ch) = capture_shape(o)?;
    if channel >= ch {
        return Err(format!(
            "channel {} is out of range (the path has {ch})",
            channel + 1
        ));
    }
    let f1 = (rate as f64 * 0.45).min(20000.0);
    let sweep = audio_diagnostics::log_sweep(rate, secs, 20.0, f1, 0.3, 1).samples;
    let lead = (0.4 * rate as f64) as usize;
    let mut stim = vec![0.0f32; (lead + sweep.len() + rate as usize / 2) * ch];
    for (i, s) in sweep.iter().enumerate() {
        stim[(lead + i) * ch + channel] = *s;
    }
    let r = play_and_capture(o, ch, stim, vec![], 0.8)?;
    let cap = channel_of(channel, ch, &r.capture.samples);
    if cap.iter().fold(0.0f32, |a, v| a.max(v.abs())) < 0.005 {
        return Err("captured nothing on that channel".into());
    }
    let (ir, delay) = m::sweep_impulse_response(r.rate, secs, 20.0, f1, &cap);
    let centre = (secs * r.rate as f64) as usize - 1 + delay;
    let start = centre.saturating_sub(32);
    let len = 16384.min(ir.len().saturating_sub(start));
    let seg = &ir[start..start + len];
    let (pk_i, pk_v) = m::peak(seg).ok_or("empty impulse response")?;
    let bands = m::octave_response(seg, r.rate);
    let usable = m::usable_range(&bands);
    let norm = pk_v.abs().max(1e-9);
    let plot: Vec<f32> = {
        let span = (r.rate as usize * 40 / 1000).min(seg.len());
        (0..1024).map(|i| seg[i * span / 1024] / norm).collect()
    };
    Ok(Report::Sweep(SweepReport {
        path: r.path,
        channel: pos_name(ch, channel),
        bands: bands
            .iter()
            .map(|b| BandRow {
                centre_hz: b.centre_hz,
                db: b.db,
            })
            .collect(),
        usable_lo_hz: usable.map(|u| u.0),
        usable_hi_hz: usable.map(|u| u.1),
        ir_peak: pk_v,
        ir_peak_offset: pk_i,
        sample_rate: r.rate,
        ir: plot,
    }))
}

/// Plays real program material (a file) through the output and correlates what the capture heard
/// against the file's own samples: proves the bytes arrived, with the right polarity and level.
pub fn program(o: &Opts, file: &Path, secs: f64) -> Result<Report, String> {
    let (rate, ch) = capture_shape(o)?;
    let (buf, _) = audio_decode::decode_file(file).map_err(|e| e.to_string())?;
    let src_ch = buf.spec.channels;
    let src_rate = buf.spec.sample_rate;
    // A representative excerpt: skip the intro, take `secs`.
    let total = buf.samples.len() / src_ch;
    let take = (secs * src_rate as f64) as usize;
    let from = (total / 4).min(total.saturating_sub(take));
    let excerpt = &buf.samples[from * src_ch..(from + take.min(total - from)) * src_ch];
    let mut rs = audio_resample::StreamResampler::new(src_rate, rate, src_ch)?;
    let mut res = Vec::new();
    rs.process(excerpt, &mut res)?;
    rs.finish(&mut res)?;
    let frames = res.len() / src_ch;
    // Map source channels to the path's channels (stereo to stereo; mono to every channel).
    let mut stim = vec![0.0f32; frames * ch];
    for f in 0..frames {
        for c in 0..ch {
            stim[f * ch + c] = if c < src_ch {
                res[f * src_ch + c]
            } else if src_ch == 1 {
                res[f]
            } else {
                0.0
            };
        }
    }
    let lead = (0.5 * rate as f64) as usize;
    let mut padded = vec![0.0f32; lead * ch];
    padded.extend_from_slice(&stim);
    let r = play_and_capture(o, ch, padded, vec![lead], 0.8)?;
    let mut rows = Vec::new();
    for c in 0..ch.min(src_ch.max(1)) {
        let reference = channel_of(c, ch, &stim);
        let captured = channel_of(c, ch, &r.capture.samples);
        let (corr, _) = m::correlation_polarity(&reference, &captured);
        let rms = |x: &[f32]| {
            (x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
        };
        let (rr, rc) = (rms(&reference), rms(&captured));
        // The capture holds silence before and after the excerpt, so compare against the loudest stretch.
        let level_db = if rr > 0.0 && rc > 0.0 {
            let win = reference.len().min(captured.len());
            let cap_rms = captured
                .windows(win.max(1))
                .step_by(win.max(1) / 4 + 1)
                .map(rms)
                .fold(0.0, f64::max);
            20.0 * (cap_rms / rr).log10()
        } else {
            f64::NEG_INFINITY
        };
        let polarity = if corr.abs() < 0.2 {
            "silent"
        } else if corr > 0.0 {
            "normal"
        } else {
            "inverted"
        };
        let verdict = if corr > 0.98 {
            "intact"
        } else if corr > 0.5 {
            "processed"
        } else {
            "failed"
        };
        rows.push(ProgramRow {
            channel: pos_name(ch, c),
            correlation: corr,
            polarity,
            level_db: if level_db.is_finite() {
                level_db
            } else {
                -120.0
            },
            verdict,
            ok: verdict != "failed",
        });
    }
    // Latency of the excerpt itself: where its best match starts in the capture.
    let cap0 = channel_of(0, ch, &r.capture.samples);
    let (_, lag) = m::correlation_polarity(&channel_of(0, ch, &stim), &cap0);
    let latency_ms = r
        .capture
        .qpc_of_frame(lag)
        .zip(r.submit.first().copied())
        .and_then(|(q, s)| (s != 0 && q > s).then(|| (q - s) as f64 / HNS * 1000.0));
    let pass = !rows.is_empty() && rows.iter().all(|x| x.ok) && r.capture.discontinuities == 0;
    Ok(Report::Program(ProgramReport {
        path: r.path,
        file: file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        seconds: frames as f64 / rate as f64,
        rows,
        latency_ms,
        discontinuities: r.capture.discontinuities,
        pass,
    }))
}

/// Opens the endpoint in exclusive mode with silence and checks it runs in real time.
pub fn exclusive(
    device: Option<String>,
    layout: ChannelLayout,
    rate: u32,
    low_latency: bool,
) -> Result<Report, String> {
    let mut stream = w::open_stream(
        w::StreamOptions {
            device,
            layout,
            sample_rate: rate,
            allow_engine_convert: false,
            low_latency,
            exclusive: true,
            raw: false,
        },
        Box::new(|out: &mut [f32]| out.fill(0.0)),
    )
    .map_err(|e| e.to_string())?;
    let i = stream.info.clone();
    std::thread::sleep(Duration::from_millis(1500));
    let clock = stream.clock();
    let rendered = stream.frames_rendered();
    let expected = rate as u64 * 3 / 2;
    let pass = stream.is_running() && !stream.device_lost() && rendered * 10 >= expected * 8;
    let underruns = stream.underruns();
    stream.stop();
    Ok(Report::Exclusive(ExclusiveReport {
        device: i.device_name,
        format: i.stream_format.to_string(),
        endpoint_kind: format!("{:?}", i.endpoint_kind),
        buffer_frames: i.buffer_frames,
        period_ms: i.period_ms,
        played_frames: clock.map(|c| c.played_frames),
        written_frames: clock.map(|c| c.written_frames),
        clock_latency_ms: clock.map(|c| c.latency_ms),
        rendered_frames: rendered,
        expected_frames: expected,
        underruns,
        pass,
    }))
}

// ------------------------------------------------------------------ sleep / resume watch

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ResumeStatus {
    pub running: bool,
    pub elapsed_secs: f64,
    pub resumes: u32,
    pub recoveries: u32,
    pub slowest_ms: f64,
    pub events: Vec<String>,
    pub error: Option<String>,
}

/// Holds a silent output stream open, notices a sleep/resume (wall clock jump), a lost device or a
/// stalled stream, reopens it and records how long recovery took.
pub struct ResumeWatch {
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<ResumeStatus>>,
    join: Option<JoinHandle<()>>,
}

impl ResumeWatch {
    pub fn start(device: Option<String>, rate: u32) -> Result<Self, String> {
        let open = move || {
            w::open_stream(
                w::StreamOptions {
                    device: device.clone(),
                    layout: ChannelLayout::Stereo,
                    sample_rate: rate,
                    allow_engine_convert: true,
                    low_latency: false,
                    exclusive: false,
                    raw: false,
                },
                Box::new(|out: &mut [f32]| out.fill(0.0)),
            )
            .map_err(|e| e.to_string())
        };
        let mut stream = open()?;
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(ResumeStatus {
            running: true,
            events: vec![format!("watching '{}'", stream.info.device_name)],
            ..Default::default()
        }));
        let (st, sp) = (status.clone(), stop.clone());
        let join = std::thread::spawn(move || {
            let t0 = Instant::now();
            let log = |f: &dyn Fn(&mut ResumeStatus)| {
                if let Ok(mut s) = st.lock() {
                    f(&mut s)
                }
            };
            let (mut last_wall, mut last_frames) = (std::time::SystemTime::now(), 0u64);
            while !sp.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(250));
                let now = std::time::SystemTime::now();
                let gap = now
                    .duration_since(last_wall)
                    .unwrap_or_default()
                    .as_secs_f64();
                last_wall = now;
                let slept = gap > 3.0;
                let frames = stream.frames_rendered();
                let stalled = frames == last_frames;
                last_frames = frames;
                log(&|s| s.elapsed_secs = t0.elapsed().as_secs_f64());
                if slept || stalled || stream.device_lost() || !stream.is_running() {
                    let why = if slept {
                        format!("resume detected: clock jumped {gap:.1} s")
                    } else {
                        format!(
                            "stream fault: {}",
                            stream.error().unwrap_or_else(|| "stalled".into())
                        )
                    };
                    log(&|s| {
                        if slept {
                            s.resumes += 1
                        }
                        s.events.push(why.clone())
                    });
                    let r0 = Instant::now();
                    stream.stop();
                    let mut reopened = None;
                    while r0.elapsed() < Duration::from_secs(20) && !sp.load(Ordering::Acquire) {
                        if let Ok(s) = open() {
                            reopened = Some(s);
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(250));
                    }
                    let ms = r0.elapsed().as_secs_f64() * 1000.0;
                    match reopened {
                        Some(s) => {
                            stream = s;
                            std::thread::sleep(Duration::from_millis(500));
                            if stream.frames_rendered() == 0 || !stream.is_running() {
                                log(&|s| {
                                    s.error = Some("stream reopened but is not rendering".into())
                                });
                                break;
                            }
                            last_frames = stream.frames_rendered();
                            log(&|s| {
                                s.recoveries += 1;
                                s.slowest_ms = s.slowest_ms.max(ms);
                                s.events.push(format!("recovered after {ms:.0} ms"));
                            });
                        }
                        None => {
                            log(&|s| {
                                s.error = Some(format!(
                                    "could not reopen the output within 20 s ({ms:.0} ms)"
                                ))
                            });
                            break;
                        }
                    }
                }
            }
            log(&|s| s.running = false);
        });
        Ok(Self {
            stop,
            status,
            join: Some(join),
        })
    }

    pub fn status(&self) -> ResumeStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn stop(&mut self) -> ResumeStatus {
        self.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        self.status()
    }
}

impl Drop for ResumeWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}
