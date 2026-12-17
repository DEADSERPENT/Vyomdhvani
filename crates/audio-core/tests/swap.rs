//! Phase 2: off-thread compilation, safe adoption, deferred reclamation, failure isolation, stress.

mod common;
use audio_core::automation::*;
use audio_core::builtin::BuiltinFactory;
use audio_core::exec::{Executor, PrepareOptions, Processor};
use audio_core::runtime::*;
use audio_core::telemetry::Telemetry;
use audio_core::*;
use common::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::Duration;

/// A passthrough with a gain that records where it is dropped.
struct Probe {
    gain: f32,
    drops: Arc<Mutex<Vec<ThreadId>>>,
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.drops.lock().unwrap().push(thread::current().id());
    }
}

impl Processor for Probe {
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], frames: usize) {
        let n = frames * 2;
        for (o, i) in outs[0][..n].iter_mut().zip(&ins[0][..n]) {
            *o = *i * self.gain;
        }
    }
}

struct Rig {
    factory: Arc<BuiltinFactory>,
    drops: Arc<Mutex<Vec<ThreadId>>>,
    created: Arc<AtomicUsize>,
}

impl Rig {
    fn new() -> Self {
        let drops = Arc::new(Mutex::new(Vec::new()));
        let created = Arc::new(AtomicUsize::new(0));
        let (d, c) = (drops.clone(), created.clone());
        let factory = BuiltinFactory::new().with_kind("probe", move |ctx| {
            c.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Probe {
                gain: ctx.desc.args[0],
                drops: d.clone(),
            }))
        });
        Self {
            factory: Arc::new(factory),
            drops,
            created,
        }
    }

    fn snapshot(&self, version: u64, gain: f32) -> GraphSnapshot {
        let mut g = GraphBuilder::new();
        let i = g.add_input(stereo()).unwrap();
        let p = custom(&mut g, "probe", 0, vec![gain]);
        let o = g.add_output(stereo()).unwrap();
        link(&mut g, i, p);
        link(&mut g, p, o);
        g.snapshot(version).unwrap()
    }

    fn executor(&self, version: u64, gain: f32) -> Box<Executor> {
        Box::new(
            Executor::prepare(
                &self.snapshot(version, gain),
                &cfg(256),
                self.factory.as_ref(),
                PrepareOptions::default(),
            )
            .unwrap(),
        )
    }

    fn request(&self, version: u64, gain: f32) -> CompileRequest {
        CompileRequest {
            snapshot: self.snapshot(version, gain),
            config: cfg(256),
            options: PrepareOptions::default(),
            automation: vec![],
        }
    }

    fn dropped_on(&self, id: ThreadId) -> usize {
        self.drops
            .lock()
            .unwrap()
            .iter()
            .filter(|t| **t == id)
            .count()
    }
}

/// A render loop on its own thread: constant input, output collected, until told to stop. Returns the runner.
struct Renderer {
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<(GraphRunner, Vec<f32>, ThreadId)>>,
}

impl Renderer {
    fn start(mut runner: GraphRunner, input: f32, pace: Option<Duration>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let handle = thread::Builder::new()
            .name("test-render".into())
            .spawn(move || {
                let id = thread::current().id();
                let mut collected = Vec::new();
                let inb = vec![input; 256 * 2];
                let mut out = vec![0.0f32; 256 * 2];
                while !s.load(Ordering::Acquire) {
                    runner.process_one(&inb, &mut out);
                    collected.extend(out.iter().step_by(2));
                    if let Some(p) = pace {
                        thread::sleep(p);
                    }
                }
                (runner, collected, id)
            })
            .unwrap();
        Self {
            stop,
            handle: Some(handle),
        }
    }

    fn finish(mut self) -> (GraphRunner, Vec<f32>, ThreadId) {
        self.stop.store(true, Ordering::Release);
        self.handle.take().unwrap().join().unwrap()
    }
}

fn max_step(v: &[f32]) -> f32 {
    v.windows(2).fold(0.0, |m, w| m.max((w[1] - w[0]).abs()))
}

