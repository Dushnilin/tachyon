/* @tachyon-full-only:start */
import { useCallback, useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import { SchemaForm, type SchemaField } from '../../components/SchemaForm';
import { tr, useLang } from '../../i18n';
import { useAppSelector } from '../../store/appStore';
import { draftStore, useDraft } from '../../store/draftStore';
import { showToast } from '../../store/toastStore';
import type { ScreenProps } from '../../shell/screenRegistry';
import '../../styles/settings.css';

interface DiagCheck {
  id?: string;
  name?: string;
  title?: string;
  ok?: boolean;
  passed?: boolean;
  detail?: string;
  message?: string;
}

const NOTIFY_KEYS: Array<{ key: string; ru: string; en: string; descRu: string; descEn: string }> = [
  {
    key: 'notify_crash',
    ru: 'Сбой ядра',
    en: 'Core crash',
    descRu: 'Отправлять уведомление в Telegram, если Tachyon Core или правила nftables аварийно завершились и были восстановлены.',
    descEn: 'Send a Telegram notification if Tachyon Core or nftables rules crash and get auto-restored.',
  },
  {
    key: 'notify_restart',
    ru: 'Перезапуск ядра',
    en: 'Core restart',
    descRu: 'Отправлять уведомление при перезапуске службы Tachyon сторожевым таймером watchdog.',
    descEn: 'Send a Telegram notification if the Tachyon service is restarted by the watchdog.',
  },
  {
    key: 'notify_server_switch',
    ru: 'Переключение сервера',
    en: 'Server switch',
    descRu: 'Отправлять уведомление, когда группа URLTest переключается на другой сервер.',
    descEn: 'Send a Telegram notification when a URLTest group switches to a new server.',
  },
  {
    key: 'notify_subscription',
    ru: 'Обновление подписок',
    en: 'Subscription updates',
    descRu: 'Отправлять уведомление при успешном обновлении прокси-подписок.',
    descEn: 'Send a Telegram notification when proxy subscriptions are successfully updated.',
  },
  {
    key: 'notify_cert',
    ru: 'Сертификаты TLS',
    en: 'TLS certificates',
    descRu: 'Отправлять уведомление, если срок действия SSL/TLS-сертификатов скоро истекает.',
    descEn: 'Send a Telegram notification if SSL/TLS certificates are close to expiration.',
  },
  {
    key: 'notify_dns_leak',
    ru: 'Утечка DNS',
    en: 'DNS leak alerts',
    descRu: 'Отправлять уведомление при обнаружении потенциальной утечки DNS.',
    descEn: 'Send a Telegram notification if a potential DNS leak is detected.',
  },
  {
    key: 'notify_auto_update',
    ru: 'Автообновление',
    en: 'Auto-update',
    descRu: 'Отправлять уведомление после автоматического обновления компонентов.',
    descEn: 'Send a Telegram notification when components are automatically updated.',
  },
  {
    key: 'notify_smart_detect',
    ru: 'Smart Detect',
    en: 'Smart Detect',
    descRu: 'Отправлять сообщение при автоматическом добавлении домена через Smart Detect.',
    descEn: 'Send a Telegram notification when Smart Detect automatically adds a domain.',
  },
  {
    key: 'notify_failover',
    ru: 'Отказоустойчивость секций',
    en: 'Section failover',
    descRu: 'Отправлять уведомление при срабатывании Failover или политики отказа Fail Policy.',
    descEn: 'Send a Telegram notification when Failover or Fail Policy triggers.',
  },
  {
    key: 'notify_wan',
    ru: 'Изменения WAN',
    en: 'WAN changes',
    descRu: 'Отправлять сообщение при изменении состояния интерфейсов WAN, WAN Failover и попытках восстановления шлюза.',
    descEn: 'Send a Telegram notification on WAN interface up/down events, WAN Failover, and gateway recovery.',
  },
  {
    key: 'notify_update_available',
    ru: 'Доступные обновления',
    en: 'Available updates',
    descRu: 'Отправлять сообщение в Telegram при обнаружении новых версий компонентов.',
    descEn: 'Send a Telegram notification when component updates become available.',
  },
  {
    key: 'notify_parental',
    ru: 'Квоты и расписания',
    en: 'Quotas & schedules',
    descRu: 'Отправлять сообщения при превышении квот устройств, гостевого режима и срабатывании расписаний.',
    descEn: 'Send Telegram notifications for device/guest quota events and schedule activity.',
  },
  {
    key: 'notify_route_alert',
    ru: 'Алерты маршрутизации',
    en: 'Route alerts',
    descRu: 'Отправлять уведомление о сбоях связи с API Telegram-бота.',
    descEn: 'Send a Telegram notification on Bot API route connectivity alerts.',
  },
  {
    key: 'notify_fleet',
    ru: 'Мультироутер (Fleet)',
    en: 'Fleet status',
    descRu: 'Отправлять алерты о доступности и состоянии удалённых роутеров.',
    descEn: 'Send Telegram notifications when managed fleet routers go offline or recover.',
  },
  {
    key: 'notify_honeypot',
    ru: 'События Honeypot',
    en: 'Honeypot events',
    descRu: 'Отправлять уведомление при срабатывании ловушек и сканировании портов.',
    descEn: 'Send a Telegram notification on honeypot triggers and port scan probes.',
  },
];

function validateHourOrTimeOption(value: unknown): true | string {
  const raw = String(value ?? '').trim();
  if (!raw) return true;
  if (/^[0-9]{1,2}$/.test(raw)) {
    const hour = parseInt(raw, 10);
    if (hour >= 0 && hour <= 23) return true;
  }
  if (/^([01]?\d|2[0-3]):[0-5]\d$/.test(raw)) return true;
  return tr(
    'Укажите час (0–23) или время ЧЧ:ММ (например 23:00)',
    'Enter an hour (0–23) or time HH:MM (e.g. 23:00)',
  );
}

function isEnabledFlag(val: unknown): boolean {
  return val === true || val === 1 || val === '1' || val === 'true';
}

export default function TelegramView(_props: ScreenProps) {
  useLang();
  useDraft();
  const rawSections = useAppSelector((s) => s.store?.sections);
  const [status, setStatus] = useState<Record<string, unknown> | null>(null);
  const [diagChecks, setDiagChecks] = useState<DiagCheck[]>([]);
  const [diagUsername, setDiagUsername] = useState('');
  const [testMessage, setTestMessage] = useState('');
  const [busy, setBusy] = useState(false);

  const loadStatus = useCallback(async () => {
    try {
      setStatus(await endpoints.telegram.status());
    } catch {
      setStatus(null);
    }
  }, []);

  useEffect(() => {
    void loadStatus();
    const timer = window.setInterval(() => {
      if (typeof document === 'undefined' || !document.hidden) {
        void loadStatus();
      }
    }, 10_000);
    return () => window.clearInterval(timer);
  }, [loadStatus]);

  const runAction = async (action: 'start' | 'stop' | 'restart') => {
    setBusy(true);
    try {
      await endpoints.telegram.action(action);
      await loadStatus();
      showToast(tr(`Команда выполнена: ${action}`, `Action done: ${action}`), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка Telegram-бота', 'Telegram bot error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const runTest = async () => {
    setBusy(true);
    try {
      const msg = testMessage.trim();
      await endpoints.telegram.test(msg ? { message: msg } : {});
      showToast(tr('Тестовое уведомление отправлено', 'Test notification sent'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка отправки теста', 'Test send failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const runDiagnose = async () => {
    setBusy(true);
    try {
      const resp = await endpoints.telegram.diagnose();
      const checks = Array.isArray(resp.checks) ? (resp.checks as DiagCheck[]) : [];
      setDiagChecks(checks);
      setDiagUsername(String(resp.bot_username ?? resp.username ?? '').trim());
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка диагностики', 'Diagnostics failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const sectionOptions = useMemo(() => {
    const blocked = new Set(['block', 'direct', 'bypass', 'hosts', 'dns']);
    const arr = Array.isArray(rawSections)
      ? (rawSections as Array<{ id?: string; label?: string; action?: string; enabled?: boolean }>)
      : [];
    return [
      { value: '', label: tr('По умолчанию (внутренний прокси)', 'Default (service proxy)') },
      { value: 'direct', label: tr('Прямой WAN (без прокси)', 'Direct WAN (no proxy)') },
      { value: 'fallback_socks', label: tr('Резервный SOCKS5 прокси', 'Fallback SOCKS5 Proxy') },
      ...arr
        .filter(
          (s) =>
            s &&
            typeof s.id === 'string' &&
            s.enabled !== false &&
            (!s.action || !blocked.has(String(s.action).toLowerCase())),
        )
        .map((s) => ({ value: String(s.id), label: String(s.label ?? s.id) })),
    ];
  }, [rawSections]);

  const rawValues = draftStore.getScopeValues('telegram');
  const formValues: Record<string, unknown> = {
    ...rawValues,
    admin_ids: Array.isArray(rawValues.admin_ids)
      ? (rawValues.admin_ids as Array<string | number>).map((v) => String(v))
      : [],
  };
  for (const item of NOTIFY_KEYS) {
    if (formValues[item.key] === undefined || formValues[item.key] === null) {
      formValues[item.key] = true;
    }
  }
  if (
    formValues.quiet_hours_critical_bypass === undefined ||
    formValues.quiet_hours_critical_bypass === null
  ) {
    formValues.quiet_hours_critical_bypass = true;
  }

  const isBotEnabled = (vals: Record<string, unknown>) => isEnabledFlag(vals.enabled);
  const configuredToken = Boolean(status?.configured) || rawValues.bot_token === '[REDACTED]';

  const notifyFields: SchemaField[] = NOTIFY_KEYS.map((item): SchemaField => ({
    key: item.key,
    type: 'switch',
    depends: isBotEnabled,
    label: tr(item.ru, item.en),
    description: tr(item.descRu, item.descEn),
  }));

  const fields: SchemaField[] = [
    {
      key: 'enabled',
      type: 'switch',
      label: tr('Включить Telegram-бота', 'Enable Telegram Bot'),
      description: tr(
        'Фоновый бот для уведомлений о состоянии роутера и удалённого управления.',
        'Background bot for router alerts and remote management.',
      ),
    },
    {
      key: 'bot_token',
      type: 'password',
      secret: true,
      label: tr('Токен Telegram-бота', 'Telegram Bot Token'),
      description: tr(
        'Никогда не передаётся обратно в открытом виде.',
        'Never echoed back in plaintext.',
      ),
      validate: (val, vals) => {
        if (!isBotEnabled(vals)) return true;
        if (configuredToken && (!val || val === '[REDACTED]')) return true;
        if (!String(val ?? '').trim()) {
          return tr('Укажите токен бота', 'Bot token is required');
        }
        return true;
      },
    },
    {
      key: 'admin_ids',
      type: 'dynlist',
      label: tr('Chat ID администраторов', 'Administrator Chat IDs'),
      description: tr(
        'Список Telegram User ID с правами управления ботом (по одному ID на элемент).',
        'List of Telegram User IDs allowed to control the bot (one ID per item).',
      ),
      placeholder: '123456789',
      validate: (val, vals) => {
        if (!isBotEnabled(vals)) return true;
        if (typeof val === 'string') {
          if (!val.trim()) return true;
          return /^-?[0-9]+$/.test(val.trim())
            ? true
            : tr('Admin ID должен быть числом', 'Admin ID must be numeric');
        }
        if (Array.isArray(val) && val.length === 0) {
          return tr('Укажите хотя бы один Admin ID', 'At least one Admin ID is required');
        }
        return true;
      },
    },
    {
      key: 'router_name',
      type: 'text',
      label: tr('Имя роутера', 'Router Name'),
      placeholder: tr('Домашний роутер / Офис / Дача', 'Home Router / Office / Dacha'),
      description: tr(
        'Подпись роутера в заголовках уведомлений Telegram.',
        'Router label shown in Telegram notification headers.',
      ),
    },
    {
      key: 'poll_interval',
      type: 'number',
      depends: isBotEnabled,
      label: tr('Интервал опроса (секунды)', 'Polling Interval (seconds)'),
      placeholder: '5',
      description: tr(
        'Частота проверки новых команд от Telegram API (по умолчанию 5 сек).',
        'Polling interval for incoming Telegram bot commands (default 5 s).',
      ),
      min: 1,
      max: 60,
      validate: (val) => {
        const n = Number(val);
        return Number.isFinite(n) && n >= 1
          ? true
          : tr('Минимум 1 сек', 'Minimum 1 second');
      },
    },
    ...notifyFields,
    {
      key: 'alert_cooldown_secs',
      type: 'number',
      depends: isBotEnabled,
      label: tr('Пауза между повторными алертами (сек)', 'Alert Cooldown (s)'),
      placeholder: '300',
      description: tr(
        'Пауза между повторными уведомлениями (30..86400 с, по ум. 300).',
        'Cooldown between repeated alerts (30..86400s, default 300).',
      ),
      min: 30,
      max: 86400,
      validate: (val) => {
        if (val === '' || val === null || val === undefined) return true;
        const n = Number(val);
        return Number.isFinite(n) && n >= 30 && n <= 86400
          ? true
          : tr('Введите значение от 30 до 86400 сек', 'Enter a value between 30 and 86400 s');
      },
    },
    {
      key: 'bot_proxy_section',
      type: 'select',
      depends: isBotEnabled,
      label: tr('Секция прокси для бота', 'Proxy Section for Bot'),
      description: tr(
        'Секция маршрутизации для доступа к api.telegram.org.',
        'Routing section used to reach api.telegram.org.',
      ),
      options: sectionOptions,
    },
    {
      key: 'language',
      type: 'select',
      depends: isBotEnabled,
      label: tr('Язык сообщений', 'Message Language'),
      description: tr(
        'Язык ответов и уведомлений Telegram-бота.',
        'Language used for bot replies and alerts.',
      ),
      options: [
        { value: '', label: tr('Авто (как в LuCI)', 'Auto (follow LuCI)') },
        { value: 'ru', label: 'Русский' },
        { value: 'en', label: 'English' },
      ],
    },
    {
      key: 'marker_style',
      type: 'select',
      depends: isBotEnabled,
      label: tr('Стиль маркеров статуса', 'Status Marker Style'),
      description: tr(
        'Формат индикаторов состояния в сообщениях бота.',
        'Indicator format used in bot status messages.',
      ),
      options: [
        { value: '', label: tr('Текст: [OK] [!] [ON]', 'Text: [OK] [!] [ON]') },
        { value: 'emoji', label: tr('Эмодзи: ✅ ⚠️ 🟢', 'Emoji: ✅ ⚠️ 🟢') },
      ],
    },
    {
      key: 'fallback_socks',
      type: 'text',
      depends: isBotEnabled,
      label: tr('Резервный SOCKS5 прокси', 'Fallback SOCKS5 Proxy'),
      description: tr(
        'Используется, если основной канал до Telegram API недоступен.',
        'Used if the primary route to Telegram API is unreachable.',
      ),
      placeholder: '127.0.0.1:1080',
    },
    {
      key: 'daily_report_enabled',
      type: 'switch',
      depends: isBotEnabled,
      label: tr('Ежедневный отчёт', 'Daily Report'),
      description: tr(
        'Отправлять сводку о трафике и состоянии роутера раз в сутки.',
        'Send a daily summary of router traffic and health.',
      ),
    },
    {
      key: 'daily_report_hour',
      type: 'number',
      depends: (vals) => isBotEnabled(vals) && isEnabledFlag(vals.daily_report_enabled),
      label: tr('Час ежедневного отчёта (0–23)', 'Daily Report Hour (0–23)'),
      placeholder: '8',
      description: tr(
        'Локальный час отправки ежедневной сводки (по умолчанию 8).',
        'Local hour to send the daily report (default 8).',
      ),
      min: 0,
      max: 23,
      validate: (val) => {
        const n = Number(val);
        return Number.isFinite(n) && n >= 0 && n <= 23
          ? true
          : tr('Диапазон 0–23', 'Range 0–23');
      },
    },
    {
      key: 'quiet_hours_enabled',
      type: 'switch',
      depends: isBotEnabled,
      label: tr('Тихие часы', 'Quiet Hours'),
      description: tr(
        'Отключает звук или доставку обычных уведомлений в заданный период.',
        'Suppresses regular notifications during the configured window.',
      ),
    },
    {
      key: 'quiet_hours_start',
      type: 'text',
      depends: (vals) => isBotEnabled(vals) && isEnabledFlag(vals.quiet_hours_enabled),
      label: tr('Начало тихих часов (час или ЧЧ:ММ)', 'Quiet Hours Start (hour or HH:MM)'),
      description: tr(
        'Время начала тихих часов в локальном часовом поясе.',
        'Start time of quiet hours in local time.',
      ),
      placeholder: '23:00',
      validate: (val, vals) => {
        if (!isEnabledFlag(vals.quiet_hours_enabled)) return true;
        return validateHourOrTimeOption(val);
      },
    },
    {
      key: 'quiet_hours_end',
      type: 'text',
      depends: (vals) => isBotEnabled(vals) && isEnabledFlag(vals.quiet_hours_enabled),
      label: tr('Окончание тихих часов (час или ЧЧ:ММ)', 'Quiet Hours End (hour or HH:MM)'),
      description: tr(
        'Время окончания тихих часов в локальном часовом поясе.',
        'End time of quiet hours in local time.',
      ),
      placeholder: '07:00',
      validate: (val, vals) => {
        if (!isEnabledFlag(vals.quiet_hours_enabled)) return true;
        return validateHourOrTimeOption(val);
      },
    },
    {
      key: 'quiet_hours_critical_bypass',
      type: 'switch',
      depends: (vals) => isBotEnabled(vals) && isEnabledFlag(vals.quiet_hours_enabled),
      label: tr('Критичные алерты в тихие часы', 'Allow critical alerts in quiet hours'),
      description: tr(
        'Сбои ядра и аварийные события доставляются даже в тихие часы.',
        'Deliver critical core crashes and emergency alerts even during quiet hours.',
      ),
    },
    {
      key: 'bot_direct_fallback',
      type: 'switch',
      depends: isBotEnabled,
      label: tr('Прямой резервный канал', 'Direct Fallback'),
      description: tr(
        'Разрешить прямое соединение с Telegram API через WAN, если выбранный прокси-канал недоступен.',
        'Allow direct WAN fallback to Telegram API when the selected proxy route is unavailable.',
      ),
    },
    {
      key: 'webhook_secret',
      type: 'password',
      secret: true,
      depends: isBotEnabled,
      label: tr('Секрет Webhook (опционально)', 'Webhook Secret (optional)'),
      description: tr(
        'Необязательный секретный заголовок для проверки входящих webhook-запросов Telegram.',
        'Optional secret token header for verifying incoming Telegram webhook requests.',
      ),
    },
  ];

  const handleFieldChange = (key: string, val: unknown) => {
    if (key === 'admin_ids' && Array.isArray(val)) {
      const nums = val
        .map((x) => Number(String(x).trim()))
        .filter((n) => Number.isFinite(n) && n !== 0);
      draftStore.setField('telegram', key, nums);
      return;
    }
    draftStore.setField('telegram', key, val);
  };

  const running = Boolean(status?.running);
  const rawPid = status?.pid;
  const pid = typeof rawPid === 'number' && Number.isFinite(rawPid) && rawPid > 0 ? rawPid : 0;
  const botUsername = String(diagUsername || status?.bot_username || status?.username || '').trim();
  const diagAllPassed =
    diagChecks.length > 0 && diagChecks.every((c) => Boolean(c.ok ?? c.passed));

  return (
    <section class="card ty-stack" data-screen="telegram">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '10px' }}>
        <div>
          <div class="card-title" style={{ marginBottom: '4px' }}>
            {tr('Telegram-бот', 'Telegram Bot')}
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <span class={`tachyon-status-dot-inline ${running ? 'is-ok' : 'is-danger'}`} />
            <span class="ty-muted ty-tabnum" style={{ fontSize: '12.5px' }}>
              {running ? tr('Запущен', 'Running') : tr('Остановлен', 'Stopped')}
              {running && pid > 0 ? ` (PID: ${pid})` : ''}
              {botUsername ? ` · @${botUsername.replace(/^@/, '')}` : ''}
              {status?.configured ? '' : ` · ${tr('Не настроен', 'Not configured')}`}
            </span>
          </div>
        </div>
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          {running ? (
            <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void runAction('stop')}>
              {tr('Остановить', 'Stop')}
            </button>
          ) : (
            <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={() => void runAction('start')}>
              {tr('Запустить', 'Start')}
            </button>
          )}
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void runAction('restart')}>
            {tr('Перезапустить', 'Restart')}
          </button>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void runDiagnose()}>
            {tr('Диагностика', 'Diagnose')}
          </button>
        </div>
      </div>

      {diagChecks.length > 0 && (
        <div class="tachyon-settings-list-card">
          <div class={diagAllPassed ? 'tachyon-auth-success' : 'tachyon-auth-error'} role="status">
            {diagAllPassed
              ? tr(
                  `Все проверки пройдены${botUsername ? ` (@${botUsername.replace(/^@/, '')})` : ''}`,
                  `All checks passed${botUsername ? ` (@${botUsername.replace(/^@/, '')})` : ''}`,
                )
              : tr('Ошибки в настройках Telegram-бота', 'Telegram bot config errors')}
          </div>
          {diagChecks.map((check, idx) => {
            const passed = Boolean(check.ok ?? check.passed);
            return (
              <div
                key={check.id ?? idx}
                class="ty-row"
                style={{ justifyContent: 'space-between', gap: '8px' }}
                data-tg-diag-check={check.id ?? String(idx)}
              >
                <span style={{ fontSize: '12.5px' }}>
                  {check.name || check.title || `#${idx + 1}`}
                </span>
                <span class={`badge ${passed ? 'badge-ok' : 'badge-danger'}`}>
                  {passed ? 'OK' : check.detail || check.message || tr('Ошибка', 'Fail')}
                </span>
              </div>
            );
          })}
        </div>
      )}

      <SchemaForm fields={fields} values={formValues} onChange={handleFieldChange} />

      <div
        class="ty-form-row"
        data-field-key="_test_telegram_connection"
        style={{ borderTop: '1px solid var(--border)', paddingTop: '12px' }}
      >
        <label class="ty-form-row__label" for="ty-tg-test-message">
          {tr('Проверка подключения', 'Connection test')}
        </label>
        <div class="ty-form-row__control">
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <input
              id="ty-tg-test-message"
              type="text"
              class="ty-input"
              style={{ flex: '1 1 220px', minWidth: '180px' }}
              placeholder={tr('Текст тестового сообщения (необязательно)', 'Custom test message (optional)')}
              value={testMessage}
              onInput={(e) => setTestMessage((e.currentTarget as HTMLInputElement).value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !busy) {
                  e.preventDefault();
                  void runTest();
                }
              }}
            />
            <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={() => void runTest()}>
              {tr('Отправить тест', 'Send test')}
            </button>
          </div>
        </div>
      </div>
    </section>
  );
}
/* @tachyon-full-only:end */
