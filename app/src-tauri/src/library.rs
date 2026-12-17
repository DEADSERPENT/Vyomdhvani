//! The library: finding audio files in a folder and reading their properties without decoding them.
//!
//! The scan is bounded (depth, file count, time spent per file is the decoder's own header read), never
//! follows symbolic links or junctions, and reads only audio files by extension; the decoder then identifies
//! each by content, so a damaged or disguised file is skipped and counted instead of trusted.

use serde::Serialize;
use std::path::{Path, PathBuf};

pub const MAX_DEPTH: usize = 4;
pub const MAX_FILES: usize = 2000;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItem {
    pub path: String,
    pub name: String,
    pub codec: String,
    pub sample_rate: u32,
    pub channels: usize,
    pub bits: Option<u32>,
    pub duration_secs: Option<f64>,
    pub size_bytes: u64,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryScan {
    pub items: Vec<LibraryItem>,
    /// More files were found than the scan keeps.
    pub truncated: bool,
    /// Files with an audio extension that could not be read as audio.
    pub skipped: usize,
}

/// Properties of one file, or `None` if it is not readable audio.
pub fn inspect_one(path: &Path) -> Option<LibraryItem> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let info = audio_io::probe(path).ok()?;
    if info.channels == 0 || info.sample_rate == 0 {
        return None;
    }
    Some(LibraryItem {
        path: path.display().to_string(),
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        codec: info.codec.clone(),
        sample_rate: info.sample_rate,
        channels: info.channels,
        bits: info.bits_per_sample,
        duration_secs: info
            .total_frames
            .map(|f| f as f64 / info.sample_rate as f64),
        size_bytes: meta.len(),
    })
}

fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(audio_io::is_readable_extension)
}

/// Scan `root` for audio files. Results are sorted by path so a rescan is stable.
pub fn scan(root: &Path) -> Result<LibraryScan, String> {
    let meta =
        std::fs::symlink_metadata(root).map_err(|e| format!("cannot read that folder: {e}"))?;
    if !meta.is_dir() {
        return Err("that is not a folder".into());
    }
    let mut files: Vec<PathBuf> = Vec::new();
    let mut truncated = false;
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    'walk: while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            if ft.is_dir() {
                if depth < MAX_DEPTH {
                    stack.push((path, depth + 1));
                }
            } else if ft.is_file() && is_audio(&path) {
                if files.len() >= MAX_FILES {
                    truncated = true;
                    break 'walk;
                }
                files.push(path);
            }
        }
    }
    files.sort();
    let mut out = LibraryScan {
        truncated,
        ..Default::default()
    };
    for f in files {
        match inspect_one(&f) {
            Some(item) => out.items.push(item),
            None => out.skipped += 1,
        }
    }
    Ok(out)
}

/// Properties of specific files (for adding files one by one). Unreadable ones are left out.
pub fn inspect_many(paths: &[PathBuf]) -> Vec<LibraryItem> {
    paths
        .iter()
        .take(MAX_FILES)
        .filter_map(|p| inspect_one(p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_types::{AudioBuffer, AudioSpec, ChannelLayout};

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vyom-lib-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn wav(path: &Path, rate: u32, ch: usize, secs: f64) {
        let n = (rate as f64 * secs) as usize;
        let b = AudioBuffer {
            spec: AudioSpec {
                sample_rate: rate,
                channels: ch,
                layout: ChannelLayout::from_channel_count(ch),
            },
            samples: vec![0.1; n * ch],
        };
        audio_io::write(
            path,
            &b,
            audio_io::Format::Wav(audio_io::WavFormat::Pcm16),
            true,
        )
        .unwrap();
    }

    #[test]
    fn a_scan_finds_audio_reads_its_properties_and_skips_what_is_not_audio() {
        let d = dir("scan");
        wav(&d.join("b_song.wav"), 44100, 2, 1.5);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        wav(&d.join("sub").join("a_take.wav"), 48000, 1, 0.5);
        std::fs::write(d.join("notes.txt"), b"hello").unwrap();
        std::fs::write(d.join("fake.wav"), b"this is not a wav file").unwrap();
        let s = scan(&d).unwrap();
        assert_eq!(s.items.len(), 2);
        assert_eq!(s.skipped, 1, "the fake .wav is counted, not trusted");
        assert!(!s.truncated);
        let song = s.items.iter().find(|i| i.name == "b_song.wav").unwrap();
        assert_eq!(
            (song.sample_rate, song.channels, song.bits),
            (44100, 2, Some(16))
        );
        assert!((song.duration_secs.unwrap() - 1.5).abs() < 0.01);
        assert!(song.size_bytes > 100);
        let take = s.items.iter().find(|i| i.name == "a_take.wav").unwrap();
        assert_eq!((take.sample_rate, take.channels), (48000, 1));
        assert!(
            s.items.windows(2).all(|w| w[0].path <= w[1].path),
            "sorted, so a rescan is stable"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn depth_and_count_are_bounded() {
        let d = dir("bounds");
        let mut deep = d.clone();
        for i in 0..MAX_DEPTH + 2 {
            deep = deep.join(format!("l{i}"));
            std::fs::create_dir_all(&deep).unwrap();
            wav(&deep.join(format!("f{i}.wav")), 8000, 1, 0.1);
        }
        let s = scan(&d).unwrap();
        assert_eq!(
            s.items.len(),
            MAX_DEPTH,
            "{MAX_DEPTH} levels of subfolders are scanned, nothing deeper"
        );
        for i in 0..8 {
            std::fs::write(d.join(format!("x{i}.mp3")), b"junk").unwrap();
        }
        assert!(scan(&d).unwrap().skipped >= 8);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn bad_roots_are_errors() {
        let d = dir("root");
        std::fs::write(d.join("file.wav"), b"x").unwrap();
        assert!(scan(&d.join("file.wav"))
            .unwrap_err()
            .contains("not a folder"));
        assert!(scan(&d.join("missing")).is_err());
        assert!(inspect_one(&d.join("missing.wav")).is_none());
        assert!(inspect_one(&d).is_none(), "a folder is not a track");
        assert!(inspect_many(&[d.join("a.wav"), d.join("b.flac")]).is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[cfg(windows)]
    #[test]
    fn links_are_not_followed() {
        let d = dir("link");
        let outside = dir("link-outside");
        wav(&outside.join("secret.wav"), 8000, 1, 0.1);
        // a directory junction pointing outside the scanned folder
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(d.join("escape"))
            .arg(&outside)
            .output();
        if status.map(|o| o.status.success()).unwrap_or(false) {
            assert!(
                scan(&d).unwrap().items.is_empty(),
                "a junction must not lead the scan out of the folder"
            );
        }
        let _ = std::fs::remove_dir_all(d);
        let _ = std::fs::remove_dir_all(outside);
    }
}
