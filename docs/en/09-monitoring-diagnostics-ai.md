# Monitoring, Diagnostics, and AI

[Русский](../ru/09-monitoring-diagnostics-ai.md) | [Back to Index](README.md)

The `Analytics` menu brings together live session telemetry, DNS block statistics, subsystem verification, and AI-assisted root-cause diagnostics.

## Live Monitoring (`Analytics -> Live Monitoring`)

![Live Connections and DNS Block Statistics](../images/en/13-monitoring.webp)

- **Active, Closed, and Blocked Connections**: three tabs (`Active`, `Closed`, `Blocked`) show target host/SNI, transport (`TCP`, `UDP`, `QUIC`), matched routing section, connection duration, download/upload byte counters, and source LAN device (hostname + IP).
- **Source Filters & Bulk Controls**: filter across `All`, `Tachyon Core` streams, or Linux kernel `Router Conntrack` direct flows, plus client device, route, network, and text search; pause live updates, close individual streams (`×`), or terminate all active flows with **`Close all connections`**.
- **DNS Block Statistics (`DNS Block Stats`)**: period breakdown (`1h`, `24h`, `7d`, `All`) showing blocked query count, unique clients, top blocked domains/rules/lists/clients, a client filter chip, search box, recent events table, and `Refresh` / `Clear` actions.
- **Node Switch History (`Switch History`)**: stores up to 100 balancer switching events in `/var/run/tachyon/selector_events.json` with reasons (`initial`, `failover`, `recovery`, `faster_same_tier`, `switch`, `active_ineligible`, `higher_priority_eligible`, `manual_restore`, `desync_degradation`).
- **Dashboard Adblock Widget**: compact `adblock` widget (4 view modes and `1h`/`24h`/`7d`/`all` range selector) linking straight into `Monitoring -> Blocked`.
- **WebSocket Streams & Flow Controls**: live core streams `/api/core/ws/traffic`, `/api/core/ws/connections`, `/api/core/ws/logs`, two-step filtered close (`POST /api/core/connections/close-filtered` with `dry_run` preview), and the per-device **`Trace / QoS`** modal (`/api/diagnostics/device-trace`, `/api/devices/qos`).

## Diagnostics, Core Resources, and Flight Recorder (`Analytics -> Diagnostics`)

![System Diagnostics, Core Resources, and Flight Recorder](../images/en/14-diagnostics-ai.webp)

### Live Telemetry Cards

1. **System Information**: installed versions of `Tachyon`, `LuCI App`, `Tachyon Core`, OS/firmware release and router model, RAM (`used / total MB`), CPU load, uptime, active/total sections, `conntrack` usage, and `IPv6 + Leak Guard + FakeIPv6 + WebRTC` state.
2. **Throughput & Traffic Split**: 60-second TX/RX throughput graph and ratio of tunneled vs direct WAN traffic.
3. **Core Resources, DNS Caches & Outbounds**: `tachyon-core` RSS and VM footprint, DNS cache / Reverse DNS / FakeIP table entry counts, and per-outbound active sessions, hit counts, and transferred volume. Instant buttons for **`Trim RAM Caches`** and **`Re-evaluate Routes`**.
4. **Leak Guard, Flight Recorder & Blackbox**:
   - Contour leak checks across `IPv4`, `IPv6`, `WebRTC STUN`, and DNS interception.
   - Balancer health and failover groups with a **`Restore Primary`** trigger.
   - **Flight Recorder** (recent connection traces and handshake errors) and **Blackbox Snapshots** (up to 5 ring-buffer state dumps in `tmpfs` `/var/run/tachyon/blackbox`, captured automatically on `core_down`, `dns_unhealthy`, LKG rollbacks, or manually via `capture_blackbox`).

### System Doctor, Subsystem Probes, and Diagnostic Modals

Diagnostics surface **6 subsystem status cards** (`DNS`, `TACHYON_CORE`, `INBOUNDS` when configured, `NFT` or `iptables` on Entware, `OUTBOUNDS`, `FAKEIP`) and interactive tools grouped into 4 Bento sections plus **`Restore Native Internet`**:

- **Interactive Modals**: **Route Decision Explainer** (7 stages + live core probe), **Check Services**, **IP & DNS Leak Test** (+ `Plus` mode), **Address Health**, **DNS Benchmark**, **Speedtest** (`/api/diagnostics/speedtest/*`), **MtuAutoScan** (`/api/diagnostics/mtu-scan`), **TLS / Donor Probe** (`probe-tls`), **Stability & Fleet Report** (3 tabs: `overview`, `fleet`, `incidents` + `Service Health`), **Desync Strategy Fuzzer** (7 tabs), **AI Chat & Tachyon Assistant** (up to 100 messages), **Recovery Bundle** (`/api/recovery/bundle`, `/api/recovery/verify`), and **Bug Report (YAML)**.
- **Local Doctor (`17` Checks)**: comprehensive local audit (including `eBPF TC`, `stale_deleted_binary`, `ip_symlink_busybox`, `keenetic_fastnat_tun_conflict`, `quic_*`, `stream_service_down`, Entware/Keenetic checks `entware_*`, `keenetic_tproxy_ppe_hint`, `config_quarantine`, `config_drift`, `fakeip6_config_drift`) with **causal suppression** (`wan_down`, `clock_skew`, `core_binary_corrupt`, `core_stopped` suppress downstream symptoms and isolate `root_causes`).
- **Verified Remediation & Fixes Catalog (`src/remediation.rs`)**: **50 Quick Fix codes** across 4 risk tiers (`safe`, `config_change`, `disruptive`, `advisory`), `fixes-catalog`, `SafeOnly` / `AllApproved` / `Selected` modes, `dry_run` / `force`, and automatic rollback on degradation.
- **Self-Heal (`src/self_heal.rs`)**: automated recovery modes `observe`, `safe_auto` (default), and `full_auto` across levels **L0–L6**, with exponential backoff (`30s / 90s / 300s / 900s`), `wan_down` suppression, fail-closed veto, and a strict flash-write cap (`MAX_FLASH_WRITES_1H = 2`). See [Analytics: Diagnostics & Monitoring](ui-04-analytics.md) for every screen.

## AI Doctor and Local RAG

When **`enable_ai_doctor`** is enabled under `Settings -> AI & Watchdog`, Tachyon builds an anonymized diagnostic snapshot and runs multi-stage analysis:

- **Local RAG Mode (`enable_rag`)**: matches observed failure patterns against the built-in Tachyon knowledge base and computes a `0–100` health score, root causes, and actionable fixes locally without external API calls.
- **Agentic LLM Mode & Providers (AI Doctor v4)**: defaults to `deepseek` (`deepseek-chat`) and supports 3 provider protocols — `OpenAiCompat` (`deepseek`, `openai`, `openrouter`, `aiapi-network`, `ollama`, `lmstudio`, `custom`), `Anthropic`, and `Gemini` (no API key required for local `ollama` / `lmstudio` / loopback endpoints). In agentic mode (up to `4` steps), the model invokes **8 read-only tools** (`get_core_health`, `get_flight_failures`, `get_anomalies`, `get_recent_logs`, `explain_route`, `search_kb`, `get_config_diff`, `get_recent_incidents`) with fallback chain `llm_agent -> llm_single_shot -> local_fallback`. API keys are isolated via ephemeral `curl -K` config files, and the last 5 reports are kept in browser history.

---

[Previous: Devices, Parental Control, Guest Mode, and QoS](08-devices-parental-guest-qos.md) | [Back to Index](README.md) | [Next: Telegram Bot and Fleet Management](10-telegram-bot.md)
