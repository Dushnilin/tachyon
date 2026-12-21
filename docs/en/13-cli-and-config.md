# CLI and Configuration Reference

[Русский](../ru/13-cli-and-config.md) | [Back to Index](README.md)

## `tachyon` Command-Line Interface (`/usr/bin/tachyon` / `/opt/bin/tachyon`)

Running `tachyon` **with no arguments** prints the CLI help message and exits with code `0`. The background orchestrator starts only when invoked explicitly via `tachyon daemon` (`serve`, `--daemon`).

Lifecycle and service-bridge commands (`start`, `stop`, `reload`, `restart`, `doctor`, and `ubus_bridge` methods) automatically forward to a running daemon over TCP `127.0.0.1:<listen_port>` (`POST /ubus` with `X-Tachyon-Local-Token` read from `runtime_state_dir()/ipc.token`). Local inspection and control commands (`status`, `explain`, `route_explain`, `config_plan`, `compile_config`, `compile_nft`, `compile_iptables`, `reconcile-net`, `quick_fix`, `rollback`, `import-legacy`, `support_bundle`, `dns-selftest`, `dns`, `diag`, `nodes-status`, `mcp`, `daemon`, `stop-shutdown`, `stop-and-restore-native`) run directly inside the CLI process.

### Complete CLI Subcommand List (`src/main.rs`)

| Command | Arguments | Description |
|---|---|---|
| `tachyon help` (`-h`, `--help`) | — | Print CLI usage summary (also shown when invoked bare) |
| `tachyon version` (`-v`, `--version`) | `[--json]` | Print installed `tachyon` version, edition (`full`/`light`), and capability flags |
| `tachyon edition` | `status` \| `switch <full\|light> [--with-core]` | Print daemon/core editions or switch editions without losing saved config |
| `tachyon daemon` (`serve`, `--daemon`) | — | Start the primary background orchestrator daemon |
| `tachyon start` / `stop` | — | Start or stop the `tachyon-core` child process |
| `tachyon reload` / `restart` | — | Recompile runtime config and reload or restart `tachyon-core` |
| `tachyon stop-shutdown` / `stop-and-restore-native` | — | Cleanly shut down and restore direct ISP routing |
| `tachyon status` | — | Run local `Doctor` diagnostics and output JSON health status |
| `tachyon doctor` | `[--fix]` | Run all `16` diagnostic checks; `--fix` applies safe remediations |
| `tachyon diag` | `[--raw]` | Compact diagnostics summary (add `--raw` for unformatted output) |
| `tachyon nodes-status` (`outbound-status`) | — | Inspect outbound node and balancer statuses/latencies |
| `tachyon profile` *(from `2.0.3` / `v2.0.3-beta.8+`)* | `list` \| `set <slug\|auto>` \| `mwan3-event <act> <iface>` | List or switch routing profiles and deliver `mwan3` uplink transitions *(core `>= 0.7.5`, Full & Light)* |
| `tachyon explain` | `<target> [client_ip]` | Explain routing via live engine (`www.youtube.com`, `192.168.1.100` defaults) |
| `tachyon route_explain` | `[client_ip] [target] [port] [protocol]` | Simulate section/condition matching (`192.168.1.100 www.youtube.com 443 tcp` defaults) |
| `tachyon config_plan` | — | Validate current configuration, detect collisions, and print JSON plan |
| `tachyon compile_config` | — | Print compiled `tachyon-core` JSON configuration without reloading |
| `tachyon compile_nft` / `compile_iptables` | — | Print compiled `nftables` (OpenWrt) or `iptables`/`ipset` (Entware) ruleset |
| `tachyon reconcile-net` | — | Reconcile firewall and policy-routing rules with current configuration |
| `tachyon dns-selftest` (`dns selftest`) | `[--seconds N] [--domain D]` | Run local DNS self-test with resolution trace |
| `tachyon quick_fix` | `[fix_id]` | Execute a verified quick-fix remediation by ID (default: `restart_core`) |
| `tachyon rollback` | — | Restore configuration to the Last Known Good (`rollback_known_good`) snapshot |
| `tachyon update-lists` (`update_lists`) | — | Synchronously update remote `.trs` rule-set lists and print a JSON summary |
| `tachyon warp-scan` *(Full)* | `scan [--protocol wg\|awg] [--count N]` | Built-in Pure-Rust WARP/AWG/QUIC/TLS endpoint scanner (`--json` for scripts) |
| `tachyon import-legacy` (`import_legacy`) | `[uci_path] [sub_cache_dir]` | Import legacy `/etc/config/tachyon` UCI store into `/etc/tachyon/tachyon.json` |
| `tachyon support_bundle` | — | Generate a redacted JSON diagnostic `support_bundle` |
| `tachyon mcp` | — | Start the JSON-RPC 2.0 MCP server over `stdio` for local AI clients |

Additional `ubus_bridge` IPC commands can be invoked via `tachyon <cmd>`: `engine_status`, `engine_apply` / `engine_reload`, `config_validate`, `config_import [path]`, `diagnose_json`, `global_check`, `ai_doctor`, `ai_doctor_last`, `dns_block_stats [period]`, `dns_block_stats_clear`, `dns_benchmark`, `fuzzer_strategies`, `fuzzer_start`, `fuzzer_status`, `fuzzer_stop`, `fuzzer_apply`, `fuzzer_history`, `snapshot_list` / `snapshot_save` / `snapshot_restore`, `list_update`, `subscription_update`, `hosts_list_update`, `generate_warp`, `generate_reality_keypair`, `generate_wg_keypair`, `generate_tls_keypair`, `telegram_status|diagnose|start|stop|test|set_lang`, `known_good*`, `stability_report`, and `server_stats`.

