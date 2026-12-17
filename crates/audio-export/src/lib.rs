//! WAV export (WAVEFORMATEXTENSIBLE with channel mask). Blueprint section 8.3:
//! write to a temp file, validate the header, rename only on success, never overwrite the source.

use audio_types::{AudioBuffer, AudioSpec, ChannelLayout};
use std::fmt;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

pub use audio_encode::WavFormat;
use audio_encode::{header_bytes, push_sample, quantize, Dither};

#[derive(Debug)]
pub enum ExportError {
    Io(std::io::Error),
    Invalid(String),
    Cancelled,
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Invalid(s) => write!(f, "export error: {s}"),
            Self::Cancelled => f.write_str("export cancelled"),
        }
    }
}
impl std::error::Error for ExportError {}
impl From<std::io::Error> for ExportError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Summary read back from a written file.
#[derive(Clone, Debug, PartialEq)]
pub struct WavInfo {
    pub channels: u16,
    pub sample_rate: u32,
    pub bits: u16,
    pub is_float: bool,
    pub channel_mask: u32,
    pub frames: u64,
}

/// Parse and validate the header of a WAV written by this crate (extensible layout). Only the 68-byte header is read; the
/// length is checked against the file's size on disk, so validating a multi-gigabyte file costs no memory.
pub fn read_info(path: &Path) -> Result<WavInfo, ExportError> {
    use std::io::Read;
    let mut f = File::open(path)?;
    let file_len = f.metadata()?.len();
    let mut b = [0u8; 68];
    let bad = |s: &str| ExportError::Invalid(s.to_string());
    if file_len < 68
        || f.read_exact(&mut b).is_err()
        || &b[0..4] != b"RIFF"
        || &b[8..12] != b"WAVE"
        || &b[12..16] != b"fmt "
    {
        return Err(bad("not a WAV file with a leading fmt chunk"));
    }
    let u16_at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    if u16_at(20) != 0xFFFE || u32_at(16) != 40 {
        return Err(bad("fmt chunk is not WAVE_FORMAT_EXTENSIBLE"));
    }
    if &b[60..64] != b"data" {
        return Err(bad("data chunk not found where expected"));
    }
    let channels = u16_at(22);
    let bits = u16_at(34);
    let data_len = u32_at(64) as u64;
    if file_len != 68 + data_len {
        return Err(bad("file length does not match data chunk size"));
    }
    if channels == 0 || bits == 0 {
        return Err(bad("zero channels or bit depth"));
    }
    Ok(WavInfo {
        channels,
        sample_rate: u32_at(24),
        bits,
        is_float: b[44] == 0x03,
        channel_mask: u32_at(40),
        frames: data_len / (channels as u64 * (bits as u64 / 8)),
    })
}

/// Samples encoded per write.
const CHUNK_SAMPLES: usize = 16 * 1024;

fn tmp_path(final_path: &Path) -> PathBuf {
    let mut name = final_path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".part");
    final_path.with_file_name(name)
}

/// Write `buf` as WAV. Refuses to overwrite an existing file unless `overwrite` is set.
/// Integer formats get TPDF dither at the target LSB. Returns the validated file info.
pub fn write_wav(
    path: &Path,
    buf: &AudioBuffer,
    fmt: WavFormat,
    overwrite: bool,
) -> Result<WavInfo, ExportError> {
    let layout: ChannelLayout = buf.spec.layout.ok_or_else(|| {
        ExportError::Invalid(format!(
            "{} channels has no standard layout; a channel mask is required",
            buf.spec.channels
        ))
    })?;
    if buf.spec.channels != layout.channel_count()
        || !buf.samples.len().is_multiple_of(buf.spec.channels)
    {
        return Err(ExportError::Invalid(
            "buffer length does not match channel count".into(),
        ));
    }
    write_wav_masked(path, buf, fmt, layout.win_channel_mask(), overwrite)
}

