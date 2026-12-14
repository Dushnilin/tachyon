//! Minimal Pure-Rust BitTorrent KRPC DHT client (BEP-5) with bounded node memory.

use std::collections::{BTreeMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use tokio::net::lookup_host;

use crate::bencode::{self, BValue};
use crate::net_mark::bind_udp_marked;
use crate::tracker::{parse_compact_peers_v4, parse_compact_peers_v6};

const DEFAULT_DHT_BOOTSTRAP: &[&str] = &[
    "router.bittorrent.com:6881",
    "dht.transmissionbt.com:6881",
    "router.utorrent.com:6881",
    "dht.libtorrent.org:25401",
    "dht.aelitis.com:6881",
];

fn build_get_peers_query(tx: &[u8], node_id: &[u8; 20], info_hash: &[u8; 20]) -> Vec<u8> {
    let mut args = BTreeMap::new();
    args.insert(b"id".to_vec(), BValue::Bytes(node_id.to_vec()));
    args.insert(b"info_hash".to_vec(), BValue::Bytes(info_hash.to_vec()));

    let mut root = BTreeMap::new();
    root.insert(b"t".to_vec(), BValue::Bytes(tx.to_vec()));
    root.insert(b"y".to_vec(), BValue::Bytes(b"q".to_vec()));
    root.insert(b"q".to_vec(), BValue::Bytes(b"get_peers".to_vec()));
    root.insert(b"a".to_vec(), BValue::Dict(args));
    bencode::encode(&BValue::Dict(root))
}

fn xor_distance(a: &[u8; 20], b: &[u8; 20]) -> [u8; 20] {
    let mut out = [0u8; 20];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = a[i] ^ b[i];
    }
    out
}

pub fn parse_compact_dht_nodes_v4_with_ids(raw: &[u8]) -> Vec<([u8; 20], SocketAddr)> {
    let mut out = Vec::with_capacity(raw.len() / 26);
    for chunk in raw.as_chunks::<26>().0 {
        let mut id = [0u8; 20];
        id.copy_from_slice(&chunk[0..20]);
        let ip = Ipv4Addr::new(chunk[20], chunk[21], chunk[22], chunk[23]);
        let port = u16::from_be_bytes([chunk[24], chunk[25]]);
        if port > 0 && !ip.is_unspecified() {
            out.push((id, SocketAddr::new(IpAddr::V4(ip), port)));
        }
    }
    out
}

pub fn parse_compact_dht_nodes_v4(raw: &[u8]) -> Vec<SocketAddr> {
    parse_compact_dht_nodes_v4_with_ids(raw)
        .into_iter()
        .map(|(_, addr)| addr)
        .collect()
}

pub fn parse_compact_dht_nodes_v6_with_ids(raw: &[u8]) -> Vec<([u8; 20], SocketAddr)> {
    let mut out = Vec::with_capacity(raw.len() / 38);
    for chunk in raw.as_chunks::<38>().0 {
        let mut id = [0u8; 20];
        id.copy_from_slice(&chunk[0..20]);
        let mut octs = [0u8; 16];
        octs.copy_from_slice(&chunk[20..36]);
        let ip = Ipv6Addr::from(octs);
        let port = u16::from_be_bytes([chunk[36], chunk[37]]);
        if port > 0 && !ip.is_unspecified() {
            out.push((id, SocketAddr::new(IpAddr::V6(ip), port)));
        }
    }
    out
}

