//! The application's `Graph` runs on the graph engine; the render thread must still never allocate or free. A counting allocator
//! watches everything the render thread does with it: processing in awkward block sizes, live parameter changes, a mode update, a
//! chain install (prepared beforehand) and handing the retired chain back. Zero allocations, reallocations and frees are required.

use audio_dsp::fx::FxSettings;
use audio_graph::{prepare_chain, EqSettings, Graph, GraphConfig, Mode};
use audio_types::ChannelLayout;
use audio_upmix::UpmixParams;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static EVENTS: Cell<u64> = const { Cell::new(0) };
}

struct Counting;

fn note() {
    COUNTING.with(|c| {
        if c.get() {
            EVENTS.with(|e| e.set(e.get() + 1));
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note();
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        note();
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        note();
        unsafe { System.realloc(p, l, n) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        note();
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static A: Counting = Counting;

fn counted<R>(f: impl FnOnce() -> R) -> (R, u64) {
    EVENTS.with(|e| e.set(0));
    COUNTING.with(|c| c.set(true));
    let r = f();
    COUNTING.with(|c| c.set(false));
    (r, EVENTS.with(|e| e.get()))
}

#[test]
fn the_render_path_of_graph_allocates_and_frees_nothing() {
    let mut cfg = GraphConfig::new(Mode::Upmix(UpmixParams::default()));
    cfg.params.fx = {
        let mut f = FxSettings::OFF;
        f.comp.enabled = true;
        f.reverb.enabled = true;
        f.width.enabled = true;
        f
    };
    let mut g = Graph::new(48000, 2, ChannelLayout::Surround51, cfg, 512).unwrap();
    let next = prepare_chain(
        48000,
        2,
        ChannelLayout::Surround51,
        Mode::Upmix(UpmixParams::ambient()),
        512,
    )
    .unwrap();
    assert!(g.accepts(&next));
    let input: Vec<f32> = (0..2 * 1500)
        .map(|i| ((i as f32) * 0.01).sin() * 0.4)
        .collect();
    let mut out = vec![0.0f32; 6 * 1500];
    g.process(&input[..2 * 512], &mut out[..6 * 512]); // first use of every lazily initialised path

    let mut params = cfg.params;
    let (retired, events) = counted(|| {
        let mut retired = None;
        for block in 0..300 {
            let frames = [512, 7, 100, 333, 1500, 64][block % 6];
            g.process(&input[..2 * frames], &mut out[..6 * frames]);
            if block == 50 {
                params.gain_db = -3.0;
                params.eq = EqSettings::FLAT;
                params.speakers.trim_db[1] = -4.0;
                params.speakers.delay_ms[2] = 12.0;
                params.speakers.invert = 1;
                g.set_params(&params);
            }
            if block == 100 {
                g.update_mode_params(Mode::Upmix(UpmixParams::ambient()));
            }
        }
        let spill = g.install_chain(next).unwrap();
        assert!(spill.is_none());
        for _ in 0..40 {
            g.process(&input[..2 * 512], &mut out[..6 * 512]); // the 30 ms crossfade runs two chains
            if retired.is_none() {
                retired = g.take_retired();
            }
        }
        retired
    });
    assert_eq!(
        events, 0,
        "the render path allocated, reallocated or freed memory {events} time(s)"
    );
    assert!(
        retired.is_some(),
        "the old chain finished its fade and was handed back, not dropped"
    );
    assert!(out.iter().all(|v| v.is_finite()));
}
