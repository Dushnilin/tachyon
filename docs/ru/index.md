# Tachyon 2.0

<div class="ty-hero" markdown="1">
![Tachyon 2.0 — оркестратор маршрутизации для OpenWrt и Entware в редакциях Full и Light](../assets/images/hero-docs-ru.svg)
</div>

<p class="ty-lead">
Управляющий демон и веб-панель на <strong>Pure Rust</strong> для маршрутизаторов <strong>OpenWrt</strong> (<code>nftables</code>) и <strong>Entware</strong> (Keenetic, Asuswrt-Merlin, Padavan, <code>iptables</code> + <code>ipset</code>). Поставляется в двух редакциях — <strong>Full</strong> и <strong>Light</strong> — поверх штатного ядра маршрутизации <code>tachyon-core</code> (~4.2 MiB RAM в простое).
</p>

## Установка одной командой

=== "Full · OpenWrt"

    ```sh
    sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y
    ```

=== "Light · OpenWrt"

    ```sh
    sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --light
    ```

=== "Entware (Full / Light)"

    ```sh
    # Полная редакция на Keenetic / Merlin / Padavan:
    sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --platform entware --root /opt

    # Облегчённая редакция Light на Entware:
    sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --platform entware --root /opt --light
    ```

<div class="ty-builder" data-ty-builder>
  <div class="ty-builder-controls">
    <div class="ty-builder-group">
      <span class="ty-builder-label">Платформа</span>
      <div class="ty-seg">
        <button type="button" data-opt="platform" data-val="openwrt" aria-pressed="true">OpenWrt</button>
        <button type="button" data-opt="platform" data-val="entware" aria-pressed="false">Entware</button>
      </div>
    </div>
    <div class="ty-builder-group">
      <span class="ty-builder-label">Редакция</span>
      <div class="ty-seg">
        <button type="button" data-opt="edition" data-val="full" aria-pressed="true">Full</button>
        <button type="button" data-opt="edition" data-val="light" aria-pressed="false">Light</button>
      </div>
    </div>
    <div class="ty-builder-group">
      <span class="ty-builder-label">Канал</span>
      <div class="ty-seg">
        <button type="button" data-opt="channel" data-val="auto" aria-pressed="true">auto</button>
        <button type="button" data-opt="channel" data-val="stable" aria-pressed="false">stable</button>
        <button type="button" data-opt="channel" data-val="beta" aria-pressed="false">beta / rc</button>
      </div>
    </div>
  </div>
  <div class="ty-builder-cmd-wrap">
    <code class="ty-builder-cmd" data-ty-cmd></code>
    <button type="button" class="ty-copy-btn" data-ty-copy data-copied-label="Скопировано">Копировать</button>
  </div>
</div>

<p class="ty-install-meta">
OpenWrt 23.05 / 24.10 / 25.x (<code>ipk</code> и <code>apk</code>) и Entware (<code>.tar.gz</code>); 8 статических <code>musl</code>-архитектур: <code>x86_64</code>, <code>i386_pentium4</code>, <code>aarch64</code>, <code>armv7</code>, <code>armv6</code>, <code>riscv64</code>, <code>mipsel</code>, <code>mips</code>. Веб-интерфейс после установки: <code>http://&lt;LAN_IP&gt;:1680/</code> и меню LuCI.
<a href="01-installation/">Подробные требования и флаги install.sh</a>.
</p>

## Документация

<div class="ty-grid" markdown="1">
<div class="ty-card" markdown="1">
<h3>Начало</h3>

- [Редакции Full и Light](00-editions-full-vs-light.md)<span>Сравнение модулей, требования к RAM/Flash и переключение без потери конфига</span>
- [Установка и миграция](01-installation.md)<span>OpenWrt, Entware, ключи install.sh, перенос 1.x → 2.0, каналы релизов</span>
- [Быстрый старт](02-quickstart.md)<span>Панель :1680 и LuCI, мастер подключения, горячие клавиши, Эко-режим</span>
- [Готовые сценарии](15-examples-scenarios.md)<span>Пошаговые конфигурации для Light-роутеров, Full-шлюзов, Entware и Desync</span>
</div>

<div class="ty-card" markdown="1">
<h3>Маршрутизация и сеть</h3>

- [Исходящие источники](03-outbounds-protocols.md)<span>Подписки, Share-URI, AmneziaWG 2.0–3.1, WARP, FPTN, TewFai, Tor, Tailscale</span>
- [Секции, .trs и балансировщики](04-routing-sections-balancers.md)<span>Приоритет правил, Selective TProxy, булевы условия, списки .trs, 12 балансировщиков</span>
- [DNS, FakeIP и AdGuard](05-dns-hosts-adguard.md)<span>DoH/DoT/DoQ/tdns:// с pinning, FakeIP + NCSI, DNS Speed Test, компилятор hosts</span>
- [Десинхронизация и фаззер](07-desync-fuzzer.md)<span>Нативный Outbound Desync в ядре, автоподстройка и фаззер стратегий</span>
</div>

<div class="ty-card" markdown="1">
<h3>Интерфейс (по вкладкам)</h3>

