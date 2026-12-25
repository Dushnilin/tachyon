//! Pure-Rust uTP (BEP-29) client transport over marked UDP sockets.
//!
//! Provides a bounded-memory `UtpStream` implementing `AsyncRead + AsyncWrite`
//! with wrapping 16-bit sequence numbers, selective ACK (extension type 1),
//! LEDBAT delay-based congestion control, Jacobson/Karels RTO estimation, and
//! clean driver abort on drop.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use rand::Rng;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::UdpSocket;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::net_mark::bind_udp_marked;

const UTP_VERSION: u8 = 1;
const HEADER_LEN: usize = 20;
const EXT_NONE: u8 = 0;
const EXT_SACK: u8 = 1;

const ST_DATA: u8 = 0;
const ST_FIN: u8 = 1;
const ST_STATE: u8 = 2;
const ST_RESET: u8 = 3;
const ST_SYN: u8 = 4;

const MSS: usize = 1200;
const MAX_RECV_BUF_BYTES: usize = 128 * 1024;
const MAX_SEND_BUF_BYTES: usize = 64 * 1024;
const MAX_RECV_PACKETS: usize = 64;
const MAX_INFLIGHT_PACKETS: usize = 128;
const MIN_WINDOW: usize = 2 * MSS;
const INITIAL_WINDOW: usize = 4 * MSS;
const MAX_WINDOW: usize = 256 * 1024;
const TARGET_DELAY_US: i64 = 100_000;
const BASE_DELAY_WINDOW: Duration = Duration::from_secs(120);
const MIN_RTO_MS: u64 = 200;
const MAX_RTO_MS: u64 = 3000;
const INITIAL_RTO_MS: u64 = 500;
const FAST_RTX_COOLDOWN: Duration = Duration::from_millis(50);
const MAX_CONSECUTIVE_TIMEOUTS: u32 = 8;
const MAX_SACK_SEQS: usize = 64;
const SYN_RETRY_SCHEDULE_MS: &[u64] = &[500, 1200];

pub(crate) fn seq_sub(a: u16, b: u16) -> i32 {
    i32::from(a.wrapping_sub(b) as i16)
}

pub(crate) fn seq_lt(a: u16, b: u16) -> bool {
    seq_sub(a, b) < 0
}

pub(crate) fn seq_le(a: u16, b: u16) -> bool {
    seq_sub(a, b) <= 0
}

fn timestamp_us(origin: Instant) -> u32 {
    origin.elapsed().as_micros() as u32
}

#[derive(Debug, Clone, Copy)]
struct UtpHeader {
    pkt_type: u8,
    extension: u8,
    conn_id: u16,
    ts_us: u32,
    ts_diff_us: u32,
    wnd_size: u32,
    seq_nr: u16,
    ack_nr: u16,
}

impl UtpHeader {
    fn encode_into(&self, out: &mut Vec<u8>) {
        out.push((self.pkt_type << 4) | UTP_VERSION);
        out.push(self.extension);
        out.extend_from_slice(&self.conn_id.to_be_bytes());
        out.extend_from_slice(&self.ts_us.to_be_bytes());
        out.extend_from_slice(&self.ts_diff_us.to_be_bytes());
        out.extend_from_slice(&self.wnd_size.to_be_bytes());
        out.extend_from_slice(&self.seq_nr.to_be_bytes());
        out.extend_from_slice(&self.ack_nr.to_be_bytes());
    }
}

fn decode_packet(buf: &[u8]) -> Option<(UtpHeader, Vec<u16>, &[u8])> {
    if buf.len() < HEADER_LEN {
        return None;
    }
    let version = buf[0] & 0x0f;
    if version != UTP_VERSION {
        return None;
    }
    let pkt_type = buf[0] >> 4;
    if pkt_type > ST_SYN {
        return None;
    }
    let hdr = UtpHeader {
        pkt_type,
        extension: buf[1],
        conn_id: u16::from_be_bytes([buf[2], buf[3]]),
        ts_us: u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]),
        ts_diff_us: u32::from_be_bytes([buf[8], buf[9], buf[10], buf[11]]),
        wnd_size: u32::from_be_bytes([buf[12], buf[13], buf[14], buf[15]]),
        seq_nr: u16::from_be_bytes([buf[16], buf[17]]),
        ack_nr: u16::from_be_bytes([buf[18], buf[19]]),
    };

    let mut ext = hdr.extension;
    let mut pos = HEADER_LEN;
    let mut sack_seqs = Vec::new();
    while ext != EXT_NONE {
        if pos + 2 > buf.len() {
            return None;
        }
        let next_ext = buf[pos];
        let ext_len = usize::from(buf[pos + 1]);
        pos += 2;
        if pos + ext_len > buf.len() {
            return None;
        }
        if ext == EXT_SACK {
            for (bi, &byte) in buf[pos..pos + ext_len].iter().enumerate() {
                if byte == 0 {
                    continue;
                }
                for bit in 0..8usize {
                    if (byte & (1 << bit)) != 0 && sack_seqs.len() < MAX_SACK_SEQS {
                        let offset = 2 + bi * 8 + bit;
                        sack_seqs.push(hdr.ack_nr.wrapping_add(offset as u16));
                    }
                }
            }
        }
        pos += ext_len;
        ext = next_ext;
    }

    Some((hdr, sack_seqs, &buf[pos..]))
}

