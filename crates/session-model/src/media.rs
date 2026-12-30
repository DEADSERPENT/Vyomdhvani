//! Media management (SYS-05, ENG-27): which files a session depends on, whether they are there, finding and relinking the ones
//! that moved, and consolidating a project so it can be carried to another machine.
//!
//! A media reference holds the absolute path where the file was last found and a path relative to the session file. A moved
//! project folder still finds its media through the relative path; a moved file is found again by name and fingerprint.
//! A fingerprint is the file size plus a hash of its first, middle and last 64 KiB, so confirming a file is the same audio
//! does not mean reading all of it.

use crate::{Command, Playback, Session};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

const SAMPLE: u64 = 64 * 1024;
const MAX_DEPTH: usize = 12;
const MAX_FILES_SEEN: usize = 500_000;

fn fnv(h: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *h ^= *b as u64;
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

/// `fnv1a:<size>:<hash>` of the size and of the first, middle and last 64 KiB.
pub fn fingerprint(path: &Path) -> std::io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    fnv(&mut h, &size.to_le_bytes());
    let mut buf = vec![0u8; SAMPLE as usize];
    let starts: Vec<u64> = if size <= 3 * SAMPLE {
        vec![0]
    } else {
        vec![0, (size - SAMPLE) / 2, size - SAMPLE]
    };
    for start in starts {
        f.seek(SeekFrom::Start(start))?;
        let want = SAMPLE.min(size - start) as usize;
        f.read_exact(&mut buf[..want])?;
        fnv(&mut h, &buf[..want]);
    }
    Ok(format!("fnv1a:{size}:{h:016x}"))
}

fn size_of_fingerprint(fp: &str) -> Option<u64> {
    fp.strip_prefix("fnv1a:")?.split(':').next()?.parse().ok()
}

/// `file` relative to `base` with forward slashes, when it lies inside `base`.
pub fn relative_to(file: &Path, base: &Path) -> Option<String> {
    let rel = file.strip_prefix(base).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| match c {
            Component::Normal(p) => Some(p.to_string_lossy().to_string()),
            _ => None,
        })
        .collect::<Option<_>>()?;
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// `base` joined with a stored relative path, refusing anything that could leave it: absolute paths, drive letters, `..`.
pub fn join_relative(base: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty()
        || rel.contains('\0')
        || rel.contains(':')
        || rel.starts_with('/')
        || rel.starts_with('\\')
    {
        return None;
    }
    let mut p = base.to_path_buf();
    for part in rel.split(['/', '\\']) {
        if part.is_empty() || part == "." || part == ".." {
            return None;
        }
        p.push(part);
    }
    Some(p)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// At its recorded absolute path.
    Found,
    /// Not at its absolute path, but found through the path relative to the session file.
    FoundRelative(PathBuf),
    /// There, but its fingerprint is not the recorded one: a different file under the same name.
    Changed(PathBuf),
    Missing,
}

/// Where each media file of the session stands. `base` is the folder of the session file, for relative paths.
pub fn check(s: &Session, base: Option<&Path>) -> Vec<(String, Status)> {
    s.media
        .iter()
        .map(|m| {
            if m.recipe.is_some() {
                return (m.id.clone(), Status::Found);
            }
            let found = if Path::new(&m.path).is_file() {
                Some((PathBuf::from(&m.path), false))
            } else {
                base.and_then(|b| m.relative.as_deref().and_then(|r| join_relative(b, r)))
                    .filter(|p| p.is_file())
                    .map(|p| (p, true))
            };
            let status = match found {
                None => Status::Missing,
                Some((p, via_relative)) => {
                    let same = m
                        .fingerprint
                        .as_deref()
                        .is_none_or(|fp| fingerprint(&p).is_ok_and(|now| now == fp));
                    if !same {
                        Status::Changed(p)
                    } else if via_relative {
                        Status::FoundRelative(p)
                    } else {
                        Status::Found
                    }
                }
            };
            (m.id.clone(), status)
        })
        .collect()
}

/// The command that points media `id` at `new_path`. A file that does not match the recorded fingerprint is refused unless
/// `force` is set (the user chose a different file on purpose). Undoable like any edit.
pub fn relink_command(
    s: &Session,
    id: &str,
    new_path: &Path,
    base: Option<&Path>,
    force: bool,
) -> Result<Command, String> {
    let m = s
        .media
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| format!("there is no media {id}"))?;
    if !new_path.is_file() {
        return Err(format!("{} is not a file", new_path.display()));
    }
    let fp =
        fingerprint(new_path).map_err(|e| format!("cannot read {}: {e}", new_path.display()))?;
    if !force && m.fingerprint.as_deref().is_some_and(|old| old != fp) {
        return Err(format!(
            "{} is not the same audio as the media {id} was made from",
            new_path.display()
        ));
    }
    let mut next = m.clone();
    next.path = new_path.display().to_string();
    next.relative = base.and_then(|b| relative_to(new_path, b));
    next.fingerprint = Some(fp);
    Ok(Command::SetMedia { media: next })
}

