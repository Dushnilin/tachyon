import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { apiClient } from '../../../api/client';
import { endpoints } from '../../../api/endpoints';
import {
  IconCheck,
  IconClock,
  IconClose,
  IconCopy,
  IconDownload,
  IconRefresh,
  IconWarning,
  IconWrench,
} from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { Switch } from '../../../components/Switch';
import { tr } from '../../../i18n';
import { appStore } from '../../../store/appStore';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import { asArray, asRecord, asString, copyText, downloadBlobFile, extractErrorMessage } from '../helpers';
import { DiagnosticCheckCard } from '../diagnostic/DiagnosticCheckCard';
import {
  getDiagnosticsModalOptions,
  setDiagnosticsModalOptions,
  subscribeDiagnosticsModal,
  type DiagnosticCheckCardModel,
  type DiagnosticsModalOptions,
} from '../diagnostic/diagnosticsModalState';

const copyWithToast = (text: string, okMsg: string) =>
  void copyText(text).then((ok) =>
    showToast(ok ? okMsg : tr('Ошибка', 'Error'), ok ? 'success' : 'warn'),
  );

function CopyDownloadActions({ filename, text, copiedMsg, modalId }: { filename: string; text: string; copiedMsg: string; modalId: string }) {
  return (
    <ModalActions>
      <button type="button" class="btn btn-sm" disabled={!text} onClick={() => downloadBlobFile(text, filename, 'text/plain;charset=utf-8')}>
        <IconDownload size={12} />
        {tr('Скачать', 'Download')}
      </button>
      <button type="button" class="btn btn-sm" onClick={() => copyWithToast(text, copiedMsg)}>
        <IconCopy size={12} />
        {tr('Копировать', 'Copy')}
      </button>
      <button type="button" class="btn btn-sm" onClick={() => closeModal(modalId)}>
        {tr('Закрыть', 'Close')}
      </button>
    </ModalActions>
  );
}

