# Settings: Components, Updates, AI, Telegram, and System

[Русский](../ru/ui-06-settings-system.md) | [Back to Index](README.md)

This page documents the remaining 5 items in **Settings**: *Components & Core*, *Lists & Presets*, *AI & Watchdog*, *Telegram Bot*, and *Advanced Settings*.

---

## Settings -> Components & Core (`updates`)

![Components and updates screen](../images/en/16-updates.webp)

### Header, Channels, and Edition Switch

- **Panel Header**: status pill (`Up to date` / `Update available` / `Checking…`), update channel selector (`auto` / `stable` / `beta` including `rc`), **`Check updates`**, and **`Update all`** (appears when both components are outdated).
- **Edition Switch (`Full` / `Light`)**: **`Also switch tachyon-core`** checkbox (`withCore`, default `true`), preflight disk/RAM check, mismatch banner (`core_edition_mismatch`). When running Light, displays a summary of preserved Full data (`servers`, `profiles`, `schedules`, `guest mode`, `Telegram`, `hosts lists`, `WARP Auto`).

### Safe Update (`commit-confirm`)

- **`safe_update_enabled`**: enables commit-confirm safety — if the update is not confirmed manually before the timer expires, the router automatically rolls back to the previous working version.
- **`safe_update_confirm_mins`**: confirmation window (`5`, `10` default, `15` min) with rollback readiness preflight.
- **Pending Banner**: displays a `MM:SS` countdown with **`Confirm update`** and **`Rollback now`** buttons.

### `Tachyon` and `Tachyon Core` Cards

Each card shows installed version, edition badge (`Full`/`Light`), and status (`Not installed`, `Up to date`, `Available <ver>` with `RC`/`Beta`/`Alpha`/`Pre`, `New build` by SHA, `Newer than release`).

- **`Install` / `Update`**: downloads, verifies `SHA256SUMS` and `\x7fELF`, optionally backs up, installs, and restarts.
- **`Versions`**: paginated picker (5 per page) with channel switch, release notes viewer, and manual tag input (`vX.Y.Z`).
- **`...` Menu**: `What's new` (Markdown release notes), `Check update`, `Reinstall` (with confirmation), `Rollback` (when backup exists), `Copy version`, `Open on GitHub`.
- **Progress Modal**: live log across phases (`preparing`, `checking`, `downloading`, `extracting`, `verifying`, `backup`, `installing`, `restarting`, `rollback`, `completed`, `failed`), timer, and copy button.

---

## Settings -> Lists & Presets (`settings:updates`)

![Update channel and schedule settings](../images/en/17-settings-updates-channel.webp)

| Option Key | Default | Purpose |
|---|---|---|
| `list_update_enabled` | `'1'` | Automatic updates for `.trs` rule-sets from `tachyon-lists` |
| `github_token` | `''` | Optional GitHub token to raise API rate limits |
| `update_interval` | `'1d'` | Rule-set refresh interval (`_update_lists_now` triggers immediately with progress) |
| `download_all_presets` | `'0'` | Pre-downloads all preset rule-sets |
| `component_update_channel` | `'auto'` | Channel: `auto` (matches installed branch), `stable` (final releases only), `beta` (includes `beta` and `rc`) |
| `component_update_check_enabled` / `interval` | `'0'` / `'1d'` | Background component update checks and interval |
| `component_auto_update_enabled` | `'0'` | Enables automatic component installation |
| `component_auto_update_mode` | `'immediate'` | `immediate` or `schedule` |
| `component_auto_update_time` / `window_start` / `window_end` | `'04:00'` | Scheduled time and allowed maintenance window (e.g. `02:00`–`06:00`) |
| `component_auto_update_max_connections` / `max_clients` | — | Load thresholds that defer auto-updates during active traffic |
| `component_auto_update_targets` | `['all']` | Components eligible for auto-update (`all`, `tachyon`, `tachyon-core`, `luci_app_tachyon`) |
| `component_backup_enabled` | `'0'` | Stores a local backup before updating (off by default to save flash; required for offline rollback) |
| `latency_test_url` / `latency_test_mode` | `https://www.gstatic.com/generate_204` / `'standard'` | Global latency probe URL and mode (`standard` or `keepalive`) |
| `download_lists_via_proxy` / `_section` | `'0'` | Downloads rule-sets through a selected routing section |
| `download_components_via_proxy` / `_section` | `'0'` | Downloads `tachyon` / `tachyon-core` updates through a selected section |