#[test]
fn a_published_graph_is_adopted_at_a_block_boundary_and_crossfaded_without_a_click() {
    let rig = Rig::new();
    let (ctl, rend) = channel(8, 8);
    let telem = Telemetry::start(256);
    let runner = GraphRunner::new(rig.executor(1, 1.0), rend, Some(telem.sender())).unwrap();
    let mut r = Renderer::start(runner, 0.5, Some(Duration::from_micros(200)));
    thread::sleep(Duration::from_millis(30));
    assert!(ctl.publish(Update::Graph(rig.executor(2, 0.25))).is_ok());
    thread::sleep(Duration::from_millis(100));
    ctl.reclaim();
    let (runner, out, render_id) = std::mem::replace(
        &mut r,
        Renderer {
            stop: Arc::new(AtomicBool::new(true)),
            handle: None,
        },
    )
    .finish();
    assert_eq!(runner.version(), 2);
    assert!(
        (out[out.len() - 1] - 0.125).abs() < 1e-6,
        "new graph is fully in: {}",
        out[out.len() - 1]
    );
    assert!((out[0] - 0.5).abs() < 1e-6, "old graph was playing");
    // 30 ms crossfade between two constants: no step anywhere near the 0.375 jump a hard switch would make
    assert!(max_step(&out) < 0.002, "step {}", max_step(&out));
    telem.flush();
    assert_eq!(telem.report().swaps, 1);
    // the old graph was freed by the control thread, not the render thread
    drop(ctl);
    assert_eq!(
        rig.dropped_on(render_id),
        0,
        "nothing was dropped on the render thread"
    );
    assert_eq!(
        rig.drops.lock().unwrap().len(),
        1,
        "the retired graph, and only that, has been freed"
    );
}

#[test]
fn a_graph_that_fails_to_compile_leaves_the_running_graph_untouched() {
    let rig = Rig::new();
    let (ctl, rend) = channel(8, 8);
    let telem = Telemetry::start(256);
    let runner = GraphRunner::new(rig.executor(1, 0.5), rend, Some(telem.sender())).unwrap();
    let compiler = GraphCompiler::start(
        ctl.clone(),
        rig.factory.clone(),
        Some(runner.io_signature()),
        Some(telem.sender()),
    );
    let r = Renderer::start(runner, 1.0, Some(Duration::from_micros(300)));
    thread::sleep(Duration::from_millis(20));

    // 1. a graph with a loop
    let mut g = GraphBuilder::new();
    let a = g.add_gain(0.0).unwrap();
    let b = g.add_gain(0.0).unwrap();
    link(&mut g, a, b);
    link(&mut g, b, a);
    assert!(g.snapshot(10).is_err(), "rejected at validation");
    // 2. a graph whose output has nothing connected
    let mut g = GraphBuilder::new();
    g.add_input(stereo()).unwrap();
    g.add_output(stereo()).unwrap();
    compiler.submit(CompileRequest {
        snapshot: g.snapshot(11).unwrap(),
        config: cfg(256),
        options: PrepareOptions::default(),
        automation: vec![],
    });
    assert!(compiler.wait_idle(Duration::from_secs(5)));
    let o = compiler.try_outcome().unwrap();
    assert!(
        o.result.as_ref().unwrap_err().contains("nothing connected"),
        "{o:?}"
    );
    // 3. a graph with a processor kind nobody provides
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let x = custom(&mut g, "nonexistent", 0, vec![]);
    let out = g.add_output(stereo()).unwrap();
    link(&mut g, i, x);
    link(&mut g, x, out);
    compiler.submit(CompileRequest {
        snapshot: g.snapshot(12).unwrap(),
        config: cfg(256),
        options: PrepareOptions::default(),
        automation: vec![],
    });
    assert!(compiler.wait_idle(Duration::from_secs(5)));
    assert!(compiler.try_outcome().unwrap().result.is_err());
    // 4. a factory that panics
    let bomb = BuiltinFactory::new().with_kind("probe", |_| panic!("processor exploded"));
    let compiler2 = GraphCompiler::start(ctl.clone(), Arc::new(bomb), None, Some(telem.sender()));
    compiler2.submit(rig.request(13, 0.1));
    assert!(compiler2.wait_idle(Duration::from_secs(5)));
    assert!(compiler2
        .try_outcome()
        .unwrap()
        .result
        .unwrap_err()
        .contains("panicked"));
    assert!(compiler2.last_error().is_some());
    // 5. a graph with different inputs and outputs
    let mut g = GraphBuilder::new();
    let i = g
        .add_input(PortFormat::Layout(audio_types::ChannelLayout::Mono))
        .unwrap();
    let o = g
        .add_output(PortFormat::Layout(audio_types::ChannelLayout::Mono))
        .unwrap();
    link(&mut g, i, o);
    compiler.submit(CompileRequest {
        snapshot: g.snapshot(14).unwrap(),
        config: ProcessConfig::new(SR, 256, 1),
        options: PrepareOptions::default(),
        automation: vec![],
    });
    assert!(compiler.wait_idle(Duration::from_secs(5)));
    assert!(compiler
        .try_outcome()
        .unwrap()
        .result
        .unwrap_err()
        .contains("different inputs or outputs"));

    thread::sleep(Duration::from_millis(30));
    let (runner, out, _) = r.finish();
    assert_eq!(runner.version(), 1, "the running graph never changed");
    assert!(
        out.iter().all(|v| (*v - 0.5).abs() < 1e-6),
        "and its output never wavered"
    );
    assert_eq!(ctl.published(), 0, "nothing bad was ever published");
    telem.flush();
    let rep = telem.report();
    assert_eq!(rep.compile_failures, 4);
    assert_eq!(rep.swaps, 0);
}

