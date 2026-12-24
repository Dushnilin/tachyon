# Practical Scenarios

This guide collects practical Tachyon 2.0 (`tachyon.yaml`) setups: memory-constrained **Light** routers, **Full** home gateways, **Entware**, `Outbound Desync`, `mwan3`, `Selective eBPF + CAKE QoS`, and `Amnezia Premium + Tachyon Stream`.

---

## Scenario 1: Budget OpenWrt Router (64–128 MiB RAM) on Tachyon Light

Ideal for `MT7621` (`mipsel`), `IPQ40xx` (`armv7`), `armv6`, and entry boards with 16–32 MiB Flash and no hardware AES acceleration.

### 1. Install Tachyon Light

```sh
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --light
```

### 2. Recommended RAM & Flash Tuning

- **Dashboard → Eco Mode (`lite_mode`)**: lowers core CPU priority (`nice 15`), enables `ct mark Short-Circuit + connlimit`, and puts background probes into hibernation under load.
- **Cipher selection**: prefer `chacha20-poly1305` (or `2022-blake3-chacha20-poly1305`) over AES-GCM when the router CPU lacks AES hardware instructions.
- **Rule sets**: stick to native `.trs` lists from `tachyon-lists`—they are `mmap`-backed and avoid heap spikes.
- **Traffic interception**: keep `TProxy` with `selective_tproxy: true` so direct WAN flows stay in the kernel fast path.
- **Flash protection**: leave `component_backup_enabled: false` (default) and move large subscription caches to external storage if needed.

### 3. Verify After Setup

```sh
tachyon edition status
tachyon doctor
```

---

## Scenario 2: Main OpenWrt Home Gateway (256–512+ MiB RAM) on Tachyon Full

Designed for `Filogic 820/830`, `NanoPi R4S/R5S`, `x86_64` mini-PCs, and higher-tier gateways.

### 1. Install Full Edition

```sh
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y
```

### 2. Recommended Routing Section Order

| Order | Section | Action | Purpose |
|---|---|---|---|
| 1 | `lan_direct` | `Direct` | Local services, domestic banking/government `.trs` lists, private subnets |
| 2 | `media_proxy` | `Proxy` (`stability` or `least_test` balancer) | Selected `.trs` categories and external services routed via subscription pool |
| 3 | `fallback_default` | `Direct` | Remaining traffic flows directly with zero added latency |

### 3. DNS, Inbound Hosting, and Automation

1. Under **DNS**, enable `DoH` or `DoT` with Bootstrap fallback and `FakeIP` (`198.18.0.0/15`)—built-in NCSI exclusions keep OS connectivity probes working cleanly.
2. Under **Inbound Servers** (Full edition), host a `VLESS REALITY` or `AmneziaWG` endpoint and share client credentials via QR code or `/sub/:token`.
3. Enable the **Telegram Bot** (`admin_ids` + quiet hours) for Watchdog alerts and remote node switching.

---

## Scenario 3: Entware Router (Keenetic, Asuswrt-Merlin, Padavan)

On Entware devices, Tachyon installs under `/opt` and manages `iptables` + `ipset`.

### 1. Storage Check & Installation

Ensure `/opt` is mounted on a POSIX filesystem (`ext2`/`ext3`/`ext4` without `noexec`) with at least 25 MiB free:

```sh
# Full edition:
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --platform entware --root /opt

# Compact Light edition:
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --platform entware --root /opt --light
```

### 2. DNS Mode & Keenetic Integration

- **`entware_dns_mode`**: defaults to `redirect` on port `1053` to coexist safely with the stock firmware DNS proxy. Use `override` on port `53` only if port `53` is dedicated to Tachyon.
- **Missing `xt_TPROXY`**: the installer automatically switches `proxy_mode` to `tun`.
- **Keenetic PPE / hardware offloading**: run `tachyon doctor` to verify NDM hook integration (`/opt/etc/ndm/netfilter.d/100-tachyon.sh`) and detect offloading conflicts.

