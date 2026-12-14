# Spatial Audio Studio
## Revised Technical Product Specification and Engineering Blueprint

**Document version:** 2.0  
**Prepared:** 13 December 2026  
**Target platform:** Windows 11 x64 first; Windows 10 compatibility only after API validation  
**Implementation language:** Rust  
**Product model:** Local-first desktop application; no account, cloud processing, subscription, or AI dependency  
**Product category:** Local audio player, spatial DSP processor, multichannel renderer, and offline export studio

---

## 0. Executive decision

Build a native Windows desktop application that imports local audio, plays the unprocessed source, applies selectable spatial/DSP processing in real time, and exports the processed result. It must support two genuinely different listening paths:

1. **Headphones:** stereo output rendered binaurally, including an adjustable 8D/orbit effect and virtual-surround playback.
2. **Physical speaker systems:** discrete PCM channels sent to compatible Windows audio endpoints, beginning with stereo and 5.1 in v1 and expanding to 7.1 in v1.1.

The first release is intentionally narrower than the eventual product. It must prove dependable decoding, clean playback, 8D movement, HRTF binaural rendering, 5.1 upmix/output, and repeatable offline rendering before expanding to 7.1 or exclusive-mode playback.

### Release scope decision

| Capability | v1.0 | v1.1 / later |
|---|---:|---:|
| Local stereo playback | Required | Maintain |
| Original multichannel passthrough | Best-effort for supported endpoint layouts | Broaden coverage |
| 8D stereo panning/orbit | Required | Improve presets |
| HRTF binaural rendering | Required | Custom HRTFs/head tracking later |
| Stereo-to-5.1 upmix | Required | Improve quality |
| Physical 5.1 PCM output | Required when endpoint accepts it | Maintain |
| Stereo-to-7.1 upmix | Deferred | v1.1 |
| Physical 7.1 PCM output | Deferred as a supported product mode; endpoint probing may be tested earlier | v1.1 |
| Exclusive WASAPI mode | Not required | Optional advanced mode after shared-mode reliability |
| Shared-mode WASAPI | Required | Maintain |
| WAV export | Required | Maintain |
| FLAC export | Target v1.0 only after encoder validation; otherwise v1.1 | Required target |
| Batch export | Deferred | v1.1 |
| Windows Sonic object output | Out of scope | Research spike only |
| Dolby-branded codec/Atmos encoding | Out of scope unless separately licensed | Separate licensing project |

**Why:** v1.0 must deliver a useful and testable application without allowing 7.1 routing, exclusive-mode edge cases, and encoder maturity to block the first release. This is a sequencing decision, not a rejection of the full 7.1 product direction.

---

## 1. Product definition

### 1.1 Product promise

> Import a local audio file, choose how it should sound, listen through headphones or a compatible surround system, compare it with the original, and export the result without sending the audio anywhere.

### 1.2 Intended users

- People who listen to local music collections.
- Headphone users interested in binaural and 8D effects.
- Home-theatre users with compatible 5.1 / 7.1 equipment.
- Audio enthusiasts who want to experiment with spatial DSP.
- Developers and audio learners who want a transparent, testable processing engine.

### 1.3 Non-goals for v1

- Reconstructing the original studio multitracks from stereo.
- Claiming that stereo upmixing recovers original discrete surround recordings.
- Encoding Dolby Digital, Dolby TrueHD, or Dolby Atmos.
- Replacing a DAW or professional mastering suite.
- Installing a system-wide virtual audio driver or APO.
- Processing audio in the cloud.
- Requiring an account, subscription, or AI service.
- Providing room correction, speaker calibration, or automatic acoustic measurement in the first release.

### 1.4 Product terminology

Use precise language in the UI and documentation:

- **8D / orbit effect:** a moving stereo or binaural presentation. “8D” is a user-facing effect label, not an eight-channel audio format.
- **Binaural:** a two-channel render designed for headphone playback using direction-dependent filtering such as HRTF.
- **Virtual 5.1/7.1 headphones:** virtual speaker feeds rendered to two headphone channels.
- **5.1 / 7.1 PCM:** discrete full-range channels plus an LFE channel, sent to a compatible multichannel endpoint.
- **Upmix:** an algorithmic distribution of an existing source into more output channels. It does not recover unavailable source channels.
- **Bass management:** routing low-frequency content from main channels to a subwoofer based on configured speaker capabilities. This is distinct from authoring an LFE effects channel.

Do not use “Dolby 7.1” or “Dolby Atmos” to describe independent DSP output. The product can state its own output channel layout (for example, “7.1 PCM”) without implying Dolby certification.

---

## 2. Functional requirements

Priority definitions:

- **P0:** blocks v1.0 release.
- **P1:** targeted for v1.1.
- **P2:** future enhancement or research.

| ID | Requirement | Priority | Acceptance summary |
|---|---|---:|---|
| FR-001 | Import files through picker and drag-and-drop | P0 | Supported files are identified and decoded; invalid files fail safely |
| FR-002 | Decode WAV, FLAC, MP3, OGG Vorbis, AAC-LC in MP4/M4A | P0 | Format/codec matrix passes fixtures |
| FR-003 | Display file metadata and source channel layout | P0 | Sample rate, bit depth where known, channels, duration and codec shown |
| FR-004 | Play, pause, stop, seek, volume and track switching | P0 | Stable playback with no UI-thread audio work |
| FR-005 | Original/bypass playback | P0 | DSP bypass is deterministic and level matched |
| FR-006 | Adjustable stereo 8D/orbit effect | P0 | Smooth trajectory changes with no clicks or parameter discontinuities |
| FR-007 | HRTF-based binaural renderer | P0 | Stereo binaural output; real-time-safe processing |
| FR-008 | Stereo-to-5.1 upmix | P0 | Six logical output channels and deterministic tests |
| FR-009 | Discrete 5.1 WASAPI output | P0 | Exact channel map verified on a supported endpoint |
| FR-010 | Device discovery and capability probing | P0 | Device, mix format, supported formats and channel layouts exposed |
| FR-011 | Real-time parameter updates | P0 | No audio-thread allocation/locking; parameter changes smoothed |
| FR-012 | WAV export | P0 | Correct PCM/float container, format, channel count and mask |
| FR-013 | Audio diagnostics and channel test tool | P0 | Test signals identify every logical output channel |
| FR-014 | Playback recovery on device removal | P0 | Clear error/recovery path; no process crash |
| FR-015 | 7.1 surround output layout and upmix | P1 | Eight-channel channel map plus verified upmix |
| FR-016 | FLAC export | P1 unless encoder passes v1 gate | Round-trip decode and metadata checks pass |
| FR-017 | Exclusive-mode WASAPI | P1/P2 | Only after shared-mode UX and error handling are stable |
| FR-018 | Batch conversion/export | P1 | Cancel, resume/error reporting and output validation |
| FR-019 | Custom HRTF profile import | P2 | Validated format, safe loader and profile fallback |
| FR-020 | Head tracking | P2 | Optional sensor/input integration with smoothing |
| FR-021 | Windows Sonic spatial-object output | P2 research | Separate backend; no dependency on PCM renderer |

