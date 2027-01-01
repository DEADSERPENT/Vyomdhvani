//! The serial reference engine: the fixed pipeline the application ran before it moved onto the graph engine.
//! Kept unchanged as the reference the graph-engine `Graph` is compared against, bit for bit, in `engine.rs` tests.
//!
//! Stages: normalise input -> EQ -> mode (bypass / orbit / upmix / HRTF orbit / virtual surround)
//! -> bass management -> output gain -> limiter -> meters. Everything is allocated in
//! `new`/`prepare_chain`; `process` never allocates, locks or does I/O. Mode changes are built
//! off-thread as a `Chain`, installed at a block boundary and crossfaded; the retired chain is
//! handed back through `take_retired` so it is never freed on the render thread.
//!
//! Latency compensation: HRTF modes add one 128-frame block of delay. A chain can be padded to a
//! common latency (`pad_latency`), so switching modes never comb-filters during the crossfade.

use audio_dsp::fx::{FxChain, FxSettings};
use audio_dsp::{
    db_to_lin, BandKind, EqBand, Limiter, Meters, ParametricEq, Smoothed, MAX_EQ_BANDS,
};
use audio_hrtf::{BinauralOrbit, VirtualSurround, LATENCY_FRAMES as HRTF_LATENCY};
use audio_spatial::{OrbitParams, OrbitProcessor};
use audio_types::ChannelLayout;
use audio_upmix::{BassManager, UpmixParams, Upmixer};
use std::sync::Arc;

use crate::objects::{ObjectsParams, ObjectsProc};
use crate::space::{SpaceParams, SpaceProc};
use crate::speakers::{SpeakerStage, Speakers};
use audio_hrtf::BinauralOrbitParams;

pub(crate) mod nodes;

use crate::convert::{Converter, FoldSettings};

pub const CROSSFADE_MS: f64 = 30.0;

/// Latency (frames) of the HRTF modes; use as `pad_latency` to make every mode match.
pub const HRTF_BLOCK_LATENCY: usize = HRTF_LATENCY;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Pass the source through (mono is widened to stereo; multichannel is down-mixed to stereo
    /// only when the target is stereo).
    Bypass,
    /// Equal-power stereo pan trajectory.
    Orbit(OrbitParams),
    /// To the target layout: stereo is upmixed to 5.1 / 7.1, and a source with more channels is converted.
    Upmix(UpmixParams),
    /// 8D orbit rendered with a real HRTF (full 360 degrees). Headphones.
    BinauralOrbit(BinauralOrbitParams),
    /// Virtual 5.1 headphones: stereo is upmixed to 5.1 (5.1/7.1 sources go straight in) and each
    /// speaker feed is rendered through the HRTF.
    VirtualSurround(UpmixParams),
    /// Virtual 7.1 headphones: like `VirtualSurround`, with side and back speakers (7.1 sources go straight in).
    VirtualSurround71(UpmixParams),
    /// Every input channel is a source with its own position, rendered to speakers (VBAP) or headphones (HRTF).
    Objects(ObjectsParams),
    /// A stereo song split into parts and placed around the listener, on headphones or speakers.
    Space3d(SpaceParams),
}

/// How many channels can have an EQ curve of their own.
pub const MAX_OWN_EQ: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqSettings {
    pub bands: [EqBand; MAX_EQ_BANDS],
    pub count: usize,
}

impl EqSettings {
    pub const FLAT: Self = Self {
        bands: [EqBand {
            kind: BandKind::Peaking,
            freq: 1000.0,
            gain_db: 0.0,
            q: 1.0,
        }; MAX_EQ_BANDS],
        count: 0,
    };
    pub fn from_bands(b: &[EqBand]) -> Self {
        let mut s = Self::FLAT;
        s.count = b.len().min(MAX_EQ_BANDS);
        s.bands[..s.count].copy_from_slice(&b[..s.count]);
        s
    }
}

/// Check a stereo output by ear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MonitorCheck {
    #[default]
    Off,
    /// Both ears hear (L + R) / 2.
    Mono,
    /// Both ears hear the left channel.
    Left,
    /// Both ears hear the right channel.
    Right,
    Swap,
}

/// What is changed for listening only: the stereo check, and solo / mute of single speakers (bit `n` = channel `n`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Monitor {
    pub check: MonitorCheck,
    pub solo: u16,
    pub mute: u16,
}

impl Monitor {
    pub const OFF: Self = Self {
        check: MonitorCheck::Off,
        solo: 0,
        mute: 0,
    };

    fn channel_gain(&self, c: usize) -> f32 {
        let bit = 1u16.checked_shl(c as u32).unwrap_or(0);
        let heard = (self.solo == 0 || self.solo & bit != 0) && self.mute & bit == 0;
        if heard {
            1.0
        } else {
            0.0
        }
    }
}

const MONITOR_CHANNELS: usize = 16;

/// Applies a [`Monitor`] with a short glide, so switching never clicks. Untouched audio passes bit for bit.
pub(crate) struct MonitorStage {
    gain: [f32; MONITOR_CHANNELS],
    gain_to: [f32; MONITOR_CHANNELS],
    /// Stereo matrix `[l<-l, l<-r, r<-l, r<-r]`.
    matrix: [f32; 4],
    matrix_to: [f32; 4],
    k: f32,
    /// Nothing has been processed yet: a setting made now takes effect at once.
    fresh: bool,
}

const STRAIGHT: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

