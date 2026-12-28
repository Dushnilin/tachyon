//! Bounded global RAM ring-buffer cache, NAND flash guard, and cooperative block-level piece scheduler.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::sync::{Notify, Semaphore};

use crate::metainfo::TorrentMeta;
use crate::sha1::Sha1;

pub const STREAM_BLOCK_SIZE: usize = 16 * 1024;
const ASYNC_SHA1_THRESHOLD: usize = 512 * 1024;
const MAX_BAD_HASH_EVENTS: usize = 64;
const MAX_DIRTY_DISABLED_PIECES: usize = 4096;
const BLOCK_STALE_URGENT: Duration = Duration::from_secs(1);
const BLOCK_STALE_NORMAL: Duration = Duration::from_secs(2);
const ENDGAME_RACE_DELAY: Duration = Duration::from_millis(250);
const ENDGAME_RACE_DELAY_READAHEAD: Duration = Duration::from_millis(1200);
const ENDGAME_REMAINING_THRESHOLD: usize = 8;
const ENDGAME_READAHEAD_REMAINING_THRESHOLD: usize = 4;
const MAX_PENDING_CANCELS_PER_PEER: usize = 64;
const MAX_PENDING_CANCEL_PEERS: usize = 128;
const MEMINFO_CACHE_TTL: Duration = Duration::from_secs(1);
pub const READER_IDLE_PARK_AFTER: Duration = Duration::from_secs(15);

pub type BadPieceCallback = Arc<dyn Fn(usize, &[usize]) + Send + Sync>;

fn sha1_semaphore() -> Arc<Semaphore> {
    static SHA1_SEM: OnceLock<Arc<Semaphore>> = OnceLock::new();
    Arc::clone(SHA1_SEM.get_or_init(|| Arc::new(Semaphore::new(2))))
}

const BLOCKED_FLASH_FS: &[&str] = &["overlay", "squashfs", "jffs2", "ubifs", "yaffs", "yaffs2"];
const ALLOWED_EXTERNAL_FS: &[&str] = &[
    "tmpfs", "ramfs", "ext2", "ext3", "ext4", "exfat", "vfat", "msdos", "ntfs", "ntfs3", "fuseblk",
    "btrfs", "xfs", "f2fs", "apfs",
];

fn unix_secs_now() -> usize {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as usize)
        .unwrap_or(0)
}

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

/// Parse `MemTotal` and `MemAvailable` (in KiB) from `/proc/meminfo` text.
pub fn parse_linux_meminfo(raw: &str) -> Option<(usize, usize)> {
    let mut total_kb: Option<usize> = None;
    let mut avail_kb: Option<usize> = None;
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<usize>().ok());
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<usize>().ok());
        }
        if total_kb.is_some() && avail_kb.is_some() {
            break;
        }
    }
    Some((total_kb?, avail_kb?))
}

/// Compute effective global RAM cache ceiling respecting both user config and OS headroom.
pub fn effective_global_budget_bytes(
    configured_bytes: usize,
    mem_total_kb: Option<usize>,
    mem_avail_kb: Option<usize>,
    current_stream_bytes: usize,
) -> usize {
    let configured = configured_bytes.max(64 * 1024);
    let (Some(total_kb), Some(avail_kb)) = (mem_total_kb, mem_avail_kb) else {
        return configured;
    };
    let total_bytes = total_kb.saturating_mul(1024);
    let avail_bytes = avail_kb.saturating_mul(1024);
    let floor_bytes = configured.min(4 * 1024 * 1024);
    if avail_bytes < 16 * 1024 * 1024 {
        return floor_bytes;
    }
    let os_reserve = (total_bytes / 4).clamp(32 * 1024 * 1024, 96 * 1024 * 1024);
    let headroom = avail_bytes
        .saturating_add(current_stream_bytes)
        .saturating_sub(os_reserve);
    configured.min(headroom.max(floor_bytes))
}

/// Process-wide coordinator enforcing a single global RAM cache budget across all torrents.
pub struct GlobalCacheRegistry {
    configured_budget: AtomicUsize,
    next_storage_id: AtomicUsize,
    entries: StdMutex<Vec<Weak<PieceStorage>>>,
    meminfo_cache: StdMutex<(Instant, Option<(usize, usize)>)>,
}

impl GlobalCacheRegistry {
    pub fn new(configured_budget_bytes: usize) -> Arc<Self> {
        Arc::new(Self {
            configured_budget: AtomicUsize::new(configured_budget_bytes.max(64 * 1024)),
            next_storage_id: AtomicUsize::new(1),
            entries: StdMutex::new(Vec::new()),
            meminfo_cache: StdMutex::new((Instant::now() - Duration::from_secs(60), None)),
        })
    }

    pub fn set_configured_budget(&self, configured_budget_bytes: usize) {
        self.configured_budget
            .store(configured_budget_bytes.max(64 * 1024), Ordering::Release);
    }

    pub fn configured_budget_bytes(&self) -> usize {
        self.configured_budget.load(Ordering::Acquire)
    }

    fn alloc_storage_id(&self) -> usize {
        let id = self.next_storage_id.fetch_add(1, Ordering::Relaxed);
        if id == 0 { 1 } else { id }
    }

    fn register(&self, storage: &Arc<PieceStorage>) {
        let mut g = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|w| w.strong_count() > 0);
        g.push(Arc::downgrade(storage));
    }

    fn live_storages(&self) -> Vec<Arc<PieceStorage>> {
        let mut g = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let mut live = Vec::with_capacity(g.len());
        g.retain(|w| {
            if let Some(arc) = w.upgrade() {
                live.push(arc);
                true
            } else {
                false
            }
        });
        live
    }

    fn sample_meminfo(&self) -> Option<(usize, usize)> {
        #[cfg(all(target_os = "linux", not(test)))]
        {
            let mut g = self.meminfo_cache.lock().unwrap_or_else(|e| e.into_inner());
            if g.0.elapsed() < MEMINFO_CACHE_TTL {
                return g.1;
            }
            let parsed = std::fs::read_to_string("/proc/meminfo")
                .ok()
                .and_then(|raw| parse_linux_meminfo(&raw));
            *g = (Instant::now(), parsed);
            parsed
        }
        #[cfg(not(all(target_os = "linux", not(test))))]
        {
            let _ = (&self.meminfo_cache, MEMINFO_CACHE_TTL);
            None
        }
    }

    pub fn mem_available_bytes(&self) -> Option<usize> {
        self.sample_meminfo()
            .map(|(_, avail_kb)| avail_kb.saturating_mul(1024))
    }

    pub fn total_ram_usage_bytes(&self) -> usize {
        self.live_storages()
            .into_iter()
            .map(|st| st.ram_usage_bytes())
            .sum()
    }

    pub fn effective_budget_bytes(&self) -> usize {
        let current = self.total_ram_usage_bytes();
        let mem = self.sample_meminfo();
        effective_global_budget_bytes(
            self.configured_budget_bytes(),
            mem.map(|m| m.0),
            mem.map(|m| m.1),
            current,
        )
    }

    /// Enforce global RAM budget across all torrents without nesting per-storage locks.
    /// Returns the effective local RAM ceiling available for `requester_id`.
    pub fn ensure_headroom(&self, requester_id: usize, incoming_bytes: usize) -> usize {
        let live = self.live_storages();
        let total_used: usize = live.iter().map(|st| st.ram_usage_bytes()).sum();
        let mem = self.sample_meminfo();
        let budget = effective_global_budget_bytes(
            self.configured_budget_bytes(),
            mem.map(|m| m.0),
            mem.map(|m| m.1),
            total_used,
        );

        let mut remaining_total = total_used;
        if remaining_total.saturating_add(incoming_bytes) <= budget {
            return budget;
        }

        // Pass 1: Evict inactive torrents (0 active readers) first, oldest activity first.
        let mut inactive: Vec<Arc<PieceStorage>> = live
            .iter()
            .filter(|st| st.storage_id != requester_id && st.active_reader_count() == 0)
            .cloned()
            .collect();
        inactive.sort_by_key(|st| st.last_touch_unix());
        for st in inactive {
            if remaining_total.saturating_add(incoming_bytes) <= budget {
                break;
            }
            let freed = st.evict_to_target(0);
            remaining_total = remaining_total.saturating_sub(freed);
        }

        if remaining_total.saturating_add(incoming_bytes) <= budget {
            return budget;
        }

        // Pass 2: Proportionally trim other active torrents to their fair share of the budget.
        let other_active: Vec<Arc<PieceStorage>> = live
            .iter()
            .filter(|st| st.storage_id != requester_id && st.ram_usage_bytes() > 0)
            .cloned()
            .collect();
        if !other_active.is_empty() {
            let active_count = other_active.len() + usize::from(requester_id != 0);
            let fair_share = (budget / active_count.max(1)).max(64 * 1024);
            for st in &other_active {
                if remaining_total.saturating_add(incoming_bytes) <= budget {
                    break;
                }
                let cur = st.ram_usage_bytes();
                if cur > fair_share {
                    let freed = st.evict_to_target(fair_share);
                    remaining_total = remaining_total.saturating_sub(freed);
                }
            }
        }

        // Pass 3: Trim requester (or all remaining storages when requester_id == 0) to fit strictly.
        let others_now: usize = live
            .iter()
            .filter(|st| st.storage_id != requester_id)
            .map(|st| st.ram_usage_bytes())
            .sum();
        let local_ceiling = budget.saturating_sub(others_now).max(64 * 1024);

        if requester_id == 0 && others_now > budget {
            let per_share = (budget / live.len().max(1)).max(64 * 1024);
            for st in &live {
                st.evict_to_target(per_share);
            }
        } else if let Some(req) = live.iter().find(|st| st.storage_id == requester_id) {
            let target = local_ceiling.saturating_sub(incoming_bytes);
            req.evict_to_target(target);
        }

        local_ceiling
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct CachePieceState {
    pub id: usize,
    pub length: usize,
    pub completed: bool,
    pub priority: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockRequest {
    pub piece_idx: usize,
    pub begin: usize,
    pub len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockSubmitOutcome {
    Accepted,
    DuplicateOrStale,
    PieceCompleted,
    PieceHashMismatch,
    Invalid,
}

#[derive(Debug, Clone)]
struct CachedPiece {
    data: Arc<Vec<u8>>,
    last_touch_seq: usize,
}

#[derive(Debug)]
struct PoolInner {
    free: Vec<Vec<u8>>,
    max_pooled: usize,
}

/// Bounded pool of reusable `piece_len`-sized buffers to reduce allocator churn.
#[derive(Debug)]
pub struct PieceBufferPool {
    piece_len: usize,
    inner: StdMutex<PoolInner>,
}

impl PieceBufferPool {
    pub fn new(piece_len: usize, max_pooled: usize) -> Self {
        Self {
            piece_len,
            inner: StdMutex::new(PoolInner {
                free: Vec::with_capacity(max_pooled.min(8)),
                max_pooled,
            }),
        }
    }

    pub fn compute_max_pooled(effective_budget: usize, piece_len: usize) -> usize {
        if effective_budget == 0 {
            return 0;
        }
        ((effective_budget / 4).min(16 * 1024 * 1024) / piece_len.max(1)).clamp(1, 8)
    }

    pub fn acquire(&self) -> Vec<u8> {
        let popped = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.free.pop()
        };
        if let Some(mut buf) = popped {
            if buf.len() != self.piece_len {
                buf.resize(self.piece_len, 0);
            }
            buf
        } else {
            vec![0u8; self.piece_len]
        }
    }

    pub fn release(&self, buf: Vec<u8>) {
        if self.piece_len == 0 || buf.len() != self.piece_len || buf.capacity() != self.piece_len {
            return;
        }
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.free.len() < g.max_pooled {
            g.free.push(buf);
        }
    }

    pub fn set_max_pooled(&self, max_pooled: usize) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.max_pooled = max_pooled;
        if g.free.len() > max_pooled {
            g.free.truncate(max_pooled);
            if max_pooled == 0 {
                g.free.shrink_to_fit();
            }
        }
    }

    pub fn clear(&self) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.free.clear();
        g.free.shrink_to_fit();
    }

    pub fn free_len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .free
            .len()
    }

    pub fn pooled_bytes(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .free
            .iter()
            .map(Vec::len)
            .sum()
    }
}

#[derive(Debug)]
struct SharedPieceState {
    buf: Vec<u8>,
    received: Vec<bool>,
    assigned_peer: Vec<Option<(usize, Instant)>>,
    endgame_raced: Vec<Option<(usize, Instant)>>,
    contributors: HashSet<usize>,
    num_blocks: usize,
    completed_blocks: usize,
    last_progress: Instant,
}

impl SharedPieceState {
    fn new_with_pool(total_len: usize, pool: &PieceBufferPool) -> Self {
        let num_blocks = total_len.div_ceil(STREAM_BLOCK_SIZE).max(1);
        let buf = if total_len == pool.piece_len {
            pool.acquire()
        } else {
            vec![0u8; total_len]
        };
        Self {
            buf,
            received: vec![false; num_blocks],
            assigned_peer: vec![None; num_blocks],
            endgame_raced: vec![None; num_blocks],
            contributors: HashSet::new(),
            num_blocks,
            completed_blocks: 0,
            last_progress: Instant::now(),
        }
    }

    fn remaining_blocks(&self) -> usize {
        self.num_blocks.saturating_sub(self.completed_blocks)
    }

    fn is_assigned_to(&self, b_idx: usize, peer_token: usize) -> bool {
        self.assigned_peer[b_idx].is_some_and(|(p, _)| p == peer_token)
            || self.endgame_raced[b_idx].is_some_and(|(p, _)| p == peer_token)
    }

    fn has_contiguous_range(&self, offset: usize, len: usize) -> bool {
        let Some(end) = offset.checked_add(len) else {
            return false;
        };
        if end > self.buf.len() {
            return false;
        }
        if len == 0 {
            return true;
        }
        let first_b = offset / STREAM_BLOCK_SIZE;
        let last_b = (end - 1) / STREAM_BLOCK_SIZE;
        if last_b >= self.num_blocks {
            return false;
        }
        self.received[first_b..=last_b].iter().all(|&r| r)
    }
}

#[derive(Debug)]
struct CheckingPieceEntry {
    token: usize,
    data: Arc<Vec<u8>>,
    allow_dirty: bool,
}

struct CheckingPieceGuard {
    storage: Arc<PieceStorage>,
    piece_idx: usize,
    token: usize,
    disarmed: bool,
}

impl CheckingPieceGuard {
    fn new(storage: Arc<PieceStorage>, piece_idx: usize, token: usize) -> Self {
        Self {
            storage,
            piece_idx,
            token,
            disarmed: false,
        }
    }

    fn disarm(&mut self) {
        self.disarmed = true;
    }
}

