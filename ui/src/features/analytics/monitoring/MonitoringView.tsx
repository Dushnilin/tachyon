import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { createWsStream, type WsStreamState } from '../../../api/ws';
import { IconCopy, IconPlay, IconSearch, IconTrash } from '../../../components/Icons';
import { tr } from '../../../i18n';
import type { ScreenProps } from '../../../shell/screenRegistry';
import { showToast } from '../../../store/toastStore';
import '../../../styles/analytics.css';
import {
  asArray,
  asRecord,
  asString,
  copyText,
  extractErrorMessage,
  formatTimestamp,
  parseConnectionsPayload,
  prettyBytes,
  routeToneClass,
  type NormalizedConnection,
} from '../helpers';
import { ConnectionsTable } from './ConnectionsTable';
import { DnsJournalTable } from './DnsJournalTable';
import { DomainsTable } from './DomainsTable';

type MonitoringTab = 'connections' | 'closed' | 'domains' | 'dns' | 'logs';

interface ClosedConnection extends NormalizedConnection {
  closedAt: number;
}

function isIpv4OrIpv6(val: string): boolean {
  return (
    /^(?:\d{1,3}\.){3}\d{1,3}$/.test(val) ||
    /^[0-9a-fA-F:]+$/.test(val) && val.includes(':')
  );
}

function isCidr(val: string): boolean {
  return val.includes('/') && /^[\da-fA-F:.]+\/\d{1,3}$/.test(val);
}

function streamStateLabel(state: WsStreamState, paused: boolean): string {
  if (paused) return tr('Пауза', 'Paused');
  if (state === 'open') return 'WS';
  if (state === 'polling') return 'REST polling';
  if (state === 'connecting') return tr('Подключение...', 'Connecting...');
  return tr('Отключено', 'Closed');
}

function streamStateBadge(state: WsStreamState, paused: boolean): string {
  if (paused) return 'badge badge-warn';
  if (state === 'open') return 'badge badge-ok';
  if (state === 'polling') return 'badge badge-warn';
  return 'badge badge-off';
}

