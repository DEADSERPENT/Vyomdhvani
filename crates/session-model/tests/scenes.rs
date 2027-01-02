//! Mixer scenes (MIX-14): what is kept comes back exactly, in one step that can be undone, whatever happened to the channels since.

use session_model::*;

fn track(id: &str, kind: TrackKind) -> Track {
    Track {
        id: id.into(),
        name: id.to_uppercase(),
        kind,
        channels: 2,
        gain_db: 0.0,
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
        clips: vec![],
    }
}

fn send(target: &str, gain_db: f64) -> Send {
    Send {
        target: target.into(),
        gain_db,
        pre_fader: true,
    }
}

fn vca(id: &str, members: &[&str], gain_db: f64) -> Group {
    Group {
        id: id.into(),
        name: id.into(),
        kind: GroupKind::Vca,
        colour: None,
        members: members.iter().map(|m| m.to_string()).collect(),
        gain_db,
        mute: false,
        solo: false,
        links: Links::default(),
    }
}

fn mix() -> Session {
    let mut s = Session::new("Mix", "test");
    s.id = "p".into();
    let mut a = track("a", TrackKind::Audio);
    a.gain_db = -3.0;
    a.pan = -0.4;
    a.output = Some("bus".into());
    a.sends = vec![send("verb", -12.0)];
    a.strip.eq.enabled = true;
    let mut b = track("b", TrackKind::Audio);
    b.strip.comp.enabled = true;
    b.strip.comp.key = Some("a".into());
    s.tracks = vec![
        a,
        b,
        track("bus", TrackKind::Bus),
        track("verb", TrackKind::Bus),
        track("master", TrackKind::Master),
    ];
    s.groups = vec![vca("v1", &["a", "b"], -4.0)];
    s
}

/// Everything a scene is about.
fn mixer(s: &Session) -> Scene {
    scenes::take(s, "x".into(), "x".into())
}

fn recall(h: &mut History, s: &mut Session, k: &Scene) {
    let commands = scenes::recall(s, k);
    h.exec(s, "Recall", Command::Batch { commands }).unwrap();
}

#[test]
fn a_scene_brings_every_control_back_and_leaves_the_rest_alone() {
    let mut s = mix();
    let kept = mixer(&s);
    assert!(
        scenes::recall(&s, &kept).is_empty(),
        "nothing has changed yet"
    );

    // everything moves, and the arrangement too
    for t in &mut s.tracks {
        t.gain_db -= 7.0;
        t.pan = 0.9;
        t.mute = true;
        t.strip = Strip::default();
        t.sends.clear();
        t.output = None;
    }
    s.tracks[0].solo = true;
    s.tracks[0].name = "Renamed".into();
    s.tracks[0].colour = Some("#112233".into());
    s.groups.clear();
    let moved = s.clone();
    let mut h = History::default();
    recall(&mut h, &mut s, &kept);
    assert_eq!(mixer(&s), kept);
    assert_eq!(s.tracks[0].name, "Renamed");
    assert_eq!(s.tracks[0].colour.as_deref(), Some("#112233"));
    h.undo(&mut s).unwrap();
    assert_eq!(s, moved, "one step takes it back");
}

#[test]
fn channels_that_came_or_went_since_are_no_obstacle() {
    let mut s = mix();
    let kept = mixer(&s);
    // the reverb and the key track go; a new track and a new bus come, feeding and fed by what is there
    s.tracks.retain(|t| t.id != "verb" && t.id != "a");
    s.tracks[0].strip = Strip::default();
    s.tracks[0].gain_db = 2.0;
    s.groups = vec![vca("v2", &["b", "n"], -1.0)];
    let mut n = track("n", TrackKind::Audio);
    n.gain_db = -9.0;
    n.output = Some("late".into());
    let mut late = track("late", TrackKind::Bus);
    late.output = Some("bus".into());
    s.tracks.insert(0, n.clone());
    s.tracks.insert(2, late.clone());
    validate(&s).unwrap();

    let mut h = History::default();
    recall(&mut h, &mut s, &kept);
    validate(&s).unwrap();
    let at = |id: &str| s.tracks.iter().find(|t| t.id == id).unwrap();
    assert_eq!(
        at("n"),
        &n,
        "a channel the scene does not know stays as it is"
    );
    assert_eq!(at("late"), &late);
    assert_eq!(at("b").gain_db, 0.0);
    assert!(at("b").strip.comp.key.is_none(), "its key is gone");
    assert!(!at("b").strip.comp.enabled);
    // the old VCA holds who is left; the new one keeps only the channel the scene does not know
    let who: Vec<(&str, Vec<&str>)> = s
        .groups
        .iter()
        .map(|g| {
            (
                g.id.as_str(),
                g.members.iter().map(|m| m.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(who, vec![("v1", vec!["b"]), ("v2", vec!["n"])]);
}

/// Whatever is added after a scene was kept, bringing it back never makes a loop or an invalid session.
#[test]
fn recalling_any_scene_in_any_routing_is_always_possible() {
    let mut x = 0x1234_5678_9abc_u64;
    let mut below = |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n as u64) as usize
    };
    let mut done = 0;
    for _ in 0..4000 {
        let mut s = Session::new("Mix", "test");
        s.id = "p".into();
        s.tracks = (0..6)
            .map(|k| track(&format!("b{k}"), TrackKind::Bus))
            .collect();
        s.tracks.push(track("master", TrackKind::Master));
        let mut wire = |s: &mut Session| {
            for i in 0..s.tracks.len() - 1 {
                let n = s.tracks.len() - 1;
                let to = s.tracks[below(n)].id.clone();
                let t = &mut s.tracks[i];
                t.output = (to != t.id && below(2) == 0).then_some(to);
                t.gain_db = -(below(20) as f64);
            }
        };
        wire(&mut s);
        if validate(&s).is_err() {
            continue;
        }
        let kept = mixer(&s);
        s.tracks.remove(1);
        s.tracks.insert(0, track("n0", TrackKind::Bus));
        s.tracks.insert(3, track("n1", TrackKind::Bus));
        wire(&mut s);
        for t in &mut s.tracks {
            if t.output.as_deref() == Some("b1") {
                t.output = None;
            }
        }
        if validate(&s).is_err() {
            continue;
        }
        let mut h = History::default();
        recall(&mut h, &mut s, &kept);
        validate(&s).unwrap();
        done += 1;
    }
    assert!(done > 100, "only {done} were tried");
}

#[test]
fn scenes_are_saved_with_the_session_and_checked() {
    let mut s = mix();
    s.scenes = vec![scenes::take(&s, "s1".into(), "Verse".into())];
    let text = serde_json::to_string(&s).unwrap();
    let back: Session = serde_json::from_str(&text).unwrap();
    assert_eq!(back, s);
    validate(&back).unwrap();
    for bad in 0..4 {
        let mut b = s.clone();
        match bad {
            0 => b.scenes[0].name = " ".into(),
            1 => b.scenes.push(b.scenes[0].clone()),
            2 => b.scenes[0].channels[0].gain_db = 99.0,
            _ => b.scenes[0].channels[0].strip.comp.ratio = 0.0,
        }
        assert!(validate(&b).unwrap_err().contains("scene"), "{bad}");
    }
}
