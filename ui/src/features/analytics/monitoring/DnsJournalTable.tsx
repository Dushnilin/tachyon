import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { IconRefresh, IconTrash } from '../../../components/Icons';
import { tr } from '../../../i18n';
import { showToast } from '../../../store/toastStore';
import {
  extractErrorMessage,
  formatTimestamp,
  maskIp,
  parseDnsBlockStats,
  type DnsBlockPeriod,
  type ParsedDnsBlockStats,
} from '../helpers';

const PERIODS: DnsBlockPeriod[] = ['1h', '24h', '7d', 'all'];

export function DnsJournalTable({ searchQuery }: { searchQuery: string }) {
  const [period, setPeriod] = useState<DnsBlockPeriod>('24h');
  const [stats, setStats] = useState<ParsedDnsBlockStats | null>(null);
  const [loading, setLoading] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadStats = useCallback(async (targetPeriod: DnsBlockPeriod) => {
    setLoading(true);
    setError(null);
    try {
      const raw = await endpoints.dns.blockStats(targetPeriod);
      setStats(parseDnsBlockStats(raw, targetPeriod));
    } catch (err) {
      setError(
        extractErrorMessage(
          err,
          tr('Журнал DNS недоступен', 'DNS journal unavailable'),
        ),
      );
      setStats(null);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadStats(period);
  }, [period, loadStats]);

  const handleClear = async () => {
    setClearing(true);
    try {
      await endpoints.dns.clearBlockStats();
      showToast(tr('Журнал DNS очищен', 'DNS journal cleared'), 'success');
      await loadStats(period);
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось очистить журнал DNS', 'Failed to clear DNS journal')),
        'error',
      );
    } finally {
      setClearing(false);
    }
  };

  const q = searchQuery.trim().toLowerCase();
  const filteredDomains = (stats?.topDomains ?? []).filter(
    (d) =>
      !q ||
      d.domain.toLowerCase().includes(q) ||
      d.matchedRule.toLowerCase().includes(q) ||
      d.listSource.toLowerCase().includes(q),
  );
  const filteredEvents = (stats?.recentEvents ?? []).filter(
    (ev) =>
      !q ||
      ev.domain.toLowerCase().includes(q) ||
      ev.clientIp.toLowerCase().includes(q) ||
      ev.clientName.toLowerCase().includes(q),
  );

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          flexWrap: 'wrap',
          gap: '8px',
        }}
      >
        <div class="btn-group">
          {PERIODS.map((p) => (
            <button
              key={p}
              type="button"
              class={`btn btn-sm${period === p ? ' btn-primary' : ''}`}
              onClick={() => setPeriod(p)}
            >
              {p === 'all' ? tr('Всё время', 'All') : p}
            </button>
          ))}
        </div>
        <div class="btn-group">
          <button
            type="button"
            class="btn btn-sm"
            disabled={loading}
            onClick={() => void loadStats(period)}
          >
            <IconRefresh size={12} />
            {tr('Обновить', 'Refresh')}
          </button>
          <button
            type="button"
            class="btn btn-danger btn-sm"
            disabled={clearing}
            onClick={() => void handleClear()}
          >
            <IconTrash size={12} />
            {clearing ? tr('Очистка...', 'Clearing...') : tr('Очистить журнал', 'Clear journal')}
          </button>
        </div>
      </div>

      {error && (
        <div class="badge badge-warn" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {stats && (
        <div
          style={{
            display: 'grid',
            gridTemplateColumns: 'repeat(auto-fit, minmax(140px, 1fr))',
            gap: '8px',
            fontVariantNumeric: 'tabular-nums',
          }}
        >
          <div class="tachyon-health-card">
            <div>
              <div class="ty-muted" style={{ fontSize: '11.5px' }}>
                {tr('Заблокировано', 'Blocked')}
              </div>
              <strong style={{ fontSize: '18px' }}>{stats.totalBlocked}</strong>
            </div>
          </div>
          <div class="tachyon-health-card">
            <div>
              <div class="ty-muted" style={{ fontSize: '11.5px' }}>
                {tr('Клиентов', 'Clients')}
              </div>
              <strong style={{ fontSize: '18px' }}>{stats.uniqueClients}</strong>
            </div>
          </div>
          <div class="tachyon-health-card">
            <div>
              <div class="ty-muted" style={{ fontSize: '11.5px' }}>
                {tr('Уникальных доменов', 'Unique domains')}
              </div>
              <strong style={{ fontSize: '18px' }}>{stats.uniqueDomains}</strong>
            </div>
          </div>
        </div>
      )}

      <div class="tbl-wrap">
        <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
          <thead>
            <tr>
              <th>{tr('Домен', 'Domain')}</th>
              <th style={{ textAlign: 'right' }}>{tr('Срабатываний', 'Count')}</th>
              <th>{tr('Правило', 'Rule')}</th>
              <th>{tr('Список', 'List')}</th>
              <th style={{ textAlign: 'right' }}>{tr('Последнее', 'Last seen')}</th>
            </tr>
          </thead>
          <tbody>
            {filteredDomains.length === 0 ? (
              <tr>
                <td colSpan={5} style={{ textAlign: 'center', padding: '18px' }} class="ty-muted">
                  {loading
                    ? tr('Загрузка журнала DNS...', 'Loading DNS journal...')
                    : tr('Записей нет', 'No entries')}
                </td>
              </tr>
            ) : (
              filteredDomains.map((item) => (
                <tr key={item.domain}>
                  <td style={{ fontWeight: 500 }}>{item.domain}</td>
                  <td style={{ textAlign: 'right' }}>{item.count}</td>
                  <td style={{ fontFamily: 'var(--mono)', fontSize: '12px' }}>
                    {item.matchedRule || '—'}
                  </td>
                  <td class="ty-muted" style={{ fontSize: '12px' }}>
                    {item.listSource || '—'}
                  </td>
                  <td style={{ textAlign: 'right', fontSize: '12px' }} class="ty-muted">
                    {formatTimestamp(item.lastSeen)}
                  </td>
                </tr>
              ))
            )}
          </tbody>
        </table>
      </div>

      {filteredEvents.length > 0 && (
        <div class="ty-stack" style={{ gap: '6px' }}>
          <b style={{ fontSize: '12.5px' }}>{tr('Последние события', 'Recent events')}</b>
          <div class="tbl-wrap">
            <table class="ty-table" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
              <thead>
                <tr>
                  <th>{tr('Время', 'Time')}</th>
                  <th>{tr('Клиент', 'Client')}</th>
                  <th>{tr('Домен', 'Domain')}</th>
                  <th>{tr('Правило', 'Rule')}</th>
                </tr>
              </thead>
              <tbody>
                {filteredEvents.slice(0, 30).map((ev, idx) => (
                  <tr key={`${ev.timestampUnix}-${ev.domain}-${idx}`}>
                    <td class="ty-muted">{formatTimestamp(ev.timestampUnix)}</td>
                    <td style={{ fontFamily: 'var(--mono)' }}>
                      {ev.clientName || maskIp(ev.clientIp) || '—'}
                    </td>
                    <td>{ev.domain}</td>
                    <td class="ty-muted">{ev.matchedRule || ev.listSource || '—'}</td>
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
