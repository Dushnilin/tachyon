import { useCallback, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { confirmDialog } from '../../../components/ConfirmDialog';
import {
  IconActivity,
  IconCheck,
  IconRefresh,
  IconSearch,
  IconWarning,
  IconWrench,
} from '../../../components/Icons';
import { tr } from '../../../i18n';
import { appStore, useAppSelector } from '../../../store/appStore';
import { showToast } from '../../../store/toastStore';
import { asArray, asBool, asNumber, asRecord, asString, extractErrorMessage } from '../helpers';
import { DiagnosticCheckCard } from './DiagnosticCheckCard';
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

function buildIdleChecks(fwLabel: string): DiagnosticCheckCardModel[] {
  const notRunning = tr('Не запущено', 'Not running');
  const suffix = tr('проверки', 'checks');
  return [
    { id: 'dns', label: `DNS ${suffix}`, status: 'idle', detail: notRunning, items: [] },
    { id: 'core', label: `Tachyon Core ${suffix}`, status: 'idle', detail: notRunning, items: [] },
    { id: 'inbounds', label: `Inbounds ${suffix}`, status: 'idle', detail: notRunning, items: [] },
    { id: 'nft', label: `${fwLabel} ${suffix}`, status: 'idle', detail: notRunning, items: [] },
    { id: 'outbounds', label: `Outbounds ${suffix}`, status: 'idle', detail: notRunning, items: [] },
    { id: 'fakeip', label: `FakeIP ${suffix}`, status: 'idle', detail: notRunning, items: [] },
  ];
}

export function HealthChecksPanel({
  onOpenDoctor,
  onOpenAiDoctor,
}: {
  onOpenDoctor?: (runFixOnOpen?: boolean) => void;
  onOpenAiDoctor?: () => void;
}) {
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const storeSettings = useAppSelector((s) => s.store?.settings);

  const fwBackend = asString(asRecord(bootstrap?.system).firewall_backend, 'nftables').toLowerCase();
  const fwLabel = fwBackend.includes('iptables') ? 'iptables' : 'Nftables';
  const idleChecks = useMemo(() => buildIdleChecks(fwLabel), [fwLabel]);

  const [checks, setChecks] = useState<DiagnosticCheckCardModel[] | null>(null);
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [findings, setFindings] = useState<DoctorFindingItem[]>([]);
  const [activeBackoffs, setActiveBackoffs] = useState(0);
  const [running, setRunning] = useState(false);
  const [hasRun, setHasRun] = useState(false);
  const [fixingId, setFixingId] = useState<string | null>(null);
  const [lastCheckedAt, setLastCheckedAt] = useState('');

  const displayedChecks = checks ?? idleChecks;
  const latestChecksRef = useRef(displayedChecks);
  latestChecksRef.current = displayedChecks;
  const runChecksRef = useRef<() => Promise<void>>(() => Promise.resolve());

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

  const openDiagModal = useCallback(
    (opts?: { checks?: DiagnosticCheckCardModel[]; running?: boolean; completedCount?: number; activeCheckLabel?: string; preExpandId?: string }) => {
      openDiagnosticsModal({
        checks: opts?.checks ?? latestChecksRef.current,
        running: opts?.running ?? running,
        completedCount: opts?.completedCount,
        activeCheckLabel: opts?.activeCheckLabel,
        preExpandId: opts?.preExpandId,
        onRunChecks: () => runChecksRef.current(),
        onOpenDoctor,
        onOpenAiDoctor,
        onQuickFix: (fixId, label) => {
          void handleQuickFix(fixId, label).then(() => runChecksRef.current());
        },
      });
    },
    [running, onOpenDoctor, onOpenAiDoctor, handleQuickFix],
  );

  const runChecks = useCallback(async () => {
    const suffix = tr('проверки', 'checks');
    const pendingList = buildIdleChecks(fwLabel);
    setRunning(true);
    setHasRun(true);
    const liveResults: DiagnosticCheckCardModel[] = [...pendingList];
    let doneCount = 0;
    const activeNames = new Set(pendingList.map((c) => c.label));
    const pushProgress = (id: string, card: DiagnosticCheckCardModel) => {
      const idx = liveResults.findIndex((c) => c.id === id);
      if (idx >= 0) liveResults[idx] = card;
      activeNames.delete(card.label);
      doneCount += 1;
      setChecks([...liveResults]);
      updateDiagnosticsModalSnapshot(
        [...liveResults],
        true,
        doneCount,
        activeNames.values().next().value,
      );
    };

    openDiagModal({
      checks: [...liveResults],
      running: true,
      completedCount: 0,
      activeCheckLabel: pendingList[0]?.label,
    });

    const dnsP = endpoints.dns.dnsCheck({ domain: 'www.youtube.com' }).then(
      (val) => {
        const rec = asRecord(val);
        const ok = asBool(rec.ok, true);
        const ms = asNumber(rec.latency_ms, 0);
        pushProgress('dns', {
          id: 'dns',
          label: `DNS ${suffix}`,
          status: ok ? 'ok' : 'error',
          detail: ok ? `${asString(rec.domain, 'www.youtube.com')}${ms > 0 ? ` · ${ms} ms` : ''}` : asString(rec.error, tr('Ошибка DNS', 'DNS failed')),
          items: [
            { key: 'Domain', value: asString(rec.domain, 'www.youtube.com'), state: ok ? 'ok' : 'error' },
            ...(ms > 0 ? [{ key: 'Latency', value: `${ms} ms`, state: 'info' as const }] : []),
            ...(asArray(rec.ips).length > 0 ? [{ key: 'IPs', value: asArray(rec.ips).map((v) => asString(v)).join(', '), state: 'info' as const }] : []),
          ],
        });
      },
      (err) => {
        pushProgress('dns', { id: 'dns', label: `DNS ${suffix}`, status: 'error', detail: extractErrorMessage(err, tr('Ошибка запроса', 'Failed')), items: [] });
      },
    );

    const coreP = endpoints.diagnostics.coreHealth().then(
      (val) => {
        const rec = asRecord(val);
        const ok = asBool(rec.ok, false) && asBool(rec.healthy, true);
        pushProgress('core', {
          id: 'core',
          label: `Tachyon Core ${suffix}`,
          status: ok ? 'ok' : 'error',
          detail: ok ? tr('Ядро отвечает', 'Core healthy') : asString(rec.error, tr('Сбой ядра', 'Core degraded')),
          quickFix: ok ? undefined : { id: 'restart_core', label: tr('Перезапустить ядро', 'Restart core'), riskTier: 'safe' },
          items: [
            { key: 'Running', value: asBool(rec.ok, false) ? 'yes' : 'no', state: asBool(rec.ok, false) ? 'ok' : 'error' },
            ...(asString(rec.version) ? [{ key: 'Version', value: asString(rec.version), state: 'info' as const }] : []),
          ],
        });
      },
      (err) => {
        pushProgress('core', {
          id: 'core',
          label: `Tachyon Core ${suffix}`,
          status: 'error',
          detail: extractErrorMessage(err, tr('Ядро недоступно', 'Core unreachable')),
          quickFix: { id: 'restart_core', label: tr('Перезапустить ядро', 'Restart core'), riskTier: 'safe' },
          items: [],
        });
      },
    );

    const inboundsP = endpoints.diagnostics.inboundsCheck().then(
      (val) => {
        const rec = asRecord(val);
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
          pushProgress('inbounds', {
            id: 'inbounds',
            label: `Inbounds ${suffix}`,
            status: hasErr ? 'error' : hasWarn ? 'warn' : 'ok',
            detail: tr(`Активных: ${enabledCount}`, `Enabled: ${enabledCount}`),
            items: parsedItems,
          });
        } else {
          pushProgress('inbounds', { id: 'inbounds', label: `Inbounds ${suffix}`, status: 'ok', detail: tr('Активных: 0', 'Enabled: 0'), items: [] });
        }
      },
      (err) => {
        pushProgress('inbounds', { id: 'inbounds', label: `Inbounds ${suffix}`, status: 'warn', detail: extractErrorMessage(err, tr('Недоступно', 'Unavailable')), items: [] });
      },
    );

    const nftP = endpoints.diagnostics.nftCheck().then(
      (val) => {
        const rec = asRecord(val);
        const na = asBool(rec.not_applicable, false);
        const tableExist = asBool(rec.table_exist ?? rec.table_present, false);
        const mangleOk = asBool(rec.rules_mangle_exist, false);
        const proxyOk = asBool(rec.rules_proxy_exist, false);
        const nftStatus: DiagnosticCheckCardModel['status'] = na ? 'ok' : tableExist ? (mangleOk || proxyOk ? 'ok' : 'warn') : 'error';
        pushProgress('nft', {
          id: 'nft',
          label: `${fwLabel} ${suffix}`,
          status: nftStatus,
          detail: na
            ? tr('Не требуется (TUN/SOCKS/eBPF)', 'Not required (TUN/SOCKS/eBPF)')
            : `${asString(rec.table_name, 'TachyonTable')} · ${tableExist ? tr('таблица активна', 'table active') : tr('таблица отсутствует', 'table missing')}`,
          quickFix: nftStatus === 'error' ? { id: 'restart_core', label: tr('Перезапустить ядро', 'Restart core'), riskTier: 'safe' } : undefined,
          items: na
            ? [{ key: 'Mode', value: 'N/A', state: 'info' }]
            : [
                { key: 'Table', value: tableExist ? 'present' : 'missing', state: tableExist ? 'ok' : 'error' },
                { key: 'Mangle rules', value: String(asNumber(rec.mangle_rules_count, 0)), state: mangleOk ? 'ok' : 'warn' },
                { key: 'Proxy rules', value: String(asNumber(rec.proxy_rules_count, 0)), state: proxyOk ? 'ok' : 'warn' },
              ],
        });
      },
      (err) => {
        pushProgress('nft', { id: 'nft', label: `${fwLabel} ${suffix}`, status: 'warn', detail: extractErrorMessage(err, tr('Недоступно', 'Unavailable')), items: [] });
      },
    );

    const outboundsP = endpoints.runtime.sectionState().catch(() => ({})).then(async (rtRaw) => {
      const storeSections = asArray(appStore.getState().store?.sections)
        .map(asRecord)
        .filter((s) => s.enabled !== false && s.enabled !== '0');
      const rtState = asRecord(rtRaw);
      const secCache = asRecord(rtState.section_cache);
      const prioMap = asRecord(rtState.priority);
      const errMap = asRecord(rtState.errors);

      const outboundItems = await Promise.all(
        storeSections.map(async (sec): Promise<DiagnosticCheckCardModel['items'][number]> => {
          const id = asString(sec.id ?? sec['.name']).trim();
          const label = asString(sec.label ?? sec.name, id).trim() || id;
          const action = asString(sec.action).trim().toLowerCase();
          if (action === 'block' || action === 'reject') {
            return { key: label, value: tr('Активно (Блокировка)', 'Active (Block)'), state: 'ok' };
          }
          if (action === 'bypass' || action === 'direct') {
            return { key: label, value: tr('Активно (Напрямую)', 'Active (Direct)'), state: 'ok' };
          }
          if (action === 'dns') {
            return { key: label, value: tr('Активно (DNS)', 'Active (DNS)'), state: 'ok' };
          }
          if (action === 'desync') {
            return { key: label, value: tr('Активно (Десинхронизация)', 'Active (Desync)'), state: 'ok' };
          }
          const cacheRec = asRecord(secCache[id]);
          const prioRec = asRecord(prioMap[id]);
          const activeNode = asString(
            prioRec.active_node || prioRec.selected || cacheRec.active_node || cacheRec.selected || sec.selected_node || sec.outbound || id,
          ).trim();
          const pfx = activeNode ? `[${activeNode}] ` : '';
          const secErr = asString(errMap[id] ?? cacheRec.error).trim();
          if (secErr) {
            return { key: label, value: `${pfx}${tr('Ошибка', 'Error')}: ${secErr}`, state: 'error' };
          }
          try {
            const delayRes = asRecord(await endpoints.core.nodeDelay({ tag: activeNode || id }));
            const ms = asNumber(delayRes.delay_ms ?? delayRes.delay ?? delayRes.latency_ms, 0);
            if (ms > 0) {
              return { key: label, value: activeNode && activeNode !== id ? `${activeNode} · ${ms} ms` : `${ms} ms`, state: 'ok' };
            }
            const reason = asString(delayRes.reason || delayRes.error || delayRes.message).trim();
            return {
              key: label,
              value: `${pfx}${tr('Нет ответа', 'Not responding')}${reason ? `: ${reason}` : ''}`,
              state: action === 'vpn' ? 'warn' : 'error',
            };
          } catch (err) {
            return { key: label, value: `${pfx}${extractErrorMessage(err, tr('Нет ответа', 'Not responding'))}`, state: 'warn' };
          }
        }),
      );

      if (outboundItems.length > 0) {
        const allOk = outboundItems.every((it) => it.state === 'ok');
        const anyOk = outboundItems.some((it) => it.state !== 'error');
        const outStatus: DiagnosticCheckCardModel['status'] = allOk ? 'ok' : anyOk ? 'warn' : 'error';
        const okCount = outboundItems.filter((it) => it.state === 'ok').length;
        pushProgress('outbounds', {
          id: 'outbounds',
          label: `Outbounds ${suffix}`,
          status: outStatus,
          detail: tr(`Работают: ${okCount} / ${outboundItems.length}`, `Healthy: ${okCount} / ${outboundItems.length}`),
          quickFix: outStatus === 'error' || outStatus === 'warn' ? { id: 'reset_outbound_pool', label: tr('Сбросить пул узлов', 'Reset node pool'), riskTier: 'safe' } : undefined,
          items: outboundItems,
        });
      } else {
        const proxyFallback = await endpoints.diagnostics.proxyCheck().catch(() => null);
        const rec = asRecord(proxyFallback);
        const ok = proxyFallback ? asBool(rec.ok, true) : true;
        const lines = asString(rec.report ?? rec.output).split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
        pushProgress('outbounds', {
          id: 'outbounds',
          label: `Outbounds ${suffix}`,
          status: ok ? 'ok' : 'warn',
          detail: lines[0] || (ok ? tr('Активных секций нет', 'No active sections') : tr('Обнаружены замечания', 'Issues found')),
          quickFix: ok ? undefined : { id: 'reset_outbound_pool', label: tr('Сбросить пул узлов', 'Reset node pool'), riskTier: 'safe' },
          items: lines.slice(0, 8).map((line, idx) => ({
            key: `#${idx + 1}`,
            value: line,
            state: /error|fail/i.test(line) ? 'error' : /warn/i.test(line) ? 'warn' : 'ok',
          })),
        });
      }
    });

    const fakeipP = endpoints.dns.fakeipCheck().then(
      (val) => {
        const rec = asRecord(val);
        const fakeipEnabled = asBool(rec.fakeip_enabled, false);
        const fakeipV4Ok = asBool(rec.fakeip_v4, asBool(rec.fakeip, false));
        const exitIp = asString(rec.IP ?? rec.IPv4);
        pushProgress('fakeip', {
          id: 'fakeip',
          label: `FakeIP ${suffix}`,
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
      },
      (err) => {
        pushProgress('fakeip', { id: 'fakeip', label: `FakeIP ${suffix}`, status: 'warn', detail: extractErrorMessage(err, tr('Недоступно', 'Unavailable')), items: [] });
      },
    );

    const healP = endpoints.diagnostics.selfHealStatus().catch(() => null);
    const doctorP = endpoints.diagnostics.doctor().catch(() => null);

    await Promise.all([dnsP, coreP, inboundsP, nftP, outboundsP, fakeipP]);
    const [healVal, doctorVal] = await Promise.all([healP, doctorP]);

    if (healVal) {
      setActiveBackoffs(asArray(asRecord(healVal).active_backoffs).length);
    }
    if (doctorVal) {
      const parsed = asArray(asRecord(doctorVal).findings).map((item) => {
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

    setChecks([...liveResults]);
    setLastCheckedAt(new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' }));
    setRunning(false);
    updateDiagnosticsModalSnapshot([...liveResults], false, liveResults.length, '');
  }, [fwLabel, openDiagModal]);

  runChecksRef.current = runChecks;

  const okCount = displayedChecks.filter((c) => c.status === 'ok').length;
  const warnCount = displayedChecks.filter((c) => c.status === 'warn').length;
  const errCount = displayedChecks.filter((c) => c.status === 'error').length;
  const summaryTone = running
    ? 'loading'
    : errCount > 0
      ? 'error'
      : warnCount > 0
        ? 'warning'
        : okCount > 0
          ? 'success'
          : 'loading';
  const summaryTitle = running
    ? tr('Проверка подсистем...', 'Checking subsystems...')
    : errCount > 0
      ? tr('Обнаружены ошибки', 'Errors detected')
      : warnCount > 0
        ? tr('Есть предупреждения', 'Warnings detected')
        : tr('Все подсистемы в норме', 'All subsystems healthy');

  const rawMode = asString(
    storeSettings?.inbound_mode ||
      asRecord(bootstrap?.system).inbound_mode ||
      storeSettings?.proxy_mode ||
      asRecord(bootstrap?.system).proxy_mode,
    'tproxy',
  ).trim().toLowerCase();
  const modeTag =
    rawMode === 'tun'
      ? 'TUN'
      : rawMode === 'socks'
        ? 'SOCKS'
        : rawMode === 'ebpf'
          ? 'eBPF'
          : rawMode === 'redirect'
            ? 'REDIRECT'
            : 'TPROXY';
  const headerSubtitle = tr(
    `DNS · ${modeTag} · ${fwLabel} · FakeIP · Маршруты`,
    `DNS · ${modeTag} · ${fwLabel} · FakeIP · Outbounds`,
  );

  return (
    <section class="tachyon_diagnostic-page__left-bar">
      <header class="tachyon_diagnostic-page__left-bar__header">
        <div class="tachyon_diagnostic-page__left-bar__header-titles">
          <b class="tachyon_diagnostic-page__left-bar__title">
            <IconActivity size={14} />
            {tr('Состояние системы и подсистем', 'System Health & Subsystems')}
          </b>
          <span class="tachyon_diagnostic-page__left-bar__subtitle">{headerSubtitle}</span>
        </div>
        <div class="tachyon_diagnostic-page__run_check_wrapper">
          {activeBackoffs > 0 && (
            <button
              type="button"
              class="btn tachyon-diag-btn--neutral"
              onClick={() => void endpoints.diagnostics.selfHealResetBackoff().then(() => runChecks())}
            >
              <IconRefresh size={12} />
              {tr('Сбросить backoff', 'Reset backoff')}
            </button>
          )}
          <button
            type="button"
            class="btn tachyon-diag-btn--action tachyon_diagnostic-run-btn"
            disabled={running}
            onClick={() => void runChecks()}
          >
            <IconSearch size={13} />
            {running ? tr('Проверяем, пожалуйста подождите', 'Checking, please wait') : tr('Запустить диагностику', 'Run Diagnostic')}
          </button>
        </div>
      </header>

      <div class="tachyon_diagnostic-page__checks">
        {(running || hasRun) && (
          <div class={`tachyon_diagnostic-summary-banner tachyon_diagnostic-summary-banner--${summaryTone}`}>
            <div class="tachyon_diagnostic-summary-banner__main">
              <div class="tachyon_diagnostic-summary-banner__title">
                {summaryTone === 'success' ? (
                  <IconCheck size={16} />
                ) : summaryTone === 'warning' || summaryTone === 'error' ? (
                  <IconWarning size={16} />
                ) : (
                  <IconActivity size={16} />
                )}
                <span>{summaryTitle}</span>
              </div>
              <div class="tachyon_diagnostic-summary-banner__subtitle">
                {`OK: ${okCount} · WARN: ${warnCount} · ERR: ${errCount}${lastCheckedAt ? ` · ${lastCheckedAt}` : ''}`}
              </div>
            </div>
          </div>
        )}

        <div class="tachyon_diagnostic-page__checks-grid">
          {displayedChecks.map((item) => (
            <DiagnosticCheckCard
              key={item.id}
              item={item}
              isOpen={item.status !== 'idle' && item.items.length > 0 && (expanded[item.id] ?? item.status === 'error')}
              running={running}
              fixing={Boolean(item.quickFix && fixingId === item.quickFix.id)}
              onToggle={(hasItems) => {
                if (hasItems) {
                  const curOpen = expanded[item.id] ?? item.status === 'error';
                  setExpanded((prev) => ({ ...prev, [item.id]: !curOpen }));
                }
                openDiagModal({ preExpandId: hasItems ? item.id : undefined });
              }}
              onQuickFix={(id, label, tier) => {
                void handleQuickFix(id, label, tier).then(() => runChecks());
              }}
            />
          ))}
        </div>

        {findings.length > 0 && (
          <div class="ty-stack" style={{ gap: '8px', borderTop: '1px solid var(--border)', paddingTop: '10px' }}>
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px' }}>
              <b style={{ fontSize: '12.5px' }}>{tr(`Проблемы Doctor (${findings.length})`, `Doctor findings (${findings.length})`)}</b>
              {onOpenDoctor && (
                <button type="button" class="btn btn-sm" onClick={() => onOpenDoctor()}>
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
      </div>
    </section>
  );
}
