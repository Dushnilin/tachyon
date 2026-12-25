//! Deterministic loopback benchmark suite for `tachyon-stream` KPIs.

#![recursion_limit = "256"]

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use tachyon_stream::bencode::{self, BValue};
use tachyon_stream::engine::{PreemptPolicy, StreamEngine, StreamSettings, TorrentExtra};
use tachyon_stream::http_api::serve_http;
use tachyon_stream::metainfo::{TorrentMeta, parse_torrent_bytes};
use tachyon_stream::sha1::Sha1;
use tachyon_stream::storage::{PieceStorage, READER_IDLE_PARK_AFTER};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

const KIB: usize = 1024;
const MIB: usize = 1024 * 1024;
const BLOCK_LEN: usize = 16 * KIB;

#[inline]
fn pattern_byte(offset: usize) -> u8 {
    let x = (offset as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    ((x ^ (x >> 27) ^ (x >> 13)) & 0xFF) as u8
}

fn fill_pattern(buf: &mut [u8], base_offset: usize) {
    for (i, b) in buf.iter_mut().enumerate() {
        *b = pattern_byte(base_offset + i);
    }
}

fn verify_pattern(base_offset: usize, data: &[u8]) -> bool {
    for (i, &b) in data.iter().enumerate() {
        if b != pattern_byte(base_offset + i) {
            return false;
        }
    }
    true
}

fn percentile_ms(samples: &[f64], pct: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let clamped = pct.clamp(0.0, 100.0);
    let rank = ((sorted.len() as f64) * (clamped / 100.0)).ceil() as usize;
    let idx = rank.saturating_sub(1).min(sorted.len() - 1);
    sorted[idx]
}

struct SyntheticTorrent {
    meta: TorrentMeta,
    raw_torrent: Vec<u8>,
    pieces: Arc<Vec<Vec<u8>>>,
}

fn build_synthetic_torrent(
    name: &str,
    num_pieces: usize,
    piece_len: usize,
    announce_url: Option<&str>,
) -> SyntheticTorrent {
    let total_size = num_pieces * piece_len;
    let mut pieces_hashes = Vec::with_capacity(num_pieces * 20);
    let mut pieces = Vec::with_capacity(num_pieces);
    for idx in 0..num_pieces {
        let mut chunk = vec![0u8; piece_len];
        fill_pattern(&mut chunk, idx * piece_len);
        pieces_hashes.extend_from_slice(&Sha1::digest(&chunk));
        pieces.push(chunk);
    }

    let mut info = BTreeMap::new();
    info.insert(b"length".to_vec(), BValue::Int(total_size as i64));
    info.insert(b"name".to_vec(), BValue::Bytes(name.as_bytes().to_vec()));
    info.insert(b"piece length".to_vec(), BValue::Int(piece_len as i64));
    info.insert(b"pieces".to_vec(), BValue::Bytes(pieces_hashes));

    let mut root = BTreeMap::new();
    if let Some(url) = announce_url {
        root.insert(b"announce".to_vec(), BValue::Bytes(url.as_bytes().to_vec()));
    }
    root.insert(b"info".to_vec(), BValue::Dict(info));
    let raw_torrent = bencode::encode(&BValue::Dict(root));
    let meta = parse_torrent_bytes(&raw_torrent).expect("valid synthetic torrent");
    SyntheticTorrent {
        meta,
        raw_torrent,
        pieces: Arc::new(pieces),
    }
}

fn fast_settings(cache_mb: usize, responsive_mode: bool) -> StreamSettings {
    StreamSettings {
        cache_size_mb: cache_mb,
        readahead_pieces: 8,
        connections_limit: 4,
        max_total_peers: 16,
        enable_dht: false,
        enable_lpd: false,
        disable_pex: true,
        disable_utp: true,
        disable_upload: true,
        retrackers_mode: 0,
        responsive_mode,
        ..StreamSettings::default()
    }
}

async fn spawn_mock_tracker(peer_addr: SocketAddr) -> (SocketAddr, watch::Sender<bool>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock tracker");
    let addr = listener.local_addr().expect("tracker local_addr");
    let (stop_tx, mut stop_rx) = watch::channel(false);

    let mut compact = Vec::with_capacity(6);
    if let SocketAddr::V4(v4) = peer_addr {
        compact.extend_from_slice(&v4.ip().octets());
        compact.extend_from_slice(&v4.port().to_be_bytes());
    }
    let mut dict = BTreeMap::new();
    dict.insert(b"interval".to_vec(), BValue::Int(60));
    dict.insert(b"peers".to_vec(), BValue::Bytes(compact));
    let body = bencode::encode(&BValue::Dict(dict));
    let mut resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    resp.extend_from_slice(&body);
    let resp = Arc::new(resp);

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = stop_rx.changed() => break,
                accepted = listener.accept() => {
                    let Ok((mut s, _)) = accepted else { break };
                    let resp_c = Arc::clone(&resp);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 1024];
                        let _ = s.read(&mut buf).await;
                        let _ = s.write_all(&resp_c).await;
                    });
                }
            }
        }
    });

    (addr, stop_tx)
}

