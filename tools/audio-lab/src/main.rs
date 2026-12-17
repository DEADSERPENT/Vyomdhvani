//! audio-lab: headless test harness (blueprint section 10.1). No UI dependency.

#[cfg(windows)]
mod hw;
#[cfg(windows)]
mod soak;

use audio_diagnostics as diag;
use audio_export::{write_wav, WavFormat};
use audio_graph::{BinauralOrbitParams, GraphConfig, Mode};
use audio_spatial::OrbitParams;
use audio_types::{AudioBuffer, ChannelLayout};
use audio_upmix::{LfeMode, UpmixParams};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
audio-lab <command>

  inspect <file>
  sofa <file.sofa>                      inspect and validate an HRTF set (SimpleFreeFieldHRIR)
  decode <input> --raw-f32 <output>
  render <input> --mode bypass|orbit|upmix-5.1|upmix-7.1|hrtf-orbit|virtual-5.1|virtual-7.1 --output <file.wav>
         [--format pcm16|pcm24|pcm32|float32] [--rate <hz>] [--gain-db <n>] [--no-limiter] [--bass]
         [--period <s>] [--mix <0-1>] [--depth <0-1>] [--profile clean|ambient] [--lfe] [--force]
  signal generate --kind silence|impulse|sine|sweep|white|pink|phase-inverted|hard-left|hard-right|mono|clipped
         --output <file.wav> [--secs <n>] [--rate <hz>] [--freq <hz>] [--channels <n>] [--force]
  analyze <file> [--report <report.json>]
  device list
  device probe [<id-or-name>]
  play <file> [--device <id-or-name>] [--volume <0-1>] [--secs <n>] [--seek <s>]
       [--mode bypass|orbit|upmix-5.1|upmix-7.1|hrtf-orbit|virtual-5.1|virtual-7.1] [--output stereo|5.1|7.1]
  channel-test --layout stereo|5.1|7.1|7.1wide [--output <file.wav>] [--device [<id-or-name>]] [--force]
  benchmark [--mode <mode>] [--seconds <n>]
  measure latency|polarity|sweep|program <file> [--device <out>] [--input <capture-device>] [--runs <n>] [--channel <n>] [--secs <n>] [--output <ir.wav>] [--exclusive]
  measure exclusive [--device <id-or-name>] [--layout stereo|5.1|7.1|7.1wide] [--rate <hz>]
  measure resume [--device <id-or-name>] [--minutes <n>]
  volume [--device <id-or-name>] [--set <0-1>] [--mute on|off]
  soak [--minutes <n>] [--dir <folder>] [--device <id-or-name>] [--volume <0-1>]
";

pub struct Args {
    pub pos: Vec<String>,
    opts: Vec<(String, Option<String>)>,
}

impl Args {
    fn parse(raw: Vec<String>) -> Self {
        let (mut pos, mut opts) = (Vec::new(), Vec::new());
        let mut it = raw.into_iter().peekable();
        while let Some(a) = it.next() {
            if let Some(name) = a.strip_prefix("--") {
                let val = match it.peek() {
                    Some(n) if !n.starts_with("--") => it.next(),
                    _ => None,
                };
                opts.push((name.to_string(), val));
            } else {
                pos.push(a);
            }
        }
        Self { pos, opts }
    }
    pub fn get(&self, k: &str) -> Option<&str> {
        self.opts
            .iter()
            .find(|(n, _)| n == k)
            .and_then(|(_, v)| v.as_deref())
    }
    pub fn flag(&self, k: &str) -> bool {
        self.opts.iter().any(|(n, _)| n == k)
    }
    pub fn num<T: std::str::FromStr>(&self, k: &str, default: T) -> Result<T, String> {
        match self.get(k) {
            None => Ok(default),
            Some(v) => v
                .parse()
                .map_err(|_| format!("invalid value for --{k}: {v}")),
        }
    }
    fn required(&self, k: &str) -> Result<&str, String> {
        self.get(k).ok_or_else(|| format!("missing --{k}"))
    }
}

