//! Pure-Rust BitTorrent Peer Wire Protocol (BEP-3, BEP-10, BEP-9 ut_metadata, BEP-11 ut_pex)
//! with global + per-torrent connection caps for router conntrack protection.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex as StdMutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::OwnedSemaphorePermit;

use crate::bencode::{self, BValue};
use crate::metainfo::{TorrentMeta, parse_info_dict_bytes};
use crate::net_mark::{connect_tcp_marked, connect_tcp_via_proxy};
use crate::sha1::Sha1;
use crate::storage::{BlockSubmitOutcome, PieceStorage};
use crate::tracker::{parse_compact_peers_v4, parse_compact_peers_v6};
use crate::utp::UtpStream;

/// Unified peer transport stream over TCP or pure-Rust uTP (BEP-29).
pub enum PeerStream {
    Tcp(TcpStream),
    Utp(UtpStream),
}

impl AsyncRead for PeerStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(s) => Pin::new(s).poll_read(cx, buf),
            Self::Utp(s) => Pin::new(s).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for PeerStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Tcp(s) => Pin::new(s).poll_write(cx, buf),
            Self::Utp(s) => Pin::new(s).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(s) => Pin::new(s).poll_flush(cx),
            Self::Utp(s) => Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(s) => Pin::new(s).poll_shutdown(cx),
            Self::Utp(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

const BT_HEADER: &[u8; 20] = b"\x13BitTorrent protocol";
const INITIAL_PIPELINE_BLOCKS: usize = 16;
const MIN_PIPELINE_BLOCKS: usize = 4;
const MAX_IN_FLIGHT_BLOCKS: usize = 128;
const DEFAULT_REMOTE_REQQ: usize = 128;
const MIN_REMOTE_REQQ: usize = 4;
const MAX_REMOTE_REQQ: usize = 256;
const MAX_ALLOWED_FAST: usize = 64;
const BLOCK_STALL_TIMEOUT: Duration = Duration::from_secs(2);
const PEER_STALL_DISCONNECT: Duration = Duration::from_secs(10);
const CHOKED_NEED_WORK_TIMEOUT: Duration = Duration::from_secs(15);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(45);
const MAINT_TICK_INTERVAL: Duration = Duration::from_millis(250);
const SAMPLE_REPORT_INTERVAL: Duration = Duration::from_millis(250);
const METADATA_PIECE_SIZE: usize = 16 * 1024;
const LOCAL_UT_METADATA_ID: u8 = 1;
const LOCAL_UT_PEX_ID: u8 = 2;

struct RateLimiterState {
    rate_bps: f64,
    tokens: f64,
    last_refill: Instant,
}

/// Token-bucket bandwidth limiter in pure Rust (KiB/s, 0 = unlimited).
pub struct RateLimiter {
    inner: StdMutex<RateLimiterState>,
}

impl RateLimiter {
    pub fn new(kib_per_sec: u32) -> Self {
        let rate_bps = f64::from(kib_per_sec) * 1024.0;
        let burst = rate_bps.max(32_768.0);
        Self {
            inner: StdMutex::new(RateLimiterState {
                rate_bps,
                tokens: burst,
                last_refill: Instant::now(),
            }),
        }
    }

    pub fn set_rate_kib(&self, kib_per_sec: u32) {
        if let Ok(mut g) = self.inner.lock() {
            g.rate_bps = f64::from(kib_per_sec) * 1024.0;
            let burst = g.rate_bps.max(32_768.0);
            if g.tokens > burst {
                g.tokens = burst;
            }
            g.last_refill = Instant::now();
        }
    }

    pub async fn acquire(&self, bytes: usize) {
        if bytes == 0 {
            return;
        }
        loop {
            let wait = {
                let Ok(mut g) = self.inner.lock() else {
                    return;
                };
                if g.rate_bps <= 0.0 {
                    return;
                }
                let now = Instant::now();
                let elapsed = now.duration_since(g.last_refill).as_secs_f64();
                g.last_refill = now;
                let burst = g.rate_bps.max(32_768.0);
                g.tokens = (g.tokens + elapsed * g.rate_bps).min(burst);
                let need = (bytes as f64).min(burst);
                if g.tokens >= need {
                    g.tokens -= bytes as f64;
                    return;
                }
                let deficit = need - g.tokens;
                Duration::from_secs_f64((deficit / g.rate_bps).clamp(0.005, 0.25))
            };
            tokio::time::sleep(wait).await;
        }
    }
}

pub type PeerTokenCallback = Arc<dyn Fn(SocketAddr, usize) + Send + Sync>;
pub type PeerSampleCallback = Arc<dyn Fn(SocketAddr, usize, f64, bool) + Send + Sync>;
pub type PeerChokeCallback = Arc<dyn Fn(SocketAddr, bool) + Send + Sync>;

pub struct PeerCallbacks {
    pub info_hash: [u8; 20],
    pub peer_id: [u8; 20],
    pub trackers: Vec<String>,
    pub direct_bypass: bool,
    pub proxy_url: Option<String>,
    pub disable_pex: bool,
    pub disable_utp: bool,
    pub enable_ipv6: bool,
    pub disable_upload: bool,
    pub download_limiter: Option<Arc<RateLimiter>>,
    pub upload_limiter: Option<Arc<RateLimiter>>,
    pub get_storage: Arc<dyn Fn() -> Option<Arc<PieceStorage>> + Send + Sync>,
    pub on_metadata: Arc<dyn Fn(TorrentMeta) + Send + Sync>,
    pub on_discovered_peers: Arc<dyn Fn(Vec<SocketAddr>) + Send + Sync>,
    pub on_peer_token: Option<PeerTokenCallback>,
    pub on_peer_sample: Option<PeerSampleCallback>,
    pub on_peer_choke: Option<PeerChokeCallback>,
}

fn build_handshake(info_hash: &[u8; 20], peer_id: &[u8; 20]) -> [u8; 68] {
    let mut pkt = [0u8; 68];
    pkt[..20].copy_from_slice(BT_HEADER);
    // BEP-10 Extension Protocol bit (byte 5 bit 4 = 0x10)
    pkt[25] = 0x10;
    // BEP-6 Fast Extension bit (byte 7 bit 2 = 0x04)
    pkt[27] |= 0x04;
    pkt[28..48].copy_from_slice(info_hash);
    pkt[48..68].copy_from_slice(peer_id);
    pkt
}

async fn send_bt_message<S: AsyncWrite + Unpin>(
    stream: &mut S,
    msg_id: u8,
    payload: &[u8],
) -> Result<()> {
    let len = (1 + payload.len()) as u32;
    let mut frame = Vec::with_capacity(4 + 1 + payload.len());
    frame.extend_from_slice(&len.to_be_bytes());
    frame.push(msg_id);
    frame.extend_from_slice(payload);
    tokio::time::timeout(Duration::from_secs(5), stream.write_all(&frame)).await??;
    Ok(())
}

async fn send_ext_handshake<S: AsyncWrite + Unpin>(
    stream: &mut S,
    metadata_size: Option<usize>,
    enable_pex: bool,
) -> Result<()> {
    let mut m = BTreeMap::new();
    m.insert(
        b"ut_metadata".to_vec(),
        BValue::Int(i64::from(LOCAL_UT_METADATA_ID)),
    );
    if enable_pex {
        m.insert(b"ut_pex".to_vec(), BValue::Int(i64::from(LOCAL_UT_PEX_ID)));
    }

    let mut root = BTreeMap::new();
    root.insert(b"m".to_vec(), BValue::Dict(m));
    root.insert(b"v".to_vec(), BValue::Bytes(b"tachyon-stream 0.1".to_vec()));
    root.insert(b"reqq".to_vec(), BValue::Int(MAX_IN_FLIGHT_BLOCKS as i64));
    if let Some(sz) = metadata_size {
        root.insert(b"metadata_size".to_vec(), BValue::Int(sz as i64));
    }

    let encoded = bencode::encode(&BValue::Dict(root));
    let mut payload = Vec::with_capacity(1 + encoded.len());
    payload.push(0); // ext handshake id = 0
    payload.extend_from_slice(&encoded);
    send_bt_message(stream, 20, &payload).await
}

async fn send_ut_metadata_request<S: AsyncWrite + Unpin>(
    stream: &mut S,
    peer_ext_id: u8,
    piece: usize,
) -> Result<()> {
    let mut root = BTreeMap::new();
    root.insert(b"msg_type".to_vec(), BValue::Int(0));
    root.insert(b"piece".to_vec(), BValue::Int(piece as i64));
    let encoded = bencode::encode(&BValue::Dict(root));
    let mut payload = Vec::with_capacity(1 + encoded.len());
    payload.push(peer_ext_id);
    payload.extend_from_slice(&encoded);
    send_bt_message(stream, 20, &payload).await
}

async fn send_keepalive<S: AsyncWrite + Unpin>(stream: &mut S) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(5), stream.write_all(&[0, 0, 0, 0])).await??;
    Ok(())
}

