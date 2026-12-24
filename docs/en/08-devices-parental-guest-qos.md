# Devices, Parental Control, Guest Mode, and QoS

[Русский](../ru/08-devices-parental-guest-qos.md) | [Back to Index](README.md)

The `Clients & Net...` menu groups family content filtering, screen-time quotas, isolated guest networking, and traffic prioritization. There is no separate `Local Devices` tab in navigation; LAN device discovery (`luci-rpc.getHostHints`, `getDHCPLeases`, `network.interface.dump`, `/etc/config/dhcp` on OpenWrt, or Keenetic RCI hotspot on Entware) and the persistent `device_registry` (`custom_name`, `note`, `static_lease`, `limit_up_bps`, `limit_down_bps` via `/api/devices/meta` and `/api/devices/assign`) are integrated directly into Live Monitoring, Traffic Conditions, Sections, Parental Control, and Settings.

## Keenetic Policies as a Device Source (Instead of MAC Lists)

On Keenetic routers, devices can be matched not only by static MAC address but also by **Keenetic access policy** — a named group managed inside the Keenetic web interface. Traffic Conditions and Routing Sections show a `Keenetic Policies` multi-select (Keenetic only) stored as `source_policies` (UCI `list source_policies`).

- **The router is the source of truth.** Policy membership lives in Keenetic rather than Tachyon. Roughly every 60 seconds Tachyon queries RCI (`/rci/show/ip/policy` + `/rci/show/ip/hotspot`), resolves policies to MAC addresses, and caches them in `keenetic-policy-macs.json`. Effective MAC matching merges explicit `source_macs` and `resolved_policy_macs`.
- **Fail-closed behavior.** If policies are assigned but resolution returns zero MACs or fails (missing RCI token, RCI error, renamed/deleted policy), the condition/section **emits no rules** — it never widens to a catch-all, and OR-sections referencing it are skipped rather than matching unintended clients.

### RCI Access Token (Required on KeeneticOS 5.2+)

Reading `/rci/show/ip/policy` requires a Keenetic access token:

1. In the Keenetic Web UI, open **Users (Device User Management) -> Access Tokens -> Add Token**.
2. Paste the token in Tachyon under **Settings -> RCI access token** (shown only on Keenetic). It is saved to `/opt/etc/tachyon-rci.token` with mode `600`, and `GET` endpoints never expose it in plaintext.
3. CLI fallback if needed:

   ```sh
   echo 'YOUR_RCI_TOKEN' > /opt/etc/tachyon-rci.token && chmod 600 /opt/etc/tachyon-rci.token
   ```

   Clear the field in the UI (or call `POST /api/keenetic/rci-token` with `{"remove": true}`) or run `rm -f /opt/etc/tachyon-rci.token` to remove it.

## Family Profiles and Parental Control

Under `Clients & Net... -> Family Profiles`, LAN devices are grouped into reusable profiles (`ParentalProfile`) so quotas and content policies apply consistently across a household member's devices.

![Family Profiles Management](../images/en/11-profiles-parental.webp)

### Family Profile Features (`profile`)

- **Device Assignment (`device_ips`) & Avatars**: pick discovered LAN hosts or enter IPv4/MAC (`AA:BB:CC:DD:EE:FF`) addresses, with 9 selectable profile avatars (`avatar`).
- **Daily Screen-Time Quota (`daily_quota_minutes`) & Quick Pause**: daily active network allowance in minutes (`0` for unlimited), managed live via `/api/profiles/quota` (`+30m`, 1-hour pause `paused_until_unix`, resume, reset). When paused or exhausted, profile MACs are blocked at firewall level (`collect_parental_blocked_macs`).
- **SafeSearch (`safe_search`, enabled by default)**: enforces Google, Yandex, Bing, DuckDuckGo SafeSearch and YouTube Strict Restricted Mode via DNS rewrite.
- **Block Encrypted DNS (`block_doh`, enabled by default)**: drops port `853` (DoT) and known public DoH/Private Relay endpoints for devices in the profile.
- **Profile Blocked Sites (`blocked_domains`)**: supports `full:`, `keyword:`, and `regex:` prefixes plus 6 category quick-fill buttons in the UI (`social`, `video`, `gaming`, `adult`, `messengers`, `shopping`).
- **Telegram Alerts**: notifies parent admins when a profile hits its daily time cap or attempts to reach a blocked site.

### Schedule Rules (`schedule`)

