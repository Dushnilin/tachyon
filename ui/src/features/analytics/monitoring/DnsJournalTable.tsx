/* @tachyon-full-only:start */
import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { IconRefresh, IconTrash } from '../../../components/Icons';
import { tr } from '../../../i18n';
import { showToast } from '../../../store/toastStore';
import {
  extractErrorMessage,
  formatListSourceLabel,
  formatTimestamp,
  maskIp,
  parseDnsBlockStats,
  type DnsBlockDomainStat,
  type DnsBlockPeriod,
  type ParsedDnsBlockStats,
} from '../helpers';

const PERIODS: DnsBlockPeriod[] = ['1h', '24h', '7d', 'all'];

function getPeriodLabel(period: DnsBlockPeriod): string {
  switch (period) {
    case '1h':
      return tr('1 час', '1 hour');
    case '24h':
      return tr('24 часа', '24 hours');
    case '7d':
      return tr('7 дней', '7 days');
    case 'all':
      return tr('Всё время', 'All');
  }
}

function hasActiveSelection(el: HTMLElement | null): boolean {
  if (!el || typeof window === 'undefined' || typeof window.getSelection !== 'function') return false;
  const sel = window.getSelection();
  if (!sel || sel.isCollapsed) return false;
  return (sel.anchorNode != null && el.contains(sel.anchorNode)) || (sel.focusNode != null && el.contains(sel.focusNode));
}

