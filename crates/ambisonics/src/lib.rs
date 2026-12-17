//! Higher-order Ambisonics, orders 0 to 3 (up to 16 channels), ACN channel order, SN3D normalisation (AmbiX).
//!
//! Directions are given in the app's convention (azimuth clockwise from the front, elevation up, degrees) and
//! converted internally to the Ambisonic frame (x forward, y left, z up). Provided here: real spherical
//! harmonics, encoding a mono source, rotating a whole scene (yaw, pitch, roll) with exact matrices, and decoding
//! to any speaker array by regularised mode matching with optional max-rE weighting. Binaural output is a decode
//! to virtual speakers followed by the HRTF stage, in `spatial-engine`.

use audio_spatial::vbap::Speaker;
use std::f64::consts::PI;

pub const MAX_ORDER: usize = 3;

/// Number of Ambisonic channels for `order`.
pub const fn channels_for(order: usize) -> usize {
    (order + 1) * (order + 1)
}

/// The order whose channel count is `channels`, if there is one.
pub fn order_for(channels: usize) -> Option<usize> {
    (0..=MAX_ORDER).find(|o| channels_for(*o) == channels)
}

/// Degree n of ACN channel `i`.
pub fn degree_of(acn: usize) -> usize {
    (acn as f64).sqrt().floor() as usize
}

/// Unit vector in the Ambisonic frame for a direction in the app's convention.
pub fn direction(azimuth_deg: f64, elevation_deg: f64) -> [f64; 3] {
    let (az, el) = (azimuth_deg.to_radians(), elevation_deg.to_radians());
    [az.cos() * el.cos(), -az.sin() * el.cos(), el.sin()]
}

/// Real spherical harmonics of a unit vector (x forward, y left, z up), ACN order, SN3D normalisation, for
/// channels `0..channels_for(order)`.
pub fn harmonics(order: usize, d: [f64; 3]) -> Vec<f64> {
    let order = order.min(MAX_ORDER);
    let (x, y, z) = (d[0], d[1], d[2]);
    let s3 = 3f64.sqrt();
    let all = [
        1.0,
        y,
        z,
        x,
        s3 * x * y,
        s3 * y * z,
        0.5 * (3.0 * z * z - 1.0),
        s3 * x * z,
        0.5 * s3 * (x * x - y * y),
        (5.0f64 / 8.0).sqrt() * y * (3.0 * x * x - y * y),
        15f64.sqrt() * x * y * z,
        (3.0f64 / 8.0).sqrt() * y * (5.0 * z * z - 1.0),
        0.5 * z * (5.0 * z * z - 3.0),
        (3.0f64 / 8.0).sqrt() * x * (5.0 * z * z - 1.0),
        0.5 * 15f64.sqrt() * z * (x * x - y * y),
        (5.0f64 / 8.0).sqrt() * x * (x * x - 3.0 * y * y),
    ];
    all[..channels_for(order)].to_vec()
}

/// Encoding gains of a source at (azimuth, elevation) in the app's convention.
pub fn encode_gains(order: usize, azimuth_deg: f64, elevation_deg: f64) -> Vec<f64> {
    harmonics(order, direction(azimuth_deg, elevation_deg))
}

/// Interleaved Ambisonic audio.
#[derive(Clone, Debug, PartialEq)]
pub struct AmbiBuffer {
    pub order: usize,
    pub sample_rate: u32,
    /// `channels_for(order)` interleaved channels in ACN order.
    pub samples: Vec<f32>,
}

impl AmbiBuffer {
    pub fn silent(order: usize, sample_rate: u32, frames: usize) -> Self {
        Self {
            order: order.min(MAX_ORDER),
            sample_rate,
            samples: vec![0.0; frames * channels_for(order.min(MAX_ORDER))],
        }
    }

    pub fn channels(&self) -> usize {
        channels_for(self.order)
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels()
    }

    /// Add a mono source at a direction, scaled by `gain`.
    pub fn add_mono(&mut self, mono: &[f32], azimuth_deg: f64, elevation_deg: f64, gain: f32) {
        let g = encode_gains(self.order, azimuth_deg, elevation_deg);
        let ch = self.channels();
        for (f, s) in mono.iter().enumerate().take(self.frames()) {
            for (c, gc) in g.iter().enumerate() {
                self.samples[f * ch + c] += s * gain * *gc as f32;
            }
        }
    }

