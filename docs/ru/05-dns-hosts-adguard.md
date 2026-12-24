# DNS, FakeIP, Hosts и AdGuard Home

[English](../en/05-dns-hosts-adguard.md) | [К оглавлению](README.md)

Надёжное разрешение имён без утечек и лишних задержек критично для маршрутизации на уровне доменных имён. В `Настройки -> DNS и защита` задаются параметры DNS-резолвера, шифрованных транспортов и встроенной подсистемы `FakeIP`.

![Настройки DNS и защиты в веб-интерфейсе](../images/ru/08-dns-settings.webp)

## Типы DNS-транспортов и Upstream-режимы

Поддерживаемые протоколы и URL-схемы исходящих DNS-серверов:

- **DoH (`doh` / `https://`)**: DNS через HTTPS (`https://dns.google/dns-query`, `https://1.1.1.1/dns-query`, корпоративные DoH-узлы).
- **DoT (`dot` / `tls://`)**: DNS поверх TLS (порт `853`).
- **DoQ (`doq` / `quic://`)**: DNS поверх QUIC (в `Настройки -> Расширенные` доступна опция `dns_doq_ech`).
- **`tdns://`**: собственный шифрованный транспорт `tdns://<16-hex key_id>:<43-char base64url psk>@<host>[:port][/path]?...` с поддержкой параметров `mode=h2`, `codec=json|bin`, `sni`, `fp`/`fingerprint`, `pad` (до 4096), `batch`/`batch_ms` (до 50), **`pin`/`cert_sha256`** (certificate pinning по 64 hex-символам) и `insecure`. В диагностике секреты `tdns://` автоматически маскируются (`tdns://*******`).
- **UDP (`udp`)**: классический незашифрованный DNS для локальных резолверов или доверенных маршрутов. Схемы `h3://` и `tcp://` принимаются валидатором на входе, но при компиляции `tachyon-core` транслируются в базовый тип (`dns_type` / `udp`); формат `sdns://` (DNS Stamp) не поддерживается.

Для отказоустойчивости и маршрутизации DNS настраиваются:
- **`DNS-серверы` (`dns_servers`) и режим Upstream (`dns_upstream_mode`)**: *Последовательный* или *Параллельный*, причём при наличии шифрованного основного сервера (`has_encrypted_primary`) plain UDP-резервы не допускаются в группу `dns-remote` (таймаут группы `8s`, `error_ttl: 30s`).
- **Ввод произвольных адресов**: выпадающие списки DNS поддерживают поиск и прямой ввод пользовательских URL/IP.
- **`Bootstrap DNS` (`bootstrap_dns_servers`)**: прямые IPv4/IPv6 адреса для первоначального разрешения имён DoH/DoT-серверов (таймаут группы `3s`), плюс опции `fallback_wan_main` и `fallback_wan_bootstrap`.
- **`Fallback DNS` (`dns_fallback_servers`)**, **`dns_strategy`** (`prefer_ipv4`, `prefer_ipv6`, `ipv4_only`, `ipv6_only`), **`dns_rewrite_ttl`** (по умолчанию `60`), и параметры healthcheck (`dns_check_interval` `30s`, `dns_recovery_check_interval` `60s`, `dns_check_timeout`, `dns_failure_threshold`, `dns_recovery_threshold`).
- **Маршрутизация DNS через секцию**: глобальный `dns_detour_enabled` / `dns_detour_section`, индивидуальный `routed_dns_enabled` / `routed_dns_servers` на секции, а также выделенные секции с действием `dns`.

## Кэширование и FakeIP

