# Аналитика: Диагностика и Мониторинг сессий

[English](../en/ui-04-analytics.md) | [К оглавлению](README.md)

Раздел **Аналитика** объединяет два экрана контроля и отладки: **Диагностика** (здоровье подсистем, телеметрия ядра, автодоктор, фаззер десинхронизации, тесты сети и отчёты) и **Мониторинг сессий** (живые, закрытые и заблокированные соединения, статистика блокировки рекламы и QoS устройств).

---

## Аналитика -> Диагностика (`diagnostic`)

![Диагностика и AI Doctor](../images/ru/14-diagnostics-ai.webp)

### 1. Системная полоса

В верхней части отображается сводка с кнопкой копирования текстового отчёта:

- **Службы**: `Tachyon` (версия, статус, PID, RAM, аптайм), `Watchdog`, `Среда` (на Entware), `Tachyon Core`.
- **Аппаратная часть**: `OS`, `Device`, прогресс-бар `Память (RAM)`, `Нагрузка и аптайм` (LA, CPU%, °C).
- **Сеть**: `DNS и перехват` (режим DNS, режим `TProxy` / `TUN` / `eBPF` / `SOCKS`, размер кэша `dnsmasq`), `IPv6 и защита от утечек`, `Секции и сессии` (активные / всего / карантин / отложенные, `Conntrack`).

### 2. Живая 3-колоночная телеметрия ядра

Обновляется каждые 3 секунды (`core_telemetry_snapshot`):

1. **Throughput & Traffic Split**: 60-секундный SVG-спарклайн `↓`/`↑`, суммарные байты, клиенты в пуле, активные сессии, полоса соотношения *Через туннели* / *Напрямую*, счётчики `TCP`, `UDP`, `QUIC/443`.
2. **Core Resources, DNS Caches & Outbounds**: память `Core RSS`/`VM`, свободное ОЗУ, `pressure_level`, счётчики `DNS Cache`, `Reverse DNS`, `FakeIP Table`, `Device Pool`, топ-5 активных outbounds. Кнопки: **`Очистить кэши RAM`** (`core_memory_trim`) и **`Перепроверить маршруты`** (`core_route_recheck`).
3. **Leak Guard & Flight Recorder**: индикаторы `IPv4`, `IPv6`, `WebRTC STUN`, `DNS`; статус failover-групп с кнопкой **`Восстановить основные`** (`core_failover_restore`); журнал бортового самописца (`flight.entries`) с кнопкой **`Очистить`** (`core_flight_clear`).

### 3. Проверка подсистем (6 карточек)

| Подсистема | Что проверяется | Быстрые исправления |
|---|---|---|
| `DNS` | Bootstrap DNS, основной DNS, `127.0.0.42:53`, drop-in `dnsmasq` / `dont_touch_dhcp`, `DNS Path Doctor` (коллизии FakeIP, TCP fallback) | `fix_dnsmasq`, `restart_core_dns`, `flush_core_dns`, `fix_bootstrap_dns` |
| `TACHYON_CORE` | Бинарник, совместимость версии, init-скрипт, отсутствие конфликтного автозапуска, процесс, порты `53`, `1602`, `9090` | `start_core`, `restart_core`, `upgrade_core`, `enable_autostart` |
| `INBOUNDS` *(при активных серверах)* | Внешний IP WAN, генерация inbound, прослушиваемый порт, конфликты портов, правило firewall или `reverse_proxy`, маршрутизация, `public_host` | `restart_core` |
| `NFT` (`nftables` / `iptables`) | Таблица и цепочки, правила `mangle`, `mangle output`, `proxy` со счётчиками пакетов, отсутствие чужих `fwmark` | `reconcile_firewall`, `heal_network_stack` |
| `OUTBOUNDS` | Доступность и задержка каждой активной секции (балансировщики, селекторы, сервисы, `Direct`/`Block`/`DNS`/`Desync`) | `reset_outbound_pool` |
| `FAKEIP` | Работа FakeIP на роутере, проверка в браузере, сравнение внешнего IP через FakeIP и контрольный запрос | `flush_core_dns`, `fix_fakeip_cidr` |

Всего в каталоге быстрых исправлений зарегистрировано **50 кодов Quick Fixes**, разделённых по риску: `safe` (безопасные), `disruptive` (кратковременный разрыв соединений), `config_change` (правка конфига с подтверждением) и `advisory` (рекомендация). В их числе: `doctor_fix`, `restore_lkg`, `rollback_core_binary`, `disable_flow_offloading`, `repair_warp_auto`, `fix_system_time`, `flush_conntrack`, `fix_quic_brutal_rate`, `fix_masque_mtu`, `optimize_mtu`.

### 4. Все 4 группы инструментов и действий

#### Service Control
- `Restart Tachyon`, `Stop Tachyon`, `Start Tachyon`, `Disable/Enable autostart`, **`Restore Native Internet`** (возврат сети к штатному состоянию роутера).