/// Cancel-safe BitTorrent frame reader safe for `tokio::select!`.
struct PeerFrameReader {
    buf: Vec<u8>,
    read_pos: usize,
}

impl PeerFrameReader {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(32 * 1024),
            read_pos: 0,
        }
    }

    fn try_decode_frame(&mut self) -> Result<Option<(u8, Vec<u8>)>> {
        loop {
            let avail = self.buf.len().saturating_sub(self.read_pos);
            if avail < 4 {
                self.maybe_compact();
                return Ok(None);
            }
            let hdr = &self.buf[self.read_pos..self.read_pos + 4];
            let len = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
            if len == 0 {
                self.read_pos += 4;
                continue;
            }
            if len > 4 * 1024 * 1024 {
                bail!("peer wire message too large: {len}");
            }
            if avail < 4 + len {
                self.maybe_compact();
                return Ok(None);
            }
            let id = self.buf[self.read_pos + 4];
            let payload = self.buf[self.read_pos + 5..self.read_pos + 4 + len].to_vec();
            self.read_pos += 4 + len;
            self.maybe_compact();
            return Ok(Some((id, payload)));
        }
    }

    fn maybe_compact(&mut self) {
        if self.read_pos == self.buf.len() {
            self.buf.clear();
            self.read_pos = 0;
        } else if self.read_pos >= 65_536 {
            self.buf.drain(..self.read_pos);
            self.read_pos = 0;
        }
    }

    async fn read_next_frame<S: AsyncRead + Unpin>(
        &mut self,
        stream: &mut S,
    ) -> Result<(u8, Vec<u8>)> {
        loop {
            if let Some(frame) = self.try_decode_frame()? {
                return Ok(frame);
            }
            let mut tmp = [0u8; 16 * 1024];
            let n = stream.read(&mut tmp).await?;
            if n == 0 {
                bail!("peer stream closed");
            }
            self.buf.extend_from_slice(&tmp[..n]);
        }
    }
}

#[cfg(test)]
async fn read_bt_message<S: AsyncRead + Unpin>(
    stream: &mut S,
    timeout: Duration,
) -> Result<Option<(u8, Vec<u8>)>> {
    loop {
        let mut len_buf = [0u8; 4];
        tokio::time::timeout(timeout, stream.read_exact(&mut len_buf)).await??;
        let len = u32::from_be_bytes(len_buf) as usize;
        if len == 0 {
            // Keep-alive
            continue;
        }
        if len > 4 * 1024 * 1024 {
            bail!("peer wire message too large: {len}");
        }
        let mut body = vec![0u8; len];
        tokio::time::timeout(timeout, stream.read_exact(&mut body)).await??;
        let id = body[0];
        let payload = body[1..].to_vec();
        return Ok(Some((id, payload)));
    }
}

struct PeerBlocksGuard {
    peer_token: usize,
    storage: Option<Arc<PieceStorage>>,
}

impl PeerBlocksGuard {
    fn ensure_registered(&mut self, storage: &Arc<PieceStorage>) -> Option<usize> {
        let same = self
            .storage
            .as_ref()
            .is_some_and(|cur| Arc::ptr_eq(cur, storage));
        if !same {
            if let Some(prev) = self.storage.take() {
                prev.release_peer_blocks(self.peer_token);
            }
            let tok = storage.alloc_peer_token();
            self.peer_token = tok;
            self.storage = Some(Arc::clone(storage));
            Some(tok)
        } else {
            None
        }
    }

    fn release_all(&self) {
        if let Some(ref st) = self.storage {
            st.release_peer_blocks(self.peer_token);
        }
    }
}

impl Drop for PeerBlocksGuard {
    fn drop(&mut self) {
        if let Some(st) = self.storage.take() {
            st.release_peer_blocks(self.peer_token);
        }
    }
}

/// Handle an inbound BitTorrent TCP connection after reading its 68-byte handshake.
pub async fn read_inbound_handshake(stream: &mut TcpStream) -> Result<[u8; 68]> {
    let mut peer_hs = [0u8; 68];
    tokio::time::timeout(Duration::from_secs(4), stream.read_exact(&mut peer_hs)).await??;
    if &peer_hs[..20] != BT_HEADER {
        bail!("invalid inbound peer handshake");
    }
    Ok(peer_hs)
}

pub async fn serve_inbound_peer(
    mut stream: TcpStream,
    peer_hs: [u8; 68],
    cb: Arc<PeerCallbacks>,
    _global_permit: OwnedSemaphorePermit,
    _torrent_permit: OwnedSemaphorePermit,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
    let _ = stream.set_nodelay(true);
    let hs = build_handshake(&cb.info_hash, &cb.peer_id);
    tokio::time::timeout(Duration::from_secs(4), stream.write_all(&hs)).await??;

    let peer_supports_ext = (peer_hs[25] & 0x10) != 0;
    let peer_supports_fast = (peer_hs[27] & 0x04) != 0;
    let storage_opt = (cb.get_storage)();
    if peer_supports_ext {
        let meta_sz = storage_opt.as_ref().map(|s| s.meta.raw_info.len());
        let _ = send_ext_handshake(&mut stream, meta_sz, !cb.disable_pex).await;
    }
    if !cb.disable_upload
        && let Some(ref st) = storage_opt
    {
        let total = st.meta.piece_hashes.len();
        let bf_len = total.div_ceil(8);
        let mut bf = vec![0u8; bf_len];
        for i in 0..total {
            if st.try_get_verified_piece_bytes(i).is_some() {
                bf[i / 8] |= 1 << (7 - (i % 8));
            }
        }
        let _ = send_bt_message(&mut stream, 5, &bf).await;
        let _ = send_bt_message(&mut stream, 1, &[]).await; // Unchoke inbound requester
    }
    let _ = send_bt_message(&mut stream, 2, &[]).await;
    let peer_addr = stream.peer_addr().ok();
    run_peer_session_loop(stream, peer_addr, cb, shutdown_rx, None, peer_supports_fast).await
}

/// Run a single bounded outbound BitTorrent peer session until cancellation, EOF, or error.
pub async fn run_peer_session(
    addr: SocketAddr,
    cb: Arc<PeerCallbacks>,
    global_permit: OwnedSemaphorePermit,
    torrent_permit: OwnedSemaphorePermit,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
    run_peer_session_with_evict(addr, cb, global_permit, torrent_permit, shutdown_rx, None).await
}

/// Run a bounded outbound BitTorrent peer session with optional preemption eviction channel.
pub async fn run_peer_session_with_evict(
    addr: SocketAddr,
    cb: Arc<PeerCallbacks>,
    _global_permit: OwnedSemaphorePermit,
    _torrent_permit: OwnedSemaphorePermit,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
    evict_rx: Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<()> {
    if evict_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
        return Ok(());
    }
    let mut stream = if let Some(ref proxy) = cb.proxy_url
        && !proxy.trim().is_empty()
    {
        let tcp = connect_tcp_via_proxy(
            &addr.to_string(),
            proxy,
            cb.direct_bypass,
            Duration::from_secs(4),
        )
        .await?;
        let _ = tcp.set_nodelay(true);
        PeerStream::Tcp(tcp)
    } else {
        match connect_tcp_marked(addr, cb.direct_bypass, Duration::from_millis(3500)).await {
            Ok(tcp) => {
                let _ = tcp.set_nodelay(true);
                PeerStream::Tcp(tcp)
            }
            Err(tcp_err) if !cb.disable_utp => {
                match UtpStream::connect(addr, cb.direct_bypass, Duration::from_secs(3)).await {
                    Ok(utp) => PeerStream::Utp(utp),
                    Err(utp_err) => bail!("tcp connect failed ({tcp_err}); utp failed ({utp_err})"),
                }
            }
            Err(tcp_err) => return Err(tcp_err),
        }
    };

    let hs = build_handshake(&cb.info_hash, &cb.peer_id);
    tokio::time::timeout(Duration::from_secs(4), stream.write_all(&hs)).await??;

    let mut peer_hs = [0u8; 68];
    tokio::time::timeout(Duration::from_secs(4), stream.read_exact(&mut peer_hs)).await??;
    if &peer_hs[..20] != BT_HEADER || peer_hs[28..48] != cb.info_hash {
        bail!("peer handshake mismatch from {addr}");
    }
    let peer_supports_ext = (peer_hs[25] & 0x10) != 0;
    let peer_supports_fast = (peer_hs[27] & 0x04) != 0;
    if peer_supports_ext {
        let meta_sz = (cb.get_storage)().map(|s| s.meta.raw_info.len());
        let _ = send_ext_handshake(&mut stream, meta_sz, !cb.disable_pex).await;
    }

    // Always express interest so peer unchokes us for streaming.
    send_bt_message(&mut stream, 2, &[]).await?;
    if !cb.disable_upload {
        let _ = send_bt_message(&mut stream, 1, &[]).await;
    }

    run_peer_session_loop(
        stream,
        Some(addr),
        cb,
        shutdown_rx,
        evict_rx,
        peer_supports_fast,
    )
    .await
}

