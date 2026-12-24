//! The 3D mode: a stereo song is split into a centre, left and right, ambience around and ambience above, and each part is
//! placed in the room around the listener.
//!
//! The split is the upmixer's (`audio-upmix`). The parts are then point sources: to **headphones** through the HRTF, to
//! **5.1, 7.1 or 7.1.4** by VBAP over the real speaker directions. Movement is worked out every [`STEP`] frames of the
//! stream, not once per audio block, so what is heard live and what is exported are the same whatever the block size.

use audio_hrtf::{standard_speakers, VirtualSpeaker, VirtualSurround};
use audio_spatial::vbap::Panner;
use audio_types::ChannelLayout;
use audio_upmix::{LfeMode, UpmixParams, Upmixer};

/// Centre, left, right, side left/right, rear left/right, above left/right.
pub const PARTS: usize = 9;
/// Parts from this index on are overhead and only sound in the Dome scene.
const FIRST_ABOVE: usize = 7;
/// Frames between two updates of the directions.
const STEP: usize = 128;
/// The width, in degrees, at which the angles of [`Scene::angles`] apply.
const SCENE_WIDTH: f32 = 140.0;
const MAX_PANNED: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scene {
    Stage,
    #[default]
    Wide,
    Surround,
    Dome,
}

impl Scene {
    /// Azimuth of the left/right, side and rear pairs at the reference width.
    fn angles(self) -> [f32; 3] {
        match self {
            Self::Stage => [40.0, 65.0, 110.0],
            Self::Wide => [50.0, 90.0, 140.0],
            Self::Surround => [60.0, 105.0, 150.0],
            Self::Dome => [50.0, 90.0, 140.0],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Room {
    Dry,
    #[default]
    Studio,
    Hall,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motion {
    #[default]
    Still,
    /// The parts sway a little, slowly.
    Drift,
    /// The whole scene turns around the listener.
    Rotate,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpaceParams {
    pub scene: Scene,
    /// How far apart left and right sit around the listener, 60..180 degrees.
    pub width_deg: f32,
    /// Lifts the whole scene, 0..45 degrees.
    pub height_deg: f32,
    /// 0.5 is close, 2.0 far.
    pub distance: f32,
    /// How much of the middle stays a solid centre in front, 0..1.
    pub focus: f32,
    /// Ambience sent to the sides and back, 0..1.
    pub around: f32,
    /// Ambience sent to the ceiling, 0..1 (Dome only).
    pub above: f32,
    pub room: Room,
    pub motion: Motion,
    pub turn_secs: f32,
    pub turn_right: bool,
    pub listener_yaw_deg: f32,
    /// `Stereo` is headphones; 5.1, 7.1 or 7.1.4 are speakers.
    pub target: ChannelLayout,
}

impl Default for SpaceParams {
    /// The Wide scene, still, on headphones.
    fn default() -> Self {
        Self {
            scene: Scene::Wide,
            width_deg: 140.0,
            height_deg: 15.0,
            distance: 1.0,
            focus: 0.7,
            around: 0.45,
            above: 0.0,
            room: Room::Studio,
            motion: Motion::Still,
            turn_secs: 20.0,
            turn_right: true,
            listener_yaw_deg: 0.0,
            target: ChannelLayout::Stereo,
        }
    }
}

impl SpaceParams {
    pub fn sanitised(self) -> Self {
        let fin = |v: f32, lo: f32, hi: f32, neutral: f32| {
            if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                neutral
            }
        };
        Self {
            width_deg: fin(self.width_deg, 60.0, 180.0, 140.0),
            height_deg: fin(self.height_deg, 0.0, 45.0, 0.0),
            distance: fin(self.distance, 0.5, 2.0, 1.0),
            focus: fin(self.focus, 0.0, 1.0, 0.7),
            around: fin(self.around, 0.0, 1.0, 0.45),
            above: fin(self.above, 0.0, 1.0, 0.0),
            turn_secs: fin(self.turn_secs, 2.0, 120.0, 20.0),
            listener_yaw_deg: fin(self.listener_yaw_deg, -720.0, 720.0, 0.0),
            ..self
        }
    }

    /// `(azimuth, elevation)` of each part, degrees, clockwise from straight ahead, before movement.
    pub fn directions(&self) -> [(f32, f32); PARTS] {
        let k = self.width_deg / SCENE_WIDTH;
        let [front, side, rear] = self.scene.angles().map(|a| (a * k).min(175.0));
        let h = self.height_deg;
        let top = (40.0 + 0.6 * h).min(80.0);
        [
            (0.0, h),
            (-front, h),
            (front, h),
            (-side, h),
            (side, h),
            (-rear, h),
            (rear, h),
            (-40.0, top),
            (40.0, top),
        ]
    }

    fn upmix(&self) -> UpmixParams {
        UpmixParams {
            centre_level: self.focus,
            surround_level: self.around,
            decorrelation: 0.6,
            lfe: LfeMode::Off,
            rear_delay_ms: 12.0,
            rear_cut_hz: 9000.0,
            front_width: 1.0,
            decode: Default::default(),
        }
    }

    fn height_level(&self) -> f32 {
        if self.scene == Scene::Dome {
            self.above
        } else {
            0.0
        }
    }
}

enum Out {
    Speakers {
        panner: Panner,
        channels: Vec<usize>,
        out_channels: usize,
        cur: Vec<f32>,
        target: Vec<f32>,
        k: f32,
    },
    Headphones(Box<VirtualSurround>),
}

// ---------------------------------------------------------------- early reflections

/// `(milliseconds, Studio gain, Hall gain)`.
const TAPS: [(f32, f32, f32); 9] = [
    (7.0, 0.16, 0.0),
    (11.0, 0.13, 0.0),
    (17.0, 0.11, 0.0),
    (19.0, 0.0, 0.22),
    (23.0, 0.08, 0.0),
    (31.0, 0.0, 0.18),
    (47.0, 0.0, 0.15),
    (67.0, 0.0, 0.11),
    (89.0, 0.0, 0.08),
];

struct Reflections {
    line: Vec<f32>,
    frames: usize,
    pos: usize,
    channels: usize,
    lfe: Option<usize>,
    delays: [usize; TAPS.len()],
    gain: [f32; TAPS.len()],
    k: f32,
}

impl Reflections {
    fn new(sample_rate: u32, layout: ChannelLayout, room: Room) -> Self {
        let channels = layout.channel_count();
        let delays = TAPS.map(|t| (t.0 * 0.001 * sample_rate as f32) as usize);
        // room for the longest tap plus the small per-channel offset
        let frames = delays.iter().copied().max().unwrap_or(1) + 41 * channels + 1;
        Self {
            line: vec![0.0; frames * channels],
            frames,
            pos: 0,
            channels,
            lfe: layout
                .positions()
                .iter()
                .position(|p| *p == audio_types::SpeakerPosition::Lfe),
            delays,
            gain: Self::gains(room),
            k: 1.0 - (-1.0 / (0.05 * sample_rate as f32)).exp(),
        }
    }

    fn gains(room: Room) -> [f32; TAPS.len()] {
        TAPS.map(|t| match room {
            Room::Dry => 0.0,
            Room::Studio => t.1,
            Room::Hall => t.2,
        })
    }

    fn process(&mut self, io: &mut [f32], room: Room) {
        let to = Self::gains(room);
        let (ch, len) = (self.channels, self.frames);
        for frame in io.chunks_exact_mut(ch) {
            self.line[self.pos * ch..(self.pos + 1) * ch].copy_from_slice(frame);
            let mut energy = 0.0f32;
            for (g, t) in self.gain.iter_mut().zip(to) {
                *g += self.k * (t - *g);
                if (t - *g).abs() < 1e-5 {
                    *g = t;
                }
                energy += *g * *g;
            }
            if energy > 0.0 {
                // reflections add energy: the direct sound gives way so the room does not make the song louder
                let trim = 1.0 / (1.0 + energy).sqrt();
                for (c, s) in frame.iter_mut().enumerate() {
                    if Some(c) == self.lfe {
                        continue;
                    }
                    let mut wet = 0.0;
                    for (i, (&d, &g)) in self.delays.iter().zip(&self.gain).enumerate() {
                        // on two ears every other reflection arrives from the opposite side
                        let from = if ch == 2 && i % 2 == 0 { 1 - c } else { c };
                        let at = (self.pos + len - d - 41 * c) % len;
                        wet += g * self.line[at * ch + from];
                    }
                    *s = (*s + wet) * trim;
                }
            }
            self.pos = (self.pos + 1) % len;
        }
    }

    fn reset(&mut self) {
        self.line.fill(0.0);
        self.pos = 0;
    }
}

// ---------------------------------------------------------------- the renderer

pub struct SpaceProc {
    params: SpaceParams,
    up: Upmixer,
    split: Vec<f32>,
    height: Vec<f32>,
    parts: Vec<f32>,
    out: Out,
    room: Reflections,
    /// Frames into the current step.
    into_step: usize,
    /// Turn of the scene, degrees.
    turn: f64,
    /// Seconds of drifting.
    clock: f64,
    step_secs: f64,
}

impl SpaceProc {
    pub fn new(sample_rate: u32, params: SpaceParams, max_frames: usize) -> Result<Self, String> {
        let params = params.sanitised();
        let up = Upmixer::new(sample_rate, ChannelLayout::Surround71, params.upmix())?;
        let out = match params.target {
            ChannelLayout::Stereo => {
                let speakers = params
                    .directions()
                    .iter()
                    .map(|&(az, el)| VirtualSpeaker {
                        azimuth_deg: az,
                        elevation_deg: el,
                        gain: 0.0,
                        spatialize: true,
                    })
                    .collect();
                Out::Headphones(Box::new(VirtualSurround::with_speakers(
                    sample_rate,
                    speakers,
                )?))
            }
            target @ (ChannelLayout::Surround51
            | ChannelLayout::Surround71
            | ChannelLayout::Surround714) => {
                let out_channels = target.channel_count();
                let layout = standard_speakers(out_channels)
                    .ok_or("no speaker positions for this layout")?;
                let mut dirs = Vec::new();
                let mut channels = Vec::new();
                for (c, s) in layout.iter().enumerate().filter(|(_, s)| s.spatialize) {
                    dirs.push((s.azimuth_deg as f64, s.elevation_deg as f64));
                    channels.push(c);
                }
                let panner = Panner::new(&dirs)?;
                if panner.speakers() > MAX_PANNED {
                    return Err("too many speakers for the 3D mode".into());
                }
                Out::Speakers {
                    panner,
                    channels,
                    out_channels,
                    cur: vec![0.0; PARTS * out_channels],
                    target: vec![0.0; PARTS * out_channels],
                    k: 1.0 - (-1.0 / (0.010 * sample_rate as f64)).exp() as f32,
                }
            }
            other => {
                return Err(format!(
                    "the 3D mode renders to headphones, 5.1, 7.1 or 7.1.4, not {other}"
                ))
            }
        };
        let mut me = Self {
            params,
            up,
            split: vec![0.0; max_frames * 8],
            height: vec![0.0; max_frames * 2],
            parts: vec![0.0; max_frames * PARTS],
            out,
            room: Reflections::new(sample_rate, params.target, params.room),
            into_step: 0,
            turn: 0.0,
            clock: 0.0,
            step_secs: STEP as f64 / sample_rate as f64,
        };
        me.place();
        if let Out::Speakers { cur, target, .. } = &mut me.out {
            cur.copy_from_slice(target); // start where we are going
        }
        Ok(me)
    }

    pub fn params(&self) -> &SpaceParams {
        &self.params
    }

    pub fn latency_frames(&self) -> usize {
        match &self.out {
            Out::Headphones(vs) => vs.latency_frames(),
            Out::Speakers { .. } => 0,
        }
    }

    /// The turn of the scene in radians (0 = front, clockwise) while it rotates.
    pub fn phase(&self) -> Option<f64> {
        (self.params.motion == Motion::Rotate).then(|| self.turn.rem_euclid(360.0).to_radians())
    }

    /// Change the live settings. Never allocates. A change of target needs a new renderer.
    pub fn set_params(&mut self, p: SpaceParams) {
        let p = SpaceParams {
            target: self.params.target,
            ..p.sanitised()
        };
        if p == self.params {
            return;
        }
        if p.motion != Motion::Rotate {
            self.turn = 0.0;
        }
        self.params = p;
        self.up.set_params(p.upmix());
        self.place();
    }

    /// Send the current directions and levels to the renderer.
    fn place(&mut self) {
        let p = self.params;
        let near = p.distance.powf(-0.5);
        let mut placed = [(0.0f32, 0.0f32, 0.0f32); PARTS];
        for (i, (slot, (az, el))) in placed.iter_mut().zip(p.directions()).enumerate() {
            let (mut az, mut el) = (az - p.listener_yaw_deg, el);
            match p.motion {
                Motion::Still => {}
                Motion::Drift => {
                    let t = self.clock as f32;
                    az += 8.0 * (std::f32::consts::TAU * t / 13.0 + 1.7 * i as f32).sin();
                    el += 3.0 * (std::f32::consts::TAU * t / 19.0 + i as f32).sin();
                }
                Motion::Rotate => az += self.turn.rem_euclid(360.0) as f32,
            }
            let on = i < FIRST_ABOVE || p.height_level() > 0.0;
            *slot = (az, el.clamp(0.0, 90.0), if on { near } else { 0.0 });
        }
        match &mut self.out {
            Out::Headphones(vs) => {
                // the HRTF renderer divides by the square root of the number of feeds, which suits unrelated programmes;
                // these are parts of one, whose powers already add up to the song
                let whole = (PARTS as f32).sqrt();
                let dirs = placed.map(|(a, e, g)| (a, e, g * whole));
                vs.set_directions(&dirs);
            }
            Out::Speakers {
                panner,
                channels,
                out_channels,
                target,
                ..
            } => {
                target.fill(0.0);
                for (i, &(az, el, g)) in placed.iter().enumerate() {
                    let mut gains = [0.0f64; MAX_PANNED];
                    panner.gains_into(az as f64, el as f64, &mut gains);
                    for (s, &c) in channels.iter().enumerate() {
                        target[i * *out_channels + c] = gains[s] as f32 * g;
                    }
                }
            }
        }
    }

    /// `input` is interleaved stereo; `output` is interleaved in the target layout.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        let oc = self.params.target.channel_count();
        let frames = input.len() / 2;
        let (split, height) = (
            &mut self.split[..frames * 8],
            &mut self.height[..frames * 2],
        );
        self.up
            .process_with_height(input, split, height, self.params.height_level());
        // FL FR FC LFE BL BR SL SR, plus the overhead pair, into the order of the parts
        for ((part, s), h) in self
            .parts
            .chunks_exact_mut(PARTS)
            .zip(split.chunks_exact(8))
            .zip(height.chunks_exact(2))
        {
            part.copy_from_slice(&[s[2], s[0], s[1], s[6], s[7], s[4], s[5], h[0], h[1]]);
        }
        let mut done = 0;
        while done < frames {
            let n = (STEP - self.into_step).min(frames - done);
            let input = &self.parts[done * PARTS..(done + n) * PARTS];
            let out = &mut output[done * oc..(done + n) * oc];
            match &mut self.out {
                Out::Headphones(vs) => vs.process(input, out),
                Out::Speakers { cur, target, k, .. } => {
                    for (x, y) in input.chunks_exact(PARTS).zip(out.chunks_exact_mut(oc)) {
                        y.fill(0.0);
                        for (i, &x) in x.iter().enumerate() {
                            let row = &mut cur[i * oc..(i + 1) * oc];
                            for (c, v) in row.iter_mut().enumerate() {
                                *v += (target[i * oc + c] - *v) * *k;
                                y[c] += x * *v;
                            }
                        }
                    }
                }
            }
            done += n;
            self.into_step += n;
            if self.into_step == STEP {
                self.into_step = 0;
                match self.params.motion {
                    Motion::Still => {}
                    Motion::Drift => {
                        self.clock += self.step_secs;
                        self.place();
                    }
                    Motion::Rotate => {
                        let way = if self.params.turn_right { 1.0 } else { -1.0 };
                        self.turn += way * 360.0 * self.step_secs / self.params.turn_secs as f64;
                        self.place();
                    }
                }
            }
        }
        self.room
            .process(&mut output[..frames * oc], self.params.room);
    }

    pub fn reset(&mut self) {
        if let Out::Headphones(vs) = &mut self.out {
            vs.reset();
        }
        self.room.reset();
        self.into_step = 0;
        self.turn = 0.0;
        self.clock = 0.0;
        self.place();
        if let Out::Speakers { cur, target, .. } = &mut self.out {
            cur.copy_from_slice(target);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Graph, GraphConfig, Mode};
    use audio_diagnostics as diag;

    fn render(p: SpaceParams, input: &[f32], block: usize) -> Vec<f32> {
        let mut cfg = GraphConfig::new(Mode::Space3d(p));
        cfg.params.limiter_enabled = false;
        let oc = p.target.channel_count();
        let mut g = Graph::new(48000, 2, p.target, cfg, 4096).unwrap();
        let mut out = vec![0.0; input.len() / 2 * oc];
        for (i, o) in input.chunks(block * 2).zip(out.chunks_mut(block * oc)) {
            g.process(i, o);
        }
        out
    }

    fn rms(x: &[f32], channels: usize, c: usize, from: usize, to: usize) -> f64 {
        let v: Vec<f64> = x
            .chunks_exact(channels)
            .skip(from)
            .take(to - from)
            .map(|f| (f[c] as f64).powi(2))
            .collect();
        (v.iter().sum::<f64>() / v.len() as f64).sqrt()
    }

    fn dry(target: ChannelLayout) -> SpaceParams {
        SpaceParams {
            target,
            room: Room::Dry,
            ..Default::default()
        }
    }

    #[test]
    fn a_mono_song_stays_in_front_on_speakers() {
        let x = diag::sine(48000, 1.0, 500.0, 0.3, 2).samples;
        let out = render(dry(ChannelLayout::Surround714), &x, 512);
        let front = rms(&out, 12, 2, 24000, 48000);
        assert!(front > 0.05, "the centre carries it: {front}");
        for c in [4, 5, 10, 11] {
            assert!(
                rms(&out, 12, c, 24000, 48000) < 0.01,
                "channel {c} should be quiet"
            );
        }
    }

    /// Stereo noise whose sides differ, so there is ambience to place.
    fn wide_noise(secs: f64) -> Vec<f32> {
        let mut x = diag::pink_noise(48000, secs, 0.3, 2).samples;
        let dry = x.clone();
        for (i, f) in x.chunks_exact_mut(2).enumerate().skip(480) {
            f[1] = dry[(i - 480) * 2];
        }
        x
    }

    #[test]
    fn dome_sends_ambience_overhead_and_other_scenes_do_not() {
        let x = wide_noise(1.0);
        let tops = |p: SpaceParams| {
            let out = render(p, &x, 512);
            (8..12).map(|c| rms(&out, 12, c, 24000, 48000)).sum::<f64>()
        };
        let wide = tops(SpaceParams {
            height_deg: 0.0,
            above: 1.0,
            ..dry(ChannelLayout::Surround714)
        });
        let dome = tops(SpaceParams {
            scene: Scene::Dome,
            height_deg: 0.0,
            above: 1.0,
            ..dry(ChannelLayout::Surround714)
        });
        assert!(dome > wide + 0.01, "dome {dome} wide {wide}");
    }

    #[test]
    fn what_is_heard_does_not_depend_on_the_block_size_while_moving() {
        let x = wide_noise(0.5);
        for motion in [Motion::Rotate, Motion::Drift] {
            let p = SpaceParams {
                motion,
                turn_secs: 4.0,
                target: ChannelLayout::Surround71,
                ..Default::default()
            };
            let (a, b) = (render(p, &x, 1024), render(p, &x, 97));
            let worst = a
                .iter()
                .zip(&b)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(worst < 1e-5, "{motion:?}: {worst}");
        }
    }

    #[test]
    fn scene_angles_follow_the_width() {
        let wide = SpaceParams::default().directions();
        assert_eq!((wide[1].0, wide[4].0, wide[6].0), (-50.0, 90.0, 140.0));
        let narrow = SpaceParams {
            width_deg: 70.0,
            ..Default::default()
        }
        .directions();
        assert_eq!((narrow[1].0, narrow[4].0, narrow[6].0), (-25.0, 45.0, 70.0));
    }
}
