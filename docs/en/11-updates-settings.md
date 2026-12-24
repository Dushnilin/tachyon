# Updates, Channels, and System Settings

[Русский](../ru/11-updates-settings.md) | [Back to Index](README.md)

Tachyon 2.0 separates version management for **`Tachyon`** and **`Tachyon Core`**, supports explicit release channel selection aligned with staged pre-release testing, and safeguards router NAND flash longevity.

## Component Updates and Offline Rollback

Open `Settings -> Components & Core` to inspect installed versions, pending updates, and local rollback backups.

![Component Updates and Rollback Management](../images/en/16-updates.webp)

### Component Card Actions

- **`Check for Update`**: queries GitHub Releases according to the configured release channel (with post-filtered pagination up to 20 pages at 5 releases per page), matches release notes by exact tag, and detects same-tag rebuilds (`outdated_same_release` via commit SHA / fingerprint).
- **`Update (...)`**: downloads the matching architecture package (`ipk`/`apk` on OpenWrt, `.tar.gz` on Entware) or `tachyon-core` binary, verifies `SHA256SUMS` and `\x7fELF` headers (plus ARM EABI v5 during package builds), stores a backup copy when `component_backup_enabled` is enabled, and restarts services cleanly.
- **`Rollback (...)`**: restores the previously saved working component version directly from local storage without internet access (available when `component_backup_enabled` was enabled before updating).
- **`Versions`**: lists recent releases and pre-releases for manual installation of a specific tag.
- **`Reinstall`**: refreshes installed Tachyon package files in place.
- **Safe Update (`safe_update`, commit-confirm)**: adds a confirmation timer (`5` / `10` / `15` min) with automatic rollback if you do not click **`Confirm update`** in time (`/api/updates/safe-update/status|confirm|rollback`). On Entware, `tachyon.yaml` is also stage-validated before upgrading the core.

## Release Channel Selection and Update Notifications

Every Tachyon family component follows a staged release pipeline: **pre-releases (`beta`, then `rc`) are published first for validation before promotion to `stable`**.

Open `Settings -> Updates & Downloads` to configure update checks and channel policy:

![Release Channel Selection and Update Schedule](../images/en/17-settings-updates-channel.webp)

- **`Update channel` (`component_update_channel`)**:
  - `auto` — tracks the tier matching the currently installed version (pre-releases track pre-releases; stable installs track stable).
  - `stable` — receive final stable releases only.
  - `beta` — include `beta` and `rc` pre-release builds.
- **`Automatic component update checks` (`component_update_check_enabled`)** and **`Check interval`** (`component_update_check_interval`, default `12h` in backend / `1d` in UI).
- **Scheduled Auto-Updates**: `component_auto_update_mode` (`immediate` or `schedule`), target time (`component_auto_update_time`, e.g. `04:00`), window (`component_auto_update_window_start`/`end`, `02:00`–`06:00`), load thresholds (`component_auto_update_max_connections`, `component_auto_update_max_clients`), and target filter (`component_auto_update_targets`: `all`, `tachyon`, `tachyon-core`, `luci_app_tachyon`).
- **`Save component backup before update` (`component_backup_enabled`)**: **disabled by default (`false`)** to avoid extra NAND flash wear and startup binary duplication. Enable it explicitly if you want local offline rollback copies kept on disk.
- **Visible Update Alerts**: whenever any component has a newer version on the active channel, the UI displays a dismissible top notification banner with an **`Open Updates`** shortcut, alongside update-count badges on `Settings` and `Components & Core` in the sidebar.

## Network, IPv6, Flash Wear Protection, and Advanced Settings

Under `Settings -> Network & TUN`, you configure core packet interception and system resilience parameters:

![Network, TUN, TProxy, and IPv6 Leak Guard Settings](../images/en/18-settings-network-advanced.webp)

### Core Subsystems

- **Traffic Interception Mode (`proxy_mode`)**:
  - `tproxy` (*default on OpenWrt*): transparent `nftables` (`inet TachyonTable`) or Entware `iptables`/`ipset` redirection; **`selective_tproxy`** intercepts only FakeIP, Tailscale CGNAT, and explicit subnets while keeping direct traffic on Hardware/Software Flow Offloading.
  - **`ebpf` (Selective eBPF / eBPF TC `bpf_sk_assign`)**: TC-hook interception with interface selection (`ebpf_interfaces`), auto-fallback to `tproxy` (`ebpf_auto_fallback_tproxy`), DSCP marking (`ebpf_dscp_*`), and live counters.
  - `tun`: dedicated L3 TUN device (`tun0`, `mixed` stack, `tun_mtu` `1400` in UI / `9000` in legacy profiles, `tun_auto_route`, `tun_gso`, `tun_endpoint_independent_nat`, `tun_udp_timeout = 5m`, optional `tun_kill_switch`). Automatically selected on Entware when `xt_TPROXY` is absent.
  - `socks`: local SOCKS/HTTP proxy mode without system-wide interception.
