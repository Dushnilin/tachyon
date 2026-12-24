# Настройки: Интерфейс, DNS, Сеть и Сервисы

[English](../en/ui-05-settings-network.md) | [К оглавлению](README.md)

На этой странице разобраны все поля первых четырёх вкладок раздела **Настройки**: *Дашборд и интерфейс*, *DNS и защита*, *Сеть и TUN*, *Сервисы и порты*. Остальные пять пунктов меню разобраны в [Настройки: Компоненты, Обновления, ИИ, Telegram и Система](ui-06-settings-system.md).

---

## Настройки -> Дашборд и интерфейс (`settings:navigation`)

| Элемент / Ключ | По умолчанию | Назначение |
|---|---|---|
| `_ui_quick_controls_widget` | — | Быстрые переключатели оболочки: режим (`simple`/`advanced`), позиция меню (`left` полное / `left` значки / `top`), компактная верхняя панель, ширина (`compact` `1360px` / `full`) |
| `router_name` | `''` | Имя роутера в заголовке вкладки браузера и шапке панели (удобно при нескольких роутерах) |
| `_ui_theme_widget` | — | Выбор темы оформления (18 встроенных: 13 тёмных и 5 светлых), редактор пользовательской палитры (12 токенов, импорт JSON), 5 sans / 4 mono шрифтов, 3 размера, авторежим (`manual`/`system`/`schedule`) |
| `_panel_auth_widget` | — | Режим авторизации веб-панели `:1680/`: системный (`luci`) или собственный логин/пароль (`custom`) |
| `_dashboard_layout_widget` | `standard` | 5 пресетов Дашборда (`standard`, `command_center`, `noc_analytics`, `bento_cards`, `minimal_zen`) и 2-колоночный редактор (видимость, порядок, ширина `50%`/`100%`) |
| `default_tab` | `'dashboard'` | Стартовая вкладка при открытии панели (`dashboard`, `section`, `server`, `profile`, `schedule`, `monitoring`, `diagnostic`, `updates`, `settings`, `telegram`) |
| `_tabs_order_widget` | — | Порядок и видимость вкладок меню по группам |
| `_components_visibility_widget` | — | Показ/скрытие карточек компонентов на экране `Компоненты и ядро` (`show_component_*`) |

---

## Настройки -> DNS и защита (`settings:dns`)

![Настройки DNS и защиты](../images/ru/08-dns-settings.webp)

### Основные серверы, кэш и отказоустойчивость

| Ключ опции | По умолчанию | Назначение |
|---|---|---|
| `_dns_benchmark_btn` / `_dns_speed_test` | — | Запуск автоподбора DNS и замера скорости выбранных серверов |
| `dns_type` | `'udp'` | Базовый протокол DNS: `doh`, `dot`, `doq`, `udp` (поддерживается и `tdns://` в списке серверов) |
| `dns_upstream_mode` | `'sequential'` | Опрос нескольких серверов: `sequential` (по очереди) или `parallel` (одновременно) |
| `dns_server` | `77.88.8.8` | Список основных DNS-серверов (поддержка поиска и ввода произвольных URL/IP) |
| `bootstrap_dns_server` | `77.88.8.8` | Прямые IPv4/IPv6 для первичного разрешения доменных имён DoH/DoT-серверов |
| `dns_fallback_server` | `[]` | Резервные plain-UDP серверы (не подмешиваются к зашифрованной основной группе) |
| `fallback_wan_main` / `fallback_wan_bootstrap` | `'0'` | Разрешить откат на DNS провайдера (WAN) для основной или bootstrap-группы |
| `dns_check_interval` / `dns_recovery_check_interval` | `'30s'` / `'60s'` | Интервалы проверки здоровья DNS (появляются при >1 сервере или fallback) |
| `dns_check_timeout` | `'2s'` | Таймаут пробы DNS-сервера |
| `dns_failure_threshold` / `dns_recovery_threshold` | `'3'` / `'3'` | Пороги сбоев и восстановлений (`1..10`) |
| `dns_rewrite_ttl` | `'60'` | TTL перезаписи ответов DNS |
| `dns_turbo_cache` | `'0'` | Ускоренный кэш горячих ответов в ОЗУ |
| `dns_local_cache` / `dns_cache_size` | `'0'` / `'10000'` | Локальный кэш и число записей (скрыты на Entware; с расчётом расхода RAM) |
| `entware_dns_mode` / `entware_dns_port` *(Entware)* | `'redirect'` / `'1053'` | `redirect` (перенаправление iptables на порт `1053`) или `override` (порт `53`) |
| `_keenetic_rci_token` *(Keenetic)* | — | Сохранение и проверка токена доступа RCI (`/api/keenetic/rci-token`) |

