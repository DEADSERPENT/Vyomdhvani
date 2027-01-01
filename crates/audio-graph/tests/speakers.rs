//! Speaker calibration in the whole graph: it changes what comes out, and nothing that is measured.

use audio_graph::{reference, Graph, GraphConfig, GraphParams, Mode, Speakers};
use audio_types::ChannelLayout;
use audio_upmix::UpmixParams;

const RATE: u32 = 48000;

fn input() -> Vec<f32> {
    (0..RATE as usize)
        .flat_map(|i| {
            let t = i as f32 / RATE as f32;
            [
                (t * 1370.0).sin() * 0.4,
                (t * 2210.0).sin() * 0.3 + (t * 400.0).sin() * 0.2,
            ]
        })
        .collect()
}

fn config(s: Speakers) -> GraphConfig {
    let mut c = GraphConfig::new(Mode::Upmix(UpmixParams::default()));
    c.params = GraphParams {
        speakers: s,
        ..GraphParams::default()
    };
    c
}

#[test]
fn speakers_change_the_output_and_not_the_meters_in_both_engines() {
    let x = input();
    let n = RATE as usize;
    let mut s = Speakers::FLAT;
    s.trim_db[0] = -6.0;
    s.delay_ms[1] = 10.0;
    s.invert = 1 << 4;
    let run = |s: Speakers| {
        let mut g = Graph::new(RATE, 2, ChannelLayout::Surround51, config(s), 512).unwrap();
        let mut old =
            reference::Graph::new(RATE, 2, ChannelLayout::Surround51, config(s), 512).unwrap();
        let (mut a, mut b) = (vec![0.0; n * 6], vec![0.0; n * 6]);
        for ((i, o), r) in x
            .chunks(2 * 512)
            .zip(a.chunks_mut(6 * 512))
            .zip(b.chunks_mut(6 * 512))
        {
            g.process(i, o);
            old.process(i, r);
        }
        assert_eq!(a, b, "the two engines agree");
        let peaks = g.meters().take_peaks();
        (a, peaks)
    };
    let (flat, flat_peaks) = run(Speakers::FLAT);
    let (out, peaks) = run(s);
    assert_eq!(flat_peaks, peaks);
    assert!(peaks[0] > 0.1 && peaks[4] > 0.01);
    let half = 10f32.powf(-6.0 / 20.0);
    for f in 480..n {
        assert!((out[f * 6] - flat[f * 6] * half).abs() < 1e-6);
        assert_eq!(out[f * 6 + 1], flat[(f - 480) * 6 + 1]);
        assert_eq!(out[f * 6 + 2], flat[f * 6 + 2]);
        assert_eq!(out[f * 6 + 4], -flat[f * 6 + 4]);
    }
}