export default function MonitoringView(_props: ScreenProps) {
  const [activeTab, setActiveTab] = useState<MonitoringTab>('connections');
  const [connections, setConnections] = useState<NormalizedConnection[]>([]);
  const [closedConnections, setClosedConnections] = useState<ClosedConnection[]>([]);
  const [totals, setTotals] = useState({ download: 0, upload: 0 });
  const [connStreamState, setConnStreamState] = useState<WsStreamState>('connecting');
  const [logsStreamState, setLogsStreamState] = useState<WsStreamState>('closed');
  const [logLines, setLogLines] = useState<string[]>([]);
  const [paused, setPaused] = useState(false);
  const [search, setSearch] = useState('');
  const [protoFilter, setProtoFilter] = useState('all');
  const [routeFilter, setRouteFilter] = useState('');
  const [deviceFilter, setDeviceFilter] = useState('');
  const [closingId, setClosingId] = useState<string | null>(null);
  const [closingFiltered, setClosingFiltered] = useState(false);
  const [closingAll, setClosingAll] = useState(false);

  const pausedRef = useRef(paused);
  pausedRef.current = paused;
  const prevConnsRef = useRef<NormalizedConnection[]>([]);

  const recordClosed = (removed: NormalizedConnection[]) => {
    if (removed.length === 0) return;
    const now = Date.now();
    setClosedConnections((prev) => {
      const seen = new Set(prev.map((c) => c.id));
      const added: ClosedConnection[] = [];
      for (const item of removed) {
        if (!seen.has(item.id)) {
          seen.add(item.id);
          added.push({ ...item, closedAt: now });
        }
      }
      if (added.length === 0) return prev;
      return [...added, ...prev].slice(0, 200);
    });
  };

  useEffect(() => {
    const stream = createWsStream<unknown>('/api/core/ws/connections', {
      onStateChange: (next) => setConnStreamState(next),
      onMessage: (payload) => {
        if (pausedRef.current) return;
        const parsed = parseConnectionsPayload(payload);
        const nextIds = new Set(parsed.items.map((c) => c.id));
        const disappeared = prevConnsRef.current.filter((c) => !nextIds.has(c.id));
        if (disappeared.length > 0) {
          recordClosed(disappeared);
        }
        prevConnsRef.current = parsed.items;
        setConnections(parsed.items);
        setTotals({ download: parsed.downloadTotal, upload: parsed.uploadTotal });
      },
      fallbackPoll: async () => endpoints.core.connections(),
      pollIntervalMs: 2500,
    });
    stream.start();
    return () => {
      stream.stop();
    };
  }, []);

  useEffect(() => {
    if (activeTab !== 'logs') {
      setLogsStreamState('closed');
      return;
    }
    const stream = createWsStream<unknown>('/api/core/ws/logs', {
      onStateChange: (next) => setLogsStreamState(next),
      onMessage: (payload) => {
        if (pausedRef.current) return;
        const rec = asRecord(payload);
        if (Array.isArray(rec.logs)) {
          setLogLines(rec.logs.map((line) => asString(line)).filter(Boolean).slice(-400));
          return;
        }
        const single =
          typeof payload === 'string'
            ? payload
            : asString(rec.payload ?? rec.message ?? rec.line);
        if (single) {
          setLogLines((prev) => [...prev.slice(-399), single]);
        }
      },
      fallbackPoll: async () => endpoints.monitoring.logs(),
      pollIntervalMs: 3000,
    });
    stream.start();
    return () => {
      stream.stop();
    };
  }, [activeTab]);

  const routeOptions = useMemo(() => {
    const set = new Set<string>();
    for (const c of connections) {
      if (c.outbound) set.add(c.outbound);
    }
    return Array.from(set).sort();
  }, [connections]);

  const deviceOptions = useMemo(() => {
    const set = new Set<string>();
    for (const c of connections) {
      if (c.srcIp) set.add(c.srcIp);
    }
    return Array.from(set).sort();
  }, [connections]);

  const filteredConnections = useMemo(() => {
    const q = search.trim().toLowerCase();
    return connections.filter((conn) => {
      if (protoFilter !== 'all' && conn.network !== protoFilter) return false;
      if (routeFilter && conn.outbound !== routeFilter) return false;
      if (deviceFilter && conn.srcIp !== deviceFilter) return false;
      if (!q) return true;
      return (
        conn.host.toLowerCase().includes(q) ||
        conn.dstIp.toLowerCase().includes(q) ||
        conn.srcIp.toLowerCase().includes(q) ||
        conn.outbound.toLowerCase().includes(q) ||
        conn.rule.toLowerCase().includes(q)
      );
    });
  }, [connections, search, protoFilter, routeFilter, deviceFilter]);

  const filteredClosed = useMemo(() => {
    const q = search.trim().toLowerCase();
    return closedConnections.filter((conn) => {
      if (protoFilter !== 'all' && conn.network !== protoFilter) return false;
      if (routeFilter && conn.outbound !== routeFilter) return false;
      if (deviceFilter && conn.srcIp !== deviceFilter) return false;
      if (!q) return true;
      return (
        conn.host.toLowerCase().includes(q) ||
        conn.dstIp.toLowerCase().includes(q) ||
        conn.srcIp.toLowerCase().includes(q) ||
        conn.outbound.toLowerCase().includes(q) ||
        conn.rule.toLowerCase().includes(q)
      );
    });
  }, [closedConnections, search, protoFilter, routeFilter, deviceFilter]);

  const filteredLogs = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return logLines;
    return logLines.filter((line) => line.toLowerCase().includes(q));
  }, [logLines, search]);

  const handleCloseConnection = async (id: string) => {
    setClosingId(id);
    try {
      await endpoints.core.closeConnection(id);
      const removed = connections.filter((c) => c.id === id);
      recordClosed(removed);
      const remaining = connections.filter((c) => c.id !== id);
      prevConnsRef.current = remaining;
      setConnections(remaining);
      showToast(tr('Соединение закрыто', 'Connection closed'), 'success');
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось закрыть соединение', 'Failed to close connection')),
        'error',
      );
    } finally {
      setClosingId(null);
    }
  };

  const handleCloseAll = async () => {
    setClosingAll(true);
    try {
      await endpoints.core.closeConnection('');
      const coreConns = connections.filter((c) => c.source === 'core');
      const remaining = connections.filter((c) => c.source !== 'core');
      recordClosed(coreConns);
      prevConnsRef.current = remaining;
      setConnections(remaining);
      showToast(tr('Все соединения ядра закрыты', 'All core connections closed'), 'success');
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось закрыть все соединения', 'Failed to close all connections')),
        'error',
      );
    } finally {
      setClosingAll(false);
    }
  };

  const hasAnyFilter = Boolean(
    search.trim() || routeFilter || deviceFilter || protoFilter !== 'all',
  );

  const handleCloseFiltered = async () => {
    if (!hasAnyFilter) {
      showToast(
        tr(
          'Задайте поиск, протокол, маршрут или устройство перед закрытием',
          'Specify search, protocol, route, or device filter first',
        ),
        'warn',
      );
      return;
    }

    const q = search.trim();
    const qLower = q.toLowerCase();
    const needsPerIdClose =
      protoFilter !== 'all' || (q.length > 0 && isCidr(q));

    setClosingFiltered(true);
    try {
      if (needsPerIdClose) {
        const targets = filteredConnections.filter((c) => c.source === 'core');
        let closedCount = 0;
        const closedIds = new Set<string>();
        for (const conn of targets) {
          try {
            await endpoints.core.closeConnection(conn.id);
            closedIds.add(conn.id);
            closedCount += 1;
          } catch {
            // Continue closing remaining matched connections.
          }
        }
        const removed = connections.filter((c) => closedIds.has(c.id));
        const remaining = connections.filter((c) => !closedIds.has(c.id));
        recordClosed(removed);
        prevConnsRef.current = remaining;
        setConnections(remaining);
        showToast(
          tr(`Закрыто соединений: ${closedCount}`, `Closed connections: ${closedCount}`),
          'success',
        );
        return;
      }

      const payload: Record<string, string> = {};
      if (routeFilter) payload.outbound = routeFilter;
      if (deviceFilter) payload.client_ip = deviceFilter;

      if (q) {
        if (qLower.startsWith('rule:') || qLower.startsWith('section:')) {
          payload.section = q.slice(q.indexOf(':') + 1).trim();
        } else {
          const matchesRuleOnly =
            filteredConnections.length > 0 &&
            filteredConnections.every(
              (c) =>
                c.rule.toLowerCase().includes(qLower) &&
                !c.host.toLowerCase().includes(qLower) &&
                !c.dstIp.toLowerCase().includes(qLower) &&
                !c.srcIp.toLowerCase().includes(qLower),
            );
          const matchesSrcIpOnly =
            isIpv4OrIpv6(q) &&
            filteredConnections.length > 0 &&
            filteredConnections.every(
              (c) => c.srcIp.toLowerCase() === qLower && !c.dstIp.toLowerCase().includes(qLower),
            );
          if (matchesRuleOnly) {
            payload.section = q;
          } else if (matchesSrcIpOnly && !payload.client_ip) {
            payload.client_ip = q;
          } else {
            payload.host = q;
          }
        }
      }

      const res = asRecord(await endpoints.core.closeFilteredConnections(payload));
      const matchedIds = new Set(filteredConnections.filter((c) => c.source === 'core').map((c) => c.id));
      const removed = connections.filter((c) => matchedIds.has(c.id));
      const remaining = connections.filter((c) => !matchedIds.has(c.id));
      recordClosed(removed);
      prevConnsRef.current = remaining;
      setConnections(remaining);

      const closedCount = asArray(res.closed_ids).length || Number(res.closed ?? removed.length);
      showToast(
        tr(`Закрыто соединений: ${closedCount}`, `Closed connections: ${closedCount}`),
        'success',
      );
    } catch (err) {
      showToast(
        extractErrorMessage(
          err,
          tr('Не удалось закрыть соединения', 'Failed to close filtered connections'),
        ),
        'error',
      );
    } finally {
      setClosingFiltered(false);
    }
  };

  const currentStreamState = activeTab === 'logs' ? logsStreamState : connStreamState;

  return (
    <div id="monitoring-status" class="tachyon_monitoring-page">
      <div class="tachyon_monitoring-page__panel">
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            flexWrap: 'wrap',
            gap: '10px',
          }}
        >
          <div class="modal-tabs" role="tablist" style={{ marginBottom: 0 }}>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === 'connections'}
              class={`modal-tab${activeTab === 'connections' ? ' active' : ''}`}
              onClick={() => setActiveTab('connections')}
            >
              {tr(`Соединения (${filteredConnections.length})`, `Connections (${filteredConnections.length})`)}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === 'closed'}
              class={`modal-tab${activeTab === 'closed' ? ' active' : ''}`}
              onClick={() => setActiveTab('closed')}
            >
              {tr(`Закрытые (${filteredClosed.length})`, `Closed (${filteredClosed.length})`)}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === 'domains'}
              class={`modal-tab${activeTab === 'domains' ? ' active' : ''}`}
              onClick={() => setActiveTab('domains')}
            >
              {tr('Домены', 'Domains')}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === 'dns'}
              class={`modal-tab${activeTab === 'dns' ? ' active' : ''}`}
              onClick={() => setActiveTab('dns')}
            >
              {tr('Журнал DNS', 'DNS Journal')}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === 'logs'}
              class={`modal-tab${activeTab === 'logs' ? ' active' : ''}`}
              onClick={() => setActiveTab('logs')}
            >
              {tr('Логи ядра', 'Core Logs')}
            </button>
          </div>

          <div style={{ display: 'flex', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
            <span class="ty-muted" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
              RX {prettyBytes(totals.download)} · TX {prettyBytes(totals.upload)}
            </span>
            <span class={streamStateBadge(currentStreamState, paused)}>
              {streamStateLabel(currentStreamState, paused)}
            </span>
            <button
              type="button"
              class="btn btn-sm"
              onClick={() => setPaused((v) => !v)}
            >
              <IconPlay size={12} />
              {paused ? tr('Возобновить', 'Resume') : tr('Пауза', 'Pause')}
            </button>
          </div>
        </div>

        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            flexWrap: 'wrap',
            gap: '8px',
          }}
        >
          <div
            style={{
              position: 'relative',
              display: 'flex',
              alignItems: 'center',
              flex: '1 1 200px',
              minWidth: '160px',
            }}
          >
            <span
              style={{
                position: 'absolute',
                left: '10px',
                display: 'inline-flex',
                pointerEvents: 'none',
                color: 'var(--text3)',
              }}
            >
              <IconSearch size={14} />
            </span>
            <input
              type="search"
              class="ty-input"
              value={search}
              aria-label={tr('Поиск', 'Search')}
              placeholder={tr('Поиск по домену, IP, правилу...', 'Search host, IP, rule...')}
              onInput={(e) => setSearch((e.currentTarget as HTMLInputElement).value)}
              style={{ paddingLeft: '30px' }}
            />
          </div>

          {(activeTab === 'connections' || activeTab === 'closed' || activeTab === 'domains') && (
            <>
              <select
                class="ty-select"
                style={{ width: 'auto', minWidth: '110px' }}
                value={protoFilter}
                aria-label={tr('Протокол', 'Protocol')}
                onChange={(e) => setProtoFilter((e.currentTarget as HTMLSelectElement).value)}
              >
                <option value="all">{tr('Все протоколы', 'All protocols')}</option>
                <option value="tcp">TCP</option>
                <option value="udp">UDP</option>
                <option value="quic">QUIC</option>
              </select>

              <select
                class="ty-select"
                style={{ width: 'auto', minWidth: '130px' }}
                value={routeFilter}
                aria-label={tr('Маршрут', 'Route')}
                onChange={(e) => setRouteFilter((e.currentTarget as HTMLSelectElement).value)}
              >
                <option value="">{tr('Все маршруты', 'All routes')}</option>
                {routeOptions.map((r) => (
                  <option key={r} value={r}>
                    {r}
                  </option>
                ))}
              </select>

              <select
                class="ty-select"
                style={{ width: 'auto', minWidth: '130px' }}
                value={deviceFilter}
                aria-label={tr('Устройство', 'Device')}
                onChange={(e) => setDeviceFilter((e.currentTarget as HTMLSelectElement).value)}
              >
                <option value="">{tr('Все устройства', 'All devices')}</option>
                {deviceOptions.map((ip) => (
                  <option key={ip} value={ip}>
                    {ip}
                  </option>
                ))}
              </select>

              {activeTab !== 'closed' && (
                <>
                  <button
                    type="button"
                    class="btn btn-danger btn-sm"
                    disabled={closingFiltered || !hasAnyFilter}
                    onClick={() => void handleCloseFiltered()}
                  >
                    <IconTrash size={12} />
                    {closingFiltered
                      ? tr('Закрытие...', 'Closing...')
                      : tr('Закрыть отфильтрованные', 'Close filtered')}
                  </button>
                  <button
                    type="button"
                    class="btn btn-danger btn-sm"
                    disabled={closingAll || connections.length === 0}
                    onClick={() => void handleCloseAll()}
                  >
                    <IconTrash size={12} />
                    {closingAll ? tr('Закрытие...', 'Closing...') : tr('Закрыть все', 'Close all')}
                  </button>
                </>
              )}
            </>
          )}

          {activeTab === 'logs' && (
            <div class="btn-group">
              <button
                type="button"
                class="btn btn-sm"
                onClick={async () => {
                  const ok = await copyText(filteredLogs.join('\n'));
                  showToast(
                    ok ? tr('Логи скопированы', 'Logs copied') : tr('Не удалось скопировать', 'Copy failed'),
                    ok ? 'success' : 'warn',
                  );
                }}
              >
                <IconCopy size={12} />
                {tr('Копировать', 'Copy')}
              </button>
              <button type="button" class="btn btn-sm" onClick={() => setLogLines([])}>
                <IconTrash size={12} />
                {tr('Очистить', 'Clear')}
              </button>
            </div>
          )}
        </div>

        {activeTab === 'connections' && (
          <ConnectionsTable
            connections={filteredConnections}
            closingId={closingId}
            onCloseConnection={(id) => void handleCloseConnection(id)}
          />
        )}

        {activeTab === 'closed' && (
          <div class="ty-stack" style={{ gap: '8px' }}>
            {filteredClosed.length === 0 ? (
              <div class="ty-muted" style={{ padding: '20px', textAlign: 'center', fontSize: '13px' }}>
                {tr('Закрытых соединений пока нет', 'No closed connections yet')}
              </div>
            ) : (
              <div class="tbl-wrap">
                <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
                  <thead>
                    <tr>
                      <th>{tr('Хост / назначение', 'Host / Destination')}</th>
                      <th>{tr('Протокол', 'Proto')}</th>
                      <th>{tr('Маршрут', 'Route')}</th>
                      <th style={{ textAlign: 'right' }}>RX / TX</th>
                      <th style={{ textAlign: 'right' }}>{tr('Закрыто', 'Closed at')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {filteredClosed.map((conn) => (
                      <tr key={`closed-${conn.id}-${conn.closedAt}`}>
                        <td>{conn.host || conn.dstIp || '—'}</td>
                        <td>
                          <span class="badge badge-proto">{conn.network.toUpperCase()}</span>
                        </td>
                        <td>
                          <span class={routeToneClass(conn.outbound)} style={{ fontSize: '12.5px' }}>
                            {conn.outbound}
                          </span>
                        </td>
                        <td style={{ textAlign: 'right', fontSize: '12px' }}>
                          {prettyBytes(conn.download)} / {prettyBytes(conn.upload)}
                        </td>
                        <td style={{ textAlign: 'right', fontSize: '12px' }} class="ty-muted">
                          {formatTimestamp(conn.closedAt)}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>
        )}

        {activeTab === 'domains' && (
          <DomainsTable
            connections={filteredConnections}
            onSelectDomain={(domain) => {
              setSearch(domain);
              setActiveTab('connections');
            }}
          />
        )}

        {activeTab === 'dns' && <DnsJournalTable searchQuery={search} />}

        {activeTab === 'logs' && (
          <pre class="logs-box" style={{ maxHeight: '420px', margin: 0 }}>
            {filteredLogs.length > 0
              ? filteredLogs.join('\n')
              : tr('Ожидание строк лога...', 'Waiting for log lines...')}
          </pre>
        )}
      </div>
    </div>
  );
}