fn parse_format(s: Option<&str>) -> Result<WavFormat, String> {
    match s.unwrap_or("float32") {
        "pcm16" => Ok(WavFormat::Pcm16),
        "pcm24" => Ok(WavFormat::Pcm24),
        "pcm32" => Ok(WavFormat::Pcm32),
        "float32" => Ok(WavFormat::Float32),
        o => Err(format!("unknown format {o}")),
    }
}

fn load(path: &str) -> Result<AudioBuffer, String> {
    let (buf, report) = audio_decode::decode_file(Path::new(path)).map_err(|e| e.to_string())?;
    if report.skipped_packets > 0 || report.sanitised_samples > 0 {
        eprintln!(
            "warning: skipped {} undecodable packets, sanitised {} non-finite samples",
            report.skipped_packets, report.sanitised_samples
        );
    }
    Ok(buf)
}

fn print_metrics(buf: &AudioBuffer) {
    let m = diag::measure(buf);
    println!(
        "frames: {}  duration: {:.3}s  non-finite: {}",
        m.frames,
        buf.duration_secs(),
        m.non_finite
    );
    let names: Vec<&str> = buf
        .spec
        .layout
        .map(|l| l.positions().iter().map(|p| p.short_name()).collect())
        .unwrap_or_default();
    for (i, c) in m.channels.iter().enumerate() {
        let name = names.get(i).copied().unwrap_or("?");
        println!(
            "  ch{i} {name:<3} rms {:>8.2} dBFS  peak {:>8.2} dBFS  dc {:+.6}",
            diag::dbfs(c.rms),
            diag::dbfs(c.peak),
            c.dc
        );
    }
    if buf.spec.channels == 2 {
        println!("  L/R correlation: {:+.4}", diag::correlation(buf, 0, 1));
    }
}

fn cmd_sofa(a: &Args) -> Result<(), String> {
    let path = a.pos.get(1).ok_or("sofa needs a file")?;
    let i = audio_sofa::inspect_file(path).map_err(|e| e.to_string())?;
    let m = &i.metadata;
    println!("file:          {path}");
    println!(
        "convention:    {} {} (SOFA {}, {})",
        i.conventions, i.convention_version, i.sofa_version, i.data_type
    );
    println!("title:         {}", m.title);
    println!(
        "database:      {} / {}",
        m.database_name, m.listener_short_name
    );
    println!("organisation:  {}", m.organization);
    println!(
        "licence:       {}",
        if m.license.is_empty() {
            "(none stated)"
        } else {
            &m.license
        }
    );
    println!("sample rate:   {} Hz", i.sample_rate_hz);
    println!(
        "measurements:  {} directions, {} receivers, {} samples ({:.2} ms)",
        i.measurements,
        i.receivers,
        i.samples,
        i.response_duration_ms()
    );
    println!(
        "radius:        {:.2} to {:.2} m",
        i.radius_min_m, i.radius_max_m
    );
    println!(
        "elevation:     {:.0} to {:.0} degrees",
        i.elevation_min_deg, i.elevation_max_deg
    );
    println!("largest hole:  {:.1} degrees", i.max_gap_deg);
    for w in &i.warnings {
        println!("warning:       {w}");
    }
    Ok(())
}

fn cmd_inspect(a: &Args) -> Result<(), String> {
    let path = a.pos.get(1).ok_or("inspect needs a file")?;
    let i = audio_decode::inspect(Path::new(path)).map_err(|e| e.to_string())?;
    println!("file:        {path}");
    println!("codec:       {}", i.codec);
    println!("sample rate: {} Hz", i.sample_rate);
    println!(
        "channels:    {} ({})",
        i.channels,
        i.layout
            .map(|l| l.to_string())
            .unwrap_or_else(|| "no standard layout".into())
    );
    if let Some(b) = i.bits_per_sample {
        println!("bit depth:   {b}");
    }
    match (i.total_frames, i.duration_secs()) {
        (Some(f), Some(d)) => println!("length:      {f} frames ({d:.3}s)"),
        _ => println!("length:      unknown"),
    }
    Ok(())
}