### FakeIP, стратегия, кэш с устареванием и защита ответов

| Ключ опции | По умолчанию | Назначение |
|---|---|---|
| `dns_strategy` | `'prefer_ipv4'` | `prefer_ipv4`, `prefer_ipv6`, `ipv4_only`, `ipv6_only` (при `ipv6_mode = 'off'` фиксируется `ipv4_only`) |
| `fakeip_enabled` | `'1'` | Выдача виртуальных IP из диапазонов FakeIP для точной доменной маршрутизации |
| `fakeip_inet4_range` | `'198.18.0.0/15'` | IPv4-диапазон FakeIP (проверяется на пересечение с TUN) |
| `fakeip_inet6_range` | `'2001:2::/48'` | IPv6-диапазон FakeIP |
| `fakeip_exclude` | `[]` | Пользовательские исключения FakeIP (плюс 13 встроенных NCSI/Captive Portal доменов) |
| `dns_fastest_ip` / `dns_fastest_ip_timeout_ms` | `'0'` / `'200'` | Выбор самого быстрого IP из нескольких A/AAAA-ответов (окно `50..5000` мс) |
| `dns_reverse_mapping` | `'1'` | Обратное сопоставление IP -> домен для правил и мониторинга |
| `sniff_ips_excluded` / `sniff_domains_excluded` | `[]` | Исключения из определения SNI/домена по пакету |
| `dns_strip_svcb_hints` | `'1'` | Удаление HTTPS/SVCB подсказок, чтобы клиенты не уходили в незапланированный QUIC/IP |
| `dns_desync_doh_dot` | `'0'` | Применение пакетной десинхронизации к исходящим DoH/DoT-соединениям |
| `dns_detour_enabled` / `dns_detour_section` | `'0'` | Направлять глобальные DNS-запросы через выбранную секцию маршрутизации |
| `dns_optimistic` / `dns_optimistic_timeout` | `'0'` / `'24h'` | Оптимистичный кэш (мгновенный ответ из кэша с фоновым обновлением) |
| `dns_serve_stale` / `dns_serve_stale_timeout` | `'1'` / `'7d'` | Выдача устаревшего ответа при временной недоступности upstream |
| `store_rdrc` | `'1'` | Сохранение кэша отклонённых ответов (RDRC) |
| `dns_mdns_enabled` / `dns_dhcp_fallback` | `'0'` / `'1'` | Локальное разрешение `.local` (mDNS) и обращение к локальному DHCP |
| `dns_response_guard` | `'0'` | Фильтрация подозрительных/подменённых DNS-ответов по спискам `dns_response_spoof_rcodes` и `dns_response_spoof_answers` |

---

## Настройки -> Сеть и TUN (`settings:network`)

![Настройки сети, TUN и IPv6](../images/ru/18-settings-network-advanced.webp)

### Стратегия, IPv6 и режим перехвата трафика

