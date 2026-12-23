//! The musical grid and timecode (M2, ENG-13, ENG-14, REC-13): turn timeline frames into bars and beats through the tempo map,
//! and into timecode, and snap a position to a grid. Both views read the same frames, so they cannot disagree.
//!
//! `bpm` counts quarter notes. A beat is one note of the time signature's denominator, so 6/8 has six eighth-note beats.
//! A tempo point begins a new bar: its time signature and tempo apply from there.

use crate::{Session, TempoPoint};

/// Ticks in a beat of the bars-and-beats display.
pub const TICKS: u32 = 960;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bbt {
    /// From 1.
    pub bar: u32,
    /// From 1.
    pub beat: u32,
    pub tick: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grid {
    Bar,
    Beat,
    /// A fraction of a beat: 2 is half a beat, 4 a quarter of a beat.
    Subdivision(u32),
    Seconds(f64),
    Frames(u64),
    Off,
}

struct Segment {
    start: u64,
    /// Frames in one beat.
    beat: f64,
    beats_per_bar: u32,
    /// Bars before this segment.
    bars_before: f64,
}

fn segments(s: &Session) -> Vec<Segment> {
    let mut pts: Vec<TempoPoint> = s.tempo.clone();
    if pts.first().map(|p| p.frame != 0).unwrap_or(true) {
        pts.insert(
            0,
            TempoPoint {
                frame: 0,
                bpm: 120.0,
                numerator: 4,
                denominator: 4,
            },
        );
    }
    pts.sort_by_key(|p| p.frame);
    let mut out: Vec<Segment> = Vec::with_capacity(pts.len());
    let mut bars = 0.0;
    for p in &pts {
        if let Some(last) = out.last() {
            let bar_frames = last.beat * last.beats_per_bar as f64;
            bars += (p.frame - last.start) as f64 / bar_frames;
        }
        let beat = s.sample_rate as f64 * 60.0 / p.bpm * 4.0 / p.denominator.max(1) as f64;
        out.push(Segment {
            start: p.frame,
            beat,
            beats_per_bar: p.numerator.max(1) as u32,
            bars_before: bars,
        });
    }
    out
}

fn segment_at(seg: &[Segment], frame: u64) -> &Segment {
    seg.iter()
        .rev()
        .find(|g| g.start <= frame)
        .unwrap_or(&seg[0])
}

/// Bars and beats at a frame.
pub fn frame_to_bbt(s: &Session, frame: u64) -> Bbt {
    let seg = segments(s);
    let g = segment_at(&seg, frame);
    let beats = (frame - g.start) as f64 / g.beat;
    let whole = beats.floor();
    let tick = (((beats - whole) * TICKS as f64).round() as u32).min(TICKS - 1);
    let bar_in_seg = (whole as u64) / g.beats_per_bar as u64;
    let beat = (whole as u64 % g.beats_per_bar as u64) as u32 + 1;
    Bbt {
        bar: g.bars_before.round() as u32 + bar_in_seg as u32 + 1,
        beat,
        tick,
    }
}

/// The frame at which a bar, beat and tick begin.
pub fn bbt_to_frame(s: &Session, at: Bbt) -> u64 {
    let seg = segments(s);
    let bar0 = at.bar.saturating_sub(1) as f64;
    let g = seg
        .iter()
        .rev()
        .find(|g| g.bars_before <= bar0 + 1e-9)
        .unwrap_or(&seg[0]);
    let beats = (bar0 - g.bars_before) * g.beats_per_bar as f64
        + at.beat.saturating_sub(1) as f64
        + at.tick as f64 / TICKS as f64;
    g.start + (beats * g.beat).round() as u64
}

/// The nearest grid line to a frame (a position already on one stays where it is).
pub fn snap(s: &Session, frame: u64, grid: Grid) -> u64 {
    let step_in = |origin: u64, step: f64| -> u64 {
        if step <= 0.0 {
            return frame;
        }
        origin + (((frame.saturating_sub(origin)) as f64 / step).round() * step).round() as u64
    };
    match grid {
        Grid::Off => frame,
        Grid::Seconds(x) => step_in(0, x * s.sample_rate as f64),
        Grid::Frames(n) => step_in(0, n as f64),
        Grid::Bar | Grid::Beat | Grid::Subdivision(_) => {
            let seg = segments(s);
            let g = segment_at(&seg, frame);
            let step = match grid {
                Grid::Bar => g.beat * g.beats_per_bar as f64,
                Grid::Beat => g.beat,
                Grid::Subdivision(n) => g.beat / n.max(1) as f64,
                _ => unreachable!(),
            };
            let snapped = step_in(g.start, step);
            // a position nearer the next tempo point than the last line before it snaps to that point
            seg.iter()
                .find(|n| n.start > g.start && n.start.abs_diff(frame) < snapped.abs_diff(frame))
                .map(|n| n.start)
                .unwrap_or(snapped)
        }
    }
}

/// Frame rates for timecode. Drop-frame skips frame numbers (not frames) so 29.97 fps stays in step with the clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fps {
    F24,
    F25,
    F30,
    F2997Drop,
}

impl Fps {
    fn nominal(self) -> u64 {
        match self {
            Fps::F24 => 24,
            Fps::F25 => 25,
            Fps::F30 | Fps::F2997Drop => 30,
        }
    }
    fn real(self) -> f64 {
        match self {
            Fps::F2997Drop => 30000.0 / 1001.0,
            f => f.nominal() as f64,
        }
    }
}

/// `hh:mm:ss:ff` (`;` before the frames for drop-frame).
pub fn frame_to_timecode(s: &Session, frame: u64, fps: Fps) -> String {
    let mut n = (frame as f64 / s.sample_rate as f64 * fps.real()).floor() as u64;
    let nominal = fps.nominal();
    if fps == Fps::F2997Drop {
        // two frame numbers are skipped every minute except each tenth minute
        let per_10 = 17982;
        let (d, m) = (n / per_10, n % per_10);
        n += 18 * d + if m > 2 { 2 * ((m - 2) / 1798) } else { 0 };
    }
    let ff = n % nominal;
    let ss = n / nominal % 60;
    let mm = n / (nominal * 60) % 60;
    let hh = n / (nominal * 3600);
    let sep = if fps == Fps::F2997Drop { ';' } else { ':' };
    format!("{hh:02}:{mm:02}:{ss:02}{sep}{ff:02}")
}

/// The frame where a timecode begins; the reverse of [`frame_to_timecode`].
pub fn timecode_to_frame(s: &Session, text: &str, fps: Fps) -> Result<u64, String> {
    let parts: Vec<&str> = text.split([':', ';']).collect();
    if parts.len() != 4 {
        return Err("timecode is hours:minutes:seconds:frames".into());
    }
    let v: Result<Vec<u64>, _> = parts.iter().map(|p| p.trim().parse::<u64>()).collect();
    let v = v.map_err(|_| "timecode holds numbers".to_string())?;
    let (hh, mm, ss, ff) = (v[0], v[1], v[2], v[3]);
    let nominal = fps.nominal();
    if mm > 59 || ss > 59 || ff >= nominal {
        return Err("that is not a timecode".into());
    }
    let mut n = ((hh * 60 + mm) * 60 + ss) * nominal + ff;
    if fps == Fps::F2997Drop {
        if mm % 10 != 0 && ss == 0 && ff < 2 {
            return Err("that frame number does not exist in drop-frame timecode".into());
        }
        let total_minutes = hh * 60 + mm;
        n -= 2 * (total_minutes - total_minutes / 10);
    }
    Ok((n as f64 / fps.real() * s.sample_rate as f64).round() as u64)
}
