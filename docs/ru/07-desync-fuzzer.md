# Десинхронизация пакетов и фаззер

[English](../en/07-desync-fuzzer.md) | [К оглавлению](README.md)

Для соединений, где требуется оптимизация прохождения трафика напрямую через провайдера без использования внешнего прокси-сервера, в `tachyon-core` встроен собственный движок **пакетной десинхронизации (`desync`)**. Он работает на уровне ядра в едином процессе и не требует отдельных внешних демонов.

## Назначение и область применения

Источник или секция типа `desync` модифицирует параметры начальных TCP/TLS-пакетов (фрагментацию записи TLS, разделение заголовков ClientHello, управляемые вспомогательные пакеты, перекрытие последовательностей и параметры UDP-сессий) таким образом, чтобы пакеты корректно доходили до целевого узла при наличии инспекции или потери целостности фрагментированных кадров на промежуточных транзитных сетевых узлах.

Типовой сценарий настройки:

1. В `Маршруты -> Узлы и подписки` добавьте источник с типом **`Desync`**, либо настройте параметры десинхронизации непосредственно на секции маршрутизации.
2. В `Маршруты -> Секции маршрутизации` создайте секцию с действием **`Десинхронизация (Desync)`** и привяжите к ней нужные наборы правил `.trs` или списки доменов (либо выберите шаблон Studio Deck: например, **`Discord Desync (TCP + UDP)`**, который автоматически создаёт TCP-секцию `multi_disorder` со списком `discord` и 5 записями `anycast_ip_overrides` плюс парную UDP-секцию `gt3` на порты `19294-19344, 50000-50100`, или `cs2_faceit`).

Телеметрия десинхронизации агрегируется для источников (`desync-<src_id>`), секций (`desync-sec-<sec_id>`) и адаптивного пула (`adaptive-desync-default`); на карточках секций отображается статус `Native Desync`.

## Пресеты и режим Adaptive 2.0 (`auto_tune`)

Поле **`desync_preset`** задаёт базовую стратегию обработки пакетов:

- **`auto` (Adaptive 2.0)**: рекомендуется по умолчанию — автоматически подбирает параметры фрагментации и адаптируется под поведение маршрута.
- **TCP-пресеты**: `split`, `multi_split`, `disorder`, `multi_disorder`, `fake`, `fake_split`, `fake_disorder`, `tlsrec`, `oob` (в движке фаззера также поддерживается `hostfakesplit`).
- **UDP-игровые пресеты**: `gt1`..`gt4` (включая `CS2_STUN_UDP_FAKE_PAYLOAD` и удержание сокета `udp_keep_socket`), а также режим `none`.
- **`custom`**: ручная настройка всех флагов или импорт строки стратегии из встроенного фаззера.

При включённом флаге **`desync_auto_tune`** (Adaptive 2.0 Auto-Learning) ядро отслеживает аномалии на потоках — преждевременный `TCP RST`, обрыв рукопожатия или деградацию скорости (`< 20 KiB/s`) — автоматически переключает стратегию на резервную и сохраняет рабочий профиль для конкретного `SNI` в локальную базу `cache.db`, чтобы при последующих обращениях соединение устанавливалось сразу.

## Ключевые параметры ручной настройки

| Параметр | Назначение |
|---|---|
| `desync_mode` | Базовый метод разбиения (`split`, `multi_split`, `disorder`, `multi_disorder`, `fake`, `tlsrec`, `oob`, `hostfakesplit` и др.) |
| `desync_split_pos` | Позиция разреза пакета: маркеры `midsld`, `midsld-2`, `midsld+2`, `sni`, `sniext+1`, `host+1`, `endhost-1`, `extlen`, `sni,endhost-1`, 7-point split, смещение в байтах (`1..1400`) или список позиций через запятую |
| `desync_tlsrec_first` | Предварительная фрагментация на уровне записи TLS (`TLS Record Split`) до отправки по TCP |
| `desync_fooling` | Метод пометки вспомогательного пакета для отсечения на транзитном узле: `badsum`, `badseq`, `md5`, `timestamp`, `hopbyhop`, `datanoack` (парсер фаззера также принимает алиасы `md5sig`, `ts`) |
| `desync_fake_ttl` | Ограниченный `TTL` для вспомогательного пакета (`autottl` или числовое значение, placeholder `4`) |
| `desync_repeats` | Число повторов вспомогательного пакета |
| `desync_seqovl` | Перекрытие TCP sequence numbers при разбиении |
| `desync_fake_sni` / `desync_sni_pool` | SNI и пул имён (`padencap`, `rndsni`, наборы доменов), а также `desync_syndata`, `desync_host_fake`, `desync_fake_tls` и `desync_fake_payload` |
| `wssize`, `badseq_increment`, `badack_increment` | Управление размером TCP-окна (`wsize:wscale`) и смещением `seq`/`ack` |
| `anycast_ip_overrides` | Переопределение IP для доменов на секции (`domain=IP`) через `dns-custom-hosts` и приоритетный маршрут |
| `desync_split_delay_ms` / `desync_ipfrag` | Задержка между фрагментами (мс) и фрагментация на уровне IP |
| `tewfai_desync_enabled` | Включение десинхронизации поверх транспорта TewFai |
| UDP-опции (`tachyon-core >= 0.5.9`) | `desync_udp_fake`, `desync_udp_repeats`, `desync_udp_fake_ttl`, `desync_udp_fake_payload`, `desync_udp_out_range`, `desync_udp_keep_socket`, `desync_udplen` (`0..1472`) |

## Встроенный фаззер стратегий

Непосредственно из модального окна `desync`-источника, из `Аналитика -> Диагностика` или через Telegram-команду `/fuzzer` открывается окно **Strategy Fuzzer** с **7 вкладками**: `Benchmark & Test`, `Path Inspector` (встроенный `tachyon-core inspect`, стадии 0–5), `Pattern Builder`, `My Strategies`, `AI Doctor RAG`, `History` и **`L3 Scoreboard`** (визуализатор нарезки `ClientHello` и адаптивный скорборд).

- **4 режима поиска**: `presets`, `adaptive`, `combinatorial` и `custom`.
- **12 встроенных наборов тестов**: `youtube_suite` (включая `i.ytimg.com` и разграничение `IPDROP` и обрыва TLS на контрольном SNI), `discord_suite`, `cs2_faceit_suite`, `gaming_udp_suite`, `twitch_suite`, `twitter_suite`, `chatgpt_suite`, `instagram_suite`, `telegram_suite`, `rutracker_suite`, `quic_http3`, `custom`, а также проверка доменов из выбранной секции маршрутизации.
- **Изоляция, `calibrate-ttl` и сохранение состояния**: тестовые потоки маркируются `routing_mark = 0x40000000` (не затрагивают рабочий трафик); поддерживаются `Auto-Apply`, калибровка TTL (`calibrate-ttl`), **L3 Scoreboard** (`/api/diagnostics/desync/scoreboard`) и **Adaptive Checkpoints** (периодические снимки накопленного обучения с проверкой SHA-256 на USB-носитель: `/api/desync/checkpoint/status`, `/api/desync/checkpoint/save`). Подробнее об элементах экрана см. [Аналитика: Диагностика и Мониторинг](ui-04-analytics.md).

---

[Предыдущая: Входящие серверы и Tailscale](06-inbound-servers-tailscale.md) | [К оглавлению](README.md) | [Следующая: Устройства, родительский контроль, гостевой режим и QoS](08-devices-parental-guest-qos.md)
