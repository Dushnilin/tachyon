# Outbound Sources and Protocols

[Русский](../ru/03-outbounds-protocols.md) | [Back to Index](README.md)

Tachyon 2.0 manages all upstream connections in **Layer 1: Global Server Pool (`outbound_source`)** under `Routing -> Nodes & Sources`. Sources are defined once and referenced cleanly across multiple routing sections, groups, and balancers without duplicating credentials.

![Global Outbound Sources and Subscriptions Pool](../images/en/04-outbounds.webp)

## Supported Source Types

All `source_type` options available in the outbound pool editor:

| `source_type` | Purpose and Capabilities |
|---|---|
| `subscription` | HTTP/HTTPS remote subscriptions (including `happ://crypt*`, `happ://add/`, `v2raytun://import/`, `incy://add/`, Base64, JSON, and Clash YAML). Parsed via `tachyon-core subscription` with built-in fallback |
| `proxy_links` | Line-separated share URIs: `vless://`, `vmess://`, `trojan://`, `ss://`, `hysteria2://` (`hy2://`), `tuic://`, `anytls://`, `shadowtls://`, `naive+https://`, `naive+quic://` (`naive://`, `naive+h2://`, `naive+h3://`), `mieru://`, `mierus://`, `snell://`, `tewfai://`, `trusttunnel://`, `masque://`, `openconnect://`, `anyconnect://`, `mtproto://`, `tg://`, `socks://`, `socks4://`, `socks4a://`, `socks5://`, `http://`, `https://`, `ssh://`, `wireguard://`, `wg://`, `awg://`, `amneziawg://`, `vpn://`, `fptn://`, `fptnb://`, `phobos://`, `wdtt://`, `csqtt://`, `qwdtt://` |
| `amnezia_config` | Multi-profile Amnezia importer (`vpn://` with zlib/`qCompress` decompression, container profiles `amnezia-awg`, `amnezia-awg2`, `amnezia-xray`, `amnezia-ssxray`, `amnezia-shadowsocks`, multiple `.conf` files, and inline configs) |
| `awg` | Manual **AmneziaWG** (**2.0**, **3.0**, and **3.1**) and WireGuard tunnel parameters (endpoint, keys, MTU, and obfuscation fields) |
| `warp` | Native Cloudflare WARP tunnel client with automatic key provisioning, endpoint selection, MTU tuning, and `warp_proxy_section` registration routing |
| `fptn` | **FPTN** tunnel transport authenticated by access token |
| `openvpn` | OpenVPN client profile (`.ovpn` configuration, TLS certificates, username/password credentials) |
| `tewfai` | **TewFai** post-quantum (ML-KEM) transport with `tewfai_transport`, `tewfai_inner_cipher`, `tewfai_morph_profile`, and `tewfai_desync_enabled` |
| `csqtt` / `wdtt` | **CSQTT / WDTT v3** call-relay transport (`wdtt://`, `csqtt://`, `qwdtt://`) supporting TURN servers, `vk_cookie` / `vk_client_ids`, and WireGuard over CSQTT |
| `anytls` | **AnyTLS** session-multiplexed TLS transport |
| `naive` | **NaiveProxy** (HTTP/2 and HTTP/3 over Chrome-aligned TLS stack) |
| `mieru` | **Mieru** multiplexed TCP/UDP stream tunnel |
| `snell` | **Snell** v3/v4 transport with PSK and obfuscation |
| `sudoku` | **Sudoku** transport (Polymorphic AEAD with ASCII / HTTP Mask modes) |
| `masque` | **MASQUE** IP/UDP tunneling over HTTP/3 (RFC 9298) |
| `openconnect` | Compatibility with **OpenConnect / AnyConnect** SSL VPN gateways |
| `shadowtls` | **ShadowTLS** handshake wrapper utilizing a target SNI |
| `trusttunnel` | **TrustTunnel** encrypted transport |
| `tor` | Embedded **Tor Network (SOCKS5)** client (`tor_socks_port` default `9050`, `tor_bridges`) |
| `tailscale` | **Tailscale Mesh VPN** outbound (`tailscale_mode`, `auth_key`, `exit_node`, `advertise_routes`) |
| `interface` | Direct egress bound to a local network interface (`wg0`, `awg0`, `tun0` -> `direct` with `bind_interface`) |
| `outbound_json` | Raw `tachyon-core` JSON outbound object or array (including automatic `usque` -> `masque` conversion) |
| `desync` | Native `tachyon-core` packet desynchronization engine (local outbound packet modifier requiring no remote proxy — see [Chapter 07](07-desync-fuzzer.md)) |

`ssh`, `direct`, and `mtproto` (`telegram-ws`) are also supported in the outbound compiler.

## Creating and Editing a Source

Clicking **`+ Add an outbound source`** or **`Edit`** opens a two-tab modal: `Source Settings` and `Advanced & Subscription Options`.

![Outbound Source Editor Modal](../images/en/05-outbound-modal.webp)

### Core Source Fields

