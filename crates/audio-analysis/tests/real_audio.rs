// Independent validation: loudness of the real programme material in `Test Audio/`, compared with
// ffmpeg's `ebur128` filter (a separate implementation of BS.1770 / R128).
//
// Skips when ffmpeg or the folder is missing, unless VYOM_REQUIRE_TEST_AUDIO=1.

use std::path::{Path, PathBuf};
use std::process::Command;

fn required() -> bool {
    std::env::var("VYOM_REQUIRE_TEST_AUDIO")
        .map(|v| v == "1")
        .unwrap_or(false)
}

fn tracks() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Test Audio");
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[derive(Debug)]
struct Reference {
    integrated: f64,
    range: f64,
    true_peak: f64,
}

fn ffmpeg_reference(path: &Path) -> Option<Reference> {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(path)
        .args(["-af", "ebur128=peak=true", "-f", "null", "-"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stderr).to_string();
    let summary = &text[text.rfind("Summary:")?..];
    let grab = |label: &str| -> Option<f64> {
        let line = summary
            .lines()
            .find(|l| l.trim_start().starts_with(label))?;
        line.split_whitespace().nth(1)?.parse().ok()
    };
    Some(Reference {
        integrated: grab("I:")?,
        range: grab("LRA:")?,
        true_peak: grab("Peak:")?,
    })
}

#[test]
fn loudness_of_real_music_agrees_with_ffmpeg_ebur128() {
    let files = tracks();
    if files.is_empty() {
        assert!(!required(), "Test Audio folder is empty");
        return;
    }
    for p in files {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let Some(r) = ffmpeg_reference(&p) else {
            assert!(!required(), "ffmpeg is required for this test");
            eprintln!("SKIPPED: ffmpeg not available");
            return;
        };
        let (buf, _) = audio_decode::decode_file(&p).unwrap();
        let l = audio_analysis::measure_loudness(&buf);
        let i = l.integrated.expect("music has gated loudness");
        let lra = l.range_lu.expect("music has a loudness range");
        println!(
            "{name:<40} I {i:>6.2} LUFS (ffmpeg {:>6.2})  LRA {lra:>5.2} LU (ffmpeg {:>5.2})  TP {:>6.2} dBTP (ffmpeg {:>6.2})  momentary max {:>6.2}  short-term max {:>6.2}",
            r.integrated, r.range, l.true_peak_dbtp, r.true_peak, l.momentary_max.unwrap(), l.short_term_max.unwrap()
        );
        assert!(
            (i - r.integrated).abs() <= 0.1,
            "{name}: integrated {i:.2} vs ffmpeg {:.2}",
            r.integrated
        );
        assert!(
            (lra - r.range).abs() <= 0.5,
            "{name}: LRA {lra:.2} vs ffmpeg {:.2}",
            r.range
        );
        assert!(
            (l.true_peak_dbtp - r.true_peak).abs() <= 0.3,
            "{name}: true peak {:.2} vs ffmpeg {:.2}",
            l.true_peak_dbtp,
            r.true_peak
        );
    }
}
