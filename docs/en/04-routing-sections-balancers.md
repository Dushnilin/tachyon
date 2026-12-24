# Routing Sections, Conditions, .trs Lists, and Balancers

[Русский](../ru/04-routing-sections-balancers.md) | [Back to Index](README.md)

Routing in Tachyon 2.0 is built around four cleanly decoupled layers:

```text
Traffic Conditions (What?) ──▶ Routing Section (Priority + Action) ──▶ Balancer (Node Selection?) ──▶ Outbound Pool (Where?)
```

Decoupling these layers lets you swap upstream servers or selection policies without rewriting domain rules, and reuse domain sets across different exit pipelines.

## Routing Sections and Evaluation Order

![Routing Sections Pipeline and Priority Order](../images/en/03-sections.webp)

Connections are evaluated strictly **from top to bottom (`#1 -> #N`)**. The **first** enabled section whose conditions match handles the traffic. Reorder sections via drag-and-drop handles or the `↑` / `↓` priority arrows. If a section fails `tachyon-core` validation or startup, it is automatically isolated into quarantine (`quarantined_sections`) so remaining sections continue operating.

### Section Actions (`action` / `connection_type`)

| Action | Behavior |
|---|---|
| `connection` | Default UI action (legacy alias `proxy`): forwards matched traffic through the assigned outbound source or balancer |
| `group` | Composite policy combining multiple child sections via `group_members` into a flat URLTest group |
| `desync` | Processes matched traffic via native `tachyon-core` packet desynchronization without a remote proxy server |
| `bypass` | Sends traffic directly out the WAN interface or a specified interface (legacy alias `direct`) |
| `block` | Drops matched connections (telemetry, unwanted ports, ad filtering) |
| `dns` | Dedicated rule routing matched DNS queries to specific upstream resolvers (`dns_use_wan`, `disable_fakeip`) |
| `hosts` | Local Hosts records and DNS ad-blocking list section (`dns_hosts`, `hosts_list_urls`) |
| Inline Protocols | Direct per-section transport configuration without a separate pool entry: `awg`, `warp`, `masque`, `naive`, `openvpn`, `anytls`, `snell`, `mieru`, `sudoku`, `openconnect`, `shadowtls`, `trusttunnel`, `tewfai`, `csqtt`, `wdtt`, `fptn` |

Additional per-section controls include `priority_level` (tiered priority ordering inside a section/group), `anycast_ip_overrides` (domain-to-IP pinning via local hosts DNS, e.g., for voice relays), `packet_encoding` (`xudp` / `packetaddr` / `disabled`), `disable_fakeip`, `outbound_detour_enabled` / `outbound_detour_section`, per-section local proxy (`mixed_proxy_enabled` / `mixed_proxy_port`), `resolve_real_ip_for_routing`, `ipv6_support` (`auto`/`true`/`false`), and per-section node filtering (`section_filter_mode`).

Global network settings also provide:
- **Selective TProxy (`selective_tproxy`)**: intercepts only FakeIP ranges, Tailscale CGNAT, and explicit subnets into TProxy, keeping direct WAN flows on kernel forwarding with Hardware/Software Flow Offloading (`10-tachyon-offload.nft`).
- **Selective eBPF (`proxy_mode = "ebpf"`)**: alternative **eBPF TC (`bpf_sk_assign`)** interception with explicit interfaces (`ebpf_interfaces`), automatic fallback to `tproxy` if kernel support is missing (`ebpf_auto_fallback_tproxy`), DSCP marking (`ebpf_dscp_enabled`, `ebpf_default_dscp`, `ebpf_dscp_rules`), `ebpf-in` bridges, `non-cidr` IP range support from `.trs`, and live counters (`/api/ebpf/status`, `/api/ebpf/stats`).
- **QUIC Control (`disable_quic`)**: `off`, `tunneled` (proxied traffic only), or `all` (rejects any UDP/443).
- **Temporary Overrides (`temp_overrides`)**: temporarily switch a section to another node or direct egress from the Dashboard or `/api/routing/temp-overrides` without editing permanent rules.

