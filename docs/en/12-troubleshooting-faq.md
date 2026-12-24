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

Run `tachyon keenetic-token` in an interactive SSH session on the router.
The prompt hides input. Tachyon verifies access to the policy list and saves
the token to `/opt/etc/tachyon-rci/token` (file mode `0600`, directory mode
`0700`). Keep the token out of command arguments, Tachyon settings and chat.
The legacy file `/opt/etc/tachyon-rci.token` is used only if the new file is absent.
If set, `TACHYON_ROOT` replaces `/opt` in both paths.

On firmware with token generation via `ndmc`, run
`tachyon keenetic-token --generate` and confirm with `YES` to issue a separate
Tachyon token. If verification or saving fails, review the tokens in Keenetic
and revoke any unused token. After reboot, verify access with
`tachyon get_keenetic_policies refresh`.

Tachyon sends `X-NDMA-TKN` only to `127.0.0.1:79` for firmware metadata, LAN
devices, interfaces and policies. Older firmware can still serve anonymous
requests when both files are absent. An unreadable or malformed token file
stops the request. After a `401` or `403`, Tachyon pauses background requests
for 30 seconds. Change the token or click **Refresh** to retry immediately.

### Selecting Keenetic connection policies

Under **Settings → Network & TUN → Keenetic connection policies**, keep
**All policies** (the default) or choose **Selected policies only**. Check
one or more policies discovered on the router and save. From then on, move
devices between policies in Keenetic.
You can select a policy with no clients once Keenetic assigns it a mark.
Policies without a mark are disabled. Click **Refresh** after the mark appears.
Tachyon also recognizes policies created through the Keenetic CLI.

Only IDs are stored in YAML. This example selects one policy.

```yaml
router:
  settings:
    keenetic_policy_mode: selected
    keenetic_policy_ids: [Policy2]
```

- Selection requires Keenetic Entware with iptables, TProxy, explicit LAN
  interfaces and either `split` or `full_tunnel` routing.
- **Selected policies only** disables TUN, SOCKS, eBPF and DNS `override` in
  the panel. Switch to **All policies** to change the interception mode.
  If the router kernel lacks eBPF TC support, eBPF remains unavailable.
  Support in `tachyon-core` depends on the installed build.
- Keep port 53 available for Keenetic. Use `entware_dns_mode: redirect`
  with port 1053 or another available port. With **Selected policies only**
  and active IPv6, the default DNS listener binds to `[::]:1053`.
  With `dont_touch_dhcp: true`, DNS redirection is disabled and ordinary TProxy
  rules apply to external DNS servers. The `override` mode is incompatible with selection.
- TProxy validation checks the DNS port against the panel, Clash API and
  inbound listeners after applying overlays. TProxy uses port 1602. Ports
  1603 and 1604 are reserved only when their DNS listeners are present.
  Check other processes for port conflicts separately.
- Intercepting all DNS traffic blocks TCP and UDP port 853. WebRTC protection
  filters UDP ports 3478, 5349 and 19302. Both filters cover intercepted and
  forwarded connections within the selected policies. DoH filtering uses a
  list of known IP addresses.
- For new connections, Tachyon checks the connection mark assigned by Keenetic.
  Manual IP, CIDR and MAC exclusions take precedence. Explicit proxies and
  router-originated traffic have their own settings.
- Test policy changes with new connections. Account for cached DNS answers.
- Keenetic rewrites `connmark` before interception. Tachyon sets only the
  `0x20000000` bit. With **Selected policies only**, the kill switch can interrupt
  even established direct connections of selected clients. When direct fallback
  is forbidden, policy refreshes keep the kill switch active throughout
  `safe_minimal`.
- Renaming a policy preserves the selection. New policies start unchecked.
  Once Tachyon observes a deletion, it disables that binding. Save without
  the missing ID before selecting it again.
- `tachyon config_plan` validates the selection and reports the marks.
  `tachyon get_keenetic_policies` reports RCI status, the last bindings
  applied by the daemon and conflicts with manual exclusions.
