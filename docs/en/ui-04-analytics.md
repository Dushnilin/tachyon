# Analytics: Diagnostics and Live Monitoring

[Русский](../ru/ui-04-analytics.md) | [Back to Index](README.md)

The **Analytics** section provides two operational views: **Diagnostics** (subsystem health, core telemetry, automated Doctor, desync fuzzer, network tests, and logs) and **Live Monitoring** (active, closed, and blocked connections, ad-block statistics, and per-device QoS).

---

## Analytics -> Diagnostics (`diagnostic`)

![Diagnostics and AI Doctor](../images/en/14-diagnostics-ai.webp)

### 1. System Info Bar

Top summary strip with a copyable plain-text report:

- **Services**: `Tachyon` (version, status, PID, RAM, uptime), `Watchdog`, `Environment` (Entware), `Tachyon Core`.
- **Hardware**: `OS`, `Device`, `Memory (RAM)` bar, `Load & Uptime` (LA, CPU%, °C).
- **Network**: `DNS & Interception` (DNS mode, `TProxy` / `TUN` / `eBPF` / `SOCKS`, `dnsmasq` cache size), `IPv6 & Leak Guard`, `Sections & Sessions` (active / total / quarantined / deferred, `Conntrack`).

### 2. Live 3-Column Core Telemetry

Polled every 3 seconds (`core_telemetry_snapshot`):

1. **Throughput & Traffic Split**: 60-second SVG sparkline (`↓`/`↑`), total bytes, pool clients, active sessions, *Tunneled vs Direct* split bar, `TCP`, `UDP`, and `QUIC/443` counters.
2. **Core Resources, DNS Caches & Outbounds**: `Core RSS`/`VM`, free RAM, `pressure_level`, `DNS Cache`, `Reverse DNS`, `FakeIP Table`, `Device Pool`, top 5 active outbounds. Buttons: **`Trim RAM caches`** (`core_memory_trim`) and **`Recheck routes`** (`core_route_recheck`).
3. **Leak Guard & Flight Recorder**: `IPv4`, `IPv6`, `WebRTC STUN`, `DNS` status chips; failover group state with **`Restore primaries`** (`core_failover_restore`); Flight Recorder buffer (`flight.entries`) with **`Clear`** (`core_flight_clear`).

### 3. Subsystem Health Checks (6 Cards)

| Subsystem | What Is Checked | Quick Fixes |
|---|---|---|
| `DNS` | Bootstrap DNS, primary DNS, `127.0.0.42:53`, `dnsmasq` drop-in / `dont_touch_dhcp`, `DNS Path Doctor` (FakeIP collisions, TCP fallback) | `fix_dnsmasq`, `restart_core_dns`, `flush_core_dns`, `fix_bootstrap_dns` |
| `TACHYON_CORE` | Binary presence, version compatibility, init script, no conflicting autostart, running process, ports `53`, `1602`, `9090` | `start_core`, `restart_core`, `upgrade_core`, `enable_autostart` |
| `INBOUNDS` *(when servers enabled)* | WAN public IP, generated inbound, listening port, port conflicts, firewall rule or `reverse_proxy`, routing rules, `public_host` | `restart_core` |
| `NFT` (`nftables` / `iptables`) | Table & chains, `mangle`, `mangle output`, and `proxy` rule packet counters, foreign `fwmark` check | `reconcile_firewall`, `heal_network_stack` |
| `OUTBOUNDS` | Reachability and latency for every active section (balancers, selectors, services, `Direct`/`Block`/`DNS`/`Desync`) | `reset_outbound_pool` |
| `FAKEIP` | Router FakeIP resolution, browser FakeIP probe, egress IP comparison between FakeIP and control request | `flush_core_dns`, `fix_fakeip_cidr` |

The quick-fix catalog contains **50 Quick Fix codes** grouped by risk tier: `safe`, `disruptive` (brief connection drop), `config_change` (requires confirmation), and `advisory`. Notable codes include `doctor_fix`, `restore_lkg`, `rollback_core_binary`, `disable_flow_offloading`, `repair_warp_auto`, `fix_system_time`, `flush_conntrack`, `fix_quic_brutal_rate`, `fix_masque_mtu`, and `optimize_mtu`.

