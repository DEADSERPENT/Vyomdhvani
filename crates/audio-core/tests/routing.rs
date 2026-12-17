//! Phases 3 to 5: parallel branches, summing, buses, sends and returns, mute and solo, automation.

mod common;
use audio_core::automation::*;
use audio_core::builtin::BuiltinFactory;
use audio_core::exec::{Executor, PrepareOptions};
use audio_core::*;
use audio_types::ChannelLayout;
use common::*;

fn sine(frames: usize, ch: usize) -> Vec<f32> {
    let mut v = Vec::with_capacity(frames * ch);
    for f in 0..frames {
        let s = (0.3 * (2.0 * std::f64::consts::PI * 440.0 * f as f64 / SR as f64).sin()) as f32;
        for _ in 0..ch {
            v.push(s);
        }
    }
    v
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).fold(0.0, |m, (x, y)| m.max((x - y).abs()))
}

// ------------------------------------------------------------------------------------------ parallel and summing

#[test]
fn parallel_branches_sum_to_the_analytic_result_and_are_deterministic() {
    // in -> (gain -6 dB | gain -12 dB | gain +0 dB) -> sum -> out
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let branches: Vec<NodeId> = [-6.0, -12.0, 0.0]
        .iter()
        .map(|&d| g.add_gain(d).unwrap())
        .collect();
    let sum = g.add_sum(0.0, false).unwrap();
    let o = g.add_output(stereo()).unwrap();
    for &b in &branches {
        link(&mut g, i, b);
        link(&mut g, b, sum);
    }
    link(&mut g, sum, o);
    let snap = g.snapshot(1).unwrap();
    let input = sine(4800, 2);
    let a = run(&mut prepare(&snap, 256), &input, 256);
    let expect_gain = lin(-6.0) + lin(-12.0) + 1.0;
    let expect: Vec<f32> = input.iter().map(|x| x * expect_gain).collect();
    assert!(
        max_diff(&a, &expect) < 1e-6,
        "sum accuracy {}",
        max_diff(&a, &expect)
    );
    // the same graph run again, and in other block sizes, is bit-identical: the order of summation is fixed
    assert_eq!(a, run(&mut prepare(&snap, 256), &input, 256));
    assert_eq!(a, run(&mut prepare(&snap, 4096), &input, 77));
}

#[test]
fn a_sum_node_can_give_headroom_or_normalise_so_the_sum_cannot_clip() {
    let build = |headroom: f32, normalize: bool| {
        let mut g = GraphBuilder::new();
        let i = g.add_input(stereo()).unwrap();
        let sum = g.add_sum(headroom, normalize).unwrap();
        let o = g.add_output(stereo()).unwrap();
        // four copies of a full-scale signal into one sum
        let gains: Vec<NodeId> = (0..4).map(|_| g.add_gain(0.0).unwrap()).collect();
        for &n in &gains {
            link(&mut g, i, n);
            link(&mut g, n, sum);
        }
        link(&mut g, sum, o);
        g.snapshot(1).unwrap()
    };
    let loud = dc(1.0, 512, 2);
    let raw = run(&mut prepare(&build(0.0, false), 256), &loud, 256);
    assert!(
        (raw[100] - 4.0).abs() < 1e-6,
        "an unmanaged sum is just the sum: {}",
        raw[100]
    );
    let norm = run(&mut prepare(&build(0.0, true), 256), &loud, 256);
    assert!(
        (norm[100] - 1.0).abs() < 1e-6,
        "normalised by the number of inputs: {}",
        norm[100]
    );
    let room = run(&mut prepare(&build(-12.0, false), 256), &loud, 256);
    assert!((room[100] - 4.0 * lin(-12.0)).abs() < 1e-5);
    // and the node says what it produced, so overs are visible instead of silent
    let mut ex = prepare(&build(0.0, false), 256);
    run(&mut ex, &loud, 256);
    let sum_idx = 1; // node order: input, sum, output, ...
    assert!((ex.peaks().take(sum_idx) - 4.0).abs() < 1e-6);
    assert_eq!(ex.peaks().take(sum_idx), 0.0, "reading a peak resets it");
}