- When RCI is unavailable, the previous list is read-only. On a cold start
  without confirmed marks, a configured direct fallback veto can temporarily
  block the entire selected LAN segment. Check RCI access and click **Refresh**.
  Return to **All policies** to restore the previous behavior.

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

- **Directory Layout**: configuration lives at `/opt/etc/tachyon/tachyon.yaml` (legacy `tachyon.json` is auto-migrated), core config at `/opt/etc/tachyon-core/config.json`, init script at `/opt/etc/init.d/S99tachyon`, and runtime state (`daemon.pid`, `ipc.token`, `blackbox/`) automatically uses `/tmp/tachyon-rs/` if `/var/run` is not `tmpfs`.
- **USB Filesystem**: Entware must run on a POSIX filesystem (`ext4`/`ext3`/`ext2`) without `noexec`; `FAT32`/`exFAT`/`NTFS` drives are unsupported.
- **Keenetic Hardware NAT (PPE)**: when running in `tproxy` mode, Keenetic hardware PPE acceleration can intercept flows before `iptables TPROXY`. Disable PPE in firmware settings or switch `proxy_mode` to `tun` (requires `/dev/net/tun`).
- **Entware DNS Modes (`entware_dns_mode`)**: defaults to `redirect` (port `1053` via `iptables`), with `override` (port `53`) and `manual` options available.

### 7. eBPF TC Diagnostics, `ip-full`, `stale_deleted_binary`, and Recovery Bundle

- **`eBPF TC` fell back to `tproxy`**: when `proxy_mode = "ebpf"` is selected on a kernel missing required TC support (`bpf_sk_assign`), `ebpf_auto_fallback_tproxy` falls back to `tproxy` cleanly. Inspect status via `/api/ebpf/status` or the Diagnostics system bar.
- **Broken `/sbin/ip -> busybox` symlink (`ip_symlink_busybox`)**: policy routing on OpenWrt requires `ip-full`. Install it (`opkg install ip-full` or `apk add ip-full`) and restart the service.
- **Stale running binary (`stale_deleted_binary`)**: reported when the `tachyon-core` binary on disk was replaced without restarting the process — run `tachyon quick_fix restart_core`.
- **Keenetic hardware NAT vs TUN (`keenetic_fastnat_tun_conflict`)**: when using `TUN` on Keenetic, disable hardware NAT acceleration or switch back to `tproxy`.
- **Restoring via `Recovery Bundle`**: export bundles from `Settings -> Advanced Settings` (`_recovery_bundle`) can be validated for SHA-256 and structure via `POST /api/recovery/verify` prior to importing onto another router.

## FAQ

**How does 2.0 differ from Tachyon 1.x?**
Version 2.0 replaces legacy `ucode` scripts and third-party cores with a unified native Rust service (`/usr/bin/tachyon` on OpenWrt, `/opt/bin/tachyon` on Entware) paired with `tachyon-core`, bringing lower CPU/RAM overhead, `.trs` rule sets, 12 balancer modes, native packet desynchronization, Agent REST API v1, and an embedded MCP server.

**Do I need to rebuild my 1.x configuration manually?**
On OpenWrt, installing 2.0 automatically imports `/etc/config/tachyon` (and legacy `tachyon.json`) into `/etc/tachyon/tachyon.yaml` while keeping a backup (you can re-run `tachyon import-legacy` or `tachyon config migrate` anytime). On Entware, UCI does not exist and configuration is initialized directly at `/opt/etc/tachyon/tachyon.yaml`.

**Do existing `.srs` rule-set URLs still work in 2.0?**
Yes. User-supplied third-party `.srs` URLs continue to work as compatibility fallbacks, while all built-in presets and lists default to native `.trs`.

**How do I switch back from beta/rc releases to stable?**
Under `Settings -> Updates & Downloads`, set **`Update channel`** to **`Stable only`** (`stable`) and save, or re-run `install.sh --channel stable`.

---

[Previous: Updates, Channels, and System Settings](11-updates-settings.md) | [Back to Index](README.md) | [Next: CLI and Configuration Reference](13-cli-and-config.md)
