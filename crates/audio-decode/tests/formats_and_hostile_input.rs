//! Format coverage and hostile-input safety for the decoder.
//!
//! Part 1 builds the same two-tone test signal in every container and codec the app claims to read
//! (using ffmpeg as the encoder, so the reference is independent), decodes each with the real decoder,
//! and checks channels, length and the two tones. Each file is also decoded under a wrong extension, to
//! prove the content decides the format, not the name.
//! Part 2 feeds the decoder damaged and malicious files and requires an error or a clean decode, never a
//! panic, a hang or a runaway allocation.
//!
//! ffmpeg is looked up on PATH and in `C:\ffmpeg`. Without it part 1 is skipped, unless
//! `VYOM_REQUIRE_FFMPEG=1` is set (then it fails).

use audio_decode::{decode_file, inspect, sniff_container, DecodeError, StreamDecoder};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

fn ffmpeg() -> Option<PathBuf> {
    for cand in ["ffmpeg", "C:\\ffmpeg\\ffmpeg.exe", "C:/ffmpeg/ffmpeg.exe"] {
        if Command::new(cand)
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return Some(PathBuf::from(cand));
        }
    }
    None
}

fn work_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vyom_decode_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Run `f` on another thread and fail the test if it panics or takes longer than `secs`.
fn within<T: Send + 'static>(secs: u64, what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        let _ = tx.send(r);
    });
    match rx.recv_timeout(Duration::from_secs(secs)) {
        Ok(Ok(v)) => v,
        Ok(Err(_)) => panic!("{what}: the decoder PANICKED"),
        Err(_) => panic!("{what}: the decoder took more than {secs} s (possible hang)"),
    }
}

/// Number of times the signal crosses zero going upward in `x`.
fn rising_crossings(x: impl Iterator<Item = f32>) -> usize {
    let mut prev = 0.0f32;
    let mut n = 0;
    for v in x {
        if prev <= 0.0 && v > 0.0 {
            n += 1;
        }
        prev = v;
    }
    n
}

struct Case {
    name: &'static str,
    ext: &'static str,
    args: &'static [&'static str],
    lossless: bool,
}

const CASES: &[Case] = &[
    Case {
        name: "wav16",
        ext: "wav",
        args: &["-c:a", "pcm_s16le"],
        lossless: true,
    },
    Case {
        name: "wav24",
        ext: "wav",
        args: &["-c:a", "pcm_s24le"],
        lossless: true,
    },
    Case {
        name: "wavf32",
        ext: "wav",
        args: &["-c:a", "pcm_f32le"],
        lossless: true,
    },
    Case {
        name: "wav_adpcm_ms",
        ext: "wav",
        args: &["-c:a", "adpcm_ms"],
        lossless: false,
    },
    Case {
        name: "wav_adpcm_ima",
        ext: "wav",
        args: &["-c:a", "adpcm_ima_wav"],
        lossless: false,
    },
    Case {
        name: "aiff",
        ext: "aiff",
        args: &["-c:a", "pcm_s16be"],
        lossless: true,
    },
    Case {
        name: "caf",
        ext: "caf",
        args: &["-c:a", "pcm_s16le"],
        lossless: true,
    },
    Case {
        name: "flac",
        ext: "flac",
        args: &["-c:a", "flac"],
        lossless: true,
    },
    Case {
        name: "mp3",
        ext: "mp3",
        args: &["-c:a", "libmp3lame", "-b:a", "192k"],
        lossless: false,
    },
    Case {
        name: "mp2",
        ext: "mp2",
        args: &["-c:a", "mp2", "-b:a", "192k"],
        lossless: false,
    },
    Case {
        name: "aac_m4a",
        ext: "m4a",
        args: &["-c:a", "aac", "-b:a", "192k"],
        lossless: false,
    },
    Case {
        name: "alac_m4a",
        ext: "m4a",
        args: &["-c:a", "alac"],
        lossless: true,
    },
    Case {
        name: "vorbis_ogg",
        ext: "ogg",
        args: &["-c:a", "libvorbis", "-q:a", "6"],
        lossless: false,
    },
    Case {
        name: "opus_ogg",
        ext: "opus",
        args: &["-c:a", "libopus", "-b:a", "128k"],
        lossless: false,
    },
    Case {
        name: "opus_webm",
        ext: "webm",
        args: &["-c:a", "libopus", "-b:a", "128k"],
        lossless: false,
    },
    Case {
        name: "flac_mkv",
        ext: "mkv",
        args: &["-c:a", "flac"],
        lossless: true,
    },
    Case {
        name: "vorbis_webm",
        ext: "webm",
        args: &["-c:a", "libvorbis", "-q:a", "6"],
        lossless: false,
    },
];

