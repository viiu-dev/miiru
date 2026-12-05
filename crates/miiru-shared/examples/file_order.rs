use miiru_shared::{StreamFileEntry, sort_stream_files_for_playback};
use std::{hint::black_box, time::Instant};

fn main() {
    for count in [24, 2048] {
        let input: Vec<_> = (0..count)
            .map(|index| {
                let n = index * 149 % count;
                StreamFileEntry {
                    file_id: index,
                    name: format!(
                        "Season {:02}/[Group] Series - S{:02}E{:02} (1080p).mkv",
                        n / 100 + 1,
                        n / 100 + 1,
                        n % 100 + 1
                    ),
                    length: 512_000,
                    is_video: true,
                    is_subtitle: false,
                }
            })
            .collect();
        let mut times = Vec::new();
        let mut checksum = 0u64;
        for _ in 0..9 {
            let mut files = input.clone();
            let start = Instant::now();
            sort_stream_files_for_playback(black_box(&mut files));
            times.push(start.elapsed().as_nanos());
            checksum = files.iter().fold(0u64, |sum, f| {
                sum.wrapping_mul(31).wrapping_add(f.file_id as u64)
            });
        }
        times.sort();
        println!("{count} files: {} ns; checksum {checksum}", times[4]);
    }
}
