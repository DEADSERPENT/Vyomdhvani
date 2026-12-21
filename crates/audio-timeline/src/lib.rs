//! The multitrack timeline renderer (M2, REC-01, ENG-12): turns a session's tracks and clips into audio.
//!
//! The same code serves live playback and offline export, and every sample is computed from its absolute timeline frame, so
//! rendering a span in one piece or in many blocks gives bit-identical output (RG-05, RG-11). Clips only read their media;
//! nothing here writes to a source.
//!
//! Signal path: clip (gain, fades) -> track (gain, pan, mute and solo, automation) -> its output bus or the
//! master, with sends to buses before or after the fader. Output is stereo.

use session_model::{Clip, Curve, Lane, Session, Track, TrackKind};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

/// The loudest sample each track has delivered since the levels were last taken, by track id (linear, after its fader and pan).
pub type Levels = Mutex<HashMap<String, f32>>;

/// Where clip audio comes from. Frames are at the session rate, as stereo pairs.
pub trait MediaSource {
    /// Fill `out` with the media's frames from `from`; frames past its end are left as silence. Returns how many were real.
    fn read(&self, media: &str, from: u64, out: &mut [[f32; 2]]) -> usize;
}

/// Audio held in memory: used by tests and by files that have been loaded.
#[derive(Default)]
pub struct MemoryMedia {
    audio: HashMap<String, Vec<[f32; 2]>>,
}

impl MemoryMedia {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add interleaved samples with `channels` channels already at the session rate. Mono plays on both sides; more than
    /// two channels play the first two.
    pub fn insert(&mut self, id: &str, channels: usize, interleaved: &[f32]) {
        let ch = channels.max(1);
        let frames = interleaved.chunks_exact(ch).map(|f| if ch == 1 { [f[0], f[0]] } else { [f[0], f[1]] }).collect();
        self.audio.insert(id.to_string(), frames);
    }

    pub fn frames(&self, id: &str) -> Option<u64> {
        self.audio.get(id).map(|v| v.len() as u64)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.audio.contains_key(id)
    }

    /// Lowest and highest sample (both sides together) in each of `buckets` equal parts of frames `[from, to)`, as
    /// `min, max` pairs: what a waveform is drawn from. Frames past the end of the audio read as silence.
    pub fn peaks(&self, id: &str, from: u64, to: u64, buckets: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; buckets * 2];
        let Some(a) = self.audio.get(id) else { return out };
        if to <= from || buckets == 0 {
            return out;
        }
        let span = (to - from) as f64;
        for b in 0..buckets {
            let lo = from + (span * b as f64 / buckets as f64) as u64;
            let hi = (from + (span * (b + 1) as f64 / buckets as f64) as u64).max(lo + 1);
            if lo as usize >= a.len() {
                break;
            }
            let hi = (hi as usize).min(a.len());
            // a very wide bucket is sampled, not read to the last frame: the shape is the same to the eye
            let step = ((hi - lo as usize) / 4096).max(1);
            let (mut mn, mut mx) = (f32::MAX, f32::MIN);
            let mut i = lo as usize;
            while i < hi {
                let f = a[i];
                mn = mn.min(f[0]).min(f[1]);
                mx = mx.max(f[0]).max(f[1]);
                i += step;
            }
            out[b * 2] = mn.min(0.0);
            out[b * 2 + 1] = mx.max(0.0);
        }
        out
    }
}

impl MediaSource for MemoryMedia {
    fn read(&self, media: &str, from: u64, out: &mut [[f32; 2]]) -> usize {
        out.fill([0.0; 2]);
        let Some(a) = self.audio.get(media) else { return 0 };
        let from = from as usize;
        if from >= a.len() {
            return 0;
        }
        let n = out.len().min(a.len() - from);
        out[..n].copy_from_slice(&a[from..from + n]);
        n
    }
}

/// Load every media file of a session, converted to the session's rate. Files that cannot be read are returned by id so the
/// interface can offer to relink them; the rest still play.
pub fn load_media(s: &Session, base: Option<&Path>) -> (MemoryMedia, Vec<(String, String)>) {
    let mut mem = MemoryMedia::new();
    let mut failed = Vec::new();
    let status: HashMap<String, session_model::media::Status> = session_model::media::check(s, base).into_iter().collect();
    for m in &s.media {
        let found = match status.get(&m.id) {
            Some(session_model::media::Status::Found) => Some(std::path::PathBuf::from(&m.path)),
            Some(session_model::media::Status::FoundRelative(p)) => Some(p.clone()),
            _ => None,
        };
        let result = found
            .ok_or_else(|| "the file is missing or is not the one the session was made with".to_string())
            .and_then(|p| audio_decode::decode_file(&p).map(|(b, _)| b).map_err(|e| e.to_string()))
            .and_then(|b| if b.spec.sample_rate == s.sample_rate { Ok(b) } else { audio_resample::resample_buffer(&b, s.sample_rate) });
        match result {
            Ok(b) => mem.insert(&m.id, b.spec.channels, &b.samples),
            Err(e) => failed.push((m.id.clone(), e)),
        }
    }
    (mem, failed)
}