fn make(ff: &Path, dir: &Path, c: &Case) -> Option<PathBuf> {
    let out = dir.join(format!("{}.{}", c.name, c.ext));
    let status = Command::new(ff)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=880:sample_rate=48000:duration=2",
        ])
        .args([
            "-filter_complex",
            "[0:a][1:a]amerge=inputs=2[a]",
            "-map",
            "[a]",
            "-ar",
            "48000",
            "-ac",
            "2",
        ])
        .args(c.args)
        .arg(&out)
        .output()
        .ok()?;
    (status.status.success() && out.exists()).then_some(out)
}

#[test]
fn every_supported_format_decodes_correctly_and_is_recognised_by_content() {
    let Some(ff) = ffmpeg() else {
        assert!(
            std::env::var("VYOM_REQUIRE_FFMPEG").map_or(true, |v| v != "1"),
            "ffmpeg required but not found"
        );
        eprintln!("SKIPPED: ffmpeg not found");
        return;
    };
    let dir = work_dir("formats");
    let mut tested = Vec::new();
    let mut missing_encoder = Vec::new();
    for c in CASES {
        let Some(path) = make(&ff, &dir, c) else {
            missing_encoder.push(c.name);
            continue;
        };
        let name = c.name;
        // 1. decode under the right name and under a deliberately wrong one
        let wrong = dir.join(format!("{name}_renamed.mp3"));
        std::fs::copy(&path, &wrong).unwrap();
        for p in [path.clone(), wrong] {
            let p2 = p.clone();
            let (buf, _) = within(60, name, move || decode_file(&p2))
                .unwrap_or_else(|e| panic!("{name} ({}): {e}", p.display()));
            assert_eq!(
                (buf.spec.channels, buf.spec.sample_rate),
                (2, 48000),
                "{name}"
            );
            let frames = buf.frames();
            assert!(
                (frames as i64 - 96_000).abs() < 6_000,
                "{name}: {frames} frames for a 2 s file"
            );
            assert!(
                buf.samples.iter().all(|x| x.is_finite()),
                "{name}: non-finite samples"
            );
            // the middle second: the left channel is 440 Hz and the right 880 Hz
            let (lo, hi) = (frames / 4, frames / 4 + 48_000);
            let left = rising_crossings((lo..hi).map(|f| buf.samples[f * 2]));
            let right = rising_crossings((lo..hi).map(|f| buf.samples[f * 2 + 1]));
            assert!(
                (left as f64 - 440.0).abs() < 12.0,
                "{name}: left tone counted {left} cycles in 1 s, expected 440"
            );
            assert!(
                (right as f64 - 880.0).abs() < 24.0,
                "{name}: right tone counted {right} cycles in 1 s, expected 880"
            );
            let rms = (buf.samples[lo * 2..hi * 2]
                .iter()
                .map(|x| (*x as f64).powi(2))
                .sum::<f64>()
                / (48_000.0 * 2.0))
                .sqrt();
            // ffmpeg's sine source has amplitude 1/8, so each channel has rms 0.125 / sqrt 2 = 0.0884
            assert!(rms > 0.06 && rms < 0.12, "{name}: rms {rms}");
            if c.lossless {
                // a lossless path keeps the level exactly
                assert!((rms - 0.0884).abs() < 0.004, "{name}: lossless rms {rms}");
            }
        }
        // 2. inspect and the streaming decoder agree with the whole-file decode
        let info = inspect(&path).unwrap_or_else(|e| panic!("{name} inspect: {e}"));
        assert_eq!((info.channels, info.sample_rate), (2, 48000), "{name}");
        let mut sd =
            StreamDecoder::open(&path).unwrap_or_else(|e| panic!("{name} stream open: {e}"));
        let mut streamed = Vec::new();
        while within(30, name, {
            let mut tmp = Vec::new();
            let sd_ptr = &mut sd as *mut StreamDecoder as usize;
            move || {
                // SAFETY: the decoder outlives this closure (we wait for it) and is used by one thread at a time.
                let sd = unsafe { &mut *(sd_ptr as *mut StreamDecoder) };
                let r = sd.next_block(&mut tmp).unwrap_or(false);
                (r, tmp)
            }
        })
        .pipe(|(more, block)| {
            streamed.extend_from_slice(&block);
            more
        }) {}
        let whole = decode_file(&path).unwrap().0;
        assert!(
            (streamed.len() as i64 - whole.samples.len() as i64).abs() < 2 * 2 * 2048,
            "{name}: streamed {} vs whole {}",
            streamed.len(),
            whole.samples.len()
        );
        tested.push(name);
    }
    eprintln!("formats decoded and verified: {tested:?}");
    if !missing_encoder.is_empty() {
        eprintln!("ffmpeg lacks an encoder for: {missing_encoder:?} (skipped)");
    }
    // The ones this fix is about must always be exercised when ffmpeg can build them.
    for must in [
        "opus_webm",
        "opus_ogg",
        "wav16",
        "flac",
        "mp3",
        "aac_m4a",
        "vorbis_ogg",
    ] {
        assert!(
            tested.contains(&must) || missing_encoder.contains(&must),
            "{must} was neither tested nor skipped"
        );
    }
    assert!(
        tested.len() >= 8,
        "too few formats could be built to say anything: {tested:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

trait Pipe: Sized {
    fn pipe<R>(self, f: impl FnOnce(Self) -> R) -> R {
        f(self)
    }
}
impl<T> Pipe for T {}

// ---------------------------------------------------------------- hostile input

/// A minimal valid 16-bit mono WAV.
fn tiny_wav(frames: usize) -> Vec<u8> {
    let data_len = (frames * 2) as u32;
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&44100u32.to_le_bytes());
    b.extend_from_slice(&88200u32.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        b.extend_from_slice(&(((i as f32 * 0.05).sin() * 8000.0) as i16).to_le_bytes());
    }
    b
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Decode a file in every way the app does. Must return (Ok or Err) without panicking or hanging.
fn attack(path: &Path, what: &str) {
    let p = path.to_path_buf();
    within(20, what, move || {
        let _ = inspect(&p);
        let _ = decode_file(&p);
        if let Ok(mut sd) = StreamDecoder::open(&p) {
            let mut out = Vec::new();
            for _ in 0..50 {
                match sd.next_block(&mut out) {
                    Ok(true) => out.clear(),
                    _ => break,
                }
            }
            let _ = sd.seek(0.5);
            let _ = sd.seek(f64::NAN);
            let _ = sd.seek(1e300);
        }
    });
}

#[test]
fn degenerate_paths_are_refused_cleanly() {
    let dir = work_dir("degenerate");
    // empty file
    let empty = dir.join("empty.mp3");
    std::fs::write(&empty, b"").unwrap();
    assert!(matches!(decode_file(&empty), Err(DecodeError::Unsupported(m)) if m.contains("empty")));
    // a directory
    assert!(matches!(
        decode_file(&dir),
        Err(DecodeError::Unsupported(_)) | Err(DecodeError::Io(_))
    ));
    // missing file
    assert!(decode_file(&dir.join("nope.wav")).is_err());
    // not audio at all
    let txt = dir.join("notes.mp3");
    std::fs::write(
        &txt,
        b"this is a text file pretending to be music, with no audio in it at all",
    )
    .unwrap();
    let e = decode_file(&txt).unwrap_err().to_string();
    assert!(
        e.contains("not a recognised audio format") || e.contains("unsupported"),
        "{e}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_is_named_for_what_it_really_is_when_it_cannot_be_read() {
    assert_eq!(sniff_container(b"\x1A\x45\xDF\xA3\x9F\x42\x86\x81\x01\x42\xF7\x81\x01\x42\xF2\x81\x04\x42\xF3\x81\x08\x42\x82\x84webm"), Some("WebM"));
    assert_eq!(
        sniff_container(b"\x1A\x45\xDF\xA3\x9F\x42\x86\x81\x01matroska"),
        Some("Matroska")
    );
    assert_eq!(sniff_container(b"RIFF\0\0\0\0WAVEfmt "), Some("WAV"));
    assert_eq!(sniff_container(b"FORM\0\0\0\0AIFFCOMM"), Some("AIFF"));
    assert_eq!(sniff_container(b"fLaC\0\0\0\x22"), Some("FLAC"));
    assert_eq!(sniff_container(b"OggS\0\x02"), Some("Ogg"));
    assert_eq!(sniff_container(b"\0\0\0\x20ftypM4A "), Some("MP4 / M4A"));
    assert_eq!(sniff_container(b"ID3\x04\0\0"), Some("MP3 / MPEG audio"));
    assert_eq!(
        sniff_container(&[0xFF, 0xFB, 0x90, 0x00]),
        Some("MP3 / MPEG audio")
    );
    assert_eq!(
        sniff_container(&[0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0, 0]),
        Some("Windows Media (WMA/ASF)")
    );
    assert_eq!(sniff_container(b"just text"), None);
    assert_eq!(sniff_container(b""), None);
}

#[test]
fn damaged_and_random_files_never_panic_or_hang() {
    let dir = work_dir("fuzz");
    let valid = tiny_wav(20_000);
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let magics: &[&[u8]] = &[
        b"RIFF\0\0\0\0WAVE",
        b"FORM\0\0\0\0AIFF",
        b"fLaC",
        b"OggS\0\x02",
        b"\x1A\x45\xDF\xA3",
        b"\0\0\0\x18ftypisom",
        b"caff\0\x01",
        b"ID3\x03\0\0",
        &[0xFF, 0xFB, 0x90, 0x00],
        b"\x30\x26\xB2\x75\x8E\x66\xCF\x11",
        b"OpusHead",
        b"\0\0\0\0",
    ];
    let mut n = 0;

    // random bytes behind every kind of header
    for magic in magics {
        for len in [0usize, 7, 64, 700, 20_000] {
            let mut data = magic.to_vec();
            while data.len() < len.max(magic.len()) {
                data.push((rng.next() >> 24) as u8);
            }
            let p = dir.join(format!("junk_{n}.mp3"));
            std::fs::write(&p, &data).unwrap();
            attack(&p, &format!("random bytes behind {magic:?}, {len} long"));
            n += 1;
        }
    }

    // a valid WAV, truncated at many points
    for cut in [1usize, 4, 11, 12, 20, 35, 43, 44, 45, 100, 5000, 39_999] {
        let p = dir.join(format!("trunc_{cut}.wav"));
        std::fs::write(&p, &valid[..cut.min(valid.len())]).unwrap();
        attack(&p, &format!("WAV cut at {cut}"));
    }

    // a valid WAV with random bytes flipped (header and body)
    for round in 0..120 {
        let mut d = valid.clone();
        for _ in 0..(1 + round % 12) {
            let at = (rng.next() % d.len() as u64) as usize;
            d[at] = (rng.next() >> 16) as u8;
        }
        let p = dir.join(format!("flip_{round}.wav"));
        std::fs::write(&p, &d).unwrap();
        attack(&p, &format!("WAV with flipped bytes, round {round}"));
    }

    // headers that claim absurd sizes with almost no data behind them
    let mut huge = tiny_wav(10);
    huge[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    let data_at = huge.windows(4).position(|w| w == b"data").unwrap();
    huge[data_at + 4..data_at + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    let p = dir.join("huge_claim.wav");
    std::fs::write(&p, &huge).unwrap();
    attack(&p, "WAV that claims 4 GB of data");

    let mut absurd_rate = tiny_wav(1000);
    absurd_rate[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
    let p = dir.join("absurd_rate.wav");
    std::fs::write(&p, &absurd_rate).unwrap();
    attack(&p, "WAV with an absurd sample rate");
    assert!(
        decode_file(&p).is_err(),
        "a 4-billion-Hz file must be refused"
    );

    // an MP4 box that claims to be enormous
    let mut mp4 = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2".to_vec();
    mp4.extend_from_slice(&u32::MAX.to_be_bytes());
    mp4.extend_from_slice(b"moov");
    mp4.extend_from_slice(&[0u8; 64]);
    let p = dir.join("big_box.m4a");
    std::fs::write(&p, &mp4).unwrap();
    attack(&p, "MP4 with an enormous box");

    // an EBML (WebM) element that claims to be enormous
    let mut ebml = vec![
        0x1A, 0x45, 0xDF, 0xA3, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    ];
    ebml.extend_from_slice(&[
        0x42, 0x86, 0x81, 0x01, 0x42, 0x82, 0x84, b'w', b'e', b'b', b'm',
    ]);
    ebml.extend_from_slice(&[
        0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    ]);
    let p = dir.join("big_ebml.webm");
    std::fs::write(&p, &ebml).unwrap();
    attack(&p, "WebM with enormous elements");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn damaged_copies_of_real_encoded_files_never_panic_or_hang() {
    let Some(ff) = ffmpeg() else {
        eprintln!("SKIPPED: ffmpeg not found");
        return;
    };
    let dir = work_dir("fuzz_real");
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    for c in CASES.iter().filter(|c| {
        [
            "flac",
            "mp3",
            "aac_m4a",
            "vorbis_ogg",
            "opus_webm",
            "opus_ogg",
            "flac_mkv",
            "alac_m4a",
            "aiff",
        ]
        .contains(&c.name)
    }) {
        let Some(path) = make(&ff, &dir, c) else {
            continue;
        };
        let bytes = std::fs::read(&path).unwrap();
        for round in 0..60 {
            let mut d = bytes.clone();
            match round % 3 {
                0 => d.truncate((rng.next() % d.len() as u64) as usize + 1),
                1 => {
                    for _ in 0..(1 + round % 8) {
                        let at = (rng.next() % d.len() as u64) as usize;
                        d[at] = (rng.next() >> 16) as u8;
                    }
                }
                _ => {
                    let a = (rng.next() % d.len() as u64) as usize;
                    let len = ((rng.next() % 400) as usize).min(d.len() - a);
                    for b in &mut d[a..a + len] {
                        *b = 0xFF;
                    }
                }
            }
            let p = dir.join(format!("{}_{round}.{}", c.name, c.ext));
            std::fs::write(&p, &d).unwrap();
            attack(&p, &format!("{} damaged, round {round}", c.name));
            let _ = std::fs::remove_file(&p);
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