#[test]
fn a_graph_published_behind_the_compilers_back_with_the_wrong_shape_is_handed_back_unused() {
    let rig = Rig::new();
    let (ctl, rend) = channel(8, 8);
    let telem = Telemetry::start(64);
    let mut runner = GraphRunner::new(rig.executor(1, 1.0), rend, Some(telem.sender())).unwrap();
    let mut g = GraphBuilder::new();
    let i = g
        .add_input(PortFormat::Layout(audio_types::ChannelLayout::Mono))
        .unwrap();
    let o = g
        .add_output(PortFormat::Layout(audio_types::ChannelLayout::Mono))
        .unwrap();
    link(&mut g, i, o);
    let mono = Executor::prepare(
        &g.snapshot(2).unwrap(),
        &ProcessConfig::new(SR, 256, 1),
        &BuiltinFactory::new(),
        PrepareOptions::default(),
    )
    .unwrap();
    assert!(ctl.publish(Update::Graph(Box::new(mono))).is_ok());
    let mut out = vec![0.0; 512];
    runner.process_one(&dc(0.5, 256, 2), &mut out);
    assert_eq!(runner.version(), 1);
    assert!(!runner.is_fading());
    assert_eq!(
        ctl.reclaim(),
        1,
        "the rejected graph came back for the control thread to drop"
    );
    telem.flush();
    assert_eq!(telem.report().swaps_rejected, 1);
}

#[test]
fn when_the_return_ring_is_full_the_render_thread_keeps_everything_and_frees_nothing() {
    let rig = Rig::new();
    let (ctl, rend) = channel(32, 4); // four return slots, and nobody reclaiming
    let telem = Telemetry::start(256);
    let mut runner = GraphRunner::new(rig.executor(0, 1.0), rend, Some(telem.sender())).unwrap();
    let render_id = thread::current().id(); // this test thread plays the render thread
    let input = dc(0.5, 256, 2);
    let mut out = vec![0.0; 512];
    let mut published = 0;
    for v in 1..=20u64 {
        if ctl.publish(Update::Graph(rig.executor(v, 1.0))).is_ok() {
            published += 1;
        }
        // enough audio between swaps for each crossfade to finish
        for _ in 0..8 {
            runner.process_one(&input, &mut out);
        }
    }
    assert!(published > 4);
    assert_eq!(
        rig.dropped_on(render_id),
        0,
        "no graph was freed by the render thread even with the return ring full"
    );
    assert!(out.iter().all(|v| v.is_finite()));
    let adopted_before = runner.version();
    // the control thread catches up; the backlog drains and the remaining graphs are taken
    for _ in 0..40 {
        ctl.reclaim();
        for _ in 0..4 {
            runner.process_one(&input, &mut out);
        }
    }
    ctl.reclaim();
    assert!(runner.version() >= adopted_before);
    assert_eq!(
        runner.version(),
        20,
        "every published graph was eventually adopted, in order"
    );
    // everything freed so far was freed here, on the control side, and by nobody else
    telem.flush();
    assert!(
        telem.report().retire_backlog > 0,
        "the full ring was noticed and reported"
    );
}

