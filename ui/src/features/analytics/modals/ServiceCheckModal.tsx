import { useCallback, useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { closeModal, openModal } from '../../../store/modalStore';
import { asArray, asBool, asNumber, asRecord, asString, extractErrorMessage } from '../helpers';

interface ServiceTarget {
  id: string;
  section: string;
  route_type: string;
  domain: string;
  custom?: boolean;
}

interface ServiceResult {
  section: string;
  route_type: string;
  domain: string;
  ip: string;
  dns_ms: number;
  tcp_ms: number;
  tls_ms: number;
  http_ms: number;
  status_class: string;
  success: boolean;
  warning?: boolean;
  route_mismatch?: boolean;
}

type RowState = 'pending' | 'testing' | 'done' | 'missing';

function formatSectionName(name: string): string {
  if (!name) return '';
  const clean = name.trim();
  const sectionMap: Record<string, string> = {
    'Базовая связность': tr('Базовая связность', 'Basic connectivity'),
    'Свои домены': tr('Свои домены', 'Custom domains'),
    Custom: tr('Свои', 'Custom'),
    'UDP / QUIC': tr('UDP / QUIC протоколы', 'UDP / QUIC protocols'),
    'X (Twitter)': 'X / Twitter',
  };
  return sectionMap[clean] ?? clean;
}

function formatRouteType(routeType: string): string {
  const clean = (routeType || '').trim();
  if (!clean || clean === 'direct') return tr('Прямой', 'Direct');
  if (clean === 'connection' || clean === 'proxy' || clean === 'outbound') return tr('Прокси', 'Proxy');
  if (clean === 'auto') return tr('Авто', 'Auto');
  if (clean === 'hosts' || clean === 'dns') return 'Hosts / DNS';
  if (clean.startsWith('desync')) return clean.replace(/^desync/, 'Desync');
  return clean;
}

function StatusBadge({ state, result }: { state: RowState; result?: ServiceResult | null }) {
  if (state === 'pending') return <span class="badge badge-off">{tr('Ожидание...', 'Pending...')}</span>;
  if (state === 'testing') return <span class="badge badge-proto">{tr('Проверка...', 'Testing...')}</span>;
  if (state === 'missing' || !result) return <span class="badge badge-warn">{tr('Нет результата', 'No result')}</span>;
  const clean = result.status_class || '';
  const reachMatch = clean.match(/^Reachable\s*\((HTTP\s+\d+)\)$/i);
  if (result.warning || reachMatch) {
    return (
      <span class="badge badge-warn">
        {reachMatch ? `${tr('Доступен', 'Available')} (${reachMatch[1]})` : clean || tr('Доступен', 'Available')}
      </span>
    );
  }
  if (result.success || clean.toUpperCase().includes('OK') || clean === '200') {
    return <span class="badge badge-ok">{tr('Доступен', 'Available')}</span>;
  }
  return <span class="badge badge-danger">{clean || tr('Недоступен', 'Unavailable')}</span>;
}

function ServiceCheckModalContent({ modalId }: { modalId: string }) {
  const [mode, setMode] = useState<'active' | 'all'>('active');
  const [targets, setTargets] = useState<ServiceTarget[]>([]);
  const [results, setResults] = useState<Record<string, { state: RowState; data?: ServiceResult | null }>>({});
  const [loadingTargets, setLoadingTargets] = useState(true);
  const [running, setRunning] = useState(false);
  const [hasCompleted, setHasCompleted] = useState(false);
  const [progress, setProgress] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [sectionFilter, setSectionFilter] = useState('ALL');
  const [search, setSearch] = useState('');
  const [customDomain, setCustomDomain] = useState('');
  const [checkingCustom, setCheckingCustom] = useState(false);

  const cancelledRef = useRef(false);
  const runSeqRef = useRef(0);

  const parseResultItem = useCallback((raw: unknown, fallback: ServiceTarget): ServiceResult | null => {
    const arr = asArray(raw);
    const rec = asRecord(arr[0] ?? raw);
    if (typeof rec.success !== 'boolean' && !rec.status_class && !rec.ip) return null;
    return {
      section: asString(rec.section, fallback.section),
      route_type: asString(rec.route_type, fallback.route_type),
      domain: asString(rec.domain, fallback.domain),
      ip: asString(rec.ip),
      dns_ms: asNumber(rec.dns_ms, 0),
      tcp_ms: asNumber(rec.tcp_ms, 0),
      tls_ms: asNumber(rec.tls_ms, 0),
      http_ms: asNumber(rec.http_ms, 0),
      status_class: asString(rec.status_class),
      success: asBool(rec.success, false),
      warning: asBool(rec.warning, false),
      route_mismatch: asBool(rec.route_mismatch, false),
    };
  }, []);

  const runQueue = useCallback(async (queue: ServiceTarget[], expectedRunSeq?: number) => {
    if (queue.length === 0) return;
    const myRun = expectedRunSeq ?? ++runSeqRef.current;
    setRunning(true);
    setProgress(0);
    let completed = 0;
    let cursor = 0;
    const concurrency = Math.min(4, queue.length);

    const worker = async () => {
      while (cursor < queue.length) {
        if (cancelledRef.current || myRun !== runSeqRef.current) return;
        const item = queue[cursor++];
        setResults((prev) => ({ ...prev, [item.id]: { state: 'testing' } }));
        try {
          const raw = await endpoints.diagnostics.serviceCheckDomain({
            domain: item.domain,
            section: item.section,
            route_type: item.route_type,
          });
          if (cancelledRef.current || myRun !== runSeqRef.current) return;
          const parsed = parseResultItem(raw, item);
          setResults((prev) => ({
            ...prev,
            [item.id]: parsed ? { state: 'done', data: parsed } : { state: 'missing', data: null },
          }));
        } catch {
          if (cancelledRef.current || myRun !== runSeqRef.current) return;
          setResults((prev) => ({ ...prev, [item.id]: { state: 'missing', data: null } }));
        }
        completed += 1;
        setProgress(Math.round((completed / queue.length) * 100));
      }
    };

    await Promise.all(Array.from({ length: concurrency }, () => worker()));
    if (!cancelledRef.current && myRun === runSeqRef.current) {
      setRunning(false);
      setHasCompleted(true);
    }
  }, [parseResultItem]);

  const loadTargets = useCallback(async (nextMode: 'active' | 'all') => {
    const myRun = ++runSeqRef.current;
    setRunning(false);
    setHasCompleted(false);
    setLoadingTargets(true);
    setError(null);
    setProgress(0);
    setSectionFilter('ALL');
    try {
      const raw = await endpoints.diagnostics.serviceCheckTargets(nextMode === 'all');
      if (cancelledRef.current || myRun !== runSeqRef.current) return;
      const list = asArray(raw).map((entry, idx) => {
        const rec = asRecord(entry);
        const domain = asString(rec.domain);
        const section = asString(rec.section, 'Custom');
        return {
          id: `${section}|${domain}|${idx}`,
          section,
          route_type: asString(rec.route_type, 'auto'),
          domain,
        };
      });
      setTargets(list);
      const initMap: Record<string, { state: RowState; data?: ServiceResult | null }> = {};
      for (const t of list) initMap[t.id] = { state: 'pending' };
      setResults(initMap);
      setLoadingTargets(false);
      if (list.length > 0) {
        void runQueue(list, myRun);
      }
    } catch (err) {
      if (cancelledRef.current || myRun !== runSeqRef.current) return;
      setError(extractErrorMessage(err, tr('Ошибка', 'Error')));
      setTargets([]);
      setLoadingTargets(false);
    }
  }, [runQueue]);

  useEffect(() => {
    cancelledRef.current = false;
    void loadTargets(mode);
    return () => {
      cancelledRef.current = true;
      runSeqRef.current += 1;
    };
  }, [mode, loadTargets]);

  const sections = useMemo(() => {
    const counts = new Map<string, number>();
    for (const t of targets) {
      counts.set(t.section, (counts.get(t.section) ?? 0) + 1);
    }
    return Array.from(counts.entries());
  }, [targets]);

  const filteredTargets = useMemo(() => {
    const q = search.trim().toLowerCase();
    return targets.filter((t) => {
      if (sectionFilter !== 'ALL' && t.section !== sectionFilter) return false;
      if (!q) return true;
      return (
        t.domain.toLowerCase().includes(q) ||
        t.section.toLowerCase().includes(q) ||
        formatSectionName(t.section).toLowerCase().includes(q)
      );
    });
  }, [targets, sectionFilter, search]);

  const kpis = useMemo(() => {
    let passed = 0;
    let failed = 0;
    let missing = 0;
    let latSum = 0;
    let latCnt = 0;
    for (const t of targets) {
      const entry = results[t.id];
      if (!entry) continue;
      if (entry.state === 'missing') missing += 1;
      if (entry.state === 'done' && entry.data) {
        if (entry.data.success) passed += 1;
        else failed += 1;
        const lat = entry.data.http_ms || entry.data.tls_ms || entry.data.tcp_ms || 0;
        if (lat > 0) {
          latSum += lat;
          latCnt += 1;
        }
      }
    }
    return {
      total: targets.length,
      passed,
      failed,
      missing,
      avgLat: latCnt > 0 ? Math.round(latSum / latCnt) : 0,
    };
  }, [targets, results]);

  const runCheckAll = async () => {
    const queue = filteredTargets.length > 0 ? filteredTargets : targets;
    await runQueue(queue);
  };

  const handleCheckCustom = async () => {
    const dom = customDomain.trim();
    if (!dom) return;
    setCheckingCustom(true);
    try {
      const id = `custom|${dom}|${Date.now()}`;
      const newTarget: ServiceTarget = { id, section: 'Custom', route_type: 'auto', domain: dom, custom: true };
      const raw = await endpoints.diagnostics.serviceCheckDomain({ domain: dom, section: 'Custom', route_type: 'auto' });
      const parsed = parseResultItem(raw, newTarget);
      setTargets((prev) => [newTarget, ...prev]);
      setResults((prev) => ({
        ...prev,
        [id]: parsed ? { state: 'done', data: parsed } : { state: 'missing', data: null },
      }));
      setCustomDomain('');
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка', 'Error')));
    } finally {
      setCheckingCustom(false);
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '10px' }}>
      <div style={{ display: 'flex', gap: '8px', alignItems: 'center', flexWrap: 'wrap', borderBottom: '1px solid var(--border)', paddingBottom: '8px' }}>
        <span style={{ fontSize: '12px', fontWeight: 600 }}>{tr('Режим:', 'Check mode:')}</span>
        <button type="button" class={`btn btn-sm${mode === 'active' ? ' btn-primary' : ''}`} onClick={() => setMode('active')}>
          {tr('Активные секции', 'Active Sections')}
        </button>
        <button type="button" class={`btn btn-sm${mode === 'all' ? ' btn-primary' : ''}`} onClick={() => setMode('all')}>
          {tr('Все сервисы', 'All Services')}
        </button>
      </div>

      {error && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}

      <div class="ty-kpi-strip">
        <div class="ty-kpi-tile"><small>{tr('Всего целей', 'Total')}</small><strong>{kpis.total}</strong></div>
        <div class="ty-kpi-tile"><small>{tr('Доступно', 'Available')}</small><strong style={{ color: 'var(--success)' }}>{kpis.passed}</strong></div>
        <div class="ty-kpi-tile"><small>{tr('Недоступно', 'Unavailable')}</small><strong style={{ color: 'var(--danger)' }}>{kpis.failed}</strong></div>
        <div class="ty-kpi-tile"><small>{tr('Нет результата', 'No result')}</small><strong style={{ color: 'var(--warn)' }}>{kpis.missing}</strong></div>
        <div class="ty-kpi-tile"><small>{tr('Сред. задержка', 'Avg latency')}</small><strong style={{ color: 'var(--accent-text)' }}>{kpis.avgLat > 0 ? `${kpis.avgLat} ms` : '—'}</strong></div>
      </div>

      {running && (
        <div class="ty-bench-progress">
          <div class="ty-bench-progress__fill" style={{ width: `${Math.max(3, progress)}%` }} />
        </div>
      )}

      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '8px' }}>
        <label style={{ display: 'inline-flex', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
          <span style={{ fontSize: '12px', color: 'var(--text2)' }}>{tr('Фильтр по секции:', 'Filter by section:')}</span>
          <select class="ty-select" style={{ width: 'auto', minWidth: '180px' }} value={sectionFilter} onChange={(e) => setSectionFilter((e.currentTarget as HTMLSelectElement).value)}>
            <option value="ALL">{tr('Все сервисы', 'All services')} ({targets.length})</option>
            {sections.map(([sec, count]) => (
              <option key={sec} value={sec}>{formatSectionName(sec)} ({count})</option>
            ))}
          </select>
        </label>
        <input
          type="search"
          class="ty-input"
          style={{ width: '220px' }}
          value={search}
          placeholder={tr('Поиск домена или сервиса...', 'Search domain or service...')}
          onInput={(e) => setSearch((e.currentTarget as HTMLInputElement).value)}
        />
      </div>

      <div class="ty-table-scroll">
        <table class="ty-table" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
          <thead>
            <tr>
              <th>{tr('Сервис / Цель', 'Service / Target')}</th>
              <th>{tr('Маршрут', 'Route')}</th>
              <th>IP / DNS</th>
              <th style={{ textAlign: 'right' }}>TCP</th>
              <th style={{ textAlign: 'right' }}>TLS</th>
              <th style={{ textAlign: 'right' }}>HTTP</th>
              <th style={{ textAlign: 'center' }}>{tr('Статус', 'Status')}</th>
            </tr>
          </thead>
          <tbody>
            {loadingTargets ? (
              <tr>
                <td colSpan={7} style={{ textAlign: 'center', padding: '18px' }} class="ty-muted">
                  {tr('Загрузка списка сервисов...', 'Loading service list...')}
                </td>
              </tr>
            ) : filteredTargets.length === 0 ? (
              <tr>
                <td colSpan={7} style={{ textAlign: 'center', padding: '18px' }} class="ty-muted">
                  {tr('Целей не найдено', 'No targets found')}
                </td>
              </tr>
            ) : (
              filteredTargets.map((item) => {
                const entry = results[item.id] ?? { state: 'pending' as RowState };
                const d = entry.data;
                return (
                  <tr key={item.id}>
                    <td>
                      <div style={{ fontWeight: 600 }}>{formatSectionName(item.section)}</div>
                      <div class="ty-muted" style={{ fontSize: '11px', fontFamily: 'var(--mono)' }}>{item.domain}</div>
                    </td>
                    <td>
                      <span class="badge badge-proto">{formatRouteType(d?.route_type || item.route_type)}</span>
                      {d?.route_mismatch && (
                        <div
                          title={tr(
                            'Настроен прокси, но проверка прошла напрямую.',
                            'Configured for proxy, but probe bypassed it.',
                          )}
                          style={{ marginTop: '3px', fontSize: '10.5px', fontWeight: 600, color: 'var(--warn)', cursor: 'help' }}
                        >
                          {tr('мимо прокси', 'bypassed proxy')}
                        </div>
                      )}
                    </td>
                    <td style={{ fontFamily: 'var(--mono)', fontSize: '11.5px' }}>
                      <div>{d?.ip || '?'}</div>
                      <div class="ty-muted">{d ? `${d.dns_ms} ms` : '—'}</div>
                    </td>
                    <td style={{ textAlign: 'right' }}>{d && d.tcp_ms > 0 ? d.tcp_ms : '—'}</td>
                    <td style={{ textAlign: 'right' }}>{d && d.tls_ms > 0 ? d.tls_ms : '—'}</td>
                    <td style={{ textAlign: 'right' }}>{d && d.http_ms > 0 ? d.http_ms : '—'}</td>
                    <td style={{ textAlign: 'center' }}><StatusBadge state={entry.state} result={d} /></td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>

      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '8px', borderTop: '1px solid var(--border)', paddingTop: '10px' }}>
        <div style={{ display: 'flex', gap: '6px', flex: '1 1 260px' }}>
          <input
            type="text"
            class="ty-input"
            value={customDomain}
            placeholder={tr('Свой домен или IP...', 'Custom domain or IP...')}
            onInput={(e) => setCustomDomain((e.currentTarget as HTMLInputElement).value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') void handleCheckCustom();
            }}
          />
          <button type="button" class="btn btn-sm" disabled={checkingCustom} onClick={() => void handleCheckCustom()}>
            {checkingCustom ? '...' : tr('Проверить домен', 'Check domain')}
          </button>
        </div>
        <ModalActions>
          <button type="button" class="btn btn-primary btn-sm" disabled={running || targets.length === 0} onClick={() => void runCheckAll()}>
            {running ? `${tr('Проверка...', 'Testing...')} ${progress}%` : hasCompleted ? tr('Проверить снова', 'Check again') : tr('Проверить все', 'Check all')}
          </button>
          <button type="button" class="btn btn-sm" onClick={() => closeModal(modalId)}>
            {tr('Закрыть', 'Close')}
          </button>
        </ModalActions>
      </div>
    </div>
  );
}

export function openServiceCheckModal(): void {
  const modalId = 'diag-service-check';
  openModal({
    id: modalId,
    title: tr('Проверка доступности сервисов', 'Service availability check'),
    size: 'xl',
    content: <ServiceCheckModalContent modalId={modalId} />,
  });
}
