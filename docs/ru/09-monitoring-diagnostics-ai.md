# Мониторинг, диагностика и ИИ

[English](../en/09-monitoring-diagnostics-ai.md) | [К оглавлению](README.md)

Раздел `Аналитика` включает инструменты наблюдения за текущими потоками, анализа заблокированных DNS-запросов, глубокой системной диагностики и автоматического разбора инцидентов с помощью ИИ.

## Мониторинг сессий (`Аналитика -> Мониторинг сессий`)

![Мониторинг активных соединений и DNS-блокировок](../images/ru/13-monitoring.webp)

- **Активные, закрытые и заблокированные соединения**: три вкладки (`Активные`, `Закрытые`, `Заблокированные`) показывают целевой хост/SNI, протокол (`TCP`, `UDP`, `QUIC`), сработавшую секцию, длительность сессии, объём загруженных/отданных данных и исходное LAN-устройство (по хостнейму и IP).
- **Фильтры источников и массовое управление**: переключение между общим списком (`Все`), потоками `tachyon-core` (`Ядро Tachyon`) и прямыми потоками из таблицы ядра Linux (`Conntrack роутера`), фильтры по устройствам, маршрутам, сети и строке поиска, пауза обновления, закрытие отдельного соединения (`×`) или всех активных потоков кнопкой **`Закрыть все соединения`**.
- **Статистика блокировки DNS (`DNS Block Stats`)**: сводка за `1 час`, `24 часа`, `7 дней` или `Всё время` — число заблокированных запросов, уникальные клиенты, топы доменов, правил, списков и клиентов, интерактивный чип фильтрации по клиенту, поиск, таблица последних событий и кнопки `Обновить` / `Очистить`.
- **История переключений узлов (`Switch History`)**: журнал переключений балансировщиков (`/var/run/tachyon/selector_events.json`, до 100 событий) с причинами (`initial`, `failover`, `recovery`, `faster_same_tier`, `switch`, `active_ineligible`, `higher_priority_eligible`, `manual_restore`, `desync_degradation`).
- **Виджет Adblock на Дашборде**: компактный виджет `adblock` (4 варианта отображения и выбор периода `1h`, `24h`, `7d`, `all`) с быстрым переходом в `Мониторинг -> Заблокированные`.
- **Потоки WebSocket и управление сессиями**: живые каналы ядра `/api/core/ws/traffic`, `/api/core/ws/connections`, `/api/core/ws/logs`, двухшаговое закрытие только отфильтрованных потоков (`POST /api/core/connections/close-filtered`, с `dry_run` предпросмотром) и окно **`Трассировка / QoS`** для каждого LAN-устройства (`/api/diagnostics/device-trace`, `/api/devices/qos`).

## Диагностика, ресурсы ядра и Бортовой самописец (`Аналитика -> Диагностика`)

![Панель системной диагностики, ресурсов ядра и Flight Recorder](../images/ru/14-diagnostics-ai.webp)

### Карточки телеметрии в реальном времени

1. **Системная информация**: точные версии `Tachyon`, `LuCI App`, `Tachyon Core`, релиз ОС/прошивки и модель устройства, загрузка RAM (`used / total MB`), CPU, аптайм, количество активных секций, размер таблицы `conntrack` и статус контура `IPv6 + Leak Guard + FakeIPv6 + WebRTC`.
2. **Пропускная способность и баланс трафика**: 60-секундный график скоростей приёма/отдачи и соотношение трафика, прошедшего через туннельные секции, по сравнению с прямым выходом WAN.
3. **Ресурсы ядра, DNS-кэши и узлы**: точное потребление RSS и VM ядром `tachyon-core`, число записей в кэше DNS, обратном кэше и таблице FakeIP, статистика по каждому активно используемому направлению маршрутизации (активные сессии, число обращений, объём трафика). Кнопки **`Очистить кэши RAM`** и **`Перепроверить маршруты`** доступны мгновенно.
4. **Защита контура и Бортовой самописец (`Flight Recorder` & `Blackbox`)**:
   - Проверка утечек по контурам `IPv4`, `IPv6`, `WebRTC STUN` и перехвата DNS.
   - Состояние групп балансировки и кнопка **`Восстановить основные`** (`Restore Primary`) при переходе на резервный узел.
   - **Flight Recorder** (журнал последних трассировок и ошибок рукопожатия) и **Blackbox Snapshots** (до 5 кольцевых дампов состояния в `tmpfs` `/var/run/tachyon/blackbox`, автоматически захватываемых при `core_down`, `dns_unhealthy`, откатах LKG или вручную через `capture_blackbox`).

