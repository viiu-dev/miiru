use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

use anyhow::{bail, Context, Result};
use librqbit::{
    storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage},
    ManagedTorrentShared, TorrentMetadata,
};
use parking_lot::Mutex;

static NEXT_SPILL_ID: AtomicU64 = AtomicU64::new(1);

/// Ephemeral piece storage factory for torrent streaming.
/// Keeps active playback pieces in a bounded RAM cache and only spills older pieces
/// to an unlinked/temporary cache file deleted as soon as the torrent stream closes.
#[derive(Clone)]
pub struct EphemeralStreamStorageFactory {
    max_ram_bytes: Arc<AtomicU64>,
    spill_dir: PathBuf,
}

impl EphemeralStreamStorageFactory {
    pub fn new(max_ram_mb: u64, spill_dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&spill_dir);
        Self {
            max_ram_bytes: Arc::new(AtomicU64::new(max_ram_mb.max(32) * 1024 * 1024)),
            spill_dir,
        }
    }

    pub fn set_max_ram_mb(&self, max_ram_mb: u64) {
        self.max_ram_bytes
            .store(max_ram_mb.max(32) * 1024 * 1024, Ordering::Relaxed);
    }
}

impl StorageFactory for EphemeralStreamStorageFactory {
    type Storage = EphemeralStreamStorage;

    fn create(
        &self,
        _shared: &ManagedTorrentShared,
        metadata: &TorrentMetadata,
    ) -> Result<Self::Storage> {
        let lengths = metadata.lengths();
        let file_offsets = metadata
            .file_infos
            .iter()
            .map(|fi| (fi.offset_in_torrent, fi.len))
            .collect();
        let spill_id = NEXT_SPILL_ID.fetch_add(1, Ordering::Relaxed);
        let spill_path = self
            .spill_dir
            .join(format!("miiru-spill-{}-{}.bin", std::process::id(), spill_id));

        Ok(EphemeralStreamStorage {
            inner: Arc::new(EphemeralStorageInner::new(
                lengths.default_piece_length() as u64,
                lengths.total_length(),
                file_offsets,
                self.max_ram_bytes.clone(),
                spill_path,
            )),
        })
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

struct CacheState {
    ram: HashMap<u32, Vec<u8>>,
    lru: VecDeque<u32>,
    ram_bytes_used: u64,
    spilled: HashSet<u32>,
    spill_file: Option<File>,
}

struct EphemeralStorageInner {
    default_piece_len: u64,
    total_len: u64,
    file_offsets: Vec<(u64, u64)>,
    max_ram_bytes: Arc<AtomicU64>,
    spill_path: PathBuf,
    state: Mutex<CacheState>,
}

impl EphemeralStorageInner {
    fn new(
        default_piece_len: u64,
        total_len: u64,
        file_offsets: Vec<(u64, u64)>,
        max_ram_bytes: Arc<AtomicU64>,
        spill_path: PathBuf,
    ) -> Self {
        Self {
            default_piece_len: default_piece_len.max(1),
            total_len,
            file_offsets,
            max_ram_bytes,
            spill_path,
            state: Mutex::new(CacheState {
                ram: HashMap::new(),
                lru: VecDeque::new(),
                ram_bytes_used: 0,
                spilled: HashSet::new(),
                spill_file: None,
            }),
        }
    }

    fn piece_size(&self, piece_idx: u32) -> usize {
        let start = piece_idx as u64 * self.default_piece_len;
        let rem = self.total_len.saturating_sub(start);
        rem.min(self.default_piece_len) as usize
    }

    fn abs_offset(&self, file_id: usize, offset: u64, len: usize) -> Result<u64> {
        let (file_base, file_len) = *self
            .file_offsets
            .get(file_id)
            .context("invalid file_id for ephemeral storage")?;
        if offset + len as u64 > file_len {
            bail!(
                "out-of-bounds access on file {file_id}: offset={offset} len={len} file_len={file_len}"
            );
        }
        Ok(file_base + offset)
    }

    fn touch_lru(lru: &mut VecDeque<u32>, piece_idx: u32) {
        if lru.back() == Some(&piece_idx) {
            return;
        }
        if let Some(pos) = lru.iter().position(|&p| p == piece_idx) {
            lru.remove(pos);
        }
        lru.push_back(piece_idx);
    }

    fn ensure_spill_file<'a>(
        spill_file: &'a mut Option<File>,
        spill_path: &Path,
    ) -> Result<&'a mut File> {
        if spill_file.is_none() {
            if let Some(parent) = spill_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let f = OpenOptions::new()
                .create(true)
                .truncate(true)
                .read(true)
                .write(true)
                .open(spill_path)
                .with_context(|| format!("opening spill cache {}", spill_path.display()))?;
            *spill_file = Some(f);
        }
        Ok(spill_file.as_mut().unwrap())
    }

