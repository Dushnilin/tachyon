# Маршруты: Секции, Узлы, Условия и Балансировщики

[English](../en/ui-02-routing.md) | [К оглавлению](README.md)

Раздел **Маршруты** объединяет 4 взаимосвязанных экрана, построенных по слоям:

1. **Узлы и подписки** (Layer 1 и Layer 2) — откуда брать подключения (источники и группы серверов).
2. **Условия трафика** — кого и какой трафик отбирать (домены, списки `.trs`, IP, устройства, порты, протоколы).
3. **Балансировщики** — как выбирать лучший или резервный узел из пула.
4. **Секции маршрутов** — итоговые правила, связывающие условия с действием и узлами.

> [!TIP]
> Базовую концепцию приоритетов и архитектуры см. в главах [Исходящие источники](03-outbounds-protocols.md) и [Секции, условия, .trs и балансировщики](04-routing-sections-balancers.md). Здесь приведён полный разбор каждого экрана и каждого поля формы.

---

## A. Маршруты -> Секции маршрутов

![Список секций маршрутизации](../images/ru/03-sections.webp)

Секции проверяются строго **сверху вниз** — первое совпавшее правило определяет маршрут соединения (порядок меняется перетаскиванием).

- **Тулбар экрана**: поиск, фильтры по типам (`all`, `proxy`, `dpi` и др.), `Быстрый мастер настройки`, кнопка переключения пресета исключения игровых античитов (`sec_anticheat_bypass`: `gaming_mods_stats`, `faceit`, `epicgames`, `riot`, `cs2_dota2`), кнопка **`+ Добавить секцию`**.
- **Карточка / строка секции**: переключатель `enabled`, чипы условий, подключённых источников и балансировщиков, кнопки **`Правила`** (предпросмотр итоговых правил), **`Клон`**, **`Изменить`**, **`Удалить`**.
- **Routing Rule Tracer**: под списком секций встроен виджет трассировки цели (поле домена/IP, кнопки `Trace` и `Clear`).

### Доступные действия секции (`action`)

| Значение `action` | Назначение |
|---|---|
| `connection` *(по умолчанию)* | Направляет трафик в выбранные источники (`outbound_source_refs`), группы (`outbound_group_refs`) и балансировщики (`balancer_refs`) |
| `group` | Плоская встроенная `urltest`-группа из других секций (`group_members`) |
| `bypass` | Прямой выход через WAN без туннелирования |
| `block` | Блокировка совпадающего трафика |
| `dns` | Выделенная DNS-секция со своими серверами и режимом upstream |
| `hosts` | Секция фильтрации DNS и подмены адресов (статические записи `dns_hosts` и подписки на списки блокировки) |
| `desync` | Нативная пакетная десинхронизация в `tachyon-core` без внешнего сервера |
| Прямые протоколы | Встроенная настройка протокола прямо в секции: `awg`, `warp`, `fptn`, `openvpn`, `anytls`, `snell`, `mieru`, `naive`, `masque`, `shadowtls`, `trusttunnel`, `tewfai`, `csqtt`, `wdtt`, `openconnect` |

### Подвкладка «Настройки» (`settings`)

#### Основные поля и выбор серверов

| Ключ опции | По умолчанию | Назначение и когда менять |
|---|---|---|
| `enabled` | `'1'` | Включает или отключает секцию без удаления правил |
| `hidden` | `'0'` | Скрывает секцию на Дашборде, оставляя её рабочей в маршрутизации |
| `label` | — | Понятное название секции в UI, мониторинге и Telegram-боте |
| `icon_domain` | — | Домен для загрузки `favicon.ico` или значение `svg` |
| `outbound_source_refs` | `[]` | Список источников из пула `Узлы и подписки` в порядке приоритета |
| `outbound_group_refs` | `[]` | Подключённые группы серверов Layer 2 (`outbound_group`) |
| `balancer_refs` | `[]` | Прикреплённые балансировщики; кнопка `⚙` рядом открывает вложенные переопределения (фильтр узлов или уровни `priority`) только для этой секции |
| `section_selection_mode` | `'auto'` | `auto` (автовыбор), `priority_failover` (уровни резервирования), `default` (ручной селектор) |
| `selector_auto_failover` | `'0'` | Автоматический переход на рабочий узел, если выбранный вручную перестал отвечать |
| `section_health_url` | `https://www.gstatic.com/generate_204` | URL проверки здоровья при `section_selection_mode = 'priority_failover'` |

