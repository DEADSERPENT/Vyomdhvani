# VYOMDHVANI
## Product Strategy & Technical Architecture — Master Blueprint 3.0

**Direction:** Hybrid professional audio platform with spatial audio as its primary differentiator  
**Platform:** Windows 10/11 x64  
**Stack:** Rust audio engine + Tauri 2 + React + TypeScript  
**Owner:** Deadserpent Studios

## 1. Executive definition

Vyomdhvani is a local-first professional audio engineering platform combining:
1. Spatial audio authoring and rendering.
2. Audio processing, mixing and mastering.
3. Sound design and effects.
4. Technical measurement, routing and validation.
5. High-quality local playback and deterministic export.

Its differentiator is **spatial audio that is controllable, measurable and reproducible**. It is not merely an 8D player, an AI enhancer or a general-purpose DAW replacement.

**Product promise:** Design, process, position, measure and render sound with professional control.

Principles:
- Audio correctness before visual spectacle.
- Spatial displays reflect actual DSP state.
- Every processor has documented parameters and measurable behaviour.
- Live and offline rendering share processing implementations.
- Real-time processing is isolated from UI, disk I/O and blocking work.
- Local operation is the default; no account, cloud or telemetry is required.
- Hardware negotiation is not represented as physical speaker verification.
- Non-destructive workflows and reproducible exports.
- Claims distinguish implemented, tested and physically verified capabilities.
- Never claim Dolby certification, Atmos compatibility, lossless enhancement or personalised HRTF without substantiation and appropriate licensing.

## 2. Market and positioning

### Initial customers
- Spatial-audio enthusiasts.
- Independent sound designers and game-audio creators.
- Music producers needing spatial rendering and technical analysis.
- Audio engineers who value local processing and transparent signal paths.

### Later customers
- Film and post-production professionals.
- Immersive installation and interactive-media studios.
- Research and education teams.
- Hardware manufacturers and specialist integrators.

Do not initially promise to replace Pro Tools, Nuendo, Reaper, Cubase or Ableton. They have mature editing, collaboration, plugin and media workflows. Vyomdhvani should first own a narrower workflow: **spatial audio plus transparent DSP and measurement**.

### Differentiation
1. Inspectable signal path, routing, latency and output format.
2. Independent virtual speaker/object source model.
3. Reproducible live/offline processing.
4. Honest hardware capability and routing reports.
5. Local-first operation.
6. Export reports with settings, measurements and validation.

## 3. Five integrated workspaces

### 3.1 Bench — playback and signal inspection
- Library, file browser, drag/drop import, queue and playlists.
- Waveform overview, playhead, transport and seeking.
- Source codec/metadata.
- Source and post-processing meters.
- Signal-chain stage list.
- Channel meters and peak hold.
- Device and negotiated-format summary.
- Loudness-matched A/B.
- Clipping and underrun indicators.

Acceptance: reliable playback, safe seeking and track transitions, UI stalls never block audio, telemetry is decoupled from PCM.

### 3.2 Spatial Studio — primary differentiator
- 3D listener and speaker scene.
- Explicit stereo, 5.1 and 7.1 layouts; custom layouts.
- Independent virtual speaker sources.
- Binaural headphone rendering.
- HRTF selection and SOFA import.
- Source azimuth, elevation, distance and orientation.
- Room/listener orientation.
- Spatial automation and movement paths.
- Per-source gain, mute, solo and contribution meter.
- LFE/bass-management policy.
- Binaural preview and discrete multichannel output.
- Speaker identity tests and spatial render report.

The scene must use the same canonical spatial state as the renderer. Never derive position only from elapsed playback time if seek, automation or transport can diverge.

### 3.3 DSP Studio — processing and sound design
Initial processors: parametric EQ, HP/LP filters, shelves, compressor, limiter, stereo width, mid/side, delay, chorus, flanger, phaser, algorithmic/convolution reverb, saturation, crossfeed.

Later: dynamic EQ, multiband compression, transient shaping, de-essing, exciter, frequency shifting, parallel processing and send/return buses.

Every processor needs documented units/ranges, latency, channel rules, state serialization, reset behaviour, automation and numerical tests.

### 3.4 Mastering Lab — measurement and delivery
- Integrated, short-term and momentary loudness.
- Loudness range.
- Sample peak and true peak.
- Spectrum and spectrogram.
- Stereo vectorscope and phase correlation.
- RMS and crest factor.
- Clipping, silence and channel-balance detection.
- Loudness-matched A/B.
- Delivery profiles, export validation and technical reports.

