//! Where a take belongs on the timeline.
//!
//! A musician plays to what they hear, so a take is lined up with what the output played. The device clock leaves out what the
//! driver adds after it, and that changes from run to run. So while recording, what the engine sends out is found again in what
//! the output plays. What is left is the way from the output through the air into the input: `measure` finds it once for an output
//! and an input, and it is remembered.

use audio_engine::Tap;
use audio_output_wasapi::{
    open_capture_stream, open_stream, CaptureHandle, CapturePacket, CaptureSink, CaptureSource,
    StreamOptions,
};
use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const HNS: f64 = 1e7;
/// The time stamps of one device are averaged over this long on either side.
const SMOOTH_SECS: f64 = 5.0;
/// Sound is looked for this long before and after it was made.
const EARLY_SECS: f64 = 0.02;
const LATE_SECS: f64 = 0.3;

fn median(v: &mut [f64]) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied()
}

/// The time stamps of the packets of a stream: when each frame was, with the scatter of single stamps taken out.
#[derive(Default, Clone)]
pub struct Stamps {
    rate: f64,
    /// For each packet, its time and the time frame 0 would have had going by it.
    seen: Vec<(f64, f64)>,
}

impl Stamps {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate as f64,
            seen: Vec::new(),
        }
    }

    pub fn add(&mut self, frame: u64, qpc_100ns: u64) {
        let t = qpc_100ns as f64 / HNS;
        self.seen.push((t, t - frame as f64 / self.rate));
    }

    fn zero_near(&self, t: f64) -> Option<f64> {
        let a = self.seen.partition_point(|s| s.0 < t - SMOOTH_SECS);
        let b = self.seen.partition_point(|s| s.0 <= t + SMOOTH_SECS);
        let near = if a < b {
            &self.seen[a..b]
        } else {
            &self.seen[..]
        };
        median(&mut near.iter().map(|s| s.1).collect::<Vec<_>>())
    }

    /// Seconds into the stream at time `t`.
    pub fn secs_into(&self, t: f64) -> Option<f64> {
        Some(t - self.zero_near(t)?)
    }

    /// When a frame was.
    fn time_of(&self, frame: f64) -> Option<f64> {
        let near = self.seen.get(self.seen.len() / 2)?.1 + frame / self.rate;
        Some(self.zero_near(near)? + frame / self.rate)
    }
}

/// How many frames into `long` the sound of `short` begins. None when it is not there, or when it fits in more than one place.
fn find(short: &[f32], long: &[f32]) -> Option<usize> {
    if short.len() < 64 || long.len() <= short.len() {
        return None;
    }
    // the differences: low notes look alike over many milliseconds and would blur the place
    let edge = |v: &[f32], n: usize| {
        let mut o = vec![0.0f64; n];
        for i in 1..v.len() {
            o[i] = (v[i] - v[i - 1]) as f64;
        }
        o
    };
    let n = long.len().next_power_of_two();
    let (mut xr, mut yr) = (edge(short, n), edge(long, n));
    let ex: f64 = xr.iter().map(|v| v * v).sum();
    let mut sums = vec![0.0f64; long.len() + 1];
    for i in 0..long.len() {
        sums[i + 1] = sums[i] + yr[i] * yr[i];
    }
    if ex <= 1e-12 || sums[long.len()] <= 1e-12 {
        return None;
    }
    let (mut xi, mut yi) = (vec![0.0f64; n], vec![0.0f64; n]);
    audio_dsp::spectrum::fft(&mut xr, &mut xi);
    audio_dsp::spectrum::fft(&mut yr, &mut yi);
    // the conjugate of conj(X) * Y, so that a second forward transform is the inverse
    for i in 0..n {
        let re = xr[i] * yr[i] + xi[i] * yi[i];
        let im = xr[i] * yi[i] - xi[i] * yr[i];
        yr[i] = re;
        yi[i] = -im;
    }
    audio_dsp::spectrum::fft(&mut yr, &mut yi);
    let alike: Vec<f64> = (0..=long.len() - short.len())
        .map(|k| {
            let ey = sums[k + short.len()] - sums[k];
            yr[k].abs() / n as f64 / (ex * ey.max(ex * 1e-9)).sqrt()
        })
        .collect();
    let (at, best) = alike
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let elsewhere = alike
        .iter()
        .enumerate()
        .filter(|(k, _)| k.abs_diff(at) > 96)
        .fold(0.0f64, |m, (_, &v)| m.max(v));
    // a chance match is about 0.02; the musician hearing themselves lowers a true one, down to 0.2 when they are much louder
    (best > 0.12 && elsewhere < best * 0.75).then_some(at)
}

