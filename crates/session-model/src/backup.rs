//! Versioned backups of a session (SYS-04) and session templates (ENG-17).
//!
//! A backup is a full copy of the session, kept under the project's id with an increasing version number, so a project's
//! history can be listed and any version restored as a complete working session. An identical copy is not stored twice (the playback position is not counted as a difference), and
//! only the newest [`DEFAULT_KEEP`] versions of a project are kept.
//!
//! A template is a session with its content taken out (media, clips, automation, markers, the playback queue) and its
//! structure and settings kept (tracks, routing, tempo, the playback mode, processing, speaker array and HRTF choice). A new
//! project made from it gets a fresh identity.

use crate::{validate, Session};
use std::path::{Path, PathBuf};

pub const DEFAULT_KEEP: usize = 20;
pub const TEMPLATE_EXTENSION: &str = "vydtemplate";

fn safe_component(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
        && !s.starts_with('.')
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupInfo {
    pub project: String,
    /// The session's name when the backup was made.
    pub name: String,
    /// Version number within the project, starting at 1.
    pub version: u64,
    /// Unix seconds.
    pub created: u64,
    pub path: PathBuf,
    pub bytes: u64,
}

pub struct Backups {
    dir: PathBuf,
    keep: usize,
}

impl Backups {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            keep: DEFAULT_KEEP,
        }
    }

    pub fn with_keep(mut self, keep: usize) -> Self {
        self.keep = keep.max(1);
        self
    }

    fn project_dir(&self, project: &str) -> PathBuf {
        self.dir.join(project)
    }

    /// Backup files of a project, oldest first, as (version, created, path).
    fn files(&self, project: &str) -> Vec<(u64, u64, PathBuf)> {
        let mut v: Vec<(u64, u64, PathBuf)> = std::fs::read_dir(self.project_dir(project))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let rest = name.strip_prefix("backup-")?.strip_suffix(".vydsession")?;
                let (ver, secs) = rest.split_once('-')?;
                Some((ver.parse().ok()?, secs.parse().ok()?, e.path()))
            })
            .collect();
        v.sort();
        v
    }

    fn info(project: &str, version: u64, created: u64, path: PathBuf) -> Option<BackupInfo> {
        let s = crate::load(&path).ok()?;
        let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Some(BackupInfo {
            project: project.into(),
            name: s.name,
            version,
            created,
            path,
            bytes,
        })
    }

    /// Back up a session. Returns the new backup, or None when the newest backup of this project is already identical.
    pub fn create(&self, s: &Session) -> Result<Option<BackupInfo>, String> {
        if !safe_component(&s.id) {
            return Err(
                "a session needs an id made of letters, digits, '.', '_' or '-' to be backed up"
                    .into(),
            );
        }
        crate::to_text(s)?;
        let files = self.files(&s.id);
        // where playback happens to be is not a change worth a version
        let same = |a: &Session, b: &Session| {
            let (mut a, mut b) = (a.clone(), b.clone());
            a.playback.position_secs = 0.0;
            b.playback.position_secs = 0.0;
            a == b
        };
        if let Some((_, _, newest)) = files.last() {
            if crate::load(newest).is_ok_and(|n| same(&n, s)) {
                return Ok(None);
            }
        }
        std::fs::create_dir_all(self.project_dir(&s.id))
            .map_err(|e| format!("cannot create the backup folder: {e}"))?;
        let version = files.last().map_or(1, |(v, _, _)| v + 1);
        let created = now_secs();
        let path = self
            .project_dir(&s.id)
            .join(format!("backup-{version:06}-{created}.vydsession"));
        crate::save(&path, s)?;
        self.prune(&s.id);
        Ok(Self::info(&s.id, version, created, path))
    }

    /// The backups of one project, or of all projects, newest first. A damaged file is left out.
    pub fn list(&self, project: Option<&str>) -> Vec<BackupInfo> {
        let projects: Vec<String> = match project {
            Some(p) if safe_component(p) => vec![p.to_string()],
            Some(_) => return Vec::new(),
            None => std::fs::read_dir(&self.dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| safe_component(n))
                .collect(),
        };
        let mut all: Vec<BackupInfo> = projects
            .iter()
            .flat_map(|p| {
                self.files(p)
                    .into_iter()
                    .filter_map(|(v, c, path)| Self::info(p, v, c, path))
            })
            .collect();
        all.sort_by(|a, b| {
            b.created
                .cmp(&a.created)
                .then(b.version.cmp(&a.version))
                .then(a.project.cmp(&b.project))
        });
        all
    }

    /// Read a backup back as a complete, validated session. The path must be inside the backup folder.
    pub fn restore(&self, path: &Path) -> Result<Session, String> {
        self.inside(path)?;
        crate::load(path)
    }

    pub fn delete(&self, path: &Path) -> Result<(), String> {
        self.inside(path)?;
        std::fs::remove_file(path).map_err(|e| format!("cannot delete the backup: {e}"))
    }

    fn inside(&self, path: &Path) -> Result<(), String> {
        let root = self
            .dir
            .canonicalize()
            .map_err(|_| "there are no backups".to_string())?;
        let p = path
            .canonicalize()
            .map_err(|_| "that backup is not there".to_string())?;
        if p.starts_with(&root) && p.extension().is_some_and(|e| e == "vydsession") {
            Ok(())
        } else {
            Err("that file is not one of the backups".into())
        }
    }

    fn prune(&self, project: &str) {
        let files = self.files(project);
        for (_, _, old) in files.iter().take(files.len().saturating_sub(self.keep)) {
            let _ = std::fs::remove_file(old);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateInfo {
    pub name: String,
    pub path: PathBuf,
    /// Unix seconds the template was last written.
    pub modified: u64,
    pub tracks: usize,
}

pub struct Templates {
    dir: PathBuf,
}

/// A template name becomes a file name, so it is limited to letters, digits, spaces, '.', '_' and '-'.
fn template_name_ok(n: &str) -> bool {
    let t = n.trim();
    !t.is_empty()
        && t.chars().count() <= 64
        && t == n
        && !t.starts_with('.')
        && t.chars()
            .all(|c| c.is_alphanumeric() || c == ' ' || c == '.' || c == '_' || c == '-')
}

/// The session with its content removed and its structure and settings kept.
pub fn strip_to_template(s: &Session, name: &str) -> Session {
    let mut t = s.clone();
    t.name = name.to_string();
    t.notes.clear();
    t.media.clear();
    t.automation.clear();
    t.markers.clear();
    for tr in &mut t.tracks {
        tr.clips.clear();
        tr.strip.rack.iter_mut().for_each(|x| x.media = None);
    }
    for c in t.scenes.iter_mut().flat_map(|x| &mut x.channels) {
        c.strip.rack.iter_mut().for_each(|x| x.media = None);
    }
    t.playback.queue.clear();
    t.playback.queue_index = -1;
    t.playback.position_secs = 0.0;
    t
}

/// A new project from a template: same structure and settings, a new identity, and a name of its own.
pub fn new_from_template(template: &Session, name: &str, id: &str, saved_with: &str) -> Session {
    let mut s = strip_to_template(template, name);
    s.id = id.to_string();
    s.saved_with = saved_with.to_string();
    s
}

impl Templates {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn file(&self, name: &str) -> Result<PathBuf, String> {
        if !template_name_ok(name) {
            return Err("a template name can use letters, digits, spaces, '.', '_' and '-', up to 64 characters".into());
        }
        Ok(self.dir.join(format!("{name}.{TEMPLATE_EXTENSION}")))
    }

    /// Save `s` as a template called `name`. An existing template of that name is only replaced when `overwrite` is set.
    pub fn save(&self, name: &str, s: &Session, overwrite: bool) -> Result<TemplateInfo, String> {
        let path = self.file(name)?;
        if path.exists() && !overwrite {
            return Err(format!("a template called {name} already exists"));
        }
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("cannot create the templates folder: {e}"))?;
        let t = strip_to_template(s, name);
        validate(&t)?;
        crate::save(&path, &t)?;
        Ok(TemplateInfo {
            name: name.into(),
            path,
            modified: now_secs(),
            tracks: t.tracks.len(),
        })
    }

    pub fn load(&self, name: &str) -> Result<Session, String> {
        let path = self.file(name)?;
        crate::load(&path).map_err(|e| format!("template {name}: {e}"))
    }

    pub fn list(&self) -> Vec<TemplateInfo> {
        let mut v: Vec<TemplateInfo> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if p.extension()? != TEMPLATE_EXTENSION {
                    return None;
                }
                let name = p.file_stem()?.to_string_lossy().to_string();
                let s = crate::load(&p).ok()?;
                let modified = e
                    .metadata()
                    .ok()?
                    .modified()
                    .ok()?
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()?
                    .as_secs();
                Some(TemplateInfo {
                    name,
                    path: p,
                    modified,
                    tracks: s.tracks.len(),
                })
            })
            .collect();
        v.sort_by_key(|a| a.name.to_lowercase());
        v
    }

    pub fn delete(&self, name: &str) -> Result<(), String> {
        let path = self.file(name)?;
        std::fs::remove_file(&path).map_err(|e| format!("cannot delete the template: {e}"))
    }
}
