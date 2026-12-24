# Inbound Servers and Tailscale

[Русский](../ru/06-inbound-servers-tailscale.md) | [Back to Index](README.md)

In addition to routing outbound traffic, Tachyon 2.0 can host encrypted **Inbound Servers** directly on the router for secure remote access to your home LAN or routing sections. Manage them under `Clients & Net... -> Inbound Servers`.

![Inbound Servers View](../images/en/10-inbound-servers.webp)

## Supported Inbound Server Protocols (`server`)

`tachyon-core` supports the following server transports (`tailscale` is preselected by default when creating a new server in the Web UI):

- **L3 / UDP Tunnels**: `AmneziaWG` (`awg` with obfuscation versions 2.0 / 3.0 / 3.1; `"wireguard"` is also accepted in backend config), built-in `Tailscale`.
- **Proxy and Modern Transports**: `VLESS` (including `Reality` + `Vision` / `gRPC` / `XHTTP`), `VMess`, `Trojan`, `Shadowsocks`, `Hysteria2`, `TUIC`, `AnyTLS`, `ShadowTLS`, `NaiveProxy`, `Mieru`, `Snell`, `OpenConnect`, `MASQUE`, `TrustTunnel`, `FPTN`, `MTProto` (**including built-in Telegram WS Proxy `mtproto_telegram_ws`**), `TewFai` (`tewfai`), `CSQTT / WDTT v3` (`wdtt` with `wdtt_raw_port`, `wdtt_mode`, `wdtt_obfs`), `Mixed` / `SOCKS` / `HTTP`, and custom `json_inbound`. Internally, WARP registration also uses a loopback `warp-reg-in` inbound (`127.0.0.1:4536`).
- When deploying behind a reverse proxy, enable **`behind_reverse_proxy`** (binds `127.0.0.1`, closes the WAN firewall port, sets public port `443`). See [Clients, Controls & Inbound Servers](ui-03-clients-servers.md) for every protocol option.

## Creating a Server and Opening Firewall Ports

1. Click **`+ Add a server inbound`**. Inside the form, click **`Auto-configure`** to generate UUIDs, passwords, Reality/WG keypairs, `shortId`, and self-signed TLS certificates in one click.
2. Set a label, protocol, country badge (`server_country`), listen address (`0.0.0.0` or specific WAN interface), port (`listen_port` or `listen_port_range`), and public hostname/IP (`public_host`).
3. Configure multi-user credentials (`clients`), client traffic **`routing_mode`** (`rules`, `direct`, or a specific `section`), and optional LAN isolation (`isolate_lan_for_users`, `isolated_users`, `isolated_subnets`).
4. On OpenWrt, enable **`Open firewall port`** (`open_firewall_port`) so Tachyon manages `firewall.tachyon_srv_<id>` UCI rules automatically (covering TCP/UDP, `wdtt_raw_port`, and port ranges). On Entware/Keenetic, open WAN ports in the firmware firewall.

## Server Subscriptions and QR Provisioning

Client-provisioning helpers are built directly into the Inbound Servers view:

- **`QR / Connection`** on each server card generates a client share URI or `.conf` profile along with a scannable QR code.
- **`Configure subscription`** in the header exposes `/sub/:token` and `/cgi-bin/tachyon-sub/:token` (`server_subscription_enabled`, `server_subscription_token`, `server_subscription_host` / `port` / `scheme`, `all` / `selected` modes, and `server_subscription_servers`).
- Supported output formats include `base64`, `plain`, `yaml`, `tachyon`, `json`, `amnezia`, `wireguard` (`wg` / `conf`), and client-compatible output profiles selected via `?format=`. `awg`, `tailscale`, `snell`, and arbitrary `json_inbound` (except `mieru`) are excluded from combined subscriptions and provisioned per card.
- **Batch Client Management**: bulk add, quota updates, traffic reset, and enable/disable are available via `/api/servers/clients/batch`.
- **Isolated WAN HTTPS Publication (`sub_wan`)**: exposes only `/sub/<token>` through a dedicated uHTTPd instance and `fw4` rule (`POST /api/servers/sub-wan/apply`, `GET /api/servers/sub-wan/status`; `server_sub_wan_*` options).

## Built-in Tailscale Node

The embedded **Tailscale** stack inside `tachyon-core` starts automatically whenever an active inbound server (`protocol = 'tailscale'`), routing section, or outbound source uses Tailscale — no separate `tailscaled` package is required.

- **Key Node Parameters**: `tailscale_auth_key`, `tailscale_control_url` (Headscale compatible, default `https://controlplane.tailscale.com`), `tailscale_hostname`, `tailscale_advertise_exit_node` (enabled by default in UI), `tailscale_advertise_routes`, `tailscale_accept_routes`, `tailscale_ephemeral` (stores state in `tmpfs` `/var/run/tachyon/tailscale/...`), `tailscale_accept_dns` (MagicDNS), `tailscale_accept_default_resolvers`, `tailscale_exit_node`, `tailscale_exit_node_allow_lan_access`, `tailscale_auto_firewall`, `tailscale_mode` (`native`/embedded), `tailscale_system_interface`, and `tailscale_udp_timeout`.
- **Web UI Access (`tailscale_web_access`)**: available under `Settings -> Services` (`auto` / `1` / `0`), creating the `tachyon_ts_panel` rule and controlling management panel access from Tailnet subnets (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`).
- **Static Routes Behind a Secondary Router**: in Tailscale userspace mode, subnets behind a secondary router are routed via `lan-direct-out`.
- Current state (`Running`), tailnet DNS hostname (`*.ts.net`), connected peers, online indicators, and RX/TX byte counters are surfaced on the Dashboard and Diagnostics pages.

---

[Previous: DNS, FakeIP, Hosts, and AdGuard Home](05-dns-hosts-adguard.md) | [Back to Index](README.md) | [Next: Packet Desynchronization and Fuzzer](07-desync-fuzzer.md)