Use current ITU-R BS.1770 and EBU guidance. Do not hard-code one target as universally correct: broadcast, streaming, cinema, music and personal listening differ.

### 3.5 Reference Lab — engineering and calibration
- Endpoint inventory and supported-format enumeration.
- Negotiated format, channel mask and stream mode.
- Loopback capture.
- Per-channel identification tones.
- Latency and round-trip measurement.
- Device change/reconnect logs.
- Impulse-response capture and frequency sweeps.
- Speaker polarity and channel mapping verification.
- Test report export.

Distinguish: endpoint advertises format; API accepts format; stream opens; loopback observes signal; physical output is verified.

## 4. Technical architecture

```text
React + TypeScript UI
  Bench | Spatial | DSP | Mastering | Reference
  Canvas meters/waveforms | Three.js spatial scene
                |
       Typed Tauri commands/events
                |
Tauri 2 Host: lifecycle, permissions, settings, files
                |
Rust Application Core:
project model | graph coordinator | device manager
export coordinator | presets | telemetry snapshots
        /                         \
Real-time Audio Runtime       Offline Render Runtime
decoder/callback/buffers       block scheduler/export
        \                         /
        Shared DSP + Spatial Engine
graph | filters | dynamics | effects | HRTF | routing
meters | channel maps | latency | automation
                |
Decode | Windows Audio I/O | Encode | File System
```

### Control plane
Ordinary application threads handle UI commands, project editing, graph compilation, device enumeration, file selection, preset loading, export setup, telemetry aggregation and logging.

### Audio data plane
The callback/dedicated real-time thread reads prepared buffers, executes the prepared graph, applies queued automation, updates bounded telemetry and writes output.

Never allocate/deallocate, block on mutexes, access files/network, call Tauri, log synchronously, wait for UI/device enumeration or compile a graph in the callback. Work must be bounded with a documented deadline budget.

### Rust workspace boundaries
Preserve existing crates and split only at stable dependency/ownership boundaries. Suggested logical modules:
- `audio-types`
- `audio-io`
- `audio-decode`
- `audio-encode`
- `audio-core`
- `audio-graph`
- `audio-dsp`
- `audio-dynamics`
- `audio-effects`
- `spatial-engine`
- `hrtf-sofa`
- `ambisonics`
- `windows-audio`
- `audio-analysis`
- `audio-export`
- `project-format`
- `plugin-host`
- `diagnostics`

Important shared types: `SampleFormat`, `ChannelLayout`, `SpeakerPosition`, `AudioBlock`, `ProcessConfig`, `NodeId`, `PortId`, `GraphSnapshot`, `AutomationEvent`, `LatencySamples`, `DeviceFormat`, `RenderReport`, `MeasurementSnapshot`.

Use explicit channel layouts, not only channel counts. Eight channels do not identify whether a stream is 7.1 surround, 7.1 wide or custom.

## 5. Modular audio graph

Move from a fixed chain to a prepared directed graph supporting serial, parallel and bus processing.

```text
Source
  ├── EQ ── Compressor ───────────┐
  ├── Reverb Send ── Reverb Return ├── Master
  └── Spatial Sources ────────────┘
                                     |
                            Meter → Limiter → Output
```

Requirements:
- Typed ports and layout compatibility.
- Validation and cycle detection.
- Explicit feedback nodes if feedback is supported.
- Parallel branches, buses and sends.
- Bypass/mute, automation and graph snapshots.
- Latency propagation and compensation.
- Versioned serialization and deterministic compilation.

Compile and validate off-thread. Transfer an immutable prepared graph through a real-time-safe ownership strategy. Never free the old graph on the callback; defer destruction to a non-real-time thread after it is no longer referenced.

Processor contract must cover prepare, process, reset, latency, tail, state, parameter validation, bypass, in-place/out-of-place support and channel layouts. Avoid interfaces that force allocation/copies per block.

Parameter changes enter a bounded command queue. Smooth continuous controls to prevent zipper noise. Timestamp high-rate automation and define deterministic ordering.

## 6. Spatial engine

### Coordinate model
Choose and document one internal convention: axis directions, handedness, angle/distance units, listener forward/up, speaker positions and conversion boundaries. Convert to library conventions only in adapters.

### Rendering modes
**Discrete speaker output:** explicit layout mapping, per-channel gain/delay, channel identity test and independent physical routing verification.