async fn spawn_bep3_seeder(
    info_hash: [u8; 20],
    pieces: Arc<Vec<Vec<u8>>>,
    block_delay: Duration,
    reqq: usize,
) -> (SocketAddr, watch::Sender<bool>, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock seeder");
    let addr = listener.local_addr().expect("seeder local_addr");
    let (stop_tx, mut stop_rx) = watch::channel(false);
    let disconnected = Arc::new(AtomicBool::new(false));
    let disconnected_srv = Arc::clone(&disconnected);

    tokio::spawn(async move {
        loop {
            let stream = tokio::select! {
                _ = stop_rx.changed() => break,
                accepted = listener.accept() => {
                    match accepted {
                        Ok((s, _)) => s,
                        Err(_) => break,
                    }
                }
            };
            let _ = stream.set_nodelay(true);
            let pieces_c = Arc::clone(&pieces);
            let mut conn_stop = stop_rx.clone();
            let disc_c = Arc::clone(&disconnected_srv);

            tokio::spawn(async move {
                let _ = serve_bep3_conn(
                    stream,
                    info_hash,
                    &pieces_c,
                    block_delay,
                    reqq,
                    &mut conn_stop,
                )
                .await;
                disc_c.store(true, Ordering::Relaxed);
            });
        }
    });

    (addr, stop_tx, disconnected)
}