impl MonitorStage {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            gain: [1.0; MONITOR_CHANNELS],
            gain_to: [1.0; MONITOR_CHANNELS],
            matrix: STRAIGHT,
            matrix_to: STRAIGHT,
            k: 1.0 - (-1.0 / (0.005 * sample_rate as f32)).exp(),
            fresh: true,
        }
    }

    pub fn set(&mut self, m: Monitor) {
        for (c, g) in self.gain_to.iter_mut().enumerate() {
            *g = m.channel_gain(c);
        }
        self.matrix_to = match m.check {
            MonitorCheck::Off => STRAIGHT,
            MonitorCheck::Mono => [0.5; 4],
            MonitorCheck::Left => [1.0, 0.0, 1.0, 0.0],
            MonitorCheck::Right => [0.0, 1.0, 0.0, 1.0],
            MonitorCheck::Swap => [0.0, 1.0, 1.0, 0.0],
        };
        if self.fresh {
            self.gain = self.gain_to;
            self.matrix = self.matrix_to;
        }
    }

    /// A two-channel signal gets the stereo check; a speaker feed (more channels) gets solo and mute.
    pub fn process(&mut self, io: &mut [f32], channels: usize) {
        self.fresh = false;
        let check = channels == 2;
        let n = if check {
            0
        } else {
            channels.min(MONITOR_CHANNELS)
        };
        let idle = (!check || (self.matrix == STRAIGHT && self.matrix_to == STRAIGHT))
            && self.gain[..n]
                .iter()
                .chain(&self.gain_to[..n])
                .all(|&g| g == 1.0);
        if idle {
            return;
        }
        let k = self.k;
        let glide = |v: &mut f32, to: f32| {
            *v += k * (to - *v);
            if (to - *v).abs() < 1e-4 {
                *v = to;
            }
        };
        for frame in io.chunks_exact_mut(channels) {
            if check {
                self.matrix
                    .iter_mut()
                    .zip(self.matrix_to)
                    .for_each(|(v, to)| glide(v, to));
                let (l, r) = (frame[0], frame[1]);
                let m = &self.matrix;
                frame[0] = m[0] * l + m[1] * r;
                frame[1] = m[2] * l + m[3] * r;
            }
            for (c, s) in frame.iter_mut().enumerate().take(n) {
                glide(&mut self.gain[c], self.gain_to[c]);
                *s *= self.gain[c];
            }
        }
    }
}

/// Real-time adjustable parameters. `Copy`, so it travels through a fixed-size command queue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphParams {
    pub gain_db: f32,
    pub eq: EqSettings,
    /// Channels of the source with a curve of their own, in the order they come in.
    pub eq_own: [Option<EqSettings>; MAX_OWN_EQ],
    pub limiter_enabled: bool,
    pub limiter_ceiling_db: f32,
    pub bass_management: bool,
    /// Effects rack (compressor, width, reverb and so on), applied after the EQ. All off by default.
    pub fx: FxSettings,
    /// Listening checks. Only the live output sets this: exports are built without it.
    pub monitor: Monitor,
    /// The levels, delays and polarities of the speakers. Like the checks, only for the live output.
    pub speakers: Speakers,
    /// How channels without a speaker of their own are folded into the others.
    pub fold: FoldSettings,
}

impl GraphParams {
    /// Set an equaliser to the common curve and to those of single channels.
    pub fn set_eq(&self, eq: &mut ParametricEq) {
        eq.set_bands(&self.eq.bands[..self.eq.count]);
        for (ch, own) in self.eq_own.iter().enumerate() {
            eq.set_own(ch, own.as_ref().map(|e| &e.bands[..e.count]));
        }
    }
}

impl Default for GraphParams {
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            eq: EqSettings::FLAT,
            eq_own: [None; MAX_OWN_EQ],
            limiter_enabled: true,
            limiter_ceiling_db: -1.0,
            bass_management: false,
            fx: FxSettings::OFF,
            monitor: Monitor::OFF,
            speakers: Speakers::FLAT,
            fold: FoldSettings::DEFAULT,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GraphConfig {
    pub mode: Mode,
    pub params: GraphParams,
    /// Bass-management crossover when the target has an LFE channel.
    pub bass_crossover_hz: f64,
    /// Pad every mode to at least this many frames of latency (plugin delay compensation).
    pub pad_latency: usize,
}

impl GraphConfig {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            params: GraphParams::default(),
            bass_crossover_hz: 80.0,
            pad_latency: 0,
        }
    }
}

/// Fixed delay line (interleaved), used to equalise latency between chains.
struct Delay {
    buf: Vec<f32>,
    pos: usize,
    frames: usize,
    ch: usize,
}

impl Delay {
    fn new(frames: usize, ch: usize) -> Self {
        Self {
            buf: vec![0.0; frames * ch],
            pos: 0,
            frames,
            ch,
        }
    }
    fn process(&mut self, io: &mut [f32]) {
        for frame in io.chunks_exact_mut(self.ch) {
            let base = self.pos * self.ch;
            for (c, s) in frame.iter_mut().enumerate() {
                std::mem::swap(s, &mut self.buf[base + c]);
            }
            self.pos = (self.pos + 1) % self.frames;
        }
    }
}

enum Proc {
    Bypass,
    Convert(Box<Converter>),
    Orbit(OrbitProcessor),
    Upmix(Upmixer),
    Binaural(BinauralOrbit),
    VirtualSurround {
        up: Option<Box<Upmixer>>,
        vs: VirtualSurround,
        tmp: Vec<f32>,
        /// Solo and mute act on the speaker feeds, before they are folded into the two ears.
        monitor: Box<MonitorStage>,
    },
    Objects(ObjectsProc),
    Space(Box<SpaceProc>),
}

/// One prepared mode processor plus its working buffers.
pub struct Chain {
    proc: Proc,
    mode: Mode,
    in_channels: usize,
    out_layout: ChannelLayout,
    max_frames: usize,
    latency: usize,
    delay: Option<Delay>,
}