    /// Lower the order by dropping channels (or raise it with silent ones).
    pub fn with_order(&self, order: usize) -> AmbiBuffer {
        let order = order.min(MAX_ORDER);
        let (from, to) = (self.channels(), channels_for(order));
        let mut out = AmbiBuffer::silent(order, self.sample_rate, self.frames());
        for f in 0..self.frames() {
            for c in 0..from.min(to) {
                out.samples[f * to + c] = self.samples[f * from + c];
            }
        }
        out
    }
}

/// Encode one mono signal into a new buffer.
pub fn encode_mono(
    mono: &[f32],
    sample_rate: u32,
    order: usize,
    azimuth_deg: f64,
    elevation_deg: f64,
) -> AmbiBuffer {
    let mut b = AmbiBuffer::silent(order, sample_rate, mono.len());
    b.add_mono(mono, azimuth_deg, elevation_deg, 1.0);
    b
}

// ------------------------------------------------------------------------------------------ linear algebra

/// Invert an n x n row-major matrix in place by Gauss-Jordan with partial pivoting. False if singular.
fn invert(m: &mut [f64], n: usize) -> bool {
    let mut inv = vec![0.0; n * n];
    for i in 0..n {
        inv[i * n + i] = 1.0;
    }
    for col in 0..n {
        let piv = (col..n)
            .max_by(|a, b| m[a * n + col].abs().total_cmp(&m[b * n + col].abs()))
            .unwrap_or(col);
        if m[piv * n + col].abs() < 1e-14 {
            return false;
        }
        if piv != col {
            for k in 0..n {
                m.swap(col * n + k, piv * n + k);
                inv.swap(col * n + k, piv * n + k);
            }
        }
        let d = m[col * n + col];
        for k in 0..n {
            m[col * n + k] /= d;
            inv[col * n + k] /= d;
        }
        for r in 0..n {
            if r != col {
                let f = m[r * n + col];
                if f != 0.0 {
                    for k in 0..n {
                        m[r * n + k] -= f * m[col * n + k];
                        inv[r * n + k] -= f * inv[col * n + k];
                    }
                }
            }
        }
    }
    m.copy_from_slice(&inv);
    true
}

/// a (r x k) times b (k x c), row-major.
fn matmul(a: &[f64], b: &[f64], r: usize, k: usize, c: usize) -> Vec<f64> {
    let mut out = vec![0.0; r * c];
    for i in 0..r {
        for j in 0..c {
            out[i * c + j] = (0..k).map(|t| a[i * k + t] * b[t * c + j]).sum();
        }
    }
    out
}

fn transpose(a: &[f64], r: usize, c: usize) -> Vec<f64> {
    let mut t = vec![0.0; r * c];
    for i in 0..r {
        for j in 0..c {
            t[j * r + i] = a[i * c + j];
        }
    }
    t
}

// ------------------------------------------------------------------------------------------ rotation

/// A 3 x 3 rotation in the Ambisonic frame (x forward, y left, z up), row-major.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rotation(pub [f64; 9]);

