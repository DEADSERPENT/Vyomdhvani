# Real-time safety of the render path (gate RG-01)

Written 21 December 2026.

The audio callback of a sound card calls the render core (`crates/audio-engine/src/core.rs`, `RenderCore::render`). It must not allocate, free, lock, wait, read or write files, or print.

## What is checked, and how

| Check | Where | Result |
|---|---|---|
| No allocation or free on the render thread through graph swaps, automation, mixing, playback, mode changes, seeks and moving objects | `crates/audio-core`, `crates/audio-graph`, `crates/audio-engine` tests `rt_alloc.rs` (counting allocator) | zero allocations, zero frees (`evidence/RG-01-rt-alloc.log`) |
| The render-side source holds no locks, channels, sleeps or file access | `the_render_side_source_contains_no_locks_channels_sleeps_or_file_access` in `crates/audio-core/tests/rt_alloc.rs` | passes |
| The same for a multitrack timeline: eight tracks with fades, pan, gain, 4000 callbacks of 480 frames while the processing is changed and the work is sought | `crates/audio-engine/tests/realtime_safety.rs` | 0 allocations in the callback (`evidence/RG-01-timeline-alloc.log`) |
| The counter really counts | `the_counter_sees_an_allocation_made_on_purpose` | passes |

## How the timeline reaches the callback

The timeline is mixed on a worker thread (`run_timeline` in `worker.rs`), which may lock the session and allocate. It pushes finished audio into a lock-free ring (`rtrb`). The callback only pops from that ring and runs the graph, so a session edit, a loop wrap or an automation change never reaches the callback as a lock or an allocation. The only mutex on the engine's shared state (`Shared::error`) is written by the worker threads, never by the callback.

## What this does not show

A hardware run: these are software tests on the reference machine, not a measurement with a real device callback over hours. The wall-clock soak on real hardware is tracked under RG-02 and RG-03.