**Binaural:** each virtual speaker/object is an independent source; apply directional HRTF/HRIR; sum left/right contributions; update relative direction from listener orientation; interpolate between measured directions; document distance, elevation, near-field and diffuse-field assumptions. Do not collapse an entire multichannel programme into one mono source and call it virtual surround.

**Ambisonics:** first-order only after source model and channel conventions stabilise; higher orders after decoder validation and performance qualification. Support encoding, rotation, decoding and binaural monitoring. Document normalization and ordering conventions.

### SOFA/HRTF
Use SOFA as an interchange path. Implement convention recognition, metadata inspection, measurement-position parsing, sample-rate handling, coordinate conversion, HRIR extraction, interpolation, provenance and licence metadata. Files may have different dimensions and measurement arrangements; reject unsupported conventions with useful diagnostics.

### Head tracking
Design a provider abstraction for sensor discovery, orientation, timestamps, calibration, recenter, smoothing, reconnect, latency and prediction. The renderer must consume orientation; it is not merely a visual rotation.

### Room model
Separate direct sound, early reflections, late reverberation, distance attenuation, air absorption, occlusion (if supported), LFE and bass management. Start with controlled models and measured impulse responses. Do not claim physically accurate simulation without evidence.

## 7. DSP roadmap

Core:
1. Gain/trim.
2. Parametric EQ and filters.
3. Compressor.
4. Limiter.
5. Stereo width and mid/side.
6. Delay and modulation.
7. Algorithmic and convolution reverb.
8. Saturation/waveshaping.
9. Crossfeed.

Advanced:
- Dynamic EQ, multiband compressor, de-esser, transient shaper, exciter, frequency shifter, parallel compression, multitap delay and spectral processing.

Every processor requires design notes, reference vectors, frequency/phase tests where relevant, impulse tests, stability tests, denormal handling, parameter-boundary tests, NaN/Inf containment, sample-rate/block-size coverage, worst-case benchmarks and listening tests. Unit tests alone do not establish mastering quality.

## 8. Mastering and analysis

Build a separate analysis subsystem with tested shared primitives:
- ITU-R BS.1770 loudness.
- EBU momentary, short-term and integrated modes.
- Loudness range.
- Sample and true peak.
- RMS and crest factor.
- Spectrum/spectrogram.
- Phase correlation and vectorscope.
- Clipping, silence and channel balance.

Document standard version, meter tolerance and oversampling. Validate with trusted test material. Loudness normalization is not mastering quality. Delivery targets are profile-specific.

## 9. Plugin and interoperability strategy

First stabilise the internal processor contract, state, parameters, layouts, latency, tails, automation, UI ownership and lifecycle.

Then:
1. Internal DSP nodes.
2. CLAP host evaluation/prototype.
3. VST3 host evaluation/prototype.
4. Production hosting only after isolation and validation.

Use current official SDKs and review current licensing, copyright and trademark requirements. A plugin is untrusted executable code. Plan scanning timeouts, binary validation, identity/version database, state backup, missing-plugin recovery, latency compensation, safe bypass and process isolation where feasible. Do not claim sandbox security until threat-modelled and tested.

## 10. Windows audio

Use a dedicated Windows Core Audio/WASAPI adapter:
- Endpoint enumeration.
- Default endpoint tracking.
- Shared mode.
- Exclusive mode only after validation.
- Format negotiation and channel masks.
- Device notifications and stream recovery.
- Loopback capture.
- Latency reporting.
- Sample-rate conversion when required.

Test device removal, sleep/resume, driver restart and default-device changes. Ordinary Bluetooth headphones should be treated as stereo unless actual endpoint/transport support proves otherwise.

For each hardware test record model, driver/OS, advertised formats, negotiated format, mode, channel mask, loopback result, physical test result and latency.

## 11. Frontend architecture

Stack:
- Tauri 2.
- React + TypeScript.
- Vite.
- CSS/Tailwind.
- Motion for purposeful transitions.
- Three.js/React Three Fiber for Spatial Studio only.
- Canvas 2D or WebGL for waveform/spectrum.
- Lucide or consistent custom icons.

Frontend modules:
```text
frontend/src/
  app/ routes/
  components/transport meters waveform device graph inspector
  workspaces/bench spatial dsp mastering reference
  visualizers/waveform spectrum spectrogram vectorscope speaker-scene
  state/ services/ types/ styles/
```

