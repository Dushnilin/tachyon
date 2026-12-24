# Документация Tachyon 2.0

Язык: **Русский** | [English](../en/README.md) | [Веб-версия документации](https://dushnilin.github.io/tachyon/)

**Tachyon 2.0** — система оркестрации сетевой маршрутизации, DNS-фильтрации, туннелирования и адаптивной доставки трафика для маршрутизаторов **OpenWrt** (`nftables`) и **Entware** (Keenetic NDMS, Asuswrt-Merlin, Padavan, `iptables` + `ipset`).

## Архитектура версии 2.0

Ветка `2.0` перенесена на единый нативный бинарный сервис на Rust (`/usr/bin/tachyon` на OpenWrt или `/opt/bin/tachyon` на Entware) и работает совместно со штатным ядром передачи пакетов `tachyon-core` (`/usr/bin/tachyon-core` / `/opt/bin/tachyon-core`).

| Компонент | Расположение (OpenWrt / Entware) | Назначение |
|---|---|---|
| Демон и CLI `tachyon` | `/usr/bin/tachyon` / `/opt/bin/tachyon` | Оркестрация маршрутов, `nftables` / `iptables`, DNS-обвязки, Telegram-бот, Agent REST API, MCP-сервер, встроенный веб-сервер и ubus-мост |
| Ядро маршрутизации `tachyon-core` | `/usr/bin/tachyon-core` / `/opt/bin/tachyon-core` | Обработка трафика (TProxy / TUN), исходящие и входящие протоколы, FakeIP, DoH/DoT/DoQ/`tdns://`, балансировщики и пакетная десинхронизация |
| Основное хранилище | `/etc/tachyon/tachyon.yaml` / `/opt/etc/tachyon/tachyon.yaml` | Единый YAML-реестр (`schema: tachyon/v1`; legacy `tachyon.json` мигрируется автоматически) |
| Представление секций | `data_dir/config_sections.json` | Проекция конфигурации для модулей веб-интерфейса |
| Сгенерированный конфиг ядра | `/etc/tachyon-core/config.json` / `/opt/etc/tachyon-core/config.json` | Итоговая конфигурация `tachyon-core`, пересобираемая при запуске и применении правил |
| Наборы правил | `.trs` по умолчанию | Нативный бинарный формат `.trs` (`tachyon-lists`), с поддержкой `.srs` для сторонних ссылок |

![Обзор главного экрана Tachyon 2.0](../images/ru/01-dashboard.webp)

## Справочник по вкладкам интерфейса

Подробный разбор каждого экрана, подвкладки, поля и значения по умолчанию в веб-панели Tachyon 2.0:

| Раздел | Экраны |
|---|---|
| [Дашборд и оболочка](ui-01-dashboard.md) | Меню (20 экранов), горячие клавиши (`Ctrl+K`, `Alt+P`), мастер подключения, 8 виджетов + `Tailscale` |
| [Маршруты](ui-02-routing.md) | `Секции маршрутов`, `Узлы и подписки` (26 типов), `Условия трафика`, `Балансировщики` (12 режимов) |
| [Клиенты и серверы](ui-03-clients-servers.md) | `Семейные профили`, `Родительский контроль`, `Гостевой режим`, QoS, `Серверы Inbound` (23 протокола) |
| [Аналитика](ui-04-analytics.md) | `Диагностика` (телеметрия, 17 проверок Doctor, фаззер 7 вкладок) и `Мониторинг сессий` |
| [Настройки: интерфейс, DNS, сеть и сервисы](ui-05-settings-network.md) | `Дашборд и интерфейс`, `DNS и защита`, `Сеть и TUN` (eBPF/TUN/CAKE), `Сервисы и порты` (Stream, TV, Smart Detect) |
| [Настройки: компоненты, обновления, ИИ, Telegram и система](ui-06-settings-system.md) | `Компоненты и ядро`, `Обновления списков`, `ИИ и Watchdog`, `Telegram-бот`, `Расширенные настройки` |

## Содержание

| № | Раздел | Описание |
|---|---|---|
| 00 | [Редакции Full и Light](00-editions-full-vs-light.md) | Сравнение модулей, требования к RAM/Flash, связка с `tachyon-core` и переключение редакций |
| 01 | [Установка и миграция с 1.x](01-installation.md) | Требования OpenWrt (`opkg`/`apk`) и Entware (Keenetic/Merlin/Padavan), флаги `install.sh` и `uninstall.sh`, перенос из 1.x, политика релизов |
| 02 | [Быстрый старт](02-quickstart.md) | Вход в LuCI и `:1680/`, `Ctrl+K` и `Alt+P`, 18 тем, виджеты дашборда, мастер подключения (Outbound/Inbound), проверка маршрута |
| 03 | [Исходящие источники и протоколы](03-outbounds-protocols.md) | Подписки через `tachyon-core`, Share-ссылки, `amnezia_config` (`vpn://`), `AmneziaWG 2.0–3.1`, `WARP`, `FPTN`, `TewFai`, `CSQTT/WDTT`, `Tor`, `Tailscale` |
| 04 | [Секции, условия, списки .trs и балансировщики](04-routing-sections-balancers.md) | Приоритет секций, `fail_policy`, `anycast_ip_overrides`, Selective TProxy, условия с `expression`, списки `.trs`, 12 режимов балансировки |
| 05 | [DNS, FakeIP, Hosts и AdGuard Home](05-dns-hosts-adguard.md) | DoH/DoT/DoQ/`tdns://` с cert pinning, Bootstrap/Fallback, FakeIP + NCSI, DNS Speed Test, компилятор `adguard_hosts` и статистика блокировок |
| 06 | [Входящие серверы и Tailscale](06-inbound-servers-tailscale.md) | Серверы (`VLESS Reality`, `AWG`, `TewFai`, `WDTT` и др.), `Auto-configure`, подписки `/sub/:token` и QR, встроенный Tailscale |
| 07 | [Десинхронизация пакетов и фаззер](07-desync-fuzzer.md) | Нативный `desync` в `tachyon-core`, параметры сплита и фулинга, `Discord Desync`, `auto_tune`, 7 вкладок и 12 наборов фаззера |
| 08 | [Устройства, родительский контроль, гостевой режим и QoS](08-devices-parental-guest-qos.md) | Реестр LAN-устройств, семейные профили, SafeSearch, блокировка DoH/DoT, расписания, гостевая изоляция, SQM (`fq_codel`/CAKE) и BBR |
| 09 | [Мониторинг, диагностика и ИИ](09-monitoring-diagnostics-ai.md) | Сессии (`Активные`/`Закрытые`/`Заблокированные`), DNS Block Stats, `Switch History`, 17 проверок Doctor, Self-Heal, Blackbox и AI Doctor v4 |
| 10 | [Telegram-бот и управление парком роутеров](10-telegram-bot.md) | Настройка токена, `admin_ids`, Long-Polling, привязка DPoP, тихие часы, `managed_routers` (до 64 роутеров), команды бота |
| 11 | [Обновления, каналы и системные настройки](11-updates-settings.md) | Каналы `auto`/`stable`/`beta` (`rc`), Safe Update, `component_backup_enabled`, защита NAND-флеш, eBPF/TProxy/TUN, IPv6, 18 тем |
| 12 | [Устранение неполадок и FAQ](12-troubleshooting-faq.md) | Карантин секций, диагностика DNS/FakeIP/IPv6/eBPF, откат LKG, Entware/Keenetic (PPE), Recovery Bundle |
| 13 | [Справочник CLI и конфигурации](13-cli-and-config.md) | Все подкоманды `tachyon`, переменные окружения, раскладка OpenWrt/Entware, схема `tachyon.yaml` и пути `tmpfs` |
| 14 | [Agent REST API и MCP-сервер](14-api-and-mcp.md) | Аутентификация, эндпоинты `/api/agent/v1/*` и `/api/*`, 12 инструментов и 6 ресурсов MCP (`stdio` и HTTP) |
| 15 | [Готовые сценарии](15-examples-scenarios.md) | Пошаговые конфигурации для Light-роутеров, Full-шлюзов, Entware, Outbound Desync и политик по устройствам |
| 16 | [Справочник протоколов, транспортов и форматов](16-protocols-reference.md) | Полная матрица протоколов `tachyon-core`, транспортов, шифров под CPU, `.trs`/`.srs` и форматов подписок |

## Доступность интерфейсов управления

- **Автономный веб-интерфейс (OpenWrt и Entware)**: порт `1680` (`http://<LAN_IP>:1680/`, путь по умолчанию `/`, настраивается в `settings.listen_addr` / `settings.listen_port` / `settings.web_base_path`).
- **LuCI (OpenWrt)**: меню `Services -> Tachyon` в стандартном веб-интерфейсе OpenWrt (запускает встроенную панель управления).
- **CLI и локальные инструменты**: `/usr/bin/tachyon` (OpenWrt) или `/opt/bin/tachyon` (Entware) по SSH.