### Section Failure Policy (`fail_policy`) and Kill-Switch

Critical routing sections use **`fail_policy`** to control behavior when upstream nodes fail health probes:

- **`keep`** — keeps current routing behavior without forced blocking.
- **`block` (Fail-Closed / Kill-Switch)** — drops all traffic matched by the section while its upstream nodes are unhealthy.
- **`direct` (Fail-Open)** — temporarily falls back to direct WAN egress while nodes are unreachable.

Probing is tuned with `fail_policy_urls`, `fail_policy_timeout`, `fail_policy_threshold`, `fail_policy_recover_threshold`, `fail_policy_cooldown`, `fail_policy_check_direct`, `fail_policy_check_interval`, `fail_policy_recover_interval`, and `fail_policy_expected_status`. A global `tun_kill_switch` option is available in Settings for TUN mode.

## Traffic Conditions and Rule-Set Formats

Under `Routing -> Traffic Conditions`, you define reusable traffic matchers shared by one or more sections.

![Traffic Conditions Editor](../images/en/06-conditions.webp)

### Atomic and Composite Conditions

- **Atomic condition (`atomic`)**: supports domain prefixes (`full:`, `domain:`, `keyword:`, `regex:` / `domain_regex:`, `//` comments), remote/local domain and subnet lists (`remote_domain_lists`, `remote_subnet_lists`, `domain_ip_lists`, `rule_set`, `rule_set_with_subnets`, `community_subnets`), exclusions (`exclude_domains`, `exclude_subnets`, `excluded_ips`, `exclude_ports`, `excluded_protocol`), `source_macs`, **`source_policies` (Keenetic access policies)**, `source_inbounds` (traffic arriving on inbound servers), `fully_routed_ips`, `source_ports`, `dscp`, `time_window` (e.g. `Mon-Fri 22:00-07:00`), `geoip_mode` (`include`, `exclude`, `exclude_direct`, `include_all`), `geosite_codes`, `asn_list`, and source LAN devices or family profiles. The blocklist catalog also includes **`ads_hagezi_ultimate`** (Hagezi Multi ULTIMATE, recommended with ≥ 256 MiB RAM).
- **Composite Conditions & Boolean Expressions**: supports `all` (`AND`), `any` (`OR`), `not`, and `composite` modes with `invert` and free-form **`expression`** evaluation (e.g., `(a AND b) AND NOT c` with cycle detection).
- **Smart Community List Picker**: searchable checkbox picker (`searchableCheckboxMultiSelect`) highlighting superset overlaps (such as `russia_inside`, `ai_all`, `games_all`, `ru_domains`) and recommended route tags.

Before saving or deploying changes, test any domain, IP, port, or source client with the built-in two-mode **Rule Tracer** to inspect exact condition matching and pipeline order.

### Native `.trs` Rule-Set Standard

By default, Tachyon 2.0 resolves all built-in and preset rule sets in its native compact binary **`.trs`** format:

```text
https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/<name>.trs
```

> [!IMPORTANT]
> `.trs` is the standard default format across presets, UI controls, the Quick Connection Wizard, and list updaters. `.srs` is retained strictly as a compatibility fallback for third-party user-supplied URLs and files.

Update frequency and mirror settings live under `Settings -> Updates & Downloads`. Lists can be fetched via a proxy section (`download_lists_via_proxy` + `download_lists_via_proxy_section`, local port `4535`), with automatic fallback across `github_mirror`, direct `raw.githubusercontent.com`, `cdn.jsdelivr.net`, and GitHub Releases. Flash wear protection (`write_file_if_changed_durable()`) skips writes under `/etc/tachyon/rulesets` (or `/opt/etc/tachyon/rulesets`) when the downloaded `.trs` payload matches the on-disk copy byte-for-byte, while runtime caches reside in `/tmp/tachyon-core/rulesets` (`tmpfs`).

## Balancers (Base Types and 12 Selection Modes)

Under `Routing -> Balancers`, you define reusable selection and failover policies decoupled from specific server pools.

![Balancers and Failover Policies](../images/en/07-balancers.webp)