impl Chain {
    pub(crate) fn in_channels(&self) -> usize {
        self.in_channels
    }
    pub(crate) fn max_frames(&self) -> usize {
        self.max_frames
    }
    pub fn mode(&self) -> Mode {
        self.mode
    }
    pub fn out_layout(&self) -> ChannelLayout {
        self.out_layout
    }
    pub(crate) fn set_monitor(&mut self, m: Monitor) {
        if let Proc::VirtualSurround { monitor, .. } = &mut self.proc {
            monitor.set(m);
        }
    }
    pub(crate) fn set_fold(&mut self, f: FoldSettings) {
        if let Proc::Convert(c) = &mut self.proc {
            c.set_fold(f);
        }
    }
    /// Total latency in frames, including any compensation padding.
    pub fn latency_frames(&self) -> usize {
        self.latency
    }
}

/// Validate a source/target/mode combination and build the processor. Allocates; call off the
/// render thread.
pub fn prepare_chain(
    sample_rate: u32,
    in_channels: usize,
    target: ChannelLayout,
    mode: Mode,
    max_frames: usize,
) -> Result<Chain, String> {
    prepare_chain_padded(sample_rate, in_channels, target, mode, max_frames, 0)
}

/// Like `prepare_chain`, padding the chain with a delay so its total latency is at least `pad_to`.
pub fn prepare_chain_padded(
    sample_rate: u32,
    in_channels: usize,
    target: ChannelLayout,
    mode: Mode,
    max_frames: usize,
    pad_to: usize,
) -> Result<Chain, String> {
    let out_ch = target.channel_count();
    let (proc, own_latency) = match mode {
        Mode::Bypass => {
            if in_channels > 2
                && ChannelLayout::from_channel_count(in_channels) != Some(target)
                && target != ChannelLayout::Stereo
            {
                return Err(format!(
                    "cannot pass {in_channels}-channel audio to a {target} target"
                ));
            }
            if in_channels <= 2 && target != ChannelLayout::Stereo {
                return Err(format!(
                    "bypass of a stereo source to a {target} target is not defined; use upmix"
                ));
            }
            let from = ChannelLayout::from_channel_count(in_channels)
                .ok_or_else(|| format!("{in_channels}-channel source has no known layout"))?;
            if in_channels > 2 && in_channels != out_ch {
                (
                    Proc::Convert(Box::new(Converter::new(sample_rate, from, target))),
                    0,
                )
            } else {
                (Proc::Bypass, 0)
            }
        }
        Mode::Orbit(p) => {
            if target != ChannelLayout::Stereo {
                return Err("orbit renders to a stereo target".into());
            }
            if in_channels > 2 {
                return Err("orbit requires a mono or stereo source".into());
            }
            (Proc::Orbit(OrbitProcessor::new(sample_rate, p)), 0)
        }
        Mode::Upmix(p) => {
            if in_channels > 2 {
                let from = ChannelLayout::from_channel_count(in_channels)
                    .ok_or_else(|| format!("{in_channels}-channel source has no known layout"))?;
                (
                    Proc::Convert(Box::new(Converter::new(sample_rate, from, target))),
                    0,
                )
            } else if target == ChannelLayout::Stereo {
                (Proc::Bypass, 0)
            } else {
                (Proc::Upmix(Upmixer::new(sample_rate, target, p)?), 0)
            }
        }
        Mode::BinauralOrbit(p) => {
            if target != ChannelLayout::Stereo {
                return Err("binaural orbit renders to a stereo (headphone) target".into());
            }
            if in_channels > 2 {
                return Err("binaural orbit requires a mono or stereo source".into());
            }
            (
                Proc::Binaural(BinauralOrbit::new(sample_rate, p)?),
                HRTF_LATENCY,
            )
        }
        Mode::Space3d(p) => {
            if in_channels > 2 {
                return Err("the 3D mode requires a mono or stereo source".into());
            }
            if p.target != target {
                return Err(format!(
                    "the 3D mode was set for {}, not {target}",
                    p.target
                ));
            }
            let s = SpaceProc::new(sample_rate, p, max_frames)?;
            let latency = s.latency_frames();
            (Proc::Space(Box::new(s)), latency)
        }
        Mode::Objects(p) => {
            if ![1, 2, 6, 8].contains(&in_channels) {
                return Err(format!(
                    "object mode takes 1, 2, 6 or 8 source channels, not {in_channels}"
                ));
            }
            let o = ObjectsProc::new(sample_rate, in_channels, target, p, max_frames)?;
            let lat = o.latency_frames();
            (Proc::Objects(o), lat)
        }
        Mode::VirtualSurround(p) | Mode::VirtualSurround71(p) => {
            if target != ChannelLayout::Stereo {
                return Err("virtual surround renders to a stereo (headphone) target".into());
            }
            let (layout, feeds) = if matches!(mode, Mode::VirtualSurround71(_)) {
                (ChannelLayout::Surround71, 8)
            } else {
                (ChannelLayout::Surround51, 6)
            };
            match in_channels {
                1 | 2 => (
                    Proc::VirtualSurround {
                        up: Some(Box::new(Upmixer::new(sample_rate, layout, p)?)),
                        vs: VirtualSurround::new(sample_rate, feeds)?,
                        tmp: vec![0.0; max_frames * feeds],
                        monitor: Box::new(MonitorStage::new(sample_rate)),
                    },
                    HRTF_LATENCY,
                ),
                6 | 8 => (
                    Proc::VirtualSurround {
                        up: None,
                        vs: VirtualSurround::new(sample_rate, in_channels)?,
                        tmp: vec![0.0; max_frames * in_channels],
                        monitor: Box::new(MonitorStage::new(sample_rate)),
                    },
                    HRTF_LATENCY,
                ),
                n => {
                    return Err(format!(
                        "virtual surround does not support {n}-channel sources"
                    ))
                }
            }
        }
    };
    let latency = own_latency.max(pad_to);
    let delay = (latency > own_latency).then(|| Delay::new(latency - own_latency, out_ch));
    Ok(Chain {
        proc,
        mode,
        in_channels,
        out_layout: target,
        max_frames,
        latency,
        delay,
    })
}

