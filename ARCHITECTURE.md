# Архитектура Tachyon

**Состояние аудита:** 2026-12-04  
**Исходная ревизия:** upstream `main`, `c0d973c241e6af00df0004d8241825c6b8c1558b`  
**Модель развёртывания:** один Rust binary, модульный монолит.

## 1. Архитектурное направление

Tachyon должен оставаться единым лёгким бинарным приложением для OpenWrt. Цель — не микросервисы и не немедленный workspace из множества crates, а чёткие внутренние границы с направленным графом зависимостей.

Основные правила:

1. Чистая доменная логика не зависит от HTTP, Ubus, Telegram, CLI, процессов или файловой системы.
2. Application/use-case слой координирует доменную логику через узкие интерфейсы.
3. Transport и platform adapters переводят внешние запросы в use cases, но не содержат дублирующих бизнес-правил.
4. Persisted configuration и runtime telemetry остаются разными источниками состояния.
5. Снимки состояния должны отражать read-set конкретной операции, а не копировать целые структуры.
6. Tokio lock guards не удерживаются через `await`; длительный filesystem/network I/O не выполняется под широкими state locks.
7. Изменения внутренней структуры не меняют persisted JSON, API, Ubus, MCP, CLI или Tachyon Core protocol без отдельной спецификации.

## 2. Текущая структура

В `src/main.rs` объявлены модули единого бинарного приложения. Отдельного `lib.rs` и Cargo workspace нет. Это разумная база для low-memory устройства и упрощает поставку.

| Модуль | Фактическая ответственность |
|---|---|
| `main.rs` | Composition root, CLI bootstrap, runtime, запуск daemon и shutdown |
| `store.rs` | `RouterStoreData`, `GlobalSettings`, `LiveTelemetry`, `AppState`, session state, миграции, восстановление и disk persistence |
| `config_gen.rs` | URI/protocol parsers, subscription parsers, normalization, source/outbound expansion, Core config compiler |
| `core_mgr.rs` | Core process lifecycle, Core/Clash requests, telemetry polling, subscription refresh, WARP и component update actions |
| `api.rs` | HTTP listener/parser, authentication, guest-mode access checks, API dispatch и endpoint handlers |
| `ubus_bridge.rs` | LuCI static serving/translations, JSON-RPC/Ubus, UCI sync, file/CGI bridge, CLI dispatch, status и metadata |
| `diagnostics.rs` | Local Doctor, diagnostic probes, route explain, DNS/leak checks, SNI/unlock probes, fuzzer orchestration и support bundle |
| `transaction.rs` | Config validation/planning, activation/verification, commit и Last Known Good |
| `snapshots.rs` | User profiles, import/export, binary backup/rollback и client transfer tickets |
| `watchdog.rs` | WAN/DNS/Core health, hysteresis, blackbox и self-healing |
| `net_stack.rs` / `net_stack_iptables.rs` | Network/firewall configuration и platform commands |
| `updater.rs` | Component release checks, update jobs и package orchestration |
| `smart_detect.rs` | Background Smart Detect и автоматическая маршрутизация |
| `adguard_hosts.rs` | Hosts-list update и DNS block telemetry |
| `ai_doctor.rs` | AI Doctor workflow |
| `tg_bot.rs` | Telegram bot; уже разделён на menus, ops, transport и fleet |
| `mcp.rs` | MCP stdio transport и tool dispatch |
| `sys_info.rs`, `platform*.rs` | OS/process/network discovery и platform adaptation |
| `crypto_gen.rs`, `simple_regex.rs` | Shared pure utilities |

Пользовательская документация уже разделена на 14 глав RU/EN. В исходной структуре отсутствовал отдельный engineering architecture overview и корневой roadmap; они добавляются этим изменением.

## 3. Масштаб крупных модулей

Размеры исходников на указанной upstream ревизии:

| Файл | Размер | Наблюдение |
|---|---:|---|
| `config_gen.rs` | ~1,47 МБ / 38 910 строк | 364 top-level functions; несколько независимых parser/compiler подсистем |
| `ubus_bridge.rs` | ~910 КБ / 23 542 строки | 312 top-level functions; transport, UCI, file bridge, CLI, status и metadata |
| `store.rs` | ~650 КБ / 16 489 строк | persisted models, live state, migration, normalization и I/O |
| `diagnostics.rs` | ~489 КБ | диагностика, probes, remediation и отчёты |
| `core_mgr.rs` | ~483 КБ / 12 133 строки | три `impl CoreManager`, lifecycle, telemetry, subscriptions и API |
| `net_stack.rs` | ~379 КБ | network policy и применение конфигурации |
| `api.rs` | ~249 КБ / 6 203 строки | 76 top-level functions; HTTP transport, auth, access policy и endpoints |
| `snapshots.rs` | ~96 КБ / 2 757 строк | профили, резервные копии, transfer tickets |

