# v2 blueprint conformance

Audit of `spatial_audio_studio_v2_technical_blueprint.md` against the code. Status values:
**Done** = implemented and covered by an automated test or a measured result; **Done (manual)** = implemented, needs a person or hardware to confirm; **Open** = not done, with the reason.

Last audited: 2026-12-14.

## Functional requirements

| ID | Requirement | Status | Evidence |
|---|---|---|---|
| FR-001 | Import by picker and drag-and-drop | Done | `onDragDropEvent` in `audioBridge.ts`, native dialog, file-association launch argument; invalid files return an error, not a crash |
| FR-002 | WAV, FLAC, MP3, OGG Vorbis, AAC-LC | Done | `audio-decode`; decoder compared with ffmpeg on the real tracks (`real_audio.rs`). One test file is AAC with an `.mp3` name and decodes correctly |
| FR-003 | Metadata and source layout shown | Done | Track panel / `inspect` |
| FR-004 | Play, pause, stop, seek, volume, track switching | Done | `engine.rs`, `real_audio.rs` (rapid switching, seek on every file at 44.1 and 48 kHz) |
| FR-005 | Bypass, level matched | Done | Bypass sample-identical test |
| FR-006 | 8D orbit | Done | `audio-spatial`; no-click parameter smoothing tests |
| FR-007 | HRTF binaural | Done | Steam Audio 4.8.1 via `audio-hrtf`; needs `phonon.dll` (bundled) |
| FR-008 | Stereo → 5.1 upmix | Done | `audio-upmix` tests; real-music run |
| FR-009 | Discrete 5.1 WASAPI output | Done (manual) | Mask and routing tested in software; needs a 6-channel endpoint to hear |
| FR-010 | Device discovery and probing | Done | `device list/probe`, Devices page |
| FR-011 | Real-time parameter updates | Done | Command queue, smoothing, no render-thread allocation |
| FR-012 | WAV export | Done | PCM16/24/32 and float32, extensible header and mask; independent decoder round trip |
| FR-013 | Diagnostics and channel test | Done | `channel-test`, app channel test, per-channel tones |
| FR-014 | Recovery on device removal | Done (manual) | Watcher, fallback to default, output policy (8 unit tests); needs a real disconnect to confirm |
| FR-015 | 7.1 output and upmix | Done | 5.1/7.1 choice in the app; engine, export (mask `0x63F`) and real-music tests |
| FR-016 | FLAC export | Done | `flacenc` behind the export abstraction; bit-exact against an independent Symphonia decode |
| FR-017 | Exclusive-mode WASAPI | Open (by design) | Blueprint makes it optional "only if a requirement remains after IAudioClient3 testing". Shared mode with the `IAudioClient3` low-latency path is implemented; no exclusive mode |
| FR-018 | Batch export | Done | Queue, cancel, per-file errors, output validation |
| FR-019 | Custom HRTF/SOFA import | Open (P2) | Future work, Milestone 8 |
| FR-020 | Head tracking | Open (P2) | A yaw hook exists in the HRTF layer; no sensor input |
| FR-021 | Windows Sonic object output | Open (P2) | Research item |

Beyond the blueprint: system-volume binding, output auto-switching/following, true-peak limiter, parametric EQ, presets.

## Test harness (section 10)

| Item | Status |
|---|---|
| CLI: inspect, decode `--raw-f32`, render, device list/probe, channel-test, signal generate, analyze `--report`, benchmark | Done (`audio-lab`; plus play, soak, volume) |
| Fixtures: silence, impulse, sine, log sweep, white and pink noise, phase-inverted | Done |
| Fixtures: hard-left, hard-right, identical-L/R mono, near-clipped | Done (added in this audit: `signal generate --kind hard-left\|hard-right\|mono\|clipped`) |
| Fixture: long 44.1 and 48 kHz programme | Done (real tracks, both endpoint rates) |
| Channel identification tones (400/500/600/80/700/800/900/1000 Hz) | Done |
| Metrics: RMS, peak, crest, true peak, correlation, DC, NaN/Inf, underruns | Done |
| Listening tests (blinded A/B) | Open: needs people |

## Definition of done (section 15)

| Item | Status |
|---|---|
| Imports and decodes all P0 formats | Done |
| Stable shared-mode WASAPI stereo | Done |
| Bypass, 8D, HRTF binaural, virtual 5.1 (and 7.1) | Done |
| Upmix to six-channel 5.1 PCM; send to endpoint | Done / Done (manual) |
| Displays negotiated endpoint format and layout | Done |
| Channel test covers all six 5.1 channels | Done |
| LFE silent by default; bass management separate | Done |
| Validated WAV PCM and float export | Done |
| Live and offline match | Done (within 1e-6 across block sizes) |
| No render-thread allocation, file I/O, blocking lock, synchronous log | Done by design and review; allocation is not instrumented at run time |
| Device removal and reconnect without crash | Done (manual hardware confirmation pending) |
| **Two-hour soak test** | **Open**: the soak tool exists and short runs pass. A 2-hour attempt was stopped at 3 min (0 underruns, then `device lost` while an installer test ran on the same machine, and the owner chose to defer it). Not a valid result either way |
| DSP regression fixtures and reports | Done |
| Licence and redistribution notices | Done (`NOTICE.md`, third-party notices). Steam Audio licence terms should be reviewed by the owner before distribution |
| Install/uninstall | Done on the development machine (Windows 11, silent NSIS, default location): installs with publisher Deadserpent Studios, Start Menu shortcut, `phonon.dll` and licence files; installed app launches and stays running; uninstall removes the files, registry entry and shortcut. **Still open:** the same on a separate clean Windows 11 machine |

## Open items that cannot be closed from this machine

- 2-hour soak on reference hardware (deferred by the owner).
- Install and uninstall on a separate clean Windows 11 machine; Windows 10 check.
- Physical 5.1 and 7.1 speaker or receiver verification.
- `IAudioClient3` low-latency behaviour on a driver that reports a real period range (the test machine's driver reports min = default).
- Code signing certificate.
- Blinded listening tests.
- Exclusive mode, SOFA import, head tracking, Windows Sonic (optional or P2 in the blueprint).
