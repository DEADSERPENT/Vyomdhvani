//! Safe HRTF rendering on Steam Audio 4.8.1 (blueprint 7.3).
//!
//! * `BinauralOrbit`: the 8D orbit with a real HRTF (full 360 degrees, optional elevation).
//! * `VirtualSurround`: virtual 5.1/7.1 headphones. Every speaker feed is its own HRTF point
//!   source at its own azimuth, rendered separately and summed (not a rotation of the whole mix).
//!
//! The SDK is loaded at runtime. If `phonon.dll` is missing or fails to initialise, `availability()`
//! says why and constructors return an error; callers fall back to stereo. Both renderers work in
//! fixed 128-frame blocks internally and rebuffer arbitrary caller block sizes, adding exactly
//! `LATENCY_FRAMES` of delay. Nothing allocates in `process`.

#![cfg(windows)]

mod ffi;

use ffi::{AudioBuffer, Handle, Vec3};
use std::f64::consts::PI;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Internal Steam Audio block size, and therefore the latency added by both renderers.
pub const FRAME: usize = 128;
pub const LATENCY_FRAMES: usize = FRAME;
pub const SDK_VERSION: &str = "4.8.1";

// ---------------------------------------------------------------- discovery

fn candidate_paths() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(p) = std::env::var_os("VYOM_PHONON_DLL") {
        v.push(PathBuf::from(p));
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let mut bases: Vec<PathBuf> = Vec::new();
    if let Some(d) = exe_dir {
        v.push(d.join("phonon.dll"));
        bases.push(d);
    }
    // Development layout: walk up looking for vendor/steam-audio.
    for base in bases {
        for dir in base.ancestors().take(8) {
            v.push(
                dir.join("vendor")
                    .join("steam-audio")
                    .join("lib")
                    .join("windows-x64")
                    .join("phonon.dll"),
            );
        }
    }
    v
}

static API: OnceLock<Result<(Arc<ffi::Api>, PathBuf), String>> = OnceLock::new();

fn api() -> Result<&'static Arc<ffi::Api>, String> {
    API.get_or_init(|| {
        let tried = candidate_paths();
        let mut last = None;
        for p in &tried {
            if p.is_file() {
                match ffi::Api::load(p) {
                    Ok(a) => return Ok((Arc::new(a), p.clone())),
                    Err(e) => last = Some(e),
                }
            }
        }
        Err(last.unwrap_or_else(|| "phonon.dll (Steam Audio 4.8.1) was not found next to the app or in vendor/steam-audio".into()))
    })
    .as_ref()
    .map(|(a, _)| a)
    .map_err(Clone::clone)
}

#[derive(Clone, Debug)]
pub struct Availability {
    pub available: bool,
    pub version: &'static str,
    pub path: Option<String>,
    pub error: Option<String>,
}

pub fn availability() -> Availability {
    match api() {
        Ok(_) => Availability {
            available: true,
            version: SDK_VERSION,
            path: API
                .get()
                .and_then(|r| r.as_ref().ok())
                .map(|(_, p)| p.display().to_string()),
            error: None,
        },
        Err(e) => Availability {
            available: false,
            version: SDK_VERSION,
            path: None,
            error: Some(e),
        },
    }
}

// ---------------------------------------------------------------- HRTF selection

/// A SOFA HRTF chosen by the user. Validated by `audio-sofa` before Steam Audio ever sees it.
struct SofaSelection {
    bytes: Vec<u8>,
    info: audio_sofa::SofaInfo,
}

static SELECTED: Mutex<Option<Arc<SofaSelection>>> = Mutex::new(None);

fn selected() -> Option<Arc<SofaSelection>> {
    SELECTED.lock().ok().and_then(|g| g.clone())
}

/// Summary of the HRTF that new renderers will use.
#[derive(Clone, Debug, PartialEq)]
pub struct HrtfChoice {
    /// `None` is the built-in Steam Audio default HRTF.
    pub sofa: Option<audio_sofa::SofaInfo>,
}

pub fn current_hrtf() -> HrtfChoice {
    HrtfChoice {
        sofa: selected().map(|s| s.info.clone()),
    }
}

/// Validate a SOFA file and make it the HRTF for renderers created from now on. The file is also
/// loaded into a throw-away Steam Audio HRTF, so a file the SDK rejects is refused here and the
/// previous selection stays in force. Existing renderers keep the HRTF they were built with.
pub fn select_sofa(bytes: Vec<u8>) -> Result<audio_sofa::SofaInfo, String> {
    let info = audio_sofa::inspect_bytes(&bytes).map_err(|e| e.to_string())?;
    let api = api()?.clone();
    unsafe {
        let mut ctx = api.context_create()?;
        let probe = api.hrtf_create(ctx, 48_000, FRAME as i32, Some(&bytes));
        match probe {
            Ok(mut h) => api.hrtf_release(&mut h),
            Err(e) => {
                api.context_release(&mut ctx);
                return Err(format!("Steam Audio could not load this SOFA file: {e}"));
            }
        }
        api.context_release(&mut ctx);
    }
    *SELECTED
        .lock()
        .map_err(|_| "HRTF selection lock poisoned".to_string())? = Some(Arc::new(SofaSelection {
        bytes,
        info: info.clone(),
    }));
    Ok(info)
}

pub fn select_default_hrtf() {
    if let Ok(mut g) = SELECTED.lock() {
        *g = None;
    }
}

// ---------------------------------------------------------------- session

/// A Steam Audio context plus the default HRTF for one sample rate.
struct Session {
    api: Arc<ffi::Api>,
    ctx: Handle,
    hrtf: Handle,
}

unsafe impl Send for Session {}
unsafe impl Sync for Session {}

