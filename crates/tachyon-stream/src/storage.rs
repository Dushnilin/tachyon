//! Bounded RAM ring-buffer cache, NAND flash guard, and sequential streaming piece scheduler.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use tokio::sync::Notify;

use crate::metainfo::TorrentMeta;
use crate::sha1::Sha1;

const BLOCKED_FLASH_FS: &[&str] = &["overlay", "squashfs", "jffs2", "ubifs", "yaffs", "yaffs2"];
const ALLOWED_EXTERNAL_FS: &[&str] = &[
    "tmpfs", "ramfs", "ext2", "ext3", "ext4", "exfat", "vfat", "msdos", "ntfs", "ntfs3", "fuseblk",
    "btrfs", "xfs", "f2fs", "apfs",
];

fn normalize_posix(p: &str) -> String {
    let trimmed = p.trim();
    if trimmed.is_empty() || trimmed == "/" {
        "/".to_string()
    } else {
        trimmed.trim_end_matches('/').to_string()
    }
}

/// Find the longest matching mount point and filesystem type from `/proc/mounts` format lines.
pub fn resolve_mount_fs<'a>(path: &Path, mounts_raw: &'a str) -> Option<(&'a str, String)> {
    let path_norm = normalize_posix(&path.to_string_lossy());
    let mut best_len = 0usize;
    let mut best: Option<(&'a str, String)> = None;
    for line in mounts_raw.lines() {
        let mut cols = line.split_whitespace();
        let _dev = cols.next();
        let Some(mp_raw) = cols.next() else {
            continue;
        };
        let Some(fs_type) = cols.next() else {
            continue;
        };
        let mp = normalize_posix(mp_raw);
        let matches = mp == "/" || path_norm == mp || path_norm.starts_with(&format!("{mp}/"));
        if matches && mp.len() >= best_len {
            best_len = mp.len();
            best = Some((fs_type, mp));
        }
    }
    best
}

/// Refuse disk caching onto router internal NAND (`overlay`, `squashfs`, `jffs2`, `ubifs`).
pub fn is_safe_disk_cache_path_with_mounts(
    dir: &Path,
    mounts_raw: &str,
    enforce_linux_mounts: bool,
) -> Result<PathBuf, String> {
    if let Ok(meta) = std::fs::symlink_metadata(dir) {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(format!(
                "disk cache path {} must be a real non-symlink directory",
                dir.display()
            ));
        }
    } else {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("failed to create disk cache dir {}: {e}", dir.display()))?;
    }
    let canonical = std::fs::canonicalize(dir)
        .map_err(|e| format!("failed to canonicalize {}: {e}", dir.display()))?;

    if enforce_linux_mounts {
        let Some((fs_type, mp)) = resolve_mount_fs(&canonical, mounts_raw) else {
            return Err(format!(
                "could not verify filesystem mount for {}",
                canonical.display()
            ));
        };
        let fs_lower = fs_type.to_ascii_lowercase();
        if BLOCKED_FLASH_FS.contains(&fs_lower.as_str()) {
            return Err(format!(
                "refusing NAND/internal flash filesystem '{fs_lower}' at mount {mp}"
            ));
        }
        if !ALLOWED_EXTERNAL_FS.contains(&fs_lower.as_str()) {
            return Err(format!(
                "refusing unverified filesystem '{fs_lower}' at mount {mp}"
            ));
        }
    }

    Ok(canonical)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct CachePieceState {
    pub id: usize,
    pub length: usize,
    pub completed: bool,
    pub priority: i32,
}

#[derive(Debug, Clone)]
struct CachedPiece {
    data: Vec<u8>,
    last_touch_seq: usize,
}

#[derive(Debug)]
struct StorageInner {
    pieces: HashMap<usize, CachedPiece>,
    in_flight: HashSet<usize>,
    active_readers: HashMap<usize, usize>, // reader_id -> current piece_idx
    pinned_pieces: HashSet<usize>,         // file head/tail pieces
    satisfied_pins: HashSet<usize>,        // pinned pieces already fetched at least once
    cached_bytes: usize,
    max_cache_bytes: usize,
    touch_seq: usize,
    next_reader_id: usize,
    readahead_pieces: usize,
    verified_total_pieces: usize,
    disk_dir: Option<PathBuf>,
}