### 2.1 Import format matrix

| Format/container | v1 target | Implementation note |
|---|---|---|
| WAV PCM | Yes | 16/24/32-bit integer where decoder supports it |
| WAV IEEE float | Yes | Convert to internal float32; reject or sanitise NaN/Inf safely |
| FLAC | Yes | Lossless input; retain source metadata where practical |
| MP3 | Yes | Enable the Symphonia MP3 feature |
| OGG Vorbis | Yes | Enable OGG demuxer and Vorbis decoder features |
| AAC-LC in M4A/MP4 | Yes | Enable AAC decoder and ISO/MP4 demuxer; test real-world fixtures |
| AIFF | Later | Format feature can be enabled if required |
| ALAC | Later | Separate test fixtures and feature enablement |
| Opus | Later | Separate support and licensing/fixture review |

Do not enable every decoder feature by default without a reason. Enable only the needed Symphonia features and maintain a test file for each supported container/codec combination.

### 2.2 Export matrix

| Format | v1 | Notes |
|---|---|---|
| WAV PCM 16-bit | Yes | Dither when reducing bit depth |
| WAV PCM 24-bit | Yes | Dither when reducing bit depth |
| WAV PCM 32-bit | Yes | Integer output, not float |
| WAV IEEE float32 | Yes | Recommended lossless working/export format |
| FLAC 16/24-bit | Conditional / v1.1 | Use encoder abstraction; validate `flacenc` thoroughly before release |
| MP3 | Later | Lossy export adds scope and encoder licensing/quality questions |

The export system must preserve the selected channel layout. A six-channel WAV file must include the correct extensible format and speaker mask; a channel count alone is insufficient.

---

## 3. Architecture principles

1. **One DSP graph, two sinks:** live playback and offline export use the same graph implementation and parameter definitions.
2. **Independent render targets:** headphone binaural output is two channels; physical surround output is discrete multichannel PCM.
3. **No audio work on the UI thread:** decoding, DSP, device service and export are not performed inside UI rendering callbacks.
4. **Real-time safety:** no heap allocation, filesystem access, blocking mutex, synchronous logging, unbounded channel receive, or unpredictable work on the render thread.
5. **Capability-driven output:** never assume a device supports 5.1 or 7.1 because it reports a familiar device name.
6. **Preserve source by default:** never overwrite the original. Bypass mode and source playback remain one action away.
7. **Honest processing:** describe upmix as upmix, binaural as binaural, and channel layout as PCM layout. Never imply source reconstruction or Dolby certification.
8. **Measurable quality:** DSP changes require regression tests and level-matched listening evaluation.

### 3.1 High-level data flow

```text
Local audio file
      |
      v
File/metadata reader (non-real-time)
      |
      v
Decoder worker (Symphonia)
      |
      v
Float32 planar/interleaved block adapter
      |
      v
Bounded preallocated audio ring buffer
      |
      v
Shared DSP graph
  - format/channel normalisation
  - optional sample-rate conversion
  - gain / EQ
  - 8D / HRTF / 5.1 upmix
  - bass management (when configured)
  - output protection / meter taps
      |
      +--------------------+
      |                    |
      v                    v
Binaural renderer       Multichannel renderer
2-channel output        6-channel v1 output
      |                    |
      v                    v
WASAPI stereo           WASAPI 5.1 endpoint
      |                    |
      +---------+----------+
                |
                v
           Output device

Same DSP graph can feed an offline file sink instead of WASAPI.
```

### 3.2 Workspace layout

```text
spatial-audio-studio/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── app/
│   └── src/                 # eframe UI and application state
├── crates/
│   ├── audio-types/         # sample formats, speaker layouts, timestamps
│   ├── audio-decode/        # Symphonia integration and metadata
│   ├── audio-buffer/        # preallocated blocks and adapters
│   ├── audio-resample/      # Rubato wrapper and tests
│   ├── audio-dsp/           # gain, EQ, filters, limiter, meters
│   ├── audio-upmix/         # stereo-to-5.1; 7.1 later
│   ├── audio-spatial/       # orbit, panning and HRTF facade
│   ├── audio-graph/         # graph construction and common renderer
│   ├── audio-output-wasapi/ # Windows Core Audio and device management
│   ├── audio-export/        # WAV writer and FLAC encoder adapter
│   └── audio-diagnostics/   # metrics, test tones and reports
├── tools/
│   └── audio-lab/           # CLI/test harness; no UI dependency
├── vendor/
│   └── steam-audio/         # pinned SDK headers/libs + license notices
├── tests/
│   ├── fixtures/
│   ├── expected-metrics/
│   ├── dsp-regression/
│   └── hardware-matrix/
└── docs/
    ├── architecture.md
    ├── dsp-algorithms.md
    ├── device-compatibility.md
    ├── test-plan.md
    └── third-party-notices.md
```

### 3.3 Crate boundaries

| Crate | Owns | Must not own |
|---|---|---|
| `audio-types` | `ChannelLayout`, `SpeakerPosition`, `AudioSpec`, `AudioBlock`, `FrameCount` | OS calls, UI |
| `audio-decode` | Source probing, Symphonia, metadata, decode loop | WASAPI, DSP policy |
| `audio-buffer` | Preallocated storage, block conversion, bounded queues | File I/O |
| `audio-resample` | Rubato integration and sample-rate conversion | Device enumeration |
| `audio-dsp` | Gain, filters, EQ, limiter and meters | Windows COM |
| `audio-upmix` | 5.1 and later 7.1 matrices/steering/decorrelation | UI widgets |
| `audio-spatial` | Orbit and HRTF backend facade | Device selection |
| `audio-graph` | Node ordering, graph lifecycle, real-time processing | File dialogs |
| `audio-output-wasapi` | Endpoint enumeration, negotiation, render service, recovery | DSP algorithms |
| `audio-export` | Offline graph execution and file writers | Live device thread |
| `audio-diagnostics` | Test signal generation, captured output analysis | User-facing design |
| `app` | Commands, UI, application settings | DSP internals |

---

## 4. Dependency and version plan

**Version audit date: 13 December 2026.** The versions below were checked against current documentation/release listings on that date. This is not a claim that every dependency combination has already been compiled together. The first engineering milestone must run `cargo check`, unit tests, licensing review and Windows packaging before the versions are frozen in `Cargo.lock`.

| Component | Initial version | Use | Notes |
|---|---:|---|---|
| Rust toolchain | Stable, meeting egui MSRV | All application crates | Record exact toolchain in `rust-toolchain.toml` after clean build |
| `windows` | 0.101.0 | Core Audio, COM, notifications, Windows APIs | Current Rust Windows bindings; enable only required API features |
| `symphonia` | 0.6.1 | WAV/FLAC/MP3/OGG/AAC decode | MPL-2.0; use explicit codec/container feature list |
| `rubato` | 5.1.1 | Resampling | Real-time-aware chunk resampler; no processing-time allocation when correctly prepared |
| `rtrb` | 0.4.1 | Single-producer/single-consumer ring buffer | Use for decoder-to-render data and other SPSC flows |
| `eframe` / `egui` | 0.38.0 | Native desktop UI | Active API; keep UI out of the audio crates |
| Steam Audio SDK | 4.8.1 | HRTF/binaural backend | External C API SDK; isolate behind Rust safe wrapper |
| `flacenc` | 0.5.1 | Optional FLAC export | Apache-2.0; 0.x API and project docs describe it as early-stage; ship only after validation |

