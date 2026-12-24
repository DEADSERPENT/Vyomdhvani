//! Stereo-to-5.1/7.1 upmix and a separate bass-management stage (blueprint 7.4, 7.5).
//!
//! This is an upmix: it distributes the existing stereo content. It does not recover discrete
//! surround channels. All coefficients here are tuning starting points, not industry constants.

use audio_dsp::Lr4;
use audio_types::{ChannelLayout, SpeakerPosition};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LfeMode {
    /// Silent LFE (default). Bass management is a separate stage.
    Off,
    /// Low-passed mid signal fed to LFE. Explicit user choice only.
    Synthetic { crossover_hz: f32, level_db: f32 },
}

/// What the surrounds of a stereo source are taken from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Decode {
    /// Any stereo recording: its ambience goes to the surrounds.
    #[default]
    Ambience,
    /// A stereo signal with surround encoded in it (Lt/Rt): what is out of phase between the sides was surround and goes back there,
    /// what is in phase was centre. The stronger of them is steered away from the other speakers.
    Matrix,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UpmixParams {
    /// Fraction of the correlated centre content moved to FC, 0..1.
    pub centre_level: f32,
    /// Ambient surround level, 0..1.
    pub surround_level: f32,
    /// 0 = surrounds carry the raw difference signal, 1 = fully all-pass decorrelated.
    pub decorrelation: f32,
    pub lfe: LfeMode,
    /// Delay of the surrounds, 0..30 ms, so the front stays in front.
    pub rear_delay_ms: f32,
    /// Gentle high cut on the surrounds, 4000..20000 Hz.
    pub rear_cut_hz: f32,
    /// Width of FL and FR around the centre, 0.5..1.5 (1 leaves them as they are).
    pub front_width: f32,
    pub decode: Decode,
}

impl UpmixParams {
    /// Low decorrelation, modest surround.
    pub fn clean() -> Self {
        Self {
            centre_level: 0.6,
            surround_level: 0.45,
            decorrelation: 0.35,
            lfe: LfeMode::Off,
            rear_delay_ms: 12.0,
            rear_cut_hz: 7500.0,
            front_width: 1.0,
            decode: Decode::Ambience,
        }
    }
    /// More ambience.
    pub fn ambient() -> Self {
        Self {
            centre_level: 0.6,
            surround_level: 0.8,
            decorrelation: 0.8,
            lfe: LfeMode::Off,
            ..Self::clean()
        }
    }
    fn clamped(self) -> Self {
        Self {
            centre_level: self.centre_level.clamp(0.0, 1.0),
            surround_level: self.surround_level.clamp(0.0, 1.0),
            decorrelation: self.decorrelation.clamp(0.0, 1.0),
            lfe: self.lfe,
            rear_delay_ms: self.rear_delay_ms.clamp(0.0, MAX_REAR_DELAY_MS),
            rear_cut_hz: self.rear_cut_hz.clamp(4000.0, 20000.0),
            front_width: self.front_width.clamp(0.5, 1.5),
            decode: self.decode,
        }
    }
}

impl Default for UpmixParams {
    fn default() -> Self {
        Self::clean()
    }
}

/// Schroeder all-pass stage: y[n] = -g x[n] + x[n-D] + g y[n-D]. Stable for |g| < 1.
struct Allpass {
    g: f32,
    xbuf: Vec<f32>,
    ybuf: Vec<f32>,
    idx: usize,
}

impl Allpass {
    fn new(delay: usize, g: f32) -> Self {
        let d = delay.max(1);
        Self {
            g,
            xbuf: vec![0.0; d],
            ybuf: vec![0.0; d],
            idx: 0,
        }
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let y = -self.g * x + self.xbuf[self.idx] + self.g * self.ybuf[self.idx];
        self.xbuf[self.idx] = x;
        self.ybuf[self.idx] = y;
        self.idx = (self.idx + 1) % self.xbuf.len();
        y
    }
}

/// Cascade of all-pass stages with bounded total delay.
struct Decorrelator {
    stages: Vec<Allpass>,
}

