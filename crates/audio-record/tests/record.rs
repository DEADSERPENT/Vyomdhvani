//! ENG-05: what goes into the feed is what is in the files; a stalled disk is counted, never silent; a killed process leaves
//! a take that recovers; and the capture side does not allocate.

use audio_encode::{WavFormat, HEADER_LEN};
use audio_record::{recover, take, DiskWorker, TakeSpec};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::{Path, PathBuf};

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

struct Counting;

fn count() {
    if COUNTING.with(Cell::get) {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        count();
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static A: Counting = Counting;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vyom-record-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Sample `i` of the test signal: exact in f32 and different for every index in range.
fn value(i: u64) -> f32 {
    (i % 16_000_000) as f32 / 16_777_216.0
}

fn block(first_frame: u64, frames: usize, channels: usize) -> Vec<f32> {
    (0..(frames * channels) as u64)
        .map(|i| value(first_frame * channels as u64 + i))
        .collect()
}

/// The float samples of a WAV file, checking that the header agrees with the file length.
fn samples(path: &Path) -> Vec<f32> {
    let b = std::fs::read(path).unwrap();
    let data = u32::from_le_bytes(b[64..68].try_into().unwrap()) as usize;
    assert_eq!(
        b.len(),
        HEADER_LEN + data,
        "{}: header and length disagree",
        path.display()
    );
    assert_eq!(
        u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize,
        60 + data
    );
    b[HEADER_LEN..]
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn markers(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "rec")
        })
        .count()
}

