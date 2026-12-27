import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { IconActivity, IconPlay, IconRefresh, IconWrench } from '../../../components/Icons';
import { tr } from '../../../i18n';
import { showToast } from '../../../store/toastStore';
import {
  asArray,
  asBool,
  asNumber,
  asRecord,
  asString,
  extractErrorMessage,
} from '../helpers';

interface CheckCardItem {
  id: string;
  label: string;
  status: 'ok' | 'warn' | 'error' | 'idle';
  detail: string;
}

interface DoctorFindingItem {
  id: string;
  severity: string;
  subsystem: string;
  title: string;
  detail: string;
  quickFixId: string;
  quickFixLabel: string;
  riskTier: string;
}

function statusClass(status: CheckCardItem['status']): string {
  if (status === 'ok') return 'tachyon-health-card is-ok';
  if (status === 'warn') return 'tachyon-health-card is-warn';
  if (status === 'error') return 'tachyon-health-card is-error';
  return 'tachyon-health-card';
}

function badgeClass(status: CheckCardItem['status']): string {
  if (status === 'ok') return 'badge badge-ok';
  if (status === 'warn') return 'badge badge-warn';
  if (status === 'error') return 'badge badge-danger';
  return 'badge badge-off';
}

function badgeText(status: CheckCardItem['status']): string {
  if (status === 'ok') return tr('Норма', 'OK');
  if (status === 'warn') return tr('Внимание', 'Warn');
  if (status === 'error') return tr('Ошибка', 'Error');
  return tr('Ожидание', 'Idle');
}