### 4. All 4 Action Groups

#### Service Control
- `Restart Tachyon`, `Stop Tachyon`, `Start Tachyon`, `Disable/Enable autostart`, and **`Restore Native Internet`**.

#### Network & Route Verification
- **`Check Services`**: `Active routes` / `All services` modes; measures `IP/DNS`, `TCP`, `TLS`, `HTTP`, flags `route_mismatch`, supports custom domain probes (`check-custom`), section filter, and search.
- **`IP & DNS Leak Test`**: compares Direct WAN vs Proxy Outbound (IPv4, IPv6, IPv6 Leak Guard) and DNS resolvers (`WAN`, `via Proxy`, `Router DNS`). **`Plus`** adds plaintext WAN port-53 capture and an independent DoH/TLS probe.
- **`Route Decision Explainer` (Rule Tracer)**: takes domain/IP/URL, `Client IP/MAC`, port (`443`), and protocol (`tcp`/`udp`) with 5 presets (`Instagram`, `YouTube`, `Discord Voice`, `Telegram`, `Cloudflare IP`). Shows all 7 pipeline stages (`client_classification` -> `target_classification` -> `section_matching` -> `dns_decision` -> `nftables_interception` -> `policy_routing` -> `engine_outbound`), live `tachyon-core` verification, and preflight warnings.
- **`Address Health`**: counters for `Quarantined`, `Flaky`, `Observe Only`, `False Quarantine`, `Fail-Open`; manual TCP/TLS/TTFB checks, unquarantine, and export to `hosts` / `ipset`.
- **`Stability & Fleet Report`**: 3 tabs — *System Health & Daemons* (stability index, daemon table with PID/RSS/FDs, flaps, RAM pressure, `Service Health & Adaptive Probes` in Full), *Server Fleet & Rankings*, and *Incidents & Timeline*.
- **`Speedtest`**: `10` / `25` / `50` / `100 MB` download via `Direct WAN`, `Tachyon Core Routing`, or a specific section using selectable mirrors (`Selectel (RU)`, `CacheFly`, `Cloudflare`, `Hetzner (DE)`).
- **`MtuAutoScan`**: probes DF packets across `1460..1280` against a target host (default `1.1.1.1`) with one-click `tun_mtu` apply.
- **`TLS / Donor Probe` (`probe-tls`)**: tests TLS handshake (`Target Host`, `SNI`, `uTLS Fingerprint`, `HTTP GET`, `Routing Mark`).

#### Automated Diagnostics & Desync
- **`Run doctor repair` (17 checks)**: 3 tabs:
  1. *Diagnostics* — self-heal banner, pipeline nodes, **`Fix all safe`**, **`Apply config changes`**, **`Rescan`**, findings with per-item `Fix` buttons and collapsible secondary symptoms.
  2. *Self-Heal Log* — Watchdog / `Self-Heal` incident table and **`Reset backoff`**.
  3. *Text Report* — raw copyable output.
- **`Run AI Doctor` (Full)**: 3 tabs (*Current Diagnosis* — `WAN`/`DNS`/`Tachyon Core`/`nftables|iptables` nodes, report, risk-tiered Quick Fixes; *LAN Devices* — quick `Direct Bypass` / `Route via Proxy` toggle; *History* — last 5 reports) and `Copy Support Report`.
- **`AI Chat Assistant` (Full)**: interactive chat (up to 100 messages) with quick prompts (`Check YouTube`, `Why Discord fails?`, `Run full system diagnostic`).
- **`Desync Strategy Fuzzer` (Full, 7 tabs)**:
  1. *Benchmark & Test* — modes `presets` (~30+), `adaptive`, `combinatorial` (~150–300+), `custom`; timeout (`900`–`3600` s or `0`); device profile; LAN device and section binding; auto-apply; result filter; multi-select across **12 target suites** (`youtube_suite`, `discord_suite`, `cs2_faceit_suite`, `gaming_udp_suite`, `twitch_suite`, `twitter_suite`, `chatgpt_suite`, `instagram_suite`, `telegram_suite`, `rutracker_suite`, `quic_http3`, `custom`) and 3 combo presets.
  2. *Path Inspector* — built-in `tachyon-core inspect` stages 0–5, 2/2 stability confirmation, and protocol ranking (manual apply only).
  3. *Pattern Builder* — editable chip matrices for `modes`, `split_poses`, `fake_ttls`, `fake_snis`, `repeats`, `split_delays` with factory reset.
  4. *My Strategies* — manage custom CLI argument presets.
  5. *AI Doctor RAG* — synthesizes 3–5 strategies using RAG and live route probing.
  6. *History* — last 20 fuzzer runs.
  7. *L3 Scoreboard* — `ClientHello` slice visualizer and adaptive L3 table (`source`, `target`, `recipe`, `wins/fails`, `latency_ms`).

