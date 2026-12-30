//! Instruments (M4): turns a [`Recipe`] into audio.
//!
//! A part is worked out ahead and then played like a file, so nothing here runs against the clock and nothing is traded for speed:
//! waves are built from their harmonics and never hold one above half the rate, FM runs at four times the rate, and recordings are
//! moved in pitch with a long windowed sinc. The same recipe always gives the same samples: what sounds random is counted from the
//! note it belongs to.

mod sample;
mod synth;
mod wave;

use audio_dsp::db_to_lin;
use session_model::instrument::{Layer, Recipe};
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_4, SQRT_2};
use std::sync::{Arc, Mutex};

pub type Frame = [f32; 2];
/// A recording at the session rate.
pub type Audio = Arc<Vec<Frame>>;

/// Quieter than this, a sound has ended: -100 dB.
const SILENT: f64 = 1e-5;
/// However long a sound rings, it is let go after this many seconds.
const LONGEST_TAIL: f64 = 30.0;

/// One note of one sound.
pub(crate) struct Voice<'a> {
    pub rate: f64,
    pub layer: &'a Layer,
    /// Semitones, 69 is 440 Hz.
    pub pitch: f64,
    pub velocity: f64,
    /// How long the key is down, seconds.
    pub held: f64,
    pub seed: u64,
    pub waves: &'a wave::Waves,
}

impl Voice<'_> {
    fn get(&self, name: &str) -> f64 {
        self.layer.get(name)
    }

    fn env(&self) -> Env {
        Env::new(
            self.rate,
            [
                self.get("attack"),
                self.get("decay"),
                self.get("sustain"),
                self.get("release"),
            ],
            self.held,
        )
    }

    /// How loud the note is for how hard it was struck.
    fn touch(&self) -> f64 {
        let v = self.get("velocity");
        1.0 - v + v * self.velocity * self.velocity
    }
}

pub(crate) fn hz(pitch: f64) -> f64 {
    440.0 * 2f64.powf((pitch - 69.0) / 12.0)
}

/// Equal power, and unity in the middle.
pub(crate) fn pan(p: f64) -> [f64; 2] {
    let a = (p.clamp(-1.0, 1.0) + 1.0) * FRAC_PI_4;
    [a.cos() * SQRT_2, a.sin() * SQRT_2]
}

/// Attack, decay, sustain, release. The attack is a straight line; the rest fall the way things that ring do.
pub(crate) struct Env {
    level: f64,
    up: f64,
    fall: f64,
    sustain: f64,
    let_go: f64,
    held: usize,
    at: usize,
    rising: bool,
}

impl Env {
    /// Times in ms; `held` in seconds.
    pub fn new(rate: f64, [a, d, s, r]: [f64; 4], held: f64) -> Self {
        // the time is what it takes to cover all but 1 % of the way
        let fall = |ms: f64| (-4.6 / (ms * 1e-3 * rate)).exp();
        Self {
            level: 0.0,
            up: 1.0 / (a * 1e-3 * rate).max(1.0),
            fall: fall(d),
            sustain: s,
            let_go: fall(r),
            held: (held * rate) as usize,
            at: 0,
            rising: true,
        }
    }

    pub fn next(&mut self) -> f64 {
        if self.at >= self.held {
            self.level *= self.let_go;
        } else if self.rising {
            self.level += self.up;
            if self.level >= 1.0 {
                self.level = 1.0;
                self.rising = false;
            }
        } else {
            self.level = self.sustain + (self.level - self.sustain) * self.fall;
        }
        self.at += 1;
        self.level
    }

    /// It has nothing more to say.
    pub fn done(&self) -> bool {
        self.level < SILENT && (self.at > self.held || (!self.rising && self.sustain < SILENT))
    }
}

/// What tells two notes apart: which sound, pitch, strength, length, and which of its takes.
type Key = (usize, u8, u64, u64, u64);

