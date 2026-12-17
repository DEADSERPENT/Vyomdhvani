//! One front door for audio files: probe, read and write by format, with a single error type. Reading is the
//! hardened decoder (content sniffing, size limits, panic guard); writing is the atomic, validated exporter.
//! Callers that only need "open this file" or "save this buffer" use this instead of two crates.

use audio_decode::SourceInfo;
use audio_export::{write_flac, write_wav, write_wav_custom, FlacBits, WavInfo};
use audio_types::AudioBuffer;
use std::fmt;
use std::path::Path;

pub use audio_export::WavFormat;

/// Container and sample format of a file to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Wav(WavFormat),
    Flac16,
    Flac24,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Wav(_) => "wav",
            Self::Flac16 | Self::Flac24 => "flac",
        }
    }

    /// Parse the names the app uses: `pcm16`, `pcm24`, `pcm32`, `float32`, `flac16`, `flac24`.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "pcm16" => Self::Wav(WavFormat::Pcm16),
            "pcm24" => Self::Wav(WavFormat::Pcm24),
            "pcm32" => Self::Wav(WavFormat::Pcm32),
            "float32" => Self::Wav(WavFormat::Float32),
            "flac16" => Self::Flac16,
            "flac24" => Self::Flac24,
            _ => return None,
        })
    }
}

#[derive(Debug)]
pub enum IoError {
    Read(String),
    Write(String),
    Unsupported(String),
}

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(s) | Self::Write(s) | Self::Unsupported(s) => f.write_str(s),
        }
    }
}
impl std::error::Error for IoError {}

/// What was written, read back from the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub channels: usize,
    pub sample_rate: u32,
    pub bits: u16,
    pub frames: u64,
}

impl From<WavInfo> for Written {
    fn from(i: WavInfo) -> Self {
        Self {
            channels: i.channels as usize,
            sample_rate: i.sample_rate,
            bits: i.bits,
            frames: i.frames,
        }
    }
}

/// File extensions the reader opens (the decoder also identifies files by content, so a wrong extension is fine).
pub const READABLE_EXTENSIONS: &[&str] = &[
    "wav", "flac", "mp3", "ogg", "oga", "opus", "m4a", "mp4", "aac", "aif", "aiff", "caf", "mka",
    "webm", "mp2", "mp1",
];

pub fn is_readable_extension(ext: &str) -> bool {
    READABLE_EXTENSIONS
        .iter()
        .any(|e| e.eq_ignore_ascii_case(ext))
}

/// Properties of a file without decoding it.
pub fn probe(path: &Path) -> Result<SourceInfo, IoError> {
    audio_decode::inspect(path).map_err(|e| IoError::Read(e.to_string()))
}

/// Decode a whole file to float32.
pub fn read(path: &Path) -> Result<AudioBuffer, IoError> {
    audio_decode::decode_file(path)
        .map(|(b, _)| b)
        .map_err(|e| IoError::Read(e.to_string()))
}

