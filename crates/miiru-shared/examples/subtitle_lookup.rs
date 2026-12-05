use miiru_shared::subtitles::{SubtitleCue, SubtitleFormat, SubtitleTrack};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    time::Instant,
};

struct CountBytes;
static COUNT: AtomicBool = AtomicBool::new(false);
static BYTES: AtomicUsize = AtomicUsize::new(0);
#[global_allocator]
static ALLOC: CountBytes = CountBytes;
unsafe impl GlobalAlloc for CountBytes {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNT.load(Relaxed) {
            BYTES.fetch_add(layout.size(), Relaxed);
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let mode = args[1].as_str();
    let n: usize = args[2].parse().unwrap();
    assert!(n > 0);
    let track = SubtitleTrack {
        id: "episode".into(),
        label: "Japanese".into(),
        language: Some("ja".into()),
        format: SubtitleFormat::Srt,
        segments: vec![],
        cues: (0..n)
            .map(|i| SubtitleCue {
                index: i,
                start_ms: i as u64 * 1000,
                end_ms: i as u64 * 1000 + 1400,
                text: format!("今日も日本語を勉強しています。 {i}"),
                speaker: None,
            })
            .collect(),
    };
    let index = miiru_shared::subtitles::CueLookup::new(&track.cues);
    let lookup = |t| match mode {
        "baseline" => black_box(&track)
            .clone()
            .cues
            .into_iter()
            .filter(|c| c.start_ms <= t && t <= c.end_ms)
            .collect::<Vec<_>>(),
        "optimized" => index.active(&black_box(&track).cues, t).cloned().collect(),
        _ => panic!("unknown mode"),
    };
    let ticks = 1000;
    let target = |i: usize| ((i * 7919 % n) as u64) * 1000 + 200;
    COUNT.store(true, Relaxed);
    for i in 0..ticks {
        black_box(lookup(target(i)));
    }
    COUNT.store(false, Relaxed);
    let mut times = Vec::new();
    let mut checksum = 0;
    for _ in 0..5 {
        let start = Instant::now();
        for i in 0..ticks {
            for cue in black_box(lookup(target(i))) {
                checksum += cue.index as u64 + 1;
            }
        }
        times.push(start.elapsed().as_nanos() / ticks as u128);
    }
    times.sort_unstable();
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        if let Some(peak) = status.lines().find(|line| line.starts_with("VmHWM:")) {
            println!("{peak}");
        }
    }
    println!(
        "{mode} cues={n} median_ns/tick={} bytes_allocated/tick={} checksum={checksum}",
        times[2],
        BYTES.load(Relaxed) / ticks
    );
}
