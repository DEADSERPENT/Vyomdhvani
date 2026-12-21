# Performance budget (gate RG-04, engineering addition ENG-08)

Written 19 December 2026 for milestone M0. Each line gives the budget, what was measured, and where the evidence is. A line with no measurement says so.

## Reference machine

| Item | Value |
|---|---|
| CPU | AMD Ryzen 7 6800HS, 8 cores, 16 threads |
| Memory | 39.2 GB |
| OS | Windows 11 Pro |
| Output | Speakers (Realtek(R) Audio), WASAPI shared, 48 kHz, 10 ms device period (see `hardware-matrix.md`) |

This is the only reference machine so far. The gate asks for measurements on reference machines, so a second, lower-spec machine is still needed.

## Budgets

| Budget | Limit | Measured on the reference machine | Evidence |
|---|---|---|---|
| Render block, mean time | at most 10 % of the block period | 122 to 155 us of 5333 us (2.3 % to 2.9 %) | `evidence/RG-04-benchmark.log` |
| Render block, 99th percentile | at most 25 % of the block period (1333 us) | 234 to 383 us (4.4 % to 7.2 %) | same |
| Render block, worst block of 4000 | at most 50 % of the block period (2667 us) | 428 to 1078 us (8.0 % to 20.2 %) | same |
| Late blocks in the soak (render at 16x real time, graph edited every 2 ms) | at most 1 in 50000 | 9 of 1,272,597 (1 in 141,000); the late ones are 6 to 16 ms operating-system stalls; one coincided with a graph adoption, which itself took under 302 us; 0 underruns, 0 compile failures | `evidence/RG-02-soak-2h-audio.log` |
| Graph swap, adoption on the render thread | at most 10 % of the block period (533 us), asserted by the soak | 1.0 us idle; 301.5 us worst of 169709 swaps during the soak | `evidence/RG-04-benchmark.log`, `evidence/RG-02-soak-2h-audio.log` |
| Render-thread allocations and frees | 0 | 0 | `evidence/RG-01-rt-alloc.log` |
| Internal graph latency | stated per path | 72 frames, 1.5 ms at 48 kHz for the default stereo path (shown in the app, Bench, Signal path) | app |
| Output device latency | reported by the driver | 10 ms minimum period on the Realtek endpoint; Bluetooth link latency is not measured | `hardware-matrix.md` |
| Track count (timeline mixing, 10 ms block) | up to 32 tracks at most 10 % of the block (median) and 50 % (99th percentile); 64 tracks at most 20 % (median) | 8 tracks 129 us (1.3 %), 16: 254 us (2.5 %), 32: 519 us (5.2 %), 64: 1084 us (10.8 %); 99th percentile at 64 tracks 1972 us (19.7 %) | `evidence/RG-04-track-count.log` |

Block size for the benchmark: 256 frames at 48 kHz, 5333 us per block, 4000 blocks per case. The four cases are the serial engine, the graph engine on the same chain, the graph engine with parallel branches plus a send and a return, and the runner with telemetry and a graph swap every 40 blocks.

## What remains for RG-04

1. A second reference machine, lower specification than this one.
2. A track-count budget, measured once the multitrack timeline exists (M2).
3. End-to-end latency measured with `audio-lab measure latency` for each budgeted device path, not only quoted from the hardware matrix.

## How to repeat

```
cargo test --release -p audio-core --test soak bench_serial -- --ignored --nocapture
```


## Track-count measurement (21 December 2026)

Measured with `cargo test --release -p audio-engine --test perf_budget -- --nocapture` on the reference machine. Each case mixes that many tracks of stereo clips with fades, pan and gain, half of them routed through a bus, a third with a post-fader send, and an automation lane on every fourth track; 2000 blocks of 480 frames (10 ms at 48 kHz). The render cost grows in step with the track count, about 17 us per track. The test fails in a release build if a budget is exceeded. This is one machine: a second, lower-spec reference machine is still needed for the gate.
