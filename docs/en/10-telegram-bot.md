# Telegram Bot and Fleet Management

[Русский](../ru/10-telegram-bot.md) | [Back to Index](README.md)

Tachyon 2.0 embeds a native Telegram bot running directly inside `/usr/bin/tachyon` (or `/opt/bin/tachyon` on Entware) with zero external interpreters or cron scripts. Configure it under `Settings -> Telegram Bot`.

![Telegram Bot Settings View](../images/en/15-telegram-bot.webp)

## Initial Setup and Access Control

1. Create a bot token via `@BotFather` and paste it into **`Telegram Bot Token`** (`bot_token`).
2. Add your numeric Telegram user ID (or a comma-separated list) under **`Admin Chat IDs`** (`admin_ids`). Only administrator access is supported — messages and callback queries from users outside `admin_ids` are silently ignored. Additional admins can also be added directly from `/bot_settings`.
3. Set **`Router Name`** (`router_name`, default `"OpenWrt Tachyon"`) — prepended to outgoing bot messages to distinguish multiple routers in one chat.
   - **`Status Markers`** (`marker_style`): how status tags look in bot messages. Default is plain text (`[OK]`, `[!]`, `[WARN]`, `[ERR]`, `[ON]`, `[OFF]`, `[*]`); `emoji` renders them as ✅, ⚠️, ⚠️, ❌, 🟢, 🔴, 👉 in all messages, captions, and buttons. Applies without a restart. The replacement covers the whole message text, so the same character sequence inside a router name, node name, or log line turns into an emoji as well.
