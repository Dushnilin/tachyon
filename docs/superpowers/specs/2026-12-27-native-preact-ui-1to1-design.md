# Tachyon Native Preact UI (1-в-1 с v2.0.5-beta.8, Zero Legacy) — Дизайн-документ

**Дата:** 2026-12-27
**Статус:** На согласовании
**Целевой релиз:** `v2.0.5-beta.9` (локальная сборка и полная верификация до публикации на GitHub и установки на `192.168.1.1`)

---

## 1. Цель и мотивация

Полностью избавиться от остаточного LuCI-наследия во фронтенде и бэкенде (`ui/src/v2/` — 252 файла / 6.94 MB TS, `ui/src/runtime/` — эмулятор LuCI `form.Map`/`uci`/`fs.exec`/`rpc`, `src/api/ui_bridge.rs`), заменив их **собственным лёгким, быстрым Preact + TypeScript интерфейсом**, который работает напрямую поверх существующих нативных Rust REST/WebSocket API (`/api/*`, `/api/core/ws/*`).

При этом обеспечивается **строгий 100% 1-в-1 паритет с `v2.0.5-beta.8`** по внешнему виду, расположению элементов, анимациям, 18 цветовым темам, RU/EN текстам и всему функционалу — без перепридумывания дизайна, без сокращения полей и без отсебятины.

### Целевые показатели
- **App-бандл UI (`JS + CSS + HTML`, gzip — метрика `gzip-dist.mjs`):**
  - `full`: **≤ 280 KB gz** (вместо `933.5 KB gz` — **в 3.3 раза меньше**), стартовый чанк дашборда **≤ 110 KB gz**;
  - `light`: **≤ 200 KB gz** (вместо `843.6 KB gz` — **в 4.2 раза меньше**).
- **Словарь RU (`i18n/ru.json.gz`):** компиляция только ключей, реально используемых новым UI (с отсечением full-only строк в `--mode light`) — снижение с `200 KB gz` до **~80–110 KB gz**.
- **Флэш роутера (`/usr/share/tachyon/ui`, всего: app `.gz` + `ru.json.gz` + `TwemojiCountryFlags.woff2` `76.5 KB` + `index.html` `0.4 KB`):**
  - `full`: **≤ 480 KB** на NAND (вместо **5.4 MiB** сейчас — **в ~11 раз меньше!**);
  - `light`: **≤ 360 KB** на NAND.
- **Пакет `.apk`/`.ipk` (`aarch64`):** `full` **≤ 5.3 MiB** (меньше `beta.8` `5.78 MiB` и `beta.9` `7.07 MiB`); `light` **≤ 3.6 MiB** (меньше `beta.8` `4.00 MiB`).
- **Легаси-код:** `0` файлов в `ui/src/v2/`, `0` в `ui/src/runtime/`, `0` эндпоинтов `/api/ui/{sections,sections/apply,exec,fs}` (`src/api/ui_bridge.rs` удаляется полностью).

---

## 2. Цели, не-цели и анти-цели

### Цели
1. **100% 1-в-1 дизайн и UX `beta.8`:** точный перенос дизайн-токенов, всех 18 тем (плюс пресеты шрифтов и плотности), SVG-иконок, анимаций, расположения кнопок, структуры топбара/сайдбара/субнавигации, StudioDeck-карточек, всех таблиц и модалок.
2. **100% 1-в-1 функционал `beta.8`:**
   - Все 5 верхних разделов (20 экранов), включая все 9 вкладок Настроек (`203` опции `settings.ts` + `updates` + `telegram`) и все ~25 модалок.
   - Сохранение режима `Обычный / Расширенный`, `full` vs `light` edition (compile-time tree-shaking в `--mode light` + runtime capability flags из `/api/panel/meta`), RU/EN переключение, `Ctrl+K` Command Palette, история изменений и быстрый откат, живой мониторинг по WebSocket, тест скорости DNS с пингами и 12-доменной модалкой, Amnezia Premium (1–3 страны, защита от антифрода), Dual-Mode Rule Tracer, 4-шаговый мастер подключения.
3. **Прямая работа с Rust `/api/*`:** отказ от UCI-секций, `fs.exec('/usr/bin/tachyon', ...)` и `rpc.declare` в пользу 250+ существующих нативных `/api/*` маршрутов (плюс точечный набор из 8 недостающих нативных REST-ручек в `src/api/dispatch.rs`, закрывающий 100% функционала без деградации).
4. **`.gz`-only доставка ассетов:** на флэше хранятся только `.gz`-версии JS/CSS/JSON (кроме 454-байтового `index.html`), без дублей.