---

## Settings -> AI & Watchdog (`settings:ai`)

### Watchdog and Self-Heal

| Option Key | Default | Purpose |
|---|---|---|
| `enable_watchdog` | `'1'` | Background supervisor for `tachyon-core` and firewall rules |
| `self_heal_mode` | `'safe_auto'` | Recovery mode: `observe` (log only), `safe_auto` (automatic safe repairs), `full_auto` (extended recovery within flash-write budget) |
| `_watchdog_status` | — | Live supervisor status, `Start`/`Stop`, `Reset backoff`, and emergency bypass banner |
| `emergency_direct_bypass` | `'1'` | Direct emergency bypass on unrecoverable failure (forced `'0'` when Fail-Closed sections `fail_policy = 'block'` exist) |
| `ai_proxy_health_enabled` / `interval` / `fail_threshold` / `url` | `'1'` / `'60'` s / `'3'` / `cp.cloudflare.com/generate_204` | Continuous proxy route health monitoring |
| `ai_dns_continuous_enabled` / `interval` | `'1'` / `'180'` s | Continuous DNS path monitoring |
| `ai_reload_dedup_enabled` | `'1'` | Suppresses redundant back-to-back reloads |
| `ai_metrics_enabled` / `retention_hours` | `'1'` / `'24'` h | Metrics collection and retention in `tmpfs` |
| `ai_smart_cooldowns_enabled` | `'1'` | Exponential cooldowns between recovery attempts |
| `ai_config_validation_enabled` / `ai_graceful_degradation_enabled` | `'1'` / `'1'` | Pre-apply validation and graceful degradation |
| `ai_persistent_smart_detect` *(Full)* | `'1'` | Persists discovered Smart Detect domains |
| `ai_adaptive_intervals_enabled` | `'0'` | Dynamically adjusts probe intervals |
| `service_health_mode` *(Full)* | `'off'` | `off`, `diagnostic`, or `assist` — background key-service checks |
| `adaptive_probes_enabled` *(Full)* | `'0'` | Enables adaptive stability probes |
| `ai_anomaly_detection_enabled` / `reconnect_threshold` | `'0'` / `'5'` | Reconnect storm and anomaly detection |

### AI Doctor and REST API (Full)

- **`agent_api_token`**: bearer token for HTTP REST Agent API (`/api/agent/v1/*`) and MCP server.
- **`enable_ai_doctor`** (`'0'`): enables LLM-assisted diagnostics.
- **`ai_doctor_provider`**: `openai`, `anthropic`, `deepseek`, `openrouter`, `aiapi-network`, `gemini`, `ollama`, `lmstudio`, `custom`.
- **`ai_doctor_model`**, **`ai_doctor_lang`** (`ru` / `en`), **`ai_doctor_timeout`** (`30` s, `10..300`), **`ai_doctor_api_key`**, **`ai_doctor_custom_url`**.
- **`enable_rag`** (`'0'`): enables local knowledge base retrieval for diagnostics and fuzzer synthesis.

---

## Settings -> Telegram Bot (`telegram`, Full)

![Telegram bot settings](../images/en/15-telegram-bot.webp)

