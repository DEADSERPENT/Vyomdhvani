//! Capture: render-endpoint loopback (what the Windows mixer sends to a device) or a real input
//! endpoint (line-in / microphone, for a physical loopback cable).
//!
//! A dedicated thread owns the COM objects and polls the capture client. Every packet is stamped
//! with its performance-counter time, so captured audio can be aligned with `IAudioClock` readings
//! from a render stream (latency and impulse-response measurements).

use crate::device::{device_display_name, open_device_flow};
use crate::{parse_format, ComGuard, FormatInfo, Result, WasapiError};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows::Win32::Media::Audio::{
    eCapture, eRender, IAudioCaptureClient, IAudioClient, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
};
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureSource {
    /// Tap the mix sent to this render endpoint (`None` = default). Digital: no analog path.
    Loopback(Option<String>),
    /// A real capture endpoint (`None` = default input), e.g. fed by a cable from an output.
    Input(Option<String>),
}

/// Interleaved f32 audio plus per-packet timing.
#[derive(Clone, Debug, Default)]
pub struct CaptureData {
    pub sample_rate: u32,
    pub channels: usize,
    pub samples: Vec<f32>,
    /// `(frame index in samples, performance-counter time of that frame in 100 ns units)`.
    pub packets: Vec<(usize, u64)>,
    /// Packets the OS flagged as a data discontinuity (glitch).
    pub discontinuities: u32,
}

impl CaptureData {
    pub fn frames(&self) -> usize {
        self.samples.len().checked_div(self.channels).unwrap_or(0)
    }

    /// Performance-counter time (100 ns) of capture frame `frame`, from the packet that holds it.
    pub fn qpc_of_frame(&self, frame: usize) -> Option<u64> {
        let i = self
            .packets
            .partition_point(|p| p.0 <= frame)
            .checked_sub(1)?;
        let (start, qpc) = self.packets[i];
        Some(qpc + ((frame - start) as f64 * 1e7 / self.sample_rate as f64) as u64)
    }
}

struct Shared {
    stop: AtomicBool,
    data: Mutex<CaptureData>,
    error: Mutex<Option<String>>,
}

pub struct CaptureHandle {
    pub format: FormatInfo,
    pub device_name: String,
    shared: Arc<Shared>,
    join: Option<JoinHandle<()>>,
}

impl CaptureHandle {
    /// Copy of everything captured so far.
    pub fn snapshot(&self) -> CaptureData {
        self.shared
            .data
            .lock()
            .map(|d| d.clone())
            .unwrap_or_default()
    }
    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().ok().and_then(|e| e.clone())
    }
    pub fn stop(&mut self) -> CaptureData {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        self.snapshot()
    }
}

impl Drop for CaptureHandle {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

/// Start capturing. Uses the endpoint's mix format (float32 in practice).
pub fn open_capture(source: CaptureSource) -> Result<CaptureHandle> {
    let shared = Arc::new(Shared {
        stop: AtomicBool::new(false),
        data: Mutex::new(CaptureData::default()),
        error: Mutex::new(None),
    });
    let (tx, rx) = std::sync::mpsc::channel::<Result<(FormatInfo, String)>>();
    let ts = shared.clone();
    let join = std::thread::Builder::new()
        .name("wasapi-capture".into())
        .spawn(move || {
            if let Err(e) = run(source, &ts, &tx) {
                if let Ok(mut s) = ts.error.lock() {
                    *s = Some(e.to_string());
                }
                let _ = tx.send(Err(e));
            }
        })
        .map_err(|e| WasapiError(format!("could not spawn capture thread: {e}")))?;
    match rx.recv() {
        Ok(Ok((format, device_name))) => Ok(CaptureHandle {
            format,
            device_name,
            shared,
            join: Some(join),
        }),
        Ok(Err(e)) => {
            let _ = join.join();
            Err(e)
        }
        Err(_) => Err(WasapiError(
            "capture thread exited during initialisation".into(),
        )),
    }
}

fn run(
    source: CaptureSource,
    shared: &Shared,
    tx: &std::sync::mpsc::Sender<Result<(FormatInfo, String)>>,
) -> Result<()> {
    let _com = ComGuard::new()?;
    let (selector, flow, flags) = match &source {
        CaptureSource::Loopback(s) => (s.as_deref(), eRender, AUDCLNT_STREAMFLAGS_LOOPBACK),
        CaptureSource::Input(s) => (s.as_deref(), eCapture, Default::default()),
    };
    let dev = open_device_flow(selector, flow)?;
    let name = device_display_name(&dev);
    let client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None)? };
    let mix_ptr = unsafe { client.GetMixFormat()? };
    let format = unsafe { parse_format(mix_ptr) };
    if !matches!(
        (format.is_float, format.bits),
        (true, 32) | (false, 16) | (false, 32)
    ) {
        unsafe { CoTaskMemFree(Some(mix_ptr as *const _)) };
        return Err(WasapiError(format!(
            "capture format {format} is not supported (need float32, 16-bit or 32-bit PCM)"
        )));
    }
    let init = unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            flags,
            10_000_000,
            0,
            mix_ptr,
            None,
        )
    };
    unsafe { CoTaskMemFree(Some(mix_ptr as *const _)) };
    init?;
    let cap: IAudioCaptureClient = unsafe { client.GetService()? };
    let channels = format.channels as usize;
    if let Ok(mut d) = shared.data.lock() {
        d.sample_rate = format.sample_rate;
        d.channels = channels;
    }
    unsafe { client.Start()? };
    let _ = tx.send(Ok((format, name)));

    while !shared.stop.load(Ordering::Acquire) {
        std::thread::sleep(std::time::Duration::from_millis(4));
        loop {
            let n = unsafe { cap.GetNextPacketSize()? };
            if n == 0 {
                break;
            }
            let (mut p, mut frames, mut fl, mut qpc) = (std::ptr::null_mut(), 0u32, 0u32, 0u64);
            unsafe { cap.GetBuffer(&mut p, &mut frames, &mut fl, None, Some(&mut qpc))? };
            let total = frames as usize * channels;
            if let Ok(mut d) = shared.data.lock() {
                let start = d.samples.len() / channels;
                d.packets.push((start, qpc));
                if fl & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || p.is_null() {
                    let new_len = d.samples.len() + total;
                    d.samples.resize(new_len, 0.0);
                } else {
                    unsafe {
                        match (format.is_float, format.bits) {
                            (true, _) => d.samples.extend_from_slice(std::slice::from_raw_parts(
                                p as *const f32,
                                total,
                            )),
                            (false, 16) => d.samples.extend(
                                std::slice::from_raw_parts(p as *const i16, total)
                                    .iter()
                                    .map(|&v| v as f32 / 32768.0),
                            ),
                            _ => d.samples.extend(
                                std::slice::from_raw_parts(p as *const i32, total)
                                    .iter()
                                    .map(|&v| v as f32 / 2147483648.0),
                            ),
                        }
                    }
                }
                if fl & 1 != 0 && d.packets.len() > 1 {
                    d.discontinuities += 1;
                }
            }
            unsafe { cap.ReleaseBuffer(frames)? };
        }
    }
    unsafe {
        let _ = client.Stop();
    }
    Ok(())
}

/// Current performance-counter time in 100 ns units, the same timebase as `IAudioClock`/capture stamps.
pub fn qpc_now_100ns() -> u64 {
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    let (mut c, mut f) = (0i64, 0i64);
    unsafe {
        let _ = QueryPerformanceCounter(&mut c);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    if f <= 0 {
        0
    } else {
        (c as u128 * 10_000_000 / f as u128) as u64
    }
}
