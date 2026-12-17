# Audio Graph Engine 1.0: audit and implementation plan

Developer: Deadserpent Studios. Internal architecture milestone, not a public version change.

Status of this document: **the audit and plan as written before the work.** Sections 1 to 5 describe the repository at commit
`384e02d` and are kept as the record of what was found and decided. The work has since been done; the outcome, with evidence,
is in `graph-engine.md`. Section 6 below is updated to match.

## 1. What exists today

| Area | Where | What it really is |
|---|---|---|
| Signal path | `audio-graph::Graph` | **Not a graph.** A fixed pipeline: normalise, EQ, effects rack, one mode `Chain`, bass management, gain, limiter, meters. Live and offline both call `Graph::process` (block-size independent, tested bit-exact). |
| Mode swap | `Graph::install_chain`, `engine/core.rs` `Cmd::Install` | Already the right pattern at small scale: chain built off-thread, **moved by value** through an `rtrb` queue, 30 ms linear crossfade (correlated programme, so constant level), old chain returned through a garbage queue and dropped by the controller (`Pipeline` drain at `audio-engine/src/lib.rs:463`). |
| Graph model | `audio-core` | Typed ports (`PortFormat`), `GraphBuilder`, validated `GraphSnapshot`, cycle detection with explicit feedback edges, latency propagation and per-edge delay compensation, mute/solo resolution, `diff()` for swaps, `AutomationLane`, `reclaimer()`. 11 tests. **Description only: it processes no audio and nothing in the live engine depends on it** (`feature-inventory.md` says so too). |
| Plugin chain | `plugin-host::Host` | Serial chain with click-free bypass and sample-exact automation. Not used by the app. |
| Diagnostics | `audio-diagnostics` (signals, metrics), `app/src-tauri/src/diagnostics.rs` (report) | Test signals and a redacted text report built on the UI side from atomics (`underruns`, `buffered_samples`). **No diagnostics thread, no event queue, no deadline-miss or swap-timing record.** |
| Export | `audio-export` | Calls `Graph::new` + `process` offline in `OFFLINE_BLOCK` blocks. |

## 2. Gaps against the brief

1. **`audio-core` cannot run.** There is no executor, no buffer allocation per edge, no summing node, no send/return, and no processor trait. `compile()` produces ordering and latency only.
2. **Channel conversion is implicit in `audio-core`.** `PortFormat::feeds` accepts `Channels(n)` against any layout with the same count and `Any` against everything. The brief requires conversion to be an explicit node; mono-to-stereo is today handled silently by `widen()` inside `Graph`.
3. **No sample-rate on ports.** Only layouts and channel counts are typed. Rate is graph-wide (`ProcessConfig`), which is acceptable if stated and enforced; it is not currently enforced at connection time because there is nothing to compare.
4. **Summing is undefined.** `connect` says several edges into one input are summed, but no gain-staging, clipping, or summation-order rule exists.
5. **Solo semantics are path-based only** (`audible()`), with no bus or send propagation rule.
6. **Automation is not real-time safe.** `Host::process_with_automation` does `lane.due(..).to_vec()` on every block, an allocation on the render thread. `AutomationLane::push` also inserts into a `Vec` (fine off-thread, not fine if the lane were shared live). There is no parameter-id registry and no interpolation: `RampTo` is documented as "left to the plugin's smoothing".
7. **Graph compile and swap exist only for one `Chain` in `Graph`.** `Chain` swap is correct, but arbitrary topologies need a prepared-graph type and a publication mechanism.
8. **A chain can be freed on the render thread today.** `RenderCore` does not use `audio-core`'s `RetireSender`; it pushes to a raw `rtrb` producer and discards the result (`let _ = self.garbage.push(spill)`, `core.rs:145`). `push` returns the chain inside `Err` when the queue (capacity 8) is full, and `let _ =` drops it immediately, on the render thread. The `take_retired` path is guarded by `slots() > 0`; the `install_chain` spill path is not. It needs several swaps in a row with the controller not draining, so it is narrow, but it breaks the stated rule. Fix in Phase 2.
9. **Diagnostics worker, bounded event queue, dropped-event counter, deadline-miss and swap-timing records: none exist.**
10. **No render-thread allocation or lock check exists in the test suite.** The docs state the rule; nothing measures it. Constraint 9 of the brief (no unmeasured real-time claims) means we need a counting allocator test.
11. `Shared::error` is a `Mutex<Option<String>>`. It is set from the decoder thread, not the render thread, so it is acceptable, but it must stay off the render path.

## 3. Decisions (for review)

**D1. Extend `audio-core`; do not add a parallel graph crate.** It already carries the vocabulary and is already a dependency of `plugin-host`. Add executor-facing types there; keep processors in `audio-dsp` and friends.

