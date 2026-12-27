# Tachyon Native Preact UI (1-в-1 с v2.0.5-beta.8, Zero Legacy) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Заменить унаследованный фронтенд `ui/src/v2/` + `ui/src/runtime/` и мост `src/api/ui_bridge.rs` собственным лёгким Preact + TypeScript интерфейсом на прямых Rust `/api/*` и WebSocket эндпоинтах с `.gz`-only упаковкой, сохранив 100% 1-в-1 дизайн, 18 тем, RU/EN словарь и весь функционал `v2.0.5-beta.8`.

**Architecture:** Сперва закрываются недостающие нативные REST-ручки в `src/api/dispatch.rs` и `.gz`-only раздача/упаковка (`src/ui_static.rs`, `tools/build_{openwrt,entware}_pkg.py`), чтобы новый UI нигде не зависел от `/api/ui/{sections,exec,fs}`. Затем параллельно с эталоном `ui/src/v2/` (для поэкранной визуальной сверки и автотеста покрытия 203 опций настроек) собирается чистое дерево `ui/src/native/` на Preact (`4 KB gz`) с lazy-чанками по разделам и точным CSS-слоем `beta.8` без `#cbi-*`. После полной E2E-приёмки всех 20 экранов и ~25 модалок на `127.0.0.1:18680` выполняется переключение entry point, удаление `ui/src/v2/`, `ui/src/runtime/` и `src/api/ui_bridge.rs`, прунинг `ru.json` и локальная сборка пакетов.

**Tech Stack:** Rust (`tokio`, `serde_json`, `anyhow` — без новых крейтов), Preact (`preact` + `preact/hooks` — ~4 KB gz), TypeScript 5.8, Vite 6.2 (lazy chunks + `cssCodeSplit` + light edition strip), Vitest + jsdom, Python 3 stdlib (`build_openwrt_pkg.py`, `build_entware_pkg.py`).

