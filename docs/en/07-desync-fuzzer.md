# Packet Desynchronization and Fuzzer

[Русский](../ru/07-desync-fuzzer.md) | [Back to Index](README.md)

For traffic paths where direct provider delivery needs packet-level resilience without forwarding through an external proxy server, `tachyon-core` includes a native **packet desynchronization (`desync`)** engine running inside the main core process.

## Purpose and Workflow

A `desync` outbound source or section modifies initial TCP/TLS packet framing (TLS record splitting, ClientHello fragmentation, controlled TTL decoy packets, TCP sequence overlap, and UDP padding/repeats) so connections complete cleanly across middlebox inspection or strict transit packet filters.

Standard setup workflow:

1. In `Routing -> Nodes & Sources`, add a `Desync` source, or configure desync directly inside a routing section.
2. In `Routing -> Routing Sections`, create a `Desync` section and attach `.trs` rule sets or domain lists — or apply a Studio Deck template such as **`Discord Desync (TCP + UDP)`** (creates a TCP `multi_disorder` section with `discord` rules and 5 `anycast_ip_overrides` paired with a UDP `gt3` section on ports `19294-19344, 50000-50100`) or `cs2_faceit`.

Desync telemetry aggregates across sources (`desync-<src_id>`), sections (`desync-sec-<sec_id>`), and the adaptive pool (`adaptive-desync-default`), displaying `Native Desync` on section cards.

## Presets and Adaptive 2.0 (`auto_tune`)

The **`desync_preset`** field selects the baseline strategy:

- **`auto` (Adaptive 2.0)**: recommended default — selects fragmentation defaults automatically and adapts to network path responses.
- **TCP presets**: `split`, `multi_split`, `disorder`, `multi_disorder`, `fake`, `fake_split`, `fake_disorder`, `tlsrec`, `oob` (the fuzzer engine also supports `hostfakesplit`).
- **UDP gaming presets**: `gt1`..`gt4` (using `CS2_STUN_UDP_FAKE_PAYLOAD` and `udp_keep_socket`), plus `none`.
- **`custom`**: full manual control or strategy arguments imported directly from the built-in strategy fuzzer.

When **`desync_auto_tune`** (Adaptive 2.0 Auto-Learning) is enabled, the engine monitors live flow anomalies — unexpected `TCP RST`, handshake stalls, or speed throttling (`< 20 KiB/s`) — rotates strategies automatically, and caches the working per-SNI profile inside `cache.db` so subsequent connections succeed immediately.

## Manual Strategy Parameters

| Field | Purpose |
|---|---|
| `desync_mode` | Splitting method (`split`, `multi_split`, `disorder`, `multi_disorder`, `fake`, `tlsrec`, `oob`, `hostfakesplit`, etc.) |
| `desync_split_pos` | Split offset markers (`midsld`, `midsld-2`, `midsld+2`, `sni`, `sniext+1`, `host+1`, `endhost-1`, `extlen`, `sni,endhost-1`, 7-point split, numeric byte offset `1..1400`, or comma-separated list) |
| `desync_tlsrec_first` | Splits the TLS record layer (`TLS Record Split`) prior to TCP segmentation |
| `desync_fooling` | Marker applied to decoy packets so transit nodes drop them before reaching the origin: `badsum`, `badseq`, `md5`, `timestamp`, `hopbyhop`, `datanoack` (fuzzer parser also accepts `md5sig`, `ts`) |
| `desync_fake_ttl` | Constrained `TTL` for decoy packets (`autottl` or numeric hop limit, placeholder `4`) |
| `desync_repeats` | Number of decoy packet repetitions |
| `desync_seqovl` | TCP sequence-number overlap offset during split |
| `desync_fake_sni` / `desync_sni_pool` | SNI modes (`padencap`, `rndsni`, domain pools) alongside `desync_syndata`, `desync_host_fake`, `desync_fake_tls`, and `desync_fake_payload` |
| `wssize`, `badseq_increment`, `badack_increment` | TCP window size/scale (`wsize:wscale`) and sequence/ack increment tuning |
| `anycast_ip_overrides` | Per-section domain-to-IP pinning (`domain=IP`) via `dns-custom-hosts` and priority routing |
| `desync_split_delay_ms` / `desync_ipfrag` | Inter-segment transmission delay (ms) and IP-layer fragmentation toggle |
| `tewfai_desync_enabled` | Enables packet desync over TewFai transport |
| UDP options (`tachyon-core >= 0.5.9`) | `desync_udp_fake`, `desync_udp_repeats`, `desync_udp_fake_ttl`, `desync_udp_fake_payload`, `desync_udp_out_range`, `desync_udp_keep_socket`, `desync_udplen` (`0..1472`) |

## Built-in Strategy Fuzzer

Directly from the `desync` source modal, `Analytics -> Diagnostics`, or the `/fuzzer` Telegram command, open **Strategy Fuzzer** with **7 tabs**: `Benchmark & Test`, `Path Inspector` (built-in `tachyon-core inspect`, stages 0–5), `Pattern Builder`, `My Strategies`, `AI Doctor RAG`, `History`, and **`L3 Scoreboard`** (`ClientHello` slice visualizer and adaptive scoreboard).

- **4 search modes**: `presets`, `adaptive`, `combinatorial`, and `custom`.
- **12 built-in test suites**: `youtube_suite` (including `i.ytimg.com` and distinguishing `IPDROP` from TLS aborts on control SNI), `discord_suite`, `cs2_faceit_suite`, `gaming_udp_suite`, `twitch_suite`, `twitter_suite`, `chatgpt_suite`, `instagram_suite`, `telegram_suite`, `rutracker_suite`, `quic_http3`, and `custom`, plus testing domains from a chosen routing section.
- **Isolation, `calibrate-ttl`, and Checkpoints**: probe flows use `routing_mark = 0x40000000` without disrupting live traffic; supports `Auto-Apply`, `calibrate-ttl`, **L3 Scoreboard** (`/api/diagnostics/desync/scoreboard`), and **Adaptive Checkpoints** (SHA-256 verified learning snapshots saved to USB via `/api/desync/checkpoint/status` and `/api/desync/checkpoint/save`). See [Analytics: Diagnostics & Monitoring](ui-04-analytics.md) for every tab.

---

[Previous: Inbound Servers and Tailscale](06-inbound-servers-tailscale.md) | [Back to Index](README.md) | [Next: Devices, Parental Control, Guest Mode, and QoS](08-devices-parental-guest-qos.md)
