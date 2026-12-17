//! Getting a prepared graph onto the render thread, and getting the old one off it, without the render thread ever
//! waiting, allocating or freeing.
//!
//! # Ownership and reclamation protocol
//!
//! There are exactly two roles. **Control** threads (the UI, the compiler thread) build things; **the render thread**
//! runs them. Everything that crosses between them is a value of `Update`, owned by exactly one side at a time:
//!
//! ```text
//!  control                          render thread
//!  ───────                          ─────────────
//!  Executor::prepare  (allocates)
//!  ControlEnd::publish ──► SPSC ring ──► GraphRunner::poll   adopt at a block boundary,
//!                                                            crossfade 30 ms from the old graph
//!  ControlEnd::reclaim  ◄── SPSC ring ◄── retire             the old graph is *moved* into the return ring
//!  (drops it: frees memory)
//! ```
//!
//! * A `Box<Executor>` is one pointer. Publishing and adopting move that pointer; nothing is copied or allocated.
//! * Both rings are bounded single-producer single-consumer queues (`rtrb`): wait-free for the render thread. The
//!   producer end of the *publish* ring is behind a `Mutex`, but only control threads ever touch it. The render thread
//!   owns the consumer of one ring and the producer of the other, with no lock anywhere.
//! * The render thread **never drops** a retired object. It moves it into the return ring. If that ring is full the object
//!   waits in a single `pending` slot and is retried every block; while `pending` is occupied no further update is taken,
//!   and a graph is adopted only when the ring has room for what the swap retires. So the render thread can neither free
//!   nor lose an object, and a stalled control thread only delays updates, it cannot stall audio.
//! * Only control threads drop. `ControlEnd::reclaim` pops and drops; the compiler thread calls it every loop, so a
//!   retired graph is freed within milliseconds of the render thread finishing with it, on a thread that may block.
//! * Graphs are adopted one crossfade at a time: while one is fading out, the next waits in the ring, and if several are
//!   waiting the older ones are handed straight back unplayed and the newest is adopted. The output therefore never
//!   jumps between two half-faded graphs.
//! * A graph that fails to prepare is never published, so the running graph is untouched. A graph that does not match the
//!   running one's inputs and outputs is handed back unused and counted.
//! * Nothing else is shared: no `Arc<Mutex<Graph>>`, no reference counts on the render path, no hazard pointers, because
//!   there is one render thread and ownership moves rather than being shared.
//!
//! Processor state is *not* carried across a swap: the new graph starts cold and is crossfaded in. Mute, solo, parameter
//! values and automation plans change without a swap (`Update::Masks`, `Update::Param`, `Update::Plan`).

use crate::automation::AutomationPlan;
use crate::exec::{Executor, IoSignature, NodeMask, PrepareOptions, ProcessorFactory};
use crate::telemetry::EventSender;
use crate::{AutomationEvent, GraphError, GraphSnapshot, NodeId, ProcessConfig};
use rtrb::{Consumer, Producer, RingBuffer};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Length of the crossfade between the old graph and a newly adopted one.
pub const SWAP_CROSSFADE_MS: f64 = 30.0;
/// Most external inputs or outputs the runner supports.
pub const MAX_IO: usize = 8;

/// Everything that moves between the control side and the render thread.
pub enum Update {
    /// A prepared graph to adopt at the next block boundary.
    Graph(Box<Executor>),
    /// Replace the automation plan (`None` clears it).
    Plan(Option<Box<AutomationPlan>>),
    /// New mute and solo state, in node order.
    Masks(Box<[NodeMask]>),
    /// Set a parameter now.
    Param {
        node: NodeId,
        param: u16,
        value: f32,
    },
    /// Move the timeline.
    Seek(u64),
}

/// The control side of the hand-off.
pub struct ControlEnd {
    to_render: Mutex<Producer<Update>>,
    from_render: Mutex<Consumer<Update>>,
    published: AtomicU64,
    reclaimed: AtomicU64,
}

