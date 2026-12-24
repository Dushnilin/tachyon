# Клиенты, контроль и входящие серверы

[English](../en/ui-03-clients-servers.md) | [К оглавлению](README.md)

В разделе **Клиенты и сеть** собраны четыре экрана редакции **Full**: семейные профили, родительский контроль, гостевой режим и входящие VPN-/прокси-серверы (включая Tailscale). В редакции **Light** эти разделы скрыты, но ранее сохранённые настройки в `tachyon.yaml` остаются нетронутыми.

---

## Клиенты и сеть -> Семейные профили (`profile`)

![Семейные профили и родительский контроль](../images/ru/11-profiles-parental.webp)

Профили группируют домашние устройства (например, «Дети», «Консоль», «IoT»), чтобы применять общие лимиты, SafeSearch и постоянные запреты категорий в одном месте.

| Ключ опции | По умолчанию | Назначение |
|---|---|---|
| `enabled` | `'1'` | Активирует профиль |
| `avatar` | `'child'` | Иконка: `toddler`, `child`, `teen`, `gamer`, `phone`, `laptop`, `family`, `strict`, `iot` |
| `label` | — | Обязательное имя профиля |
| `device_ip` | `[]` | Привязанные LAN-устройства (IP или MAC через единый виджет `local_devices`) |
| `daily_quota_minutes` | `'0'` | Дневной лимит экранного времени (`0..1440` мин; `0` — безлимит) |
| `safe_search` | `'1'` | Принудительный SafeSearch (Google, Yandex, Bing, DuckDuckGo) и строгий режим YouTube через DNS rewrite |
| `block_doh` | `'1'` | Блокировка порта `853` (DoT), известных DoH-адресов и Private Relay для устройств профиля |
| `blocked_domains` | — | Постоянно заблокированные домены (24/7, префиксы `full:`, `keyword:`, `regex:`, `*.`). Над полем есть 6 кнопок-пресетов категорий: `social` (19), `video` (16), `gaming` (15), `adult` (16), `messengers` (15), `shopping` (13) |
| `notify` | `'1'` | Отправка уведомлений в Telegram при исчерпании квоты или попытках обращения к заблокированным доменам |

В таблице профилей выводятся колонки аватара/имени, бейджей `MAC:`/`IP:`, квоты, активных функций (`SafeSearch`, `Anti-Bypass DoH`, счётчик сайтов, Telegram) и статуса.

---

## Клиенты и сеть -> Родительский контроль (`schedule`)

Правила расписания ограничивают или разрешают доступ по времени, дням недели и дневной квоте для семейных профилей или отдельных устройств.

| Ключ опции | По умолчанию | Назначение |
|---|---|---|
| `enabled` / `label` | `'1'` / — | Включение и название правила |
| `profile` / `device_ip` | `[]` | Целевые семейные профили и дополнительные IP/MAC |
| `target` | `'domains'` | Область действия: `domains` (конкретные сайты), `all` (весь интернет и квота), `sections` (выбранные секции маршрутизации) |
| `sections` | `[]` | Выбор секций при `target = 'sections'` |
| `action` | `'block'` | `block` (блокировать в интервале) или `allow` (разрешать **только** в интервале) |
| `_time_mode` | `'always'` | `always` (24/7) или `interval` (по часам) |
| `start_time` / `end_time` | `'22:00'` / `'08:00'` | Интервал `HH:MM`; поддерживается переход через полночь |
| `days` | Пусто (каждый день) | Выбор дней недели (`monday`..`sunday`) |
| `daily_quota_minutes` | `'0'` | Дневная квота минут (`0..1440`) при `target = 'all'` |
| `blocked_domains` | — | Список доменов и те же 6 пресетов категорий (при `target = 'domains'`) |
| `mode` | `'block'` | `block` (чёрный список) или `allow` (белый список — доступны только указанные сайты) |
| `dns_level` | `'1'` | Возвращать `NXDOMAIN` на уровне DNS |
| `notify` | `'0'` | Уведомления в Telegram при срабатывании |

Колонка live-статуса показывает `Disabled`, `Active (Allowed)`, `Active (Blocking)` или `Pending` по текущему времени.

---

## Клиенты и сеть -> Гостевой режим (`guest_mode`)

![Настройки гостевого режима](../images/ru/12-guest-mode.webp)

Позволяет изолировать гостевые устройства от домашней сети и интерфейса роутера, либо перевести сеть в режим **Zero-Trust** (все устройства считаются гостями, кроме доверенных).