Never send PCM through Tauri IPC. Send decimated waveform data and compact telemetry snapshots. Keep meter/event rates bounded, animate locally, avoid React state updates per sample, use typed/versioned contracts, handle stale telemetry, and keep UI responsive during export/graph compilation. Support keyboard navigation, accessibility and high-DPI scaling.

Visual direction: graphite surfaces, readable contrast, one restrained signal accent, precise numeric typography, no gaming/neon motifs or decorative equalizers. 3D only when it communicates spatial state.

## 12. Project format

Create a versioned `.vydsession` format containing:
- Project version.
- Media references/optional embedded media.
- Processing graph and node parameters.
- Automation.
- Channel layouts and spatial positions.
- HRTF/SOFA references and provenance.
- Render/export configuration.
- Plugin identity/state references.
- Validation metadata.

Requirements: atomic save, autosave/recovery, schema migration, missing media/plugin resolution, deterministic loading, relative/absolute paths and no silent destructive migration. Do not embed licensed datasets or plugin binaries without redistribution rights.

## 13. Export

Stage delivery formats: WAV PCM and FLAC first. Add others only after encoder quality, metadata and licensing validation.

Requirements: sample rate/bit depth, layout/channel mask, dither on bit-depth reduction, true-peak/loudness validation, metadata policy, progress, cancellation, batch export, presets, integrity checks and processing report.

Live and offline use the same processor implementations and processing semantics, even if schedulers/block sizes differ.

## 14. Reliability, security and privacy

Reliability:
- 2-hour, 8-hour and later 24-hour soak.
- Device change/reconnect and sleep/resume.
- Malformed file and project tests.
- Memory/handle leak checks.
- Worst-case CPU tests and underrun monitoring.
- Crash recovery and installer upgrade/rollback.

Security:
- Validate projects and presets.
- Treat plugins and media parsers as attack surfaces.
- Restrict file access to selected paths.
- Avoid unsafe deserialization and secrets in logs.
- Sign releases and maintain dependency inventory/vulnerability response.

Privacy:
- No mandatory account/network for core audio.
- No telemetry by default.
- Explicit consent for optional diagnostics; redact paths and personal metadata.
- Clear privacy policy.

## 15. Testing and release gates

DSP: impulse, sine sweep, multitone, silence, DC, full-scale, phase inversion, correlated/decorrelated stereo, NaN/Inf, sample-rate and block-size matrices, independent reference comparisons.

Spatial: front/rear/left/right/above/below, symmetry, coordinate conversions, interpolation continuity, per-speaker contribution, expected linear summation, rotation invariance, head-tracking reconnect/recenter, layout/mask tests and multi-listener headphone studies.

Runtime: native playback, seek/track changes, device removal/default changes, sleep/resume, CPU stress, long playback, graph replacement, export cancellation and live/offline equivalence.

Release gates:
- **Engineering preview:** automated tests, audible native playback, no known corruption, DSP evidence.
- **Public beta:** physical 5.1 tests, extended soak, device recovery, export validation, Windows matrix, crash recovery.
- **Commercial 1.0:** installer/upgrade qualification, signing, licence audit, SBOM, documentation, privacy policy, support workflow, release notes and rollback plan; no unresolved critical/high severity defects.

Every test report records environment, build, hardware, procedure, expected/observed result and evidence. A simulated test is never physical verification.

## 16. Roadmap

### Stage 0 — Baseline and product freeze
Inventory actual features; document implemented/tested/physically verified/deferred; freeze public claims; create architecture decision records and CI.

### Stage 1 — Reliability and playback qualification
Native playback, device recovery, physical 5.1, soak tests, Windows compatibility, installer and signing.

### Stage 2 — Spatial Studio v1
Canonical spatial model, per-speaker HRTF, SOFA import, automation, custom layouts and binaural listening validation.

### Stage 3 — DSP Studio v1
Parametric EQ, dynamics, reverb/delay, stereo/mid-side, non-destructive graph and automation.

### Stage 4 — Mastering Lab
Standards-based loudness, true peak, spectrum/spectrogram, vectorscope, export profiles and reports.

### Stage 5 — Professional project workflow
Versioned sessions, autosave/recovery, batch export, migration and presets.

### Stage 6 — Advanced spatial/ecosystem
Ambisonics, head tracking, room measurement/correction, advanced routing and CLAP/VST3 after feasibility/security gates.

Do not assign dates until repository baseline, staffing and measured velocity are known. Use exit criteria, not optimistic feature deadlines.

