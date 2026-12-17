# Architecture

Vyomdhvani is developed by **Deadserpent Studios**. It is a local-first spatial-audio workstation for
sound designers and engineers: no account, no cloud, no telemetry.

## Layers

```
React + TypeScript UI (frontend/)        Canvas 2D (meters, waveform, EQ)  ·  Three.js (Spatial Lab, visual only)
        |   typed Tauri IPC: commands and events. Never audio samples.
Tauri 2 host (app/src-tauri/)            commands, DTOs, presets, logging, device watcher, export jobs
        |
audio-engine                             controller + decoder worker + lock-free transport + render core
audio-graph                              the one DSP graph (on the graph engine) used by live playback AND offline export
audio-dsp · audio-upmix · audio-spatial  EQ, true-peak limiter, LR4 crossover, 5.1/7.1 upmix, bass management, orbit
audio-hrtf                               Steam Audio 4.8.1 (runtime-loaded): HRTF orbit, virtual speakers
audio-resample · audio-decode · audio-export   sinc SRC, Symphonia decode/seek, WAV + FLAC writers
audio-output-wasapi                      endpoints, format negotiation, event-driven render, change notifications
audio-types · audio-diagnostics          shared types; test signals and metrics (RMS, true peak, correlation)
```

## Audio interface

The controls, the parameter registry, the design tokens, parameter undo and redo, and how each is tested are described
in [audio-ui-system.md](audio-ui-system.md). The interface only ever sends parameters and reads telemetry; it never
touches the render thread.

## Real-time rules

The render thread (a WASAPI event-driven worker with MMCSS "Pro Audio") never allocates, locks,
touches files, logs, or waits on a channel.

* **Decoder to render:** one bounded SPSC ring (`rtrb`, 500 ms). The decoder worker owns file I/O,
  decoding and resampling.
* **Control to render:** a fixed-size command queue (`Cmd`) plus atomics. Mode changes are built off
  thread as a `Chain` and *moved by value* through the queue (no boxing, so nothing is freed on the
  render thread); the retired chain returns through a garbage queue.
* **Seek protocol (lock-free):** the controller bumps `target_epoch`; the decoder seeks and
  publishes `ack_boundary` (samples pushed so far) then `ack_epoch`; the render core discards
  exactly that many stale samples, adopts the new position, fades in. No flush from the consumer
  side, no stale audio.
* **Parameters** are smoothed (one-pole). Mode switches crossfade 30 ms.
* **Latency compensation:** HRTF modes add one 128-frame block. Every chain can be padded to a common
  latency, so switching modes never comb-filters during the crossfade.

## One graph, two sinks

`audio-graph::Graph` is the only implementation of the signal path:
normalise → EQ → mode (original / 8D orbit / 5.1-7.1 upmix / HRTF orbit / virtual speakers) → bass
management → gain → **true-peak limiter** → meters. Live playback and offline export call the same
`process`. Output is independent of block size (tested bit-for-bit), and a live render matches an
offline render to 1e-6.

## The graph engine

`audio-core` holds the graph engine: a validated directed graph with typed ports, parallel branches, buses, sends and returns,
latency alignment, solo and mute, sample-accurate automation, compiled off the render thread and swapped in without blocking, with
retired graphs freed on a control thread, and a diagnostics worker. **The application's signal path runs on it**: `audio_graph::Graph`
is an executor graph (input, EQ, effects rack, spatial mode, output stage), and the serial engine it replaced is kept as
`audio_graph::reference::Graph`, which the tests require it to match sample for sample. Ownership protocol, semantics, status and
measured evidence: `docs/graph-engine.md`. Plan and audit: `docs/graph-engine-plan.md`.

The diagnostics worker **is** live: the render core reports block timing, underruns and retire backlog to it, the engine reports
device events, and the app's diagnostics report carries its summary.

## Known design debts

Choices that work and are tested, but that a reader should not mistake for the ideal shape.

* **Two sets of stage wrappers.** The application's graph runs on `audio-core`'s executor, but its stages are the `legacy` processors in
  `audio-graph` (EQ, effects rack, spatial mode, output stage), controlled with an untyped `Any` message. `audio-core::builtin` has a
  second, typed set of wrappers for the same DSP that the tests, the golden renders and `plugin-host` use. Moving the application onto the
  typed wrappers, with the spatial modes as real nodes, would remove the duplication; until then a change to a stage is made in the
  legacy one, and the reference tests keep both honest.
* **Mute has two sources.** A node is silent when the graph's mute and solo state says so *or* its automatable `mute` parameter is set.
  The two are combined with AND, deliberately: a structural mute cannot be undone by an automation lane.
* **The chosen HRTF is process-global.** `audio-hrtf` keeps the selected SOFA set in a static, and probes it at 48 kHz. That makes the
  graph configuration depend on state outside it and is why the SOFA tests run in their own test binaries. Passing the selection
  through `GraphConfig` is the clean fix.
* **Offline rendering holds the whole signal in memory.** Decode, render and the custom-array pan each build a complete buffer. The
  limiter now works in place and the intermediate bed is released before it runs, but a long multichannel export is still bounded by RAM.
  Rendering in blocks end to end is the fix.
* **Libraries with no caller in the application:** `ambisonics`, `spatial-engine` and `plugin-host` are tested, kept in the workspace,
  and not wired to a user workflow. Three wrappers that nothing used (`audio-buffer`, `audio-dynamics`, `audio-effects`) are parked in
  `experimental/`.

## Setup

`setup/` is Vyomdhvani Setup: a Tauri 2 / WebView2 application that carries the app as a checksummed payload and installs, updates,
repairs, modifies, verifies and removes it, with its own vector artwork and a splash. It talks to Windows through its own API calls (no
PowerShell): process list and WM_CLOSE for the running app, IShellLink for shortcuts, WinVerifyTrust on the WebView2 bootstrapper it may
download, and Capabilities and RegisteredApplications so the app is offered under Default apps. The workstation has its own splash too. See
`docs/setup.md`.

## Output negotiation

Shared mode only. The endpoint's mix format and `IsFormatSupported` are runtime inputs. Streams use
the exact negotiated float32 format and `WAVEFORMATEXTENSIBLE` with an explicit channel mask derived
from the same `ChannelLayout` the DSP uses, so order and mask cannot disagree. The decoder resamples to
the endpoint rate before the ring, so the render thread only sees endpoint-rate audio.

## Failure handling

* A device that disappears is detected by `IMMNotificationClient` events and by stream failure; the UI
  says what happened and offers a one-click reopen. If you follow the system default, the app
  rebuilds its stream on the new default (debounced).
* If `phonon.dll` is missing or fails, HRTF modes are disabled with the reason shown; everything else works.
* Malformed media returns an error; undecodable packets are skipped and counted.
* Exports write a temporary file, validate it (header, or a full independent decode for FLAC), then
  rename. The source file is never overwritten.
* A panic hook writes a rotating log in the app log folder. Paths and user directories are redacted;
  audio file names never reach the log.

## Threads

| Thread | Work |
|---|---|
| UI (WebView2) | rendering, input |
| Tauri / controller | commands, graph construction, presets |
| `decoder` | file I/O, decode, resample (one per loaded track) |
| `wasapi-render` | the real-time path |
| `wasapi-notify` | endpoint change notifications (COM) |
| `diagnostics` | drains each thread's event ring, aggregates, writes reports (never touched by the render thread) |
| `graph-compiler` | validates, builds and publishes graphs for the graph engine; frees retired graphs |
| `status-poller` | ~30 Hz telemetry: state, meters, orbit phase |
| export worker | offline render + write + validate (cancellable) |