---

## Scenario 4: Native Outbound Desync + Proxy Failover (`fail_policy`)

Useful when you want interactive and media traffic to go direct with L4 packet shaping (zero tunnel hop) while keeping a proxy tunnel as an automatic fallback.

### Configuration Flow

1. In **Outbound Sources**, create a `desync` source:
   - Choose `adaptive` (`auto_tune: true`) or a specific preset (`fake_disorder`, `tlsrec`, `multi_split`).
   - For voice/UDP apps, enable `Discord Desync (TCP + UDP)` or `gt1`–`gt4`.
2. Add your proxy outbound (`VLESS`, `Hysteria2`, `AnyTLS`, `AmneziaWG`).
3. Combine both inside a **`priority` balancer** (or configure `fail_policy` on the section):
   - **Tier 1**: `desync` (tried first with direct WAN latency).
   - **Tier 2**: `proxy` (takes over automatically if Tier 1 fails).
4. Inspect live path selection for any target domain:

```sh
tachyon explain example.com 192.168.1.100
```

---

## Scenario 5: Per-Device Routing Policies on the LAN

Tachyon lets you isolate routing behavior per client device without complex VLAN topologies.

### 1. Label Devices in the LAN Registry

Open **Devices**, assign readable names (`Gaming-PC`, `Apple-TV`, `Work-Laptop`) to static DHCP leases, and use **Wake-on-LAN** (`POST /tachyon/wol` or the UI card action) when needed.

### 2. Apply Targeted Sections

| Device | Condition | Section / Action | Result |
|---|---|---|---|
| `Gaming-PC` | Source IP/MAC of gaming PC | `Direct` (top priority) | Lowest ping; game traffic bypasses tunnels and preserves native NAT |
| `Apple-TV` | Source IP/MAC of media box | `Proxy` | Streaming apps route through the chosen region automatically |
| Guest devices *(Full)* | Guest mode (`guest_mode`) | Isolated + bandwidth quota | Guests stay isolated from LAN resources without saturating WAN |

### 3. Dry-Run Rule Evaluation

Simulate how any client IP, destination, port, and protocol are matched before applying changes:

```sh
tachyon route_explain 192.168.1.50 api.example.com 443 tcp
```

---

## Scenario 6: OpenWrt with `mwan3` Multi-WAN and Dynamic Scenario Switching

> **Minimum versions for automatic `mwan3` profile switching:** full release **`Tachyon 2.0.3+`** (beta **`v2.0.3-beta.8+`**), **`tachyon-core >= 0.7.5`** (recommended **`0.7.6`** / **`v0.7.6-beta.4+`**). Supported in **Full** and **Light**.

When running `mwan3` (for example, wired primary `wan` + cellular backup `wanb`), `tachyon-core` defaults to `auto_detect_interface = true`, which binds core and DNS egress sockets directly to the default interface in table `main` and bypasses `mwan3` policy routing during upstream outages.

1. Open **Settings -> Network & Routing** and enable **`mwan3 Compatibility (Multi-WAN)`** (`mwan3_compat = 1`) so `tachyon compile_config` emits `"auto_detect_interface": false`. Leave Tachyon's built-in WAN Failover **disabled** so `mwan3` retains sole control over default-route metrics.
2. In the **`Routing Profiles`** card right below:
   - Click **`Connect mwan3 hook`** so `/etc/mwan3.user` notifies Tachyon immediately on `wan -> wanb` transitions (backed up by a 15-second status poll).
   - Click **`+ Backup WAN`** (`On backup WAN` trigger, or `By WAN interface` with `wanb, wwan0`).
3. Open your routing sections (**Sections -> Conditions -> Scenario Overrides**):
   - Redirect your primary proxy section (`Redirect to another section`) to your backup node/transport section, and set `Disable in this scenario` or `Direct` on sections that should not run on the backup link.
4. Ensure `/etc/config/mwan3` policy rules include router-originated traffic (`local_source`).

