//! `Graph`: the application's signal path, running on the graph engine (`audio-core`).
//!
//! The public API is the serial engine's (`legacy::Graph`), so playback, export and the venue tests did not change. Inside, it is
//! a graph of stages run by an `Executor` (preallocated buffers, no allocation or locking while processing):
//!
//! ```text
//! input -> start -> eq -> fx -> mode -> finish -> output
//!          meters   EQ   rack   orbit/upmix/HRTF/...   bass, gain, true-peak limiter, meters
//!          widen
//! ```
//!
//! The stages are the serial engine's code, unchanged (`legacy/nodes.rs`), so the output is bit-identical to `legacy::Graph`,
//! which the tests below check for every mode, block size and live change. Mode changes still install a prepared `Chain` and
//! crossfade 30 ms, so the EQ and effects keep their state across a mode change; retired chains are handed back, never dropped on
//! the render thread. What the graph form adds is that the same machinery can now take parallel branches, buses, sends and
//! automation (`audio-core`) without a second engine.

use crate::legacy::nodes::{EqNode, FinishNode, GraphNodes, ModeMsg, ModeNode, ModeOp, StartNode};
use crate::legacy::{prepare_chain_padded, Chain, GraphConfig, GraphParams, Mode};
use audio_core::exec::{Executor, NodeCtx, PrepareOptions, Processor, ProcessorFactory};
use audio_core::{
    GraphBuilder, LatencySamples, NodeId, PortFormat, PortId, PortSpec, ProcessConfig,
};
use audio_dsp::fx::FxChain;
use audio_dsp::{Limiter, Meters, ParametricEq, Smoothed};
use audio_types::{ChannelLayout, SpeakerPosition};
use audio_upmix::BassManager;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Hands each stage to the executor once, by kind. Used only while the graph is being prepared (on the constructing thread).
struct Parts(Mutex<HashMap<String, Box<dyn Processor>>>);

impl ProcessorFactory for Parts {
    fn create(&self, ctx: &NodeCtx<'_>) -> Result<Box<dyn Processor>, String> {
        self.0
            .lock()
            .map_err(|_| "stage table poisoned".to_string())?
            .remove(&ctx.desc.kind)
            .ok_or_else(|| format!("no stage of kind '{}'", ctx.desc.kind))
    }
}

/// One stage of the application graph, as the interface shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageInfo {
    pub name: &'static str,
    /// Channels entering and leaving the stage (0 where there is none).
    pub in_channels: usize,
    pub out_channels: usize,
    pub latency_frames: usize,
}

pub struct Graph {
    stages: Vec<StageInfo>,
    exec: Executor,
    mode_node: NodeId,
    in_channels: usize,
    out_layout: ChannelLayout,
    out_channels: usize,
    max_frames: usize,
    mode: Mode,
    params: GraphParams,
    chain_latency: usize,
    limiter_latency: usize,
    meters: Arc<Meters>,
    phase_warning: Arc<AtomicBool>,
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
        let bass = if target.positions().contains(&SpeakerPosition::Lfe) {
            Some(BassManager::new(
                sample_rate,
                target,
                cfg.bass_crossover_hz,
                0.0,
            )?)
        } else {
            None
        };
        let meters = Meters::new(out_channels);
        meters.set_sample_rate(sample_rate);
        let phase_warning = Arc::new(AtomicBool::new(false));
        let limiter = Limiter::new(sample_rate, out_channels, -1.0, 1.5, 80.0);
        let (chain_latency, limiter_latency) = (chain.latency_frames(), limiter.latency_frames());

        let nodes = GraphNodes {
            start: StartNode {
                in_ch: in_channels,
                meters: meters.clone(),
            },
            eq: EqNode {
                eq: ParametricEq::new(sample_rate, norm_channels),
            },
            fx: crate::legacy::nodes::FxNode {
                fx: FxChain::new(sample_rate, norm_channels, max_frames),
                meters: meters.clone(),
            },
            mode: ModeNode::new(
                chain,
                in_channels,
                target,
                max_frames,
                sample_rate,
                meters.clone(),
                phase_warning.clone(),
            ),
            finish: FinishNode {
                bass,
                gain: Smoothed::new(1.0, sample_rate, 0.02),
                limiter,
                oc: out_channels,
                meters: meters.clone(),
                monitor: crate::legacy::MonitorStage::new(sample_rate),
                speakers: crate::speakers::SpeakerStage::new(sample_rate, out_channels),
            },
        };