impl Decorrelator {
    fn new(rate: u32, delays_ms: &[f32]) -> Self {
        Self {
            stages: delays_ms
                .iter()
                .map(|ms| Allpass::new((ms * 0.001 * rate as f32) as usize, 0.5))
                .collect(),
        }
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        self.stages.iter_mut().fold(x, |v, s| s.tick(v))
    }
}

struct OnePoleLp {
    a: f32,
    z: f32,
}

impl OnePoleLp {
    fn coefficient(rate: u32, hz: f32) -> f32 {
        1.0 - (-2.0 * std::f32::consts::PI * hz / rate as f32).exp()
    }
    fn new(rate: u32, hz: f32) -> Self {
        Self {
            a: Self::coefficient(rate, hz),
            z: 0.0,
        }
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        self.z += self.a * (x - self.z);
        self.z
    }
}

/// One surround feed: decorrelator + tone-softening low-pass.
struct SurroundPath {
    dec: Decorrelator,
    lp: OnePoleLp,
}

impl SurroundPath {
    fn new(rate: u32, delays: &[f32]) -> Self {
        Self {
            dec: Decorrelator::new(rate, delays),
            lp: OnePoleLp::new(rate, 7500.0),
        }
    }
    #[inline]
    fn tick(&mut self, s: f32, decor: f32, a: f32) -> f32 {
        self.lp.a = a;
        let wet = self.dec.tick(s);
        self.lp.tick(s * (1.0 - decor) + wet * decor)
    }
}

pub struct Upmixer {
    target: ChannelLayout,
    params: UpmixParams,
    // Short-term statistics (power and cross-power) for coherence and balance.
    stat_a: f32,
    pll: f32,
    prr: f32,
    plr: f32,
    w_centre: f32,
    w_amb: f32,
    /// Matrix decoding: how much of the out-of-phase signal is steered to the surrounds, and how far the decoder is switched in.
    w_sur: f32,
    cur_matrix: f32,
    w_a: f32,
    /// The live controls glide toward `params` per sample, so a fast drag cannot produce zipper noise.
    cur_centre: f32,
    cur_surround: f32,
    cur_decor: f32,
    cur_lfe: f32,
    sample_rate: u32,
    side_l: SurroundPath,
    side_r: SurroundPath,
    rear_l: SurroundPath,
    rear_r: SurroundPath,
    lfe_xo: Lr4,
    /// The ambience on its way to the surrounds, held back by the rear delay.
    delay: Vec<f32>,
    delay_pos: usize,
    cur_delay: f32,
    cur_cut: f32,
    cur_width: f32,
    top_l: SurroundPath,
    top_r: SurroundPath,
    phase_warning: bool,
}

const MAX_REAR_DELAY_MS: f32 = 30.0;
const TOP_L_MS: [f32; 4] = [5.3, 7.3, 11.9, 17.3];
const TOP_R_MS: [f32; 4] = [5.9, 8.3, 13.1, 18.7];

const SIDE_L_MS: [f32; 4] = [2.9, 4.3, 7.9, 11.3];
const SIDE_R_MS: [f32; 4] = [3.4, 5.0, 8.7, 12.7];
const REAR_L_MS: [f32; 4] = [4.1, 6.1, 9.7, 13.9];
const REAR_R_MS: [f32; 4] = [4.7, 6.9, 10.9, 15.1];