impl Drop for CheckingPieceGuard {
    fn drop(&mut self) {
        if self.disarmed {
            return;
        }
        let removed = {
            let mut g = self.storage.inner.lock().unwrap_or_else(|e| e.into_inner());
            if g.checking_pieces
                .get(&self.piece_idx)
                .is_some_and(|e| e.token == self.token)
            {
                g.checking_pieces.remove(&self.piece_idx).inspect(|e| {
                    g.checking_bytes = g.checking_bytes.saturating_sub(e.data.len());
                })
            } else {
                None
            }
        };
        if removed.is_some() {
            drop(removed);
            self.storage.piece_ready.notify_waiters();
            self.storage.work_ready.notify_waiters();
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ReaderEntry {
    piece_idx: usize,
    last_read_at: Instant,
    parked: bool,
}

#[derive(Debug)]
struct StorageInner {
    pieces: HashMap<usize, CachedPiece>,
    in_flight_pieces: HashMap<usize, SharedPieceState>,
    checking_pieces: HashMap<usize, CheckingPieceEntry>,
    legacy_in_flight: HashSet<usize>,
    pending_cancels: HashMap<usize, VecDeque<BlockRequest>>,
    active_readers: HashMap<usize, ReaderEntry>, // reader_id -> entry
    pinned_pieces: HashSet<usize>,               // file head/tail pieces
    satisfied_pins: HashSet<usize>,              // pinned pieces already fetched at least once
    cached_bytes: usize,
    in_flight_bytes: usize,
    checking_bytes: usize,
    max_cache_bytes: usize,
    touch_seq: usize,
    next_reader_id: usize,
    next_check_token: usize,
    readahead_pieces: usize,
    reader_readahead_pct: usize,
    responsive_mode: bool,
    dirty_disabled_pieces: HashSet<usize>,
    bad_hash_counts: HashMap<usize, usize>,
    bad_hash_events: VecDeque<(usize, Vec<usize>)>,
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

    pub fn touch(&self) {
        self.storage.touch_reader(self.reader_id);
    }

    #[doc(hidden)]
    pub fn reader_id(&self) -> usize {
        self.reader_id
    }

    #[doc(hidden)]
    pub fn is_parked(&self) -> bool {
        self.storage
            .is_reader_parked(self.reader_id)
            .unwrap_or(false)
    }
}

impl Drop for ReaderLease {
    fn drop(&mut self) {
        self.storage.remove_reader(self.reader_id);
    }
}

pub struct PieceStorage {
    pub meta: Arc<TorrentMeta>,
    storage_id: usize,
    self_weak: Weak<PieceStorage>,
    registry: Arc<GlobalCacheRegistry>,
    pool: PieceBufferPool,
    inner: StdMutex<StorageInner>,
    on_bad_piece_contributors: StdMutex<Option<BadPieceCallback>>,
    piece_ready: Notify,
    pub work_ready: Notify,
    pub cancel_ready: Notify,
    closed: AtomicBool,
    bytes_downloaded: AtomicUsize,
    last_touch_unix: AtomicUsize,
    next_peer_token: AtomicUsize,
}

impl PieceStorage {
    pub fn new(
        meta: Arc<TorrentMeta>,
        max_cache_bytes: usize,
        readahead_pieces: usize,
        disk_dir: Option<PathBuf>,
    ) -> Arc<Self> {
        let registry = GlobalCacheRegistry::new(max_cache_bytes);
        Self::new_with_registry(meta, max_cache_bytes, readahead_pieces, disk_dir, registry)
    }

    pub fn new_with_registry(
        meta: Arc<TorrentMeta>,
        max_cache_bytes: usize,
        readahead_pieces: usize,
        disk_dir: Option<PathBuf>,
        registry: Arc<GlobalCacheRegistry>,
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

        let storage_id = registry.alloc_storage_id();
        let clamped_cache = max_cache_bytes.max(64 * 1024);
        let eff_budget = clamped_cache.min(registry.effective_budget_bytes());
        let max_pooled = PieceBufferPool::compute_max_pooled(eff_budget, meta.piece_length);
        let pool = PieceBufferPool::new(meta.piece_length, max_pooled);
        let storage = Arc::new_cyclic(|weak| Self {
            meta,
            storage_id,
            self_weak: weak.clone(),
            registry: Arc::clone(&registry),
            pool,
            inner: StdMutex::new(StorageInner {
                pieces: HashMap::new(),
                in_flight_pieces: HashMap::new(),
                checking_pieces: HashMap::new(),
                legacy_in_flight: HashSet::new(),
                pending_cancels: HashMap::new(),
                active_readers: HashMap::new(),
                pinned_pieces: pinned,
                satisfied_pins: HashSet::new(),
                cached_bytes: 0,
                in_flight_bytes: 0,
                checking_bytes: 0,
                max_cache_bytes: clamped_cache,
                touch_seq: 0,
                next_reader_id: 1,
                next_check_token: 1,
                readahead_pieces: readahead_pieces.max(2),
                reader_readahead_pct: 95,
                responsive_mode: true,
                dirty_disabled_pieces: HashSet::new(),
                bad_hash_counts: HashMap::new(),
                bad_hash_events: VecDeque::new(),
                verified_total_pieces: 0,
                disk_dir: verified_disk_dir,
            }),
            on_bad_piece_contributors: StdMutex::new(None),
            piece_ready: Notify::new(),
            work_ready: Notify::new(),
            cancel_ready: Notify::new(),
            closed: AtomicBool::new(false),
            bytes_downloaded: AtomicUsize::new(0),
            last_touch_unix: AtomicUsize::new(unix_secs_now()),
            next_peer_token: AtomicUsize::new(1),
        });
        registry.register(&storage);
        storage
    }

    pub fn alloc_peer_token(&self) -> usize {
        let tok = self.next_peer_token.fetch_add(1, Ordering::Relaxed);
        if tok == 0 { 1 } else { tok }
    }

    pub fn touch(&self) {
        self.last_touch_unix
            .store(unix_secs_now(), Ordering::Relaxed);
    }

    pub fn last_touch_unix(&self) -> usize {
        self.last_touch_unix.load(Ordering::Relaxed)
    }

    pub fn clear_ram_cache(&self) -> usize {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let freed = g
            .cached_bytes
            .saturating_add(g.in_flight_bytes)
            .saturating_add(g.checking_bytes)
            .saturating_add(self.pool.pooled_bytes());
        let old_checking = std::mem::take(&mut g.checking_pieces);
        g.pieces.clear();
        g.pieces.shrink_to_fit();
        g.in_flight_pieces.clear();
        g.in_flight_pieces.shrink_to_fit();
        g.checking_pieces.shrink_to_fit();
        g.legacy_in_flight.clear();
        g.pending_cancels.clear();
        g.cached_bytes = 0;
        g.in_flight_bytes = 0;
        g.checking_bytes = 0;
        self.pool.clear();
        drop(g);
        drop(old_checking);
        self.piece_ready.notify_waiters();
        self.work_ready.notify_waiters();
        freed
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.dirty_disabled_pieces.clear();
            g.bad_hash_counts.clear();
            g.bad_hash_events.clear();
        }
        let _ = self.clear_ram_cache();
    }

    pub fn clear_disk_cache(&self) {
        let disk_dir = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .disk_dir
            .clone();
        if let Some(dir) = disk_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    pub fn try_get_verified_piece_bytes(&self, piece_idx: usize) -> Option<Arc<Vec<u8>>> {
        let disk_dir = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(cp) = g.pieces.get(&piece_idx) {
                return Some(Arc::clone(&cp.data));
            }
            g.disk_dir.clone()
        };
        if let Some(dir) = disk_dir
            && let Ok(raw) = std::fs::read(dir.join(format!("p_{piece_idx}.bin")))
            && raw.len() == self.meta.piece_size(piece_idx)
        {
            return Some(Arc::new(raw));
        }
        None
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    pub fn max_cache_bytes(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .max_cache_bytes
    }

    pub fn set_limits(&self, max_cache_bytes: usize, readahead_pieces: usize) {
        let piece_len = self.meta.piece_length.max(1);
        let eff_budget = self.registry.effective_budget_bytes();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.max_cache_bytes = max_cache_bytes.max(64 * 1024);
        g.readahead_pieces = readahead_pieces.max(2);
        let target = g.max_cache_bytes;
        let max_pooled = PieceBufferPool::compute_max_pooled(target.min(eff_budget), piece_len);
        self.pool.set_max_pooled(max_pooled);
        Self::evict_to_target_locked(&mut g, piece_len, target, &self.pool, target);
        drop(g);
        self.work_ready.notify_waiters();
    }

    pub fn set_readahead_pct(&self, pct: usize) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.reader_readahead_pct = pct.clamp(10, 95);
        drop(g);
        self.work_ready.notify_waiters();
    }

    pub fn set_responsive_mode(&self, enabled: bool) {
        let prev = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let prev = g.responsive_mode;
            g.responsive_mode = enabled;
            prev
        };
        if enabled && !prev {
            self.piece_ready.notify_waiters();
        }
    }

    pub fn set_on_bad_piece_contributors(&self, cb: Option<BadPieceCallback>) {
        *self
            .on_bad_piece_contributors
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = cb;
    }

    pub fn take_bad_hash_contributors(&self) -> Vec<(usize, Vec<usize>)> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .bad_hash_events
            .drain(..)
            .collect()
    }