// ------------------------------------------------------------------------------------------------ automation

fn lane_value(lane: &Lane, frame: u64) -> f64 {
    let p = &lane.points;
    if p.is_empty() {
        return 0.0;
    }
    let i = p.partition_point(|x| x.frame <= frame);
    if i == 0 {
        return p[0].value;
    }
    if i == p.len() {
        return p[i - 1].value;
    }
    let (a, b) = (&p[i - 1], &p[i]);
    let t = (frame - a.frame) as f64 / (b.frame - a.frame).max(1) as f64;
    match a.curve {
        Curve::Step => a.value,
        Curve::Linear => a.value + (b.value - a.value) * t,
        Curve::Smooth => a.value + (b.value - a.value) * t * t * (3.0 - 2.0 * t),
    }
}

/// A track's controls at one frame, after automation.
#[derive(Clone, Copy, Debug)]
struct Controls {
    gain: f32,
    pan: f32,
    muted: bool,
}

struct TrackLanes<'a> {
    gain: Option<&'a Lane>,
    pan: Option<&'a Lane>,
    mute: Option<&'a Lane>,
}

impl TrackLanes<'_> {
    fn at(&self, t: &Track, frame: u64) -> Controls {
        let db = self.gain.map(|l| lane_value(l, frame)).unwrap_or(t.gain_db);
        let pan = self.pan.map(|l| lane_value(l, frame)).unwrap_or(t.pan).clamp(-1.0, 1.0);
        let muted = self.mute.map(|l| lane_value(l, frame) >= 0.5).unwrap_or(t.mute);
        Controls { gain: db_to_gain(db), pan: pan as f32, muted }
    }
}

fn db_to_gain(db: f64) -> f32 {
    if db <= -150.0 {
        0.0
    } else {
        10f64.powf(db / 20.0) as f32
    }
}

/// Constant-power pan law, 3 dB down at the centre.
fn pan_gains(pan: f32) -> (f32, f32) {
    let a = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
    (a.cos(), a.sin())
}

/// Fade shape: 0 at the start of the fade, 1 at its end. Linear (equal gain), so a crossfade between two clips cut from the
/// same audio plays that audio at exactly its own level; a crossfade between different takes dips about 3 dB at the middle.
fn fade(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

// ------------------------------------------------------------------------------------------------ renderer

/// A session prepared for rendering. Building it indexes the tracks once; rendering then allocates only its buffers.
pub struct Timeline<'a> {
    s: &'a Session,
    ids: HashMap<&'a str, usize>,
    lanes: Vec<TrackLanes<'a>>,
    any_solo: bool,
    master: Option<usize>,
    meters: Option<&'a Levels>,
}

impl<'a> Timeline<'a> {
    pub fn new(s: &'a Session) -> Self {
        let ids = s.tracks.iter().enumerate().map(|(i, t)| (t.id.as_str(), i)).collect();
        let lanes = s
            .tracks
            .iter()
            .map(|t| {
                let find = |p: &str| s.automation.iter().find(|l| l.target.track == t.id && l.target.param == p);
                TrackLanes { gain: find("gain"), pan: find("pan"), mute: find("mute") }
            })
            .collect();
        let any_solo = s.tracks.iter().any(|t| t.solo && t.kind == TrackKind::Audio);
        let master = s.tracks.iter().position(|t| t.kind == TrackKind::Master);
        Self { s, ids, lanes, any_solo, master, meters: None }
    }

    /// Record each track's peak into `levels` as it is rendered.
    pub fn with_meters(mut self, levels: &'a Levels) -> Self {
        self.meters = Some(levels);
        self
    }

    /// Note the peak of a track's output block.
    fn meter(&self, i: usize, buf: &[[f32; 2]]) {
        let Some(levels) = self.meters else { return };
        let peak = buf.iter().fold(0f32, |a, f| a.max(f[0].abs()).max(f[1].abs()));
        let mut g = levels.lock().unwrap_or_else(|e| e.into_inner());
        let slot = g.entry(self.s.tracks[i].id.clone()).or_insert(0.0);
        if peak > *slot {
            *slot = peak;
        }
    }

    /// The length of the work: the end of the last clip.
    pub fn end(&self) -> u64 {
        self.s.tracks.iter().flat_map(|t| &t.clips).map(|c| c.start + c.length).max().unwrap_or(0)
    }

