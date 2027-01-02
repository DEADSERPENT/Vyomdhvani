//! Panning and rendering for arbitrary speaker layouts (blueprint section 6, "Discrete speaker output").
//!
//! A layout is any list of speakers, each with a direction, an output channel, a role (main or
//! subwoofer), a trim and a delay. Sources are panned with vector-base amplitude panning (VBAP,
//! Pulkki 1997): a flat ring of speakers pans between the two neighbours that bracket the source, and a
//! layout with height or depth pans inside the triangle of three speakers that contains it. Gains are
//! power-normalised, so a source keeps its loudness wherever it sits.
//!
//! Limits, stated plainly: VBAP places a phantom source between speakers. It does not model room
//! acoustics or distance beyond the per-speaker delay and trim, and it cannot add height information to
//! a source that has none. A source outside the hull the speakers form goes to the nearest speaker.

use crate::model::{speaker_direction, Spherical};
use audio_dsp::{Limiter, Lr4};
use audio_types::{AudioBuffer, AudioSpec, SpeakerPosition};

/// Sanity bound on the number of speakers in one layout.
pub const MAX_SPEAKERS: usize = 256;
/// Elevation within which a layout is treated as a flat ring.
const PLANAR_DEG: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Main,
    Sub,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Speaker {
    pub name: String,
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub distance_m: f64,
    /// Zero-based output channel.
    pub output: usize,
    pub role: Role,
    pub gain_db: f64,
    pub delay_ms: f64,
    pub mute: bool,
}

type V3 = [f64; 3];

