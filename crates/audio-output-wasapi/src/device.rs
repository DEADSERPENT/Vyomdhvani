//! Endpoint enumeration and capability probing.

use crate::{make_format, parse_format, ComGuard, FormatInfo, Result, SampleKind, WasapiError};
use audio_types::ChannelLayout;
use windows::core::{Interface, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, EDataFlow, IAudioClient, IAudioClient3, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_E_UNSUPPORTED_FORMAT,
    AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};

#[derive(Clone, Debug)]
pub struct DeviceInfo {
    /// Persistent endpoint ID (use this, not the name, to remember a device).
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    Ok(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? })
}

unsafe fn take_pwstr(p: PWSTR) -> String {
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as *const _));
    s
}

fn device_id(d: &IMMDevice) -> Result<String> {
    Ok(unsafe { take_pwstr(d.GetId()?) })
}

fn device_name(d: &IMMDevice) -> String {
    unsafe {
        let Ok(store) = d.OpenPropertyStore(STGM_READ) else {
            return "(unknown)".into();
        };
        let Ok(mut pv) = store.GetValue(&PKEY_Device_FriendlyName) else {
            return "(unknown)".into();
        };
        let p = pv.Anonymous.Anonymous.Anonymous.pwszVal;
        let name = if p.is_null() {
            "(unnamed)".to_string()
        } else {
            p.to_string().unwrap_or_default()
        };
        let _ = PropVariantClear(&mut pv);
        name
    }
}

pub fn list_devices() -> Result<Vec<DeviceInfo>> {
    let _com = ComGuard::new()?;
    let en = enumerator()?;
    let default_id = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) }
        .ok()
        .and_then(|d| device_id(&d).ok());
    let coll = unsafe { en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)? };
    let n = unsafe { coll.GetCount()? };
    let mut out = Vec::new();
    for i in 0..n {
        let d = unsafe { coll.Item(i)? };
        let id = device_id(&d)?;
        out.push(DeviceInfo {
            is_default: default_id.as_deref() == Some(id.as_str()),
            name: device_name(&d),
            id,
        });
    }
    Ok(out)
}

/// An active capture endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputInfo {
    pub id: String,
    pub name: String,
    /// Channels of its shared-mode format.
    pub channels: u16,
    pub is_default: bool,
}

/// The microphones and line inputs that can be recorded from.
pub fn list_inputs() -> Result<Vec<InputInfo>> {
    let _com = ComGuard::new()?;
    let en = enumerator()?;
    let default_id = unsafe { en.GetDefaultAudioEndpoint(eCapture, eConsole) }
        .ok()
        .and_then(|d| device_id(&d).ok());
    let coll = unsafe { en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)? };
    let n = unsafe { coll.GetCount()? };
    let mut out = Vec::new();
    for i in 0..n {
        let d = unsafe { coll.Item(i)? };
        let id = device_id(&d)?;
        let client: IAudioClient = unsafe { d.Activate(CLSCTX_ALL, None)? };
        let mix = unsafe { client.GetMixFormat()? };
        let format = unsafe { crate::parse_format(mix) };
        unsafe { CoTaskMemFree(Some(mix as *const _)) };
        out.push(InputInfo {
            is_default: default_id.as_deref() == Some(id.as_str()),
            name: device_name(&d),
            channels: format.channels,
            id,
        });
    }
    Ok(out)
}

/// Shown when a chosen output is not among the active render endpoints (unplugged, disabled, or
/// given a new ID by a driver change).
pub const DEVICE_UNAVAILABLE: &str =
    "The selected output device is not available. It may be unplugged or disabled, or its ID changed after a driver update.";
pub const DEVICE_AMBIGUOUS: &str =
    "More than one output device matches that name. Choose one from the list.";

/// Resolve a selector to a device: `None`/"default" is the default render endpoint; otherwise an
/// exact endpoint ID, then a unique case-insensitive name substring.
pub(crate) fn open_device(selector: Option<&str>) -> Result<IMMDevice> {
    open_device_flow(selector, eRender)
}

