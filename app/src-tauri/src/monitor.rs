//! Input monitoring: what comes into an armed track's input is heard straight away (F07-004, REC-03).
//!
//! The input goes to an output stream of its own, not through the timeline, whose buffers are long. The input and the output
//! run on clocks of their own, so what waits between them is kept at a steady, short length by reading it very slightly faster or
//! slower. While recording, the recorder has the input and passes on what it gets.

use crate::state::AppState;
use audio_output_wasapi::{
    open_capture_stream, open_stream, CaptureHandle, CapturePacket, CaptureSink, CaptureSource,
    StreamHandle, StreamOptions,
};
use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::State;

const RATE: u32 = 48_000;
/// Kept waiting beyond what the packets need, against late wake-ups.
const MARGIN_SECS: f32 = 0.001;
/// Packets are never expected to be further apart than this.
const LONGEST_BURST_SECS: f32 = 0.06;
/// Louder than this for a second is a microphone hearing itself, not a performance.
const HOWL_RMS: f32 = 0.5;

/// A track whose input is heard.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Ear {
    pub track: String,
    pub input: Option<String>,
    #[serde(default)]
    pub first: u16,
    /// 0 means the first two, or one for a mono input.
    #[serde(default)]
    pub channels: u16,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub mute: bool,
}

impl Ear {
    /// Constant power, the centre untouched: the law of the mixer.
    fn gains(&self) -> [f32; 2] {
        if self.mute || !self.gain_db.is_finite() || !self.pan.is_finite() {
            return [0.0; 2];
        }
        let g = 10f32.powf(self.gain_db.min(12.0) / 20.0) * std::f32::consts::SQRT_2;
        let a = (self.pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
        [g * a.cos(), g * a.sin()]
    }

    fn same_source(&self, o: &Ear) -> bool {
        (&self.track, &self.input, self.first, self.channels)
            == (&o.track, &o.input, o.first, o.channels)
    }
}

#[derive(Default)]
struct Link {
    rate: AtomicU32,
    /// The most frames that arrive at one go.
    burst: AtomicU32,
    gain: [AtomicU32; 2],
    /// Frames waiting, smoothed, as f32 bits.
    waiting: AtomicU32,
}

/// The end an input is put into. Used on a capture thread: it neither locks nor allocates.
pub struct Mouth {
    ring: Producer<f32>,
    link: Arc<Link>,
    last: Option<Instant>,
    run: u32,
    pushes: u32,
}

impl Mouth {
    pub fn set_rate(&self, rate: u32) {
        self.link.rate.store(rate, Ordering::Release);
    }

    /// Frames of `channels` interleaved channels. One channel is heard on both sides; past two, the first two are heard.
    pub fn push(&mut self, samples: &[f32], channels: usize) {
        let frames = samples.len() / channels;
        self.arrived(frames);
        if let Ok(room) = self.ring.write_chunk_uninit(frames * 2) {
            room.fill_from_iter(
                samples
                    .chunks_exact(channels)
                    .flat_map(|f| [f[0], f[1.min(channels - 1)]]),
            );
        }
    }

    pub fn push_silence(&mut self, frames: usize) {
        self.arrived(frames);
        if let Ok(room) = self.ring.write_chunk_uninit(frames * 2) {
            room.fill_from_iter(std::iter::repeat_n(0.0, frames * 2));
        }
    }

