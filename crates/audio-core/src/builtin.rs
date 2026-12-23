//! The node kinds the executor knows out of the box, and the `GraphBuilder` helpers that create them.
//!
//! | kind | ports | what it does |
//! |---|---|---|
//! | `input`, `output` | one audio out / in | the graph's edges: the host's blocks go in and come out here |
//! | `gain` | any | a gain in dB, applied at once (automation supplies the smoothing) |
//! | `smoothed_gain` | any | the same with the engine's 20 ms one-pole smoothing |
//! | `sum`, `bus` | any | the connections into the input are summed; optional headroom, optional 1/N scaling |
//! | `convert` | layout A to layout B | the only way to change a layout: mono to stereo (copy), stereo to mono (mean), 5.1/7.1 to stereo (the engine's fold-down) |
//! | `delay` | any | a fixed delay; reports it as latency, so the graph aligns around it |
//! | `eq`, `fx`, `limiter` | any | the engine's parametric EQ, effects rack and true-peak limiter, unchanged |
//!
//! Spatial modes (orbit, upmix, HRTF) are not nodes yet: they stay in the serial `audio-graph` engine, which remains the
//! reference the new executor is compared against. Custom kinds and per-node overrides go through `BuiltinFactory`.

use crate::automation::ParamSpec;
use crate::exec::{DelayLine, NodeCtx, Processor, ProcessorFactory, KIND_INPUT, KIND_OUTPUT};
use crate::{GraphBuilder, GraphError, LatencySamples, NodeId, PortFormat, PortSpec};
use audio_dsp::fx::{FxChain, FxSettings};
use audio_dsp::{db_to_lin, BandKind, EqBand, Limiter, ParametricEq, Smoothed, MAX_EQ_BANDS};
use audio_types::{ChannelLayout, SpeakerPosition};
use std::collections::BTreeMap;
use std::sync::Arc;

const ANY: PortFormat = PortFormat::Any;

fn any_port(name: &str) -> Vec<PortSpec> {
    vec![PortSpec::new(name, ANY)]
}

impl GraphBuilder {
    /// A graph input carrying `format` (a concrete layout or channel count).
    pub fn add_input(&mut self, format: PortFormat) -> Result<NodeId, GraphError> {
        self.add_node(
            KIND_INPUT,
            vec![],
            vec![PortSpec::new("out", format)],
            LatencySamples(0),
        )
    }

    pub fn add_output(&mut self, format: PortFormat) -> Result<NodeId, GraphError> {
        self.add_node(
            KIND_OUTPUT,
            vec![PortSpec::new("in", format)],
            vec![],
            LatencySamples(0),
        )
    }

    fn add_any(&mut self, kind: &str, latency: u32, args: Vec<f32>) -> Result<NodeId, GraphError> {
        let id = self.add_node(
            kind,
            any_port("in"),
            any_port("out"),
            LatencySamples(latency),
        )?;
        self.node_mut(id)?.args = args;
        Ok(id)
    }

    pub fn add_gain(&mut self, gain_db: f32) -> Result<NodeId, GraphError> {
        self.add_any("gain", 0, vec![gain_db])
    }

    pub fn add_smoothed_gain(&mut self, gain_db: f32) -> Result<NodeId, GraphError> {
        self.add_any("smoothed_gain", 0, vec![gain_db])
    }

    /// A summing node. `headroom_db` is taken off the sum; `normalize` also divides by the number of connections.
    pub fn add_sum(&mut self, headroom_db: f32, normalize: bool) -> Result<NodeId, GraphError> {
        self.add_any("sum", 0, vec![headroom_db, normalize as u8 as f32])
    }

    /// A bus: a summing node that several sources, sends and returns meet at. Its fader (`gain_db`), mute and solo are
    /// the bus's own.
    pub fn add_bus(&mut self, headroom_db: f32, normalize: bool) -> Result<NodeId, GraphError> {
        self.add_any("bus", 0, vec![headroom_db, normalize as u8 as f32])
    }

    pub fn add_delay(&mut self, frames: u32) -> Result<NodeId, GraphError> {
        if frames == 0 {
            return Err(GraphError::BadConfig(
                "a delay node needs at least one frame".into(),
            ));
        }
        self.add_any("delay", frames, vec![frames as f32])
    }