/// Like `open_device`, for render or capture endpoints.
pub(crate) fn open_device_flow(selector: Option<&str>, flow: EDataFlow) -> Result<IMMDevice> {
    let en = enumerator()?;
    match selector {
        None | Some("default") => Ok(unsafe { en.GetDefaultAudioEndpoint(flow, eConsole)? }),
        Some(sel) => {
            let coll = unsafe { en.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)? };
            let n = unsafe { coll.GetCount()? };
            let mut matches = Vec::new();
            for i in 0..n {
                let d = unsafe { coll.Item(i)? };
                if device_id(&d)? == sel {
                    return Ok(d);
                }
                if device_name(&d).to_lowercase().contains(&sel.to_lowercase()) {
                    matches.push(d);
                }
            }
            match matches.len() {
                1 => Ok(matches.remove(0)),
                // No endpoint ID or name in the message: it would be a raw GUID the user cannot act on.
                0 => Err(WasapiError(DEVICE_UNAVAILABLE.into())),
                _ => Err(WasapiError(DEVICE_AMBIGUOUS.into())),
            }
        }
    }
}

pub(crate) fn device_display_name(d: &IMMDevice) -> String {
    device_name(d)
}

/// Result of asking the audio engine whether it accepts an exact shared-mode format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Yes,
    /// Engine proposed a different closest format.
    ClosestMatch(FormatInfo),
    No,
}

#[derive(Clone, Debug)]
pub struct FormatProbe {
    pub layout: ChannelLayout,
    pub kind: SampleKind,
    pub sample_rate: u32,
    pub support: Support,
    /// Accepted directly by the hardware in exclusive mode.
    pub exclusive: bool,
}

/// Whether the endpoint takes a stereo stream at a sample rate.
#[derive(Clone, Copy, Debug)]
pub struct RateProbe {
    pub rate: u32,
    /// The Windows mixer takes it without converting.
    pub shared: bool,
    /// The most bits the hardware takes directly in exclusive mode, if any.
    pub exclusive_bits: Option<u16>,
}

/// The sample rates professional material comes in.
pub const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// Shared-mode engine period range from IAudioClient3, in frames at the mix rate.
#[derive(Clone, Copy, Debug)]
pub struct EnginePeriods {
    pub default: u32,
    pub fundamental: u32,
    pub min: u32,
    pub max: u32,
}

#[derive(Clone, Debug)]
pub struct ProbeReport {
    pub name: String,
    pub id: String,
    pub mix: FormatInfo,
    /// Device period in 100 ns units: (default, minimum).
    pub device_period_hns: (i64, i64),
    pub engine_periods: Option<EnginePeriods>,
    pub formats: Vec<FormatProbe>,
    pub rates: Vec<RateProbe>,
}

/// Ask the shared-mode engine whether it accepts exactly this format.
pub(crate) fn check_support(client: &IAudioClient, w: &WAVEFORMATEXTENSIBLE) -> Result<Support> {
    let mut closest: *mut WAVEFORMATEX = std::ptr::null_mut();
    let hr = unsafe {
        client.IsFormatSupported(
            AUDCLNT_SHAREMODE_SHARED,
            std::ptr::addr_of!(*w) as *const WAVEFORMATEX,
            Some(&mut closest),
        )
    };
    let support = if hr.0 == 0 {
        Support::Yes
    } else if hr.0 == 1 && !closest.is_null() {
        Support::ClosestMatch(unsafe { parse_format(closest) })
    } else if hr == AUDCLNT_E_UNSUPPORTED_FORMAT || hr.0 == 1 {
        Support::No
    } else {
        if !closest.is_null() {
            unsafe { CoTaskMemFree(Some(closest as *const _)) };
        }
        return Err(WasapiError(format!(
            "IsFormatSupported failed: 0x{:08X}",
            hr.0 as u32
        )));
    };
    if !closest.is_null() {
        unsafe { CoTaskMemFree(Some(closest as *const _)) };
    }
    Ok(support)
}

/// Ask the endpoint whether it accepts exactly this format in exclusive mode (bypassing the mixer).
pub(crate) fn check_exclusive(client: &IAudioClient, w: &WAVEFORMATEXTENSIBLE) -> bool {
    unsafe {
        client.IsFormatSupported(
            AUDCLNT_SHAREMODE_EXCLUSIVE,
            std::ptr::addr_of!(*w) as *const WAVEFORMATEX,
            None,
        )
    }
    .0 == 0
}

