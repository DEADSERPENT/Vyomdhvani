# Audio Graph Engine 1.0

Developer: Deadserpent Studios. An internal architecture milestone, not a public version. The plan and the audit it
came from are in `graph-engine-plan.md`.

The application's signal path now **runs on the graph engine**. `audio_graph::Graph` keeps the API it always had, so playback,
export and the venues did not change, but inside it is an `audio-core` executor graph:

```text
input -> start -> eq -> fx -> mode -> finish -> output
         meters   EQ   rack   orbit/upmix/HRTF/virtual surround/objects   bass, gain, true-peak limiter, meters
         widen
```

The stages are the previous serial engine's code, moved into processors unchanged (`crates/audio-graph/src/legacy/nodes.rs`), and
that previous engine is kept as `audio_graph::reference::Graph`. The tests require the two to produce **identical samples**: every
software mode and layout, the HRTF modes with the Steam Audio SDK, live parameter changes, mode updates and the 30 ms chain
crossfade (`engine.rs` tests). Mode changes still install a prepared `Chain` into the mode stage, so the EQ and effects keep their
state across a mode change and retired chains are handed back, never dropped on the render thread.

## Layers

```
audio-core
  lib.rs       the model: nodes, typed ports, connections, validation, cycles, latency, mute and solo
  exec.rs      the executor: preallocated buffers, summing, sends, latency alignment, automation, faders
  builtin.rs   node kinds and the factory (gain, sum, bus, convert, delay, eq, fx, limiter)
  automation.rs  parameter catalog, compiled plans, ramps
  runtime.rs   GraphCompiler (off-thread), the lock-free hand-off, GraphRunner (render side)
  telemetry.rs the diagnostics worker
```

## 1. Typed ports and validation

* A port is **audio** or **control**, and carries a **format**: any channel count, an exact standard layout, or a bare
  channel count. Audio never connects to control. Two standard layouts connect only if identical; a bare count connects only
  to the same count. `Any` is for channel-agnostic nodes (a gain, a meter); the executor resolves it and rejects the graph if
  the widths along an edge disagree.
* **Nothing converts silently.** Mono to stereo, stereo to mono and 5.1/7.1 to stereo are explicit `convert` nodes with defined
  coefficients (mono to stereo is a plain copy, stereo to mono the mean, surround folds use the engine's fold-down weights
  with each output row normalised to sum to one, so full-scale content cannot exceed full scale). An undefined pair fails
  when the node is created.
* **Sample rate** is a graph-wide invariant (`ProcessConfig`). A node that can run at only one rate says so
  (`NodeDesc::sample_rate`) and compilation fails if it differs. Rate conversion stays in `audio-resample`, at the decoder
  and device edges.
* **Cycles** are found when the snapshot is frozen: self-loops are refused outright, any other loop must be closed by an
  explicit **feedback** connection, which is delayed by one block. `GraphBuilder::would_loop` lets an editor ask before
  connecting. A feedback loop's result depends on block size (the delay *is* one block); every other graph is independent of it.
* **Errors name things.** "output 'out' of 'input' (node 0) is mono but input 'in' of 'output' (node 2) is stereo; insert a
  channel-conversion node, formats are never converted silently."
* **Disconnected ports:** an unconnected audio input is silence, except on an output node or where its width could only come
  from a source; those fail with the node and port named.
* **Control ports** are validated and carried in the model, but the executor refuses a graph that routes through one and says
  to use automation. Parameter control is automation (section 5).

## 2. Compilation, publication, reclamation

The ownership protocol is documented at the top of `runtime.rs`. In short:

* `Executor::prepare` (control thread) validates, resolves channel counts, builds every processor and allocates every buffer,
  delay line and feedback store.
* A `Box<Executor>` is **moved** through a bounded SPSC ring to the render thread, which adopts it at a block boundary and
  crossfades 30 ms from the old graph. The crossfade is **linear**: the old and new graph almost always carry the same source,
  and correlated signals sum to a constant under a linear fade but bump by 3 dB under an equal-power one.
