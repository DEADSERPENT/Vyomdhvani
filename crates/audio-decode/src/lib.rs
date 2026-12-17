//! Symphonia-backed decoding to interleaved float32. Never panics on malformed input.

use std::fmt;
use std::fs::File;
use std::path::Path;
use std::sync::OnceLock;

use audio_types::{AudioBuffer, AudioSpec, ChannelLayout};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia_opus::OpusDecoder;

#[derive(Debug)]
pub enum DecodeError {
    Io(std::io::Error),
    Unsupported(String),
    NoAudioTrack,
    Decode(String),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Unsupported(s) => write!(f, "unsupported or unrecognised file: {s}"),
            Self::NoAudioTrack => f.write_str("no audio track found"),
            Self::Decode(s) => write!(f, "decode error: {s}"),
        }
    }
}

impl std::error::Error for DecodeError {}

impl From<std::io::Error> for DecodeError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

fn map_sym(e: SymError) -> DecodeError {
    match e {
        SymError::IoError(e) => DecodeError::Io(e),
        SymError::Unsupported(s) => DecodeError::Unsupported(s.to_string()),
        other => DecodeError::Decode(other.to_string()),
    }
}

/// Facts about a source, available without decoding the whole file.
#[derive(Clone, Debug)]
pub struct SourceInfo {
    pub codec: String,
    pub sample_rate: u32,
    pub channels: usize,
    pub layout: Option<ChannelLayout>,
    pub bits_per_sample: Option<u32>,
    pub total_frames: Option<u64>,
}

impl SourceInfo {
    pub fn duration_secs(&self) -> Option<f64> {
        self.total_frames
            .map(|f| f as f64 / self.sample_rate as f64)
    }
}

/// Human-readable codec name (e.g. "MP3", "AAC", "FLAC") instead of Symphonia's numeric ID.
pub fn codec_name(id: symphonia::core::codecs::audio::AudioCodecId) -> String {
    use symphonia::core::codecs::audio::well_known::*;
    match id {
        CODEC_ID_MP1 => "MP1".into(),
        CODEC_ID_MP2 => "MP2".into(),
        CODEC_ID_MP3 => "MP3".into(),
        CODEC_ID_AAC => "AAC".into(),
        CODEC_ID_FLAC => "FLAC".into(),
        CODEC_ID_VORBIS => "Vorbis".into(),
        CODEC_ID_OPUS => "Opus".into(),
        CODEC_ID_ALAC => "ALAC".into(),
        CODEC_ID_PCM_S16LE | CODEC_ID_PCM_S16BE => "PCM 16-bit".into(),
        CODEC_ID_PCM_S24LE => "PCM 24-bit".into(),
        CODEC_ID_PCM_S32LE => "PCM 32-bit".into(),
        CODEC_ID_PCM_F32LE => "PCM float32".into(),
        CODEC_ID_PCM_F64LE => "PCM float64".into(),
        CODEC_ID_PCM_U8 | CODEC_ID_PCM_S8 => "PCM 8-bit".into(),
        CODEC_ID_PCM_ALAW => "A-law".into(),
        CODEC_ID_PCM_MULAW => "mu-law".into(),
        CODEC_ID_ADPCM_MS | CODEC_ID_ADPCM_IMA_WAV => "ADPCM".into(),
        other => format!("{other:?}"),
    }
}

