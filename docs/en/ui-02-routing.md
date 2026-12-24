# Routing: Sections, Nodes, Conditions, and Balancers

[Русский](../ru/ui-02-routing.md) | [Back to Index](README.md)

The **Routing** group consists of 4 layered screens:

1. **Nodes & Sources** (Layer 1 & Layer 2) — where outbound connections come from (sources and server groups).
2. **Traffic Conditions** — who and what traffic matches (domains, `.trs` lists, IPs, devices, ports, protocols).
3. **Balancers** — how to choose the best or fallback node from a pool.
4. **Routing Sections** — final rules binding conditions to an action and outbounds.

> [!TIP]
> For conceptual background and rule priority mechanics, see [Outbound Sources](03-outbounds-protocols.md) and [Sections, Conditions, .trs & Balancers](04-routing-sections-balancers.md). This page documents every screen and form field.

---

## A. Routing -> Routing Sections

![Routing sections list](../images/en/03-sections.webp)

Sections are evaluated strictly **top to bottom** — the first matching rule decides the route (drag rows to reorder).

- **Toolbar**: search, type filters (`all`, `proxy`, `dpi`, etc.), `Quick Setup Wizard`, anti-cheat exclusion preset toggle (`sec_anticheat_bypass`: `gaming_mods_stats`, `faceit`, `epicgames`, `riot`, `cs2_dota2`), and **`+ Add Section`**.
- **Section Row / Card**: `enabled` toggle, condition/source/balancer chips, **`Rules`** (preview compiled rules), **`Clone`**, **`Edit`**, and **`Delete`**.
- **Routing Rule Tracer**: embedded under the list with target input, `Trace`, and `Clear` buttons.

### Available Section Actions (`action`)

| `action` Value | Purpose |
|---|---|
| `connection` *(default)* | Sends traffic to selected sources (`outbound_source_refs`), groups (`outbound_group_refs`), and balancers (`balancer_refs`) |
| `group` | Flat inline `urltest` group composed of other sections (`group_members`) |
| `bypass` | Direct exit over WAN without tunneling |
| `block` | Drops matching traffic |
| `dns` | Dedicated DNS section with its own servers and upstream mode |
| `hosts` | DNS filtering and rewrite section (static `dns_hosts` and blocklist subscriptions) |
| `desync` | Native packet desynchronization inside `tachyon-core` with no external server |
| Direct protocols | Inline protocol configuration inside the section: `awg`, `warp`, `fptn`, `openvpn`, `anytls`, `snell`, `mieru`, `naive`, `masque`, `shadowtls`, `trusttunnel`, `tewfai`, `csqtt`, `wdtt`, `openconnect` |

### Subtab "Settings" (`settings`)

#### Core Fields and Server Selection

| Option Key | Default | Purpose & When to Change |
|---|---|---|
| `enabled` | `'1'` | Enables or disables the section without deleting its rules |
| `hidden` | `'0'` | Hides the section from the Dashboard while keeping it active in routing |
| `label` | — | Display name shown in the UI, monitoring, and Telegram bot |
| `icon_domain` | — | Domain used to fetch `favicon.ico`, or `'svg'` |
| `outbound_source_refs` | `[]` | Sources from `Nodes & Sources` in priority order |
| `outbound_group_refs` | `[]` | Attached Layer 2 server groups (`outbound_group`) |
| `balancer_refs` | `[]` | Attached balancers; clicking `⚙` opens per-section overrides (node filter or `priority` tiers) |
| `section_selection_mode` | `'auto'` | `auto`, `priority_failover` (ordered tiers), or `default` (manual selector) |
| `selector_auto_failover` | `'0'` | Automatically switches away if a manually selected node stops responding |
| `section_health_url` | `https://www.gstatic.com/generate_204` | Health check URL when `section_selection_mode = 'priority_failover'` |

#### Pool Narrowing and Dashboard Server Filter

- **Section Pool Filter (`section_filter_mode`)**: `disabled` (default), `exclude`, `include`, `mixed` using `section_include_prefixes` / `section_exclude_prefixes`, `section_include_countries` / `section_exclude_countries`, and `section_include_regex` / `section_exclude_regex`.
- **Dashboard Visibility Filter (`dashboard_filter_mode`)**: controls which nodes appear inside the section card on the Dashboard (`dashboard_detect_server_country` default `flag_emoji`, `dashboard_hide_na_servers`, `dashboard_include_*`/`dashboard_exclude_*` by country, name, regex, group, protocol, transport, security, and port) with live preview `_dashboard_server_filter_preview`.

