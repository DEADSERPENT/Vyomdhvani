//! The vocabulary of the audio graph, and the logic that makes a graph safe to run.
//!
//! This crate describes graphs; it does not process audio. A `GraphBuilder` collects nodes with typed ports and
//! connections, and `snapshot()` validates them into an immutable `GraphSnapshot`: ports exist and point the
//! right way, channel layouts are compatible, and any cycle goes through an explicit feedback edge. `compile()`
//! turns a snapshot into a `Schedule` (run order, per-node latency, delay compensation for parallel branches,
//! mute and solo resolved). `diff()` says what a safe swap must add, keep and retire. Compilation is meant to
//! run on a control thread; the render thread only ever receives the finished schedule, and hands retired
//! objects back through a `Reclaimer` so nothing is dropped on it.

//!
//! The rest of the crate runs graphs: `exec` is the render-side executor (preallocated buffers, summing, sends,
//! latency alignment, automation), `builtin` the node kinds, `runtime` the off-thread compiler, the lock-free
//! publication of prepared graphs and the deferred reclamation of retired ones, and `telemetry` the diagnostics
//! worker. See `docs/graph-engine.md` for the ownership protocol.

pub mod automation;
pub mod builtin;
pub mod exec;
pub mod runtime;
pub mod telemetry;

use audio_types::ChannelLayout;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

pub type SampleRate = u32;
pub type ChannelCount = usize;
pub type FrameCount = usize;

