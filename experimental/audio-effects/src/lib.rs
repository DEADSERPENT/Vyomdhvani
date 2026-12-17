//! The effects rack as a unit: the eight reorderable effects, their settings, names and default order.
//! The processors live in `audio-dsp`; this crate is how the rest of the system talks about them, including the
//! stage metadata the UI and sessions use, so those never drift from the engine.

pub use audio_dsp::fx::{
    valid_order, CompSettings, CrossfeedSettings, DelaySettings, FilterSettings, FxChain, FxSettings, ModKind, ModSettings,
    ReverbSettings, SatSettings, WidthSettings, DEFAULT_ORDER, STAGES,
};

/// What one stage of the rack is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageInfo {
    /// The number used in `FxSettings::order`.
    pub index: u8,
    pub key: &'static str,
    pub name: &'static str,
    /// True when the stage is meaningful only on a two-channel signal.
    pub stereo_only: bool,
}

/// All stages in index order. The order here is the engine's numbering (see `FxSettings::order`).
pub const STAGE_INFO: [StageInfo; STAGES] = [
    StageInfo { index: 0, key: "filters", name: "High / low-pass", stereo_only: false },
    StageInfo { index: 1, key: "comp", name: "Compressor", stereo_only: false },
    StageInfo { index: 2, key: "sat", name: "Saturation", stereo_only: false },
    StageInfo { index: 3, key: "width", name: "Stereo width", stereo_only: true },
    StageInfo { index: 4, key: "crossfeed", name: "Crossfeed", stereo_only: true },
    StageInfo { index: 5, key: "modulation", name: "Modulation", stereo_only: false },
    StageInfo { index: 6, key: "delay", name: "Delay", stereo_only: false },
    StageInfo { index: 7, key: "reverb", name: "Reverb", stereo_only: false },
];

pub fn stage_by_key(key: &str) -> Option<&'static StageInfo> {
    STAGE_INFO.iter().find(|s| s.key == key)
}

/// Whether a stage is switched on in `s`.
pub fn stage_enabled(s: &FxSettings, index: u8) -> bool {
    match index {
        0 => s.filters.hp_enabled || s.filters.lp_enabled,
        1 => s.comp.enabled,
        2 => s.sat.enabled,
        3 => s.width.enabled,
        4 => s.crossfeed.enabled,
        5 => s.modulation.enabled,
        6 => s.delay.enabled,
        7 => s.reverb.enabled,
        _ => false,
    }
}

/// The stages that are on, in the order they will run.
pub fn active_chain(s: &FxSettings) -> Vec<&'static StageInfo> {
    let order = if valid_order(&s.order) { s.order } else { DEFAULT_ORDER };
    order.iter().map(|i| &STAGE_INFO[*i as usize]).filter(|st| stage_enabled(s, st.index)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stage_table_matches_the_engine_numbering() {
        assert_eq!(STAGE_INFO.len(), STAGES);
        for (i, s) in STAGE_INFO.iter().enumerate() {
            assert_eq!(s.index as usize, i);
        }
        assert_eq!(DEFAULT_ORDER, [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(stage_by_key("reverb").unwrap().index, 7);
        assert!(stage_by_key("nope").is_none());
    }

    #[test]
    fn the_stage_flags_follow_the_settings() {
        let mut s = FxSettings::OFF;
        assert!((0..8).all(|i| !stage_enabled(&s, i)));
        s.filters.lp_enabled = true;
        s.sat.enabled = true;
        s.reverb.enabled = true;
        assert_eq!((0..8).filter(|i| stage_enabled(&s, *i)).collect::<Vec<_>>(), vec![0, 2, 7]);
        assert!(!stage_enabled(&s, 9));
    }

    #[test]
    fn the_active_chain_runs_in_the_chosen_order_and_falls_back_for_a_bad_one() {
        let mut s = FxSettings::OFF;
        s.sat.enabled = true;
        s.filters.hp_enabled = true;
        s.order = [2, 0, 1, 3, 4, 5, 6, 7];
        assert_eq!(active_chain(&s).iter().map(|x| x.key).collect::<Vec<_>>(), vec!["sat", "filters"]);
        s.order = [0, 0, 1, 2, 3, 4, 5, 6]; // not a permutation
        assert_eq!(active_chain(&s).iter().map(|x| x.key).collect::<Vec<_>>(), vec!["filters", "sat"], "default order");
    }

    #[test]
    fn the_rack_is_a_bit_exact_bypass_with_everything_off() {
        let mut chain = FxChain::new(48000, 2, 1024);
        chain.set(&FxSettings::OFF);
        let src: Vec<f32> = (0..2048).map(|i| ((i as f32) * 0.01).sin() * 0.5).collect();
        let mut x = src.clone();
        chain.process(&mut x);
        assert_eq!(x, src);
    }
}