struct SharedState {
    rx_buf: VecDeque<u8>,
    rx_eof: bool,
    rx_need_wnd_update: bool,
    tx_buf: VecDeque<u8>,
    tx_shutdown: bool,
    tx_fin_acked: bool,
    closed: bool,
    err_kind: Option<io::ErrorKind>,
    err_msg: Option<String>,
    read_waker: Option<Waker>,
    write_waker: Option<Waker>,
    shutdown_waker: Option<Waker>,
}

impl SharedState {
    fn new() -> Self {
        Self {
            rx_buf: VecDeque::new(),
            rx_eof: false,
            rx_need_wnd_update: false,
            tx_buf: VecDeque::new(),
            tx_shutdown: false,
            tx_fin_acked: false,
            closed: false,
            err_kind: None,
            err_msg: None,
            read_waker: None,
            write_waker: None,
            shutdown_waker: None,
        }
    }

    fn rx_window(&self) -> u32 {
        MAX_RECV_BUF_BYTES.saturating_sub(self.rx_buf.len()) as u32
    }

    fn fail(&mut self, kind: io::ErrorKind, msg: String) {
        if self.err_kind.is_none() {
            self.err_kind = Some(kind);
            self.err_msg = Some(msg);
        }
        self.closed = true;
        self.rx_eof = true;
        self.wake_all();
    }

    fn finish_ok(&mut self) {
        self.closed = true;
        self.rx_eof = true;
        self.tx_fin_acked = true;
        self.wake_all();
    }

    fn wake_all(&mut self) {
        if let Some(w) = self.read_waker.take() {
            w.wake();
        }
        if let Some(w) = self.write_waker.take() {
            w.wake();
        }
        if let Some(w) = self.shutdown_waker.take() {
            w.wake();
        }
    }

    fn make_err(&self) -> io::Error {
        let kind = self.err_kind.unwrap_or(io::ErrorKind::BrokenPipe);
        let msg = self
            .err_msg
            .as_deref()
            .unwrap_or("uTP connection closed")
            .to_string();
        io::Error::new(kind, msg)
    }
}

struct InFlightPkt {
    seq: u16,
    pkt_type: u8,
    payload: Vec<u8>,
    sent_at: Instant,
    last_sent_at: Instant,
    retransmits: u32,
    sacked: bool,
}

struct LedbatState {
    base_delays: VecDeque<(Instant, u32)>,
    cwnd: usize,
}

impl LedbatState {
    fn new() -> Self {
        Self {
            base_delays: VecDeque::new(),
            cwnd: INITIAL_WINDOW,
        }
    }

    fn update_on_ack(&mut self, now: Instant, ts_diff_us: u32, acked_bytes: usize) {
        if ts_diff_us == 0 {
            return;
        }
        while let Some(&(t, _)) = self.base_delays.front() {
            if now.duration_since(t) > BASE_DELAY_WINDOW {
                self.base_delays.pop_front();
            } else {
                break;
            }
        }
        if self
            .base_delays
            .back()
            .is_none_or(|(_, last)| (ts_diff_us.wrapping_sub(*last) as i32) < 0)
            || self.base_delays.len() < 8
        {
            self.base_delays.push_back((now, ts_diff_us));
            if self.base_delays.len() > 64 {
                self.base_delays.pop_front();
            }
        }

        let Some(base_delay) = self.base_delays.iter().map(|&(_, d)| d).reduce(|acc, d| {
            if (d.wrapping_sub(acc) as i32) < 0 {
                d
            } else {
                acc
            }
        }) else {
            return;
        };

        if acked_bytes == 0 {
            return;
        }
        let queuing_delay_us = i64::from(ts_diff_us.wrapping_sub(base_delay) as i32);
        let off_target =
            ((TARGET_DELAY_US - queuing_delay_us) as f64 / TARGET_DELAY_US as f64).clamp(-1.0, 1.0);
        let scaled = (MSS as f64) * off_target * (acked_bytes as f64 / self.cwnd.max(MSS) as f64);
        self.cwnd =
            (self.cwnd as f64 + scaled).clamp(MIN_WINDOW as f64, MAX_WINDOW as f64) as usize;
    }

    fn on_timeout(&mut self) {
        self.cwnd = (self.cwnd / 2).max(MIN_WINDOW);
    }

    fn on_fast_retransmit(&mut self) {
        self.cwnd = (self.cwnd * 3 / 4).max(MIN_WINDOW);
    }
}

struct RttEstimator {
    initialized: bool,
    srtt_ms: f64,
    rttvar_ms: f64,
    rto_ms: u64,
}

impl RttEstimator {
    fn new() -> Self {
        Self {
            initialized: false,
            srtt_ms: 0.0,
            rttvar_ms: 0.0,
            rto_ms: INITIAL_RTO_MS,
        }
    }

    fn sample(&mut self, sample: Duration) {
        let m = sample.as_secs_f64() * 1000.0;
        if !self.initialized {
            self.initialized = true;
            self.srtt_ms = m;
            self.rttvar_ms = m / 2.0;
        } else {
            let delta = m - self.srtt_ms;
            self.srtt_ms += delta / 8.0;
            self.rttvar_ms += (delta.abs() - self.rttvar_ms) / 4.0;
        }
        self.rto_ms = (self.srtt_ms + 4.0 * self.rttvar_ms)
            .round()
            .clamp(MIN_RTO_MS as f64, MAX_RTO_MS as f64) as u64;
    }

    fn backoff(&mut self) {
        self.rto_ms = (self.rto_ms.saturating_mul(2)).clamp(MIN_RTO_MS, MAX_RTO_MS);
    }
}

struct DriverParams {
    conn_id_recv: u16,
    conn_id_send: u16,
    next_seq: u16,
    ack_nr: u16,
    last_ack_nr: u16,
    remote_wnd: usize,
    last_remote_ts_diff: u32,
    origin: Instant,
}

