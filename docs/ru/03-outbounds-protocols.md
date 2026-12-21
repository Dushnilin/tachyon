# Исходящие источники и протоколы

[English](../en/03-outbounds-protocols.md) | [К оглавлению](README.md)

В Tachyon 2.0 внешние подключения вынесены в **Layer 1: общий пул подключений (`outbound_source`)** в разделе `Маршруты -> Узлы и подписки`. Источник создаётся один раз и затем многократно переиспользуется в разных секциях маршрутизации и балансировщиках без дублирования ссылок и ключей.

![Пул исходящих источников и подписок](../images/ru/04-outbounds.webp)

## Поддерживаемые типы источников

Все доступные типы источников в окне настройки подключения (`source_type`):

| Тип (`source_type`) | Назначение и особенности |
|---|---|
| `subscription` | Удалённая подписка по HTTP/HTTPS (включая `happ://crypt*`, `happ://add/`, `v2raytun://import/`, `incy://add/`, форматы Base64, JSON и Clash YAML). Парсинг выполняется через `tachyon-core subscription` с fallback на встроенный парсер |
| `proxy_links` | Ручной список share-ссылок (по одной на строку). Поддерживает `vless://`, `vmess://`, `trojan://`, `ss://`, `hysteria2://` (`hy2://`), `tuic://`, `anytls://`, `shadowtls://`, `naive+https://`, `naive+quic://` (`naive://`, `naive+h2://`, `naive+h3://`), `mieru://`, `mierus://`, `snell://`, `tewfai://`, `trusttunnel://`, `masque://`, `openconnect://`, `anyconnect://`, `mtproto://`, `tg://`, `socks://`, `socks4://`, `socks4a://`, `socks5://`, `http://`, `https://`, `ssh://`, `wireguard://`, `wg://`, `awg://`, `amneziawg://`, `vpn://`, `fptn://`, `fptnb://`, `phobos://`, `wdtt://`, `csqtt://`, `qwdtt://` |
| `amnezia_config` | Импорт мульти-конфигураций Amnezia (`vpn://` с распаковкой zlib/`qCompress`, контейнерные профили `amnezia-awg`, `amnezia-awg2`, `amnezia-xray`, `amnezia-ssxray`, `amnezia-shadowsocks`, множественные `.conf` файлы и inline-конфиги) |
| `awg` | Ручная настройка параметров нативного клиента **AmneziaWG** версий **2.0**, **3.0** и **3.1** (ключи, эндпоинт, MTU и обфускация) и совместимых конфигураций WireGuard |
| `warp` | Клиент Cloudflare WARP на уровне ядра (автогенерация или ввод зарегистрированных ключей, выбор эндпоинта, MTU и секция регистрации `warp_proxy_section`) |
| `fptn` | Поддержка туннелей **FPTN** по токену доступа и параметрам шлюза |
| `openvpn` | Клиент OpenVPN (`.ovpn`-профиль, сертификаты, аутентификация по логину/паролю) |
| `tewfai` | Протокол **TewFai** с постквантовым обменом ключей (ML-KEM) и параметрами `tewfai_transport`, `tewfai_inner_cipher`, `tewfai_morph_profile`, `tewfai_desync_enabled` |
| `csqtt` / `wdtt` | Ретрансляционный транспорт **CSQTT / WDTT v3** (`wdtt://`, `csqtt://`, `qwdtt://`) с поддержкой TURN-серверов, `vk_cookie` / `vk_client_ids` и WireGuard поверх CSQTT |
| `anytls` | Протокол **AnyTLS** с управлением сессиями поверх TLS |
| `naive` | Протокол **NaiveProxy** (HTTP/2 и HTTP/3 поверх стека Chrome-подобного TLS) |
| `mieru` | Транспорт **Mieru** (мультиплексированный TCP/UDP-туннель) |
| `snell` | Протокол **Snell** (v3/v4, PSK и обфускация) |
| `sudoku` | Транспорт **Sudoku** (Polymorphic AEAD с режимами маскировки ASCII / HTTP Mask) |
| `masque` | Туннелирование **MASQUE** поверх HTTP/3 (RFC 9298 / Connect-IP) |
| `openconnect` | Совместимость с корпоративными шлюзами **OpenConnect / AnyConnect** |
| `shadowtls` | Обёртка **ShadowTLS** поверх легитимного TLS-рукопожатия заданного SNI |
| `trusttunnel` | Протокол **TrustTunnel** |
| `tor` | Встроенный клиент **Tor Network (SOCKS5)** (`tor_socks_port` по умолчанию `9050`, мосты `tor_bridges`) |
| `tailscale` | Исходящий туннель **Tailscale Mesh VPN** (`tailscale_mode`, `auth_key`, `exit_node`, `advertise_routes`) |
| `interface` | Прямой выход через существующий сетевой интерфейс (`wg0`, `awg0`, `tun0` -> `direct` с `bind_interface`) |
| `outbound_json` | Сырой JSON или массив JSON-аутбаундов `tachyon-core` (включая автоконвертацию профилей `usque` -> `masque`) |
| `desync` | Нативная пакетная десинхронизация `tachyon-core` (локальный модификатор исходящих пакетов без внешнего сервера — см. [главу 07](07-desync-fuzzer.md)) |