pub fn probe_device(selector: Option<&str>) -> Result<ProbeReport> {
    let _com = ComGuard::new()?;
    let dev = open_device(selector)?;
    let client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None)? };

    let mix_ptr = unsafe { client.GetMixFormat()? };
    let mix = unsafe { parse_format(mix_ptr) };

    let engine_periods = unsafe {
        client.cast::<IAudioClient3>().ok().and_then(|c3| {
            let (mut d, mut f, mut mn, mut mx) = (0u32, 0u32, 0u32, 0u32);
            c3.GetSharedModeEnginePeriod(mix_ptr, &mut d, &mut f, &mut mn, &mut mx)
                .ok()
                .map(|_| EnginePeriods {
                    default: d,
                    fundamental: f,
                    min: mn,
                    max: mx,
                })
        })
    };
    unsafe { CoTaskMemFree(Some(mix_ptr as *const _)) };

    let (mut def, mut min) = (0i64, 0i64);
    unsafe { client.GetDevicePeriod(Some(&mut def), Some(&mut min))? };

    let mut formats = Vec::new();
    for layout in [
        ChannelLayout::Stereo,
        ChannelLayout::Surround51,
        ChannelLayout::Surround71,
        ChannelLayout::Surround71Wide,
    ] {
        for kind in [
            SampleKind::Float32,
            SampleKind::Pcm32,
            SampleKind::Pcm24,
            SampleKind::Pcm16,
        ] {
            let Some(w) = make_format(mix.sample_rate, layout, kind) else {
                continue;
            };
            let support = check_support(&client, &w)?;
            let exclusive = check_exclusive(&client, &w);
            formats.push(FormatProbe {
                layout,
                kind,
                sample_rate: mix.sample_rate,
                support,
                exclusive,
            });
        }
    }

    let mut rates = Vec::new();
    for rate in RATES {
        let as_kind = |kind| make_format(rate, ChannelLayout::Stereo, kind);
        let shared = match as_kind(SampleKind::Float32) {
            Some(w) => matches!(check_support(&client, &w)?, Support::Yes),
            None => false,
        };
        let exclusive_bits = [
            (SampleKind::Pcm32, 32),
            (SampleKind::Float32, 32),
            (SampleKind::Pcm24, 24),
            (SampleKind::Pcm16, 16),
        ]
        .into_iter()
        .find(|(k, _)| as_kind(*k).is_some_and(|w| check_exclusive(&client, &w)))
        .map(|(_, bits)| bits);
        rates.push(RateProbe {
            rate,
            shared,
            exclusive_bits,
        });
    }

    Ok(ProbeReport {
        name: device_name(&dev),
        id: device_id(&dev)?,
        mix,
        device_period_hns: (def, min),
        engine_periods,
        formats,
        rates,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_endpoint_gives_a_plain_message_without_the_raw_id() {
        let _com = ComGuard::new().unwrap();
        let sel = "{0.0.0.00000000}.{00000000-dead-beef-0000-000000000000}";
        let err = match open_device(Some(sel)) {
            Ok(_) => panic!("a made-up endpoint must not resolve"),
            Err(e) => e.to_string(),
        };
        assert_eq!(err, DEVICE_UNAVAILABLE);
        assert!(
            !err.contains("0000") && !err.contains('{'),
            "no raw ID in the message: {err}"
        );
    }

    /// Hosted CI machines have no audio hardware, so there is nothing to resolve. On a real machine
    /// this must pass; set `VYOM_REQUIRE_AUDIO_DEVICE=1` to make a missing endpoint a failure.
    #[test]
    fn the_default_endpoint_resolves() {
        let _com = ComGuard::new().unwrap();
        let has_endpoint = list_devices().map(|d| !d.is_empty()).unwrap_or(false);
        if !has_endpoint {
            assert!(
                std::env::var("VYOM_REQUIRE_AUDIO_DEVICE").map_or(true, |v| v != "1"),
                "VYOM_REQUIRE_AUDIO_DEVICE=1 but this machine has no active render endpoint"
            );
            eprintln!("skipped: no active audio render endpoint on this machine");
            return;
        }
        assert!(open_device(None).is_ok() && open_device(Some("default")).is_ok());
    }
}