pub struct ReaderLease {
    storage: Arc<PieceStorage>,
    reader_id: usize,
}

impl ReaderLease {
    pub fn set_position(&self, piece_idx: usize) {
        self.storage.update_reader(self.reader_id, piece_idx);
    }
}

impl Drop for ReaderLease {
    fn drop(&mut self) {
        self.storage.remove_reader(self.reader_id);
    }
}

pub struct PieceStorage {
    pub meta: Arc<TorrentMeta>,
    inner: StdMutex<StorageInner>,
    piece_ready: Notify,
    pub work_ready: Notify,
    closed: AtomicBool,
    bytes_downloaded: AtomicUsize,
}

impl PieceStorage {
    pub fn new(
        meta: Arc<TorrentMeta>,
        max_cache_bytes: usize,
        readahead_pieces: usize,
        disk_dir: Option<PathBuf>,
    ) -> Arc<Self> {
        let verified_disk_dir = disk_dir.and_then(|p| {
            #[cfg(all(target_os = "linux", not(test)))]
            let (mounts, enforce) = (
                std::fs::read_to_string("/proc/mounts").unwrap_or_default(),
                true,
            );
            #[cfg(not(all(target_os = "linux", not(test))))]
            let (mounts, enforce) = (String::new(), false);
            is_safe_disk_cache_path_with_mounts(&p, &mounts, enforce).ok()
        });

        let mut pinned = HashSet::new();
        if let Some(primary) = meta.select_file(None) {
            let (first, last) = meta.file_piece_range(primary);
            for idx in first..=(first + 1).min(last) {
                pinned.insert(idx);
            }
            for idx in last.saturating_sub(1)..=last {
                pinned.insert(idx);
            }
        }

        Arc::new(Self {
            meta,
            inner: StdMutex::new(StorageInner {
                pieces: HashMap::new(),
                in_flight: HashSet::new(),
                active_readers: HashMap::new(),
                pinned_pieces: pinned,
                satisfied_pins: HashSet::new(),
                cached_bytes: 0,
                max_cache_bytes: max_cache_bytes.max(64 * 1024),
                touch_seq: 0,
                next_reader_id: 1,
                readahead_pieces: readahead_pieces.max(2),
                verified_total_pieces: 0,
                disk_dir: verified_disk_dir,
            }),
            piece_ready: Notify::new(),
            work_ready: Notify::new(),
            closed: AtomicBool::new(false),
            bytes_downloaded: AtomicUsize::new(0),
        })
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.piece_ready.notify_waiters();
        self.work_ready.notify_waiters();
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    pub fn set_limits(&self, max_cache_bytes: usize, readahead_pieces: usize) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.max_cache_bytes = max_cache_bytes.max(64 * 1024);
        g.readahead_pieces = readahead_pieces.max(2);
        Self::evict_to_fit_locked(&mut g, 0);
        drop(g);
        self.work_ready.notify_waiters();
    }

    pub fn pin_file_head_and_tail(&self, file_id: Option<usize>) {
        if let Some(f) = self.meta.select_file(file_id) {
            let (first, last) = self.meta.file_piece_range(f);
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.pinned_pieces.clear();
            g.satisfied_pins.clear();
            for idx in first..=(first + 1).min(last) {
                g.pinned_pieces.insert(idx);
            }
            for idx in last.saturating_sub(1)..=last {
                g.pinned_pieces.insert(idx);
            }
            drop(g);
            self.work_ready.notify_waiters();
        }
    }

    pub fn register_reader(self: &Arc<Self>, initial_piece: usize) -> ReaderLease {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let id = g.next_reader_id;
        g.next_reader_id = g.next_reader_id.wrapping_add(1).max(1);
        g.active_readers.insert(id, initial_piece);
        drop(g);
        self.piece_ready.notify_waiters();
        self.work_ready.notify_waiters();
        ReaderLease {
            storage: Arc::clone(self),
            reader_id: id,
        }
    }