### Не-цели
- Изменение или редизайн визуального стиля `beta.8`.
- Масштабный рефакторинг Rust-монолитов (`config_gen.rs`, `core_mgr.rs`, `diagnostics.rs` и др.) — это отдельный последующий план; в рамках данного проекта в Rust затрагиваются только недостающие REST-ручки из §5.1, `.gz`-only отдача в `src/ui_static.rs` и удаление `src/api/ui_bridge.rs`.
- Удаление `openwrt/launcher.js` (`3.2 KB` кнопка входа из LuCI в панель — сохраняется по ранее согласованному Варианту B).

### Анти-цели (критерии провала)
- Любой экран, вкладка настроек или модалка, выполненные «по мотивам» вместо точного соответствия `beta.8`.
- Пропуск хотя бы одной из 203 опций настроек, правил видимости (`depends`), валидации, кнопки или модального окна.
- Хранение несжатых дублей `.js`/`.json` рядом с `.gz` в пакете и на флэше роутера.
- Выкладка на GitHub или установка на боевой роутер `192.168.1.1` до полного визуального и E2E-подтверждения 1-в-1 паритета.

---

## 3. Рассмотренные подходы

| Подход | Суть | Плюсы | Минусы | Итог |
|---|---|---|---|---|
| **1. Preact (`4 KB gz`) + свой CSS 1-в-1 из `beta.8` + прямые `/api/*` + `.gz`-only** | Чистый модульный Preact UI с декларативной схемой форм и lazy-чанками по разделам | Компактный (~180–280 KB gz всего), чистая реактивность для 203 полей/зависимостей/модалок/живых таблиц, простая поддержка, 0 легаси | +1 минимальная runtime-зависимость (`preact` 4 KB gz, MIT) | **Выбран (рекомендован и одобрен пользователем)** |
| 2. Чистый TypeScript / Vanilla DOM | 0 runtime-зависимостей, ручное обновление DOM | −4 KB gz на стартовом чанке | Большой объём императивного DOM-кода, высокий риск рассинхрона состояния в формах и модалках | Отклонён |
| 3. Сохранить `ui/src/v2` + LuCI runtime-адаптер | Текущее состояние ветки | Уже даёт паритет | Остаётся 6.94 MB легаси TS, LuCI-эмулятор и `ui_bridge.rs`, пакет 7.07 MiB | Отклонён |

---

## 4. Ограничения и инварианты

- **Нейтральная терминология и Zero AI Slop (`AGENTS.md`):** в новом коде, стилях, комментариях, документации и коммитах не упоминаются сторонние проекты и запрещённые термины; пользовательские строки UI берутся 1-в-1 из словаря `beta.8`.
- **Чистый `.trs` по умолчанию** для всех встроенных пресетов и списков правил (`.srs` только как fallback для сторонних пользовательских ссылок).
- **Zero-trust к флэшу роутера:** все runtime-файлы и кеш остаются в tmpfs; UI-пакет кладёт в `/usr/share/tachyon/ui` только `.gz` + `index.html` + `TwemojiCountryFlags.woff2`.
- **Никаких пушей на GitHub** и **никакого деплоя на `192.168.1.1`**, пока все экраны и модалки не пройдут приёмку 1-в-1 на локальном стенде (`127.0.0.1:18680`).
- **Чистота границ `full` / `light`:** `vite build --mode light` вырезает модули full-only (`server`, `parental`, `telegram`, `ai-doctor`, `stream`, `tv-skip`, `fuzzer`, `warp-auto`) на этапе сборки.

---

## 5. Архитектура решения

### 5.1. Минимальные изменения в Rust-бэкенде