fn build_sack_mask(ack_nr: u16, reorder: &HashMap<u16, Vec<u8>>) -> Option<[u8; 4]> {
    let mut mask = [0u8; 4];
    let mut any = false;
    for offset in 0..32usize {
        let seq = ack_nr.wrapping_add(2 + offset as u16);
        if reorder.contains_key(&seq) {
            mask[offset / 8] |= 1 << (offset % 8);
            any = true;
        }
    }
    any.then_some(mask)
}

fn remove_stale_reorder_entry(
    reorder: &mut HashMap<u16, Vec<u8>>,
    reorder_bytes: &mut usize,
    seq: u16,
) {
    if let Some(old) = reorder.remove(&seq) {
        *reorder_bytes = reorder_bytes.saturating_sub(old.len());
    }
}

async fn send_packet(
    sock: &UdpSocket,
    hdr: UtpHeader,
    sack_mask: Option<[u8; 4]>,
    payload: &[u8],
) -> io::Result<()> {
    let mut out = Vec::with_capacity(HEADER_LEN + 6 + payload.len());
    let mut h = hdr;
    h.extension = if sack_mask.is_some() {
        EXT_SACK
    } else {
        EXT_NONE
    };
    h.encode_into(&mut out);
    if let Some(mask) = sack_mask {
        out.push(EXT_NONE);
        out.push(4);
        out.extend_from_slice(&mask);
    }
    out.extend_from_slice(payload);
    sock.send(&out).await?;
    Ok(())
}

