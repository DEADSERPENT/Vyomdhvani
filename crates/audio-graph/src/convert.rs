//! From one speaker layout to another (M3, F02-006 and F02-008): every channel goes to its own speaker where the target has one, and is
//! folded into the nearest ones where it has not. The fold levels follow ITU-R BS.775 and can be set.

use audio_types::{ChannelLayout, SpeakerPosition};

/// At or below this the LFE is left out of a fold.
pub const LFE_OFF_DB: f32 = -60.0;

/// How channels without a speaker of their own are folded into the others.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoldSettings {
    /// Centre into left and right, dB.
    pub centre_db: f32,
    /// Surrounds into the fronts, dB.
    pub surround_db: f32,
    /// Overhead speakers into the ones below them, dB.
    pub height_db: f32,
    /// The LFE channel into left and right, dB; at -60 it is left out.
    pub lfe_db: f32,
    /// Turn the result down by as much as could add up, so that full-scale channels cannot clip.
    pub headroom: bool,
}

impl FoldSettings {
    pub const DEFAULT: Self = Self {
        centre_db: -3.0,
        surround_db: -3.0,
        height_db: -3.0,
        lfe_db: LFE_OFF_DB,
        headroom: true,
    };
}

impl Default for FoldSettings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// -3 dB is meant as half the power, as the standard has it.
fn lin(db: f32) -> f32 {
    if db == -3.0 {
        std::f32::consts::FRAC_1_SQRT_2
    } else if db <= LFE_OFF_DB {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

const MAX_CH: usize = 12;
type Matrix = [f32; MAX_CH * MAX_CH];

/// The weights `[to * MAX_CH + from]` of a conversion.
fn weights(from: ChannelLayout, to: ChannelLayout, f: &FoldSettings) -> Matrix {
    use SpeakerPosition::*;
    let (src, dst) = (from.positions(), to.positions());
    let at = |p: SpeakerPosition| dst.iter().position(|q| *q == p);
    let surround = |side: SpeakerPosition, back: SpeakerPosition| at(side).or(at(back));
    let mut m = [0.0f32; MAX_CH * MAX_CH];
    // the single surround pair of 5.1 stands beside the listener, wherever the file format says it is
    let one_pair = !(src.contains(&SideLeft) && src.contains(&BackLeft));
    let (c, s, h, l) = (
        lin(f.centre_db),
        lin(f.surround_db),
        lin(f.height_db),
        lin(f.lfe_db),
    );
    let (left, right) = (at(FrontLeft), at(FrontRight));
    for (i, p) in src.iter().enumerate() {
        let mut to = |o: Option<usize>, g: f32| {
            if let Some(o) = o {
                m[o * MAX_CH + i] += g;
            }
        };
        let own = at(*p);
        match p {
            BackLeft | SideLeft if one_pair => match surround(SideLeft, BackLeft) {
                Some(o) => to(Some(o), 1.0),
                None => to(left, s),
            },
            BackRight | SideRight if one_pair => match surround(SideRight, BackRight) {
                Some(o) => to(Some(o), 1.0),
                None => to(right, s),
            },
            _ if own.is_some() => to(own, 1.0),
            FrontLeft | FrontLeftOfCenter => to(left, 1.0),
            FrontRight | FrontRightOfCenter => to(right, 1.0),
            FrontCenter => {
                to(left, c);
                to(right, c);
            }
            Lfe => {
                to(left, l);
                to(right, l);
            }
            BackLeft | SideLeft => match surround(SideLeft, BackLeft) {
                Some(o) => to(Some(o), 1.0),
                None => to(left, s),
            },
            BackRight | SideRight => match surround(SideRight, BackRight) {
                Some(o) => to(Some(o), 1.0),
                None => to(right, s),
            },
            TopFrontLeft => to(left, h),
            TopFrontRight => to(right, h),
            TopBackLeft => to(at(BackLeft).or(at(SideLeft)).or(left), h),
            TopBackRight => to(at(BackRight).or(at(SideRight)).or(right), h),
        }
    }
    if f.headroom {
        let worst = m
            .chunks_exact(MAX_CH)
            .map(|row| row.iter().sum::<f32>())
            .fold(1.0f32, f32::max);
        if worst > 1.0 {
            m.iter_mut().for_each(|w| *w /= worst);
        }
    }
    m
}

/// Converts interleaved audio between two layouts. A change of the fold glides, so it never clicks.
pub(crate) struct Converter {
    from: ChannelLayout,
    to: ChannelLayout,
    fold: FoldSettings,
    now: Matrix,
    target: Matrix,
    k: f32,
    settled: bool,
    /// Nothing has been processed yet: a setting made now takes effect at once.
    fresh: bool,
}

impl Converter {
    pub fn new(sample_rate: u32, from: ChannelLayout, to: ChannelLayout) -> Self {
        let m = weights(from, to, &FoldSettings::DEFAULT);
        Self {
            from,
            to,
            fold: FoldSettings::DEFAULT,
            now: m,
            target: m,
            k: 1.0 - (-1.0 / (0.01 * sample_rate as f32)).exp(),
            settled: true,
            fresh: true,
        }
    }

    pub fn set_fold(&mut self, f: FoldSettings) {
        if f == self.fold {
            return;
        }
        self.fold = f;
        self.target = weights(self.from, self.to, &f);
        if self.fresh {
            self.now = self.target;
        } else {
            self.settled = false;
        }
    }

    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        self.fresh = false;
        let (n, o) = (self.from.channel_count(), self.to.channel_count());
        for (fin, fout) in input.chunks_exact(n).zip(output.chunks_exact_mut(o)) {
            if !self.settled {
                let mut far = 0.0f32;
                for (a, b) in self.now.iter_mut().zip(&self.target) {
                    *a += self.k * (b - *a);
                    far = far.max((b - *a).abs());
                }
                if far < 1e-6 {
                    self.now = self.target;
                    self.settled = true;
                }
            }
            for (row, out) in self.now.chunks_exact(MAX_CH).zip(fout.iter_mut()) {
                *out = row.iter().zip(fin).map(|(w, x)| w * x).sum();
            }
        }
    }
}