async fn serve_bep3_conn(
    mut stream: TcpStream,
    info_hash: [u8; 20],
    pieces: &[Vec<u8>],
    block_delay: Duration,
    reqq: usize,
    stop_rx: &mut watch::Receiver<bool>,
) -> Result<()> {
    let mut peer_hs = [0u8; 68];
    stream.read_exact(&mut peer_hs).await?;

    let mut my_hs = [0u8; 68];
    my_hs[..20].copy_from_slice(b"\x13BitTorrent protocol");
    my_hs[25] = 0x10; // BEP-10
    my_hs[27] = 0x04; // BEP-6
    my_hs[28..48].copy_from_slice(&info_hash);
    my_hs[48..68].copy_from_slice(b"-TS0100-BENCHSEED000");
    stream.write_all(&my_hs).await?;

    // Send BEP-10 extended handshake with configured reqq.
    let mut ext_dict = BTreeMap::new();
    ext_dict.insert(b"m".to_vec(), BValue::Dict(BTreeMap::new()));
    ext_dict.insert(b"reqq".to_vec(), BValue::Int(reqq as i64));
    let ext_enc = bencode::encode(&BValue::Dict(ext_dict));
    let mut ext_frame = Vec::with_capacity(6 + ext_enc.len());
    ext_frame.extend_from_slice(&((2 + ext_enc.len()) as u32).to_be_bytes());
    ext_frame.push(20);
    ext_frame.push(0);
    ext_frame.extend_from_slice(&ext_enc);
    stream.write_all(&ext_frame).await?;

    // Send full bitfield + unchoke.
    let bf_len = pieces.len().div_ceil(8);
    let mut bf = vec![0xffu8; bf_len];
    let rem_bits = pieces.len() % 8;
    if rem_bits != 0 {
        let mask = 0xffu8 << (8 - rem_bits);
        if let Some(last) = bf.last_mut() {
            *last = mask;
        }
    }
    let mut bf_msg = Vec::with_capacity(5 + bf.len());
    bf_msg.extend_from_slice(&((1 + bf.len()) as u32).to_be_bytes());
    bf_msg.push(5);
    bf_msg.extend_from_slice(&bf);
    stream.write_all(&bf_msg).await?;
    stream.write_all(&[0, 0, 0, 1, 1]).await?; // unchoke

    let mut body_buf = Vec::with_capacity(256);
    let mut resp_buf = Vec::with_capacity(13 + BLOCK_LEN);
    loop {
        let mut len_buf = [0u8; 4];
        tokio::select! {
            _ = stop_rx.changed() => break,
            res = stream.read_exact(&mut len_buf) => {
                if res.is_err() {
                    break;
                }
            }
        }
        let msg_len = u32::from_be_bytes(len_buf) as usize;
        if msg_len == 0 {
            continue;
        }
        if msg_len > 4 * MIB {
            bail!("oversized peer message");
        }
        body_buf.resize(msg_len, 0);
        stream.read_exact(&mut body_buf).await?;
        if body_buf[0] == 6 && body_buf.len() == 13 {
            if !block_delay.is_zero() {
                tokio::time::sleep(block_delay).await;
            }
            let idx =
                u32::from_be_bytes([body_buf[1], body_buf[2], body_buf[3], body_buf[4]]) as usize;
            let begin =
                u32::from_be_bytes([body_buf[5], body_buf[6], body_buf[7], body_buf[8]]) as usize;
            let rlen = u32::from_be_bytes([body_buf[9], body_buf[10], body_buf[11], body_buf[12]])
                as usize;
            if let Some(piece) = pieces.get(idx)
                && let Some(slice) = piece.get(begin..begin + rlen)
            {
                let frame_len = (9 + slice.len()) as u32;
                resp_buf.clear();
                resp_buf.extend_from_slice(&frame_len.to_be_bytes());
                resp_buf.push(7);
                resp_buf.extend_from_slice(&(idx as u32).to_be_bytes());
                resp_buf.extend_from_slice(&(begin as u32).to_be_bytes());
                resp_buf.extend_from_slice(slice);
                stream.write_all(&resp_buf).await?;
            }
        }
    }
    Ok(())
}

async fn read_http_head_and_first_body(
    stream: &mut TcpStream,
    buf: &mut Vec<u8>,
    t0: Instant,
) -> Result<(String, usize, f64)> {
    let mut tmp = [0u8; 8192];
    let head_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        let n = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut tmp)).await??;
        if n == 0 {
            bail!("unexpected EOF reading HTTP headers");
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let content_len = head
        .lines()
        .skip(1)
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            if k.trim().eq_ignore_ascii_case("content-length") {
                v.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);

    let after = buf.split_off(head_end + 4);
    *buf = after;

    if !buf.is_empty() || content_len == 0 {
        let ttfb_ms = t0.elapsed().as_secs_f64() * 1000.0;
        return Ok((head, content_len, ttfb_ms));
    }

    let n = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut tmp)).await??;
    if n == 0 {
        bail!("unexpected EOF before first body byte");
    }
    buf.extend_from_slice(&tmp[..n]);
    let ttfb_ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok((head, content_len, ttfb_ms))
}

async fn read_http_keepalive_body(
    stream: &mut TcpStream,
    leftover: &mut Vec<u8>,
    t0: Instant,
) -> Result<(String, Vec<u8>, f64)> {
    let mut buf = std::mem::take(leftover);
    let (head, content_len, ttfb_ms) = read_http_head_and_first_body(stream, &mut buf, t0).await?;
    let mut tmp = [0u8; 32 * 1024];
    while buf.len() < content_len {
        let n = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut tmp)).await??;
        if n == 0 {
            bail!("unexpected EOF reading HTTP body");
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    if buf.len() > content_len {
        *leftover = buf.split_off(content_len);
    }
    Ok((head, buf, ttfb_ms))
}

