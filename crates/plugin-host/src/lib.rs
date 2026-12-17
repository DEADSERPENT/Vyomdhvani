//! A plugin host: the contract plugins implement and everything the host does around them.
//!
//! What exists: the `Plugin` trait (parameters with ranges, latency, in-place processing), a `Host` that runs a
//! chain with click-free bypass, latency reporting and sample-exact automation (blocks are split at event
//! frames), save and restore of plugin state with reporting of plugins that are missing, a registry of built-in
//! plugins, and safe discovery of plugin files on disk.
//!
//! What does not: loading third-party CLAP or VST3 binaries. That means running unknown native code inside the
//! audio process, which needs a sandbox and an approval step that are not built. `load_external` therefore
//! refuses, and says why, instead of pretending. Discovery only reads file names and sizes.

use audio_core::{AutomationKind, AutomationLane, LatencySamples, ProcessConfig};
use audio_dsp::fx::{CompSettings, Compressor};
use audio_dsp::Smoothed;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

// ------------------------------------------------------------------------------------------ the contract

#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    pub id: u32,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
}

impl ParamInfo {
    pub fn clamp(&self, v: f32) -> f32 {
        v.clamp(self.min, self.max)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginDescriptor {
    pub id: &'static str,
    pub name: &'static str,
    pub vendor: &'static str,
    pub version: &'static str,
    pub params: Vec<ParamInfo>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PluginError {
    Unknown(String),
    NotActivated,
    BadConfig(String),
    /// Hosting a plugin binary from disk is not available; the string says why.
    ExternalHostingUnavailable(String),
    Untrusted(String),
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(id) => write!(f, "no plugin '{id}' is available"),
            Self::NotActivated => f.write_str("the plugin has not been activated"),
            Self::BadConfig(s) | Self::ExternalHostingUnavailable(s) | Self::Untrusted(s) => {
                f.write_str(s)
            }
        }
    }
}
impl std::error::Error for PluginError {}

pub trait Plugin: Send {
    fn descriptor(&self) -> PluginDescriptor;
    /// Prepare for processing at this configuration. Allocation is allowed here and nowhere in `process`.
    fn activate(&mut self, config: &ProcessConfig) -> Result<(), PluginError>;
    /// Process interleaved audio in place. Must not allocate, lock or block.
    fn process(&mut self, interleaved: &mut [f32]);
    fn latency(&self) -> LatencySamples {
        LatencySamples(0)
    }
    /// Returns false for an unknown parameter or a non-finite value; values are clamped to the parameter's range.
    fn set_param(&mut self, id: u32, value: f32) -> bool;
    fn get_param(&self, id: u32) -> Option<f32>;
    fn reset(&mut self);
}

// ------------------------------------------------------------------------------------------ built-in plugins

pub mod builtin {
    use super::*;

    pub const GAIN_ID: &str = "vyomdhvani.gain";
    pub const COMPRESSOR_ID: &str = "vyomdhvani.compressor";

    /// A smoothed gain. Parameter 0 is the gain in dB.
    pub struct Gain {
        db: f32,
        gain: Smoothed,
        channels: usize,
        active: bool,
    }

    impl Gain {
        pub fn new() -> Self {
            Self {
                db: 0.0,
                gain: Smoothed::new(1.0, 48000, 0.005),
                channels: 2,
                active: false,
            }
        }
    }

    impl Default for Gain {
        fn default() -> Self {
            Self::new()
        }
    }

    const GAIN_PARAM: ParamInfo = ParamInfo {
        id: 0,
        name: "Gain",
        min: -60.0,
        max: 24.0,
        default: 0.0,
        unit: "dB",
    };

