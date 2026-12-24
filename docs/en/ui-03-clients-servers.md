# Clients, Controls, and Inbound Servers

[Русский](../ru/ui-03-clients-servers.md) | [Back to Index](README.md)

The **Clients & Network** section houses four **Full**-edition screens: Family Profiles, Parental Control, Guest Mode, and Inbound VPN/proxy servers (including Tailscale). In **Light**, these views are hidden while existing settings in `tachyon.yaml` are preserved.

---

## Clients & Network -> Family Profiles (`profile`)

![Family profiles and parental control](../images/en/11-profiles-parental.webp)

Profiles group home devices (e.g., Kids, Console, IoT) so quotas, SafeSearch, and permanent category blocks can be managed in one place.

| Option Key | Default | Purpose |
|---|---|---|
| `enabled` | `'1'` | Enables the profile |
| `avatar` | `'child'` | Icon: `toddler`, `child`, `teen`, `gamer`, `phone`, `laptop`, `family`, `strict`, `iot` |
| `label` | — | Required profile name |
| `device_ip` | `[]` | Bound LAN devices (IP or MAC via the unified `local_devices` picker) |
| `daily_quota_minutes` | `'0'` | Daily screen-time quota (`0..1440` min; `0` = unlimited) |
| `safe_search` | `'1'` | Forces SafeSearch (Google, Yandex, Bing, DuckDuckGo) and YouTube Strict Restricted Mode via DNS rewrite |
| `block_doh` | `'1'` | Blocks port `853` (DoT), known DoH endpoints, and Private Relay for profile devices |
| `blocked_domains` | — | Permanently blocked domains (24/7; supports `full:`, `keyword:`, `regex:`, `*.`). Includes 6 category preset buttons: `social` (19), `video` (16), `gaming` (15), `adult` (16), `messengers` (15), `shopping` (13) |
| `notify` | `'1'` | Sends Telegram alerts on quota exhaustion or blocked-site attempts |

The table displays avatar/name, `MAC:`/`IP:` badges, quota, active feature badges (`SafeSearch`, `Anti-Bypass DoH`, domain count, Telegram), and status.

---

## Clients & Network -> Parental Control (`schedule`)

Schedule rules block or allow access by time window, weekdays, and daily quota for profiles or individual devices.

| Option Key | Default | Purpose |
|---|---|---|
| `enabled` / `label` | `'1'` / — | Enables and names the rule |
| `profile` / `device_ip` | `[]` | Target family profiles and extra IPs/MACs |
| `target` | `'domains'` | Scope: `domains` (specific sites), `all` (full internet / quota), or `sections` (selected routing sections) |
| `sections` | `[]` | Target sections when `target = 'sections'` |
| `action` | `'block'` | `block` during the window or `allow` **only** during the window |
| `_time_mode` | `'always'` | `always` (24/7) or `interval` (scheduled hours) |
| `start_time` / `end_time` | `'22:00'` / `'08:00'` | `HH:MM` interval; overnight ranges supported |
| `days` | Empty (every day) | Active weekdays (`monday`..`sunday`) |
| `daily_quota_minutes` | `'0'` | Daily minute quota (`0..1440`) when `target = 'all'` |
| `blocked_domains` | — | Domain list with the same 6 category presets (when `target = 'domains'`) |
| `mode` | `'block'` | `block` (denylist) or `allow` (allowlist — only listed sites permitted) |
| `dns_level` | `'1'` | Returns `NXDOMAIN` at DNS level |
| `notify` | `'0'` | Sends Telegram notifications when triggered |

Live status shows `Disabled`, `Active (Allowed)`, `Active (Blocking)`, or `Pending`.

---

## Clients & Network -> Guest Mode (`guest_mode`)

![Guest mode settings](../images/en/12-guest-mode.webp)

Isolates guest devices from the LAN and router administration, or enforces **Zero-Trust** mode (everyone is treated as a guest unless explicitly trusted).

| Option Key | Default | Purpose |
|---|---|---|
| `enabled` | `'0'` | Enables guest mode |
| `mode` | `'selected'` | `selected` (listed devices are guests) or `inverted` (Zero-Trust: everyone except `trusted_devices`) |
| `guest_devices` / `trusted_devices` | `[]` | IP/CIDR/MAC lists via `local_devices` |
| `isolate_lan` | `'1'` | Blocks access to LAN subnets (RFC1918 and local IPv6) |
| `block_router_admin` | `'1'` | Blocks access to LuCI, SSH, and API (DHCP and DNS remain available) |
| `allow_proxy` | `'1'` | Allows guest traffic through proxy sections in TProxy mode |
| `daily_time_limit` | `'0'` | Daily online quota (`0..1440` min; `0` = unlimited) |
| `daily_traffic_limit` | `'0'` | Daily download+upload quota in MB (`0` = unlimited) |
| `start_time` / `end_time` / `days` | `08:00` / `22:00` / all | Allowed access window and weekdays |
| `notify` | `'1'` | Telegram alert when a guest exhausts quota |

