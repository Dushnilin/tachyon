# Настройки: Компоненты, Обновления, ИИ, Telegram и Система

[English](../en/ui-06-settings-system.md) | [К оглавлению](README.md)

На этой странице разобраны оставшиеся 5 пунктов раздела **Настройки**: *Компоненты и ядро*, *Обновления списков*, *ИИ и Watchdog*, *Telegram-бот* и *Расширенные настройки*.

---

## Настройки -> Компоненты и ядро (`updates`)

![Экран управления компонентами и обновлениями](../images/ru/16-updates.webp)

### Шапка, каналы и смена редакции

- **Шапка панели**: статус-индикатор (`Всё актуально` / `Доступно обновление` / `Проверка…`), селектор канала обновлений (`auto` / `stable` / `beta` с включением `rc`), кнопка **`Проверить обновления`** и кнопка **`Обновить всё`** (появляется, если устарели оба компонента).
- **Переключение редакции (`Full` / `Light`)**: чекбокс **`Также переключить tachyon-core`** (`withCore`, по умолчанию `true`), автоматическая preflight-проверка свободного места и памяти, предупреждение о несовпадении редакции панели и ядра (`core_edition_mismatch`). При работе в Light отображается сводка сохранённых Full-данных (`servers`, `profiles`, `schedules`, `guest mode`, `Telegram`, `hosts lists`, `WARP Auto`).

### Безопасное обновление (`commit-confirm`)

- **`safe_update_enabled`**: включает подтверждение обновления — если после установки новой версии вы не подтвердите её вручную за отведённое время, роутер автоматически откатится на предыдущую рабочую сборку.
- **`safe_update_confirm_mins`**: длительность окна (`5`, `10` по умолчанию, `15` мин) с preflight-проверкой готовности отката.
- **Баннер ожидания (`pending`)**: отображает обратный отсчёт `MM:SS` и две кнопки — **`Подтвердить обновление`** и **`Откатить сейчас`**.

### Карточки `Tachyon` и `Tachyon Core`

Каждая карточка показывает текущую версию, бейдж редакции (`Full`/`Light`) и статус (`Не установлен`, `Актуально`, `Доступна <ver>` со значком `RC`/`Beta`/`Alpha`/`Pre`, `Новая сборка` по SHA, `Новее релиза`).

- **`Install` / `Update`**: загрузка, сверка `SHA256SUMS` и `\x7fELF`, опциональное резервное копирование и перезапуск.
- **`Versions`**: пагинированный выбор релиза (по 5 на страницу) со сменой канала, просмотром release notes и ручным вводом произвольного тега (`vX.Y.Z`).
- **Меню `...`**: `Что нового` (рендеринг release notes), `Проверить обновление`, `Reinstall` (с подтверждением), `Rollback` (при наличии сохранённой резервной копии), `Скопировать версию`, `Открыть на GitHub`.
- **Окно прогресса**: живой лог фаз (`preparing`, `checking`, `downloading`, `extracting`, `verifying`, `backup`, `installing`, `restarting`, `rollback`, `completed`, `failed`), таймер и копирование лога.

---

## Настройки -> Обновления списков (`settings:updates`)

![Настройка канала обновлений и расписания](../images/ru/17-settings-updates-channel.webp)

| Ключ опции | По умолчанию | Назначение |
|---|---|---|
| `list_update_enabled` | `'1'` | Автоматическое обновление наборов правил `.trs` из `tachyon-lists` |
| `github_token` | `''` | Необязательный токен GitHub (повышает лимиты API при частых проверках) |
| `update_interval` | `'1d'` | Периодичность обновления списков (`_update_lists_now` — немедленный запуск с прогрессом) |
| `download_all_presets` | `'0'` | Предзагрузка всех пресетов списков заранее |
| `component_update_channel` | `'auto'` | Канал: `auto` (подстраивается под установленную ветку), `stable` (только финальные релизы), `beta` (включая `beta` и `rc`) |
| `component_update_check_enabled` / `interval` | `'0'` / `'1d'` | Фоновая проверка новых версий компонентов и интервал |
| `component_auto_update_enabled` | `'0'` | Автоматическая установка обновлений компонентов |
| `component_auto_update_mode` | `'immediate'` | `immediate` (сразу при обнаружении) или `schedule` (по расписанию) |
| `component_auto_update_time` / `window_start` / `window_end` | `'04:00'` | Время и допустимое окно установки (например `02:00`–`06:00`) |
| `component_auto_update_max_connections` / `max_clients` | — | Пороги нагрузки, при превышении которых автообновление откладывается |
| `component_auto_update_targets` | `['all']` | Какие компоненты обновлять автоматически (`all`, `tachyon`, `tachyon-core`, `luci_app_tachyon`) |
| `component_backup_enabled` | `'0'` | Сохранять локальную резервную копию перед обновлением (по умолчанию выключено для экономии flash; нужно для офлайн-отката) |
| `latency_test_url` / `latency_test_mode` | `https://www.gstatic.com/generate_204` / `'standard'` | Глобальный URL и режим проверки задержки (`standard` или `keepalive`) |
| `download_lists_via_proxy` / `_section` | `'0'` | Скачивать списки правил через выбранную секцию маршрутизации |
| `download_components_via_proxy` / `_section` | `'0'` | Скачивать обновления `tachyon` / `tachyon-core` через выбранную секцию |