async fn bench_startup_echo() -> Result<f64> {
    let t0 = Instant::now();
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let engine = StreamEngine::new(addr.port(), None, true, fast_settings(8, true));
    let (stop_tx, stop_rx) = watch::channel(false);
    let eng_c = Arc::clone(&engine);
    let srv = tokio::spawn(async move {
        let _ = serve_http(listener, eng_c, stop_rx).await;
    });

    let mut sock = TcpStream::connect(addr).await?;
    let req = format!("GET /echo HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    sock.write_all(req.as_bytes()).await?;
    let mut raw = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), sock.read_to_end(&mut raw)).await??;
    let ms = t0.elapsed().as_secs_f64() * 1000.0;

    let text = String::from_utf8_lossy(&raw);
    if !text.contains("200 OK") || !text.contains("MatriX.152") {
        bail!("unexpected /echo response: {text}");
    }

    let _ = stop_tx.send(true);
    engine.shutdown();
    let _ = srv.await;
    Ok(ms)
}

async fn bench_dirty_prefix_once(
    piece_len: usize,
    block_delay: Duration,
    responsive_mode: bool,
) -> Result<(f64, bool)> {
    let dummy = build_synthetic_torrent("dirty.mkv", 1, piece_len, None);
    let (seed_addr, seed_stop, _) = spawn_bep3_seeder(
        dummy.meta.info_hash,
        Arc::clone(&dummy.pieces),
        block_delay,
        16,
    )
    .await;
    let (tr_addr, tr_stop) = spawn_mock_tracker(seed_addr).await;
    let announce = format!("http://{tr_addr}/announce");
    let tor = build_synthetic_torrent("dirty.mkv", 1, piece_len, Some(&announce));
    let hash_hex = tor.meta.hash_hex.clone();

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let http_addr = listener.local_addr()?;
    let engine = StreamEngine::new(
        http_addr.port(),
        None,
        true,
        fast_settings(8, responsive_mode),
    );
    engine
        .add_torrent("", TorrentExtra::default(), Some(&tor.raw_torrent), false)
        .await?;
    let (stop_tx, stop_rx) = watch::channel(false);
    let eng_c = Arc::clone(&engine);
    let srv = tokio::spawn(async move {
        let _ = serve_http(listener, eng_c, stop_rx).await;
    });

    let mut client = TcpStream::connect(http_addr).await?;
    let _ = client.set_nodelay(true);
    let req = format!(
        "GET /play/{hash_hex}/1 HTTP/1.1\r\nHost: {http_addr}\r\nRange: bytes=0-{}\r\nConnection: close\r\n\r\n",
        BLOCK_LEN - 1
    );
    let t0 = Instant::now();
    client.write_all(req.as_bytes()).await?;
    let mut leftover = Vec::new();
    let (head, body, ttfb_ms) = read_http_keepalive_body(&mut client, &mut leftover, t0).await?;
    if !head.contains("206 Partial Content") {
        bail!("dirty prefix expected 206, got:\n{head}");
    }
    let exact = body.len() == BLOCK_LEN && verify_pattern(0, &body);

    let _ = stop_tx.send(true);
    let _ = tr_stop.send(true);
    let _ = seed_stop.send(true);
    engine.shutdown();
    let _ = srv.await;
    Ok((ttfb_ms, exact))
}

