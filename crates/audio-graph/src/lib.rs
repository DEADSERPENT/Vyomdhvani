//! The application's DSP graph. Live playback and offline export run exactly this code.
//!
//! `Graph` is the signal path on the graph engine (`audio-core`): input, EQ, effects rack, spatial mode, bass management, output gain,
//! true-peak limiter and meters, as stages of an executor graph (see `engine.rs`). `reference::Graph` is the serial engine it replaced,
//! kept unchanged: the tests require the two to produce identical samples. Mode changes are built off-thread as a `Chain`, installed
//! at a block boundary and crossfaded; the retired chain is handed back so it is never freed on the render thread.
//!
//! Latency compensation: HRTF modes add one 128-frame block of delay. A chain can be padded to a common latency (`pad_latency`), so
//! switching modes never comb-filters during the crossfade.

mod convert;
pub mod objects;
pub mod space;
pub use convert::{FoldSettings, LFE_OFF_DB};
pub use objects::{ObjectPos, ObjectsParams, ObjectsProc, MAX_OBJECTS};
pub use space::{Motion, Room, Scene, SpaceParams};

pub use audio_hrtf::{
    availability as hrtf_availability, current_hrtf, select_default_hrtf, select_sofa,
    Availability as HrtfAvailability, BinauralOrbitParams, HrtfChoice,
};

mod engine;
mod legacy;
mod speakers;

pub use engine::{Graph, StageInfo};
pub use legacy::{
    prepare_chain, prepare_chain_padded, Chain, EqSettings, GraphConfig, GraphParams, Mode,
    Monitor, MonitorCheck, CROSSFADE_MS, HRTF_BLOCK_LATENCY, MAX_OWN_EQ,
};
pub use speakers::{Speakers, MAX_DELAY_MS, SPEAKERS};

/// The serial engine the graph engine replaced, kept as the reference it is compared against.
pub mod reference {
    pub use crate::legacy::Graph;
}