    fn evict_if_needed(&self, st: &mut CacheState, protect_piece: u32) -> Result<()> {
        let budget = self.max_ram_bytes.load(Ordering::Relaxed);
        while st.ram_bytes_used > budget {
            let Some(victim) = st.lru.pop_front() else {
                break;
            };
            if victim == protect_piece && !st.lru.is_empty() {
                st.lru.push_back(victim);
                continue;
            }
            if let Some(bytes) = st.ram.remove(&victim) {
                st.ram_bytes_used = st.ram_bytes_used.saturating_sub(bytes.len() as u64);
                let spill_offset = victim as u64 * self.default_piece_len;
                let file = Self::ensure_spill_file(&mut st.spill_file, &self.spill_path)?;
                file.seek(SeekFrom::Start(spill_offset))?;
                file.write_all(&bytes)?;
                st.spilled.insert(victim);
            }
            if victim == protect_piece {
                break;
            }
        }
        Ok(())
    }

    fn write_at(&self, file_id: usize, offset: u64, buf: &[u8]) -> Result<()> {
        if buf.is_empty() {
            return Ok(());
        }
        let abs_start = self.abs_offset(file_id, offset, buf.len())?;
        let mut st = self.state.lock();
        let mut pos = 0usize;

        while pos < buf.len() {
            let cur_abs = abs_start + pos as u64;
            let piece_idx = (cur_abs / self.default_piece_len) as u32;
            let in_piece = (cur_abs % self.default_piece_len) as usize;
            let psize = self.piece_size(piece_idx);
            let chunk = (psize - in_piece).min(buf.len() - pos);

            // If this piece was previously spilled to temp cache, pull it back into RAM first
            if !st.ram.contains_key(&piece_idx) {
                let mut piece_buf = vec![0u8; psize];
                if st.spilled.contains(&piece_idx) {
                    let spill_offset = piece_idx as u64 * self.default_piece_len;
                    let file = Self::ensure_spill_file(&mut st.spill_file, &self.spill_path)?;
                    file.seek(SeekFrom::Start(spill_offset))?;
                    file.read_exact(&mut piece_buf)?;
                }
                st.ram_bytes_used += psize as u64;
                st.ram.insert(piece_idx, piece_buf);
            }

            if let Some(piece_buf) = st.ram.get_mut(&piece_idx) {
                piece_buf[in_piece..in_piece + chunk].copy_from_slice(&buf[pos..pos + chunk]);
            }
            Self::touch_lru(&mut st.lru, piece_idx);
            self.evict_if_needed(&mut st, piece_idx)?;

            pos += chunk;
        }
        Ok(())
    }

    fn read_at(&self, file_id: usize, offset: u64, buf: &mut [u8]) -> Result<()> {
        if buf.is_empty() {
            return Ok(());
        }
        let abs_start = self.abs_offset(file_id, offset, buf.len())?;
        let mut st = self.state.lock();
        let mut pos = 0usize;

        while pos < buf.len() {
            let cur_abs = abs_start + pos as u64;
            let piece_idx = (cur_abs / self.default_piece_len) as u32;
            let in_piece = (cur_abs % self.default_piece_len) as usize;
            let psize = self.piece_size(piece_idx);
            let chunk = (psize - in_piece).min(buf.len() - pos);

            if let Some(piece_buf) = st.ram.get(&piece_idx) {
                buf[pos..pos + chunk].copy_from_slice(&piece_buf[in_piece..in_piece + chunk]);
                Self::touch_lru(&mut st.lru, piece_idx);
            } else if st.spilled.contains(&piece_idx) {
                let spill_offset = piece_idx as u64 * self.default_piece_len + in_piece as u64;
                let file = st
                    .spill_file
                    .as_mut()
                    .context("spill file missing for spilled piece")?;
                file.seek(SeekFrom::Start(spill_offset))?;
                file.read_exact(&mut buf[pos..pos + chunk])?;
            } else {
                bail!("piece {piece_idx} not cached yet");
            }

            pos += chunk;
        }
        Ok(())
    }
}