    /// An explicit channel-layout conversion. Fails if no conversion is defined between the two layouts.
    pub fn add_convert(
        &mut self,
        from: ChannelLayout,
        to: ChannelLayout,
    ) -> Result<NodeId, GraphError> {
        if convert_matrix(from, to).is_none() {
            return Err(GraphError::BadConfig(format!(
                "no conversion is defined from {from} to {to}"
            )));
        }
        self.add_node(
            "convert",
            vec![PortSpec::new("in", PortFormat::Layout(from))],
            vec![PortSpec::new("out", PortFormat::Layout(to))],
            LatencySamples(0),
        )
    }

    /// The engine's parametric EQ; `bands` are its initial bands.
    pub fn add_eq(&mut self, bands: &[EqBand]) -> Result<NodeId, GraphError> {
        let args = bands
            .iter()
            .take(MAX_EQ_BANDS)
            .flat_map(|b| {
                let k = match b.kind {
                    BandKind::Peaking => 0.0,
                    BandKind::LowShelf => 1.0,
                    BandKind::HighShelf => 2.0,
                    BandKind::BandPass => 3.0,
                };
                [k, b.freq as f32, b.gain_db as f32, b.q as f32]
            })
            .collect();
        self.add_any("eq", 0, args)
    }

    /// The effects rack. Its settings come from the factory (`BuiltinFactory::with_fx`); the default is all off.
    pub fn add_fx(&mut self) -> Result<NodeId, GraphError> {
        self.add_any("fx", 0, vec![])
    }

    /// The true-peak limiter, with its lookahead reported as latency.
    pub fn add_limiter(&mut self, sample_rate: u32, ceiling_db: f32) -> Result<NodeId, GraphError> {
        let latency = Limiter::new(
            sample_rate,
            1,
            -1.0,
            LIMITER_LOOKAHEAD_MS,
            LIMITER_RELEASE_MS,
        )
        .latency_frames() as u32;
        self.add_any("limiter", latency, vec![ceiling_db])
    }
}

const LIMITER_LOOKAHEAD_MS: f64 = 1.5;
const LIMITER_RELEASE_MS: f64 = 80.0;

// ------------------------------------------------------------------------------------------ conversion

/// Row-major matrix `[to][from]` of the conversion, if one is defined.
// 0.7071 is the serial engine's own literal (not 1/sqrt 2); the fold-down must weigh channels exactly as it does.
#[allow(clippy::approx_constant)]
pub fn convert_matrix(from: ChannelLayout, to: ChannelLayout) -> Option<Vec<f32>> {
    use ChannelLayout::*;
    match (from, to) {
        (Mono, Stereo) => Some(vec![1.0, 1.0]),
        (Stereo, Mono) => Some(vec![0.5, 0.5]),
        (f, Stereo) if f.channel_count() > 2 => {
            // the serial engine's fold-down weights; for 5.1 the normalisation below is exactly its own
            let norm = 1.0;
            let n = f.channel_count();
            let mut m = vec![0.0f32; 2 * n];
            for (c, p) in f.positions().iter().enumerate() {
                use SpeakerPosition::*;
                match p {
                    FrontLeft | FrontLeftOfCenter => m[c] = norm,
                    FrontRight | FrontRightOfCenter => m[n + c] = norm,
                    FrontCenter => {
                        m[c] = 0.7071 * norm;
                        m[n + c] = 0.7071 * norm;
                    }
                    BackLeft | SideLeft | TopFrontLeft | TopBackLeft => m[c] = 0.7071 * norm,
                    BackRight | SideRight | TopFrontRight | TopBackRight => {
                        m[n + c] = 0.7071 * norm
                    }
                    Lfe => {}
                }
            }
            // each output row sums to one, so a full-scale signal on every channel cannot exceed full scale
            for row in m.chunks_exact_mut(n) {
                let total: f32 = row.iter().sum();
                if total > 0.0 {
                    row.iter_mut().for_each(|w| *w /= total);
                }
            }
            Some(m)
        }
        _ => None,
    }
}

struct ConvertProc {
    inc: usize,
    outc: usize,
    m: Vec<f32>,
}

impl Processor for ConvertProc {
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], frames: usize) {
        let (inc, outc) = (self.inc, self.outc);
        for f in 0..frames {
            let src = &ins[0][f * inc..(f + 1) * inc];
            for o in 0..outc {
                let row = &self.m[o * inc..(o + 1) * inc];
                let mut acc = 0.0f32;
                for (s, w) in src.iter().zip(row) {
                    acc += s * w;
                }
                outs[0][f * outc + o] = acc;
            }
        }
    }
}

// ------------------------------------------------------------------------------------------ simple nodes

