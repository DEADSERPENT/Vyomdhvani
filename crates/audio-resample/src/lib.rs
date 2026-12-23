//! Streaming sample-rate conversion on Rubato's asynchronous sinc resampler (fixed ratio).
//! Chosen over the FFT resampler because the latter measured only -58 dB rejection just above
//! Nyquist (see tests); the sinc resampler meets the blueprint's -80 dB target.
//!
//! Resampling runs on the decoder worker, not the render thread: the render path only ever sees
//! audio already at the endpoint rate. State is kept across calls, so chunk boundaries are
//! seamless and the output length matches the exact rate ratio.

use audio_types::AudioBuffer;
use audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, FixedAsync, Indexing, Resampler, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};

const CHUNK_FRAMES: usize = 1024;

pub struct StreamResampler {
    rs: Box<dyn Resampler<f32>>,
    channels: usize,
    in_rate: u32,
    out_rate: u32,
    pending: Vec<f32>,
    out_chunk: Vec<f32>,
    skip_frames: usize,
    /// Samples at the front of `pending` that have been processed and are removed in one go at the end of `process`.
    read: usize,
    total_in: u64,
    emitted: u64,
    /// Built with `new_adaptive`: the ratio can be trimmed while streaming, so even equal rates go through the converter.
    adaptive: bool,
}

/// Table oversampling of the sinc interpolator.
pub const OVERSAMPLING: usize = 256;
pub const WINDOW_NAME: &str = "Blackman-Harris (2nd order)";

/// Filter length for a conversion. Steep down-conversions (192 kHz to 44.1 kHz is 4.35:1) need a longer filter to stay
/// flat to 20 kHz.
pub fn sinc_len_for(in_rate: u32, out_rate: u32) -> usize {
    if in_rate as f64 / out_rate.max(1) as f64 > 2.5 {
        1024
    } else {
        512
    }
}

/// How a conversion is done, for the inspector. Describes `StreamResampler::new(in_rate, out_rate, ..)` exactly.
#[derive(Clone, Debug, PartialEq)]
pub struct Description {
    /// False when the rates match and audio passes through bit-exactly.
    pub active: bool,
    pub library: &'static str,
    pub kind: &'static str,
    pub sinc_len: usize,
    pub oversampling: usize,
    pub window: &'static str,
    pub length_rule: &'static str,
}

pub fn describe(in_rate: u32, out_rate: u32) -> Description {
    Description {
        active: in_rate != out_rate,
        library: "Rubato",
        kind: "asynchronous sinc interpolation, cubic",
        sinc_len: sinc_len_for(in_rate, out_rate),
        oversampling: OVERSAMPLING,
        window: WINDOW_NAME,
        length_rule: "output frames = round(input frames x output rate / input rate); filter delay removed, tail flushed",
    }
}

impl StreamResampler {
    pub fn new(in_rate: u32, out_rate: u32, channels: usize) -> Result<Self, String> {
        let params = SincInterpolationParameters {
            // Steep down-conversions (192 kHz to 44.1 kHz is 4.35:1) need a longer filter to stay flat to 20 kHz.
            sinc_len: sinc_len_for(in_rate, out_rate),
            f_cutoff: None,
            oversampling_factor: OVERSAMPLING,
            interpolation: SincInterpolationType::Cubic,
            window: WindowFunction::BlackmanHarris2,
        };
        let rs: Box<dyn Resampler<f32>> = Box::new(
            Async::<f32>::new_sinc(
                out_rate as f64 / in_rate as f64,
                1.1,
                &params,
                CHUNK_FRAMES,
                channels,
                FixedAsync::Input,
            )
            .map_err(|e| format!("resampler construction failed: {e}"))?,
        );
        let out_chunk = vec![0.0; rs.output_frames_max() * channels];
        let skip_frames = rs.output_delay();
        Ok(Self {
            rs,
            channels,
            in_rate,
            out_rate,
            pending: Vec::new(),
            out_chunk,
            skip_frames,
            read: 0,
            total_in: 0,
            emitted: 0,
            adaptive: false,
        })
    }

    /// A converter whose ratio can be trimmed with [`set_drift_trim`](Self::set_drift_trim). It never bypasses the filter,
    /// not even when both rates match, because two devices at the same nominal rate still drift apart.
    /// The exact-length rule of `finish` does not apply once a trim has been set.
    pub fn new_adaptive(in_rate: u32, out_rate: u32, channels: usize) -> Result<Self, String> {
        let mut r = Self::new(in_rate, out_rate, channels)?;
        r.adaptive = true;
        Ok(r)
    }

    /// Trim the conversion ratio by `relative` (1.0 = nominal, 1.0001 = 100 ppm more output per input frame), ramped over
    /// the next chunk so there is no step in the output. Limited to the converter's range of 1 / 1.1 to 1.1.
    pub fn set_drift_trim(&mut self, relative: f64) -> Result<(), String> {
        if !self.adaptive {
            return Err("drift trim needs a converter made with new_adaptive".to_string());
        }
        self.rs
            .as_adjustable()
            .ok_or_else(|| "this converter cannot change its ratio".to_string())?
            .set_resample_ratio_relative(relative, true)
            .map_err(|e| format!("drift trim rejected: {e}"))
    }