    fn clip_into(&self, media: &dyn MediaSource, c: &Clip, start: u64, buf: &mut [[f32; 2]], scratch: &mut Vec<[f32; 2]>) {
        let end = start + buf.len() as u64;
        let (c_end, lo, hi) = (c.start + c.length, start.max(c.start), end.min(c.start + c.length));
        if c.mute || lo >= hi || c.start >= end || c_end <= start {
            return;
        }
        let n = (hi - lo) as usize;
        scratch.resize(n, [0.0; 2]);
        media.read(&c.media, c.offset + (lo - c.start), scratch);
        let g = db_to_gain(c.gain_db);
        for (k, sample) in scratch.iter().enumerate() {
            let rel = lo - c.start + k as u64;
            let mut gain = g;
            if c.fade_in > 0 && rel < c.fade_in {
                gain *= fade((rel as f32 + 0.5) / c.fade_in as f32);
            }
            let left = c.length - rel;
            if c.fade_out > 0 && left <= c.fade_out {
                gain *= fade((left as f32 - 0.5) / c.fade_out as f32);
            }
            let o = &mut buf[(lo - start) as usize + k];
            o[0] += sample[0] * gain;
            o[1] += sample[1] * gain;
        }
    }

    /// Mix the span `[start, start + out.len())` of the timeline into `out` (stereo frames).
    pub fn render(&self, media: &dyn MediaSource, start: u64, out: &mut [[f32; 2]]) {
        out.fill([0.0; 2]);
        let n = out.len();
        let tracks = &self.s.tracks;
        let mut inputs: Vec<Vec<[f32; 2]>> = vec![vec![[0.0; 2]; n]; tracks.len()];
        let mut done = vec![false; tracks.len()];
        let mut scratch = Vec::new();

        // audio tracks: their clips, then their fader and pan, then where they go
        for (i, t) in tracks.iter().enumerate() {
            if t.kind != TrackKind::Audio {
                continue;
            }
            let mut buf = vec![[0.0f32; 2]; n];
            for c in &t.clips {
                self.clip_into(media, c, start, &mut buf, &mut scratch);
            }
            self.deliver(i, &mut buf, start, &mut inputs);
            done[i] = true;
        }
        // buses and the master, each after everything that feeds it (the model refuses loops, so this ends)
        let mut remaining: Vec<usize> = (0..tracks.len()).filter(|&i| !done[i]).collect();
        while !remaining.is_empty() {
            let before = remaining.len();
            remaining.retain(|&i| {
                let feeders_done = tracks.iter().enumerate().all(|(j, t)| {
                    done[j] || {
                        let feeds = self.route_of(j) == Some(i) || t.sends.iter().any(|s| self.ids.get(s.target.as_str()) == Some(&i));
                        !feeds
                    }
                });
                if !feeders_done {
                    return true;
                }
                let mut buf = std::mem::take(&mut inputs[i]);
                if tracks[i].kind == TrackKind::Master {
                    self.fader(i, &mut buf, start);
                    self.meter(i, &buf);
                    for (o, b) in out.iter_mut().zip(&buf) {
                        o[0] += b[0];
                        o[1] += b[1];
                    }
                } else {
                    self.deliver(i, &mut buf, start, &mut inputs);
                }
                done[i] = true;
                false
            });
            if remaining.len() == before {
                break;
            }
        }
    }

    /// The index of the track a track's output goes to.
    fn route_of(&self, i: usize) -> Option<usize> {
        let t = &self.s.tracks[i];
        if t.kind == TrackKind::Master {
            return None;
        }
        match t.output.as_deref() {
            None | Some("master") => self.master,
            Some(id) => self.ids.get(id).copied(),
        }
    }

    /// Apply a track's fader and pan to `buf`.
    fn fader(&self, i: usize, buf: &mut [[f32; 2]], start: u64) {
        let t = &self.s.tracks[i];
        let silenced = t.kind == TrackKind::Audio && self.any_solo && !t.solo;
        for (k, o) in buf.iter_mut().enumerate() {
            let c = self.lanes[i].at(t, start + k as u64);
            if c.muted || silenced {
                *o = [0.0; 2];
                continue;
            }
            let (l, r) = pan_gains(c.pan);
            // a centred pan is 3 dB down in the law above; scale so the centre passes at unity
            o[0] *= c.gain * l * std::f32::consts::SQRT_2;
            o[1] *= c.gain * r * std::f32::consts::SQRT_2;
        }
    }

