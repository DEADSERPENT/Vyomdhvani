//! Where a take belongs on the timeline.
//!
//! A musician plays to what they hear, so a take is lined up with what the output played. The device clock leaves out what the
//! driver adds after it, and that changes from run to run. So while recording, what the engine sends out is found again in what
//! the output plays. Windows sometimes stops for a moment and the playback goes on later than before: each stretch between two such
//! slips has a place of its own. What is left is the way from the output through the air into the input: `measure` finds it once for an output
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
/// Still looked for this late when it was not found by then: the output had stopped for a while.
const VERY_LATE_SECS: f64 = 1.0;
/// Steps in which the place of a slip is found.
const STEP: usize = 240;
/// Sound that is not found is gathered for this long before it is given up.
const PATIENCE_SECS: f64 = 10.0;

fn median(v: &mut [f64]) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied()
}

/// The time stamps of the packets of a stream: when each frame was, with the scatter of single stamps taken out.
#[derive(Default, Clone)]
pub struct Stamps {
    rate: f64,
    /// For each packet, its time and the time frame 0 would have had going by it.
    pub(crate) seen: Vec<(f64, f64)>,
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

/// How alike `short` and `long` are with `short` begun at each frame of `long`, from 0 to 1. Empty when there is nothing to compare.
fn alike(short: &[f32], long: &[f32]) -> Vec<f64> {
    if short.len() < 64 || long.len() <= short.len() {
        return Vec::new();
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
        return Vec::new();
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
    (0..=long.len() - short.len())
        .map(|k| {
            let ey = sums[k + short.len()] - sums[k];
            yr[k].abs() / n as f64 / (ex * ey.max(ex * 1e-9)).sqrt()
        })
        .collect()
}

/// A chance match is about 0.02; the musician hearing themselves lowers a true one, down to 0.2 when they are much louder.
const TRUE: f64 = 0.12;

/// Every place where `short` fits about as well as in the best one: music that repeats has several.
fn places_it_fits(short: &[f32], long: &[f32]) -> Vec<usize> {
    let mut alike = alike(short, long);
    let best = alike.iter().copied().fold(0.0, f64::max);
    let mut out = Vec::new();
    while best > TRUE && out.len() < 6 {
        let top = alike.iter().copied().enumerate();
        let Some((at, v)) = top.max_by(|a, b| a.1.total_cmp(&b.1)) else {
            break;
        };
        if v < best * 0.5 {
            break;
        }
        out.push(at);
        let end = (at + 97).min(alike.len());
        alike[at.saturating_sub(96)..end].fill(0.0);
    }
    out
}

/// How many frames into `long` the sound of `short` begins. None when it is not there, or when it fits in more than one place.
pub(crate) fn find(short: &[f32], long: &[f32]) -> Option<usize> {
    let alike = alike(short, long);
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
    (best > TRUE && elsewhere < best * 0.75).then_some(at)
}

/// A moment of the timeline, in seconds, and when it was heard.
#[derive(Clone, Copy, Debug)]
pub struct Reading {
    pub timeline: f64,
    pub heard: f64,
    /// Counts the slips of the playback before it. The first reading of a run is where the run begins.
    pub run: u32,
}

struct Packet {
    /// Frames the device lost before it.
    lost: usize,
    frames: usize,
    qpc: u64,
}

/// What the output is playing, as one run of mono frames with silence where some were lost. The old end is let go.
struct Played {
    rate: u32,
    audio: Vec<f32>,
    /// The frame that `audio` begins with.
    first: usize,
    stamps: Stamps,
    /// Packets in a row that came much later than their place says.
    behind: u32,
}

impl Played {
    fn new(rate: u32) -> Self {
        Self {
            rate,
            audio: Vec::new(),
            first: 0,
            stamps: Stamps::new(rate),
            behind: 0,
        }
    }

    fn end(&self) -> usize {
        self.first + self.audio.len()
    }

    fn add(&mut self, p: &Packet, samples: &[f32]) {
        self.audio.resize(self.audio.len() + p.lost, 0.0);
        let t = p.qpc as f64 / HNS;
        // one packet can be stamped late when the computer stalls; a row of them means sound was lost that nobody counted
        let late = self
            .stamps
            .time_of(self.end() as f64)
            .map_or(0.0, |e| t - e);
        self.behind = if late > 0.003 { self.behind + 1 } else { 0 };
        if self.behind >= 20 {
            let lost = (late * self.rate as f64) as usize;
            let lost = lost.min(self.rate as usize * 60);
            self.audio.resize(self.audio.len() + lost, 0.0);
            self.stamps = Stamps::new(self.rate);
            self.behind = 0;
        }
        self.stamps.add(self.end() as u64, p.qpc);
        self.audio.extend_from_slice(samples);
        let keep = self.rate as usize * 20;
        if self.audio.len() > keep * 2 {
            let old = self.audio.len() - keep;
            self.audio.drain(..old);
            self.first += old;
        }
    }

    fn ends(&self) -> f64 {
        self.stamps.time_of(self.end() as f64).unwrap_or(f64::MIN)
    }

    fn at(&self, frame: i64) -> f32 {
        usize::try_from(frame)
            .ok()
            .and_then(|f| self.audio.get(f.checked_sub(self.first)?))
            .copied()
            .unwrap_or(0.0)
    }

    /// What was played when the sound of `x`, made at `made`, can have been, and the frame that it begins with.
    fn around(&self, x: &[f32], made: f64, late: f64) -> Option<(usize, &[f32])> {
        let into = |t: f64| {
            let f = self.stamps.secs_into(t)? * self.rate as f64;
            Some((f.max(0.0) as usize).saturating_sub(self.first))
        };
        let from = into(made - EARLY_SECS)?;
        let to = (into(made + late)? + x.len()).min(self.audio.len());
        Some((self.first + from, self.audio.get(from..to)?))
    }

    /// The frame with which the sound of `x`, made at `made`, was played.
    fn find(&self, x: &[f32], made: f64, late: f64) -> Option<usize> {
        let (from, heard) = self.around(x, made, late)?;
        Some(from + find(x, heard)?)
    }
}

/// What the engine sent out and has not been found yet, by its position in the source, and when it was made.
#[derive(Default)]
struct Sent {
    from: u64,
    audio: Vec<f32>,
    made: Vec<(u64, u64)>,
}

impl Sent {
    fn end(&self) -> u64 {
        self.from + self.audio.len() as u64
    }

    /// False when it does not go on from what is there and everything begins again.
    fn add(&mut self, position: u64, made: u64, x: &[f32], most_missing: u64) -> bool {
        let missing = position.checked_sub(self.end());
        let goes_on = !self.audio.is_empty() && missing.is_some_and(|m| m <= most_missing);
        if goes_on {
            self.audio.resize((position - self.from) as usize, 0.0);
        } else {
            *self = Self {
                from: position,
                ..Self::default()
            };
        }
        self.made.push((position, made));
        self.audio.extend_from_slice(x);
        goes_on
    }

    fn made_at(&self, position: u64) -> f64 {
        let i = self.made.partition_point(|m| m.0 <= position);
        self.made
            .get(i.saturating_sub(1))
            .map_or(0.0, |m| m.1 as f64 / HNS)
    }

    fn part(&self, from: u64, len: usize) -> &[f32] {
        let a = (from.saturating_sub(self.from) as usize).min(self.audio.len());
        &self.audio[a..(a + len).min(self.audio.len())]
    }

    fn forget_before(&mut self, position: u64) {
        let n = (position.saturating_sub(self.from) as usize).min(self.audio.len());
        self.audio.drain(..n);
        self.from += n as u64;
        let old = self.made.partition_point(|m| m.0 <= self.from);
        self.made.drain(..old.saturating_sub(1));
    }
}

/// What a slip costs: as much as 60 ms that do not fit at all.
const SLIP: f64 = 12.0;
/// How alike two sounds are is judged over this many steps on either side.
const AROUND: usize = 4;

/// The cheapest way through: for each step, what each shift is off by; `order` is the order in which the shifts can follow each other.
/// Gives what it costs, and each shift it takes with the step that it begins at.
fn through(off: &[Vec<f64>], order: &[usize], start: Option<usize>) -> (f64, Vec<(usize, usize)>) {
    let mut cost = vec![0.0; order.len()];
    if let Some(s) = start {
        (0..order.len()).for_each(|c| cost[c] = if c == s { 0.0 } else { SLIP });
    }
    let mut came: Vec<Vec<usize>> = Vec::with_capacity(off.len());
    for off in off {
        let mut from: Vec<usize> = (0..order.len()).collect();
        // the cheapest of those before it
        let (mut best, mut before) = (0, f64::MAX);
        for &c in order {
            let stay = cost[c];
            if before + SLIP < stay {
                from[c] = best;
            }
            cost[c] = stay.min(before + SLIP) + off[c];
            if stay < before {
                (best, before) = (c, stay);
            }
        }
        came.push(from);
    }
    let mut at = (0..cost.len())
        .min_by(|&a, &b| cost[a].total_cmp(&cost[b]))
        .unwrap_or(0);
    let all = cost[at];
    let mut path = vec![(0, at)];
    for k in (1..came.len()).rev() {
        if came[k][at] != at {
            path[0].0 = k;
            at = came[k][at];
            path.insert(0, (0, at));
        }
    }
    (all, path)
}

/// Follows the sound from the engine to the output. A shift is how many frames later a position is played than its own number, and
/// it changes only when the playback slips.
struct Tracker {
    rate: f64,
    latency: f64,
    sent: Sent,
    played: Played,
    /// The next position to look up.
    next: u64,
    shift: Option<i64>,
    /// Something since the last place that was found was not found.
    unsure: bool,
    run: u32,
    begun: bool,
}

impl Tracker {
    fn new(rate: u32, latency_frames: usize) -> Self {
        Self {
            rate: rate as f64,
            latency: latency_frames as f64,
            sent: Sent::default(),
            played: Played::new(rate),
            next: 0,
            shift: None,
            unsure: false,
            run: 0,
            begun: false,
        }
    }

    fn sent(&mut self, position: u64, made: u64, x: &[f32]) {
        if !self.sent.add(position, made, x, self.rate as u64) {
            self.next = position;
            self.unsure = false;
        }
    }

    fn read(&self, position: u64, shift: i64) -> Option<Reading> {
        Some(Reading {
            timeline: (position as f64 - self.latency) / self.rate,
            heard: self
                .played
                .stamps
                .time_of((position as i64 + shift) as f64)?,
            run: self.run,
        })
    }

    /// Look up everything that can be by now. With `last` nothing more will come.
    fn look(&mut self, last: bool, out: &mut Vec<Reading>) {
        let window = self.rate as usize;
        loop {
            let len = (self.sent.end().saturating_sub(self.next) as usize).min(window);
            if len < window && !(last && len >= window / 5) {
                break;
            }
            let (from, made) = (self.next, self.sent.made_at(self.next));
            let all = made + VERY_LATE_SECS + len as f64 / self.rate;
            if !last && self.played.ends() < all {
                break;
            }
            let x = self.sent.part(from, len);
            let found = self
                .played
                .find(x, made, LATE_SECS)
                .or_else(|| self.played.find(x, made, VERY_LATE_SECS))
                .map(|f| f as i64 - from as i64);
            self.next = from + len as u64;
            match found {
                // the same as before: nothing that was missed in between was a slip
                Some(s) if self.shift == Some(s) => {
                    self.unsure = false;
                    out.extend(self.read(from, s));
                    self.sent.forget_before(from);
                }
                Some(s) => {
                    let since = self.trace(Some(s), out);
                    self.unsure = false;
                    self.sent.forget_before(since.max(from));
                }
                None => {
                    self.unsure = true;
                    let waited = (self.next - self.sent.from) as f64 / self.rate;
                    if last && self.next + window as u64 / 5 > self.sent.end()
                        || waited > PATIENCE_SECS
                    {
                        let since = self.trace(None, out);
                        self.sent.forget_before(since.max(from));
                    }
                }
            }
        }
    }

    /// Find where the playback slipped in what was sent and not let go of yet. Returns the position the last shift holds from.
    fn trace(&mut self, latest: Option<i64>, out: &mut Vec<Reading>) -> u64 {
        let mut shifts: Vec<i64> = self.shift.into_iter().chain(latest).collect();
        let (short, from) = (self.rate as usize / 5, self.sent.from);
        let total = (self.next - from) as usize;
        for k in (0..total.saturating_sub(short)).step_by(short / 2) {
            let p = from + k as u64;
            let (x, made) = (self.sent.part(p, short), self.sent.made_at(p));
            if let Some((at, heard)) = self.played.around(x, made, VERY_LATE_SECS) {
                let fits = places_it_fits(x, heard).into_iter();
                shifts.extend(fits.map(|f| (at + f) as i64 - p as i64));
            }
        }
        shifts.sort_unstable();
        shifts.dedup_by(|a, b| *a - *b <= 2 && Some(*b) != self.shift && Some(*a) != self.shift);
        shifts.dedup();
        if shifts.is_empty() {
            return from;
        }
        let x = self.sent.part(from, total);
        let mut edges = vec![0.0f32; x.len()];
        for i in 1..x.len() {
            edges[i] = x[i] - x[i - 1];
        }
        let x = edges.as_slice();
        // the differences, as `find` compares: low notes look alike over many milliseconds
        let y = |i: usize, s: i64| {
            let f = (from + i as u64) as i64 + s;
            (self.played.at(f) - self.played.at(f - 1)) as f64
        };
        // How unlike what was sent each shift is, step by step, whatever the level: a sound card may even it out as it plays. What is
        // quiet says little.
        let steps = total.div_ceil(STEP);
        let quiet = 1e-30
            + 0.01 * STEP as f64 * x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>()
                / x.len().max(1) as f64;
        let mut off = vec![vec![0.0; shifts.len()]; steps];
        for (c, &s) in shifts.iter().enumerate() {
            let sums: Vec<[f64; 3]> = x
                .chunks(STEP)
                .enumerate()
                .map(|(k, block)| {
                    block.iter().enumerate().fold([0.0; 3], |a, (i, &v)| {
                        let (v, w) = (v as f64, y(k * STEP + i, s));
                        [a[0] + v * w, a[1] + v * v, a[2] + w * w]
                    })
                })
                .collect();
            for (k, off) in off.iter_mut().enumerate() {
                let near = &sums[k.saturating_sub(AROUND)..(k + AROUND + 1).min(steps)];
                let t = near
                    .iter()
                    .fold([0.0; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]]);
                let fits = t[0].abs() / (t[1] * t[2] + 1e-30).sqrt();
                off[c] = (1.0 - fits) * (sums[k][1] / quiet).min(1.0);
            }
        }
        // A stalled playback goes on later. Music that repeats fits in other places nearly as well, and would be taken for a slip and
        // back if the way could go to and fro. It goes earlier only when that clearly fits better.
        let up: Vec<usize> = (0..shifts.len()).collect();
        let down: Vec<usize> = up.iter().rev().copied().collect();
        let start = self.shift.and_then(|k| shifts.iter().position(|s| *s == k));
        let (later, path) = through(&off, &up, start);
        let (earlier, other) = through(&off, &down, start);
        let path = if earlier + SLIP < later { other } else { path };
        let since = from + (path[path.len() - 1].0 * STEP) as u64;
        for (k, c) in path {
            let s = shifts[c];
            if self.begun && self.shift != Some(s) {
                self.run += 1;
            }
            self.begun = true;
            self.shift = Some(s);
            out.extend(self.read(from + (k * STEP) as u64, s));
        }
        since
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
                let mut lost = 0;
                Ok(Box::new(move |p: CapturePacket<'_>| {
                    keep(&mut samples, &mut packets, &mut lost, ch, &p)
                }) as CaptureSink)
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

/// Runs on the capture thread: no locking, no allocation. A packet there is no room for counts as lost.
fn keep(
    samples: &mut Producer<f32>,
    packets: &mut Producer<Packet>,
    lost: &mut usize,
    ch: usize,
    p: &CapturePacket<'_>,
) {
    *lost += p.lost_frames as usize;
    if packets.slots() == 0 {
        *lost += p.frames;
        return;
    }
    let Ok(room) = samples.write_chunk_uninit(p.frames) else {
        *lost += p.frames;
        return;
    };
    let g = 1.0 / ch as f32;
    match p.samples {
        Some(x) => room.fill_from_iter(x.chunks_exact(ch).map(|f| f.iter().sum::<f32>() * g)),
        None => room.fill_from_iter(std::iter::repeat_n(0.0, p.frames)),
    };
    let _ = packets.push(Packet {
        lost: std::mem::take(lost),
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
    let mut tracker = Tracker::new(tap.rate, tap.latency_frames);
    let mut mono = Vec::new();
    let mut readings = Vec::new();
    loop {
        let last = stop.load(Ordering::Acquire);
        while let Ok(p) = packets.pop() {
            mono.resize(p.frames, 0.0);
            let _ = samples.pop_partial_slice(&mut mono);
            tracker.played.add(&p, &mono);
        }
        tap.read(|b, x| tracker.sent(b.position, b.qpc_100ns, x));
        tracker.look(last, &mut readings);
        if let Ok(mut f) = found.lock() {
            f.append(&mut readings);
        }
        if last {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A stretch of a take, in seconds: from this moment of the timeline on, the take is used from this far into it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub timeline: f64,
    pub into: f64,
}

fn runs(readings: &[Reading]) -> impl Iterator<Item = &[Reading]> {
    readings.chunk_by(|a, b| a.run == b.run)
}

/// Where each stretch of a take belongs that was started to be heard at `at` seconds of the timeline, counting `delay` from the
/// output into the input. There is more than one when the playback slipped. None when nothing was heard.
pub fn places(readings: &[Reading], take: &Stamps, at: f64, delay: f64) -> Vec<Place> {
    let mut out: Vec<Place> = Vec::new();
    for run in runs(readings) {
        let mut v: Vec<f64> = run
            .iter()
            .filter_map(|r| Some(take.secs_into(r.heard)? - (r.timeline - at) + delay))
            .collect();
        let Some(into) = median(&mut v) else { continue };
        let timeline = if out.is_empty() {
            at
        } else {
            run[0].timeline.max(at)
        };
        let p = Place {
            timeline,
            into: into + timeline - at,
        };
        match out.last_mut() {
            // it slipped before the start
            Some(l) if timeline <= l.timeline => *l = p,
            Some(l) if ((p.into - p.timeline) - (l.into - l.timeline)).abs() < 0.001 => {}
            _ => out.push(p),
        }
    }
    out
}

/// When `at` seconds of the timeline were heard, by the first stretch of playback.
pub fn heard_at(readings: &[Reading], at: f64) -> Option<f64> {
    median(
        &mut runs(readings)
            .next()?
            .iter()
            .map(|r| r.heard - (r.timeline - at))
            .collect::<Vec<_>>(),
    )
}

/// Where the playback slipped enough to be heard, and by how much, in seconds.
pub fn slips(readings: &[Reading]) -> Vec<(f64, f64)> {
    let late = |r: &Reading| r.heard - r.timeline;
    readings
        .windows(2)
        .filter(|w| w[0].run != w[1].run)
        .map(|w| (w[1].timeline, late(&w[1]) - late(&w[0])))
        .filter(|s| s.1.abs() > 0.005)
        .collect()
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
                run: 0,
            })
            .collect();
        let got = places(&readings, &take, 30.0, 0.026);
        assert_eq!(got.len(), 1);
        assert!((got[0].into - 0.526).abs() < 0.0008, "{got:?}");
        assert!((heard_at(&readings, 30.0).unwrap() - 100.5).abs() < 1e-6);
        assert!(slips(&readings).is_empty());
        // the playback stopped for 80 ms at second 36: what was played before and after it each keeps its place
        let mut late = readings.clone();
        late[5..].iter_mut().for_each(|r| {
            r.heard += 0.08;
            r.run = 1;
        });
        let got = places(&late, &take, 30.0, 0.026);
        assert!((got[0].into - 0.526).abs() < 0.0008, "{got:?}");
        assert_eq!((got[0].timeline, got[1].timeline), (30.0, 36.0));
        assert!((got[1].into - 6.606).abs() < 0.0008, "{got:?}");
        let s = slips(&late);
        assert!(
            s.len() == 1 && s[0].0 == 36.0 && (s[0].1 - 0.08).abs() < 1e-6,
            "{s:?}"
        );
        assert!((heard_at(&late, 30.0).unwrap() - 100.5).abs() < 1e-6);
        assert!(places(&[], &take, 30.0, 0.0).is_empty());
    }

    /// The engine sends `music`, and the output plays it 50 ms later and, from each of `slips` on, later by that many frames more.
    /// `lost` frames of what was played are missing where the slip is, as the device counts them.
    fn tracked(music: &[f32], slips: &[(usize, usize)], counted: bool) -> Vec<Reading> {
        let mut heard = vec![0.0f32; 2_400];
        let mut from = 0;
        let mut gaps = Vec::new();
        for &(at, by) in slips {
            heard.extend(&music[from..at]);
            gaps.push((heard.len(), by));
            heard.resize(heard.len() + by, 0.0);
            from = at;
        }
        heard.extend(&music[from..]);
        let hum = noise(heard.len(), 77);
        for (v, h) in heard.iter_mut().zip(&hum) {
            *v = *v * 0.3 + h * 0.01;
        }
        let (mut t, mut out) = (Tracker::new(48_000, 100), Vec::new());
        let (mut k, mut lost) = (0, 0);
        while k < heard.len() {
            let n = 480.min(heard.len() - k);
            if k < music.len() {
                let m = &music[k..(k + 480).min(music.len())];
                t.sent(
                    9_600 + k as u64,
                    ((20.0 + k as f64 / 48_000.0) * HNS) as u64,
                    m,
                );
            }
            let gone = counted && gaps.iter().any(|g| k >= g.0 && k + n <= g.0 + g.1);
            if gone {
                lost += n;
            } else {
                let qpc = ((20.0 + k as f64 / 48_000.0) * HNS) as u64;
                let p = Packet {
                    lost: std::mem::take(&mut lost),
                    frames: n,
                    qpc,
                };
                t.played.add(&p, &heard[k..k + n]);
            }
            k += n;
            if k % 4_800 == 0 {
                t.look(false, &mut out);
            }
        }
        t.look(true, &mut out);
        out
    }

    #[test]
    fn every_slip_of_the_playback_is_found_where_it_is() {
        // louder and quieter, with a second of silence in it
        let mut music = noise(48_000 * 14, 5);
        for (i, v) in music.iter_mut().enumerate() {
            *v *= 0.2 + 0.8 * (i as f32 / 9_000.0).sin().abs();
        }
        music[100_000..140_000].fill(0.0);
        let even = tracked(&music, &[], false);
        assert!(
            even.len() >= 12 && even.iter().all(|r| r.run == 0),
            "{even:?}"
        );
        for counted in [false, true] {
            // one on its own, two in one second, one in the last second
            let at = [
                (215_000, 3_840),
                (400_000, 4_320),
                (420_000, 8_160),
                (650_000, 4_800),
            ];
            let got = tracked(&music, &at, counted);
            let found = slips(&got);
            assert_eq!(found.len(), at.len(), "{found:?}");
            for ((t, by), (a, frames)) in found.iter().zip(at) {
                let want = (9_600 + a - 100) as f64 / 48_000.0;
                assert!((t - want).abs() < 0.011, "at {t}, not {want}");
                assert!((by - frames as f64 / 48_000.0).abs() < 1e-4, "{by}");
            }
        }
        // before anything was found
        let early = tracked(&music, &[(20_000, 4_000)], true);
        let found = slips(&early);
        assert!(
            found.len() == 1 && (found[0].0 - 29_500.0 / 48_000.0).abs() < 0.011,
            "{found:?}"
        );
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

    /// A beat that comes round every 250 ms, through a sound card that evens the level out, on a computer that stops four times.
    #[test]
    fn music_that_repeats_is_followed_through_every_slip_and_never_back() {
        let (beat, own) = (noise(12_000, 5), noise(300_000, 6));
        let x: Vec<f32> = (0..300_000)
            .map(|i| 0.01 * (beat[i % 12_000] + 0.6 * own[i]))
            .collect();
        let slips = [
            (24_000, 3_840),
            (40_000, 3_840),
            (66_000, 4_320),
            (190_000, 4_300),
        ];
        let mut heard = vec![0.0f32; 6_000];
        let mut next = 0;
        for (at, by) in slips {
            heard.extend(&x[next..at]);
            heard.extend(vec![0.0; by]);
            next = at;
        }
        heard.extend(&x[next..]);
        for (i, v) in heard.iter_mut().enumerate() {
            *v *= 20.0 + 15.0 * (i as f32 * 4e-5).sin();
        }
        let hns = |f: usize| ((100.0 + f as f64 / 48_000.0) * HNS) as u64;
        let (mut t, mut out) = (Tracker::new(48_000, 0), Vec::new());
        for (k, played) in heard.chunks_exact(480).enumerate() {
            let at = k * 480;
            let packet = Packet {
                lost: 0,
                frames: 480,
                qpc: hns(at),
            };
            t.played.add(&packet, played);
            if let Some(made) = x.get(at..at + 480) {
                t.sent(at as u64, hns(at), made);
            }
            t.look(false, &mut out);
        }
        let late = |r: &Reading| ((r.heard - 100.0 - r.timeline) * 48_000.0).round() as i64;
        let runs: Vec<&Reading> = out.chunk_by(|a, b| a.run == b.run).map(|r| &r[0]).collect();
        assert_eq!(runs.len(), 5, "{out:?}");
        let mut by = 6_000;
        for (r, (at, more)) in runs[1..].iter().zip(slips) {
            by += more as i64;
            assert!((late(r) - by).abs() <= 2, "{out:?}");
            assert!((r.timeline - at as f64 / 48_000.0).abs() < 0.03, "{out:?}");
        }
    }
}
