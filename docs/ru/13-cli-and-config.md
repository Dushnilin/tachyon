# Справочник CLI и конфигурации

[English](../en/13-cli-and-config.md) | [К оглавлению](README.md)

## Командная строка `tachyon` (`/usr/bin/tachyon` / `/opt/bin/tachyon`)

Запуск `tachyon` **без аргументов** выводит встроенную справку и завершается с кодом `0`. Фоновый сервис запускается явно через `tachyon daemon` (`serve`, `--daemon`).

Команды управления жизненным циклом и сервисного моста (`start`, `stop`, `reload`, `restart`, `doctor` и команды `ubus_bridge`) при работающем демоне автоматически проксируются к нему по TCP `127.0.0.1:<listen_port>` (`POST /ubus` с заголовком `X-Tachyon-Local-Token` из `runtime_state_dir()/ipc.token`). Инспекционные и отладочные подкоманды из списка локальных (`status`, `explain`, `route_explain`, `config_plan`, `compile_config`, `compile_yaml`, `config`, `compile_nft`, `compile_iptables`, `reconcile-net`, `quick_fix`, `rollback`, `import-legacy`, `support_bundle`, `bug_report`/`bugreport`, `dns-selftest`, `dns`, `diag`, `nodes-status`, `probe-tls`, `profile`, `subscription`, `edition`, `update-lists`, `mcp`, `daemon`, `stop-shutdown`, `stop-and-restore-native`) выполняются непосредственно в процессе CLI. Поддерживается глобальный флаг **`--overlay <path>`** (`--overlay=<path>`) для слияния пользовательского YAML/JSON overlay поверх скомпилированного конфига ядра.

### Все поддерживаемые подкоманды CLI (`src/main.rs`)

