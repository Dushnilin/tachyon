# Installation and 1.x Migration

[Русский](../ru/01-installation.md) | [Back to Index](README.md)

## System Requirements

### OpenWrt (Primary Platform)

- **Operating System**: OpenWrt `23.05+` or `24.10+` (`opkg` or `apk` package manager).
- **Supported Architectures**: `x86_64`, `i386_pentium4`, `aarch64`, `armv7`, `armv6`, `riscv64`, `mipsel`, `mips`.
- **Packages & Kernel Modules**: `kmod-nft-tproxy` (default TProxy mode), `kmod-tun` (TUN mode), `nftables` (`fw4`), `ca-bundle`, `ip-full`, `kmod-inet-diag` (the installer also configures `kmod-tcp-bbr` and `/etc/sysctl.d/99-tachyon-bbr.conf` with `fq`/`fq_codel` and `bbr` on a best-effort basis).
- **Memory & Storage**:
  - **Tachyon Full**: RAM 256 MB+ recommended (512 MB+ for large rule sets and multiple subscriptions); Flash 25–40 MB free `/overlay` space.
  - **Tachyon Light**: RAM 64–128 MB; Flash 15–25 MB free space (omits server listeners, Telegram bot, AI Doctor, and Fuzzer). See [Full and Light Editions](00-editions-full-vs-light.md).
- **Transfer Utility**: `curl` or `wget` for the installer script.

### Entware (Keenetic, Asuswrt-Merlin, Padavan, Generic Entware)

- **Environment**: Entware installed at `/opt` (or custom `--root <DIR>`) on a POSIX filesystem (`ext2`, `ext3`, `ext4`; `vfat`, `exfat`, `ntfs`, and `noexec` mounts are rejected).
- **Distribution Format**: portable `tachyon-entware-<arch>-v<ver>.tar.gz` bundle.
- **Free Space & RAM**: at least 25 MB (`25600` KiB) available on the Entware mount and `tmpfs` for `/tmp` or `/var/run`.
- **Network Stack**: `iptables` + `ipset`. If the kernel lacks `xt_TPROXY`, the installer automatically initializes `proxy_mode: "tun"`. Default DNS mode is `entware_dns_mode: "redirect"` on port `1053` (`override` on port `53` is also supported).
- **Firmware Integration**:
  - **Keenetic (NDMS)**: installs `/opt/etc/init.d/S99tachyon` and NDM hooks (`/opt/etc/ndm/netfilter.d/100-tachyon.sh`, `ifstatechanged.d/100-tachyon.sh`, `fs.d/100-tachyon.sh`), and uses native RCI (`127.0.0.1:79`) for firmware info, interfaces, and hotspot client discovery.
  - **Asuswrt-Merlin**: appends the startup hook to `/jffs/scripts/firewall-start`.

> [!NOTE]
> `tachyon-core` is the sole routing engine in version 2.0. Legacy external engines from version 1.x are not used in 2.0 and are removed on upgrade.

## Quick Installation via `install.sh`

Run the installer as `root` over SSH:

```sh
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y
```

To install the compact **Light** edition, track pre-release builds (`beta` / `rc`), or install into Entware:

```sh
# Compact Light edition (64–128 MB RAM / small Flash routers):
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --light

# Pre-release channel (beta / rc):
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --channel beta

# Explicit Entware installation (Keenetic / Asuswrt-Merlin / Padavan):
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --platform entware --root /opt
```

If direct access to GitHub is degraded, the installer automatically tries 6 built-in GitHub mirrors, `cdn.jsdelivr.net`, and DoH fallback in `curl`, and accepts explicit `--proxy` / `--mirror` overrides.

After installation, the Web UI is served at `http://<LAN_IP>:1680/` (default `web_base_path = "/"`).

### Complete `install.sh` Flag Reference

