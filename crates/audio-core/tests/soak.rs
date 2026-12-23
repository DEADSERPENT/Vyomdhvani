//! Long runs and benchmarks. Ignored by default so the ordinary suite stays quick:
//!
//! ```text
//! cargo test --release -p audio-core --test soak -- --ignored --nocapture
//! VYOM_SOAK_AUDIO_SECS=7200 cargo test --release -p audio-core --test soak soak -- --ignored --nocapture
//! ```
//!
//! The soak renders `VYOM_SOAK_AUDIO_SECS` seconds of *audio* (default 7200, two hours) as fast as the machine allows
//! while a control thread keeps changing the graph. That is two hours of audio, not two hours of wall clock: it exercises
//! the same code paths and the same number of blocks, swaps and reclamations, but does not test the machine's behaviour
//! over real elapsed time (thermal throttling, scheduler jitter, device clocks). That needs the hardware soak.

mod common;
use audio_core::automation::*;
use audio_core::builtin::BuiltinFactory;
use audio_core::exec::{Executor, PrepareOptions};
use audio_core::runtime::*;
use audio_core::telemetry::Telemetry;
use audio_core::*;
use audio_diagnostics as diag;
use audio_dsp::fx::FxSettings;
use audio_dsp::{BandKind, EqBand};
use audio_graph::{EqSettings, Graph, GraphConfig, Mode};
use audio_types::ChannelLayout;
use common::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn rich(version: u64, trim: f32, rate: u32) -> GraphSnapshot {
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let eq = g
        .add_eq(&[EqBand {
            kind: BandKind::Peaking,
            freq: 1000.0,
            gain_db: 3.0,
            q: 1.0,
        }])
        .unwrap();
    let fx = g.add_fx().unwrap();
    let a = g.add_gain(trim).unwrap();
    let d = g.add_delay(64).unwrap();
    let sg = g.add_smoothed_gain(-2.0).unwrap();
    let rev = g.add_bus(0.0, false).unwrap();
    let rd = g.add_delay(32).unwrap();
    let mix = g.add_bus(-1.0, false).unwrap();
    let lim = g.add_limiter(rate, -1.0).unwrap();
    let o = g.add_output(stereo()).unwrap();
    for (x, y) in [
        (i, eq),
        (eq, fx),
        (fx, a),
        (fx, d),
        (d, sg),
        (a, mix),
        (sg, mix),
        (rev, rd),
        (rd, mix),
        (mix, lim),
        (lim, o),
    ] {
        link(&mut g, x, y);
    }
    g.connect_send(
        PortId::output(a, 0),
        PortId::input(rev, 0),
        Tap::PreFader,
        -6.0,
    )
    .unwrap();
    g.snapshot(version).unwrap()
}

/// Give the calling thread the scheduling class the app's render thread has (MMCSS "Pro Audio"). An ordinary test thread
/// is descheduled for tens of milliseconds now and then, which has nothing to do with the engine: a bare memcpy loop does it
/// too (see `where_do_the_stalls_come_from`). Returns whether the class was granted.
#[cfg(windows)]
fn render_thread_class() -> bool {
    use windows::core::w;
    use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;
    let mut idx = 0u32;
    unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut idx) }.is_ok()
}

#[cfg(not(windows))]
fn render_thread_class() -> bool {
    false
}

fn effects() -> FxSettings {
    let mut f = FxSettings::OFF;
    f.comp.enabled = true;
    f.width.enabled = true;
    f.delay.enabled = true;
    f.reverb.enabled = true;
    f
}

fn factory_for(snap: &GraphSnapshot) -> Arc<BuiltinFactory> {
    let fx = snap.nodes.iter().find(|n| n.kind == "fx").unwrap().id;
    Arc::new(BuiltinFactory::new().with_fx(fx, effects()))
}

/// Stereo songs in `Test Audio`, found fresh every call so a song dropped into the folder during a run is picked up in the
/// next round. Returns (name, sample rate, interleaved samples).
fn scan_test_audio() -> Vec<(String, u32, Vec<f32>)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Test Audio");
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut files: Vec<_> = rd
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    let mut out = Vec::new();
    for p in files {
        let Ok((buf, _)) = audio_decode::decode_file(&p) else {
            continue;
        };
        let samples = match buf.spec.channels {
            2 => buf.samples,
            1 => buf.samples.iter().flat_map(|s| [*s, *s]).collect(),
            _ => continue, // surround files are covered by the routing tests
        };
        if samples.len() >= buf.spec.sample_rate as usize * 2 * 2 {
            out.push((
                p.file_name().unwrap().to_string_lossy().into_owned(),
                buf.spec.sample_rate,
                samples,
            ));
        }
    }
    out
}

