# Tachyon Editions: Full vs Light

Starting with branch `2.0`, both the `tachyon` orchestrator and the `tachyon-core` routing engine are built in two interchangeable editions: **Full** and **Light**. Both read and write the exact same configuration store (`/etc/tachyon/tachyon.yaml`, `schema: tachyon/v1`; `/opt/etc/tachyon/tachyon.yaml` on Entware, with automatic migration from legacy `tachyon.json`), manage `nftables` / `iptables` identically, and support lossless switching in either direction.

![Tachyon Full vs Tachyon Light Architecture](../assets/images/editions-architecture-en.svg)

## What Tachyon Light Is Built For

**Tachyon Light** is not a stripped-down proxy stub—it is a complete router client edition compiled without server hosting and secondary heavy subsystems (`--no-default-features --features light` in [Cargo.toml](https://github.com/Dushnilin/tachyon/blob/main/Cargo.toml)).

The entire **routing and forwarding core** in Light has 100% parity with Full:

- Routing sections (`Direct`, `Proxy`, `Desync`, `Block`, `Hosts`, chains, and boolean `expression` conditions).
- All outbound protocols (`VLESS`, `VMess`, `Trojan`, `Shadowsocks 2022`, `Hysteria2`, `TUIC`, `AnyTLS`, `MASQUE`, `AmneziaWG 2.0–3.1`, `WireGuard`, `WARP`, `FPTN`, `TewFai`, `CSQTT/WDTT`, `Tailscale`, `Tor`).
- Subscriptions fetched via `tachyon-core`, node deduplication, `crypto_gen` key generators, and all **12 balancer algorithms**.
- Tachyon DNS (`DoH`, `DoT`, `DoQ`, `tdns://` with cert pinning), FakeIP (`198.18.0.0/15`, `2001:2::/48`), NCSI exclusions, and DNS speed testing.
- Native **Outbound Desync** inside `tachyon-core` (TCP/TLS/UDP, presets, and `auto_tune`).
- Watchdog, 180-second **Last-Known-Good (LKG)** rollback protection, named config snapshots, and **Eco Mode** (`nice 15` + Short-Circuit).

## Choosing an Edition

| Router Hardware | Typical Devices | Recommended Edition | Reason |
|---|---|---|---|
| **64–128 MiB RAM**, 16–32 MiB Flash | `MT7621` (`mipsel`), `IPQ40xx`, older `armv7`, `armv6` | **Light** (`--light`) | Saves `/overlay` flash space, trims static LuCI views, and avoids background Telegram/AdGuard/Fuzzer workers |
| **256 MiB RAM**, mid-size Flash | `Filogic 820`, entry `aarch64`, Keenetic ARM | **Full** or **Light** | Choose Light if you only route client traffic and want more RAM headroom for `.trs` lists; choose Full if you need bot/servers/profiles |
| **512+ MiB RAM**, spacious Flash / USB / NVMe | `Filogic 830` (`MT7986`), `x86_64`, NanoPi R4S/R5S, Keenetic Ultra/Peak | **Full** (default) | Plenty of headroom for inbound VPN servers, AI Doctor, Blackbox snapshots, Fuzzer, and router fleet management |

!!! tip "Tip for 64–128 MiB RAM routers"
    On constrained routers, combine **Tachyon Light** with **Eco Mode**, memory-mapped `.trs` rule sets (instead of heavy JSON), and prefer `ChaCha20-Poly1305` ciphers if the CPU lacks hardware AES instructions.

## Complete Module Matrix (Full vs Light)

Filter the matrix below by shared baseline capabilities or modules exclusive to **Full**:

<div class="ty-seg" data-ty-filter-target="ty-editions-matrix">
  <button type="button" data-filter="all" aria-pressed="true">All features</button>
  <button type="button" data-filter="both" aria-pressed="false">Baseline (Light + Full)</button>
  <button type="button" data-filter="full" aria-pressed="false">Full only (14 flags)</button>
</div>

<table id="ty-editions-matrix">
  <thead>
    <tr>
      <th>Subsystem / Cargo feature</th>
      <th>Full</th>
      <th>Light</th>
      <th>Behavior in Light</th>
    </tr>
  </thead>
  <tbody>
    <tr data-edition="both">
      <td><strong>Sections, conditions, <code>.trs</code> rule sets</strong></td>
      <td><span class="ty-badge" data-kind="both">Yes</span></td>
      <td><span class="ty-badge" data-kind="both">Yes</span></td>
      <td>Full parity: section ordering, Selective TProxy, <code>fail_policy</code>, boolean <code>expression</code></td>
    </tr>
    <tr data-edition="both">
      <td><strong>Outbound protocols &amp; subscriptions</strong></td>
      <td><span class="ty-badge" data-kind="both">Yes</span></td>
      <td><span class="ty-badge" data-kind="both">Yes</span></td>
      <td>All outbound transports, <code>vpn://</code>, <code>amnezia_config</code>, and 12 balancer modes</td>
    </tr>
    <tr data-edition="both">
      <td><strong>Tachyon DNS, FakeIP, DNS Speed Test</strong></td>
      <td><span class="ty-badge" data-kind="both">Yes</span></td>
      <td><span class="ty-badge" data-kind="both">Yes</span></td>
      <td>Full DoH/DoT/DoQ/<code>tdns://</code> stack, FakeIP, and NCSI exclusions</td>
    </tr>
    <tr data-edition="both">
      <td><strong>Native Outbound Desync</strong></td>
      <td><span class="ty-badge" data-kind="both">Yes</span></td>
      <td><span class="ty-badge" data-kind="both">Yes</span></td>
      <td>Packet splitting and adaptive <code>auto_tune</code> inside <code>tachyon-core</code></td>
    </tr>
    <tr data-edition="both">
      <td><strong>Watchdog, LKG, basic Doctor, QoS</strong></td>
      <td><span class="ty-badge" data-kind="both">Yes</span></td>
      <td><span class="ty-badge" data-kind="both">Yes</span></td>
      <td><code>tachyon doctor</code>, <code>explain</code>, <code>route_explain</code>, SQM/BBR, LKG rollback, and snapshots</td>
    </tr>
    <tr data-edition="both">
      <td><strong>LAN device registry &amp; Wake-on-LAN</strong></td>
      <td><span class="ty-badge" data-kind="both">Yes</span></td>
      <td><span class="ty-badge" data-kind="both">Yes</span></td>
      <td>LAN neighbor discovery and WoL magic packet delivery</td>
    </tr>
    <tr data-edition="full">
      <td><code>server-inbounds</code> — Inbound Servers</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td>Server tabs and endpoints disabled; existing server configs stay intact in <code>tachyon.yaml</code></td>
    </tr>
    <tr data-edition="full">
      <td><code>tg-bot</code> — Telegram Bot &amp; Fleet (64)</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td>Long-polling and notification worker omitted; bot token and <code>managed_routers</code> preserved</td>
    </tr>
    <tr data-edition="full">
      <td><code>ai-doctor</code> — AI Doctor v4 &amp; Blackbox</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td>LLM troubleshooting, local RAG, and Blackbox ring dumps excluded from binary</td>
    </tr>
    <tr data-edition="full">
      <td><code>mcp</code> — Model Context Protocol</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td><code>tachyon mcp</code> and HTTP <code>/api/agent/v1/mcp</code> return <code>requires tachyon full edition</code></td>
    </tr>
    <tr data-edition="full">
      <td><code>parental</code> — Profiles, Schedules, Guest</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td><code>parental.ts</code> view excluded from <code>luci-app-tachyon-light</code>; saved profiles remain intact</td>
    </tr>
    <tr data-edition="full">
      <td><code>adguard-hosts</code> — Hosts/AdGuard Compiler</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td>External hosts list fetching and <code>TSRS v2</code> compilation disabled</td>
    </tr>
    <tr data-edition="full">
      <td><code>fuzzer</code> — Desync Strategy Fuzzer</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td>Interactive 5-tab fuzzer excluded (manual and adaptive <code>desync</code> outbounds continue to work)</td>
    </tr>
    <tr data-edition="full">
      <td><code>smart-detect</code> — Domain Auto-Detection</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td>Domain probing and auto-classification endpoints disabled</td>
    </tr>
    <tr data-edition="full">
      <td><code>switch-history</code> — Balancer Switch Log</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td><code>Switch History</code> ring buffer omitted</td>
    </tr>
    <tr data-edition="full">
      <td><code>config-history</code> — Config Diff History</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td>20-revision <code>tmpfs</code> diff log omitted (named snapshots and LKG rollback remain active)</td>
    </tr>
    <tr data-edition="full">
      <td><code>monitoring-full</code> — Extended Telemetry</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td>Extended traffic and anomaly views disabled to reduce RAM usage</td>
    </tr>
    <tr data-edition="full">
      <td><code>warp-auto</code> — Automated Cloudflare WARP</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td>Endpoint scanning and slot automation disabled; manual <code>warp</code> and <code>awg</code> remain available</td>
    </tr>
    <tr data-edition="full">
      <td><code>stream</code> — <code>tachyon-stream</code> Media Streamer</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td>Built-in BitTorrent/DLNA streamer excluded to save RAM and Flash</td>
    </tr>
    <tr data-edition="full">
      <td><code>tv-skip</code> — Tachyon TV Helper</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">No</span></td>
      <td>Smart TV SponsorBlock skip helper excluded from Light builds</td>
    </tr>
  </tbody>
</table>

> [!NOTE]
> **Selective eBPF (`proxy_mode = "ebpf"`)**, native **Amnezia Premium**, and **Telegram / DPoP device enrollment (`device_enroll`)** build on the base client stack and are available wherever kernel and platform requirements are met.

## Recommended Profiles by Router RAM

Use this matrix when selecting an edition and memory limits for your hardware (especially on 128–256 MiB routers):

| RAM Tier | Edition (`tachyon` + `core`) | `memory_limit_mb` | `tmpfs` (`/tmp`) Budget | Rule Lists | `warp_auto_resource_tier` | `tachyon-stream` | Sections & Nodes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **128 MiB** (MT7621 / entry ARM) | **Light** (`tachyon-light` + `tachyon-core-light`) | `55` | `8–12 MiB` (minimal cache footprint) | `.trs` only, 1–3 essential lists | `lightweight` (reduced probing) | Disabled | `1–2` sections, up to `30` nodes, avoid large balancers |
| **256 MiB** (AX3000 / MT7981 / IPQ50xx) | **Light** (recommended) or **Full** with unused modules off | `128` | `32–48 MiB` | `.trs` default | `standard` | Optional (check free `/tmp`) | `2–6` sections, up to `150` nodes, `URLTest` supported |
| **512 MiB+** (Flint 2 / NanoPi / x86_64) | **Full** | `256`–`512` (or `0` uncapped) | `64+ MiB` | `.trs` + AdGuard/Hosts lists (`TSRS v2`) | `full` | Enabled | `6+` sections, full balancers and server inbounds |

> [!NOTE]
> For **128 MiB** and **256 MiB** devices, keep the default `.trs` binary rule-set format enabled: it significantly lowers RAM overhead compared to plain-text domain lists, and keep `cache_path` within your available `tmpfs` headroom.

## `tachyon-core` Pairing and Light Frontend

1. **`tachyon-core` builds**:
   - `full` compiles with `clash-api`, `router-inbounds`, `server-inbounds`, and `core-tls/server`.
   - `light` compiles with `clash-api` and `router-inbounds`, omitting inbound server listeners (`server-inbounds`) and server TLS code (`core-tls/server`).
   - If inbound servers are enabled in `tachyon.yaml` while `tachyon-core` is running the `light` binary, Doctor reports `core_edition_mismatch` and recommends aligning the core edition.
2. **Web UI (`luci-app-tachyon-light`)**:
   - `fe-app-tachyon/build-views.js` omits `server.ts` and `parental.ts` and strips `@tachyon-full-only` blocks when `TACHYON_EDITION=light`, preventing 404 requests in LuCI.
   - Calling any Full-only API method in Light returns a structured JSON error: `"Feature requires tachyon full edition"` along with `"edition": "light"`.

## Fresh Light Installation

Pass `--light` (or `--edition light`) to `install.sh`:

=== "OpenWrt"

    ```sh
    sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --light
    ```

=== "Entware (Keenetic / Merlin / Padavan)"

    ```sh
    sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --platform entware --root /opt --light
    ```

If a `tachyon-core` Light archive is unavailable for a specific release tag, `install.sh` safely falls back to the matching `full` core binary and logs a warning to `/tmp/tachyon-install.log`.

## Switching Editions on a Live Router

Switching between **Full** and **Light** is reversible and non-destructive. Inbound servers, Telegram settings, family profiles, schedules, and guest mode configs stay intact in `tachyon.yaml` and become active again when you switch back to Full.

### Via CLI (`tachyon edition`)

Inspect the active daemon edition, core edition, and capability flags:

```sh
tachyon edition status
```

Example output:

```json
{
  "tachyon_edition": "full",
  "core_edition": "full",
  "preferred_edition": "full",
  "preferred_core_edition": "full",
  "capabilities": {
    "edition": "full",
    "server_inbounds": true,
    "tg_bot": true,
    "ai_doctor": true,
    "mcp": true,
    "parental": true,
    "adguard_hosts": true,
    "fuzzer": true,
    "smart_detect": true,
    "switch_history": true,
    "config_history": true,
    "monitoring_full": true
  }
}
```

Switch both `tachyon` and `tachyon-core` together (`--with-core` keeps both binaries aligned):

```sh
# Switch to Light (daemon + core):
tachyon edition switch light --with-core

# Switch back to Full (daemon + core):
tachyon edition switch full --with-core
```

### Via Web UI and REST API

1. Before switching, `edition_preflight` inspects `tachyon.yaml` and returns:
   - `preserved_full_config` — counts of servers, profiles, schedules, hosts lists, and Telegram state that will remain preserved;
   - `warnings` — clear notices if active inbound servers or Full-only features will pause in Light or require switching `tachyon-core` back to Full.
2. In **Settings → Updates & Components**, you can review the preflight summary and switch editions with a single click.

## Custom Builds from Source

Every optional subsystem in [Cargo.toml](https://github.com/Dushnilin/tachyon/blob/main/Cargo.toml) is an independent Cargo feature flag. You can compile a tailored Light binary with selected modules enabled (for instance, `light` + `tg-bot` + `fuzzer`):

```sh
# Standard Full + Light package & frontend build:
bash build.sh 2.0.0

# Build Light only:
TACHYON_EDITIONS=light bash build.sh 2.0.0

# Custom Cargo feature mix:
cargo build --release --no-default-features --features "light,tg-bot,fuzzer"
```
