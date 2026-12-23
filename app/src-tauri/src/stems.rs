//! Stem export: the rendered output split into one mono WAV per output channel, plus a manifest.
//!
//! This is the hand-off to a DAW or middleware project (Reaper, Nuendo, Wwise, FMOD): every stem is the
//! same length and starts at sample 0, so dropping them on a timeline at the same position keeps them
//! aligned. The stems are exactly the channels of the multichannel render; summing them back is the
//! multichannel file.

use audio_export::{write_wav_custom, WavFormat};
use audio_types::{AudioBuffer, AudioSpec, ChannelLayout};
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const MANIFEST_FORMAT: &str = "vyomdhvani-stems";
pub const MANIFEST_VERSION: u32 = 1;
pub const MANIFEST_NAME: &str = "stems.json";

/// What is known about one output channel, for the file name and the manifest.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelInfo {
    pub name: String,
    pub azimuth_deg: Option<f64>,
    pub elevation_deg: Option<f64>,
    pub distance_m: Option<f64>,
    pub role: Option<String>,
}

impl ChannelInfo {
    fn bare(name: String) -> Self {
        Self {
            name,
            azimuth_deg: None,
            elevation_deg: None,
            distance_m: None,
            role: None,
        }
    }
}

/// Channel names of a standard layout, in file order.
pub fn standard_channels(layout: ChannelLayout) -> Vec<ChannelInfo> {
    let names: &[&str] = match layout {
        ChannelLayout::Mono => &["M"],
        ChannelLayout::Stereo => &["L", "R"],
        ChannelLayout::Surround51 => &["FL", "FR", "FC", "LFE", "BL", "BR"],
        ChannelLayout::Surround51Side => &["FL", "FR", "FC", "LFE", "SL", "SR"],
        ChannelLayout::Surround71 => &["FL", "FR", "FC", "LFE", "BL", "BR", "SL", "SR"],
        ChannelLayout::Surround71Wide => &["FL", "FR", "FC", "LFE", "BL", "BR", "FLC", "FRC"],
        ChannelLayout::Surround714 => &[
            "FL", "FR", "FC", "LFE", "BL", "BR", "SL", "SR", "TFL", "TFR", "TBL", "TBR",
        ],
    };
    names
        .iter()
        .map(|n| ChannelInfo::bare((*n).to_string()))
        .collect()
}

/// Channel info of a custom array: one entry per output channel, `0..channels`.
pub fn array_channels(
    speakers: &[audio_spatial::vbap::Speaker],
    channels: usize,
) -> Vec<ChannelInfo> {
    (0..channels)
        .map(|k| match speakers.iter().find(|s| s.output == k) {
            Some(s) => ChannelInfo {
                name: file_safe(&s.name, &format!("ch{}", k + 1)),
                azimuth_deg: Some(s.azimuth_deg),
                elevation_deg: Some(s.elevation_deg),
                distance_m: Some(s.distance_m),
                role: Some(format!("{:?}", s.role).to_lowercase()),
            },
            None => ChannelInfo::bare(format!("ch{}", k + 1)),
        })
        .collect()
}

