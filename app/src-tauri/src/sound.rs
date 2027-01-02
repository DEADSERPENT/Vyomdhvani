//! Sound that the Studio makes or examines by itself (M4): parts played by instruments, frozen and bounced tracks, the tone of a
//! channel or a file, and listening to a sound before it is used.

use crate::state::AppState;
use crate::studio::{prepare_file, prepare_files, Prepared, Studio, StudioDto, PALETTE, RATE};
use audio_analysis::tone::{self, Listener, Part, Tone, What};
use audio_engine::Engine;
use audio_timeline::{Live, MemoryMedia};
use serde::{Deserialize, Serialize};
use session_model::instrument::{Note, Recipe};
use session_model::{
    freeze, Clip, Command, Curve, Lane, Media, Point, Session, Target, Track, TrackKind,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{Manager, State};

type CmdResult<T> = Result<T, String>;

/// Worked-out audio that only the history still speaks of is let go once it takes more than this. It can be worked out again.
const SPARE_BYTES: usize = 512 << 20;

const PART: &str = "part-";
const TAKE: &str = "f-";

fn number(id: &str) -> u64 {
    let n = id.strip_prefix(PART).or_else(|| id.strip_prefix(TAKE));
    n.and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// The ids in a session of audio that was worked out.
fn worked_out(s: &Session) -> impl Iterator<Item = &str> {
    let parts = s.media.iter().filter(|m| m.recipe.is_some());
    let takes = s.tracks.iter().filter_map(|t| t.frozen.as_deref());
    parts.map(|m| m.id.as_str()).chain(takes)
}

/// What a part is put on.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PartEdit {
    /// The clip whose part it becomes, or none for a new clip.
    #[serde(default)]
    pub clip: Option<String>,
    /// Only for this clip, when others play the same part.
    #[serde(default)]
    pub alone: bool,
    /// For a new clip: its track, or none for a new one.
    #[serde(default)]
    pub track: Option<String>,
    #[serde(default)]
    pub at: u64,
    pub recipe: Recipe,
}

/// A clip whose part has changed: one that played all of it still does.
fn follow(c: &Clip, to: &str, old: u64, new: u64) -> Clip {
    let mut n = c.clone();
    n.media = to.into();
    if c.offset == 0 && c.length == old {
        n.length = new;
    } else {
        n.offset = c.offset.min(new.saturating_sub(1));
        n.length = c.length.min(new - n.offset).max(1);
    }
    n.fade_in = c.fade_in.min(n.length);
    n.fade_out = c.fade_out.min(n.length - n.fade_in);
    n
}

impl Studio {
    fn snapshot(&self) -> (Session, MemoryMedia) {
        let live = self.live();
        let g = live.lock();
        (g.session.clone(), g.media.clone())
    }

    /// Carry out an edit as one undo step. It is tried on a copy first, and what has to be worked out for it is worked out before the
    /// engine sees it, so nothing drops out while the work plays.
    pub(crate) fn commit(&mut self, label: &str, cmd: Command) -> CmdResult<()> {
        let (before, mut media) = self.snapshot();
        let mut after = before.clone();
        session_model::apply(&mut after, &cmd)?;
        session_model::validate(&after)?;
        freeze::check(&before, &after)?;
        let names = worked_out(&before).chain(worked_out(&after));
        self.worked = names.map(number).fold(self.worked, u64::max);
        audio_timeline::work_out(&after, &mut media);
        let live = self.live();
        let mut g = live.lock();
        self.history.exec(&mut g.session, label, cmd)?;
        g.media = media;
        drop(g);
        self.tidy();
        Ok(())
    }

    /// After a step through the history: audio that had been let go is worked out again.
    pub(crate) fn complete(&mut self) {
        let (s, mut media) = self.snapshot();
        if !audio_timeline::is_complete(&s, &media) {
            audio_timeline::work_out(&s, &mut media);
            self.live().lock().media = media;
        }
        self.tidy();
    }

    fn tidy(&self) {
        let live = self.live();
        let mut g = live.lock();
        let g = &mut *g;
        let used: Vec<&str> = worked_out(&g.session).collect();
        let spare = |id: &str| number(id) > 0 && !used.contains(&id);
        let mut bytes = 0;
        g.media.retain(|id, frames| {
            bytes += if spare(id) { frames * 8 } else { 0 };
            true
        });
        if bytes > SPARE_BYTES {
            g.media.retain(|id, _| !spare(id));
        }
    }

    /// The edits that freeze a track or free it.
    pub(crate) fn frozen(&self, s: &Session, id: &str, on: bool) -> CmdResult<Command> {
        if on {
            freeze::freeze(s, id, &|n| number(n) <= self.worked)
        } else {
            freeze::thaw(s, id)
        }
    }

    /// The edits that put new parts in the place of old ones, wherever those are played. `only` keeps it to one clip. The new parts are
    /// worked out here: a part is as long as it sounds.
    fn replace_parts(
        &mut self,
        s: &Session,
        new: Vec<(String, Recipe)>,
        only: Option<&str>,
    ) -> CmdResult<Vec<Command>> {
        let mut commands = Vec::new();
        let mut playlists = s.playlists.clone();
        let mut added = 0;
        for (old, recipe) in new {
            let i = (s.media.iter().position(|m| m.id == old)).ok_or("there is no such part")?;
            let media = self.make_part(recipe)?;
            let (id, frames) = (media.id.clone(), media.frames);
            commands.push(Command::InsertMedia {
                index: s.media.len() + added,
                media,
            });
            added += 1;
            let was = s.media[i].frames;
            let mine = |c: &&Clip| c.media == old && only.is_none_or(|o| o == c.id);
            for c in s.tracks.iter().flat_map(|t| &t.clips).filter(mine) {
                commands.push(Command::SetClip {
                    clip: follow(c, &id, was, frames),
                });
            }
            if only.is_none() {
                for c in playlists.iter_mut().flat_map(|p| &mut p.clips) {
                    if c.media == old {
                        *c = follow(c, &id, was, frames);
                    }
                }
                commands.push(Command::RemoveMedia { id: old });
                added -= 1;
            }
        }
        if playlists != s.playlists {
            // before the old parts go: a version may still play them
            commands.insert(0, Command::SetPlaylists { playlists });
        }
        Ok(commands)
    }

    /// Work out a part and give it an id. Its recordings are in the session's audio already.
    fn make_part(&mut self, recipe: Recipe) -> CmdResult<Media> {
        session_model::instrument::check(&recipe)?;
        let (s, media) = self.snapshot();
        let audio = audio_timeline::play_part(&recipe, s.sample_rate, &media);
        self.worked = worked_out(&s).map(number).fold(self.worked, u64::max) + 1;
        let id = format!("{PART}{}", self.worked);
        let frames = audio.len() as u64;
        self.live().lock().media.insert_frames(&id, Arc::new(audio));
        Ok(Media {
            id,
            path: String::new(),
            relative: None,
            sample_rate: s.sample_rate,
            channels: 2,
            frames,
            fingerprint: None,
            recipe: Some(Box::new(recipe)),
        })
    }

    /// The edits a new tempo brings: parts are played at it, and frozen tracks are taken again.
    pub(crate) fn at_tempo(&mut self, bpm: f64) -> CmdResult<Vec<Command>> {
        let (s, _) = self.snapshot();
        let new = (s.media.iter())
            .filter_map(|m| Some((m.id.clone(), m.recipe.as_deref()?.clone())))
            .filter(|(_, r)| r.bpm != bpm)
            .map(|(id, r)| (id, Recipe { bpm, ..r }))
            .collect();
        let mut commands = self.replace_parts(&s, new, None)?;
        commands.extend(freeze::again(&s, &|n| number(n) <= self.worked, &|_| true));
        Ok(commands)
    }

    /// Put a part on the timeline, or change the one a clip plays. Recordings it names by their path are in `files`. Returns the clip.
    pub fn set_part(&mut self, e: PartEdit, files: Vec<Prepared>) -> CmdResult<String> {
        self.rev += 1;
        let (s, media) = self.snapshot();
        let mut recipe = e.recipe;
        recipe.bpm = s.tempo.first().map_or(120.0, |t| t.bpm);
        let mut commands = Vec::new();
        for f in files {
            let held = s.media.iter().find(|m| {
                m.path == f.path && m.fingerprint == f.fingerprint && media.contains(&m.id)
            });
            let id = match held {
                Some(m) => m.id.clone(),
                None => self.fresh_id("m"),
            };
            for z in recipe.layers.iter_mut().flat_map(|l| &mut l.zones) {
                if z.media == f.path {
                    z.media = id.clone();
                }
            }
            if held.is_none() {
                let audio = audio_timeline::stereo(f.channels, &f.samples);
                self.live().lock().media.insert_frames(&id, audio);
                commands.push(Command::InsertMedia {
                    index: s.media.len() + commands.len(),
                    media: f.media(id),
                });
            }
        }
        // what the parts are made of comes before them
        let mut with = s.clone();
        for c in &commands {
            session_model::apply(&mut with, c)?;
        }
        let (label, clip) = if let Some(id) = e.clip {
            let c = (s.tracks.iter().flat_map(|t| &t.clips).find(|c| c.id == id))
                .ok_or("there is no such clip")?;
            let old = (s.media.iter().find(|m| m.id == c.media))
                .filter(|m| m.recipe.is_some())
                .ok_or("that clip plays a recording and not a part")?;
            if old.recipe.as_deref() == Some(&recipe) {
                return Ok(id);
            }
            let others = |p: &&Clip| p.media == old.id && p.id != id;
            let shared = (s.tracks.iter().flat_map(|t| &t.clips))
                .chain(s.playlists.iter().flat_map(|p| &p.clips))
                .find(others)
                .is_some();
            let only = (e.alone && shared).then_some(id.as_str());
            commands.extend(self.replace_parts(&with, vec![(old.id.clone(), recipe)], only)?);
            ("Change part", id)
        } else {
            let media = self.make_part(recipe)?;
            let id = self.fresh_id("c");
            let clip = Clip {
                id: id.clone(),
                media: media.id.clone(),
                start: e.at,
                offset: 0,
                length: media.frames,
                gain_db: 0.0,
                fade_in: 0,
                fade_out: 0,
                mute: false,
                reversed: false,
            };
            let name = media.recipe.as_ref().map(|r| r.name.clone());
            commands.push(Command::InsertMedia {
                index: with.media.len(),
                media,
            });
            commands.push(match e.track {
                Some(t) => session_model::edit::add_clip(&s, &t, clip)?,
                None => {
                    let audio = s.tracks.iter().filter(|t| t.kind == TrackKind::Audio);
                    let index = audio.count();
                    let name = name.filter(|n| !n.is_empty());
                    let track = Track {
                        clips: vec![clip],
                        colour: Some(PALETTE[index % PALETTE.len()].into()),
                        ..blank(
                            self.fresh_id("t"),
                            name.unwrap_or_else(|| format!("Track {}", index + 1)),
                        )
                    };
                    Command::InsertTrack { index, track }
                }
            });
            ("Add part", id)
        };
        self.commit(label, Command::Batch { commands })?;
        Ok(clip)
    }

    /// Print a track or a bus with its strip to a file, on a new track beside it that has its fader and its routing. The original stays,
    /// muted.
    pub fn bounce(&mut self, id: &str, dir: &Path) -> CmdResult<()> {
        self.rev += 1;
        let (s, media) = self.snapshot();
        let at = (s.tracks.iter().position(|t| t.id == id)).ok_or("there is no such channel")?;
        let t = &s.tracks[at];
        if t.kind == TrackKind::Master {
            return Err("The master is bounced with Export".into());
        }
        let audio = audio_timeline::take(&s, &media, id);
        let loud = |f: &[f32; 2]| f[0].abs().max(f[1].abs()) > 1e-6;
        let first = (audio.iter().position(loud))
            .ok_or_else(|| format!("{} has nothing to bounce", t.name))?;
        let last = audio.iter().rposition(loud).unwrap_or(first) + 1;
        let mut buf = audio_types::AudioBuffer::new(audio_types::AudioSpec::new(
            s.sample_rate,
            audio_types::ChannelLayout::Stereo,
        ));
        buf.samples = audio[first..last].iter().flatten().copied().collect();
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {dir:?}: {e}"))?;
        let stem = crate::stems::file_safe(&t.name, "Track");
        let path = (1..)
            .map(|n| dir.join(format!("{stem} bounce {n}.wav")))
            .find(|p| !p.exists())
            .ok_or("no name is free")?;
        audio_export::write_wav(&path, &buf, audio_export::WavFormat::Float32, false)
            .map_err(|e| e.to_string())?;
        let f = prepare_file(&path.display().to_string())?;
        let (mid, cid, tid) = (self.fresh_id("m"), self.fresh_id("c"), self.fresh_id("t"));
        let audio = audio_timeline::stereo(f.channels, &f.samples);
        self.live().lock().media.insert_frames(&mid, audio);
        let clip = Clip {
            id: cid,
            media: mid.clone(),
            start: first as u64,
            offset: 0,
            length: (last - first) as u64,
            gain_db: 0.0,
            fade_in: 0,
            fade_out: 0,
            mute: false,
            reversed: false,
        };
        let audio = s.tracks.iter().filter(|t| t.kind == TrackKind::Audio);
        let mut commands = vec![
            Command::InsertMedia {
                index: s.media.len(),
                media: f.media(mid),
            },
            Command::InsertTrack {
                index: (at + 1).min(audio.count()),
                track: Track {
                    gain_db: t.gain_db,
                    pan: t.pan,
                    mute: t.mute,
                    solo: t.solo,
                    colour: t.colour.clone(),
                    folder: t.folder.clone(),
                    output: t.output.clone(),
                    sends: t.sends.clone(),
                    clips: vec![clip],
                    place: t.place.clone(),
                    ..blank(tid.clone(), format!("{} bounce", t.name))
                },
            },
        ];
        // a VCA over the original is over this one too
        let mut groups = s.groups.clone();
        for g in &mut groups {
            if g.kind == session_model::GroupKind::Vca && g.members.iter().any(|m| m == id) {
                g.members.push(tid.clone());
            }
        }
        if groups != s.groups {
            commands.push(Command::SetGroups { groups });
        }
        let mut old = t.clone();
        old.mute = true;
        old.solo = false;
        commands.push(Command::SetTrack { track: old });
        let mut lanes = s.automation.len();
        for l in s.automation.iter().filter(|l| l.target.track == id) {
            let p = l.target.param.as_str();
            if ["gain", "pan", "mute"].contains(&p)
                || p.starts_with("send.")
                || p.starts_with("space.")
            {
                commands.push(Command::InsertLane {
                    index: lanes,
                    lane: Lane {
                        target: Target {
                            track: tid.clone(),
                            param: p.into(),
                        },
                        points: l.points.clone(),
                    },
                });
                lanes += 1;
            }
            if p == "mute" {
                commands.push(Command::SetLanePoints {
                    target: l.target.clone(),
                    points: vec![Point {
                        frame: 0,
                        value: 1.0,
                        curve: Curve::Step,
                    }],
                });
            }
        }
        self.commit(&format!("Bounce {}", t.name), Command::Batch { commands })
    }
}

/// An audio track with nothing on it.
fn blank(id: String, name: String) -> Track {
    Track {
        id,
        name,
        kind: TrackKind::Audio,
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

// ------------------------------------------------------------------------------------------------ tone

/// What is examined.
#[derive(Deserialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Subject {
    /// A channel as it is heard in the mix, after its fader. The master is the whole mix.
    Channel {
        id: String,
    },
    File {
        path: String,
    },
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PeakDto {
    pub hz: f64,
    pub db: f64,
    pub over: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MoveDto {
    pub what: &'static str,
    pub hz: f64,
    pub gain_db: f64,
    pub q: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ClashDto {
    pub from_hz: f64,
    pub to_hz: f64,
    pub share: f64,
    pub over: f64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OtherDto {
    pub name: String,
    pub levels: Vec<f64>,
    /// What the curve EQ is set to for the first to sound like this one, `b1` to `b31`.
    pub to_match: Vec<f64>,
    /// Where this one hides the first.
    pub hides: Vec<ClashDto>,
    /// Where the first hides this one.
    pub hidden: Vec<ClashDto>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ToneDto {
    pub name: String,
    /// The middle of each band, Hz.
    pub centres: Vec<f64>,
    pub levels: Vec<f64>,
    /// How alike the two sides are in each band, -1 to 1.
    pub alike: Vec<f64>,
    pub peaks: Vec<PeakDto>,
    pub moves: Vec<MoveDto>,
    pub other: Option<OtherDto>,
}

/// The tones heard last, so that looking at another side of the same sound is quick.
pub type Tones = Arc<Mutex<Vec<(String, Arc<Tone>)>>>;

fn hear(rate: u32, audio: &[[f32; 2]]) -> CmdResult<Tone> {
    let mut l = Listener::new(rate);
    audio.chunks(1 << 16).for_each(|b| l.hear(b));
    let t = l.finish();
    if t.is_silent() {
        return Err("is silent here".into());
    }
    Ok(t)
}

/// The tone of a channel or a file over a span of the work (a file is always heard whole), and its name.
fn tone_of(
    s: &Session,
    media: &MemoryMedia,
    rev: u64,
    kept: &Tones,
    what: &Subject,
    span: Option<(u64, u64)>,
) -> CmdResult<(String, Arc<Tone>)> {
    let (name, key) = match what {
        Subject::Channel { id } => {
            let t = s.tracks.iter().find(|t| t.id == *id);
            let t = t.ok_or("there is no such channel")?;
            (t.name.clone(), format!("{rev} {span:?} {id}"))
        }
        Subject::File { path } => {
            let stem = Path::new(path).file_stem();
            let name = stem.map(|n| n.to_string_lossy().into_owned());
            (name.unwrap_or_default(), format!("file {path}"))
        }
    };
    let held = |k: &Tones| {
        let g = k.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().find(|x| x.0 == key).map(|x| x.1.clone())
    };
    if let Some(t) = held(kept) {
        return Ok((name, t));
    }
    let heard = match what {
        Subject::Channel { id } => {
            let line = audio_timeline::Timeline::new(s);
            let (from, to) = span.unwrap_or((0, line.sound_end()));
            let audio = line.render_track(media, id, true, from, to.saturating_sub(from));
            hear(s.sample_rate, &audio)
        }
        Subject::File { path } => {
            let f = prepare_file(path)?;
            let mut one = MemoryMedia::new();
            one.insert("f", f.channels, &f.samples);
            drop(f);
            let audio = audio_timeline::MediaSource::whole(&one, "f").unwrap_or_default();
            hear(RATE, &audio)
        }
    };
    let t = Arc::new(heard.map_err(|e| format!("{name} {e}"))?);
    let mut g = kept.lock().unwrap_or_else(|e| e.into_inner());
    if g.len() >= 12 {
        g.remove(0);
    }
    g.push((key, t.clone()));
    Ok((name, t))
}

fn part_of(name: &str) -> Part {
    match name {
        "mono" => Part::Mono,
        "side" => Part::Side,
        "left" => Part::Left,
        "right" => Part::Right,
        _ => Part::Stereo,
    }
}

fn clashes(of: &Tone, by: &Tone) -> Vec<ClashDto> {
    tone::hidden(of, by)
        .into_iter()
        .map(|c| ClashDto {
            from_hz: c.from_hz,
            to_hz: c.to_hz,
            share: c.share,
            over: c.over,
        })
        .collect()
}

/// The furthest a match moves any band, dB.
const MOST_MATCH: f64 = 12.0;

#[allow(clippy::too_many_arguments)]
pub fn examine(
    s: &Session,
    media: &MemoryMedia,
    rev: u64,
    kept: &Tones,
    of: &Subject,
    other: Option<&Subject>,
    part: &str,
    span: Option<(u64, u64)>,
) -> CmdResult<ToneDto> {
    let (name, t) = tone_of(s, media, rev, kept, of, span)?;
    let part = part_of(part);
    let other = match other {
        Some(o) => {
            let (name, o) = tone_of(s, media, rev, kept, o, span)?;
            Some(OtherDto {
                name,
                levels: o.levels(part),
                to_match: t.match_to(&o, MOST_MATCH),
                hides: clashes(&t, &o),
                hidden: clashes(&o, &t),
            })
        }
        None => None,
    };
    Ok(ToneDto {
        name,
        centres: (0..tone::BANDS).map(tone::centre).collect(),
        levels: t.levels(part),
        alike: t.alike(),
        peaks: (t.peaks(part, 8).iter())
            .map(|p| PeakDto {
                hz: p.hz,
                db: p.db,
                over: p.over,
            })
            .collect(),
        moves: (t.suggest().iter())
            .map(|m| MoveDto {
                what: match m.what {
                    What::Rumble => "rumble",
                    What::Ring => "ring",
                    What::TooMuch => "tooMuch",
                    What::TooLittle => "tooLittle",
                },
                hz: m.hz,
                gain_db: m.gain_db,
                q: m.q,
            })
            .collect(),
        other,
    })
}

// ------------------------------------------------------------------------------------------------ commands

async fn off_thread<T: Send + 'static>(
    f: impl FnOnce() -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

/// Read the recordings a recipe names by path: those that are not the id of something in the session.
fn recordings(r: &Recipe, held: &[String]) -> CmdResult<Vec<Prepared>> {
    let mut paths: Vec<String> = (r.files().filter(|f| !held.iter().any(|h| h == f)))
        .map(String::from)
        .collect();
    paths.sort();
    paths.dedup();
    prepare_files(&paths)
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PartDto {
    pub studio: StudioDto,
    pub clip: String,
}

#[tauri::command]
pub async fn studio_part(app: tauri::AppHandle, edit: PartEdit) -> CmdResult<PartDto> {
    off_thread(move || {
        let state = app.state::<AppState>();
        let lock = || state.studio.lock().map_err(|_| "studio lock poisoned");
        let held = lock()?.media_ids();
        let files = recordings(&edit.recipe, &held)?;
        let mut s = lock()?;
        let clip = s.set_part(edit, files)?;
        Ok(PartDto {
            studio: s.dto(),
            clip,
        })
    })
    .await
}

#[tauri::command]
pub async fn studio_bounce(app: tauri::AppHandle, id: String) -> CmdResult<StudioDto> {
    off_thread(move || {
        let state = app.state::<AppState>();
        let mut s = state.studio.lock().map_err(|_| "studio lock poisoned")?;
        let dir = match s.recordings_beside_session() {
            Some(d) => d,
            None => (app.path().app_data_dir().map_err(|e| e.to_string())?).join("Recordings"),
        };
        s.bounce(&id, &dir)?;
        Ok(s.dto())
    })
    .await
}

#[tauri::command]
pub async fn studio_tone(
    state: State<'_, AppState>,
    of: Subject,
    other: Option<Subject>,
    part: String,
    span: Option<(u64, u64)>,
) -> CmdResult<ToneDto> {
    let (session, media, rev, kept) = {
        let s = state.studio.lock().map_err(|_| "studio lock poisoned")?;
        let (a, b) = s.snapshot();
        (a, b, s.rev, s.tones.clone())
    };
    let span = span.filter(|(a, b)| b > a);
    // one at a time, and only the one asked for last: listening to a whole song again and again must not crowd out the player
    static LAST: AtomicU64 = AtomicU64::new(0);
    static TURN: Mutex<()> = Mutex::new(());
    let mine = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    off_thread(move || {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        if LAST.load(Ordering::Relaxed) != mine {
            return Err("something else was asked for since".into());
        }
        examine(
            &session,
            &media,
            rev,
            &kept,
            &of,
            other.as_ref(),
            &part,
            span,
        )
    })
    .await
}

/// What is listened to by itself, beside whatever the work is doing.
#[derive(Deserialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Audition {
    File {
        path: String,
    },
    /// One note of an instrument.
    #[serde(rename_all = "camelCase")]
    Note {
        recipe: Recipe,
        pitch: u8,
        velocity: f64,
    },
    /// A whole part.
    Part {
        recipe: Recipe,
    },
}

fn sounding(r: &Recipe, state: &AppState) -> CmdResult<Arc<Live>> {
    session_model::instrument::check(r)?;
    let (session, mut media) = {
        let s = state.studio.lock().map_err(|_| "studio lock poisoned")?;
        s.snapshot()
    };
    let held: Vec<String> = session.media.iter().map(|m| m.id.clone()).collect();
    for f in recordings(r, &held)? {
        media.insert(&f.path, f.channels, &f.samples);
    }
    let audio = audio_timeline::play_part(r, RATE, &media);
    let mut s = Session::new("Audition", "");
    s.sample_rate = RATE;
    let frames = audio.len() as u64;
    let clip = Clip {
        id: "c".into(),
        media: "a".into(),
        start: 0,
        offset: 0,
        length: frames,
        gain_db: 0.0,
        fade_in: 0,
        fade_out: 0,
        mute: false,
        reversed: false,
    };
    s.tracks = vec![
        Track {
            clips: vec![clip],
            ..blank("t".into(), "Audition".into())
        },
        Track {
            kind: TrackKind::Master,
            ..blank("master".into(), "Master".into())
        },
    ];
    let mut one = MemoryMedia::new();
    one.insert_frames("a", Arc::new(audio));
    Ok(Live::new(s, one))
}

/// Play a sound by itself, in the place of the one before; nothing stops it. Returns how long it lasts, in seconds.
#[tauri::command]
pub async fn audition(app: tauri::AppHandle, what: Option<Audition>) -> CmdResult<f64> {
    off_thread(move || {
        let state = app.state::<AppState>();
        let lock = || state.audition.lock().map_err(|_| "audition lock poisoned");
        let Some(what) = what else {
            *lock()? = None;
            return Ok(0.0);
        };
        let live = match &what {
            Audition::File { path } => {
                crate::commands::ensure_audio(Path::new(path))?;
                None
            }
            Audition::Part { recipe } => Some(sounding(recipe, &state)?),
            Audition::Note {
                recipe,
                pitch,
                velocity,
            } => {
                let mut r = recipe.clone();
                // held for half a second, whatever the tempo
                (r.bpm, r.pattern.steps) = (120.0, 1);
                (r.pattern.per_beat, r.pattern.repeats, r.pattern.swing) = (1, 1, 0.0);
                r.pattern.notes = vec![Note {
                    step: 0,
                    length: 1.0,
                    pitch: *pitch,
                    velocity: *velocity,
                }];
                Some(sounding(&r, &state)?)
            }
        };
        let sink = (state.engine.lock().map_err(|_| "engine lock poisoned")?)
            .sink()
            .clone();
        let mut slot = lock()?;
        let mut e = Engine::new(sink);
        let quiet = std::env::var("VYOM_SILENT_AUDITION").is_ok_and(|v| v == "1");
        e.set_volume(if quiet { 0.0 } else { 1.0 });
        let info = match (&what, live) {
            (Audition::File { path }, _) => e.load(&PathBuf::from(path))?,
            (_, Some(l)) => e.load_timeline(l)?,
            _ => return Err("there is nothing to play".into()),
        };
        e.play()?;
        *slot = Some(e);
        Ok(info.duration_secs.unwrap_or(0.0))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::Op;
    use session_model::instrument::{Layer, Pattern, Zone};

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vyom-sound-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Noise that is the same each time, written to a file.
    fn noise(dir: &Path, name: &str, frames: usize, level: f32) -> String {
        let mut x = 0x2545_f491u32;
        let mut buf = audio_types::AudioBuffer::new(audio_types::AudioSpec::new(
            RATE,
            audio_types::ChannelLayout::Stereo,
        ));
        buf.samples = (0..frames * 2)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x as f32 / u32::MAX as f32 * 2.0 - 1.0) * level
            })
            .collect();
        let p = dir.join(format!("{name}.wav"));
        audio_export::write_wav(&p, &buf, audio_export::WavFormat::Float32, true).unwrap();
        p.display().to_string()
    }

    fn recipe(kind: &str) -> Recipe {
        Recipe {
            name: "Line".into(),
            bpm: 99.0,
            pattern: Pattern {
                steps: 8,
                per_beat: 4,
                repeats: 1,
                swing: 0.0,
                notes: (0..4)
                    .map(|k| Note {
                        step: k * 2,
                        length: 1.0,
                        pitch: 48 + k as u8 * 5,
                        velocity: 0.8,
                    })
                    .collect(),
            },
            layers: vec![Layer::new(kind)],
        }
    }

    fn edit(recipe: Recipe) -> PartEdit {
        PartEdit {
            clip: None,
            alone: false,
            track: None,
            at: 0,
            recipe,
        }
    }

    fn sound(s: &Studio) -> Vec<f32> {
        let (session, media) = s.snapshot();
        let line = audio_timeline::Timeline::new(&session);
        line.render_offline(&media, 0, line.sound_end(), 2048)
    }

    fn state(s: &Studio) -> Session {
        s.snapshot().0
    }

    fn tempo(bpm: f64) -> Op {
        Op::Tempo {
            bpm,
            numerator: 4,
            denominator: 4,
        }
    }

    #[test]
    fn a_part_is_made_changed_undone_and_saved_without_its_sound() {
        let dir = folder("part");
        let mut s = Studio::new();
        let c1 = s.set_part(edit(recipe("analog")), vec![]).unwrap();
        assert_eq!(s.dto().media[0].recipe.as_ref().unwrap().bpm, 120.0);
        let first = (state(&s), sound(&s));
        assert!(first.1.iter().any(|v| v.abs() > 0.05));
        // two clips of one part change together, or one of them alone
        s.do_op(Op::Duplicate {
            clip: c1.clone(),
            at: 200_000,
            track: None,
        })
        .unwrap();
        let mut e = edit(recipe("fm"));
        e.clip = Some(c1.clone());
        s.set_part(e.clone(), vec![]).unwrap();
        let clips = |s: &Studio| state(s).tracks[0].clips.clone();
        assert_eq!(clips(&s)[0].media, clips(&s)[1].media);
        assert_eq!(state(&s).media.len(), 1);
        assert_eq!(clips(&s)[0].length, state(&s).media[0].frames);
        e.recipe = recipe("wavetable");
        e.alone = true;
        s.set_part(e, vec![]).unwrap();
        assert_ne!(clips(&s)[0].media, clips(&s)[1].media);
        assert_eq!(state(&s).media.len(), 2);
        let last = (state(&s), sound(&s));
        for _ in 0..3 {
            s.undo().unwrap();
        }
        assert_eq!(state(&s), first.0);
        assert!(sound(&s) == first.1);
        for _ in 0..3 {
            s.redo().unwrap();
        }
        assert!(state(&s) == last.0 && sound(&s) == last.1);
        // the file holds the recipes and comes back as the same sound; the archive copies no file for them
        let file = dir.join("work.vydsession");
        s.save(&file).unwrap();
        assert!(std::fs::metadata(&file).unwrap().len() < 20_000);
        let mut again = Studio::new();
        again.open(&file).unwrap();
        assert!(again.dto().missing.is_empty());
        assert!(sound(&again) == last.1);
        let kept = crate::studio::write_archive(state(&s), Some(&dir), &dir.join("a")).unwrap();
        assert_eq!(kept.files, 0);
        // let go and worked out again, it is still the same
        s.live().lock().media.retain(|_, _| false);
        s.undo().unwrap();
        s.redo().unwrap();
        assert!(sound(&s) == last.1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_tempo_plays_parts_at_it_and_takes_frozen_tracks_again() {
        let mut s = Studio::new();
        s.set_part(edit(recipe("analog")), vec![]).unwrap();
        let id = state(&s).tracks[0].id.clone();
        s.do_op(Op::Freeze {
            id: id.clone(),
            on: true,
        })
        .unwrap();
        let slow = (state(&s), sound(&s));
        s.do_op(tempo(180.0)).unwrap();
        let fast = state(&s);
        assert_eq!(fast.media[0].recipe.as_ref().unwrap().bpm, 180.0);
        assert!(fast.media[0].frames < slow.0.media[0].frames);
        assert_ne!(fast.tracks[0].frozen, slow.0.tracks[0].frozen);
        let frozen = sound(&s);
        s.do_op(Op::Freeze { id, on: false }).unwrap();
        assert!(sound(&s) == frozen, "the new take is the new sound");
        s.undo().unwrap();
        s.undo().unwrap();
        assert!(state(&s) == slow.0 && sound(&s) == slow.1);
    }

    #[test]
    fn a_frozen_track_refuses_what_its_take_holds() {
        let dir = folder("frozen");
        let files = prepare_files(&[noise(&dir, "a", 48_000, 0.3)]).unwrap();
        let mut s = Studio::new();
        s.import(files, None).unwrap();
        let t = state(&s).tracks[0].clone();
        let mut strip = t.strip.clone();
        strip.comp.enabled = true;
        strip.reverb.enabled = true;
        strip.rack = vec![session_model::rack::Insert {
            id: "e-1".into(),
            kind: "filter".into(),
            enabled: true,
            values: Default::default(),
            key: None,
            media: None,
            preset: None,
        }];
        let lane = |param: &str, value: f64| Op::Lane {
            track: t.id.clone(),
            param: param.into(),
            points: vec![Point {
                frame: 0,
                value,
                curve: Curve::Linear,
            }],
        };
        let set = |strip: &session_model::Strip| Op::SetStrip {
            id: t.id.clone(),
            strip: Box::new(strip.clone()),
        };
        s.do_op(set(&strip)).unwrap();
        let live = sound(&s);
        let freeze = |on| Op::Freeze {
            id: t.id.clone(),
            on,
        };
        s.do_op(freeze(true)).unwrap();
        assert!(sound(&s) == live);
        strip.comp.ratio = 9.0;
        let cut = Op::Split {
            clip: t.clips[0].id.clone(),
            at: 100,
        };
        let lanes = [lane("rack.e-1.freq", 300.0), lane("fx.comp.ratio", 2.0)];
        for op in [set(&strip), cut, freeze(true)].into_iter().chain(lanes) {
            let was = state(&s);
            let e = s.do_op(op).unwrap_err();
            assert!(e.contains("frozen"), "{e}");
            assert_eq!(state(&s), was);
        }
        let arm = crate::record::Arm {
            track: Some(t.id.clone()),
            input: None,
            first: 0,
            channels: 0,
        };
        assert!(s.name_arms(vec![arm]).is_err());
        // its level is free, by hand and by automation
        s.do_op(lane("gain", -6.0)).unwrap();
        s.do_op(freeze(false)).unwrap();
        s.do_op(set(&strip)).unwrap();
        assert!(sound(&s) != live);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bounced_track_sounds_like_the_one_it_was() {
        let dir = folder("bounce");
        let files =
            prepare_files(&[noise(&dir, "a", 60_000, 0.3), noise(&dir, "b", 40_000, 0.2)]).unwrap();
        let mut s = Studio::new();
        s.import(files, Some(5_000)).unwrap();
        let t = state(&s).tracks[0].clone();
        let mut strip = t.strip.clone();
        strip.limiter.enabled = true;
        strip.input_gain_db = 12.0;
        s.do_op(Op::SetStrip {
            id: t.id.clone(),
            strip: Box::new(strip),
        })
        .unwrap();
        s.do_op(Op::SetTrack {
            id: t.id.clone(),
            name: None,
            gain_db: Some(-7.0),
            pan: Some(0.4),
            mute: None,
            solo: None,
        })
        .unwrap();
        s.do_op(Op::Lane {
            track: t.id.clone(),
            param: "gain".into(),
            points: vec![
                Point {
                    frame: 6_000,
                    value: -7.0,
                    curve: Curve::Linear,
                },
                Point {
                    frame: 50_000,
                    value: 0.0,
                    curve: Curve::Linear,
                },
            ],
        })
        .unwrap();
        let (was, live) = (state(&s), sound(&s));
        s.bounce(&t.id, &dir.join("Recordings")).unwrap();
        let now = state(&s);
        assert_eq!(now.tracks.len(), was.tracks.len() + 1);
        assert!(now.tracks[0].mute && now.tracks[1].strip.is_default());
        assert!(Path::new(&now.media.last().unwrap().path).is_file());
        let after = sound(&s);
        let apart = live.iter().zip(&after).map(|(a, b)| (a - b).abs());
        assert!(apart.fold(0.0, f32::max) < 1e-6);
        s.undo().unwrap();
        assert_eq!(state(&s), was);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sampler_brings_its_recordings_into_the_session_once() {
        let dir = folder("sampler");
        let hit = noise(&dir, "hit", 4_000, 0.5);
        let mut r = recipe("sampler");
        r.layers[0].zones = vec![Zone {
            media: hit.clone(),
            root: 60,
            low: 0,
            high: 127,
            soft: 0.0,
            loud: 1.0,
            gain_db: 0.0,
        }];
        let mut s = Studio::new();
        for at in [0, 100_000] {
            let mut e = edit(r.clone());
            e.at = at;
            let files = recordings(&e.recipe, &s.media_ids()).unwrap();
            assert_eq!(files.len(), 1);
            s.set_part(e, files).unwrap();
        }
        let now = state(&s);
        let held = now.media.iter().filter(|m| m.recipe.is_none()).count();
        assert_eq!((held, now.media.len()), (1, 3));
        assert!(sound(&s)[..8_000].iter().any(|v| v.abs() > 0.05));
        // it goes into the archive with the work
        let kept = crate::studio::write_archive(now, None, &dir.join("a")).unwrap();
        assert_eq!(kept.files, 1);
        let mut there = Studio::new();
        std::fs::remove_file(&hit).unwrap();
        there.open(Path::new(&kept.session)).unwrap();
        assert!(sound(&there) == sound(&s));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tone_of_channels_and_files_is_compared() {
        let dir = folder("tone");
        let quiet = noise(&dir, "quiet", 96_000, 0.1);
        let files = prepare_files(&[noise(&dir, "a", 96_000, 0.4), quiet.clone()]).unwrap();
        let mut s = Studio::new();
        s.import(files, None).unwrap();
        let (session, media) = s.snapshot();
        let kept = Tones::default();
        let look = |of: &Subject, other: Option<&Subject>| {
            examine(&session, &media, s.rev, &kept, of, other, "stereo", None)
        };
        let [a, b] = [0, 1].map(|k| Subject::Channel {
            id: session.tracks[k].id.clone(),
        });
        let t = look(&a, Some(&Subject::File { path: quiet })).unwrap();
        assert_eq!((t.levels.len(), t.centres.len()), (120, 120));
        let o = t.other.unwrap();
        // the same noise, 12 dB apart: the level differs and there is nothing to match
        let apart = t.levels[60] - o.levels[60];
        assert!((apart - 12.04).abs() < 0.1, "{apart}");
        assert!(o.to_match.len() == 31 && o.to_match.iter().all(|v| v.abs() < 0.3));
        let t = look(&b, Some(&a)).unwrap();
        assert!(!t.other.unwrap().hides.is_empty());
        let master = Subject::Channel {
            id: "master".into(),
        };
        look(&master, None).unwrap();
        assert_eq!(kept.lock().unwrap().len(), 4);
        // a silent channel says so
        s.do_op(Op::SetTrack {
            id: session.tracks[1].id.clone(),
            name: None,
            gain_db: None,
            pan: None,
            mute: Some(true),
            solo: None,
        })
        .unwrap();
        let (session, media) = s.snapshot();
        let e = examine(&session, &media, s.rev, &kept, &b, None, "mono", None).unwrap_err();
        assert!(e.contains("silent"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