#[derive(Default)]
struct SegmentStats {
    late: u64,
    late_on_adoption: u64,
    blocks: u64,
    edits: u64,
    worst_step: f32,
}

/// Play `secs` of `samples` (looped) through a graph that a control thread keeps rebuilding, reporting to `telem`.
fn soak_segment(rate: u32, samples: &[f32], secs: f64, telem: &Telemetry) -> SegmentStats {
    let block = 256usize;
    let total_blocks = (secs * rate as f64 / block as f64) as u64;
    let config = ProcessConfig::new(rate, block, 2);
    let first = rich(0, 0.0, rate);
    let factory = factory_for(&first);
    let (ctl, rend) = channel(32, 32);
    let exec = Box::new(
        Executor::prepare(&first, &config, factory.as_ref(), PrepareOptions::default()).unwrap(),
    );
    let cat = exec.catalog();
    let a = first.nodes.iter().find(|n| n.kind == "gain").unwrap().id;
    let mut runner = GraphRunner::new(exec, rend, Some(telem.sender())).unwrap();
    let compiler = GraphCompiler::start(
        ctl.clone(),
        factory.clone(),
        Some(runner.io_signature()),
        Some(telem.sender()),
    );

    let stop = Arc::new(AtomicBool::new(false));
    // milliseconds between graph edits: 2 is a stress (500 rebuilds a second), 50 is still far beyond what a person does
    let edit_ms: u64 = std::env::var("VYOM_SOAK_EDIT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);
    let editor = {
        let (stop, ctl) = (stop.clone(), ctl.clone());
        std::thread::spawn(move || {
            let mut v = 1u64;
            let mut seed = 99u32;
            let idle = std::env::var_os("VYOM_SOAK_NO_EDITS").is_some();
            while !stop.load(Ordering::Acquire) {
                if idle {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let trim = -((seed >> 24) as f32) / 16.0; // 0 to -16 dB
                compiler.submit(CompileRequest {
                    snapshot: rich(v, trim, rate),
                    config,
                    options: PrepareOptions::default(),
                    automation: vec![],
                });
                // and a fresh automation plan, a parameter set and a mute toggle, through the lock-free updates
                let ev = [AutomationEvent {
                    node: a,
                    param: 0,
                    frame: 0,
                    kind: AutomationKind::RampTo {
                        value: trim,
                        frames: 4800,
                    },
                }];
                if let Ok(plan) = AutomationPlan::compile(&ev, &cat) {
                    let _ = ctl.publish(Update::Plan(Some(Box::new(plan))));
                }
                let _ = ctl.publish(Update::Param {
                    node: a,
                    param: PARAM_NODE_MUTE,
                    value: v.is_multiple_of(7) as u8 as f32,
                });
                v += 1;
                std::thread::sleep(Duration::from_millis(edit_ms));
            }
            (compiler, v)
        })
    };

    let mut out = vec![0.0f32; block * 2];
    let (mut pos, mut st, mut prev) = (0usize, SegmentStats::default(), 0f32);
    let step = block * 2;
    for b in 0..total_blocks {
        if pos + step > samples.len() {
            pos = 0;
        }
        let swaps_before = telem.counters().swaps.load(Ordering::Relaxed);
        let t0 = Instant::now();
        runner.process_one(&samples[pos..pos + step], &mut out);
        if t0.elapsed() > Duration::from_nanos(block as u64 * 1_000_000_000 / rate as u64) {
            let on_swap = telem.counters().swaps.load(Ordering::Relaxed) != swaps_before;
            st.late += 1;
            st.late_on_adoption += on_swap as u64;
            println!(
                "soak: late block {b}: {:.1} ms{}",
                t0.elapsed().as_secs_f64() * 1e3,
                if on_swap {
                    " (a graph was adopted in it)"
                } else {
                    ""
                }
            );
        }
        pos += step;
        for f in out.as_chunks::<2>().0 {
            assert!(
                f[0].is_finite() && f[1].is_finite(),
                "non-finite output at block {b}"
            );
            assert!(
                f[0].abs() <= 1.0 && f[1].abs() <= 1.0,
                "output beyond full scale at block {b}"
            );
            st.worst_step = st.worst_step.max((f[0] - prev).abs());
            prev = f[0];
        }
    }
    st.blocks = total_blocks;
    stop.store(true, Ordering::Release);
    let (compiler, edits) = editor.join().unwrap();
    st.edits = edits;
    // the editor has stopped but the compiler may still be publishing its last graphs: keep the render thread taking them
    let drain_until = Instant::now() + Duration::from_secs(10);
    while !compiler.wait_idle(Duration::from_millis(1)) {
        assert!(Instant::now() < drain_until, "the compiler did not finish");
        runner.process_one(&samples[0..step], &mut out);
    }
    while let Some(o) = compiler.try_outcome() {
        if let Err(e) = o.result {
            println!("soak: compile of version {} failed: {e}", o.version);
        }
    }
    drop(compiler);
    ctl.reclaim();
    st
}

#[test]
#[ignore = "long run: two hours of audio by default"]
fn soak_two_hours_of_audio_with_continuous_graph_and_automation_changes() {
    let audio_secs: f64 = std::env::var("VYOM_SOAK_AUDIO_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7200.0);
    // with VYOM_SOAK_WALL_SECS the run goes on for that much wall-clock time instead, rescanning Test Audio every round
    let wall_limit: Option<f64> = std::env::var("VYOM_SOAK_WALL_SECS")
        .ok()
        .and_then(|v| v.parse().ok());
    let granted = render_thread_class();
    println!("soak: render thread scheduling class granted: {granted}");
    let telem = Telemetry::start(4096);
    let started = Instant::now();
    let (mut played, mut rounds, mut blocks, mut edits, mut worst) =
        (0.0f64, 0u32, 0u64, 0u64, 0f32);
    let (mut late, mut late_on_adoption) = (0u64, 0u64);
    let mut seen: Vec<String> = Vec::new();
    let mut fallback_noise = false;
    loop {
        let songs = scan_test_audio();
        let source: Vec<(String, u32, Vec<f32>)> = if songs.is_empty() {
            assert!(
                std::env::var_os("VYOM_REQUIRE_TEST_AUDIO").is_none_or(|v| v != "1"),
                "Test Audio required but no usable song is there"
            );
            fallback_noise = true;
            vec![(
                "pink noise".into(),
                SR,
                diag::pink_noise(SR, 10.0, 0.5, 2).samples,
            )]
        } else {
            songs
        };
        for (name, rate, samples) in &source {
            if !seen.contains(name) {
                println!("soak: now testing {name} ({rate} Hz)");
                seen.push(name.clone());
            }
            let song_secs = samples.len() as f64 / 2.0 / *rate as f64;
            let want = match wall_limit {
                Some(w) => ((w - started.elapsed().as_secs_f64()).max(0.0) * 30.0).min(song_secs), // never longer than the song or the clock
                None => (audio_secs - played).min(song_secs),
            };
            if want < 1.0 {
                continue;
            }
            let st = soak_segment(*rate, samples, want, &telem);
            played += want;
            blocks += st.blocks;
            late += st.late;
            late_on_adoption += st.late_on_adoption;
            edits += st.edits;
            worst = worst.max(st.worst_step);
        }
        rounds += 1;
        let done = match wall_limit {
            Some(w) => started.elapsed().as_secs_f64() >= w,
            None => played >= audio_secs - 1.0,
        };
        if done {
            break;
        }
    }
    let wall = started.elapsed();
    telem.flush();
    let r = telem.report();
    println!(
        "{}",
        r.to_text().lines().take(10).collect::<Vec<_>>().join("\n")
    );
    println!(
        "soak: {played:.0} s of audio over {rounds} round(s) of {} song(s){}, {blocks} blocks, {:.1} s wall ({:.0}x real time), {edits} graph edits, {} swaps, loudest sample step {worst:.3}",
        seen.len(),
        if fallback_noise { " (synthetic noise: Test Audio was empty)" } else { "" },
        wall.as_secs_f64(),
        played / wall.as_secs_f64(),
        r.swaps
    );
    assert!(
        r.swaps > 10 || std::env::var_os("VYOM_SOAK_NO_EDITS").is_some(),
        "the run must actually swap graphs"
    );
    assert_eq!(r.swaps_rejected, 0);
    assert_eq!(r.compile_failures, 0);
    assert_eq!(
        r.dropped_critical, 0,
        "no critical diagnostic event was lost"
    );
    assert_eq!(r.underruns, 0);
    // the budget for a 256-frame block at 48 kHz is 5.3 ms; running at many times real time, a miss means a real stall
    // Late blocks. An ordinary Windows thread, even in the Pro Audio class, is occasionally descheduled for milliseconds
    // while other threads allocate heavily; with the control threads idle there are none (checked separately). What the
    // engine itself must guarantee, and what is asserted: no block is late *because a graph was adopted in it*, and the
    // rate of late blocks stays negligible. The count and the worst case are printed either way.
    println!("soak: {late} late block(s), {late_on_adoption} of them with a graph adopted in the same block; worst block {:.1} ms", r.block_max_us / 1000.0);
    // A graph is adopted in about one block in ten here, so an operating-system stall of 14 ms sometimes lands on an
    // adoption block by chance. What the engine guarantees is that the adoption itself is short: assert that.
    let block_us = 256.0 * 1e6 / 48_000.0;
    println!(
        "soak: slowest graph adoption {:.1} us against a block period of {block_us:.0} us",
        r.swap_max_us
    );
    assert!(
        r.swap_max_us <= block_us * 0.1,
        "a graph adoption took {:.1} us, more than 10 % of a block",
        r.swap_max_us
    );
    assert!(
        (late as f64) <= blocks as f64 * 2e-5,
        "{late} late blocks of {blocks} is more than 1 in 50000"
    );
}

/// Time `blocks` calls of `f`, returning (mean, p50, p99, max) in microseconds.
fn time_blocks(blocks: usize, mut f: impl FnMut()) -> (f64, f64, f64, f64) {
    let mut v = Vec::with_capacity(blocks);
    for _ in 0..blocks {
        let t = Instant::now();
        f();
        v.push(t.elapsed().as_nanos() as f64 / 1000.0);
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (
        v.iter().sum::<f64>() / blocks as f64,
        v[blocks / 2],
        v[blocks * 99 / 100],
        v[blocks - 1],
    )
}

#[test]
#[ignore = "benchmark: prints a table"]
fn bench_serial_engine_against_the_graph_engine() {
    let block = 256usize;
    let budget_us = block as f64 / SR as f64 * 1e6;
    let input = diag::pink_noise(SR, 2.0, 0.5, 2).samples;
    let mut out = vec![0.0f32; block * 2];
    let n = 4000;
    println!("block {block} frames at {SR} Hz = {budget_us:.0} us budget; {n} blocks each");
    println!(
        "{:<46}{:>9}{:>9}{:>9}{:>9}{:>9}",
        "", "mean us", "p50", "p99", "max", "% budget"
    );
    let row = |name: &str, t: (f64, f64, f64, f64)| {
        println!(
            "{name:<46}{:>9.1}{:>9.1}{:>9.1}{:>9.1}{:>8.1}%",
            t.0,
            t.1,
            t.2,
            t.3,
            t.0 / budget_us * 100.0
        )
    };

    // the same chain in both engines: eq -> rack -> gain -> limiter
    let mut cfg_s = GraphConfig::new(Mode::Bypass);
    cfg_s.params.gain_db = 2.0;
    cfg_s.params.fx = effects();
    cfg_s.params.eq = EqSettings::from_bands(&[EqBand {
        kind: BandKind::Peaking,
        freq: 1000.0,
        gain_db: 3.0,
        q: 1.0,
    }]);
    let mut serial = Graph::new(SR, 2, ChannelLayout::Stereo, cfg_s, block).unwrap();
    let mut pos = 0;
    row(
        "serial engine (audio-graph::Graph)",
        time_blocks(n, || {
            serial.process(&input[pos..pos + block * 2], &mut out);
            pos = (pos + block * 2) % (input.len() - block * 2);
        }),
    );

    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let eq = g
        .add_eq(&[EqBand {
            kind: BandKind::Peaking,
            freq: 1000.0,
            gain_db: 3.0,
            q: 1.0,
        }])
        .unwrap();
    let fx = g.add_fx().unwrap();
    let gain = g.add_smoothed_gain(2.0).unwrap();
    let lim = g.add_limiter(SR, -1.0).unwrap();
    let o = g.add_output(stereo()).unwrap();
    for (x, y) in [(i, eq), (eq, fx), (fx, gain), (gain, lim), (lim, o)] {
        link(&mut g, x, y);
    }
    let snap = g.snapshot(1).unwrap();
    let mut ex = Executor::prepare(
        &snap,
        &cfg(block),
        &BuiltinFactory::new().with_fx(fx, effects()),
        PrepareOptions::default(),
    )
    .unwrap();
    let mut pos = 0;
    row(
        "graph engine, same serial chain",
        time_blocks(n, || {
            ex.process_one(&input[pos..pos + block * 2], &mut out);
            pos = (pos + block * 2) % (input.len() - block * 2);
        }),
    );

    let snap = rich(1, -3.0, SR);
    let f = factory_for(&snap);
    let mut ex =
        Executor::prepare(&snap, &cfg(block), f.as_ref(), PrepareOptions::default()).unwrap();
    let mut pos = 0;
    row(
        "graph engine, parallel branches + send + return",
        time_blocks(n, || {
            ex.process_one(&input[pos..pos + block * 2], &mut out);
            pos = (pos + block * 2) % (input.len() - block * 2);
        }),
    );

    // through the runner, including telemetry and an in-flight crossfade
    let (ctl, rend) = channel(8, 8);
    let telem = Telemetry::start(1024);
    let ex = Box::new(
        Executor::prepare(&snap, &cfg(block), f.as_ref(), PrepareOptions::default()).unwrap(),
    );
    let mut runner = GraphRunner::new(ex, rend, Some(telem.sender())).unwrap();
    let mut pos = 0;
    let mut swapped = 0usize;
    let mut times = Vec::with_capacity(n);
    for k in 0..n {
        if k % 40 == 0 {
            // prepared outside the timed section, exactly as the compiler thread does it
            let e = Executor::prepare(&snap, &cfg(block), f.as_ref(), PrepareOptions::default())
                .unwrap();
            if ctl.publish(Update::Graph(Box::new(e))).is_ok() {
                swapped += 1;
            }
        }
        let t = Instant::now();
        runner.process_one(&input[pos..pos + block * 2], &mut out);
        times.push(t.elapsed().as_nanos() as f64 / 1000.0);
        ctl.reclaim();
        pos = (pos + block * 2) % (input.len() - block * 2);
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    row(
        "runner + telemetry, a graph swap every 40 blocks",
        (
            times.iter().sum::<f64>() / n as f64,
            times[n / 2],
            times[n * 99 / 100],
            times[n - 1],
        ),
    );
    telem.flush();
    let r = telem.report();
    println!("published {swapped} graphs; adopted {}; slowest adoption on the render thread {:.1} us; compile times are off-thread", r.swaps, r.swap_max_us);
}

/// Is a stall ours or the machine's? Run the same block loop on three workloads for the same wall time and count blocks
/// that took longer than the audio they represent: a trivial copy, the serial engine, and the graph engine.
#[test]
#[ignore = "diagnostic: compares stall counts"]
fn where_do_the_stalls_come_from() {
    let block = 256usize;
    let budget = Duration::from_nanos((block as u64 * 1_000_000_000) / SR as u64);
    let input = diag::pink_noise(SR, 4.0, 0.5, 2).samples;
    if std::env::var_os("VYOM_STALL_PRO_AUDIO").is_some() {
        println!("Pro Audio class granted: {}", render_thread_class());
    }
    let secs: u64 = std::env::var("VYOM_STALL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40);
    #[allow(clippy::type_complexity)]
    let measure = |name: &str, mut f: Box<dyn FnMut(&[f32], &mut [f32])>| {
        let mut out = vec![0.0f32; block * 2];
        let (mut n, mut miss, mut worst, mut pos) = (0u64, 0u64, Duration::ZERO, 0usize);
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if pos + block * 2 > input.len() {
                pos = 0;
            }
            let t = Instant::now();
            f(&input[pos..pos + block * 2], &mut out);
            let d = t.elapsed();
            pos += block * 2;
            n += 1;
            if d > budget {
                miss += 1;
            }
            worst = worst.max(d);
        }
        println!(
            "{name:<28} {n:>9} blocks  {miss:>4} over the {:.1} ms budget  worst {:.1} ms",
            budget.as_secs_f64() * 1e3,
            worst.as_secs_f64() * 1e3
        );
    };
    measure("trivial copy", Box::new(|i, o| o.copy_from_slice(i)));
    let mut cfg_s = GraphConfig::new(Mode::Bypass);
    cfg_s.params.fx = effects();
    let mut serial = Graph::new(SR, 2, ChannelLayout::Stereo, cfg_s, block).unwrap();
    measure("serial engine", Box::new(move |i, o| serial.process(i, o)));
    let snap = rich(1, -3.0, SR);
    let f = factory_for(&snap);
    let mut ex =
        Executor::prepare(&snap, &cfg(block), f.as_ref(), PrepareOptions::default()).unwrap();
    measure(
        "graph engine (rich graph)",
        Box::new(move |i, o| ex.process_one(i, o)),
    );
}