#[test]
fn parallel_branches_with_different_latency_line_up_to_the_sample() {
    // clean branch (0 frames) | delayed branch (100 frames): both must arrive together
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let clean = g.add_gain(0.0).unwrap();
    let slow = g.add_delay(100).unwrap();
    let sum = g.add_sum(0.0, false).unwrap();
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, i, clean);
    link(&mut g, i, slow);
    link(&mut g, clean, sum);
    link(&mut g, slow, sum);
    link(&mut g, sum, o);
    let snap = g.snapshot(1).unwrap();
    let sched = snap.compile(&cfg(256)).unwrap();
    assert_eq!(
        sched.compensation.len(),
        1,
        "only the early branch is delayed"
    );
    assert_eq!(sched.total_latency.0, 100);
    let mut ex = prepare(&snap, 256);
    assert_eq!(ex.latency().0, 100);
    let out = run(&mut ex, &impulse(512, 2), 100);
    for (f, frame) in out.as_chunks::<2>().0.iter().enumerate() {
        let want = if f == 100 { 2.0 } else { 0.0 };
        assert_eq!(frame[0], want, "frame {f}");
        assert_eq!(frame[1], want, "frame {f}");
    }
}

#[test]
fn latency_compensation_survives_every_block_size() {
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let clean = g.add_gain(-3.0).unwrap();
    let slow = g.add_delay(333).unwrap();
    let sum = g.add_sum(0.0, false).unwrap();
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, i, clean);
    link(&mut g, i, slow);
    link(&mut g, clean, sum);
    link(&mut g, slow, sum);
    link(&mut g, sum, o);
    let snap = g.snapshot(1).unwrap();
    let input = sine(10_000, 2);
    let reference = run(&mut prepare(&snap, 512), &input, 512);
    for block in [1, 7, 64, 333, 512] {
        assert_eq!(
            run(&mut prepare(&snap, 512), &input, block),
            reference,
            "block {block}"
        );
    }
}

#[test]
fn outputs_can_be_padded_so_a_swapped_graph_lines_up_with_the_old_one() {
    let (g, ..) = simple(0.0);
    let ex = Executor::prepare(
        &g.snapshot(1).unwrap(),
        &cfg(256),
        &BuiltinFactory::new(),
        PrepareOptions { pad_latency: 64 },
    )
    .unwrap();
    assert_eq!(ex.latency().0, 64);
    let mut ex = ex;
    let out = run(&mut ex, &impulse(256, 2), 50);
    assert_eq!(out[64 * 2], 1.0);
    assert!(out
        .iter()
        .enumerate()
        .all(|(i, v)| i == 128 || i == 129 || *v == 0.0));
}

// ------------------------------------------------------------------------------------------ layouts