// ------------------------------------------------------------------------------------------ identifiers

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PortDir {
    In,
    Out,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PortId {
    pub node: NodeId,
    pub dir: PortDir,
    pub index: u8,
}

impl PortId {
    pub const fn input(node: NodeId, index: u8) -> Self {
        Self {
            node,
            dir: PortDir::In,
            index,
        }
    }
    pub const fn output(node: NodeId, index: u8) -> Self {
        Self {
            node,
            dir: PortDir::Out,
            index,
        }
    }
}

/// Latency in frames at the graph's sample rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LatencySamples(pub u32);

impl LatencySamples {
    pub fn as_millis(self, rate: SampleRate) -> f64 {
        self.0 as f64 * 1000.0 / rate.max(1) as f64
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleFormat {
    F32,
    F64,
    I16,
    I24,
    I32,
}

impl SampleFormat {
    pub const fn bits(self) -> u32 {
        match self {
            Self::F32 | Self::I32 => 32,
            Self::F64 => 64,
            Self::I16 => 16,
            Self::I24 => 24,
        }
    }
    pub const fn is_float(self) -> bool {
        matches!(self, Self::F32 | Self::F64)
    }
}

/// How a graph is run: fixed for the lifetime of a compiled graph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProcessConfig {
    pub sample_rate: SampleRate,
    /// Largest block the graph will be asked to process.
    pub max_block_frames: FrameCount,
    /// Channel count of the graph's output bus.
    pub channels: ChannelCount,
    pub format: SampleFormat,
}

impl ProcessConfig {
    pub fn new(
        sample_rate: SampleRate,
        max_block_frames: FrameCount,
        channels: ChannelCount,
    ) -> Self {
        Self {
            sample_rate,
            max_block_frames,
            channels,
            format: SampleFormat::F32,
        }
    }

    pub fn validate(&self) -> Result<(), GraphError> {
        if !(8_000..=768_000).contains(&self.sample_rate) {
            return Err(GraphError::BadConfig(format!(
                "sample rate {} Hz is outside 8 kHz to 768 kHz",
                self.sample_rate
            )));
        }
        if self.max_block_frames == 0 || self.max_block_frames > 1 << 20 {
            return Err(GraphError::BadConfig(format!(
                "block size {} is outside 1 to 1048576 frames",
                self.max_block_frames
            )));
        }
        if self.channels == 0 || self.channels > 256 {
            return Err(GraphError::BadConfig(format!(
                "{} channels is outside 1 to 256",
                self.channels
            )));
        }
        Ok(())
    }
}

// ------------------------------------------------------------------------------------------ ports

/// What a port carries, for connection checking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortFormat {
    /// Any channel count or layout (a gain stage, a meter).
    Any,
    /// Exactly this standard layout.
    Layout(ChannelLayout),
    /// This many channels with no standard layout (a custom speaker array's direct outs).
    Channels(ChannelCount),
}

impl PortFormat {
    pub fn channel_count(self) -> Option<ChannelCount> {
        match self {
            Self::Any => None,
            Self::Layout(l) => Some(l.channel_count()),
            Self::Channels(n) => Some(n),
        }
    }

    /// Can a signal of format `from` feed a port of format `to` without a conversion node? Nothing is converted
    /// silently: two standard layouts must be identical, and a custom channel count only meets the same count.
    /// `Any` is for nodes that are channel-agnostic by construction (a gain stage, a meter); the executor resolves
    /// it to a concrete count and rejects the graph if the counts along an edge disagree.
    pub fn feeds(from: PortFormat, to: PortFormat) -> bool {
        match (from, to) {
            (Self::Any, _) | (_, Self::Any) => true,
            (Self::Layout(a), Self::Layout(b)) => a == b,
            (Self::Channels(a), Self::Channels(b)) => a == b,
            _ => false,
        }
    }

    /// Plain words for error messages.
    pub fn describe(self) -> String {
        match self {
            Self::Any => "any-channel".to_string(),
            Self::Layout(l) => l.to_string(),
            Self::Channels(n) => format!("{n}-channel"),
        }
    }
}

/// What a port carries. Audio and control signals never mix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PortKind {
    /// Sample-rate audio, interleaved, the graph's block size.
    Audio,
    /// Parameter and automation control. Control ports connect only to control ports and are never summed into audio.
    Control,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PortSpec {
    pub name: String,
    pub format: PortFormat,
    pub kind: PortKind,
}

impl PortSpec {
    pub fn new(name: &str, format: PortFormat) -> Self {
        Self {
            name: name.to_string(),
            format,
            kind: PortKind::Audio,
        }
    }

    pub fn control(name: &str) -> Self {
        Self {
            name: name.to_string(),
            format: PortFormat::Any,
            kind: PortKind::Control,
        }
    }
}

// ------------------------------------------------------------------------------------------ nodes and edges

#[derive(Clone, Debug, PartialEq)]
pub struct NodeDesc {
    pub id: NodeId,
    /// What the node is (`"source"`, `"eq"`, `"upmix"`, `"output"`); the engine maps kinds to processors.
    pub kind: String,
    pub inputs: Vec<PortSpec>,
    pub outputs: Vec<PortSpec>,
    pub latency: LatencySamples,
    pub bypass: bool,
    pub mute: bool,
    pub solo: bool,
    /// The node's fader, applied to its output after the processor (dB). A pre-fader send taps the signal before it.
    pub gain_db: f32,
    /// The only sample rate the node can run at; `None` means any. Checked against the graph's rate at compile time.
    pub sample_rate: Option<SampleRate>,
    /// Construction arguments for the processor (a delay's length, a limiter's ceiling). Meaning is per `kind`.
    pub args: Vec<f32>,
}

/// Where a send takes its signal from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tap {
    /// After the source node's fader, mute and solo: the send follows what the listener hears from that node.
    PostFader,
    /// Before the fader: the send level is independent of the source's fader and mute.
    PreFader,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub from: PortId,
    pub to: PortId,
    /// A feedback edge closes a loop: it is delayed by one block, so cycles through it are allowed.
    pub feedback: bool,
    /// Level of this connection. On a send this is the send level.
    pub gain_db: f32,
    pub tap: Tap,
    /// A muted connection carries nothing (a muted send).
    pub mute: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GraphError {
    BadConfig(String),
    UnknownNode(NodeId),
    UnknownPort(PortId),
    WrongDirection,
    /// `detail` names both ends and both formats in plain words.
    IncompatibleFormats {
        from: PortId,
        to: PortId,
        detail: String,
    },
    KindMismatch {
        from: PortId,
        to: PortId,
        detail: String,
    },
    Cycle(Vec<NodeId>),
    SelfConnection(NodeId),
    TooManyNodes,
    DuplicateEdge(PortId, PortId),
    /// A node that can only run at another sample rate.
    SampleRate {
        node: NodeId,
        kind: String,
        wants: SampleRate,
        graph: SampleRate,
    },
    /// A required input has nothing connected to it.
    Unconnected {
        node: NodeId,
        kind: String,
        port: String,
    },
    /// Preparing the graph for the render thread failed (channel counts, latency, processors, automation targets).
    Prepare(String),
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadConfig(s) | Self::Prepare(s) => f.write_str(s),
            Self::UnknownNode(n) => write!(f, "node {} does not exist", n.0),
            Self::UnknownPort(p) => {
                write!(f, "node {} has no {:?} port {}", p.node.0, p.dir, p.index)
            }
            Self::WrongDirection => {
                f.write_str("a connection must go from an output port to an input port")
            }
            Self::IncompatibleFormats { detail, .. } | Self::KindMismatch { detail, .. } => {
                f.write_str(detail)
            }
            Self::Cycle(n) => write!(
                f,
                "the graph loops through nodes {:?} without a feedback edge",
                n.iter().map(|x| x.0).collect::<Vec<_>>()
            ),
            Self::SelfConnection(n) => write!(f, "node {} is connected to itself", n.0),
            Self::TooManyNodes => f.write_str("a graph is limited to 4096 nodes"),
            Self::DuplicateEdge(a, b) => write!(
                f,
                "node {} is already connected to node {} on those ports",
                a.node.0, b.node.0
            ),
            Self::SampleRate {
                node,
                kind,
                wants,
                graph,
            } => write!(
                f,
                "'{kind}' (node {}) runs only at {wants} Hz but the graph runs at {graph} Hz",
                node.0
            ),
            Self::Unconnected { node, kind, port } => write!(
                f,
                "input '{port}' of '{kind}' (node {}) has nothing connected",
                node.0
            ),
        }
    }
}
impl std::error::Error for GraphError {}

pub const MAX_NODES: usize = 4096;

// ------------------------------------------------------------------------------------------ builder and snapshot

#[derive(Clone, Debug, Default)]
pub struct GraphBuilder {
    nodes: BTreeMap<NodeId, NodeDesc>,
    edges: Vec<Edge>,
    next: u32,
}

