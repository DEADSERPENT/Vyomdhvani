#![allow(dead_code)]
//! Shared builders for the graph-engine tests.

use audio_core::builtin::BuiltinFactory;
use audio_core::exec::{Executor, PrepareOptions};
use audio_core::{
    GraphBuilder, GraphSnapshot, LatencySamples, NodeId, PortFormat, PortId, PortSpec,
    ProcessConfig,
};
use audio_types::ChannelLayout;

pub const SR: u32 = 48_000;

pub fn stereo() -> PortFormat {
    PortFormat::Layout(ChannelLayout::Stereo)
}

pub fn cfg(max_block: usize) -> ProcessConfig {
    ProcessConfig::new(SR, max_block, 2)
}

pub fn link(g: &mut GraphBuilder, a: NodeId, b: NodeId) {
    g.connect(PortId::output(a, 0), PortId::input(b, 0))
        .unwrap();
}

pub fn prepare(snap: &GraphSnapshot, max_block: usize) -> Executor {
    Executor::prepare(
        snap,
        &cfg(max_block),
        &BuiltinFactory::new(),
        PrepareOptions::default(),
    )
    .unwrap()
}

/// Run a one-input one-output graph over `input`, `block` frames at a time (the last block may be shorter).
pub fn run(exec: &mut Executor, input: &[f32], block: usize) -> Vec<f32> {
    let ch = exec.io_signature().inputs[0];
    let mut out = vec![0.0; input.len()];
    let mut pos = 0;
    while pos < input.len() {
        let n = (block * ch).min(input.len() - pos);
        exec.process_one(&input[pos..pos + n], &mut out[pos..pos + n]);
        pos += n;
    }
    out
}

/// `frames` frames of a constant, `ch` channels.
pub fn dc(value: f32, frames: usize, ch: usize) -> Vec<f32> {
    vec![value; frames * ch]
}

pub fn impulse(frames: usize, ch: usize) -> Vec<f32> {
    let mut v = vec![0.0; frames * ch];
    for c in 0..ch {
        v[c] = 1.0;
    }
    v
}

/// A node of a made-up kind with any-channel ports, for tests that bring their own processor.
pub fn custom(g: &mut GraphBuilder, kind: &str, latency: u32, args: Vec<f32>) -> NodeId {
    let id = g
        .add_node(
            kind,
            vec![PortSpec::new("in", PortFormat::Any)],
            vec![PortSpec::new("out", PortFormat::Any)],
            LatencySamples(latency),
        )
        .unwrap();
    g.node_mut(id).unwrap().args = args;
    id
}

/// input -> kind(gain_db) -> output, stereo.
pub fn simple(gain_db: f32) -> (GraphBuilder, NodeId, NodeId, NodeId) {
    let mut g = GraphBuilder::new();
    let i = g.add_input(stereo()).unwrap();
    let n = g.add_gain(gain_db).unwrap();
    let o = g.add_output(stereo()).unwrap();
    link(&mut g, i, n);
    link(&mut g, n, o);
    (g, i, n, o)
}

pub fn lin(db: f32) -> f32 {
    audio_dsp::db_to_lin(db as f64) as f32
}