| Ключ опции | По умолчанию | Назначение |
|---|---|---|
| `enabled` | `'0'` | Включает гостевой режим |
| `mode` | `'selected'` | `selected` (указанные устройства — гости) или `inverted` (Zero-Trust: все гости, кроме `trusted_devices`) |
| `guest_devices` / `trusted_devices` | `[]` | Списки IP/CIDR/MAC через виджет `local_devices` |
| `isolate_lan` | `'1'` | Изоляция гостей от локальных подсетей (RFC1918 и локального IPv6) |
| `block_router_admin` | `'1'` | Блокировка доступа к LuCI, SSH и API (DHCP и DNS остаются рабочими) |
| `allow_proxy` | `'1'` | Разрешение маршрутизации гостевого трафика через прокси-секции в TProxy-режиме |
| `daily_time_limit` | `'0'` | Дневной лимит минут онлайн (`0..1440`; `0` — безлимит) |
| `daily_traffic_limit` | `'0'` | Дневной лимит трафика (download + upload) в МБ (`0` — безлимит) |
| `start_time` / `end_time` / `days` | `08:00` / `22:00` / все | Окно и дни работы гостевого доступа |
| `notify` | `'1'` | Telegram-уведомления при исчерпании квоты |

---

## Реестр локальных устройств и Per-device CAKE QoS

- **Единый виджет выбора устройств (`local_devices`)** объединяет `luci-rpc.getHostHints`, `getDHCPLeases`, адреса самого роутера (исключаются) и статические записи `dhcp.host`. Отсутствующие в сети клиенты помечаются `(not seen now)`. Виджет используется в профилях, расписаниях, гостевом режиме, условиях, исключениях `excluded_ips`, `game_console_ips` и фильтрах мониторинга.
- **Per-device QoS / CAKE**: управляется из окна **`Трассировка / QoS`** на вкладке **`Аналитика -> Мониторинг сессий`** (`GET /api/diagnostics/device-trace`, `POST /api/devices/qos`).
  - Пресеты для отдельного устройства: `Normal`, `Gaming`, `Bulk`, `Boost` (постоянно), `Boost 15m`, `Boost 30m`, `Boost 60m` (с обратным отсчётом `boost_until` и автовозвратом к базовому профилю).
  - Показывает активный режим движка: `dscp_only` (маркировка DSCP) или `sqm_cake` (`CAKE diffserv4` / `besteffort`).
  - Глобальные параметры SQM задаются в **`Настройки -> Сеть и TUN`** (`smart_queue`, `qos_cake_diffserv`, `qos_inbound_limit_kbps`, `ebpf_dscp_*`).

---

## Клиенты и сеть -> Серверы (Inbound) (`server`)

![Входящие серверы и Tailscale](../images/ru/10-inbound-servers.webp)

Позволяет поднять на роутере до 23 типов собственных входящих серверов и встроенный узел **Tailscale**, выдавать ключи, QR-коды и подписки внешним устройствам.

### Поддерживаемые протоколы (`protocol`, 23 типа)

| Протокол | Ключевые особенности и параметры |
|---|---|
| `tailscale` *(по умолчанию, если доступен)* | Встроенный в `tachyon-core` узел mesh-сети: `tailscale_auth_key`, `tailscale_control_url`, `tailscale_hostname`, `tailscale_advertise_exit_node` (`'1'`), `tailscale_advertise_routes` (subnet router), `tailscale_accept_routes`, `tailscale_ephemeral`, `tailscale_accept_dns` (`'1'`), `tailscale_accept_default_resolvers` (`'1'`), `tailscale_exit_node`, `tailscale_exit_node_allow_lan_access`, `tailscale_relay_server_port`, `tailscale_relay_server_static_endpoints`, `tailscale_auto_firewall` (`'1'`) |
| `vless` | `reality` / `tls` / `none`, `vless_flow` (`none` / `xtls-rprx-vision`), `server_uuid` |
| `shadowsocks` | `aes-128-gcm` (по умолчанию), `aes-256-gcm`, `chacha20-ietf-poly1305`, `xchacha20-ietf-poly1305`, `2022-blake3-*`; плагины `obfs-local`, `v2ray-plugin` |
| `socks` / `http` / `mixed` | Прокси-серверы с опциональной авторизацией (`socks_auth_enabled`, логин и пароль) |
| `vmess` / `trojan` | `tls` / `none`, UUID / пароль, `vmess_alter_id` (`'0'`) |
| `hysteria2` | `tls`, пароль, обфускация `salamander` (`hysteria2_obfs_password`) |
| `awg` | Входящий сервер AmneziaWG `2.0` / `3.0` / `3.1`: адреса, MTU (`1280`), keepalive (`25`), ключи, параметры `jc`/`jmin`/`jmax`, `s1..s4`, `h1..h4`, `i1..i5`, расширенные поля `3.0`/`3.1` |
| `tuic` | `tls`, UUID/пароль, `tuic_congestion_control` (`bbr` / `cubic` / `new_reno`) |
| `anytls` / `naive` / `fptn` | Входящие серверы с TLS и аутентификацией |
| `shadowtls` | `shadowtls_handshake_server` (`www.microsoft.com`), порт `443`, `shadowtls_version` (`3` / `2`) |
| `mieru` | `mieru_transport` (`TCP` / `UDP`), поддержка диапазонов портов (`2012-2022`) |
| `trusttunnel` | `tls`, логин/пароль, `trusttunnel_quic` (`'0'`) |
| `tewfai` | `tcp`/`quic`, `tewfai_inner_cipher`, `tewfai_morph_profile`, `tewfai_pqc_enabled` (`'1'`), `tewfai_handover_enabled` (`'1'`), `tewfai_fec_enabled`, `tewfai_shaper_enabled` (`'1'`), `tewfai_mtu` (`1400`) |
| `masque` | `tls`, пулы `masque_ipv4_pool`/`masque_ipv6_pool`, `masque_mtu` |
| `openconnect` | `openconnect_flavor` (`anyconnect`, `globalprotect`, `nc`, `f5`, `fortinet`, `pulse`), cookie, `urlpath`, MTU, `ip`/`esp`/`dtls` |
| `wdtt` | CSQTT / WDTT v3: `wdtt_mode` (`csqtt`, `csqtt_v1`, `wg`, `raw`, `all`), `wdtt_obfs` (`audio`, `video`, `unified`), пулы IPv4, DNS клиентов, MTU |
| `mtproto` (**+ Telegram WS Proxy**) | `mtproto_secret`, `mtproto_faketls` (`google.com`), **`mtproto_telegram_ws` (`'1'` по умолчанию — прямой мост `wss://kws*.web.telegram.org/apiws` с роутера)**, `mtproto_padding` (`'1'`), `mtproto_concurrency`, `domain_fronting_*`, `mtproto_prefer_ip`, `mtproto_auto_update`, таймауты |
| `json_inbound` | Произвольный JSON-объект входящего подключения (`inbound_json`) |