    pub fn bad_hash_count(&self, piece_idx: usize) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .bad_hash_counts
            .get(&piece_idx)
            .copied()
            .unwrap_or(0)
    }

    fn record_bad_piece_locked(g: &mut StorageInner, piece_idx: usize, contributors: Vec<usize>) {
        if g.dirty_disabled_pieces.len() < MAX_DIRTY_DISABLED_PIECES {
            g.dirty_disabled_pieces.insert(piece_idx);
        }
        if g.bad_hash_counts.contains_key(&piece_idx)
            || g.bad_hash_counts.len() < MAX_DIRTY_DISABLED_PIECES
        {
            *g.bad_hash_counts.entry(piece_idx).or_insert(0) += 1;
        }
        if !contributors.is_empty() {
            while g.bad_hash_events.len() >= MAX_BAD_HASH_EVENTS {
                g.bad_hash_events.pop_front();
            }
            g.bad_hash_events.push_back((piece_idx, contributors));
        }
    }

    fn notify_bad_piece_callback(&self, piece_idx: usize, contributors: &[usize]) {
        if contributors.is_empty() {
            return;
        }
        let cb = self
            .on_bad_piece_contributors
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(cb) = cb {
            cb(piece_idx, contributors);
        }
    }

    fn effective_readahead_window(
        readahead_pieces: usize,
        reader_readahead_pct: usize,
        eff_budget: usize,
        piece_len: usize,
        max_window: usize,
    ) -> usize {
        let by_pct = (eff_budget.saturating_mul(reader_readahead_pct.clamp(10, 95)) / 100)
            / piece_len.max(1);
        readahead_pieces.max(by_pct).min(max_window)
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

    fn is_reader_active(entry: &ReaderEntry, now: Instant) -> bool {
        !entry.parked && now.saturating_duration_since(entry.last_read_at) < READER_IDLE_PARK_AFTER
    }

    fn park_idle_readers_locked(g: &mut StorageInner, now: Instant) {
        for entry in g.active_readers.values_mut() {
            if !entry.parked
                && now.saturating_duration_since(entry.last_read_at) >= READER_IDLE_PARK_AFTER
            {
                entry.parked = true;
            }
        }
    }

    #[doc(hidden)]
    pub fn park_idle_readers_at(&self, now: Instant) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Self::park_idle_readers_locked(&mut g, now);
    }

    #[doc(hidden)]
    pub fn is_reader_parked(&self, reader_id: usize) -> Option<bool> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active_readers
            .get(&reader_id)
            .map(|e| e.parked)
    }

    #[doc(hidden)]
    pub fn set_reader_last_read_for_test(&self, reader_id: usize, when: Instant) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = g.active_readers.get_mut(&reader_id) {
            entry.last_read_at = when;
        }
    }

    pub fn register_reader(self: &Arc<Self>, initial_piece: usize) -> ReaderLease {
        self.touch();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let id = g.next_reader_id;
        g.next_reader_id = g.next_reader_id.wrapping_add(1).max(1);
        g.active_readers.insert(
            id,
            ReaderEntry {
                piece_idx: initial_piece,
                last_read_at: Instant::now(),
                parked: false,
            },
        );
        drop(g);
        self.piece_ready.notify_waiters();
        self.work_ready.notify_waiters();
        ReaderLease {
            storage: Arc::clone(self),
            reader_id: id,
        }
    }

    fn update_reader(&self, reader_id: usize, piece_idx: usize) {
        self.touch();
        let now = Instant::now();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let should_notify = match g.active_readers.get_mut(&reader_id) {
            Some(entry) => {
                let changed = entry.piece_idx != piece_idx;
                let was_parked = entry.parked;
                entry.piece_idx = piece_idx;
                entry.last_read_at = now;
                entry.parked = false;
                changed || was_parked
            }
            None => {
                g.active_readers.insert(
                    reader_id,
                    ReaderEntry {
                        piece_idx,
                        last_read_at: now,
                        parked: false,
                    },
                );
                true
            }
        };
        drop(g);
        if should_notify {
            self.work_ready.notify_waiters();
        }
    }

    fn touch_reader(&self, reader_id: usize) {
        self.touch();
        let now = Instant::now();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let was_parked = if let Some(entry) = g.active_readers.get_mut(&reader_id) {
            let was_parked = entry.parked;
            entry.last_read_at = now;
            entry.parked = false;
            was_parked
        } else {
            false
        };
        drop(g);
        if was_parked {
            self.work_ready.notify_waiters();
        }
    }

    fn remove_reader(&self, reader_id: usize) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.active_readers.remove(&reader_id);
    }

    pub fn active_unparked_reader_count(&self) -> usize {
        let now = Instant::now();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Self::park_idle_readers_locked(&mut g, now);
        g.active_readers
            .values()
            .filter(|e| Self::is_reader_active(e, now))
            .count()
    }

    pub fn active_reader_count(&self) -> usize {
        self.active_unparked_reader_count()
    }

    pub fn downloaded_bytes(&self) -> usize {
        self.bytes_downloaded.load(Ordering::Relaxed)
    }

    pub fn cached_bytes(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cached_bytes
    }

    pub fn in_flight_bytes(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .in_flight_bytes
    }

    pub fn checking_bytes(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .checking_bytes
    }

    pub fn checking_pieces_len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .checking_pieces
            .len()
    }

    pub fn ram_usage_bytes(&self) -> usize {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.cached_bytes
            .saturating_add(g.in_flight_bytes)
            .saturating_add(g.checking_bytes)
            .saturating_add(self.pool.pooled_bytes())
    }

    pub fn evict_to_target(&self, target_bytes: usize) -> usize {
        let piece_len = self.meta.piece_length.max(1);
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let before = g
            .cached_bytes
            .saturating_add(g.in_flight_bytes)
            .saturating_add(g.checking_bytes)
            .saturating_add(self.pool.pooled_bytes());
        Self::evict_to_target_locked(&mut g, piece_len, target_bytes, &self.pool, target_bytes);
        let after = g
            .cached_bytes
            .saturating_add(g.in_flight_bytes)
            .saturating_add(g.checking_bytes)
            .saturating_add(self.pool.pooled_bytes());
        before.saturating_sub(after)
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

    /// Verify SHA-1 hash of a completed piece and store it inside the bounded global cache.
    pub fn store_verified_piece(
        &self,
        piece_idx: usize,
        data: Vec<u8>,
    ) -> Result<(), &'static str> {
        self.store_verified_piece_inner_with_contributors(piece_idx, data, true, Vec::new())
    }

    fn release_buf_if_room_locked(&self, g: &StorageInner, effective_cap: usize, buf: Vec<u8>) {
        let ram_after_pool = g
            .cached_bytes
            .saturating_add(g.in_flight_bytes)
            .saturating_add(g.checking_bytes)
            .saturating_add(self.pool.pooled_bytes())
            .saturating_add(buf.len());
        if ram_after_pool <= effective_cap {
            self.pool.release(buf);
        }
    }

    fn store_verified_piece_inner_with_contributors(
        &self,
        piece_idx: usize,
        data: Vec<u8>,
        count_bytes: bool,
        contributors: Vec<usize>,
    ) -> Result<(), &'static str> {
        let Some(&expected_hash) = self.meta.piece_hashes.get(piece_idx) else {
            return Err("invalid piece index");
        };
        let expected_len = self.meta.piece_size(piece_idx);
        if data.len() != expected_len {
            return Err("unexpected piece length");
        }
        if Sha1::digest(&data) != expected_hash {
            let local_budget = self.registry.effective_budget_bytes();
            let closed = {
                let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                let closed = self.is_closed();
                g.legacy_in_flight.remove(&piece_idx);
                let removed_in_flight = g.in_flight_pieces.remove(&piece_idx).map(|st| {
                    g.in_flight_bytes = g.in_flight_bytes.saturating_sub(st.buf.len());
                    st.buf
                });
                let eff_cap = g.max_cache_bytes.min(local_budget);
                if !closed {
                    Self::record_bad_piece_locked(&mut g, piece_idx, contributors.clone());
                    if let Some(buf) = removed_in_flight {
                        self.release_buf_if_room_locked(&g, eff_cap, buf);
                    }
                    self.release_buf_if_room_locked(&g, eff_cap, data);
                }
                closed
            };
            if !closed {
                self.notify_bad_piece_callback(piece_idx, &contributors);
            }
            self.piece_ready.notify_waiters();
            self.work_ready.notify_waiters();
            return Err("piece sha1 mismatch");
        }

        let len = data.len();
        let data = Arc::new(data);
        if count_bytes {
            self.bytes_downloaded.fetch_add(len, Ordering::Relaxed);
        }
        self.touch();

        let disk_target = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.legacy_in_flight.remove(&piece_idx);
            if let Some(st) = g.in_flight_pieces.remove(&piece_idx) {
                g.in_flight_bytes = g.in_flight_bytes.saturating_sub(st.buf.len());
                if !self.is_closed() {
                    self.pool.release(st.buf);
                }
            }
            if let Some(ck) = g.checking_pieces.remove(&piece_idx) {
                g.checking_bytes = g.checking_bytes.saturating_sub(ck.data.len());
            }
            if g.pinned_pieces.contains(&piece_idx) {
                g.satisfied_pins.insert(piece_idx);
            }
            g.verified_total_pieces = g.verified_total_pieces.saturating_add(1);
            g.disk_dir
                .as_ref()
                .map(|dir| (dir.join(format!("p_{piece_idx}.bin")), Arc::clone(&data)))
        };

        if let Some((path, raw)) = disk_target {
            let _ = std::fs::write(&path, &*raw);
        }

        if self.is_closed() {
            return Ok(());
        }

        // Enforce global RAM ceiling BEFORE locking self.inner.
        let local_ceiling = self.registry.ensure_headroom(self.storage_id, len);
        let piece_len = self.meta.piece_length.max(1);

        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if self.is_closed() {
                return Ok(());
            }
            if let Some(existing) = g.pieces.remove(&piece_idx) {
                g.cached_bytes = g.cached_bytes.saturating_sub(existing.data.len());
                if let Ok(vec) = Arc::try_unwrap(existing.data) {
                    self.pool.release(vec);
                }
            }
            let effective_cap = g.max_cache_bytes.min(local_ceiling);
            let target_before_insert = effective_cap.saturating_sub(len);
            Self::evict_to_target_locked(
                &mut g,
                piece_len,
                target_before_insert,
                &self.pool,
                target_before_insert,
            );

            let now = Instant::now();
            let is_urgent_reader = g
                .active_readers
                .values()
                .any(|e| Self::is_reader_active(e, now) && e.piece_idx == piece_idx);
            let total_after = g
                .cached_bytes
                .saturating_add(g.in_flight_bytes)
                .saturating_add(g.checking_bytes)
                .saturating_add(len);
            if total_after <= effective_cap || g.pieces.is_empty() || is_urgent_reader {
                g.touch_seq = g.touch_seq.wrapping_add(1);
                let seq = g.touch_seq;
                g.cached_bytes = g.cached_bytes.saturating_add(len);
                g.pieces.insert(
                    piece_idx,
                    CachedPiece {
                        data,
                        last_touch_seq: seq,
                    },
                );
            } else if let Ok(vec) = Arc::try_unwrap(data) {
                self.release_buf_if_room_locked(&g, effective_cap, vec);
            }
        }

        self.piece_ready.notify_waiters();
        self.work_ready.notify_waiters();
        Ok(())
    }

    fn is_checking_token_active(&self, piece_idx: usize, check_token: usize) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .checking_pieces
            .get(&piece_idx)
            .is_some_and(|e| e.token == check_token)
    }

    async fn finalize_checked_piece(
        &self,
        piece_idx: usize,
        check_token: usize,
        ok: bool,
        data: Arc<Vec<u8>>,
        contributors: Vec<usize>,
    ) {
        if !ok {
            let (closed, removed) = {
                let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                let closed = self.is_closed();
                let removed = if g
                    .checking_pieces
                    .get(&piece_idx)
                    .is_some_and(|e| e.token == check_token)
                {
                    g.checking_pieces.remove(&piece_idx).inspect(|e| {
                        g.checking_bytes = g.checking_bytes.saturating_sub(e.data.len());
                    })
                } else {
                    None
                };
                if !closed {
                    Self::record_bad_piece_locked(&mut g, piece_idx, contributors.clone());
                }
                (closed, removed)
            };
            drop(removed);
            if !closed && let Ok(vec) = Arc::try_unwrap(data) {
                let local_budget = self.registry.effective_budget_bytes();
                let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                if !self.is_closed() {
                    let eff_cap = g.max_cache_bytes.min(local_budget);
                    self.release_buf_if_room_locked(&g, eff_cap, vec);
                }
            }
            self.piece_ready.notify_waiters();
            self.work_ready.notify_waiters();
            if !closed {
                self.notify_bad_piece_callback(piece_idx, &contributors);
            }
            return;
        }

        let len = data.len();
        self.touch();

        let disk_target = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if self.is_closed()
                || g.checking_pieces
                    .get(&piece_idx)
                    .is_none_or(|e| e.token != check_token)
            {
                return;
            }
            g.disk_dir
                .as_ref()
                .map(|dir| (dir.join(format!("p_{piece_idx}.bin")), Arc::clone(&data)))
        };

        if let Some((path, raw)) = disk_target {
            let _ = tokio::task::spawn_blocking(move || std::fs::write(&path, &*raw)).await;
        }

        if self.is_closed() {
            return;
        }

        // `len` is already accounted in `checking_bytes`, so incoming_bytes is 0 here.
        let local_ceiling = self.registry.ensure_headroom(self.storage_id, 0);
        let piece_len = self.meta.piece_length.max(1);

        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if self.is_closed()
                || g.checking_pieces
                    .get(&piece_idx)
                    .is_none_or(|e| e.token != check_token)
            {
                return;
            }
            if let Some(removed) = g.checking_pieces.remove(&piece_idx) {
                g.checking_bytes = g.checking_bytes.saturating_sub(removed.data.len());
            }
            if g.pinned_pieces.contains(&piece_idx) {
                g.satisfied_pins.insert(piece_idx);
            }
            g.verified_total_pieces = g.verified_total_pieces.saturating_add(1);
            if let Some(existing) = g.pieces.remove(&piece_idx) {
                g.cached_bytes = g.cached_bytes.saturating_sub(existing.data.len());
                if let Ok(vec) = Arc::try_unwrap(existing.data) {
                    self.pool.release(vec);
                }
            }
            let effective_cap = g.max_cache_bytes.min(local_ceiling);
            let target_before_insert = effective_cap.saturating_sub(len);
            Self::evict_to_target_locked(
                &mut g,
                piece_len,
                target_before_insert,
                &self.pool,
                target_before_insert,
            );

            let now = Instant::now();
            let is_urgent_reader = g
                .active_readers
                .values()
                .any(|e| Self::is_reader_active(e, now) && e.piece_idx == piece_idx);
            let total_after = g
                .cached_bytes
                .saturating_add(g.in_flight_bytes)
                .saturating_add(g.checking_bytes)
                .saturating_add(len);
            if total_after <= effective_cap || g.pieces.is_empty() || is_urgent_reader {
                g.touch_seq = g.touch_seq.wrapping_add(1);
                let seq = g.touch_seq;
                g.cached_bytes = g.cached_bytes.saturating_add(len);
                g.pieces.insert(
                    piece_idx,
                    CachedPiece {
                        data,
                        last_touch_seq: seq,
                    },
                );
            } else if let Ok(vec) = Arc::try_unwrap(data) {
                self.release_buf_if_room_locked(&g, effective_cap, vec);
            }
        }

        self.piece_ready.notify_waiters();
        self.work_ready.notify_waiters();
    }

    pub fn release_in_flight(&self, piece_idx: usize) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let removed = g.legacy_in_flight.remove(&piece_idx);
        drop(g);
        if removed {
            self.work_ready.notify_waiters();
        }
    }

    fn enqueue_cancel_locked(g: &mut StorageInner, peer_token: usize, req: BlockRequest) -> bool {
        if peer_token == 0 {
            return false;
        }
        if !g.pending_cancels.contains_key(&peer_token)
            && g.pending_cancels.len() >= MAX_PENDING_CANCEL_PEERS
            && let Some(&evict_key) = g.pending_cancels.keys().next()
        {
            g.pending_cancels.remove(&evict_key);
        }
        let q = g.pending_cancels.entry(peer_token).or_default();
        if q.iter()
            .any(|existing| existing.piece_idx == req.piece_idx && existing.begin == req.begin)
        {
            return false;
        }
        if q.len() >= MAX_PENDING_CANCELS_PER_PEER {
            q.pop_front();
        }
        q.push_back(req);
        true
    }

    pub fn take_cancels_for_peer(&self, peer_token: usize) -> Vec<BlockRequest> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.pending_cancels
            .remove(&peer_token)
            .map(|q| q.into_iter().collect())
            .unwrap_or_default()
    }

    pub fn release_peer_block(&self, peer_token: usize, piece_idx: usize, begin: usize) -> bool {
        if !begin.is_multiple_of(STREAM_BLOCK_SIZE) {
            return false;
        }
        let b_idx = begin / STREAM_BLOCK_SIZE;
        let mut released = false;
        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(state) = g.in_flight_pieces.get_mut(&piece_idx)
                && b_idx < state.num_blocks
            {
                if state.assigned_peer[b_idx].is_some_and(|(p, _)| p == peer_token) {
                    state.assigned_peer[b_idx] = None;
                    released = true;
                }
                if state.endgame_raced[b_idx].is_some_and(|(p, _)| p == peer_token) {
                    state.endgame_raced[b_idx] = None;
                    released = true;
                }
            }
        }
        if released {
            self.work_ready.notify_waiters();
        }
        released
    }

    pub fn release_peer_blocks(&self, peer_token: usize) {
        let mut released_any = false;
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.pending_cancels.remove(&peer_token);
        for state in g.in_flight_pieces.values_mut() {
            for slot in &mut state.assigned_peer {
                if slot.is_some_and(|(p, _)| p == peer_token) {
                    *slot = None;
                    released_any = true;
                }
            }
            for slot in &mut state.endgame_raced {
                if slot.is_some_and(|(p, _)| p == peer_token) {
                    *slot = None;
                    released_any = true;
                }
            }
        }
        drop(g);
        if released_any {
            self.work_ready.notify_waiters();
        }
    }

    fn build_priority_pieces_locked(
        g: &mut StorageInner,
        total: usize,
        piece_len: usize,
        local_budget: usize,
        now: Instant,
    ) -> Vec<(usize, bool /* is_urgent_reader_head */)> {
        Self::park_idle_readers_locked(g, now);
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut push = |idx: usize, urgent: bool| {
            if idx < total && seen.insert(idx) {
                out.push((idx, urgent));
            }
        };

        let mut reader_pieces: Vec<usize> = g
            .active_readers
            .values()
            .filter(|e| Self::is_reader_active(e, now))
            .map(|e| e.piece_idx)
            .collect();
        reader_pieces.sort_unstable();
        reader_pieces.dedup();

        // 1. Exact pieces currently waited on by active HTTP Range readers (d = 0).
        for &rp in &reader_pieces {
            push(rp, true);
        }

        // 2. Interleaved forward readahead across ALL active readers so concurrent clients
        // advance in lockstep (rp1+1, rp2+1, rp1+2, rp2+2, ...).
        let eff_budget = g.max_cache_bytes.min(local_budget);
        let cache_piece_cap = (eff_budget / piece_len.max(1)).max(1);
        let max_window = cache_piece_cap.saturating_sub(1).max(1);
        let window = Self::effective_readahead_window(
            g.readahead_pieces,
            g.reader_readahead_pct,
            eff_budget,
            piece_len,
            max_window,
        );

        // Keep immediate next piece (d = 1) ahead of background head/tail pins so active playback
        // never pauses while background pins finish.
        for &rp in &reader_pieces {
            if let Some(next) = rp.checked_add(1) {
                push(next, false);
            }
        }

        // 3. Pinned head and tail pieces (MKV cues / MP4 moov), fetched at most once.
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
            for pp in pinned {
                push(pp, false);
            }
        }

        // 4. Remaining interleaved readahead window (d = 2..=window).
        if window >= 2 && !reader_pieces.is_empty() {
            for d in 2..=window {
                for &rp in &reader_pieces {
                    if let Some(idx) = rp.checked_add(d) {
                        push(idx, false);
                    }
                }
            }
        }

        // 5. Fallback sequential preload from start when idle and cache < 75% full.
        if reader_pieces.is_empty()
            && g.cached_bytes
                .saturating_add(g.in_flight_bytes)
                .saturating_add(g.checking_bytes)
                < (eff_budget * 3 / 4)
        {
            for idx in 0..total.min(window.max(4)) {
                push(idx, false);
            }
        }

        out
    }

    fn max_concurrent_inflight(
        piece_len: usize,
        effective_budget: usize,
        active_readers: usize,
    ) -> usize {
        let cap = (effective_budget / piece_len.max(1)).max(1);
        if cap <= 2 {
            1
        } else {
            let desired = if piece_len <= 1024 * 1024 {
                active_readers.clamp(4, 6)
            } else {
                active_readers.clamp(2, 4)
            };
            (cap / 2).clamp(2, desired)
        }
    }

    /// Claim up to `max_blocks` 16 KiB blocks cooperatively across peers for highest-priority pieces.
    pub fn claim_blocks_for_peer(
        &self,
        peer_token: usize,
        peer_has: &[bool],
        max_blocks: usize,
    ) -> Vec<BlockRequest> {
        let total = self.meta.piece_hashes.len();
        if total == 0 || max_blocks == 0 || self.is_closed() {
            return Vec::new();
        }

        let piece_len = self.meta.piece_length.max(1);
        let mut claimed = Vec::with_capacity(max_blocks);

        // Up to 4 attempts in case we release the mutex to allocate a new SharedPieceState.
        for _attempt in 0..4 {
            let mut need_alloc: Option<(usize, bool)> = None;
            let mut evicted_ck: Option<CheckingPieceEntry> = None;
            let mut queued_cancel = false;
            let now = Instant::now();
            let local_budget = self.registry.effective_budget_bytes();

            {
                let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                if self.is_closed() {
                    return claimed;
                }
                Self::park_idle_readers_locked(&mut g, now);
                let eff_budget = g.max_cache_bytes.min(local_budget);
                let active_count = g
                    .active_readers
                    .values()
                    .filter(|e| Self::is_reader_active(e, now))
                    .count();
                let max_inflight =
                    Self::max_concurrent_inflight(piece_len, eff_budget, active_count);
                let priorities =
                    Self::build_priority_pieces_locked(&mut g, total, piece_len, eff_budget, now);
                let reader_heads: HashSet<usize> = g
                    .active_readers
                    .values()
                    .filter(|e| Self::is_reader_active(e, now))
                    .map(|e| e.piece_idx)
                    .collect();
                let mut stolen_cancels: Vec<(usize, BlockRequest)> = Vec::new();

                for (piece_idx, is_urgent) in &priorities {
                    if claimed.len() >= max_blocks {
                        break;
                    }
                    let piece_idx = *piece_idx;
                    if !peer_has.get(piece_idx).copied().unwrap_or(false)
                        || g.pieces.contains_key(&piece_idx)
                        || g.checking_pieces.contains_key(&piece_idx)
                        || g.legacy_in_flight.contains(&piece_idx)
                    {
                        continue;
                    }

                    if !g.in_flight_pieces.contains_key(&piece_idx) {
                        if g.in_flight_pieces
                            .len()
                            .saturating_add(g.checking_pieces.len())
                            < max_inflight
                        {
                            need_alloc = Some((piece_idx, *is_urgent));
                            break;
                        }
                        if *is_urgent {
                            // Preempt a lower-priority non-reader in-flight piece so seeks never stall.
                            let victim = g
                                .in_flight_pieces
                                .iter()
                                .filter(|&(&idx, _)| !reader_heads.contains(&idx))
                                .max_by_key(|&(&idx, st)| {
                                    let dist = reader_heads
                                        .iter()
                                        .map(|&rp| idx.abs_diff(rp))
                                        .min()
                                        .unwrap_or(1_000_000);
                                    (dist, st.remaining_blocks())
                                })
                                .map(|(&idx, _)| idx);
                            if let Some(v_idx) = victim {
                                if let Some(removed) = g.in_flight_pieces.remove(&v_idx) {
                                    g.in_flight_bytes =
                                        g.in_flight_bytes.saturating_sub(removed.buf.len());
                                    self.pool.release(removed.buf);
                                }
                                need_alloc = Some((piece_idx, true));
                                break;
                            }
                            let ck_victim = g
                                .checking_pieces
                                .keys()
                                .copied()
                                .filter(|idx| !reader_heads.contains(idx))
                                .max_by_key(|&idx| {
                                    reader_heads
                                        .iter()
                                        .map(|&rp| idx.abs_diff(rp))
                                        .min()
                                        .unwrap_or(1_000_000)
                                });
                            if let Some(v_idx) = ck_victim {
                                if let Some(removed) = g.checking_pieces.remove(&v_idx) {
                                    g.checking_bytes =
                                        g.checking_bytes.saturating_sub(removed.data.len());
                                    evicted_ck = Some(removed);
                                }
                                need_alloc = Some((piece_idx, true));
                                break;
                            }
                        }
                        continue;
                    }

                    let Some(state) = g.in_flight_pieces.get_mut(&piece_idx) else {
                        continue;
                    };
                    let total_len = state.buf.len();
                    let stale_after = if *is_urgent {
                        BLOCK_STALE_URGENT
                    } else {
                        BLOCK_STALE_NORMAL
                    };

                    // Pass A: Unrequested blocks first.
                    for b_idx in 0..state.num_blocks {
                        if claimed.len() >= max_blocks {
                            break;
                        }
                        if !state.received[b_idx] && state.assigned_peer[b_idx].is_none() {
                            state.assigned_peer[b_idx] = Some((peer_token, now));
                            let begin = b_idx * STREAM_BLOCK_SIZE;
                            let len = (total_len - begin).min(STREAM_BLOCK_SIZE);
                            claimed.push(BlockRequest {
                                piece_idx,
                                begin,
                                len,
                            });
                        }
                    }

                    // Pass B: Take over stale blocks from slow/stalled peers.
                    if claimed.len() < max_blocks {
                        for b_idx in 0..state.num_blocks {
                            if claimed.len() >= max_blocks {
                                break;
                            }
                            if !state.received[b_idx]
                                && !state.is_assigned_to(b_idx, peer_token)
                                && let Some((old_peer, ts)) = state.assigned_peer[b_idx]
                                && now.duration_since(ts) >= stale_after
                            {
                                state.assigned_peer[b_idx] = Some((peer_token, now));
                                let begin = b_idx * STREAM_BLOCK_SIZE;
                                let len = (total_len - begin).min(STREAM_BLOCK_SIZE);
                                let req = BlockRequest {
                                    piece_idx,
                                    begin,
                                    len,
                                };
                                claimed.push(req);
                                if old_peer != peer_token {
                                    stolen_cancels.push((old_peer, req));
                                }
                            }
                        }
                    }

                    // Pass C: Endgame racing on active reader-head pieces (<= 8 blocks, 500ms)
                    // and gentle endgame on nearest readahead pieces (<= 4 blocks, 1500ms).
                    let endgame_eligible = (*is_urgent
                        && state.remaining_blocks() <= ENDGAME_REMAINING_THRESHOLD)
                        || (!*is_urgent
                            && state.remaining_blocks() <= ENDGAME_READAHEAD_REMAINING_THRESHOLD);
                    let endgame_delay = if *is_urgent {
                        ENDGAME_RACE_DELAY
                    } else {
                        ENDGAME_RACE_DELAY_READAHEAD
                    };
                    if claimed.len() < max_blocks && endgame_eligible {
                        for b_idx in 0..state.num_blocks {
                            if claimed.len() >= max_blocks {
                                break;
                            }
                            if !state.received[b_idx]
                                && !state.is_assigned_to(b_idx, peer_token)
                                && state.assigned_peer[b_idx]
                                    .is_some_and(|(_, ts)| now.duration_since(ts) >= endgame_delay)
                                && state.endgame_raced[b_idx].is_none_or(|(_, ts)| {
                                    now.duration_since(ts) >= BLOCK_STALE_URGENT
                                })
                            {
                                state.endgame_raced[b_idx] = Some((peer_token, now));
                                let begin = b_idx * STREAM_BLOCK_SIZE;
                                let len = (total_len - begin).min(STREAM_BLOCK_SIZE);
                                claimed.push(BlockRequest {
                                    piece_idx,
                                    begin,
                                    len,
                                });
                            }
                        }
                    }
                }
                for (old_peer, req) in stolen_cancels {
                    queued_cancel |= Self::enqueue_cancel_locked(&mut g, old_peer, req);
                }
            }

            if evicted_ck.is_some() {
                drop(evicted_ck);
                self.work_ready.notify_waiters();
            }
            if queued_cancel {
                self.cancel_ready.notify_waiters();
            }

            let Some((alloc_idx, is_urgent)) = need_alloc else {
                break;
            };
            let alloc_len = self.meta.piece_size(alloc_idx);
            let incoming = if alloc_len == piece_len && self.pool.free_len() > 0 {
                0
            } else {
                alloc_len
            };
            let local_ceiling = self.registry.ensure_headroom(self.storage_id, incoming);

            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if self.is_closed()
                || g.pieces.contains_key(&alloc_idx)
                || g.in_flight_pieces.contains_key(&alloc_idx)
                || g.checking_pieces.contains_key(&alloc_idx)
                || g.legacy_in_flight.contains(&alloc_idx)
            {
                continue;
            }
            let eff_cap = g.max_cache_bytes.min(local_ceiling);
            Self::park_idle_readers_locked(&mut g, now);
            let active_count = g
                .active_readers
                .values()
                .filter(|e| Self::is_reader_active(e, now))
                .count();
            let max_inflight = Self::max_concurrent_inflight(piece_len, eff_cap, active_count);
            if g.in_flight_pieces
                .len()
                .saturating_add(g.checking_pieces.len())
                >= max_inflight
                && !is_urgent
            {
                break;
            }
            let target_before = eff_cap.saturating_sub(alloc_len);
            let max_with_pool = if alloc_len == piece_len {
                eff_cap
            } else {
                target_before
            };
            Self::evict_to_target_locked(
                &mut g,
                piece_len,
                target_before,
                &self.pool,
                max_with_pool,
            );
            let state = SharedPieceState::new_with_pool(alloc_len, &self.pool);
            g.in_flight_bytes = g.in_flight_bytes.saturating_add(state.buf.len());
            g.in_flight_pieces.insert(alloc_idx, state);
        }

        claimed
    }

    /// Submit one downloaded 16 KiB block into the shared piece assembly buffer.
    /// SHA-1 verification runs outside the storage mutex (and via `spawn_blocking` for pieces >= 512 KiB).
    pub fn submit_block(
        &self,
        peer_token: usize,
        piece_idx: usize,
        begin: usize,
        block: &[u8],
    ) -> BlockSubmitOutcome {
        if self.is_closed() || !begin.is_multiple_of(STREAM_BLOCK_SIZE) || block.is_empty() {
            return BlockSubmitOutcome::Invalid;
        }
        let b_idx = begin / STREAM_BLOCK_SIZE;

        enum CompletedAction {
            InFlight {
                notify_dirty: bool,
                notify_work: bool,
            },
            VerifySync {
                buf: Vec<u8>,
                contributors: Vec<usize>,
            },
            VerifyAsync {
                storage: Arc<PieceStorage>,
                handle: tokio::runtime::Handle,
                check_token: usize,
                expected_hash: [u8; 20],
                data: Arc<Vec<u8>>,
                contributors: Vec<usize>,
                notify_dirty: bool,
            },
        }

        let mut queued_cancel = false;
        let action = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(state) = g.in_flight_pieces.get_mut(&piece_idx) else {
                return BlockSubmitOutcome::DuplicateOrStale;
            };
            if b_idx >= state.num_blocks {
                return BlockSubmitOutcome::Invalid;
            }
            let expected_len = state.buf.len().saturating_sub(begin).min(STREAM_BLOCK_SIZE);
            if block.len() != expected_len {
                return BlockSubmitOutcome::Invalid;
            }
            if state.received[b_idx] {
                if state.assigned_peer[b_idx].is_some_and(|(p, _)| p == peer_token) {
                    state.assigned_peer[b_idx] = None;
                }
                if state.endgame_raced[b_idx].is_some_and(|(p, _)| p == peer_token) {
                    state.endgame_raced[b_idx] = None;
                }
                return BlockSubmitOutcome::DuplicateOrStale;
            }

            let cancel_req = BlockRequest {
                piece_idx,
                begin,
                len: state.buf.len().saturating_sub(begin).min(STREAM_BLOCK_SIZE),
            };
            let primary_loser = state.assigned_peer[b_idx]
                .take()
                .map(|(p, _)| p)
                .filter(|&p| p != peer_token);
            let hedge_loser = state.endgame_raced[b_idx]
                .take()
                .map(|(p, _)| p)
                .filter(|&p| p != peer_token && Some(p) != primary_loser);

            state.buf[begin..begin + block.len()].copy_from_slice(block);
            state.received[b_idx] = true;
            state.contributors.insert(peer_token);
            state.completed_blocks += 1;
            state.last_progress = Instant::now();
            self.bytes_downloaded
                .fetch_add(block.len(), Ordering::Relaxed);

            let is_complete = state.completed_blocks >= state.num_blocks;
            let remaining = state.remaining_blocks();
            let allow_dirty = g.responsive_mode && !g.dirty_disabled_pieces.contains(&piece_idx);
            let now = Instant::now();
            let is_urgent_reader = g
                .active_readers
                .values()
                .any(|e| Self::is_reader_active(e, now) && e.piece_idx == piece_idx);
            let notify_dirty = allow_dirty && is_urgent_reader;
            let notify_work = !is_complete
                && is_urgent_reader
                && remaining > 0
                && remaining <= ENDGAME_REMAINING_THRESHOLD;

            let action = if is_complete {
                let Some(done) = g.in_flight_pieces.remove(&piece_idx) else {
                    return BlockSubmitOutcome::DuplicateOrStale;
                };
                g.in_flight_bytes = g.in_flight_bytes.saturating_sub(done.buf.len());
                let mut contributors: Vec<usize> = done.contributors.into_iter().collect();
                contributors.sort_unstable();

                if done.buf.len() >= ASYNC_SHA1_THRESHOLD
                    && !self.is_closed()
                    && let Some(&expected_hash) = self.meta.piece_hashes.get(piece_idx)
                    && let Some(storage) = self.self_weak.upgrade()
                    && let Ok(handle) = tokio::runtime::Handle::try_current()
                {
                    let check_token = g.next_check_token;
                    g.next_check_token = g.next_check_token.wrapping_add(1).max(1);
                    let data = Arc::new(done.buf);
                    g.checking_bytes = g.checking_bytes.saturating_add(data.len());
                    g.checking_pieces.insert(
                        piece_idx,
                        CheckingPieceEntry {
                            token: check_token,
                            data: Arc::clone(&data),
                            allow_dirty,
                        },
                    );
                    CompletedAction::VerifyAsync {
                        storage,
                        handle,
                        check_token,
                        expected_hash,
                        data,
                        contributors,
                        notify_dirty,
                    }
                } else {
                    CompletedAction::VerifySync {
                        buf: done.buf,
                        contributors,
                    }
                }
            } else {
                CompletedAction::InFlight {
                    notify_dirty,
                    notify_work,
                }
            };

            if let Some(loser) = primary_loser {
                queued_cancel |= Self::enqueue_cancel_locked(&mut g, loser, cancel_req);
            }
            if let Some(loser) = hedge_loser {
                queued_cancel |= Self::enqueue_cancel_locked(&mut g, loser, cancel_req);
            }
            action
        };

        if queued_cancel {
            self.cancel_ready.notify_waiters();
        }

        match action {
            CompletedAction::InFlight {
                notify_dirty,
                notify_work,
            } => {
                if notify_dirty {
                    self.piece_ready.notify_waiters();
                }
                if notify_work {
                    self.work_ready.notify_waiters();
                }
                BlockSubmitOutcome::Accepted
            }
            CompletedAction::VerifySync { buf, contributors } => {
                match self.store_verified_piece_inner_with_contributors(
                    piece_idx,
                    buf,
                    false,
                    contributors,
                ) {
                    Ok(()) => BlockSubmitOutcome::PieceCompleted,
                    Err(_) => BlockSubmitOutcome::PieceHashMismatch,
                }
            }
            CompletedAction::VerifyAsync {
                storage,
                handle,
                check_token,
                expected_hash,
                data,
                contributors,
                notify_dirty,
            } => {
                if notify_dirty {
                    self.piece_ready.notify_waiters();
                }
                let mut guard =
                    CheckingPieceGuard::new(Arc::clone(&storage), piece_idx, check_token);
                handle.spawn(async move {
                    let sem = sha1_semaphore();
                    let Ok(_permit) = sem.acquire().await else {
                        return;
                    };
                    if storage.is_closed()
                        || !storage.is_checking_token_active(piece_idx, check_token)
                    {
                        return;
                    }
                    let hash_data = Arc::clone(&data);
                    let ok =
                        match tokio::task::spawn_blocking(move || Sha1::digest(&hash_data)).await {
                            Ok(digest) => digest == expected_hash,
                            Err(_) => return,
                        };
                    drop(_permit);
                    storage
                        .finalize_checked_piece(piece_idx, check_token, ok, data, contributors)
                        .await;
                    guard.disarm();
                });
                BlockSubmitOutcome::PieceCompleted
            }
        }
    }

    pub fn has_pending_reader_work(&self, peer_has: &[bool]) -> bool {
        let total = self.meta.piece_hashes.len();
        if total == 0 || self.is_closed() {
            return false;
        }
        let now = Instant::now();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Self::park_idle_readers_locked(&mut g, now);
        let window = Self::effective_readahead_window(
            g.readahead_pieces,
            g.reader_readahead_pct,
            g.max_cache_bytes,
            self.meta.piece_length,
            (g.max_cache_bytes / self.meta.piece_length.max(1)).max(1),
        );
        g.active_readers
            .values()
            .filter(|e| Self::is_reader_active(e, now))
            .any(|e| {
                let rp = e.piece_idx;
                let end = rp.saturating_add(window).min(total.saturating_sub(1));
                (rp..=end).any(|idx| {
                    peer_has.get(idx).copied().unwrap_or(false)
                        && !g.pieces.contains_key(&idx)
                        && !g.checking_pieces.contains_key(&idx)
                })
            })
    }

    fn evict_to_target_locked(
        g: &mut StorageInner,
        piece_len: usize,
        target_bytes: usize,
        pool: &PieceBufferPool,
        max_total_with_pool: usize,
    ) {
        let now = Instant::now();
        Self::park_idle_readers_locked(g, now);
        if target_bytes == 0
            || g.cached_bytes
                .saturating_add(g.in_flight_bytes)
                .saturating_add(g.checking_bytes)
                .saturating_add(pool.pooled_bytes())
                > max_total_with_pool
        {
            pool.clear();
        }

        if g.cached_bytes
            .saturating_add(g.in_flight_bytes)
            .saturating_add(g.checking_bytes)
            <= target_bytes
        {
            return;
        }

        let reader_positions: Vec<usize> = g
            .active_readers
            .values()
            .filter(|e| Self::is_reader_active(e, now))
            .map(|e| e.piece_idx)
            .collect();
        let approx_cap = (g.max_cache_bytes / piece_len.max(1)).max(1);
        let eff_window = Self::effective_readahead_window(
            g.readahead_pieces,
            g.reader_readahead_pct,
            g.max_cache_bytes,
            piece_len,
            approx_cap
                .saturating_sub(reader_positions.len().max(1))
                .max(1),
        );

        while g
            .cached_bytes
            .saturating_add(g.in_flight_bytes)
            .saturating_add(g.checking_bytes)
            > target_bytes
            && !g.pieces.is_empty()
        {
            // When there are no active readers and target is 0, flush all cached pieces immediately.
            if reader_positions.is_empty() && target_bytes == 0 {
                g.pieces.clear();
                g.pieces.shrink_to_fit();
                g.cached_bytes = 0;
                break;
            }

            // Protect exact active reader pieces first, then any reader's forward readahead window,
            // then pinned pieces; evict chunks behind/outside all forward windows first.
            let candidate = g
                .pieces
                .iter()
                .filter(|&(&idx, _)| !reader_positions.contains(&idx))
                .max_by_key(|&(&idx, cp)| {
                    let in_any_forward = reader_positions
                        .iter()
                        .any(|&rp| idx > rp && idx <= rp.saturating_add(eff_window));
                    let is_pinned = !reader_positions.is_empty() && g.pinned_pieces.contains(&idx);
                    let behind_all =
                        !reader_positions.is_empty() && reader_positions.iter().all(|&rp| idx < rp);
                    let dist = reader_positions
                        .iter()
                        .map(|&rp| idx.abs_diff(rp))
                        .min()
                        .unwrap_or(1_000_000);
                    let age = g.touch_seq.saturating_sub(cp.last_touch_seq);
                    (!in_any_forward, !is_pinned, behind_all, dist, age)
                })
                .map(|(&idx, _)| idx)
                .or_else(|| {
                    if target_bytes == 0 || reader_positions.is_empty() {
                        g.pieces
                            .iter()
                            .min_by_key(|(_, cp)| cp.last_touch_seq)
                            .map(|(&idx, _)| idx)
                    } else {
                        None
                    }
                });

            let Some(evict_idx) = candidate else {
                break;
            };
            if let Some(removed) = g.pieces.remove(&evict_idx) {
                g.cached_bytes = g.cached_bytes.saturating_sub(removed.data.len());
                if target_bytes > 0
                    && let Ok(vec) = Arc::try_unwrap(removed.data)
                {
                    pool.release(vec);
                }
            } else {
                break;
            }
        }

        // If still above target (e.g. tight MemAvailable or inactive torrent dropped to 0),
        // evict non-reader in-flight piece buffers farthest from active readers.
        while g
            .cached_bytes
            .saturating_add(g.in_flight_bytes)
            .saturating_add(g.checking_bytes)
            > target_bytes
            && !g.in_flight_pieces.is_empty()
        {
            let victim = g
                .in_flight_pieces
                .iter()
                .filter(|&(&idx, _)| target_bytes == 0 || !reader_positions.contains(&idx))
                .max_by_key(|&(&idx, st)| {
                    let dist = reader_positions
                        .iter()
                        .map(|&rp| idx.abs_diff(rp))
                        .min()
                        .unwrap_or(1_000_000);
                    (dist, st.remaining_blocks())
                })
                .map(|(&idx, _)| idx);
            let Some(v_idx) = victim else {
                break;
            };
            if let Some(removed) = g.in_flight_pieces.remove(&v_idx) {
                g.in_flight_bytes = g.in_flight_bytes.saturating_sub(removed.buf.len());
                if target_bytes > 0 {
                    pool.release(removed.buf);
                }
            } else {
                break;
            }
        }

        // If still above target, cancel non-reader checking pieces farthest from active readers;
        // their background verification tasks observe the removed token and discard the buffer.
        while g
            .cached_bytes
            .saturating_add(g.in_flight_bytes)
            .saturating_add(g.checking_bytes)
            > target_bytes
            && !g.checking_pieces.is_empty()
        {
            let victim = if reader_positions.is_empty() && target_bytes == 0 {
                g.checking_pieces.keys().next().copied()
            } else {
                g.checking_pieces
                    .keys()
                    .copied()
                    .filter(|idx| target_bytes == 0 || !reader_positions.contains(idx))
                    .max_by_key(|&idx| {
                        reader_positions
                            .iter()
                            .map(|&rp| idx.abs_diff(rp))
                            .min()
                            .unwrap_or(1_000_000)
                    })
            };
            let Some(v_idx) = victim else {
                break;
            };
            if let Some(removed) = g.checking_pieces.remove(&v_idx) {
                g.checking_bytes = g.checking_bytes.saturating_sub(removed.data.len());
            } else {
                break;
            }
        }

        if target_bytes == 0
            || g.cached_bytes
                .saturating_add(g.in_flight_bytes)
                .saturating_add(g.checking_bytes)
                .saturating_add(pool.pooled_bytes())
                > max_total_with_pool
        {
            pool.clear();
        }
    }

    /// Pick the highest-priority missing piece that the peer has in its bitfield.
    pub fn pick_next_piece(&self, peer_has: &[bool]) -> Option<usize> {
        let total = self.meta.piece_hashes.len();
        if total == 0 || self.is_closed() {
            return None;
        }
        let piece_len = self.meta.piece_length.max(1);
        let now = Instant::now();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Self::park_idle_readers_locked(&mut g, now);

        let is_eligible = |idx: usize, g: &StorageInner| -> bool {
            idx < total
                && peer_has.get(idx).copied().unwrap_or(false)
                && !g.pieces.contains_key(&idx)
                && !g.checking_pieces.contains_key(&idx)
                && !g.legacy_in_flight.contains(&idx)
                && !g.in_flight_pieces.contains_key(&idx)
        };

        // 1. Exact pieces currently waited on by active HTTP Range readers.
        let mut reader_pieces: Vec<usize> = g
            .active_readers
            .values()
            .filter(|e| Self::is_reader_active(e, now))
            .map(|e| e.piece_idx)
            .collect();
        reader_pieces.sort_unstable();
        reader_pieces.dedup();
        for &rp in &reader_pieces {
            if is_eligible(rp, &g) {
                g.legacy_in_flight.insert(rp);
                return Some(rp);
            }
        }

        // 2. Pinned head and tail pieces (MKV cues / MP4 moov atom), fetched at most once
        // in the background so small RAM caches never enter a pin-evict-redownload loop.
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
                    g.legacy_in_flight.insert(pp);
                    return Some(pp);
                }
            }
        }

        // 3. Interleaved readahead window ahead of active readers.
        let max_window = cache_piece_cap.saturating_sub(1).max(1);
        let window = g.readahead_pieces.min(max_window);
        for d in 1..=window {
            for &rp in &reader_pieces {
                if let Some(idx) = rp.checked_add(d)
                    && is_eligible(idx, &g)
                {
                    g.legacy_in_flight.insert(idx);
                    return Some(idx);
                }
            }
        }

        // 4. Fallback sequential preload from start if cache still has room (<75% full).
        if reader_pieces.is_empty() && g.cached_bytes < (g.max_cache_bytes * 3 / 4) {
            for idx in 0..total.min(window.max(4)) {
                if is_eligible(idx, &g) {
                    g.legacy_in_flight.insert(idx);
                    return Some(idx);
                }
            }
        }

        None
    }

    pub fn copy_piece_slice_into(
        &self,
        piece_idx: usize,
        offset: usize,
        len: usize,
        out: &mut Vec<u8>,
    ) -> bool {
        let disk_dir = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(cp) = g.pieces.get(&piece_idx) {
                let Some(end) = offset.checked_add(len) else {
                    return false;
                };
                let Some(slice) = cp.data.get(offset..end) else {
                    return false;
                };
                out.extend_from_slice(slice);
                let seq = g.touch_seq.wrapping_add(1);
                g.touch_seq = seq;
                if let Some(cp_mut) = g.pieces.get_mut(&piece_idx) {
                    cp_mut.last_touch_seq = seq;
                }
                return true;
            }
            if g.responsive_mode && !g.dirty_disabled_pieces.contains(&piece_idx) {
                let Some(end) = offset.checked_add(len) else {
                    return false;
                };
                if let Some(entry) = g.checking_pieces.get(&piece_idx)
                    && entry.allow_dirty
                    && let Some(slice) = entry.data.get(offset..end)
                {
                    out.extend_from_slice(slice);
                    return true;
                }
                if let Some(st) = g.in_flight_pieces.get(&piece_idx)
                    && st.has_contiguous_range(offset, len)
                    && let Some(slice) = st.buf.get(offset..end)
                {
                    out.extend_from_slice(slice);
                    return true;
                }
            }
            g.disk_dir.clone()
        };
        if let Some(dir) = disk_dir {
            let p = dir.join(format!("p_{piece_idx}.bin"));
            if let Ok(raw) = std::fs::read(p)
                && let Some(end) = offset.checked_add(len)
                && let Some(slice) = raw.get(offset..end)
            {
                out.extend_from_slice(slice);
                return true;
            }
        }
        false
    }

    pub fn try_get_piece_slice(
        &self,
        piece_idx: usize,
        offset: usize,
        len: usize,
    ) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        if self.copy_piece_slice_into(piece_idx, offset, len, &mut out) {
            Some(out)
        } else {
            None
        }
    }

    /// Wait for a piece to arrive and append its slice directly into `out`.
    pub async fn read_piece_slice_into_blocking(
        self: &Arc<Self>,
        lease: &ReaderLease,
        piece_idx: usize,
        offset: usize,
        len: usize,
        out: &mut Vec<u8>,
        timeout: Duration,
    ) -> anyhow::Result<usize> {
        lease.set_position(piece_idx);
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let wait_fut = self.piece_ready.notified();
            tokio::pin!(wait_fut);
            wait_fut.as_mut().enable();
            let before = out.len();
            if self.copy_piece_slice_into(piece_idx, offset, len, out) {
                return Ok(out.len() - before);
            }
            if self.is_closed() {
                anyhow::bail!("torrent stream closed");
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                anyhow::bail!("timed out waiting for piece {piece_idx}");
            }
            let wait_for = reader_wait_slice(deadline - now);
            let _ = tokio::time::timeout(wait_for, wait_fut).await;
            lease.touch();
        }
    }

    /// Wait for a piece to arrive (updating active reader cursor so scheduler prioritizes it).
    pub async fn read_piece_slice_blocking(
        self: &Arc<Self>,
        lease: &ReaderLease,
        piece_idx: usize,
        offset: usize,
        len: usize,
        timeout: Duration,
    ) -> anyhow::Result<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        self.read_piece_slice_into_blocking(lease, piece_idx, offset, len, &mut out, timeout)
            .await?;
        Ok(out)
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

