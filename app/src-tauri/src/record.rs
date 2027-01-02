//! Recording onto the studio's timeline (F07-001, F07-002, ENG-05).
//!
//! Each armed track takes one or more channels of one input. There is one capture stream per input device, and one take per
//! track written by the disk worker of `audio-record`. When recording stops the takes are read back and put on their tracks as
//! one undo step. While a recording runs, a small manifest says what it was for, so a run that was killed gets its takes back
//! on the next start.

use crate::align::{self, Delays, Follow, Stamps};
use crate::monitor::{output_now, Monitor, Mouth};
use crate::state::AppState;
use crate::studio::{prepare_file, Part, StudioDto, Take, RATE};
use audio_output_wasapi::{
    open_capture_stream, qpc_now_100ns, CaptureHandle, CapturePacket, CaptureSink, CaptureSource,
};
use audio_record::{take, DiskWorker, Feed, Stats, TakeSpec, TakeWriter};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use tauri::{Manager, State};

type CmdResult<T> = Result<T, String>;

/// The input id that records what an output is playing. Listed only when `VYOM_RECORD_LOOPBACK` is set (test runs, so that
/// no microphone has to be opened).
const LOOPBACK: &str = "loopback";

/// An input device and the armed tracks, with their files, that record from it.
type InputArms = (Option<String>, Vec<(Arm, String, PathBuf)>);

/// A track to record on, as the interface sends it.
#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Arm {
    /// None puts the take on a new track.
    pub track: Option<String>,
    /// An input id from `record_inputs`, or none for the default input.
    pub input: Option<String>,
    /// First channel of the input, from 0.
    #[serde(default)]
    pub first: u16,
    /// How many channels; 0 means the first two, or one for a mono input.
    #[serde(default)]
    pub channels: u16,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct InputDto {
    pub id: String,
    pub name: String,
    pub channels: u16,
    pub is_default: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct ManifestTake {
    track: Option<String>,
    name: String,
    file: PathBuf,
}

/// From each of these timeline frames on, a take is used from that frame of it on. More than one where the playback slipped.
type Places = Vec<(u64, u64)>;

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Manifest {
    at: u64,
    takes: Vec<ManifestTake>,
    #[serde(default)]
    shape: Option<Shape>,
    /// For each take, where it belongs, as far as it is known.
    #[serde(default)]
    places: Vec<Places>,
}

impl Manifest {
    /// Written beside the old one and moved over it: a kill leaves the one or the other.
    fn write(&self, to: &Path) -> CmdResult<()> {
        let fail = |e: std::io::Error| format!("cannot write {}: {e}", to.display());
        let text = serde_json::to_string(self).map_err(|e| e.to_string())?;
        let part = to.with_extension("json.part");
        std::fs::write(&part, text).map_err(fail)?;
        std::fs::rename(&part, to).map_err(fail)
    }
}

/// How a recording goes onto its tracks when it is not simply put where it was made.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Shape {
    /// Only what was recorded in the range is used, in place of what the track holds there.
    Punch { start: u64, end: u64 },
    /// The range goes round while recording: each time round is a take, and the takes are versions of the track.
    Loop { start: u64, end: u64 },
}

impl Shape {
    pub fn range(self) -> (u64, u64) {
        match self {
            Shape::Punch { start, end } | Shape::Loop { start, end } => (start, end),
        }
    }

    /// The range has to be long enough to play in, and recording has to begin where the shape needs it to.
    fn check(self, at: u64) -> CmdResult<()> {
        let (a, b) = self.range();
        if b <= a || b - a < RATE as u64 / 2 {
            return Err("the range to record in is shorter than half a second".into());
        }
        match self {
            Shape::Punch { .. } if at > a => Err("recording has to start before the range".into()),
            Shape::Loop { .. } if at != a => Err("recording has to start with the range".into()),
            _ => Ok(()),
        }
    }
}

struct Running {
    plan: ManifestTake,
    stats: Arc<Stats>,
    /// Peak since the last status, as f32 bits.
    peak: Arc<AtomicU32>,
    /// Index into `captures`.
    capture: usize,
    /// The longest the capture thread had slept at a break in its input, 100 ns units.
    late_at_loss: Arc<AtomicU64>,
    /// Capture time of the last packet that was not digital silence; before any, when the input was opened.
    sounded: Arc<AtomicU64>,
}