function DiagnosticsModalContent({ modalId }: { modalId: string }) {
  const [snap, setSnap] = useState<DiagnosticsModalOptions | null>(() => getDiagnosticsModalOptions());
  const [expanded, setExpanded] = useState<Record<string, boolean>>(() => {
    const pre = getDiagnosticsModalOptions()?.preExpandId;
    return pre ? { [pre]: true } : {};
  });

  useEffect(() => {
    const sync = () => {
      const cur = getDiagnosticsModalOptions();
      setSnap(cur ? { ...cur } : null);
      if (cur?.preExpandId) {
        const id = cur.preExpandId;
        setExpanded((prev) => (prev[id] ? prev : { ...prev, [id]: true }));
      }
    };
    const unsub = subscribeDiagnosticsModal(sync);
    sync();
    return unsub;
  }, []);

  const checks = snap?.checks ?? [];
  const running = Boolean(snap?.running);
  const totalCount = checks.length;
  const applicableTotal = checks.filter((c) => c.status !== 'skipped').length;
  const summaryTotal = applicableTotal > 0 ? applicableTotal : totalCount;
  const completedCount =
    snap?.completedCount !== undefined
      ? Math.min(snap.completedCount, summaryTotal)
      : checks.filter((c) => c.status !== 'idle' && c.status !== 'skipped').length;
  const passed = checks.filter((c) => c.status === 'ok').length;
  const warns = checks.filter((c) => c.status === 'warn').length;
  const errs = checks.filter((c) => c.status === 'error').length;
  const totalAssertions = checks.reduce((acc, c) => acc + c.items.length, 0);
  const passedAssertions = checks.reduce(
    (acc, c) => acc + c.items.filter((i) => i.state === 'ok' || i.state === 'info').length,
    0,
  );
  const progressPct = summaryTotal > 0 ? Math.round((completedCount / Math.max(1, summaryTotal)) * 100) : 0;

  const bannerState = running ? 'running' : errs > 0 ? 'error' : warns > 0 ? 'warn' : 'ok';
  const severityRank = (s: DiagnosticCheckCardModel['status']) =>
    s === 'error' ? 0 : s === 'warn' ? 1 : s === 'idle' ? 2 : 3;
  const ordered = running ? checks : [...checks].sort((a, b) => severityRank(a.status) - severityRank(b.status));

  const collapsible = checks.filter((c) => c.items.length > 0 && c.status !== 'idle' && c.status !== 'skipped');
  const allExpanded = collapsible.length > 0 && collapsible.every((c) => Boolean(expanded[c.id]));

  const toggleAll = () => {
    const next: Record<string, boolean> = {};
    for (const c of checks) next[c.id] = allExpanded ? c.status === 'error' : true;
    setExpanded(next);
  };

  const buildReport = () => {
    const boot = appStore.getState().bootstrap;
    const sys = asRecord(boot?.system);
    const plat = asRecord(boot?.platform);
    return [
      '=== Tachyon Diagnostics ===',
      `Version: ${asString(sys.tachyon_version ?? boot?.version, '?')} | Core: ${asString(sys.tachyon_core_version, '?')}`,
      `OS: ${asString(sys.openwrt_release ?? plat.os, '?')} | Device: ${asString(sys.router_model ?? plat.model, '?')}`,
      ...checks.flatMap((c) => [
        `\n[${c.status.toUpperCase()}] ${c.label} — ${c.detail}`,
        ...c.items.map((i) => `  - [${i.state.toUpperCase()}] ${i.key}${i.value ? `: ${i.value}` : ''}`),
      ]),
    ].join('\n');
  };

  const hasIssues = !running && (errs > 0 || warns > 0);
  const subtitle = running
    ? snap?.activeCheckLabel
      ? `${tr('Проверяется', 'Checking')}: ${snap.activeCheckLabel}...`
      : tr('Пожалуйста, подождите...', 'Please wait...')
    : [
        `PASS: ${passed}`,
        `WARN: ${warns}`,
        `FAIL: ${errs}`,
        ...(totalAssertions > 0 ? [`CHECKS: ${passedAssertions}/${totalAssertions} OK`] : []),
      ].join(' · ');

  return (
    <div class="tachyon_diagnostic-modal">
      <div class={`tachyon_diagnostic-summary-banner tachyon_diagnostic-summary-banner--${bannerState}`}>
        <div class="tachyon_diagnostic-summary-banner__main">
          <b class="tachyon_diagnostic-summary-banner__title">
            {running ? <IconClock size={18} /> : errs > 0 ? <IconClose size={18} /> : warns > 0 ? <IconWarning size={18} /> : <IconCheck size={18} />}
            <span>
              {running
                ? `${tr('Выполняется диагностика подсистем', 'Running subsystem diagnostics')}: ${completedCount} / ${summaryTotal}`
                : errs > 0
                  ? `${tr('Обнаружены ошибки в подсистемах', 'Subsystem errors detected')} (${errs})`
                  : warns > 0
                    ? `${tr('Диагностика завершена с предупреждениями', 'Diagnostics finished with warnings')} (${warns})`
                    : `${tr('Все подсистемы работают исправно', 'All subsystems are healthy')} (${passed} / ${summaryTotal})`}
            </span>
          </b>
          <span class="tachyon_diagnostic-summary-banner__subtitle">{subtitle}</span>
        </div>
        <div class="tachyon_diagnostic-modal__toolbar">
          <button type="button" class="btn btn-sm" disabled={running || completedCount === 0} onClick={toggleAll}>
            {allExpanded ? tr('Свернуть все', 'Collapse all') : tr('Развернуть все', 'Expand all')}
          </button>
          <button
            type="button"
            class="btn btn-sm"
            disabled={running || completedCount === 0}
            onClick={() => copyWithToast(buildReport(), tr('Отчёт скопирован', 'Report copied'))}
          >
            <IconCopy size={12} />
            {tr('Скопировать отчёт', 'Copy report')}
          </button>
          {hasIssues && snap?.onOpenDoctor && (
            <button
              type="button"
              class="btn btn-primary btn-sm"
              onClick={() => {
                closeModal(modalId);
                snap.onOpenDoctor?.(true);
              }}
            >
              <IconWrench size={12} />
              {tr('Автоисправление', 'Auto-repair')}
            </button>
          )}
          {hasIssues && snap?.onOpenAiDoctor && (
            <button
              type="button"
              class="btn btn-sm"
              onClick={() => {
                closeModal(modalId);
                snap.onOpenAiDoctor?.();
              }}
            >
              <IconWrench size={12} />
              {tr('ИИ-доктор', 'AI Doctor')}
            </button>
          )}
        </div>
      </div>

      {running && (
        <div class="tachyon_diagnostic-modal__progress-track" role="progressbar" aria-valuenow={progressPct} aria-valuemin={0} aria-valuemax={100}>
          <div class="tachyon_diagnostic-modal__progress-bar" style={{ width: `${progressPct}%` }} />
        </div>
      )}

      <div class="tachyon_diagnostic-modal__checks-grid">
        {ordered.map((c) => {
          const isOpen = c.status !== 'idle' && c.items.length > 0 && (expanded[c.id] ?? c.status === 'error');
          return (
            <DiagnosticCheckCard
              key={c.id}
              item={c}
              isOpen={isOpen}
              running={running}
              onToggle={(hasItems) => hasItems && setExpanded((prev) => ({ ...prev, [c.id]: !isOpen }))}
              onQuickFix={
                snap?.onQuickFix
                  ? (id, label, riskTier) =>
                      (snap.onQuickFix as ((fixId: string, label?: string, riskTier?: string) => void) | undefined)?.(
                        id,
                        label,
                        riskTier,
                      )
                  : undefined
              }
            />
          );
        })}
      </div>

      <div class="tachyon_diagnostic-modal__footer">
        <button type="button" class="btn btn-primary btn-sm" disabled={running} onClick={() => void snap?.onRunChecks()}>
          <IconRefresh size={12} />
          {running ? tr('Выполняется проверка…', 'Checking…') : tr('Повторить проверку', 'Re-run checks')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </div>
    </div>
  );
}

export function openDiagnosticsModal(options: DiagnosticsModalOptions): void {
  setDiagnosticsModalOptions(options);
  const modalId = 'diag-full-checks';
  openModal({
    id: modalId,
    title: tr('Диагностика состояния и подсистем', 'System & Subsystem Diagnostics'),
    size: 'xl',
    onClose: () => {
      setDiagnosticsModalOptions(null);
    },
    content: <DiagnosticsModalContent modalId={modalId} />,
  });
}

function openTextModal(
  modalId: string,
  title: string,
  filename: string,
  fetcher: (masked?: boolean) => Promise<string>,
  opts: { masked?: boolean; pollMs?: number; empty?: string; preClass?: string; useSwitch?: boolean; defaultAuto?: boolean; label?: string },
) {
  function Body() {
    const [masked, setMasked] = useState(true);
    const [auto, setAuto] = useState(opts.defaultAuto ?? false);
    const [text, setText] = useState('');
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);
    const preRef = useRef<HTMLPreElement | null>(null);
    const initialScrollPendingRef = useRef(Boolean(opts.useSwitch));
    const stickToBottomRef = useRef(Boolean(opts.useSwitch));
    const selActive = () => Boolean(opts.useSwitch && typeof window !== 'undefined' && window.getSelection?.()?.toString());
    const load = useCallback(async (m = masked) => {
      if (selActive()) return;
      try {
        const pre = preRef.current;
        stickToBottomRef.current =
          Boolean(opts.useSwitch) &&
          (initialScrollPendingRef.current ||
            !pre ||
            pre.scrollTop + pre.clientHeight >= pre.scrollHeight - 16);
        const next = await fetcher(m);
        if (selActive()) return;
        initialScrollPendingRef.current = false;
        setText(next);
        setError(null);
      } catch (err) {
        setError(extractErrorMessage(err, tr('Ошибка', 'Error')));
      } finally {
        setLoading(false);
      }
    }, [masked]);
    useEffect(() => {
      if (stickToBottomRef.current && preRef.current) {
        preRef.current.scrollTop = preRef.current.scrollHeight;
      }
    }, [text]);
    useEffect(() => {
      void load(masked);
    }, [masked, load]);
    useEffect(() => {
      if (!opts.pollMs || !auto) return;
      const t = setInterval(() => {
        if (typeof document === 'undefined' || !document.hidden) void load(masked);
      }, opts.pollMs);
      return () => clearInterval(t);
    }, [auto, masked, load]);
    return (
      <div class="ty-stack" style={{ gap: '10px' }}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '8px' }}>
          {opts.masked ? (
            <label class="ty-fuzzer-chip">
              <input type="checkbox" checked={masked} onChange={(e) => setMasked((e.currentTarget as HTMLInputElement).checked)} />
              <span>{tr('Скрывать чувствительные значения', 'Mask sensitive values')}</span>
            </label>
          ) : opts.useSwitch ? (
            <Switch checked={auto} onChange={setAuto} label={opts.label} />
          ) : (
            <label class="ty-fuzzer-chip">
              <input type="checkbox" checked={auto} onChange={(e) => setAuto((e.currentTarget as HTMLInputElement).checked)} />
              <span>{opts.label}</span>
            </label>
          )}
          <button type="button" class="btn btn-sm" disabled={opts.masked && loading} onClick={() => void load(masked)}>
            <IconRefresh size={12} />
            {tr('Обновить', 'Refresh')}
          </button>
        </div>
        {error && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}
        <pre ref={preRef} class={opts.preClass || 'config-pre'} style={{ maxHeight: '440px', fontSize: '11.5px', margin: 0 }}>
          {loading && !text ? tr('Загрузка...', 'Loading...') : text || opts.empty || '—'}
        </pre>
        <CopyDownloadActions filename={filename} text={text} copiedMsg={tr('Скопировано', 'Copied')} modalId={modalId} />
      </div>
    );
  }
  openModal({ id: modalId, title, size: 'xl', content: <Body /> });
}