### 4.1 Proposed dependency declaration (starting point only)

```toml
[workspace]
resolver = "2"
members = [
  "app",
  "crates/audio-types",
  "crates/audio-decode",
  "crates/audio-buffer",
  "crates/audio-resample",
  "crates/audio-dsp",
  "crates/audio-upmix",
  "crates/audio-spatial",
  "crates/audio-graph",
  "crates/audio-output-wasapi",
  "crates/audio-export",
  "crates/audio-diagnostics",
  "tools/audio-lab",
]

[workspace.dependencies]
symphonia = { version = "0.6.1", default-features = false, features = [
  "aac", "flac", "mp3", "ogg", "vorbis", "wav", "pcm",
  "isomp4", "opt-simd", "all-meta"
] }
rubato = "5.1.1"
rtrb = "0.4.1"
windows = "0.101.0"
eframe = "0.38.0"
# Add flacenc only to the export crate after the encoder validation gate.
# flacenc = { version = "0.5.1", default-features = false }
```

The Windows feature list should be added in the `windows` dependency declaration only after compiling the exact API surface being used. The expected areas include `Win32_Foundation`, `Win32_Media_Audio`, `Win32_Media_KernelStreaming`, `Win32_System_Com`, and `Win32_System_Threading`; endpoint property access may require additional COM/property-system features. Do not cargo-add broad feature sets without need.

### 4.2 Version hygiene rules

- Commit `Cargo.lock` for the application.
- Use exact reviewed versions for release builds; update dependencies in a dedicated pull request.
- Run `cargo tree -e features` and retain the output in dependency-audit artifacts.
- Run `cargo audit` or an equivalent vulnerability review as part of release CI.
- Run `cargo deny` (or equivalent) for license, source and duplicate-version policy.
- Keep Steam Audio at one pinned SDK release. Do not mix headers from one version with DLLs from another.
- Generate/maintain the C bindings against the exact vendored header set.
- Put all unsafe FFI in one small module; no raw Steam Audio pointer may escape that module.

### 4.3 Licensing and redistribution gate

- Symphonia is MPL-2.0: preserve license notices and meet the terms when distributing or modifying it.
- Rubato, rtrb, egui/eframe and `flacenc` have their own crate licenses; record the exact license metadata from the locked package versions.
- Steam Audio's public repository is Apache-2.0, while the official SDK download page also points to a license agreement. Review the exact license/redistribution conditions for the SDK package and bundled binaries before shipping. Keep attribution and license notices with the installer.
- AAC/MP3 codec implementation and distribution obligations must be reviewed for the intended distribution markets. Do not assume a format being decodable automatically resolves every patent, trademark or redistribution question.
- Dolby technologies and marks are separate. Do not bundle Dolby encoders/decoders or use Dolby product branding unless the relevant rights and certification have been obtained.

---

## 5. Windows audio backend

### 5.1 API choice

Use **WASAPI via the Rust `windows` crate** as the first-class Windows output backend. Do not put an abstract audio crate between the engine and WASAPI for v1 multichannel negotiation, because the product needs precise control over endpoint formats, channel masks and recovery.

Relevant APIs:

- `IMMDeviceEnumerator` / `IMMDeviceCollection` / `IMMDevice`: enumerate and select endpoints.
- `IMMNotificationClient`: observe endpoint additions, removals and default-device changes.
- `IAudioClient`: initialise the stream and inspect supported formats.
- `IAudioClient3`: query and request shared-mode engine periods where available.
- `IAudioRenderClient`: acquire and submit render buffers.
- `IAudioClock`: optional device-clock and position diagnostics.
- COM initialisation and Windows MMCSS thread registration for the render service thread.

### 5.2 v1 output policy

1. Shared mode is the default.
2. Query the endpoint mix format using `GetMixFormat`.
3. Build the requested `WAVEFORMATEXTENSIBLE` candidate for stereo or 5.1.
4. Call `IsFormatSupported` for the chosen share mode and exact format.
5. If `IAudioClient3` is available, query supported engine periods and initialise a shared stream using a supported period.
6. Otherwise use the shared-mode `IAudioClient::Initialize` path.
7. If the device rejects the requested multichannel format, explain why and offer stereo/binaural fallback. Never silently label a stereo stream as 5.1.
8. Use event-driven rendering and the endpoint's actual period/buffer requirements.

Microsoft documents `IAudioClient3` as a way to query engine periodicity and initialise low-latency shared streams. Evaluate this before adding exclusive mode: exclusive mode takes the endpoint away from other applications and can silence system sounds.

### 5.3 Exclusive mode policy

Exclusive mode is not a v1 requirement. Add it only when all of the following are true:

- Shared-mode output is stable on the supported device matrix.
- There is a proven use case that shared mode cannot meet (for example, a required format or bit-exact path).
- The UI clearly warns that other apps may lose access to the endpoint.
- The application handles `AUDCLNT_E_DEVICE_IN_USE`, `AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED`, unsupported format and device-removal errors.
- The user can return to shared mode without restarting the app.

Do not present exclusive mode as automatically better sounding. It is a device-access mode, not a spatial DSP algorithm.

### 5.4 Channel masks and channel order

Use `WAVEFORMATEXTENSIBLE` for multichannel PCM. The channel mask, channel count and interleaved sample order must agree.

Windows speaker positions relevant to the product:

| Bit / position | Meaning |
|---:|---|
| 0 | Front Left (FL) |
| 1 | Front Right (FR) |
| 2 | Front Center (FC) |
| 3 | Low Frequency Effects (LFE) |
| 4 | Back Left (BL) |
| 5 | Back Right (BR) |
| 9 | Side Left (SL) |
| 10 | Side Right (SR) |

Standard Windows layouts to handle explicitly:

- Stereo: `0x00000003` (FL, FR)
- 5.1: `0x0000003F` (Windows 5.1 convention; FL, FR, FC, LFE, BL/BR bit positions, with the modern Windows 5.1 convention interpreted as side surrounds)
- 7.1 home theatre / surround: `0x0000063F` (FL, FR, FC, LFE, BL, BR, SL, SR)
- 7.1 wide is a different layout (`0x000000FF`); do not conflate it with 7.1 home theatre.

For internal DSP, use explicit named layouts rather than raw mask integers. Convert to the Windows mask only at the WASAPI boundary. Keep 5.1's logical surround naming documented because historical Windows mask conventions can be confusing. Do not assume that an arbitrary six-channel endpoint maps physically to 5.1.

### 5.5 Endpoint format and device changes