#### Сужение пула и фильтр отображения на Дашборде

- **Фильтр пула секции (`section_filter_mode`)**: `disabled` (по умолчанию), `exclude`, `include`, `mixed`. Использует списки `section_include_prefixes` / `section_exclude_prefixes`, `section_include_countries` / `section_exclude_countries`, `section_include_regex` / `section_exclude_regex`. Позволяет из одной общей подписки выделить, например, только европейские узлы для видео и только быстрые узлы с низким пингом для игр.
- **Фильтр показа на Дашборде (`dashboard_filter_mode`)**: управляет видимостью узлов в карточке секции на главном экране (`dashboard_detect_server_country` по умолчанию `flag_emoji`, `dashboard_hide_na_servers`, списки `dashboard_include_*`/`dashboard_exclude_*` по странам, именам, regex, группам, протоколам, транспортам, security и портам) с живым предпросмотром `_dashboard_server_filter_preview`.

#### Специальные поля для `group`, `dns`, `hosts` и `desync`

- **`action = 'group'`**: `group_members`, `interrupt_exist_connections` (`'1'`), `check_interval` (`'3m'`), `tolerance` (`'50'`), `testing_url` (`https://www.gstatic.com/generate_204`), `idle_timeout` (`'30m'`).
- **`action = 'dns'`**: `dns_type` (`udp` / `doh` / `dot` / `doq`), `dns_server`, `dns_upstream_mode` (`parallel` / `sequential` / `fastest`), `dns_use_wan` (`'0'`), `disable_fakeip` (`'0'`), `dns_detour_enabled` (`'0'`) + `dns_detour_section`.
- **`action = 'hosts'`**: `dns_hosts` (статические записи), `hosts_list_urls` (ссылки на списки фильтрации/adblock), `hosts_list_auto_update` (`'0'`), `hosts_list_update_interval` (`'24h'`).
- **`action = 'desync'`**: `desync_preset` (`'auto'`, `fake_split`, `multi_split`, `tlsrec`, `disorder`, `split`, `fake`, `oob`, `custom`), `desync_mode` (`'fake_split'`), `desync_fooling`, `desync_auto_tune` (`'1'`), `desync_split_pos` (`midsld`), `desync_fake_ttl` (`4`), `desync_fake_sni` (`ya.ru`, `padencap`, `rndsni`), `desync_repeats` (`2`), `desync_split_delay_ms` (`2`), `desync_tlsrec_first` (`'0'`), `desync_seqovl`, `_clienthello_preview`, `desync_syndata`, `desync_wsize`, `desync_ipfrag`, `desync_udplen`, параметры UDP (`desync_udp_fake` `'1'`, `desync_udp_repeats` `'4'`, `desync_udp_fake_payload` `'0x0001'`, `desync_udp_out_range` `'1-2'`, `desync_udp_keep_socket`, `desync_udp_fake_ttl` `'3'`), `desync_opts` и панель доменов `desync_domains_panel`.

#### Сетевые опции и политика сбоев (`fail_policy`)

| Ключ опции | По умолчанию | Назначение |
|---|---|---|
| `interfaces` | — | Привязка секции к конкретному исходящему сетевому интерфейсу |
| `outbound_detour_enabled` / `outbound_detour_section` | `'0'` | Каскадный выход: трафик секции сначала направляется через другую секцию |
| `sort_by_latency` | `'0'` | Сортировка списка узлов по измеренной задержке |
| `packet_encoding` | `''` (Auto) | Кодирование UDP-пакетов: `xudp`, `packetaddr` или `disabled` |
| `mixed_proxy_enabled` / `mixed_proxy_port` | `'0'` | Локальный HTTP/SOCKS5 порт секции для ручных клиентов (плюс `mixed_proxy_auth_enabled`, логин и пароль) |
| `resolve_real_ip_for_routing` | `'0'` | Принудительное разрешение домена в реальный IP перед маршрутизацией |
| `fail_policy` | `'keep'` | Поведение при отказе всех узлов секции: `keep` (ждать восстановления), `block` (Fail-Closed / kill-switch), `direct` (Fail-Open напрямую через WAN) |
| `fail_policy_urls` | `generate_204` | Список URL для проверки работоспособности секции |
| `fail_policy_timeout` | `3000` мс | Таймаут пробы (`500..30000`) |
| `fail_policy_threshold` / `fail_policy_recover_threshold` | `3` / `2` | Число подряд ошибок для срабатывания и успехов для возврата |
| `fail_policy_cooldown` | `60` с | Пауза перед повторной сменой состояния (`0..86400`) |
| `fail_policy_check_direct` | `'1'` | Проверять ли доступность цели напрямую (только при `fail_policy = 'direct'`) |
| `fail_policy_check_interval` / `fail_policy_recover_interval` | `15` с / `60` с | Интервалы проверок в рабочем и аварийном состоянии |
| `fail_policy_expected_status` | `204` | Ожидаемый HTTP-код ответа |

