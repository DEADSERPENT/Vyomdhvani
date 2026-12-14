//! Buffer views and conversions shared by processors: borrowed interleaved blocks with per-channel access,
//! planar buffers, interleave and deinterleave, and the small operations every processor needs (gain, mix,
//! peak, RMS, silence, sanitising). Nothing here allocates unless it is documented to; the in-place operations
//! are safe to call from the render thread.

use audio_types::AudioBuffer;

/// A read-only view of interleaved audio.
#[derive(Clone, Copy, Debug)]
pub struct AudioBlock<'a> {
    data: &'a [f32],
    channels: usize,
}

impl<'a> AudioBlock<'a> {
    /// `None` if there are no channels or `data` is not a whole number of frames.
    pub fn new(data: &'a [f32], channels: usize) -> Option<Self> {
        (channels > 0 && data.len() % channels == 0).then_some(Self { data, channels })
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn frames(&self) -> usize {
        self.data.len() / self.channels
    }

    pub fn as_slice(&self) -> &'a [f32] {
        self.data
    }

    pub fn get(&self, frame: usize, channel: usize) -> Option<f32> {
        (channel < self.channels).then(|| self.data.get(frame * self.channels + channel).copied()).flatten()
    }

    /// The samples of one channel, in time order. Empty for a channel that does not exist.
    pub fn channel(&self, channel: usize) -> impl Iterator<Item = f32> + 'a {
        let (ch, c) = (self.channels, channel);
        self.data.iter().skip(c).step_by(ch).copied().take(if c < ch { usize::MAX } else { 0 })
    }

    /// Largest absolute sample of a channel.
    pub fn peak(&self, channel: usize) -> f32 {
        self.channel(channel).fold(0.0f32, |m, s| m.max(s.abs()))
    }

    /// Root-mean-square of a channel (0 for an empty block).
    pub fn rms(&self, channel: usize) -> f32 {
        let n = self.frames();
        if n == 0 {
            return 0.0;
        }
        (self.channel(channel).map(|s| s as f64 * s as f64).sum::<f64>() / n as f64).sqrt() as f32
    }
}

/// A mutable view of interleaved audio.
#[derive(Debug)]
pub struct AudioBlockMut<'a> {
    data: &'a mut [f32],
    channels: usize,
}

impl<'a> AudioBlockMut<'a> {
    pub fn new(data: &'a mut [f32], channels: usize) -> Option<Self> {
        (channels > 0 && data.len() % channels == 0).then_some(Self { data, channels })
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn frames(&self) -> usize {
        self.data.len() / self.channels
    }

    pub fn as_block(&self) -> AudioBlock<'_> {
        AudioBlock { data: self.data, channels: self.channels }
    }

    pub fn fill_silence(&mut self) {
        self.data.iter_mut().for_each(|s| *s = 0.0);
    }

    pub fn apply_gain(&mut self, gain: f32) {
        self.data.iter_mut().for_each(|s| *s *= gain);
    }

    /// Gain applied to one channel only.
    pub fn apply_channel_gain(&mut self, channel: usize, gain: f32) {
        if channel < self.channels {
            self.data.iter_mut().skip(channel).step_by(self.channels).for_each(|s| *s *= gain);
        }
    }

    /// Replace NaN and infinite samples with silence; returns how many were replaced.
    pub fn sanitise(&mut self) -> usize {
        let mut n = 0;
        for s in self.data.iter_mut() {
            if !s.is_finite() {
                *s = 0.0;
                n += 1;
            }
        }
        n
    }

    /// Copy from a block of the same shape.
    pub fn copy_from(&mut self, src: &AudioBlock<'_>) -> bool {
        if src.channels != self.channels || src.data.len() != self.data.len() {
            return false;
        }
        self.data.copy_from_slice(src.data);
        true
    }

    /// Add `src * gain` into this block (a mix bus). The blocks must have the same shape.
    pub fn add_from(&mut self, src: &AudioBlock<'_>, gain: f32) -> bool {
        if src.channels != self.channels || src.data.len() != self.data.len() {
            return false;
        }
        for (d, s) in self.data.iter_mut().zip(src.data) {
            *d += *s * gain;
        }
        true
    }
}

