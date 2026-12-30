//! The diagnostics report: what a person would paste into a bug report, built so that nothing private is in it.
//! File paths, folder names and audio file names are redacted (the same scrubbing the log uses), device identifiers
//! are left out, and nothing is sent anywhere: the report is shown in the app and copied only when the user asks.

use crate::logging::scrub;
use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EngineSnapshot {
    pub state: String,
    pub underruns: u64,
    pub buffered_ms: f64,
    pub latency_frames: usize,
    pub stream: Option<String>,
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsReport {
    pub app_version: String,
    pub os: String,
    pub arch: String,
    pub cpu_threads: usize,
    /// Names of the output endpoints (no ids).
    pub devices: Vec<String>,
    pub engine: Option<EngineSnapshot>,
    pub log_lines: Vec<String>,
}

pub const MAX_LOG_LINES: usize = 80;
const MAX_LINE_CHARS: usize = 400;

impl DiagnosticsReport {
    /// Redact every free-text field. Idempotent.
    pub fn redacted(mut self) -> Self {
        let clean = |s: &str| -> String { scrub(s).chars().take(MAX_LINE_CHARS).collect() };
        self.os = clean(&self.os);
        self.devices = self.devices.iter().map(|d| clean(d)).collect();
        if let Some(e) = self.engine.as_mut() {
            e.stream = e.stream.as_deref().map(clean);
            e.error = e.error.as_deref().map(clean);
        }
        let skip = self.log_lines.len().saturating_sub(MAX_LOG_LINES);
        self.log_lines = self.log_lines.iter().skip(skip).map(|l| clean(l)).collect();
        self
    }

    /// The plain-text form, used to check redaction in tests. The text that is copied is built in the frontend
    /// (`frontend/src/lib/diagnostics.ts`) from the same fields.
    #[cfg(test)]
    pub fn to_text(&self) -> String {
        let mut t = String::new();
        t.push_str(&format!(
            "Vyomdhvani {}\nWindows: {}\nArchitecture: {}, {} threads\n",
            self.app_version, self.os, self.arch, self.cpu_threads
        ));
        t.push_str(&format!(
            "Output devices: {}\n",
            if self.devices.is_empty() {
                "none".into()
            } else {
                self.devices.join("; ")
            }
        ));
        match &self.engine {
            Some(e) => t.push_str(&format!(
                "Engine: {}, underruns {}, buffer {:.0} ms, latency {} frames{}{}\n",
                e.state,
                e.underruns,
                e.buffered_ms,
                e.latency_frames,
                e.stream
                    .as_ref()
                    .map(|s| format!(", {s}"))
                    .unwrap_or_default(),
                e.error
                    .as_ref()
                    .map(|s| format!(", error: {s}"))
                    .unwrap_or_default()
            )),
            None => t.push_str("Engine: no track loaded\n"),
        }
        t.push_str("\nRecent log:\n");
        for l in &self.log_lines {
            t.push_str(l);
            t.push('\n');
        }
        t
    }
}

/// Windows version as `cmd /c ver` reports it, e.g. `Microsoft Windows [Version 10.0.26300.1]`.
pub fn windows_version() -> String {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Ok(o) = std::process::Command::new(crate::guard::system_program("cmd.exe"))
            .args(["/C", "ver"])
            .creation_flags(0x0800_0000)
            .output()
        {
            let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    std::env::consts::OS.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> DiagnosticsReport {
        DiagnosticsReport {
            app_version: "0.1.0".into(),
            os: "Microsoft Windows [Version 10.0.26300.1]".into(),
            arch: "x86_64".into(),
            cpu_threads: 16,
            devices: vec!["Speakers (Realtek(R) Audio)".into()],
            engine: Some(EngineSnapshot {
                state: "playing".into(),
                underruns: 0,
                buffered_ms: 490.0,
                latency_frames: 215,
                stream: Some(r"Speakers | opened C:\Users\Alice\Music\Secret Song.flac".into()),
                error: Some(r"could not read D:\Private\notes.wav: denied".into()),
            }),
            log_lines: (0..200)
                .map(|i| format!("line {i} loaded C:\\Users\\Alice\\Music\\Track {i}.mp3 ok"))
                .collect(),
        }
    }

    #[test]
    fn nothing_private_survives_redaction() {
        let r = sample().redacted();
        let text = r.to_text();
        for secret in ["Alice", "Secret", "Private", "notes.wav", "Track 1"] {
            assert!(!text.contains(secret), "leaked {secret:?}:\n{text}");
        }
        assert!(text.contains("<path>"));
        assert!(
            text.contains("Realtek"),
            "device names are kept: they are what a bug report needs"
        );
        assert!(text.contains("Engine: playing, underruns 0, buffer 490 ms"));
    }

    #[test]
    fn the_log_is_trimmed_to_the_most_recent_lines_and_long_lines_are_cut() {
        let mut r = sample();
        r.log_lines.push("x".repeat(5000));
        let r = r.redacted();
        assert_eq!(r.log_lines.len(), MAX_LOG_LINES);
        assert!(r.log_lines.last().unwrap().chars().count() <= 400);
        assert!(
            r.log_lines[0].starts_with("line 12"),
            "the oldest lines are the ones dropped: {}",
            r.log_lines[0]
        );
    }

    #[test]
    fn redaction_is_idempotent_and_handles_an_empty_report() {
        let once = sample().redacted();
        assert_eq!(once.clone().redacted(), once);
        let empty = DiagnosticsReport {
            app_version: "0.1.0".into(),
            os: "Windows".into(),
            arch: "x86_64".into(),
            cpu_threads: 1,
            devices: vec![],
            engine: None,
            log_lines: vec![],
        };
        let t = empty.redacted().to_text();
        assert!(t.contains("Output devices: none") && t.contains("no track loaded"));
    }

    #[test]
    fn the_windows_version_is_not_empty() {
        assert!(!windows_version().is_empty());
    }
}
