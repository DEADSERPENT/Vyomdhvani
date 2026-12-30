//! Decoder worker: owns the file, the decoder and the resampler. Runs on its own thread, so I/O,
//! allocation and resampling never touch the render thread.

use crate::core::Shared;
use audio_decode::StreamDecoder;
use audio_resample::StreamResampler;
use audio_timeline::Live;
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

/// The timeline's worker: the same job as the decoder's (keep the ring full, answer seeks by epoch) with the source being the
/// timeline rendered a block at a time. It renders at the session rate and the resampler takes it to the endpoint's rate.
pub(crate) fn run_timeline(
    live: Arc<Live>,
    mut rs: StreamResampler,
    mut prod: Producer<f32>,
    shared: Arc<Shared>,
    out_rate: u32,
) {
    const BLOCK: usize = 1024;
    let session_rate = live.rate() as f64;
    let mut my_epoch = 0u64;
    let mut pushed_total = 0u64;
    let mut at = 0u64; // timeline frame of the next block
    let mut block = vec![[0.0f32; 2]; BLOCK];
    let mut raw: Vec<f32> = Vec::with_capacity(BLOCK * 2);
    let mut pending: Vec<f32> = Vec::with_capacity(65536);
    let mut pending_pos = 0usize;
    let mut eof = false;

    while !shared.shutdown.load(Ordering::Acquire) {
        let target = shared.target_epoch.load(Ordering::Acquire);
        if target != my_epoch {
            let secs = f64::from_bits(shared.seek_bits.load(Ordering::Acquire));
            at = (secs * session_rate) as u64;
            rs.reset();
            pending.clear();
            pending_pos = 0;
            eof = false;
            shared.eof.store(false, Ordering::Release);
            shared.ack_boundary.store(pushed_total, Ordering::Release);
            shared
                .ack_start_frame
                .store((secs * out_rate as f64) as u64, Ordering::Release);
            shared.ack_epoch.store(target, Ordering::Release);
            my_epoch = target;
            continue;
        }

        if pending_pos < pending.len() {
            let free = prod.slots();
            let n = (pending.len() - pending_pos).min(free) / 2 * 2;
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

        // the end is read each block: an edit may have lengthened or shortened the work
        let (end, sound_end) = live.ends();
        // a loop inside the work: the block stops exactly at the end of the range and the next one starts at its beginning
        let lp = live
            .loop_range()
            .filter(|&(s, e)| e > s && (s < end || (s..e).contains(&at)));
        // a range may reach past the work, as when recording there: it goes round at its own length
        if at >= sound_end && !lp.is_some_and(|(s, e)| (s..e).contains(&at)) {
            if let Err(e) = rs.finish(&mut pending) {
                shared.set_error(e);
            }
            eof = true;
            continue;
        }
        let limit = match lp {
            Some((_, le)) if at < le => le,
            _ => sound_end,
        };
        let n = ((limit - at) as usize).min(BLOCK);
        live.render(at, &mut block[..n]);
        at += n as u64;
        if let Some((ls, le)) = lp {
            if at == le {
                at = ls;
            }
        }
        raw.clear();
        raw.extend(block[..n].iter().flat_map(|f| f.iter().copied()));
        if let Err(e) = rs.process(&raw, &mut pending) {
            shared.set_error(e);
            eof = true;
        }
    }
}
