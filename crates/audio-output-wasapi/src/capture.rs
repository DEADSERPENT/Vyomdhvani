//! Capture: render-endpoint loopback (what the Windows mixer sends to a device) or a real input
//! endpoint (line-in / microphone, for a physical loopback cable).
//!
//! A dedicated thread owns the COM objects and drains the capture client each time the device signals. Every packet is stamped
//! with its performance-counter time, so captured audio can be aligned with `IAudioClock` readings
//! from a render stream (latency and impulse-response measurements).
//!
//! [`open_capture`] keeps everything in memory, for measurements. [`open_capture_stream`] hands each packet to a
//! [`CaptureSink`] and keeps nothing, for recording: the thread neither locks nor allocates once it is running. For an input it
//! asks for exclusive use of the device with a long buffer: a driver that holds a core for 100 ms makes the shared Windows
//! engine lose that audio, while the device keeps filling a long buffer (RG-10). When refused it records in shared mode.

use crate::device::{check_exclusive, device_display_name, open_device_flow};
use crate::stream::{EventHandle, Mmcss};
use crate::{make_format, parse_format, ComGuard, FormatInfo, Result, SampleKind, WasapiError};
use audio_types::ChannelLayout;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows::Win32::Media::Audio::{
    eCapture, eRender, IAudioCaptureClient, IAudioClient, AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};
use windows::Win32::System::Threading::WaitForSingleObject;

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

/// One packet from the device, in float32.
pub struct CapturePacket<'a> {
    /// Interleaved samples, or None when the device marks the packet as silent.
    pub samples: Option<&'a [f32]>,
    pub frames: usize,
    /// The device lost input before this packet.
    pub discontinuity: bool,
    /// Frames lost in that break, from the device position. A recorder puts this much silence before the packet, so that
    /// what follows keeps its place.
    pub lost_frames: u64,
    /// Performance-counter time of the first frame, 100 ns units.
    pub qpc_100ns: u64,
    /// How long the capture thread had been asleep when it woke for this packet, 100 ns units. Only the last sleep: a stall of the
    /// whole machine makes it long too, so by itself it does not say who lost the audio.
    pub waited_100ns: u64,
}

