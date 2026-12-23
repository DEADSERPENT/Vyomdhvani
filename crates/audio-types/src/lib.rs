//! Core audio types shared by every crate. No OS calls, no UI.

use std::fmt;

/// Logical speaker roles. Windows mask bits are only used at the WASAPI boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpeakerPosition {
    FrontLeft,
    FrontRight,
    FrontCenter,
    Lfe,
    BackLeft,
    BackRight,
    SideLeft,
    SideRight,
    FrontLeftOfCenter,
    FrontRightOfCenter,
    TopFrontLeft,
    TopFrontRight,
    TopBackLeft,
    TopBackRight,
}

impl SpeakerPosition {
    /// Windows `SPEAKER_*` mask bit for this position.
    pub const fn win_mask_bit(self) -> u32 {
        match self {
            Self::FrontLeft => 0x1,
            Self::FrontRight => 0x2,
            Self::FrontCenter => 0x4,
            Self::Lfe => 0x8,
            Self::BackLeft => 0x10,
            Self::BackRight => 0x20,
            Self::SideLeft => 0x200,
            Self::SideRight => 0x400,
            Self::FrontLeftOfCenter => 0x40,
            Self::FrontRightOfCenter => 0x80,
            Self::TopFrontLeft => 0x1000,
            Self::TopFrontRight => 0x4000,
            Self::TopBackLeft => 0x8000,
            Self::TopBackRight => 0x20000,
        }
    }

    pub const fn short_name(self) -> &'static str {
        match self {
            Self::FrontLeft => "FL",
            Self::FrontRight => "FR",
            Self::FrontCenter => "FC",
            Self::Lfe => "LFE",
            Self::BackLeft => "BL",
            Self::BackRight => "BR",
            Self::SideLeft => "SL",
            Self::SideRight => "SR",
            Self::FrontLeftOfCenter => "FLC",
            Self::FrontRightOfCenter => "FRC",
            Self::TopFrontLeft => "TFL",
            Self::TopFrontRight => "TFR",
            Self::TopBackLeft => "TBL",
            Self::TopBackRight => "TBR",
        }
    }
}

/// Named channel layouts. Channel order in interleaved data follows `positions()`,
/// which is ascending Windows mask-bit order (the WAVEFORMATEXTENSIBLE rule).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChannelLayout {
    Mono,
    Stereo,
    /// Windows 5.1 convention `0x3F`: FL FR FC LFE BL BR (rear bits act as surrounds).
    Surround51,
    /// Windows 5.1 with side surrounds: FL FR FC LFE SL SR (`0x60F`).
    Surround51Side,
    /// Windows 7.1 home theatre `0x63F`: FL FR FC LFE BL BR SL SR.
    Surround71,
    /// Windows 7.1 wide `0xFF`: FL FR FC LFE BL BR FLC FRC.
    Surround71Wide,
    /// 7.1 with four overhead speakers (`0x2D63F`): FL FR FC LFE BL BR SL SR TFL TFR TBL TBR.
    Surround714,
}

impl ChannelLayout {
    pub const fn positions(self) -> &'static [SpeakerPosition] {
        use SpeakerPosition::*;
        match self {
            Self::Mono => &[FrontCenter],
            Self::Stereo => &[FrontLeft, FrontRight],
            Self::Surround51 => &[FrontLeft, FrontRight, FrontCenter, Lfe, BackLeft, BackRight],
            Self::Surround51Side => &[FrontLeft, FrontRight, FrontCenter, Lfe, SideLeft, SideRight],
            Self::Surround71 => &[
                FrontLeft,
                FrontRight,
                FrontCenter,
                Lfe,
                BackLeft,
                BackRight,
                SideLeft,
                SideRight,
            ],
            Self::Surround71Wide => &[
                FrontLeft,
                FrontRight,
                FrontCenter,
                Lfe,
                BackLeft,
                BackRight,
                FrontLeftOfCenter,
                FrontRightOfCenter,
            ],
            Self::Surround714 => &[
                FrontLeft,
                FrontRight,
                FrontCenter,
                Lfe,
                BackLeft,
                BackRight,
                SideLeft,
                SideRight,
                TopFrontLeft,
                TopFrontRight,
                TopBackLeft,
                TopBackRight,
            ],
        }
    }

    pub const fn channel_count(self) -> usize {
        self.positions().len()
    }

    /// Windows channel mask for WAVEFORMATEXTENSIBLE.
    pub fn win_channel_mask(self) -> u32 {
        self.positions().iter().fold(0, |m, p| m | p.win_mask_bit())
    }

    pub fn from_channel_count(n: usize) -> Option<Self> {
        match n {
            1 => Some(Self::Mono),
            2 => Some(Self::Stereo),
            6 => Some(Self::Surround51),
            8 => Some(Self::Surround71),
            12 => Some(Self::Surround714),
            _ => None,
        }
    }
}

impl fmt::Display for ChannelLayout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Mono => "mono",
            Self::Stereo => "stereo",
            Self::Surround51 => "5.1",
            Self::Surround51Side => "5.1 (side)",
            Self::Surround71 => "7.1",
            Self::Surround71Wide => "7.1 (wide)",
            Self::Surround714 => "7.1.4",
        };
        f.write_str(s)
    }
}

/// Stream format description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioSpec {
    pub sample_rate: u32,
    pub channels: usize,
    /// `None` when the channel count has no standard layout.
    pub layout: Option<ChannelLayout>,
}

impl AudioSpec {
    pub fn new(sample_rate: u32, layout: ChannelLayout) -> Self {
        Self {
            sample_rate,
            channels: layout.channel_count(),
            layout: Some(layout),
        }
    }
}

/// Interleaved float32 audio, the internal working format.
#[derive(Clone, Debug)]
pub struct AudioBuffer {
    pub spec: AudioSpec,
    pub samples: Vec<f32>,
}

impl AudioBuffer {
    pub fn new(spec: AudioSpec) -> Self {
        Self {
            spec,
            samples: Vec::new(),
        }
    }

    pub fn frames(&self) -> usize {
        self.samples
            .len()
            .checked_div(self.spec.channels)
            .unwrap_or(0)
    }

    pub fn duration_secs(&self) -> f64 {
        self.frames() as f64 / self.spec.sample_rate as f64
    }

    /// Count of NaN/Inf samples (blueprint: sanitise, never propagate).
    pub fn non_finite_count(&self) -> usize {
        self.samples.iter().filter(|s| !s.is_finite()).count()
    }

    pub fn sanitize(&mut self) -> usize {
        let mut n = 0;
        for s in &mut self.samples {
            if !s.is_finite() {
                *s = 0.0;
                n += 1;
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_masks_match_blueprint() {
        assert_eq!(ChannelLayout::Stereo.win_channel_mask(), 0x3);
        assert_eq!(ChannelLayout::Surround51.win_channel_mask(), 0x3F);
        assert_eq!(ChannelLayout::Surround51Side.win_channel_mask(), 0x60F);
        assert_eq!(ChannelLayout::Surround71.win_channel_mask(), 0x63F);
        assert_eq!(ChannelLayout::Surround71Wide.win_channel_mask(), 0xFF);
        assert_eq!(ChannelLayout::Surround714.win_channel_mask(), 0x2D63F);
    }

    #[test]
    fn counts_match_positions() {
        assert_eq!(ChannelLayout::Surround51.channel_count(), 6);
        assert_eq!(ChannelLayout::Surround71.channel_count(), 8);
    }
}