    fn update_reader(&self, reader_id: usize, piece_idx: usize) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let prev = g.active_readers.insert(reader_id, piece_idx);
        drop(g);
        if prev != Some(piece_idx) {
            self.work_ready.notify_waiters();
        }
    }

    fn remove_reader(&self, reader_id: usize) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.active_readers.remove(&reader_id);
    }

    pub fn downloaded_bytes(&self) -> usize {
        self.bytes_downloaded.load(Ordering::Relaxed)
    }

    pub fn cached_bytes(&self) -> usize {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.cached_bytes
    }

    #[cfg(test)]
    pub fn has_piece(&self, piece_idx: usize) -> bool {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.pieces.contains_key(&piece_idx) {
            return true;
        }
        if let Some(ref dir) = g.disk_dir {
            return dir.join(format!("p_{piece_idx}.bin")).is_file();
        }
        false
    }

    /// Verify SHA-1 hash of a completed piece and store it inside the bounded cache.
    pub fn store_verified_piece(
        &self,
        piece_idx: usize,
        data: Vec<u8>,
    ) -> Result<(), &'static str> {
        let Some(&expected_hash) = self.meta.piece_hashes.get(piece_idx) else {
            return Err("invalid piece index");
        };
        let expected_len = self.meta.piece_size(piece_idx);
        if data.len() != expected_len {
            return Err("unexpected piece length");
        }
        if Sha1::digest(&data) != expected_hash {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.in_flight.remove(&piece_idx);
            return Err("piece sha1 mismatch");
        }

        let len = data.len();
        self.bytes_downloaded.fetch_add(len, Ordering::Relaxed);

        let disk_target = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.in_flight.remove(&piece_idx);
            if g.pinned_pieces.contains(&piece_idx) {
                g.satisfied_pins.insert(piece_idx);
            }
            g.verified_total_pieces = g.verified_total_pieces.saturating_add(1);
            g.disk_dir
                .as_ref()
                .map(|dir| (dir.join(format!("p_{piece_idx}.bin")), data.clone()))
        };

        if let Some((path, raw)) = disk_target
            && let Err(_e) = std::fs::write(&path, &raw)
        {
            // Fall back cleanly to RAM cache if external storage fails
        }

        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = g.pieces.remove(&piece_idx) {
                g.cached_bytes = g.cached_bytes.saturating_sub(existing.data.len());
            }
            Self::evict_to_fit_locked(&mut g, len);
            // Only insert into RAM cache if it fits without exceeding max_cache_bytes
            if g.cached_bytes + len <= g.max_cache_bytes || g.pieces.is_empty() {
                g.touch_seq = g.touch_seq.wrapping_add(1);
                let seq = g.touch_seq;
                g.cached_bytes += len;
                g.pieces.insert(
                    piece_idx,
                    CachedPiece {
                        data,
                        last_touch_seq: seq,
                    },
                );
            }
        }

        self.piece_ready.notify_waiters();
        Ok(())
    }

    pub fn release_in_flight(&self, piece_idx: usize) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let removed = g.in_flight.remove(&piece_idx);
        drop(g);
        if removed {
            self.work_ready.notify_waiters();
        }
    }

    pub fn has_pending_reader_work(&self, peer_has: &[bool]) -> bool {
        let total = self.meta.piece_hashes.len();
        if total == 0 {
            return false;
        }
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.active_readers.is_empty() {
            return false;
        }
        let window = g
            .readahead_pieces
            .min((g.max_cache_bytes / self.meta.piece_length.max(1)).max(1));
        g.active_readers.values().any(|&rp| {
            let end = rp.saturating_add(window).min(total.saturating_sub(1));
            (rp..=end).any(|idx| {
                peer_has.get(idx).copied().unwrap_or(false)
                    && !g.pieces.contains_key(&idx)
                    && !g.in_flight.contains(&idx)
            })
        })
    }

    fn evict_to_fit_locked(g: &mut StorageInner, incoming_len: usize) {
        if g.cached_bytes + incoming_len <= g.max_cache_bytes {
            return;
        }
        let min_reader = g.active_readers.values().copied().min();
        let reader_positions: Vec<usize> = g.active_readers.values().copied().collect();
        let piece_len = (g.max_cache_bytes / g.pieces.len().max(1)).max(64 * 1024);
        let approx_cap = (g.max_cache_bytes / piece_len).max(1);
        let eff_window = g.readahead_pieces.min(
            approx_cap
                .saturating_sub(reader_positions.len().max(1))
                .max(1),
        );

        while g.cached_bytes + incoming_len > g.max_cache_bytes && !g.pieces.is_empty() {
            // Protect active reader pieces first, then immediate readahead window, then pinned pieces;
            // evict chunks behind readers or farthest ahead first.
            let candidate = g
                .pieces
                .iter()
                .filter(|&(&idx, _)| !reader_positions.contains(&idx))
                .max_by_key(|&(&idx, cp)| {
                    let in_readahead = reader_positions
                        .iter()
                        .any(|&rp| idx > rp && idx <= rp.saturating_add(eff_window));
                    let is_pinned = g.pinned_pieces.contains(&idx);
                    let behind_reader = min_reader.is_some_and(|mr| idx < mr);
                    let dist = reader_positions
                        .iter()
                        .map(|&rp| idx.abs_diff(rp))
                        .min()
                        .unwrap_or(1_000_000);
                    let age = g.touch_seq.saturating_sub(cp.last_touch_seq);
                    (!in_readahead, !is_pinned, behind_reader, dist, age)
                })
                .map(|(&idx, _)| idx)
                .or_else(|| {
                    g.pieces
                        .iter()
                        .min_by_key(|(_, cp)| cp.last_touch_seq)
                        .map(|(&idx, _)| idx)
                });

            let Some(evict_idx) = candidate else {
                break;
            };
            if let Some(removed) = g.pieces.remove(&evict_idx) {
                g.cached_bytes = g.cached_bytes.saturating_sub(removed.data.len());
            } else {
                break;
            }
        }
    }

    /// Pick the highest-priority missing piece that the peer has in its bitfield.
    pub fn pick_next_piece(&self, peer_has: &[bool]) -> Option<usize> {
        let total = self.meta.piece_hashes.len();
        if total == 0 {
            return None;
        }
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());

        let is_eligible = |idx: usize, g: &StorageInner| -> bool {
            idx < total
                && peer_has.get(idx).copied().unwrap_or(false)
                && !g.pieces.contains_key(&idx)
                && !g.in_flight.contains(&idx)
        };

        // 1. Exact pieces currently waited on by active HTTP Range readers
        let mut reader_pieces: Vec<usize> = g.active_readers.values().copied().collect();
        reader_pieces.sort_unstable();
        for &rp in &reader_pieces {
            if is_eligible(rp, &g) {
                g.in_flight.insert(rp);
                return Some(rp);
            }
        }

        // 2. Pinned head and tail pieces (MKV cues / MP4 moov atom), fetched at most once
        // in the background so small RAM caches never enter a pin-evict-redownload loop.
        let piece_len = self.meta.piece_length.max(1);
        let cache_piece_cap = (g.max_cache_bytes / piece_len).max(1);
        let max_bg_pins = if cache_piece_cap <= 3 {
            2
        } else {
            g.pinned_pieces.len()
        };
        if g.satisfied_pins.len() < max_bg_pins {
            let mut pinned: Vec<usize> = g
                .pinned_pieces
                .iter()
                .copied()
                .filter(|idx| !g.satisfied_pins.contains(idx))
                .collect();
            pinned.sort_unstable();
            for &pp in &pinned {
                if is_eligible(pp, &g) {
                    g.in_flight.insert(pp);
                    return Some(pp);
                }
            }
        }

        // 3. Readahead window ahead of active readers (bounded to cache capacity so we don't thrash)
        let max_window = cache_piece_cap.saturating_sub(1).max(1);
        let window = g.readahead_pieces.min(max_window);
        for &rp in &reader_pieces {
            let end = rp.saturating_add(window).min(total.saturating_sub(1));
            for idx in rp..=end {
                if is_eligible(idx, &g) {
                    g.in_flight.insert(idx);
                    return Some(idx);
                }
            }
        }

        // 4. Fallback sequential preload from start if cache still has room (<75% full)
        if reader_pieces.is_empty() && g.cached_bytes < (g.max_cache_bytes * 3 / 4) {
            for idx in 0..total.min(window.max(4)) {
                if is_eligible(idx, &g) {
                    g.in_flight.insert(idx);
                    return Some(idx);
                }
            }
        }

        None
    }

    pub fn try_get_piece_slice(
        &self,
        piece_idx: usize,
        offset: usize,
        len: usize,
    ) -> Option<Vec<u8>> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cp) = g.pieces.get(&piece_idx) {
            let data_slice = cp.data.get(offset..offset.saturating_add(len))?.to_vec();
            let seq = g.touch_seq.wrapping_add(1);
            g.touch_seq = seq;
            if let Some(cp_mut) = g.pieces.get_mut(&piece_idx) {
                cp_mut.last_touch_seq = seq;
            }
            return Some(data_slice);
        }
        if let Some(ref dir) = g.disk_dir {
            let p = dir.join(format!("p_{piece_idx}.bin"));
            if let Ok(raw) = std::fs::read(p)
                && let Some(slice) = raw.get(offset..offset.saturating_add(len))
            {
                return Some(slice.to_vec());
            }
        }
        None
    }

    /// Wait for a piece to arrive (updating active reader cursor so scheduler prioritizes it).
    pub async fn read_piece_slice_blocking(
        self: &Arc<Self>,
        lease: &ReaderLease,
        piece_idx: usize,
        offset: usize,
        len: usize,
        timeout: std::time::Duration,
    ) -> anyhow::Result<Vec<u8>> {
        lease.set_position(piece_idx);
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let wait_fut = self.piece_ready.notified();
            tokio::pin!(wait_fut);
            wait_fut.as_mut().enable();
            if let Some(bytes) = self.try_get_piece_slice(piece_idx, offset, len) {
                return Ok(bytes);
            }
            if self.is_closed() {
                anyhow::bail!("torrent stream closed");
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                anyhow::bail!("timed out waiting for piece {piece_idx}");
            }
            let _ = tokio::time::timeout(deadline - now, wait_fut).await;
        }
    }

    pub fn cache_pieces_snapshot(&self) -> (usize, usize, usize, Vec<CachePieceState>) {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = Vec::new();
        let total = self.meta.piece_hashes.len();
        let mut keys: Vec<usize> = g.pieces.keys().copied().collect();
        keys.sort_unstable();
        for idx in keys {
            if let Some(cp) = g.pieces.get(&idx) {
                list.push(CachePieceState {
                    id: idx,
                    length: cp.data.len(),
                    completed: true,
                    priority: if g.pinned_pieces.contains(&idx) {
                        10
                    } else {
                        1
                    },
                });
            }
        }
        (g.cached_bytes, g.max_cache_bytes, total, list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bencode::{self, BValue};
    use std::collections::BTreeMap;

    fn make_test_meta(num_pieces: usize, piece_len: usize) -> (Arc<TorrentMeta>, Vec<Vec<u8>>) {
        let mut pieces_bytes = Vec::new();
        let mut raw_pieces = Vec::new();
        for i in 0..num_pieces {
            let chunk = vec![(i as u8).wrapping_add(1); piece_len];
            pieces_bytes.extend_from_slice(&Sha1::digest(&chunk));
            raw_pieces.push(chunk);
        }
        let total_size = (num_pieces * piece_len) as u64;
        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), BValue::Int(total_size as i64));
        info.insert(b"name".to_vec(), BValue::Bytes(b"video.mkv".to_vec()));
        info.insert(b"piece length".to_vec(), BValue::Int(piece_len as i64));
        info.insert(b"pieces".to_vec(), BValue::Bytes(pieces_bytes));
        let mut root = BTreeMap::new();
        root.insert(b"info".to_vec(), BValue::Dict(info));
        let raw = bencode::encode(&BValue::Dict(root));
        (
            Arc::new(crate::metainfo::parse_torrent_bytes(&raw).unwrap()),
            raw_pieces,
        )
    }

    #[test]
    fn nand_guard_rejects_flash_and_accepts_tmpfs_and_ext4() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_stream_nand_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let canonical = std::fs::canonicalize(&dir).unwrap();

        let flash_mounts = format!(
            "overlayfs:/overlay {} overlay rw 0 0\n",
            canonical.display()
        );
        let err = is_safe_disk_cache_path_with_mounts(&dir, &flash_mounts, true).unwrap_err();
        assert!(err.contains("overlay"), "got {err}");

        let usb_mounts = format!(
            "overlayfs:/overlay / overlay rw 0 0\n/dev/sda1 {} ext4 rw 0 0\n",
            canonical.display()
        );
        let ok = is_safe_disk_cache_path_with_mounts(&dir, &usb_mounts, true).unwrap();
        assert_eq!(ok, canonical);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scheduler_prioritizes_reader_seek_then_head_tail_and_bounds_ram() {
        let (meta, raw_pieces) = make_test_meta(10, 64 * 1024);
        // Limit cache to 3 pieces (192 KiB)
        let storage = PieceStorage::new(meta, 3 * 64 * 1024, 3, None);
        let all_have = vec![true; 10];

        // Reader seeks to piece 5
        let _lease = storage.register_reader(5);
        assert_eq!(storage.pick_next_piece(&all_have), Some(5));
        storage
            .store_verified_piece(5, raw_pieces[5].clone())
            .unwrap();

        // Next should be pinned head (0, 1) and tail (8, 9)
        assert_eq!(storage.pick_next_piece(&all_have), Some(0));
        storage
            .store_verified_piece(0, raw_pieces[0].clone())
            .unwrap();
        assert_eq!(storage.pick_next_piece(&all_have), Some(1));
        storage
            .store_verified_piece(1, raw_pieces[1].clone())
            .unwrap();

        // Store more pieces -> RAM bound (<= 192 KiB) must hold and piece 5 must not be evicted!
        storage
            .store_verified_piece(8, raw_pieces[8].clone())
            .unwrap();
        assert!(storage.cached_bytes() <= 3 * 64 * 1024);
        assert!(
            storage.has_piece(5),
            "active reader piece 5 must stay cached"
        );

        // Corrupt piece fails SHA-1 verification
        let bad = vec![0xff; 64 * 1024];
        assert!(storage.store_verified_piece(2, bad).is_err());
        assert!(!storage.has_piece(2));
    }

    #[test]
    fn small_cache_with_large_pieces_advances_readahead_without_pin_thrashing() {
        // 10 pieces of 64 KiB, RAM cache fits only 3 pieces (like 32 MiB cache with 8-10 MiB pieces),
        // while head+tail pins 4 pieces {0, 1, 8, 9}.
        let (meta, raw_pieces) = make_test_meta(10, 64 * 1024);
        let storage = PieceStorage::new(meta, 3 * 64 * 1024, 2, None);
        let all_have = vec![true; 10];

        let _lease = storage.register_reader(3);
        let mut picked_seq = Vec::new();
        for _ in 0..7 {
            if let Some(idx) = storage.pick_next_piece(&all_have) {
                picked_seq.push(idx);
                storage
                    .store_verified_piece(idx, raw_pieces[idx].clone())
                    .unwrap();
            }
        }
        assert!(
            picked_seq.contains(&4),
            "scheduler must reach readahead piece 4 instead of thrashing pinned pieces endlessly, picked: {picked_seq:?}"
        );
        assert!(
            storage.has_piece(3),
            "active reader piece 3 must remain cached"
        );
        assert!(storage.has_piece(4), "readahead piece 4 must remain cached");
    }
}