    /// Packets that come together count as one.
    fn arrived(&mut self, frames: usize) {
        let now = Instant::now();
        let together = self
            .last
            .is_some_and(|l| now.duration_since(l) < Duration::from_millis(1));
        self.last = Some(now);
        self.run = if together { self.run } else { 0 } + frames as u32;
        self.pushes = self.pushes.saturating_add(1);
        // the first ones say nothing: a device hands over what it gathered while it was opened
        if self.pushes > 20 {
            self.link.burst.fetch_max(self.run, Ordering::Relaxed);
        }
    }
}

/// The end the output reads.
struct Reader {
    ring: Consumer<f32>,
    link: Arc<Link>,
    /// The last four frames, and how far between the middle two the next output frame is.
    hist: [[f32; 2]; 4],
    pos: f64,
    average: f32,
    running: bool,
    gain: [f32; 2],
    /// Seconds more to keep waiting, learned from having run out.
    extra: f32,
}

fn link(ear: &Ear) -> (Mouth, Reader) {
    let (tx, rx) = RingBuffer::new(RATE as usize * 4 * 2);
    let link = Arc::new(Link::default());
    set_gain(&link, ear);
    let mouth = Mouth {
        ring: tx,
        link: link.clone(),
        last: None,
        run: 0,
        pushes: 0,
    };
    let reader = Reader {
        ring: rx,
        link,
        hist: [[0.0; 2]; 4],
        pos: 0.0,
        average: 0.0,
        running: false,
        gain: [0.0; 2],
        extra: 0.0,
    };
    (mouth, reader)
}

fn set_gain(link: &Link, ear: &Ear) {
    for (to, g) in link.gain.iter().zip(ear.gains()) {
        to.store(g.to_bits(), Ordering::Relaxed);
    }
}

impl Reader {
    /// Add this input to `out` (stereo). Real-time safe.
    fn mix(&mut self, out: &mut [f32], out_rate: u32) {
        let rate = self.link.rate.load(Ordering::Acquire);
        if rate == 0 {
            return;
        }
        let frames = out.len() / 2;
        let step = rate as f64 / out_rate as f64;
        let needed = frames as f32 * step as f32;
        let burst = self.link.burst.load(Ordering::Relaxed) as f32;
        let burst = burst
            .max(0.01 * rate as f32)
            .min(LONGEST_BURST_SECS * rate as f32);
        // Two clocks that nearly agree keep step for a long time, and then a whole packet comes one read later: that much has to
        // be there beyond what a read takes.
        let goal = needed + burst + (MARGIN_SECS + self.extra) * rate as f32;
        let mut fill = (self.ring.slots() / 2) as f32;
        // a stall left too much waiting, or it is only beginning: go on from what is new
        let begins = !self.running && fill > goal;
        if begins || fill > goal + burst + 0.03 * rate as f32 {
            let drop = (fill - goal) as usize * 2;
            if let Ok(c) = self.ring.read_chunk(drop) {
                c.commit_all();
            }
            fill = goal;
            self.average = goal;
        }
        if !self.running {
            if fill < goal {
                return;
            }
            self.running = true;
            self.average = goal;
            self.gain = [0.0; 2];
        }
        self.average += (fill - self.average) * 0.01;
        self.link
            .waiting
            .store(self.average.to_bits(), Ordering::Relaxed);
        let lean = ((self.average - goal) / rate as f32 / 8.0).clamp(-0.004, 0.004);
        let step = step * (1.0 + lean as f64);
        let take = (self.pos + step * frames as f64) as usize;
        let Ok(chunk) = self.ring.read_chunk(take * 2) else {
            self.running = false;
            self.extra = (self.extra + 0.003).min(0.02);
            return;
        };
        let (a, b) = chunk.as_slices();
        let mut next = a.iter().chain(b).copied();
        let want = [0, 1].map(|c| f32::from_bits(self.link.gain[c].load(Ordering::Relaxed)));
        let glide = 1.0 / (0.01 * out_rate as f32);
        let (start, mut read) = (self.pos, 0usize);
        for (k, o) in out.chunks_exact_mut(2).enumerate() {
            let h = &self.hist;
            let t = self.pos as f32;
            for c in 0..2 {
                let (y0, y1, y2, y3) = (h[0][c], h[1][c], h[2][c], h[3][c]);
                let c1 = 0.5 * (y2 - y0);
                let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
                let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
                self.gain[c] += (want[c] - self.gain[c]).clamp(-glide, glide);
                o[c] += (((c3 * t + c2) * t + c1) * t + y1) * self.gain[c];
            }
            // worked out from the start of the block each time, so it adds up to exactly the frames that were taken
            let at = start + step * (k + 1) as f64;
            while read < at as usize {
                let (l, r) = (next.next().unwrap_or(0.0), next.next().unwrap_or(0.0));
                self.hist = [self.hist[1], self.hist[2], self.hist[3], [l, r]];
                read += 1;
            }
            self.pos = at - read as f64;
        }
        chunk.commit_all();
    }
}

/// Stops the output when it howls.
struct Guard {
    energy: f32,
    cut: Arc<AtomicBool>,
}

impl Guard {
    fn pass(&mut self, out: &mut [f32], rate: u32) {
        if self.cut.load(Ordering::Relaxed) {
            out.fill(0.0);
            return;
        }
        let keep = 1.0 / rate as f32;
        for f in out.chunks_exact_mut(2) {
            let e = f[0].abs().max(f[1].abs()).min(1.0);
            self.energy += (e * e - self.energy) * keep;
            f.iter_mut().for_each(|s| *s = s.clamp(-1.0, 1.0));
        }
        // a second of averaging: it reaches 63 % of a steady level by then
        if self.energy > HOWL_RMS * HOWL_RMS * 0.63 {
            self.cut.store(true, Ordering::Relaxed);
        }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MonitorStatus {
    /// From the input arriving to the output playing it.
    pub latency_ms: f64,
    /// It was howling and was stopped.
    pub cut: bool,
    /// The output or an input has gone, or the output in use is another one now.
    pub stale: bool,
    pub error: Option<String>,
}

/// The tracks that hear one input.
type Group = (Option<String>, Vec<(Ear, Mouth)>);

pub struct Monitor {
    ears: Vec<Ear>,
    device: Option<String>,
    links: Vec<Arc<Link>>,
    stream: StreamHandle,
    captures: Vec<CaptureHandle>,
    cut: Arc<AtomicBool>,
}

impl Monitor {
    /// The output alone. What the inputs bring is put into the mouths, one for each track.
    pub fn output(ears: Vec<Ear>, device: Option<String>) -> Result<(Self, Vec<Mouth>), String> {
        let (mouths, mut readers): (Vec<_>, Vec<_>) = ears.iter().map(link).unzip();
        let links = mouths.iter().map(|m: &Mouth| m.link.clone()).collect();
        let cut = Arc::new(AtomicBool::new(false));
        let mut guard = Guard {
            energy: 0.0,
            cut: cut.clone(),
        };
        let stream = open_stream(
            StreamOptions {
                device: device.clone(),
                layout: audio_types::ChannelLayout::Stereo,
                sample_rate: RATE,
                allow_engine_convert: true,
                low_latency: true,
                exclusive: false,
                raw: true,
            },
            Box::new(move |out: &mut [f32]| {
                out.fill(0.0);
                for r in &mut readers {
                    r.mix(out, RATE);
                }
                guard.pass(out, RATE);
            }),
        )
        .map_err(|e| format!("cannot play the input: {e}"))?;
        let monitor = Self {
            ears,
            device,
            links,
            stream,
            captures: Vec::new(),
            cut,
        };
        Ok((monitor, mouths))
    }

    /// The output and the inputs, while nothing is recording.
    pub fn start(ears: Vec<Ear>, device: Option<String>) -> Result<Self, String> {
        let (mut m, mouths) = Self::output(ears.clone(), device)?;
        let mut groups: Vec<Group> = Vec::new();
        for (e, mouth) in ears.into_iter().zip(mouths) {
            match groups.iter_mut().find(|(i, _)| *i == e.input) {
                Some((_, v)) => v.push((e, mouth)),
                None => groups.push((e.input.clone(), vec![(e, mouth)])),
            }
        }
        for (input, mut group) in groups {
            let c = open_capture_stream(
                CaptureSource::Input(input),
                Box::new(move |f| {
                    let ch = f.channels as usize;
                    for (e, mouth) in &mut group {
                        let (first, count) = channels(e.first, e.channels, ch)?;
                        (e.first, e.channels) = (first as u16, count as u16);
                        mouth.set_rate(f.sample_rate);
                    }
                    let mut scratch = vec![0.0f32; f.sample_rate as usize * 2];
                    Ok(Box::new(move |p: CapturePacket<'_>| {
                        for (e, mouth) in &mut group {
                            let (first, count) = (e.first as usize, e.channels as usize);
                            let Some(x) = p.samples else {
                                mouth.push_silence(p.frames);
                                continue;
                            };
                            for block in x.chunks(scratch.len() / 2 * ch) {
                                let mut n = 0;
                                for f in block.chunks_exact(ch) {
                                    scratch[n] = f[first];
                                    scratch[n + 1] = f[first + 1.min(count - 1)];
                                    n += 2;
                                }
                                mouth.push(&scratch[..n], 2);
                            }
                        }
                    }) as CaptureSink)
                }),
            )
            .map_err(|e| format!("cannot open the input: {e}"))?;
            m.captures.push(c);
        }
        Ok(m)
    }

    pub fn ears(&self) -> &[Ear] {
        &self.ears
    }

    /// Take new levels. False when more than the levels changed.
    pub fn relevel(&mut self, ears: &[Ear]) -> bool {
        let same = self.ears.len() == ears.len()
            && self.ears.iter().zip(ears).all(|(a, b)| a.same_source(b));
        if same {
            for (l, e) in self.links.iter().zip(ears) {
                set_gain(l, e);
            }
            self.ears = ears.to_vec();
        }
        same
    }

    pub fn status(&self, device: &Option<String>) -> MonitorStatus {
        let waiting = self
            .links
            .iter()
            .map(|l| {
                let rate = l.rate.load(Ordering::Relaxed).max(1) as f64;
                f32::from_bits(l.waiting.load(Ordering::Relaxed)) as f64 / rate * 1e3
            })
            .fold(0.0, f64::max);
        let out = self.stream.clock().map_or(0.0, |c| c.latency_ms);
        let error = self
            .captures
            .iter()
            .find_map(|c| c.error())
            .or_else(|| self.stream.error());
        MonitorStatus {
            latency_ms: waiting + out,
            cut: self.cut.load(Ordering::Relaxed),
            stale: self.device != *device || self.stream.device_lost() || error.is_some(),
            error,
        }
    }
}

/// The output to be heard on: the chosen one, or the one that is the default now.
pub fn output_now(state: &AppState) -> Option<String> {
    crate::record::chosen_output(state).or_else(|| {
        let all = audio_output_wasapi::list_devices().ok()?;
        all.into_iter().find(|d| d.is_default).map(|d| d.id)
    })
}

/// The first channel and how many, for an input that has `of`.
pub fn channels(first: u16, count: u16, of: usize) -> Result<(usize, usize), String> {
    let first = first as usize;
    let count = if count == 0 {
        of.min(2)
    } else {
        count as usize
    };
    if first + count > of || count == 0 {
        return Err(format!(
            "the input has {of} channels, not {}",
            first + count
        ));
    }
    Ok((first, count))
}

/// Hear the inputs of these tracks, or of none. With only the levels changed, nothing is interrupted.
#[tauri::command]
pub async fn monitor_set(state: State<'_, AppState>, ears: Vec<Ear>) -> Result<(), String> {
    if ears.iter().any(|e| e.input.as_deref() == Some("loopback")) {
        return Err("What the computer plays is heard already.".into());
    }
    // a recording has the inputs: only levels can change until it is done
    let recording = state
        .recording
        .lock()
        .map_err(|_| "recording lock poisoned".to_string())?;
    let mut slot = state
        .monitor
        .lock()
        .map_err(|_| "monitor lock poisoned".to_string())?;
    let device = output_now(&state);
    if let Some(m) = slot.as_mut() {
        let s = m.status(&device);
        if m.relevel(&ears) && !s.cut && !s.stale {
            return Ok(());
        }
    }
    if recording.is_some() {
        if ears.is_empty() {
            *slot = None;
        }
        return Ok(());
    }
    *slot = None; // the inputs are let go before they are opened again
    if !ears.is_empty() && !state.measuring.load(Ordering::Acquire) {
        *slot = Some(Monitor::start(ears, device)?);
    }
    Ok(())
}

#[tauri::command]
pub async fn monitor_status(state: State<'_, AppState>) -> Result<Option<MonitorStatus>, String> {
    let device = output_now(&state);
    let slot = state
        .monitor
        .lock()
        .map_err(|_| "monitor lock poisoned".to_string())?;
    Ok(slot.as_ref().map(|m| m.status(&device)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ear() -> Ear {
        Ear {
            track: "t".into(),
            input: None,
            first: 0,
            channels: 0,
            gain_db: 0.0,
            pan: 0.0,
            mute: false,
        }
    }

    /// Runs an input at `in_rate`, whose clock is `ppm` fast, in packets of `packet`, into an output in blocks of 480.
    fn run(in_rate: u32, ppm: f64, packet: usize, late: f64, secs: f64) -> (Vec<f32>, f32) {
        let (mut mouth, mut reader) = link(&ear());
        mouth.set_rate(in_rate);
        let real = in_rate as f64 * (1.0 + ppm * 1e-6);
        mouth.pushes = 100;
        let mut made = 0usize;
        let mut out = Vec::new();
        for k in 0..(secs * 100.0) as usize {
            // a packet can be up to `late` seconds behind its time
            let now = k as f64 * 0.01 - late * ((k * 7919) % 101) as f64 / 100.0;
            while (made + packet) as f64 <= now * real + 1e-6 {
                let x: Vec<f32> = (made..made + packet)
                    .map(|i| {
                        (i as f64 / in_rate as f64 * 440.0 * std::f64::consts::TAU).sin() as f32
                            * 0.5
                    })
                    .collect();
                mouth.last = None;
                mouth.push(&x, 1);
                made += packet;
            }
            let mut block = vec![0.0f32; 960];
            reader.mix(&mut block, RATE);
            out.extend(block.chunks_exact(2).map(|f| f[0]));
        }
        (out, reader.average / in_rate as f32 * 1e3)
    }

    #[test]
    fn an_input_on_another_clock_is_heard_without_a_break_and_stays_short() {
        for (rate, ppm, packet, late) in [
            (48_000, 0.0, 480, 0.0),
            (48_000, 200.0, 480, 0.0),
            (48_000, -200.0, 480, 0.0),
            (44_100, 50.0, 441, 0.0),
            (48_000, 100.0, 960, 0.0),
            (48_000, 50.0, 480, 0.012),
            (48_000, -150.0, 480, 0.008),
            (44_100, 150.0, 441, 0.01),
        ] {
            let (out, waiting) = run(rate, ppm, packet, late, 60.0);
            // a sine moves by at most this from one sample to the next; a break or a repeat moves further
            let most = 0.5 * 440.0 * std::f32::consts::TAU / 48_000.0 * 1.05;
            let from = 48_000;
            let jump = out[from..]
                .windows(2)
                .fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
            assert!(
                jump < most,
                "{rate} {ppm} {packet} {late}: {jump} against {most}"
            );
            let peak = out[from..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!((peak - 0.5).abs() < 0.005, "{rate} {ppm}: peak {peak}");
            assert!(waiting < 36.0, "{rate} {ppm} {packet}: {waiting} ms wait");
        }
    }

    #[test]
    fn a_stall_does_not_leave_it_late() {
        let (mut mouth, mut reader) = link(&ear());
        mouth.set_rate(48_000);
        mouth.push(&vec![0.1; 48_000], 1); // a second at one go
        let mut block = vec![0.0f32; 960];
        reader.mix(&mut block, RATE);
        assert!(
            reader.ring.slots() / 2 < 1_500,
            "{} wait",
            reader.ring.slots() / 2
        );
    }

    #[test]
    fn levels_follow_the_track_and_a_howl_is_stopped() {
        assert!((ear().gains()[0] - 1.0).abs() < 1e-6);
        let left = Ear { pan: -1.0, ..ear() }.gains();
        assert!((left[0] - std::f32::consts::SQRT_2).abs() < 1e-6 && left[1].abs() < 1e-6);
        assert_eq!(
            Ear {
                mute: true,
                ..ear()
            }
            .gains(),
            [0.0; 2]
        );
        let cut = Arc::new(AtomicBool::new(false));
        let mut g = Guard {
            energy: 0.0,
            cut: cut.clone(),
        };
        let blast = |g: &mut Guard, level: f32, secs: usize| {
            for _ in 0..secs * 100 {
                g.pass(&mut vec![level; 960], RATE);
            }
        };
        blast(&mut g, 0.3, 10);
        assert!(!cut.load(Ordering::Relaxed), "a loud voice goes on");
        blast(&mut g, 1.0, 1);
        assert!(cut.load(Ordering::Relaxed), "a howl does not");
        let mut after = vec![1.0; 960];
        g.pass(&mut after, RATE);
        assert!(after.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn channels_are_checked_against_the_input() {
        assert_eq!(channels(0, 0, 1), Ok((0, 1)));
        assert_eq!(channels(0, 0, 8), Ok((0, 2)));
        assert_eq!(channels(6, 2, 8), Ok((6, 2)));
        assert!(channels(1, 2, 2).is_err());
    }

    /// `VYOM_DEVICE=Realtek cargo test --release -p vyomdhvani-app quiet_monitor -- --ignored --nocapture`. No microphone:
    /// made-up packets with very quiet clicks (-40 dB) go in, and the output is captured to see when each comes out.
    #[test]
    #[ignore = "opens an audio device"]
    fn a_quiet_monitor_on_the_real_output_is_quick() {
        use audio_output_wasapi::qpc_now_100ns;
        use std::sync::Mutex;
        let device = std::env::var("VYOM_DEVICE").ok();
        let heard: Arc<Mutex<Vec<u64>>> = Default::default();
        let seen = heard.clone();
        let mut cap = open_capture_stream(
            CaptureSource::Loopback(device.clone()),
            Box::new(move |f| {
                let (ch, rate) = (f.channels as usize, f.sample_rate as u64);
                Ok(Box::new(move |p: CapturePacket<'_>| {
                    for (i, x) in p.samples.unwrap_or(&[]).chunks_exact(ch).enumerate() {
                        if x[0].abs() > 0.003 {
                            let at = p.qpc_100ns + i as u64 * 10_000_000 / rate;
                            let mut v = seen.lock().unwrap();
                            if v.last().is_none_or(|l| at > l + 1_000_000) {
                                v.push(at);
                            }
                        }
                    }
                }) as CaptureSink)
            }),
        )
        .unwrap();
        let (m, mut mouths) = Monitor::output(vec![ear()], device.clone()).unwrap();
        println!("{:?}", m.stream.info);
        mouths[0].set_rate(48_000);
        let began = qpc_now_100ns();
        let (mut made, mut sent) = (0u64, Vec::new());
        while made < 48_000 * 5 {
            let due = (qpc_now_100ns() - began) * 48 / 10_000;
            while made + 480 <= due {
                let mut x = [0.0f32; 480];
                if made % 24_000 == 0 && made > 40_000 {
                    x[479] = 0.01; // the newest sample of the packet
                    sent.push(qpc_now_100ns());
                }
                mouths[0].push(&x, 1);
                made += 480;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(300));
        let s = m.status(&device);
        drop(m);
        cap.stop();
        let v = heard.lock().unwrap();
        let ms: Vec<f64> = sent
            .iter()
            .filter_map(|s| v.iter().find(|h| *h > s).map(|h| (h - s) as f64 / 1e4))
            .collect();
        println!("{} sent, out after {ms:.1?} ms; it says {s:?}", sent.len());
        assert_eq!(v.len(), sent.len(), "every click came out once");
        assert!(ms.iter().all(|m| *m < 80.0));
    }
}