impl ControlEnd {
    /// Hand an update to the render thread. If the ring is full the update comes back and nothing is lost.
    pub fn publish(&self, u: Update) -> Result<(), Update> {
        let mut p = self.to_render.lock().expect("publish ring");
        match p.push(u) {
            Ok(()) => {
                self.published.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
            Err(rtrb::PushError::Full(u)) => Err(u),
        }
    }

    /// Drop everything the render thread has retired. Returns how many objects were freed. Call from a thread that may block.
    pub fn reclaim(&self) -> usize {
        let mut c = self.from_render.lock().expect("retire ring");
        let mut n = 0;
        while let Ok(u) = c.pop() {
            drop(u);
            n += 1;
        }
        self.reclaimed.fetch_add(n as u64, Ordering::Relaxed);
        n
    }

    pub fn published(&self) -> u64 {
        self.published.load(Ordering::Relaxed)
    }

    pub fn reclaimed(&self) -> u64 {
        self.reclaimed.load(Ordering::Relaxed)
    }
}

/// The render side of the hand-off. Owned by the render thread.
pub struct RenderEnd {
    from_control: Consumer<Update>,
    to_control: Producer<Update>,
}

/// Create the two ends. `updates` and `retired` are the ring sizes.
pub fn channel(updates: usize, retired: usize) -> (Arc<ControlEnd>, RenderEnd) {
    let (ptx, prx) = RingBuffer::new(updates.max(2));
    let (rtx, rrx) = RingBuffer::new(retired.max(4));
    (
        Arc::new(ControlEnd {
            to_render: Mutex::new(ptx),
            from_render: Mutex::new(rrx),
            published: AtomicU64::new(0),
            reclaimed: AtomicU64::new(0),
        }),
        RenderEnd {
            from_control: prx,
            to_control: rtx,
        },
    )
}

// ------------------------------------------------------------------------------------------ render side

struct Fade {
    old: Box<Executor>,
    left: usize,
    total: usize,
}

/// Runs the active graph on the render thread, adopting published updates at block boundaries.
pub struct GraphRunner {
    active: Box<Executor>,
    fading: Option<Fade>,
    end: RenderEnd,
    sig: IoSignature,
    config: ProcessConfig,
    fade_bufs: Vec<Vec<f32>>,
    pending: Option<Update>,
    /// A graph is waiting because the return ring has no room for what adopting it retires.
    stalled: bool,
    telem: Option<EventSender>,
    budget_per_frame_ns: f64,
}

impl GraphRunner {
    pub fn new(
        initial: Box<Executor>,
        end: RenderEnd,
        telem: Option<EventSender>,
    ) -> Result<Self, GraphError> {
        let sig = initial.io_signature().clone();
        if sig.inputs.len() > MAX_IO || sig.outputs.len() > MAX_IO {
            return Err(GraphError::Prepare(format!(
                "a runner supports at most {MAX_IO} inputs and outputs"
            )));
        }
        let config = *initial.config();
        let fade_bufs = sig
            .outputs
            .iter()
            .map(|&c| vec![0.0; config.max_block_frames * c])
            .collect();
        Ok(Self {
            active: initial,
            fading: None,
            end,
            sig,
            config,
            fade_bufs,
            pending: None,
            stalled: false,
            telem,
            budget_per_frame_ns: 1e9 / config.sample_rate as f64,
        })
    }

    pub fn io_signature(&self) -> IoSignature {
        self.sig.clone()
    }

    pub fn version(&self) -> u64 {
        self.active.version()
    }

    pub fn latency_frames(&self) -> u32 {
        self.active.latency().0
    }

    pub fn is_fading(&self) -> bool {
        self.fading.is_some()
    }

    pub fn position(&self) -> u64 {
        self.active.position()
    }

    pub fn peaks(&self) -> Arc<crate::exec::Peaks> {
        self.active.peaks()
    }

    /// Move `u` into the return ring, or park it in `pending` if the ring is full. Never drops.
    fn retire(&mut self, u: Update) {
        if let Err(rtrb::PushError::Full(u)) = self.end.to_control.push(u) {
            if let Some(t) = self.telem.as_mut() {
                t.retire_backlog(1);
            }
            self.pending = Some(u);
        }
    }

    fn flush_pending(&mut self) {
        if let Some(u) = self.pending.take() {
            self.retire(u);
        }
    }