## 17. Commercial strategy

Start with a useful free public beta or free core. Do not add accounts or subscriptions before recurring service value exists.

Possible future packaging:
- **Core:** local playback, basic DSP, supported multichannel output, basic spatial processing and measurement.
- **Studio:** full DSP graph, advanced effects, sessions, batch export and advanced mastering.
- **Spatial:** advanced HRTF/SOFA, Ambisonics, spatial automation, object/speaker routing, head tracking and room tools when validated.

Do not artificially restrict basic reliability or export. Possible revenue: perpetual licence, paid major upgrades, optional professional packs and studio support. Subscription only if ongoing value justifies it.

Go-to-market:
1. Transparent engineering demonstrations.
2. Reproducible DSP benchmark reports.
3. Closed beta with spatial creators.
4. Published supported-hardware results.
5. Tutorial projects and sample sessions.
6. Partnerships with sound designers and audio educators.
7. Structured feedback and listening studies.
8. Expand to studios after interoperability maturity.

Never publish a benchmark without method, reference, hardware and limitations.

## 18. Success metrics

Engineering:
- Underruns per playback hour.
- Worst-case processing time/deadline.
- Memory over soak.
- Device recovery success.
- Live/offline error.
- DSP regression pass rate.
- Export failure rate.
- Crash-free sessions.

Product:
- Time to first successful playback.
- Time to first binaural render.
- Project reopen success.
- Export completion.
- Workspace adoption.
- Support tickets per active user.
- User-reported spatial quality.
- Beta retention.

Do not optimise downloads alone. Measure repeat completion of real spatial and mastering workflows.

## 19. Risks

| Risk | Mitigation |
|---|---|
| Scope becomes a full DAW | Keep spatial workflow core; defer timeline-heavy production |
| Plugin host destabilises audio | Delay; isolate processes where feasible |
| HRTF varies by listener | SOFA profiles, multiple HRTFs, listening studies |
| Windows device fragmentation | Hardware matrix and recovery tests |
| Real-time glitches | Bounded callback, preallocation, profiling, soak |
| Graph swap glitches | Prepare off-thread, safe swap, deferred reclamation |
| Licensing issues | Dependency and dataset audit |
| Unsupported marketing claims | Evidence-based status labels |
| UI complexity | Five workspaces and progressive disclosure |
| Broad commercial market | Start with spatial creators and technical users |

## 20. Immediate engineering backlog

1. Produce source-of-truth feature inventory: implemented, tested, physically verified, deferred.
2. Complete native audible playback verification.
3. Complete physical 5.1 routing.
4. Implement device change/reconnect recovery.
5. Complete two-hour soak.
6. Add CI and reproducible release builds.
7. Freeze canonical spatial coordinate and channel-layout models.
8. Design graph compiler and safe graph swap.
9. Add SOFA inspection/validation as standalone milestone.
10. Implement parametric EQ end-to-end with reference tests, automation, UI and live/offline equivalence.
11. Implement standards-based loudness analysis.
12. Build versioned session schema before complex automation/plugin state.

Do not start plugin hosting, room correction and high-order Ambisonics in one milestone.

## 21. Definition of Vyomdhvani 1.0

A commercially distributable Windows application that:
- Reliably plays supported formats.
- Processes through a tested DSP graph.
- Renders stereo into validated binaural spatial output.
- Routes supported multichannel layouts to verified hardware.
- Provides spatial source controls.
- Applies a focused professional processor set.
- Measures loudness, true peak, spectrum and phase.
- Exports reproducible WAV/FLAC.
- Saves/reopens non-destructive projects.
- Recovers from audio-device changes.
- Installs/upgrades/uninstalls cleanly.
- Ships documentation, licensing notices and signed releases.
- Works locally without a cloud account.

Ambisonics, head tracking, room correction and third-party plugin hosting are follow-on capabilities unless already implemented and fully validated.

## Final strategic decision

Build Vyomdhvani as a **spatial-first professional audio platform**, not a general-purpose DAW.

- Spatial audio is the identity.
- Professional DSP is the daily utility.
- Mastering and measurement provide credibility.
- A modular graph provides extensibility.
- Local-first Windows software is the delivery model.

The next step is not another effect. Qualify the current engine, then build the graph and spatial workflow on a stable, measurable foundation.

**If Vyomdhvani claims that sound is positioned, processed, measured or exported in a particular way, the engine must demonstrate that it actually happened.**