impl Upmixer {
    pub fn new(
        sample_rate: u32,
        target: ChannelLayout,
        params: UpmixParams,
    ) -> Result<Self, String> {
        if !matches!(
            target,
            ChannelLayout::Surround51 | ChannelLayout::Surround51Side | ChannelLayout::Surround71
        ) {
            return Err(format!("upmix target must be 5.1 or 7.1, got {target}"));
        }
        let xo = Self::crossover(&params);
        let params = params.clamped();
        Ok(Self {
            target,
            params,
            cur_centre: params.centre_level,
            cur_surround: params.surround_level,
            cur_decor: params.decorrelation,
            cur_lfe: Self::lfe_target(&params),
            sample_rate,
            stat_a: 1.0 - (-1.0 / (0.05 * sample_rate as f32)).exp(),
            pll: 0.0,
            prr: 0.0,
            plr: 0.0,
            w_centre: 0.0,
            w_amb: 0.0,
            w_sur: 0.0,
            cur_matrix: Self::matrix_target(&params),
            w_a: 1.0 - (-1.0 / (0.03 * sample_rate as f32)).exp(),
            side_l: SurroundPath::new(sample_rate, &SIDE_L_MS),
            side_r: SurroundPath::new(sample_rate, &SIDE_R_MS),
            rear_l: SurroundPath::new(sample_rate, &REAR_L_MS),
            rear_r: SurroundPath::new(sample_rate, &REAR_R_MS),
            lfe_xo: Lr4::new(sample_rate, xo),
            delay: vec![0.0; (MAX_REAR_DELAY_MS * 0.001 * sample_rate as f32) as usize + 2],
            delay_pos: 0,
            cur_delay: params.rear_delay_ms * 0.001 * sample_rate as f32,
            cur_cut: OnePoleLp::coefficient(sample_rate, params.rear_cut_hz),
            cur_width: params.front_width,
            top_l: SurroundPath::new(sample_rate, &TOP_L_MS),
            top_r: SurroundPath::new(sample_rate, &TOP_R_MS),
            phase_warning: false,
        })
    }

    pub fn out_layout(&self) -> ChannelLayout {
        self.target
    }

    fn crossover(p: &UpmixParams) -> f64 {
        match p.lfe {
            LfeMode::Synthetic { crossover_hz, .. } => crossover_hz as f64,
            LfeMode::Off => 120.0,
        }
    }

    fn matrix_target(p: &UpmixParams) -> f32 {
        if p.decode == Decode::Matrix {
            1.0
        } else {
            0.0
        }
    }

    fn lfe_target(p: &UpmixParams) -> f32 {
        match p.lfe {
            LfeMode::Synthetic { level_db, .. } => audio_dsp::db_to_lin(level_db as f64) as f32,
            LfeMode::Off => 0.0,
        }
    }

    pub fn set_params(&mut self, p: UpmixParams) {
        let p = p.clamped();
        let (old_xo, new_xo) = (Self::crossover(&self.params), Self::crossover(&p));
        if (old_xo - new_xo).abs() > f64::EPSILON {
            self.lfe_xo.set_freq(self.sample_rate, new_xo);
        }
        self.params = p;
    }

    /// True while the input looks phase-inverted (L ~ -R); surrounds are muted in that case.
    pub fn phase_warning(&self) -> bool {
        self.phase_warning
    }

