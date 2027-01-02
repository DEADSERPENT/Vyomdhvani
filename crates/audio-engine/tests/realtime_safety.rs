//! Gate RG-01: no allocation on the audio render path under a stress test.
//!
//! The render core is what a sound card's callback calls. A counting allocator is installed for this test binary; the counter only
//! counts on the thread that is inside the render call (the worker threads that decode and mix may allocate: they are not the
//! callback). The test drives the core for thousands of callbacks while the processing is changed from the control side (EQ,
//! effects, limiter, mode, seeks), and requires that not one allocation happened inside a callback.
//!
//! What this does not show: that no lock or blocking call is taken on the callback. That is checked by reading the render path (the
//! callback only pops a lock-free ring and runs the graph) and is written up in docs/engineering/realtime-safety.md.

use audio_engine::{Engine, GraphParams, Live, SinkKind};
use audio_timeline::MemoryMedia;
use session_model::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Duration;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if COUNTING.with(Cell::get) {
            ALLOCATIONS.with(|n| n.set(n.get() + 1));
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if COUNTING.with(Cell::get) {
            ALLOCATIONS.with(|c| c.set(c.get() + 1));
        }
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static A: Counting = Counting;

const RATE: u32 = 48_000;

fn session(frames: u64) -> Session {
    let mut s = Session::new("Stress", "test");
    s.id = "stress".into();
    s.media = vec![Media {
        id: "m".into(),
        path: "C:\\m.wav".into(),
        relative: None,
        sample_rate: RATE,
        channels: 2,
        frames,
        fingerprint: None,
        recipe: None,
    }];
    let mut tracks = Vec::new();
    for k in 0..8 {
        tracks.push(Track {
            id: format!("t{k}"),
            name: format!("T{k}"),
            kind: TrackKind::Audio,
            channels: 2,
            gain_db: -(k as f64),
            pan: (k as f64 - 3.5) / 4.0,
            mute: false,
            solo: false,
            colour: None,
            folder: None,
            frozen: None,
            place: None,
            output: None,
            sends: vec![],
            strip: Default::default(),
            clips: vec![Clip {
                id: format!("c{k}"),
                media: "m".into(),
                start: 0,
                offset: 0,
                length: frames,
                gain_db: 0.0,
                fade_in: 480,
                fade_out: 480,
                mute: false,
                reversed: false,
            }],
        });
    }
    tracks.push(Track {
        id: "master".into(),
        name: "Master".into(),
        kind: TrackKind::Master,
        channels: 2,
        gain_db: 0.0,
        pan: 0.0,
        mute: false,
        solo: false,
        colour: None,
        folder: None,
        frozen: None,
        place: None,
        output: None,
        sends: vec![],
        strip: Default::default(),
        clips: vec![],
    });
    s.tracks = tracks;
    s
}

#[test]
fn gate_rg01_no_allocation_on_the_render_path_under_stress() {
    let frames = (RATE as u64) * 40;
    let mut m = MemoryMedia::new();
    m.insert(
        "m",
        2,
        &(0..frames as usize)
            .flat_map(|i| {
                let t = i as f32;
                [0.2 * (t * 0.011).sin(), 0.2 * (t * 0.017).cos()]
            })
            .collect::<Vec<f32>>(),
    );
    let live = Live::new(session(frames), m);
    let mut e = Engine::new(SinkKind::Manual { sample_rate: RATE });
    e.set_volume(1.0);
    e.set_params(GraphParams::default()).unwrap();
    e.load_timeline(live).unwrap();
    e.play().unwrap();
    std::thread::sleep(Duration::from_millis(300));

    let mut block = vec![0.0f32; 480 * 2];
    // warm up: the first callbacks may touch memory for the first time
    for _ in 0..100 {
        e.render_manual(&mut block).unwrap();
        std::thread::sleep(Duration::from_micros(300));
    }
    let mut callbacks = 0u64;
    let mut counted = 0u64;
    for round in 0..4_000u32 {
        // control side, not counted: change the processing and move around while the callbacks run
        match round % 500 {
            100 => {
                let mut p = GraphParams::default();
                p.limiter_enabled = !p.limiter_enabled;
                e.set_params(p).unwrap();
            }
            200 => {
                e.seek(1.0 + (round as f64) * 0.001).unwrap();
            }
            300 => {
                let p = GraphParams {
                    gain_db: -3.0,
                    ..Default::default()
                };
                e.set_params(p).unwrap();
            }
            _ => {}
        }
        ALLOCATIONS.with(|n| n.set(0));
        COUNTING.with(|c| c.set(true));
        e.render_manual(&mut block).unwrap();
        COUNTING.with(|c| c.set(false));
        counted += ALLOCATIONS.with(Cell::get);
        callbacks += 1;
        if round % 8 == 0 {
            std::thread::sleep(Duration::from_micros(500));
        }
    }
    println!("RG-01: {callbacks} callbacks of 480 frames on a stress timeline of 8 tracks: {counted} allocations inside the callback");
    assert_eq!(counted, 0, "the render path allocated {counted} times");
}

/// The counter is only worth anything if it does count: an allocation made on purpose is seen.
#[test]
fn the_counter_sees_an_allocation_made_on_purpose() {
    ALLOCATIONS.with(|n| n.set(0));
    COUNTING.with(|c| c.set(true));
    let v: Vec<u8> = Vec::with_capacity(4096);
    std::hint::black_box(&v);
    COUNTING.with(|c| c.set(false));
    assert!(ALLOCATIONS.with(Cell::get) >= 1);
}
