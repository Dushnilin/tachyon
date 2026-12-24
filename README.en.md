<p align="center">
  <img src="./assets/readme/hero.svg" width="100%" alt="Tachyon — network routing, proxy orchestration, and L3/L4 traffic shaping for OpenWrt and Entware">
</p>

<p align="center">
  <a href="https://github.com/Dushnilin/tachyon/releases"><img src="https://img.shields.io/github/v/release/Dushnilin/tachyon?include_prereleases&color=38bdf8&labelColor=19191b" alt="Latest Release"></a>
  <a href="https://openwrt.org/"><img src="https://img.shields.io/badge/openwrt-23.05%20%7C%2024.10%20%7C%2025.x%20%7C%20snapshot-232325?labelColor=19191b" alt="OpenWrt Compatibility"></a>
  <a href="docs/en/01-installation.md#entware-keenetic-asuswrt-merlin-padavan-generic-entware"><img src="https://img.shields.io/badge/entware-keenetic%20%7C%20merlin%20%7C%20padavan-232325?labelColor=19191b" alt="Entware Compatibility"></a>
  <a href="https://github.com/Dushnilin/tachyon-core"><img src="https://img.shields.io/badge/engine-tachyon--core%20(pure%20rust)-232325?labelColor=19191b" alt="Routing Engine"></a>
  <a href="https://github.com/Dushnilin/tachyon-lists"><img src="https://img.shields.io/badge/lists-tachyon--lists%20(143)-232325?labelColor=19191b" alt="Tachyon Lists"></a>
  <a href="https://t.me/tachyon_proxy"><img src="https://img.shields.io/badge/telegram-%40tachyon__proxy-232325?labelColor=19191b" alt="Telegram Channel"></a>
  <a href="./LICENSE"><img src="https://img.shields.io/github/license/Dushnilin/tachyon?color=232325&labelColor=19191b" alt="License"></a>
</p>

<p align="center">
  <sub><a href="README.md">Русский</a> · <b>English</b> · <a href="https://dushnilin.github.io/tachyon/en/">Docs Site</a> · <a href="docs/en/README.md">Markdown</a> · <a href="https://github.com/Dushnilin/tachyon-core">tachyon-core</a> · <a href="https://github.com/Dushnilin/tachyon-lists">tachyon-lists</a> · <a href="https://boosty.to/tachyon">Boosty</a></sub>
</p>

---

**Tachyon 2.0** is a network routing, selective proxy orchestration, and L3/L4 traffic-shaping package for **OpenWrt** (`23.05`, `24.10`, `25.x`, `SNAPSHOT`, `nftables`) and **Entware** (Keenetic NDMS, Asuswrt-Merlin, Padavan, Generic Entware, `iptables` + `ipset`) routers. Branch `2.0` runs on a unified **Pure Rust** stack (`zero-c-crypto`, zero C/FFI dependencies and zero external script runtimes).