---

## Настройки -> ИИ и Watchdog (`settings:ai`)

### Watchdog и Self-Heal

| Ключ опции | По умолчанию | Назначение |
|---|---|---|
| `enable_watchdog` | `'1'` | Фоновый контроль работы `tachyon-core` и сетевых правил |
| `self_heal_mode` | `'safe_auto'` | Режим самовосстановления: `observe` (только наблюдение и журнал), `safe_auto` (автоматическое безопасное восстановление), `full_auto` (расширенное автовосстановление в пределах лимита записей во flash) |
| `_watchdog_status` | — | Живой статус сторожа, кнопки `Start` / `Stop`, `Reset backoff` и баннер аварийного обхода |
| `emergency_direct_bypass` | `'1'` | Аварийный прямой пропуск трафика при невосстановимом сбое (принудительно `'0'`, если есть Fail-Closed секции `fail_policy = 'block'`) |
| `ai_proxy_health_enabled` / `interval` / `fail_threshold` / `url` | `'1'` / `'60'` с / `'3'` / `cp.cloudflare.com/generate_204` | Контроль доступности прокси-маршрутов |
| `ai_dns_continuous_enabled` / `interval` | `'1'` / `'180'` с | Непрерывный контроль DNS-пути |
| `ai_reload_dedup_enabled` | `'1'` | Подавление повторных лишних перезагрузок ядра |
| `ai_metrics_enabled` / `retention_hours` | `'1'` / `'24'` ч | Сбор и хранение метрик в `tmpfs` |
| `ai_smart_cooldowns_enabled` | `'1'` | Экспоненциальные паузы между попытками восстановления |
| `ai_config_validation_enabled` / `ai_graceful_degradation_enabled` | `'1'` / `'1'` | Валидация перед применением и деградация без потери всего интернета |
| `ai_persistent_smart_detect` *(Full)* | `'1'` | Сохранение найденных доменов Smart Detect |
| `ai_adaptive_intervals_enabled` | `'0'` | Адаптивная подстройка интервалов проверок |
| `service_health_mode` *(Full)* | `'off'` | `off`, `diagnostic` или `assist` — фоновая проверка важных сервисов |
| `adaptive_probes_enabled` *(Full)* | `'0'` | Адаптивные пробы стабильности |
| `ai_anomaly_detection_enabled` / `reconnect_threshold` | `'0'` / `'5'` | Обнаружение частых переподключений и аномалий |

### AI Doctor и REST API (Full)

- **`agent_api_token`**: токен доступа для HTTP REST Agent API (`/api/agent/v1/*`) и MCP-сервера.
- **`enable_ai_doctor`** (`'0'`): включает анализ отчётов с помощью LLM.
- **`ai_doctor_provider`**: выбор провайдера (`openai`, `anthropic`, `deepseek`, `openrouter`, `aiapi-network`, `gemini`, `ollama`, `lmstudio`, `custom`).
- **`ai_doctor_model`**, **`ai_doctor_lang`** (`ru` / `en`), **`ai_doctor_timeout`** (`30` с, диапазон `10..300`), **`ai_doctor_api_key`**, **`ai_doctor_custom_url`**.
- **`enable_rag`** (`'0'`): подключение локальной базы знаний для диагностики и синтеза стратегий фаззера.

---

## Настройки -> Telegram-бот (`telegram`, Full)

![Настройка Telegram-бота](../images/ru/15-telegram-bot.webp)