#### Network & Route Verification
- **`Check Services`**: режимы `Active routes` / `All services`; замеры `IP/DNS`, `TCP`, `TLS`, `HTTP`, индикатор расхождения маршрута (`route_mismatch`), ручная проверка произвольного домена (`check-custom`), фильтр по секциям и поиск.
- **`IP & DNS Leak Test`**: сравнение Direct WAN и Proxy Outbound (IPv4, IPv6, IPv6 Leak Guard), анализ DNS (`WAN`, `via Proxy`, `Router DNS`). Режим **`Plus`** добавляет захват незашифрованного DNS на порту `53` WAN и независимую DoH/TLS-пробу.
- **`Route Decision Explainer` (Трассировщик правил)**: ввод домена/IP/URL, `Client IP/MAC`, порта (`443`) и протокола (`tcp`/`udp`); 5 быстрых пресетов (`Instagram`, `YouTube`, `Discord Voice`, `Telegram`, `Cloudflare IP`). Отображает 7 этапов решения (`client_classification` -> `target_classification` -> `section_matching` -> `dns_decision` -> `nftables_interception` -> `policy_routing` -> `engine_outbound`), live-проверку через `tachyon-core` и preflight-предупреждения.
- **`Address Health`**: счётчики `Quarantined`, `Flaky`, `Observe Only`, `False Quarantine`, `Fail-Open`; ручная TCP/TLS/TTFB-проверка хоста, снятие карантина и экспорт в `hosts` / `ipset`.
- **`Stability & Fleet Report`**: 3 вкладки — *System Health & Daemons* (индекс стабильности, таблица демонов с PID/RSS/FDs, флэпы, давление ОЗУ, `Service Health & Adaptive Probes` в Full), *Server Fleet & Rankings*, *Incidents & Timeline*.
- **`Speedtest`**: загрузка `10` / `25` / `50` / `100 MB` через `Direct WAN`, `Tachyon Core Routing` или конкретную секцию с выбором зеркала (`Selectel (RU)`, `CacheFly`, `Cloudflare`, `Hetzner (DE)`).
- **`MtuAutoScan`**: подбор рабочего MTU пакетами с флагом DF в диапазоне `1460..1280` к выбранному хосту (по умолчанию `1.1.1.1`) с кнопкой применения `tun_mtu`.
- **`TLS / Donor Probe` (`probe-tls`)**: проверка TLS-рукопожатия домена (`Target Host`, `SNI`, `uTLS Fingerprint`, `HTTP GET`, `Routing Mark`).

#### Automated Diagnostics & Desync
- **`Run doctor repair` (17 проверок)**: окно с 3 вкладками:
  1. *Диагностика* — баннер самолечения, узлы конвейера, кнопки **`Исправить все безопасные`**, **`Применить изменения конфига`**, **`Пересканировать`**, список замечаний с индивидуальными кнопками `Исправить` и сворачиванием вторичных симптомов.
  2. *Журнал самовосстановления* — события `Self-Heal` / Watchdog и кнопка **`Сбросить задержки`** (сброс backoff).
  3. *Текстовый отчёт* — сырой отчёт с копированием.
- **`Run AI Doctor` (Full)**: 3 вкладки (*Current Diagnosis* — 4 узла `WAN`/`DNS`/`Tachyon Core`/`nftables|iptables`, отчёт и кнопки Quick Fixes; *LAN Devices* — быстрое переключение `Direct Bypass` / `Route via Proxy`; *History* — до 5 последних отчётов) и кнопка `Copy Support Report`.
- **`AI Chat Assistant` (Full)**: чат с историей до 100 сообщений и быстрыми запросами (`Check YouTube`, `Why Discord fails?`, `Run full system diagnostic`).
- **`Desync Strategy Fuzzer` (Full, 7 вкладок)**:
  1. *Benchmark & Test* — режимы `presets` (~30+), `adaptive`, `combinatorial` (~150–300+), `custom`; таймаут (`900`–`3600` с или `0`); профиль устройства; привязка к LAN-устройствам и секции; авто-применение; фильтры результатов; мультивыбор **12 пресетов целей** (`youtube_suite`, `discord_suite`, `cs2_faceit_suite`, `gaming_udp_suite`, `twitch_suite`, `twitter_suite`, `chatgpt_suite`, `instagram_suite`, `telegram_suite`, `rutracker_suite`, `quic_http3`, `custom`) и 3 комбо-пресета.
  2. *Path Inspector* — встроенный `tachyon-core inspect` по стадиям 0–5, подтверждение стабильности `2/2` и рейтинг протоколов (только ручное применение стратегий).
  3. *Pattern Builder* — настройка матриц `modes`, `split_poses`, `fake_ttls`, `fake_snis`, `repeats`, `split_delays` со сбросом к заводским.
  4. *My Strategies* — добавление и удаление пользовательских наборов параметров CLI.
  5. *AI Doctor RAG* — генерация 3–5 стратегий на основе локальной базы и live-зондирования маршрута.
  6. *History* — журнал последних 20 прогонов фаззера.
  7. *L3 Scoreboard* — визуализатор нарезки `ClientHello` и таблица адаптивного скорборда (`source`, `target`, `recipe`, `wins/fails`, `latency_ms`).