fn reader_wait_slice(remaining: Duration) -> Duration {
    remaining.min(READER_IDLE_PARK_AFTER / 2)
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
        let storage = PieceStorage::new(meta, 3 * 64 * 1024, 3, None);
        let all_have = vec![true; 10];

        let _lease = storage.register_reader(5);
        assert_eq!(storage.pick_next_piece(&all_have), Some(5));
        storage
            .store_verified_piece(5, raw_pieces[5].clone())
            .unwrap();

        assert_eq!(storage.pick_next_piece(&all_have), Some(0));
        storage
            .store_verified_piece(0, raw_pieces[0].clone())
            .unwrap();
        assert_eq!(storage.pick_next_piece(&all_have), Some(1));
        storage
            .store_verified_piece(1, raw_pieces[1].clone())
            .unwrap();

        storage
            .store_verified_piece(8, raw_pieces[8].clone())
            .unwrap();
        assert!(storage.cached_bytes() <= 3 * 64 * 1024);
        assert!(
            storage.has_piece(5),
            "active reader piece 5 must stay cached"
        );

        let bad = vec![0xff; 64 * 1024];
        assert!(storage.store_verified_piece(2, bad).is_err());
        assert!(!storage.has_piece(2));
    }

    #[test]
    fn small_cache_with_large_pieces_advances_readahead_without_pin_thrashing() {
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

    #[test]
    fn close_and_clear_ram_cache_immediately_free_all_bytes() {
        let (meta, raw_pieces) = make_test_meta(6, 64 * 1024);
        let storage = PieceStorage::new(meta, 512 * 1024, 4, None);
        let all_have = vec![true; 6];
        storage
            .store_verified_piece(0, raw_pieces[0].clone())
            .unwrap();
        storage
            .store_verified_piece(1, raw_pieces[1].clone())
            .unwrap();
        let p1 = storage.alloc_peer_token();
        let reqs = storage.claim_blocks_for_peer(p1, &all_have, 2);
        assert!(!reqs.is_empty());
        assert!(storage.cached_bytes() >= 128 * 1024);
        assert!(storage.in_flight_bytes() >= 64 * 1024);

        storage.close();
        assert_eq!(storage.cached_bytes(), 0);
        assert_eq!(storage.in_flight_bytes(), 0);
        assert_eq!(storage.ram_usage_bytes(), 0);
    }

    #[test]
    fn global_budget_evicts_inactive_torrent_first_and_prevents_oom() {
        let budget = 256 * 1024; // 4 pieces of 64 KiB total across ALL torrents
        let registry = GlobalCacheRegistry::new(budget);
        let (meta_a, pieces_a) = make_test_meta(6, 64 * 1024);
        let (meta_b, pieces_b) = make_test_meta(6, 64 * 1024);
        let st_a = PieceStorage::new_with_registry(meta_a, budget, 4, None, Arc::clone(&registry));
        let st_b = PieceStorage::new_with_registry(meta_b, budget, 4, None, Arc::clone(&registry));

        // Torrent A fills all 4 pieces, then becomes inactive (no active readers).
        for (i, piece) in pieces_a.iter().enumerate().take(4) {
            st_a.store_verified_piece(i, piece.clone()).unwrap();
        }
        assert_eq!(st_a.cached_bytes(), budget);

        // Torrent B becomes active and caches 3 pieces: inactive Torrent A must be evicted first
        // so total RAM across BOTH torrents never exceeds `budget`.
        let _lease_b = st_b.register_reader(0);
        for (i, piece) in pieces_b.iter().enumerate().take(3) {
            st_b.store_verified_piece(i, piece.clone()).unwrap();
        }
        assert!(
            registry.total_ram_usage_bytes() <= budget,
            "global RAM {} exceeded budget {budget}",
            registry.total_ram_usage_bytes()
        );
        assert_eq!(
            st_a.cached_bytes(),
            0,
            "inactive torrent A must release its RAM cache first"
        );
        assert_eq!(st_b.cached_bytes(), 3 * 64 * 1024);
    }

    #[test]
    fn meminfo_pressure_guard_clamps_global_budget_on_256mb_router() {
        let raw = "MemTotal:         262144 kB\nMemFree:           12000 kB\nMemAvailable:      70000 kB\n";
        let (tot, avail) = parse_linux_meminfo(raw).unwrap();
        assert_eq!(tot, 262_144);
        assert_eq!(avail, 70_000);

        // 256 MiB router with 64 MiB configured cache and 70 MiB MemAvailable + 0 MiB used:
        // OS reserve is 64 MiB (25% of 256 MiB), so safe headroom is ~4.3 MiB, NOT 64 MiB!
        let eff = effective_global_budget_bytes(64 * 1024 * 1024, Some(tot), Some(avail), 0);
        assert!(
            eff <= 8 * 1024 * 1024,
            "budget must shrink under memory pressure, got {eff}"
        );

        // Emergency low memory (< 16 MiB available) clamps to 4 MiB floor.
        let emergency = effective_global_budget_bytes(
            64 * 1024 * 1024,
            Some(tot),
            Some(6_800),
            120 * 1024 * 1024,
        );
        assert_eq!(emergency, 4 * 1024 * 1024);
    }

    #[test]
    fn cooperative_block_assembly_shares_piece_and_preserves_progress_on_choke() {
        let piece_len = 64 * 1024; // 4 blocks of 16 KiB
        let (meta, raw_pieces) = make_test_meta(4, piece_len);
        let storage = PieceStorage::new(meta, 4 * piece_len, 2, None);
        let all_have = vec![true; 4];
        let _lease = storage.register_reader(2);

        let peer1 = storage.alloc_peer_token();
        let peer2 = storage.alloc_peer_token();

        // Peer 1 claims 2 blocks of piece 2, Peer 2 claims the other 2 blocks of the SAME piece 2!
        let reqs1 = storage.claim_blocks_for_peer(peer1, &all_have, 2);
        let reqs2 = storage.claim_blocks_for_peer(peer2, &all_have, 2);
        assert_eq!(reqs1.len(), 2);
        assert_eq!(reqs2.len(), 2);
        assert!(reqs1.iter().all(|r| r.piece_idx == 2));
        assert!(reqs2.iter().all(|r| r.piece_idx == 2));
        assert_eq!(
            storage.in_flight_bytes(),
            piece_len,
            "both peers must share ONE single in-flight piece buffer in RAM"
        );

        // Peer 1 delivers block 0, then gets CHOKED before delivering block 1.
        let r0 = reqs1[0];
        assert_eq!(
            storage.submit_block(
                peer1,
                r0.piece_idx,
                r0.begin,
                &raw_pieces[2][r0.begin..r0.begin + r0.len]
            ),
            BlockSubmitOutcome::Accepted
        );
        storage.release_peer_blocks(peer1);

        // Peer 2 delivers its 2 blocks and then takes over ONLY peer 1's unfinished block 1!
        for r in &reqs2 {
            assert_eq!(
                storage.submit_block(
                    peer2,
                    r.piece_idx,
                    r.begin,
                    &raw_pieces[2][r.begin..r.begin + r.len]
                ),
                BlockSubmitOutcome::Accepted
            );
        }
        let takeover = storage.claim_blocks_for_peer(peer2, &all_have, 1);
        assert_eq!(
            takeover.len(),
            1,
            "only the 1 unfinished block from choked peer1 should be re-requested"
        );
        assert_eq!(takeover[0].piece_idx, 2);
        let last = takeover[0];
        assert_eq!(
            storage.submit_block(
                peer2,
                last.piece_idx,
                last.begin,
                &raw_pieces[2][last.begin..last.begin + last.len]
            ),
            BlockSubmitOutcome::PieceCompleted
        );
        assert!(storage.has_piece(2));
        assert_eq!(storage.in_flight_bytes(), 0);
    }

    #[test]
    fn multi_reader_scheduling_interleaves_both_clients_fairly() {
        let piece_len = 32 * 1024;
        let (meta, raw_pieces) = make_test_meta(20, piece_len);
        let storage = PieceStorage::new(meta, 12 * piece_len, 4, None);
        let all_have = vec![true; 20];

        // Device 1 at piece 3, Device 2 at piece 14.
        let _r1 = storage.register_reader(3);
        let _r2 = storage.register_reader(14);
        storage
            .store_verified_piece(3, raw_pieces[3].clone())
            .unwrap();
        storage
            .store_verified_piece(14, raw_pieces[14].clone())
            .unwrap();

        let p1 = storage.alloc_peer_token();
        // Next claimed blocks must include BOTH piece 4 (Device 1) and piece 15 (Device 2),
        // not exhaust all of Device 1's 4-piece window first.
        let reqs = storage.claim_blocks_for_peer(p1, &all_have, 4);
        let pieces: HashSet<usize> = reqs.iter().map(|r| r.piece_idx).collect();
        assert!(
            pieces.contains(&4) && pieces.contains(&15),
            "expected interleaved pieces 4 and 15 for 2 devices, got {pieces:?}"
        );
    }

    #[test]
    fn buffer_pool_reuses_and_respects_clear_and_limits() {
        let piece_len = 64 * 1024;
        let pool = PieceBufferPool::new(piece_len, 2);

        // Acquire/release reuses the exact same heap allocation (`as_ptr` match).
        let mut b1 = pool.acquire();
        assert_eq!(b1.len(), piece_len);
        b1[0] = 0xAA;
        let ptr1 = b1.as_ptr();
        pool.release(b1);
        assert_eq!(pool.free_len(), 1);
        assert_eq!(pool.pooled_bytes(), piece_len);

        let b2 = pool.acquire();
        assert_eq!(b2.len(), piece_len);
        assert_eq!(b2.as_ptr(), ptr1);
        assert_eq!(pool.free_len(), 0);
        pool.release(b2);

        // Shorter last piece must not pollute the main `piece_len` pool.
        let short = vec![0u8; piece_len / 2];
        pool.release(short);
        assert_eq!(pool.free_len(), 1);

        // Respects max_pooled cap and set_max_pooled shrinking.
        let extra1 = vec![0u8; piece_len];
        let extra2 = vec![0u8; piece_len];
        pool.release(extra1);
        pool.release(extra2);
        assert_eq!(pool.free_len(), 2);
        pool.set_max_pooled(1);
        assert_eq!(pool.free_len(), 1);
        pool.clear();
        assert_eq!(pool.free_len(), 0);
        assert_eq!(pool.pooled_bytes(), 0);

        // PieceStorage integration: set_limits shrinks max_pooled, clear_ram_cache & evict_to_target(0)
        // empty the pool, and Arc::try_unwrap releases replaced/evicted buffers only when no external Arc lives.
        let (meta, raw_pieces) = make_test_meta(4, piece_len);
        let storage = PieceStorage::new(meta, 8 * piece_len, 2, None);

        // Replace piece 0 with no external Arc held -> old buffer returns to pool.
        storage
            .store_verified_piece(0, raw_pieces[0].clone())
            .unwrap();
        assert_eq!(storage.pool.free_len(), 0);
        storage
            .store_verified_piece(0, raw_pieces[0].clone())
            .unwrap();
        assert_eq!(storage.pool.free_len(), 1);

        // Hold an external Arc clone -> replacing piece 0 skips returning to pool.
        let held: Arc<Vec<u8>> = storage.try_get_verified_piece_bytes(0).unwrap();
        storage
            .store_verified_piece(0, raw_pieces[0].clone())
            .unwrap();
        assert_eq!(
            storage.pool.free_len(),
            1,
            "held Arc clone must prevent returning buffer to pool"
        );
        drop(held);

        // clear_ram_cache empties both cached bytes and pooled buffers.
        assert!(storage.clear_ram_cache() > 0);
        assert_eq!(storage.pool.free_len(), 0);
        assert_eq!(storage.ram_usage_bytes(), 0);

        // set_limits shrinks max_pooled (2 * piece_len -> max_pooled = 1).
        storage.set_limits(8 * piece_len, 2);
        storage.pool.release(vec![0u8; piece_len]);
        storage.pool.release(vec![0u8; piece_len]);
        assert_eq!(storage.pool.free_len(), 2);
        storage.set_limits(2 * piece_len, 2);
        assert_eq!(storage.pool.free_len(), 1);

        // evict_to_target(0) empties the pool completely.
        assert!(storage.evict_to_target(0) > 0);
        assert_eq!(storage.pool.free_len(), 0);
        assert_eq!(storage.ram_usage_bytes(), 0);
    }

    #[test]
    fn global_cache_eviction_clears_pooled_buffers_under_tight_cap() {
        let piece_len = 64 * 1024;
        let budget = 8 * piece_len; // max_pooled = (8 / 4) = 2
        let registry = GlobalCacheRegistry::new(budget);
        let (meta_a, pieces_a) = make_test_meta(8, piece_len);
        let (meta_b, pieces_b) = make_test_meta(8, piece_len);
        let st_a = PieceStorage::new_with_registry(meta_a, budget, 4, None, Arc::clone(&registry));
        let st_b = PieceStorage::new_with_registry(meta_b, budget, 4, None, Arc::clone(&registry));

        // Torrent A caches 6 pieces and holds 2 free buffers in its pool (total 8 * piece_len == budget).
        for (i, piece) in pieces_a.iter().enumerate().take(6) {
            st_a.store_verified_piece(i, piece.clone()).unwrap();
        }
        st_a.pool.release(vec![0u8; piece_len]);
        st_a.pool.release(vec![0u8; piece_len]);
        assert_eq!(st_a.pool.free_len(), 2);
        assert_eq!(st_a.ram_usage_bytes(), budget);

        // Tight evict_to_target on Torrent A drops free pooled buffers first without exceeding target.
        let _ = st_a.evict_to_target(6 * piece_len);
        assert_eq!(st_a.pool.free_len(), 0);
        assert!(st_a.ram_usage_bytes() <= 6 * piece_len);

        // Torrent A re-pools 2 buffers, then active Torrent B needs 5 pieces under GlobalCacheRegistry:
        // inactive Torrent A's cached + pooled buffers must be evicted so global RAM stays <= budget.
        st_a.pool.release(vec![0u8; piece_len]);
        st_a.pool.release(vec![0u8; piece_len]);
        assert_eq!(st_a.pool.free_len(), 2);
        let _lease_b = st_b.register_reader(0);
        for (i, piece) in pieces_b.iter().enumerate().take(5) {
            st_b.store_verified_piece(i, piece.clone()).unwrap();
        }
        assert!(
            registry.total_ram_usage_bytes() <= budget,
            "global RAM {} exceeded budget {budget}",
            registry.total_ram_usage_bytes()
        );
        assert_eq!(st_a.pool.free_len(), 0);
        assert_eq!(st_a.ram_usage_bytes(), 0);
    }

    #[cfg(feature = "standalone")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dirty_prefix_serves_contiguous_blocks_before_piece_completes() {
        let piece_len = 256 * 1024; // 16 blocks of 16 KiB
        let (meta, raw_pieces) = make_test_meta(2, piece_len);
        let storage = PieceStorage::new(Arc::clone(&meta), 4 * piece_len, 2, None);
        storage.set_responsive_mode(true);
        let all_have = vec![true; 2];

        let lease = storage.register_reader(0);
        let p1 = storage.alloc_peer_token();
        let reqs = storage.claim_blocks_for_peer(p1, &all_have, 16);
        assert_eq!(reqs.len(), 16);

        // Deliver blocks 0 and 1 (32 KiB) only.
        for b in [0usize, 1] {
            let r = reqs[b];
            assert_eq!(
                storage.submit_block(
                    p1,
                    r.piece_idx,
                    r.begin,
                    &raw_pieces[0][r.begin..r.begin + r.len]
                ),
                BlockSubmitOutcome::Accepted
            );
        }
        assert!(!storage.has_piece(0));

        // Contiguous prefix 0..32 KiB must return immediately before blocks 2..15 arrive.
        let mut out = Vec::with_capacity(32 * 1024);
        let n = storage
            .read_piece_slice_into_blocking(
                &lease,
                0,
                0,
                32 * 1024,
                &mut out,
                Duration::from_millis(200),
            )
            .await
            .expect("dirty prefix 0..32 KiB should be served immediately");
        assert_eq!(n, 32 * 1024);
        assert_eq!(out, raw_pieces[0][..32 * 1024]);

        // Submit block 3 (leaving gap at block 2): 0..64 KiB must NOT be satisfied.
        let r3 = reqs[3];
        assert_eq!(
            storage.submit_block(
                p1,
                r3.piece_idx,
                r3.begin,
                &raw_pieces[0][r3.begin..r3.begin + r3.len]
            ),
            BlockSubmitOutcome::Accepted
        );
        assert!(storage.try_get_piece_slice(0, 0, 64 * 1024).is_none());
        let mut gap_out = Vec::new();
        assert!(
            storage
                .read_piece_slice_into_blocking(
                    &lease,
                    0,
                    0,
                    64 * 1024,
                    &mut gap_out,
                    Duration::from_millis(60)
                )
                .await
                .is_err(),
            "range with missing block 2 must not return dirty data"
        );

        // Waking reader when gap block 2 arrives.
        let st_reader = Arc::clone(&storage);
        let lease_wait = storage.register_reader(0);
        let waiter = tokio::spawn(async move {
            let mut buf = Vec::new();
            let n = st_reader
                .read_piece_slice_into_blocking(
                    &lease_wait,
                    0,
                    0,
                    64 * 1024,
                    &mut buf,
                    Duration::from_millis(500),
                )
                .await?;
            Ok::<(usize, Vec<u8>), anyhow::Error>((n, buf))
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        let r2 = reqs[2];
        assert_eq!(
            storage.submit_block(
                p1,
                r2.piece_idx,
                r2.begin,
                &raw_pieces[0][r2.begin..r2.begin + r2.len]
            ),
            BlockSubmitOutcome::Accepted
        );
        let (wn, wbuf) = waiter
            .await
            .unwrap()
            .expect("waiter should wake on block 2");
        assert_eq!(wn, 64 * 1024);
        assert_eq!(wbuf, raw_pieces[0][..64 * 1024]);

        // With responsive_mode = false, reading 0..32 KiB waits until full piece verification.
        let storage_off = PieceStorage::new(meta, 4 * piece_len, 2, None);
        storage_off.set_responsive_mode(false);
        let lease_off = storage_off.register_reader(0);
        let p2 = storage_off.alloc_peer_token();
        let reqs_off = storage_off.claim_blocks_for_peer(p2, &all_have, 16);
        for b in [0usize, 1] {
            let r = reqs_off[b];
            assert_eq!(
                storage_off.submit_block(
                    p2,
                    r.piece_idx,
                    r.begin,
                    &raw_pieces[0][r.begin..r.begin + r.len]
                ),
                BlockSubmitOutcome::Accepted
            );
        }
        let mut off_buf = Vec::new();
        assert!(
            storage_off
                .read_piece_slice_into_blocking(
                    &lease_off,
                    0,
                    0,
                    32 * 1024,
                    &mut off_buf,
                    Duration::from_millis(80)
                )
                .await
                .is_err(),
            "responsive_mode=false must not serve partial blocks before SHA-1"
        );
        for r in &reqs_off[2..] {
            let _ = storage_off.submit_block(
                p2,
                r.piece_idx,
                r.begin,
                &raw_pieces[0][r.begin..r.begin + r.len],
            );
        }
        let n = storage_off
            .read_piece_slice_into_blocking(
                &lease_off,
                0,
                0,
                32 * 1024,
                &mut off_buf,
                Duration::from_millis(500),
            )
            .await
            .expect("verified piece must serve after completion");
        assert_eq!(n, 32 * 1024);
        assert_eq!(off_buf, raw_pieces[0][..32 * 1024]);
    }

    #[cfg(feature = "standalone")]
    fn sha1_sem_test_lock() -> &'static tokio::sync::RwLock<()> {
        static LOCK: OnceLock<tokio::sync::RwLock<()>> = OnceLock::new();
        LOCK.get_or_init(|| tokio::sync::RwLock::new(()))
    }

    #[cfg(feature = "standalone")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn async_sha1_offloads_large_piece_and_tracks_checking_state() {
        let _test_guard = sha1_sem_test_lock().write().await;
        let permits = sha1_semaphore()
            .acquire_many_owned(2)
            .await
            .expect("should acquire both SHA-1 semaphore permits");

        let piece_len = 1024 * 1024; // 1 MiB >= 512 KiB
        let (meta, raw_pieces) = make_test_meta(2, piece_len);
        let storage = PieceStorage::new(meta, 4 * piece_len, 2, None);
        let all_have = vec![true; 2];
        let _lease = storage.register_reader(0);

        let p1 = storage.alloc_peer_token();
        let reqs = storage.claim_blocks_for_peer(p1, &all_have, 64);
        assert_eq!(reqs.len(), 64);
        for (i, r) in reqs.iter().enumerate() {
            let expected = if i + 1 == reqs.len() {
                BlockSubmitOutcome::PieceCompleted
            } else {
                BlockSubmitOutcome::Accepted
            };
            assert_eq!(
                storage.submit_block(
                    p1,
                    r.piece_idx,
                    r.begin,
                    &raw_pieces[0][r.begin..r.begin + r.len]
                ),
                expected
            );
        }

        // Deterministic mid-flight check while holding both global SHA1_SEM permits.
        assert_eq!(storage.checking_pieces_len(), 1);
        assert_eq!(storage.checking_bytes(), piece_len);
        assert_eq!(storage.ram_usage_bytes(), piece_len);
        assert!(!storage.has_piece(0));

        drop(permits);

        // Wait for background SHA-1 task to complete.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !storage.has_piece(0) || storage.checking_bytes() != 0 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for async SHA-1 verification"
            );
            tokio::select! {
                _ = storage.work_ready.notified() => {}
                _ = tokio::time::sleep(Duration::from_millis(5)) => {}
            }
        }

        assert_eq!(storage.checking_bytes(), 0);
        assert_eq!(storage.checking_pieces_len(), 0);
        assert!(storage.has_piece(0));
        assert_eq!(storage.cached_bytes(), piece_len);
        assert_eq!(storage.in_flight_bytes(), 0);
        assert_eq!(
            storage.pool.free_len(),
            0,
            "verified piece buffer moves into cache without leaking extra pool buffers"
        );
    }

    #[cfg(feature = "standalone")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bad_hash_clears_checking_records_contributors_and_disables_dirty_retry() {
        let _test_guard = sha1_sem_test_lock().read().await;
        let piece_len = 1024 * 1024; // 1 MiB >= 512 KiB
        let (meta, raw_pieces) = make_test_meta(2, piece_len);
        let storage = PieceStorage::new(meta, 4 * piece_len, 2, None);
        storage.set_responsive_mode(true);
        let all_have = vec![true; 2];
        let lease = storage.register_reader(0);

        let bad_notify = Arc::new(Notify::new());
        let bad_notify_cb = Arc::clone(&bad_notify);
        let cb_events = Arc::new(StdMutex::new(Vec::<(usize, Vec<usize>)>::new()));
        let cb_events_cb = Arc::clone(&cb_events);
        storage.set_on_bad_piece_contributors(Some(Arc::new(move |idx, peers| {
            cb_events_cb
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((idx, peers.to_vec()));
            bad_notify_cb.notify_waiters();
        })));

        // Claim all 64 blocks: block 0 assigned to peer 7 (corrupted), blocks 1..64 to peer 9 (valid).
        let reqs_p7 = storage.claim_blocks_for_peer(7, &all_have, 1);
        let reqs_p9 = storage.claim_blocks_for_peer(9, &all_have, 63);
        assert_eq!(reqs_p7.len(), 1);
        assert_eq!(reqs_p9.len(), 63);

        let mut corrupt_b0 =
            raw_pieces[0][reqs_p7[0].begin..reqs_p7[0].begin + reqs_p7[0].len].to_vec();
        corrupt_b0[0] ^= 0xFF;
        assert_eq!(
            storage.submit_block(7, reqs_p7[0].piece_idx, reqs_p7[0].begin, &corrupt_b0),
            BlockSubmitOutcome::Accepted
        );
        for (i, r) in reqs_p9.iter().enumerate() {
            let expected = if i + 1 == reqs_p9.len() {
                BlockSubmitOutcome::PieceCompleted
            } else {
                BlockSubmitOutcome::Accepted
            };
            assert_eq!(
                storage.submit_block(
                    9,
                    r.piece_idx,
                    r.begin,
                    &raw_pieces[0][r.begin..r.begin + r.len]
                ),
                expected
            );
        }

        // Wait for async SHA-1 failure callback.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let wait_fut = bad_notify.notified();
            tokio::pin!(wait_fut);
            wait_fut.as_mut().enable();
            if storage.checking_bytes() == 0 && storage.bad_hash_count(0) > 0 {
                break;
            }
            let now = tokio::time::Instant::now();
            assert!(now < deadline, "timed out waiting for bad hash handling");
            let _ = tokio::time::timeout(deadline - now, wait_fut).await;
        }

        assert_eq!(storage.checking_pieces_len(), 0);
        assert_eq!(storage.checking_bytes(), 0);
        assert!(!storage.has_piece(0));
        let bad_events = storage.take_bad_hash_contributors();
        assert_eq!(bad_events, vec![(0, vec![7, 9])]);
        let deadline_cb = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            let len = cb_events.lock().unwrap_or_else(|e| e.into_inner()).len();
            if len > 0 {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline_cb,
                "timed out waiting for bad piece callback payload"
            );
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        assert_eq!(
            *cb_events.lock().unwrap_or_else(|e| e.into_inner()),
            vec![(0, vec![7, 9])]
        );
        let max_pooled = PieceBufferPool::compute_max_pooled(4 * piece_len, piece_len);
        assert!(
            storage.pool.free_len() <= max_pooled,
            "pool free_len {} exceeded max_pooled {max_pooled}",
            storage.pool.free_len()
        );

        // Retry poisoned piece 0 with responsive_mode = true: partial prefix must NOT be served dirty.
        let retry_reqs = storage.claim_blocks_for_peer(9, &all_have, 64);
        assert_eq!(retry_reqs.len(), 64);
        for r in &retry_reqs[..2] {
            assert_eq!(
                storage.submit_block(
                    9,
                    r.piece_idx,
                    r.begin,
                    &raw_pieces[0][r.begin..r.begin + r.len]
                ),
                BlockSubmitOutcome::Accepted
            );
        }
        assert!(
            storage.try_get_piece_slice(0, 0, 32 * 1024).is_none(),
            "poisoned piece must not serve dirty prefix on retry"
        );
        let mut retry_out = Vec::new();
        assert!(
            storage
                .read_piece_slice_into_blocking(
                    &lease,
                    0,
                    0,
                    32 * 1024,
                    &mut retry_out,
                    Duration::from_millis(80)
                )
                .await
                .is_err(),
            "poisoned piece reader must wait until full valid SHA-1 passes"
        );

        // Complete valid retry and verify full read succeeds.
        for r in &retry_reqs[2..] {
            let _ = storage.submit_block(
                9,
                r.piece_idx,
                r.begin,
                &raw_pieces[0][r.begin..r.begin + r.len],
            );
        }
        let n = storage
            .read_piece_slice_into_blocking(
                &lease,
                0,
                0,
                32 * 1024,
                &mut retry_out,
                Duration::from_secs(5),
            )
            .await
            .expect("valid retry should eventually serve after SHA-1 passes");
        assert_eq!(n, 32 * 1024);
        assert_eq!(retry_out, raw_pieces[0][..32 * 1024]);
        assert_eq!(storage.checking_bytes(), 0);
        assert!(storage.pool.free_len() <= max_pooled);
    }

    #[cfg(feature = "standalone")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rapid_seeks_during_async_sha1_no_deadlock_or_pool_leak() {
        let _test_guard = sha1_sem_test_lock().read().await;
        let piece_len = 1024 * 1024; // 1 MiB >= 512 KiB
        let num_pieces = 12usize;
        let cap = 3 * piece_len;
        let (meta, raw_pieces) = make_test_meta(num_pieces, piece_len);
        let storage = PieceStorage::new(meta, cap, 2, None);
        storage.set_responsive_mode(true);
        let all_have = vec![true; num_pieces];

        let stop = Arc::new(AtomicBool::new(false));
        let st_feeder = Arc::clone(&storage);
        let stop_feeder = Arc::clone(&stop);
        let raw_feeder = raw_pieces.clone();
        let feeder = tokio::spawn(async move {
            let p1 = st_feeder.alloc_peer_token();
            let mut poisoned_once = HashSet::new();
            while !stop_feeder.load(Ordering::Relaxed) {
                let reqs = st_feeder.claim_blocks_for_peer(p1, &all_have, 16);
                let used = st_feeder.ram_usage_bytes();
                assert!(
                    used <= cap,
                    "ram_usage_bytes {used} exceeded cap {cap} during feeder claim"
                );
                if reqs.is_empty() {
                    tokio::select! {
                        _ = st_feeder.work_ready.notified() => {}
                        _ = tokio::time::sleep(Duration::from_millis(2)) => {}
                    }
                    continue;
                }
                for r in reqs {
                    let slice = &raw_feeder[r.piece_idx][r.begin..r.begin + r.len];
                    if r.piece_idx % 4 == 0
                        && r.begin + r.len == piece_len
                        && poisoned_once.insert(r.piece_idx)
                    {
                        let mut bad = slice.to_vec();
                        if let Some(last) = bad.last_mut() {
                            *last ^= 0xAA;
                        }
                        let _ = st_feeder.submit_block(p1, r.piece_idx, r.begin, &bad);
                    } else {
                        let _ = st_feeder.submit_block(p1, r.piece_idx, r.begin, slice);
                    }
                }
                let used_after = st_feeder.ram_usage_bytes();
                assert!(
                    used_after <= cap,
                    "ram_usage_bytes {used_after} exceeded cap {cap} during feeder submit"
                );
                tokio::task::yield_now().await;
            }
        });

        let seek_order = [
            0usize, 11, 4, 8, 2, 7, 1, 10, 5, 9, 3, 6, 0, 8, 4, 11, 2, 6, 9, 3,
        ];
        let mut seek_tasks = Vec::new();
        let sem = Arc::new(tokio::sync::Semaphore::new(2));
        for target_piece in seek_order {
            let st_c = Arc::clone(&storage);
            let raw_c = raw_pieces[target_piece].clone();
            let sem_c = Arc::clone(&sem);
            seek_tasks.push(tokio::spawn(async move {
                let _permit = sem_c.acquire().await.unwrap();
                let lease = st_c.register_reader(target_piece);
                let mut buf = Vec::with_capacity(64 * 1024);
                let n = st_c
                    .read_piece_slice_into_blocking(
                        &lease,
                        target_piece,
                        0,
                        64 * 1024,
                        &mut buf,
                        Duration::from_secs(5),
                    )
                    .await
                    .expect("seek read must complete without deadlock");
                assert_eq!(n, 64 * 1024);
                assert_eq!(buf, raw_c[..64 * 1024]);
                let used = st_c.ram_usage_bytes();
                assert!(
                    used <= cap,
                    "ram_usage_bytes {used} exceeded cap {cap} during concurrent seek"
                );
            }));
        }

        tokio::time::timeout(Duration::from_secs(15), async {
            for t in seek_tasks {
                t.await.unwrap();
            }
        })
        .await
        .expect("rapid seeks timed out (possible deadlock)");

        stop.store(true, Ordering::Relaxed);
        storage.work_ready.notify_waiters();
        feeder.await.unwrap();

        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while storage.checking_bytes() != 0 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "checking_bytes did not drain to 0"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }

        let max_pooled = PieceBufferPool::compute_max_pooled(cap, piece_len);
        assert_eq!(storage.checking_bytes(), 0);
        assert_eq!(storage.checking_pieces_len(), 0);
        assert!(
            storage.ram_usage_bytes() <= cap,
            "ram_usage_bytes {} exceeded cap {cap}",
            storage.ram_usage_bytes()
        );
        assert!(
            storage.pool.free_len() <= max_pooled,
            "pool free_len {} exceeded max_pooled {max_pooled}",
            storage.pool.free_len()
        );

        storage.close();
        assert_eq!(storage.ram_usage_bytes(), 0);
        assert_eq!(storage.checking_bytes(), 0);
    }

    #[tokio::test]
    async fn urgent_block_steal_and_micro_hedge_queue_cancel_for_loser() {
        let piece_len = 64 * 1024; // 4 blocks of 16 KiB (<= ENDGAME_REMAINING_THRESHOLD)
        let (meta, raw_pieces) = make_test_meta(2, piece_len);
        let storage = PieceStorage::new(meta, 4 * piece_len, 2, None);
        let _lease = storage.register_reader(0);
        let all_have = vec![true; 2];

        let peer_a = storage.alloc_peer_token();
        let peer_b = storage.alloc_peer_token();

        // Peer A is primary owner for all 4 blocks of urgent piece 0.
        let reqs_a = storage.claim_blocks_for_peer(peer_a, &all_have, 4);
        assert_eq!(reqs_a.len(), 4);
        assert!(storage.take_cancels_for_peer(peer_a).is_empty());
        assert!(storage.take_cancels_for_peer(peer_b).is_empty());

        // Peer B (hedge winner) delivers block 0 while Peer A is still primary owner.
        let r0 = reqs_a[0];
        assert_eq!(
            storage.submit_block(
                peer_b,
                r0.piece_idx,
                r0.begin,
                &raw_pieces[0][r0.begin..r0.begin + r0.len]
            ),
            BlockSubmitOutcome::Accepted
        );
        assert_eq!(storage.take_cancels_for_peer(peer_a), vec![r0]);
        assert!(storage.take_cancels_for_peer(peer_a).is_empty());
        assert!(storage.take_cancels_for_peer(peer_b).is_empty());

        // Peer B delivers block 1, queueing a cancel for Peer A; release_peer_blocks purges it.
        let r1 = reqs_a[1];
        assert_eq!(
            storage.submit_block(
                peer_b,
                r1.piece_idx,
                r1.begin,
                &raw_pieces[0][r1.begin..r1.begin + r1.len]
            ),
            BlockSubmitOutcome::Accepted
        );
        storage.release_peer_blocks(peer_a);
        assert!(
            storage.take_cancels_for_peer(peer_a).is_empty(),
            "release_peer_blocks must purge pending cancels for disconnected peer"
        );

        // Re-claim remaining blocks (r2, r3) as Peer A, wait past ENDGAME_RACE_DELAY (250ms),
        // let Peer B micro-hedge them, then let Peer A win r2 -> Peer B gets Cancel!
        let reqs_a2 = storage.claim_blocks_for_peer(peer_a, &all_have, 2);
        assert_eq!(reqs_a2.len(), 2);
        tokio::time::sleep(Duration::from_millis(280)).await;
        let hedged_b = storage.claim_blocks_for_peer(peer_b, &all_have, 2);
        assert_eq!(hedged_b.len(), 2);

        let r2 = reqs_a2[0];
        assert_eq!(
            storage.submit_block(
                peer_a,
                r2.piece_idx,
                r2.begin,
                &raw_pieces[0][r2.begin..r2.begin + r2.len]
            ),
            BlockSubmitOutcome::Accepted
        );
        assert_eq!(storage.take_cancels_for_peer(peer_b), vec![r2]);
        assert!(storage.take_cancels_for_peer(peer_a).is_empty());
    }

    #[test]
    fn release_single_peer_block_frees_only_targeted_block() {
        let piece_len = 64 * 1024; // 4 blocks of 16 KiB
        let (meta, raw_pieces) = make_test_meta(1, piece_len);
        let storage = PieceStorage::new(meta, 4 * piece_len, 2, None);
        let _lease = storage.register_reader(0);
        let all_have = vec![true; 1];

        let peer_a = storage.alloc_peer_token();
        let peer_b = storage.alloc_peer_token();

        let reqs_a = storage.claim_blocks_for_peer(peer_a, &all_have, 2);
        let reqs_b = storage.claim_blocks_for_peer(peer_b, &all_have, 2);
        assert_eq!(reqs_a.len(), 2);
        assert_eq!(reqs_b.len(), 2);

        // RejectRequest for reqs_a[0] frees ONLY reqs_a[0]; reqs_a[1] and peer_b's blocks remain intact.
        assert!(storage.release_peer_block(peer_a, reqs_a[0].piece_idx, reqs_a[0].begin));
        assert!(!storage.release_peer_block(peer_a, reqs_b[0].piece_idx, reqs_b[0].begin));

        let reclaimed_b = storage.claim_blocks_for_peer(peer_b, &all_have, 4);
        assert_eq!(reclaimed_b, vec![reqs_a[0]]);

        for r in reqs_b.iter().chain(reclaimed_b.iter()) {
            assert_eq!(
                storage.submit_block(
                    peer_b,
                    r.piece_idx,
                    r.begin,
                    &raw_pieces[0][r.begin..r.begin + r.len]
                ),
                BlockSubmitOutcome::Accepted
            );
        }
        assert_eq!(
            storage.submit_block(
                peer_a,
                reqs_a[1].piece_idx,
                reqs_a[1].begin,
                &raw_pieces[0][reqs_a[1].begin..reqs_a[1].begin + reqs_a[1].len]
            ),
            BlockSubmitOutcome::PieceCompleted
        );
        assert!(storage.has_piece(0));
    }

    #[tokio::test]
    async fn idle_reader_parks_after_15s_and_unparks_on_read() {
        let piece_len = 64 * 1024;
        let (meta, raw_pieces) = make_test_meta(6, piece_len);
        let storage = PieceStorage::new(meta, 4 * piece_len, 2, None);
        let all_have = vec![true; 6];

        let lease = storage.register_reader(0);
        assert_eq!(storage.active_reader_count(), 1);
        assert_eq!(storage.active_unparked_reader_count(), 1);
        assert_eq!(storage.is_reader_parked(lease.reader_id()), Some(false));

        // Fill cache with all 4 pinned pieces (0, 4, 5, 1 -> 100% full; piece 0 is oldest).
        for idx in [0usize, 4, 5, 1] {
            storage
                .store_verified_piece(idx, raw_pieces[idx].clone())
                .unwrap();
        }
        // While reader at 0 is active, evicting down to 3 pieces preserves piece 0.
        let _ = storage.evict_to_target(3 * piece_len);
        assert!(storage.has_piece(0));

        // Advance last_read_at by 16s past READER_IDLE_PARK_AFTER and park idle readers.
        let base = Instant::now();
        storage.set_reader_last_read_for_test(lease.reader_id(), base);
        storage.park_idle_readers_at(base + READER_IDLE_PARK_AFTER + Duration::from_secs(1));

        assert_eq!(storage.is_reader_parked(lease.reader_id()), Some(true));
        assert!(lease.is_parked());
        assert_eq!(storage.active_unparked_reader_count(), 0);
        assert_eq!(storage.active_reader_count(), 0);

        // Refill piece 5 so cache is 4/4, then evict down to 3/4 (75%, no fallback preload).
        storage
            .store_verified_piece(5, raw_pieces[5].clone())
            .unwrap();
        let _ = storage.evict_to_target(3 * piece_len);
        assert!(
            !storage.has_piece(0),
            "parked reader must not block eviction of piece 0"
        );

        // Scheduler stops prioritizing piece 0 while reader is parked.
        assert!(!storage.has_pending_reader_work(&all_have));
        assert_eq!(storage.pick_next_piece(&all_have), None);
        let p1 = storage.alloc_peer_token();
        assert!(storage.claim_blocks_for_peer(p1, &all_have, 4).is_empty());

        // Calling lease.set_position(0) unparks the reader and wakes work_ready.
        let work_fut = storage.work_ready.notified();
        tokio::pin!(work_fut);
        work_fut.as_mut().enable();
        lease.set_position(0);

        tokio::time::timeout(Duration::from_millis(50), work_fut)
            .await
            .expect("unparking reader must wake work_ready");
        assert!(!lease.is_parked());
        assert_eq!(storage.active_reader_count(), 1);
        assert!(storage.has_pending_reader_work(&all_have));
        assert_eq!(storage.pick_next_piece(&all_have), Some(0));
    }

    #[tokio::test]
    async fn waiting_reader_is_not_parked_during_slow_piece_wait() {
        let piece_len = 64 * 1024;
        let (meta, raw_pieces) = make_test_meta(2, piece_len);
        let storage = PieceStorage::new(meta, 2 * piece_len, 1, None);
        let lease = Arc::new(storage.register_reader(0));

        assert_eq!(
            reader_wait_slice(Duration::from_secs(20)),
            READER_IDLE_PARK_AFTER / 2
        );
        assert_eq!(
            reader_wait_slice(Duration::from_secs(3)),
            Duration::from_secs(3)
        );

        let base = Instant::now();
        let st_wait = Arc::clone(&storage);
        let lease_wait = Arc::clone(&lease);
        let reader_task = tokio::spawn(async move {
            let mut out = Vec::new();
            st_wait
                .read_piece_slice_into_blocking(
                    &lease_wait,
                    0,
                    0,
                    piece_len,
                    &mut out,
                    Duration::from_secs(5),
                )
                .await
        });

        // Give the waiter task time to park on piece_ready.notified().
        tokio::time::sleep(Duration::from_millis(100)).await;
        storage.set_reader_last_read_for_test(lease.reader_id(), base);
        // Simulate a wakeup while piece 0 is still unavailable.
        storage.piece_ready.notify_waiters();
        tokio::time::sleep(Duration::from_millis(100)).await;

        // Wakeup must have refreshed last_read_at to >= base + 100ms via lease.touch(),
        // so checking at base + READER_IDLE_PARK_AFTER + 20ms must keep parked == false.
        storage.park_idle_readers_at(base + READER_IDLE_PARK_AFTER + Duration::from_millis(20));
        assert_eq!(storage.is_reader_parked(lease.reader_id()), Some(false));
        assert!(!lease.is_parked());

        storage
            .store_verified_piece(0, raw_pieces[0].clone())
            .unwrap();
        let n = reader_task.await.unwrap().unwrap();
        assert_eq!(n, piece_len);
        assert!(!lease.is_parked());
    }

    #[test]
    fn submit_block_rejects_truncated_block() {
        let tail_len = 5000usize;
        let piece_len = 2 * STREAM_BLOCK_SIZE + tail_len;
        let (meta, raw_pieces) = make_test_meta(2, piece_len);
        let storage = PieceStorage::new(meta, 2 * piece_len, 1, None);
        storage.set_responsive_mode(true);
        let all_have = vec![true; 2];
        let p1 = storage.alloc_peer_token();
        let reqs = storage.claim_blocks_for_peer(p1, &all_have, 3);
        assert_eq!(reqs.len(), 3);

        // Truncated and oversized non-final blocks must be rejected without exposing zeros.
        let short_b0 = &raw_pieces[0][..STREAM_BLOCK_SIZE - 1];
        assert_eq!(
            storage.submit_block(p1, 0, 0, short_b0),
            BlockSubmitOutcome::Invalid
        );
        assert!(
            storage
                .try_get_piece_slice(0, 0, STREAM_BLOCK_SIZE)
                .is_none()
        );

        let long_b0 = vec![1u8; STREAM_BLOCK_SIZE + 1];
        assert_eq!(
            storage.submit_block(p1, 0, 0, &long_b0),
            BlockSubmitOutcome::Invalid
        );

        // Exact non-final blocks are accepted.
        assert_eq!(
            storage.submit_block(p1, 0, 0, &raw_pieces[0][..STREAM_BLOCK_SIZE]),
            BlockSubmitOutcome::Accepted
        );
        assert_eq!(
            storage.submit_block(
                p1,
                0,
                STREAM_BLOCK_SIZE,
                &raw_pieces[0][STREAM_BLOCK_SIZE..2 * STREAM_BLOCK_SIZE]
            ),
            BlockSubmitOutcome::Accepted
        );

        // Truncated final block must also be rejected.
        let short_tail = &raw_pieces[0][2 * STREAM_BLOCK_SIZE..piece_len - 1];
        assert_eq!(
            storage.submit_block(p1, 0, 2 * STREAM_BLOCK_SIZE, short_tail),
            BlockSubmitOutcome::Invalid
        );
        assert!(!storage.has_piece(0));

        // Exact final block completes and verifies the piece.
        assert_eq!(
            storage.submit_block(
                p1,
                0,
                2 * STREAM_BLOCK_SIZE,
                &raw_pieces[0][2 * STREAM_BLOCK_SIZE..piece_len]
            ),
            BlockSubmitOutcome::PieceCompleted
        );
        assert!(storage.has_piece(0));
    }
}
