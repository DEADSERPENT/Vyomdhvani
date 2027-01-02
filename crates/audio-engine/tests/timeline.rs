//! The multitrack timeline through the live engine (M2): the same decoder-less worker, ring and render core that play a file play the
//! timeline, an edit made while it plays is heard soon after, a seek lands on the right place, and the length follows the edits.

use audio_engine::{Engine, GraphParams, Live, SinkKind};
use audio_timeline::MemoryMedia;
use session_model::edit::*;
use session_model::*;
use std::time::{Duration, Instant};

const RATE: u32 = 48_000;

fn engine() -> Engine {
    let mut e = Engine::new(SinkKind::Manual { sample_rate: RATE });
    e.set_volume(1.0);
    e.set_params(GraphParams {
        limiter_enabled: false,
        ..Default::default()
    })
    .unwrap();
    e
}

/// A session with one track holding one clip of `frames` frames of `media` (stereo, at the session rate).
fn session_with(frames: u64) -> Session {
    let mut s = Session::new("Live", "test");
    s.id = "live".into();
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
    let mut a = Track {
        id: "a".into(),
        name: "A".into(),
        kind: TrackKind::Audio,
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
    };
    a.clips = vec![Clip {
        id: "c".into(),
        media: "m".into(),
        start: 0,
        offset: 0,
        length: frames,
        gain_db: 0.0,
        fade_in: 0,
        fade_out: 0,
        mute: false,
        reversed: false,
    }];
    let m = Track {
        id: "master".into(),
        name: "Master".into(),
        kind: TrackKind::Master,
        ..a.clone()
    };
    s.tracks = vec![a, Track { clips: vec![], ..m }];
    s
}

fn dc(frames: usize, v: f32) -> MemoryMedia {
    let mut m = MemoryMedia::new();
    m.insert("m", 2, &vec![v; frames * 2]);
    m
}

fn pump(e: &mut Engine, secs: f64) -> Vec<f32> {
    let mut out = Vec::new();
    let mut block = vec![0.0f32; 480 * 2];
    let t = Instant::now();
    while out.len() < (secs * RATE as f64) as usize * 2 && t.elapsed() < Duration::from_secs(30) {
        e.render_manual(&mut block).unwrap();
        out.extend_from_slice(&block);
        std::thread::sleep(Duration::from_micros(500));
    }
    out
}

fn level(v: &[f32]) -> f32 {
    v.iter().map(|x| x.abs()).sum::<f32>() / v.len().max(1) as f32
}

#[test]
fn the_timeline_plays_to_its_end_and_an_edit_made_while_it_plays_is_heard() {
    let frames = (RATE as u64) * 4;
    let live = Live::new(session_with(frames), dc(frames as usize, 0.5));
    let mut e = engine();
    let info = e.load_timeline(live.clone()).unwrap();
    assert_eq!(info.source.codec, "Timeline");
    assert!((e.status().unwrap().duration_secs.unwrap() - 4.0).abs() < 1e-9);
    e.play().unwrap();
    let before = pump(&mut e, 0.8);
    let steady = level(&before[before.len() - 4800..]);
    assert!(
        (steady - 0.5).abs() < 0.01,
        "the clip plays at its level: {steady}"
    );

    // halve the clip's level while it plays: nothing tells the engine, the shallow buffer lets it through
    {
        let mut g = live.lock();
        let cmd = set_clip_gain(&g.session, "c", -6.0206).unwrap();
        apply(&mut g.session, &cmd).unwrap();
    }
    let after = pump(&mut e, 0.6);
    let tail = level(&after[after.len() - 4800..]);
    assert!(
        (tail - 0.25).abs() < 0.01,
        "the edit is heard within 0.6 s: {tail}"
    );
    // and it cost no time: a flush would have cost the prefill, about 120 ms
    let s = e.status().unwrap();
    assert!(
        (s.position_secs - (0.8 + 0.6)).abs() < 0.1,
        "the playhead kept its place: {}",
        s.position_secs
    );
    assert_eq!(e.status().unwrap().underruns, 0);
}