| Ключ опции | По умолчанию | Назначение |
|---|---|---|
| `routing_strategy` | `'split'` | `split` (выборочная маршрутизация по секциям) или `full_tunnel` (весь трафик в `default_tunnel_section`) |
| `ipv6_mode` | `'auto'` | `off` (только IPv4), `auto` (Dual-Stack при живом WAN6, иначе защита), `dual_stack`, `tunnel_over_v4` |
| `ipv6_leak_guard` | `'1'` | Блокировка незащищённого IPv6-трафика при отсутствии рабочего защищённого пути |
| `proxy_mode` | `'tproxy'` | Режим перехвата: `tproxy` (по умолчанию на OpenWrt), `tun` (L3 `tun0`), **`ebpf`** (Selective eBPF TC `bpf_sk_assign`), `socks` |
| `selective_tproxy` | `'1'` | При `tproxy`/`ebpf` перехватывает только FakeIP, Tailscale CGNAT и целевые подсети, оставляя прямой трафик ускорению |
| `ebpf_auto_fallback_tproxy` *(при `ebpf`)* | `'1'` | Автоматический откат в `tproxy`, если ядро ОС не поддерживает нужные eBPF TC программы |
| `ebpf_stats_enabled` *(при `ebpf`)* | `'1'` | Сбор live-счётчиков eBPF-классификатора |
| `ebpf_dscp_enabled` / `ebpf_default_dscp` *(при `ebpf`)* | `'0'` / `''` | Выставление DSCP-меток прямо в eBPF для очередей QoS |
| `ebpf_interfaces` *(при `ebpf`)* | `[]` | Явный перечень интерфейсов/мостов для подключения TC-хука |
| `game_console_optimizer` / `game_console_ips` | `'0'` / `[]` | Оптимизация NAT/задержек для выбранных игровых консолей |

### Параметры `TUN` (видны при `proxy_mode = 'tun'`)

- `tun_kill_switch` (`'1'`) — блокировка утечек при падении интерфейса `tun0`.
- `tun_interface` (`'tun0'`), `tun_stack` (`'mixed'`, также `system` и `gvisor`), `tun_auto_route` (`'1'`).
- `tun_mtu` (`'1400'` в форме; проверяйте через `MtuAutoScan`), `tun_gso` (`'0'`), `tun_endpoint_independent_nat` (`'0'`), `tun_udp_timeout` (`'5m'`).
- `tun_inet4` (`'172.19.0.1/30'`), `tun_inet6` (`'fdfe:dcba:9876::1/126'`).

### QoS (CAKE), интерфейсы, WAN Failover и сценарии

| Ключ опции | По умолчанию | Назначение |
|---|---|---|
| `smart_queue` | `'0'` | Включает управление очередями SQM (`fq_codel` / `CAKE`) |
| `qos_cake_diffserv` | `'0'` | Использование классификатора `diffserv4` вместо `besteffort` для приоритетов `Gaming`/`Boost` |
| `qos_inbound_limit_kbps` | `'0'` | Ограничение входящей полосы (кбит/с) для стабильного шейпинга |
| `tcp_profile` | `'default'` | Профиль параметров TCP (`default`, `auto`, `windows`, `macos`, `ios`, `android`, `linux`) |
| `selector_auto_failover` | `'0'` | Глобальный автопереход на рабочий узел при отказе выбранного вручную |
| `source_network_interfaces` | `'br-lan'` | Входящие LAN-интерфейсы, с которых перехватывается трафик |
| `keenetic_policy_mode` *(Keenetic)* | — | Режим работы с политиками доступа Keenetic (выбор политик для TProxy/DNS) |
| `excluded_ips` | `[]` | Клиенты LAN, полностью исключённые из перехвата |
| `enable_output_network_interface` / `output_network_interface` | `'0'` | Принудительный исходящий WAN-интерфейс |
| `mwan3_compat` | `'0'` | Совместимость с многоканальной маршрутизацией `mwan3` |
| `enable_badwan_interface_monitoring` / `badwan_monitored_interfaces` / `badwan_reload_delay` | `'0'` / `'wan'` / `'2000'` | Перезагрузка маршрутизации при восстановлении упавшего WAN |
| `wan_failover_enabled` / `primary` / `backup` / `probe_hosts` / `failure_threshold` / `recovery_threshold` | `'0'` / `'wan'` / `'wan2'` / — / `'3'` / `'3'` | Встроенный мониторинг и переключение между основным и резервным WAN |
| `_routing_profiles_panel` | — | Панель сценариев маршрутизации (`+ Резервный WAN`, `+ Белые списки`, `+ Свой сценарий`, установка хука `/etc/mwan3.user`) |
| `route_router_traffic` / `route_router_traffic_section` | `'0'` | Направлять собственный трафик роутера через выбранную секцию |
| `tcp_bbr` | `'1'` | Включает алгоритм контроля перегрузки TCP BBR |
| `show_router_connections` | `'0'` | Показывать собственные соединения роутера в мониторинге |

---

## Настройки -> Сервисы и порты (`settings:services`)

### Доступ к панелям, фильтрация протоколов и P2P