#[test]
fn surround_folds_to_stereo_and_mono_and_stereo_mixes_down() {
    for (layout, n) in [
        (ChannelLayout::Surround51, 6),
        (ChannelLayout::Surround71, 8),
    ] {
        let mut g = GraphBuilder::new();
        let i = g.add_input(PortFormat::Layout(layout)).unwrap();
        let c = g.add_convert(layout, ChannelLayout::Stereo).unwrap();
        let o = g.add_output(stereo()).unwrap();
        link(&mut g, i, c);
        link(&mut g, c, o);
        let mut ex = Executor::prepare(
            &g.snapshot(1).unwrap(),
            &ProcessConfig::new(SR, 256, 2),
            &BuiltinFactory::new(),
            PrepareOptions::default(),
        )
        .unwrap();
        // full-scale on every channel must not clip after the fold
        let input = vec![1.0f32; 256 * n];
        let mut out = vec![0.0; 512];
        ex.process(&[&input], &mut [&mut out], 256);
        assert!(
            out.iter().all(|s| s.abs() <= 1.0001),
            "{layout}: fold-down must not clip full-scale input ({})",
            out[0]
        );
        // a signal on the front-left channel only goes to the left
        let mut one = vec![0.0f32; 256 * n];
        for f in 0..256 {
            one[f * n] = 0.5;
        }
        ex.process(&[&one], &mut [&mut out], 256);
        assert!(
            out[100 * 2] > 0.1 && out[100 * 2 + 1] == 0.0,
            "{layout}: FL feeds L only"
        );
    }
    // stereo to mono is the mean
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let c = g
        .add_convert(ChannelLayout::Stereo, ChannelLayout::Mono)
        .unwrap();
    let o = g
        .add_output(PortFormat::Layout(ChannelLayout::Mono))
        .unwrap();
    link(&mut g, i, c);
    link(&mut g, c, o);
    let mut ex = Executor::prepare(
        &g.snapshot(1).unwrap(),
        &ProcessConfig::new(SR, 64, 1),
        &BuiltinFactory::new(),
        PrepareOptions::default(),
    )
    .unwrap();
    let input: Vec<f32> = (0..64).flat_map(|_| [0.8, 0.2]).collect();
    let mut out = vec![0.0; 64];
    ex.process(&[&input], &mut [&mut out], 64);
    assert!(out.iter().all(|s| (s - 0.5).abs() < 1e-6));
}

#[test]
fn a_multichannel_bus_sums_channel_for_channel_and_rejects_a_mismatched_source() {
    let l51 = ChannelLayout::Surround51;
    let mut g = GraphBuilder::new();
    let a = g.add_input(PortFormat::Layout(l51)).unwrap();
    let b = g.add_input(PortFormat::Layout(l51)).unwrap();
    let bus = g.add_bus(0.0, false).unwrap();
    let o = g.add_output(PortFormat::Layout(l51)).unwrap();
    link(&mut g, a, bus);
    link(&mut g, b, bus);
    link(&mut g, bus, o);
    let mut ex = Executor::prepare(
        &g.snapshot(1).unwrap(),
        &ProcessConfig::new(SR, 64, 6),
        &BuiltinFactory::new(),
        PrepareOptions::default(),
    )
    .unwrap();
    let ia: Vec<f32> = (0..64 * 6).map(|i| (i % 6) as f32).collect();
    let ib: Vec<f32> = (0..64 * 6).map(|i| 10.0 * (i % 6) as f32).collect();
    let mut out = vec![0.0; 64 * 6];
    ex.process(&[&ia, &ib], &mut [&mut out], 64);
    for f in 0..64 {
        for c in 0..6 {
            assert_eq!(out[f * 6 + c], 11.0 * c as f32);
        }
    }
    // a stereo source cannot join a 5.1 bus without a conversion; `connect` refuses it outright
    let mut g2 = GraphBuilder::new();
    let st = g2.add_input(stereo()).unwrap();
    let out51 = g2.add_output(PortFormat::Layout(l51)).unwrap();
    assert!(g2
        .connect(PortId::output(st, 0), PortId::input(out51, 0))
        .is_err());
}

// ------------------------------------------------------------------------------------------ sends, returns, buses

/// Two outputs: `pre` receives a pre-fader send of the track, `post` a post-fader send. The track's fader is `fader_db`.
fn send_rig(fader_db: f32, send_db: f32) -> (GraphSnapshot, NodeId) {
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let track = g.add_gain(0.0).unwrap();
    g.node_mut(track).unwrap().gain_db = fader_db;
    let pre_bus = g.add_bus(0.0, false).unwrap();
    let post_bus = g.add_bus(0.0, false).unwrap();
    let pre_out = g.add_output(stereo()).unwrap();
    let post_out = g.add_output(stereo()).unwrap();
    link(&mut g, i, track);
    g.connect_send(
        PortId::output(track, 0),
        PortId::input(pre_bus, 0),
        Tap::PreFader,
        send_db,
    )
    .unwrap();
    g.connect_send(
        PortId::output(track, 0),
        PortId::input(post_bus, 0),
        Tap::PostFader,
        send_db,
    )
    .unwrap();
    link(&mut g, pre_bus, pre_out);
    link(&mut g, post_bus, post_out);
    (g.snapshot(1).unwrap(), track)
}