#[test]
fn a_seek_lands_on_the_right_place_and_the_length_follows_the_edits() {
    // a ramp whose value is the time: 0.8 * frame / total
    let frames = (RATE as u64) * 3;
    let mut m = MemoryMedia::new();
    m.insert(
        "m",
        2,
        &(0..frames)
            .flat_map(|i| {
                let v = 0.8 * i as f32 / frames as f32;
                [v, v]
            })
            .collect::<Vec<f32>>(),
    );
    let live = Live::new(session_with(frames), m);
    let mut e = engine();
    e.load_timeline(live.clone()).unwrap();
    e.seek(2.0).unwrap();
    e.play().unwrap();
    let out = pump(&mut e, 0.5);
    let last = out[out.len() - 2];
    // somewhere between 2.0 s and 2.5 s into a 3 s ramp: 0.8 * 2/3 = 0.533 to 0.8 * 2.5/3 = 0.667
    assert!(
        last > 0.50 && last < 0.70,
        "after seeking to 2 s the ramp reads {last}"
    );

    // shorten the clip to one second: the length follows
    {
        let mut g = live.lock();
        let cmd = trim_clip(&g.session, "c", 0, RATE as u64).unwrap();
        apply(&mut g.session, &cmd).unwrap();
    }
    let secs = e.status().unwrap().duration_secs.unwrap();
    assert!((secs - 1.0).abs() < 1e-9, "duration after the edit: {secs}");
}

#[test]
fn a_timeline_survives_an_output_rebuild_at_the_same_position() {
    // a mode change rebuilds the output from the loaded source: that must be the timeline, not a file
    let frames = (RATE as u64) * 3;
    let live = Live::new(session_with(frames), dc(frames as usize, 0.5));
    let mut e = engine();
    e.load_timeline(live).unwrap();
    e.set_low_latency(true).unwrap();
    assert!(e.is_timeline());
    e.play().unwrap();
    let out = pump(&mut e, 0.6);
    assert!((level(&out[out.len() - 4800..]) - 0.5).abs() < 0.01);
}

#[test]
fn an_unloaded_engine_holds_nothing_and_loads_again() {
    let frames = (RATE as u64) * 3;
    let live = Live::new(session_with(frames), dc(frames as usize, 0.5));
    let mut e = engine();
    e.load_timeline(live.clone()).unwrap();
    e.play().unwrap();
    e.unload();
    assert!(e.track().is_none() && e.status().is_none() && !e.is_timeline());
    assert!(e.play().is_err(), "there is nothing to play");
    e.unload();
    e.load_timeline(live).unwrap();
    e.play().unwrap();
    let out = pump(&mut e, 0.6);
    assert!((level(&out[out.len() - 4800..]) - 0.5).abs() < 0.01);
}

#[test]
fn a_loop_range_wraps_at_its_end_without_a_gap_and_the_work_does_not_finish() {
    let frames = (RATE as u64) * 2;
    let mut m = MemoryMedia::new();
    m.insert(
        "m",
        2,
        &(0..frames as usize)
            .flat_map(|i| {
                let v = i as f32 / frames as f32;
                [v, v]
            })
            .collect::<Vec<f32>>(),
    );
    let live = Live::new(session_with(frames), m);
    live.set_loop(Some((RATE as u64 / 2, RATE as u64)));
    let mut e = engine();
    e.load_timeline(live.clone()).unwrap();
    e.play().unwrap();
    let out = pump(&mut e, 2.5);
    // the ramp is 0.25 at the start of the range and 0.5 at its end: after the first pass everything stays inside it
    let late = &out[(1.4 * RATE as f64) as usize * 2..];
    assert!(
        late.iter().all(|v| (0.24..=0.51).contains(v)),
        "min {:?} max {:?}",
        late.iter().cloned().fold(f32::MAX, f32::min),
        late.iter().cloned().fold(f32::MIN, f32::max)
    );
    assert!(!e.status().unwrap().finished, "a loop keeps playing");
    // taking the loop away lets it run on to the end
    live.set_loop(None);
    let rest = pump(&mut e, 3.0);
    assert!(rest.iter().any(|v| *v > 0.6) || e.status().unwrap().finished);
}