### Системный Doctor, проверки подсистем и инструменты

В диагностике доступны **6 карточек подсистем** (`DNS`, `TACHYON_CORE`, `INBOUNDS` при наличии серверов, `NFT` / `iptables` на Entware, `OUTBOUNDS`, `FAKEIP`) и модальные инструменты (сгруппированные в 4 Bento-секции + действие **`Восстановить обычный интернет / Restore Native Internet`**):

- **Интерактивные проверки и отчёты**: **Route Decision Explainer** (7 этапов + live-проверка ядром), **Check Services**, **IP & DNS Leak Test** (+ режим `Plus`), **Address Health**, **DNS Benchmark**, **Speedtest** (`/api/diagnostics/speedtest/*`), **MtuAutoScan** (`/api/diagnostics/mtu-scan`), **TLS / Donor Probe** (`probe-tls`), **Stability & Fleet Report** (3 вкладки: `overview`, `fleet`, `incidents` + `Service Health`), **Desync Strategy Fuzzer** (7 вкладок), **AI Chat & Tachyon Assistant** (история до 100 сообщений), **Recovery Bundle** (`/api/recovery/bundle`, `/api/recovery/verify`) и **Bug Report (YAML)**.
- **Local Doctor (`17` проверок)**: комплексная локальная проверка (включая `eBPF TC`, `stale_deleted_binary`, `ip_symlink_busybox`, `keenetic_fastnat_tun_conflict`, `quic_*`, `stream_service_down`, проверки Entware/Keenetic `entware_*`, `keenetic_tproxy_ppe_hint`, `config_quarantine`, `config_drift`, `fakeip6_config_drift`) с **каузальным подавлением симптомов** (`wan_down`, `clock_skew`, `core_binary_corrupt`, `core_stopped` скрывают вторичные следствия и выделяют `root_causes`).
- **Верифицированный ремонт и каталог исправлений (`src/remediation.rs`)**: **50 кодов Quick Fixes** в 4 уровнях риска (`safe`, `config_change`, `disruptive`, `advisory`), каталог `fixes-catalog`, режимы `SafeOnly` / `AllApproved` / `Selected`, `dry_run` / `force` и автоматический откат при ухудшении состояния.
- **Self-Heal (`src/self_heal.rs`)**: фоновое самовосстановление в режимах `observe`, `safe_auto` (по умолчанию) и `full_auto` по уровням **L0–L6**, с экспоненциальным backoff (`30s / 90s / 300s / 900s`), подавлением при `wan_down`, защитой fail-closed и жёстким лимитом записей во flash (`MAX_FLASH_WRITES_1H = 2`). Подробный разбор каждого экрана см. в [Аналитика: Диагностика и Мониторинг](ui-04-analytics.md).

## AI Doctor и локальный RAG

При активации **`enable_ai_doctor`** (в `Настройки -> ИИ и Watchdog`) Tachyon собирает анонимизированный диагностический срез и запускает многоступенчатый анализ:

- **Локальный режим и RAG (`enable_rag`)**: сопоставляет симптомы с базой знаний Tachyon и формирует индекс состояния (`0–100`), первопричины и быстрые исправления без отправки данных во внешние сервисы.
- **Агентный режим и провайдеры (AI Doctor v4)**: по умолчанию настроен `deepseek` (`deepseek-chat`); поддерживаются 3 протокола провайдеров — `OpenAiCompat` (`deepseek`, `openai`, `openrouter`, `aiapi-network`, `ollama`, `lmstudio`, `custom`), `Anthropic` и `Gemini` (для локальных `ollama` / `lmstudio` / loopback API-ключ не требуется). В агентном цикле (до `4` шагов) ИИ вызывает **8 read-only инструментов** (`get_core_health`, `get_flight_failures`, `get_anomalies`, `get_recent_logs`, `explain_route`, `search_kb`, `get_config_diff`, `get_recent_incidents`) с цепочкой фоллбэков `llm_agent -> llm_single_shot -> local_fallback`. Ключи изолируются через временный конфиг `curl -K`, а последние 5 отчётов сохраняются в истории браузера.

---

[Предыдущая: Устройства, родительский контроль, гостевой режим и QoS](08-devices-parental-guest-qos.md) | [К оглавлению](README.md) | [Следующая: Telegram-бот и управление парком роутеров](10-telegram-bot.md)