| Ключ опции | По умолчанию | Назначение |
|---|---|---|
| `tailscale_web_access` | `'auto'` | Доступ к веб-панели `:1680/` для пиров Tailscale (`auto`, `1`, `0`) |
| `luci_launcher_url` / `luci_launcher_auto_open` | `''` / `'0'` | Адрес перехода из меню LuCI в автономную панель и автооткрытие |
| `enable_yacd` / `enable_yacd_wan_access` / `yacd_secret_key` | `'0'` / `'0'` / `''` | Включение внешней панели Clash API (YACD), доступ с WAN и секретный ключ |
| `disable_quic` | `'off'` | Подавление QUIC (UDP/443): `off`, `tunneled` (только в туннелях) или `all` |
| `block_doh` | `'0'` | Возврат `NXDOMAIN` на 40+ известных публичных DoH-доменов (кроме ваших настроенных серверов) |
| `dns_intercept_all` | `'auto'` | Перехват стороннего трафика к порту `53` и блокировка `853` (`auto`, `1`, `0`) |
| `wifi_calling_direct` | `'0'` | Прямой маршрут для трафика Wi-Fi Calling |
| `corporate_vpn_direct` / `corporate_vpn_gateways` | `'0'` / `[]` | Прямой маршрут для корпоративных VPN и списка их шлюзов |
| `bittorrent_policy` / `p2p_ports` | `'off'` / `''` | Политика P2P-трафика (`off`, `direct`, `block`) и список портов |
| `desync_addr_health` / `fail_threshold` / `quarantine_secs` / `probe_attribution` | `'0'` / `'3'` / `'600'` / `'1'` | Контроль здоровья IP-адресов при пакетной десинхронизации и карантин сбойных адресов |
| `priority_desync_degradation_failover` | `'0'` | Переключение уровня в `priority`-балансировщике при деградации десинхронизации |
| `desync_extra` | `''` | Дополнительные параметры десинхронизации в JSON |

### Tachyon Stream (`_tachyon_stream_panel`, Full)

Встроенный Pure-Rust торрент-стример с совместимым HTTP API для медиаплееров (`/api/stream/*`):
- **Управление**: `Start` / `Restart` / `Stop` / `Open Web Panel`.
- **Параметры**: порт (`8090`), `RAM Cache` (`32` MiB), `Readahead` (`8`), `Peers per Torrent` (`24`), `Max Total Peers` (`64`), `Idle Timeout` (`45` с), `USB Cache Path` (запись кэша на NAND-флеш роутера заблокирована), логин/пароль, флаги `Direct` (`false`), `DHT` (`true`), `DLNA/UPnP` (`false`).

### Tachyon TV (`_tachyon_tv_skip_panel`, Full)

Помощник автопропуска сегментов YouTube (SponsorBlock) для Smart TV через YouTube Lounge API (`/api/tv-skip/*`):
- Автопоиск телевизоров в LAN и привязка по ТВ-коду (9–12 цифр), список привязанных устройств со счётчиками пропусков.
- 8 категорий сегментов: `sponsor`, `selfpromo`, `interaction`, `intro`, `outro`, `preview`, `music_offtopic`, `filler`.
- Опции `skip_ads`, `mute_ads`, `min_segment_secs` (`2.0`), `skip_lead_secs` (`0.4`), белый список каналов `channel_whitelist`.

### Smart Detect (Full)

Автоматически выявляет домены, у которых возникают сбои соединения, и предлагает добавить их в секцию:
- `smart_detect` (`'0'`), `smart_detect_mode` (`'default'` / `'plus'`), `smart_detect_section` (пусто = Auto), `_smart_detect_sections`, `smart_detect_expand_to_root` (`'1'`).
- Исключения: `smart_detect_exclude` (домены) и `smart_detect_exclude_lists` (пресеты, включая `ru_whitelist`, `ru_only_inside`).
- Виджет `_smart_detect_domains` показывает найденные домены с возможностью быстрого добавления или игнорирования.

---

[Предыдущая: Аналитика (Диагностика и Мониторинг)](ui-04-analytics.md) | [К оглавлению](README.md) | [Следующая: Настройки (Компоненты, Обновления, ИИ, Telegram и Система)](ui-06-settings-system.md)
