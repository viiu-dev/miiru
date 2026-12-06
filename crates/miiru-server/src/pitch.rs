use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
    sync::OnceLock,
};

use flate2::read::GzDecoder;
use miiru_shared::pitch::{PitchEntry, classify_pitch};

static KANJIUM_GZIP: &[u8] = include_bytes!("../data/kanjium_pitch.tsv.gz");

/// Compact single-buffer pitch accent index: avoids ~250k heap `String` allocations
/// (~4.5 MB total vs ~20 MB with `HashMap<String, (String, u8)>`) and serves O(log N) lookups.
struct PitchArena {
    buf: String,
    // (word_off, word_len, read_off, read_len, downstep) sorted by word
    entries: Vec<(u32, u16, u32, u16, u8)>,
}

impl PitchArena {
    #[inline]
    fn word(&self, e: &(u32, u16, u32, u16, u8)) -> &str {
        let start = e.0 as usize;
        &self.buf[start..start + e.1 as usize]
    }

    #[inline]
    fn reading(&self, e: &(u32, u16, u32, u16, u8)) -> &str {
        let start = e.2 as usize;
        &self.buf[start..start + e.3 as usize]
    }

    fn get(&self, target: &str) -> Option<(&str, u8)> {
        let idx = self
            .entries
            .binary_search_by(|e| self.word(e).cmp(target))
            .ok()?;
        let e = &self.entries[idx];
        Some((self.reading(e), e.4))
    }
}

// Lazily populated only on first lookup when pitch accent is enabled.
static PITCH_INDEX: OnceLock<PitchArena> = OnceLock::new();

#[cfg(test)]
pub fn is_loaded() -> bool {
    PITCH_INDEX.get().is_some()
}

fn load_index() -> &'static PitchArena {
    PITCH_INDEX.get_or_init(|| {
        let decoder = GzDecoder::new(KANJIUM_GZIP);
        let reader = BufReader::new(decoder);
        let mut buf = String::with_capacity(2_600_000);
        let mut entries: Vec<(u32, u16, u32, u16, u8)> = Vec::with_capacity(115_000);
        let mut last_word_range: Option<(usize, usize)> = None;

        for line in reader.lines().map_while(Result::ok) {
            let mut parts = line.split('\t');
            let Some(word) = parts.next() else { continue };
            let Some(reading) = parts.next() else { continue };
            let Some(ds_raw) = parts.next() else { continue };
            let Ok(downstep) = ds_raw.parse::<u8>() else { continue };
            if word.is_empty() || word.len() > u16::MAX as usize || reading.len() > u16::MAX as usize
            {
                continue;
            }
            if let Some((ls, le)) = last_word_range
                && &buf[ls..le] == word
            {
                continue;
            }
            let word_off = buf.len();
            buf.push_str(word);
            let read_off = if reading == word {
                word_off
            } else {
                let off = buf.len();
                buf.push_str(reading);
                off
            };
            last_word_range = Some((word_off, word_off + word.len()));
            entries.push((
                word_off as u32,
                word.len() as u16,
                read_off as u32,
                reading.len() as u16,
                downstep,
            ));
        }

        buf.shrink_to_fit();
        entries.sort_unstable_by(|a, b| {
            let wa = &buf[a.0 as usize..a.0 as usize + a.1 as usize];
            let wb = &buf[b.0 as usize..b.0 as usize + b.1 as usize];
            wa.cmp(wb)
        });
        entries.dedup_by(|b, a| {
            let wa = &buf[a.0 as usize..a.0 as usize + a.1 as usize];
            let wb = &buf[b.0 as usize..b.0 as usize + b.1 as usize];
            wa == wb
        });
        entries.shrink_to_fit();

        PitchArena { buf, entries }
    })
}

pub fn lookup_words(words: &[String], enabled: bool) -> BTreeMap<String, PitchEntry> {
    if !enabled || words.is_empty() {
        return BTreeMap::new();
    }
    let index = load_index();
    let mut out = BTreeMap::new();
    for raw in words.iter().take(256) {
        let word = raw.trim();
        if word.is_empty() || out.contains_key(word) {
            continue;
        }
        if let Some((reading, downstep)) = index.get(word) {
            out.insert(
                word.to_owned(),
                PitchEntry {
                    word: word.to_owned(),
                    reading: reading.to_owned(),
                    downstep,
                    pattern: classify_pitch(reading, downstep),
                },
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use miiru_shared::pitch::PitchPattern;

    #[test]
    fn disabled_lookup_stays_unloaded_and_enabled_finds_real_kanjium_entries() {
        let empty = lookup_words(&["食べる".into(), "日本".into()], false);
        assert!(empty.is_empty());

        let found = lookup_words(&["食べる".into(), "安い".into(), "日本".into()], true);
        assert!(is_loaded());
        let taberu = found.get("食べる").expect("食べる present in Kanjium");
        assert_eq!(taberu.reading, "たべる");
        assert_eq!(taberu.downstep, 2);
        assert_eq!(taberu.pattern, PitchPattern::Nakadaka);

        let yasui = found.get("安い").expect("安い present in Kanjium");
        assert_eq!(yasui.reading, "やすい");
        assert_eq!(yasui.downstep, 2);
    }
}