impl Session {
    fn new(rate: u32) -> Result<Arc<Self>, String> {
        let api = api()?.clone();
        unsafe {
            let mut ctx = api.context_create()?;
            let sofa = selected();
            match api.hrtf_create(
                ctx,
                rate as i32,
                FRAME as i32,
                sofa.as_ref().map(|s| s.bytes.as_slice()),
            ) {
                Ok(hrtf) => Ok(Arc::new(Self { api, ctx, hrtf })),
                Err(e) => {
                    api.context_release(&mut ctx);
                    Err(e)
                }
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            self.api.hrtf_release(&mut self.hrtf);
            self.api.context_release(&mut self.ctx);
        }
    }
}

/// Planar float buffers with stable channel pointers, as Steam Audio expects.
struct Planar {
    data: Vec<Vec<f32>>,
    ptrs: Vec<*mut f32>,
}

impl Planar {
    fn new(channels: usize) -> Self {
        let mut data: Vec<Vec<f32>> = (0..channels).map(|_| vec![0.0; FRAME]).collect();
        let ptrs = data.iter_mut().map(|c| c.as_mut_ptr()).collect();
        Self { data, ptrs }
    }
    fn ipl(&mut self) -> AudioBuffer {
        AudioBuffer {
            num_channels: self.data.len() as i32,
            num_samples: FRAME as i32,
            data: self.ptrs.as_mut_ptr(),
        }
    }
}

unsafe impl Send for Planar {}

// ---------------------------------------------------------------- binaural orbit

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BinauralOrbitParams {
    /// Seconds per revolution (6-60).
    pub period_secs: f32,
    /// Wet/dry blend, 0..1. 0 returns the (latency-aligned) original.
    pub mix: f32,
    /// Source elevation in degrees (-60..60).
    pub elevation_deg: f32,
}

impl Default for BinauralOrbitParams {
    fn default() -> Self {
        Self {
            period_secs: 20.0,
            mix: 0.6,
            elevation_deg: 0.0,
        }
    }
}

impl BinauralOrbitParams {
    fn clamped(self) -> Self {
        Self {
            period_secs: self.period_secs.clamp(6.0, 60.0),
            mix: self.mix.clamp(0.0, 1.0),
            elevation_deg: self.elevation_deg.clamp(-60.0, 60.0),
        }
    }
}

/// Steam Audio listener space: x right, y up, -z ahead. Azimuth is clockwise from the front.
fn direction(azimuth: f64, elevation_deg: f64) -> Vec3 {
    let el = elevation_deg.to_radians();
    Vec3 {
        x: (azimuth.sin() * el.cos()) as f32,
        y: el.sin() as f32,
        z: (-azimuth.cos() * el.cos()) as f32,
    }
}

/// HRTF 8D orbit: the mid signal circles the listener at full 360 degrees; the side signal stays
/// where it was. Stereo in, stereo out, in place.
pub struct BinauralOrbit {
    fx: Handle,
    session: Arc<Session>,
    sample_rate: f64,
    target: BinauralOrbitParams,
    cur_period: f64,
    cur_mix: f64,
    cur_elev: f64,
    phase: f64,
    mono_in: Planar,
    out: Planar,
    fill: usize,
    pos: usize,
    cur_dry: Vec<f32>,  // FRAME * 2, block being collected
    play_dry: Vec<f32>, // block being played (delayed by one frame block)
    play_wet: Vec<f32>, // binaural output for play_dry's mid signal
    next_wet: Vec<f32>,
    mix_smooth: f64,
}

unsafe impl Send for BinauralOrbit {}

impl BinauralOrbit {
    pub fn new(sample_rate: u32, params: BinauralOrbitParams) -> Result<Self, String> {
        let session = Session::new(sample_rate)?;
        let fx = unsafe {
            session.api.binaural_create(
                session.ctx,
                session.hrtf,
                sample_rate as i32,
                FRAME as i32,
            )?
        };
        let p = params.clamped();
        Ok(Self {
            fx,
            session,
            sample_rate: sample_rate as f64,
            target: p,
            cur_period: p.period_secs as f64,
            cur_mix: p.mix as f64,
            cur_elev: p.elevation_deg as f64,
            phase: 0.0,
            mono_in: Planar::new(1),
            out: Planar::new(2),
            fill: 0,
            pos: 0,
            cur_dry: vec![0.0; FRAME * 2],
            play_dry: vec![0.0; FRAME * 2],
            play_wet: vec![0.0; FRAME * 2],
            next_wet: vec![0.0; FRAME * 2],
            mix_smooth: 1.0 - (-1.0 / (0.05 * sample_rate as f64)).exp(),
        })
    }

    pub fn latency_frames(&self) -> usize {
        LATENCY_FRAMES
    }

    /// Orbit phase of the most recently rendered block, radians (0 = front, clockwise).
    pub fn phase(&self) -> f64 {
        self.phase
    }

    pub fn set_params(&mut self, p: BinauralOrbitParams) {
        self.target = p.clamped();
    }

    pub fn reset(&mut self) {
        unsafe { self.session.api.binaural_reset(self.fx) };
        self.phase = 0.0;
        self.fill = 0;
        self.pos = 0;
        for b in [
            &mut self.cur_dry,
            &mut self.play_dry,
            &mut self.play_wet,
            &mut self.next_wet,
        ] {
            b.fill(0.0);
        }
    }

    fn render_block(&mut self) {
        // Smooth parameters once per block.
        let k = 1.0 - (1.0 - self.mix_smooth).powi(FRAME as i32);
        self.cur_period += (self.target.period_secs as f64 - self.cur_period) * k;
        self.cur_elev += (self.target.elevation_deg as f64 - self.cur_elev) * k;
        let dir = direction(self.phase, self.cur_elev);
        let (mut inp, mut out) = (self.mono_in.ipl(), self.out.ipl());
        unsafe {
            self.session
                .api
                .binaural_apply(self.fx, self.session.hrtf, dir, &mut inp, &mut out)
        };
        for i in 0..FRAME {
            self.next_wet[i * 2] = self.out.data[0][i];
            self.next_wet[i * 2 + 1] = self.out.data[1][i];
        }
        self.phase = (self.phase + 2.0 * PI * FRAME as f64 / (self.cur_period * self.sample_rate))
            % (2.0 * PI);
    }