    impl Plugin for Gain {
        fn descriptor(&self) -> PluginDescriptor {
            PluginDescriptor {
                id: GAIN_ID,
                name: "Gain",
                vendor: "Deadserpent Studios",
                version: "1.0",
                params: vec![GAIN_PARAM],
            }
        }
        fn activate(&mut self, c: &ProcessConfig) -> Result<(), PluginError> {
            c.validate()
                .map_err(|e| PluginError::BadConfig(e.to_string()))?;
            self.channels = c.channels;
            let lin = 10f64.powf(self.db as f64 / 20.0);
            self.gain = Smoothed::new(lin, c.sample_rate, 0.005);
            self.active = true;
            Ok(())
        }
        fn process(&mut self, buf: &mut [f32]) {
            if !self.active {
                return;
            }
            for frame in buf.chunks_exact_mut(self.channels) {
                let g = self.gain.next() as f32;
                for s in frame {
                    *s *= g;
                }
            }
        }
        fn set_param(&mut self, id: u32, v: f32) -> bool {
            if id != 0 || !v.is_finite() {
                return false;
            }
            self.db = GAIN_PARAM.clamp(v);
            self.gain.target = 10f64.powf(self.db as f64 / 20.0);
            true
        }
        fn get_param(&self, id: u32) -> Option<f32> {
            (id == 0).then_some(self.db)
        }
        fn reset(&mut self) {
            self.gain.current = self.gain.target;
        }
    }

    /// The effects rack's compressor as a plugin. Parameters: 0 threshold dB, 1 ratio, 2 attack ms, 3 release ms,
    /// 4 knee dB, 5 make-up dB.
    pub struct CompressorPlugin {
        c: Option<Compressor>,
        s: CompSettings,
        active: bool,
    }

    const COMP_PARAMS: [ParamInfo; 6] = [
        ParamInfo {
            id: 0,
            name: "Threshold",
            min: -60.0,
            max: 0.0,
            default: -18.0,
            unit: "dB",
        },
        ParamInfo {
            id: 1,
            name: "Ratio",
            min: 1.0,
            max: 20.0,
            default: 3.0,
            unit: ":1",
        },
        ParamInfo {
            id: 2,
            name: "Attack",
            min: 0.1,
            max: 200.0,
            default: 10.0,
            unit: "ms",
        },
        ParamInfo {
            id: 3,
            name: "Release",
            min: 5.0,
            max: 2000.0,
            default: 120.0,
            unit: "ms",
        },
        ParamInfo {
            id: 4,
            name: "Knee",
            min: 0.0,
            max: 24.0,
            default: 6.0,
            unit: "dB",
        },
        ParamInfo {
            id: 5,
            name: "Make-up",
            min: 0.0,
            max: 24.0,
            default: 0.0,
            unit: "dB",
        },
    ];

    impl CompressorPlugin {
        pub fn new() -> Self {
            Self {
                c: None,
                s: CompSettings {
                    enabled: true,
                    threshold_db: -18.0,
                    ratio: 3.0,
                    attack_ms: 10.0,
                    release_ms: 120.0,
                    knee_db: 6.0,
                    makeup_db: 0.0,
                },
                active: false,
            }
        }
    }

