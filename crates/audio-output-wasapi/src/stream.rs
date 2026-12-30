//! Callback-driven shared-mode render stream with exact format negotiation.
//!
//! A dedicated thread owns all COM objects, registers with MMCSS and services the endpoint
//! buffer from the event. The callback writes interleaved float32 straight into the endpoint
//! buffer and must obey the real-time rules (no allocation, locks or I/O).

use crate::device::{check_exclusive, check_support, device_display_name, open_device, Support};
use crate::{make_format, parse_format, ComGuard, FormatInfo, Result, SampleKind, WasapiError};
use audio_types::ChannelLayout;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AudioCategory_Other, AudioClientProperties, IAudioClient, IAudioClient2, IAudioClient3,
    IAudioClock, IAudioRenderClient, AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED,
    AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDCLNT_STREAMOPTIONS_RAW, WAVEFORMATEX,
};
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};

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
    /// Exclusive mode: the app owns the endpoint and bypasses the Windows mixer. Needs a format the
    /// hardware accepts directly (float32, then 32/24/16-bit integer are tried at the requested
    /// rate and layout); no engine conversion. Fails rather than falling back to shared.
    pub exclusive: bool,
    /// The shortest way out in shared mode, for hearing an input: without the effects the driver adds, which take time (where
    /// the driver can leave them out), and with one period waiting in place of a full buffer.
    pub raw: bool,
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
    pub exclusive: bool,
    /// Sample encoding written to the endpoint (always `Float32` in shared mode).
    pub endpoint_kind: SampleKind,
}

/// A reading of the endpoint's `IAudioClock`.
#[derive(Clone, Copy, Debug, Default)]
pub struct ClockReading {
    /// Frames the device has actually played since the stream started.
    pub played_frames: u64,
    /// Frames handed to the endpoint so far.
    pub written_frames: u64,
    /// Performance-counter time of the reading, 100 ns units.
    pub qpc_100ns: u64,
    /// Output latency: written minus played, converted to milliseconds.
    pub latency_ms: f64,
}

struct Shared {
    stop: AtomicBool,
    underruns: AtomicU32,
    device_lost: AtomicBool,
    frames_rendered: AtomicU64,
    clock_played: AtomicU64,
    clock_qpc: AtomicU64,
    clock_valid: AtomicBool,
    sample_rate: AtomicU32,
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
    /// Latest `IAudioClock` reading, refreshed once per engine period. `None` before the first one.
    pub fn clock(&self) -> Option<ClockReading> {
        if !self.shared.clock_valid.load(Ordering::Acquire) {
            return None;
        }
        let played = self.shared.clock_played.load(Ordering::Relaxed);
        let written =
            self.shared.frames_rendered.load(Ordering::Relaxed) + self.info.buffer_frames as u64;
        let rate = self.shared.sample_rate.load(Ordering::Relaxed).max(1) as f64;
        Some(ClockReading {
            played_frames: played,
            written_frames: written,
            qpc_100ns: self.shared.clock_qpc.load(Ordering::Relaxed),
            latency_ms: written.saturating_sub(played) as f64 * 1000.0 / rate,
        })
    }
    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().ok().and_then(|e| e.clone())
    }
    pub fn is_running(&self) -> bool {
        self.join
            .as_ref()
            .map(|j| !j.is_finished())
            .unwrap_or(false)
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

pub(crate) struct EventHandle(pub(crate) HANDLE);
impl EventHandle {
    /// An auto-reset event for the device to signal when it wants the thread.
    pub(crate) fn new() -> windows::core::Result<Self> {
        Ok(Self(unsafe {
            CreateEventW(None, false, false, PCWSTR::null())?
        }))
    }
}
impl Drop for EventHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub(crate) struct Mmcss(Option<HANDLE>);
impl Mmcss {
    /// Register the calling thread as a "Pro Audio" thread until this is dropped.
    pub(crate) fn pro_audio() -> Self {
        let mut idx = 0u32;
        Mmcss(unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut idx).ok() })
    }
}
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
        clock_played: AtomicU64::new(0),
        clock_qpc: AtomicU64::new(0),
        clock_valid: AtomicBool::new(false),
        sample_rate: AtomicU32::new(opts.sample_rate),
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
        Ok(Ok(info)) => Ok(StreamHandle {
            info,
            shared,
            join: Some(join),
        }),
        Ok(Err(e)) => {
            let _ = join.join();
            Err(e)
        }
        Err(_) => Err(WasapiError(
            "render thread exited during initialisation".into(),
        )),
    }
}

/// Ask for a stream without the driver's effects. Has to come before the client is initialised.
fn skip_effects(client: &IAudioClient) {
    if let Ok(c) = client.cast::<IAudioClient2>() {
        let p = AudioClientProperties {
            cbSize: std::mem::size_of::<AudioClientProperties>() as u32,
            eCategory: AudioCategory_Other,
            Options: AUDCLNT_STREAMOPTIONS_RAW,
            ..Default::default()
        };
        // refused where it is not supported, and the stream is an ordinary one
        let _ = unsafe { c.SetClientProperties(&p) };
    }
}