#### Special Fields for `group`, `dns`, `hosts`, and `desync`

- **`action = 'group'`**: `group_members`, `interrupt_exist_connections` (`'1'`), `check_interval` (`'3m'`), `tolerance` (`'50'`), `testing_url` (`https://www.gstatic.com/generate_204`), `idle_timeout` (`'30m'`).
- **`action = 'dns'`**: `dns_type` (`udp` / `doh` / `dot` / `doq`), `dns_server`, `dns_upstream_mode` (`parallel` / `sequential` / `fastest`), `dns_use_wan` (`'0'`), `disable_fakeip` (`'0'`), `dns_detour_enabled` (`'0'`) + `dns_detour_section`.
- **`action = 'hosts'`**: `dns_hosts` (static entries), `hosts_list_urls` (blocklist subscriptions), `hosts_list_auto_update` (`'0'`), `hosts_list_update_interval` (`'24h'`).
- **`action = 'desync'`**: `desync_preset` (`'auto'`, `fake_split`, `multi_split`, `tlsrec`, `disorder`, `split`, `fake`, `oob`, `custom`), `desync_mode` (`'fake_split'`), `desync_fooling`, `desync_auto_tune` (`'1'`), `desync_split_pos` (`midsld`), `desync_fake_ttl` (`4`), `desync_fake_sni` (`ya.ru`, `padencap`, `rndsni`), `desync_repeats` (`2`), `desync_split_delay_ms` (`2`), `desync_tlsrec_first` (`'0'`), `desync_seqovl`, `_clienthello_preview`, `desync_syndata`, `desync_wsize`, `desync_ipfrag`, `desync_udplen`, UDP options (`desync_udp_fake` `'1'`, `desync_udp_repeats` `'4'`, `desync_udp_fake_payload` `'0x0001'`, `desync_udp_out_range` `'1-2'`, `desync_udp_keep_socket`, `desync_udp_fake_ttl` `'3'`), `desync_opts`, and `desync_domains_panel`.

#### Network Options and Failure Policy (`fail_policy`)

| Option Key | Default | Purpose |
|---|---|---|
| `interfaces` | — | Pins the section to a specific egress network interface |
| `outbound_detour_enabled` / `outbound_detour_section` | `'0'` | Chained egress: routes the section through another section first |
| `sort_by_latency` | `'0'` | Sorts nodes by measured latency |
| `packet_encoding` | `''` (Auto) | UDP packet encoding: `xudp`, `packetaddr`, or `disabled` |
| `mixed_proxy_enabled` / `mixed_proxy_port` | `'0'` | Local HTTP/SOCKS5 listener for manual clients (plus auth flag, username, password) |
| `resolve_real_ip_for_routing` | `'0'` | Resolves domain to real IP prior to route evaluation |
| `fail_policy` | `'keep'` | Action when all nodes fail: `keep` (wait), `block` (Fail-Closed / kill-switch), `direct` (Fail-Open over WAN) |
| `fail_policy_urls` | `generate_204` | Probe URLs for failure policy |
| `fail_policy_timeout` | `3000` ms | Probe timeout (`500..30000`) |
| `fail_policy_threshold` / `fail_policy_recover_threshold` | `3` / `2` | Consecutive failures to trip / successes to recover |
| `fail_policy_cooldown` | `60` s | Minimum wait between state flips (`0..86400`) |
| `fail_policy_check_direct` | `'1'` | Whether to probe target directly (only for `fail_policy = 'direct'`) |
| `fail_policy_check_interval` / `fail_policy_recover_interval` | `15` s / `60` s | Check intervals in normal and tripped states |
| `fail_policy_expected_status` | `204` | Expected HTTP status code |

### Subtab "Conditions" (`conditions`)