async fn run_driver(
    sock: UdpSocket,
    params: DriverParams,
    shared: Arc<Mutex<SharedState>>,
    notify: Arc<Notify>,
) {
    let mut next_seq = params.next_seq;
    let mut ack_nr = params.ack_nr;
    let mut last_ack_nr = params.last_ack_nr;
    let mut remote_wnd = params.remote_wnd.max(MIN_WINDOW);
    let mut last_remote_ts_diff = params.last_remote_ts_diff;
    let origin = params.origin;

    let mut inflight: VecDeque<InFlightPkt> = VecDeque::new();
    let mut bytes_in_flight: usize = 0;
    let mut reorder: HashMap<u16, Vec<u8>> = HashMap::new();
    let mut reorder_bytes: usize = 0;
    let mut remote_eof_seq: Option<u16> = None;
    let mut fin_sent = false;
    let mut rx_eof_delivered = false;
    let mut dup_acks: u32 = 0;
    let mut consecutive_timeouts: u32 = 0;
    let mut ledbat = LedbatState::new();
    let mut rtt = RttEstimator::new();
    let mut last_tx_wnd: u32 = MAX_RECV_BUF_BYTES as u32;
    let mut recv_buf = [0u8; 2048];

    loop {
        let mut need_ack = false;
        let mut rx_wnd_now = {
            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
            if st.rx_need_wnd_update {
                st.rx_need_wnd_update = false;
                need_ack = true;
            }
            st.rx_window()
        };

        // Drain contiguous outbound bytes and FIN within effective congestion/flow window.
        let eff_wnd = ledbat.cwnd.min(remote_wnd.max(MSS)).max(MIN_WINDOW);
        let mut to_send: Vec<(u16, u8, Vec<u8>)> = Vec::new();
        {
            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
            while inflight.len() + to_send.len() < MAX_INFLIGHT_PACKETS
                && bytes_in_flight < eff_wnd
                && !st.tx_buf.is_empty()
            {
                let avail_wnd = eff_wnd - bytes_in_flight;
                if avail_wnd < MSS && bytes_in_flight > 0 && st.tx_buf.len() >= MSS {
                    break;
                }
                let budget = avail_wnd.clamp(1, MSS);
                let take = st.tx_buf.len().min(budget);
                let chunk: Vec<u8> = st.tx_buf.drain(..take).collect();
                let seq = next_seq;
                next_seq = next_seq.wrapping_add(1);
                bytes_in_flight += chunk.len();
                to_send.push((seq, ST_DATA, chunk));
            }
            if !to_send.is_empty()
                && st.tx_buf.len() < MAX_SEND_BUF_BYTES
                && let Some(w) = st.write_waker.take()
            {
                w.wake();
            }
            if st.tx_shutdown && st.tx_buf.is_empty() && !fin_sent {
                let seq = next_seq;
                next_seq = next_seq.wrapping_add(1);
                fin_sent = true;
                to_send.push((seq, ST_FIN, Vec::new()));
            }
        }

        let now = Instant::now();
        for (seq, pkt_type, payload) in to_send {
            let hdr = UtpHeader {
                pkt_type,
                extension: EXT_NONE,
                conn_id: params.conn_id_send,
                ts_us: timestamp_us(origin),
                ts_diff_us: last_remote_ts_diff,
                wnd_size: rx_wnd_now,
                seq_nr: seq,
                ack_nr,
            };
            last_tx_wnd = rx_wnd_now;
            if let Err(e) = send_packet(&sock, hdr, None, &payload).await {
                let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                st.fail(e.kind(), format!("uTP send failed: {e}"));
                return;
            }
            inflight.push_back(InFlightPkt {
                seq,
                pkt_type,
                payload,
                sent_at: now,
                last_sent_at: now,
                retransmits: 0,
                sacked: false,
            });
        }

        // Notify shutdown waiter once FIN is acknowledged.
        if fin_sent && inflight.is_empty() {
            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
            if !st.tx_fin_acked {
                st.tx_fin_acked = true;
                if let Some(w) = st.shutdown_waker.take() {
                    w.wake();
                }
            }
            if rx_eof_delivered {
                st.finish_ok();
                return;
            }
        }

        if need_ack {
            let sack = build_sack_mask(ack_nr, &reorder);
            let hdr = UtpHeader {
                pkt_type: ST_STATE,
                extension: EXT_NONE,
                conn_id: params.conn_id_send,
                ts_us: timestamp_us(origin),
                ts_diff_us: last_remote_ts_diff,
                wnd_size: rx_wnd_now,
                seq_nr: next_seq,
                ack_nr,
            };
            last_tx_wnd = rx_wnd_now;
            let _ = send_packet(&sock, hdr, sack, &[]).await;
        }

        let wait_dur = if let Some(oldest) = inflight.iter().find(|p| !p.sacked) {
            let elapsed = now.duration_since(oldest.last_sent_at);
            let rto = Duration::from_millis(rtt.rto_ms);
            rto.saturating_sub(elapsed)
                .clamp(Duration::from_millis(5), Duration::from_millis(250))
        } else {
            Duration::from_millis(500)
        };

        tokio::select! {
            _ = notify.notified() => {
                continue;
            }
            _ = tokio::time::sleep(wait_dur) => {
                let now = Instant::now();
                let rto = Duration::from_millis(rtt.rto_ms);
                let timed_out_idx = inflight
                    .iter()
                    .position(|p| !p.sacked && now.duration_since(p.last_sent_at) >= rto);
                if let Some(idx) = timed_out_idx {
                    consecutive_timeouts += 1;
                    if consecutive_timeouts > MAX_CONSECUTIVE_TIMEOUTS {
                        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                        st.fail(
                            io::ErrorKind::TimedOut,
                            "uTP peer stopped acknowledging packets".to_string(),
                        );
                        return;
                    }
                    ledbat.on_timeout();
                    rtt.backoff();
                    let wnd = shared.lock().unwrap_or_else(|e| e.into_inner()).rx_window();
                    let pkt = &mut inflight[idx];
                    pkt.last_sent_at = now;
                    pkt.retransmits += 1;
                    let hdr = UtpHeader {
                        pkt_type: pkt.pkt_type,
                        extension: EXT_NONE,
                        conn_id: params.conn_id_send,
                        ts_us: timestamp_us(origin),
                        ts_diff_us: last_remote_ts_diff,
                        wnd_size: wnd,
                        seq_nr: pkt.seq,
                        ack_nr,
                    };
                    last_tx_wnd = wnd;
                    let _ = send_packet(&sock, hdr, None, &pkt.payload).await;
                }
            }
            recv_res = sock.recv(&mut recv_buf) => {
                let n = match recv_res {
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
                    Err(e) => {
                        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                        st.fail(e.kind(), format!("uTP recv failed: {e}"));
                        return;
                    }
                };
                let Some((hdr, sack_seqs, payload)) = decode_packet(&recv_buf[..n]) else {
                    continue;
                };
                if hdr.conn_id != params.conn_id_recv {
                    continue;
                }
                let now = Instant::now();
                last_remote_ts_diff = timestamp_us(origin).wrapping_sub(hdr.ts_us);
                remote_wnd = hdr.wnd_size as usize;

                if hdr.pkt_type == ST_RESET {
                    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                    st.fail(
                        io::ErrorKind::ConnectionReset,
                        "uTP connection reset by peer".to_string(),
                    );
                    return;
                }

                if hdr.pkt_type == ST_SYN {
                    let wnd = shared.lock().unwrap_or_else(|e| e.into_inner()).rx_window();
                    let syn_ack = UtpHeader {
                        pkt_type: ST_STATE,
                        extension: EXT_NONE,
                        conn_id: params.conn_id_send,
                        ts_us: timestamp_us(origin),
                        ts_diff_us: last_remote_ts_diff,
                        wnd_size: wnd,
                        seq_nr: next_seq,
                        ack_nr: hdr.seq_nr,
                    };
                    last_tx_wnd = wnd;
                    let _ = send_packet(&sock, syn_ack, None, &[]).await;
                    continue;
                }

                // Process cumulative ACK and optional SACK bitmask (Karn's rule).
                // Ignore malformed/spoofed future ACKs at or past next_seq.
                if seq_lt(hdr.ack_nr, next_seq) {
                    let mut acked_bytes = 0usize;
                    let mut progressed = false;
                    let mut had_rtx_in_batch = false;
                    let mut clean_rtt_sample: Option<Duration> = None;
                    while let Some(front) = inflight.front() {
                        if seq_le(front.seq, hdr.ack_nr) {
                            let pkt = inflight.pop_front().unwrap();
                            bytes_in_flight = bytes_in_flight.saturating_sub(pkt.payload.len());
                            acked_bytes += pkt.payload.len();
                            if pkt.retransmits > 0 {
                                had_rtx_in_batch = true;
                            } else {
                                clean_rtt_sample = Some(now.duration_since(pkt.sent_at));
                            }
                            progressed = true;
                        } else {
                            break;
                        }
                    }
                    if progressed {
                        if !had_rtx_in_batch
                            && let Some(sample) = clean_rtt_sample
                        {
                            rtt.sample(sample);
                        }
                        last_ack_nr = hdr.ack_nr;
                        dup_acks = 0;
                        consecutive_timeouts = 0;
                        ledbat.update_on_ack(now, hdr.ts_diff_us, acked_bytes);
                    } else if !inflight.is_empty() && hdr.ack_nr == last_ack_nr {
                        let mut newly_sacked = false;
                        for s_seq in &sack_seqs {
                            if let Some(p) = inflight.iter_mut().find(|p| p.seq == *s_seq)
                                && !p.sacked
                            {
                                p.sacked = true;
                                newly_sacked = true;
                            }
                        }
                        if hdr.pkt_type == ST_STATE && payload.is_empty() {
                            dup_acks = dup_acks.saturating_add(1);
                        }
                        let sacked_count = inflight.iter().filter(|p| p.sacked).count();
                        let trigger_fast_rtx = dup_acks >= 3 || (newly_sacked && sacked_count >= 2);
                        if trigger_fast_rtx
                            && let Some(pkt) = inflight.iter_mut().find(|p| !p.sacked)
                            && now.duration_since(pkt.last_sent_at) >= FAST_RTX_COOLDOWN
                        {
                            ledbat.on_fast_retransmit();
                            pkt.last_sent_at = now;
                            pkt.retransmits += 1;
                            let wnd = shared.lock().unwrap_or_else(|e| e.into_inner()).rx_window();
                            let rtx_hdr = UtpHeader {
                                pkt_type: pkt.pkt_type,
                                extension: EXT_NONE,
                                conn_id: params.conn_id_send,
                                ts_us: timestamp_us(origin),
                                ts_diff_us: last_remote_ts_diff,
                                wnd_size: wnd,
                                seq_nr: pkt.seq,
                                ack_nr,
                            };
                            last_tx_wnd = wnd;
                            let _ = send_packet(&sock, rtx_hdr, None, &pkt.payload).await;
                        }
                    }
                }

                // Process inbound DATA / FIN.
                let mut send_ack_now = false;
                if hdr.pkt_type == ST_DATA || hdr.pkt_type == ST_FIN {
                    let expected = ack_nr.wrapping_add(1);
                    if seq_lt(hdr.seq_nr, expected) {
                        send_ack_now = true;
                    } else if hdr.seq_nr == expected {
                        if hdr.pkt_type == ST_DATA {
                            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                            if st.rx_buf.len() + payload.len() <= MAX_RECV_BUF_BYTES {
                                remove_stale_reorder_entry(
                                    &mut reorder,
                                    &mut reorder_bytes,
                                    hdr.seq_nr,
                                );
                                st.rx_buf.extend(payload);
                                ack_nr = hdr.seq_nr;
                                // Drain consecutive buffered out-of-order packets.
                                loop {
                                    let next_exp = ack_nr.wrapping_add(1);
                                    if let Some(next_data) = reorder.get(&next_exp) {
                                        if st.rx_buf.len() + next_data.len() <= MAX_RECV_BUF_BYTES {
                                            let data = reorder.remove(&next_exp).unwrap();
                                            reorder_bytes = reorder_bytes.saturating_sub(data.len());
                                            st.rx_buf.extend(&data);
                                            ack_nr = next_exp;
                                        } else {
                                            break;
                                        }
                                    } else {
                                        break;
                                    }
                                }
                                if let Some(w) = st.read_waker.take() {
                                    w.wake();
                                }
                            }
                            rx_wnd_now = st.rx_window();
                        } else {
                            remote_eof_seq = Some(hdr.seq_nr);
                        }
                        if let Some(eof_seq) = remote_eof_seq
                            && ack_nr.wrapping_add(1) == eof_seq
                        {
                            ack_nr = eof_seq;
                            rx_eof_delivered = true;
                            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                            st.rx_eof = true;
                            if let Some(w) = st.read_waker.take() {
                                w.wake();
                            }
                            rx_wnd_now = st.rx_window();
                        }
                        send_ack_now = true;
                    } else {
                        let dist = seq_sub(hdr.seq_nr, expected);
                        if dist > 0 && (dist as usize) <= MAX_RECV_PACKETS {
                            if hdr.pkt_type == ST_DATA {
                                if !reorder.contains_key(&hdr.seq_nr)
                                    && reorder.len() < MAX_RECV_PACKETS
                                    && reorder_bytes + payload.len() <= MAX_RECV_BUF_BYTES
                                {
                                    reorder_bytes += payload.len();
                                    reorder.insert(hdr.seq_nr, payload.to_vec());
                                }
                            } else {
                                remote_eof_seq = Some(hdr.seq_nr);
                            }
                        }
                        send_ack_now = true;
                    }
                }

                if send_ack_now || (last_tx_wnd == 0 && rx_wnd_now > 0) {
                    let sack = build_sack_mask(ack_nr, &reorder);
                    let ack_hdr = UtpHeader {
                        pkt_type: ST_STATE,
                        extension: EXT_NONE,
                        conn_id: params.conn_id_send,
                        ts_us: timestamp_us(origin),
                        ts_diff_us: last_remote_ts_diff,
                        wnd_size: rx_wnd_now,
                        seq_nr: next_seq,
                        ack_nr,
                    };
                    last_tx_wnd = rx_wnd_now;
                    let _ = send_packet(&sock, ack_hdr, sack, &[]).await;
                }
            }
        }
    }
}