impl Drop for EphemeralStorageInner {
    fn drop(&mut self) {
        if let Some(file) = self.state.get_mut().spill_file.take() {
            drop(file);
        }
        if self.spill_path.exists() {
            let _ = std::fs::remove_file(&self.spill_path);
        }
    }
}

#[derive(Clone)]
pub struct EphemeralStreamStorage {
    inner: Arc<EphemeralStorageInner>,
}

impl TorrentStorage for EphemeralStreamStorage {
    fn init(
        &mut self,
        _shared: &ManagedTorrentShared,
        _metadata: &TorrentMetadata,
    ) -> Result<()> {
        Ok(())
    }

    fn pread_exact(&self, file_id: usize, offset: u64, buf: &mut [u8]) -> Result<()> {
        self.inner.read_at(file_id, offset, buf)
    }

    fn pwrite_all(&self, file_id: usize, offset: u64, buf: &[u8]) -> Result<()> {
        self.inner.write_at(file_id, offset, buf)
    }

    fn remove_file(&self, _file_id: usize, _filename: &Path) -> Result<()> {
        Ok(())
    }

    fn remove_directory_if_empty(&self, _path: &Path) -> Result<()> {
        Ok(())
    }

    fn ensure_file_length(&self, _file_id: usize, _length: u64) -> Result<()> {
        Ok(())
    }

    fn take(&self) -> Result<Box<dyn TorrentStorage>> {
        Ok(Box::new(self.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_piece_hits_preserve_eviction_order() {
        let mut lru = VecDeque::from([3, 1, 4]);
        for piece in [4, 4, 3, 3, 2, 2] {
            EphemeralStorageInner::touch_lru(&mut lru, piece);
        }
        assert_eq!(lru, [1, 4, 3, 2]);
    }

    #[test]
    fn uncached_read_returns_error() {
        let tmp = std::env::temp_dir().join("miiru-test-uncached.bin");
        let inner = EphemeralStorageInner::new(
            1024,
            2048,
            vec![(0, 2048)],
            Arc::new(AtomicU64::new(1024 * 1024)),
            tmp,
        );
        let mut out = [0u8; 16];
        assert!(inner.read_at(0, 0, &mut out).is_err());
    }

    #[test]
    fn cross_piece_boundary_and_spill_eviction_roundtrip() {
        let spill = std::env::temp_dir().join(format!("miiru-test-spill-{}.bin", std::process::id()));
        let inner = Arc::new(EphemeralStorageInner::new(
            16, // 16-byte pieces
            64, // 4 pieces total across 2 files
            vec![(0, 24), (24, 40)],
            Arc::new(AtomicU64::new(32)), // budget fits only 2 pieces in RAM!
            spill.clone(),
        ));

        // Write across piece 0 -> piece 1 boundary inside file 0
        let payload0: Vec<u8> = (0u8..24).collect();
        inner.write_at(0, 0, &payload0).unwrap();

        // Write into file 1 spanning pieces 1, 2, 3 (forces piece 0 to spill!)
        let payload1: Vec<u8> = (100u8..140).collect();
        inner.write_at(1, 0, &payload1).unwrap();

        let mut read0 = vec![0u8; 24];
        inner.read_at(0, 0, &mut read0).unwrap();
        assert_eq!(read0, payload0);

        let mut read1 = vec![0u8; 40];
        inner.read_at(1, 0, &mut read1).unwrap();
        assert_eq!(read1, payload1);

        drop(inner);
        assert!(!spill.exists(), "spill file must be cleaned up on drop");
    }
}