1. **Недостающие нативные REST-ручки в `src/api/dispatch.rs`** (закрывают 100% вызовов, ранее шедших через `/api/ui/exec`, `/api/ui/fs` и `/api/ui/sections/apply`, без потери функционала):
   - `POST /api/dns/speed-test/start` и `GET /api/dns/speed-test/status` — 12-доменный замер скорости выбранных DNS-серверов (переиспользует существующую логику из `ubus_bridge`).
   - `POST /api/watchdog/action` (`{ action: "start" | "stop" | "reset_backoff" }`) — управление службой Watchdog / сброс backoff.
   - `POST /api/telegram/action` (`{ action: "start" | "stop" | "restart" }`) — управление службой Telegram-бота.
   - `POST /api/outbounds/probe-url` — проверка произвольного URL через выбранную группу/источник/балансировщик.
   - `POST /api/outbounds/fptn-decode` — декодирование FPTN-токена.
   - `POST /api/rulesets/preview` и поддержка чернового условия в `POST /api/conditions/trace` — предпросмотр `.trs`-списков и трассировка правил до сохранения, без `/api/ui/fs` и `/bin/cat`.
   - `GET /api/runtime/section-state` — JSON-снимок runtime-состояния приоритетов, кеша подписок и ошибок секций (взамен прямого чтения `/var/run/tachyon/*` через `/api/ui/fs`).
   - `POST /api/settings/secrets` — отдельная авторизованная ручка для обновления редактируемых секретов (`agent_api_token`, `yacd_secret_key`, `server_subscription_token`) с сохранением старого значения при `"[REDACTED]"` или пропуске поля (не ослабляет `BLOCKED_SETTINGS_KEYS` в `/api/settings/save` и существующие security-тесты `src/api/tests.rs`).
   - `POST /api/config/apply-batch` — атомарное сохранение черновика `{ settings?, telegram?, guest_mode? }` одной транзакцией, одной ревизией `config_history` и одним `reload` ядра (сохраняет 1-в-1 семантику глобальной кнопки «Сохранить и применить» и счётчика несохранённых изменений, не затрагивая `admin_pass_*` и секреты).
   - Расширение `POST /api/ui/prefs` на все поля раскладки UI (`ui_mode`, `sidebar_pos`, `accent_theme`, `dashboard_layout`, `studio_views`, `layout_width`, `sidebar_collapsed`, `topbar_collapsed`, `dashboard_show_hidden`).

2. **`.gz`-only упаковка и отдача статики (`src/ui_static.rs` + `tools/build_openwrt_pkg.py` + `tools/build_entware_pkg.py`):**
   - В `ui/dist/` при локальной разработке сохраняются и сырые файлы, и `.gz` (чтобы `vite preview` и локальный dev-сервер работали без ограничений).
   - Сырые дубли (`.js`, `.css`, `.json`) **вырезаются на этапе упаковки** в `tools/build_openwrt_pkg.py` и `tools/build_entware_pkg.py`: в `/usr/share/tachyon/ui` попадают только `index.html` (`454 B`) + `index.html.gz`, `assets/*.{js,css}.gz`, `i18n/ru.json.gz` и `fonts/TwemojiCountryFlags.woff2`.
   - `src/ui_static.rs`: клиентам с `Accept-Encoding: gzip` (все браузеры) `.gz` отдаётся напрямую zero-copy (`Content-Encoding: gzip`, `Cache-Control: public, max-age=31536000, immutable` для хэшированных `assets/*`). Если редкий клиент на Linux/OpenWrt не передал `Accept-Encoding: gzip`, а на диске есть только `path.gz`, сервер разжимает его на лету через `gzip -dc` (`tokio::process::Command`, 0 новых крейтов в `Cargo.toml`); на системах без `gzip` возвращает `406 Not Acceptable` с `Vary: Accept-Encoding`.

3. **Финальная зачистка (только после 100% прохождения приёмки UI):**
   - Удаление `src/api/ui_bridge.rs` и маршрутов `/api/ui/sections`, `/api/ui/sections/apply`, `/api/ui/exec`, `/api/ui/fs` из `src/api/dispatch.rs`.
   - Удаление `ui/src/v2/` и `ui/src/runtime/`.

### 5.2. Архитектура нового Preact UI (`ui/src/`)

Во время разработки и поэкранной сверки новый UI строится в чистом дереве `ui/src/native/` (или напрямую в `ui/src/` с временным переключением entry point в `vite.config.ts`), чтобы в любой момент можно было сравнивать скриншоты с эталоном `beta.8`. После завершения приёмки старые `ui/src/v2/` и `ui/src/runtime/` удаляются, и `ui/src/` остаётся единственным исходником.