### Подвкладка «Условия» (`conditions`)

| Группа / Ключ | По умолчанию | Назначение |
|---|---|---|
| `condition_refs` | `[]` | Подключённые условия из раздела `Условия трафика` |
| `condition_operator` | `'or'` | Логика объединения выбранных условий: `or`, `and` или `not` |
| `condition_expression` | — | Произвольное булево выражение со скобками (например `baned_domains AND my_devices`); ниже отображается `_condition_logic_preview` |
| `geoip_mode` / `geoip_country` | `exclude` (`include` для `bypass`/`block`) | Фильтрация по странам GeoIP (`exclude`, `include`, `exclude_direct`, `include_all`) и списку ISO-кодов |
| `domain` / `user_domains` / `ip_cidr` | — | Домены, автодобавленные домены и целевые подсети прямо в секции |
| `community_lists` / `community_subnets` | — | Пресеты списков из `tachyon-lists` (`.trs`) и учёт их подсетей |
| `rule_set` / `_dns_rule_set` | — | URL или локальные пути наборов `.trs` (по умолчанию), `.srs`, `.json`, `.lst`, `.txt` |
| `domain_ip_lists` / `_dns_domain_ip_lists` | — | Списки формата `.lst` |
| `global_rules` | — | Эксклюзивные глобальные правила (изымаются из прочих секций) |
| `source_ip_cidr` / `source_macs` | — | Ограничение действия секции конкретными LAN-устройствами |
| `fully_routed_ips` | — | Безусловная маршрутизация всего трафика указанных IP-устройств |
| `excluded_ips` / `exclude_subnets` / `excluded_domains` | — | Исключения по клиентам, целевым подсетям и доменам (`full:`/`domain:`/`keyword:`/`regex:`) |
| `ports` / `dscp` | — | Фильтры по портам назначения и меткам DSCP |
| `protocol` / `excluded_protocol` | — | Фильтры по протоколам (`bittorrent`, `quic`, `stun`, `dns`, `http`, `tls`, `ssh`, `rdp`, `tcp`, `udp`, `icmp`) |
| `source_inbounds` | — | Захват трафика клиентов, подключённых к выбранным входящим серверам |
| `default_interface_address` / `interface_address` | — | Подсети интерфейсов (`eth1=192.168.1.0/24`) |
| `match_all` | `'0'` | Захват всего неперехваченного трафика (обычно ставится последней секцией) |
| `routed_dns_enabled` / `routed_dns_use_global` / `routed_dns_type` / `routed_dns_server` | `'0'` | Индивидуальные DNS-серверы для доменов именно этой секции |
| `server_domain_rules` | — | Привязка конкретных доменов к конкретному серверу внутри секции |
| `anycast_ip_overrides` | — | Принудительная привязка `domain=IP` для Anycast-сервисов |
| `source_hostnames` / `source_policies` | — | Отбор по именам LAN-устройств или политикам доступа **Keenetic** |
| `clash_modes` | — | Привязка секции к выбранному глобальному режиму (`rule`, `global`, `direct` или пользовательскому) |
| `mode_overrides_json` | — | Виджет сценариев маршрутизации (Резервный WAN / `mwan3` / «Белые списки»): `inherit`, `section`, `direct`, `disable`, `block` |
| `use_inline_ruleset` / `override_address` / `override_port` / `udp_timeout` | — | Встраивание мелких списков как `inline`, подмена адреса/порта назначения и таймаут UDP |