        let any = |n: &str| vec![PortSpec::new(n, PortFormat::Any)];
        let chans = |n: &str, c: usize| vec![PortSpec::new(n, PortFormat::Channels(c))];
        let mut g = GraphBuilder::new();
        let e = |e: audio_core::GraphError| e.to_string();
        let input = g.add_input(PortFormat::Channels(in_channels)).map_err(e)?;
        let start = g
            .add_node(
                "vy-start",
                any("in"),
                chans("out", norm_channels),
                LatencySamples(0),
            )
            .map_err(e)?;
        let eq = g
            .add_node("vy-eq", any("in"), any("out"), LatencySamples(0))
            .map_err(e)?;
        let fx = g
            .add_node("vy-fx", any("in"), any("out"), LatencySamples(0))
            .map_err(e)?;
        let mode = g
            .add_node(
                "vy-mode",
                any("in"),
                chans("out", out_channels),
                LatencySamples(chain_latency as u32),
            )
            .map_err(e)?;
        let finish = g
            .add_node(
                "vy-finish",
                chans("in", out_channels),
                chans("out", out_channels),
                LatencySamples(limiter_latency as u32),
            )
            .map_err(e)?;
        let output = g
            .add_output(PortFormat::Channels(out_channels))
            .map_err(e)?;
        for (a, b) in [
            (input, start),
            (start, eq),
            (eq, fx),
            (fx, mode),
            (mode, finish),
            (finish, output),
        ] {
            g.connect(PortId::output(a, 0), PortId::input(b, 0))
                .map_err(e)?;
        }
        let snapshot = g.snapshot(1).map_err(e)?;

        let mut parts: HashMap<String, Box<dyn Processor>> = HashMap::new();
        parts.insert("vy-start".into(), Box::new(nodes.start));
        parts.insert("vy-eq".into(), Box::new(nodes.eq));
        parts.insert("vy-fx".into(), Box::new(nodes.fx));
        parts.insert("vy-mode".into(), Box::new(nodes.mode));
        parts.insert("vy-finish".into(), Box::new(nodes.finish));
        let config = ProcessConfig::new(sample_rate, max_frames, out_channels);
        let exec = Executor::prepare(
            &snapshot,
            &config,
            &Parts(Mutex::new(parts)),
            PrepareOptions::default(),
        )
        .map_err(e)?;

