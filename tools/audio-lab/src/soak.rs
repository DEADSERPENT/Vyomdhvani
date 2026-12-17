//! Long-run playback soak test (blueprint sections 11 and 13): plays real files through the live
//! engine and a real endpoint while continuously switching tracks, modes and seek positions, and
//! reports underruns, buffer health and process memory growth.

use audio_engine::{BinauralOrbitParams, Engine, PlayState, SinkKind, SpatialMode};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::GetCurrentProcess;

fn working_set_mb() -> f64 {
    unsafe {
        let mut c = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb);
        c.WorkingSetSize as f64 / 1_048_576.0
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (self.next() >> 11) as f64 / (1u64 << 53) as f64 * (hi - lo)
    }
}

pub fn run(minutes: f64, device: Option<String>, volume: f32, dir: PathBuf) -> Result<(), String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                ["mp3", "flac", "wav", "m4a", "ogg", "aac"].contains(&e.to_lowercase().as_str())
            })
        })
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("no audio files in {}", dir.display()));
    }

    let hrtf = audio_engine::hrtf_availability().available;
    let mut modes: Vec<(&str, SpatialMode)> = vec![
        ("original", SpatialMode::Bypass),
        ("8D orbit", SpatialMode::Orbit(Default::default())),
        ("5.1 upmix", SpatialMode::Upmix(Default::default())),
    ];
    if hrtf {
        modes.push((
            "HRTF orbit",
            SpatialMode::BinauralOrbit(BinauralOrbitParams {
                mix: 1.0,
                ..Default::default()
            }),
        ));
        modes.push((
            "virtual 5.1",
            SpatialMode::VirtualSurround(audio_upmix::UpmixParams::ambient()),
        ));
        modes.push((
            "virtual 7.1",
            SpatialMode::VirtualSurround71(audio_upmix::UpmixParams::ambient()),
        ));
    }

    println!(
        "soak: {minutes:.1} min, {} file(s), {} modes, device {}, volume {volume:.2}",
        files.len(),
        modes.len(),
        device.as_deref().unwrap_or("system default")
    );
    let mut e = Engine::new(SinkKind::Device(device));
    e.set_volume(volume);
    let mut rng = Rng(0x5DEECE66D);

    let total = Duration::from_secs_f64(minutes * 60.0);
    let start = Instant::now();
    let mut file_idx = 0usize;
    let mut mode_idx = 0usize;
    e.load(&files[0])?;
    e.play()?;

    let (mut next_mode, mut next_seek, mut next_track, mut next_report) = (
        start + Duration::from_secs(15),
        start + Duration::from_secs(10),
        start + Duration::from_secs(45),
        start + Duration::from_secs(30),
    );
    let mut min_buffer = f64::MAX;
    // The ring is legitimately empty for a moment after a seek, mode rebuild or track load, so the
    // buffer figure only counts steady-state playback (underruns are counted regardless).
    let mut last_event = start;
    let mut low_reports = 0u32;
    let (mut last_underruns, mut underruns_seen, mut worst_total_underruns) = (0u32, 0u32, 0u32);
    let mem_start = working_set_mb();
    let mut mem_samples: Vec<(f64, f64)> = vec![(0.0, mem_start)];
    let mut next_mem = start + Duration::from_secs(5);
    let (mut switches, mut seeks, mut tracks) = (0u32, 0u32, 1u32);
    let mut errors: Vec<String> = Vec::new();

    while start.elapsed() < total {
        std::thread::sleep(Duration::from_millis(200));
        let now = Instant::now();

        if let Some(st) = e.status() {
            if st.position_secs > 1.0
                && st.state == PlayState::Playing
                && !st.finished
                && now.duration_since(last_event) > Duration::from_millis(2500)
            {
                min_buffer = min_buffer.min(st.buffered_ms);
                if st.buffered_ms < 100.0 && low_reports < 8 {
                    low_reports += 1;
                    println!("  [diag] buffer {:.0} ms at {:.1}s, {:.1}s after last event, position {:.1}s of {:?}, state {:?}, finished {}", st.buffered_ms, start.elapsed().as_secs_f64(), now.duration_since(last_event).as_secs_f64(), st.position_secs, st.duration_secs.map(|d| d as i64), st.state, st.finished);
                }
            }
            if st.underruns > last_underruns {
                underruns_seen += st.underruns - last_underruns;
            }
            last_underruns = st.underruns;
            worst_total_underruns = worst_total_underruns.max(st.underruns);
            if st.device_lost {
                errors.push("device lost".into());
                break;
            }
            if let Some(err) = &st.error {
                if !errors.contains(err) {
                    errors.push(err.clone());
                }
            }
            if st.finished {
                // Reached the end of a track: move on.
                file_idx = (file_idx + 1) % files.len();
                e.load(&files[file_idx])?;
                e.play()?;
                tracks += 1;
                last_underruns = 0;
                last_event = now;
            }
        }

        if now >= next_seek {
            next_seek = now + Duration::from_secs_f64(rng.range(8.0, 25.0));
            if let Some(d) = e.track().and_then(|t| t.duration_secs) {
                let _ = e.seek(rng.range(0.0, d - 10.0));
                seeks += 1;
                last_event = now;
            }
        }
        if now >= next_mode {
            next_mode = now + Duration::from_secs_f64(rng.range(12.0, 30.0));
            mode_idx = (mode_idx + 1) % modes.len();
            last_event = now;
            match e.set_mode(modes[mode_idx].1) {
                Ok(()) => switches += 1,
                Err(err) => errors.push(format!("mode {}: {err}", modes[mode_idx].0)),
            }
            last_underruns = e.status().map(|s| s.underruns).unwrap_or(0); // a rebuild resets the counter
        }
        if now >= next_track {
            next_track = now + Duration::from_secs_f64(rng.range(40.0, 70.0));
            file_idx = (file_idx + 1) % files.len();
            match e.load(&files[file_idx]) {
                Ok(_) => {
                    let _ = e.play();
                    tracks += 1;
                    last_underruns = 0;
                    last_event = now;
                }
                Err(err) => errors.push(format!("load: {err}")),
            }
        }
        if now >= next_mem {
            next_mem = now + Duration::from_secs(5);
            mem_samples.push((start.elapsed().as_secs_f64(), working_set_mb()));
        }
        if now >= next_report {
            next_report = now + Duration::from_secs(30);
            println!(
                "  {:>6.1} min  mode {:<11} track {}  underruns {}  min buffer {:>4.0} ms  working set {:.0} MB",
                start.elapsed().as_secs_f64() / 60.0,
                modes[mode_idx].0,
                file_idx + 1,
                underruns_seen,
                if min_buffer == f64::MAX { 0.0 } else { min_buffer },
                mem_samples.last().map(|m| m.1).unwrap_or(0.0)
            );
        }
    }
    drop(e);

    // Memory growth: least-squares slope over the second half (after caches and ring buffers settle).
    let half: Vec<&(f64, f64)> = mem_samples.iter().skip(mem_samples.len() / 2).collect();
    let slope_valid = start.elapsed() >= Duration::from_secs(600);
    let slope_mb_per_hour = if slope_valid && half.len() >= 4 {
        let n = half.len() as f64;
        let (sx, sy): (f64, f64) = half.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
        let (mx, my) = (sx / n, sy / n);
        let (num, den) = half.iter().fold((0.0, 0.0), |a, p| {
            (a.0 + (p.0 - mx) * (p.1 - my), a.1 + (p.0 - mx).powi(2))
        });
        if den > 0.0 {
            num / den * 3600.0
        } else {
            0.0
        }
    } else {
        0.0
    };
    let peak = mem_samples.iter().map(|m| m.1).fold(0.0, f64::max);

    println!("\n== soak report ==");
    println!(
        "duration:          {:.1} min",
        start.elapsed().as_secs_f64() / 60.0
    );
    println!("track loads:       {tracks}   mode switches: {switches}   seeks: {seeks}");
    println!("underruns:         {underruns_seen}");
    println!(
        "lowest buffer:     {:.0} ms",
        if min_buffer == f64::MAX {
            0.0
        } else {
            min_buffer
        }
    );
    if slope_valid {
        println!("working set:       start {mem_start:.0} MB, peak {peak:.0} MB, slope {slope_mb_per_hour:+.1} MB/h (second half)");
    } else {
        println!("working set:       start {mem_start:.0} MB, peak {peak:.0} MB, growth slope n/a (judged only on runs of 10 min or more)");
    }
    println!(
        "errors:            {}",
        if errors.is_empty() {
            "none".to_string()
        } else {
            errors.join("; ")
        }
    );
    let pass = underruns_seen == 0 && errors.is_empty() && slope_mb_per_hour < 30.0;
    println!("result:            {}", if pass { "PASS" } else { "FAIL" });
    if pass {
        Ok(())
    } else {
        Err("soak test failed".into())
    }
}