```text
ui/src/
  main.tsx                    # Bootstrap: auth check, theme, i18n, render <App />
  api/
    client.ts                 # Типизированный fetch-клиент (CSRF/session, 401 -> login, abort/timeout)
    ws.ts                     # WebSocket клиент (/api/core/ws/{traffic,connections,logs}) + polling fallback
    endpoints.ts              # Типизированные вызовы всех /api/* групп
    types.ts                  # Типы RouterStoreData, Bootstrap, Status, Diagnostics, Monitoring, Updates
  store/
    appStore.ts               # Легкий реактивный стор (pub/sub + hooks useStoreSelector, 0 лишних рендеров)
    draftStore.ts             # Черновик настроек Settings/Telegram/GuestMode, точный diff для бейджа и отката
    modalStore.ts             # Стек модалок (поддержка вложенных модалок, Esc, блокировка скролла)
    toastStore.ts             # Уведомления (success/warn/error/info)
  i18n/
    index.ts                  # t(key, ...args) / tr(ru, en), ленивая подгрузка /i18n/ru.json, формат %s
  theme/
    catalog.ts                # 18 тем + 5 шрифтов + 4 моно-шрифта + 3 плотности 1-в-1 с beta.8
    engine.ts                 # Применение CSS-переменных на :root, localStorage + /api/ui/prefs синк
  styles/
    tokens.css                # Базовые переменные + типографика + reset (без #cbi-*)
    shell.css                 # Topbar, Sidebar (left/top, collapsed), Subnav, Update banner, Login
    components.css            # Кнопки, бейджи, карточки, iOS-переключатели, инпуты, селекты, DynamicList, SearchableMultiSelect, модалки, таблицы
    dashboard.css             # KPI-плитки, спарклайны, график трафика, службы, секции, AdGuard
    routes.css                # StudioDeck карточки/конвейер, ClientHello превью, Rule Tracer, Priority tiers
    clients.css               # Устройства, семейные профили, расписания, гостевой режим, входящие серверы
    analytics.css             # Диагностика 3-pane workbench, мониторинг сессий
    settings.css              # Стили 9 вкладок настроек, DNS пинги, IPv6-бейджи, Stream/TV-Skip/Watchdog карточки
  components/
    Icons.tsx                 # Точный набор SVG-иконок (Lucide-совместимые, 1-в-1 с beta.8)
    Modal.tsx                 # Центрированная модалка (#modal_overlay семантика, варианты compact/default/wide)
    ToastHost.tsx
    Switch.tsx                # Зелёный iOS-тумблер 1-в-1
    Select.tsx
    DynamicList.tsx           # Карточки элементов с красной кнопкой × и слотами справа (DNS-пинги / шестерёнка настроек)
    SearchableMultiSelect.tsx # Точный .tachyon-ms (поиск, чипы/сводка, выбор, кастомные значения)
    CommunityListPicker.tsx   # Выбор встроенных .trs списков с поиском, категориями и предпросмотром
    SchemaForm.tsx            # Декларативный рендерер форм (text, number, password, textarea, select, switch, dynlist, multiselect, custom widget, depends, validation, HTML descriptions)
    CommandPalette.tsx        # Ctrl+K поиск по вкладкам, настройкам и действиям
    ThemeModal.tsx            # Выбор из 18 тем, шрифтов и плотности
    ConfigHistoryModal.tsx    # Несохранённые правки, ревизии, diff, откат и LKG-таймер
    LoginScreen.tsx           # Экран входа (/api/login)
  shell/
    AppShell.tsx              # Topbar + Sidebar (left/top) + Subnav + Service controls + Mode switcher + Language + Update banner
    navConfig.ts              # Точная карта 5 разделов / 20 экранов + фильтрация Simple/Advanced и full/light
  features/                   # Все крупные разделы подгружаются через lazy()!
    dashboard/                # Дашборд + модалки UrlTest/Priority/AdGuard journal/Section types
    routes/                   # Секции, Узлы/подписки (вкл. Amnezia Premium), Условия + Rule Tracer, Балансировщики + Switch History
    clients/                  # Устройства LAN, Семейные профили, Родительский контроль, Гостевой режим, Серверы (Inbound + QR + Clients)
    analytics/
      diagnostic/             # Health checks, 3-pane Core Telemetry, AI Doctor, DNS Benchmark, Fuzzer, Speedtest, Leak/MTU/Route/Stability/Support/BugReport
      monitoring/             # Живые сессии, соединения, домены, DNS-журнал (WebSocket + фильтры)
    settings/                 # Все 9 вкладок Настроек (7 декларативных схем = 203 опции + Updates + Telegram)
      schemas/                # Отдельный компактный файл схемы на каждую вкладку (navigation, dns, network, services, updates, ai, advanced)
      widgets/                # Спецвиджеты: DnsSpeedTest, DashboardLayout, TabsOrder, Visibility, PanelAuth, Ipv6Summary, RoutingProfiles, StreamCard, TvSkipCard, SmartDetect, WatchdogCard, Snapshots, RecoveryBundle, AdaptiveCheckpoint, WebRtcStun
      UpdatesView.tsx         # Компоненты и ядро + Safe Update + Edition + Reinstall + Progress modal
      TelegramView.tsx        # Telegram-бот (настройки + статус + тест + диагностика + start/stop)
    wizard/                   # 4-шаговый мастер подключения (+ 1-клик WARP)
```