Помимо перечисленных типов в пуле и ссылкам поддерживаются `ssh`, `direct` и `mtproto` (`telegram-ws`).

## Добавление и редактирование источника

При нажатии **`+ Добавить источник`** или **`Изменить`** открывается единая карточка с двумя вкладками: `Настройки источника` и `Дополнительные настройки и параметры подписки`.

![Окно редактирования источника в пуле подключений](../images/ru/05-outbound-modal.webp)

### Основные поля источника

- **Включить**: активирует источник и добавляет его узлы в сгенерированную конфигурацию `tachyon-core`.
- **Скрыть на Дашборде**: оставляет узел рабочим в правилах маршрутизации, не загромождая обзорные карточки главного экрана.
- **Название подключения и префикс (`node_prefix`)**: произвольное имя в пуле и на дашборде, а также настраиваемый цветной бейдж префикса (`node_prefix_bg`, `node_prefix_color`, 10 готовых палитр и выбор произвольного цвета).
- **Группировка по странам**: автоматическое распознавание страны и региона (`europe`, `asia`, `americas`, `other`) по флагам и именам узлов.
- **Цепочки (`outbound_detour_enabled` / `outbound_detour_section`)**: направление исходящего трафика источника через другую секцию (`detour`).
- **Привязка к интерфейсу (`bind_interface` / `server_interfaces`)**: привязка всего источника или отдельных узлов к конкретному WAN/туннельному интерфейсу (`ServerName=eth1`).
- **Используется в секциях / группах серверов**: обратная привязка — источник можно сразу подключить к нужной секции или группе прямо из этого окна.

### Особенности настройки ключевых протоколов

#### Подписки (`subscription`) и фильтры узлов

- **Единый пул и уникализация тегов**: при наличии нескольких источников и подписок генератор `tachyon-core` автоматически обеспечивает глобальную уникальность тегов между всеми источниками и обновляет внутренние ссылки `detour` / `outbounds`.
- **Обновление и jitter**: настраиваемый интервал (`1h`, `12h`, `1d`), разброс времени опроса (`subscription_update_jitter`: `15%`, `25%`, `40%`), автоподбор User-Agent (`auto_user_agent`) и загрузка через рабочую секцию (`download_via_proxy_enabled`).
- **HWID и метаданные устройства**: поддержка `auto_hwid`, `hwid` (с генератором) и заголовков `custom_device_headers` (`device_os`, `ver_os`, `device_model`, `device_locale`, `app_version`, `accept_language`).
- **Группы и фильтры**: `include_urltest_groups`, `hide_urltest_group_outbounds`, `urltest_idle_timeout`, `hide_detour_outbounds`, `subscription_insecure`, фильтрация по странам (`include_countries` / `exclude_countries`), ключевым словам (`subscription_filter_include_keywords` / `exclude_keywords`) и регулярным выражениям (`filter_allow_regex` / `deny_regex`). При сравнении имён серверов динамическая телеметрия квоты и срока (`| 150 GB`, `exp: ...`) автоматически отбрасывается.
- **Переопределения TLS / фрагментации**: для подписок и `proxy_links` доступны `tls_fingerprint` (uTLS: `chrome`, `firefox`, `safari`, `ios`, `edge`, `android`, `random`, `randomized`) и `tls_fragment_mode` (`tls_record`, `tls_fragment`, `tcp_fragment` с `tcp_fragment_length` и `tcp_fragment_delay`).
- На карточке источника отображаются остаток квоты, использованный трафик, дата истечения и кнопка принудительного обновления **`Обновить`**.

