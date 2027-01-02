//! A track that has a place in the room (M5): how it is heard from there.
//!
//! It is taken after its fader and comes back as what the two ears hear, or as what each speaker of an array plays. Everything is
//! worked out anew every [`BLOCK`] frames from where the track and the listener are then, and glides in between, so an object can move
//! as fast as it likes without a step in its sound. It adds exactly [`BLOCK`] frames of delay, which the mixer makes up for; the time
//! its sound takes through the air is heard only where its Doppler is on.

use crate::{lane_value, lanes};
use session_model::space::{dulled, heard, Heard, Listener, Place, OF_LISTENER, OF_PLACE};
use session_model::{Lane, Session, Track, TrackKind};

pub(crate) const BLOCK: usize = 128;
/// Metres in a second.
const SOUND: f64 = 343.0;
/// From the middle of the head to an ear.
const EAR: f64 = 0.0875;
/// The longest its sound can be on its way, in seconds.
pub(crate) const ON_THE_WAY: f64 = 2.0;

/// The speakers that objects are played on. Channels are in the order of the array; those without a direction get nothing.
pub struct Array {
    panner: audio_spatial::vbap::Panner,
    /// The channel of each speaker that has a direction.
    channel: Vec<usize>,
    pub channels: usize,
}

impl Array {
    /// From the azimuth and elevation of each channel in degrees, None for a subwoofer.
    pub fn new(speakers: &[Option<(f64, f64)>]) -> Result<Self, String> {
        let dirs: Vec<(f64, f64)> = speakers.iter().flatten().copied().collect();
        Ok(Self {
            panner: audio_spatial::vbap::Panner::new(&dirs)?,
            channel: (0..speakers.len())
                .filter(|&c| speakers[c].is_some())
                .collect(),
            channels: speakers.len(),
        })
    }
}

// ------------------------------------------------------------------------------------------------ where it is