### Base Types and Selection Modes

In the Web UI, balancers provide **2 base types**: **`urltest`** (11 dynamic peer selection modes) and **`priority`** (ordered multi-tier failover — 1 mode), totaling **12 modes** (manual **`selector`** pinning is performed directly on section cards or the Dashboard and compiled by the backend):

| Mode (`mode`) | Base Type | Selection Logic and Best Use Case |
|---|---|---|
| `least_test` (`urltest`) | URLTest | Picks the node with lowest probe RTT within the `tolerance` threshold (ms) |
| `stability` | URLTest | Scores nodes using **EWMA latency**, **jitter**, and **packet loss penalty**, avoiding unstable routes with occasional fast pings |
| `sticky` | URLTest | Pins flows consistently via Rendezvous (HRW) hashing by **`sticky_hash`**: `source_ip`, `domain` (normalized to `eTLD+1`), `dest_ip`, `dest_port`, `process`, combinations (e.g., `src_dst`), or `none` |
| `least_load` | URLTest | Routes new streams to the healthy node carrying the fewest active concurrent connections |
| `weighted` | URLTest | Distributes streams proportionally to `1 / RTT²`, favoring faster servers while still utilizing backup capacity |
| `passive` | URLTest | Passive health telemetry: temporarily quarantines nodes that stall or drop connections early (`< 64 KiB` in `< 3 s`) |
| `hedged` | URLTest | Speculative connection racing: opens a backup handshake in parallel if the primary handshake stalls |
| `throughput` | URLTest | Ranks candidates by observed real data transfer throughput |
| `quota` | URLTest | Tracks transferred volume against `quota_mib` per node and rotates before caps are exhausted |
| `round_robin` | URLTest | Cycles sequentially across healthy nodes |
| `failover` | URLTest | Strict primary-to-backup failover chain with configurable failure threshold and recovery probe interval |
| `priority` | Priority | Evaluates ordered outbound tier groups: stays on the highest healthy tier (`health_url`) and fails over downward only when the tier fails |

### Key Balancer Settings

- **`testing_url` / `testing_urls` (or `health_url` / `health_urls`)**: single or multi-URL probe targets (such as `https://cp.cloudflare.com/generate_204` or `https://www.gstatic.com/generate_204`), per-URL expected status codes (`expected_status_by_url`, e.g. `https://sentry.io=200,302`), and **`multi_url_strategy`** (`worst_case`, `best_case`, `best_case_target`, `average`).
- **`check_interval`, `check_interval_jitter`, and `tolerance`**: probe cadence, randomized jitter (`15%`, `25%`, `40%`), **active-node-only live probing** (`urltest_active_check_interval` / `active_check_interval` in the Dashboard modal without polling the entire pool), and hysteresis window (ms).
- **Nested `urltest` inside `priority` and `tiers`**: `priority` tiers can nest `urltest` groups; `urltest` also supports `tiers` and protocol filters (`include_protocols` / `exclude_protocols`).
- See [Routing: Sections, Nodes, Conditions & Balancers](ui-02-routing.md) for every field in these screens.
- **`balancer_pool`**: caps the active pool to the top N healthy nodes (`sticky`, `round_robin`, `least_load`, `weighted`, `hedged`, `throughput`, `quota`).
- **`idle_timeout` and `interrupt_exist_connections`**: reduces background probe frequency when idle and controls whether switching terminates active streams.
- **Priority Timings**: `pick_fastest`, `switch_to_faster_same_priority`, `active_check_interval`, `check_timeout`, `recovery_check_interval`, `fastest_check_interval`, plus **`fallback_section`** when all tiers fail.
- **Node Filtering**: in the Web UI, country/substring/regex filtering is configured on the **Routing Section** (legacy `BalancerConfig` filter fields remain supported in the backend).
  - **How include filters combine**: within one category (for example several countries) any match is enough, while different categories — country, substring/`regex`, prefix — are combined with **AND**: `include_country_flags: [RU]` together with `include_regex: [Shadow WL]` yields only RU nodes carrying that prefix. Exclusions (`exclude_*`) work the other way around: a single match drops the node.
