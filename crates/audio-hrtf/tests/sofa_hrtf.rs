//! End-to-end SOFA HRTF checks on real third-party HRTF sets (MIT KEMAR, CIPIC, ARI) through the
//! real Steam Audio SDK. One test process, one global selection, so these run as a single test.
//! The data lives in the git-ignored `Test Audio/SOFA/`; tests skip without it unless
//! `VYOM_REQUIRE_TEST_AUDIO=1` and `VYOM_REQUIRE_SDK=1` demand it.
#![cfg(windows)]

use audio_hrtf::{availability, current_hrtf, select_default_hrtf, select_sofa, VirtualSurround};
use std::path::PathBuf;

fn required(var: &str) -> bool {
    std::env::var_os(var).is_some_and(|v| v == "1")
}

fn noise(n: usize, seed: u64) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            ((s >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
        })
        .collect()
}

fn rms(x: impl Iterator<Item = f32>) -> f64 {
    let (mut s, mut n) = (0.0f64, 0usize);
    for v in x {
        s += (v as f64).powi(2);
        n += 1;
    }
    (s / n.max(1) as f64).sqrt()
}

/// Interaural level difference (right minus left, dB) of one 5.1 speaker feed, and the raw output.
fn ild_and_output(speaker: usize) -> (f64, Vec<f32>) {
    let mut vs = VirtualSurround::new(48_000, 6).unwrap();
    let sig = noise(48_000, 5);
    let input: Vec<f32> = sig
        .iter()
        .flat_map(|s| {
            let mut f = [0.0f32; 6];
            f[speaker] = *s;
            f
        })
        .collect();
    let mut out = vec![0.0; 48_000 * 2];
    vs.process(&input, &mut out);
    let l = rms(out.as_chunks::<2>().0.iter().skip(2000).map(|f| f[0]));
    let r = rms(out.as_chunks::<2>().0.iter().skip(2000).map(|f| f[1]));
    (20.0 * (r / l).log10(), out)
}

#[test]
fn real_sofa_sets_drive_the_binaural_renderer_correctly() {
    if !availability().available {
        assert!(
            !required("VYOM_REQUIRE_SDK"),
            "Steam Audio SDK required: {:?}",
            availability().error
        );
        eprintln!("SKIPPED: Steam Audio SDK not available");
        return;
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Test Audio/SOFA");
    let files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|d| {
            d.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "sofa"))
                .collect()
        })
        .unwrap_or_default();
    if files.is_empty() {
        assert!(
            !required("VYOM_REQUIRE_TEST_AUDIO"),
            "no SOFA files in {dir:?}"
        );
        eprintln!("SKIPPED: no SOFA files in {dir:?}");
        return;
    }

    select_default_hrtf();
    let (_, default_out) = ild_and_output(1);

    for f in &files {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let info = select_sofa(std::fs::read(f).unwrap()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            current_hrtf().sofa.as_ref().unwrap().measurements,
            info.measurements
        );

        // Front-left and front-right speakers must land on their own sides, and mirror each other.
        let (fl, _) = ild_and_output(0);
        let (fr, out_fr) = ild_and_output(1);
        let (bl, _) = ild_and_output(4);
        let (br, _) = ild_and_output(5);
        eprintln!(
            "{name}: FL {fl:+.1} dB  FR {fr:+.1} dB  BL {bl:+.1} dB  BR {br:+.1} dB (R minus L)"
        );
        assert!(
            fl < -3.0 && fr > 3.0,
            "{name}: front pair on the wrong sides: FL {fl:.1} FR {fr:.1}"
        );
        assert!(
            bl < -1.0 && br > 1.0,
            "{name}: rear pair on the wrong sides: BL {bl:.1} BR {br:.1}"
        );
        assert!(
            out_fr.iter().all(|x| x.is_finite()),
            "{name}: non-finite output"
        );
        assert!(
            out_fr != default_out,
            "{name}: output identical to the built-in HRTF; the file was not used"
        );
    }

    // A bad file is refused and the previous selection stays.
    let before = current_hrtf();
    assert!(select_sofa(b"definitely not a sofa file".to_vec()).is_err());
    assert_eq!(current_hrtf(), before);

    select_default_hrtf();
    assert!(current_hrtf().sofa.is_none());
}
