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
audio-graph                              the one DSP graph used by live playback AND offline export
audio-dsp · audio-upmix · audio-spatial  EQ, true-peak limiter, LR4 crossover, 5.1/7.1 upmix, bass management, orbit
audio-hrtf                               Steam Audio 4.8.1 (runtime-loaded): HRTF orbit, virtual speakers
audio-resample · audio-decode · audio-export   sinc SRC, Symphonia decode/seek, WAV + FLAC writers
audio-output-wasapi                      endpoints, format negotiation, event-driven render, change notifications
audio-types · audio-diagnostics          shared types; test signals and metrics (RMS, true peak, correlation)
```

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
| `status-poller` | ~30 Hz telemetry: state, meters, orbit phase |
| export worker | offline render + write + validate (cancellable) |
