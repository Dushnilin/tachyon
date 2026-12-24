# Dashboard and Interface Shell

[Русский](../ru/ui-01-dashboard.md) | [Back to Index](README.md)

This page covers the shared shell elements of the Tachyon 2.0 web panel (`http://<LAN_IP>:1680/` and the LuCI launcher), keyboard shortcuts, the quick connection wizard, and every widget on the **Dashboard**.

![Tachyon 2.0 Web Interface Dashboard](../images/en/01-dashboard.webp)

## Navigation Structure (20 Views)

Navigation is organized into the root **Dashboard** view and 4 groups:

- **Dashboard** (`dashboard`) — live summary of routing status, traffic, router services, inbound servers, ad blocking, clients, and sections.
- **Routing** (`routing`):
  - *Routing Sections* (`section:sections`) — top-down priority rules that direct traffic.
  - *Nodes & Sources* (`section:outbounds`) — outbound pool, server groups, and live reachability prober.
  - *Traffic Conditions* (`section:conditions`) — reusable atomic and composite boolean match rules.
  - *Balancers* (`section:balancers`) — automatic selection (`urltest`) and ordered failover (`priority`) policies.
- **Clients & Network** (`clients`):
  - *Family Profiles* (`profile`, Full) — device groups, daily quotas, SafeSearch, and category blocks.
  - *Parental Control* (`schedule`, Full) — time schedules and quotas for domains, sections, or full access.
  - *Guest Mode* (`guest_mode`, Full) — LAN and router-admin isolation for guest devices with time/traffic quotas.
  - *Inbound Servers* (`server`, Full) — router-hosted VPN/proxy servers and Tailscale mesh.
- **Analytics** (`analytics`):
  - *Diagnostics* (`diagnostic`) — core telemetry, 6 subsystem checks, Doctor (17 checks), AI Doctor, fuzzer, and logs.
  - *Live Monitoring* (`monitoring`) — active, closed, and blocked connections, filters, and per-device QoS.
- **System / Settings** (`system`):
  - *Dashboard & Interface* (`settings:navigation`), *DNS & Protection* (`settings:dns`), *Network & TUN* (`settings:network`), *Services & Ports* (`settings:services`), *Components & Core* (`updates`), *Lists & Presets* (`settings:updates`), *AI & Watchdog* (`settings:ai`), *Telegram Bot* (`telegram`, Full), *Advanced Settings* (`settings:advanced`).

Other sections in this reference: [Routing](ui-02-routing.md), [Clients & Servers](ui-03-clients-servers.md), [Analytics](ui-04-analytics.md), [Settings: Interface, DNS, Network & Services](ui-05-settings-network.md), and [Settings: Updates, AI, Telegram & System](ui-06-settings-system.md).

## Panel Shell and Display Modes

The top (or left) toolbar stays accessible on every screen:

| Control | Values / Behavior | Purpose |
|---|---|---|
| **UI Mode** (`ui_mode`) | `simple` (default) / `advanced` | Simple hides rare engineering options; Advanced exposes all interception, timing, and protocol parameters |
| **Navigation Position** (`sidebar_pos`) | `top` (default) / `left` | Switches between a horizontal top bar and a left sidebar (expanded or icon-only) |
| **Layout Width** (`layout_width`) | `compact` (`1360px`, default) / `full` | Centered layout for laptops or full-width tables for wide monitors |
| **Service Controls** | `Start` / `Stop` / `Restart` | Starts, stops, or restarts `tachyon` and `tachyon-core` |
| **Save & Apply** | `Save & Apply` | Applies changes through the transactional engine with validation and rollback on failure |
| **`Tachyon Lite` Toggle** | On / Off | Quickly toggles eco mode (`lite_mode`) for RAM/CPU-constrained routers |
| **Theme & Background** | 18 built-in themes + animation toggle | Switches color schemes (13 dark, 5 light) and disables background animation to save resources |
| **Language** | `ru` / `en` | Switches the panel UI language |
| **Update Banner** | Shown when a newer version is found | Displays component and version, can be dismissed until the next release or jump to `Components & Core` |
| **`Logout` Button** | Ends session | Signs out of the standalone `:1680/` web panel (`luci` or `custom` auth mode) |

### Keyboard Shortcuts and Built-in Shell Tools