/// Names the container a file really is, from its first bytes, regardless of its extension. Used to
/// explain a failure ("this is a WMA file saved as .mp3") and by the tests. `None` means unrecognised.
pub fn sniff_container(head: &[u8]) -> Option<&'static str> {
    let starts = |s: &[u8]| head.starts_with(s);
    let at = |o: usize, s: &[u8]| head.len() >= o + s.len() && &head[o..o + s.len()] == s;
    if starts(b"RIFF") && at(8, b"WAVE") {
        return Some("WAV");
    }
    if starts(b"RIFF") && at(8, b"AVI ") {
        return Some("AVI video");
    }
    if starts(b"FORM") && (at(8, b"AIFF") || at(8, b"AIFC")) {
        return Some("AIFF");
    }
    if starts(b"fLaC") {
        return Some("FLAC");
    }
    if starts(b"OggS") {
        return Some("Ogg");
    }
    if starts(&[0x1A, 0x45, 0xDF, 0xA3]) {
        let window = &head[..head.len().min(64)];
        return Some(if window.windows(4).any(|w| w == b"webm") {
            "WebM"
        } else {
            "Matroska"
        });
    }
    if at(4, b"ftyp") {
        return Some("MP4 / M4A");
    }
    if starts(b"caff") {
        return Some("CAF");
    }
    if starts(&[0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11]) {
        return Some("Windows Media (WMA/ASF)");
    }
    if starts(b"#!AMR") {
        return Some("AMR");
    }
    if starts(b"MThd") {
        return Some("MIDI (notes, not audio)");
    }
    if starts(b"ID3") || (head.len() >= 2 && head[0] == 0xFF && head[1] & 0xE0 == 0xE0) {
        return Some("MP3 / MPEG audio");
    }
    None
}

/// The first bytes of a file, for `sniff_container`.
fn head_of(path: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut buf = vec![0u8; 4096];
    let n = File::open(path)
        .and_then(|mut f| f.read(&mut buf))
        .unwrap_or(0);
    buf.truncate(n);
    buf
}

/// Largest decode held in memory: 1e9 samples is 4 GB of float32, about 3.5 hours of 48 kHz stereo.
pub const MAX_DECODED_SAMPLES: usize = 1_000_000_000;
const MAX_SAMPLE_RATE: u32 = 768_000;
const MAX_CHANNELS: usize = 32;

fn check_params(rate: u32, channels: usize) -> Result<(), DecodeError> {
    if rate == 0 || rate > MAX_SAMPLE_RATE {
        return Err(DecodeError::Unsupported(format!(
            "sample rate {rate} Hz is outside 1 to {MAX_SAMPLE_RATE} Hz"
        )));
    }
    if channels == 0 || channels > MAX_CHANNELS {
        return Err(DecodeError::Unsupported(format!(
            "{channels} channels is outside 1 to {MAX_CHANNELS}"
        )));
    }
    Ok(())
}

/// Run decoder code so that a bug in it on a hostile file becomes an error instead of taking the app
/// (or the playback thread) down.
fn guarded<T>(what: &str, f: impl FnOnce() -> Result<T, DecodeError>) -> Result<T, DecodeError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
        Err(DecodeError::Decode(format!(
            "the decoder failed while {what}; the file is damaged or not valid audio"
        )))
    })
}

/// Frames an Opus stream asks the decoder to discard at the start (RFC 7845 "pre-skip", normally 312 at
/// 48 kHz = 6.5 ms): the codec's warm-up, not music. Taken from the container's delay if it gives one,
/// else from the stream's own `OpusHead`. Zero for every other codec, whose behaviour is unchanged.
fn opus_pre_skip(
    delay: Option<u32>,
    params: &symphonia::core::codecs::audio::AudioCodecParameters,
) -> u64 {
    use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
    if params.codec != CODEC_ID_OPUS {
        return 0;
    }
    if let Some(d) = delay {
        return d as u64;
    }
    match params.extra_data.as_deref() {
        Some(h) if h.len() >= 12 && h.starts_with(b"OpusHead") => {
            u16::from_le_bytes([h[10], h[11]]) as u64
        }
        _ => 0,
    }
}

/// Decoders: everything Symphonia is built with, plus Opus (pure Rust, no unsafe code).
fn codecs() -> &'static CodecRegistry {
    static REG: OnceLock<CodecRegistry> = OnceLock::new();
    REG.get_or_init(|| {
        let mut r = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut r);
        r.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);
        r
    })
}

