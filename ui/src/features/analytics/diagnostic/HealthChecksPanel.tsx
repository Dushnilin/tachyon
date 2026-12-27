import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { IconActivity, IconChevronDown, IconPlay, IconRefresh, IconWrench } from '../../../components/Icons';
import { confirmDialog } from '../../../components/ConfirmDialog';
import { tr } from '../../../i18n';
import { showToast } from '../../../store/toastStore';
import { asArray, asBool, asNumber, asRecord, asString, extractErrorMessage } from '../helpers';
import { updateDiagnosticsModalSnapshot, type DiagnosticCheckCardModel } from './diagnosticsModalState';
import { openDiagnosticsModal } from './RoutingModals';

interface DoctorFindingItem {
  id: string;
  severity: string;
  title: string;
  detail: string;
  quickFixId: string;
  quickFixLabel: string;
  riskTier: string;
}

function statusClass(status: DiagnosticCheckCardModel['status']): string {
  if (status === 'ok') return 'tachyon-check-card is-ok';
  if (status === 'warn') return 'tachyon-check-card is-warn';
  if (status === 'error') return 'tachyon-check-card is-error';
  return 'tachyon-check-card';
}

function badgeClass(status: DiagnosticCheckCardModel['status']): string {
  if (status === 'ok') return 'badge badge-ok';
  if (status === 'warn') return 'badge badge-warn';
  if (status === 'error') return 'badge badge-danger';
  return 'badge badge-off';
}

function badgeText(status: DiagnosticCheckCardModel['status']): string {
  if (status === 'ok') return tr('Норма', 'OK');
  if (status === 'warn') return tr('Внимание', 'Warn');
  if (status === 'error') return tr('Ошибка', 'Error');
  return tr('Ожидание', 'Idle');
}

