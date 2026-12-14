//! Real-time side of the engine: the render core and the transport state shared with the
//! decoder worker and controller.
//!
//! Seek protocol (lock-free, no flushing from the consumer side needed):
//! 1. The controller stores the seek target and bumps `target_epoch`.
//! 2. The decoder notices, seeks, and publishes `ack_boundary` = total samples it had pushed so
//!    far, then `ack_epoch`.
//! 3. The render core discards samples until it has popped exactly `ack_boundary` samples (all
//!    stale audio) and then adopts the new epoch and position.

use audio_graph::{Chain, Graph, GraphParams, Mode};
use rtrb::{Consumer, Producer};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

pub const STOPPED: u8 = 0;
pub const PAUSED: u8 = 1;
pub const PLAYING: u8 = 2;

pub(crate) struct Shared {
    pub target_epoch: AtomicU64,
    pub seek_bits: AtomicU64,
    pub ack_epoch: AtomicU64,
    pub ack_boundary: AtomicU64,
    pub ack_start_frame: AtomicU64,
    pub eof: AtomicBool,
    pub shutdown: AtomicBool,
    pub state: AtomicU8,
    pub finished: AtomicBool,
    pub position_frames: AtomicU64,
    pub underruns: AtomicU32,
    pub buffered_samples: AtomicU64,
    pub volume_bits: AtomicU32,
    pub error: Mutex<Option<String>>,
}

impl Shared {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            target_epoch: AtomicU64::new(0),
            seek_bits: AtomicU64::new(0f64.to_bits()),
            ack_epoch: AtomicU64::new(0),
            ack_boundary: AtomicU64::new(0),
            ack_start_frame: AtomicU64::new(0),
            eof: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
            state: AtomicU8::new(PAUSED),
            finished: AtomicBool::new(false),
            position_frames: AtomicU64::new(0),
            underruns: AtomicU32::new(0),
            buffered_samples: AtomicU64::new(0),
            volume_bits: AtomicU32::new(1.0f32.to_bits()),
            error: Mutex::new(None),
        })
    }

    pub fn request_seek(&self, secs: f64) {
        self.seek_bits.store(secs.max(0.0).to_bits(), Ordering::Release);
        self.finished.store(false, Ordering::Release);
        self.target_epoch.fetch_add(1, Ordering::AcqRel);
    }

    pub fn set_error(&self, msg: String) {
        if let Ok(mut e) = self.error.lock() {
            *e = Some(msg);
        }
    }
}

/// Commands from the controller. Chains are built off-thread and moved by value (no boxing, so
/// nothing is allocated or freed on the render thread); the old chain returns via the garbage queue.
pub(crate) enum Cmd {
    SetParams(GraphParams),
    UpdateMode(Mode),
    Install(Chain),
}

pub(crate) struct RenderCore {
    shared: Arc<Shared>,
    cons: Consumer<f32>,
    cmds: Consumer<Cmd>,
    garbage: Producer<Chain>,
    graph: Graph,
    in_ch: usize,
    out_ch: usize,
    max_block: usize,
    prefill_samples: usize,
    scratch_in: Vec<f32>,
    epoch: u64,
    popped: u64,
    consumed_frames: u64,
    start_frame: u64,
    waiting_prefill: bool,
    play_gain: f32,
    gain_step: f32,
    volume: f32,
}