    /// Process interleaved stereo in place. Output lags input by `LATENCY_FRAMES`.
    pub fn process(&mut self, io: &mut [f32]) {
        for frame in io.as_chunks_mut::<2>().0 {
            // 1. emit from the block that finished one block ago
            self.cur_mix += (self.target.mix as f64 - self.cur_mix) * self.mix_smooth;
            let (dl, dr) = (self.play_dry[self.pos * 2], self.play_dry[self.pos * 2 + 1]);
            let side = 0.5 * (dl - dr);
            let (wl, wr) = (
                self.play_wet[self.pos * 2] + side,
                self.play_wet[self.pos * 2 + 1] - side,
            );
            let m = self.cur_mix as f32;
            let (l, r) = (frame[0], frame[1]);
            frame[0] = dl + (wl - dl) * m;
            frame[1] = dr + (wr - dr) * m;
            self.pos += 1;

            // 2. collect the incoming frame
            self.mono_in.data[0][self.fill] = 0.5 * (l + r);
            self.cur_dry[self.fill * 2] = l;
            self.cur_dry[self.fill * 2 + 1] = r;
            self.fill += 1;
            if self.fill == FRAME {
                self.render_block();
                std::mem::swap(&mut self.play_dry, &mut self.cur_dry);
                std::mem::swap(&mut self.play_wet, &mut self.next_wet);
                self.fill = 0;
                self.pos = 0;
            }
        }
    }
}

impl Drop for BinauralOrbit {
    fn drop(&mut self) {
        unsafe { self.session.api.binaural_release(&mut self.fx) };
    }
}

// ---------------------------------------------------------------- virtual speakers

/// One virtual loudspeaker in the listening room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualSpeaker {
    /// Clockwise from straight ahead, degrees.
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    /// Linear gain applied to this feed.
    pub gain: f32,
    /// `false` for the LFE channel: it has no direction, so it is fed equally to both ears.
    pub spatialize: bool,
}

const LFE_TO_EARS: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// ITU-R BS.775-style placement for the standard layouts (channel order FL FR FC LFE BL BR [SL SR]).
pub fn standard_speakers(channels: usize) -> Option<Vec<VirtualSpeaker>> {
    let s = |az: f32| VirtualSpeaker {
        azimuth_deg: az,
        elevation_deg: 0.0,
        gain: 1.0,
        spatialize: true,
    };
    let lfe = VirtualSpeaker {
        azimuth_deg: 0.0,
        elevation_deg: 0.0,
        gain: 1.0,
        spatialize: false,
    };
    match channels {
        6 => Some(vec![s(-30.0), s(30.0), s(0.0), lfe, s(-110.0), s(110.0)]),
        8 => Some(vec![
            s(-30.0),
            s(30.0),
            s(0.0),
            lfe,
            s(-150.0),
            s(150.0),
            s(-90.0),
            s(90.0),
        ]),
        12 => {
            let mut v = standard_speakers(8)?;
            v.extend([-45.0, 45.0, -135.0, 135.0].map(|az| VirtualSpeaker {
                elevation_deg: 45.0,
                ..s(az)
            }));
            Some(v)
        }
        _ => None,
    }
}

/// Virtual 5.1/7.1 headphones, built the way a multichannel mix is meant to be monitored: each
/// speaker feed is its own point source at its own azimuth, rendered through the HRTF by its own
/// binaural effect, and the per-speaker binaural pairs are summed with headroom management.
/// (This is not a rotation of the whole programme, and not a fixed matrix fold-down.)
pub struct VirtualSurround {
    session: Arc<Session>,
    speakers: Vec<VirtualSpeaker>,
    fx: Vec<Handle>, // one per speaker; null for non-spatialised (LFE) feeds
    channels: usize,
    /// Summing gain: 1/sqrt(number of spatialised feeds), so uncorrelated feeds keep their level.
    headroom: f32,
    target_yaw: f32,
    cur_yaw: f32,
    chan_in: Vec<Vec<f32>>, // channels x FRAME
    mono_in: Planar,
    out: Planar,
    mix: Vec<f32>, // 2 x FRAME planar accumulation
    fill: usize,
    pos: usize,
    play: Vec<f32>, // FRAME * 2 interleaved stereo
    next: Vec<f32>,
}

unsafe impl Send for VirtualSurround {}

impl VirtualSurround {
    /// Standard placement for 6 (5.1) or 8 (7.1) channels.
    pub fn new(sample_rate: u32, channels: usize) -> Result<Self, String> {
        let speakers = standard_speakers(channels)
            .ok_or_else(|| format!("virtual surround supports 6 or 8 channels, got {channels}"))?;
        Self::with_speakers(sample_rate, speakers)
    }

    /// Custom speaker placement (any count up to 16).
    pub fn with_speakers(sample_rate: u32, speakers: Vec<VirtualSpeaker>) -> Result<Self, String> {
        if speakers.is_empty() || speakers.len() > 16 {
            return Err("virtual surround needs between 1 and 16 speakers".into());
        }
        let session = Session::new(sample_rate)?;
        let mut fx = Vec::with_capacity(speakers.len());
        for sp in &speakers {
            if sp.spatialize {
                fx.push(unsafe {
                    session.api.binaural_create(
                        session.ctx,
                        session.hrtf,
                        sample_rate as i32,
                        FRAME as i32,
                    )?
                });
            } else {
                fx.push(std::ptr::null_mut());
            }
        }
        let n_spatial = speakers.iter().filter(|s| s.spatialize).count().max(1);
        let channels = speakers.len();
        Ok(Self {
            session,
            speakers,
            fx,
            channels,
            headroom: 1.0 / (n_spatial as f32).sqrt(),
            target_yaw: 0.0,
            cur_yaw: 0.0,
            chan_in: (0..channels).map(|_| vec![0.0; FRAME]).collect(),
            mono_in: Planar::new(1),
            out: Planar::new(2),
            mix: vec![0.0; FRAME * 2],
            fill: 0,
            pos: 0,
            play: vec![0.0; FRAME * 2],
            next: vec![0.0; FRAME * 2],
        })
    }