fn run2(ex: &mut Executor, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let frames = input.len() / 2;
    let (mut a, mut b) = (vec![0.0; input.len()], vec![0.0; input.len()]);
    ex.process(&[input], &mut [&mut a, &mut b], frames);
    (a, b)
}

#[test]
fn a_pre_fader_send_ignores_the_fader_and_a_post_fader_send_follows_it() {
    let input = dc(0.5, 4800, 2);
    for (fader, send) in [
        (-6.0f32, 0.0f32),
        (-120.0, 0.0),
        (0.0, -6.0),
        (-6.0, -6.0),
        (6.0, -3.0),
    ] {
        let (snap, _) = send_rig(fader, send);
        let (pre, post) = run2(&mut prepare(&snap, 4800), &input);
        let (p, q) = (pre[4000], post[4000]);
        assert!(
            (p - 0.5 * lin(send)).abs() < 1e-6,
            "pre-fader send at fader {fader} send {send}: {p}"
        );
        assert!(
            (q - 0.5 * lin(fader) * lin(send)).abs() < 1e-6,
            "post-fader send at fader {fader} send {send}: {q}"
        );
    }
}

#[test]
fn a_return_mixes_the_processed_send_back_beside_the_dry_signal() {
    // in -> track -> master; track --send(-6 dB, post)--> fx bus -> delay(10) -> return --> master
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let track = g.add_gain(0.0).unwrap();
    let fx = g.add_bus(0.0, false).unwrap();
    let echo = g.add_delay(10).unwrap();
    let master = g.add_bus(0.0, false).unwrap();
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, i, track);
    link(&mut g, track, master); // dry
    g.connect_send(
        PortId::output(track, 0),
        PortId::input(fx, 0),
        Tap::PostFader,
        -6.0,
    )
    .unwrap();
    link(&mut g, fx, echo);
    link(&mut g, echo, master); // the return
    link(&mut g, master, o);
    let snap = g.snapshot(1).unwrap();
    let mut ex = prepare(&snap, 256);
    // the dry path is aligned to the wet one: both reach the master together
    assert_eq!(ex.latency().0, 10);
    let out = run(&mut ex, &impulse(64, 2), 64);
    let at = |f: usize| out[f * 2];
    assert!(
        (at(10) - (1.0 + lin(-6.0))).abs() < 1e-6,
        "dry + returned send: {}",
        at(10)
    );
    assert!(out
        .iter()
        .enumerate()
        .all(|(i, v)| i / 2 == 10 || *v == 0.0));
}

#[test]
fn a_send_level_can_be_changed_live_and_muted_without_a_click() {
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let t = g.add_gain(0.0).unwrap();
    let bus = g.add_bus(0.0, false).unwrap();
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, i, t);
    g.connect_send(
        PortId::output(t, 0),
        PortId::input(bus, 0),
        Tap::PostFader,
        0.0,
    )
    .unwrap(); // edge 1
    link(&mut g, bus, o);
    let mut ex = prepare(&g.snapshot(1).unwrap(), 480);
    let input = dc(1.0, 4800, 2);
    let out = run(&mut ex, &input, 480);
    assert!((out[4000] - 1.0).abs() < 1e-6);
    ex.set_param(NodeId(0), PARAM_EDGE_MUTE_BASE + 1, 1.0);
    let out = run(&mut ex, &input, 480);
    assert!(
        out[0] > 0.9,
        "the mute ramps instead of cutting: {}",
        out[0]
    );
    assert!(
        out.windows(2)
            .step_by(2)
            .all(|w| (w[1] - w[0]).abs() < 0.01),
        "no click"
    );
    assert_eq!(out[4000], 0.0);
    ex.set_param(NodeId(0), PARAM_EDGE_MUTE_BASE + 1, 0.0);
    ex.set_param(NodeId(0), PARAM_EDGE_GAIN_BASE + 1, -6.0);
    let out = run(&mut ex, &input, 480);
    assert!((out[4000] - lin(-6.0)).abs() < 1e-5);
}

