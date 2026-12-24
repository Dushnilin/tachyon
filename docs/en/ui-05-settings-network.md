# Settings: Interface, DNS, Network, and Services

[Русский](../ru/ui-05-settings-network.md) | [Back to Index](README.md)

This page documents every option on the first four **Settings** tabs: *Dashboard & Interface*, *DNS & Protection*, *Network & TUN*, and *Services & Ports*. The remaining five items are covered in [Settings: Components, Updates, AI, Telegram & System](ui-06-settings-system.md).

---

## Settings -> Dashboard & Interface (`settings:navigation`)

| Control / Key | Default | Purpose |
|---|---|---|
| `_ui_quick_controls_widget` | — | Instant shell toggles: mode (`simple`/`advanced`), menu layout (`left` expanded / `left` icons / `top`), compact top bar, layout width (`compact` `1360px` / `full`) |
| `router_name` | `''` | Router name shown in the browser tab title and header |
| `_ui_theme_widget` | — | Theme picker (18 built-in: 13 dark, 5 light), custom 12-token palette editor (JSON import), 5 sans / 4 mono fonts, 3 font sizes, auto-switch (`manual`/`system`/`schedule`) |
| `_panel_auth_widget` | — | `:1680/` web panel auth mode: system (`luci`) or dedicated login/password (`custom`) |
| `_dashboard_layout_widget` | `standard` | 5 Dashboard presets (`standard`, `command_center`, `noc_analytics`, `bento_cards`, `minimal_zen`) and 2-column editor (visibility, order, `50%`/`100%` width) |
| `default_tab` | `'dashboard'` | Initial tab (`dashboard`, `section`, `server`, `profile`, `schedule`, `monitoring`, `diagnostic`, `updates`, `settings`, `telegram`) |
| `_tabs_order_widget` | — | Menu tab ordering and visibility per group |
| `_components_visibility_widget` | — | Show/hide component cards on `Components & Core` (`show_component_*`) |

---

## Settings -> DNS & Protection (`settings:dns`)

![DNS and protection settings](../images/en/08-dns-settings.webp)

### Core Resolvers, Caching, and Failover

| Option Key | Default | Purpose |
|---|---|---|
| `_dns_benchmark_btn` / `_dns_speed_test` | — | Runs DNS Auto-Tuner and speed test against configured servers |
| `dns_type` | `'udp'` | Primary DNS protocol: `doh`, `dot`, `doq`, `udp` (`tdns://` is also supported in the server list) |
| `dns_upstream_mode` | `'sequential'` | Multi-server query mode: `sequential` or `parallel` |
| `dns_server` | `77.88.8.8` | Primary DNS server list (searchable, accepts custom URLs/IPs) |
| `bootstrap_dns_server` | `77.88.8.8` | Plain IPv4/IPv6 servers used to resolve DoH/DoT hostnames |
| `dns_fallback_server` | `[]` | Plain-UDP fallback servers (never mixed into an encrypted primary group) |
| `fallback_wan_main` / `fallback_wan_bootstrap` | `'0'` | Allow fallback to ISP/WAN DNS for main or bootstrap groups |
| `dns_check_interval` / `dns_recovery_check_interval` | `'30s'` / `'60s'` | Health-check intervals (visible when >1 server or fallback is set) |
| `dns_check_timeout` | `'2s'` | DNS probe timeout |
| `dns_failure_threshold` / `dns_recovery_threshold` | `'3'` / `'3'` | Failure and recovery thresholds (`1..10`) |
| `dns_rewrite_ttl` | `'60'` | DNS rewrite TTL |
| `dns_turbo_cache` | `'0'` | Fast in-memory hot-record cache |
| `dns_local_cache` / `dns_cache_size` | `'0'` / `'10000'` | Local cache and entry limit (hidden on Entware; shows RAM estimate) |
| `entware_dns_mode` / `entware_dns_port` *(Entware)* | `'redirect'` / `'1053'` | `redirect` (iptables redirect to port `1053`) or `override` (port `53`) |
| `_keenetic_rci_token` *(Keenetic)* | — | Stores and validates the RCI access token (`/api/keenetic/rci-token`) |

### FakeIP, Strategy, Stale Cache, and Response Guard

