import { tr } from '../../../i18n';
import {
  asText,
  isTruthy,
  tunnelSectionSelectOptions,
  validateDuration,
  validateHttpUrl,
  validateMin,
  validateTimeHHMM,
  type SettingsFieldSpec,
} from './types';

const GITHUB_TOKEN_RE = /^(?:gh[pousr]_[A-Za-z0-9_]{36,255}|github_pat_[A-Za-z0-9_]{22,255}|[A-Fa-f0-9]{40})$/;

export const UPDATES_SCHEMA: readonly SettingsFieldSpec[] = [
  {
    uciKey: 'list_update_enabled',
    type: 'switch',
    labelRu: 'Включить обновление списков',
    labelEn: 'Enable list updates',
    dynamicDesc: () => tr('Автообновление удалённых списков (.trs).', 'Auto-update remote .trs rule sets.'),
    defaultValue: true,
  },
  {
    uciKey: 'github_token',
    type: 'password',
    secret: true,
    labelRu: 'Токен GitHub API (необязательно)',
    labelEn: 'GitHub API Token (optional)',
    dynamicDesc: () => tr('Токен для снятия лимита 60 req/h GitHub API.', 'Avoid 60 req/h GitHub API rate limit.'),
    validate: (value) => {
      const text = String(value ?? '').trim();
      if (!text || text === '[REDACTED]') return true;
      return GITHUB_TOKEN_RE.test(text)
        ? true
        : tr(
            'Некорректный формат токена GitHub (ghp_…, github_pat_… или 40 hex-символов)',
            'Invalid GitHub token format (ghp_…, github_pat_…, or 40 hex chars)',
          );
    },
  },
  {
    uciKey: 'update_interval',
    type: 'text',
    labelRu: 'Частота обновления списков',
    labelEn: 'List Update Frequency',
    dynamicDesc: () => tr('Формат: 1d, 12h, 30m.', 'Format: 1d, 12h, 30m.'),
    defaultValue: '1d',
    placeholder: '1d',
    depends: (values) => isTruthy(values.list_update_enabled),
    validate: validateDuration(true),
  },
  {
    uciKey: '_update_lists_now',
    type: 'custom',
    labelRu: 'Ручное обновление списков',
    labelEn: 'Manual list update',
    dynamicDesc: () => tr('Обновить все удалённые списки сейчас.', 'Refresh all remote lists now.'),
    depends: (values) => isTruthy(values.list_update_enabled),
  },
  {
    uciKey: 'download_all_presets',
    type: 'switch',
    labelRu: 'Предзагрузить все предустановленные списки',
    labelEn: 'Pre-download all preset lists',
    dynamicDesc: () => tr('Кэшировать все встроенные списки (при запасе Flash/USB).', 'Cache all preset lists (needs free flash/USB).'),
    defaultValue: false,
    depends: (values) => isTruthy(values.list_update_enabled),
  },
  {
    uciKey: 'component_update_channel',
    type: 'select',
    labelRu: 'Канал обновлений',
    labelEn: 'Update channel',
    dynamicDesc: () => tr('Только stable или включая beta/rc.', 'Stable only or include beta/rc.'),
    defaultValue: 'auto',
    options: [
      { value: 'auto', labelRu: 'Авто (по установленной сборке)', labelEn: 'Auto (match installed build)' },
      { value: 'stable', labelRu: 'Только стабильные релизы', labelEn: 'Stable releases only' },
      { value: 'beta', labelRu: 'Beta и RC (предрелизные сборки)', labelEn: 'Beta and RC (pre-releases)' },
    ],
  },
  {
    uciKey: 'component_update_check_enabled',
    type: 'switch',
    labelRu: 'Автоматическая проверка обновлений компонентов',
    labelEn: 'Automatic component update checks',
    dynamicDesc: () => tr('Проверка новых версий компонентов.', 'Check installed components for updates.'),
    defaultValue: false,
  },
  {
    uciKey: 'component_update_check_interval',
    type: 'text',
    labelRu: 'Интервал проверки обновлений компонентов',
    labelEn: 'Component update check interval',
    dynamicDesc: () => tr('Формат: 1d, 12h, 30m.', 'Format: 1d, 12h, 30m.'),
    defaultValue: '1d',
    placeholder: '1d',
    depends: (values) => isTruthy(values.component_update_check_enabled),
    validate: validateDuration(true),
  },
  {
    uciKey: 'component_auto_update_enabled',
    type: 'switch',
    labelRu: 'Автоматическое обновление компонентов',
    labelEn: 'Automatic component updates',
    dynamicDesc: () => tr('Автозагрузка и установка новых версий.', 'Auto-download and install new versions.'),
    defaultValue: false,
    depends: (values) => isTruthy(values.component_update_check_enabled),
  },
  {
    uciKey: 'component_auto_update_mode',
    type: 'select',
    labelRu: 'Режим автообновления',
    labelEn: 'Auto-update mode',
    dynamicDesc: () => tr('Сразу после релиза или по расписанию.', 'Immediately or on schedule.'),
    defaultValue: 'immediate',
    options: [
      { value: 'immediate', labelRu: 'Сразу при выходе новой версии', labelEn: 'Immediately upon release' },
      { value: 'schedule', labelRu: 'По расписанию', labelEn: 'By schedule' },
    ],
    depends: (values) =>
      isTruthy(values.component_update_check_enabled) &&
      isTruthy(values.component_auto_update_enabled),
  },
  {
    uciKey: 'component_auto_update_time',
    type: 'text',
    labelRu: 'Время обновления по расписанию',
    labelEn: 'Scheduled auto-update time',
    dynamicDesc: () => tr('Время ЧЧ:ММ (24ч), напр. 04:00.', 'HH:MM (24h), e.g. 04:00.'),
    defaultValue: '04:00',
    placeholder: '04:00',
    depends: (values) =>
      isTruthy(values.component_update_check_enabled) &&
      isTruthy(values.component_auto_update_enabled) &&
      asText(values.component_auto_update_mode, 'immediate') === 'schedule',
    validate: validateTimeHHMM,
  },
  {
    uciKey: 'component_auto_update_window_start',
    type: 'text',
    labelRu: 'Начало окна обновлений',
    labelEn: 'Update window start',
    dynamicDesc: () => tr('Начало окна ЧЧ:ММ.', 'Window start (HH:MM).'),
    placeholder: '04:00',
    depends: (values) =>
      isTruthy(values.component_update_check_enabled) &&
      isTruthy(values.component_auto_update_enabled) &&
      asText(values.component_auto_update_mode, 'immediate') === 'schedule',
    validate: validateTimeHHMM,
  },
  {
    uciKey: 'component_auto_update_window_end',
    type: 'text',
    labelRu: 'Конец окна обновлений',
    labelEn: 'Update window end',
    dynamicDesc: () => tr('Конец окна ЧЧ:ММ (можно через полночь).', 'Window end (HH:MM).'),
    placeholder: '05:00',
    depends: (values) =>
      isTruthy(values.component_update_check_enabled) &&
      isTruthy(values.component_auto_update_enabled) &&
      asText(values.component_auto_update_mode, 'immediate') === 'schedule',
    validate: validateTimeHHMM,
  },
  {
    uciKey: 'component_auto_update_max_connections',
    type: 'number',
    labelRu: 'Макс. активных соединений',
    labelEn: 'Max active connections',
    dynamicDesc: () => tr('Пропуск выше лимита (0 — выкл).', 'Skip above limit (0 disables).'),
    defaultValue: 0,
    min: 0,
    depends: (values) =>
      isTruthy(values.component_update_check_enabled) &&
      isTruthy(values.component_auto_update_enabled) &&
      asText(values.component_auto_update_mode, 'immediate') === 'schedule',
    validate: validateMin(0, true),
  },
  {
    uciKey: 'component_auto_update_max_clients',
    type: 'number',
    labelRu: 'Макс. активных клиентов',
    labelEn: 'Max active clients',
    dynamicDesc: () => tr('Пропуск выше лимита клиентов (0 — выкл).', 'Skip above client limit (0 disables).'),
    defaultValue: 0,
    min: 0,
    depends: (values) =>
      isTruthy(values.component_update_check_enabled) &&
      isTruthy(values.component_auto_update_enabled) &&
      asText(values.component_auto_update_mode, 'immediate') === 'schedule',
    validate: validateMin(0, true),
  },
  {
    uciKey: 'component_auto_update_targets',
    type: 'multiselect',
    labelRu: 'Разрешенные компоненты для автообновления',
    labelEn: 'Eligible components for auto-update',
    dynamicDesc: () => tr('Компоненты, разрешённые для автообновления.', 'Components allowed to auto-update.'),
    defaultValue: ['all'],
    showChips: true,
    choices: [
      { value: 'all', labelRu: 'Все компоненты', labelEn: 'All components' },
      { value: 'tachyon', labelRu: 'Tachyon' },
      { value: 'tachyon-core', labelRu: 'Ядро Tachyon', labelEn: 'Tachyon Core' },
    ],
    depends: (values) =>
      isTruthy(values.component_update_check_enabled) &&
      isTruthy(values.component_auto_update_enabled),
  },
  {
    uciKey: 'component_backup_enabled',
    type: 'switch',
    labelRu: 'Сохранять резервную копию перед обновлением',
    labelEn: 'Save component backup before update',
    dynamicDesc: () => tr('Копия предыдущей версии для отката.', 'Keep previous binary/package for rollback.'),
    defaultValue: false,
  },
  {
    uciKey: 'latency_test_url',
    type: 'combobox',
    labelRu: 'URL для теста задержки',
    labelEn: 'Latency test URL',
    dynamicDesc: () => tr('URL по умолчанию для замера задержки.', 'Default URL for latency probes.'),
    defaultValue: 'https://www.gstatic.com/generate_204',
    placeholder: 'https://www.gstatic.com/generate_204',
    options: [
      { value: 'https://www.gstatic.com/generate_204', labelRu: 'Google (gstatic.com/generate_204)' },
      { value: 'https://cp.cloudflare.com/generate_204', labelRu: 'Cloudflare (cp.cloudflare.com/generate_204)' },
      { value: 'https://connectivitycheck.gstatic.com/generate_204', labelRu: 'Android (connectivitycheck.gstatic.com/generate_204)' },
      { value: 'https://captive.apple.com', labelRu: 'Apple (captive.apple.com)' },
      { value: 'https://connectivity-check.ubuntu.com', labelRu: 'Ubuntu (connectivity-check.ubuntu.com)' },
    ],
    validate: validateHttpUrl(true),
  },
  {
    uciKey: 'latency_test_mode',
    type: 'select',
    labelRu: 'Режим замера задержки (пинга)',
    labelEn: 'Latency Measurement Mode',
    dynamicDesc: () => tr('Standard: handshake + HEAD. KeepAlive: тёплый TLS-запрос.', 'Standard: handshake + HEAD. KeepAlive: warm TLS request.'),
    defaultValue: 'standard',
    options: [
      { value: 'standard', labelRu: 'Стандартный (рукопожатие + HTTP HEAD)', labelEn: 'Standard (Handshake + HTTP HEAD)' },
      { value: 'keepalive', labelRu: 'KeepAlive / тёплая задержка (установленная сессия)', labelEn: 'KeepAlive / Warm Latency (Established Session)' },
    ],
  },
  {
    uciKey: 'download_lists_via_proxy',
    type: 'switch',
    labelRu: 'Загружать списки через секцию',
    labelEn: 'Download lists through a section',
    dynamicDesc: () => tr('Загружать списки правил через секцию.', 'Download rule lists via section.'),
    defaultValue: false,
  },
  {
    uciKey: 'download_lists_via_proxy_section',
    type: 'select',
    labelRu: 'Загружать списки через',
    labelEn: 'Download lists through',
    dynamicOptions: (ctx) =>
      tunnelSectionSelectOptions(ctx, { labelRu: '— Выберите секцию —', labelEn: '— Select section —' }),
    depends: (values) => isTruthy(values.download_lists_via_proxy),
    validate: (value, values) => {
      if (isTruthy(values.download_lists_via_proxy) && !String(value ?? '').trim()) {
        return tr('Выберите секцию для загрузки списков', 'Select a section for downloading lists');
      }
      return true;
    },
  },
  {
    uciKey: 'download_components_via_proxy',
    type: 'switch',
    labelRu: 'Загружать компоненты через секцию',
    labelEn: 'Download components through a section',
    dynamicDesc: () => tr('Загружать обновления компонентов через секцию.', 'Download component updates via section.'),
    defaultValue: false,
  },
  {
    uciKey: 'download_components_via_proxy_section',
    type: 'select',
    labelRu: 'Загружать компоненты через',
    labelEn: 'Download components through',
    dynamicOptions: (ctx) =>
      tunnelSectionSelectOptions(ctx, { labelRu: '— Выберите секцию —', labelEn: '— Select section —' }),
    depends: (values) => isTruthy(values.download_components_via_proxy),
    validate: (value, values) => {
      if (isTruthy(values.download_components_via_proxy) && !String(value ?? '').trim()) {
        return tr('Выберите секцию для загрузки компонентов', 'Select a section for downloading components');
      }
      return true;
    },
  },
  {
    uciKey: 'scheduled_core_restart_enabled',
    type: 'switch',
    labelRu: 'Перезапуск ядра по расписанию',
    labelEn: 'Scheduled core restart',
    dynamicDesc: () => tr('Ежедневный плановый перезапуск tachyon-core.', 'Daily scheduled tachyon-core restart.'),
    defaultValue: false,
  },
  {
    uciKey: 'scheduled_core_restart_time',
    type: 'text',
    labelRu: 'Время планового перезапуска',
    labelEn: 'Scheduled restart time',
    dynamicDesc: () => tr('Время ЧЧ:ММ (24ч), напр. 04:30.', 'HH:MM (24h), e.g. 04:30.'),
    defaultValue: '04:30',
    placeholder: '04:30',
    depends: (values) => isTruthy(values.scheduled_core_restart_enabled),
    validate: validateTimeHHMM,
  },
];
