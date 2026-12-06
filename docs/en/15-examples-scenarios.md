# Practical Scenarios

This guide covers five common Tachyon 2.0 deployments: a memory-constrained OpenWrt router running **Light**, a full-featured home gateway running **Full**, an **Entware** router, a hybrid **Outbound Desync + Proxy failover** setup, and per-device LAN routing policies.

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

## Scenario 6: OpenWrt with `mwan3` Multi-WAN Failover

When running `mwan3` (for example, wired primary WAN + cellular backup modem), `tachyon-core` defaults to `auto_detect_interface = true`, which binds core and DNS egress sockets directly to the default interface in table `main` and bypasses `mwan3` policy routing during upstream outages where link state stays up.

1. Open **Settings -> Network & Routing** and enable **`mwan3 Compatibility (Multi-WAN)`** (`mwan3_compat = 1`).
2. Save and apply (`tachyon compile_config` will emit `"auto_detect_interface": false` with no pinned `"default_interface"`).
3. Ensure your `/etc/config/mwan3` policy covers router-originated traffic (`local_source`) so failover applies consistently to both LAN clients and `tachyon-core` / DNS sockets.

To refresh `.trs` rule-set lists manually after switching WAN links, run `tachyon update-lists`.

---

[Previous: Agent REST API and MCP Server](14-api-and-mcp.md) | [Back to Index](README.md) | [Next: Protocols & URI Reference](16-protocols-reference.md)
