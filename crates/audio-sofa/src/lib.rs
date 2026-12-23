//! SOFA (AES69) inspection and validation, a standalone milestone (master blueprint 6 "SOFA/HRTF",
//! backlog item 9). Reads the file, recognises the convention, reports metadata and measurement
//! geometry in the canonical spatial model, and rejects what it cannot use with a reason.
//!
//! Scope: `SimpleFreeFieldHRIR` (one emitter, two receivers, measurements on a sphere around the
//! listener). Other conventions are recognised and reported as unsupported. Nothing here renders
//! audio: HRIR extraction and interpolation are the next step.

use audio_spatial::model::{Spherical, Vec3};
use hdf5_reader::{Dataset, Hdf5File};
use std::fmt;
use std::path::Path;

/// Longest gap between measurements above which a warning is raised.
const SPARSE_GAP_DEG: f64 = 30.0;

/// Largest SOFA file read. Published measured sets are a few MB to a few tens of MB.
pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// Bounds on the declared shape of `Data.IR`, checked before any of it is read. An HDF5 file can declare a dataset far larger
/// than the bytes it holds (unallocated chunks read back as the fill value), so the shape, not the file size, decides how much
/// memory reading it takes. The largest published sets are around 12 000 directions and 2048 samples.
const MAX_MEASUREMENTS: usize = 100_000;
const MAX_IR_SAMPLES: usize = 65_536;
const MAX_IR_VALUES: usize = 1 << 26;

#[derive(Clone, Debug, PartialEq)]
pub enum SofaError {
    /// Not an HDF5/netCDF-4 file, or damaged.
    NotReadable(String),
    /// A required attribute or variable is missing.
    Missing(&'static str),
    /// Present but malformed (wrong shape, type, units, non-finite values).
    Invalid(String),
    /// A valid SOFA file whose convention this build does not use.
    Unsupported(String),
}

impl fmt::Display for SofaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotReadable(e) => write!(f, "not a readable SOFA (HDF5) file: {e}"),
            Self::Missing(what) => write!(f, "required SOFA item missing: {what}"),
            Self::Invalid(e) => write!(f, "invalid SOFA data: {e}"),
            Self::Unsupported(e) => write!(f, "unsupported SOFA file: {e}"),
        }
    }
}

impl std::error::Error for SofaError {}

/// Provenance and licence metadata (blueprint: "provenance and licence metadata").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SofaMetadata {
    pub title: String,
    pub database_name: String,
    pub listener_short_name: String,
    pub organization: String,
    pub author_contact: String,
    pub license: String,
    pub date_created: String,
    pub references: String,
    pub comment: String,
}

/// Result of inspecting a SOFA file.
#[derive(Clone, Debug, PartialEq)]
pub struct SofaInfo {
    pub conventions: String,
    pub convention_version: String,
    pub sofa_version: String,
    pub data_type: String,
    pub metadata: SofaMetadata,
    pub sample_rate_hz: f64,
    /// Number of measured directions (M), receivers (R, always 2) and samples per response (N).
    pub measurements: usize,
    pub receivers: usize,
    pub samples: usize,
    /// Measurement positions in the canonical frame (azimuth clockwise, elevation up, metres).
    pub positions: Vec<Spherical>,
    pub radius_min_m: f64,
    pub radius_max_m: f64,
    pub elevation_min_deg: f64,
    pub elevation_max_deg: f64,
    /// Largest distance from any direction on the sphere to its nearest measurement, in degrees,
    /// estimated on a coarse grid. Large values mean holes the renderer would have to bridge.
    pub max_gap_deg: f64,
    /// Non-fatal findings the user should see.
    pub warnings: Vec<String>,
}

impl SofaInfo {
    pub fn response_duration_ms(&self) -> f64 {
        self.samples as f64 / self.sample_rate_hz * 1000.0
    }
}

pub fn inspect_file(path: impl AsRef<Path>) -> Result<SofaInfo, SofaError> {
    inspect_bytes(&read_file(path)?)
}

pub fn inspect_bytes(bytes: &[u8]) -> Result<SofaInfo, SofaError> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(too_large());
    }
    // The HDF5 reader is handed whatever file the user picked; a panic in it on hostile input is a refusal, not a crash.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let file =
            Hdf5File::from_bytes(bytes).map_err(|e| SofaError::NotReadable(e.to_string()))?;
        inspect(&file)
    }))
    .unwrap_or_else(|_| {
        Err(SofaError::NotReadable(
            "the file's structure is damaged".into(),
        ))
    })
}