export const openViewLogsModal = () =>
  openTextModal(
    'diag-view-logs',
    tr('Журнал событий (auto-refresh 2s)', 'View Logs (auto-refresh 2s)'),
    'tachyon-logs.txt',
    async () => {
      const res = asRecord(await endpoints.monitoring.logs({ limit: 300 }));
      return asArray(res.logs ?? res.lines).map((l) => asString(l)).filter(Boolean).join('\n');
    },
    { pollMs: 2000, defaultAuto: true, useSwitch: true, preClass: 'logs-box', label: tr('Автообновление', 'Auto-refresh'), empty: tr('Логи пока пусты...', 'No log lines yet...') },
  );

export const openCoreConfigModal = () =>
  openTextModal(
    'diag-core-config',
    tr('Конфигурация Tachyon Core', 'Tachyon Core Configuration'),
    'tachyon.yaml',
    async (isMasked = true) => {
      const res = asRecord(await endpoints.core.config(isMasked));
      const cfg = res.config ?? res;
      return typeof cfg === 'string' ? cfg : JSON.stringify(cfg, null, 2);
    },
    { masked: true },
  );

export const openGlobalCheckModal = () =>
  openTextModal(
    'diag-global-check',
    tr('Сводная проверка (Global Check)', 'Global Check'),
    'tachyon-global-check.txt',
    async (isMasked = true) => {
      const res = asRecord(await endpoints.diagnostics.globalCheck(isMasked));
      return asString(res.report ?? res.output, JSON.stringify(res, null, 2));
    },
    { masked: true },
  );

export const openPrometheusMetricsModal = () =>
  openTextModal(
    'diag-prometheus-metrics',
    tr('Метрики Prometheus (/api/core/metrics)', 'Prometheus Metrics (/metrics)'),
    'tachyon-metrics.txt',
    () => apiClient.getText('/api/core/metrics'),
    { pollMs: 5000, defaultAuto: false, label: tr('Автообновление (5с)', 'Auto-refresh (5s)') },
  );
