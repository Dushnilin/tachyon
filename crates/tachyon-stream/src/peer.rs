//! Pure-Rust BitTorrent Peer Wire Protocol (BEP-3, BEP-10, BEP-9 ut_metadata, BEP-11 ut_pex)
//! with global + per-torrent connection caps for router conntrack protection.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::OwnedSemaphorePermit;

use crate::bencode::{self, BValue};
use crate::metainfo::{TorrentMeta, parse_info_dict_bytes};
use crate::net_mark::connect_tcp_marked;
use crate::sha1::Sha1;
use crate::storage::PieceStorage;
use crate::tracker::parse_compact_peers_v4;

const BT_HEADER: &[u8; 20] = b"\x13BitTorrent protocol";
const BLOCK_SIZE: usize = 16 * 1024;
const MAX_IN_FLIGHT_BLOCKS: usize = 32;
const PIECE_STALL_TIMEOUT: Duration = Duration::from_secs(15);
const CHOKED_NEED_WORK_TIMEOUT: Duration = Duration::from_secs(35);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(45);
const METADATA_PIECE_SIZE: usize = 16 * 1024;
const LOCAL_UT_METADATA_ID: u8 = 1;
const LOCAL_UT_PEX_ID: u8 = 2;

pub struct PeerCallbacks {
    pub info_hash: [u8; 20],
    pub peer_id: [u8; 20],
    pub trackers: Vec<String>,
    pub direct_bypass: bool,
    pub get_storage: Arc<dyn Fn() -> Option<Arc<PieceStorage>> + Send + Sync>,
    pub on_metadata: Arc<dyn Fn(TorrentMeta) + Send + Sync>,
    pub on_discovered_peers: Arc<dyn Fn(Vec<SocketAddr>) + Send + Sync>,
}

fn build_handshake(info_hash: &[u8; 20], peer_id: &[u8; 20]) -> [u8; 68] {
    let mut pkt = [0u8; 68];
    pkt[..20].copy_from_slice(BT_HEADER);
    // BEP-10 Extension Protocol bit (byte 5 bit 4 = 0x10)
    pkt[25] = 0x10;
    pkt[28..48].copy_from_slice(info_hash);
    pkt[48..68].copy_from_slice(peer_id);
    pkt
}

async fn send_bt_message(stream: &mut TcpStream, msg_id: u8, payload: &[u8]) -> Result<()> {
    let len = (1 + payload.len()) as u32;
    let mut frame = Vec::with_capacity(4 + 1 + payload.len());
    frame.extend_from_slice(&len.to_be_bytes());
    frame.push(msg_id);
    frame.extend_from_slice(payload);
    tokio::time::timeout(Duration::from_secs(5), stream.write_all(&frame)).await??;
    Ok(())
}

async fn send_ext_handshake(stream: &mut TcpStream, metadata_size: Option<usize>) -> Result<()> {
    let mut m = BTreeMap::new();
    m.insert(
        b"ut_metadata".to_vec(),
        BValue::Int(i64::from(LOCAL_UT_METADATA_ID)),
    );
    m.insert(b"ut_pex".to_vec(), BValue::Int(i64::from(LOCAL_UT_PEX_ID)));

    let mut root = BTreeMap::new();
    root.insert(b"m".to_vec(), BValue::Dict(m));
    root.insert(b"v".to_vec(), BValue::Bytes(b"tachyon-stream 0.1".to_vec()));
    if let Some(sz) = metadata_size {
        root.insert(b"metadata_size".to_vec(), BValue::Int(sz as i64));
    }

    let encoded = bencode::encode(&BValue::Dict(root));
    let mut payload = Vec::with_capacity(1 + encoded.len());
    payload.push(0); // ext handshake id = 0
    payload.extend_from_slice(&encoded);
    send_bt_message(stream, 20, &payload).await
}

