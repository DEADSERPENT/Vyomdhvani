//! Automation of the channel strips and the sends (M4, SYS-08, RG-14).
//!
//! Input level, balance and send levels are worked out for every frame. The settings of the processors (filters, dynamics, delay,
//! reverb) are worked out every [`GRID`] frames of the timeline while they move, and on the very frame of every point. The grid
//! belongs to the timeline and not to the block, so blocks of any size, live or exported, give the same audio.

use crate::strip::{Keys, Reduction, StripState};
use crate::{db_to_gain, lane_value, MediaSource};
use session_model::automation::{self, Param};
use session_model::modulation::{moved, Clock, Modulator};
use session_model::rack::{self, Setting};
use session_model::{Curve, Lane, Point, Session, Strip, Track};

const GRID: u64 = 8;

/// What one setting does over time: a lane, or the value it is set to, and the modulators that move it around that.
struct Drive<'a> {
    lane: Option<&'a Lane>,
    set: f64,
    mods: Vec<&'a Modulator>,
    min: f64,
    max: f64,
    log: bool,
}

impl Drive<'_> {
    fn at(&self, clock: &Clock, frame: u64) -> f64 {
        let v = match self.lane {
            Some(l) => automation::value_at(&l.points, frame, self.log).clamp(self.min, self.max),
            None => self.set,
        };
        if self.mods.is_empty() {
            return v;
        }
        let by = self.mods.iter().map(|m| m.amount * m.value(clock, frame));
        moved(v, by.sum(), self.min, self.max, self.log)
    }

    /// The highest it comes.
    fn most(&self) -> f64 {
        let v = match self.lane {
            Some(l) => l.points.iter().map(|p| p.value).fold(self.min, f64::max),
            None => self.set,
        };
        let by = self.mods.iter().map(|m| m.amount.abs()).sum();
        moved(v, by, self.min, self.max, self.log)
    }
}

/// Settings that hold together: those of one place in the strip.
struct Group<'a, T> {
    drives: Vec<Drive<'a>>,
    to: Vec<T>,
}

impl<'a, T> Group<'a, T> {
    fn new() -> Self {
        Self {
            drives: Vec::new(),
            to: Vec::new(),
        }
    }

    fn add(&mut self, d: Drive<'a>, to: T) {
        self.drives.push(d);
        self.to.push(to);
    }

    /// The frame whose settings hold at `frame`, and the frame until which they do.
    fn span(&self, frame: u64) -> (u64, u64) {
        let (mut from, mut until) = (0, u64::MAX);
        let mut moving = self.drives.iter().any(|d| !d.mods.is_empty());
        for l in self.drives.iter().filter_map(|d| d.lane) {
            let i = l.points.partition_point(|p| p.frame <= frame);
            let next: Option<&Point> = l.points.get(i);
            if let Some(b) = next {
                until = until.min(b.frame);
            }
            if i > 0 {
                let a = &l.points[i - 1];
                from = from.max(a.frame);
                moving |= a.curve != Curve::Step && next.is_some_and(|b| b.value != a.value);
            }
        }
        if moving {
            let cell = frame - frame % GRID;
            (from.max(cell), until.min(cell + GRID))
        } else {
            (from, until)
        }
    }

    /// Cut a block where the settings change: `each(first, end, frame of the settings)`. The signal is `behind` the block's frames.
    fn cut(&self, len: usize, frame: u64, behind: u64, mut each: impl FnMut(usize, usize, u64)) {
        let mut at = 0;
        while at < len {
            let (from, until) = self.span((frame + at as u64).saturating_sub(behind));
            let end = until
                .saturating_add(behind)
                .saturating_sub(frame)
                .min(len as u64) as usize;
            each(at, end, from);
            at = end;
        }
    }
}

type OfStrip<'a> = Group<'a, &'static Param>;

fn put(g: &OfStrip, clock: &Clock, s: &mut Strip, frame: u64) {
    for (d, p) in g.drives.iter().zip(&g.to) {
        *(p.of)(s) = d.at(clock, frame);
    }
}