---

## 6. Полный инвентарь паритета 1-в-1 (ничего не забыть)

### 6.1. Навигация (5 групп, 20 экранов)
1. **Дашборд** (`dashboard`): 4 KPI-карточки со спарклайнами, график трафика, карточка «Маршрутизация и правила» (страна выхода, режим перехвата, режим ядра, эко-режим, счётчики, CPU, IPv6), строка служб роутера, блок «Входящие серверы», раскрываемый блок «Активные клиенты», список «Секции маршрутизации» (`Типы секций`, `Проверить все секции`, клик по секции/селектору), блок «Блокировка рекламы» (`1ч/24ч/7д`, журнал).
2. **Маршруты** (`routing` — 4 подвкладки):
   - `Секции маршрутов` — StudioDeck (карточки/конвейер, порядок, переключатель, трафик/соединения/латентность) + модалка секции (4 вкладки: Настройки, Условия, Серверы, Ручная настройка + схема нарезки ClientHello).
   - `Узлы и подписки` — все типы источников (Subscription, Proxy Links, Amnezia Premium 1–3 страны с защитой от антифрода, AmneziaWG/WireGuard, WARP авто/ручной, VLESS/Trojan/SS/Hysteria2/TUIC/AnyTLS/Naive/Mieru/Snell/MASQUE/OpenVPN/Tailscale/Tor/Desync/JSON) + проверка задержек и обновление подписок.
   - `Условия трафика` — атомарные и составные (AND/OR/NOT) условия, `.trs`-пикер списков, домены/подсети/устройства/порты + **Двухрежимный трассировщик правил и условий**.
   - `Балансировщики` — URLTest и Priority (уровни приоритетов) + модалка **Истории переключений (Switch History)**.
3. **Клиенты и сеть** (`clients` — 4–5 подвкладок):
   - Локальные устройства (назначение секции, QoS/лимит, Wake-on-LAN, Device Enroll QR/bundle).
   - `Семейные профили` (группы устройств, фильтрация, SafeSearch, квоты).
   - `Родительский контроль` (расписания доступа по дням/часам).
   - `Гостевой режим` (изоляция от LAN, блокировка админки, квоты).
   - `Серверы (Inbound)` (AWG/VLESS/Hysteria2/Shadowsocks/Mixed и др., авто-настройка, Sub-WAN, подписка URL/QR, управление клиентами/пирами + батч-операции).
4. **Аналитика** (`analytics` — 2 подвкладки):
   - `Диагностика` — системная телеметрия, 3-pane Core Telemetry, проверки подсистем, панель действий и все 10+ модалок (AI Doctor, DNS Benchmark, Leak Check, MTU Scan, Route Explain, Service Check, Speedtest, Stability, Strategy Fuzzer, Support/Bug Report YAML).
   - `Мониторинг сессий` — живые соединения/домены/DNS-журнал через WebSocket с поиском, фильтрацией и закрытием соединений.