* The old graph is **moved** into a return ring. The render thread never drops anything: if the ring is full the object waits
  in one `pending` slot, nothing further is taken meanwhile, and a graph is adopted only when the ring has room for what the
  swap retires. Only control threads drop (`ControlEnd::reclaim`, called every loop by the compiler thread).
* One crossfade at a time: a graph that arrives mid-fade waits; if several are waiting the older ones go straight back unplayed
  and the newest is adopted. The output never jumps between two half-faded graphs.
* A graph that fails to prepare (validation, a missing processor, a processor that panics, automation naming an unknown
  parameter, a different input/output shape) is **never published**, so the running graph is untouched. The failure is counted
  and `GraphCompiler::last_error` says why.
* A burst of edits compiles once, for the newest (`compiles_superseded` counts the skipped).
* Not used on purpose: `Arc<Mutex<Graph>>`, reference counts on the render path, hazard pointers or epochs. There is one render
  thread and ownership moves rather than being shared, so none is needed.
* Processor state is **not** carried across a swap; the new graph starts cold and is faded in. Mute, solo, parameter values and
  automation plans change without a swap (`Update::Masks`, `Param`, `Plan`).

## 3. Routing semantics

* **Parallel:** one output may feed any number of inputs. **Summing:** several connections into one input are added in
  connection order, in `f32`, each scaled by its own level. No hidden clipping or normalisation. A `sum`/`bus` node can take
  headroom (dB) and can divide by the number of inputs; every node reports the peak it produced (`Executor::peaks`), so an
  over is visible rather than silent.
* **Fader:** each node has `gain_db`, mute and solo, applied to its output after the processor and ramped over 10 ms.
* **Bus:** a `bus` node is a summing node with its own fader, mute and solo.
* **Send:** `connect_send(from, to, tap, level_dB)`. `PostFader` follows what the listener hears from the source (fader, mute,
  solo). `PreFader` is independent of the source's fader and of its own mute but **obeys solo**, with a 10 ms gate. A send's
  level and mute are automatable and changeable live.
* **Return:** the output of whatever processed the send, connected onward like any other.
* **Latency alignment:** each node declares its latency; the factory must build a processor that reports the same figure or
  preparation fails. A connection whose branch arrives early gets a delay line, so all inputs of a node line up to the sample.
  Outputs are lined up with each other, and `PrepareOptions::pad_latency` pads them to a stated figure so a swapped-in graph
  lines up with the one it replaces.
* **Solo:** soloing a node keeps it, everything upstream, and everything downstream, **including through sends**: soloing a
  track keeps the reverb bus its send feeds and the master, and silences the others. Mute removes a node. Both are data
  (`GraphSnapshot::masks`), so toggling them needs no rebuild.
* **Channel layouts:** multichannel buses sum channel for channel; a source of a different width is refused unless a conversion
  node sits between them.

## 4. Built-in nodes

| kind | what it is |
|---|---|
| `input`, `output` | the graph's edges; any number of each |
| `gain`, `smoothed_gain` | a gain in dB; the second has the engine's 20 ms smoothing |
| `sum`, `bus` | summing nodes (see above) |
| `convert` | the only way to change a layout |
| `delay` | a fixed delay, reported as latency |
| `eq`, `fx`, `limiter` | the engine's own parametric EQ, effects rack and true-peak limiter, unchanged |

The spatial modes (orbit, upmix, HRTF, virtual surround, objects) run inside the application graph's `mode` stage, which wraps the serial engine's chains and their crossfade; they are not separate nodes you can wire freely. Parallel branches, buses, sends and automation are available to any graph built on `audio-core`.

## 5. Automation

`AutomationLane` (editable, control side) compiles against the running graph's `ParamCatalog` into an immutable
`AutomationPlan`: every event is checked against a real parameter, clamped to its range, and given the value just before it so a
ramp knows where it starts. Unknown targets and non-finite values are refused before playback.

* Parameter ids: a processor's own are below `0x8000`; reserved are the node fader and mute (`PARAM_NODE_*`) and each
  connection's level and mute (`PARAM_EDGE_*_BASE + connection index`).