/// A moment of the timeline, in seconds, and when it was heard.
#[derive(Clone, Copy, Debug)]
pub struct Reading {
    pub timeline: f64,
    pub heard: f64,
}

struct Packet {
    frames: usize,
    qpc: u64,
}

/// What the output is playing, as one unbroken run of mono frames.
struct Played {
    rate: u32,
    audio: Vec<f32>,
    stamps: Stamps,
}

impl Played {
    fn new(rate: u32) -> Self {
        Self {
            rate,
            audio: Vec::new(),
            stamps: Stamps::new(rate),
        }
    }

    fn add(&mut self, p: &Packet, samples: &[f32]) {
        let t = p.qpc as f64 / HNS;
        let expected = self.stamps.time_of(self.audio.len() as f64);
        // a break, or minutes of sound no longer needed: begin again
        if expected.is_some_and(|e| (e - t).abs() > 0.003)
            || self.audio.len() > self.rate as usize * 20
        {
            *self = Self::new(self.rate);
        }
        self.stamps.add(self.audio.len() as u64, p.qpc);
        self.audio.extend_from_slice(samples);
    }

    fn ends(&self) -> f64 {
        self.stamps
            .time_of(self.audio.len() as f64)
            .unwrap_or(f64::MIN)
    }

    /// When the sound of `x`, made at `made`, was played.
    fn heard(&self, x: &[f32], made: f64) -> Option<f64> {
        let into = |t: f64| Some(self.stamps.secs_into(t)? * self.rate as f64);
        let from = into(made - EARLY_SECS)?.max(0.0) as usize;
        let to = (into(made + LATE_SECS)?.max(0.0) as usize + x.len()).min(self.audio.len());
        let at = find(x, self.audio.get(from..to)?)?;
        self.stamps.time_of((from + at) as f64)
    }
}

/// Listens to the output while a recording runs and notes when moments of the timeline are heard.
pub struct Follow {
    capture: CaptureHandle,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    found: Arc<Mutex<Vec<Reading>>>,
}

impl Follow {
    pub fn start(tap: Tap) -> Result<Self, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let capture = open_capture_stream(
            CaptureSource::Loopback(tap.device.clone()),
            Box::new(move |f| {
                let (ch, rate) = (f.channels as usize, f.sample_rate);
                let (mut samples, samples_rx) = RingBuffer::<f32>::new(rate as usize * 4);
                let (mut packets, packets_rx) = RingBuffer::<Packet>::new(8192);
                tx.send((rate, samples_rx, packets_rx))
                    .map_err(|e| e.to_string())?;
                Ok(
                    Box::new(move |p: CapturePacket<'_>| keep(&mut samples, &mut packets, ch, &p))
                        as CaptureSink,
                )
            }),
        )
        .map_err(|e| e.to_string())?;
        let (rate, samples, packets) = rx.recv().map_err(|e| e.to_string())?;
        if rate != tap.rate {
            return Err("the output runs at another rate".into());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let ended = stop.clone();
        let found: Arc<Mutex<Vec<Reading>>> = Default::default();
        let to = found.clone();
        let worker = std::thread::Builder::new()
            .name("take-align".into())
            .spawn(move || follow(&tap, samples, packets, &ended, &to))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            capture,
            stop,
            worker: Some(worker),
            found,
        })
    }

    pub fn output(&self) -> &str {
        &self.capture.device_name
    }

    pub fn finish(mut self) -> Vec<Reading> {
        self.stop.store(true, Ordering::Release);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        self.capture.stop();
        self.readings()
    }

    /// What has been found so far.
    pub fn readings(&self) -> Vec<Reading> {
        self.found.lock().map(|f| f.clone()).unwrap_or_default()
    }
}