fn run(
    opts: StreamOptions,
    mut callback: RenderCallback,
    shared: &Shared,
    tx: &mpsc::Sender<Result<StreamInfo>>,
) -> Result<()> {
    let _com = ComGuard::new()?;
    let dev = open_device(opts.device.as_deref())?;
    let device_name = device_display_name(&dev);
    let mut client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None)? };

    let raw = opts.raw && !opts.exclusive;
    if raw {
        skip_effects(&client);
    }

    let mix_ptr = unsafe { client.GetMixFormat()? };
    let mix_format = unsafe { parse_format(mix_ptr) };
    unsafe { CoTaskMemFree(Some(mix_ptr as *const _)) };

    let kinds: &[SampleKind] = if opts.exclusive {
        &[
            SampleKind::Float32,
            SampleKind::Pcm32,
            SampleKind::Pcm24,
            SampleKind::Pcm16,
        ]
    } else {
        &[SampleKind::Float32]
    };
    let mut chosen = None;
    for &kind in kinds {
        let wfx = make_format(opts.sample_rate, opts.layout, kind)
            .ok_or_else(|| WasapiError("could not build stream format".into()))?;
        let ok = if opts.exclusive {
            check_exclusive(&client, &wfx)
        } else {
            true
        };
        if ok {
            chosen = Some((wfx, kind));
            break;
        }
    }
    let Some((wfx, endpoint_kind)) = chosen else {
        return Err(WasapiError(format!(
            "endpoint '{device_name}' does not accept {} Hz {} in exclusive mode (tried float32, 32/24/16-bit)",
            opts.sample_rate, opts.layout
        )));
    };
    let stream_format = unsafe { parse_format(std::ptr::addr_of!(wfx) as *const WAVEFORMATEX) };
    let fmt_ptr = std::ptr::addr_of!(wfx) as *const WAVEFORMATEX;

    let mut flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
    let mut engine_converts = false;
    if !opts.exclusive {
        match check_support(&client, &wfx)? {
            Support::Yes => {}
            other if opts.allow_engine_convert => {
                let _ = other;
                flags |=
                    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                engine_converts = true;
            }
            Support::ClosestMatch(m) => {
                return Err(WasapiError(format!(
                "endpoint '{device_name}' rejected {stream_format}; closest accepted format is {m}"
            )))
            }
            Support::No => {
                return Err(WasapiError(format!(
                    "endpoint '{device_name}' does not accept {stream_format}"
                )))
            }
        }
    }

    let (mut period, mut min_period) = (0i64, 0i64);
    unsafe { client.GetDevicePeriod(Some(&mut period), Some(&mut min_period))? };

    // Optional low-latency shared mode. Only when the driver reports a period range below its
    // default; otherwise (or if the request fails) use the standard path.
    let mut low_latency_active = false;
    let mut period_ms = period as f64 / 10_000.0;
    if opts.exclusive {
        // Event-driven exclusive streams need buffer duration == period, aligned to the hardware.
        // The default period is the safe choice; `low_latency` asks for the hardware minimum.
        let mut p = if opts.low_latency {
            min_period.max(1)
        } else {
            period.max(min_period).max(1)
        };
        let first = unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_EXCLUSIVE,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                p,
                p,
                fmt_ptr,
                None,
            )
        };
        if let Err(e) = first {
            if e.code() != AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED {
                return Err(WasapiError(format!(
                    "exclusive mode refused by '{device_name}': {e}"
                )));
            }
            let frames = unsafe { client.GetBufferSize()? };
            p = (10_000_000.0 * frames as f64 / opts.sample_rate as f64 + 0.5) as i64;
            client = unsafe { dev.Activate(CLSCTX_ALL, None)? };
            unsafe {
                client.Initialize(
                    AUDCLNT_SHAREMODE_EXCLUSIVE,
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                    p,
                    p,
                    fmt_ptr,
                    None,
                )
            }
            .map_err(|e| WasapiError(format!("exclusive mode refused by '{device_name}': {e}")))?;
        }
        period_ms = p as f64 / 10_000.0;
    } else if opts.low_latency && !engine_converts {
        if let Ok(c3) = client.cast::<IAudioClient3>() {
            let (mut default, mut fundamental, mut min, mut max) = (0u32, 0u32, 0u32, 0u32);
            let ok = unsafe {
                c3.GetSharedModeEnginePeriod(
                    fmt_ptr,
                    &mut default,
                    &mut fundamental,
                    &mut min,
                    &mut max,
                )
                .is_ok()
            };
            if ok && min > 0 && min < default {
                if unsafe {
                    c3.InitializeSharedAudioStream(
                        AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                        min,
                        fmt_ptr,
                        None,
                    )
                }
                .is_ok()
                {
                    low_latency_active = true;
                    period_ms = min as f64 * 1000.0 / opts.sample_rate as f64;
                } else {
                    // A failed Initialize leaves the client unusable: start over with a fresh one.
                    client = unsafe { dev.Activate(CLSCTX_ALL, None)? };
                    if raw {
                        skip_effects(&client);
                    }
                }
            }
        }
    }
    if !low_latency_active && !opts.exclusive {
        unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, period, 0, fmt_ptr, None)? };
    }

    let event = EventHandle::new()?;
    unsafe { client.SetEventHandle(event.0)? };
    let render: IAudioRenderClient = unsafe { client.GetService()? };
    let whole = unsafe { client.GetBufferSize()? };
    // how much is kept waiting in the endpoint buffer
    let buffer_frames = if raw {
        whole.min((period_ms * opts.sample_rate as f64 / 1000.0).ceil() as u32)
    } else {
        whole
    };
    let channels = opts.layout.channel_count();

    let _mmcss = Mmcss::pro_audio();

    let clock: Option<IAudioClock> = unsafe { client.GetService() }.ok();
    let clock_freq = clock
        .as_ref()
        .and_then(|c| unsafe { c.GetFrequency() }.ok())
        .unwrap_or(0);

    // Float scratch for integer endpoints (exclusive mode); allocated once, never in the loop.
    let mut scratch: Vec<f32> = if endpoint_kind == SampleKind::Float32 {
        Vec::new()
    } else {
        vec![0.0; buffer_frames as usize * channels]
    };
    // Integer endpoints are quantised the way the export is: the same full-scale convention, exact for samples already on the
    // grid, TPDF dither for the rest. The generator is a few integer operations, so it is safe on this thread.
    let mut dither = audio_encode::Dither::default();
    let mut write = |render: &IAudioRenderClient,
                     frames: u32,
                     cb: &mut RenderCallback,
                     scratch: &mut Vec<f32>|
     -> windows::core::Result<()> {
        if frames == 0 {
            return Ok(());
        }
        unsafe {
            let p = render.GetBuffer(frames)?;
            let n = frames as usize * channels;
            if endpoint_kind == SampleKind::Float32 {
                cb(std::slice::from_raw_parts_mut(p as *mut f32, n));
            } else {
                let tmp = &mut scratch[..n];
                cb(tmp);
                match endpoint_kind {
                    SampleKind::Pcm16 => {
                        let o = std::slice::from_raw_parts_mut(p as *mut i16, n);
                        for (d, s) in o.iter_mut().zip(tmp.iter()) {
                            *d = audio_encode::quantize(*s, 16, &mut dither) as i16;
                        }
                    }
                    SampleKind::Pcm32 => {
                        let o = std::slice::from_raw_parts_mut(p as *mut i32, n);
                        for (d, s) in o.iter_mut().zip(tmp.iter()) {
                            // 32-bit integer carries at most the 24 bits an f32 has: rounded, no dither needed
                            *d = (*s as f64 * 2_147_483_648.0)
                                .round()
                                .clamp(-2_147_483_648.0, 2_147_483_647.0)
                                as i32;
                        }
                    }
                    _ => {
                        let o = std::slice::from_raw_parts_mut(p, n * 3);
                        for (i, s) in tmp.iter().enumerate() {
                            let v = audio_encode::quantize(*s, 24, &mut dither);
                            o[i * 3] = v as u8;
                            o[i * 3 + 1] = (v >> 8) as u8;
                            o[i * 3 + 2] = (v >> 16) as u8;
                        }
                    }
                }
            }
            render.ReleaseBuffer(frames, 0)
        }
    };
    // Pre-roll the whole endpoint buffer with callback output before starting.
    write(&render, buffer_frames, &mut callback, &mut scratch)?;
    unsafe { client.Start()? };

    let _ = tx.send(Ok(StreamInfo {
        device_name,
        mix_format,
        stream_format,
        engine_converts,
        buffer_frames,
        low_latency_active,
        period_ms,
        exclusive: opts.exclusive,
        endpoint_kind,
    }));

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
            // Exclusive event mode refills the whole buffer each period; shared mode only the free part.
            let padding = if opts.exclusive {
                0
            } else {
                unsafe { client.GetCurrentPadding()? }
            };
            // with one period waiting, an empty buffer is how it looks when all is well
            if padding == 0 && !opts.exclusive && !raw {
                shared.underruns.fetch_add(1, Ordering::Relaxed);
            }
            let avail = buffer_frames.saturating_sub(padding);
            write(&render, avail, &mut callback, &mut scratch)?;
            shared
                .frames_rendered
                .fetch_add(avail as u64, Ordering::Relaxed);
            if let (Some(c), true) = (&clock, clock_freq > 0) {
                let (mut pos, mut qpc) = (0u64, 0u64);
                if unsafe { c.GetPosition(&mut pos, Some(&mut qpc)) }.is_ok() {
                    shared.clock_played.store(
                        (pos as u128 * opts.sample_rate as u128 / clock_freq as u128) as u64,
                        Ordering::Relaxed,
                    );
                    shared.clock_qpc.store(qpc, Ordering::Relaxed);
                    shared.clock_valid.store(true, Ordering::Release);
                }
            }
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
