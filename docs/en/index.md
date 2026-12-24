# Tachyon 2.0

<div class="ty-hero" markdown="1">
![Tachyon 2.0 — Routing Orchestrator for OpenWrt and Entware in Full and Light Editions](../assets/images/hero-docs-en.svg)
</div>

<p class="ty-lead">
A unified <strong>Pure Rust</strong> control daemon and Web UI for <strong>OpenWrt</strong> (<code>nftables</code>) and <strong>Entware</strong> (Keenetic, Asuswrt-Merlin, Padavan, <code>iptables</code> + <code>ipset</code>) routers. Available in two editions — <strong>Full</strong> and <strong>Light</strong> — backed by the native <code>tachyon-core</code> routing engine (~4.2 MiB idle RAM).
</p>

## One-Command Installation

=== "Full · OpenWrt"

    ```sh
    sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y
    ```

=== "Light · OpenWrt"

    ```sh
    sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --light
    ```

=== "Entware (Full / Light)"

    ```sh
    # Full edition on Keenetic / Merlin / Padavan:
    sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --platform entware --root /opt

    # Compact Light edition on Entware:
    sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --platform entware --root /opt --light
    ```

<div class="ty-builder" data-ty-builder>
  <div class="ty-builder-controls">
    <div class="ty-builder-group">
      <span class="ty-builder-label">Platform</span>
      <div class="ty-seg">
        <button type="button" data-opt="platform" data-val="openwrt" aria-pressed="true">OpenWrt</button>
        <button type="button" data-opt="platform" data-val="entware" aria-pressed="false">Entware</button>
      </div>
    </div>
    <div class="ty-builder-group">
      <span class="ty-builder-label">Edition</span>
      <div class="ty-seg">
        <button type="button" data-opt="edition" data-val="full" aria-pressed="true">Full</button>
        <button type="button" data-opt="edition" data-val="light" aria-pressed="false">Light</button>
      </div>
    </div>
    <div class="ty-builder-group">
      <span class="ty-builder-label">Channel</span>
      <div class="ty-seg">
        <button type="button" data-opt="channel" data-val="auto" aria-pressed="true">auto</button>
        <button type="button" data-opt="channel" data-val="stable" aria-pressed="false">stable</button>
        <button type="button" data-opt="channel" data-val="beta" aria-pressed="false">beta / rc</button>
      </div>
    </div>
  </div>
  <div class="ty-builder-cmd-wrap">
    <code class="ty-builder-cmd" data-ty-cmd></code>
    <button type="button" class="ty-copy-btn" data-ty-copy data-copied-label="Copied">Copy</button>
  </div>
</div>

<p class="ty-install-meta">
OpenWrt 23.05 / 24.10 / 25.x (<code>ipk</code> and <code>apk</code>) and Entware (<code>.tar.gz</code>); 8 static <code>musl</code> targets: <code>x86_64</code>, <code>i386_pentium4</code>, <code>aarch64</code>, <code>armv7</code>, <code>armv6</code>, <code>riscv64</code>, <code>mipsel</code>, <code>mips</code>. Web UI after install: <code>http://&lt;LAN_IP&gt;:1680/</code> and LuCI menu.
<a href="01-installation/">Full requirements and install.sh flags</a>.
</p>

## Documentation

<div class="ty-grid" markdown="1">
<div class="ty-card" markdown="1">
<h3>Getting Started</h3>

- [Full and Light Editions](00-editions-full-vs-light.md)<span>Module matrix, RAM/Flash sizing, and lossless edition switching</span>
- [Installation & Migration](01-installation.md)<span>OpenWrt, Entware, install.sh flags, 1.x to 2.0 migration, release policy</span>
- [Quick Start](02-quickstart.md)<span>Web UI :1680 and LuCI, Quick Wizard, hotkeys, themes, Eco Mode</span>
- [Practical Scenarios](15-examples-scenarios.md)<span>Step-by-step setups for Light routers, Full gateways, Entware, and Desync</span>
</div>

<div class="ty-card" markdown="1">
<h3>Routing & Networking</h3>

- [Outbound Sources & Protocols](03-outbounds-protocols.md)<span>Subscriptions, Share URIs, AmneziaWG 2.0–3.1, WARP, FPTN, TewFai, Tor, Tailscale</span>
- [Sections, .trs & Balancers](04-routing-sections-balancers.md)<span>Rule order, Selective TProxy, boolean expressions, .trs lists, 12 balancer modes</span>
- [DNS, FakeIP & AdGuard](05-dns-hosts-adguard.md)<span>DoH/DoT/DoQ/tdns:// with pinning, FakeIP + NCSI, DNS benchmark, hosts compiler</span>
- [Packet Desync & Fuzzer](07-desync-fuzzer.md)<span>Native Outbound Desync, auto-tuning, and strategy fuzzer</span>
</div>

<div class="ty-card" markdown="1">
<h3>Interface (By Tab)</h3>

