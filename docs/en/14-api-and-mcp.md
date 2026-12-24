# Agent REST API and MCP Server

[Русский](../ru/14-api-and-mcp.md) | [Back to Index](README.md)

Tachyon 2.0 exposes a machine-readable **Agent REST API** and a built-in **Model Context Protocol (MCP)** JSON-RPC 2.0 server for automation, monitoring integrations, and AI engineering assistants.

## Authentication and Security (`src/api.rs`)

Panel authentication is enabled by default (`panel_auth_enabled = true`), so requests to `/api/*` and HTTP `/mcp` without valid credentials receive `401 Unauthorized`. Supported authentication mechanisms:

1. **Agent API Bearer Token**: pass `Authorization: Bearer <agent_api_token>` configured in `settings.agent_api_token`. Secret fields returned by config endpoints are automatically masked as `[REDACTED]`.
2. **Web Session Cookie**: `tachyon_session` cookie issued by `POST /api/login`.
3. **Local IPC Token**: `X-Tachyon-Local-Token` read from `runtime_state_dir()/ipc.token` (used by local CLI-to-daemon calls).
4. **Tailnet / Unauthenticated Local Mode**: Tailscale peers (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`) are admitted when `tailscale_web_access` is enabled; unauthenticated `localhost`/LAN access is allowed only when `panel_auth_enabled = false`.

Requests are also checked against Guest Mode policies (`403 Access denied by Guest Mode policy`) and CORS `Origin` validation (`settings.cors_origins`, `OPTIONS` preflight). Legacy `/cgi-bin/tachyon-agent/*` paths are aliased to `/api/agent/v1/*`.

> [!IMPORTANT]
> Sensitive credential fields (`agent_api_token`, `clash_api_secret`, `server_subscription_token`, `new_password`, `admin_pass_hash`, `admin_pass_salt`, `session_secret`, `panel_auth_enabled`, `panel_auth_mode`) are protected against accidental overwrite via generic settings endpoints.

## Agent REST API Endpoints (`/api/agent/v1/*`)

- `GET /api/agent/v1/openapi.json` — baseline OpenAPI 3.1.0 manifest (service metadata and API version).

### Core Endpoints

| Method & Path | Purpose |
|---|---|
| `GET /api/agent/v1/health` | Lightweight service and engine liveness status |
| `GET /api/agent/v1/snapshot` | Consolidated router and telemetry snapshot |
| `GET /api/agent/v1/config` | Redacted runtime configuration store (`[REDACTED]` secrets) |
| `POST /api/agent/v1/config/plan` | Validate configuration and detect rule collisions (also `GET /api/diagnostics/config-plan`) |
| `POST /api/agent/v1/config/set` | Apply settings updates |
| `GET /api/agent/v1/diagnose` | Full `Doctor` diagnostic report |
| `POST /api/agent/v1/ai-doctor` | Run AI Doctor diagnostic analysis |
| `POST /api/agent/v1/ai-doctor/fix` / `/heal` | Execute automated diagnostic remediation |
| `GET /api/agent/v1/route/explain` | Simulate routing for a target host, port, protocol, and client IP |
| `POST /api/agent/v1/domain/add` | Append a `domain` rule to a target `section_id` |
| `POST /api/agent/v1/section/toggle` | Enable or disable a routing section |
| `POST /api/agent/v1/reload` / `/restart` | Recompile configuration and reload or restart `tachyon-core` |
| `GET /api/agent/v1/logs` | Recent structured daemon and core logs |
| `GET /api/agent/v1/support-bundle` | Build redacted `support_bundle` archive |
| `GET /api/agent/v1/known-good` | Inspect Last Known Good (`LKG`) configuration status |
| `GET /api/agent/v1/docs/search` | Query built-in router troubleshooting knowledge base |

Additional web UI and subsystem endpoints are exposed on the same listener (`1680`):
- **Authentication**: `/api/auth/status`, `/api/login`, `/api/logout`, `/api/auth/credentials`.
- **YAML Config & Overlay**: `GET /api/config/yaml`, `POST /api/config/yaml/validate`, `PUT /api/config/yaml`.
- **Selective eBPF TC**: `GET /api/ebpf/status`, `GET/DELETE /api/ebpf/stats`, `GET/PUT/POST /api/ebpf/policy`, `GET/PUT/POST /api/ebpf/dscp`.
- **WebRTC STUN / DERP Exceptions**: `GET/POST /api/webrtc/stun-exceptions`, `GET /api/webrtc/stun-exceptions/status`, `POST /api/webrtc/stun-exceptions/refresh-derp`.
- **Device Enrollment (`device-enroll`), Transfer Tickets & Recovery Bundle**: `GET /api/device-enroll/status`, `POST /api/device-enroll/start|poll|sync|offline-request|import-bundle`, `DELETE /api/device-enroll`; `GET/POST /api/ticket/export`, `POST /api/ticket/import`; `GET/POST /api/recovery/bundle`, `POST /api/recovery/verify`.
- **Amnezia Premium & WARP Auto**: `POST /api/outbounds/amnezia-premium/inspect`, `POST /api/outbounds/amnezia-premium/sync`; `GET /api/warp-auto/status|services|export`, `POST /api/warp-auto/scan|cancel|reset|pin|deploy`.
- **Diagnostics, Self-Heal & WebSockets**: `/api/diagnostics/core-health`, `anomalies`, `flight-failures`, `blackbox`, `blackbox/capture`, `blackbox/<id>`, `incidents`, `remediation/execute`, `fixes-catalog`, `doctor/fix`, `self-heal/status`, `self-heal/reset-backoff`, `device-trace`, `bugreport`, `service-health`, `preview-section-reorder`, `desync/scoreboard`, `desync/checkpoint/status|save`, `speedtest/start|status|cancel`, `mtu-scan`, `leak-check`, `dns-bench`, `fuzzer`, `sni-scan`, `unlock-probe`, `failover`, `failover-restore`, `known-good/promote`, `known-good/rollback`; `/api/core/kick`, `/api/core/route-recheck`, `/api/core/memory-trim`, `/api/core/connections/close-filtered`; WebSockets: `/api/core/ws/traffic`, `/api/core/ws/connections`, `/api/core/ws/logs`.
- **Devices, QoS, Temp Overrides, Servers, DNS & Updates**: `/api/config/history`, `/api/config/history/rollback`, `/api/snapshots*`, `/api/backup`, `/api/restore`, `/api/devices/meta`, `/api/devices/assign`, `GET/POST /api/devices/qos`, `POST /api/devices/wol`, `POST /api/devices/limit`, `GET/POST /api/routing/temp-overrides`, `POST /api/routing/temp-overrides/clear`, `/api/profiles/quota`, `/api/dns/block-stats`, `/api/dns/block-stats/clear`, `POST /api/dns/hosts/update`, `/api/components/*`, `/api/releases`, `/api/updates/*`, `GET/POST /api/updates/safe-update/status|confirm|rollback`, `/api/jobs`, `/api/telemetry`, `/api/bootstrap`, `/api/core/connections`; media services *(Full)*: `GET/POST /api/stream/status|action|settings`, `GET /api/tv-skip/status|discover`, `POST /api/tv-skip/action|settings|pair|devices/toggle|devices/delete`; server subscriptions & batch clients: `/sub/:token`, `/cgi-bin/tachyon-sub/:token`, `/api/servers/clients/batch`, `GET/POST /api/servers/sub-wan/status|apply`.
- **Routing Profiles (`Tachyon 2.0.3+` / `v2.0.3-beta.8+`, core `>= 0.7.5`, Full & Light)**:
  - `GET /api/routing-profiles` — list scenarios, active profile, trigger reason, uplink state, and `mwan3` status;
  - `POST /api/routing-profiles/save` — save and apply scenario list (`profiles`, `mode`);
  - `POST /api/routing-profiles/activate` — switch active mode (`{"profile": "<slug|auto>"}`);
  - `POST /api/routing-profiles/mwan3-hook` — install or remove `/etc/mwan3.user` hook (`{"enabled": true|false}`);
  - `POST /api/routing-profiles/mwan3-event` — process an uplink event from `mwan3` (`{"action": "...", "interface": "..."}`).

### Keenetic Endpoints: Policies and RCI Token

Available on Keenetic (Entware) only:

| Method & Path | Purpose |
|---|---|
| `GET /api/keenetic/policies` | Snapshot of Keenetic policies (`id`, `description`, `macs`, `host_count`) with freshness/error flags |
| `GET /api/keenetic/rci-token` | RCI token status (`has_token`, `valid`; never returns the plaintext token) |
| `POST /api/keenetic/rci-token` | Save (`{"token": "..."}`), clear (`{"token": ""}`), or remove (`{"remove": true}`) the RCI token |

On non-Keenetic platforms, `rci-token` returns `{"ok": false, "keenetic": false, "error": "not_keenetic"}`, and `GET /api/keenetic/policies` returns `{"ok": false, "token_ok": false, "error": "not_keenetic", "cached": true, "updated_at": 0, "policies": []}`.

### Node Tags with Emoji or Spaces in Clash API Requests

When querying the Clash API controller directly (`127.0.0.1:9090`), outbound and balancer names containing spaces, flag emoji, or non-ASCII characters must be percent-encoded per RFC 3986 in the request URL path.

```sh
NODE_RAW="🇳🇱 Netherlands-1"
NODE_ENC=$(printf '%s' "$NODE_RAW" | jq -sRr @uri)
curl -fsS -H "Authorization: Bearer YOUR_CLASH_SECRET" \
  "http://127.0.0.1:9090/proxies/${NODE_ENC}/delay?timeout=5000&url=https://www.gstatic.com/generate_204"
```

### `curl` Examples

Check health and trace a route decision:

```sh
curl -fsS -H "Authorization: Bearer YOUR_AGENT_TOKEN" \
  http://192.168.1.1:1680/api/agent/v1/health

curl -fsS -H "Authorization: Bearer YOUR_AGENT_TOKEN" \
  "http://192.168.1.1:1680/api/agent/v1/route/explain?target=example.com&client_ip=192.168.1.10"
```

## Embedded MCP Server (`src/mcp.rs`)

Tachyon 2.0 supports two **Model Context Protocol (JSON-RPC 2.0)** transports:

1. **HTTP**: `POST http://<router>:1680/mcp` or `POST http://<router>:1680/api/agent/v1/mcp` (with `Authorization: Bearer <token>`).
2. **Stdio (local or over SSH)**: `tachyon mcp`.

### Complete List of All 12 MCP Tools and 6 Resources

`tools/call` accepts both exact tool names and optional `tachyon_` prefixes (e.g. `tachyon_get_status`):

| Tool Name | Arguments (`inputSchema`) | Description |
|---|---|---|
| `get_status` | `{}` | Returns redacted system, `tachyon-core`, and Doctor health summary |
| `route_explain` | `target` (*required*), `client_ip`, `port`, `protocol`, `inbound`, `auth_user` | Simulates packet routing across active sections and conditions (and live core `route-check`) |
| `config_plan` | `{}` | Validates current configuration and checks for collisions |
| `apply_quick_fix` | `fix_id` (*required*), `dry_run`, `force` | Runs an automated quick-fix remediation with before/after verification or dry-run preview |
| `run_doctor_repair` | `allow_config`, `fix_ids` | Runs Doctor (`17` checks) and executes verified remediations in causal order |
| `get_core_health` | `{}` | Returns live `tachyon-core` telemetry: memory, file descriptors, UDP NAT, FakeIP pool, DNS servers, and per-outbound `DialErrorClass` counters |
| `get_anomalies` | `{}` | Lists domains experiencing repeated connection failures over the last 5 minutes |
| `get_flight_failures` | `outbound`, `limit`, `inbound`, `host`, `auth_user`, `since_ms`, `only_failed` | Retrieves recent failed or zero-transfer sessions from Flight Recorder with `error_kind` and `dial_ms` |
| `get_core_logs` | `level`, `limit` | Fetches recent structured `tachyon-core` log entries filtered by severity |
| `capture_blackbox` | `reason` | Captures an anonymized diagnostic Blackbox snapshot to `tmpfs` (zero NAND flash wear) |
| `flush_dns` | `scope` (`cache`, `upstream`, `all`) | Flushes `tachyon-core` DNS response cache and/or upstream resolution cache |
| `reset_outbound` | `tag` (*required*), `close_sessions`, `stalled_only_ms` | Resets/rebinds an outbound (e.g. WireGuard rebind or URLTest probe) and optionally closes stalled streams |

`resources/list` and `resources/read` expose **6 MCP Resources**:
- `tachyon://status` — redacted system and core status snapshot.
- `tachyon://config-plan` — configuration validation and collision plan.
- `tachyon://doctor` — local Doctor diagnostic report.
- `tachyon://health` — live `tachyon-core` health metrics.
- `tachyon://anomalies` — current connection anomaly list.
- `tachyon://fixes-catalog` — quick-fix catalog for the current platform.

### MCP Client Configuration Examples

**HTTP Transport (`POST /mcp`):**

```json
{
  "mcpServers": {
    "tachyon-router": {
      "url": "http://192.168.1.1:1680/mcp",
      "headers": {
        "Authorization": "Bearer YOUR_AGENT_TOKEN"
      }
    }
  }
}
```

**SSH `stdio` Transport:**

```json
{
  "mcpServers": {
    "tachyon-router-ssh": {
      "command": "ssh",
      "args": ["root@192.168.1.1", "tachyon", "mcp"]
    }
  }
}
```

---

[Previous: CLI and Configuration Reference](13-cli-and-config.md) | [Back to Index](README.md)