pub struct Recording {
    at: u64,
    /// When the transport was started, on the capture clock.
    began: u64,
    captures: Vec<CaptureHandle>,
    /// Capture time of the first frame of each stream (0 until it arrives).
    first_frame: Vec<Arc<AtomicU64>>,
    /// Where each packet of each stream is and its time stamp, gathered while recording.
    stamps: Vec<(rtrb::Consumer<(u64, u64)>, Stamps)>,
    /// Listens to what the output plays, to line the takes up with it.
    follow: Option<Follow>,
    delays: Delays,
    takes: Vec<Running>,
    worker: DiskWorker,
    manifest: Option<PathBuf>,
    shape: Option<Shape>,
    /// What the manifest says of where the takes begin, and when that was last looked at.
    noted: (Vec<Places>, std::time::Instant),
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TakeStatus {
    pub track: Option<String>,
    pub peak: f32,
    pub dropped: u64,
    /// How long the capture thread had slept when input was lost, in milliseconds (0 while nothing is lost).
    pub late_ms: f32,
    /// How long nothing at all has come in, in milliseconds. A working input always has some noise.
    pub silent_ms: f32,
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RecordStatus {
    pub at: u64,
    /// Length so far, in session frames.
    pub frames: u64,
    pub takes: Vec<TakeStatus>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RecordedDto {
    pub studio: StudioDto,
    /// What the user should know: lost audio, or a take that could not be placed.
    pub warnings: Vec<String>,
}

pub fn inputs() -> CmdResult<Vec<InputDto>> {
    let mut out: Vec<InputDto> = audio_output_wasapi::list_inputs()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|d| InputDto {
            id: d.id,
            name: d.name,
            channels: d.channels,
            is_default: d.is_default,
        })
        .collect();
    if std::env::var_os("VYOM_RECORD_LOOPBACK").is_some() {
        out.push(InputDto {
            id: LOOPBACK.into(),
            name: "What the computer plays".into(),
            channels: 2,
            is_default: false,
        });
    }
    Ok(out)
}

fn source_of(input: &Option<String>) -> CaptureSource {
    match input.as_deref() {
        Some(LOOPBACK) => {
            CaptureSource::Loopback(std::env::var("VYOM_DEVICE").ok().filter(|d| !d.is_empty()))
        }
        other => CaptureSource::Input(other.map(str::to_string)),
    }
}

/// One track's share of a capture stream.
struct Lane {
    feed: Feed,
    first: usize,
    count: usize,
    peak: Arc<AtomicU32>,
    late_at_loss: Arc<AtomicU64>,
    sounded: Arc<AtomicU64>,
    /// The track is heard while it records.
    mouth: Option<Mouth>,
}

/// Hand a packet to every track that records from this stream. Runs on the capture thread: no locking, no allocation.
fn distribute(lanes: &mut [Lane], scratch: &mut [f32], channels: usize, p: CapturePacket<'_>) {
    for lane in lanes {
        if p.discontinuity {
            lane.feed.glitch(p.lost_frames);
            lane.late_at_loss
                .fetch_max(p.waited_100ns, Ordering::Relaxed);
        }
        let Some(samples) = p.samples else {
            lane.feed.push_silence(p.frames);
            if let Some(m) = &mut lane.mouth {
                m.push_silence(p.frames);
            }
            continue;
        };
        let per_go = scratch.len() / lane.count;
        let mut peak = 0.0f32;
        for block in samples.chunks(per_go * channels) {
            let mut n = 0;
            for frame in block.chunks_exact(channels) {
                for &s in &frame[lane.first..lane.first + lane.count] {
                    scratch[n] = s;
                    peak = peak.max(s.abs());
                    n += 1;
                }
            }
            lane.feed.push(&scratch[..n]);
            if let Some(m) = &mut lane.mouth {
                m.push(&scratch[..n], lane.count);
            }
        }
        lane.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
        if peak > 0.0 {
            lane.sounded.store(p.qpc_100ns, Ordering::Relaxed);
        }
    }
}

/// How much less audio arrived than the time that passed (100 ns units), in seconds.
fn seconds_short(elapsed_100ns: u64, frames: u64, rate: u32) -> f64 {
    (elapsed_100ns as f64 / 1e7 - frames as f64 / rate.max(1) as f64).max(0.0)
}

/// Seconds at the end of a recording with nothing in them at all. A working input always has some noise.
fn dead_end(samples: &[f32], channels: usize) -> f64 {
    let dead = samples.iter().rev().take_while(|s| **s == 0.0).count();
    (dead / channels.max(1)) as f64 / RATE as f64
}

fn unused_path(dir: &Path, name: &str) -> PathBuf {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut n = 1;
    loop {
        let p = dir.join(format!("{safe} take {n}.wav"));
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

impl Recording {
    /// Open the inputs and start writing. `arms` carry the name each take is filed under. `mouths` are for the tracks that are
    /// heard while they record.
    pub fn start(
        arms: Vec<(Arm, String)>,
        at: u64,
        dir: &Path,
        manifest: Option<PathBuf>,
        shape: Option<Shape>,
        mut mouths: Vec<(String, Mouth)>,
    ) -> CmdResult<Self> {
        if let Some(s) = shape {
            s.check(at)?;
        }
        if arms.is_empty() {
            return Err("arm a track to record on".into());
        }
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create the recordings folder {}: {e}", dir.display()))?;
        let mut by_input: Vec<InputArms> = Vec::new();
        let mut taken: Vec<PathBuf> = Vec::new();
        for (arm, name) in arms {
            let mut path = unused_path(dir, &name);
            let mut k = 2;
            while taken.contains(&path) {
                path = unused_path(dir, &format!("{name} {k}"));
                k += 1;
            }
            taken.push(path.clone());
            match by_input.iter_mut().find(|(i, _)| *i == arm.input) {
                Some((_, v)) => v.push((arm, name, path)),
                None => by_input.push((arm.input.clone(), vec![(arm, name, path)])),
            }
        }
        let mut captures = Vec::new();
        let mut first_frame = Vec::new();
        let mut stamps = Vec::new();
        let mut takes = Vec::new();
        let mut writers: Vec<TakeWriter> = Vec::new();
        for (input, group) in by_input {
            let first = Arc::new(AtomicU64::new(0));
            let seen = first.clone();
            // a packet is a few milliseconds and the queue is emptied with every status, so it holds minutes
            let (mut stamp_tx, stamp_rx) = rtrb::RingBuffer::<(u64, u64)>::new(1 << 16);
            let (tx, rx) = mpsc::channel::<(Running, TakeWriter)>();
            let mut own = Vec::new();
            for (arm, ..) in &group {
                let k = mouths
                    .iter()
                    .position(|(t, _)| Some(t) == arm.track.as_ref());
                own.push(k.map(|k| mouths.swap_remove(k).1));
            }
            let index = captures.len();
            let capture = open_capture_stream(
                source_of(&input),
                Box::new(move |format| {
                    let channels = format.channels as usize;
                    let mut lanes = Vec::new();
                    for ((arm, name, path), mouth) in group.into_iter().zip(own) {
                        if let Some(m) = &mouth {
                            m.set_rate(format.sample_rate);
                        }
                        let count = if arm.channels == 0 {
                            channels.min(2)
                        } else {
                            arm.channels as usize
                        };
                        let start = arm.first as usize;
                        if start + count > channels {
                            return Err(format!(
                                "the input has {channels} channels, not {}",
                                start + count
                            ));
                        }
                        let spec = TakeSpec::new(&path, format.sample_rate, count as u16);
                        let (feed, writer) = take(spec)
                            .map_err(|e| format!("cannot record to {}: {e}", path.display()))?;
                        let peak = Arc::new(AtomicU32::new(0));
                        let late_at_loss = Arc::new(AtomicU64::new(0));
                        let sounded = Arc::new(AtomicU64::new(qpc_now_100ns()));
                        let running = Running {
                            plan: ManifestTake {
                                track: arm.track,
                                name,
                                file: path,
                            },
                            stats: writer.stats(),
                            peak: peak.clone(),
                            capture: index,
                            late_at_loss: late_at_loss.clone(),
                            sounded: sounded.clone(),
                        };
                        tx.send((running, writer)).map_err(|e| e.to_string())?;
                        lanes.push(Lane {
                            feed,
                            first: start,
                            count,
                            peak,
                            late_at_loss,
                            sounded,
                            mouth,
                        });
                    }
                    let mut scratch = vec![0.0f32; format.sample_rate as usize * channels];
                    let mut frame = 0u64;
                    Ok(Box::new(move |p: CapturePacket<'_>| {
                        frame += p.lost_frames;
                        let _ = stamp_tx.push((frame, p.qpc_100ns));
                        frame += p.frames as u64;
                        if seen.load(Ordering::Relaxed) == 0 {
                            seen.store(p.qpc_100ns, Ordering::Release);
                        }
                        distribute(&mut lanes, &mut scratch, channels, p);
                    }) as CaptureSink)
                }),
            )
            .map_err(|e| format!("cannot open the input: {e}"))?;
            for (running, writer) in rx {
                takes.push(running);
                writers.push(writer);
            }
            stamps.push((stamp_rx, Stamps::new(capture.format.sample_rate)));
            captures.push(capture);
            first_frame.push(first);
        }
        if let Some(m) = &manifest {
            let doc = Manifest {
                at,
                takes: takes.iter().map(|t| t.plan.clone()).collect(),
                shape,
                places: Vec::new(),
            };
            doc.write(m)?;
        }
        let worker =
            DiskWorker::start(writers).map_err(|e| format!("cannot start the disk worker: {e}"))?;
        Ok(Self {
            at,
            began: qpc_now_100ns(),
            captures,
            first_frame,
            stamps,
            follow: None,
            delays: Delays::default(),
            takes,
            worker,
            manifest,
            shape,
            noted: (Vec::new(), std::time::Instant::now()),
        })
    }

    /// The transport starts now: audio captured before this moment is left out of the clips.
    pub fn mark_start(&mut self) {
        self.mark_start_at(qpc_now_100ns());
    }

    /// The transport was heard to start at this moment of the capture clock.
    pub fn mark_start_at(&mut self, qpc_100ns: u64) {
        self.began = qpc_100ns;
    }

    /// Line the takes up with what the output is heard to play, with what is known about the way into the inputs.
    pub fn follow(&mut self, follow: Option<Follow>, delays: Delays) {
        self.follow = follow;
        self.delays = delays;
    }

    /// Where each take belongs.
    fn places(&self, readings: &[align::Reading], output: Option<&str>) -> Vec<Places> {
        let at = self.at as f64 / RATE as f64;
        let usual = output.and_then(|o| self.delays.output.get(o).copied());
        let frame = |s: f64| (s.max(0.0) * RATE as f64).round() as u64;
        self.takes
            .iter()
            .map(|t| {
                let stamps = &self.stamps[t.capture].1;
                let input = &self.captures[t.capture].device_name;
                let air = output.and_then(|o| self.delays.air.get(&Delays::key(o, input)));
                let air = air.copied().unwrap_or(0.0);
                let found = align::places(readings, stamps, at, air);
                if found.is_empty() {
                    let began = stamps.secs_into(self.began as f64 / 1e7);
                    let into = began.map_or(0.0, |b| b + usual.unwrap_or(0.0) + air);
                    return vec![(self.at, frame(into))];
                }
                found
                    .iter()
                    .map(|p| (frame(p.timeline), frame(p.into)))
                    .collect()
            })
            .collect()
    }

    /// Keep where the takes belong beside them, so that a run that is killed puts them back in the same place.
    pub fn note_place(&mut self) {
        self.noted.1 = std::time::Instant::now();
        let Some(m) = &self.manifest else { return };
        let readings = self.follow.as_ref().map(Follow::readings);
        let output = self.follow.as_ref().map(|f| f.output());
        let places = self.places(&readings.unwrap_or_default(), output);
        let near = |a: u64, b: u64| a.abs_diff(b) <= RATE as u64 / 5_000;
        let same = |a: &Places, b: &Places| {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(x, y)| near(x.0, y.0) && near(x.1, y.1))
        };
        if places.len() == self.noted.0.len()
            && places.iter().zip(&self.noted.0).all(|(a, b)| same(a, b))
        {
            return;
        }
        let doc = Manifest {
            at: self.at,
            takes: self.takes.iter().map(|t| t.plan.clone()).collect(),
            shape: self.shape,
            places: places.clone(),
        };
        // the last one written still stands when this fails
        if doc.write(m).is_ok() {
            self.noted.0 = places;
        }
    }

    fn gather_stamps(&mut self) {
        for (rx, stamps) in &mut self.stamps {
            while let Ok((frame, qpc)) = rx.pop() {
                stamps.add(frame, qpc);
            }
        }
    }

    pub fn status(&mut self) -> RecordStatus {
        self.gather_stamps();
        if self.noted.1.elapsed().as_secs() >= 1 {
            self.note_place();
        }
        RecordStatus {
            at: self.at,
            frames: (qpc_now_100ns().saturating_sub(self.began) as u128 * RATE as u128 / 10_000_000)
                as u64,
            takes: self
                .takes
                .iter()
                .map(|t| TakeStatus {
                    track: t.plan.track.clone(),
                    peak: f32::from_bits(t.peak.swap(0, Ordering::Relaxed)),
                    dropped: t.stats.dropped_frames(),
                    late_ms: t.late_at_loss.load(Ordering::Relaxed) as f32 / 10_000.0,
                    silent_ms: qpc_now_100ns().saturating_sub(t.sounded.load(Ordering::Relaxed))
                        as f32
                        / 10_000.0,
                    error: t.stats.error().or_else(|| self.captures[t.capture].error()),
                })
                .collect(),
        }
    }

    /// Stop the inputs, close the files and read them back, ready to be put on the timeline.
    pub fn stop(mut self) -> CmdResult<Finished> {
        let mut warnings = Vec::new();
        let stopped = qpc_now_100ns();
        let rates: Vec<u32> = self.captures.iter().map(|c| c.format.sample_rate).collect();
        for c in &mut self.captures {
            if let Some(e) = c.error() {
                warnings.push(format!("{}: {e}", c.device_name));
            }
            c.stop();
        }
        self.gather_stamps();
        let output = self.follow.as_ref().map(|f| f.output().to_string());
        let readings = self.follow.take().map(Follow::finish).unwrap_or_default();
        let at_secs = self.at as f64 / RATE as f64;
        // how much later it was heard than the device clock said: used when a recording is made to silence
        let heard = align::heard_at(&readings, at_secs);
        let late = heard.map(|h| h - self.began as f64 / 1e7);
        let learned = output.clone().zip(late);
        let slips = align::slips(&readings);
        if let Some(first) = slips.first() {
            let most = slips.iter().map(|s| s.1.abs()).fold(0.0, f64::max);
            let (min, sec) = ((first.0 / 60.0) as u64, first.0 % 60.0);
            warnings.push(match slips.len() {
                1 => format!(
                    "Windows interrupted the playback for {:.0} ms at {min}:{sec:04.1}. The take is in time before and after it",
                    most * 1e3
                ),
                n => format!(
                    "Windows interrupted the playback {n} times, first at {min}:{sec:04.1}, for up to {:.0} ms. The take is in time between them",
                    most * 1e3
                ),
            });
        }
        let places = self.places(&readings, output.as_deref());
        let reports = self.worker.stop()?;
        let mut takes = Vec::new();
        for ((running, report), places) in self.takes.iter().zip(reports).zip(places) {
            if let Some(e) = &report.error {
                warnings.push(format!("{}: {e}", running.plan.name));
            }
            if report.dropped_frames > 0 {
                warnings.push(format!(
                    "{}: {} samples were lost and are silent in the take",
                    running.plan.name, report.dropped_frames
                ));
            }
            let first = self.first_frame[running.capture].load(Ordering::Acquire);
            // an input that stops delivering (the computer slept, the driver stalled) says nothing: compare with the clock
            let from = if first == 0 { self.began } else { first };
            let short = seconds_short(
                stopped.saturating_sub(from),
                report.captured_frames,
                rates[running.capture],
            );
            if short > 1.0 {
                warnings.push(format!(
                    "{}: the input stopped delivering audio, and the take ends {short:.0} s early",
                    running.plan.name
                ));
            }
            let had = takes.len();
            read_files(
                &running.plan,
                &report.files,
                &places,
                &mut takes,
                &mut warnings,
            );
            if let Some(t) = takes[had..].last() {
                let dead = dead_end(&t.audio.samples, t.audio.channels);
                if dead > 2.0 {
                    warnings.push(format!(
                        "{}: the last {dead:.0} s are completely silent. Check the input and record again",
                        running.plan.name
                    ));
                }
            }
        }
        Ok(Finished {
            at: self.at,
            shape: self.shape,
            takes,
            warnings,
            manifest: self.manifest,
            learned,
        })
    }
}

/// Recorded audio read back from disk. The manifest is removed only once it is on the timeline.
pub struct Finished {
    /// The timeline frame at which the recording began.
    pub at: u64,
    pub shape: Option<Shape>,
    pub takes: Vec<Take>,
    pub warnings: Vec<String>,
    pub manifest: Option<PathBuf>,
    /// An output, and how much later it is heard than its clock says.
    pub learned: Option<(String, f64)>,
}

/// Read a take's files, which follow one another, and put each where `places` says.
fn read_files(
    plan: &ManifestTake,
    files: &[PathBuf],
    places: &[(u64, u64)],
    takes: &mut Vec<Take>,
    warnings: &mut Vec<String>,
) {
    // the frame of the take the file begins with
    let mut first = 0u64;
    for file in files {
        // a file with no audio in it (stopped at once) has nothing to place
        if std::fs::metadata(file).is_ok_and(|m| m.len() <= audio_encode::HEADER_LEN as u64) {
            continue;
        }
        match prepare_file(&file.to_string_lossy()) {
            Ok(audio) => {
                let length = audio.samples.len() as u64 / audio.channels.max(1) as u64;
                let mut parts = Vec::new();
                for (k, &(start, from)) in places.iter().enumerate() {
                    let to = places.get(k + 1).map_or(u64::MAX, |n| from + (n.0 - start));
                    let (a, b) = (from.max(first), to.min(first + length));
                    if a < b {
                        parts.push(Part {
                            start: start + (a - from),
                            offset: a - first,
                            length: b - a,
                        });
                    }
                }
                first += length;
                if !parts.is_empty() {
                    takes.push(Take {
                        track: plan.track.clone(),
                        name: plan.name.clone(),
                        audio,
                        parts,
                    });
                }
            }
            Err(e) => warnings.push(format!(
                "{}: the take is on disk but could not be read ({e})",
                plan.name
            )),
        }
    }
}

/// The takes of a recording that a killed run never finished, repaired. None when there was none.
pub fn recover_takes(manifest: &Path) -> CmdResult<Option<Finished>> {
    let Ok(text) = crate::guard::read_small(manifest, 16 << 20) else {
        return Ok(None);
    };
    let doc: Manifest = serde_json::from_str(&text)
        .map_err(|e| format!("the record of an unfinished recording is damaged: {e}"))?;
    let mut warnings = Vec::new();
    let mut takes = Vec::new();
    for (k, plan) in doc.takes.iter().enumerate() {
        let Some(dir) = plan.file.parent() else {
            continue;
        };
        if dir.is_dir() {
            let found = audio_record::recover(dir).map_err(|e| e.to_string())?;
            warnings.extend(
                found
                    .failed
                    .iter()
                    .map(|(p, e)| format!("{}: {e}", p.display())),
            );
        }
        let files: Vec<PathBuf> = (0..)
            .map(|k| audio_record::segment_path(&plan.file, k))
            .take_while(|p| p.is_file())
            .collect();
        let places = doc.places.get(k).cloned().unwrap_or_default();
        let places = if places.is_empty() {
            vec![(doc.at, 0)]
        } else {
            places
        };
        read_files(plan, &files, &places, &mut takes, &mut warnings);
    }
    Ok(Some(Finished {
        at: doc.at,
        shape: doc.shape,
        takes,
        warnings,
        manifest: Some(manifest.to_path_buf()),
        learned: None,
    }))
}

/// Repair the takes of an unfinished recording and forget it, so they are not brought back. The audio files are not removed.
pub fn leave_takes(manifest: &Path) -> CmdResult<()> {
    recover_takes(manifest)?;
    match std::fs::remove_file(manifest) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn manifest_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("recording.json"))
}

#[tauri::command]
pub async fn record_inputs() -> CmdResult<Vec<InputDto>> {
    inputs()
}

fn delays_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_data_dir().ok()?;
    Some(dir.join("recording-delay.json"))
}

