//! Callback-driven shared-mode render stream with exact format negotiation.
//!
//! A dedicated thread owns all COM objects, registers with MMCSS and services the endpoint
//! buffer from the event. The callback writes interleaved float32 straight into the endpoint
//! buffer and must obey the real-time rules (no allocation, locks or I/O).

use crate::device::{check_support, device_display_name, open_device, Support};
use crate::{make_format, parse_format, ComGuard, FormatInfo, Result, SampleKind, WasapiError};
use audio_types::ChannelLayout;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    IAudioClient, IAudioClient3, IAudioRenderClient, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
};
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Threading::{AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject};

/// Fills `out` (interleaved float32, `frames * channels` samples) with the next audio.
pub type RenderCallback = Box<dyn FnMut(&mut [f32]) + Send + 'static>;

#[derive(Clone, Debug)]
pub struct StreamOptions {
    pub device: Option<String>,
    pub layout: ChannelLayout,
    pub sample_rate: u32,
    /// If the exact format is rejected, let the Windows engine convert instead of failing.
    pub allow_engine_convert: bool,
    /// Ask the driver for its smallest shared-mode engine period (`IAudioClient3`). Falls back to the
    /// standard period when the driver offers no smaller one.
    pub low_latency: bool,
}

#[derive(Clone, Debug)]
pub struct StreamInfo {
    pub device_name: String,
    pub mix_format: FormatInfo,
    /// The format actually submitted to the endpoint.
    pub stream_format: FormatInfo,
    pub engine_converts: bool,
    pub buffer_frames: u32,
    /// True when a driver-supported minimum period below the default is in use.
    pub low_latency_active: bool,
    /// Engine period actually in use, milliseconds.
    pub period_ms: f64,
}

struct Shared {
    stop: AtomicBool,
    underruns: AtomicU32,
    device_lost: AtomicBool,
    frames_rendered: AtomicU64,
    error: Mutex<Option<String>>,
}

pub struct StreamHandle {
    pub info: StreamInfo,
    shared: Arc<Shared>,
    join: Option<JoinHandle<()>>,
}

impl StreamHandle {
    pub fn underruns(&self) -> u32 {
        self.shared.underruns.load(Ordering::Relaxed)
    }
    /// True once the endpoint was removed or invalidated; the stream has already stopped.
    pub fn device_lost(&self) -> bool {
        self.shared.device_lost.load(Ordering::Relaxed)
    }
    pub fn frames_rendered(&self) -> u64 {
        self.shared.frames_rendered.load(Ordering::Relaxed)
    }
    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().ok().and_then(|e| e.clone())
    }
    pub fn is_running(&self) -> bool {
        self.join.as_ref().map(|j| !j.is_finished()).unwrap_or(false)
    }
    pub fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for StreamHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

struct EventHandle(HANDLE);
impl Drop for EventHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct Mmcss(Option<HANDLE>);
impl Drop for Mmcss {
    fn drop(&mut self) {
        if let Some(h) = self.0 {
            unsafe {
                let _ = AvRevertMmThreadCharacteristics(h);
            }
        }
    }
}

pub fn open_stream(opts: StreamOptions, callback: RenderCallback) -> Result<StreamHandle> {
    let shared = Arc::new(Shared {
        stop: AtomicBool::new(false),
        underruns: AtomicU32::new(0),
        device_lost: AtomicBool::new(false),
        frames_rendered: AtomicU64::new(0),
        error: Mutex::new(None),
    });
    let (tx, rx) = mpsc::channel::<Result<StreamInfo>>();
    let thread_shared = shared.clone();
    let join = std::thread::Builder::new()
        .name("wasapi-render".into())
        .spawn(move || {
            if let Err(e) = run(opts, callback, &thread_shared, &tx) {
                if let Ok(mut slot) = thread_shared.error.lock() {
                    *slot = Some(e.to_string());
                }
                // If init had not reported yet this is the init error; otherwise the receiver is gone.
                let _ = tx.send(Err(e));
            }
        })
        .map_err(|e| WasapiError(format!("could not spawn render thread: {e}")))?;
    match rx.recv() {
        Ok(Ok(info)) => Ok(StreamHandle { info, shared, join: Some(join) }),
        Ok(Err(e)) => {
            let _ = join.join();
            Err(e)
        }
        Err(_) => Err(WasapiError("render thread exited during initialisation".into())),
    }
}