### Общие поля, транспорты и TLS/Reality

- **Сеть и доступ**: `enabled` (`'1'`), `label`, `server_country` (`'RU'`), `behind_reverse_proxy` (`'0'` — при включении слушает `127.0.0.1`, закрывает WAN-порт в firewall и ставит публичный порт `443`), `open_firewall_port` (`'1'`), `listen` (`0.0.0.0`), `listen_port` (`443`), `public_host`, `public_port`.
- **Маршрутизация клиентов**: `routing_mode` (`rules` — по общим правилам, `direct` — напрямую в WAN, `section` — через выбранную `routing_section`), изоляция от LAN (`isolate_lan_for_users`, список `isolated_users`).
- **TLS / Reality**: `security` (`reality` / `tls` / `none`), `tls_server_name`, `tls_alpn` (`h3`, `h2`, `http/1.1`), пути сертификата/ключа; для Reality — `reality_handshake_server` (`www.microsoft.com`), порт `443`, ключи, `short_id`, `max_time_difference` (`1m`), `client_fingerprint` (`chrome`, `firefox`, `edge`, `safari`, `ios`, `android`, `random`).
- **Транспорты** (`vless`, `vmess`, `trojan`): `tcp`, `ws`, `grpc`, `http`, `httpupgrade`, `kcp` (`srtp`/`utp`/`wechat-video`/`dtls`/`wireguard`/`dns`, `seed`, `congestion`), `quic`, `xhttp` (`mode`: `auto` / `packet-up` / `stream-up` / `stream-one`), плюс `transport_path`, `transport_host`, `transport_hosts`, `transport_service_name`.

### Автонастройка, QR, клиенты и WAN-подписки

- **`Auto-configure`**: одним нажатием опрашивает сетевое окружение (`/usr/bin/tachyon get_router_network_env`), подбирает свободный TCP/UDP порт, определяет публичный IP/DDNS и страну, генерирует все ключи, UUID, сертификаты и параметры обфускации.
- **Окно информации и QR (`ⓘ`)**: выбор адреса (WAN / DDNS / LAN) с предупреждением при работе за CGNAT, увеличение QR по клику, для `awg` — переключение версий (`2.0`, `1.0`, `3.0`, `3.1`, `WireGuard`) и форматов `.conf` / `vpn://`; для `fptn` — `Link` / `Token`.
- **Мультипользовательский режим (Full, 16 протоколов)**: добавление пользователей с квотой трафика (GiB), сроком действия (`No expiry`, `+7/30/90 days`), статусами (`active`, `expired`, `quota_exceeded`, `disabled`), сбросом трафика, вкл/выкл, персональным QR/подпиской и скачиванием `.conf`.
- **Серверные подписки (`Configure subscription`)**: `server_subscription_enabled`, `server_subscription_host`, `server_subscription_scheme` (`https` / `http`), `server_subscription_port` (`443`), `server_subscription_format` (`base64` / `plain`), `server_subscription_mode` (`all` / `selected`), `server_subscription_servers`, 64-hex `server_subscription_token` с кнопкой ротации. Выдаёт URL `<scheme>://<host>:<port>/cgi-bin/tachyon-sub/<token>?format=<format>`.
- **Изолированная WAN HTTPS публикация (`sub_wan`)**: публикует исключительно путь `/sub/<token>` через отдельный экземпляр uHTTPd и правило firewall (`server_sub_wan_enabled`, `server_sub_wan_domain`, `server_sub_wan_port` `8449`, `server_sub_wan_cert`, `server_sub_wan_key`).

---

[Предыдущая: Маршруты](ui-02-routing.md) | [К оглавлению](README.md) | [Следующая: Аналитика (Диагностика и Мониторинг)](ui-04-analytics.md)
