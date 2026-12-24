# Tachyon 2.0 Documentation

Language: [Русский](../ru/README.md) | **English** | [Web Documentation](https://dushnilin.github.io/tachyon/en/)

**Tachyon 2.0** is a network routing, DNS filtering, tunneling, and adaptive packet delivery orchestration platform for **OpenWrt** (`nftables`) and **Entware** (Keenetic NDMS, Asuswrt-Merlin, Padavan, `iptables` + `ipset`) routers.

## Version 2.0 Architecture

Branch `2.0` runs as a single native Rust service (`/usr/bin/tachyon` on OpenWrt or `/opt/bin/tachyon` on Entware) paired with the built-in packet routing engine `tachyon-core` (`/usr/bin/tachyon-core` / `/opt/bin/tachyon-core`).

| Component | Path (OpenWrt / Entware) | Purpose |
|---|---|---|
| `tachyon` daemon and CLI | `/usr/bin/tachyon` / `/opt/bin/tachyon` | Route orchestration, `nftables` / `iptables` rules, DNS integration, Telegram bot, Agent REST API, MCP server, standalone web server, and LuCI `ubus` bridge |
| `tachyon-core` routing engine | `/usr/bin/tachyon-core` / `/opt/bin/tachyon-core` | Packet forwarding (TProxy / TUN), outbound and inbound transports, FakeIP, DoH/DoT/DoQ/`tdns://`, balancers, and native packet desynchronization |
| Primary configuration store | `/etc/tachyon/tachyon.yaml` / `/opt/etc/tachyon/tachyon.yaml` | Unified YAML store (`schema: tachyon/v1`; legacy `tachyon.json` is auto-migrated) |
| UI projection file | `data_dir/config_sections.json` | Configuration projection consumed by Web UI views |
| Generated engine config | `/etc/tachyon-core/config.json` / `/opt/etc/tachyon-core/config.json` | Compiled `tachyon-core` runtime configuration regenerated on startup and apply |
| Rule sets | `.trs` by default | Native binary `.trs` rule-set format (`tachyon-lists`), with `.srs` fallback compatibility for user-supplied links |

![Tachyon 2.0 Dashboard Overview](../images/en/01-dashboard.webp)

## UI Tab Reference

Detailed field-by-field guide for every screen, subtab, option, and default in the Tachyon 2.0 web panel:

| Page | Views Covered |
|---|---|
| [Dashboard & Shell](ui-01-dashboard.md) | Navigation (20 views), hotkeys (`Ctrl+K`, `Alt+P`), setup wizard, 8 widgets + `Tailscale` |
| [Routing](ui-02-routing.md) | `Routing Sections`, `Nodes & Sources` (26 types), `Traffic Conditions`, `Balancers` (12 modes) |
| [Clients & Servers](ui-03-clients-servers.md) | `Family Profiles`, `Parental Control`, `Guest Mode`, QoS, `Inbound Servers` (23 protocols) |
| [Analytics](ui-04-analytics.md) | `Diagnostics` (telemetry, 17 Doctor checks, 7-tab fuzzer) and `Live Monitoring` |
| [Settings: Interface, DNS, Network & Services](ui-05-settings-network.md) | `Dashboard & Interface`, `DNS & Protection`, `Network & TUN` (eBPF/TUN/CAKE), `Services & Ports` (Stream, TV, Smart Detect) |
| [Settings: Components, Updates, AI, Telegram & System](ui-06-settings-system.md) | `Components & Core`, `Lists & Presets`, `AI & Watchdog`, `Telegram Bot`, `Advanced Settings` |

## Table of Contents

| # | Chapter | Summary |
|---|---|---|
| 00 | [Full and Light Editions](00-editions-full-vs-light.md) | Module comparison, RAM/Flash sizing, `tachyon-core` pairing, and lossless edition switching |
| 01 | [Installation and 1.x Migration](01-installation.md) | OpenWrt (`opkg`/`apk`) and Entware (Keenetic/Merlin/Padavan) requirements, `install.sh` / `uninstall.sh` flags, 1.x migration, release channels |
| 02 | [Quick Start](02-quickstart.md) | Accessing LuCI and `:1680/`, `Ctrl+K` & `Alt+P`, 18 themes, Dashboard widgets, Quick Connection Wizard (Outbound/Inbound), route tracing |
| 03 | [Outbound Sources and Protocols](03-outbounds-protocols.md) | `tachyon-core` subscriptions, share URIs, `amnezia_config` (`vpn://`), `AmneziaWG 2.0–3.1`, `WARP`, `FPTN`, `TewFai`, `CSQTT/WDTT`, `Tor`, `Tailscale` |
| 04 | [Routing Sections, Conditions, .trs Lists, and Balancers](04-routing-sections-balancers.md) | Section priority, `fail_policy`, `anycast_ip_overrides`, Selective TProxy, boolean `expression` conditions, `.trs` lists, 12 balancer modes |
| 05 | [DNS, FakeIP, Hosts, and AdGuard Home](05-dns-hosts-adguard.md) | DoH/DoT/DoQ/`tdns://` with cert pinning, Bootstrap & Fallback, FakeIP + NCSI, DNS Speed Test, `adguard_hosts` compiler, and block stats |
| 06 | [Inbound Servers and Tailscale](06-inbound-servers-tailscale.md) | Hosting servers (`VLESS Reality`, `AWG`, `TewFai`, `WDTT`, etc.), `Auto-configure`, `/sub/:token` & QR provisioning, built-in Tailscale |
| 07 | [Packet Desynchronization and Fuzzer](07-desync-fuzzer.md) | Native `desync` in `tachyon-core`, split/fooling controls, `Discord Desync`, `auto_tune`, 7 fuzzer tabs and 12 probe suites |
| 08 | [Devices, Parental Control, Guest Mode, and QoS](08-devices-parental-guest-qos.md) | LAN device registry, family profiles, SafeSearch, DoH/DoT blocking, schedules, guest isolation, SQM (`fq_codel`/CAKE), and TCP BBR |
| 09 | [Monitoring, Diagnostics, and AI](09-monitoring-diagnostics-ai.md) | Live sessions (`Active`/`Closed`/`Blocked`), DNS Block Stats, `Switch History`, 17 Doctor checks, Self-Heal, Blackbox, and AI Doctor v4 |
| 10 | [Telegram Bot and Fleet Management](10-telegram-bot.md) | Bot token setup, `admin_ids`, Long-Polling, DPoP enrollment, quiet hours, `managed_routers` (up to 64 peers), full command reference |
| 11 | [Updates, Channels, and System Settings](11-updates-settings.md) | `auto`/`stable`/`beta` (`rc`) channels, Safe Update, `component_backup_enabled`, flash protection, eBPF/TProxy/TUN, IPv6, 18 themes |
| 12 | [Troubleshooting and FAQ](12-troubleshooting-faq.md) | Section quarantine, DNS/FakeIP/IPv6/eBPF checks, LKG rollback, Entware/Keenetic (PPE) diagnostics, Recovery Bundle |
| 13 | [CLI and Configuration Reference](13-cli-and-config.md) | All `tachyon` subcommands, env vars, OpenWrt/Entware paths, `tachyon.yaml` schema, and `tmpfs` runtime layout |
| 14 | [Agent REST API and MCP Server](14-api-and-mcp.md) | Auth, `/api/agent/v1/*` and `/api/*` endpoints, all 12 MCP tools and 6 MCP resources over `stdio` and HTTP |
| 15 | [Practical Scenarios](15-examples-scenarios.md) | Step-by-step setups for Light routers, Full gateways, Entware, Outbound Desync, and per-device rules |
| 16 | [Protocols, Transports, and Formats Reference](16-protocols-reference.md) | Complete `tachyon-core` protocol matrix, transports, CPU cipher guide, `.trs`/`.srs`, and subscription formats |

## Management Interfaces

- **Standalone Web UI (OpenWrt & Entware)**: port `1680` (`http://<LAN_IP>:1680/`, default base path `/`, configurable via `settings.listen_addr`, `settings.listen_port`, and `settings.web_base_path`).
- **LuCI (OpenWrt)**: `Services -> Tachyon` inside the standard OpenWrt web interface (launches the embedded panel).
- **CLI and local tooling**: `/usr/bin/tachyon` (OpenWrt) or `/opt/bin/tachyon` (Entware) over SSH.