/// The output the engine plays to, as it was chosen (none is the default).
pub fn chosen_output(state: &AppState) -> Option<String> {
    let known = state.current_output.lock().ok().and_then(|c| c.clone());
    known.or_else(|| std::env::var("VYOM_DEVICE").ok().filter(|d| !d.is_empty()))
}

/// Hear the inputs as before. Without it, recording and measuring still did what they were asked to.
fn hear_again(state: &AppState, ears: Option<Vec<crate::monitor::Ear>>) {
    if let (Some(ears), Ok(mut slot)) = (ears.filter(|e| !e.is_empty()), state.monitor.lock()) {
        *slot = Monitor::start(ears, output_now(state)).ok();
    }
}

/// The measured delay from the output in use into an input, in milliseconds. None when it has not been measured.
#[tauri::command]
pub async fn record_delay(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: Option<String>,
) -> CmdResult<Option<f64>> {
    let Some(path) = delays_path(&app) else {
        return Ok(None);
    };
    let sel = chosen_output(&state);
    let outputs = audio_output_wasapi::list_devices().map_err(|e| e.to_string())?;
    let output = outputs.into_iter().find(|d| match &sel {
        Some(s) => d.id == *s || d.name.to_lowercase().contains(&s.to_lowercase()),
        None => d.is_default,
    });
    let input = inputs()?.into_iter().find(|i| match &input {
        Some(id) => i.id == *id,
        None => i.is_default,
    });
    let (Some(o), Some(i)) = (output, input) else {
        return Ok(None);
    };
    let all = Delays::load(&path).air;
    Ok(all.get(&Delays::key(&o.name, &i.name)).map(|s| s * 1e3))
}