fn cmd_decode(a: &Args) -> Result<(), String> {
    let input = a.pos.get(1).ok_or("decode needs an input file")?;
    let out = a.required("raw-f32")?;
    let buf = load(input)?;
    let bytes: Vec<u8> = buf.samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    std::fs::write(out, bytes).map_err(|e| e.to_string())?;
    println!(
        "wrote {} frames, {} ch, {} Hz (interleaved f32le) to {out}",
        buf.frames(),
        buf.spec.channels,
        buf.spec.sample_rate
    );
    Ok(())
}

fn parse_mode(a: &Args) -> Result<(Mode, ChannelLayout), String> {
    let d = OrbitParams::default();
    let upmix = |layout| -> Result<(Mode, ChannelLayout), String> {
        let mut p = match a.get("profile").unwrap_or("clean") {
            "clean" => UpmixParams::clean(),
            "ambient" => UpmixParams::ambient(),
            o => return Err(format!("unknown profile {o}")),
        };
        if a.flag("lfe") {
            p.lfe = LfeMode::Synthetic {
                crossover_hz: 120.0,
                level_db: 0.0,
            };
        }
        Ok((Mode::Upmix(p), layout))
    };
    match a.get("mode").unwrap_or("bypass") {
        "bypass" => Ok((Mode::Bypass, ChannelLayout::Stereo)),
        "orbit" => Ok((
            Mode::Orbit(OrbitParams {
                period_secs: a.num("period", d.period_secs)?,
                mix: a.num("mix", d.mix)?,
                depth: a.num("depth", d.depth)?,
                phase0: 0.0,
            }),
            ChannelLayout::Stereo,
        )),
        "upmix-5.1" => upmix(ChannelLayout::Surround51),
        "upmix-7.1" => upmix(ChannelLayout::Surround71),
        "hrtf-orbit" => Ok((
            Mode::BinauralOrbit(BinauralOrbitParams {
                period_secs: a.num("period", 20.0)?,
                mix: a.num("mix", 0.6)?,
                elevation_deg: a.num("elevation", 0.0)?,
            }),
            ChannelLayout::Stereo,
        )),
        "virtual-5.1" => upmix(ChannelLayout::Stereo).map(|(m, _)| match m {
            Mode::Upmix(p) => (Mode::VirtualSurround(p), ChannelLayout::Stereo),
            other => (other, ChannelLayout::Stereo),
        }),
        "virtual-7.1" => upmix(ChannelLayout::Stereo).map(|(m, _)| match m {
            Mode::Upmix(p) => (Mode::VirtualSurround71(p), ChannelLayout::Stereo),
            other => (other, ChannelLayout::Stereo),
        }),
        m => Err(format!("unknown mode '{m}' (bypass, orbit, upmix-5.1, upmix-7.1, hrtf-orbit, virtual-5.1, virtual-7.1)")),
    }
}

fn graph_config(a: &Args, mode: Mode, layout: ChannelLayout) -> Result<GraphConfig, String> {
    let mut cfg = GraphConfig::new(mode);
    cfg.params.gain_db = a.num("gain-db", 0.0)?;
    cfg.params.limiter_enabled = !a.flag("no-limiter");
    cfg.params.bass_management = a.flag("bass") && layout.channel_count() >= 6;
    Ok(cfg)
}

fn cmd_render(a: &Args) -> Result<(), String> {
    let input = a.pos.get(1).ok_or("render needs an input file")?;
    let output = PathBuf::from(a.required("output")?);
    let fmt = parse_format(a.get("format"))?;
    if Path::new(input) == output.as_path() {
        return Err("refusing to write over the source file".into());
    }
    let mut src = load(input)?;
    if let Some(rate) = a.get("rate") {
        let rate: u32 = rate.parse().map_err(|_| "invalid --rate")?;
        src = audio_resample::resample_buffer(&src, rate)?;
    }
    let (mode, mut layout) = parse_mode(a)?;
    if matches!(mode, Mode::Bypass) && src.spec.channels > 2 {
        layout = src
            .spec
            .layout
            .ok_or("source has no known channel layout")?;
    }
    let cfg = graph_config(a, mode, layout)?;
    let out = audio_export::render_offline(&src, cfg, layout).map_err(|e| e.to_string())?;
    let info = write_wav(&output, &out, fmt, a.flag("force")).map_err(|e| e.to_string())?;
    let tp = diag::true_peak(&out).into_iter().fold(0.0f64, f64::max);
    println!("wrote {} : {:?}", output.display(), info);
    println!("true peak: {:.2} dBTP", diag::dbfs(tp));
    Ok(())
}