    /// `input` is interleaved stereo; `output` is interleaved in `out_layout()` order and must
    /// hold `frames * out_channels` samples.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        self.run(input, output, &mut [], 0.0);
    }

    /// Like [`Upmixer::process`], also making a decorrelated overhead pair from the same ambience. `height` is
    /// interleaved stereo with as many frames as `input`; `level` is how much of the ambience goes overhead.
    pub fn process_with_height(
        &mut self,
        input: &[f32],
        output: &mut [f32],
        height: &mut [f32],
        level: f32,
    ) {
        self.run(input, output, height, level.clamp(0.0, 1.0));
    }

    fn run(&mut self, input: &[f32], output: &mut [f32], height: &mut [f32], level: f32) {
        let positions = self.target.positions();
        let och = positions.len();
        let p = self.params;
        let lfe_target = Self::lfe_target(&p);
        let matrix = Self::matrix_target(&p);
        let rate = self.sample_rate;
        let delay_target = p.rear_delay_ms * 0.001 * rate as f32;
        let cut_target = OnePoleLp::coefficient(rate, p.rear_cut_hz);

        for (frame, (fin, fout)) in input
            .as_chunks::<2>()
            .0
            .iter()
            .zip(output.chunks_exact_mut(och))
            .enumerate()
        {
            let (l, r) = (fin[0], fin[1]);

            self.cur_centre += self.w_a * (p.centre_level - self.cur_centre);
            self.cur_surround += self.w_a * (p.surround_level - self.cur_surround);
            self.cur_decor += self.w_a * (p.decorrelation - self.cur_decor);
            self.cur_lfe += self.w_a * (lfe_target - self.cur_lfe);
            self.cur_delay += self.w_a * (delay_target - self.cur_delay);
            self.cur_cut += self.w_a * (cut_target - self.cur_cut);
            self.cur_width += self.w_a * (p.front_width - self.cur_width);

            self.pll += self.stat_a * (l * l - self.pll);
            self.prr += self.stat_a * (r * r - self.prr);
            self.plr += self.stat_a * (l * r - self.plr);
            let denom = (self.pll * self.prr).sqrt();
            let (rho, balance) = if denom > 1e-10 {
                let (a, b) = (self.pll.sqrt(), self.prr.sqrt());
                (self.plr / denom, a.min(b) / a.max(b))
            } else {
                (0.0, 0.0)
            };

            self.cur_matrix += self.w_a * (matrix - self.cur_matrix);
            if (self.cur_matrix - matrix).abs() < 1e-4 {
                self.cur_matrix = matrix;
            }

            // Centre weight: only correlated, balanced (centre-panned) material.
            let mut target_c = rho.clamp(0.0, 1.0).powi(2) * balance;
            if matrix > 0.0 {
                // where the sound was before it was encoded: between the sides, and between front (in phase) and back (out of phase)
                let both = self.pll + self.prr;
                let (sides, depth) = if both > 1e-10 {
                    ((self.pll - self.prr).abs() / both, 2.0 * self.plr / both)
                } else {
                    (1.0, 0.0)
                };
                target_c = (1.0 - sides) * 0.5 * (1.0 + depth);
                self.w_sur += self.w_a * ((1.0 - sides) * 0.5 * (1.0 - depth) - self.w_sur);
            }
            // Ambience weight: balanced content, muted as the signal turns anti-phase.
            let guard = ((rho + 1.0) / 0.7).clamp(0.0, 1.0);
            let target_a = balance * guard;
            self.w_centre += self.w_a * (target_c - self.w_centre);
            self.w_amb += self.w_a * (target_a - self.w_amb);
            // out of phase is what a surround sound looks like once encoded: only a plain stereo source is warned about
            self.phase_warning = matrix == 0.0 && rho < -0.5 && denom > 1e-6;

            let m = 0.5 * (l + r);
            let s = 0.5 * (l - r);

            // Move a fraction `e` of the mid out of the fronts; FC gain keeps power for mono.
            let e = (self.w_centre * self.cur_centre).min(1.0);
            let fc = (2.0 * e * (2.0 - e)).sqrt() * m;
            // the same for the out-of-phase part and the surrounds, when decoding a matrix
            let x = self.cur_matrix;
            let es = (self.w_sur * self.cur_surround).min(1.0) * x;
            let mut fl = l - e * m - es * s;
            let mut fr = r - e * m + es * s;
            let widen = (self.cur_width - 1.0) * 0.5 * (fl - fr);
            fl += widen;
            fr -= widen;

            // the ambience is delayed once and shared by every surround path; a moving delay is read between samples
            let len = self.delay.len();
            // decoded surround keeps its power: each side carries half of it
            let decoded = (es * (2.0 - es)).max(0.0).sqrt();
            self.delay[self.delay_pos] = s * (self.w_amb * (1.0 - x) + decoded * x);
            let back = self.cur_delay.clamp(0.0, (len - 2) as f32);
            let whole = back as usize;
            let part = back - whole as f32;
            let at = (self.delay_pos + len - whole) % len;
            let late = self.delay[at] * (1.0 - part) + self.delay[(at + len - 1) % len] * part;
            self.delay_pos = (self.delay_pos + 1) % len;

            let cut = self.cur_cut;
            let amb = late * (self.cur_surround * (1.0 - x) + x);
            // the ambience of the two sides is opposite, a decoded surround is one signal
            let amb_r = amb * (2.0 * x - 1.0);
            let sl = self.side_l.tick(amb, self.cur_decor, cut);
            let sr = self.side_r.tick(amb_r, self.cur_decor, cut);
            if let Some(top) = height.get_mut(frame * 2..frame * 2 + 2) {
                top[0] = self.top_l.tick(late * level, 1.0, cut);
                top[1] = self.top_r.tick(-late * level, 1.0, cut);
            }

            // the filter keeps running while the level fades out, so switching the LFE off ends in silence without a step
            let lfe = if self.cur_lfe > 1e-6 || lfe_target > 0.0 {
                self.lfe_xo.low(m as f64) as f32 * self.cur_lfe
            } else {
                0.0
            };

            for (o, pos) in fout.iter_mut().zip(positions) {
                *o = match pos {
                    SpeakerPosition::FrontLeft => fl,
                    SpeakerPosition::FrontRight => fr,
                    SpeakerPosition::FrontCenter => fc,
                    SpeakerPosition::Lfe => lfe,
                    // In 5.1 the rear/side pair is the single surround pair.
                    SpeakerPosition::BackLeft | SpeakerPosition::SideLeft if och == 6 => sl * 1.0,
                    SpeakerPosition::BackRight | SpeakerPosition::SideRight if och == 6 => sr * 1.0,
                    // 7.1: sides and rears take separate decorrelated paths.
                    // Wide-layout front-of-centre pair: a blend of the front channels.
                    SpeakerPosition::FrontLeftOfCenter => 0.5 * (fl + fc),
                    SpeakerPosition::FrontRightOfCenter => 0.5 * (fr + fc),
                    SpeakerPosition::SideLeft => sl * 0.8,
                    SpeakerPosition::SideRight => sr * 0.8,
                    SpeakerPosition::BackLeft => {
                        self.rear_l.tick(amb, (self.cur_decor + 0.15).min(1.0), cut) * 0.6
                    }
                    SpeakerPosition::BackRight => {
                        self.rear_r
                            .tick(amb_r, (self.cur_decor + 0.15).min(1.0), cut)
                            * 0.6
                    }
                    // the upmix targets have no overhead speakers
                    SpeakerPosition::TopFrontLeft
                    | SpeakerPosition::TopFrontRight
                    | SpeakerPosition::TopBackLeft
                    | SpeakerPosition::TopBackRight => 0.0,
                };
            }
        }
    }
}