/// Play ten short chirps, hear them with an input, and remember how long the sound took.
#[tauri::command]
pub async fn record_measure(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: Option<String>,
) -> CmdResult<align::Measured> {
    let path = delays_path(&app).ok_or("there is no folder for the application's data")?;
    if input.as_deref() == Some(LOOPBACK) {
        return Err("Choose a microphone or another input to measure.".into());
    }
    if state.recording.lock().is_ok_and(|r| r.is_some()) {
        return Err("Stop recording first.".into());
    }
    if state.measuring.swap(true, Ordering::AcqRel) {
        return Err("A measurement is already running.".into());
    }
    if let Ok(mut e) = state.engine.lock() {
        let _ = e.pause();
    }
    // the input is wanted here, and the chirps are not to be heard twice
    let heard = state.monitor.lock().ok().and_then(|mut m| m.take());
    let ears = heard.map(|m| m.ears().to_vec());
    let output = chosen_output(&state);
    let done = tauri::async_runtime::spawn_blocking(move || align::measure(output, input)).await;
    state.measuring.store(false, Ordering::Release);
    hear_again(&state, ears);
    let m = done.map_err(|e| e.to_string())??;
    let mut all = Delays::load(&path);
    all.air.insert(m.key.clone(), m.delay_ms / 1e3);
    all.save(&path)?;
    Ok(m)
}

/// When frame `at` of the timeline was heard, on the capture clock. What is played waits in buffers on its way out, and the
/// musician plays to what they hear, so this and not the moment of pressing play is where a take belongs. Waits for the sound to
/// start, at most `patience`; none when it does not.
fn heard_start(state: &AppState, at: u64, patience: std::time::Duration) -> Option<u64> {
    let from = at as f64 / RATE as f64;
    let until = std::time::Instant::now() + patience;
    let mut starts: Vec<u64> = Vec::new();
    while starts.len() < 5 {
        if std::time::Instant::now() > until {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(11));
        let heard = state.engine.lock().ok()?.heard();
        // from a little way in, so the position is that of this run and not of the one before the jump
        if let Some((secs, qpc)) = heard.filter(|(s, _)| *s > from + 0.02 && *s < from + 5.0) {
            starts.push(qpc.saturating_sub(((secs - from) * 1e7) as u64));
        }
    }
    starts.sort_unstable();
    Some(starts[starts.len() / 2])
}