| Group / Key | Default | Purpose |
|---|---|---|
| `condition_refs` | `[]` | Attached rules from `Traffic Conditions` |
| `condition_operator` | `'or'` | Combines selected conditions: `or`, `and`, or `not` |
| `condition_expression` | — | Custom boolean expression with parentheses (e.g. `baned_domains AND my_devices`); previewed in `_condition_logic_preview` |
| `geoip_mode` / `geoip_country` | `exclude` (`include` for `bypass`/`block`) | GeoIP filtering (`exclude`, `include`, `exclude_direct`, `include_all`) by ISO country code |
| `domain` / `user_domains` / `ip_cidr` | — | Inline domains, auto-added domains, and target subnets |
| `community_lists` / `community_subnets` | — | Built-in `tachyon-lists` presets (`.trs`) and subnet inclusion |
| `rule_set` / `_dns_rule_set` | — | Remote or local `.trs` (default), `.srs`, `.json`, `.lst`, `.txt` rule-sets |
| `domain_ip_lists` / `_dns_domain_ip_lists` | — | Plain `.lst` lists |
| `global_rules` | — | Exclusive global rules (removed from other sections) |
| `source_ip_cidr` / `source_macs` | — | Restricts the section to specific LAN devices |
| `fully_routed_ips` | — | Unconditionally routes all traffic from listed client IPs |
| `excluded_ips` / `exclude_subnets` / `excluded_domains` | — | Client, destination subnet, and domain exclusions (`full:`/`domain:`/`keyword:`/`regex:`) |
| `ports` / `dscp` | — | Destination port and DSCP filters |
| `protocol` / `excluded_protocol` | — | Protocol filters (`bittorrent`, `quic`, `stun`, `dns`, `http`, `tls`, `ssh`, `rdp`, `tcp`, `udp`, `icmp`) |
| `source_inbounds` | — | Matches clients connected via selected inbound servers |
| `default_interface_address` / `interface_address` | — | Interface subnets (`eth1=192.168.1.0/24`) |
| `match_all` | `'0'` | Matches all remaining traffic (typically placed last) |
| `routed_dns_enabled` / `routed_dns_use_global` / `routed_dns_type` / `routed_dns_server` | `'0'` | Dedicated DNS servers for this section's domains |
| `server_domain_rules` | — | Pins specific domains to a specific node inside the section |
| `anycast_ip_overrides` | — | `domain=IP` pinning for Anycast services |
| `source_hostnames` / `source_policies` | — | Matches by LAN hostname or **Keenetic** access policy |
| `clash_modes` | — | Activates only in selected global modes (`rule`, `global`, `direct`, or custom) |
| `mode_overrides_json` | — | Scenario overrides widget (Backup WAN / `mwan3` / Allowlist): `inherit`, `section`, `direct`, `disable`, `block` |
| `use_inline_ruleset` / `override_address` / `override_port` / `udp_timeout` | — | Inlines small lists, overrides target address/port, sets UDP timeout |

### Subtabs "Servers" and "Manual setup" (`action = 'awg'`)

Shown only for inline `action = 'awg'` sections:
- **`Servers`**: `_generate_warp` (one-click WARP generator), `_load_awg_conf` (`.conf` import), and `selector_amnezia_configs`.
- **`Manual setup`**: `awg_local_address`, keys (`awg_private_key`, `awg_peer_public_key`, `awg_preshared_key`), endpoint (`awg_server_address`, `awg_server_port`), `awg_mtu` (`1280`), `awg_keepalive` (`25-35`), `awg_version` (`2.0` default, `3.0`, `3.1`), obfuscation fields (`awg_jc`, `awg_jmin`..`awg_itime`, etc.), plus `awg_random_trailers` and `awg_disable_cookies` on `3.1`.

---

## B. Routing -> Nodes & Sources

![Outbound sources and subscriptions pool](../images/en/04-outbounds.webp)

Create reusable connections (**Layer 1: `outbound_source`**), combine them into groups (**Layer 2: `outbound_group`**), and test reachability live.

- **Toolbar**: filters (`all`, `subscription`, `links`, `tunnels`, `dpi`), **`Update All Subscriptions`**, **`Connect via Telegram`** (online DPoP/deep-link via `tachyon://invite/...` and offline `.tachyon-req`/`.tachyon-bundle` exchange with `TP-XXXX-...` fingerprint check), `Quick Setup Wizard`, and **`+ Add Source`**.
- **Card Actions**: `Update` (for `subscription`), `Sync` (for `amnezia_premium`), expandable node inspector, `Clone`, `Edit`, `Delete`.

### Supported Source Types (`source_type`, 26 Types)