#[test]
fn a_node_can_report_how_loud_it_got() {
    let (g, ..) = simple(-6.0);
    let mut ex = prepare(&g.snapshot(1).unwrap(), 256);
    run(&mut ex, &dc(0.8, 512, 2), 256);
    assert!((ex.peaks().take(1) - 0.8 * lin(-6.0)).abs() < 1e-6);
}

// ------------------------------------------------------------------------------------------ mute and solo

/// Two tracks into a master bus, plus a send from track 2 into a reverb bus that returns to the master.
struct Mixer {
    snap: GraphSnapshot,
    t1: usize,
    t2: usize,
}

fn mixer(f: impl Fn(&mut GraphBuilder, NodeId, NodeId, NodeId)) -> Mixer {
    let mut g = GraphBuilder::new();
    let in1 = g.add_input(stereo()).unwrap();
    let in2 = g.add_input(stereo()).unwrap();
    let t1 = g.add_gain(0.0).unwrap();
    let t2 = g.add_gain(0.0).unwrap();
    let rev = g.add_bus(0.0, false).unwrap();
    let master = g.add_bus(0.0, false).unwrap();
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, in1, t1);
    link(&mut g, in2, t2);
    link(&mut g, t1, master);
    link(&mut g, t2, master);
    g.connect_send(
        PortId::output(t2, 0),
        PortId::input(rev, 0),
        Tap::PreFader,
        0.0,
    )
    .unwrap();
    link(&mut g, rev, master);
    link(&mut g, master, o);
    f(&mut g, t1, t2, rev);
    let snap = g.snapshot(1).unwrap();
    let idx = |n: NodeId| snap.nodes.iter().position(|x| x.id == n).unwrap();
    Mixer {
        t1: idx(t1),
        t2: idx(t2),
        snap,
    }
}

fn mix_level(m: &Mixer, ex: &mut Executor) -> f32 {
    ex.set_masks(&m.snap.masks());
    let (a, b) = (dc(0.5, 4800, 2), dc(0.25, 4800, 2));
    let mut out = vec![0.0; 9600];
    ex.process(&[&a, &b], &mut [&mut out], 4800); // 100 ms: the 10 ms fades have long finished
    out[9000]
}

