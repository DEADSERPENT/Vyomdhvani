//! Routing integrity (M3: RG-13, MIX-15, ENG-23): any routing without a loop can be built and sounds as the sum of its paths, on the
//! right frame; every loop is refused; and an engine handed one all the same goes on.

use audio_timeline::{MemoryMedia, Timeline};
use session_model::*;

const RATE: u32 = 48_000;
const LEN: usize = 4096;
const HIT: usize = 1500;

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

fn channel(id: String, kind: TrackKind) -> Track {
    Track {
        name: format!("Channel {id}"),
        id,
        kind,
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
        strip: Strip::default(),
        clips: vec![],
    }
}

/// `audio` tracks with one click each, `buses` buses with nothing connected, and a master.
fn desk(audio: usize, buses: usize) -> (Session, MemoryMedia) {
    let mut s = Session::new("Routing", "test");
    s.id = "p".into();
    let mut mem = MemoryMedia::new();
    for k in 0..audio {
        let mut x = vec![0.0f32; LEN * 2];
        x[HIT * 2] = 1e-4 * (k + 1) as f32;
        x[HIT * 2 + 1] = x[HIT * 2];
        mem.insert(&format!("m{k}"), 2, &x);
        s.media.push(Media {
            id: format!("m{k}"),
            path: format!("C:\\m{k}.wav"),
            relative: None,
            sample_rate: RATE,
            channels: 2,
            frames: LEN as u64,
            fingerprint: None,
            recipe: None,
        });
        let mut t = channel(format!("t{k}"), TrackKind::Audio);
        t.clips = vec![Clip {
            id: format!("c{k}"),
            media: format!("m{k}"),
            start: 0,
            offset: 0,
            length: LEN as u64,
            gain_db: 0.0,
            fade_in: 0,
            fade_out: 0,
            mute: false,
            reversed: false,
        }];
        s.tracks.push(t);
    }
    for k in 0..buses {
        s.tracks.push(channel(format!("b{k}"), TrackKind::Bus));
    }
    s.tracks.push(channel("master".into(), TrackKind::Master));
    (s, mem)
}

/// Connect everything at random, loops included.
fn wire(r: &mut Rng, s: &mut Session, audio: usize, buses: usize) {
    for i in 0..audio + buses {
        let bus = |r: &mut Rng| {
            let k = r.below(buses);
            (audio + k != i).then(|| format!("b{k}"))
        };
        let output = if r.one_in(3) { None } else { bus(r) };
        let mut sends: Vec<Send> = Vec::new();
        for _ in 0..r.below(3) {
            if let Some(target) = bus(r).filter(|t| sends.iter().all(|x| x.target != *t)) {
                sends.push(Send {
                    target,
                    gain_db: -6.0 - r.below(12) as f64,
                    pre_fader: r.one_in(2),
                });
            }
        }
        let t = &mut s.tracks[i];
        t.output = output;
        t.sends = sends;
        t.gain_db = -(r.below(10) as f64);
        // looks ahead, so what meets it has to wait; far too quiet for it to turn anything down
        t.strip.limiter.enabled = r.one_in(3);
        if r.one_in(5) {
            let k = r.below(audio + buses);
            if k != i {
                let from = s.tracks[k].id.clone();
                let c = &mut s.tracks[i].strip.comp;
                c.enabled = r.one_in(2);
                c.threshold_db = 0.0;
                c.key = Some(from);
            }
        }
    }
}

/// Whether a session has a loop, worked out another way than the model does: take away channels nothing feeds until none is left.
fn has_loop(s: &Session) -> bool {
    let mut left: Vec<&Track> = s.tracks.iter().collect();
    loop {
        let before = left.len();
        let fed = |t: &Track, by: &Track| {
            by.output.as_ref() == Some(&t.id)
                || by.sends.iter().any(|x| x.target == t.id)
                || t.strip.keys().any(|k| k == by.id)
        };
        let next: Vec<&Track> = left
            .iter()
            .copied()
            .filter(|t| left.iter().any(|by| fed(t, by)))
            .collect();
        left = next;
        if left.is_empty() {
            return false;
        }
        if left.len() == before {
            return true;
        }
    }
}

