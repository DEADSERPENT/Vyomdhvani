//! Matrix decoding (F02-007): sounds encoded into two channels come back out of the speakers they were meant for.

use audio_types::ChannelLayout::{self, *};
use audio_upmix::{Decode, UpmixParams, Upmixer};

const RATE: u32 = 48_000;
const A: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// Everything steered, nothing coloured: the decoder alone.
fn plain() -> UpmixParams {
    UpmixParams {
        centre_level: 1.0,
        surround_level: 1.0,
        decorrelation: 0.0,
        rear_delay_ms: 0.0,
        rear_cut_hz: 20_000.0,
        decode: Decode::Matrix,
        ..UpmixParams::clean()
    }
}

fn noise(seed: u64) -> impl FnMut() -> f64 {
    let mut x = seed;
    // softened, so the gentle high cut of the surrounds does not count against them
    let mut z = 0.0;
    move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        z += 0.05 * ((x as f64 / u64::MAX as f64 - 0.5) - z);
        z
    }
}

/// Left, right, centre and surround as an encoder puts them into two channels.
fn encode(l: f64, r: f64, c: f64, s: f64) -> [f32; 2] {
    [(l + A * c + A * s) as f32, (r + A * c - A * s) as f32]
}

/// Power of each output in the second half, over the power of the source.
fn powers(to: ChannelLayout, p: UpmixParams, mix: [f64; 4]) -> Vec<f64> {
    let n = RATE as usize;
    let mut make = noise(0x9e37_79b9);
    let src: Vec<f64> = (0..n).map(|_| make()).collect();
    let x: Vec<f32> = src
        .iter()
        .flat_map(|v| encode(v * mix[0], v * mix[1], v * mix[2], v * mix[3]))
        .collect();
    let ch = to.channel_count();
    let mut y = vec![0.0; n * ch];
    Upmixer::new(RATE, to, p).unwrap().process(&x, &mut y);
    let of: f64 = src[n / 2..].iter().map(|v| v * v).sum();
    (0..ch)
        .map(|c| {
            y[n / 2 * ch..]
                .iter()
                .skip(c)
                .step_by(ch)
                .map(|v| (*v as f64).powi(2))
                .sum::<f64>()
                / of
        })
        .collect()
}

fn db(p: f64) -> f64 {
    10.0 * (p + 1e-12).log10()
}

#[test]
fn each_direction_comes_back_alone_and_at_its_level() {
    // FL FR FC LFE and the surrounds
    for (to, surrounds) in [(Surround51, 4..6), (Surround71, 4..8)] {
        for (name, mix, home) in [
            ("left", [1.0, 0.0, 0.0, 0.0], 0..1),
            ("right", [0.0, 1.0, 0.0, 0.0], 1..2),
            ("centre", [0.0, 0.0, 1.0, 0.0], 2..3),
            ("surround", [0.0, 0.0, 0.0, 1.0], surrounds.clone()),
        ] {
            let p = powers(to, plain(), mix);
            let at_home: f64 = p[home.clone()].iter().sum();
            let level = db(at_home);
            assert!(level.abs() < 0.5, "{name} in {to}: {level:.2} dB");
            for (c, v) in p.iter().enumerate().filter(|(c, _)| !home.contains(c)) {
                let gap = level - db(*v);
                assert!(
                    gap > 30.0,
                    "{name} in {to}: only {gap:.1} dB over output {c}"
                );
            }
        }
    }
}

#[test]
fn a_plain_stereo_image_keeps_its_power_and_its_sides() {
    // two unrelated sides, no centre and no surround
    let n = RATE as usize;
    let (mut a, mut b) = (noise(77), noise(99_991));
    let x: Vec<f32> = (0..n).flat_map(|_| [a() as f32, b() as f32]).collect();
    let mut y = vec![0.0; n * 6];
    Upmixer::new(RATE, Surround51, plain())
        .unwrap()
        .process(&x, &mut y);
    let power = |v: &[f32]| v.iter().map(|s| (*s as f64).powi(2)).sum::<f64>();
    let change = db(power(&y[n * 3..]) / power(&x[n..]));
    assert!(change.abs() < 1.0, "{change:.2} dB");
}

#[test]
fn switching_the_decoder_while_it_plays_makes_no_click() {
    let mut u = Upmixer::new(RATE, Surround51, UpmixParams::clean()).unwrap();
    let tone = |i: usize| (i as f64 * 0.02).sin() * 0.4;
    let x: Vec<f32> = (0..24_000)
        .flat_map(|i| encode(tone(i), 0.0, 0.0, tone(i) * 0.7))
        .collect();
    let mut y = vec![0.0f32; 24_000 * 6];
    u.process(&x[..24_000], &mut y[..72_000]);
    u.set_params(plain());
    u.process(&x[24_000..], &mut y[72_000..]);
    for c in 0..6 {
        let v: Vec<f32> = y.iter().skip(c).step_by(6).copied().collect();
        let step = |r: std::ops::Range<usize>| {
            v[r].windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0f32, f32::max)
        };
        let steady = step(6_000..11_900).max(step(18_000..24_000)).max(0.004);
        assert!(
            step(11_900..18_000) < steady * 1.6,
            "output {c}: {} against {steady}",
            step(11_900..18_000)
        );
    }
}
