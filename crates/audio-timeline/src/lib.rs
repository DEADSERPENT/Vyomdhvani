//! The multitrack timeline renderer (M2, REC-01, ENG-12): turns a session's tracks and clips into audio.
//!
//! The same code serves live playback and offline export, and every sample is computed from its absolute timeline frame, so
//! rendering a span in one piece or in many blocks gives bit-identical output (RG-05, RG-11). Clips only read their media;
//! nothing here writes to a source.
//!
//! Signal path: clip (gain, fades) -> channel strip (input gain, gate, EQ, compressor, effects, delay, reverb, limiter, balance) -> track (gain, pan,
//! mute and solo, automation) -> its output bus or the master, with sends to buses before or after the fader. Output is stereo.
//!
//! A track with a place in the room is heard from there instead of being panned (see [`space`]): it comes out of its fader, and what the
//! two ears hear goes on to its bus. Its sends take it before that. For an array of speakers it goes straight to them, under the master
//! fader, and the rest of the mix plays from the front pair.
//!
//! Strips remember: a filter or a compressor carries on from one block to the next. What they remember lives in a [`Memory`]
//! that the caller keeps. After a jump it is cleared and the audio just before the new place is run through it unheard.
//! A strip that holds its signal back (a limiter looks ahead) is made up for: every other path is delayed to match and
//! the clips are read that much earlier, so tracks stay in time with each other and with the timeline (ENG-04, RG-12).
//!
//! A gate, a compressor or an effect can answer to another channel (its key, MIX-12). It hears that channel after its strip and before its
//! fader, so a muted channel still keys and riding its fader does not change what it does. The key is kept in time like the audio.
//!
//! Everything in a strip and every send can move by itself (automation, M4). A point lands on its own frame whatever the block
//! size: levels are worked out for every frame, the settings of processors every few frames of the timeline (see [`moves`]).

mod moves;
mod space;
mod strip;

pub use space::Array;

use moves::StripLanes;
use session_model::{Clip, Curve, Lane, Point, Session, Strip, Target, Track, TrackKind};
use space::{Placed, Room, Whereabouts};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use strip::{DelayLine, Keys, Reduction, StripState};

/// The loudest sample each track has delivered since the levels were last taken, by track id (linear, after its fader and pan).
/// `<id>:l` and `<id>:r` are its two sides.
/// A track with a gate also has `<id>:gate`, and one with a compressor or limiter `<id>:gr`: the most it was turned down, in dB.
pub type Levels = Mutex<HashMap<String, f32>>;

/// Where clip audio comes from. Frames are at the session rate, as stereo pairs.
pub trait MediaSource: Sync {
    /// Fill `out` with the media's frames from `from`; frames past its end are left as silence. Returns how many were real.
    fn read(&self, media: &str, from: u64, out: &mut [[f32; 2]]) -> usize;
    /// All of it, for an effect that plays through it.
    fn whole(&self, _media: &str) -> Option<std::sync::Arc<Vec<[f32; 2]>>> {
        None
    }
}

/// Audio held in memory: used by tests and by files that have been loaded. A clone shares the audio, so it costs nothing.
#[derive(Default, Clone)]
pub struct MemoryMedia {
    audio: HashMap<String, std::sync::Arc<Vec<[f32; 2]>>>,
}

impl MemoryMedia {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add interleaved samples with `channels` channels already at the session rate. Mono plays on both sides; more than
    /// two channels play the first two.
    pub fn insert(&mut self, id: &str, channels: usize, interleaved: &[f32]) {
        self.insert_frames(id, stereo(channels, interleaved));
    }

    /// Add stereo frames as they are.
    pub fn insert_frames(&mut self, id: &str, frames: Arc<Vec<[f32; 2]>>) {
        self.audio.insert(id.to_string(), frames);
    }

    /// Let go of what `keep` turns down.
    pub fn retain(&mut self, mut keep: impl FnMut(&str, usize) -> bool) {
        self.audio.retain(|id, a| keep(id, a.len()));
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
        let Some(a) = self.audio.get(id) else {
            return out;
        };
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
        let Some(a) = self.audio.get(media) else {
            return 0;
        };
        let from = from as usize;
        if from >= a.len() {
            return 0;
        }
        let n = out.len().min(a.len() - from);
        out[..n].copy_from_slice(&a[from..from + n]);
        n
    }

    fn whole(&self, media: &str) -> Option<std::sync::Arc<Vec<[f32; 2]>>> {
        self.audio.get(media).cloned()
    }
}

/// Load every media file of a session, converted to the session's rate. Files that cannot be read are returned by id so the
/// interface can offer to relink them; the rest still play.
pub fn load_media(s: &Session, base: Option<&Path>) -> (MemoryMedia, Vec<(String, String)>) {
    let mut mem = MemoryMedia::new();
    let mut failed = Vec::new();
    let status: HashMap<String, session_model::media::Status> =
        session_model::media::check(s, base).into_iter().collect();
    for m in s.media.iter().filter(|m| m.recipe.is_none()) {
        let found = match status.get(&m.id) {
            Some(session_model::media::Status::Found) => Some(std::path::PathBuf::from(&m.path)),
            Some(session_model::media::Status::FoundRelative(p)) => Some(p.clone()),
            _ => None,
        };
        let result = found
            .ok_or_else(|| {
                "the file is missing or is not the one the session was made with".to_string()
            })
            .and_then(|p| {
                audio_decode::decode_file(&p)
                    .map(|(b, _)| b)
                    .map_err(|e| e.to_string())
            })
            .and_then(|b| {
                if b.spec.sample_rate == s.sample_rate {
                    Ok(b)
                } else {
                    audio_resample::resample_buffer(&b, s.sample_rate)
                }
            });
        match result {
            Ok(b) => mem.insert(&m.id, b.spec.channels, &b.samples),
            Err(e) => failed.push((m.id.clone(), e)),
        }
    }
    work_out(s, &mut mem);
    (mem, failed)
}