### Подвкладки «Серверы» и «Ручная настройка» (`action = 'awg'`)

Появляются только для секций с прямым типом `action = 'awg'`:
- **`Серверы`**: кнопки `_generate_warp` (1-клик генерация WARP) и `_load_awg_conf` (импорт `.conf`), список `selector_amnezia_configs`.
- **`Ручная настройка`**: адрес туннеля (`awg_local_address`), ключи (`awg_private_key`, `awg_peer_public_key`, `awg_preshared_key`), адрес и порт (`awg_server_address`, `awg_server_port`), `awg_mtu` (`1280`), `awg_keepalive` (`25-35`), `awg_version` (`2.0` по умолчанию, `3.0`, `3.1`), параметры обфускации (`awg_jc`, `awg_jmin`..`awg_itime` и др.), а для `3.1` — `awg_random_trailers` и `awg_disable_cookies`.

---

## B. Маршруты -> Узлы и подписки

![Пул исходящих источников и подписок](../images/ru/04-outbounds.webp)

Здесь создаются переиспользуемые подключения (**Layer 1: `outbound_source`**), объединяются в группы (**Layer 2: `outbound_group`**) и проверяются через встроенный пробер.

- **Тулбар экрана**: фильтры (`all`, `subscription`, `links`, `tunnels`, `dpi`), **`Обновить все подписки`**, **`Подключить через Telegram`** (онлайн-привязка DPoP/deep-link по `tachyon://invite/...` и офлайн-обмен файлами `.tachyon-req` / `.tachyon-bundle` с проверкой отпечатка `TP-XXXX-...`), `Быстрый мастер настройки`, **`+ Добавить источник`**.
- **Действия на карточке источника**: `Обновить` (для `subscription`), `Синхр.` (для `amnezia_premium`), раскрытие списка серверов, `Клон`, `Изменить`, `Удалить`.

### Все поддерживаемые типы источников (`source_type`, 26 типов)

| Тип | Назначение |
|---|---|
| `subscription` *(по умолчанию)* | Удалённая подписка по URL (Base64, JSON, YAML, обёрнутые ссылки), автообновление и фильтры |
| `proxy_links` | Список share-ссылок по одной на строку |
| `amnezia_config` | Импорт контейнеров `vpn://` и файлов `.conf` |
| `amnezia_premium` | Нативный клиент Amnezia Premium (встроенный шлюз + RSA + S3 failover, проверка ключа и синхронизация локаций) |
| `awg` | Ручная конфигурация AmneziaWG `2.0` / `3.0` / `3.1` |
| `warp` | Cloudflare WARP с ручными или сгенерированными ключами |
| `warp_auto` *(Full)* | Автоматический подбор рабочих эндпоинтов WARP (AWG/MASQUE/WG) со слотами и фильтрами сервисов |
| `fptn` | Туннель FPTN по токену доступа |
| `openvpn` | Клиент OpenVPN (`.ovpn`, сертификаты, `data_ciphers`) |
| `anytls`, `naive`, `mieru`, `snell` | Прямые подключения соответствующими протоколами |
| `masque` | HTTP/3 / HTTP/2 туннелирование MASQUE (включая мультиимпорт JSON) |
| `openconnect` | Совместимость со шлюзами OpenConnect / AnyConnect / GlobalProtect / Fortinet / Pulse |
| `shadowtls`, `trusttunnel`, `tewfai` | Обёртка ShadowTLS, TrustTunnel и постквантовый TewFai |
| `csqtt`, `wdtt` | Ретрансляционный транспорт CSQTT / WDTT v3 с поддержкой TURN и VK-хэшей звонков |
| `mtproto` | MTProto-прокси и встроенный мост **Telegram WS Proxy** |
| `tor`, `tailscale` | Встроенный клиент Tor (SOCKS5 `9050`) и исходящий узел Tailscale |
| `interface` | Выход через уже существующий интерфейс роутера (`wg0`, `tun0`, `eth1` и др.) |
| `desync` | Нативный локальный модификатор исходящих пакетов в `tachyon-core` |
| `outbound_json` | Сырой JSON-объект или массив исходящих подключений ядра |

### Вкладка «Настройки источника» (`general`)

![Окно редактирования источника](../images/ru/05-outbound-modal.webp)