        let stage = |name, i, o, l| StageInfo {
            name,
            in_channels: i,
            out_channels: o,
            latency_frames: l,
        };
        let stages = vec![
            stage("Input", 0, in_channels, 0),
            stage("Meters and widening", in_channels, norm_channels, 0),
            stage("Equaliser", norm_channels, norm_channels, 0),
            stage("Effects rack", norm_channels, norm_channels, 0),
            stage("Spatial mode", norm_channels, out_channels, chain_latency),
            stage("Output stage", out_channels, out_channels, limiter_latency),
            stage("Output", out_channels, 0, 0),
        ];
        let mut graph = Self {
            stages,
            exec,
            mode_node: mode,
            in_channels,
            out_layout: target,
            out_channels,
            max_frames,
            mode: cfg.mode,
            params: cfg.params,
            chain_latency,
            limiter_latency,
            meters,
            phase_warning,
        };
        graph.set_params(&cfg.params);
        Ok(graph)
    }

    pub fn out_layout(&self) -> ChannelLayout {
        self.out_layout
    }
    /// The stages in signal order, for display.
    pub fn stages(&self) -> Vec<StageInfo> {
        self.stages.clone()
    }
    /// Peak of each stage's output since it was last read, in stage order. Shared, so the interface can read it without
    /// touching the render thread.
    pub fn stage_peaks(&self) -> Arc<audio_core::exec::Peaks> {
        self.exec.peaks()
    }
    pub fn out_channels(&self) -> usize {
        self.out_channels
    }
    pub fn mode(&self) -> Mode {
        self.mode
    }
    pub fn meters(&self) -> Arc<Meters> {
        self.meters.clone()
    }
    /// Total latency in frames: the current chain (including compensation) plus the limiter.
    pub fn latency_frames(&self) -> usize {
        self.chain_latency
            + if self.params.limiter_enabled {
                self.limiter_latency
            } else {
                0
            }
    }
    /// True while the upmixer sees an anti-phase input.
    pub fn phase_warning(&self) -> bool {
        self.phase_warning.load(Ordering::Relaxed)
    }

    pub fn set_params(&mut self, p: &GraphParams) {
        let mut msg = *p;
        self.exec.control_all(&mut msg);
        self.params = *p;
    }

    /// Update the live parameters of the current mode without a crossfade (same mode kind).
    pub fn update_mode_params(&mut self, mode: Mode) -> bool {
        let mut m = ModeMsg::new(ModeOp::Update(mode));
        self.exec.control(self.mode_node, &mut m);
        if m.ok {
            self.mode = mode;
        }
        m.ok
    }

    /// Would `install_chain` take this chain? Check first on the render thread: a rejected chain is dropped by the caller.
    pub fn accepts(&self, new: &Chain) -> bool {
        new.out_layout() == self.out_layout
            && new.in_channels() == self.in_channels
            && new.max_frames() <= self.max_frames
    }

    /// Install a prepared chain at a block boundary and crossfade from the current one. The chain must target the same layout.
    /// A chain that was still fading is returned so the caller can hand it to a thread that may free it.
    pub fn install_chain(&mut self, new: Chain) -> Result<Option<Chain>, String> {
        if !self.accepts(&new) {
            return Err("chain does not match graph layout".into());
        }
        let (mode, latency) = (new.mode(), new.latency_frames());
        let mut m = ModeMsg::new(ModeOp::Install(Some(new)));
        self.exec.control(self.mode_node, &mut m);
        if !m.ok {
            return Err("chain does not match graph layout".into());
        }
        self.mode = mode;
        self.chain_latency = latency;
        Ok(m.spill)
    }

    /// Chain whose crossfade has finished; hand it to a non-real-time thread to drop.
    pub fn take_retired(&mut self) -> Option<Chain> {
        let mut m = ModeMsg::new(ModeOp::TakeRetired);
        self.exec.control(self.mode_node, &mut m);
        m.spill
    }

    /// Process `input` (interleaved, `in_channels`) into `output` (interleaved, `out_channels`).
    /// Any length is accepted; long input is processed in `max_frames` blocks.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        let frames = input.len() / self.in_channels;
        self.exec.process(&[input], &mut [output], frames);
    }

    pub fn reset(&mut self) {
        self.exec.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy::{prepare_chain, EqSettings};
    use crate::{legacy, BinauralOrbitParams};
    use audio_diagnostics as diag;
    use audio_dsp::fx::FxSettings;
    use audio_dsp::{BandKind, EqBand};
    use audio_spatial::OrbitParams;
    use audio_upmix::UpmixParams;

    fn bands() -> Vec<EqBand> {
        vec![
            EqBand {
                kind: BandKind::LowShelf,
                freq: 120.0,
                gain_db: 4.0,
                q: 0.7,
            },
            EqBand {
                kind: BandKind::Peaking,
                freq: 1800.0,
                gain_db: -5.0,
                q: 1.4,
            },
        ]
    }

    fn rack() -> FxSettings {
        let mut f = FxSettings::OFF;
        f.comp.enabled = true;
        f.sat.enabled = true;
        f.width.enabled = true;
        f.reverb.enabled = true;
        f.delay.enabled = true;
        f
    }

    /// Run `input` through both engines in odd-sized pieces and return (graph engine, serial reference).
    fn both(
        cfg: GraphConfig,
        target: ChannelLayout,
        input: &audio_types::AudioBuffer,
        max: usize,
    ) -> (Vec<f32>, Vec<f32>) {
        let (ic, oc) = (input.spec.channels, target.channel_count());
        let mut a = Graph::new(input.spec.sample_rate, ic, target, cfg, max).unwrap();
        let mut b = legacy::Graph::new(input.spec.sample_rate, ic, target, cfg, max).unwrap();
        assert_eq!(
            (a.out_channels(), a.latency_frames(), a.mode()),
            (b.out_channels(), b.latency_frames(), b.mode())
        );
        let (mut oa, mut ob) = (
            vec![0.0; input.frames() * oc],
            vec![0.0; input.frames() * oc],
        );
        let (mut pos, mut step) = (0, 1);
        while pos < input.frames() {
            let n = (step * 37 % 700 + 1).min(input.frames() - pos);
            a.process(
                &input.samples[pos * ic..(pos + n) * ic],
                &mut oa[pos * oc..(pos + n) * oc],
            );
            b.process(
                &input.samples[pos * ic..(pos + n) * ic],
                &mut ob[pos * oc..(pos + n) * oc],
            );
            pos += n;
            step += 1;
        }
        (oa, ob)
    }

    fn cfg(mode: Mode) -> GraphConfig {
        let mut c = GraphConfig::new(mode);
        c.params.eq = EqSettings::from_bands(&bands());
        c.params.fx = rack();
        c.params.gain_db = 2.5;
        c
    }

    #[test]
    fn matches_the_serial_engine_bit_for_bit_in_every_software_mode_and_layout() {
        let stereo = diag::pink_noise(48000, 1.5, 0.5, 2);
        let mono = diag::pink_noise(48000, 0.8, 0.5, 1);
        for (name, mode, target, input) in [
            ("bypass", Mode::Bypass, ChannelLayout::Stereo, &stereo),
            ("bypass mono", Mode::Bypass, ChannelLayout::Stereo, &mono),
            (
                "orbit",
                Mode::Orbit(OrbitParams::default()),
                ChannelLayout::Stereo,
                &stereo,
            ),
            (
                "upmix 5.1",
                Mode::Upmix(UpmixParams::default()),
                ChannelLayout::Surround51,
                &stereo,
            ),
            (
                "upmix 7.1",
                Mode::Upmix(UpmixParams::ambient()),
                ChannelLayout::Surround71,
                &stereo,
            ),
            (
                "upmix mono",
                Mode::Upmix(UpmixParams::default()),
                ChannelLayout::Surround51,
                &mono,
            ),
        ] {
            let (a, b) = both(cfg(mode), target, input, 256);
            assert_eq!(
                a, b,
                "{name}: the graph engine differs from the serial engine"
            );
        }
    }

    #[test]
    fn matches_with_the_limiter_off_bass_management_and_a_surround_source() {
        let six = diag::pink_noise(48000, 0.6, 0.4, 6);
        let mut c = GraphConfig::new(Mode::Bypass);
        c.params.limiter_enabled = false;
        c.params.bass_management = true;
        let (a, b) = both(c, ChannelLayout::Surround51, &six, 512);
        assert_eq!(a, b, "5.1 passthrough with bass management");
        let (a, b) = both(
            GraphConfig::new(Mode::Bypass),
            ChannelLayout::Stereo,
            &six,
            512,
        );
        assert_eq!(a, b, "5.1 folded to stereo");
    }

    #[test]
    fn matches_the_hrtf_modes_when_the_sdk_is_present() {
        if !legacy_sdk() {
            return;
        }
        let input = diag::pink_noise(48000, 1.0, 0.3, 2);
        let mut c = GraphConfig::new(Mode::BinauralOrbit(BinauralOrbitParams::default()));
        c.pad_latency = crate::HRTF_BLOCK_LATENCY;
        let (a, b) = both(c, ChannelLayout::Stereo, &input, 256);
        assert_eq!(a, b, "binaural orbit");
        c.mode = Mode::VirtualSurround(UpmixParams::ambient());
        let (a, b) = both(c, ChannelLayout::Stereo, &input, 256);
        assert_eq!(a, b, "virtual 5.1");
    }

    fn legacy_sdk() -> bool {
        if crate::hrtf_availability().available {
            return true;
        }
        assert!(
            std::env::var_os("VYOM_REQUIRE_SDK").is_none_or(|v| v != "1"),
            "Steam Audio SDK required but missing"
        );
        eprintln!("SKIPPED: Steam Audio SDK not available");
        false
    }

    #[test]
    fn live_parameter_changes_and_mode_updates_stay_identical() {
        let input = diag::pink_noise(48000, 2.0, 0.5, 2);
        let (ic, oc, n) = (2, 2, input.frames());
        let c = cfg(Mode::Orbit(OrbitParams::default()));
        let mut a = Graph::new(48000, ic, ChannelLayout::Stereo, c, 256).unwrap();
        let mut b = legacy::Graph::new(48000, ic, ChannelLayout::Stereo, c, 256).unwrap();
        let (mut oa, mut ob) = (vec![0.0; n * oc], vec![0.0; n * oc]);
        let step = 480;
        for (i, pos) in (0..n).step_by(step).enumerate() {
            let len = step.min(n - pos);
            if i == 20 {
                let mut p = c.params;
                p.gain_db = -4.0;
                p.eq = EqSettings::FLAT;
                p.fx.reverb.mix = 0.5;
                a.set_params(&p);
                b.set_params(&p);
            }
            if i == 40 {
                let m = Mode::Orbit(OrbitParams {
                    mix: 1.0,
                    ..Default::default()
                });
                assert_eq!(a.update_mode_params(m), b.update_mode_params(m));
                assert_eq!(a.mode(), b.mode());
                assert!(
                    !a.update_mode_params(Mode::Bypass),
                    "a different kind of mode needs a new chain"
                );
            }
            a.process(
                &input.samples[pos * ic..(pos + len) * ic],
                &mut oa[pos * oc..(pos + len) * oc],
            );
            b.process(
                &input.samples[pos * ic..(pos + len) * ic],
                &mut ob[pos * oc..(pos + len) * oc],
            );
        }
        assert_eq!(oa, ob);
        assert_eq!(a.phase_warning(), b.phase_warning());
    }

    #[test]
    fn a_chain_swap_crossfades_identically_and_the_retired_chain_is_handed_back() {
        let input = diag::pink_noise(48000, 1.5, 0.4, 2);
        let (ic, n) = (2, input.frames());
        let c = cfg(Mode::Bypass);
        let mut a = Graph::new(48000, ic, ChannelLayout::Stereo, c, 256).unwrap();
        let mut b = legacy::Graph::new(48000, ic, ChannelLayout::Stereo, c, 256).unwrap();
        let (mut oa, mut ob) = (vec![0.0; n * 2], vec![0.0; n * 2]);
        let half = n / 2;
        a.process(&input.samples[..half * 2], &mut oa[..half * 2]);
        b.process(&input.samples[..half * 2], &mut ob[..half * 2]);
        let mk = || {
            prepare_chain(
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
            .unwrap()
        };
        assert!(a.accepts(&mk()));
        assert!(a.install_chain(mk()).unwrap().is_none());
        assert!(b.install_chain(mk()).unwrap().is_none());
        assert_eq!(a.mode(), b.mode());
        a.process(&input.samples[half * 2..], &mut oa[half * 2..]);
        b.process(&input.samples[half * 2..], &mut ob[half * 2..]);
        assert_eq!(oa, ob, "the 30 ms crossfade is sample-identical");
        assert!(a.take_retired().is_some() && b.take_retired().is_some());
        assert!(a.take_retired().is_none());
        // a chain for another layout is refused up front and never dropped inside the graph
        let wrong = prepare_chain(
            48000,
            2,
            ChannelLayout::Surround51,
            Mode::Upmix(UpmixParams::default()),
            256,
        )
        .unwrap();
        assert!(!a.accepts(&wrong));
        assert!(a.install_chain(wrong).is_err());
    }

    #[test]
    fn the_stages_are_described_and_their_peaks_follow_the_signal() {
        let mut c = GraphConfig::new(Mode::Upmix(UpmixParams::default()));
        c.params.limiter_enabled = true;
        let mut g = Graph::new(48000, 2, ChannelLayout::Surround51, c, 256).unwrap();
        let stages = g.stages();
        let names: Vec<&str> = stages.iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "Input",
                "Meters and widening",
                "Equaliser",
                "Effects rack",
                "Spatial mode",
                "Output stage",
                "Output"
            ]
        );
        assert_eq!(
            (
                stages[1].in_channels,
                stages[1].out_channels,
                stages[4].out_channels
            ),
            (2, 2, 6)
        );
        assert!(
            stages[5].latency_frames > 0,
            "the limiter's lookahead is reported"
        );
        let peaks = g.stage_peaks();
        assert_eq!(peaks.len(), stages.len());
        let (input, mut out) = (vec![0.5f32; 2 * 4800], vec![0.0f32; 6 * 4800]);
        g.process(&input, &mut out);
        assert!(
            (peaks.take(1) - 0.5).abs() < 1e-6,
            "the widened input is at the source level"
        );
        assert!(
            peaks.take(4) > 0.0,
            "the mode stage produced the surround mix"
        );
        assert_eq!(peaks.take(1), 0.0, "reading a peak resets it");
    }

    #[test]
    fn invalid_combinations_are_still_rejected() {
        let c = GraphConfig::new(Mode::Orbit(OrbitParams::default()));
        assert!(Graph::new(48000, 2, ChannelLayout::Surround51, c, 256).is_err());
        let c = GraphConfig::new(Mode::Upmix(UpmixParams::default()));
        assert!(Graph::new(48000, 5, ChannelLayout::Surround51, c, 256).is_err());
        let c = GraphConfig::new(Mode::Bypass);
        assert!(Graph::new(48000, 2, ChannelLayout::Surround51, c, 256).is_err());
    }

    #[test]
    fn output_is_independent_of_block_size() {
        let input = diag::pink_noise(48000, 1.0, 0.4, 2);
        let c = cfg(Mode::Upmix(UpmixParams::ambient()));
        let run = |block: usize| {
            let mut g = Graph::new(48000, 2, ChannelLayout::Surround51, c, block).unwrap();
            let mut out = vec![0.0; input.frames() * 6];
            g.process(&input.samples, &mut out);
            out
        };
        assert_eq!(run(64), run(4096));
    }

    #[test]
    fn the_graph_form_makes_no_allocations_while_processing() {
        // structural check: process() builds two one-element arrays on the stack and calls the executor; the executor's own
        // allocation-free behaviour is proved by audio-core's counting-allocator test
        let c = GraphConfig::new(Mode::Bypass);
        let mut g = Graph::new(48000, 2, ChannelLayout::Stereo, c, 256).unwrap();
        let (i, mut o) = (vec![0.1f32; 512], vec![0.0f32; 512]);
        g.process(&i, &mut o);
        assert!(o.iter().all(|v| v.is_finite()));
    }

    /// `cargo test --release -p audio-graph bench -- --ignored --nocapture`
    #[test]
    #[ignore = "benchmark: prints a table"]
    fn bench_graph_engine_against_the_serial_reference() {
        use std::time::Instant;
        let input = diag::pink_noise(48000, 2.0, 0.5, 2);
        let block = 256usize;
        let n = 6000;
        let cases: Vec<(&str, GraphConfig, ChannelLayout)> = vec![
            (
                "bypass + eq + rack + limiter",
                cfg(Mode::Bypass),
                ChannelLayout::Stereo,
            ),
            (
                "orbit",
                cfg(Mode::Orbit(OrbitParams::default())),
                ChannelLayout::Stereo,
            ),
            (
                "upmix 5.1",
                cfg(Mode::Upmix(UpmixParams::ambient())),
                ChannelLayout::Surround51,
            ),
        ];
        println!(
            "{:<32}{:>12}{:>12}{:>12}{:>12}",
            "block 256 @ 48 kHz (5333 us budget)",
            "ref mean us",
            "graph mean",
            "ref p99",
            "graph p99"
        );
        for (name, c, target) in cases {
            let oc = target.channel_count();
            let mut times = [Vec::new(), Vec::new()];
            for which in 0..2 {
                let mut out = vec![0.0f32; block * oc];
                let mut pos = 0;
                let mut run = |f: &mut dyn FnMut(&[f32], &mut [f32])| {
                    for _ in 0..n {
                        if pos + block * 2 > input.samples.len() {
                            pos = 0;
                        }
                        let t = Instant::now();
                        f(&input.samples[pos..pos + block * 2], &mut out);
                        times[which].push(t.elapsed().as_nanos() as f64 / 1000.0);
                        pos += block * 2;
                    }
                };
                if which == 0 {
                    let mut g = legacy::Graph::new(48000, 2, target, c, block).unwrap();
                    run(&mut |i, o| g.process(i, o));
                } else {
                    let mut g = Graph::new(48000, 2, target, c, block).unwrap();
                    run(&mut |i, o| g.process(i, o));
                }
            }
            let stat = |v: &mut Vec<f64>| {
                v.sort_by(|a, b| a.partial_cmp(b).unwrap());
                (
                    v.iter().sum::<f64>() / v.len() as f64,
                    v[v.len() * 99 / 100],
                )
            };
            let (a, b) = (stat(&mut times[0]), stat(&mut times[1]));
            println!(
                "{name:<32}{:>12.1}{:>12.1}{:>12.1}{:>12.1}",
                a.0, b.0, a.1, b.1
            );
        }
    }
}
