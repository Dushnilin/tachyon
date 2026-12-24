# Quick Start

[Русский](../ru/02-quickstart.md) | [Back to Index](README.md)

## Opening the Web Interface

After installation, the Web UI is reachable via two entry points:

- **Standalone Web UI** (works on both OpenWrt and Entware): open `http://192.168.1.1:1680/` (`listen_port` and `web_base_path` — defaulting to `/` — are configured in Settings; `/tachyon` and `/cgi-bin/luci/admin/services/tachyon` aliases are also served).
- **LuCI on OpenWrt**: open your OpenWrt web interface (`http://192.168.1.1`) and navigate to `Services -> Tachyon`, which launches the embedded Web UI.

**Authentication (`panel_auth_mode`)**:
- On **OpenWrt**, the default mode is `luci`, which authenticates against your OpenWrt `root` account via `ubus session login` (you can switch to `custom` credentials in the panel authentication card; when browsing inside LuCI `uhttpd`, standalone password controls are hidden).
- On **Entware**, the default is `custom` mode with username `admin` and password `admin` (change the password in the panel authentication card after your first sign-in).

## Dashboard Overview

The Dashboard consolidates engine telemetry, network health, leak guards, and active routing sections on a single screen.

![Tachyon 2.0 Dashboard](../images/en/01-dashboard.webp)

### Top Bar Controls, Shortcuts, and Modes

- **Search & Command Palette (`Ctrl+K` / `Cmd+K`, `Search` button)**: instant jump to any tab, setting, live node, routing section, theme, or quick action (wizard, config history, restart, mode toggles).
- **Privacy Mode (`Alt+P`)**: masks the public IP and sensitive local data across the UI while keeping the exit country flag/code and well-known probe domains visible.
- **Configuration History**: header button with an unsaved-change counter, live diff view, up to 20 saved revisions, and one-click rollback.
- **Interface mode switch (`Simple` / `Advanced`)**: reveals or hides granular engineering parameters across views.
- **`Eco Mode` (Lite)**: runs the core process at `nice 15`, enables `ct mark Short-Circuit + connlimit`, and hibernates background probes under load.
- **`Stop` / `Restart`**: immediate lifecycle control for `tachyon` and `tachyon-core`.
- **`+ Connection`**: launches the guided Quick Connection Wizard for outbound sources or inbound servers.
- **Appearance and Layout Controls**: switch navigation (`Top bar` / `Sidebar`), collapse sidebar and top bar, toggle layout width (`compact` 1360px / `full` 100%), toggle background animation, switch language (`RU` / `EN`), choose from **18 built-in themes** (13 dark and 5 light) or the custom theme editor (12 color tokens, JSON import/export), configure automatic theme switching (`manual` / `system` / `schedule`), and pick typography presets (5 sans fonts, 4 mono fonts, 3 sizes: `13px`, `14px`, `15px`).
- **Component Update Notifications**: when an update is available on the selected release channel, a top notification banner displays the pending versions with an **`Open Updates`** shortcut, alongside count badges in the sidebar and top bar.

### Dashboard Customization and Main Widgets

The Dashboard provides 5 layout presets (`standard`, `command_center`, `noc_analytics`, `bento_cards`, `minimal_zen`) plus a `custom` layout to reorder, hide, or resize (`half` / `full`) **8 built-in widgets** (plus optional `Tailscale`):

1. **KPI Cards (`kpi`)**: active LAN clients and connection count, enabled route count, cumulative session traffic (`download` / `upload`), and average outbound latency.
2. **Traffic Graph (`traffic_chart`)**: real-time throughput chart and active connection counter.
3. **System Status (`system_status`)**: active interception mode (`TProxy + Fake-IP`, `TUN`, **`eBPF TC`**, or `SOCKS`), Eco Mode state, CPU load and temperature, IPv4/IPv6 state (`Leak Guard` indicator), and exit country.
4. **Router Services (`router_services`)**: running status, RAM footprint, and uptime for `Tachyon`, `Tachyon Core`, and `Dnsmasq`.
5. **Inbound Servers (`inbounds`)**: live summary of VPN/proxy servers hosted on the router with subscription URL and QR shortcuts.
6. **Ad Blocking (`adblock`)**: blocked DNS query count, top blocked domains and clients with `1h`/`24h`/`7d`/`all` range selector and link to monitoring.
7. **Active Clients (`active_clients`)**: active LAN devices with per-device connection counts and throughput.
8. **Routing Sections (`routing_sections`)**: interactive rule cards filterable by type (`proxy`, `dpi`, `dns`, `direct`, `block`), displaying current exit nodes, measured latencies, live probes, and quick node switching for balancers. For every control and layout mode, see [Dashboard and Interface Shell](ui-01-dashboard.md).

## Using the Quick Connection Wizard

For initial setup or adding a new outbound or inbound server in one pass, click **`+ Connection`** in the top bar.

![Tachyon Quick Connection Wizard](../images/en/02-quick-wizard.webp)

The wizard supports two flows — **Outbound** and **Inbound Server** (across 11 protocols) — with automatic input detection (`https://`, `happ://crypt*`, share URIs, `vpn://`, `[Interface]`, `fptn://` / `fptnb://`), one-click Cloudflare WARP provisioning, and an express one-click launch from the first screen.

For outbound setups, **5 quick presets** and 4 guided steps are available:

1. **Scenario Type**: balanced all-in-one (`ru_all_in_one`), lightweight essential (`ru_essential`), maximum ad-block with HaGeZi Pro (`ru_max_adblock`), gaming/streaming split with direct game platforms (`gaming_stream`), or proxy-free native packet desynchronization (`dpi_desync_no_vpn`).
2. **Connection Source**: paste a subscription URL or share links (`Paste from clipboard`), provision WARP, or attach an existing source from the pool.
3. **Route & Rule Sets**: review target `.trs` rule sets and direct WAN exclusions.
4. **DNS & Launch**: pick a DNS preset (10 options covering DoH/DoT, UDP, keeping current DNS, or **Tachyon DNS Auto-Tune**) and apply the compiled configuration immediately.

## Manual 3-Step Route Setup

1. Go to `Routing -> Nodes & Sources`, click **`+ Add an outbound source`**, and paste a subscription URL or share link (`vless://`, `hysteria2://`, `AmneziaWG`, etc.).
2. Open `Routing -> Routing Sections`, click **`+ Add a section`**, select the source you created, and attach a condition or `.trs` rule-set preset.
3. Click **`Save & Apply`** — `tachyon` recompiles `tachyon-core` configuration and reloads firewall rules (`nftables` on OpenWrt or `iptables`/`ipset` on Entware) automatically.

## Verifying Route Decisions

You can inspect how any domain or destination IP will be routed before opening real connections:

- **In the Web UI**: use **Rule Tracer** / **Route Decision Explainer** under `Routing -> Traffic Conditions` or `Analytics -> Diagnostics`.
- **Via SSH CLI**:

```sh
tachyon explain example.com 192.168.1.10
tachyon route_explain 192.168.1.10 example.com 443 tcp
tachyon status
```

`explain` and `route_explain` report the exact matching section, matched condition or `.trs` list, and resulting outbound tag.

---

[Previous: Installation and 1.x Migration](01-installation.md) | [Back to Index](README.md) | [Next: Outbound Sources and Protocols](03-outbounds-protocols.md)