#[test]
fn every_frame_of_an_eight_channel_take_reaches_the_file_through_the_worker() {
    let dir = scratch("exact");
    let spec = TakeSpec::new(dir.join("take.wav"), 48_000, 8);
    let (mut feed, writer) = take(spec).unwrap();
    let worker = DiskWorker::start(vec![writer]).unwrap();
    // one minute of audio in 10 ms packets, faster than real time but slower than the disk
    for k in 0..6000u64 {
        feed.push(&block(k * 480, 480, 8));
        if k % 200 == 199 {
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    }
    drop(feed);
    let report = worker.stop().unwrap().remove(0);
    assert!(report.is_complete(), "{report:?}");
    assert_eq!(report.written_frames, 2_880_000);
    let got = samples(&report.files[0]);
    assert_eq!(got.len(), 2_880_000 * 8);
    assert!(
        got.iter()
            .enumerate()
            .all(|(i, &s)| s.to_bits() == value(i as u64).to_bits()),
        "bit-identical"
    );
    assert_eq!(markers(&dir), 0, "a finished take has no marker");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_long_take_continues_in_more_files_without_losing_or_repeating_a_frame() {
    let dir = scratch("split");
    let mut spec = TakeSpec::new(dir.join("long.wav"), 48_000, 2);
    spec.max_file_bytes = 1000 * 8 + 5; // 1000 frames a file, and a limit that is not a whole frame
    let (mut feed, mut writer) = take(spec).unwrap();
    for k in 0..10u64 {
        feed.push(&block(k * 333, 333, 2));
        writer.pump();
    }
    drop(feed);
    let report = writer.finish();
    assert!(report.is_complete(), "{report:?}");
    let names: Vec<String> = report
        .files
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into())
        .collect();
    assert_eq!(
        names,
        ["long.wav", "long-002.wav", "long-003.wav", "long-004.wav"]
    );
    let all: Vec<f32> = report.files.iter().flat_map(|p| samples(p)).collect();
    assert_eq!(all, block(0, 3330, 2));
    assert_eq!(markers(&dir), 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_stalled_disk_becomes_counted_silence_and_later_audio_stays_in_place() {
    let dir = scratch("stall");
    let mut spec = TakeSpec::new(dir.join("stall.wav"), 1000, 2);
    spec.buffer_seconds = 1.0; // 1000 frames
    let (mut feed, mut writer) = take(spec).unwrap();
    feed.push(&block(0, 600, 2));
    feed.push(&block(600, 600, 2)); // does not fit: lost
    feed.push(&block(1200, 300, 2)); // would fit, but follows the silence that is still owed
    writer.pump();
    feed.push(&block(1500, 100, 2)); // the owed silence goes in first, then this
    writer.pump();
    feed.push(&block(1600, 2000, 2)); // lost at the very end
    drop(feed);
    let report = writer.finish();
    assert!(!report.is_complete());
    assert_eq!(
        (report.captured_frames, report.written_frames),
        (3600, 3600),
        "the length is kept"
    );
    let got = samples(&report.files[0]);
    let want = block(0, 3600, 2);
    // 600 that did not fit plus the 300 behind them, then the 2000 at the end
    assert_eq!(report.dropped_frames, 900 + 2000);
    for f in 0..3600 {
        let lost = (600..1500).contains(&f) || f >= 1600;
        let expect = if lost {
            [0.0, 0.0]
        } else {
            [want[f * 2], want[f * 2 + 1]]
        };
        assert_eq!([got[f * 2], got[f * 2 + 1]], expect, "frame {f}");
    }
    assert_eq!(
        got[1500 * 2],
        want[1500 * 2],
        "audio after the loss is at its true position"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn integer_formats_and_existing_files() {
    let dir = scratch("pcm");
    let mut spec = TakeSpec::new(dir.join("pcm.wav"), 48_000, 1);
    spec.format = WavFormat::Pcm24;
    let (mut feed, writer) = take(spec.clone()).unwrap();
    feed.push(&[0.5, -0.5]);
    feed.push_silence(1);
    feed.glitch(2);
    feed.push(&[0.5]);
    drop(feed);
    let report = writer.finish();
    assert_eq!(
        (
            report.written_frames,
            report.dropped_frames,
            report.glitches
        ),
        (6, 2, 1),
        "the lost input keeps its place"
    );
    let b = std::fs::read(&report.files[0]).unwrap();
    assert_eq!(
        &b[HEADER_LEN..],
        &[0, 0, 0x40, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x40]
    );
    assert!(take(spec).is_err(), "a recording is never overwritten");
    assert_eq!(std::fs::read(&report.files[0]).unwrap(), b);
    assert_eq!(markers(&dir), 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_capture_side_does_not_allocate_or_free() {
    let dir = scratch("alloc");
    let mut spec = TakeSpec::new(dir.join("a.wav"), 48_000, 2);
    spec.buffer_seconds = 0.5;
    let (mut feed, mut writer) = take(spec).unwrap();
    let packet = block(0, 480, 2);
    // long enough to fill the ring, so the path that drops is counted too
    for _ in 0..4 {
        COUNTING.with(|c| c.set(true));
        for _ in 0..200 {
            feed.push(&packet);
            feed.push_silence(480);
            feed.glitch(1);
        }
        COUNTING.with(|c| c.set(false));
        writer.pump();
    }
    assert_eq!(ALLOCATIONS.with(Cell::get), 0);
    assert!(writer.stats().dropped_frames() > 0);
    COUNTING.with(|c| c.set(true));
    drop(Vec::<u8>::with_capacity(16));
    COUNTING.with(|c| c.set(false));
    assert!(ALLOCATIONS.with(Cell::get) > 0, "the counter counts");
    drop(feed);
    writer.finish();
    let _ = std::fs::remove_dir_all(dir);
}

/// The child half of the crash test: records, then dies mid-take. Does nothing unless started by the parent.
#[test]
fn crash_child_process() {
    let Ok(dir) = std::env::var("VYOM_RECORD_CRASH_CHILD") else {
        return;
    };
    let mut spec = TakeSpec::new(Path::new(&dir).join("killed.wav"), 48_000, 2);
    spec.max_file_bytes = 60_000 * 8;
    let (mut feed, mut writer) = take(spec).unwrap();
    for k in 0..200u64 {
        feed.push(&block(k * 480, 480, 2));
        writer.pump();
    }
    // a write cut off in the middle of a frame
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(Path::new(&dir).join("killed-002.wav"))
        .unwrap()
        .write_all(&[1, 2, 3])
        .unwrap();
    std::process::abort();
}

#[test]
fn a_take_cut_off_by_a_kill_recovers_every_whole_frame() {
    let dir = scratch("crash");
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_child_process", "--test-threads=1"])
        .env("VYOM_RECORD_CRASH_CHILD", &dir)
        .status()
        .unwrap();
    assert!(!status.success(), "the child was meant to crash");
    assert_eq!(markers(&dir), 1, "only the file that was open is marked");
    let found = recover(&dir).unwrap();
    assert!(found.failed.is_empty(), "{:?}", found.failed);
    assert_eq!(found.recovered.len(), 1);
    assert_eq!(
        (
            found.recovered[0].frames,
            found.recovered[0].channels,
            found.recovered[0].sample_rate
        ),
        (36_000, 2, 48_000)
    );
    let all: Vec<f32> = [dir.join("killed.wav"), dir.join("killed-002.wav")]
        .iter()
        .flat_map(|p| samples(p))
        .collect();
    assert_eq!(all, block(0, 96_000, 2), "nothing lost, nothing repeated");
    assert_eq!(markers(&dir), 0);
    assert!(recover(&dir).unwrap().recovered.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn recovery_leaves_a_take_that_is_still_recording_and_a_file_it_does_not_understand() {
    let dir = scratch("live");
    let (mut feed, mut writer) = take(TakeSpec::new(dir.join("live.wav"), 48_000, 2)).unwrap();
    feed.push(&block(0, 100, 2));
    writer.pump();
    std::fs::write(dir.join("other.wav"), [7u8; 100]).unwrap();
    std::fs::write(dir.join("other.wav.rec"), b"").unwrap();
    let found = recover(&dir).unwrap();
    assert!(found.recovered.is_empty());
    assert_eq!(found.failed.len(), 1);
    assert_eq!(
        std::fs::read(dir.join("other.wav")).unwrap(),
        [7u8; 100],
        "left as it was"
    );
    drop(feed);
    assert!(writer.finish().is_complete());
    let _ = std::fs::remove_dir_all(dir);
}