impl GraphBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_node(
        &mut self,
        kind: &str,
        inputs: Vec<PortSpec>,
        outputs: Vec<PortSpec>,
        latency: LatencySamples,
    ) -> Result<NodeId, GraphError> {
        if self.nodes.len() >= MAX_NODES {
            return Err(GraphError::TooManyNodes);
        }
        let id = NodeId(self.next);
        self.next += 1;
        self.nodes.insert(
            id,
            NodeDesc {
                id,
                kind: kind.to_string(),
                inputs,
                outputs,
                latency,
                bypass: false,
                mute: false,
                solo: false,
                gain_db: 0.0,
                sample_rate: None,
                args: Vec::new(),
            },
        );
        Ok(id)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Result<&mut NodeDesc, GraphError> {
        self.nodes.get_mut(&id).ok_or(GraphError::UnknownNode(id))
    }

    pub fn node(&self, id: NodeId) -> Option<&NodeDesc> {
        self.nodes.get(&id)
    }

    /// Mutable access to a connection (its level, mute or tap) by its position in connection order.
    pub fn edge_mut(&mut self, index: usize) -> Option<&mut Edge> {
        self.edges.get_mut(index)
    }

    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    fn port_spec(&self, p: PortId) -> Result<(&NodeDesc, &PortSpec), GraphError> {
        let n = self
            .nodes
            .get(&p.node)
            .ok_or(GraphError::UnknownNode(p.node))?;
        let list = if p.dir == PortDir::In {
            &n.inputs
        } else {
            &n.outputs
        };
        list.get(p.index as usize)
            .map(|s| (n, s))
            .ok_or(GraphError::UnknownPort(p))
    }

    /// Connect an output port to an input port. Several edges into one input are summed (a bus); one output may
    /// feed several inputs (a split or send).
    pub fn connect(&mut self, from: PortId, to: PortId) -> Result<(), GraphError> {
        self.connect_with(from, to, false, 0.0)
    }

    /// Connect through a feedback edge (delayed by one block, so it may close a loop).
    pub fn connect_feedback(&mut self, from: PortId, to: PortId) -> Result<(), GraphError> {
        self.connect_with(from, to, true, 0.0)
    }

    pub fn connect_with(
        &mut self,
        from: PortId,
        to: PortId,
        feedback: bool,
        gain_db: f32,
    ) -> Result<(), GraphError> {
        self.connect_edge(from, to, feedback, gain_db, Tap::PostFader)
    }

    /// A send: a controllable copy of the source's signal into another path (usually a bus or an effect return).
    /// `tap` says whether the copy is taken before or after the source's fader. A send is an ordinary summing input
    /// on the destination, so a return is simply the output of the node that processed it, connected onward.
    pub fn connect_send(
        &mut self,
        from: PortId,
        to: PortId,
        tap: Tap,
        gain_db: f32,
    ) -> Result<(), GraphError> {
        self.connect_edge(from, to, false, gain_db, tap)
    }

    fn connect_edge(
        &mut self,
        from: PortId,
        to: PortId,
        feedback: bool,
        gain_db: f32,
        tap: Tap,
    ) -> Result<(), GraphError> {
        if from.dir != PortDir::Out || to.dir != PortDir::In {
            return Err(GraphError::WrongDirection);
        }
        if from.node == to.node {
            return Err(GraphError::SelfConnection(from.node));
        }
        let ((fnode, fspec), (tnode, tspec)) = (self.port_spec(from)?, self.port_spec(to)?);
        let describe = |n: &NodeDesc, s: &PortSpec, dir: &str| {
            format!("{dir} '{}' of '{}' (node {})", s.name, n.kind, n.id.0)
        };
        if fspec.kind != tspec.kind {
            let detail = format!(
                "{} carries {:?} but {} takes {:?}",
                describe(fnode, fspec, "output"),
                fspec.kind,
                describe(tnode, tspec, "input"),
                tspec.kind
            );
            return Err(GraphError::KindMismatch { from, to, detail });
        }
        if !PortFormat::feeds(fspec.format, tspec.format) {
            let detail = format!(
                "{} is {} but {} is {}; insert a channel-conversion node, formats are never converted silently",
                describe(fnode, fspec, "output"),
                fspec.format.describe(),
                describe(tnode, tspec, "input"),
                tspec.format.describe()
            );
            return Err(GraphError::IncompatibleFormats { from, to, detail });
        }
        if self.edges.iter().any(|e| e.from == from && e.to == to) {
            return Err(GraphError::DuplicateEdge(from, to));
        }
        self.edges.push(Edge {
            from,
            to,
            feedback,
            gain_db: if gain_db.is_finite() {
                gain_db.clamp(-120.0, 24.0)
            } else {
                0.0
            },
            tap,
            mute: false,
        });
        Ok(())
    }

    /// Would adding the (non-feedback) connection `from -> to` close a loop? Lets an editor refuse before connecting.
    pub fn would_loop(&self, from: NodeId, to: NodeId) -> bool {
        if from == to {
            return true;
        }
        let mut seen = BTreeSet::new();
        let mut stack = vec![to];
        while let Some(n) = stack.pop() {
            if n == from {
                return true;
            }
            for e in self
                .edges
                .iter()
                .filter(|e| !e.feedback && e.from.node == n)
            {
                if seen.insert(e.to.node) {
                    stack.push(e.to.node);
                }
            }
        }
        false
    }

    pub fn remove_node(&mut self, id: NodeId) -> Result<(), GraphError> {
        self.nodes.remove(&id).ok_or(GraphError::UnknownNode(id))?;
        self.edges.retain(|e| e.from.node != id && e.to.node != id);
        Ok(())
    }

    /// Validate and freeze. Fails if a loop is not closed by a feedback edge.
    pub fn snapshot(&self, version: u64) -> Result<GraphSnapshot, GraphError> {
        let snap = GraphSnapshot {
            version,
            nodes: self.nodes.values().cloned().collect(),
            edges: self.edges.clone(),
        };
        snap.order()?; // proves there is no unbroken cycle
        Ok(snap)
    }
}

