//! Recording to disk (ENG-05): captured audio goes through a lock-free ring to a disk worker that writes WAV files.
//!
//! [`take`] makes the two ends of one take. The [`Feed`] belongs to the capture thread: pushing into it never allocates, locks,
//! waits or touches a file. The [`TakeWriter`] belongs to the [`DiskWorker`] thread, which is separate from the render and
//! playback threads.
//!
//! If the disk falls behind for longer than the ring holds, the frames that do not fit are replaced by silence of the same
//! length, so everything after them stays at its true position, and they are counted in [`Stats::dropped_frames`]. Nothing is
//! dropped quietly. Input the device itself loses is kept in place the same way (see [`Feed::glitch`]).
//!
//! A take longer than one file may hold continues in `name-002.wav`, `name-003.wav`, ... with no frame lost or repeated between
//! them. While a file is being written it has a `.rec` marker beside it; [`recover`] finds the markers left by a run that was
//! killed and repairs those files, keeping every whole frame that reached the file system.

use audio_encode::{header_bytes, push_sample, Dither, WavFormat, HEADER_LEN, MAX_DATA_BYTES};
use rtrb::{Consumer, Producer, RingBuffer};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Frames moved from the ring to the file in one step.
const CHUNK_FRAMES: usize = 8192;
const MARKER_EXT: &str = "rec";

#[derive(Clone, Debug)]
pub struct TakeSpec {
    /// The first file of the take. It is never overwritten: [`take`] fails if it exists.
    pub path: PathBuf,
    pub sample_rate: u32,
    pub channels: u16,
    /// Windows speaker mask, 0 for none.
    pub channel_mask: u32,
    pub format: WavFormat,
    /// Audio bytes per file before the take continues in the next one.
    pub max_file_bytes: u64,
    /// How long the disk may stall before frames are lost.
    pub buffer_seconds: f32,
}

impl TakeSpec {
    /// 32-bit float (exactly what was captured), 2 GiB files, ten seconds of buffer.
    pub fn new(path: impl Into<PathBuf>, sample_rate: u32, channels: u16) -> Self {
        Self {
            path: path.into(),
            sample_rate,
            channels,
            channel_mask: 0,
            format: WavFormat::Float32,
            max_file_bytes: 2 << 30,
            buffer_seconds: 10.0,
        }
    }

    fn frame_bytes(&self) -> u64 {
        self.channels as u64 * self.format.bytes_per_sample() as u64
    }
}

/// Counters of one take, readable from any thread while it records.
#[derive(Default)]
pub struct Stats {
    captured: AtomicU64,
    dropped: AtomicU64,
    written: AtomicU64,
    glitches: AtomicU64,
    /// Silence still owed when the feed closed: the writer appends it.
    tail: AtomicU64,
    failed: AtomicBool,
    error: Mutex<Option<String>>,
}

impl Stats {
    /// Length of the take so far: frames delivered, plus those the device lost.
    pub fn captured_frames(&self) -> u64 {
        self.captured.load(Ordering::Acquire)
    }
    /// Frames replaced by silence, because the disk did not keep up or the device lost them.
    pub fn dropped_frames(&self) -> u64 {
        self.dropped.load(Ordering::Acquire)
    }
    /// Frames now in the files.
    pub fn written_frames(&self) -> u64 {
        self.written.load(Ordering::Acquire)
    }
    /// Breaks in the input reported by the device.
    pub fn glitches(&self) -> u64 {
        self.glitches.load(Ordering::Acquire)
    }
    /// Why writing stopped, if it did.
    pub fn error(&self) -> Option<String> {
        if !self.failed.load(Ordering::Acquire) {
            return None;
        }
        self.error.lock().ok().and_then(|e| e.clone())
    }
    fn fail(&self, what: String) {
        if let Ok(mut e) = self.error.lock() {
            e.get_or_insert(what);
        }
        self.failed.store(true, Ordering::Release);
    }
}

/// The capture thread's end of a take.
pub struct Feed {
    ring: Producer<f32>,
    channels: usize,
    /// Frames of silence still to be put in the ring in place of dropped audio.
    owed: u64,
    stats: Arc<Stats>,
}

impl Feed {
    /// Interleaved samples, whole frames. Never blocks and never allocates.
    pub fn push(&mut self, samples: &[f32]) {
        let frames = samples.len() / self.channels;
        self.stats
            .captured
            .fetch_add(frames as u64, Ordering::AcqRel);
        self.pay();
        let n = frames * self.channels;
        if self.owed == 0 && self.ring.slots() >= n {
            if let Ok(chunk) = self.ring.write_chunk_uninit(n) {
                chunk.fill_from_iter(samples[..n].iter().copied());
                return;
            }
        }
        self.lose(frames as u64);
    }

