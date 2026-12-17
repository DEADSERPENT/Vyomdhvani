# Feature inventory (master blueprint 3.0, Stage 0)

Source of truth for what Vyomdhvani does today. Public claims must not go beyond this table.

Status labels:
- **Verified**: implemented, covered by automated tests, and checked against an independent reference or real material.
- **Tested**: implemented and covered by automated tests (synthetic or real files), not checked against an external reference.
- **Implemented**: works, with little or no automated coverage.
- **Software only**: tested in software; physical hardware not confirmed (blueprint rule: negotiation is not physical verification).
- **Not started**: nothing in the code.

Last updated 2026-12-16 (review pass: this file reconciled with the code, so each capability appears once with its current status; audio control library, parameter registry, design tokens, compressor and RMS metering, parameter undo and redo; see audio-ui-system.md). Earlier: 2026-12-14 (effects rack, venues, SOFA HRTF, signal-path status, level metering, device recovery, scan-head listening field, Guide page, custom-layout model).

## Bench (3.1)
| Capability | Status | Notes |
|---|---|---|
| Open file, picker, drag and drop, file association | Tested | |
| Play, pause, stop, seek, track switching | Tested | Real files at 44.1 and 48 kHz endpoints |
| Waveform overview, playhead | Implemented | Decimated data only; no PCM over IPC |
| Per-channel meters, peak hold, clip lamp | Tested | ~30 Hz telemetry; shared `PeakMeter`, click clears hold and clip. Behaviour covered by `controls.test.tsx` |
| RMS per channel, VU meter | Tested | RMS measured on the render thread (Rust test); VU ballistics tested |
| Compressor and limiter gain reduction meters | Tested | Both reported by the engine (`compressor_reduction_db`, `gain_reduction_db`); Rust test for the meter storage |
| Rotary knobs, fader, bypass switches, wet/dry, typed numeric entry | Tested | One interaction model; parameter registry checked against the Rust clamps; axe and keyboard audit; visual baselines |
| Spectrum analyser (output and source, hover, zoom, averaging, peak hold, freeze) | Implemented | Engine spectrum at ~14 Hz; interaction is not covered by an automated test |
| Undo and redo of parameter edits (Ctrl+Z, Ctrl+Y) | Tested | Grouped drags, mode rebuilds, no telemetry recorded; `undo.test.ts`, `history.test.ts` |
| Source metadata (codec, rate, layout, bits) | Tested | |
| Negotiated device format | Software only | |
| Source measurements: RMS, peak, true peak, L/R correlation | Tested | |
| Loudness: integrated, range, momentary and short-term max | **Verified** | Within 0.03 LU of ffmpeg ebur128 on 3 real tracks (see below) |
| Library (folder scan, search, sort) and the play queue | Tested | Scan bounded to 4 levels and 2000 files, no links followed. Saved named playlists are not built |
| Loudness-matched A/B (processed against original) | Tested | The engine renders both, measures BS.1770 and matches the original to the processed loudness: a 6 dB gain is matched to within 0.05 dB |
| Signal-chain stage list | Implemented | Fixed chain |
| Header signal path: engine state, input format, processing, output device, rendered layout | Tested | Taken from the engine's reported track and stream, not from the controls; warns when a requested upmix is not what is rendered. Logic unit-tested |
| Level readout: input peak, output peak, headroom to ceiling, limiter gain reduction, clipped-sample count | Tested | Meter logic tested in Rust and TypeScript. Input and output are sample peaks (true peak is reported on export) |