* The render thread walks a cursor and a fixed table of 256 ramps in flight; it does not allocate, sort or search by name.
* **Sample-accurate:** blocks are cut at event frames. A `Set` lands on its exact frame in any block size.
* **Ramps** are linear and evaluated on a fixed 32-frame grid of absolute timeline position (and at the ramp's own start and
  end), so the result is bit-identical in every block size and equal live and offline. They reach their target exactly.
  The resolution of a ramp is therefore 32 frames (0.67 ms at 48 kHz): its trajectory is a staircase of steps that size, not a
  per-sample curve. Event times are exact; only the path between two events is quantised. That is finer than any control
  moves, but it is not sample-by-sample interpolation, and a very fast modulation of a parameter is not what this is for.
* A seek or a freshly adopted plan puts every automated parameter where the plan says it stands at that frame (binary search
  per parameter, no allocation), and before a parameter's first event it stands at its starting value: **a plan owns the
  parameters it automates**.
* Offline rendering uses the same `Executor::process`; there is no second code path.

## 6. Diagnostics worker

Each reporting thread owns an `EventSender`: the producer end of its own bounded SPSC ring. A dedicated `diagnostics` thread
drains the rings, aggregates, keeps the last 256 events and writes reports. `send` is a counter update and one wait-free push;
if the ring is full the event is dropped and counted. Noncritical events are shed first (a ring three-quarters full takes only
critical ones). Totals live in atomics updated at the source, so they are exact whatever the rings drop.

Events are numbers only; the size of `Stamped` is asserted at compile time, so no audio and no text can travel through them.
Reported: underruns (with frames short), deadline misses (block time against the audio it represents, with a 40-bucket
histogram for p50/p99/max), graph compile time and failures, superseded compiles, swaps and adoption time, rejected graphs,
return-queue backlog, export start/finish, device opened/lost. `Telemetry::write_report(path)` asks the worker to write the
report; the render thread is never involved.

## Status

Three separate questions, answered separately.

| Area | Implemented | Integrated into the running app | Verified |
|---|---|---|---|
| Typed ports, validation, cycles, conversion, rate | Yes | **Yes** (the application graph is built and validated with them) | 13 tests + model tests |
| Executor, summing, parallel, latency alignment | Yes | **Yes** (runs every block of the app) | routing tests, golden comparison, bit-identity tests |
| Sends, returns, buses, solo/mute | Yes | Available; the app's own graph is serial | routing tests |
| Off-thread compile, safe swap, reclamation | Yes | No for the graph; **yes** for the retire fix in the live engine | swap tests, allocation proof, stress, soak |
| Automation | Yes | Available; no timeline editor in the app | routing and swap tests |
| Diagnostics worker | Yes | **Yes**: the live engine reports render-block timing, underruns, device events and retire backlog; the app's diagnostics report includes the summary | telemetry tests, engine test |

What "verified" means here, and what it does not:

* **Zero render-thread allocation, reallocation and free** is measured with a counting global allocator across 400 blocks that
  include adopting a graph, a plan, masks, parameter changes and a seek (`tests/rt_alloc.rs`). A control test proves the harness
  would notice. This test found a real allocation on the first run (`adopt` built two `Vec`s), now fixed.
* **No locks** is *not* a measured property. The render-side source (`exec.rs`, the render half of `runtime.rs`, `EventSender`)
  is audited by a test for `Mutex`, `RwLock`, channels, sleeps and file access, and the design has none; that is evidence by
  construction, not a dynamic proof.
* **The engine's real render callback** (`Engine::render_manual` runs the code the WASAPI callback runs) makes zero allocations,
  reallocations and frees through a session of playback, mode changes (chain installs), parameter changes, seeks and pause/resume,
  with audio confirmed audible throughout (`crates/audio-engine/tests/rt_alloc.rs`).
* **The application's own render path** (`audio_graph::Graph`: processing, live parameter changes, a mode update, a chain install and
  handing the retired chain back) makes zero allocations, reallocations and frees (`crates/audio-graph/tests/rt_alloc.rs`).