const GAIN_SPECS: [ParamSpec; 1] = [ParamSpec {
    id: 0,
    name: "gain (dB)",
    min: -120.0,
    max: 24.0,
    default: 0.0,
}];

struct GainProc {
    g: f32,
}

impl Processor for GainProc {
    fn params(&self) -> &'static [ParamSpec] {
        &GAIN_SPECS
    }
    fn set_param(&mut self, _id: u16, v: f32) {
        self.g = if v <= -120.0 {
            0.0
        } else {
            db_to_lin(v as f64) as f32
        };
    }
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], frames: usize) {
        let n = frames * (ins[0].len() / frames.max(1));
        if self.g == 1.0 {
            outs[0][..n].copy_from_slice(&ins[0][..n]);
        } else {
            for (o, i) in outs[0][..n].iter_mut().zip(&ins[0][..n]) {
                *o = *i * self.g;
            }
        }
    }
}

struct SmoothedGainProc {
    g: Smoothed,
    ch: usize,
}

impl Processor for SmoothedGainProc {
    fn params(&self) -> &'static [ParamSpec] {
        &GAIN_SPECS
    }
    fn set_param(&mut self, _id: u16, v: f32) {
        self.g.target = db_to_lin(v as f64);
    }
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], frames: usize) {
        let n = frames * self.ch;
        outs[0][..n].copy_from_slice(&ins[0][..n]);
        if !self.g.is_settled() || self.g.current != 1.0 {
            for frame in outs[0][..n].chunks_exact_mut(self.ch) {
                let g = self.g.next() as f32;
                for s in frame {
                    *s *= g;
                }
            }
        }
    }
}

const TRIM_SPECS: [ParamSpec; 1] = [ParamSpec {
    id: 0,
    name: "trim (dB)",
    min: -60.0,
    max: 24.0,
    default: 0.0,
}];

struct SumProc {
    base: f32,
    trim: f32,
}

impl Processor for SumProc {
    fn params(&self) -> &'static [ParamSpec] {
        &TRIM_SPECS
    }
    fn set_param(&mut self, _id: u16, v: f32) {
        self.trim = db_to_lin(v as f64) as f32;
    }
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], frames: usize) {
        let n = frames * (ins[0].len() / frames.max(1));
        let g = self.base * self.trim;
        if g == 1.0 {
            outs[0][..n].copy_from_slice(&ins[0][..n]);
        } else {
            for (o, i) in outs[0][..n].iter_mut().zip(&ins[0][..n]) {
                *o = *i * g;
            }
        }
    }
}

struct DelayProc {
    d: DelayLine,
    frames: u32,
}

impl Processor for DelayProc {
    fn latency(&self) -> u32 {
        self.frames
    }
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], frames: usize) {
        let n = frames * (ins[0].len() / frames.max(1));
        outs[0][..n].copy_from_slice(&ins[0][..n]);
        self.d.process(&mut outs[0][..n]);
    }
    fn reset(&mut self) {
        self.d.clear();
    }
}

// ------------------------------------------------------------------------------------------ adapters over the engine's DSP

const fn eq_specs() -> [ParamSpec; MAX_EQ_BANDS * 3 + 1] {
    let blank = ParamSpec {
        id: 0,
        name: "",
        min: 0.0,
        max: 0.0,
        default: 0.0,
    };
    let mut a = [blank; MAX_EQ_BANDS * 3 + 1];
    let mut i = 0;
    while i < MAX_EQ_BANDS {
        a[i * 3] = ParamSpec {
            id: (i * 4) as u16,
            name: "band frequency (Hz)",
            min: 10.0,
            max: 24000.0,
            default: 1000.0,
        };
        a[i * 3 + 1] = ParamSpec {
            id: (i * 4 + 1) as u16,
            name: "band gain (dB)",
            min: -24.0,
            max: 24.0,
            default: 0.0,
        };
        a[i * 3 + 2] = ParamSpec {
            id: (i * 4 + 2) as u16,
            name: "band Q",
            min: 0.1,
            max: 18.0,
            default: 1.0,
        };
        i += 1;
    }
    a[MAX_EQ_BANDS * 3] = ParamSpec {
        id: EQ_COUNT_PARAM,
        name: "active band count",
        min: 0.0,
        max: MAX_EQ_BANDS as f32,
        default: 0.0,
    };
    a
}

/// Parameter id of the EQ's band count. Band `b` uses ids `4b` (frequency), `4b+1` (gain), `4b+2` (Q).
pub const EQ_COUNT_PARAM: u16 = (MAX_EQ_BANDS * 4) as u16;
static EQ_SPECS: [ParamSpec; MAX_EQ_BANDS * 3 + 1] = eq_specs();

