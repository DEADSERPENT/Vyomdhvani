# DSP algorithms and measured behaviour

All numbers below were measured on this codebase (release builds unless stated) against synthetic
fixtures, an independent decoder/meter (ffmpeg), and real commercially mastered music.

## Decoding

Symphonia 0.6.1 (MP3, AAC-LC, FLAC, Vorbis, WAV/PCM; MP4/M4A container). Format is detected from
content, not the file extension (two `.mp3` test files are in fact AAC).

* **Independent verification:** decoded output was compared sample-for-sample with ffmpeg on an MP3 and
  two AAC files. Lag 0 frames, **SNR 122 to 134 dB**, i.e. effectively bit-identical.
* Speed: a 3-minute MP3 decodes in 0.7 s (about 265x real time).

## Resampling (`audio-resample`)

Rubato asynchronous sinc, fixed ratio, runs on the decoder thread.

* Duration exact for 44.1/48/96/22.05 kHz conversions (frame count equals `round(n * out/in)`).
* Passband flat to within 0.1 dB up to 18 kHz (about -1 dB at 20 kHz).
* Stopband **better than 80 dB** (measured -101 dB at 22 kHz-equivalent offsets, below -138 dB beyond 23 kHz).
* Chunk boundaries are seamless (chunked feeding equals single-call to 1e-5).
* The FFT resampler was rejected: it measured only -58 dB just above Nyquist.

## True-peak limiter (`audio-dsp`)

Lookahead brickwall. Detection runs on a **4x oversampled** signal (32-tap Blackman-windowed sinc),
so the ceiling is held in dBTP, not just in sample peak. Required gain is window-minimised then
box-averaged over the lookahead (1.5 ms), which guarantees every output sample is at or below the
ceiling; release recovers toward unity but never above the requirement. Latency is lookahead plus
interpolation context (87 frames at 48 kHz). Disabled means true bypass with no added latency.

* Measured on a track with +0.92 dBTP source peaks: with a -1.0 dB ceiling, the earlier sample-peak
  design reached **-0.59 dBTP** (0.41 dB over). The true-peak design holds **-1.00 dBTP** in every mode
  (own meter) and **-1.0 dBFS** by ffmpeg's EBU R128 true-peak meter.
* Below the ceiling the limiter does not touch the audio (output equals input, bit for bit).

## Equaliser

Up to 10 bands in the engine, seven in the interface (bell, low shelf, high shelf; RBJ biquads, transposed direct form II, f64 state). Bands
at 0 dB are skipped, so a flat EQ is bit-exact. The plotted curve in the UI is computed by the same
coefficient code.

## 8D orbit (stereo)

Mid/side split. The mid component is panned by an equal-power law driven by `depth * sin(phase)`; the
side component is untouched. Centre gain is normalised to unity. At 0% mix the output is bit-identical to
the input. This is a lateral pan, not binaural.

## HRTF orbit and virtual speakers (`audio-hrtf`)

Steam Audio 4.8.1, loaded from `phonon.dll` at run time (graceful fallback if absent). Generic HRTF.

* **HRTF orbit:** mid signal rendered through the HRTF at a direction that circles the listener through
  the full 360 degrees (optional elevation); the side signal stays in place; wet/dry blend.
* **Virtual 5.1/7.1 headphones:** every speaker feed is its **own HRTF point source** at its own azimuth
  (ITU-R BS.775-style: 5.1 at +-30, 0, +-110; 7.1 sides +-90, backs +-150), each rendered by its own binaural
  effect and the pairs **summed** with headroom 1/sqrt(n). LFE has no direction: equal to both ears.
  Tested: summation is linear (two feeds equal the sum of two single-feed renders), mirror symmetry,
  room rotation (a yaw hook for head tracking), custom layouts. Steam Audio's own virtual-surround effect is
  kept as a test reference only.
* Internal block 128 frames; callers may use any block size (output is block-size independent, bit for bit).
  Latency exactly 128 frames, compensated across modes.
* The generic HRTF is not personalised; externalisation varies between listeners.

## Stereo to 5.1 / 7.1 upmix (`audio-upmix`)

An upmix, not a recovery of discrete channels. Centre is extracted from correlated, centred material only
(adaptive correlation and balance, smoothed); front channels give up exactly the extracted share with a
power-preserving centre gain. Surrounds come from the difference signal through all-pass decorrelators
(bounded to about 15 ms), muted for phase-inverted input and for hard-panned sources. 7.1 gives sides and
backs separate decorrelator paths. LFE is silent unless a synthetic feed is enabled. Bass management is a
separate stage (LR4 crossover, 80 Hz default; low and high branches sum flat).

On real pop masters the rears sit about 16 dB below the fronts and the centre carries the lead vocal.

## Exports

* WAV: PCM 16/24/32 and float32, `WAVEFORMATEXTENSIBLE` with channel mask, TPDF dither when reducing
  depth, temp-file then validated rename.
* FLAC 16/24-bit (flacenc 0.5.1), lossless, validated by decoding the written file with an independent decoder
  and requiring bit-exact samples. Two upstream issues are worked around and covered by tests:
  1. STREAMINFO minimum block size must exclude the short final block (spec). `flacenc` includes it, which
     makes strict readers (Symphonia) reject the stream; the two bytes are patched.
  2. `flacenc`'s fixed-predictor path is very inefficient at 24-bit (173% of raw). 24-bit uses LPC only
     (about 86% of raw). libFLAC reaches about 73% on the same audio, so FLAC files are valid and
     lossless but larger than a libFLAC encode. 16-bit reaches about 64%.

## Performance (release, 48 kHz stereo, share of one core at real time)

Orbit 3.6% (debug build) / HRTF orbit about 6% / virtual 5.1 about 10% (debug build). Full-file true-peak analysis
of a 3-minute track: 1.1 s.
