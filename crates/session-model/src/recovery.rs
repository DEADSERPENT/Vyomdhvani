//! Autosave and crash recovery (SYS-02, SYS-03, gate RG-08).
//!
//! While a project is open the application keeps a marker file in the recovery folder and writes numbered autosaves beside
//! it, keeping the newest few. A clean close removes both. If the next start finds a marker, the last run did not close
//! cleanly, and [`Recovery::find`] returns the newest autosave that still reads back as a valid session; a damaged one is
//! skipped in favour of the one before it. Autosaves are written with the same atomic save as a normal save, so a crash in
//! the middle of one leaves the previous autosave intact.
//!
//! What is recovered is the session as of the last autosave. The undo history is not kept.

use crate::Session;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How many autosave generations are kept.
pub const KEEP: usize = 3;
const MARKER: &str = "open.json";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Marker {
    pub pid: u32,
    /// The project id of the session that was open.
    pub project: String,
    /// Where the project lives on disk, or none if it was never saved.
    pub path: Option<String>,
    /// Unix seconds when the project was opened.
    pub started: u64,
}

#[derive(Debug)]
pub struct Recoverable {
    pub session: Session,
    pub marker: Option<Marker>,
    /// Unix seconds when the autosave was written.
    pub saved_at: u64,
    /// Newer autosaves that could not be read and were passed over.
    pub skipped: usize,
}

pub struct Recovery {
    dir: PathBuf,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Recovery {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn marker_path(&self) -> PathBuf {
        self.dir.join(MARKER)
    }

    /// Autosave files, oldest first, as (sequence number, path).
    fn generations(&self) -> Vec<(u64, PathBuf)> {
        let mut v: Vec<(u64, PathBuf)> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let n = name
                    .strip_prefix("autosave-")?
                    .strip_suffix(".vydsession")?
                    .parse::<u64>()
                    .ok()?;
                Some((n, e.path()))
            })
            .collect();
        v.sort();
        v
    }

    /// Whether a previous run left a marker behind, which means it did not close cleanly.
    pub fn was_interrupted(&self) -> bool {
        self.marker_path().is_file()
    }

    /// Look for work to recover. Call this at start-up, before `begin`. Returns the newest autosave that reads back valid.
    pub fn find(&self) -> Result<Option<Recoverable>, String> {
        if !self.was_interrupted() {
            return Ok(None);
        }
        let marker = std::fs::read_to_string(self.marker_path())
            .ok()
            .and_then(|t| serde_json::from_str::<Marker>(&t).ok());
        let mut skipped = 0;
        for (_, path) in self.generations().into_iter().rev() {
            match crate::load(&path) {
                Ok(session) => {
                    let saved_at = std::fs::metadata(&path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_secs());
                    return Ok(Some(Recoverable {
                        session,
                        marker,
                        saved_at,
                        skipped,
                    }));
                }
                Err(_) => skipped += 1,
            }
        }
        Ok(None)
    }

    /// A project has been opened or created: note it, so an unclean exit is noticed. Leaves existing autosaves alone;
    /// decide about them with `find` and `end` first.
    pub fn begin(&self, project: &str, path: Option<&str>) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("cannot create the recovery folder: {e}"))?;
        let m = Marker {
            pid: std::process::id(),
            project: project.into(),
            path: path.map(str::to_string),
            started: now_secs(),
        };
        let text = serde_json::to_string(&m).map_err(|e| e.to_string())?;
        write_atomic(&self.marker_path(), text.as_bytes())
    }

    /// Write the next autosave generation and drop the oldest beyond [`KEEP`]. Returns the file written.
    pub fn autosave(&self, s: &Session) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("cannot create the recovery folder: {e}"))?;
        let next = self.generations().last().map_or(1, |(n, _)| n + 1);
        let path = self.dir.join(format!("autosave-{next:010}.vydsession"));
        crate::save(&path, s)?;
        let all = self.generations();
        for (_, old) in all.iter().take(all.len().saturating_sub(KEEP)) {
            let _ = std::fs::remove_file(old);
        }
        Ok(path)
    }

    /// The project closed cleanly, or the recovered work was dealt with: remove the marker and every autosave.
    pub fn end(&self) {
        let _ = std::fs::remove_file(self.marker_path());
        self.clear_autosaves();
    }

    /// Remove the autosaves but keep the marker of the run in progress.
    pub fn clear_autosaves(&self) {
        for (_, p) in self.generations() {
            let _ = std::fs::remove_file(p);
        }
        // a temporary file left by a write that never finished
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().ends_with(".part") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".part");
    let tmp = PathBuf::from(tmp);
    let r = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    r.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("cannot write {}: {e}", path.display())
    })
}

/// Decides when the next autosave is due. Pure arithmetic on a caller-supplied clock, so it is easy to test.
/// An autosave is due when something changed since the last one and at least `interval_ms` have passed.
pub struct Scheduler {
    interval_ms: u64,
    last_ms: Option<u64>,
    saved_state: Option<u64>,
}

impl Scheduler {
    pub fn new(interval_ms: u64) -> Self {
        Self {
            interval_ms,
            last_ms: None,
            saved_state: None,
        }
    }

    /// `state` identifies the current content (a hash or a counter); equal states are the same content.
    pub fn due(&self, now_ms: u64, state: u64) -> bool {
        if self.saved_state == Some(state) {
            return false;
        }
        self.last_ms
            .is_none_or(|t| now_ms.saturating_sub(t) >= self.interval_ms)
    }

    /// Record that the autosave of `state` was written at `now_ms`.
    pub fn done(&mut self, now_ms: u64, state: u64) {
        self.last_ms = Some(now_ms);
        self.saved_state = Some(state);
    }
}