- Treat `GetMixFormat` and `IsFormatSupported` as runtime inputs, not compile-time constants.
- Support both integer PCM and IEEE float formats when the endpoint accepts them.
- Do not assume all endpoints accept 48 kHz, float32, or six channels.
- Do not silently resample or remap without recording the actual negotiated format.
- Store endpoint identity by persistent endpoint ID, not display name alone.
- On device removal, stop the render stream cleanly, notify the controller, and offer re-selection/reopen.
- When default device changes, ask whether to follow the default automatically or retain the selected endpoint.
- Bluetooth headphones are treated as stereo endpoints unless the endpoint explicitly exposes another usable layout. Do not claim discrete 5.1/7.1 delivery over ordinary Bluetooth headphone profiles.

---

## 6. Threading and real-time safety

### 6.1 Thread model

| Thread | Work | Real-time constraints |
|---|---|---|
| UI | Rendering, file picker, visual controls | Never runs decoder or DSP |
| Controller | Playback state, graph construction, command routing | May allocate; not in render callback |
| Decoder worker | File reads, demux, decode, metadata | May perform I/O and allocate |
| WASAPI render worker | Service endpoint buffer; run prepared DSP graph | Strict real-time path |
| Export worker | Offline processing and file writing | May allocate; uses same DSP nodes |
| Diagnostics worker | Collect metrics, write logs/reports | Never blocks render worker |

### 6.2 Decoder-to-render transport

Use a bounded SPSC ring buffer for decoded PCM blocks. `rtrb` is a candidate because it is designed as a real-time-safe single-producer/single-consumer ring buffer. Confirm API behaviour and capacity semantics against the locked version.

Requirements:

- Preallocate the full ring buffer and all render scratch buffers before playback.
- Decoder thread is the producer; render thread is the consumer.
- Track underruns, overruns and dropped blocks using atomic counters.
- Never wait for decoder I/O on the render thread.
- Define a bounded end-of-stream and seek protocol.
- On seek, flush/reinitialise the relevant queues outside the render callback, then crossfade or ramp to avoid clicks.

### 6.3 Real-time render rules

The render worker must not:

- Allocate or free heap memory.
- Lock a contended mutex.
- Access files or directories.
- Parse metadata.
- Write synchronous logs.
- Wait on a blocking channel.
- Perform unbounded graph traversal or dynamic dispatch chains that can change unpredictably during playback.

It may:

- Read prepublished immutable graph state.
- Consume a bounded command queue.
- Process fixed-size/preallocated blocks.
- Update atomic counters/meters.
- Call preinitialised DSP functions whose real-time behaviour has been audited.

### 6.4 Graph changes and parameter smoothing

Build a replacement graph off the render thread. Publish a pointer/handle or fixed command to the render worker at a known block boundary. Keep the old graph alive until the render worker has safely switched away from it. Crossfade old/new outputs for a short controlled interval if the change alters topology or filter state.

Parameter changes such as volume, orbit depth, centre level and surround level must be smoothed over a configurable ramp. No abrupt per-sample discontinuity should be introduced by a UI slider.

### 6.5 Buffer/period strategy

Do not hardcode one universal period such as 128 or 256 frames for all devices. Query `IAudioClient3` period support when available and select a supported value. Use preallocated DSP chunks sized for the maximum expected period, processing multiple chunks if necessary.

Initial engineering test values at 48 kHz:

- DSP chunk candidates: 128, 256 and 512 frames.
- Decoder prebuffer target: 250–500 ms.
- Default shared-mode stream: use a supported endpoint period that is stable on the test machine.
- Latency goal: report measured end-to-end and device latency; do not promise a universal fixed latency before hardware testing.

---

## 7. DSP design

The DSP design is intentionally modular. Each mode must be independently bypassable, measurable and testable. All processing uses float32 internally, with explicit headroom and final format conversion.

### 7.1 Common DSP stages

```text
Decode
  -> sample conversion / sanitisation
  -> channel-layout validation
  -> resample if endpoint or export requires it
  -> input trim / optional EQ
  -> selected spatial/upmix algorithm
  -> optional bass management
  -> output gain and peak protection
  -> output meter
  -> sink (WASAPI or file)
```

The order may vary by render mode, but the same graph definition and parameter schema must be used by live playback and offline export. For binaural output, the final HRTF render happens before final stereo output protection.

### 7.2 Mode A: 8D orbit

**Goal:** Create a moving auditory position from a normal stereo file. The mode must be adjustable and must not pretend to create eight physical channels.

#### Initial algorithm

1. Compute mid/side components:

   `M[n] = 0.5 * (L[n] + R[n])`  
   `S[n] = 0.5 * (L[n] - R[n])`

2. Use a configurable blend to create a mono moving source from the mid component. Keep an optional dry stereo bed; make its blend explicit.
3. Generate a smooth trajectory. For circular motion:

   `theta(t) = 2*pi*t/T + theta0`

   where `T` is orbit period in seconds.
4. For a simple stereo orbit, use equal-power panning with a normalised azimuth parameter `p` in `[-1, 1]`:

   `gL = cos((p + 1) * pi / 4)`  
   `gR = sin((p + 1) * pi / 4)`

5. For binaural orbit, map the moving source azimuth/elevation to the HRTF renderer rather than relying only on left/right gain panning.
6. Smooth the trajectory and filter changes; do not abruptly jump between HRTF directions.
7. Use a level-matched mix stage to combine any dry stereo bed and moving component.

#### Initial controls

| Parameter | Initial default | Range |
|---|---:|---:|
| Orbit period | 20 s | 6–60 s |
| Effect mix | 50% | 0–100% |
| Depth | 50% | 0–100% |
| Dry stereo bed | 50% | 0–100% |
| Elevation | 0 degrees | Supported HRTF range |
| Movement | Circular | Circular / left-right sweep / custom curve |

Defaults are usability starting points, not claims of optimal psychoacoustic settings. Provide a dry/bypass option and match loudness for comparisons.

### 7.3 Mode B: HRTF binaural headphones

**Goal:** Render virtual sources to two headphone channels using direction-dependent ear filtering.

The conceptual convolution model is:

`yL(t) = x(t) * hL(direction, t)`  
`yR(t) = x(t) * hR(direction, t)`

`hL` and `hR` are the left/right ear responses for a virtual source direction. The HRTF includes direction-dependent time, level and spectral cues.

#### v1 implementation

- Use the pinned Steam Audio C API as the initial HRTF backend, behind a Rust-safe `HrtfRenderer` trait.
- Load and initialise the HRTF and effect objects outside the audio thread.
- Preallocate all buffers required by the SDK.
- Map orbit position or virtual speaker positions to source direction updates.
- Make source position changes smooth.
- On HRTF profile change, create/load the replacement state off-thread and transition safely.
- If the SDK cannot initialise or the chosen profile is invalid, use a clear stereo fallback rather than crashing.

#### v1 virtual-surround headphone path

When 5.1 virtual headphone mode is enabled, use six logical speaker feeds positioned around the listener and render each feed binaurally, then sum to stereo with headroom management. Do not simply fold six channels to stereo with a fixed matrix and call it HRTF surround.