/// A setting of an effect: its place among the effect's settings.
type OfEffect<'a> = Group<'a, (usize, &'static Setting)>;

fn put_effect(g: &OfEffect, clock: &Clock, v: &mut [f64], frame: u64) {
    for (d, (k, _)) in g.drives.iter().zip(&g.to) {
        v[*k] = d.at(clock, frame);
    }
}

pub(crate) struct StripLanes<'a> {
    clock: Clock,
    input: Option<Drive<'a>>,
    balance: Option<Drive<'a>>,
    /// Gate, EQ and compressor.
    before: OfStrip<'a>,
    /// For each effect of the rack, by its place.
    rack: Vec<OfEffect<'a>>,
    /// Delay, reverb and limiter.
    after: OfStrip<'a>,
    /// One for each send of the track, in order.
    sends: Vec<Option<&'a Lane>>,
    still: bool,
}

impl<'a> StripLanes<'a> {
    /// Only what moves the sends: the strip of a frozen track has done its work.
    pub fn of_frozen(s: &'a Session, rides: &'a [Lane], t: &'a Track) -> Self {
        let find = |name: &str| {
            crate::lanes(s, rides).find(|l| l.target.track == t.id && l.target.param == name)
        };
        Self {
            clock: Clock::new(s),
            input: None,
            balance: None,
            before: Group::new(),
            rack: Vec::new(),
            after: Group::new(),
            sends: (t.sends.iter())
                .map(|x| find(&automation::send(&x.target)))
                .collect(),
            still: true,
        }
    }

    /// `rides` stand in for the lanes of the same settings.
    pub fn of(s: &'a Session, rides: &'a [Lane], t: &'a Track) -> Self {
        let lanes =
            || crate::lanes(s, rides).filter(|l| l.target.track == t.id && !l.points.is_empty());
        let find = |name: &str| lanes().find(|l| l.target.param == name);
        let mods = || {
            (t.strip.mods.iter()).filter(|m| m.enabled && m.amount != 0.0 && !m.target.is_empty())
        };
        let mut out = Self {
            clock: Clock::new(s),
            input: None,
            balance: None,
            before: Group::new(),
            rack: t.strip.rack.iter().map(|_| Group::new()).collect(),
            after: Group::new(),
            sends: t
                .sends
                .iter()
                .map(|x| find(&automation::send(&x.target)))
                .collect(),
            still: true,
        };
        let mut names: Vec<&str> = lanes().map(|l| l.target.param.as_str()).collect();
        for m in mods() {
            if !names.contains(&m.target.as_str()) {
                names.push(&m.target);
            }
        }
        let mut now = t.strip.clone();
        for name in names {
            let drive = |set: f64, min: f64, max: f64, log: bool| Drive {
                lane: find(name),
                set,
                mods: mods().filter(|m| m.target == name).collect(),
                min,
                max,
                log,
            };
            if let Some((i, k, s)) = rack::find(&t.strip.rack, name) {
                let set = t.strip.rack[i].numbers()[k];
                out.rack[i].add(drive(set, s.min, s.max, s.log), (k, s));
            } else if let Some(p) = automation::param(name) {
                let d = drive(*(p.of)(&mut now), p.min, p.max, p.log);
                if name == automation::INPUT {
                    out.input = Some(d);
                } else if name == automation::BALANCE {
                    out.balance = Some(d);
                } else if ["fx.gate", "fx.eq", "fx.comp"]
                    .iter()
                    .any(|s| name.starts_with(s))
                {
                    out.before.add(d, p);
                } else {
                    out.after.add(d, p);
                }
            } else {
                continue;
            }
            out.still = false;
        }
        out
    }

    /// Nothing in the strip moves; its sends may.
    pub fn is_still(&self) -> bool {
        self.still
    }

    /// Input level and balance are left out where something moves them: `process` does those.
    fn without_ends(&self, s: &mut Strip) {
        if self.input.is_some() {
            s.input_gain_db = 0.0;
        }
        if self.balance.is_some() {
            s.balance = 0.0;
        }
    }

    /// The strip as it is set at a frame.
    pub fn at(&self, set: &Strip, frame: u64) -> Strip {
        let mut s = set.clone();
        self.without_ends(&mut s);
        put(&self.before, &self.clock, &mut s, self.before.span(frame).0);
        put(&self.after, &self.clock, &mut s, self.after.span(frame).0);
        for (x, g) in s
            .rack
            .iter_mut()
            .zip(&self.rack)
            .filter(|(_, g)| !g.drives.is_empty())
        {
            let mut v = x.numbers();
            put_effect(g, &self.clock, &mut v, g.span(frame).0);
            for (k, s) in &g.to {
                x.values.insert(s.id.into(), v[*k]);
            }
        }
        s
    }