| Type | Purpose |
|---|---|
| `subscription` *(default)* | Remote subscription URL (Base64, JSON, YAML, wrapped links) with auto-update and filters |
| `proxy_links` | One share link per line |
| `amnezia_config` | Imports `vpn://` containers and `.conf` files |
| `amnezia_premium` | Native Amnezia Premium client (built-in gateway + RSA + S3 failover, key inspect, location sync) |
| `awg` | Manual AmneziaWG `2.0` / `3.0` / `3.1` configuration |
| `warp` | Cloudflare WARP with manual or generated keys |
| `warp_auto` *(Full)* | Automated WARP endpoint scanner (AWG/MASQUE/WG) with slots and service filters |
| `fptn` | FPTN tunnel by access token |
| `openvpn` | OpenVPN client (`.ovpn`, certificates, `data_ciphers`) |
| `anytls`, `naive`, `mieru`, `snell` | Direct connections for each protocol |
| `masque` | HTTP/3 / HTTP/2 MASQUE tunnel (including JSON multi-import) |
| `openconnect` | OpenConnect / AnyConnect / GlobalProtect / Fortinet / Pulse gateways |
| `shadowtls`, `trusttunnel`, `tewfai` | ShadowTLS wrapper, TrustTunnel, and post-quantum TewFai |
| `csqtt`, `wdtt` | CSQTT / WDTT v3 relay transport with TURN and VK call hashes |
| `mtproto` | MTProto proxy and built-in **Telegram WS Proxy** bridge |
| `tor`, `tailscale` | Built-in Tor client (SOCKS5 `9050`) and outbound Tailscale node |
| `interface` | Direct exit via an existing router interface (`wg0`, `tun0`, `eth1`, etc.) |
| `desync` | Native local packet modifier inside `tachyon-core` |
| `outbound_json` | Raw core outbound JSON object or array |

### Subtab "Source Settings" (`general`)

![Outbound source editor modal](../images/en/05-outbound-modal.webp)

Shared fields: `enabled` (`'1'`), `hidden` (`'0'`), `name`, `source_type`, usage summary `_used_in`, reverse bindings `_target_sections` and `_target_groups`.

Highlights for key source types:

- **`subscription`**: `url`, `merged_subscription_ids`, colored prefix (`prefix_nodes`, `node_prefix`, `node_prefix_bg`, `node_prefix_color`), `subscription_update_enabled` (`'1'`), `subscription_update_interval` (`'1h'`), `subscription_update_jitter` (`''` / `'15%'` / `'25%'` / `'40%'`), `download_via_proxy_enabled` + `download_via_proxy_section`.
- **`amnezia_premium`**: `amnezia_premium_key` (`vpn://...`) + **`Inspect key`** (`/api/outbounds/amnezia-premium/inspect`), `amnezia_premium_protocol` (`auto` / `awg` / `vless` / `all`), optional `_amnezia_premium_overrides` (`amnezia_premium_endpoint`, `amnezia_premium_public_key`), status panel with **`Sync now`** and device rotation (`rotate_device: true`).
- **`warp_auto` (Full)**: `warp_auto_protocol` (`auto` / `awg20` / `awg31` / `masque` / `masque-h2` / `wg`), `warp_auto_count` (`3`, `1..16`), `warp_auto_interval_mins` (`360`), `warp_auto_services`, `warp_auto_match_mode` (`and` / `any`), `warp_auto_resource_tier` (`low` / `standard` / `high`). Slot panel supports scan, cancel, reset, pin/unpin, attach to `urltest` or section, and key-free export.
- **`mtproto` (Telegram WS Proxy)**: when `mtproto_telegram_ws = '1'` (default), configure `mtproto_ws_fallback` (`direct` / `reject`), `mtproto_ws_path` (`/apiws`), and `mtproto_ws_dc_ips` (`2=149.154.167.220, 4=149.154.167.91`); when `'0'`, pick `mtproto_transport` (`intermediate`, `padded_intermediate`, `abridged`, `full`) and secret.
- **`csqtt` & `wdtt`**: modes `csqtt`, `csqtt_v1`, `wg`, `raw`; obfuscation `audio`/`video`/`unified`; `csqtt_hashes` (VK call links/hashes); `csqtt_turn_transport` (`auto`/`tcp`/`udp`/`tcp_tls`/`tls`), `csqtt_turn_server`/`urls`/`username`/`password`; `csqtt_vk_auth_mode` (`vkcalls`, `legacy`, `cookie`, `oneme`, `max`, `yandex`, `telemost`), `csqtt_vk_cookie`, `csqtt_vk_client_ids`; `csqtt_mtu` (`1350`), `csqtt_chunk1`, and WG parameters.
- **`awg`**: `awg_version` (`2.0` / `3.0` / `3.1`), keys, `awg_mtu` (`1408`), `awg_keepalive` (`25`), `awg_jc`/`jmin`/`jmax`, `s1..s4`, `h1..h4`, `i1..i5`, `j1..j3`, `awg_itime`; on `3.0`/`3.1`, `awg_header_protection_key` and `awg_content_padding_addition`; on `3.1`, rekey timers plus `awg_random_trailers` and `awg_disable_cookies`.

