# Export quality

What an export does to the audio, what is guaranteed, and how each claim is checked. The same figures are
shown on the Export page under Quality, computed from the settings chosen.

## Maximum quality

The **Maximum quality** button on the Export page selects WAV 32-bit float at the source's own sample rate.
Nothing is requantised, dithered or resampled. Untouched audio is an exact copy of the decoded source; processed
audio is stored exactly as the engine produced it. This is also the default.

## What is guaranteed

| Claim | How it is checked |
|---|---|
| Audio already at the target bit depth is written **exactly**, sample for sample, in WAV and FLAC at 16 and 24 bits, mono, stereo and 5.1, including both extremes of the range and digital silence | `crates/audio-export/tests/fidelity.rs`; end to end through the real export path with the limiter on in `exporting_untouched_audio_gives_an_exact_copy_at_every_depth_with_the_limiter_on` |
| Float32 and 32-bit integer WAV keep every sample | same tests |
| Audio that is not on the target grid (processed audio, or a deeper source) gets TPDF dither of ±1 LSB: no DC offset, error between 0.2 and 1 LSB RMS | `off_grid_audio_is_dithered_without_dc_or_gain_error` |
| Silence stays silent: exact zeros are never dithered | grid test includes a silent stretch |
| The sample-rate converter is flat within 0.01 dB from 20 Hz to 20 kHz on every common conversion, with distortion plus noise below −110 dB (measured −129 to −148 dB) | `crates/audio-resample/tests/quality.rs` |
| Content above the output's Nyquist does not alias back (below −100 dB; measured −143 to −155 dB), and rate increases leave no images (below −100 dB; measured −143 to −160 dB) | same |
| The converter agrees with an independent reference (scipy polyphase, Kaiser β 14) to **−111 to −139 dB** in the audible band, gain within 0.0002 dB, after fitting out its fixed sub-sample delay | `tools/resample-check.py` |
| Processing runs in 32-bit float (EQ filter state in 64-bit); a 24-bit file passes through with no loss | graph and export tests |

## Sample rates and formats

Targets: keep source, 44.1, 48, 88.2, 96, 176.4 and 192 kHz. Formats: WAV 16, 24 and 32-bit integer, 32-bit
float; FLAC 16 and 24-bit. The true-peak limiter (default −1.0 dBTP) only reduces peaks above its ceiling;
switched off, the render is unlimited and the reported true peak says whether it clipped.

While nothing in the chain changes the audio and the ceiling is at its default, the limiter is left out, so loud songs
are copied exactly too. It stays in for a whole-number format when the decoded source has samples past full scale, and
whenever the user has set a ceiling. When it acts it aims 0.2 dB under the ceiling, so the true peak of the written file
stays at or below it.

## The Studio mix

The mix is rendered from a copy of the session taken when the export starts, then goes through the same steps as a file. In
32-bit float with nothing else on, it is sample for sample what the timeline plays, and an untouched track is bit-exact. A
missing audio file or a target the session reads from stops the export. Evidence: `evidence/M3-studio-mix-export.log`, checked
by `tools/mix-export-check.py`.

## Independent reference check

`tools/audio-reference-check.py` judges files the application wrote with libsndfile, ffmpeg, numpy and scipy: exact copies
of 13 songs in four formats, loudness and true peak against ffmpeg, EQ against the RBJ formulas, compressor and gate
against their curves, limiter at 16 times oversampling, pan and balance gains, dither level and rate conversion. Results:
`evidence/export-reference-check.log`.

## What no export can do

- Restore detail a lossy source (MP3, AAC, Opus, Vorbis) already discarded. The Quality readout says so.
- Add content above the source's own Nyquist when raising the sample rate.
- Reduce to 16 bits without a noise floor. TPDF dither puts it near −96 dBFS and turns rounding error into
  steady noise rather than distortion. Noise-shaped dither is not offered.

## Changes made in this pass

- The writer scaled integer samples by 2^(N−1) − 1 while decoders divide by 2^(N−1), and dithered every
  sample. Untouched 16-bit audio came back with about half its samples changed. It now uses the decoders'
  scale and writes on-grid samples exactly.
- The resampler's filter was lengthened from 256 to 512 taps. 96 kHz to 44.1 kHz was 0.55 dB down at 20 kHz;
  it is now flat. All other conversions were already flat and stay so.
- A stale comment claimed the converter rolled off from 18 kHz; it did not, and the tests now say so.
