//! Sample-format encoding: the one place that turns the engine's float samples into integer or float WAV
//! data. Bit-depth conversion with TPDF dither, the WAVEFORMATEXTENSIBLE header, and an in-memory WAV encoder.
//! `audio-export` writes files with these same functions, so what is tested here is what is exported.

use audio_types::AudioBuffer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavFormat {
    Pcm16,
    Pcm24,
    Pcm32,
    Float32,
}

impl WavFormat {
    pub fn bits(self) -> u16 {
        match self {
            Self::Pcm16 => 16,
            Self::Pcm24 => 24,
            Self::Pcm32 | Self::Float32 => 32,
        }
    }

    pub fn is_float(self) -> bool {
        self == Self::Float32
    }

    pub fn bytes_per_sample(self) -> usize {
        self.bits() as usize / 8
    }
}

/// KSDATAFORMAT_SUBTYPE_PCM (format tag 1) or _IEEE_FLOAT (tag 3), in on-disk byte order.
fn subtype_guid(float: bool) -> [u8; 16] {
    [
        if float { 0x03 } else { 0x01 },
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x10,
        0x00,
        0x80,
        0x00,
        0x00,
        0xAA,
        0x00,
        0x38,
        0x9B,
        0x71,
    ]
}

/// Seed used by every export, so a render is reproducible.
pub const DEFAULT_DITHER_SEED: u64 = 0x2545_F491_4F6C_DD1D;

/// Deterministic TPDF dither source.
pub struct Dither(u64);

impl Dither {
    pub fn new(seed: u64) -> Self {
        Self(if seed == 0 { DEFAULT_DITHER_SEED } else { seed })
    }

    fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64 - 0.5
    }

    /// Triangular noise in (-1, 1) LSB.
    pub fn tpdf(&mut self) -> f64 {
        self.uniform() + self.uniform()
    }
}

impl Default for Dither {
    fn default() -> Self {
        Self::new(DEFAULT_DITHER_SEED)
    }
}

/// How close to a whole step a value must be to count as already on the target grid.
const ON_GRID: f64 = 1e-3;

/// Quantise to `bits` the way decoders read it back: full scale is 2^(bits-1), so a sample that came from a
/// file of this depth returns as the same integer. Samples already on the grid (untouched audio, and digital
/// silence) are written exactly, with no dither and no noise; everything else, which processing has moved
/// off the grid, gets TPDF dither of +-1 LSB so the rounding error is noise instead of distortion.
pub fn quantize(s: f32, bits: u32, dither: &mut Dither) -> i32 {
    let scale = (1i64 << (bits - 1)) as f64;
    let x = if s.is_finite() { s as f64 * scale } else { 0.0 };
    let nearest = x.round();
    let v = if (x - nearest).abs() < ON_GRID {
        nearest
    } else {
        (x + dither.tpdf()).round()
    };
    v.clamp(-scale, scale - 1.0) as i32
}

/// Append one sample in `fmt` to `out`, little-endian.
pub fn push_sample(out: &mut Vec<u8>, s: f32, fmt: WavFormat, dither: &mut Dither) {
    let s = if s.is_finite() { s } else { 0.0 };
    match fmt {
        WavFormat::Float32 => out.extend_from_slice(&s.to_le_bytes()),
        WavFormat::Pcm16 => out.extend_from_slice(&(quantize(s, 16, dither) as i16).to_le_bytes()),
        WavFormat::Pcm24 => out.extend_from_slice(&quantize(s, 24, dither).to_le_bytes()[..3]),
        // 32-bit integer from f32 carries at most 24 bits of precision: no dither needed.
        WavFormat::Pcm32 => out.extend_from_slice(
            &((s as f64 * 2_147_483_648.0)
                .round()
                .clamp(-2_147_483_648.0, 2_147_483_647.0) as i32)
                .to_le_bytes(),
        ),
    }
}

/// Size of the header written by `header_bytes`.
pub const HEADER_LEN: usize = 68;

