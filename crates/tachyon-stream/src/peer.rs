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
    num_blocks: usize,
    completed_blocks: usize,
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
            num_blocks,
            completed_blocks: 0,
            storage,
        }
    }

    async fn send_requests(&self, stream: &mut TcpStream) -> Result<()> {
        for block_idx in 0..self.num_blocks {
            let begin = block_idx * BLOCK_SIZE;
            let len = (self.total_len - begin).min(BLOCK_SIZE);
            let mut req = [0u8; 12];
            req[0..4].copy_from_slice(&(self.piece_idx as u32).to_be_bytes());
            req[4..8].copy_from_slice(&(begin as u32).to_be_bytes());
            req[8..12].copy_from_slice(&(len as u32).to_be_bytes());
            send_bt_message(stream, 6, &req).await?;
        }
        Ok(())
    }

    fn apply_block(&mut self, begin: usize, block: &[u8]) -> bool {
        if begin + block.len() > self.total_len || !begin.is_multiple_of(BLOCK_SIZE) {
            return false;
        }
        let b_idx = begin / BLOCK_SIZE;
        if b_idx >= self.num_blocks {
            return false;
        }
        self.buf[begin..begin + block.len()].copy_from_slice(block);
        if !self.received_blocks[b_idx] {
            self.received_blocks[b_idx] = true;
            self.completed_blocks += 1;
        }
        self.completed_blocks >= self.num_blocks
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
    let mut peer_has: Vec<bool> = Vec::new();
    let mut active_piece: Option<InFlightPiece> = None;

    // BEP-9 metadata assembly state
    let mut peer_ut_metadata_id: Option<u8> = None;
    let mut peer_metadata_size: usize = 0;
    let mut meta_chunks: HashMap<usize, Vec<u8>> = HashMap::new();
    let mut meta_requested = false;

    loop {
        if *shutdown_rx.borrow() {
            return Ok(());
        }
        if let Some(storage) = (cb.get_storage)()
            && storage.is_closed()
        {
            return Ok(());
        }

        // Request metadata if needed
        if (cb.get_storage)().is_none()
            && let Some(ext_id) = peer_ut_metadata_id
            && peer_metadata_size > 0
            && !meta_requested
        {
            meta_requested = true;
            let count = peer_metadata_size.div_ceil(METADATA_PIECE_SIZE);
            for i in 0..count {
                let _ = send_ut_metadata_request(&mut stream, ext_id, i).await;
            }
        }

        // Start downloading next prioritized piece if unchoked and idle
        if !peer_choking
            && active_piece.is_none()
            && let Some(storage) = (cb.get_storage)()
        {
            let total = storage.meta.piece_hashes.len();
            if peer_has.len() < total {
                peer_has.resize(total, false);
            }
            if let Some(next_idx) = storage.pick_next_piece(&peer_has) {
                let inflight = InFlightPiece::new(Arc::clone(&storage), next_idx);
                inflight.send_requests(&mut stream).await?;
                active_piece = Some(inflight);
            }
        }

        let msg_opt = tokio::select! {
            _ = shutdown_rx.changed() => return Ok(()),
            res = read_bt_message(&mut stream, Duration::from_secs(12)) => {
                match res {
                    Ok(v) => v,
                    Err(e) => {
                        // Timed out waiting on idle peer: re-check scheduler
                        if e.to_string().contains("deadline has elapsed") {
                            continue;
                        }
                        return Err(e);
                    }
                }
            }
        };

        let Some((id, payload)) = msg_opt else {
            continue;
        };

        match id {
            0 => peer_choking = true,
            1 => peer_choking = false,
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
                let finished = if let Some(ref mut inf) = active_piece
                    && inf.piece_idx == idx
                {
                    inf.apply_block(begin, block)
                } else {
                    false
                };
                if finished && let Some(inf) = active_piece.take() {
                    let buf = inf.buf.clone();
                    let storage = Arc::clone(&inf.storage);
                    let piece_idx = inf.piece_idx;
                    drop(inf);
                    let _ = storage.store_verified_piece(piece_idx, buf);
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