/// An immutable, validated description of a graph.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphSnapshot {
    pub version: u64,
    pub nodes: Vec<NodeDesc>,
    pub edges: Vec<Edge>,
}

impl GraphSnapshot {
    pub fn node(&self, id: NodeId) -> Option<&NodeDesc> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Topological order of the non-feedback edges; the error names the nodes of a loop.
    fn order(&self) -> Result<Vec<NodeId>, GraphError> {
        let mut indeg: BTreeMap<NodeId, usize> = self.nodes.iter().map(|n| (n.id, 0)).collect();
        for e in self.edges.iter().filter(|e| !e.feedback) {
            *indeg
                .get_mut(&e.to.node)
                .ok_or(GraphError::UnknownNode(e.to.node))? += 1;
        }
        let mut ready: VecDeque<NodeId> = indeg
            .iter()
            .filter(|(_, d)| **d == 0)
            .map(|(n, _)| *n)
            .collect();
        let mut out = Vec::with_capacity(self.nodes.len());
        while let Some(n) = ready.pop_front() {
            out.push(n);
            for e in self
                .edges
                .iter()
                .filter(|e| !e.feedback && e.from.node == n)
            {
                let d = indeg
                    .get_mut(&e.to.node)
                    .ok_or(GraphError::UnknownNode(e.to.node))?;
                *d -= 1;
                if *d == 0 {
                    ready.push_back(e.to.node);
                }
            }
        }
        if out.len() != self.nodes.len() {
            let stuck: Vec<NodeId> = indeg
                .into_iter()
                .filter(|(_, d)| *d > 0)
                .map(|(n, _)| n)
                .collect();
            return Err(GraphError::Cycle(stuck));
        }
        Ok(out)
    }

    /// Audio input ports with no connection. Most are fine (an unconnected input is silence); the executor refuses
    /// the ones that cannot be: an output node, or a port whose channel count can only come from its source.
    pub fn unconnected_inputs(&self) -> Vec<PortId> {
        let mut out = Vec::new();
        for n in &self.nodes {
            for (i, spec) in n.inputs.iter().enumerate() {
                if spec.kind != PortKind::Audio {
                    continue;
                }
                let p = PortId::input(n.id, i as u8);
                if !self.edges.iter().any(|e| e.to == p) {
                    out.push(p);
                }
            }
        }
        out
    }

