//! The engine's real render callback (`Engine::render_manual` runs exactly the code the WASAPI callback runs) must not allocate,
//! reallocate or free while playing. A counting allocator counts only inside the render calls, on this thread; the controller
//! operations between them (mode changes, parameter changes, seeks, pause and resume) and the decoder thread are not counted,
//! but their effects on the render thread are: it adopts the new chains, parameters and seek epochs inside the counted calls.

use audio_engine::{Engine, GraphParams, SinkKind, SpatialMode};
use audio_export::{write_wav, WavFormat};
use audio_types::{AudioBuffer, AudioSpec, ChannelLayout};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Duration;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static EVENTS: Cell<u64> = const { Cell::new(0) };
}

fn note() {
    COUNTING.with(|c| {
        if c.get() {
            EVENTS.with(|e| e.set(e.get() + 1));
        }
    });
}

struct Counting;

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

fn render(e: &mut Engine, block: &mut [f32]) -> u64 {
    EVENTS.with(|x| x.set(0));
    COUNTING.with(|c| c.set(true));
    e.render_manual(block).unwrap();
    COUNTING.with(|c| c.set(false));
    EVENTS.with(|x| x.get())
}

#[test]
fn the_engines_render_callback_never_allocates_or_frees_through_playback_mode_changes_seeks_and_pauses(
) {
    let rate = 48000u32;
    let secs = 8.0;
    let n = (secs * rate as f64) as usize;
    let samples: Vec<f32> = (0..n)
        .flat_map(|i| {
            let v = 0.5 * ((i as f32) * 0.03).sin();
            [v, v * 0.8]
        })
        .collect();
    let path = std::env::temp_dir().join(format!("vyom_rt_alloc_{}.wav", std::process::id()));
    write_wav(
        &path,
        &AudioBuffer {
            spec: AudioSpec::new(rate, ChannelLayout::Stereo),
            samples,
        },
        WavFormat::Float32,
        true,
    )
    .unwrap();

    let mut e = Engine::new(SinkKind::Manual { sample_rate: rate });
    e.set_volume(1.0);
    e.set_params(GraphParams::default()).unwrap();
    e.load(&path).unwrap();
    e.play().unwrap();

    let mut block = vec![0.0f32; 480 * 2];
    let (events, blocks, audible) = (Cell::new(0u64), Cell::new(0u64), Cell::new(0u64));
    let mut run = |e: &mut Engine, count: usize| {
        for _ in 0..count {
            events.set(events.get() + render(e, &mut block));
            blocks.set(blocks.get() + 1);
            audible.set(audible.get() + block.iter().any(|v| v.abs() > 0.01) as u64);
            std::thread::sleep(Duration::from_micros(400)); // lets the decoder thread keep up
        }
    };

    run(&mut e, 60); // prefill and first blocks (first-use initialisation is not part of the claim)
    events.set(0);
    let orbit = SpatialMode::Orbit(audio_spatial::OrbitParams::default());
    for round in 0..6 {
        run(&mut e, 25);
        e.set_mode(if round % 2 == 0 {
            orbit
        } else {
            SpatialMode::Bypass
        })
        .unwrap(); // a prepared chain is installed
        run(&mut e, 25);
        let p = GraphParams {
            gain_db: -(round as f32),
            ..Default::default()
        };
        e.set_params(p).unwrap();
        run(&mut e, 10);
        e.seek(1.0 + round as f64).unwrap(); // an epoch change: the render thread discards stale audio and adopts the new position
        run(&mut e, 40);
        e.pause().unwrap();
        run(&mut e, 10);
        e.play().unwrap();
        run(&mut e, 10);
        let _ = e.status(); // reclaims retired chains on this (controller) side
    }
    let _ = std::fs::remove_file(&path);
    let (events, blocks, audible) = (events.get(), blocks.get(), audible.get());
    assert!(
        audible > blocks / 3,
        "the test must actually be playing audio ({audible} of {blocks} blocks audible)"
    );
    assert_eq!(events, 0, "the render callback allocated, reallocated or freed memory {events} time(s) over {blocks} blocks");
}

/// Moving a source in Objects mode is a live parameter update on the render thread: panning it to a new direction (VBAP) and
/// retargeting the per-sample gain glide must not touch the heap.
#[test]
fn moving_sources_in_objects_mode_never_allocates_or_frees_on_the_render_thread() {
    use audio_graph::{ObjectsParams, MAX_OBJECTS};
    let rate = 48000u32;
    let channels = 6usize;
    let n = 6 * rate as usize;
    let samples: Vec<f32> = (0..n)
        .flat_map(|i| {
            (0..channels).map(move |c| 0.3 * ((i as f32) * 0.02 * (c as f32 + 1.0)).sin())
        })
        .collect();
    let path = std::env::temp_dir().join(format!("vyom_rt_alloc_obj_{}.wav", std::process::id()));
    write_wav(
        &path,
        &AudioBuffer {
            spec: AudioSpec::new(rate, ChannelLayout::Surround51),
            samples,
        },
        WavFormat::Float32,
        true,
    )
    .unwrap();

    let mut e = Engine::new(SinkKind::Manual { sample_rate: rate });
    e.set_volume(1.0);
    e.set_params(GraphParams::default()).unwrap();
    e.load(&path).unwrap();
    let mut objects = ObjectsParams::default_for(channels);
    objects.target = ChannelLayout::Surround51;
    e.set_mode(SpatialMode::Objects(objects)).unwrap();
    e.play().unwrap();

    let mut block = vec![0.0f32; 480 * 6];
    let mut events = 0u64;
    let mut audible = 0u64;
    let mut blocks = 0u64;
    let mut run = |e: &mut Engine, count: usize, counted: bool| {
        for _ in 0..count {
            let n = render(e, &mut block);
            if counted {
                events += n;
            }
            blocks += 1;
            audible += block.iter().any(|v| v.abs() > 0.01) as u64;
            std::thread::sleep(Duration::from_micros(400));
        }
    };
    run(&mut e, 60, false);
    for step in 0..40 {
        let mut p = objects;
        for (i, o) in p.objects.iter_mut().enumerate().take(MAX_OBJECTS) {
            o.azimuth_deg = -170.0 + ((step * 17 + i * 53) % 340) as f32;
            o.elevation_deg = ((step * 7 + i * 11) % 60) as f32 - 20.0;
            o.gain_db = -(((step + i) % 9) as f32);
        }
        p.listener_yaw_deg = (step as f32) * 9.0 - 180.0;
        e.set_mode(SpatialMode::Objects(p)).unwrap(); // same kind: a live update, no crossfade
        run(&mut e, 6, true);
    }
    let _ = e.status();
    let _ = std::fs::remove_file(&path);
    assert!(
        audible > blocks / 3,
        "the test must actually be playing audio ({audible} of {blocks} blocks audible)"
    );
    assert_eq!(events, 0, "moving object sources allocated, reallocated or freed memory {events} time(s) on the render thread");
}