/// Mono is widened to stereo; everything else is copied through. Returns the channel count written.
fn widen(src: &[f32], in_ch: usize, dst: &mut [f32]) -> usize {
    if in_ch == 1 {
        for (i, s) in src.iter().enumerate() {
            dst[i * 2] = *s;
            dst[i * 2 + 1] = *s;
        }
        2
    } else {
        dst[..src.len()].copy_from_slice(src);
        in_ch
    }
}

pub struct Graph {
    in_channels: usize,
    norm_channels: usize,
    out_layout: ChannelLayout,
    out_channels: usize,
    sample_rate: u32,
    max_frames: usize,
    chain: Chain,
    fading: Option<(Chain, usize, usize)>, // (old chain, frames left, total)
    retired: Option<Chain>,
    norm: Vec<f32>,
    eq: ParametricEq,
    eq_enabled: bool,
    fx: FxChain,
    buf_new: Vec<f32>,
    buf_old: Vec<f32>,
    bass: Option<BassManager>,
    gain: Smoothed,
    limiter: Limiter,
    meters: Arc<Meters>,
    params: GraphParams,
    monitor: MonitorStage,
    speakers: SpeakerStage,
}

impl Graph {
    pub fn new(
        sample_rate: u32,
        in_channels: usize,
        target: ChannelLayout,
        cfg: GraphConfig,
        max_frames: usize,
    ) -> Result<Self, String> {
        let chain = prepare_chain_padded(
            sample_rate,
            in_channels,
            target,
            cfg.mode,
            max_frames,
            cfg.pad_latency,
        )?;
        let out_channels = target.channel_count();
        let norm_channels = if in_channels <= 2 { 2 } else { in_channels };
        let bass = if target
            .positions()
            .contains(&audio_types::SpeakerPosition::Lfe)
        {
            Some(BassManager::new(
                sample_rate,
                target,
                cfg.bass_crossover_hz,
                0.0,
            )?)
        } else {
            None
        };
        let mut g = Self {
            in_channels,
            norm_channels,
            out_layout: target,
            out_channels,
            sample_rate,
            max_frames,
            chain,
            fading: None,
            retired: None,
            norm: vec![0.0; max_frames * norm_channels],
            eq: ParametricEq::new(sample_rate, norm_channels),
            eq_enabled: true,
            fx: FxChain::new(sample_rate, norm_channels, max_frames),
            buf_new: vec![0.0; max_frames * out_channels],
            buf_old: vec![0.0; max_frames * out_channels],
            bass,
            gain: Smoothed::new(1.0, sample_rate, 0.02),
            limiter: Limiter::new(sample_rate, out_channels, -1.0, 1.5, 80.0),
            meters: Meters::new(out_channels),
            params: GraphParams::default(),
            monitor: MonitorStage::new(sample_rate),
            speakers: SpeakerStage::new(sample_rate, out_channels),
        };
        g.meters.set_sample_rate(sample_rate);
        g.set_params(&cfg.params);
        Ok(g)
    }

    pub fn out_layout(&self) -> ChannelLayout {
        self.out_layout
    }
    pub fn out_channels(&self) -> usize {
        self.out_channels
    }
    pub fn mode(&self) -> Mode {
        self.chain.mode
    }
    pub fn meters(&self) -> Arc<Meters> {
        self.meters.clone()
    }
    /// Total latency in frames: the current chain (including compensation) plus the limiter.
    pub fn latency_frames(&self) -> usize {
        self.chain.latency
            + if self.params.limiter_enabled {
                self.limiter.latency_frames()
            } else {
                0
            }
    }
    /// True while the upmixer sees an anti-phase input.
    pub fn phase_warning(&self) -> bool {
        match &self.chain.proc {
            Proc::Upmix(u) => u.phase_warning(),
            Proc::VirtualSurround { up: Some(u), .. } => u.phase_warning(),
            _ => false,
        }
    }

    pub fn set_params(&mut self, p: &GraphParams) {
        self.gain.target = db_to_lin(p.gain_db as f64);
        p.set_eq(&mut self.eq);
        self.fx.set(&p.fx);
        self.limiter.set_ceiling_db(p.limiter_ceiling_db as f64);
        self.limiter.set_enabled(p.limiter_enabled);
        if let Some(b) = &mut self.bass {
            b.set_enabled(p.bass_management);
        }
        self.monitor.set(p.monitor);
        self.speakers.set(&p.speakers);
        self.chain.set_monitor(p.monitor);
        self.chain.set_fold(p.fold);
        self.params = *p;
    }

    /// Update the live parameters of the current mode without a crossfade (same mode kind).
    pub fn update_mode_params(&mut self, mode: Mode) -> bool {
        let ok = match (&mut self.chain.proc, mode) {
            (Proc::Orbit(o), Mode::Orbit(p)) => {
                o.set_params(p);
                true
            }
            (Proc::Upmix(u), Mode::Upmix(p)) => {
                u.set_params(p);
                true
            }
            (Proc::Binaural(b), Mode::BinauralOrbit(p)) => {
                b.set_params(p);
                true
            }
            (
                Proc::VirtualSurround { up, vs, .. },
                Mode::VirtualSurround(p) | Mode::VirtualSurround71(p),
            ) => {
                // A stereo source is upmixed to the speaker count; changing 5.1 <-> 7.1 needs a new chain.
                let wants_seven = matches!(mode, Mode::VirtualSurround71(_));
                match up {
                    Some(u) if (vs.channels() == 8) == wants_seven => {
                        u.set_params(p);
                        true
                    }
                    Some(_) => false,
                    None => true,
                }
            }
            (Proc::Objects(o), Mode::Objects(p)) => {
                o.set_params(p);
                true
            }
            (Proc::Space(s), Mode::Space3d(p)) => {
                s.set_params(p);
                true
            }
            (Proc::Bypass | Proc::Convert(_), Mode::Bypass | Mode::Upmix(_)) => {
                std::mem::discriminant(&self.chain.mode) == std::mem::discriminant(&mode)
            }
            _ => false,
        };
        if ok {
            self.chain.mode = mode;
        }
        ok
    }