To refresh `.trs` rule-set lists manually after switching WAN links, run `tachyon update-lists`.

---

## Scenario 7: Allowlist / Whitelist Mode (`full_tunnel`) on Backup or Restricted Uplinks

> **Minimum versions:** full release **`Tachyon 2.0.3+`** (beta **`v2.0.3-beta.8+`**), **`tachyon-core >= 0.7.5`** (recommended **`0.7.6`** / **`v0.7.6-beta.4+`**), **Full** and **Light** editions.

When a backup or mobile uplink restricts connectivity and domain split-lists are no longer sufficient, you can switch the router with one click so all traffic goes through a dedicated VPN tunnel except explicit direct exceptions:

1. Create a backup VPN section using a resilient transport, and keep trusted local/banking domains inside your **`Direct / Bypass`** section.
2. Under **Settings -> Network -> Routing Profiles**, click **`+ Whitelist Mode`**:
   - Strategy defaults to **`Full tunnel (Whitelist)`** (`full_tunnel`);
   - Select your backup VPN section as the default tunnel target;
   - Either keep **`Manual only`** or bind it to an interface (`wwan0`) via **`By WAN interface`**.
3. Inside sections that should be turned off during whitelist mode (such as `Desync`), set Scenario Override to **`Disable in this scenario`** (keep `Direct` sections as `As usual`).
4. Toggle between **`Auto` / `Primary` / `Whitelist Mode`** with one click on the **Dashboard**, via `/profile` in Telegram *(Full)*, or with `tachyon profile set whitelist`.

## Scenario 8: Selective eBPF + Per-device CAKE QoS (OpenWrt)

On OpenWrt kernels with eBPF TC (`bpf_sk_assign`) and SQM/CAKE installed, you can reduce `nftables` overhead while keeping interactive traffic responsive under load:

1. Open **`Settings -> Network & TUN`**:
   - Set `proxy_mode = "ebpf"` and keep **`ebpf_auto_fallback_tproxy`** enabled (falls back to `tproxy` automatically if the kernel lacks TC support).
   - Enable **`ebpf_stats_enabled`** for live counters under `/api/ebpf/stats` and **`ebpf_dscp_enabled`** for direct DSCP marking.
   - Enable **`smart_queue`** and **`qos_cake_diffserv`** (`diffserv4` instead of `besteffort`), and set **`qos_inbound_limit_kbps`** to your real link rate.
2. Open **`Analytics -> Live Monitoring`**, click **`Trace / QoS`** on your gaming PC or console, and apply **`Gaming`** (or timed **`Boost 30m`**).
3. Verify eBPF status:

```sh
curl -fsS -H "Authorization: Bearer YOUR_AGENT_TOKEN" http://192.168.1.1:1680/api/ebpf/status
```

---

## Scenario 9: Amnezia Premium, Telegram Enrollment, and Tachyon Stream (Full)

1. **Amnezia Premium**: open **`Routing -> Nodes & Sources`**, click **`+ Add Source`**, choose `amnezia_premium`, paste your `vpn://...` key, click **`Inspect key`**, select protocol (`auto`, `awg`, `vless`, `all`), and click **`Sync`** (locations sync automatically with built-in gateway and S3 failover).
2. **Telegram Device Enrollment**: click **`Connect via Telegram`** in the same toolbar for online enrollment (`tachyon://invite/...` + `deep_link_tg`) or offline `.tachyon-req` / `.tachyon-bundle` exchange.
3. **Tachyon Stream (media streamer)**: open **`Settings -> Services & Ports`** -> **`Tachyon Stream`**, configure port (`8090`), `RAM Cache` (`32` MiB on 256+ MiB RAM; point larger caches to USB storage as NAND writes are blocked), optionally toggle `DLNA/UPnP`, and click **`Start`**.

---

[Previous: Agent REST API and MCP Server](14-api-and-mcp.md) | [Back to Index](README.md) | [Next: Protocols & URI Reference](16-protocols-reference.md)
