# Установка и миграция с 1.x

[English](../en/01-installation.md) | [К оглавлению](README.md)

## Системные требования

### OpenWrt (основная платформа)

- **Операционная система**: OpenWrt `23.05+` или `24.10+` (с пакетным менеджером `opkg` или `apk`).
- **Архитектура**: `x86_64`, `i386_pentium4`, `aarch64`, `armv7`, `armv6`, `riscv64`, `mipsel`, `mips`.
- **Пакеты и модули ядра**: `kmod-nft-tproxy` (режим TProxy по умолчанию), `kmod-tun` (режим TUN), `nftables` (`fw4`), `ca-bundle`, `ip-full`, `kmod-inet-diag` (при установке также автоматически настраиваются `kmod-tcp-bbr` и `/etc/sysctl.d/99-tachyon-bbr.conf` с `fq`/`fq_codel` и `bbr`).
- **Память**:
  - **Tachyon Full**: RAM от 256 МБ для базовых сценариев и от 512 МБ при крупных наборах правил и нескольких подписках; Flash от 25–40 МБ свободного места на `/overlay`.
  - **Tachyon Light**: RAM от 64–128 МБ; Flash от 15–25 МБ свободного места (без серверных слушателей, Telegram-бота, AI Doctor и Фаззера). Подробнее см. [Редакции Full и Light](00-editions-full-vs-light.md).
- **Сетевые утилиты для установщика**: `curl` или `wget`.

### Entware (Keenetic, Asuswrt-Merlin, Padavan, Generic Entware)

- **Окружение**: установленный Entware в `/opt` (или другой каталог через `--root <DIR>`) на POSIX-совместимой файловой системе (`ext2`, `ext3`, `ext4`; разделы `vfat`, `exfat`, `ntfs` и монтирование с флагом `noexec` не поддерживаются).
- **Формат поставки**: универсальный архив `tachyon-entware-<arch>-v<ver>.tar.gz`.
- **Свободное место и RAM**: минимум 25 МБ (`25600` KiB) в каталоге Entware, `tmpfs` для `/tmp` или `/var/run`.
- **Сетевой стек**: `iptables` + `ipset`. Если ядро не имеет модуля `xt_TPROXY`, установщик автоматически выставляет `proxy_mode: "tun"`. Для DNS по умолчанию задаётся `entware_dns_mode: "redirect"` на порт `1053` (доступен также режим `override` на порт `53`).
- **Интеграция с прошивкой**:
  - **Keenetic (NDMS)**: автоматически устанавливаются скрипты `/opt/etc/init.d/S99tachyon` и хуки NDM (`/opt/etc/ndm/netfilter.d/100-tachyon.sh`, `ifstatechanged.d/100-tachyon.sh`, `fs.d/100-tachyon.sh`), а для опроса устройств, интерфейсов и версии прошивки используется локальный RCI (`127.0.0.1:79`).
  - **Asuswrt-Merlin**: добавляется вызов в `/jffs/scripts/firewall-start` для восстановления правил фильтрации после пересборки firewall.

> [!NOTE]
> Движок `tachyon-core` является единственным штатным ядром маршрутизации в версии 2.0. Устаревшие внешние движки из версии 1.x в 2.0 не используются и при обновлении удаляются.

## Быстрая установка через `install.sh`

Выполните скрипт установки от имени `root` через SSH:

```sh
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y
```

Чтобы установить облегчённую редакцию **Light**, протестировать предварительные релизные сборки (`beta` / `rc`) или установить в Entware:

```sh
# Облегчённая редакция Light (для роутеров с 64–128 МБ RAM / малым Flash):
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --light

# Предварительные сборки (beta / rc):
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --channel beta

# Явная установка в Entware (например, Keenetic / Asuswrt-Merlin):
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- -y --platform entware --root /opt
```

Если прямой доступ к `raw.githubusercontent.com` или `github.com` ограничен, установщик автоматически перебирает 6 встроенных зеркал GitHub, CDN `cdn.jsdelivr.net` и резервное разрешение DNS через DoH в `curl`, а также поддерживает явные ключи `--proxy` и `--mirror`.

После завершения установки веб-интерфейс доступен по адресу `http://<LAN_IP>:1680/` (по умолчанию `web_base_path = "/"`).

### Полный список параметров `install.sh`

