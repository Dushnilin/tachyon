# ROADMAP — Tachyon / Tachyon Core

**Обновлено:** 2026-12-04  
**Текущая upstream ревизия:** `c4247e09111fa93ae1d94dc50a3b4a190f058ec7`  
**База PR #680/#681 при открытии:** `c0d973c241e6af00df0004d8241825c6b8c1558b`

Этот файл — отдельный живой roadmap проекта. При каждом следующем запросе по Tachyon обновлять статус, историю, блокеры и точные CI/commit evidence. Не перезаписывать историю предыдущих этапов.

## Цель

Развивать Tachyon как модульный, лёгкий и надёжный single-binary control plane для Tachyon Core/OpenWrt. Снижать лишнее копирование, время удержания locks и связанность модулей без изменения поведения работающего роутера.

## Неизменяемые ограничения

- Только Tachyon и Tachyon Core; альтернативные ядра не рассматриваем.
- Не менять production router, DNS, WireGuard, routing, firewall или Core runtime в рамках архитектурных PR.
- Не останавливать и не перезапускать production services.
- Не менять persisted JSON, API, Ubus, MCP, CLI и Core protocol без отдельной спецификации.
- Не делать merge, auto-merge, package promotion или deployment без отдельного согласования.
- Сохранять low-memory runtime guardrails.
- Не заявлять проценты ускорения без воспроизводимого benchmark.

## P0 — текущая серия оптимизаций состояния

### PR #680 — Ubus leak check

- [x] Убрать полные копии `RouterStoreData` и `LiveTelemetry` в Ubus leak check.
- [x] Сузить settings snapshot, прочитать только `core_running`, первый DNS address.
- [x] Сохранить Main route resolution/fallback и payload schema.
- [x] CI `47292743849` на head `07fc7e76` — SUCCESS; formatting, Clippy, tests, Pure-Rust audit, MIPS32, musl, Frontend/Locale, ShellCheck/Packager и ARM release package build прошли.
- [x] PR #680 переведён в Ready for review.
- [x] Текущий upstream `c4247e0` не меняет `src/ubus_bridge.rs`; PR остаётся mergeable=true.
- [ ] Перепроверить CI на актуальном base перед merge; автоматическое обновление ветки недоступно в текущем workflow.
- [ ] Получить review и исправить замечания.
- [ ] Не выполнять merge без отдельного разрешения.

PR: https://github.com/Dushnilin/tachyon/pull/680  
Head: `07fc7e76cc607c1485a7253d7865563aef38b4ea`  
Base: `c0d973c241e6af00df0004d8241825c6b8c1558b`

### Остальные PR #669–#678

- [x] Все ранее подтверждённые CI runs прошли.
- [ ] Сверить каждый head с актуальным upstream main перед ревью/merge.
- [ ] Обновлять по одной ветке, повторять CI; не выполнять массовый rebase.
- [ ] Особое внимание общим изменениям `src/diagnostics.rs` в #670/#672/#673/#674.
- [ ] Не выполнять merge автоматически.

## P1 — архитектурные границы

### PR #681 — устранить цикл store/config_gen

PR: https://github.com/Dushnilin/tachyon/pull/681  
Base: `c0d973c241e6af00df0004d8241825c6b8c1558b`  
CI run: `47298048647` (Rust unit tests/musl checks in progress at last check)

Beads: `hl4252bdf-6eu`  
OpenSpec: `tachyon-modular-boundaries-and-store-config-cycle`