#### Logs, Config & Reports
- `View logs` (живой лог, обновление каждые 2 с), `Show Tachyon Core config` (с маскированием секретов), `Get global check`, `Generate bug report` (скачивание YAML `tachyon-bugreport-*.yaml` с замаскированным конфигом и логами), `Prometheus Metrics (/metrics)` (обновление каждые 5 с).

### 5. Проверка скорости DNS и Auto-Tuner

![Результаты проверки скорости DNS](../images/ru/09-dns-speed-test.webp)

Инструменты запускаются из **`Настройки -> DNS и защита`**:
- **`Test DNS speed`**: замеряет от 1 до 24 настроенных серверов (`DoH`, `DoT`, `DoQ`, `UDP`, `tdns://`) по списку от 1 до 32 доменов (12 по умолчанию); клик по значению задержки открывает таблицу `Minimum / Median / Average / Maximum` и детализацию по каждому домену.
- **`Auto-Tune & Benchmark DNS`**: сравнивает задержку и потери пакетов набора популярных серверов UDP/DoH с роутера, выставляет рейтинг (`EXCELLENT` / `GOOD` / `FAIR` / `SLOW` / `FAILED`) и позволяет применить рекомендованную связку (`dns_type`, `dns_upstream_mode`, `dns_server`, `bootstrap_dns_server`, `dns_fallback_server`) в один клик.

---

## Аналитика -> Мониторинг сессий (`monitoring`)

![Мониторинг живых сессий](../images/ru/13-monitoring.webp)

### Вкладки экрана

- **`Active`**: живые соединения (через WebSocket или опрос каждые 3 с с дополнением из `conntrack`).
- **`Closed`**: журнал до 300 недавно закрытых сессий с временем завершения.
- **`Blocked` («Заблокированные», Full)**: панель **`DNS Block Stats / Adblock`** с периодами `1h`, `24h` (по умолчанию), `7d`, `All`, поиском, фильтром по клиенту, кнопками `Refresh`/`Clear`, сводкой счётчиков, топом до 50 заблокированных доменов/IP, таблицей клиентов (клик фильтрует журнал) и последними 50 событиями.

### Фильтры и колонки таблицы

- **Источник данных**: `All` / `Tachyon Core` / `Router Conntrack`.
- **Мультивыбор устройств**: имена из `local_devices`, IP и inbound-серверы со счётчиками сессий.
- **Мультивыбор маршрутов**: секции маршрутизации и `direct`.
- **Протоколы**: чипы `TCP`, `UDP`, `QUIC` (UDP/443 с распознанным хостом помечается как `quic`).
- **Текстовые фильтры**: `Source IP...` (удобно для отладки отдельных IoT-устройств), `Dest IP / port...` (IP, домен, `:port`, `ip:port`), общий `Search`.
- **Колонки** (окно рендера по 250 строк, клик по значению копирует в буфер): `Host` (домен/порт, реальный IP, пометка `(FakeIP)`, `DNS upstream` / `Resolved IP`), `Type` (протокол + режим перехвата `TProxy`/`TUN`/`eBPF`/`Mixed`/`SOCKS`/`HTTP`/`Redirect`/`FakeIP`/`direct`), `Route` (секция, выбранный узел, правило или L1–L3 стратегия Desync), `Time`, `Downloaded`, `Uploaded`, `Source` (устройство, IP, inbound), `Close`.

### Действия над соединениями и устройствами

- **`×` в строке**: закрыть одно активное соединение ядра.
- **`Трассировка / QoS`**: открывает окно диагностики выбранного LAN IP (совпавшие секции, сессии, события) и позволяет переключить per-device QoS (`Normal`, `Gaming`, `Bulk`, `Boost`, `Boost 15m/30m/60m`).
- **`Сброс фильтра`**: двухшаговое закрытие только отфильтрованных сессий через `POST /api/core/connections/close-filtered` (сначала `dry_run: true` с предпросмотром количества и примеров, затем выполнение).
- **`Close all connections`**: сброс всех активных соединений.
- **`Pause / Resume updates`**: пауза обновления таблицы для спокойного изучения строк.

---

[Предыдущая: Клиенты, контроль и входящие серверы](ui-03-clients-servers.md) | [К оглавлению](README.md) | [Следующая: Настройки (Интерфейс, DNS, Сеть и Сервисы)](ui-05-settings-network.md)