Размер сам по себе не доказывает runtime-проблему. Он показывает стоимость навигации, ревью, тестирования и изменения независимых подсистем.

## 4. Подтверждённые архитектурные проблемы

### 4.1 Циклическая зависимость store/config compiler

До текущего изменения граф содержал цикл:

```text
store.rs ──> config_gen.rs
    ^             │
    └─────────────┘
```

Причина была узкой: при восстановлении cached node metadata `store.rs` вызывал `config_gen::detect_country_code`. При этом сам `config_gen.rs` зависит от моделей `store.rs`.

В текущей ветке country/flag classifier вынесен в чистый `geo.rs`. Существующие пути `config_gen::detect_country_code` и `config_gen::extract_flag_emoji_country_code` сохранены через re-export. После изменения граф становится направленным:

```text
store.rs ───────────────> geo.rs
config_gen.rs ──────────> geo.rs
config_gen.rs ──────────> store.rs
```

### 4.2 Transport adapter leakage

`smart_detect.rs` вызывает `ubus_bridge` для синхронизации JSON/UCI-представления секций. Это связывает feature/application workflow с compatibility adapter. В целевой архитектуре Smart Detect должен вызывать use case или store/application API, а UCI/JSON синхронизация должна оставаться на границе адаптера.

`api.rs` и `ubus_bridge.rs` напрямую используют множество модулей состояния, диагностики, транзакций и сети. Это увеличивает поверхность связности и риск дублирования бизнес-логики.

### 4.3 Слишком широкий runtime state

`AppState` содержит отдельные locks для persisted store, live telemetry, sessions и session users. `LiveTelemetry` объединяет Core process status, throughput, connections, DNS/watchdog status, events, jobs, incidents, blackbox summaries и device telemetry в одной структуре под одним RwLock.

Уже применяемая стратегия narrow snapshots правильна. Следующий шаг — классифицировать read/write sets и измерить lock hold time до разделения telemetry на несколько доменных областей. Бездумное добавление locks может создать сложный lock order и ухудшить ситуацию.

### 4.4 Persistence и транзакционные границы

`AppState::save` выполняет синхронное сохранение, пока удерживается store read guard. `reload_from_disk` берёт store write guard до чтения, parsing и normalization файла. Это потенциально увеличивает время блокировки.

Существует отдельная Beads-задача по сериализации store reload с сохранением подписок. Её нужно решать совместно с transaction/commit lock и проверкой lost-update сценариев, а не простым переносом файлового I/O за пределы lock.

### 4.5 Жизненный цикл фоновых задач

Core background loop, AdGuard, Smart Detect и Telegram запускаются отдельными spawn-функциями. Core loop дополнительно создаёт detached задачи для subscription refresh, list updates и auto update. Shutdown ограничен бюджетом, после чего процесс завершает работу.

Это не повод менять runtime немедленно. Целевое улучшение — runtime-owned supervisor с cancellation signal, контролируемым join/abort и явными shutdown budgets для каждой группы задач.

### 4.6 Другие подтверждённые взаимные зависимости

Полный поиск production-вызовов по исходникам базовой ревизии `c0d973c` показывает, что цикл store/config compiler — не единственная взаимная связь. Подтверждены следующие пары:

| Пара модулей | Наблюдаемая связь | Архитектурное направление |
|---|---|---|
| `core_mgr ↔ diagnostics` | CoreManager вызывает DNS probe helpers; diagnostics использует CoreManager как исполнитель | Вынести DNS packet/probe primitives в чистый модуль, а workflow оставить в application layer |
| `core_mgr ↔ watchdog` | CoreManager хранит WatchdogState и вызывает watchdog ticks; watchdog вызывает CoreManager | Вынести watchdog policy/state machine в отдельный application service с узким Core port |
| `core_mgr ↔ updater` | CoreManager вызывает list/component update helpers; updater использует CoreManager для Core operations | Разделить update policy/orchestration и Core lifecycle adapter |
| `core_mgr ↔ ubus_bridge` | CoreManager проверяет daemon mode и синхронизирует compatibility cache; Ubus bridge использует CoreManager | Убрать daemon-mode и section-sync state из Ubus module в runtime/compat services |
| `config_gen ↔ net_stack` | Compiler читает network policy helpers; net_stack использует config_gen для canonical ruleset names и parsers | Вынести общие pure routing/ruleset policy functions в нейтральный domain module |
| `net_stack ↔ net_stack_iptables` | net_stack dispatches iptables backend; iptables adapter imports shared marks, ports and policy helpers from net_stack | Выделить `network_policy`/shared types и оставить backend dependency однонаправленной |
| `store ↔ sys_info` | Store хранит `LanDevice`/`ProcessIdentity`; sys_info использует store runtime cache functions | Перенести shared telemetry/process DTOs в neutral model module; отделить discovery от cache ownership |
| `store ↔ platform` | Store вызывает platform paths/durable I/O; platform использует `PortableAtomicU64` из store | Перенести portable synchronization primitive в нейтральный `sync_primitives` module; persistence adapter должен зависеть от domain types, не наоборот |

