# Vyomdhvani

**A spatial-audio workstation for sound designers and engineers.** Developed by **Deadserpent Studios**.

Import local audio, play it, process it with measurable DSP, compare against the original, and export it. Nothing leaves
your machine: no account, no cloud, no telemetry.

* **Playback** of WAV, FLAC, MP3, AAC / M4A, OGG Vorbis (format detected from content) through WASAPI shared mode, with
  honest device probing, device-change handling and a per-channel routing test.
* **Spatial processing:** 8D orbit (stereo pan), stereo to 5.1 / 7.1 upmix, **HRTF orbit** (full 360 degrees) and
  **virtual 5.1/7.1 headphones** where every speaker is its own HRTF source (Steam Audio 4.8.1).
* **Output stage:** 10-band parametric EQ, bass management, gain, and a **true-peak** limiter that holds the ceiling in dBTP.
* **Export:** WAV (16/24/32 PCM, float32) and FLAC (16/24), batch with progress and cancel, validated before they are kept.
* **Measurements, not marketing:** source RMS / peak / true peak / correlation, live meters and gain reduction, negotiated
  format and latency, the real signal path stage by stage.

"8D" is an effect label, not an eight-channel format. An upmix is an upmix: it cannot recover discrete surround channels.
The app says so.

## Layout

```
app/src-tauri/   Tauri 2 host (Rust)          frontend/   React + TypeScript UI
crates/          the audio engine, one crate per concern (see docs/architecture.md)
tools/           audio-lab (headless harness: inspect, render, play, probe, benchmark, soak), gen_licenses.py
vendor/          Steam Audio SDK headers (the licensed phonon.dll is supplied separately, never committed)
docs/            architecture, DSP algorithms and measurements, device compatibility, test plan, third-party notices
```

## Build

Requirements: Windows 11 x64, Rust (stable), Node 24, the MSVC build tools, WebView2 (present on Windows 11).

```
cd frontend && npm ci && cd ..
cd app && npm ci && npx tauri dev          # run
cd app && npm run build                    # installer, bundles phonon.dll (fails if it is missing)
cd app && npm run build:no-hrtf            # installer without HRTF; needs no licensed binary
```

HRTF modes need `phonon.dll` from the Steam Audio 4.8.1 SDK in `vendor/steam-audio/lib/windows-x64/` (or next to the executable). Without
it they are disabled with the reason shown; everything else works. Review the SDK's licence agreement before distributing a build.

Open a file directly: `vyomdhvani-app.exe "song.flac"` (also the target of Open With).

## Quality gates

See `docs/test-plan.md`. In short: `cargo test --workspace`, `npm test`, `python tools/gen_licenses.py`, and for releases the strict
run with `VYOM_REQUIRE_SDK=1` and `VYOM_REQUIRE_TEST_AUDIO=1`.

## Status

Verified on real hardware (laptop speakers and Bluetooth headphones) with real music. Not yet verified: physical 5.1/7.1
speaker routing, a 2-hour soak, Windows 10, signed installers. See `docs/device-compatibility.md`.

(c) 2026 Deadserpent Studios. All rights reserved. Third-party notices: `docs/third-party-notices.md`.