    pub fn latency_frames(&self) -> usize {
        LATENCY_FRAMES
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn speakers(&self) -> &[VirtualSpeaker] {
        &self.speakers
    }

    /// Move the speakers: `(azimuth_deg, elevation_deg, linear gain)` per speaker, in order. Takes effect at the next
    /// rendered block. Whether a speaker is spatialised cannot change, and a wrong count is ignored.
    pub fn set_directions(&mut self, dirs: &[(f32, f32, f32)]) {
        if dirs.len() != self.speakers.len() {
            return;
        }
        for (sp, (az, el, g)) in self.speakers.iter_mut().zip(dirs) {
            if az.is_finite() && el.is_finite() && g.is_finite() {
                sp.azimuth_deg = *az;
                sp.elevation_deg = el.clamp(-90.0, 90.0);
                sp.gain = *g;
            }
        }
    }

    /// Rotate the whole virtual room clockwise (degrees). Smoothed per block; this is the hook for
    /// head tracking.
    pub fn set_yaw_deg(&mut self, yaw: f32) {
        self.target_yaw = yaw.clamp(-360.0, 360.0);
    }

    pub fn reset(&mut self) {
        for &h in &self.fx {
            if !h.is_null() {
                unsafe { self.session.api.binaural_reset(h) };
            }
        }
        self.fill = 0;
        self.pos = 0;
        self.play.fill(0.0);
        self.next.fill(0.0);
    }

    fn render_block(&mut self) {
        self.cur_yaw = glide_yaw(self.cur_yaw, self.target_yaw, 0.25);
        self.mix.fill(0.0);
        for (i, sp) in self.speakers.iter().enumerate() {
            let gain = sp.gain * self.headroom;
            if sp.spatialize {
                self.mono_in.data[0].copy_from_slice(&self.chan_in[i]);
                let az = (sp.azimuth_deg + self.cur_yaw) as f64;
                let dir = direction(az.to_radians(), sp.elevation_deg as f64);
                let (mut inp, mut out) = (self.mono_in.ipl(), self.out.ipl());
                unsafe {
                    self.session.api.binaural_apply(
                        self.fx[i],
                        self.session.hrtf,
                        dir,
                        &mut inp,
                        &mut out,
                    )
                };
                for k in 0..FRAME {
                    self.mix[k] += self.out.data[0][k] * gain;
                    self.mix[FRAME + k] += self.out.data[1][k] * gain;
                }
            } else {
                // LFE: no direction, equal to both ears.
                let g = sp.gain * LFE_TO_EARS;
                for k in 0..FRAME {
                    let v = self.chan_in[i][k] * g;
                    self.mix[k] += v;
                    self.mix[FRAME + k] += v;
                }
            }
        }
        for k in 0..FRAME {
            self.next[k * 2] = self.mix[k];
            self.next[k * 2 + 1] = self.mix[FRAME + k];
        }
    }

    /// `input` is interleaved with `channels()` channels; `output` is interleaved stereo with the
    /// same frame count. Output lags input by `LATENCY_FRAMES`.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        let ch = self.channels;
        for (fin, fout) in input.chunks_exact(ch).zip(output.chunks_exact_mut(2)) {
            fout[0] = self.play[self.pos * 2];
            fout[1] = self.play[self.pos * 2 + 1];
            self.pos += 1;

            for (c, s) in fin.iter().enumerate() {
                self.chan_in[c][self.fill] = *s;
            }
            self.fill += 1;
            if self.fill == FRAME {
                self.render_block();
                std::mem::swap(&mut self.play, &mut self.next);
                self.fill = 0;
                self.pos = 0;
            }
        }
    }
}

impl Drop for VirtualSurround {
    fn drop(&mut self) {
        for h in self.fx.iter_mut() {
            if !h.is_null() {
                unsafe { self.session.api.binaural_release(h) };
            }
        }
    }
}

// ---------------------------------------------------------------- SDK virtual surround (reference)

/// Steam Audio's own built-in virtual-surround effect. Kept as a reference to cross-check the
/// explicit per-speaker renderer against; the engine uses `VirtualSurround`.
pub struct SdkVirtualSurround {
    fx: Handle,
    session: Arc<Session>,
    channels: usize,
    input: Planar,
    out: Planar,
    fill: usize,
    pos: usize,
    play: Vec<f32>, // FRAME * 2 interleaved stereo
    next: Vec<f32>,
}

unsafe impl Send for SdkVirtualSurround {}

impl SdkVirtualSurround {
    /// `channels` is 6 (5.1: FL FR FC LFE BL BR) or 8 (7.1: FL FR FC LFE BL BR SL SR).
    pub fn new(sample_rate: u32, channels: usize) -> Result<Self, String> {
        let layout = match channels {
            6 => ffi::SPEAKERLAYOUT_5_1,
            8 => ffi::SPEAKERLAYOUT_7_1,
            n => {
                return Err(format!(
                    "virtual surround supports 6 or 8 channels, got {n}"
                ))
            }
        };
        let session = Session::new(sample_rate)?;
        let fx = unsafe {
            session.api.vs_create(
                session.ctx,
                session.hrtf,
                layout,
                sample_rate as i32,
                FRAME as i32,
            )?
        };
        Ok(Self {
            fx,
            session,
            channels,
            input: Planar::new(channels),
            out: Planar::new(2),
            fill: 0,
            pos: 0,
            play: vec![0.0; FRAME * 2],
            next: vec![0.0; FRAME * 2],
        })
    }

    pub fn latency_frames(&self) -> usize {
        LATENCY_FRAMES
    }

    pub fn reset(&mut self) {
        unsafe { self.session.api.vs_reset(self.fx) };
        self.fill = 0;
        self.pos = 0;
        self.play.fill(0.0);
        self.next.fill(0.0);
    }

