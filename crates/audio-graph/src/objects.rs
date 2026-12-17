//! Object mode: every input channel is its own source with a position, a gain and a mute, rendered to the output by
//! the same graph that plays live and exports offline.
//!
//! * To a **speaker layout** (5.1 or 7.1) each object is panned by VBAP over the real speaker directions. The gain
//!   matrix glides to its new target with a one-pole smoother that runs per sample, so the result does not depend on
//!   how the audio is cut into blocks and a moving source never clicks.
//! * To **headphones** (stereo target) each object goes through the HRTF as a point source at its own direction.
//!
//! An LFE object has no direction: it feeds the LFE channel of a speaker layout, or both ears equally.

use audio_hrtf::{standard_speakers, VirtualSpeaker, VirtualSurround};
use audio_spatial::vbap::Panner;
use audio_types::ChannelLayout;

/// Most sources the object mode handles. Importable multichannel files are 1, 2, 6 or 8 channels.
pub const MAX_OBJECTS: usize = 8;

/// Most main speakers an object layout can have (7.1 has seven); sizes the stack buffer used to pan a source.
const MAX_PANNED: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectPos {
    /// Degrees, clockwise from straight ahead (positive is to the right).
    pub azimuth_deg: f32,
    /// Degrees, up positive.
    pub elevation_deg: f32,
    pub gain_db: f32,
    pub mute: bool,
    /// A low-frequency channel: no direction.
    pub lfe: bool,
}

impl ObjectPos {
    pub const fn at(azimuth_deg: f32, elevation_deg: f32) -> Self {
        Self {
            azimuth_deg,
            elevation_deg,
            gain_db: 0.0,
            mute: false,
            lfe: false,
        }
    }

