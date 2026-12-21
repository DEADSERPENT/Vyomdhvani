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
    s.media = vec![Media { id: "m".into(), path: "C:\\m.wav".into(), relative: None, sample_rate: RATE, channels: 2, frames, fingerprint: None }];
    let mut list: Vec<Track> = (0..tracks)
        .map(|k| Track {
            id: format!("t{k}"), name: format!("T{k}"), kind: TrackKind::Audio, channels: 2, gain_db: -(k as f64 % 6.0), pan: ((k % 9) as f64 - 4.0) / 5.0, mute: false, solo: false, colour: None,
            folder: None, output: if k % 2 == 0 { Some("bus".into()) } else { None }, sends: if k % 3 == 0 { vec![Send { target: "bus".into(), gain_db: -8.0, pre_fader: false }] } else { vec![] },
            clips: vec![Clip { id: format!("c{k}"), media: "m".into(), start: 0, offset: 0, length: frames, gain_db: 0.0, fade_in: 480, fade_out: 480, mute: false }],
        })
        .collect();
    list.push(Track { id: "bus".into(), name: "Bus".into(), kind: TrackKind::Bus, channels: 2, gain_db: 0.0, pan: 0.0, mute: false, solo: false, colour: None, folder: None, output: None, sends: vec![], clips: vec![] });
    list.push(Track { id: "master".into(), name: "Master".into(), kind: TrackKind::Master, channels: 2, gain_db: 0.0, pan: 0.0, mute: false, solo: false, colour: None, folder: None, output: None, sends: vec![], clips: vec![] });
    s.tracks = list;
    // automation on every fourth track, so the lanes are in the measurement too
    for k in (0..tracks).step_by(4) {
        s.automation.push(Lane { target: Target { track: format!("t{k}"), param: "gain".into() }, points: (0..20).map(|i| Point { frame: i * 24_000, value: -(i as f64 % 5.0), curve: Curve::Smooth }).collect() });
    }
    s
}

#[test]
fn gate_rg04_the_render_time_per_block_stays_inside_the_budget() {
    let frames = (RATE as u64) * 20;
    let mut media = MemoryMedia::new();
    media.insert("m", 2, &(0..frames as usize).flat_map(|i| { let t = i as f32; [0.2 * (t * 0.011).sin(), 0.2 * (t * 0.017).cos()] }).collect::<Vec<f32>>());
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
        let (median, p99, worst) = (times[times.len() / 2], times[times.len() * 99 / 100], *times.last().unwrap());
        println!("{n:>7} {median:>11.1} {p99:>11.1} {worst:>11.1}");
        if !cfg!(debug_assertions) {
            let median_budget = if n <= 32 { 0.10 } else { 0.20 };
            assert!(median < block_us * median_budget, "{n} tracks: median {median:.1} us is over {:.0} % of the block", median_budget * 100.0);
            assert!(p99 < block_us * 0.50, "{n} tracks: p99 {p99:.1} us is over 50 % of the block");
        }
    }
}