fn cmd_signal(a: &Args) -> Result<(), String> {
    if a.pos.get(1).map(String::as_str) != Some("generate") {
        return Err("usage: signal generate --kind ...".into());
    }
    let (rate, secs, freq, ch): (u32, f64, f64, usize) = (
        a.num("rate", 48000)?,
        a.num("secs", 2.0)?,
        a.num("freq", 1000.0)?,
        a.num("channels", 2)?,
    );
    let buf = match a.required("kind")? {
        "silence" => diag::silence(rate, secs, ch),
        "impulse" => diag::impulse(rate, secs, ch),
        "sine" => diag::sine(rate, secs, freq, 0.5, ch),
        "sweep" => diag::log_sweep(
            rate,
            secs,
            20.0,
            20000.0_f64.min(rate as f64 / 2.0 * 0.95),
            0.5,
            ch,
        ),
        "white" => diag::white_noise(rate, secs, 0.5, ch),
        "pink" => diag::pink_noise(rate, secs, 0.5, ch),
        "phase-inverted" => diag::phase_inverted(rate, secs, freq, 0.5),
        "hard-left" => diag::stereo_tones(rate, secs, freq, 0.0, 0.5),
        "hard-right" => diag::stereo_tones(rate, secs, 0.0, freq, 0.5),
        "mono" => diag::stereo_tones(rate, secs, freq, freq, 0.5),
        // Overdriven sine, hard-clipped at full scale: exercises the limiter and overload paths.
        "clipped" => {
            let mut b = diag::sine(rate, secs, freq, 1.0, ch);
            for v in b.samples.iter_mut() {
                *v = (*v * 4.0).clamp(-1.0, 1.0);
            }
            b
        }
        k => return Err(format!("unknown signal kind {k}")),
    };
    let output = PathBuf::from(a.required("output")?);
    let info =
        write_wav(&output, &buf, WavFormat::Float32, a.flag("force")).map_err(|e| e.to_string())?;
    println!("wrote {} : {:?}", output.display(), info);
    Ok(())
}

fn cmd_channel_test(a: &Args) -> Result<(), String> {
    let layout = match a.required("layout")? {
        "stereo" => ChannelLayout::Stereo,
        "5.1" => ChannelLayout::Surround51,
        "7.1" => ChannelLayout::Surround71,
        "7.1wide" => ChannelLayout::Surround71Wide,
        l => return Err(format!("unknown layout {l}")),
    };
    let buf = diag::channel_id(48000, layout, 2.0);
    println!("channel order and tones (2 s each, -30 dBFS, LFE limited to 1 s):");
    for p in layout.positions() {
        println!(
            "  {:<3} {:>5.0} Hz",
            p.short_name(),
            diag::channel_tone_hz(*p)
        );
    }
    if let Some(out) = a.get("output") {
        let info = write_wav(Path::new(out), &buf, WavFormat::Float32, a.flag("force"))
            .map_err(|e| e.to_string())?;
        println!("wrote {out} : {info:?}");
    }
    if a.flag("device") {
        #[cfg(windows)]
        {
            let mut tmp = std::env::temp_dir();
            tmp.push(format!("vyom_channel_test_{}.wav", std::process::id()));
            let _ = std::fs::remove_file(&tmp);
            write_wav(&tmp, &buf, WavFormat::Float32, false).map_err(|e| e.to_string())?;
            println!("Playing test tones at low level; each channel plays alone.");
            let r = play_file(
                &tmp,
                a.get("device"),
                0.5,
                Some(layout),
                Mode::Bypass,
                None,
                None,
            );
            let _ = std::fs::remove_file(&tmp);
            return r;
        }
        #[cfg(not(windows))]
        return Err("device playback is Windows-only".into());
    }
    if a.get("output").is_none() {
        return Err("give --output <file.wav> and/or --device [<id-or-name>]".into());
    }
    Ok(())
}