#### Explicit exclusions

- Personalised HRTF measurement is not v1.
- Head tracking is not v1.
- Room reflections/reverb simulation is not required for v1.
- Do not claim that one generic HRTF will sound equally externalised for every listener. Provide an honest profile selector and a fallback.

### 7.4 Mode C: stereo-to-5.1 upmix

**Goal:** Produce a useful six-channel presentation from two channels without pretending to recover the original discrete surround mix.

Internal logical roles:

- FL, FR: front left/right.
- FC: centre.
- LFE: low-frequency effects channel.
- SL, SR: side/surround left/right.

#### Candidate baseline signal decomposition

`M = 0.5 * (L + R)`  
`S = 0.5 * (L - R)`

Use the common component for optional centre extraction and the difference component as one contributor to surround extraction. Apply frequency-dependent steering and decorrelation only as explicitly controlled ambience processing.

A candidate adaptive centre steering stage may estimate short-window left/right correlation `rho` and derive a bounded coherence weight `wC`. The first implementation must be tested against mono, correlated stereo, hard-panned sources and phase-inverted material. It must not blindly duplicate the entire mid signal into the centre while leaving full-level L/R unchanged.

Candidate structure:

```text
L, R
 |-- M (common component) --> adaptive centre extraction --> FC
 |-- L ----------------------> front steering -----------> FL
 |-- R ----------------------> front steering -----------> FR
 |-- S (difference) ---------> optional decorrelator ----> SL / SR
 |-- no LFE by default; optional bass-management feed only when configured
```

The exact coefficients, crossover points and steering time constants are tuning parameters to be established with the test matrix and listening sessions. Do not freeze guessed coefficients as “industry standard”.

#### Surround extraction policy

- Start with a conservative difference-based ambient field.
- Use stable all-pass/decorrelation filters with bounded delay and known phase behaviour.
- Keep decorrelation strength adjustable and initially conservative.
- Do not send the same delayed mono signal to both surround channels at full level.
- Detect mono/near-mono content and avoid fabricating aggressive surround movement.
- Provide a “clean” profile with low decorrelation and an “ambient” profile with more effect.

#### LFE and bass-management distinction

- LFE output is silent by default for stereo upmix unless the user explicitly selects a synthetic LFE feed.
- Bass management is a separate operation that redirects low-frequency content from main channels according to configured speaker capabilities/crossover.
- Default crossover options may include 80, 100 and 120 Hz, but the setting must be described as bass management, not “creating the movie LFE channel”.
- Use suitable low-pass/high-pass filters with documented slopes and phase response; verify summed response around the crossover.

#### 5.1 acceptance tests

- Mono source remains stable in the front image; no uncontrolled rear-channel pumping.
- Hard-left and hard-right sources do not collapse or become phasey.
- Phase-inverted stereo is detected/reported or processed conservatively.
- Surround decorrelation is measurable and does not cause severe comb filtering when downmixed.
- No LFE output is generated unless selected.
- Loudness-matched A/B tests do not merely reward the upmix for being louder.

### 7.5 Mode D: stereo-to-7.1 upmix (v1.1)

Extend the validated 5.1 algorithm to four surround roles:

- Side Left / Side Right.
- Back Left / Back Right.

Do not copy the same surround signal unchanged to both side and rear channels. Use separate decorrelation/filter paths and carefully controlled energy distribution. Maintain stable front image and avoid excessive rear activity on mono-centred content.

Use Windows 7.1 home-theatre layout `0x63F` as the primary physical layout. Treat 7.1-wide `0xFF` as a different layout, not a synonym.

7.1 upmix release gate:

- 5.1 DSP regression suite passes first.
- Side/rear routing tone tests pass.
- Both 7.1 channel masks are tested where hardware exposes them.
- Physical 7.1 receiver/speaker test completed.
- Listening evaluation finds a clear reason for 7.1 over 5.1, not just extra active channels.

### 7.6 Equaliser and dynamics

v1 EQ should be conservative and understandable:

- 5-band or 10-band parametric/graphic EQ.
- Peaking, low-shelf and high-shelf filters.
- Stable coefficient calculation and smoothing.
- Per-mode presets stored as parameters, not destructive edits.

Limiter and meter:

- Provide peak and RMS metering.
- Use oversampled true-peak estimation for export validation where practical.
- Default limiter ceiling may start at -1.0 dBTP but must be adjustable and clearly labelled.
- A limiter must not be used to hide a poor upmix gain structure.
- Keep a bypass option and show gain reduction.

### 7.7 Resampling

- Keep source sample rate when the endpoint accepts it.
- Resample only when required by the chosen endpoint, graph, or export format.
- Prepare Rubato resampler state and scratch buffers before entering the render thread.
- Test 44.1 kHz ↔ 48 kHz and other supported conversion paths.
- Preserve duration and continuity across chunk boundaries.
- Do not reset filter state at every processing block.

---

## 8. Shared graph and offline rendering

### 8.1 Graph interface

Each DSP node should expose a stable, allocation-free process method once prepared. A possible conceptual interface:

```rust
pub trait AudioNode: Send {
    fn prepare(&mut self, spec: &AudioSpec, max_frames: usize) -> Result<(), PrepareError>;
    fn process(&mut self, block: &mut AudioBlockView, frames: usize);
    fn reset(&mut self);
}
```

This is an architectural sketch, not final compilable code. Use typed channel-layout constraints to prevent, for example, a six-channel node being accidentally connected to a two-channel sink without an explicit mapper.

### 8.2 Live/offline parity

- The same node implementations and parameter schema are used by live and offline paths.
- Offline rendering may use larger blocks or higher-quality resampling, but it must declare this as a quality-mode difference.
- The renderer writes to a sink interface: WASAPI sink or file sink.
- Add a deterministic test that renders the same input through live-capture and offline paths and compares them within defined tolerance.

### 8.3 Export process

1. Validate source and target format.
2. Build a graph from the saved preset.
3. Render source through the graph in bounded chunks.
4. Apply output conversion and dither only when reducing bit depth.
5. Write a temporary output file.
6. Flush and validate the file header/channel mask/duration.
7. Rename to the final filename only after validation succeeds.
8. Preserve source file; never overwrite by default.

---

## 9. User interface specification

Use `eframe`/`egui` for the first UI, but keep all audio processing in independent crates. The UI should be a practical desktop workstation, not a decorative audio visualiser that compromises playback reliability.

### 9.1 Primary navigation

- Library / Queue
- Player
- Spatial Lab
- Equaliser
- Output Devices
- Export
- Settings / Diagnostics

### 9.2 Player view

- Track title, artist/metadata where available, file path and source format.
- Playback controls, seek position and duration.
- Original/processed toggle.
- Input and output channel indicators.
- Active mode, selected device and actual negotiated format.
- Peak meter and underrun indicator.

### 9.3 Spatial Lab

