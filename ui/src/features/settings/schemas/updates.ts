import { tr } from '../../../i18n';
import {
  asText,
  isTruthy,
  sectionSelectOptions,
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
    descRu: 'Автоматическое обновление удалённых списков и наборов правил (.trs).',
    descEn: 'Enable automatic updates for remote lists and rule sets (.trs).',
    defaultValue: true,
  },
  {
    uciKey: 'github_token',
    type: 'password',
    secret: true,
    labelRu: 'Токен GitHub API (необязательно)',
    labelEn: 'GitHub API Token (optional)',
    descRu:
      'Персональный токен для снятия ограничения 60 запросов/час GitHub API при проверке обновлений.',
    descEn:
      'Personal access token to avoid the 60 req/hour GitHub API limit during update checks.',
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
    descRu: 'Формат длительности: например 1d, 12h или 30m.',
    descEn: 'Use duration format like 1d, 12h or 30m.',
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
    descRu: 'Немедленно загрузить и обновить все удалённые списки и наборы правил.',
    descEn: 'Force immediate download and refresh of all remote lists and rule sets.',
    depends: (values) => isTruthy(values.list_update_enabled),
  },
  {
    uciKey: 'download_all_presets',
    type: 'switch',
    labelRu: 'Предзагрузить все предустановленные списки',
    labelEn: 'Pre-download all preset lists',
    descRu:
      'Кэширует все встроенные списки и базы. Рекомендуется при наличии свободного места или USB-накопителя.',
    descEn:
      'Cache all built-in lists and databases. Recommended when extra flash or USB storage is available.',
    defaultValue: false,
    depends: (values) => isTruthy(values.list_update_enabled),
  },
  {
    uciKey: 'component_update_channel',
    type: 'select',
    labelRu: 'Канал обновлений',
    labelEn: 'Update channel',
    descRu:
      'Получать только стабильные релизы или также пре-релизы beta и rc.',
    descEn:
      'Choose whether to receive stable releases only or include beta and RC pre-releases.',
    defaultValue: 'auto',
    options: [
      { value: 'auto', labelRu: 'Авто (под установленную сборку)', labelEn: 'Auto (match installed build)' },
      { value: 'stable', labelRu: 'Только стабильные релизы', labelEn: 'Stable releases only' },
      { value: 'beta', labelRu: 'Beta и RC (пре-релизы)', labelEn: 'Beta and RC (pre-releases)' },
    ],
  },
  {
    uciKey: 'component_update_check_enabled',
    type: 'switch',
    labelRu: 'Автоматическая проверка обновлений компонентов',
    labelEn: 'Automatic component update checks',
    descRu: 'Периодически проверять наличие новых версий установленных компонентов.',
    descEn: 'Automatically check installed components for new versions.',
    defaultValue: true,
  },
  {
    uciKey: 'component_update_check_interval',
    type: 'text',
    labelRu: 'Интервал проверки обновлений компонентов',
    labelEn: 'Component update check interval',
    descRu: 'Формат длительности: например 1d, 12h или 30m.',
    descEn: 'Use duration format like 1d, 12h or 30m.',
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
    descRu: 'Автоматически загружать и устанавливать новые версии компонентов.',
    descEn: 'Automatically download and install new versions of components.',
    defaultValue: false,
    depends: (values) => isTruthy(values.component_update_check_enabled),
  },
  {
    uciKey: 'component_auto_update_mode',
    type: 'select',
    labelRu: 'Режим автообновления',
    labelEn: 'Auto-update mode',
    descRu: 'Устанавливать сразу после выхода релиза или по расписанию.',
    descEn: 'Install immediately upon release or on a maintenance schedule.',
    defaultValue: 'immediate',
    options: [
      { value: 'immediate', labelRu: 'Сразу после выхода', labelEn: 'Immediately upon release' },
      { value: 'schedule', labelRu: 'По расписанию', labelEn: 'By schedule' },
    ],
    depends: (values) => isTruthy(values.component_auto_update_enabled),
  },
  {
    uciKey: 'component_auto_update_time',
    type: 'text',
    labelRu: 'Время обновления по расписанию',
    labelEn: 'Scheduled auto-update time',
    descRu: 'Время суток в формате ЧЧ:ММ (24ч), например 04:00.',
    descEn: 'Time of day in HH:MM (24h) format, e.g. 04:00.',
    defaultValue: '04:00',
    placeholder: '04:00',
    depends: (values) =>
      isTruthy(values.component_auto_update_enabled) &&
      asText(values.component_auto_update_mode, 'immediate') === 'schedule',
    validate: validateTimeHHMM,
  },
  {
    uciKey: 'component_auto_update_window_start',
    type: 'text',
    labelRu: 'Начало окна обновлений',
    labelEn: 'Update window start',
    descRu:
      'Начало ежедневного окна в формате ЧЧ:ММ. Если пусто — используется время выше.',
    descEn: 'Start of the daily update window in HH:MM.',
    placeholder: '04:00',
    depends: (values) =>
      isTruthy(values.component_auto_update_enabled) &&
      asText(values.component_auto_update_mode, 'immediate') === 'schedule',
    validate: validateTimeHHMM,
  },
  {
    uciKey: 'component_auto_update_window_end',
    type: 'text',
    labelRu: 'Конец окна обновлений',
    labelEn: 'Update window end',
    descRu:
      'Окончание окна в формате ЧЧ:ММ. Если раньше начала — окно переходит через полночь.',
    descEn: 'End of the daily update window in HH:MM.',
    placeholder: '05:00',
    depends: (values) =>
      isTruthy(values.component_auto_update_enabled) &&
      asText(values.component_auto_update_mode, 'immediate') === 'schedule',
    validate: validateTimeHHMM,
  },
  {
    uciKey: 'component_auto_update_max_connections',
    type: 'number',
    labelRu: 'Макс. активных соединений',
    labelEn: 'Max active connections',
    descRu:
      'Пропускать плановое обновление, если активных соединений больше указанного. 0 — без ограничения.',
    descEn: 'Skip scheduled updates above this active connection count. 0 disables.',
    defaultValue: 0,
    min: 0,
    depends: (values) =>
      isTruthy(values.component_auto_update_enabled) &&
      asText(values.component_auto_update_mode, 'immediate') === 'schedule',
    validate: validateMin(0, true),
  },
  {
    uciKey: 'component_auto_update_max_clients',
    type: 'number',
    labelRu: 'Макс. активных клиентов',
    labelEn: 'Max active clients',
    descRu:
      'Пропускать плановое обновление при числе активных клиентов LAN выше лимита. 0 — без ограничения.',
    descEn: 'Skip scheduled updates above this active LAN client count. 0 disables.',
    defaultValue: 0,
    min: 0,
    depends: (values) =>
      isTruthy(values.component_auto_update_enabled) &&
      asText(values.component_auto_update_mode, 'immediate') === 'schedule',
    validate: validateMin(0, true),
  },
  {
    uciKey: 'component_auto_update_targets',
    type: 'multiselect',
    labelRu: 'Разрешенные компоненты для автообновления',
    labelEn: 'Eligible components for auto-update',
    descRu: 'Выберите компоненты, разрешённые для автоматического обновления.',
    descEn: 'Select components permitted to update automatically.',
    showChips: true,
    choices: [
      { value: 'all', labelRu: 'Все компоненты', labelEn: 'All components' },
      { value: 'tachyon', labelRu: 'Tachyon', labelEn: 'Tachyon' },
      { value: 'tachyon-core', labelRu: 'Tachyon Core', labelEn: 'Tachyon Core' },
      { value: 'luci_app_tachyon', labelRu: 'LuCI Web UI', labelEn: 'LuCI Web UI' },
    ],
    depends: (values) => isTruthy(values.component_auto_update_enabled),
  },
  {
    uciKey: 'component_backup_enabled',
    type: 'switch',
    labelRu: 'Сохранять резервную копию перед обновлением',
    labelEn: 'Save component backup before update',
    descRu:
      'Хранить предыдущий рабочий бинарник/пакет на флеш для быстрого офлайн-отката.',
    descEn: 'Keep the previous working binary/package for offline rollback.',
    defaultValue: false,
  },
  {
    uciKey: 'latency_test_url',
    type: 'combobox',
    labelRu: 'URL для теста задержки',
    labelEn: 'Latency test URL',
    descRu: 'Адрес по умолчанию для проверки доступности и задержки серверов.',
    descEn: 'Default address for checking server availability and latency.',
    defaultValue: 'https://www.gstatic.com/generate_204',
    placeholder: 'https://www.gstatic.com/generate_204',
    options: [
      { value: 'https://www.gstatic.com/generate_204', labelRu: 'Google (gstatic.com/generate_204)', labelEn: 'Google (gstatic.com/generate_204)' },
      { value: 'https://cp.cloudflare.com/generate_204', labelRu: 'Cloudflare (cp.cloudflare.com/generate_204)', labelEn: 'Cloudflare (cp.cloudflare.com/generate_204)' },
      { value: 'https://connectivitycheck.gstatic.com/generate_204', labelRu: 'Android (connectivitycheck.gstatic.com/generate_204)', labelEn: 'Android (connectivitycheck.gstatic.com/generate_204)' },
    ],
    validate: validateHttpUrl(true),
  },
  {
    uciKey: 'latency_test_mode',
    type: 'select',
    labelRu: 'Режим замера задержки (пинга)',
    labelEn: 'Latency Measurement Mode',
    descRu:
      'Стандартный измеряет полное рукопожатие + HTTP HEAD. KeepAlive измеряет второй запрос поверх установленной TLS-сессии.',
    descEn:
      'Standard measures full handshake + HTTP HEAD. KeepAlive measures the 2nd request over an established TLS session.',
    defaultValue: 'standard',
    options: [
      { value: 'standard', labelRu: 'Стандартный (Handshake + HTTP HEAD)', labelEn: 'Standard (Handshake + HTTP HEAD)' },
      { value: 'keepalive', labelRu: 'KeepAlive / Warm Latency', labelEn: 'KeepAlive / Warm Latency' },
    ],
  },
  {
    uciKey: 'download_lists_via_proxy',
    type: 'switch',
    labelRu: 'Загружать списки через секцию',
    labelEn: 'Download lists through a section',
    descRu: 'Загружать удалённые списки и наборы правил через выбранную секцию.',
    descEn: 'Download remote lists and rule sets via the selected section.',
    defaultValue: false,
  },
  {
    uciKey: 'download_lists_via_proxy_section',
    type: 'select',
    labelRu: 'Загружать списки через',
    labelEn: 'Download lists through',
    dynamicOptions: (ctx) =>
      sectionSelectOptions(ctx, { labelRu: '— Выберите секцию —', labelEn: '— Select section —' }),
    depends: (values) => isTruthy(values.download_lists_via_proxy),
  },
  {
    uciKey: 'download_components_via_proxy',
    type: 'switch',
    labelRu: 'Загружать компоненты через секцию',
    labelEn: 'Download components through a section',
    descRu: 'Загружать пакеты компонентов через выбранную секцию.',
    descEn: 'Download component packages via the selected section.',
    defaultValue: false,
  },
  {
    uciKey: 'download_components_via_proxy_section',
    type: 'select',
    labelRu: 'Загружать компоненты через',
    labelEn: 'Download components through',
    dynamicOptions: (ctx) =>
      sectionSelectOptions(ctx, { labelRu: '— Выберите секцию —', labelEn: '— Select section —' }),
    depends: (values) => isTruthy(values.download_components_via_proxy),
  },
];