/// Interleaved samples as stereo frames: mono on both sides, the first two of more channels. Made before the audio is handed to a
/// [`Live`], so that the player never waits for the copy.
pub fn stereo(channels: usize, interleaved: &[f32]) -> Arc<Vec<[f32; 2]>> {
    let ch = channels.max(1);
    let two = |f: &[f32]| if ch == 1 { [f[0], f[0]] } else { [f[0], f[1]] };
    Arc::new(interleaved.chunks_exact(ch).map(two).collect())
}

/// Work out the audio no file holds and `mem` does not have: the parts played by instruments, then the takes of frozen tracks.
pub fn work_out(s: &Session, mem: &mut MemoryMedia) {
    for m in &s.media {
        if let Some(r) = m.recipe.as_deref().filter(|_| !mem.contains(&m.id)) {
            let audio = play_part(r, s.sample_rate, mem);
            mem.insert_frames(&m.id, Arc::new(audio));
        }
    }
    for t in &s.tracks {
        if let Some(id) = t.frozen.as_deref().filter(|id| !mem.contains(id)) {
            let audio = take(s, mem, &t.id);
            mem.insert_frames(id, Arc::new(audio));
        }
    }
}

/// Whether [`work_out`] has anything to do.
pub fn is_complete(s: &Session, mem: &MemoryMedia) -> bool {
    let parts = s.media.iter().filter(|m| m.recipe.is_some()).map(|m| &m.id);
    let takes = s.tracks.iter().filter_map(|t| t.frozen.as_ref());
    parts.chain(takes).all(|id| mem.contains(id))
}

/// The audio of a part, with the recordings it plays taken from `media`.
pub fn play_part(
    r: &session_model::instrument::Recipe,
    rate: u32,
    media: &MemoryMedia,
) -> Vec<[f32; 2]> {
    audio_instruments::render(r, rate, &|id| media.whole(id))
}

/// What a track gives up to its fader, from the start of the timeline until it has rung out: its clips and its strip as they are,
/// frozen or not.
pub fn take(s: &Session, media: &dyn MediaSource, track: &str) -> Vec<[f32; 2]> {
    let mut one = s.clone();
    for t in one.tracks.iter_mut().filter(|t| t.id == track) {
        t.frozen = None;
    }
    // as long as the mix sounds, so that nothing it still had to say is cut
    let length = Timeline::new(s).sound_end();
    let mut out = Timeline::new(&one).render_track(media, track, false, 0, length);
    // nothing but silence at the end is not worth keeping
    let last = out.iter().rposition(|f| *f != [0.0; 2]);
    out.truncate(last.map_or(0, |k| k + 1));
    out
}

// ------------------------------------------------------------------------------------------------ automation

/// The lanes that play: those held by hand, and those of the session that are not.
fn lanes<'a>(s: &'a Session, rides: &'a [Lane]) -> impl Iterator<Item = &'a Lane> {
    let free = |l: &&Lane| !rides.iter().any(|r| r.target == l.target);
    rides.iter().chain(s.automation.iter().filter(free))
}

fn lane_value(lane: &Lane, frame: u64) -> f64 {
    session_model::automation::value_at(&lane.points, frame, false)
}

/// A track's controls at one frame, after automation.
#[derive(Clone, Copy, Debug)]
struct Controls {
    gain: f32,
    pan: f64,
    muted: bool,
}

struct TrackLanes<'a> {
    gain: Option<&'a Lane>,
    pan: Option<&'a Lane>,
    mute: Option<&'a Lane>,
    /// What the VCAs the track is in add to its fader, and whether one of them mutes it.
    vca: (f64, bool),
}

impl TrackLanes<'_> {
    fn at(&self, t: &Track, frame: u64) -> Controls {
        let db = self.gain.map(|l| lane_value(l, frame)).unwrap_or(t.gain_db);
        let pan = self
            .pan
            .map(|l| lane_value(l, frame))
            .unwrap_or(t.pan)
            .clamp(-1.0, 1.0);
        let muted = self
            .mute
            .map(|l| lane_value(l, frame) >= 0.5)
            .unwrap_or(t.mute)
            || self.vca.1;
        Controls {
            // a fader at the bottom is off, whatever is added to it
            gain: if db <= session_model::groups::OFF_DB {
                0.0
            } else {
                db_to_gain(db + self.vca.0)
            },
            pan,
            muted,
        }
    }
}

fn db_to_gain(db: f64) -> f32 {
    if db <= -150.0 {
        0.0
    } else {
        10f64.powf(db / 20.0) as f32
    }
}

/// Constant-power pan law, scaled so the centre passes at unity: hard left or right is 3 dB up. Worked out in 64 bits, so that the
/// centre is exactly 1 and a track nothing is done to comes out as it went in.
fn pan_gains(pan: f64) -> [f32; 2] {
    let a = (pan + 1.0) * std::f64::consts::FRAC_PI_4;
    [a.cos(), a.sin()].map(|g| (g * std::f64::consts::SQRT_2) as f32)
}

