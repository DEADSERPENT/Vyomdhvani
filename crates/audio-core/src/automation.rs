//! Automation as data the render thread can follow without allocating.
//!
//! The control thread owns the editable timeline (`AutomationLane`). To play it, the lane is compiled against the
//! running graph's `ParamCatalog` into an immutable `AutomationPlan`: every event is checked against a known
//! parameter, clamped to that parameter's range, and given the value the parameter has just before it, so a ramp
//! knows where it starts. The render thread only walks the plan with a cursor and a small fixed table of ramps in
//! flight; it never allocates, sorts or searches by name.
//!
//! Parameter identifiers: a processor's own parameters use ids below `0x8000`. The executor reserves the rest:
//! `PARAM_NODE_GAIN_DB` and `PARAM_NODE_MUTE` (a node's fader), `PARAM_EDGE_GAIN_BASE + edge` and
//! `PARAM_EDGE_MUTE_BASE + edge` (a connection's level and mute, where `edge` is its position in the snapshot; the
//! event's node is ignored for these).

use crate::{AutomationEvent, AutomationKind, NodeId};
use std::collections::BTreeMap;

pub const PARAM_NODE_GAIN_DB: u16 = 0xFF00;
pub const PARAM_NODE_MUTE: u16 = 0xFF01;
pub const PARAM_EDGE_GAIN_BASE: u16 = 0x8000;
pub const PARAM_EDGE_MUTE_BASE: u16 = 0xC000;
/// Highest id a processor may use for its own parameters.
pub const MAX_PROCESSOR_PARAM: u16 = 0x7FFF;
/// Largest number of connections whose level or mute can be automated.
pub const MAX_AUTOMATED_EDGES: usize = 0x4000;
/// While a ramp is running the block is cut on a grid of this many frames of absolute timeline position, so the
/// result does not depend on how the host happens to chop the stream into blocks.
pub const RAMP_QUANTUM: u64 = 32;
/// Ramps that can be in flight at once. A further ramp is applied as an immediate jump and counted.
pub const MAX_ACTIVE_RAMPS: usize = 256;

/// A parameter of a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ParamId {
    pub node: NodeId,
    pub param: u16,
}

/// What a processor says about one of its parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamSpec {
    pub id: u16,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

/// Every automatable parameter of a prepared graph, for validating and clamping automation off the render thread.
#[derive(Clone, Debug, Default)]
pub struct ParamCatalog {
    entries: BTreeMap<ParamId, ParamSpec>,
    edges: usize,
    edge_gain_default: Vec<f32>,
}

impl ParamCatalog {
    pub(crate) fn insert(&mut self, node: NodeId, spec: ParamSpec) {
        self.entries.insert(
            ParamId {
                node,
                param: spec.id,
            },
            spec,
        );
    }

    pub(crate) fn set_edges(&mut self, gains: Vec<f32>) {
        self.edges = gains.len();
        self.edge_gain_default = gains;
    }