pub fn parse_krpc_get_peers_response_with_ids_v6(
    raw: &[u8],
    enable_ipv6: bool,
) -> (Vec<SocketAddr>, Vec<([u8; 20], SocketAddr)>) {
    let mut peers = Vec::new();
    let mut nodes = Vec::new();
    let Ok(root) = bencode::decode(raw) else {
        return (peers, nodes);
    };
    let Some(r) = root.get("r") else {
        return (peers, nodes);
    };
    if let Some(vals) = r.get("values").and_then(BValue::as_list) {
        for item in vals {
            if let Some(b) = item.as_bytes() {
                if b.len() == 6 {
                    peers.extend(parse_compact_peers_v4(b));
                } else if enable_ipv6 && b.len() == 18 {
                    peers.extend(parse_compact_peers_v6(b));
                } else {
                    peers.extend(parse_compact_peers_v4(b));
                }
            }
        }
    }
    if enable_ipv6 && let Some(vals6) = r.get("values6").and_then(BValue::as_bytes) {
        peers.extend(parse_compact_peers_v6(vals6));
    }
    if let Some(n_raw) = r.get("nodes").and_then(BValue::as_bytes) {
        nodes.extend(parse_compact_dht_nodes_v4_with_ids(n_raw));
    }
    if enable_ipv6 && let Some(n6_raw) = r.get("nodes6").and_then(BValue::as_bytes) {
        nodes.extend(parse_compact_dht_nodes_v6_with_ids(n6_raw));
    }
    (peers, nodes)
}

pub fn parse_krpc_get_peers_response_with_ids(
    raw: &[u8],
) -> (Vec<SocketAddr>, Vec<([u8; 20], SocketAddr)>) {
    parse_krpc_get_peers_response_with_ids_v6(raw, false)
}

pub fn parse_krpc_get_peers_response(raw: &[u8]) -> (Vec<SocketAddr>, Vec<SocketAddr>) {
    let (peers, nodes_with_ids) = parse_krpc_get_peers_response_with_ids(raw);
    let nodes = nodes_with_ids.into_iter().map(|(_, addr)| addr).collect();
    (peers, nodes)
}

/// Perform an iterative Kademlia KRPC `get_peers` lookup across bootstrap and discovered DHT nodes.
pub async fn discover_dht_peers(
    info_hash: &[u8; 20],
    extra_bootstrap: &[String],
    max_nodes: usize,
    direct_bypass: bool,
) -> Vec<SocketAddr> {
    discover_dht_peers_with_ipv6(info_hash, extra_bootstrap, max_nodes, direct_bypass, false).await
}