fn json_num(v: Option<f64>) -> String {
    v.map_or("null".to_string(), |x| format!("{x:.3}"))
}

fn cmd_analyze(a: &Args) -> Result<(), String> {
    let path = a.pos.get(1).ok_or("analyze needs a file")?;
    let buf = load(path)?;
    println!("{} Hz, {} ch", buf.spec.sample_rate, buf.spec.channels);
    print_metrics(&buf);
    let tp = diag::true_peak(&buf);
    println!(
        "  true peak: {}",
        tp.iter()
            .map(|p| format!("{:.2} dBTP", diag::dbfs(*p)))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let loud = audio_analysis::measure_loudness(&buf);
    let fmt =
        |v: Option<f64>, unit: &str| v.map_or("n/a".to_string(), |x| format!("{x:.1} {unit}"));
    println!(
        "  loudness (BS.1770-4 / EBU R128): integrated {}, range {}, momentary max {}, short-term max {}",
        fmt(loud.integrated, "LUFS"),
        fmt(loud.range_lu, "LU"),
        fmt(loud.momentary_max, "LUFS"),
        fmt(loud.short_term_max, "LUFS")
    );
    if let Some(report) = a.get("report") {
        let m = diag::measure(&buf);
        let ch: Vec<String> = m
            .channels
            .iter()
            .zip(&tp)
            .map(|(c, t)| {
                format!(
                    "{{\"rms_dbfs\":{:.3},\"peak_dbfs\":{:.3},\"true_peak_dbtp\":{:.3},\"dc\":{:.8}}}",
                    diag::dbfs(c.rms),
                    diag::dbfs(c.peak),
                    diag::dbfs(*t),
                    c.dc
                )
            })
            .collect();
        let json = format!(
            "{{\"file\":{:?},\"sample_rate\":{},\"channels\":{},\"frames\":{},\"non_finite\":{},\"loudness\":{{\"integrated_lufs\":{},\"range_lu\":{},\"momentary_max_lufs\":{},\"short_term_max_lufs\":{},\"true_peak_dbtp\":{:.3}}},\"per_channel\":[{}]}}\n",
            path,
            buf.spec.sample_rate,
            buf.spec.channels,
            m.frames,
            m.non_finite,
            json_num(loud.integrated),
            json_num(loud.range_lu),
            json_num(loud.momentary_max),
            json_num(loud.short_term_max),
            loud.true_peak_dbtp,
            ch.join(",")
        );
        std::fs::write(report, json).map_err(|e| e.to_string())?;
        println!("wrote report {report}");
    }
    Ok(())
}

#[cfg(windows)]
fn cmd_volume(a: &Args) -> Result<(), String> {
    let ctl =
        audio_output_wasapi::open_volume(a.get("device"), |_| {}).map_err(|e| e.to_string())?;
    if let Some(v) = a.get("set") {
        let v: f32 = v.parse().map_err(|_| "invalid --set (0..1)")?;
        ctl.set_volume(v).map_err(|e| e.to_string())?;
    }
    if let Some(m) = a.get("mute") {
        ctl.set_mute(matches!(m, "on" | "true" | "1"))
            .map_err(|e| e.to_string())?;
    }
    let s = ctl.get().map_err(|e| e.to_string())?;
    println!(
        "system volume: {:.0} %  muted: {}",
        s.volume * 100.0,
        s.muted
    );
    Ok(())
}

#[cfg(not(windows))]
fn cmd_volume(_: &Args) -> Result<(), String> {
    Err("volume control is Windows-only".into())
}

#[cfg(windows)]
fn cmd_soak(a: &Args) -> Result<(), String> {
    let minutes: f64 = a.num("minutes", 2.0)?;
    let dir = PathBuf::from(a.get("dir").unwrap_or("Test Audio"));
    soak::run(
        minutes,
        a.get("device").map(str::to_string),
        a.num("volume", 0.1)?,
        dir,
    )
}

#[cfg(not(windows))]
fn cmd_soak(_: &Args) -> Result<(), String> {
    Err("soak test is Windows-only".into())
}

fn cmd_benchmark(a: &Args) -> Result<(), String> {
    let secs: f64 = a.num("seconds", 30.0)?;
    let (mode, layout) = parse_mode(a)?;
    let cfg = graph_config(a, mode, layout)?;
    let src = diag::pink_noise(48000, secs, 0.4, 2);
    let start = std::time::Instant::now();
    let out = audio_export::render_offline(&src, cfg, layout).map_err(|e| e.to_string())?;
    let el = start.elapsed().as_secs_f64();
    println!(
        "{:?} -> {layout}: {secs:.0} s of audio in {:.3} s ({:.0}x realtime, {:.2}% of one core at real time)",
        mode,
        el,
        secs / el,
        el / secs * 100.0
    );
    println!("output finite: {}", out.non_finite_count() == 0);
    Ok(())
}

#[cfg(windows)]
fn cmd_measure(a: &Args) -> Result<(), String> {
    hw::run(a)
}

#[cfg(not(windows))]
fn cmd_measure(_: &Args) -> Result<(), String> {
    Err("hardware measurements are Windows-only".into())
}

#[cfg(windows)]
fn cmd_device(a: &Args) -> Result<(), String> {
    use audio_output_wasapi as w;
    match a.pos.get(1).map(String::as_str) {
        Some("list") => {
            for (i, d) in w::list_devices()
                .map_err(|e| e.to_string())?
                .iter()
                .enumerate()
            {
                println!(
                    "[{i}] {}{}\n    id: {}",
                    d.name,
                    if d.is_default { "  (default)" } else { "" },
                    d.id
                );
            }
            Ok(())
        }
        Some("probe") => {
            let r = w::probe_device(a.pos.get(2).map(String::as_str)).map_err(|e| e.to_string())?;
            println!("device:  {}\nid:      {}", r.name, r.id);
            println!("mix:     {}", r.mix);
            let ms = |h: i64| h as f64 / 10_000.0;
            println!(
                "device period: default {:.2} ms, minimum {:.2} ms",
                ms(r.device_period_hns.0),
                ms(r.device_period_hns.1)
            );
            match r.engine_periods {
                Some(p) => {
                    let f = |n: u32| n as f64 * 1000.0 / r.mix.sample_rate as f64;
                    println!(
                        "shared engine period (IAudioClient3): default {} fr ({:.2} ms), min {} fr ({:.2} ms), max {} fr, step {} fr",
                        p.default, f(p.default), p.min, f(p.min), p.max, p.fundamental
                    );
                }
                None => println!("shared engine period: IAudioClient3 not available"),
            }
            println!("shared-mode format support at {} Hz:", r.mix.sample_rate);
            for f in &r.formats {
                let s = match f.support {
                    w::Support::Yes => "yes".to_string(),
                    w::Support::No => "no".to_string(),
                    w::Support::ClosestMatch(m) => format!("closest: {m}"),
                };
                println!(
                    "  {:<10} {:<8} shared: {:<14} exclusive: {}",
                    f.layout.to_string(),
                    format!("{:?}", f.kind),
                    s,
                    if f.exclusive { "yes" } else { "no" }
                );
            }
            Ok(())
        }
        _ => Err("usage: device list | device probe [<id-or-name>]".into()),
    }
}

#[cfg(not(windows))]
fn cmd_device(_: &Args) -> Result<(), String> {
    Err("device commands are Windows-only".into())
}

#[cfg(windows)]
fn play_file(
    path: &Path,
    device: Option<&str>,
    volume: f32,
    output: Option<ChannelLayout>,
    mode: Mode,
    seek: Option<f64>,
    max_secs: Option<f64>,
) -> Result<(), String> {
    use audio_engine::{Engine, SinkKind};
    let mut e = Engine::new(SinkKind::Device(device.map(str::to_string)));
    e.set_volume(volume);
    e.set_mode(mode)?;
    if let Some(o) = output {
        e.set_output(o)?;
    }
    let info = e.load(path)?;
    println!(
        "track: {} Hz, {} ch ({}) -> {} Hz, {} output{}",
        info.source.sample_rate,
        info.source.channels,
        info.source
            .layout
            .map(|l| l.to_string())
            .unwrap_or_else(|| "?".into()),
        info.output_rate,
        info.output_layout,
        info.duration_secs
            .map(|d| format!(", {d:.1}s"))
            .unwrap_or_default()
    );
    if let Some(s) = seek {
        e.seek(s)?;
    }
    e.play()?;
    let mut last_print = std::time::Instant::now();
    let mut stream_line_shown = false;
    let mut worst_buffer = f64::MAX;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(50));
        let Some(st) = e.status() else { break };
        if !stream_line_shown {
            if let Some(s) = &st.stream {
                println!("stream: {s}");
                stream_line_shown = true;
            }
        }
        if st.position_secs > 0.3 {
            worst_buffer = worst_buffer.min(st.buffered_ms);
        }
        if last_print.elapsed().as_millis() > 500 {
            last_print = std::time::Instant::now();
            let pk = st
                .peaks
                .iter()
                .map(|p| format!("{:5.1}", diag::dbfs(*p as f64)))
                .collect::<Vec<_>>()
                .join(" ");
            println!(
                "  {:6.1}s  buffered {:4.0} ms  underruns {}  peaks dBFS [{pk}]  GR {:.1} dB",
                st.position_secs, st.buffered_ms, st.underruns, st.gain_reduction_db
            );
        }
        if st.device_lost {
            return Err(format!(
                "audio device was removed or invalidated{}",
                st.error.map(|e| format!(": {e}")).unwrap_or_default()
            ));
        }
        if st.finished || max_secs.map(|m| st.position_secs >= m).unwrap_or(false) {
            println!(
                "done: position {:.2}s, underruns {}, lowest buffer {:.0} ms",
                st.position_secs,
                st.underruns,
                if worst_buffer == f64::MAX {
                    0.0
                } else {
                    worst_buffer
                }
            );
            if let Some(err) = st.error {
                println!("note: {err}");
            }
            break;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn cmd_play(a: &Args) -> Result<(), String> {
    let path = a.pos.get(1).ok_or("play needs a file")?;
    let (mode, _) = parse_mode(a)?;
    let output = match a.get("output") {
        None => None,
        Some("stereo") => Some(ChannelLayout::Stereo),
        Some("5.1") => Some(ChannelLayout::Surround51),
        Some("7.1") => Some(ChannelLayout::Surround71),
        Some(o) => return Err(format!("unknown output {o}")),
    };
    let output = output.or(match a.get("mode") {
        Some("upmix-7.1") => Some(ChannelLayout::Surround71),
        _ => None,
    });
    let secs: Option<f64> = a
        .get("secs")
        .map(|s| s.parse().map_err(|_| "invalid --secs"))
        .transpose()?;
    let seek: Option<f64> = a
        .get("seek")
        .map(|s| s.parse().map_err(|_| "invalid --seek"))
        .transpose()?;
    play_file(
        Path::new(path),
        a.get("device"),
        a.num("volume", 0.5)?,
        output,
        mode,
        seek,
        secs.map(|s| s + seek.unwrap_or(0.0)),
    )
}

#[cfg(not(windows))]
fn cmd_play(_: &Args) -> Result<(), String> {
    Err("playback is Windows-only".into())
}

fn main() -> ExitCode {
    let a = Args::parse(std::env::args().skip(1).collect());
    let result = match a.pos.first().map(String::as_str) {
        Some("inspect") => cmd_inspect(&a),
        Some("sofa") => cmd_sofa(&a),
        Some("decode") => cmd_decode(&a),
        Some("render") => cmd_render(&a),
        Some("signal") => cmd_signal(&a),
        Some("channel-test") => cmd_channel_test(&a),
        Some("analyze") => cmd_analyze(&a),
        Some("benchmark") => cmd_benchmark(&a),
        Some("soak") => cmd_soak(&a),
        Some("volume") => cmd_volume(&a),
        Some("device") => cmd_device(&a),
        Some("measure") => cmd_measure(&a),
        Some("play") => cmd_play(&a),
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
