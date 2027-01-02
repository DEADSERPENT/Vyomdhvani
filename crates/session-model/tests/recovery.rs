//! Gate RG-08: a forced crash recovers to the last autosave with no other data loss.
//! The crash test runs the writer in a child process and kills it with `abort` (no destructors, no clean-up), the way a
//! crashed or killed application ends, then recovers from a second process.

use session_model::recovery::{Recovery, Scheduler, KEEP};
use session_model::*;

fn session(name: &str, track_gain: f64) -> Session {
    let mut s = Session::new(name, "test");
    s.id = "p-crash".into();
    s.media = vec![Media {
        id: "m".into(),
        path: "C:\\a.wav".into(),
        relative: None,
        sample_rate: 48_000,
        channels: 2,
        frames: 0,
        fingerprint: None,
        recipe: None,
    }];
    s.tracks = vec![Track {
        id: "t".into(),
        name: "T".into(),
        kind: TrackKind::Audio,
        channels: 2,
        gain_db: track_gain,
        pan: 0.0,
        mute: false,
        solo: false,
        colour: None,
        folder: None,
        frozen: None,
        place: None,
        output: None,
        sends: vec![],
        strip: Default::default(),
        clips: vec![Clip {
            id: "c".into(),
            media: "m".into(),
            start: 0,
            offset: 0,
            length: 100,
            gain_db: 0.0,
            fade_in: 0,
            fade_out: 0,
            mute: false,
            reversed: false,
        }],
    }];
    s.playback.mode = serde_json::json!({ "kind": "bypass" });
    s
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("vyom-recovery-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The child half of the crash test: does its work, then dies without cleaning up. Does nothing unless started by the parent.
#[test]
fn crash_child_process() {
    let Ok(dir) = std::env::var("VYOM_CRASH_CHILD") else {
        return;
    };
    let r = Recovery::new(&dir);
    r.begin("p-crash", Some("C:\\Projects\\song.vydsession"))
        .unwrap();
    r.autosave(&session("A", -1.0)).unwrap();
    r.autosave(&session("B", -2.0)).unwrap();
    // an edit that was never autosaved, then a crash in the middle of writing the next autosave
    let _unsaved = session("C", -3.0);
    std::fs::write(
        std::path::Path::new(&dir).join("autosave-0000000003.vydsession.part"),
        b"{\"format\":\"vyomdhvani-sess",
    )
    .unwrap();
    std::process::abort();
}

#[test]
fn a_forced_crash_recovers_to_the_last_autosave_and_nothing_else_is_lost() {
    let dir = scratch("crash");
    let exe = std::env::current_exe().unwrap();
    let status = std::process::Command::new(exe)
        .args([
            "--exact",
            "crash_child_process",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("VYOM_CRASH_CHILD", &dir)
        .status()
        .unwrap();
    assert!(!status.success(), "the child was meant to crash");

    let r = Recovery::new(&dir);
    assert!(
        r.was_interrupted(),
        "the marker tells the next start the last run did not close cleanly"
    );
    let found = r.find().unwrap().expect("there is work to recover");
    assert_eq!(
        found.session,
        session("B", -2.0),
        "the newest complete autosave, whole, with its track, clip and media"
    );
    assert_eq!(
        found.skipped, 0,
        "the half-written file was never a candidate"
    );
    let m = found.marker.unwrap();
    assert_eq!(
        (m.project.as_str(), m.path.as_deref()),
        ("p-crash", Some("C:\\Projects\\song.vydsession"))
    );
    assert_ne!(m.pid, std::process::id());

    // dealing with it ends the interruption, and the half-written file is cleaned up
    r.end();
    assert!(!r.was_interrupted());
    assert!(r.find().unwrap().is_none());
    assert!(
        std::fs::read_dir(&dir).unwrap().next().is_none(),
        "nothing is left behind"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_clean_close_leaves_nothing_to_recover() {
    let dir = scratch("clean");
    let r = Recovery::new(&dir);
    r.begin("p", None).unwrap();
    r.autosave(&session("A", 0.0)).unwrap();
    r.end();
    assert!(!r.was_interrupted() && r.find().unwrap().is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_the_newest_few_generations_are_kept_and_recovery_takes_the_newest() {
    let dir = scratch("keep");
    let r = Recovery::new(&dir);
    r.begin("p", None).unwrap();
    for i in 0..10 {
        r.autosave(&session(&format!("v{i}"), -(i as f64))).unwrap();
    }
    let files = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("autosave-"))
        .count();
    assert_eq!(files, KEEP);
    assert_eq!(r.find().unwrap().unwrap().session.name, "v9");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_damaged_newest_autosave_falls_back_to_the_one_before() {
    let dir = scratch("damaged");
    let r = Recovery::new(&dir);
    r.begin("p", None).unwrap();
    r.autosave(&session("old", 0.0)).unwrap();
    r.autosave(&session("mid", 0.0)).unwrap();
    let newest = r.autosave(&session("new", 0.0)).unwrap();
    // truncated, as by a failing disk
    let text = std::fs::read_to_string(&newest).unwrap();
    std::fs::write(&newest, &text[..text.len() / 2]).unwrap();
    let f = r.find().unwrap().unwrap();
    assert_eq!((f.session.name.as_str(), f.skipped), ("mid", 1));
    // and when every one is damaged there is nothing to offer, without an error
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        if e.file_name().to_string_lossy().starts_with("autosave-") {
            std::fs::write(e.path(), b"garbage").unwrap();
        }
    }
    assert!(r.find().unwrap().is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_invalid_session_is_not_autosaved_and_a_later_autosave_still_works() {
    let dir = scratch("invalid");
    let r = Recovery::new(&dir);
    r.begin("p", None).unwrap();
    r.autosave(&session("good", 0.0)).unwrap();
    let mut bad = session("bad", 0.0);
    bad.tracks[0].pan = 9.0;
    assert!(r.autosave(&bad).is_err());
    assert_eq!(r.find().unwrap().unwrap().session.name, "good");
    assert!(std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .all(|e| !e.file_name().to_string_lossy().ends_with(".part")));
    r.autosave(&session("next", 0.0)).unwrap();
    assert_eq!(r.find().unwrap().unwrap().session.name, "next");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn clearing_autosaves_keeps_the_marker_of_the_run_in_progress() {
    let dir = scratch("clear");
    let r = Recovery::new(&dir);
    r.begin("p", None).unwrap();
    r.autosave(&session("a", 0.0)).unwrap();
    r.clear_autosaves();
    assert!(r.was_interrupted(), "the run is still open");
    assert!(
        r.find().unwrap().is_none(),
        "but there is nothing to recover yet"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_scheduler_saves_changed_work_no_more_often_than_its_interval_and_never_unchanged_work() {
    let mut s = Scheduler::new(30_000);
    assert!(s.due(0, 1), "the first change is saved at once");
    s.done(0, 1);
    assert!(!s.due(10_000, 1), "nothing changed");
    assert!(
        !s.due(100_000, 1),
        "still nothing changed, however long ago"
    );
    assert!(!s.due(10_000, 2), "changed, but too soon");
    assert!(s.due(30_000, 2), "changed and the interval has passed");
    s.done(30_000, 2);
    assert!(!s.due(59_999, 3) && s.due(60_000, 3));
}
