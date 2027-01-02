//! Serializable types exchanged with the frontend (camelCase JSON). Only control state, meter
//! readings and summaries cross this boundary; audio samples never do.

use audio_dsp::fx::{
    valid_order, CompSettings, CrossfeedSettings, DelaySettings, FilterSettings, FxSettings,
    ModKind, ModSettings, ReverbSettings, SatSettings, WidthSettings, DEFAULT_ORDER, STAGES,
};
use audio_dsp::{BandKind, EqBand};
use audio_engine::{
    BinauralOrbitParams, GraphParams, HrtfAvailability, PlayState, SpatialMode, Status, TrackInfo,
};
use audio_engine::{Motion, Room, Scene, SpaceParams};
use audio_graph::{EqSettings, FoldSettings, ObjectPos, ObjectsParams, MAX_OBJECTS};
use audio_output_wasapi::{ProbeReport, Support};
use audio_spatial::OrbitParams;
use audio_types::ChannelLayout;
use audio_upmix::{Decode, LfeMode, UpmixParams};
use serde::{Deserialize, Serialize};

pub fn parse_layout(s: &str) -> Result<ChannelLayout, String> {
    match s {
        "stereo" => Ok(ChannelLayout::Stereo),
        "5.1" => Ok(ChannelLayout::Surround51),
        "7.1" => Ok(ChannelLayout::Surround71),
        "7.1.4" => Ok(ChannelLayout::Surround714),
        o => Err(format!("unknown layout '{o}'")),
    }
}

pub fn layout_name(l: ChannelLayout) -> String {
    l.to_string()
}

/// What an upmix takes the surrounds of a stereo source from.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DecodeDto {
    #[default]
    Ambience,
    Matrix,
}