    /// Take whatever control has published. Allocation-free and non-blocking.
    fn poll(&mut self) {
        self.flush_pending();
        while self.pending.is_none() {
            // a graph swap retires up to two objects; do not start one the return ring cannot take
            let wants_graph = matches!(self.end.from_control.peek(), Ok(Update::Graph(_)));
            if wants_graph && self.fading.is_some() {
                break; // finish the crossfade in progress; starting one on top of another would jump
            }
            if wants_graph && self.end.to_control.slots() < 2 {
                if !self.stalled {
                    self.stalled = true; // reported once per stall, not once per block
                    if let Some(t) = self.telem.as_mut() {
                        t.retire_backlog(self.end.to_control.buffer().capacity() as u32);
                    }
                }
                break;
            }
            self.stalled = false;
            let Ok(u) = self.end.from_control.pop() else {
                break;
            };
            match u {
                Update::Graph(mut g) => {
                    // several graphs queued: the older ones were superseded before they were heard, so hand them
                    // straight back and adopt the newest
                    while matches!(self.end.from_control.peek(), Ok(Update::Graph(_)))
                        && self.end.to_control.slots() >= 2
                    {
                        let Ok(Update::Graph(next)) = self.end.from_control.pop() else {
                            break;
                        };
                        self.retire(Update::Graph(std::mem::replace(&mut g, next)));
                    }
                    self.adopt(g)
                }
                Update::Plan(p) => {
                    if let Some(old) = self.active.set_plan(p) {
                        self.retire(Update::Plan(Some(old)));
                    }
                }
                Update::Masks(m) => {
                    self.active.set_masks(&m);
                    self.retire(Update::Masks(m));
                }
                Update::Param { node, param, value } => self.active.set_param(node, param, value),
                Update::Seek(f) => self.active.seek(f),
            }
        }
    }

    fn adopt(&mut self, mut g: Box<Executor>) {
        let started = Instant::now();
        let version = g.version();
        if g.io_signature() != &self.sig || g.config() != &self.config {
            if let Some(t) = self.telem.as_mut() {
                t.swap_rejected(version);
            }
            self.retire(Update::Graph(g));
            return;
        }
        g.seek(self.active.position());
        let old = std::mem::replace(&mut self.active, g);
        if let Some(prev) = self.fading.take() {
            self.retire(Update::Graph(prev.old));
        }
        let total = ((SWAP_CROSSFADE_MS * 0.001 * self.config.sample_rate as f64) as usize).max(1);
        self.fading = Some(Fade {
            old,
            left: total,
            total,
        });
        let took = started.elapsed().as_nanos().min(u32::MAX as u128) as u32;
        let latency = self.active.latency().0;
        if let Some(t) = self.telem.as_mut() {
            t.graph_swapped(version, took, latency);
        }
    }

    /// Process `frames` frames. `inputs` and `outputs` are the graph's external inputs and outputs, interleaved, in
    /// node-id order. Real-time safe.
    pub fn process(&mut self, inputs: &[&[f32]], outputs: &mut [&mut [f32]], frames: usize) {
        let timer = self.telem.as_ref().map(|t| t.block_start());
        self.poll();
        let max = self.config.max_block_frames;
        let mut at = 0;
        while at < frames {
            let len = (frames - at).min(max);
            let mut in_s: [&[f32]; MAX_IO] = [&[]; MAX_IO];
            for (k, b) in inputs.iter().enumerate().take(MAX_IO) {
                let ch = self.sig.inputs.get(k).copied().unwrap_or(1);
                in_s[k] = b.get(at * ch..(at + len) * ch).unwrap_or(&[]);
            }
            let ins = &in_s[..inputs.len().min(MAX_IO)];
            let mut out_s: [&mut [f32]; MAX_IO] = [
                &mut [],
                &mut [],
                &mut [],
                &mut [],
                &mut [],
                &mut [],
                &mut [],
                &mut [],
            ];
            let nout = outputs.len().min(MAX_IO);
            for (k, b) in outputs.iter_mut().enumerate().take(MAX_IO) {
                let ch = self.sig.outputs.get(k).copied().unwrap_or(1);
                let end = ((at + len) * ch).min(b.len());
                out_s[k] = &mut b[(at * ch).min(end)..end];
            }
            self.active.process(ins, &mut out_s[..nout], len);

            if let Some(f) = &mut self.fading {
                let mut fb: [&mut [f32]; MAX_IO] = [
                    &mut [],
                    &mut [],
                    &mut [],
                    &mut [],
                    &mut [],
                    &mut [],
                    &mut [],
                    &mut [],
                ];
                for (k, b) in self.fade_bufs.iter_mut().enumerate() {
                    let n = len * self.sig.outputs[k];
                    fb[k] = &mut b[..n];
                }
                f.old.process(ins, &mut fb[..self.sig.outputs.len()], len);
                for k in 0..nout.min(self.sig.outputs.len()) {
                    let ch = self.sig.outputs[k];
                    for fr in 0..len {
                        let remaining = f.left.saturating_sub(fr);
                        // Linear (constant-gain) rather than equal-power: the old and new graph almost always carry the
                        // same source, and correlated signals sum to a constant under a linear fade but bump by 3 dB under
                        // an equal-power one.
                        let wn = 1.0 - remaining as f32 / f.total as f32;
                        let wo = 1.0 - wn;
                        for c in 0..ch {
                            let i = fr * ch + c;
                            if i < out_s[k].len() {
                                out_s[k][i] = out_s[k][i] * wn + fb[k][i] * wo;
                            }
                        }
                    }
                }
                if f.left <= len {
                    if let Some(done) = self.fading.take() {
                        self.retire(Update::Graph(done.old));
                    }
                } else {
                    f.left -= len;
                }
            }
            at += len;
        }
        if let (Some(t), Some(start)) = (self.telem.as_mut(), timer) {
            t.block_end(start, (self.budget_per_frame_ns * frames as f64) as u64);
        }
    }

