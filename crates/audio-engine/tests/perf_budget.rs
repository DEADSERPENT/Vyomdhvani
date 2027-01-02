//! Gate RG-04: the budgets are written down (docs/engineering/performance-budgets.md) and measured. This test is the measurement:
//! it renders blocks of a stress timeline the way the callback's producer does and checks the time per block against the budget.
//!
//! The budgets are about release builds. A debug build is far slower and is only measured, not judged:
//!   cargo test --release -p audio-engine --test perf_budget -- --nocapture

use audio_timeline::MemoryMedia;
use session_model::*;
use std::time::Instant;

const RATE: u32 = 48_000;
const BLOCK: usize = 480; // 10 ms

fn session(tracks: usize, frames: u64) -> Session {
    let mut s = Session::new("Budget", "test");
    s.id = "budget".into();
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
    let mut list: Vec<Track> = (0..tracks)
        .map(|k| Track {
            id: format!("t{k}"),
            name: format!("T{k}"),
            kind: TrackKind::Audio,
            channels: 2,
            gain_db: -(k as f64 % 6.0),
            pan: ((k % 9) as f64 - 4.0) / 5.0,
            mute: false,
            solo: false,
            colour: None,
            folder: None,
            frozen: None,
            place: None,
            output: if k % 2 == 0 { Some("bus".into()) } else { None },
            sends: if k % 3 == 0 {
                vec![Send {
                    target: "bus".into(),
                    gain_db: -8.0,
                    pre_fader: false,
                }]
            } else {
                vec![]
            },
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
        })
        .collect();
    list.push(Track {
        id: "bus".into(),
        name: "Bus".into(),
        kind: TrackKind::Bus,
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
    list.push(Track {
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
    s.tracks = list;
    // automation on every fourth track, so the lanes are in the measurement too
    for k in (0..tracks).step_by(4) {
        s.automation.push(Lane {
            target: Target {
                track: format!("t{k}"),
                param: "gain".into(),
            },
            points: (0..20)
                .map(|i| Point {
                    frame: i * 24_000,
                    value: -(i as f64 % 5.0),
                    curve: Curve::Smooth,
                })
                .collect(),
        });
    }
    s
}

/// The tests here measure time, so they take turns.
static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn gate_rg04_the_render_time_per_block_stays_inside_the_budget() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let frames = (RATE as u64) * 20;
    let mut media = MemoryMedia::new();
    media.insert(
        "m",
        2,
        &(0..frames as usize)
            .flat_map(|i| {
                let t = i as f32;
                [0.2 * (t * 0.011).sin(), 0.2 * (t * 0.017).cos()]
            })
            .collect::<Vec<f32>>(),
    );
    let block_us = BLOCK as f64 / RATE as f64 * 1e6;
    println!("block {BLOCK} frames = {block_us:.0} us");
    println!("{:>7} {:>11} {:>11} {:>11}  budget (release): median <= 10 % (20 % at 64 tracks), p99 < 50 % of the block", "tracks", "median us", "p99 us", "worst us");
    for &n in &[8usize, 16, 32, 64] {
        let s = session(n, frames);
        let tl = audio_timeline::Timeline::new(&s);
        let mut buf = vec![[0.0f32; 2]; BLOCK];
        let mut times = Vec::new();
        for k in 0..2_000u64 {
            let t0 = Instant::now();
            tl.render(&media, k * BLOCK as u64, &mut buf);
            times.push(t0.elapsed().as_secs_f64() * 1e6);
        }
        times.sort_by(f64::total_cmp);
        let (median, p99, worst) = (
            times[times.len() / 2],
            times[times.len() * 99 / 100],
            *times.last().unwrap(),
        );
        println!("{n:>7} {median:>11.1} {p99:>11.1} {worst:>11.1}");
        if !cfg!(debug_assertions) {
            let median_budget = if n <= 32 { 0.10 } else { 0.20 };
            assert!(
                median < block_us * median_budget,
                "{n} tracks: median {median:.1} us is over {:.0} % of the block",
                median_budget * 100.0
            );
            assert!(
                p99 < block_us * 0.50,
                "{n} tracks: p99 {p99:.1} us is over 50 % of the block"
            );
        }
    }
}

/// M3: every track with every section of its channel strip working. A jump (a seek, or a loop going round) also runs the audio
/// before it through the strips, and has to be done well before the 200 ms the engine keeps ready runs out.
#[test]
fn full_channel_strips_stay_inside_the_budget() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let frames = (RATE as u64) * 20;
    let mut media = MemoryMedia::new();
    media.insert(
        "m",
        2,
        &(0..frames as usize)
            .flat_map(|i| {
                let t = i as f32;
                [0.6 * (t * 0.11).sin(), 0.6 * (t * 0.17).cos()]
            })
            .collect::<Vec<f32>>(),
    );
    let block_us = BLOCK as f64 / RATE as f64 * 1e6;
    let mut s = session(32, frames);
    for t in &mut s.tracks {
        t.strip.gate.enabled = true;
        t.strip.eq.enabled = true;
        t.strip.eq.low_cut = true;
        t.strip.eq.bands.iter_mut().for_each(|b| b.gain_db = 3.0);
        t.strip.comp.enabled = true;
        t.strip.limiter.enabled = true;
        // the bus is a return with both effects on it
        if t.kind == TrackKind::Bus {
            t.strip.delay.enabled = true;
            t.strip.reverb.enabled = true;
        }
    }
    session_model::validate(&s).unwrap();
    let tl = audio_timeline::Timeline::new(&s);
    let mut memory = audio_timeline::Memory::new();
    let mut buf = vec![[0.0f32; 2]; BLOCK];
    let (mut blocks, mut jumps) = (Vec::new(), Vec::new());
    for j in 0..10u64 {
        for k in 0..60u64 {
            let t0 = Instant::now();
            tl.render_with(
                &media,
                &mut memory,
                RATE as u64 * (1 + j) + k * BLOCK as u64,
                &mut buf,
            );
            let us = t0.elapsed().as_secs_f64() * 1e6;
            if k == 0 { &mut jumps } else { &mut blocks }.push(us);
        }
    }
    blocks.sort_by(f64::total_cmp);
    jumps.sort_by(f64::total_cmp);
    let (block, jump) = (
        blocks[blocks.len() / 2] / block_us,
        jumps[jumps.len() / 2] / 1000.0,
    );
    println!(
        "32 full strips and a return with delay and reverb: {:.0} % of the block, a jump {jump:.0} ms",
        block * 100.0
    );
    if !cfg!(debug_assertions) {
        // measured: 22 % plugged in, 40 % on battery in the laptop's silent mode
        assert!(block < 0.50, "{:.0} % of the block", block * 100.0);
        assert!(jump < 130.0, "a jump takes {jump:.0} ms");
    }
}