| Команда | Аргументы | Описание |
|---|---|---|
| `tachyon help` (`-h`, `--help`) | — | Выводит справку по командам (также при запуске без аргументов) |
| `tachyon version` (`-v`, `--version`) | `[--json]` | Выводит текущую версию `tachyon`, редакцию (`full`/`light`) и активные возможности |
| `tachyon edition` | `status` \| `switch <full\|light> [--with-core]` | Показывает текущую редакцию демона/ядра или переключает её без потери настроек |
| `tachyon daemon` (`serve`, `--daemon`) | — | Запускает основной фоновый демон оркестратора |
| `tachyon start` / `stop` | — | Запускает или останавливает процесс `tachyon-core` |
| `tachyon reload` / `restart` | — | Пересобирает конфиг и применяет изменения на работающем ядре |
| `tachyon stop-shutdown` / `stop-and-restore-native` | — | Аварийная остановка с восстановлением штатной маршрутизации провайдера |
| `tachyon status` | — | Запускает локальный `Doctor` и выводит JSON-отчёт о состоянии системы и ядра |
| `tachyon doctor` | `[--fix] [--allow-config]` | Полная диагностика (`17` проверок); с `--fix` применяет безопасные исправления, с `--allow-config` — также правки конфига (`AllApproved`) |
| `tachyon diag` | `[--raw]` | Сводная диагностика состояния (включая необработанный вывод с флагом `--raw`) |
| `tachyon nodes-status` (`outbound-status`) | — | Статус и текущие задержки исходящих узлов и балансировщиков |
| `tachyon profile` *(с `2.0.3` / `v2.0.3-beta.8+`)* | `list` \| `set <slug\|auto>` \| `mwan3-event <act> <iface>` | Просмотр и мгновенное переключение сценариев маршрутизации или передача события от `mwan3` *(ядро `>= 0.7.5`, Full и Light)* |
| `tachyon explain` | `<target> [client_ip]` | Объясняет маршрут до цели через живое ядро (`www.youtube.com` / `192.168.1.100` по умолчанию) |
| `tachyon route_explain` | `[client_ip] [target] [port] [protocol]` | Симуляция прохождения правил по секциям и условиям (`192.168.1.100 www.youtube.com 443 tcp` по умолчанию) |
| `tachyon config_plan` | — | Проверяет текущую конфигурацию на коллизии правил и выводит план валидации в JSON |
| `tachyon config` | `yaml \| effective \| check \| fmt [-w\|--write] \| migrate [path] [-o\|--output <out>]` | Просмотр, валидация через `tachyon-core check`, форматирование `tachyon.yaml` и миграция из `tachyon.json` |
| `tachyon compile_config` | — | Выводит скомпилированный JSON-конфиг `tachyon-core` без перезапуска службы |
| `tachyon compile_yaml` | — | Выводит скомпилированный конфиг ядра в формате `tachyon/v1` YAML |
| `tachyon probe-tls` | `<target> [--ip IP] [--sni HOST] [--port N] [--fingerprint FP] [--http-get PATH] [--routing-mark M] [--timeout-ms N]` | Проверка TLS-рукопожатия и отпечатка uTLS до целевого хоста |
| `tachyon subscription benchmark` | `<id> [--url U] [--rounds N] [--timeout MS] [--concurrency N] [--download-url U] [--download-bytes N] [--top N]` | Бенчмарк узлов подписки по задержке и пропускной способности |
| `tachyon keenetic-token` | `[--generate]` | Интерактивная настройка или выпуск RCI-токена доступа на KeeneticOS 5.2+ |
| `tachyon compile_nft` / `compile_iptables` | — | Печатает сгенерированный набор правил `nftables` (OpenWrt) или `iptables`/`ipset` (Entware) в stdout |
| `tachyon reconcile-net` | — | Принудительно синхронизирует правила сетевого стека с текущей конфигурацией |
| `tachyon dns-selftest` (`dns selftest`) | `[--seconds N] [--domain D]` | Локальная самопроверка DNS-резолвера с трассировкой |
| `tachyon quick_fix` | `[fix_id]` | Применяет верифицированное исправление по идентификатору (по умолчанию `restart_core`) |
| `tachyon rollback` | — | Откатывает конфигурацию к последнему известному рабочему состоянию (`rollback_known_good`) |
| `tachyon update-lists` (`update_lists`) | — | Синхронно обновляет удалённые списки правил `.trs` и выводит JSON-отчёт в stdout |
| `tachyon warp-scan` *(Full)* | `scan \| version \| help` (`--protocol auto\|awg20\|awg31\|wg\|masque\|masque-h2`, `--account/-a`, `--limit/-n`, `--candidates`, `--timeout-ms`, `--rounds`, `--sni`, `--i1`, `--target/-t`, `--json`) | Встроенный Pure-Rust сканер эндпоинтов WARP/AWG/MASQUE/WG |
| `tachyon import-legacy` (`import_legacy`) | `[uci_path] [sub_cache_dir]` | Импортирует устаревший UCI-конфиг `/etc/config/tachyon` в `/etc/tachyon/tachyon.yaml` |
| `tachyon support_bundle` | — | Собирает обезличенный отладочный пакет `support_bundle` в JSON |
| `tachyon bug_report` (`bugreport`) | — | Формирует обезличенный баг-репорт в формате YAML (конфиг и логи) |
| `tachyon mcp` | — | Запускает MCP-сервер в режиме JSON-RPC 2.0 поверх `stdio` (для локальных ИИ-агентов) |

Также через `tachyon <cmd>` поддерживаются IPC-команды `ubus_bridge`: `engine_status`, `engine_apply` / `engine_reload`, `core_reload_plan`, `core_metrics`, `get_clash_mode`, `set_clash_mode <slug>`, `get_proxy_link <tag>`, `tailscale_ping <ep> <ip>`, `get_keenetic_policies [refresh]`, `safe_update_status|confirm|rollback`, `component_list_releases`, `component_install_version`, `edition_preflight`, `switch_edition`, `server_auto_configure`, `service_health_check`, `leak_check`, `config_validate`, `config_import [path]`, `diagnose_json`, `global_check`, `ai_doctor`, `ai_doctor_last`, `dns_block_stats [period]`, `dns_block_stats_clear`, `dns_benchmark`, `fuzzer_strategies`, `fuzzer_start`, `fuzzer_status`, `fuzzer_stop`, `fuzzer_apply`, `fuzzer_history`, `snapshot_list` / `snapshot_save` / `snapshot_restore`, `list_update`, `subscription_update`, `hosts_list_update`, `generate_warp`, `generate_reality_keypair`, `generate_wg_keypair`, `generate_tls_keypair`, `telegram_status|diagnose|start|stop|test|set_lang`, `known_good*`, `stability_report` и `server_stats`.

## Раскладка путей и переменные окружения