/// What a click of 1 on channel `i` is at the master: the sum over every path.
fn paths(s: &Session, i: usize) -> f64 {
    let gain = |db: f64| 10f64.powf(db / 20.0);
    let t = &s.tracks[i];
    let at = |id: &str| s.tracks.iter().position(|t| t.id == id).unwrap();
    if t.kind == TrackKind::Master {
        return 1.0;
    }
    let out = gain(t.gain_db) * paths(s, at(t.output.as_deref().unwrap_or("master")));
    t.sends.iter().fold(out, |sum, x| {
        let fader = if x.pre_fader { 1.0 } else { gain(t.gain_db) };
        sum + fader * gain(x.gain_db) * paths(s, at(&x.target))
    })
}

fn render(s: &Session, mem: &MemoryMedia) -> Vec<f32> {
    Timeline::new(s).render_offline(mem, 0, LEN as u64, 512)
}

#[test]
fn gate_rg13_every_routing_sounds_as_its_paths_and_every_loop_is_refused() {
    let mut r = Rng(0x5eed_1234_9876);
    let (mut good, mut loops, mut deep) = (0, 0, 0);
    while good < 400 {
        let (audio, buses) = (2 + r.below(4), 2 + r.below(6));
        let (mut s, mem) = desk(audio, buses);
        wire(&mut r, &mut s, audio, buses);
        let looped = has_loop(&s);
        match validate(&s) {
            Err(e) => {
                assert!(looped && e.contains("loop"), "{e}");
                loops += 1;
                // the engine never gets this, but it must not hang, fail or go silent if it does
                let out = render(&s, &mem);
                assert!(out.iter().all(|v| v.is_finite()));
            }
            Ok(()) => {
                assert!(!looped);
                good += 1;
                let want: f64 = (0..audio)
                    .map(|k| 1e-4 * (k + 1) as f64 * paths(&s, k))
                    .sum();
                let out = render(&s, &mem);
                let got = out[HIT * 2] as f64;
                assert!((got / want - 1.0).abs() < 1e-4, "{got} for {want}");
                // all of it on that one frame: nothing is early or late
                let rest = out
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| k / 2 != HIT)
                    .fold(0f32, |a, (_, v)| a.max(v.abs()));
                assert!((rest as f64) < want * 1e-4, "{rest} beside {want}");
                deep += (Timeline::new(&s).latency() > 200) as u32;
            }
        }
    }
    assert!(loops > 100, "only {loops} loops were tried");
    assert!(deep > 20, "only {deep} had several delays in a row");
}

#[test]
fn an_engine_handed_a_loop_keeps_everything_else_sounding() {
    let (mut s, mem) = desk(2, 2);
    s.tracks[0].output = Some("b0".into());
    s.tracks[2].output = Some("b1".into());
    s.tracks[3].output = Some("b0".into());
    assert!(validate(&s).unwrap_err().contains("loop"));
    // the second track goes straight to the master
    let out = render(&s, &mem);
    assert!((out[HIT * 2] - 2e-4).abs() < 1e-8, "{}", out[HIT * 2]);
}

#[test]
fn a_chain_of_every_bus_a_session_would_use_is_built_and_stays_in_time() {
    let n = 64;
    let (mut s, mem) = desk(1, n);
    s.tracks[0].output = Some("b0".into());
    for k in 0..n {
        s.tracks[1 + k].strip.limiter.enabled = true;
        if k + 1 < n {
            s.tracks[1 + k].output = Some(format!("b{}", k + 1));
        }
    }
    validate(&s).unwrap();
    let out = render(&s, &mem);
    assert!((out[HIT * 2] - 1e-4).abs() < 1e-9, "{}", out[HIT * 2]);
}