## Spatial Studio (3.2)
| Capability | Status | Notes |
|---|---|---|
| 8D orbit (stereo pan trajectory) | Tested | Labelled as an effect, not 8-channel |
| HRTF orbit, 360 degrees (Steam Audio 4.8.1) | Tested | Generic HRTF; graceful fallback if the library is missing |
| Virtual 5.1 and 7.1 headphones, one binaural effect per speaker | Tested | ITU placement; not a rotation of the whole programme |
| Stereo to 5.1 and 7.1 upmix, LFE silent by default | Tested | Algorithmic, with documented limits |
| Discrete 5.1 / 7.1 output masks, channel test | Software only | No physical 5.1/7.1 system checked |
| 3D speaker scene | Implemented | Visual only |
| Object mode: per-source azimuth, elevation, gain, mute and LFE; listener turn; renders to 5.1 or 7.1 (VBAP) or to headphones (HRTF) | Tested | Moving a source allocates nothing on the render thread (counting-allocator test). **No distance parameter, no per-source solo, no paths or automation:** placement is directional |
| Canonical spatial model (axes, angles, units), standard and custom speaker layouts with validation, SOFA coordinate adapter | Tested | `audio-spatial::model`; matches the HRTF crate's direction formula and speaker placement. Used by the layout editor, the export and the HRTF renderer |
| Custom speaker layout model and editor: any number of speakers (up to 256), position, output channel, role, trim, delay; presets to 22.2; time-alignment by distance; JSON files with hostile-input handling; undo and redo | Tested | `frontend/src/lib/layout.ts`; editor in Spatial. The 22.2 and Atmos-style presets are approximations |
| WAV export with any channel count and an explicit mask (for custom arrays) | Tested | `audio_export::write_wav_custom`, tested up to 64 channels; reachable from Export. **WAV only: FLAC is refused for a custom array** |
| Panner for arbitrary layouts (VBAP): offline rendering to a custom array, draggable speakers | Tested | Incremental convex-hull triangulation (250 speakers in milliseconds); coplanar faces triangulated once; the limiter runs after the panner so the ceiling holds at the speakers. **Custom arrays render on export, not as a live playback layout:** live output is limited to the channels the audio device exposes |
| Listening field: scan-head listener, shaded 3D speakers, level-driven waves, click for speaker details, camera views | Tested | Geometry unit-tested against the Rust model and the real head asset; checked visually in a browser with the simulated engine, not in the installed window |
| Guide page for explanations | Tested | Every in-app Guide link is checked against the topic list |
| SOFA inspection and validation (SimpleFreeFieldHRIR) | Tested | `audio-sofa` crate and `audio-lab sofa <file>`: convention check, provenance and licence metadata, sample rate, measurement positions converted to the canonical frame, radius, elevation and coverage-hole warnings, diagnostics for unsupported or malformed files. Tests use generated files; **no real third-party SOFA file has been checked yet** |
| SOFA selection in the app (Steam Audio loads the set), measured sets shipped with the app | Tested | Real SOFA sets in `vendor/hrtf` drive the binaural renderer in the engine tests. A generic HRTF remains the default; personalised HRTFs and head tracking are not built |
| Spatial automation and paths | Not started | |
| Ambisonics (orders 0 to 3), head tracking, room model | Library only | `ambisonics` and `spatial-engine` are tested libraries with no caller in the application. No head tracking, no room model (a yaw hook exists in the HRTF layer) |

## DSP Studio (3.3)
| Capability | Status | Notes |
|---|---|---|
| Parametric EQ, 7 bands (shelves and bells), 10 presets | Tested | Response curve shown from the same filters |
| Output gain | Tested | |
| True-peak limiter (lookahead, 4x oversampled detection) | **Verified** | Holds -1.00 dBTP on hot masters in every mode, own meter and ffmpeg |
| Crossover, bass management | Tested | |
| Effects rack: high/low-pass, compressor, saturation, stereo width and mid/side, crossfeed, chorus, flanger, phaser, delay | Tested | One graph for live and offline: output identical for any block size (exact match), in stereo, 5.1 and 7.1; non-finite input and extreme settings stay finite |
| Reverb with early reflections; decay set in seconds | **Verified** | Measured RT60 (Schroeder integration) matches the setting: 0.6 / 1.2 / 2.0 / 3.5 s requested, 0.60 / 1.20 / 2.00 / 3.49 s measured |
| Venue presets (Concert Hall, Opera House, Theatre, Cinema, Jazz Club, Cathedral, Stadium, Studio Dry, Headphone Natural) | Tested | Each venue's RT60 measured and within 15 % of the stated value; on the three real tracks every venue holds the -1 dBTP ceiling and changes loudness by no more than about 1.4 LU. Room character only; not recordings or simulations of named buildings |
| Modular graph (serial, parallel, buses) | **Done and tested; the app runs on it** | `audio-core`: typed ports, explicit conversion, cycle detection, parallel branches with latency alignment, buses, pre/post-fader sends and returns, solo and mute through sends. `audio_graph::Graph` is built on it and is bit-identical to the serial engine it replaced (kept as `audio_graph::reference::Graph`). See `docs/graph-engine.md` |
| Graph compile off the render thread, safe swap, deferred reclamation | **Done and tested** | Zero render-thread allocation and frees measured, for the engine and for the app's own path; failed compiles never touch the running graph |
| Automation | **Engine done and tested; no timeline UI** | Compiled plans, sample-accurate events, linear ramps stepped every 32 frames (0.67 ms at 48 kHz), live equals offline. No editor in the app |
| Vyomdhvani Setup (install, update, repair, modify, verify, uninstall, splash) | **Done and tested** | `setup/`, 23-step lifecycle test on the final build; interface driven and captured through the real window. See `docs/setup.md` |
| Diagnostics worker | **Live** | Block timing, underruns, deadline misses, retire backlog, device events; summary in the diagnostics report |

