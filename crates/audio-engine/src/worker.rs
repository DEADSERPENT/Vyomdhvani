//! Decoder worker: owns the file, the decoder and the resampler. Runs on its own thread, so I/O,
//! allocation and resampling never touch the render thread.

use crate::core::Shared;
use audio_decode::StreamDecoder;
use audio_resample::StreamResampler;
use rtrb::Producer;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

pub(crate) fn run(
    mut dec: StreamDecoder,
    mut rs: StreamResampler,
    mut prod: Producer<f32>,
    shared: Arc<Shared>,
    ch: usize,
    out_rate: u32,
) {
    let mut my_epoch = 0u64;
    let mut pushed_total = 0u64;
    let mut raw: Vec<f32> = Vec::with_capacity(16384);
    let mut pending: Vec<f32> = Vec::with_capacity(65536);
    let mut pending_pos = 0usize;
    let mut eof = false;

    while !shared.shutdown.load(Ordering::Acquire) {
        let target = shared.target_epoch.load(Ordering::Acquire);
        if target != my_epoch {
            let secs = f64::from_bits(shared.seek_bits.load(Ordering::Acquire));
            let actual = match dec.seek(secs) {
                Ok(a) => a,
                Err(e) => {
                    shared.set_error(format!("seek failed: {e}"));
                    secs
                }
            };
            rs.reset();
            pending.clear();
            pending_pos = 0;
            eof = false;
            shared.eof.store(false, Ordering::Release);
            shared.ack_boundary.store(pushed_total, Ordering::Release);
            shared
                .ack_start_frame
                .store((actual * out_rate as f64) as u64, Ordering::Release);
            shared.ack_epoch.store(target, Ordering::Release);
            my_epoch = target;
            continue;
        }

        if pending_pos < pending.len() {
            // Push whole frames only so the render side never sees a split frame.
            let free = prod.slots();
            let n = (pending.len() - pending_pos).min(free) / ch * ch;
            if n == 0 {
                std::thread::sleep(Duration::from_millis(3));
                continue;
            }
            let (pushed, _) = prod.push_partial_slice(&pending[pending_pos..pending_pos + n]);
            pending_pos += pushed.len();
            pushed_total += pushed.len() as u64;
            continue;
        }
        pending.clear();
        pending_pos = 0;

        if eof {
            shared.eof.store(true, Ordering::Release);
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }

        raw.clear();
        match dec.next_block(&mut raw) {
            Ok(true) => {
                if let Err(e) = rs.process(&raw, &mut pending) {
                    shared.set_error(e);
                    eof = true;
                }
            }
            Ok(false) => {
                if let Err(e) = rs.finish(&mut pending) {
                    shared.set_error(e);
                }
                eof = true;
            }
            Err(e) => {
                shared.set_error(format!("decode error: {e}"));
                let _ = rs.finish(&mut pending);
                eof = true;
            }
        }
    }
}