- [x] Проведён source-backed аудит дерева модулей и зависимостей.
- [x] Подтверждён цикл `store -> config_gen -> store`.
- [x] Выделен чистый `src/geo.rs` с классификацией флагов/стран.
- [x] Сохранены `config_gen::detect_country_code` и `config_gen::extract_flag_emoji_country_code` через re-export.
- [x] `store.rs` переключён на `crate::geo`.
- [x] Добавлены тесты flag/RU/EN/city/ISO/unknown cases.
- [x] Добавить `ARCHITECTURE.md` и этот root `ROADMAP.md` в PR.
- [x] Открыть Draft PR #681.
- [ ] Дождаться CI full/light и review.
- [x] Сверить с новым upstream `c4247e0`: PR остаётся mergeable=true, ahead 12 / behind 5; новые upstream изменения затрагивают `store.rs`, но не конфликтуют по текущему diff.
- [ ] После CI повторно оценить mergeability и актуальность merge-base.
- [ ] Не выполнять merge.

### Следующие архитектурные этапы

- [ ] Убрать зависимость `smart_detect -> ubus_bridge`: выделить application/store use case, оставить UCI JSON sync в adapter. Beads: `hl4252bdf-eh3` (после `hl4252bdf-yfv`).
- [ ] Перенести `PortableAtomicU64` из `store.rs` в `sync_primitives.rs`, сохранить `store::PortableAtomicU64` re-export. Beads: `hl4252bdf-yfv`.
- [ ] Разделить transport и use-case ответственность в `api.rs` и `ubus_bridge.rs`.
- [ ] Разделить `config_gen.rs` на protocol parsers, subscription parsers, normalization, outbound builder и compiler.
- [ ] Разделить `store.rs` на model, telemetry, persistence/recovery и migrations.
- [ ] Разделить `core_mgr.rs` на process lifecycle, Core/Clash client, telemetry и subscription engine; отдельно устранить подтверждённые reciprocal edges с diagnostics/watchdog/updater/ubus_bridge.
- [ ] Разорвать `config_gen ↔ net_stack`: вынести общие ruleset/network policy helpers в pure domain module.
- [ ] Разорвать `net_stack ↔ net_stack_iptables`: вынести shared marks/ports/policy в нейтральный модуль, оставить однонаправленный firewall backend.
- [ ] Разорвать `store ↔ sys_info/platform`: вынести `LanDevice`, `ProcessIdentity`, `PortableAtomicU64` и runtime cache contracts в neutral modules.
- [ ] Переосмыслить имя/структуру `snapshots.rs`: сейчас это user profile/backup/transfer module, а не state snapshot abstraction.
- [ ] Добавить runtime-owned worker supervisor с cancellation и контролируемым join/abort.

## P1 — состояние и транзакции