/// Write `buf` as WAV with any channel count and an explicit channel mask. Use mask 0 for a custom
/// speaker array: the channels are "direct out", numbered in order, with no standard speaker roles.
/// Same atomic write, dither and read-back validation as `write_wav`.
pub fn write_wav_custom(
    path: &Path,
    buf: &AudioBuffer,
    fmt: WavFormat,
    channel_mask: u32,
    overwrite: bool,
) -> Result<WavInfo, ExportError> {
    if buf.spec.channels == 0 || buf.spec.channels > u16::MAX as usize {
        return Err(ExportError::Invalid(format!(
            "{} channels is not a valid WAV channel count",
            buf.spec.channels
        )));
    }
    if !buf.samples.len().is_multiple_of(buf.spec.channels) {
        return Err(ExportError::Invalid(
            "buffer length does not match channel count".into(),
        ));
    }
    if channel_mask != 0 && channel_mask.count_ones() as usize != buf.spec.channels {
        return Err(ExportError::Invalid(
            "channel mask does not select the same number of speakers as there are channels".into(),
        ));
    }
    write_wav_masked(path, buf, fmt, channel_mask, overwrite)
}

fn write_wav_masked(
    path: &Path,
    buf: &AudioBuffer,
    fmt: WavFormat,
    mask: u32,
    overwrite: bool,
) -> Result<WavInfo, ExportError> {
    if path.exists() && !overwrite {
        return Err(ExportError::Invalid(format!(
            "{} already exists",
            path.display()
        )));
    }
    let data_len = buf.samples.len() as u64 * (fmt.bits() as u64 / 8);
    if data_len > u32::MAX as u64 - 68 {
        return Err(ExportError::Invalid(
            "output exceeds the 4 GiB WAV limit".into(),
        ));
    }

    let tmp = tmp_path(path);
    let result = (|| -> Result<WavInfo, ExportError> {
        let mut w = BufWriter::new(File::create(&tmp)?);
        w.write_all(&header_bytes(
            mask,
            buf.spec.channels as u16,
            buf.spec.sample_rate,
            fmt,
            data_len as u32,
        ))?;
        let mut dither = Dither::default();
        // encode in chunks and write each with one call, rather than one write per sample
        let mut chunk: Vec<u8> = Vec::with_capacity(CHUNK_SAMPLES * 4);
        for samples in buf.samples.chunks(CHUNK_SAMPLES) {
            chunk.clear();
            for &s in samples {
                push_sample(&mut chunk, s, fmt, &mut dither);
            }
            w.write_all(&chunk)?;
        }
        w.flush()?;
        drop(w);

        let info = read_info(&tmp)?;
        let expected = WavInfo {
            channels: buf.spec.channels as u16,
            sample_rate: buf.spec.sample_rate,
            bits: fmt.bits(),
            is_float: fmt.is_float(),
            channel_mask: mask,
            frames: buf.frames() as u64,
        };
        if info != expected {
            return Err(ExportError::Invalid(format!(
                "validation mismatch: wrote {expected:?}, read back {info:?}"
            )));
        }
        // The rename replaces an existing file in one step (MoveFileExW with MOVEFILE_REPLACE_EXISTING on Windows), so a failure
        // leaves the old file intact; deleting it first would leave neither if the rename then failed.
        fs::rename(&tmp, path)?;
        Ok(info)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("vyom_export_test_{}_{name}", std::process::id()));
        let _ = fs::remove_file(&p);
        p
    }

    fn ramp(layout: ChannelLayout, frames: usize) -> AudioBuffer {
        let ch = layout.channel_count();
        AudioBuffer {
            spec: AudioSpec::new(48000, layout),
            samples: (0..frames * ch)
                .map(|i| ((i as f32) * 0.001).sin() * 0.5)
                .collect(),
        }
    }

    #[test]
    fn custom_channel_counts_write_and_validate_with_any_number_of_channels() {
        // A 24-channel array and a 10-channel array: no standard layout, "direct out" mask 0.
        for channels in [3usize, 10, 24, 64] {
            let frames = 1000;
            let samples: Vec<f32> = (0..frames * channels)
                .map(|i| ((i % channels) as f32 + 1.0) / (channels as f32 + 1.0) * 0.5)
                .collect();
            let buf = AudioBuffer {
                spec: AudioSpec {
                    sample_rate: 48000,
                    channels,
                    layout: None,
                },
                samples,
            };
            let p = scratch(&format!("custom_{channels}.wav"));
            let info = write_wav_custom(&p, &buf, WavFormat::Float32, 0, false)
                .unwrap_or_else(|e| panic!("{channels} ch: {e}"));
            assert_eq!(
                (
                    info.channels as usize,
                    info.channel_mask,
                    info.frames,
                    info.sample_rate
                ),
                (channels, 0, frames as u64, 48000)
            );
            // Read the data back: channel c carries the constant it was given, in order.
            let bytes = fs::read(&p).unwrap();
            let f = |frame: usize, c: usize| {
                let o = 68 + (frame * channels + c) * 4;
                f32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
            };
            for c in 0..channels {
                assert!(
                    (f(500, c)
                        - (((500 * channels + c) % channels) as f32 + 1.0)
                            / (channels as f32 + 1.0)
                            * 0.5)
                        .abs()
                        < 1e-6,
                    "channel {c} of {channels}"
                );
            }
            let _ = fs::remove_file(p);
        }
    }

    #[test]
    fn custom_wav_refuses_inconsistent_input() {
        let buf = AudioBuffer {
            spec: AudioSpec {
                sample_rate: 48000,
                channels: 4,
                layout: None,
            },
            samples: vec![0.0; 40],
        };
        // A mask that selects 3 speakers for 4 channels is wrong.
        assert!(write_wav_custom(
            &scratch("bad_mask.wav"),
            &buf,
            WavFormat::Float32,
            0b111,
            false
        )
        .is_err());
        // Length not a multiple of the channel count.
        let ragged = AudioBuffer {
            spec: buf.spec,
            samples: vec![0.0; 41],
        };
        assert!(write_wav_custom(
            &scratch("ragged.wav"),
            &ragged,
            WavFormat::Float32,
            0,
            false
        )
        .is_err());
        // Zero channels.
        let none = AudioBuffer {
            spec: AudioSpec {
                sample_rate: 48000,
                channels: 0,
                layout: None,
            },
            samples: vec![],
        };
        assert!(
            write_wav_custom(&scratch("none.wav"), &none, WavFormat::Float32, 0, false).is_err()
        );
        // Refuses to overwrite.
        let p = scratch("custom_exists.wav");
        write_wav_custom(&p, &buf, WavFormat::Pcm24, 0, false).unwrap();
        assert!(write_wav_custom(&p, &buf, WavFormat::Pcm24, 0, false).is_err());
        assert!(write_wav_custom(&p, &buf, WavFormat::Pcm24, 0, true).is_ok());
        let _ = fs::remove_file(p);
    }

    #[test]
    fn all_formats_roundtrip_header() {
        for fmt in [
            WavFormat::Pcm16,
            WavFormat::Pcm24,
            WavFormat::Pcm32,
            WavFormat::Float32,
        ] {
            let p = scratch(&format!("{fmt:?}.wav"));
            let info = write_wav(&p, &ramp(ChannelLayout::Surround51, 1000), fmt, false).unwrap();
            assert_eq!(info.channel_mask, 0x3F);
            assert_eq!(info.channels, 6);
            assert_eq!(info.frames, 1000);
            assert_eq!(info.is_float, fmt == WavFormat::Float32);
            fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn float_samples_are_lossless() {
        let p = scratch("lossless.wav");
        let b = ramp(ChannelLayout::Stereo, 100);
        write_wav(&p, &b, WavFormat::Float32, false).unwrap();
        let bytes = fs::read(&p).unwrap();
        let back: Vec<f32> = bytes[68..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        assert_eq!(back, b.samples);
        fs::remove_file(p).unwrap();
    }

    #[test]
    fn refuses_overwrite_and_leaves_no_temp() {
        let p = scratch("exists.wav");
        let b = ramp(ChannelLayout::Stereo, 10);
        write_wav(&p, &b, WavFormat::Pcm16, false).unwrap();
        assert!(write_wav(&p, &b, WavFormat::Pcm16, false).is_err());
        assert!(!tmp_path(&p).exists());
        fs::remove_file(p).unwrap();
    }

    #[test]
    fn non_finite_input_is_written_as_silence() {
        let p = scratch("nan.wav");
        let mut b = ramp(ChannelLayout::Stereo, 4);
        b.samples[0] = f32::NAN;
        write_wav(&p, &b, WavFormat::Float32, false).unwrap();
        let bytes = fs::read(&p).unwrap();
        assert_eq!(
            f32::from_le_bytes([bytes[68], bytes[69], bytes[70], bytes[71]]),
            0.0
        );
        fs::remove_file(p).unwrap();
    }
}

// ---------------------------------------------------------------------------------------------
// Offline rendering through the shared graph
// ---------------------------------------------------------------------------------------------

use audio_graph::{Graph, GraphConfig};

const OFFLINE_BLOCK: usize = 4096;

/// Run `input` through the shared DSP graph. Output is latency-compensated (limiter lookahead is
/// removed and the tail flushed), so it has exactly the input's frame count.
pub fn render_offline(
    input: &AudioBuffer,
    cfg: GraphConfig,
    target: ChannelLayout,
) -> Result<AudioBuffer, ExportError> {
    let (raw, latency) = render_offline_raw(input, cfg, target)?;
    let och = target.channel_count();
    let frames = input.frames();
    Ok(AudioBuffer {
        spec: AudioSpec::new(input.spec.sample_rate, target),
        samples: raw[latency * och..(latency + frames) * och].to_vec(),
    })
}

/// Like `render_offline` but returns the uncompensated stream and its latency in frames.
/// The live path produces exactly this stream, which is what the parity tests compare.
pub fn render_offline_raw(
    input: &AudioBuffer,
    cfg: GraphConfig,
    target: ChannelLayout,
) -> Result<(Vec<f32>, usize), ExportError> {
    let ic = input.spec.channels;
    let mut g = Graph::new(input.spec.sample_rate, ic, target, cfg, OFFLINE_BLOCK)
        .map_err(ExportError::Invalid)?;
    let latency = g.latency_frames();
    let och = g.out_channels();
    let frames = input.frames();
    let mut out = vec![0.0f32; (frames + latency) * och];
    g.process(&input.samples, &mut out[..frames * och]);
    if latency > 0 {
        let zeros = vec![0.0f32; latency * ic];
        g.process(&zeros, &mut out[frames * och..]);
    }
    Ok((out, latency))
}

/// Like `render_offline`, reporting progress (0..1) and honouring cancellation between blocks.
pub fn render_offline_ctl(
    input: &AudioBuffer,
    cfg: GraphConfig,
    target: ChannelLayout,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<AudioBuffer, ExportError> {
    use std::sync::atomic::Ordering;
    let ic = input.spec.channels;
    let mut g = Graph::new(input.spec.sample_rate, ic, target, cfg, OFFLINE_BLOCK)
        .map_err(ExportError::Invalid)?;
    let latency = g.latency_frames();
    let och = g.out_channels();
    let frames = input.frames();
    let mut out = vec![0.0f32; (frames + latency) * och];
    let mut done = 0usize;
    while done < frames {
        if cancel.load(Ordering::Relaxed) {
            return Err(ExportError::Cancelled);
        }
        let n = (frames - done).min(OFFLINE_BLOCK);
        g.process(
            &input.samples[done * ic..(done + n) * ic],
            &mut out[done * och..(done + n) * och],
        );
        done += n;
        progress(done as f32 / frames.max(1) as f32);
    }
    if latency > 0 {
        let zeros = vec![0.0f32; latency * ic];
        g.process(&zeros, &mut out[frames * och..]);
    }
    Ok(AudioBuffer {
        spec: AudioSpec::new(input.spec.sample_rate, target),
        samples: out[latency * och..(latency + frames) * och].to_vec(),
    })
}

// ---------------------------------------------------------------------------------------------
// FLAC
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlacBits {
    B16,
    B24,
}

impl FlacBits {
    pub fn bits(self) -> u32 {
        match self {
            Self::B16 => 16,
            Self::B24 => 24,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlacInfo {
    pub channels: u16,
    pub sample_rate: u32,
    pub bits: u16,
    pub frames: u64,
}

/// Encode `buf` as FLAC (lossless at the chosen bit depth; TPDF dither when reducing from float).
/// The file is written to a temp name, decoded back with an independent decoder (Symphonia) and
/// required to match the encoder input bit-for-bit before it is renamed into place.
/// Quantise and encode to FLAC bytes. Returns the stream and the integer samples that were encoded.
pub fn encode_flac(buf: &AudioBuffer, bits: FlacBits) -> Result<(Vec<u8>, Vec<i32>), ExportError> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;

    let ch = buf.spec.channels;
    if !(1..=8).contains(&ch) || !buf.samples.len().is_multiple_of(ch) {
        return Err(ExportError::Invalid(
            "FLAC supports 1-8 channels and whole frames".into(),
        ));
    }
    let b = bits.bits();
    let mut dither = Dither::default();
    let ints: Vec<i32> = buf
        .samples
        .iter()
        .map(|s| quantize(*s, b, &mut dither))
        .collect();

    // Tuned on real music (see the real-audio tests). `flacenc` 0.5.1's fixed-predictor path is
    // badly inefficient at 24-bit (173% of raw PCM, larger than uncompressed), so 24-bit uses LPC
    // only (86% of raw). 16-bit keeps the default predictors with a higher LPC order (about 64%).
    let mut config = flacenc::config::Encoder::default();
    config.subframe_coding.qlpc.lpc_order = 16;
    if b > 16 {
        config.subframe_coding.use_fixed = false;
        config.block_size = 2048;
    }
    let config = config
        .into_verified()
        .map_err(|e| ExportError::Invalid(format!("FLAC config: {e:?}")))?;
    let source = flacenc::source::MemSource::from_samples(
        &ints,
        ch,
        b as usize,
        buf.spec.sample_rate as usize,
    );
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| ExportError::Invalid(format!("FLAC encode failed: {e:?}")))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream
        .write(&mut sink)
        .map_err(|e| ExportError::Invalid(format!("FLAC serialise failed: {e:?}")))?;
    let mut bytes = sink.as_slice().to_vec();
    fix_streaminfo_block_sizes(&mut bytes)?;
    Ok((bytes, ints))
}

/// `flacenc` 0.5.1 stores the size of a short final block as STREAMINFO's *minimum* block size.
/// The FLAC specification defines the minimum as excluding the last block, so a fixed-block-size
/// stream must have min == max. Strict readers (Symphonia) treat min != max as a variable-block
/// stream and reject every frame. Patch the two bytes so the file is conformant for all decoders.
fn fix_streaminfo_block_sizes(bytes: &mut [u8]) -> Result<(), ExportError> {
    // "fLaC", then the STREAMINFO block header (type 0, length 34), then min/max block size (u16 BE).
    if bytes.len() < 22
        || &bytes[..4] != b"fLaC"
        || bytes[4] & 0x7F != 0
        || bytes[5..8] != [0, 0, 34]
    {
        return Err(ExportError::Invalid(
            "unexpected FLAC stream layout from the encoder".into(),
        ));
    }
    let max = [bytes[10], bytes[11]];
    bytes[8..10].copy_from_slice(&max);
    Ok(())
}

/// Encode `buf` as FLAC (lossless at the chosen bit depth; TPDF dither when reducing from float).
/// The file is written to a temp name, decoded back with an independent decoder (Symphonia) and
/// required to match the encoder input bit-for-bit before it is renamed into place.
pub fn write_flac(
    path: &Path,
    buf: &AudioBuffer,
    bits: FlacBits,
    overwrite: bool,
) -> Result<FlacInfo, ExportError> {
    let ch = buf.spec.channels;
    if path.exists() && !overwrite {
        return Err(ExportError::Invalid(format!(
            "{} already exists",
            path.display()
        )));
    }
    let b = bits.bits();
    let (bytes, ints) = encode_flac(buf, bits)?;

    let tmp = tmp_path(path);
    let result = (|| -> Result<FlacInfo, ExportError> {
        fs::write(&tmp, &bytes)?;
        // Independent round-trip validation.
        let (back, _) = audio_decode::decode_file(&tmp)
            .map_err(|e| ExportError::Invalid(format!("validation decode failed: {e}")))?;
        if back.spec.channels != ch
            || back.spec.sample_rate != buf.spec.sample_rate
            || back.frames() != buf.frames()
        {
            return Err(ExportError::Invalid(format!(
                "validation mismatch: wrote {} ch {} Hz {} frames, read {} ch {} Hz {} frames",
                ch,
                buf.spec.sample_rate,
                buf.frames(),
                back.spec.channels,
                back.spec.sample_rate,
                back.frames()
            )));
        }
        let scale = (1i64 << (b - 1)) as f64;
        for (i, (q, got)) in ints.iter().zip(&back.samples).enumerate() {
            if (*q as f64 / scale - *got as f64).abs() > 1e-6 {
                return Err(ExportError::Invalid(format!(
                    "validation mismatch at sample {i}: wrote {q}, read back {got}"
                )));
            }
        }
        // The rename replaces an existing file in one step (MoveFileExW with MOVEFILE_REPLACE_EXISTING on Windows), so a failure
        // leaves the old file intact; deleting it first would leave neither if the rename then failed.
        fs::rename(&tmp, path)?;
        Ok(FlacInfo {
            channels: ch as u16,
            sample_rate: buf.spec.sample_rate,
            bits: b as u16,
            frames: buf.frames() as u64,
        })
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod flac_tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn scratch(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("vyom_flac_{}_{name}", std::process::id()));
        let _ = fs::remove_file(&p);
        p
    }

    fn signal(layout: ChannelLayout, frames: usize) -> AudioBuffer {
        let ch = layout.channel_count();
        AudioBuffer {
            spec: AudioSpec::new(48000, layout),
            samples: (0..frames * ch)
                .map(|i| {
                    (((i / ch) as f32 * 0.013 + (i % ch) as f32).sin() * 0.6)
                        + ((i % 7) as f32 - 3.0) * 0.001
                })
                .collect(),
        }
    }

    #[test]
    fn flac_roundtrips_losslessly_for_every_layout_and_depth() {
        for layout in [
            ChannelLayout::Mono,
            ChannelLayout::Stereo,
            ChannelLayout::Surround51,
            ChannelLayout::Surround71,
        ] {
            for bits in [FlacBits::B16, FlacBits::B24] {
                let p = scratch(&format!("{}_{}.flac", layout.channel_count(), bits.bits()));
                let b = signal(layout, 20_000);
                let info = write_flac(&p, &b, bits, false)
                    .unwrap_or_else(|e| panic!("{layout} {bits:?}: {e}"));
                assert_eq!(
                    (info.channels as usize, info.frames),
                    (layout.channel_count(), 20_000)
                );
                let i = audio_decode::inspect(&p).unwrap();
                assert_eq!((i.channels, i.sample_rate), (layout.channel_count(), 48000));
                assert!(
                    fs::metadata(&p).unwrap().len() < (20_000 * layout.channel_count() * 3) as u64,
                    "FLAC should be smaller than raw 24-bit PCM"
                );
                fs::remove_file(p).unwrap();
            }
        }
    }

    #[test]
    fn flac_refuses_overwrite_and_leaves_no_temp_file() {
        let p = scratch("exists.flac");
        let b = signal(ChannelLayout::Stereo, 5000);
        write_flac(&p, &b, FlacBits::B16, false).unwrap();
        assert!(write_flac(&p, &b, FlacBits::B16, false).is_err());
        assert!(!tmp_path(&p).exists());
        assert!(write_flac(&p, &b, FlacBits::B24, true).is_ok());
        fs::remove_file(p).unwrap();
    }

    #[test]
    fn flac_handles_silence_full_scale_and_non_finite() {
        let p = scratch("edge.flac");
        let mut b = signal(ChannelLayout::Stereo, 8000);
        b.samples[..4000].fill(0.0);
        b.samples[4000] = 1.0;
        b.samples[4001] = -1.0;
        b.samples[4002] = f32::NAN;
        b.samples[4003] = f32::INFINITY;
        write_flac(&p, &b, FlacBits::B24, false).unwrap();
        fs::remove_file(p).unwrap();
    }

    #[test]
    fn rendering_can_be_cancelled_and_reports_monotonic_progress() {
        let input = signal(ChannelLayout::Stereo, 48000 * 3);
        let cancel = AtomicBool::new(false);
        let mut seen = Vec::new();
        let out = render_offline_ctl(
            &input,
            GraphConfig::new(audio_graph::Mode::Bypass),
            ChannelLayout::Stereo,
            &cancel,
            &mut |p| seen.push(p),
        )
        .unwrap();
        assert_eq!(out.frames(), input.frames());
        assert!(
            seen.windows(2).all(|w| w[1] >= w[0])
                && (seen.last().copied().unwrap() - 1.0).abs() < 1e-6
        );

        let cancel = AtomicBool::new(false);
        let mut calls = 0;
        let r = render_offline_ctl(
            &input,
            GraphConfig::new(audio_graph::Mode::Bypass),
            ChannelLayout::Stereo,
            &cancel,
            &mut |_| {
                calls += 1;
                if calls == 3 {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            },
        );
        assert!(matches!(r, Err(ExportError::Cancelled)));
        assert_eq!(calls, 3, "must stop at the next block boundary");
    }
}

#[cfg(test)]
mod offline_tests {
    use super::*;
    use audio_graph::Mode;

    #[test]
    fn offline_render_is_latency_compensated_and_exact_length() {
        let n = 10_000;
        let input = AudioBuffer {
            spec: AudioSpec::new(48000, ChannelLayout::Stereo),
            samples: (0..n * 2)
                .map(|i| ((i / 2) as f32 * 0.02).sin() * 0.3)
                .collect(),
        };
        let out = render_offline(
            &input,
            GraphConfig::new(Mode::Bypass),
            ChannelLayout::Stereo,
        )
        .unwrap();
        assert_eq!(out.frames(), n);
        assert_eq!(
            out.samples, input.samples,
            "bypass below the ceiling must be sample-identical"
        );
    }

    #[test]
    fn upmix_to_51_writes_a_valid_six_channel_file() {
        let input = AudioBuffer {
            spec: AudioSpec::new(48000, ChannelLayout::Stereo),
            samples: (0..48000 * 2)
                .map(|i| ((i / 2) as f32 * 0.03).sin() * 0.3)
                .collect(),
        };
        let cfg = GraphConfig::new(Mode::Upmix(Default::default()));
        let out = render_offline(&input, cfg, ChannelLayout::Surround51).unwrap();
        assert_eq!(out.spec.channels, 6);
        let mut p = std::env::temp_dir();
        p.push(format!("vyom_up51_{}.wav", std::process::id()));
        let _ = fs::remove_file(&p);
        let info = write_wav(&p, &out, WavFormat::Pcm24, false).unwrap();
        assert_eq!(
            (info.channels, info.channel_mask, info.frames),
            (6, 0x3F, 48000)
        );
        fs::remove_file(p).unwrap();
    }
}