/// Write `buf`. A WAV with a standard layout gets its speaker mask; any other channel count is written as a direct-out
/// WAV with no mask. FLAC carries up to eight channels. Never replaces an existing file unless `overwrite` is set.
pub fn write(
    path: &Path,
    buf: &AudioBuffer,
    format: Format,
    overwrite: bool,
) -> Result<Written, IoError> {
    let err = |e: audio_export::ExportError| IoError::Write(e.to_string());
    match format {
        Format::Wav(f) => {
            let info = if buf.spec.layout.is_some() {
                write_wav(path, buf, f, overwrite)
            } else {
                write_wav_custom(path, buf, f, 0, overwrite)
            }
            .map_err(err)?;
            Ok(info.into())
        }
        Format::Flac16 | Format::Flac24 => {
            let bits = if format == Format::Flac16 {
                FlacBits::B16
            } else {
                FlacBits::B24
            };
            if buf.spec.channels > 8 {
                return Err(IoError::Unsupported(
                    "FLAC carries at most 8 channels; use WAV".into(),
                ));
            }
            let i = write_flac(path, buf, bits, overwrite).map_err(err)?;
            Ok(Written {
                channels: i.channels as usize,
                sample_rate: i.sample_rate,
                bits: i.bits,
                frames: i.frames,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_types::{AudioSpec, ChannelLayout};

    fn scratch(name: &str) -> std::path::PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("vyom_io_{}_{name}", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    fn tone(ch: usize) -> AudioBuffer {
        let layout = ChannelLayout::from_channel_count(ch);
        let samples = (0..4800 * ch)
            .map(|i| (((i / ch) as f32) * 0.05 + (i % ch) as f32).sin() * 0.25)
            .collect();
        AudioBuffer {
            spec: AudioSpec {
                sample_rate: 48000,
                channels: ch,
                layout,
            },
            samples,
        }
    }

    #[test]
    fn write_then_probe_then_read_round_trips_every_format() {
        for (name, ch) in [
            ("float32", 2usize),
            ("pcm24", 2),
            ("pcm16", 1),
            ("pcm32", 6),
            ("flac24", 2),
            ("flac16", 8),
        ] {
            let f = Format::parse(name).unwrap();
            let path = scratch(&format!("rt_{name}_{ch}.{}", f.extension()));
            let b = tone(ch);
            let w = write(&path, &b, f, false).unwrap();
            assert_eq!(
                (w.channels, w.sample_rate, w.frames),
                (ch, 48000, 4800),
                "{name}"
            );
            let info = probe(&path).unwrap();
            assert_eq!((info.channels, info.sample_rate), (ch, 48000));
            let back = read(&path).unwrap();
            assert_eq!(back.samples.len(), b.samples.len(), "{name}");
            if name == "float32" {
                assert_eq!(back.samples, b.samples, "float32 is exact");
            } else {
                let worst = back
                    .samples
                    .iter()
                    .zip(&b.samples)
                    .map(|(x, y)| (x - y).abs())
                    .fold(0.0f32, f32::max);
                assert!(worst < 1.0 / 16384.0, "{name}: {worst}");
            }
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn existing_files_are_protected_and_odd_channel_counts_are_direct_out() {
        let path = scratch("protect.wav");
        write(&path, &tone(2), Format::Wav(WavFormat::Pcm16), false).unwrap();
        assert!(write(&path, &tone(2), Format::Wav(WavFormat::Pcm16), false).is_err());
        assert!(write(&path, &tone(2), Format::Wav(WavFormat::Pcm16), true).is_ok());
        let twelve = AudioBuffer {
            spec: AudioSpec {
                sample_rate: 48000,
                channels: 12,
                layout: None,
            },
            samples: vec![0.1; 12 * 480],
        };
        let p12 = scratch("twelve.wav");
        let w = write(&p12, &twelve, Format::Wav(WavFormat::Float32), false).unwrap();
        assert_eq!(w.channels, 12);
        assert!(matches!(
            write(&scratch("twelve.flac"), &twelve, Format::Flac24, false),
            Err(IoError::Unsupported(_))
        ));
        let _ = (std::fs::remove_file(path), std::fs::remove_file(p12));
    }

    #[test]
    fn names_and_extensions() {
        assert_eq!(Format::parse("flac16"), Some(Format::Flac16));
        assert_eq!(Format::parse("mp3"), None);
        assert_eq!(Format::Wav(WavFormat::Pcm24).extension(), "wav");
        assert!(
            is_readable_extension("FLAC")
                && is_readable_extension("webm")
                && !is_readable_extension("exe")
        );
    }

    #[test]
    fn unreadable_input_is_an_error_not_a_panic() {
        let p = scratch("junk.wav");
        std::fs::write(&p, b"this is not audio at all").unwrap();
        assert!(matches!(read(&p), Err(IoError::Read(_))));
        assert!(probe(Path::new("Z:\\no\\such\\file.wav")).is_err());
        let _ = std::fs::remove_file(p);
    }
}