- **Switch History**: inspect past failover and node-selection events via **`Switch History`**.

---

## Routing Profiles and Per-Section Behavior (Backup WAN / `mwan3` / Whitelist)

!!! info "Version & Edition Compatibility"
    - **Minimum full Tachyon release:** **`2.0.3`** and newer (in the beta channel starting from **`v2.0.3-beta.8`**).
    - **Required `tachyon-core`:** **`>= 0.7.5`**, recommended full release **`0.7.6`** (beta channel **`v0.7.6-beta.4+`**).
    - **Editions:** supported in both **`Tachyon Full`** and **`Tachyon Light`** (`Light` includes the Web UI, `mwan3`, WAN Failover, CLI, and REST API; only the Telegram bot is excluded).

Routing profiles let you automatically or manually change outbound sections, nodes, DNS rules, and even the global routing strategy (`split` <-> `full_tunnel` for whitelist networks) during uplink switches (**WAN Failover**, OpenWrt **`mwan3`**, or interface change) **without duplicating sections**.

### Quick Setup in 3 Steps

1. **Create a scenario under `Settings -> Network -> Routing Profiles`:**
   - The card is always visible — even when built-in WAN Failover is disabled (for example, when `mwan3` manages routes).
   - If **`mwan3`** is detected on the router, a status banner and a one-click **`Connect mwan3 hook`** button appear (safely manages `# TACHYON-MWAN3-HOOK-BEGIN/END` inside `/etc/mwan3.user` without touching user rules).
   - Click **`+ Backup WAN`**, **`+ Whitelist Mode`**, or **`+ Custom Scenario`** and pick:
     - **Trigger:** `Manual only`, `On backup WAN`, `On primary WAN`, or `By WAN interface` (e.g., `wanb, wwan0`);
     - **Strategy:** `Standard (instant, 0 ms)` or `Full tunnel (Whitelist)` (`full_tunnel`) with a default tunnel section;
     - **Session handling:** whether to drop stale existing connections (`Affected sections` by default, `All`, or `None`).
2. **Choose how each section reacts (`Sections -> [Section] -> Conditions -> Scenario Overrides`):**
   - Pick one action per scenario without duplicating rule lists:
     - `As usual (default)`;
     - `Redirect to another section` (for example, route traffic through a backup transport section);
     - `Direct (bypass)` (automatically updates both `route.rules` and FakeIP/RealIP `dns.rules`);
     - `Disable in this scenario` (for example, disable a `Desync` section on a backup LTE link);
     - `Block`.
3. **Switch profiles from anywhere:**
   - **Dashboard:** the core mode/profile selector (`Auto` showing the trigger reason such as `mwan3: wanb`, `Primary`, and configured scenarios).
   - **Telegram bot** *(Full)*: `/profile` command or the **`Routing Profiles`** button in the main menu, plus automatic switch notifications.
   - **CLI / REST API:** `tachyon profile list|set <slug|auto>` and `/api/routing-profiles*` endpoints.

### Two-Tier Switching Architecture

| Tier | Triggered When | Speed | Mechanics |
|---|---|---|---|
| **Tier A (Instant)** | Profile changes per-section targets, redirects, `Direct`/`Block`, or disables sections | **0 ms**, zero core restart | Sends `PATCH /configs {"mode": "<slug>"}`; matching `route.rules` and `dns.rules` (FakeIP / `dns-remote`) are pre-scoped in one compiled config so unrelated streams stay open |
| **Tier B (Deep Reload)** | Profile changes `routing_strategy` (`split` <-> `full_tunnel`) or `default_tunnel_section` | ~0.5–1.5 s | Performs atomic core config + `nftables` rebuild (`selective_tproxy` <-> full tunnel capture) with flap-protection cooldowns |

---

[Previous: Outbound Sources and Protocols](03-outbounds-protocols.md) | [Back to Index](README.md) | [Next: DNS, FakeIP, Hosts, and AdGuard Home](05-dns-hosts-adguard.md)
