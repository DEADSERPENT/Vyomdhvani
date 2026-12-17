//! Phase 1: typed ports, validation, cycle detection, explicit conversion. All of it happens before playback.

mod common;
use audio_core::builtin::BuiltinFactory;
use audio_core::exec::{Executor, PrepareOptions};
use audio_core::*;
use audio_types::ChannelLayout;
use common::*;

fn mono() -> PortFormat {
    PortFormat::Layout(ChannelLayout::Mono)
}

#[test]
fn mono_to_stereo_is_refused_with_a_message_that_says_what_to_do() {
    let mut g = GraphBuilder::new();
    let i = g.add_input(mono()).unwrap();
    let o = g.add_output(stereo()).unwrap();
    let e = g
        .connect(PortId::output(i, 0), PortId::input(o, 0))
        .unwrap_err();
    assert!(matches!(e, GraphError::IncompatibleFormats { .. }));
    let msg = e.to_string();
    assert!(
        msg.contains("mono")
            && msg.contains("stereo")
            && msg.contains("'input'")
            && msg.contains("'output'"),
        "{msg}"
    );
    assert!(msg.contains("conversion node"), "{msg}");
}

#[test]
fn an_explicit_conversion_node_makes_the_same_route_legal_and_audible() {
    let mut g = GraphBuilder::new();
    let i = g.add_input(mono()).unwrap();
    let c = g
        .add_convert(ChannelLayout::Mono, ChannelLayout::Stereo)
        .unwrap();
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
    assert_eq!(ex.io_signature().inputs, vec![1]);
    assert_eq!(ex.io_signature().outputs, vec![2]);
    let input: Vec<f32> = (0..512).map(|i| (i as f32 * 0.01).sin()).collect();
    let mut out = vec![0.0; 1024];
    ex.process(&[&input], &mut [&mut out], 512);
    for f in 0..512 {
        assert_eq!(out[2 * f], input[f]);
        assert_eq!(out[2 * f + 1], input[f]);
    }
}

#[test]
fn conversions_that_are_not_defined_are_refused_at_build_time() {
    let mut g = GraphBuilder::new();
    assert!(g
        .add_convert(ChannelLayout::Stereo, ChannelLayout::Surround51)
        .unwrap_err()
        .to_string()
        .contains("no conversion is defined"));
    assert!(g
        .add_convert(ChannelLayout::Stereo, ChannelLayout::Stereo)
        .is_err());
    for l in [
        ChannelLayout::Surround51,
        ChannelLayout::Surround51Side,
        ChannelLayout::Surround71,
        ChannelLayout::Surround71Wide,
    ] {
        assert!(
            g.add_convert(l, ChannelLayout::Stereo).is_ok(),
            "{l} folds to stereo"
        );
    }
}

#[test]
fn control_and_audio_ports_never_connect() {
    let mut g = GraphBuilder::new();
    let a = g
        .add_node(
            "lfo",
            vec![],
            vec![PortSpec::control("cv")],
            LatencySamples(0),
        )
        .unwrap();
    let b = g
        .add_node(
            "gain",
            vec![
                PortSpec::new("in", PortFormat::Any),
                PortSpec::control("gain cv"),
            ],
            vec![PortSpec::new("out", PortFormat::Any)],
            LatencySamples(0),
        )
        .unwrap();
    let c = g.add_input(stereo()).unwrap();
    // control to audio, audio to control: refused in both directions
    assert!(matches!(
        g.connect(PortId::output(a, 0), PortId::input(b, 0)),
        Err(GraphError::KindMismatch { .. })
    ));
    assert!(matches!(
        g.connect(PortId::output(c, 0), PortId::input(b, 1)),
        Err(GraphError::KindMismatch { .. })
    ));
    // control to control is a legal connection in the model...
    assert!(g.connect(PortId::output(a, 0), PortId::input(b, 1)).is_ok());
    // ...but the executor refuses to pretend it runs it; automation is the way to drive a parameter
    let o = g.add_output(PortFormat::Any).unwrap();
    link(&mut g, c, b);
    link(&mut g, b, o);
    let err = Executor::prepare(
        &g.snapshot(1).unwrap(),
        &cfg(256),
        &BuiltinFactory::new(),
        PrepareOptions::default(),
    )
    .err()
    .unwrap();
    assert!(err.to_string().contains("control"), "{err}");
}

