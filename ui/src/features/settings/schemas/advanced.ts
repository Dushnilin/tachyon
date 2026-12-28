import { tr } from '../../../i18n';
import {
  isTruthy,
  sectionSelectOptions,
  validateRange,
  type SettingsFieldSpec,
} from './types';

export const ADVANCED_SCHEMA: readonly SettingsFieldSpec[] = [
  {
    uciKey: 'lite_mode',
    type: 'switch',
    labelRu: 'Tachyon Lite (эко-режим для слабых MIPS/MIPSEL роутеров)',
    labelEn: 'Tachyon Lite (Eco Mode for Low-Power MIPS/MIPSEL Routers)',
    descRu:
      'Понижает приоритет процесса ядра, сокращает таймауты conntrack и снижает нагрузку фоновых проверок для устройств с ограниченным CPU/RAM.',
    descEn:
      'Lowers core priority, tightens conntrack timeouts, and reduces background probes for low-power MIPS/MIPSEL routers.',
    defaultValue: false,
  },
  {
    uciKey: 'dont_touch_dhcp',
    type: 'switch',
    labelRu: 'Не трогайте мой DHCP!',
    labelEn: 'Dont Touch My DHCP!',
    descRu: 'Tachyon не будет вносить правки в настройки DHCP-сервера.',
    descEn: 'Tachyon will not modify your DHCP configuration.',
    defaultValue: false,
  },
  {
    uciKey: 'section_failover_enabled',
    type: 'switch',
    labelRu: 'Авто-failover прокси-секций',
    labelEn: 'Auto-failover of proxy sections',
    descRu:
      'Watchdog проверяет секции подключения и при серии отказов переключает трафик на резервную секцию.',
    descEn:
      'Watchdog probes connection sections and fails over to a healthy backup after consecutive failures.',
    defaultValue: true,
  },
  {
    uciKey: 'section_failover_threshold',
    type: 'number',
    labelRu: 'Порог срабатывания failover',
    labelEn: 'Failover failure threshold',
    descRu: 'Число подряд идущих неудачных проверок до смены секции.',
    descEn: 'Number of consecutive failed probes before switching sections.',
    defaultValue: 3,
    placeholder: '3',
    min: 1,
    max: 30,
    depends: (values) => isTruthy(values.section_failover_enabled),
    validate: validateRange(1, 30, true),
  },
  {
    uciKey: 'config_path',
    storeKey: 'core_config_path',
    type: 'select',
    disabled: true,
    labelRu: 'Путь к файлу конфигурации',
    labelEn: 'Config File Path',
    descRu:
      'Информационный путь активного файла конфигурации tachyon-core (изменение через веб-API ограничено политикой безопасности).',
    descEn:
      'Active tachyon-core configuration file path (read-only over the web API for safety).',
    defaultValue: '/etc/tachyon/tachyon.yaml',
    options: [
      { value: '/etc/tachyon/tachyon.yaml', labelRu: 'Flash (/etc/tachyon/tachyon.yaml)', labelEn: 'Flash (/etc/tachyon/tachyon.yaml)' },
      { value: '/tmp/tachyon-core/tachyon.yaml', labelRu: 'RAM (/tmp/tachyon-core/tachyon.yaml)', labelEn: 'RAM (/tmp/tachyon-core/tachyon.yaml)' },
      { value: '/etc/tachyon-core/config.json', labelRu: 'Flash (/etc/tachyon-core/config.json, legacy)', labelEn: 'Flash (/etc/tachyon-core/config.json, legacy)' },
      { value: '/tmp/tachyon-core/config.json', labelRu: 'RAM (/tmp/tachyon-core/config.json, legacy)', labelEn: 'RAM (/tmp/tachyon-core/config.json, legacy)' },
    ],
  },
  {
    uciKey: 'cache_path',
    type: 'combobox',
    labelRu: 'Путь к файлу кэша',
    labelEn: 'Cache File Path',
    descRu:
      'Путь к cache.db (для защиты флеш-памяти рекомендуется /tmp/tachyon-core/cache.db).',
    descEn:
      'Path for tachyon-core cache file (/tmp/tachyon-core/cache.db is recommended to spare flash).',
    defaultValue: '/tmp/tachyon-core/cache.db',
    placeholder: '/tmp/tachyon-core/cache.db',
    options: [
      { value: '/usr/share/tachyon-core/cache.db', labelRu: 'Flash (/usr/share/tachyon-core/cache.db)', labelEn: 'Flash (/usr/share/tachyon-core/cache.db)' },
      { value: '/tmp/tachyon-core/cache.db', labelRu: 'RAM (/tmp/tachyon-core/cache.db)', labelEn: 'RAM (/tmp/tachyon-core/cache.db)' },
    ],
    validate: (value) => {
      const text = String(value ?? '').trim();
      if (!text || !text.startsWith('/') || !text.endsWith('cache.db')) {
        return tr(
          'Путь должен начинаться с / и заканчиваться на cache.db',
          'Path must start with / and end with cache.db',
        );
      }
      return true;
    },
  },
  {
    uciKey: 'adaptive_checkpoint_enabled',
    type: 'switch',
    labelRu: 'Сохранять профили Adaptive на внешний накопитель',
    labelEn: 'Save Adaptive Profiles to External Storage',
    descRu:
      'Сохраняет версионные снимки обученных адаптивных профилей на USB-носитель с проверкой SHA-256 (рабочий кэш остаётся в RAM).',
    descEn:
      'Saves versioned SHA-256 verified snapshots of learned adaptive profiles to external storage (working cache stays in RAM).',
    defaultValue: false,
  },
  {
    uciKey: 'adaptive_checkpoint_dir',
    type: 'text',
    labelRu: 'Каталог снимков Adaptive (внешний накопитель)',
    labelEn: 'Adaptive Checkpoints Directory (External Storage)',
    descRu:
      'Каталог на смонтированном USB-носителе (например /mnt/usb/tachyon-adaptive).',
    descEn: 'Directory on mounted external storage (e.g. /mnt/usb/tachyon-adaptive).',
    placeholder: '/mnt/usb/tachyon-adaptive',
    depends: (values) => isTruthy(values.adaptive_checkpoint_enabled),
  },
  {
    uciKey: 'adaptive_checkpoint_interval_secs',
    type: 'number',
    labelRu: 'Интервал сохранения снимков Adaptive (секунды)',
    labelEn: 'Adaptive Checkpoint Interval (seconds)',
    descRu: 'Минимальный интервал записи на накопитель (300..86400 сек, по умолчанию 1800).',
    descEn: 'Minimum interval between external storage writes (300 to 86400 s).',
    defaultValue: 1800,
    placeholder: '1800',
    min: 300,
    max: 86400,
    depends: (values) => isTruthy(values.adaptive_checkpoint_enabled),
    validate: validateRange(300, 86400, true),
  },
  {
    uciKey: '_adaptive_checkpoint_panel',
    type: 'custom',
    labelRu: 'Состояние снимков Adaptive',
    labelEn: 'Adaptive Checkpoints Status',
  },
  {
    uciKey: 'log_level',
    type: 'select',
    labelRu: 'Уровень логирования',
    labelEn: 'Log Level',
    descRu: 'Выберите уровень детализации журнала tachyon-core.',
    descEn: 'Select the log level for Tachyon Core.',
    defaultValue: 'warn',
    options: [
      { value: 'trace', labelRu: 'Trace', labelEn: 'Trace' },
      { value: 'debug', labelRu: 'Debug', labelEn: 'Debug' },
      { value: 'info', labelRu: 'Info', labelEn: 'Info' },
      { value: 'warn', labelRu: 'Warn', labelEn: 'Warn' },
      { value: 'error', labelRu: 'Error', labelEn: 'Error' },
      { value: 'fatal', labelRu: 'Fatal', labelEn: 'Fatal' },
    ],
  },
  {
    uciKey: 'webrtc_leak_protect',
    storeKey: 'webrtc_leak_protect_mode',
    type: 'select',
    labelRu: 'Защита от утечек WebRTC',
    labelEn: 'WebRTC Leak Protection',
    descRu:
      'Ограничивает STUN/TURN-пакеты в nftables для защиты реального IP-адреса при использовании WebRTC.',
    descEn:
      'Detects and drops STUN/TURN packets in nftables to prevent real IP leaks via WebRTC.',
    defaultValue: 'auto',
    options: [
      {
        value: 'auto',
        labelRu: 'Авто (при наличии секции Fail-Closed)',
        labelEn: 'Auto (while a section is Fail-Closed)',
      },
      { value: '1', labelRu: 'Вкл', labelEn: 'On' },
      { value: '0', labelRu: 'Выкл', labelEn: 'Off' },
    ],
  },
  {
    uciKey: '_webrtc_stun_exceptions_panel',
    type: 'custom',
    labelRu: 'Исключения STUN (WebRTC)',
    labelEn: 'STUN Exceptions (WebRTC)',
  },
  {
    uciKey: 'dns_doq_ech',
    type: 'switch',
    labelRu: 'Строгий ECH + DoQ DNS Enforcer',
    labelEn: 'Strict ECH + DoQ DNS Enforcer',
    descRu:
      'Принудительно направляет DNS-запросы через DoQ с Encrypted Client Hello (ECH).',
    descEn:
      'Forces Tachyon Core to tunnel DNS requests via DoQ with Encrypted Client Hello (ECH).',
    defaultValue: false,
  },
  {
    uciKey: 'qos_priority_engine',
    type: 'select',
    labelRu: 'Движок приоритета QoS (DSCP)',
    labelEn: 'QoS Priority Engine (DSCP)',
    descRu:
      'Приоритизирует DNS, VoIP/WebRTC и игры через DSCP-метки в nftables совместно с SQM (CAKE/FQ_CoDel).',
    descEn:
      'Prioritizes interactive DNS, VoIP/WebRTC and gaming via DSCP marking in nftables alongside SQM.',
    defaultValue: 'auto',
    options: [
      { value: 'auto', labelRu: 'Авто (совместно с SQM/CAKE)', labelEn: 'Auto (cooperative with SQM/CAKE)' },
      { value: '1', labelRu: 'Включён (всегда)', labelEn: 'Enabled (always prioritize)' },
      { value: '0', labelRu: 'Выключен', labelEn: 'Disabled' },
    ],
  },
  {
    uciKey: 'warp_proxy_section',
    type: 'select',
    labelRu: 'Секция прокси для генератора WARP',
    labelEn: 'WARP Generator Proxy Section',
    descRu:
      'Секция для регистрации Cloudflare WARP API при недоступности прямого WAN.',
    descEn: 'Section used for Cloudflare WARP API registration.',
    defaultValue: '',
    dynamicOptions: (ctx) =>
      sectionSelectOptions(ctx, {
        labelRu: 'По умолчанию (прямой WAN)',
        labelEn: 'Default (Direct WAN)',
      }),
  },
  {
    uciKey: '_reset_settings',
    type: 'custom',
    labelRu: 'Сбросить настройки',
    labelEn: 'Reset Settings',
    descRu:
      'Сбрасывает конфигурацию Tachyon к заводским значениям: правила, подписки и пользовательские DNS будут удалены.',
    descEn:
      'Restores factory defaults: all rules, subscriptions, and custom DNS servers will be lost.',
  },
  {
    uciKey: '_snapshots',
    type: 'custom',
    labelRu: 'Снапшоты конфигурации',
    labelEn: 'Config Snapshots',
    descRu:
      'Сохраняйте снимки рабочей конфигурации и восстанавливайте их при необходимости.',
    descEn: 'Save a snapshot of the working config and restore it later if needed.',
  },
  {
    uciKey: '_recovery_bundle',
    type: 'custom',
    labelRu: 'Пакет восстановления (Recovery Bundle)',
    labelEn: 'Recovery Bundle',
    descRu:
      'Экспорт полного пакета конфигурации с контрольными суммами SHA-256 (с опциональным исключением секретов) и проверка целостности.',
    descEn:
      'Export a complete configuration bundle with SHA-256 checksums and verify bundle integrity.',
  },
  {
    uciKey: 'clash_mode',
    type: 'combobox',
    labelRu: 'Режим маршрутизации ядра (clash_mode)',
    labelEn: 'Core Routing Mode (clash_mode)',
    descRu:
      'Начальный режим Clash API (rule, global, direct или пользовательский слаг). Во время работы переключается с дашборда без перезапуска.',
    descEn:
      'Initial Clash API mode (rule, global, direct, or a custom mode slug). Can be switched live from the dashboard without restarting.',
    placeholder: 'rule',
    defaultValue: 'rule',
    options: [
      { value: 'rule', labelRu: 'rule', labelEn: 'rule' },
      { value: 'global', labelRu: 'global', labelEn: 'global' },
      { value: 'direct', labelRu: 'direct', labelEn: 'direct' },
    ],
  },
  {
    uciKey: 'core_overlay_path',
    type: 'text',
    labelRu: 'Файл-оверлей конфигурации (--overlay)',
    labelEn: 'Config Overlay File (--overlay)',
    descRu:
      'Необязательный путь к JSON-файлу правок, накладываемому поверх сгенерированной конфигурации ядра при проверке и запуске.',
    descEn:
      'Optional JSON overlay file path merged on top of the generated core config during validation and startup.',
    placeholder: '/etc/tachyon/overlay.json',
  },
];