/// Reduce a name to characters that are safe in a Windows file name.
pub fn file_safe(name: &str, fallback: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | ' ' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned
        .trim()
        .trim_matches('.')
        .chars()
        .take(60)
        .collect::<String>();
    let stem = trimmed.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if trimmed.is_empty() || reserved {
        fallback.to_string()
    } else {
        trimmed
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StemFile {
    pub index: usize,
    pub file: String,
    #[serde(flatten)]
    pub channel: ChannelInfo,
    pub peak_dbfs: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StemSet {
    pub directory: String,
    pub manifest: String,
    pub sample_rate: u32,
    pub frames: usize,
    pub bits: u16,
    pub stems: Vec<StemFile>,
}

fn peak_dbfs(samples: &[f32]) -> f64 {
    let p = samples.iter().fold(0.0f32, |m, x| m.max(x.abs())) as f64;
    if p <= 0.0 {
        -120.0
    } else {
        (20.0 * p.log10()).max(-120.0)
    }
}

/// Write one mono WAV per channel of `rendered` into `dir`, then the manifest. Files are named
/// `<base>_<NN>_<channel>.wav`. Nothing existing is replaced unless `overwrite` is set, and that is
/// checked for every file before the first one is written.
#[allow(clippy::too_many_arguments)]
pub fn write_stems(
    dir: &Path,
    base: &str,
    rendered: &AudioBuffer,
    channels: &[ChannelInfo],
    fmt: WavFormat,
    overwrite: bool,
    source: &str,
    processing: serde_json::Value,
) -> Result<StemSet, String> {
    let n = rendered.spec.channels;
    if n == 0 || !rendered.samples.len().is_multiple_of(n) {
        return Err("the rendered audio has an invalid channel layout".into());
    }
    if channels.len() != n {
        return Err("channel names do not match the rendered channel count".into());
    }
    let base = file_safe(base, "stems");
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create the stems folder: {e}"))?;

    let plan: Vec<(PathBuf, String)> = (0..n)
        .map(|k| {
            let file = format!("{base}_{:02}_{}.wav", k + 1, channels[k].name);
            (dir.join(&file), file)
        })
        .collect();
    let manifest_path = dir.join(MANIFEST_NAME);
    if !overwrite {
        for (p, _) in &plan {
            if p.exists() {
                return Err(format!("{} already exists", p.display()));
            }
        }
        if manifest_path.exists() {
            return Err(format!("{} already exists", manifest_path.display()));
        }
    }

    let frames = rendered.samples.len() / n;
    let spec = AudioSpec {
        sample_rate: rendered.spec.sample_rate,
        channels: 1,
        layout: None,
    };
    let mut stems = Vec::with_capacity(n);
    let mut bits = 0u16;
    for (k, (path, file)) in plan.iter().enumerate() {
        let mono: Vec<f32> = rendered
            .samples
            .iter()
            .skip(k)
            .step_by(n)
            .copied()
            .collect();
        let peak = peak_dbfs(&mono);
        let info = write_wav_custom(
            path,
            &AudioBuffer {
                spec,
                samples: mono,
            },
            fmt,
            0,
            overwrite,
        )
        .map_err(|e| format!("{file}: {e}"))?;
        bits = info.bits;
        stems.push(StemFile {
            index: k + 1,
            file: file.clone(),
            channel: channels[k].clone(),
            peak_dbfs: peak,
        });
    }

    let set = StemSet {
        directory: dir.display().to_string(),
        manifest: manifest_path.display().to_string(),
        sample_rate: rendered.spec.sample_rate,
        frames,
        bits,
        stems,
    };
    let manifest = serde_json::json!({
        "format": MANIFEST_FORMAT,
        "version": MANIFEST_VERSION,
        "source": source,
        "sampleRate": set.sample_rate,
        "frames": set.frames,
        "durationSecs": set.frames as f64 / set.sample_rate as f64,
        "bitDepth": set.bits,
        "note": "Every stem has the same length and starts at sample 0. Place them at the same position to keep them aligned; their sum is the multichannel render.",
        "processing": processing,
        "stems": set.stems,
    });
    std::fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("cannot write the manifest: {e}"))?;
    Ok(set)
}

// ---------------------------------------------------------------- import

/// A manifest is a few KB; anything much larger is not one.
pub const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
/// Most stems accepted in one set.
pub const MAX_IMPORT_STEMS: usize = 64;

/// A set of stems assembled into one multichannel file, ready to open as a track.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StemImport {
    /// The assembled multichannel WAV that was written next to the stems.
    pub path: String,
    pub channels: usize,
    pub sample_rate: u32,
    pub frames: usize,
    pub names: Vec<String>,
}

/// A file name that cannot point anywhere but the manifest's own folder.
fn bare_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.contains(['/', '\\', ':', '\0'])
        && name != "."
        && name != ".."
        && !name.starts_with("..")
}

struct Plan {
    files: Vec<PathBuf>,
    names: Vec<String>,
    rate: Option<u32>,
    frames: Option<usize>,
    /// Name used for the assembled file.
    base: String,
    dir: PathBuf,
}