async fn bench_sequential_and_seeks(quick: bool) -> Result<(f64, f64, bool, f64, f64, bool)> {
    let num_pieces = if quick { 16 } else { 64 };
    let piece_len = MIB;
    let cache_mb = if quick { 16 } else { 32 };
    let total_bytes = num_pieces * piece_len;

    let tor = build_synthetic_torrent("movie.mkv", num_pieces, piece_len, None);
    let (seed_addr, seed_stop, _) = spawn_bep3_seeder(
        tor.meta.info_hash,
        Arc::clone(&tor.pieces),
        Duration::ZERO,
        128,
    )
    .await;
    let (tr_addr, tr_stop) = spawn_mock_tracker(seed_addr).await;
    let announce = format!("http://{tr_addr}/announce");
    let mut root = bencode::decode(&tor.raw_torrent)?
        .as_dict()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("invalid synthetic torrent root"))?;
    root.insert(b"announce".to_vec(), BValue::Bytes(announce.into_bytes()));
    let raw_torrent = bencode::encode(&BValue::Dict(root));
    let hash_hex = tor.meta.hash_hex.clone();
    drop(tor);

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let http_addr = listener.local_addr()?;
    let engine = StreamEngine::new(http_addr.port(), None, true, fast_settings(cache_mb, true));
    engine
        .add_torrent("", TorrentExtra::default(), Some(&raw_torrent), false)
        .await?;
    let (stop_tx, stop_rx) = watch::channel(false);
    let eng_c = Arc::clone(&engine);
    let srv = tokio::spawn(async move {
        let _ = serve_http(listener, eng_c, stop_rx).await;
    });

    // Scenario 2: Cold sequential stream of full payload over HTTP.
    let mut seq_sock = TcpStream::connect(http_addr).await?;
    let _ = seq_sock.set_nodelay(true);
    let seq_req = format!(
        "GET /play/{hash_hex}/1 HTTP/1.1\r\nHost: {http_addr}\r\nConnection: close\r\n\r\n"
    );
    let t0 = Instant::now();
    seq_sock.write_all(seq_req.as_bytes()).await?;

    let mut body_buf = Vec::with_capacity(128 * KIB);
    let (head, content_len, cold_ttfb_ms) =
        read_http_head_and_first_body(&mut seq_sock, &mut body_buf, t0).await?;
    if !head.contains("200 OK") || content_len != total_bytes {
        bail!("sequential stream unexpected header ({content_len} != {total_bytes}):\n{head}");
    }

    let mut received = 0usize;
    let mut seq_exact = verify_pattern(0, &body_buf);
    received += body_buf.len();
    body_buf.clear();

    let mut chunk = vec![0u8; 64 * KIB];
    while received < total_bytes {
        let n = tokio::time::timeout(Duration::from_secs(20), seq_sock.read(&mut chunk)).await??;
        if n == 0 {
            bail!("unexpected EOF at {received}/{total_bytes}");
        }
        if seq_exact && !verify_pattern(received, &chunk[..n]) {
            seq_exact = false;
        }
        received += n;
    }
    let total_secs = t0.elapsed().as_secs_f64().max(1e-6);
    let throughput_mibs = (total_bytes as f64 / (MIB as f64)) / total_secs;
    drop(seq_sock);

    // Scenario 4: 20 rapid HTTP/1.1 keep-alive 256 KiB random-offset seeks over ONE socket.
    let seek_len = 256 * KIB;
    let max_offset = total_bytes - seek_len;
    let mut seek_sock = TcpStream::connect(http_addr).await?;
    let _ = seek_sock.set_nodelay(true);
    let mut leftover = Vec::new();
    let mut seek_times_ms = Vec::with_capacity(20);
    let mut seeks_exact = true;
    let mut rng_state: u64 = 0x517C_C1B7_2722_0A95;

    for i in 0..20usize {
        rng_state = rng_state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let offset = ((rng_state >> 16) as usize) % (max_offset + 1);
        let end = offset + seek_len - 1;
        let conn_hdr = if i + 1 == 20 { "close" } else { "keep-alive" };
        let req = format!(
            "GET /play/{hash_hex}/1 HTTP/1.1\r\nHost: {http_addr}\r\nRange: bytes={offset}-{end}\r\nConnection: {conn_hdr}\r\n\r\n"
        );
        let st = Instant::now();
        seek_sock.write_all(req.as_bytes()).await?;
        let (s_head, s_body, _) =
            read_http_keepalive_body(&mut seek_sock, &mut leftover, st).await?;
        let dt_ms = st.elapsed().as_secs_f64() * 1000.0;
        seek_times_ms.push(dt_ms);

        if !s_head.contains("206 Partial Content") {
            bail!("seek {i} expected 206, got:\n{s_head}");
        }
        if i + 1 < 20
            && !s_head
                .to_ascii_lowercase()
                .contains("connection: keep-alive")
        {
            bail!("seek {i} expected keep-alive header:\n{s_head}");
        }
        if s_body.len() != seek_len || !verify_pattern(offset, &s_body) {
            seeks_exact = false;
        }
    }

    let avg_ms = seek_times_ms.iter().sum::<f64>() / (seek_times_ms.len() as f64);
    let p95_ms = percentile_ms(&seek_times_ms, 95.0);

    let _ = stop_tx.send(true);
    let _ = tr_stop.send(true);
    let _ = seed_stop.send(true);
    engine.shutdown();
    let _ = srv.await;

    Ok((
        cold_ttfb_ms,
        throughput_mibs,
        seq_exact,
        avg_ms,
        p95_ms,
        seeks_exact,
    ))
}