- **Command Palette (`Ctrl+K` / `Cmd+K`)**: quick search across all views, actions, routing sections, nodes, settings, and themes. Navigate with `ArrowUp`/`ArrowDown`, execute with `Enter`, close with `Esc`.
- **Privacy Mode (`Alt+P`)**: masks public IPv4 (`•••.•••.•••.•••`) and IPv6 (`••••:••••:••••`) addresses for screenshots and screen recordings while leaving well-known test domains and probe URLs visible. Persisted in `localStorage` (`tachyon_privacy_mode_v1`).
- **Change History (`configHistoryModal`)**: tracks unsaved drafts in live forms (`settings`, `guest_mode`, `telegram`), renders masked diffs (`GET /api/config/history`), runs two-step rollbacks (`POST /api/config/history/rollback`), and lets you confirm **Last Known Good** (`POST /api/lkg/confirm`) during the 180-second observation window.
- **Panel Auth (`panelAuthCard`)**: supports `luci` (OpenWrt system credentials) or `custom` (dedicated panel login/password, especially on Entware) via `/api/auth/status`, `/api/auth/credentials`, and `/api/logout`.

## Quick Connection Wizard (`+ Connection`)

The **`+ Connection`** button in the header opens a guided wizard with two flows: **Outbound Connection** (4 steps) and **Inbound Server** (3 steps).

![Tachyon 2.0 Quick Connection Wizard](../images/en/02-quick-wizard.webp)

### Outbound Flow (4 Steps)

1. **Step 1 — Preset or Quick Link Paste**:
   Includes 5 ready-made profiles and auto-detection for pasted subscriptions, share links, and `vpn://` keys:
   - `ru_all_in_one` — routes major video, voice, messaging, and AI services via auto-URLTest while keeping local services and games direct; sets `yandex_doh`.
   - `ru_essential` — single compact section covering core services, `rkn_geoblock`, and AI while keeping current DNS (`keep`).
   - `ru_max_adblock` — adds `antifilter_refilter`, social/streaming lists, `ads_hagezi_pro` ad blocking, and direct routes for local services/games.
   - `gaming_stream` — routes voice, video, Twitch, Roblox, Supercell, EA, and FACEIT through the tunnel while keeping game stores and local lists direct; sets `yandex_udp`.
   - `dpi_desync_no_vpn` — subscription-free profile creating a native packet desynchronization (`desync`) section for video and voice with `yandex_doh`.
2. **Step 2 — Connection Method (8 Options)**:
   - `subscription` — remote subscription URL (connection name and link).
   - `proxy_links` — share links (`vless://`, `hysteria2://`, `tuic://`, `trojan://`, `vmess://`, `ss://`, `anytls://`, `naive+https://`, `mieru://`, `trusttunnel://`, `tewfai://`, `csqtt://`, `masque://`).
   - `amnezia_config` — `vpn://` key or `.conf`/`.wg`/`.txt` file upload.
   - `desync` — built-in packet desynchronization (preset, mode, `fake_ttl`, `fake_sni`, CLI string, and fuzzer button).
   - `warp` — Cloudflare WARP with one-click key generation (`/usr/bin/tachyon generate_warp`), endpoint, port, MTU, and junk packet options.
   - `fptn` — FPTN access token, obfuscation mode (including `reality`), SNI, and preferred server.
   - `amnezia_premium` — `vpn://` key, inspection via `POST /api/outbounds/amnezia-premium/inspect`, protocol selection (`auto`, `awg`, `vless`, `all`), and optional endpoint/public key override.
   - `custom_proto` — manual parameters for 15 protocols: `anytls`, `naive`, `mieru`, `snell`, `masque`, `trusttunnel`, `tewfai`, `csqtt`, `shadowtls`, `openconnect`, `openvpn`, `tailscale`, `tor`, `interface`, `outbound_json`.
3. **Step 3 — Traffic Selection & Exclusions**:
   - 10 quick traffic packs (`youtube`, `discord`, `telegram`, `rkn_geoblock`, `antifilter_refilter`, `ai`, `social`, `streaming`, `gaming`, `dev_cloud`).
   - Full `tachyon-lists` catalog across 7 categories (`rkn`, `ai`, `media`, `social`, `games`, `cloud`, `extra`, 50+ lists). Lists already covered by a broader selected parent list are flagged automatically.
   - Custom domains (`customDomainsText`), direct exclusions (game stores, OS updates, push notifications, local lists), DNS for direct lists (`yandex_udp`, `yandex_dot`, `yandex_doh`, `adguard_udp`, `custom`), and optional block section (`ads_hagezi_pro` + `win_spy`).
4. **Step 4 — Global DNS & IPv6**:
   - 10 DNS presets: `autotune` (router benchmark and auto-selection), `keep`, `yandex_udp`, `yandex_doh`, `cloudflare_doh`, `cloudflare_udp`, `google_doh`, `adguard_doh`, `quad9_doh`, `custom` (`udp`/`doh`/`dot`).
   - `enableDnsDetour` — routes global DNS queries through the created tunnel section (hidden when creating a pool-only source).
   - `ipv6_mode` selector with live `WAN6 PD`, `WAN6`, and `FakeIPv6` (`fakeip_inet6_range`) indicators.