/// WAVEFORMATEXTENSIBLE header (RIFF, fmt with channel mask, data chunk start) for `data_len` bytes of samples.
pub fn header_bytes(
    layout_mask: u32,
    channels: u16,
    rate: u32,
    fmt: WavFormat,
    data_len: u32,
) -> Vec<u8> {
    let bytes_per_sample = fmt.bits() / 8;
    let block_align = channels * bytes_per_sample;
    let mut h = Vec::with_capacity(HEADER_LEN);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(60 + data_len).to_le_bytes()); // 4 + (8+40) + (8+data)
    h.extend_from_slice(b"WAVE");
    h.extend_from_slice(b"fmt ");
    h.extend_from_slice(&40u32.to_le_bytes());
    h.extend_from_slice(&0xFFFEu16.to_le_bytes()); // WAVE_FORMAT_EXTENSIBLE
    h.extend_from_slice(&channels.to_le_bytes());
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * block_align as u32).to_le_bytes());
    h.extend_from_slice(&block_align.to_le_bytes());
    h.extend_from_slice(&fmt.bits().to_le_bytes());
    h.extend_from_slice(&22u16.to_le_bytes()); // cbSize
    h.extend_from_slice(&fmt.bits().to_le_bytes()); // valid bits
    h.extend_from_slice(&layout_mask.to_le_bytes());
    h.extend_from_slice(&subtype_guid(fmt.is_float()));
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data_len.to_le_bytes());
    h
}

/// The largest WAV this encoder writes: the RIFF size field is 32 bits.
pub const MAX_DATA_BYTES: u64 = u32::MAX as u64 - 60;

#[derive(Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// The buffer has no channels, or its length is not a whole number of frames.
    BadShape,
    TooLarge,
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadShape => {
                f.write_str("the audio has no channels or is not a whole number of frames")
            }
            Self::TooLarge => f.write_str("the audio is larger than a WAV file can hold (4 GiB)"),
        }
    }
}
impl std::error::Error for EncodeError {}