export function HealthChecksPanel() {
  const [checks, setChecks] = useState<CheckCardItem[]>([
    { id: 'dns', label: 'DNS', status: 'idle', detail: tr('Не проверялось', 'Not checked yet') },
    { id: 'fakeip', label: 'FakeIP', status: 'idle', detail: tr('Не проверялось', 'Not checked yet') },
    { id: 'core', label: 'Core Health', status: 'idle', detail: tr('Не проверялось', 'Not checked yet') },
    { id: 'service', label: 'Service Health', status: 'idle', detail: tr('Не проверялось', 'Not checked yet') },
    { id: 'self_heal', label: 'Self-Heal', status: 'idle', detail: tr('Не проверялось', 'Not checked yet') },
  ]);
  const [findings, setFindings] = useState<DoctorFindingItem[]>([]);
  const [activeBackoffs, setActiveBackoffs] = useState(0);
  const [running, setRunning] = useState(false);
  const [fixingId, setFixingId] = useState<string | null>(null);
  const [executingPlan, setExecutingPlan] = useState(false);
  const [lastCheckedAt, setLastCheckedAt] = useState<string>('');

  const runChecks = useCallback(async () => {
    setRunning(true);
    const [dnsRes, fakeipRes, coreRes, serviceRes, healRes, doctorRes] = await Promise.allSettled([
      endpoints.dns.dnsCheck({ domain: 'www.youtube.com' }),
      endpoints.dns.fakeipCheck(),
      endpoints.diagnostics.coreHealth(),
      endpoints.diagnostics.serviceHealth(),
      endpoints.diagnostics.selfHealStatus(),
      endpoints.diagnostics.doctor(),
    ]);

    const nextChecks: CheckCardItem[] = [];

    if (dnsRes.status === 'fulfilled') {
      const rec = asRecord(dnsRes.value);
      const ok = asBool(rec.ok, true);
      const ms = asNumber(rec.latency_ms, 0);
      nextChecks.push({
        id: 'dns',
        label: 'DNS',
        status: ok ? 'ok' : 'error',
        detail: ok
          ? `${asString(rec.domain, 'www.youtube.com')}${ms > 0 ? ` · ${ms} ms` : ''}`
          : asString(rec.error, tr('Ошибка разрешения DNS', 'DNS check failed')),
      });
    } else {
      nextChecks.push({
        id: 'dns',
        label: 'DNS',
        status: 'error',
        detail: extractErrorMessage(dnsRes.reason, tr('Ошибка запроса', 'Request failed')),
      });
    }

    if (fakeipRes.status === 'fulfilled') {
      const rec = asRecord(fakeipRes.value);
      const fakeipEnabled = asBool(rec.fakeip_enabled, false);
      const fakeipV4Ok = asBool(rec.fakeip_v4, asBool(rec.fakeip, false));
      const exitIp = asString(rec.IP ?? rec.IPv4);
      if (fakeipEnabled) {
        const aaaaNote = asBool(rec.aaaa_suppressed, false) ? ' · AAAA suppressed' : '';
        nextChecks.push({
          id: 'fakeip',
          label: 'FakeIP',
          status: fakeipV4Ok ? 'ok' : 'error',
          detail: fakeipV4Ok
            ? `${tr('FakeIP активен', 'FakeIP active')}${exitIp ? ` · ${exitIp}` : ''}${aaaaNote}`
            : tr('FakeIP недоступен (ошибка v4-пробы)', 'FakeIP probe failed (v4=false)'),
        });
      } else {
        nextChecks.push({
          id: 'fakeip',
          label: 'FakeIP',
          status: 'ok',
          detail: `${tr('Режим RealIP', 'RealIP mode')}${exitIp ? ` · ${exitIp}` : ''}`,
        });
      }
    } else {
      nextChecks.push({
        id: 'fakeip',
        label: 'FakeIP',
        status: 'warn',
        detail: extractErrorMessage(fakeipRes.reason, tr('Недоступно', 'Unavailable')),
      });
    }

    if (coreRes.status === 'fulfilled') {
      const rec = asRecord(coreRes.value);
      const ok = asBool(rec.ok, false) && asBool(rec.healthy, true);
      nextChecks.push({
        id: 'core',
        label: 'Core Health',
        status: ok ? 'ok' : 'error',
        detail: ok
          ? tr('Ядро отвечает', 'Core healthy')
          : asString(rec.error, tr('Нарушение работы ядра', 'Core degraded')),
      });
    } else {
      nextChecks.push({
        id: 'core',
        label: 'Core Health',
        status: 'error',
        detail: extractErrorMessage(coreRes.reason, tr('Ядро недоступно', 'Core unreachable')),
      });
    }

    if (serviceRes.status === 'fulfilled') {
      const rec = asRecord(serviceRes.value);
      const healthKeys = Object.keys(asRecord(rec.service_health));
      nextChecks.push({
        id: 'service',
        label: 'Service Health',
        status: 'ok',
        detail:
          healthKeys.length > 0
            ? tr(`Сервисов: ${healthKeys.length}`, `Services: ${healthKeys.length}`)
            : tr('Телеметрия получена', 'Telemetry available'),
      });
    } else {
      nextChecks.push({
        id: 'service',
        label: 'Service Health',
        status: 'idle',
        detail: tr('Недоступно в данной сборке', 'Unavailable in this build'),
      });
    }

    if (healRes.status === 'fulfilled') {
      const rec = asRecord(healRes.value);
      const backoffs = asArray(rec.active_backoffs).length;
      const bypass = asBool(rec.emergency_bypass_active, false);
      setActiveBackoffs(backoffs);
      nextChecks.push({
        id: 'self_heal',
        label: 'Self-Heal',
        status: bypass ? 'error' : backoffs > 0 ? 'warn' : 'ok',
        detail: bypass
          ? tr('Аварийный обход активен', 'Emergency bypass active')
          : `${asString(rec.watchdog_state, 'idle')} · ${tr('backoff', 'backoff')}: ${backoffs}`,
      });
    } else {
      setActiveBackoffs(0);
      nextChecks.push({
        id: 'self_heal',
        label: 'Self-Heal',
        status: 'warn',
        detail: extractErrorMessage(healRes.reason, tr('Нет данных', 'Unavailable')),
      });
    }

    if (doctorRes.status === 'fulfilled') {
      const rec = asRecord(doctorRes.value);
      const parsed = asArray(rec.findings).map((item) => {
        const f = asRecord(item);
        return {
          id: asString(f.id),
          severity: asString(f.severity, 'warn'),
          subsystem: asString(f.subsystem),
          title: asString(f.title),
          detail: asString(f.detail),
          quickFixId: asString(f.quick_fix_id),
          quickFixLabel: asString(f.quick_fix_label),
          riskTier: asString(f.risk_tier, 'safe'),
        };
      });
      setFindings(parsed);
    }

    setChecks(nextChecks);
    setLastCheckedAt(new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' }));
    setRunning(false);
  }, []);

  useEffect(() => {
    void runChecks();
  }, [runChecks]);

  const handleQuickFix = async (fixId: string) => {
    if (!fixId) return;
    setFixingId(fixId);
    try {
      const res = asRecord(await endpoints.diagnostics.quickFix({ fix_id: fixId }));
      showToast(
        asString(res.message, tr('Исправление выполнено', 'Fix applied')),
        asBool(res.ok, false) ? 'success' : 'warn',
      );
      await runChecks();
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось выполнить исправление', 'Quick fix failed')),
        'error',
      );
    } finally {
      setFixingId(null);
    }
  };

  const handleExecuteSafePlan = async () => {
    const safeSteps = findings
      .filter((f) => f.quickFixId && f.riskTier !== 'config_change')
      .map((f) => ({ fix_id: f.quickFixId }));
    if (safeSteps.length === 0) return;
    setExecutingPlan(true);
    try {
      const res = asRecord(
        await endpoints.diagnostics.remediationExecute({
          steps: safeSteps,
          dry_run: false,
          confirm_high_risk: false,
        }),
      );
      showToast(
        asBool(res.ok, false)
          ? tr('Безопасные исправления выполнены', 'Safe remediation steps completed')
          : tr('Часть шагов завершилась с замечаниями', 'Some remediation steps reported issues'),
        asBool(res.ok, false) ? 'success' : 'warn',
      );
      await runChecks();
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Ошибка выполнения плана', 'Remediation failed')),
        'error',
      );
    } finally {
      setExecutingPlan(false);
    }
  };

  const handleResetBackoff = async () => {
    try {
      await endpoints.diagnostics.selfHealResetBackoff();
      showToast(tr('Счётчики backoff сброшены', 'Backoff counters reset'), 'success');
      await runChecks();
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось сбросить backoff', 'Failed to reset backoff')),
        'error',
      );
    }
  };

  const fixableCount = findings.filter((f) => f.quickFixId && f.riskTier !== 'config_change').length;

  return (
    <section class="tachyon_diagnostic-page__left-bar ty-stack" style={{ gap: '12px' }}>
      <header
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: '10px',
          flexWrap: 'wrap',
        }}
      >
        <div style={{ display: 'flex', flexDirection: 'column', gap: '2px' }}>
          <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '13.5px' }}>
            <IconActivity size={14} />
            {tr('Состояние подсистем', 'System Health & Subsystems')}
          </b>
          <span class="ty-muted" style={{ fontSize: '11.5px' }}>
            {lastCheckedAt
              ? tr(`Проверено в ${lastCheckedAt}`, `Checked at ${lastCheckedAt}`)
              : 'DNS · FakeIP · Core · Service · Self-Heal'}
          </span>
        </div>
        <div style={{ display: 'flex', alignItems: 'center', gap: '6px' }}>
          {activeBackoffs > 0 && (
            <button type="button" class="btn btn-sm" onClick={() => void handleResetBackoff()}>
              <IconRefresh size={12} />
              {tr('Сбросить backoff', 'Reset backoff')}
            </button>
          )}
          <button
            type="button"
            class="btn btn-primary btn-sm"
            disabled={running}
            onClick={() => void runChecks()}
          >
            <IconPlay size={12} />
            {running
              ? tr('Проверка...', 'Checking...')
              : tr('Запустить проверку', 'Run health check')}
          </button>
        </div>
      </header>

      <div style={{ display: 'flex', flexDirection: 'column', gap: '8px' }}>
        {checks.map((item) => (
          <div key={item.id} class={statusClass(item.status)}>
            <div style={{ minWidth: 0 }}>
              <div style={{ fontSize: '13px', fontWeight: 600 }}>{item.label}</div>
              <div class="ty-muted" style={{ fontSize: '12px' }}>
                {item.detail}
              </div>
            </div>
            <span class={badgeClass(item.status)}>{badgeText(item.status)}</span>
          </div>
        ))}
      </div>

      {findings.length > 0 && (
        <div class="ty-stack" style={{ gap: '8px', borderTop: '1px solid var(--border)', paddingTop: '10px' }}>
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px' }}>
            <b style={{ fontSize: '12.5px' }}>
              {tr(`Обнаруженные проблемы (${findings.length})`, `Doctor findings (${findings.length})`)}
            </b>
            {fixableCount > 1 && (
              <button
                type="button"
                class="btn btn-sm"
                disabled={executingPlan}
                onClick={() => void handleExecuteSafePlan()}
              >
                <IconWrench size={12} />
                {executingPlan
                  ? tr('Применение...', 'Applying...')
                  : tr('Выполнить безопасные', 'Run safe fixes')}
              </button>
            )}
          </div>
          {findings.map((finding) => (
            <div
              key={finding.id}
              class={`tachyon-health-card ${finding.severity === 'error' || finding.severity === 'critical' ? 'is-error' : 'is-warn'}`}
              style={{ alignItems: 'flex-start', flexWrap: 'wrap' }}
            >
              <div style={{ flex: '1 1 200px', minWidth: 0 }}>
                <div style={{ fontSize: '12.5px', fontWeight: 600 }}>{finding.title}</div>
                <div class="ty-muted" style={{ fontSize: '12px' }}>
                  {finding.detail}
                </div>
              </div>
              {finding.quickFixId && (
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={fixingId === finding.quickFixId}
                  onClick={() => void handleQuickFix(finding.quickFixId)}
                >
                  <IconWrench size={12} />
                  {fixingId === finding.quickFixId
                    ? tr('Выполняется...', 'Running...')
                    : finding.quickFixLabel || finding.quickFixId}
                </button>
              )}
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