    /// Whether `install_chain` would take this chain. Check first on the render thread: a rejected chain is dropped
    /// inside `install_chain`, and that must not happen there.
    pub fn accepts(&self, new: &Chain) -> bool {
        new.out_layout == self.out_layout
            && new.in_channels == self.in_channels
            && new.max_frames <= self.max_frames
    }

    /// Install a prepared chain at a block boundary and crossfade from the current one.
    /// The chain must target the same layout. A previously retired chain still pending is dropped
    /// by returning it to the caller.
    pub fn install_chain(&mut self, new: Chain) -> Result<Option<Chain>, String> {
        if !self.accepts(&new) {
            return Err("chain does not match graph layout".into());
        }
        let total = ((CROSSFADE_MS * 0.001 * self.sample_rate as f64) as usize).max(1);
        let mut new = new;
        new.set_monitor(self.params.monitor);
        new.set_fold(self.params.fold);
        let old = std::mem::replace(&mut self.chain, new);
        let spill = self.fading.take().map(|(prev, _, _)| prev);
        self.fading = Some((old, total, total));
        Ok(spill)
    }

    /// Chain whose crossfade has finished; hand it to a non-real-time thread to drop.
    pub fn take_retired(&mut self) -> Option<Chain> {
        self.retired.take()
    }

    fn run_chain(
        chain: &mut Chain,
        norm: &[f32],
        frames: usize,
        in_ch_norm: usize,
        out: &mut [f32],
        out_ch: usize,
    ) {
        match &mut chain.proc {
            Proc::Bypass => {
                out[..frames * out_ch].copy_from_slice(&norm[..frames * out_ch]);
            }
            Proc::Convert(c) => {
                c.process(&norm[..frames * in_ch_norm], &mut out[..frames * out_ch])
            }
            Proc::Orbit(o) => {
                out[..frames * 2].copy_from_slice(&norm[..frames * 2]);
                o.process(&mut out[..frames * 2]);
            }
            Proc::Upmix(u) => u.process(&norm[..frames * 2], &mut out[..frames * out_ch]),
            Proc::Binaural(b) => {
                out[..frames * 2].copy_from_slice(&norm[..frames * 2]);
                b.process(&mut out[..frames * 2]);
            }
            Proc::Space(s) => s.process(&norm[..frames * 2], &mut out[..frames * out_ch]),
            Proc::Objects(o) => o.process(
                &norm[..frames * in_ch_norm],
                in_ch_norm,
                &mut out[..frames * out_ch],
            ),
            Proc::VirtualSurround {
                up,
                vs,
                tmp,
                monitor,
            } => {
                let feeds = vs.channels();
                let tmp = &mut tmp[..frames * feeds];
                match up {
                    Some(u) => u.process(&norm[..frames * 2], tmp),
                    None => tmp.copy_from_slice(&norm[..frames * in_ch_norm]),
                }
                monitor.process(tmp, feeds);
                vs.process(tmp, &mut out[..frames * 2]);
            }
        }
        if let Some(d) = &mut chain.delay {
            d.process(&mut out[..frames * out_ch]);
        }
    }