#[test]
fn mute_and_solo_propagate_through_buses_and_sends() {
    let base = mixer(|_, _, _, _| {});
    let mut ex = prepare(&base.snap, 512);
    // everything audible: t1 0.5 + t2 0.25 + t2's send into the reverb bus 0.25
    assert!((mix_level(&base, &mut ex) - 1.0).abs() < 1e-6);

    // mute track 1
    let m = mixer(|g, t1, _, _| g.node_mut(t1).unwrap().mute = true);
    let mut ex = prepare(&m.snap, 512);
    assert!(
        (mix_level(&m, &mut ex) - 0.5).abs() < 1e-6,
        "t1 muted: 0.25 + 0.25"
    );

    // solo track 1: only t1 and the master/output path; track 2 and the reverb return go quiet, and so does t2's pre-fader send
    let s1 = mixer(|g, t1, _, _| g.node_mut(t1).unwrap().solo = true);
    let mut ex = prepare(&s1.snap, 512);
    assert!((mix_level(&s1, &mut ex) - 0.5).abs() < 1e-6, "solo t1");

    // solo track 2: t2, the reverb bus its send feeds, the master
    let s2 = mixer(|g, _, t2, _| g.node_mut(t2).unwrap().solo = true);
    let mut ex = prepare(&s2.snap, 512);
    assert!(
        (mix_level(&s2, &mut ex) - 0.5).abs() < 1e-6,
        "solo t2 keeps its send's return: 0.25 + 0.25"
    );

    // a muted track still feeds its pre-fader send (the send is independent of the track's own mute)
    let m2 = mixer(|g, _, t2, _| g.node_mut(t2).unwrap().mute = true);
    let mut ex = prepare(&m2.snap, 512);
    assert!(
        (mix_level(&m2, &mut ex) - 0.75).abs() < 1e-6,
        "t2 muted: 0.5 + the pre-fader send 0.25"
    );

    // muting the reverb bus silences the return but not the dry tracks
    let mr = mixer(|g, _, _, rev| g.node_mut(rev).unwrap().mute = true);
    let mut ex = prepare(&mr.snap, 512);
    assert!((mix_level(&mr, &mut ex) - 0.75).abs() < 1e-6);
    let _ = (base.t1, base.t2);
}

#[test]
fn solo_and_mute_can_change_live_without_a_rebuild_and_without_a_click() {
    let base = mixer(|_, _, _, _| {});
    let mut ex = prepare(&base.snap, 128);
    let (a, b) = (dc(0.5, 480, 2), dc(0.25, 480, 2));
    let mut out = vec![0.0; 960];
    for _ in 0..10 {
        ex.process(&[&a, &b], &mut [&mut out], 480);
    }
    let solo = mixer(|g, t1, _, _| g.node_mut(t1).unwrap().solo = true);
    ex.set_masks(&solo.snap.masks());
    let mut all: Vec<f32> = Vec::new();
    for _ in 0..4 {
        ex.process(&[&a, &b], &mut [&mut out], 480);
        all.extend(out.iter().step_by(2));
    }
    assert!(
        (all[0] - 1.0).abs() < 0.05,
        "the change starts from the old level"
    );
    assert!(
        (all.last().unwrap() - 0.5).abs() < 1e-6,
        "and ends at the new one"
    );
    let max_step = all.windows(2).fold(0f32, |m, w| m.max((w[1] - w[0]).abs()));
    assert!(max_step < 0.01, "a 10 ms ramp, not a jump: step {max_step}");
}

// ------------------------------------------------------------------------------------------ automation

fn gain_graph() -> (GraphSnapshot, NodeId) {
    let (g, _, n, _) = simple(0.0);
    (g.snapshot(1).unwrap(), n)
}

fn ev(node: NodeId, frame: u64, kind: AutomationKind) -> AutomationEvent {
    AutomationEvent {
        node,
        param: 0,
        frame,
        kind,
    }
}

fn with_plan(snap: &GraphSnapshot, events: &[AutomationEvent], block: usize) -> Executor {
    let mut ex = prepare(snap, block.max(64));
    let plan = AutomationPlan::compile(events, &ex.catalog()).unwrap();
    ex.set_plan(Some(Box::new(plan)));
    ex
}

#[test]
fn a_set_lands_on_its_exact_frame_whatever_the_block_size() {
    let (snap, n) = gain_graph();
    let events = [ev(n, 1000, AutomationKind::Set(-6.0))];
    let input = dc(1.0, 3000, 2);
    for block in [1usize, 7, 64, 333, 1000, 1001, 4096] {
        let mut ex = with_plan(&snap, &events, block);
        let out = run(&mut ex, &input, block);
        assert_eq!(out[999 * 2], 1.0, "block {block}: before the event");
        assert_eq!(
            out[1000 * 2],
            lin(-6.0),
            "block {block}: on the event frame"
        );
        assert_eq!(
            out[1000 * 2 + 1],
            lin(-6.0),
            "both channels change on the same frame"
        );
        assert_eq!(out[2999 * 2], lin(-6.0));
    }
}