#[test]
fn self_loops_two_node_loops_and_long_loops_are_all_found() {
    // self-loop
    let mut g = GraphBuilder::new();
    let a = g.add_gain(0.0).unwrap();
    assert_eq!(
        g.connect(PortId::output(a, 0), PortId::input(a, 0)),
        Err(GraphError::SelfConnection(a))
    );
    assert_eq!(
        g.connect_feedback(PortId::output(a, 0), PortId::input(a, 0)),
        Err(GraphError::SelfConnection(a)),
        "even a feedback edge cannot be a self-loop"
    );
    // two nodes
    let b = g.add_gain(0.0).unwrap();
    link(&mut g, a, b);
    link(&mut g, b, a);
    match g.snapshot(1) {
        Err(GraphError::Cycle(nodes)) => assert!(nodes.contains(&a) && nodes.contains(&b)),
        other => panic!("{other:?}"),
    }
    // a ten-node ring
    let mut g = GraphBuilder::new();
    let ids: Vec<NodeId> = (0..10).map(|_| g.add_gain(0.0).unwrap()).collect();
    for w in ids.windows(2) {
        link(&mut g, w[0], w[1]);
    }
    assert!(g.snapshot(1).is_ok(), "a chain is not a loop");
    assert!(
        g.would_loop(ids[9], ids[0]),
        "an editor can ask before connecting"
    );
    assert!(!g.would_loop(ids[0], ids[9]));
    link(&mut g, ids[9], ids[0]);
    let e = g.snapshot(1).unwrap_err();
    assert!(
        matches!(e, GraphError::Cycle(ref n) if n.len() == 10),
        "{e}"
    );
    assert!(e.to_string().contains("without a feedback edge"));
}

#[test]
fn a_loop_closed_by_a_feedback_edge_is_allowed_and_delayed_one_block() {
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let bus = g.add_bus(0.0, false).unwrap();
    let fb = g.add_gain(-6.0206).unwrap(); // x0.5
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, i, bus);
    link(&mut g, bus, fb);
    link(&mut g, bus, o);
    g.connect_feedback(PortId::output(fb, 0), PortId::input(bus, 0))
        .unwrap();
    let mut ex = prepare(&g.snapshot(1).unwrap(), 64);
    let out = run(&mut ex, &impulse(64 * 4, 2), 64);
    let at = |f: usize| out[f * 2];
    assert_eq!(at(0), 1.0);
    assert!((at(64) - 0.5).abs() < 1e-4, "{}", at(64));
    assert!((at(128) - 0.25).abs() < 1e-4, "{}", at(128));
    assert!((at(192) - 0.125).abs() < 1e-4, "{}", at(192));
}

#[test]
fn a_sample_rate_the_node_cannot_run_at_is_refused() {
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let n = g.add_gain(0.0).unwrap();
    g.node_mut(n).unwrap().sample_rate = Some(44_100);
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, i, n);
    link(&mut g, n, o);
    let e = Executor::prepare(
        &g.snapshot(1).unwrap(),
        &cfg(256),
        &BuiltinFactory::new(),
        PrepareOptions::default(),
    )
    .err()
    .unwrap();
    assert!(
        matches!(
            e,
            GraphError::SampleRate {
                wants: 44_100,
                graph: 48_000,
                ..
            }
        ),
        "{e}"
    );
    assert!(e.to_string().contains("44100") && e.to_string().contains("48000"));
}

