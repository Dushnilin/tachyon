import { useEffect, useState } from 'preact/hooks';
import {
  clearDnsBlockStats,
  closeConnection,
  closeFilteredConnections,
  getCoreConnections,
  getDnsBlockStats,
} from '../../api/client';
import { createWsChannel, type WsConnectionState } from '../../api/ws';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Input, Select, Tabs } from '../../components/Controls';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import { maskPrivateText } from '../../state/privacy';
import {
  buildSparklinePath,
  formatSpeed,
  pushRing,
} from './formatters';
import styles from './MonitoringPage.module.css';

interface ConnRow {
  id: string;
  host: string;
  dst: string;
  outbound: string;
  network: string;
}

function normalizeConnections(raw: unknown): ConnRow[] {
  const rec = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {};
  const list = Array.isArray(raw)
    ? raw
    : Array.isArray(rec.connections)
      ? rec.connections
      : [];
  return list.slice(0, 300).map((item, idx) => {
    const c = item as Record<string, unknown>;
    const meta = (c.metadata || {}) as Record<string, unknown>;
    const chains = Array.isArray(c.chains) ? c.chains : [];
    return {
      id: String(c.id || idx),
      host: String(meta.host || meta.destinationIP || c.host || '—'),
      dst: String(
        meta.destinationPort
          ? `${meta.destinationIP || meta.host || ''}:${meta.destinationPort}`
          : c.dst || '—',
      ),
      outbound: String(chains[0] || c.outbound || '—'),
      network: String(meta.network || c.network || ''),
    };
  });
}

