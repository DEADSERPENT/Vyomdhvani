//! Recording onto the studio's timeline (F07-001, F07-002, ENG-05).
//!
//! Each armed track takes one or more channels of one input. There is one capture stream per input device, and one take per
//! track written by the disk worker of `audio-record`. When recording stops the takes are read back and put on their tracks as
//! one undo step. While a recording runs, a small manifest says what it was for, so a run that was killed gets its takes back
//! on the next start.

use crate::state::AppState;
use crate::studio::{prepare_file, StudioDto, Take, RATE};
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

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Manifest {
    at: u64,
    takes: Vec<ManifestTake>,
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
}

pub struct Recording {
    at: u64,
    /// When the transport was started, on the capture clock.
    began: u64,
    captures: Vec<CaptureHandle>,
    /// Capture time of the first frame of each stream (0 until it arrives).
    first_frame: Vec<Arc<AtomicU64>>,
    takes: Vec<Running>,
    worker: DiskWorker,
    manifest: Option<PathBuf>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TakeStatus {
    pub track: Option<String>,
    pub peak: f32,
    pub dropped: u64,
    /// How long the capture thread had slept when input was lost, in milliseconds (0 while nothing is lost).
    pub late_ms: f32,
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
        }
        lane.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
    }
}

/// How much less audio arrived than the time that passed (100 ns units), in seconds.
fn seconds_short(elapsed_100ns: u64, frames: u64, rate: u32) -> f64 {
    (elapsed_100ns as f64 / 1e7 - frames as f64 / rate.max(1) as f64).max(0.0)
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
    /// Open the inputs and start writing. `arms` carry the name each take is filed under.
    pub fn start(
        arms: Vec<(Arm, String)>,
        at: u64,
        dir: &Path,
        manifest: Option<PathBuf>,
    ) -> CmdResult<Self> {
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
        let mut takes = Vec::new();
        let mut writers: Vec<TakeWriter> = Vec::new();
        for (input, group) in by_input {
            let first = Arc::new(AtomicU64::new(0));
            let seen = first.clone();
            let (tx, rx) = mpsc::channel::<(Running, TakeWriter)>();
            let index = captures.len();
            let capture = open_capture_stream(
                source_of(&input),
                Box::new(move |format| {
                    let channels = format.channels as usize;
                    let mut lanes = Vec::new();
                    for (arm, name, path) in group {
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
                        };
                        tx.send((running, writer)).map_err(|e| e.to_string())?;
                        lanes.push(Lane {
                            feed,
                            first: start,
                            count,
                            peak,
                            late_at_loss,
                        });
                    }
                    let mut scratch = vec![0.0f32; format.sample_rate as usize * channels];
                    Ok(Box::new(move |p: CapturePacket<'_>| {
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
            captures.push(capture);
            first_frame.push(first);
        }
        if let Some(m) = &manifest {
            let doc = Manifest {
                at,
                takes: takes.iter().map(|t| t.plan.clone()).collect(),
            };
            let text = serde_json::to_string(&doc).map_err(|e| e.to_string())?;
            std::fs::write(m, text).map_err(|e| format!("cannot write {}: {e}", m.display()))?;
        }
        let worker =
            DiskWorker::start(writers).map_err(|e| format!("cannot start the disk worker: {e}"))?;
        Ok(Self {
            at,
            began: qpc_now_100ns(),
            captures,
            first_frame,
            takes,
            worker,
            manifest,
        })
    }

    /// The transport starts now: audio captured before this moment is left out of the clips.
    pub fn mark_start(&mut self) {
        self.began = qpc_now_100ns();
    }

    pub fn status(&self) -> RecordStatus {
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
        let reports = self.worker.stop()?;
        let mut takes = Vec::new();
        for (running, report) in self.takes.iter().zip(reports) {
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
            let skip = if first == 0 {
                0
            } else {
                (self.began.saturating_sub(first) as u128 * RATE as u128 / 10_000_000) as u64
            };
            read_files(
                &running.plan,
                &report.files,
                self.at,
                skip,
                &mut takes,
                &mut warnings,
            );
        }
        Ok(Finished {
            takes,
            warnings,
            manifest: self.manifest,
        })
    }
}

/// Recorded audio read back from disk. The manifest is removed only once it is on the timeline.
pub struct Finished {
    pub takes: Vec<Take>,
    pub warnings: Vec<String>,
    pub manifest: Option<PathBuf>,
}

/// Read a take's files and place them one after another, leaving out the first `skip` frames.
fn read_files(
    plan: &ManifestTake,
    files: &[PathBuf],
    at: u64,
    mut skip: u64,
    takes: &mut Vec<Take>,
    warnings: &mut Vec<String>,
) {
    let mut start = at;
    for file in files {
        // a file with no audio in it (stopped at once) has nothing to place
        if std::fs::metadata(file).is_ok_and(|m| m.len() <= audio_encode::HEADER_LEN as u64) {
            continue;
        }
        match prepare_file(&file.to_string_lossy()) {
            Ok(audio) => {
                let length = audio.samples.len() as u64 / audio.channels.max(1) as u64;
                let offset = skip.min(length);
                skip -= offset;
                if length > offset {
                    takes.push(Take {
                        track: plan.track.clone(),
                        name: plan.name.clone(),
                        audio,
                        start,
                        offset,
                    });
                    start += length - offset;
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
    for plan in &doc.takes {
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
        read_files(plan, &files, doc.at, 0, &mut takes, &mut warnings);
    }
    Ok(Some(Finished {
        takes,
        warnings,
        manifest: Some(manifest.to_path_buf()),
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

/// Start recording at frame `at`, and play the rest of the work from there so it can be heard while recording.
#[tauri::command]
pub async fn record_start(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    arms: Vec<Arm>,
    at: u64,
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
    let mut rec = Recording::start(named, at, &dir, data)?;
    // hearing the other tracks is wanted but not required: a recording goes ahead without it
    if let Ok(mut e) = state.engine.lock() {
        let has_audio = live
            .lock()
            .session
            .tracks
            .iter()
            .any(|t| !t.clips.is_empty());
        if has_audio && (e.is_timeline() || e.load_timeline(live.clone()).is_ok()) {
            let _ = e.seek(at as f64 / RATE as f64);
            let _ = e.play();
        }
    }
    rec.mark_start();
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
        .as_ref()
        .map(Recording::status))
}

fn place(state: &AppState, done: Finished) -> CmdResult<RecordedDto> {
    let mut s = state
        .studio
        .lock()
        .map_err(|_| "studio lock poisoned".to_string())?;
    let warnings = done.warnings;
    if !done.takes.is_empty() {
        s.add_takes(done.takes)?;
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
pub async fn record_stop(state: State<'_, AppState>) -> CmdResult<RecordedDto> {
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
    let done = tauri::async_runtime::spawn_blocking(move || rec.stop())
        .await
        .map_err(|e| e.to_string())??;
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
            serde_json::to_string(&Manifest { at: 4_800, takes }).unwrap(),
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
        let mut rec = Recording::start(arms, 0, &dir, Some(dir.join("recording.json")))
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
            .map(|t| t.audio.samples.len() as u64 / t.audio.channels as u64 - t.offset)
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
}