### Subtab "Advanced & Subscription Options" (`advanced`)

- **Subscription Headers**: `auto_user_agent` (`'1'`) / custom `user_agent`, `auto_hwid` (`'1'`) / custom `hwid` generator, `custom_device_headers` (`device_os`, `ver_os`, `device_model`, `device_locale`, `app_version`, `accept_language`), `show_dashboard_metadata` (`'1'`).
- **Groups & Node Filters**: `include_urltest_groups`, `hide_urltest_group_outbounds`, `urltest_idle_timeout` (`30m`), `hide_detour_outbounds` (`'1'`), `subscription_filter_include_keywords` / `exclude_keywords`, and protocol filters **`include_protocols` / `exclude_protocols`** (`vless`, `vmess`, `trojan`, `shadowsocks`, `hysteria2`, `tuic`, `wireguard`, `amneziawg`, `anytls`, `naive`, `socks`, `http`).
- **TLS Fragmentation**: `tls_fragment_mode` (`tls_record`, `tls_fragment`, `tcp_fragment`), `tcp_fragment_length` (`20-60`), `tcp_fragment_delay` (`0-2ms`).
- **`warp_auto` Filters**: `warp_auto_scanner`, `warp_auto_conservative`, `warp_auto_replace_degraded`, colo/country filters, `warp_auto_min_data_kb` (`64`), `youtube`/`discord`/`telegram`/`custom_url` checks, and MASQUE SNI / AWG 3.1 overrides.
- **Shared Network Fields (all types)**: `outbound_detour_enabled` / `outbound_detour_section` (cycle-safe), `bind_interface`, `server_interfaces` (`ServerName=interface` for `subscription` and `proxy_links`).

### Server Groups (Layer 2) and Live Connectivity Prober

At the bottom of the screen:
- **Reusable Outbound Server Groups (`outbound_group`)** — curated node subsets with ordering, `Copy link`, `Clone`, `Edit`, `Delete`, and `+ Add Outbound Group`.
- **LIVE CONNECTIVITY PROBER** — manual URL probe across all servers, a source (`src:<id>`), a group (`<gid>`), or a balancer (`bal:<id>`), showing status and RTT.

---

## C. Routing -> Traffic Conditions

![Traffic conditions view](../images/en/06-conditions.webp)

Conditions are defined once and reused across sections. Below the list sits a **two-mode tracer** (`presence` lists every section referencing the domain/IP; `exact` simulates which section matches for a given `source_ip`, `source_mac`, and `port`).

### Subtab "General & Logic" (`general`)

- `enabled` (`'1'`), `name`, `condition_type` (`atomic` default for direct criteria, or `composite` to combine other conditions).
- `_used_in` and `_target_sections` — reverse binding to routing sections.
- For `composite`: `operator` (`and`, `or`, `not`), `members` (cycle-safe), `expression` (boolean expression with parentheses and `AND`/`OR`/`NOT`).
- `invert` (`'0'`) — negates the result (`NOT`).

### Subtab "Domains & Lists" (`domains`, `atomic` only)

- `community_lists` — built-in `tachyon-lists` presets (`.trs`), `community_subnets` (`'1'`).
- `rule_set` — remote or local `.trs` (default), `.srs`, `.json` (domains only).
- `rule_set_with_subnets` — external rule-sets including subnets.
- `domain_ip_lists` — plain `.lst` / `.txt` lists.
- `domain` — unified editor accepting `full:`, `domain:`, `keyword:`, `regex:` prefixes with live syntax and duplicate highlighting.
- `user_domains` — auto-collected domains.

### Subtab "Devices, IPs & Ports" (`network`, `atomic` only)