| Option Key | Default | Purpose |
|---|---|---|
| `_telegram_status` | — | Live status (`Running @bot_username (PID ...)` / `Stopped`), `Start bot` / `Stop bot` |
| `enabled` | `'0'` | Autostart for the Telegram bot |
| `bot_token` | `''` | Token from `@BotFather` (stored masked) |
| `admin_ids` | `''` | Comma-separated numeric admin Chat IDs |
| `router_name` | `''` | Router label printed in bot message headers |
| `poll_interval` | `'5'` | Long-polling interval in seconds (`>= 1`) |
| `bot_proxy_section` | `''` (auto) | Route to Telegram API: `''` (internal proxy), `'direct'`, `'fallback_socks'`, or a chosen section |
| `fallback_socks` | `''` | Backup SOCKS5 endpoint (e.g. `127.0.0.1:1080`) |
| `language` | `''` (Auto) | Bot reply language (`ru` / `en`) |
| `marker_style` | `''` (Text) | Status marker style: plain text `[OK] [!] [ON]` or `emoji` (`✅ ⚠️ 🟢`) |
| `alert_cooldown_secs` | `'300'` | Minimum cooldown between duplicate alerts (`30..86400` s) |
| `daily_report_enabled` / `daily_report_hour` | `'0'` / `'8'` | Daily summary hour (`0..23`) |
| `quiet_hours_enabled` / `start` / `end` / `critical_bypass` | `'0'` / `'23:00'` / `'07:00'` / `'1'` | Quiet hours window (critical alerts still deliver when `critical_bypass = '1'`) |
| `_test_telegram_connection` | — | `Test Connection` button (`tachyon telegram_diagnose`) |

**14 notification flags** (all default to `'1'`): `notify_crash`, `notify_restart`, `notify_server_switch`, `notify_subscription`, `notify_cert`, `notify_dns_leak`, `notify_auto_update`, `notify_smart_detect`, `notify_failover`, `notify_wan`, `notify_update_available`, `notify_parental`, `notify_route_alert`, `notify_fleet`.

> [!NOTE]
> The **`managed_routers`** fleet (up to 64 routers) is managed interactively inside Telegram via **`/routers`** rather than through a web form. See [Telegram Bot & Fleet Management](10-telegram-bot.md) for the full command list and device enrollment flow.

---

## Settings -> Advanced Settings (`settings:advanced`)

| Option Key / Panel | Default | Purpose |
|---|---|---|
| `lite_mode` | `'0'` | Eco mode for low-memory MIPS/MIPSEL devices (`nice 15`, `ct mark` short-circuit, `connlimit`, shorter conntrack timeouts, pauses extra background checks) |
| `dont_touch_dhcp` | `'0'` | Leaves `dnsmasq` / DHCP configuration untouched |
| `section_failover_enabled` / `threshold` | `'0'` / `'3'` | Auto-quarantines a failing section after `threshold` consecutive errors (`1..30`) |
| `config_path` | `/etc/tachyon/tachyon.yaml` | Primary YAML configuration path (legacy JSON supported for migration) |
| `cache_path` | `/tmp/tachyon-core/cache.db` | Temporary core cache database in `tmpfs` |
| `core_overlay_path` | `''` | Custom YAML/JSON overlay merged onto the compiled core config |
| `clash_mode` | `'rule'` | Global routing mode (`rule`, `global`, `direct`, or custom) |
| `log_level` | `'warn'` | Log verbosity: `trace`, `debug`, `info`, `warn`, `error`, `fatal` |
| `dns_doq_ech` | `'0'` | Enables ECH for DoQ connections |
| `qos_priority_engine` | `'auto'` | QoS priority engine mode (`auto`, `1`, `0`) |
| `warp_proxy_section` | `''` | Section used for Cloudflare WARP registration (`warp-reg-in` on `127.0.0.1:4536`) |
| `webrtc_leak_protect` + `_webrtc_stun_exceptions_panel` | `'auto'` | WebRTC leak protection (`auto`, `1`, `0`) and STUN exception rules by IP/MAC in `IP / CIDR` or `Tailscale DERP` mode (with DERP refresh and packet/byte counters) |
| `adaptive_checkpoint_*` + `_adaptive_checkpoint_panel` | `'0'` / `1800` s | Periodic SHA-256 desync checkpoint snapshots to USB storage with manual `Save snapshot now` |
| `_snapshots` | — | Configuration snapshots, Transfer Code export/import |
| `_recovery_bundle` | — | Exports a unified **Recovery Bundle** (JSON with SHA-256 checksum and optional secrets), saves to USB, and verifies integrity (`/api/recovery/bundle`, `/api/recovery/verify`) |
| `_reset_settings` | — | Resets settings to factory defaults (`tachyon reset_settings`) |

---

[Previous: Settings (Interface, DNS, Network & Services)](ui-05-settings-network.md) | [Back to Index](README.md) | [Next: Full and Light Editions](00-editions-full-vs-light.md)