    /// `input` is interleaved with `channels` channels; `output` is interleaved stereo with the
    /// same frame count. Output lags input by `LATENCY_FRAMES`.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        let ch = self.channels;
        for (fin, fout) in input.chunks_exact(ch).zip(output.chunks_exact_mut(2)) {
            fout[0] = self.play[self.pos * 2];
            fout[1] = self.play[self.pos * 2 + 1];
            self.pos += 1;

            for (c, s) in fin.iter().enumerate() {
                self.input.data[c][self.fill] = *s;
            }
            self.fill += 1;
            if self.fill == FRAME {
                let (mut i, mut o) = (self.input.ipl(), self.out.ipl());
                unsafe {
                    self.session
                        .api
                        .vs_apply(self.fx, self.session.hrtf, &mut i, &mut o)
                };
                for k in 0..FRAME {
                    self.next[k * 2] = self.out.data[0][k];
                    self.next[k * 2 + 1] = self.out.data[1][k];
                }
                std::mem::swap(&mut self.play, &mut self.next);
                self.fill = 0;
                self.pos = 0;
            }
        }
    }
}

impl Drop for SdkVirtualSurround {
    fn drop(&mut self) {
        unsafe { self.session.api.vs_release(&mut self.fx) };
    }
}

/// One smoothing step of the room rotation, taken along the shortest arc: from +179 to -179 degrees is a 2 degree turn, not 358
/// the other way round. The result stays within +-360 degrees.
fn glide_yaw(cur: f32, target: f32, k: f32) -> f32 {
    let mut delta = (target - cur) % 360.0;
    if delta > 180.0 {
        delta -= 360.0;
    } else if delta < -180.0 {
        delta += 360.0;
    }
    let mut next = cur + delta * k;
    if next > 360.0 {
        next -= 360.0;
    } else if next < -360.0 {
        next += 360.0;
    }
    next
}

// ---------------------------------------------------------------- one moving object

/// A head model that many objects share, since loading one takes far longer than a block of audio may. It must not be used by two
/// threads at once (the SDK then gives numbers that are none), so each renderer has its own.
#[derive(Clone)]
pub struct Head {
    session: Arc<Session>,
    rate: u32,
    which: usize,
}

/// Which head model is chosen now: the address of its file, 0 for the built-in one.
fn chosen() -> usize {
    selected().map_or(0, |s| Arc::as_ptr(&s) as usize)
}

impl Head {
    pub fn new(sample_rate: u32) -> Result<Self, String> {
        let which = chosen();
        Ok(Self {
            session: Session::new(sample_rate)?,
            rate: sample_rate,
            which,
        })
    }

    /// Whether it is the one that is chosen now.
    pub fn is_chosen(&self) -> bool {
        self.which == chosen()
    }
}

/// Two points around a listener, each at its own direction, which may be another one in every block: the two sides of an object.
pub struct Ears {
    session: Arc<Session>,
    fx: [Handle; 2],
    mono: Planar,
    out: Planar,
}

unsafe impl Send for Ears {}

impl Ears {
    pub fn new(head: &Head) -> Result<Self, String> {
        let (session, sample_rate) = (head.session.clone(), head.rate);
        let make = || unsafe {
            session
                .api
                .binaural_create(session.ctx, session.hrtf, sample_rate as i32, FRAME as i32)
        };
        let first = make()?;
        let second = match make() {
            Ok(h) => h,
            Err(e) => {
                let mut first = first;
                unsafe { session.api.binaural_release(&mut first) };
                return Err(e);
            }
        };
        Ok(Self {
            session,
            fx: [first, second],
            mono: Planar::new(1),
            out: Planar::new(2),
        })
    }

