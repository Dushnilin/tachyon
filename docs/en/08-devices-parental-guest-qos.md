# Devices, Parental Control, Guest Mode, and QoS

[Русский](../ru/08-devices-parental-guest-qos.md) | [Back to Index](README.md)

The `Clients & Net...` menu groups family content filtering, screen-time quotas, isolated guest networking, and traffic prioritization. There is no separate `Local Devices` tab in navigation; LAN device discovery (`luci-rpc.getHostHints`, `getDHCPLeases`, `network.interface.dump`, `/etc/config/dhcp` on OpenWrt, or Keenetic RCI hotspot on Entware) and the persistent `device_registry` (`custom_name`, `note`, `static_lease`, `limit_up_bps`, `limit_down_bps` via `/api/devices/meta` and `/api/devices/assign`) are integrated directly into Live Monitoring, Traffic Conditions, Sections, Parental Control, and Settings.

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

## Smart Queue (SQM) and TCP BBR

Under `Settings -> Network & TUN`, Tachyon provides latency protection under heavy link saturation (bufferbloat mitigation):

- **`smart_queue`**: enables `fq_codel` queueing on the WAN interface on OpenWrt (`tc`), prioritizing DNS queries, TLS/TCP handshakes, and interactive streams. Setting a non-zero `sqm_upload_kbps` in configuration (alongside `sqm_interface` and `sqm_download_kbps`) enables **CAKE** egress shaping and `tc ingress` policing. Per-section and per-condition `dscp` marking is also supported.
- **`tcp_bbr` and `tcp_profile`**: **TCP BBR** congestion control is enabled by default (`fq`/`fq_codel` and `net.ipv4.tcp_fastopen=3`); `tcp_profile` lets you pick OS presets (`default`, `auto`, `windows`, `macos`, `ios`, `android`, `linux`) or tuning modes (`low_latency` / `throughput` in the network stack).

---

[Previous: Packet Desynchronization and Fuzzer](07-desync-fuzzer.md) | [Back to Index](README.md) | [Next: Monitoring, Diagnostics, and AI](09-monitoring-diagnostics-ai.md)
