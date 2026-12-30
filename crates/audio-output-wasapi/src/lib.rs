//! WASAPI backend: endpoint enumeration, capability probing and shared-mode rendering.
//! Windows only. This crate owns COM and OS calls; it contains no DSP.

#![cfg(windows)]

mod capture;
mod device;
mod priority;
mod stream;
mod volume;
mod watch;

pub use capture::{
    open_capture, open_capture_stream, qpc_now_100ns, CaptureData, CaptureHandle, CapturePacket,
    CaptureSink, CaptureSource, SinkFactory,
};
pub use device::{
    list_devices, list_inputs, probe_device, DeviceInfo, EnginePeriods, FormatProbe, InputInfo,
    ProbeReport, Support,
};
pub use priority::ahead_of_ordinary_work;
pub use stream::{
    open_stream, ClockReading, RenderCallback, StreamHandle, StreamInfo, StreamOptions,
};
pub use volume::{open_volume, VolumeController, VolumeState};
pub use watch::{watch_devices, DeviceEvent, DeviceWatcher};

use audio_types::ChannelLayout;
use std::fmt;
use windows::core::GUID;
use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0};
use windows::Win32::Media::KernelStreaming::KSDATAFORMAT_SUBTYPE_PCM;
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;

#[derive(Debug, Clone)]
pub struct WasapiError(pub String);

impl fmt::Display for WasapiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for WasapiError {}

impl From<windows::core::Error> for WasapiError {
    fn from(e: windows::core::Error) -> Self {
        WasapiError(format!(
            "{} (HRESULT 0x{:08X})",
            e.message(),
            e.code().0 as u32
        ))
    }
}

pub type Result<T> = std::result::Result<T, WasapiError>;

/// Initialises COM for the current thread for as long as it lives.
pub struct ComGuard {
    initialised: bool,
}

impl ComGuard {
    pub fn new() -> Result<Self> {
        // S_FALSE (already initialised) is fine; RPC_E_CHANGED_MODE means another apartment
        // model is active on this thread, which we can still use.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Ok(Self {
            initialised: hr.is_ok(),
        })
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.initialised {
            unsafe { CoUninitialize() };
        }
    }
}

/// Sample encoding of a stream format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleKind {
    Float32,
    Pcm16,
    Pcm24,
    Pcm32,
    Other,
}

/// A decoded WAVEFORMATEX(TENSIBLE) description, for display and decisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub is_float: bool,
    /// 0 when the format is plain WAVEFORMATEX with no mask.
    pub channel_mask: u32,
}

impl FormatInfo {
    pub fn kind(&self) -> SampleKind {
        match (self.is_float, self.bits) {
            (true, 32) => SampleKind::Float32,
            (false, 16) => SampleKind::Pcm16,
            (false, 24) => SampleKind::Pcm24,
            (false, 32) => SampleKind::Pcm32,
            _ => SampleKind::Other,
        }
    }

    pub fn layout(&self) -> Option<ChannelLayout> {
        [
            ChannelLayout::Mono,
            ChannelLayout::Stereo,
            ChannelLayout::Surround51,
            ChannelLayout::Surround51Side,
            ChannelLayout::Surround71,
            ChannelLayout::Surround71Wide,
            ChannelLayout::Surround714,
        ]
        .into_iter()
        .find(|l| {
            l.channel_count() == self.channels as usize
                && (self.channel_mask == 0 || l.win_channel_mask() == self.channel_mask)
        })
    }
}

impl fmt::Display for FormatInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let enc = if self.is_float { "float" } else { "int" };
        write!(
            f,
            "{} Hz, {} ch, {}-bit {}",
            self.sample_rate, self.channels, self.bits, enc
        )?;
        if self.channel_mask != 0 {
            write!(f, ", mask 0x{:X}", self.channel_mask)?;
            if let Some(l) = self.layout() {
                write!(f, " ({l})")?;
            }
        }
        Ok(())
    }
}

/// Parse a format struct owned by Windows.
///
/// # Safety
/// `p` must point to a valid WAVEFORMATEX, and to a full WAVEFORMATEXTENSIBLE when its
/// tag is WAVE_FORMAT_EXTENSIBLE.
pub(crate) unsafe fn parse_format(p: *const WAVEFORMATEX) -> FormatInfo {
    let w = std::ptr::read_unaligned(p);
    let (tag, channels, rate, bits) = (
        w.wFormatTag,
        w.nChannels,
        w.nSamplesPerSec,
        w.wBitsPerSample,
    );
    if tag == WAVE_FORMAT_EXTENSIBLE {
        let e = std::ptr::read_unaligned(p as *const WAVEFORMATEXTENSIBLE);
        let (sub, mask): (GUID, u32) = (e.SubFormat, e.dwChannelMask);
        FormatInfo {
            sample_rate: rate,
            channels,
            bits,
            is_float: sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            channel_mask: mask,
        }
    } else {
        FormatInfo {
            sample_rate: rate,
            channels,
            bits,
            is_float: tag == WAVE_FORMAT_IEEE_FLOAT,
            channel_mask: 0,
        }
    }
}

/// Build the WAVEFORMATEXTENSIBLE for a layout. The mask comes from `ChannelLayout`,
/// so channel order and mask cannot disagree.
pub fn make_format(
    sample_rate: u32,
    layout: ChannelLayout,
    kind: SampleKind,
) -> Option<WAVEFORMATEXTENSIBLE> {
    let (bits, float) = match kind {
        SampleKind::Float32 => (32u16, true),
        SampleKind::Pcm16 => (16, false),
        SampleKind::Pcm24 => (24, false),
        SampleKind::Pcm32 => (32, false),
        SampleKind::Other => return None,
    };
    let channels = layout.channel_count() as u16;
    let block_align = channels * bits / 8;
    Some(WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE,
            nChannels: channels,
            nSamplesPerSec: sample_rate,
            nAvgBytesPerSec: sample_rate * block_align as u32,
            nBlockAlign: block_align,
            wBitsPerSample: bits,
            cbSize: (std::mem::size_of::<WAVEFORMATEXTENSIBLE>()
                - std::mem::size_of::<WAVEFORMATEX>()) as u16,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: bits,
        },
        dwChannelMask: layout.win_channel_mask(),
        SubFormat: if float {
            KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
        } else {
            KSDATAFORMAT_SUBTYPE_PCM
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensible_51_format_is_consistent() {
        let w = make_format(48000, ChannelLayout::Surround51, SampleKind::Float32).unwrap();
        let info = unsafe { parse_format(std::ptr::addr_of!(w) as *const WAVEFORMATEX) };
        assert_eq!(info.channels, 6);
        assert_eq!(info.channel_mask, 0x3F);
        assert!(info.is_float);
        assert_eq!(info.layout(), Some(ChannelLayout::Surround51));
        let (align, avg) = (w.Format.nBlockAlign, w.Format.nAvgBytesPerSec);
        assert_eq!(align, 24);
        assert_eq!(avg, 48000 * 24);
        let cb = w.Format.cbSize;
        assert_eq!(cb, 22);
    }

    #[test]
    fn pcm16_stereo_roundtrip() {
        let w = make_format(44100, ChannelLayout::Stereo, SampleKind::Pcm16).unwrap();
        let info = unsafe { parse_format(std::ptr::addr_of!(w) as *const WAVEFORMATEX) };
        assert_eq!(info.kind(), SampleKind::Pcm16);
        assert_eq!(info.channel_mask, 3);
    }
}
