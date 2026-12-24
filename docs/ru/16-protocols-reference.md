# Справочник протоколов, транспортов и форматов

Вся обработка соединений, DNS и пакетной десинхронизации выполняется единым бинарником **Pure Rust** `tachyon-core` (без C/FFI-библиотек `openssl`, `ring`, `aws-lc`). Набор клиентских протоколов одинаков в редакциях **Full** и **Light**; серверные слушатели (`inbounds`) доступны только в **Full**.

---

## Сводная таблица протоколов

| Протокол (`type`) | Исходящий (Full & Light) | Входящий сервер (только Full) | TCP | UDP | Особенности в `tachyon-core` |
|---|---|---|---|---|---|
| `vless` | Да | Да | Да | Да (`xudp` / `packetaddr`) | `xtls-rprx-vision`, REALITY, uTLS, постквантовый `mlkem768x25519plus`, транспорты `ws`, `grpc`, `http`, `httpupgrade`, `xhttp` |
| `vmess` | Да | Да | Да | Да (`chunk` / `xudp`) | AEAD-шифры, защита от повторов (`±120s`), все потоковые транспорты, `h2mux` |
| `trojan` | Да | Да | Да | Да | SHA-224, `fallback`, `fallback_for_alpn`, REALITY, все потоковые транспорты |
| `shadowsocks` | Да | Да | Да | Да (native / UoT) | `2022-blake3-aes-128-gcm`, `2022-blake3-aes-256-gcm`, `2022-blake3-chacha20-poly1305`, AEAD, multi-user и relay |
| `hysteria2` | Да | Да | Да | Да (QUIC datagram) | Управление полосой, обфускация Salamander и Gecko |
| `tuic` (v5) | Да | Да | Да | Да (`native` / `quic` / `uot`) | EKM-аутентификация, 0-RTT, datagram и uni-stream |
| `anytls` | Да | Да | Да | Через UoT | Мультиплексируемый TLS с аутентификацией SHA-256 и встроенным пулом |
| `shadowtls` (v2/v3) | Да | Да | Да | Через TCP | Проверка HMAC-SHA1, внешний decoy-сервер, цепочка через `detour` |
| `naive` | Да | Да | Да | Через UoT | HTTP/2 и HTTP/3 CONNECT с padding |
| `snell` (v4/v5/v6) | Да | Да (v5/v6) | Да | Да | `CMD_CONNECT_V2`, `CMD_UDP`, пул `reuse` |
| `masque` | Да | Да | Да | Да (IP-туннель) | RFC 9484 `CONNECT-IP` поверх H3/H2, пакетный импорт `usque` / `WarpScout`, Cloudflare WARP |
| `mieru` (v3) | Да | Да | Да | Да | Транспорты TCP / UDP, поддержка диапазонов портов (до 256 портов) |
| `tewfai` | Да | Да | Да | Да | Мультиплексирование TCP/QUIC, передача сессий (`handover`), шейпер, FEC, REALITY |
| `fptn` | Да | Да | Да | Да (IP-туннель) | WebSocket + TLS / `RealityMode2`, сериализация YaFF и Protobuf, пулинг `SessionID` |
| `wdtt` / `csqtt` | Да | Да | Да | Да (L3 / IP) | DTLS 1.2 + CID, RTP/SRTP-обёртка, многопутевые сессии, режимы `wg`, `raw`, `csqtt` |
| `trusttunnel` | Да | Да | Да | Да (+ ICMP) | HTTP/2 и HTTP/3 CONNECT, UDP-мультиплексор `_udp2` |
| `openconnect` | Да | Да | Да | Да (`ip` / `dtls` / `esp`) | CSTP / SSL-VPN / DTLS / ESP, 6 диалектов (`anyconnect`, `gp`, `nc`, `pulse`, `f5`, `fortinet`) |
| `wireguard` / `awg` | Да | Да | Да | Да | `endpoints[].type = "wireguard"`, AmneziaWG `2.0–3.1` (`.conf`, `vpn://`, `i1`–`i5`/`j1`–`j3`), ротация портов |
| `amnezia_premium` | Да | — | Да | Да | Нативный клиент Amnezia Premium (встроенный шлюз + RSA + S3 failover, выбор `awg`/`vless`) |
| `tailscale` | Да | — (mesh) | Да | Да | Userspace mesh, DERP, STUN/DISCO, Exit Node, MagicDNS `100.100.100.100` |
| `mtproto` | Да | Да | Да | Нет | Секреты 16 байт, режимы `abridged`, `intermediate`, `padded_intermediate`, `full`, встроенный мост **Telegram WS Proxy** (`mtproto_telegram_ws`) |
| `openvpn-client` | Да | — | Да | Да | `endpoints[].type = "openvpn-client"` (`static_key`, `.ovpn`, сохранение `data_ciphers`) |
| `desync` | Да | — | Да | Да | Встроенная десинхронизация первого полёта TCP/TLS и UDP/QUIC с `auto_tune` |
| `socks` / `http` / `mixed` | Да | Да | Да | Да (SOCKS5) | Локальные и перехватывающие прокси, `tproxy`, `redirect`, `tun` (`smoltcp`) |