/// Read a SOFA file into memory: regular files only, and no larger than [`MAX_FILE_BYTES`].
pub fn read_file(path: impl AsRef<Path>) -> Result<Vec<u8>, SofaError> {
    use std::io::Read;
    let path = path.as_ref();
    let not_readable = |e: std::io::Error| SofaError::NotReadable(e.to_string());
    let meta = std::fs::metadata(path).map_err(not_readable)?;
    if !meta.is_file() {
        return Err(SofaError::NotReadable("not a regular file".into()));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(too_large());
    }
    // bounded by the read itself as well, in case the file grows between the check and the read
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(path)
        .map_err(not_readable)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(not_readable)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(too_large());
    }
    Ok(bytes)
}

fn too_large() -> SofaError {
    SofaError::NotReadable(format!(
        "the file is larger than {} MB, which no HRTF set needs",
        MAX_FILE_BYTES / (1024 * 1024)
    ))
}

/// The declared `Data.IR` shape is within what this build will read into memory.
fn ir_shape_ok(m: usize, r: usize, n: usize) -> bool {
    m <= MAX_MEASUREMENTS
        && n <= MAX_IR_SAMPLES
        && m.checked_mul(r)
            .and_then(|v| v.checked_mul(n))
            .is_some_and(|v| v <= MAX_IR_VALUES)
}

fn root_string(file: &Hdf5File, name: &str) -> Option<String> {
    let attr = file.root_group().ok()?.attribute(name).ok()?;
    attr.read_string()
        .ok()
        .map(|s| s.trim_end_matches('\0').trim().to_string())
}

fn dataset(file: &Hdf5File, name: &'static str) -> Result<Dataset, SofaError> {
    file.dataset(&format!("/{name}"))
        .map_err(|_| SofaError::Missing(name))
}

fn attr_string(ds: &Dataset, name: &str) -> Option<String> {
    ds.attribute(name)
        .ok()?
        .read_string()
        .ok()
        .map(|s| s.trim_end_matches('\0').trim().to_string())
}

fn read_f64(ds: &Dataset, what: &str) -> Result<Vec<f64>, SofaError> {
    let v: Vec<f64> = match ds.read_array::<f64>() {
        Ok(a) => a.iter().copied().collect(),
        Err(_) => ds
            .read_array::<f32>()
            .map_err(|e| SofaError::Invalid(format!("{what} is not a floating-point array: {e}")))?
            .iter()
            .map(|&x| x as f64)
            .collect(),
    };
    if v.iter().any(|x| !x.is_finite()) {
        return Err(SofaError::Invalid(format!(
            "{what} contains NaN or infinite values"
        )));
    }
    Ok(v)
}

