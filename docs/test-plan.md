# Test plan

## Principles

* Every DSP claim is a measurement, with an independent reference where one exists (ffmpeg for decoding and
  EBU R128 true peak; spec-conformance parsing for FLAC).
* Synthetic fixtures prove correctness against known answers; **real music** proves robustness.
* Tests that need a licensed binary (`phonon.dll`) or private test music skip when absent, and **fail** when
  `VYOM_REQUIRE_SDK=1` / `VYOM_REQUIRE_TEST_AUDIO=1` is set. CI has neither; release builds and developer machines have both.

## Running

```
cargo test --workspace                                              # unit + integration (skips SDK/music tests if absent)
$env:VYOM_REQUIRE_SDK=1; $env:VYOM_REQUIRE_TEST_AUDIO=1
cargo test --release --workspace                                    # everything, strict
cargo test --release -p audio-engine --test real_audio -- --nocapture   # real-music suite with the measurements printed
cd frontend; npm test; npm run typecheck; npm run build
python tools/gen_licenses.py                                        # licence gate + notices
cargo run --release -p audio-lab -- soak --minutes 120 --device <name> --volume 0.05   # long-run soak
```

## Coverage by area

| Area | What is verified |
|---|---|
| Types | Windows channel masks (`0x3`, `0x3F`, `0x60F`, `0x63F`) and layout order |
| Decode | Real MP3 and AAC vs ffmpeg (SNR over 120 dB), header/duration consistency, no dropped packets, content-based format detection |
| Resample | Exact length, passband flatness, stopband over 80 dB, chunk continuity, bit-exact passthrough; full-length real files 44.1 to 48 kHz |
| EQ / crossover | Flat EQ bit-exact, designed gains, LR4 sums flat |
| Limiter | True-peak ceiling on synthetic inter-sample overshoot, on loud noise with bursts, and on real hot masters in every mode and two ceilings; transparent below the ceiling |
| Upmix | Mono stays front, hard-pan does not collapse, anti-phase mutes surrounds, LFE silent, power preserved, 7.1 separate paths; real music sanity |
| Bass management | Lows routed to LFE, centre high-passed, requires an LFE channel |
| HRTF (real SDK) | Left/right placement, per-speaker azimuths, linear summation, LFE to both ears, headroom, room rotation, 7.1 sides, custom layouts, exact latency, block-size independence, create/destroy stability, agreement with Steam Audio's own virtual surround |
| Graph | Output independent of block size, padded-latency equality (HRTF dry equals padded bypass bit-for-bit), crossfade without clicks, invalid combinations rejected |
| Engine | Play to end, exact sample match after fade-in, pause/resume, seek without stale audio, rapid seeks converge, live mode and layout changes, 100 open/play/stop cycles, resampling, live equals offline (1e-6) |
| Export | WAV header validation, FLAC bit-exact round trip for mono, stereo, 5.1 and 7.1 at 16/24-bit, FLAC smaller than PCM on real music, cancel leaves no files, no overwrite, bad input handled |
| Presets | Atomic save, versioned load, path-traversal and reserved-name rejection, strict range validation |
| Logging | Path scrubbing (no user paths or file names), rotation |
| WASAPI | Format construction, notification callbacks, clean register/unregister |
| Frontend | Type check, formatting utilities, store behaviour against the simulated engine |
| Licences | Gate on unknown/disallowed licences; notices regenerated |

## Manual and hardware checks (record results in `device-compatibility.md`)

1. Channel test on every supported layout: each channel reaches exactly one speaker, in order.
2. Unplug and replug the active device during playback; change the Windows default device.
3. 2-hour soak: zero underruns, flat working set.
4. Listening evaluation, level matched, blinded where practical: mono voice, sparse acoustic, dense pop/rock, wide electronic,
   orchestral, live ambience, low-bitrate and clipped sources. Rate vocal clarity, front-image stability, surround naturalness,
   bass, fatigue, externalisation and preference separately from the measurements.
5. Clean install and uninstall of the installer on a fresh Windows 11 machine.

## Release gate

All P0 requirements pass; critical bugs closed or documented; supported-endpoint matrix published; installer verified on a clean
machine; licence gate green; notices bundled.