    /// The same value with every field forced into its valid range. A NaN becomes the neutral value.
    pub fn sanitised(self) -> Self {
        let fin = |v: f32, lo: f32, hi: f32, neutral: f32| {
            if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                neutral
            }
        };
        Self {
            azimuth_deg: fin(self.azimuth_deg, -720.0, 720.0, 0.0),
            elevation_deg: fin(self.elevation_deg, -90.0, 90.0, 0.0),
            gain_db: fin(self.gain_db, -96.0, 24.0, 0.0),
            mute: self.mute,
            lfe: self.lfe,
        }
    }

    fn linear(&self) -> f32 {
        if self.mute {
            0.0
        } else {
            10f32.powf(self.gain_db / 20.0)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectsParams {
    /// How many entries of `objects` are used (the rest are ignored).
    pub count: usize,
    pub objects: [ObjectPos; MAX_OBJECTS],
    /// Which way the listener faces, degrees clockwise. Turning right swings every source to the left.
    pub listener_yaw_deg: f32,
    /// Where it renders: `Stereo` is headphones through the HRTF, 5.1 or 7.1 are speakers through VBAP.
    pub target: ChannelLayout,
}

impl ObjectsParams {
    /// A sensible starting arrangement for a file of `channels` channels: a stereo pair at +-30 degrees, or the
    /// ITU-R BS.775 positions of a 5.1 or 7.1 bed (channel 4 is the LFE), or a mono source straight ahead.
    pub fn default_for(channels: usize) -> Self {
        let mut objects = [ObjectPos::at(0.0, 0.0); MAX_OBJECTS];
        match channels {
            1 => {}
            2 => {
                objects[0] = ObjectPos::at(-30.0, 0.0);
                objects[1] = ObjectPos::at(30.0, 0.0);
            }
            n => {
                if let Some(sp) = standard_speakers(n) {
                    for (o, s) in objects.iter_mut().zip(&sp) {
                        *o = ObjectPos {
                            azimuth_deg: s.azimuth_deg,
                            elevation_deg: s.elevation_deg,
                            gain_db: 0.0,
                            mute: false,
                            lfe: !s.spatialize,
                        };
                    }
                } else {
                    // any other count: spread evenly round the listener
                    for (i, o) in objects.iter_mut().enumerate().take(n.min(MAX_OBJECTS)) {
                        *o = ObjectPos::at(-180.0 + 360.0 * (i as f32 + 0.5) / n as f32, 0.0);
                    }
                }
            }
        }
        Self {
            count: channels.min(MAX_OBJECTS),
            objects,
            listener_yaw_deg: 0.0,
            target: ChannelLayout::Stereo,
        }
    }

    pub fn sanitised(mut self) -> Self {
        self.count = self.count.min(MAX_OBJECTS);
        for o in &mut self.objects {
            *o = o.sanitised();
        }
        self.listener_yaw_deg = if self.listener_yaw_deg.is_finite() {
            self.listener_yaw_deg.clamp(-720.0, 720.0)
        } else {
            0.0
        };
        self
    }

    fn heard_azimuth(&self, o: &ObjectPos) -> f32 {
        o.azimuth_deg - self.listener_yaw_deg
    }
}

enum Kind {
    /// Speaker output: `matrix[o * out + c]` glides toward `target`.
    Speakers {
        panner: Panner,
        speaker_channels: Vec<usize>,
        lfe_channel: Option<usize>,
        out_channels: usize,
        cur: Vec<f32>,
        target: Vec<f32>,
        k: f32,
    },
    Headphones {
        vs: VirtualSurround,
        scratch: Vec<f32>,
    },
}

/// The renderer for one chain.
pub struct ObjectsProc {
    kind: Kind,
    sources: usize,
    params: ObjectsParams,
}

impl ObjectsProc {
    /// `sources` is the number of input channels (1 to 8).
    pub fn new(
        sample_rate: u32,
        sources: usize,
        target: ChannelLayout,
        params: ObjectsParams,
        max_frames: usize,
    ) -> Result<Self, String> {
        if sources == 0 || sources > MAX_OBJECTS {
            return Err(format!(
                "object mode handles 1 to {MAX_OBJECTS} source channels, not {sources}"
            ));
        }
        let params = params.sanitised();
        let kind = match target {
            ChannelLayout::Stereo => {
                let speakers = Self::virtual_speakers(sources, &params);
                Kind::Headphones {
                    vs: VirtualSurround::with_speakers(sample_rate, speakers)?,
                    scratch: vec![0.0; max_frames * sources],
                }
            }
            ChannelLayout::Surround51 | ChannelLayout::Surround71 => {
                let out_channels = target.channel_count();
                let layout = standard_speakers(out_channels)
                    .ok_or("no speaker positions for this layout")?;
                let mut dirs = Vec::new();
                let mut speaker_channels = Vec::new();
                let mut lfe_channel = None;
                for (c, s) in layout.iter().enumerate() {
                    if s.spatialize {
                        dirs.push((s.azimuth_deg as f64, s.elevation_deg as f64));
                        speaker_channels.push(c);
                    } else {
                        lfe_channel = Some(c);
                    }
                }
                let panner = Panner::new(&dirs)?;
                if panner.speakers() > MAX_PANNED {
                    return Err("too many speakers for object mode".into());
                }
                // 10 ms glide, independent of the block size
                let k = 1.0 - (-1.0 / (0.010 * sample_rate as f64)).exp() as f32;
                let mut me = Kind::Speakers {
                    panner,
                    speaker_channels,
                    lfe_channel,
                    out_channels,
                    cur: vec![0.0; sources * out_channels],
                    target: vec![0.0; sources * out_channels],
                    k,
                };
                Self::fill_targets(&mut me, sources, &params);
                if let Kind::Speakers { cur, target, .. } = &mut me {
                    cur.copy_from_slice(target); // start where we are going: no glide at the first sample
                }
                me
            }
            other => {
                return Err(format!(
                    "object mode renders to stereo headphones or a 5.1 / 7.1 layout, not {other}"
                ))
            }
        };
        Ok(Self {
            kind,
            sources,
            params,
        })
    }

    fn virtual_speakers(sources: usize, p: &ObjectsParams) -> Vec<VirtualSpeaker> {
        (0..sources)
            .map(|i| {
                let o = &p.objects[i];
                VirtualSpeaker {
                    azimuth_deg: p.heard_azimuth(o),
                    elevation_deg: o.elevation_deg,
                    gain: o.linear(),
                    spatialize: !o.lfe,
                }
            })
            .collect()
    }

    fn fill_targets(kind: &mut Kind, sources: usize, p: &ObjectsParams) {
        if let Kind::Speakers {
            panner,
            speaker_channels,
            lfe_channel,
            out_channels,
            target,
            ..
        } = kind
        {
            target.fill(0.0);
            for i in 0..sources {
                let o = &p.objects[i];
                let g = o.linear();
                if o.lfe {
                    if let Some(c) = lfe_channel {
                        target[i * *out_channels + *c] = g;
                    }
                    continue;
                }
                let mut gains = [0.0f64; MAX_PANNED];
                panner.gains_into(
                    p.heard_azimuth(o) as f64,
                    o.elevation_deg as f64,
                    &mut gains,
                );
                for (s, c) in speaker_channels.iter().enumerate() {
                    target[i * *out_channels + *c] = gains[s] as f32 * g;
                }
            }
        }
    }

    pub fn params(&self) -> &ObjectsParams {
        &self.params
    }

    pub fn latency_frames(&self) -> usize {
        match &self.kind {
            Kind::Headphones { vs, .. } => vs.latency_frames(),
            Kind::Speakers { .. } => 0,
        }
    }

    pub fn is_headphones(&self) -> bool {
        matches!(self.kind, Kind::Headphones { .. })
    }

    /// Move the sources. Takes effect smoothly; never allocates.
    pub fn set_params(&mut self, p: ObjectsParams) {
        let p = p.sanitised();
        if p == self.params {
            return;
        }
        self.params = p;
        let sources = self.sources;
        match &mut self.kind {
            Kind::Headphones { vs, .. } => {
                // a fixed-size array on the stack: this runs on the render thread, so it must not allocate
                let mut sp = [(0.0f32, 0.0f32, 0.0f32); MAX_OBJECTS];
                for (slot, o) in sp.iter_mut().zip(&p.objects).take(sources) {
                    *slot = (p.heard_azimuth(o), o.elevation_deg, o.linear());
                }
                vs.set_directions(&sp[..sources]);
            }
            kind @ Kind::Speakers { .. } => Self::fill_targets(kind, sources, &p),
        }
    }

    pub fn reset(&mut self) {
        match &mut self.kind {
            Kind::Headphones { vs, .. } => vs.reset(),
            Kind::Speakers { cur, target, .. } => cur.copy_from_slice(target),
        }
    }

    /// `input` has `in_channels` interleaved channels (at least `sources` are read), `output` the layout's channels.
    pub fn process(&mut self, input: &[f32], in_channels: usize, output: &mut [f32]) {
        let sources = self.sources;
        match &mut self.kind {
            Kind::Headphones { vs, scratch } => {
                if in_channels == sources {
                    vs.process(input, output);
                } else {
                    // a mono source arrives widened to two channels: use the first
                    let frames = input.len() / in_channels;
                    for f in 0..frames {
                        scratch[f * sources..(f + 1) * sources]
                            .copy_from_slice(&input[f * in_channels..f * in_channels + sources]);
                    }
                    vs.process(&scratch[..frames * sources], output);
                }
            }
            Kind::Speakers {
                out_channels,
                cur,
                target,
                k,
                ..
            } => {
                let oc = *out_channels;
                let frames = input.len() / in_channels;
                let settled = cur
                    .iter()
                    .zip(target.iter())
                    .all(|(a, b)| (a - b).abs() < 1e-7);
                for f in 0..frames {
                    let out = &mut output[f * oc..(f + 1) * oc];
                    out.fill(0.0);
                    for o in 0..sources {
                        let x = input[f * in_channels + o];
                        let row = &mut cur[o * oc..(o + 1) * oc];
                        if !settled {
                            let tgt = &target[o * oc..(o + 1) * oc];
                            for c in 0..oc {
                                row[c] += (tgt[c] - row[c]) * *k;
                            }
                        }
                        for c in 0..oc {
                            out[c] += x * row[c];
                        }
                    }
                }
                if !settled
                    && cur
                        .iter()
                        .zip(target.iter())
                        .all(|(a, b)| (a - b).abs() < 1e-7)
                {
                    cur.copy_from_slice(target);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Graph, GraphConfig, Mode};
    use audio_diagnostics as diag;
    use audio_types::AudioBuffer;

    fn sine(rate: u32, secs: f64, hz: f64, amp: f32, channels: usize, on: usize) -> AudioBuffer {
        let n = (rate as f64 * secs) as usize;
        let mut samples = vec![0.0f32; n * channels];
        for i in 0..n {
            samples[i * channels + on] =
                amp * (2.0 * std::f64::consts::PI * hz * i as f64 / rate as f64).sin() as f32;
        }
        AudioBuffer {
            spec: audio_types::AudioSpec {
                sample_rate: rate,
                channels,
                layout: ChannelLayout::from_channel_count(channels),
            },
            samples,
        }
    }

    fn render(
        params: ObjectsParams,
        input: &AudioBuffer,
        target: ChannelLayout,
        block: usize,
    ) -> Vec<f32> {
        let mut cfg = GraphConfig::new(Mode::Objects(ObjectsParams { target, ..params }));
        cfg.params.limiter_enabled = false;
        let (ic, oc) = (input.spec.channels, target.channel_count());
        let mut g = Graph::new(input.spec.sample_rate, ic, target, cfg, block).unwrap();
        let mut out = vec![0.0; input.frames() * oc];
        let mut pos = 0;
        let mut step = 1;
        while pos < input.frames() {
            let n = (step * 37 % block.max(2) + 1).min(input.frames() - pos);
            g.process(
                &input.samples[pos * ic..(pos + n) * ic],
                &mut out[pos * oc..(pos + n) * oc],
            );
            pos += n;
            step += 1;
        }
        out
    }

    fn rms(x: &[f32], ch: usize, c: usize, skip: usize) -> f64 {
        let v: Vec<f64> = x
            .iter()
            .skip(c)
            .step_by(ch)
            .skip(skip)
            .map(|s| *s as f64)
            .collect();
        (v.iter().map(|s| s * s).sum::<f64>() / v.len().max(1) as f64).sqrt()
    }

    fn db(x: f64) -> f64 {
        20.0 * x.max(1e-12).log10()
    }

    #[test]
    fn a_bed_on_its_own_speaker_positions_passes_straight_through() {
        // a 5.1 file whose sources sit exactly where the 5.1 speakers are is not changed by object mode
        let input = diag::pink_noise(48000, 1.0, 0.3, 6);
        let mut p = ObjectsParams::default_for(6);
        p.target = ChannelLayout::Surround51;
        let out = render(p, &input, ChannelLayout::Surround51, 512);
        let worst = input
            .samples
            .iter()
            .zip(&out)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            worst < 1e-4,
            "a bed on the speaker positions must come out as it went in, off by {worst}"
        );
    }

    #[test]
    fn an_object_between_two_speakers_feeds_those_two_with_constant_power() {
        let input = sine(48000, 1.0, 1000.0, 0.5, 2, 0);
        let mut p = ObjectsParams::default_for(2);
        p.objects[0] = ObjectPos::at(-15.0, 0.0); // halfway between FL (-30) and FC (0)
        p.objects[1].mute = true;
        let out = render(p, &input, ChannelLayout::Surround51, 256);
        let r: Vec<f64> = (0..6).map(|c| rms(&out, 6, c, 4800)).collect();
        assert!(
            r[0] > 0.1 && r[2] > 0.1,
            "FL and FC both carry the source: {r:?}"
        );
        for c in [1usize, 3, 4, 5] {
            assert!(r[c] < 1e-4, "channel {c} must be silent, got {}", r[c]);
        }
        let total = (r.iter().map(|x| x * x).sum::<f64>()).sqrt();
        let want = 0.5 / 2f64.sqrt();
        assert!(
            (db(total / want)).abs() < 0.1,
            "VBAP keeps the power constant: {:+.3} dB",
            db(total / want)
        );
    }

    #[test]
    fn mute_and_gain_act_and_the_lfe_object_reaches_the_lfe_channel() {
        let input = diag::pink_noise(48000, 1.0, 0.3, 6);
        let mut p = ObjectsParams::default_for(6);
        p.target = ChannelLayout::Surround51;
        p.objects[0].mute = true;
        p.objects[1].gain_db = -6.0;
        let out = render(p, &input, ChannelLayout::Surround51, 512);
        assert!(rms(&out, 6, 0, 2000) < 1e-6, "muted FL is silent");
        let ratio = db(rms(&out, 6, 1, 2000) / rms(&input.samples, 6, 1, 2000));
        assert!((ratio + 6.0).abs() < 0.05, "FR is 6 dB down: {ratio:.3}");
        assert!(
            (db(rms(&out, 6, 3, 2000) / rms(&input.samples, 6, 3, 2000))).abs() < 0.05,
            "the LFE object feeds the LFE channel at unity"
        );
    }

    #[test]
    fn live_and_offline_agree_exactly_for_any_block_size_even_while_a_source_moves() {
        let input = diag::pink_noise(48000, 2.0, 0.4, 2);
        let mut p = ObjectsParams::default_for(2);
        p.target = ChannelLayout::Surround51;
        let mk = |block: usize| {
            let mut cfg = GraphConfig::new(Mode::Objects(p));
            cfg.params.limiter_enabled = false;
            let mut g = Graph::new(48000, 2, ChannelLayout::Surround51, cfg, block).unwrap();
            let mut out = vec![0.0; input.frames() * 6];
            let mut pos = 0;
            let mut moved = false;
            while pos < input.frames() {
                let n = block.min(input.frames() - pos);
                if !moved && pos >= 30_000 {
                    let mut q = p;
                    q.objects[0] = ObjectPos::at(120.0, 20.0);
                    assert!(g.update_mode_params(Mode::Objects(q)));
                    moved = true;
                }
                g.process(
                    &input.samples[pos * 2..(pos + n) * 2],
                    &mut out[pos * 6..(pos + n) * 6],
                );
                pos += n;
            }
            out
        };
        // 100 and 1000 both reach frame 30 000 on a block boundary, so the move lands on the same sample
        assert_eq!(
            mk(100),
            mk(1000),
            "the gain glide is per sample, so the block size cannot matter"
        );
    }

    #[test]
    fn a_moving_source_does_not_click() {
        let input = sine(48000, 1.0, 200.0, 0.5, 2, 0);
        let mut p = ObjectsParams::default_for(2);
        p.target = ChannelLayout::Surround51;
        let mut cfg = GraphConfig::new(Mode::Objects(p));
        cfg.params.limiter_enabled = false;
        let mut g = Graph::new(48000, 2, ChannelLayout::Surround51, cfg, 256).unwrap();
        let mut out = vec![0.0f32; input.frames() * 6];
        for (i, (src, dst)) in input
            .samples
            .chunks(512)
            .zip(out.chunks_mut(256 * 6))
            .enumerate()
        {
            let n = src.len() / 2;
            if i % 8 == 0 {
                let mut q = p;
                q.objects[0] = ObjectPos::at(-150.0 + (i as f32 * 37.0) % 300.0, 0.0);
                g.update_mode_params(Mode::Objects(q));
            }
            g.process(src, &mut dst[..n * 6]);
        }
        let mut worst = 0.0f32;
        for c in 0..6 {
            let ch: Vec<f32> = out.iter().skip(c).step_by(6).copied().collect();
            for w in ch.windows(2) {
                worst = worst.max((w[1] - w[0]).abs());
            }
        }
        // a 200 Hz tone at 0.5 changes by at most 2*pi*200/48000*0.5 = 0.013 per sample; a click would be far larger
        assert!(
            worst < 0.03,
            "largest step between samples {worst}: a moving source is clicking"
        );
    }

    #[test]
    fn bad_numbers_are_made_safe_and_the_wrong_shapes_are_refused() {
        let mut p = ObjectsParams::default_for(2);
        p.objects[0] = ObjectPos {
            azimuth_deg: f32::NAN,
            elevation_deg: 1e9,
            gain_db: f32::INFINITY,
            mute: false,
            lfe: false,
        };
        p.listener_yaw_deg = f32::NAN;
        let s = p.sanitised();
        assert_eq!(
            (
                s.objects[0].azimuth_deg,
                s.objects[0].elevation_deg,
                s.objects[0].gain_db,
                s.listener_yaw_deg
            ),
            (0.0, 90.0, 0.0, 0.0)
        );
        let input = diag::pink_noise(48000, 0.5, 0.3, 2);
        let out = render(p, &input, ChannelLayout::Surround51, 256);
        assert!(out.iter().all(|v| v.is_finite()));
        assert!(
            ObjectsProc::new(48000, 9, ChannelLayout::Surround51, p, 256).is_err(),
            "more than 8 sources"
        );
        assert!(
            ObjectsProc::new(48000, 2, ChannelLayout::Mono, p, 256).is_err(),
            "mono is not an object target"
        );
        let mut cfg = GraphConfig::new(Mode::Objects(p));
        cfg.params.limiter_enabled = false;
        assert!(
            Graph::new(48000, 3, ChannelLayout::Stereo, cfg, 256).is_err(),
            "3-channel sources are not importable"
        );
    }

    #[test]
    fn headphones_hear_a_source_on_the_side_it_is_placed() {
        if !audio_hrtf::availability().available {
            // same convention as the other tests that need the licensed Steam Audio binary
            assert!(
                std::env::var_os("VYOM_REQUIRE_SDK").is_none_or(|v| v != "1"),
                "Steam Audio SDK required but missing"
            );
            eprintln!("SKIPPED: Steam Audio SDK not available");
            return;
        }
        // pink noise is mostly low frequency, where the head hardly shadows the far ear; 4 kHz shows the level difference
        let input = sine(48000, 1.5, 4000.0, 0.4, 1, 0);
        for (az, louder) in [(90.0f32, 1usize), (-90.0, 0), (45.0, 1), (-45.0, 0)] {
            let mut p = ObjectsParams::default_for(1);
            p.objects[0] = ObjectPos::at(az, 0.0);
            let out = render(p, &input, ChannelLayout::Stereo, 512);
            let (l, r) = (rms(&out, 2, 0, 8000), rms(&out, 2, 1, 8000));
            let diff = if louder == 1 { db(r / l) } else { db(l / r) };
            assert!(diff > 3.0, "a source at {az} degrees should be clearly louder on the {} ear: L {:.1} R {:.1} dB", if louder == 1 { "right" } else { "left" }, db(l), db(r));
        }
        // straight ahead, judged on broadband noise: the measured head is not left/right symmetric at single frequencies
        let noise = diag::pink_noise(48000, 1.5, 0.4, 1);
        let mut p = ObjectsParams::default_for(1);
        p.objects[0] = ObjectPos::at(0.0, 0.0);
        let out = render(p, &noise, ChannelLayout::Stereo, 512);
        let ahead = db(rms(&out, 2, 0, 8000) / rms(&out, 2, 1, 8000));
        assert!(
            ahead.abs() < 1.5,
            "straight ahead is balanced, left minus right is {ahead:.2} dB"
        );
        // turning the listener to the right moves a front source to the left
        p.listener_yaw_deg = 60.0;
        let out = render(p, &input, ChannelLayout::Stereo, 512);
        assert!(
            db(rms(&out, 2, 0, 8000) / rms(&out, 2, 1, 8000)) > 3.0,
            "the world swings left when the listener turns right"
        );
    }
}