    /// Process `input` (interleaved, `in_channels`) into `output` (interleaved, `out_channels`).
    /// Any length is accepted; long input is processed in `max_frames` blocks.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        let (ic, oc) = (self.in_channels, self.out_channels);
        let total = input.len() / ic;
        let mut done = 0;
        while done < total {
            let n = (total - done).min(self.max_frames);
            self.process_block(
                &input[done * ic..(done + n) * ic],
                &mut output[done * oc..(done + n) * oc],
            );
            done += n;
        }
    }

    fn process_block(&mut self, input: &[f32], output: &mut [f32]) {
        let (ic, oc) = (self.in_channels, self.out_channels);
        let frames = input.len() / ic;
        self.meters.update_input(input);
        self.meters.tap_pre(input, ic);
        let nch = widen(input, ic, &mut self.norm);
        debug_assert_eq!(nch, self.norm_channels);
        if self.eq_enabled {
            self.eq.process(&mut self.norm[..frames * nch]);
        }
        self.fx.process(&mut self.norm[..frames * nch]);
        self.meters
            .update_compressor(self.fx.compressor_gain_reduction_db());

        Self::run_chain(
            &mut self.chain,
            &self.norm,
            frames,
            nch,
            &mut self.buf_new,
            oc,
        );

        if let Some((old, left, total)) = &mut self.fading {
            Self::run_chain(old, &self.norm, frames, nch, &mut self.buf_old, oc);
            for f in 0..frames {
                let remaining = left.saturating_sub(f);
                let t = 1.0 - remaining as f32 / *total as f32; // 0 -> 1 across the fade
                                                                // Linear, not equal-power: the two chains render the same programme, so their outputs are correlated and a linear
                                                                // fade sums to a constant level, where an equal-power one would bump by 3 dB at the midpoint.
                let (wn, wo) = (t, 1.0 - t);
                for c in 0..oc {
                    self.buf_new[f * oc + c] =
                        self.buf_new[f * oc + c] * wn + self.buf_old[f * oc + c] * wo;
                }
            }
            if *left <= frames {
                self.retired = self.fading.take().map(|(c, _, _)| c);
            } else {
                *left -= frames;
            }
        }

        let out = &mut output[..frames * oc];
        out.copy_from_slice(&self.buf_new[..frames * oc]);

        if let Some(b) = &mut self.bass {
            b.process(out);
        }
        if !self.gain.is_settled() || self.gain.current != 1.0 {
            for frame in out.chunks_exact_mut(oc) {
                let g = self.gain.next() as f32;
                for s in frame {
                    *s *= g;
                }
            }
        }
        self.limiter.process(out);
        // the analysers see the programme; the meters show what is heard
        self.meters.tap_post(out, oc);
        self.monitor.process(out, oc);
        self.meters.update(out, self.limiter.gain_reduction_db);
        self.speakers.process(out);
        self.meters.set_phase(match &self.chain.proc {
            Proc::Orbit(o) => Some(o.phase() as f32),
            Proc::Binaural(b) => Some(b.phase() as f32),
            _ => None,
        });
    }

    pub fn reset(&mut self) {
        self.eq.reset();
        self.fx.reset();
        self.limiter.reset();
        self.speakers.reset();
        match &mut self.chain.proc {
            Proc::Orbit(o) => o.reset(),
            Proc::Binaural(b) => b.reset(),
            Proc::VirtualSurround { vs, .. } => vs.reset(),
            Proc::Objects(o) => o.reset(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_diagnostics as diag;
    use audio_hrtf::availability as hrtf_availability;

    fn run(
        cfg: GraphConfig,
        target: ChannelLayout,
        input: &audio_types::AudioBuffer,
        block: usize,
    ) -> Vec<f32> {
        let mut g = Graph::new(
            input.spec.sample_rate,
            input.spec.channels,
            target,
            cfg,
            block,
        )
        .unwrap();
        let mut out = vec![0.0; input.frames() * target.channel_count()];
        // Feed in odd-sized pieces to prove block-size independence.
        let (ic, oc) = (input.spec.channels, target.channel_count());
        let mut pos = 0;
        let mut step = 1;
        while pos < input.frames() {
            let n = (step * 37 % 500 + 1).min(input.frames() - pos);
            g.process(
                &input.samples[pos * ic..(pos + n) * ic],
                &mut out[pos * oc..(pos + n) * oc],
            );
            pos += n;
            step += 1;
        }
        out
    }

    fn all_effects_on() -> FxSettings {
        let mut f = FxSettings::OFF;
        f.filters.hp_enabled = true;
        f.comp.enabled = true;
        f.sat.enabled = true;
        f.width.enabled = true;
        f.crossfeed.enabled = true;
        f.modulation.enabled = true;
        f.delay.enabled = true;
        f.reverb.enabled = true;
        f
    }

    #[test]
    fn effects_rack_is_block_size_independent_in_every_layout_and_stays_under_the_ceiling() {
        for (mode, target) in [
            (Mode::Bypass, ChannelLayout::Stereo),
            (Mode::Orbit(OrbitParams::default()), ChannelLayout::Stereo),
            (
                Mode::Upmix(UpmixParams::default()),
                ChannelLayout::Surround51,
            ),
            (
                Mode::Upmix(UpmixParams::default()),
                ChannelLayout::Surround71,
            ),
        ] {
            let input = diag::pink_noise(48000, 2.0, 0.6, 2);
            let mut cfg = GraphConfig::new(mode);
            cfg.params.fx = all_effects_on();
            let a = run(cfg, target, &input, 64);
            let b = run(cfg, target, &input, 4096);
            assert_eq!(
                a, b,
                "{mode:?} {target:?}: live and offline must match exactly"
            );
            assert!(
                a.iter()
                    .all(|v| v.is_finite() && v.abs() <= 0.8914 * 1.0001),
                "{mode:?} {target:?}: limiter ceiling"
            );
            let plain = run(GraphConfig::new(mode), target, &input, 4096);
            assert_ne!(a, plain, "{mode:?}: the rack must change the sound");
        }
    }

    #[test]
    fn effects_off_leaves_the_graph_output_unchanged() {
        let input = diag::pink_noise(48000, 1.0, 0.4, 2);
        let mut cfg = GraphConfig::new(Mode::Bypass);
        let off = run(cfg, ChannelLayout::Stereo, &input, 256);
        cfg.params.fx = FxSettings::OFF;
        assert_eq!(off, run(cfg, ChannelLayout::Stereo, &input, 256));
    }

    #[test]
    fn output_is_independent_of_block_size_orbit() {
        let input = diag::pink_noise(48000, 1.0, 0.4, 2);
        let cfg = GraphConfig::new(Mode::Orbit(OrbitParams::default()));
        let a = run(cfg, ChannelLayout::Stereo, &input, 64);
        let b = run(cfg, ChannelLayout::Stereo, &input, 4096);
        assert_eq!(
            a, b,
            "live/offline block sizes must produce identical output"
        );
    }

    #[test]
    fn output_is_independent_of_block_size_upmix() {
        let input = diag::pink_noise(48000, 1.0, 0.4, 2);
        let cfg = GraphConfig::new(Mode::Upmix(UpmixParams::ambient()));
        assert_eq!(
            run(cfg, ChannelLayout::Surround51, &input, 128),
            run(cfg, ChannelLayout::Surround51, &input, 512)
        );
    }

    #[test]
    fn bypass_is_sample_identical_after_limiter_latency() {
        let input = diag::sine(48000, 0.5, 440.0, 0.3, 2);
        let mut cfg = GraphConfig::new(Mode::Bypass);
        cfg.params.limiter_enabled = false;
        let out = run(cfg, ChannelLayout::Stereo, &input, 256);
        assert_eq!(out, input.samples);
    }

    #[test]
    fn bypass_with_limiter_only_adds_latency() {
        let input = diag::sine(48000, 0.5, 440.0, 0.3, 2);
        let g = Graph::new(
            48000,
            2,
            ChannelLayout::Stereo,
            GraphConfig::new(Mode::Bypass),
            256,
        )
        .unwrap();
        let d = g.latency_frames();
        let out = run(
            GraphConfig::new(Mode::Bypass),
            ChannelLayout::Stereo,
            &input,
            256,
        );
        assert_eq!(&out[d * 2..], &input.samples[..input.samples.len() - d * 2]);
    }

    #[test]
    fn output_never_exceeds_limiter_ceiling() {
        let input = diag::sine(48000, 0.5, 300.0, 1.5, 2);
        let mut cfg = GraphConfig::new(Mode::Bypass);
        cfg.params.gain_db = 6.0;
        let out = run(cfg, ChannelLayout::Stereo, &input, 256);
        let ceil = db_to_lin(-1.0) as f32;
        assert!(out
            .iter()
            .all(|s| s.abs() <= ceil * 1.0001 && s.is_finite()));
    }

    #[test]
    fn mode_switch_crossfades_without_a_click_and_retires_old_chain() {
        let input = diag::sine(48000, 1.0, 440.0, 0.4, 2);
        let mut cfg = GraphConfig::new(Mode::Bypass);
        cfg.params.limiter_enabled = false;
        let mut g = Graph::new(48000, 2, ChannelLayout::Stereo, cfg, 256).unwrap();
        let mut out = vec![0.0; input.samples.len()];
        let half = input.samples.len() / 2;
        g.process(&input.samples[..half], &mut out[..half]);
        let orbit = prepare_chain(
            48000,
            2,
            ChannelLayout::Stereo,
            Mode::Orbit(OrbitParams {
                mix: 1.0,
                depth: 1.0,
                ..Default::default()
            }),
            256,
        )
        .unwrap();
        assert!(g.install_chain(orbit).unwrap().is_none());
        g.process(&input.samples[half..], &mut out[half..]);
        // Per-channel step (the natural step of a 0.4-amplitude 440 Hz tone at 48 kHz is ~0.023).
        let max_step = (0..2)
            .flat_map(|c| {
                out.iter()
                    .skip(c)
                    .step_by(2)
                    .collect::<Vec<_>>()
                    .windows(2)
                    .map(|w| (w[1] - w[0]).abs())
                    .collect::<Vec<_>>()
            })
            .fold(0f32, f32::max);
        assert!(max_step < 0.04, "discontinuity {max_step}");
        assert!(g.take_retired().is_some());
        assert!(g.take_retired().is_none());
    }

    #[test]
    fn rejects_invalid_combinations() {
        let cfg = GraphConfig::new(Mode::Orbit(OrbitParams::default()));
        assert!(Graph::new(48000, 2, ChannelLayout::Surround51, cfg, 256).is_err());
        let cfg = GraphConfig::new(Mode::Upmix(UpmixParams::default()));
        assert!(Graph::new(48000, 5, ChannelLayout::Surround51, cfg, 256).is_err());
        let cfg = GraphConfig::new(Mode::Bypass);
        assert!(Graph::new(48000, 2, ChannelLayout::Surround51, cfg, 256).is_err());
    }

    #[test]
    fn mono_is_widened_and_surround_source_folds_to_stereo() {
        let mono = diag::sine(48000, 0.2, 440.0, 0.3, 1);
        let mut cfg = GraphConfig::new(Mode::Bypass);
        cfg.params.limiter_enabled = false;
        let out = run(cfg, ChannelLayout::Stereo, &mono, 256);
        assert!(out.as_chunks::<2>().0.iter().all(|f| f[0] == f[1]));
        let six = diag::sine(48000, 0.2, 440.0, 1.0, 6);
        let out = run(cfg, ChannelLayout::Stereo, &six, 256);
        assert!(
            out.iter().all(|s| s.abs() <= 1.0001),
            "fold-down must not clip full-scale input"
        );
    }

    /// HRTF tests need the licensed phonon.dll; skip without it unless VYOM_REQUIRE_SDK=1.
    fn sdk() -> bool {
        if hrtf_availability().available {
            return true;
        }
        assert!(
            std::env::var_os("VYOM_REQUIRE_SDK").is_none_or(|v| v != "1"),
            "Steam Audio SDK required but missing"
        );
        eprintln!("SKIPPED: Steam Audio SDK not available");
        false
    }

    fn padded_cfg(mode: Mode) -> GraphConfig {
        let mut cfg = GraphConfig::new(mode);
        cfg.params.limiter_enabled = false;
        cfg.pad_latency = HRTF_BLOCK_LATENCY;
        cfg
    }

    #[test]
    fn hrtf_modes_report_their_latency_and_padding_equalises_all_modes() {
        if !sdk() {
            return;
        }
        let bypass = Graph::new(
            48000,
            2,
            ChannelLayout::Stereo,
            padded_cfg(Mode::Bypass),
            256,
        )
        .unwrap();
        let orbit = Graph::new(
            48000,
            2,
            ChannelLayout::Stereo,
            padded_cfg(Mode::Orbit(OrbitParams::default())),
            256,
        )
        .unwrap();
        let bin = Graph::new(
            48000,
            2,
            ChannelLayout::Stereo,
            padded_cfg(Mode::BinauralOrbit(BinauralOrbitParams::default())),
            256,
        )
        .unwrap();
        assert_eq!(bypass.latency_frames(), HRTF_BLOCK_LATENCY);
        assert_eq!(orbit.latency_frames(), HRTF_BLOCK_LATENCY);
        assert_eq!(bin.latency_frames(), HRTF_BLOCK_LATENCY);
        let unpadded = Graph::new(
            48000,
            2,
            ChannelLayout::Stereo,
            GraphConfig::new(Mode::Bypass),
            256,
        )
        .unwrap();
        assert_eq!(unpadded.latency_frames(), unpadded.limiter.latency_frames());
    }

    #[test]
    fn padded_bypass_matches_dry_hrtf_bit_for_bit() {
        if !sdk() {
            return;
        }
        // Binaural orbit at mix 0 is the dry signal delayed by one HRTF block: exactly what a
        // padded bypass produces. This proves the delay compensation is sample-accurate.
        let input = diag::pink_noise(48000, 0.5, 0.4, 2);
        let dry = Mode::BinauralOrbit(BinauralOrbitParams {
            mix: 0.0,
            ..Default::default()
        });
        assert_eq!(
            run(padded_cfg(Mode::Bypass), ChannelLayout::Stereo, &input, 256),
            run(padded_cfg(dry), ChannelLayout::Stereo, &input, 256)
        );
    }

    #[test]
    fn binaural_and_virtual_surround_are_block_size_independent_and_finite() {
        if !sdk() {
            return;
        }
        let input = diag::pink_noise(48000, 1.0, 0.3, 2);
        for mode in [
            Mode::BinauralOrbit(BinauralOrbitParams::default()),
            Mode::VirtualSurround(UpmixParams::ambient()),
        ] {
            let a = run(GraphConfig::new(mode), ChannelLayout::Stereo, &input, 64);
            let b = run(GraphConfig::new(mode), ChannelLayout::Stereo, &input, 4096);
            assert_eq!(a, b, "{mode:?} differs by block size");
            assert!(
                a.iter().all(|v| v.is_finite() && v.abs() <= 1.0),
                "{mode:?} produced non-finite or clipping output"
            );
            assert_ne!(
                a,
                run(
                    GraphConfig::new(Mode::Bypass),
                    ChannelLayout::Stereo,
                    &input,
                    256
                ),
                "{mode:?} did nothing"
            );
        }
    }

    #[test]
    fn virtual_surround_accepts_surround_sources_directly_and_rejects_bad_targets() {
        if !sdk() {
            return;
        }
        let six = diag::pink_noise(48000, 0.3, 0.2, 6);
        let out = run(
            GraphConfig::new(Mode::VirtualSurround(UpmixParams::default())),
            ChannelLayout::Stereo,
            &six,
            256,
        );
        assert!(out.iter().any(|v| v.abs() > 0.001) && out.iter().all(|v| v.is_finite()));
        let cfg = GraphConfig::new(Mode::VirtualSurround(UpmixParams::default()));
        assert!(
            Graph::new(48000, 2, ChannelLayout::Surround51, cfg, 256).is_err(),
            "virtual surround must target headphones"
        );
        assert!(Graph::new(48000, 3, ChannelLayout::Stereo, cfg, 256).is_err());
    }

    #[test]
    fn virtual_71_renders_eight_speaker_feeds_and_differs_from_virtual_51() {
        if !sdk() {
            return;
        }
        let input = diag::pink_noise(48000, 1.0, 0.3, 2);
        let five = run(
            GraphConfig::new(Mode::VirtualSurround(UpmixParams::ambient())),
            ChannelLayout::Stereo,
            &input,
            256,
        );
        let seven = run(
            GraphConfig::new(Mode::VirtualSurround71(UpmixParams::ambient())),
            ChannelLayout::Stereo,
            &input,
            256,
        );
        assert!(seven.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        assert_ne!(
            five, seven,
            "7.1 must place side and back speakers differently from 5.1"
        );
        // A 7.1 source goes straight into the eight virtual speakers.
        let eight = diag::pink_noise(48000, 0.3, 0.2, 8);
        let direct = run(
            GraphConfig::new(Mode::VirtualSurround71(UpmixParams::default())),
            ChannelLayout::Stereo,
            &eight,
            256,
        );
        assert!(direct.iter().any(|v| v.abs() > 0.001) && direct.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn switching_virtual_layout_needs_a_new_chain_not_a_parameter_update() {
        if !sdk() {
            return;
        }
        let mut g = Graph::new(
            48000,
            2,
            ChannelLayout::Stereo,
            GraphConfig::new(Mode::VirtualSurround(UpmixParams::default())),
            256,
        )
        .unwrap();
        assert!(
            g.update_mode_params(Mode::VirtualSurround(UpmixParams::ambient())),
            "same layout: live parameter update"
        );
        assert!(
            !g.update_mode_params(Mode::VirtualSurround71(UpmixParams::ambient())),
            "5.1 -> 7.1 must rebuild"
        );
    }

    #[test]
    fn switching_between_hrtf_and_plain_modes_does_not_click_with_compensation() {
        if !sdk() {
            return;
        }
        let input = diag::sine(48000, 1.0, 440.0, 0.4, 2);
        let mut cfg = padded_cfg(Mode::Bypass);
        cfg.params.limiter_enabled = false;
        let mut g = Graph::new(48000, 2, ChannelLayout::Stereo, cfg, 256).unwrap();
        let mut out = vec![0.0; input.samples.len()];
        let half = input.samples.len() / 2;
        g.process(&input.samples[..half], &mut out[..half]);
        let chain = prepare_chain_padded(
            48000,
            2,
            ChannelLayout::Stereo,
            Mode::BinauralOrbit(BinauralOrbitParams {
                mix: 1.0,
                ..Default::default()
            }),
            256,
            HRTF_BLOCK_LATENCY,
        )
        .unwrap();
        g.install_chain(chain).unwrap();
        g.process(&input.samples[half..], &mut out[half..]);
        assert!(out.iter().all(|v| v.is_finite()));
        // A 440 Hz tone at 0.4 steps at most ~0.023 per sample per channel; the HRTF adds gain, so
        // allow generous headroom but still catch a genuine discontinuity.
        let step = (0..2)
            .flat_map(|c| {
                out.iter()
                    .skip(c)
                    .step_by(2)
                    .collect::<Vec<_>>()
                    .windows(2)
                    .map(|w| (w[1] - w[0]).abs())
                    .collect::<Vec<_>>()
            })
            .fold(0f32, f32::max);
        assert!(step < 0.15, "discontinuity {step}");
    }
}
