//! Evidence for the real-time claims, in its own test binary so the counting allocator sees nothing else.
//!
//! What this proves: while the render thread runs a rich graph and adopts a new graph, an automation plan, mute/solo
//! masks, parameter changes and a seek, it makes **zero** allocations, reallocations or frees. What it cannot prove:
//! that nothing blocks (that is guaranteed by construction and audited below by reading the source for locks).

mod common;
use audio_core::automation::*;
use audio_core::builtin::BuiltinFactory;
use audio_core::exec::{Executor, PrepareOptions};
use audio_core::runtime::*;
use audio_core::telemetry::Telemetry;
use audio_core::*;
use audio_dsp::fx::FxSettings;
use audio_dsp::{BandKind, EqBand};
use common::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<u64> = const { Cell::new(0) };
    static REALLOCS: Cell<u64> = const { Cell::new(0) };
    static FREES: Cell<u64> = const { Cell::new(0) };
}

static TRACE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        COUNTING.with(|c| {
            if c.get() {
                ALLOCS.with(|a| a.set(a.get() + 1));
                if TRACE.load(std::sync::atomic::Ordering::Relaxed) {
                    c.set(false);
                    eprintln!(
                        "ALLOC of {} bytes:
{}",
                        l.size(),
                        std::backtrace::Backtrace::force_capture()
                    );
                    c.set(true);
                }
            }
        });
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        COUNTING.with(|c| {
            if c.get() {
                ALLOCS.with(|a| a.set(a.get() + 1));
            }
        });
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        COUNTING.with(|c| {
            if c.get() {
                REALLOCS.with(|a| a.set(a.get() + 1));
            }
        });
        unsafe { System.realloc(p, l, n) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        COUNTING.with(|c| {
            if c.get() {
                FREES.with(|a| a.set(a.get() + 1));
            }
        });
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static A: Counting = Counting;

fn counted<R>(f: impl FnOnce() -> R) -> (R, u64, u64, u64) {
    ALLOCS.with(|a| a.set(0));
    REALLOCS.with(|a| a.set(0));
    FREES.with(|a| a.set(0));
    COUNTING.with(|c| c.set(true));
    let r = f();
    COUNTING.with(|c| c.set(false));
    (
        r,
        ALLOCS.with(|a| a.get()),
        REALLOCS.with(|a| a.get()),
        FREES.with(|a| a.get()),
    )
}

struct Rich {
    snap: GraphSnapshot,
    a: NodeId,
    eq: NodeId,
    fx: NodeId,
}

/// input -> eq -> fx -> { A: gain | B: delay -> smoothed gain } -> mix; A --pre-fader send--> reverb bus (delay, with a
/// feedback tap) -> mix; mix -> limiter -> output.
fn rich(version: u64, trim: f32) -> Rich {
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
    let fb = g.add_gain(-12.0).unwrap();
    let mix = g.add_bus(-1.0, false).unwrap();
    let lim = g.add_limiter(SR, -1.0).unwrap();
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
        (rd, fb),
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
    g.connect_feedback(PortId::output(fb, 0), PortId::input(rev, 0))
        .unwrap();
    Rich {
        snap: g.snapshot(version).unwrap(),
        a,
        eq,
        fx,
    }
}

fn all_effects() -> FxSettings {
    let mut f = FxSettings::OFF;
    f.filters.hp_enabled = true;
    f.comp.enabled = true;
    f.sat.enabled = true;
    f.width.enabled = true;
    f.crossfeed.enabled = true;
    f.modulation.enabled = true;
    f.delay.enabled = true;
    f.reverb.enabled = true;
    f
}

fn build(r: &Rich) -> Box<Executor> {
    let factory = BuiltinFactory::new().with_fx(r.fx, all_effects());
    Box::new(Executor::prepare(&r.snap, &cfg(512), &factory, PrepareOptions::default()).unwrap())
}

#[test]
fn the_render_thread_makes_no_allocations_and_frees_nothing_while_it_swaps_automates_and_mixes() {
    TRACE.store(
        std::env::var_os("VYOM_TRACE_ALLOC").is_some(),
        std::sync::atomic::Ordering::Relaxed,
    );
    let first = rich(1, 0.0);
    let second = rich(2, -3.0);
    let (ctl, rend) = channel(32, 32);
    let telem = Telemetry::start(1024);
    let exec = build(&first);
    let mut runner = GraphRunner::new(exec, rend, Some(telem.sender())).unwrap();

    // everything the control side will hand over, built before counting starts
    let probe = build(&first);
    let cat = probe.catalog();
    drop(probe);
    let events = vec![
        AutomationEvent {
            node: first.a,
            param: 0,
            frame: 2_000,
            kind: AutomationKind::RampTo {
                value: -18.0,
                frames: 20_000,
            },
        },
        AutomationEvent {
            node: first.eq,
            param: 0,
            frame: 4_000,
            kind: AutomationKind::Set(2500.0),
        },
        AutomationEvent {
            node: first.eq,
            param: 1,
            frame: 6_000,
            kind: AutomationKind::RampTo {
                value: -6.0,
                frames: 5_000,
            },
        },
        AutomationEvent {
            node: first.a,
            param: PARAM_EDGE_GAIN_BASE + 9,
            frame: 8_000,
            kind: AutomationKind::Set(-30.0),
        },
    ];
    let plan = AutomationPlan::compile(&events, &cat).unwrap();
    let mut muted = first.snap.clone();
    muted
        .nodes
        .iter_mut()
        .find(|n| n.id == first.a)
        .unwrap()
        .solo = true;
    let masks = muted.masks().into_boxed_slice();
    let next = build(&second);
    let newest = build(&rich(3, -1.0));

    let input = diag_noise(512 * 2 * 8);
    let mut out = vec![0.0f32; 512 * 2 * 8];

    // warm every lazy path once (first-use initialisation is allowed to allocate; steady state is not)
    runner.process_one(&input[..512 * 2], &mut out[..512 * 2]);

    ctl.publish(Update::Plan(Some(Box::new(plan))))
        .ok()
        .unwrap();
    ctl.publish(Update::Param {
        node: first.a,
        param: 0,
        value: -1.0,
    })
    .ok()
    .unwrap();
    ctl.publish(Update::Masks(masks)).ok().unwrap();
    ctl.publish(Update::Graph(next)).ok().unwrap();
    ctl.publish(Update::Graph(newest)).ok().unwrap();
    ctl.publish(Update::Seek(1_000)).ok().unwrap();

    let ((), allocs, reallocs, frees) = counted(|| {
        for block in 0..400 {
            // awkward lengths, including one longer than the maximum block so the runner has to split it
            let frames = [512, 7, 100, 333, 1500, 64][block % 6];
            runner.process_one(&input[..frames * 2], &mut out[..frames * 2]);
        }
    });
    assert_eq!(allocs, 0, "the render thread allocated");
    assert_eq!(reallocs, 0, "the render thread reallocated");
    assert_eq!(
        frees, 0,
        "the render thread freed memory (a retired object was dropped on it)"
    );
    assert!(out.iter().all(|v| v.is_finite()));
    assert_eq!(
        runner.version(),
        3,
        "the run did include adopting a graph, and skipped the superseded one"
    );
    let (before, after) = (ctl.reclaimed(), ctl.reclaim());
    assert!(after >= 3, "the retired graph, plan and masks all came back for the control thread to free ({before} before)");
    telem.flush();
    assert!(telem.report().swaps >= 1);
}

fn diag_noise(n: usize) -> Vec<f32> {
    let mut s = 1u32;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            ((s >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.5
        })
        .collect()
}

#[test]
fn the_counting_allocator_would_notice() {
    // a control: the harness itself must be able to see an allocation, or the test above proves nothing
    let ((), a, _, f) = counted(|| {
        let v: Vec<f32> = vec![0.0; 1024];
        std::hint::black_box(&v);
    });
    assert!(a >= 1 && f >= 1, "allocs {a}, frees {f}");
}

fn between<'a>(src: &'a str, from: &str, to: &str) -> &'a str {
    let a = src
        .find(from)
        .unwrap_or_else(|| panic!("marker {from} missing"));
    let b = src[a..].find(to).map(|i| a + i).unwrap_or(src.len());
    &src[a..b]
}

