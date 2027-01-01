//! Playback engine: decoder worker -> bounded SPSC ring -> render core (graph) -> sink.
//!
//! `Engine` is the controller (non-real-time). It owns the pipeline, builds graphs off-thread and
//! talks to the render core through lock-free queues and atomics only.

mod core;
mod tap;
mod worker;

use crate::core::{Cmd, RenderCore, Shared, PAUSED, PLAYING, STOPPED};
use audio_core::telemetry::{EventSender, Telemetry, DEVICE_LOST, DEVICE_OPENED};
use audio_decode::{SourceInfo, StreamDecoder};
use audio_dsp::Meters;
use audio_graph::{prepare_chain_padded, Chain, Graph, GraphConfig, Mode, HRTF_BLOCK_LATENCY};
use audio_resample::StreamResampler;
pub use audio_timeline::Live;
use audio_types::ChannelLayout;
use rtrb::{Consumer, Producer, RingBuffer};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::JoinHandle;
pub use tap::{Tap, TapBlock};

/// Where a loaded pipeline gets its audio: one file decoded as it plays, or a multitrack timeline rendered as it plays.
#[derive(Clone)]
enum Feed {
    File(PathBuf),
    Timeline(Arc<Live>),
}

pub use audio_graph::{
    current_hrtf, hrtf_availability, select_default_hrtf, select_sofa, BinauralOrbitParams,
    EqSettings, FoldSettings, GraphParams, HrtfAvailability, HrtfChoice, Mode as SpatialMode,
    Monitor, MonitorCheck, Motion, Room, Scene, SpaceParams, Speakers,
};

const MAX_BLOCK: usize = 2048;
const RING_MS: u32 = 500;
/// A timeline is edited while it plays, so it is buffered shallowly: an edit is heard as soon as what was already rendered has played,
/// and nothing has to be thrown away (which would leave a gap). Rendering a block of tracks is far cheaper than this margin.
const TIMELINE_RING_MS: u32 = 200;
const PREFILL_MS: u32 = 120;