pub async fn discover_dht_peers_with_ipv6(
    info_hash: &[u8; 20],
    extra_bootstrap: &[String],
    max_nodes: usize,
    direct_bypass: bool,
    enable_ipv6: bool,
) -> Vec<SocketAddr> {
    const ALPHA: usize = 6;
    const OVERALL_BUDGET: Duration = Duration::from_secs(12);
    const INITIAL_ROUND_WINDOW: Duration = Duration::from_millis(1200);
    const FOLLOWUP_ROUND_WINDOW: Duration = Duration::from_millis(750);
    const POST_REPLY_IDLE: Duration = Duration::from_millis(300);

    let mut node_id = [0u8; 20];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut node_id);

    let Ok(sock_v4) = bind_udp_marked("0.0.0.0:0", direct_bypass) else {
        return Vec::new();
    };
    let sock_v6 = if enable_ipv6 {
        bind_udp_marked("[::]:0", direct_bypass).ok()
    } else {
        None
    };

    let mut frontier: Vec<([u8; 20], SocketAddr)> = Vec::new();
    let mut initial_seeds: Vec<SocketAddr> = Vec::new();
    let mut visited = HashSet::new();
    let seeds: Vec<&str> = if extra_bootstrap.is_empty() {
        DEFAULT_DHT_BOOTSTRAP.to_vec()
    } else {
        extra_bootstrap.iter().map(String::as_str).collect()
    };

    for host in seeds {
        if let Ok(addrs) = tokio::time::timeout(Duration::from_secs(2), lookup_host(host)).await
            && let Ok(iter) = addrs
        {
            for addr in iter
                .filter(|a| a.is_ipv4() || (enable_ipv6 && sock_v6.is_some() && a.is_ipv6()))
                .take(2)
            {
                if visited.insert(addr) {
                    frontier.push(([0xff; 20], addr));
                    initial_seeds.push(addr);
                }
            }
        }
    }

    let mut peers = HashSet::new();
    let cap = max_nodes.clamp(16, 128);
    let mut queried = 0usize;
    let mut bootstrap_retried = false;
    let mut round_idx = 0usize;
    let started = tokio::time::Instant::now();
    let mut buf = vec![0u8; 2048];
    let mut buf6 = vec![0u8; 2048];

    while !frontier.is_empty()
        && queried < cap
        && peers.len() < 48
        && started.elapsed() < OVERALL_BUDGET
    {
        round_idx += 1;
        // Sort descending so `pop()` yields nodes closest to `info_hash` by XOR distance.
        frontier.sort_by_key(|a| std::cmp::Reverse(a.0));
        let mut batch = Vec::with_capacity(ALPHA);
        while batch.len() < ALPHA && queried < cap {
            let Some((_, target)) = frontier.pop() else {
                break;
            };
            queried += 1;
            batch.push((queried, target));
        }
        if batch.is_empty() {
            break;
        }

        for &(tx_num, target) in &batch {
            let tx = [(tx_num & 0xff) as u8, ((tx_num >> 8) & 0xff) as u8];
            let query = build_get_peers_query(&tx, &node_id, info_hash);
            if target.is_ipv6() {
                if let Some(ref s6) = sock_v6 {
                    let _ = s6.send_to(&query, target).await;
                }
            } else {
                let _ = sock_v4.send_to(&query, target).await;
            }
        }

        let round_window = if round_idx == 1 {
            INITIAL_ROUND_WINDOW
        } else {
            FOLLOWUP_ROUND_WINDOW
        };
        let deadline = tokio::time::Instant::now() + round_window;
        let mut got_reply_in_round = false;
        loop {
            let now = tokio::time::Instant::now();
            if now >= deadline || peers.len() >= 48 {
                break;
            }
            let remaining = deadline - now;
            let wait = if got_reply_in_round {
                remaining.min(POST_REPLY_IDLE)
            } else {
                remaining
            };
            let pkt = tokio::time::timeout(wait, async {
                if let Some(ref s6) = sock_v6 {
                    tokio::select! {
                        r = sock_v4.recv_from(&mut buf) => r.map(|(n, _)| buf[..n].to_vec()),
                        r = s6.recv_from(&mut buf6) => r.map(|(n, _)| buf6[..n].to_vec()),
                    }
                } else {
                    sock_v4
                        .recv_from(&mut buf)
                        .await
                        .map(|(n, _)| buf[..n].to_vec())
                }
            })
            .await;
            match pkt {
                Ok(Ok(bytes)) => {
                    got_reply_in_round = true;
                    let (found_peers, found_nodes) =
                        parse_krpc_get_peers_response_with_ids_v6(&bytes, enable_ipv6);
                    for p in found_peers {
                        if p.is_ipv4() || enable_ipv6 {
                            peers.insert(p);
                        }
                    }
                    for (n_id, n_addr) in found_nodes {
                        if (n_addr.is_ipv4() || (enable_ipv6 && sock_v6.is_some()))
                            && visited.len() < cap * 4
                            && visited.insert(n_addr)
                        {
                            frontier.push((xor_distance(&n_id, info_hash), n_addr));
                        }
                    }
                }
                Ok(Err(_)) | Err(_) => break,
            }
        }

        if frontier.is_empty()
            && peers.is_empty()
            && !bootstrap_retried
            && !initial_seeds.is_empty()
            && started.elapsed() + INITIAL_ROUND_WINDOW < OVERALL_BUDGET
        {
            bootstrap_retried = true;
            for &addr in &initial_seeds {
                frontier.push(([0xff; 20], addr));
            }
        }
    }

    peers.into_iter().collect()
}

pub(crate) fn parse_lpd_bt_search(packet: &[u8], expected_hash: &[u8; 20]) -> Option<u16> {
    let text = std::str::from_utf8(packet).ok()?;
    let mut lines = text.lines();
    let first = lines.next()?.trim();
    if !first.starts_with("BT-SEARCH ") {
        return None;
    }
    let expected_hex: String = expected_hash.iter().map(|b| format!("{b:02x}")).collect();
    let mut hash_ok = false;
    let mut port = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim();
            let v = v.trim();
            if k.eq_ignore_ascii_case("Infohash") && v.eq_ignore_ascii_case(&expected_hex) {
                hash_ok = true;
            } else if k.eq_ignore_ascii_case("Port")
                && let Ok(p) = v.parse::<u16>()
                && p > 0
            {
                port = Some(p);
            }
        }
    }
    if hash_ok { port } else { None }
}

