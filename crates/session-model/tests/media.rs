//! Media management (SYS-05, F14-013, F14-014) and portability (ENG-27): a session knows which files it depends on, finds and
//! relinks the ones that moved, and consolidates into a folder that opens on another machine.

use session_model::media::*;
use session_model::*;
use std::path::{Path, PathBuf};

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vyom-media-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A file of `len` bytes whose content depends on `seed`, so different seeds are different audio.
fn write(path: &Path, seed: u8, len: usize) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let bytes: Vec<u8> = (0..len)
        .map(|i| {
            (i as u8)
                .wrapping_mul(31)
                .wrapping_add(seed)
                .wrapping_add((i >> 8) as u8)
        })
        .collect();
    std::fs::write(path, bytes).unwrap();
}

fn media(id: &str, path: &Path, base: Option<&Path>) -> Media {
    Media {
        id: id.into(),
        path: path.display().to_string(),
        relative: base.and_then(|b| relative_to(path, b)),
        sample_rate: 48_000,
        channels: 2,
        frames: 0,
        fingerprint: fingerprint(path).ok(),
    }
}

fn session(media: Vec<Media>) -> Session {
    let mut s = Session::new("Project", "test");
    s.id = "p-1".into();
    s.media = media;
    s
}

#[test]
fn a_fingerprint_follows_the_content_not_the_place_and_sees_a_change_anywhere_in_a_large_file() {
    let d = scratch("fp");
    let a = d.join("a.wav");
    write(&a, 1, 500_000);
    let fp = fingerprint(&a).unwrap();
    assert!(fp.starts_with("fnv1a:500000:"));
    std::fs::copy(&a, d.join("copy.wav")).unwrap();
    assert_eq!(
        fingerprint(&d.join("copy.wav")).unwrap(),
        fp,
        "a copy is the same audio"
    );
    // a change at the start, the middle and the end are each seen; the same length with other content is a different file
    for at in [10usize, 250_000, 499_990] {
        let mut b = std::fs::read(&a).unwrap();
        b[at] ^= 0xff;
        std::fs::write(d.join("changed.wav"), b).unwrap();
        assert_ne!(
            fingerprint(&d.join("changed.wav")).unwrap(),
            fp,
            "a change at byte {at} went unseen"
        );
    }
    write(&d.join("other.wav"), 9, 500_000);
    assert_ne!(fingerprint(&d.join("other.wav")).unwrap(), fp);
    write(&d.join("tiny.wav"), 1, 5);
    write(&d.join("empty.wav"), 1, 0);
    assert!(fingerprint(&d.join("tiny.wav")).is_ok() && fingerprint(&d.join("empty.wav")).is_ok());
    assert!(fingerprint(&d.join("nope.wav")).is_err());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn stored_relative_paths_cannot_leave_the_project_folder() {
    let base = Path::new("C:\\Projects\\Song");
    assert_eq!(
        relative_to(&base.join("Media").join("vox.wav"), base).as_deref(),
        Some("Media/vox.wav")
    );
    assert_eq!(relative_to(Path::new("D:\\elsewhere\\x.wav"), base), None);
    assert_eq!(relative_to(base, base), None);
    assert_eq!(
        join_relative(base, "Media/vox.wav"),
        Some(base.join("Media").join("vox.wav"))
    );
    for bad in [
        "",
        "../x.wav",
        "Media/../../x.wav",
        "/etc/passwd",
        "\\\\server\\share\\x",
        "C:\\x.wav",
        "a/./b",
        "a//b",
        "x\0y",
    ] {
        assert_eq!(join_relative(base, bad), None, "{bad:?} was accepted");
    }
}

#[test]
fn every_media_file_is_reported_found_moved_changed_or_missing() {
    let d = scratch("check");
    let proj = d.join("Song");
    let (a, b, c, e) = (
        proj.join("a.wav"),
        proj.join("Media").join("b.wav"),
        proj.join("c.wav"),
        proj.join("gone.wav"),
    );
    for (p, seed) in [(&a, 1u8), (&b, 2), (&c, 3)] {
        write(p, seed, 100_000);
    }
    write(&e, 4, 1000);
    let s = session(vec![
        media("a", &a, Some(&proj)),
        media("b", &b, Some(&proj)),
        media("c", &c, Some(&proj)),
        media("e", &e, Some(&proj)),
    ]);
    std::fs::remove_file(&e).unwrap();
    write(&c, 77, 100_000); // another file under the same name
    let st = |s: &Session, base: Option<&Path>| {
        check(s, base)
            .into_iter()
            .map(|(_, s)| s)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        st(&s, Some(&proj)),
        [
            Status::Found,
            Status::Found,
            Status::Changed(c.clone()),
            Status::Missing
        ]
    );
    // the whole project folder is moved: the absolute paths are stale but the relative ones still find the files
    let moved = d.join("Moved Song");
    std::fs::rename(&proj, &moved).unwrap();
    let after = st(&s, Some(&moved));
    assert_eq!(after[0], Status::FoundRelative(moved.join("a.wav")));
    assert_eq!(
        after[1],
        Status::FoundRelative(moved.join("Media").join("b.wav"))
    );
    assert_eq!(after[3], Status::Missing);
    // without the folder to resolve against, nothing is found
    assert!(st(&s, None).iter().all(|x| *x == Status::Missing));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn relinking_points_media_at_the_chosen_file_refuses_other_audio_and_undoes() {
    let d = scratch("relink");
    let old = d.join("old").join("take.wav");
    write(&old, 5, 80_000);
    let mut s = session(vec![media("m", &old, Some(&d))]);
    let original = s.clone();
    std::fs::create_dir_all(d.join("new")).unwrap();
    std::fs::rename(&old, d.join("new").join("take.wav")).unwrap();
    let mut h = History::default();
    let cmd = relink_command(&s, "m", &d.join("new").join("take.wav"), Some(&d), false).unwrap();
    h.exec(&mut s, "Relink take.wav", cmd).unwrap();
    assert_eq!(
        s.media[0].path,
        d.join("new").join("take.wav").display().to_string()
    );
    assert_eq!(s.media[0].relative.as_deref(), Some("new/take.wav"));
    assert_eq!(check(&s, Some(&d))[0].1, Status::Found);
    h.undo(&mut s).unwrap();
    assert_eq!(s, original, "undo puts the old reference back");
    // a different file is refused unless the user insists
    write(&d.join("other.wav"), 99, 80_000);
    assert!(
        relink_command(&s, "m", &d.join("other.wav"), Some(&d), false)
            .unwrap_err()
            .contains("not the same audio")
    );
    assert!(relink_command(&s, "m", &d.join("other.wav"), Some(&d), true).is_ok());
    assert!(relink_command(&s, "nope", &d.join("other.wav"), None, false).is_err());
    assert!(relink_command(&s, "m", &d.join("missing.wav"), None, false).is_err());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn moved_files_are_found_by_name_and_content_among_look_alikes_and_relinked_in_one_step() {
    let d = scratch("search");
    let (a, b) = (d.join("was").join("vox.wav"), d.join("was").join("gtr.wav"));
    write(&a, 1, 70_000);
    write(&b, 2, 70_000);
    let mut s = session(vec![media("vox", &a, Some(&d)), media("gtr", &b, Some(&d))]);
    let original = s.clone();
    std::fs::remove_dir_all(d.join("was")).unwrap();
    // a decoy with the same name but other content comes first; the real files are deeper down
    write(&d.join("search").join("A").join("vox.wav"), 50, 70_000);
    write(
        &d.join("search")
            .join("B")
            .join("deep")
            .join("er")
            .join("VOX.WAV"),
        1,
        70_000,
    );
    write(&d.join("search").join("B").join("gtr.wav"), 2, 70_000);
    write(&d.join("search").join("B").join("unrelated.wav"), 3, 10);
    let cmd = relink_missing(&s, Some(&d), &[d.join("search")])
        .unwrap()
        .expect("both are found");
    let Command::Batch { commands } = &cmd else {
        panic!("two relinks are one batch")
    };
    assert_eq!(commands.len(), 2);
    let mut h = History::default();
    h.exec(&mut s, "Relink missing media", cmd).unwrap();
    assert!(
        s.media[0].path.to_lowercase().ends_with("vox.wav") && s.media[0].path.contains("deep"),
        "{}",
        s.media[0].path
    );
    assert!(s.media[1].path.ends_with("gtr.wav"));
    assert!(check(&s, Some(&d))
        .iter()
        .all(|(_, st)| *st == Status::Found));
    h.undo(&mut s).unwrap();
    assert_eq!(s, original, "one undo step for the whole batch");
    // nothing to find, nothing to do
    assert!(relink_missing(&s, Some(&d), &[d.join("empty-nowhere")])
        .unwrap()
        .is_none());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn consolidating_copies_every_file_once_checks_the_copies_and_leaves_the_originals_alone() {
    let d = scratch("consolidate");
    let src = d.join("scattered");
    let (a, b, same_name, shared) = (
        src.join("one").join("vox.wav"),
        src.join("two").join("gtr.wav"),
        src.join("three").join("vox.wav"),
        src.join("queue").join("a.flac"),
    );
    write(&a, 1, 90_000);
    write(&b, 2, 90_000);
    write(&same_name, 3, 90_000); // another vox.wav
    write(&shared, 4, 90_000);
    let mut s = session(vec![
        media("vox", &a, None),
        media("gtr", &b, None),
        media("vox2", &same_name, None),
        media("again", &a, None),
    ]);
    s.playback.queue = vec![
        shared.display().to_string(),
        a.display().to_string(),
        src.join("queue").join("gone.flac").display().to_string(),
    ];
    s.playback.queue_index = 0;
    let dest = d.join("Project");
    let (file, out, report) = consolidate(&s, &dest, "Song").unwrap();
    assert_eq!(
        file,
        std::path::absolute(&dest).unwrap().join("Song.vydsession")
    );
    // vox.wav is used by two media entries and the queue but copied once; the other vox.wav gets its own name
    assert_eq!((report.copied, report.already_there), (4, 0), "{report:?}");
    assert_eq!(report.missing.len(), 1);
    assert!(report.missing[0].ends_with("gone.flac"));
    assert_eq!(report.bytes, 4 * 90_000);
    let names: Vec<String> = std::fs::read_dir(dest.join("Media"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    for want in ["vox.wav", "gtr.wav", "vox (2).wav", "a.flac"] {
        assert!(
            names.iter().any(|n| n == want),
            "{want} is missing from {names:?}"
        );
    }
    assert!(names.iter().all(|n| !n.ends_with(".part")));
    // every reference points inside the project, with a relative path, at a file with the same content as before
    assert_eq!(
        out.media[0].path, out.media[3].path,
        "the same file is one copy"
    );
    assert_ne!(out.media[0].path, out.media[2].path);
    for (m, original) in out.media.iter().zip([&a, &b, &same_name, &a]) {
        assert!(m.relative.as_deref().unwrap().starts_with("Media/"));
        assert_eq!(
            fingerprint(Path::new(&m.path)).unwrap(),
            fingerprint(original).unwrap()
        );
    }
    assert!(
        !out.media[0].path.starts_with("\\\\?\\"),
        "ordinary paths, not the verbatim form: {}",
        out.media[0].path
    );
    assert_eq!(out.playback.queue_relative.len(), 3);
    assert!(
        out.playback.queue_relative[0]
            .as_deref()
            .unwrap()
            .starts_with("Media/")
            && out.playback.queue_relative[2].is_none()
    );
    // the originals and the source session are untouched
    assert!(a.exists() && b.exists() && same_name.exists() && shared.exists());
    assert_eq!(s.media[0].path, a.display().to_string());
    // the saved file reads back as the session returned
    assert_eq!(load(&file).unwrap(), out);
    // running it again into the same folder copies nothing new
    let (_, _, again) = consolidate(&s, &dest, "Song").unwrap();
    assert_eq!((again.copied, again.already_there), (0, 4), "{again:?}");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_consolidated_project_carried_to_another_place_still_finds_all_its_media() {
    let d = scratch("portable");
    let src = d.join("machine-a");
    let (a, b) = (src.join("vox.wav"), src.join("queue.flac"));
    write(&a, 1, 120_000);
    write(&b, 2, 120_000);
    let mut s = session(vec![media("vox", &a, None)]);
    s.playback.queue = vec![b.display().to_string()];
    let (file, _, _) = consolidate(&s, &d.join("Song"), "Song").unwrap();
    // "another machine": copy the folder elsewhere, and the first machine's files and the project's old home are gone
    let there = d.join("machine-b").join("Imported Song");
    std::fs::create_dir_all(&there).unwrap();
    for e in walk(&d.join("Song")) {
        let rel = e.strip_prefix(d.join("Song")).unwrap();
        std::fs::create_dir_all(there.join(rel).parent().unwrap()).unwrap();
        std::fs::copy(&e, there.join(rel)).unwrap();
    }
    std::fs::remove_dir_all(&src).unwrap();
    std::fs::remove_dir_all(d.join("Song")).unwrap();
    let opened = load(&there.join(file.file_name().unwrap())).unwrap();
    // the stored absolute paths point at a place that no longer exists ...
    assert!(!Path::new(&opened.media[0].path).exists());
    // ... and the relative paths find everything, with the same content as the originals had
    let st = check(&opened, Some(&there));
    assert_eq!(
        st[0].1,
        Status::FoundRelative(there.join("Media").join("vox.wav"))
    );
    let (queue, missing) = resolve_queue(&opened.playback, &there);
    assert_eq!(missing, 0);
    assert_eq!(
        queue,
        [there.join("Media").join("queue.flac").display().to_string()]
    );
    // a queue that is not inside a project folder has nothing relative to fall back on
    let plain = relative_queue(&["D:\\elsewhere\\x.flac".to_string()], &there);
    assert_eq!(plain, [None]);
    let _ = std::fs::remove_dir_all(d);
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() {
            out.extend(walk(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}

#[test]
fn consolidation_refuses_unsafe_names_and_reports_what_it_could_not_find() {
    let d = scratch("unsafe");
    let s = session(vec![media(
        "m",
        &{
            let p = d.join("x.wav");
            write(&p, 1, 100);
            p
        },
        None,
    )]);
    for bad in ["", "a/b", "a\\b", "..", ".hidden", "x:y", "a*b"] {
        assert!(
            consolidate(&s, &d.join("out"), bad).is_err(),
            "{bad:?} was accepted"
        );
    }
    let mut gone = s.clone();
    gone.media[0].path = d.join("not-there.wav").display().to_string();
    let (_, out, report) = consolidate(&gone, &d.join("out2"), "P").unwrap();
    assert_eq!(report.copied, 0);
    assert_eq!(report.missing.len(), 1);
    assert_eq!(
        out.media[0].path, gone.media[0].path,
        "a file that could not be found stays as it was, still flagged missing"
    );
    let _ = std::fs::remove_dir_all(d);
}