/// Start recording at frame `at`, and play the rest of the work from there so it can be heard while recording.
#[tauri::command]
pub async fn record_start(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    arms: Vec<Arm>,
    at: u64,
    shape: Option<Shape>,
) -> CmdResult<RecordStatus> {
    let mut slot = state
        .recording
        .lock()
        .map_err(|_| "recording lock poisoned".to_string())?;
    if slot.is_some() {
        return Err("a recording is already running".into());
    }
    let (named, dir, live) = {
        let s = state
            .studio
            .lock()
            .map_err(|_| "studio lock poisoned".to_string())?;
        let dir = match s.recordings_beside_session() {
            Some(d) => d,
            None => app
                .path()
                .app_data_dir()
                .map_err(|e| e.to_string())?
                .join("Recordings"),
        };
        (s.name_arms(arms)?, dir, s.live())
    };
    let data = manifest_path(&app);
    if let Some(parent) = data.as_deref().and_then(Path::parent) {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // the recording takes the inputs over and passes on what the monitor needs
    let before = state.monitor.lock().ok().and_then(|mut m| m.take());
    let ears = before.map(|m| m.ears().to_vec());
    let mut mouths = Vec::new();
    if let Some(ears) = ears.clone().filter(|e| !e.is_empty()) {
        let tracks: Vec<String> = ears.iter().map(|e| e.track.clone()).collect();
        if let Ok((m, ends)) = Monitor::output(ears, output_now(&state)) {
            mouths = tracks.into_iter().zip(ends).collect();
            if let Ok(mut slot) = state.monitor.lock() {
                *slot = Some(m);
            }
        }
    }
    let mut rec = match Recording::start(named, at, &dir, data, shape, mouths) {
        Ok(r) => r,
        Err(e) => {
            if let Ok(mut slot) = state.monitor.lock() {
                *slot = None;
            }
            hear_again(&state, ears);
            return Err(e);
        }
    };
    // hearing the other tracks is wanted but not required: a recording goes ahead without it
    // the range goes round only while takes are recorded in it
    live.set_loop(match shape {
        Some(Shape::Loop { start, end }) => Some((start, end)),
        _ => None,
    });
    let mut playing = false;
    if let Ok(mut e) = state.engine.lock() {
        if at < live.end() && (e.is_timeline() || e.load_timeline(live.clone()).is_ok()) {
            let _ = e.pause();
            let _ = e.seek(at as f64 / RATE as f64);
            // without it the takes go by the device clock
            let follow = e.tap().and_then(|t| Follow::start(t).ok());
            let known = delays_path(&app).map(|p| Delays::load(&p));
            rec.follow(follow, known.unwrap_or_default());
            playing = e.play().is_ok();
        }
    }
    rec.mark_start();
    if playing {
        if let Some(t) = heard_start(&state, at, std::time::Duration::from_secs(2)) {
            rec.mark_start_at(t);
        }
    }
    rec.gather_stamps();
    rec.note_place();
    let status = rec.status();
    *slot = Some(rec);
    Ok(status)
}

#[tauri::command]
pub async fn record_status(state: State<'_, AppState>) -> CmdResult<Option<RecordStatus>> {
    Ok(state
        .recording
        .lock()
        .map_err(|_| "recording lock poisoned".to_string())?
        .as_mut()
        .map(Recording::status))
}

fn place(state: &AppState, done: Finished) -> CmdResult<RecordedDto> {
    let mut s = state
        .studio
        .lock()
        .map_err(|_| "studio lock poisoned".to_string())?;
    let mut warnings = done.warnings;
    if !done.takes.is_empty() {
        warnings.extend(s.add_recording(done.takes, done.at, done.shape)?);
    }
    if let Some(m) = done.manifest {
        let _ = std::fs::remove_file(m);
    }
    Ok(RecordedDto {
        studio: s.dto(),
        warnings,
    })
}

#[tauri::command]
pub async fn record_stop(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<RecordedDto> {
    let rec = state
        .recording
        .lock()
        .map_err(|_| "recording lock poisoned".to_string())?
        .take()
        .ok_or("nothing is recording")?;
    if let Ok(mut e) = state.engine.lock() {
        if e.is_timeline() {
            let _ = e.pause();
        }
    }
    if let Ok(s) = state.studio.lock() {
        let live = s.live();
        let range = live.lock().session.loop_range;
        live.set_loop(range);
    }
    let done = tauri::async_runtime::spawn_blocking(move || rec.stop()).await;
    let heard = state.monitor.lock().ok().and_then(|mut m| m.take());
    let ears = heard.map(|m| m.ears().to_vec());
    hear_again(&state, ears);
    let done = done.map_err(|e| e.to_string())??;
    if let (Some((output, late)), Some(path)) = (&done.learned, delays_path(&app)) {
        let mut all = Delays::load(&path);
        all.output.insert(output.clone(), *late);
        // only a help for later recordings: this one is placed already
        let _ = all.save(&path);
    }
    place(&state, done)
}

/// Put back the takes of a recording that a killed run never finished. Call once any recovered session has been dealt with. With
/// `discard` the work they belong to was discarded: the files are repaired and stay where they were recorded, and nothing is placed.
#[tauri::command]
pub async fn record_recover(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    discard: Option<bool>,
) -> CmdResult<Option<RecordedDto>> {
    // while a recording runs, the manifest is its own
    if state
        .recording
        .lock()
        .map_err(|_| "recording lock poisoned".to_string())?
        .is_some()
    {
        return Ok(None);
    }
    let Some(manifest) = manifest_path(&app) else {
        return Ok(None);
    };
    let discard = discard.unwrap_or(false);
    let found = tauri::async_runtime::spawn_blocking(move || {
        if discard {
            leave_takes(&manifest).map(|_| None)
        } else {
            recover_takes(&manifest)
        }
    })
    .await
    .map_err(|e| e.to_string())??;
    found.map(|done| place(&state, done)).transpose()
}

/// The application is closing: finish the files. The manifest stays, so the takes come back on the next start.
pub fn finish_on_exit(state: &AppState) {
    if let Some(rec) = state.recording.lock().ok().and_then(|mut r| r.take()) {
        let _ = rec.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::align::find;
    use crate::studio::{Op, Studio};
    use audio_output_wasapi::{open_stream, StreamOptions};

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vyom-record-app-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn clips(s: &Studio) -> Vec<(String, u64, u64, u64)> {
        s.dto()
            .tracks
            .iter()
            .flat_map(|t| {
                t.clips
                    .iter()
                    .map(|c| (t.name.clone(), c.start, c.offset, c.length))
            })
            .collect()
    }

    #[test]
    fn a_dead_input_is_told_from_a_quiet_one() {
        let mut x = vec![1e-6f32; 48_000 * 2];
        assert_eq!(dead_end(&x, 2), 0.0);
        x.extend(vec![0.0; 144_000 * 2]);
        assert_eq!(dead_end(&x, 2), 3.0);
        assert_eq!(dead_end(&[], 0), 0.0);
    }

    #[test]
    fn an_input_that_goes_quiet_is_measured_against_the_clock() {
        assert_eq!(seconds_short(100_000_000, 480_000, 48000), 0.0);
        assert_eq!(seconds_short(100_000_000, 96_000, 48000), 8.0);
        assert_eq!(
            seconds_short(10_000_000, 49_000, 48000),
            0.0,
            "a little extra is not short"
        );
    }

    #[test]
    fn a_recording_cut_off_by_a_kill_comes_back_on_its_track_and_undoes() {
        let dir = scratch("recover");
        let mut studio = Studio::new();
        studio
            .do_op(Op::AddTrack {
                name: Some("Vocal".into()),
            })
            .unwrap();
        let track = studio
            .dto()
            .tracks
            .iter()
            .find(|t| t.name == "Vocal")
            .unwrap()
            .id
            .clone();
        let file = dir.join("Vocal take 1.wav");
        let mut spec = TakeSpec::new(&file, RATE, 2);
        spec.max_file_bytes = 1000 * 8;
        let (mut feed, mut writer) = take(spec).unwrap();
        feed.push(&vec![0.25; 2 * 2500]);
        writer.pump();
        drop(feed);
        drop(writer); // never finished: the marker stays, as after a kill
        let manifest = dir.join("recording.json");
        let doc = Manifest {
            at: 480,
            takes: vec![ManifestTake {
                track: Some(track),
                name: "Vocal".into(),
                file,
            }],
            shape: None,
            places: vec![],
        };
        std::fs::write(&manifest, serde_json::to_string(&doc).unwrap()).unwrap();

        let done = recover_takes(&manifest)
            .unwrap()
            .expect("there is a recording to bring back");
        assert!(done.warnings.is_empty(), "{:?}", done.warnings);
        studio.add_takes(done.takes).unwrap();
        let v = "Vocal".to_string();
        assert_eq!(
            clips(&studio),
            vec![
                (v.clone(), 480, 0, 1000),
                (v.clone(), 1480, 0, 1000),
                (v, 2480, 0, 500)
            ]
        );
        studio.undo().unwrap();
        assert!(
            clips(&studio).is_empty(),
            "one undo step takes the whole recording off"
        );
        studio.redo().unwrap();
        assert_eq!(clips(&studio).len(), 3);

        // what came before the start is left out, also when that is more than the first file
        let mut placed = doc;
        let parts = |m: &Path| -> Vec<Vec<(u64, u64, u64)>> {
            let takes = recover_takes(m).unwrap().unwrap().takes;
            let one = |t: &Take| {
                t.parts
                    .iter()
                    .map(|p| (p.start, p.offset, p.length))
                    .collect()
            };
            takes.iter().map(one).collect()
        };
        placed.places = vec![vec![(480, 1_300)]];
        placed.write(&manifest).unwrap();
        assert_eq!(
            parts(&manifest),
            [vec![(480, 300, 700)], vec![(1_180, 0, 500)]]
        );
        // the playback stopped for 200 frames at frame 800, which is in the second file
        placed.places = vec![vec![(480, 1_300), (800, 1_820)]];
        placed.write(&manifest).unwrap();
        assert_eq!(
            parts(&manifest),
            [vec![(480, 300, 320), (800, 820, 180)], vec![(980, 0, 500)]]
        );
        assert!(recover_takes(&dir.join("none.json")).unwrap().is_none());

        // discarded: forgotten, with the audio still where it was recorded
        assert!(manifest.is_file());
        leave_takes(&manifest).unwrap();
        assert!(!manifest.exists());
        assert!(recover_takes(&manifest).unwrap().is_none());
        assert!(dir.join("Vocal take 1.wav").is_file());
        leave_takes(&manifest).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A recording of `frames` whose every sample says which frame it is, and the frames before the transport started.
    fn numbered(track: &str, start: u64, offset: u64, first: usize, frames: usize) -> Take {
        let samples = (first..first + frames).flat_map(|i| [i as f32, i as f32]);
        Take {
            track: Some(track.into()),
            name: "Vocal".into(),
            audio: crate::studio::Prepared {
                name: "Vocal".into(),
                path: format!("vocal-{first}.wav"),
                rate: RATE,
                channels: 2,
                frames: frames as u64,
                fingerprint: None,
                samples: samples.collect(),
            },
            parts: vec![Part {
                start,
                offset,
                length: frames as u64 - offset,
            }],
        }
    }

    /// A track that holds two seconds of its own audio, numbered from a million.
    fn with_a_song() -> (Studio, String) {
        let mut s = Studio::new();
        s.do_op(Op::AddTrack {
            name: Some("Vocal".into()),
        })
        .unwrap();
        let track = s
            .dto()
            .tracks
            .iter()
            .find(|t| t.name == "Vocal")
            .unwrap()
            .id
            .clone();
        s.add_takes(vec![numbered(&track, 0, 0, 1_000_000, 192_000)])
            .unwrap();
        (s, track)
    }

    /// The sample heard at a frame of the timeline.
    fn heard(s: &Studio, frame: u64) -> f32 {
        let mut out = [[0.0f32; 2]; 1];
        s.live().render(frame, &mut out);
        out[0][0]
    }

    #[test]
    fn a_punch_replaces_exactly_its_range_and_undoes_in_one_step() {
        let (mut s, track) = with_a_song();
        let before = s.dto().tracks;
        let shape = Shape::Punch {
            start: 60_000,
            end: 100_000,
        };
        // recording began at 20,000 with 500 frames caught before the transport, and in two files
        let takes = vec![
            numbered(&track, 20_000, 500, 0, 60_500),
            numbered(&track, 80_000, 0, 60_500, 50_000),
        ];
        let notes = s.add_recording(takes, 20_000, Some(shape)).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        for f in [0, 30_000, 59_000, 100_300, 191_999] {
            assert_eq!(heard(&s, f), (1_000_000 + f) as f32, "outside, at {f}");
        }
        for f in [60_000, 60_001, 79_999, 80_000, 99_999] {
            assert_eq!(heard(&s, f), (f - 20_000 + 500) as f32, "inside, at {f}");
        }
        assert!(s.dto().playlists.is_empty());
        s.undo().unwrap();
        assert_eq!(s.dto().tracks, before);

        // stopped before the range: the track is left as it was
        let notes = s
            .add_recording(
                vec![numbered(&track, 20_000, 0, 0, 30_000)],
                20_000,
                Some(shape),
            )
            .unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(s.dto().tracks, before);
    }

    /// The playback stopped for 4,000 frames at frame 70,000 of the timeline: what was caught meanwhile belongs nowhere.
    #[test]
    fn a_slip_of_the_playback_keeps_both_sides_in_place() {
        let slipped = |track: &str, at: u64| {
            let mut t = numbered(track, at, 500, 0, 150_000);
            t.parts = vec![
                Part {
                    start: at,
                    offset: 500,
                    length: 70_000 - at,
                },
                Part {
                    start: 70_000,
                    offset: 74_500 - at,
                    length: 75_500 + at,
                },
            ];
            t
        };
        let check = |s: &Studio, at: u64, f: u64| {
            let late = if f < 70_000 { 0 } else { 4_000 };
            assert_eq!(heard(s, f), (f - at + 500 + late) as f32, "at {f}");
        };
        let shapes = [
            None,
            Some(Shape::Punch {
                start: 60_000,
                end: 100_000,
            }),
            Some(Shape::Loop {
                start: 48_000,
                end: 96_000,
            }),
        ];
        for shape in shapes {
            let (mut s, track) = with_a_song();
            if shape.is_none() {
                s = Studio::new();
            }
            let at = 48_000;
            s.add_recording(vec![slipped(&track, at)], at, shape)
                .unwrap();
            if matches!(shape, Some(Shape::Loop { .. })) {
                // the whole take that plays is the second: show the first
                let first = s.dto().playlists[1].id.clone();
                s.do_op(
                    serde_json::from_value(serde_json::json!({
                        "op": "comp", "track": track, "from": first, "start": 48_000, "end": 96_000
                    }))
                    .unwrap(),
                )
                .unwrap();
            }
            for f in [60_001, 69_700, 70_300, 95_000] {
                check(&s, at, f);
            }
            // at the seam one crosses over into the other
            let mid = heard(&s, 70_000);
            assert!((22_400.0..26_600.0).contains(&mid), "{shape:?}: {mid}");
            s.undo().unwrap();
        }
    }

    #[test]
    fn each_time_round_is_a_version_and_the_best_parts_make_one() {
        let (mut s, track) = with_a_song();
        let before = s.dto();
        let (a, b) = (48_000u64, 96_000u64);
        let shape = Some(Shape::Loop { start: a, end: b });
        // two and a bit times round, the last long enough to keep
        let takes = |n| vec![numbered(&track, a, 100, n, 124_900)];
        assert!(s.add_recording(takes(0), a, shape).unwrap().is_empty());
        let names = |s: &Studio| -> Vec<(String, bool)> {
            s.dto()
                .playlists
                .iter()
                .map(|p| (p.name.clone(), p.active))
                .collect()
        };
        let v = |n: &str, on| (n.to_string(), on);
        assert_eq!(
            names(&s),
            vec![
                v("Original", false),
                v("Take 1", false),
                v("Take 2", true),
                v("Take 3", false)
            ]
        );
        let round = b - a;
        assert_eq!(
            heard(&s, 70_000),
            (100 + round + 22_000) as f32,
            "the last whole take plays"
        );
        assert_eq!(
            heard(&s, 20_000),
            1_020_000.0,
            "the rest of the track is there"
        );
        let id = |s: &Studio, n: &str| {
            s.dto()
                .playlists
                .iter()
                .find(|p| p.name == n)
                .unwrap()
                .id
                .clone()
        };
        // the first half of take 1, the end of what was there before
        let use_part = |s: &mut Studio, n: &str, start, end| {
            let from = id(s, n);
            s.do_op(Op::Comp {
                track: track.clone(),
                from,
                start,
                end,
            })
        };
        use_part(&mut s, "Take 1", 50_000, 60_000).unwrap();
        use_part(&mut s, "Original", 80_000, 90_000).unwrap();
        assert_eq!(heard(&s, 55_000), (100 + 7_000) as f32);
        assert_eq!(heard(&s, 70_000), (100 + round + 22_000) as f32);
        assert_eq!(heard(&s, 85_000), 1_085_000.0);
        assert!(
            use_part(&mut s, "Comp 1", 50_000, 60_000).is_err(),
            "it is the one playing"
        );

        // the takes are still whole: the parts went into a version of their own, one for both
        assert_eq!(names(&s).len(), 5);
        assert_eq!(names(&s)[4], v("Comp 1", true));
        let d = s.dto();
        let take2 = d.playlists.iter().find(|p| p.name == "Take 2").unwrap();
        assert_eq!(take2.clips.len(), 3, "before, the take, after");
        // it all comes back from a file
        let dir = scratch("comp");
        let file = dir.join("comp.vydsession");
        s.save(&file).unwrap();
        let mut t = Studio::new();
        t.open(&file).unwrap();
        assert_eq!(t.dto().tracks, s.dto().tracks);
        assert_eq!(t.dto().playlists, s.dto().playlists);
        let _ = std::fs::remove_dir_all(dir);

        // recording again goes on counting
        s.add_recording(takes(500_000), a, shape).unwrap();
        assert_eq!(names(&s).len(), 8);
        assert!(names(&s).contains(&v("Take 5", true)));
        for _ in 0..4 {
            s.undo().unwrap();
        }
        assert_eq!(s.dto().tracks, before.tracks);
        assert!(s.dto().playlists.is_empty());
    }

    #[test]
    fn one_time_round_is_a_plain_recording_and_too_many_are_said() {
        let (mut s, track) = with_a_song();
        let shape = Some(Shape::Loop {
            start: 0,
            end: 24_000,
        });
        s.add_recording(vec![numbered(&track, 0, 0, 0, 30_000)], 0, shape)
            .unwrap();
        assert!(
            s.dto().playlists.is_empty(),
            "the second time round had only just begun"
        );
        assert_eq!(heard(&s, 10_000), 10_000.0);
        assert_eq!(heard(&s, 30_000), 1_030_000.0);
        let notes = s
            .add_recording(vec![numbered(&track, 0, 0, 0, 24_000 * 70)], 0, shape)
            .unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(s.dto().playlists.len(), crate::studio::MAX_VERSIONS);
        assert_eq!(
            heard(&s, 10_000),
            (24_000 * 69 + 10_000) as f32,
            "the last one plays"
        );
        assert!(Shape::Loop { start: 0, end: 100 }.check(0).is_err());
        assert!(Shape::Punch {
            start: 0,
            end: 48_000
        }
        .check(10)
        .is_err());
    }

    /// The whole job, with the files written and read back by the code that records in the application.
    #[test]
    fn gate_rg11_recorded_tracks_edited_saved_and_reopened_render_identically() {
        let dir = scratch("rg11");
        let mut studio = Studio::new();
        for name in ["Vocal", "Guitar"] {
            studio
                .do_op(Op::AddTrack {
                    name: Some(name.into()),
                })
                .unwrap();
        }
        let id = |s: &Studio, name: &str| {
            let d = s.dto();
            d.tracks.iter().find(|t| t.name == name).unwrap().id.clone()
        };
        let frames = 96_000usize;
        let mut takes = Vec::new();
        for (name, step) in [("Vocal", 0.031f32), ("Guitar", 0.047)] {
            let file = dir.join(format!("{name} take 1.wav"));
            let (mut feed, writer) = take(TakeSpec::new(&file, RATE, 2)).unwrap();
            let worker = DiskWorker::start(vec![writer]).unwrap();
            let audio: Vec<f32> = (0..frames)
                .flat_map(|i| {
                    let v = 0.4 * (i as f32 * step).sin();
                    [v, -v * 0.6]
                })
                .collect();
            for block in audio.chunks(960) {
                feed.push(block);
            }
            drop(feed);
            let report = worker.stop().unwrap().remove(0);
            assert!(report.is_complete(), "{report:?}");
            assert_eq!(report.written_frames, frames as u64);
            takes.push(ManifestTake {
                track: Some(id(&studio, name)),
                name: name.into(),
                file,
            });
        }
        let manifest = dir.join("recording.json");
        std::fs::write(
            &manifest,
            serde_json::to_string(&Manifest {
                at: 4_800,
                takes,
                shape: None,
                places: vec![],
            })
            .unwrap(),
        )
        .unwrap();
        let done = recover_takes(&manifest).unwrap().expect("the takes");
        assert!(done.warnings.is_empty(), "{:?}", done.warnings);
        studio.add_takes(done.takes).unwrap();

        let render = |s: &Studio| {
            let mut out = vec![[0.0f32; 2]; 108_000];
            for (k, block) in out.chunks_mut(4_000).enumerate() {
                s.live().render(k as u64 * 4_000, block);
            }
            out
        };
        let unedited = render(&studio);
        let clip = |s: &Studio, name: &str, n: usize| {
            let d = s.dto();
            d.tracks.iter().find(|t| t.name == name).unwrap().clips[n]
                .id
                .clone()
        };
        let vocal = clip(&studio, "Vocal", 0);
        studio
            .do_op(Op::Split {
                clip: vocal.clone(),
                at: 40_000,
            })
            .unwrap();
        studio
            .do_op(Op::Fades {
                clip: vocal,
                fade_in: 2_000,
                fade_out: 1_000,
            })
            .unwrap();
        let second = clip(&studio, "Vocal", 1);
        studio
            .do_op(Op::Move {
                clip: second,
                start: 45_000,
                track: None,
            })
            .unwrap();
        let guitar = clip(&studio, "Guitar", 0);
        studio
            .do_op(Op::Gain {
                clip: guitar,
                db: -5.0,
            })
            .unwrap();
        let before = render(&studio);
        assert!(before.iter().any(|f| f[0].abs() > 0.05), "there is sound");
        assert!(before != unedited, "the edits are heard");

        let file = dir.join("work.vydsession");
        studio.save(&file).unwrap();
        let mut reopened = Studio::new();
        reopened.open(&file).unwrap();
        assert_eq!(reopened.dto().tracks, studio.dto().tracks);
        assert!(
            render(&reopened) == before,
            "the reopened work renders sample for sample the same"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The two sessions of a real-application run (frontend/scripts/record-real.mjs): the edited work as saved, and saved again
    /// after reopening. `VYOM_RG11_DIR=<folder>` holds first.vydsession and second.vydsession.
    #[test]
    #[ignore = "needs the sessions of a real-application run"]
    fn sessions_of_a_real_recording_render_identically() {
        let dir = PathBuf::from(std::env::var("VYOM_RG11_DIR").expect("set VYOM_RG11_DIR"));
        let load = |name: &str| {
            let mut s = Studio::new();
            s.open(&dir.join(name)).unwrap();
            assert!(s.dto().missing.is_empty());
            s
        };
        let (a, b) = (load("first.vydsession"), load("second.vydsession"));
        let end = a.dto().end;
        assert_eq!(end, b.dto().end);
        let (mut x, mut y) = (vec![[0.0f32; 2]; 4_800], vec![[0.0f32; 2]; 4_800]);
        let mut peak = 0.0f32;
        for at in (0..end).step_by(4_800) {
            a.live().render(at, &mut x);
            b.live().render(at, &mut y);
            assert!(x == y, "the output differs near frame {at}");
            peak = x.iter().flatten().fold(peak, |p, s| p.max(s.abs()));
        }
        println!("{end} frames, identical, peak {peak}");
        assert!(peak > 0.0, "there is sound to compare");
    }

    /// Records what the output is playing (silence, unless something else is using it) onto four tracks, through the same code
    /// the application uses. `VYOM_DEVICE=Realtek VYOM_RECORD_SECS=1800 cargo test --release -p vyomdhvani-app
    /// long_multitrack -- --ignored --nocapture`. `VYOM_RECORD_INPUT=Microphone` records the input whose name contains that
    /// instead. The recordings are deleted at the end, also when the test fails.
    #[test]
    #[ignore = "opens an audio device"]
    fn long_multitrack_recording_of_a_real_device() {
        let secs: u64 = std::env::var("VYOM_RECORD_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(20);
        let mut output = open_stream(
            StreamOptions {
                device: std::env::var("VYOM_DEVICE").ok(),
                layout: audio_types::ChannelLayout::Stereo,
                sample_rate: RATE,
                allow_engine_convert: true,
                low_latency: false,
                exclusive: false,
                raw: false,
            },
            Box::new(|out: &mut [f32]| out.fill(0.0)),
        )
        .expect("open the output");
        struct Remove(PathBuf);
        impl Drop for Remove {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = scratch("long");
        let _remove = Remove(dir.clone());
        let input = match std::env::var("VYOM_RECORD_INPUT") {
            Ok(name) => {
                let found = inputs()
                    .unwrap()
                    .into_iter()
                    .find(|i| i.name.contains(&name))
                    .expect("no input has that name");
                found.id
            }
            Err(_) => LOOPBACK.into(),
        };
        let arm = |first, channels| Arm {
            track: None,
            input: Some(input.clone()),
            first,
            channels,
        };
        let arms = vec![
            (arm(0, 2), "A".into()),
            (arm(0, 1), "B".into()),
            (arm(1, 1), "C".into()),
            (arm(0, 0), "D".into()),
        ];
        let mut rec = Recording::start(
            arms,
            0,
            &dir,
            Some(dir.join("recording.json")),
            None,
            Vec::new(),
        )
        .expect("start recording");
        println!(
            "{}: {}, exclusive buffer {:?} ms",
            rec.captures[0].device_name,
            rec.captures[0].format,
            rec.captures[0].exclusive_buffer_ms
        );
        rec.mark_start();
        let started = std::time::Instant::now();
        let mut next_report = 0;
        let mut lost = 0;
        while started.elapsed().as_secs() < secs {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let s = rec.status();
            assert!(s.takes.iter().all(|t| t.error.is_none()), "{:?}", s.takes);
            let now: u64 = s.takes.iter().map(|t| t.dropped).sum();
            if now != lost {
                println!(
                    "{:>8.1} s: {} more frames lost, capture thread had slept {:.1} ms",
                    started.elapsed().as_secs_f64(),
                    now - lost,
                    s.takes[0].late_ms
                );
                lost = now;
            }
            if started.elapsed().as_secs() >= next_report {
                println!(
                    "{:>5} s: {} frames, lost per track {:?}",
                    started.elapsed().as_secs(),
                    s.frames,
                    s.takes.iter().map(|t| t.dropped).collect::<Vec<_>>()
                );
                next_report += 300;
            }
        }
        let elapsed = started.elapsed().as_secs_f64();
        let done = rec.stop().expect("stop");
        output.stop();
        println!("{elapsed:.3} s recorded; warnings: {:?}", done.warnings);
        let lengths: Vec<u64> = done
            .takes
            .iter()
            .map(|t| t.parts.iter().map(|p| p.length).sum())
            .collect();
        println!(
            "take lengths in frames: {lengths:?} ({:.0} expected)",
            elapsed * RATE as f64
        );
        assert_eq!(lengths.len(), 4);
        assert!(
            lengths.iter().all(|&l| l == lengths[0]),
            "tracks of one input stay aligned"
        );
        assert!((lengths[0] as f64 - elapsed * RATE as f64).abs() < 0.1 * RATE as f64);
        let mut studio = Studio::new();
        studio.add_takes(done.takes).unwrap();
        assert_eq!(clips(&studio).len(), 4);
        assert!(done.warnings.is_empty(), "{:?}", done.warnings);
    }

    /// A real song is played and recorded back from the output while the computer is kept busy, and every quarter of a second of
    /// the take is looked up in the song. `VYOM_DEVICE=Realtek VYOM_SONG=<wav, 48 kHz> VYOM_RUNS=6 VYOM_BUSY=32 cargo test --release
    /// -p vyomdhvani-app dropouts_bench -- --ignored --nocapture`. Played 46 dB down.
    #[test]
    #[ignore = "opens an audio device and keeps every core busy"]
    fn dropouts_bench() {
        let var = |n: &str, or: u64| {
            let v = std::env::var(n).ok().and_then(|s| s.parse().ok());
            v.unwrap_or(or)
        };
        let (runs, busy, secs) = (
            var("VYOM_RUNS", 3),
            var("VYOM_BUSY", 0),
            var("VYOM_SECS", 10),
        );
        let song = prepare_file(&std::env::var("VYOM_SONG").expect("set VYOM_SONG")).unwrap();
        let mono = |x: &[f32], ch: usize| -> Vec<f32> {
            x.chunks_exact(ch)
                .map(|f| f.iter().sum::<f32>() / ch as f32)
                .collect()
        };
        let music = mono(&song.samples, song.channels);
        let mut studio = Studio::new();
        studio.import(vec![song], None).unwrap();
        let id = studio
            .dto()
            .tracks
            .iter()
            .find(|t| t.kind == session_model::TrackKind::Audio)
            .unwrap()
            .id
            .clone();
        studio
            .do_op(
                serde_json::from_value(serde_json::json!({"op":"setTrack","id":id,"gainDb":-46}))
                    .unwrap(),
            )
            .unwrap();
        let mut engine = audio_engine::Engine::new(audio_engine::SinkKind::Device(
            std::env::var("VYOM_DEVICE").ok(),
        ));
        engine.load_timeline(studio.live()).unwrap();
        let quit = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let load: Vec<_> = (0..busy)
            .map(|_| {
                let q = quit.clone();
                std::thread::spawn(move || {
                    let mut v = vec![1u64; 1 << 18];
                    while !q.load(Ordering::Relaxed) {
                        for i in 0..v.len() {
                            v[i] = v[(i * 7919) & 0x3ffff]
                                .wrapping_mul(6364136223846793005)
                                .wrapping_add(i as u64);
                        }
                    }
                })
            })
            .collect();
        let dir = scratch("dropouts");
        let at = var("VYOM_AT", 20) * RATE as u64;
        for run in 0..runs {
            let arm = Arm {
                track: None,
                input: Some(LOOPBACK.into()),
                first: 0,
                channels: 2,
            };
            let mut rec =
                Recording::start(vec![(arm, "A".into())], at, &dir, None, None, vec![]).unwrap();
            let _ = engine.pause();
            engine.seek(at as f64 / RATE as f64).unwrap();
            rec.follow(
                engine.tap().and_then(|t| Follow::start(t).ok()),
                Delays::default(),
            );
            let under = engine.status().unwrap().underruns;
            engine.play().unwrap();
            rec.mark_start();
            // where the take would go if the application were killed then
            let mut live = Vec::new();
            for k in 1..=secs * 10 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                rec.status();
                if k % 10 == 0 {
                    let now = rec.follow.as_ref().unwrap().readings();
                    live.push((now.len(), rec.places(&now, None).remove(0)));
                }
            }
            let readings = rec.follow.as_ref().unwrap().readings();
            let dropped = rec.takes[0].stats.dropped_frames();
            let stamps = rec.stamps[0].1.clone();
            let under = engine.status().unwrap().underruns - under;
            let _ = engine.pause();
            let done = rec.stop().unwrap();
            println!(
                "run {run}: lost {dropped} frames, underruns {under}, parts {:?}, warnings {:?}",
                done.takes.iter().map(|t| &t.parts).collect::<Vec<_>>(),
                done.warnings
            );
            for (k, (n, p)) in live.iter().enumerate() {
                let p: Vec<_> = p
                    .iter()
                    .map(|(t, f)| {
                        let t = (*t - at) as f64;
                        format!("{:.2}:{:.1}", t / 48e3, (*f as f64 - t) / 48.0)
                    })
                    .collect();
                println!("   after {} s, {n} readings: {}", k + 1, p.join(" "));
            }
            let base = readings.first().map_or(0.0, |r| r.heard - r.timeline);
            println!(
                "   readings {:?}",
                readings
                    .iter()
                    .map(|r| format!(
                        "{}/{:.2}:{:+.1}",
                        r.run,
                        r.timeline,
                        (r.heard - r.timeline - base) * 1e3
                    ))
                    .collect::<Vec<_>>()
            );
            let mut last = f64::NAN;
            for (t, z) in &stamps.seen {
                if last.is_nan() || (z - last).abs() > 0.004 {
                    println!(
                        "   stamp at {:.2}: zero {:+.1} ms",
                        t - stamps.seen[0].0,
                        (z - stamps.seen[0].1) * 1e3
                    );
                    last = *z;
                }
            }
            let (mut shown, mut worst, mut silent) = (String::new(), 0.0f64, 0);
            // the take as it is on the timeline
            let mut whole: Vec<f32> = Vec::new();
            for t in &done.takes {
                let x = mono(&t.audio.samples, t.audio.channels);
                for p in &t.parts {
                    whole.resize((p.start - at) as usize, 0.0);
                    whole.extend(&x[p.offset as usize..(p.offset + p.length) as usize]);
                }
            }
            for (k, x) in whole.chunks_exact(12_000).enumerate() {
                let from = at + k as u64 * 12_000;
                if x.iter().all(|s| *s == 0.0) {
                    silent += 1;
                    shown += " silent";
                    continue;
                }
                let a = from as usize - 24_000;
                match find(x, &music[a..(a + 60_000).min(music.len())]) {
                    Some(j) => {
                        let late = (24_000.0 - j as f64) / 48.0;
                        worst = worst.max(late.abs());
                        shown += &format!(" {late:.1}");
                    }
                    None => shown += " ?",
                }
            }
            println!("   off, ms, each 250 ms:{shown}\n   worst {worst:.1} ms, {silent} silent");
        }
        quit.store(true, Ordering::Relaxed);
        load.into_iter().for_each(|l| l.join().unwrap());
        drop(engine);
        let _ = std::fs::remove_dir_all(dir);
    }
}