Общие поля для всех типов: `enabled` (`'1'`), `hidden` (`'0'`), `name`, `source_type`, просмотр привязок `_used_in`, обратная привязка к секциям (`_target_sections`) и группам (`_target_groups`).

Особенности наиболее популярных типов:

- **`subscription`**: `url`, `merged_subscription_ids` (объединение подписок), цветной префикс узлов (`prefix_nodes`, `node_prefix`, `node_prefix_bg`, `node_prefix_color`), `subscription_update_enabled` (`'1'`), `subscription_update_interval` (`'1h'`), `subscription_update_jitter` (`''` / `'15%'` / `'25%'` / `'40%'`), `download_via_proxy_enabled` + `download_via_proxy_section`.
- **`amnezia_premium`**: `amnezia_premium_key` (`vpn://...`) + кнопка **`Проверить ключ`** (`/api/outbounds/amnezia-premium/inspect`), `amnezia_premium_protocol` (`auto` / `awg` / `vless` / `all`), переопределение `_amnezia_premium_overrides` (`amnezia_premium_endpoint`, `amnezia_premium_public_key`), статус с кнопками **`Синхронизировать сейчас`** и ротации устройства (`rotate_device: true`).
- **`warp_auto` (Full)**: `warp_auto_protocol` (`auto` / `awg20` / `awg31` / `masque` / `masque-h2` / `wg`), `warp_auto_count` (`3`, `1..16`), `warp_auto_interval_mins` (`360`), `warp_auto_services`, `warp_auto_match_mode` (`and` / `any`), `warp_auto_resource_tier` (`low` / `standard` / `high`). Интерактивная панель слотов умеет сканировать, отменять, сбрасывать, закреплять узлы, отправлять их в балансировщик `urltest` или секцию и делать безопасный экспорт без ключей.
- **`mtproto` (Telegram WS Proxy)**: при `mtproto_telegram_ws = '1'` (по умолчанию) работают `mtproto_ws_fallback` (`direct` / `reject`), `mtproto_ws_path` (`/apiws`) и `mtproto_ws_dc_ips` (`2=149.154.167.220, 4=149.154.167.91`); при `'0'` выбирается классический `mtproto_transport` (`intermediate`, `padded_intermediate`, `abridged`, `full`) и секрет.
- **`csqtt` и `wdtt`**: режимы `csqtt`, `csqtt_v1`, `wg`, `raw`; обфускация `audio`/`video`/`unified`; `csqtt_hashes` (ссылки `https://vk.com/call/join/...` и хэши звонков VK TURN); `csqtt_turn_transport` (`auto`/`tcp`/`udp`/`tcp_tls`/`tls`), `csqtt_turn_server`/`urls`/`username`/`password`; `csqtt_vk_auth_mode` (`vkcalls`, `legacy`, `cookie`, `oneme`, `max`, `yandex`, `telemost`), `csqtt_vk_cookie`, `csqtt_vk_client_ids`; `csqtt_mtu` (`1350`), `csqtt_chunk1` и параметры WG.
- **`awg`**: `awg_version` (`2.0` / `3.0` / `3.1`), ключи, `awg_mtu` (`1408`), `awg_keepalive` (`25`), `awg_jc`/`jmin`/`jmax`, `s1..s4`, `h1..h4`, `i1..i5`, `j1..j3`, `awg_itime`; для `3.0`/`3.1` — `awg_header_protection_key` и `awg_content_padding_addition`; для `3.1` — таймеры переключений и `awg_random_trailers` / `awg_disable_cookies`.

### Вкладка «Дополнительные настройки и параметры подписки» (`advanced`)