A single control daemon (`tachyon` at `/usr/bin/tachyon` on OpenWrt or `/opt/bin/tachyon` on Entware) provides the web UI (`:1680/` + LuCI launcher), routing & firewall compiler, autonomous Watchdog with Last-Known-Good (`LKG`) confirmation, **AI Doctor** self-diagnostics, a **Telegram management bot**, an **HTTP REST Agent API**, and an **MCP server** (12 tools and 6 resources). Connection handling, DNS resolution, and built-in packet desynchronization (`Outbound Desync`) run natively inside **[tachyon-core](https://github.com/Dushnilin/tachyon-core)** (~4.2 MiB idle RAM) without third-party proxy engines or external desync daemons.

---

## Documentation

Complete user and engineering documentation for **Tachyon 2.0 (Full & Light)** with Web UI screenshots is published on GitHub Pages and in the repository: **[Open Docs Site (EN)](https://dushnilin.github.io/tachyon/en/)** · **[Русская документация](https://dushnilin.github.io/tachyon/)** · **[GitHub Index](docs/en/README.md)**.

<p align="center">
  <img src="./docs/images/en/01-dashboard.webp" width="92%" alt="Tachyon 2.0 Web UI Dashboard">
</p>

| Chapter | Summary |
|:---|:---|
| [00 — Full and Light Editions](docs/en/00-editions-full-vs-light.md) | Module matrix, RAM/Flash sizing, `tachyon-core` pairing, and lossless live edition switching |
| [01 — Installation & 1.x Migration](docs/en/01-installation.md) | OpenWrt (`opkg` / `apk`) and Entware (Keenetic/Merlin/Padavan) requirements, `install.sh` (`--light`) & `uninstall.sh` flags, migrating via `import-legacy` |
| [02 — Quick Start](docs/en/02-quickstart.md) | Accessing LuCI and `:1680/`, `Ctrl+K` & `Alt+P`, 18 themes, Dashboard widgets, Quick Connection Wizard, route tracing |
| [03 — Outbound Sources & Protocols](docs/en/03-outbounds-protocols.md) | `tachyon-core` subscriptions, URIs, `amnezia_config` (`vpn://`), `AmneziaWG 2.0–3.1`, `WARP`, `FPTN`, `TewFai`, `CSQTT/WDTT`, `Tor`, `Tailscale` |
| [04 — Routing Sections, Conditions, .trs & Balancers](docs/en/04-routing-sections-balancers.md) | Priority ordering, `fail_policy`, `anycast_ip_overrides`, Selective TProxy, boolean `expression` conditions, `.trs` lists, 12 balancer modes |
| [05 — DNS, FakeIP, Hosts & AdGuard Home](docs/en/05-dns-hosts-adguard.md) | DoH/DoT/DoQ/`tdns://` (cert pinning), Bootstrap & Fallback, FakeIP + NCSI, DNS Speed Test, `adguard_hosts` compiler & block stats |
| [06 — Inbound Servers & Tailscale](docs/en/06-inbound-servers-tailscale.md) | Hosting servers (`VLESS Reality`, `AWG`, `TewFai`, `WDTT`, etc.), `Auto-configure`, `/sub/:token` & QR codes, embedded Tailscale |
| [UI — Dashboard & Shell](docs/en/ui-01-dashboard.md) | Navigation (20 views), hotkeys (`Ctrl+K`, `Alt+P`), setup wizard, and all 8 widgets + `Tailscale` |
| [UI — Routing](docs/en/ui-02-routing.md) | Field-by-field guide for `Sections`, `Nodes & Sources` (26 types), `Conditions`, and `Balancers` (12 modes) |
| [UI — Clients & Servers](docs/en/ui-03-clients-servers.md) | `Family Profiles`, `Parental Control`, `Guest Mode`, QoS, and `Inbound Servers` (23 protocols) |
| [UI — Analytics](docs/en/ui-04-analytics.md) | `Diagnostics` (telemetry, 17 Doctor checks, 7-tab fuzzer) and `Live Monitoring` |
| [UI — Settings: Network & Services](docs/en/ui-05-settings-network.md) | `Dashboard & Interface`, `DNS & Protection`, `Network & TUN` (eBPF/TUN/CAKE), and `Services & Ports` |
| [UI — Settings: System & AI](docs/en/ui-06-settings-system.md) | `Components & Core`, `Lists & Presets`, `AI & Watchdog`, `Telegram Bot`, and `Advanced Settings` |
| [07 — Packet Desynchronization & Fuzzer](docs/en/07-desync-fuzzer.md) | Native `desync` in `tachyon-core`, splitting/fooling flags, `Discord Desync`, `auto_tune`, 7 fuzzer tabs and 12 probe suites |
| [08 — Devices, Parental Control, Guest Mode & QoS](docs/en/08-devices-parental-guest-qos.md) | LAN device registry, family profiles, SafeSearch, DoH/DoT blocking, schedules, guest isolation, SQM (`fq_codel`/CAKE) & BBR |
| [09 — Monitoring, Diagnostics & AI](docs/en/09-monitoring-diagnostics-ai.md) | Live connections (`Active`/`Closed`/`Blocked`), DNS block stats, `Switch History`, 17 Doctor checks, Self-Heal & AI Doctor v4 |
| [10 — Telegram Bot & Fleet Management](docs/en/10-telegram-bot.md) | Token setup, `admin_ids`, Long-Polling, chat import, quiet hours, `managed_routers` (up to 64 peers), full command reference |
| [11 — Updates, Channels & System Settings](docs/en/11-updates-settings.md) | `auto`/`stable`/`beta` (`rc`) channels, scheduled auto-updates, `component_backup_enabled`, NAND wear guard, TProxy/TUN, IPv6 |
| [12 — Troubleshooting & FAQ](docs/en/12-troubleshooting-faq.md) | Quarantined sections, DNS/leak checks, `LKG` rollback, Entware/Keenetic (PPE) diagnostics, RAM/Flash tuning, `support_bundle` |
| [13 — CLI & Configuration Reference](docs/en/13-cli-and-config.md) | `tachyon` subcommands, env vars, OpenWrt/Entware paths, `tachyon.yaml` schema, and `tmpfs` paths |
| [14 — Agent REST API & MCP Server](docs/en/14-api-and-mcp.md) | Auth, `/api/agent/v1/*` & `/api/*` endpoints, `stdio` & HTTP MCP setup across all 12 tools and 6 resources |
| [15 — Practical Scenarios](docs/en/15-examples-scenarios.md) | Step-by-step setups for Light routers, Full gateways, Entware, Outbound Desync, and per-device rules |
| [16 — Protocols, Transports & Formats](docs/en/16-protocols-reference.md) | Complete `tachyon-core` protocol matrix, transports, CPU cipher guide, `.trs`/`.srs`, and subscription formats |

---

<p align="center">
  <img src="./assets/readme/section-quickstart.svg" width="100%" alt="01 — Quick Start & Transactional Installation (install.sh)">
</p>

<p align="center">
  <img src="./assets/readme/install_terminal.svg" width="100%" alt="Tachyon transactional installer command">
</p>

Run the transactional installer in a single SSH command on the router:

```bash
wget -O /tmp/tachyon-setup.sh https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh && sh /tmp/tachyon-setup.sh
```

To install `2.0` pre-release builds (`--channel beta`), target Entware explicitly, or perform a dry run:

```bash
# Non-interactive install from the 2.0 beta/rc channel:
sh /tmp/tachyon-setup.sh -y --channel beta

# Entware install (Keenetic, Asuswrt-Merlin, Padavan):
sh /tmp/tachyon-setup.sh -y --platform entware --root /opt

# Dry run (resolve release and print plan without modifying router):
sh /tmp/tachyon-setup.sh --dry-run --channel beta
```

| Option or Mechanism | Behavior |
|:---|:---|
| `--platform <auto\|openwrt\|entware>` | Selects target platform: `auto` (default), `openwrt`, or `entware` (`--root <DIR>`, default `/opt`) |
| `--channel <auto\|stable\|beta>` | Selects `2.0` release channel: `auto` prefers stable `2.x` and falls back to the latest `2.x` prerelease; `--prerelease` aliases `--channel beta` |
| `--tag <vX.Y.Z>` | Installs an exact release tag (e.g. `v2.0.0-beta.1` or `v2.0.0`) |
| `--format <auto\|apk\|ipk>` | Selects package format: `apk` (OpenWrt 25+), `ipk` (23.05–24.10), or `.tar.gz` archive on Entware |
| `--arch <arch>` | Overrides target architecture instead of auto-detection |
| `--proxy <URL>` / `--mirror <URL>` | Downloads via HTTP/HTTPS/SOCKS5 proxy (`TACHYON_PROXY`) or custom GitHub mirror prefix (`TACHYON_MIRROR`) |
| `--reinstall` / `--repair` | Reinstalls packages over existing configs, restarts services, and rebuilds network hooks |
| `--skip-core` | Installs or updates `tachyon` without downloading the `tachyon-core` binary |
| Integrity verification (`sha256`) | Verifies downloaded archives against the release `SHA256SUMS` file prior to installation |
| `1.x -> 2.0` migration | On OpenWrt, backs up `/etc/config/tachyon` to `/etc/tachyon/backup-pre-2.0/tachyon.uci` and imports settings into `/etc/tachyon/tachyon.yaml` |

### Supported OpenWrt and Entware Architectures

Branch `2.0` builds statically linked binaries for 8 target architectures in `.apk`, `.ipk` (OpenWrt), and `.tar.gz` (Entware) formats:

| Architecture (`--arch`) | Rust Target Triple (`musl`) | Typical Devices |
|:---|:---|:---|
| `x86_64` | `x86_64-unknown-linux-musl` | Mini-PCs, VMs, x86 gateways |
| `i386_pentium4` | `i686-unknown-linux-musl` | Legacy 32-bit x86 routers |
| `aarch64` | `aarch64-unknown-linux-musl` | `aarch64_cortex-a53`, `cortex-a72`, Filogic 820/830, RPi 4/5, NanoPi R4S/R5S, Keenetic/Merlin ARM64 |
| `armv7` | `armv7-unknown-linux-musleabihf` | `arm_cortex-a7`, `cortex-a9`, `cortex-a15`, IPQ40xx, ARMv7 Entware |
| `armv6` | `arm-unknown-linux-musleabi` | `arm_arm1176jzf-s_vfp` devices (EABI soft-float) |
| `riscv64` | `riscv64gc-unknown-linux-musl` | 64-bit RISC-V boards and routers |
| `mipsel` | `mipsel-unknown-linux-musl` | MT7620 / MT7621 / MT7628 (`mipsel_24kc`, little-endian soft-float, Keenetic MIPS) |
| `mips` | `mips-unknown-linux-musl` | Atheros / Qualcomm `mips_24kc` (big-endian soft-float) |

> [!NOTE]
> `mips64` targets are not supported by the native `tachyon 2.0` build matrix.

<details>
<summary><b>Installation mirrors and proxy options</b></summary>

<br>

```bash
# Mirror 1 (jsDelivr CDN: cdn / gcore / fastly):
wget -O /tmp/tachyon-setup.sh https://cdn.jsdelivr.net/gh/Dushnilin/tachyon@main/install.sh && sh /tmp/tachyon-setup.sh
wget -O /tmp/tachyon-setup.sh https://gcore.jsdelivr.net/gh/Dushnilin/tachyon@main/install.sh && sh /tmp/tachyon-setup.sh
wget -O /tmp/tachyon-setup.sh https://fastly.jsdelivr.net/gh/Dushnilin/tachyon@main/install.sh && sh /tmp/tachyon-setup.sh

# Mirror 2 (gh-proxy.com / gh-proxy.org):
wget -O /tmp/tachyon-setup.sh https://gh-proxy.com/https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh && sh /tmp/tachyon-setup.sh
wget -O /tmp/tachyon-setup.sh https://gh-proxy.org/https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh && sh /tmp/tachyon-setup.sh

# Mirror 3 (ghfast.top):
wget -O /tmp/tachyon-setup.sh https://ghfast.top/https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh && sh /tmp/tachyon-setup.sh

# Install via an external proxy or custom mirror:
sh /tmp/tachyon-setup.sh --proxy socks5h://192.168.1.10:10808
sh /tmp/tachyon-setup.sh --proxy http://192.168.1.10:8080 --mirror https://gh-proxy.org/
```

</details>

---

<p align="center">
  <img src="./assets/readme/section-architecture.svg" width="100%" alt="02 — Architecture & Traffic Processing Pipeline">
</p>

<p align="center">
  <img src="./assets/readme/architecture.svg" width="100%" alt="Tachyon Traffic Classification and Routing Pipeline">
</p>

Tachyon 2.0 compiles a single **nftables** ruleset (`table inet TachyonTable`) on OpenWrt or **`iptables` + `ipset`** rules on Entware alongside Policy Routing (`ip rule` / `ip route` table `100` for TProxy `:1602`, marks `0x20000000` for LAN and `0x10000000` for router output). No `NFQUEUE` chains or secondary local desync proxies are required — `tachyon-core` handles all traffic contours directly:

| Processing Contour | Kernel & Core Mechanism | Purpose |
|:---|:---|:---|
| **1. Direct WAN** | Direct routing bypassing TProxy (`0x40000000`, `0 ms overhead`; with `selective_tproxy` enabled, direct WAN traffic skips TProxy and preserves kernel Flow Offloading) | Domestic banking, government portals, local CDNs, and trusted subnets |
| **2. Built-in Outbound Desync** | Native stack handling inside `tachyon-core` (TCP/TLS/HTTP & UDP) | Adaptive packet segmentation and desynchronization (`fake_disorder`, `fake_split`, `tlsrec`, `oob`, `multi_split`, `gt1`–`gt4`, `anycast_ip_overrides`, `Discord Desync` preset) without external daemons |
| **3. L4/L7 Proxy Protocols** | Native clients and load-balancing groups inside `tachyon-core` | Selective routing by sections, `.trs`/`.srs` rule-sets, subnets, and MACs over VLESS (Reality/XHTTP/Vision), VMess, Trojan, Shadowsocks 2022, Hysteria2, TUIC, AnyTLS, NaiveProxy, Mieru, Snell, ShadowTLS, MASQUE, TrustTunnel, TewFai, OpenConnect, Tor |
| **4. L3 / UDP Tunnels** | Built-in `wireguard`, `awg`, `amnezia_config`, `warp`, `fptn`, `openvpn` clients | AmneziaWG (`2.0–3.1`, `.conf`, `vpn://`, CPS `i1`–`i5`/`j1`–`j3`), WireGuard, Cloudflare WARP (`warp_proxy_section`), and FPTN (`fwmark 0x00300000`) |
| **5. Mesh & Special Transports** | `tailscale`, `csqtt` / `wdtt`, `socks5`, `http` | Tailscale (`100.64.0.0/10` + MagicDNS `100.100.100.100`, bypass mask `0x00340000`) and CSQTT / WDTT v3 |
| **6. Smart DNS** | `dnsmasq` -> `127.0.0.42#53` (or `:1053` redirect on Entware) + FakeIP (`198.18.0.0/15`, `2001:2::/48`) | Encrypted resolution over DoH, DoT, DoQ, and `tdns://` with cert pinning, NCSI exclusions, direct Bootstrap DNS, and hijack protection |

---

<p align="center">
  <img src="./assets/readme/section-subsystems.svg" width="100%" alt="03 — Subsystems & Functional Modules">
</p>

### 1. Unified Pure Rust Stack (`tachyon` + `tachyon-core`)

* **Zero C/FFI dependencies**: statically linked against `musl` (`zero-c-crypto` — no `openssl`, `ring`, `aws-lc`, or `cc`), avoiding shared library conflicts across firmware upgrades.
* **Low RAM footprint**: `tachyon-core` idles around **4.2 MiB RAM** and uses `mmap` zero-copy lookup for `.trs` rule-sets.
* **Safe config transitions**: uses an 8-phase transaction engine, up to 20 diff revisions in `tmpfs`, `fallback.json`, and Last-Known-Good (`LKG`) rollback.

---

### 2. Protocols, Subscriptions & Section Balancers

* **Supported outbound protocols**: VLESS (Reality, XHTTP, Vision), VMess, Trojan, Shadowsocks (including `2022-blake3-*`), Hysteria2, TUIC, AnyTLS, ShadowTLS, NaiveProxy, Mieru (`TCP`/`UDP`), Snell, MASQUE, TrustTunnel, TewFai, OpenConnect, Tor, OpenVPN, WireGuard, AmneziaWG (`2.0–3.1` `.conf`, `vpn://` via `amnezia_config`, and obfuscation params), Cloudflare WARP, FPTN, CSQTT / WDTT v3, Tailscale, `outbound_json`, SOCKS5, and HTTP.
* **`tachyon-core` subscription ingestion**: fetches HTTP/HTTPS subscriptions (with DoH and proxy-section fallback), parses `happ://`, `v2raytun://`, `incy://`, performs cross-subscription tag deduplication, supports HWID/uTLS/fragmentation overrides, and extracts quota/expiration metadata.
* **12 balancer modes**: `least_test` (`urltest`), `stability`, `sticky`, `least_load`, `weighted`, `passive`, `hedged`, `throughput`, `quota`, `round_robin`, `failover`, and multi-tier `priority` (plus manual `selector` pinning on sections/dashboard).
* **Routing Profiles** *(full release `2.0.3+` / beta `v2.0.3-beta.8+`, core `>= 0.7.5`, `0.7.6` recommended)*: automatic or one-click switching of per-section nodes, rules, and routing strategy (`split` <-> `full_tunnel` whitelist mode) on **WAN Failover** or OpenWrt **`mwan3`** events (`/etc/mwan3.user` hook, instant `0 ms` `clash_mode` switching without duplicating sections; available in **Full** and **Light**).
* **Built-in key generators (`crypto_gen`)**: `tachyon generate_warp`, `tachyon generate_reality_keypair`, `tachyon generate_wg_keypair`, `tachyon generate_tls_keypair`, and `POST /api/crypto/keygen`.

---

### 3. Smart DNS & Hosts Engine

* **FakeIP pool (`198.18.0.0/15` and `2001:2::/48`)**: instant connection setup without waiting for remote DNS RTT, with 13 built-in NCSI/captive exclusions.
* **Core-managed DNS routing**: DoH, DoT, DoQ, and `tdns://` (with `pin`/`cert_sha256` certificate pinning), local zone routing and Tailscale MagicDNS (`100.100.100.100`), AdGuard Home coexistence, and Entware DNS modes (`redirect`/`override`).
* **`.trs` rule-sets & `adguard_hosts` compiler**: integrates `tachyon-lists` (143 curated categories), `action = 'hosts'` sections with 4-tier AdGuard/Hosts compilation into `.trs` (`TSRS v2`), and DNS Block Statistics.
* **DNS benchmarking & speed tests**: built-in `tachyon dns_benchmark` and `dns_speed_test` (1–32 domains, up to 24 servers).

---

### 4. Built-in Outbound Desync & Packet Fuzzer

* **Core-native processing (`"type": "desync"`)**: first-packet segmentation and desynchronization run inside `tachyon-core` outbound sockets with zero `NFQUEUE` rules or helper daemons.
* **Desync capabilities**: `fake_disorder`, `fake_split`, `tlsrec`, `disorder`, `split`, `multi_split`, `oob`, `hostfakesplit`, UDP gaming presets `gt1`–`gt4`, and `Discord Desync (TCP + UDP)`; configurable `split_pos` (`sni`, `midsld`, `1,sni`, `sni,endhost-1`), `anycast_ip_overrides`, `fooling` (`badseq`, `badsum`, `md5`, `timestamp`), `fake_ttl`, `fake_sni` / `sni_pool`, `wssize`, `seqovl`, `syndata`, `ipfrag`, and UDP options (`udp_fake`, `udp_repeats`, `udp_fake_ttl`, `udplen`).
* **Strategy fuzzer (`fuzzer`)**: 7 tabs (`Benchmark & Test`, `Path Inspector`, `Pattern Builder`, `My Strategies`, `AI Doctor RAG`, `History`, `L3 Scoreboard`), 4 search modes, 12 built-in probe suites, and combinatorial `ds_matrix_*` driven via `tachyon fuzzer_start`.

---

### 5. AI Doctor, REST Agent API & MCP Server

<p align="center">
  <img src="./assets/readme/ai_doctor_showcase.svg" width="100%" alt="AI Doctor diagnostics, REST Agent API, and MCP Server">
</p>

* **Local & LLM Diagnostics (`src/diagnostics.rs`, `src/ai_doctor.rs`)**:
  * **17 local health checks** (`tachyon doctor` / `tachyon global_check` / `tachyon explain` / `tachyon route_explain`) with causal symptom suppression covering `tachyon-core`, `nftables`/`iptables`, Bootstrap DNS, available RAM, clock sanity, subscription caches, Entware/Keenetic PPE hints, and `Flow Offloading`.
  * Agentic AI Doctor v4 (3 protocols: `OpenAiCompat`, `Anthropic`, `Gemini`; 8 read-only tools) and local RAG (`tachyon ai_doctor` and `tachyon ai_doctor_last`).
* **Emergency Recovery & Tracing**: `tachyon quick_fix restore_native_internet` drops interception rules for direct WAN restoration; `tachyon rollback` restores the LKG snapshot; `Blackbox` dumps live in `tmpfs`.
* **HTTP REST Agent API (`/api/agent/v1/*`)**: built-in HTTP API with Bearer token / session / local IPC token auth, `/api/agent/v1/openapi.json` manifest, and `/cgi-bin/tachyon-agent/*` aliases.
* **Model Context Protocol (`MCP`)**: 12 tools and 6 resources (`tachyon://status`, `config-plan`, `doctor`, `health`, `anomalies`, `fixes-catalog`) over HTTP (`POST /api/agent/v1/mcp` and `POST /mcp`) and `stdio` (`tachyon mcp`).

<details>
<summary><b>Quick-fix identifiers in <code>src/diagnostics.rs</code> (<code>tachyon quick_fix &lt;id&gt;</code>)</b></summary>

<br>

| Category | Quick-Fix IDs |
|:---|:---|
| **Service & Memory** | `doctor_fix`, `restart_core` (alias `start_core`), `start_tachyon_core`, `hot_reload_core`, `start_watchdog`, `optimize_memory`, `trim_core_memory`, `upgrade_core`, `rollback_core_binary`, `capture_blackbox` |
| **Network & DNS** | `heal_network_stack` (`rebuild_rules`, `reset_firewall`), `reconcile_nftables`, `reconcile_firewall`, `sync_flow_offload_guard`, `fix_bootstrap_dns`, `switch_to_doh`, `clear_dns_cache` (`restart_core_dns`), `flush_core_dns`, `restart_tachyon_core_dns`, `fix_dnsmasq`, `fix_resolv_symlink`, `fix_wan_interface` (`fix_gateway`, `restart_network`), `optimize_mtu`, `flush_conntrack`, `disable_flow_offloading`, `restore_native_internet` (`enable_safe_bypass`, `flush_nftables`) |
| **Config, Pools & System** | `fix_system_time`, `update_subscriptions` (`restart_providers`), `reset_outbound_pool` (`:<tag>`), `restore_primary_failover`, `enable_autostart`, `enable_default_desync`, `rollback_known_good` (`fix_uci_config`, `restore_lkg`) |

</details>

---

### 6. Interactive Telegram Management Bot

<p align="center">
  <img src="./assets/readme/telegram_bot_showcase.svg" width="100%" alt="Telegram bot for remote router management">
</p>

* **Telemetry & core control**: `/status` (`/sysinfo`, `/core`), `/start_core`, `/stop_core`, `/restart` (`/reload`), `/trim_ram`, `/close_conns`, `/watchdog`.
* **Routing, servers & fleet**: `/sections` (`/sec`, `/rules`), `/fptn`, `/sources` (`/subs`, `/outbounds`), `/ping`, `/servers` (`/srv`), `/routers` (fleet up to 64 peers).
* **LAN & devices**: `/devices`, `/wol`, `/parental`, `/guest`, `/schedules`.
* **Diagnostics, tracing & snapshots**: `/doctor`, `/fix`, `/ai_doctor`, `/logs`, `/support`, `/trace`, `/dns`, `/leak`, `/failover`, `/fuzzer`, `/updates`, `/update_lists`, `/snapshots`, `/backup`, `/lkg`, `/rollback`.
* **Bot preferences & toggles**: `/start`, `/menu`, `/help`, `/cancel`, `/toggles` (`/features`), `/bot_settings`, `/lang`, `/name`, `/quiet`, `/notify`.

---

### 7. Watchdog, LKG Rollback & NAND Flash Protection

<p align="center">
  <img src="./assets/readme/watchdog_showcase.svg" width="100%" alt="Watchdog, process verification, and NAND flash protection">
</p>

* **Autonomous Watchdog & Reconciler (`src/core_mgr.rs`)**: continuously verifies `tachyon-core` process health and `nftables`/`iptables` rule integrity, repairing drift automatically.
* **Last-Known-Good (`LKG`) observer**: monitors router health over a `180s` observation window after configuration changes and rolls back automatically if connectivity fails.
* **NAND wear prevention (`write_file_if_changed`)**: compares content before writing to flash so identical configs and lists are never rewritten; `component_backup_enabled` defaults to `false`, and transient caches, `blackbox/`, and diff history stay in `tmpfs` (`/tmp`, `/var/run`).
* **Snapshots & 1.x import**: named configuration snapshots (`snapshot_save`, `snapshot_restore`, `snapshot_list`) and `import-legacy` from `/etc/config/tachyon` on OpenWrt.

---

### 8. Parental Control, Time Quotas & Smart QoS

* **Device profiles & schedules**: L2 MAC access policies, 6 UI category presets, SafeSearch enforcement, prevent third-party DoH, and overnight weekly schedules.
* **Daily quotas & pause**: per-device daily minute quotas (`daily_quota_minutes`, `used_minutes_today`) and instant pause toggles (`/api/profiles/quota` and `/parental`).
* **Traffic prioritization (Smart QoS / DSCP)**: DSCP marking per section/condition plus queueing discipline tuning (`fq_codel` via `smart_queue`, CAKE when `sqm_upload_kbps > 0`, and `TCP BBR` enabled by default).

---

### 9. Web Interface & LuCI Integration (TypeScript)

<p align="center">
  <img src="./assets/readme/luci_web_showcase.svg" width="100%" alt="TypeScript Web UI and LuCI launcher">
</p>

* **Embedded UI on `:1680/` & LuCI entry**: served directly by `tachyon` on port `1680` (base path `/`) and linked from the OpenWrt LuCI menu (`Services -> Tachyon`).
* **Interactive UI features**: **18 built-in themes** + custom theme editor, **Command Palette (`Ctrl+K`)**, **Privacy Mode (`Alt+P`)**, diff history with one-click rollback, 8 customizable Dashboard widgets, Quick Connection Wizard (Outbound & Inbound), section/rule editor, `desync` strategy fuzzer, component updater (`auto`/`stable`/`beta` channels), and parental quota controls.

---

<p align="center">
  <img src="./assets/readme/section-cli.svg" width="100%" alt="04 — CLI Reference, REST API & Maintenance">
</p>

<p align="center">
  <img src="./assets/readme/cli_showcase.svg" width="100%" alt="CLI, HTTP REST Agent API, and Model Context Protocol interfaces">
</p>

```bash
# Service & version management
tachyon --version                               # Binary & build version
tachyon status                                  # Daemon, core, and section status
tachyon start | stop | reload | restart         # Lifecycle and rule reloads
tachyon import-legacy                           # Import 1.x /etc/config/tachyon into JSON

# Diagnostics, tracing & rollback
tachyon doctor [--fix]                          # Full local health check (17 checks)
tachyon diag [--raw]                            # Compact diagnostics output
tachyon global_check                            # Summary report (supports masked flag)
tachyon ai_doctor                               # LLM-assisted diagnostics
tachyon ai_doctor_last                          # Show last saved diagnostic report
tachyon quick_fix restore_native_internet       # Emergency flush to pure direct WAN
tachyon quick_fix clear_dns_cache               # Run a specific quick-fix handler
tachyon rollback                                # Roll back to Last-Known-Good (LKG) config
tachyon explain                                 # Human-readable routing pipeline summary
tachyon route_explain <host_or_ip>              # Explain routing decision for host/IP
tachyon config_plan                             # Preview generated config plan
tachyon compile_config | compile_nft | compile_iptables
tachyon reconcile-net                           # Reconcile firewall and routing rules
tachyon support_bundle                          # Collect redacted diagnostics bundle

# Desync fuzzer & DNS benchmarking
tachyon fuzzer_strategies                       # List built-in (24+) and matrix strategies
tachyon fuzzer_start <suite>                    # Start desync strategy probe
tachyon fuzzer_status | fuzzer_stop             # Probe progress / stop fuzzer
tachyon fuzzer_apply <strategy_id>              # Apply winning strategy
tachyon fuzzer_history                          # View fuzzer run history
tachyon dns_benchmark | dns-selftest            # Benchmark DNS upstreams and run DNS self-test

# Snapshots, rule-sets, key generators & Telegram bot
tachyon snapshot_list                           # List configuration snapshots
tachyon snapshot_save my_working_setup          # Save named snapshot
tachyon snapshot_restore <file_or_name>         # Restore from snapshot
tachyon list_update                             # Update .trs / .srs rule-sets
tachyon subscription_update                     # Refresh provider subscriptions
tachyon hosts_list_update                       # Refresh remote Hosts blocklists
tachyon generate_warp                           # Generate Cloudflare WARP / WireGuard profile
tachyon generate_reality_keypair                # Generate X25519 keypair for VLESS Reality
tachyon generate_wg_keypair | generate_tls_keypair
tachyon telegram_status | telegram_diagnose | telegram_start | telegram_stop

# AI Agent interfaces (MCP & HTTP REST Agent API :1680)
tachyon mcp                                     # Model Context Protocol server (JSON-RPC 2.0 stdio)
curl http://192.168.1.1:1680/api/agent/v1/health
curl http://192.168.1.1:1680/api/agent/v1/openapi.json
```

### Clean Uninstallation (`uninstall.sh`)

The uninstaller stops active services, cleans up `nftables` (`inet TachyonTable`) or `iptables`/`ipset`, removes Policy Routing table `100` rules (`0x20000000` / legacy `0x04000000` / `0x10000000`), clears `tc qdisc`, removes Entware/Keenetic/Merlin hooks, restores default `dnsmasq` settings on OpenWrt, and saves a configuration backup (under `/etc/tachyon-backup-<timestamp>` on OpenWrt or `${ENTWARE_ROOT}/etc/tachyon/tachyon.yaml.backup-<timestamp>` on Entware):

```bash
wget -O /tmp/tachyon-uninstall.sh https://raw.githubusercontent.com/Dushnilin/tachyon/main/uninstall.sh && sh /tmp/tachyon-uninstall.sh
```

| Flag | Action |
|:---|:---|
| `-y`, `--yes` | Non-interactive execution without confirmation prompts |
| `--platform <auto\|openwrt\|entware>` | Explicit platform selection (`--root <DIR>` for Entware, default `/opt`) |
| `-p`, `--purge` | Remove all package files including configurations, caches, and backups |
| `--keep-binaries` | Preserve the installed `tachyon-core` binary on the system |

<details>
<summary><b>Uninstallation commands via mirrors</b></summary>

<br>

```bash
# Mirror 1 (jsdelivr.net CDN):
wget -O /tmp/tachyon-uninstall.sh https://cdn.jsdelivr.net/gh/Dushnilin/tachyon@main/uninstall.sh && sh /tmp/tachyon-uninstall.sh

# Mirror 2 (gh-proxy.com):
wget -O /tmp/tachyon-uninstall.sh https://gh-proxy.com/https://raw.githubusercontent.com/Dushnilin/tachyon/main/uninstall.sh && sh /tmp/tachyon-uninstall.sh
```

</details>

---

## Upstream Projects and Credits

* **[tachyon-core](https://github.com/Dushnilin/tachyon-core)** — pure-Rust proxy engine (~4.2 MiB idle RAM, Zero-C-Crypto, built-in Outbound Desync).
* **[tachyon-lists](https://github.com/Dushnilin/tachyon-lists)** — automated multi-source compiler and deduplicator for 143 domain and subnet categories (`.trs`, `.srs`, `.json`, `.lst`).
* **[FPTN (@fptn-project)](https://github.com/fptn-project/fptn)** — L3 packet tunnel protocol over WebSocket/TLS.

---

## Support Development

If Tachyon is useful in your network setup, you can support ongoing development:

* **Boosty:** [boosty.to/tachyon](https://boosty.to/tachyon)
* **SBP (Ozon Bank):** [finance.ozon.ru/apps/sbp/ozonbankpay/019af2ed-d158-77a9-a698-2805a5e61be5](https://finance.ozon.ru/apps/sbp/ozonbankpay/019af2ed-d158-77a9-a698-2805a5e61be5)
* **Bank Cards / SBP (CloudTips):** [pay.cloudtips.ru/p/449c5ef9](https://pay.cloudtips.ru/p/449c5ef9)
* **Bitcoin (BTC):** `bc1q9ehdv7y9g948jejyflkq7xmau3tytgunxgh35h`
* **Ethereum (ETH / ERC-20):** `0x6CB7a4547eD62EF64990D5C6B5D9fdA58EB223E6`
* **TON:** `UQDPhLRjMz5KltDLACAT3YXXHDVEtIDOHky2i33ZIOtsMEoR`
* **Solana (SOL):** `3csTGaNeU9KjhCKHEKAU3XLS5UfVjEeBVhXihpsETZwh`

---

## Legal Notice & Disclaimer

**Disclaimer:**

1. **Purpose of the Software.** `Tachyon` is a general-purpose technical networking utility designed for network traffic routing, load balancing, network diagnostics, information security, and establishing secure corporate or personal communication channels (VPN) on OpenWrt and Entware routers.
2. **Compliance with Applicable Laws.** The Software was not created, is not intended, and is not distributed for the purpose of violating the laws of the Russian Federation (including Federal Law No. 149-FZ) or any other jurisdiction, nor for obtaining unauthorized access to restricted information resources.
3. **Use at Your Own Risk.** The author and copyright holder do not provide any proxy/VPN servers, network nodes, subscriptions, access keys, or routing lists. The Software is provided `"AS IS"` without warranty of any kind. Any installation, configuration, and operation of the Software is performed by the user strictly on their own initiative, at their own risk, and under their sole responsibility. The copyright holder assumes no liability for user actions, configurations, or any consequences arising from the use of the Software.

<p align="center">
  <img src="./assets/readme/footer_tachyon.svg" width="100%" alt="Tachyon">
</p>