#[test]
fn disconnected_required_ports_are_reported_by_name() {
    // an output node with nothing feeding it
    let mut g = GraphBuilder::new();
    g.add_input(stereo()).unwrap();
    g.add_output(stereo()).unwrap();
    let e = Executor::prepare(
        &g.snapshot(1).unwrap(),
        &cfg(256),
        &BuiltinFactory::new(),
        PrepareOptions::default(),
    )
    .err()
    .unwrap();
    assert!(matches!(e, GraphError::Unconnected { .. }));
    assert!(
        e.to_string().contains("'output'") && e.to_string().contains("'in'"),
        "{e}"
    );
    // an any-channel input whose width can only come from a source that is not there
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let lonely = g.add_gain(0.0).unwrap();
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, i, o);
    let snap = g.snapshot(1).unwrap();
    assert_eq!(snap.unconnected_inputs(), vec![PortId::input(lonely, 0)]);
    assert!(matches!(
        Executor::prepare(
            &snap,
            &cfg(256),
            &BuiltinFactory::new(),
            PrepareOptions::default()
        ),
        Err(GraphError::Unconnected { .. })
    ));
}

#[test]
fn channel_counts_are_checked_through_channel_agnostic_nodes() {
    // mono -> gain -> stereo: both ends are legal to `connect` (a gain takes anything), but the widths disagree
    let mut g = GraphBuilder::new();
    let i = g.add_input(mono()).unwrap();
    let n = g.add_gain(0.0).unwrap();
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, i, n);
    link(&mut g, n, o);
    let e = Executor::prepare(
        &g.snapshot(1).unwrap(),
        &cfg(256),
        &BuiltinFactory::new(),
        PrepareOptions::default(),
    )
    .err()
    .unwrap();
    let msg = e.to_string();
    assert!(
        msg.contains("1 channels") && msg.contains("takes 2") && msg.contains("conversion"),
        "{msg}"
    );
}

#[test]
fn duplicates_unknown_ports_and_wrong_directions_are_refused() {
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, i, o);
    assert!(matches!(
        g.connect(PortId::output(i, 0), PortId::input(o, 0)),
        Err(GraphError::DuplicateEdge(..))
    ));
    assert!(matches!(
        g.connect(PortId::output(i, 5), PortId::input(o, 0)),
        Err(GraphError::UnknownPort(_))
    ));
    assert_eq!(
        g.connect(PortId::input(o, 0), PortId::output(i, 0)),
        Err(GraphError::WrongDirection)
    );
    assert!(matches!(
        g.connect(PortId::output(NodeId(99), 0), PortId::input(o, 0)),
        Err(GraphError::UnknownNode(_))
    ));
}

#[test]
fn declared_latency_must_match_the_processor() {
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let d = g.add_delay(100).unwrap();
    g.node_mut(d).unwrap().latency = LatencySamples(99); // the node lies about its latency
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, i, d);
    link(&mut g, d, o);
    let e = Executor::prepare(
        &g.snapshot(1).unwrap(),
        &cfg(256),
        &BuiltinFactory::new(),
        PrepareOptions::default(),
    )
    .err()
    .unwrap();
    assert!(
        e.to_string().contains("declares 99") && e.to_string().contains("reports 100"),
        "{e}"
    );
}

#[test]
fn an_unknown_node_kind_fails_preparation_and_names_it() {
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let x = common::custom(&mut g, "flux-capacitor", 0, vec![]);
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, i, x);
    link(&mut g, x, o);
    let e = Executor::prepare(
        &g.snapshot(1).unwrap(),
        &cfg(256),
        &BuiltinFactory::new(),
        PrepareOptions::default(),
    )
    .err()
    .unwrap();
    assert!(e.to_string().contains("flux-capacitor"), "{e}");
}

#[test]
fn an_existing_serial_chain_still_orders_and_compiles_as_before() {
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let eq = g.add_eq(&[]).unwrap();
    let fx = g.add_fx().unwrap();
    let lim = g.add_limiter(SR, -1.0).unwrap();
    let o = g.add_output(stereo()).unwrap();
    for (a, b) in [(i, eq), (eq, fx), (fx, lim), (lim, o)] {
        link(&mut g, a, b);
    }
    let snap = g.snapshot(7).unwrap();
    let sched = snap.compile(&cfg(256)).unwrap();
    assert_eq!(sched.order, vec![i, eq, fx, lim, o]);
    assert!(
        sched.compensation.is_empty(),
        "a serial chain needs no alignment"
    );
    assert_eq!(
        sched.total_latency.0 as usize,
        audio_dsp::Limiter::new(SR, 2, -1.0, 1.5, 80.0).latency_frames()
    );
}