/// Fade shape: 0 at the start of the fade, 1 at its end. Linear (equal gain), so a crossfade between two clips cut from the
/// same audio plays that audio at exactly its own level; a crossfade between different takes dips about 3 dB at the middle.
fn fade(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

// ------------------------------------------------------------------------------------------------ renderer

/// What the channel strips and the delays between tracks remember from one block to the next.
#[derive(Default)]
pub struct Memory {
    /// The output frame the next block must start at to follow on; anything else is a jump.
    next: Option<i64>,
    strips: HashMap<String, StripState>,
    placed: HashMap<String, Placed>,
    room: Room,
    /// The delay on each connection that has one: from track, to track, and which connection (0 the output, then the sends; the keys
    /// are at [`key_edge`]).
    lines: HashMap<Edge, DelayLine>,
    delays: HashMap<Edge, usize>,
    total: usize,
}

type Edge = (String, String, usize);

/// The connections that are keys and not audio: 0 to the gate, 1 to the compressor, then to each effect of the rack.
fn key_edge(which: usize) -> usize {
    usize::MAX - which
}

impl Memory {
    pub fn new() -> Self {
        Self::default()
    }

    fn clear(&mut self) {
        self.next = None;
        self.strips.clear();
        self.placed.clear();
        self.lines.clear();
    }

    /// Take on the session as it is now. A changed setting keeps what the strips remember; changed timing starts afresh.
    fn follow(&mut self, t: &Timeline, media: &dyn MediaSource) {
        if self.total != t.total || self.delays != t.delays {
            self.clear();
            self.total = t.total;
            self.delays = t.delays.clone();
        }
        self.strips.retain(|id, st| {
            t.ids.get(id.as_str()).is_some_and(|&i| {
                t.s.tracks[i].frozen.is_none() && (!t.strip(i).is_default() || st.sounding())
            })
        });
        self.placed.retain(|id, _| {
            t.ids
                .get(id.as_str())
                .is_some_and(|&i| t.places[i].is_some())
        });
        for (tr, moves) in t.s.tracks.iter().zip(&t.moves) {
            // a strip that moves by itself is set as it is rendered
            if let Some(st) = self.strips.get_mut(&tr.id).filter(|_| moves.is_still()) {
                st.follow(&tr.strip, media);
            }
        }
    }
}

/// How much of the audio before a new place is run through the strips, unheard, so they arrive there settled.
const WARM_SECS: f64 = 0.4;
/// It is run through in pieces this long, and the tracks of a piece this long are shared out over the processor's cores.
const UNHEARD: usize = 8192;

/// A session prepared for rendering. Building it indexes the tracks once; rendering then allocates only its buffers.
pub struct Timeline<'a> {
    s: &'a Session,
    ids: HashMap<&'a str, usize>,
    lanes: Vec<TrackLanes<'a>>,
    /// The lanes that move each track's strip and its sends.
    moves: Vec<StripLanes<'a>>,
    /// Where each track is, when it has a place in the room.
    places: Vec<Option<Whereabouts<'a>>>,
    /// When something is soloed: the tracks that are heard.
    soloed: Option<std::collections::HashSet<&'a str>>,
    master: Option<usize>,
    meters: Option<&'a Levels>,
    /// Every track after all the tracks that feed it: audio tracks first.
    order: Vec<usize>,
    /// For each track, the tracks that key its gate, its compressor and its effects, where those are on.
    keys: Vec<Vec<Option<usize>>>,
    /// How far behind the timeline each track's signal is when it comes into its strip, in frames.
    arrival: Vec<usize>,
    /// The same when it leaves its strip.
    behind: Vec<usize>,
    /// The same at the master's output: how much earlier the clips are read.
    total: usize,
    /// How long the master goes on sounding after the last clip.
    tail: usize,
    delays: HashMap<Edge, usize>,
    /// Listening in on one track: which, whether after its fader, and the tracks that have a part in what it gives.
    tap: Option<(usize, bool, Vec<bool>)>,
}

impl<'a> Timeline<'a> {
    pub fn new(s: &'a Session) -> Self {
        Self::ridden(s, &[])
    }

