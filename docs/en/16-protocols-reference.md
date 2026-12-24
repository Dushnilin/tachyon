# Protocols, Transports, and Formats Reference

All connection handling, DNS resolution, and packet desynchronization run inside the single **Pure Rust** `tachyon-core` binary (zero C/FFI TLS/crypto libraries such as `openssl`, `ring`, or `aws-lc`). Client outbound support is identical across **Full** and **Light**; server inbound listeners (`inbounds`) require **Full**.

---

## Protocol Matrix

| Protocol (`type`) | Outbound (Full & Light) | Inbound Server (Full only) | TCP | UDP | Highlights in `tachyon-core` |
|---|---|---|---|---|---|
| `vless` | Yes | Yes | Yes | Yes (`xudp` / `packetaddr`) | `xtls-rprx-vision`, REALITY, uTLS, post-quantum `mlkem768x25519plus`, `ws`/`grpc`/`http`/`httpupgrade`/`xhttp` |
| `vmess` | Yes | Yes | Yes | Yes (`chunk` / `xudp`) | AEAD ciphers, replay window (`±120s`), all stream transports, `h2mux` |
| `trojan` | Yes | Yes | Yes | Yes | SHA-224 auth, `fallback`, `fallback_for_alpn`, REALITY, all stream transports |
| `shadowsocks` | Yes | Yes | Yes | Yes (native / UoT) | `2022-blake3-aes-128-gcm`, `2022-blake3-aes-256-gcm`, `2022-blake3-chacha20-poly1305`, AEAD, multi-user & relay |
| `hysteria2` | Yes | Yes | Yes | Yes (QUIC datagram) | Bandwidth pacing, Salamander and Gecko obfuscation |
| `tuic` (v5) | Yes | Yes | Yes | Yes (`native` / `quic` / `uot`) | EKM authentication, 0-RTT, datagram and uni-stream modes |
| `anytls` | Yes | Yes | Yes | Via UoT | Multiplexed TLS with SHA-256 authentication and built-in connection pooling |
| `shadowtls` (v2/v3) | Yes | Yes | Yes | Over TCP | HMAC-SHA1 verification, external decoy handshake, `detour` chaining |
| `naive` | Yes | Yes | Yes | Via UoT | HTTP/2 and HTTP/3 CONNECT with padding |
| `snell` (v4/v5/v6) | Yes | Yes (v5/v6) | Yes | Yes | `CMD_CONNECT_V2`, `CMD_UDP`, connection reuse pool |
| `masque` | Yes | Yes | Yes | Yes (IP tunnel) | RFC 9484 `CONNECT-IP` over H3/H2, batch `usque` / `WarpScout` import, Cloudflare WARP |
| `mieru` (v3) | Yes | Yes | Yes | Yes | TCP/UDP transports, multi-port ranges (up to 256 ports) |
| `tewfai` | Yes | Yes | Yes | Yes | TCP/QUIC carriers, session handover, traffic shaper, FEC, REALITY |
| `fptn` | Yes | Yes | Yes | Yes (IP tunnel) | WebSocket + TLS / `RealityMode2`, YaFF and Protobuf codecs, `SessionID` pooling |
| `wdtt` / `csqtt` | Yes | Yes | Yes | Yes (L3 / IP) | DTLS 1.2 + CID, RTP/SRTP framing, multipath legs, `wg`/`raw`/`csqtt` modes |
| `trusttunnel` | Yes | Yes | Yes | Yes (+ ICMP) | HTTP/2 and HTTP/3 CONNECT, `_udp2` UDP multiplexer |
| `openconnect` | Yes | Yes | Yes | Yes (`ip` / `dtls` / `esp`) | CSTP / SSL-VPN / DTLS / ESP across 6 dialects (`anyconnect`, `gp`, `nc`, `pulse`, `f5`, `fortinet`) |
| `wireguard` / `awg` | Yes | Yes | Yes | Yes | `endpoints[].type = "wireguard"`, AmneziaWG `2.0–3.1` (`.conf`, `vpn://`, `i1`–`i5`/`j1`–`j3`), UDP port hopping |
| `amnezia_premium` | Yes | — | Yes | Yes | Native Amnezia Premium client (built-in gateway + RSA + S3 failover, `awg`/`vless` selection) |
| `tailscale` | Yes | — (mesh) | Yes | Yes | Userspace mesh, DERP, STUN/DISCO, Exit Node, MagicDNS `100.100.100.100` |
| `mtproto` | Yes | Yes | Yes | No | 16-byte secrets, `abridged`/`intermediate`/`padded_intermediate`/`full` framing, built-in **Telegram WS Proxy** (`mtproto_telegram_ws`) |
| `openvpn-client` | Yes | — | Yes | Yes | `endpoints[].type = "openvpn-client"` (`static_key`, `.ovpn`, preserves `data_ciphers`) |
| `desync` | Yes | — | Yes | Yes | Native first-flight TCP/TLS and UDP/QUIC packet shaping with `auto_tune` |
| `socks` / `http` / `mixed` | Yes | Yes | Yes | Yes (SOCKS5) | Local/transparent listeners alongside `tproxy`, `redirect`, and `tun` (`smoltcp`) |