// ---------------------------------------------------------------- bass management

/// Bass management: high-passes the main channels at the crossover and routes the removed low
/// frequencies to the LFE channel. Distinct from authoring LFE content (blueprint 7.4).
pub struct BassManager {
    channels: usize,
    lfe_index: usize,
    hp: Vec<Lr4>,
    lp: Vec<Lr4>,
    lfe_gain: f32,
    /// 0 is the signal untouched, 1 is full bass management; it glides so switching never pops.
    amount: f32,
    target: f32,
    k: f32,
    /// False until the first block has been processed: a setting made before playback starts takes effect at once.
    started: bool,
}

impl BassManager {
    pub fn new(
        sample_rate: u32,
        layout: ChannelLayout,
        crossover_hz: f64,
        lfe_gain_db: f64,
    ) -> Result<Self, String> {
        let lfe_index = layout
            .positions()
            .iter()
            .position(|p| *p == SpeakerPosition::Lfe)
            .ok_or_else(|| format!("{layout} has no LFE channel for bass management"))?;
        let n = layout.channel_count();
        Ok(Self {
            channels: n,
            lfe_index,
            hp: (0..n)
                .map(|_| Lr4::new(sample_rate, crossover_hz))
                .collect(),
            lp: (0..n)
                .map(|_| Lr4::new(sample_rate, crossover_hz))
                .collect(),
            lfe_gain: audio_dsp::db_to_lin(lfe_gain_db) as f32,
            amount: 1.0,
            target: 1.0,
            k: 1.0 - (-1.0 / (0.010 * sample_rate as f32)).exp(), // 10 ms
            started: false,
        })
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.target = if on { 1.0 } else { 0.0 };
        if !self.started {
            self.amount = self.target;
        }
    }