    /// Spec for `(node, param)`. Edge parameters are described by index, whatever node the event names.
    pub fn spec(&self, node: NodeId, param: u16) -> Option<ParamSpec> {
        if (PARAM_EDGE_GAIN_BASE..PARAM_EDGE_MUTE_BASE).contains(&param) {
            let i = (param - PARAM_EDGE_GAIN_BASE) as usize;
            return (i < self.edges).then(|| ParamSpec {
                id: param,
                name: "send level (dB)",
                min: -120.0,
                max: 24.0,
                default: self.edge_gain_default[i],
            });
        }
        if (PARAM_EDGE_MUTE_BASE..PARAM_NODE_GAIN_DB).contains(&param) {
            let i = (param - PARAM_EDGE_MUTE_BASE) as usize;
            return (i < self.edges).then_some(ParamSpec {
                id: param,
                name: "send mute",
                min: 0.0,
                max: 1.0,
                default: 0.0,
            });
        }
        self.entries.get(&ParamId { node, param }).copied()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// One compiled event: the original plus the parameter's value just before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanEvent {
    pub node: NodeId,
    pub param: u16,
    pub frame: u64,
    pub kind: AutomationKind,
    pub from: f32,
}

impl PlanEvent {
    /// The parameter's value at `frame` according to this event alone (a jump, or a straight line to its target).
    pub fn value_at(&self, frame: u64) -> f32 {
        match self.kind {
            AutomationKind::Set(v) => v,
            AutomationKind::RampTo { value, frames } => {
                if frames == 0 || frame >= self.frame + frames as u64 {
                    value
                } else if frame <= self.frame {
                    self.from
                } else {
                    self.from + (value - self.from) * ((frame - self.frame) as f32 / frames as f32)
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Track {
    node: NodeId,
    param: u16,
    start: usize,
    end: usize,
}

/// An immutable, validated, time-ordered automation program.
#[derive(Clone, Debug, Default)]
pub struct AutomationPlan {
    /// Grouped by parameter, each group in time order.
    by_param: Vec<PlanEvent>,
    tracks: Vec<Track>,
    /// Indices into `by_param` in global time order (ties keep the order the events were added).
    timeline: Vec<u32>,
}

/// Upper bound on a plan. The render thread walks events one at a time and, on adopting a plan mid-song, looks at
/// one event per parameter, so the cost of a plan does not grow with its length; the bound only caps memory.
pub const MAX_PLAN_EVENTS: usize = 1_000_000;

impl AutomationPlan {
    pub fn empty() -> Self {
        Self::default()
    }

    /// Check every event against `catalog`, clamp values to their ranges and record each ramp's starting value.
    /// `events` must be in time order (an `AutomationLane` keeps them so).
    pub fn compile(events: &[AutomationEvent], catalog: &ParamCatalog) -> Result<Self, String> {
        if events.len() > MAX_PLAN_EVENTS {
            return Err(format!(
                "{} automation events is more than the {} a plan can hold",
                events.len(),
                MAX_PLAN_EVENTS
            ));
        }
        if events.windows(2).any(|w| w[0].frame > w[1].frame) {
            return Err("automation events are not in time order".to_string());
        }
        let mut order: Vec<usize> = (0..events.len()).collect();
        // group by parameter; stable, so equal frames keep the order they were added
        let key = |e: &AutomationEvent| {
            if (PARAM_EDGE_GAIN_BASE..PARAM_NODE_GAIN_DB).contains(&e.param) {
                (NodeId(u32::MAX), e.param)
            } else {
                (e.node, e.param)
            }
        };
        order.sort_by_key(|&i| key(&events[i]));
        let mut by_param: Vec<PlanEvent> = Vec::with_capacity(events.len());
        let mut index_of: Vec<u32> = vec![0; events.len()];
        let mut tracks: Vec<Track> = Vec::new();
        for &i in &order {
            let e = &events[i];
            let spec = catalog.spec(e.node, e.param).ok_or_else(|| {
                format!(
                    "automation targets parameter {} of node {}, which does not exist",
                    e.param, e.node.0
                )
            })?;
            let clamp = |v: f32| v.clamp(spec.min, spec.max);
            let kind = match e.kind {
                AutomationKind::Set(v) if v.is_finite() => AutomationKind::Set(clamp(v)),
                AutomationKind::RampTo { value, frames } if value.is_finite() => {
                    AutomationKind::RampTo {
                        value: clamp(value),
                        frames,
                    }
                }
                _ => {
                    return Err(format!(
                        "automation for parameter {} of node {} has a non-finite value",
                        e.param, e.node.0
                    ))
                }
            };
            let k = key(e);
            let same = tracks.last().is_some_and(|t| (t.node, t.param) == k);
            let from = if same {
                let prev = &by_param[by_param.len() - 1];
                prev.value_at(e.frame)
            } else {
                spec.default
            };
            if !same {
                tracks.push(Track {
                    node: k.0,
                    param: k.1,
                    start: by_param.len(),
                    end: by_param.len(),
                });
            }
            index_of[i] = by_param.len() as u32;
            by_param.push(PlanEvent {
                node: e.node,
                param: e.param,
                frame: e.frame,
                kind,
                from,
            });
            tracks.last_mut().expect("a track was just pushed").end = by_param.len();
        }
        let timeline = index_of; // original (time-sorted) event i lives at by_param[index_of[i]]
        Ok(Self {
            by_param,
            tracks,
            timeline,
        })
    }

    pub fn len(&self) -> usize {
        self.timeline.len()
    }

    pub fn is_empty(&self) -> bool {
        self.timeline.is_empty()
    }

    pub fn tracks(&self) -> usize {
        self.tracks.len()
    }

    /// Event `i` in time order.
    pub fn event(&self, i: usize) -> &PlanEvent {
        &self.by_param[self.timeline[i] as usize]
    }

    /// Index into the timeline of the first event at or after `frame`.
    pub fn first_at_or_after(&self, frame: u64) -> usize {
        self.timeline
            .partition_point(|&i| self.by_param[i as usize].frame < frame)
    }

    /// Where every automated parameter stands at `frame`: `f(node, param, value)` for each. This is what makes a seek
    /// or a freshly adopted plan land on the right values; it does a binary search per parameter and allocates nothing.
    pub fn for_each_state_at(&self, frame: u64, mut f: impl FnMut(&PlanEvent, f32)) {
        for t in &self.tracks {
            let slice = &self.by_param[t.start..t.end];
            let n = slice.partition_point(|e| e.frame <= frame);
            if n > 0 {
                let e = &slice[n - 1];
                f(e, e.value_at(frame));
            } else {
                // before the parameter's first event it stands at its starting value
                f(&slice[0], slice[0].from);
            }
        }
    }

    /// Value of one parameter at `frame`, or `None` if it has no event yet.
    pub fn value_at(&self, node: NodeId, param: u16, frame: u64) -> Option<f32> {
        let k = if (PARAM_EDGE_GAIN_BASE..PARAM_NODE_GAIN_DB).contains(&param) {
            (NodeId(u32::MAX), param)
        } else {
            (node, param)
        };
        let t = self.tracks.iter().find(|t| (t.node, t.param) == k)?;
        let slice = &self.by_param[t.start..t.end];
        let n = slice.partition_point(|e| e.frame <= frame);
        (n > 0).then(|| slice[n - 1].value_at(frame))
    }
}

/// A ramp the executor is currently following.
#[derive(Clone, Copy, Debug)]
pub struct ActiveRamp {
    pub node: NodeId,
    pub param: u16,
    pub from: f32,
    pub to: f32,
    pub start: u64,
    pub frames: u32,
}

impl ActiveRamp {
    pub fn value_at(&self, frame: u64) -> f32 {
        if frame >= self.start + self.frames as u64 {
            self.to
        } else if frame <= self.start {
            self.from
        } else {
            self.from + (self.to - self.from) * ((frame - self.start) as f32 / self.frames as f32)
        }
    }

    pub fn end(&self) -> u64 {
        self.start + self.frames as u64
    }
}

/// Render-side automation state: the plan being followed, a cursor into it and the ramps in flight. Sized once.
pub struct AutomationRuntime {
    pub(crate) plan: Option<Box<AutomationPlan>>,
    pub(crate) cursor: usize,
    pub(crate) ramps: [Option<ActiveRamp>; MAX_ACTIVE_RAMPS],
    pub(crate) active: usize,
    /// Ramps applied as jumps because the table was full.
    pub overflowed: u32,
}

impl Default for AutomationRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl AutomationRuntime {
    pub fn new() -> Self {
        Self {
            plan: None,
            cursor: 0,
            ramps: [None; MAX_ACTIVE_RAMPS],
            active: 0,
            overflowed: 0,
        }
    }

    pub fn has_plan(&self) -> bool {
        self.plan.is_some()
    }

    pub(crate) fn start_ramp(&mut self, r: ActiveRamp) -> bool {
        for slot in self.ramps.iter_mut() {
            if let Some(x) = slot {
                if x.node == r.node && x.param == r.param {
                    *slot = Some(r);
                    return true;
                }
            }
        }
        for slot in self.ramps.iter_mut() {
            if slot.is_none() {
                *slot = Some(r);
                self.active += 1;
                return true;
            }
        }
        self.overflowed += 1;
        false
    }

    pub(crate) fn cancel(&mut self, node: NodeId, param: u16) {
        for slot in self.ramps.iter_mut() {
            if slot.is_some_and(|x| x.node == node && x.param == param) {
                *slot = None;
                self.active -= 1;
            }
        }
    }

    pub(crate) fn clear_ramps(&mut self) {
        self.ramps = [None; MAX_ACTIVE_RAMPS];
        self.active = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> ParamCatalog {
        let mut c = ParamCatalog::default();
        c.insert(
            NodeId(1),
            ParamSpec {
                id: 0,
                name: "gain",
                min: -60.0,
                max: 12.0,
                default: 0.0,
            },
        );
        c.insert(
            NodeId(2),
            ParamSpec {
                id: 3,
                name: "freq",
                min: 20.0,
                max: 20000.0,
                default: 1000.0,
            },
        );
        c.set_edges(vec![-6.0, 0.0]);
        c
    }

    fn ev(node: u32, param: u16, frame: u64, kind: AutomationKind) -> AutomationEvent {
        AutomationEvent {
            node: NodeId(node),
            param,
            frame,
            kind,
        }
    }

    #[test]
    fn events_are_checked_clamped_and_given_a_starting_value() {
        let events = [
            ev(1, 0, 100, AutomationKind::Set(-3.0)),
            ev(2, 3, 150, AutomationKind::Set(440.0)),
            ev(
                1,
                0,
                200,
                AutomationKind::RampTo {
                    value: 99.0,
                    frames: 100,
                },
            ),
        ];
        let plan = AutomationPlan::compile(&events, &catalog()).unwrap();
        assert_eq!(plan.len(), 3);
        assert_eq!(plan.tracks(), 2);
        // time order is preserved by the timeline
        let frames: Vec<u64> = (0..3).map(|i| plan.event(i).frame).collect();
        assert_eq!(frames, [100, 150, 200]);
        // 99 dB is clamped to the 12 dB maximum; the ramp starts from the previous event's value
        let r = plan.event(2);
        assert_eq!(
            r.kind,
            AutomationKind::RampTo {
                value: 12.0,
                frames: 100
            }
        );
        assert_eq!(r.from, -3.0);
        assert_eq!(plan.value_at(NodeId(1), 0, 250), Some(4.5));
        assert_eq!(plan.value_at(NodeId(1), 0, 99), None);
        assert_eq!(plan.value_at(NodeId(1), 0, 1_000_000), Some(12.0));
    }

    #[test]
    fn unknown_targets_and_bad_values_are_refused_before_playback() {
        let c = catalog();
        assert!(
            AutomationPlan::compile(&[ev(9, 0, 0, AutomationKind::Set(0.0))], &c)
                .unwrap_err()
                .contains("does not exist")
        );
        assert!(AutomationPlan::compile(&[ev(1, 7, 0, AutomationKind::Set(0.0))], &c).is_err());
        assert!(
            AutomationPlan::compile(&[ev(1, 0, 0, AutomationKind::Set(f32::NAN))], &c)
                .unwrap_err()
                .contains("non-finite")
        );
        assert!(AutomationPlan::compile(
            &[
                ev(1, 0, 5, AutomationKind::Set(0.0)),
                ev(1, 0, 4, AutomationKind::Set(0.0))
            ],
            &c
        )
        .unwrap_err()
        .contains("time order"));
        // edge parameters exist only for edges that exist
        assert!(AutomationPlan::compile(
            &[ev(
                0,
                PARAM_EDGE_GAIN_BASE + 1,
                0,
                AutomationKind::Set(-12.0)
            )],
            &c
        )
        .is_ok());
        assert!(AutomationPlan::compile(
            &[ev(
                0,
                PARAM_EDGE_GAIN_BASE + 2,
                0,
                AutomationKind::Set(-12.0)
            )],
            &c
        )
        .is_err());
    }

    #[test]
    fn events_at_the_same_frame_keep_the_order_they_were_added() {
        let events = [
            ev(1, 0, 10, AutomationKind::Set(-1.0)),
            ev(1, 0, 10, AutomationKind::Set(-2.0)),
            ev(2, 3, 10, AutomationKind::Set(500.0)),
        ];
        let plan = AutomationPlan::compile(&events, &catalog()).unwrap();
        assert_eq!(plan.event(0).kind, AutomationKind::Set(-1.0));
        assert_eq!(plan.event(1).kind, AutomationKind::Set(-2.0));
        assert_eq!(
            plan.value_at(NodeId(1), 0, 10),
            Some(-2.0),
            "the later event wins at the same frame"
        );
    }

    #[test]
    fn state_at_a_frame_covers_every_parameter() {
        let events = [
            ev(1, 0, 10, AutomationKind::Set(-6.0)),
            ev(
                2,
                3,
                20,
                AutomationKind::RampTo {
                    value: 2000.0,
                    frames: 100,
                },
            ),
        ];
        let plan = AutomationPlan::compile(&events, &catalog()).unwrap();
        let mut seen = Vec::new();
        plan.for_each_state_at(70, |e, v| seen.push((e.node.0, e.param, v)));
        assert_eq!(seen.len(), 2);
        assert!(seen.contains(&(1, 0, -6.0)));
        assert!(
            seen.iter()
                .any(|&(n, p, v)| n == 2 && p == 3 && (v - 1500.0).abs() < 1e-3),
            "{seen:?}"
        );
        assert_eq!(plan.first_at_or_after(15), 1);
    }
}