- **Заголовки подписки**: `auto_user_agent` (`'1'`) / ручной `user_agent`, `auto_hwid` (`'1'`) / ручной `hwid` с генератором, `custom_device_headers` (`device_os`, `ver_os`, `device_model`, `device_locale`, `app_version`, `accept_language`), `show_dashboard_metadata` (`'1'`).
- **Группы и фильтрация серверов**: `include_urltest_groups`, `hide_urltest_group_outbounds`, `urltest_idle_timeout` (`30m`), `hide_detour_outbounds` (`'1'`), `subscription_filter_include_keywords` / `exclude_keywords`, фильтры по протоколам **`include_protocols` / `exclude_protocols`** (`vless`, `vmess`, `trojan`, `shadowsocks`, `hysteria2`, `tuic`, `wireguard`, `amneziawg`, `anytls`, `naive`, `socks`, `http`).
- **Фрагментация TLS**: `tls_fragment_mode` (`tls_record`, `tls_fragment`, `tcp_fragment`), `tcp_fragment_length` (`20-60`), `tcp_fragment_delay` (`0-2ms`).
- **Фильтры `warp_auto`**: `warp_auto_scanner`, `warp_auto_conservative`, `warp_auto_replace_degraded`, фильтры colos/стран выхода, `warp_auto_min_data_kb` (`64`), проверки `youtube`/`discord`/`telegram`/`custom_url` и переопределения MASQUE SNI / AWG 3.1.
- **Общие сетевые поля (для всех типов)**: `outbound_detour_enabled` / `outbound_detour_section` (с защитой от циклов), `bind_interface`, `server_interfaces` (формат `ServerName=interface` для `subscription` и `proxy_links`).

### Группы серверов (Layer 2) и Live Connectivity Prober

В нижней части экрана расположены две панели:
- **Reusable Outbound Server Groups (`outbound_group`)** — переиспользуемые выборки узлов из источников с порядком, кнопками `Copy link`, `Clone`, `Edit`, `Delete` и `+ Add Outbound Group`.
- **LIVE CONNECTIVITY PROBER** — ручная проверка доступности произвольного URL через все серверы, конкретный источник (`src:<id>`), группу (`<gid>`) или балансировщик (`bal:<id>`) с таблицей статусов и задержек.

---

## C. Маршруты -> Условия трафика

![Экран условий маршрутизации](../images/ru/06-conditions.webp)

Условия создаются один раз и переиспользуются в нескольких секциях. Под списком доступен **2-режимный трассировщик** (`presence` — где встречается домен/IP; `exact` — какая секция реально сработает с учётом `source_ip`, `source_mac` и `port`).

### Подвкладка «Общие и логика» (`general`)

- `enabled` (`'1'`), `name`, `condition_type` (`atomic` по умолчанию — конкретные критерии, или `composite` — комбинация других условий).
- `_used_in` и `_target_sections` — обратная привязка к секциям маршрутизации.
- Для `composite`: `operator` (`and`, `or`, `not`), `members` (с защитой от циклов), `expression` (булево выражение со скобками и `AND`/`OR`/`NOT`).
- `invert` (`'0'`) — инверсия результата всего условия (`NOT`).

### Подвкладка «Домены и списки» (`domains`, только `atomic`)

- `community_lists` — выбор встроенных наборов из `tachyon-lists` (`.trs`), `community_subnets` (`'1'` — учитывать подсети списков).
- `rule_set` — внешние или локальные наборы `.trs` (по умолчанию), `.srs`, `.json` (только домены).
- `rule_set_with_subnets` — внешние наборы с подсетями.
- `domain_ip_lists` — текстовые списки `.lst` / `.txt`.
- `domain` — объединённое поле с префиксами `full:`, `domain:`, `keyword:`, `regex:` и живой проверкой синтаксиса и дубликатов.
- `user_domains` — список автоматически добавленных доменов.

### Подвкладка «Устройства, IP и порты» (`network`, только `atomic`)

- `ip_cidr`, `fully_routed_ips`, `excluded_ips`, `exclude_subnets`.
- `source_ip_cidr`, `source_macs`, `source_policies` (политики доступа **Keenetic**), `source_hostnames`, `source_inbounds`.
- `ports`, `protocol` / `excluded_protocol` (`bittorrent`, `quic`, `stun`, `dns`, `http`, `tls`, `ssh`, `rdp`, `tcp`, `udp`, `icmp`), `dscp`.
- `geoip_mode` (`include`, `exclude`, `exclude_direct`, `include_all`) и `geoip_country`.
- `clash_modes`, `use_inline_ruleset`, `override_address`, `override_port`, `udp_timeout`, `time_window` (`[days] HH:MM-HH:MM [tz]`).

---

## D. Маршруты -> Балансировщики

![Экран балансировщиков](../images/ru/07-balancers.webp)

Фильтры списка: `all`, `urltest`, `pool`, `priority`. При активной фиче `switch-history` в тулбаре доступна кнопка **`История переключений`** — журнал решений ядра с фильтрами по группе и причине (`initial`, `failover`, `recovery`, `faster_same_tier`, `active_ineligible`, `higher_priority_eligible`, `manual_restore`, `desync_degradation`), триггеру, задержкам и статусу карантина.