impl Rotation {
    pub const IDENTITY: Rotation = Rotation([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);

    /// Yaw (about the vertical axis), pitch (about the left axis) and roll (about the forward axis), in degrees,
    /// applied in that order. Positive yaw turns the scene counter-clockwise seen from above.
    pub fn from_euler_deg(yaw: f64, pitch: f64, roll: f64) -> Self {
        let (cy, sy) = (yaw.to_radians().cos(), yaw.to_radians().sin());
        let (cp, sp) = (pitch.to_radians().cos(), pitch.to_radians().sin());
        let (cr, sr) = (roll.to_radians().cos(), roll.to_radians().sin());
        let rz = [cy, -sy, 0.0, sy, cy, 0.0, 0.0, 0.0, 1.0];
        let ry = [cp, 0.0, sp, 0.0, 1.0, 0.0, -sp, 0.0, cp];
        let rx = [1.0, 0.0, 0.0, 0.0, cr, -sr, 0.0, sr, cr];
        Rotation(
            matmul(&matmul(&rz, &ry, 3, 3, 3), &rx, 3, 3, 3)
                .try_into()
                .unwrap_or([0.0; 9]),
        )
    }

    /// Turn the scene clockwise seen from above (the app's azimuth direction) by `deg`.
    pub fn clockwise_deg(deg: f64) -> Self {
        Self::from_euler_deg(-deg, 0.0, 0.0)
    }

    pub fn apply(&self, v: [f64; 3]) -> [f64; 3] {
        let m = &self.0;
        [
            m[0] * v[0] + m[1] * v[1] + m[2] * v[2],
            m[3] * v[0] + m[4] * v[1] + m[5] * v[2],
            m[6] * v[0] + m[7] * v[1] + m[8] * v[2],
        ]
    }
}

/// Well-spread points on the sphere (Fibonacci lattice).
fn sphere_points(n: usize) -> Vec<[f64; 3]> {
    let golden = PI * (3.0 - 5f64.sqrt());
    (0..n)
        .map(|i| {
            let z = 1.0 - 2.0 * (i as f64 + 0.5) / n as f64;
            let r = (1.0 - z * z).sqrt();
            let a = golden * i as f64;
            [r * a.cos(), r * a.sin(), z]
        })
        .collect()
}

/// The matrix `D` (N x N, row-major) with `Y(R d) = D Y(d)` for every direction `d`: multiply a coefficient vector by it
/// to move every source in the scene by `R`. Found by fitting over 128 well-spread directions, exact to rounding.
pub fn rotation_matrix(order: usize, r: &Rotation) -> Vec<f64> {
    let n = channels_for(order.min(MAX_ORDER));
    let pts = sphere_points(128);
    let mut y = vec![0.0; n * pts.len()];
    let mut yr = vec![0.0; n * pts.len()];
    for (k, p) in pts.iter().enumerate() {
        let (a, b) = (harmonics(order, *p), harmonics(order, r.apply(*p)));
        for i in 0..n {
            y[i * pts.len() + k] = a[i];
            yr[i * pts.len() + k] = b[i];
        }
    }
    let yt = transpose(&y, n, pts.len());
    let mut gram = matmul(&y, &yt, n, pts.len(), n);
    invert(&mut gram, n);
    matmul(&matmul(&yr, &yt, n, pts.len(), n), &gram, n, n, n)
}

/// Rotate a whole Ambisonic scene.
pub fn rotate(buf: &AmbiBuffer, r: &Rotation) -> AmbiBuffer {
    let n = buf.channels();
    let d = rotation_matrix(buf.order, r);
    let mut out = AmbiBuffer::silent(buf.order, buf.sample_rate, buf.frames());
    for f in 0..buf.frames() {
        for i in 0..n {
            out.samples[f * n + i] = (0..n)
                .map(|j| d[i * n + j] as f32 * buf.samples[f * n + j])
                .sum();
        }
    }
    out
}

// ------------------------------------------------------------------------------------------ decoding

/// How the orders are weighted before decoding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Weighting {
    /// Unweighted mode matching: sharpest, with the most side lobes.
    Basic,
    /// max-rE: smaller side lobes and a steadier perceived direction, for irregular or sparse arrays.
    MaxRe,
}

/// Legendre polynomial of degree n at x, n up to 3.
fn legendre(n: usize, x: f64) -> f64 {
    match n {
        0 => 1.0,
        1 => x,
        2 => 0.5 * (3.0 * x * x - 1.0),
        _ => 0.5 * (5.0 * x * x * x - 3.0 * x),
    }
}

/// Per-order weights g_n = P_n(cos(137.9 deg / (order + 1.51))) (Daniel), 1 for order 0.
pub fn max_re_weights(order: usize) -> Vec<f64> {
    let theta = (137.9f64 / (order as f64 + 1.51)).to_radians();
    (0..=order.min(MAX_ORDER))
        .map(|n| legendre(n, theta.cos()))
        .collect()
}

/// A decoder from Ambisonics to a speaker array.
#[derive(Clone, Debug)]
pub struct Decoder {
    order: usize,
    speakers: usize,
    /// speakers x channels, row-major, weighting folded in.
    matrix: Vec<f64>,
    dirs: Vec<[f64; 3]>,
}