| Option Key | Default | Purpose |
|---|---|---|
| `dns_strategy` | `'prefer_ipv4'` | `prefer_ipv4`, `prefer_ipv6`, `ipv4_only`, `ipv6_only` (locked to `ipv4_only` when `ipv6_mode = 'off'`) |
| `fakeip_enabled` | `'1'` | Assigns virtual FakeIP addresses for accurate domain-based routing |
| `fakeip_inet4_range` | `'198.18.0.0/15'` | FakeIP IPv4 CIDR (checked for TUN overlap) |
| `fakeip_inet6_range` | `'2001:2::/48'` | FakeIP IPv6 CIDR |
| `fakeip_exclude` | `[]` | Custom FakeIP exclusions (plus 13 built-in NCSI/Captive Portal domains) |
| `dns_fastest_ip` / `dns_fastest_ip_timeout_ms` | `'0'` / `'200'` | Picks the fastest IP among multiple A/AAAA records (`50..5000` ms window) |
| `dns_reverse_mapping` | `'1'` | Reverse IP-to-domain mapping for rules and monitoring |
| `sniff_ips_excluded` / `sniff_domains_excluded` | `[]` | Exclusions from SNI/host sniffing |
| `dns_strip_svcb_hints` | `'1'` | Strips HTTPS/SVCB hints so clients do not jump to unintended QUIC/IP paths |
| `dns_desync_doh_dot` | `'0'` | Applies packet desynchronization to outbound DoH/DoT connections |
| `dns_detour_enabled` / `dns_detour_section` | `'0'` | Routes global DNS queries through a selected routing section |
| `dns_optimistic` / `dns_optimistic_timeout` | `'0'` / `'24h'` | Optimistic caching (instant stale reply + background refresh) |
| `dns_serve_stale` / `dns_serve_stale_timeout` | `'1'` / `'7d'` | Serves stale answers during upstream outages |
| `store_rdrc` | `'1'` | Retains Rejected DNS Response Cache (RDRC) |
| `dns_mdns_enabled` / `dns_dhcp_fallback` | `'0'` / `'1'` | Local `.local` (mDNS) resolution and local DHCP fallback |
| `dns_response_guard` | `'0'` | Filters suspicious DNS replies matching `dns_response_spoof_rcodes` and `dns_response_spoof_answers` |

---

## Settings -> Network & TUN (`settings:network`)

![Network, TUN, and IPv6 settings](../images/en/18-settings-network-advanced.webp)

### Routing Strategy, IPv6, and Interception Mode

| Option Key | Default | Purpose |
|---|---|---|
| `routing_strategy` | `'split'` | `split` (per-section selective routing) or `full_tunnel` (all traffic via `default_tunnel_section`) |
| `ipv6_mode` | `'auto'` | `off` (IPv4 only), `auto` (Dual-Stack when WAN6 works, guarded otherwise), `dual_stack`, `tunnel_over_v4` |
| `ipv6_leak_guard` | `'1'` | Blocks unguarded IPv6 egress when no protected path is available |
| `proxy_mode` | `'tproxy'` | Interception mode: `tproxy` (OpenWrt default), `tun` (L3 `tun0`), **`ebpf`** (Selective eBPF TC `bpf_sk_assign`), `socks` |
| `selective_tproxy` | `'1'` | In `tproxy`/`ebpf`, intercepts only FakeIP, Tailscale CGNAT, and targeted subnets |
| `ebpf_auto_fallback_tproxy` *(`ebpf`)* | `'1'` | Automatically falls back to `tproxy` if the kernel lacks required eBPF TC support |
| `ebpf_stats_enabled` *(`ebpf`)* | `'1'` | Collects live eBPF classifier counters |
| `ebpf_dscp_enabled` / `ebpf_default_dscp` *(`ebpf`)* | `'0'` / `''` | Applies DSCP marks directly inside eBPF for QoS queues |
| `ebpf_interfaces` *(`ebpf`)* | `[]` | Explicit interfaces/bridges where the TC hook is attached |
| `game_console_optimizer` / `game_console_ips` | `'0'` / `[]` | NAT and latency optimization for listed game consoles |

### `TUN` Options (visible when `proxy_mode = 'tun'`)

- `tun_kill_switch` (`'1'`) — blocks leaks if `tun0` drops.
- `tun_interface` (`'tun0'`), `tun_stack` (`'mixed'`, `system`, `gvisor`), `tun_auto_route` (`'1'`).
- `tun_mtu` (`'1400'` in UI; verify via `MtuAutoScan`), `tun_gso` (`'0'`), `tun_endpoint_independent_nat` (`'0'`), `tun_udp_timeout` (`'5m'`).
- `tun_inet4` (`'172.19.0.1/30'`), `tun_inet6` (`'fdfe:dcba:9876::1/126'`).

### QoS (CAKE), Interfaces, WAN Failover, and Scenarios

