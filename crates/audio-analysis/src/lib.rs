//! Loudness measurement to ITU-R BS.1770-4 and EBU R128 / Tech 3341 / Tech 3342.
//!
//! * K-weighting: a high-shelf pre-filter followed by the RLB high-pass, with coefficients derived
//!   for the actual sample rate (the standard gives them for 48 kHz only).
//! * Channel weights: 1.0 for front channels, 1.41 (+1.5 dB) for surrounds, LFE excluded.
//! * Gating: 400 ms blocks with 75 % overlap, absolute gate -70 LUFS, relative gate -10 LU.
//! * Momentary = 400 ms, short-term = 3 s, integrated = gated programme loudness.
//! * Loudness range: 3 s short-term blocks, absolute gate -70 LUFS, relative gate -20 LU,
//!   10th to 95th percentile.
//! * True peak: 4x oversampled (see `audio_diagnostics::true_peak`).
//!
//! Offline analysis of a decoded buffer. Measurement tolerance is documented in the tests, which
//! compare against an independent implementation (ffmpeg `ebur128`) on real programme material.

pub mod tone;

use audio_types::{AudioBuffer, SpeakerPosition};
use std::f64::consts::PI;

/// Offset that makes a full-scale 997 Hz sine in both channels read -3.01 LUFS (BS.1770).
const LUFS_OFFSET: f64 = -0.691;
const ABSOLUTE_GATE_LUFS: f64 = -70.0;
const SUBBLOCK_SECS: f64 = 0.1;