    /// `frames` of digital silence, for packets the device marks as silent.
    pub fn push_silence(&mut self, frames: usize) {
        self.stats
            .captured
            .fetch_add(frames as u64, Ordering::AcqRel);
        self.pay();
        let n = frames * self.channels;
        if self.owed == 0 && self.ring.slots() >= n {
            if let Ok(chunk) = self.ring.write_chunk_uninit(n) {
                chunk.fill_from_iter(std::iter::repeat_n(0.0, n));
                return;
            }
        }
        self.lose(frames as u64);
    }

    /// The device reported a break in its input in which `lost_frames` never arrived. Their place is kept with silence and
    /// they count as dropped.
    pub fn glitch(&mut self, lost_frames: u64) {
        self.stats.glitches.fetch_add(1, Ordering::AcqRel);
        self.stats.captured.fetch_add(lost_frames, Ordering::AcqRel);
        self.lose(lost_frames);
        self.pay();
    }

    fn lose(&mut self, frames: u64) {
        self.owed += frames;
        self.stats.dropped.fetch_add(frames, Ordering::AcqRel);
    }

    fn pay(&mut self) {
        if self.owed == 0 {
            return;
        }
        let frames = self.owed.min((self.ring.slots() / self.channels) as u64);
        let n = frames as usize * self.channels;
        if let Ok(chunk) = self.ring.write_chunk_uninit(n) {
            chunk.fill_from_iter(std::iter::repeat_n(0.0, n));
            self.owed -= frames;
        }
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.stats.tail.store(self.owed, Ordering::Release);
    }
}

/// One file of a take, open for writing.
struct Segment {
    file: File,
    path: PathBuf,
    frames: u64,
    /// Held locked while the file is being written, so that recovery leaves it alone.
    marker: File,
}

fn marker_of(wav: &Path) -> PathBuf {
    let mut m = wav.as_os_str().to_os_string();
    m.push(".");
    m.push(MARKER_EXT);
    PathBuf::from(m)
}

/// The path of file `index` (from 0) of the take whose first file is `first`.
pub fn segment_path(first: &Path, index: usize) -> PathBuf {
    if index == 0 {
        return first.to_path_buf();
    }
    let stem = first
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = first
        .extension()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "wav".into());
    first.with_file_name(format!("{stem}-{:03}.{ext}", index + 1))
}

fn write_header(f: &mut File, spec: &TakeSpec, frames: u64) -> io::Result<()> {
    let data = (frames * spec.frame_bytes()) as u32;
    f.seek(SeekFrom::Start(0))?;
    f.write_all(&header_bytes(
        spec.channel_mask,
        spec.channels,
        spec.sample_rate,
        spec.format,
        data,
    ))?;
    f.seek(SeekFrom::Start(HEADER_LEN as u64 + data as u64))?;
    Ok(())
}

impl Segment {
    fn create(spec: &TakeSpec, index: usize) -> io::Result<Self> {
        let path = segment_path(&spec.path, index);
        if path.exists() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} already exists", path.display()),
            ));
        }
        // marker first: a file without audio is harmless, audio without a marker would not be found again
        let marker = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(marker_of(&path))?;
        marker
            .try_lock()
            .map_err(|e| io::Error::other(format!("{} is in use: {e}", path.display())))?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        write_header(&mut file, spec, 0)?;
        Ok(Self {
            file,
            path,
            frames: 0,
            marker,
        })
    }

    /// Make the header state what is in the file, put it on the disk and remove the marker.
    fn close(mut self, spec: &TakeSpec) -> io::Result<PathBuf> {
        // a write that failed part way may have left a partial frame
        self.file
            .set_len(HEADER_LEN as u64 + self.frames * spec.frame_bytes())?;
        write_header(&mut self.file, spec, self.frames)?;
        self.file.sync_all()?;
        let marker = marker_of(&self.path);
        drop(self.marker);
        std::fs::remove_file(marker)?;
        Ok(self.path)
    }
}

/// What a finished take left behind.
#[derive(Clone, Debug)]
pub struct TakeReport {
    /// The files of the take, in order.
    pub files: Vec<PathBuf>,
    pub captured_frames: u64,
    pub written_frames: u64,
    pub dropped_frames: u64,
    pub glitches: u64,
    pub error: Option<String>,
}

impl TakeReport {
    /// Every captured frame is in the files as it was captured.
    pub fn is_complete(&self) -> bool {
        self.error.is_none()
            && self.dropped_frames == 0
            && self.written_frames == self.captured_frames
    }
}

/// The disk worker's end of a take.
pub struct TakeWriter {
    spec: TakeSpec,
    ring: Consumer<f32>,
    segment: Option<Segment>,
    index: usize,
    files: Vec<PathBuf>,
    bytes: Vec<u8>,
    dither: Dither,
    /// Frames written since the header was last brought up to date, and since the last flush to the device.
    unstated: u64,
    unsynced: u64,
    stats: Arc<Stats>,
}