pub struct UtpStream {
    shared: Arc<Mutex<SharedState>>,
    notify: Arc<Notify>,
    driver: JoinHandle<()>,
}

impl UtpStream {
    pub async fn connect(addr: SocketAddr, bypass: bool, timeout: Duration) -> Result<Self> {
        let bind_addr = if addr.is_ipv6() {
            "[::]:0"
        } else {
            "0.0.0.0:0"
        };
        let sock = bind_udp_marked(bind_addr, bypass)?;
        sock.connect(addr).await?;

        let (conn_id_recv, init_seq): (u16, u16) = {
            let mut rng = rand::thread_rng();
            (rng.r#gen(), rng.r#gen())
        };
        let conn_id_send = conn_id_recv.wrapping_add(1);
        let origin = Instant::now();
        let deadline = origin + timeout;

        let syn_hdr = UtpHeader {
            pkt_type: ST_SYN,
            extension: EXT_NONE,
            conn_id: conn_id_recv,
            ts_us: timestamp_us(origin),
            ts_diff_us: 0,
            wnd_size: MAX_RECV_BUF_BYTES as u32,
            seq_nr: init_seq,
            ack_nr: 0,
        };
        send_packet(&sock, syn_hdr, None, &[]).await?;

        let mut retry_idx = 0usize;
        let mut recv_buf = [0u8; 2048];
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("uTP connect to {addr} timed out"),
                )
                .into());
            }
            let next_retry = SYN_RETRY_SCHEDULE_MS
                .get(retry_idx)
                .map(|ms| origin + Duration::from_millis(*ms))
                .unwrap_or(deadline)
                .min(deadline);
            let wait = next_retry.saturating_duration_since(now);
            match tokio::time::timeout(wait, sock.recv(&mut recv_buf)).await {
                Ok(Ok(n)) => {
                    let Some((hdr, _, _)) = decode_packet(&recv_buf[..n]) else {
                        continue;
                    };
                    if hdr.conn_id != conn_id_recv {
                        continue;
                    }
                    if hdr.pkt_type == ST_RESET {
                        bail!("uTP connection reset by {addr}");
                    }
                    if hdr.pkt_type == ST_STATE && hdr.ack_nr == init_seq {
                        let params = DriverParams {
                            conn_id_recv,
                            conn_id_send,
                            next_seq: init_seq.wrapping_add(1),
                            ack_nr: hdr.seq_nr.wrapping_sub(1),
                            last_ack_nr: init_seq,
                            remote_wnd: hdr.wnd_size as usize,
                            last_remote_ts_diff: timestamp_us(origin).wrapping_sub(hdr.ts_us),
                            origin,
                        };
                        let shared = Arc::new(Mutex::new(SharedState::new()));
                        let notify = Arc::new(Notify::new());
                        let driver = tokio::spawn(run_driver(
                            sock,
                            params,
                            Arc::clone(&shared),
                            Arc::clone(&notify),
                        ));
                        return Ok(Self {
                            shared,
                            notify,
                            driver,
                        });
                    }
                }
                Ok(Err(e)) => {
                    return Err(io::Error::new(
                        e.kind(),
                        format!("uTP connect recv error from {addr}: {e}"),
                    )
                    .into());
                }
                Err(_elapsed) => {
                    if retry_idx < SYN_RETRY_SCHEDULE_MS.len() && Instant::now() < deadline {
                        retry_idx += 1;
                        let mut retry_hdr = syn_hdr;
                        retry_hdr.ts_us = timestamp_us(origin);
                        let _ = send_packet(&sock, retry_hdr, None, &[]).await;
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) async fn accept_one(sock: UdpSocket, timeout: Duration) -> Result<Self> {
        let origin = Instant::now();
        let deadline = origin + timeout;
        let mut recv_buf = [0u8; 2048];
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "uTP accept timed out").into());
            }
            let wait = deadline.saturating_duration_since(now);
            let (n, peer_addr) =
                tokio::time::timeout(wait, sock.recv_from(&mut recv_buf)).await??;
            let Some((hdr, _, _)) = decode_packet(&recv_buf[..n]) else {
                continue;
            };
            if hdr.pkt_type != ST_SYN {
                continue;
            }
            sock.connect(peer_addr).await?;
            let conn_id_send = hdr.conn_id;
            let conn_id_recv = hdr.conn_id.wrapping_add(1);
            let init_seq: u16 = rand::thread_rng().r#gen();
            let ts_diff = timestamp_us(origin).wrapping_sub(hdr.ts_us);
            let syn_ack = UtpHeader {
                pkt_type: ST_STATE,
                extension: EXT_NONE,
                conn_id: conn_id_send,
                ts_us: timestamp_us(origin),
                ts_diff_us: ts_diff,
                wnd_size: MAX_RECV_BUF_BYTES as u32,
                seq_nr: init_seq,
                ack_nr: hdr.seq_nr,
            };
            send_packet(&sock, syn_ack, None, &[]).await?;
            let params = DriverParams {
                conn_id_recv,
                conn_id_send,
                next_seq: init_seq,
                ack_nr: hdr.seq_nr,
                last_ack_nr: init_seq.wrapping_sub(1),
                remote_wnd: hdr.wnd_size as usize,
                last_remote_ts_diff: ts_diff,
                origin,
            };
            let shared = Arc::new(Mutex::new(SharedState::new()));
            let notify = Arc::new(Notify::new());
            let driver = tokio::spawn(run_driver(
                sock,
                params,
                Arc::clone(&shared),
                Arc::clone(&notify),
            ));
            return Ok(Self {
                shared,
                notify,
                driver,
            });
        }
    }
}