fn unit(az: f64, el: f64) -> V3 {
    let v = Spherical::new(az, el, 1.0).to_cartesian();
    [v.x, v.y, v.z]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Inverse of the 3x3 matrix whose rows are `r`, or `None` when it is (nearly) singular.
fn inverse3(r: [V3; 3]) -> Option<[V3; 3]> {
    let c0 = cross(r[1], r[2]);
    let det = dot(r[0], c0);
    if det.abs() < 1e-6 {
        return None;
    }
    let c1 = cross(r[2], r[0]);
    let c2 = cross(r[0], r[1]);
    // inv[row][col]: the cofactor vectors are the columns of the inverse
    Some([
        [c0[0] / det, c1[0] / det, c2[0] / det],
        [c0[1] / det, c1[1] / det, c2[1] / det],
        [c0[2] / det, c1[2] / det, c2[2] / det],
    ])
}

struct Tri {
    idx: [usize; 3],
    inv: [V3; 3],
}

enum Kind {
    Single,
    /// Speaker indices sorted by azimuth, and their azimuths in radians.
    Ring {
        order: Vec<usize>,
        az: Vec<f64>,
    },
    Hull {
        tris: Vec<Tri>,
        /// For each imaginary speaker, the real ones around it, which share what it would play.
        around: Vec<Vec<usize>>,
    },
}

/// Computes speaker gains for a source direction.
pub struct Panner {
    /// Real speakers first; imaginary hull-closing speakers (if any) after them.
    dirs: Vec<V3>,
    real: usize,
    kind: Kind,
}

impl Panner {
    /// `speakers` are (azimuth, elevation) in degrees.
    pub fn new(speakers: &[(f64, f64)]) -> Result<Self, String> {
        let n = speakers.len();
        if n == 0 {
            return Err("a layout needs at least one main speaker".into());
        }
        if n > MAX_SPEAKERS {
            return Err(format!(
                "{n} speakers is more than the limit of {MAX_SPEAKERS}"
            ));
        }
        if speakers
            .iter()
            .any(|(a, e)| !a.is_finite() || !e.is_finite())
        {
            return Err("a speaker position is not a number".into());
        }
        let mut dirs: Vec<V3> = speakers.iter().map(|&(a, e)| unit(a, e)).collect();
        if n == 1 {
            return Ok(Self {
                dirs,
                real: 1,
                kind: Kind::Single,
            });
        }
        if speakers.iter().all(|&(_, e)| e.abs() <= PLANAR_DEG) {
            let mut order: Vec<usize> = (0..n).collect();
            order.sort_by(|&a, &b| {
                crate::model::wrap_deg(speakers[a].0)
                    .partial_cmp(&crate::model::wrap_deg(speakers[b].0))
                    .unwrap()
            });
            let az = order
                .iter()
                .map(|&i| crate::model::wrap_deg(speakers[i].0).to_radians())
                .collect();
            return Ok(Self {
                dirs,
                real: n,
                kind: Kind::Ring { order, az },
            });
        }

        // Height or depth: triangulate the speakers' convex hull. Imaginary speakers at the zenith and
        // nadir close the hull when the real ones do not surround the listener; the speakers around each share its sound,
        // as in ITU-R BS.2127, so that a source can pass overhead.
        if !speakers.iter().any(|&(_, e)| e >= 50.0) {
            dirs.push([0.0, 1.0, 0.0]);
        }
        if !speakers.iter().any(|&(_, e)| e <= -50.0) {
            dirs.push([0.0, -1.0, 0.0]);
        }
        let tris: Vec<Tri> = convex_hull(&dirs)
            .into_iter()
            .filter_map(|[i, j, k]| {
                inverse3([dirs[i], dirs[j], dirs[k]]).map(|inv| Tri {
                    idx: [i, j, k],
                    inv,
                })
            })
            .collect();
        if tris.is_empty() {
            return Err(
                "these speaker positions cannot be triangulated; spread them around the listener"
                    .into(),
            );
        }
        let around = (n..dirs.len())
            .map(|v| {
                let mut near: Vec<usize> = (tris.iter())
                    .filter(|t| t.idx.contains(&v))
                    .flat_map(|t| t.idx)
                    .filter(|&i| i < n)
                    .collect();
                near.sort_unstable();
                near.dedup();
                near
            })
            .collect();
        Ok(Self {
            dirs,
            real: n,
            kind: Kind::Hull { tris, around },
        })
    }

    pub fn speakers(&self) -> usize {
        self.real
    }

    fn nearest(&self, p: V3) -> usize {
        (0..self.real)
            .max_by(|&a, &b| {
                dot(self.dirs[a], p)
                    .partial_cmp(&dot(self.dirs[b], p))
                    .unwrap()
            })
            .unwrap_or(0)
    }

    fn one_hot_into(&self, i: usize, out: &mut [f64]) {
        out[..self.real].fill(0.0);
        out[i] = 1.0;
    }

    /// Power-normalised gains (sum of squares 1) for a source at `azimuth_deg`, `elevation_deg`.
    pub fn gains(&self, azimuth_deg: f64, elevation_deg: f64) -> Vec<f64> {
        let mut g = vec![0.0; self.real];
        self.gains_into(azimuth_deg, elevation_deg, &mut g);
        g
    }

    /// The same gains written into `out` (at least `speakers()` long) without allocating, so a source can be moved on the
    /// render thread. Entries beyond `speakers()` are left alone.
    pub fn gains_into(&self, azimuth_deg: f64, elevation_deg: f64, out: &mut [f64]) {
        assert!(
            out.len() >= self.real,
            "gains_into needs room for {} gains",
            self.real
        );
        let p = unit(azimuth_deg, elevation_deg);
        match &self.kind {
            Kind::Single => out[0] = 1.0,
            Kind::Ring { order, az } => {
                let a = crate::model::wrap_deg(azimuth_deg).to_radians();
                let src = [a.sin(), -a.cos()]; // (x, z)
                let m = order.len();
                let mut best: Option<(f64, usize, f64, f64)> = None;
                for pair in 0..m {
                    let (i, j) = (pair, (pair + 1) % m);
                    let span = (az[j] - az[i]).rem_euclid(std::f64::consts::TAU);
                    if span < 1e-6 || span >= std::f64::consts::PI - 1e-6 {
                        continue; // coincident speakers, or a gap too wide to pan across
                    }
                    let ua = [az[i].sin(), -az[i].cos()];
                    let ub = [az[j].sin(), -az[j].cos()];
                    let det = ua[0] * ub[1] - ua[1] * ub[0];
                    if det.abs() < 1e-9 {
                        continue;
                    }
                    // solve src = ga*ua + gb*ub
                    let ga = (src[0] * ub[1] - src[1] * ub[0]) / det;
                    let gb = (ua[0] * src[1] - ua[1] * src[0]) / det;
                    let worst = ga.min(gb);
                    if best.is_none_or(|b| worst > b.0) {
                        best = Some((worst, pair, ga, gb));
                    }
                }
                match best {
                    Some((worst, pair, ga, gb)) if worst >= -1e-9 => {
                        let norm = (ga * ga + gb * gb).sqrt();
                        out[..self.real].fill(0.0);
                        out[order[pair]] = ga.max(0.0) / norm;
                        out[order[(pair + 1) % m]] = gb.max(0.0) / norm;
                    }
                    _ => self.one_hot_into(self.nearest(p), out),
                }
            }
            Kind::Hull { tris, around } => {
                let mut best: Option<(f64, &Tri, V3)> = None;
                for t in tris {
                    let g = [
                        p[0] * t.inv[0][0] + p[1] * t.inv[1][0] + p[2] * t.inv[2][0],
                        p[0] * t.inv[0][1] + p[1] * t.inv[1][1] + p[2] * t.inv[2][1],
                        p[0] * t.inv[0][2] + p[1] * t.inv[1][2] + p[2] * t.inv[2][2],
                    ];
                    let worst = g[0].min(g[1]).min(g[2]);
                    if best.as_ref().is_none_or(|b| worst > b.0) {
                        best = Some((worst, t, g));
                    }
                }
                let Some((worst, tri, g)) = best else {
                    return self.one_hot_into(self.nearest(p), out);
                };
                if worst < -1e-6 {
                    return self.one_hot_into(self.nearest(p), out);
                }
                out[..self.real].fill(0.0);
                for (slot, &si) in tri.idx.iter().enumerate() {
                    let g = g[slot].max(0.0);
                    if si < self.real {
                        out[si] += g;
                    } else {
                        let near = &around[si - self.real];
                        let each = g / (near.len().max(1) as f64).sqrt();
                        near.iter().for_each(|&i| out[i] += each);
                    }
                }
                let norm = out[..self.real].iter().map(|x| x * x).sum::<f64>().sqrt();
                if norm < 1e-12 {
                    return self.one_hot_into(self.nearest(p), out);
                }
                out[..self.real].iter_mut().for_each(|x| *x /= norm);
            }
        }
    }
}

/// Faces of the convex hull of points that all lie on the unit sphere, as index triples. Incremental construction
/// (O(n^2) for the few hundred speakers allowed): a point sees the faces whose plane it is strictly outside; those faces are
/// replaced by a fan from the point to the horizon. Points on a face's plane do not see it, so four or more coplanar
/// speakers (a cube, a symmetric ring) are triangulated once rather than with every overlapping triangle.
fn convex_hull(pts: &[V3]) -> Vec<[usize; 3]> {
    const TOL: f64 = 1e-9;
    let n = pts.len();
    if n < 4 {
        return if n == 3 { vec![[0, 1, 2]] } else { Vec::new() };
    }
    // a starting tetrahedron of four points that are not coplanar
    let i0 = 0;
    let Some(i1) = (1..n).find(|&i| dot(sub(pts[i], pts[i0]), sub(pts[i], pts[i0])) > 1e-12) else {
        return Vec::new();
    };
    let edge = sub(pts[i1], pts[i0]);
    let Some(i2) = (1..n).find(|&i| {
        i != i1
            && dot(
                cross(edge, sub(pts[i], pts[i0])),
                cross(edge, sub(pts[i], pts[i0])),
            ) > 1e-12
    }) else {
        return Vec::new();
    };
    let base = cross(edge, sub(pts[i2], pts[i0]));
    let Some(i3) =
        (1..n).find(|&i| i != i1 && i != i2 && dot(base, sub(pts[i], pts[i0])).abs() > 1e-9)
    else {
        return Vec::new();
    };

    let corners = [pts[i0], pts[i1], pts[i2], pts[i3]];
    let centre: V3 = [
        corners.iter().map(|p| p[0]).sum::<f64>() / 4.0,
        corners.iter().map(|p| p[1]).sum::<f64>() / 4.0,
        corners.iter().map(|p| p[2]).sum::<f64>() / 4.0,
    ];
    // a face carries its outward unit normal and plane offset; the winding is chosen so the normal points away from the centre
    let make = |a: usize, b: usize, c: usize| -> ([usize; 3], V3, f64) {
        let mut f = [a, b, c];
        let mut nrm = cross(sub(pts[b], pts[a]), sub(pts[c], pts[a]));
        if dot(nrm, sub(pts[a], centre)) < 0.0 {
            f = [a, c, b];
            nrm = [-nrm[0], -nrm[1], -nrm[2]];
        }
        let len = dot(nrm, nrm).sqrt().max(1e-300);
        let nrm = [nrm[0] / len, nrm[1] / len, nrm[2] / len];
        (f, nrm, dot(nrm, pts[a]))
    };
    let mut faces: Vec<([usize; 3], V3, f64)> = vec![
        make(i0, i1, i2),
        make(i0, i1, i3),
        make(i0, i2, i3),
        make(i1, i2, i3),
    ];
    let used = [i0, i1, i2, i3];
    for p in 0..n {
        if used.contains(&p) {
            continue;
        }
        let visible: Vec<bool> = faces
            .iter()
            .map(|(_, nrm, d)| dot(*nrm, pts[p]) - d > TOL)
            .collect();
        if !visible.iter().any(|&v| v) {
            continue; // inside, or already on the surface of the hull
        }
        // horizon: edges of visible faces whose twin belongs to a face that stays
        let mut horizon: Vec<(usize, usize)> = Vec::new();
        for (fi, (f, _, _)) in faces.iter().enumerate() {
            if !visible[fi] {
                continue;
            }
            for e in 0..3 {
                let (a, b) = (f[e], f[(e + 1) % 3]);
                let twin_stays = faces.iter().enumerate().any(|(gi, (g, _, _))| {
                    !visible[gi] && (0..3).any(|k| g[k] == b && g[(k + 1) % 3] == a)
                });
                if twin_stays {
                    horizon.push((a, b));
                }
            }
        }
        let mut next: Vec<([usize; 3], V3, f64)> = faces
            .iter()
            .enumerate()
            .filter(|(i, _)| !visible[*i])
            .map(|(_, f)| *f)
            .collect();
        for (a, b) in horizon {
            next.push(make(a, b, p));
        }
        faces = next;
    }
    faces.into_iter().map(|(f, _, _)| f).collect()
}

// ---------------------------------------------------------------- rendering

#[derive(Clone, Copy, Debug)]
pub struct RenderOptions {
    /// Send the low end of every channel to the subwoofers and high-pass the mains.
    pub bass_management: bool,
    pub crossover_hz: f64,
    /// Gain applied to the source's LFE channel on its way to the subwoofers.
    pub lfe_gain_db: f64,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            bass_management: false,
            crossover_hz: 80.0,
            lfe_gain_db: 0.0,
        }
    }
}