#### Logs, Config & Reports
- `View logs` (live, 2 s refresh), `Show Tachyon Core config` (secret masking toggle), `Get global check`, `Generate bug report` (YAML download `tachyon-bugreport-*.yaml` with masked config and logs), and `Prometheus Metrics (/metrics)` (5 s refresh).

### 5. DNS Speed Test and Auto-Tuner

![DNS speed test results](../images/en/09-dns-speed-test.webp)

Launched from **`Settings -> DNS & Protection`**:
- **`Test DNS speed`**: measures 1–24 configured servers (`DoH`, `DoT`, `DoQ`, `UDP`, `tdns://`) across 1–32 domains (12 default); clicking a latency pill opens `Minimum / Median / Average / Maximum` and per-domain breakdown.
- **`Auto-Tune & Benchmark DNS`**: benchmarks popular UDP/DoH resolvers from the router, rates each (`EXCELLENT` / `GOOD` / `FAIR` / `SLOW` / `FAILED`), and applies the recommended setup in one click.

---

## Analytics -> Live Monitoring (`monitoring`)

![Live sessions monitoring](../images/en/13-monitoring.webp)

### View Tabs

- **`Active`**: live connections (WebSocket or 3 s polling plus `conntrack` enrichment).
- **`Closed`**: up to 300 recently closed sessions with end timestamps.
- **`Blocked` (Full)**: **`DNS Block Stats / Adblock`** panel with `1h`, `24h` (default), `7d`, `All` ranges, search, clickable client chip, `Refresh`/`Clear`, summary KPIs, top 50 blocked domains/IPs, client breakdown, and last 50 block events.

### Filters and Columns

- **Data Source**: `All` / `Tachyon Core` / `Router Conntrack`.
- **Device Multi-select**: `local_devices` names, IPs, and inbound servers with live counts.
- **Route Multi-select**: routing sections and `direct`.
- **Protocols**: `TCP`, `UDP`, `QUIC` chips (UDP/443 with sniffed host is classified as `quic`).
- **Text Filters**: `Source IP...` (handy for inspecting a single IoT device), `Dest IP / port...` (IP, domain, `:port`, `ip:port`), and global `Search`.
- **Columns** (250-row render window, click any value to copy): `Host` (domain/port, real IP, `(FakeIP)` marker, `DNS upstream` / `Resolved IP`), `Type` (protocol + interception mode `TProxy`/`TUN`/`eBPF`/`Mixed`/`SOCKS`/`HTTP`/`Redirect`/`FakeIP`/`direct`), `Route` (section, active node, rule or L1–L3 Desync strategy), `Time`, `Downloaded`, `Uploaded`, `Source` (device, IP, inbound), `Close`.

### Connection and Device Actions

- **`×` per row**: closes a single active core connection.
- **`Trace / QoS`**: opens per-device diagnostics (matched sections, active sessions, recent events) and per-device QoS switcher (`Normal`, `Gaming`, `Bulk`, `Boost`, `Boost 15m/30m/60m`).
- **`Close filtered`**: two-step close via `POST /api/core/connections/close-filtered` (`dry_run: true` preview modal showing count and sample flows before confirmation).
- **`Close all connections`**: terminates all active sessions.
- **`Pause / Resume updates`**: freezes table updates during inspection.

---

[Previous: Clients, Controls & Inbound Servers](ui-03-clients-servers.md) | [Back to Index](README.md) | [Next: Settings (Interface, DNS, Network & Services)](ui-05-settings-network.md)
