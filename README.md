<p align="center">
  <img src="./assets/readme/hero.svg" width="100%" alt="Tachyon — оркестратор селективной маршрутизации, туннелирования и пакетного управления трафиком для OpenWrt и Entware">
</p>

<p align="center">
  <a href="https://github.com/Dushnilin/tachyon/releases"><img src="https://img.shields.io/github/v/release/Dushnilin/tachyon?include_prereleases&color=38bdf8&labelColor=19191b" alt="Latest Release"></a>
  <a href="https://openwrt.org/"><img src="https://img.shields.io/badge/openwrt-23.05%20%7C%2024.10%20%7C%2025.x%20%7C%20snapshot-232325?labelColor=19191b" alt="OpenWrt Compatibility"></a>
  <a href="docs/ru/01-installation.md#entware-keenetic-asuswrt-merlin-padavan-generic-entware"><img src="https://img.shields.io/badge/entware-keenetic%20%7C%20merlin%20%7C%20padavan-232325?labelColor=19191b" alt="Entware Compatibility"></a>
  <a href="https://github.com/Dushnilin/tachyon-core"><img src="https://img.shields.io/badge/engine-tachyon--core%20(pure%20rust)-232325?labelColor=19191b" alt="Routing Engine"></a>
  <a href="https://github.com/Dushnilin/tachyon-lists"><img src="https://img.shields.io/badge/lists-tachyon--lists%20(143)-232325?labelColor=19191b" alt="Tachyon Lists"></a>
  <a href="https://t.me/tachyon_proxy"><img src="https://img.shields.io/badge/telegram-%40tachyon__proxy-232325?labelColor=19191b" alt="Telegram Channel"></a>
  <a href="./LICENSE"><img src="https://img.shields.io/github/license/Dushnilin/tachyon?color=232325&labelColor=19191b" alt="License"></a>
</p>

<p align="center">
  <sub><b>Русский</b> · <a href="README.en.md">English</a> · <a href="https://dushnilin.github.io/tachyon/">Сайт документации</a> · <a href="docs/ru/README.md">Markdown</a> · <a href="https://github.com/Dushnilin/tachyon-core">tachyon-core</a> · <a href="https://github.com/Dushnilin/tachyon-lists">tachyon-lists</a> · <a href="https://boosty.to/tachyon">Boosty</a></sub>
</p>

---

**Tachyon 2.0** — пакет оркестрации сетевого трафика, селективной маршрутизации и защищённого туннелирования для роутеров под управлением **OpenWrt** (`23.05`, `24.10`, `25.x`, `SNAPSHOT`, `nftables`) и **Entware** (Keenetic NDMS, Asuswrt-Merlin, Padavan, Generic Entware, `iptables` + `ipset`). Ветка `2.0` полностью переведена на единый стек **Pure Rust** (`zero-c-crypto`, без C/FFI-зависимостей и внешних интерпретаторов).