#[derive(Clone, Debug)]
pub enum SinkKind {
    /// A WASAPI endpoint (`None` = default device). Windows only.
    Device(Option<String>),
    /// No device: the caller drives `Engine::render_manual` (tests, offline probes).
    Manual { sample_rate: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayState {
    Stopped,
    Paused,
    Playing,
}

#[derive(Clone, Debug)]
pub struct TrackInfo {
    pub path: PathBuf,
    pub source: SourceInfo,
    pub output_rate: u32,
    pub output_layout: ChannelLayout,
    pub duration_secs: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
pub struct StageStatus {
    pub info: audio_graph::StageInfo,
    /// Linear peak since the previous read.
    pub peak: f32,
}

#[derive(Clone, Debug)]
pub struct GraphStatus {
    pub stages: Vec<StageStatus>,
    pub latency_frames: usize,
    pub sample_rate: u32,
}

#[derive(Clone, Debug)]
pub struct Status {
    pub state: PlayState,
    pub position_secs: f64,
    pub duration_secs: Option<f64>,
    pub buffered_ms: f64,
    /// Buffer shortfalls: the decoder not keeping the ring full plus, on Windows, endpoint periods the render callback missed.
    pub underruns: u32,
    pub finished: bool,
    pub device_lost: bool,
    pub peaks: Vec<f32>,
    /// Source peak before processing (linear) since the last status read.
    pub input_peak: f32,
    /// Output samples at or beyond full scale since the track was loaded.
    pub clipped_samples: u32,
    pub gain_reduction_db: f32,
    /// Compressor gain reduction in dB (positive), maximum since the last status read.
    pub compressor_reduction_db: f32,
    /// Output RMS per channel (linear) over the time since the last status read.
    pub rms: Vec<f32>,
    pub error: Option<String>,
    pub latency_frames: usize,
    pub stream: Option<String>,
    /// Orbit phase in radians from the active processor, if any.
    pub orbit_phase: Option<f32>,
}

struct Pipeline {
    info: TrackInfo,
    feed: Feed,
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
    cmd_tx: Producer<Cmd>,
    garbage_rx: Consumer<Chain>,
    meters: Arc<Meters>,
    stages: Vec<audio_graph::StageInfo>,
    stage_peaks: Arc<audio_core::exec::Peaks>,
    latency_frames: usize,
    pad_latency: usize,
    manual_core: Option<RenderCore>,
    tap: tap::TapEnd,
    lost_reported: bool,
    #[cfg(windows)]
    stream: Option<audio_output_wasapi::StreamHandle>,
}

impl Pipeline {
    /// A timeline changes length as it is edited, so its duration is read live.
    fn duration_secs(&self) -> Option<f64> {
        match &self.feed {
            Feed::Timeline(l) => Some(l.ends().1 as f64 / l.rate() as f64),
            Feed::File(_) => self.info.duration_secs,
        }
    }

    fn shutdown(&mut self) {
        self.shared.shutdown.store(true, Ordering::Release);
        self.shared.state.store(STOPPED, Ordering::Release);
        #[cfg(windows)]
        if let Some(mut s) = self.stream.take() {
            s.stop();
        }
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub struct Engine {
    sink: SinkKind,
    pipeline: Option<Pipeline>,
    /// The output layout the user asked for (a surround endpoint, say). Modes that render to headphones or to their own layout do
    /// not change it, so going back to Bypass returns to what was chosen.
    output: ChannelLayout,
    /// The layout the loaded pipeline actually renders (what `render_manual` and the endpoint carry).
    rendered: ChannelLayout,
    mode: Mode,
    params: GraphParams,
    volume: f32,
    low_latency: bool,
    /// Speaker layout used by the stereo upmix (5.1 or 7.1).
    surround: ChannelLayout,
    /// The diagnostics worker. The render core and this controller each report through their own ring.
    telemetry: Arc<Telemetry>,
    events: EventSender,
}

fn needed_output(
    mode: Mode,
    src_channels: usize,
    current: ChannelLayout,
    surround: ChannelLayout,
) -> ChannelLayout {
    match mode {
        Mode::Orbit(_)
        | Mode::BinauralOrbit(_)
        | Mode::VirtualSurround(_)
        | Mode::VirtualSurround71(_) => ChannelLayout::Stereo,
        Mode::Upmix(_) => surround,
        Mode::Objects(p) => p.target,
        Mode::Space3d(p) => p.target,
        Mode::Bypass => {
            if src_channels <= 2 {
                ChannelLayout::Stereo
            } else {
                current
            }
        }
    }
}

impl Engine {
    pub fn new(sink: SinkKind) -> Self {
        let telemetry = Arc::new(Telemetry::start(512));
        let events = telemetry.sender();
        Self {
            sink,
            pipeline: None,
            output: ChannelLayout::Stereo,
            rendered: ChannelLayout::Stereo,
            mode: Mode::Bypass,
            params: GraphParams::default(),
            volume: 0.5,
            low_latency: false,
            surround: ChannelLayout::Surround51,
            telemetry,
            events,
        }
    }

    /// The diagnostics worker: counters, block timing, underruns, device events. Reading it never touches the render thread.
    pub fn telemetry(&self) -> &Arc<Telemetry> {
        &self.telemetry
    }

    pub fn track(&self) -> Option<&TrackInfo> {
        self.pipeline.as_ref().map(|p| &p.info)
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Load a track (paused at the start) using the current mode and output.
    pub fn load(&mut self, path: &Path) -> Result<TrackInfo, String> {
        self.build(&Feed::File(path.to_path_buf()), 0.0)
    }

    /// Load a multitrack timeline (paused at the start). The application keeps the `Live` and edits it while it plays; an edit is
    /// heard within the timeline's short buffer (200 ms), with nothing flushed and so no gap.
    pub fn load_timeline(&mut self, live: Arc<Live>) -> Result<TrackInfo, String> {
        self.build(&Feed::Timeline(live), 0.0)
    }

    /// Let go of what is loaded: nothing plays and the output is closed until the next load. The settings stay.
    pub fn unload(&mut self) {
        self.pipeline = None;
    }

    /// True when the loaded source is a timeline.
    pub fn is_timeline(&self) -> bool {
        self.pipeline
            .as_ref()
            .is_some_and(|p| matches!(p.feed, Feed::Timeline(_)))
    }

    fn build(&mut self, feed: &Feed, start_secs: f64) -> Result<TrackInfo, String> {
        // Tear down the old pipeline first so the endpoint is free to reopen.
        self.pipeline = None;

        let (dec, source) = match feed {
            Feed::File(path) => {
                let dec = StreamDecoder::open(path).map_err(|e| e.to_string())?;
                let source = dec.info().clone();
                (Some(dec), source)
            }
            Feed::Timeline(live) => {
                let source = SourceInfo {
                    codec: "Timeline".into(),
                    sample_rate: live.rate(),
                    channels: 2,
                    layout: Some(ChannelLayout::Stereo),
                    bits_per_sample: None,
                    total_frames: Some(live.ends().1),
                };
                (None, source)
            }
        };
        let in_ch = source.channels;

        let target = needed_output(
            self.mode,
            in_ch,
            if in_ch > 2 {
                source.layout.unwrap_or(self.output)
            } else {
                self.output
            },
            self.surround,
        );
        let target = if matches!(self.mode, Mode::Bypass) && in_ch > 2 {
            self.output_for_multichannel(target, &source)
        } else {
            target
        };

        // Output rate: the endpoint's mix rate for a device, or the requested rate for Manual.
        let out_rate = match &self.sink {
            SinkKind::Manual { sample_rate } => *sample_rate,
            #[cfg(windows)]
            SinkKind::Device(sel) => {
                audio_output_wasapi::probe_device(sel.as_deref())
                    .map_err(|e| e.to_string())?
                    .mix
                    .sample_rate
            }
            #[cfg(not(windows))]
            SinkKind::Device(_) => return Err("device output is Windows-only".into()),
        };

        // Plugin delay compensation: with the HRTF available every mode is padded to the HRTF
        // block latency, so live mode switches never comb-filter during the crossfade.
        let pad = if audio_graph::hrtf_availability().available {
            HRTF_BLOCK_LATENCY
        } else {
            0
        };
        let cfg = GraphConfig {
            mode: self.mode,
            params: self.params,
            bass_crossover_hz: 80.0,
            pad_latency: pad,
        };
        let graph = Graph::new(out_rate, in_ch, target, cfg, MAX_BLOCK)?;
        let latency_frames = graph.latency_frames();
        let meters = graph.meters();
        let (stages, stage_peaks) = (graph.stages(), graph.stage_peaks());

        let rs = StreamResampler::new(source.sample_rate, out_rate, in_ch)?;
        let ring_ms = if matches!(feed, Feed::Timeline(_)) {
            TIMELINE_RING_MS
        } else {
            RING_MS
        };
        let ring_samples = (out_rate as usize * ring_ms as usize / 1000) * in_ch;
        let (prod, cons) = RingBuffer::<f32>::new(ring_samples);
        let (cmd_tx, cmd_rx) = RingBuffer::<Cmd>::new(32);
        let (garbage_tx, garbage_rx) = RingBuffer::<Chain>::new(8);

        let shared = Shared::new();
        shared
            .volume_bits
            .store(self.volume.to_bits(), Ordering::Relaxed);
        shared.request_seek(start_secs);
        // The initial request is "epoch 1": the render core starts at epoch 0 and adopts it once
        // the decoder acknowledges, exactly like a seek.
        let (tap_feed, tap) = tap::tap(out_rate);
        let core = RenderCore::new(
            shared.clone(),
            cons,
            cmd_rx,
            garbage_tx,
            graph,
            in_ch,
            out_rate,
            MAX_BLOCK,
            PREFILL_MS,
            Some(self.telemetry.sender()),
            tap_feed,
        );

        let worker_shared = shared.clone();
        let worker = match (dec, feed) {
            (Some(dec), _) => std::thread::Builder::new()
                .name("decoder".into())
                .spawn(move || {
                    #[cfg(windows)]
                    audio_output_wasapi::ahead_of_ordinary_work();
                    worker::run(dec, rs, prod, worker_shared, in_ch, out_rate)
                }),
            (None, Feed::Timeline(live)) => {
                let live = live.clone();
                std::thread::Builder::new()
                    .name("timeline".into())
                    .spawn(move || {
                        #[cfg(windows)]
                        audio_output_wasapi::ahead_of_ordinary_work();
                        worker::run_timeline(live, rs, prod, worker_shared, out_rate)
                    })
            }
            (None, Feed::File(_)) => unreachable!("a file feed always has a decoder"),
        }
        .map_err(|e| e.to_string())?;

        let info = TrackInfo {
            path: match feed {
                Feed::File(p) => p.clone(),
                Feed::Timeline(_) => PathBuf::from("Timeline"),
            },
            duration_secs: source.duration_secs(),
            source,
            output_rate: out_rate,
            output_layout: target,
        };

        let mut pipeline = Pipeline {
            info: info.clone(),
            feed: feed.clone(),
            shared,
            worker: Some(worker),
            cmd_tx,
            garbage_rx,
            meters,
            stages,
            stage_peaks,
            latency_frames,
            pad_latency: pad,
            manual_core: None,
            tap,
            lost_reported: false,
            #[cfg(windows)]
            stream: None,
        };

        match &self.sink {
            SinkKind::Manual { .. } => pipeline.manual_core = Some(core),
            #[cfg(windows)]
            SinkKind::Device(sel) => {
                let mut core = core;
                let opts = audio_output_wasapi::StreamOptions {
                    device: sel.clone(),
                    layout: target,
                    sample_rate: out_rate,
                    allow_engine_convert: false,
                    low_latency: self.low_latency,
                    exclusive: false,
                    raw: false,
                };
                let stream = audio_output_wasapi::open_stream(
                    opts,
                    Box::new(move |out: &mut [f32]| core.render(out)),
                )
                .map_err(|e| e.to_string())?;
                pipeline.stream = Some(stream);
                self.events.device(DEVICE_OPENED);
            }
            #[cfg(not(windows))]
            SinkKind::Device(_) => unreachable!(),
        }

        self.rendered = target;
        self.pipeline = Some(pipeline);
        Ok(info)
    }

    fn output_for_multichannel(&self, target: ChannelLayout, source: &SourceInfo) -> ChannelLayout {
        // A multichannel source passes through to its own layout only when the user chose a
        // surround output; otherwise it is folded down to stereo.
        match (self.output, source.layout) {
            (o, Some(l)) if o != ChannelLayout::Stereo && o == l => l,
            _ => {
                let _ = target;
                ChannelLayout::Stereo
            }
        }
    }

    fn pl(&self) -> Result<&Pipeline, String> {
        self.pipeline
            .as_ref()
            .ok_or_else(|| "no track loaded".to_string())
    }

    pub fn play(&mut self) -> Result<(), String> {
        let p = self.pl()?;
        if p.shared.finished.load(Ordering::Acquire) {
            p.shared.request_seek(0.0);
        }
        p.shared.state.store(PLAYING, Ordering::Release);
        Ok(())
    }

    pub fn pause(&mut self) -> Result<(), String> {
        self.pl()?.shared.state.store(PAUSED, Ordering::Release);
        Ok(())
    }

    /// Stop: pause and return to the start.
    pub fn stop(&mut self) -> Result<(), String> {
        let p = self.pl()?;
        p.shared.state.store(PAUSED, Ordering::Release);
        p.shared.request_seek(0.0);
        Ok(())
    }

    pub fn seek(&mut self, secs: f64) -> Result<(), String> {
        let p = self.pl()?;
        let max = p.duration_secs().unwrap_or(f64::MAX);
        p.shared.request_seek(secs.clamp(0.0, max));
        Ok(())
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        if let Some(p) = &self.pipeline {
            p.shared
                .volume_bits
                .store(self.volume.to_bits(), Ordering::Relaxed);
        }
    }

    /// Update real-time parameters (gain, EQ, limiter, bass management).
    pub fn set_params(&mut self, mut params: GraphParams) -> Result<(), String> {
        // the listening checks are set apart from the sound settings and survive them
        params.monitor = self.params.monitor;
        params.speakers = self.params.speakers;
        self.params = params;
        if let Some(p) = &mut self.pipeline {
            p.cmd_tx
                .push(Cmd::SetParams(params))
                .map_err(|_| "command queue full".to_string())?;
        }
        Ok(())
    }

    /// Mono / left / right / swap checks and solo / mute of speakers. Changes what is heard, never what is exported.
    pub fn set_monitor(&mut self, monitor: Monitor) -> Result<(), String> {
        self.listen(GraphParams {
            monitor,
            ..self.params
        })
    }

    /// The level, delay and polarity of each speaker. Changes what is heard, never what is measured or exported.
    pub fn set_speakers(&mut self, speakers: Speakers) -> Result<(), String> {
        self.listen(GraphParams {
            speakers,
            ..self.params
        })
    }

    pub fn speakers(&self) -> Speakers {
        self.params.speakers
    }

    fn listen(&mut self, params: GraphParams) -> Result<(), String> {
        let previous = std::mem::replace(&mut self.params, params);
        if let Some(p) = &mut self.pipeline {
            if p.cmd_tx.push(Cmd::SetParams(params)).is_err() {
                self.params = previous;
                return Err("command queue full".to_string());
            }
        }
        Ok(())
    }

    /// Rebuild the output at the same position and play state after `change` has been applied to the settings. If the new settings
    /// cannot be built (an endpoint that refuses the layout, say) the previous ones are restored and the previous output is built
    /// again, so a failed switch never costs the user the loaded track.
    fn rebuild_with(&mut self, change: impl FnOnce(&mut Self)) -> Result<(), String> {
        let Some(p) = self.pipeline.as_ref() else {
            change(self);
            return Ok(());
        };
        let feed = p.feed.clone();
        let pos =
            p.shared.position_frames.load(Ordering::Relaxed) as f64 / p.info.output_rate as f64;
        let was_playing = p.shared.state.load(Ordering::Relaxed) == PLAYING;
        let previous = (
            self.mode,
            self.output,
            self.surround,
            self.low_latency,
            self.sink.clone(),
        );
        change(self);
        match self.build(&feed, pos) {
            Ok(_) => {
                if was_playing {
                    self.play()?;
                }
                Ok(())
            }
            Err(e) => {
                (
                    self.mode,
                    self.output,
                    self.surround,
                    self.low_latency,
                    self.sink,
                ) = previous;
                if self.build(&feed, pos).is_ok() && was_playing {
                    let _ = self.play();
                }
                Err(e)
            }
        }
    }

    /// Change the spatial mode. Same-layout changes crossfade live; a layout change rebuilds the
    /// output stream and resumes from the current position.
    pub fn set_mode(&mut self, mode: Mode) -> Result<(), String> {
        let Some(p) = self.pipeline.as_mut() else {
            self.mode = mode;
            return Ok(());
        };
        let src_ch = p.info.source.channels;
        let want = needed_output(mode, src_ch, self.output, self.surround);
        if want == p.info.output_layout {
            // Same-kind parameter tweak: no crossfade needed.
            if std::mem::discriminant(&mode) == std::mem::discriminant(&self.mode) {
                p.cmd_tx
                    .push(Cmd::UpdateMode(mode))
                    .map_err(|_| "command queue full".to_string())?;
            } else {
                let chain = prepare_chain_padded(
                    p.info.output_rate,
                    src_ch,
                    want,
                    mode,
                    MAX_BLOCK,
                    p.pad_latency,
                )?;
                {
                    while p.garbage_rx.pop().is_ok() {}
                    p.cmd_tx.push(Cmd::Install(chain))
                }
                .map_err(|_| "command queue full".to_string())?;
            }
            self.mode = mode;
            return Ok(());
        }
        // Layout change: validate first, then rebuild at the same position and play state. The layout the user asked for
        // (`self.output`) is left alone: a mode that renders to its own layout does not change what Bypass returns to.
        prepare_chain_padded(
            p.info.output_rate,
            src_ch,
            want,
            mode,
            MAX_BLOCK,
            p.pad_latency,
        )?;
        self.rebuild_with(|e| e.mode = mode)
    }

    /// Re-create the HRTF renderer after the HRTF selection changed (a SOFA file was chosen or the
    /// default restored). The new chain crossfades in live; modes without an HRTF are untouched.
    pub fn refresh_hrtf(&mut self) -> Result<(), String> {
        let uses_hrtf = match self.mode {
            Mode::BinauralOrbit(_) | Mode::VirtualSurround(_) | Mode::VirtualSurround71(_) => true,
            Mode::Objects(p) => p.target == ChannelLayout::Stereo,
            Mode::Space3d(p) => p.target == ChannelLayout::Stereo,
            _ => false,
        };
        if !uses_hrtf {
            return Ok(());
        }
        let Some(p) = self.pipeline.as_mut() else {
            return Ok(());
        };
        let chain = prepare_chain_padded(
            p.info.output_rate,
            p.info.source.channels,
            p.info.output_layout,
            self.mode,
            MAX_BLOCK,
            p.pad_latency,
        )?;
        {
            while p.garbage_rx.pop().is_ok() {}
            p.cmd_tx.push(Cmd::Install(chain))
        }
        .map_err(|_| "command queue full".to_string())
    }

    /// Choose the speaker layout of the stereo upmix (5.1 or 7.1). If the upmix is active and a track
    /// is loaded, the output is rebuilt at the same position.
    pub fn set_surround_layout(&mut self, layout: ChannelLayout) -> Result<(), String> {
        if !matches!(
            layout,
            ChannelLayout::Surround51 | ChannelLayout::Surround71
        ) {
            return Err(format!("the upmix supports 5.1 and 7.1, not {layout}"));
        }
        if self.surround == layout {
            return Ok(());
        }
        let rebuild = self
            .pipeline
            .as_ref()
            .is_some_and(|p| matches!(self.mode, Mode::Upmix(_)) && p.info.output_layout != layout);
        if !rebuild {
            self.surround = layout;
            return Ok(());
        }
        self.rebuild_with(|e| e.surround = layout)
    }

    /// Choose the output layout (e.g. 5.1 for a surround endpoint). A loaded track is rebuilt at
    /// the same position if the layout changes.
    pub fn set_output(&mut self, layout: ChannelLayout) -> Result<(), String> {
        let surround = if matches!(
            layout,
            ChannelLayout::Surround51 | ChannelLayout::Surround71
        ) {
            layout
        } else {
            self.surround
        };
        let Some(p) = self.pipeline.as_ref() else {
            self.output = layout;
            self.surround = surround;
            return Ok(());
        };
        if p.info.output_layout == layout {
            self.output = layout;
            self.surround = surround;
            return Ok(());
        }
        // Validate before tearing anything down.
        let want = needed_output(self.mode, p.info.source.channels, layout, surround);
        prepare_chain_padded(
            p.info.output_rate,
            p.info.source.channels,
            want,
            self.mode,
            MAX_BLOCK,
            p.pad_latency,
        )?;
        self.rebuild_with(|e| {
            e.output = layout;
            e.surround = surround;
        })
    }

    /// Switch the output sink (e.g. pick another endpoint). A loaded track resumes at the same
    /// position and play state on the new sink; if it cannot be opened the old sink is restored.
    pub fn set_sink(&mut self, sink: SinkKind) -> Result<(), String> {
        self.rebuild_with(|e| e.sink = sink)
    }

    /// Request the driver's smallest shared-mode period (when it offers one). Rebuilds the output.
    pub fn set_low_latency(&mut self, on: bool) -> Result<(), String> {
        if self.low_latency == on {
            return Ok(());
        }
        self.rebuild_with(|e| e.low_latency = on)
    }

    pub fn sink(&self) -> &SinkKind {
        &self.sink
    }

    /// Reopen the output after a device loss, resuming from the current position.
    pub fn recover(&mut self, device: Option<String>) -> Result<(), String> {
        let Some(p) = self.pipeline.as_ref() else {
            return Ok(());
        };
        let feed = p.feed.clone();
        let pos =
            p.shared.position_frames.load(Ordering::Relaxed) as f64 / p.info.output_rate as f64;
        let was_playing = p.shared.state.load(Ordering::Relaxed) == PLAYING;
        if matches!(self.sink, SinkKind::Device(_)) {
            self.sink = SinkKind::Device(device);
        }
        self.build(&feed, pos)?;
        if was_playing {
            self.play()?;
        }
        Ok(())
    }

    /// Band spectra in dBFS of the source and of the output (see `audio_dsp::spectrum`), and the output rate.
    pub fn spectra(&self) -> Option<(Vec<f32>, Vec<f32>, u32)> {
        self.pipeline.as_ref().map(|p| p.meters.spectra())
    }

    /// The most recent output samples of the left and right channels, for the stereo scope.
    pub fn scope(&self) -> Option<(Vec<f32>, Vec<f32>)> {
        self.pipeline.as_ref().map(|p| p.meters.scope())
    }

    /// The live graph: each stage with the peak it has produced since the last call. Reading it never touches the render thread.
    pub fn graph_status(&self) -> Option<GraphStatus> {
        let p = self.pipeline.as_ref()?;
        Some(GraphStatus {
            stages: p
                .stages
                .iter()
                .enumerate()
                .map(|(i, s)| StageStatus {
                    info: *s,
                    peak: p.stage_peaks.take(i),
                })
                .collect(),
            latency_frames: p.latency_frames,
            sample_rate: p.info.output_rate,
        })
    }

    pub fn status(&mut self) -> Option<Status> {
        let p = self.pipeline.as_mut()?;
        while p.garbage_rx.pop().is_ok() {} // retired chains are dropped here, off the render thread
        let rate = p.info.output_rate as f64;
        let state = match p.shared.state.load(Ordering::Relaxed) {
            PLAYING => PlayState::Playing,
            PAUSED => PlayState::Paused,
            _ => PlayState::Stopped,
        };
        #[cfg(windows)]
        let (device_lost, stream_desc, stream_err) = match &p.stream {
            Some(s) => (
                s.device_lost(),
                Some(
                    format!(
                        "{} | {}{}",
                        s.info.device_name,
                        s.info.stream_format,
                        if s.info.engine_converts {
                            " (engine converts)"
                        } else {
                            ""
                        }
                    ) + &if s.info.low_latency_active {
                        format!(" · low-latency {:.1} ms", s.info.period_ms)
                    } else {
                        format!(" · {:.1} ms period", s.info.period_ms)
                    },
                ),
                s.error(),
            ),
            None => (false, None, None),
        };
        #[cfg(not(windows))]
        let (device_lost, stream_desc, stream_err): (bool, Option<String>, Option<String>) =
            (false, None, None);
        // Two kinds of starvation count here: the decoder not keeping the ring full, and the endpoint finding its buffer empty
        // because the render callback missed a period.
        #[cfg(windows)]
        let endpoint_underruns = p.stream.as_ref().map_or(0, |s| s.underruns());
        #[cfg(not(windows))]
        let endpoint_underruns = 0u32;
        if device_lost && !p.lost_reported {
            p.lost_reported = true;
            self.events.device(DEVICE_LOST);
        }
        let err = p
            .shared
            .error
            .lock()
            .ok()
            .and_then(|e| e.clone())
            .or(stream_err);
        Some(Status {
            state,
            position_secs: p.shared.position_frames.load(Ordering::Relaxed) as f64 / rate,
            duration_secs: p.duration_secs(),
            buffered_ms: p.shared.buffered_samples.load(Ordering::Relaxed) as f64
                / p.info.source.channels as f64
                / rate
                * 1000.0,
            underruns: p
                .shared
                .underruns
                .load(Ordering::Relaxed)
                .saturating_add(endpoint_underruns),
            finished: p.shared.finished.load(Ordering::Acquire),
            device_lost,
            peaks: p.meters.take_peaks(),
            input_peak: p.meters.take_input_peak(),
            clipped_samples: p.meters.clipped_samples(),
            gain_reduction_db: p.meters.take_gain_reduction_db(),
            compressor_reduction_db: p.meters.take_compressor_reduction_db(),
            rms: p.meters.take_rms(),
            error: err,
            latency_frames: p.latency_frames,
            stream: stream_desc,
            orbit_phase: p.meters.phase(),
        })
    }

    /// Which moment of the source is being heard, and when: the position in seconds and the performance-counter time (100 ns
    /// units) at which the device played it. Reads the device's own clock, so everything still buffered on the way out is
    /// left out. None until the device has reported a position.
    #[cfg(windows)]
    pub fn heard(&self) -> Option<(f64, u64)> {
        let p = self.pipeline.as_ref()?;
        let s = p.stream.as_ref()?;
        // the position and the count of frames handed out move together once a block: read them from the same block
        for _ in 0..8 {
            let before = s.frames_rendered();
            let position = p.shared.position_frames.load(Ordering::Acquire);
            let clock = s.clock()?;
            if s.frames_rendered() == before {
                let rate = p.info.output_rate as f64;
                let waiting = clock.latency_ms / 1000.0 + p.latency_frames as f64 / rate;
                return Some((position as f64 / rate - waiting, clock.qpc_100ns));
            }
        }
        None
    }

    /// A copy of what goes out from now on, for as long as it is held. None when nothing is loaded.
    pub fn tap(&self) -> Option<Tap> {
        let p = self.pipeline.as_ref()?;
        let device = match &self.sink {
            SinkKind::Device(d) => d.clone(),
            SinkKind::Manual { .. } => None,
        };
        Some(Tap::new(
            p.tap.clone(),
            p.info.output_rate,
            p.latency_frames,
            device,
        ))
    }

    /// Drive the render core by hand (Manual sink only). `out` must be `frames * out_channels`.
    pub fn render_manual(&mut self, out: &mut [f32]) -> Result<(), String> {
        let p = self.pipeline.as_mut().ok_or("no track loaded")?;
        let core = p
            .manual_core
            .as_mut()
            .ok_or("render_manual needs a Manual sink")?;
        core.render(out);
        Ok(())
    }

    pub fn output_channels(&self) -> usize {
        self.rendered.channel_count()
    }
}