### Inbound Flow (3 Steps)

1. Choose an inbound protocol (24 wizard options including `vless` [Reality], `awg` [3.1], `awg2` [2.0], `hysteria2`, `tuic`, `tewfai`, `wdtt`, `anytls`, `shadowtls`, `mieru`, `socks`, `http`, `tailscale`, `json_inbound`).
2. Set name (`inboundName`), port (`inboundPort`), `inboundSni` (for `vless`), and country code (`inboundCountry`).
3. Pick client routing mode (`rules`, `direct`, or `section`) and toggle automatic firewall port opening (`inboundOpenFirewall`).

## Dashboard Widgets

Dashboard layout uses 5 built-in presets (`standard`, `command_center`, `noc_analytics`, `bento_cards`, `minimal_zen`) or a custom 2-column arrangement (`custom`) under **`Settings -> Dashboard & Interface`**. When the service is stopped, a start banner appears at the top.

There are **8 built-in widgets** plus an optional `Tailscale` widget:

| Widget (Key) | Display Modes | What It Shows & Available Actions |
|---|---|---|
| **KPI Summary** (`kpi`) | `cards` (default, with sparklines), `compact_strip`, `stat_pills`, `glass_telemetry`, `minimal_counters` | Active clients, active sections, total traffic, and average latency |
| **Traffic Monitor** (`traffic_chart`) | `area` (default, SVG wave), `bars`, `gauges`, `dual_telemetry` | Live Download/Upload throughput and peak rates |
| **Routing & System** (`system_status`) | `card` (default), `tiles` (2×2), `banner`, `cockpit_hud` | Exit Country, active interception mode (`TProxy`, `TUN` + stack, `eBPF TC`, `SOCKS/HTTP`, `Redirect`), `Fake-IP` status, `clash_mode` and routing scenarios switcher, `Tachyon Lite` toggle, active connections, sections, clients, CPU load/temp, IPv6 + `Leak Guard`, `Entware` badge |
| **Router Services** (`router_services`) | `strip` (default), `cards`, `minimal`, `resource_bars` | Status, RAM usage, and uptime for `Tachyon`, `Tachyon Core`, `Dnsmasq`, and overall CPU load |
| **Inbound Servers** (`inbounds`, Full) | `collapsible` (default), `expanded_cards`, `compact_chips`, `port_matrix` | Hidden when `server-inbounds` is disabled or no servers are active. Shows status/errors, devices & sessions, `↓`/`↑` speed, traffic, link/QR (`ⓘ`), settings (`⚙`), clients modal, subscription URL/QR, and jump to `Servers` |
| **Ad Blocking** (`adblock`) | `compact_bar` (default), `top_domains`, `clients_focus`, `minimal_pill` | Blocked DNS query count, top blocked domains and LAN clients, period selector (`1h`, `24h`, `7d`, `all`), refresh, and jump to `Monitoring -> Blocked` |
| **Active Clients & Domains** (`active_clients`) | `collapsible` (default), `expanded`, `domains_focus`, `client_cards` | LAN devices, sessions, traffic, top domains, and MAC privacy popover |
| **Routing Sections** (`routing_sections`) | `rows` (default), `cards_grid`, `compact_tiles`, `protocol_matrix` | Quick overview and node switching inside every section (details below) |
| **Tailscale** (`tailscale`, optional) | Shown when node is active | Tailnet status and `Ping` check button |

### Interactive Actions in the Routing Sections Widget

- **Type Filter**: defaults to `proxy` and `dpi` (`desync`); `dns`, `direct`, and `block` can be toggled on. Includes a **`Show Hidden`** toggle.
- **Bulk Check**: **`Test All Sections`** probes latency and reachability across all visible sections.
- **Temporary Override (`temp_overrides`)**: temporarily shifts a section (e.g., to direct or another node) without editing permanent rules.
- **Pin Domain to Server (`server_domain_rules`)**: quickly pins a specific domain to a selected server inside the section.
- **`URLTest` / `Priority` Info Modal**: clicking a balancer inside a section opens a modal with live multi-URL probes (`testing_urls`/`health_urls`), active-node refresh timer, and node telemetry (`ewma_rtt_ms`, `jitter_ms`, `loss_penalty_ms`, `active_conns`, `throughput_kib_s`, `quarantined`).
- **Exit Country Indicator**: resolves the actual egress country of a node (30-minute cache, up to 200 entries, 3 concurrent probes).

---

[Back to Index](README.md) | [Next: Routing (Sections, Nodes, Conditions & Balancers)](ui-02-routing.md)
