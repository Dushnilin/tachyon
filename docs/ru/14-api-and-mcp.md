# Agent REST API и MCP-сервер

[English](../en/14-api-and-mcp.md) | [К оглавлению](README.md)

Tachyon 2.0 предоставляет машиночитаемый **Agent REST API** и полноценный сервер **Model Context Protocol (MCP)** по протоколу JSON-RPC 2.0 для автоматизации, внешнего мониторинга и подключения ИИ-агентов.

## Аутентификация и безопасность (`src/api.rs`)

По умолчанию в настройках включена аутентификация веб-панели (`panel_auth_enabled = true`), поэтому запросы к `/api/*` и HTTP `/mcp` без учётных данных отклоняются с кодом `401 Unauthorized`. Поддерживаются следующие механизмы авторизации:

1. **Bearer-токен Agent API**: заголовок `Authorization: Bearer <agent_api_token>`, где токен настроен в `settings.agent_api_token`. Секретные ключи в ответах API автоматически редактируются как `[REDACTED]`.
2. **Сессия веб-интерфейса**: cookie `tachyon_session`, полученная через `POST /api/login`.
3. **Локальный IPC-токен**: заголовок `X-Tachyon-Local-Token` из `runtime_state_dir()/ipc.token` (для локальных вызовов CLI к демону).
4. **Доступ из Tailnet / без авторизации**: клиенты сети Tailscale (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`) допускаются при включённой опции `tailscale_web_access`; прямой доступ без токена с `localhost`/LAN работает только при явно отключённой авторизации (`panel_auth_enabled = false`).

Дополнительно проверяются политика `Guest Mode` (`403 Access denied by Guest Mode policy` для гостевых клиентов) и CORS / заголовок `Origin` (`settings.cors_origins`, preflight `OPTIONS`). Для совместимости со старыми скриптами также работает алиас `/cgi-bin/tachyon-agent/*` -> `/api/agent/v1/*`.

> [!IMPORTANT]
> Поля учётных данных (`agent_api_token`, `clash_api_secret`, `server_subscription_token`, `new_password`, `admin_pass_hash`, `admin_pass_salt`, `session_secret`, `panel_auth_enabled`, `panel_auth_mode`) защищены от перезаписи через массовое сохранение настроек в обход специализированных процедур.

## Эндпоинты Agent REST API (`/api/agent/v1/*`)

- `GET /api/agent/v1/openapi.json` — базовый манифест OpenAPI 3.1.0 (метаданные сервиса и текущая версия API).

### Основные эндпоинты

| Метод и путь | Назначение |
|---|---|
| `GET /api/agent/v1/health` | Краткий статус доступности сервиса и ядра |
| `GET /api/agent/v1/snapshot` | Срез текущего состояния роутера и служб |
| `GET /api/agent/v1/config` | Текущая конфигурация с маскированием секретных полей (`[REDACTED]`) |
| `POST /api/agent/v1/config/plan` | План валидации конфигурации и выявление конфликтов (аналог `GET /api/diagnostics/config-plan`) |
| `POST /api/agent/v1/config/set` | Применение изменений параметров настроек |
| `GET /api/agent/v1/diagnose` | Полный диагностический отчёт (`Doctor`) |
| `POST /api/agent/v1/ai-doctor` | Запуск анализа AI Doctor |
| `POST /api/agent/v1/ai-doctor/fix` / `/heal` | Применение автоматического исправления по диагностике |
| `GET /api/agent/v1/route/explain` | Трассировка маршрута по целевому домену, порту, протоколу и IP клиента |
| `POST /api/agent/v1/domain/add` | Быстрое добавление домена (`domain`) в выбранную секцию (`section_id`) |
| `POST /api/agent/v1/section/toggle` | Включение или выключение секции маршрутизации |
| `POST /api/agent/v1/reload` / `/restart` | Пересборка конфигурации и перезапуск/reload `tachyon-core` |
| `GET /api/agent/v1/logs` | Последние структурированные логи сервиса и ядра |
| `GET /api/agent/v1/support-bundle` | Формирование отладочного пакета `support_bundle` |
| `GET /api/agent/v1/known-good` | Состояние последнего рабочего снимка конфигурации (`LKG`) |
| `GET /api/agent/v1/docs/search` | Поиск по встроенной базе знаний роутера |

На том же порту (`1680`) обслуживаются маршруты веб-приложения и сервисные эндпоинты:
- **Аутентификация**: `/api/auth/status`, `/api/login`, `/api/logout`, `/api/auth/credentials`.
- **YAML-конфиг и overlay**: `GET /api/config/yaml`, `POST /api/config/yaml/validate`, `PUT /api/config/yaml`.
- **Selective eBPF TC**: `GET /api/ebpf/status`, `GET/DELETE /api/ebpf/stats`, `GET/PUT/POST /api/ebpf/policy`, `GET/PUT/POST /api/ebpf/dscp`.
- **WebRTC STUN / DERP-исключения**: `GET/POST /api/webrtc/stun-exceptions`, `GET /api/webrtc/stun-exceptions/status`, `POST /api/webrtc/stun-exceptions/refresh-derp`.
- **Привязка роутера (`device-enroll`), transfer tickets и Recovery Bundle**: `GET /api/device-enroll/status`, `POST /api/device-enroll/start|poll|sync|offline-request|import-bundle`, `DELETE /api/device-enroll`; `GET/POST /api/ticket/export`, `POST /api/ticket/import`; `GET/POST /api/recovery/bundle`, `POST /api/recovery/verify`.
- **Amnezia Premium и WARP Auto**: `POST /api/outbounds/amnezia-premium/inspect`, `POST /api/outbounds/amnezia-premium/sync`; `GET /api/warp-auto/status|services|export`, `POST /api/warp-auto/scan|cancel|reset|pin|deploy`.
- **Диагностика, Self-Heal, потоки WebSocket**: `/api/diagnostics/core-health`, `anomalies`, `flight-failures`, `blackbox`, `blackbox/capture`, `blackbox/<id>`, `incidents`, `remediation/execute`, `fixes-catalog`, `doctor/fix`, `self-heal/status`, `self-heal/reset-backoff`, `device-trace`, `bugreport`, `service-health`, `preview-section-reorder`, `desync/scoreboard`, `desync/checkpoint/status|save`, `speedtest/start|status|cancel`, `mtu-scan`, `leak-check`, `dns-bench`, `fuzzer`, `sni-scan`, `unlock-probe`, `failover`, `failover-restore`, `known-good/promote`, `known-good/rollback`; `/api/core/kick`, `/api/core/route-recheck`, `/api/core/memory-trim`, `/api/core/connections/close-filtered`; WebSocket: `/api/core/ws/traffic`, `/api/core/ws/connections`, `/api/core/ws/logs`.
- **Устройства, QoS, временные правила, серверы, DNS и обновления**: `/api/config/history`, `/api/config/history/rollback`, `/api/snapshots*`, `/api/backup`, `/api/restore`, `/api/devices/meta`, `/api/devices/assign`, `GET/POST /api/devices/qos`, `POST /api/devices/wol`, `POST /api/devices/limit`, `GET/POST /api/routing/temp-overrides`, `POST /api/routing/temp-overrides/clear`, `/api/profiles/quota`, `/api/dns/block-stats`, `/api/dns/block-stats/clear`, `POST /api/dns/hosts/update`, `/api/components/*`, `/api/releases`, `/api/updates/*`, `GET/POST /api/updates/safe-update/status|confirm|rollback`, `/api/jobs`, `/api/telemetry`, `/api/bootstrap`, `/api/core/connections`; медиа-сервисы *(Full)*: `GET/POST /api/stream/status|action|settings`, `GET /api/tv-skip/status|discover`, `POST /api/tv-skip/action|settings|pair|devices/toggle|devices/delete`; серверные подписки и пакетные клиенты: `/sub/:token`, `/cgi-bin/tachyon-sub/:token`, `/api/servers/clients/batch`, `GET/POST /api/servers/sub-wan/status|apply`.
- **Сценарии маршрутизации (`Tachyon 2.0.3+` / `v2.0.3-beta.8+`, ядро `>= 0.7.5`, Full и Light)**:
  - `GET /api/routing-profiles` — список сценариев, активный профиль, причина, статус аплинка и `mwan3`;
  - `POST /api/routing-profiles/save` — сохранение и применение списка сценариев (`profiles`, `mode`);
  - `POST /api/routing-profiles/activate` — переключение (`{"profile": "<slug|auto>"}`);
  - `POST /api/routing-profiles/mwan3-hook` — установка/удаление хука `/etc/mwan3.user` (`{"enabled": true|false}`);
  - `POST /api/routing-profiles/mwan3-event` — обработка события смены интерфейса от `mwan3` (`{"action": "...", "interface": "..."}`).

### Эндпоинты Keenetic: политики и RCI-токен

Только на Keenetic (Entware). Позволяют UI и внешним агентам выбирать устройства по политикам Keenetic и управлять токеном доступа к RCI.

| Метод и путь | Назначение |
|---|---|
| `GET /api/keenetic/policies` | Снимок политик Keenetic (id, описание, MAC, число хостов) с признаками свежести/ошибки |
| `GET /api/keenetic/rci-token` | Статус RCI-токена: есть ли он, валиден ли (без возврата самого токена) |
| `POST /api/keenetic/rci-token` | Записать, очистить или удалить RCI-токен |

`GET /api/keenetic/policies` — живой резолв через RCI (`/rci/show/ip/policy` + `/rci/show/ip/hotspot`). `ok`/`token_ok` равны `true` только при успешном live-обновлении; при любой ошибке (нет/невалиден токен, сеть, разбор) возвращается `ok = token_ok = false`, а `cached = true` с последним удачным снимком (или пустым списком):

```json
{
  "ok": true,
  "token_ok": true,
  "error": null,
  "cached": false,
  "updated_at": 1734000000,
  "policies": [
    { "id": "Policy1", "description": "Tachyon", "macs": ["aa:bb:cc:dd:ee:01"], "host_count": 1 },
    { "id": "Policy2", "description": "Kids", "macs": ["11:22:33:44:55:66", "66:55:44:33:22:11"], "host_count": 2 }
  ]
}
```

```json
{ "ok": false, "token_ok": false, "error": "unauthorized", "cached": true, "updated_at": 1734000000, "policies": [] }
```

`GET /api/keenetic/rci-token` — никогда не возвращает токен в открытом виде:

```json
{ "ok": true, "keenetic": true, "has_token": true, "valid": true, "error": null }
```

`POST /api/keenetic/rci-token` принимает JSON-тело `{"token": "..."}` (записать), `{"token": ""}` или `{"remove": true}` (очистить/удалить). Токен пишется в `/opt/etc/tachyon-rci.token` с правами `600`:

```sh
curl -fsS -H "Authorization: Bearer YOUR_AGENT_TOKEN" -H "Content-Type: application/json" \
  -d '{"token":"YOUR_RCI_TOKEN"}' http://192.168.1.1:1680/api/keenetic/rci-token
# → {"ok": true, "has_token": true, "valid": true}

curl -fsS -H "Authorization: Bearer YOUR_AGENT_TOKEN" -H "Content-Type: application/json" \
  -d '{"remove":true}' http://192.168.1.1:1680/api/keenetic/rci-token
# → {"ok": true, "has_token": false, "valid": false}
```

На платформе, отличной от Keenetic, оба маршрута `rci-token` отвечают `{"ok": false, "keenetic": false, "error": "not_keenetic"}`; `GET /api/keenetic/policies` отвечает `{"ok": false, "token_ok": false, "error": "not_keenetic", "cached": true, "updated_at": 0, "policies": []}` (без поля `keenetic`).

### Имена узлов с эмодзи и пробелами в Clash API

При обращении напрямую к Clash API (`127.0.0.1:9090`) имя прокси или группы балансировки, содержащее пробелы, флаг-эмодзи или кириллицу, необходимо предварительно кодировать по RFC 3986 (URL-encoding). Некодированные символы в пути HTTP-запроса отклоняются парсером HTTP.

```sh
NODE_RAW="🇳🇱 Netherlands-1"
NODE_ENC=$(printf '%s' "$NODE_RAW" | jq -sRr @uri)
curl -fsS -H "Authorization: Bearer YOUR_CLASH_SECRET" \
  "http://127.0.0.1:9090/proxies/${NODE_ENC}/delay?timeout=5000&url=https://www.gstatic.com/generate_204"
```

### Пример `curl`-запросов

Проверка состояния и трассировка маршрута:

```sh
curl -fsS -H "Authorization: Bearer YOUR_AGENT_TOKEN" \
  http://192.168.1.1:1680/api/agent/v1/health

curl -fsS -H "Authorization: Bearer YOUR_AGENT_TOKEN" \
  "http://192.168.1.1:1680/api/agent/v1/route/explain?target=example.com&client_ip=192.168.1.10"
```

## Встроенный MCP-сервер (`src/mcp.rs`)

Tachyon 2.0 поддерживает два транспорта протокола **Model Context Protocol (JSON-RPC 2.0)**:

1. **HTTP**: `POST http://<router>:1680/mcp` или `POST http://<router>:1680/api/agent/v1/mcp` (с заголовком `Authorization: Bearer <token>`).
2. **Stdio (через SSH или локально)**: `tachyon mcp`.

### Полный перечень всех 12 MCP-инструментов и 6 ресурсов

Вызов `tools/call` принимает как точные имена инструментов, так и имена с опциональным префиксом `tachyon_` (например, `tachyon_get_status`):

| Инструмент | Аргументы (`inputSchema`) | Назначение |
|---|---|---|
| `get_status` | `{}` | Возвращает обезличенный статус системы, ядра `tachyon-core` и отчёт Doctor |
| `route_explain` | `target` (*обязателен*), `client_ip`, `port`, `protocol`, `inbound`, `auth_user` | Моделирует выбор маршрута через активные секции и условия (и живой `route-check` ядра) |
| `config_plan` | `{}` | Валидирует текущую конфигурацию и проверяет коллизии правил |
| `apply_quick_fix` | `fix_id` (*обязателен*), `dry_run`, `force` | Применяет автоисправление (или предпросмотр `dry_run`) с верификацией «до и после» |
| `run_doctor_repair` | `allow_config`, `fix_ids` | Запускает Doctor (`17` проверок) и применяет верифицированные исправления в каузальном порядке |
| `get_core_health` | `{}` | Живая телеметрия `tachyon-core`: память, файловые дескрипторы, UDP NAT, пул FakeIP, DNS-серверы и ошибки `DialErrorClass` по каждому выходу |
| `get_anomalies` | `{}` | Возвращает домены с повторяющимися ошибками соединения за последние 5 минут |
| `get_flight_failures` | `outbound`, `limit`, `inbound`, `host`, `auth_user`, `since_ms`, `only_failed` | Последние неудачные или нулевые сессии из Flight Recorder с полями `error_kind` и `dial_ms` |
| `get_core_logs` | `level`, `limit` | Свежие структурированные логи `tachyon-core`, отфильтрованные по уровню важности |
| `capture_blackbox` | `reason` | Снимает анонимизированный диагностический снимок Blackbox в `tmpfs` (без записи во flash) |
| `flush_dns` | `scope` (`cache`, `upstream`, `all`) | Очищает кэш DNS-ответов и/или кэш адресов upstream-резолверов |
| `reset_outbound` | `tag` (*обязателен*), `close_sessions`, `stalled_only_ms` | Перезапускает/перепривязывает исходящий узел (например, WireGuard rebind / Urltest probe) и при необходимости сбрасывает зависшие потоки |

Также поддерживаются методы `resources/list` и `resources/read` для **6 MCP-ресурсов**:
- `tachyon://status` — сводка состояния системы и ядра.
- `tachyon://config-plan` — план валидации конфигурации и коллизий.
- `tachyon://doctor` — отчёт локальной диагностики.
- `tachyon://health` — телеметрия здоровья ядра `tachyon-core`.
- `tachyon://anomalies` — текущие аномалии соединений.
- `tachyon://fixes-catalog` — каталог быстрых исправлений для текущей платформы.

### Примеры подключения MCP-клиента

**Через HTTP (`POST /mcp`):**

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

**Через SSH `stdio`:**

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

[Предыдущая: Справочник CLI и конфигурации](13-cli-and-config.md) | [К оглавлению](README.md)