pub struct EqProc {
    eq: ParametricEq,
    bands: [EqBand; MAX_EQ_BANDS],
    count: usize,
    ch: usize,
}

impl EqProc {
    pub fn new(sample_rate: u32, channels: usize, initial: &[EqBand]) -> Self {
        let mut s = Self {
            eq: ParametricEq::new(sample_rate, channels),
            bands: [EqBand {
                kind: BandKind::Peaking,
                freq: 1000.0,
                gain_db: 0.0,
                q: 1.0,
            }; MAX_EQ_BANDS],
            count: initial.len().min(MAX_EQ_BANDS),
            ch: channels,
        };
        s.bands[..s.count].copy_from_slice(&initial[..s.count]);
        s.eq.set_bands(&s.bands[..s.count]);
        s
    }
}

impl Processor for EqProc {
    fn params(&self) -> &'static [ParamSpec] {
        &EQ_SPECS
    }
    fn set_param(&mut self, id: u16, v: f32) {
        if id == EQ_COUNT_PARAM {
            self.count = (v.round() as usize).min(MAX_EQ_BANDS);
        } else {
            let (b, field) = ((id / 4) as usize, id % 4);
            match field {
                0 => self.bands[b].freq = v as f64,
                1 => self.bands[b].gain_db = v as f64,
                2 => self.bands[b].q = v as f64,
                _ => {}
            }
        }
        self.eq.set_bands(&self.bands[..self.count]);
    }
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], frames: usize) {
        let n = frames * self.ch;
        outs[0][..n].copy_from_slice(&ins[0][..n]);
        self.eq.process(&mut outs[0][..n]);
    }
    fn reset(&mut self) {
        self.eq.reset();
    }
}

pub struct FxProc {
    fx: FxChain,
    ch: usize,
}

impl FxProc {
    pub fn new(
        sample_rate: u32,
        channels: usize,
        max_frames: usize,
        settings: &FxSettings,
    ) -> Self {
        let mut fx = FxChain::new(sample_rate, channels, max_frames);
        fx.set(settings);
        Self { fx, ch: channels }
    }
}

impl Processor for FxProc {
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], frames: usize) {
        let n = frames * self.ch;
        outs[0][..n].copy_from_slice(&ins[0][..n]);
        self.fx.process(&mut outs[0][..n]);
    }
    fn reset(&mut self) {
        self.fx.reset();
    }
}

const LIMITER_SPECS: [ParamSpec; 2] = [
    ParamSpec {
        id: 0,
        name: "ceiling (dBTP)",
        min: -24.0,
        max: 0.0,
        default: -1.0,
    },
    ParamSpec {
        id: 1,
        name: "enabled",
        min: 0.0,
        max: 1.0,
        default: 1.0,
    },
];

pub struct LimiterProc {
    l: Limiter,
    ch: usize,
    latency: u32,
}

impl LimiterProc {
    pub fn new(sample_rate: u32, channels: usize, ceiling_db: f64) -> Self {
        let l = Limiter::new(
            sample_rate,
            channels,
            ceiling_db,
            LIMITER_LOOKAHEAD_MS,
            LIMITER_RELEASE_MS,
        );
        let latency = l.latency_frames() as u32;
        Self {
            l,
            ch: channels,
            latency,
        }
    }
}

impl Processor for LimiterProc {
    fn latency(&self) -> u32 {
        self.latency
    }
    fn params(&self) -> &'static [ParamSpec] {
        &LIMITER_SPECS
    }
    fn set_param(&mut self, id: u16, v: f32) {
        match id {
            0 => self.l.set_ceiling_db(v as f64),
            _ => self.l.set_enabled(v >= 0.5),
        }
    }
    fn process(&mut self, ins: &[&[f32]], outs: &mut [&mut [f32]], frames: usize) {
        let n = frames * self.ch;
        outs[0][..n].copy_from_slice(&ins[0][..n]);
        self.l.process(&mut outs[0][..n]);
    }
    fn reset(&mut self) {
        self.l.reset();
    }
}

// ------------------------------------------------------------------------------------------ factory