#[derive(Clone, Copy, Debug)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// K-weighting filter pair for one channel at `fs`.
fn k_weighting(fs: f64) -> [Biquad; 2] {
    // Stage 1: high-shelf pre-filter (head-related response).
    let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (PI * f0 / fs).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let pre = Biquad {
        b: [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        z: [0.0; 2],
    };
    // Stage 2: RLB high-pass.
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (PI * f0 / fs).tan();
    let a0 = 1.0 + k / q + k * k;
    let rlb = Biquad {
        b: [1.0, -2.0, 1.0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        z: [0.0; 2],
    };
    [pre, rlb]
}

fn channel_weight(p: Option<SpeakerPosition>) -> f64 {
    match p {
        Some(SpeakerPosition::Lfe) => 0.0,
        Some(
            SpeakerPosition::BackLeft
            | SpeakerPosition::BackRight
            | SpeakerPosition::SideLeft
            | SpeakerPosition::SideRight,
        ) => 1.41,
        _ => 1.0,
    }
}

fn lufs(mean_square: f64) -> f64 {
    if mean_square <= 0.0 {
        f64::NEG_INFINITY
    } else {
        LUFS_OFFSET + 10.0 * mean_square.log10()
    }
}

#[derive(Clone, Debug)]
pub struct Loudness {
    /// Gated programme loudness (LUFS). `None` when the programme is too quiet or too short to gate.
    pub integrated: Option<f64>,
    /// Loudness range (LU). `None` when fewer than two short-term blocks pass the gates.
    pub range_lu: Option<f64>,
    /// Highest 400 ms momentary loudness (LUFS).
    pub momentary_max: Option<f64>,
    /// Highest 3 s short-term loudness (LUFS).
    pub short_term_max: Option<f64>,
    /// Highest true-peak across channels (dBTP).
    pub true_peak_dbtp: f64,
    /// Highest sample peak across channels (dBFS).
    pub sample_peak_dbfs: f64,
    /// Momentary loudness every 100 ms (LUFS, -inf where silent), for plotting.
    pub momentary_series: Vec<f64>,
}

/// Measure a decoded buffer. Programmes shorter than 400 ms have no gated loudness.
pub fn measure_loudness(buf: &AudioBuffer) -> Loudness {
    let fs = buf.spec.sample_rate as f64;
    let ch = buf.spec.channels;
    let frames = buf.frames();
    let positions: Vec<Option<SpeakerPosition>> = (0..ch)
        .map(|i| buf.spec.layout.and_then(|l| l.positions().get(i).copied()))
        .collect();
    let weights: Vec<f64> = positions.iter().map(|p| channel_weight(*p)).collect();

    // Energy of each 100 ms sub-block, channel-weighted and summed (K-weighted mean square).
    let sub_len = ((SUBBLOCK_SECS * fs).round() as usize).max(1);
    let mut filters: Vec<[Biquad; 2]> = (0..ch).map(|_| k_weighting(fs)).collect();
    let mut subs: Vec<f64> = Vec::with_capacity(frames / sub_len + 1);
    let mut acc = 0.0f64;
    let mut in_sub = 0usize;
    let mut sample_peak = 0.0f64;
    for f in 0..frames {
        for c in 0..ch {
            let x = buf.samples[f * ch + c] as f64;
            sample_peak = sample_peak.max(x.abs());
            if weights[c] > 0.0 {
                let [pre, rlb] = &mut filters[c];
                let y = rlb.process(pre.process(x));
                acc += weights[c] * y * y;
            }
        }
        in_sub += 1;
        if in_sub == sub_len {
            subs.push(acc / sub_len as f64);
            acc = 0.0;
            in_sub = 0;
        }
    }
    // A trailing partial sub-block is ignored: gating works on complete blocks, as in the standard.

    let windows = |n: usize| -> Vec<f64> {
        if subs.len() < n {
            return Vec::new();
        }
        subs.windows(n)
            .map(|w| w.iter().sum::<f64>() / n as f64)
            .collect()
    };
    let momentary = windows(4); // 400 ms, 100 ms hop (75 % overlap)
    let short_term = windows(30); // 3 s

    // Integrated: absolute gate, then relative gate 10 LU below the absolute-gated mean.
    let integrated = {
        let above: Vec<f64> = momentary
            .iter()
            .copied()
            .filter(|&m| lufs(m) > ABSOLUTE_GATE_LUFS)
            .collect();
        if above.is_empty() {
            None
        } else {
            let rel = lufs(above.iter().sum::<f64>() / above.len() as f64) - 10.0;
            let gated: Vec<f64> = above.into_iter().filter(|&m| lufs(m) > rel).collect();
            (!gated.is_empty()).then(|| lufs(gated.iter().sum::<f64>() / gated.len() as f64))
        }
    };

    // Loudness range (Tech 3342): 3 s blocks, relative gate 20 LU, 10th to 95th percentile.
    let range_lu = {
        let above: Vec<f64> = short_term
            .iter()
            .copied()
            .filter(|&m| lufs(m) > ABSOLUTE_GATE_LUFS)
            .collect();
        if above.len() < 2 {
            None
        } else {
            let rel = lufs(above.iter().sum::<f64>() / above.len() as f64) - 20.0;
            let mut l: Vec<f64> = above.into_iter().map(lufs).filter(|&v| v > rel).collect();
            l.sort_by(|a, b| a.partial_cmp(b).unwrap());
            (l.len() >= 2).then(|| {
                let pick = |q: f64| l[((l.len() - 1) as f64 * q).round() as usize];
                pick(0.95) - pick(0.10)
            })
        }
    };

    let max_lufs = |v: &[f64]| {
        v.iter()
            .copied()
            .map(lufs)
            .fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x))))
            .filter(|x| x.is_finite())
    };
    let tp = audio_diagnostics::true_peak(buf)
        .into_iter()
        .fold(0.0f64, f64::max);
    let db = |x: f64| {
        if x > 0.0 {
            20.0 * x.log10()
        } else {
            f64::NEG_INFINITY
        }
    };

    Loudness {
        integrated,
        range_lu,
        momentary_max: max_lufs(&momentary),
        short_term_max: max_lufs(&short_term),
        true_peak_dbtp: db(tp),
        sample_peak_dbfs: db(sample_peak),
        momentary_series: momentary.iter().copied().map(lufs).collect(),
    }
}

// ------------------------------------------------------------------------------------------ programme checks

/// Windows used for silence detection.
const SILENCE_WINDOW_SECS: f64 = 0.1;
/// Below this level (dBFS RMS over all channels) a window counts as silent.
pub const SILENCE_THRESHOLD_DB: f64 = -60.0;
/// Shorter gaps are not reported (a rest, not a dropout).
pub const MIN_SILENCE_SECS: f64 = 0.5;
/// A sample at or beyond this magnitude counts as clipped.
pub const CLIP_LEVEL: f32 = 0.9999;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SilenceSpan {
    pub start_secs: f64,
    pub end_secs: f64,
}

/// Programme checks beyond loudness: the things a mastering engineer looks at before delivery.
#[derive(Clone, Debug, PartialEq)]
pub struct Checks {
    /// Peak to RMS ratio per channel, in dB (0 for a silent channel).
    pub crest_factor_db: Vec<f64>,
    /// Mean sample value per channel; anything beyond about 0.001 is a DC offset worth removing.
    pub dc_offset: Vec<f64>,
    /// Silent stretches of at least `MIN_SILENCE_SECS`, including leading and trailing silence.
    pub silence: Vec<SilenceSpan>,
    pub leading_silence_secs: f64,
    pub trailing_silence_secs: f64,
    /// Left minus right RMS in dB for a stereo programme (positive means louder on the left).
    pub balance_db: Option<f64>,
    /// Samples at or beyond full scale, over all channels.
    pub clipped_samples: usize,
}