- Mode selector: Original, 8D Orbit, Binaural Virtual Surround, 5.1 Upmix.
- Visual speaker layout for the selected mode.
- Orbit path and rotation controls.
- HRTF profile selector.
- Centre/surround/decorrelation settings.
- Bypass and level-matched A/B.
- “This is an upmix” disclosure when source is stereo.

### 9.4 Output Devices

For each endpoint, show:

- Friendly name and endpoint ID (ID may be hidden in advanced diagnostics).
- Device form factor/type where exposed.
- Current default status.
- Mix format and supported candidate formats.
- Supported channel layouts discovered by probing.
- Current stream mode and actual format.
- Test-tone action for each mapped channel.

Do not show “7.1 Ready” merely because the device has eight channels. Require a successful format negotiation and a channel routing test state.

### 9.5 Export

- Output format and bit depth.
- Channel layout.
- Sample rate.
- Output path.
- Processing preset.
- Progress and cancellation.
- Validation status and output metadata summary.

---

## 10. DSP and device test harness

A headless CLI/test harness is a prerequisite. Build it before the UI. It must let engineers test algorithms without operating the desktop interface.

### 10.1 Proposed CLI commands

```text
spatial-lab inspect <file>
spatial-lab decode <input> --raw-f32 <output>
spatial-lab render <input> --mode bypass|orbit|binaural|upmix-5.1 --output <file.wav>
spatial-lab device list
spatial-lab device probe <endpoint-id>
spatial-lab channel-test --layout stereo|5.1 [--device <id>]
spatial-lab signal generate --kind impulse|sine|sweep|pink-noise --output <file.wav>
spatial-lab analyze <input> --report <report.json>
spatial-lab benchmark --mode <mode> --seconds 120
```

The exact CLI grammar can change, but equivalent non-UI test capability is mandatory.

### 10.2 Deterministic test fixtures

Generate and version-control, or regenerate deterministically, the following fixtures:

| Fixture | Purpose |
|---|---|
| Digital silence | Noise floor, NaN/Inf and tail handling |
| Impulse at sample 0 | Latency, impulse response and channel routing |
| 100 Hz sine | Low-frequency response and LFE/bass management |
| 440 Hz sine | Basic tone and gain checks |
| 1 kHz sine | Channel identification and gain checks |
| Log sweep 20 Hz–20 kHz | Frequency response, filtering and resampling |
| White noise | Broad-band statistics |
| Pink noise | Perceptual/energy-oriented filter evaluation |
| Identical L/R mono | Centre extraction and mono stability |
| Hard-left / hard-right | Panning and steering correctness |
| L = -R phase-inverted | Phase-stress behaviour |
| Independent L/R tones | Stereo separation and surround extraction |
| Full-scale near-clipped signal | Limiter and overload behaviour |
| Long 44.1 kHz and 48 kHz programme | Resampling continuity and drift |

### 10.3 Channel identification signals

Use short, low-level, individually gated test signals for:

| Logical channel | Test tone |
|---|---:|
| FL | 400 Hz |
| FR | 500 Hz |
| FC | 600 Hz |
| LFE | 80 Hz, low level, limited duration |
| BL / SL logical surround | 700 Hz |
| BR / SR logical surround | 800 Hz |
| Side L (7.1) | 900 Hz |
| Side R (7.1) | 1000 Hz |

These tones are examples for internal and user-facing identification. The LFE test must be low-level and time-limited to avoid stressing subwoofers. The channel test screen must offer a low safe starting level and a warning before playback.

### 10.4 Numerical metrics

Every DSP regression report should record:

- Input/output sample rate and channel layout.
- Frame count and duration.
- Per-channel RMS, peak and crest factor.
- True-peak estimate and limiter gain reduction.
- Frequency response for sweep fixtures.
- Inter-channel correlation and cross-correlation.
- Channel leakage/crosstalk.
- DC offset.
- NaN/Inf count.
- Peak memory and CPU time per rendered frame/block.
- Underrun/overrun counters for live tests.

### 10.5 Proposed pass/fail thresholds

These are engineering targets to validate and tune, not universal psychoacoustic laws.

| Test | Initial gate |
|---|---|
| Bypass path at unchanged format | Sample-identical where no conversion is required; otherwise null/error bounded and documented |
| Channel mapper isolation | No unexpected channel routing; internal unintended leakage below -80 dBFS for a channel-isolation fixture |
| Resampler amplitude response | Target within ±0.1 dB over agreed passband after reference comparison |
| Resampler alias rejection | Define and verify a minimum target from chosen Rubato settings; target -80 dB or better in the test band if achievable |
| Output validity | No NaN/Inf; no unbounded values |
| Limiter | Measured true peak does not exceed configured ceiling beyond measurement tolerance |
| Channel order | All IDs appear only in the intended logical channel after channel-map layer |
| File export | Correct sample rate, bits, channel count, channel mask, duration and decoder round-trip |
| Long-run playback | No unexplained frame drift, growing queue backlog, or repeatable underrun on reference hardware |
| UI stress | No audio glitches while opening dialogs, resizing, scrolling or interacting with controls |

Do not use one regression threshold for every DSP mode. HRTF and upmix modes intentionally change inter-channel relationships; test each against mode-specific expected metrics.

### 10.6 Listening tests

DSP quality cannot be fully judged by unit tests. Run a level-matched listening evaluation with a varied corpus:

- Mono voice and spoken word.
- Sparse acoustic music.
- Dense pop/rock mixes.
- Electronic music with wide stereo effects.
- Classical/orchestral material.
- Live recordings with natural ambience.
- Low-bitrate and clipped sources.

Use blinded A/B where practical. Match perceived loudness before asking listeners to compare. Record separate ratings for vocal clarity, front image stability, surround naturalness, bass quality, fatigue, externalisation and preference. Keep listener reports separate from measured technical metrics.

---

## 11. Performance and reliability targets

Do not publish performance claims until measured on named reference hardware.

| Metric | v1 engineering target |
|---|---|
| Playback | Stable stereo and 5.1 for 2-hour soak test on reference hardware |
| DSP | Sustained real-time processing without missed deadlines at selected WASAPI period |
| CPU | Record CPU time per audio second and per DSP mode; optimise only after baseline |
| Latency | Report measured device period, application queue depth and estimated end-to-end latency |
| Memory | No growth proportional to playback duration; fixed bounded audio buffers |
| Recovery | Device removal/replacement does not crash or deadlock the process |
| Export | Offline render completes faster than real time where practical; correctness takes priority over speed |
| Stability | 100 repeated open/play/stop/close cycles without resource leakage |

### 11.1 Reference hardware matrix

Minimum v1 physical test set:

1. Standard Windows stereo endpoint (laptop or motherboard output).
2. USB stereo DAC/headphone endpoint.
3. USB audio interface with at least 6-channel output, where available.
4. HDMI AV receiver configured for 5.1.
5. Bluetooth stereo headphones as a fallback/limitation test.

For v1.1 add a verified 7.1 receiver or multichannel interface and test both 7.1 home-theatre and 7.1-wide reporting if devices expose both.

---

## 12. Security, privacy and failure handling