fn inspect(file: &Hdf5File) -> Result<SofaInfo, SofaError> {
    let conventions =
        root_string(file, "Conventions").ok_or(SofaError::Missing("Conventions attribute"))?;
    if conventions != "SOFA" {
        return Err(SofaError::Invalid(format!(
            "Conventions is '{conventions}', expected 'SOFA'"
        )));
    }
    let sofa_conv = root_string(file, "SOFAConventions")
        .ok_or(SofaError::Missing("SOFAConventions attribute"))?;
    let data_type = root_string(file, "DataType").unwrap_or_default();
    if sofa_conv != "SimpleFreeFieldHRIR" {
        return Err(SofaError::Unsupported(format!(
            "convention '{sofa_conv}' (DataType '{data_type}'); only SimpleFreeFieldHRIR is supported"
        )));
    }
    if data_type != "FIR" {
        return Err(SofaError::Invalid(format!(
            "SimpleFreeFieldHRIR requires DataType 'FIR', found '{data_type}'"
        )));
    }

    // Data.IR: [M measurements, R receivers, N samples].
    let ir = dataset(file, "Data.IR")?;
    let shape = ir.shape().to_vec();
    if shape.len() != 3 {
        return Err(SofaError::Invalid(format!(
            "Data.IR must have 3 dimensions (M,R,N), found {shape:?}"
        )));
    }
    let dim = |d: u64| usize::try_from(d).unwrap_or(usize::MAX);
    let (m, r, n) = (dim(shape[0]), dim(shape[1]), dim(shape[2]));
    if !ir_shape_ok(m, r, n) {
        return Err(SofaError::Invalid(format!(
            "Data.IR is declared as {shape:?}, larger than any HRTF set"
        )));
    }
    if r != 2 {
        return Err(SofaError::Invalid(format!(
            "Data.IR has {r} receivers; a binaural HRIR needs 2"
        )));
    }
    if m == 0 || n == 0 {
        return Err(SofaError::Invalid("Data.IR is empty".into()));
    }

    let sr = read_f64(&dataset(file, "Data.SamplingRate")?, "Data.SamplingRate")?;
    let sample_rate_hz = *sr
        .first()
        .ok_or(SofaError::Invalid("Data.SamplingRate is empty".into()))?;
    if !(8_000.0..=384_000.0).contains(&sample_rate_hz) {
        return Err(SofaError::Invalid(format!(
            "Data.SamplingRate {sample_rate_hz} Hz is outside 8 kHz to 384 kHz"
        )));
    }

    let sp = dataset(file, "SourcePosition")?;
    let sp_shape = sp.shape().to_vec();
    if sp_shape != [m as u64, 3] {
        return Err(SofaError::Invalid(format!(
            "SourcePosition must be [M={m}, 3] for a single emitter, found {sp_shape:?}"
        )));
    }
    let raw = read_f64(&sp, "SourcePosition")?;
    let ptype =
        attr_string(&sp, "Type").ok_or(SofaError::Missing("SourcePosition Type attribute"))?;
    let units = attr_string(&sp, "Units").unwrap_or_default();
    let positions = convert_positions(&raw, &ptype, &units)?;

    // The IR itself must be finite; reading it all is the honest check and is a few MB at most.
    let ir_values = read_f64(&ir, "Data.IR")?;
    if ir_values.iter().all(|&x| x == 0.0) {
        return Err(SofaError::Invalid("Data.IR is all zeros".into()));
    }

    let (rmin, rmax) = positions.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
        (lo.min(p.distance_m), hi.max(p.distance_m))
    });
    let (emin, emax) = positions.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
        (lo.min(p.elevation_deg), hi.max(p.elevation_deg))
    });
    let max_gap_deg = coverage_gap_deg(&positions);

    let mut warnings = Vec::new();
    if rmax - rmin > 0.05 * rmax.max(1e-9) {
        warnings.push(format!(
            "measurement distance varies from {rmin:.2} m to {rmax:.2} m; the set is not at a single radius"
        ));
    }
    if max_gap_deg > SPARSE_GAP_DEG {
        warnings.push(format!(
            "measurements leave a hole of about {max_gap_deg:.0} degrees (elevation {emin:.0} to {emax:.0}); \
             directions in it would be interpolated from distant neighbours"
        ));
    }
    if m < 100 {
        warnings.push(format!(
            "only {m} measurements; directional resolution is coarse"
        ));
    }
    if let Some(sr_dataset_len) = Some(sr.len()).filter(|&l| l != 1) {
        warnings.push(format!(
            "Data.SamplingRate has {sr_dataset_len} values; the first is used"
        ));
    }

    let md = SofaMetadata {
        title: root_string(file, "Title").unwrap_or_default(),
        database_name: root_string(file, "DatabaseName").unwrap_or_default(),
        listener_short_name: root_string(file, "ListenerShortName").unwrap_or_default(),
        organization: root_string(file, "Organization").unwrap_or_default(),
        author_contact: root_string(file, "AuthorContact").unwrap_or_default(),
        license: root_string(file, "License").unwrap_or_default(),
        date_created: root_string(file, "DateCreated").unwrap_or_default(),
        references: root_string(file, "References").unwrap_or_default(),
        comment: root_string(file, "Comment").unwrap_or_default(),
    };
    if md.license.is_empty() {
        warnings
            .push("the file states no licence; check its terms before redistributing it".into());
    }

    Ok(SofaInfo {
        conventions: sofa_conv,
        convention_version: root_string(file, "SOFAConventionsVersion").unwrap_or_default(),
        sofa_version: root_string(file, "Version").unwrap_or_default(),
        data_type,
        metadata: md,
        sample_rate_hz,
        measurements: m,
        receivers: r,
        samples: n,
        positions,
        radius_min_m: rmin,
        radius_max_m: rmax,
        elevation_min_deg: emin,
        elevation_max_deg: emax,
        max_gap_deg,
        warnings,
    })
}