## Platform Paths and Environment Variables

| Role | OpenWrt | Entware (Keenetic / Merlin / Padavan) |
|---|---|---|
| Binaries (`tachyon`, `tachyon-core`) | `/usr/bin/` | `/opt/bin/` |
| Data directory (`data_dir`) | `/etc/tachyon/` | `/opt/etc/tachyon/` |
| Core config directory (`core_config_dir`) | `/etc/tachyon-core/` | `/opt/etc/tachyon-core/` |
| Init script | `/etc/init.d/tachyon` | `/opt/etc/init.d/S99tachyon` |
| Web UI static assets (`www_dir`) | `/www/luci-static/` | `/opt/share/tachyon/www/luci-static/` |
| Firmware hooks | `/etc/hotplug.d/iface/99-tachyon-wan-monitor` | `/opt/etc/ndm/` (Keenetic) / `/jffs/scripts/` (Merlin) |
| Runtime state (`tmpfs`) | `/var/run/tachyon/` | `/var/run/tachyon/` or `/tmp/tachyon-rs/` fallback |

Override environment variables: `TACHYON_DATA_DIR`, `TACHYON_ROOT`, `TACHYON_PLATFORM` (`openwrt`/`entware`/`linux`), `TACHYON_FIREWALL` (`nftables`/`iptables`), `TACHYON_BIN`, and `TACHYON_RELEASE_REPO`.

## Configuration Files Layout

### Persistent Storage (`data_dir`, Flash / Disk)

- **`tachyon.json`** — primary JSON database (`RouterStoreData`, `src/store.rs`). Top-level fields:

| Field | Purpose |
|---|---|
| `settings` | Global settings (`GlobalSettings`: proxy mode, `selective_tproxy`, DNS/FakeIP, IPv6/WebRTC, update channels, `preferred_edition`, `preferred_core_edition`, SQM/TCP, `mwan3_compat`, `routing_profiles`, `routing_profile_mode`, `active_routing_profile`, `stream_port`, Tailscale, AI Doctor, Web UI, `entware_dns_mode`) |
| `sections` | Ordered list of routing sections (`RoutingSection`: priority, `action`, `condition_refs`, `outbound_source_refs`, `balancer_refs`, `fail_policy`, `anycast_ip_overrides`, `mode_overrides`, `priority_level`) |
| `conditions` | Atomic and composite boolean traffic matchers (`TrafficCondition`, including `expression`) |
| `outbound_sources` | Layer-1 server and subscription pool (`OutboundSource`: subscriptions, share URIs, `amnezia_config`, `awg`, `warp`, `fptn`, `tewfai`, `csqtt`/`wdtt`, `tor`, `tailscale`, `outbound_json`, `desync`, etc.) |
| `balancers` | Decoupled URLTest and Priority policies (`BalancerConfig`: `balancer_type`, `mode`, probe URLs, intervals, tiers) |
| `outbound_groups` | Reusable node groups referenced by multi-tier balancers (`OutboundGroup`) |
| `servers` | Hosted router inbound server configurations (`InboundServer`) |
| `profiles` | Family profiles for grouped device filtering and quotas (`ParentalProfile`) |
| `schedules` | Time-based access schedules (`ScheduleRule`) |
| `guest_mode` | Guest network isolation and quota rules (`GuestModeConfig`) |
| `telegram` | Telegram bot credentials, event flags, quiet hours, and `managed_routers` (`TgBotConfig`) |
| `device_registry` | Cached LAN device metadata (`DeviceMeta`) |
| `applied_migrations` | Applied configuration schema migration markers |

- **`tachyon.known_good.json`** — Last Known Good (LKG) snapshot used for automated rollback.
- **`config_sections.json`** — synchronized section projection served to UI views inside `data_dir`.
- **`core_config_dir/config.json`** — auto-generated `tachyon-core` runtime config (do not edit manually; regenerated on reload).
- **`rulesets/`**, **`subscription-cache/`**, **`hosts-lists/`**, **`snapshots/`**, **`backups/`**, **`server-certs/`**, **`backup-pre-2.0/`** — cached `.trs` rule sets, subscriptions, hosts blocklists, snapshots, backups, and server TLS certificates.

### Volatile Runtime State (`runtime_dir` and `/tmp/`, RAM / tmpfs)

All transient files live in memory (`tmpfs`) to eliminate NAND wear:

- `daemon.pid` and `ipc.token` — active daemon PID and local IPC authentication token.
- `section-errors.json` — quarantined section validation diagnostics.
- `selector_events.json` — ring buffer of balancer switch history (up to 100 events).
- `blackbox/` — up to 5 Blackbox diagnostic state dumps.
- `telegram-outbox/` and `telegram-route-alert.stamp` — queued Telegram notifications and cooldown timestamps.
- `system-info.json`, `ui-state/`, `section-cache/`, `telegram.heartbeat` — cached telemetry, proxy/connection state, and bot liveness timestamp.
- `/tmp/tachyon/config-history/` — up to 20 recent configuration diff revisions.
- `/tmp/tachyon-core/tachyon-core.log`, `/tmp/tachyon-core/rulesets/` — `tachyon-core` log output and tmpfs rule-set cache; `/tmp/tachyon-install.log` — installer log.

---

[Previous: Troubleshooting and FAQ](12-troubleshooting-faq.md) | [Back to Index](README.md) | [Next: Agent REST API and MCP Server](14-api-and-mcp.md)