    pub fn process(&mut self, interleaved: &mut [f32]) {
        self.started = true;
        if self.amount == 0.0 && self.target == 0.0 {
            return;
        }
        if self.amount == 0.0 {
            // coming back on after a rest: start from clean filters rather than the history of the last time
            self.hp
                .iter_mut()
                .chain(self.lp.iter_mut())
                .for_each(|f| f.reset());
        }
        for frame in interleaved.chunks_exact_mut(self.channels) {
            self.amount += self.k * (self.target - self.amount);
            if (self.target - self.amount).abs() < 1e-4 {
                self.amount = self.target;
            }
            let a = self.amount;
            let mut low_sum = 0.0f64;
            for c in 0..self.channels {
                if c == self.lfe_index {
                    continue;
                }
                let x = frame[c] as f64;
                low_sum += self.lp[c].low(x);
                let high = self.hp[c].high(x) as f32;
                frame[c] += a * (high - frame[c]); // glide from the untouched signal to the high-passed one
            }
            frame[self.lfe_index] += a * low_sum as f32 * self.lfe_gain;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_diagnostics as diag;
    use audio_types::AudioBuffer;

    fn run(layout: ChannelLayout, params: UpmixParams, input: &AudioBuffer) -> AudioBuffer {
        let mut up = Upmixer::new(input.spec.sample_rate, layout, params).unwrap();
        let mut out = AudioBuffer::new(audio_types::AudioSpec::new(input.spec.sample_rate, layout));
        out.samples = vec![0.0; input.frames() * layout.channel_count()];
        up.process(&input.samples, &mut out.samples);
        out
    }

    fn tail_rms_db(b: &AudioBuffer, ch: usize) -> f64 {
        let n = b.spec.channels;
        let start = b.frames() / 2;
        let (mut sq, mut cnt) = (0.0f64, 0);
        for f in b.samples.chunks_exact(n).skip(start) {
            sq += (f[ch] as f64).powi(2);
            cnt += 1;
        }
        diag::dbfs((sq / cnt as f64).sqrt())
    }

    #[test]
    fn mono_stays_front_with_silent_lfe_and_rears() {
        let out = run(
            ChannelLayout::Surround51,
            UpmixParams::default(),
            &diag::sine(48000, 1.0, 1000.0, 0.5, 2),
        );
        assert!(
            tail_rms_db(&out, 5) < -90.0 && tail_rms_db(&out, 4) < -90.0,
            "rear leaked"
        );
        assert_eq!(
            diag::measure(&out).channels[3].peak,
            0.0,
            "LFE must be silent by default"
        );
        assert!(
            tail_rms_db(&out, 2) > -12.0,
            "centre should carry the mono image"
        );
        assert!(
            (tail_rms_db(&out, 0) - tail_rms_db(&out, 1)).abs() < 0.01,
            "image off-centre"
        );
        assert_eq!(diag::measure(&out).non_finite, 0);
    }

    #[test]
    fn mono_power_is_preserved_across_front_channels() {
        let input = diag::sine(48000, 1.0, 1000.0, 0.5, 2);
        let out = run(ChannelLayout::Surround51, UpmixParams::default(), &input);
        let p_in = 2.0 * 10f64.powf(tail_rms_db(&input, 0) / 10.0);
        let p_out: f64 = (0..6)
            .map(|c| 10f64.powf(tail_rms_db(&out, c) / 10.0))
            .sum();
        assert!(
            (10.0 * (p_out / p_in).log10()).abs() < 0.5,
            "power change {} dB",
            10.0 * (p_out / p_in).log10()
        );
    }

    #[test]
    fn hard_panned_sources_do_not_collapse() {
        for (lh, rh) in [(1000.0, 0.0), (0.0, 1000.0)] {
            let input = diag::stereo_tones(48000, 1.0, lh, rh, 0.5);
            let out = run(ChannelLayout::Surround51, UpmixParams::default(), &input);
            let (hot, cold) = if lh > 0.0 { (0, 1) } else { (1, 0) };
            assert!(
                tail_rms_db(&out, cold) < -90.0,
                "opposite front channel not silent"
            );
            assert!(
                tail_rms_db(&out, 2) < -90.0,
                "hard-panned source leaked to centre"
            );
            assert!(
                tail_rms_db(&out, 4) < -60.0 && tail_rms_db(&out, 5) < -60.0,
                "hard-panned source leaked to surrounds"
            );
            assert!(
                (tail_rms_db(&out, hot) - tail_rms_db(&input, hot)).abs() < 0.01,
                "front level changed"
            );
        }
    }

    #[test]
    fn phase_inverted_input_mutes_surrounds_and_warns() {
        let input = diag::phase_inverted(48000, 1.0, 440.0, 0.5);
        let mut up =
            Upmixer::new(48000, ChannelLayout::Surround51, UpmixParams::ambient()).unwrap();
        let mut out = vec![0.0; input.frames() * 6];
        up.process(&input.samples, &mut out);
        assert!(up.phase_warning());
        let b = AudioBuffer {
            spec: audio_types::AudioSpec::new(48000, ChannelLayout::Surround51),
            samples: out,
        };
        assert!(tail_rms_db(&b, 4) < -60.0 && tail_rms_db(&b, 5) < -60.0);
        assert!(
            tail_rms_db(&b, 2) < -90.0,
            "no centre from anti-phase content"
        );
    }

    #[test]
    fn wide_stereo_noise_stays_within_power_budget_and_decorrelates() {
        let l = diag::white_noise(48000, 2.0, 0.3, 1);
        let mut r = diag::white_noise(48000, 2.0, 0.3, 1);
        r.samples.reverse();
        let input = AudioBuffer {
            spec: audio_types::AudioSpec::new(48000, ChannelLayout::Stereo),
            samples: l
                .samples
                .iter()
                .zip(&r.samples)
                .flat_map(|(a, b)| [*a, *b])
                .collect(),
        };
        let out = run(ChannelLayout::Surround51, UpmixParams::ambient(), &input);
        let p_in =
            10f64.powf(tail_rms_db(&input, 0) / 10.0) + 10f64.powf(tail_rms_db(&input, 1) / 10.0);
        let p_out: f64 = (0..6)
            .map(|c| 10f64.powf(tail_rms_db(&out, c) / 10.0))
            .sum();
        assert!(
            10.0 * (p_out / p_in).log10() < 3.0,
            "upmix is much louder than the stereo input"
        );
        assert!(
            tail_rms_db(&out, 4) > -40.0,
            "ambient surrounds should be active on wide material"
        );
        assert!(
            diag::correlation(&out, 4, 5).abs() < 0.5,
            "surrounds are not decorrelated"
        );
    }

    #[test]
    fn synthetic_lfe_only_when_selected() {
        let input = diag::sine(48000, 1.0, 60.0, 0.5, 2);
        let on = UpmixParams {
            lfe: LfeMode::Synthetic {
                crossover_hz: 120.0,
                level_db: 0.0,
            },
            ..Default::default()
        };
        assert!(tail_rms_db(&run(ChannelLayout::Surround51, on, &input), 3) > -12.0);
        assert_eq!(
            diag::measure(&run(
                ChannelLayout::Surround51,
                UpmixParams::default(),
                &input
            ))
            .channels[3]
                .peak,
            0.0
        );
    }

    #[test]
    fn surround71_has_eight_channels_with_separate_side_and_rear_paths() {
        let l = diag::white_noise(48000, 2.0, 0.3, 1);
        let mut r = diag::white_noise(48000, 2.0, 0.3, 1);
        r.samples.rotate_left(777);
        let input = AudioBuffer {
            spec: audio_types::AudioSpec::new(48000, ChannelLayout::Stereo),
            samples: l
                .samples
                .iter()
                .zip(&r.samples)
                .flat_map(|(a, b)| [*a, *b])
                .collect(),
        };
        let out = run(ChannelLayout::Surround71, UpmixParams::ambient(), &input);
        assert_eq!(out.spec.channels, 8);
        // Order FL FR FC LFE BL BR SL SR: BL (4) vs SL (6) must not be copies.
        assert!(
            diag::correlation(&out, 4, 6).abs() < 0.9,
            "rear and side left are near-identical"
        );
        assert!(
            diag::correlation(&out, 5, 7).abs() < 0.9,
            "rear and side right are near-identical"
        );
    }

    #[test]
    fn rear_delay_holds_the_surrounds_back_and_front_width_narrows_the_front() {
        // a click in the difference signal only, after the upmixer has settled on balanced material
        let n = 48000;
        let mut x: Vec<f32> = (0..n)
            .flat_map(|i| {
                let v = (i as f32 * 0.31).sin() * 0.2;
                [v, v * 0.2]
            })
            .collect();
        x.iter_mut().skip(2 * 24000).for_each(|v| *v = 0.0);
        let last_loud = |params: UpmixParams| {
            let mut up = Upmixer::new(48000, ChannelLayout::Surround51, params).unwrap();
            let mut out = vec![0.0; n * 6];
            up.process(&x, &mut out);
            (0..n)
                .rev()
                .find(|&f| out[f * 6 + 4].abs() > 0.005)
                .unwrap()
        };
        let base = UpmixParams {
            decorrelation: 0.0,
            rear_cut_hz: 20000.0,
            ..UpmixParams::ambient()
        };
        let d = last_loud(UpmixParams {
            rear_delay_ms: 30.0,
            ..base
        }) as i64
            - last_loud(UpmixParams {
                rear_delay_ms: 0.0,
                ..base
            }) as i64;
        assert!((d - 1440).abs() <= 12, "30 ms is 1440 frames, moved {d}");

        let input = diag::stereo_tones(48000, 1.0, 1000.0, 0.0, 0.5);
        let narrow = run(
            ChannelLayout::Surround51,
            UpmixParams {
                front_width: 0.5,
                ..Default::default()
            },
            &input,
        );
        assert!(
            tail_rms_db(&narrow, 1) > -30.0,
            "narrowing moves some of the left into the right"
        );
    }

    #[test]
    fn rejects_non_surround_targets() {
        assert!(Upmixer::new(48000, ChannelLayout::Stereo, UpmixParams::default()).is_err());
    }

    #[test]
    fn bass_management_routes_lows_to_lfe_and_keeps_total_level() {
        let mut bm = BassManager::new(48000, ChannelLayout::Surround51, 100.0, 0.0).unwrap();
        let n = 48000;
        let mut buf: Vec<f32> = (0..n)
            .flat_map(|i| {
                let s = (2.0 * std::f64::consts::PI * 50.0 * i as f64 / 48000.0).sin() as f32 * 0.5;
                [0.0, 0.0, s, 0.0, 0.0, 0.0] // 50 Hz in the centre only
            })
            .collect();
        bm.process(&mut buf);
        let b = AudioBuffer {
            spec: audio_types::AudioSpec::new(48000, ChannelLayout::Surround51),
            samples: buf,
        };
        let expected = diag::dbfs(0.5 / 2f64.sqrt());
        assert!(
            (tail_rms_db(&b, 3) - expected).abs() < 1.0,
            "LFE should carry the 50 Hz content"
        );
        assert!(
            tail_rms_db(&b, 2) < expected - 15.0,
            "centre should be high-passed"
        );
    }

    #[test]
    fn bass_management_requires_lfe() {
        assert!(BassManager::new(48000, ChannelLayout::Stereo, 100.0, 0.0).is_err());
    }
}