    /// Fader, then sends and the output route: add the result to the tracks it feeds.
    fn deliver(&self, i: usize, buf: &mut [[f32; 2]], start: u64, inputs: &mut [Vec<[f32; 2]>]) {
        let t = &self.s.tracks[i];
        // pre-fader sends see the signal before the fader
        let pre: Vec<(usize, f32)> = t.sends.iter().filter(|s| s.pre_fader).filter_map(|s| Some((*self.ids.get(s.target.as_str())?, db_to_gain(s.gain_db)))).collect();
        let pre_copy = if pre.is_empty() { None } else { Some(buf.to_vec()) };
        self.fader(i, buf, start);
        self.meter(i, buf);
        if let Some(src) = pre_copy {
            for (dest, g) in pre {
                for (o, b) in inputs[dest].iter_mut().zip(&src) {
                    o[0] += b[0] * g;
                    o[1] += b[1] * g;
                }
            }
        }
        for s in t.sends.iter().filter(|s| !s.pre_fader) {
            if let Some(&dest) = self.ids.get(s.target.as_str()) {
                let g = db_to_gain(s.gain_db);
                for (o, b) in inputs[dest].iter_mut().zip(buf.iter()) {
                    o[0] += b[0] * g;
                    o[1] += b[1] * g;
                }
            }
        }
        if let Some(dest) = self.route_of(i) {
            for (o, b) in inputs[dest].iter_mut().zip(buf.iter()) {
                o[0] += b[0];
                o[1] += b[1];
            }
        }
    }

    /// Render a whole span offline in blocks, as interleaved stereo.
    pub fn render_offline(&self, media: &dyn MediaSource, from: u64, frames: u64, block: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames as usize * 2);
        let mut buf = vec![[0.0f32; 2]; block.max(1)];
        let mut at = from;
        while at < from + frames {
            let n = ((from + frames - at) as usize).min(buf.len());
            self.render(media, at, &mut buf[..n]);
            out.extend(buf[..n].iter().flat_map(|f| f.iter().copied()));
            at += n as u64;
        }
        out
    }
}

// ------------------------------------------------------------------------------------------------ live playback

/// What a live timeline plays: the session as it is now and the audio its clips read. The application edits it while the engine's
/// worker renders from it, so both go through one lock; a block is rendered under the lock and an edit waits for at most one block.
pub struct LiveState {
    pub session: Session,
    pub media: MemoryMedia,
}

pub struct Live {
    state: std::sync::Mutex<LiveState>,
    levels: Levels,
    /// The loop range in session frames; an end of 0 means no loop.
    loop_start: std::sync::atomic::AtomicU64,
    loop_end: std::sync::atomic::AtomicU64,
}

impl Live {
    pub fn new(session: Session, media: MemoryMedia) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            state: std::sync::Mutex::new(LiveState { session, media }),
            levels: Mutex::new(HashMap::new()),
            loop_start: std::sync::atomic::AtomicU64::new(0),
            loop_end: std::sync::atomic::AtomicU64::new(0),
        })
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, LiveState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Exchange what two timelines hold, without copying any audio. The engine keeps its handle and plays the new content.
    pub fn swap_with(&self, other: &Live) {
        let mut a = self.lock();
        let mut b = other.lock();
        std::mem::swap(&mut *a, &mut *b);
        // a loop belongs to the work it was set on: the one now held brings its own
        let r = a.session.loop_range;
        drop((a, b));
        self.set_loop(r);
    }

    /// Play the range `start..end` again and again; `None` ends the loop.
    pub fn set_loop(&self, range: Option<(u64, u64)>) {
        use std::sync::atomic::Ordering::Release;
        match range {
            Some((s, e)) if e > s => {
                self.loop_start.store(s, Release);
                self.loop_end.store(e, Release);
            }
            _ => self.loop_end.store(0, Release),
        }
    }

    pub fn loop_range(&self) -> Option<(u64, u64)> {
        use std::sync::atomic::Ordering::Acquire;
        let e = self.loop_end.load(Acquire);
        (e > 0).then(|| (self.loop_start.load(Acquire), e))
    }

    /// The session rate: the rate the timeline is rendered at.
    pub fn rate(&self) -> u32 {
        self.lock().session.sample_rate
    }

    /// The end of the last clip, in session frames.
    pub fn end(&self) -> u64 {
        Timeline::new(&self.lock().session).end()
    }

    /// Render `out.len()` frames from timeline frame `start`.
    pub fn render(&self, start: u64, out: &mut [[f32; 2]]) {
        let g = self.lock();
        Timeline::new(&g.session).with_meters(&self.levels).render(&g.media, start, out);
    }

    /// The peak each track has reached since the last call, and start counting again.
    pub fn take_levels(&self) -> HashMap<String, f32> {
        std::mem::take(&mut *self.levels.lock().unwrap_or_else(|e| e.into_inner()))
    }
}
