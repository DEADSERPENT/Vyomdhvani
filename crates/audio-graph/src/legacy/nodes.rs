//! The serial engine's stages, as processors for the graph executor.
//!
//! Each stage is the serial engine's own code, moved into a `Processor` unchanged, so the graph engine produces the same samples:
//! `StartNode` (input meters, mono widened to stereo), `EqNode`, `FxNode`, `ModeNode` (the spatial mode, with its 30 ms crossfade
//! between chains), `FinishNode` (bass management, output gain, true-peak limiter, output meters). They live here, inside the
//! module that owns `Chain`, because they use its private parts. `engine.rs` wires them into a graph.

use super::*;
use audio_core::exec::Processor;
use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};

// ------------------------------------------------------------------------------------------ start

pub(crate) struct StartNode {
    pub in_ch: usize,
    pub meters: Arc<Meters>,
}

impl Processor for StartNode {
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], frames: usize) {
        let input = &ins[0][..frames * self.in_ch];
        self.meters.update_input(input);
        self.meters.tap_pre(input, self.in_ch);
        let n = outs[0].len();
        widen(input, self.in_ch, &mut outs[0][..n]);
    }
}

// ------------------------------------------------------------------------------------------ eq, effects rack

pub(crate) struct EqNode {
    pub eq: ParametricEq,
}

impl Processor for EqNode {
    fn control(&mut self, msg: &mut dyn Any) -> bool {
        if let Some(p) = msg.downcast_ref::<GraphParams>() {
            p.set_eq(&mut self.eq);
            return true;
        }
        false
    }
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], _frames: usize) {
        let n = ins[0].len();
        outs[0][..n].copy_from_slice(&ins[0][..n]);
        self.eq.process(&mut outs[0][..n]);
    }
    fn reset(&mut self) {
        self.eq.reset();
    }
}

pub(crate) struct FxNode {
    pub fx: FxChain,
    pub meters: Arc<Meters>,
}

impl Processor for FxNode {
    fn control(&mut self, msg: &mut dyn Any) -> bool {
        if let Some(p) = msg.downcast_ref::<GraphParams>() {
            self.fx.set(&p.fx);
            return true;
        }
        false
    }
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], _frames: usize) {
        let n = ins[0].len();
        outs[0][..n].copy_from_slice(&ins[0][..n]);
        self.fx.process(&mut outs[0][..n]);
        self.meters
            .update_compressor(self.fx.compressor_gain_reduction_db());
    }
    fn reset(&mut self) {
        self.fx.reset();
    }
}

// ------------------------------------------------------------------------------------------ the spatial mode

/// What the owner can ask of the mode stage.
#[allow(clippy::large_enum_variant)] // a prepared chain is moved by value through the queue on purpose, so it is never boxed on the render side
pub(crate) enum ModeOp {
    /// Change the live parameters of the current mode without a crossfade (same kind of mode).
    Update(Mode),
    /// Install a prepared chain and crossfade from the current one. The chain is taken out of the option when it is accepted.
    Install(Option<Chain>),
    /// Hand back the chain whose crossfade has finished.
    TakeRetired,
}

pub(crate) struct ModeMsg {
    pub op: ModeOp,
    pub ok: bool,
    /// A chain the stage is done with: it goes to a thread that may free it.
    pub spill: Option<Chain>,
}

impl ModeMsg {
    pub fn new(op: ModeOp) -> Self {
        Self {
            op,
            ok: false,
            spill: None,
        }
    }
}

pub(crate) struct ModeNode {
    chain: Chain,
    fading: Option<(Chain, usize, usize)>, // (old chain, frames left, total)
    retired: Option<Chain>,
    buf_old: Vec<f32>,
    in_channels: usize,
    out_layout: ChannelLayout,
    max_frames: usize,
    sample_rate: u32,
    norm_channels: usize,
    out_channels: usize,
    meters: Arc<Meters>,
    phase_warning: Arc<AtomicBool>,
    listen: Monitor,
    fold: crate::convert::FoldSettings,
}

impl ModeNode {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        chain: Chain,
        in_channels: usize,
        out_layout: ChannelLayout,
        max_frames: usize,
        sample_rate: u32,
        meters: Arc<Meters>,
        phase_warning: Arc<AtomicBool>,
    ) -> Self {
        let norm_channels = if in_channels <= 2 { 2 } else { in_channels };
        let out_channels = out_layout.channel_count();
        Self {
            chain,
            fading: None,
            retired: None,
            buf_old: vec![0.0; max_frames * out_channels],
            in_channels,
            out_layout,
            max_frames,
            sample_rate,
            norm_channels,
            out_channels,
            meters,
            phase_warning,
            listen: Monitor::OFF,
            fold: Default::default(),
        }
    }

    fn accepts(&self, new: &Chain) -> bool {
        new.out_layout == self.out_layout
            && new.in_channels == self.in_channels
            && new.max_frames <= self.max_frames
    }

    fn update_mode_params(&mut self, mode: Mode) -> bool {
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
}

impl Processor for ModeNode {
    fn latency(&self) -> u32 {
        self.chain.latency as u32
    }