Under `Clients & Net... -> Parental Control`, time-window rules (`time_mode`: `always` or `start_time`–`end_time`, supporting overnight ranges such as `22:00–08:00` and weekday masks `days`) control a `target` (`domains`, `all`, or `sections`), `mode` (`block` / `allow`, including `direct`), `dns_level`, and optional `daily_quota_minutes` (when `target == 'all'`).

## Guest Mode (`guest_mode`)

Under `Clients & Net... -> Guest Mode`, Tachyon isolates visitor devices from your internal network and router admin interface without requiring a separate hardware VLAN.

![Guest Mode Configuration and Quotas](../images/en/12-guest-mode.webp)

### Guest Mode Options

- **Policy Mode (`mode`)**:
  - *Selected Devices* (`selected`): only entries in `guest_devices` are isolated.
  - *Inverted / Zero-Trust* (`inverted` / `zero_trust`; `all` is also supported in backend): all LAN clients are treated as guests except those explicitly listed in `trusted_devices`.
- **Isolate Local LAN (`isolate_lan`)**: drops guest traffic targeting RFC1918 subnets and local IPv6 prefixes.
- **Block Router Admin Access (`block_router_admin`)**: denies guest access to Web UI, SSH, and Clash API ports while keeping DHCP (`67`, `68`, `547`) and DNS (`53` / local inbound) operational.
- **Allow Proxy Routing (`allow_proxy`)**: controls whether guests can traverse proxy routing sections or exit exclusively via direct WAN.
- **Schedule, Notifications, and Config Parameters**:
  - Active days (`days`), schedule window (`start_time` to `end_time`), and Telegram notifications (`notify`, enabled by default).
  - `bandwidth_limit_mbps` and `allowed_ports` are enforced in `nftables`/`iptables` (configured via backend config/API); `daily_time_limit` and `daily_traffic_limit` are stored as UI/config metadata.

## Smart Queue (SQM), Per-device CAKE QoS, and TCP BBR

Under `Settings -> Network & TUN`, Tachyon provides latency protection under heavy link saturation (bufferbloat mitigation):

- **`smart_queue` and `qos_cake_diffserv`**: enables `fq_codel` / **CAKE** queuing on the WAN interface (OpenWrt with `tc`); `qos_cake_diffserv` switches CAKE to **`diffserv4`** (instead of `besteffort`) to prioritize gaming and interactive flows. Inbound shaping is set via `qos_inbound_limit_kbps`.
- **Per-device CAKE QoS and Speed Limits**: from the **`Trace / QoS`** modal inside `Analytics -> Live Monitoring` (`GET/POST /api/devices/qos`), assign any LAN device **`Normal`**, **`Gaming`**, **`Bulk`**, **`Boost`** (persistent), or timed **`Boost 15m` / `30m` / `60m`** with automatic revert, plus timed bandwidth caps via `POST /api/devices/limit`. The modal reports the active engine (`dscp_only` or `sqm_cake`).
- **`tcp_bbr` and `tcp_profile`**: **TCP BBR** congestion control is enabled by default (`fq`/`fq_codel` and `net.ipv4.tcp_fastopen=3`); `tcp_profile` selects an OS tuning preset (`default`, `auto`, `windows`, `macos`, `ios`, `android`, `linux`).

## Built-in Media Services (Full): Tachyon Stream and Tachyon TV

In the **Full** edition under **`Settings -> Services & Ports`**, two additional modules are available (see [Settings: Services & Ports](ui-05-settings-network.md#settings---services--ports-settingsservices)):

- **Tachyon Stream (`tachyon-stream`, `/api/stream/*`)**: built-in Pure-Rust torrent and DLNA streamer with bounded RAM (`RAM Cache`, `Readahead`, per-torrent and global peer limits), OOM protection, and a compatible HTTP streaming API for media players. Caching to internal router NAND flash is blocked (RAM or external USB storage only).
- **Tachyon TV (`tv-skip`, `/api/tv-skip/*`)**: Smart TV YouTube Lounge helper for automatic SponsorBlock segment skipping (LAN discovery, 9–12 digit TV code pairing, 8 segment categories, `skip_ads` / `mute_ads`, and channel whitelist).

See [Clients, Controls & Inbound Servers](ui-03-clients-servers.md) for every field in Family Profiles, Parental Control, and Guest Mode.

---

[Previous: Packet Desynchronization and Fuzzer](07-desync-fuzzer.md) | [Back to Index](README.md) | [Next: Monitoring, Diagnostics, and AI](09-monitoring-diagnostics-ai.md)