/// Render `input` to the speaker array. Each source channel is a virtual speaker at its standard
/// direction (BS.775), panned to the layout's main speakers. The output has `max(output) + 1` channels
/// (unassigned outputs are silent) and is `max(delay)` frames longer than the input so delays never cut
/// audio. The result has no standard layout; write it with a custom channel mask.
pub fn render_layout(
    input: &AudioBuffer,
    speakers: &[Speaker],
    opts: &RenderOptions,
) -> Result<AudioBuffer, String> {
    render_layout_with(input, None, speakers, opts)
}

/// The same, with what is already meant for each main speaker added: `feeds` has a channel for every one of them, in the order of
/// `speakers`, and as many frames as `input`. Trims, delays and bass management are for these too.
pub fn render_layout_with(
    input: &AudioBuffer,
    feeds: Option<&[f32]>,
    speakers: &[Speaker],
    opts: &RenderOptions,
) -> Result<AudioBuffer, String> {
    if speakers.is_empty() {
        return Err("the layout has no speakers".into());
    }
    if speakers.len() > MAX_SPEAKERS {
        return Err(format!(
            "{} speakers is more than the limit of {MAX_SPEAKERS}",
            speakers.len()
        ));
    }
    let layout = input
        .spec
        .layout
        .ok_or("the source has no channel layout to place in the room")?;
    let mains: Vec<&Speaker> = speakers.iter().filter(|s| s.role == Role::Main).collect();
    let subs: Vec<&Speaker> = speakers.iter().filter(|s| s.role == Role::Sub).collect();
    if mains.is_empty() {
        return Err("the layout needs at least one main speaker".into());
    }
    for s in speakers {
        if !(s.gain_db.is_finite() && s.delay_ms.is_finite() && s.delay_ms >= 0.0) {
            return Err(format!("speaker '{}' has an invalid trim or delay", s.name));
        }
    }
    let out_ch = speakers.iter().map(|s| s.output).max().unwrap() + 1;
    if out_ch > u16::MAX as usize {
        return Err("too many output channels".into());
    }

    let panner = Panner::new(
        &mains
            .iter()
            .map(|s| (s.azimuth_deg, s.elevation_deg))
            .collect::<Vec<_>>(),
    )?;
    if feeds.is_some_and(|f| f.len() != input.frames() * mains.len()) {
        return Err("what is meant for the speakers does not have the length of the mix".into());
    }
    let rate = input.spec.sample_rate as f64;
    let positions = layout.positions();
    let in_ch = input.spec.channels;

    // Per source channel: sparse (main index, gain) pairs, or the LFE marker.
    let mut lfe_channel: Option<usize> = None;
    let mut routes: Vec<Vec<(usize, f64)>> = vec![Vec::new(); in_ch];
    let mut full_range_channels = 0usize;
    for (c, pos) in positions.iter().enumerate().take(in_ch) {
        if *pos == SpeakerPosition::Lfe {
            lfe_channel = Some(c);
            continue;
        }
        let d = speaker_direction(*pos, layout).ok_or("a source channel has no direction")?;
        full_range_channels += 1;
        routes[c] = panner
            .gains(d.azimuth_deg, d.elevation_deg)
            .into_iter()
            .enumerate()
            .filter(|(_, g)| *g > 1e-9)
            .collect();
    }

    let trim = |s: &Speaker| {
        if s.mute {
            0.0
        } else {
            10f64.powf(s.gain_db / 20.0)
        }
    };
    let main_trim: Vec<f64> = mains.iter().map(|s| trim(s)).collect();
    let delay_frames = |s: &Speaker| (s.delay_ms * rate / 1000.0).round() as usize;
    let max_delay = speakers.iter().map(delay_frames).max().unwrap_or(0);
    let frames = input.frames();
    let mut out = vec![0.0f32; (frames + max_delay) * out_ch];

    let manage = opts.bass_management && !subs.is_empty();
    let mut split: Vec<Lr4> = (0..in_ch)
        .map(|_| Lr4::new(input.spec.sample_rate, opts.crossover_hz.clamp(20.0, 400.0)))
        .collect();
    let mut split_feeds: Vec<Lr4> = (0..mains.len())
        .map(|_| Lr4::new(input.spec.sample_rate, opts.crossover_hz.clamp(20.0, 400.0)))
        .collect();
    let bass_w = if full_range_channels > 0 {
        1.0 / (full_range_channels as f64).sqrt()
    } else {
        0.0
    };
    let lfe_g = 10f64.powf(opts.lfe_gain_db / 20.0);
    let sub_w = 1.0 / (subs.len().max(1) as f64).sqrt();
    let sub_trim: Vec<f64> = subs.iter().map(|s| trim(s)).collect();
    let main_delay: Vec<usize> = mains.iter().map(|s| delay_frames(s)).collect();
    let sub_delay: Vec<usize> = subs.iter().map(|s| delay_frames(s)).collect();

    for t in 0..frames {
        let frame = &input.samples[t * in_ch..(t + 1) * in_ch];
        let mut bass = 0.0f64;
        for c in 0..in_ch {
            let x = if frame[c].is_finite() {
                frame[c] as f64
            } else {
                0.0
            };
            if Some(c) == lfe_channel {
                bass += x * lfe_g;
                continue;
            }
            let hi = if manage {
                let (lo, hi) = split[c].tick(x);
                bass += lo * bass_w;
                hi
            } else {
                x
            };
            for &(m, g) in &routes[c] {
                let o = (t + main_delay[m]) * out_ch + mains[m].output;
                out[o] += (hi * g * main_trim[m]) as f32;
            }
        }
        if let Some(f) = feeds {
            for (m, x) in f[t * mains.len()..(t + 1) * mains.len()].iter().enumerate() {
                let x = if x.is_finite() { *x as f64 } else { 0.0 };
                let hi = if manage {
                    let (lo, hi) = split_feeds[m].tick(x);
                    bass += lo * bass_w;
                    hi
                } else {
                    x
                };
                let o = (t + main_delay[m]) * out_ch + mains[m].output;
                out[o] += (hi * main_trim[m]) as f32;
            }
        }
        if !subs.is_empty() && bass != 0.0 {
            for (k, s) in subs.iter().enumerate() {
                let o = (t + sub_delay[k]) * out_ch + s.output;
                out[o] += (bass * sub_w * sub_trim[k]) as f32;
            }
        }
    }
    Ok(AudioBuffer {
        spec: AudioSpec {
            sample_rate: input.spec.sample_rate,
            channels: out_ch,
            layout: None,
        },
        samples: out,
    })
}