#[derive(Clone, Debug)]
pub struct Wanted {
    /// What the caller calls it: a media id, or a queue index.
    pub key: String,
    pub file_name: String,
    pub size: Option<u64>,
    pub fingerprint: Option<String>,
}

/// Look through `folders` (recursively, to a depth limit) for files with the wanted names. A wanted file with a fingerprint
/// is matched only by it; one with a size only needs that size; otherwise the name alone matches.
pub fn search(wanted: &[Wanted], folders: &[PathBuf]) -> HashMap<String, PathBuf> {
    let mut by_name: HashMap<String, Vec<&Wanted>> = HashMap::new();
    for w in wanted {
        by_name
            .entry(w.file_name.to_lowercase())
            .or_default()
            .push(w);
    }
    let mut found: HashMap<String, PathBuf> = HashMap::new();
    let mut seen = 0usize;
    let mut stack: Vec<(PathBuf, usize)> = folders.iter().rev().map(|f| (f.clone(), 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        if found.len() == wanted.len() {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut subdirs = Vec::new();
        for e in rd.flatten() {
            seen += 1;
            if seen > MAX_FILES_SEEN {
                return found;
            }
            let Ok(ft) = e.file_type() else { continue };
            let p = e.path();
            if ft.is_dir() {
                if depth < MAX_DEPTH {
                    subdirs.push((p, depth + 1));
                }
            } else if ft.is_file() {
                let Some(cands) = by_name.get(&e.file_name().to_string_lossy().to_lowercase())
                else {
                    continue;
                };
                let size = e.metadata().map(|m| m.len()).ok();
                let mut fp: Option<String> = None;
                for w in cands {
                    if found.contains_key(&w.key) {
                        continue;
                    }
                    let want_size = w
                        .size
                        .or_else(|| w.fingerprint.as_deref().and_then(size_of_fingerprint));
                    if want_size.is_some() && want_size != size {
                        continue;
                    }
                    if let Some(want) = &w.fingerprint {
                        if fp.get_or_insert_with(|| fingerprint(&p).unwrap_or_default()) != want {
                            continue;
                        }
                    }
                    found.insert(w.key.clone(), p.clone());
                }
            }
        }
        // folders in the order given, depth first
        stack.extend(subdirs.into_iter().rev());
    }
    found
}

/// Look for the session's missing media in `folders`. Returns one batch command that relinks everything that was found
/// (one undo step), or None when nothing was.
pub fn relink_missing(
    s: &Session,
    base: Option<&Path>,
    folders: &[PathBuf],
) -> Result<Option<Command>, String> {
    let wanted: Vec<Wanted> = check(s, base)
        .into_iter()
        .filter(|(_, st)| *st == Status::Missing)
        .filter_map(|(id, _)| {
            let m = s.media.iter().find(|m| m.id == id)?;
            let name = Path::new(&m.path)
                .file_name()?
                .to_string_lossy()
                .to_string();
            Some(Wanted {
                key: id,
                file_name: name,
                size: None,
                fingerprint: m.fingerprint.clone(),
            })
        })
        .collect();
    let found = search(&wanted, folders);
    let mut cmds = Vec::new();
    for m in &s.media {
        if let Some(p) = found.get(&m.id) {
            cmds.push(relink_command(s, &m.id, p, base, false)?);
        }
    }
    Ok(match cmds.len() {
        0 => None,
        1 => cmds.pop(),
        _ => Some(Command::Batch { commands: cmds }),
    })
}

/// The queue of a playback workspace with each file resolved: the absolute path if it is there, else through the stored
/// relative path under `base`. Returns the resolved queue and how many entries were still not found.
pub fn resolve_queue(p: &Playback, base: &Path) -> (Vec<String>, usize) {
    let mut missing = 0;
    let queue = p
        .queue
        .iter()
        .enumerate()
        .map(|(i, abs)| {
            if Path::new(abs).is_file() {
                return abs.clone();
            }
            if let Some(found) = p
                .queue_relative
                .get(i)
                .and_then(|r| r.as_deref())
                .and_then(|r| join_relative(base, r))
                .filter(|f| f.is_file())
            {
                return found.display().to_string();
            }
            missing += 1;
            abs.clone()
        })
        .collect();
    (queue, missing)
}

/// The relative paths to store beside a queue: only for files that lie inside `base`.
pub fn relative_queue(queue: &[String], base: &Path) -> Vec<Option<String>> {
    queue
        .iter()
        .map(|q| relative_to(Path::new(q), base))
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub copied: usize,
    pub already_there: usize,
    pub bytes: u64,
    /// Sources that could not be found, left as they were in the session.
    pub missing: Vec<String>,
}

fn unique_name(wanted: &str, taken: &mut Vec<String>) -> String {
    let (stem, ext) = match wanted.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (wanted.to_string(), String::new()),
    };
    let mut name = wanted.to_string();
    let mut n = 2;
    while taken.iter().any(|t| t.eq_ignore_ascii_case(&name)) {
        name = format!("{stem} ({n}){ext}");
        n += 1;
    }
    taken.push(name.clone());
    name
}

/// Copy `sources` into `dest_dir`, once each, giving different files with the same name different names. Every copy is
/// written to a temporary file, checked against the source by fingerprint, and renamed into place; a file already there with
/// the same fingerprint is not copied again. Returns where each source went.
fn collect(
    sources: &[PathBuf],
    dest_dir: &Path,
) -> Result<(HashMap<PathBuf, PathBuf>, Report), String> {
    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("cannot create {}: {e}", dest_dir.display()))?;
    let mut map: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut report = Report::default();
    let mut taken: Vec<String> = std::fs::read_dir(dest_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    // what is in the folder already, fingerprinted once, and added to as files are copied in
    let mut in_folder: Vec<(PathBuf, String)> = std::fs::read_dir(dest_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_none_or(|e| e != "part"))
        .filter_map(|p| fingerprint(&p).ok().map(|f| (p, f)))
        .collect();
    for src in sources {
        let key = src.canonicalize().unwrap_or_else(|_| src.clone());
        if map.contains_key(&key) {
            continue;
        }
        if !src.is_file() {
            report.missing.push(src.display().to_string());
            continue;
        }
        let fp = fingerprint(src).map_err(|e| format!("cannot read {}: {e}", src.display()))?;
        let file_name = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "media".into());
        // the same audio is already in the folder, under whatever name: use it
        if let Some((p, _)) = in_folder.iter().find(|(_, f)| *f == fp) {
            report.already_there += 1;
            map.insert(key, p.clone());
            continue;
        }
        let name = unique_name(&file_name, &mut taken);
        let dst = dest_dir.join(&name);
        let tmp = dest_dir.join(format!("{name}.part"));
        let r = std::fs::copy(src, &tmp)
            .map_err(|e| e.to_string())
            .and_then(|bytes| {
                if fingerprint(&tmp).map_err(|e| e.to_string())? != fp {
                    return Err("the copy does not match the original".to_string());
                }
                std::fs::rename(&tmp, &dst).map_err(|e| e.to_string())?;
                Ok(bytes)
            });
        match r {
            Ok(bytes) => {
                report.copied += 1;
                report.bytes += bytes;
                in_folder.push((dst.clone(), fp));
                map.insert(key, dst);
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("could not copy {}: {e}", src.display()));
            }
        }
    }
    Ok((map, report))
}