type Make = Arc<dyn Fn(&NodeCtx<'_>) -> Result<Box<dyn Processor>, String> + Send + Sync>;

/// Builds the processors for the built-in kinds. Add your own kinds with `with_kind`, or replace one node's processor
/// (for settings that do not fit in `NodeDesc::args`, such as the effects rack) with `with_node`.
#[derive(Clone, Default)]
pub struct BuiltinFactory {
    kinds: BTreeMap<String, Make>,
    nodes: BTreeMap<NodeId, Make>,
}

impl BuiltinFactory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_kind(
        mut self,
        kind: &str,
        make: impl Fn(&NodeCtx<'_>) -> Result<Box<dyn Processor>, String> + Send + Sync + 'static,
    ) -> Self {
        self.kinds.insert(kind.to_string(), Arc::new(make));
        self
    }

    pub fn with_node(
        mut self,
        id: NodeId,
        make: impl Fn(&NodeCtx<'_>) -> Result<Box<dyn Processor>, String> + Send + Sync + 'static,
    ) -> Self {
        self.nodes.insert(id, Arc::new(make));
        self
    }

    /// The effects rack of node `id` starts with `settings`.
    pub fn with_fx(self, id: NodeId, settings: FxSettings) -> Self {
        self.with_node(id, move |c| {
            Ok(Box::new(FxProc::new(
                c.config.sample_rate,
                c.in_channels[0],
                c.config.max_block_frames,
                &settings,
            )))
        })
    }
}

fn arg(c: &NodeCtx<'_>, i: usize, default: f32) -> f32 {
    c.desc.args.get(i).copied().unwrap_or(default)
}

impl ProcessorFactory for BuiltinFactory {
    fn create(&self, c: &NodeCtx<'_>) -> Result<Box<dyn Processor>, String> {
        if let Some(m) = self.nodes.get(&c.desc.id) {
            return m(c);
        }
        if let Some(m) = self.kinds.get(&c.desc.kind) {
            return m(c);
        }
        let sr = c.config.sample_rate;
        Ok(match c.desc.kind.as_str() {
            "gain" => {
                let db = arg(c, 0, 0.0);
                Box::new(GainProc {
                    g: if db <= -120.0 {
                        0.0
                    } else {
                        db_to_lin(db as f64) as f32
                    },
                })
            }
            "smoothed_gain" => {
                let mut g = Smoothed::new(1.0, sr, 0.02);
                g.target = db_to_lin(arg(c, 0, 0.0) as f64);
                Box::new(SmoothedGainProc {
                    g,
                    ch: c.in_channels[0],
                })
            }
            "sum" | "bus" => {
                let headroom = db_to_lin(arg(c, 0, 0.0) as f64) as f32;
                let norm = if arg(c, 1, 0.0) >= 0.5 {
                    1.0 / c.fan_in.first().copied().unwrap_or(1).max(1) as f32
                } else {
                    1.0
                };
                Box::new(SumProc {
                    base: headroom * norm,
                    trim: 1.0,
                })
            }
            "convert" => {
                let (inc, outc) = (c.in_channels[0], c.out_channels[0]);
                let (PortFormat::Layout(from), PortFormat::Layout(to)) =
                    (c.desc.inputs[0].format, c.desc.outputs[0].format)
                else {
                    return Err("a convert node needs standard layouts on both ports".into());
                };
                let m = convert_matrix(from, to)
                    .ok_or_else(|| format!("no conversion is defined from {from} to {to}"))?;
                Box::new(ConvertProc { inc, outc, m })
            }
            "delay" => {
                let frames = arg(c, 0, 0.0) as u32;
                if frames == 0 {
                    return Err("a delay needs at least one frame".into());
                }
                Box::new(DelayProc {
                    d: DelayLine::new(frames as usize, c.in_channels[0]),
                    frames,
                })
            }
            "eq" => {
                let bands: Vec<EqBand> = c
                    .desc
                    .args
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|a| EqBand {
                        kind: match a[0] as i32 {
                            1 => BandKind::LowShelf,
                            2 => BandKind::HighShelf,
                            3 => BandKind::BandPass,
                            _ => BandKind::Peaking,
                        },
                        freq: a[1] as f64,
                        gain_db: a[2] as f64,
                        q: a[3] as f64,
                    })
                    .collect();
                Box::new(EqProc::new(sr, c.in_channels[0], &bands))
            }
            "fx" => Box::new(FxProc::new(
                sr,
                c.in_channels[0],
                c.config.max_block_frames,
                &FxSettings::OFF,
            )),
            "limiter" => Box::new(LimiterProc::new(
                sr,
                c.in_channels[0],
                arg(c, 0, -1.0) as f64,
            )),
            other => {
                return Err(format!(
                    "no processor is registered for node kind '{other}'"
                ))
            }
        })
    }
}
