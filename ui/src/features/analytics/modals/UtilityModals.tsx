import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { apiClient } from '../../../api/client';
import { endpoints } from '../../../api/endpoints';
import { IconCopy, IconRefresh, IconWrench } from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { appStore } from '../../../store/appStore';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import { asArray, asRecord, asString, copyText, extractErrorMessage } from '../helpers';

import {
  getDiagnosticsModalOptions,
  setDiagnosticsModalOptions,
  subscribeDiagnosticsModal,
  type DiagnosticCheckCardModel,
  type DiagnosticsModalOptions,
} from '../diagnostic/diagnosticsModalState';

function DiagnosticsModalContent({ modalId }: { modalId: string }) {
  const [snap, setSnap] = useState<DiagnosticsModalOptions | null>(() => getDiagnosticsModalOptions());
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});

  useEffect(() => {
    const sync = () => {
      const cur = getDiagnosticsModalOptions();
      setSnap(cur ? { ...cur } : null);
    };
    const unsub = subscribeDiagnosticsModal(sync);
    sync();
    return unsub;
  }, []);

  const checks = snap?.checks ?? [];
  const running = Boolean(snap?.running);
  const passed = checks.filter((c) => c.status === 'ok').length;
  const warns = checks.filter((c) => c.status === 'warn').length;
  const errs = checks.filter((c) => c.status === 'error').length;
  const allItems = checks.flatMap((c) => c.items.filter((it) => it.state !== 'info'));
  const totalAssertions = allItems.length > 0 ? allItems.length : checks.length;
  const passedAssertions =
    allItems.length > 0
      ? allItems.filter((it) => it.state === 'ok').length
      : passed;
  const ordered = running ? checks : [...checks].sort((a, b) => {
    const rank = (s: DiagnosticCheckCardModel['status']) => (s === 'error' ? 0 : s === 'warn' ? 1 : s === 'idle' ? 2 : 3);
    return rank(a.status) - rank(b.status);
  });

  const expandAll = () => {
    const next: Record<string, boolean> = {};
    for (const c of checks) next[c.id] = true;
    setExpanded(next);
  };

  const collapseNonErrors = () => {
    const next: Record<string, boolean> = {};
    for (const c of checks) next[c.id] = c.status === 'error';
    setExpanded(next);
  };

  const allExpanded = checks.filter((c) => c.items.length > 0).every((c) => Boolean(expanded[c.id]));

  const buildReport = () => {
    const boot = appStore.getState().bootstrap;
    const sys = asRecord(boot?.system);
    const plat = asRecord(boot?.platform);
    const version = asString(sys.tachyon_version ?? boot?.version, '—');
    const engine = asString(sys.active_engine, 'tachyon-core');
    const os = asString(sys.openwrt_release ?? plat.os, 'OpenWrt');
    const device = asString(sys.router_model ?? plat.model, 'Router');
    const header = `System: ${version} | ${engine} | ${os} | ${device}`;
    const body = checks.map((c) => {
      const lines = [`[${c.status.toUpperCase()}] ${c.label} — ${c.detail}`];
      for (const item of c.items) {
        lines.push(`  - [${item.state.toUpperCase()}] ${item.key}${item.value ? `: ${item.value}` : ''}`);
      }
      return lines.join('\n');
    }).join('\n\n');
    return `${header}\n\n${body}`;
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class={`tachyon-health-card ${errs > 0 ? 'is-error' : warns > 0 ? 'is-warn' : 'is-ok'}`} style={{ flexWrap: 'wrap' }}>
        <div>
          <strong style={{ fontSize: '13.5px' }}>
            {running
              ? tr('Выполняется диагностика подсистем...', 'Running subsystem diagnostics...')
              : errs > 0
                ? tr(`Обнаружены ошибки (${errs})`, `Subsystem errors detected (${errs})`)
                : warns > 0
                  ? tr(`Есть предупреждения (${warns})`, `Diagnostics finished with warnings (${warns})`)
                  : tr(`Все подсистемы в норме (${passed}/${checks.length})`, `All subsystems healthy (${passed}/${checks.length})`)}
          </strong>
          <div class="ty-muted" style={{ fontSize: '11.5px', fontFamily: 'var(--mono)' }}>
            {passedAssertions} / {totalAssertions} · PASS: {passed} · WARN: {warns} · FAIL: {errs}
          </div>
        </div>
        <div style={{ display: 'flex', gap: '6px', flexWrap: 'wrap' }}>
          <button type="button" class="btn btn-sm" onClick={allExpanded ? collapseNonErrors : expandAll}>
            {allExpanded ? tr('Свернуть без ошибок', 'Collapse non-errors') : tr('Развернуть все', 'Expand all')}
          </button>
          <button
            type="button"
            class="btn btn-sm"
            onClick={async () => {
              const ok = await copyText(buildReport());
              showToast(ok ? tr('Отчёт скопирован', 'Report copied') : tr('Не удалось скопировать', 'Copy failed'), ok ? 'success' : 'warn');
            }}
          >
            <IconCopy size={12} />
            {tr('Копировать отчёт', 'Copy report')}
          </button>
          {!running && (errs > 0 || warns > 0) && snap?.onOpenDoctor && (
            <button type="button" class="btn btn-primary btn-sm" onClick={() => { closeModal(modalId); snap.onOpenDoctor?.(); }}>
              <IconWrench size={12} />
              {tr('Запустить восстановление', 'Run doctor repair')}
            </button>
          )}
        </div>
      </div>

      {running && (
        <div class="ty-bench-progress"><div class="ty-bench-progress__fill" style={{ width: '65%' }} /></div>
      )}

      <div style={{ display: 'flex', flexDirection: 'column', gap: '8px', maxHeight: '55vh', overflowY: 'auto' }}>
        {ordered.map((c) => {
          const isOpen = expanded[c.id] ?? c.status === 'error';
          return (
            <div key={c.id} class={`tachyon-check-card ${c.status === 'ok' ? 'is-ok' : c.status === 'warn' ? 'is-warn' : c.status === 'error' ? 'is-error' : ''}`}>
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', cursor: c.items.length > 0 ? 'pointer' : 'default' }} onClick={() => c.items.length > 0 && setExpanded((prev) => ({ ...prev, [c.id]: !isOpen }))}>
                <div>
                  <strong style={{ fontSize: '13px' }}>{c.label}</strong>
                  <div class="ty-muted" style={{ fontSize: '12px' }}>{c.detail}</div>
                </div>
                <div style={{ display: 'flex', alignItems: 'center', gap: '6px', flexWrap: 'wrap' }}>
                  {c.quickFix && (c.status === 'error' || c.status === 'warn') && snap?.onQuickFix && (
                    <button
                      type="button"
                      class="btn btn-sm"
                      onClick={(e) => {
                        e.stopPropagation();
                        snap.onQuickFix?.(c.quickFix!.id, c.quickFix!.label);
                      }}
                    >
                      <IconWrench size={12} />
                      {c.quickFix.label}
                    </button>
                  )}
                  <span class={`badge ${c.status === 'ok' ? 'badge-ok' : c.status === 'warn' ? 'badge-warn' : c.status === 'error' ? 'badge-danger' : 'badge-off'}`}>
                    {c.status.toUpperCase()}
                  </span>
                </div>
              </div>
              {isOpen && c.items.length > 0 && (
                <div class="tbl-wrap">
                  <table class="ty-table" style={{ fontSize: '12px' }}>
                    <tbody>
                      {c.items.map((item, idx) => (
                        <tr key={`${item.key}-${idx}`}>
                          <td style={{ width: '16px' }}><span class={`tachyon-check-dot is-${item.state === 'info' ? 'ok' : item.state}`} /></td>
                          <td style={{ fontWeight: 500 }}>{item.key}</td>
                          <td style={{ fontFamily: 'var(--mono)' }}>{item.value || '—'}</td>
                          <td style={{ textAlign: 'right' }}>
                            {item.quickFixId && snap?.onQuickFix && (
                              <button type="button" class="btn btn-sm" onClick={() => snap.onQuickFix?.(item.quickFixId!, item.quickFixLabel)}>
                                {item.quickFixLabel || tr('Исправить', 'Fix')}
                              </button>
                            )}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          );
        })}
      </div>

      <ModalActions>
        <button type="button" class="btn btn-primary btn-sm" disabled={running} onClick={() => void snap?.onRunChecks()}>
          <IconRefresh size={12} />
          {running ? tr('Проверка...', 'Checking...') : tr('Перезапустить диагностику', 'Re-run diagnostics')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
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

function ViewLogsModalContent({ modalId }: { modalId: string }) {
  const [lines, setLines] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const preRef = useRef<HTMLPreElement | null>(null);

  const loadLogs = useCallback(async () => {
    try {
      const res = asRecord(await endpoints.monitoring.logs({ limit: 300 }));
      const raw = asArray(res.logs ?? res.lines).map((l) => asString(l)).filter(Boolean);
      setLines(raw);
      setError(null);
      if (preRef.current) {
        preRef.current.scrollTop = preRef.current.scrollHeight;
      }
    } catch (err) {
      setError(extractErrorMessage(err, tr('Не удалось загрузить логи', 'Failed to load logs')));
    }
  }, []);

  useEffect(() => {
    void loadLogs();
    const timer = setInterval(() => {
      if (typeof document !== 'undefined' && document.hidden) return;
      void loadLogs();
    }, 2000);
    return () => clearInterval(timer);
  }, [loadLogs]);

  const text = lines.join('\n');

  return (
    <div class="ty-stack" style={{ gap: '10px' }}>
      {error && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}
      <pre ref={preRef} class="logs-box" style={{ maxHeight: '420px', fontSize: '11.5px', margin: 0 }}>
        {text || tr('Логи пока пусты...', 'No log lines yet...')}
      </pre>
      <ModalActions>
        <button
          type="button"
          class="btn btn-sm"
          onClick={async () => {
            const ok = await copyText(text);
            showToast(ok ? tr('Логи скопированы', 'Logs copied') : tr('Не удалось скопировать', 'Copy failed'), ok ? 'success' : 'warn');
          }}
        >
          <IconCopy size={12} />
          {tr('Копировать', 'Copy')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => closeModal(modalId)}>{tr('Закрыть', 'Close')}</button>
      </ModalActions>
    </div>
  );
}

export function openViewLogsModal(): void {
  const modalId = 'diag-view-logs';
  openModal({
    id: modalId,
    title: tr('Журнал событий (auto-refresh 2s)', 'View Logs (auto-refresh 2s)'),
    size: 'xl',
    content: <ViewLogsModalContent modalId={modalId} />,
  });
}

function CoreConfigModalContent({ modalId }: { modalId: string }) {
  const [masked, setMasked] = useState(true);
  const [content, setContent] = useState('');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const loadConfig = useCallback(async (isMasked: boolean) => {
    setLoading(true);
    setError(null);
    try {
      const res = asRecord(await endpoints.core.config(isMasked));
      const cfg = res.config ?? res;
      setContent(typeof cfg === 'string' ? cfg : JSON.stringify(cfg, null, 2));
    } catch (err) {
      setError(extractErrorMessage(err, tr('Не удалось загрузить конфигурацию ядра', 'Failed to load core config')));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadConfig(masked);
  }, [masked, loadConfig]);

  return (
    <div class="ty-stack" style={{ gap: '10px' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '8px' }}>
        <label class="ty-fuzzer-chip">
          <input type="checkbox" checked={masked} onChange={(e) => setMasked((e.currentTarget as HTMLInputElement).checked)} />
          <span>{tr('Скрывать чувствительные значения', 'Mask sensitive values')}</span>
        </label>
        <button type="button" class="btn btn-sm" disabled={loading} onClick={() => void loadConfig(masked)}>
          <IconRefresh size={12} />
          {tr('Обновить', 'Refresh')}
        </button>
      </div>
      {error && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}
      <pre class="config-pre" style={{ maxHeight: '440px', fontSize: '11.5px', margin: 0 }}>
        {loading ? tr('Загрузка...', 'Loading...') : content || '—'}
      </pre>
      <ModalActions>
        <button type="button" class="btn btn-sm" onClick={async () => { const ok = await copyText(content); showToast(ok ? tr('Скопировано', 'Copied') : tr('Ошибка', 'Failed'), ok ? 'success' : 'warn'); }}>
          <IconCopy size={12} />
          {tr('Копировать', 'Copy')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => closeModal(modalId)}>{tr('Закрыть', 'Close')}</button>
      </ModalActions>
    </div>
  );
}

export function openCoreConfigModal(): void {
  const modalId = 'diag-core-config';
  openModal({
    id: modalId,
    title: tr('Конфигурация Tachyon Core', 'Tachyon Core Configuration'),
    size: 'xl',
    content: <CoreConfigModalContent modalId={modalId} />,
  });
}

function GlobalCheckModalContent({ modalId }: { modalId: string }) {
  const [masked, setMasked] = useState(true);
  const [report, setReport] = useState('');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const loadCheck = useCallback(async (isMasked: boolean) => {
    setLoading(true);
    setError(null);
    try {
      const res = asRecord(await endpoints.diagnostics.globalCheck(isMasked));
      setReport(asString(res.report ?? res.output, JSON.stringify(res, null, 2)));
    } catch (err) {
      setError(extractErrorMessage(err, tr('Не удалось выполнить global check', 'Global check failed')));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadCheck(masked);
  }, [masked, loadCheck]);

  return (
    <div class="ty-stack" style={{ gap: '10px' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '8px' }}>
        <label class="ty-fuzzer-chip">
          <input type="checkbox" checked={masked} onChange={(e) => setMasked((e.currentTarget as HTMLInputElement).checked)} />
          <span>{tr('Скрывать чувствительные значения', 'Mask sensitive values')}</span>
        </label>
        <button type="button" class="btn btn-sm" disabled={loading} onClick={() => void loadCheck(masked)}>
          <IconRefresh size={12} />
          {tr('Обновить', 'Refresh')}
        </button>
      </div>
      {error && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}
      <pre class="config-pre" style={{ maxHeight: '440px', fontSize: '12px', margin: 0 }}>
        {loading ? tr('Формирование отчёта...', 'Generating report...') : report || '—'}
      </pre>
      <ModalActions>
        <button type="button" class="btn btn-sm" onClick={async () => { const ok = await copyText(report); showToast(ok ? tr('Скопировано', 'Copied') : tr('Ошибка', 'Failed'), ok ? 'success' : 'warn'); }}>
          <IconCopy size={12} />
          {tr('Копировать', 'Copy')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => closeModal(modalId)}>{tr('Закрыть', 'Close')}</button>
      </ModalActions>
    </div>
  );
}

export function openGlobalCheckModal(): void {
  const modalId = 'diag-global-check';
  openModal({
    id: modalId,
    title: tr('Сводная проверка (Global Check)', 'Global Check'),
    size: 'xl',
    content: <GlobalCheckModalContent modalId={modalId} />,
  });
}

function PrometheusMetricsModalContent({ modalId }: { modalId: string }) {
  const [raw, setRaw] = useState('');
  const [autoRefresh, setAutoRefresh] = useState(true);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const loadMetrics = useCallback(async () => {
    try {
      const text = await apiClient.getText('/api/core/metrics');
      setRaw(text);
      setError(null);
    } catch (err) {
      setError(extractErrorMessage(err, tr('Не удалось получить метрики Prometheus', 'Failed to fetch metrics')));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadMetrics();
  }, [loadMetrics]);

  useEffect(() => {
    if (!autoRefresh) return;
    const timer = setInterval(() => {
      if (typeof document !== 'undefined' && document.hidden) return;
      void loadMetrics();
    }, 5000);
    return () => clearInterval(timer);
  }, [autoRefresh, loadMetrics]);

  return (
    <div class="ty-stack" style={{ gap: '10px' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '8px' }}>
        <label class="ty-fuzzer-chip">
          <input type="checkbox" checked={autoRefresh} onChange={(e) => setAutoRefresh((e.currentTarget as HTMLInputElement).checked)} />
          <span>{tr('Автообновление (5с)', 'Auto-refresh (5s)')}</span>
        </label>
        <button type="button" class="btn btn-sm" onClick={() => void loadMetrics()}>
          <IconRefresh size={12} />
          {tr('Обновить', 'Refresh')}
        </button>
      </div>
      {error && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}
      <pre class="config-pre" style={{ maxHeight: '440px', fontSize: '11.5px', margin: 0 }}>
        {loading ? tr('Загрузка метрик...', 'Loading metrics...') : raw || '—'}
      </pre>
      <ModalActions>
        <button type="button" class="btn btn-sm" onClick={async () => { const ok = await copyText(raw); showToast(ok ? tr('Метрики скопированы', 'Metrics copied') : tr('Ошибка', 'Failed'), ok ? 'success' : 'warn'); }}>
          <IconCopy size={12} />
          {tr('Копировать', 'Copy')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => closeModal(modalId)}>{tr('Закрыть', 'Close')}</button>
      </ModalActions>
    </div>
  );
}

export function openPrometheusMetricsModal(): void {
  const modalId = 'diag-prometheus-metrics';
  openModal({
    id: modalId,
    title: tr('Метрики Prometheus (/api/core/metrics)', 'Prometheus Metrics (/metrics)'),
    size: 'xl',
    content: <PrometheusMetricsModalContent modalId={modalId} />,
  });
}