fn flush_peer_sample(
    cb: &PeerCallbacks,
    peer_addr: Option<SocketAddr>,
    window_start: &mut tokio::time::Instant,
    sample_bytes: &mut usize,
    sample_rtt_sum_ms: &mut f64,
    sample_rtt_count: &mut usize,
    peer_choking: bool,
) {
    if *sample_bytes > 0
        && let Some(addr) = peer_addr
        && let Some(ref on_sample) = cb.on_peer_sample
    {
        let avg_rtt_ms = if *sample_rtt_count > 0 {
            *sample_rtt_sum_ms / (*sample_rtt_count as f64)
        } else {
            0.0
        };
        on_sample(addr, *sample_bytes, avg_rtt_ms, peer_choking);
    }
    *window_start = tokio::time::Instant::now();
    *sample_bytes = 0;
    *sample_rtt_sum_ms = 0.0;
    *sample_rtt_count = 0;
}

async fn run_peer_session_loop<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    peer_addr: Option<SocketAddr>,
    cb: Arc<PeerCallbacks>,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    mut evict_rx: Option<tokio::sync::watch::Receiver<bool>>,
    peer_supports_fast: bool,
) -> Result<()> {
    let mut peer_choking = true;
    let mut choked_since = Some(tokio::time::Instant::now());
    let mut last_tx_at = tokio::time::Instant::now();
    let mut last_block_rx = tokio::time::Instant::now();
    let mut last_reject_backoff: Option<tokio::time::Instant> = None;
    let mut sample_window_start = tokio::time::Instant::now();
    let mut sample_bytes: usize = 0;
    let mut sample_rtt_sum_ms: f64 = 0.0;
    let mut sample_rtt_count: usize = 0;
    let mut peer_has: Vec<bool> = Vec::new();
    let mut peer_have_all = false;
    let mut allowed_fast: HashSet<usize> = HashSet::new();
    let mut pending_blocks: HashMap<(usize, usize), tokio::time::Instant> = HashMap::new();
    let mut remote_reqq: usize = DEFAULT_REMOTE_REQQ;
    let mut target_pipeline: usize = INITIAL_PIPELINE_BLOCKS;
    let mut blocks_guard = PeerBlocksGuard {
        peer_token: 0,
        storage: None,
    };
    let mut frame_reader = PeerFrameReader::new();
    let mut maint_tick = tokio::time::interval(MAINT_TICK_INTERVAL);
    maint_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    maint_tick.tick().await;

    // BEP-9 metadata assembly state.
    let mut peer_ut_metadata_id: Option<u8> = None;
    let mut peer_metadata_size: usize = 0;
    let mut meta_chunks: HashMap<usize, Vec<u8>> = HashMap::new();
    let mut meta_requested = false;

    loop {
        if *shutdown_rx.borrow() || evict_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
            flush_peer_sample(
                &cb,
                peer_addr,
                &mut sample_window_start,
                &mut sample_bytes,
                &mut sample_rtt_sum_ms,
                &mut sample_rtt_count,
                peer_choking,
            );
            return Ok(());
        }
        let storage_opt = (cb.get_storage)();
        if let Some(ref storage) = storage_opt {
            if storage.is_closed() {
                return Ok(());
            }
            if let Some(tok) = blocks_guard.ensure_registered(storage)
                && let Some(addr) = peer_addr
                && let Some(ref on_token) = cb.on_peer_token
            {
                on_token(addr, tok);
            }
            let total = storage.meta.piece_hashes.len();
            if peer_has.len() < total {
                peer_has.resize(total, peer_have_all);
            }
        }

        // Request metadata if needed.
        if storage_opt.is_none()
            && let Some(ext_id) = peer_ut_metadata_id
            && peer_metadata_size > 0
            && !meta_requested
        {
            meta_requested = true;
            let count = peer_metadata_size.div_ceil(METADATA_PIECE_SIZE);
            for i in 0..count {
                let _ = send_ut_metadata_request(&mut stream, ext_id, i).await;
            }
            last_tx_at = tokio::time::Instant::now();
        }

        // Register cancel_ready waiter BEFORE draining cancels so no notification is lost.
        let cancel_notified = storage_opt.as_ref().map(|st| st.cancel_ready.notified());
        let mut cancel_notified = std::pin::pin!(cancel_notified);
        if let Some(n) = cancel_notified.as_mut().as_pin_mut() {
            n.enable();
        }

        if let Some(ref storage) = storage_opt {
            let cancels = storage.take_cancels_for_peer(blocks_guard.peer_token);
            if !cancels.is_empty() {
                let now = tokio::time::Instant::now();
                for c in cancels {
                    pending_blocks.remove(&(c.piece_idx, c.begin));
                    let mut payload = [0u8; 12];
                    payload[0..4].copy_from_slice(&(c.piece_idx as u32).to_be_bytes());
                    payload[4..8].copy_from_slice(&(c.begin as u32).to_be_bytes());
                    payload[8..12].copy_from_slice(&(c.len as u32).to_be_bytes());
                    send_bt_message(&mut stream, 8, &payload).await?;
                    last_tx_at = now;
                }
            }
        }

        let effective_max = remote_reqq.min(MAX_IN_FLIGHT_BLOCKS);
        let effective_target = target_pipeline.min(effective_max);
        let can_request_allowed_fast =
            peer_choking && peer_supports_fast && !allowed_fast.is_empty();
        // Register work_ready waiter BEFORE claiming blocks so no wakeup is lost.
        let want_more =
            (!peer_choking || can_request_allowed_fast) && pending_blocks.len() < effective_target;
        let work_notified = if want_more {
            storage_opt.as_ref().map(|st| st.work_ready.notified())
        } else {
            None
        };
        let mut work_notified = std::pin::pin!(work_notified);
        if let Some(n) = work_notified.as_mut().as_pin_mut() {
            n.enable();
        }

        // Cooperatively claim prioritized 16 KiB blocks when unchoked (or AllowedFast) and pipeline has room.
        if want_more && let Some(ref storage) = storage_opt {
            let budget = effective_target.saturating_sub(pending_blocks.len());
            if budget > 0 {
                let reqs = if !peer_choking {
                    storage.claim_blocks_for_peer(blocks_guard.peer_token, &peer_has, budget)
                } else {
                    let allowed_mask: Vec<bool> = peer_has
                        .iter()
                        .enumerate()
                        .map(|(i, &has)| has && allowed_fast.contains(&i))
                        .collect();
                    storage.claim_blocks_for_peer(blocks_guard.peer_token, &allowed_mask, budget)
                };
                if !reqs.is_empty() {
                    let was_idle = pending_blocks.is_empty();
                    let now = tokio::time::Instant::now();
                    for r in reqs {
                        if pending_blocks.contains_key(&(r.piece_idx, r.begin)) {
                            continue;
                        }
                        let mut req_payload = [0u8; 12];
                        req_payload[0..4].copy_from_slice(&(r.piece_idx as u32).to_be_bytes());
                        req_payload[4..8].copy_from_slice(&(r.begin as u32).to_be_bytes());
                        req_payload[8..12].copy_from_slice(&(r.len as u32).to_be_bytes());
                        send_bt_message(&mut stream, 6, &req_payload).await?;
                        pending_blocks.insert((r.piece_idx, r.begin), now);
                        last_tx_at = now;
                    }
                    if was_idle && !pending_blocks.is_empty() {
                        last_block_rx = now;
                    }
                }
            }
        }

        let listen_work_ready =
            (!peer_choking || can_request_allowed_fast) && pending_blocks.len() < effective_target;
        let (id, payload) = tokio::select! {
            _ = shutdown_rx.changed() => {
                flush_peer_sample(
                    &cb,
                    peer_addr,
                    &mut sample_window_start,
                    &mut sample_bytes,
                    &mut sample_rtt_sum_ms,
                    &mut sample_rtt_count,
                    peer_choking,
                );
                return Ok(());
            }
            _ = async {
                if let Some(rx) = evict_rx.as_mut() {
                    let _ = rx.changed().await;
                } else {
                    std::future::pending::<()>().await;
                }
            }, if evict_rx.is_some() => {
                flush_peer_sample(
                    &cb,
                    peer_addr,
                    &mut sample_window_start,
                    &mut sample_bytes,
                    &mut sample_rtt_sum_ms,
                    &mut sample_rtt_count,
                    peer_choking,
                );
                return Ok(());
            }
            () = async {
                if let Some(n) = cancel_notified.as_mut().as_pin_mut() {
                    n.await;
                } else {
                    std::future::pending::<()>().await;
                }
            }, if storage_opt.is_some() => {
                continue;
            }
            () = async {
                if let Some(n) = work_notified.as_mut().as_pin_mut() {
                    n.await;
                } else {
                    std::future::pending::<()>().await;
                }
            }, if listen_work_ready => {
                continue;
            }
            _ = maint_tick.tick() => {
                let now = tokio::time::Instant::now();
                let timed_out: Vec<(usize, usize)> = pending_blocks
                    .iter()
                    .filter(|(_, sent_at)| now.duration_since(**sent_at) >= BLOCK_STALL_TIMEOUT)
                    .map(|(&key, _)| key)
                    .collect();
                let had_pending = !pending_blocks.is_empty();
                if !timed_out.is_empty() {
                    for &(idx, begin) in &timed_out {
                        pending_blocks.remove(&(idx, begin));
                        if let Some(ref storage) = storage_opt {
                            storage.release_peer_block(blocks_guard.peer_token, idx, begin);
                        }
                    }
                    target_pipeline = (target_pipeline / 2).max(MIN_PIPELINE_BLOCKS);
                }
                if (!pending_blocks.is_empty() || had_pending)
                    && last_block_rx.elapsed() >= PEER_STALL_DISCONNECT
                {
                    bail!("peer block transfer stalled");
                }
                if peer_choking
                    && let Some(since) = choked_since
                    && since.elapsed() >= CHOKED_NEED_WORK_TIMEOUT
                    && let Some(ref storage) = storage_opt
                    && storage.has_pending_reader_work(&peer_has)
                {
                    bail!("peer remained choked while stream needs pieces");
                }
                if last_tx_at.elapsed() >= KEEPALIVE_INTERVAL {
                    send_keepalive(&mut stream).await?;
                    last_tx_at = tokio::time::Instant::now();
                }
                if sample_bytes > 0 && sample_window_start.elapsed() >= SAMPLE_REPORT_INTERVAL {
                    flush_peer_sample(
                        &cb,
                        peer_addr,
                        &mut sample_window_start,
                        &mut sample_bytes,
                        &mut sample_rtt_sum_ms,
                        &mut sample_rtt_count,
                        peer_choking,
                    );
                }
                continue;
            }
            res = frame_reader.read_next_frame(&mut stream) => {
                res?
            }
        };

        match id {
            0 => {
                flush_peer_sample(
                    &cb,
                    peer_addr,
                    &mut sample_window_start,
                    &mut sample_bytes,
                    &mut sample_rtt_sum_ms,
                    &mut sample_rtt_count,
                    peer_choking,
                );
                peer_choking = true;
                if choked_since.is_none() {
                    choked_since = Some(tokio::time::Instant::now());
                }
                if let Some(addr) = peer_addr
                    && let Some(ref on_choke) = cb.on_peer_choke
                {
                    on_choke(addr, true);
                }
                // BEP-3: Choke discards all pending block requests on the remote peer;
                // release only this peer's unreceived blocks while preserving completed blocks.
                pending_blocks.clear();
                target_pipeline =
                    INITIAL_PIPELINE_BLOCKS.min(remote_reqq.min(MAX_IN_FLIGHT_BLOCKS));
                blocks_guard.release_all();
            }
            1 => {
                peer_choking = false;
                choked_since = None;
                last_block_rx = tokio::time::Instant::now();
                if sample_bytes == 0 {
                    sample_window_start = tokio::time::Instant::now();
                }
                if let Some(addr) = peer_addr
                    && let Some(ref on_choke) = cb.on_peer_choke
                {
                    on_choke(addr, false);
                }
            }
            4 if payload.len() >= 4 => {
                let idx =
                    u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
                if idx >= peer_has.len() && idx < 2_000_000 {
                    peer_has.resize(idx + 1, peer_have_all);
                }
                if let Some(slot) = peer_has.get_mut(idx) {
                    *slot = true;
                }
            }
            5 => {
                peer_have_all = false;
                peer_has.clear();
                for byte in &payload {
                    for bit in (0..8).rev() {
                        peer_has.push(((byte >> bit) & 1) != 0);
                    }
                }
            }
            6 if !cb.disable_upload && payload.len() == 12 => {
                let idx =
                    u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
                let begin =
                    u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
                let len =
                    u32::from_be_bytes([payload[8], payload[9], payload[10], payload[11]]) as usize;
                if (1..=32 * 1024).contains(&len)
                    && let Some(ref storage) = storage_opt
                    && let Some(piece_bytes) = storage.try_get_verified_piece_bytes(idx)
                    && let Some(end) = begin.checked_add(len)
                    && let Some(slice) = piece_bytes.get(begin..end)
                {
                    if let Some(ref ul) = cb.upload_limiter {
                        ul.acquire(slice.len()).await;
                    }
                    let mut resp = Vec::with_capacity(8 + slice.len());
                    resp.extend_from_slice(&(idx as u32).to_be_bytes());
                    resp.extend_from_slice(&(begin as u32).to_be_bytes());
                    resp.extend_from_slice(slice);
                    if send_bt_message(&mut stream, 7, &resp).await.is_ok() {
                        last_tx_at = tokio::time::Instant::now();
                    }
                }
            }
            7 if payload.len() >= 8 => {
                let idx =
                    u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
                let begin =
                    u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
                let block = &payload[8..];
                if let Some(ref dl) = cb.download_limiter {
                    dl.acquire(block.len()).await;
                }
                let sent_at = pending_blocks.remove(&(idx, begin));
                if let Some(ref storage) = storage_opt {
                    let outcome = storage.submit_block(blocks_guard.peer_token, idx, begin, block);
                    if matches!(
                        outcome,
                        BlockSubmitOutcome::Accepted | BlockSubmitOutcome::PieceCompleted
                    ) {
                        last_block_rx = tokio::time::Instant::now();
                        sample_bytes = sample_bytes.saturating_add(block.len());
                        if let Some(t) = sent_at {
                            let rtt = t.elapsed();
                            sample_rtt_sum_ms += rtt.as_secs_f64() * 1000.0;
                            sample_rtt_count += 1;
                            let effective_max = remote_reqq.min(MAX_IN_FLIGHT_BLOCKS);
                            if rtt < Duration::from_millis(600) {
                                target_pipeline = (target_pipeline + 4).min(effective_max);
                            } else if rtt < Duration::from_millis(1500) {
                                target_pipeline = (target_pipeline + 2).min(effective_max);
                            }
                        }
                        if sample_window_start.elapsed() >= SAMPLE_REPORT_INTERVAL {
                            flush_peer_sample(
                                &cb,
                                peer_addr,
                                &mut sample_window_start,
                                &mut sample_bytes,
                                &mut sample_rtt_sum_ms,
                                &mut sample_rtt_count,
                                peer_choking,
                            );
                        }
                    }
                }
            }
            13 if payload.len() == 4 => {
                // BEP-6 SuggestPiece: accept cleanly.
            }
            14 if payload.is_empty() => {
                peer_have_all = true;
                peer_has.clear();
                if let Some(ref storage) = storage_opt {
                    let total = storage.meta.piece_hashes.len();
                    peer_has.resize(total, true);
                }
            }
            15 if payload.is_empty() => {
                peer_have_all = false;
                peer_has.clear();
            }
            16 if payload.len() == 12 => {
                let idx =
                    u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
                let begin =
                    u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
                pending_blocks.remove(&(idx, begin));
                if let Some(ref storage) = storage_opt {
                    storage.release_peer_block(blocks_guard.peer_token, idx, begin);
                }
                if last_reject_backoff.is_none_or(|t| t.elapsed() >= Duration::from_millis(200)) {
                    target_pipeline = (target_pipeline / 2).max(MIN_PIPELINE_BLOCKS);
                    last_reject_backoff = Some(tokio::time::Instant::now());
                }
            }
            17 if payload.len() == 4 => {
                let idx =
                    u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
                if idx < 2_000_000 && allowed_fast.len() < MAX_ALLOWED_FAST {
                    allowed_fast.insert(idx);
                }
            }
            20 if !payload.is_empty() => {
                let ext_id = payload[0];
                let body = &payload[1..];
                if ext_id == 0 {
                    if let Ok(dict) = bencode::decode(body) {
                        if let Some(m) = dict.get("m")
                            && let Some(ut_id) = m.get("ut_metadata").and_then(BValue::as_int)
                            && (1..=255).contains(&ut_id)
                        {
                            peer_ut_metadata_id = Some(ut_id as u8);
                        }
                        if let Some(sz) = dict.get("metadata_size").and_then(BValue::as_int)
                            && sz > 0
                            && sz <= 16 * 1024 * 1024
                        {
                            peer_metadata_size = sz as usize;
                        }
                        if let Some(reqq) = dict.get("reqq").and_then(BValue::as_int) {
                            remote_reqq = usize::try_from(
                                reqq.clamp(MIN_REMOTE_REQQ as i64, MAX_REMOTE_REQQ as i64),
                            )
                            .unwrap_or(DEFAULT_REMOTE_REQQ);
                            let effective_max = remote_reqq.min(MAX_IN_FLIGHT_BLOCKS);
                            target_pipeline =
                                target_pipeline.min(effective_max).max(MIN_PIPELINE_BLOCKS);
                        }
                    }
                } else if ext_id == LOCAL_UT_METADATA_ID {
                    if let Ok((hdr, consumed)) = bencode::decode_prefix(body)
                        && hdr.get("msg_type").and_then(BValue::as_int) == Some(1)
                        && let Some(piece_num) = hdr.get("piece").and_then(BValue::as_int)
                        && let Some(piece_idx) = usize::try_from(piece_num).ok()
                    {
                        if peer_metadata_size == 0
                            && let Some(ts) = hdr.get("total_size").and_then(BValue::as_int)
                            && ts > 0
                            && ts <= 16 * 1024 * 1024
                        {
                            peer_metadata_size = ts as usize;
                        }
                        let total_chunks = peer_metadata_size.div_ceil(METADATA_PIECE_SIZE);
                        if peer_metadata_size > 0 && piece_idx < total_chunks {
                            meta_chunks.insert(piece_idx, body[consumed..].to_vec());
                            if meta_chunks.len() == total_chunks {
                                let mut full_info = Vec::with_capacity(peer_metadata_size);
                                for c in 0..total_chunks {
                                    if let Some(part) = meta_chunks.get(&c) {
                                        full_info.extend_from_slice(part);
                                    }
                                }
                                if full_info.len() == peer_metadata_size
                                    && Sha1::digest(&full_info) == cb.info_hash
                                    && let Ok(meta) = parse_info_dict_bytes(
                                        &full_info,
                                        Some(cb.info_hash),
                                        cb.trackers.clone(),
                                    )
                                {
                                    (cb.on_metadata)(meta);
                                }
                            }
                        }
                    }
                } else if ext_id == LOCAL_UT_PEX_ID
                    && !cb.disable_pex
                    && let Ok(dict) = bencode::decode(body)
                {
                    let mut new_peers = Vec::new();
                    if let Some(added) = dict.get("added").and_then(BValue::as_bytes) {
                        new_peers.extend(parse_compact_peers_v4(added));
                    }
                    if cb.enable_ipv6
                        && let Some(added6) = dict.get("added6").and_then(BValue::as_bytes)
                    {
                        new_peers.extend(parse_compact_peers_v6(added6));
                    }
                    if !new_peers.is_empty() {
                        (cb.on_discovered_peers)(new_peers);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Optional lightweight local BitTorrent seed server (used by end-to-end integration tests).
#[cfg(test)]
pub(crate) async fn spawn_mock_bt_seed(
    meta: TorrentMeta,
    pieces: Vec<Vec<u8>>,
) -> (SocketAddr, tokio::sync::mpsc::Sender<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop_tx, mut stop_rx) = tokio::sync::mpsc::channel::<()>(1);
    let meta = Arc::new(meta);
    let pieces = Arc::new(pieces);

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = stop_rx.recv() => break,
                accepted = listener.accept() => {
                    let Ok((mut stream, _)) = accepted else { break };
                    let meta_c = Arc::clone(&meta);
                    let pieces_c = Arc::clone(&pieces);
                    tokio::spawn(async move {
                        let mut peer_hs = [0u8; 68];
                        if stream.read_exact(&mut peer_hs).await.is_err() {
                            return;
                        }
                        if &peer_hs[..20] != BT_HEADER || peer_hs[28..48] != meta_c.info_hash {
                            return;
                        }
                        let my_hs = build_handshake(&meta_c.info_hash, b"-TS0001-MOCKSEED0000");
                        if stream.write_all(&my_hs).await.is_err() {
                            return;
                        }
                        let _ = send_ext_handshake(&mut stream, Some(meta_c.raw_info.len()), true).await;

                        // Bitfield with all bits set
                        let num_pieces = pieces_c.len();
                        let bf_len = num_pieces.div_ceil(8);
                        let mut bf = vec![0u8; bf_len];
                        for i in 0..num_pieces {
                            bf[i / 8] |= 1 << (7 - (i % 8));
                        }
                        let _ = send_bt_message(&mut stream, 5, &bf).await;
                        let _ = send_bt_message(&mut stream, 1, &[]).await; // Unchoke

                        while let Ok(Some((id, payload))) =
                            read_bt_message(&mut stream, Duration::from_secs(10)).await
                        {
                            if id == 6 && payload.len() == 12 {
                                let idx = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
                                let begin = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
                                let len = u32::from_be_bytes([payload[8], payload[9], payload[10], payload[11]]) as usize;
                                if let Some(piece_data) = pieces_c.get(idx)
                                    && let Some(slice) = piece_data.get(begin..begin + len)
                                {
                                    let mut resp = Vec::with_capacity(8 + slice.len());
                                    resp.extend_from_slice(&(idx as u32).to_be_bytes());
                                    resp.extend_from_slice(&(begin as u32).to_be_bytes());
                                    resp.extend_from_slice(slice);
                                    let _ = send_bt_message(&mut stream, 7, &resp).await;
                                }
                            } else if id == 20
                                && !payload.is_empty()
                                && payload[0] == LOCAL_UT_METADATA_ID
                                && let Ok(dict) = bencode::decode(&payload[1..])
                                && dict.get("msg_type").and_then(BValue::as_int) == Some(0)
                                && let Some(p_i64) = dict.get("piece").and_then(BValue::as_int)
                                && let Ok(p_idx) = usize::try_from(p_i64)
                            {
                                let start = p_idx * METADATA_PIECE_SIZE;
                                let end = (start + METADATA_PIECE_SIZE).min(meta_c.raw_info.len());
                                if start < meta_c.raw_info.len() {
                                    let mut hdr = BTreeMap::new();
                                    hdr.insert(b"msg_type".to_vec(), BValue::Int(1));
                                    hdr.insert(b"piece".to_vec(), BValue::Int(p_i64));
                                    hdr.insert(
                                        b"total_size".to_vec(),
                                        BValue::Int(meta_c.raw_info.len() as i64),
                                    );
                                    let mut resp = Vec::new();
                                    resp.push(LOCAL_UT_METADATA_ID);
                                    resp.extend_from_slice(&bencode::encode(&BValue::Dict(hdr)));
                                    resp.extend_from_slice(&meta_c.raw_info[start..end]);
                                    let _ = send_bt_message(&mut stream, 20, &resp).await;
                                }
                            }
                        }
                    });
                }
            }
        }
    });

    (addr, stop_tx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bencode::{self, BValue};
    use tokio::sync::Semaphore;

    fn build_large_test_torrent(
        num_pieces: usize,
        piece_len: usize,
    ) -> (Arc<TorrentMeta>, Vec<Vec<u8>>) {
        let mut pieces_bytes = Vec::new();
        let mut raw_pieces = Vec::new();
        for i in 0..num_pieces {
            let chunk = vec![(i as u8).wrapping_add(0x31); piece_len];
            pieces_bytes.extend_from_slice(&Sha1::digest(&chunk));
            raw_pieces.push(chunk);
        }
        let total_size = (num_pieces * piece_len) as i64;
        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), BValue::Int(total_size));
        info.insert(b"name".to_vec(), BValue::Bytes(b"heavy.mkv".to_vec()));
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

    #[tokio::test]
    async fn peer_session_pipelines_reqq_and_recovers_from_choke_without_hanging() {
        // 2 pieces of 2 MiB each (128 blocks per piece > peer's 48-block reqq limit!)
        let piece_len = 2 * 1024 * 1024;
        let (meta, pieces) = build_large_test_torrent(2, piece_len);
        let storage = PieceStorage::new(Arc::clone(&meta), 4 * 1024 * 1024, 2, None);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let meta_srv = Arc::clone(&meta);
        let pieces_srv = Arc::new(pieces.clone());

        let srv = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut peer_hs = [0u8; 68];
            stream.read_exact(&mut peer_hs).await.unwrap();
            let my_hs = build_handshake(&meta_srv.info_hash, b"-TS0001-REQQSEED0000");
            stream.write_all(&my_hs).await.unwrap();
            let _ = send_ext_handshake(&mut stream, Some(meta_srv.raw_info.len()), true).await;
            let _ = send_bt_message(&mut stream, 5, &[0b1100_0000]).await;
            let _ = send_bt_message(&mut stream, 1, &[]).await; // Unchoke

            const MAX_REQQ: usize = 48;
            let mut queue: std::collections::VecDeque<(usize, usize, usize)> =
                std::collections::VecDeque::new();
            let mut sent_blocks = 0usize;
            let mut did_mid_piece_choke = false;

            loop {
                // Drain at most 4 queued blocks before reading more requests so burst >48 overflows reqq!
                let mut drained = 0;
                while drained < 4
                    && let Some((idx, begin, len)) = queue.pop_front()
                {
                    drained += 1;
                    sent_blocks += 1;
                    if !did_mid_piece_choke && sent_blocks == 10 {
                        did_mid_piece_choke = true;
                        // BEP-3: Choke drops all pending requests on the remote peer!
                        queue.clear();
                        let _ = send_bt_message(&mut stream, 0, &[]).await;
                        tokio::time::sleep(Duration::from_millis(40)).await;
                        let _ = send_bt_message(&mut stream, 1, &[]).await;
                        break;
                    }
                    if let Some(p) = pieces_srv.get(idx)
                        && let Some(slice) = p.get(begin..begin + len)
                    {
                        let mut resp = Vec::with_capacity(8 + slice.len());
                        resp.extend_from_slice(&(idx as u32).to_be_bytes());
                        resp.extend_from_slice(&(begin as u32).to_be_bytes());
                        resp.extend_from_slice(slice);
                        if send_bt_message(&mut stream, 7, &resp).await.is_err() {
                            return;
                        }
                    }
                }

                let read_res = if queue.is_empty() {
                    read_bt_message(&mut stream, Duration::from_secs(5)).await
                } else {
                    match tokio::time::timeout(
                        Duration::from_millis(2),
                        read_bt_message(&mut stream, Duration::from_secs(1)),
                    )
                    .await
                    {
                        Ok(r) => r,
                        Err(_) => continue,
                    }
                };
                let Ok(Some((id, payload))) = read_res else {
                    if queue.is_empty() {
                        break;
                    }
                    continue;
                };
                if id == 6 && payload.len() == 12 {
                    // Enforce realistic BitTorrent peer reqq cap: drop excess requests!
                    if queue.len() < MAX_REQQ {
                        let idx =
                            u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]])
                                as usize;
                        let begin =
                            u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]])
                                as usize;
                        let len =
                            u32::from_be_bytes([payload[8], payload[9], payload[10], payload[11]])
                                as usize;
                        queue.push_back((idx, begin, len));
                    }
                }
            }
        });

        let storage_cb = Arc::clone(&storage);
        let cb = Arc::new(PeerCallbacks {
            info_hash: meta.info_hash,
            peer_id: *b"-TS0001-CLIENT000000",
            trackers: Vec::new(),
            direct_bypass: false,
            proxy_url: None,
            disable_pex: false,
            disable_utp: false,
            enable_ipv6: false,
            disable_upload: true,
            download_limiter: None,
            upload_limiter: None,
            get_storage: Arc::new(move || Some(Arc::clone(&storage_cb))),
            on_metadata: Arc::new(|_| {}),
            on_discovered_peers: Arc::new(|_| {}),
            on_peer_token: None,
            on_peer_sample: None,
            on_peer_choke: None,
        });
        let g_sem = Arc::new(Semaphore::new(4));
        let t_sem = Arc::new(Semaphore::new(4));
        let (sh_tx, sh_rx) = tokio::sync::watch::channel(false);
        let peer_task = tokio::spawn(run_peer_session(
            addr,
            cb,
            g_sem.acquire_owned().await.unwrap(),
            t_sem.acquire_owned().await.unwrap(),
            sh_rx,
        ));

        let lease = storage.register_reader(0);
        let slice0 = storage
            .read_piece_slice_blocking(&lease, 0, 0, 1024, Duration::from_secs(3))
            .await
            .expect("piece 0 must complete despite reqq=48 and mid-piece Choke/Unchoke");
        assert_eq!(&slice0[..], &pieces[0][..1024]);

        let slice1 = storage
            .read_piece_slice_blocking(&lease, 1, 0, 1024, Duration::from_secs(3))
            .await
            .expect("piece 1 must stream right after piece 0");
        assert_eq!(&slice1[..], &pieces[1][..1024]);

        let _ = sh_tx.send(true);
        let _ = tokio::time::timeout(Duration::from_secs(1), peer_task).await;
        srv.abort();
    }

    #[tokio::test]
    async fn fast_peer_takes_over_blocks_from_stalled_peer_without_freezing_reader() {
        let piece_len = 256 * 1024; // 16 blocks of 16 KiB
        let (meta, pieces) = build_large_test_torrent(2, piece_len);
        let storage = PieceStorage::new(Arc::clone(&meta), 2 * piece_len, 2, None);

        // Slow/stalled peer: unchokes, replies to only 1 block, then goes silent forever.
        let slow_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let slow_addr = slow_listener.local_addr().unwrap();
        let meta_slow = Arc::clone(&meta);
        let pieces_slow = Arc::new(pieces.clone());
        let slow_srv = tokio::spawn(async move {
            let (mut stream, _) = slow_listener.accept().await.unwrap();
            let mut peer_hs = [0u8; 68];
            stream.read_exact(&mut peer_hs).await.unwrap();
            let my_hs = build_handshake(&meta_slow.info_hash, b"-TS0001-SLOWPEER0000");
            stream.write_all(&my_hs).await.unwrap();
            let _ = send_bt_message(&mut stream, 5, &[0b1100_0000]).await;
            let _ = send_bt_message(&mut stream, 1, &[]).await;
            if let Ok(Some((6, payload))) =
                read_bt_message(&mut stream, Duration::from_secs(3)).await
                && payload.len() == 12
            {
                let idx =
                    u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
                let begin =
                    u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
                let len =
                    u32::from_be_bytes([payload[8], payload[9], payload[10], payload[11]]) as usize;
                let mut resp = Vec::with_capacity(8 + len);
                resp.extend_from_slice(&(idx as u32).to_be_bytes());
                resp.extend_from_slice(&(begin as u32).to_be_bytes());
                resp.extend_from_slice(&pieces_slow[idx][begin..begin + len]);
                let _ = send_bt_message(&mut stream, 7, &resp).await;
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        });

        // Fast peer: serves all blocks immediately.
        let (fast_addr, _fast_stop) = spawn_mock_bt_seed((*meta).clone(), pieces.clone()).await;

        let storage_cb = Arc::clone(&storage);
        let cb = Arc::new(PeerCallbacks {
            info_hash: meta.info_hash,
            peer_id: *b"-TS0001-CLIENT000001",
            trackers: Vec::new(),
            direct_bypass: false,
            proxy_url: None,
            disable_pex: false,
            disable_utp: false,
            enable_ipv6: false,
            disable_upload: true,
            download_limiter: None,
            upload_limiter: None,
            get_storage: Arc::new(move || Some(Arc::clone(&storage_cb))),
            on_metadata: Arc::new(|_| {}),
            on_discovered_peers: Arc::new(|_| {}),
            on_peer_token: None,
            on_peer_sample: None,
            on_peer_choke: None,
        });
        let g_sem = Arc::new(Semaphore::new(4));
        let t_sem = Arc::new(Semaphore::new(4));
        let (sh_tx, sh_rx) = tokio::sync::watch::channel(false);

        let lease = storage.register_reader(0);
        let slow_task = tokio::spawn(run_peer_session(
            slow_addr,
            Arc::clone(&cb),
            g_sem.clone().acquire_owned().await.unwrap(),
            t_sem.clone().acquire_owned().await.unwrap(),
            sh_rx.clone(),
        ));
        tokio::time::sleep(Duration::from_millis(80)).await;
        let fast_task = tokio::spawn(run_peer_session(
            fast_addr,
            Arc::clone(&cb),
            g_sem.acquire_owned().await.unwrap(),
            t_sem.acquire_owned().await.unwrap(),
            sh_rx,
        ));

        // Reader must finish piece 0 via cooperative takeover well under the 12s peer stall timeout!
        let slice0 = storage
            .read_piece_slice_blocking(&lease, 0, 0, 1024, Duration::from_secs(6))
            .await
            .expect("fast peer must take over stalled blocks and complete piece 0");
        assert_eq!(&slice0[..], &pieces[0][..1024]);

        let _ = sh_tx.send(true);
        let _ = tokio::time::timeout(Duration::from_secs(1), fast_task).await;
        slow_task.abort();
        slow_srv.abort();
    }

    #[tokio::test]
    async fn rate_limiter_paces_transfer_and_zero_is_unlimited() {
        let fast = RateLimiter::new(0);
        let t0 = Instant::now();
        fast.acquire(256 * 1024).await;
        assert!(t0.elapsed() < Duration::from_millis(50));

        // 64 KiB/s with initial burst=64 KiB: draining full 64 KiB burst forces ~250ms wait for next 16 KiB.
        let lim = RateLimiter::new(64);
        lim.acquire(64 * 1024).await;
        let t1 = Instant::now();
        lim.acquire(16 * 1024).await;
        assert!(t1.elapsed() >= Duration::from_millis(120));
    }

    #[tokio::test]
    async fn inbound_peer_serves_verified_piece_when_upload_enabled() {
        let piece_len = 64 * 1024;
        let (meta, pieces) = build_large_test_torrent(1, piece_len);
        let storage = PieceStorage::new(Arc::clone(&meta), piece_len, 2, None);
        storage.store_verified_piece(0, pieces[0].clone()).unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let storage_cb = Arc::clone(&storage);
        let cb = Arc::new(PeerCallbacks {
            info_hash: meta.info_hash,
            peer_id: *b"-TS0001-INBOUND00000",
            trackers: Vec::new(),
            direct_bypass: false,
            proxy_url: None,
            disable_pex: false,
            disable_utp: false,
            enable_ipv6: false,
            disable_upload: false,
            download_limiter: None,
            upload_limiter: None,
            get_storage: Arc::new(move || Some(Arc::clone(&storage_cb))),
            on_metadata: Arc::new(|_| {}),
            on_discovered_peers: Arc::new(|_| {}),
            on_peer_token: None,
            on_peer_sample: None,
            on_peer_choke: None,
        });
        let g_sem = Arc::new(Semaphore::new(4));
        let t_sem = Arc::new(Semaphore::new(4));
        let (sh_tx, sh_rx) = tokio::sync::watch::channel(false);

        let srv = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let hs = read_inbound_handshake(&mut stream).await.unwrap();
            let _ = serve_inbound_peer(
                stream,
                hs,
                cb,
                g_sem.acquire_owned().await.unwrap(),
                t_sem.acquire_owned().await.unwrap(),
                sh_rx,
            )
            .await;
        });

        let mut client = TcpStream::connect(addr).await.unwrap();
        let my_hs = build_handshake(&meta.info_hash, b"-TS0001-LEECH0000000");
        client.write_all(&my_hs).await.unwrap();
        let mut srv_hs = [0u8; 68];
        client.read_exact(&mut srv_hs).await.unwrap();
        assert_eq!(&srv_hs[28..48], &meta.info_hash);

        let mut req = [0u8; 12];
        req[8..12].copy_from_slice(&(16384u32).to_be_bytes());
        send_bt_message(&mut client, 6, &req).await.unwrap();

        let got_piece = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Ok(Some((7, payload))) =
                    read_bt_message(&mut client, Duration::from_secs(2)).await
                {
                    break payload;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(&got_piece[8..], &pieces[0][..16384]);

        let _ = sh_tx.send(true);
        let _ = tokio::time::timeout(Duration::from_secs(1), srv).await;
    }

    #[tokio::test]
    async fn bep6_fast_have_all_before_metadata_and_reject_request_recovery() {
        let piece_len = 64 * 1024; // 4 blocks of 16 KiB
        let (meta, pieces) = build_large_test_torrent(1, piece_len);

        let storage_slot: Arc<StdMutex<Option<Arc<PieceStorage>>>> = Arc::new(StdMutex::new(None));
        let meta_ready = Arc::new(tokio::sync::Notify::new());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let meta_srv = Arc::clone(&meta);
        let pieces_srv = Arc::new(pieces.clone());

        let srv = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut peer_hs = [0u8; 68];
            stream.read_exact(&mut peer_hs).await.unwrap();
            assert_ne!(
                peer_hs[27] & 0x04,
                0,
                "client handshake must advertise BEP-6 Fast Extension bit (0x04)"
            );
            let mut my_hs = build_handshake(&meta_srv.info_hash, b"-TS0001-FASTSEED0000");
            my_hs[27] |= 0x04;
            stream.write_all(&my_hs).await.unwrap();

            let _ = send_ext_handshake(&mut stream, Some(meta_srv.raw_info.len()), true).await;
            // Send HaveAll (14) BEFORE metadata/storage exists on client!
            send_bt_message(&mut stream, 14, &[]).await.unwrap();
            send_bt_message(&mut stream, 1, &[]).await.unwrap(); // Unchoke

            let mut rejected_once = false;
            while let Ok(Some((id, payload))) =
                read_bt_message(&mut stream, Duration::from_secs(5)).await
            {
                if id == 20
                    && !payload.is_empty()
                    && payload[0] == LOCAL_UT_METADATA_ID
                    && let Ok(dict) = bencode::decode(&payload[1..])
                    && dict.get("msg_type").and_then(BValue::as_int) == Some(0)
                    && let Some(p_i64) = dict.get("piece").and_then(BValue::as_int)
                    && let Ok(p_idx) = usize::try_from(p_i64)
                {
                    let start = p_idx * METADATA_PIECE_SIZE;
                    let end = (start + METADATA_PIECE_SIZE).min(meta_srv.raw_info.len());
                    if start < meta_srv.raw_info.len() {
                        let mut hdr = BTreeMap::new();
                        hdr.insert(b"msg_type".to_vec(), BValue::Int(1));
                        hdr.insert(b"piece".to_vec(), BValue::Int(p_i64));
                        hdr.insert(
                            b"total_size".to_vec(),
                            BValue::Int(meta_srv.raw_info.len() as i64),
                        );
                        let mut resp = Vec::new();
                        resp.push(LOCAL_UT_METADATA_ID);
                        resp.extend_from_slice(&bencode::encode(&BValue::Dict(hdr)));
                        resp.extend_from_slice(&meta_srv.raw_info[start..end]);
                        let _ = send_bt_message(&mut stream, 20, &resp).await;
                    }
                } else if id == 6 && payload.len() == 12 {
                    let idx = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]])
                        as usize;
                    let begin = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]])
                        as usize;
                    let len = u32::from_be_bytes([payload[8], payload[9], payload[10], payload[11]])
                        as usize;
                    if idx == 0 && begin == 0 && !rejected_once {
                        rejected_once = true;
                        send_bt_message(&mut stream, 16, &payload).await.unwrap();
                        continue;
                    }
                    if let Some(p) = pieces_srv.get(idx)
                        && let Some(slice) = p.get(begin..begin + len)
                    {
                        let mut resp = Vec::with_capacity(8 + slice.len());
                        resp.extend_from_slice(&(idx as u32).to_be_bytes());
                        resp.extend_from_slice(&(begin as u32).to_be_bytes());
                        resp.extend_from_slice(slice);
                        if send_bt_message(&mut stream, 7, &resp).await.is_err() {
                            break;
                        }
                    }
                }
            }
        });

        let slot_get = Arc::clone(&storage_slot);
        let slot_meta = Arc::clone(&storage_slot);
        let meta_ready_cb = Arc::clone(&meta_ready);
        let cb = Arc::new(PeerCallbacks {
            info_hash: meta.info_hash,
            peer_id: *b"-TS0001-FASTCLNT0000",
            trackers: Vec::new(),
            direct_bypass: false,
            proxy_url: None,
            disable_pex: false,
            disable_utp: false,
            enable_ipv6: false,
            disable_upload: true,
            download_limiter: None,
            upload_limiter: None,
            get_storage: Arc::new(move || slot_get.lock().unwrap().clone()),
            on_metadata: Arc::new(move |m| {
                let st = PieceStorage::new(Arc::new(m), 2 * piece_len, 2, None);
                *slot_meta.lock().unwrap() = Some(st);
                meta_ready_cb.notify_waiters();
            }),
            on_discovered_peers: Arc::new(|_| {}),
            on_peer_token: None,
            on_peer_sample: None,
            on_peer_choke: None,
        });
        let g_sem = Arc::new(Semaphore::new(4));
        let t_sem = Arc::new(Semaphore::new(4));
        let (sh_tx, sh_rx) = tokio::sync::watch::channel(false);
        let peer_task = tokio::spawn(run_peer_session(
            addr,
            cb,
            g_sem.acquire_owned().await.unwrap(),
            t_sem.acquire_owned().await.unwrap(),
            sh_rx,
        ));

        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let notified = meta_ready.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if storage_slot.lock().unwrap().is_some() {
                    break;
                }
                notified.await;
            }
        })
        .await
        .expect("metadata must arrive via ut_metadata");

        let storage = storage_slot.lock().unwrap().clone().unwrap();
        let lease = storage.register_reader(0);
        // Must recover from RejectRequest on (0, 0) well below the 2s stall timeout!
        let got = storage
            .read_piece_slice_blocking(&lease, 0, 0, piece_len, Duration::from_millis(1200))
            .await
            .expect("HaveAll + RejectRequest recovery must complete promptly");
        assert_eq!(&got[..], &pieces[0][..]);

        let _ = sh_tx.send(true);
        let _ = tokio::time::timeout(Duration::from_secs(1), peer_task).await;
        srv.abort();
    }

    #[tokio::test]
    async fn peer_pipeline_respects_remote_reqq_cap_and_sends_cancel() {
        // 30 blocks = 480 KiB (> reqq=24, < 512 KiB so SHA-1 stays synchronous without sha1_sem contention).
        let piece_len = 30 * 16 * 1024;
        let (meta, pieces) = build_large_test_torrent(1, piece_len);
        let storage = PieceStorage::new(Arc::clone(&meta), 2 * piece_len, 2, None);
        let _lease = storage.register_reader(0);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let meta_srv = Arc::clone(&meta);
        let pieces_srv = Arc::new(pieces.clone());
        let storage_srv = Arc::clone(&storage);
        let held_begin = 29 * 16 * 1024;

        let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel::<(usize, usize, usize)>();
        let (max_inflight_tx, max_inflight_rx) = tokio::sync::oneshot::channel::<usize>();

        let srv = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut peer_hs = [0u8; 68];
            stream.read_exact(&mut peer_hs).await.unwrap();
            let my_hs = build_handshake(&meta_srv.info_hash, b"-TS0001-CAP24SEED000");
            stream.write_all(&my_hs).await.unwrap();

            // Advertise reqq: 24 in BEP-10 extended handshake.
            let mut m = BTreeMap::new();
            m.insert(
                b"ut_metadata".to_vec(),
                BValue::Int(i64::from(LOCAL_UT_METADATA_ID)),
            );
            let mut root = BTreeMap::new();
            root.insert(b"m".to_vec(), BValue::Dict(m));
            root.insert(b"reqq".to_vec(), BValue::Int(24));
            let enc = bencode::encode(&BValue::Dict(root));
            let mut ext_payload = Vec::with_capacity(1 + enc.len());
            ext_payload.push(0);
            ext_payload.extend_from_slice(&enc);
            send_bt_message(&mut stream, 20, &ext_payload)
                .await
                .unwrap();
            send_bt_message(&mut stream, 5, &[0b1000_0000])
                .await
                .unwrap();
            send_bt_message(&mut stream, 1, &[]).await.unwrap(); // Unchoke

            let mut in_flight: std::collections::HashSet<(usize, usize)> =
                std::collections::HashSet::new();
            let mut max_seen = 0usize;
            let mut initial_flushed = false;
            let mut hedge_triggered = false;
            let mut cancel_tx = Some(cancel_tx);

            loop {
                let Ok(Some((id, payload))) =
                    read_bt_message(&mut stream, Duration::from_secs(5)).await
                else {
                    break;
                };
                match id {
                    6 if payload.len() == 12 => {
                        let idx =
                            u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]])
                                as usize;
                        let begin =
                            u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]])
                                as usize;
                        let _len =
                            u32::from_be_bytes([payload[8], payload[9], payload[10], payload[11]])
                                as usize;
                        in_flight.insert((idx, begin));
                        max_seen = max_seen.max(in_flight.len());
                        assert!(
                            in_flight.len() <= 24,
                            "client exceeded remote reqq=24 limit: {} in flight",
                            in_flight.len()
                        );

                        if begin != held_begin {
                            let should_flush_initial = !initial_flushed && in_flight.len() == 16;
                            if should_flush_initial || max_seen >= 24 {
                                if should_flush_initial {
                                    initial_flushed = true;
                                }
                                let keys: Vec<(usize, usize)> = in_flight
                                    .iter()
                                    .copied()
                                    .filter(|&(_, b)| b != held_begin)
                                    .collect();
                                let limit = if should_flush_initial { 3 } else { keys.len() };
                                for (f_idx, f_begin) in keys.into_iter().take(limit) {
                                    in_flight.remove(&(f_idx, f_begin));
                                    let mut resp = Vec::with_capacity(8 + 16384);
                                    resp.extend_from_slice(&(f_idx as u32).to_be_bytes());
                                    resp.extend_from_slice(&(f_begin as u32).to_be_bytes());
                                    resp.extend_from_slice(
                                        &pieces_srv[f_idx][f_begin..f_begin + 16384],
                                    );
                                    send_bt_message(&mut stream, 7, &resp).await.unwrap();
                                }
                            }
                        } else if !hedge_triggered {
                            hedge_triggered = true;
                            // Flush any queued non-held requests first so only held_begin remains.
                            let to_flush: Vec<(usize, usize)> = in_flight
                                .iter()
                                .copied()
                                .filter(|&(_, b)| b != held_begin)
                                .collect();
                            for (f_idx, f_begin) in to_flush {
                                in_flight.remove(&(f_idx, f_begin));
                                let mut resp = Vec::with_capacity(8 + 16384);
                                resp.extend_from_slice(&(f_idx as u32).to_be_bytes());
                                resp.extend_from_slice(&(f_begin as u32).to_be_bytes());
                                resp.extend_from_slice(
                                    &pieces_srv[f_idx][f_begin..f_begin + 16384],
                                );
                                send_bt_message(&mut stream, 7, &resp).await.unwrap();
                            }
                            // Another peer wins the hedge for held_begin!
                            let hedge_peer = storage_srv.alloc_peer_token();
                            let outcome = storage_srv.submit_block(
                                hedge_peer,
                                0,
                                held_begin,
                                &pieces_srv[0][held_begin..held_begin + 16384],
                            );
                            assert!(matches!(
                                outcome,
                                BlockSubmitOutcome::Accepted | BlockSubmitOutcome::PieceCompleted
                            ));
                        }
                    }
                    8 if payload.len() == 12 => {
                        let idx =
                            u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]])
                                as usize;
                        let begin =
                            u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]])
                                as usize;
                        let len =
                            u32::from_be_bytes([payload[8], payload[9], payload[10], payload[11]])
                                as usize;
                        if let Some(tx) = cancel_tx.take() {
                            let _ = tx.send((idx, begin, len));
                        }
                        break;
                    }
                    _ => {}
                }
            }
            let _ = max_inflight_tx.send(max_seen);
        });

        let storage_cb = Arc::clone(&storage);
        let cb = Arc::new(PeerCallbacks {
            info_hash: meta.info_hash,
            peer_id: *b"-TS0001-CAP24CLNT000",
            trackers: Vec::new(),
            direct_bypass: false,
            proxy_url: None,
            disable_pex: false,
            disable_utp: false,
            enable_ipv6: false,
            disable_upload: true,
            download_limiter: None,
            upload_limiter: None,
            get_storage: Arc::new(move || Some(Arc::clone(&storage_cb))),
            on_metadata: Arc::new(|_| {}),
            on_discovered_peers: Arc::new(|_| {}),
            on_peer_token: None,
            on_peer_sample: None,
            on_peer_choke: None,
        });
        let g_sem = Arc::new(Semaphore::new(4));
        let t_sem = Arc::new(Semaphore::new(4));
        let (sh_tx, sh_rx) = tokio::sync::watch::channel(false);
        let peer_task = tokio::spawn(run_peer_session(
            addr,
            cb,
            g_sem.acquire_owned().await.unwrap(),
            t_sem.acquire_owned().await.unwrap(),
            sh_rx,
        ));

        let cancelled = tokio::time::timeout(Duration::from_secs(3), cancel_rx)
            .await
            .expect("client must send BEP-3 Cancel (8) when hedge wins")
            .expect("cancel channel dropped");
        assert_eq!(cancelled, (0, held_begin, 16384));

        let max_seen = tokio::time::timeout(Duration::from_secs(1), max_inflight_rx)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            max_seen, 24,
            "pipeline should ramp up to remote reqq=24 and never exceed it"
        );

        let _ = sh_tx.send(true);
        let _ = tokio::time::timeout(Duration::from_secs(1), peer_task).await;
        srv.abort();
    }
}
