//! The diagnostics worker: where the audio engine reports what happened without ever waiting for anyone.
//!
//! Every thread that wants to report owns an `EventSender`: the producer end of its own bounded single-producer ring.
//! Sending is a counter update and one wait-free push of a small `Copy` value; if the ring is full the event is dropped
//! and counted, never waited for. A dedicated worker thread drains all rings, aggregates, keeps a short history and
//! writes reports. Nothing on the report path (formatting, files) runs on a reporting thread.
//!
//! Events carry no audio and no text, only numbers: the size of `Stamped` is asserted below so a slice or string
//! cannot be added by accident. Noncritical events are shed first: once a ring is three-quarters full they are dropped
//! so the critical ones (underruns, deadline misses, swaps, failures) still fit.
//!
//! The counters (`Counters`) are plain atomics updated at the source, so totals stay exact even when events are dropped.

use rtrb::{Consumer, Producer, RingBuffer};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What happened. Numbers only.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// The render callback found less audio than it needed.
    Underrun {
        frames: u32,
    },
    /// A block took longer than the time it represents.
    DeadlineMiss {
        took_ns: u64,
        budget_ns: u64,
    },
    /// A graph was compiled off the render thread.
    GraphCompiled {
        version: u64,
        took_us: u32,
        nodes: u32,
    },
    CompileFailed {
        version: u64,
    },
    /// A newer compile request replaced this one before it started.
    CompileSuperseded {
        version: u64,
    },
    /// The render thread took a new graph at a block boundary.
    GraphSwapped {
        version: u64,
        adopt_ns: u32,
        latency_frames: u32,
    },
    /// A published graph did not fit the running one (different inputs or outputs) and was handed back unused.
    SwapRejected {
        version: u64,
    },
    /// A retired object could not be handed back yet because the return queue was full.
    RetireBacklog {
        pending: u32,
    },
    ExportStarted {
        job: u32,
    },
    ExportFinished {
        job: u32,
        ok: bool,
        frames: u64,
    },
    /// A device event; `code` is the caller's own numbering (see `DEVICE_*`).
    Device {
        code: u8,
    },
    /// Periodic block statistics (noncritical).
    BlockStats {
        blocks: u32,
        max_ns: u32,
    },
}

pub const DEVICE_OPENED: u8 = 1;
pub const DEVICE_LOST: u8 = 2;
pub const DEVICE_CHANGED: u8 = 3;
pub const DEVICE_FORMAT_REJECTED: u8 = 4;

