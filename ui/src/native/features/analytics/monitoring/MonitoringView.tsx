import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { createWsStream, type WsStreamState } from '../../../api/ws';
import { IconCopy, IconPlay, IconSearch, IconTrash } from '../../../components/Icons';
import { tr } from '../../../i18n';
import type { ScreenProps } from '../../../shell/screenRegistry';
import { showToast } from '../../../store/toastStore';
import {
  asArray,
  asRecord,
  asString,
  copyText,
  extractErrorMessage,
  parseConnectionsPayload,
  prettyBytes,
  type NormalizedConnection,
} from '../helpers';
import { ConnectionsTable } from './ConnectionsTable';
import { DnsJournalTable } from './DnsJournalTable';
import { DomainsTable } from './DomainsTable';

type MonitoringTab = 'connections' | 'domains' | 'dns' | 'logs';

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

  const pausedRef = useRef(paused);
  pausedRef.current = paused;

  useEffect(() => {
    const stream = createWsStream<unknown>('/api/core/ws/connections', {
      onStateChange: (next) => setConnStreamState(next),
      onMessage: (payload) => {
        if (pausedRef.current) return;
        const parsed = parseConnectionsPayload(payload);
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

  const filteredLogs = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return logLines;
    return logLines.filter((line) => line.toLowerCase().includes(q));
  }, [logLines, search]);

  const handleCloseConnection = async (id: string) => {
    setClosingId(id);
    try {
      await endpoints.core.closeConnection(id);
      setConnections((prev) => prev.filter((c) => c.id !== id));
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

  const hasServerFilter = Boolean(search.trim() || routeFilter || deviceFilter);

  const handleCloseFiltered = async () => {
    if (!hasServerFilter) {
      showToast(
        tr('Задайте поиск, маршрут или устройство перед массовым закрытием', 'Specify search, route, or device filter first'),
        'warn',
      );
      return;
    }
    setClosingFiltered(true);
    try {
      const payload: Record<string, string> = {};
      if (search.trim()) payload.host = search.trim();
      if (routeFilter) payload.outbound = routeFilter;
      if (deviceFilter) payload.client_ip = deviceFilter;
      const res = asRecord(await endpoints.core.closeFilteredConnections(payload));
      const closedCount = asArray(res.closed_ids).length || Number(res.closed ?? 0);
      showToast(
        tr(`Закрыто соединений: ${closedCount}`, `Closed connections: ${closedCount}`),
        'success',
      );
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось закрыть соединения', 'Failed to close filtered connections')),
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

          {(activeTab === 'connections' || activeTab === 'domains') && (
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

              <button
                type="button"
                class="btn btn-danger btn-sm"
                disabled={closingFiltered || !hasServerFilter}
                onClick={() => void handleCloseFiltered()}
              >
                <IconTrash size={12} />
                {closingFiltered
                  ? tr('Закрытие...', 'Closing...')
                  : tr('Закрыть отфильтрованные', 'Close filtered')}
              </button>
            </>
          )}

          {activeTab === 'logs' && (
            <div class="btn-group">
              <button
                type="button"
                class="btn btn-sm"
                onClick={async () => {
                  const ok = await copyText(filteredLogs.join('\n'));
                  showToast(ok ? tr('Логи скопированы', 'Logs copied') : tr('Не удалось скопировать', 'Copy failed'), ok ? 'success' : 'warn');
                }}
              >
                <IconCopy size={12} />
                {tr('Копировать', 'Copy')}
              </button>
              <button
                type="button"
                class="btn btn-sm"
                onClick={() => setLogLines([])}
              >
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