---

## Transports, TLS, and Multiplexing

### Stream Transports (`vless`, `vmess`, `trojan`)

| Transport | Underlying Protocol | Notes |
|---|---|---|
| `ws` | WebSocket | Supports custom `path`, `headers`, `max_early_data`, and `early_data_header_name` |
| `httpupgrade` | HTTP/1.1 Upgrade (`101`) | Lightweight upgraded stream without WebSocket framing overhead |
| `http` / `h2` | HTTP/2 | Automatically negotiates ALPN `h2` when TLS is enabled |
| `grpc` | gRPC over HTTP/2 | Configurable `service_name` and stream windows |
| `xhttp` | HTTP/1.1 / H2 | Supports `stream-one`, `stream-up`, and `packet-up` modes |

### TLS Extensions

- **REALITY**: server authentication without owning a domain/certificate, active-probe resistance via `short_id`, X25519 keypair, and target `handshake` server.
- **uTLS**: ClientHello fingerprint emulation (`chrome`, `firefox`, `safari`, `edge`, `ios`, `android`, `random`, `randomized`).
- **ECH (Encrypted Client Hello)**: TLS 1.3 encrypted SNI support.
- **Certificate Pinning**: SHA-256 certificate pinning (including `tdns://` for encrypted DNS).

### Picking the Right Cipher for Your Router CPU

| CPU Platform | Hardware AES | Recommended Cipher | Reason |
|---|---|---|---|
| `x86_64` (AES-NI / VAES) | Yes | `aes-128-gcm` / `2022-blake3-aes-128-gcm` | Hardware offload with lowest CPU cost |
| `aarch64` (Filogic 820/830, RPi 4/5, ARMv8 Crypto) | Yes | `aes-128-gcm` | ~7x faster than software AES paths |
| `mipsel`, `mips`, `armv6`, `armv7` (no Crypto Ext), `riscv64` | No | `chacha20-poly1305` / `2022-blake3-chacha20-poly1305` | `core-crypto` automatically prioritizes ChaCha20 when hardware AES is absent |

---

## Rule Sets and Subscription Formats

### Rule-Set Formats (`.trs` by Default)

- **`.trs` (`tachyon-lists`)**: Tachyon 2.0 native binary rule sets (`https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/<name>.trs`). Memory-mapped (`mmap`) directly from disk with minimal heap footprint.
- **`.srs`**: Supported as a compatibility fallback for third-party user-supplied URLs and local files.

### Supported Import & Subscription Formats

- **Direct URIs**: `vless://`, `vmess://`, `trojan://`, `ss://`, `hysteria2://` (`hy2://`), `tuic://`, `anytls://`, `naive+https://`, `snell://`, `wg://`, `awg://`, `fptn://`, `tewfai://`, `socks://`, `http://`.
- **App-specific schemes**: `vpn://` (`amnezia_config`), `happ://`, `v2raytun://`, `incy://`.
- **Config files & subscription payloads**: WireGuard / AmneziaWG `2.0–3.1` `.conf`, `usque` / `WarpScout` profiles (batch MASQUE import), YAML subscription profiles, external JSON routing profiles, and Base64 URI lists.
- **DNS URIs**: `https://...` (DoH), `tls://...` (DoT), `quic://...` (DoQ), `h3://...` (DoH3), and `tdns://...` (with SHA-256 cert pinning).