**D2. Keep `audio-graph::Graph` as the serial engine and as the reference.** It becomes the **golden reference**: the new engine must reproduce its output on deterministic fixtures before anything migrates. No existing interface is removed in this milestone.

**D3. Introduce the new engine as a new module, `audio-core::exec` (or a new `audio-graph-exec` crate if `audio-core` would gain heavy dependencies).** Recommendation: a module, because `audio-core` only depends on `audio-types` and `rtrb` today and the executor needs nothing more. Decide at the end of Phase 1 if compile times or dependency direction say otherwise.

**D4. Graph publication uses single-slot ownership transfer, not `Arc<Mutex<_>>` and not hazard/epoch schemes.** There is exactly one audio thread and one compiler thread, so an SPSC queue of `Box<PreparedGraph>` moved by value is simpler and provably free of use-after-free:
- Compiler thread builds and validates a `PreparedGraph` (owns all node processors and all buffers), then pushes it into a capacity-1 `rtrb` queue.
- The render thread pops it at a block boundary, crossfades from the old graph (reusing the existing 30 ms equal-power approach), then pushes the old graph into a **retire queue**.
- A reclaimer thread (or the compiler thread's idle loop) pops and drops it. If the retire queue is full the render thread **keeps the old graph** and tries next block; it never drops.
- Only **pointer-sized moves** happen on the render thread (a `Box` is a single pointer). The existing by-value `Chain` approach moves a larger struct; the boxed form is cheaper and is allocated on the compiler thread.
- A full epoch scheme becomes necessary only with multiple audio threads; that is not planned and is recorded as a non-goal.

**D5. Channel conversion is always an explicit node.** `PortFormat::feeds` is tightened: `Any` remains only on nodes that are channel-agnostic by construction (gain, meter, delay, mute). `Channels(n)` no longer matches a standard layout of the same count without a conversion node. Existing serial behaviour is preserved because `audio-graph::Graph` is unchanged (D2).

**D6. Sample rate is a graph-level invariant, stated and enforced.** All ports share `ProcessConfig::sample_rate`. A rate change means a new graph; sample-rate converters stay in `audio-resample` at the decoder and device edges, as today. Ports will carry no per-port rate. This is written down so it is a decision and not an omission.

**D7. Sends are first-class edges with defined tap semantics**, not duplicated edges. A send has `{ tap: PreFader | PostFader, gain, mute }`, where "fader" is the source node's own output gain stage. Returns are ordinary bus inputs. Summation order is fixed by edge index so output is deterministic. Summing into a bus uses `f32` accumulation in a fixed order. **No automatic clipping or normalisation at sums**; headroom is the user's gain staging, and each summing node reports its measured peak so clipping is visible instead of hidden. The existing output limiter stays last.

**D8. Automation uses fixed-capacity, pre-sized storage on the render side.** The control thread owns the editable timeline; it publishes a compiled, sorted, immutable `AutomationPlan` (boxed, moved through the same SPSC mechanism as graphs). The render thread only reads a cursor over it and writes into pre-allocated per-parameter smoothers. `Host::process_with_automation`'s `to_vec` is replaced by an index-range loop.

**D9. Diagnostics use a bounded SPSC queue of small `Copy` events (no PCM, no strings, no allocation).** The render thread does `try_push` and, on failure, increments an atomic dropped counter. A dedicated thread drains, aggregates, and builds reports. Counters (underruns, deadline misses, swaps, peak block time) are plain atomics.

## 4. Phases, in dependency order

Each phase ends only when its implementation, integration and tests are independently verified and the status table in section 6 is updated honestly.

### Phase 1: typed ports, validation, scheduling (control thread only)
- Tighten `PortFormat::feeds` and add `ConvertNode` descriptors (mono to stereo, stereo to mono, fold-down, up-mix policy as data).
- Port directions/kinds: audio and control.
- Error messages name nodes by `kind` and port name, not only ids.
- `Schedule` gains edge and node buffer indices (the "prepared" layout) so the executor allocates exactly once.
- Per-node `gain_db`, `mute`, `solo` stay in `NodeDesc`; solo propagation through sends is defined and tested.
- `AutomationEvent` gets a stable `ParamId` (node + param index) and a registry for ranges.
- **Acceptance:** invalid connections rejected before compile; self-loop, two-node and long cycles detected; feedback edges still allowed and delayed one block; serial chains compile to the same order as today.

### Phase 2: executor, off-thread compile, safe swap, reclamation
- `Processor` trait for the executor: `prepare(&ProcessConfig)`, `process(&mut self, io)`, `latency()`, no allocation after `prepare`.
- Adapters wrapping the existing `ParametricEq`, `FxChain`, `Limiter`, `Chain` (mode processors) as nodes.
- `PreparedGraph` (immutable topology, preallocated edge buffers), compiler thread, SPSC publication, crossfade adoption, retire queue with keep-on-full rule (D4).
- Fix the narrow hazard in section 2 item 8 for the existing `Chain` path as well.
- **Acceptance:** compile failure leaves the running graph untouched (tested by injecting failures); swap never blocks; retired graphs are dropped off the render thread (proved by a drop-guard recording the dropping thread's id); repeated swaps during playback produce no discontinuity beyond the existing crossfade bound; serial graph built in the new engine matches `audio-graph::Graph` within 1e-6 on the existing fixtures.

### Phase 3: parallel routing and summing
- Summing node with fixed order, per-branch gain and mute, latency alignment using `Schedule::compensation` realised as delay lines allocated at prepare time, multichannel-aware.
- **Acceptance:** summation accuracy against an analytic reference; two branches of different latency align to the sample (impulse test); mono/stereo/5.1/7.1 routing tests.

### Phase 4: buses, sends, returns, solo/mute propagation
- Bus node, send edge with pre/post-fader tap, return input, deterministic order.
- **Acceptance:** pre-fader send unaffected by source fader, post-fader send follows it; solo and mute propagate by the written rule; a send cannot create a cycle unless marked feedback.

### Phase 5: automation engine
- Immutable `AutomationPlan`, block-boundary splitting at event frames, linear and (documented) other interpolation, per-parameter smoothers, deterministic offline rendering using the same split logic.
- **Acceptance:** event ordering for equal frames; exact-frame application at block boundaries and mid-block; live render equals offline render for the same plan across block sizes; zero allocations during render.

### Phase 6: diagnostics worker
- Event enum, bounded queue, atomic counters, worker thread, report generator writing outside the render thread; wire export and device events; surface swap and compile timings.
- **Acceptance:** overflow test (producer outruns the consumer, dropped counter is exact, render path never blocks); report content test; no PCM in any event type (enforced by the event type being `Copy` with no slices).

### Phase 7: evidence
- Counting-allocator test: zero allocations and zero lock acquisitions (checked via a wrapper allocator and `parking_lot`-free design) across a render with swaps and automation.
- Criterion-style benchmarks recorded in the guide (block time p50/p99/max for serial vs graph).
- Stress: continuous UI-style graph mutations while rendering; swap under load; two-hour run (a test gated behind an environment variable so CI is unaffected, as the existing soak items are).
- Update `docs/architecture.md` with the ownership and reclamation protocol, update `docs/feature-inventory.md`, and update the in-app Guide page last.

## 5. Risks

| Risk | Mitigation |
|---|---|
| Migrating the live engine changes audible behaviour | Old `Graph` stays as the reference; the new engine must match it on fixtures before the app is switched; the switch is a separate, reversible change. |
| Latency compensation interacts with the 30 ms crossfade | Align latency inside the prepared graph before publishing, so the crossfade compares aligned signals. Tested with the HRTF-padded cases already in `audio-graph`. |
| HRTF (`phonon.dll`) paths are not testable without the SDK | Tests skip like the existing ones (`VYOM_REQUIRE_SDK=1` makes the skip a failure). Report these cases as unverified when the SDK is absent. |
| "Real-time safe" claimed without proof | No such claim in docs until the counting-allocator test and the thread-id drop test pass. |
| Session and export compatibility | No session or export schema changes in Phases 1 to 7. Any later UI work stays out of this milestone (constraint 10). |
| Scope | Seven phases are seven reviewable changes, not one. |

## 6. Status after the work

| Phase | Implemented | Integrated into the running app | Verified |
|---|---|---|---|
| 1 Typed ports and validation | Yes | No (the app runs the serial engine) | `typed_graph.rs`, `audio-core` unit tests |
| 2 Compile and safe swap | Yes | The retire fix in the live engine: yes. The graph executor: no | `swap.rs`, `rt_alloc.rs`, soak |
| 3 Parallel and summing | Yes | No | `routing.rs`, `golden.rs` |
| 4 Bus, send, return, solo and mute | Yes | No | `routing.rs` |
| 5 Automation | Yes (no timeline editor) | No | `routing.rs`, `swap.rs`, `rt_alloc.rs` |
| 6 Diagnostics worker | Yes | **Yes** | `telemetry.rs` tests, `audio-engine` test |
| 7 Evidence | Allocation proof, benchmark, soak | n/a | see `graph-engine.md` |

Differences from the plan as written: the crossfade for graph swaps is linear, not equal-power (a +3 dB bump for identical
content was found by the stress test); a graph arriving mid-crossfade waits instead of cutting the fade; the 7.1 fold-down is
normalised per output row (the serial engine's fold can exceed full scale on a 7.1 source and relies on the limiter);
`plugin-host`'s per-block automation allocation (gap 6) is fixed.

## 7. Open question for the owner

Phase 1 changes `PortFormat::feeds` semantics in `audio-core`. Nothing outside `audio-core`'s own tests and `plugin-host` consumes it today, so the change is contained, but it is a behavioural tightening you should approve before it lands.