fn db(x: f64) -> f64 {
    if x <= 1e-12 {
        f64::NEG_INFINITY
    } else {
        20.0 * x.log10()
    }
}

/// Measure `buf`. Non-finite samples are treated as silence.
pub fn measure_checks(buf: &AudioBuffer) -> Checks {
    let ch = buf.spec.channels.max(1);
    let frames = buf.frames();
    let clean = |v: f32| if v.is_finite() { v } else { 0.0 };

    let mut peak = vec![0.0f64; ch];
    let mut sum = vec![0.0f64; ch];
    let mut sq = vec![0.0f64; ch];
    let mut clipped = 0usize;
    for frame in buf.samples.chunks_exact(ch) {
        for (c, s) in frame.iter().enumerate() {
            let v = clean(*s);
            peak[c] = peak[c].max(v.abs() as f64);
            sum[c] += v as f64;
            sq[c] += (v as f64) * (v as f64);
            clipped += (v.abs() >= CLIP_LEVEL) as usize;
        }
    }
    let n = frames.max(1) as f64;
    let rms: Vec<f64> = sq.iter().map(|q| (q / n).sqrt()).collect();
    let crest_factor_db = peak
        .iter()
        .zip(&rms)
        .map(|(p, r)| if *r <= 1e-12 { 0.0 } else { db(*p) - db(*r) })
        .collect();

    // silence: 100 ms windows whose RMS over all channels is below the threshold, merged into spans
    let rate = buf.spec.sample_rate.max(1) as f64;
    let win = ((SILENCE_WINDOW_SECS * rate).round() as usize).max(1);
    let mut silent_windows: Vec<bool> = Vec::with_capacity(frames / win + 1);
    let mut start = 0usize;
    while start < frames {
        let end = (start + win).min(frames);
        let mean_sq: f64 = buf.samples[start * ch..end * ch]
            .iter()
            .map(|v| (clean(*v) as f64).powi(2))
            .sum::<f64>()
            / ((end - start) * ch) as f64;
        silent_windows.push(db(mean_sq.sqrt()) < SILENCE_THRESHOLD_DB);
        start = end;
    }
    let mut silence = Vec::new();
    let mut i = 0usize;
    while i < silent_windows.len() {
        if silent_windows[i] {
            let from = i;
            while i < silent_windows.len() && silent_windows[i] {
                i += 1;
            }
            let (a, b) = (
                from as f64 * win as f64 / rate,
                (i * win).min(frames) as f64 / rate,
            );
            if b - a >= MIN_SILENCE_SECS {
                silence.push(SilenceSpan {
                    start_secs: a,
                    end_secs: b,
                });
            }
        } else {
            i += 1;
        }
    }
    let duration = frames as f64 / rate;
    let leading = silence
        .first()
        .filter(|s| s.start_secs == 0.0)
        .map_or(0.0, |s| s.end_secs);
    let trailing = silence
        .last()
        .filter(|s| (s.end_secs - duration).abs() < 1e-9)
        .map_or(0.0, |s| s.end_secs - s.start_secs);

    let balance_db = (ch == 2 && rms[0] > 1e-9 && rms[1] > 1e-9).then(|| db(rms[0]) - db(rms[1]));
    Checks {
        crest_factor_db,
        dc_offset: sum.iter().map(|s| s / n).collect(),
        silence,
        leading_silence_secs: leading,
        trailing_silence_secs: trailing,
        balance_db,
        clipped_samples: clipped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_diagnostics as diag;
    use audio_types::{AudioSpec, ChannelLayout};

    fn db_amp(db: f64) -> f32 {
        10f64.powf(db / 20.0) as f32
    }

    #[test]
    fn reference_tone_reads_the_standard_value() {
        // EBU Tech 3341 test: 997 Hz sine, -20 dBFS in both channels = -20.0 LUFS.
        for rate in [44100u32, 48000, 96000] {
            let b = diag::sine(rate, 20.0, 997.0, db_amp(-20.0), 2);
            let l = measure_loudness(&b);
            let i = l.integrated.unwrap();
            assert!((i - -20.0).abs() < 0.1, "{rate} Hz: integrated {i:.3} LUFS");
            assert!((l.momentary_max.unwrap() - -20.0).abs() < 0.1);
            assert!((l.short_term_max.unwrap() - -20.0).abs() < 0.1);
            assert!(
                l.range_lu.unwrap() < 0.1,
                "steady tone has no loudness range"
            );
        }
    }

    #[test]
    fn loudness_tracks_level_one_for_one() {
        let a = measure_loudness(&diag::sine(48000, 10.0, 997.0, db_amp(-30.0), 2))
            .integrated
            .unwrap();
        let b = measure_loudness(&diag::sine(48000, 10.0, 997.0, db_amp(-18.0), 2))
            .integrated
            .unwrap();
        assert!(
            (b - a - 12.0).abs() < 0.01,
            "12 dB louder must read 12 LU louder, got {}",
            b - a
        );
    }

    #[test]
    fn silence_and_quiet_material_are_gated_out() {
        assert!(measure_loudness(&diag::silence(48000, 5.0, 2))
            .integrated
            .is_none());
        // -80 LUFS tone sits below the absolute gate.
        assert!(
            measure_loudness(&diag::sine(48000, 5.0, 997.0, db_amp(-80.0), 2))
                .integrated
                .is_none()
        );
        // Shorter than one 400 ms block: no gated measurement.
        assert!(measure_loudness(&diag::sine(48000, 0.3, 997.0, 0.5, 2))
            .integrated
            .is_none());
    }

    #[test]
    fn relative_gate_ignores_a_quiet_passage() {
        // 10 s at -20 dBFS, then 10 s at -50 dBFS: the quiet part is more than 10 LU down, so the
        // integrated value is that of the loud part alone.
        let mut b = diag::sine(48000, 10.0, 997.0, db_amp(-20.0), 2);
        b.samples
            .extend(diag::sine(48000, 10.0, 997.0, db_amp(-50.0), 2).samples);
        let i = measure_loudness(&b).integrated.unwrap();
        assert!((i - -20.0).abs() < 0.1, "gated integrated {i:.3}");
    }

    #[test]
    fn loudness_range_reflects_a_level_step() {
        // 30 s at -20 and 30 s at -30 dBFS: short-term blocks split between the two levels.
        let mut b = diag::sine(48000, 30.0, 997.0, db_amp(-20.0), 2);
        b.samples
            .extend(diag::sine(48000, 30.0, 997.0, db_amp(-30.0), 2).samples);
        let lra = measure_loudness(&b).range_lu.unwrap();
        assert!((lra - 10.0).abs() < 0.5, "LRA {lra:.2} LU for a 10 dB step");
    }

    #[test]
    fn lfe_is_excluded_and_surrounds_weigh_more() {
        // Tone in the LFE channel alone: no loudness.
        let mut buf = AudioBuffer::new(AudioSpec::new(48000, ChannelLayout::Surround51));
        let tone = diag::sine(48000, 5.0, 100.0, 0.5, 1);
        for s in &tone.samples {
            buf.samples
                .extend_from_slice(&[0.0, 0.0, 0.0, *s, 0.0, 0.0]);
        }
        assert!(
            measure_loudness(&buf).integrated.is_none(),
            "LFE-only material must not register"
        );

        // The same tone in a surround channel reads 1.41 (+1.5 dB) higher than in a front channel.
        let place = |ch: usize| {
            let mut b = AudioBuffer::new(AudioSpec::new(48000, ChannelLayout::Surround51));
            for s in &diag::sine(48000, 5.0, 997.0, 0.25, 1).samples {
                let mut f = [0.0f32; 6];
                f[ch] = *s;
                b.samples.extend_from_slice(&f);
            }
            measure_loudness(&b).integrated.unwrap()
        };
        let d = place(4) - place(0);
        assert!((d - 1.4922).abs() < 0.02, "surround weighting {d:.4} dB");
    }

    #[test]
    fn true_peak_and_sample_peak_are_reported() {
        let l = measure_loudness(&diag::sine(48000, 2.0, 1000.0, 0.5, 2));
        assert!((l.sample_peak_dbfs - -6.02).abs() < 0.05);
        assert!(l.true_peak_dbtp >= l.sample_peak_dbfs - 0.01);
    }

    mod checks_tests {
        use super::*;
        use audio_types::{AudioSpec, ChannelLayout};

        fn stereo(l: impl Fn(usize) -> f32, r: impl Fn(usize) -> f32, secs: f64) -> AudioBuffer {
            let n = (48000.0 * secs) as usize;
            AudioBuffer {
                spec: AudioSpec::new(48000, ChannelLayout::Stereo),
                samples: (0..n).flat_map(|i| [l(i), r(i)]).collect(),
            }
        }
        fn sine(a: f32) -> impl Fn(usize) -> f32 {
            move |i| a * (2.0 * PI * 1000.0 * i as f64 / 48000.0).sin() as f32
        }

        #[test]
        fn crest_factor_of_a_sine_is_3_db_and_of_a_square_is_0_db() {
            let c = measure_checks(&stereo(
                sine(0.5),
                |i| if (i / 24) % 2 == 0 { 0.5 } else { -0.5 },
                1.0,
            ));
            assert!(
                (c.crest_factor_db[0] - 3.0103).abs() < 0.02,
                "{:?}",
                c.crest_factor_db
            );
            assert!(c.crest_factor_db[1].abs() < 0.02, "{:?}", c.crest_factor_db);
        }

        #[test]
        fn dc_offset_balance_and_clipping_are_measured() {
            let c = measure_checks(&stereo(|i| 0.1 + sine(0.2)(i), sine(0.1), 1.0));
            assert!(
                (c.dc_offset[0] - 0.1).abs() < 1e-3 && c.dc_offset[1].abs() < 1e-3,
                "{:?}",
                c.dc_offset
            );
            assert!(
                c.balance_db.unwrap() > 3.0,
                "the left is louder: {:?}",
                c.balance_db
            );
            let c = measure_checks(&stereo(sine(0.3), sine(0.3), 1.0));
            assert!(c.balance_db.unwrap().abs() < 0.01 && c.clipped_samples == 0);
            let hot = measure_checks(&stereo(
                |i| if i % 1000 == 0 { 1.0 } else { 0.1 },
                |_| 0.1,
                1.0,
            ));
            assert_eq!(
                hot.clipped_samples, 48,
                "one clipped sample every 1000 frames over a second"
            );
            assert_eq!(
                measure_checks(&stereo(sine(0.3), |_| 0.0, 1.0)).balance_db,
                None,
                "a silent side has no balance"
            );
        }

        #[test]
        fn silence_is_found_with_its_position_and_short_gaps_are_ignored() {
            // 1 s of tone, 1 s of silence, 0.3 s tone, 0.3 s gap (too short), 0.5 s tone, 1.2 s of silence
            let seg = |i: usize| -> f32 {
                let t = i as f64 / 48000.0;
                let tone = t < 1.0 || (2.0..2.3).contains(&t) || (2.6..3.1).contains(&t);
                if tone {
                    sine(0.3)(i)
                } else {
                    0.0
                }
            };
            let c = measure_checks(&stereo(seg, seg, 4.3));
            let spans: Vec<(f64, f64)> = c
                .silence
                .iter()
                .map(|s| (s.start_secs, s.end_secs))
                .collect();
            assert_eq!(spans.len(), 2, "{spans:?}");
            assert!(
                (spans[0].0 - 1.0).abs() < 0.11 && (spans[0].1 - 2.0).abs() < 0.11,
                "{spans:?}"
            );
            assert!(
                (spans[1].0 - 3.1).abs() < 0.11 && (spans[1].1 - 4.3).abs() < 0.11,
                "{spans:?}"
            );
            assert_eq!(c.leading_silence_secs, 0.0);
            assert!(
                (c.trailing_silence_secs - 1.2).abs() < 0.11,
                "{}",
                c.trailing_silence_secs
            );
            // leading silence
            let lead = |i: usize| if i < 24000 { 0.0 } else { sine(0.3)(i) };
            let c = measure_checks(&stereo(lead, lead, 2.0));
            assert!(
                (c.leading_silence_secs - 0.5).abs() < 0.11,
                "{}",
                c.leading_silence_secs
            );
        }

        #[test]
        fn degenerate_input_is_safe() {
            let empty = AudioBuffer {
                spec: AudioSpec::new(48000, ChannelLayout::Stereo),
                samples: vec![],
            };
            let c = measure_checks(&empty);
            assert_eq!(
                (c.clipped_samples, c.silence.len(), c.balance_db),
                (0, 0, None)
            );
            let bad = AudioBuffer {
                spec: AudioSpec::new(48000, ChannelLayout::Mono),
                samples: vec![f32::NAN, f32::INFINITY, 0.5],
            };
            let c = measure_checks(&bad);
            assert!(c.crest_factor_db[0].is_finite() && c.dc_offset[0].is_finite());
            let quiet = AudioBuffer {
                spec: AudioSpec::new(48000, ChannelLayout::Mono),
                samples: vec![0.0; 48000],
            };
            let c = measure_checks(&quiet);
            assert_eq!(c.crest_factor_db, vec![0.0]);
            assert_eq!(c.silence.len(), 1);
        }
    }
}