impl Drop for UtpStream {
    fn drop(&mut self) {
        if let Ok(mut st) = self.shared.lock() {
            st.closed = true;
        }
        self.notify.notify_one();
        self.driver.abort();
    }
}

impl AsyncRead for UtpStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let mut notify_driver = false;
        let res = {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if !st.rx_buf.is_empty() {
                let before = st.rx_buf.len();
                let to_copy = buf.remaining().min(before);
                let mut copied = 0usize;
                let (s1, s2) = st.rx_buf.as_slices();
                let c1 = s1.len().min(to_copy);
                buf.put_slice(&s1[..c1]);
                copied += c1;
                if copied < to_copy {
                    let c2 = s2.len().min(to_copy - copied);
                    buf.put_slice(&s2[..c2]);
                    copied += c2;
                }
                st.rx_buf.drain(..copied);
                let after = st.rx_buf.len();
                if before >= MAX_RECV_BUF_BYTES / 2 && after < MAX_RECV_BUF_BYTES / 2 {
                    st.rx_need_wnd_update = true;
                    notify_driver = true;
                }
                Poll::Ready(Ok(()))
            } else if st.rx_eof {
                if st.err_kind.is_some() {
                    Poll::Ready(Err(st.make_err()))
                } else {
                    Poll::Ready(Ok(()))
                }
            } else {
                st.read_waker = Some(cx.waker().clone());
                Poll::Pending
            }
        };
        if notify_driver {
            self.notify.notify_one();
        }
        res
    }
}