fn plan_from_manifest(manifest: &Path) -> Result<Plan, String> {
    let meta = std::fs::metadata(manifest).map_err(|e| format!("cannot read the manifest: {e}"))?;
    if !meta.is_file() || meta.len() > MAX_MANIFEST_BYTES {
        return Err("that is not a stems manifest".into());
    }
    let text =
        std::fs::read_to_string(manifest).map_err(|e| format!("cannot read the manifest: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("not a valid stems manifest: {e}"))?;
    if v["format"] != MANIFEST_FORMAT {
        return Err("this is not a Vyomdhvani stems manifest".into());
    }
    match v["version"].as_u64() {
        Some(n) if (1..=MANIFEST_VERSION as u64).contains(&n) => {}
        _ => return Err("this manifest was written by a newer version of Vyomdhvani".into()),
    }
    let list = v["stems"].as_array().ok_or("the manifest lists no stems")?;
    if list.is_empty() || list.len() > MAX_IMPORT_STEMS {
        return Err(format!("a stem set has 1 to {MAX_IMPORT_STEMS} stems"));
    }
    let dir = manifest
        .parent()
        .ok_or("the manifest has no folder")?
        .to_path_buf();
    let mut entries: Vec<(u64, PathBuf, String)> = Vec::with_capacity(list.len());
    for (k, item) in list.iter().enumerate() {
        let file = item["file"].as_str().ok_or("a stem has no file name")?;
        if !bare_file_name(file) {
            return Err(format!(
                "'{file}' is not a plain file name in the manifest's folder"
            ));
        }
        let path = dir.join(file);
        if !path.is_file() {
            return Err(format!("{file} is missing from {}", dir.display()));
        }
        let order = item["index"].as_u64().unwrap_or(k as u64 + 1);
        let name = item["name"]
            .as_str()
            .map(|n| file_safe(n, "ch"))
            .unwrap_or_else(|| format!("ch{}", k + 1));
        entries.push((order, path, name));
    }
    entries.sort_by_key(|e| e.0);
    if entries.windows(2).any(|w| w[0].0 == w[1].0) {
        return Err("two stems claim the same channel number".into());
    }
    let source = v["source"]
        .as_str()
        .and_then(|s| Path::new(s).file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "stems".into());
    Ok(Plan {
        files: entries.iter().map(|e| e.1.clone()).collect(),
        names: entries.iter().map(|e| e.2.clone()).collect(),
        rate: v["sampleRate"].as_u64().map(|r| r as u32),
        frames: v["frames"].as_u64().map(|f| f as usize),
        base: file_safe(&source, "stems"),
        dir,
    })
}

fn plan_from_files(files: &[PathBuf]) -> Result<Plan, String> {
    if files.is_empty() || files.len() > MAX_IMPORT_STEMS {
        return Err(format!("choose 1 to {MAX_IMPORT_STEMS} stem files"));
    }
    let first = &files[0];
    let dir = first
        .parent()
        .ok_or("the first file has no folder")?
        .to_path_buf();
    Ok(Plan {
        names: (0..files.len()).map(|k| format!("ch{}", k + 1)).collect(),
        files: files.to_vec(),
        rate: None,
        frames: None,
        base: file_safe(
            &first
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            "stems",
        ),
        dir,
    })
}

/// Decode every stem and interleave them. Everything must line up: mono, one sample rate, one length.
fn assemble(plan: &Plan) -> Result<AudioBuffer, String> {
    let n = plan.files.len();
    let layout = ChannelLayout::from_channel_count(n).ok_or_else(|| {
        format!("{n} stems have no standard layout; the engine opens 1 (mono), 2 (stereo), 6 (5.1) or 8 (7.1) channels")
    })?;
    let mut decoded: Vec<AudioBuffer> = Vec::with_capacity(n);
    for f in &plan.files {
        let name = f
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (buf, _) = audio_decode::decode_file(f).map_err(|e| format!("{name}: {e}"))?;
        if buf.spec.channels != 1 {
            return Err(format!(
                "{name} has {} channels; a stem must be a mono file",
                buf.spec.channels
            ));
        }
        decoded.push(buf);
    }
    let rate = decoded[0].spec.sample_rate;
    let frames = decoded[0].samples.len();
    for (f, b) in plan.files.iter().zip(&decoded) {
        let name = f
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if b.spec.sample_rate != rate {
            return Err(format!(
                "{name} is {} Hz but the first stem is {rate} Hz; stems must share one sample rate",
                b.spec.sample_rate
            ));
        }
        if b.samples.len() != frames {
            return Err(format!("{name} has {} samples but the first stem has {frames}; stems must be exactly the same length so they stay aligned", b.samples.len()));
        }
    }
    if plan.rate.is_some_and(|r| r != rate) {
        return Err(format!(
            "the files are {rate} Hz but the manifest says {} Hz",
            plan.rate.unwrap_or(0)
        ));
    }
    if plan.frames.is_some_and(|f| f != frames) {
        return Err(format!(
            "the files have {frames} samples but the manifest says {}",
            plan.frames.unwrap_or(0)
        ));
    }
    let mut samples = Vec::with_capacity(frames * n);
    for i in 0..frames {
        for d in &decoded {
            samples.push(d.samples[i]);
        }
    }
    Ok(AudioBuffer {
        spec: AudioSpec::new(rate, layout),
        samples,
    })
}

/// Import stems: `paths` is either one `stems.json` or the mono files themselves, in channel order.
/// The assembled multichannel float WAV is written beside them (replacing an earlier assembly of its own
/// name) and its path returned, so the app can open it like any other file.
pub fn import(paths: &[PathBuf]) -> Result<StemImport, String> {
    let is_manifest = paths.len() == 1
        && paths[0]
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    let plan = if is_manifest {
        plan_from_manifest(&paths[0])?
    } else {
        plan_from_files(paths)?
    };
    let buf = assemble(&plan)?;
    let n = buf.spec.channels;
    let out = plan.dir.join(format!("{}_assembled_{n}ch.wav", plan.base));
    if plan.files.contains(&out) {
        return Err("refusing to overwrite a stem with the assembled file".into());
    }
    audio_export::write_wav(&out, &buf, WavFormat::Float32, true)
        .map_err(|e| format!("cannot write the assembled file: {e}"))?;
    Ok(StemImport {
        path: out.display().to_string(),
        channels: n,
        sample_rate: buf.spec.sample_rate,
        frames: buf.samples.len() / n,
        names: plan.names,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vyom-stems-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// Distinct, exactly representable content per channel so a swap or a shift would show.
    fn rendered(channels: usize, frames: usize) -> AudioBuffer {
        let mut samples = Vec::with_capacity(channels * frames);
        for f in 0..frames {
            for c in 0..channels {
                samples.push(
                    (f as f32 * 0.001 + c as f32 * 0.1).sin() * 0.5 * (1.0 - c as f32 * 0.05),
                );
            }
        }
        AudioBuffer {
            spec: AudioSpec {
                sample_rate: 48000,
                channels,
                layout: ChannelLayout::from_channel_count(channels),
            },
            samples,
        }
    }

    #[test]
    fn stems_are_exactly_the_channels_of_the_render_and_round_trip_through_the_decoder() {
        let dir = scratch("roundtrip");
        let buf = rendered(8, 20000);
        let set = write_stems(
            &dir,
            "Mix",
            &buf,
            &standard_channels(ChannelLayout::Surround71),
            WavFormat::Float32,
            false,
            "mix.wav",
            serde_json::json!({}),
        )
        .unwrap();
        assert_eq!(set.stems.len(), 8);
        assert_eq!(set.frames, 20000);
        for (k, stem) in set.stems.iter().enumerate() {
            let (back, _) = audio_decode::decode_file(&dir.join(&stem.file)).unwrap();
            assert_eq!(back.spec.channels, 1, "{} is mono", stem.file);
            assert_eq!(back.spec.sample_rate, 48000);
            let want: Vec<f32> = buf.samples.iter().skip(k).step_by(8).copied().collect();
            assert_eq!(
                back.samples.len(),
                want.len(),
                "{} keeps its length",
                stem.file
            );
            assert_eq!(
                back.samples,
                want,
                "{} is bit-identical to channel {} of the render",
                stem.file,
                k + 1
            );
        }
        // The names follow the layout and the files are numbered.
        assert!(set.stems[3].file.ends_with("_04_LFE.wav"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_manifest_describes_every_stem_and_is_valid_json() {
        let dir = scratch("manifest");
        let buf = rendered(2, 4800);
        write_stems(
            &dir,
            "Take 1",
            &buf,
            &standard_channels(ChannelLayout::Stereo),
            WavFormat::Pcm24,
            false,
            "take.flac",
            serde_json::json!({ "mode": "bypass" }),
        )
        .unwrap();
        let m: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(MANIFEST_NAME)).unwrap())
                .unwrap();
        assert_eq!(m["format"], MANIFEST_FORMAT);
        assert_eq!(m["sampleRate"], 48000);
        assert_eq!(m["frames"], 4800);
        assert_eq!(m["bitDepth"], 24);
        assert_eq!(m["stems"].as_array().unwrap().len(), 2);
        assert_eq!(m["stems"][1]["name"], "R");
        assert_eq!(m["stems"][0]["file"], "Take 1_01_L.wav");
        assert!(m["stems"][0]["peakDbfs"].as_f64().unwrap() < 0.0);
        assert_eq!(m["processing"]["mode"], "bypass");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn custom_array_stems_carry_each_speakers_name_and_position() {
        use audio_spatial::vbap::{Role, Speaker};
        let sp = |name: &str, az: f64, out: usize| Speaker {
            name: name.into(),
            azimuth_deg: az,
            elevation_deg: 0.0,
            distance_m: 3.0,
            output: out,
            role: Role::Main,
            gain_db: 0.0,
            delay_ms: 0.0,
            mute: false,
        };
        let speakers = vec![sp("Left wide", -60.0, 0), sp("Right/wide", 60.0, 2)];
        let ch = array_channels(&speakers, 3);
        assert_eq!(ch[0].name, "Left wide");
        assert_eq!(
            ch[1].name, "ch2",
            "an output with no speaker is still numbered"
        );
        assert_eq!(ch[2].name, "Right_wide", "path characters are removed");
        assert_eq!(ch[2].azimuth_deg, Some(60.0));
    }

    #[test]
    fn existing_files_are_never_replaced_unless_asked_and_nothing_is_half_written() {
        let dir = scratch("overwrite");
        let buf = rendered(2, 1000);
        let names = standard_channels(ChannelLayout::Stereo);
        write_stems(
            &dir,
            "A",
            &buf,
            &names,
            WavFormat::Pcm16,
            false,
            "a",
            serde_json::json!({}),
        )
        .unwrap();
        // Remove the second stem so only the first collides; the check must still refuse before writing anything.
        std::fs::remove_file(dir.join("A_02_R.wav")).unwrap();
        let before = std::fs::read(dir.join("A_01_L.wav")).unwrap();
        assert!(write_stems(
            &dir,
            "A",
            &buf,
            &names,
            WavFormat::Pcm16,
            false,
            "a",
            serde_json::json!({})
        )
        .is_err());
        assert!(
            !dir.join("A_02_R.wav").exists(),
            "a refused export writes nothing"
        );
        assert_eq!(std::fs::read(dir.join("A_01_L.wav")).unwrap(), before);
        write_stems(
            &dir,
            "A",
            &buf,
            &names,
            WavFormat::Pcm16,
            true,
            "a",
            serde_json::json!({}),
        )
        .unwrap();
        assert!(dir.join("A_02_R.wav").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn hostile_names_and_mismatched_input_are_handled() {
        for bad in [
            "..\\..\\evil",
            "../../etc/passwd",
            "C:\\Windows\\x",
            "a\u{0}b",
            "name.wav",
        ] {
            let safe = file_safe(bad, "fallback");
            assert!(
                !safe.is_empty() && !safe.contains(['\\', '/', '.', ':', '\u{0}']),
                "{bad:?} -> {safe:?}"
            );
        }
        assert_eq!(file_safe("CON", "fallback"), "fallback");
        assert_eq!(file_safe("   ", "fallback"), "fallback");
        assert_eq!(file_safe(&"x".repeat(500), "f").chars().count(), 60);
        let dir = scratch("mismatch");
        let buf = rendered(2, 100);
        assert!(write_stems(
            &dir,
            "A",
            &buf,
            &standard_channels(ChannelLayout::Surround51),
            WavFormat::Pcm16,
            false,
            "a",
            serde_json::json!({})
        )
        .is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    // ---- import

    fn write_mono(path: &Path, rate: u32, samples: Vec<f32>) {
        let buf = AudioBuffer {
            spec: AudioSpec {
                sample_rate: rate,
                channels: 1,
                layout: None,
            },
            samples,
        };
        write_wav_custom(path, &buf, WavFormat::Float32, 0, true).unwrap();
    }

    fn ramp(frames: usize, offset: f32) -> Vec<f32> {
        (0..frames)
            .map(|i| (i as f32 * 0.003 + offset).sin() * 0.4)
            .collect()
    }

    #[test]
    fn exported_stems_import_back_to_exactly_the_multichannel_render() {
        for (channels, layout) in [
            (2usize, ChannelLayout::Stereo),
            (6, ChannelLayout::Surround51),
            (8, ChannelLayout::Surround71),
        ] {
            let dir = scratch(&format!("import-rt-{channels}"));
            let buf = rendered(channels, 30000);
            let set = write_stems(
                &dir,
                "Mix",
                &buf,
                &standard_channels(layout),
                WavFormat::Float32,
                false,
                "mix.wav",
                serde_json::json!({}),
            )
            .unwrap();
            let imp = import(&[PathBuf::from(&set.manifest)]).unwrap();
            assert_eq!(
                (imp.channels, imp.sample_rate, imp.frames),
                (channels, 48000, 30000)
            );
            assert_eq!(imp.names.len(), channels);
            let (back, _) = audio_decode::decode_file(Path::new(&imp.path)).unwrap();
            assert_eq!(back.spec.channels, channels);
            assert_eq!(
                back.spec.layout,
                Some(layout),
                "the assembled file carries the standard channel mask"
            );
            assert_eq!(
                back.samples, buf.samples,
                "{channels}-channel round trip must be bit-identical"
            );
            // importing again replaces its own assembly and gives the same result
            let again = import(&[PathBuf::from(&set.manifest)]).unwrap();
            assert_eq!(again.path, imp.path);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn stems_can_be_imported_as_plain_files_in_the_order_given() {
        let dir = scratch("import-files");
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (ramp(5000, 0.0), ramp(5000, 1.0));
        write_mono(&dir.join("left.wav"), 44100, a.clone());
        write_mono(&dir.join("right.wav"), 44100, b.clone());
        let imp = import(&[dir.join("right.wav"), dir.join("left.wav")]).unwrap();
        let (back, _) = audio_decode::decode_file(Path::new(&imp.path)).unwrap();
        assert_eq!(back.spec.sample_rate, 44100);
        assert_eq!(
            back.samples.iter().step_by(2).copied().collect::<Vec<_>>(),
            b,
            "first file is channel 1"
        );
        assert_eq!(
            back.samples
                .iter()
                .skip(1)
                .step_by(2)
                .copied()
                .collect::<Vec<_>>(),
            a
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_manifest_decides_the_channel_order_not_the_listing_order() {
        let dir = scratch("import-order");
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (ramp(4000, 0.0), ramp(4000, 2.0));
        write_mono(&dir.join("a.wav"), 48000, a.clone());
        write_mono(&dir.join("b.wav"), 48000, b.clone());
        let manifest = serde_json::json!({ "format": MANIFEST_FORMAT, "version": 1, "source": "x.wav", "sampleRate": 48000, "frames": 4000,
            "stems": [ { "index": 2, "file": "a.wav", "name": "R" }, { "index": 1, "file": "b.wav", "name": "L" } ] });
        std::fs::write(dir.join(MANIFEST_NAME), manifest.to_string()).unwrap();
        let imp = import(&[dir.join(MANIFEST_NAME)]).unwrap();
        assert_eq!(imp.names, vec!["L", "R"]);
        let (back, _) = audio_decode::decode_file(Path::new(&imp.path)).unwrap();
        assert_eq!(
            back.samples.iter().step_by(2).copied().collect::<Vec<_>>(),
            b,
            "index 1 (b.wav) is channel 1"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stems_that_do_not_line_up_are_refused_with_the_reason() {
        let dir = scratch("import-mismatch");
        std::fs::create_dir_all(&dir).unwrap();
        write_mono(&dir.join("a.wav"), 48000, ramp(4000, 0.0));
        write_mono(&dir.join("short.wav"), 48000, ramp(3999, 0.0));
        write_mono(&dir.join("rate.wav"), 44100, ramp(4000, 0.0));
        let stereo = AudioBuffer {
            spec: AudioSpec::new(48000, ChannelLayout::Stereo),
            samples: vec![0.1; 8000],
        };
        audio_export::write_wav(&dir.join("two.wav"), &stereo, WavFormat::Float32, true).unwrap();
        let err = |other: &str| import(&[dir.join("a.wav"), dir.join(other)]).unwrap_err();
        assert!(
            err("short.wav").contains("same length"),
            "{}",
            err("short.wav")
        );
        assert!(
            err("rate.wav").contains("sample rate"),
            "{}",
            err("rate.wav")
        );
        assert!(err("two.wav").contains("mono"), "{}", err("two.wav"));
        assert!(
            err("missing.wav").to_lowercase().contains("missing.wav"),
            "{}",
            err("missing.wav")
        );
        assert!(
            !std::fs::read_dir(&dir).unwrap().any(|e| e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("assembled")),
            "a refused import writes nothing"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn counts_without_a_standard_layout_are_refused_clearly() {
        let dir = scratch("import-count");
        std::fs::create_dir_all(&dir).unwrap();
        let files: Vec<PathBuf> = (0..3)
            .map(|k| {
                let f = dir.join(format!("s{k}.wav"));
                write_mono(&f, 48000, ramp(2000, k as f32));
                f
            })
            .collect();
        let e = import(&files).unwrap_err();
        assert!(e.contains("3 stems") && e.contains("5.1"), "{e}");
        assert!(import(&[]).is_err());
        assert!(import(&vec![dir.join("s0.wav"); MAX_IMPORT_STEMS + 1]).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn hostile_manifests_cannot_reach_outside_their_folder_or_exhaust_memory() {
        let dir = scratch("import-hostile");
        std::fs::create_dir_all(&dir).unwrap();
        write_mono(&dir.join("ok.wav"), 48000, ramp(1000, 0.0));
        let try_manifest = |v: serde_json::Value| {
            std::fs::write(dir.join(MANIFEST_NAME), v.to_string()).unwrap();
            import(&[dir.join(MANIFEST_NAME)])
        };
        let good = |stems: serde_json::Value| serde_json::json!({ "format": MANIFEST_FORMAT, "version": 1, "stems": stems });
        for bad in [
            "..\\ok.wav",
            "../ok.wav",
            "C:\\Windows\\win.ini",
            "sub/ok.wav",
            "\\\\server\\share\\x.wav",
            "",
            "ok.wav\u{0}.txt",
            "..",
            "...hidden",
        ] {
            let e = try_manifest(good(
                serde_json::json!([{ "file": bad }, { "file": "ok.wav" }]),
            ))
            .unwrap_err();
            assert!(
                e.contains("plain file name")
                    || e.contains("no file name")
                    || e.contains("missing"),
                "{bad:?}: {e}"
            );
        }
        assert!(
            try_manifest(serde_json::json!({ "format": "other", "version": 1, "stems": [] }))
                .is_err()
        );
        assert!(try_manifest(serde_json::json!({ "format": MANIFEST_FORMAT, "version": 99, "stems": [{ "file": "ok.wav" }] })).is_err());
        assert!(try_manifest(good(serde_json::json!([]))).is_err());
        let many: Vec<_> = (0..MAX_IMPORT_STEMS + 1)
            .map(|_| serde_json::json!({ "file": "ok.wav" }))
            .collect();
        assert!(try_manifest(good(serde_json::json!(many))).is_err());
        assert!(try_manifest(good(
            serde_json::json!([{ "index": 1, "file": "ok.wav" }, { "index": 1, "file": "ok.wav" }])
        ))
        .unwrap_err()
        .contains("same channel"));
        std::fs::write(
            dir.join(MANIFEST_NAME),
            vec![b' '; MAX_MANIFEST_BYTES as usize + 1],
        )
        .unwrap();
        assert!(import(&[dir.join(MANIFEST_NAME)]).is_err());
        std::fs::write(dir.join(MANIFEST_NAME), "not json").unwrap();
        assert!(import(&[dir.join(MANIFEST_NAME)]).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_manifest_that_disagrees_with_its_files_is_refused() {
        let dir = scratch("import-disagree");
        std::fs::create_dir_all(&dir).unwrap();
        write_mono(&dir.join("a.wav"), 48000, ramp(1000, 0.0));
        write_mono(&dir.join("b.wav"), 48000, ramp(1000, 1.0));
        let m = |rate: u32, frames: usize| serde_json::json!({ "format": MANIFEST_FORMAT, "version": 1, "sampleRate": rate, "frames": frames, "stems": [{ "file": "a.wav" }, { "file": "b.wav" }] });
        std::fs::write(dir.join(MANIFEST_NAME), m(44100, 1000).to_string()).unwrap();
        assert!(import(&[dir.join(MANIFEST_NAME)])
            .unwrap_err()
            .contains("manifest says 44100"));
        std::fs::write(dir.join(MANIFEST_NAME), m(48000, 999).to_string()).unwrap();
        assert!(import(&[dir.join(MANIFEST_NAME)])
            .unwrap_err()
            .contains("manifest says 999"));
        std::fs::write(dir.join(MANIFEST_NAME), m(48000, 1000).to_string()).unwrap();
        assert!(import(&[dir.join(MANIFEST_NAME)]).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }
}