    /// The strip with everything that rings at its longest: how long the sound can go on.
    pub fn longest(&self, set: &Strip) -> Strip {
        let mut s = set.clone();
        for g in [&self.before, &self.after] {
            for (d, p) in g.drives.iter().zip(&g.to) {
                *(p.of)(&mut s) = d.most();
            }
        }
        for (x, g) in s.rack.iter_mut().zip(&self.rack) {
            for (d, (_, s)) in g.drives.iter().zip(&g.to) {
                x.values.insert(s.id.into(), d.most());
            }
        }
        s
    }

    /// Run a block through the strip. `frame` is the timeline frame of its first input, and what comes out is `latency` behind that.
    /// Every setting moves with the audio it acts on, however far behind that is by then.
    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &self,
        set: &Strip,
        media: &dyn MediaSource,
        strip: Option<&mut StripState>,
        buf: &mut [[f32; 2]],
        keys: &Keys,
        frame: u64,
        latency: u64,
    ) -> Reduction {
        if let Some(d) = &self.input {
            for (k, f) in buf.iter_mut().enumerate() {
                let g = db_to_gain(d.at(&self.clock, frame + k as u64));
                f.iter_mut().for_each(|v| *v *= g);
            }
        }
        let mut red = Reduction::default();
        if let Some(st) = strip {
            // what nothing moves is as it is set; what is moved stays where it was until its turn below
            let mut now = set.clone();
            self.without_ends(&mut now);
            let mut was = st.now().clone();
            for g in [&self.before, &self.after] {
                for p in &g.to {
                    *(p.of)(&mut now) = *(p.of)(&mut was);
                }
            }
            for k in 0..st.slots() {
                let (place, v) = st.slot(k);
                for (i, s) in &self.rack[place].to {
                    now.rack[place].values.insert(s.id.into(), v[*i]);
                }
            }
            st.follow(&now, media);
            let mut now = st.now().clone();
            let len = buf.len();
            self.before.cut(len, frame, 0, |a, b, from| {
                put(&self.before, &self.clock, &mut now, from);
                st.follow_bare(&now);
                let keys: [_; 2] = [0, 1].map(|k| keys.get(k).copied().flatten().map(|k| &k[a..b]));
                let part = st.before_rack(&mut buf[a..b], &keys);
                red.gate = red.gate.min(part.gate);
                red.dynamics = red.dynamics.min(part.dynamics);
            });
            for k in 0..st.slots() {
                let (place, v) = st.slot(k);
                let mut v = v.to_vec();
                let (g, key) = (&self.rack[place], keys.get(2 + place).copied().flatten());
                g.cut(len, frame, st.behind(k) as u64, |a, b, from| {
                    put_effect(g, &self.clock, &mut v, from);
                    st.set_slot(k, &v);
                    st.through(k, &mut buf[a..b], key.map(|k| &k[a..b]));
                });
            }
            let mut most = 0.0f32;
            self.after
                .cut(len, frame, st.behind(st.slots()) as u64, |a, b, from| {
                    put(&self.after, &self.clock, &mut now, from);
                    st.follow_bare(&now);
                    most = most.min(st.after_rack(&mut buf[a..b]));
                });
            red.dynamics += most;
        }
        if let Some(d) = &self.balance {
            for (k, f) in buf.iter_mut().enumerate() {
                let b = d.at(&self.clock, (frame + k as u64).saturating_sub(latency));
                f[0] *= (1.0 - b).min(1.0) as f32;
                f[1] *= (1.0 + b).min(1.0) as f32;
            }
        }
        red
    }

    /// What send `k` passes on of a block that starts at timeline frame `start`, when a lane moves its level.
    pub fn ride(&self, k: usize, src: &[[f32; 2]], start: i64) -> Option<Vec<[f32; 2]>> {
        let l = self.sends[k]?;
        let at = |n: usize| (start + n as i64).max(0) as u64;
        let level = |n: usize| db_to_gain(lane_value(l, at(n)));
        Some(
            src.iter()
                .enumerate()
                .map(|(n, f)| {
                    let g = level(n);
                    [f[0] * g, f[1] * g]
                })
                .collect(),
        )
    }
}