    impl Default for CompressorPlugin {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Plugin for CompressorPlugin {
        fn descriptor(&self) -> PluginDescriptor {
            PluginDescriptor {
                id: COMPRESSOR_ID,
                name: "Compressor",
                vendor: "Deadserpent Studios",
                version: "1.0",
                params: COMP_PARAMS.to_vec(),
            }
        }
        fn activate(&mut self, c: &ProcessConfig) -> Result<(), PluginError> {
            c.validate()
                .map_err(|e| PluginError::BadConfig(e.to_string()))?;
            let mut comp = Compressor::new(c.sample_rate, c.channels);
            comp.set(&self.s);
            self.c = Some(comp);
            self.active = true;
            Ok(())
        }
        fn process(&mut self, buf: &mut [f32]) {
            if let (true, Some(c)) = (self.active, self.c.as_mut()) {
                c.process_block(buf);
            }
        }
        fn set_param(&mut self, id: u32, v: f32) -> bool {
            let Some(p) = COMP_PARAMS.iter().find(|p| p.id == id) else {
                return false;
            };
            if !v.is_finite() {
                return false;
            }
            let v = p.clamp(v);
            match id {
                0 => self.s.threshold_db = v,
                1 => self.s.ratio = v,
                2 => self.s.attack_ms = v,
                3 => self.s.release_ms = v,
                4 => self.s.knee_db = v,
                _ => self.s.makeup_db = v,
            }
            if let Some(c) = self.c.as_mut() {
                c.set(&self.s);
            }
            true
        }
        fn get_param(&self, id: u32) -> Option<f32> {
            Some(match id {
                0 => self.s.threshold_db,
                1 => self.s.ratio,
                2 => self.s.attack_ms,
                3 => self.s.release_ms,
                4 => self.s.knee_db,
                5 => self.s.makeup_db,
                _ => return None,
            })
        }
        fn reset(&mut self) {
            if let Some(c) = self.c.as_mut() {
                c.reset_state();
            }
        }
    }
}

// ------------------------------------------------------------------------------------------ registry

type Factory = fn() -> Box<dyn Plugin>;

pub struct Registry {
    factories: BTreeMap<&'static str, Factory>,
}

impl Registry {
    pub fn builtin() -> Self {
        let mut factories: BTreeMap<&'static str, Factory> = BTreeMap::new();
        factories.insert(builtin::GAIN_ID, || Box::new(builtin::Gain::new()));
        factories.insert(builtin::COMPRESSOR_ID, || {
            Box::new(builtin::CompressorPlugin::new())
        });
        Self { factories }
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.factories.keys().copied().collect()
    }

    pub fn create(&self, id: &str) -> Result<Box<dyn Plugin>, PluginError> {
        self.factories
            .get(id)
            .map(|f| f())
            .ok_or_else(|| PluginError::Unknown(id.to_string()))
    }
}

// ------------------------------------------------------------------------------------------ the host

struct Slot {
    plugin: Box<dyn Plugin>,
    bypass: bool,
    /// 0 = fully bypassed, 1 = fully on; moves a little each frame so switching never clicks.
    wet: f32,
    scratch: Vec<f32>,
}

pub const BYPASS_FADE_FRAMES: f32 = 240.0;
pub const MAX_PLUGINS: usize = 64;

pub struct Host {
    config: ProcessConfig,
    slots: Vec<Slot>,
}

impl Host {
    pub fn new(config: ProcessConfig) -> Result<Self, PluginError> {
        config
            .validate()
            .map_err(|e| PluginError::BadConfig(e.to_string()))?;
        Ok(Self {
            config,
            slots: Vec::new(),
        })
    }

