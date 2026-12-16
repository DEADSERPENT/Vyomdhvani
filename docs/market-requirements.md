# What professional sound-design and mastering software is expected to do

Researched 2026-12-14 from vendor documentation and trade press (sources at the end), then compared with
what Vyomdhvani does today. This drives the build order; it is not a feature promise.

## What the field expects

**Spatial / immersive tools** (Dolby Atmos Renderer, Apple Spatial, L-ISA, 360 Reality Audio)
- Beds plus objects: up to 128 inputs defined as channel beds or positioned objects, with position metadata.
- A 3D object panner (azimuth, elevation, distance) with automation.
- Monitoring on arbitrary speaker layouts, with 7.1.4 as the working reference, and a binaural render for headphones.
- Loudness and true-peak metering across the whole programme, and renders that can be delivered and re-checked.

**Professional DAWs and mastering tools** (REAPER, Pyramix, Sequoia, Samplitude, Mixbus)
- Low-latency driver support (ASIO), sample-accurate automation, automation versioning and snapshots.
- Metering to broadcast standards: VU, PPM, inter-sample peak, LUFS, phase and spatial checks.
- Plugin hosting (VST3, CLAP, AU), delay compensation, undo and redo, sessions that reopen exactly.
- Preset management and recall; batch rendering with reports.

## Where Vyomdhvani stands

| Expectation | Today | Next |
|---|---|---|
| Arbitrary speaker layouts | Model, presets to 22.2, validation, files (tested). Not in the engine or UI | Editor with draggable speakers, VBAP panner, render to any channel count |
| Beds and objects, 3D panner, automation | Single stereo source; orbit effect only | Per-source position and paths (Stage 2) |
| Binaural monitoring | HRTF orbit, virtual 5.1/7.1, custom SOFA HRTFs (tested on real sets) | Head-tracking provider |
| Loudness and true-peak metering | Integrated, range, momentary, short-term, true peak (verified against ffmpeg); live peak, headroom, clip count | Live loudness meter, spectrum, vectorscope |
| Session recall, undo and redo | Versioned session file; undo and redo of parameter edits (Ctrl+Z, Ctrl+Y) | Undo history saved with the session |
| Reorderable processing chain, per-effect bypass | Fixed order | Reorderable chain (this milestone) |
| Plugin hosting | None | After the native chain is stable |
| Low-latency driver (ASIO) | WASAPI shared mode, IAudioClient3 where the driver allows | Evaluate exclusive mode / ASIO |
| Batch export with reports | Done: validated files, loudness, true peak | Report files, export history |

## Visual and interaction expectations
Professional tools favour dense, readable instrumentation over decoration: large clear meters, a visible signal
path, direct manipulation (drag a speaker or object in the 3D scene), numeric entry for every control, undo for
every edit, and honest labelling of what is measured versus estimated. Animation is used to show real state
(levels, position, activity), not to decorate.

## Sources
- Dolby Atmos for content creators: https://professional.dolby.com/Dolby-Atmos-for-content-creators/
- Dolby Atmos studio configuration: https://developer.dolby.com/dolby-games/tools-media/studio-resources/Atmos-in-studio
- Sound On Sound, Atmos-capable DAWs: https://www.soundonsound.com/reviews/atmos-capable-daws
- Focusrite Group Immersive Audio Expert Guide: https://www.adam-audio.com/content/uploads/2024/09/Focusrite-Group-Immersive-Audio-Expert-Guide.pdf
- Pyramix key features: https://merging.com/products/pyramix/key-features
- REAPER: https://www.reaper.fm/about.php
