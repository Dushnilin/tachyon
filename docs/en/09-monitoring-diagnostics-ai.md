# Monitoring, Diagnostics, and AI

[Русский](../ru/09-monitoring-diagnostics-ai.md) | [Back to Index](README.md)

The `Analytics` menu brings together live session telemetry, DNS block statistics, subsystem verification, and AI-assisted root-cause diagnostics.

## Live Monitoring (`Analytics -> Live Monitoring`)

![Live Connections and DNS Block Statistics](../images/en/13-monitoring.webp)

- **Active, Closed, and Blocked Connections**: three tabs (`Active`, `Closed`, `Blocked`) show target host/SNI, transport (`TCP`, `UDP`, `QUIC`), matched routing section, connection duration, download/upload byte counters, and source LAN device (hostname + IP).
- **Source Filters & Bulk Controls**: filter across `All`, `Tachyon Core` streams, or Linux kernel `Router Conntrack` direct flows, plus client device, route, network, and text search; pause live updates, close individual streams (`×`), or terminate all active flows with **`Close all connections`**.
- **DNS Block Statistics (`DNS Block Stats`)**: period breakdown (`1h`, `24h`, `7d`, `All`) showing blocked query count, unique clients, top blocked domains/rules/lists/clients, a client filter chip, search box, recent events table, and `Refresh` / `Clear` actions.
- **Node Switch History (`Switch History`)**: stores up to 100 balancer switching events in `/var/run/tachyon/selector_events.json` with reasons (`initial`, `failover`, `recovery`, `faster_same_tier`, `switch`, `active_ineligible`, `higher_priority_eligible`, `manual_restore`).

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

- **Interactive Modals**: **Route Decision Explainer**, **Check Services**, **IP & DNS Leak Test**, **DNS Benchmark** (with one-click apply), **Stability & Fleet Report** (3 tabs: `overview`, `fleet`, `incidents`), **Desync Strategy Fuzzer**, **AI Chat & Tachyon Assistant** (quick prompts and up to 100 messages), and **Support Bundle / Bug Report** (log/config viewer and export).
- **Local Doctor (`16` Checks)**: comprehensive local audit (including Entware/Keenetic checks `entware_*`, `keenetic_tproxy_ppe_hint`, `config_quarantine`, `config_drift`, `fakeip6_config_drift`) with **causal suppression** (`wan_down`, `clock_skew`, `core_binary_corrupt`, `core_stopped` suppress downstream symptoms and isolate `root_causes`).
- **Verified Remediation (`apply_quick_fix_verified`)**: quick fixes are classified into 4 risk tiers (`safe`, `config_change`, `disruptive`, `advisory`), support `dry_run` / `force`, and roll back automatically if health degrades.

## AI Doctor and Local RAG

When **`enable_ai_doctor`** is enabled under `Settings -> AI & Watchdog`, Tachyon builds an anonymized diagnostic snapshot and runs multi-stage analysis:

- **Local RAG Mode (`enable_rag`)**: matches observed failure patterns against the built-in Tachyon knowledge base and computes a `0–100` health score, root causes, and actionable fixes locally without external API calls.
- **Agentic LLM Mode & Providers (AI Doctor v4)**: defaults to `deepseek` (`deepseek-chat`) and supports 3 provider protocols — `OpenAiCompat` (`deepseek`, `openai`, `openrouter`, `ollama`, `lmstudio`, `custom`), `Anthropic`, and `Gemini` (no API key required for local `ollama` / `lmstudio` / loopback endpoints). In agentic mode (up to `4` steps), the model invokes **8 read-only tools** (`get_core_health`, `get_flight_failures`, `get_anomalies`, `get_recent_logs`, `explain_route`, `search_kb`, `get_config_diff`, `get_recent_incidents`) with fallback chain `llm_agent -> llm_single_shot -> local_fallback`. API keys are isolated via ephemeral `curl -K` config files, and the last 5 reports are kept in browser history.

---

[Previous: Devices, Parental Control, Guest Mode, and QoS](08-devices-parental-guest-qos.md) | [Back to Index](README.md) | [Next: Telegram Bot and Fleet Management](10-telegram-bot.md)