/// Make the two ends of a take and create its first file.
pub fn take(spec: TakeSpec) -> io::Result<(Feed, TakeWriter)> {
    let invalid = |m: &str| Err(io::Error::new(io::ErrorKind::InvalidInput, m.to_string()));
    if spec.channels == 0 || spec.sample_rate == 0 {
        return invalid("a take needs at least one channel and a sample rate");
    }
    if spec.max_file_bytes < spec.frame_bytes() || spec.max_file_bytes > MAX_DATA_BYTES {
        return invalid("the file size limit must hold a frame and stay within a WAV file");
    }
    let samples =
        (spec.buffer_seconds as f64 * spec.sample_rate as f64) as usize * spec.channels as usize;
    if samples == 0 {
        return invalid("the buffer is empty");
    }
    let (producer, consumer) = RingBuffer::new(samples);
    let stats = Arc::new(Stats::default());
    let segment = Segment::create(&spec, 0)?;
    let feed = Feed {
        ring: producer,
        channels: spec.channels as usize,
        owed: 0,
        stats: stats.clone(),
    };
    let writer = TakeWriter {
        files: vec![segment.path.clone()],
        segment: Some(segment),
        index: 0,
        bytes: Vec::with_capacity(CHUNK_FRAMES * spec.frame_bytes() as usize),
        dither: Dither::default(),
        unstated: 0,
        unsynced: 0,
        ring: consumer,
        stats,
        spec,
    };
    Ok((feed, writer))
}

impl TakeWriter {
    pub fn stats(&self) -> Arc<Stats> {
        self.stats.clone()
    }

    /// Move everything waiting in the ring to disk. After a write error the audio is discarded, so the capture side keeps
    /// running, and the error stays in [`Stats::error`].
    pub fn pump(&mut self) {
        let ch = self.spec.channels as usize;
        loop {
            let frames = (self.ring.slots() / ch).min(CHUNK_FRAMES);
            if frames == 0 {
                break;
            }
            let Ok(chunk) = self.ring.read_chunk(frames * ch) else {
                break;
            };
            let (a, b) = chunk.as_slices();
            self.bytes.clear();
            if self.stats.error().is_none() {
                for &s in a.iter().chain(b) {
                    push_sample(&mut self.bytes, s, self.spec.format, &mut self.dither);
                }
            }
            chunk.commit_all();
            if let Err(e) = self.store(frames as u64) {
                self.stats.fail(format!("cannot write the recording: {e}"));
            }
        }
    }

    /// Write the encoded frames in `bytes`, moving to the next file where the current one is full.
    fn store(&mut self, frames: u64) -> io::Result<()> {
        if self.stats.error().is_some() {
            return Ok(());
        }
        let frame = self.spec.frame_bytes();
        let per_file = self.spec.max_file_bytes / frame;
        let mut done = 0;
        while done < frames {
            if self.segment.as_ref().is_some_and(|s| s.frames >= per_file) {
                // open the next file before closing this one, so there is always a marker while recording
                let next = Segment::create(&self.spec, self.index + 1)?;
                self.index += 1;
                self.files.push(next.path.clone());
                if let Some(full) = self.segment.replace(next) {
                    full.close(&self.spec)?;
                }
            }
            let Some(seg) = self.segment.as_mut() else {
                break;
            };
            let n = (frames - done).min(per_file - seg.frames);
            seg.file
                .write_all(&self.bytes[(done * frame) as usize..((done + n) * frame) as usize])?;
            seg.frames += n;
            done += n;
            self.stats.written.fetch_add(n, Ordering::AcqRel);
            self.unstated += n;
            self.unsynced += n;
        }
        let rate = self.spec.sample_rate as u64;
        if let Some(seg) = self.segment.as_mut() {
            // once a second the header catches up, so another program can read a take still being recorded
            if self.unstated >= rate {
                write_header(&mut seg.file, &self.spec, seg.frames)?;
                self.unstated = 0;
            }
            // every five seconds the data is forced to the device, which bounds what a power cut can lose
            if self.unsynced >= 5 * rate {
                seg.file.sync_data()?;
                self.unsynced = 0;
            }
        }
        Ok(())
    }