/// The audio of a part: at least as long as its pattern, and on until what rings after it is over. `file` gives the recordings it
/// plays. Nothing is limited: like any track it can go over full scale and be turned down.
pub fn render(r: &Recipe, rate: u32, file: &(dyn Fn(&str) -> Option<Audio> + Sync)) -> Vec<Frame> {
    let fs = rate as f64;
    let step = r.step_secs();
    let p = &r.pattern;
    let whole = (r.secs() * fs).round() as usize;
    // every different note once, and where it is heard
    let mut places: HashMap<Key, Vec<usize>> = HashMap::new();
    let mut count = [0u64; 128];
    for turn in 0..p.repeats {
        for n in &p.notes {
            let late = if n.step % 2 == 1 { p.swing } else { 0.0 };
            let at = ((turn * p.steps + n.step) as f64 + late) * step;
            let nth = &mut count[n.pitch as usize & 127];
            for (i, l) in r.layers.iter().enumerate() {
                if !l.enabled || n.pitch < l.low || n.pitch > l.high {
                    continue;
                }
                // sounds with chance in them come in a few takes, so a run of hits does not sound like a machine
                let take = match l.kind.as_str() {
                    "noise" | "grains" => *nth % 4,
                    _ => 0,
                };
                let key = (i, n.pitch, n.velocity.to_bits(), n.length.to_bits(), take);
                places
                    .entry(key)
                    .or_default()
                    .push((at * fs).round() as usize);
            }
            *nth += 1;
        }
    }
    let mut todo: Vec<(Key, Vec<usize>)> = places.into_iter().collect();
    // sums of floats depend on their order: keep it the same
    todo.sort_by_key(|x| x.0);
    let waves = wave::Waves::default();
    let hands = std::thread::available_parallelism().map_or(1, |c| c.get() / 2);
    let mut out = vec![[0.0f32; 2]; whole.max(1)];
    // a few at a time, so that a part of thousands of long notes does not hold them all in memory
    let mut rest = &todo[..];
    while !rest.is_empty() {
        let mut secs = 0.0;
        let n = (rest.iter())
            .take_while(|((layer, _, _, length, _), _)| {
                let first = secs == 0.0;
                secs += f64::from_bits(*length) * step + longest(&r.layers[*layer], fs, file);
                first || secs <= AT_ONCE
            })
            .count();
        let (batch, later) = rest.split_at(n);
        rest = later;
        mix(
            &mut out,
            batch,
            &|key| {
                let (layer, pitch, velocity, length, take) = key;
                let l = &r.layers[*layer];
                play(
                    &Voice {
                        rate: fs,
                        layer: l,
                        pitch: *pitch as f64 + l.transpose as f64,
                        velocity: f64::from_bits(*velocity),
                        held: f64::from_bits(*length) * step,
                        seed: (*layer as u64 + 1) * 7919 + *pitch as u64 * 131 + *take * 104_729,
                        waves: &waves,
                    },
                    file,
                )
            },
            hands,
        );
    }
    let heard = out
        .iter()
        .rposition(|f| f[0].abs().max(f[1].abs()) as f64 > SILENT)
        .map_or(0, |k| k + 1);
    out.truncate(heard.max(whole).max(1));
    out
}

/// Notes are worked out together until they come to this many seconds.
const AT_ONCE: f64 = 1200.0;

/// How long a sound may go on once its key is up, seconds.
fn longest(l: &Layer, rate: f64, file: &dyn Fn(&str) -> Option<Audio>) -> f64 {
    let rings = (l.get("release") * 2.5e-3).min(LONGEST_TAIL);
    let long = |z: &session_model::instrument::Zone| file(&z.media).map_or(0, |a| a.len());
    match l.kind == "sampler" && l.get("whole") > 0.5 {
        true => rings + l.zones.iter().map(long).max().unwrap_or(0) as f64 / rate,
        false => rings,
    }
}

/// Work out the sounds of `batch` on several threads, and lay each where it is heard, always in the same order.
fn mix(
    out: &mut Vec<Frame>,
    batch: &[(Key, Vec<usize>)],
    make: &(dyn Fn(&Key) -> Vec<Frame> + Sync),
    hands: usize,
) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let made: Vec<Mutex<Vec<Frame>>> = batch.iter().map(|_| Mutex::default()).collect();
    std::thread::scope(|s| {
        for _ in 0..hands.clamp(1, 8).min(batch.len()) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((key, _)) = batch.get(i) else {
                    return;
                };
                let audio = make(key);
                *made[i].lock().unwrap_or_else(|e| e.into_inner()) = audio;
            });
        }
    });
    for ((_, at), audio) in batch.iter().zip(made) {
        let audio = audio.into_inner().unwrap_or_else(|e| e.into_inner());
        for &a in at {
            if out.len() < a + audio.len() {
                out.resize(a + audio.len(), [0.0; 2]);
            }
            for (o, x) in out[a..].iter_mut().zip(&audio) {
                o[0] += x[0];
                o[1] += x[1];
            }
        }
    }
}