/// BEP-14 Local Peer Discovery multicast announce + brief response listen on LAN (`239.192.152.143:6771`).
pub async fn discover_lpd_peers(
    info_hash: [u8; 20],
    listen_port: u16,
    budget: Duration,
) -> Vec<SocketAddr> {
    discover_lpd_peers_on(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(239, 192, 152, 143)), 6771),
        info_hash,
        listen_port,
        budget,
    )
    .await
}

pub(crate) async fn discover_lpd_peers_on(
    target: SocketAddr,
    info_hash: [u8; 20],
    listen_port: u16,
    budget: Duration,
) -> Vec<SocketAddr> {
    let Ok(sock) = tokio::net::UdpSocket::bind("0.0.0.0:0").await else {
        return Vec::new();
    };
    if let IpAddr::V4(mcast_ip) = target.ip()
        && mcast_ip.is_multicast()
    {
        let _ = sock.set_multicast_ttl_v4(1);
    }
    let port = if listen_port == 0 { 6881 } else { listen_port };
    let hex: String = info_hash.iter().map(|b| format!("{b:02x}")).collect();
    let payload = format!(
        "BT-SEARCH * HTTP/1.1\r\nHost: {target}\r\nPort: {port}\r\nInfohash: {hex}\r\n\r\n\r\n"
    );
    let _ = sock.send_to(payload.as_bytes(), target).await;

    let mut peers = HashSet::new();
    let mut buf = [0u8; 1024];
    let deadline = tokio::time::Instant::now() + budget;
    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline || peers.len() >= 16 {
            break;
        }
        match tokio::time::timeout(deadline - now, sock.recv_from(&mut buf)).await {
            Ok(Ok((n, from))) => {
                if let Some(peer_port) = parse_lpd_bt_search(&buf[..n], &info_hash) {
                    peers.insert(SocketAddr::new(from.ip(), peer_port));
                }
            }
            _ => break,
        }
    }
    peers.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn dht_krpc_get_peers_parses_values_and_nodes() {
        let mock_dht = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = mock_dht.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = vec![0u8; 1024];
            if let Ok((n, from)) = mock_dht.recv_from(&mut buf).await {
                let req = bencode::decode(&buf[..n]).unwrap();
                let tx = req.get("t").unwrap().as_bytes().unwrap().to_vec();
                let mut r_dict = BTreeMap::new();
                r_dict.insert(b"id".to_vec(), BValue::Bytes(vec![0x55; 20]));
                r_dict.insert(
                    b"values".to_vec(),
                    BValue::List(vec![BValue::Bytes(vec![127, 0, 0, 1, 0x1A, 0xE2])]),
                );
                let mut resp = BTreeMap::new();
                resp.insert(b"t".to_vec(), BValue::Bytes(tx));
                resp.insert(b"y".to_vec(), BValue::Bytes(b"r".to_vec()));
                resp.insert(b"r".to_vec(), BValue::Dict(r_dict));
                let encoded = bencode::encode(&BValue::Dict(resp));
                let _ = mock_dht.send_to(&encoded, from).await;
            }
        });

        let hash = [0x12; 20];
        let peers = discover_dht_peers(&hash, &[addr.to_string()], 8, false).await;
        assert_eq!(peers, vec!["127.0.0.1:6882".parse().unwrap()]);
    }

    #[tokio::test]
    async fn dht_krpc_two_hop_kademlia_discovers_closer_node_and_peer() {
        let info_hash = [0x42; 20];
        let boot = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let boot_addr = boot.local_addr().unwrap();
        let hop2 = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let hop2_addr = hop2.local_addr().unwrap();

        tokio::spawn(async move {
            let mut buf = vec![0u8; 1024];
            if let Ok((n, from)) = boot.recv_from(&mut buf).await {
                let req = bencode::decode(&buf[..n]).unwrap();
                let tx = req.get("t").unwrap().as_bytes().unwrap().to_vec();
                let mut compact_node = Vec::with_capacity(26);
                compact_node.extend_from_slice(&[0x42; 20]); // exact match -> 0 XOR distance
                if let SocketAddr::V4(v4) = hop2_addr {
                    compact_node.extend_from_slice(&v4.ip().octets());
                    compact_node.extend_from_slice(&v4.port().to_be_bytes());
                }
                let mut r_dict = BTreeMap::new();
                r_dict.insert(b"id".to_vec(), BValue::Bytes(vec![0x11; 20]));
                r_dict.insert(b"nodes".to_vec(), BValue::Bytes(compact_node));
                let mut resp = BTreeMap::new();
                resp.insert(b"t".to_vec(), BValue::Bytes(tx));
                resp.insert(b"y".to_vec(), BValue::Bytes(b"r".to_vec()));
                resp.insert(b"r".to_vec(), BValue::Dict(r_dict));
                let _ = boot
                    .send_to(&bencode::encode(&BValue::Dict(resp)), from)
                    .await;
            }
        });

        tokio::spawn(async move {
            let mut buf = vec![0u8; 1024];
            if let Ok((n, from)) = hop2.recv_from(&mut buf).await {
                let req = bencode::decode(&buf[..n]).unwrap();
                let tx = req.get("t").unwrap().as_bytes().unwrap().to_vec();
                let mut r_dict = BTreeMap::new();
                r_dict.insert(b"id".to_vec(), BValue::Bytes(vec![0x42; 20]));
                r_dict.insert(
                    b"values".to_vec(),
                    BValue::List(vec![BValue::Bytes(vec![127, 0, 0, 1, 0x1A, 0xE9])]),
                );
                let mut resp = BTreeMap::new();
                resp.insert(b"t".to_vec(), BValue::Bytes(tx));
                resp.insert(b"y".to_vec(), BValue::Bytes(b"r".to_vec()));
                resp.insert(b"r".to_vec(), BValue::Dict(r_dict));
                let _ = hop2
                    .send_to(&bencode::encode(&BValue::Dict(resp)), from)
                    .await;
            }
        });

        let peers = discover_dht_peers(&info_hash, &[boot_addr.to_string()], 16, false).await;
        assert_eq!(peers, vec!["127.0.0.1:6889".parse().unwrap()]);
    }

    #[tokio::test]
    async fn dht_waits_for_slow_wan_bootstrap_reply_over_120ms() {
        let info_hash = [0x99; 20];
        let slow_boot = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let boot_addr = slow_boot.local_addr().unwrap();

        tokio::spawn(async move {
            let mut buf = vec![0u8; 1024];
            if let Ok((n, from)) = slow_boot.recv_from(&mut buf).await {
                tokio::time::sleep(Duration::from_millis(220)).await;
                let req = bencode::decode(&buf[..n]).unwrap();
                let tx = req.get("t").unwrap().as_bytes().unwrap().to_vec();
                let mut r_dict = BTreeMap::new();
                r_dict.insert(b"id".to_vec(), BValue::Bytes(vec![0x77; 20]));
                r_dict.insert(
                    b"values".to_vec(),
                    BValue::List(vec![BValue::Bytes(vec![127, 0, 0, 1, 0x1A, 0xEA])]),
                );
                let mut resp = BTreeMap::new();
                resp.insert(b"t".to_vec(), BValue::Bytes(tx));
                resp.insert(b"y".to_vec(), BValue::Bytes(b"r".to_vec()));
                resp.insert(b"r".to_vec(), BValue::Dict(r_dict));
                let _ = slow_boot
                    .send_to(&bencode::encode(&BValue::Dict(resp)), from)
                    .await;
            }
        });

        let peers = discover_dht_peers(&info_hash, &[boot_addr.to_string()], 16, false).await;
        assert_eq!(peers, vec!["127.0.0.1:6890".parse().unwrap()]);
    }
}