**Spec:** [docs/superpowers/specs/2026-12-27-native-preact-ui-1to1-design.md](file:///g:/tachyon/docs/superpowers/specs/2026-12-27-native-preact-ui-1to1-design.md)

## Global Constraints

- **Нулевой регресс дизайна и функционала:** 100% 1-в-1 соответствие `v2.0.5-beta.8` по макету, отступам, анимациям, 18 темам + 5 шрифтам + 4 моно-шрифтам + 3 плотностям, всем 20 экранам, всем 203 опциям настроек и всем ~25 модалками.
- **Строгие бюджеты размера после финального переключения:** app-бандл `dist ≤ 280 KB gz` (стартовый чанк дашборда `≤ 110 KB gz`), `dist-light ≤ 200 KB gz`; флэш `/usr/share/tachyon/ui` целиком (`.gz`-only + `TwemojiCountryFlags.woff2` + `index.html`) `≤ 480 KB` (`full`) / `≤ 360 KB` (`light`); `aarch64` `.apk`/`.ipk` `≤ 5.3 MiB` (`full`) / `≤ 3.6 MiB` (`light`).
- **Чистые зависимости:** в Rust `Cargo.toml` не добавляется ни одного нового крейта; в `ui/package.json` единственная runtime-зависимость — `preact`.
- **Граница `full` / `light`:** `vite build --mode light` вырезает full-only модули (`server`, `parental`, `telegram`, `ai-doctor`, `stream`, `tv-skip`, `fuzzer`, `warp-auto`) на этапе сборки; `ui/scripts/gzip-dist.mjs` валит сборку при утечке full-only чанков в `dist-light`.
- **Нейтральная терминология и Zero AI Slop (`AGENTS.md`):** никаких запрещённых терминов и упоминаний сторонних проектов в новом коде, стилях, комментариях, документации и коммитах; `.trs` по умолчанию для всех встроенных пресетов; окончания строк строго LF; `openwrt/launcher.js` сохраняется.
- **Безопасность и защита роутера:** не ослаблять `BLOCKED_SETTINGS_KEYS` в `/api/settings/save` и существующие тесты `src/api/tests.rs`; **никаких `git push` на GitHub** и **никакого деплоя на `192.168.1.1`** до полной верификации и явной команды пользователя.
- **Атомарность MIPS32 (`src/store/mod.rs`):** не использовать 64-bit `AtomicU64`/`AtomicI64` в Rust-коде.

## Review Focus

1. **Редактирование и сохранение замаскированных секретов (`"[REDACTED]"`):** отправка `"[REDACTED]"` или пустого поля из формы настроек в `/api/config/apply-batch` или `/api/settings/secrets` не должна затирать сохранённый секрет (`agent_api_token`, `yacd_secret_key`, `server_subscription_token`, `ai_doctor_api_key`, `admin_pass_hash`). Покрывается тестами в Task 1 и Task 10.
2. **Клиент без `Accept-Encoding: gzip` против `.gz`-only пакета:** запрос `GET /` (plain `index.html`) и `GET /assets/*.js` без заголовка `gzip` на `.gz`-only каталоге должен отдавать валидный ответ (`index.html` напрямую, `.js.gz` через `gzip -dc` на Linux или `406` с `Vary: Accept-Encoding` при отсутствии `gzip`), не возвращая молчаливый 404 или бинарный мусор. Покрывается тестами в Task 2.
3. **Фантомные несохранённые изменения и наложение бейджа в топбаре:** после чистой загрузки `/api/bootstrap` + `/api/store` счётчик `draftStore.dirtyCount` обязан быть равен `0` (никакого бейджа `1` при старте), а при `dirtyCount > 0` кнопка истории расширяется без перекрытия `Поиск Ctrl+K` на `1440×900` и `390×844`. Покрывается тестами в Task 3 и Task 5.
4. **Несохранённые черновики в Rule Tracer и DNS Speed Test:** запуск теста скорости DNS с только что добавленным в `DynamicList` сервером и трассировка несохранённого условия в модалке `ConditionModal` должны проверять текущее состояние формы, а не только старые сохранённые данные. Покрывается тестами в Task 1, Task 7 и Task 10.
5. **Истечение сессии (HTTP 401) и перезагрузка `tachyon-core` во время открытой модалки/потока WS:** при 401 клиент мгновенно переводит UI на `LoginScreen` без бесконечных циклов поллинга и утечек WebSocket-таймеров; при кратковременном обрыве WS мониторинг и дашборд переподключаются с backoff и фолбэком на REST. Покрывается тестами в Task 3 и Task 9.

---

### Task 1: Нативные Rust REST-ручки и атомарное сохранение черновика

**Files:**
- Modify: `src/api/dispatch.rs`
- Modify: `src/api/payloads.rs`
- Modify: `src/diagnostics.rs` (вынести общие helper-функции `start_dns_speed_test_job` / `read_dns_speed_test_status` из `src/ubus_bridge/mod.rs` или вызвать напрямую)
- Modify: `src/api/tests.rs`

**Interfaces:**
- Consumes: `AppState`, `CoreManager`, `apply_settings_save_payload`, `apply_guest_mode_save_payload`, `apply_telegram_save_payload`, `diagnostics::*`, `ubus_bridge::*`.
- Produces (новые HTTP JSON контракты):
  - `POST /api/dns/speed-test/start` body `{ protocol: string, servers: string[], udp_servers?: string[], domains: string[] }` -> `{ ok: true, id: string }`
  - `GET /api/dns/speed-test/status` -> `{ ok: true, id: string, running: boolean, progress: number, domains: string[], results: DnsSpeedServerResult[], error?: string }`
  - `POST /api/watchdog/action` body `{ action: "start" | "stop" | "reset_backoff" }` -> `{ ok: true, running: boolean }`
  - `POST /api/telegram/action` body `{ action: "start" | "stop" | "restart" }` -> `{ ok: true, running: boolean }` (gating `#[cfg(feature = "tg-bot")]`)
  - `POST /api/outbounds/probe-url` body `{ target: string, url: string, timeout_ms?: number }` -> `{ ok: true, delay_ms?: number, status?: number, error?: string }`
  - `POST /api/outbounds/fptn-decode` body `{ token: string }` -> `{ ok: true, servers: Value[] }`
  - `POST /api/rulesets/preview` body `{ name?: string, url?: string, format?: "trs" | "srs", limit?: number }` -> `{ ok: true, items: string[], total: number }`
  - `POST /api/conditions/trace` (расширение): опциональное поле `draft_condition?: Value` для трассировки несохранённого условия
  - `GET /api/runtime/section-state` -> `{ ok: true, priority: Record<string, Value>, section_cache: Record<string, Value>, errors: Record<string, string> }`
  - `POST /api/settings/secrets` body `{ agent_api_token?: string, yacd_secret_key?: string, server_subscription_token?: string }` (игнорирует `"[REDACTED]"` и пропущенные поля, сохраняет только переданные новые значения) -> `{ ok: true }`
  - `POST /api/config/apply-batch` body `{ settings?: Value, telegram?: Value, guest_mode?: Value, apply?: boolean }` -> `{ ok: true, revision_id?: string }` (одна транзакция store, одна ревизия `config_history`, один reload; не трогает `admin_pass_*` и `BLOCKED_SETTINGS_KEYS`)
  - `POST /api/ui/prefs` (расширение): принимает и сохраняет `ui_mode`, `sidebar_pos`, `accent_theme`, `dashboard_layout`, `studio_views`, `layout_width`, `sidebar_collapsed`, `topbar_collapsed`, `dashboard_show_hidden`.

- [ ] **Step 1: Написать падающие unit/API тесты в `src/api/tests.rs`**

Добавить тесты:
- `test_apply_batch_atomic_preserves_secrets_and_single_revision` (проверяет атомарное обновление `settings + telegram + guest_mode`, сохранение `admin_pass_hash`/`agent_api_token` при отправке `"[REDACTED]"`, ровно 1 ревизию в `config_history`)
- `test_settings_secrets_endpoint_updates_and_preserves_redacted` (проверяет обновление `agent_api_token` и сохранение старого значения при `"[REDACTED]"`, не ломая существующий тест `BLOCKED_SETTINGS_KEYS`)
- `test_ui_prefs_persists_full_layout_fields` (проверяет сохранение `dashboard_layout`, `studio_views`, `layout_width`, `sidebar_collapsed`, `topbar_collapsed`, `dashboard_show_hidden`)
- `test_dns_speed_test_and_runtime_section_state_routes` (проверяет `GET /api/dns/speed-test/status` и `GET /api/runtime/section-state` 200 JSON-схему, плюс `POST /api/conditions/trace` с `draft_condition`)

- [ ] **Step 2: Запустить тесты и убедиться, что новые тесты падают**

Run: `cargo test --locked test_apply_batch_atomic_preserves_secrets`
Expected: FAIL (новые маршруты/функции ещё не реализованы).

- [ ] **Step 3: Реализовать новые REST-обработчики и хелперы**

- Вынести обработчики `dns_speed_test_start`/`status`, `probe_outbound_url`, `fptn_decode`, `ruleset_preview`, `runtime_section_state`, `watchdog_action`, `telegram_action` в переиспользуемые async-функции (обёрнутые в `Box::pin(...)` в `dispatch.rs`, чтобы не раздувать стек future!).
- Реализовать `apply_settings_secrets_payload` и `apply_batch_config_payload` в `src/api/payloads.rs` с сохранением `[REDACTED]` и `admin_pass_*`.
- Расширить `POST /api/ui/prefs` на все 9 полей раскладки UI.
- Расширить `POST /api/conditions/trace` поддержкой `draft_condition`.

- [ ] **Step 4: Прогнать Rust проверки (`full`, `light`, `clippy`, `fmt`)**

Run: `cargo fmt --check; cargo clippy --all-targets -- -D warnings; cargo clippy --no-default-features --features light --all-targets -- -D warnings; cargo test --locked --lib api::tests`
Expected: 0 warnings, все тесты PASS (включая старый security-тест `BLOCKED_SETTINGS_KEYS`).

- [ ] **Step 5: Коммит**

```bash
git add src/api/dispatch.rs src/api/payloads.rs src/api/tests.rs src/diagnostics.rs src/ubus_bridge/
git commit -m "feat(api): добавить нативные REST-ручки и атомарный apply-batch для нового UI"
```

---

### Task 2: `.gz`-only отдача статики в Rust и `.gz`-only упаковка OpenWrt/Entware

**Files:**
- Modify: `src/ui_static.rs`
- Modify: `src/api/mod.rs` (обработка fallback распаковки / `406`)
- Modify: `tools/build_openwrt_pkg.py:540-565`
- Modify: `tools/build_entware_pkg.py:77-105`
- Test: `src/ui_static.rs` (`mod tests`), `tools/test_openwrt_pkg.py`, `tools/test_entware_pkg.py`

**Interfaces:**
- Produces:
  - `ui_static::ResolvedUiAsset` с полем `needs_decompress: bool` (когда на диске есть только `<file>.gz`, а клиент прислал `accept_gzip = false`).
  - В `src/api/mod.rs`: при `needs_decompress == true` на Linux распаковка через `tokio::process::Command::new("gzip").args(["-dc", path])` (лимит вывода 8 MiB); при отсутствии `gzip` — HTTP `406 Not Acceptable` с заголовком `Vary: Accept-Encoding`.
  - В `tools/build_openwrt_pkg.py::_collect_view_assets` и `tools/build_entware_pkg.py::_collect_view_assets`: если для текстового ассета (`.js`, `.mjs`, `.css`, `.json`, `.svg`) существует парный `<rel>.gz`, в пакет включается **только `<rel>.gz`**, а сырой файл пропускается; `index.html` всегда сохраняется в обоих видах (`index.html` + `index.html.gz`), бинарные `.woff2`/`.png`/`.ico` сохраняются как есть.

- [ ] **Step 1: Написать падающие тесты в `src/ui_static.rs`, `tools/test_openwrt_pkg.py` и `tools/test_entware_pkg.py`**

- `test_resolve_ui_asset_gz_only_sets_needs_decompress_for_non_gzip_client`: в каталоге лежит только `assets/app-1234.js.gz` (без сырого `.js`); при `accept_gzip = true` → `is_gzip = true, needs_decompress = false`; при `accept_gzip = false` → `is_gzip = false, needs_decompress = true, path = app-1234.js.gz`.
- В `tools/test_openwrt_pkg.py` и `tools/test_entware_pkg.py`: создать временный `views_dir` с `index.html` + `index.html.gz`, `assets/app.js` + `assets/app.js.gz`, `i18n/ru.json` + `i18n/ru.json.gz`, `fonts/flags.woff2`; проверить, что в собранном `.ipk`/`.apk`/`.tar.gz` присутствуют `index.html`, `index.html.gz`, `assets/app.js.gz`, `i18n/ru.json.gz`, `fonts/flags.woff2`, и **ОТСУТСТВУЮТ** сырые дубли `assets/app.js` и `i18n/ru.json`.

- [ ] **Step 2: Запустить тесты и убедиться, что они падают**

Run: `cargo test --locked ui_static::tests; python tools/test_openwrt_pkg.py; python tools/test_entware_pkg.py`
Expected: FAIL на новых тестах.

- [ ] **Step 3: Реализовать `needs_decompress` в `src/ui_static.rs` + `src/api/mod.rs` и фильтрацию дублей в `tools/build_{openwrt,entware}_pkg.py`**

- В `stat_asset_in_root`: при `!accept_gzip`, если сырого файла нет, проверять `<target>.gz` и возвращать `needs_decompress: true`.
- В `src/api/mod.rs`: обрабатывать `needs_decompress` (stream stdout `gzip -dc` или 406).
- В `build_openwrt_pkg.py` и `build_entware_pkg.py`: в `_collect_view_assets` пропускать сырые `.js`/`.mjs`/`.css`/`.json`/`.svg` (кроме `index.html`), если рядом есть `.gz`.

- [ ] **Step 4: Прогнать Rust и Python тесты упаковки**

Run: `cargo test --locked ui_static::tests; python tools/test_openwrt_pkg.py; python tools/test_entware_pkg.py`
Expected: все тесты PASS.

- [ ] **Step 5: Коммит**

```bash
git add src/ui_static.rs src/api/mod.rs tools/build_openwrt_pkg.py tools/build_entware_pkg.py tools/test_openwrt_pkg.py tools/test_entware_pkg.py
git commit -m "perf(pkg): хранить и отдавать UI-ассеты в .gz-only формате без сырых дублей"
```

---

### Task 3: Каркас Preact UI — API-клиент, WebSocket, реактивный стор, черновик, i18n и 18 тем

**Files:**
- Modify: `ui/package.json` (добавить `preact` в `dependencies`, `jsxImportSource: "preact"` в `tsconfig.json`)
- Modify: `ui/tsconfig.json`, `ui/vite.config.ts` (поддержка переключения сборки на `src/native/main.tsx` через env `TACHYON_NATIVE_UI=1` на время параллельной миграции + `include: ['src/native/**/*.test.ts(x)', 'src/runtime/**/*.test.ts']`)
- Create: `ui/src/native/api/{types.ts,client.ts,ws.ts,endpoints.ts}`
- Create: `ui/src/native/store/{appStore.ts,draftStore.ts,modalStore.ts,toastStore.ts}`
- Create: `ui/src/native/i18n/index.ts`
- Create: `ui/src/native/theme/{catalog.ts,engine.ts}`
- Test: `ui/src/native/store/foundation.test.ts`

**Interfaces:**
- Produces:
  - `apiClient.get<T>(path, opts?)`, `apiClient.post<T>(path, body?, opts?)`, `apiClient.put<T>(path, body?)`, `apiClient.onUnauthorized(cb)` — 401 мгновенно переключает `authRequired = true` и останавливает поллинг/WS.
  - `createWsStream<T>(path, { onMessage, onFallbackPoll, pollIntervalMs })` — WebSocket для `/api/core/ws/{traffic,connections,logs}` с exponential backoff и REST fallback.
  - `endpoints` — типизированная обёртка всех `/api/*` групп (bootstrap, store, core, sections, sources, conditions, balancers, servers, clients, parental, dns, diagnostics, monitoring, updates, telegram, stream, tvSkip, wizard, history, snapshots, prefs, secrets, applyBatch).
  - `appStore` (`useAppState(selector)`): `meta`, `bootstrap`, `store`, `status`, `edition`, `authRequired`, `activeNav`, `uiPrefs`.
  - `draftStore` (`useDraft()`): `initBaseline(store)`, `setField(scope, key, val)`, `getField(scope, key)`, `resetDraft()`, `getDiffItems(): DraftDiffItem[]`, `dirtyCount`, `applyAll(): Promise<void>` — **0 ложных правок при старте**, нормализация `boolean`/`"0"`/`"1"`/массивов, маскировка чувствительных ключей `***`.
  - `modalStore` (`openModal(spec)`, `closeTopModal()`, `closeAllModals()`), `toastStore` (`showToast(msg, kind?)`).
  - `i18n`: `initI18n(lang)`, `setLang(lang)`, `t(key, ...args)`, `tr(ru, en)`, `getLang()`.
  - `theme`: `THEMES` (все 18 тем 1-в-1 из `themeCatalog.ts`), `FONT_FAMILIES` (5), `MONO_FONTS` (4), `DENSITY_PRESETS` (3), `applyThemeConfig(cfg)`.

- [ ] **Step 1: Установить `preact` и настроить `ui/tsconfig.json` + `ui/vite.config.ts`**

Run: `cd ui && npm install preact` (только `preact`, никаких тяжёлых UI-фреймворков!). Настроить JSX `react-jsx` + `jsxImportSource: "preact"` и `TACHYON_NATIVE_UI=1` entry в `vite.config.ts`.

- [ ] **Step 2: Написать падающие тесты `ui/src/native/store/foundation.test.ts`**

Тесты:
- `draftStore`: после `initBaseline(mockStore)` `dirtyCount === 0` и `getDiffItems() === []`; изменение поля даёт `dirtyCount === 1`, возврат к исходному (включая `true` ↔ `'1'` и `[]` ↔ `[]`) снова даёт `dirtyCount === 0`; чувствительные поля (`agent_api_token`, `yacd_secret_key`, `ai_doctor_api_key`) маскируются как `***` и не создают diff при `"[REDACTED]"`.
- `apiClient`: HTTP 401 вызывает `onUnauthorized` ровно 1 раз и отклоняет запрос с `AuthRequiredError`.
- `theme`: `THEMES.length === 18`, `applyThemeConfig('apple-light')` выставляет `--color-scheme: light` и точные CSS-токены; `applyThemeConfig('default-dark')` выставляет `--bg: #0b0b0c`.
- `i18n`: `t('Successful queries: %s / %s', 12, 12)` подставляет `%s`, `tr('Дашборд', 'Dashboard')` реагирует на смену языка.

- [ ] **Step 3: Запустить тесты и убедиться, что они падают**

Run: `cd ui && npx vitest run src/native/store/foundation.test.ts`
Expected: FAIL (модули ещё не созданы).

- [ ] **Step 4: Реализовать `api/*`, `store/*`, `i18n/*`, `theme/*`**

Перенести точные 18 палитр, шрифты и плотности 1-в-1 из `ui/src/v2/tachyon/themes/themeCatalog.ts`.

- [ ] **Step 5: Прогнать тесты, `tsc --noEmit` и `eslint`**

Run: `cd ui && npx vitest run src/native/store/foundation.test.ts && npx tsc --noEmit && npm run lint`
Expected: все тесты PASS, 0 ошибок TS и lint.

- [ ] **Step 6: Коммит**

```bash
git add ui/package.json ui/package-lock.json ui/tsconfig.json ui/vite.config.ts ui/src/native/
git commit -m "feat(ui): добавить базовый Preact-слой (API, WS, draftStore, i18n, 18 тем)"
```

---

### Task 4: Дизайн-система CSS 1-в-1 (без `#cbi-*`) и базовые UI-примитивы

**Files:**
- Create: `ui/src/native/styles/{tokens.css,shell.css,components.css,dashboard.css,routes.css,clients.css,analytics.css,settings.css}`
- Create: `ui/src/native/components/{Icons.tsx,Modal.tsx,ToastHost.tsx,Switch.tsx,Select.tsx,DynamicList.tsx,SearchableMultiSelect.tsx,CommunityListPicker.tsx,SchemaForm.tsx,ConfirmDialog.tsx}`
- Test: `ui/src/native/components/primitives.test.tsx`

**Interfaces:**
- Consumes: `ui/src/native/store/*`, `ui/src/native/i18n/index.ts`, `ui/src/native/api/endpoints.ts`.
- Produces:
  - `<Switch checked onChange disabled />` — зелёный iOS-тумблер 1-в-1.
  - `<DynamicList values onChange choices? placeholder? validate? renderItemRight?(val) renderItemLeft?(val) addButtonLabel? onAddButtonClick? />` — точные карточки с правым `×`, слотом справа (для пингов DNS / шестерёнки настроек) без удаления элемента при клике по слоту.
  - `<SearchableMultiSelect values onChange choices allowCustom? showChips? placeholder? validateItem? />` — точный `.tachyon-ms` (счётчик, поиск, чекбоксы, добавление своих значений).
  - `<CommunityListPicker values onChange onPreview? />` — выбор встроенных `.trs` списков по категориям.
  - `<SchemaForm fields values onChange errors? renderCustomWidget? />` — рендер декларативных полей (`text`, `number`, `password`, `textarea`, `select`, `switch`, `dynlist`, `multiselect`, `custom`), вычисление `depends(values)`, встроенная валидация, HTML-ссылки в описаниях (без XSS, только безопасные `<a>`/`<code>`/`<strong>`), стабильные отступы и разделители 1-в-1 с `beta.8`.
  - `<ModalHost />` — стек модалок (`compact` 600px / `default` 680px / `wide` 900px, Esc закрывает верхнюю, клик по фону настраиваемый, блокировка скролла `body`).

- [ ] **Step 1: Написать падающие тесты `ui/src/native/components/primitives.test.tsx`**

Тесты:
- `SchemaForm`: скрывает поле с `depends: (v) => v.proxy_mode === 'tun'`, показывает его мгновенно при смене `proxy_mode` на `'tun'`; рендерит `<a href>` в описании YACD; отображает ошибку валидации.
- `DynamicList`: клик по слоту `renderItemRight` (например кнопка пинга `1.94 мс`) **НЕ удаляет** элемент и вызывает `onClick` пинга; клик по `×` удаляет элемент и вызывает `onChange`.
- `SearchableMultiSelect`: фильтрация по поиску, добавление кастомного значения, отображение сводки `Выбрано: N (...)`.
- `ModalHost`: открывает модалку поверх, нажатие `Escape` закрывает верхнюю модалку.

- [ ] **Step 2: Запустить тесты и убедиться, что они падают**

Run: `cd ui && npx vitest run src/native/components/primitives.test.tsx`
Expected: FAIL.

- [ ] **Step 3: Извлечь CSS 1-в-1 из `ui/src/v2/styles.ts` (очистив `#cbi-*` и дубли) и реализовать примитивы**

Перенести точные переменные, отступы, радиусы, тени, анимации, цвета бейджей и стили всех блоков из `ui/src/v2/styles.ts` в модульные файлы `ui/src/native/styles/*.css` (минифицируются Vite автоматически). Реализовать все 10 компонентов.

- [ ] **Step 4: Прогнать тесты, `tsc` и `eslint`**

Run: `cd ui && npx vitest run src/native/components/primitives.test.tsx && npx tsc --noEmit && npm run lint`
Expected: PASS, 0 warnings.

- [ ] **Step 5: Коммит**

```bash
git add ui/src/native/styles/ ui/src/native/components/
git commit -m "feat(ui): добавить дизайн-систему CSS 1-в-1 и базовые Preact-компоненты"
```

---

### Task 5: Оболочка `AppShell`, Topbar/Sidebar, Авторизация, `Ctrl+K`, Темы и История изменений

**Files:**
- Create: `ui/src/native/shell/{navConfig.ts,AppShell.tsx}`
- Create: `ui/src/native/components/{LoginScreen.tsx,CommandPalette.tsx,ThemeModal.tsx,ConfigHistoryModal.tsx}`
- Create: `ui/src/native/main.tsx`
- Test: `ui/src/native/shell/shell.test.tsx`

**Interfaces:**
- Consumes: Task 3 (`appStore`, `draftStore`, `modalStore`, `i18n`, `theme`, `endpoints`), Task 4 (`Icons`, `ModalHost`, `ToastHost`).
- Produces:
  - `NAV_GROUPS` — точная иерархия 5 групп / 20 экранов с фильтрацией по `simpleVisible`, `edition` (`full` vs `light`) и пользовательскому порядку вкладок.
  - `<AppShell renderScreen={(navKey) => VNode} />` — точный Topbar (`Tachyon` + статус, Start/Stop/Restart, `Поиск Ctrl+K`, кнопка `История изменений` с динамической шириной под бейдж без наложения, `+ Подключение`, переключатель `Обычный / Расширенный`, смена позиции сайдбара `top`/`left`, сворачивание, выбор темы, `RU/EN`, выход) + Sidebar (в режиме `left`) + Subnav + баннер обновлений + глобальная кнопка `Сохранить и применить` + `Изменения`.
  - `<CommandPalette />` (`Ctrl+K` / `Cmd+K`), `<ThemeModal />` (18 тем + шрифты + плотность), `<ConfigHistoryModal />` (текущий diff черновика, список ревизий `/api/config/history`, LKG-таймер, подтверждение и откат `/api/config/history/rollback`).

- [ ] **Step 1: Написать падающие тесты `ui/src/native/shell/shell.test.tsx`**

Тесты:
- Рендер `AppShell` при `dirtyCount === 0`: бейдж истории скрыт; при `dirtyCount === 1`: бейдж показывает `1` и кнопка имеет класс с автошириной.
- Переключение `Обычный ↔ Расширенный`, `top ↔ left` сайдбар, `RU ↔ EN`, открытие `Ctrl+K` и `ThemeModal`.
- `LoginScreen` отображается при `authRequired === true`, отправка формы вызывает `POST /api/login`.
- `light` edition скрывает full-only пункты (`profile`, `schedule`, `guest_mode`, `server`, `telegram`).

- [ ] **Step 2: Запустить тесты и убедиться, что они падают**

Run: `cd ui && npx vitest run src/native/shell/shell.test.tsx`
Expected: FAIL.

- [ ] **Step 3: Реализовать `navConfig.ts`, `AppShell.tsx`, `LoginScreen.tsx`, `CommandPalette.tsx`, `ThemeModal.tsx`, `ConfigHistoryModal.tsx`, `main.tsx`**

- [ ] **Step 4: Прогнать тесты, `tsc`, `eslint` и пробную сборку `TACHYON_NATIVE_UI=1 vite build`**

Run: `cd ui && npx vitest run src/native/shell/shell.test.tsx && npx tsc --noEmit && npm run lint`
Expected: PASS, 0 warnings.

- [ ] **Step 5: Коммит**

```bash
git add ui/src/native/shell/ ui/src/native/components/LoginScreen.tsx ui/src/native/components/CommandPalette.tsx ui/src/native/components/ThemeModal.tsx ui/src/native/components/ConfigHistoryModal.tsx ui/src/native/main.tsx
git commit -m "feat(ui): реализовать AppShell, топбар/сайдбар, Login, Ctrl+K, темы и историю"
```

---

### Task 6: Экран «Дашборд» (1-в-1 с beta.8)

**Files:**
- Create: `ui/src/native/features/dashboard/{DashboardView.tsx,KpiStrip.tsx,TrafficChart.tsx,RoutingSummaryCard.tsx,ServicesBar.tsx,InboundServersStrip.tsx,ActiveClientsDrawer.tsx,RoutingSectionsCard.tsx,AdguardCard.tsx,DashboardModals.tsx}`
- Test: `ui/src/native/features/dashboard/dashboard.test.tsx`

**Interfaces:**
- Consumes: `endpoints` (`/api/status`, `/api/exit-country`, `/api/core/mode`, `/api/core/connections`, `/api/sections/select-node`, `/api/dns/block-stats`, `/api/servers/share`), `createWsStream('/api/core/ws/traffic')`, `appStore`, `modalStore`.
- Produces: lazy-модуль `DashboardView` + модалки (`SectionTypesModal`, `UrlTestDetailsModal`, `PriorityDetailsModal`, `AdguardJournalModal`, `ServerShareQrModal`).

- [ ] **Step 1: Написать падающие тесты `ui/src/native/features/dashboard/dashboard.test.tsx`**

Тесты:
- Рендер всех 7 блоков дашборда (4 KPI со спарклайнами, график трафика, «Маршрутизация и правила» со страной выхода и селектором режима ядра, «Службы роутера», «Входящие серверы», «Активные клиенты», «Секции маршрутизации», «Блокировка рекламы» `1ч/24ч/7д`).
- Переключение периода AdGuard `1ч / 24ч / 7д` вызывает `/api/dns/block-stats`.
- В `light` edition блок «Входящие серверы» скрыт, остальной дашборд рендерится без ошибок.

- [ ] **Step 2: Запустить тесты (ожидаем FAIL)**

Run: `cd ui && npx vitest run src/native/features/dashboard/dashboard.test.tsx`

- [ ] **Step 3: Реализовать все компоненты `ui/src/native/features/dashboard/`**

Строго сверить порядок строк, цвета бейджей (`eBPF TC + Fake-IP`, `Включён (MIPS Eco)`, `IPv4 + IPv6 ... Leak Guard`), формат чисел (`tabular-nums`) и тексты с эталоном `beta.8`.

- [ ] **Step 4: Прогнать тесты, `tsc`, `eslint`**

Run: `cd ui && npx vitest run src/native/features/dashboard/dashboard.test.tsx && npx tsc --noEmit && npm run lint`
Expected: PASS.

- [ ] **Step 5: Коммит**

```bash
git add ui/src/native/features/dashboard/
git commit -m "feat(ui): реализовать Дашборд 1-в-1 с beta.8 на прямых API и WebSocket"
```

---

### Task 7: Раздел «Маршруты» (Секции, Узлы и подписки, Условия + Rule Tracer, Балансировщики)

**Files:**
- Create: `ui/src/native/features/routes/{StudioDeckHeader.tsx,SectionsView.tsx,SectionModal.tsx,ClientHelloPreview.tsx,OutboundsView.tsx,OutboundModal.tsx,AmneziaPremiumPanel.tsx,ConditionsView.tsx,ConditionModal.tsx,RuleTracerCard.tsx,BalancersView.tsx,BalancerModal.tsx,SwitchHistoryModal.tsx}`
- Test: `ui/src/native/features/routes/routes.test.tsx`

**Interfaces:**
- Consumes: `endpoints` (`/api/sections/*`, `/api/sources/*`, `/api/outbounds/amnezia-premium/{inspect,sync}`, `/api/outbounds/{probe-url,fptn-decode}`, `/api/groups/*`, `/api/conditions/{save,delete,trace}`, `/api/rulesets/preview`, `/api/balancers/*`, `/api/runtime/section-state`, `/api/diagnostics/desync/*`), `SchemaForm`, `DynamicList`, `SearchableMultiSelect`, `CommunityListPicker`.
- Produces: 4 lazy-модуля (`SectionsView`, `OutboundsView`, `ConditionsView`, `BalancersView`).

- [ ] **Step 1: Написать падающие тесты `ui/src/native/features/routes/routes.test.tsx`**

Тесты:
- `SectionsView` + `SectionModal`: переключение вида `Карточки / Конвейер`, открытие 4 вкладок секции (`Настройки`, `Условия`, `Серверы`, `Ручная настройка`), живое обновление `ClientHelloPreview` при изменении `split_pos`, сохранение через `POST /api/sections/save`.
- `OutboundsView` + `AmneziaPremiumPanel`: инспект ключа, выбор **1–3 стран** (нельзя массово запросить все страны — сохранение антифрод-инварианта!), синхронизация через `/api/outbounds/amnezia-premium/sync`.
- `ConditionsView` + `RuleTracerCard`: трассировка чернового условия через `POST /api/conditions/trace` с `draft_condition`, выбор встроенных `.trs` списков.
- `BalancersView` + `SwitchHistoryModal`: рендер URLTest/Priority карточек и открытие модалки истории переключений.

- [ ] **Step 2: Запустить тесты (ожидаем FAIL)**

Run: `cd ui && npx vitest run src/native/features/routes/routes.test.tsx`

- [ ] **Step 3: Реализовать все 4 подвкладки и модалки раздела «Маршруты»**

Убедиться, что все типы источников из `outbounds.ts`, все уровни Priority из `balancers.ts`, все режимы `RuleTracerCard` (поиск вхождений + трассировка маршрута) и drag-reorder секций работают 1-в-1.

- [ ] **Step 4: Прогнать тесты, `tsc`, `eslint`**

Run: `cd ui && npx vitest run src/native/features/routes/routes.test.tsx && npx tsc --noEmit && npm run lint`
Expected: PASS.

- [ ] **Step 5: Коммит**

```bash
git add ui/src/native/features/routes/
git commit -m "feat(ui): реализовать Маршруты, StudioDeck, Amnezia Premium и Rule Tracer"
```

---

### Task 8: Раздел «Клиенты и сеть» (Устройства, Семейные профили, Родительский контроль, Гостевой режим, Входящие серверы)

**Files:**
- Create: `ui/src/native/features/clients/{LocalDevicesView.tsx,DeviceEnrollModal.tsx,ProfilesView.tsx,ProfileModal.tsx,SchedulesView.tsx,ScheduleModal.tsx,GuestModeView.tsx,ServersView.tsx,ServerModal.tsx,ServerClientsModal.tsx,ServerShareModal.tsx}`
- Test: `ui/src/native/features/clients/clients.test.tsx`

**Interfaces:**
- Consumes: `endpoints` (`/api/network/interfaces`, `/api/devices/*`, `/api/device-enroll/*`, `/api/profiles/*`, `/api/schedules/*`, `/api/guest-mode/save`, `/api/servers/*`, `/api/config/apply-batch`), `draftStore`.
- Produces: lazy-модули `LocalDevicesView`, `ProfilesView`, `SchedulesView`, `GuestModeView`, `ServersView` (обёрнуты в `@tachyon-full-only` маркеры для `light` tree-shaking там, где функции относятся к full edition).

- [ ] **Step 1: Написать падающие тесты `ui/src/native/features/clients/clients.test.tsx`**

Тесты:
- Назначение секции и QoS-лимита устройству (`POST /api/devices/assign`, `POST /api/devices/limit`).
- CRUD семейного профиля (`/api/profiles/save`) и расписания (`/api/schedules/save`).
- `GuestModeView`: редактирование опций гостевого режима обновляет `draftStore` (отражается в бейдже истории).
- `ServersView`: открытие `ServerShareModal` (URL + QR) и `ServerClientsModal` (список пиров, добавление/переключение/сброс трафика).

- [ ] **Step 2: Запустить тесты (ожидаем FAIL)**

Run: `cd ui && npx vitest run src/native/features/clients/clients.test.tsx`

- [ ] **Step 3: Реализовать все экраны и модалки «Клиенты и сеть»**

- [ ] **Step 4: Прогнать тесты, `tsc`, `eslint`**

Run: `cd ui && npx vitest run src/native/features/clients/clients.test.tsx && npx tsc --noEmit && npm run lint`
Expected: PASS.

- [ ] **Step 5: Коммит**

```bash
git add ui/src/native/features/clients/
git commit -m "feat(ui): реализовать Клиенты, Профили, Родительский контроль, Гостевой режим и Серверы"
```

---

### Task 9: Раздел «Аналитика» (Диагностика + все 10 модалок + Живой мониторинг)

**Files:**
- Create: `ui/src/native/features/analytics/diagnostic/{DiagnosticView.tsx,CoreTelemetryWorkbench.tsx,HealthChecksPanel.tsx,OperationsDock.tsx,AiDoctorModal.tsx,DnsBenchmarkModal.tsx,LeakCheckModal.tsx,MtuScanModal.tsx,RouteExplainModal.tsx,ServiceCheckModal.tsx,SpeedtestModal.tsx,StabilityModal.tsx,StrategyFuzzerModal.tsx,SupportModal.tsx}`
- Create: `ui/src/native/features/analytics/monitoring/{MonitoringView.tsx,ConnectionsTable.tsx,DomainsTable.tsx,DnsJournalTable.tsx}`
- Test: `ui/src/native/features/analytics/analytics.test.tsx`

**Interfaces:**
- Consumes: `endpoints` (`/api/diagnostics/*`, `/api/dns/benchmark`, `/api/core/{connections,memory,metrics,stats}`, `/api/conntrack`, `/api/dns/block-stats`), `createWsStream('/api/core/ws/{connections,logs}')`, `modalStore`.
- Produces: lazy-модули `DiagnosticView`, `MonitoringView`.

- [ ] **Step 1: Написать падающие тесты `ui/src/native/features/analytics/analytics.test.tsx`**

Тесты:
- `DiagnosticView`: системная полоса, 3-pane телеметрия, запуск проверки подсистем, открытие модалок DNS Benchmark / Leak Check / MTU Scan / AI Doctor, скачивание YAML баг-репорта (`/api/diagnostics/bugreport`).
- `MonitoringView`: переключение вкладок (`Соединения`, `Домены`, `Журнал DNS`), фильтрация по строке поиска, закрытие соединения (`POST /api/core/connections/close`), переключение WS → polling fallback при разрыве.

- [ ] **Step 2: Запустить тесты (ожидаем FAIL)**

Run: `cd ui && npx vitest run src/native/features/analytics/analytics.test.tsx`

- [ ] **Step 3: Реализовать `DiagnosticView` (+ все 10 модалок) и `MonitoringView`**

- [ ] **Step 4: Прогнать тесты, `tsc`, `eslint`**

Run: `cd ui && npx vitest run src/native/features/analytics/analytics.test.tsx && npx tsc --noEmit && npm run lint`
Expected: PASS.

- [ ] **Step 5: Коммит**

```bash
git add ui/src/native/features/analytics/
git commit -m "feat(ui): реализовать Диагностику со всеми модалками и Живой мониторинг"
```

---

### Task 10: Раздел «Настройки» — все 9 вкладок (100% покрытие всех 203 опций + спецвиджеты + Updates + Telegram)

**Files:**
- Create: `ui/src/native/features/settings/schemas/{navigation.ts,dns.ts,network.ts,services.ts,updates.ts,ai.ts,advanced.ts,index.ts}`
- Create: `ui/src/native/features/settings/widgets/{DnsSpeedTestWidget.tsx,DashboardLayoutWidget.tsx,TabsOrderWidget.tsx,ComponentsVisibilityWidget.tsx,PanelAuthWidget.tsx,Ipv6SummaryWidget.tsx,RoutingProfilesWidget.tsx,StreamPanelWidget.tsx,TvSkipPanelWidget.tsx,SmartDetectWidgets.tsx,WatchdogWidget.tsx,SnapshotsWidget.tsx,RecoveryBundleWidget.tsx,AdaptiveCheckpointWidget.tsx,WebRtcStunWidget.tsx}`
- Create: `ui/src/native/features/settings/{SettingsTabView.tsx,UpdatesView.tsx,UpdateProgressModal.tsx,TelegramView.tsx}`
- Test: `ui/src/native/features/settings/settingsParity.test.tsx`

**Interfaces:**
- Consumes: `SchemaForm`, `DynamicList`, `SearchableMultiSelect`, `draftStore`, `endpoints` (`/api/config/apply-batch`, `/api/settings/secrets`, `/api/settings/reset`, `/api/dns/speed-test/{start,status}`, `/api/dns/benchmark`, `/api/updates/*`, `/api/components/*`, `/api/telegram/*`, `/api/stream/*`, `/api/tv-skip/*`, `/api/smart-detect/*`, `/api/watchdog/action`, `/api/snapshots/*`, `/api/recovery/*`, `/api/routing-profiles/*`, `/api/webrtc/*`, `/api/desync/checkpoint/*`, `/api/auth/credentials`).
- Produces: lazy-модули `SettingsTabView`, `UpdatesView`, `TelegramView`, `ALL_SETTINGS_SCHEMAS`.

- [ ] **Step 1: Написать падающий автотест 100% паритета опций `ui/src/native/features/settings/settingsParity.test.tsx`**

Тесты:
- **Ключевой инвариант (пока `ui/src/v2/views/settings.ts` ещё в репо):** программно извлечь все 203 ключа из `section.taboption(...)` в `ui/src/v2/views/settings.ts` по каждой из 7 вкладок (`navigation`, `dns`, `network`, `services`, `updates`, `ai`, `advanced`) и проверить, что **КАЖДЫЙ из 203 ключей** присутствует в соответствующей схеме `ALL_SETTINGS_SCHEMAS[tab]` (0 пропусков!). *(После удаления `v2` в Task 12 тест фиксирует этот полный канонический список 203 ключей как снапшот-инвариант.)*
- `DnsSpeedTestWidget`: рендерит кнопку «Протестировать скорость DNS», кнопку шестерёнки (модалка «Домены для проверки») и кнопки пинга `.tachyon-dns-speed-value` справа от каждого DNS-сервера (включая только что добавленный черновой сервер!), по клику вызывает `POST /api/dns/speed-test/start` → опрашивает `GET /api/dns/speed-test/status` → обновляет пинги → по клику на пинг открывает 12-доменную модалку «Результаты проверки DNS».
- `SettingsTabView`: изменение опции на `Сеть и TUN` (например `proxy_mode = 'tun'`) раскрывает TUN-поля (`depends`), увеличивает `draftStore.dirtyCount`, клик «Сохранить и применить» шлёт `POST /api/config/apply-batch`; изменение `agent_api_token` шлёт `POST /api/settings/secrets` и НЕ отправляет `"[REDACTED]"`.
- `UpdatesView` & `TelegramView`: переключение канала обновлений (`auto/stable/beta`), запуск обновления с прогресс-модалкой, `TelegramView` start/stop/test/diagnose.

- [ ] **Step 2: Запустить тест и убедиться, что он падает**

Run: `cd ui && npx vitest run src/native/features/settings/settingsParity.test.tsx`
Expected: FAIL.

- [ ] **Step 3: Реализовать все 7 схем (203 опции), все 15 спецвиджетов, `SettingsTabView`, `UpdatesView` и `TelegramView`**

Все заголовки, описания, значения `<select>`, правила `depends` и валидации сверить 1-в-1 с `ui/src/v2/views/settings.ts`, `updates/` и `telegram`.

- [ ] **Step 4: Прогнать тесты, `tsc`, `eslint`**

Run: `cd ui && npx vitest run src/native/features/settings/settingsParity.test.tsx && npx tsc --noEmit && npm run lint`
Expected: PASS (203/203 опции покрыты, 0 пропусков, 0 warnings).

- [ ] **Step 5: Коммит**

```bash
git add ui/src/native/features/settings/
git commit -m "feat(ui): реализовать все 9 вкладок Настроек (203 опции), Updates и Telegram"
```

---

### Task 11: 4-шаговый Мастер подключения (`ConnectionWizard`)

**Files:**
- Create: `ui/src/native/features/wizard/{ConnectionWizardModal.tsx,wizardSteps.ts}`
- Test: `ui/src/native/features/wizard/wizard.test.tsx`

**Interfaces:**
- Consumes: `endpoints` (`/api/wizard/preview`, `/api/wizard/apply`, `/api/sources/warp-register`, `/api/outbounds/amnezia-premium/inspect`), `ModalHost`, `StrategyFuzzerModal`.
- Produces: lazy-модуль `ConnectionWizardModal` (открывается по кнопке `+ Подключение` в топбаре).

- [ ] **Step 1: Написать падающие тесты `ui/src/native/features/wizard/wizard.test.tsx`**

Тесты: проход по всем 4 шагам мастера, 1-клик генерация WARP (`/api/sources/warp-register`), предпросмотр (`/api/wizard/preview`) и применение (`/api/wizard/apply`).

- [ ] **Step 2: Запустить тесты (ожидаем FAIL)**

Run: `cd ui && npx vitest run src/native/features/wizard/wizard.test.tsx`

- [ ] **Step 3: Реализовать `ConnectionWizardModal.tsx` и `wizardSteps.ts` 1-в-1 с `beta.8`**

- [ ] **Step 4: Прогнать тесты, `tsc`, `eslint`**

Run: `cd ui && npx vitest run src/native/features/wizard/wizard.test.tsx && npx tsc --noEmit && npm run lint`
Expected: PASS.

- [ ] **Step 5: Коммит**

```bash
git add ui/src/native/features/wizard/
git commit -m "feat(ui): реализовать 4-шаговый мастер подключения на прямых API"
```

---

### Task 12: Поэкранная E2E-приёмка 1-в-1, удаление легаси (`v2`, `runtime`, `ui_bridge.rs`), прунинг i18n и локальная сборка пакетов

**Files:**
- Delete: `ui/src/v2/` (весь каталог), `ui/src/runtime/` (весь каталог), `src/api/ui_bridge.rs`
- Move: `ui/src/native/*` → `ui/src/*`
- Modify: `src/api/mod.rs`, `src/api/dispatch.rs` (убрать `mod ui_bridge` и маршруты `/api/ui/{sections,sections/apply,exec,fs}`)
- Modify: `ui/vite.config.ts`, `ui/scripts/compile-i18n.mjs` (прунинг неиспользуемых ключей RU + отсечение full-only ключей в `light`), `ui/scripts/gzip-dist.mjs` (жёсткие бюджеты `dist ≤ 280 KB gz`, `dist-light ≤ 200 KB gz`, проверка флэш-итога `≤ 480 KB` / `≤ 360 KB`)
- Modify: `ui/src/features/settings/settingsParity.test.tsx` (зафиксировать канонический список 203 ключей вместо чтения удалённого `v2`)

- [ ] **Step 1: Собрать новый UI (`TACHYON_NATIVE_UI=1 npm run build`) и провести полную визуальную и E2E-приёмку в браузере на `127.0.0.1:18680`**

Проверить с помощью browser-субагента и личного осмотра каждого скриншота (`1440×900` + `390×844` mobile):
- Дашборд, все 4 вкладки Маршрутов (вкл. SectionModal, Amnezia Premium, Rule Tracer, Switch History), все вкладки Клиентов/Серверов (QR + клиенты), Диагностика (+ 4+ модалки), Мониторинг, все 9 вкладок Настроек (вкл. живой DNS Speed Test с пингами и 12-доменной модалкой), Мастер 4 шага, `Ctrl+K`, 18 тем (тёмная `default-dark` + светлая `apple-light`), `RU ↔ EN`, History diff/badge.
- Обязательные критерии приёмки: **0 `console.error`**, **0 `pageerror`**, **0 запросов к `/api/ui/{sections,sections/apply,exec,fs}`**, 100% визуальное соответствие `beta.8`. Все найденные расхождения исправить ДО удаления `v2`!

- [ ] **Step 2: Удалить легаси (`ui/src/v2/`, `ui/src/runtime/`, `src/api/ui_bridge.rs`) и перенести `ui/src/native/` в `ui/src/`**

Убрать `mod ui_bridge` и 4 маршрута `/api/ui/{sections,sections/apply,exec,fs}` из `src/api/mod.rs` и `src/api/dispatch.rs`. Обновить пути импортов и `ui/vite.config.ts`.

- [ ] **Step 3: Включить прунинг словаря в `ui/scripts/compile-i18n.mjs` и зажать бюджеты в `ui/scripts/gzip-dist.mjs`**

- `compile-i18n.mjs`: сканирует `ui/src/**/*.{ts,tsx}` на вызовы `t(...)` / `_(...)` и компилирует только реально используемые RU-ключи (в `--mode light` исключает `@tachyon-full-only` файлы).
- `gzip-dist.mjs`: `appBudgetBytes = (isLight ? 200 : 280) * 1024`, проверка итогового флэш-бюджета (`appGzip + staticGzip <= (isLight ? 360 : 480) * 1024`).

- [ ] **Step 4: Прогнать полный UI CI, полный Rust CI и тесты упаковки**

Run:
- `cd ui && npm run ci` (0 ошибок, бюджеты пройдены, 0 утечек в `dist-light`)
- `cargo fmt --check`
- `cargo clippy --all-targets -- -D warnings`
- `cargo clippy --no-default-features --features light --all-targets -- -D warnings`
- `cargo clippy -p tachyon-stream --all-targets -- -D warnings`
- `cargo test --locked`
- `cargo test --locked --no-default-features --features light`
- `cargo test --locked -p tachyon-stream`
- `python tools/test_openwrt_pkg.py`
- `python tools/test_entware_pkg.py`
- Проверка отсутствия запрещённых терминов `AGENTS.md` и 64-bit атомиков для MIPS32.

- [ ] **Step 5: Собрать локальные пакеты `aarch64` (`full` и `light`) без пуша на GitHub и без установки на `192.168.1.1`**

Замерить и зафиксировать точные финальные размеры `.apk`/`.ipk` и `/usr/share/tachyon/ui` в сравнении с `beta.8` и прежним `beta.9`. Сделать финальный локальный коммит (без `git push`).

```bash
git add -A ui/ src/ tools/
git commit -m "feat(ui): перейти на собственный Preact UI 1-в-1 и удалить LuCI-легаси"
```