async fn bench_slow_peer_preemption() -> Result<(bool, f64, bool)> {
    let piece_len = 64 * KIB;
    let num_pieces = 8usize;
    let total_size = piece_len * num_pieces;
    let tor = build_synthetic_torrent("preempt.mkv", num_pieces, piece_len, None);
    let hash_hex = tor.meta.hash_hex.clone();

    let (slow1_addr, slow1_stop, slow1_disc) = spawn_bep3_seeder(
        tor.meta.info_hash,
        Arc::clone(&tor.pieces),
        Duration::from_millis(800),
        16,
    )
    .await;
    let (slow2_addr, slow2_stop, slow2_disc) = spawn_bep3_seeder(
        tor.meta.info_hash,
        Arc::clone(&tor.pieces),
        Duration::from_millis(800),
        16,
    )
    .await;
    let (fast_addr, fast_stop, _) = spawn_bep3_seeder(
        tor.meta.info_hash,
        Arc::clone(&tor.pieces),
        Duration::ZERO,
        128,
    )
    .await;

    let mut settings = fast_settings(4, true);
    settings.connections_limit = 2;
    let engine = StreamEngine::new(0, None, true, settings);
    engine
        .add_torrent("", TorrentExtra::default(), Some(&tor.raw_torrent), false)
        .await?;
    let rt = engine
        .torrent_runtime(&hash_hex)
        .await
        .ok_or_else(|| anyhow::anyhow!("missing runtime"))?;
    rt.set_preempt_policy(PreemptPolicy {
        check_interval: Duration::from_millis(150),
        grace_period: Duration::from_millis(350),
        median_warmup: Duration::from_millis(150),
        choke_stall_timeout: Duration::from_millis(350),
        ..PreemptPolicy::default()
    });
    rt.add_known_peer(slow1_addr);
    rt.add_known_peer(slow2_addr);

    let st = rt
        .storage_arc()
        .await
        .ok_or_else(|| anyhow::anyhow!("missing storage"))?;
    let lease = st.register_reader(0);
    engine.ensure_swarm_started(&hash_hex).await?;

    tokio::time::timeout(Duration::from_secs(2), async {
        while rt.active_peer_count() < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;

    let t0 = Instant::now();
    rt.add_known_peer(fast_addr);

    let file = st
        .meta
        .select_file(None)
        .ok_or_else(|| anyhow::anyhow!("missing file"))?
        .clone();
    let mut scratch = Vec::with_capacity(64 * KIB);
    let mut pos = 0u64;
    let mut exact = true;
    while pos < total_size as u64 {
        let step = (64 * KIB).min((total_size as u64 - pos) as usize);
        scratch.clear();
        let n = StreamEngine::stream_file_chunk_into(
            &rt,
            &st,
            &lease,
            &file,
            pos,
            step,
            &mut scratch,
            Duration::from_secs(5),
        )
        .await?;
        if n == 0 {
            bail!("unexpected 0-byte read in preemption bench");
        }
        if !verify_pattern(pos as usize, &scratch[..n]) {
            exact = false;
        }
        pos += n as u64;
    }
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let evicted = slow1_disc.load(Ordering::Relaxed) || slow2_disc.load(Ordering::Relaxed);

    drop(lease);
    let _ = slow1_stop.send(true);
    let _ = slow2_stop.send(true);
    let _ = fast_stop.send(true);
    engine.shutdown();

    Ok((evicted, elapsed_ms, exact))
}

fn bench_idle_reader_parking() -> Result<(bool, bool, bool)> {
    let piece_len = 64 * KIB;
    let tor = build_synthetic_torrent("park.mkv", 6, piece_len, None);
    let storage = PieceStorage::new(Arc::new(tor.meta), 4 * piece_len, 2, None);

    let lease = storage.register_reader(0);
    let active_initially = storage.active_unparked_reader_count() == 1 && !lease.is_parked();

    for idx in [0usize, 4, 5, 1] {
        storage
            .store_verified_piece(idx, tor.pieces[idx].clone())
            .map_err(anyhow::Error::msg)?;
    }
    let _ = storage.evict_to_target(3 * piece_len);
    let pinned_while_active = storage.cache_pieces_snapshot().3.iter().any(|p| p.id == 0);

    let base = Instant::now();
    storage.set_reader_last_read_for_test(lease.reader_id(), base);
    storage.park_idle_readers_at(base + READER_IDLE_PARK_AFTER + Duration::from_secs(1));
    let parked_after_16s = lease.is_parked() && storage.active_unparked_reader_count() == 0;

    storage
        .store_verified_piece(5, tor.pieces[5].clone())
        .map_err(anyhow::Error::msg)?;
    let _ = storage.evict_to_target(3 * piece_len);
    let evicted_when_parked = !storage.cache_pieces_snapshot().3.iter().any(|p| p.id == 0);

    lease.set_position(0);
    let unparked_on_read = !lease.is_parked() && storage.active_unparked_reader_count() == 1;

    Ok((
        active_initially && pinned_while_active,
        parked_after_16s && evicted_when_parked,
        unparked_on_read,
    ))
}

struct RssSample {
    peak_mib: f64,
    current_mib: f64,
}

#[cfg(target_os = "linux")]
fn sample_rss() -> Option<RssSample> {
    let raw = std::fs::read_to_string("/proc/self/status").ok()?;
    let mut peak_kb = None;
    let mut curr_kb = None;
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            peak_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<usize>().ok());
        } else if let Some(rest) = line.strip_prefix("VmRSS:") {
            curr_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<usize>().ok());
        }
    }
    Some(RssSample {
        peak_mib: peak_kb? as f64 / 1024.0,
        current_mib: curr_kb? as f64 / 1024.0,
    })
}