fn play(v: &Voice, file: &dyn Fn(&str) -> Option<Audio>) -> Vec<Frame> {
    let mut out = match v.layer.kind.as_str() {
        "analog" => synth::analog(v),
        "fm" => synth::fm(v),
        "wavetable" => synth::wavetable(v),
        "tone" => synth::tone(v),
        "noise" => synth::noise(v),
        "sampler" => sample::sampler(v, file),
        "grains" => sample::grains(v, file),
        _ => Vec::new(),
    };
    let g = db_to_lin(v.layer.gain_db) * v.touch();
    let [l, r] = pan(v.layer.pan).map(|p| (p * g) as f32);
    for f in &mut out {
        f[0] *= l;
        f[1] *= r;
    }
    out
}

/// Run a voice until its envelope is over: `tick(envelope, frame)`.
pub(crate) fn run(v: &Voice, mut tick: impl FnMut(f64, usize) -> [f64; 2]) -> Vec<Frame> {
    let mut env = v.env();
    let most = ((v.held + LONGEST_TAIL) * v.rate) as usize;
    let mut out = Vec::with_capacity(((v.held + 0.3) * v.rate) as usize);
    while out.len() < most && !env.done() {
        let e = env.next();
        out.push(tick(e, out.len()).map(|x| x as f32));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_dsp::rack::Fft;
    use session_model::instrument::{check, Note, Pattern, Zone, KINDS};

    const RATE: u32 = 48_000;

    fn part(layers: Vec<Layer>, notes: &[(u32, f64, u8)]) -> Recipe {
        Recipe {
            name: String::new(),
            bpm: 120.0,
            pattern: Pattern {
                steps: 16,
                per_beat: 4,
                repeats: 1,
                swing: 0.0,
                notes: notes
                    .iter()
                    .map(|&(step, length, pitch)| Note {
                        step,
                        length,
                        pitch,
                        velocity: 1.0,
                    })
                    .collect(),
            },
            layers,
        }
    }

    fn silent(_: &str) -> Option<Audio> {
        None
    }

    /// The level of each bin of a steady stretch, dB, with a window whose sides are far down.
    fn spectrum(x: &[Frame], from: usize) -> Vec<f64> {
        let n = 32_768;
        let (mut re, mut im): (Vec<f64>, Vec<f64>) = (0..n)
            .map(|i| {
                let a = 2.0 * std::f64::consts::PI * i as f64 / n as f64;
                let w = 0.358_75 - 0.488_29 * a.cos() + 0.141_28 * (2.0 * a).cos()
                    - 0.011_68 * (3.0 * a).cos();
                (x[from + i][0] as f64 * w, 0.0)
            })
            .unzip();
        Fft::new(n).forward(&mut re, &mut im);
        (0..n / 2)
            .map(|k| 10.0 * (re[k] * re[k] + im[k] * im[k] + 1e-30).log10())
            .collect()
    }

    /// The loudest thing that is not a harmonic of `f`, under the loudest one that is.
    fn worst_stray(s: &[f64], f: f64) -> f64 {
        let hz = RATE as f64 / (2 * s.len()) as f64;
        let top = s.iter().copied().fold(f64::MIN, f64::max);
        let stray = (8..s.len()).filter(|&k| {
            let h = k as f64 * hz / f;
            (h - h.round()).abs() * f > 9.0 * hz || h < 0.5
        });
        stray.map(|k| s[k]).fold(f64::MIN, f64::max) - top
    }

    fn sine(freq: f64, secs: f64) -> Audio {
        let n = (secs * RATE as f64) as usize;
        Arc::new(
            (0..n)
                .map(|i| {
                    let x = (2.0 * std::f64::consts::PI * freq * i as f64 / RATE as f64).sin();
                    [0.5 * x as f32; 2]
                })
                .collect(),
        )
    }

    fn zone(root: u8, low: u8, high: u8) -> Zone {
        Zone {
            media: "m".into(),
            root,
            low,
            high,
            soft: 0.0,
            loud: 1.0,
            gain_db: 0.0,
        }
    }

    #[test]
    fn every_instrument_sounds_ends_and_is_the_same_each_time() {
        let src = sine(261.63, 1.0);
        let file = |_: &str| Some(src.clone());
        for k in KINDS {
            let mut l = Layer::new(k.id);
            if session_model::instrument::plays_files(k.id) {
                l.zones = vec![zone(60, 0, 127)];
            }
            let r = part(vec![l], &[(0, 4.0, 60), (4, 2.0, 67), (8, 2.0, 60)]);
            check(&r).unwrap();
            let a = render(&r, RATE, &file);
            let peak = a.iter().flatten().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(a.iter().flatten().all(|x| x.is_finite()), "{}", k.id);
            assert!((0.05..2.0).contains(&peak), "{}: peak {peak}", k.id);
            assert!(a.len() >= 96_000, "{} is as long as its pattern", k.id);
            assert!(a.len() < 96_000 * 4, "{} ends: {}", k.id, a.len());
            assert!(a == render(&r, RATE, &file), "{} differs", k.id);
        }
    }

    /// Every setting at both ends of its range, with everything else as it comes.
    #[test]
    fn no_setting_breaks_a_sound() {
        let src = sine(261.63, 0.3);
        let file = |_: &str| Some(src.clone());
        for k in KINDS {
            for s in k.settings {
                for v in [s.min, s.max] {
                    let mut l = Layer::new(k.id).with(s.id, v);
                    if session_model::instrument::plays_files(k.id) {
                        l.zones = vec![zone(60, 0, 127)];
                    }
                    let mut r = part(vec![l], &[(0, 1.0, 36), (2, 1.0, 96)]);
                    r.bpm = 240.0;
                    let a = render(&r, RATE, &file);
                    let peak = a.iter().flatten().fold(0.0f32, |m, x| m.max(x.abs()));
                    assert!(
                        a.iter().flatten().all(|x| x.is_finite()) && peak < 8.0,
                        "{}.{} at {v}: peak {peak}",
                        k.id,
                        s.id
                    );
                }
            }
        }
    }

    #[test]
    fn waves_hold_nothing_but_their_harmonics() {
        let held = |l: Layer| {
            l.with("sustain", 1.0)
                .with("attack", 1.0)
                .with("velocity", 0.0)
        };
        let analog = |wave: f64| {
            held(Layer::new("analog"))
                .with("wave1", wave)
                .with("blend", 0.0)
                .with("cutoff", 20_000.0)
                .with("fAmount", 0.0)
                .with("res", 0.0)
        };
        let mut worst = Vec::new();
        for (name, l) in [
            ("saw", analog(0.0)),
            ("pulse", analog(1.0)),
            ("triangle", analog(2.0)),
            ("square tone", held(Layer::new("tone")).with("wave", 3.0)),
            (
                "wavetable",
                held(Layer::new("wavetable"))
                    .with("position", 1.0)
                    .with("move", 0.0)
                    .with("voices", 1.0),
            ),
            (
                "fm",
                held(Layer::new("fm"))
                    .with("mSustain", 1.0)
                    .with("amount2", 5.0),
            ),
        ] {
            for pitch in [57u8, 93, 103] {
                let a = render(&part(vec![l.clone()], &[(0, 16.0, pitch)]), RATE, &silent);
                let stray = worst_stray(&spectrum(&a, 20_000), hz(pitch as f64));
                worst.push((name, pitch, stray));
            }
        }
        for (name, pitch, stray) in &worst {
            println!("{name} at {:.0} Hz: {stray:.1} dB", hz(*pitch as f64));
        }
        assert!(worst.iter().all(|w| w.2 < -80.0), "{worst:?}");
    }

    #[test]
    fn a_note_has_its_pitch_place_and_length() {
        let l = Layer::new("tone").with("attack", 0.5).with("release", 1.0);
        let r = part(vec![l], &[(4, 2.0, 69)]);
        let a = render(&r, RATE, &silent);
        let first = a.iter().position(|f| f[0].abs() > 1e-4).unwrap();
        assert!((24_000..24_010).contains(&first), "starts at {first}");
        let last = a.iter().rposition(|f| f[0].abs() > 1e-2).unwrap();
        assert!((36_000 - 60..36_060).contains(&last), "ends at {last}");
        let ups = (24_000..36_000)
            .filter(|&i| a[i - 1][0] <= 0.0 && a[i][0] > 0.0)
            .count();
        assert!(
            (109..=111).contains(&ups),
            "{ups} turns in a quarter second"
        );
        // off beats late by half a step, and the pattern again
        let mut r = part(vec![Layer::new("tone")], &[(1, 0.5, 69)]);
        r.pattern.swing = 0.5;
        r.pattern.repeats = 2;
        let a = render(&r, RATE, &silent);
        let first = a.iter().position(|f| f[0].abs() > 1e-4).unwrap();
        assert!((9_000..9_010).contains(&first), "{first}");
        assert!(a.len() >= 192_000 && a[9_100..12_000] == a[105_100..108_000]);
    }

    #[test]
    fn a_sampler_plays_what_was_recorded_and_moves_its_pitch_cleanly() {
        let src: Audio = Arc::new(
            (0..RATE as usize)
                .map(|i| {
                    let x = (i as f32 * 0.7).sin() * 0.3 + (i as f32 * 2.9).sin() * 0.2;
                    [x, -x * 0.5]
                })
                .collect(),
        );
        let file = |_: &str| Some(src.clone());
        let mut l = Layer::new("sampler")
            .with("whole", 1.0)
            .with("velocity", 0.0);
        l.zones = vec![zone(60, 0, 127)];
        // at its own note it is the recording itself
        let a = render(&part(vec![l.clone()], &[(0, 1.0, 60)]), RATE, &file);
        let off = (100..47_000)
            .map(|i| (a[i][0] - src[i][0]).abs().max((a[i][1] - src[i][1]).abs()))
            .fold(0.0, f32::max);
        assert!(off < 1e-6, "off by {off}");
        // moved, a sine stays a sine
        let tone = sine(1000.0, 3.0);
        let file = |_: &str| Some(tone.clone());
        for (note, f) in [(67u8, 1498.307), (53, 667.42), (84, 4000.0)] {
            let a = render(&part(vec![l.clone()], &[(0, 1.0, note)]), RATE, &file);
            let s = worst_stray(&spectrum(&a, 1000), f);
            println!("sampler at note {note}: {s:.1} dB");
            assert!(s < -90.0, "{note}: {s}");
        }
        // what would go over half the rate is taken away, not folded back
        let high = sine(15_000.0, 2.0);
        let file = |_: &str| Some(high.clone());
        let a = render(&part(vec![l], &[(0, 1.0, 72)]), RATE, &file);
        let left = a[1000..40_000]
            .iter()
            .fold(0.0f32, |m, f| m.max(f[0].abs()));
        assert!(left < 1e-4, "{left} of 30 kHz is left");
    }

    #[test]
    fn zones_and_layers_keep_to_their_notes() {
        let (low, high) = (sine(200.0, 0.5), sine(2000.0, 0.5));
        let file = |m: &str| {
            Some(if m == "low" {
                low.clone()
            } else {
                high.clone()
            })
        };
        let mut l = Layer::new("sampler");
        let of = |media: &str, root, a, b| Zone {
            media: media.into(),
            ..zone(root, a, b)
        };
        l.zones = vec![of("low", 36, 36, 36), of("high", 38, 38, 38)];
        let turns = |note: u8| {
            let a = render(&part(vec![l.clone()], &[(0, 2.0, note)]), RATE, &file);
            (1..9_600)
                .filter(|&i| a[i - 1][0] <= 0.0 && a[i][0] > 0.0)
                .count()
        };
        assert!((39..=41).contains(&turns(36)) && (399..=401).contains(&turns(38)));
        assert_eq!(turns(40), 0);
        let mut only = Layer::new("tone");
        (only.low, only.high) = (60, 64);
        let r = part(vec![only.clone()], &[(0, 2.0, 65)]);
        assert!(render(&r, RATE, &silent).iter().all(|f| *f == [0.0; 2]));
        // two sounds at once are the sum of the two
        let other = Layer::new("fm");
        let notes = [(0, 2.0, 62)];
        let [a, b, both] = [
            vec![only.clone()],
            vec![other.clone()],
            vec![only, other.clone()],
        ]
        .map(|l| render(&part(l, &notes), RATE, &silent));
        assert!((0..90_000).all(|i| (a[i][0] + b[i][0] - both[i][0]).abs() < 1e-6));
    }

    #[test]
    fn noise_has_the_colour_it_says() {
        // the level an octave of it has, from low to high: up 3 dB each for white, even for pink
        for (colour, slope) in [(0.0, 3.0), (1.0, 0.0), (2.0, -3.0), (3.0, 6.0), (4.0, 9.0)] {
            let l = Layer::new("noise")
                .with("colour", colour)
                .with("attack", 0.5);
            let a = render(&part(vec![l], &[(0, 16.0, 60)]), RATE, &silent);
            let mut power = vec![0.0; 16_384];
            for from in (1000..60_000).step_by(8000) {
                for (p, s) in power.iter_mut().zip(spectrum(&a, from)) {
                    *p += 10f64.powf(s / 10.0);
                }
            }
            let hz = RATE as f64 / 32_768.0;
            let octave = |f: f64| {
                let (a, b) = ((f / hz) as usize, (2.0 * f / hz) as usize);
                10.0 * power[a..b].iter().sum::<f64>().log10()
            };
            let got = (octave(6400.0) - octave(200.0)) / 5.0;
            println!("noise {colour}: {got:.2} dB an octave");
            assert!((got - slope).abs() < 0.6, "{colour}: {got}");
        }
    }
}