    fn upstream(&self, start: NodeId) -> BTreeSet<NodeId> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![start];
        while let Some(n) = stack.pop() {
            for e in self.edges.iter().filter(|e| !e.feedback && e.to.node == n) {
                if seen.insert(e.from.node) {
                    stack.push(e.from.node);
                }
            }
        }
        seen
    }

    fn downstream(&self, start: NodeId) -> BTreeSet<NodeId> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![start];
        while let Some(n) = stack.pop() {
            for e in self
                .edges
                .iter()
                .filter(|e| !e.feedback && e.from.node == n)
            {
                if seen.insert(e.to.node) {
                    stack.push(e.to.node);
                }
            }
        }
        seen
    }

    /// Which nodes produce sound. A muted node is silent. With no solo, everything unmuted is audible. With one or
    /// more solos, a node is audible only if it is a soloed node or lies on a path to or from one, so the signal can
    /// still reach the output while the branches beside the soloed one go quiet.
    pub fn audible(&self) -> BTreeSet<NodeId> {
        let soloed: Vec<NodeId> = self.nodes.iter().filter(|n| n.solo).map(|n| n.id).collect();
        let mut keep: BTreeSet<NodeId> = if soloed.is_empty() {
            self.nodes.iter().map(|n| n.id).collect()
        } else {
            self.solo_keep(&soloed)
        };
        for n in self.nodes.iter().filter(|n| n.mute) {
            keep.remove(&n.id);
        }
        keep
    }

    /// The soloed nodes plus everything upstream and downstream of them, following sends and buses like any other
    /// connection: soloing a track keeps the bus and effect return it feeds, and what feeds the track.
    fn solo_keep(&self, soloed: &[NodeId]) -> BTreeSet<NodeId> {
        let mut k = BTreeSet::new();
        for s in soloed {
            k.insert(*s);
            k.extend(self.upstream(*s));
            k.extend(self.downstream(*s));
        }
        k
    }

    /// Order the nodes, propagate latency and work out the delay each connection needs so parallel branches line up.
    pub fn compile(&self, config: &ProcessConfig) -> Result<Schedule, GraphError> {
        config.validate()?;
        for n in &self.nodes {
            if let Some(r) = n.sample_rate {
                if r != config.sample_rate {
                    return Err(GraphError::SampleRate {
                        node: n.id,
                        kind: n.kind.clone(),
                        wants: r,
                        graph: config.sample_rate,
                    });
                }
            }
            if !n.gain_db.is_finite() {
                return Err(GraphError::BadConfig(format!(
                    "'{}' (node {}) has a non-finite gain",
                    n.kind, n.id.0
                )));
            }
        }
        let order = self.order()?;
        let mut arrival: BTreeMap<NodeId, u32> = BTreeMap::new(); // frames of latency before the node's output
        let mut input_align: BTreeMap<NodeId, u32> = BTreeMap::new(); // when all inputs are aligned
        for id in &order {
            let node = self.node(*id).ok_or(GraphError::UnknownNode(*id))?;
            let latest_in = self
                .edges
                .iter()
                .filter(|e| !e.feedback && e.to.node == *id)
                .map(|e| arrival[&e.from.node])
                .max()
                .unwrap_or(0);
            input_align.insert(*id, latest_in);
            // a bypassed node passes its input through with no delay
            arrival.insert(
                *id,
                latest_in + if node.bypass { 0 } else { node.latency.0 },
            );
        }
        let compensation = self
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.feedback)
            .map(|(i, e)| EdgeDelay {
                edge: i,
                frames: input_align[&e.to.node] - arrival[&e.from.node],
            })
            .filter(|d| d.frames > 0)
            .collect();
        let total = arrival.values().copied().max().unwrap_or(0);
        Ok(Schedule {
            version: self.version,
            order,
            arrival: arrival
                .into_iter()
                .map(|(n, l)| (n, LatencySamples(l)))
                .collect(),
            compensation,
            audible: self.audible(),
            total_latency: LatencySamples(total),
            config: *config,
        })
    }

    /// What a swap from `self` to `next` must do: nodes to build, nodes to keep running, nodes to retire.
    pub fn diff(&self, next: &GraphSnapshot) -> SwapPlan {
        let old: BTreeMap<NodeId, &NodeDesc> = self.nodes.iter().map(|n| (n.id, n)).collect();
        let new: BTreeMap<NodeId, &NodeDesc> = next.nodes.iter().map(|n| (n.id, n)).collect();
        let mut plan = SwapPlan::default();
        for (id, n) in &new {
            match old.get(id) {
                None => plan.add.push(*id),
                Some(o)
                    if o.kind != n.kind
                        || o.inputs != n.inputs
                        || o.outputs != n.outputs
                        || o.args != n.args =>
                {
                    plan.replace.push(*id); // a different processor under the same id: build a new one
                }
                Some(_) => plan.keep.push(*id),
            }
        }
        plan.remove = old
            .keys()
            .filter(|id| !new.contains_key(id))
            .copied()
            .collect();
        plan.rewired = self.edges != next.edges;
        plan
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeDelay {
    /// Index into `GraphSnapshot::edges`.
    pub edge: usize,
    pub frames: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Schedule {
    pub version: u64,
    pub order: Vec<NodeId>,
    /// Latency from the graph's sources to each node's output.
    pub arrival: BTreeMap<NodeId, LatencySamples>,
    /// Extra delay to put on each connection whose branch is shorter than its sibling.
    pub compensation: Vec<EdgeDelay>,
    pub audible: BTreeSet<NodeId>,
    pub total_latency: LatencySamples,
    pub config: ProcessConfig,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SwapPlan {
    pub add: Vec<NodeId>,
    pub keep: Vec<NodeId>,
    pub replace: Vec<NodeId>,
    pub remove: Vec<NodeId>,
    pub rewired: bool,
}

impl SwapPlan {
    /// A change that touches no processor can be applied by changing connections alone.
    pub fn needs_new_processors(&self) -> bool {
        !self.add.is_empty() || !self.replace.is_empty()
    }
}

// ------------------------------------------------------------------------------------------ automation

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AutomationKind {
    /// Jump to the value at the event's frame.
    Set(f32),
    /// Glide to the value over `frames`, starting at the event's frame.
    RampTo { value: f32, frames: u32 },
}

/// A parameter change at an exact sample position, so automation does not depend on block boundaries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutomationEvent {
    pub node: NodeId,
    pub param: u16,
    /// Position in frames from the start of the timeline.
    pub frame: u64,
    pub kind: AutomationKind,
}

/// Events for one graph, kept in time order and drawn off block by block.
#[derive(Clone, Debug, Default)]
pub struct AutomationLane {
    events: Vec<AutomationEvent>,
    cursor: usize,
}

pub const MAX_AUTOMATION_EVENTS: usize = 1_000_000;

impl AutomationLane {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert in time order (events at the same frame keep the order they were added). Refuses non-finite values.
    pub fn push(&mut self, e: AutomationEvent) -> bool {
        let finite = match e.kind {
            AutomationKind::Set(v) | AutomationKind::RampTo { value: v, .. } => v.is_finite(),
        };
        if !finite || self.events.len() >= MAX_AUTOMATION_EVENTS {
            return false;
        }
        let at = self.events.partition_point(|x| x.frame <= e.frame);
        self.events.insert(at, e);
        if at < self.cursor {
            self.cursor = at; // an insertion in the past is still delivered
        }
        true
    }

    /// Events whose frame is in `[start, end)`, in order, each returned once.
    pub fn due(&mut self, start: u64, end: u64) -> &[AutomationEvent] {
        while self.cursor < self.events.len() && self.events[self.cursor].frame < start {
            self.cursor += 1;
        }
        let from = self.cursor;
        while self.cursor < self.events.len() && self.events[self.cursor].frame < end {
            self.cursor += 1;
        }
        &self.events[from..self.cursor]
    }

    /// Jump the playhead (a seek): the next `due` call starts from the events at or after `frame`.
    pub fn seek(&mut self, frame: u64) {
        self.cursor = self.events.partition_point(|x| x.frame < frame);
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// All events in time order.
    pub fn events(&self) -> &[AutomationEvent] {
        &self.events
    }
}

/// Value of a parameter at `frame` given its events (a `Set` is immediate; a `RampTo` glides linearly).
pub fn value_at(events: &[AutomationEvent], initial: f32, frame: u64) -> f32 {
    let mut v = initial;
    for e in events.iter().filter(|e| e.frame <= frame) {
        match e.kind {
            AutomationKind::Set(x) => v = x,
            AutomationKind::RampTo { value, frames } => {
                let t = if frames == 0 {
                    1.0
                } else {
                    ((frame - e.frame) as f32 / frames as f32).min(1.0)
                };
                v += (value - v) * t;
                if t >= 1.0 {
                    v = value;
                }
            }
        }
    }
    v
}

// ------------------------------------------------------------------------------------------ deferred reclamation

/// Retired objects travel from the render thread to a control thread through a bounded lock-free queue, so the
/// render thread never frees memory.
pub struct RetireSender<T> {
    tx: rtrb::Producer<T>,
    dropped_on_full: u64,
}

pub struct Reclaimer<T> {
    rx: rtrb::Consumer<T>,
}

pub fn reclaimer<T>(capacity: usize) -> (RetireSender<T>, Reclaimer<T>) {
    let (tx, rx) = rtrb::RingBuffer::new(capacity.max(1));
    (
        RetireSender {
            tx,
            dropped_on_full: 0,
        },
        Reclaimer { rx },
    )
}

impl<T> RetireSender<T> {
    /// Hand an object over for disposal. If the queue is full the object is returned, so the caller can keep it
    /// and retry on the next block instead of freeing it here.
    pub fn retire(&mut self, item: T) -> Result<(), T> {
        self.tx.push(item).map_err(|rtrb::PushError::Full(i)| {
            self.dropped_on_full += 1;
            i
        })
    }

    /// How many times `retire` found the queue full.
    pub fn full_count(&self) -> u64 {
        self.dropped_on_full
    }
}

impl<T> Reclaimer<T> {
    /// Drop everything that has been retired; returns how many objects were freed.
    pub fn collect(&mut self) -> usize {
        let mut n = 0;
        while self.rx.pop().is_ok() {
            n += 1;
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stereo() -> PortFormat {
        PortFormat::Layout(ChannelLayout::Stereo)
    }
    fn p(name: &str, f: PortFormat) -> Vec<PortSpec> {
        vec![PortSpec::new(name, f)]
    }
    fn node(g: &mut GraphBuilder, kind: &str, lat: u32) -> NodeId {
        g.add_node(
            kind,
            p("in", stereo()),
            p("out", stereo()),
            LatencySamples(lat),
        )
        .unwrap()
    }
    fn link(g: &mut GraphBuilder, a: NodeId, b: NodeId) {
        g.connect(PortId::output(a, 0), PortId::input(b, 0))
            .unwrap();
    }
    fn cfg() -> ProcessConfig {
        ProcessConfig::new(48000, 512, 2)
    }

    #[test]
    fn a_serial_chain_is_ordered_and_its_latencies_add_up() {
        let mut g = GraphBuilder::new();
        let (a, b, c) = (
            node(&mut g, "src", 0),
            node(&mut g, "eq", 0),
            node(&mut g, "limiter", 72),
        );
        link(&mut g, a, b);
        link(&mut g, b, c);
        let s = g.snapshot(1).unwrap().compile(&cfg()).unwrap();
        assert_eq!(s.order, vec![a, b, c]);
        assert_eq!(s.total_latency, LatencySamples(72));
        assert_eq!(s.arrival[&c], LatencySamples(72));
        assert!(s.compensation.is_empty());
        assert!((s.total_latency.as_millis(48000) - 1.5).abs() < 1e-9);
    }

    #[test]
    fn parallel_branches_are_delay_compensated_to_line_up() {
        // src -> (dry: no latency) ----------\
        //     -> (wet: 128-frame processor) --> mix
        let mut g = GraphBuilder::new();
        let src = node(&mut g, "src", 0);
        let dry = node(&mut g, "gain", 0);
        let wet = node(&mut g, "reverb", 128);
        let mix = node(&mut g, "mix", 0);
        link(&mut g, src, dry);
        link(&mut g, src, wet);
        link(&mut g, dry, mix);
        link(&mut g, wet, mix);
        let snap = g.snapshot(1).unwrap();
        let s = snap.compile(&cfg()).unwrap();
        assert_eq!(s.arrival[&mix], LatencySamples(128));
        assert_eq!(s.compensation.len(), 1, "only the short branch needs delay");
        let d = s.compensation[0];
        assert_eq!(snap.edges[d.edge].from.node, dry);
        assert_eq!(d.frames, 128);
    }

    #[test]
    fn a_bypassed_node_adds_no_latency() {
        let mut g = GraphBuilder::new();
        let (a, b) = (node(&mut g, "src", 0), node(&mut g, "limiter", 72));
        link(&mut g, a, b);
        g.node_mut(b).unwrap().bypass = true;
        assert_eq!(
            g.snapshot(1)
                .unwrap()
                .compile(&cfg())
                .unwrap()
                .total_latency,
            LatencySamples(0)
        );
    }

    #[test]
    fn loops_are_refused_unless_closed_by_a_feedback_edge() {
        let mut g = GraphBuilder::new();
        let (a, b, c) = (
            node(&mut g, "src", 0),
            node(&mut g, "delay", 0),
            node(&mut g, "out", 0),
        );
        link(&mut g, a, b);
        link(&mut g, b, c);
        g.connect(PortId::output(c, 0), PortId::input(b, 0))
            .unwrap(); // closes b -> c -> b
        match g.snapshot(1) {
            Err(GraphError::Cycle(nodes)) => assert!(nodes.contains(&b) && nodes.contains(&c)),
            other => panic!("expected a cycle, got {other:?}"),
        }
        let mut g = GraphBuilder::new();
        let (a, b, c) = (
            node(&mut g, "src", 0),
            node(&mut g, "delay", 0),
            node(&mut g, "out", 0),
        );
        link(&mut g, a, b);
        link(&mut g, b, c);
        g.connect_feedback(PortId::output(c, 0), PortId::input(b, 0))
            .unwrap();
        let s = g.snapshot(1).unwrap().compile(&cfg()).unwrap();
        assert_eq!(
            s.order,
            vec![a, b, c],
            "the feedback edge does not constrain the order"
        );
    }

    #[test]
    fn connections_are_checked_for_direction_existence_layout_and_repeats() {
        let mut g = GraphBuilder::new();
        let a = node(&mut g, "a", 0);
        let b = node(&mut g, "b", 0);
        let five1 = g
            .add_node(
                "up",
                p("in", stereo()),
                p("out", PortFormat::Layout(ChannelLayout::Surround51)),
                LatencySamples(0),
            )
            .unwrap();
        let any = g
            .add_node("meter", p("in", PortFormat::Any), vec![], LatencySamples(0))
            .unwrap();
        let array = g
            .add_node(
                "array",
                p("in", stereo()),
                p("out", PortFormat::Channels(12)),
                LatencySamples(0),
            )
            .unwrap();
        assert_eq!(
            g.connect(PortId::input(a, 0), PortId::input(b, 0)),
            Err(GraphError::WrongDirection)
        );
        assert_eq!(
            g.connect(PortId::output(a, 0), PortId::output(b, 0)),
            Err(GraphError::WrongDirection)
        );
        assert!(matches!(
            g.connect(PortId::output(a, 3), PortId::input(b, 0)),
            Err(GraphError::UnknownPort(_))
        ));
        assert!(matches!(
            g.connect(PortId::output(NodeId(99), 0), PortId::input(b, 0)),
            Err(GraphError::UnknownNode(_))
        ));
        assert_eq!(
            g.connect(PortId::output(a, 0), PortId::input(a, 0)),
            Err(GraphError::SelfConnection(a))
        );
        assert!(
            matches!(
                g.connect(PortId::output(five1, 0), PortId::input(b, 0)),
                Err(GraphError::IncompatibleFormats { .. })
            ),
            "5.1 cannot feed a stereo input"
        );
        g.connect(PortId::output(five1, 0), PortId::input(any, 0))
            .unwrap();
        g.connect(PortId::output(array, 0), PortId::input(any, 0))
            .unwrap();
        g.connect(PortId::output(a, 0), PortId::input(b, 0))
            .unwrap();
        assert!(matches!(
            g.connect(PortId::output(a, 0), PortId::input(b, 0)),
            Err(GraphError::DuplicateEdge(..))
        ));
        assert!(!PortFormat::feeds(
            PortFormat::Channels(12),
            PortFormat::Channels(8)
        ));
        assert!(
            !PortFormat::feeds(
                PortFormat::Channels(2),
                PortFormat::Layout(ChannelLayout::Stereo)
            ),
            "a bare 2-channel bus is not silently stereo: it needs a conversion node"
        );
        assert!(PortFormat::feeds(
            PortFormat::Channels(2),
            PortFormat::Channels(2)
        ));
    }

    #[test]
    fn mute_and_solo_resolve_to_the_audible_set() {
        // src -> a -> mix -> out, src -> b -> mix
        let mut g = GraphBuilder::new();
        let src = node(&mut g, "src", 0);
        let a = node(&mut g, "a", 0);
        let b = node(&mut g, "b", 0);
        let mix = node(&mut g, "mix", 0);
        let out = node(&mut g, "out", 0);
        for (x, y) in [(src, a), (src, b), (a, mix), (b, mix), (mix, out)] {
            link(&mut g, x, y);
        }
        let all: BTreeSet<_> = [src, a, b, mix, out].into_iter().collect();
        assert_eq!(g.snapshot(1).unwrap().audible(), all);
        g.node_mut(b).unwrap().mute = true;
        assert_eq!(
            g.snapshot(1).unwrap().audible(),
            all.iter().copied().filter(|n| *n != b).collect()
        );
        g.node_mut(b).unwrap().mute = false;
        g.node_mut(a).unwrap().solo = true;
        let aud = g.snapshot(1).unwrap().audible();
        assert!(
            aud.contains(&a) && aud.contains(&src) && aud.contains(&mix) && aud.contains(&out),
            "the path through the soloed node stays"
        );
        assert!(!aud.contains(&b), "the sibling branch goes quiet");
        g.node_mut(b).unwrap().solo = true; // two solos: both branches stay
        assert_eq!(g.snapshot(1).unwrap().audible(), all);
        g.node_mut(a).unwrap().mute = true; // mute beats solo
        assert!(!g.snapshot(1).unwrap().audible().contains(&a));
    }

    #[test]
    fn a_diff_says_what_a_safe_swap_must_build_keep_and_retire() {
        let mut g = GraphBuilder::new();
        let (a, b, c) = (
            node(&mut g, "src", 0),
            node(&mut g, "eq", 0),
            node(&mut g, "out", 0),
        );
        link(&mut g, a, b);
        link(&mut g, b, c);
        let v1 = g.snapshot(1).unwrap();
        // identical graph: nothing to do
        let same = v1.diff(&g.snapshot(2).unwrap());
        assert_eq!(
            (
                same.keep.len(),
                same.add.len(),
                same.remove.len(),
                same.rewired
            ),
            (3, 0, 0, false)
        );
        assert!(!same.needs_new_processors());
        // insert a compressor between eq and out
        let comp = node(&mut g, "comp", 32);
        g.remove_node(c).unwrap();
        let out2 = g
            .add_node("out", p("in", stereo()), vec![], LatencySamples(0))
            .unwrap();
        link(&mut g, b, comp);
        link(&mut g, comp, out2);
        let plan = v1.diff(&g.snapshot(3).unwrap());
        assert_eq!(plan.keep, vec![a, b]);
        assert!(plan.add.contains(&comp) && plan.add.contains(&out2));
        assert_eq!(plan.remove, vec![c]);
        assert!(plan.rewired && plan.needs_new_processors());
    }

    #[test]
    fn automation_is_delivered_once_in_order_at_exact_frames_across_blocks() {
        let n = NodeId(1);
        let mut lane = AutomationLane::new();
        for (frame, v) in [(700u64, 3.0f32), (100, 1.0), (512, 2.0), (512, 2.5)] {
            assert!(lane.push(AutomationEvent {
                node: n,
                param: 0,
                frame,
                kind: AutomationKind::Set(v)
            }));
        }
        assert!(!lane.push(AutomationEvent {
            node: n,
            param: 0,
            frame: 1,
            kind: AutomationKind::Set(f32::NAN)
        }));
        let mut seen = Vec::new();
        for block in 0..3u64 {
            let (s, e) = (block * 512, block * 512 + 512);
            for ev in lane.due(s, e) {
                assert!(ev.frame >= s && ev.frame < e);
                seen.push((ev.frame, ev.kind));
            }
        }
        assert_eq!(
            seen.iter().map(|x| x.0).collect::<Vec<_>>(),
            vec![100, 512, 512, 700]
        );
        assert_eq!(
            seen[1].1,
            AutomationKind::Set(2.0),
            "events at one frame keep their insertion order"
        );
        assert!(lane.due(0, 1024).is_empty(), "each event is delivered once");
        lane.seek(500);
        assert_eq!(
            lane.due(500, 1000).len(),
            3,
            "after a seek the later events come again"
        );
        lane.seek(0);
        assert_eq!(lane.due(0, 10_000).len(), 4);
    }

    #[test]
    fn value_at_steps_and_ramps() {
        let n = NodeId(1);
        let ev = [
            AutomationEvent {
                node: n,
                param: 0,
                frame: 100,
                kind: AutomationKind::Set(1.0),
            },
            AutomationEvent {
                node: n,
                param: 0,
                frame: 200,
                kind: AutomationKind::RampTo {
                    value: 3.0,
                    frames: 100,
                },
            },
        ];
        assert_eq!(value_at(&ev, 0.5, 50), 0.5);
        assert_eq!(value_at(&ev, 0.5, 100), 1.0);
        assert!((value_at(&ev, 0.5, 250) - 2.0).abs() < 1e-6);
        assert_eq!(value_at(&ev, 0.5, 400), 3.0);
    }

    #[test]
    fn the_config_rejects_absurd_values() {
        assert!(ProcessConfig::new(48000, 512, 2).validate().is_ok());
        for bad in [
            ProcessConfig::new(100, 512, 2),
            ProcessConfig::new(48000, 0, 2),
            ProcessConfig::new(48000, 512, 0),
            ProcessConfig::new(48000, 512, 1000),
            ProcessConfig::new(9_000_000, 512, 2),
        ] {
            assert!(
                matches!(bad.validate(), Err(GraphError::BadConfig(_))),
                "{bad:?}"
            );
        }
        assert!(GraphBuilder::new()
            .snapshot(1)
            .unwrap()
            .compile(&ProcessConfig::new(1, 1, 1))
            .is_err());
        assert_eq!(
            (
                SampleFormat::I24.bits(),
                SampleFormat::F32.is_float(),
                SampleFormat::I32.is_float()
            ),
            (24, true, false)
        );
    }

    #[test]
    fn retired_objects_are_freed_by_the_control_thread_not_the_one_that_retired_them() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        struct Noisy(Arc<AtomicUsize>);
        impl Drop for Noisy {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let drops = Arc::new(AtomicUsize::new(0));
        let (mut tx, mut rc) = reclaimer::<Noisy>(2);
        assert!(tx.retire(Noisy(drops.clone())).is_ok());
        assert!(tx.retire(Noisy(drops.clone())).is_ok());
        assert_eq!(drops.load(Ordering::SeqCst), 0, "retiring frees nothing");
        let rejected = tx.retire(Noisy(drops.clone()));
        assert!(
            rejected.is_err(),
            "a full queue hands the object back instead of dropping it"
        );
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        assert_eq!(tx.full_count(), 1);
        assert_eq!(rc.collect(), 2);
        assert_eq!(drops.load(Ordering::SeqCst), 2);
        drop(rejected);
        assert_eq!(drops.load(Ordering::SeqCst), 3);
    }
}