/// SOFA positions to the canonical frame. SOFA cartesian is x forward, y left, z up;
/// SOFA spherical is azimuth counter-clockwise from the front, elevation, radius.
fn convert_positions(raw: &[f64], ptype: &str, units: &str) -> Result<Vec<Spherical>, SofaError> {
    match ptype.to_ascii_lowercase().as_str() {
        "spherical" => {
            // Units are "degree, degree, metre" in the standard.
            if !units.to_ascii_lowercase().contains("degree") {
                return Err(SofaError::Invalid(format!(
                    "spherical SourcePosition units '{units}' are not degrees"
                )));
            }
            Ok(raw
                .as_chunks::<3>()
                .0
                .iter()
                .map(|c| Spherical::from_sofa_spherical([c[0], c[1], c[2]]))
                .collect())
        }
        "cartesian" => Ok(raw
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| {
                Spherical::from_cartesian(Vec3 {
                    x: -c[1],
                    y: c[2],
                    z: -c[0],
                })
            })
            .collect()),
        other => Err(SofaError::Invalid(format!(
            "SourcePosition Type '{other}' is neither spherical nor cartesian"
        ))),
    }
}

/// Worst-case angular distance from a point on the sphere to the nearest measurement, sampled on
/// a 10 degree grid. Cheap enough for a few thousand measurements.
fn coverage_gap_deg(positions: &[Spherical]) -> f64 {
    let dirs: Vec<[f64; 3]> = positions
        .iter()
        .map(|p| {
            let v = Spherical::new(p.azimuth_deg, p.elevation_deg, 1.0).to_cartesian();
            [v.x, v.y, v.z]
        })
        .collect();
    let mut worst = 0.0_f64;
    let mut el: f64 = -90.0;
    while el <= 90.0 {
        let step = if el.abs() >= 90.0 { 360.0 } else { 10.0 };
        let mut az: f64 = -180.0;
        while az < 180.0 {
            let q = Spherical::new(az, el, 1.0).to_cartesian();
            let best = dirs
                .iter()
                .map(|d| d[0] * q.x + d[1] * q.y + d[2] * q.z)
                .fold(-1.0_f64, f64::max);
            worst = worst.max(best.clamp(-1.0, 1.0).acos().to_degrees());
            az += step;
        }
        el += 10.0;
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;
    use hdf5_writer::{AttributeBuilder, DatasetBuilder, Hdf5Builder, Hdf5Writer, WriteOptions};
    use std::io::Cursor;

    struct Spec {
        convention: &'static str,
        data_type: &'static str,
        ptype: &'static str,
        units: &'static str,
        positions: Vec<[f64; 3]>,
        sample_rate: f64,
        receivers: u64,
        ir_fill: f64,
        license: Option<&'static str>,
    }

    impl Default for Spec {
        fn default() -> Self {
            // A dense, evenly spread set: every 15 degrees azimuth at elevations -60..90 in 15 steps.
            let mut pos = Vec::new();
            for el in [
                -75.0f64, -60.0, -45.0, -30.0, -15.0, 0.0, 15.0, 30.0, 45.0, 60.0, 75.0,
            ] {
                let n = ((360.0_f64 * el.to_radians().cos()) / 15.0).ceil().max(1.0) as usize;
                for i in 0..n {
                    pos.push([360.0 * i as f64 / n as f64, el, 1.4]);
                }
            }
            pos.push([0.0, 90.0, 1.4]);
            pos.push([0.0, -90.0, 1.4]);
            Self {
                convention: "SimpleFreeFieldHRIR",
                data_type: "FIR",
                ptype: "spherical",
                units: "degree, degree, metre",
                positions: pos,
                sample_rate: 48_000.0,
                receivers: 2,
                ir_fill: 0.1,
                license: Some("CC BY 4.0"),
            }
        }
    }

    fn build(s: &Spec) -> Vec<u8> {
        let m = s.positions.len() as u64;
        let n = 128u64;
        let flat: Vec<f64> = s.positions.iter().flatten().copied().collect();
        let ir = vec![s.ir_fill; (m * s.receivers * n) as usize];
        let mut b = Hdf5Builder::new()
            .attribute(AttributeBuilder::fixed_string("Conventions", "SOFA"))
            .attribute(AttributeBuilder::fixed_string(
                "SOFAConventions",
                s.convention,
            ))
            .attribute(AttributeBuilder::fixed_string(
                "SOFAConventionsVersion",
                "2.0",
            ))
            .attribute(AttributeBuilder::fixed_string("Version", "2.1"))
            .attribute(AttributeBuilder::fixed_string("DataType", s.data_type))
            .attribute(AttributeBuilder::fixed_string("Title", "Test head"))
            .attribute(AttributeBuilder::fixed_string(
                "Organization",
                "Deadserpent Studios test",
            ))
            .dataset(DatasetBuilder::typed_data("Data.IR", vec![m, s.receivers, n], &ir).unwrap())
            .dataset(
                DatasetBuilder::typed_data("Data.SamplingRate", vec![1], &[s.sample_rate]).unwrap(),
            )
            .dataset(
                DatasetBuilder::typed_data("SourcePosition", vec![m, 3], &flat)
                    .unwrap()
                    .attribute(AttributeBuilder::fixed_string("Type", s.ptype))
                    .attribute(AttributeBuilder::fixed_string("Units", s.units)),
            );
        if let Some(l) = s.license {
            b = b.attribute(AttributeBuilder::fixed_string("License", l));
        }
        let plan = b.into_plan().unwrap();
        Hdf5Writer::new(Cursor::new(Vec::new()), WriteOptions::default())
            .finish(plan)
            .unwrap()
            .into_inner()
    }

    #[test]
    fn inspects_a_valid_free_field_hrir() {
        let info = inspect_bytes(&build(&Spec::default())).unwrap();
        assert_eq!(info.conventions, "SimpleFreeFieldHRIR");
        assert_eq!(info.receivers, 2);
        assert_eq!(info.samples, 128);
        assert_eq!(info.sample_rate_hz, 48_000.0);
        assert_eq!(info.measurements, info.positions.len());
        assert_eq!(info.metadata.title, "Test head");
        assert_eq!(info.metadata.license, "CC BY 4.0");
        assert!((info.radius_min_m - 1.4).abs() < 1e-9 && (info.radius_max_m - 1.4).abs() < 1e-9);
        assert!(info.elevation_min_deg <= -89.0 && info.elevation_max_deg >= 89.0);
        assert!(info.max_gap_deg < 15.0, "gap {}", info.max_gap_deg);
        assert!(info.warnings.is_empty(), "{:?}", info.warnings);
        assert!((info.response_duration_ms() - 128.0 / 48.0).abs() < 1e-9);
    }

    #[test]
    fn sofa_azimuth_is_converted_to_the_canonical_frame() {
        // SOFA azimuth 90 is to the listener's LEFT; canonical azimuth is clockwise, so -90.
        let s = Spec {
            positions: vec![[90.0, 0.0, 1.0]],
            ..Spec::default()
        };
        let info = inspect_bytes(&build(&s)).unwrap();
        assert!((info.positions[0].azimuth_deg + 90.0).abs() < 1e-9);
    }

    #[test]
    fn cartesian_positions_use_sofa_axes() {
        // SOFA cartesian: x forward, y left, z up. (0, 1, 0) is hard left.
        let s = Spec {
            ptype: "cartesian",
            units: "metre",
            positions: vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            ..Spec::default()
        };
        let info = inspect_bytes(&build(&s)).unwrap();
        assert!(info.positions[0].azimuth_deg.abs() < 1e-9);
        assert!((info.positions[1].azimuth_deg + 90.0).abs() < 1e-9);
        assert!((info.positions[2].elevation_deg - 90.0).abs() < 1e-9);
    }

    #[test]
    fn sparse_coverage_and_missing_licence_warn() {
        let s = Spec {
            positions: vec![[0.0, 0.0, 1.0], [180.0, 0.0, 1.0]],
            license: None,
            ..Spec::default()
        };
        let info = inspect_bytes(&build(&s)).unwrap();
        assert!(info.max_gap_deg > 60.0);
        let all = info.warnings.join(" | ");
        assert!(all.contains("hole"), "{all}");
        assert!(all.contains("coarse"), "{all}");
        assert!(all.contains("no licence"), "{all}");
    }

    #[test]
    fn varying_radius_warns() {
        let mut s = Spec::default();
        s.positions[0][2] = 3.0;
        let info = inspect_bytes(&build(&s)).unwrap();
        assert!(info.warnings.iter().any(|w| w.contains("single radius")));
    }

    #[test]
    fn other_conventions_are_unsupported_with_a_reason() {
        let e = inspect_bytes(&build(&Spec {
            convention: "GeneralTF",
            data_type: "TF",
            ..Spec::default()
        }))
        .unwrap_err();
        match e {
            SofaError::Unsupported(m) => assert!(
                m.contains("GeneralTF") && m.contains("SimpleFreeFieldHRIR"),
                "{m}"
            ),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn malformed_files_are_rejected_with_diagnostics() {
        let e = inspect_bytes(&build(&Spec {
            receivers: 4,
            ..Spec::default()
        }))
        .unwrap_err();
        assert!(
            matches!(&e, SofaError::Invalid(m) if m.contains("2")),
            "{e}"
        );
        let e = inspect_bytes(&build(&Spec {
            sample_rate: 5.0,
            ..Spec::default()
        }))
        .unwrap_err();
        assert!(
            matches!(&e, SofaError::Invalid(m) if m.contains("Data.SamplingRate")),
            "{e}"
        );
        let e = inspect_bytes(&build(&Spec {
            ir_fill: 0.0,
            ..Spec::default()
        }))
        .unwrap_err();
        assert!(
            matches!(&e, SofaError::Invalid(m) if m.contains("zeros")),
            "{e}"
        );
        let e = inspect_bytes(&build(&Spec {
            ptype: "polar",
            ..Spec::default()
        }))
        .unwrap_err();
        assert!(
            matches!(&e, SofaError::Invalid(m) if m.contains("polar")),
            "{e}"
        );
        let e = inspect_bytes(&build(&Spec {
            ir_fill: f64::NAN,
            ..Spec::default()
        }))
        .unwrap_err();
        assert!(
            matches!(&e, SofaError::Invalid(m) if m.contains("NaN")),
            "{e}"
        );
        let e = inspect_bytes(&build(&Spec {
            data_type: "TF",
            ..Spec::default()
        }))
        .unwrap_err();
        assert!(
            matches!(&e, SofaError::Invalid(m) if m.contains("FIR")),
            "{e}"
        );
    }

    #[test]
    fn garbage_and_empty_input_do_not_panic() {
        assert!(matches!(
            inspect_bytes(b"not hdf5 at all"),
            Err(SofaError::NotReadable(_))
        ));
        assert!(matches!(inspect_bytes(&[]), Err(SofaError::NotReadable(_))));
        let mut truncated = build(&Spec::default());
        truncated.truncate(truncated.len() / 2);
        assert!(inspect_bytes(&truncated).is_err());
    }

    #[test]
    fn missing_file_is_reported() {
        assert!(matches!(
            inspect_file("Z:/definitely/not/here.sofa"),
            Err(SofaError::NotReadable(_))
        ));
    }

    #[test]
    fn a_declared_shape_too_large_to_read_is_refused_before_reading() {
        assert!(
            ir_shape_ok(11_950, 2, 2048),
            "the largest published sets fit"
        );
        assert!(ir_shape_ok(710, 2, 512));
        assert!(!ir_shape_ok(MAX_MEASUREMENTS + 1, 2, 1));
        assert!(!ir_shape_ok(1, 2, MAX_IR_SAMPLES + 1));
        assert!(!ir_shape_ok(50_000, 2, 50_000), "the product is bounded");
        assert!(
            !ir_shape_ok(usize::MAX, usize::MAX, 2),
            "overflow is a refusal, not a wrap"
        );
    }

    #[test]
    fn an_oversized_file_is_refused_without_reading_it() {
        let dir = std::env::temp_dir().join(format!("vyom-sofa-big-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("huge.sofa");
        // sparse: sets the length without writing the bytes
        std::fs::File::create(&p)
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        let e = inspect_file(&p).unwrap_err();
        assert!(
            matches!(&e, SofaError::NotReadable(m) if m.contains("larger")),
            "{e}"
        );
        assert!(read_file(&p).is_err());
        assert!(read_file(&dir).is_err(), "a folder is not a SOFA file");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_on_disk_reads_back_the_same_as_its_bytes() {
        let dir = std::env::temp_dir().join(format!("vyom-sofa-ok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("ok.sofa");
        let bytes = build(&Spec::default());
        std::fs::write(&p, &bytes).unwrap();
        assert_eq!(read_file(&p).unwrap(), bytes);
        assert_eq!(inspect_file(&p).unwrap(), inspect_bytes(&bytes).unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }
}
