import { useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import {
  IconCheck,
  IconClock,
  IconClose,
  IconInfo,
  IconZap,
} from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { appStore } from '../../../store/appStore';
import { draftStore } from '../../../store/draftStore';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import {
  asArray,
  asBool,
  asNumber,
  asRecord,
  asString,
  extractErrorMessage,
} from '../helpers';

export interface DnsBenchmarkServerResult {
  id: string;
  provider: string;
  tag: string;
  type: string;
  address: string;
  latency: number;
  lossPct: number;
  status: string;
}

export interface DnsBenchmarkRecommendation {
  dns_type: string;
  dns_upstream_mode: string;
  dns_server: string[];
  bootstrap_dns_server: string[];
  dns_fallback_server: string[];
  reason: string;
}

export interface DnsBenchmarkModalOptions {
  onApplied?: (recommendation?: DnsBenchmarkRecommendation) => void;
}

function toStringArray(val: unknown): string[] {
  if (Array.isArray(val)) {
    return val.map((item) => asString(item).trim()).filter(Boolean);
  }
  if (typeof val === 'string') {
    return val
      .split(/[\s,;]+/)
      .map((item) => item.trim())
      .filter(Boolean);
  }
  return [];
}

function normalizeServerRow(raw: unknown, idx: number): DnsBenchmarkServerResult {
  const rec = asRecord(raw);
  const reachable = rec.reachable !== undefined ? asBool(rec.reachable, true) : true;
  const statusRaw = asString(rec.status).toLowerCase();
  const rawLat = rec.latency ?? rec.latency_ms ?? rec.rtt_ms;
  const parsedLat =
    rawLat === null || rawLat === undefined || rawLat === ''
      ? -1
      : asNumber(rawLat, -1);
  const isFailed =
    !reachable ||
    statusRaw === 'failed' ||
    statusRaw === 'error' ||
    statusRaw === 'timeout' ||
    parsedLat < 0 ||
    parsedLat >= 9999;

  const latency = isFailed ? -1 : Math.round(parsedLat);
  const derivedStatus = statusRaw
    ? isFailed
      ? 'failed'
      : statusRaw
    : isFailed
      ? 'failed'
      : latency < 40
        ? 'excellent'
        : latency < 80
          ? 'good'
          : latency < 120
            ? 'fair'
            : 'slow';

  const id = asString(rec.id, asString(rec.tag, `dns-${idx + 1}`));
  const address = asString(rec.address, asString(rec.server, asString(rec.url)));
  const provider = asString(rec.provider, asString(rec.name, id || address || 'DNS'));
  const lossRaw = rec.lossPct ?? rec.loss_pct ?? rec.loss;

  return {
    id,
    provider,
    tag: asString(rec.tag),
    type: asString(rec.type, asString(rec.protocol, 'udp')).toLowerCase(),
    address,
    latency,
    lossPct: Math.max(0, Math.min(100, Math.round(asNumber(lossRaw, isFailed ? 100 : 0)))),
    status: derivedStatus,
  };
}

function normalizeRecommendation(raw: unknown): DnsBenchmarkRecommendation | null {
  if (!raw || typeof raw !== 'object') return null;
  const rec = asRecord(raw);
  const primary = toStringArray(rec.dns_server ?? rec.dns_servers);
  if (primary.length === 0 && !asString(rec.dns_type)) return null;
  return {
    dns_type: asString(rec.dns_type, 'udp').toLowerCase(),
    dns_upstream_mode: asString(rec.dns_upstream_mode, 'parallel'),
    dns_server: primary,
    bootstrap_dns_server: toStringArray(rec.bootstrap_dns_server),
    dns_fallback_server: toStringArray(rec.dns_fallback_server),
    reason: asString(rec.reason),
  };
}

function ratingBadge(status: string, latency: number): { cls: string; text: string } {
  const norm = (status || (latency >= 0 && latency < 40 ? 'excellent' : 'good')).toLowerCase();
  if (norm === 'failed' || latency < 0) {
    return { cls: 'badge badge-danger', text: tr('СБОЙ', 'FAILED') };
  }
  if (norm === 'excellent') {
    return { cls: 'badge badge-on', text: tr('ОТЛИЧНО', 'EXCELLENT') };
  }
  if (norm === 'good') {
    return { cls: 'badge badge-proto', text: tr('ХОРОШО', 'GOOD') };
  }
  if (norm === 'fair') {
    return { cls: 'badge badge-warn', text: tr('СРЕДНЕ', 'FAIR') };
  }
  if (norm === 'slow') {
    return { cls: 'badge badge-warn', text: tr('МЕДЛЕННО', 'SLOW') };
  }
  return { cls: 'badge badge-off', text: norm.toUpperCase() };
}

function latencyColor(latency: number): string {
  if (latency >= 0 && latency < 50) return 'var(--ok)';
  if (latency >= 50 && latency < 120) return 'var(--warn)';
  return 'var(--danger)';
}

export function DnsBenchmarkModalContent({
  modalId,
  onApplied,
}: DnsBenchmarkModalOptions & { modalId: string }) {
  const [running, setRunning] = useState(false);
  const [applying, setApplying] = useState(false);
  const [progress, setProgress] = useState(0);
  const [currentServer, setCurrentServer] = useState('');
  const [finished, setFinished] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [results, setResults] = useState<DnsBenchmarkServerResult[]>([]);
  const [recommendation, setRecommendation] = useState<DnsBenchmarkRecommendation | null>(null);

  const pollTimerRef = useRef<number | null>(null);
  const isPollingRef = useRef(false);
  const isRunningRef = useRef(false);
  const mountedRef = useRef(true);

  const stopPolling = () => {
    if (pollTimerRef.current !== null) {
      window.clearInterval(pollTimerRef.current);
      pollTimerRef.current = null;
    }
  };

  const pollOnce = async (): Promise<{ running: boolean; finished: boolean; hasError: boolean }> => {
    if (!mountedRef.current || isPollingRef.current) {
      return { running: isRunningRef.current, finished: false, hasError: false };
    }
    isPollingRef.current = true;
    try {
      const data = asRecord(await endpoints.dns.benchmarkStatus());
      if (!mountedRef.current) {
        return { running: false, finished: false, hasError: false };
      }

      const stillRunning = asBool(data.running, false);
      isRunningRef.current = stillRunning;
      setRunning(stillRunning);
      setProgress(Math.max(0, Math.min(100, asNumber(data.progress, 0))));
      setCurrentServer(asString(data.current_server));

      const rawResults = asArray(data.results);
      if (rawResults.length > 0) {
        setResults(rawResults.map(normalizeServerRow));
      }
      const nextRec = normalizeRecommendation(data.recommendation);
      if (nextRec) {
        setRecommendation(nextRec);
      }

      const errText = asString(data.error);
      if (errText) {
        setError(errText);
      }

      let isDone = false;
      if (!stillRunning) {
        stopPolling();
        if (asBool(data.completed, false) || asNumber(data.finished_at, 0) > 0 || rawResults.length > 0) {
          isDone = true;
          if (!errText) setFinished(true);
        }
      }
      return { running: stillRunning, finished: isDone, hasError: Boolean(errText) };
    } catch {
      // Keep polling transient network hiccups until stopped or unmounted.
      return { running: isRunningRef.current, finished: false, hasError: true };
    } finally {
      isPollingRef.current = false;
    }
  };

  const startBenchmark = async () => {
    stopPolling();
    setRunning(true);
    isRunningRef.current = true;
    setFinished(false);
    setError(null);
    setProgress(0);
    setCurrentServer('');
    try {
      const res = asRecord(await endpoints.dns.benchmarkStart());
      if (!mountedRef.current) return;
      if (res.success === false || res.ok === false) {
        const msg = asString(res.error, tr('Ошибка', 'Error'));
        setError(msg);
        setRunning(false);
        isRunningRef.current = false;
        return;
      }
      pollTimerRef.current = window.setInterval(() => {
        void pollOnce();
      }, 1000);
      await pollOnce();
    } catch (err) {
      if (!mountedRef.current) return;
      setError(extractErrorMessage(err, tr('Ошибка', 'Error')));
      setRunning(false);
      isRunningRef.current = false;
    }
  };

  useEffect(() => {
    mountedRef.current = true;
    const hydrateStatus = async () => {
      const state = await pollOnce();
      if (!mountedRef.current) return;
      if (state.running) {
        if (pollTimerRef.current === null) {
          pollTimerRef.current = window.setInterval(() => {
            void pollOnce();
          }, 1000);
        }
      } else if (!state.finished && !state.hasError) {
        await startBenchmark();
      }
    };
    void hydrateStatus();
    return () => {
      mountedRef.current = false;
      stopPolling();
      if (isRunningRef.current) {
        void endpoints.dns.benchmarkStop().catch(() => undefined);
      }
    };
  }, []);

  const handleApply = async () => {
    if (!recommendation) return;
    setApplying(true);
    try {
      const res = asRecord(
        await endpoints.dns.benchmarkApply({
          dns_type: recommendation.dns_type,
          dns_server: recommendation.dns_server,
          bootstrap_dns_server: recommendation.bootstrap_dns_server,
          dns_fallback_server: recommendation.dns_fallback_server,
          recommendation: { ...recommendation },
        }),
      );
      if (res.success === false || res.ok === false) {
        throw new Error(asString(res.error, tr('Ошибка', 'Error')));
      }
      const appliedRec = normalizeRecommendation(res.recommendation) ?? recommendation;
      const refreshed = await appStore.refreshBootstrap();
      if (refreshed?.store) {
        draftStore.initBaseline(refreshed.store);
      }
      onApplied?.(appliedRec);
      showToast(
        tr(
          'Рекомендуемые настройки DNS успешно применены!',
          'Recommended DNS settings applied successfully!',
        ),
        'success',
      );
      closeModal(modalId);
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Ошибка', 'Error')),
        'error',
      );
    } finally {
      if (mountedRef.current) setApplying(false);
    }
  };

  const handleClose = () => {
    stopPolling();
    if (isRunningRef.current) {
      isRunningRef.current = false;
      void endpoints.dns.benchmarkStop().catch(() => undefined);
    }
    closeModal(modalId);
  };

  return (
    <div class="tachyon-dns-benchmark-modal ty-stack" style={{ gap: '12px' }}>
      <p class="ty-muted" style={{ fontSize: '12.5px', lineHeight: 1.5, margin: 0 }}>
        {tr(
          'Измеряет задержку и надёжность DNS (UDP 53 и DoH/DoT/DoQ) с роутера для выбора лучшего апстрима.',
          'Measures router latency and reliability of DNS servers (UDP 53 and DoH/DoT/DoQ) to pick the best upstream.',
        )}
      </p>

      <div
        style={{
          fontSize: '13px',
          fontWeight: 500,
          color: error ? 'var(--danger)' : finished ? 'var(--ok)' : 'var(--text2)',
          display: 'flex',
          alignItems: 'center',
          gap: '6px',
        }}
      >
        {running ? (
          <>
            <IconClock size={14} />
            <span>
              {tr('Проверка', 'Testing')} {currentServer || 'DNS'} ({progress}%)
            </span>
          </>
        ) : error ? (
          <>
            <IconClose size={14} />
            <span>{error}</span>
          </>
        ) : finished ? (
          <>
            <IconCheck size={14} />
            <span>{tr('Бенчмарк успешно завершён', 'Benchmark completed successfully')}</span>
          </>
        ) : (
          <>
            <IconZap size={14} />
            <span>{tr('Готов к тестированию DNS провайдеров', 'Ready to benchmark DNS providers')}</span>
          </>
        )}
      </div>

      {running && (
        <div class="ty-bench-progress" role="progressbar" aria-valuenow={progress} aria-valuemin={0} aria-valuemax={100}>
          <div class="ty-bench-progress__fill" style={{ width: `${progress}%` }} />
        </div>
      )}

      <div class="ty-bench-table-wrap">
        <table class="ty-table" style={{ margin: 0 }}>
          <thead>
            <tr>
              <th>{tr('Провайдер', 'Provider')}</th>
              <th>{tr('Протокол', 'Protocol')}</th>
              <th>{tr('Адрес', 'Address')}</th>
              <th style={{ textAlign: 'right' }}>{tr('Задержка', 'Latency')}</th>
              <th style={{ textAlign: 'center' }}>{tr('Потери', 'Loss')}</th>
              <th style={{ textAlign: 'center' }}>{tr('Оценка', 'Rating')}</th>
            </tr>
          </thead>
          <tbody>
            {results.length === 0 ? (
              <tr>
                <td colSpan={6} class="ty-muted" style={{ textAlign: 'center', padding: '20px' }}>
                  {running
                    ? tr('Выполняется опрос серверов...', 'Probing DNS servers...')
                    : tr(
                        'Данных бенчмарка пока нет. Нажмите «Начать тест».',
                        'No benchmark data yet. Click "Start Benchmark" to begin.',
                      )}
                </td>
              </tr>
            ) : (
              results.map((row, idx) => {
                const badge = ratingBadge(row.status, row.latency);
                const latText =
                  row.latency >= 0
                    ? `${row.latency} ${tr('мс', 'ms')}`
                    : tr('Таймаут', 'Timeout');
                return (
                  <tr key={`${row.id}-${row.address}-${idx}`}>
                    <td style={{ fontWeight: 600 }}>
                      <span>{row.provider || row.id || 'DNS'}</span>
                      {row.tag && (
                        <small style={{ color: 'var(--text3)', marginLeft: '6px', fontWeight: 400 }}>
                          ({row.tag})
                        </small>
                      )}
                    </td>
                    <td>
                      <span class="badge badge-proto">{row.type.toUpperCase()}</span>
                    </td>
                    <td
                      class="mono"
                      title={row.address}
                      style={{
                        fontSize: '12px',
                        color: 'var(--text2)',
                        maxWidth: '220px',
                        overflow: 'hidden',
                        textOverflow: 'ellipsis',
                        whiteSpace: 'nowrap',
                      }}
                    >
                      {row.address}
                    </td>
                    <td
                      class="ty-tabnum mono"
                      style={{
                        textAlign: 'right',
                        fontWeight: 600,
                        color: latencyColor(row.latency),
                      }}
                    >
                      {latText}
                    </td>
                    <td class="ty-tabnum" style={{ textAlign: 'center', color: 'var(--text2)' }}>
                      {row.lossPct}%
                    </td>
                    <td style={{ textAlign: 'center' }}>
                      <span class={badge.cls}>{badge.text}</span>
                    </td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>

      {recommendation && (
        <div class="ty-dns-rec-card">
          <div
            style={{
              fontSize: '13px',
              fontWeight: 600,
              color: 'var(--ok)',
              marginBottom: '10px',
              display: 'flex',
              alignItems: 'center',
              gap: '6px',
            }}
          >
            <IconZap size={14} />
            <span>{tr('Рекомендованная конфигурация DNS', 'Recommended DNS Configuration')}</span>
          </div>
          <div class="ty-dns-rec-grid">
            <div>
              <span style={{ color: 'var(--text3)', fontWeight: 500 }}>
                {tr('Протокол DNS', 'DNS Protocol')}:{' '}
              </span>
              <span class="badge badge-proto">{recommendation.dns_type.toUpperCase()}</span>
            </div>
            <div>
              <span style={{ color: 'var(--text3)', fontWeight: 500 }}>
                {tr('Режим апстрима', 'Upstream Mode')}:{' '}
              </span>
              <span class="mono">{recommendation.dns_upstream_mode}</span>
            </div>
            <div>
              <span style={{ color: 'var(--text3)', fontWeight: 500 }}>
                {tr('Основной DNS', 'Primary DNS')}:{' '}
              </span>
              <span class="mono">{recommendation.dns_server.join(', ') || '—'}</span>
            </div>
            <div>
              <span style={{ color: 'var(--text3)', fontWeight: 500 }}>
                {tr('Bootstrap DNS', 'Bootstrap DNS')}:{' '}
              </span>
              <span class="mono">{recommendation.bootstrap_dns_server.join(', ') || '—'}</span>
            </div>
            <div>
              <span style={{ color: 'var(--text3)', fontWeight: 500 }}>
                {tr('Резервный DNS', 'Fallback DNS')}:{' '}
              </span>
              <span class="mono">{recommendation.dns_fallback_server.join(', ') || '—'}</span>
            </div>
          </div>
          {recommendation.reason && (
            <div
              style={{
                fontSize: '12px',
                color: 'var(--text2)',
                marginTop: '8px',
                borderTop: '1px solid var(--border)',
                paddingTop: '6px',
                display: 'inline-flex',
                alignItems: 'center',
                gap: '6px',
              }}
            >
              <IconInfo size={13} />
              <span>{recommendation.reason}</span>
            </div>
          )}
        </div>
      )}

      <ModalActions>
        <button
          type="button"
          class="btn btn-primary"
          disabled={running || applying}
          onClick={() => void startBenchmark()}
        >
          {tr('Начать тест', 'Start Benchmark')}
        </button>
        <button
          type="button"
          class="btn"
          style={{
            borderColor: recommendation && !running ? 'var(--success-border)' : undefined,
            color: recommendation && !running ? 'var(--ok)' : undefined,
          }}
          disabled={!recommendation || running || applying}
          onClick={() => void handleApply()}
        >
          {applying
            ? tr('Применение...', 'Applying...')
            : tr('Применить рекомендованный DNS', 'Apply Recommended DNS')}
        </button>
        <button type="button" class="btn" onClick={handleClose}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openDnsBenchmarkModal(options?: DnsBenchmarkModalOptions): void {
  const modalId = 'diag-dns-benchmark';
  openModal({
    id: modalId,
    title: tr('Tachyon: Бенчмарк и автоподбор DNS', 'Tachyon: DNS Benchmark & Auto-Select'),
    size: 'md',
    content: <DnsBenchmarkModalContent modalId={modalId} onApplied={options?.onApplied} />,
  });
}