impl RenderCore {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        shared: Arc<Shared>,
        cons: Consumer<f32>,
        cmds: Consumer<Cmd>,
        garbage: Producer<Chain>,
        graph: Graph,
        in_ch: usize,
        sample_rate: u32,
        max_block: usize,
        prefill_ms: u32,
    ) -> Self {
        let out_ch = graph.out_channels();
        Self {
            shared,
            cons,
            cmds,
            garbage,
            graph,
            in_ch,
            out_ch,
            max_block,
            prefill_samples: (sample_rate as usize * prefill_ms as usize / 1000) * in_ch,
            scratch_in: vec![0.0; max_block * in_ch],
            epoch: 0,
            popped: 0,
            consumed_frames: 0,
            start_frame: 0,
            waiting_prefill: true,
            play_gain: 0.0,
            gain_step: 1.0 / (0.01 * sample_rate as f32),
            volume: 1.0,
        }
    }

    fn drain_commands(&mut self) {
        while let Ok(cmd) = self.cmds.pop() {
            match cmd {
                Cmd::SetParams(p) => self.graph.set_params(&p),
                Cmd::UpdateMode(m) => {
                    self.graph.update_mode_params(m);
                }
                Cmd::Install(chain) => {
                    // Install returns a chain that was still fading; hand it back for dropping.
                    if let Ok(Some(spill)) = self.graph.install_chain(chain) {
                        let _ = self.garbage.push(spill);
                    }
                }
            }
        }
        if self.garbage.slots() > 0 {
            if let Some(old) = self.graph.take_retired() {
                let _ = self.garbage.push(old);
            }
        }
    }

    fn adopt_epoch(&mut self, target: u64) {
        let sh = &self.shared;
        let acked = sh.ack_epoch.load(Ordering::Acquire) == target;
        let boundary = if acked { sh.ack_boundary.load(Ordering::Acquire) } else { u64::MAX };
        // Discard stale samples, bounded to one scratch-buffer per call.
        let want = (boundary.saturating_sub(self.popped)).min(self.scratch_in.len() as u64) as usize;
        if want > 0 {
            let (got, _) = self.cons.pop_partial_slice(&mut self.scratch_in[..want]);
            self.popped += got.len() as u64;
        }
        if acked && self.popped >= boundary {
            self.epoch = target;
            self.start_frame = sh.ack_start_frame.load(Ordering::Acquire);
            self.consumed_frames = 0;
            self.waiting_prefill = true;
            self.play_gain = 0.0;
            self.graph.reset();
            sh.position_frames.store(self.start_frame, Ordering::Relaxed);
        }
    }

    /// Fill `out` (interleaved, `out_channels`) with the next audio. Real-time safe.
    pub fn render(&mut self, out: &mut [f32]) {
        self.drain_commands();
        let oc = self.out_ch;
        for chunk in out.chunks_mut(self.max_block * oc) {
            self.render_chunk(chunk);
        }
        self.shared.buffered_samples.store(self.cons.slots() as u64, Ordering::Relaxed);
    }

    fn render_chunk(&mut self, out: &mut [f32]) {
        let (ic, oc) = (self.in_ch, self.out_ch);
        let frames = out.len() / oc;
        let target = self.shared.target_epoch.load(Ordering::Acquire);
        if self.epoch != target {
            self.adopt_epoch(target);
            out.fill(0.0);
            return;
        }

        let playing = self.shared.state.load(Ordering::Relaxed) == PLAYING;
        let eof = self.shared.eof.load(Ordering::Acquire);
        if self.waiting_prefill && (self.cons.slots() >= self.prefill_samples || eof) {
            self.waiting_prefill = false;
        }
        let active = playing && !self.waiting_prefill;
        if !active && self.play_gain <= 0.0 {
            out.fill(0.0);
            return;
        }

        let need = frames * ic;
        let (got, _) = self.cons.pop_partial_slice(&mut self.scratch_in[..need]);
        let got_samples = (got.len() / ic) * ic;
        self.popped += got.len() as u64;
        if got_samples < need {
            self.scratch_in[got_samples..need].fill(0.0);
            // A partial frame cannot occur (the decoder pushes whole frames); any shortfall that
            // is not end-of-stream is an underrun.
            if !eof && active {
                self.shared.underruns.fetch_add(1, Ordering::Relaxed);
            }
        }
        let got_frames = got_samples / ic;

        self.graph.process(&self.scratch_in[..need], out);

        // Transport gain (play/pause fade) and user volume.
        let vol = f32::from_bits(self.shared.volume_bits.load(Ordering::Relaxed));
        for frame in out.chunks_exact_mut(oc) {
            self.volume += (vol - self.volume) * 0.002;
            self.play_gain = if active { (self.play_gain + self.gain_step).min(1.0) } else { (self.play_gain - self.gain_step).max(0.0) };
            let g = self.play_gain * self.volume;
            for s in frame {
                *s *= g;
            }
        }

        self.consumed_frames += got_frames as u64;
        self.shared.position_frames.store(self.start_frame + self.consumed_frames, Ordering::Relaxed);

        if eof && self.cons.slots() == 0 && got_frames < frames && playing {
            self.shared.finished.store(true, Ordering::Release);
            self.shared.state.store(STOPPED, Ordering::Release);
        }
    }
}
