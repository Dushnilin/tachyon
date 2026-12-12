# Troubleshooting and FAQ

[Русский](../ru/12-troubleshooting-faq.md) | [Back to Index](README.md)

## Quick Initial Triage

If traffic stops forwarding or fails after configuration changes, run these baseline checks:

1. Run local verification via CLI or `Analytics -> Diagnostics`:
   ```sh
   tachyon status
   tachyon config_plan
   tachyon doctor --fix
   tachyon diag
   ```
2. Trace a specific failing destination:
   ```sh
   tachyon explain example.com 192.168.1.10
   ```
3. To restore direct ISP internet access immediately without uninstalling:
   ```sh
   tachyon quick_fix restore_native_internet
   ```
4. Generate an anonymized diagnostic archive or inspect Blackbox dumps (`GET /api/diagnostics/blackbox/<id>`):
   ```sh
   tachyon support_bundle > /tmp/tachyon-support.json
   ```

## Common Issues and Resolutions

### KeeneticOS RCI Access Tokens

KeeneticOS 5.2 deprecates unauthenticated loopback RCI requests. If the router logs
`obsoleted unauthenticated loopback RCI access will be removed soon` during device
discovery, create a dedicated access token under **Management -> Users and Access
-> Access Tokens** as described in the [official Keenetic documentation](https://support.keenetic.ua/start/kn-1112/en/145107-access-tokens.html).

On the router, store only the token value in `/opt/etc/tachyon-rci.token`, using
a local editor or another secure file transfer method. Make the file owned by
the Tachyon service account (normally `root`) with permissions `0600`. Do not
paste the token into shell commands, logs, reports, or chat. Keep it outside
`/opt/etc/tachyon/` so configuration exports and snapshots do not include it.

Tachyon reads this file for each RCI request and sends the `X-NDMA-TKN` header to
`127.0.0.1:79` for firmware metadata, LAN devices, and interfaces. Replacing the
file takes effect on the next request; existing UI caches may take time to refresh.
Tokens are never created or revoked automatically. If a token is revoked, replace
the file with a new token. An unreadable, empty, oversized (over 1024 bytes), or
malformed file stops the request; an authentication denial never retries anonymously.
With no token file, older firmware retains its existing unauthenticated behavior.
Removing the file restores that behavior; on firmware requiring tokens, RCI data
will remain unavailable until a valid token is installed.

### 1. A Section Is Quarantined (`quarantined_sections`)

When compiling runtime configs, `tachyon-core` validates every outbound node and rule set. If one section contains an invalid URL or malformed parameter, it is quarantined (`/var/run/tachyon/section-errors.json`) so **all other healthy sections keep running uninterrupted**.
- Check the Dashboard or `Routing -> Routing Sections` for the warning badge explaining the exact failure.
- Correct the section's source or condition and click **`Save & Apply`**, or temporarily disable the broken section.

### 2. Subscriptions Fail to Fetch or Domains Do Not Resolve

- Verify router DNS reachability under `Settings -> DNS & Protection` via **`Test DNS speed`**.
- Ensure `Bootstrap DNS` contains reachable numeric IPs (such as `77.88.8.8`, `1.1.1.1`) so encrypted DoH/DoT hostnames resolve before tunnels come up.
- If a subscription endpoint is unreachable directly over WAN, enable `download_via_proxy_enabled` on that source and pick a working fallback section.
- Enable `auto_user_agent` under the source's advanced tab if the provider filters responses by client header.

### 3. IPv6 or WebRTC Leaks Detected

- Open `Settings -> Network & TUN` and verify **`IPv6 Leak Protection (Leak Guard)`** is enabled (`ipv6_leak_guard = true`), and IPv6 mode is set to `Auto` or `IPv4 Only`.
- Confirm **`Intercept all DNS queries`** (`dns_intercept_all`) under `Settings -> Services` is set to `auto` (default) or `1` so clients with hardcoded DNS or browser DoH do not skip FakeIP.
- Inspect the `Leak Guard & Flight Recorder` card in `Analytics -> Diagnostics`: `IPv4`, `IPv6`, `WebRTC STUN`, and `DNS Intercept` should all report protected states.

### 4. Core Fails to Start After Config Edits

If a recent edit broke startup or router access, roll back to the Last Known Good snapshot immediately:

```sh
tachyon rollback
```

Or run safe core recovery:

```sh
tachyon quick_fix restart_core
```

**Last Known Good (LKG)** snapshots are captured automatically and can also be restored from the top-bar Changes dialog or `/rollback` in Telegram.

### 5. Low RAM or Flash Space on 128–256 MB Routers

- Enable **`Eco Mode` (`lite_mode`)** in the top bar.
- Leave **`Pre-download all preset lists`** disabled under `Settings -> Updates & Downloads` so only `.trs` rule sets referenced by active sections are fetched.
- Leave `component_backup_enabled` disabled (`false` by default) to avoid storing duplicate binary copies on flash.
- Periodically free memory caches using **`Trim RAM Caches`** in `Diagnostics` or `/trim_ram` in Telegram.

### 6. Entware Diagnostics (Keenetic, Asuswrt-Merlin, Padavan)

- **Directory Layout**: configuration lives at `/opt/etc/tachyon/tachyon.json`, core config at `/opt/etc/tachyon-core/config.json`, init script at `/opt/etc/init.d/S99tachyon`, and runtime state (`daemon.pid`, `ipc.token`, `blackbox/`) automatically uses `/tmp/tachyon-rs/` if `/var/run` is not `tmpfs`.
- **USB Filesystem**: Entware must run on a POSIX filesystem (`ext4`/`ext3`/`ext2`) without `noexec`; `FAT32`/`exFAT`/`NTFS` drives are unsupported.
- **Keenetic Hardware NAT (PPE)**: when running in `tproxy` mode, Keenetic hardware PPE acceleration can intercept flows before `iptables TPROXY`. Disable PPE in firmware settings or switch `proxy_mode` to `tun` (requires `/dev/net/tun`).
- **Entware DNS Modes (`entware_dns_mode`)**: defaults to `redirect` (port `1053` via `iptables`), with `override` (port `53`) and `manual` options available.

## FAQ

**How does 2.0 differ from Tachyon 1.x?**
Version 2.0 replaces legacy `ucode` scripts and third-party cores with a unified native Rust service (`/usr/bin/tachyon` on OpenWrt, `/opt/bin/tachyon` on Entware) paired with `tachyon-core`, bringing lower CPU/RAM overhead, `.trs` rule sets, 12 balancer modes, native packet desynchronization, Agent REST API v1, and an embedded MCP server.

**Do I need to rebuild my 1.x configuration manually?**
On OpenWrt, installing 2.0 automatically imports `/etc/config/tachyon` into `/etc/tachyon/tachyon.json` while keeping a backup (you can re-run `tachyon import-legacy` anytime). On Entware, UCI does not exist and configuration is initialized directly at `/opt/etc/tachyon/tachyon.json`.

**Do existing `.srs` rule-set URLs still work in 2.0?**
Yes. User-supplied third-party `.srs` URLs continue to work as compatibility fallbacks, while all built-in presets and lists default to native `.trs`.

**How do I switch back from beta/rc releases to stable?**
Under `Settings -> Updates & Downloads`, set **`Update channel`** to **`Stable only`** (`stable`) and save, or re-run `install.sh --channel stable`.

---

[Previous: Updates, Channels, and System Settings](11-updates-settings.md) | [Back to Index](README.md) | [Next: CLI and Configuration Reference](13-cli-and-config.md)