fn open(path: &Path) -> Result<Box<dyn FormatReader>, DecodeError> {
    // Only regular files: never a device, pipe or directory, whatever the path says.
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Err(DecodeError::Unsupported("not a regular file".into()));
    }
    if meta.len() == 0 {
        return Err(DecodeError::Unsupported("the file is empty".into()));
    }
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    // The file's content decides the format; the extension is only a hint.
    guarded("reading the file", || {
        symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(map_sym)
    })
    .map_err(|e| match e {
        DecodeError::Unsupported(why) => {
            let kind = sniff_container(&head_of(path));
            let named = match kind {
                Some(k) => format!("this file is {k}, which could not be read ({why})"),
                None => format!("the file's content is not a recognised audio format ({why})"),
            };
            DecodeError::Unsupported(named)
        }
        other => other,
    })
}

/// Read stream parameters without decoding.
pub fn inspect(path: &Path) -> Result<SourceInfo, DecodeError> {
    guarded("reading the file's properties", || inspect_unguarded(path))
}

fn inspect_unguarded(path: &Path) -> Result<SourceInfo, DecodeError> {
    let format = open(path)?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(DecodeError::NoAudioTrack)?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or(DecodeError::NoAudioTrack)?;
    let channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(0);
    if let Some(rate) = params.sample_rate {
        check_params(rate, channels.max(1))?;
    }
    Ok(SourceInfo {
        codec: codec_name(params.codec),
        sample_rate: params.sample_rate.unwrap_or(0),
        channels,
        layout: ChannelLayout::from_channel_count(channels),
        bits_per_sample: params.bits_per_sample,
        total_frames: track.num_frames,
    })
}

/// Decode an entire file to interleaved f32. Non-finite samples are sanitised to 0.
/// Undecodable packets are skipped (counted in the returned report), not fatal.
pub fn decode_file(path: &Path) -> Result<(AudioBuffer, DecodeReport), DecodeError> {
    guarded("decoding the file", || decode_file_unguarded(path))
}

fn decode_file_unguarded(path: &Path) -> Result<(AudioBuffer, DecodeReport), DecodeError> {
    let mut format = open(path)?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(DecodeError::NoAudioTrack)?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or(DecodeError::NoAudioTrack)?;
    let pre_skip = opus_pre_skip(track.delay, params);
    let mut decoder = codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(map_sym)?;

    let mut report = DecodeReport::default();
    let mut out: Option<AudioBuffer> = None;
    let mut scratch: Vec<f32> = Vec::new();

    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(map_sym(e)),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                let spec = buf.spec();
                let channels = spec.channels().count();
                let target = out.get_or_insert_with(|| {
                    AudioBuffer::new(AudioSpec {
                        sample_rate: spec.rate(),
                        channels,
                        layout: ChannelLayout::from_channel_count(channels),
                    })
                });
                if target.spec.channels != channels || target.spec.sample_rate != spec.rate() {
                    return Err(DecodeError::Unsupported(
                        "stream format changed mid-file".into(),
                    ));
                }
                check_params(spec.rate(), channels)?;
                buf.copy_to_vec_interleaved(&mut scratch);
                if target.samples.len() + scratch.len() > MAX_DECODED_SAMPLES {
                    return Err(DecodeError::Unsupported(format!(
                        "the file is too long to process in memory (limit {} million samples)",
                        MAX_DECODED_SAMPLES / 1_000_000
                    )));
                }
                target.samples.extend_from_slice(&scratch);
            }
            Err(SymError::DecodeError(_)) => report.skipped_packets += 1,
            Err(e) => return Err(map_sym(e)),
        }
    }

    let mut buffer = out.ok_or(DecodeError::NoAudioTrack)?;
    let drop = (pre_skip as usize * buffer.spec.channels).min(buffer.samples.len());
    buffer.samples.drain(..drop);
    report.sanitised_samples = buffer.sanitize();
    Ok((buffer, report))
}

#[derive(Clone, Debug, Default)]
pub struct DecodeReport {
    pub skipped_packets: usize,
    pub sanitised_samples: usize,
}

// ---------------------------------------------------------------------------------------------
// Streaming decoder (decoder worker thread)
// ---------------------------------------------------------------------------------------------