- Local audio files stay local. No telemetry uploads audio, filenames or metadata.
- If crash reporting is added later, it must be opt-in and exclude file paths and personal metadata by default.
- Treat malformed media as untrusted input. Decoder failures must return an error, not panic the UI or audio thread.
- Bound metadata and artwork sizes; do not allocate based on unchecked file-reported dimensions.
- Keep temporary export files in a controlled application/output directory and clean up safely.
- Do not load arbitrary user DLLs or DSP plugins in v1.
- Validate paths and avoid overwriting source files.
- All FFI return codes and pointers must be checked before dereferencing.
- Provide a safe stereo fallback if spatial SDK initialisation fails.

---

## 13. Development roadmap and acceptance gates

### Milestone 0 — Feasibility and dependency audit

**Purpose:** Remove uncertainty in the core Windows and DSP dependencies before UI work.

Tasks:

1. Create a minimal Rust workspace and lockfile.
2. Verify the required Rust toolchain against eframe/egui MSRV.
3. Build a Symphonia decoding CLI for WAV, FLAC, MP3, OGG Vorbis and AAC-LC/MP4 fixtures.
4. Enumerate WASAPI render endpoints using `windows` bindings.
5. Query mix format and test stereo shared-mode playback.
6. Probe 5.1 format support on real 5.1-capable hardware.
7. Build a minimal `WAVEFORMATEXTENSIBLE` channel-mask test.
8. Build a Steam Audio 4.8.1 C API proof-of-concept: initialise, load default HRTF, render a short mono source to stereo binaural output.
9. Audit Steam Audio package redistribution terms and third-party notices.
10. Generate the first dependency/license/SBOM report.

**Gate M0-A:** all required decoders pass deterministic fixture tests.  
**Gate M0-B:** stereo WASAPI shared-mode playback works on the reference Windows machine.  
**Gate M0-C:** a 5.1-capable endpoint successfully negotiates and routes six channels, or the exact driver/endpoint limitation is recorded.  
**Gate M0-D:** Steam Audio C API can be initialised and produces non-silent, finite binaural output.  
**Gate M0-E:** dependencies compile together in clean CI and their licenses are recorded.

**Do not build the main UI until M0-A through M0-E pass or have documented replacement decisions.**

### Milestone 1 — Headless playback engine

Tasks:

- Decoder worker and bounded audio ring buffer.
- Float32 block format and source layout validation.
- WASAPI shared-mode stereo renderer.
- Play/pause/seek/stop controller commands.
- Device notification and basic recovery.
- Diagnostics for queue levels, underruns and negotiated format.

Acceptance:

- 2-hour stereo playback soak test passes on reference system.
- Rapid seek and track-switch tests pass.
- No allocation or blocking lock occurs in render processing path, verified through code review/instrumented test build.

### Milestone 2 — 8D and binaural engine

Tasks:

- Orbit trajectory generators.
- Equal-power stereo pan mode.
- HRTF renderer abstraction.
- Steam Audio adapter and safe lifecycle wrapper.
- Binaural parameter smoothing.
- Level-matched dry/processed switch.

Acceptance:

- Orbit movement is smooth and deterministic.
- HRTF renderer survives start/stop/reinitialisation tests.
- No clicks on parameter changes within specified test tolerance.
- Listening test confirms the effect is audible and controllable without forced loudness increase.

### Milestone 3 — 5.1 upmix and output

Tasks:

- Explicit logical speaker layout types.
- Candidate centre extraction and surround decorrelation algorithms.
- Optional ambience level and safe defaults.
- LFE-silent-by-default policy.
- Separate bass-management module.
- WASAPI 5.1 format negotiation and output.
- Internal channel-routing test suite.

Acceptance:

- Six logical channels rendered correctly.
- 5.1 mask and interleaved order validated.
- Each channel ID tone reaches the intended endpoint channel on the reference setup.
- Mono, hard-panned and phase-inverted fixtures pass defined behaviour gates.
- Listening tests do not identify severe hollowing, boomy bass or unstable front image.

### Milestone 4 — Offline WAV export and parity

Tasks:

- Shared graph offline sink.
- WAVEFORMATEXTENSIBLE writer.
- PCM 16/24/32 and float32 export.
- Dither for integer bit-depth reduction.
- Temporary-file and post-write validation.
- Realtime/offline parity tests.

Acceptance:

- Exported WAV reopens in an independent decoder.
- Channel count, mask, sample rate, bit depth and duration match the requested output.
- Real-time and offline renders match within mode-specific tolerances.

### Milestone 5 — First desktop application (v1.0 candidate)

Tasks:

- eframe UI shell.
- Library/queue/player screens.
- Spatial Lab for Original, 8D, Binaural and 5.1.
- Output Devices and channel test pages.
- Preset storage and settings migration.
- Export workflow.
- Accessibility, keyboard navigation and error states.

Acceptance:

- All P0 functional requirements pass.
- No UI activity causes repeatable audio dropouts on reference hardware.
- Installer and clean install/uninstall tests pass.
- No source files are overwritten.

### Milestone 6 — v1.0 hardening and release

Tasks:

- Full DSP regression matrix.
- Long-run/device recovery tests.
- Dependency and license audit.
- Windows signing/package validation.
- Crash handling and logs without private audio metadata.
- Documentation and preset validation.

Release gate:

- All P0 requirements pass.
- All critical bugs closed or explicitly documented.
- Supported endpoint matrix published.
- Installer tested on clean Windows 11 environment.

### Milestone 7 — v1.1: 7.1, FLAC and advanced output

Tasks:

- Extend routing to 7.1 home theatre `0x63F`.
- Implement independent side/rear surround processing.
- Test 7.1-wide separately if required.
- Physical 7.1 receiver validation.
- FLAC export via an encoder abstraction; `flacenc` is a candidate only after performance, interoperability and metadata tests.
- Batch export.
- Evaluate exclusive mode only if a concrete requirement remains after `IAudioClient3` shared-mode testing.

Acceptance:

- 7.1 physical channel routing verified.
- Side/rear separation tested with channel IDs and programme material.
- FLAC round-trip and independent decoder interoperability pass.
- Exclusive mode remains optional and has clear warnings if implemented.

### Milestone 8 — future research

- Custom SOFA/HRTF import after validation.
- Head tracking.
- Advanced room simulation/reflections.
- Windows Sonic spatial-object renderer as an independent backend.
- Additional surround upmix algorithms and controlled listening comparisons.
- Optional plugin architecture only after threat, stability and compatibility design.

---

## 14. Risk register