| Назначение | OpenWrt | Entware (Keenetic / Merlin / Padavan) |
|---|---|---|
| Бинарники (`tachyon`, `tachyon-core`) | `/usr/bin/` | `/opt/bin/` |
| Каталог данных (`data_dir`) | `/etc/tachyon/` | `/opt/etc/tachyon/` |
| Конфиг ядра (`core_config_dir`) | `/etc/tachyon-core/` | `/opt/etc/tachyon-core/` |
| Скрипт инициализации | `/etc/init.d/tachyon` | `/opt/etc/init.d/S99tachyon` |
| Статика Web UI (`www_dir`) | `/www/luci-static/` | `/opt/share/tachyon/www/luci-static/` |
| Хуки прошивки | `/etc/hotplug.d/iface/99-tachyon-wan-monitor` | `/opt/etc/ndm/` (Keenetic) / `/jffs/scripts/` (Merlin) |
| Оперативное состояние (`tmpfs`) | `/var/run/tachyon/` | `/var/run/tachyon/` или fallback `/tmp/tachyon-rs/` |

Переменные окружения для переопределения путей и платформы: `TACHYON_DATA_DIR`, `TACHYON_ROOT`, `TACHYON_PLATFORM` (`openwrt`/`entware`/`linux`), `TACHYON_FIREWALL` (`nftables`/`iptables`), `TACHYON_BIN` и `TACHYON_RELEASE_REPO`.

## Структура конфигурационных файлов

### Постоянное хранилище (`data_dir`, Flash / диск)

- **`tachyon.yaml`** (`schema: tachyon/v1`) — основная база данных конфигурации в формате YAML (включая `cached_nodes` внутри файла; legacy `tachyon.json` мигрируется автоматически при запуске, `RouterStoreData`, `src/store.rs`). Корневые ключи:

| Ключ | Назначение |
|---|---|
| `settings` | Глобальные параметры (`GlobalSettings`: `proxy_mode` `tproxy`/`tun`/`ebpf`/`socks`, `selective_tproxy`, `ebpf_*`, `qos_cake_diffserv`, `self_heal_mode`, `core_overlay_path`, DNS/FakeIP `2001:2::/48`, IPv6/WebRTC, каналы обновлений, `preferred_edition`, `preferred_core_edition`, SQM/TCP, `mwan3_compat`, `routing_profiles`, `routing_profile_mode`, `active_routing_profile`, `stream_*`, `tv_skip_*`, `device_enroll`, Tailscale, ИИ-диагностика, Web UI, `entware_dns_mode`) |
| `sections` | Список секций маршрутизации (`RoutingSection`: порядок, `action`, ссылки на `condition_refs`, `outbound_source_refs`, `balancer_refs`, `fail_policy`, `anycast_ip_overrides`, `mode_overrides`, `priority_level`) |
| `conditions` | Атомарные и составные булевы условия отбора трафика (`TrafficCondition`, включая `expression`) |
| `outbound_sources` | Глобальный пул подключений первого уровня (`OutboundSource`: подписки, share-ссылки, `amnezia_config`, `amnezia_premium`, `awg`, `warp`, `warp_auto`, `fptn`, `tewfai`, `csqtt`/`wdtt`, `mtproto`/`mtproto_telegram_ws`, `tor`, `tailscale`, `outbound_json`, `desync`, `include_protocols`/`exclude_protocols`) |
| `balancers` | Политики балансировки и резервирования (`BalancerConfig`: `balancer_type`, `mode`, URL проверок, интервалы, уровни и вложенные `urltest`) |
| `outbound_groups` | Переиспользуемые группы узлов для многоуровневых балансировщиков (`OutboundGroup`, включая вложенный `urltest`) |
| `servers` | Конфигурация входящих VPN/прокси-серверов на роутере (`InboundServer`) |
| `profiles` | Семейные профили устройств и фильтрации (`ParentalProfile`) |
| `schedules` | Правила расписаний блокировок и ограничений (`ScheduleRule`) |
| `guest_mode` | Конфигурация гостевого сегмента и квот (`GuestModeConfig`) |
| `telegram` | Параметры Telegram-бота, уведомлений и списка роутеров парка (`TgBotConfig`, `managed_routers`) |
| `device_registry` | Метаданные и привязки известных устройств локальной сети (`DeviceMeta`) |
| `applied_migrations` | Журнал выполненных версионных миграций конфигурации |