| Ключ опции | По умолчанию | Назначение |
|---|---|---|
| `_telegram_status` | — | Статус (`Running @bot_username (PID ...)` / `Stopped`), кнопки `Start bot` / `Stop bot` |
| `enabled` | `'0'` | Автозапуск Telegram-бота |
| `bot_token` | `''` | Токен от `@BotFather` (хранится скрыто) |
| `admin_ids` | `''` | Список числовых Chat ID администраторов через запятую |
| `router_name` | `''` | Подпись роутера в заголовках сообщений бота |
| `poll_interval` | `'5'` | Интервал Long-Polling в секундах (`>= 1`) |
| `bot_proxy_section` | `''` (auto) | Маршрут до Telegram API: `''` (встроенный прокси), `'direct'`, `'fallback_socks'` или выбранная секция |
| `fallback_socks` | `''` | Резервный SOCKS5-адрес (например `127.0.0.1:1080`) |
| `language` | `''` (Auto) | Язык ответов бота (`ru` / `en`) |
| `marker_style` | `''` (Text) | Стиль маркеров состояния: текстовый `[OK] [!] [ON]` или `emoji` (`✅ ⚠️ 🟢`) |
| `alert_cooldown_secs` | `'300'` | Минимальная пауза между повторяющимися уведомлениями (`30..86400` с) |
| `daily_report_enabled` / `daily_report_hour` | `'0'` / `'8'` | Ежедневная сводка состояния в указанный час (`0..23`) |
| `quiet_hours_enabled` / `start` / `end` / `critical_bypass` | `'0'` / `'23:00'` / `'07:00'` / `'1'` | Тихие часы (при `critical_bypass = '1'` критические сбои всё равно приходят) |
| `_test_telegram_connection` | — | Кнопка `Test Connection` (`tachyon telegram_diagnose`) |

**14 флагов уведомлений** (все включены по умолчанию `'1'`): `notify_crash`, `notify_restart`, `notify_server_switch`, `notify_subscription`, `notify_cert`, `notify_dns_leak`, `notify_auto_update`, `notify_smart_detect`, `notify_failover`, `notify_wan`, `notify_update_available`, `notify_parental`, `notify_route_alert`, `notify_fleet`.

> [!NOTE]
> Парк роутеров **`managed_routers`** (до 64 устройств) управляется интерактивно внутри самого бота командой **`/routers`**, без ручного ввода в веб-интерфейсе. Подробный список всех команд и привязки устройств через Telegram см. в [Telegram-бот и управление парком](10-telegram-bot.md).

---

## Настройки -> Расширенные настройки (`settings:advanced`)

| Ключ опции / Блок | По умолчанию | Назначение |
|---|---|---|
| `lite_mode` | `'0'` | Эко-режим для слабых MIPS/MIPSEL: пониженный приоритет (`nice 15`), `ct mark` short-circuit, `connlimit`, сокращённые таймауты conntrack и пауза лишних фоновых проверок |
| `dont_touch_dhcp` | `'0'` | Не модифицировать конфигурацию `dnsmasq` / DHCP |
| `section_failover_enabled` / `threshold` | `'0'` / `'3'` | Автоматический карантин проблемной секции после `threshold` подряд сбоев (`1..30`) |
| `config_path` | `/etc/tachyon/tachyon.yaml` | Путь основного YAML-файла конфигурации (legacy JSON поддерживается для миграции) |
| `cache_path` | `/tmp/tachyon-core/cache.db` | Путь к временной базе кэша ядра в `tmpfs` |
| `core_overlay_path` | `''` | Пользовательский файл overlay (YAML/JSON), накладываемый поверх скомпилированного конфига ядра |
| `clash_mode` | `'rule'` | Глобальный режим маршрутизации (`rule`, `global`, `direct` или пользовательский) |
| `log_level` | `'warn'` | Уровень журналирования: `trace`, `debug`, `info`, `warn`, `error`, `fatal` |
| `dns_doq_ech` | `'0'` | Использование ECH для соединений DoQ |
| `qos_priority_engine` | `'auto'` | Движок приоритетов QoS (`auto`, `1`, `0`) |
| `warp_proxy_section` | `''` | Секция, через которую выполняется регистрация ключей Cloudflare WARP (поднимается локальный `warp-reg-in` `127.0.0.1:4536`) |
| `webrtc_leak_protect` + `_webrtc_stun_exceptions_panel` | `'auto'` | Защита от утечек WebRTC (`auto`, `1`, `0`) и список исключений STUN по IP/MAC в режиме `IP / CIDR` или `Tailscale DERP` (с кнопкой обновления кэша DERP и счётчиками пакетов/байт) |
| `adaptive_checkpoint_*` + `_adaptive_checkpoint_panel` | `'0'` / `1800` с | Периодическое сохранение адаптивных снимков десинхронизации (SHA-256) на USB-носитель с ручной кнопкой `Save snapshot now` |
| `_snapshots` | — | Снимки конфигурации, экспорт и импорт **Transfer Code** |
| `_recovery_bundle` | — | Экспорт единого **Recovery Bundle** (JSON с контрольной суммой SHA-256 и опцией включения секретов), сохранение на USB и проверка целостности (`/api/recovery/bundle`, `/api/recovery/verify`) |
| `_reset_settings` | — | Сброс настроек к заводским значениям (`tachyon reset_settings`) |

---

[Предыдущая: Настройки (Интерфейс, DNS, Сеть и Сервисы)](ui-05-settings-network.md) | [К оглавлению](README.md) | [Следующая: Редакции Full и Light](00-editions-full-vs-light.md)