    /// Drain the ring, close the files and report. Drop the [`Feed`] first.
    pub fn finish(mut self) -> TakeReport {
        self.pump();
        let mut tail = self.stats.tail.swap(0, Ordering::AcqRel);
        while tail > 0 && self.stats.error().is_none() {
            let n = tail.min(CHUNK_FRAMES as u64);
            self.bytes.clear();
            self.bytes.resize((n * self.spec.frame_bytes()) as usize, 0);
            if let Err(e) = self.store(n) {
                self.stats.fail(format!("cannot write the recording: {e}"));
            }
            tail -= n;
        }
        if let Some(seg) = self.segment.take() {
            if let Err(e) = seg.close(&self.spec) {
                self.stats.fail(format!("cannot close the recording: {e}"));
            }
        }
        TakeReport {
            files: self.files,
            captured_frames: self.stats.captured_frames(),
            written_frames: self.stats.written_frames(),
            dropped_frames: self.stats.dropped_frames(),
            glitches: self.stats.glitches(),
            error: self.stats.error(),
        }
    }
}

/// The thread that writes every take being recorded.
pub struct DiskWorker {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<Vec<TakeReport>>>,
}

impl DiskWorker {
    pub fn start(mut writers: Vec<TakeWriter>) -> io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let join = std::thread::Builder::new()
            .name("record-disk".into())
            .spawn(move || {
                while !flag.load(Ordering::Acquire) {
                    writers.iter_mut().for_each(TakeWriter::pump);
                    std::thread::sleep(Duration::from_millis(10));
                }
                writers.into_iter().map(TakeWriter::finish).collect()
            })?;
        Ok(Self {
            stop,
            join: Some(join),
        })
    }

    /// Close every take and report, in the order given to [`DiskWorker::start`]. Stop the capture streams first.
    pub fn stop(mut self) -> Result<Vec<TakeReport>, String> {
        self.stop.store(true, Ordering::Release);
        match self.join.take() {
            Some(j) => j
                .join()
                .map_err(|_| "the recording disk worker stopped unexpectedly".to_string()),
            None => Ok(Vec::new()),
        }
    }
}

impl Drop for DiskWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

/// A file that a killed run was recording, repaired.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovered {
    pub path: PathBuf,
    pub frames: u64,
    pub sample_rate: u32,
    pub channels: u16,
}

/// What [`recover`] found.
#[derive(Debug, Default)]
pub struct Recovery {
    pub recovered: Vec<Recovered>,
    /// Files left exactly as they were, with their marker, and why.
    pub failed: Vec<(PathBuf, String)>,
}

/// Repair the files in `dir` whose recording never finished. Files being recorded right now are skipped.
pub fn recover(dir: &Path) -> io::Result<Recovery> {
    let mut out = Recovery::default();
    for entry in std::fs::read_dir(dir)? {
        let marker = entry?.path();
        if marker.extension().is_none_or(|e| e != MARKER_EXT) {
            continue;
        }
        let wav = marker.with_extension("");
        let held = match OpenOptions::new().write(true).open(&marker) {
            Ok(f) => f,
            Err(e) => {
                out.failed.push((wav, e.to_string()));
                continue;
            }
        };
        if held.try_lock().is_err() {
            continue;
        }
        match repair(&wav) {
            Ok(found) => {
                drop(held);
                if let Err(e) = std::fs::remove_file(&marker) {
                    out.failed.push((wav, e.to_string()));
                }
                out.recovered.extend(found);
            }
            Err(e) => out.failed.push((wav, e.to_string())),
        }
    }
    out.recovered.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// Make the header of a WAV file written by this crate agree with its length. None if there was no audio to keep.
fn repair(wav: &Path) -> io::Result<Option<Recovered>> {
    let mut f = match OpenOptions::new().read(true).write(true).open(wav) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let len = f.metadata()?.len();
    if len <= HEADER_LEN as u64 {
        // killed before any audio reached the file
        drop(f);
        std::fs::remove_file(wav)?;
        return Ok(None);
    }
    let mut h = [0u8; HEADER_LEN];
    f.read_exact(&mut h)?;
    let channels = u16::from_le_bytes([h[22], h[23]]);
    let rate = u32::from_le_bytes([h[24], h[25], h[26], h[27]]);
    let block = u16::from_le_bytes([h[32], h[33]]) as u64;
    if &h[0..4] != b"RIFF"
        || &h[8..12] != b"WAVE"
        || &h[60..64] != b"data"
        || channels == 0
        || block == 0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a recording made by this application",
        ));
    }
    let frames = (len - HEADER_LEN as u64).min(MAX_DATA_BYTES) / block;
    let data = frames * block;
    f.set_len(HEADER_LEN as u64 + data)?;
    f.seek(SeekFrom::Start(4))?;
    f.write_all(&(60 + data as u32).to_le_bytes())?;
    f.seek(SeekFrom::Start(64))?;
    f.write_all(&(data as u32).to_le_bytes())?;
    f.sync_all()?;
    Ok(Some(Recovered {
        path: wav.to_path_buf(),
        frames,
        sample_rate: rate,
        channels,
    }))
}