| Flag | Default | Description |
|---|---|---|
| `-y`, `--yes` | off | Run non-interactively without confirmation prompts |
| `-n`, `--dry-run` | off | Resolve target release and print the installation plan without modifying the router |
| `-q`, `--quiet` | off | Suppress informational messages |
| `--platform <MODE>` | `auto` | Target platform: `auto`, `openwrt`, or `entware` |
| `--edition <ED>` | `full` | Package edition: `full` or `light` |
| `--light` | off | Alias for `--edition light` |
| `--root <DIR>` | `/opt` | Entware root directory for binaries and configuration |
| `--channel <CH>` | `auto` | Release channel: `auto`, `stable`, or `beta` (includes `rc`) |
| `--prerelease` | off | Include `beta` and `rc` pre-releases (alias for `--channel beta`) |
| `--tag <VERSION>` | — | Install an exact GitHub release tag, e.g. `--tag v2.0.0-beta.1` or `--tag v2.0.0` |
| `--format <FMT>` | `auto` | Package format override: `auto`, `apk`, or `ipk` (Entware uses `.tar.gz`) |
| `--arch <ARCH>` | auto-detect | Override target architecture (`x86_64`, `aarch64`, `armv7`, `mipsel`, etc.) |
| `--proxy <URL>` | env `TACHYON_PROXY` | Use an HTTP/HTTPS/SOCKS5 proxy for downloads |
| `--mirror <URL>` | env `TACHYON_MIRROR` | Custom GitHub mirror prefix to try first |
| `--reinstall` | off | Force package reinstallation over existing files |
| `--repair` | off | Repair init scripts, services, and package files in place |
| `--tachyon-core` | compatibility | Compatibility flag (`tachyon-core` is always the built-in engine) |
| `--repo <OWNER/REPO>` | `Dushnilin/tachyon` | Override release source repository |
| `--skip-core` | off | Skip downloading or updating the `tachyon-core` binary |
| `-h`, `--help` | — | Display command usage help |

Installation logs are written to `/tmp/tachyon-install.log`.

## Migrating from Tachyon 1.x to 2.0

When installing 2.0 on top of Tachyon 1.x on OpenWrt, the installer and service automatically import legacy UCI settings (`/etc/config/tachyon`) into `/etc/tachyon/tachyon.yaml` (`schema: tachyon/v1`; any legacy `tachyon.json` is also auto-migrated at startup):

1. A backup of `/etc/config/tachyon` is preserved before applying changes.
2. Routing sections, traffic conditions, outbound pools, balancers, family profiles, schedules, guest mode settings, inbound servers, and Telegram bot configuration are migrated.
3. Built-in rule references are switched from legacy `.srs` paths to native `.trs` where applicable; custom user-supplied `.srs` URLs continue to work as compatibility fallbacks.

You can trigger or re-run legacy import manually at any time:

```sh
tachyon import-legacy
```

Verify the migrated plan and service status afterward:

```sh
tachyon config_plan
tachyon status
```

On Entware, configuration is created directly at `${ENTWARE_ROOT}/etc/tachyon/tachyon.yaml` (no UCI migration applies).

## Release Policy and Channels

Tachyon follows a staged release cycle across components:

1. **`beta`** — initial feature testing and early feedback.
2. **`rc` (Release Candidate)** — feature freeze and stability verification prior to general availability.
3. **`stable`** — general production release promoted from verified pre-releases.

See [Updates, Channels, and System Settings](11-updates-settings.md) for configuring update channels (`auto`, `stable`, `beta` including `rc`) in the Web UI.

## Uninstalling

To remove Tachyon while preserving a configuration backup:

- on OpenWrt, backups (`tachyon.yaml`, legacy `tachyon.json`, `data.json`, `tachyon.uci`) are saved under `/etc/tachyon-backup-<timestamp>`;
- on Entware, a backup is saved to `${ENTWARE_ROOT}/etc/tachyon/tachyon.yaml.backup-<timestamp>` (or `tachyon.json.backup-<timestamp>` for legacy installs), and `S99tachyon`, Keenetic NDM hooks, and `/jffs/scripts/firewall-start` entries are cleaned up.

```sh
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/uninstall.sh)" -- -y
```

Additional `uninstall.sh` options:

- `--platform <auto|openwrt|entware>` — override platform detection.
- `--root <DIR>` — specify Entware root directory (default `/opt`).
- `-p`, `--purge` — remove all configurations, state files, and backups without saving a backup copy.
- `--keep-binaries` — keep the `tachyon-core` binary installed on disk.

---

[Back to Index](README.md) | [Next: Quick Start](02-quickstart.md)