| Risk | Impact | Mitigation / decision |
|---|---|---|
| Dependency versions drift or APIs break | Build failure / schedule | Pin lockfile, isolate wrappers, update in dedicated change |
| Steam Audio FFI errors | Crash or invalid binaural output | One FFI crate/module, pinned headers/libs, ownership/lifetime tests |
| SDK redistribution terms misunderstood | Distribution/legal issue | Audit exact SDK license agreement and package notices before release |
| Stereo upmix sounds hollow/phasey | Poor user trust | Candidate algorithms, metrics plus level-matched listening tests; conservative defaults |
| Centre extraction increases loudness | Misleading A/B | Gain staging and loudness matching |
| Windows endpoint reports unusual channel formats | Wrong routing/no output | Query actual format, explicit mask conversion, physical channel test |
| HDMI/USB driver differs from expected | Device incompatibility | Endpoint matrix and diagnostics; graceful stereo fallback |
| Bluetooth reported as surround | False product claim | Treat as stereo unless actual multichannel PCM endpoint exists |
| Render-thread blocking/allocation | Glitches | Preallocated buffers, bounded lock-free queues, instrumentation/review |
| WAV channel mask incorrect | File plays in wrong speaker order | WAVEFORMATEXTENSIBLE writer and independent decoder tests |
| FLAC encoder not mature enough | Export bugs | Defer to v1.1; isolate interface and round-trip test |
| Feature scope grows too quickly | Delayed release | Enforce v1/v1.1 scope split |
| Dolby confusion/trademark risk | Misleading marketing | Use “independent 5.1/7.1 PCM spatial audio”; separate licensing project |

---

## 15. v1.0 definition of done

A v1.0 release is complete only when all items below are satisfied:

- [ ] Imports and decodes all declared P0 file formats.
- [ ] Plays local stereo with stable shared-mode WASAPI output.
- [ ] Provides bypass/original playback.
- [ ] Provides adjustable 8D orbit effect.
- [ ] Provides HRTF-based binaural headphone rendering.
- [ ] Provides a virtual 5.1 headphone render path.
- [ ] Upmixes stereo to six-channel 5.1 PCM.
- [ ] Sends discrete 5.1 PCM to a supported endpoint.
- [ ] Displays the actual negotiated endpoint format and channel layout.
- [ ] Channel test identifies all six 5.1 logical channels.
- [ ] LFE is silent by default in stereo upmix; bass management is a separate option.
- [ ] Exports validated WAV PCM and float files.
- [ ] Live and offline graph outputs match within documented tolerances.
- [ ] No render-thread allocation, file I/O, blocking lock or synchronous logging.
- [ ] Device removal/reconnect is handled without process crash.
- [ ] Two-hour playback soak test passes.
- [ ] DSP regression fixtures and reports are checked into the project.
- [ ] License/redistribution notices are included.
- [ ] The installer installs and uninstalls cleanly on a clean Windows 11 system.

7.1 upmix/output, FLAC export if not qualified, batch export and exclusive mode are not release blockers for v1.0. They are explicit v1.1 targets.

---

## 16. First engineering sprint: exact work order

Do these in order. Do not begin UI polish until the proof points pass.

1. Create the workspace, `rust-toolchain.toml`, formatting/lint settings and CI workflow.
2. Add Symphonia 0.6.1 with only the required features; decode fixture files to float32 blocks.
3. Add `audio-types`: `SampleRate`, `ChannelCount`, `SpeakerPosition`, `ChannelLayout`, `AudioSpec`, `AudioBlock`.
4. Add `audio-lab inspect` and `audio-lab decode` commands.
5. Add WASAPI endpoint listing and `GetMixFormat` diagnostics using `windows` 0.101.0.
6. Implement stereo shared-mode playback using `IAudioClient` and `IAudioRenderClient`.
7. Add `IAudioClient3` shared-mode period probing and initialisation with fallback.
8. Add 5.1 format candidate and `IsFormatSupported` test; test on a physical/real 5.1 endpoint.
9. Add ring-buffer transport and prove no decoder file I/O occurs on render thread.
10. Add Steam Audio 4.8.1 C API proof-of-concept behind a narrow FFI wrapper.
11. Add 8D pan trajectory test and deterministic offline test render.
12. Produce CI artifacts: decoder matrix, Windows endpoint report, DSP unit results, dependency/license report.

**Sprint exit condition:** the team can decode a known file, play it in stereo through WASAPI, identify endpoint format support, produce a finite HRTF binaural test render, and record why any device rejected 5.1. This is a successful feasibility sprint even before the full UI exists.

---

## 17. Official technical references

All version-sensitive references below were checked on 13 December 2026. Recheck before implementation or release.

### Rust crates and SDKs

- [Symphonia 0.6.1 crate page](https://docs.rs/crate/symphonia/latest) — current decoder version, formats, codecs and feature flags.
- [Symphonia 0.6.1 Cargo feature list](https://docs.rs/crate/symphonia/0.6.1/features) — enable only the required codecs/containers.
- [Rubato 5.1.1 documentation](https://docs.rs/rubato/latest/rubato/) — chunked resampling and real-time considerations.
- [rtrb 0.4.1 crate page](https://docs.rs/crate/rtrb/latest) — SPSC ring buffer.
- [Windows crate 0.101.0](https://docs.rs/crate/windows/latest) — Win32, COM and WinRT bindings.
- [eframe 0.38.0](https://docs.rs/crate/eframe/latest) — Rust native GUI framework.
- [Steam Audio 4.8.1 releases](https://github.com/ValveSoftware/steam-audio/releases) — SDK release history.
- [Steam Audio C API downloads](https://valvesoftware.github.io/steam-audio/downloads.html) — SDK download and license agreement.
- [Steam Audio C API programmer guide](https://valvesoftware.github.io/steam-audio/doc/capi/guide.html) — HRTF and C API setup.
- [Steam Audio repository license](https://github.com/ValveSoftware/steam-audio/blob/master/LICENSE.md) — source repository license; review SDK download terms separately.
- [flacenc 0.5.1 documentation](https://docs.rs/flacenc/latest/flacenc/) — optional FLAC encoder; documentation notes early development/API change risk.

### Microsoft Windows audio

- [WASAPI overview](https://learn.microsoft.com/en-us/windows/win32/coreaudio/wasapi)
- [IAudioClient3](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nn-audioclient-iaudioclient3)
- [IAudioClient3 shared-mode initialisation](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient3-initializesharedaudiostream)
- [IAudioClient::IsFormatSupported](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-isformatsupported)
- [Windows device formats](https://learn.microsoft.com/en-us/windows/win32/coreaudio/device-formats)
- [Windows channel mask](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/channel-mask)
- [Exclusive-mode streams](https://learn.microsoft.com/en-us/windows/desktop/coreaudio/exclusive-mode-streams)
- [ISpatialAudioObjectRenderStream](https://learn.microsoft.com/en-us/windows/win32/api/spatialaudioclient/nn-spatialaudioclient-ispatialaudioobjectrenderstream)

---

## Final recommendation

Treat this as a serious systems/DSP engineering project, not a novelty 8D converter. The strongest implementation order is:

**Headless audio engine → reliable stereo playback → 8D/HRTF binaural → measured 5.1 upmix → verified 5.1 speaker output → shared offline WAV export → desktop UI → v1.0 hardening → 7.1 and FLAC in v1.1.**

The product succeeds when its output is correctly routed, stable over long playback, measurable in tests, and genuinely useful in level-matched listening sessions—not merely when the UI shows a rotating 3D speaker animation.
