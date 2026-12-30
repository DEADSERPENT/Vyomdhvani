//! A copy of what the engine sends out, with the place on the timeline it belongs to. Recording compares it with what the output
//! really played to find out when each moment was heard.

use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// A stretch of output, all from one run of the source.
#[derive(Clone, Copy, Debug)]
pub struct TapBlock {
    /// Source position of the first frame, in output-rate frames. What the graph holds back is not taken off.
    pub position: u64,
    pub frames: usize,
    /// It follows the block before it without a break.
    pub joined: bool,
    /// When it was made, on the performance counter in 100 ns units.
    pub qpc_100ns: u64,
}

pub(crate) struct TapFeed {
    on: Arc<AtomicBool>,
    samples: Producer<f32>,
    blocks: Producer<TapBlock>,
    joined: bool,
}

type Reader = (Consumer<f32>, Consumer<TapBlock>);

#[derive(Clone)]
pub(crate) struct TapEnd {
    on: Arc<AtomicBool>,
    reader: Arc<Mutex<Reader>>,
}

pub(crate) fn tap(rate: u32) -> (TapFeed, TapEnd) {
    let (samples, samples_rx) = RingBuffer::new(rate as usize * 2);
    let (blocks, blocks_rx) = RingBuffer::new(4096);
    let on = Arc::new(AtomicBool::new(false));
    let feed = TapFeed {
        on: on.clone(),
        samples,
        blocks,
        joined: false,
    };
    let end = TapEnd {
        on,
        reader: Arc::new(Mutex::new((samples_rx, blocks_rx))),
    };
    (feed, end)
}

impl TapFeed {
    /// Something other than the source went out, so the next block does not follow the last.
    pub fn gap(&mut self) {
        self.joined = false;
    }

    /// Keep a block of output, mixed to mono. Real-time safe: a full queue loses the block.
    pub fn push(&mut self, position: u64, out: &[f32], channels: usize) {
        if !self.on.load(Ordering::Acquire) {
            self.joined = false;
            return;
        }
        let frames = out.len() / channels;
        if self.blocks.slots() == 0 {
            self.joined = false;
            return;
        }
        let Ok(chunk) = self.samples.write_chunk_uninit(frames) else {
            self.joined = false;
            return;
        };
        let g = 1.0 / channels as f32;
        chunk.fill_from_iter(
            out.chunks_exact(channels)
                .map(|f| f.iter().sum::<f32>() * g),
        );
        #[cfg(windows)]
        let qpc_100ns = audio_output_wasapi::qpc_now_100ns();
        #[cfg(not(windows))]
        let qpc_100ns = 0;
        let _ = self.blocks.push(TapBlock {
            position,
            frames,
            joined: self.joined,
            qpc_100ns,
        });
        self.joined = true;
    }
}

/// Reads what the engine sends out while it is held.
pub struct Tap {
    end: TapEnd,
    pub rate: u32,
    /// How far what comes out is behind the position it is marked with.
    pub latency_frames: usize,
    /// The output it goes to, as it was chosen (`None` is the default).
    pub device: Option<String>,
}

impl Tap {
    pub(crate) fn new(
        end: TapEnd,
        rate: u32,
        latency_frames: usize,
        device: Option<String>,
    ) -> Self {
        let t = Self {
            end,
            rate,
            latency_frames,
            device,
        };
        t.read(|_, _| {});
        t.end.on.store(true, Ordering::Release);
        t
    }

    /// Everything that went out since the last call.
    pub fn read(&self, mut each: impl FnMut(TapBlock, &[f32])) {
        let Ok(mut r) = self.end.reader.lock() else {
            return;
        };
        let (samples, blocks) = &mut *r;
        let mut mono = Vec::new();
        while let Ok(b) = blocks.pop() {
            mono.resize(b.frames, 0.0);
            let (got, _) = samples.pop_partial_slice(&mut mono);
            debug_assert_eq!(got.len(), b.frames);
            each(b, &mono);
        }
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        self.end.on.store(false, Ordering::Release);
    }
}