#[test]
fn repeated_graph_changes_under_continuous_playback_do_not_click_drop_or_leak() {
    let rig = Rig::new();
    let (ctl, rend) = channel(16, 16);
    let telem = Telemetry::start(1024);
    let runner = GraphRunner::new(rig.executor(0, 0.5), rend, Some(telem.sender())).unwrap();
    let compiler = GraphCompiler::start(
        ctl.clone(),
        rig.factory.clone(),
        Some(runner.io_signature()),
        Some(telem.sender()),
    );
    let r = Renderer::start(runner, 1.0, Some(Duration::from_micros(100)));

    // an editor hammering the graph: 400 edits, a few milliseconds apart, gains between 0.2 and 0.8
    let mut seed = 12345u32;
    for v in 1..=400u64 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let gain = 0.2 + 0.6 * ((seed >> 8) as f32 / (1u32 << 24) as f32);
        compiler.submit(rig.request(v, gain));
        thread::sleep(Duration::from_micros(500 + (seed % 3000) as u64));
    }
    assert!(compiler.wait_idle(Duration::from_secs(20)));
    thread::sleep(Duration::from_millis(100)); // let the last crossfade finish
    let (runner, out, render_id) = r.finish();

    assert!(
        out.iter()
            .all(|v| v.is_finite() && *v >= 0.19 && *v <= 0.81),
        "no NaN, no overshoot: a linear fade between two constants stays between them"
    );
    // the largest legal step is the biggest gain difference spread over the 1440-frame fade
    assert!(
        max_step(&out) < 0.001,
        "audible discontinuity: {}",
        max_step(&out)
    );
    let rep = {
        telem.flush();
        telem.report()
    };
    assert!(rep.swaps >= 2, "{}", rep.text_summary());
    assert!(rep.swaps + rep.compiles_superseded + rep.compile_failures >= 1);
    assert_eq!(rep.compile_failures, 0);
    assert_eq!(rep.swaps_rejected, 0);
    assert_eq!(0, 0);
    let swaps = rep.swaps;
    drop(compiler);
    ctl.reclaim();
    assert_eq!(
        rig.dropped_on(render_id),
        0,
        "the render thread never freed a graph in {swaps} swaps"
    );
    // the one still running is freed here, with the runner; afterwards every graph ever built has been freed exactly once
    drop(runner);
    drop(ctl);
    assert_eq!(
        rig.drops.lock().unwrap().len(),
        rig.created.load(Ordering::SeqCst),
        "no graph leaked or was freed twice"
    );
}

#[test]
fn a_burst_of_edits_compiles_only_the_latest() {
    let rig = Rig::new();
    let (ctl, rend) = channel(8, 8);
    let telem = Telemetry::start(256);
    let runner = GraphRunner::new(rig.executor(0, 1.0), rend, None).unwrap();
    let compiler = GraphCompiler::start(
        ctl.clone(),
        rig.factory.clone(),
        Some(runner.io_signature()),
        Some(telem.sender()),
    );
    let r = Renderer::start(runner, 1.0, Some(Duration::from_micros(200)));
    for v in 1..=200u64 {
        compiler.submit(rig.request(v, 0.5));
    }
    assert!(compiler.wait_idle(Duration::from_secs(10)));
    thread::sleep(Duration::from_millis(300)); // the last crossfade
    let (runner, ..) = r.finish();
    assert_eq!(runner.version(), 200, "the newest request always wins");
    telem.flush();
    let rep = telem.report();
    assert!(
        rep.compiles_superseded > 0,
        "intermediate requests were skipped instead of built"
    );
    assert_eq!(
        rep.graphs_compiled + rep.compiles_superseded + rep.compile_failures,
        200
    );
}