    /// With settings held by hand: each of `rides` stands in for the lane of the same setting.
    pub fn ridden(s: &'a Session, rides: &'a [Lane]) -> Self {
        let ids = s
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id.as_str(), i))
            .collect();
        let lanes = s
            .tracks
            .iter()
            .map(|t| {
                let find = |p: &str| {
                    lanes(s, rides).find(|l| l.target.track == t.id && l.target.param == p)
                };
                TrackLanes {
                    gain: find("gain"),
                    pan: find("pan"),
                    mute: find("mute"),
                    vca: session_model::groups::vca_of(s, &t.id),
                }
            })
            .collect();
        let master = s.tracks.iter().position(|t| t.kind == TrackKind::Master);
        let mut t = Self {
            s,
            ids,
            lanes,
            moves: s
                .tracks
                .iter()
                .map(|t| match t.frozen {
                    Some(_) => StripLanes::of_frozen(s, rides, t),
                    None => StripLanes::of(s, rides, t),
                })
                .collect(),
            places: (s.tracks.iter())
                .map(|t| Whereabouts::of(s, rides, t))
                .collect(),
            soloed: session_model::groups::soloed(s),
            master,
            meters: None,
            order: Vec::new(),
            keys: Vec::new(),
            arrival: Vec::new(),
            behind: Vec::new(),
            total: 0,
            tail: 0,
            delays: HashMap::new(),
            tap: None,
        };
        t.plan();
        t
    }

    /// The strip a track is run through: none for a frozen one, whose take has been.
    fn strip(&self, i: usize) -> &'a Strip {
        static NONE: OnceLock<Strip> = OnceLock::new();
        match self.s.tracks[i].frozen {
            Some(_) => NONE.get_or_init(Strip::default),
            None => &self.s.tracks[i].strip,
        }
    }

    /// How long a track rings on by itself after its last clip.
    fn own_tail(&self, i: usize) -> usize {
        let t = &self.s.tracks[i];
        let loudest = match t.frozen {
            Some(_) => StripLanes::of(self.s, &[], t).longest(&t.strip),
            None => self.moves[i].longest(&t.strip),
        };
        let length = |id: &str| {
            let m = self.s.media.iter().find(|m| m.id == id);
            m.map_or(0.0, |m| m.frames as f64 / m.sample_rate.max(1) as f64)
        };
        // what is far away is heard later
        let on_the_way = match &t.place {
            Some(p) if p.doppler > 0.0 => (space::ON_THE_WAY * self.s.sample_rate as f64) as usize,
            Some(_) => 1024,
            None => 0,
        };
        strip::tail(self.s.sample_rate, &loudest, length) + on_the_way
    }

    /// The tracks a track feeds, with which connection it is: 0 its output, then its sends in order.
    fn feeds(&self, i: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        let sends = self.s.tracks[i]
            .sends
            .iter()
            .enumerate()
            .filter_map(|(k, s)| Some((*self.ids.get(s.target.as_str())?, k + 1)));
        self.route_of(i).map(|d| (d, 0)).into_iter().chain(sends)
    }

    /// How much later a track's signal goes out by one of its connections than it leaves its strip: placing it takes a little.
    fn placing(&self, i: usize, which: usize) -> usize {
        match self.places[i] {
            Some(_) if which == 0 => space::BLOCK,
            _ => 0,
        }
    }

    /// Put the tracks in order and work out the delay each connection needs so that everything meets in time.
    fn plan(&mut self) {
        let tracks = &self.s.tracks;
        let key = |on: bool, k: &Option<String>| {
            let k = k.as_deref().filter(|_| on)?;
            self.ids.get(k).copied()
        };
        let keys: Vec<Vec<Option<usize>>> = tracks
            .iter()
            .map(|t| {
                let (g, c) = (&t.strip.gate, &t.strip.comp);
                [key(g.enabled, &g.key), key(c.enabled, &c.key)]
                    .into_iter()
                    .chain(t.strip.rack.iter().map(|x| key(x.enabled, &x.key)))
                    .collect()
            })
            .collect();
        // from, to, and which key it is: usually there are none
        let keyed: Vec<(usize, usize, usize)> = keys
            .iter()
            .enumerate()
            .flat_map(|(to, k)| {
                (k.iter().enumerate()).filter_map(move |(w, k)| Some(((*k)?, to, key_edge(w))))
            })
            .collect();
        let mut done: Vec<bool> = tracks
            .iter()
            .zip(&keys)
            .map(|(t, k)| t.kind == TrackKind::Audio && k.iter().all(Option::is_none))
            .collect();
        let mut order: Vec<usize> = (0..tracks.len()).filter(|&i| done[i]).collect();
        let mut remaining: Vec<usize> = (0..tracks.len()).filter(|&i| !done[i]).collect();
        while !remaining.is_empty() {
            let before = remaining.len();
            remaining.retain(|&i| {
                let waiting = keyed.iter().any(|&(from, to, _)| to == i && !done[from])
                    || (0..tracks.len()).any(|j| !done[j] && self.feeds(j).any(|(d, _)| d == i));
                if !waiting {
                    done[i] = true;
                    order.push(i);
                }
                waiting
            });
            // The model refuses loops, so there is always one that is ready. Should one get here all the same, it is cut at its first
            // track: that one goes without what comes back to it, and everything else, the master too, goes on sounding.
            if remaining.len() == before {
                let cut = remaining
                    .iter()
                    .position(|&i| tracks[i].kind != TrackKind::Master)
                    .unwrap_or(0);
                let i = remaining.remove(cut);
                done[i] = true;
                order.push(i);
            }
        }
        let mut arrival = vec![0usize; tracks.len()];
        let mut behind = vec![0usize; tracks.len()];
        for &i in &order {
            behind[i] = arrival[i] + strip::latency(self.s.sample_rate, self.strip(i));
            let keying = keyed.iter().filter(|k| k.0 == i).map(|k| (k.1, k.2));
            for (d, k) in self.feeds(i).chain(keying) {
                arrival[d] = arrival[d].max(behind[i] + self.placing(i, k));
            }
        }
        // tails add up along a path; a bus nothing reaches has none
        let mut tails: Vec<Option<usize>> = tracks
            .iter()
            .map(|t| (!t.clips.is_empty()).then_some(0))
            .collect();
        for &i in &order {
            if let Some(before) = tails[i] {
                let after = before + self.own_tail(i);
                tails[i] = Some(after);
                for (d, _) in self.feeds(i) {
                    tails[d] = tails[d].max(Some(after));
                }
            }
        }
        self.tail = self.master.and_then(|m| tails[m]).unwrap_or(0);
        let mut delays = HashMap::new();
        for &i in &order {
            let keying = keyed.iter().filter(|k| k.0 == i).map(|k| (k.1, k.2));
            for (d, k) in self.feeds(i).chain(keying) {
                let out = behind[i] + self.placing(i, k);
                if arrival[d] > out {
                    delays.insert(
                        (tracks[i].id.clone(), tracks[d].id.clone(), k),
                        arrival[d] - out,
                    );
                }
            }
        }
        self.total = self.master.map(|m| behind[m]).unwrap_or(0);
        self.order = order;
        self.keys = keys;
        self.arrival = arrival;
        self.behind = behind;
        self.delays = delays;
    }

    /// How much earlier than it is heard the audio is read, in frames, to make up for the strips that look ahead.
    pub fn latency(&self) -> usize {
        self.total
    }

    /// Record each track's peak into `levels` as it is rendered.
    pub fn with_meters(mut self, levels: &'a Levels) -> Self {
        self.meters = Some(levels);
        self
    }

    /// Note the peak of a track's output block.
    fn meter(&self, i: usize, buf: &[[f32; 2]]) {
        let Some(levels) = self.meters else { return };
        let [l, r] = buf.iter().fold([0f32; 2], |a, f| {
            [a[0].max(f[0].abs()), a[1].max(f[1].abs())]
        });
        let id = &self.s.tracks[i].id;
        let mut g = levels.lock().unwrap_or_else(|e| e.into_inner());
        for (key, peak) in [
            (id.clone(), l.max(r)),
            (format!("{id}:l"), l),
            (format!("{id}:r"), r),
        ] {
            let slot = g.entry(key).or_insert(0.0);
            *slot = slot.max(peak);
        }
    }

    /// Note how much a strip turned its track down.
    fn meter_strip(&self, i: usize, r: Reduction, strip: Option<&StripState>) {
        let Some(levels) = self.meters else { return };
        let t = &self.s.tracks[i];
        let mut g = levels.lock().unwrap_or_else(|e| e.into_inner());
        let mut note = |on: bool, what: &str, db: f32| {
            if on {
                let slot = g.entry(format!("{}:{what}", t.id)).or_insert(0.0);
                *slot = slot.max(-db);
            }
        };
        note(t.strip.gate.enabled, "gate", r.gate);
        note(
            t.strip.comp.enabled || t.strip.limiter.enabled,
            "gr",
            r.dynamics,
        );
        for (id, db) in strip.iter().flat_map(|s| s.rack_reduction()) {
            note(true, &format!("rack.{id}"), db);
        }
    }

    /// The length of the work: the end of the last clip.
    pub fn end(&self) -> u64 {
        self.s
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(|c| c.start + c.length)
            .max()
            .unwrap_or(0)
    }

    /// Where the sound ends: the last clip, and after it what its repeats and reverbs still have to say.
    pub fn sound_end(&self) -> u64 {
        match self.end() {
            0 => 0,
            end => end + self.tail as u64,
        }
    }

    fn clip_into(
        &self,
        media: &dyn MediaSource,
        c: &Clip,
        start: u64,
        buf: &mut [[f32; 2]],
        scratch: &mut Vec<[f32; 2]>,
    ) {
        let end = start + buf.len() as u64;
        let (c_end, lo, hi) = (
            c.start + c.length,
            start.max(c.start),
            end.min(c.start + c.length),
        );
        if c.mute || lo >= hi || c.start >= end || c_end <= start {
            return;
        }
        let n = (hi - lo) as usize;
        scratch.resize(n, [0.0; 2]);
        let skipped = lo - c.start;
        if c.reversed {
            media.read(&c.media, c.offset + c.length - skipped - n as u64, scratch);
            scratch.reverse();
        } else {
            media.read(&c.media, c.offset + skipped, scratch);
        }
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

    /// Mix the span `[start, start + out.len())` of the timeline into `out` (stereo frames), on its own: strips start afresh.
    /// Playing or exporting block after block uses [`Timeline::render_with`].
    pub fn render(&self, media: &dyn MediaSource, start: u64, out: &mut [[f32; 2]]) {
        self.render_with(media, &mut Memory::new(), start, out);
    }

    /// Mix the next span. When it follows on from the last one rendered with this `memory`, the strips carry on; otherwise they
    /// start again from the audio just before it.
    pub fn render_with(
        &self,
        media: &dyn MediaSource,
        memory: &mut Memory,
        start: u64,
        out: &mut [[f32; 2]],
    ) {
        self.render_onto(media, memory, start, out, None);
    }

    /// How much of the audio before a new place is run through: as long as the sound of a moving object can be on its way.
    fn warm_secs(&self) -> f64 {
        let far = |t: &Track| t.place.as_ref().is_some_and(|p| p.doppler > 0.0);
        match self.s.tracks.iter().any(far) {
            true => WARM_SECS.max(space::ON_THE_WAY),
            false => WARM_SECS,
        }
    }

    /// The same for an array of speakers: every track with a place comes from where it is, and the rest of the mix from the speakers
    /// `front`. `out` has a sample for each speaker in every frame.
    pub fn render_speakers(
        &self,
        media: &dyn MediaSource,
        memory: &mut Memory,
        start: u64,
        array: &Array,
        front: [usize; 2],
        out: &mut [f32],
    ) {
        out.fill(0.0);
        let n = array.channels;
        let mut rest = vec![[0.0f32; 2]; out.len() / n];
        self.render_onto(media, memory, start, &mut rest, Some((array, &mut *out)));
        for (o, r) in out.chunks_exact_mut(n).zip(&rest) {
            o[front[0]] += r[0];
            o[front[1]] += r[1];
        }
    }

    fn render_onto(
        &self,
        media: &dyn MediaSource,
        memory: &mut Memory,
        start: u64,
        out: &mut [[f32; 2]],
        bed: Option<(&Array, &mut [f32])>,
    ) {
        let start = start as i64;
        memory.follow(self, media);
        let remembers =
            self.total > 0 || (0..self.s.tracks.len()).any(|i| strip::has_memory(self.strip(i)));
        if remembers && memory.next != Some(start) {
            memory.clear();
            let warm = self.total as i64 + (self.warm_secs() * self.s.sample_rate as f64) as i64;
            // clips are read `total` frames ahead, so this never reads before the start of the timeline
            let mut at = (start - warm).max(-(self.total as i64));
            let mut unheard = vec![[0.0f32; 2]; UNHEARD];
            let array = bed.as_ref().map(|b| b.0);
            let mut nowhere = vec![0.0f32; array.map_or(0, |a| a.channels * UNHEARD)];
            while at < start {
                let n = ((start - at) as usize).min(unheard.len());
                let bed = array.map(|a| (a, &mut nowhere[..a.channels * n]));
                self.mix(media, memory, at, &mut unheard[..n], false, bed);
                at += n as i64;
            }
        }
        self.mix(media, memory, start, out, true, bed);
        memory.next = Some(start + out.len() as i64);
    }

    /// A track's own signal up to its fader: its clips, on top of what already came in, through its strip. `start` is the output
    /// frame of the block.
    fn source(
        &self,
        media: &dyn MediaSource,
        i: usize,
        start: i64,
        buf: &mut [[f32; 2]],
        strip: Option<&mut StripState>,
        keys: &[Option<Vec<[f32; 2]>>],
    ) -> Reduction {
        // A track that waits for its key reads its clips that much later. Before the start of the timeline there is nothing, and the
        // strip does not run: the silence of a run-up would set a gate closing before the first frame.
        let read_at = start + self.total as i64 - self.arrival[i] as i64;
        let nothing = (-read_at).clamp(0, buf.len() as i64) as usize;
        let buf = &mut buf[nothing..];
        let mut scratch = Vec::new();
        if let Some(id) = &self.s.tracks[i].frozen {
            scratch.resize(buf.len(), [0.0; 2]);
            media.read(id, read_at.max(0) as u64, &mut scratch);
            for (o, x) in buf.iter_mut().zip(&scratch) {
                o[0] += x[0];
                o[1] += x[1];
            }
            return Reduction::default();
        }
        for c in &self.s.tracks[i].clips {
            self.clip_into(media, c, read_at.max(0) as u64, buf, &mut scratch);
        }
        let keys: Vec<Option<&[[f32; 2]]>> = keys
            .iter()
            .map(|k| k.as_ref().map(|k| &k[nothing..]))
            .collect();
        let keys: &Keys = &keys;
        let moves = &self.moves[i];
        if moves.is_still() {
            return strip.map(|st| st.process(buf, keys)).unwrap_or_default();
        }
        let latency = self.behind[i] - self.arrival[i];
        moves.process(
            &self.s.tracks[i].strip,
            media,
            strip,
            buf,
            keys,
            read_at.max(0) as u64,
            latency as u64,
        )
    }

    /// The signals that key a track, in time with the audio they act on. `taps` holds what each key's channel gave in this block.
    fn keys_of(
        &self,
        i: usize,
        taps: &[Option<Vec<[f32; 2]>>],
        memory: &mut Memory,
    ) -> Vec<Option<Vec<[f32; 2]>>> {
        let one = |(w, from): (usize, &Option<usize>)| {
            let from = (*from)?;
            let mut key = taps[from].clone()?;
            if self.delays.is_empty() {
                return Some(key);
            }
            let id = |k: usize| self.s.tracks[k].id.clone();
            let edge = (id(from), id(i), key_edge(w));
            if let Some(&frames) = self.delays.get(&edge) {
                let line = memory
                    .lines
                    .entry(edge)
                    .or_insert_with(|| DelayLine::new(frames));
                key.iter_mut().for_each(|f| *f = line.tick(*f));
            }
            Some(key)
        };
        self.keys[i].iter().enumerate().map(one).collect()
    }

    fn mix(
        &self,
        media: &dyn MediaSource,
        memory: &mut Memory,
        start: i64,
        out: &mut [[f32; 2]],
        heard: bool,
        mut bed: Option<(&Array, &mut [f32])>,
    ) {
        out.fill([0.0; 2]);
        let n = out.len();
        let tracks = &self.s.tracks;
        let mut inputs: Vec<Vec<[f32; 2]>> = vec![vec![[0.0; 2]; n]; tracks.len()];
        // what the channels that key others give, kept for the ones that listen
        let mut taps: Vec<Option<Vec<[f32; 2]>>> = vec![None; tracks.len()];
        let mut is_key = vec![false; tracks.len()];
        for &k in self.keys.iter().flatten().flatten() {
            is_key[k] = true;
        }
        for (i, t) in tracks.iter().enumerate() {
            if self.has_part(i) && self.places[i].is_some() && !memory.placed.contains_key(&t.id) {
                let new = Placed::new(self.s.sample_rate, &mut memory.room);
                memory.placed.insert(t.id.clone(), new);
            }
            if self.has_part(i) && !self.strip(i).is_default() && !memory.strips.contains_key(&t.id)
            {
                // it starts as it stands at the frame it starts on, not on its way there
                let from = (start + self.total as i64 - self.arrival[i] as i64).max(0) as u64;
                let set = self.moves[i].at(&t.strip, from);
                memory.strips.insert(
                    t.id.clone(),
                    StripState::new(self.s.sample_rate, &set, media),
                );
            }
        }
        // After a jump there is a lot to do before the next block is due. Audio tracks that do not wait for each other are done side
        // by side: first the ones with no key, then the ones those key, and so on. One keyed by a bus takes its turn below.
        let mut ready: Vec<bool> = (0..tracks.len()).map(|i| !self.has_part(i)).collect();
        loop {
            if heard || n < 1024 {
                break;
            }
            let next: Vec<usize> = (0..tracks.len())
                .filter(|&i| tracks[i].kind == TrackKind::Audio && !ready[i])
                .filter(|&i| self.keys[i].iter().flatten().all(|&k| ready[k]))
                .collect();
            if next.is_empty() {
                break;
            }
            let mut jobs: Vec<_> = Vec::new();
            for i in next {
                ready[i] = true;
                let keys = self.keys_of(i, &taps, memory);
                let strip = memory.strips.remove(&tracks[i].id);
                jobs.push((i, std::mem::take(&mut inputs[i]), strip, keys));
            }
            // half the cores: the interface and the audio device need theirs
            let hands = std::thread::available_parallelism().map_or(1, |c| c.get() / 2);
            let share = jobs.len().div_ceil(hands.clamp(1, 8)).max(1);
            std::thread::scope(|s| {
                for part in jobs.chunks_mut(share) {
                    s.spawn(move || {
                        for (i, buf, strip, keys) in part {
                            self.source(media, *i, start, buf, strip.as_mut(), keys);
                        }
                    });
                }
            });
            for (i, buf, strip, _) in jobs {
                if let Some(st) = strip {
                    memory.strips.insert(tracks[i].id.clone(), st);
                }
                if is_key[i] {
                    taps[i] = Some(buf.clone());
                }
                inputs[i] = buf;
            }
        }
        for &i in &self.order {
            if !self.has_part(i) {
                continue;
            }
            let t = &tracks[i];
            let mut buf = std::mem::take(&mut inputs[i]);
            if !ready[i] {
                let keys = self.keys_of(i, &taps, memory);
                let strip = memory.strips.get_mut(&t.id);
                let r = self.source(media, i, start, &mut buf, strip, &keys);
                if heard && !self.strip(i).is_default() {
                    self.meter_strip(i, r, memory.strips.get(&t.id));
                }
                if is_key[i] {
                    taps[i] = Some(buf.clone());
                }
            }
            // the timeline frame the signal is at here, so automation lands on the audio it was drawn for
            let at = start + self.total as i64 - self.behind[i] as i64;
            if let Some((_, after, _)) = self.tap.as_ref().filter(|t| t.0 == i) {
                if *after {
                    self.fader(i, &mut buf, at);
                }
                out.copy_from_slice(&buf);
                return;
            }
            if t.kind == TrackKind::Master {
                self.fader(i, &mut buf, at);
                if let Some((array, bed)) = &mut bed {
                    self.master_over(i, at, array.channels, bed);
                }
                if heard {
                    self.meter(i, &buf);
                }
                for (o, b) in out.iter_mut().zip(&buf) {
                    o[0] += b[0];
                    o[1] += b[1];
                }
            } else {
                let bed = bed.as_mut().map(|(a, b)| (*a, &mut **b));
                self.deliver(i, &mut buf, at, &mut inputs, memory, heard, bed);
            }
        }
    }

    /// Whether a track is needed for what is being listened to.
    fn has_part(&self, i: usize) -> bool {
        self.tap.as_ref().is_none_or(|t| t.2[i])
    }

    /// What one track gives, by itself: its input through its strip, and with `after` through its fader too, for `frames` from
    /// timeline frame `from`. Only the tracks that reach it are worked out.
    pub fn render_track(
        mut self,
        media: &dyn MediaSource,
        track: &str,
        after: bool,
        from: u64,
        frames: u64,
    ) -> Vec<[f32; 2]> {
        let Some(&i) = self.ids.get(track) else {
            return Vec::new();
        };
        let mut part = vec![false; self.s.tracks.len()];
        part[i] = true;
        // what reaches it comes before it in the order
        for &j in self.order.iter().rev() {
            part[j] |= self.feeds(j).any(|(d, _)| part[d])
                || (0..part.len()).any(|d| part[d] && self.keys[d].contains(&Some(j)));
        }
        self.tap = Some((i, after, part));
        // the block that starts at `s` has the track's frames from `s + ahead`
        let ahead = (self.total - self.behind[i]) as i64;
        let warm = self.total as i64 + (WARM_SECS * self.s.sample_rate as f64) as i64;
        let first = from as i64 - ahead;
        let end = first + frames as i64;
        let mut at = (first - warm).max(-(self.total as i64)).min(first);
        let mut memory = Memory::new();
        memory.follow(&self, media);
        let mut out = Vec::with_capacity(frames as usize);
        let mut buf = vec![[0.0f32; 2]; UNHEARD];
        while at < end {
            let n = ((end - at) as usize).min(UNHEARD);
            self.mix(media, &mut memory, at, &mut buf[..n], false, None);
            let skip = (first - at).clamp(0, n as i64) as usize;
            out.extend_from_slice(&buf[skip..n]);
            at += n as i64;
        }
        out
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
    fn fader(&self, i: usize, buf: &mut [[f32; 2]], start: i64) {
        let t = &self.s.tracks[i];
        let silenced = t.kind == TrackKind::Audio
            && self
                .soloed
                .as_ref()
                .is_some_and(|on| !on.contains(t.id.as_str()));
        let mut pan = (0.0, pan_gains(0.0));
        for (k, o) in buf.iter_mut().enumerate() {
            let c = self.lanes[i].at(t, (start + k as i64).max(0) as u64);
            if c.muted || silenced {
                *o = [0.0; 2];
                continue;
            }
            // a place says where it is, and the pan does not
            let side = if self.places[i].is_some() { 0.0 } else { c.pan };
            if pan.0 != side {
                pan = (side, pan_gains(side));
            }
            o[0] *= c.gain * pan.1[0];
            o[1] *= c.gain * pan.1[1];
        }
    }

    /// The master's fader over what the speakers play of the objects.
    fn master_over(&self, i: usize, start: i64, channels: usize, bed: &mut [f32]) {
        let t = &self.s.tracks[i];
        for (k, f) in bed.chunks_exact_mut(channels).enumerate() {
            let c = self.lanes[i].at(t, (start + k as i64).max(0) as u64);
            let g = if c.muted { 0.0 } else { c.gain };
            f.iter_mut().for_each(|v| *v *= g);
        }
    }

    /// Fader, then sends and the output route: add the result to the tracks it feeds.
    #[allow(clippy::too_many_arguments)]
    fn deliver(
        &self,
        i: usize,
        buf: &mut [[f32; 2]],
        start: i64,
        inputs: &mut [Vec<[f32; 2]>],
        memory: &mut Memory,
        heard: bool,
        bed: Option<(&Array, &mut [f32])>,
    ) {
        let t = &self.s.tracks[i];
        // pre-fader sends see the signal before the fader
        let before = t.sends.iter().any(|s| s.pre_fader).then(|| buf.to_vec());
        self.fader(i, buf, start);
        if heard {
            self.meter(i, buf);
        }
        let taps = |pre: bool| {
            t.sends
                .iter()
                .enumerate()
                .filter(move |(_, s)| s.pre_fader == pre)
        };
        for pre in [true, false] {
            let src = match &before {
                Some(b) if pre => b,
                _ => &*buf,
            };
            for (k, s) in taps(pre) {
                let ridden = self.moves[i].ride(k, src, start);
                let (src, gain) = match &ridden {
                    Some(moved) => (moved.as_slice(), 1.0),
                    None => (src, db_to_gain(s.gain_db)),
                };
                self.connect(i, &s.target, k + 1, gain, src, inputs, memory);
            }
        }
        if let Some(w) = &self.places[i] {
            if let Some((array, out)) = bed {
                // as late as what goes through the master, so that it stays in time with it
                let late = self.total - self.behind[i] - space::BLOCK;
                let edge = (t.id.clone(), String::new(), 0);
                let line = (memory.lines.entry(edge)).or_insert_with(|| DelayLine::new(late));
                buf.iter_mut().for_each(|f| *f = line.tick(*f));
                if let Some(p) = memory.placed.get_mut(&t.id) {
                    p.speakers(w, start - late as i64, array, buf, out);
                }
                return;
            }
            if let Some(p) = memory.placed.get_mut(&t.id) {
                p.ears(w, start, buf);
            }
        }
        if let Some(d) = self.route_of(i) {
            self.connect(i, &self.s.tracks[d].id, 0, 1.0, buf, inputs, memory);
        }
    }

    /// Add a signal to the input of the track it goes to, delayed when that track waits for something slower.
    #[allow(clippy::too_many_arguments)]
    fn connect(
        &self,
        from: usize,
        to: &str,
        which: usize,
        gain: f32,
        src: &[[f32; 2]],
        inputs: &mut [Vec<[f32; 2]>],
        memory: &mut Memory,
    ) {
        let Some(&dest) = self.ids.get(to) else {
            return;
        };
        let into = inputs[dest].iter_mut().zip(src);
        if self.delays.is_empty() {
            for (o, b) in into {
                o[0] += b[0] * gain;
                o[1] += b[1] * gain;
            }
            return;
        }
        let edge = (self.s.tracks[from].id.clone(), to.to_string(), which);
        let frames = self.delays.get(&edge).copied().unwrap_or(0);
        let line = memory
            .lines
            .entry(edge)
            .or_insert_with(|| DelayLine::new(frames));
        for (o, b) in into {
            let b = line.tick(*b);
            o[0] += b[0] * gain;
            o[1] += b[1] * gain;
        }
    }

    /// Render a whole span offline in blocks, as interleaved stereo.
    pub fn render_offline(
        &self,
        media: &dyn MediaSource,
        from: u64,
        frames: u64,
        block: usize,
    ) -> Vec<f32> {
        let mut memory = Memory::new();
        let mut out = Vec::with_capacity(frames as usize * 2);
        let mut buf = vec![[0.0f32; 2]; block.max(1)];
        let mut at = from;
        while at < from + frames {
            let n = ((from + frames - at) as usize).min(buf.len());
            self.render_with(media, &mut memory, at, &mut buf[..n]);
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
    memory: Mutex<Memory>,
    levels: Levels,
    /// Settings held by a hand while it records automation: each as a lane of one point that stands in for the one in the session.
    rides: Mutex<Vec<Lane>>,
    /// The loop range in session frames; an end of 0 means no loop.
    loop_start: std::sync::atomic::AtomicU64,
    loop_end: std::sync::atomic::AtomicU64,
}

impl Live {
    pub fn new(session: Session, media: MemoryMedia) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            state: std::sync::Mutex::new(LiveState { session, media }),
            memory: Mutex::new(Memory::new()),
            levels: Mutex::new(HashMap::new()),
            rides: Mutex::new(Vec::new()),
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
        for l in [self, other] {
            l.let_go(None);
            l.memory.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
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

    /// Hold a setting at a value, whatever its lane says, until it is let go.
    pub fn ride(&self, target: Target, value: f64) {
        let mut g = self.rides.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|l| l.target != target);
        g.push(Lane {
            target,
            points: vec![Point {
                frame: 0,
                value,
                curve: Curve::Step,
            }],
        });
    }

    /// Let a setting go back to its lane; all of them when none is named.
    pub fn let_go(&self, target: Option<&Target>) {
        let mut g = self.rides.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|l| target.is_some_and(|t| l.target != *t));
    }

    /// The session rate: the rate the timeline is rendered at.
    pub fn rate(&self) -> u32 {
        self.lock().session.sample_rate
    }

    /// The end of the last clip, in session frames.
    pub fn end(&self) -> u64 {
        Timeline::new(&self.lock().session).end()
    }

    /// The end of the last clip, and where the sound after it ends.
    pub fn ends(&self) -> (u64, u64) {
        let g = self.lock();
        let t = Timeline::new(&g.session);
        (t.end(), t.sound_end())
    }

    /// Render `out.len()` frames from timeline frame `start`.
    pub fn render(&self, start: u64, out: &mut [[f32; 2]]) {
        let g = self.lock();
        let mut memory = self.memory.lock().unwrap_or_else(|e| e.into_inner());
        let rides = self.rides.lock().unwrap_or_else(|e| e.into_inner());
        Timeline::ridden(&g.session, &rides)
            .with_meters(&self.levels)
            .render_with(&g.media, &mut memory, start, out);
    }

    /// The peak each track has reached since the last call, and start counting again.
    pub fn take_levels(&self) -> HashMap<String, f32> {
        std::mem::take(&mut *self.levels.lock().unwrap_or_else(|e| e.into_inner()))
    }
}