use symphonia::core::codecs::audio::AudioDecoder;
use symphonia::core::formats::SeekMode;
use symphonia::core::formats::SeekTo;
use symphonia::core::units::Time;

/// Packet-at-a-time decoder with accurate seeking. Used by the playback engine's decoder worker.
pub struct StreamDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    info: SourceInfo,
    /// Frames (at the source rate) still to discard after an accurate seek landed early.
    skip_frames: u64,
    scratch: Vec<f32>,
    pub skipped_packets: usize,
}

impl StreamDecoder {
    pub fn open(path: &Path) -> Result<Self, DecodeError> {
        let info = inspect(path)?;
        if info.channels == 0 || info.sample_rate == 0 {
            return Err(DecodeError::Unsupported(
                "stream has no channel or sample-rate information".into(),
            ));
        }
        check_params(info.sample_rate, info.channels)?;
        let format = open(path)?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or(DecodeError::NoAudioTrack)?;
        let track_id = track.id;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or(DecodeError::NoAudioTrack)?;
        let pre_skip = opus_pre_skip(track.delay, params);
        let decoder = codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(map_sym)?;
        Ok(Self {
            format,
            decoder,
            track_id,
            info,
            skip_frames: pre_skip,
            scratch: Vec::new(),
            skipped_packets: 0,
        })
    }

    pub fn info(&self) -> &SourceInfo {
        &self.info
    }

    /// Append the next packet's interleaved f32 samples (non-finite values zeroed) to `out`.
    /// Returns `Ok(false)` at end of stream.
    pub fn next_block(&mut self, out: &mut Vec<f32>) -> Result<bool, DecodeError> {
        guarded("decoding", || self.next_block_unguarded(out))
    }

    fn next_block_unguarded(&mut self, out: &mut Vec<f32>) -> Result<bool, DecodeError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(false),
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false)
                }
                Err(e) => return Err(map_sym(e)),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(buf) => {
                    let ch = buf.spec().channels().count();
                    if ch != self.info.channels {
                        return Err(DecodeError::Unsupported(
                            "channel count changed mid-stream".into(),
                        ));
                    }
                    buf.copy_to_vec_interleaved(&mut self.scratch);
                    for s in &mut self.scratch {
                        if !s.is_finite() {
                            *s = 0.0;
                        }
                    }
                    let frames = (self.scratch.len() / ch) as u64;
                    let skip = self.skip_frames.min(frames);
                    self.skip_frames -= skip;
                    if skip < frames {
                        out.extend_from_slice(&self.scratch[skip as usize * ch..]);
                        return Ok(true);
                    }
                }
                Err(SymError::DecodeError(_)) => self.skipped_packets += 1,
                Err(e) => return Err(map_sym(e)),
            }
        }
    }

    /// Seek to `secs`. Returns the exact position playback will resume from (accurate mode
    /// lands at or before the target; leading frames are discarded so the result is exact).
    pub fn seek(&mut self, secs: f64) -> Result<f64, DecodeError> {
        guarded("seeking", || self.seek_unguarded(secs))
    }

    fn seek_unguarded(&mut self, secs: f64) -> Result<f64, DecodeError> {
        let secs = if secs.is_finite() { secs.max(0.0) } else { 0.0 };
        let time = Time::try_from_secs_f64(secs)
            .ok_or_else(|| DecodeError::Decode("seek time out of range".into()))?;
        let seeked = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(map_sym)?;
        self.decoder.reset();
        let tb = self
            .format
            .tracks()
            .iter()
            .find(|t| t.id == self.track_id)
            .and_then(|t| t.time_base);
        let to_secs = |ts: symphonia::core::units::Timestamp| {
            tb.and_then(|b| b.calc_time(ts)).map(|t| t.as_secs_f64())
        };
        let (req, act) = (
            to_secs(seeked.required_ts).unwrap_or(secs),
            to_secs(seeked.actual_ts).unwrap_or(secs),
        );
        self.skip_frames = ((req - act).max(0.0) * self.info.sample_rate as f64).round() as u64;
        Ok(req.max(act))
    }
}