| Option Key | Default | Purpose |
|---|---|---|
| `smart_queue` | `'0'` | Enables SQM queuing (`fq_codel` / `CAKE`) |
| `qos_cake_diffserv` | `'0'` | Uses `diffserv4` instead of `besteffort` for `Gaming`/`Boost` priorities |
| `qos_inbound_limit_kbps` | `'0'` | Inbound bandwidth cap (kbps) for stable shaping |
| `tcp_profile` | `'default'` | TCP tuning profile (`default`, `auto`, `windows`, `macos`, `ios`, `android`, `linux`) |
| `selector_auto_failover` | `'0'` | Global auto-failover when a manually selected node fails |
| `source_network_interfaces` | `'br-lan'` | LAN interfaces where traffic is intercepted |
| `keenetic_policy_mode` *(Keenetic)* | — | Keenetic access-policy integration mode for TProxy/DNS |
| `excluded_ips` | `[]` | LAN clients completely excluded from interception |
| `enable_output_network_interface` / `output_network_interface` | `'0'` | Forces a specific egress WAN interface |
| `mwan3_compat` | `'0'` | Compatibility mode for multi-WAN `mwan3` |
| `enable_badwan_interface_monitoring` / `badwan_monitored_interfaces` / `badwan_reload_delay` | `'0'` / `'wan'` / `'2000'` | Reloads routing when a recovered WAN comes back up |
| `wan_failover_enabled` / `primary` / `backup` / `probe_hosts` / `failure_threshold` / `recovery_threshold` | `'0'` / `'wan'` / `'wan2'` / — / `'3'` / `'3'` | Built-in primary/backup WAN health monitoring and switching |
| `_routing_profiles_panel` | — | Routing scenarios panel (`+ Backup WAN`, `+ Allowlist`, `+ Custom Scenario`, `/etc/mwan3.user` hook installer) |
| `route_router_traffic` / `route_router_traffic_section` | `'0'` | Routes the router's own outbound traffic via a chosen section |
| `tcp_bbr` | `'1'` | Enables TCP BBR congestion control |
| `show_router_connections` | `'0'` | Displays router-originated connections in monitoring |

---

## Settings -> Services & Ports (`settings:services`)

### Panel Access, Protocol Controls, and P2P

| Option Key | Default | Purpose |
|---|---|---|
| `tailscale_web_access` | `'auto'` | Access to `:1680/` for Tailscale peers (`auto`, `1`, `0`) |
| `luci_launcher_url` / `luci_launcher_auto_open` | `''` / `'0'` | Target URL and auto-open flag for the LuCI launcher |
| `enable_yacd` / `enable_yacd_wan_access` / `yacd_secret_key` | `'0'` / `'0'` / `''` | External Clash API web panel toggle, WAN access, and secret |
| `disable_quic` | `'off'` | Drops QUIC (UDP/443): `off`, `tunneled`, or `all` |
| `block_doh` | `'0'` | Returns `NXDOMAIN` for 40+ public DoH domains (excluding your configured servers) |
| `dns_intercept_all` | `'auto'` | Intercepts port `53` traffic and blocks port `853` (`auto`, `1`, `0`) |
| `wifi_calling_direct` | `'0'` | Sends Wi-Fi Calling traffic directly |
| `corporate_vpn_direct` / `corporate_vpn_gateways` | `'0'` / `[]` | Sends corporate VPN traffic and listed gateways directly |
| `bittorrent_policy` / `p2p_ports` | `'off'` / `''` | P2P handling (`off`, `direct`, `block`) and port list |
| `desync_addr_health` / `fail_threshold` / `quarantine_secs` / `probe_attribution` | `'0'` / `'3'` / `'600'` / `'1'` | Tracks IP health under packet desynchronization and quarantines failing addresses |
| `priority_desync_degradation_failover` | `'0'` | Switches tier inside `priority` balancers on desync degradation |
| `desync_extra` | `''` | Extra JSON parameters for desynchronization |

### Tachyon Stream (`_tachyon_stream_panel`, Full)

Built-in Pure-Rust torrent streamer exposing a compatible HTTP media API (`/api/stream/*`):
- **Controls**: `Start` / `Restart` / `Stop` / `Open Web Panel`.
- **Options**: port (`8090`), `RAM Cache` (`32` MiB), `Readahead` (`8`), `Peers per Torrent` (`24`), `Max Total Peers` (`64`), `Idle Timeout` (`45` s), `USB Cache Path` (NAND flash writes are blocked), username/password, `Direct` (`false`), `DHT` (`true`), `DLNA/UPnP` (`false`).

### Tachyon TV (`_tachyon_tv_skip_panel`, Full)

YouTube Lounge helper for Smart TV SponsorBlock skipping (`/api/tv-skip/*`):
- Auto-discovery on LAN, pairing via 9–12 digit TV code, paired device list with skip counters.
- 8 segment categories: `sponsor`, `selfpromo`, `interaction`, `intro`, `outro`, `preview`, `music_offtopic`, `filler`.
- `skip_ads`, `mute_ads`, `min_segment_secs` (`2.0`), `skip_lead_secs` (`0.4`), `channel_whitelist`.

### Smart Detect (Full)

Automatically detects domains experiencing connection failures and suggests adding them to a section:
- `smart_detect` (`'0'`), `smart_detect_mode` (`'default'` / `'plus'`), `smart_detect_section` (empty = Auto), `_smart_detect_sections`, `smart_detect_expand_to_root` (`'1'`).
- Exclusions: `smart_detect_exclude` (domains) and `smart_detect_exclude_lists` (presets including `ru_whitelist`, `ru_only_inside`).
- `_smart_detect_domains` displays detected domains for quick add or ignore.

---

[Previous: Analytics (Diagnostics & Monitoring)](ui-04-analytics.md) | [Back to Index](README.md) | [Next: Settings (Components, Updates, AI, Telegram & System)](ui-06-settings-system.md)