export function HealthChecksPanel({ onOpenDoctor }: { onOpenDoctor?: () => void }) {
  const [checks, setChecks] = useState<DiagnosticCheckCardModel[]>([
    { id: 'dns', label: 'DNS', status: 'idle', detail: tr('Не проверялось', 'Not checked yet'), items: [] },
    { id: 'core', label: 'Tachyon Core', status: 'idle', detail: tr('Не проверялось', 'Not checked yet'), items: [] },
    { id: 'nft', label: 'Nftables / iptables', status: 'idle', detail: tr('Не проверялось', 'Not checked yet'), items: [] },
    { id: 'outbounds', label: tr('Выходы / Секции', 'Outbounds / Sections'), status: 'idle', detail: tr('Не проверялось', 'Not checked yet'), items: [] },
    { id: 'fakeip', label: 'FakeIP', status: 'idle', detail: tr('Не проверялось', 'Not checked yet'), items: [] },
  ]);
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [findings, setFindings] = useState<DoctorFindingItem[]>([]);
  const [activeBackoffs, setActiveBackoffs] = useState(0);
  const [running, setRunning] = useState(false);
  const [fixingId, setFixingId] = useState<string | null>(null);
  const [lastCheckedAt, setLastCheckedAt] = useState('');
  const latestChecksRef = useRef(checks);
  latestChecksRef.current = checks;

  const handleQuickFix = useCallback(async (fixId: string, label?: string, riskTier = 'safe') => {
    if (!fixId) return;
    if (riskTier === 'config_change') {
      const ok = await confirmDialog({
        title: tr('Изменение конфигурации', 'Configuration change'),
        message: tr(`Применить исправление «${label || fixId}»?`, `Apply fix "${label || fixId}"?`),
        confirmLabel: tr('Применить', 'Apply'),
      });
      if (!ok) return;
    }
    setFixingId(fixId);
    try {
      const res = riskTier === 'config_change'
        ? asRecord(await endpoints.diagnostics.doctorFix({ fix_ids: [fixId], allow_config: true }))
        : asRecord(await endpoints.diagnostics.quickFix({ fix_id: fixId }));
      const failed = asArray(res.failed).map(asRecord);
      if (failed.length > 0) {
        showToast(asString(failed[0].error || failed[0].message, tr('Исправление не выполнено', 'Fix failed')), 'warn');
      } else {
        showToast(asString(res.message, tr('Исправление выполнено', 'Fix applied')), asBool(res.ok, true) ? 'success' : 'warn');
      }
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось выполнить исправление', 'Quick fix failed')), 'error');
    } finally {
      setFixingId(null);
    }
  }, []);

  const runChecks = useCallback(async () => {
    setRunning(true);
    updateDiagnosticsModalSnapshot(latestChecksRef.current, true);
    const [dnsRes, coreRes, inboundsRes, nftRes, proxyRes, fakeipRes, healRes, doctorRes] =
      await Promise.allSettled([
        endpoints.dns.dnsCheck({ domain: 'www.youtube.com' }),
        endpoints.diagnostics.coreHealth(),
        endpoints.diagnostics.inboundsCheck(),
        endpoints.diagnostics.nftCheck(),
        endpoints.diagnostics.proxyCheck(),
        endpoints.dns.fakeipCheck(),
        endpoints.diagnostics.selfHealStatus(),
        endpoints.diagnostics.doctor(),
      ]);

    const nextChecks: DiagnosticCheckCardModel[] = [];

    // 1. DNS
    if (dnsRes.status === 'fulfilled') {
      const rec = asRecord(dnsRes.value);
      const ok = asBool(rec.ok, true);
      const ms = asNumber(rec.latency_ms, 0);
      nextChecks.push({
        id: 'dns',
        label: 'DNS',
        status: ok ? 'ok' : 'error',
        detail: ok ? `${asString(rec.domain, 'www.youtube.com')}${ms > 0 ? ` · ${ms} ms` : ''}` : asString(rec.error, tr('Ошибка DNS', 'DNS failed')),
        items: [
          { key: 'Domain', value: asString(rec.domain, 'www.youtube.com'), state: ok ? 'ok' : 'error' },
          ...(ms > 0 ? [{ key: 'Latency', value: `${ms} ms`, state: 'info' as const }] : []),
          ...(asArray(rec.ips).length > 0 ? [{ key: 'IPs', value: asArray(rec.ips).map((v) => asString(v)).join(', '), state: 'info' as const }] : []),
        ],
      });
    } else {
      nextChecks.push({ id: 'dns', label: 'DNS', status: 'error', detail: extractErrorMessage(dnsRes.reason, tr('Ошибка запроса', 'Failed')), items: [] });
    }

    // 2. Tachyon Core
    if (coreRes.status === 'fulfilled') {
      const rec = asRecord(coreRes.value);
      const ok = asBool(rec.ok, false) && asBool(rec.healthy, true);
      nextChecks.push({
        id: 'core',
        label: 'Tachyon Core',
        status: ok ? 'ok' : 'error',
        detail: ok ? tr('Ядро отвечает', 'Core healthy') : asString(rec.error, tr('Сбой ядра', 'Core degraded')),
        items: [
          { key: 'Running', value: asBool(rec.ok, false) ? 'yes' : 'no', state: asBool(rec.ok, false) ? 'ok' : 'error' },
          ...(asString(rec.version) ? [{ key: 'Version', value: asString(rec.version), state: 'info' as const }] : []),
        ],
      });
    } else {
      nextChecks.push({ id: 'core', label: 'Tachyon Core', status: 'error', detail: extractErrorMessage(coreRes.reason, tr('Ядро недоступно', 'Core unreachable')), items: [] });
    }

    // 3. Inbounds (shown when enabled or non-empty)
    if (inboundsRes.status === 'fulfilled') {
      const rec = asRecord(inboundsRes.value);
      const enabledCount = asNumber(rec.enabled_count, 0);
      const rawItems = asArray(rec.items).map(asRecord);
      if (enabledCount > 0 || rawItems.length > 0) {
        let hasErr = false;
        let hasWarn = false;
        const parsedItems = rawItems.map((it) => {
          const name = asString(it.label || it.tag || it.section, 'inbound');
          const proto = asString(it.protocol);
          const listen = asString(it.listen);
          const listenPort = asNumber(it.listen_port, 0);
          const runtimeOk = asBool(it.runtime_ok, true);
          const listening = asBool(it.listening, true);
          const portConflict = asBool(it.port_conflict, false);
          const fwRequired = asBool(it.firewall_required, false);
          const fwOpen = asNumber(it.firewall_open, -1);
          const routesConfigured = asBool(it.routes_configured, true);
          const itemErr = !runtimeOk || !listening || portConflict;
          const itemWarn = !itemErr && ((fwRequired && fwOpen === 0) || !routesConfigured);
          if (itemErr) hasErr = true;
          if (itemWarn) hasWarn = true;
          const flags = [
            proto,
            listenPort > 0 ? `${listen || '*'}:${listenPort}` : listen,
            portConflict ? 'port conflict' : !runtimeOk ? 'runtime fail' : !listening ? 'not listening' : fwRequired && fwOpen === 0 ? 'firewall closed' : !routesConfigured ? 'no routes' : 'OK',
          ].filter(Boolean);
          return {
            key: name,
            value: flags.join(' · '),
            state: itemErr ? ('error' as const) : itemWarn ? ('warn' as const) : ('ok' as const),
          };
        });
        nextChecks.push({
          id: 'inbounds',
          label: 'Inbounds',
          status: hasErr ? 'error' : hasWarn ? 'warn' : 'ok',
          detail: tr(`Активных: ${enabledCount}`, `Enabled: ${enabledCount}`),
          items: parsedItems,
        });
      }
    }

    // 4. Nftables / iptables
    if (nftRes.status === 'fulfilled') {
      const rec = asRecord(nftRes.value);
      const na = asBool(rec.not_applicable, false);
      const tableExist = asBool(rec.table_exist ?? rec.table_present, false);
      const mangleOk = asBool(rec.rules_mangle_exist, false);
      const proxyOk = asBool(rec.rules_proxy_exist, false);
      nextChecks.push({
        id: 'nft',
        label: 'Nftables / iptables',
        status: na ? 'ok' : tableExist ? (mangleOk || proxyOk ? 'ok' : 'warn') : 'error',
        detail: na
          ? tr('Не требуется (TUN/SOCKS/eBPF)', 'Not required (TUN/SOCKS/eBPF)')
          : `${asString(rec.table_name, 'TachyonTable')} · ${tableExist ? tr('таблица активна', 'table active') : tr('таблица отсутствует', 'table missing')}`,
        items: na
          ? [{ key: 'Mode', value: 'N/A', state: 'info' }]
          : [
              { key: 'Table', value: tableExist ? 'present' : 'missing', state: tableExist ? 'ok' : 'error' },
              { key: 'Mangle rules', value: String(asNumber(rec.mangle_rules_count, 0)), state: mangleOk ? 'ok' : 'warn' },
              { key: 'Proxy rules', value: String(asNumber(rec.proxy_rules_count, 0)), state: proxyOk ? 'ok' : 'warn' },
            ],
      });
    } else {
      nextChecks.push({ id: 'nft', label: 'Nftables / iptables', status: 'warn', detail: extractErrorMessage(nftRes.reason, tr('Недоступно', 'Unavailable')), items: [] });
    }

    // 5. Outbounds / Sections (proxy-check)
    if (proxyRes.status === 'fulfilled') {
      const rec = asRecord(proxyRes.value);
      const ok = asBool(rec.ok, true);
      const report = asString(rec.report ?? rec.output);
      const lines = report.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
      nextChecks.push({
        id: 'outbounds',
        label: tr('Выходы / Секции', 'Outbounds / Sections'),
        status: ok ? 'ok' : 'warn',
        detail: lines[0] || (ok ? tr('Проверка пройдена', 'Passed') : tr('Обнаружены замечания', 'Issues found')),
        items: lines.slice(0, 8).map((line, idx) => ({
          key: `#${idx + 1}`,
          value: line,
          state: /error|fail/i.test(line) ? 'error' : /warn/i.test(line) ? 'warn' : 'ok',
        })),
      });
    } else {
      nextChecks.push({ id: 'outbounds', label: tr('Выходы / Секции', 'Outbounds / Sections'), status: 'idle', detail: tr('Нет данных', 'Unavailable'), items: [] });
    }

    // 6. FakeIP
    if (fakeipRes.status === 'fulfilled') {
      const rec = asRecord(fakeipRes.value);
      const fakeipEnabled = asBool(rec.fakeip_enabled, false);
      const fakeipV4Ok = asBool(rec.fakeip_v4, asBool(rec.fakeip, false));
      const exitIp = asString(rec.IP ?? rec.IPv4);
      nextChecks.push({
        id: 'fakeip',
        label: 'FakeIP',
        status: fakeipEnabled ? (fakeipV4Ok ? 'ok' : 'error') : 'ok',
        detail: fakeipEnabled
          ? fakeipV4Ok
            ? `${tr('FakeIP активен', 'FakeIP active')}${exitIp ? ` · ${exitIp}` : ''}`
            : tr('FakeIP недоступен (ошибка v4-пробы)', 'FakeIP probe failed (v4=false)')
          : `${tr('Режим RealIP', 'RealIP mode')}${exitIp ? ` · ${exitIp}` : ''}`,
        items: [
          { key: 'Enabled', value: fakeipEnabled ? 'yes' : 'no', state: 'info' },
          ...(fakeipEnabled ? [{ key: 'IPv4 probe', value: fakeipV4Ok ? 'OK' : 'FAIL', state: fakeipV4Ok ? ('ok' as const) : ('error' as const) }] : []),
          ...(asBool(rec.aaaa_suppressed, false) ? [{ key: 'AAAA', value: 'suppressed', state: 'info' as const }] : []),
        ],
      });
    } else {
      nextChecks.push({ id: 'fakeip', label: 'FakeIP', status: 'warn', detail: extractErrorMessage(fakeipRes.reason, tr('Недоступно', 'Unavailable')), items: [] });
    }

    if (healRes.status === 'fulfilled') {
      setActiveBackoffs(asArray(asRecord(healRes.value).active_backoffs).length);
    }

    if (doctorRes.status === 'fulfilled') {
      const parsed = asArray(asRecord(doctorRes.value).findings).map((item) => {
        const f = asRecord(item);
        return {
          id: asString(f.id),
          severity: asString(f.severity, 'warn'),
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
    updateDiagnosticsModalSnapshot(nextChecks, false);
  }, []);

  useEffect(() => {
    void runChecks();
  }, [runChecks]);

  const handleOpenInModal = () => {
    openDiagnosticsModal({
      checks,
      running,
      onRunChecks: runChecks,
      onOpenDoctor,
      onQuickFix: (fixId, label) => {
        void handleQuickFix(fixId, label).then(() => runChecks());
      },
    });
  };

  return (
    <section class="tachyon_diagnostic-page__left-bar ty-stack" style={{ gap: '12px' }}>
      <header style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: '8px', flexWrap: 'wrap' }}>
        <div>
          <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '13.5px' }}>
            <IconActivity size={14} />
            {tr('Состояние подсистем', 'System Health & Subsystems')}
          </b>
          <div class="ty-muted" style={{ fontSize: '11.5px' }}>
            {lastCheckedAt ? tr(`Проверено в ${lastCheckedAt}`, `Checked at ${lastCheckedAt}`) : 'DNS · Core · Inbounds · Firewall · Outbounds · FakeIP'}
          </div>
        </div>
        <div style={{ display: 'flex', alignItems: 'center', gap: '6px', flexWrap: 'wrap' }}>
          {activeBackoffs > 0 && (
            <button
              type="button"
              class="btn btn-sm"
              onClick={() => void endpoints.diagnostics.selfHealResetBackoff().then(() => runChecks())}
            >
              <IconRefresh size={12} />
              {tr('Сбросить backoff', 'Reset backoff')}
            </button>
          )}
          <button type="button" class="btn btn-sm" onClick={handleOpenInModal}>
            {tr('В модальном окне', 'Open in modal')}
          </button>
          <button type="button" class="btn btn-primary btn-sm" disabled={running} onClick={() => void runChecks()}>
            <IconPlay size={12} />
            {running ? tr('Проверка...', 'Checking...') : tr('Проверить', 'Run checks')}
          </button>
        </div>
      </header>

      <div style={{ display: 'flex', flexDirection: 'column', gap: '8px' }}>
        {checks.map((item) => {
          const isOpen = expanded[item.id] ?? item.status === 'error';
          return (
            <div key={item.id} class={statusClass(item.status)}>
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px' }}>
                <div style={{ minWidth: 0 }}>
                  <div style={{ fontSize: '13px', fontWeight: 600 }}>{item.label}</div>
                  <div class="ty-muted" style={{ fontSize: '12px' }}>{item.detail}</div>
                </div>
                <span class={badgeClass(item.status)}>{badgeText(item.status)}</span>
              </div>

              {item.items.length > 0 && (
                <>
                  <div class="tachyon-check-chips">
                    {item.items.slice(0, 4).map((sub, idx) => (
                      <span key={`${sub.key}-${idx}`} class="tachyon-check-chip">
                        <span class={`tachyon-check-dot is-${sub.state === 'info' ? 'ok' : sub.state}`} />
                        <span>{sub.key}{sub.value ? `: ${sub.value}` : ''}</span>
                      </span>
                    ))}
                  </div>
                  <button
                    type="button"
                    class="btn btn-sm"
                    style={{ alignSelf: 'flex-start', fontSize: '11px' }}
                    onClick={() => setExpanded((prev) => ({ ...prev, [item.id]: !isOpen }))}
                  >
                    <IconChevronDown size={11} />
                    {isOpen
                      ? tr('Свернуть таблицу', 'Collapse table')
                      : tr(`Развернуть таблицу (${item.items.length})`, `Expand check table (${item.items.length})`)}
                  </button>
                  {isOpen && (
                    <div class="tbl-wrap">
                      <table class="ty-table" style={{ fontSize: '11.5px' }}>
                        <tbody>
                          {item.items.map((sub, idx) => (
                            <tr key={`${sub.key}-row-${idx}`}>
                              <td style={{ width: '16px' }}><span class={`tachyon-check-dot is-${sub.state === 'info' ? 'ok' : sub.state}`} /></td>
                              <td style={{ fontWeight: 500 }}>{sub.key}</td>
                              <td style={{ fontFamily: 'var(--mono)' }}>{sub.value || '—'}</td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  )}
                </>
              )}
            </div>
          );
        })}
      </div>

      {findings.length > 0 && (
        <div class="ty-stack" style={{ gap: '8px', borderTop: '1px solid var(--border)', paddingTop: '10px' }}>
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px' }}>
            <b style={{ fontSize: '12.5px' }}>{tr(`Проблемы Doctor (${findings.length})`, `Doctor findings (${findings.length})`)}</b>
            {onOpenDoctor && (
              <button type="button" class="btn btn-sm" onClick={onOpenDoctor}>
                {tr('Открыть отчёт Doctor', 'Open Doctor report')}
              </button>
            )}
          </div>
          {findings.map((finding) => (
            <div key={finding.id} class={`ty-doctor-row ${finding.severity === 'error' || finding.severity === 'critical' ? 'is-critical' : 'is-warning'}`}>
              <div style={{ flex: '1 1 180px', minWidth: 0 }}>
                <div style={{ fontSize: '12.5px', fontWeight: 600 }}>{finding.title}</div>
                <div class="ty-muted" style={{ fontSize: '12px' }}>{finding.detail}</div>
              </div>
              {finding.quickFixId && (
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={fixingId === finding.quickFixId}
                  onClick={() => void handleQuickFix(finding.quickFixId, finding.quickFixLabel, finding.riskTier).then(() => runChecks())}
                >
                  <IconWrench size={12} />
                  {fixingId === finding.quickFixId ? '...' : finding.quickFixLabel || finding.quickFixId}
                </button>
              )}
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