---

## Local Device Registry and Per-device CAKE QoS

- **Unified device picker (`local_devices`)** merges `luci-rpc.getHostHints`, `getDHCPLeases`, router interfaces (filtered out), and static `dhcp.host` entries. Offline devices are tagged `(not seen now)`. Reused across profiles, schedules, guest mode, conditions, `excluded_ips`, `game_console_ips`, and monitoring filters.
- **Per-device QoS / CAKE**: controlled from the **`Trace / QoS`** modal inside **`Analytics -> Live Monitoring`** (`GET /api/diagnostics/device-trace`, `POST /api/devices/qos`).
  - Per-device presets: `Normal`, `Gaming`, `Bulk`, `Boost` (persistent), `Boost 15m`, `Boost 30m`, `Boost 60m` (countdown `boost_until` then reverts to base profile).
  - Displays active runtime engine: `dscp_only` (DSCP marking) or `sqm_cake` (`CAKE diffserv4` / `besteffort`).
  - Global SQM options live in **`Settings -> Network & TUN`** (`smart_queue`, `qos_cake_diffserv`, `qos_inbound_limit_kbps`, `ebpf_dscp_*`).

---

## Clients & Network -> Inbound Servers (`server`)

![Inbound servers and Tailscale](../images/en/10-inbound-servers.webp)

Host up to 23 inbound VPN/proxy server types plus built-in **Tailscale**, and share client configs, QR codes, and subscriptions.

### Supported Protocols (`protocol`, 23 Types)

| Protocol | Key Features & Options |
|---|---|
| `tailscale` *(default when available)* | Built-in `tachyon-core` mesh node: `tailscale_auth_key`, `tailscale_control_url`, `tailscale_hostname`, `tailscale_advertise_exit_node` (`'1'`), `tailscale_advertise_routes` (subnet router), `tailscale_accept_routes`, `tailscale_ephemeral`, `tailscale_accept_dns` (`'1'`), `tailscale_accept_default_resolvers` (`'1'`), `tailscale_exit_node`, `tailscale_exit_node_allow_lan_access`, `tailscale_relay_server_port`, `tailscale_relay_server_static_endpoints`, `tailscale_auto_firewall` (`'1'`) |
| `vless` | `reality` / `tls` / `none`, `vless_flow` (`none` / `xtls-rprx-vision`), `server_uuid` |
| `shadowsocks` | `aes-128-gcm` (default), `aes-256-gcm`, `chacha20-ietf-poly1305`, `xchacha20-ietf-poly1305`, `2022-blake3-*`; plugins `obfs-local`, `v2ray-plugin` |
| `socks` / `http` / `mixed` | Proxy servers with optional auth (`socks_auth_enabled`, username/password) |
| `vmess` / `trojan` | `tls` / `none`, UUID / password, `vmess_alter_id` (`'0'`) |
| `hysteria2` | `tls`, password, `salamander` obfuscation (`hysteria2_obfs_password`) |
| `awg` | AmneziaWG `2.0` / `3.0` / `3.1` server: addresses, MTU (`1280`), keepalive (`25`), keys, `jc`/`jmin`/`jmax`, `s1..s4`, `h1..h4`, `i1..i5`, extended `3.0`/`3.1` options |
| `tuic` | `tls`, UUID/password, `tuic_congestion_control` (`bbr` / `cubic` / `new_reno`) |
| `anytls` / `naive` / `fptn` | TLS-backed authenticated servers |
| `shadowtls` | `shadowtls_handshake_server` (`www.microsoft.com`), port `443`, `shadowtls_version` (`3` / `2`) |
| `mieru` | `mieru_transport` (`TCP` / `UDP`), port ranges (`2012-2022`) |
| `trusttunnel` | `tls`, username/password, `trusttunnel_quic` (`'0'`) |
| `tewfai` | `tcp`/`quic`, `tewfai_inner_cipher`, `tewfai_morph_profile`, `tewfai_pqc_enabled` (`'1'`), `tewfai_handover_enabled` (`'1'`), `tewfai_fec_enabled`, `tewfai_shaper_enabled` (`'1'`), `tewfai_mtu` (`1400`) |
| `masque` | `tls`, `masque_ipv4_pool`/`masque_ipv6_pool`, `masque_mtu` |
| `openconnect` | `openconnect_flavor` (`anyconnect`, `globalprotect`, `nc`, `f5`, `fortinet`, `pulse`), cookie, `urlpath`, MTU, `ip`/`esp`/`dtls` |
| `wdtt` | CSQTT / WDTT v3: `wdtt_mode` (`csqtt`, `csqtt_v1`, `wg`, `raw`, `all`), `wdtt_obfs` (`audio`, `video`, `unified`), IPv4 pools, client DNS, MTU |
| `mtproto` (**+ Telegram WS Proxy**) | `mtproto_secret`, `mtproto_faketls` (`google.com`), **`mtproto_telegram_ws` (`'1'` default — direct `wss://kws*.web.telegram.org/apiws` bridge from router)**, `mtproto_padding` (`'1'`), `mtproto_concurrency`, `domain_fronting_*`, `mtproto_prefer_ip`, `mtproto_auto_update`, timeouts |
| `json_inbound` | Custom raw inbound JSON object (`inbound_json`) |

