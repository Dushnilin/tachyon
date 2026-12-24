# Входящие серверы и Tailscale

[English](../en/06-inbound-servers-tailscale.md) | [К оглавлению](README.md)

Tachyon 2.0 позволяет не только маршрутизировать исходящий трафик роутера, но и принимать внешние зашифрованные подключения (**Inbound Servers**) для удалённого доступа к домашней сети, её ресурсам или выходным маршрутам роутера. Управление расположено в разделе `Клиенты и сети -> Серверы (Inbound)`.

![Вкладка входящих серверов на роутере](../images/ru/10-inbound-servers.webp)

## Поддерживаемые протоколы серверов (`server`)

В `tachyon-core` реализованы следующие входящие транспорты (при создании нового сервера в UI по умолчанию выбран `tailscale`):

- **Туннели на уровне L3/UDP**: `AmneziaWG` (`awg` с поддержкой версий обфускации 2.0 / 3.0 / 3.1; в бэкенде также поддерживается `wireguard`), встроенный `Tailscale`.
- **Прокси и современные транспорты**: `VLESS` (в том числе `Reality` + `Vision` / `gRPC` / `XHTTP`), `VMess`, `Trojan`, `Shadowsocks`, `Hysteria2`, `TUIC`, `AnyTLS`, `ShadowTLS`, `NaiveProxy`, `Mieru`, `Snell`, `OpenConnect`, `MASQUE`, `TrustTunnel`, `FPTN`, `MTProto` (**включая встроенный мост Telegram WS Proxy `mtproto_telegram_ws`**), `TewFai` (`tewfai`), `CSQTT / WDTT v3` (`wdtt` с параметрами `wdtt_raw_port`, `wdtt_mode`, `wdtt_obfs`), `Mixed` / `SOCKS` / `HTTP`, пользовательский `json_inbound`. Для внутренних задач регистрации WARP ядро также использует служебный loopback-inbound `warp-reg-in` (`127.0.0.1:4536`).
- При размещении за обратным прокси включите **`behind_reverse_proxy`** (привязка к `127.0.0.1`, закрытие порта WAN в firewall, публичный порт `443`). Полный список всех параметров каждого протокола см. в [Клиенты, контроль и входящие серверы](ui-03-clients-servers.md).

## Создание сервера и открытие портов

1. Нажмите **`+ Добавить сервер`**. Внутри формы доступна кнопка **`Автонастройка`** (генерация в 1 клик UUID, паролей, ключевых пар Reality/WG, `shortId` и самоподписанных TLS-сертификатов).
2. Укажите имя, протокол, флаг страны (`server_country`), интерфейс/адрес прослушивания (`0.0.0.0` или конкретный WAN), порт (`listen_port`, при необходимости диапазон `listen_port_range`) и внешний адрес/домен подключения (`public_host`).
3. Настройте список пользователей (`clients`), режим маршрутизации клиентов (**`routing_mode`**: по общим правилам `rules`, напрямую `direct` или через указанную секцию `section`) и при необходимости изоляцию локальной сети (`isolate_lan_for_users`, `isolated_users`, `isolated_subnets`).
4. На OpenWrt включите **`Открыть порт в межсетевом экране`** (`open_firewall_port`), чтобы Tachyon автоматически создал правила `firewall.tachyon_srv_<id>` в UCI (`/etc/config/firewall`) с учётом протокола (`tcp`/`udp`), `wdtt_raw_port` и диапазона портов. На Entware/Keenetic открытие портов WAN настраивается средствами самой прошивки.

## Серверные подписки и QR-коды

На карточке каждого активного сервера и в верхней панели доступны инструменты подключения клиентских устройств:

- Кнопка **`QR / Подключение`** на карточке сервера формирует клиентскую ссылку или `.conf`-файл и отображает QR-код.
- Кнопка **`Настроить подписку (URL / QR)`** в шапке настраивает встроенный URL-эндпоинт `/sub/:token` и `/cgi-bin/tachyon-sub/:token` (`server_subscription_enabled`, `server_subscription_token`, `server_subscription_host` / `port` / `scheme`, режим `all` / `selected`, `server_subscription_servers`).
- Поддерживаются форматы выдачи `base64`, `plain`, `yaml`, `tachyon`, `json`, `amnezia`, `wireguard` (`wg` / `conf`) и профили совместимости сторонних клиентских приложений через query-параметр `?format=`. Протоколы `awg`, `tailscale`, `snell` и произвольный `json_inbound` (кроме `mieru`) в общую подписку не включаются — для них используются индивидуальные карточки.
- **Пакетное управление клиентами**: добавление, квотирование, сброс трафика и отключение пользователей доступны также через `/api/servers/clients/batch`.
- **Изолированная WAN HTTPS публикация (`sub_wan`)**: отдельная публикация только маршрута `/sub/<token>` через выделенный экземпляр uHTTPd и правило `fw4` (`POST /api/servers/sub-wan/apply`, `GET /api/servers/sub-wan/status`; поля `server_sub_wan_*`).

## Встроенный узел Tailscale

Встроенный стек **Tailscale** в `tachyon-core` запускается автоматически при наличии активного входящего сервера (`protocol = 'tailscale'`), секции маршрутизации или исходящего источника без установки отдельного пакета `tailscaled`.

- **Ключевые параметры узла**: `tailscale_auth_key`, `tailscale_control_url` (поддержка Headscale, по умолчанию `https://controlplane.tailscale.com`), `tailscale_hostname`, `tailscale_advertise_exit_node` (в UI включено по умолчанию), `tailscale_advertise_routes`, `tailscale_accept_routes`, `tailscale_ephemeral` (состояние в `tmpfs` `/var/run/tachyon/tailscale/...`), `tailscale_accept_dns` (MagicDNS), `tailscale_accept_default_resolvers`, `tailscale_exit_node`, `tailscale_exit_node_allow_lan_access`, `tailscale_auto_firewall`, `tailscale_mode` (`native`/embedded), `tailscale_system_interface`, `tailscale_udp_timeout`.
- **Доступ к веб-панели (`tailscale_web_access`)**: опция в `Настройки -> Сервисы` (`auto` / `1` / `0`) создаёт правило `tachyon_ts_panel` и управляет доступом к интерфейсу управления из подсетей Tailnet (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`).
- **Статические маршруты за вторым роутером**: в режиме Tailscale userspace маршруты к подсетям за вторым роутером автоматически направляются через `lan-direct-out`.
- Состояние подключения (`Running`), адрес в tailnet (`*.ts.net`), список пиров, их онлайн-статус и счётчики RX/TX-трафика отображаются на дашборде и в разделе диагностики.

---

[Предыдущая: DNS, FakeIP, Hosts и AdGuard Home](05-dns-hosts-adguard.md) | [К оглавлению](README.md) | [Следующая: Десинхронизация пакетов и фаззер](07-desync-fuzzer.md)
