//! The executor: a validated graph made runnable.
//!
//! `Executor::prepare` runs on a control thread. It compiles the snapshot, resolves every channel count, builds each
//! node's processor through a `ProcessorFactory`, and allocates every buffer the graph will ever use: one input mix
//! buffer and one output buffer per port, a delay line on every connection whose branch is shorter than its sibling,
//! and a one-block store on every feedback connection. After that, `process` only moves samples: it never allocates,
//! locks, sorts or touches a file, and it does not drop anything.
//!
//! Signal semantics, all fixed and deterministic:
//! * Several connections into one input are **summed in connection order** (the order they were added to the graph),
//!   in `f32`, each scaled by its own level. There is no hidden clipping or normalisation; a `sum` or `bus` node can be
//!   given headroom, and every node reports the peak it has produced (`Executor::peaks`).
//! * A node's **fader** (`NodeDesc::gain_db`, mute, solo) is applied to its output after the processor, ramped over 10 ms
//!   so changes do not click. Ordinary connections carry the post-fader signal. A **send** may instead tap the signal
//!   **pre-fader**: it is then independent of the fader and of the node's own mute, but still obeys solo, so soloing a
//!   path silences the sends of everything outside it.
//! * Parallel branches are aligned: a connection whose branch arrives early is delayed so all inputs of a node line up
//!   to the sample. Declared node latency must equal what the processor reports, or preparation fails.
//! * A **feedback** connection is delayed by one block, so a loop through it is allowed. Its result therefore depends on
//!   the block size; every other graph is independent of how the host chops the stream.

use crate::automation::*;
use crate::{
    AutomationKind, GraphError, GraphSnapshot, LatencySamples, NodeDesc, NodeId, PortId, PortKind,
    ProcessConfig, Tap,
};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Most audio ports a processor sees on one side.
pub const MAX_PORTS: usize = 4;
/// Length of fader and send changes.
pub const FADE_MS: f64 = 10.0;

pub const KIND_INPUT: &str = "input";
pub const KIND_OUTPUT: &str = "output";

// ------------------------------------------------------------------------------------------ processors

/// A node's signal processing. Buffers are interleaved; the processor was built knowing its channel counts.
/// Everything is allocated in the factory or `activate`; `process` must not allocate, lock or block.
pub trait Processor: Send {
    /// Frames of delay the processor adds. Must equal the node's declared latency.
    fn latency(&self) -> u32 {
        0
    }
    fn params(&self) -> &'static [ParamSpec] {
        &[]
    }
    /// Apply a parameter value (already clamped to its range). Ids at or above `0x8000` are reserved.
    fn set_param(&mut self, _id: u16, _value: f32) {}
    /// `ins[i]` holds `frames` frames of the node's i-th audio input (the sum of everything connected to it);
    /// write `frames` frames to every slice in `outs`.
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], frames: usize);
    fn reset(&mut self) {}
    /// Receive a typed message from the owner of the executor (a settings struct, a prepared object to install). Called on
    /// the thread that runs `process`, between blocks, so it may not allocate or block either. Returns whether the message was
    /// meant for this processor. Parameters that fit in an `f32` belong in `set_param`; this is for everything that does not.
    fn control(&mut self, _msg: &mut dyn std::any::Any) -> bool {
        false
    }
}

/// What a factory is told about the node it builds.
pub struct NodeCtx<'a> {
    pub desc: &'a NodeDesc,
    pub config: ProcessConfig,
    /// Resolved channel count of each audio input and output.
    pub in_channels: Vec<usize>,
    pub out_channels: Vec<usize>,
    /// How many connections feed each audio input.
    pub fan_in: Vec<usize>,
}

pub trait ProcessorFactory: Send + Sync {
    fn create(&self, ctx: &NodeCtx<'_>) -> Result<Box<dyn Processor>, String>;
}

/// Options for `Executor::prepare`.
#[derive(Clone, Copy, Debug, Default)]
pub struct PrepareOptions {
    /// Pad every output to at least this many frames of latency, so a graph swapped in for another with different
    /// latency lines up with it during the crossfade.
    pub pad_latency: u32,
}

/// Mute and solo state of a node as the render thread needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeMask {
    /// Produces sound: not muted, and on a path to or from a soloed node when any node is soloed.
    pub audible: bool,
    /// Passes the solo test, ignoring the node's own mute. A pre-fader send follows this one.
    pub solo_ok: bool,
}

impl GraphSnapshot {
    /// The mute/solo state of every node, in node order. Computed on a control thread and handed to the render thread
    /// as data, so toggling solo needs no rebuild and loses no processor state.
    pub fn masks(&self) -> Vec<NodeMask> {
        let audible = self.audible();
        let soloed: Vec<NodeId> = self.nodes.iter().filter(|n| n.solo).map(|n| n.id).collect();
        let solo_keep = self.solo_keep(&soloed);
        self.nodes
            .iter()
            .map(|n| NodeMask {
                audible: audible.contains(&n.id),
                solo_ok: soloed.is_empty() || solo_keep.contains(&n.id),
            })
            .collect()
    }
}

