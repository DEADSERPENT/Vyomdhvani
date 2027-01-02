//! Versioned backups (SYS-04, F14-012) and templates (F14-001); both under ENG-17: new projects can start from a template,
//! and backups restore a complete working session.

use session_model::backup::*;
use session_model::*;

fn session(id: &str, name: &str, gain: f64) -> Session {
    let mut s = Session::new(name, "test");
    s.id = id.into();
    s.notes = "client notes".into();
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
    let track = |id: &str, kind| Track {
        id: id.into(),
        name: id.to_uppercase(),
        kind,
        channels: 2,
        gain_db: gain,
        pan: 0.0,
        mute: false,
        solo: false,
        colour: Some("#ff5a36".into()),
        folder: None,
        frozen: None,
        place: None,
        output: None,
        sends: vec![],
        strip: Default::default(),
        clips: vec![],
    };
    let mut vox = track("vox", TrackKind::Audio);
    vox.output = Some("bus".into());
    vox.sends = vec![Send {
        target: "bus".into(),
        gain_db: -6.0,
        pre_fader: true,
    }];
    vox.clips = vec![Clip {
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
    }];
    let mut bus = track("bus", TrackKind::Bus);
    bus.output = Some("master".into());
    s.tracks = vec![vox, bus, track("master", TrackKind::Master)];
    s.automation = vec![Lane {
        target: Target {
            track: "vox".into(),
            param: "gain".into(),
        },
        points: vec![Point {
            frame: 0,
            value: 0.0,
            curve: Curve::Linear,
        }],
    }];
    s.markers = vec![Marker {
        id: "k".into(),
        name: "Verse".into(),
        frame: 10,
        end: None,
    }];
    s.tempo = vec![TempoPoint {
        frame: 0,
        bpm: 90.0,
        numerator: 3,
        denominator: 4,
    }];
    s.playback.mode = serde_json::json!({ "kind": "orbit" });
    s.playback.params = serde_json::json!({ "gainDb": -2.0 });
    s.playback.queue = vec!["C:\\Music\\a.flac".into()];
    s.playback.queue_index = 0;
    s.playback.position_secs = 33.0;
    s.playback.hrtf = Some("builtin:mit_kemar_normal_pinna".into());
    s
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("vyom-backup-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn every_version_of_a_project_is_kept_listed_newest_first_and_restores_as_the_complete_session() {
    let dir = scratch("versions");
    let b = Backups::new(&dir);
    let versions: Vec<Session> = (0..4)
        .map(|i| session("proj-1", &format!("Mix v{i}"), -(i as f64)))
        .collect();
    for s in &versions {
        assert!(b.create(s).unwrap().is_some());
    }
    let list = b.list(Some("proj-1"));
    assert_eq!(
        list.iter().map(|i| i.version).collect::<Vec<_>>(),
        [4, 3, 2, 1]
    );
    assert_eq!(
        list.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
        ["Mix v3", "Mix v2", "Mix v1", "Mix v0"]
    );
    assert!(list.iter().all(|i| i.bytes > 0 && i.project == "proj-1"));
    // each version restores whole: tracks, clips, routing, automation, markers, media, notes, playback state
    for (info, original) in list.iter().rev().zip(&versions) {
        assert_eq!(&b.restore(&info.path).unwrap(), original);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_identical_copy_is_not_stored_twice() {
    let dir = scratch("dup");
    let b = Backups::new(&dir);
    let s = session("p", "Same", 0.0);
    assert!(b.create(&s).unwrap().is_some());
    assert!(b.create(&s).unwrap().is_none());
    assert_eq!(b.list(None).len(), 1);
    // only the playback position differs: still the same work
    let mut moved = s.clone();
    moved.playback.position_secs = 120.0;
    assert!(b.create(&moved).unwrap().is_none());
    let mut changed = s.clone();
    changed.name = "Changed".into();
    assert!(b.create(&changed).unwrap().is_some());
    // going back to the first content is a new version: the history is a line, not a set
    assert!(b.create(&s).unwrap().is_some());
    assert_eq!(b.list(None).len(), 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_the_newest_versions_are_kept_and_projects_do_not_mix() {
    let dir = scratch("prune");
    let b = Backups::new(&dir).with_keep(3);
    for i in 0..8 {
        b.create(&session("a", &format!("a{i}"), -(i as f64)))
            .unwrap();
    }
    b.create(&session("b", "only", 0.0)).unwrap();
    let a = b.list(Some("a"));
    assert_eq!(
        a.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
        ["a7", "a6", "a5"]
    );
    assert_eq!(b.list(Some("b")).len(), 1);
    assert_eq!(b.list(None).len(), 4);
    assert!(b.list(Some("../x")).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_session_without_a_usable_id_or_an_invalid_one_is_not_backed_up() {
    let dir = scratch("bad");
    let b = Backups::new(&dir);
    assert!(b.create(&session("", "no id", 0.0)).is_err());
    assert!(b.create(&session("../escape", "traversal", 0.0)).is_err());
    let mut invalid = session("p", "bad", 0.0);
    invalid.tracks[0].pan = 5.0;
    assert!(b.create(&invalid).is_err());
    assert!(b.list(None).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_damaged_backup_is_left_out_of_the_list_and_cannot_be_restored_as_if_it_were_good() {
    let dir = scratch("damaged");
    let b = Backups::new(&dir);
    b.create(&session("p", "one", 0.0)).unwrap();
    let two = b.create(&session("p", "two", -1.0)).unwrap().unwrap();
    let text = std::fs::read_to_string(&two.path).unwrap();
    std::fs::write(&two.path, &text[..text.len() / 2]).unwrap();
    assert_eq!(
        b.list(Some("p"))
            .iter()
            .map(|i| i.name.as_str())
            .collect::<Vec<_>>(),
        ["one"]
    );
    assert!(b.restore(&two.path).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn restore_and_delete_only_touch_files_inside_the_backup_folder() {
    let dir = scratch("inside");
    let outside = scratch("outside");
    let b = Backups::new(&dir);
    let info = b.create(&session("p", "x", 0.0)).unwrap().unwrap();
    let stray = outside.join("stray.vydsession");
    save(&stray, &session("p", "stray", 0.0)).unwrap();
    assert!(b.restore(&stray).is_err() && b.delete(&stray).is_err());
    assert!(stray.exists());
    assert!(
        b.restore(
            &dir.join("..")
                .join(info.path.strip_prefix(dir.parent().unwrap()).unwrap())
        )
        .is_ok(),
        "a path that resolves inside is fine"
    );
    b.delete(&info.path).unwrap();
    assert!(b.list(None).is_empty());
    assert!(b.delete(&info.path).is_err());
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(outside);
}

#[test]
fn a_template_keeps_structure_and_settings_and_drops_content() {
    let dir = scratch("template");
    let t = Templates::new(&dir);
    let src = session("proj-9", "Finished album", -3.0);
    let info = t.save("Vocal and bus", &src, false).unwrap();
    assert_eq!(info.tracks, 3);
    let loaded = t.load("Vocal and bus").unwrap();
    // kept
    assert_eq!(loaded.tracks.len(), 3);
    assert_eq!(loaded.tracks[0].output.as_deref(), Some("bus"));
    assert_eq!(loaded.tracks[0].sends, src.tracks[0].sends);
    assert_eq!(loaded.tracks[0].gain_db, -3.0);
    assert_eq!(loaded.tempo, src.tempo);
    assert_eq!(loaded.playback.mode, src.playback.mode);
    assert_eq!(loaded.playback.params, src.playback.params);
    assert_eq!(loaded.playback.hrtf, src.playback.hrtf);
    // dropped
    assert!(loaded.media.is_empty() && loaded.automation.is_empty() && loaded.markers.is_empty());
    assert!(loaded.tracks.iter().all(|t| t.clips.is_empty()));
    assert!(
        loaded.playback.queue.is_empty()
            && loaded.playback.queue_index == -1
            && loaded.playback.position_secs == 0.0
    );
    assert!(loaded.notes.is_empty());
    assert_eq!(loaded.name, "Vocal and bus");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_new_project_from_a_template_gets_its_own_identity_and_name_and_is_valid() {
    let dir = scratch("new");
    let t = Templates::new(&dir);
    t.save("Stage mix", &session("old-id", "Old", 0.0), false)
        .unwrap();
    let template = t.load("Stage mix").unwrap();
    let a = new_from_template(&template, "Gig 1", "p-new-1", "Vyomdhvani 0.1.0");
    let b = new_from_template(&template, "Gig 2", "p-new-2", "Vyomdhvani 0.1.0");
    assert_eq!(
        (a.name.as_str(), a.id.as_str(), a.saved_with.as_str()),
        ("Gig 1", "p-new-1", "Vyomdhvani 0.1.0")
    );
    assert_ne!(a.id, b.id);
    assert_eq!(a.tracks, b.tracks);
    validate(&a).unwrap();
    // the template itself is untouched by making projects from it
    assert_eq!(t.load("Stage mix").unwrap(), template);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn template_names_cannot_escape_the_folder_and_an_existing_one_is_not_replaced_by_accident() {
    let dir = scratch("names");
    let t = Templates::new(&dir);
    let s = session("p", "x", 0.0);
    for bad in [
        "",
        " ",
        "../x",
        "a/b",
        "a\\b",
        ".hidden",
        "name ",
        "x\0y",
        &"n".repeat(65),
    ] {
        assert!(t.save(bad, &s, false).is_err(), "{bad:?} was accepted");
        assert!(t.load(bad).is_err() && t.delete(bad).is_err());
    }
    t.save("Mine", &s, false).unwrap();
    assert!(t
        .save("Mine", &s, false)
        .unwrap_err()
        .contains("already exists"));
    t.save("Mine", &session("p", "replaced", -9.0), true)
        .unwrap();
    assert_eq!(t.load("Mine").unwrap().tracks[0].gain_db, -9.0);
    t.save("alpha", &s, false).unwrap();
    t.save("Zed", &s, false).unwrap();
    assert_eq!(
        t.list().iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
        ["alpha", "Mine", "Zed"]
    );
    t.delete("Mine").unwrap();
    assert_eq!(t.list().len(), 2);
    assert!(t.delete("Mine").is_err());
    // a stray or damaged file in the folder is not listed
    std::fs::write(dir.join("junk.vydtemplate"), b"nope").unwrap();
    std::fs::write(dir.join("notes.txt"), b"x").unwrap();
    assert_eq!(t.list().len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}
