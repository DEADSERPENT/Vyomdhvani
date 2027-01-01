//! Speaker calibration: a level, a delay and a polarity for each output, for listening only.
//!
//! It comes after the limiter and after the meters, so the programme that is measured and exported is never changed by the room
//! it is heard in. Levels only go down: a calibrated output cannot exceed the limiter's ceiling.

pub const SPEAKERS: usize = 16;
/// The longest delay: about 10 m of sound in air.
pub const MAX_DELAY_MS: f32 = 30.0;
/// The deepest trim of one speaker, and of all of them together.
pub const MIN_TRIM_DB: f32 = -24.0;
pub const MIN_LEVEL_DB: f32 = -60.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speakers {
    /// All speakers together, dB, at most 0.
    pub level_db: f32,
    /// Each speaker, dB, at most 0.
    pub trim_db: [f32; SPEAKERS],
    pub delay_ms: [f32; SPEAKERS],
    /// Bit `n` turns the polarity of channel `n` over.
    pub invert: u16,
}

impl Speakers {
    pub const FLAT: Self = Self {
        level_db: 0.0,
        trim_db: [0.0; SPEAKERS],
        delay_ms: [0.0; SPEAKERS],
        invert: 0,
    };

    fn gain(&self, c: usize) -> f32 {
        let clean = |v: f32, low: f32| {
            if v.is_finite() {
                v.clamp(low, 0.0)
            } else {
                0.0
            }
        };
        let db = clean(self.level_db, MIN_LEVEL_DB) + clean(self.trim_db[c], MIN_TRIM_DB);
        let g = if db == 0.0 {
            1.0
        } else {
            10f32.powf(db / 20.0)
        };
        if self.invert >> c & 1 == 1 {
            -g
        } else {
            g
        }
    }

    fn frames(&self, c: usize, rate: u32) -> usize {
        let ms = self.delay_ms[c];
        if ms.is_finite() {
            (ms.clamp(0.0, MAX_DELAY_MS) as f64 * 0.001 * rate as f64).round() as usize
        } else {
            0
        }
    }
}

impl Default for Speakers {
    fn default() -> Self {
        Self::FLAT
    }
}

/// Applies [`Speakers`]. Levels glide and delays cross over, so a change never clicks. Flat settings pass bit for bit.
pub(crate) struct SpeakerStage {
    rate: u32,
    channels: usize,
    /// The last frames that went in, interleaved; a power of two long.
    ring: Vec<f32>,
    mask: usize,
    pos: usize,
    gain: [f32; SPEAKERS],
    gain_to: [f32; SPEAKERS],
    delay: [usize; SPEAKERS],
    /// The delay being crossed over to.
    next: [usize; SPEAKERS],
    delay_to: [usize; SPEAKERS],
    fade: [f32; SPEAKERS],
    k: f32,
    step: f32,
    fresh: bool,
}

impl SpeakerStage {
    pub fn new(rate: u32, channels: usize) -> Self {
        let longest = (MAX_DELAY_MS as f64 * 0.001 * rate as f64).ceil() as usize + 2;
        let frames = longest.next_power_of_two();
        Self {
            rate,
            channels,
            ring: vec![0.0; frames * channels],
            mask: frames - 1,
            pos: 0,
            gain: [1.0; SPEAKERS],
            gain_to: [1.0; SPEAKERS],
            delay: [0; SPEAKERS],
            next: [0; SPEAKERS],
            delay_to: [0; SPEAKERS],
            fade: [0.0; SPEAKERS],
            k: 1.0 - (-1.0 / (0.005 * rate as f32)).exp(),
            step: 1.0 / (0.01 * rate as f32),
            fresh: true,
        }
    }

    pub fn set(&mut self, s: &Speakers) {
        for c in 0..SPEAKERS {
            self.gain_to[c] = s.gain(c);
            self.delay_to[c] = s.frames(c, self.rate);
        }
        if self.fresh {
            self.gain = self.gain_to;
            self.delay = self.delay_to;
            self.next = self.delay_to;
        }
    }

    pub fn reset(&mut self) {
        self.ring.fill(0.0);
    }

    pub fn process(&mut self, io: &mut [f32]) {
        self.fresh = false;
        let ch = self.channels;
        let n = ch.min(SPEAKERS);
        let flat = (0..n).all(|c| {
            self.gain[c] == 1.0
                && self.gain_to[c] == 1.0
                && self.delay[c] == 0
                && self.next[c] == 0
                && self.delay_to[c] == 0
        });
        for frame in io.chunks_exact_mut(ch) {
            let at = self.pos & self.mask;
            self.ring[at * ch..(at + 1) * ch].copy_from_slice(frame);
            if !flat {
                for (c, s) in frame.iter_mut().enumerate().take(n) {
                    let tap = |d: usize| self.ring[(self.pos.wrapping_sub(d) & self.mask) * ch + c];
                    let mut v = tap(self.delay[c]);
                    if self.next[c] != self.delay[c] {
                        self.fade[c] += self.step;
                        v += (tap(self.next[c]) - v) * self.fade[c].min(1.0);
                        if self.fade[c] >= 1.0 {
                            self.delay[c] = self.next[c];
                        }
                    } else if self.delay_to[c] != self.delay[c] {
                        self.next[c] = self.delay_to[c];
                        self.fade[c] = 0.0;
                    }
                    let g = &mut self.gain[c];
                    *g += self.k * (self.gain_to[c] - *g);
                    if (self.gain_to[c] - *g).abs() < 1e-5 {
                        *g = self.gain_to[c];
                    }
                    *s = v * *g;
                }
            }
            self.pos = self.pos.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(frames: usize, ch: usize) -> Vec<f32> {
        let mut x = 0x2545_F491u32;
        (0..frames * ch)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as f32 / u32::MAX as f32 - 0.5
            })
            .collect()
    }