/// Make the project portable: copy every file it uses (the media pool and the playback queue) into `dest_dir/Media`, save a
/// session file beside it that refers to the copies by relative path, and return that session and what was done. Sources that
/// cannot be found are reported and left unchanged in the session. The original files and session are not touched.
pub fn consolidate(
    s: &Session,
    dest_dir: &Path,
    file_stem: &str,
) -> Result<(PathBuf, Session, Report), String> {
    if file_stem.is_empty()
        || file_stem.chars().any(|c| {
            matches!(
                c,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'
            )
        })
        || file_stem.starts_with('.')
    {
        return Err("the project file name cannot contain path characters".into());
    }
    // absolute without resolving links, so the stored paths are the ordinary ones, not the verbatim `\?\` form
    let abs_dest = std::path::absolute(dest_dir).map_err(|e| e.to_string())?;
    let media_dir = abs_dest.join("Media");
    let files = s.media.iter().filter(|m| m.recipe.is_none());
    let mut sources: Vec<PathBuf> = files.map(|m| PathBuf::from(&m.path)).collect();
    sources.extend(s.playback.queue.iter().map(PathBuf::from));
    let (map, report) = collect(&sources, &media_dir)?;
    let moved = |p: &str| -> Option<PathBuf> {
        let src = PathBuf::from(p);
        map.get(&src.canonicalize().unwrap_or(src)).cloned()
    };
    let mut out = s.clone();
    for m in &mut out.media {
        if let Some(dst) = moved(&m.path) {
            m.relative = relative_to(&dst, &abs_dest);
            m.path = dst.display().to_string();
            m.fingerprint = fingerprint(&dst).ok();
        }
    }
    let mut rel = Vec::new();
    for q in &mut out.playback.queue {
        if let Some(dst) = moved(q) {
            rel.push(relative_to(&dst, &abs_dest));
            *q = dst.display().to_string();
        } else {
            rel.push(None);
        }
    }
    out.playback.queue_relative = rel;
    let file = abs_dest.join(format!("{file_stem}.vyom"));
    crate::save(&file, &out)?;
    Ok((file, out, report))
}