impl AsyncWrite for UtpStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if st.closed || st.tx_shutdown {
            return Poll::Ready(Err(st.make_err()));
        }
        let space = MAX_SEND_BUF_BYTES.saturating_sub(st.tx_buf.len());
        if space == 0 {
            st.write_waker = Some(cx.waker().clone());
            return Poll::Pending;
        }
        let n = buf.len().min(space);
        st.tx_buf.extend(&buf[..n]);
        drop(st);
        self.notify.notify_one();
        Poll::Ready(Ok(n))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if st.err_kind.is_some() {
            return Poll::Ready(Err(st.make_err()));
        }
        drop(st);
        self.notify.notify_one();
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if st.tx_fin_acked {
            return Poll::Ready(Ok(()));
        }
        if st.err_kind.is_some() {
            return Poll::Ready(Err(st.make_err()));
        }
        let first = !st.tx_shutdown;
        st.tx_shutdown = true;
        st.shutdown_waker = Some(cx.waker().clone());
        drop(st);
        if first {
            self.notify.notify_one();
        }
        Poll::Pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn utp_wrapping_seq_arithmetic_handles_u16_rollover() {
        let seqs: [u16; 12] = [65530, 65531, 65532, 65533, 65534, 65535, 0, 1, 2, 3, 4, 5];
        for i in 0..seqs.len() {
            assert_eq!(seq_sub(seqs[i], seqs[i]), 0);
            assert!(seq_le(seqs[i], seqs[i]));
            assert!(!seq_lt(seqs[i], seqs[i]));
            for j in (i + 1)..seqs.len() {
                assert!(
                    seq_lt(seqs[i], seqs[j]),
                    "{} should be < {}",
                    seqs[i],
                    seqs[j]
                );
                assert!(seq_le(seqs[i], seqs[j]));
                assert!(!seq_lt(seqs[j], seqs[i]));
                assert_eq!(seq_sub(seqs[j], seqs[i]), (j - i) as i32);
                assert_eq!(seq_sub(seqs[i], seqs[j]), -((j - i) as i32));
            }
        }
    }

    #[tokio::test]
    async fn utp_connect_times_out_quickly_on_silent_peer_without_leak() {
        let silent = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = silent.local_addr().unwrap();
        let start = Instant::now();
        let res = UtpStream::connect(addr, false, Duration::from_millis(500)).await;
        let elapsed = start.elapsed();
        assert!(res.is_err(), "connect to silent peer must fail");
        let err = res.err().unwrap();
        let is_timeout = err
            .downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == io::ErrorKind::TimedOut)
            || err.to_string().to_ascii_lowercase().contains("timed out");
        assert!(is_timeout, "expected timeout error, got: {err:#}");
        assert!(
            elapsed < Duration::from_millis(1200),
            "connect took too long: {elapsed:?}"
        );
        drop(silent);
    }

    #[tokio::test]
    async fn utp_loopback_transfers_payload_with_packet_loss() {
        let proxy_front = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let proxy_back = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let server_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = proxy_front.local_addr().unwrap();
        let server_addr = server_sock.local_addr().unwrap();

        let proxy_task = tokio::spawn(async move {
            let mut client_addr: Option<SocketAddr> = None;
            let mut buf_c = [0u8; 2048];
            let mut buf_s = [0u8; 2048];
            let mut dropped_once: HashSet<u16> = HashSet::new();
            let mut data_seen = 0usize;
            let mut held_pkt: Option<Vec<u8>> = None;
            let mut reordered_once = false;

            loop {
                tokio::select! {
                    res = proxy_front.recv_from(&mut buf_c) => {
                        let Ok((n, from)) = res else { break };
                        client_addr = Some(from);
                        let pkt = &buf_c[..n];
                        if pkt.len() >= 20 && (pkt[0] >> 4) == 0 {
                            let seq = u16::from_be_bytes([pkt[16], pkt[17]]);
                            let first_time = dropped_once.insert(seq);
                            if first_time {
                                data_seen += 1;
                                // Drop ~20% of unique ST_DATA packets once.
                                if data_seen.is_multiple_of(5) {
                                    continue;
                                }
                                // Deterministically reorder packet #3 behind packet #4.
                                if !reordered_once && data_seen == 3 {
                                    held_pkt = Some(pkt.to_vec());
                                    continue;
                                }
                                if !reordered_once && data_seen == 4 {
                                    let _ = proxy_back.send_to(pkt, server_addr).await;
                                    if let Some(held) = held_pkt.take() {
                                        let _ = proxy_back.send_to(&held, server_addr).await;
                                    }
                                    reordered_once = true;
                                    continue;
                                }
                            }
                        }
                        let _ = proxy_back.send_to(pkt, server_addr).await;
                    }
                    res = proxy_back.recv_from(&mut buf_s) => {
                        let Ok((n, _)) = res else { break };
                        if let Some(ca) = client_addr {
                            let _ = proxy_front.send_to(&buf_s[..n], ca).await;
                        }
                    }
                }
            }
        });

        let payload: Vec<u8> = (0..(64 * 1024))
            .map(|i| ((i * 73 + 19) ^ (i >> 5)) as u8)
            .collect();

        let server_task = tokio::spawn(async move {
            let mut srv = UtpStream::accept_one(server_sock, Duration::from_secs(5))
                .await
                .unwrap();
            let mut received = Vec::with_capacity(64 * 1024);
            tokio::time::timeout(Duration::from_secs(10), srv.read_to_end(&mut received))
                .await
                .unwrap()
                .unwrap();
            drop(srv);
            received
        });

        let mut client = UtpStream::connect(proxy_addr, false, Duration::from_secs(3))
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(10), client.write_all(&payload))
            .await
            .unwrap()
            .unwrap();
        tokio::time::timeout(Duration::from_secs(10), client.shutdown())
            .await
            .unwrap()
            .unwrap();
        drop(client);

        let received = server_task.await.unwrap();
        proxy_task.abort();
        assert_eq!(received.len(), payload.len());
        assert_eq!(received, payload);
    }

    #[tokio::test]
    async fn utp_ignores_future_ack_and_clears_stale_reorder_entry() {
        // (a) Verify future ack_nr >= next_seq cannot falsely acknowledge inflight data/FIN.
        let peer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let peer_addr = peer.local_addr().unwrap();

        let connect_task = tokio::spawn(async move {
            UtpStream::connect(peer_addr, false, Duration::from_secs(3))
                .await
                .unwrap()
        });

        let mut buf = [0u8; 2048];
        let (n, client_addr) =
            tokio::time::timeout(Duration::from_secs(2), peer.recv_from(&mut buf))
                .await
                .unwrap()
                .unwrap();
        let (syn, _, _) = decode_packet(&buf[..n]).unwrap();
        assert_eq!(syn.pkt_type, ST_SYN);

        let syn_ack = UtpHeader {
            pkt_type: ST_STATE,
            extension: EXT_NONE,
            conn_id: syn.conn_id,
            ts_us: 1,
            ts_diff_us: 0,
            wnd_size: MAX_RECV_BUF_BYTES as u32,
            seq_nr: 100,
            ack_nr: syn.seq_nr,
        };
        let mut out = Vec::new();
        syn_ack.encode_into(&mut out);
        peer.send_to(&out, client_addr).await.unwrap();

        let mut client = connect_task.await.unwrap();
        client.write_all(b"hello").await.unwrap();

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
        let shutdown_task = tokio::spawn(async move {
            let res = client.shutdown().await;
            let _ = shutdown_tx.send(res);
        });

        // Wait for both ST_DATA and ST_FIN so next_seq = fin_seq + 1.
        let mut fin_seq = None;
        for _ in 0..2 {
            let (n, _) = tokio::time::timeout(Duration::from_secs(2), peer.recv_from(&mut buf))
                .await
                .unwrap()
                .unwrap();
            let (hdr, _, _) = decode_packet(&buf[..n]).unwrap();
            if hdr.pkt_type == ST_FIN {
                fin_seq = Some(hdr.seq_nr);
            }
        }
        let fin_seq = fin_seq.expect("client must emit ST_FIN");

        // Spoofed future ACK past next_seq must be ignored.
        let spoof = UtpHeader {
            pkt_type: ST_STATE,
            extension: EXT_NONE,
            conn_id: syn.conn_id,
            ts_us: 2,
            ts_diff_us: 0,
            wnd_size: MAX_RECV_BUF_BYTES as u32,
            seq_nr: 100,
            ack_nr: fin_seq.wrapping_add(5),
        };
        out.clear();
        spoof.encode_into(&mut out);
        peer.send_to(&out, client_addr).await.unwrap();

        let mut shutdown_rx = shutdown_rx;
        assert!(
            tokio::time::timeout(Duration::from_millis(120), &mut shutdown_rx)
                .await
                .is_err(),
            "future ack_nr must not complete shutdown"
        );

        // Valid cumulative ACK matching fin_seq must complete shutdown cleanly.
        let real_ack = UtpHeader {
            pkt_type: ST_STATE,
            extension: EXT_NONE,
            conn_id: syn.conn_id,
            ts_us: 3,
            ts_diff_us: 0,
            wnd_size: MAX_RECV_BUF_BYTES as u32,
            seq_nr: 100,
            ack_nr: fin_seq,
        };
        out.clear();
        real_ack.encode_into(&mut out);
        peer.send_to(&out, client_addr).await.unwrap();

        tokio::time::timeout(Duration::from_secs(2), shutdown_rx)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        shutdown_task.await.unwrap();

        // (b) Verify stale reorder entry removal subtracts its length cleanly.
        let mut reorder = HashMap::new();
        reorder.insert(42u16, vec![7u8; 100]);
        reorder.insert(43u16, vec![9u8; 50]);
        let mut reorder_bytes = 150usize;
        remove_stale_reorder_entry(&mut reorder, &mut reorder_bytes, 42);
        assert!(!reorder.contains_key(&42));
        assert_eq!(reorder_bytes, 50);
        assert!(reorder.contains_key(&43));
    }
}