/// A place with the lanes that move it, and the listener with theirs.
pub(crate) struct Whereabouts<'a> {
    place: &'a Place,
    moves: Vec<(usize, &'a Lane)>,
    listener: Listener,
    turns: Vec<(usize, &'a Lane)>,
}

impl<'a> Whereabouts<'a> {
    pub fn of(s: &'a Session, rides: &'a [Lane], t: &'a Track) -> Option<Self> {
        let place = t.place.as_ref().filter(|_| t.kind != TrackKind::Master)?;
        let master = s.tracks.iter().find(|t| t.kind == TrackKind::Master);
        let find = |track: &str, name: &str| {
            lanes(s, rides)
                .find(|l| l.target.track == track && l.target.param == name)
                .filter(|l| !l.points.is_empty())
        };
        Some(Self {
            place,
            moves: (OF_PLACE.iter().enumerate())
                .filter_map(|(k, m)| Some((k, find(&t.id, m.name)?)))
                .collect(),
            listener: s.listener,
            turns: (OF_LISTENER.iter().enumerate())
                .filter_map(|(k, m)| Some((k, find(&master?.id, m.name)?)))
                .collect(),
        })
    }

    fn at(&self, frame: u64) -> (Place, Listener) {
        let (mut p, mut l) = (self.place.clone(), self.listener);
        for (k, lane) in &self.moves {
            let m = &OF_PLACE[*k];
            *(m.of)(&mut p) = lane_value(lane, frame).clamp(m.min, m.max);
        }
        for (k, lane) in &self.turns {
            let m = &OF_LISTENER[*k];
            *(m.of)(&mut l) = lane_value(lane, frame).clamp(m.min, m.max);
        }
        (p, l)
    }
}

// ------------------------------------------------------------------------------------------------ how it sounds

/// What changes from block to block and glides in between.
#[derive(Clone, Copy, Default)]
struct Now {
    gain: f64,
    /// How much the low-pass lets through, 1 for all.
    open: f64,
    /// Frames its sound is on its way.
    delay: f64,
    /// How much its two sides differ.
    apart: f64,
    ears: [f64; 2],
}

/// What the placed tracks of one renderer share: the head model.
#[derive(Default)]
pub(crate) struct Room {
    #[cfg(windows)]
    head: Option<audio_hrtf::Head>,
}

impl Room {
    #[cfg(windows)]
    fn ears(&mut self, rate: u32) -> Option<audio_hrtf::Ears> {
        if !self.head.as_ref().is_some_and(|h| h.is_chosen()) {
            self.head = audio_hrtf::Head::new(rate).ok();
        }
        audio_hrtf::Ears::new(self.head.as_ref()?).ok()
    }
}

/// What a placed track remembers.
pub(crate) struct Placed {
    rate: f64,
    #[cfg(windows)]
    ears: Option<audio_hrtf::Ears>,
    /// The sound on its way, as it left.
    air: Vec<[f32; 2]>,
    wrote: usize,
    low: [f64; 2],
    /// Makes the two sides of a wide object differ, in such a way that their sum is the sound itself.
    smear: [(Vec<f32>, usize); 2],
    now: Option<Now>,
    /// What it glided from and to in the last block.
    edge: (Now, Now),
    /// The gain of each speaker, for each of the two sides.
    speakers: [Vec<f64>; 2],
    fill: usize,
    input: [[f32; 2]; BLOCK],
    play: [[f32; 2]; BLOCK],
    /// The same for an array of speakers, one channel after another in each frame.
    bed: Vec<f32>,
}

impl Placed {
    pub fn new(rate: u32, room: &mut Room) -> Self {
        let line = |secs: f64| (vec![0.0; (secs * rate as f64) as usize + 1], 0);
        Self {
            rate: rate as f64,
            #[cfg(windows)]
            ears: room.ears(rate),
            air: vec![
                [0.0; 2];
                ((ON_THE_WAY * rate as f64) as usize + BLOCK + 4).next_power_of_two()
            ],
            wrote: 0,
            low: [0.0; 2],
            smear: [line(0.0113), line(0.0041)],
            now: None,
            edge: (Now::default(), Now::default()),
            speakers: [Vec::new(), Vec::new()],
            fill: 0,
            input: [[0.0; 2]; BLOCK],
            play: [[0.0; 2]; BLOCK],
            bed: Vec::new(),
        }
    }

    /// For headphones: `buf` becomes what the ears hear. `at` is the timeline frame of its first frame.
    pub fn ears(&mut self, w: &Whereabouts, at: i64, buf: &mut [[f32; 2]]) {
        for (k, f) in buf.iter_mut().enumerate() {
            self.input[self.fill] = *f;
            *f = self.play[self.fill];
            self.fill += 1;
            if self.fill == BLOCK {
                self.fill = 0;
                let (sides, now) = self.sides(w, at + k as i64 + 1);
                self.hear(&sides, &now);
            }
        }
    }

    /// For speakers: what each of them plays is added to `out`, one channel after another in each frame.
    pub fn speakers(
        &mut self,
        w: &Whereabouts,
        at: i64,
        array: &Array,
        buf: &[[f32; 2]],
        out: &mut [f32],
    ) {
        let n = array.channels;
        self.bed.resize(n * BLOCK, 0.0);
        for (k, (f, o)) in buf.iter().zip(out.chunks_exact_mut(n)).enumerate() {
            self.input[self.fill] = *f;
            let ready = &self.bed[self.fill * n..][..n];
            o.iter_mut().zip(ready).for_each(|(o, v)| *o += v);
            self.fill += 1;
            if self.fill == BLOCK {
                self.fill = 0;
                let (sides, now) = self.sides(w, at + k as i64 + 1);
                self.spread_out(array, &sides, &now);
            }
        }
    }

    /// The block that is full, as its two sides with distance, air and movement on them. `end` is the timeline frame after it.
    fn sides(&mut self, w: &Whereabouts, end: i64) -> ([[f32; BLOCK]; 2], Heard) {
        let (place, listener) = w.at(end.max(0) as u64);
        let h = heard(&place, &listener);
        let metres = if place.air { h.distance } else { 0.0 };
        let wide = (h.half_width / 60.0).min(1.0);
        // an object close to the head is nearer to one ear than to the other
        let d = h.distance.max(0.25);
        let side = h.azimuth.to_radians().sin() * h.elevation.to_radians().cos() * d;
        let ear = |x: f64| {
            let to = (d * d - 2.0 * side * x + x * x).sqrt();
            (d / to).clamp(0.5, 2.0)
        };
        let to = Now {
            gain: h.gain,
            open: dulled(self.rate as u32, metres, h.away),
            delay: (h.distance / SOUND * place.doppler).min(ON_THE_WAY) * self.rate,
            apart: 0.7 * wide,
            ears: [ear(-EAR), ear(EAR)],
        };
        let from = self.now.replace(to).unwrap_or(to);
        let mut out = [[0.0f32; BLOCK]; 2];
        let mask = self.air.len() - 1;
        for (k, x) in self.input.iter().enumerate() {
            let t = (k + 1) as f64 / BLOCK as f64;
            let glide = |a: f64, b: f64| a + (b - a) * t;
            self.air[self.wrote & mask] = *x;
            // between four frames of what left: a third-degree curve, and the frame itself when it stands still
            let back = glide(from.delay, to.delay);
            let (whole, part) = (back.floor(), back.fract());
            let i = self.wrote.wrapping_sub(whole as usize);
            let left = |n: isize, c: usize| self.air[i.wrapping_add_signed(-n) & mask][c] as f64;
            let (gain, open) = (glide(from.gain, to.gain), glide(from.open, to.open));
            let mut y = [0.0f64; 2];
            for (c, y) in y.iter_mut().enumerate() {
                let v = if part == 0.0 {
                    left(0, c)
                } else {
                    // the newest frame has none after it yet: a frame later is far too little to hear
                    let (a, b, d) = (left(0, c), left(1, c), left(2, c));
                    let z = if whole >= 1.0 { left(-1, c) } else { a };
                    let (p, q) = (part, 1.0 - part);
                    a * q + b * p
                        - p * q * ((2.0 - p) * (z - 2.0 * a + b) + (1.0 + p) * (a - 2.0 * b + d))
                            / 6.0
                };
                self.low[c] += open * (v - self.low[c]);
                *y = self.low[c] * gain;
            }
            self.wrote = self.wrote.wrapping_add(1);
            let (mid, own) = ((y[0] + y[1]) / 2.0, (y[0] - y[1]) / 2.0);
            let mut s = mid as f32;
            for (line, at) in &mut self.smear {
                let old = line[*at];
                let new = s + 0.6 * old;
                s = old - 0.6 * new;
                line[*at] = new;
                *at = (*at + 1) % line.len();
            }
            let apart = glide(from.apart, to.apart);
            let (even, diff) = (1.0 / (1.0 + apart * apart).sqrt(), own + apart * s as f64);
            // each side is half of the whole: together they are as loud as the track was in the middle
            out[0][k] = (0.5 * even * (mid + diff)) as f32;
            out[1][k] = (0.5 * even * (mid - diff)) as f32;
        }
        if self.low.iter().any(|v| v.abs() < 1e-20) {
            self.low = self.low.map(|v| if v.abs() < 1e-20 { 0.0 } else { v });
        }
        self.edge = (from, to);
        (out, h)
    }

    fn hear(&mut self, sides: &[[f32; BLOCK]; 2], h: &Heard) {
        let mut out = [[0.0f32; 2]; BLOCK];
        // inside the head there is no direction
        let inside = (1.0 - h.distance / 0.25).clamp(0.0, 1.0) as f32;
        for (p, side) in sides.iter().enumerate() {
            let (az, el) = point(h, p);
            #[cfg(windows)]
            if let Some(e) = &mut self.ears {
                e.add(p, az, el, side, &mut out);
                continue;
            }
            // without a head model it is panned
            let x = az.to_radians().sin() * el.to_radians().cos();
            let a = (x + 1.0) * std::f64::consts::FRAC_PI_4;
            let (l, r) = ((a.cos() * 1.414) as f32, (a.sin() * 1.414) as f32);
            for (o, v) in out.iter_mut().zip(side) {
                o[0] += v * l;
                o[1] += v * r;
            }
        }
        let (from, to) = self.edge;
        for (k, o) in out.iter_mut().enumerate() {
            let t = (k + 1) as f64 / BLOCK as f64;
            let plain = sides[0][k] + sides[1][k];
            for c in 0..2 {
                let near = (from.ears[c] + (to.ears[c] - from.ears[c]) * t) as f32;
                o[c] = (o[c] * near) * (1.0 - inside) + plain * inside;
            }
        }
        self.play = out;
    }

    fn spread_out(&mut self, array: &Array, sides: &[[f32; BLOCK]; 2], h: &Heard) {
        let n = array.channels;
        self.bed.fill(0.0);
        let mut gains = vec![0.0; array.panner.speakers()];
        for (p, side) in sides.iter().enumerate() {
            let (az, el) = point(h, p);
            array.panner.gains_into(az, el, &mut gains);
            let was = &mut self.speakers[p];
            if was.len() != gains.len() {
                *was = gains.clone();
            }
            for ((g, was), &c) in gains.iter().zip(was.iter_mut()).zip(&array.channel) {
                if *g == 0.0 && *was == 0.0 {
                    continue;
                }
                for (k, v) in side.iter().enumerate() {
                    let t = (k + 1) as f64 / BLOCK as f64;
                    self.bed[k * n + c] += *v * (*was + (*g - *was) * t) as f32;
                }
                *was = *g;
            }
        }
    }
}

/// The direction of one of the two sides of an object: each is in the middle of its half.
fn point(h: &Heard, side: usize) -> (f64, f64) {
    let off = h.half_width / 2.0 * if side == 0 { -1.0 } else { 1.0 };
    (h.azimuth + off, h.elevation)
}