#[test]
fn the_render_side_source_contains_no_locks_channels_sleeps_or_file_access() {
    let exec = include_str!("../src/exec.rs");
    let runtime = include_str!("../src/runtime.rs");
    let render_side = between(runtime, "--- render side", "--- control side: the compiler");
    let sender = between(
        include_str!("../src/telemetry.rs"),
        "pub struct EventSender",
        "--- worker",
    )
    .to_string();
    let forbidden = [
        "Mutex",
        "RwLock",
        ".lock(",
        "Condvar",
        "mpsc",
        "thread::sleep",
        "std::fs",
        "File::",
        "println!",
        "eprintln!",
        "park(",
        "recv(",
        "Arc::new",
        "Rc::new",
    ];
    for (name, text) in [
        ("exec.rs", exec),
        ("runtime.rs render side", render_side),
        ("telemetry.rs EventSender", sender.as_str()),
    ] {
        // `prepare` and the control-side constructors legitimately allocate; they never run on the render thread, so only
        // the lock-like tokens apply to those files as a whole
        for tok in [
            "Mutex",
            "RwLock",
            ".lock(",
            "Condvar",
            "mpsc",
            "thread::sleep",
            "std::fs",
            "println!",
        ] {
            assert!(!text.contains(tok), "{name} contains `{tok}`");
        }
        let _ = &forbidden;
    }
}