    /// Add a plugin at the end of the chain and activate it. Returns its position.
    pub fn add(&mut self, mut plugin: Box<dyn Plugin>) -> Result<usize, PluginError> {
        if self.slots.len() >= MAX_PLUGINS {
            return Err(PluginError::BadConfig(format!(
                "a chain holds at most {MAX_PLUGINS} plugins"
            )));
        }
        plugin.activate(&self.config)?;
        self.slots.push(Slot {
            plugin,
            bypass: false,
            wet: 1.0,
            scratch: vec![0.0; self.config.max_block_frames * self.config.channels],
        });
        Ok(self.slots.len() - 1)
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn set_bypass(&mut self, index: usize, bypass: bool) -> bool {
        self.slots
            .get_mut(index)
            .map(|s| s.bypass = bypass)
            .is_some()
    }

    pub fn set_param(&mut self, index: usize, id: u32, value: f32) -> bool {
        self.slots
            .get_mut(index)
            .is_some_and(|s| s.plugin.set_param(id, value))
    }

    pub fn param(&self, index: usize, id: u32) -> Option<f32> {
        self.slots.get(index)?.plugin.get_param(id)
    }

    pub fn descriptor(&self, index: usize) -> Option<PluginDescriptor> {
        self.slots.get(index).map(|s| s.plugin.descriptor())
    }

    /// Latency of the chain: the sum of the latencies of the plugins that are not bypassed.
    pub fn latency(&self) -> LatencySamples {
        LatencySamples(
            self.slots
                .iter()
                .filter(|s| !s.bypass)
                .map(|s| s.plugin.latency().0)
                .sum(),
        )
    }

    /// Process interleaved audio (`config.channels` channels, at most `max_block_frames` frames) through the chain.
    pub fn process(&mut self, buf: &mut [f32]) {
        let ch = self.config.channels;
        let n = buf.len().min(self.config.max_block_frames * ch) / ch * ch;
        let buf = &mut buf[..n];
        for slot in &mut self.slots {
            let target = if slot.bypass { 0.0 } else { 1.0 };
            if slot.wet == 0.0 && target == 0.0 {
                continue;
            }
            if slot.wet == 1.0 && target == 1.0 {
                slot.plugin.process(buf);
                continue;
            }
            // changing state: run the plugin on a copy and cross-fade, so the plugin keeps its state and nothing clicks
            slot.scratch[..n].copy_from_slice(buf);
            slot.plugin.process(&mut slot.scratch[..n]);
            let step = 1.0 / BYPASS_FADE_FRAMES;
            for (f, frame) in buf.chunks_exact_mut(ch).enumerate() {
                slot.wet = if slot.wet < target {
                    (slot.wet + step).min(target)
                } else {
                    (slot.wet - step).max(target)
                };
                for (c, s) in frame.iter_mut().enumerate() {
                    *s += (slot.scratch[f * ch + c] - *s) * slot.wet;
                }
            }
        }
    }

    /// Process a block that starts at `start_frame` on the timeline, applying automation at the exact frame each
    /// event falls on: the block is split there, so a change never lands on a block boundary instead. The event's
    /// `node` is the plugin's position in the chain and `param` its parameter id; a `RampTo` sets the value and
    /// leaves any gliding to the plugin's own smoothing.
    pub fn process_with_automation(
        &mut self,
        buf: &mut [f32],
        start_frame: u64,
        lane: &mut AutomationLane,
    ) {
        let ch = self.config.channels;
        let frames = buf.len() / ch;
        let mut done = 0usize;
        for e in lane
            .due(start_frame, start_frame + frames as u64)
            .iter()
            .copied()
        {
            let at = (e.frame - start_frame) as usize;
            if at > done {
                self.process(&mut buf[done * ch..at * ch]);
                done = at;
            }
            let (AutomationKind::Set(v) | AutomationKind::RampTo { value: v, .. }) = e.kind;
            self.set_param(e.node.0 as usize, e.param as u32, v);
        }
        if done < frames {
            self.process(&mut buf[done * ch..frames * ch]);
        }
    }

    pub fn reset(&mut self) {
        for s in &mut self.slots {
            s.plugin.reset();
        }
    }

    // -------------------------------------------------------------------------------------- state

    /// The chain as data: which plugin sits where, its bypass state and every parameter value.
    pub fn state(&self) -> HostState {
        HostState {
            plugins: self
                .slots
                .iter()
                .map(|s| {
                    let d = s.plugin.descriptor();
                    PluginState {
                        id: d.id.to_string(),
                        bypass: s.bypass,
                        params: d
                            .params
                            .iter()
                            .filter_map(|p| s.plugin.get_param(p.id).map(|v| (p.id, v)))
                            .collect(),
                    }
                })
                .collect(),
        }
    }

    /// Rebuild a chain from saved state. Plugins that are not available are skipped and reported, never silently
    /// dropped; values that are out of range are clamped.
    pub fn restore(
        config: ProcessConfig,
        state: &HostState,
        registry: &Registry,
    ) -> Result<(Host, Vec<MissingPlugin>), PluginError> {
        let mut host = Host::new(config)?;
        let mut missing = Vec::new();
        for (position, ps) in state.plugins.iter().enumerate() {
            match registry.create(&ps.id) {
                Ok(p) => {
                    let i = host.add(p)?;
                    host.set_bypass(i, ps.bypass);
                    for (id, v) in &ps.params {
                        host.set_param(i, *id, *v);
                    }
                    host.slots[i].plugin.reset();
                }
                Err(_) => missing.push(MissingPlugin {
                    position,
                    id: ps.id.clone(),
                }),
            }
        }
        Ok((host, missing))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginState {
    pub id: String,
    pub bypass: bool,
    pub params: Vec<(u32, f32)>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct HostState {
    pub plugins: Vec<PluginState>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MissingPlugin {
    /// Position in the saved chain.
    pub position: usize,
    pub id: String,
}

impl HostState {
    /// Plain-text form (one plugin per line: `id|bypass|param=value,param=value`) for storing in a session.
    pub fn to_text(&self) -> String {
        self.plugins
            .iter()
            .map(|p| {
                format!(
                    "{}|{}|{}",
                    p.id,
                    if p.bypass { 1 } else { 0 },
                    p.params
                        .iter()
                        .map(|(i, v)| format!("{i}={v}"))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Parse `to_text` output. Malformed lines are rejected, not guessed at.
    pub fn from_text(text: &str) -> Result<Self, PluginError> {
        let bad = |l: &str| {
            PluginError::BadConfig(format!(
                "not a plugin state line: '{}'",
                l.chars().take(60).collect::<String>()
            ))
        };
        if text.len() > 1 << 20 {
            return Err(PluginError::BadConfig("plugin state is too large".into()));
        }
        let mut plugins = Vec::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let mut it = line.splitn(3, '|');
            let (id, byp, params) = (
                it.next().ok_or_else(|| bad(line))?,
                it.next().ok_or_else(|| bad(line))?,
                it.next().unwrap_or(""),
            );
            if id.is_empty()
                || id.len() > 120
                || !id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
            {
                return Err(bad(line));
            }
            let bypass = match byp {
                "0" => false,
                "1" => true,
                _ => return Err(bad(line)),
            };
            let mut ps = Vec::new();
            for kv in params.split(',').filter(|s| !s.is_empty()) {
                let (k, v) = kv.split_once('=').ok_or_else(|| bad(line))?;
                let (k, v): (u32, f32) = (
                    k.parse().map_err(|_| bad(line))?,
                    v.parse().map_err(|_| bad(line))?,
                );
                if !v.is_finite() {
                    return Err(bad(line));
                }
                ps.push((k, v));
            }
            if plugins.len() >= MAX_PLUGINS {
                return Err(PluginError::BadConfig(format!(
                    "a chain holds at most {MAX_PLUGINS} plugins"
                )));
            }
            plugins.push(PluginState {
                id: id.to_string(),
                bypass,
                params: ps,
            });
        }
        Ok(Self { plugins })
    }
}

// ------------------------------------------------------------------------------------------ discovery

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalKind {
    Clap,
    Vst3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Discovered {
    pub path: PathBuf,
    pub kind: ExternalKind,
    pub name: String,
    pub bytes: u64,
}

pub const MAX_SCAN_ENTRIES: usize = 5000;

/// Find plugin files directly inside `dir` (one level, and one level of subfolders, as installers lay them out).
/// This reads names and sizes only: nothing is opened, loaded or run. Symbolic links are ignored, so a link
/// cannot point the scan outside the folder it was given.
pub fn scan_directory(dir: &Path) -> Vec<Discovered> {
    let mut found = Vec::new();
    let mut budget = MAX_SCAN_ENTRIES;
    let mut stack = vec![(dir.to_path_buf(), 0u8)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for entry in rd.flatten() {
            if budget == 0 {
                return found;
            }
            budget -= 1;
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            let kind = match path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("clap") => Some(ExternalKind::Clap),
                Some("vst3") => Some(ExternalKind::Vst3),
                _ => None,
            };
            if let Some(kind) = kind {
                let bytes = entry
                    .metadata()
                    .map(|m| if m.is_file() { m.len() } else { 0 })
                    .unwrap_or(0);
                found.push(Discovered {
                    name: path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    path,
                    kind,
                    bytes,
                });
            } else if ft.is_dir() && depth < 1 {
                stack.push((path, depth + 1));
            }
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

/// Loading a third-party plugin binary is not available: it would run unknown native code inside the audio
/// process, and the sandbox and approval step that would make that acceptable are not built.
pub fn load_external(found: &Discovered) -> Result<Box<dyn Plugin>, PluginError> {
    Err(PluginError::ExternalHostingUnavailable(format!(
        "'{}' was found but not loaded. Hosting {} plugins runs third-party native code inside the audio engine, which needs a sandbox and your explicit approval; neither is built yet.",
        found.name,
        match found.kind {
            ExternalKind::Clap => "CLAP",
            ExternalKind::Vst3 => "VST3",
        }
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_core::{AutomationEvent, NodeId};
    use std::f64::consts::PI;

    fn cfg() -> ProcessConfig {
        ProcessConfig::new(48000, 1024, 2)
    }

    fn tone(frames: usize, amp: f32) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let v = amp * (2.0 * PI * 440.0 * i as f64 / 48000.0).sin() as f32;
                [v, v]
            })
            .collect()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    }

    fn scratch_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vyom-plugins-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_chain_runs_in_order_and_parameters_are_clamped_and_validated() {
        let reg = Registry::builtin();
        let mut h = Host::new(cfg()).unwrap();
        let g = h.add(reg.create(builtin::GAIN_ID).unwrap()).unwrap();
        assert!(h.set_param(g, 0, -6.0206));
        assert!(!h.set_param(g, 1, 0.0), "unknown parameter");
        assert!(!h.set_param(g, 0, f32::NAN), "non-finite value");
        assert!(!h.set_param(9, 0, 0.0), "unknown plugin");
        h.set_param(g, 0, 999.0);
        assert_eq!(h.param(g, 0), Some(24.0), "clamped to the range");
        h.set_param(g, 0, -6.0206);
        h.reset(); // jump the smoother to the target so the result is steady
        let mut x = tone(1024, 0.5);
        h.process(&mut x);
        assert!((peak(&x) - 0.25).abs() < 0.01, "peak {}", peak(&x));
        assert_eq!(h.descriptor(g).unwrap().params[0].unit, "dB");
        assert_eq!(h.latency(), LatencySamples(0));
    }

    #[test]
    fn the_compressor_plugin_is_the_racks_compressor() {
        let mut h = Host::new(cfg()).unwrap();
        let i = h
            .add(Registry::builtin().create(builtin::COMPRESSOR_ID).unwrap())
            .unwrap();
        h.set_param(i, 0, -20.0);
        h.set_param(i, 1, 4.0);
        h.set_param(i, 4, 0.0);
        h.set_param(i, 2, 1.0);
        let mut x = tone(48000, 0.5); // -6 dBFS, well over the threshold
        for chunk in x.chunks_mut(2048) {
            h.process(chunk);
        }
        let tail = peak(&x[x.len() - 4800..]);
        assert!(
            tail < 0.2,
            "a 4:1 compressor at -20 dB should bring a -6 dB tone below -14 dB, got {tail}"
        );
        assert!(tail > 0.1);
    }

    #[test]
    fn bypass_is_click_free_keeps_state_and_removes_the_latency_it_reports() {
        struct Delayed(usize);
        impl Plugin for Delayed {
            fn descriptor(&self) -> PluginDescriptor {
                PluginDescriptor {
                    id: "test.delay",
                    name: "t",
                    vendor: "t",
                    version: "1",
                    params: vec![],
                }
            }
            fn activate(&mut self, _: &ProcessConfig) -> Result<(), PluginError> {
                Ok(())
            }
            fn process(&mut self, b: &mut [f32]) {
                b.iter_mut().for_each(|s| *s *= 0.0);
            }
            fn latency(&self) -> LatencySamples {
                LatencySamples(self.0 as u32)
            }
            fn set_param(&mut self, _: u32, _: f32) -> bool {
                false
            }
            fn get_param(&self, _: u32) -> Option<f32> {
                None
            }
            fn reset(&mut self) {}
        }
        let mut h = Host::new(cfg()).unwrap();
        let i = h.add(Box::new(Delayed(100))).unwrap();
        assert_eq!(h.latency(), LatencySamples(100));
        // a plugin that mutes everything, switched on and off while a tone plays: the output must glide, not jump
        let mut signal = tone(1024 * 8, 0.5); // one continuous tone, cut into blocks
        let mut max_step = 0.0f32;
        let mut prev = 0.0f32;
        for (block, chunk) in signal.chunks_mut(2048).enumerate() {
            h.set_bypass(i, block % 2 == 1);
            h.process(chunk);
            for frame in chunk.as_chunks::<2>().0 {
                max_step = max_step.max((frame[0] - prev).abs());
                prev = frame[0];
            }
        }
        assert!(
            max_step < 0.06,
            "largest sample-to-sample jump {max_step}: bypass must not click"
        );
        h.set_bypass(i, true);
        assert_eq!(
            h.latency(),
            LatencySamples(0),
            "a bypassed plugin adds no latency"
        );
        let mut settled = tone(1024, 0.5);
        h.process(&mut settled);
        let mut again = tone(1024, 0.5);
        h.process(&mut again);
        assert_eq!(
            again,
            tone(1024, 0.5),
            "fully bypassed is a bit-exact pass-through"
        );
    }

    #[test]
    fn automation_lands_on_the_exact_frame_not_the_block_boundary() {
        let mut h = Host::new(cfg()).unwrap();
        let g = h
            .add(Registry::builtin().create(builtin::GAIN_ID).unwrap())
            .unwrap();
        // the gain smooths over 5 ms; use a very fast jump to check where it starts: set at frame 300 of a 1024 block
        let mut lane = AutomationLane::new();
        lane.push(AutomationEvent {
            node: NodeId(g as u32),
            param: 0,
            frame: 1300,
            kind: AutomationKind::Set(-60.0),
        });
        let mut x = vec![1.0f32; 2 * 1024];
        h.process_with_automation(&mut x, 1024, &mut lane); // covers frames 1024..2048; the event is at offset 276
        let first_change = x
            .as_chunks::<2>()
            .0
            .iter()
            .position(|f| f[0] < 0.9999)
            .unwrap();
        assert!(
            (276..284).contains(&first_change),
            "the gain starts moving at frame {first_change}, expected 276"
        );
        let end = x[2 * 1023];
        assert!(
            end < 0.08 && end < x[2 * 400],
            "and keeps falling toward -60 dB (5 ms smoothing): {end}"
        );
        assert!(
            x.as_chunks::<2>()
                .0
                .iter()
                .skip(first_change)
                .collect::<Vec<_>>()
                .windows(2)
                .all(|w| w[1][0] <= w[0][0] + 1e-7),
            "monotonic fall, no overshoot"
        );
        // an event for a plugin that does not exist is ignored, not a crash
        let mut lane = AutomationLane::new();
        lane.push(AutomationEvent {
            node: NodeId(40),
            param: 0,
            frame: 5,
            kind: AutomationKind::Set(1.0),
        });
        h.process_with_automation(&mut vec![0.0; 64], 0, &mut lane);
    }

    #[test]
    fn state_round_trips_through_text_and_reports_missing_plugins() {
        let reg = Registry::builtin();
        let mut h = Host::new(cfg()).unwrap();
        let g = h.add(reg.create(builtin::GAIN_ID).unwrap()).unwrap();
        let c = h.add(reg.create(builtin::COMPRESSOR_ID).unwrap()).unwrap();
        h.set_param(g, 0, -3.5);
        h.set_param(c, 0, -30.0);
        h.set_bypass(c, true);
        let text = h.state().to_text();
        assert_eq!(HostState::from_text(&text).unwrap(), h.state());
        let (back, missing) =
            Host::restore(cfg(), &HostState::from_text(&text).unwrap(), &reg).unwrap();
        assert!(missing.is_empty());
        assert_eq!(
            (back.param(0, 0), back.param(1, 0)),
            (Some(-3.5), Some(-30.0))
        );
        assert_eq!(back.state(), h.state());
        // a saved chain that names a plugin we do not have
        let with_unknown = format!("{text}\nthirdparty.reverb|0|0=0.5");
        let (restored, missing) =
            Host::restore(cfg(), &HostState::from_text(&with_unknown).unwrap(), &reg).unwrap();
        assert_eq!(restored.len(), 2);
        assert_eq!(
            missing,
            vec![MissingPlugin {
                position: 2,
                id: "thirdparty.reverb".into()
            }]
        );
    }

    #[test]
    fn hostile_state_text_is_rejected() {
        for bad in [
            "no-pipes",
            "id|2|",
            "id|0|1",
            "id|0|a=1",
            "id|0|1=NaN",
            "../evil|0|",
            "bad id|0|",
            "|0|",
            "x|0|1=inf",
        ] {
            assert!(HostState::from_text(bad).is_err(), "{bad:?}");
        }
        assert!(HostState::from_text(&"a|0|\n".repeat(MAX_PLUGINS + 1)).is_err());
        assert!(HostState::from_text(&"x".repeat((1 << 20) + 1)).is_err());
        assert_eq!(HostState::from_text("").unwrap(), HostState::default());
        // out-of-range values load, clamped
        let (h, _) = Host::restore(
            cfg(),
            &HostState::from_text("vyomdhvani.gain|0|0=500").unwrap(),
            &Registry::builtin(),
        )
        .unwrap();
        assert_eq!(h.param(0, 0), Some(24.0));
    }

    #[test]
    fn discovery_reads_names_only_stays_in_the_folder_and_is_bounded() {
        let d = scratch_dir("scan");
        std::fs::write(d.join("Alpha.clap"), vec![0u8; 10]).unwrap();
        std::fs::write(d.join("notes.txt"), b"x").unwrap();
        std::fs::create_dir_all(d.join("Vendor")).unwrap();
        std::fs::write(d.join("Vendor").join("Beta.VST3"), vec![0u8; 20]).unwrap();
        std::fs::create_dir_all(d.join("Vendor").join("deep").join("deeper")).unwrap();
        std::fs::write(
            d.join("Vendor")
                .join("deep")
                .join("deeper")
                .join("Gamma.clap"),
            b"x",
        )
        .unwrap();
        let found = scan_directory(&d);
        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["Alpha", "Beta"],
            "one level of subfolders, nothing deeper, nothing that is not a plugin"
        );
        assert_eq!((found[0].kind, found[0].bytes), (ExternalKind::Clap, 10));
        assert_eq!(found[1].kind, ExternalKind::Vst3);
        assert!(scan_directory(&d.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn external_plugins_are_refused_with_the_reason() {
        let f = Discovered {
            path: PathBuf::from("C:\\Plugins\\Big.clap"),
            kind: ExternalKind::Clap,
            name: "Big".into(),
            bytes: 1,
        };
        match load_external(&f) {
            Err(PluginError::ExternalHostingUnavailable(m)) => assert!(
                m.contains("CLAP") && m.contains("sandbox") && m.contains("Big"),
                "{m}"
            ),
            _ => panic!("external hosting must be refused"),
        }
        assert_eq!(
            Registry::builtin().ids(),
            vec!["vyomdhvani.compressor", "vyomdhvani.gain"]
        );
        assert!(matches!(
            Registry::builtin().create("nope").err(),
            Some(PluginError::Unknown(_))
        ));
        assert!(Host::new(ProcessConfig::new(1, 1, 1)).is_err());
    }
}