Единый управляющий демон `tachyon` (`/usr/bin/tachyon` на OpenWrt, `/opt/bin/tachyon` на Entware) объединяет веб-панель (`:1680/` + лаунчер в LuCI), конфигуратор маршрутизации и firewall, автономный Watchdog с подтверждением Last-Known-Good (`LKG`), подсистему самодиагностики **AI Doctor**, **Telegram-бота**, **HTTP REST Agent API** и **MCP-сервер** (12 инструментов и 6 ресурсов). Обработку сетевых соединений, DNS и пакетной десинхронизации (`Outbound Desync`) выполняет нативное ядро **[tachyon-core](https://github.com/Dushnilin/tachyon-core)** (~4.2 MiB RAM в простое) без сторонних прокси-движков и внешних демонов сегментации.

---

## Документация

Полное руководство пользователя и инженера для **Tachyon 2.0 (Full и Light)** со скриншотами веб-интерфейса доступно на сайте документации и в репозитории: **[Сайт документации (RU)](https://dushnilin.github.io/tachyon/)** · **[English Docs](https://dushnilin.github.io/tachyon/en/)** · **[Оглавление в GitHub](docs/ru/README.md)**.

<p align="center">
  <img src="./docs/images/ru/01-dashboard.webp" width="92%" alt="Веб-интерфейс Tachyon 2.0 — главный экран">
</p>

| Раздел | Описание |
|:---|:---|
| [00 — Редакции Full и Light](docs/ru/00-editions-full-vs-light.md) | Матрица модулей, требования к RAM/Flash, связка с `tachyon-core` и переключение без потери настроек |
| [01 — Установка и миграция с 1.x](docs/ru/01-installation.md) | Требования OpenWrt (`opkg` / `apk`) и Entware (Keenetic/Merlin/Padavan), флаги `install.sh` (`--light`) и `uninstall.sh`, импорт из 1.x |
| [02 — Быстрый старт](docs/ru/02-quickstart.md) | Вход в LuCI и `:1680/`, `Ctrl+K` и `Alt+P`, 18 тем, виджеты дашборда, мастер подключения и проверка маршрута |
| [03 — Исходящие источники и протоколы](docs/ru/03-outbounds-protocols.md) | Подписки через `tachyon-core`, ссылки, `amnezia_config` (`vpn://`), `AmneziaWG 2.0–3.1`, `WARP`, `FPTN`, `TewFai`, `CSQTT/WDTT`, `Tor`, `Tailscale` |
| [04 — Секции, условия, списки .trs и балансировщики](docs/ru/04-routing-sections-balancers.md) | Приоритет правил, `fail_policy`, `anycast_ip_overrides`, Selective TProxy, условия с `expression`, наборы `.trs`, 12 режимов балансировки |
| [05 — DNS, FakeIP, Hosts и AdGuard Home](docs/ru/05-dns-hosts-adguard.md) | DoH/DoT/DoQ/`tdns://` (cert pinning), Bootstrap/Fallback, FakeIP + NCSI, DNS Speed Test, компилятор `adguard_hosts` и статистика блокировок |
| [06 — Входящие серверы и Tailscale](docs/ru/06-inbound-servers-tailscale.md) | Поднятие серверов (`VLESS Reality`, `AWG`, `TewFai`, `WDTT` и др.), `Auto-configure`, QR/подписки `/sub/:token`, встроенный Tailscale |
| [Интерфейс — Дашборд и оболочка](docs/ru/ui-01-dashboard.md) | Меню (20 экранов), горячие клавиши (`Ctrl+K`, `Alt+P`), мастер подключения и все 8 виджетов + `Tailscale` |
| [Интерфейс — Маршруты](docs/ru/ui-02-routing.md) | Разбор вкладок `Секции`, `Узлы и подписки` (26 типов), `Условия` и `Балансировщики` (12 режимов) |
| [Интерфейс — Клиенты и серверы](docs/ru/ui-03-clients-servers.md) | `Семейные профили`, `Родительский контроль`, `Гостевой режим`, QoS и `Серверы Inbound` (23 протокола) |
| [Интерфейс — Аналитика](docs/ru/ui-04-analytics.md) | `Диагностика` (телеметрия, 17 проверок Doctor, 7 вкладок фаззера) и `Мониторинг сессий` |
| [Интерфейс — Настройки: сеть и сервисы](docs/ru/ui-05-settings-network.md) | `Дашборд и интерфейс`, `DNS и защита`, `Сеть и TUN` (eBPF/TUN/CAKE) и `Сервисы и порты` |
| [Интерфейс — Настройки: система и ИИ](docs/ru/ui-06-settings-system.md) | `Компоненты и ядро`, `Обновления списков`, `ИИ и Watchdog`, `Telegram-бот` и `Расширенные настройки` |
| [07 — Десинхронизация пакетов и фаззер](docs/ru/07-desync-fuzzer.md) | Нативный `desync` в `tachyon-core`, параметры фрагментации/фулинга, `Discord Desync`, `auto_tune`, 7 вкладок и 12 наборов фаззера |
| [08 — Устройства, родительский контроль, гостевой режим и QoS](docs/ru/08-devices-parental-guest-qos.md) | Реестр LAN-устройств, семейные профили, SafeSearch, блокировка DoH/DoT, расписания, гостевая изоляция, SQM (`fq_codel`/CAKE) и BBR |
| [09 — Мониторинг, диагностика и ИИ](docs/ru/09-monitoring-diagnostics-ai.md) | Живые сессии (`Активные`/`Закрытые`/`Заблокированные`), DNS Block Stats, `Switch History`, 17 проверок Doctor, Self-Heal и AI Doctor v4 |
| [10 — Telegram-бот и управление парком](docs/ru/10-telegram-bot.md) | Токен, `admin_ids`, Long-Polling, импорт в чате, тихие часы, `managed_routers` (до 64 роутеров), справочник команд |
| [11 — Обновления, каналы и системные настройки](docs/ru/11-updates-settings.md) | Каналы `auto`/`stable`/`beta` (`rc`), расписание автообновлений, `component_backup_enabled`, защита NAND-флеш, TProxy/TUN, IPv6 |
| [12 — Устранение неполадок и FAQ](docs/ru/12-troubleshooting-faq.md) | Карантин секций, диагностика DNS/утечек, откат `LKG`, диагностика Entware/Keenetic (PPE), экономия RAM/Flash, `support_bundle` |
| [13 — Справочник CLI и конфигурации](docs/ru/13-cli-and-config.md) | Подкоманды `tachyon`, переменные окружения, раскладка OpenWrt/Entware, схема `tachyon.yaml` и пути `tmpfs` |
| [14 — Agent REST API и MCP-сервер](docs/ru/14-api-and-mcp.md) | Авторизация, эндпоинты `/api/agent/v1/*` и `/api/*`, подключение по `stdio` и HTTP к 12 инструментам и 6 ресурсам MCP |
| [15 — Готовые сценарии](docs/ru/15-examples-scenarios.md) | Пошаговые конфигурации для Light-роутеров, Full-шлюзов, Entware, Outbound Desync и политик по устройствам |
| [16 — Справочник протоколов и форматов](docs/ru/16-protocols-reference.md) | Полная матрица протоколов `tachyon-core`, транспортов, шифров, наборов `.trs`/`.srs` и форматов подписок |

---

<p align="center">
  <img src="./assets/readme/section-quickstart.svg" width="100%" alt="01 — Быстрый старт и транзакционная установка (install.sh)">
</p>

<p align="center">
  <img src="./assets/readme/install_terminal.svg" width="100%" alt="Команда транзакционной установки Tachyon через install.sh">
</p>

Установка выполняется одной командой в SSH-сессии роутера через транзакционный скрипт `install.sh`:

```bash
wget -O /tmp/tachyon-setup.sh https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh && sh /tmp/tachyon-setup.sh
```

Для неинтерактивной установки сборок `2.0` (`--channel beta`), явного выбора платформы Entware или сухого прогона:

```bash
# Установка актуальной сборки 2.0 (beta / rc / stable) без вопросов:
sh /tmp/tachyon-setup.sh -y --channel beta

# Установка в Entware (Keenetic, Asuswrt-Merlin, Padavan):
sh /tmp/tachyon-setup.sh -y --platform entware --root /opt

# Предварительная проверка без внесения изменений на роутере:
sh /tmp/tachyon-setup.sh --dry-run --channel beta
```

| Параметр или механизм | Назначение и поведение |
|:---|:---|
| `--platform <auto\|openwrt\|entware>` | Выбор платформы: `auto` (по умолчанию), `openwrt` или `entware` (`--root <DIR>`, по умолчанию `/opt`) |
| `--channel <auto\|stable\|beta>` | Выбор канала релизов `2.0`: `auto` устанавливает стабильный `2.x` (или последний пре-релиз, если стабильный ещё не вышел); `--prerelease` эквивалентен `--channel beta` |
| `--tag <vX.Y.Z>` | Установка точного тега релиза (например, `v2.0.0-beta.1` или `v2.0.0`) |
| `--format <auto\|apk\|ipk>` | Выбор формата пакета: `apk` (OpenWrt 25+), `ipk` (OpenWrt 23.05–24.10) или архив `.tar.gz` на Entware |
| `--arch <arch>` | Явное переопределение архитектуры вместо автоопределения |
| `--proxy <URL>` / `--mirror <URL>` | Загрузка через HTTP/HTTPS/SOCKS5-прокси (`TACHYON_PROXY`) или пользовательское зеркало GitHub (`TACHYON_MIRROR`) |
| `--reinstall` / `--repair` | Повторная установка поверх существующей конфигурации, перезапуск служб и восстановление таблиц |
| `--skip-core` | Установка или обновление только пакета `tachyon` без загрузки бинарника `tachyon-core` |
| Контроль целостности (`sha256`) | Автоматическая сверка скачанного архива по файлу `SHA256SUMS` релиза перед установкой |
| Автоимпорт `1.x -> 2.0` | На OpenWrt сохраняет копию `/etc/config/tachyon` в `/etc/tachyon/backup-pre-2.0/tachyon.uci` и переносит настройки в `/etc/tachyon/tachyon.yaml` |

### Поддерживаемые архитектуры OpenWrt и Entware

Релизы ветки `2.0` собираются статически под 8 целевых платформ в форматах `.apk`, `.ipk` (OpenWrt) и `.tar.gz` (Entware):

| Архитектура (`--arch`) | Целевой triple Rust (`musl`) | Типичные устройства |
|:---|:---|:---|
| `x86_64` | `x86_64-unknown-linux-musl` | Мини-ПК, виртуальные машины, x86-шлюзы |
| `i386_pentium4` | `i686-unknown-linux-musl` | Устаревшие 32-битные шлюзы x86 |
| `aarch64` | `aarch64-unknown-linux-musl` | `aarch64_cortex-a53`, `cortex-a72`, Filogic 820/830, RPi 4/5, NanoPi R4S/R5S, Keenetic/Merlin ARM64 |
| `armv7` | `armv7-unknown-linux-musleabihf` | `arm_cortex-a7`, `cortex-a9`, `cortex-a15`, IPQ40xx, ARMv7 Entware |
| `armv6` | `arm-unknown-linux-musleabi` | Устройства `arm_arm1176jzf-s_vfp` (EABI soft-float) |
| `riscv64` | `riscv64gc-unknown-linux-musl` | Платы и роутеры архитектуры RISC-V 64 |
| `mipsel` | `mipsel-unknown-linux-musl` | MT7620 / MT7621 / MT7628 (`mipsel_24kc`, little-endian soft-float, Keenetic MIPS) |
| `mips` | `mips-unknown-linux-musl` | Atheros / Qualcomm `mips_24kc` (big-endian soft-float) |

> [!NOTE]
> Устройства `mips64` не поддерживаются нативным инструментарием сборки `tachyon 2.0`.

<details>
<summary><b>Резервные зеркала установки и параметры прокси</b></summary>

<br>

```bash
# Зеркало 1 (jsDelivr CDN: cdn / gcore / fastly):
wget -O /tmp/tachyon-setup.sh https://cdn.jsdelivr.net/gh/Dushnilin/tachyon@main/install.sh && sh /tmp/tachyon-setup.sh
wget -O /tmp/tachyon-setup.sh https://gcore.jsdelivr.net/gh/Dushnilin/tachyon@main/install.sh && sh /tmp/tachyon-setup.sh
wget -O /tmp/tachyon-setup.sh https://fastly.jsdelivr.net/gh/Dushnilin/tachyon@main/install.sh && sh /tmp/tachyon-setup.sh

# Зеркало 2 (gh-proxy.com / gh-proxy.org):
wget -O /tmp/tachyon-setup.sh https://gh-proxy.com/https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh && sh /tmp/tachyon-setup.sh
wget -O /tmp/tachyon-setup.sh https://gh-proxy.org/https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh && sh /tmp/tachyon-setup.sh

# Зеркало 3 (ghfast.top):
wget -O /tmp/tachyon-setup.sh https://ghfast.top/https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh && sh /tmp/tachyon-setup.sh

# Установка через внешний прокси или собственное зеркало:
sh /tmp/tachyon-setup.sh --proxy socks5h://192.168.1.10:10808
sh /tmp/tachyon-setup.sh --proxy http://192.168.1.10:8080 --mirror https://gh-proxy.org/
```

</details>

---

<p align="center">
  <img src="./assets/readme/section-architecture.svg" width="100%" alt="02 — Архитектура и конвейер обработки трафика">
</p>

<p align="center">
  <img src="./assets/readme/architecture.svg" width="100%" alt="Схема конвейера классификации и маршрутизации трафика Tachyon">
</p>

Tachyon 2.0 компилирует единую таблицу **nftables** (`table inet TachyonTable`) на OpenWrt или правила **`iptables` + `ipset`** на Entware вместе с Policy Routing (`ip rule` / `ip route` в таблице `100` с портом TProxy `:1602`, метками `0x20000000` для LAN и `0x10000000` для трафика роутера). Очереди `NFQUEUE` и дополнительные локальные прокси-демоны не используются — всю маршрутизацию и обработку соединений выполняет `tachyon-core`:

| Контур обработки | Механизм в ядре и демоне | Назначение |
|:---|:---|:---|
| **1. Direct WAN** | Прямой выход мимо TProxy (байпас-метка `0x40000000`, `0 ms overhead`; при включённом `selective_tproxy` прямой WAN-трафик не заходит в TProxy и сохраняет Flow Offloading ядра) | Банковские сервисы, государственные порталы, локальные CDN и доверенные подсети |
| **2. Встроенный Outbound Desync** | Интеграция в сетевом стеке `tachyon-core` (TCP/TLS/HTTP и UDP) | Адаптивная фрагментация и десинхронизация пакетов (`fake_disorder`, `fake_split`, `tlsrec`, `oob`, `multi_split`, `gt1`–`gt4`, `anycast_ip_overrides`, шаблон `Discord Desync`) без внешних демонов |
| **3. Прокси-протоколы L4/L7** | Клиенты и группы балансировки в `tachyon-core` | Селективное туннелирование по секциям, спискам `.trs`/`.srs`, подсетям и MAC через VLESS (Reality/XHTTP/Vision), VMess, Trojan, Shadowsocks 2022, Hysteria2, TUIC, AnyTLS, NaiveProxy, Mieru, Snell, ShadowTLS, MASQUE, TrustTunnel, TewFai, OpenConnect, Tor |
| **4. Сетевые туннели L3/UDP** | Встроенные клиенты `wireguard`, `awg`, `amnezia_config`, `warp`, `fptn`, `openvpn` | Подключение конфигураций AmneziaWG (`2.0–3.1`, `.conf`, `vpn://`, CPS-параметры `i1`–`i5`/`j1`–`j3`), WireGuard, Cloudflare WARP (`warp_proxy_section`) и FPTN (`fwmark 0x00300000`) |
| **5. Mesh и спецтранспорты** | `tailscale`, `csqtt` / `wdtt`, `socks5`, `http` | Сети Tailscale (`100.64.0.0/10` и MagicDNS `100.100.100.100`, маска байпаса `0x00340000`) и транспорты CSQTT / WDTT v3 |
| **6. Tachyon DNS** | `dnsmasq` -> `127.0.0.42#53` (или `:1053` redirect на Entware) + FakeIP (`198.18.0.0/15`, `2001:2::/48`) | Изолированное разрешение имён по DoH, DoT, DoQ и `tdns://` с cert pinning, NCSI-исключениями, резервным bootstrap DNS и защитой от подмены ответов |

---

<p align="center">
  <img src="./assets/readme/section-subsystems.svg" width="100%" alt="03 — Подсистемы и функциональные модули">
</p>

### 1. Единый стек Pure Rust (`tachyon` + `tachyon-core`)

* **Полный отказ от скриптовых и C-зависимостей**: бинарники собираются статически против `musl` (Zero-C-Crypto — без `openssl`, `ring`, `aws-lc` и `cc`), что исключает конфликты разделяемых библиотек при обновлении прошивки.
* **Низкое потребление ОЗУ**: `tachyon-core` потребляет около **4.2 MiB RAM** в простое и использует отображение в память (`mmap`) для скомпилированных списков `.trs`.
* **Защищённое применение конфигурации**: изменения проходят через 8-фазный движок транзакций, срез diff до 20 ревизий в `tmpfs`, резервный `fallback.json` и механизм Last-Known-Good (`LKG`).

---

### 2. Протоколы, подписки и балансировка секций

* **Широкий набор исходящих протоколов**: VLESS (Reality, XHTTP, Vision), VMess, Trojan, Shadowsocks (включая `2022-blake3-*`), Hysteria2, TUIC, AnyTLS, ShadowTLS, NaiveProxy, Mieru (`TCP`/`UDP`), Snell, MASQUE, TrustTunnel, TewFai, OpenConnect, Tor, OpenVPN, WireGuard, AmneziaWG (`2.0–3.1` `.conf`, `vpn://` через `amnezia_config` и параметры обфускации), Cloudflare WARP, FPTN, CSQTT / WDTT v3, Tailscale, `outbound_json`, SOCKS5 и HTTP.
* **Обработка подписок через `tachyon-core`**: загрузка по HTTP/HTTPS (с резервным обращением через DoH и через прокси-секцию), поддержка `happ://`, `v2raytun://`, `incy://`, кросс-подписочная дедупликация тегов, HWID, uTLS/fragmentation overrides и извлечение метаданных квот.
* **12 режимов балансировки**: `least_test` (`urltest`), `stability`, `sticky`, `least_load`, `weighted`, `passive`, `hedged`, `throughput`, `quota`, `round_robin`, `failover` и многоуровневый `priority` (плюс ручной `selector` на секции/дашборде).
* **Сценарии маршрутизации** *(полная версия `2.0.3+` / бета `v2.0.3-beta.8+`, ядро `>= 0.7.5`, рекомендуется `0.7.6`)*: автоматическое или 1-кликовое переключение правил, узлов, секций и стратегии (`split` <-> `full_tunnel` для режима белых списков) при срабатывании **WAN Failover** или OpenWrt **`mwan3`** (через хук `/etc/mwan3.user` и переключатель за `0 мс` без дублирования секций; поддерживается в **Full** и **Light**).
* **Встроенные генераторы ключей (`crypto_gen`)**: генерация профилей Cloudflare WARP (`tachyon generate_warp`), ключевых пар X25519 для VLESS Reality (`tachyon generate_reality_keypair`), ключей WireGuard/AmneziaWG (`tachyon generate_wg_keypair`) и TLS-ключей (`tachyon generate_tls_keypair`), а также эндпоинт `/api/crypto/keygen`.

---

### 3. Стек Tachyon DNS и подсистема Hosts

* **Пул FakeIP (`198.18.0.0/15` и `2001:2::/48`)**: мгновенный старт TCP/UDP-сессий без блокирующего ожидания внешнего DNS-запроса, с 13 встроенными NCSI/captive-исключениями.
* **Маршрутизация DNS через `tachyon-core`**: DoH, DoT, DoQ и `tdns://` (с certificate pinning `pin`/`cert_sha256`), разделение локальных зон (включая Tailscale MagicDNS `100.100.100.100`), согласование с AdGuard Home и Entware DNS (`redirect`/`override`).
* **Наборы правил `.trs` и компилятор `adguard_hosts`**: интеграция каталога `tachyon-lists` (143 категории), секции `action = 'hosts'` с 4-уровневой компиляцией правил AdGuard/Hosts в `.trs` (`TSRS v2`) и панелью статистики блокировок DNS.
* **Замер задержек DNS**: встроенные `tachyon dns_benchmark` и `dns_speed_test` (1–32 домена, до 24 серверов).

---

### 4. Встроенный Outbound Desync и Packet Fuzzer

* **Обработка внутри ядра (`"type": "desync"`)**: в отличие от схем с внешними процессами и очередями `NFQUEUE`, сегментация и модификация первых пакетов выполняются прямо в исходящем контуре `tachyon-core`.
* **Поддерживаемые техники**: режимы `fake_disorder`, `fake_split`, `tlsrec`, `disorder`, `split`, `multi_split`, `oob`, `hostfakesplit`, игровые UDP-пресеты `gt1`–`gt4` и шаблон `Discord Desync (TCP + UDP)`; настройка `split_pos` (`sni`, `midsld`, `1,sni`, `sni,endhost-1`), `anycast_ip_overrides`, `fooling` (`badseq`, `badsum`, `md5`, `timestamp`), `fake_ttl`, `fake_sni` / `sni_pool`, `wssize`, `seqovl`, `syndata`, `ipfrag` и UDP/QUIC (`udp_fake`, `udp_repeats`, `udp_fake_ttl`, `udplen`).
* **Фаззер стратегий (`fuzzer`)**: 7 вкладок (`Benchmark & Test`, `Path Inspector`, `Pattern Builder`, `My Strategies`, `AI Doctor RAG`, `History`, `L3 Scoreboard`), 4 режима поиска, 12 встроенных наборов тестов и матрица `ds_matrix_*` с запуском через `tachyon fuzzer_start`.

---

### 5. Самодиагностика AI Doctor, REST Agent API и MCP Server

<p align="center">
  <img src="./assets/readme/ai_doctor_showcase.svg" width="100%" alt="Подсистема диагностики AI Doctor, REST Agent API и MCP Server">
</p>

* **Локальная и LLM-диагностика (`src/diagnostics.rs`, `src/ai_doctor.rs`)**:
  * Локальный аудит по **17 проверкам** (`tachyon doctor` / `tachyon global_check` / `tachyon explain` / `tachyon route_explain`) с каузальным подавлением симптомов проверяет `tachyon-core`, firewall (`nftables`/`iptables`), Bootstrap DNS, объём ОЗУ, системные часы, кэш подписок, статус Entware/Keenetic PPE и конфликтный `Flow Offloading`.
  * Агентный AI Doctor v4 (3 протокола: `OpenAiCompat`, `Anthropic`, `Gemini`; 8 read-only инструментов) и локальный RAG (`tachyon ai_doctor` и `tachyon ai_doctor_last`).
* **Аварийное восстановление и трассировка**: `tachyon quick_fix restore_native_internet` мгновенно сбрасывает перехват и возвращает прямой доступ в WAN; `tachyon rollback` откатывает конфигурацию к снимку LKG; дампы `Blackbox` сохраняются в `tmpfs`.
* **HTTP REST Agent API (`/api/agent/v1/*`)**: встроенный HTTP-сервер с авторизацией по Bearer-токену / сессии / локальному IPC-токену, манифестом `/api/agent/v1/openapi.json` и псевдонимом `/cgi-bin/tachyon-agent/*`.
* **Model Context Protocol (`MCP`)**: 12 инструментов и 6 ресурсов (`tachyon://status`, `config-plan`, `doctor`, `health`, `anomalies`, `fixes-catalog`) по HTTP (`POST /api/agent/v1/mcp` и `POST /mcp`) и `stdio` (`tachyon mcp`).

<details>
<summary><b>Коды автоматического ремонта в <code>src/diagnostics.rs</code> (<code>tachyon quick_fix &lt;id&gt;</code>)</b></summary>

<br>

| Категория | Идентификаторы быстрого ремонта |
|:---|:---|
| **Служба и память** | `doctor_fix`, `restart_core` (псевд. `start_core`), `start_tachyon_core`, `hot_reload_core`, `start_watchdog`, `optimize_memory`, `trim_core_memory`, `upgrade_core`, `rollback_core_binary`, `capture_blackbox` |
| **Сетевой стек и DNS** | `heal_network_stack` (`rebuild_rules`, `reset_firewall`), `reconcile_nftables`, `reconcile_firewall`, `sync_flow_offload_guard`, `fix_bootstrap_dns`, `switch_to_doh`, `clear_dns_cache` (`restart_core_dns`), `flush_core_dns`, `restart_tachyon_core_dns`, `fix_dnsmasq`, `fix_resolv_symlink`, `fix_wan_interface` (`fix_gateway`, `restart_network`), `optimize_mtu`, `flush_conntrack`, `disable_flow_offloading`, `restore_native_internet` (`enable_safe_bypass`, `flush_nftables`) |
| **Конфигурация, пулы и система** | `fix_system_time`, `update_subscriptions` (`restart_providers`), `reset_outbound_pool` (`:<tag>`), `restore_primary_failover`, `enable_autostart`, `enable_default_desync`, `rollback_known_good` (`fix_uci_config`, `restore_lkg`) |

</details>

---

### 6. Интерактивный Telegram-бот управления

<p align="center">
  <img src="./assets/readme/telegram_bot_showcase.svg" width="100%" alt="Telegram-бот удалённого управления роутером">
</p>

* **Телеметрия и управление ядром**: `/status` (`/sysinfo`, `/core`), `/start_core`, `/stop_core`, `/restart` (`/reload`), `/trim_ram`, `/close_conns`, `/watchdog`.
* **Маршрутизация, серверы и парк роутеров**: `/sections` (`/sec`, `/rules`), `/fptn`, `/sources` (`/subs`, `/outbounds`), `/ping`, `/servers` (`/srv`), `/routers` (парк до 64 роутеров).
* **Сеть и устройства LAN**: `/devices`, `/wol`, `/parental`, `/guest`, `/schedules`.
* **Диагностика, трассировка и обслуживание**: `/doctor`, `/fix`, `/ai_doctor`, `/logs`, `/support`, `/trace`, `/dns`, `/leak`, `/failover`, `/fuzzer`, `/updates`, `/update_lists`, `/snapshots`, `/backup`, `/lkg`, `/rollback`.
* **Настройки бота и переключатели**: `/start`, `/menu`, `/help`, `/cancel`, `/toggles` (`/features`), `/bot_settings`, `/lang`, `/name`, `/quiet`, `/notify`.

---

### 7. Watchdog, LKG-откат и защита флеш-памяти

<p align="center">
  <img src="./assets/readme/watchdog_showcase.svg" width="100%" alt="Watchdog, верификация процессов и защита флеш-памяти">
</p>

* **Автономный Watchdog & Reconciler (`src/core_mgr.rs`)**: отслеживает живучесть `tachyon-core` и актуальность правил `nftables` / `iptables`, автоматически восстанавливая контур маршрутизации при сбоях.
* **Наблюдение Last-Known-Good (`LKG`)**: после применения правок запускает 180-секундное окно подтверждения; при потере связности автоматически откатывает состояние к проверенной конфигурации.
* **Защита NAND-памяти от износа (`write_file_if_changed`)**: перед записью конфигураций и списков выполняется сравнение байтов — идентичное содержимое на флеш-память не перезаписывается; `component_backup_enabled` по умолчанию отключён (`false`), а оперативные кэши, `blackbox/` и история diff хранятся в `tmpfs` (`/tmp`, `/var/run`).
* **Снимки и миграция**: именованные снимки конфигурации (`snapshot_save`, `snapshot_restore`, `snapshot_list`) и автоматический импорт секций `1.x` на OpenWrt (`import-legacy`).

---

### 8. Родительский контроль, квоты времени и Smart QoS

* **Профили устройств и расписания**: правила доступа по L2 MAC-адресу, 6 кнопок-категорий в UI, режим SafeSearch, блокировка стороннего DoH и расписания с переходом через полночь.
* **Суточные квоты и мгновенная пауза**: учёт использованных минут в сутки (`daily_quota_minutes`, `used_minutes_today`) и принудительная пауза доступа для выбранного устройства (`/api/profiles/quota` и команды бота `/parental`).
* **Приоритизация трафика (Smart QoS / DSCP)**: разметка DSCP в правилах секций и условий маршрутизации плюс управление дисциплинами очередей (`fq_codel` через `smart_queue`, CAKE при `sqm_upload_kbps > 0`, и `TCP BBR` по умолчанию).

---

### 9. Веб-интерфейс и интеграция с LuCI (TypeScript)

<p align="center">
  <img src="./assets/readme/luci_web_showcase.svg" width="100%" alt="Веб-интерфейс LuCI на TypeScript">
</p>

* **Единый интерфейс `:1680/` и лаунчер LuCI**: панель управления обслуживается самим бинарником `tachyon` на порту `1680` (путь `/`) и встраивается в меню OpenWrt LuCI (`Services -> Tachyon`).
* **Возможности интерфейса**: **18 встроенных тем** и редактор своих тем, **Command Palette (`Ctrl+K`)**, **Privacy Mode (`Alt+P`)**, история ревизий с 1-кликовым откатом, 8 настраиваемых виджетов дашборда, мастер подключения (Outbound & Inbound), редактор секций маршрутизации, интерактивный фаззер стратегий `desync`, менеджер обновлений компонентов (каналы `auto`/`stable`/`beta`) и настройка родительского контроля.

---

<p align="center">
  <img src="./assets/readme/section-cli.svg" width="100%" alt="04 — Справочник CLI, REST API и обслуживание">
</p>

<p align="center">
  <img src="./assets/readme/cli_showcase.svg" width="100%" alt="Контуры управления CLI, HTTP REST Agent API и Model Context Protocol">
</p>

```bash
# Управление службой и версией
tachyon --version                               # Версия бинарника и сборки
tachyon status                                  # Состояние демона, ядра и секций
tachyon start | stop | reload | restart         # Управление контуром и правилами
tachyon import-legacy                           # Импорт /etc/config/tachyon (1.x) в JSON

# Локальная и ИИ-диагностика, трассировка и откат
tachyon doctor [--fix]                          # Полная локальная диагностика (17 проверок)
tachyon diag [--raw]                            # Сводная диагностика состояния
tachyon global_check                            # Сводный отчёт здоровья (поддерживает флаг masked)
tachyon ai_doctor                               # Анализ состояния с участием LLM
tachyon ai_doctor_last                          # Вывод последнего сохранённого отчёта
tachyon quick_fix restore_native_internet       # Аварийный сброс перехвата и возврат прямого WAN
tachyon quick_fix clear_dns_cache               # Выполнение быстрого ремонта по идентификатору
tachyon rollback                                # Откат к последней рабочей конфигурации (LKG)
tachyon explain                                 # Пошаговое объяснение текущей схемы маршрутизации
tachyon route_explain <host_or_ip>              # Трассировка решения маршрутизации для домена/IP
tachyon config_plan                             # Просмотр плана компиляции конфигурации
tachyon compile_config | compile_nft | compile_iptables
tachyon reconcile-net                           # Синхронизация правил firewall и маршрутизации
tachyon support_bundle                          # Сбор архива диагностики с редактированием секретов

# Фаззер Outbound Desync и тестирование DNS
tachyon fuzzer_strategies                       # Список пресетов (24+) и матричных стратегий
tachyon fuzzer_start <suite>                    # Запуск фаззера стратегий
tachyon fuzzer_status | fuzzer_stop             # Статус и остановка фаззера
tachyon fuzzer_apply <strategy_id>              # Применение выбранной стратегии
tachyon fuzzer_history                          # История запусков фаззера
tachyon dns_benchmark | dns-selftest            # Бенчмарк DNS-резолверов и локальная самопроверка

# Снимки, списки, генераторы ключей и Telegram-бот
tachyon snapshot_list                           # Список сохранённых снимков
tachyon snapshot_save my_working_setup          # Сохранение именованного снимка
tachyon snapshot_restore <file_or_name>         # Восстановление конфигурации из снимка
tachyon list_update                             # Обновление правил .trs / .srs
tachyon subscription_update                     # Обновление провайдерских подписок
tachyon hosts_list_update                       # Обновление списков Hosts
tachyon generate_warp                           # Генерация профиля Cloudflare WARP / WireGuard
tachyon generate_reality_keypair                # Генерация ключей X25519 для VLESS Reality
tachyon generate_wg_keypair | generate_tls_keypair
tachyon telegram_status | telegram_diagnose | telegram_start | telegram_stop

# Интерфейсы для ИИ-агентов (MCP и HTTP REST Agent API :1680)
tachyon mcp                                     # Сервер Model Context Protocol (JSON-RPC 2.0 stdio)
curl http://192.168.1.1:1680/api/agent/v1/health
curl http://192.168.1.1:1680/api/agent/v1/openapi.json
```

### Чистое удаление (`uninstall.sh`)

Скрипт удаления останавливает службы, очищает правила `nftables` (`inet TachyonTable`) или `iptables`/`ipset`, удаляет Policy Routing таблицы `100` (`0x20000000` / legacy `0x04000000` / `0x10000000`), сбрасывает `tc qdisc`, очищает хуки Entware/Keenetic/Merlin, восстанавливает штатные настройки `dnsmasq` на OpenWrt и сохраняет резервную копию (на OpenWrt в `/etc/tachyon-backup-<timestamp>`, на Entware в `${ENTWARE_ROOT}/etc/tachyon/tachyon.yaml.backup-<timestamp>`):

```bash
wget -O /tmp/tachyon-uninstall.sh https://raw.githubusercontent.com/Dushnilin/tachyon/main/uninstall.sh && sh /tmp/tachyon-uninstall.sh
```

| Флаг | Действие |
|:---|:---|
| `-y`, `--yes` | Неинтерактивное удаление без запроса подтверждения |
| `--platform <auto\|openwrt\|entware>` | Явный выбор платформы удаления (`--root <DIR>` для Entware, по умолчанию `/opt`) |
| `-p`, `--purge` | Полное удаление пакета вместе с конфигурационными файлами, кэшем и резервными копиями |
| `--keep-binaries` | Сохранить установленный бинарный файл `tachyon-core` в системе |

<details>
<summary><b>Команды удаления через резервные зеркала</b></summary>

<br>

```bash
# Зеркало 1 (jsdelivr.net CDN):
wget -O /tmp/tachyon-uninstall.sh https://cdn.jsdelivr.net/gh/Dushnilin/tachyon@main/uninstall.sh && sh /tmp/tachyon-uninstall.sh

# Зеркало 2 (gh-proxy.com):
wget -O /tmp/tachyon-uninstall.sh https://gh-proxy.com/https://raw.githubusercontent.com/Dushnilin/tachyon/main/uninstall.sh && sh /tmp/tachyon-uninstall.sh
```

</details>

---

## Связанные проекты и благодарности

* **[tachyon-core](https://github.com/Dushnilin/tachyon-core)** — нативное прокси-ядро на чистом Rust (~4.2 MiB RAM в простое, Zero-C-Crypto, встроенный Outbound Desync).
* **[tachyon-lists](https://github.com/Dushnilin/tachyon-lists)** — автоматический компилятор и дедупликатор 143 категорий доменов и подсетей в форматах `.trs`, `.srs`, `.json` и `.lst`.
* **[FPTN (@fptn-project)](https://github.com/fptn-project/fptn)** — протокол и экосистема L3-туннелирования поверх WebSocket/TLS.

---

## Поддержать разработку

Если Tachyon помогает в работе, вы можете поддержать развитие проекта:

* **Boosty:** [boosty.to/tachyon](https://boosty.to/tachyon)
* **СБП (Ozon Банк):** [finance.ozon.ru/apps/sbp/ozonbankpay/019af2ed-d158-77a9-a698-2805a5e61be5](https://finance.ozon.ru/apps/sbp/ozonbankpay/019af2ed-d158-77a9-a698-2805a5e61be5)
* **Карты РФ и СБП (CloudTips):** [pay.cloudtips.ru/p/449c5ef9](https://pay.cloudtips.ru/p/449c5ef9)
* **Bitcoin (BTC):** `bc1q9ehdv7y9g948jejyflkq7xmau3tytgunxgh35h`
* **Ethereum (ETH / ERC-20):** `0x6CB7a4547eD62EF64990D5C6B5D9fdA58EB223E6`
* **TON:** `UQDPhLRjMz5KltDLACAT3YXXHDVEtIDOHky2i33ZIOtsMEoR`
* **Solana (SOL):** `3csTGaNeU9KjhCKHEKAU3XLS5UfVjEeBVhXihpsETZwh`

---

## Правовая информация и отказ от ответственности

**Отказ от ответственности:**

1. **Назначение программного обеспечения.** `Tachyon` является универсальным техническим средством маршрутизации сетевого трафика, балансировки нагрузки, диагностики сетевых соединений, обеспечения информационной безопасности и построения защищённых корпоративных и личных каналов связи (VPN) для маршрутизаторов OpenWrt и Entware.
2. **Соблюдение законодательства.** Программное обеспечение не создавалось, не предназначено и не распространяется для целей нарушения законодательства Российской Федерации (включая ФЗ № 149-ФЗ «Об информации, информационных технологиях и о защите информации») или законодательства любой иной юрисдикции, а равно для неправомерного получения доступа к информационным ресурсам, доступ к которым ограничен в соответствии с законом.
3. **Использование на собственный страх и риск.** Автор и правообладатель не предоставляют никаких прокси/VPN-серверов, узлов связи, подписок, ключей доступа или готовых списков маршрутизации. Программное обеспечение поставляется по принципу «КАК ЕСТЬ» (`AS IS`). Любая установка, настройка и эксплуатация программы осуществляются пользователем исключительно по собственной инициативе, на свой страх и риск и под свою полную единоличную ответственность. Правообладатель не несёт ответственности за действия пользователя, выбранные им конфигурации и любые последствия использования программного обеспечения.

<p align="center">
  <img src="./assets/readme/footer_tachyon.svg" width="100%" alt="Tachyon">
</p>
