//! Downmixing and layout conversion (F02-006, F02-008), measured by putting a level on one channel at a time.

use audio_graph::{FoldSettings, Graph, GraphConfig, GraphParams, Mode};
use audio_types::ChannelLayout::{self, *};
use audio_types::SpeakerPosition;
use audio_upmix::UpmixParams;

const RATE: u32 = 48_000;

fn params(fold: FoldSettings) -> GraphParams {
    GraphParams {
        limiter_enabled: false,
        fold,
        ..Default::default()
    }
}

/// Steady level of every output with 0.25 on channel `c` alone, as a gain.
fn gains(
    from: ChannelLayout,
    to: ChannelLayout,
    mode: Mode,
    fold: FoldSettings,
    c: usize,
) -> Vec<f64> {
    let n = from.channel_count();
    let mut cfg = GraphConfig::new(mode);
    cfg.params = params(fold);
    let mut g = Graph::new(RATE, n, to, cfg, 512).unwrap();
    let mut x = vec![0.0f32; 4096 * n];
    x.iter_mut().skip(c).step_by(n).for_each(|v| *v = 0.25);
    let mut y = vec![0.0f32; 4096 * to.channel_count()];
    g.process(&x, &mut y);
    y[y.len() - to.channel_count()..]
        .iter()
        .map(|v| *v as f64 / 0.25)
        .collect()
}

fn table(from: ChannelLayout, to: ChannelLayout, mode: Mode, fold: FoldSettings) -> Vec<Vec<f64>> {
    (0..from.channel_count())
        .map(|c| gains(from, to, mode, fold, c))
        .collect()
}

fn near(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
}

const RAW: FoldSettings = FoldSettings {
    headroom: false,
    ..FoldSettings::DEFAULT
};

#[test]
fn the_stereo_fold_is_the_itu_one_and_each_level_can_be_set() {
    let a = std::f64::consts::FRAC_1_SQRT_2;
    let want = |c: f64, s: f64, l: f64, k: f64| {
        [[1.0, 0.0], [0.0, 1.0], [c, c], [l, l], [s, 0.0], [0.0, s]].map(|r| r.map(|g| g / k))
    };
    let check = |fold, want: [[f64; 2]; 6]| {
        for (c, w) in want.iter().enumerate() {
            let g = gains(Surround51, Stereo, Mode::Bypass, fold, c);
            assert!(near(&g, w), "channel {c}: {g:?}, not {w:?}");
        }
    };
    check(RAW, want(a, a, 0.0, 1.0));
    check(FoldSettings::DEFAULT, want(a, a, 0.0, 1.0 + 2.0 * a));
    let db = |v: f64| 10f64.powf(v / 20.0);
    let set = FoldSettings {
        centre_db: -4.5,
        surround_db: -6.0,
        lfe_db: 4.0,
        ..RAW
    };
    check(set, want(db(-4.5), db(-6.0), db(4.0), 1.0));
}

#[test]
fn full_scale_on_every_channel_never_clips_with_the_headroom_kept() {
    for from in [Surround51, Surround71, Surround714] {
        for to in [Stereo, Surround51, Surround71] {
            let mode = Mode::Upmix(UpmixParams::clean());
            for lfe_db in [-60.0, 6.0] {
                let fold = FoldSettings {
                    lfe_db,
                    ..Default::default()
                };
                let t = table(from, to, mode, fold);
                for o in 0..to.channel_count() {
                    let sum: f64 = t.iter().map(|row| row[o]).sum();
                    assert!(sum < 1.0 + 1e-5, "{from} to {to}, output {o}: {sum}");
                }
            }
        }
    }
}

/// Any layout can become any other: nothing is lost on the way but an LFE that was left out, and nothing changes sides.
#[test]
fn every_layout_converts_to_every_other_and_nothing_is_lost_or_changes_sides() {
    use SpeakerPosition::*;
    let side = |p: &SpeakerPosition| match p {
        FrontLeft | BackLeft | SideLeft | FrontLeftOfCenter | TopFrontLeft | TopBackLeft => -1,
        FrontCenter | Lfe => 0,
        _ => 1,
    };
    for from in [Surround51, Surround71, Surround714] {
        for to in [Stereo, Surround51, Surround51Side, Surround71] {
            let t = table(from, to, Mode::Upmix(UpmixParams::clean()), RAW);
            for (p, row) in from.positions().iter().zip(&t) {
                let heard: f64 = row.iter().sum();
                assert_eq!(
                    heard > 0.1,
                    *p != Lfe || to != Stereo,
                    "{from} to {to}: {p:?} {row:?}"
                );
                for (q, g) in to.positions().iter().zip(row) {
                    assert!(*g >= 0.0 && *g <= 1.0 + 1e-6);
                    assert!(*g < 1e-9 || side(p) * side(q) >= 0, "{p:?} is in {q:?}");
                    // the LFE holds only what was LFE
                    assert!(*g < 1e-9 || (*q == Lfe) == (*p == Lfe) || to == Stereo);
                }
            }
        }
    }
}

#[test]
fn five_one_to_seven_one_and_back_is_the_same_audio() {
    let mode = Mode::Upmix(UpmixParams::clean());
    let make = |n: usize, to| {
        let mut cfg = GraphConfig::new(mode);
        cfg.params = params(RAW);
        Graph::new(RATE, n, to, cfg, 512).unwrap()
    };
    let x: Vec<f32> = (0..6000).map(|i| (i as f32 * 0.37).sin() * 0.4).collect();
    let mut seven = vec![0.0; 8000];
    make(6, Surround71).process(&x, &mut seven);
    // the surrounds stand at the sides and the rears are silent
    assert!(seven
        .chunks(8)
        .zip(x.chunks(6))
        .all(|(o, i)| o[4] == 0.0 && o[5] == 0.0 && o[6] == i[4] && o[7] == i[5]));
    let mut five = vec![0.0; 6000];
    make(8, Surround51).process(&seven, &mut five);
    assert!(five == x);
    // the same layout is a copy
    let mut same = vec![0.0; 6000];
    make(6, Surround51).process(&x, &mut same);
    assert!(same == x);
}

#[test]
fn a_change_of_the_fold_glides_without_a_step() {
    let mut cfg = GraphConfig::new(Mode::Bypass);
    cfg.params = params(RAW);
    let mut g = Graph::new(RATE, 6, Stereo, cfg, 512).unwrap();
    let mut x = vec![0.0f32; 4800 * 6];
    x.iter_mut().skip(2).step_by(6).for_each(|v| *v = 0.5);
    let mut y = vec![0.0f32; 9600];
    g.process(&x, &mut y);
    let last = y[9598];
    g.set_params(&params(FoldSettings {
        centre_db: -60.0,
        ..RAW
    }));
    g.process(&x, &mut y);
    let mut prev = last;
    for f in y.chunks(2) {
        assert!((f[0] - prev).abs() < 0.002, "{} after {prev}", f[0]);
        prev = f[0];
    }
    // ten time constants on, e^-10 of the step is left; after that it is exactly where it was sent
    assert!(prev.abs() < 3e-5, "{prev}");
    g.process(&x, &mut y);
    assert_eq!(y[9598], 0.0);
}