5. **Настройки** (`system` — 9 подвкладок, 203 опции + Updates + Telegram):
   - `Компоненты и ядро` (`updates`) — проверка обновлений по каналу `auto/stable/beta`, баннер, карточка редакции, безопасное обновление, прогресс, переустановка.
   - `Telegram-бот` (`telegram`) — токен, админы, прокси-секция, настройки, статус, start/stop/test/diagnose.
   - `Дашборд и интерфейс` (`navigation`, 8 опций + виджеты раскладки дашборда, порядка вкладок, видимости блоков, авторизации панели).
   - `DNS и защита` (`dns`, 46 опций + бенчмарк + **тест скорости DNS с кнопками пинга справа от каждого сервера, модалкой 12 доменов и шестерёнкой настроек доменов**).
   - `Сеть и TUN` (`network`, 44 опции + сводка IPv6/FakeIP + профили маршрутизации).
   - `Сервисы и порты` (`services`, 30 опций + ссылка YACD + карточка Tachyon Stream + панель TV-Skip + Smart Detect).
   - `Обновления списков` (`updates`, 23 опции + «Обновить списки сейчас»).
   - `ИИ и Watchdog` (`ai`, 31 опция + виджет статуса и управления Watchdog).
   - `Расширенные настройки` (`advanced`, 21 опция + Adaptive Checkpoint + WebRTC STUN исключения + Снапшоты + Recovery Bundle + Сброс настроек).

### 6.2. Сквозные элементы
- **Topbar & Sidebar:** переключение позиции сайдбара (`top` / `left`), сворачивание, режим `Обычный / Расширенный`, `Поиск Ctrl+K`, кнопка `История изменений` с точным счётчиком несохранённых правок (0 при чистой загрузке, динамическая ширина без наезда при >0), `+ Подключение` (4-шаговый мастер), выбор из **18 тем** + шрифты/плотность, переключение `RU / EN`, выход (при включённой авторизации).

---

## 7. Стратегия верификации и приёмки (Zero Regressions)

1. **Автоматический паритет-тест опций настроек:** тест проверяет, что все 203 ключа из `settings.ts` (до удаления `v2`) присутствуют в новых декларативных схемах `ui/src/features/settings/schemas/*.ts` — `0` пропущенных полей.
2. **Unit-тесты (Vitest + jsdom):** тесты на `draftStore` (0 фантомных правок при загрузке, точный diff при редактировании, откат), `SchemaForm` (`depends`, валидация, HTML-описания), `DynamicList` (удаление, вложенные пинг-кнопки, шестерёнка), `SearchableMultiSelect`, `api/client` (401 -> login, abort, retry), `i18n`, `theme/engine`.
3. **Поэкранная визуальная сверка в браузере (`1440×900` + `390×844`):**
   - Каждый завершённый раздел проверяется на живом локальном демоне `127.0.0.1:18680` с реальными скриншотами и сравнением с эталоном `beta.8` (0 `console.error`, 0 `pageerror`, 0 перекрытий, проверка всех тем включая светлую `apple-light` и `default-dark`, проверка `RU` и `EN`).
4. **Финальная проверка перед заменой на роутере:**
   - `cd ui && npm run ci` (`i18n:compile`, `eslint --max-warnings=0`, `vitest --run`, `tsc --noEmit`, `build`, `build:light`, проверка жёстких бюджетов размера: app `dist ≤ 280 KB gz` / `dist-light ≤ 200 KB gz`, итог на флэше `≤ 480 KB` full / `≤ 360 KB` light).
   - Полный Rust CI (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` для `full`, `light`, `tachyon-stream`, `cargo test --locked`, `tools/test_openwrt_pkg.py`, `tools/test_entware_pkg.py`).
   - Проверка замера размеров `.apk`/`.ipk` и `/usr/share/tachyon/ui` до установки на `192.168.1.1`.

---

## 8. Риски и меры снижения

- **Риск 1 — Потеря мелких полей/зависимостей при переносе 203 опций настроек и 25 модалок.**
  - *Мера:* извлекать метаданные полей программно из `ui/src/v2/views/{settings,section,outbounds,conditions,balancers,server,parental}.ts` и закреплять 100% покрытие автотестом до удаления `ui/src/v2/`.
- **Риск 2 — Расхождение визуальных мелочей (отступы, шрифты, цвета границ, анимации).**
  - *Мера:* извлекать CSS напрямую из `ui/src/v2/styles.ts` (убирая только LuCI-обвязки `#cbi-*`, оставляя точные правила и переменные), проверять каждый раздел визуально по скриншотам в браузере.
- **Риск 3 — Скрытый вызов API, который раньше шёл через `/api/ui/exec` или `/api/ui/sections/apply`.**
  - *Мера:* до удаления `src/api/ui_bridge.rs` прогнать полный E2E-обход всех вкладок и модалок с мониторингом сети и убедиться, что к `/api/ui/{sections,exec,fs}` ровно `0` обращений.