Это список подтверждённых production call edges, а не утверждение, что все эти пары имеют одинаковую стоимость или должны быть исправлены одновременно. Тестовые ссылки не используются как основание для таблицы.

### 4.7 Приоритет исправления циклов

1. Чистые shared helpers/types (`geo`, country/node metadata, portable atomics, telemetry DTOs) — низкий риск и понятный контракт.
2. Network policy/firewall backend boundaries — средний риск; нужны fixture tests для nftables/iptables output.
3. CoreManager orchestration cycles — высокий риск; сначала карта side effects, ports и lifecycle tests, затем extraction.
4. Transport adapters — переносить state/sync helpers в специализированные adapters без дублирования global cache, locks или persistence.

## 5. Runtime guardrails, которые нужно сохранить

- Tokio runtime создаётся как `new_current_thread()`.
- Blocking pool ограничен четырьмя потоками.
- Thread stack size задан в 512 KiB.
- HTTP concurrency semaphore ограничивает число соединений.
- HTTP request body ограничен 2 MiB.
- Существуют bounded rings/maps для logs, events, jobs, throughput, node latencies и других telemetry collections.
- CI проверяет full и light builds, MIPS32 atomic compatibility, Pure-Rust dependency tree, musl targets, ARMv6/ARMv7 packages, frontend и packagers.

Не переводить runtime на multi-thread и не увеличивать лимиты без воспроизводимых измерений на representative router hardware.

## 6. Целевая модульная архитектура

```mermaid
flowchart TD
    Runtime["Runtime / main composition root"]
    Adapters["Adapters: HTTP, Ubus, MCP, Telegram, OpenWrt, Core, Filesystem"]
    Application["Application use cases: transactions, diagnostics, subscriptions, updates"]
    Domain["Domain: models, routing rules, parsing, validation, config compilation"]
    Runtime --> Adapters
    Runtime --> Application
    Adapters --> Application
    Application --> Domain
```

Принципы зависимостей:

- Domain не импортирует transport/platform/runtime.
- Application координирует domain и узкие ports.
- Adapters реализуют transport/platform side effects и вызывают application.
- Runtime собирает конкретные реализации и управляет жизненным циклом.
- Все границы вводятся постепенно внутри текущего crate. Новые crates рассматриваются только после стабилизации внутренних модулей.

## 7. План декомпозиции

| Подсистема | Предлагаемые внутренние границы |
|---|---|
| Store | models/settings, telemetry, persistence/recovery, migrations, sessions |
| Config generation | protocol parsers, subscription parsers, normalization, outbound builder, compiler |
| Core manager | process lifecycle, Core/Clash client, telemetry poller, subscription engine, component updater |
| Ubus bridge | static/http compatibility, JSON-RPC dispatcher, UCI adapter, file/CGI bridge, CLI, metadata |
| API | HTTP transport, auth/access middleware, endpoint handlers/use cases |
| Diagnostics | check registry, probes, report model, remediation/quick fixes, support bundle |
| Snapshots | profiles/import-export, binary backup/rollback, transfer tickets |
| Runtime workers | worker supervisor, cancellation, shutdown budgets |

Это целевые seams, не массовый перенос файлов в одной PR. Каждый extraction должен сопровождаться characterization tests и сохранением external contracts.

## 8. Приоритеты

1. Убрать подтверждённые циклы зависимостей чистыми shared modules.
2. Продолжить narrow state snapshots и устранение ненужных глубоких копий.
3. Сериализовать persistence/reload/transaction flows и уменьшить lock hold time безопасно.
4. Выделить application use cases из API/Ubus compatibility handlers.
5. Разбить крупные модули по стабильным функциональным границам.
6. Ввести управляемый lifecycle фоновых workers.
7. Только после этого оценивать Cargo workspace и optional dependency graph.

## 9. Проверка изменений

Для каждой архитектурной PR обязательны:
- exact base/head SHA и минимальный changed-file set;
- rustfmt, Clippy и unit tests;
- full и light edition;
- tests для сохранения JSON/API/Ubus/MCP/CLI контрактов, если они затронуты;
- Pure-Rust audit, MIPS32, musl, ARMv6/ARMv7 и package CI;
- отсутствие production router/Core runtime changes;
- отсутствие неподтверждённых performance claims.

Performance claims разрешены только после benchmark с описанными hardware, dataset, repetitions и измеряемыми метриками.