- [x] Не дублировать уже интегрированные upstream fixes по reload/transaction ordering (#561/#565, commit `a9461377a3d70e9fc032ac14febf4e326e2ec085`) и subscription due-scan (#662, commit `3e21a39d37c2fc00d9c04825a04654003f03d65b`).
- [ ] Сохранить `hl4252bdf-asj` как историческую tracking-запись; закрывать только штатным workflow после проверки receipts.
- [ ] Отдельно измерить время удержания store read/write locks во время save/reload.
- [ ] Рассматривать перенос JSON/file I/O за пределы lock только с generation/CAS и transaction lock против lost updates; не менять существующую синхронизацию механически.
- [ ] Продолжать narrow snapshots для API discovery, Telegram status, Local Doctor, AI Doctor, FakeIP Probe, bootstrap, subscription refresh и telemetry.
- [ ] Разделять persisted configuration, live observations, session/security state и worker/job state.
- [ ] Не дробить `LiveTelemetry` на множество locks до анализа lock order и измерений.

## P1 — следующие задачи Beads

| ID | Направление | Зависимость |
|---|---|---|
| `hl4252bdf-htx` | DNS benchmark/fuzzer CLI dispatch до full snapshots | #680 |
| `hl4252bdf-7lr` | Core telemetry metadata snapshot | `hl4252bdf-wiv` / PR #675 |
| `hl4252bdf-asj` | Историческая tracking-запись: reload/transaction fixes интегрированы; #662 due-scan тоже в main | Не дублировать; закрывать только через workflow receipts |
| `hl4252bdf-olr` | API discovery narrow store snapshot | Независимая |
| `hl4252bdf-evi` | Telegram status narrow store snapshot | Независимая |
| `hl4252bdf-3xk` | LiveTelemetry/status lock scope | Зависит от endpoint read-set audit |
| `hl4252bdf-yfv` | Move PortableAtomicU64 to neutral sync_primitives | `hl4252bdf-6eu` |
| `hl4252bdf-eh3` | Decouple Smart Detect from Ubus compatibility bridge | `hl4252bdf-yfv` |

Не начинать конфликтующие изменения одного файла параллельно. Сначала завершать или явно stack-ить зависимые PR.

## P2 — модульная декомпозиция

- [ ] `config_gen`: protocol parsers по семействам, единые parser contracts и common normalization.
- [ ] `ubus_bridge`: JSON-RPC dispatcher, UCI adapter, file bridge, CLI и status metadata.
- [ ] `api`: HTTP parser/transport, authentication/access middleware и endpoint handlers.
- [ ] `diagnostics`: check registry, probes, reports, quick fixes и support bundle.
- [ ] `core_mgr`: process lifecycle, Core client, telemetry poller, subscription refresh.
- [ ] `snapshots`: profiles, backup/rollback и transfer tickets.
- [ ] `store`: data models, persistence/recovery, migrations и live telemetry.
- [ ] Characterization tests до каждого extraction; public/internal paths сохранять временными re-export, пока callers не мигрируют.

## P2 — runtime и concurrency

- [ ] Составить inventory всех background workers, intervals, spawned child tasks, cancellation points и shutdown budgets.
- [ ] Разработать TaskSupervisor на уровне runtime с cancellation signal и контролируемым завершением.
- [ ] Сохранить текущий current-thread Tokio runtime, 4 blocking threads и 512 KiB stack до измерений.
- [ ] Сохранить HTTP concurrency, request-size limits и bounded telemetry.
- [ ] Проверить detached subscription/list/update tasks на overlap, backpressure и дедупликацию.

## P2 — features и dependencies

- [ ] Проверить реальную пользу `full`/`light` feature layout и optional dependency candidates.
- [ ] Измерить бинарный размер, compile time и dependency graph full/light до изменения Cargo.toml.
- [ ] Не делать зависимости optional только ради эстетики: проверять target matrix и package build.

## P3 — возможный multi-crate workspace

- [ ] Рассматривать только после стабилизации internal module boundaries.
- [ ] Кандидаты: domain/config, application/use-cases, platform adapters.
- [ ] Сравнить compile times, test isolation, dependency constraints и binary size.
- [ ] Не разделять на процессы/сервисы без доказанной операционной выгоды.

## Документация и качество

- [x] Добавить инженерный architecture overview.
- [x] Создать отдельный root `ROADMAP.md`.
- [ ] Обновлять roadmap при каждом запросе и фиксировать exact commit/CI evidence.
- [ ] Для архитектурных решений добавлять ADR/OpenSpec proposal.
- [ ] Все PR описывать на русском, с scope/non-goals, тестами, рисками и compatibility.
- [ ] Сохранять чистый diff и отдельные PR для независимых изменений.

## Журнал

### 2026-12-04 — архитектурный аудит и первый extraction

- Upstream baseline: `c0d973c241e6af00df0004d8241825c6b8c1558b`.
- PR #680 получил полный CI SUCCESS (`47292743849`) и переведён в Ready for review; merge не выполнялся.
- Source audit подтвердил cycle `store -> config_gen -> store`, coupling `smart_detect -> ubus_bridge`, широкую `LiveTelemetry` lock область и detached background tasks.
- Создан Beads task `hl4252bdf-6eu` и валидированный OpenSpec change `tachyon-modular-boundaries-and-store-config-cycle`.
- Ветка `codex/modular-architecture-geo-boundary` создана от upstream main.
- Country classifier вынесен в `src/geo.rs`; существующие пути re-export сохранены; store больше не импортирует config_gen.
- Добавлены тесты классификации и подготовлены архитектурная документация и отдельный roadmap.
- Router/Tachyon Core runtime/config/network не изменялись.


### 2026-12-04 08:18 UTC — PR #681
- Создан Draft PR #681: https://github.com/Dushnilin/tachyon/pull/681.
- Head `0b27908a6bbb22f89cde40587b181404577431f9`, base `c0d973c241e6af00df0004d8241825c6b8c1558b`; diff: 6 files, +527/-155.
- Ветка содержит чистый geo module, re-export compatibility, удаление store->config_gen import, ARCHITECTURE.md и ROADMAP.md.
- CI run `47296308592` запущен; PR остаётся Draft до полного CI PASS.
- PR #680 CI `47292743849` подтверждён как SUCCESS; PR #680 Ready for review, не слит.


### 2026-12-04 08:22 UTC — следующий архитектурный этап
- Создан Beads task `hl4252bdf-eh3`: вынести JSON/UCI compatibility persistence из `ubus_bridge` в отдельный adapter и убрать прямую зависимость `smart_detect -> ubus_bridge`.
- Зафиксирована зависимость `hl4252bdf-eh3` от `hl4252bdf-6eu`, чтобы не конфликтовать по module wiring в `main.rs`.


### 2026-12-04 08:27 UTC — расширенная карта зависимостей
- Дополнительный source scan подтвердил production reciprocal edges: `core_mgr ↔ diagnostics`, `core_mgr ↔ watchdog`, `core_mgr ↔ updater`, `core_mgr ↔ ubus_bridge`, `config_gen ↔ net_stack`, `net_stack ↔ net_stack_iptables`, `store ↔ sys_info`, `store ↔ platform`.
- Эти циклы внесены в ARCHITECTURE.md с конкретными call responsibilities и разными уровнями риска. Не объявлять массовый refactor: сначала pure shared types/helpers, затем network backend, потом CoreManager orchestration.


### 2026-12-04 08:29 UTC — CI checkpoint
- PR #681 current CI run `47297844569`: ShellCheck/Packager PASS; Rust Clippy and Frontend locale sync were still running at last check.
- Architecture docs now record the additional reciprocal module dependencies and staged order of extraction.


### 2026-12-04 08:35 UTC — upstream drift and task sequencing
- Upstream main advanced to `c4247e09111fa93ae1d94dc50a3b4a190f058ec7` (5 commits after PR base `c0d973c`). New commit changes selective TProxy defaults, game-console UDP bypass, `store.rs`, `net_stack.rs` and docs/frontend; no production router changes were performed by this work.
- PR #680 remains mergeable=true, only changes `src/ubus_bridge.rs`; its previous CI run `47292743849` passed, but CI should be rechecked against current main before merge.
- PR #681 remains Draft/mergeable=true; CI-tested PR head was `51610c9d88643e3fc4459a8f19e167e765b43ae5`, base at opening `c0d973c`, ahead 12 / behind 5. CI `47298048647`: Frontend/Locale and ShellCheck/Packager PASS; Rust job at unit tests/musl stage at last check.
- Created Beads `hl4252bdf-yfv` / OpenSpec `portable-atomic-neutral-module` to break platform→store via neutral sync primitive; `hl4252bdf-eh3` is now sequenced after it.

- The roadmap synchronization itself produced commit `0b47de99963d208843104f3188d3f9699a416a2c`; this is the latest PR head and requires a fresh CI run before review readiness.


### 2026-12-04 08:44 UTC — cleanup transaction roadmap
- Повторно проверен PR #662: closed (not merged), maintainer подтверждает интеграцию subscription due-scan в main commit `3e21a39d`.
- Предыдущие store reload/transaction synchronization fixes #561/#565 уже интегрированы в main commit `a9461377`.
- Убрана неверная формулировка о необходимости повторной реализации этих fixes. Остались только отдельный lock-duration audit и CAS review при наличии конкретного race evidence.
