//! Minimal Pure-Rust BitTorrent KRPC DHT client (BEP-5) with bounded node memory.

use std::collections::{BTreeMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::net::lookup_host;

use crate::bencode::{self, BValue};
use crate::net_mark::bind_udp_marked;
use crate::tracker::parse_compact_peers_v4;

const DEFAULT_DHT_BOOTSTRAP: &[&str] = &[
    "router.bittorrent.com:6881",
    "dht.transmissionbt.com:6881",
    "router.utorrent.com:6881",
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

pub fn parse_compact_dht_nodes_v4(raw: &[u8]) -> Vec<SocketAddr> {
    let mut out = Vec::with_capacity(raw.len() / 26);
    for chunk in raw.as_chunks::<26>().0 {
        // chunk[0..20] = node_id, chunk[20..24] = ip, chunk[24..26] = port
        let ip = Ipv4Addr::new(chunk[20], chunk[21], chunk[22], chunk[23]);
        let port = u16::from_be_bytes([chunk[24], chunk[25]]);
        if port > 0 && !ip.is_unspecified() {
            out.push(SocketAddr::new(IpAddr::V4(ip), port));
        }
    }
    out
}

pub fn parse_krpc_get_peers_response(raw: &[u8]) -> (Vec<SocketAddr>, Vec<SocketAddr>) {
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
                peers.extend(parse_compact_peers_v4(b));
            }
        }
    }
    if let Some(n_raw) = r.get("nodes").and_then(BValue::as_bytes) {
        nodes.extend(parse_compact_dht_nodes_v4(n_raw));
    }
    (peers, nodes)
}

/// Perform a bounded single-shot KRPC `get_peers` lookup across bootstrap and discovered DHT nodes.
pub async fn discover_dht_peers(
    info_hash: &[u8; 20],
    extra_bootstrap: &[String],
    max_nodes: usize,
    direct_bypass: bool,
) -> Vec<SocketAddr> {
    let mut node_id = [0u8; 20];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut node_id);

    let Ok(sock) = bind_udp_marked("0.0.0.0:0", direct_bypass) else {
        return Vec::new();
    };

    let mut frontier = Vec::new();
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
            for addr in iter.filter(|a| a.is_ipv4()).take(2) {
                if visited.insert(addr) {
                    frontier.push(addr);
                }
            }
        }
    }

    let mut peers = HashSet::new();
    let cap = max_nodes.clamp(8, 128);
    let mut queried = 0usize;

    while let Some(target) = frontier.pop() {
        if queried >= cap || peers.len() >= 48 {
            break;
        }
        queried += 1;
        let tx = [(queried & 0xff) as u8, ((queried >> 8) & 0xff) as u8];
        let query = build_get_peers_query(&tx, &node_id, info_hash);
        let _ = sock.send_to(&query, target).await;

        let mut buf = vec![0u8; 2048];
        let deadline = tokio::time::Instant::now() + Duration::from_millis(250);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(120), sock.recv_from(&mut buf)).await {
                Ok(Ok((n, _from))) => {
                    let (found_peers, found_nodes) = parse_krpc_get_peers_response(&buf[..n]);
                    for p in found_peers {
                        peers.insert(p);
                    }
                    for n_addr in found_nodes {
                        if visited.len() < cap * 2 && visited.insert(n_addr) {
                            frontier.push(n_addr);
                        }
                    }
                }
                _ => break,
            }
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
}