export function MonitoringPage() {
  const [tab, setTab] = useState<'traffic' | 'logs' | 'dns-blocks'>('traffic');
  const [paused, setPaused] = useState(false);
  const [wsState, setWsState] = useState<WsConnectionState>('idle');

  const [upSpeed, setUpSpeed] = useState(0);
  const [downSpeed, setDownSpeed] = useState(0);
  const [upHistory, setUpHistory] = useState<number[]>([]);
  const [downHistory, setDownHistory] = useState<number[]>([]);
  const [conns, setConns] = useState<ConnRow[]>([]);
  const [filter, setFilter] = useState('');

  const [logs, setLogs] = useState<string[]>([]);
  const [logFilter, setLogFilter] = useState('');

  const [blockPeriod, setBlockPeriod] = useState<'1h' | '24h' | '7d' | 'all'>('24h');
  const [blockStats, setBlockStats] = useState<Array<{ domain: string; count: number }>>([]);

  useEffect(() => {
    void getCoreConnections()
      .then((res) => setConns(normalizeConnections(res)))
      .catch(() => {});
  }, []);

  useEffect(() => {
    if (paused) return;
    const trafficWs = createWsChannel<Record<string, unknown>>(
      '/api/core/ws/traffic',
      {
        onStateChange: setWsState,
        onMessage: (msg) => {
          const up = Number(msg.up ?? msg.tx ?? 0);
          const down = Number(msg.down ?? msg.rx ?? 0);
          setUpSpeed(up);
          setDownSpeed(down);
          setUpHistory((prev) => pushRing(prev, up, 60));
          setDownHistory((prev) => pushRing(prev, down, 60));
        },
      },
    );
    const connsWs = createWsChannel<unknown>('/api/core/ws/connections', {
      onMessage: (msg) => {
        setConns(normalizeConnections(msg));
      },
    });
    const logsWs = createWsChannel<unknown>('/api/core/ws/logs', {
      parseJson: false,
      onMessage: (line) => {
        const text = String(line || '').trim();
        if (!text) return;
        setLogs((prev) => pushRing(prev, text, 500));
      },
    });

    trafficWs.start();
    connsWs.start();
    logsWs.start();
    return () => {
      trafficWs.stop();
      connsWs.stop();
      logsWs.stop();
    };
  }, [paused]);

  useEffect(() => {
    if (__TACHYON_EDITION__ !== 'full' || tab !== 'dns-blocks') return;
    void getDnsBlockStats(blockPeriod)
      .then((res) => {
        const raw = res.top_domains || res.domains || res.items || [];
        const rows = Array.isArray(raw)
          ? raw.map((item) => {
              const r = item as Record<string, unknown>;
              return {
                domain: String(r.domain || r.host || ''),
                count: Number(r.count ?? r.hits ?? 0),
              };
            })
          : [];
        setBlockStats(rows.filter((r) => r.domain));
      })
      .catch(() => setBlockStats([]));
  }, [tab, blockPeriod]);

  const filteredConns = conns.filter((c) => {
    const q = filter.trim().toLowerCase();
    if (!q) return true;
    return `${c.host} ${c.dst} ${c.outbound}`.toLowerCase().includes(q);
  });

  const filteredLogs = logs.filter((line) => {
    const q = logFilter.trim().toLowerCase();
    return !q || line.toLowerCase().includes(q);
  });

  const handleCloseAll = async () => {
    if (!window.confirm(t('monitoring.confirmCloseAll'))) return;
    try {
      await closeConnection();
      setConns([]);
      pushToast(t('monitoring.closed'), 'ok');
    } catch (err) {
      pushToast(err instanceof Error ? err.message : t('common.error'), 'err');
    }
  };

  const handleCloseFiltered = async () => {
    const q = filter.trim();
    if (!q) return;
    try {
      const preview = await closeFilteredConnections(q, true);
      const count = Number(preview.matched ?? preview.count ?? filteredConns.length);
      if (!window.confirm(t('monitoring.confirmCloseFiltered', { count }))) {
        return;
      }
      await closeFilteredConnections(q, false);
      pushToast(t('monitoring.closed'), 'ok');
    } catch (err) {
      pushToast(err instanceof Error ? err.message : t('common.error'), 'err');
    }
  };

  const tabItems = [
    { id: 'traffic', label: t('monitoring.tabTraffic') },
    { id: 'logs', label: t('monitoring.tabLogs') },
    ...(__TACHYON_EDITION__ === 'full'
      ? [{ id: 'dns-blocks', label: t('monitoring.tabBlocked') }]
      : []),
  ];

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.monitoring')}</h1>
        <div class={styles.actions}>
          <Badge tone={wsState === 'open' ? 'ok' : wsState === 'paused' ? 'warn' : 'neutral'}>
            WS: {paused ? 'paused' : wsState}
          </Badge>
          <Button size="sm" onClick={() => setPaused((p) => !p)}>
            {paused ? t('monitoring.resume') : t('monitoring.pause')}
          </Button>
        </div>
      </div>

      <Tabs
        items={tabItems}
        activeId={tab}
        onSelect={(id) => setTab(id as 'traffic' | 'logs' | 'dns-blocks')}
      />

      {tab === 'traffic' && (
        <>
          <div class={styles.sparkGrid}>
            <Card title="RX (Download)">
              <div class={`${styles.speedVal} tabular-nums`}>
                {formatSpeed(downSpeed)}
              </div>
              <svg viewBox="0 0 240 48" class={styles.spark}>
                <path
                  d={buildSparklinePath(downHistory, 240, 48)}
                  fill="none"
                  stroke="var(--ty-accent)"
                  stroke-width="2"
                />
              </svg>
            </Card>
            <Card title="TX (Upload)">
              <div class={`${styles.speedVal} tabular-nums`}>
                {formatSpeed(upSpeed)}
              </div>
              <svg viewBox="0 0 240 48" class={styles.spark}>
                <path
                  d={buildSparklinePath(upHistory, 240, 48)}
                  fill="none"
                  stroke="var(--ty-ok)"
                  stroke-width="2"
                />
              </svg>
            </Card>
          </div>

          <Card
            title={`${t('monitoring.connections')} (${filteredConns.length})`}
            actions={
              <div class={styles.actions}>
                <Input
                  class={styles.filterInput}
                  placeholder={t('common.filter')}
                  value={filter}
                  onInput={(ev) =>
                    setFilter((ev.target as HTMLInputElement).value)
                  }
                />
                {filter.trim() && (
                  <Button
                    size="sm"
                    onClick={() => void handleCloseFiltered()}
                  >
                    {t('monitoring.closeFiltered')}
                  </Button>
                )}
                <Button
                  size="sm"
                  variant="danger"
                  onClick={() => void handleCloseAll()}
                >
                  {t('monitoring.closeAll')}
                </Button>
              </div>
            }
          >
            <div class={styles.tableWrap}>
              <table class={styles.table}>
                <thead>
                  <tr>
                    <th>Host</th>
                    <th>Destination</th>
                    <th>Outbound</th>
                    <th>Net</th>
                  </tr>
                </thead>
                <tbody>
                  {filteredConns.map((c) => (
                    <tr key={c.id}>
                      <td class="mono">{maskPrivateText(c.host)}</td>
                      <td class="mono tabular-nums">{maskPrivateText(c.dst)}</td>
                      <td>
                        <Badge tone="neutral">{c.outbound}</Badge>
                      </td>
                      <td>{c.network}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </Card>
        </>
      )}

      {tab === 'logs' && (
        <Card
          title={`${t('monitoring.tabLogs')} (${filteredLogs.length})`}
          actions={
            <div class={styles.actions}>
              <Input
                class={styles.filterInput}
                placeholder={t('common.filter')}
                value={logFilter}
                onInput={(ev) =>
                  setLogFilter((ev.target as HTMLInputElement).value)
                }
              />
              <Button size="sm" onClick={() => setLogs([])}>
                {t('monitoring.clear')}
              </Button>
            </div>
          }
        >
          <pre class={styles.logBox}>
            {filteredLogs.length === 0
              ? t('monitoring.noLogs')
              : filteredLogs.map((l) => maskPrivateText(l)).join('\n')}
          </pre>
        </Card>
      )}

      {__TACHYON_EDITION__ === 'full' && tab === 'dns-blocks' && (
        <Card
          title={t('monitoring.tabBlocked')}
          actions={
            <div class={styles.actions}>
              <Select
                class={styles.periodSelect}
                value={blockPeriod}
                onChange={(ev) =>
                  setBlockPeriod(
                    (ev.target as HTMLSelectElement).value as
                      | '1h'
                      | '24h'
                      | '7d'
                      | 'all',
                  )
                }
              >
                <option value="1h">1h</option>
                <option value="24h">24h</option>
                <option value="7d">7d</option>
                <option value="all">all</option>
              </Select>
              <Button
                size="sm"
                variant="danger"
                onClick={() =>
                  void clearDnsBlockStats().then(() => setBlockStats([]))
                }
              >
                {t('monitoring.clear')}
              </Button>
            </div>
          }
        >
          <div class={styles.tableWrap}>
            <table class={styles.table}>
              <thead>
                <tr>
                  <th>Domain</th>
                  <th>Hits</th>
                </tr>
              </thead>
              <tbody>
                {blockStats.map((row) => (
                  <tr key={row.domain}>
                    <td class="mono">{maskPrivateText(row.domain)}</td>
                    <td class="tabular-nums">{row.count}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Card>
      )}
    </div>
  );
}