| Флаг | По умолчанию | Описание |
|---|---|---|
| `-y`, `--yes` | выкл. | Автоматическое подтверждение установки без интерактивных вопросов |
| `-n`, `--dry-run` | выкл. | Проверка доступности релиза и вывод плана действий без изменений на маршрутизаторе |
| `-q`, `--quiet` | выкл. | Скрытие информационных сообщений |
| `--platform <MODE>` | `auto` | Целевая платформа: `auto`, `openwrt` или `entware` |
| `--edition <ED>` | `full` | Редакция пакета: `full` или `light` |
| `--light` | выкл. | Псевдоним для `--edition light` |
| `--root <DIR>` | `/opt` | Корневой каталог Entware для установки пакетов и данных |
| `--channel <CH>` | `auto` | Канал релизов: `auto`, `stable` или `beta` (включая `rc`) |
| `--prerelease` | выкл. | Включить предварительные сборки (`beta` и `rc`), псевдоним для `--channel beta` |
| `--tag <VERSION>` | — | Установка точного тега, например `--tag v2.0.0-beta.1` или `--tag v2.0.0` |
| `--format <FMT>` | `auto` | Формат пакета: `auto`, `apk` или `ipk` (на Entware используется `.tar.gz`) |
| `--arch <ARCH>` | автоопределение | Принудительный выбор целевой архитектуры (`x86_64`, `aarch64`, `armv7`, `mipsel` и др.) |
| `--proxy <URL>` | env `TACHYON_PROXY` | HTTP/HTTPS/SOCKS5-прокси для загрузки установщика и пакетов |
| `--mirror <URL>` | env `TACHYON_MIRROR` | Пользовательский префикс зеркала GitHub (проверяется первым) |
| `--reinstall` | выкл. | Принудительная переустановка пакета поверх установленных файлов |
| `--repair` | выкл. | Восстановление служб, скриптов инициализации и файлов пакета на месте |
| `--tachyon-core` | совместимость | Флаг совместимости (`tachyon-core` устанавливается как штатное ядро) |
| `--repo <OWNER/REPO>` | `Dushnilin/tachyon` | Альтернативный GitHub-репозиторий с релизами |
| `--skip-core` | выкл. | Пропустить загрузку и обновление бинарника `tachyon-core` |
| `-h`, `--help` | — | Вывод справки по параметрам |

Журнал установки сохраняется на роутере в `/tmp/tachyon-install.log`.

## Миграция с Tachyon 1.x на 2.0

При установке версии 2.0 поверх Tachyon 1.x на OpenWrt установщик и сервис автоматически переносят конфигурацию из старого UCI (`/etc/config/tachyon`) в единое YAML-хранилище `/etc/tachyon/tachyon.yaml` (`schema: tachyon/v1`; существующий legacy `tachyon.json` также автоматически мигрируется при старте):

1. Исходный файл `/etc/config/tachyon` не перезаписывается деструктивно — создаётся резервная копия.
2. Переносятся секции маршрутизации, условия трафика, пулы исходящих подключений, балансировщики, профили, расписания, гостевой режим, входящие серверы и параметры Telegram-бота.
3. Устаревшие поля подписок и ссылки на формат `.srs` для встроенных правил переводятся на `.trs` там, где это безопасно; пользовательские сторонние `.srs`-ссылки сохраняются.

При необходимости повторный импорт можно запустить вручную из терминала:

```sh
tachyon import-legacy
```

Для проверки корректности сгенерированной конфигурации после переноса выполните:

```sh
tachyon config_plan
tachyon status
```

На Entware конфигурация создаётся сразу в `${ENTWARE_ROOT}/etc/tachyon/tachyon.yaml` (миграция из UCI не требуется).

## Политика релизов и каналы обновлений

Проекты семейства Tachyon придерживаются последовательного цикла публикаций:

1. **`beta`** — первичная публикация новых функций и изменений архитектуры.
2. **`rc` (Release Candidate)** — заморозка функциональности и проверка стабильности перед основным релизом.
3. **`stable`** — основной выпуск после успешной обкатки пре-релизов.

Подробное переключение канала обновлений (`auto`, `stable`, `beta` с включением `rc`) в веб-интерфейсе описано в разделе [Обновления, каналы и системные настройки](11-updates-settings.md).

## Удаление

Для корректного удаления пакета с сохранением резервной копии настроек:

- на OpenWrt копия сохраняется в `/etc/tachyon-backup-<timestamp>` (`tachyon.yaml`, legacy `tachyon.json`, `data.json`, `tachyon.uci`);
- на Entware копия сохраняется в `${ENTWARE_ROOT}/etc/tachyon/tachyon.yaml.backup-<timestamp>` (либо `tachyon.json.backup-<timestamp>` для legacy-установок), также удаляются init-скрипт `S99tachyon`, хуки Keenetic NDM и запись в `/jffs/scripts/firewall-start` (Asuswrt-Merlin).

```sh
sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/uninstall.sh)" -- -y
```

Дополнительные ключи `uninstall.sh`:

- `--platform <auto|openwrt|entware>` — явно указать платформу удаления (по умолчанию автоопределение).
- `--root <DIR>` — корневой каталог Entware (по умолчанию `/opt`).
- `-p`, `--purge` — удалить все файлы конфигурации, журналы состояния и резервные копии без создания бэкапа.
- `--keep-binaries` — оставить бинарник `tachyon-core` на диске.

---

[К оглавлению](README.md) | [Следующая: Быстрый старт](02-quickstart.md)
