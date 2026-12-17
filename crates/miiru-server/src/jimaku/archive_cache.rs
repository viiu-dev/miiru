use std::collections::VecDeque;

use bytes::Bytes;

const MAX_ARCHIVES: usize = 4;
const MAX_ARCHIVE_BYTES: usize = 25 * 1024 * 1024;
const MAX_TOTAL_ARCHIVE_BYTES: usize = 32 * 1024 * 1024;

/// FIFO cache for compressed subtitle archives. Capacity counts only the
/// payload retained by the cache, not downloads held by in-flight requests.
#[derive(Default)]
pub(crate) struct ArchiveCache {
    entries: VecDeque<(String, Bytes)>,
    retained: usize,
}

impl ArchiveCache {
    pub(crate) fn get(&self, url: &str) -> Option<Bytes> {
        self.entries
            .iter()
            .find(|(key, _)| key == url)
            .map(|(_, bytes)| bytes.clone())
    }

    pub(crate) fn insert(&mut self, url: &str, bytes: &Bytes) {
        if bytes.len() > MAX_ARCHIVE_BYTES.min(MAX_TOTAL_ARCHIVE_BYTES) {
            return;
        }
        if let Some(index) = self.entries.iter().position(|(key, _)| key == url) {
            let (_, old) = self.entries.remove(index).expect("cache index exists");
            self.retained -= old.len();
        }
        while self.entries.len() >= MAX_ARCHIVES
            || self.retained + bytes.len() > MAX_TOTAL_ARCHIVE_BYTES
        {
            let (_, old) = self.entries.pop_front().expect("cache over capacity");
            self.retained -= old.len();
        }
        self.retained += bytes.len();
        self.entries.push_back((url.to_owned(), bytes.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respects_byte_budget_across_multiple_archives() {
        let mut cache = ArchiveCache::default();
        for (index, url) in ["first", "second", "third", "fourth"]
            .into_iter()
            .enumerate()
        {
            let large = Bytes::from(vec![index as u8; 16 * 1024 * 1024]);
            cache.insert(url, &large);
            assert_eq!(cache.get(url).unwrap().as_ptr(), large.as_ptr());
            assert!(cache.retained <= MAX_TOTAL_ARCHIVE_BYTES);
        }
        assert_eq!(cache.retained, MAX_TOTAL_ARCHIVE_BYTES);
        assert!(cache.get("first").is_none());
        assert!(cache.get("second").is_none());
        assert_eq!(cache.get("third").unwrap()[0], 2);
        assert_eq!(cache.get("fourth").unwrap()[0], 3);
    }

    #[test]
    fn keeps_four_small_entries_and_does_not_evict_on_oversized_download() {
        let mut cache = ArchiveCache::default();
        let small = Bytes::from_static(b"example");
        for url in ["first", "second", "third", "fourth", "fifth"] {
            cache.insert(url, &small);
        }
        let over_limit = Bytes::from(vec![0; MAX_ARCHIVE_BYTES + 1]);
        cache.insert("uncacheable", &over_limit);
        assert_eq!(cache.retained, 4 * small.len());
        assert!(cache.get("first").is_none());
        assert!(cache.get("uncacheable").is_none());
        for url in ["second", "third", "fourth", "fifth"] {
            assert_eq!(cache.get(url).unwrap().as_ptr(), small.as_ptr());
        }
    }

    #[test]
    fn replacing_an_entry_updates_byte_count_and_fifo_order() {
        let mut cache = ArchiveCache::default();
        cache.insert("first", &Bytes::from_static(b"a"));
        cache.insert("second", &Bytes::from_static(b"bb"));
        cache.insert("first", &Bytes::from_static(b"aaa"));
        assert_eq!(cache.retained, 5);
        assert_eq!(&cache.get("first").unwrap()[..], b"aaa");
        for url in ["third", "fourth", "fifth"] {
            cache.insert(url, &Bytes::from_static(b"z"));
        }
        assert!(cache.get("second").is_none());
        assert_eq!(cache.retained, 6);
    }
}