// ------------------------------------------------------------------------------------------ small pieces

#[inline]
fn lin(db: f32) -> f32 {
    if db <= -120.0 {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

/// A linear ramp to a target over a fixed number of frames.
#[derive(Clone, Copy, Debug)]
struct Ramp {
    cur: f32,
    target: f32,
    step: f32,
    left: u32,
}

impl Ramp {
    fn at(v: f32) -> Self {
        Self {
            cur: v,
            target: v,
            step: 0.0,
            left: 0,
        }
    }

    fn set_target(&mut self, t: f32, frames: u32) {
        if t == self.target {
            return;
        }
        self.target = t;
        if frames == 0 {
            self.cur = t;
            self.left = 0;
        } else {
            self.left = frames;
            self.step = (t - self.cur) / frames as f32;
        }
    }

    fn settle(&mut self) {
        self.cur = self.target;
        self.left = 0;
    }

    #[inline]
    fn next(&mut self) -> f32 {
        if self.left == 0 {
            return self.cur;
        }
        self.cur += self.step;
        self.left -= 1;
        if self.left == 0 {
            self.cur = self.target;
        }
        self.cur
    }

    /// Scale `buf` (interleaved, `ch` channels) in place.
    fn apply(&mut self, buf: &mut [f32], ch: usize) {
        if self.left == 0 {
            if self.cur == 1.0 {
                return;
            }
            let g = self.cur;
            for s in buf {
                *s *= g;
            }
            return;
        }
        for frame in buf.chunks_exact_mut(ch) {
            let g = self.next();
            for s in frame {
                *s *= g;
            }
        }
    }

    /// `dst += src * gain`.
    fn accumulate(&mut self, dst: &mut [f32], src: &[f32], ch: usize) {
        let n = dst.len().min(src.len());
        if self.left == 0 {
            let g = self.cur;
            if g == 0.0 {
                return;
            }
            if g == 1.0 {
                for (d, s) in dst[..n].iter_mut().zip(&src[..n]) {
                    *d += *s;
                }
            } else {
                for (d, s) in dst[..n].iter_mut().zip(&src[..n]) {
                    *d += *s * g;
                }
            }
            return;
        }
        for (df, sf) in dst[..n].chunks_exact_mut(ch).zip(src[..n].chunks_exact(ch)) {
            let g = self.next();
            for (d, s) in df.iter_mut().zip(sf) {
                *d += *s * g;
            }
        }
    }
}

/// A fixed delay on an interleaved stream.
pub(crate) struct DelayLine {
    buf: Vec<f32>,
    pos: usize,
    frames: usize,
    ch: usize,
}

impl DelayLine {
    pub(crate) fn new(frames: usize, ch: usize) -> Self {
        Self {
            buf: vec![0.0; frames * ch],
            pos: 0,
            frames,
            ch,
        }
    }

    pub(crate) fn process(&mut self, io: &mut [f32]) {
        for frame in io.chunks_exact_mut(self.ch) {
            let base = self.pos * self.ch;
            for (c, s) in frame.iter_mut().enumerate() {
                std::mem::swap(s, &mut self.buf[base + c]);
            }
            self.pos += 1;
            if self.pos == self.frames {
                self.pos = 0;
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }
}

/// Peak of each node's output since it was last read. Shared with whoever watches the meters.
pub struct Peaks(Vec<AtomicU32>);

impl Peaks {
    fn new(n: usize) -> Arc<Self> {
        Arc::new(Self((0..n).map(|_| AtomicU32::new(0)).collect()))
    }

    /// The largest absolute sample the node has produced since the previous call, linear.
    pub fn take(&self, node_index: usize) -> f32 {
        self.0
            .get(node_index)
            .map_or(0.0, |a| f32::from_bits(a.swap(0, Ordering::Relaxed)))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[inline]
    fn note(&self, i: usize, v: f32) {
        // non-negative floats order the same as their bit patterns
        self.0[i].fetch_max(v.to_bits(), Ordering::Relaxed);
    }
}

/// Channel counts of a graph's external inputs and outputs. A swapped-in graph must match the running one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IoSignature {
    pub inputs: Vec<usize>,
    pub outputs: Vec<usize>,
}

// ------------------------------------------------------------------------------------------ runtime graph

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Input(usize),
    Output(usize),
    Proc,
}

struct NodeRt {
    role: Role,
    bypass: bool,
    proc: Option<Box<dyn Processor>>,
    specs: &'static [ParamSpec],
    in_ch: Vec<usize>,
    out_ch: Vec<usize>,
    in_bufs: Vec<Vec<f32>>,
    out_bufs: Vec<Vec<f32>>,
    /// Pre-fader copy of each output, allocated only where a pre-fader send reads it.
    pre_bufs: Vec<Vec<f32>>,
    /// Per input port, indices into `Executor::edges` in connection order.
    in_edges: Vec<Vec<usize>>,
    fader: Ramp,
    /// Fades the pre-fader copy of the output in and out with solo. Pre-fader sends ignore the fader and mute but not solo.
    solo_gate: Ramp,
    gain_db: f32,
    audible: bool,
    solo_ok: bool,
    muted: bool,
    out_delay: Option<DelayLine>,
}

impl NodeRt {
    fn fader_target(&self) -> f32 {
        if self.audible && !self.muted {
            lin(self.gain_db)
        } else {
            0.0
        }
    }
}

struct EdgeRt {
    from_node: usize,
    from_slot: usize,
    feedback: bool,
    tap: Tap,
    gain_db: f32,
    mute: bool,
    level: Ramp,
    delay: Option<DelayLine>,
    /// Previous block of the source, for a feedback connection.
    fb: Vec<f32>,
    fb_len: usize,
}

impl EdgeRt {
    fn level_target(&self) -> f32 {
        if self.mute {
            0.0
        } else {
            lin(self.gain_db)
        }
    }
}

pub struct Executor {
    version: u64,
    config: ProcessConfig,
    nodes: Vec<NodeRt>,
    ids: Vec<NodeId>,
    order: Vec<usize>,
    edges: Vec<EdgeRt>,
    /// Node index of each external input and output.
    inputs: Vec<usize>,
    scratch: Vec<f32>,
    fade_frames: u32,
    pos: u64,
    auto: AutomationRuntime,
    peaks: Arc<Peaks>,
    catalog: Arc<ParamCatalog>,
    latency: u32,
    sig: IoSignature,
}

fn label(n: &NodeDesc) -> String {
    format!("'{}' (node {})", n.kind, n.id.0)
}

fn perr<T>(s: String) -> Result<T, GraphError> {
    Err(GraphError::Prepare(s))
}

impl Executor {
    /// Build a runnable graph. Allocates freely; never call from the render thread.
    pub fn prepare(
        snap: &GraphSnapshot,
        config: &ProcessConfig,
        factory: &dyn ProcessorFactory,
        opts: PrepareOptions,
    ) -> Result<Self, GraphError> {
        let schedule = snap.compile(config)?;
        let n = snap.nodes.len();
        if snap.nodes.windows(2).any(|w| w[0].id >= w[1].id) {
            return perr("a snapshot's nodes must be sorted by id".into());
        }
        let ids: Vec<NodeId> = snap.nodes.iter().map(|x| x.id).collect();
        let index = |id: NodeId| {
            ids.binary_search(&id)
                .map_err(|_| GraphError::UnknownNode(id))
        };
        if snap.edges.len() > MAX_AUTOMATED_EDGES {
            return perr(format!(
                "a graph is limited to {MAX_AUTOMATED_EDGES} connections"
            ));
        }

        // audio ports only; control connections are validated by the model but are not executable
        let audio_ports = |d: &NodeDesc, dir_in: bool| -> Vec<usize> {
            let list = if dir_in { &d.inputs } else { &d.outputs };
            list.iter()
                .enumerate()
                .filter(|(_, p)| p.kind == PortKind::Audio)
                .map(|(i, _)| i)
                .collect()
        };
        let slot_of = |d: &NodeDesc, dir_in: bool, port: u8| -> Option<usize> {
            audio_ports(d, dir_in)
                .iter()
                .position(|&p| p == port as usize)
        };
        for e in &snap.edges {
            let (a, b) = (
                &snap.nodes[index(e.from.node)?],
                &snap.nodes[index(e.to.node)?],
            );
            if slot_of(a, false, e.from.index).is_none() || slot_of(b, true, e.to.index).is_none() {
                return perr(format!("control connection from {} to {}: control ports are validated but not executed; use automation", label(a), label(b)));
            }
        }

        // roles and shape
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        let mut roles = Vec::with_capacity(n);
        for (ni, d) in snap.nodes.iter().enumerate() {
            let (nin, nout) = (audio_ports(d, true).len(), audio_ports(d, false).len());
            if nin > MAX_PORTS || nout > MAX_PORTS {
                return perr(format!(
                    "{} has more than {MAX_PORTS} audio ports on a side",
                    label(d)
                ));
            }
            roles.push(match d.kind.as_str() {
                KIND_INPUT => {
                    if nin != 0 || nout != 1 {
                        return perr(format!("{} must have no inputs and one output", label(d)));
                    }
                    inputs.push(ni);
                    Role::Input(inputs.len() - 1)
                }
                KIND_OUTPUT => {
                    if nin != 1 || nout != 0 {
                        return perr(format!("{} must have one input and no outputs", label(d)));
                    }
                    outputs.push(ni);
                    Role::Output(outputs.len() - 1)
                }
                _ => Role::Proc,
            });
        }
        if outputs.is_empty() {
            return perr("the graph has no output node".into());
        }

        // resolve channel counts in run order
        let mut in_ch: Vec<Vec<usize>> = snap
            .nodes
            .iter()
            .map(|d| vec![0; audio_ports(d, true).len()])
            .collect();
        let mut out_ch: Vec<Vec<usize>> = snap
            .nodes
            .iter()
            .map(|d| vec![0; audio_ports(d, false).len()])
            .collect();
        for id in &schedule.order {
            let ni = index(*id)?;
            let d = &snap.nodes[ni];
            for (slot, port) in audio_ports(d, true).into_iter().enumerate() {
                let pid = PortId::input(d.id, port as u8);
                let src = snap.edges.iter().find(|e| !e.feedback && e.to == pid);
                in_ch[ni][slot] = match d.inputs[port].format.channel_count() {
                    Some(c) => c,
                    None => match src {
                        Some(e) => {
                            let si = index(e.from.node)?;
                            let ss = slot_of(&snap.nodes[si], false, e.from.index).unwrap_or(0);
                            out_ch[si][ss]
                        }
                        None => {
                            return Err(GraphError::Unconnected {
                                node: d.id,
                                kind: d.kind.clone(),
                                port: d.inputs[port].name.clone(),
                            });
                        }
                    },
                };
            }
            for (slot, port) in audio_ports(d, false).into_iter().enumerate() {
                out_ch[ni][slot] = match d.outputs[port].format.channel_count() {
                    Some(c) => c,
                    None => match in_ch[ni].first() {
                        Some(&c) => c,
                        None => return perr(format!("the channel count of output '{}' of {} cannot be known: it has no input to follow", d.outputs[port].name, label(d))),
                    },
                };
            }
        }
        for ni in &outputs {
            let d = &snap.nodes[*ni];
            if !snap.edges.iter().any(|e| e.to.node == d.id) {
                return Err(GraphError::Unconnected {
                    node: d.id,
                    kind: d.kind.clone(),
                    port: d.inputs[0].name.clone(),
                });
            }
        }
        for e in &snap.edges {
            let (si, ti) = (index(e.from.node)?, index(e.to.node)?);
            let (ss, ts) = (
                slot_of(&snap.nodes[si], false, e.from.index).unwrap_or(0),
                slot_of(&snap.nodes[ti], true, e.to.index).unwrap_or(0),
            );
            if out_ch[si][ss] != in_ch[ti][ts] {
                return perr(format!(
                    "{} outputs {} channels but {} takes {}; insert a channel-conversion node, formats are never converted silently",
                    label(&snap.nodes[si]),
                    out_ch[si][ss],
                    label(&snap.nodes[ti]),
                    in_ch[ti][ts]
                ));
            }
        }

        // processors and buffers
        let max = config.max_block_frames;
        let fade_frames = ((FADE_MS * 0.001 * config.sample_rate as f64) as u32).max(1);
        let masks = snap.masks();
        let mut catalog = ParamCatalog::default();
        let mut nodes: Vec<NodeRt> = Vec::with_capacity(n);
        for (ni, d) in snap.nodes.iter().enumerate() {
            let in_ports = audio_ports(d, true);
            let fan_in: Vec<usize> = in_ports
                .iter()
                .map(|&p| {
                    snap.edges
                        .iter()
                        .filter(|e| !e.feedback && e.to == PortId::input(d.id, p as u8))
                        .count()
                })
                .collect();
            let (proc, specs): (Option<Box<dyn Processor>>, &'static [ParamSpec]) =
                if roles[ni] == Role::Proc {
                    let ctx = NodeCtx {
                        desc: d,
                        config: *config,
                        in_channels: in_ch[ni].clone(),
                        out_channels: out_ch[ni].clone(),
                        fan_in,
                    };
                    let p = factory.create(&ctx).map_err(|e| {
                        GraphError::Prepare(format!("{} could not be built: {e}", label(d)))
                    })?;
                    if p.latency() != d.latency.0 {
                        return perr(format!(
                            "{} declares {} frames of latency but its processor reports {}",
                            label(d),
                            d.latency.0,
                            p.latency()
                        ));
                    }
                    let sp = p.params();
                    if sp.iter().any(|s| s.id > MAX_PROCESSOR_PARAM) {
                        return perr(format!(
                            "{} uses a parameter id in the executor's reserved range",
                            label(d)
                        ));
                    }
                    (Some(p), sp)
                } else {
                    (None, &[])
                };
            if d.bypass
                && roles[ni] == Role::Proc
                && (in_ch[ni].len() != 1 || out_ch[ni].len() != 1 || in_ch[ni][0] != out_ch[ni][0])
            {
                return perr(format!("{} cannot be bypassed: bypass needs one input and one output with the same channel count", label(d)));
            }
            for s in specs {
                catalog.insert(d.id, *s);
            }
            catalog.insert(
                d.id,
                ParamSpec {
                    id: PARAM_NODE_GAIN_DB,
                    name: "fader (dB)",
                    min: -120.0,
                    max: 24.0,
                    default: d.gain_db,
                },
            );
            catalog.insert(
                d.id,
                ParamSpec {
                    id: PARAM_NODE_MUTE,
                    name: "mute",
                    min: 0.0,
                    max: 1.0,
                    default: 0.0,
                },
            );
            let m = masks[ni];
            let mut rt = NodeRt {
                role: roles[ni],
                bypass: d.bypass,
                proc,
                specs,
                in_bufs: in_ch[ni].iter().map(|&c| vec![0.0; max * c]).collect(),
                out_bufs: out_ch[ni].iter().map(|&c| vec![0.0; max * c]).collect(),
                pre_bufs: out_ch[ni].iter().map(|_| Vec::new()).collect(),
                in_edges: vec![Vec::new(); in_ch[ni].len()],
                gain_db: d.gain_db,
                audible: m.audible,
                solo_ok: m.solo_ok,
                muted: false,
                in_ch: in_ch[ni].clone(),
                out_ch: out_ch[ni].clone(),
                fader: Ramp::at(0.0),
                solo_gate: Ramp::at(if m.solo_ok { 1.0 } else { 0.0 }),
                out_delay: None,
            };
            rt.fader = Ramp::at(rt.fader_target());
            nodes.push(rt);
        }
        catalog.set_edges(snap.edges.iter().map(|e| e.gain_db).collect());

        let mut edges: Vec<EdgeRt> = Vec::with_capacity(snap.edges.len());
        for (ei, e) in snap.edges.iter().enumerate() {
            let (si, ti) = (index(e.from.node)?, index(e.to.node)?);
            let ss = slot_of(&snap.nodes[si], false, e.from.index).unwrap_or(0);
            let ts = slot_of(&snap.nodes[ti], true, e.to.index).unwrap_or(0);
            let ch = in_ch[ti][ts];
            if e.tap == Tap::PreFader && nodes[si].pre_bufs[ss].is_empty() {
                nodes[si].pre_bufs[ss] = vec![0.0; max * ch];
            }
            nodes[ti].in_edges[ts].push(ei);
            let mut er = EdgeRt {
                from_node: si,
                from_slot: ss,
                feedback: e.feedback,
                tap: e.tap,
                gain_db: e.gain_db,
                mute: e.mute,
                level: Ramp::at(1.0),
                delay: None,
                fb: if e.feedback {
                    vec![0.0; max * ch]
                } else {
                    Vec::new()
                },
                fb_len: 0,
            };
            er.level = Ramp::at(er.level_target());
            edges.push(er);
        }
        for d in &schedule.compensation {
            let e = &snap.edges[d.edge];
            let ti = index(e.to.node)?;
            let ts = slot_of(&snap.nodes[ti], true, e.to.index).unwrap_or(0);
            edges[d.edge].delay = Some(DelayLine::new(d.frames as usize, in_ch[ti][ts]));
        }

        // line every output up to the latest one (and to the requested padding)
        let latest = outputs
            .iter()
            .map(|&o| schedule.arrival[&snap.nodes[o].id].0)
            .max()
            .unwrap_or(0)
            .max(opts.pad_latency);
        for &o in &outputs {
            let pad = latest - schedule.arrival[&snap.nodes[o].id].0;
            if pad > 0 {
                nodes[o].out_delay = Some(DelayLine::new(pad as usize, nodes[o].in_ch[0]));
            }
        }

        let max_ch = nodes
            .iter()
            .flat_map(|n| n.in_ch.iter().chain(n.out_ch.iter()))
            .copied()
            .max()
            .unwrap_or(1);
        let order: Vec<usize> = schedule
            .order
            .iter()
            .map(|id| index(*id))
            .collect::<Result<_, _>>()?;
        let sig = IoSignature {
            inputs: inputs.iter().map(|&i| nodes[i].out_ch[0]).collect(),
            outputs: outputs.iter().map(|&i| nodes[i].in_ch[0]).collect(),
        };
        Ok(Self {
            sig,
            version: snap.version,
            config: *config,
            peaks: Peaks::new(n),
            nodes,
            ids,
            order,
            edges,
            inputs,
            scratch: vec![0.0; max * max_ch],
            fade_frames,
            pos: 0,
            auto: AutomationRuntime::new(),
            catalog: Arc::new(catalog),
            latency: latest,
        })
    }

    // ---------------------------------------------------------------------------------------- queries

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn config(&self) -> &ProcessConfig {
        &self.config
    }

    /// Latency from any input to any output, in frames, after alignment.
    pub fn latency(&self) -> LatencySamples {
        LatencySamples(self.latency)
    }

    /// Channel counts of the external inputs and outputs. Computed once in `prepare`, so the render thread can compare
    /// signatures without allocating.
    pub fn io_signature(&self) -> &IoSignature {
        &self.sig
    }

    pub fn peaks(&self) -> Arc<Peaks> {
        self.peaks.clone()
    }

    pub fn catalog(&self) -> Arc<ParamCatalog> {
        self.catalog.clone()
    }

    pub fn node_index(&self, id: NodeId) -> Option<usize> {
        self.ids.binary_search(&id).ok()
    }

    pub fn position(&self) -> u64 {
        self.pos
    }

    /// Ramps that could not be tracked because too many were in flight and were applied as jumps instead.
    pub fn ramp_overflows(&self) -> u32 {
        self.auto.overflowed
    }

    // ---------------------------------------------------------------------------------------- control (render thread, between blocks)

    /// Offer `msg` to every processor, in run order; returns how many took it.
    pub fn control_all(&mut self, msg: &mut dyn std::any::Any) -> usize {
        let mut n = 0;
        for &ni in &self.order {
            if let Some(p) = self.nodes[ni].proc.as_mut() {
                n += p.control(msg) as usize;
            }
        }
        n
    }

    /// Offer `msg` to one node's processor.
    pub fn control(&mut self, node: NodeId, msg: &mut dyn std::any::Any) -> bool {
        let Some(ni) = self.node_index(node) else {
            return false;
        };
        self.nodes[ni].proc.as_mut().is_some_and(|p| p.control(msg))
    }

    /// Apply a parameter value now. Values are clamped to the parameter's range; unknown targets are ignored.
    pub fn set_param(&mut self, node: NodeId, param: u16, value: f32) {
        if !value.is_finite() {
            return;
        }
        if (PARAM_EDGE_GAIN_BASE..PARAM_EDGE_MUTE_BASE).contains(&param) {
            let fade = self.fade_frames;
            if let Some(e) = self.edges.get_mut((param - PARAM_EDGE_GAIN_BASE) as usize) {
                e.gain_db = value.clamp(-120.0, 24.0);
                let t = e.level_target();
                e.level.set_target(t, fade);
            }
            return;
        }
        if (PARAM_EDGE_MUTE_BASE..PARAM_NODE_GAIN_DB).contains(&param) {
            let fade = self.fade_frames;
            if let Some(e) = self.edges.get_mut((param - PARAM_EDGE_MUTE_BASE) as usize) {
                e.mute = value >= 0.5;
                let t = e.level_target();
                e.level.set_target(t, fade);
            }
            return;
        }
        let Some(ni) = self.node_index(node) else {
            return;
        };
        let fade = self.fade_frames;
        let n = &mut self.nodes[ni];
        match param {
            PARAM_NODE_GAIN_DB => {
                n.gain_db = value.clamp(-120.0, 24.0);
                let t = n.fader_target();
                n.fader.set_target(t, fade);
            }
            PARAM_NODE_MUTE => {
                n.muted = value >= 0.5;
                let t = n.fader_target();
                n.fader.set_target(t, fade);
            }
            _ => {
                if let (Some(spec), Some(p)) =
                    (n.specs.iter().find(|s| s.id == param), n.proc.as_mut())
                {
                    p.set_param(param, value.clamp(spec.min, spec.max));
                }
            }
        }
    }

    /// Install new mute/solo state. `masks` is in node order; a length mismatch is ignored.
    pub fn set_masks(&mut self, masks: &[NodeMask]) {
        if masks.len() != self.nodes.len() {
            return;
        }
        let fade = self.fade_frames;
        for (n, m) in self.nodes.iter_mut().zip(masks) {
            n.audible = m.audible;
            n.solo_ok = m.solo_ok;
            let t = n.fader_target();
            n.fader.set_target(t, fade);
            n.solo_gate
                .set_target(if m.solo_ok { 1.0 } else { 0.0 }, fade);
        }
    }

    /// Replace the automation plan; returns the old one so the caller can hand it to a thread that may free it.
    pub fn set_plan(&mut self, plan: Option<Box<AutomationPlan>>) -> Option<Box<AutomationPlan>> {
        let old = std::mem::replace(&mut self.auto.plan, plan);
        self.chase(self.pos);
        old
    }

    /// Move the timeline (a seek): automation lands on the values it has at `frame`.
    pub fn seek(&mut self, frame: u64) {
        self.pos = frame;
        self.chase(frame);
    }

    fn chase(&mut self, frame: u64) {
        self.auto.clear_ramps();
        let Some(plan) = self.auto.plan.take() else {
            self.auto.cursor = 0;
            return;
        };
        self.auto.cursor = plan.first_at_or_after(frame);
        plan.for_each_state_at(frame, |e, v| {
            self.set_param(e.node, e.param, v);
            if let AutomationKind::RampTo { value, frames } = e.kind {
                if frame >= e.frame && frame < e.frame + frames as u64 {
                    self.auto.start_ramp(ActiveRamp {
                        node: e.node,
                        param: e.param,
                        from: e.from,
                        to: value,
                        start: e.frame,
                        frames,
                    });
                }
            }
        });
        self.auto.plan = Some(plan);
    }

    /// Touch everything the graph will use: run two blocks of silence through it and clear it again. Freshly allocated
    /// buffers are mapped lazily by the operating system, so their first use takes page faults; doing that here, on the
    /// control thread, keeps those faults off the render thread when the graph is adopted. Leaves the graph as new.
    pub fn warm_up(&mut self) {
        let max = self.config.max_block_frames;
        let ins: Vec<Vec<f32>> = self
            .sig
            .inputs
            .iter()
            .map(|&c| vec![0.0; max * c])
            .collect();
        let mut outs: Vec<Vec<f32>> = self
            .sig
            .outputs
            .iter()
            .map(|&c| vec![0.0; max * c])
            .collect();
        for _ in 0..2 {
            let in_refs: Vec<&[f32]> = ins.iter().map(|v| v.as_slice()).collect();
            let mut out_refs: Vec<&mut [f32]> = outs.iter_mut().map(|v| v.as_mut_slice()).collect();
            self.process(&in_refs, &mut out_refs, max);
        }
        self.reset();
        for n in &self.peaks.0 {
            n.store(0, Ordering::Relaxed);
        }
        self.seek(0);
    }

    /// Clear every processor's memory and the delay lines. The timeline is left where it is.
    pub fn reset(&mut self) {
        for n in &mut self.nodes {
            if let Some(p) = n.proc.as_mut() {
                p.reset();
            }
            if let Some(d) = n.out_delay.as_mut() {
                d.clear();
            }
            n.fader.settle();
        }
        for e in &mut self.edges {
            if let Some(d) = e.delay.as_mut() {
                d.clear();
            }
            e.fb.fill(0.0);
            e.fb_len = 0;
            e.level.settle();
        }
    }

    // ---------------------------------------------------------------------------------------- processing

    /// Process `frames` frames. `inputs[k]` and `outputs[k]` are the k-th input and output node (in node-id order),
    /// interleaved. Any number of frames is accepted: the block is cut at the engine's maximum, at automation events,
    /// and on a fixed grid while a ramp runs. Allocation-free.
    pub fn process(&mut self, inputs: &[&[f32]], outputs: &mut [&mut [f32]], frames: usize) {
        let max = self.config.max_block_frames;
        let mut at = 0usize;
        while at < frames {
            let abs = self.pos;
            let mut len = (frames - at).min(max);
            if self.auto.plan.is_some() || self.auto.active > 0 {
                self.apply_automation(abs);
                if let Some(plan) = &self.auto.plan {
                    if self.auto.cursor < plan.len() {
                        let next = plan.event(self.auto.cursor).frame;
                        len = len.min((next - abs) as usize);
                    }
                }
                if self.auto.active > 0 {
                    len = len.min((RAMP_QUANTUM - abs % RAMP_QUANTUM) as usize);
                    for r in self.auto.ramps.iter().flatten() {
                        len = len.min((r.end().saturating_sub(abs)).max(1) as usize);
                    }
                }
            }
            let len = len.max(1);
            self.process_chunk(inputs, outputs, at, len);
            self.pos += len as u64;
            at += len;
        }
    }

    /// Convenience for a graph with one input and one output.
    pub fn process_one(&mut self, input: &[f32], output: &mut [f32]) {
        let ic = self.nodes[self.inputs[0]].out_ch[0];
        let frames = input.len() / ic.max(1);
        self.process(&[input], &mut [output], frames);
    }

    fn apply_automation(&mut self, abs: u64) {
        // events due at or before this frame
        while let Some(plan) = self.auto.plan.take() {
            if self.auto.cursor >= plan.len() || plan.event(self.auto.cursor).frame > abs {
                self.auto.plan = Some(plan);
                break;
            }
            let e = *plan.event(self.auto.cursor);
            self.auto.cursor += 1;
            self.auto.plan = Some(plan);
            match e.kind {
                AutomationKind::Set(v) => {
                    self.auto.cancel(e.node, e.param);
                    self.set_param(e.node, e.param, v);
                }
                AutomationKind::RampTo { value, frames } => {
                    if frames == 0 {
                        self.auto.cancel(e.node, e.param);
                        self.set_param(e.node, e.param, value);
                    } else if self.auto.start_ramp(ActiveRamp {
                        node: e.node,
                        param: e.param,
                        from: e.from,
                        to: value,
                        start: e.frame,
                        frames,
                    }) {
                        self.set_param(e.node, e.param, e.from);
                    } else {
                        self.set_param(e.node, e.param, value);
                    }
                }
            }
        }
        // ramps in flight
        if self.auto.active > 0 {
            for i in 0..MAX_ACTIVE_RAMPS {
                if let Some(r) = self.auto.ramps[i] {
                    // evaluated on the fixed grid (or at the ramp's own start), never at an arbitrary block edge,
                    // so the result does not depend on where the host happened to cut the stream
                    let at = if abs >= r.end() {
                        abs
                    } else {
                        (abs - abs % RAMP_QUANTUM).max(r.start)
                    };
                    self.set_param(r.node, r.param, r.value_at(at));
                    if abs >= r.end() {
                        self.auto.ramps[i] = None;
                        self.auto.active -= 1;
                    }
                }
            }
        }
    }

    fn process_chunk(
        &mut self,
        inputs: &[&[f32]],
        outputs: &mut [&mut [f32]],
        at: usize,
        len: usize,
    ) {
        for oi in 0..self.order.len() {
            let ni = self.order[oi];

            // gather: sum every connection into each input, in connection order
            let mut ins = std::mem::take(&mut self.nodes[ni].in_bufs);
            for (p, buf) in ins.iter_mut().enumerate() {
                let ch = self.nodes[ni].in_ch[p];
                let n = len * ch;
                let dst = &mut buf[..n];
                dst.fill(0.0);
                for &ei in &self.nodes[ni].in_edges[p] {
                    let e = &mut self.edges[ei];
                    let src_node = &self.nodes[e.from_node];
                    let src: &[f32] = if e.feedback {
                        &e.fb[..e.fb_len.min(n)]
                    } else if e.tap == Tap::PreFader {
                        &src_node.pre_bufs[e.from_slot][..n]
                    } else {
                        &src_node.out_bufs[e.from_slot][..n]
                    };
                    let src = match &mut e.delay {
                        Some(d) => {
                            let s = &mut self.scratch[..src.len()];
                            s.copy_from_slice(src);
                            d.process(s);
                            &*s
                        }
                        None => src,
                    };
                    e.level.accumulate(dst, src, ch);
                }
            }
            self.nodes[ni].in_bufs = ins;

            match self.nodes[ni].role {
                Role::Input(k) => {
                    let ch = self.nodes[ni].out_ch[0];
                    let n = len * ch;
                    let out = &mut self.nodes[ni].out_bufs[0][..n];
                    match inputs.get(k).and_then(|b| b.get(at * ch..(at + len) * ch)) {
                        Some(src) => out.copy_from_slice(src),
                        None => out.fill(0.0),
                    }
                }
                Role::Output(k) => {
                    let ch = self.nodes[ni].in_ch[0];
                    let n = len * ch;
                    let node = &mut self.nodes[ni];
                    let buf = &mut node.in_bufs[0][..n];
                    if let Some(d) = &mut node.out_delay {
                        d.process(buf);
                    }
                    node.fader.apply(buf, ch);
                    self.peaks.note(ni, peak(buf));
                    if let Some(dst) = outputs
                        .get_mut(k)
                        .and_then(|b| b.get_mut(at * ch..(at + len) * ch))
                    {
                        dst.copy_from_slice(buf);
                    }
                    continue;
                }
                Role::Proc => {
                    let node = &mut self.nodes[ni];
                    let mut outs = std::mem::take(&mut node.out_bufs);
                    if node.bypass {
                        let n = len * node.in_ch[0];
                        outs[0][..n].copy_from_slice(&node.in_bufs[0][..n]);
                    } else if let Some(proc) = node.proc.as_mut() {
                        let mut in_s: [&[f32]; MAX_PORTS] = [&[]; MAX_PORTS];
                        for (i, b) in node.in_bufs.iter().enumerate() {
                            in_s[i] = &b[..len * node.in_ch[i]];
                        }
                        let mut out_s: [&mut [f32]; MAX_PORTS] =
                            [&mut [], &mut [], &mut [], &mut []];
                        for (i, b) in outs.iter_mut().enumerate() {
                            out_s[i] = &mut b[..len * node.out_ch[i]];
                        }
                        proc.process(
                            &in_s[..node.in_bufs.len()],
                            &mut out_s[..node.out_ch.len()],
                            len,
                        );
                    }
                    node.out_bufs = outs;
                }
            }

            // pre-fader copy, then the fader
            let node = &mut self.nodes[ni];
            let gate_start = node.solo_gate;
            let mut gate_end = gate_start;
            for (s, pre) in node.pre_bufs.iter_mut().enumerate() {
                if !pre.is_empty() {
                    let n = len * node.out_ch[s];
                    pre[..n].copy_from_slice(&node.out_bufs[s][..n]);
                    gate_end = gate_start;
                    gate_end.apply(&mut pre[..n], node.out_ch[s]);
                }
            }
            node.solo_gate = gate_end;
            // every output port of a node shares one fader, so each port starts from the same ramp position
            let start = node.fader;
            let mut end = start;
            for (s, out) in node.out_bufs.iter_mut().enumerate() {
                let ch = node.out_ch[s];
                end = start;
                end.apply(&mut out[..len * ch], ch);
            }
            node.fader = end;
            let mut pk = 0f32;
            for (s, out) in node.out_bufs.iter().enumerate() {
                pk = pk.max(peak(&out[..len * node.out_ch[s]]));
            }
            self.peaks.note(ni, pk);
        }

        // remember this block for the feedback connections
        for e in &mut self.edges {
            if e.feedback {
                let src = &self.nodes[e.from_node];
                let s = if e.tap == Tap::PreFader {
                    &src.pre_bufs[e.from_slot]
                } else {
                    &src.out_bufs[e.from_slot]
                };
                let n = (len * src.out_ch[e.from_slot]).min(s.len()).min(e.fb.len());
                e.fb[..n].copy_from_slice(&s[..n]);
                e.fb_len = n;
            }
        }
    }
}

#[inline]
fn peak(buf: &[f32]) -> f32 {
    buf.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}