    pub fn is_passthrough(&self) -> bool {
        self.in_rate == self.out_rate && !self.adaptive
    }

    fn expected_total(&self) -> u64 {
        (self.total_in as f64 * self.out_rate as f64 / self.in_rate as f64).round() as u64
    }

    fn run_chunk(&mut self, partial_len: Option<usize>, out: &mut Vec<f32>) -> Result<(), String> {
        let need = self.rs.input_frames_next();
        let ch = self.channels;
        let start = self.read;
        self.pending
            .resize(self.pending.len().max(start + need * ch), 0.0);
        let input = InterleavedSlice::new(&self.pending[start..start + need * ch], ch, need)
            .map_err(|e| e.to_string())?;
        let max_out = self.out_chunk.len() / ch;
        let mut output = InterleavedSlice::new_mut(&mut self.out_chunk[..], ch, max_out)
            .map_err(|e| e.to_string())?;
        let indexing = partial_len.map(|n| Indexing {
            input_offset: 0,
            output_offset: 0,
            partial_len: Some(n),
            active_channels_mask: None,
        });
        let (nin, nout) = self
            .rs
            .process_into_buffer(&input, &mut output, indexing.as_ref())
            .map_err(|e| e.to_string())?;
        let _ = output; // the output view borrows `out_chunk`; it ends here so the chunk can be read below
        self.read = (self.read + nin * ch).min(self.pending.len());

        let mut produced = &self.out_chunk[..nout * ch];
        let skip = self.skip_frames.min(nout);
        self.skip_frames -= skip;
        produced = &produced[skip * ch..];
        out.extend_from_slice(produced);
        self.emitted += (produced.len() / ch) as u64;
        Ok(())
    }

    /// Append resampled audio for `input` (interleaved) to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), String> {
        if self.is_passthrough() {
            out.extend_from_slice(input);
            return Ok(());
        }
        self.total_in += (input.len() / self.channels) as u64;
        self.pending.extend_from_slice(input);
        while (self.pending.len() - self.read) / self.channels >= self.rs.input_frames_next() {
            self.run_chunk(None, out)?;
        }
        // Remove everything consumed in one move. Doing it per chunk made a long input quadratic in its length.
        self.pending.drain(..self.read);
        self.read = 0;
        Ok(())
    }

    /// Flush the filter tail. After this the total output length equals the exact rate ratio.
    pub fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), String> {
        if self.is_passthrough() {
            return Ok(());
        }
        let ch = self.channels;
        let want = self.expected_total();
        let start_len = out.len();
        let carried = self.pending.len() / ch;
        let mut first = true;
        let mut guard = 0;
        while self.emitted < want && guard < 64 {
            let valid = if first { carried } else { 0 };
            first = false;
            self.run_chunk(Some(valid), out)?;
            guard += 1;
        }
        // Trim any overshoot from the final chunk.
        let over = self.emitted.saturating_sub(want) as usize;
        if over > 0 {
            out.truncate(out.len() - over * ch);
            self.emitted = want;
        }
        let _ = start_len;
        self.pending.clear();
        self.read = 0;
        Ok(())
    }

    pub fn reset(&mut self) {
        self.rs.reset();
        self.pending.clear();
        self.read = 0;
        self.skip_frames = self.rs.output_delay();
        self.total_in = 0;
        self.emitted = 0;
    }
}

/// Offline convenience: convert a whole buffer.
pub fn resample_buffer(input: &AudioBuffer, out_rate: u32) -> Result<AudioBuffer, String> {
    let mut rs = StreamResampler::new(input.spec.sample_rate, out_rate, input.spec.channels)?;
    let mut out = AudioBuffer {
        spec: input.spec,
        samples: Vec::new(),
    };
    out.spec.sample_rate = out_rate;
    rs.process(&input.samples, &mut out.samples)?;
    rs.finish(&mut out.samples)?;
    Ok(out)
}

/// Keeps two free-running clocks in step. Feed it the fill level of the buffer between them (in frames) at a steady rate;
/// it returns the ratio trim for [`StreamResampler::set_drift_trim`]. A buffer that is filling means the producer is faster
/// than the consumer, so the converter is asked to take more input per output frame, and the other way round. The integral
/// term learns the constant offset between the clocks (real crystals are within about 100 ppm), the proportional term keeps
/// the level at its target, and the result is limited to `max_ppm` so a glitch cannot bend pitch audibly.
pub struct DriftController {
    target: f64,
    kp: f64,
    ki: f64,
    integral: f64,
    max_trim: f64,
}

