import { tr } from '../../../i18n';
import {
  isTruthy,
  tunnelSectionSelectOptions,
  validateRange,
  type SettingsFieldSpec,
} from './types';

export const ADVANCED_SCHEMA: readonly SettingsFieldSpec[] = [
  {
    uciKey: 'lite_mode',
    type: 'switch',
    labelRu: 'Tachyon Lite (Эко-режим для слабых MIPS/MIPSEL роутеров)',
    labelEn: 'Tachyon Lite (Eco Mode for Low-Power MIPS/MIPSEL Routers)',
    dynamicDesc: () => tr('Низкий приоритет ядра, короче таймауты и реже пробы.', 'Lower core priority, tighter timeouts, fewer probes.'),
    defaultValue: false,
  },
  {
    uciKey: 'dont_touch_dhcp',
    type: 'switch',
    labelRu: 'Не трогайте мой DHCP!',
    labelEn: 'Dont Touch My DHCP!',
    dynamicDesc: () => tr('Не менять настройки DHCP-сервера.', 'Leave DHCP configuration untouched.'),
    defaultValue: false,
  },
  {
    uciKey: 'section_failover_enabled',
    type: 'switch',
    labelRu: 'Авто-failover прокси-секций',
    labelEn: 'Auto-failover of proxy sections',
    dynamicDesc: () => tr('Переход на резервную секцию при сбоях.', 'Fail over to backup section on errors.'),
    defaultValue: false,
  },
  {
    uciKey: 'section_failover_threshold',
    type: 'number',
    labelRu: 'Порог срабатывания failover',
    labelEn: 'Failover failure threshold',
    dynamicDesc: () => tr('Неудачных проверок до смены секции.', 'Failed probes before switching.'),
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
    labelRu: 'Путь к файлу конфигурации',
    labelEn: 'Config File Path',
    dynamicDesc: () => tr('Путь к конфигу tachyon-core (Flash или RAM).', 'Active tachyon-core config path (Flash or RAM).'),
    defaultValue: '/etc/tachyon/tachyon.yaml',
    options: [
      { value: '/etc/tachyon/tachyon.yaml', labelRu: 'Flash (/etc/tachyon/tachyon.yaml)' },
      { value: '/tmp/tachyon-core/tachyon.yaml', labelRu: 'RAM (/tmp/tachyon-core/tachyon.yaml)' },
      { value: '/etc/tachyon-core/config.json', labelRu: 'Flash (/etc/tachyon-core/config.json, legacy)' },
      { value: '/tmp/tachyon-core/config.json', labelRu: 'RAM (/tmp/tachyon-core/config.json, legacy)' },
    ],
  },
  {
    uciKey: 'cache_path',
    type: 'combobox',
    labelRu: 'Путь к файлу кэша',
    labelEn: 'Cache File Path',
    dynamicDesc: () => tr('Путь к cache.db (для Flash лучше /tmp/tachyon-core/cache.db).', 'cache.db path (/tmp/tachyon-core/cache.db spares flash).'),
    defaultValue: '/tmp/tachyon-core/cache.db',
    placeholder: '/tmp/tachyon-core/cache.db',
    options: [
      { value: '/usr/share/tachyon-core/cache.db', labelRu: 'Flash (/usr/share/tachyon-core/cache.db)' },
      { value: '/tmp/tachyon-core/cache.db', labelRu: 'RAM (/tmp/tachyon-core/cache.db)' },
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
    dynamicDesc: () => tr('Снимки профилей Adaptive на USB с SHA-256.', 'Versioned SHA-256 Adaptive snapshots on USB.'),
    defaultValue: false,
  },
  {
    uciKey: 'adaptive_checkpoint_dir',
    type: 'text',
    labelRu: 'Каталог снимков Adaptive (внешний накопитель)',
    labelEn: 'Adaptive Checkpoints Directory (External Storage)',
    dynamicDesc: () => tr('Каталог на USB (напр. /mnt/usb/tachyon-adaptive).', 'Mounted USB directory (e.g. /mnt/usb/tachyon-adaptive).'),
    placeholder: '/mnt/usb/tachyon-adaptive',
    depends: (values) => isTruthy(values.adaptive_checkpoint_enabled),
    validate: (value) => {
      const text = String(value ?? '').trim();
      if (!text) return true;
      if (!text.startsWith('/')) {
        return tr('Путь должен быть абсолютным (начинаться с /)', 'Path must be absolute (start with /)');
      }
      if (text.includes('..')) {
        return tr('Путь не должен содержать ..', 'Path must not contain ..');
      }
      return true;
    },
  },
  {
    uciKey: 'adaptive_checkpoint_interval_secs',
    type: 'number',
    labelRu: 'Интервал сохранения снимков Adaptive (секунды)',
    labelEn: 'Adaptive Checkpoint Interval (seconds)',
    dynamicDesc: () => tr('Интервал записи, 300..86400 с (по умолчанию 1800).', 'Write interval, 300..86400 s (default 1800).'),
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
    dynamicDesc: () => tr('Уровень журнала tachyon-core.', 'Tachyon Core log level.'),
    defaultValue: 'warn',
    options: [
      { value: 'trace', labelRu: 'Trace' },
      { value: 'debug', labelRu: 'Debug' },
      { value: 'info', labelRu: 'Info' },
      { value: 'warn', labelRu: 'Warn' },
      { value: 'error', labelRu: 'Error' },
      { value: 'fatal', labelRu: 'Fatal' },
    ],
  },
  {
    uciKey: 'webrtc_leak_protect',
    storeKey: 'webrtc_leak_protect_mode',
    type: 'select',
    labelRu: 'Защита от утечек WebRTC',
    labelEn: 'WebRTC Leak Protection',
    dynamicDesc: (ctx) => {
      const base = tr(
        'Блокировка STUN/TURN в nftables против утечек IP через WebRTC.',
        'Drop STUN/TURN in nftables to prevent WebRTC IP leaks.',
      );
      if (ctx.failClosedSections && ctx.failClosedSections.length > 0) {
        return `${base} ${tr(
          `В режиме «Авто» защита сейчас включена (Fail-Closed: ${ctx.failClosedSections.join(', ')}).`,
          `In Auto mode protection is ON now (Fail-Closed: ${ctx.failClosedSections.join(', ')}).`,
        )}`;
      }
      return base;
    },
    defaultValue: 'auto',
    options: [
      {
        value: 'auto',
        labelRu: 'Авто (включено, пока есть секция с Fail-Closed)',
        labelEn: 'Auto (on while a section is Fail-Closed)',
      },
      { value: '1', labelRu: 'Вкл.', labelEn: 'On' },
      { value: '0', labelRu: 'Выкл.', labelEn: 'Off' },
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
    dynamicDesc: () => tr('Принудительный DoQ с ECH.', 'Force DNS over DoQ with ECH.'),
    defaultValue: false,
  },
  {
    uciKey: 'qos_priority_engine',
    type: 'select',
    labelRu: 'Движок приоритета QoS (DSCP)',
    labelEn: 'QoS Priority Engine (DSCP)',
    dynamicDesc: () => tr('DSCP-метки для DNS, VoIP и игр совместно с SQM.', 'DSCP marking for DNS, VoIP, gaming with SQM.'),
    defaultValue: 'auto',
    options: [
      { value: 'auto', labelRu: 'Авто (кооперация с SQM/CAKE)', labelEn: 'Auto (cooperative with SQM/CAKE)' },
      { value: '1', labelRu: 'Включено (всегда повышать приоритет)', labelEn: 'Enabled (always prioritize)' },
      { value: '0', labelRu: 'Отключено', labelEn: 'Disabled' },
    ],
  },
  {
    uciKey: 'warp_proxy_section',
    type: 'select',
    labelRu: 'Секция прокси для генератора WARP',
    labelEn: 'WARP Generator Proxy Section',
    dynamicDesc: () => tr('Секция регистрации Cloudflare WARP API.', 'Section for Cloudflare WARP API registration.'),
    defaultValue: '',
    dynamicOptions: (ctx) => [
      ...tunnelSectionSelectOptions(
        {
          ...ctx,
          sections: ctx.sections.filter((s) => {
            const en = (s as { enabled?: boolean | string }).enabled;
            return en !== false && en !== '0';
          }),
        },
        {
          labelRu: 'По умолчанию (прямой WAN)',
          labelEn: 'Default (Direct WAN)',
        },
      ),
      { value: 'direct', label: tr('Напрямую (direct)', 'Direct (direct)') },
      ...ctx.interfaces.map((iface) => ({
        value: `netif:${iface}`,
        label: `Interface: ${iface}`,
      })),
    ],
  },
  {
    uciKey: '_reset_settings',
    type: 'custom',
    labelRu: 'Сбросить настройки',
    labelEn: 'Reset Settings',
    dynamicDesc: () => tr('Сброс настроек, правил и подписок к заводским.', 'Reset settings, rules, and subscriptions to defaults.'),
  },
  {
    uciKey: '_snapshots',
    type: 'custom',
    labelRu: 'Снапшоты конфигурации',
    labelEn: 'Config Snapshots',
    dynamicDesc: () => tr('Снимки рабочей конфигурации и восстановление.', 'Save and restore working config snapshots.'),
  },
  {
    uciKey: '_recovery_bundle',
    type: 'custom',
    labelRu: 'Пакет восстановления (Recovery Bundle)',
    labelEn: 'Recovery Bundle',
    dynamicDesc: () =>
      tr(
        'Выборочный экспорт, проверка и восстановление конфигурации в YAML (SHA-256).',
        'Selective YAML backup, verification, and restore (SHA-256).',
      ),
  },
  {
    uciKey: 'clash_mode',
    type: 'combobox',
    labelRu: 'Режим маршрутизации ядра (clash_mode)',
    labelEn: 'Core Routing Mode (clash_mode)',
    dynamicDesc: () => tr('Начальный режим Clash API (rule, global, direct или свой).', 'Initial Clash API mode (rule, global, direct, or custom).'),
    placeholder: 'rule',
    defaultValue: 'rule',
    options: [
      { value: 'rule', labelRu: 'rule' },
      { value: 'global', labelRu: 'global' },
      { value: 'direct', labelRu: 'direct' },
    ],
  },
  {
    uciKey: 'core_overlay_path',
    type: 'text',
    labelRu: 'Файл-оверлей конфигурации (--overlay)',
    labelEn: 'Config Overlay File (--overlay)',
    dynamicDesc: () => tr('JSON-оверлей поверх конфигурации ядра.', 'Optional JSON overlay merged onto generated core config.'),
    placeholder: '/etc/tachyon/overlay.json',
  },
];