- **Enable**: toggles whether the source is active and compiled into `tachyon-core`.
- **Hide on Dashboard**: keeps the source active in routing while hiding its individual node cards on the Dashboard.
- **Name & Prefix Badge (`node_prefix`)**: friendly label shown across sections and balancers, plus customizable prefix badges (`node_prefix_bg`, `node_prefix_color`, 10 built-in palettes and custom color picker).
- **Country & Region Grouping**: automatic detection of country flags and world regions (`europe`, `asia`, `americas`, `other`).
- **Chaining (`outbound_detour_enabled` / `outbound_detour_section`)**: routes this source's upstream connection through another routing section (`detour`).
- **Interface Binding (`bind_interface` / `server_interfaces`)**: pins the entire source or specific nodes (`ServerName=eth1`) to a chosen WAN or tunnel interface.
- **Used in Sections / Server Groups**: direct bidirectional linking to attach this source to sections immediately.

### Protocol-Specific Notes

#### Subscriptions (`subscription`) and Node Filtering

- **Cross-Subscription Tag Deduplication**: `tachyon-core` compilation enforces globally unique outbound tags across all sources and rewrites internal `detour` / `outbounds` references automatically.
- **Refresh & Jitter**: configurable intervals (`1h`, `12h`, `1d`), update jitter (`subscription_update_jitter`: `15%`, `25%`, `40%`), automatic User-Agent selection (`auto_user_agent`), and proxy-assisted fetching (`download_via_proxy_enabled`).
- **HWID & Device Headers**: supports `auto_hwid`, `hwid` (with built-in generator), and `custom_device_headers` (`device_os`, `ver_os`, `device_model`, `device_locale`, `app_version`, `accept_language`).
- **Groups & Filters**: `include_urltest_groups`, `hide_urltest_group_outbounds`, `urltest_idle_timeout`, `hide_detour_outbounds`, `subscription_insecure`, country filters (`include_countries` / `exclude_countries`), keyword filters (`subscription_filter_include_keywords` / `exclude_keywords`), and regex filters (`filter_allow_regex` / `deny_regex`). Dynamic server telemetry tails (`| 150 GB`, `exp: ...`) are stripped automatically when matching node names.
- **TLS / Fragmentation Overrides**: available on both `subscription` and `proxy_links` via `tls_fingerprint` (uTLS: `chrome`, `firefox`, `safari`, `ios`, `edge`, `android`, `random`, `randomized`) and `tls_fragment_mode` (`tls_record`, `tls_fragment`, `tcp_fragment` with `tcp_fragment_length` and `tcp_fragment_delay`).
- Quota usage (`used_bytes / total_bytes`), expiration date, and an immediate **`Update`** trigger are shown on the source card.

#### CSQTT / WDTT Call Relay (`wdtt://`, `csqtt://`, `qwdtt://`)

Call-relay transport URIs follow the format:

```text
wdtt://password@host:3478?mode=csqtt&media=vk&vk_auth_mode=cookie#WDTT-Relay
```

Key query parameters:
- `mode`: transport variant (`wdtt`, `csqtt`, `qwdtt`).
- `media`: signaling/media backend (`vk` or compatible).
- `vk_auth_mode`: authentication mode (`cookie`, `vk_client_ids`, etc.).

#### Where to Paste Links / Subscriptions and How to Configure VLESS + XHTTP

1. Open **`Routing -> Nodes & Sources`** (or link an outbound source directly from a routing section):
   - For a **remote subscription URL** (`http://`, `https://`, `happ://`), add a source with type **`subscription`** and paste the subscription URL.
   - For **single or batch share URIs** (`vless://`, `vmess://`, `trojan://`, `ss://`, `hy2://`, `wg://`, `awg://`), add a source with type **`proxy_links`** and paste one URI per line into the links list field.
2. **XHTTP (`splithttp`)** parameters on `vless://` URIs are parsed automatically from query parameters (no manual JSON editing needed):

```text
vless://<uuid>@example.com:443?encryption=none&security=tls&type=xhttp&mode=packet-up&host=cdn.example.com&path=%2Fxhttp#Node-XHTTP
```

Supported `mode` values: `auto` (default), `packet-up`, `stream-up`, `stream-one`. The compiler also recognizes `path`, `host`, and a URL-encoded `extra` JSON object (including `xPaddingBytes`, `noGRPCHeader`, `noSSEHeader`, `scMaxEachPostBytes`, `scMinPostsIntervalMs`, and `xmux`).

#### AmneziaWG (`awg` 2.0 / 3.0 / 3.1) and Cloudflare WARP

- **WireGuard / AmneziaWG**: standard WireGuard parameters (`wg_endpoint`, `wg_local_address`, `wg_peer_public_key`, `wg_private_key`, `wg_preshared_key`, `wg_mtu`) plus AmneziaWG obfuscation versions `2.0`, `3.0`, and `3.1` (`awg_jc`, `awg_jmin`, `awg_jmax`, `awg_s1`–`awg_s4`, `awg_h1`–`awg_h4`, `awg_i1`–`awg_i5`, `awg_j1`–`awg_j3`, `awg_itime`, `awg_header_protection_key`, `awg_random_trailers`, `awg_disable_cookies`, `awg_content_padding_addition`, `awg_keepalive`, `awg_rekey_*`).
- **WARP Registration Proxy (`warp_proxy_section`)**: global setting creating a dedicated loopback inbound `warp-reg-in` (`127.0.0.1:4536`, `mixed`) routed via the selected section; if unset, registration falls back through `service-mixed-in`, active section mixed ports, and direct interfaces.

---

[Previous: Quick Start](02-quickstart.md) | [Back to Index](README.md) | [Next: Routing Sections, Conditions, .trs Lists, and Balancers](04-routing-sections-balancers.md)