    /// Put `input`, a block of one point, into `out` as it is heard from `azimuth_deg` (clockwise from the front) and `elevation_deg`.
    pub fn add(
        &mut self,
        point: usize,
        azimuth_deg: f64,
        elevation_deg: f64,
        input: &[f32; FRAME],
        out: &mut [[f32; 2]; FRAME],
    ) {
        self.mono.data[0].copy_from_slice(input);
        let dir = direction(azimuth_deg.to_radians(), elevation_deg);
        let (mut a, mut b) = (self.mono.ipl(), self.out.ipl());
        unsafe {
            self.session.api.binaural_apply(
                self.fx[point & 1],
                self.session.hrtf,
                dir,
                &mut a,
                &mut b,
            )
        };
        for (k, o) in out.iter_mut().enumerate() {
            o[0] += self.out.data[0][k];
            o[1] += self.out.data[1][k];
        }
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        for h in &mut self.fx {
            unsafe { self.session.api.binaural_release(h) };
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_room_turns_along_the_shortest_arc() {
        let mut y = 179.0f32;
        for _ in 0..40 {
            y = super::glide_yaw(y, -179.0, 0.25);
            assert!(
                (y - 179.0).abs() <= 2.5 || (y + 179.0).abs() <= 2.5 || y.abs() > 176.0,
                "swung through the middle: {y}"
            );
        }
        assert!(
            super::glide_yaw(-179.0, 179.0, 0.25) < -179.0,
            "the other way round goes the short way too"
        );
        assert!(
            (super::glide_yaw(10.0, 20.0, 0.5) - 15.0).abs() < 1e-6,
            "small turns are unchanged"
        );
        assert!(
            (super::glide_yaw(0.0, 360.0, 0.25)).abs() < 1e-3,
            "a full turn is no turn"
        );
    }

    use super::*;

    fn noise(n: usize, seed: u64) -> Vec<f32> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                ((s >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
            })
            .collect()
    }

    fn rms(x: impl Iterator<Item = f32>) -> f64 {
        let (mut s, mut n) = (0.0f64, 0usize);
        for v in x {
            s += (v as f64).powi(2);
            n += 1;
        }
        (s / n.max(1) as f64).sqrt()
    }

    fn db(x: f64) -> f64 {
        20.0 * x.max(1e-12).log10()
    }

    /// SDK-dependent tests skip when phonon.dll is not present (e.g. CI without the licensed binary)
    /// and fail loudly when `VYOM_REQUIRE_SDK=1` is set (release builds and local runs).
    fn require_sdk() -> bool {
        let a = availability();
        if a.available {
            return true;
        }
        if std::env::var_os("VYOM_REQUIRE_SDK").is_some_and(|v| v == "1") {
            panic!("Steam Audio SDK required but not available: {:?}", a.error);
        }
        eprintln!("SKIPPED: Steam Audio SDK not available ({:?})", a.error);
        false
    }

    /// Render mono noise at a fixed azimuth through the binaural effect by pinning the phase.
    fn level_diff_at(az_deg: f64) -> f64 {
        let mut b = BinauralOrbit::new(
            48000,
            BinauralOrbitParams {
                mix: 1.0,
                ..Default::default()
            },
        )
        .unwrap();
        let sig = noise(48000, 7);
        let mut io: Vec<f32> = sig.iter().flat_map(|s| [*s, *s]).collect();
        // Pin the orbit direction: re-set the phase before every block so it never advances.
        let phase = az_deg.to_radians();
        for chunk in io.chunks_mut(FRAME * 2) {
            b.phase = phase;
            b.process(chunk);
        }
        let l = rms(io.as_chunks::<2>().0.iter().skip(2000).map(|f| f[0]));
        let r = rms(io.as_chunks::<2>().0.iter().skip(2000).map(|f| f[1]));
        db(r) - db(l)
    }

    #[test]
    fn sdk_loads_and_reports_availability() {
        if !require_sdk() {
            return;
        }
        let a = availability();
        assert!(a.path.as_deref().unwrap_or("").ends_with("phonon.dll"));
        assert_eq!(a.version, "4.8.1");
    }

    #[test]
    fn hrtf_places_sources_left_and_right() {
        if !require_sdk() {
            return;
        }
        let right = level_diff_at(90.0);
        let left = level_diff_at(-90.0);
        let front = level_diff_at(0.0);
        assert!(
            right > 6.0,
            "source at +90 deg should be clearly louder in the right ear: {right:.1} dB"
        );
        assert!(
            left < -6.0,
            "source at -90 deg should be clearly louder in the left ear: {left:.1} dB"
        );
        // The bundled generic HRTF is not perfectly symmetric (measured ~2.1 dB at the front).
        assert!(
            front.abs() < 3.0,
            "frontal source should be nearly balanced: {front:.1} dB"
        );
        assert!(
            (right + left).abs() < 3.0,
            "left/right should mirror: {right:.1} vs {left:.1}"
        );
    }

    #[test]
    fn latency_is_exactly_one_frame_block_and_dry_is_bit_exact_at_zero_mix() {
        if !require_sdk() {
            return;
        }
        let mut b = BinauralOrbit::new(
            48000,
            BinauralOrbitParams {
                mix: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
        let sig = noise(FRAME * 10, 11);
        let orig: Vec<f32> = sig.iter().flat_map(|s| [*s, *s * 0.5]).collect();
        let mut io = orig.clone();
        b.process(&mut io);
        let d = b.latency_frames();
        assert!(
            io[..d * 2].iter().all(|v| *v == 0.0),
            "output before the latency must be silent"
        );
        assert_eq!(
            &io[d * 2..],
            &orig[..orig.len() - d * 2],
            "mix=0 must reproduce the input exactly, delayed by the latency"
        );
    }

    #[test]
    fn output_is_independent_of_caller_block_size() {
        if !require_sdk() {
            return;
        }
        let sig = noise(FRAME * 40, 3);
        let input: Vec<f32> = sig.iter().flat_map(|s| [*s, *s * 0.7]).collect();
        let run = |block: usize| {
            let mut b = BinauralOrbit::new(48000, BinauralOrbitParams::default()).unwrap();
            let mut io = input.clone();
            for c in io.chunks_mut(block * 2) {
                b.process(c);
            }
            io
        };
        assert_eq!(run(FRAME), run(37));
        assert_eq!(run(FRAME), run(4096));
    }

    #[test]
    fn orbit_is_finite_smooth_and_moves() {
        if !require_sdk() {
            return;
        }
        let mut b = BinauralOrbit::new(
            48000,
            BinauralOrbitParams {
                period_secs: 6.0,
                mix: 1.0,
                elevation_deg: 0.0,
            },
        )
        .unwrap();
        // Broadband noise: interaural level differences are tiny at low frequencies (weak head
        // shadow), so a pure low tone would not reveal the movement.
        let sig: Vec<f32> = noise(48000 * 6, 21).iter().map(|s| s * 0.4).collect();
        let mut io: Vec<f32> = sig.iter().flat_map(|s| [*s, *s]).collect();
        b.process(&mut io);
        let nonfinite = io.iter().filter(|v| !v.is_finite()).count();
        let peak = io
            .iter()
            .filter(|v| v.is_finite())
            .fold(0f32, |m, v| m.max(v.abs()));
        // HRTF filters can raise the near-ear level (measured 3.9x on 0.4-amplitude noise); the graph
        // limiter handles that. Here we only require sane, finite output.
        assert!(
            nonfinite == 0 && peak <= 0.4 * 6.0,
            "non-finite {nonfinite}, peak {peak}"
        );
        // Interaural level difference must swing both ways over one revolution.
        let win = 4800;
        let ild: Vec<f64> = io
            .chunks(win * 2)
            .skip(1)
            .map(|c| {
                db(rms(c.as_chunks::<2>().0.iter().map(|f| f[1])))
                    - db(rms(c.as_chunks::<2>().0.iter().map(|f| f[0])))
            })
            .collect();
        let (mx, mn) = (
            ild.iter().cloned().fold(f64::MIN, f64::max),
            ild.iter().cloned().fold(f64::MAX, f64::min),
        );
        assert!(
            mx > 4.0 && mn < -4.0,
            "orbit did not sweep left and right: {mn:.1}..{mx:.1} dB"
        );
    }

    #[test]
    fn virtual_surround_front_speakers_land_in_the_correct_ear() {
        if !require_sdk() {
            return;
        }
        let render = |speaker: usize| {
            let mut vs = VirtualSurround::new(48000, 6).unwrap();
            let sig = noise(48000, 5);
            let input: Vec<f32> = sig
                .iter()
                .flat_map(|s| {
                    let mut f = [0.0f32; 6];
                    f[speaker] = *s;
                    f
                })
                .collect();
            let mut out = vec![0.0; 48000 * 2];
            vs.process(&input, &mut out);
            assert!(out.iter().all(|v| v.is_finite()));
            (
                rms(out.as_chunks::<2>().0.iter().skip(2000).map(|f| f[0])),
                rms(out.as_chunks::<2>().0.iter().skip(2000).map(|f| f[1])),
            )
        };
        let (fl_l, fl_r) = render(0);
        let (fr_l, fr_r) = render(1);
        let (bl_l, bl_r) = render(4);
        assert!(db(fl_l) - db(fl_r) > 3.0, "FL should favour the left ear");
        assert!(db(fr_r) - db(fr_l) > 3.0, "FR should favour the right ear");
        assert!(db(bl_l) - db(bl_r) > 1.0, "BL should favour the left ear");
        // Front and rear speakers must differ spectrally/by level through the HRTF (not a plain matrix fold).
        assert!((db(fl_l) - db(bl_l)).abs() > 0.2 || (db(fl_r) - db(bl_r)).abs() > 0.2);
    }

    fn render_vs(speaker: usize, channels: usize, seed: u64) -> (f64, f64) {
        let mut vs = VirtualSurround::new(48000, channels).unwrap();
        let sig = noise(48000, seed);
        let input: Vec<f32> = sig
            .iter()
            .flat_map(|s| {
                let mut f = vec![0.0f32; channels];
                f[speaker] = *s;
                f
            })
            .collect();
        let mut out = vec![0.0; 48000 * 2];
        vs.process(&input, &mut out);
        assert!(out.iter().all(|v| v.is_finite()));
        (
            rms(out.as_chunks::<2>().0.iter().skip(2000).map(|f| f[0])),
            rms(out.as_chunks::<2>().0.iter().skip(2000).map(|f| f[1])),
        )
    }

    fn sdk_vs(speaker: usize) -> (f64, f64) {
        let mut vs = SdkVirtualSurround::new(48000, 6).unwrap();
        let sig = noise(48000, 5);
        let input: Vec<f32> = sig
            .iter()
            .flat_map(|s| {
                let mut f = [0.0f32; 6];
                f[speaker] = *s;
                f
            })
            .collect();
        let mut out = vec![0.0; 48000 * 2];
        vs.process(&input, &mut out);
        (
            rms(out.as_chunks::<2>().0.iter().skip(2000).map(|f| f[0])),
            rms(out.as_chunks::<2>().0.iter().skip(2000).map(|f| f[1])),
        )
    }

    #[test]
    fn each_speaker_is_its_own_source_at_its_own_azimuth() {
        if !require_sdk() {
            return;
        }
        // Interaural level difference (R - L, dB) by speaker: FL < 0, FR > 0, FC ~ 0, rears mirror.
        let ild = |sp: usize| {
            let (l, r) = render_vs(sp, 6, 5);
            db(r) - db(l)
        };
        let (fl, fr, fc, bl, br) = (ild(0), ild(1), ild(2), ild(4), ild(5));
        assert!(
            fl < -3.0 && fr > 3.0,
            "front pair must lie on opposite sides: FL {fl:.1} FR {fr:.1}"
        );
        assert!(fc.abs() < 3.0, "centre should be near-balanced: {fc:.1}");
        assert!(
            bl < -1.0 && br > 1.0,
            "rear pair must lie on opposite sides: BL {bl:.1} BR {br:.1}"
        );
        assert!(
            (fl + fr).abs() < 3.5 && (bl + br).abs() < 3.5,
            "left/right mirror symmetry"
        );
    }

    #[test]
    fn speakers_are_summed_not_rotated_or_folded() {
        if !require_sdk() {
            return;
        }
        // Two uncorrelated feeds in different speakers must equal the sum of the two single-speaker
        // renders (linearity), which a rotated or matrix-folded mix would not satisfy.
        let n = 48000;
        let (a, b) = (noise(n, 1), noise(n, 2));
        let run = |chan: &[(usize, &[f32])]| {
            let mut vs = VirtualSurround::new(48000, 6).unwrap();
            let input: Vec<f32> = (0..n)
                .flat_map(|i| {
                    let mut f = [0.0f32; 6];
                    for (c, s) in chan {
                        f[*c] = s[i];
                    }
                    f
                })
                .collect();
            let mut out = vec![0.0; n * 2];
            vs.process(&input, &mut out);
            out
        };
        let only_fl = run(&[(0, &a)]);
        let only_br = run(&[(5, &b)]);
        let both = run(&[(0, &a), (5, &b)]);
        let max_err = both
            .iter()
            .zip(only_fl.iter().zip(&only_br))
            .fold(0f32, |m, (x, (p, q))| m.max((x - (p + q)).abs()));
        assert!(max_err < 1e-4, "summation is not linear: {max_err}");
    }

    #[test]
    fn lfe_is_not_spatialised_and_reaches_both_ears_equally() {
        if !require_sdk() {
            return;
        }
        let (l, r) = render_vs(3, 6, 9);
        assert!(
            (db(l) - db(r)).abs() < 0.01,
            "LFE must be identical in both ears"
        );
        assert!(l > 0.0);
    }

    #[test]
    fn explicit_renderer_agrees_with_the_sdk_reference() {
        if !require_sdk() {
            return;
        }
        // Same placement, so per-ear balance must agree closely, and overall level should be close.
        for sp in [0usize, 1, 2, 4, 5] {
            let (el, er) = render_vs(sp, 6, 5);
            let (rl, rr) = sdk_vs(sp);
            let (ei, ri) = (db(er) - db(el), db(rr) - db(rl));
            // Front speakers share the same ITU angles and must agree closely. Steam Audio's built-in
            // surround speakers sit at different angles than ITU-R BS.775 (110 deg), so for the rears
            // require the same side and agreement within 6 dB.
            let tolerance = if sp >= 4 { 6.0 } else { 3.0 };
            assert!(
                (ei - ri).abs() < tolerance,
                "speaker {sp}: ILD explicit {ei:.1} vs SDK {ri:.1}"
            );
            if sp != 2 {
                assert_eq!(
                    ei.signum(),
                    ri.signum(),
                    "speaker {sp}: opposite sides: explicit {ei:.1} vs SDK {ri:.1}"
                );
            }
        }
    }

    #[test]
    fn uncorrelated_surround_mix_keeps_its_level() {
        if !require_sdk() {
            return;
        }
        // Headroom: five uncorrelated full-band feeds must not come out much louder than one feed.
        let mut vs = VirtualSurround::new(48000, 6).unwrap();
        let chans: Vec<Vec<f32>> = (0..6).map(|c| noise(48000, 100 + c as u64)).collect();
        let input: Vec<f32> = (0..48000)
            .flat_map(|i| {
                (0..6)
                    .map(|c| if c == 3 { 0.0 } else { chans[c][i] * 0.2 })
                    .collect::<Vec<_>>()
            })
            .collect();
        let mut out = vec![0.0; 48000 * 2];
        vs.process(&input, &mut out);
        let total = rms(out.iter().copied().skip(4000));
        let single = rms(chans[0].iter().map(|s| s * 0.2));
        assert!(
            db(total) - db(single) < 6.0,
            "summed level {:.1} dB over a single feed",
            db(total) - db(single)
        );
        assert!(out.iter().all(|v| v.abs() < 1.0));
    }

    #[test]
    fn room_rotation_moves_the_image() {
        if !require_sdk() {
            return;
        }
        // Centre feed: balanced at yaw 0; rotating the room +90 degrees puts it at the right ear.
        let run = |yaw: f32| {
            let mut vs = VirtualSurround::new(48000, 6).unwrap();
            vs.set_yaw_deg(yaw);
            let sig = noise(48000, 4);
            let input: Vec<f32> = sig
                .iter()
                .flat_map(|s| [0.0, 0.0, *s, 0.0, 0.0, 0.0])
                .collect();
            let mut out = vec![0.0; 48000 * 2];
            vs.process(&input, &mut out);
            let (l, r) = (
                rms(out.as_chunks::<2>().0.iter().skip(8000).map(|f| f[0])),
                rms(out.as_chunks::<2>().0.iter().skip(8000).map(|f| f[1])),
            );
            db(r) - db(l)
        };
        let (front, right) = (run(0.0), run(90.0));
        assert!(
            front.abs() < 3.0 && right > 4.0,
            "yaw 0: {front:.1} dB, yaw 90: {right:.1} dB"
        );
    }

    #[test]
    fn seven_point_one_places_side_speakers_laterally() {
        if !require_sdk() {
            return;
        }
        // 7.1 order: FL FR FC LFE BL BR SL SR
        let ild = |sp: usize| {
            let (l, r) = render_vs(sp, 8, 6);
            db(r) - db(l)
        };
        let (sl, sr, bl, br) = (ild(6), ild(7), ild(4), ild(5));
        assert!(
            sl < -5.0 && sr > 5.0,
            "side speakers should be strongly lateral: SL {sl:.1} SR {sr:.1}"
        );
        assert!(
            bl < -1.0 && br > 1.0,
            "back speakers favour their own side: BL {bl:.1} BR {br:.1}"
        );
    }

    #[test]
    fn custom_speaker_layouts_are_supported_and_validated() {
        if !require_sdk() {
            return;
        }
        let quad = vec![
            VirtualSpeaker {
                azimuth_deg: -45.0,
                elevation_deg: 0.0,
                gain: 1.0,
                spatialize: true,
            },
            VirtualSpeaker {
                azimuth_deg: 45.0,
                elevation_deg: 0.0,
                gain: 1.0,
                spatialize: true,
            },
            VirtualSpeaker {
                azimuth_deg: -135.0,
                elevation_deg: 0.0,
                gain: 1.0,
                spatialize: true,
            },
            VirtualSpeaker {
                azimuth_deg: 135.0,
                elevation_deg: 0.0,
                gain: 1.0,
                spatialize: true,
            },
        ];
        let vs = VirtualSurround::with_speakers(48000, quad).unwrap();
        assert_eq!(vs.channels(), 4);
        assert!(VirtualSurround::with_speakers(48000, vec![]).is_err());
    }

    #[test]
    fn virtual_surround_rejects_unsupported_channel_counts() {
        if !require_sdk() {
            return;
        }
        assert!(VirtualSurround::new(48000, 2).is_err());
    }

    #[test]
    fn repeated_create_and_destroy_is_stable() {
        if !require_sdk() {
            return;
        }
        for i in 0..40 {
            let mut b =
                BinauralOrbit::new(if i % 2 == 0 { 48000 } else { 44100 }, Default::default())
                    .unwrap();
            let mut io = vec![0.1f32; FRAME * 4];
            b.process(&mut io);
            let mut vs = VirtualSurround::new(48000, 6).unwrap();
            let mut out = vec![0.0; FRAME * 2];
            vs.process(&vec![0.05f32; FRAME * 6], &mut out);
        }
    }

    #[test]
    fn missing_sdk_path_fails_cleanly() {
        let e = ffi::Api::load(Path::new("C:\\definitely\\not\\here\\phonon.dll"));
        assert!(e.is_err());
    }
}