- **IPv6 Mode (`ipv6_mode`) and `Leak Guard` (`ipv6_leak_guard`)**:
  - `off` (`IPv4 Only`) — IPv4-only on LAN clients.
  - `auto` (*recommended*) — enables Dual-Stack when WAN6 is healthy and drops unprotected WAN/LAN IPv6 traffic otherwise.
  - `dual_stack` / `tunnel_over_v4` (`Over IPv4 Tunnel`) — enforces native Dual-Stack or IPv6-over-IPv4 proxy encapsulation.
- **WebRTC Protection (`webrtc_leak_protect`)** and **Memory Limit (`memory_limit_mb`)**: prevents STUN/TURN peer IP leaks and bounds `tachyon-core` memory usage.
- **Watchdog (`enable_watchdog`), Self-Heal (`self_heal_mode`), and Smart Detect (`smart_detect`)**: monitors `tachyon-core` and firewall rules with automated recovery modes (`observe` / `safe_auto` / `full_auto`), and tracks domains experiencing repeated connection failures (`default` / `plus`).
- **Routing Profiles (`WAN Failover` / `mwan3` / Whitelist Mode)** *(full release `2.0.3+` / beta `v2.0.3-beta.8+`, core `>= 0.7.5`, `0.7.6` recommended; available in **Full** and **Light**)*: the card under `Settings -> Network` directly below WAN Failover creates one-click scenarios (`+ Backup WAN`, `+ Whitelist Mode`, `+ Custom Scenario`), binds to built-in failover or OpenWrt **`mwan3`** (one-click `/etc/mwan3.user` hook button), and overrides section behavior without duplicating sections — see [Routing Profiles guide](04-routing-sections-balancers.md#routing-profiles-and-per-section-behavior-backup-wan-mwan3-whitelist) and [Practical Scenarios](15-examples-scenarios.md#scenario-6-openwrt-with-mwan3-multi-wan-and-dynamic-scenario-switching).
- **Transactions, Config History, `tachyon.yaml`, and Last Known Good (LKG)**: the primary store is **`tachyon.yaml`** (`schema: tachyon/v1`, with optional `core_overlay_path` / `--overlay`). Changes apply through an 8-phase transaction engine (`COMMIT_LOCK`, serialized `reload_lock`), up to 20 diff revisions stay in `tmpfs` (`/tmp/tachyon/config-history`), the `180s` LKG window (`tachyon.known_good.yaml`) auto-rolls back failing edits, and **`Recovery Bundle`** exports a SHA-256 verified recovery archive.
- **Additional Subsystems**: Full builds include **Tachyon Stream** (`stream_*`), **Tachyon TV** (`tv_skip_*`), and **per-device CAKE QoS** (`qos_cake_diffserv`). See [Settings: Interface, DNS, Network & Services](ui-05-settings-network.md) and [Settings: Components, Updates, AI, Telegram & System](ui-06-settings-system.md) for every field.
- **Built-in NAND Flash Wear Protection (Always Active)**:
  - Runtime telemetry, caches, Flight Recorder, Blackbox dumps, and logs remain strictly on `tmpfs` (`/var/run/tachyon/` and `/tmp/`, or `/tmp/tachyon-rs/` fallback on Entware).
  - Persistent writes to `/etc/tachyon/` (OpenWrt) or `/opt/etc/tachyon/` (Entware) pass through `write_json_if_changed` / `write_file_if_changed_durable`, skipping disk writes when serialized content is byte-identical.
- **Appearance & Standalone Panel Auth**: includes **18 built-in themes** (13 dark + 5 light), custom theme JSON/JSONC editor, auto theme mode (`manual`/`system`/`schedule` `22:00–07:00`), background animation, typography presets (`5` sans, `4` mono, `3` sizes), and standalone panel authentication (`panel_auth_enabled` default `true`, `panel_auth_mode` `luci` on OpenWrt / `custom` on Entware, `86400s` session TTL).

---

[Previous: Telegram Bot and Fleet Management](10-telegram-bot.md) | [Back to Index](README.md) | [Next: Troubleshooting and FAQ](12-troubleshooting-faq.md)