    fn control(&mut self, msg: &mut dyn Any) -> bool {
        if let Some(p) = msg.downcast_ref::<GraphParams>() {
            self.listen = p.monitor;
            self.chain.set_monitor(p.monitor);
            self.fold = p.fold;
            self.chain.set_fold(p.fold);
            return true;
        }
        let Some(m) = msg.downcast_mut::<ModeMsg>() else {
            return false;
        };
        match &mut m.op {
            ModeOp::Update(mode) => m.ok = self.update_mode_params(*mode),
            ModeOp::TakeRetired => {
                m.spill = self.retired.take();
                m.ok = true;
            }
            ModeOp::Install(slot) => {
                match slot.take() {
                    Some(mut new) if self.accepts(&new) => {
                        new.set_monitor(self.listen);
                        new.set_fold(self.fold);
                        let total =
                            ((CROSSFADE_MS * 0.001 * self.sample_rate as f64) as usize).max(1);
                        let old = std::mem::replace(&mut self.chain, new);
                        let spill = self.fading.take().map(|(prev, _, _)| prev);
                        self.fading = Some((old, total, total));
                        m.spill = spill;
                        m.ok = true;
                    }
                    rejected => {
                        *slot = rejected; // handed back, not dropped here
                        m.ok = false;
                    }
                }
            }
        }
        true
    }

    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], frames: usize) {
        let (nch, oc) = (self.norm_channels, self.out_channels);
        let norm = ins[0];
        Graph::run_chain(
            &mut self.chain,
            norm,
            frames,
            nch,
            &mut outs[0][..frames * oc],
            oc,
        );
        if let Some((old, left, total)) = &mut self.fading {
            Graph::run_chain(old, norm, frames, nch, &mut self.buf_old[..frames * oc], oc);
            let out = &mut outs[0];
            for f in 0..frames {
                let remaining = left.saturating_sub(f);
                let t = 1.0 - remaining as f32 / *total as f32; // 0 -> 1 across the fade
                                                                // Linear, not equal-power: the two chains render the same programme, so their outputs are correlated and a linear
                                                                // fade sums to a constant level, where an equal-power one would bump by 3 dB at the midpoint.
                let (wn, wo) = (t, 1.0 - t);
                for c in 0..oc {
                    out[f * oc + c] = out[f * oc + c] * wn + self.buf_old[f * oc + c] * wo;
                }
            }
            if *left <= frames {
                self.retired = self.fading.take().map(|(c, _, _)| c);
            } else {
                *left -= frames;
            }
        }
        self.meters.set_phase(match &self.chain.proc {
            Proc::Orbit(o) => Some(o.phase() as f32),
            Proc::Binaural(b) => Some(b.phase() as f32),
            Proc::Space(s) => s.phase().map(|p| p as f32),
            _ => None,
        });
        self.phase_warning.store(
            match &self.chain.proc {
                Proc::Upmix(u) => u.phase_warning(),
                Proc::VirtualSurround { up: Some(u), .. } => u.phase_warning(),
                _ => false,
            },
            Ordering::Relaxed,
        );
    }

    fn reset(&mut self) {
        match &mut self.chain.proc {
            Proc::Orbit(o) => o.reset(),
            Proc::Binaural(b) => b.reset(),
            Proc::VirtualSurround { vs, .. } => vs.reset(),
            Proc::Objects(o) => o.reset(),
            Proc::Space(s) => s.reset(),
            _ => {}
        }
    }
}

// ------------------------------------------------------------------------------------------ the output stage

pub(crate) struct FinishNode {
    pub bass: Option<BassManager>,
    pub gain: Smoothed,
    pub limiter: Limiter,
    pub oc: usize,
    pub meters: Arc<Meters>,
    pub monitor: MonitorStage,
    pub speakers: SpeakerStage,
}

impl Processor for FinishNode {
    fn latency(&self) -> u32 {
        self.limiter.latency_frames() as u32
    }
    fn control(&mut self, msg: &mut dyn Any) -> bool {
        if let Some(p) = msg.downcast_ref::<GraphParams>() {
            self.gain.target = db_to_lin(p.gain_db as f64);
            self.limiter.set_ceiling_db(p.limiter_ceiling_db as f64);
            self.limiter.set_enabled(p.limiter_enabled);
            if let Some(b) = &mut self.bass {
                b.set_enabled(p.bass_management);
            }
            self.monitor.set(p.monitor);
            self.speakers.set(&p.speakers);
            return true;
        }
        false
    }
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], frames: usize) {
        let oc = self.oc;
        let out = &mut outs[0][..frames * oc];
        out.copy_from_slice(&ins[0][..frames * oc]);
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
        self.meters.tap_post(out, oc);
        self.monitor.process(out, oc);
        self.meters.update(out, self.limiter.gain_reduction_db);
        self.speakers.process(out);
    }
    fn reset(&mut self) {
        self.limiter.reset();
        self.speakers.reset();
    }
}

/// The stages of one serial pipeline, built once and handed to the executor's factory.
pub(crate) struct GraphNodes {
    pub start: StartNode,
    pub eq: EqNode,
    pub fx: FxNode,
    pub mode: ModeNode,
    pub finish: FinishNode,
}