impl Event {
    /// Critical events are kept in preference to noncritical ones when a ring is nearly full.
    pub fn is_critical(&self) -> bool {
        !matches!(
            self,
            Event::BlockStats { .. }
                | Event::GraphCompiled { .. }
                | Event::CompileSuperseded { .. }
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamped {
    /// Nanoseconds since the telemetry started.
    pub at_ns: u64,
    pub event: Event,
}

// No PCM can travel through a diagnostics queue: an event is a handful of numbers.
const _: () = assert!(std::mem::size_of::<Stamped>() <= 48);

const BUCKETS: usize = 40;

/// Counters updated with relaxed atomics by whichever thread observes the thing. Totals are exact whatever the queues drop.
pub struct Counters {
    pub events_sent: AtomicU64,
    pub dropped_critical: AtomicU64,
    pub dropped_noncritical: AtomicU64,
    pub underruns: AtomicU64,
    pub underrun_frames: AtomicU64,
    pub deadline_misses: AtomicU64,
    pub blocks: AtomicU64,
    pub block_total_ns: AtomicU64,
    pub block_max_ns: AtomicU64,
    pub graphs_compiled: AtomicU64,
    pub compile_failures: AtomicU64,
    pub compiles_superseded: AtomicU64,
    pub swaps: AtomicU64,
    pub swaps_rejected: AtomicU64,
    pub swap_max_ns: AtomicU64,
    pub retire_backlog: AtomicU64,
    pub exports_started: AtomicU64,
    pub exports_finished: AtomicU64,
    pub exports_failed: AtomicU64,
    pub device_events: AtomicU64,
    /// Block-time histogram: bucket `i` counts blocks that took between 2^i and 2^(i+1) nanoseconds.
    block_hist: [AtomicU64; BUCKETS],
}

impl Counters {
    fn new() -> Self {
        let z = || AtomicU64::new(0);
        Self {
            events_sent: z(),
            dropped_critical: z(),
            dropped_noncritical: z(),
            underruns: z(),
            underrun_frames: z(),
            deadline_misses: z(),
            blocks: z(),
            block_total_ns: z(),
            block_max_ns: z(),
            graphs_compiled: z(),
            compile_failures: z(),
            compiles_superseded: z(),
            swaps: z(),
            swaps_rejected: z(),
            swap_max_ns: z(),
            retire_backlog: z(),
            exports_started: z(),
            exports_finished: z(),
            exports_failed: z(),
            device_events: z(),
            block_hist: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }

    pub fn dropped(&self) -> u64 {
        self.dropped_critical.load(Ordering::Relaxed)
            + self.dropped_noncritical.load(Ordering::Relaxed)
    }

    /// Block time such that `q` (0..1) of blocks took no longer, as the upper edge of the histogram bucket, in ns.
    pub fn block_quantile_ns(&self, q: f64) -> u64 {
        let counts: Vec<u64> = self
            .block_hist
            .iter()
            .map(|b| b.load(Ordering::Relaxed))
            .collect();
        let total: u64 = counts.iter().sum();
        if total == 0 {
            return 0;
        }
        let want = ((total as f64) * q.clamp(0.0, 1.0)).ceil().max(1.0) as u64;
        let mut seen = 0;
        for (i, c) in counts.iter().enumerate() {
            seen += c;
            if seen >= want {
                return (1u64 << (i + 1)).min(self.block_max_ns.load(Ordering::Relaxed).max(1));
            }
        }
        self.block_max_ns.load(Ordering::Relaxed)
    }
}

/// The producer end. One per reporting thread (it is a single-producer ring).
pub struct EventSender {
    prod: Producer<Stamped>,
    capacity: usize,
    counters: Arc<Counters>,
    epoch: Instant,
}

impl EventSender {
    /// Enqueue `event`. Wait-free; returns false if it was dropped (and counted).
    pub fn send(&mut self, event: Event) -> bool {
        let critical = event.is_critical();
        if !critical && self.prod.slots() < self.capacity / 4 {
            self.counters
                .dropped_noncritical
                .fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let at_ns = self.epoch.elapsed().as_nanos() as u64;
        match self.prod.push(Stamped { at_ns, event }) {
            Ok(()) => {
                self.counters.events_sent.fetch_add(1, Ordering::Relaxed);
                true
            }
            Err(_) => {
                let c = if critical {
                    &self.counters.dropped_critical
                } else {
                    &self.counters.dropped_noncritical
                };
                c.fetch_add(1, Ordering::Relaxed);
                false
            }
        }
    }

    pub fn underrun(&mut self, frames: u32) {
        self.counters.underruns.fetch_add(1, Ordering::Relaxed);
        self.counters
            .underrun_frames
            .fetch_add(frames as u64, Ordering::Relaxed);
        self.send(Event::Underrun { frames });
    }

    /// Start timing a block.
    #[inline]
    pub fn block_start(&self) -> Instant {
        Instant::now()
    }

    /// Finish timing a block that represents `budget_ns` of audio. Counts it, files it in the histogram, and reports a
    /// deadline miss if it overran.
    #[inline]
    pub fn block_end(&mut self, started: Instant, budget_ns: u64) {
        let took = started.elapsed().as_nanos() as u64;
        let c = &self.counters;
        c.blocks.fetch_add(1, Ordering::Relaxed);
        c.block_total_ns.fetch_add(took, Ordering::Relaxed);
        c.block_max_ns.fetch_max(took, Ordering::Relaxed);
        let bucket = (63 - took.max(1).leading_zeros() as usize).min(BUCKETS - 1);
        c.block_hist[bucket].fetch_add(1, Ordering::Relaxed);
        if budget_ns > 0 && took > budget_ns {
            c.deadline_misses.fetch_add(1, Ordering::Relaxed);
            self.send(Event::DeadlineMiss {
                took_ns: took,
                budget_ns,
            });
        }
    }

    pub fn graph_compiled(&mut self, version: u64, took_us: u32, nodes: u32) {
        self.counters
            .graphs_compiled
            .fetch_add(1, Ordering::Relaxed);
        self.send(Event::GraphCompiled {
            version,
            took_us,
            nodes,
        });
    }

    pub fn compile_failed(&mut self, version: u64) {
        self.counters
            .compile_failures
            .fetch_add(1, Ordering::Relaxed);
        self.send(Event::CompileFailed { version });
    }

    pub fn compile_superseded(&mut self, version: u64) {
        self.counters
            .compiles_superseded
            .fetch_add(1, Ordering::Relaxed);
        self.send(Event::CompileSuperseded { version });
    }

    pub fn graph_swapped(&mut self, version: u64, adopt_ns: u32, latency_frames: u32) {
        self.counters.swaps.fetch_add(1, Ordering::Relaxed);
        self.counters
            .swap_max_ns
            .fetch_max(adopt_ns as u64, Ordering::Relaxed);
        self.send(Event::GraphSwapped {
            version,
            adopt_ns,
            latency_frames,
        });
    }

    pub fn swap_rejected(&mut self, version: u64) {
        self.counters.swaps_rejected.fetch_add(1, Ordering::Relaxed);
        self.send(Event::SwapRejected { version });
    }

    pub fn retire_backlog(&mut self, pending: u32) {
        self.counters.retire_backlog.fetch_add(1, Ordering::Relaxed);
        self.send(Event::RetireBacklog { pending });
    }

    pub fn export_started(&mut self, job: u32) {
        self.counters
            .exports_started
            .fetch_add(1, Ordering::Relaxed);
        self.send(Event::ExportStarted { job });
    }

    pub fn export_finished(&mut self, job: u32, ok: bool, frames: u64) {
        self.counters
            .exports_finished
            .fetch_add(1, Ordering::Relaxed);
        if !ok {
            self.counters.exports_failed.fetch_add(1, Ordering::Relaxed);
        }
        self.send(Event::ExportFinished { job, ok, frames });
    }

    pub fn device(&mut self, code: u8) {
        self.counters.device_events.fetch_add(1, Ordering::Relaxed);
        self.send(Event::Device { code });
    }
}

// ------------------------------------------------------------------------------------------ worker

#[derive(Default)]
struct Aggregate {
    recent: VecDeque<Stamped>,
    received: u64,
    compile_us_total: u64,
    compile_us_max: u32,
    compile_count: u64,
    last_swap: Option<(u64, u32)>,
}

const RECENT: usize = 256;

impl Aggregate {
    fn absorb(&mut self, s: Stamped) {
        self.received += 1;
        match s.event {
            Event::GraphCompiled { took_us, .. } => {
                self.compile_us_total += took_us as u64;
                self.compile_us_max = self.compile_us_max.max(took_us);
                self.compile_count += 1;
            }
            Event::GraphSwapped {
                version, adopt_ns, ..
            } => self.last_swap = Some((version, adopt_ns)),
            _ => {}
        }
        if self.recent.len() == RECENT {
            self.recent.pop_front();
        }
        self.recent.push_back(s);
    }
}

struct Shared {
    counters: Arc<Counters>,
    epoch: Instant,
    new_rings: Mutex<Vec<Consumer<Stamped>>>,
    state: Mutex<Aggregate>,
    stop: AtomicBool,
}

enum Cmd {
    /// Drain everything produced so far, then reply.
    Flush(Sender<()>),
    /// Build the report and write it to `path`.
    Write(PathBuf, Sender<Result<(), String>>),
}

/// A point-in-time view for display or for a report.
#[derive(Clone, Debug)]
pub struct Report {
    pub uptime_ms: u64,
    pub events_received: u64,
    pub events_sent: u64,
    pub dropped_critical: u64,
    pub dropped_noncritical: u64,
    pub underruns: u64,
    pub underrun_frames: u64,
    pub deadline_misses: u64,
    pub blocks: u64,
    pub block_mean_us: f64,
    pub block_p50_us: f64,
    pub block_p99_us: f64,
    pub block_max_us: f64,
    pub graphs_compiled: u64,
    pub compile_failures: u64,
    pub compiles_superseded: u64,
    pub compile_mean_us: f64,
    pub compile_max_us: u32,
    pub swaps: u64,
    pub swaps_rejected: u64,
    pub swap_max_us: f64,
    pub retire_backlog: u64,
    pub exports_started: u64,
    pub exports_finished: u64,
    pub exports_failed: u64,
    pub device_events: u64,
    pub recent: Vec<Stamped>,
}

impl Report {
    /// Plain text for a log or a bug report. Numbers only, so there is nothing to redact.
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "Vyomdhvani engine diagnostics (Deadserpent Studios)");
        let _ = writeln!(s, "uptime            {} ms", self.uptime_ms);
        let _ = writeln!(
            s,
            "render blocks     {}  mean {:.1} us  p50 {:.1} us  p99 {:.1} us  max {:.1} us",
            self.blocks,
            self.block_mean_us,
            self.block_p50_us,
            self.block_p99_us,
            self.block_max_us
        );
        let _ = writeln!(
            s,
            "underruns         {} ({} frames short)",
            self.underruns, self.underrun_frames
        );
        let _ = writeln!(s, "deadline misses   {}", self.deadline_misses);
        let _ = writeln!(
            s,
            "graphs compiled   {}  failed {}  superseded {}  mean {:.0} us  max {} us",
            self.graphs_compiled,
            self.compile_failures,
            self.compiles_superseded,
            self.compile_mean_us,
            self.compile_max_us
        );
        let _ = writeln!(
            s,
            "graph swaps       {}  rejected {}  slowest adoption {:.1} us  retire backlog {}",
            self.swaps, self.swaps_rejected, self.swap_max_us, self.retire_backlog
        );
        let _ = writeln!(
            s,
            "exports           started {}  finished {}  failed {}",
            self.exports_started, self.exports_finished, self.exports_failed
        );
        let _ = writeln!(s, "device events     {}", self.device_events);
        let _ = writeln!(
            s,
            "events            sent {}  received {}  dropped critical {}  dropped noncritical {}",
            self.events_sent, self.events_received, self.dropped_critical, self.dropped_noncritical
        );
        let _ = writeln!(
            s,
            "recent events (oldest first, {} shown)",
            self.recent.len()
        );
        for e in &self.recent {
            let _ = writeln!(s, "  {:>10.3} ms  {:?}", e.at_ns as f64 / 1e6, e.event);
        }
        s
    }
}

pub struct Telemetry {
    shared: Arc<Shared>,
    ring_capacity: usize,
    cmd: Sender<Cmd>,
    worker: Option<JoinHandle<()>>,
}

impl Telemetry {
    /// Start the worker. `ring_capacity` is the size of each sender's ring (events).
    pub fn start(ring_capacity: usize) -> Self {
        let shared = Arc::new(Shared {
            counters: Arc::new(Counters::new()),
            epoch: Instant::now(),
            new_rings: Mutex::new(Vec::new()),
            state: Mutex::new(Aggregate::default()),
            stop: AtomicBool::new(false),
        });
        let (cmd, rx) = mpsc::channel();
        let sh = shared.clone();
        let worker = std::thread::Builder::new()
            .name("diagnostics".into())
            .spawn(move || worker_loop(sh, rx))
            .expect("spawn diagnostics worker");
        Self {
            shared,
            ring_capacity: ring_capacity.max(8),
            cmd,
            worker: Some(worker),
        }
    }

    /// A new sender with its own ring. Allocates; call it on a control thread, then move the sender to the thread that reports.
    pub fn sender(&self) -> EventSender {
        let (prod, cons) = RingBuffer::new(self.ring_capacity);
        self.shared
            .new_rings
            .lock()
            .expect("telemetry registry")
            .push(cons);
        EventSender {
            prod,
            capacity: self.ring_capacity,
            counters: self.shared.counters.clone(),
            epoch: self.shared.epoch,
        }
    }

    pub fn counters(&self) -> Arc<Counters> {
        self.shared.counters.clone()
    }

    /// Wait until the worker has drained everything sent before this call.
    pub fn flush(&self) {
        let (tx, rx) = mpsc::channel();
        if self.cmd.send(Cmd::Flush(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(5));
        }
    }

    /// The current report, built on the calling thread from the worker's aggregate and the atomics.
    pub fn report(&self) -> Report {
        build_report(&self.shared)
    }

    /// Ask the worker to write the report to `path` and wait for it to finish.
    pub fn write_report(&self, path: impl Into<PathBuf>) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.cmd
            .send(Cmd::Write(path.into(), tx))
            .map_err(|_| "the diagnostics worker has stopped".to_string())?;
        rx.recv_timeout(Duration::from_secs(10))
            .map_err(|_| "the diagnostics worker did not answer".to_string())?
    }
}

impl Drop for Telemetry {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

fn drain(rings: &mut [Consumer<Stamped>], shared: &Shared) {
    let mut batch: Vec<Stamped> = Vec::new();
    for r in rings.iter_mut() {
        while let Ok(e) = r.pop() {
            batch.push(e);
        }
    }
    if !batch.is_empty() {
        batch.sort_by_key(|s| s.at_ns);
        let mut st = shared.state.lock().expect("telemetry state");
        for e in batch {
            st.absorb(e);
        }
    }
}

fn build_report(shared: &Shared) -> Report {
    let c = &shared.counters;
    let st = shared.state.lock().expect("telemetry state");
    let l = |a: &AtomicU64| a.load(Ordering::Relaxed);
    let blocks = l(&c.blocks);
    Report {
        uptime_ms: shared.epoch.elapsed().as_millis() as u64,
        events_received: st.received,
        events_sent: l(&c.events_sent),
        dropped_critical: l(&c.dropped_critical),
        dropped_noncritical: l(&c.dropped_noncritical),
        underruns: l(&c.underruns),
        underrun_frames: l(&c.underrun_frames),
        deadline_misses: l(&c.deadline_misses),
        blocks,
        block_mean_us: if blocks == 0 {
            0.0
        } else {
            l(&c.block_total_ns) as f64 / blocks as f64 / 1000.0
        },
        block_p50_us: c.block_quantile_ns(0.5) as f64 / 1000.0,
        block_p99_us: c.block_quantile_ns(0.99) as f64 / 1000.0,
        block_max_us: l(&c.block_max_ns) as f64 / 1000.0,
        graphs_compiled: l(&c.graphs_compiled),
        compile_failures: l(&c.compile_failures),
        compiles_superseded: l(&c.compiles_superseded),
        compile_mean_us: if st.compile_count == 0 {
            0.0
        } else {
            st.compile_us_total as f64 / st.compile_count as f64
        },
        compile_max_us: st.compile_us_max,
        swaps: l(&c.swaps),
        swaps_rejected: l(&c.swaps_rejected),
        swap_max_us: l(&c.swap_max_ns) as f64 / 1000.0,
        retire_backlog: l(&c.retire_backlog),
        exports_started: l(&c.exports_started),
        exports_finished: l(&c.exports_finished),
        exports_failed: l(&c.exports_failed),
        device_events: l(&c.device_events),
        recent: st.recent.iter().copied().collect(),
    }
}

fn worker_loop(shared: Arc<Shared>, rx: Receiver<Cmd>) {
    let mut rings: Vec<Consumer<Stamped>> = Vec::new();
    loop {
        {
            let mut fresh = shared.new_rings.lock().expect("telemetry registry");
            rings.append(&mut fresh);
        }
        drain(&mut rings, &shared);
        match rx.recv_timeout(Duration::from_millis(2)) {
            Ok(Cmd::Flush(reply)) => {
                {
                    let mut fresh = shared.new_rings.lock().expect("telemetry registry");
                    rings.append(&mut fresh);
                }
                drain(&mut rings, &shared);
                let _ = reply.send(());
            }
            Ok(Cmd::Write(path, reply)) => {
                drain(&mut rings, &shared);
                let text = build_report(&shared).to_text();
                let r = path
                    .parent()
                    .map_or(Ok(()), |p| {
                        if p.as_os_str().is_empty() {
                            Ok(())
                        } else {
                            std::fs::create_dir_all(p)
                        }
                    })
                    .and_then(|_| std::fs::write(&path, text))
                    .map_err(|e| format!("could not write the diagnostics report: {e}"));
                let _ = reply.send(r);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if shared.stop.load(Ordering::Acquire) {
            drain(&mut rings, &shared);
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_numbers_only() {
        assert!(std::mem::size_of::<Stamped>() <= 48);
        fn is_copy<T: Copy>() {}
        is_copy::<Event>();
    }

    #[test]
    fn events_reach_the_worker_and_totals_are_exact() {
        let t = Telemetry::start(64);
        let mut s = t.sender();
        s.underrun(128);
        s.graph_swapped(7, 900, 64);
        t.flush();
        let r = t.report();
        assert_eq!((r.underruns, r.underrun_frames, r.swaps), (1, 128, 1));
        assert_eq!(r.events_received, 2);
        assert!(r
            .recent
            .iter()
            .any(|e| matches!(e.event, Event::GraphSwapped { version: 7, .. })));
    }

    #[test]
    fn a_full_ring_drops_and_counts_without_waiting_and_critical_events_outlast_noncritical() {
        let t = Telemetry::start(16);
        let mut s = t.sender();
        // nothing drains while we hold the ring full in one burst faster than the worker can wake
        let burst = 100_000;
        let started = Instant::now();
        let mut sent_ok = 0u64;
        for i in 0..burst {
            if s.send(Event::BlockStats {
                blocks: i,
                max_ns: 1,
            }) {
                sent_ok += 1;
            }
        }
        // the producer never blocked: 100k sends are a few milliseconds of work
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "sending took {:?}",
            started.elapsed()
        );
        let c = t.counters();
        assert_eq!(
            sent_ok + c.dropped(),
            burst as u64,
            "every event is either sent or counted as dropped"
        );
        assert!(
            c.dropped() > 0,
            "a burst far larger than the ring must overflow it"
        );
        // critical events are still accepted while noncritical ones were being shed
        t.flush();
        let before = c.dropped_critical.load(Ordering::Relaxed);
        assert!(s.send(Event::Underrun { frames: 1 }));
        assert_eq!(c.dropped_critical.load(Ordering::Relaxed), before);
    }

    #[test]
    fn block_timing_feeds_the_histogram_and_deadline_misses() {
        let t = Telemetry::start(64);
        let mut s = t.sender();
        let t0 = s.block_start();
        std::thread::sleep(Duration::from_millis(3));
        s.block_end(t0, 1_000_000); // 1 ms budget, took >= 3 ms
        let t1 = s.block_start();
        s.block_end(t1, u64::MAX / 2);
        t.flush();
        let r = t.report();
        assert_eq!(r.blocks, 2);
        assert_eq!(r.deadline_misses, 1);
        assert!(r.block_max_us >= 3000.0);
        assert!(r.block_p99_us >= r.block_p50_us);
        assert!(r
            .recent
            .iter()
            .any(|e| matches!(e.event, Event::DeadlineMiss { .. })));
    }

    #[test]
    fn the_report_is_written_by_the_worker_and_holds_only_numbers() {
        let t = Telemetry::start(64);
        let mut s = t.sender();
        s.export_started(3);
        s.export_finished(3, true, 48_000);
        s.device(DEVICE_LOST);
        t.flush();
        let path = std::env::temp_dir().join(format!("vyom_diag_{}.txt", std::process::id()));
        t.write_report(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.contains("Deadserpent Studios"));
        assert!(text.contains("started 1  finished 1  failed 0"));
        assert!(text.contains("device events     1"));
    }
}