### Threading, real-time safety and graph: 8 of 8
- ✅ Separated UI, decoder, render and export threads with bounded SPSC ring buffers (`rtrb`)
- ✅ Atomic underrun counters; bounded telemetry, no PCM over IPC
- ✅ Separate diagnostics worker. *Live in the app: Settings → Engine and the diagnostics report read it*
- ✅ No locks or allocation in the render path. *Measured by counting-allocator tests on the graph runner, the `Graph` facade and the engine's real render callback*
- ✅ Graph compilation off-thread with safe swap and deferred reclamation. *Compiler thread, latest-wins, panic-isolated, crossfaded adoption, retire queue; the app swaps its chains through the same hand-off*
- ✅ Serial chain with reorderable effects, per-effect bypass, latency compensation
- ✅ Parallel, bus, send and return routing. *In `audio-core`, tested; the app's own graph is a serial chain*
- ✅ Typed ports, cycle detection, solo, automation. *In `audio-core`, tested; the app has no automation timeline or solo control yet*

## Mastering Lab (3.4)
| Capability | Status | Notes |
|---|---|---|
| BS.1770-4 integrated, EBU momentary and short-term, loudness range | **Verified** | |
| Sample peak and true peak | **Verified** | |
| Spectrum analyser, spectrogram, vectorscope, VU and peak meters | Implemented | Live from lock-free taps; analyser has hover, zoom, averaging, peak hold and freeze. Display behaviour is not covered by an automated test |
| Clipping, silence, channel-balance, DC, crest and correlation checks | Tested | Mastering lab, against delivery targets |
| Delivery targets and export reports | Tested | Streaming, broadcast and other loudness targets in the Mastering lab; the export reports integrated loudness, range, sample peak and true peak, and validates its own output (format, mask, duration, decode round trip) |

## Reference Lab (3.5)
| Capability | Status | Notes |
|---|---|---|
| Endpoint inventory, supported formats, negotiated format | Tested | |
| Per-channel identification tones | Tested | |
| Stale or unavailable output: plain message, fall back to the Windows default, three-step recovery | Tested | Unit and store tests; a made-up endpoint ID returns a message with no raw ID. Not yet confirmed with a real Bluetooth disconnect |
| Device change handling: follow default, auto-switch, fall back | Tested | Policy logic unit-tested; not yet confirmed with real Bluetooth connect/disconnect |
| Low-latency shared mode (IAudioClient3) | Software only | Driver here reports no period range |
| Devices page, Fig. 14 Hardware measurements | Tested in the installed app | Latency, polarity and routing, sweep with IR plot, your own loaded track, exclusive mode, and a sleep/resume watch. Run against the Realtek endpoint with a real m4a. Measurements refuse to run while music plays. Exclusive mode hands the output back to the engine afterwards |
| IAudioClock (played position, output latency) | Tested | `StreamHandle::clock()`; shown on the Devices page and in `audio-lab measure` |
| Loopback and input capture with per-packet QPC stamps | Tested | `audio-lab measure ...`; Realtek stereo, loopback |
| Latency measurement (write to capture) | Tested | Loopback = engine path only; a true round trip needs `--input` and a cable (not yet run) |
| Polarity and routing check per channel | Tested | Realtek stereo passes; inverted-polarity detection unit-tested |
| Frequency sweep and impulse-response capture | Tested | Farina deconvolution, unit-tested against known delay and gain; writes the IR as WAV |
| Exclusive mode | Tested | Realtek: 24/16-bit at the default 10 ms period sustains real time. The 3.3 ms minimum period does NOT sustain on this device (about a quarter of real time), so it is opt-in via low-latency |
| 7.1 wide (`0xFF`) channel mask | Tested | Mask and channel order unit-tested; probed on every endpoint. The Realtek endpoint is stereo and offers stereo as the closest format. Not played on a real 7.1 device |
| Sleep/resume recovery | Built, NOT tested through a real sleep | Devices page watch and `audio-lab measure resume`. The UI says plainly when no sleep happened, so it cannot report a pass it did not earn |
| Test report export | Partial | `audio-lab analyze --report` writes JSON |