---

## Транспорты, TLS и мультиплексирование

### Потоковые транспорты (`vless`, `vmess`, `trojan`)

| Транспорт | Протокол | Примечания |
|---|---|---|
| `ws` | WebSocket | Настройка `path`, `headers`, `max_early_data`, `early_data_header_name` |
| `httpupgrade` | HTTP/1.1 Upgrade (`101`) | Без постоянного фрейминга WebSocket поверх потока |
| `http` / `h2` | HTTP/2 | С TLS автоматически согласуется ALPN `h2` |
| `grpc` | gRPC поверх HTTP/2 | Настраиваемое `service_name` и окна потока |
| `xhttp` | HTTP/1.1 / H2 | Режимы `stream-one`, `stream-up`, `packet-up` |

### TLS-надстройки

- **REALITY**: аутентификация клиента без собственного домена и сертификата, защита от активного зондирования с помощью `short_id`, `public_key`/`private_key` (X25519) и целевого `handshake`-хоста.
- **uTLS**: эмуляция отпечатков ClientHello популярных браузеров (`chrome`, `firefox`, `safari`, `edge`, `ios`, `android`, `random`, `randomized`).
- **ECH (Encrypted Client Hello)**: поддержка зашифрованного SNI в TLS 1.3.
- **Certificate Pinning**: проверка SHA-256 отпечатка сертификата (включая `tdns://` для DNS).

### Выбор шифра под аппаратную платформу роутера

| Платформа CPU | Аппаратный AES | Рекомендуемый шифр | Почему |
|---|---|---|---|
| `x86_64` (AES-NI / VAES) | Да | `aes-128-gcm` / `2022-blake3-aes-128-gcm` | Аппаратная разгрузка и минимальный расход CPU |
| `aarch64` (Filogic 820/830, RPi 4/5, ARMv8 Crypto) | Да | `aes-128-gcm` | В ~7 раз быстрее программного шифрования |
| `mipsel`, `mips`, `armv6`, `armv7` без Crypto Ext, `riscv64` | Нет | `chacha20-poly1305` / `2022-blake3-chacha20-poly1305` | `core-crypto` автоматически ставит ChaCha20 первым при отсутствии аппаратного AES |

---

## Форматы списков правил и подписок

### Наборы правил (`.trs` по умолчанию)

- **`.trs` (`tachyon-lists`)**: штатный бинарный формат в Tachyon 2.0 (`https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/<name>.trs`). Подключается через `mmap` практически без расхода оперативной памяти и без парсинга больших JSON-деревьев.
- **`.srs`**: поддерживается как резервный формат совместимости для сторонних пользовательских ссылок и локальных файлов.

### Поддерживаемые форматы импорта источников и подписок

- **Прямые URI**: `vless://`, `vmess://`, `trojan://`, `ss://`, `hysteria2://` (`hy2://`), `tuic://`, `anytls://`, `naive+https://`, `snell://`, `wg://`, `awg://`, `fptn://`, `tewfai://`, `socks://`, `http://`.
- **Внешние схемы приложений**: `vpn://` (`amnezia_config` с автоконвертацией), `happ://`, `v2raytun://`, `incy://`.
- **Сырые конфигурации**: нативные `.conf` WireGuard / AmneziaWG 2.0–3.1, профили `usque` / `WarpScout` (пакетный импорт MASQUE), YAML-профили подписок, внешние JSON-профили маршрутизации, Base64-списки подписок.
- **DNS URI**: `https://...` (DoH), `tls://...` (DoT), `quic://...` (DoQ), `h3://...` (DoH3), `tdns://...` (с привязкой SHA-256 сертификата).