- `ip_cidr`, `fully_routed_ips`, `excluded_ips`, `exclude_subnets`.
- `source_ip_cidr`, `source_macs`, `source_policies` (**Keenetic** access policies), `source_hostnames`, `source_inbounds`.
- `ports`, `protocol` / `excluded_protocol` (`bittorrent`, `quic`, `stun`, `dns`, `http`, `tls`, `ssh`, `rdp`, `tcp`, `udp`, `icmp`), `dscp`.
- `geoip_mode` (`include`, `exclude`, `exclude_direct`, `include_all`) and `geoip_country`.
- `clash_modes`, `use_inline_ruleset`, `override_address`, `override_port`, `udp_timeout`, `time_window` (`[days] HH:MM-HH:MM [tz]`).

---

## D. Routing -> Balancers

![Balancers view](../images/en/07-balancers.webp)

Filters: `all`, `urltest`, `pool`, `priority`. With `switch-history` enabled, the **`Switch History`** button opens the core decision log filterable by group and reason (`initial`, `failover`, `recovery`, `faster_same_tier`, `active_ineligible`, `higher_priority_eligible`, `manual_restore`, `desync_degradation`), trigger, latency, and quarantine state.

### Types and All 12 Balancing Modes

1. **`balancer_type = 'urltest'`** (11 `mode` values):
   - `least_test` *(default)* — lowest RTT.
   - `stability` — EWMA + RFC 3550 jitter + loss penalty.
   - `sticky` — Rendezvous HRW affinity (`sticky_hash`: `source_ip`, `domain`, `dest_ip`, `dest_port`, `process`).
   - `least_load` — minimizes `active connections × RTT`.
   - `weighted` — smooth weighted round-robin (`1/RTT²`).
   - `passive` — passive circuit breaker with early-abort quarantine.
   - `hedged` — parallel backup request on slow start (Happy Eyeballs).
   - `throughput` — decaying active bandwidth preference.
   - `quota` — balances traffic quota (`quota_mib`, e.g. `10240`).
   - `round_robin` — rotates across a pool (`balancer_pool`, e.g. `4`).
   - `failover` — pins the current node until failure.
2. **`balancer_type = 'priority'`** (12th mode): ordered failover tiers (`outbound_group_levels`) built from groups, sources, individual nodes, nested `urltest`, or `direct`.

### Probes, Timers, and Quarantine

| Option Key | Default | Purpose |
|---|---|---|
| `testing_url` / `testing_urls` (`urltest`) & `health_url` / `health_urls` (`priority`) | `https://www.gstatic.com/generate_204` | Health and latency probe URLs |
| `multi_url_strategy` | `'worst_case'` | Multi-URL aggregation: `worst_case` (max RTT), `best_case` (min RTT), `best_case_target` (all URLs must pass, RTT from URL #1), `average` |
| `expected_status_by_url` | — | Expected HTTP codes per URL (`https://sentry.io=200,302`) |
| `check_interval` / `check_interval_jitter` | `'3m'` / `''` | Background `urltest` probe interval and jitter (`15%`, `25%`, `40%`) |
| `urltest_active_check_interval` | Off | Live probe interval for the active node only (e.g. `10s`) |
| `tolerance` / `idle_timeout` | `'50'` ms / `'30m'` | Minimum RTT delta before switching and idle pause |
| `active_check_interval` / `check_timeout` / `recovery_check_interval` (`priority`) | `'15s'` / `'3s'` / `'30s'` | Active tier interval, probe timeout, and higher-tier recovery interval |
| `pick_fastest` / `switch_to_faster_same_priority` / `fastest_check_interval` (`priority`) | `'1'` / `'0'` / `'3m'` | Pick fastest node in tier and switch to faster peers within the same tier |
| `passive_check` | `'1'` | Feed real traffic errors into health state |
| `early_abort` / `early_abort_threshold` / `early_abort_quarantine` | Auto / `6` / `300s` | Early quarantine for failing nodes |
| `interrupt_exist_connections` | `'1'` (`'0'` default for pool modes) | Drop active flows when switching nodes |

### Per-Section Overrides and Live Testing

- Clicking **`⚙`** on an attached balancer inside a section opens overrides: node filters for `urltest` (prefixes, countries, names, regex, protocols/transports/ports) or `override_priority_levels` for `priority` with a reset button.
- **Live checks** run inside the node info modal on the **Dashboard** (with multi-URL probing and auto-refresh timer) and inside **Live Connectivity Prober** on `Nodes & Sources` (target `bal:<id>`).

---

[Previous: Dashboard and Interface Shell](ui-01-dashboard.md) | [Back to Index](README.md) | [Next: Clients, Controls & Inbound Servers](ui-03-clients-servers.md)