async fn send_ut_metadata_request(
    stream: &mut TcpStream,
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

async fn send_keepalive(stream: &mut TcpStream) -> Result<()> {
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

    async fn read_next_frame(&mut self, stream: &mut TcpStream) -> Result<(u8, Vec<u8>)> {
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
async fn read_bt_message(
    stream: &mut TcpStream,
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

struct InFlightPiece {
    piece_idx: usize,
    total_len: usize,
    buf: Vec<u8>,
    received_blocks: Vec<bool>,
    requested_blocks: Vec<bool>,
    num_blocks: usize,
    completed_blocks: usize,
    in_flight_blocks: usize,
    last_progress: tokio::time::Instant,
    storage: Arc<PieceStorage>,
}

impl Drop for InFlightPiece {
    fn drop(&mut self) {
        if self.completed_blocks < self.num_blocks {
            self.storage.release_in_flight(self.piece_idx);
        }
    }
}

impl InFlightPiece {
    fn new(storage: Arc<PieceStorage>, piece_idx: usize) -> Self {
        let total_len = storage.meta.piece_size(piece_idx);
        let num_blocks = total_len.div_ceil(BLOCK_SIZE).max(1);
        Self {
            piece_idx,
            total_len,
            buf: vec![0u8; total_len],
            received_blocks: vec![false; num_blocks],
            requested_blocks: vec![false; num_blocks],
            num_blocks,
            completed_blocks: 0,
            in_flight_blocks: 0,
            last_progress: tokio::time::Instant::now(),
            storage,
        }
    }

    async fn pump_requests(&mut self, stream: &mut TcpStream) -> Result<bool> {
        let mut sent_any = false;
        for block_idx in 0..self.num_blocks {
            if self.in_flight_blocks >= MAX_IN_FLIGHT_BLOCKS {
                break;
            }
            if self.received_blocks[block_idx] || self.requested_blocks[block_idx] {
                continue;
            }
            let begin = block_idx * BLOCK_SIZE;
            let len = (self.total_len - begin).min(BLOCK_SIZE);
            let mut req = [0u8; 12];
            req[0..4].copy_from_slice(&(self.piece_idx as u32).to_be_bytes());
            req[4..8].copy_from_slice(&(begin as u32).to_be_bytes());
            req[8..12].copy_from_slice(&(len as u32).to_be_bytes());
            send_bt_message(stream, 6, &req).await?;
            self.requested_blocks[block_idx] = true;
            self.in_flight_blocks += 1;
            sent_any = true;
        }
        Ok(sent_any)
    }

    fn apply_block(&mut self, begin: usize, block: &[u8]) -> (bool, bool) {
        if begin + block.len() > self.total_len || !begin.is_multiple_of(BLOCK_SIZE) {
            return (false, false);
        }
        let b_idx = begin / BLOCK_SIZE;
        if b_idx >= self.num_blocks {
            return (false, false);
        }
        self.buf[begin..begin + block.len()].copy_from_slice(block);
        let is_new = !self.received_blocks[b_idx];
        if is_new {
            self.received_blocks[b_idx] = true;
            self.completed_blocks += 1;
            if self.requested_blocks[b_idx] {
                self.in_flight_blocks = self.in_flight_blocks.saturating_sub(1);
            }
            self.last_progress = tokio::time::Instant::now();
        }
        (is_new, self.completed_blocks >= self.num_blocks)
    }
}

/// Run a single bounded outbound BitTorrent peer session until cancellation, EOF, or error.
pub async fn run_peer_session(
    addr: SocketAddr,
    cb: Arc<PeerCallbacks>,
    _global_permit: OwnedSemaphorePermit,
    _torrent_permit: OwnedSemaphorePermit,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
    let mut stream = connect_tcp_marked(addr, cb.direct_bypass, Duration::from_secs(4)).await?;
    let _ = stream.set_nodelay(true);

    let hs = build_handshake(&cb.info_hash, &cb.peer_id);
    tokio::time::timeout(Duration::from_secs(4), stream.write_all(&hs)).await??;

    let mut peer_hs = [0u8; 68];
    tokio::time::timeout(Duration::from_secs(4), stream.read_exact(&mut peer_hs)).await??;
    if &peer_hs[..20] != BT_HEADER || peer_hs[28..48] != cb.info_hash {
        bail!("peer handshake mismatch from {addr}");
    }
    let peer_supports_ext = (peer_hs[25] & 0x10) != 0;
    if peer_supports_ext {
        let meta_sz = (cb.get_storage)().map(|s| s.meta.raw_info.len());
        let _ = send_ext_handshake(&mut stream, meta_sz).await;
    }

    // Always express interest so peer unchokes us for streaming
    send_bt_message(&mut stream, 2, &[]).await?;

    let mut peer_choking = true;
    let mut choked_since = Some(tokio::time::Instant::now());
    let mut last_tx_at = tokio::time::Instant::now();
    let mut peer_has: Vec<bool> = Vec::new();
    let mut active_piece: Option<InFlightPiece> = None;
    let mut frame_reader = PeerFrameReader::new();
    let mut maint_tick = tokio::time::interval(Duration::from_secs(5));
    maint_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    maint_tick.tick().await;

    // BEP-9 metadata assembly state
    let mut peer_ut_metadata_id: Option<u8> = None;
    let mut peer_metadata_size: usize = 0;
    let mut meta_chunks: HashMap<usize, Vec<u8>> = HashMap::new();
    let mut meta_requested = false;

    loop {
        if *shutdown_rx.borrow() {
            return Ok(());
        }
        let storage_opt = (cb.get_storage)();
        if let Some(ref storage) = storage_opt
            && storage.is_closed()
        {
            return Ok(());
        }

        // Request metadata if needed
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

        // Register work_ready waiter BEFORE pick_next_piece so no wakeup is lost.
        let work_notify_storage = if !peer_choking && active_piece.is_none() {
            storage_opt.clone()
        } else {
            None
        };
        let mut work_fut = std::pin::pin!(async {
            if let Some(ref st) = work_notify_storage {
                st.work_ready.notified().await;
            } else {
                std::future::pending::<()>().await;
            }
        });

        // Start downloading next prioritized piece if unchoked and idle
        if !peer_choking
            && active_piece.is_none()
            && let Some(ref storage) = storage_opt
        {
            let total = storage.meta.piece_hashes.len();
            if peer_has.len() < total {
                peer_has.resize(total, false);
            }
            if let Some(next_idx) = storage.pick_next_piece(&peer_has) {
                let mut inflight = InFlightPiece::new(Arc::clone(storage), next_idx);
                if inflight.pump_requests(&mut stream).await? {
                    last_tx_at = tokio::time::Instant::now();
                }
                active_piece = Some(inflight);
            }
        }

        let (id, payload) = tokio::select! {
            _ = shutdown_rx.changed() => return Ok(()),
            () = &mut work_fut, if !peer_choking && active_piece.is_none() => {
                continue;
            }
            _ = maint_tick.tick() => {
                if let Some(ref inf) = active_piece
                    && inf.last_progress.elapsed() >= PIECE_STALL_TIMEOUT
                {
                    drop(active_piece.take());
                    bail!("peer piece transfer stalled");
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
                continue;
            }
            res = frame_reader.read_next_frame(&mut stream) => {
                res?
            }
        };

        match id {
            0 => {
                peer_choking = true;
                if choked_since.is_none() {
                    choked_since = Some(tokio::time::Instant::now());
                }
                // BEP-3: Choke discards all pending block requests on the remote peer;
                // release the piece from `in_flight` immediately so unchoked peers can fetch it.
                active_piece = None;
            }
            1 => {
                peer_choking = false;
                choked_since = None;
            }
            4 if payload.len() >= 4 => {
                let idx =
                    u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
                if idx >= peer_has.len() && idx < 2_000_000 {
                    peer_has.resize(idx + 1, false);
                }
                if let Some(slot) = peer_has.get_mut(idx) {
                    *slot = true;
                }
            }
            5 => {
                peer_has.clear();
                for byte in &payload {
                    for bit in (0..8).rev() {
                        peer_has.push(((byte >> bit) & 1) != 0);
                    }
                }
            }
            7 if payload.len() >= 8 => {
                let idx =
                    u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
                let begin =
                    u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
                let block = &payload[8..];
                let (accepted_new, finished) = if let Some(ref mut inf) = active_piece
                    && inf.piece_idx == idx
                {
                    inf.apply_block(begin, block)
                } else {
                    (false, false)
                };
                if finished {
                    if let Some(mut inf) = active_piece.take() {
                        let buf = std::mem::take(&mut inf.buf);
                        let storage = Arc::clone(&inf.storage);
                        let piece_idx = inf.piece_idx;
                        drop(inf);
                        let _ = storage.store_verified_piece(piece_idx, buf);
                    }
                } else if accepted_new
                    && !peer_choking
                    && let Some(ref mut inf) = active_piece
                    && inf.pump_requests(&mut stream).await?
                {
                    last_tx_at = tokio::time::Instant::now();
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
                    && let Ok(dict) = bencode::decode(body)
                    && let Some(added) = dict.get("added").and_then(BValue::as_bytes)
                {
                    let new_peers = parse_compact_peers_v4(added);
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
                        let _ = send_ext_handshake(&mut stream, Some(meta_c.raw_info.len())).await;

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
            let _ = send_ext_handshake(&mut stream, Some(meta_srv.raw_info.len())).await;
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
            get_storage: Arc::new(move || Some(Arc::clone(&storage_cb))),
            on_metadata: Arc::new(|_| {}),
            on_discovered_peers: Arc::new(|_| {}),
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
}