fn run(opts: StreamOptions, mut callback: RenderCallback, shared: &Shared, tx: &mpsc::Sender<Result<StreamInfo>>) -> Result<()> {
    let _com = ComGuard::new()?;
    let dev = open_device(opts.device.as_deref())?;
    let device_name = device_display_name(&dev);
    let mut client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None)? };

    let mix_ptr = unsafe { client.GetMixFormat()? };
    let mix_format = unsafe { parse_format(mix_ptr) };
    unsafe { CoTaskMemFree(Some(mix_ptr as *const _)) };

    let wfx = make_format(opts.sample_rate, opts.layout, SampleKind::Float32).ok_or_else(|| WasapiError("could not build stream format".into()))?;
    let stream_format = unsafe { parse_format(std::ptr::addr_of!(wfx) as *const WAVEFORMATEX) };

    let mut flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
    let mut engine_converts = false;
    match check_support(&client, &wfx)? {
        Support::Yes => {}
        other if opts.allow_engine_convert => {
            let _ = other;
            flags |= AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            engine_converts = true;
        }
        Support::ClosestMatch(m) => {
            return Err(WasapiError(format!("endpoint '{device_name}' rejected {stream_format}; closest accepted format is {m}")))
        }
        Support::No => return Err(WasapiError(format!("endpoint '{device_name}' does not accept {stream_format}"))),
    }

    let mut period = 0i64;
    unsafe { client.GetDevicePeriod(Some(&mut period), None)? };
    let fmt_ptr = std::ptr::addr_of!(wfx) as *const WAVEFORMATEX;

    // Optional low-latency shared mode. Only when the driver reports a period range below its
    // default; otherwise (or if the request fails) use the standard path.
    let mut low_latency_active = false;
    let mut period_ms = period as f64 / 10_000.0;
    if opts.low_latency && !engine_converts {
        if let Ok(c3) = client.cast::<IAudioClient3>() {
            let (mut default, mut fundamental, mut min, mut max) = (0u32, 0u32, 0u32, 0u32);
            let ok = unsafe { c3.GetSharedModeEnginePeriod(fmt_ptr, &mut default, &mut fundamental, &mut min, &mut max).is_ok() };
            if ok && min > 0 && min < default {
                if unsafe { c3.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, min, fmt_ptr, None) }.is_ok() {
                    low_latency_active = true;
                    period_ms = min as f64 * 1000.0 / opts.sample_rate as f64;
                } else {
                    // A failed Initialize leaves the client unusable: start over with a fresh one.
                    client = unsafe { dev.Activate(CLSCTX_ALL, None)? };
                }
            }
        }
    }
    if !low_latency_active {
        unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, period, 0, fmt_ptr, None)? };
    }

    let event = EventHandle(unsafe { CreateEventW(None, false, false, PCWSTR::null())? });
    unsafe { client.SetEventHandle(event.0)? };
    let render: IAudioRenderClient = unsafe { client.GetService()? };
    let buffer_frames = unsafe { client.GetBufferSize()? };
    let channels = opts.layout.channel_count();

    let _mmcss = {
        let mut idx = 0u32;
        Mmcss(unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut idx).ok() })
    };

    // Pre-roll the whole endpoint buffer with callback output before starting.
    let write = |render: &IAudioRenderClient, frames: u32, cb: &mut RenderCallback| -> windows::core::Result<()> {
        if frames == 0 {
            return Ok(());
        }
        unsafe {
            let p = render.GetBuffer(frames)? as *mut f32;
            cb(std::slice::from_raw_parts_mut(p, frames as usize * channels));
            render.ReleaseBuffer(frames, 0)
        }
    };
    write(&render, buffer_frames, &mut callback)?;
    unsafe { client.Start()? };

    let _ = tx.send(Ok(StreamInfo { device_name, mix_format, stream_format, engine_converts, buffer_frames, low_latency_active, period_ms }));

    let mut timeouts = 0;
    let result: windows::core::Result<()> = (|| {
        while !shared.stop.load(Ordering::Acquire) {
            if unsafe { WaitForSingleObject(event.0, 200) } != WAIT_OBJECT_0 {
                timeouts += 1;
                if timeouts >= 25 {
                    return Err(windows::core::Error::from(AUDCLNT_E_DEVICE_INVALIDATED));
                }
                continue;
            }
            timeouts = 0;
            let padding = unsafe { client.GetCurrentPadding()? };
            if padding == 0 {
                shared.underruns.fetch_add(1, Ordering::Relaxed);
            }
            let avail = buffer_frames - padding;
            write(&render, avail, &mut callback)?;
            shared.frames_rendered.fetch_add(avail as u64, Ordering::Relaxed);
        }
        Ok(())
    })();

    unsafe {
        let _ = client.Stop();
    }
    if let Err(e) = result {
        if e.code() == AUDCLNT_E_DEVICE_INVALIDATED {
            shared.device_lost.store(true, Ordering::Release);
        }
        return Err(e.into());
    }
    Ok(())
}
