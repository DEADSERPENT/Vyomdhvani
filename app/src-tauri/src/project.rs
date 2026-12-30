//! Projects (`.vyom`): one file for a whole piece of work. It holds the Studio's session together with what the other pages are set to:
//! the queue, the spatial mode, the equaliser, the effects, mastering, the speaker array and the HRTF, and which page was open. So work
//! begun anywhere in the application is saved the same way and opens the same way.
//!
//! The document is the one of the `session-model` crate. Files of earlier versions (`.vydsession`), which held one half or the other,
//! open too. A project names audio files and never holds them; opening one is guarded as in [`crate::guard`].

use crate::session::{Ask, SessionFile};
use crate::state::AppState;
use crate::studio::{Studio, StudioDto};
use serde::Serialize;
use session_model::{Playback, Session};
use std::path::Path;
use std::sync::atomic::Ordering;
use tauri::{Manager, State};

type CmdResult<T> = Result<T, String>;

pub const EXTENSION: &str = "vyom";
/// What double-click, "Open with" and a drop on the window take for a project.
pub const OPENS: [&str; 2] = [EXTENSION, "vydsession"];

pub fn is_project(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    OPENS.iter().any(|x| ext.eq_ignore_ascii_case(x))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDto {
    pub studio: StudioDto,
    /// What the other pages were set to. None in a file that only ever held a Studio session.
    pub session: Option<SessionFile>,
    /// Queue entries that are no longer on disk.
    pub missing: Vec<String>,
    pub page: Option<String>,
}

/// The other pages' half of a project.
pub fn pages_of(s: &Session) -> CmdResult<Option<SessionFile>> {
    if s.playback.mode.is_null() {
        return Ok(None);
    }
    let mut m = Session::new(&s.name, &s.saved_with);
    m.id = s.id.clone();
    m.playback = s.playback.clone();
    crate::session::flat_from_model(&m).map(Some)
}

/// What the interface says the other pages are set to, checked.
pub fn playback(text: &str, page: &str) -> CmdResult<Playback> {
    let flat = crate::session::parse(text)?;
    let mut p = crate::session::to_model(&flat, String::new())?.playback;
    p.page = Some(page.to_string()).filter(|p| !p.is_empty());
    Ok(p)
}

/// Read a project into a Studio of its own. `ask` hears of every file and computer it names before any is touched.
pub fn open(path: &Path, ask: Ask) -> CmdResult<(Studio, Option<SessionFile>)> {
    let mut s = session_model::load(path)?;
    let p = &s.playback;
    let own = p.hrtf.iter().chain(&p.queue).map(String::as_str);
    ask(&mut s.media.iter().map(|m| m.path.as_str()).chain(own))?;
    if let Some(dir) = path.parent() {
        s.playback.queue = session_model::media::resolve_queue(&s.playback, dir).0;
    }
    let pages = pages_of(&s)?;
    let mut studio = Studio::new();
    studio.adopt(s, path.parent())?;
    studio.lives_at(path);
    Ok((studio, pages))
}

fn dto(studio: StudioDto, session: Option<SessionFile>, page: Option<String>) -> ProjectDto {
    let missing = session.as_ref().map(crate::session::missing_files);
    ProjectDto {
        studio,
        missing: missing.unwrap_or_default(),
        session,
        page,
    }
}

/// Save everything to one file. The version it replaces is kept as a backup.
#[tauri::command]
pub async fn project_save(
    app: tauri::AppHandle,
    path: String,
    text: String,
    page: String,
) -> CmdResult<StudioDto> {
    let backups = crate::commands::backups_store(&app)?;
    off_thread(move || {
        let playback = playback(&text, &page)?;
        let path = Path::new(&path);
        if let Some(w) = crate::session::keep_last(path, &backups) {
            crate::logging::log(&format!("project save: {w}"));
        }
        let state = app.state::<AppState>();
        let mut s = state.studio.lock().map_err(|_| "studio lock poisoned")?;
        s.save_project(path, playback)?;
        state.pages_unsaved.store(false, Ordering::Relaxed);
        Ok(s.dto())
    })
    .await
}

#[tauri::command]
pub async fn project_open(app: tauri::AppHandle, path: String) -> CmdResult<ProjectDto> {
    crate::studio::refuse_while_recording(&app.state::<AppState>())?;
    off_thread(move || {
        let file = Path::new(&path);
        let opened = open(file, &|named| crate::guard::ask_first(&app, file, named))?;
        put_in_place(&app, opened, false)
    })
    .await
}

/// Bring a version kept by the backups back as the work in the window. It is in no file until it is saved.
#[tauri::command]
pub async fn backup_restore(app: tauri::AppHandle, path: String) -> CmdResult<ProjectDto> {
    crate::studio::refuse_while_recording(&app.state::<AppState>())?;
    let backups = crate::commands::backups_store(&app)?;
    off_thread(move || {
        let s = backups.restore(Path::new(&path))?;
        let pages = pages_of(&s)?;
        let mut studio = Studio::new();
        studio.adopt(s, None)?;
        put_in_place(&app, (studio, pages), true)
    })
    .await
}

fn put_in_place(
    app: &tauri::AppHandle,
    (fresh, pages): (Studio, Option<SessionFile>),
    unsaved: bool,
) -> CmdResult<ProjectDto> {
    let state = app.state::<AppState>();
    let page = fresh.live().lock().session.playback.page.clone();
    let studio = {
        let mut s = state.studio.lock().map_err(|_| "studio lock poisoned")?;
        s.take_over(fresh);
        if unsaved {
            s.not_in_a_file();
        }
        s.dto()
    };
    crate::studio::reload_engine(&state);
    Ok(dto(studio, pages, page))
}

/// Keep a version of the work as it is now: the Studio and the other pages.
#[tauri::command]
pub async fn backup_now(
    app: tauri::AppHandle,
    text: String,
) -> CmdResult<Option<crate::dto::BackupDto>> {
    let backups = crate::commands::backups_store(&app)?;
    off_thread(move || {
        let state = app.state::<AppState>();
        let live = (state.studio.lock())
            .map_err(|_| "studio lock poisoned")?
            .live();
        let mut s = live.lock().session.clone();
        let flat = crate::session::parse(&text)?;
        s.playback = playback(&text, "")?;
        if s.id.is_empty() {
            s.id = crate::commands::WORKSPACE_PROJECT.into();
        }
        if s.name == crate::studio::UNTITLED {
            s.name = flat.name;
        }
        Ok(backups.create(&s)?.map(crate::commands::backup_dto))
    })
    .await
}

/// The interface tells whether the other pages hold changes that are not in the project's file, for when the window is closed.
#[tauri::command]
pub fn project_changed(state: State<'_, AppState>, changed: bool) {
    state.pages_unsaved.store(changed, Ordering::Relaxed);
}

async fn off_thread<T: Send + 'static>(
    f: impl FnOnce() -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use session_model::TrackKind;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("vyom-project-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn pages(queue: &[&str]) -> String {
        serde_json::json!({
            "format": session_model::FORMAT, "version": 1, "name": "Mix", "savedWith": "Vyomdhvani 0.1.0",
            "mode": { "kind": "bypass" },
            "params": { "gainDb": -2.5, "limiterEnabled": true, "limiterCeilingDb": -1.0, "bassManagement": false, "eq": [] },
            "queue": queue, "queueIndex": 0, "positionSecs": 3.0, "layout": null, "layoutBassManagement": false, "hrtf": null
        })
        .to_string()
    }

    fn free(_: &mut dyn Iterator<Item = &str>) -> CmdResult<()> {
        Ok(())
    }

    #[test]
    fn one_file_holds_the_studio_and_every_other_page() {
        let d = dir("both");
        let song = d.join("a.wav");
        let mut b = audio_types::AudioBuffer::new(audio_types::AudioSpec::new(
            48_000,
            audio_types::ChannelLayout::Stereo,
        ));
        b.samples = vec![0.25; 9600];
        audio_export::write_wav(&song, &b, audio_export::WavFormat::Float32, false).unwrap();
        let path = song.display().to_string();
        let mut s = Studio::new();
        let files = crate::studio::prepare_files(std::slice::from_ref(&path)).unwrap();
        s.import(files, Some(0)).unwrap();
        assert!(s.unsaved_work());
        let file = d.join("Song.vyom");
        s.save_project(&file, playback(&pages(&[&path]), "eq").unwrap())
            .unwrap();
        assert!(!s.unsaved_work());

        // the whole folder moves, and everything is still found
        let moved = dir("both-moved");
        std::fs::rename(&file, moved.join("Song.vyom")).unwrap();
        std::fs::rename(&song, moved.join("a.wav")).unwrap();
        let (t, flat) = open(&moved.join("Song.vyom"), &free).unwrap();
        let flat = flat.unwrap();
        assert_eq!(flat.params.gain_db, -2.5);
        assert_eq!(flat.queue, [moved.join("a.wav").display().to_string()]);
        let dto = t.dto();
        assert!(dto.missing.is_empty() && !t.unsaved_work());
        let live = t.live();
        let g = live.lock();
        assert_eq!(g.session.playback.page.as_deref(), Some("eq"));
        assert_eq!(g.session.tracks[0].clips.len(), 1);
        assert!(!g.session.id.is_empty());
        drop(g);
        let _ = (std::fs::remove_dir_all(d), std::fs::remove_dir_all(moved));
    }

    #[test]
    fn files_of_earlier_versions_open_whichever_half_they_hold() {
        let d = dir("old");
        // only the pages: no tracks and no master
        let p = d.join("mix.vydsession");
        crate::session::save(&p, &pages(&["C:\\nowhere\\x.wav"])).unwrap();
        let (s, flat) = open(&p, &free).unwrap();
        assert_eq!(flat.unwrap().queue.len(), 1);
        let kinds: Vec<_> = (s.live().lock().session.tracks.iter())
            .map(|t| t.kind)
            .collect();
        assert_eq!(kinds, [TrackKind::Master]);
        // only the Studio
        let q = d.join("work.vydsession");
        Studio::new().save(&q).unwrap();
        let (_, flat) = open(&q, &free).unwrap();
        assert!(flat.is_none());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_file_that_names_another_computer_is_asked_about_before_it_is_touched() {
        let d = dir("ask");
        let p = d.join("x.vyom");
        let far = r"\\stranger\share\a.wav";
        let text = pages(&[far]);
        Studio::new()
            .save_project(&p, playback(&text, "").unwrap())
            .unwrap();
        let heard = std::cell::RefCell::new(Vec::new());
        let no = open(&p, &|named| {
            heard.borrow_mut().extend(named.map(String::from));
            Err("no".into())
        });
        assert_eq!(no.err().as_deref(), Some("no"));
        assert_eq!(*heard.borrow(), [far]);
        let _ = std::fs::remove_dir_all(d);
    }

    /// Damaged and hostile files: whatever is changed in a good project, opening it ends in a project or in a message.
    #[test]
    fn a_damaged_project_is_refused_and_never_brings_the_application_down() {
        let d = dir("fuzz");
        let good = {
            let mut s = Studio::new();
            let recipe = serde_json::json!({ "name": "Beat", "bpm": 120.0, "pattern": { "steps": 4, "perBeat": 4, "notes": [{ "step": 0, "length": 1.0, "pitch": 60, "velocity": 0.8 }] }, "layers": [{ "kind": "tone" }] });
            let edit = serde_json::from_value(serde_json::json!({ "at": 0, "recipe": recipe }));
            s.set_part(edit.unwrap(), vec![]).unwrap();
            let p = d.join("good.vyom");
            s.save_project(&p, playback(&pages(&[]), "studio").unwrap())
                .unwrap();
            std::fs::read(&p).unwrap()
        };
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut roll = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let odd: [&[u8]; 12] = [
            b"-1",
            b"1e308",
            b"99999999999999999999",
            b"null",
            b"[]",
            b"{}",
            b"\"\"",
            b"0.0000001",
            b"\\u0000",
            b"4294967295",
            b"true",
            b"-0",
        ];
        let digits: Vec<usize> = (0..good.len())
            .filter(|&i| good[i].is_ascii_digit())
            .collect();
        let p = d.join("bad.vyom");
        let (mut opened, mut refused) = (0, 0);
        for k in 0..1500 {
            let mut b = good.clone();
            match k % 4 {
                0 => {
                    let at = roll(b.len());
                    b[at] = roll(256) as u8;
                }
                1 => b.truncate(roll(b.len())),
                2 => {
                    // a number becomes something else
                    let from = digits[roll(digits.len())];
                    let to = from + b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
                    b.splice(from..to, odd[roll(odd.len())].iter().copied());
                }
                _ => {
                    let (x, y) = (roll(b.len()), roll(b.len()));
                    let piece = b[x.min(y)..x.max(y)].to_vec();
                    let at = roll(b.len());
                    b.splice(at..at, piece);
                }
            }
            std::fs::write(&p, &b).unwrap();
            match open(&p, &free) {
                Ok((s, _)) => {
                    let _ = s.dto();
                    opened += 1;
                }
                Err(e) => {
                    assert!(!e.is_empty());
                    refused += 1;
                }
            }
        }
        assert!(
            opened > 0 && refused > 500,
            "{opened} opened, {refused} refused"
        );
        let _ = std::fs::remove_dir_all(d);
    }
}
