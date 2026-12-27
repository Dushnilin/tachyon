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

const NOTIFY_KEYS: Array<{ key: string; ru: string; en: string }> = [
  { key: 'notify_crash', ru: 'Сбой ядра', en: 'Core crash' },
  { key: 'notify_restart', ru: 'Перезапуск ядра', en: 'Core restart' },
  { key: 'notify_server_switch', ru: 'Переключение сервера', en: 'Server switch' },
  { key: 'notify_subscription', ru: 'Обновление подписок', en: 'Subscription updates' },
  { key: 'notify_dns_leak', ru: 'Утечка DNS', en: 'DNS leak alerts' },
  { key: 'notify_cert', ru: 'Сертификаты TLS', en: 'TLS certificates' },
  { key: 'notify_auto_update', ru: 'Автообновление', en: 'Auto-update' },
  { key: 'notify_honeypot', ru: 'События Honeypot', en: 'Honeypot events' },
  { key: 'notify_parental', ru: 'Родительский контроль', en: 'Parental control' },
  { key: 'notify_smart_detect', ru: 'Smart Detect', en: 'Smart Detect' },
  { key: 'notify_failover', ru: 'Отказоустойчивость секций', en: 'Section failover' },
  { key: 'notify_wan', ru: 'Изменения WAN', en: 'WAN changes' },
  { key: 'notify_update_available', ru: 'Доступные обновления', en: 'Available updates' },
  { key: 'notify_route_alert', ru: 'Алерты маршрутизации', en: 'Route alerts' },
  { key: 'notify_fleet', ru: 'Мультироутер (Fleet)', en: 'Fleet status' },
];

export default function TelegramView(_props: ScreenProps) {
  useLang();
  useDraft();
  const rawSections = useAppSelector((s) => s.store?.sections);
  const [status, setStatus] = useState<Record<string, unknown> | null>(null);
  const [diagChecks, setDiagChecks] = useState<DiagCheck[]>([]);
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
      await endpoints.telegram.test({});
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
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка диагностики', 'Diagnostics failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const sectionOptions = useMemo(() => {
    const arr = Array.isArray(rawSections)
      ? (rawSections as Array<{ id?: string; label?: string }>)
      : [];
    return [
      { value: '', label: tr('Напрямую (WAN)', 'Direct (WAN)') },
      ...arr
        .filter((s) => s && typeof s.id === 'string')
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

  const fields: SchemaField[] = [
    {
      key: 'enabled',
      type: 'switch',
      label: tr('Включить Telegram-бота', 'Enable Telegram Bot'),
    },
    {
      key: 'bot_token',
      type: 'password',
      secret: true,
      label: tr('Токен бота (BotFather)', 'Bot Token (BotFather)'),
      description: tr(
        'Никогда не передаётся обратно в открытом виде.',
        'Never echoed back in plaintext.',
      ),
    },
    {
      key: 'admin_ids',
      type: 'dynlist',
      label: tr('Разрешённые Admin ID', 'Allowed Admin IDs'),
      placeholder: '123456789',
    },
    {
      key: 'router_name',
      type: 'text',
      label: tr('Имя роутера в сообщениях', 'Router Name in Messages'),
    },
    {
      key: 'poll_interval',
      type: 'number',
      label: tr('Интервал опроса (сек)', 'Poll Interval (s)'),
      min: 1,
      max: 60,
    },
    {
      key: 'bot_proxy_section',
      type: 'select',
      label: tr('Секция прокси для бота', 'Proxy Section for Bot'),
      options: sectionOptions,
    },
    {
      key: 'bot_direct_fallback',
      type: 'switch',
      label: tr('Прямой резервный канал', 'Direct Fallback'),
    },
    {
      key: 'fallback_socks',
      type: 'text',
      label: tr('Резервный SOCKS5 прокси', 'Fallback SOCKS5 Proxy'),
      placeholder: 'socks5://127.0.0.1:1080',
    },
    {
      key: 'language',
      type: 'select',
      label: tr('Язык сообщений', 'Message Language'),
      options: [
        { value: 'ru', label: 'Русский' },
        { value: 'en', label: 'English' },
      ],
    },
    {
      key: 'marker_style',
      type: 'select',
      label: tr('Стиль маркеров статуса', 'Status Marker Style'),
      options: [
        { value: 'text', label: tr('Текстовые ([OK], [!])', 'Text ([OK], [!])') },
        { value: 'emoji', label: tr('Эмодзи', 'Emoji') },
      ],
    },
    {
      key: 'daily_report_enabled',
      type: 'switch',
      label: tr('Ежедневный отчёт', 'Daily Report'),
    },
    {
      key: 'daily_report_hour',
      type: 'number',
      label: tr('Час ежедневного отчёта (0–23)', 'Daily Report Hour (0–23)'),
      min: 0,
      max: 23,
    },
    {
      key: 'alert_cooldown_secs',
      type: 'number',
      label: tr('Пауза между повторными алертами (сек)', 'Alert Cooldown (s)'),
      min: 0,
    },
    {
      key: 'quiet_hours_enabled',
      type: 'switch',
      label: tr('Тихие часы', 'Quiet Hours'),
    },
    {
      key: 'quiet_hours_start',
      type: 'text',
      label: tr('Начало тихих часов (ЧЧ:ММ)', 'Quiet Hours Start (HH:MM)'),
      placeholder: '23:00',
    },
    {
      key: 'quiet_hours_end',
      type: 'text',
      label: tr('Окончание тихих часов (ЧЧ:ММ)', 'Quiet Hours End (HH:MM)'),
      placeholder: '07:00',
    },
    {
      key: 'quiet_hours_critical_bypass',
      type: 'switch',
      label: tr('Пропускать критичные алерты в тихие часы', 'Bypass Quiet Hours for Critical Alerts'),
    },
    {
      key: 'webhook_secret',
      type: 'password',
      secret: true,
      label: tr('Секрет Webhook (опционально)', 'Webhook Secret (optional)'),
    },
    ...NOTIFY_KEYS.map((item): SchemaField => ({
      key: item.key,
      type: 'switch',
      label: tr(item.ru, item.en),
    })),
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

  return (
    <section class="card ty-stack" data-screen="telegram">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '10px' }}>
        <div>
          <div class="card-title" style={{ marginBottom: '4px' }}>
            {tr('Telegram-бот', 'Telegram Bot')}
          </div>
          <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
            {running ? tr('Запущен', 'Running') : tr('Остановлен', 'Stopped')}
            {status?.configured ? '' : ` · ${tr('Не настроен', 'Not configured')}`}
          </p>
        </div>
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void runAction('start')}>
            {tr('Запустить', 'Start')}
          </button>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void runAction('stop')}>
            {tr('Остановить', 'Stop')}
          </button>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void runAction('restart')}>
            {tr('Перезапустить', 'Restart')}
          </button>
          <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={() => void runTest()}>
            {tr('Тест', 'Test')}
          </button>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void runDiagnose()}>
            {tr('Диагностика', 'Diagnose')}
          </button>
        </div>
      </div>

      {diagChecks.length > 0 && (
        <div class="tachyon-settings-list-card">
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
                <span
                  class="tachyon-stream-tag"
                  style={{ color: passed ? 'var(--ok, var(--text))' : 'var(--bad)' }}
                >
                  {passed ? 'OK' : check.detail || check.message || tr('Ошибка', 'Fail')}
                </span>
              </div>
            );
          })}
        </div>
      )}

      <SchemaForm fields={fields} values={formValues} onChange={handleFieldChange} />
    </section>
  );
}
/* @tachyon-full-only:end */