- **`tachyon.known_good.yaml`** (и legacy `tachyon.known_good.json`) — сохранённый снимок Last Known Good (LKG) для автоотката.
- **`config_sections.json`** — синхронизированный срез секций для представлений UI (на OpenWrt и Entware относительно `data_dir`).
- **`core_config_dir/config.json`** — автоматически компилируемый конфиг для `tachyon-core` (не редактируйте вручную — перезаписывается при каждом `reload`).
- **`rulesets/`**, **`subscription-cache/`**, **`hosts-lists/`**, **`snapshots/`**, **`backups/`**, **`server-certs/`**, **`backup-pre-2.0/`** — кэшированные `.trs`, подписки, списки hosts, снимки, резервные копии и TLS-сертификаты серверов.

### Политики Keenetic (`source_policies`, только Entware/Keenetic)

Условия (`TrafficCondition`) и секции (`RoutingSection`) могут отбирать трафик не только по явным MAC-адресам (`source_macs`), но и по политикам Keenetic через список `source_policies`:

- В UCI (legacy-формат `/etc/config/tachyon`, импортируется через `tachyon import-legacy`) ключ задаётся повтором `list source_policies` — по одной строке на политику, одинаково для условия и секции:

  ```
  config condition
      option name 'Kids devices'
      list source_policies 'Policy1'
      list source_policies 'Kids'

  config section
      option name 'Direct for Kids'
      list source_policies 'Kids'
  ```

- В `tachyon.yaml` это массив строк `source_policies: ["Policy1", "Kids"]`. Идентификаторы сопоставляются с политиками Keenetic **без учёта регистра** по `id` (`Policy1`, `Policy2`, …) или по `description` (названию, заданному в веб-интерфейсе Keenetic).

Фоном демон раз в ~60 секунд опрашивает локальный RCI роутера (`/rci/show/ip/policy` + `/rci/show/ip/hotspot`), резолвит каждую политику в набор MAC-адресов и складывает результат в кэш `keenetic-policy-macs.json` внутри `data_dir`. Резолв применяется при загрузке конфигурации, импорте, UCI-синке и каждом цикле поллера; при фактическом изменении набора MAC выполняется `reconcile-net` + перезагрузка ядра.

Резолв даёт два runtime-поля, которые **не сериализуются** в `tachyon.yaml`: `resolved_policy_macs` (разрешённые MAC) и `unresolved_source_policies` (политики, которые не удалось разрешить). Итоговый MAC-набор условия/секции — объединение `source_macs` и `resolved_policy_macs`.

**Fail-closed семантика.** Если у условия или секции задан непустой `source_policies`, но резолв пуст (нет токена RCI, ошибка RCI, политика не найдена) или хотя бы одна политика осталась неразрешённой — такое условие/секция **не эмитит правила вовсе**: оно не расширяется до catch-all, а OR-секция с fail-closed условием пропускается целиком. Это исключает сценарий, при котором сбой резолва случайно захватил бы трафик всех устройств.

### Оперативное состояние (`runtime_dir` и `/tmp/`, RAM / tmpfs)

Следующие пути находятся строго в оперативной памяти и не расходуют ресурс флеш-памяти:

- `daemon.pid` и `ipc.token` — PID запущенного демона и локальный токен авторизации IPC.
- `section-errors.json` — секции в карантине с описанием ошибки валидации.
- `selector_events.json` — кольцевой журнал событий переключения узлов балансировщиков (до 100 записей).
- `blackbox/` — до 5 дампов состояния Бортового самописца.
- `telegram-outbox/` и `telegram-route-alert.stamp` — очередь исходящих уведомлений и антиспам-метки Telegram-бота.
- `system-info.json`, `ui-state/`, `section-cache/`, `telegram.heartbeat` — кэш телеметрии, состояния прокси и активности бота.
- `/tmp/tachyon/config-history/` — до 20 недавних ревизий diff конфигурации.
- `/tmp/tachyon-core/tachyon-core.log`, `/tmp/tachyon-core/rulesets/` — журнал ядра и кэш правил в `tmpfs`; `/tmp/tachyon-install.log` — журнал установщика.

---

[Предыдущая: Устранение неполадок и FAQ](12-troubleshooting-faq.md) | [К оглавлению](README.md) | [Следующая: Agent REST API и MCP-сервер](14-api-and-mcp.md)