#### Протокол CSQTT / WDTT (`wdtt://`, `csqtt://`, `qwdtt://`)

Поддержка ретрансляционного транспорта через URI:

```text
wdtt://password@host:3478?mode=csqtt&media=vk&vk_auth_mode=cookie#WDTT-Relay
```

Основные параметры строки запроса:
- `mode`: транспортный режим (`wdtt`, `csqtt`, `qwdtt`).
- `media`: медиа-провайдер (`vk` и совместимые).
- `vk_auth_mode`: режим авторизации провайдера (`cookie`, `vk_client_ids` и др.).

#### Куда вставлять ссылки и подписки и как задавать VLESS + XHTTP

1. Откройте **`Маршруты -> Узлы и подписки`** (или при редактировании секции выберите привязку источника):
   - Для **URL подписки** (`http://`, `https://`, `happ://`) создайте источник с типом **`subscription`** и вставьте адрес в поле URL подписки.
   - Для **одиночных или пакетных share-ссылок** (`vless://`, `vmess://`, `trojan://`, `ss://`, `hy2://`, `wg://`, `awg://`) создайте источник с типом **`proxy_links`** и вставьте ссылки по одной на строку в многострочное поле списка ссылок.
2. Параметры **XHTTP (`splithttp`)** для `vless://` задаются стандартными query-параметрами в самой URI-ссылке (ручное редактирование JSON для этого не требуется):

```text
vless://<uuid>@example.com:443?encryption=none&security=tls&type=xhttp&mode=packet-up&host=cdn.example.com&path=%2Fxhttp#Node-XHTTP
```

Поддерживаемые значения `mode`: `auto` (по умолчанию), `packet-up`, `stream-up`, `stream-one`. Дополнительно распознаются `path`, `host` и JSON-объект `extra` (URL-кодированный, включая поля `xPaddingBytes`, `noGRPCHeader`, `noSSEHeader`, `scMaxEachPostBytes`, `scMinPostsIntervalMs` и `xmux`).

#### AmneziaWG (`awg` 2.0 / 3.0 / 3.1) и Cloudflare WARP

- **WireGuard / AmneziaWG**: базовые поля (`wg_endpoint`, `wg_local_address`, `wg_peer_public_key`, `wg_private_key`, `wg_preshared_key`, `wg_mtu`) плюс обфускация (`awg_version`: `2.0`, `3.0`, `3.1`, `awg_jc`, `awg_jmin`, `awg_jmax`, `awg_s1`–`awg_s4`, `awg_h1`–`awg_h4`, `awg_i1`–`awg_i5`, `awg_j1`–`awg_j3`, `awg_itime`, `awg_header_protection_key`, `awg_random_trailers`, `awg_disable_cookies`, `awg_content_padding_addition`, `awg_keepalive`, `awg_rekey_*`).
- **Регистрация WARP через секцию (`warp_proxy_section`)**: в глобальных настройках можно указать секцию, через которую пойдёт регистрация ключей WARP — ядро поднимает выделенный локальный inbound `warp-reg-in` (`127.0.0.1:4536`, `mixed`). Если секция не задана, регистратор автоматически перебирает `service-mixed-in`, локальные порты активных секций и прямые интерфейсы.

---

[Предыдущая: Быстрый старт](02-quickstart.md) | [К оглавлению](README.md) | [Следующая: Секции, условия, списки .trs и балансировщики](04-routing-sections-balancers.md)