- [Dashboard & Shell](ui-01-dashboard.md)<span>Navigation, hotkeys, setup wizard, and all 8 widgets</span>
- [Routing](ui-02-routing.md)<span>Sections, 26 source types, conditions, and 12 balancer modes</span>
- [Clients & Servers](ui-03-clients-servers.md)<span>Profiles, schedules, guest mode, QoS, and 23 server protocols</span>
- [Analytics](ui-04-analytics.md)<span>Telemetry, 17 Doctor checks, 7-tab fuzzer, and live monitoring</span>
- [Settings: Network & Services](ui-05-settings-network.md)<span>Interface, DNS, eBPF/TUN, CAKE, Stream, TV, and Smart Detect</span>
- [Settings: System & AI](ui-06-settings-system.md)<span>Updates, Safe Update, Watchdog/Self-Heal, Telegram, and Recovery</span>
</div>

<div class="ty-card" markdown="1">
<h3>Services & Operations</h3>

- [Inbound Servers & Tailscale](06-inbound-servers-tailscale.md)<span>Hosting VLESS Reality, AWG, TewFai, WDTT servers, QR/sub tokens, mesh</span>
- [Devices, Profiles & QoS](08-devices-parental-guest-qos.md)<span>LAN registry, family profiles, SafeSearch, guest isolation, SQM CAKE & BBR</span>
- [Monitoring & AI Doctor](09-monitoring-diagnostics-ai.md)<span>Live connections, 17 Doctor checks, Self-Heal, Blackbox, and AI Doctor v4</span>
- [Telegram Bot & Fleet](10-telegram-bot.md)<span>Remote router control, commands, DPoP enrollment, fleet up to 64 routers</span>
- [Updates & System Settings](11-updates-settings.md)<span>beta/rc/stable channels, Safe Update, NAND wear protection, eBPF/TUN/TProxy, IPv6</span>
</div>

<div class="ty-card" markdown="1">
<h3>Reference</h3>

- [Protocols & Formats](16-protocols-reference.md)<span>Complete matrix of protocols, transports, ciphers, and .trs/.srs rule sets</span>
- [CLI & Config Schema](13-cli-and-config.md)<span>tachyon subcommands, OpenWrt/Entware paths, tachyon.yaml schema, tmpfs</span>
- [Agent REST API & MCP](14-api-and-mcp.md)<span>Auth, OpenAPI /api/agent/v1/* endpoints, 12 MCP tools and 6 resources</span>
- [Troubleshooting & FAQ](12-troubleshooting-faq.md)<span>Section quarantine, LKG rollback, Keenetic PPE, eBPF, and Recovery Bundle</span>
</div>
</div>

## Full vs Light Comparison

| Feature | **Tachyon Full** | **Tachyon Light** |
|---|---|---|
| **Target Role** | Primary gateway, VPN server hosting, router fleet, family control, diagnostics | Compact client router focused on selective routing, Tachyon DNS, and packet desync |
| **Recommended RAM** | `256–512+ MiB` | `64–128 MiB` |
| **Free Flash** | `25–40 MiB` | `15–25 MiB` |
| **Client Routing & .trs Lists** | Yes (all sections, conditions, `mmap` `.trs`) | Yes (100% feature parity) |
| **Outbound Protocols & Subscriptions** | Yes (VLESS, AWG, WARP, FPTN, HY2, TUIC, etc.) | Yes (100% feature parity) |
| **12 Balancer Modes** | Yes (`least_test`, `stability`, `priority`, etc.) | Yes (100% feature parity) |
| **Tachyon DNS, FakeIP, DoH/DoT/DoQ** | Yes | Yes (without `adguard_hosts` compiler) |
| **Native Outbound Desync** | Yes (`tachyon-core` + `auto_tune`) | Yes (`tachyon-core` + `auto_tune`) |
| **Eco Mode, Watchdog & LKG** | Yes | Yes |
| **Inbound Servers (`server-inbounds`)** | Yes (`VLESS Reality`, `AWG`, `TewFai`, `WDTT`, etc.) | No (saved server configs are preserved) |
| **AI Doctor, Blackbox & Fuzzer** | Yes | No (basic `tachyon doctor` and `explain` remain) |
| **Telegram Bot, Profiles, Guest, MCP** | Yes | No (stored data in `tachyon.yaml` stays intact) |
| **Live Edition Switching** | `tachyon edition switch light --with-core` | `tachyon edition switch full --with-core` |

See [Full and Light Editions](00-editions-full-vs-light.md) for the complete 14-feature breakdown, `tachyon-core` pairing, and preflight behavior.

## Architectural Guarantees

- **Zero-C-Crypto Static `musl` Builds**: `tachyon` and `tachyon-core` ship without shared library dependencies (`openssl`, `libgcc`, or script interpreters) and survive firmware upgrades cleanly.
- **NAND/NOR Flash Protection**: every persistent write checks byte equality first (`write_file_if_changed`); telemetry, section caches, core logs, and dumps reside strictly in `tmpfs` (`/var/run/tachyon/` and `/tmp/`).
- **Last-Known-Good (LKG) & Section Quarantine**: changes trigger a 180-second confirmation window; invalid sections are isolated individually without dropping WAN connectivity.
- **Native `.trs` Rule Sets by Default**: binary rule sets from `tachyon-lists` are memory-mapped (`mmap`) with near-zero heap overhead; third-party `.srs` links remain supported as fallback.