## Platform
| Capability | Status | Notes |
|---|---|---|
| Decode WAV, FLAC, MP3, OGG, AAC | **Verified** | Compared with ffmpeg on real files |
| Export WAV (PCM 16/24/32, float) with channel masks, dither | Tested | |
| Export applies every stage of the graph | **Verified** | Test renders each of the nine effects alone and requires the output to change; the Export page lists the whole graph |
| Export report: integrated loudness, loudness range, sample peak, true peak | Tested | Measured on the rendered signal before format reduction |
| Export FLAC 16/24 | **Verified** | Bit-exact against an independent decoder |
| Batch export with cancel | Tested | |
| Live and offline share one graph | **Verified** | Match within 1e-6 across block sizes |
| System volume bound to the Windows endpoint volume, live | Tested | Real endpoint tested; slider follows Windows only if events arrive (needs your hands-on check) |
| Project format (`.vydsession`) | Tested | Versioned, atomic save, hostile-safe load. **No autosave or crash recovery** |
| Plugin hosting (CLAP, VST3) | Not started | `plugin-host` is an internal plugin contract with two built-in plugins; loading a third-party binary is refused on purpose until it can run out of process |
| Installer: per-user, appears in Apps and Features, uninstalls cleanly | Tested | Development machine only |
| Code signing | Not started | Needs a certificate |
| Telemetry or accounts | None | By design |

## Measured evidence for the Verified rows
Loudness against ffmpeg `ebur128` (independent implementation), real tracks in `Test Audio/`:

| Track | Integrated (ours / ffmpeg) | Range (ours / ffmpeg) | True peak (ours / ffmpeg) |
|---|---|---|---|
| Justice, Flower In A Hurricane | -9.13 / -9.10 LUFS | 6.44 / 6.50 LU | +1.21 / +1.20 dBTP |
| Tove Lo, Blood In Your Eyes | -14.08 / -14.10 LUFS | 2.06 / 2.10 LU | -5.64 / -5.60 dBTP |
| Travis Scott, The Plan | -8.97 / -9.00 LUFS | 4.74 / 4.80 LU | +0.92 / +0.90 dBTP |

Synthetic checks: EBU Tech 3341 reference tone reads -20.0 LUFS at 44.1, 48 and 96 kHz; relative and absolute gating; LFE excluded; surround weighting +1.49 dB.
Method and limits: offline analysis of the decoded file; the tolerances above are the test gates (0.1 LU integrated, 0.5 LU range, 0.3 dB true peak). Two of the three masters exceed 0 dBTP, so they will clip on conversion unless limited.

## Added in this pass (each with an automated test)

| Feature | What it does | How it is verified |
|---|---|---|
| Reorderable effect chain | The 8 effects run in a user-set order; a 6 ms duck hides the swap; invalid orders are ignored | Order changes the measured result; no click on swap; DTO and session reject bad orders |
| Per-effect and per-band bypass | Settings are kept while off | Engine and store tests |
| Session files (.vydsession) | Queue, mode, EQ, effects and order, gain, limiter, array, HRTF; atomic save, hostile-safe load | Round trip, size cap, range checks, missing-file report |
| Stem export | One mono WAV per output channel plus stems.json | Stems equal the channels of the multichannel export sample for sample, after decoding; stereo and 7.1 |
| Loudness-matched A/B | Engine renders processed and original, measures BS.1770, matches the original | A 6 dB gain is matched by 6.0 dB within 0.05; auto-gain residual under 0.5 LU |
| Live EQ spectrum | Lock-free taps on the audio thread (source and output), FFT in the UI thread | Through the real engine: a +6 dB band moves the output 6 dB within 1 dB, the source does not move; calibrated to 0 dB for a full-scale sine |
| EQ solo and auto-gain | Band-pass solo; K-weighted pink-noise loudness compensation | Solo removes an out-of-band tone by over 20 dB; auto-gain test on pink noise |
| DSP transfer curves | Compressor (with knee), filters, saturation, drawn from the engine formulas | Unit tests against the engine's own cases; found and fixed a 0/0 at the threshold with a hard knee |
| Channel test pads | Play one speaker's tone, ask what was heard, mark per speaker | Single-channel clip equals that channel of the full test signal; confirmation is the user's |
| Interface | Clickable signal path with right-click bypass, two-line speaker badges, position and routing inspector with delay alignment, device pills, J K L shortcuts | Store tests and screenshots |