export function DnsJournalTable({
  searchQuery,
  onCountChange,
}: {
  searchQuery: string;
  onCountChange?: (totalBlocked: number) => void;
}) {
  const [period, setPeriod] = useState<DnsBlockPeriod>('24h');
  const [stats, setStats] = useState<ParsedDnsBlockStats | null>(null);
  const [loading, setLoading] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selectedClientIp, setSelectedClientIp] = useState('');
  const [debouncedQuery, setDebouncedQuery] = useState(searchQuery);
  const panelRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const t = setTimeout(() => setDebouncedQuery(searchQuery), 150);
    return () => clearTimeout(t);
  }, [searchQuery]);

  const loadStats = useCallback(async (targetPeriod: DnsBlockPeriod) => {
    if (hasActiveSelection(panelRef.current)) return;
    setLoading(true);
    setError(null);
    try {
      const raw = await endpoints.dns.blockStats(targetPeriod);
      const parsed = parseDnsBlockStats(raw, targetPeriod);
      setStats(parsed);
      if (targetPeriod === '24h') onCountChange?.(parsed.totalBlocked);
    } catch (err) {
      setError(extractErrorMessage(err, tr('Журнал DNS недоступен', 'DNS journal unavailable')));
      setStats(null);
      if (targetPeriod === '24h') onCountChange?.(0);
    } finally {
      setLoading(false);
    }
  }, [onCountChange]);

  useEffect(() => {
    void loadStats(period);
  }, [period, loadStats]);

  useEffect(() => {
    const timer = setInterval(() => {
      if (typeof document !== 'undefined' && document.hidden) return;
      void loadStats(period);
    }, 10_000);
    return () => clearInterval(timer);
  }, [period, loadStats]);

  const handleClear = async () => {
    setClearing(true);
    try {
      await endpoints.dns.clearBlockStats();
      setSelectedClientIp('');
      showToast(tr('Журнал DNS очищен', 'DNS journal cleared'), 'success');
      await loadStats(period);
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось очистить журнал DNS', 'Failed to clear DNS journal')), 'error');
    } finally {
      setClearing(false);
    }
  };

  const q = debouncedQuery.trim().toLowerCase();
  const matches = (...parts: string[]) => !q || parts.some((p) => p.toLowerCase().includes(q));

  const matchingClients = (stats?.clients ?? []).filter((c) => {
    if (selectedClientIp && c.clientIp !== selectedClientIp) return false;
    return matches(c.clientIp, c.clientName, c.topDomains[0]?.domain ?? '', c.topDomains[0]?.matchedRule ?? '');
  });

  const matchingEvents = (stats?.recentEvents ?? []).filter((ev) => {
    if (selectedClientIp && ev.clientIp !== selectedClientIp) return false;
    return matches(ev.domain, ev.clientIp, ev.clientName, ev.matchedRule, ev.listSource);
  });

  let domainSource: DnsBlockDomainStat[] = stats?.topDomains ?? [];
  let shareTotal = stats?.totalBlocked ?? 0;
  if (selectedClientIp) {
    const clientObj = stats?.clients.find((c) => c.clientIp === selectedClientIp);
    if (clientObj && clientObj.topDomains.length > 0) {
      domainSource = clientObj.topDomains;
      shareTotal = Math.max(1, clientObj.blockedCount);
    } else {
      const byDom = new Map<string, DnsBlockDomainStat>();
      for (const ev of matchingEvents) {
        const cur = byDom.get(ev.domain);
        if (cur) cur.count += 1;
        else byDom.set(ev.domain, { domain: ev.domain, count: 1, matchedRule: ev.matchedRule, listSource: ev.listSource, lastSeen: ev.timestampUnix });
      }
      domainSource = Array.from(byDom.values()).sort((a, b) => b.count - a.count);
      shareTotal = Math.max(1, matchingEvents.length);
    }
  }
  const filteredDomains = domainSource.filter((d) => matches(d.domain, d.matchedRule, d.listSource)).slice(0, 50);
  const maxDomCount = Math.max(1, ...filteredDomains.map((d) => d.count));

  return (
    <div ref={panelRef} class="ty-stack" style={{ gap: '12px' }}>
      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
        <div class="btn-group">
          {PERIODS.map((p) => (
            <button key={p} type="button" class={`btn btn-sm${period === p ? ' btn-primary' : ''}`} onClick={() => setPeriod(p)}>
              {getPeriodLabel(p)}
            </button>
          ))}
        </div>
        <div style={{ display: 'flex', alignItems: 'center', gap: '6px', flexWrap: 'wrap' }}>
          {selectedClientIp && (
            <button type="button" class="btn btn-sm btn-primary" onClick={() => setSelectedClientIp('')}>
              {tr('Клиент:', 'Client:')} {selectedClientIp} ×
            </button>
          )}
          <button type="button" class="btn btn-sm" disabled={loading} onClick={() => void loadStats(period)}>
            <IconRefresh size={12} />
            {tr('Обновить', 'Refresh')}
          </button>
          <button type="button" class="btn btn-danger btn-sm" disabled={clearing} onClick={() => void handleClear()}>
            <IconTrash size={12} />
            {clearing ? tr('Очистка...', 'Clearing...') : tr('Очистить журнал', 'Clear journal')}
          </button>
        </div>
      </div>

      {error && <div class="badge badge-warn" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}

      {stats && (
        <div class="ty-kpi-strip">
          <div class="ty-kpi-tile"><small>{tr('Заблокировано', 'Blocked')}</small><strong>{stats.totalBlocked}</strong></div>
          <div class="ty-kpi-tile"><small>{tr('Клиентов', 'Clients')}</small><strong>{stats.uniqueClients}</strong></div>
          <div class="ty-kpi-tile"><small>{tr('Уникальных доменов', 'Unique domains')}</small><strong>{stats.uniqueDomains}</strong></div>
        </div>
      )}

      <div class="ty-stack" style={{ gap: '6px' }}>
        <b style={{ fontSize: '12.5px' }}>{tr('Топ заблокированных доменов', 'Top blocked domains')}</b>
        <div class="tbl-wrap">
          <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
            <thead>
              <tr>
                <th>{tr('Домен', 'Domain')}</th>
                <th style={{ textAlign: 'right' }}>{tr('Срабатываний', 'Hits')}</th>
                <th>{tr('Правило', 'Rule')}</th>
                <th>{tr('Список', 'Source')}</th>
                <th style={{ textAlign: 'right' }}>{tr('Последнее', 'Last seen')}</th>
              </tr>
            </thead>
            <tbody>
              {filteredDomains.length === 0 ? (
                <tr>
                  <td colSpan={5} style={{ textAlign: 'center', padding: '18px' }} class="ty-muted">
                    {loading ? tr('Загрузка журнала DNS...', 'Loading DNS journal...') : tr('Записей нет', 'No entries')}
                  </td>
                </tr>
              ) : (
                filteredDomains.map((item) => {
                  const denom = Math.max(1, shareTotal);
                  const sharePct = Math.min(100, Math.round((item.count * 1000) / denom) / 10);
                  const barPct = Math.max(4, Math.min(100, Math.round((item.count * 100) / maxDomCount)));
                  return (
                    <tr key={item.domain}>
                      <td style={{ fontWeight: 500, fontFamily: 'var(--mono)', fontSize: '12px' }}>{item.domain}</td>
                      <td style={{ textAlign: 'right' }}>
                        <span class="ty-dns-bar-cell">
                          <span>{item.count}</span>
                          <span class="ty-muted" style={{ fontSize: '11px' }}>{sharePct % 1 === 0 ? sharePct.toFixed(0) : sharePct.toFixed(1)}%</span>
                          <span class="ty-dns-bar-track"><span class="ty-dns-bar-fill" style={{ width: `${barPct}%` }} /></span>
                        </span>
                      </td>
                      <td style={{ fontFamily: 'var(--mono)', fontSize: '12px' }}>{item.matchedRule || '—'}</td>
                      <td class="ty-muted" style={{ fontSize: '12px' }} title={item.listSource}>{formatListSourceLabel(item.listSource)}</td>
                      <td style={{ textAlign: 'right', fontSize: '12px' }} class="ty-muted">{formatTimestamp(item.lastSeen)}</td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
        </div>
      </div>

      {matchingClients.length > 0 && (
        <div class="ty-stack" style={{ gap: '6px' }}>
          <b style={{ fontSize: '12.5px' }}>{tr('Клиенты (кликните для фильтрации)', 'Clients (click row to filter)')}</b>
          <div class="tbl-wrap">
            <table class="ty-table" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
              <thead>
                <tr>
                  <th>{tr('Клиент', 'Client')}</th>
                  <th style={{ textAlign: 'right' }}>{tr('Блокировок', 'Blocked')}</th>
                  <th style={{ textAlign: 'right' }}>{tr('Целей', 'Targets')}</th>
                  <th>{tr('Частый домен / IP', 'Top domain / IP')}</th>
                  <th>{tr('Правило', 'Matched rule')}</th>
                </tr>
              </thead>
              <tbody>
                {matchingClients.map((c) => {
                  const selected = selectedClientIp === c.clientIp;
                  const topItem = c.topDomains[0];
                  return (
                    <tr
                      key={c.clientIp}
                      class={`ty-dns-client-row${selected ? ' is-selected' : ''}`}
                      onClick={() => setSelectedClientIp(selected ? '' : c.clientIp)}
                    >
                      <td style={{ fontFamily: 'var(--mono)' }}>{c.clientName ? `${c.clientName} (${maskIp(c.clientIp)})` : maskIp(c.clientIp)}</td>
                      <td style={{ textAlign: 'right', fontWeight: 600 }}>{c.blockedCount}</td>
                      <td style={{ textAlign: 'right' }}>{c.uniqueDomains}</td>
                      <td>{topItem?.domain ?? '—'}</td>
                      <td><code>{topItem?.matchedRule || '—'}</code></td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {matchingEvents.length > 0 && (
        <div class="ty-stack" style={{ gap: '6px' }}>
          <b style={{ fontSize: '12.5px' }}>{tr('Журнал последних блокировок', 'Recent Blocked Log')}</b>
          <div class="tbl-wrap">
            <table class="ty-table" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
              <thead>
                <tr>
                  <th>{tr('Время', 'Time')}</th>
                  <th>{tr('Клиент', 'Client')}</th>
                  <th>{tr('Домен / IP', 'Domain / IP')}</th>
                  <th>{tr('Правило', 'Rule')}</th>
                  <th>{tr('Источник', 'Source')}</th>
                </tr>
              </thead>
              <tbody>
                {matchingEvents.slice(0, 50).map((ev, idx) => (
                  <tr key={`${ev.timestampUnix}-${ev.domain}-${idx}`}>
                    <td class="ty-muted" style={{ whiteSpace: 'nowrap' }}>{formatTimestamp(ev.timestampUnix)}</td>
                    <td style={{ fontFamily: 'var(--mono)' }}>{ev.clientName || maskIp(ev.clientIp) || '—'}</td>
                    <td style={{ fontFamily: 'var(--mono)' }}>{ev.domain}</td>
                    <td><code>{ev.matchedRule || '—'}</code></td>
                    <td class="ty-muted" title={ev.listSource}>{formatListSourceLabel(ev.listSource)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}
    </div>
  );
}
/* @tachyon-full-only:end */