/// Called on the capture thread for every packet: it must not block.
pub type CaptureSink = Box<dyn FnMut(CapturePacket<'_>) + Send + 'static>;

/// Makes the sink once the device format is known.
pub type SinkFactory =
    Box<dyn FnOnce(&FormatInfo) -> std::result::Result<CaptureSink, String> + Send + 'static>;

struct Shared {
    stop: AtomicBool,
    data: Mutex<CaptureData>,
    error: Mutex<Option<String>>,
}

pub struct CaptureHandle {
    pub format: FormatInfo,
    pub device_name: String,
    /// Length of the device buffer when the input is held exclusively, None in shared mode.
    pub exclusive_buffer_ms: Option<f64>,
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

/// Start capturing into memory. Uses the endpoint's mix format (float32 in practice).
pub fn open_capture(source: CaptureSource) -> Result<CaptureHandle> {
    let shared = new_shared();
    let store = shared.clone();
    start(
        source,
        false,
        shared,
        Box::new(move |format| {
            let channels = format.channels as usize;
            if let Ok(mut d) = store.data.lock() {
                d.sample_rate = format.sample_rate;
                d.channels = channels;
            }
            Ok(Box::new(move |packet: CapturePacket<'_>| {
                if let Ok(mut d) = store.data.lock() {
                    let start = d.samples.len() / channels;
                    d.packets.push((start, packet.qpc_100ns));
                    match packet.samples {
                        Some(x) => d.samples.extend_from_slice(x),
                        None => {
                            let new_len = d.samples.len() + packet.frames * channels;
                            d.samples.resize(new_len, 0.0);
                        }
                    }
                    if packet.discontinuity {
                        d.discontinuities += 1;
                    }
                }
            }) as CaptureSink)
        }),
    )
}

/// Start capturing into a sink. Nothing is kept: `snapshot` and `stop` of the handle return no audio. An input is held
/// exclusively when the device allows it (see the module notes); a loopback is always shared.
pub fn open_capture_stream(source: CaptureSource, sink: SinkFactory) -> Result<CaptureHandle> {
    let exclusive = matches!(source, CaptureSource::Input(_));
    start(source, exclusive, new_shared(), sink)
}

/// Holds off idle sleep while the capture thread lives: a sleeping computer records nothing. The screen is held on too,
/// because on Modern Standby machines the screen timing out is what starts standby. Closing the lid still sleeps.
struct StayAwake;
impl StayAwake {
    fn new() -> Self {
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
        }
        StayAwake
    }
}
impl Drop for StayAwake {
    fn drop(&mut self) {
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

fn new_shared() -> Arc<Shared> {
    Arc::new(Shared {
        stop: AtomicBool::new(false),
        data: Mutex::new(CaptureData::default()),
        error: Mutex::new(None),
    })
}

/// What the capture thread reports once the device is running.
type Opened = (FormatInfo, String, Option<f64>);

fn start(
    source: CaptureSource,
    exclusive: bool,
    shared: Arc<Shared>,
    sink: SinkFactory,
) -> Result<CaptureHandle> {
    let (tx, rx) = std::sync::mpsc::channel::<Result<Opened>>();
    let ts = shared.clone();
    let join = std::thread::Builder::new()
        .name("wasapi-capture".into())
        .spawn(move || {
            if let Err(e) = run(source, exclusive, sink, &ts, &tx) {
                if let Ok(mut s) = ts.error.lock() {
                    *s = Some(e.to_string());
                }
                let _ = tx.send(Err(e));
            }
        })
        .map_err(|e| WasapiError(format!("could not spawn capture thread: {e}")))?;
    match rx.recv() {
        Ok(Ok((format, device_name, exclusive_buffer_ms))) => Ok(CaptureHandle {
            format,
            device_name,
            exclusive_buffer_ms,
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

/// Buffers to ask for in exclusive mode, longest first, in milliseconds.
const EXCLUSIVE_BUFFERS_MS: [i64; 4] = [2000, 1000, 500, 200];

/// Take the input for this application alone, with the channels and rate it has in shared mode, so that a track's channel
/// numbers mean the same. None when the device or Windows' settings do not allow it.
fn open_exclusive(
    activate: &dyn Fn() -> Result<IAudioClient>,
    mix: &FormatInfo,
) -> Option<(IAudioClient, FormatInfo)> {
    let probe = activate().ok()?;
    for kind in [
        SampleKind::Pcm32,
        SampleKind::Pcm24,
        SampleKind::Float32,
        SampleKind::Pcm16,
    ] {
        // the layout only seeds the structure: channels and mask are the device's own
        let mut w: WAVEFORMATEXTENSIBLE =
            make_format(mix.sample_rate, ChannelLayout::Stereo, kind)?;
        w.Format.nChannels = mix.channels;
        w.Format.nBlockAlign = mix.channels * w.Format.wBitsPerSample / 8;
        w.Format.nAvgBytesPerSec = mix.sample_rate * w.Format.nBlockAlign as u32;
        // 32-bit containers are often accepted only when they say that 24 bits are used
        let valid: &[u16] = match kind {
            SampleKind::Pcm32 => &[32, 24],
            SampleKind::Pcm24 => &[24],
            SampleKind::Float32 => &[32],
            _ => &[16],
        };
        for &bits in valid {
            w.Samples.wValidBitsPerSample = bits;
            for mask in [mix.channel_mask, 0] {
                w.dwChannelMask = mask;
                if !check_exclusive(&probe, &w) {
                    continue;
                }
                let p = std::ptr::addr_of!(w) as *const WAVEFORMATEX;
                for ms in EXCLUSIVE_BUFFERS_MS {
                    // a client that refused once cannot be initialised again
                    let client = activate().ok()?;
                    let done = unsafe {
                        client.Initialize(
                            AUDCLNT_SHAREMODE_EXCLUSIVE,
                            Default::default(),
                            ms * 10_000,
                            0,
                            p,
                            None,
                        )
                    };
                    if done.is_ok() {
                        return Some((client, unsafe { parse_format(p) }));
                    }
                }
            }
        }
    }
    None
}

/// Packed little-endian 24-bit samples to float32.
fn pcm24_to_f32(bytes: &[u8], out: &mut [f32]) {
    for (o, b) in out.iter_mut().zip(bytes.chunks_exact(3)) {
        *o = (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0;
    }
}

fn run(
    source: CaptureSource,
    exclusive: bool,
    sink: SinkFactory,
    shared: &Shared,
    tx: &std::sync::mpsc::Sender<Result<Opened>>,
) -> Result<()> {
    let _com = ComGuard::new()?;
    let (selector, flow, flags) = match &source {
        CaptureSource::Loopback(s) => (s.as_deref(), eRender, AUDCLNT_STREAMFLAGS_LOOPBACK),
        CaptureSource::Input(s) => (s.as_deref(), eCapture, Default::default()),
    };
    let dev = open_device_flow(selector, flow)?;
    let name = device_display_name(&dev);
    let activate = || -> Result<IAudioClient> { Ok(unsafe { dev.Activate(CLSCTX_ALL, None)? }) };
    let shared_client = activate()?;
    let mix_ptr = unsafe { shared_client.GetMixFormat()? };
    let mix = unsafe { parse_format(mix_ptr) };
    let held = if exclusive {
        open_exclusive(&activate, &mix)
    } else {
        None
    };
    let is_exclusive = held.is_some();
    let event = EventHandle::new()?;
    let (client, format) = match held {
        Some(h) => {
            unsafe { CoTaskMemFree(Some(mix_ptr as *const _)) };
            h
        }
        None => {
            if !matches!(
                (mix.is_float, mix.bits),
                (true, 32) | (false, 16) | (false, 32)
            ) {
                unsafe { CoTaskMemFree(Some(mix_ptr as *const _)) };
                return Err(WasapiError(format!(
                    "capture format {mix} is not supported (need float32, 16-bit or 32-bit PCM)"
                )));
            }
            let init = unsafe {
                shared_client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    flags | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                    10_000_000,
                    0,
                    mix_ptr,
                    None,
                )
            };
            unsafe { CoTaskMemFree(Some(mix_ptr as *const _)) };
            init?;
            unsafe { shared_client.SetEventHandle(event.0)? };
            (shared_client, mix)
        }
    };
    let cap: IAudioCaptureClient = unsafe { client.GetService()? };
    let channels = format.channels as usize;
    // integer formats are converted here; sized for a whole device buffer so the loop never allocates
    let buffer_frames = unsafe { client.GetBufferSize()? } as usize;
    let mut scratch = if format.is_float {
        Vec::new()
    } else {
        vec![0.0f32; buffer_frames * channels]
    };
    let mut sink = sink(&format).map_err(WasapiError)?;
    let _mmcss = Mmcss::pro_audio();
    let _awake = StayAwake::new();
    let mut first = true;
    let mut expected_position = 0u64;
    unsafe { client.Start()? };
    let buffer_ms = is_exclusive.then(|| buffer_frames as f64 * 1e3 / format.sample_rate as f64);
    let _ = tx.send(Ok((format, name, buffer_ms)));

    while !shared.stop.load(Ordering::Acquire) {
        // The device wakes us, as in playback. The timeout covers a device that signals nothing, and paces exclusive mode,
        // where nothing signals and the long buffer is read every 10 ms.
        let asleep = qpc_now_100ns();
        unsafe { WaitForSingleObject(event.0, 10) };
        let waited = qpc_now_100ns().saturating_sub(asleep);
        loop {
            let n = unsafe { cap.GetNextPacketSize()? };
            if n == 0 {
                break;
            }
            let (mut p, mut frames, mut fl, mut qpc) = (std::ptr::null_mut(), 0u32, 0u32, 0u64);
            let mut position = 0u64;
            unsafe {
                cap.GetBuffer(
                    &mut p,
                    &mut frames,
                    &mut fl,
                    Some(&mut position),
                    Some(&mut qpc),
                )?
            };
            let total = frames as usize * channels;
            let silent = fl & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || p.is_null();
            let samples: Option<&[f32]> = if silent {
                None
            } else if format.is_float {
                Some(unsafe { std::slice::from_raw_parts(p as *const f32, total) })
            } else {
                let out = &mut scratch[..total];
                if format.bits == 16 {
                    let v = unsafe { std::slice::from_raw_parts(p as *const i16, total) };
                    out.iter_mut()
                        .zip(v)
                        .for_each(|(o, &v)| *o = v as f32 / 32768.0);
                } else if format.bits == 24 {
                    let v = unsafe { std::slice::from_raw_parts(p as *const u8, total * 3) };
                    pcm24_to_f32(v, out);
                } else {
                    let v = unsafe { std::slice::from_raw_parts(p as *const i32, total) };
                    out.iter_mut()
                        .zip(v)
                        .for_each(|(o, &v)| *o = v as f32 / 2147483648.0);
                }
                Some(out)
            };
            // the first packet of a stream is always flagged
            let discontinuity = fl & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0 && !first;
            let lost_frames = if discontinuity {
                // a position that jumps by more than a minute is not believable
                position
                    .saturating_sub(expected_position)
                    .min(60 * format.sample_rate as u64)
            } else {
                0
            };
            expected_position = position + frames as u64;
            sink(CapturePacket {
                samples,
                frames: frames as usize,
                discontinuity,
                lost_frames,
                qpc_100ns: qpc,
                waited_100ns: waited,
            });
            first = false;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_24_bit_samples_convert_with_their_sign() {
        let mut out = [9.0f32; 4];
        pcm24_to_f32(
            &[0, 0, 0, 0, 0, 0x40, 0, 0, 0x80, 0xFF, 0xFF, 0xFF],
            &mut out,
        );
        assert_eq!(out, [0.0, 0.5, -1.0, -1.0 / 8_388_608.0]);
    }
}