impl DecodeDto {
    fn to_decode(self) -> Decode {
        match self {
            Self::Ambience => Decode::Ambience,
            Self::Matrix => Decode::Matrix,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ModeDto {
    Bypass,
    Orbit {
        period_secs: f32,
        mix: f32,
        depth: f32,
    },
    Upmix {
        centre_level: f32,
        surround_level: f32,
        decorrelation: f32,
        lfe: bool,
        #[serde(default = "five_one")]
        layout: String,
        #[serde(default = "rear_delay")]
        rear_delay_ms: f32,
        #[serde(default = "rear_cut")]
        rear_high_cut_hz: f32,
        #[serde(default = "unity")]
        front_width: f32,
        #[serde(default)]
        decode: DecodeDto,
    },
    BinauralOrbit {
        period_secs: f32,
        mix: f32,
        elevation_deg: f32,
    },
    VirtualSurround {
        centre_level: f32,
        surround_level: f32,
        decorrelation: f32,
        #[serde(default = "five_one")]
        layout: String,
        #[serde(default = "rear_delay")]
        rear_delay_ms: f32,
        #[serde(default = "rear_cut")]
        rear_high_cut_hz: f32,
        #[serde(default = "unity")]
        front_width: f32,
        #[serde(default)]
        decode: DecodeDto,
    },
    /// A stereo song split into parts and placed around the listener. `scene` is "stage", "wide", "surround" or "dome";
    /// `room` "dry", "studio" or "hall"; `motion` "still", "drift" or "rotate"; `turn_dir` "right" or "left"; `target`
    /// "headphones", "5.1", "7.1" or "7.1.4".
    Space3d {
        scene: String,
        width: f32,
        height: f32,
        distance: f32,
        focus: f32,
        around: f32,
        above: f32,
        room: String,
        motion: String,
        turn_secs: f32,
        turn_dir: String,
        target: String,
        #[serde(default)]
        listener_yaw: f32,
    },
    /// Every input channel is a source with its own position. `target` is "headphones", "5.1" or "7.1".
    Objects {
        target: String,
        #[serde(default)]
        listener_yaw: f32,
        objects: Vec<ObjectDto>,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ObjectDto {
    pub azimuth: f32,
    pub elevation: f32,
    pub gain_db: f32,
    pub mute: bool,
    #[serde(default)]
    pub lfe: bool,
}

fn objects_target(t: &str) -> Result<ChannelLayout, String> {
    match t {
        "headphones" | "stereo" => Ok(ChannelLayout::Stereo),
        "5.1" => Ok(ChannelLayout::Surround51),
        "7.1" => Ok(ChannelLayout::Surround71),
        o => Err(format!("unknown object target '{o}'")),
    }
}

fn five_one() -> String {
    "5.1".into()
}

fn rear_delay() -> f32 {
    12.0
}

fn rear_cut() -> f32 {
    7500.0
}

fn unity() -> f32 {
    1.0
}

fn space_target(t: &str) -> Result<ChannelLayout, String> {
    match t {
        "7.1.4" => Ok(ChannelLayout::Surround714),
        o => objects_target(o).map_err(|_| format!("unknown 3D target '{o}'")),
    }
}

fn space_scene(s: &str) -> Result<Scene, String> {
    match s {
        "stage" => Ok(Scene::Stage),
        "wide" => Ok(Scene::Wide),
        "surround" => Ok(Scene::Surround),
        "dome" => Ok(Scene::Dome),
        o => Err(format!("unknown scene '{o}'")),
    }
}

fn space_room(s: &str) -> Result<Room, String> {
    match s {
        "dry" => Ok(Room::Dry),
        "studio" => Ok(Room::Studio),
        "hall" => Ok(Room::Hall),
        o => Err(format!("unknown room '{o}'")),
    }
}

fn space_motion(s: &str) -> Result<Motion, String> {
    match s {
        "still" => Ok(Motion::Still),
        "drift" => Ok(Motion::Drift),
        "rotate" => Ok(Motion::Rotate),
        o => Err(format!("unknown movement '{o}'")),
    }
}

impl ModeDto {
    /// Speaker layout chosen for the stereo upmix (`None` for other modes).
    pub fn surround_layout(&self) -> Option<ChannelLayout> {
        match self {
            Self::Upmix { layout, .. } if layout == "7.1" => Some(ChannelLayout::Surround71),
            Self::Upmix { layout, .. } if layout == "stereo" => Some(ChannelLayout::Stereo),
            Self::Upmix { .. } => Some(ChannelLayout::Surround51),
            _ => None,
        }
    }

    /// The layout an export is made for. 7.1.4 is for what has a place in the room: nothing is spread to it from stereo.
    pub fn export_layout(&self) -> Option<ChannelLayout> {
        match self {
            Self::Upmix { layout, .. } if layout == "7.1.4" => Some(ChannelLayout::Surround714),
            _ => self.surround_layout(),
        }
    }

    /// Checks that cannot be expressed in the type.
    pub fn validate(&self) -> Result<(), String> {
        if let Self::Space3d {
            scene,
            room,
            motion,
            target,
            ..
        } = self
        {
            space_scene(scene)?;
            space_room(room)?;
            space_motion(motion)?;
            space_target(target)?;
        }
        if let Self::Objects {
            target, objects, ..
        } = self
        {
            objects_target(target)?;
            if objects.is_empty() || objects.len() > MAX_OBJECTS {
                return Err(format!(
                    "object mode needs 1 to {MAX_OBJECTS} sources, got {}",
                    objects.len()
                ));
            }
        }
        Ok(())
    }

    pub fn to_mode(&self) -> SpatialMode {
        match self {
            Self::Bypass => SpatialMode::Bypass,
            Self::Orbit {
                period_secs,
                mix,
                depth,
            } => SpatialMode::Orbit(OrbitParams {
                period_secs: *period_secs,
                mix: *mix,
                depth: *depth,
                phase0: 0.0,
            }),
            Self::Upmix {
                centre_level,
                surround_level,
                decorrelation,
                lfe,
                rear_delay_ms,
                rear_high_cut_hz,
                front_width,
                decode,
                ..
            } => SpatialMode::Upmix(UpmixParams {
                centre_level: *centre_level,
                surround_level: *surround_level,
                decorrelation: *decorrelation,
                lfe: if *lfe {
                    LfeMode::Synthetic {
                        crossover_hz: 120.0,
                        level_db: 0.0,
                    }
                } else {
                    LfeMode::Off
                },
                rear_delay_ms: *rear_delay_ms,
                rear_cut_hz: *rear_high_cut_hz,
                front_width: *front_width,
                decode: decode.to_decode(),
            }),
            Self::BinauralOrbit {
                period_secs,
                mix,
                elevation_deg,
            } => SpatialMode::BinauralOrbit(BinauralOrbitParams {
                period_secs: *period_secs,
                mix: *mix,
                elevation_deg: *elevation_deg,
            }),
            Self::VirtualSurround {
                centre_level,
                surround_level,
                decorrelation,
                layout,
                rear_delay_ms,
                rear_high_cut_hz,
                front_width,
                decode,
            } => {
                let p = UpmixParams {
                    centre_level: *centre_level,
                    surround_level: *surround_level,
                    decorrelation: *decorrelation,
                    lfe: LfeMode::Off,
                    rear_delay_ms: *rear_delay_ms,
                    rear_cut_hz: *rear_high_cut_hz,
                    front_width: *front_width,
                    decode: decode.to_decode(),
                };
                if layout == "7.1" {
                    SpatialMode::VirtualSurround71(p)
                } else {
                    SpatialMode::VirtualSurround(p)
                }
            }
            Self::Space3d {
                scene,
                width,
                height,
                distance,
                focus,
                around,
                above,
                room,
                motion,
                turn_secs,
                turn_dir,
                target,
                listener_yaw,
            } => SpatialMode::Space3d(
                SpaceParams {
                    // unknown names are refused by `validate` before this is reached
                    scene: space_scene(scene).unwrap_or_default(),
                    width_deg: *width,
                    height_deg: *height,
                    distance: *distance,
                    focus: *focus,
                    around: *around,
                    above: *above,
                    room: space_room(room).unwrap_or_default(),
                    motion: space_motion(motion).unwrap_or_default(),
                    turn_secs: *turn_secs,
                    turn_right: turn_dir != "left",
                    listener_yaw_deg: *listener_yaw,
                    target: space_target(target).unwrap_or(ChannelLayout::Stereo),
                }
                .sanitised(),
            ),
            Self::Objects {
                target,
                listener_yaw,
                objects,
            } => {
                let mut p = ObjectsParams::default_for(1);
                p.count = objects.len().min(MAX_OBJECTS);
                for (slot, o) in p.objects.iter_mut().zip(objects) {
                    *slot = ObjectPos {
                        azimuth_deg: o.azimuth,
                        elevation_deg: o.elevation,
                        gain_db: o.gain_db,
                        mute: o.mute,
                        lfe: o.lfe,
                    };
                }
                p.listener_yaw_deg = *listener_yaw;
                p.target = objects_target(target).unwrap_or(ChannelLayout::Stereo);
                SpatialMode::Objects(p.sanitised())
            }
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BandDto {
    pub kind: String,
    pub freq: f64,
    pub gain_db: f64,
    pub q: f64,
    /// A bypassed band keeps its settings but does not act.
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

impl BandDto {
    pub fn to_band(&self) -> Result<EqBand, String> {
        let kind = match self.kind.as_str() {
            "peaking" => BandKind::Peaking,
            "lowShelf" => BandKind::LowShelf,
            "highShelf" => BandKind::HighShelf,
            o => return Err(format!("unknown band kind '{o}'")),
        };
        if !(10.0..=24000.0).contains(&self.freq)
            || !(0.1..=18.0).contains(&self.q)
            || self.gain_db.abs() > 24.0
        {
            return Err("band parameter out of range".into());
        }
        Ok(EqBand {
            kind,
            freq: self.freq,
            gain_db: if self.enabled { self.gain_db } else { 0.0 },
            q: self.q,
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ParamsDto {
    pub gain_db: f32,
    pub limiter_enabled: bool,
    pub limiter_ceiling_db: f32,
    pub bass_management: bool,
    pub eq: Vec<BandDto>,
    /// Curves of single channels in place of the common one, by the channel's place in the source.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub eq_channels: Vec<Option<Vec<BandDto>>>,
    /// Effects rack. Older presets without it load with everything off.
    #[serde(default)]
    pub fx: FxDto,
    /// Index of the EQ band being soloed: the output is filtered to what that band acts on, for listening.
    #[serde(default)]
    pub eq_solo: Option<usize>,
    /// Lower the output by the pink-noise loudness the EQ adds (or raise it by what it removes), so an
    /// EQ change can be compared at the same level. See `audio_dsp::eq_loudness_change_db`.
    #[serde(default)]
    pub eq_auto_gain: bool,
    /// How channels without a speaker of their own are folded into the others.
    #[serde(default)]
    pub downmix: DownmixDto,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct DownmixDto {
    pub centre_db: f32,
    pub surround_db: f32,
    pub height_db: f32,
    /// The LFE channel into left and right; -60 leaves it out.
    pub lfe_db: f32,
    pub headroom: bool,
}

impl Default for DownmixDto {
    fn default() -> Self {
        let d = FoldSettings::DEFAULT;
        Self {
            centre_db: d.centre_db,
            surround_db: d.surround_db,
            height_db: d.height_db,
            lfe_db: d.lfe_db,
            headroom: d.headroom,
        }
    }
}

impl DownmixDto {
    fn validate(&self) -> Result<(), String> {
        for (what, v, hi) in [
            ("centre", self.centre_db, 0.0),
            ("surround", self.surround_db, 0.0),
            ("height", self.height_db, 0.0),
            ("LFE", self.lfe_db, 10.0),
        ] {
            within(&format!("the {what} level of the downmix"), v, -60.0, hi)?;
        }
        Ok(())
    }

    pub fn to_fold(self) -> FoldSettings {
        let level = |v: f32, hi: f32| {
            if v.is_finite() {
                v.clamp(-60.0, hi)
            } else {
                -60.0
            }
        };
        FoldSettings {
            centre_db: level(self.centre_db, 0.0),
            surround_db: level(self.surround_db, 0.0),
            height_db: level(self.height_db, 0.0),
            lfe_db: level(self.lfe_db, 10.0),
            headroom: self.headroom,
        }
    }
}

impl ParamsDto {
    /// Strict range check for stored data (presets). Unlike `to_params`, which clamps for live
    /// safety, this rejects anything out of range, non-finite, or with more bands than the engine has.
    pub fn validate(&self) -> Result<(), String> {
        if !self.gain_db.is_finite() || !(-24.0..=24.0).contains(&self.gain_db) {
            return Err("output gain must be within -24..+24 dB".into());
        }
        if !self.limiter_ceiling_db.is_finite() || !(-12.0..=0.0).contains(&self.limiter_ceiling_db)
        {
            return Err("limiter ceiling must be within -12..0 dB".into());
        }
        self.fx.validate()?;
        self.downmix.validate()?;
        if self.eq_channels.len() > audio_graph::MAX_OWN_EQ {
            return Err(format!(
                "at most {} channels have an EQ of their own",
                audio_graph::MAX_OWN_EQ
            ));
        }
        for eq in std::iter::once(&self.eq).chain(self.eq_channels.iter().flatten()) {
            if eq.len() > audio_dsp::MAX_EQ_BANDS {
                return Err(format!(
                    "at most {} EQ bands are supported",
                    audio_dsp::MAX_EQ_BANDS
                ));
            }
            for (i, b) in eq.iter().enumerate() {
                if !b.freq.is_finite() || !b.gain_db.is_finite() || !b.q.is_finite() {
                    return Err(format!("EQ band {} has a non-finite value", i + 1));
                }
                b.to_band().map_err(|e| format!("EQ band {}: {e}", i + 1))?;
            }
        }
        Ok(())
    }

    pub fn to_params(&self) -> Result<GraphParams, String> {
        let bands: Result<Vec<EqBand>, String> = self.eq.iter().map(BandDto::to_band).collect();
        let bands = bands?;
        // Solo replaces the whole EQ with a band-pass at the soloed band, so only what that band acts on is heard.
        let eq = match self.eq_solo.and_then(|i| self.eq.get(i)) {
            Some(b) => EqSettings::from_bands(&[EqBand {
                kind: BandKind::BandPass,
                freq: b.freq,
                gain_db: 0.0,
                q: b.q,
            }]),
            None => EqSettings::from_bands(&bands),
        };
        let mut eq_own = [None; audio_graph::MAX_OWN_EQ];
        // a soloed band is heard on every channel
        if self.eq_solo.is_none() {
            for (slot, own) in eq_own.iter_mut().zip(&self.eq_channels) {
                if let Some(own) = own {
                    let own: Result<Vec<EqBand>, String> =
                        own.iter().map(BandDto::to_band).collect();
                    *slot = Some(EqSettings::from_bands(&own?));
                }
            }
        }
        let auto = if self.eq_auto_gain && self.eq_solo.is_none() {
            -audio_dsp::eq_loudness_change_db(&bands, 48000.0)
        } else {
            0.0
        };
        Ok(GraphParams {
            gain_db: (self.gain_db as f64 + auto).clamp(-24.0, 24.0) as f32,
            eq,
            eq_own,
            limiter_enabled: self.limiter_enabled,
            limiter_ceiling_db: self.limiter_ceiling_db.clamp(-12.0, 0.0),
            bass_management: self.bass_management,
            fx: self.fx.to_settings(),
            monitor: Default::default(),
            speakers: Default::default(),
            fold: self.downmix.to_fold(),
        })
    }
}

// ---------------------------------------------------------------- effects rack

fn within(name: &str, v: f32, lo: f32, hi: f32) -> Result<(), String> {
    if v.is_finite() && (lo..=hi).contains(&v) {
        Ok(())
    } else {
        Err(format!("{name} must be within {lo}..{hi}"))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterDto {
    pub hp_enabled: bool,
    pub hp_hz: f32,
    pub lp_enabled: bool,
    pub lp_hz: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CompDto {
    pub enabled: bool,
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    pub makeup_db: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SatDto {
    pub enabled: bool,
    pub drive_db: f32,
    pub mix: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct WidthDto {
    pub enabled: bool,
    pub width: f32,
    pub mid_db: f32,
    pub side_db: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CrossfeedDto {
    pub enabled: bool,
    pub level_db: f32,
    pub cutoff_hz: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ModDto {
    pub enabled: bool,
    /// "chorus" | "flanger" | "phaser"
    pub kind: String,
    pub rate_hz: f32,
    pub depth: f32,
    pub feedback: f32,
    pub mix: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct DelayDto {
    pub enabled: bool,
    pub time_ms: f32,
    pub feedback: f32,
    pub mix: f32,
    pub ping_pong: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ReverbDto {
    pub enabled: bool,
    pub decay_secs: f32,
    pub damping: f32,
    pub predelay_ms: f32,
    pub early: f32,
    pub mix: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FxDto {
    /// Stage order: 0 filters, 1 compressor, 2 saturation, 3 width, 4 crossfeed, 5 modulation, 6 delay, 7 reverb.
    pub order: [u8; STAGES],
    pub filters: FilterDto,
    pub comp: CompDto,
    pub sat: SatDto,
    pub width: WidthDto,
    pub crossfeed: CrossfeedDto,
    pub modulation: ModDto,
    pub delay: DelayDto,
    pub reverb: ReverbDto,
}

impl Default for FxDto {
    fn default() -> Self {
        Self {
            order: DEFAULT_ORDER,
            filters: FilterDto::default(),
            comp: CompDto::default(),
            sat: SatDto::default(),
            width: WidthDto::default(),
            crossfeed: CrossfeedDto::default(),
            modulation: ModDto::default(),
            delay: DelayDto::default(),
            reverb: ReverbDto::default(),
        }
    }
}

macro_rules! dto_default_from_off {
    ($dto:ident, $field:ident, $($f:ident),+) => {
        impl Default for $dto {
            fn default() -> Self {
                let o = FxSettings::OFF.$field;
                Self { $($f: o.$f.into()),+ }
            }
        }
    };
}

dto_default_from_off!(FilterDto, filters, hp_enabled, hp_hz, lp_enabled, lp_hz);
dto_default_from_off!(
    CompDto,
    comp,
    enabled,
    threshold_db,
    ratio,
    attack_ms,
    release_ms,
    knee_db,
    makeup_db
);
dto_default_from_off!(SatDto, sat, enabled, drive_db, mix);
dto_default_from_off!(WidthDto, width, enabled, width, mid_db, side_db);
dto_default_from_off!(CrossfeedDto, crossfeed, enabled, level_db, cutoff_hz);
dto_default_from_off!(DelayDto, delay, enabled, time_ms, feedback, mix, ping_pong);
dto_default_from_off!(
    ReverbDto,
    reverb,
    enabled,
    decay_secs,
    damping,
    predelay_ms,
    early,
    mix
);

impl Default for ModDto {
    fn default() -> Self {
        let o = FxSettings::OFF.modulation;
        Self {
            enabled: o.enabled,
            kind: "chorus".into(),
            rate_hz: o.rate_hz,
            depth: o.depth,
            feedback: o.feedback,
            mix: o.mix,
        }
    }
}

impl FxDto {
    /// Strict range check for stored data. `to_settings` clamps instead, for live safety.
    pub fn validate(&self) -> Result<(), String> {
        if !valid_order(&self.order) {
            return Err("effect order must list each of the 8 stages exactly once".into());
        }
        within("high-pass frequency", self.filters.hp_hz, 20.0, 2000.0)?;
        within("low-pass frequency", self.filters.lp_hz, 1000.0, 20000.0)?;
        within("compressor threshold", self.comp.threshold_db, -60.0, 0.0)?;
        within("compressor ratio", self.comp.ratio, 1.0, 20.0)?;
        within("compressor attack", self.comp.attack_ms, 0.1, 200.0)?;
        within("compressor release", self.comp.release_ms, 5.0, 2000.0)?;
        within("compressor knee", self.comp.knee_db, 0.0, 24.0)?;
        within("compressor makeup", self.comp.makeup_db, 0.0, 24.0)?;
        within("saturation drive", self.sat.drive_db, 0.0, 36.0)?;
        within("saturation mix", self.sat.mix, 0.0, 1.0)?;
        within("stereo width", self.width.width, 0.0, 2.0)?;
        within("mid gain", self.width.mid_db, -24.0, 12.0)?;
        within("side gain", self.width.side_db, -24.0, 12.0)?;
        within("crossfeed level", self.crossfeed.level_db, -20.0, 0.0)?;
        within("crossfeed cutoff", self.crossfeed.cutoff_hz, 200.0, 2000.0)?;
        if !matches!(
            self.modulation.kind.as_str(),
            "chorus" | "flanger" | "phaser"
        ) {
            return Err("modulation kind must be chorus, flanger or phaser".into());
        }
        within("modulation rate", self.modulation.rate_hz, 0.05, 10.0)?;
        within("modulation depth", self.modulation.depth, 0.0, 1.0)?;
        within("modulation feedback", self.modulation.feedback, -0.9, 0.9)?;
        within("modulation mix", self.modulation.mix, 0.0, 1.0)?;
        within("delay time", self.delay.time_ms, 1.0, 2000.0)?;
        within("delay feedback", self.delay.feedback, 0.0, 0.95)?;
        within("delay mix", self.delay.mix, 0.0, 1.0)?;
        within("reverb decay", self.reverb.decay_secs, 0.1, 20.0)?;
        within("reverb damping", self.reverb.damping, 0.0, 1.0)?;
        within("reverb pre-delay", self.reverb.predelay_ms, 0.0, 190.0)?;
        within("reverb early reflections", self.reverb.early, 0.0, 1.0)?;
        within("reverb mix", self.reverb.mix, 0.0, 1.0)?;
        Ok(())
    }

    pub fn to_settings(&self) -> FxSettings {
        let c = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { lo };
        FxSettings {
            order: if valid_order(&self.order) {
                self.order
            } else {
                DEFAULT_ORDER
            },
            filters: FilterSettings {
                hp_enabled: self.filters.hp_enabled,
                hp_hz: c(self.filters.hp_hz, 20.0, 2000.0),
                lp_enabled: self.filters.lp_enabled,
                lp_hz: c(self.filters.lp_hz, 1000.0, 20000.0),
            },
            comp: CompSettings {
                enabled: self.comp.enabled,
                threshold_db: c(self.comp.threshold_db, -60.0, 0.0),
                ratio: c(self.comp.ratio, 1.0, 20.0),
                attack_ms: c(self.comp.attack_ms, 0.1, 200.0),
                release_ms: c(self.comp.release_ms, 5.0, 2000.0),
                knee_db: c(self.comp.knee_db, 0.0, 24.0),
                makeup_db: c(self.comp.makeup_db, 0.0, 24.0),
            },
            sat: SatSettings {
                enabled: self.sat.enabled,
                drive_db: c(self.sat.drive_db, 0.0, 36.0),
                mix: c(self.sat.mix, 0.0, 1.0),
            },
            width: WidthSettings {
                enabled: self.width.enabled,
                width: c(self.width.width, 0.0, 2.0),
                mid_db: c(self.width.mid_db, -24.0, 12.0),
                side_db: c(self.width.side_db, -24.0, 12.0),
            },
            crossfeed: CrossfeedSettings {
                enabled: self.crossfeed.enabled,
                level_db: c(self.crossfeed.level_db, -20.0, 0.0),
                cutoff_hz: c(self.crossfeed.cutoff_hz, 200.0, 2000.0),
            },
            modulation: ModSettings {
                enabled: self.modulation.enabled,
                kind: match self.modulation.kind.as_str() {
                    "flanger" => ModKind::Flanger,
                    "phaser" => ModKind::Phaser,
                    _ => ModKind::Chorus,
                },
                rate_hz: c(self.modulation.rate_hz, 0.05, 10.0),
                depth: c(self.modulation.depth, 0.0, 1.0),
                feedback: c(self.modulation.feedback, -0.9, 0.9),
                mix: c(self.modulation.mix, 0.0, 1.0),
            },
            delay: DelaySettings {
                enabled: self.delay.enabled,
                time_ms: c(self.delay.time_ms, 1.0, 2000.0),
                feedback: c(self.delay.feedback, 0.0, 0.95),
                mix: c(self.delay.mix, 0.0, 1.0),
                ping_pong: self.delay.ping_pong,
            },
            reverb: ReverbSettings {
                enabled: self.reverb.enabled,
                decay_secs: c(self.reverb.decay_secs, 0.1, 20.0),
                damping: c(self.reverb.damping, 0.0, 1.0),
                predelay_ms: c(self.reverb.predelay_ms, 0.0, 190.0),
                early: c(self.reverb.early, 0.0, 1.0),
                mix: c(self.reverb.mix, 0.0, 1.0),
            },
        }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TrackDto {
    pub path: String,
    pub name: String,
    pub codec: String,
    pub sample_rate: u32,
    pub channels: usize,
    pub layout: Option<String>,
    pub bits: Option<u32>,
    pub duration_secs: Option<f64>,
    pub output_rate: u32,
    pub output_layout: String,
}

impl From<&TrackInfo> for TrackDto {
    fn from(t: &TrackInfo) -> Self {
        Self {
            path: t.path.display().to_string(),
            name: t
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            codec: t.source.codec.clone(),
            sample_rate: t.source.sample_rate,
            channels: t.source.channels,
            layout: t.source.layout.map(layout_name),
            bits: t.source.bits_per_sample,
            duration_secs: t.duration_secs,
            output_rate: t.output_rate,
            output_layout: layout_name(t.output_layout),
        }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StatusDto {
    pub state: &'static str,
    pub position_secs: f64,
    pub duration_secs: Option<f64>,
    pub buffered_ms: f64,
    pub underruns: u32,
    pub finished: bool,
    pub device_lost: bool,
    pub peaks_db: Vec<f32>,
    pub input_peak_db: f32,
    pub clipped_samples: u32,
    pub gain_reduction_db: f32,
    pub compressor_reduction_db: f32,
    pub rms_db: Vec<f32>,
    pub error: Option<String>,
    pub latency_frames: usize,
    pub stream: Option<String>,
    pub orbit_phase: Option<f32>,
}

impl From<Status> for StatusDto {
    fn from(s: Status) -> Self {
        let db = |p: f32| {
            if p <= 0.0 {
                -120.0
            } else {
                (20.0 * p.log10()).max(-120.0)
            }
        };
        Self {
            state: match s.state {
                PlayState::Stopped => "stopped",
                PlayState::Paused => "paused",
                PlayState::Playing => "playing",
            },
            position_secs: s.position_secs,
            duration_secs: s.duration_secs,
            buffered_ms: s.buffered_ms,
            underruns: s.underruns,
            finished: s.finished,
            device_lost: s.device_lost,
            peaks_db: s.peaks.into_iter().map(db).collect(),
            input_peak_db: db(s.input_peak),
            clipped_samples: s.clipped_samples,
            gain_reduction_db: s.gain_reduction_db,
            compressor_reduction_db: s.compressor_reduction_db,
            rms_db: s.rms.into_iter().map(db).collect(),
            error: s.error,
            latency_frames: s.latency_frames,
            stream: s.stream,
            orbit_phase: s.orbit_phase,
        }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DeviceDto {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FormatProbeDto {
    pub layout: String,
    pub sample_type: String,
    pub sample_rate: u32,
    pub support: &'static str,
    pub closest: Option<String>,
    /// Accepted directly by the hardware in exclusive mode.
    pub exclusive: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EnginePeriodDto {
    pub default_frames: u32,
    pub min_frames: u32,
    pub max_frames: u32,
    pub step_frames: u32,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProbeDto {
    pub name: String,
    pub id: String,
    pub mix: String,
    pub mix_rate: u32,
    pub mix_channels: u16,
    pub device_period_default_ms: f64,
    pub device_period_min_ms: f64,
    pub engine_period: Option<EnginePeriodDto>,
    pub formats: Vec<FormatProbeDto>,
    pub rates: Vec<RateProbeDto>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RateProbeDto {
    pub rate: u32,
    pub shared: bool,
    pub exclusive_bits: Option<u16>,
}

/// The speakers as the interface describes them, in the order of the output's channels.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerDto {
    pub trim_db: f32,
    pub delay_ms: f32,
    pub invert: bool,
}

pub fn to_speakers(level_db: f32, each: &[SpeakerDto]) -> Result<audio_engine::Speakers, String> {
    let mut s = audio_engine::Speakers::FLAT;
    if each.len() > s.trim_db.len() {
        return Err(format!(
            "{} speakers are more than an output has",
            each.len()
        ));
    }
    let fine = |v: f32| v.is_finite();
    if !fine(level_db) || each.iter().any(|e| !fine(e.trim_db) || !fine(e.delay_ms)) {
        return Err("a speaker setting is not a number".into());
    }
    s.level_db = level_db;
    for (c, e) in each.iter().enumerate() {
        s.trim_db[c] = e.trim_db;
        s.delay_ms[c] = e.delay_ms;
        s.invert |= u16::from(e.invert) << c;
    }
    Ok(s)
}

impl From<ProbeReport> for ProbeDto {
    fn from(r: ProbeReport) -> Self {
        Self {
            name: r.name,
            id: r.id,
            mix: r.mix.to_string(),
            mix_rate: r.mix.sample_rate,
            mix_channels: r.mix.channels,
            device_period_default_ms: r.device_period_hns.0 as f64 / 10_000.0,
            device_period_min_ms: r.device_period_hns.1 as f64 / 10_000.0,
            engine_period: r.engine_periods.map(|p| EnginePeriodDto {
                default_frames: p.default,
                min_frames: p.min,
                max_frames: p.max,
                step_frames: p.fundamental,
            }),
            formats: r
                .formats
                .into_iter()
                .map(|f| FormatProbeDto {
                    layout: layout_name(f.layout),
                    sample_type: format!("{:?}", f.kind),
                    sample_rate: f.sample_rate,
                    support: match f.support {
                        Support::Yes => "yes",
                        Support::No => "no",
                        Support::ClosestMatch(_) => "closest",
                    },
                    closest: match f.support {
                        Support::ClosestMatch(m) => Some(m.to_string()),
                        _ => None,
                    },
                    exclusive: f.exclusive,
                })
                .collect(),
            rates: r
                .rates
                .into_iter()
                .map(|x| RateProbeDto {
                    rate: x.rate,
                    shared: x.shared,
                    exclusive_bits: x.exclusive_bits,
                })
                .collect(),
        }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChannelMetricsDto {
    pub name: String,
    pub rms_db: f64,
    pub peak_db: f64,
    pub true_peak_db: f64,
    pub dc: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SilenceDto {
    pub start_secs: f64,
    pub end_secs: f64,
}

/// Mastering checks beyond loudness.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChecksDto {
    pub crest_factor_db: Vec<f64>,
    pub dc_offset: Vec<f64>,
    pub silence: Vec<SilenceDto>,
    pub leading_silence_secs: f64,
    pub trailing_silence_secs: f64,
    pub balance_db: Option<f64>,
    pub clipped_samples: usize,
}

/// The output's left and right samples for the stereo scope, with two figures taken from the same window.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ScopeDto {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    /// Pearson correlation of left and right: +1 mono, 0 unrelated, -1 out of phase.
    pub correlation: f32,
    /// Left minus right RMS in dB.
    pub balance_db: f32,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisDto {
    pub checks: ChecksDto,
    /// Momentary loudness every 100 ms (LUFS, floored at -70), thinned to at most 600 points.
    pub loudness_series: Vec<f32>,
    pub frames: usize,
    pub duration_secs: f64,
    pub non_finite: usize,
    pub lr_correlation: Option<f64>,
    pub channels: Vec<ChannelMetricsDto>,
    pub loudness: LoudnessDto,
}

/// BS.1770-4 / EBU R128 loudness. Values are `None` when the programme is too quiet or too short.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessDto {
    pub integrated_lufs: Option<f64>,
    pub range_lu: Option<f64>,
    pub momentary_max_lufs: Option<f64>,
    pub short_term_max_lufs: Option<f64>,
    pub true_peak_dbtp: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExportResultDto {
    pub input: String,
    pub output: String,
    pub ok: bool,
    pub error: Option<String>,
    pub channels: u16,
    pub sample_rate: u32,
    pub bits: u16,
    pub is_float: bool,
    pub channel_mask: u32,
    pub frames: u64,
    pub duration_secs: f64,
    pub true_peak_db: f64,
    /// Highest sample peak of the rendered signal, dBFS.
    pub sample_peak_db: f64,
    /// Integrated loudness of the rendered signal (BS.1770-4 / EBU R128), LUFS; none if too quiet to gate.
    pub integrated_lufs: Option<f64>,
    /// Loudness range (EBU Tech 3342), LU; none if too short.
    pub loudness_range_lu: Option<f64>,
    /// Whether the true-peak limiter was in the chain. An untouched export leaves it out.
    pub limited: bool,
}

impl ExportResultDto {
    pub fn failed(input: &str, output: &std::path::Path, error: String) -> Self {
        Self {
            input: input.to_string(),
            output: output.display().to_string(),
            ok: false,
            error: Some(error),
            channels: 0,
            sample_rate: 0,
            bits: 0,
            is_float: false,
            channel_mask: 0,
            frames: 0,
            duration_secs: 0.0,
            true_peak_db: -120.0,
            sample_peak_db: -120.0,
            integrated_lufs: None,
            loudness_range_lu: None,
            limited: false,
        }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExportProgressDto {
    /// "running" | "done" | "cancelled"
    pub state: &'static str,
    pub job_index: usize,
    pub job_count: usize,
    pub file: String,
    /// Overall progress 0..1.
    pub fraction: f32,
    pub results: Vec<ExportResultDto>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChannelTestEvent {
    pub running: bool,
    pub channel_index: Option<usize>,
    pub channel_name: Option<String>,
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct HrtfStatusDto {
    pub available: bool,
    pub version: String,
    pub path: Option<String>,
    pub error: Option<String>,
}

impl From<HrtfAvailability> for HrtfStatusDto {
    fn from(a: HrtfAvailability) -> Self {
        Self {
            available: a.available,
            version: a.version.to_string(),
            path: a.path,
            error: a.error,
        }
    }
}

/// A SOFA HRTF set as shown in the UI. `positions` are [azimuth, elevation] in degrees in the
/// canonical frame (azimuth clockwise from the front) for the measurement-coverage plot.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SofaDto {
    pub path: Option<String>,
    pub convention: String,
    pub title: String,
    pub database: String,
    pub organization: String,
    pub license: String,
    pub date_created: String,
    pub sample_rate_hz: f64,
    pub measurements: usize,
    pub samples: usize,
    pub duration_ms: f64,
    pub radius_min_m: f64,
    pub radius_max_m: f64,
    pub elevation_min_deg: f64,
    pub elevation_max_deg: f64,
    pub max_gap_deg: f64,
    pub warnings: Vec<String>,
    pub positions: Vec<[f32; 2]>,
}

/// A measured HRTF set that ships with the app.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct HrtfLibraryDto {
    pub id: String,
    pub name: String,
    pub description: String,
    pub licence: String,
}

impl SofaDto {
    pub fn new(i: &audio_sofa::SofaInfo, path: Option<String>) -> Self {
        Self {
            path,
            convention: i.conventions.clone(),
            title: i.metadata.title.clone(),
            database: i.metadata.database_name.clone(),
            organization: i.metadata.organization.clone(),
            license: i.metadata.license.clone(),
            date_created: i.metadata.date_created.clone(),
            sample_rate_hz: i.sample_rate_hz,
            measurements: i.measurements,
            samples: i.samples,
            duration_ms: i.response_duration_ms(),
            radius_min_m: i.radius_min_m,
            radius_max_m: i.radius_max_m,
            elevation_min_deg: i.elevation_min_deg,
            elevation_max_deg: i.elevation_max_deg,
            max_gap_deg: i.max_gap_deg,
            warnings: i.warnings.clone(),
            positions: i
                .positions
                .iter()
                .map(|p| [p.azimuth_deg as f32, p.elevation_deg as f32])
                .collect(),
        }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DevicesChangedEvent {
    /// "added" | "removed" | "state" | "default"
    pub kind: &'static str,
    pub id: Option<String>,
    pub active: Option<bool>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct VolumeDto {
    /// Windows master volume, 0..1.
    pub volume: f32,
    pub muted: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OutputSwitchedDto {
    /// "connected" | "default" | "disconnected"
    pub reason: &'static str,
    /// The endpoint now in use; `None` means the Windows default.
    pub device_id: Option<String>,
    pub name: String,
}

#[cfg(test)]
mod fx_tests {
    use super::*;

    /// The UI's defaults file and the engine's defaults must be the same data.
    #[test]
    fn ui_effect_defaults_equal_the_engine_defaults() {
        let ui: FxDto =
            serde_json::from_str(include_str!("../../../frontend/src/lib/fxDefaults.json"))
                .unwrap();
        assert_eq!(ui, FxDto::default());
    }

    #[test]
    fn default_effects_are_all_off_and_bypass_exactly() {
        let d = FxDto::default();
        d.validate().unwrap();
        assert!(!d.to_settings().any_enabled());
    }

    #[test]
    fn hostile_effect_values_are_clamped_for_live_use() {
        let mut d = FxDto::default();
        d.reverb.decay_secs = f32::NAN;
        d.delay.feedback = 50.0;
        d.comp.ratio = -3.0;
        let s = d.to_settings();
        assert!(s.reverb.decay_secs.is_finite() && s.delay.feedback <= 0.95 && s.comp.ratio >= 1.0);
    }

    #[test]
    fn effect_order_is_validated_and_never_reaches_the_engine_invalid() {
        let mut d = FxDto {
            order: [2, 1, 0, 3, 4, 5, 6, 7],
            ..Default::default()
        };
        d.validate().unwrap();
        assert_eq!(d.to_settings().order, [2, 1, 0, 3, 4, 5, 6, 7]);
        for bad in [
            [0u8, 0, 1, 2, 3, 4, 5, 6],
            [9, 1, 2, 3, 4, 5, 6, 7],
            [255; 8],
        ] {
            d.order = bad;
            assert!(d.validate().is_err(), "{bad:?}");
            assert_eq!(
                d.to_settings().order,
                audio_dsp::fx::DEFAULT_ORDER,
                "live path falls back to the default order"
            );
        }
    }

    #[test]
    fn stored_effects_without_an_order_load_with_the_default_order() {
        let d: FxDto = serde_json::from_str(r#"{"reverb":{"enabled":true,"decaySecs":2.0,"damping":0.5,"predelayMs":20.0,"early":0.5,"mix":0.2}}"#).unwrap();
        assert_eq!(d.order, audio_dsp::fx::DEFAULT_ORDER);
    }
}

// ---------------------------------------------------------------- graph and real-time health

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GraphStageDto {
    pub name: &'static str,
    pub in_channels: usize,
    pub out_channels: usize,
    pub latency_frames: usize,
    pub peak_db: f32,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GraphStatusDto {
    pub stages: Vec<GraphStageDto>,
    pub latency_frames: usize,
    pub latency_ms: f64,
    pub sample_rate: u32,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ThreadDto {
    pub name: &'static str,
    pub role: &'static str,
    /// True for the one thread that must never wait, allocate or lock.
    pub real_time: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EngineHealthDto {
    pub blocks: u64,
    pub block_mean_us: f64,
    pub block_p50_us: f64,
    pub block_p99_us: f64,
    pub block_max_us: f64,
    pub deadline_misses: u64,
    pub underruns: u64,
    pub underrun_frames: u64,
    pub graph_swaps: u64,
    pub swaps_rejected: u64,
    pub retire_backlog: u64,
    pub events_dropped: u64,
    pub device_events: u64,
    pub threads: Vec<ThreadDto>,
}

/// Work left by a run that did not close cleanly: the last autosave, ready for the interface to restore.
#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryDto {
    pub session: crate::session::SessionFile,
    /// Queue entries that are no longer on disk.
    pub missing: Vec<String>,
    /// Unix seconds when the autosave was written.
    pub saved_at: u64,
}

/// One version of a session kept by the backup system.
#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BackupDto {
    pub project: String,
    pub name: String,
    pub version: u64,
    /// Unix seconds.
    pub created: u64,
    pub bytes: u64,
    pub path: String,
}

#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TemplateDto {
    pub name: String,
    /// Unix seconds.
    pub modified: u64,
    pub tracks: usize,
}

/// A queue entry that was not where the session said, and the file found for it.
#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RelinkDto {
    pub index: usize,
    pub from: String,
    pub to: String,
}

/// What collecting a session into a folder did.
#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ConsolidateDto {
    /// The session file written in the folder.
    pub session_path: String,
    /// The session with every file now pointing at its copy.
    pub session: crate::session::SessionFile,
    pub copied: usize,
    pub already_there: usize,
    pub bytes: u64,
    /// Files that could not be found and so were not copied.
    pub missing: Vec<String>,
}