impl DriftController {
    /// `target_fill` is the buffer level to hold, in frames; `max_ppm` the largest trim (500 is typical).
    pub fn new(target_fill: f64, max_ppm: f64) -> Self {
        Self {
            target: target_fill,
            kp: 4.0e-6,
            ki: 2.0e-7,
            integral: 0.0,
            max_trim: max_ppm * 1e-6,
        }
    }

    /// One control step; `dt_secs` is the time since the previous call. Returns the relative ratio, 1.0 = no trim.
    pub fn update(&mut self, fill_frames: f64, dt_secs: f64) -> f64 {
        let err = fill_frames - self.target;
        self.integral = (self.integral + err * dt_secs)
            .clamp(-self.max_trim / self.ki, self.max_trim / self.ki);
        let trim = (self.kp * err + self.ki * self.integral).clamp(-self.max_trim, self.max_trim);
        1.0 - trim
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_diagnostics as diag;

    fn rms_db(b: &AudioBuffer, ch: usize) -> f64 {
        let n = b.spec.channels;
        // Middle half only: excludes the start-up transient and the abrupt end of the test tone.
        let (from, to) = (b.frames() / 4, b.frames() * 3 / 4);
        let v: Vec<f64> = b
            .samples
            .chunks_exact(n)
            .skip(from)
            .take(to - from)
            .map(|f| f[ch] as f64)
            .collect();
        diag::dbfs((v.iter().map(|x| x * x).sum::<f64>() / v.len() as f64).sqrt())
    }

    #[test]
    fn the_description_matches_what_the_converter_uses() {
        assert!(!describe(48000, 48000).active);
        assert!(describe(44100, 48000).active);
        assert_eq!(describe(44100, 48000).sinc_len, 512);
        assert_eq!(describe(96000, 44100).sinc_len, 512);
        assert_eq!(describe(192000, 44100).sinc_len, 1024);
        assert_eq!(describe(192000, 48000).sinc_len, 1024);
        assert_eq!(
            describe(48000, 192000).sinc_len,
            512,
            "up-conversion does not need the longer filter"
        );
        let d = describe(44100, 48000);
        assert_eq!((d.library, d.oversampling), ("Rubato", OVERSAMPLING));
        assert!(d.length_rule.contains("round("));
    }

    #[test]
    fn duration_is_preserved_for_common_ratios() {
        for (a, b) in [
            (44100, 48000),
            (48000, 44100),
            (96000, 48000),
            (22050, 48000),
        ] {
            let input = diag::sine(a, 2.0, 1000.0, 0.5, 2);
            let out = resample_buffer(&input, b).unwrap();
            let expected = (input.frames() as f64 * b as f64 / a as f64).round() as usize;
            assert_eq!(out.frames(), expected, "{a}->{b}");
        }
    }

    #[test]
    fn passband_amplitude_is_flat_within_tenth_of_db() {
        // Flat across the audible band, including 20 kHz (see tests/quality.rs for the full measurements).
        for f in [100.0, 1000.0, 10000.0, 18000.0, 20000.0] {
            let input = diag::sine(44100, 2.0, f, 0.5, 1);
            let out = resample_buffer(&input, 48000).unwrap();
            let d = rms_db(&out, 0) - rms_db(&input, 0);
            assert!(d.abs() < 0.02, "{f} Hz: {d} dB");
        }
    }

    #[test]
    fn out_of_band_tone_is_rejected() {
        // Gate: >= 80 dB rejection once the tone is 0.5 kHz past the output Nyquist
        // (measured: -101 dB at 22.0 kHz-equivalent offsets, below -138 dB beyond 23 kHz).
        for (rate_in, f) in [
            (48000, 22800.0),
            (48000, 23500.0),
            (96000, 24000.0),
            (96000, 30000.0),
        ] {
            let input = diag::sine(rate_in, 2.0, f, 0.5, 1);
            let out = resample_buffer(&input, 44100).unwrap();
            let rel = rms_db(&out, 0) - rms_db(&input, 0);
            assert!(
                rel < -80.0,
                "{rate_in} Hz in, {f} Hz tone: rejection only {rel} dB"
            );
        }
    }

    #[test]
    fn chunked_feeding_matches_single_call() {
        let input = diag::pink_noise(44100, 1.5, 0.4, 2);
        let whole = resample_buffer(&input, 48000).unwrap();
        let mut rs = StreamResampler::new(44100, 48000, 2).unwrap();
        let mut out = Vec::new();
        for piece in input.samples.chunks(777 * 2) {
            rs.process(piece, &mut out).unwrap();
        }
        rs.finish(&mut out).unwrap();
        assert_eq!(out.len(), whole.samples.len());
        let max_diff = out
            .iter()
            .zip(&whole.samples)
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(max_diff < 1e-5, "chunk boundary discontinuity {max_diff}");
    }

    #[test]
    fn same_rate_is_bit_exact_passthrough() {
        let input = diag::pink_noise(48000, 0.5, 0.4, 2);
        assert_eq!(
            resample_buffer(&input, 48000).unwrap().samples,
            input.samples
        );
    }
}