### Shared Fields, Transports, and TLS/Reality

- **Network & Exposure**: `enabled` (`'1'`), `label`, `server_country` (`'RU'`), `behind_reverse_proxy` (`'0'` — binds `127.0.0.1`, closes WAN firewall port, sets public port `443`), `open_firewall_port` (`'1'`), `listen` (`0.0.0.0`), `listen_port` (`443`), `public_host`, `public_port`.
- **Client Routing**: `routing_mode` (`rules`, `direct`, or `section` with `routing_section`), LAN isolation (`isolate_lan_for_users`, `isolated_users`).
- **TLS / Reality**: `security` (`reality` / `tls` / `none`), `tls_server_name`, `tls_alpn` (`h3`, `h2`, `http/1.1`), cert/key paths; Reality uses `reality_handshake_server` (`www.microsoft.com`), port `443`, keys, `short_id`, `max_time_difference` (`1m`), `client_fingerprint` (`chrome`, `firefox`, `edge`, `safari`, `ios`, `android`, `random`).
- **Transports** (`vless`, `vmess`, `trojan`): `tcp`, `ws`, `grpc`, `http`, `httpupgrade`, `kcp` (`srtp`/`utp`/`wechat-video`/`dtls`/`wireguard`/`dns`, `seed`, `congestion`), `quic`, `xhttp` (`mode`: `auto` / `packet-up` / `stream-up` / `stream-one`), plus `transport_path`, `transport_host`, `transport_hosts`, `transport_service_name`.

### Auto-configure, QR, Multi-user Clients, and WAN Subscriptions

- **`Auto-configure`**: inspects router networking (`/usr/bin/tachyon get_router_network_env`), selects a free TCP/UDP port, detects public IP/DDNS and country, and generates keys, UUIDs, certificates, and obfuscation values in one click.
- **Info & QR Modal (`ⓘ`)**: chooses WAN/DDNS/LAN address with CGNAT warning, enlarges QR on click; for `awg` switches versions (`2.0`, `1.0`, `3.0`, `3.1`, `WireGuard`) and `.conf` / `vpn://`; for `fptn` switches `Link` / `Token`.
- **Multi-user Mode (Full, 16 protocols)**: adds users with GiB quotas, expiry (`No expiry`, `+7/30/90 days`), status badges (`active`, `expired`, `quota_exceeded`, `disabled`), traffic reset, toggle, per-user QR/subscription, and `.conf` download.
- **Server Subscriptions (`Configure subscription`)**: `server_subscription_enabled`, `server_subscription_host`, `server_subscription_scheme` (`https` / `http`), `server_subscription_port` (`443`), `server_subscription_format` (`base64` / `plain`), `server_subscription_mode` (`all` / `selected`), `server_subscription_servers`, rotatable 64-hex `server_subscription_token`. Serves `<scheme>://<host>:<port>/cgi-bin/tachyon-sub/<token>?format=<format>`.
- **Isolated WAN HTTPS Publication (`sub_wan`)**: exposes only `/sub/<token>` via a dedicated uHTTPd instance and fw4 rule (`server_sub_wan_enabled`, `server_sub_wan_domain`, `server_sub_wan_port` `8449`, `server_sub_wan_cert`, `server_sub_wan_key`).

---

[Previous: Routing](ui-02-routing.md) | [Back to Index](README.md) | [Next: Analytics (Diagnostics & Monitoring)](ui-04-analytics.md)