impl Decoder {
    /// Decoder for speakers at (azimuth, elevation) directions in the app's convention. `None` for no speakers.
    pub fn new(order: usize, speakers: &[(f64, f64)], weighting: Weighting) -> Option<Self> {
        if speakers.is_empty() {
            return None;
        }
        let order = order.min(MAX_ORDER);
        let (n, l) = (channels_for(order), speakers.len());
        let dirs: Vec<[f64; 3]> = speakers.iter().map(|(a, e)| direction(*a, *e)).collect();
        // S: N x L, the harmonics at each speaker. D = S^T (S S^T + lambda I)^-1, then weights.
        let mut s = vec![0.0; n * l];
        for (j, d) in dirs.iter().enumerate() {
            for (i, v) in harmonics(order, *d).into_iter().enumerate() {
                s[i * l + j] = v;
            }
        }
        let st = transpose(&s, n, l);
        let mut gram = matmul(&s, &st, n, l, n);
        let lambda = 1e-3 * (0..n).map(|i| gram[i * n + i]).sum::<f64>() / n as f64;
        for i in 0..n {
            gram[i * n + i] += lambda;
        }
        if !invert(&mut gram, n) {
            return None;
        }
        let mut matrix = matmul(&st, &gram, l, n, n);
        if weighting == Weighting::MaxRe {
            let w = max_re_weights(order);
            for row in 0..l {
                for c in 0..n {
                    matrix[row * n + c] *= w[degree_of(c)];
                }
            }
        }
        Some(Self {
            order,
            speakers: l,
            matrix,
            dirs,
        })
    }

    pub fn from_speakers(order: usize, speakers: &[Speaker], weighting: Weighting) -> Option<Self> {
        let dirs: Vec<(f64, f64)> = speakers
            .iter()
            .map(|s| (s.azimuth_deg, s.elevation_deg))
            .collect();
        Self::new(order, &dirs, weighting)
    }

    pub fn order(&self) -> usize {
        self.order
    }

    pub fn speakers(&self) -> usize {
        self.speakers
    }

    /// Speaker feeds for one frame of Ambisonic coefficients.
    pub fn decode_frame(&self, coeffs: &[f64]) -> Vec<f64> {
        let n = channels_for(self.order);
        (0..self.speakers)
            .map(|r| {
                (0..n.min(coeffs.len()))
                    .map(|c| self.matrix[r * n + c] * coeffs[c])
                    .sum()
            })
            .collect()
    }

    /// Decode a whole buffer to interleaved speaker feeds.
    pub fn decode(&self, buf: &AmbiBuffer) -> Vec<f32> {
        let src = buf.with_order(self.order);
        let n = channels_for(self.order);
        let mut out = vec![0.0f32; src.frames() * self.speakers];
        for f in 0..src.frames() {
            for r in 0..self.speakers {
                out[f * self.speakers + r] = (0..n)
                    .map(|c| self.matrix[r * n + c] as f32 * src.samples[f * n + c])
                    .sum();
            }
        }
        out
    }

    /// How far the perceived direction of a source at (azimuth, elevation) is from the true one, in degrees,
    /// from the energy vector of the speaker feeds. A property of the array and the decoder, not of any signal.
    pub fn localisation_error_deg(&self, azimuth_deg: f64, elevation_deg: f64) -> f64 {
        let g = self.decode_frame(&encode_gains(self.order, azimuth_deg, elevation_deg));
        let e: f64 = g.iter().map(|x| x * x).sum();
        if e <= 1e-18 {
            return 180.0;
        }
        let mut v = [0.0; 3];
        for (gi, d) in g.iter().zip(&self.dirs) {
            for k in 0..3 {
                v[k] += gi * gi * d[k] / e;
            }
        }
        let norm = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if norm < 1e-12 {
            return 180.0;
        }
        let s = direction(azimuth_deg, elevation_deg);
        ((v[0] * s[0] + v[1] * s[1] + v[2] * s[2]) / norm)
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees()
    }