4. **Polling & Proxy Transport**: the bot runs exclusively in **Long-Polling** mode (`poll_interval` default 5s, `25s` poll timeout, error backoff up to `60s`, automatic HTTP `409`/`429` handling; webhooks are not used). Requests can route via `bot_proxy_section` (using the section's unauthenticated `mixed_proxy_port`, `127.0.0.1:4535` for a designated section, `127.0.0.1:4534` when core is running, or `direct`); on proxy failure, a quick `getMe` check precedes switching to `bot_direct_fallback`.
5. **Interactive Chat Import**: during active prompts, the bot automatically recognizes pasted transfer codes (`tachyon://rs2/...`, `TACHYON-...`), node URIs (`vless://`, `vmess://`, `trojan://`, `ss://`, `hy2://`, `hysteria2://`, `tuic://`, `mieru://`, `mierus://`, `wg://`, `awg://`, `fptn:`, `https://`, FPTN JSON), and text file attachments up to **256 KB**.
6. Enable **`Enable Telegram Bot`** and apply the configuration.

## Event Notifications and Quiet Hours

Granular real-time alerts can be toggled independently in settings or via `/notifications`:

- Engine restarts/crashes (`notify_crash`, `notify_restart`) and Watchdog recoveries.
- Failover / server switches (`notify_server_switch`, `notify_failover`) and WAN link events (`notify_wan`). `notify_server_switch` ignores per-flow balancers (`sticky`, `round_robin`, `least_load`, `weighted`, `hedged`, `throughput`, `quota`) and aggregates switches in a `300s` window.
- Subscription updates (`notify_subscription`) and new component releases (`notify_update_available`, `notify_auto_update`).
- DNS leaks (`notify_dns_leak`), route alerts (`notify_route_alert` — fires after 5 consecutive failures with a `6h` cooldown), `Smart Detect` events (`notify_smart_detect`), parental alerts (`notify_parental`), certificate alerts (`notify_cert`), and `honeypot` triggers (`notify_honeypot`).
- **Quiet Hours** (`/quiet`, `quiet_hours_enabled`, `quiet_hours_start` / `quiet_hours_end`): routine alerts are skipped (dropped from the outbox) during the configured schedule window. Critical events (`crash`, `dns_leak`, `honeypot`, `wan` outage, and fleet `Outage` alerts) are always delivered immediately.

## Telegram Device Enrollment, DPoP, and Offline Bundles

In addition to hosting your own admin bot, Tachyon supports secure router enrollment (`src/device_enroll.rs`, **`Connect via Telegram`** button in `Routing -> Nodes & Sources`):

- **Online Enrollment (RFC 9449 DPoP + deep-link)**: enter a `tachyon://invite/...` link (or panel URL and device name) to obtain a `user_code` and `deep_link_tg` confirmation link; the router polls confirmation and syncs subscriptions automatically (`/api/device-enroll/start|poll|sync`).
- **Offline File Exchange (`TACHYON-BUNDLE-V1`)**: without direct access to the provider panel, generate a `.tachyon-req` file (plus QR code) and import the returned `.tachyon-bundle` after verifying its `TP-XXXX-...` fingerprint and public key (`/api/device-enroll/offline-request`, `/api/device-enroll/import-bundle`).
- **Transfer Tickets**: export and import transfer tickets via `GET/POST /api/ticket/export` and `POST /api/ticket/import`.

See [Settings: Telegram Bot](ui-06-settings-system.md#settings---telegram-bot-telegram-full) for every form field.

## Router Fleet Management (`managed_routers`)

Add up to **64 peer routers** running Tachyon to **`managed_routers`** using their address, port, and API token:

- A background monitor polls the fleet every `60s` with hysteresis (2 failures / 2 recoveries, `300s` alert cooldown).
- **`/routers`** (paginated 6 routers per page) lets you add/remove routers directly in chat, switch the bot's active control target, check/install updates, restart services, or inspect fleet-wide status summaries.

## Complete Telegram Bot Command Reference

### Navigation and System Overview
| Command | Description |
|---|---|
| `/start`, `/menu`, `/help` | Open interactive control keyboard |
| `/status`, `/sysinfo`, `/core` | System, software versions, memory, CPU load, and core uptime summary |
| `/cancel` | Cancel active multi-step prompt and return to main menu |

### Routing, Nodes, and Inbound Servers
| Command | Description |
|---|---|
| `/sections` (`/sec`, `/rules`) | List routing sections, toggle states, and switch active nodes |
| `/profile` (`/profiles`) | Switch active routing profile (`Auto`, `Primary`, or custom scenarios) *(from `Tachyon 2.0.3` / `v2.0.3-beta.8+`, core `>= 0.7.5`, Full)* |
| `/sources` (`/subs`, `/outbounds`) | Inspect outbound sources and trigger subscription updates |
| `/proxies` | List active proxy nodes and switch manually |
| `/clients` | Manage inbound server clients |
| `/smart` (`/smart_detect`) | Review and add `Smart Detect` domains |
| `/report`, `/qos`, `/connections` (`/conns`), `/eco` | Summary report, QoS status, active connections, and Eco Mode toggle |
| `/speed` (`/speedtest`) | Run router-side speedtest |
| `/ping` | Run latency probes across active outbound nodes |
| `/failover` | Show balancer and priority failover tier status |
| `/servers` (`/srv`) | View and manage hosted inbound servers |
| `/fptn` | Quick FPTN parameter/token shortcut |

### Engine and Live Session Control
| Command | Description |
|---|---|
| `/start_core` | Start the `tachyon-core` process |
| `/stop_core` | Stop the `tachyon-core` process |
| `/restart` (`/reload`) | Recompile config and reload or restart `tachyon-core` |
| `/close_conns` | Close all active connections |
| `/trim_ram` | Trim core DNS/memory caches immediately |
| `/watchdog` | Toggle background Watchdog monitoring |

### Diagnostics, DNS, and Desync Fuzzer
| Command | Description |
|---|---|
| `/doctor` | Run system diagnostics (`run_local_doctor`) |
| `/ai_doctor` | Trigger AI Doctor log and config audit |
| `/fix` | Access automated Quick Fix actions |
| `/trace` | Simulate route selection (`route_explain`) for a domain or IP |
| `/dns` | Inspect and toggle DNS configuration |
| `/leak` | Run DNS / IPv6 / WebRTC leak verification |
| `/fuzzer` | Run packet desynchronization strategy fuzzer |
| `/logs` | View recent daemon and core log lines |
| `/support` | Build and upload a redacted `support_bundle` directly to chat |

### LAN Devices, Family, and Guests
| Command | Description |
|---|---|
| `/devices` | List LAN devices, bandwidth, and rule assignments |
| `/wol` | Send a Wake-on-LAN Magic Packet to a LAN device |
| `/parental` | Manage family profiles and daily quotas |
| `/schedules` | View and toggle schedule windows |
| `/guest` | View and toggle Guest Mode |

### Backups, Updates, and Bot Preferences
| Command | Description |
|---|---|
| `/snapshots`, `/backup` | List saved configuration snapshots or trigger a manual backup |
| `/lkg`, `/rollback` | Inspect Last Known Good (LKG) snapshot and roll back immediately |
| `/updates`, `/update_lists` | Check component updates and refresh `.trs` rule-set lists |
| `/routers` | Switch target router, add/remove peers, or check fleet status |
| `/notifications` (`/notify`), `/quiet` | Configure event alerts and quiet-hours schedule |
| `/toggles` (`/features`) | Toggle global router features |
| `/bot_settings`, `/lang`, `/name` | Manage bot settings, add admins, switch UI language (`ru`/`en`), or rename router |

---

[Previous: Monitoring, Diagnostics, and AI](09-monitoring-diagnostics-ai.md) | [Back to Index](README.md) | [Next: Updates, Channels, and System Settings](11-updates-settings.md)