- **Локальный кэш DNS (`dns_local_cache`)** и **Turbo-кэш (`dns_turbo_cache`)**: хранят ответы в оперативной памяти (на Entware `dns_local_cache` и `dns_cache_size` скрыты в UI; при включённом `fakeip_enabled` кэш `dnsmasq` на OpenWrt отключается автоматически).
- **FakeIP (`fakeip_enabled`)**: `tachyon-core` выдаёт виртуальные адреса из настраиваемых диапазонов `fakeip_inet4_range` (`198.18.0.0/15`) и `fakeip_inet6_range` (`2001:2::/48`) с автоматической проверкой пересечений с подсетями TUN.
- **Дополнительные механизмы кэша и защиты**: оптимистичный кэш (`dns_optimistic` / `dns_optimistic_timeout` `24h`), выдача устаревшего ответа при сбое upstream (`dns_serve_stale` / `7d`), сохранение RDRC (`store_rdrc`), выбор быстрейшего IP (`dns_fastest_ip` / `200` мс), удаление SVCB/HTTPS подсказок (`dns_strip_svcb_hints`), фильтр подменённых ответов (`dns_response_guard`). Полный перечень опций вкладки см. в [Настройки -> DNS и защита](ui-05-settings-network.md#настройки---dns-и-защита-settingsdns).
- **Исключения FakeIP**: помимо пользовательских доменов и подсетей, встроены **13 системных NCSI / Captive Portal исключений** (`dns.msftncsi.com`, `www.msftconnecttest.com`, `captive.apple.com`, `connectivitycheck.gstatic.com`, `detectportal.firefox.com` и др.), которые всегда разрешаются в реальные IP.
- **Перехват сторонних DNS (`dns_intercept_all` и `block_doh`)**: в `Настройки -> Сервисы` опция `dns_intercept_all` имеет 3 режима (`auto` по умолчанию, `1`, `0`) — при активности она заворачивает трафик к порту 53, блокирует порт 853 (DoT) и при включении `block_doh` отвечает `NXDOMAIN` на 40+ известных DoH-доменов (кроме адресов из вашего списка настроенных DNS).

## Проверка скорости DNS и автоподбор

На вкладке `DNS и защита` доступны два встроенных инструмента измерения задержек непосредственно с маршрутизатора:

1. **Подобрать и протестировать DNS** (`dns_benchmark`): оценивает набор популярных DoH/UDP-резолверов с роутера (RTT и процент потерь) и позволяет сразу применить оптимальную конфигурацию.
2. **Протестировать скорость DNS** (`dns_speed_test`): замеряет настроенные вами серверы (до 24) по настраиваемому списку от 1 до 32 доменов (12 по умолчанию); для шифрованных схем (`https://`, `tls://`, `quic://`, `h3://`, `tdns://`) измеряется TCP connect RTT. Клик по плашке миллисекунд открывает таблицу распределения (минимум, медиана, среднее, максимум, процент успешных ответов).

![Результаты проверки скорости DNS с роутера](../images/ru/09-dns-speed-test.webp)

## Блокировка рекламы, Hosts и AdGuard Home

- **Секции фильтрации `Hosts` (`action = 'hosts'`)**: управление статическими записями (`dns_hosts`, которые имеют приоритет при работе `desync`) и подписками на списки блокировки (`hosts_list_urls`, включая **`ads_hagezi_ultimate`** — Hagezi Multi ULTIMATE, рекомендуется при RAM ≥ 256 MiB; `hosts_list_disabled`, `hosts_list_auto_update`, `hosts_list_update_interval` по умолчанию `24h`, диапазон `300s..30d`).
- **Компилятор правил `adguard_hosts`**: объединяет правила в 4 приоритетных уровня (`adguard-allow-important`, `adguard-block-important`, `adguard-allow`, `adguard-block`) и компилирует их в `.trs` (`TSRS v2`) с fallback в `.json` в `/var/run/tachyon/` (лимит: до 500 000 строк на список и до 250 000 скомпилированных правил). Поддерживаются `||domain^`, `@@`, `*.domain`, `|domain^`, формат hosts, модификаторы `$important`, `$dnstype=`, `$client=`, `$dnsrewrite=nxdomain|<ip>|NOERROR;A|AAAA;<ip>`. Трафик UDP/443 исключается из статистики блокировок.
- **Статистика блокировок DNS и виджет Adblock**: доступна в `Аналитика -> Мониторинг сессий` (вкладка `Заблокированные`, `/api/dns/block-stats`, `/api/dns/block-stats/clear`, окна `1h`, `24h`, `7d`, `all`) и в виде компактного виджета **`Блокировка рекламы` (`adblock`)** на Дашборде (4 варианта отображения).
- **OpenWrt, AdGuard Home и Entware**:
  - На **OpenWrt** ядро слушает `127.0.0.42:53`; если на `dnsmasq` задан `port == '0'` (режим AdGuard Home) или включён `dont_touch_dhcp`, Tachyon не вмешивается в `dnsmasq` и удаляет свой drop-in `tachyon.conf`.
  - На **Entware** используется параметр `entware_dns_mode`: `redirect` (ядро слушает порт `1053` на `0.0.0.0`, трафик заворачивается через `iptables`) или `override` (порт `53`).

---

[Предыдущая: Секции, условия, списки .trs и балансировщики](04-routing-sections-balancers.md) | [К оглавлению](README.md) | [Следующая: Входящие серверы и Tailscale](06-inbound-servers-tailscale.md)