/// Encode `buf` as a complete WAV file in memory. `channel_mask` is the Windows speaker mask (0 for none).
pub fn encode_wav(
    buf: &AudioBuffer,
    fmt: WavFormat,
    channel_mask: u32,
) -> Result<Vec<u8>, EncodeError> {
    let ch = buf.spec.channels;
    if ch == 0 || ch > u16::MAX as usize || !buf.samples.len().is_multiple_of(ch) {
        return Err(EncodeError::BadShape);
    }
    let data_len = buf.samples.len() as u64 * fmt.bytes_per_sample() as u64;
    if data_len > MAX_DATA_BYTES {
        return Err(EncodeError::TooLarge);
    }
    let mut out = header_bytes(
        channel_mask,
        ch as u16,
        buf.spec.sample_rate,
        fmt,
        data_len as u32,
    );
    out.reserve(data_len as usize);
    let mut dither = Dither::default();
    for &s in &buf.samples {
        push_sample(&mut out, s, fmt, &mut dither);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_types::{AudioSpec, ChannelLayout};

    fn buf(samples: Vec<f32>, layout: ChannelLayout) -> AudioBuffer {
        AudioBuffer {
            spec: AudioSpec::new(48000, layout),
            samples,
        }
    }

    #[test]
    fn quantize_is_exact_on_the_grid_and_clamps_the_extremes() {
        let mut d = Dither::default();
        for bits in [16u32, 24] {
            let scale = (1i64 << (bits - 1)) as f64;
            for k in [-(scale as i64), -1, 0, 1, 12345, scale as i64 - 1] {
                let s = (k as f64 / scale) as f32;
                assert_eq!(quantize(s, bits, &mut d) as i64, k, "{bits}-bit {k}");
            }
            assert_eq!(
                quantize(1.0, bits, &mut d) as i64,
                scale as i64 - 1,
                "positive full scale clamps"
            );
            assert_eq!(quantize(-2.0, bits, &mut d) as i64, -(scale as i64));
            assert_eq!(quantize(f32::NAN, bits, &mut d), 0);
            assert_eq!(quantize(f32::INFINITY, bits, &mut d), 0);
        }
    }

    #[test]
    fn dither_is_deterministic_and_triangular() {
        let (mut a, mut b) = (Dither::default(), Dither::default());
        let xs: Vec<f64> = (0..50_000).map(|_| a.tpdf()).collect();
        assert!(
            xs.iter()
                .zip((0..50_000).map(|_| b.tpdf()))
                .all(|(x, y)| *x == y),
            "same seed, same noise"
        );
        let mean = xs.iter().sum::<f64>() / xs.len() as f64;
        let var = xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / xs.len() as f64;
        assert!(
            mean.abs() < 0.01 && xs.iter().all(|x| x.abs() < 1.0),
            "mean {mean}"
        );
        assert!(
            (var - 1.0 / 6.0).abs() < 0.01,
            "TPDF variance is 1/6 LSB^2, got {var}"
        );
        assert_ne!(
            Dither::new(0).tpdf(),
            Dither::new(1).tpdf(),
            "a zero seed is replaced, not stuck at zero"
        );
    }

    #[test]
    fn the_header_is_a_valid_extensible_wav_header() {
        let h = header_bytes(0x63F, 8, 48000, WavFormat::Pcm24, 480_000);
        assert_eq!(h.len(), HEADER_LEN);
        assert_eq!(&h[0..4], b"RIFF");
        assert_eq!(
            u32::from_le_bytes(h[4..8].try_into().unwrap()),
            60 + 480_000
        );
        assert_eq!(u16::from_le_bytes(h[20..22].try_into().unwrap()), 0xFFFE);
        assert_eq!(u16::from_le_bytes(h[22..24].try_into().unwrap()), 8);
        assert_eq!(u32::from_le_bytes(h[24..28].try_into().unwrap()), 48000);
        assert_eq!(
            u32::from_le_bytes(h[28..32].try_into().unwrap()),
            48000 * 8 * 3
        );
        assert_eq!(u16::from_le_bytes(h[32..34].try_into().unwrap()), 24);
        assert_eq!(u32::from_le_bytes(h[40..44].try_into().unwrap()), 0x63F);
        assert_eq!(h[44], 0x01, "PCM subtype");
        assert_eq!(
            header_bytes(0, 2, 44100, WavFormat::Float32, 8)[44],
            0x03,
            "float subtype"
        );
        assert_eq!(&h[60..64], b"data");
    }

    #[test]
    fn in_memory_encoding_has_the_right_size_and_sample_bytes_for_every_format() {
        let b = buf(vec![0.0, 0.5, -0.5, 0.25], ChannelLayout::Stereo);
        for (fmt, bps) in [
            (WavFormat::Pcm16, 2),
            (WavFormat::Pcm24, 3),
            (WavFormat::Pcm32, 4),
            (WavFormat::Float32, 4),
        ] {
            let bytes = encode_wav(&b, fmt, 0x3).unwrap();
            assert_eq!(bytes.len(), HEADER_LEN + 4 * bps, "{fmt:?}");
        }
        let f = encode_wav(&b, WavFormat::Float32, 0x3).unwrap();
        assert_eq!(
            f32::from_le_bytes(f[HEADER_LEN + 4..HEADER_LEN + 8].try_into().unwrap()),
            0.5
        );
        let p = encode_wav(&b, WavFormat::Pcm16, 0x3).unwrap();
        assert_eq!(
            i16::from_le_bytes(p[HEADER_LEN + 2..HEADER_LEN + 4].try_into().unwrap()),
            16384
        );
        let p24 = encode_wav(&b, WavFormat::Pcm24, 0x3).unwrap();
        let v = i32::from_le_bytes([
            p24[HEADER_LEN + 3],
            p24[HEADER_LEN + 4],
            p24[HEADER_LEN + 5],
            0,
        ]);
        assert_eq!(v, 0x40_0000, "0.5 is half of 2^23");
        let neg = i32::from_le_bytes([
            p24[HEADER_LEN + 6],
            p24[HEADER_LEN + 7],
            p24[HEADER_LEN + 8],
            0,
        ]);
        assert_eq!(neg, 0xC0_0000, "-0.5 is two's complement in 24 bits");
    }

    #[test]
    fn bad_shapes_are_refused() {
        let b = AudioBuffer {
            spec: AudioSpec {
                sample_rate: 48000,
                channels: 2,
                layout: None,
            },
            samples: vec![0.0; 3],
        };
        assert_eq!(
            encode_wav(&b, WavFormat::Pcm16, 0),
            Err(EncodeError::BadShape)
        );
        let z = AudioBuffer {
            spec: AudioSpec {
                sample_rate: 48000,
                channels: 0,
                layout: None,
            },
            samples: vec![],
        };
        assert_eq!(
            encode_wav(&z, WavFormat::Pcm16, 0),
            Err(EncodeError::BadShape)
        );
    }
}