* **Equivalence with the serial engine:** the same chain (EQ, whole effects rack, gain, limiter) matches the serial engine within
  1e-6 on pink noise and on the real music in `Test Audio`, and is block-size independent.
* The two-hour run is two hours of **audio** rendered as fast as the machine allows with a control thread changing the graph
  throughout; it is not two hours of wall clock. See the table below.
* Not verified: behaviour on an audio device with the new graph (the app does not use it yet), real-time scheduling priority
  effects, and anything involving the Steam Audio SDK (the HRTF modes are not nodes).

### Measured (release build, this machine; 256-frame blocks at 48 kHz = 5333 us budget)

| | mean us | p50 | p99 | max | % of budget (mean) |
|---|---|---|---|---|---|
| serial engine, EQ + rack + gain + limiter | 214.7 | 190.1 | 393.0 | 898.9 | 4.0 |
| graph engine, same chain | 237.8 | 247.6 | 403.5 | 997.7 | 4.5 |
| graph engine, parallel branches + pre-fader send + return | 220.1 | 195.5 | 385.7 | 1261.0 | 4.1 |
| runner with telemetry, a graph swap every 40 blocks | 270.8 | 233.3 | 668.4 | 2186.8 | 5.1 |

The application's `Graph` against the serial reference it replaced (256-frame blocks, 48 kHz, mean / p99 in us; one machine, one day):

| | reference | graph engine |
|---|---|---|
| bypass + EQ + rack + limiter | 155.3 / 299.7 | 139.1 / 296.4 |
| orbit | 138.8 / 319.6 | 140.8 / 301.8 |
| upmix 5.1 | 259.4 / 564.4 | 256.5 / 552.4 |

(`cargo test --release -p audio-graph bench -- --ignored --nocapture`.) Moving onto the graph engine cost nothing measurable.

A swap costs about 1.3 us on the render thread to adopt; the worst block (2.2 ms) is a crossfade running two graphs and is
still 41% of the budget. Run `cargo test --release -p audio-core --test soak bench -- --ignored --nocapture` to reproduce. These
are one machine on one day, not a guarantee.

### Two-hour soak (graph engine, offline)

`VYOM_SOAK_AUDIO_SECS=7200 cargo test --release -p audio-core --test soak soak_two -- --ignored --nocapture` renders 7,200 s of
the real test music (35 segments) through the rich graph at 256-frame blocks, while a control thread rebuilds the graph, republishes
automation and toggles mute continuously (about 100,000 graph edits and swaps per run). This is the engine, not a device: it says
nothing about drivers or hardware, and the device soak is still open.

Four runs on one machine, 2026-12-16:

| Run | Wall time | Swaps | Underruns | Failed compiles | Late blocks |
|---|---|---|---|---|---|
| 1 | 310 s | 119,345 | 0 | **1** (test failed) | not reported |
| 2 | 252 s | 98,400 | 0 | 0 | 0 |
| 3 | 370 s | 124,481 | 0 | 0 | 3 (one of 47 s, two of 14 ms) |
| 4 | 252 s | 96,930 | 0 | 0 | 2 (14 ms) |

In every run no graph was rejected, no critical diagnostic event was lost, and no late block coincided with a graph adoption.
Late blocks are the host thread being descheduled (the 47 s one stalled the whole process); the test tolerates them and prints them.

Run 1 failed its zero-compile-failures check once in about 120,000 compiles. The cause was not captured: the run predates the
reporting that now prints each failed compile's version and reason, and it did not recur in the three runs since. The compiler
reports a failure when the render side does not take an update for about 2 s, so a stall of the render thread is the likely
cause, but that is a suspicion, not a finding. If it recurs, the soak output names the reason.

## Running it

```text
cargo test --release -p audio-core                                        # 73 tests, a few seconds
VYOM_REQUIRE_TEST_AUDIO=1 cargo test --release -p audio-core --test golden # includes the real music
cargo test --release -p audio-core --test soak -- --ignored --nocapture    # benchmark and the long run
```