#[cfg(target_os = "windows")]
fn sample_rss() -> Option<RssSample> {
    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut core::ffi::c_void,
            ppsmem_counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    let mut pmc = ProcessMemoryCounters {
        cb: core::mem::size_of::<ProcessMemoryCounters>() as u32,
        page_fault_count: 0,
        peak_working_set_size: 0,
        working_set_size: 0,
        quota_peak_paged_pool_usage: 0,
        quota_paged_pool_usage: 0,
        quota_peak_non_paged_pool_usage: 0,
        quota_non_paged_pool_usage: 0,
        pagefile_usage: 0,
        peak_pagefile_usage: 0,
    };
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            &raw mut pmc,
            core::mem::size_of::<ProcessMemoryCounters>() as u32,
        )
    };
    if ok == 0 {
        return None;
    }
    Some(RssSample {
        peak_mib: pmc.peak_working_set_size as f64 / (MIB as f64),
        current_mib: pmc.working_set_size as f64 / (MIB as f64),
    })
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn sample_rss() -> Option<RssSample> {
    None
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    let quick = std::env::args().any(|a| a == "--quick");
    let total_start = Instant::now();

    let startup_ms = bench_startup_echo().await?;

    let (seq_ttfb_ms, seq_mibs, seq_exact, seek_avg_ms, seek_p95_ms, seek_exact) =
        bench_sequential_and_seeks(quick).await?;

    let dirty_piece_len = if quick { MIB } else { 4 * MIB };
    let (dirty_on_ms, dirty_on_exact) =
        bench_dirty_prefix_once(dirty_piece_len, Duration::from_millis(15), true).await?;
    let (dirty_off_ms, dirty_off_exact) =
        bench_dirty_prefix_once(dirty_piece_len, Duration::from_millis(15), false).await?;
    let dirty_speedup = dirty_off_ms / dirty_on_ms.max(0.01);

    let (preempt_evicted, preempt_ms, preempt_exact) = bench_slow_peer_preemption().await?;

    let (park_pin_ok, park_evict_ok, unpark_ok) = bench_idle_reader_parking()?;
    let park_ok = park_pin_ok && park_evict_ok && unpark_ok;

    let rss_str = match sample_rss() {
        Some(r) => format!("peak {:.1} MiB / curr {:.1} MiB", r.peak_mib, r.current_mib),
        None => "N/A (non-linux)".to_string(),
    };
    let total_elapsed = total_start.elapsed().as_secs_f64();

    let mode_label = if quick { "quick" } else { "full" };
    let seq_label = if quick {
        "2. Sequential (16 MiB, 1MiB pc, 16M cap)"
    } else {
        "2. Sequential (64 MiB, 1MiB pc, 32M cap)"
    };
    let dirty_label = if quick {
        "3. Dirty prefix (1 MiB @ 15ms/16K)"
    } else {
        "3. Dirty prefix (4 MiB @ 15ms/16K)"
    };

    let c1 = format!("{startup_ms:>7.2} ms");
    let c2 = format!("TTFB {seq_ttfb_ms:>5.1} ms, {seq_mibs:>5.1} MiB/s");
    let c3 = format!("on {dirty_on_ms:>5.1} ms vs off {dirty_off_ms:>6.1} ms");
    let c4 = format!("avg {seek_avg_ms:>5.2} ms, p95 {seek_p95_ms:>5.2} ms");
    let c5 = format!(
        "evicted={}, {preempt_ms:>6.1} ms",
        if preempt_evicted { "yes" } else { "no" }
    );
    let c6 = "pin->park->evict->unpark";

    println!("tachyon-stream benchmark ({mode_label}, loopback 127.0.0.1)");
    println!(
        "+------------------------------------------+-------------------------------+--------+"
    );
    println!(
        "| Scenario                                 | Result                        | Status |"
    );
    println!(
        "+------------------------------------------+-------------------------------+--------+"
    );
    println!(
        "| {:<40} | {:<29} | PASS   |",
        "1. Startup (/echo 200 OK)", c1
    );
    println!(
        "| {:<40} | {:<29} | {:<6} |",
        seq_label,
        c2,
        if seq_exact { "PASS" } else { "FAIL" }
    );
    println!(
        "| {:<40} | {:<29} | {:<6} |",
        dirty_label,
        c3,
        if dirty_on_exact && dirty_off_exact && dirty_speedup >= 5.0 {
            "PASS"
        } else {
            "FAIL"
        }
    );
    println!(
        "| {:<40} | {:<29} | {:<6} |",
        "4. 20x Keep-Alive 256KiB Range seeks",
        c4,
        if seek_exact { "PASS" } else { "FAIL" }
    );
    println!(
        "| {:<40} | {:<29} | {:<6} |",
        "5. Slow-peer preemption (2 slow + 1 fast)",
        c5,
        if preempt_evicted && preempt_exact {
            "PASS"
        } else {
            "FAIL"
        }
    );
    println!(
        "| {:<40} | {:<29} | {:<6} |",
        "6. Idle reader parking (sim 16s)",
        c6,
        if park_ok { "PASS" } else { "FAIL" }
    );
    println!("| {:<40} | {:<29} | INFO   |", "7. Process RSS", rss_str);
    println!(
        "+------------------------------------------+-------------------------------+--------+"
    );
    println!(
        "dirty_prefix_speedup={:.1}x, total_runtime={:.2}s",
        dirty_speedup, total_elapsed
    );

    if !(seq_exact
        && dirty_on_exact
        && dirty_off_exact
        && seek_exact
        && preempt_evicted
        && preempt_exact
        && park_ok)
    {
        bail!("one or more benchmark assertions failed");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_pattern_generator_is_repeatable_and_offset_exact() {
        let mut a = vec![0u8; 4096];
        fill_pattern(&mut a, 12345);
        let mut b = vec![0u8; 4096];
        fill_pattern(&mut b, 12345);
        assert_eq!(a, b);
        assert!(verify_pattern(12345, &a));

        let mut c = vec![0u8; 256];
        fill_pattern(&mut c, 12345 + 1024);
        assert_eq!(&a[1024..1280], &c[..]);

        a[0] ^= 0x01;
        assert!(!verify_pattern(12345, &a));
    }

    #[test]
    fn percentile_helper_computes_p95_accurately() {
        assert_eq!(percentile_ms(&[], 95.0), 0.0);
        let samples: Vec<f64> = (1..=20).rev().map(|v| v as f64).collect();
        assert_eq!(percentile_ms(&samples, 95.0), 19.0);
        assert_eq!(percentile_ms(&samples, 50.0), 10.0);
        assert_eq!(percentile_ms(&[42.5], 95.0), 42.5);
    }
}