#[test]
fn events_on_the_same_frame_apply_in_the_order_they_were_added() {
    let (snap, n) = gain_graph();
    let events = [
        ev(n, 500, AutomationKind::Set(-3.0)),
        ev(n, 500, AutomationKind::Set(-12.0)),
    ];
    let out = run(&mut with_plan(&snap, &events, 256), &dc(1.0, 1000, 2), 256);
    assert_eq!(
        out[500 * 2],
        lin(-12.0),
        "the later of two events at one frame wins"
    );
}

#[test]
fn a_ramp_is_linear_reaches_its_target_exactly_and_is_independent_of_block_size() {
    let (snap, n) = gain_graph();
    let events = [ev(
        n,
        2000,
        AutomationKind::RampTo {
            value: -20.0,
            frames: 1000,
        },
    )];
    let input = dc(1.0, 5000, 2);
    let reference = run(&mut with_plan(&snap, &events, 512), &input, 512);
    for block in [1usize, 5, 31, 32, 33, 100, 512, 2048] {
        assert_eq!(
            run(&mut with_plan(&snap, &events, block), &input, block),
            reference,
            "block {block}"
        );
    }
    assert_eq!(reference[1999 * 2], 1.0);
    assert_eq!(
        reference[3000 * 2],
        lin(-20.0),
        "exact at the end of the ramp"
    );
    assert_eq!(reference[4999 * 2], lin(-20.0));
    // monotonic, and close to the straight line in dB at the middle (it is stepped on a 32-frame grid)
    let ramp: Vec<f32> = (2000..3000).map(|f| reference[f * 2]).collect();
    assert!(ramp.windows(2).all(|w| w[1] <= w[0]));
    let mid_db = 20.0 * reference[2500 * 2].log10();
    assert!((mid_db + 10.0).abs() < 0.7, "mid-ramp {mid_db} dB");
}

#[test]
fn automation_values_are_clamped_and_unknown_targets_are_refused_before_playback() {
    let (snap, n) = gain_graph();
    let mut ex = prepare(&snap, 256);
    let bad = [AutomationEvent {
        node: n,
        param: 9,
        frame: 0,
        kind: AutomationKind::Set(0.0),
    }];
    assert!(AutomationPlan::compile(&bad, &ex.catalog())
        .unwrap_err()
        .contains("does not exist"));
    let loud = [ev(n, 0, AutomationKind::Set(500.0))];
    ex.set_plan(Some(Box::new(
        AutomationPlan::compile(&loud, &ex.catalog()).unwrap(),
    )));
    let out = run(&mut ex, &dc(1.0, 64, 2), 64);
    assert_eq!(
        out[0],
        lin(24.0),
        "+500 dB is clamped to the parameter's +24 dB maximum"
    );
    // the same check through the compile entry point that the compiler thread uses
    let req = runtime::CompileRequest {
        snapshot: snap,
        config: cfg(256),
        options: PrepareOptions::default(),
        automation: bad.to_vec(),
    };
    assert!(runtime::compile_now(&req, &BuiltinFactory::new())
        .err()
        .unwrap()
        .to_string()
        .contains("does not exist"));
}

#[test]
fn a_seek_lands_on_the_values_automation_has_at_that_position() {
    let (snap, n) = gain_graph();
    let events = [
        ev(n, 1000, AutomationKind::Set(-6.0)),
        ev(
            n,
            4000,
            AutomationKind::RampTo {
                value: -30.0,
                frames: 2000,
            },
        ),
    ];
    let mut ex = with_plan(&snap, &events, 256);
    let input = dc(1.0, 64, 2);
    let first = |ex: &mut Executor| run(ex, &input, 64)[0];
    ex.seek(500);
    assert_eq!(first(&mut ex), 1.0);
    ex.seek(2000);
    assert_eq!(first(&mut ex), lin(-6.0));
    ex.seek(7000);
    assert_eq!(first(&mut ex), lin(-30.0));
    ex.seek(5000); // halfway down the ramp: -6 -> -30 dB, 1000 of 2000 frames in
    let mid = 20.0 * first(&mut ex).log10();
    assert!((mid + 18.0).abs() < 0.5, "{mid}");
    ex.seek(0);
    assert_eq!(
        first(&mut ex),
        1.0,
        "back before every event, the parameter returns to its starting value"
    );
}

