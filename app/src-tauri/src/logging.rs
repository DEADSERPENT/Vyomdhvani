//! Rotating diagnostic log plus a panic hook. Nothing private is ever written: file paths and
//! user directories are redacted, and audio file names never reach the log (blueprint section 12).
//! The log stays on this machine; nothing is uploaded.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const MAX_BYTES: u64 = 1_000_000;
const KEEP: usize = 3;

static LOG: OnceLock<Mutex<Option<File>>> = OnceLock::new();
static DIR: OnceLock<PathBuf> = OnceLock::new();

/// True when `chars[from..to]` ends in a file name with a short extension (e.g. `Song.flac`).
fn ends_with_extension(chars: &[char], from: usize, to: usize) -> bool {
    let seg: String = chars[from..to].iter().collect();
    let name = seg.rsplit(['\\', '/']).next().unwrap_or("");
    match name.rfind('.') {
        Some(dot) => {
            let ext = &name[dot + 1..];
            (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric())
        }
        None => false,
    }
}

/// Replace Windows paths (drive-letter and UNC) with `<path>`.
///
/// A path ends at a quote or bracket, or right after a file name with an extension (so
/// `C:\a b\Song.flac: not found` keeps its message). If neither is found the rest of the line is
/// redacted: over-redacting is the safe failure for privacy.
pub fn scrub(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let drive = i + 2 < chars.len()
            && chars[i].is_ascii_alphabetic()
            && chars[i + 1] == ':'
            && (chars[i + 2] == '\\' || chars[i + 2] == '/');
        let unc = i + 2 < chars.len()
            && chars[i] == '\\'
            && chars[i + 1] == '\\'
            && chars[i + 2] != '.'
            && chars[i + 2] != '?';
        let boundary_ok = i == 0 || !chars[i - 1].is_alphanumeric();
        if (drive || unc) && boundary_ok {
            let mut j = i;
            while j < chars.len() {
                let c = chars[j];
                if matches!(
                    c,
                    '"' | '\'' | '<' | '>' | '|' | '\n' | '\r' | '\t' | ')' | ']' | '}'
                ) {
                    break;
                }
                let next_is_space = j + 1 >= chars.len() || chars[j + 1].is_whitespace();
                if (c.is_whitespace() || (matches!(c, ':' | ',' | ';') && next_is_space))
                    && ends_with_extension(&chars, i, j)
                {
                    break;
                }
                j += 1;
            }
            out.push_str("<path>");
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn rotate(dir: &Path, name: &str) {
    let path = dir.join(name);
    if fs::metadata(&path).map(|m| m.len()).unwrap_or(0) < MAX_BYTES {
        return;
    }
    for n in (1..KEEP).rev() {
        let from = dir.join(format!("{name}.{n}"));
        let to = dir.join(format!("{name}.{}", n + 1));
        let _ = fs::remove_file(&to);
        let _ = fs::rename(&from, &to);
    }
    let _ = fs::rename(&path, dir.join(format!("{name}.1")));
    let _ = fs::remove_file(dir.join(format!("{name}.{}", KEEP + 1)));
}

fn stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (d, s) = (secs / 86_400, secs % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = d as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let (y, doy) = (yoe + era * 400, doe - (365 * yoe + yoe / 4 - yoe / 100));
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}Z",
        s / 3600,
        (s % 3600) / 60,
        s % 60
    )
}

/// Append one scrubbed line. Never panics and never blocks the caller for long.
pub fn log(line: &str) {
    let Some(m) = LOG.get() else { return };
    if let Ok(mut guard) = m.lock() {
        if let Some(f) = guard.as_mut() {
            let _ = writeln!(f, "{} {}", stamp(), scrub(line).replace('\n', " | "));
        }
    }
}

/// The most recent lines of the log (already scrubbed when written, scrubbed again on the way out).
pub fn tail(n: usize) -> Vec<String> {
    let Some(d) = DIR.get() else {
        return Vec::new();
    };
    let Ok(text) = fs::read_to_string(d.join("vyomdhvani.log")) else {
        return Vec::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..]
        .iter()
        .map(|l| scrub(l))
        .collect()
}

pub fn dir() -> Option<&'static Path> {
    DIR.get().map(PathBuf::as_path)
}

/// Open the log in `dir`, rotate if needed, record start-up facts and install the panic hook.
pub fn init(dir: PathBuf) {
    let _ = fs::create_dir_all(&dir);
    rotate(&dir, "vyomdhvani.log");
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("vyomdhvani.log"))
        .ok();
    let _ = DIR.set(dir);
    let _ = LOG.set(Mutex::new(file));

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_else(|| "unknown".into());
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(non-string panic)".into());
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_string();
        log(&format!(
            "PANIC in thread '{thread}' at {location}: {message}"
        ));
        log(&format!(
            "backtrace: {}",
            std::backtrace::Backtrace::force_capture()
        ));
        default_hook(info);
    }));
    log(&format!(
        "Vyomdhvani {} starting (Deadserpent Studios)",
        env!("CARGO_PKG_VERSION")
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_redacts_paths_and_keeps_the_rest() {
        let cases = [
            (
                r"could not open C:\Users\Alice\Music\Secret Song.flac: not found",
                "could not open <path>: not found",
            ),
            (
                r#"error: "E:\Projects\x\y.wav" is damaged"#,
                r#"error: "<path>" is damaged"#,
            ),
            (
                r"share \\server\share\album\track.mp3 failed",
                "share <path> failed",
            ),
            (
                "fwd slashes D:/audio/take 1.wav oops",
                "fwd slashes <path> oops",
            ),
            (
                "no paths here: 48000 Hz, 6 ch",
                "no paths here: 48000 Hz, 6 ch",
            ),
            ("ratio a:b and x:y stay", "ratio a:b and x:y stay"),
            (
                "device {0.0.0.00000000}.{abc} is fine",
                "device {0.0.0.00000000}.{abc} is fine",
            ),
            (
                r"unrecognised tail C:\Users\Bob\Private Folder\notes and more",
                "unrecognised tail <path>",
            ),
        ];
        for (input, want) in cases {
            let got = scrub(input);
            for secret in [
                "Alice", "Secret", "Projects", "Bob", "Private", "server", "album",
            ] {
                assert!(!got.contains(secret), "leaked {secret:?}: {got}");
            }
            assert_eq!(got, want);
        }
    }

    #[test]
    fn stamp_is_a_plausible_utc_timestamp() {
        let s = stamp();
        assert_eq!(s.len(), 20);
        assert!(s.starts_with("20") && s.ends_with('Z'), "{s}");
    }

    #[test]
    fn rotation_keeps_a_bounded_number_of_files() {
        let mut d = std::env::temp_dir();
        d.push(format!("vyom_log_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        for round in 0..6 {
            fs::write(d.join("t.log"), vec![b'x'; (MAX_BYTES + 10) as usize]).unwrap();
            rotate(&d, "t.log");
            assert!(
                !d.join("t.log").exists(),
                "round {round}: active log should have been rotated away"
            );
        }
        let n = fs::read_dir(&d).unwrap().count();
        assert!(n <= KEEP, "{n} rotated files kept, limit {KEEP}");
        let _ = fs::remove_dir_all(d);
    }
}