    /// One input, one output.
    pub fn process_one(&mut self, input: &[f32], output: &mut [f32]) {
        let ic = self.sig.inputs.first().copied().unwrap_or(1).max(1);
        let frames = input.len() / ic;
        self.process(&[input], &mut [output], frames);
    }
}

// ------------------------------------------------------------------------------------------ control side: the compiler

/// What to compile.
pub struct CompileRequest {
    pub snapshot: GraphSnapshot,
    pub config: ProcessConfig,
    pub options: PrepareOptions,
    /// Automation to compile against the new graph and carry with it. Validated and clamped like any plan.
    pub automation: Vec<AutomationEvent>,
}

/// What became of one request.
#[derive(Clone, Debug)]
pub struct CompileOutcome {
    pub version: u64,
    /// `Ok` once the graph is in the publish ring; the error says why not.
    pub result: Result<(), String>,
    pub took: Duration,
}

/// Compile a request into a runnable graph on the calling thread. This is what the compiler thread runs; offline
/// callers (export) use it directly.
pub fn compile_now(
    req: &CompileRequest,
    factory: &dyn ProcessorFactory,
) -> Result<Executor, GraphError> {
    let mut exec = Executor::prepare(&req.snapshot, &req.config, factory, req.options)?;
    if !req.automation.is_empty() {
        let plan = AutomationPlan::compile(&req.automation, &exec.catalog())
            .map_err(GraphError::Prepare)?;
        exec.set_plan(Some(Box::new(plan)));
    }
    exec.warm_up();
    Ok(exec)
}

enum Msg {
    Compile(Box<CompileRequest>),
    Stop,
}

struct CompilerShared {
    submitted: AtomicU64,
    resolved: AtomicU64,
    last_error: Mutex<Option<String>>,
}

/// The compiler thread. Requests go in, graphs come out through the `ControlEnd`; the render thread is never involved.
pub struct GraphCompiler {
    tx: Sender<Msg>,
    shared: Arc<CompilerShared>,
    outcomes: Receiver<CompileOutcome>,
    control: Arc<ControlEnd>,
    worker: Option<JoinHandle<()>>,
}

impl GraphCompiler {
    /// `expected` is the running graph's `IoSignature`; a graph that differs is refused before it is published.
    pub fn start(
        control: Arc<ControlEnd>,
        factory: Arc<dyn ProcessorFactory>,
        expected: Option<IoSignature>,
        telem: Option<EventSender>,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<Msg>();
        let (otx, outcomes) = mpsc::channel();
        let shared = Arc::new(CompilerShared {
            submitted: AtomicU64::new(0),
            resolved: AtomicU64::new(0),
            last_error: Mutex::new(None),
        });
        let (sh, ctl) = (shared.clone(), control.clone());
        let worker = std::thread::Builder::new()
            .name("graph-compiler".into())
            .spawn(move || compiler_loop(rx, otx, sh, ctl, factory, expected, telem))
            .expect("spawn graph compiler");
        Self {
            tx,
            shared,
            outcomes,
            control,
            worker: Some(worker),
        }
    }