### Типы и все 12 режимов балансировки

1. **`balancer_type = 'urltest'`** (11 режимов поля `mode`):
   - `least_test` *(по умолчанию)* — минимальный RTT.
   - `stability` — EWMA + RFC 3550 jitter + штраф потерь.
   - `sticky` — привязка потоков Rendezvous HRW (поля `sticky_hash`: `source_ip`, `domain`, `dest_ip`, `dest_port`, `process`).
   - `least_load` — минимум `активные соединения × RTT`.
   - `weighted` — плавный взвешенный round-robin (`1/RTT²`).
   - `passive` — пассивный автоматический выключатель с карантином early-abort.
   - `hedged` — параллельный резервный запрос при задержке (Happy Eyeballs).
   - `throughput` — выбор по активной пропускной способности с затуханием.
   - `quota` — распределение по квоте трафика (`quota_mib`, пример `10240`).
   - `round_robin` — циклическое распределение по пулу (`balancer_pool`, пример `4`).
   - `failover` — удерживает текущий узел до сбоя.
2. **`balancer_type = 'priority'`** (12-й режим): упорядоченные уровни резервирования (`outbound_group_levels`) из групп, источников, отдельных серверов, вложенного `urltest` или `direct`.

### Параметры проверок, таймеров и карантина

| Ключ опции | По умолчанию | Назначение |
|---|---|---|
| `testing_url` / `testing_urls` (`urltest`) и `health_url` / `health_urls` (`priority`) | `https://www.gstatic.com/generate_204` | Целевые URL для проверки доступности и задержки |
| `multi_url_strategy` | `'worst_case'` | Стратегия агрегации при нескольких URL: `worst_case` (max RTT), `best_case` (min RTT), `best_case_target` (все должны пройти, RTT по URL #1), `average` (среднее) |
| `expected_status_by_url` | — | Ожидаемые HTTP-коды для конкретного URL (`https://sentry.io=200,302`) |
| `check_interval` / `check_interval_jitter` | `'3m'` / `''` | Интервал фонового опроса `urltest` и случайный разброс (`15%`, `25%`, `40%`) |
| `urltest_active_check_interval` | Откл. | Интервал live-проверки только активного узла (например `10s`) без опроса всего пула |
| `tolerance` / `idle_timeout` | `'50'` мс / `'30m'` | Минимальная разница RTT для переключения и пауза неактивности |
| `active_check_interval` / `check_timeout` / `recovery_check_interval` (`priority`) | `'15s'` / `'3s'` / `'30s'` | Период проверки активного уровня, таймаут пробы и период проверки восстановления старших уровней |
| `pick_fastest` / `switch_to_faster_same_priority` / `fastest_check_interval` (`priority`) | `'1'` / `'0'` / `'3m'` | Выбор самого быстрого узла внутри уровня и переключение на более быстрый в том же приоритете |
| `passive_check` | `'1'` | Учитывать ошибки реального пользовательского трафика |
| `early_abort` / `early_abort_threshold` / `early_abort_quarantine` | Auto / `6` / `300s` | Досрочная отправка нестабильного узла в карантин |
| `interrupt_exist_connections` | `'1'` (`'0'` по умолчанию для пуловых режимов) | Разрывать ли существующие соединения при смене узла |

### Вложенные настройки на уровне секции и live-проверка

- При нажатии **`⚙`** на прикреплённом балансировщике в редакторе секции открывается окно переопределения: для `urltest` — собственный фильтр серверов (префиксы, страны, имена, regex, протоколы/транспорты/порты); для `priority` — флаг `override_priority_levels` со своими уровнями отказа и кнопкой сброса.
- **Live-проверки** выполняются в инфо-модале узла на **Дашборде** (включая замер всех `testing_urls`/`health_urls` и таймер автообновления) и в **Live Connectivity Prober** на экране `Узлы и подписки` (цель `bal:<id>`).

---

[Предыдущая: Дашборд и оболочка интерфейса](ui-01-dashboard.md) | [К оглавлению](README.md) | [Следующая: Клиенты, контроль и входящие серверы](ui-03-clients-servers.md)