- [Дашборд и оболочка](ui-01-dashboard.md)<span>Меню, горячие клавиши, мастер подключения и все 8 виджетов</span>
- [Маршруты](ui-02-routing.md)<span>Секции, 26 типов источников, условия и 12 режимов балансировки</span>
- [Клиенты и серверы](ui-03-clients-servers.md)<span>Профили, расписания, гости, QoS и 23 протокола серверов</span>
- [Аналитика](ui-04-analytics.md)<span>Телеметрия, 17 проверок Doctor, фаззер (7 вкладок) и мониторинг</span>
- [Настройки: сеть и сервисы](ui-05-settings-network.md)<span>Интерфейс, DNS, eBPF/TUN, CAKE, Stream, TV и Smart Detect</span>
- [Настройки: система и ИИ](ui-06-settings-system.md)<span>Обновления, Safe Update, Watchdog/Self-Heal, Telegram и Recovery</span>
</div>

<div class="ty-card" markdown="1">
<h3>Сервисы и управление</h3>

- [Входящие серверы и Tailscale](06-inbound-servers-tailscale.md)<span>Поднятие серверов VLESS Reality, AWG, TewFai, WDTT, QR/подписки, mesh</span>
- [Устройства, профили и QoS](08-devices-parental-guest-qos.md)<span>Реестр LAN, семейные профили, SafeSearch, гостевой режим, SQM CAKE и BBR</span>
- [Мониторинг и AI Doctor](09-monitoring-diagnostics-ai.md)<span>Живые сессии, 17 проверок Doctor, Self-Heal, Blackbox и AI Doctor v4</span>
- [Telegram-бот и парк роутеров](10-telegram-bot.md)<span>Удалённое управление, команды, привязка DPoP и парк до 64 роутеров</span>
- [Обновления и система](11-updates-settings.md)<span>Каналы beta/rc/stable, Safe Update, защита NAND, eBPF/TUN/TProxy, IPv6</span>
</div>

<div class="ty-card" markdown="1">
<h3>Справочник</h3>

- [Протоколы и форматы](16-protocols-reference.md)<span>Полная таблица протоколов, транспортов, шифров и наборов правил .trs/.srs</span>
- [CLI и конфигурация](13-cli-and-config.md)<span>Подкоманды tachyon, пути OpenWrt/Entware, схема tachyon.yaml, tmpfs</span>
- [Agent REST API и MCP](14-api-and-mcp.md)<span>Авторизация, OpenAPI /api/agent/v1/*, 12 инструментов и 6 ресурсов MCP</span>
- [Устранение неполадок и FAQ](12-troubleshooting-faq.md)<span>Карантин секций, откат LKG, Keenetic PPE, eBPF и Recovery Bundle</span>
</div>
</div>

## Сравнение редакций: Full и Light

| Параметр | **Tachyon Full** | **Tachyon Light** |
|---|---|---|
| **Назначение** | Основной шлюз, хостинг VPN-серверов, парк роутеров, семейный контроль и диагностика | Компактный клиентский роутер для маршрутизации, Tachyon DNS и пакетной десинхронизации |
| **Рекомендуемое ОЗУ (RAM)** | `256–512+ MiB` | `64–128 MiB` |
| **Свободно на Flash** | `25–40 MiB` | от `15–25 MiB` |
| **Клиентская маршрутизация и .trs** | Да (все типы секций, условия, `mmap` `.trs`) | Да (полный паритет без ограничений) |
| **Исходящие протоколы и подписки** | Да (VLESS, AWG, WARP, FPTN, HY2, TUIC и др.) | Да (полный паритет) |
| **12 режимов балансировки** | Да (`least_test`, `stability`, `priority` и др.) | Да (полный паритет) |
| **Tachyon DNS, FakeIP, DoH/DoT/DoQ** | Да | Да (кроме компилятора `adguard_hosts`) |
| **Нативный Outbound Desync** | Да (`tachyon-core` + автоподстройка) | Да (`tachyon-core` + автоподстройка) |
| **Эко-режим, Watchdog и LKG** | Да | Да |
| **Входящие серверы (`server-inbounds`)** | Да (`VLESS Reality`, `AWG`, `TewFai`, `WDTT` и др.) | Нет (настройки в JSON сохраняются) |
| **AI Doctor, Blackbox и Фаззер** | Да | Нет (базовый `tachyon doctor` и `explain` остаются) |
| **Telegram-бот, Профили, Гости, MCP** | Да | Нет (данные в `tachyon.yaml` не удаляются) |
| **Переключение на живом роутере** | `tachyon edition switch light --with-core` | `tachyon edition switch full --with-core` |

Подробная матрица всех 14 модулей, отличия бинарников `tachyon` и `tachyon-core` и префлайт переключения — в разделе [Редакции Full и Light](00-editions-full-vs-light.md).

## Архитектурные гарантии

- **Zero-C-Crypto и статическая линковка `musl`**: бинарники `tachyon` и `tachyon-core` не зависят от внешних разделяемых библиотек (`openssl`, `libgcc`, скриптов `ucode`/Lua) и не ломаются при обновлении прошивки.
- **Защита NAND/NOR флеш-памяти**: все записи на постоянный носитель проходят проверку совпадения байтов (`write_file_if_changed`); телеметрия, кэш секций, логи ядра и дампы живут строго в `tmpfs` (`/var/run/tachyon/` и `/tmp/`).
- **Last-Known-Good (LKG) и карантин секций**: после применения конфигурации запускается 180-секундное окно подтверждения; ошибка в одной секции изолируется, не роняя весь интернет.
- **Нативный формат `.trs` по умолчанию**: бинарные списки правил из `tachyon-lists` отображаются в память через `mmap` практически без расхода heap; сторонние `.srs` поддерживаются как резервный вариант.