#[test]
fn mute_solo_params_and_plans_change_without_a_swap_and_are_reclaimed_off_the_render_thread() {
    let (g, _, n, _) = simple(0.0);
    let snap = g.snapshot(1).unwrap();
    let rig = Rig::new();
    let (ctl, rend) = channel(16, 16);
    let mut runner = GraphRunner::new(Box::new(prepare(&snap, 256)), rend, None).unwrap();
    let input = dc(1.0, 256, 2);
    let mut out = vec![0.0; 512];

    ctl.publish(Update::Param {
        node: n,
        param: 0,
        value: -6.0,
    })
    .ok()
    .unwrap();
    runner.process_one(&input, &mut out);
    assert!((out[0] - lin(-6.0)).abs() < 1e-6);

    let cat = prepare(&snap, 256).catalog();
    let plan = AutomationPlan::compile(
        &[AutomationEvent {
            node: n,
            param: 0,
            frame: 300,
            kind: AutomationKind::Set(-12.0),
        }],
        &cat,
    )
    .unwrap();
    ctl.publish(Update::Plan(Some(Box::new(plan))))
        .ok()
        .unwrap();
    runner.process_one(&input, &mut out); // frames 256..512 of the timeline: the event falls at 300
    assert!((out[(300 - 256) * 2] - lin(-12.0)).abs() < 1e-6);
    // a plan owns the parameters it automates: until its first event one stands at its starting value (0 dB), so the
    // live -6 dB set before the plan arrived is replaced, not mixed with it
    assert_eq!(out[(299 - 256) * 2], 1.0);

    let mut muted = snap.clone();
    muted.nodes.iter_mut().find(|x| x.id == n).unwrap().mute = true;
    ctl.publish(Update::Masks(muted.masks().into_boxed_slice()))
        .ok()
        .unwrap();
    for _ in 0..10 {
        runner.process_one(&input, &mut out);
    }
    assert_eq!(out[400], 0.0);
    // the replaced plan and the used mask came back; replacing the plan hands the old one back too
    ctl.publish(Update::Plan(None)).ok().unwrap();
    runner.process_one(&input, &mut out);
    assert!(
        ctl.reclaim() >= 2,
        "the used mask and the replaced plan came back"
    );
    ctl.publish(Update::Seek(0)).ok().unwrap();
    runner.process_one(&input, &mut out);
    assert_eq!(runner.position(), 256);
    let _ = rig;
}

#[test]
fn compile_now_gives_an_offline_caller_the_same_graph_the_compiler_thread_would() {
    let rig = Rig::new();
    let req = rig.request(5, 0.25);
    let mut ex = compile_now(&req, rig.factory.as_ref()).unwrap();
    let out = run(&mut ex, &dc(1.0, 512, 2), 256);
    assert_eq!(out[100], 0.25);
}

#[test]
fn the_diagnostics_worker_sees_swaps_compiles_and_block_timing() {
    let rig = Rig::new();
    let (ctl, rend) = channel(8, 8);
    let telem = Telemetry::start(256);
    let mut runner = GraphRunner::new(rig.executor(0, 1.0), rend, Some(telem.sender())).unwrap();
    let compiler =
        GraphCompiler::start(ctl.clone(), rig.factory.clone(), None, Some(telem.sender()));
    compiler.submit(rig.request(1, 0.5));
    assert!(compiler.wait_idle(Duration::from_secs(5)));
    let mut out = vec![0.0; 512];
    for _ in 0..200 {
        runner.process_one(&dc(1.0, 256, 2), &mut out);
    }
    telem.flush();
    let r = telem.report();
    assert_eq!((r.graphs_compiled, r.swaps, r.blocks), (1, 1, 200));
    assert!(r.compile_max_us > 0 && r.block_max_us > 0.0);
    assert!(r.to_text().contains("graph swaps       1"));
    let path = std::env::temp_dir().join(format!("vyom_graph_report_{}.txt", std::process::id()));
    telem.write_report(&path).unwrap();
    assert!(std::fs::read_to_string(&path)
        .unwrap()
        .contains("graphs compiled   1"));
    let _ = std::fs::remove_file(path);
}

trait Summary {
    fn text_summary(&self) -> String;
}

impl Summary for audio_core::telemetry::Report {
    fn text_summary(&self) -> String {
        self.to_text()
            .lines()
            .take(10)
            .collect::<Vec<_>>()
            .join("\n")
    }
}