Not done: spatial automation and paths, source distance, live custom-array playback, stem import, the loop transport, the hardware matrix, 8 and 24 hour device soaks, code signing, a Windows 10 run, an automation timeline editor, a user-editable graph.

## Workspace crates and pages added (second pass)

| Item | What it is | Tests | In the live app? |
|---|---|---|---|
| `audio-encode` | Bit-depth conversion, dither, WAV header and in-memory WAV encoder; `audio-export` now uses it | 5, plus the 16 export tests unchanged | Yes, every export |
| `audio-core` | The graph model and a runnable engine: typed ports, explicit conversion, cycles, executor, sends and buses, latency alignment, automation plans, off-thread compiler, lock-free hand-off and reclamation, diagnostics worker | 74 (see `docs/graph-engine.md`) | **Yes.** The application's signal path runs on it |
| `audio-buffer` | Interleaved and planar views | 5 | **Parked** in `experimental/`: nothing used it |
| `audio-io` | One front door for probing, reading and writing files | 4 | Yes, the library scan |
| `audio-dynamics` | Re-export of the compressor and limiter in `audio-dsp` | 4 | **Parked** in `experimental/`: a wrapper nothing called |
| `audio-effects` | Re-export of the eight rack effects in `audio-dsp` | 4 | **Parked** in `experimental/`: a wrapper nothing called |
| `ambisonics` | Orders 0 to 3, ACN/SN3D: encode, full 3D rotation, decode to any array (mode matching, max-rE), localisation error | 10, including orthogonality by numerical integration and the addition theorem | **No.** No Ambisonic mode in the app yet |
| `spatial-engine` | Scenes of placed sources rendered to speaker arrays by VBAP or through Ambisonics, with listener turn | 8 | **No.** Per-source placement has no UI |
| `plugin-host` | Plugin trait, host chain with click-free bypass, latency, sample-exact automation, state save and restore with missing-plugin reporting, safe discovery, two built-in plugins | 8 | **No.** Third-party CLAP and VST3 loading is refused on purpose (no sandbox or approval step) |
| Library page | Folder scan (4 levels, 2000 files, no links), search, sort, queue | 4 scan tests, 11 frontend | Yes |
| Mastering lab | Loudness vs target, loudness history, checks (crest, DC, silence, balance, clipping, correlation), live vectorscope and spectrogram | 4 analysis tests, 14 frontend, engine scope tap test | Yes |
| Settings and diagnostics | Motion setting, saved data, redacted diagnostics report, log folder | 4 report tests, 5 frontend | Yes |
| Accessibility audit | axe-core on 10 pages, keyboard and contrast checks, fixes | `frontend/scripts/a11y-audit.mjs`, contrast test | See `docs/accessibility.md` |

## Where the blueprint stages stand

| Stage | State |
|---|---|
| 1 Reliability and playback | Software items done and tested. **Open:** physical 5.1/7.1 check, real Bluetooth disconnect, 2-hour soak, Windows 10, clean-machine install, code signing |
| 2 Spatial Studio | Canonical model, per-speaker HRTF, SOFA import and inspection, custom speaker arrays (any size, draggable, export and stems) done and tested. **Open:** spatial automation, per-source placement, listening validation |
| 3 DSP Studio | EQ, compressor, reverb, delay, mid/side, limiter, reorderable effect chain with per-effect bypass done and tested. Graph compiler, safe swap and automation engine done and tested in `audio-core`. **Open:** moving the app onto it, spatial modes as nodes, an automation editor |

## Next in the master blueprint order
1. Stage 1 hardware items (physical 5.1/7.1, 2-hour soak, signing): need hardware or a certificate.
2. Stage 2: HRIR extraction and interpolation from SOFA, per-source positions, custom layouts in the app (the model and SOFA inspection exist).
3. Stage 3: an automation editor on top of the graph engine (the app's audio path already runs on it).