/// Planar audio: one vector per channel.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanarBuffer {
    channels: Vec<Vec<f32>>,
}

impl PlanarBuffer {
    pub fn silent(channels: usize, frames: usize) -> Self {
        Self { channels: vec![vec![0.0; frames]; channels] }
    }

    /// Allocates. `None` if the channel count is zero or the data is not whole frames.
    pub fn from_interleaved(data: &[f32], channels: usize) -> Option<Self> {
        let block = AudioBlock::new(data, channels)?;
        Some(Self { channels: (0..channels).map(|c| block.channel(c).collect()).collect() })
    }

    pub fn from_buffer(b: &AudioBuffer) -> Option<Self> {
        Self::from_interleaved(&b.samples, b.spec.channels)
    }

    pub fn channels(&self) -> usize {
        self.channels.len()
    }

    pub fn frames(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    pub fn channel(&self, c: usize) -> Option<&[f32]> {
        self.channels.get(c).map(Vec::as_slice)
    }

    pub fn channel_mut(&mut self, c: usize) -> Option<&mut [f32]> {
        self.channels.get_mut(c).map(Vec::as_mut_slice)
    }

    /// Allocates.
    pub fn to_interleaved(&self) -> Vec<f32> {
        let (n, ch) = (self.frames(), self.channels());
        let mut out = vec![0.0; n * ch];
        interleave(&self.channels.iter().map(Vec::as_slice).collect::<Vec<_>>(), &mut out);
        out
    }
}

/// Interleave planar channels into `out` (`out.len()` must be channels x frames). Returns false on a shape mismatch.
pub fn interleave(planar: &[&[f32]], out: &mut [f32]) -> bool {
    let ch = planar.len();
    if ch == 0 {
        return out.is_empty();
    }
    let frames = planar[0].len();
    if planar.iter().any(|p| p.len() != frames) || out.len() != frames * ch {
        return false;
    }
    for f in 0..frames {
        for (c, p) in planar.iter().enumerate() {
            out[f * ch + c] = p[f];
        }
    }
    true
}

/// Split interleaved audio into planar channels. Returns false on a shape mismatch.
pub fn deinterleave(interleaved: &[f32], planar: &mut [&mut [f32]]) -> bool {
    let ch = planar.len();
    if ch == 0 {
        return interleaved.is_empty();
    }
    if interleaved.len() % ch != 0 || planar.iter().any(|p| p.len() != interleaved.len() / ch) {
        return false;
    }
    for (f, frame) in interleaved.chunks_exact(ch).enumerate() {
        for (c, s) in frame.iter().enumerate() {
            planar[c][f] = *s;
        }
    }
    true
}

/// Mix interleaved audio down to one channel by averaging.
pub fn mono_mix(block: &AudioBlock<'_>) -> Vec<f32> {
    let inv = 1.0 / block.channels() as f32;
    block.as_slice().chunks_exact(block.channels()).map(|f| f.iter().sum::<f32>() * inv).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_types::{AudioSpec, ChannelLayout};

    fn ramp(frames: usize, ch: usize) -> Vec<f32> {
        (0..frames * ch).map(|i| (i % 7) as f32 * 0.1 + (i / ch) as f32 * 0.001).collect()
    }

    #[test]
    fn views_reject_bad_shapes_and_read_channels_correctly() {
        assert!(AudioBlock::new(&[0.0; 5], 2).is_none());
        assert!(AudioBlock::new(&[0.0; 4], 0).is_none());
        let d = [1.0, -2.0, 3.0, -4.0, 5.0, -6.0];
        let b = AudioBlock::new(&d, 2).unwrap();
        assert_eq!((b.frames(), b.channels()), (3, 2));
        assert_eq!(b.channel(0).collect::<Vec<_>>(), vec![1.0, 3.0, 5.0]);
        assert_eq!(b.channel(1).collect::<Vec<_>>(), vec![-2.0, -4.0, -6.0]);
        assert_eq!(b.channel(2).count(), 0, "a channel that does not exist is empty");
        assert_eq!((b.get(1, 1), b.get(3, 0), b.get(0, 2)), (Some(-4.0), None, None));
        assert_eq!((b.peak(0), b.peak(1)), (5.0, 6.0));
        let want = ((1.0f64 + 9.0 + 25.0) / 3.0).sqrt() as f32;
        assert!((b.rms(0) - want).abs() < 1e-6);
        assert_eq!(AudioBlock::new(&[], 2).unwrap().rms(0), 0.0);
    }

    #[test]
    fn interleave_and_deinterleave_are_exact_inverses() {
        for ch in [1usize, 2, 6, 8, 13] {
            let data = ramp(257, ch);
            let planar = PlanarBuffer::from_interleaved(&data, ch).unwrap();
            assert_eq!((planar.channels(), planar.frames()), (ch, 257));
            assert_eq!(planar.to_interleaved(), data, "{ch} channels");
            let mut chans: Vec<Vec<f32>> = vec![vec![0.0; 257]; ch];
            let mut refs: Vec<&mut [f32]> = chans.iter_mut().map(Vec::as_mut_slice).collect();
            assert!(deinterleave(&data, &mut refs));
            let mut back = vec![0.0; data.len()];
            assert!(interleave(&chans.iter().map(Vec::as_slice).collect::<Vec<_>>(), &mut back));
            assert_eq!(back, data);
        }
        let mut out = [0.0; 3];
        assert!(!interleave(&[&[1.0, 2.0], &[3.0]], &mut out), "ragged planar input is refused");
        assert!(!interleave(&[&[1.0, 2.0]], &mut out), "wrong output size is refused");
        assert!(PlanarBuffer::from_interleaved(&[0.0; 5], 2).is_none());
    }

    #[test]
    fn in_place_operations_do_what_they_say() {
        let mut d = vec![0.5, -0.5, 1.0, -1.0];
        let mut m = AudioBlockMut::new(&mut d, 2).unwrap();
        m.apply_gain(0.5);
        m.apply_channel_gain(1, 2.0);
        m.apply_channel_gain(5, 100.0); // a channel that does not exist is ignored
        assert_eq!(d, vec![0.25, -0.5, 0.5, -1.0]);
        let src = [1.0, 1.0, 1.0, 1.0];
        let mut bus = vec![0.0f32; 4];
        {
            let mut b = AudioBlockMut::new(&mut bus, 2).unwrap();
            assert!(b.add_from(&AudioBlock::new(&src, 2).unwrap(), 0.5));
            assert!(b.add_from(&AudioBlock::new(&src, 2).unwrap(), 0.25));
            assert!(!b.add_from(&AudioBlock::new(&src[..2], 2).unwrap(), 1.0), "shape mismatch refused");
            assert!(!b.copy_from(&AudioBlock::new(&src, 1).unwrap()));
            assert_eq!(b.as_block().peak(0), 0.75);
            b.fill_silence();
        }
        assert!(bus.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn sanitise_replaces_only_the_bad_samples_and_counts_them() {
        let mut d = vec![0.1, f32::NAN, f32::INFINITY, -0.2, f32::NEG_INFINITY, 0.3];
        let mut m = AudioBlockMut::new(&mut d, 2).unwrap();
        assert_eq!(m.sanitise(), 3);
        assert_eq!(d, vec![0.1, 0.0, 0.0, -0.2, 0.0, 0.3]);
    }

    #[test]
    fn conversion_from_an_audio_buffer_and_mono_mix() {
        let b = AudioBuffer { spec: AudioSpec::new(48000, ChannelLayout::Stereo), samples: vec![1.0, 0.0, 0.5, 0.5, 0.0, -1.0] };
        let p = PlanarBuffer::from_buffer(&b).unwrap();
        assert_eq!(p.channel(0).unwrap(), &[1.0, 0.5, 0.0]);
        assert_eq!(p.channel(1).unwrap(), &[0.0, 0.5, -1.0]);
        assert_eq!(mono_mix(&AudioBlock::new(&b.samples, 2).unwrap()), vec![0.5, 0.5, -0.5]);
        let mut q = p.clone();
        q.channel_mut(0).unwrap()[0] = 9.0;
        assert_ne!(p, q);
        assert_eq!(PlanarBuffer::silent(3, 4).to_interleaved(), vec![0.0; 12]);
    }
}
