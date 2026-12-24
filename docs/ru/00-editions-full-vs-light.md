# Редакции Tachyon: Full и Light

Начиная с ветки `2.0`, `tachyon` и ядро `tachyon-core` собираются в двух взаимозаменяемых редакциях — **Full** и **Light**. Обе используют один формат конфигурации `/etc/tachyon/tachyon.yaml` (`schema: tachyon/v1`; на Entware — `/opt/etc/tachyon/tachyon.yaml`, с автоматической миграцией legacy `tachyon.json`), одинаково работают с `nftables` / `iptables` и полностью поддерживают переключение туда и обратно без потери настроек.

![Сравнение архитектуры Tachyon Full и Tachyon Light](../assets/images/editions-architecture-ru.svg)

## В чём ключевая идея Light

**Tachyon Light** — это не урезанный прокси-клиент, а полноценный клиентский маршрутизатор с облегчённым бинарником и интерфейсом. В сборке Light на этапе компиляции (`--no-default-features --features light` в [Cargo.toml](https://github.com/Dushnilin/tachyon/blob/main/Cargo.toml)) отключаются серверные и сервисные подсистемы, которые требуют дополнительной памяти и места во Flash.

При этом весь **маршрутизирующий конвейер** в Light остаётся идентичным Full:

- Все секции маршрутизации (`Direct`, `Proxy`, `Desync`, `Block`, `Hosts`, цепочки и условия с `expression`).
- Все исходящие протоколы (`VLESS`, `VMess`, `Trojan`, `Shadowsocks 2022`, `Hysteria2`, `TUIC`, `AnyTLS`, `MASQUE`, `AmneziaWG 2.0–3.1`, `WireGuard`, `WARP`, `FPTN`, `TewFai`, `CSQTT/WDTT`, `Tailscale`, `Tor`).
- Подписки через `tachyon-core`, дедупликация узлов, генераторы ключей `crypto_gen` и все **12 режимов балансировки**.
- Tachyon DNS (`DoH`, `DoT`, `DoQ`, `tdns://` с cert pinning), FakeIP (`198.18.0.0/15`, `2001:2::/48`), NCSI-исключения и замер скорости DNS.
- Нативный **Outbound Desync** в `tachyon-core` (TCP/TLS/UDP, пресеты и `auto_tune`).
- Watchdog, 180-секундная защита **Last-Known-Good (LKG)**, именованные снимки конфигурации и **Эко-режим** (`nice 15` + Short-Circuit).

## Какую редакцию выбрать

| Характеристика роутера | Типовые модели | Рекомендация | Причина |
|---|---|---|---|
| **64–128 MiB RAM**, 16–32 MiB Flash | `MT7621` (`mipsel`), `IPQ40xx`, старые `armv7`, `armv6` | **Light** (`--light`) | Экономия места на `/overlay`, меньше статических модулей в панели LuCI, отсутствие фоновых воркеров Telegram/AdGuard/Fuzzer |
| **256 MiB RAM**, средний Flash | `Filogic 820`, начальные `aarch64`, Keenetic ARM | **Full** или **Light** | Если нужны только маршрутизация, DNS и Desync — Light оставит больший запас ОЗУ под крупные `.trs`-списки; если нужен бот, сервер или профили — Full |
| **512+ MiB RAM**, большой Flash / USB / NVMe | `Filogic 830` (`MT7986`), `x86_64`, NanoPi R4S/R5S, Keenetic Ultra/Peak | **Full** (по умолчанию) | Достаточно ресурсов для входящих VPN-серверов, AI Doctor, Blackbox, Фаззера и парка роутеров |

!!! tip "Совет для роутеров с 64–128 MiB RAM"
    На устройствах с небольшим объёмом ОЗУ сочетайте **Tachyon Light** с **Эко-режимом**, бинарными списками `.trs` (`mmap` вместо тяжёлого JSON) и приоритетом шифра `ChaCha20-Poly1305` (если у процессора нет аппаратного AES).

## Полная матрица модулей (Full vs Light)

Нажмите на фильтр, чтобы оставить только модули общей базы или функции, доступные исключительно в **Full**:

<div class="ty-seg" data-ty-filter-target="ty-editions-matrix">
  <button type="button" data-filter="all" aria-pressed="true">Все функции</button>
  <button type="button" data-filter="both" aria-pressed="false">База (Light + Full)</button>
  <button type="button" data-filter="full" aria-pressed="false">Только Full (14 фич)</button>
</div>

<table id="ty-editions-matrix">
  <thead>
    <tr>
      <th>Подсистема / Cargo-фича</th>
      <th>Full</th>
      <th>Light</th>
      <th>Поведение в редакции Light</th>
    </tr>
  </thead>
  <tbody>
    <tr data-edition="both">
      <td><strong>Секции, условия, списки <code>.trs</code></strong></td>
      <td><span class="ty-badge" data-kind="both">Да</span></td>
      <td><span class="ty-badge" data-kind="both">Да</span></td>
      <td>Полный функциональный паритет: приоритет секций, Selective TProxy, <code>fail_policy</code>, <code>expression</code></td>
    </tr>
    <tr data-edition="both">
      <td><strong>Исходящие протоколы и подписки</strong></td>
      <td><span class="ty-badge" data-kind="both">Да</span></td>
      <td><span class="ty-badge" data-kind="both">Да</span></td>
      <td>Все клиентские протоколы, <code>vpn://</code>, <code>amnezia_config</code>, 12 режимов балансировки</td>
    </tr>
    <tr data-edition="both">
      <td><strong>Tachyon DNS, FakeIP, DNS Speed Test</strong></td>
      <td><span class="ty-badge" data-kind="both">Да</span></td>
      <td><span class="ty-badge" data-kind="both">Да</span></td>
      <td>Полный стек DoH/DoT/DoQ/<code>tdns://</code>, FakeIP и NCSI-исключения</td>
    </tr>
    <tr data-edition="both">
      <td><strong>Нативный Outbound Desync</strong></td>
      <td><span class="ty-badge" data-kind="both">Да</span></td>
      <td><span class="ty-badge" data-kind="both">Да</span></td>
      <td>Фрагментация и адаптивный режим <code>auto_tune</code> внутри <code>tachyon-core</code></td>
    </tr>
    <tr data-edition="both">
      <td><strong>Watchdog, LKG, Doctor (базовый), QoS</strong></td>
      <td><span class="ty-badge" data-kind="both">Да</span></td>
      <td><span class="ty-badge" data-kind="both">Да</span></td>
      <td><code>tachyon doctor</code>, <code>explain</code>, <code>route_explain</code>, SQM/BBR, LKG-откат и снимки</td>
    </tr>
    <tr data-edition="both">
      <td><strong>Реестр устройств и Wake-on-LAN</strong></td>
      <td><span class="ty-badge" data-kind="both">Да</span></td>
      <td><span class="ty-badge" data-kind="both">Да</span></td>
      <td>Обнаружение LAN-клиентов и отправка WoL-пакетов</td>
    </tr>
    <tr data-edition="full">
      <td><code>server-inbounds</code> — Входящие серверы</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td>Вкладки и API серверов скрыты; созданные ранее серверы сохраняются в <code>tachyon.yaml</code> и не запускаются</td>
    </tr>
    <tr data-edition="full">
      <td><code>tg-bot</code> — Telegram-бот и парк (до 64)</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td>Long-polling и воркер уведомлений отключены; токен и <code>managed_routers</code> сохраняются</td>
    </tr>
    <tr data-edition="full">
      <td><code>ai-doctor</code> — AI Doctor v4 и Blackbox</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td>LLM-диагностика, RAG и кольцевые дампы Blackbox исключены из бинарника</td>
    </tr>
    <tr data-edition="full">
      <td><code>mcp</code> — Model Context Protocol</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td><code>tachyon mcp</code> и HTTP <code>/api/agent/v1/mcp</code> возвращают отказ <code>requires tachyon full edition</code></td>
    </tr>
    <tr data-edition="full">
      <td><code>parental</code> — Профили, расписания, гости</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td>Представление <code>parental.ts</code> не входит в <code>luci-app-tachyon-light</code>; профили сохраняются</td>
    </tr>
    <tr data-edition="full">
      <td><code>adguard-hosts</code> — Компилятор Hosts/AdGuard</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td>Обновление внешних AdGuard/Hosts-листов и компиляция в <code>TSRS v2</code> недоступны</td>
    </tr>
    <tr data-edition="full">
      <td><code>fuzzer</code> — Фаззер стратегий Desync</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td>5 вкладок интерактивного фаззера отключены (ручные и адаптивные пресеты <code>desync</code> работают)</td>
    </tr>
    <tr data-edition="full">
      <td><code>smart-detect</code> — Автоопределение доменов</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td>API анализа и авто-добавления доменов отключено</td>
    </tr>
    <tr data-edition="full">
      <td><code>switch-history</code> — Журнал переключений</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td>Кольцевой журнал событий балансировщиков <code>Switch History</code> отключён</td>
    </tr>
    <tr data-edition="full">
      <td><code>config-history</code> — Diff-история конфига</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td>20-шаговая история diff в <code>tmpfs</code> отключена (снимки и LKG-откат продолжают работать)</td>
    </tr>
    <tr data-edition="full">
      <td><code>monitoring-full</code> — Расширенный мониторинг</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td>Расширенные витрины трафика и аномалий отключены ради экономии ОЗУ</td>
    </tr>
    <tr data-edition="full">
      <td><code>warp-auto</code> — Автоподбор Cloudflare WARP</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td>Фоновое сканирование эндпоинтов и управление слотами отключены; ручной <code>warp</code> и <code>awg</code> доступны</td>
    </tr>
    <tr data-edition="full">
      <td><code>stream</code> — Стример <code>tachyon-stream</code></td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td>Встроенный BitTorrent/DLNA-стример исключён из сборки для экономии RAM и Flash</td>
    </tr>
    <tr data-edition="full">
      <td><code>tv-skip</code> — Помощник Tachyon TV</td>
      <td><span class="ty-badge" data-kind="full">Full</span></td>
      <td><span class="ty-badge" data-kind="light">Нет</span></td>
      <td>Модуль автопропуска SponsorBlock на Smart TV исключён из сборки Light</td>
    </tr>
  </tbody>
</table>

> [!NOTE]
> Режим **Selective eBPF (`proxy_mode = "ebpf"`)**, нативный клиент **Amnezia Premium** и **привязка роутера через Telegram / DPoP (`device_enroll`)** опираются на базовый клиентский стек и доступны согласно требованиям ядра ОС и окружения.

## Рекомендуемые профили по объёму ОЗУ роутера

Используйте следующую матрицу при выборе редакции и лимитов памяти (особенно на устройствах со 128–256 МиБ ОЗУ):

| Профиль ОЗУ | Редакция (`tachyon` + `core`) | `memory_limit_mb` | Бюджет `tmpfs` (`/tmp`) | Списки правил | `warp_auto_resource_tier` | `tachyon-stream` | Секции и узлы |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **128 МиБ** (MT7621 / ARM бюджетный) | **Light** (`tachyon-light` + `tachyon-core-light`) | `55` | `8–12 МиБ` (компактный кэш DNS/списков) | Только `.trs`, 1–3 базовых списка | `lightweight` (минимум пробинга) | Отключён (или внешний USB swap только при нужде) | `1–2` секции, до `30` узлов, без тяжёлых балансировщиков |
| **256 МиБ** (AX3000 / MT7981 / IPQ50xx) | **Light** (рекомендуется) или **Full** с отключением лишних служб | `128` | `32–48 МиБ` | `.trs` по умолчанию | `standard` | По запросу (при достаточном `/tmp`) | `2–6` секций, до `150` узлов, `URLTest` допустим |
| **512 МиБ+** (Flint 2 / NanoPi / x86_64) | **Full** | `256`–`512` (или `0` без жёсткого потолка) | `64+ МиБ` | `.trs` + AdGuard/Hosts-листы (`TSRS v2`) | `full` | Включён (встроенный стриминг) | `6+` секций, любые балансировщики и серверные инбаунды |

> [!NOTE]
> В профилях **128 МиБ** и **256 МиБ** выбирайте формат `.trs` (включён по умолчанию): двоичные rule-set таблицы расходуют существенно меньше памяти, чем текстовые списки доменов, а размер `cache_path` в `/tmp` держите в пределах выделенного лимита `tmpfs`.

## Как устроены ядро `tachyon-core` и фронтенд Light

1. **Ядро `tachyon-core`**:
   - В редакции `full` собирается с фичами `clash-api`, `router-inbounds`, `server-inbounds` и `core-tls/server`.
   - В редакции `light` включает `clash-api` и `router-inbounds`, но исключает серверные слушатели (`server-inbounds`) и серверный TLS-стек (`core-tls/server`).
   - Если в конфиге включены входящие серверы, а запущено ядро `tachyon-core` редакции `light`, диагностика выдаёт предупреждение `core_edition_mismatch` с предложением установить согласованную редакцию ядра.
2. **Веб-интерфейс (`luci-app-tachyon-light`)**:
   - Скрипт сборки `fe-app-tachyon/build-views.js` при `TACHYON_EDITION=light` исключает модули представлений `server.ts` и `parental.ts` и вырезает блоки `@tachyon-full-only`, чтобы браузер не запрашивал отсутствующие модули.
   - Бэкенд при обращении к отключённым в Light API-методам возвращает корректный JSON-ответ с кодом ошибки `"Feature requires tachyon full edition"` и текущим значением `"edition": "light"`.

## Установка Tachyon Light с нуля

Для чистой установки **Light** на OpenWrt или Entware достаточно добавить флаг `--light` (или `--edition light`):

=== "OpenWrt"

    ```sh
    sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --light
    ```

=== "Entware (Keenetic / Merlin / Padavan)"

    ```sh
    sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --platform entware --root /opt --light
    ```

Если архив `tachyon-core` для редакции `light` в конкретном теге недоступен, установщик автоматически откатится на совместимый бинарник `tachyon-core` редакции `full` с предупреждением в лог `/tmp/tachyon-install.log`.

## Переключение между Full и Light на работающем роутере

Переход с **Full** на **Light** и обратно полностью обратим. Все настройки серверной части, Telegram-бота, профилей, расписаний и гостевого режима **не удаляются** из `tachyon.yaml` — при возврате на Full они автоматически возвращаются в строй.

### Через CLI (`tachyon edition`)

Проверить текущую редакцию демона, ядра и активные возможности:

```sh
tachyon edition status
```

Пример ответа:

```json
{
  "tachyon_edition": "full",
  "core_edition": "full",
  "preferred_edition": "full",
  "preferred_core_edition": "full",
  "capabilities": {
    "edition": "full",
    "server_inbounds": true,
    "tg_bot": true,
    "ai_doctor": true,
    "mcp": true,
    "parental": true,
    "adguard_hosts": true,
    "fuzzer": true,
    "smart_detect": true,
    "switch_history": true,
    "config_history": true,
    "monitoring_full": true
  }
}
```

Переключить редакцию вместе с ядром `tachyon-core` (рекомендуется флаг `--with-core`, чтобы редакции не расходились):

```sh
# Переход на облегчённую сборку Light (панель + ядро):
tachyon edition switch light --with-core

# Возврат на полную сборку Full (панель + ядро):
tachyon edition switch full --with-core
```

### Через веб-интерфейс и REST API

1. Перед переключением вызывается проверка `edition_preflight` (`POST /ubus` → `edition_preflight` или HTTP API), которая возвращает:
   - `preserved_full_config` — точное количество серверов, профилей, расписаний, списков hosts и статус Telegram-бота, которые будут сохранены в конфигурации;
   - `warnings` — предупреждения о том, какие активные функции (например, запущенные серверы) перестанут работать в `light` или потребуют переключения `tachyon-core` в `full`.
2. В разделе **Настройки → Обновления и компоненты** можно выбрать целевую редакцию, посмотреть preflight-сводку и запустить переключение в один клик.

## Сборка собственной редакции из исходников

В файле [Cargo.toml](https://github.com/Dushnilin/tachyon/blob/main/Cargo.toml) каждая из 14 функций оформлена как независимая Cargo-фича. Можно собрать гибридный бинарник — например, `light` плюс `tg-bot` и `fuzzer`, без `server-inbounds` и `ai-doctor`:

```sh
# Штатная сборка Full и Light (пакеты + фронтенд):
bash build.sh 2.0.0

# Только Light через переменную окружения:
TACHYON_EDITIONS=light bash build.sh 2.0.0

# Выборочная сборка Rust-бинарника:
cargo build --release --no-default-features --features "light,tg-bot,fuzzer"
```