impl Drop for Follow {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Runs on the capture thread: no locking, no allocation. A packet there is no room for is lost, which shows as a break.
fn keep(
    samples: &mut Producer<f32>,
    packets: &mut Producer<Packet>,
    ch: usize,
    p: &CapturePacket<'_>,
) {
    if packets.slots() == 0 {
        return;
    }
    let Ok(room) = samples.write_chunk_uninit(p.frames) else {
        return;
    };
    let g = 1.0 / ch as f32;
    match p.samples {
        Some(x) => room.fill_from_iter(x.chunks_exact(ch).map(|f| f.iter().sum::<f32>() * g)),
        None => room.fill_from_iter(std::iter::repeat_n(0.0, p.frames)),
    };
    let _ = packets.push(Packet {
        frames: p.frames,
        qpc: p.qpc_100ns,
    });
}

fn follow(
    tap: &Tap,
    mut samples: Consumer<f32>,
    mut packets: Consumer<Packet>,
    stop: &AtomicBool,
    found: &Mutex<Vec<Reading>>,
) {
    let rate = tap.rate as f64;
    let window = tap.rate as usize;
    let mut played = Played::new(tap.rate);
    let mut readings: Vec<Reading> = Vec::new();
    // the stretch of output being gathered: where it is from, when it was made, and the sound
    let mut gathered: (u64, u64, Vec<f32>) = (0, 0, Vec::new());
    let mut waiting: std::collections::VecDeque<(u64, u64, Vec<f32>)> = Default::default();
    let mut mono = Vec::new();
    loop {
        let last = stop.load(Ordering::Acquire);
        while let Ok(p) = packets.pop() {
            mono.resize(p.frames, 0.0);
            let _ = samples.pop_partial_slice(&mut mono);
            played.add(&p, &mono);
        }
        tap.read(|b, x| {
            if !b.joined || gathered.2.is_empty() {
                gathered = (
                    b.position,
                    b.qpc_100ns,
                    Vec::with_capacity(window + x.len()),
                );
            }
            gathered.2.extend_from_slice(x);
            if gathered.2.len() >= window {
                let full = std::mem::take(&mut gathered);
                // often at first, then now and then
                let due = readings
                    .last()
                    .is_none_or(|r| readings.len() < 5 || full.1 as f64 / HNS - r.heard > 4.0);
                if due {
                    waiting.push_back(full);
                }
            }
        });
        while let Some((position, made, x)) = waiting.front() {
            let made = *made as f64 / HNS;
            if !last && played.ends() < made + LATE_SECS + x.len() as f64 / rate {
                break;
            }
            if let Some(heard) = played.heard(x, made) {
                let r = Reading {
                    timeline: (*position as f64 - tap.latency_frames as f64) / rate,
                    heard,
                };
                readings.push(r);
                if let Ok(mut f) = found.lock() {
                    f.push(r);
                }
            }
            waiting.pop_front();
        }
        // a silent output delivers nothing: do not wait for it for ever
        while waiting.len() > 5 {
            waiting.pop_front();
        }
        if last {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Seconds into a take at which `at` seconds of the timeline were heard, counting `delay` from the output into the input.
pub fn into_take(readings: &[Reading], take: &Stamps, at: f64, delay: f64) -> Option<f64> {
    let mut v: Vec<f64> = readings
        .iter()
        .filter_map(|r| Some(take.secs_into(r.heard)? - (r.timeline - at) + delay))
        .collect();
    median(&mut v)
}

/// When `at` seconds of the timeline were heard.
pub fn heard_at(readings: &[Reading], at: f64) -> Option<f64> {
    median(
        &mut readings
            .iter()
            .map(|r| r.heard - (r.timeline - at))
            .collect::<Vec<_>>(),
    )
}

/// The largest slip of the playback between two readings, in seconds, when it is enough to be heard.
pub fn slipped(readings: &[Reading]) -> Option<f64> {
    readings
        .windows(2)
        .map(|w| ((w[1].heard - w[1].timeline) - (w[0].heard - w[0].timeline)).abs())
        .filter(|s| *s > 0.005)
        .max_by(f64::total_cmp)
}

/// What has been measured, kept between runs. Seconds.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Delays {
    /// From an output into an input, by `key`.
    #[serde(default)]
    pub air: HashMap<String, f64>,
    /// How much later an output is heard than its clock says, for a recording made to silence.
    #[serde(default)]
    pub output: HashMap<String, f64>,
}

impl Delays {
    pub fn load(path: &Path) -> Self {
        let read = crate::guard::read_small(path, 1 << 20).ok();
        let mut d: Self = read
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        d.air.retain(|_, v| (-0.05..0.5).contains(v));
        d.output.retain(|_, v| (-0.05..0.5).contains(v));
        d
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }

    pub fn key(output: &str, input: &str) -> String {
        format!("{output}|{input}")
    }
}

// ---- measuring

const CHIRPS: usize = 10;
const EVERY_SECS: f64 = 0.4;

fn chirp(rate: f64) -> Vec<f32> {
    use std::f64::consts::PI;
    let t = 0.012;
    (0..(t * rate) as usize)
        .map(|i| {
            let x = i as f64 / rate;
            let shape = (PI * x / t).sin().powi(2);
            (shape * (2.0 * PI * (1000.0 * x + 5000.0 * x * x / (2.0 * t))).sin()) as f32
        })
        .collect()
}

#[derive(Default)]
pub struct Kept {
    rate: f64,
    audio: Vec<f32>,
    stamps: Stamps,
}

fn listen(source: CaptureSource) -> Result<(CaptureHandle, Arc<Mutex<Kept>>), String> {
    let kept = Arc::new(Mutex::new(Kept::default()));
    let to = kept.clone();
    let handle = open_capture_stream(
        source,
        Box::new(move |f| {
            let ch = f.channels as usize;
            if let Ok(mut k) = to.lock() {
                k.rate = f.sample_rate as f64;
                k.stamps = Stamps::new(f.sample_rate);
            }
            Ok(Box::new(move |p: CapturePacket<'_>| {
                let Ok(mut k) = to.lock() else { return };
                let at = k.audio.len() + p.lost_frames as usize;
                k.audio.resize(at, 0.0);
                k.stamps.add(at as u64, p.qpc_100ns);
                match p.samples {
                    Some(x) => k.audio.extend(x.chunks_exact(ch).map(|f| f[0])),
                    None => k.audio.resize(at + p.frames, 0.0),
                }
            }) as CaptureSink)
        }),
    )
    .map_err(|e| format!("cannot open the input: {e}"))?;
    Ok((handle, kept))
}

/// The best match of the chirp in a stretch: its frame, and how far it stands out from the rest.
fn best(k: &Kept, sound: &[f32], from: f64, to: f64) -> Option<(usize, f64)> {
    let last = k.audio.len().checked_sub(sound.len())?;
    let (a, b) = (from.max(0.0) as usize, (to.max(0.0) as usize).min(last));
    let mut v: Vec<(usize, f64)> = (a..b)
        .map(|i| {
            let s: f64 = sound
                .iter()
                .zip(&k.audio[i..])
                .map(|(x, y)| (x * y) as f64)
                .sum();
            (i, s.abs())
        })
        .collect();
    let top = v.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))?;
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    Some((top.0, top.1 / v[v.len() / 2].1.max(1e-9)))
}