#[test]
fn a_loop_that_reaches_past_the_work_goes_round_at_its_own_length() {
    // half a second of sound, going round over a whole second
    let frames = RATE as u64 / 2;
    let mut m = MemoryMedia::new();
    m.insert("m", 2, &vec![0.5f32; frames as usize * 2]);
    let live = Live::new(session_with(frames), m);
    live.set_loop(Some((0, RATE as u64)));
    let mut e = engine();
    e.load_timeline(live).unwrap();
    e.play().unwrap();
    let out = pump(&mut e, 4.0);
    assert!(!e.status().unwrap().finished);
    let loud: Vec<bool> = out.chunks_exact(2).map(|f| f[0] > 0.25).collect();
    let starts: Vec<usize> = (1..loud.len())
        .filter(|&i| loud[i] && !loud[i - 1])
        .collect();
    assert!(starts.len() >= 3, "{starts:?}");
    for w in starts[1..].windows(2) {
        assert_eq!(w[1] - w[0], RATE as usize, "{starts:?}");
    }
}

fn ramp_sine(frames: usize) -> MemoryMedia {
    let mut m = MemoryMedia::new();
    m.insert(
        "m",
        2,
        &(0..frames)
            .flat_map(|i| {
                let t = i as f32;
                [0.5 * (t * 0.013).sin(), 0.4 * (t * 0.021).cos()]
            })
            .collect::<Vec<f32>>(),
    );
    m
}

/// Gate RG-05: the same session rendered in real time through the engine and rendered offline agrees within a defined tolerance.
/// The tolerance is 1e-5 per sample (about -100 dBFS): the engine passes the audio through its graph, a flat EQ and a unity gain, and
/// the offline render does not.
#[test]
fn gate_rg05_the_engine_in_real_time_matches_the_offline_render() {
    let frames = (RATE as u64) * 3;
    let mut s = session_with(frames);
    s.tracks[0].gain_db = -3.0;
    s.tracks[0].pan = 0.3;
    s.tracks[0].clips[0].fade_in = 4_800;
    s.tracks[0].clips[0].fade_out = 9_600;
    let offline = audio_timeline::Timeline::new(&s).render_offline(
        &ramp_sine(frames as usize),
        0,
        frames,
        1024,
    );
    let live = Live::new(s, ramp_sine(frames as usize));
    let mut e = engine();
    e.load_timeline(live).unwrap();
    e.play().unwrap();
    // the ring is given a moment to fill, as it is before a sound card first asks for audio
    std::thread::sleep(Duration::from_millis(300));
    let played = pump(&mut e, 3.2);
    assert!(
        played.len() >= offline.len(),
        "the engine delivered the whole work"
    );
    // the engine delivers the work after a fixed start-up delay (its buffering); find it on a stretch from the middle, then compare it all
    let mid = 96_000..192_000;
    let (lag, _) = (0..4_800usize)
        .map(|lag| {
            (
                lag,
                offline[mid.clone()]
                    .iter()
                    .zip(&played[mid.start + lag * 2..])
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0f32, f32::max),
            )
        })
        .fold((0, f32::MAX), |best, x| if x.1 < best.1 { x } else { best });
    assert!(
        lag < 2_400,
        "the start-up delay is {lag} frames, more than 50 ms"
    );
    let n = offline.len().min(played.len() - lag * 2);
    // the engine ramps the sound in over its first few milliseconds when playback starts, so a start does not click: those frames are
    // measured on their own, and everything after them is held to the tolerance
    let ramp = 960; // 20 ms
    let diff = |r: std::ops::Range<usize>| {
        offline[r.start * 2..r.end * 2]
            .iter()
            .zip(&played[lag * 2 + r.start * 2..lag * 2 + r.end * 2])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max)
    };
    let frames_n = n / 2;
    let worst = diff(ramp..frames_n - ramp);
    let start_ramp = diff(0..ramp);
    println!("RG-05: {frames_n} frames compared after a {lag}-frame start-up delay: worst difference {worst:e} after the first 20 ms, {start_ramp:e} inside them");
    assert!(
        frames_n >= (frames as usize) - 2,
        "the whole work was compared"
    );
    assert!(worst < 1e-5, "real time and offline differ by {worst:e}");
}
