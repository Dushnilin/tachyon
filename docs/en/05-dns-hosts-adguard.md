# DNS, FakeIP, Hosts, and AdGuard Home

[Русский](../ru/05-dns-hosts-adguard.md) | [Back to Index](README.md)

Reliable, low-latency DNS resolution without leaks is essential for domain-based routing. Under `Settings -> DNS & Protection`, you configure upstream resolvers, encryption protocols, caching, and the built-in `FakeIP` engine.

![DNS and Protection Settings](../images/en/08-dns-settings.webp)

## DNS Transport Types and Upstream Modes

Supported outbound DNS protocols and URI schemes:

- **DoH (`doh` / `https://`)**: DNS over HTTPS (`https://dns.google/dns-query`, `https://1.1.1.1/dns-query`, custom DoH endpoints).
- **DoT (`dot` / `tls://`)**: DNS over TLS (port `853`).
- **DoQ (`doq` / `quic://`)**: DNS over QUIC (`dns_doq_ech` is available under `Settings -> Advanced`).
- **`tdns://`**: native encrypted transport `tdns://<16-hex key_id>:<43-char base64url psk>@<host>[:port][/path]?...` supporting `mode=h2`, `codec=json|bin`, `sni`, `fp`/`fingerprint`, `pad` (up to 4096), `batch`/`batch_ms` (up to 50), **`pin`/`cert_sha256`** (64-hex certificate pinning), and `insecure`. Credentials in `tdns://` URIs are automatically masked (`tdns://*******`) in diagnostics.
- **UDP (`udp`)**: plain UDP DNS for local resolvers or trusted networks. `h3://` and `tcp://` are accepted by UI validation and mapped to base resolver types (`dns_type` / `udp`) during `tachyon-core` compilation; `sdns://` (DNS Stamp) is not supported.

Failover and resolution resilience controls:
- **`DNS Servers` (`dns_servers`) and `DNS Upstream Mode` (`dns_upstream_mode`)**: *Sequential* or *Parallel*; when an encrypted primary resolver is configured (`has_encrypted_primary`), plain UDP fallback servers are excluded from the `dns-remote` group (`8s` timeout, `error_ttl: 30s`).
- **Custom DNS Entry**: searchable DNS dropdowns support searching and directly entering custom DNS URLs or IPs.
- **`Bootstrap DNS` (`bootstrap_dns_servers`)**: numeric IPv4/IPv6 addresses used to resolve DoH/DoT hostnames (`3s` group timeout), paired with `fallback_wan_main` and `fallback_wan_bootstrap`.
- **`Fallback DNS` (`dns_fallback_servers`)**, **`dns_strategy`** (`prefer_ipv4`, `prefer_ipv6`, `ipv4_only`, `ipv6_only`), **`dns_rewrite_ttl`** (default `60`), and health probe settings (`dns_check_interval` `30s`, `dns_recovery_check_interval` `60s`, `dns_check_timeout`, `dns_failure_threshold`, `dns_recovery_threshold`).
- **Per-Section DNS Routing**: global `dns_detour_enabled` / `dns_detour_section`, per-section `routed_dns_enabled` / `routed_dns_servers`, and dedicated `action = 'dns'` sections.

## Caching and FakeIP

- **Local DNS Cache (`dns_local_cache`)** and **Turbo Cache (`dns_turbo_cache`)**: cache responses in router RAM (`dns_local_cache` and `dns_cache_size` are hidden on Entware; enabling `fakeip_enabled` disables `dnsmasq` caching on OpenWrt automatically).
- **FakeIP (`fakeip_enabled`)**: `tachyon-core` issues virtual addresses from configurable pools `fakeip_inet4_range` (`198.18.0.0/15`) and `fakeip_inet6_range` (`fc00::/18`) with overlap validation against TUN subnets.
- **FakeIP Exclusions**: in addition to custom domains and CIDRs, **13 built-in NCSI / Captive Portal exclusions** (`dns.msftncsi.com`, `www.msftconnecttest.com`, `captive.apple.com`, `connectivitycheck.gstatic.com`, `detectportal.firefox.com`, etc.) always receive real A/AAAA records.
- **DNS Interception (`dns_intercept_all` and `block_doh`)**: under `Settings -> Services`, `dns_intercept_all` is a 3-state selector (`auto` default, `1`, `0`) — when active, it redirects port 53 queries, blocks DoT port 853, and (with `block_doh`) returns `NXDOMAIN` for 40+ known DoH hostnames (exempting your configured DNS hosts).

## DNS Speed Test and Auto-Benchmarking

Two router-side measurement tools are built directly into `DNS & Protection`:

1. **Benchmark & Select Optimal DNS (`dns_benchmark`)**: measures latency and packet loss from the router across standard DoH/UDP resolvers and applies an optimal combination.
2. **Test DNS Speed (`dns_speed_test`)**: tests up to 24 configured resolvers against a customizable 1–32 domain probe set (12 domains by default); for encrypted schemes (`https://`, `tls://`, `quic://`, `h3://`, `tdns://`), TCP connect RTT is measured. Clicking a latency pill opens the full distribution modal (min, median, average, max, success ratio).

![DNS Speed Test Results Modal](../images/en/09-dns-speed-test.webp)

## Ad Blocking, Hosts Engine, and AdGuard Home

- **Hosts Sections (`action = 'hosts'`)**: static host overrides (`dns_hosts`) and blocklist subscriptions (`hosts_list_urls`, `hosts_list_disabled`, `hosts_list_auto_update`, `hosts_list_update_interval` default `24h`, range `300s..30d`) are managed in the UI through `hosts` routing sections (global `hosts_enabled` and `static_hosts` remain supported in backend configuration).
- **`adguard_hosts` Compiler**: compiles rules into 4 priority tiers (`adguard-allow-important`, `adguard-block-important`, `adguard-allow`, `adguard-block`) as `.trs` (`TSRS v2`) with `.json` fallback in `/var/run/tachyon/` (capped at 500,000 lines per list and 250,000 compiled rules). Supports `||domain^`, `@@`, `*.domain`, `|domain^`, hosts syntax, `$important`, `$dnstype=`, `$client=`, and `$dnsrewrite=nxdomain|<ip>|NOERROR;A|AAAA;<ip>`.
- **DNS Block Statistics**: surfaced in `Analytics -> Live Monitoring` (`/api/dns/block-stats` and `/api/dns/block-stats/clear`, windows `1h`, `24h`, `7d`, `all`, top domains/rules/lists/clients, per-client filter chip, and live search).
- **OpenWrt, AdGuard Home, and Entware**:
  - On **OpenWrt**, `tachyon-core` listens on `127.0.0.42:53`; when `dnsmasq` `port == '0'` (AdGuard Home mode) or `dont_touch_dhcp` is active, Tachyon leaves `dnsmasq` untouched and removes its `tachyon.conf` drop-in.
  - On **Entware**, `entware_dns_mode` switches between `redirect` (core listens on `0.0.0.0:1053` via `iptables` redirect) and `override` (port `53`).

---

[Previous: Routing Sections, Conditions, .trs Lists, and Balancers](04-routing-sections-balancers.md) | [Back to Index](README.md) | [Next: Inbound Servers and Tailscale](06-inbound-servers-tailscale.md)