    fn run(stage: &mut SpeakerStage, input: &[f32], ch: usize, sizes: &[usize]) -> Vec<f32> {
        let mut out = input.to_vec();
        let (mut at, mut i) = (0, 0);
        while at < out.len() {
            let n = (sizes[i % sizes.len()] * ch).min(out.len() - at);
            stage.process(&mut out[at..at + n]);
            at += n;
            i += 1;
        }
        out
    }

    #[test]
    fn flat_settings_pass_bit_for_bit() {
        let x = noise(5000, 6);
        let mut s = SpeakerStage::new(48000, 6);
        s.set(&Speakers::FLAT);
        assert_eq!(run(&mut s, &x, 6, &[480, 7, 1]), x);
    }

    #[test]
    fn each_speaker_gets_its_level_delay_and_polarity_to_the_sample() {
        let mut p = Speakers::FLAT;
        p.level_db = -6.0;
        p.trim_db[1] = -3.0;
        p.delay_ms[1] = 10.0;
        p.delay_ms[3] = 30.0;
        p.invert = 1 << 2;
        let (ch, x) = (6, noise(6000, 6));
        let mut s = SpeakerStage::new(48000, ch);
        s.set(&p);
        let y = run(&mut s, &x, ch, &[480, 33, 1, 1024]);
        for (c, (db, delay, sign)) in [
            (-6.0, 0, 1.0),
            (-9.0, 480, 1.0),
            (-6.0, 0, -1.0),
            (-6.0, 1440, 1.0),
        ]
        .into_iter()
        .enumerate()
        {
            let g = 10f32.powf(db / 20.0) * sign;
            for f in 0..6000 {
                let want = if f < delay {
                    0.0
                } else {
                    x[(f - delay) * ch + c] * g
                };
                assert!((y[f * ch + c] - want).abs() < 1e-6, "channel {c} frame {f}");
            }
        }
    }

    #[test]
    fn nothing_makes_an_output_louder_or_breaks_it() {
        let x = noise(4000, 2);
        for v in [12.0, f32::NAN, f32::INFINITY, -1e9] {
            let mut p = Speakers::FLAT;
            p.level_db = v;
            p.trim_db = [v; SPEAKERS];
            p.delay_ms = [v; SPEAKERS];
            let mut s = SpeakerStage::new(44100, 2);
            s.set(&p);
            let top = x.iter().fold(0f32, |a, b| a.max(b.abs()));
            for y in run(&mut s, &x, 2, &[256]) {
                assert!(y.is_finite() && y.abs() <= top + 1e-6);
            }
        }
    }

    #[test]
    fn a_change_while_playing_makes_no_click() {
        // a slow sine has small steps from sample to sample; a click would be a large one
        let rate = 48000;
        let x: Vec<f32> = (0..rate as usize)
            .map(|i| (i as f32 * std::f32::consts::TAU * 100.0 / rate as f32).sin() * 0.5)
            .collect();
        let mut s = SpeakerStage::new(rate, 1);
        s.set(&Speakers::FLAT);
        let mut out = x.clone();
        for (i, block) in out.chunks_mut(480).enumerate() {
            let mut p = Speakers::FLAT;
            p.delay_ms[0] = if i % 20 < 10 { 0.0 } else { 7.3 };
            p.trim_db[0] = if i % 14 < 7 { 0.0 } else { -12.0 };
            p.invert = u16::from(i % 30 > 15);
            s.set(&p);
            s.process(block);
        }
        let step = out.windows(2).fold(0f32, |a, w| a.max((w[1] - w[0]).abs()));
        assert!(step < 0.02, "largest step {step}");
    }

    #[test]
    fn a_change_settles_on_the_exact_setting() {
        let x = noise(48000, 2);
        let mut s = SpeakerStage::new(48000, 2);
        s.set(&Speakers::FLAT);
        let mut y = x.clone();
        s.process(&mut y[..2000]);
        let mut p = Speakers::FLAT;
        p.delay_ms[0] = 5.0;
        s.set(&p);
        s.process(&mut y[2000..]);
        for f in 24000..48000 {
            assert_eq!(y[f * 2], x[(f - 240) * 2]);
            assert_eq!(y[f * 2 + 1], x[f * 2 + 1]);
        }
    }
}