#[test]
fn faders_and_edges_are_automatable_through_reserved_ids() {
    let (snap, n) = gain_graph();
    let events = [AutomationEvent {
        node: n,
        param: PARAM_NODE_GAIN_DB,
        frame: 2400,
        kind: AutomationKind::Set(-12.0),
    }];
    let out = run(&mut with_plan(&snap, &events, 480), &dc(1.0, 9600, 2), 480);
    assert_eq!(out[2000 * 2], 1.0);
    assert!(
        (out[9000 * 2] - lin(-12.0)).abs() < 1e-6,
        "the fader has ramped to its new level"
    );
    assert!(
        out[2401 * 2] < 1.0 && out[2401 * 2] > lin(-12.0),
        "and ramps rather than steps"
    );
}

#[test]
fn live_and_offline_automation_render_identically() {
    use audio_core::runtime::{channel, GraphRunner};
    let (snap, n) = gain_graph();
    let events = [
        ev(n, 700, AutomationKind::Set(-4.0)),
        ev(
            n,
            1500,
            AutomationKind::RampTo {
                value: 3.0,
                frames: 900,
            },
        ),
        ev(n, 4000, AutomationKind::Set(-40.0)),
    ];
    let input = sine(8000, 2);
    let offline = run(&mut with_plan(&snap, &events, 512), &input, 512);
    // live: through the runner, in awkward block sizes
    let (_ctl, rend) = channel(8, 8);
    let mut runner =
        GraphRunner::new(Box::new(with_plan(&snap, &events, 512)), rend, None).unwrap();
    let mut live = vec![0.0; input.len()];
    let (mut pos, mut step) = (0, 1usize);
    while pos < 8000 {
        let n = (step * 53 % 400 + 1).min(8000 - pos);
        runner.process_one(
            &input[pos * 2..(pos + n) * 2],
            &mut live[pos * 2..(pos + n) * 2],
        );
        pos += n;
        step += 1;
    }
    assert_eq!(
        live, offline,
        "the live path and the offline renderer follow the same plan to the same bits"
    );
}

#[test]
fn many_parameters_automate_together_without_exhausting_anything() {
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let eq = g.add_eq(&[]).unwrap();
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, i, eq);
    link(&mut g, eq, o);
    let snap = g.snapshot(1).unwrap();
    let mut events = Vec::new();
    for band in 0..10u16 {
        events.push(AutomationEvent {
            node: eq,
            param: band * 4 + 1,
            frame: 0,
            kind: AutomationKind::Set(3.0),
        });
    }
    events.push(AutomationEvent {
        node: eq,
        param: builtin::EQ_COUNT_PARAM,
        frame: 0,
        kind: AutomationKind::Set(10.0),
    });
    for band in 0..10u16 {
        events.push(AutomationEvent {
            node: eq,
            param: band * 4,
            frame: 100,
            kind: AutomationKind::RampTo {
                value: 200.0 * (band + 1) as f32,
                frames: 4000,
            },
        });
    }
    events.sort_by_key(|e| e.frame);
    let mut ex = prepare(&snap, 256);
    ex.set_plan(Some(Box::new(
        AutomationPlan::compile(&events, &ex.catalog()).unwrap(),
    )));
    let out = run(&mut ex, &sine(9600, 2), 256);
    assert!(out.iter().all(|s| s.is_finite()));
    assert_eq!(ex.ramp_overflows(), 0);
}