    /// Queue a request. Returns immediately. If a newer request arrives before this one starts, this one is skipped.
    pub fn submit(&self, req: CompileRequest) {
        self.shared.submitted.fetch_add(1, Ordering::AcqRel);
        if self.tx.send(Msg::Compile(Box::new(req))).is_err() {
            self.shared.resolved.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Next finished outcome, if any.
    pub fn try_outcome(&self) -> Option<CompileOutcome> {
        self.outcomes.try_recv().ok()
    }

    pub fn last_error(&self) -> Option<String> {
        self.shared
            .last_error
            .lock()
            .expect("compiler error slot")
            .clone()
    }

    /// Wait until every submitted request has been compiled, skipped or has failed.
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        while self.shared.resolved.load(Ordering::Acquire)
            < self.shared.submitted.load(Ordering::Acquire)
        {
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    pub fn control(&self) -> &Arc<ControlEnd> {
        &self.control
    }
}

impl Drop for GraphCompiler {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

fn compiler_loop(
    rx: Receiver<Msg>,
    otx: Sender<CompileOutcome>,
    shared: Arc<CompilerShared>,
    control: Arc<ControlEnd>,
    factory: Arc<dyn ProcessorFactory>,
    expected: Option<IoSignature>,
    mut telem: Option<EventSender>,
) {
    loop {
        control.reclaim();
        let first = match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(Msg::Compile(r)) => r,
            Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => continue,
        };
        // latest wins: a burst of edits compiles once, for the last one
        let mut req = first;
        let mut stop = false;
        loop {
            match rx.try_recv() {
                Ok(Msg::Compile(next)) => {
                    if let Some(t) = telem.as_mut() {
                        t.compile_superseded(req.snapshot.version);
                    }
                    shared.resolved.fetch_add(1, Ordering::AcqRel);
                    req = next;
                }
                Ok(Msg::Stop) => {
                    stop = true;
                    break;
                }
                Err(_) => break,
            }
        }
        if stop {
            shared.resolved.fetch_add(1, Ordering::AcqRel);
            break;
        }
        let started = Instant::now();
        let version = req.snapshot.version;
        let nodes = req.snapshot.nodes.len() as u32;
        // a panic in a processor factory must not take the compiler, or the running graph, down with it
        let built = catch_unwind(AssertUnwindSafe(|| compile_now(&req, factory.as_ref())))
            .unwrap_or_else(|_| {
                Err(GraphError::Prepare(
                    "a processor panicked while the graph was being built".into(),
                ))
            });
        let result: Result<(), String> = match built {
            Ok(exec) => {
                if expected.as_ref().is_some_and(|s| s != exec.io_signature()) {
                    Err(
                        "the new graph has different inputs or outputs from the running one"
                            .to_string(),
                    )
                } else {
                    publish_with_retry(&control, Update::Graph(Box::new(exec)))
                }
            }
            Err(e) => Err(e.to_string()),
        };
        let took = started.elapsed();
        if let Some(t) = telem.as_mut() {
            match &result {
                Ok(()) => t.graph_compiled(
                    version,
                    took.as_micros().min(u32::MAX as u128) as u32,
                    nodes,
                ),
                Err(_) => t.compile_failed(version),
            }
        }
        match &result {
            Ok(()) => *shared.last_error.lock().expect("compiler error slot") = None,
            Err(e) => *shared.last_error.lock().expect("compiler error slot") = Some(e.clone()),
        }
        let _ = otx.send(CompileOutcome {
            version,
            result,
            took,
        });
        shared.resolved.fetch_add(1, Ordering::AcqRel);
        control.reclaim();
    }
    control.reclaim();
}

fn publish_with_retry(control: &ControlEnd, mut u: Update) -> Result<(), String> {
    for _ in 0..400 {
        match control.publish(u) {
            Ok(()) => return Ok(()),
            Err(back) => {
                u = back;
                control.reclaim();
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
    Err("the render thread is not taking graph updates".to_string())
}