/// From each chirp in what the output played to the same chirp in the input, in seconds.
fn gaps(out: &Kept, mic: &Kept) -> Vec<f64> {
    let (a, b) = (chirp(out.rate), chirp(mic.rate));
    let mut found = Vec::new();
    let mut from = 0.0;
    while found.len() < CHIRPS {
        // the next loud place in the output, exact to a frame
        let Some(i) = out.audio[(from as usize).min(out.audio.len())..]
            .iter()
            .position(|x| x.abs() > 1e-3)
        else {
            break;
        };
        let near = from + i as f64;
        from = near + 0.5 * EVERY_SECS * out.rate;
        let hit = best(out, &a, near - 0.02 * out.rate, near + 0.02 * out.rate);
        let Some(t) = hit.and_then(|(k, _)| out.stamps.time_of(k as f64)) else {
            continue;
        };
        let Some(m) = mic.stamps.secs_into(t).map(|s| s * mic.rate) else {
            continue;
        };
        if let Some((k, clear)) = best(mic, &b, m - 0.03 * mic.rate, m + 0.17 * mic.rate) {
            if clear > 8.0 {
                found.push((k as f64 - m) / mic.rate);
            }
        }
    }
    found
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Measured {
    pub delay_ms: f64,
    /// How far the middle half of the chirps is spread.
    pub spread_ms: f64,
    pub heard: usize,
    #[serde(skip)]
    pub key: String,
    pub each_ms: Vec<f64>,
}

/// Play ten short chirps and hear them with the input: how long sound takes from the output into a recording.
pub fn measure(output: Option<String>, input: Option<String>) -> Result<Measured, String> {
    let (mut out, heard_out) = listen(CaptureSource::Loopback(output.clone()))?;
    let (mut mic, heard_mic) = listen(CaptureSource::Input(input))?;
    let key = Delays::key(&out.device_name, &mic.device_name);
    let rate = out.format.sample_rate;
    let layout = audio_types::ChannelLayout::from_channel_count(out.format.channels as usize)
        .ok_or("the output has a layout that cannot be measured")?;
    let ch = layout.channel_count();
    let sound = chirp(rate as f64);
    let every = (EVERY_SECS * rate as f64) as usize;
    let mut at = 0usize;
    let mut stream = open_stream(
        StreamOptions {
            device: output,
            layout,
            sample_rate: rate,
            allow_engine_convert: false,
            low_latency: false,
            exclusive: false,
            raw: false,
        },
        Box::new(move |o: &mut [f32]| {
            for f in o.chunks_exact_mut(ch) {
                let (k, i) = (at / every, at % every);
                f.fill(0.0);
                if (1..=CHIRPS).contains(&k) {
                    let v = sound.get(i).copied().unwrap_or(0.0) * 0.25;
                    f.iter_mut().take(2).for_each(|s| *s = v);
                }
                at += 1;
            }
        }),
    )
    .map_err(|e| format!("cannot play to the output: {e}"))?;
    std::thread::sleep(Duration::from_secs_f64(
        EVERY_SECS * (CHIRPS + 1) as f64 + 0.5,
    ));
    stream.stop();
    out.stop();
    mic.stop();
    let (Ok(o), Ok(m)) = (heard_out.lock(), heard_mic.lock()) else {
        return Err("the measurement was interrupted".into());
    };
    let mut v = gaps(&o, &m);
    let each_ms: Vec<f64> = v.iter().map(|x| x * 1e3).collect();
    let heard = v.len();
    let mid = median(&mut v).unwrap_or(0.0);
    let spread = if v.is_empty() {
        0.0
    } else {
        v[heard * 3 / 4] - v[heard / 4]
    };
    if heard < 6 || spread > 0.01 {
        return Err(
            "The chirps were not heard clearly. Turn the speakers up a little, or move the microphone closer, and measure again."
                .into(),
        );
    }
    Ok(Measured {
        delay_ms: mid * 1e3,
        spread_ms: spread * 1e3,
        heard,
        key,
        each_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, mut s: u32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                (s >> 8) as f32 / 16_777_216.0 - 0.5
            })
            .collect()
    }

    #[test]
    fn a_sound_is_found_where_it_is_and_a_steady_tone_is_not_guessed_at() {
        let x = noise(48_000, 1);
        let mut y: Vec<f32> = noise(63_360, 2).iter().map(|v| v * 0.3).collect();
        for (i, v) in x.iter().enumerate() {
            y[7_123 + i] -= v * 0.5; // quieter and upside down, with noise over it
        }
        assert_eq!(find(&x, &y), Some(7_123));
        // the musician hears themselves, four times as loud as the music
        let mut loud: Vec<f32> = noise(63_360, 4).iter().map(|v| v * 4.0).collect();
        for (i, v) in x.iter().enumerate() {
            loud[2_500 + i] += v;
        }
        assert_eq!(find(&x, &loud), Some(2_500));
        assert_eq!(find(&x, &noise(63_360, 3)), None, "it is not there");
        assert_eq!(find(&x, &vec![0.0; 63_360]), None, "silence");
        let tone: Vec<f32> = (0..63_360).map(|i| (i as f32 * 0.05).sin()).collect();
        assert_eq!(find(&tone[..48_000], &tone), None, "it fits everywhere");
    }

    #[test]
    fn a_take_is_placed_by_what_was_heard_with_the_scatter_of_the_stamps_taken_out() {
        let jitter = noise(4_000, 9);
        // a take that began at 100 s, its packets stamped up to 5 ms wrong
        let mut take = Stamps::new(48_000);
        for (k, j) in jitter.iter().enumerate().take(2_000) {
            let t = 100.0 + k as f64 * 0.01 + *j as f64 * 0.01;
            take.add(k as u64 * 480, (t * HNS) as u64);
        }
        // timeline second 30 was heard at 100.5
        let readings: Vec<Reading> = (0..10)
            .map(|k| Reading {
                timeline: 31.0 + k as f64,
                heard: 101.5 + k as f64,
            })
            .collect();
        let got = into_take(&readings, &take, 30.0, 0.026).unwrap();
        assert!((got - 0.526).abs() < 0.0008, "{got}");
        assert!((heard_at(&readings, 30.0).unwrap() - 100.5).abs() < 1e-6);
        assert!(slipped(&readings).is_none());
        let mut late = readings.clone();
        late[6..].iter_mut().for_each(|r| r.heard += 0.02);
        assert!((slipped(&late).unwrap() - 0.02).abs() < 1e-6);
        assert!(into_take(&[], &take, 30.0, 0.0).is_none());
    }

    #[test]
    fn what_was_played_is_found_after_a_break() {
        let x = noise(48_000, 5);
        let mut p = Played::new(48_000);
        let push = |p: &mut Played, from: f64, v: &[f32]| {
            for (k, c) in v.chunks(480).enumerate() {
                let qpc = ((from + k as f64 * 0.01) * HNS) as u64;
                p.add(
                    &Packet {
                        frames: c.len(),
                        qpc,
                    },
                    c,
                );
            }
        };
        push(&mut p, 50.0, &noise(48_000, 6));
        let mut y = vec![0.0; 80_000];
        y[3_000..51_000].copy_from_slice(&x);
        push(&mut p, 51.02, &y); // 20 ms were lost
        let heard = p.heard(&x, 51.05).unwrap();
        assert!((heard - (51.02 + 3_000.0 / 48_000.0)).abs() < 1e-4);
    }

    #[test]
    fn the_way_into_the_input_is_measured() {
        let sound = chirp(48_000.0);
        let (mut out, mut mic) = (vec![0.0f32; 260_000], noise(260_000, 8));
        mic.iter_mut().for_each(|v| *v *= 0.02);
        for k in 1..=CHIRPS {
            for (i, s) in sound.iter().enumerate() {
                out[k * 19_200 + i] = s * 0.25;
                mic[k * 19_200 + 1_250 - 480 + i] += s * 0.05;
            }
        }
        let kept = |audio: Vec<f32>, began: f64| {
            let mut stamps = Stamps::new(48_000);
            for f in (0..audio.len()).step_by(480) {
                stamps.add(f as u64, ((began + f as f64 / 48_000.0) * HNS) as u64);
            }
            Kept {
                rate: 48_000.0,
                audio,
                stamps,
            }
        };
        let g = gaps(&kept(out, 10.0), &kept(mic, 10.01));
        assert_eq!(g.len(), CHIRPS);
        assert!(
            g.iter().all(|x| (x - 1_250.0 / 48_000.0).abs() < 1e-4),
            "{g:?}"
        );
    }

    /// Plays ten moderate chirps and records them: `VYOM_DEVICE=Realtek VYOM_RECORD_INPUT=Realtek cargo test --release
    /// -p vyomdhvani-app the_real_delay -- --ignored --nocapture`. Nothing recorded is kept.
    #[test]
    #[ignore = "plays chirps out loud and opens the microphone"]
    fn the_real_delay_from_the_speakers_into_the_microphone() {
        let m = measure(
            std::env::var("VYOM_DEVICE").ok(),
            std::env::var("VYOM_RECORD_INPUT").ok(),
        )
        .unwrap();
        println!("{m:?}");
    }
}