    /// Sum of squared speaker gains for a unit source: how loud it comes out (constant for a good array).
    pub fn power_gain(&self, azimuth_deg: f64, elevation_deg: f64) -> f64 {
        self.decode_frame(&encode_gains(self.order, azimuth_deg, elevation_deg))
            .iter()
            .map(|x| x * x)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg(seed: &mut u64) -> f64 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*seed >> 11) as f64 / (1u64 << 53) as f64
    }

    fn random_dir(seed: &mut u64) -> [f64; 3] {
        let z = 2.0 * lcg(seed) - 1.0;
        let a = 2.0 * PI * lcg(seed);
        let r = (1.0 - z * z).sqrt();
        [r * a.cos(), r * a.sin(), z]
    }

    /// Gauss-Legendre nodes and weights on [-1, 1] by Newton iteration.
    fn gauss_legendre(n: usize) -> Vec<(f64, f64)> {
        (0..n)
            .map(|i| {
                let mut x = (PI * (i as f64 + 0.75) / (n as f64 + 0.5)).cos();
                let mut dp = 1.0;
                for _ in 0..100 {
                    let (mut p0, mut p1) = (1.0, x);
                    for k in 2..=n {
                        let p2 = ((2 * k - 1) as f64 * x * p1 - (k - 1) as f64 * p0) / k as f64;
                        p0 = p1;
                        p1 = p2;
                    }
                    dp = n as f64 * (x * p1 - p0) / (x * x - 1.0);
                    let dx = p1 / dp;
                    x -= dx;
                    if dx.abs() < 1e-15 {
                        break;
                    }
                }
                (x, 2.0 / ((1.0 - x * x) * dp * dp))
            })
            .collect()
    }

    #[test]
    fn first_order_matches_the_ambix_definition_in_the_apps_directions() {
        let near = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-12);
        // W, Y (left), Z (up), X (front)
        assert!(
            near(&encode_gains(1, 0.0, 0.0), &[1.0, 0.0, 0.0, 1.0]),
            "front"
        );
        assert!(
            near(&encode_gains(1, -90.0, 0.0), &[1.0, 1.0, 0.0, 0.0]),
            "the app's -90 degrees is the listener's left"
        );
        assert!(
            near(&encode_gains(1, 90.0, 0.0), &[1.0, -1.0, 0.0, 0.0]),
            "right"
        );
        assert!(
            near(&encode_gains(1, 0.0, 90.0), &[1.0, 0.0, 1.0, 0.0]),
            "up"
        );
        assert!(
            near(&encode_gains(1, 180.0, 0.0), &[1.0, 0.0, 0.0, -1.0]),
            "behind"
        );
        assert_eq!(
            (channels_for(0), channels_for(1), channels_for(3)),
            (1, 4, 16)
        );
        assert_eq!(
            (order_for(9), order_for(10), degree_of(15), degree_of(4)),
            (Some(2), None, 3, 2)
        );
    }

    #[test]
    fn the_harmonics_are_orthogonal_with_sn3d_norms_by_numerical_integration_over_the_sphere() {
        let gl = gauss_legendre(16);
        let n = channels_for(3);
        let mut gram = vec![0.0; n * n];
        for (z, w) in &gl {
            let r = (1.0 - z * z).sqrt();
            for k in 0..32 {
                let a = 2.0 * PI * (k as f64 + 0.5) / 32.0;
                let y = harmonics(3, [r * a.cos(), r * a.sin(), *z]);
                for i in 0..n {
                    for j in 0..n {
                        gram[i * n + j] += w * (2.0 * PI / 32.0) * y[i] * y[j];
                    }
                }
            }
        }
        for i in 0..n {
            for j in 0..n {
                let want = if i == j {
                    4.0 * PI / (2 * degree_of(i) + 1) as f64
                } else {
                    0.0
                };
                assert!(
                    (gram[i * n + j] - want).abs() < 1e-10,
                    "<Y{i},Y{j}> = {} want {want}",
                    gram[i * n + j]
                );
            }
        }
    }

    #[test]
    fn the_addition_theorem_holds_which_proves_every_degree_is_a_true_spherical_harmonic() {
        // For SN3D, the sum over one degree of Y(a) Y(b) is the Legendre polynomial of the angle between a and b.
        let mut seed = 7u64;
        for _ in 0..200 {
            let (a, b) = (random_dir(&mut seed), random_dir(&mut seed));
            let cosg = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let (ya, yb) = (harmonics(3, a), harmonics(3, b));
            for deg in 0..=3usize {
                let sum: f64 = (deg * deg..(deg + 1) * (deg + 1))
                    .map(|i| ya[i] * yb[i])
                    .sum();
                assert!(
                    (sum - legendre(deg, cosg)).abs() < 1e-12,
                    "degree {deg}: {sum} vs {}",
                    legendre(deg, cosg)
                );
            }
        }
    }

    #[test]
    fn a_source_has_unit_energy_per_degree_wherever_it_is() {
        let mut seed = 99u64;
        for _ in 0..50 {
            let d = random_dir(&mut seed);
            let y = harmonics(3, d);
            for deg in 0..=3usize {
                let e: f64 = (deg * deg..(deg + 1) * (deg + 1))
                    .map(|i| y[i] * y[i])
                    .sum();
                assert!((e - 1.0).abs() < 1e-12, "degree {deg}: {e}");
            }
        }
    }

    #[test]
    fn rotation_matrices_are_orthogonal_and_equal_to_re_encoding_the_moved_source() {
        let mut seed = 5u64;
        for order in 1..=3usize {
            let n = channels_for(order);
            for _ in 0..8 {
                let r = Rotation::from_euler_deg(
                    360.0 * lcg(&mut seed) - 180.0,
                    180.0 * lcg(&mut seed) - 90.0,
                    360.0 * lcg(&mut seed) - 180.0,
                );
                let d = rotation_matrix(order, &r);
                let dt = transpose(&d, n, n);
                let id = matmul(&d, &dt, n, n, n);
                for i in 0..n {
                    for j in 0..n {
                        assert!(
                            (id[i * n + j] - if i == j { 1.0 } else { 0.0 }).abs() < 1e-9,
                            "order {order}: D D^T not identity at {i},{j}"
                        );
                    }
                }
                let src = random_dir(&mut seed);
                let a = harmonics(order, src);
                let rotated: Vec<f64> = (0..n)
                    .map(|i| (0..n).map(|j| d[i * n + j] * a[j]).sum())
                    .collect();
                let want = harmonics(order, r.apply(src));
                for (x, y) in rotated.iter().zip(&want) {
                    assert!((x - y).abs() < 1e-9, "order {order}: {x} vs {y}");
                }
            }
        }
    }

    #[test]
    fn a_clockwise_scene_rotation_moves_sources_clockwise_by_exactly_that_angle() {
        let mono: Vec<f32> = (0..64).map(|i| (i as f32 * 0.3).sin()).collect();
        let scene = encode_mono(&mono, 48000, 3, 20.0, 15.0);
        let turned = rotate(&scene, &Rotation::clockwise_deg(75.0));
        let expect = encode_mono(&mono, 48000, 3, 95.0, 15.0);
        let worst = turned
            .samples
            .iter()
            .zip(&expect.samples)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            worst < 1e-5,
            "yaw by 75 degrees differs from re-encoding at 95 degrees by {worst}"
        );
        let back = rotate(&turned, &Rotation::clockwise_deg(-75.0));
        assert!(
            back.samples
                .iter()
                .zip(&scene.samples)
                .all(|(a, b)| (a - b).abs() < 1e-5),
            "rotating back restores the scene"
        );
        // pitch: a source straight ahead lifted by 30 degrees
        let up = rotate(
            &encode_mono(&mono, 48000, 2, 0.0, 0.0),
            &Rotation::from_euler_deg(0.0, -30.0, 0.0),
        );
        let want = encode_mono(&mono, 48000, 2, 0.0, 30.0);
        assert!(up
            .samples
            .iter()
            .zip(&want.samples)
            .all(|(a, b)| (a - b).abs() < 1e-5));
    }

    fn dome(n: usize) -> Vec<(f64, f64)> {
        sphere_points(n)
            .into_iter()
            .map(|p| (-p[1].atan2(p[0]).to_degrees(), p[2].asin().to_degrees()))
            .collect()
    }

    #[test]
    fn decoding_to_a_regular_dome_localises_sources_and_keeps_the_loudness_steady() {
        let order = 3;
        let spk = dome(32);
        let dec = Decoder::new(order, &spk, Weighting::MaxRe).unwrap();
        let mut seed = 11u64;
        let (mut worst, mut lo, mut hi) = (0.0f64, f64::MAX, 0.0f64);
        for _ in 0..200 {
            let d = random_dir(&mut seed);
            let (az, el) = (-d[1].atan2(d[0]).to_degrees(), d[2].asin().to_degrees());
            worst = worst.max(dec.localisation_error_deg(az, el));
            let p = dec.power_gain(az, el);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        assert!(worst < 3.0, "worst localisation error {worst} degrees");
        assert!(
            hi / lo < 1.2,
            "loudness varies by {} dB across the sphere",
            10.0 * (hi / lo).log10()
        );
    }

    #[test]
    fn a_source_at_a_speaker_comes_mostly_from_that_speaker() {
        let spk = dome(24);
        let dec = Decoder::new(3, &spk, Weighting::MaxRe).unwrap();
        for (k, (az, el)) in spk.iter().enumerate() {
            let g = dec.decode_frame(&encode_gains(3, *az, *el));
            let best = (0..g.len())
                .max_by(|a, b| g[*a].abs().total_cmp(&g[*b].abs()))
                .unwrap();
            assert_eq!(best, k, "a source at speaker {k} peaks at speaker {best}");
        }
    }

    #[test]
    fn a_stereo_pair_and_a_horizontal_ring_decode_sensibly() {
        // a ring of 8: horizontal localisation is good at order 3, and a front source is loudest in the front
        let ring: Vec<(f64, f64)> = (0..8).map(|i| (i as f64 * 45.0 - 180.0, 0.0)).collect();
        let dec = Decoder::new(3, &ring, Weighting::MaxRe).unwrap();
        for az in [-170.0, -100.0, -45.0, 0.0, 30.0, 90.0, 135.0] {
            assert!(
                dec.localisation_error_deg(az, 0.0) < 8.0,
                "{az}: {}",
                dec.localisation_error_deg(az, 0.0)
            );
        }
        let g = dec.decode_frame(&encode_gains(3, 0.0, 0.0));
        let front = ring.iter().position(|s| s.0 == 0.0).unwrap();
        assert!((0..8).all(|i| g[i].abs() <= g[front].abs() + 1e-12));
        // two speakers cannot reproduce a height; decoding stays finite and the stereo decode is left/right symmetric
        let st = Decoder::new(1, &[(-30.0, 0.0), (30.0, 0.0)], Weighting::Basic).unwrap();
        let l = st.decode_frame(&encode_gains(1, -30.0, 0.0));
        let r = st.decode_frame(&encode_gains(1, 30.0, 0.0));
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        assert!(
            (l[0] - r[1]).abs() < 1e-9 && (l[1] - r[0]).abs() < 1e-9,
            "symmetric"
        );
        assert!(l[0] > l[1], "a source at the left speaker favours it");
        assert!(Decoder::new(1, &[], Weighting::Basic).is_none());
    }

    #[test]
    fn buffers_encode_mix_change_order_and_decode_end_to_end() {
        let tone: Vec<f32> = (0..480).map(|i| (i as f32 * 0.2).sin()).collect();
        let mut scene = AmbiBuffer::silent(2, 48000, 480);
        scene.add_mono(&tone, -90.0, 0.0, 0.5);
        scene.add_mono(&tone, 90.0, 0.0, 0.5);
        // a left and a right copy of the same signal: the left-right harmonic cancels, front and height are zero
        let ch = scene.channels();
        assert!(scene
            .samples
            .chunks_exact(ch)
            .all(|f| f[1].abs() < 1e-6 && f[2].abs() < 1e-6 && f[3].abs() < 1e-6));
        let w0: f32 = scene.samples.chunks_exact(ch).map(|f| f[0]).sum();
        assert!(w0.abs() > 1.0, "the omni channel carries the sum");
        let fo = scene.with_order(1);
        assert_eq!((fo.channels(), fo.frames()), (4, 480));
        assert_eq!(scene.with_order(3).channels(), 16);
        let quad = Decoder::new(
            2,
            &[(-45.0, 0.0), (45.0, 0.0), (-135.0, 0.0), (135.0, 0.0)],
            Weighting::MaxRe,
        )
        .unwrap();
        let out = quad.decode(&scene);
        assert_eq!(out.len(), 480 * 4);
        assert!(out.iter().all(|x| x.is_finite()));
        let w = max_re_weights(3);
        assert!(
            w[0] == 1.0 && w.windows(2).all(|p| p[1] < p[0]) && w[3] > 0.0,
            "{w:?}"
        );
    }
}