/// A true-peak limiter on the finished array. Panning sums correlated channels, so the graph's own limiter
/// (which runs before the panner) cannot promise the ceiling at the speakers. The lookahead latency is
/// removed, so the result has exactly the input's length and alignment.
pub fn limit_true_peak(buf: &AudioBuffer, ceiling_db: f64) -> AudioBuffer {
    let mut out = buf.clone();
    limit_true_peak_in_place(&mut out, ceiling_db);
    out
}

/// `limit_true_peak` on a buffer the caller no longer needs: the limiter works in place, so the only extra memory is the
/// lookahead tail (a few thousand frames), not a second and third copy of a multi-gigabyte render.
pub fn limit_true_peak_in_place(buf: &mut AudioBuffer, ceiling_db: f64) {
    let ch = buf.spec.channels;
    let mut lim = Limiter::new(buf.spec.sample_rate, ch, ceiling_db, 1.5, 50.0);
    let latency = lim.latency_frames();
    for block in buf.samples.chunks_mut(4096 * ch) {
        lim.process(block);
    }
    // flush the lookahead with silence; those frames are the end of the signal, delayed by `latency`
    let mut tail = vec![0.0f32; latency * ch];
    for block in tail.chunks_mut(4096 * ch) {
        lim.process(block);
    }
    // the first `latency` frames out are the limiter's delay line: drop them so the result is aligned with the input
    buf.samples.drain(..latency * ch);
    buf.samples.extend_from_slice(&tail);
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_types::ChannelLayout;

    #[test]
    fn a_source_passes_overhead_without_stopping_at_one_side() {
        let p = Panner::new(&dirs_71_4()).unwrap();
        // straight above, all four above play alike
        let top = p.gains(0.0, 90.0);
        assert!(top[7..].iter().all(|g| (g - 0.5).abs() < 1e-9), "{top:?}");
        // from the back over the head to the front: always the same power, no steps, and always on towards the front
        let (mut last, mut ahead) = (p.gains(180.0, 0.0), -1.0);
        for k in 1..=360 {
            let el = k as f64 / 2.0;
            let g = match el <= 90.0 {
                true => p.gains(180.0, el),
                false => p.gains(0.0, 180.0 - el),
            };
            assert!((power(&g) - 1.0).abs() < 1e-9);
            let step = (g.iter().zip(&last))
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            assert!(step < 0.04, "a step of {step} at {el}");
            let y: f64 = (g.iter().zip(dirs_71_4()))
                .map(|(g, (a, e))| g * a.to_radians().cos() * e.to_radians().cos())
                .sum();
            assert!(y >= ahead - 0.35, "{y} after {ahead} at {el}");
            (last, ahead) = (g, y.max(ahead));
        }
        assert!((last[2] - 1.0).abs() < 1e-9);
    }

    fn main_spk(name: &str, az: f64, el: f64, out: usize) -> Speaker {
        Speaker {
            name: name.into(),
            azimuth_deg: az,
            elevation_deg: el,
            distance_m: 3.0,
            output: out,
            role: Role::Main,
            gain_db: 0.0,
            delay_ms: 0.0,
            mute: false,
        }
    }
    fn sub_spk(name: &str, out: usize) -> Speaker {
        Speaker {
            role: Role::Sub,
            distance_m: 1.5,
            ..main_spk(name, 0.0, 0.0, out)
        }
    }
    fn power(g: &[f64]) -> f64 {
        g.iter().map(|x| x * x).sum()
    }
    fn dirs_71_4() -> Vec<(f64, f64)> {
        vec![
            (-30.0, 0.0),
            (30.0, 0.0),
            (0.0, 0.0),
            (-150.0, 0.0),
            (150.0, 0.0),
            (-90.0, 0.0),
            (90.0, 0.0),
            (-45.0, 45.0),
            (45.0, 45.0),
            (-135.0, 45.0),
            (135.0, 45.0),
        ]
    }
    fn ring(n: usize) -> Vec<(f64, f64)> {
        (0..n)
            .map(|i| (crate::model::wrap_deg(360.0 * i as f64 / n as f64), 0.0))
            .collect()
    }
    fn dome() -> Vec<(f64, f64)> {
        let mut v = ring(12);
        v.extend((0..8).map(|i| (crate::model::wrap_deg(45.0 * i as f64), 35.0)));
        v.extend((0..4).map(|i| (crate::model::wrap_deg(90.0 * i as f64), 65.0)));
        v.push((0.0, 90.0));
        v
    }

    #[test]
    fn a_source_at_a_speaker_goes_only_to_that_speaker_in_every_kind_of_layout() {
        for (name, layout) in [
            ("ring8", ring(8)),
            ("7.1.4", dirs_71_4()),
            ("dome25", dome()),
            ("stereo", vec![(-30.0, 0.0), (30.0, 0.0)]),
        ] {
            let p = Panner::new(&layout).unwrap();
            for (i, &(az, el)) in layout.iter().enumerate() {
                let g = p.gains(az, el);
                assert!((g[i] - 1.0).abs() < 1e-6, "{name} speaker {i}: {g:?}");
                assert!(
                    g.iter().enumerate().all(|(k, &x)| k == i || x < 1e-6),
                    "{name} speaker {i} leaked: {g:?}"
                );
            }
        }
    }

    fn cube() -> Vec<(f64, f64)> {
        let el = (1.0f64 / 3.0f64.sqrt()).asin().to_degrees();
        let mut v = Vec::new();
        for e in [-el, el] {
            for a in [45.0, 135.0, -135.0, -45.0] {
                v.push((a, e));
            }
        }
        v
    }

    #[test]
    fn the_hull_triangulates_coplanar_faces_once() {
        // Points in convex position on a sphere: a triangulated hull has exactly 2n - 4 faces. A cube has six four-point
        // faces; accepting every triangle of every coplanar quad would give more.
        for (name, layout) in [("cube", cube()), ("7.1.4", dirs_71_4()), ("dome25", dome())] {
            let p = Panner::new(&layout).unwrap();
            let Kind::Hull { tris, .. } = &p.kind else {
                panic!("{name} is not a hull")
            };
            let points = p.dirs.len();
            assert_eq!(
                tris.len(),
                2 * points - 4,
                "{name}: {} faces for {points} points",
                tris.len()
            );
            let mut seen = std::collections::HashSet::new();
            for t in tris {
                let mut k = t.idx;
                k.sort_unstable();
                assert!(seen.insert(k), "{name}: face {k:?} appears twice");
            }
        }
    }

    #[test]
    fn a_cube_pans_every_direction_into_power_one_gains() {
        let p = Panner::new(&cube()).unwrap();
        for az in (-180..180).step_by(11) {
            for el in (-80..=80).step_by(10) {
                let g = p.gains(az as f64, el as f64);
                assert!(
                    (power(&g) - 1.0).abs() < 1e-6 && g.iter().all(|&x| x >= -1e-12),
                    "az {az} el {el}: {g:?}"
                );
            }
        }
    }

    #[test]
    fn gains_into_matches_gains_without_allocating_a_result() {
        let p = Panner::new(&dirs_71_4()).unwrap();
        let mut buf = [9.0f64; 16];
        for (az, el) in [(0.0, 0.0), (33.0, 20.0), (-120.0, 45.0), (170.0, -10.0)] {
            p.gains_into(az, el, &mut buf);
            assert_eq!(&buf[..p.speakers()], p.gains(az, el).as_slice());
            assert!(
                buf[p.speakers()..].iter().all(|&x| x == 9.0),
                "entries past the speakers are untouched"
            );
        }
    }

    #[test]
    fn a_large_array_triangulates_quickly() {
        let layout: Vec<(f64, f64)> = (0..250)
            .map(|i| {
                (
                    (i * 137) as f64 % 360.0 - 180.0,
                    ((i * 53) as f64 % 160.0) - 80.0,
                )
            })
            .collect();
        let start = std::time::Instant::now();
        let p = Panner::new(&layout).unwrap();
        assert!(
            start.elapsed().as_secs_f64() < 5.0,
            "took {:?}",
            start.elapsed()
        );
        let g = p.gains(10.0, 10.0);
        assert!((power(&g) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn gains_are_power_normalised_and_never_negative_for_any_direction() {
        for (name, layout) in [
            ("ring12", ring(12)),
            ("7.1.4", dirs_71_4()),
            ("dome25", dome()),
        ] {
            let p = Panner::new(&layout).unwrap();
            for az in (-180..180).step_by(7) {
                for el in (-60..=90).step_by(15) {
                    let g = p.gains(az as f64, el as f64);
                    assert!(
                        (power(&g) - 1.0).abs() < 1e-6,
                        "{name} az {az} el {el}: power {}",
                        power(&g)
                    );
                    assert!(
                        g.iter().all(|&x| x >= -1e-12 && x.is_finite()),
                        "{name} az {az} el {el}: {g:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_ring_pans_between_the_two_neighbours_only() {
        let p = Panner::new(&ring(8)).unwrap();
        // 8 speakers 45 degrees apart: a source at 22.5 is the midpoint of speakers at 0 and 45.
        let g = p.gains(22.5, 0.0);
        assert!(
            (g[0] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6
                && (g[1] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6,
            "{g:?}"
        );
        assert!(
            g.iter().enumerate().all(|(k, &x)| k < 2 || x < 1e-9),
            "{g:?}"
        );
    }

    #[test]
    fn stereo_centre_is_equal_power_and_outside_the_pair_goes_to_the_nearest_speaker() {
        let p = Panner::new(&[(-30.0, 0.0), (30.0, 0.0)]).unwrap();
        let g = p.gains(0.0, 0.0);
        assert!((g[0] - g[1]).abs() < 1e-9 && (power(&g) - 1.0).abs() < 1e-9);
        let out = p.gains(80.0, 0.0);
        assert_eq!(out, vec![0.0, 1.0]);
        let behind = p.gains(180.0, 0.0);
        assert!((power(&behind) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_symmetric_layout_gives_mirror_image_gains() {
        let layout = dirs_71_4();
        let p = Panner::new(&layout).unwrap();
        // mirror pairs: (0,1) front, (3,4) back, (5,6) side, (7,8) top front, (9,10) top back
        for (l, r) in [(0, 1), (3, 4), (5, 6), (7, 8), (9, 10)] {
            for az in [10.0, 25.0, 60.0, 100.0, 140.0] {
                for el in [0.0, 20.0, 50.0] {
                    let a = p.gains(az, el);
                    let b = p.gains(-az, el);
                    assert!(
                        (a[l] - b[r]).abs() < 1e-6 && (a[r] - b[l]).abs() < 1e-6,
                        "az {az} el {el} pair ({l},{r})"
                    );
                }
            }
        }
    }

    #[test]
    fn height_speakers_take_a_source_above_the_ear_plane() {
        let p = Panner::new(&dirs_71_4()).unwrap();
        let g = p.gains(0.0, 60.0); // straight ahead and up
        let top: f64 = g[7..].iter().map(|x| x * x).sum();
        assert!(
            top > 0.5,
            "most of the power should be in the height speakers: {g:?}"
        );
        let ground = p.gains(0.0, 0.0);
        assert!(
            ground[7..].iter().all(|&x| x < 1e-6),
            "a source at ear height must not feed the heights: {ground:?}"
        );
    }

    #[test]
    fn handles_one_speaker_two_speakers_and_duplicates_without_panicking() {
        assert_eq!(
            Panner::new(&[(10.0, 0.0)]).unwrap().gains(-120.0, 40.0),
            vec![1.0]
        );
        let dup = Panner::new(&[(30.0, 0.0), (30.0, 0.0), (-30.0, 0.0)]).unwrap();
        for az in [-170.0, -30.0, 0.0, 30.0, 100.0] {
            assert!((power(&dup.gains(az, 0.0)) - 1.0).abs() < 1e-6);
        }
        assert!(Panner::new(&[]).is_err());
        assert!(Panner::new(&[(f64::NAN, 0.0), (0.0, 0.0)]).is_err());
        assert!(Panner::new(&vec![(0.0, 0.0); MAX_SPEAKERS + 1]).is_err());
    }

    #[test]
    fn large_arrays_triangulate_and_pan_in_reasonable_time() {
        let mut big = ring(100);
        big.extend((0..60).map(|i| (crate::model::wrap_deg(6.0 * i as f64), 40.0)));
        let start = std::time::Instant::now();
        let p = Panner::new(&big).unwrap();
        for az in (-180..180).step_by(11) {
            let g = p.gains(az as f64, 20.0);
            assert!((power(&g) - 1.0).abs() < 1e-6);
        }
        assert!(
            start.elapsed().as_secs_f64() < 60.0,
            "160 speakers took {:?}",
            start.elapsed()
        );
    }

    fn stereo_impulse(left: bool, frames: usize) -> AudioBuffer {
        let mut b = AudioBuffer::new(AudioSpec::new(48000, ChannelLayout::Stereo));
        b.samples = vec![0.0; frames * 2];
        b.samples[(frames / 2) * 2 + if left { 0 } else { 1 }] = 1.0;
        b
    }

    #[test]
    fn rendering_puts_left_and_right_on_the_speakers_at_their_angles() {
        // 5.1 speakers on outputs 0..5 in the usual order; stereo L/R sit at -30 / +30, exactly on FL / FR.
        let layout = vec![
            main_spk("FL", -30.0, 0.0, 0),
            main_spk("FR", 30.0, 0.0, 1),
            main_spk("FC", 0.0, 0.0, 2),
            sub_spk("LFE", 3),
            main_spk("BL", -110.0, 0.0, 4),
            main_spk("BR", 110.0, 0.0, 5),
        ];
        let l = render_layout(
            &stereo_impulse(true, 100),
            &layout,
            &RenderOptions::default(),
        )
        .unwrap();
        assert_eq!((l.spec.channels, l.spec.layout), (6, None));
        let at = (100 / 2) * 6;
        assert!(
            (l.samples[at] - 1.0).abs() < 1e-6,
            "FL carries the left channel"
        );
        assert!(
            l.samples[at + 1..at + 6].iter().all(|x| x.abs() < 1e-6),
            "nothing else does: {:?}",
            &l.samples[at..at + 6]
        );
        let r = render_layout(
            &stereo_impulse(false, 100),
            &layout,
            &RenderOptions::default(),
        )
        .unwrap();
        assert!((r.samples[at + 1] - 1.0).abs() < 1e-6 && r.samples[at].abs() < 1e-6);
    }

    #[test]
    fn output_channel_count_follows_the_highest_output_with_silent_gaps() {
        let layout = vec![main_spk("A", -30.0, 0.0, 0), main_spk("B", 30.0, 0.0, 9)];
        let out = render_layout(
            &stereo_impulse(true, 64),
            &layout,
            &RenderOptions::default(),
        )
        .unwrap();
        assert_eq!(out.spec.channels, 10);
        for f in 0..64 {
            assert!(
                out.samples[f * 10 + 1..f * 10 + 9]
                    .iter()
                    .all(|&x| x == 0.0),
                "outputs 1 to 8 are unassigned"
            );
        }
    }

    #[test]
    fn large_custom_arrays_render_to_that_many_channels() {
        let mut layout: Vec<Speaker> = ring(24)
            .into_iter()
            .enumerate()
            .map(|(i, (az, el))| main_spk(&format!("S{i}"), az, el, i))
            .collect();
        layout.push(sub_spk("SUB", 24));
        let mut src = AudioBuffer::new(AudioSpec::new(48000, ChannelLayout::Stereo));
        src.samples = (0..4800 * 2)
            .map(|i| ((i as f32) * 0.01).sin() * 0.5)
            .collect();
        let out = render_layout(&src, &layout, &RenderOptions::default()).unwrap();
        assert_eq!(out.spec.channels, 25);
        assert_eq!(out.frames(), 4800);
        assert!(out.samples.iter().all(|x| x.is_finite()));
        assert!(out.samples.iter().any(|x| x.abs() > 0.1));
    }

    #[test]
    fn delay_trim_and_mute_apply_per_speaker() {
        let mut a = main_spk("FL", -30.0, 0.0, 0);
        a.delay_ms = 10.0; // 480 frames at 48 kHz
        a.gain_db = -6.0206; // half amplitude
        let mut b = main_spk("FR", 30.0, 0.0, 1);
        b.mute = true;
        let src = stereo_impulse(true, 1000);
        let out = render_layout(&src, &[a, b], &RenderOptions::default()).unwrap();
        assert_eq!(
            out.frames(),
            1000 + 480,
            "delays extend the render so nothing is cut"
        );
        let hit = (500 + 480) * 2;
        assert!(
            (out.samples[hit] - 0.5).abs() < 1e-4,
            "delayed and 6 dB down: {}",
            out.samples[hit]
        );
        assert!(
            out.samples[500 * 2].abs() < 1e-9,
            "nothing at the undelayed position"
        );
        let src_r = stereo_impulse(false, 1000);
        let silent = render_layout(
            &src_r,
            &[main_spk("FL", -30.0, 0.0, 0), {
                let mut m = main_spk("FR", 30.0, 0.0, 1);
                m.mute = true;
                m
            }],
            &RenderOptions::default(),
        )
        .unwrap();
        assert!(
            silent.samples.iter().all(|&x| x == 0.0),
            "a muted speaker is silent"
        );
    }

    #[test]
    fn bass_management_sends_lows_to_the_sub_and_highs_to_the_mains() {
        let layout = vec![
            main_spk("L", -30.0, 0.0, 0),
            main_spk("R", 30.0, 0.0, 1),
            sub_spk("SUB", 2),
        ];
        let tone = |hz: f64| {
            let mut b = AudioBuffer::new(AudioSpec::new(48000, ChannelLayout::Stereo));
            b.samples = (0..48000)
                .flat_map(|i| {
                    let v =
                        (2.0 * std::f64::consts::PI * hz * i as f64 / 48000.0).sin() as f32 * 0.5;
                    [v, v]
                })
                .collect();
            b
        };
        let rms = |buf: &AudioBuffer, ch: usize| {
            let n = buf.frames();
            ((n / 2..n)
                .map(|f| (buf.samples[f * buf.spec.channels + ch] as f64).powi(2))
                .sum::<f64>()
                / (n / 2) as f64)
                .sqrt()
        };
        let opts = RenderOptions {
            bass_management: true,
            ..Default::default()
        };
        let low = render_layout(&tone(40.0), &layout, &opts).unwrap();
        assert!(
            rms(&low, 2) > 5.0 * rms(&low, 0),
            "a 40 Hz tone lives in the sub: sub {} main {}",
            rms(&low, 2),
            rms(&low, 0)
        );
        let high = render_layout(&tone(2000.0), &layout, &opts).unwrap();
        assert!(
            rms(&high, 0) > 20.0 * rms(&high, 2),
            "a 2 kHz tone lives in the mains: main {} sub {}",
            rms(&high, 0),
            rms(&high, 2)
        );
        // Without bass management the sub only carries the source's LFE, which stereo does not have.
        let plain = render_layout(&tone(40.0), &layout, &RenderOptions::default()).unwrap();
        assert!(rms(&plain, 2) < 1e-9);
    }

    #[test]
    fn a_surround_source_keeps_its_lfe_and_uses_every_channel_direction() {
        let layout = vec![
            main_spk("FL", -30.0, 0.0, 0),
            main_spk("FR", 30.0, 0.0, 1),
            main_spk("FC", 0.0, 0.0, 2),
            main_spk("BL", -110.0, 0.0, 3),
            main_spk("BR", 110.0, 0.0, 4),
            sub_spk("SUB", 5),
        ];
        let mut src = AudioBuffer::new(AudioSpec::new(48000, ChannelLayout::Surround51));
        src.samples = vec![0.0; 6 * 10];
        src.samples[5 * 6 + 3] = 1.0; // LFE channel impulse
        src.samples[5 * 6 + 4] = 1.0; // back-left impulse
        let out = render_layout(&src, &layout, &RenderOptions::default()).unwrap();
        let f = &out.samples[5 * 6..6 * 6];
        assert!((f[5] - 1.0).abs() < 1e-6, "LFE reaches the sub");
        assert!(
            (f[3] - 1.0).abs() < 1e-6,
            "back left lands on the back-left speaker at its own angle"
        );
        assert!(f[0].abs() < 1e-6 && f[1].abs() < 1e-6 && f[2].abs() < 1e-6 && f[4].abs() < 1e-6);
    }

    #[test]
    fn the_final_limiter_holds_the_ceiling_on_every_channel_and_keeps_length_and_alignment() {
        let ch = 12usize;
        let frames = 48000;
        let mut b = AudioBuffer::new(AudioSpec {
            sample_rate: 48000,
            channels: ch,
            layout: None,
        });
        b.samples = (0..frames * ch)
            .map(|i| ((i / ch) as f32 * 0.05 + (i % ch) as f32).sin() * 1.6)
            .collect(); // well over full scale
        let out = limit_true_peak(&b, -1.0);
        assert_eq!((out.frames(), out.spec.channels), (frames, ch));
        let ceiling = 10f32.powf(-1.0 / 20.0);
        let peak = out.samples.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak <= ceiling + 1e-3, "peak {peak} vs ceiling {ceiling}");
        // quiet audio passes through unchanged and in place
        let mut q = AudioBuffer::new(AudioSpec {
            sample_rate: 48000,
            channels: 2,
            layout: None,
        });
        q.samples = (0..4800 * 2)
            .map(|i| ((i / 2) as f32 * 0.02).sin() * 0.1)
            .collect();
        let o = limit_true_peak(&q, -1.0);
        let worst = q
            .samples
            .iter()
            .zip(&o.samples)
            .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(worst < 1e-4, "quiet audio changed by {worst}");
    }

    #[test]
    fn bad_layouts_and_inputs_give_readable_errors() {
        let src = stereo_impulse(true, 16);
        assert!(render_layout(&src, &[], &RenderOptions::default())
            .unwrap_err()
            .contains("no speakers"));
        assert!(
            render_layout(&src, &[sub_spk("S", 0)], &RenderOptions::default())
                .unwrap_err()
                .contains("main speaker")
        );
        let mut nodelay = main_spk("A", 0.0, 0.0, 0);
        nodelay.delay_ms = -1.0;
        assert!(render_layout(&src, &[nodelay], &RenderOptions::default())
            .unwrap_err()
            .contains("invalid"));
        let mut raw = src.clone();
        raw.spec.layout = None;
        assert!(render_layout(
            &raw,
            &[main_spk("A", 0.0, 0.0, 0)],
            &RenderOptions::default()
        )
        .unwrap_err()
        .contains("channel layout"));
    }

    #[test]
    fn non_finite_input_does_not_poison_the_output() {
        let mut src = stereo_impulse(true, 64);
        src.samples[10] = f32::NAN;
        src.samples[11] = f32::INFINITY;
        let out = render_layout(
            &src,
            &[main_spk("FL", -30.0, 0.0, 0), main_spk("FR", 30.0, 0.0, 1)],
            &RenderOptions::default(),
        )
        .unwrap();
        assert!(out.samples.iter().all(|x| x.is_finite()));
    }
}
