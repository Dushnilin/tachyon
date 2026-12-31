import { useState } from 'preact/hooks';
import { IconClose } from '../../../components/Icons';
import { tr } from '../../../i18n';
import { openRouteExplainModal } from '../diagnostic/RoutingModals';
import {
  formatDurationSince,
  humanizeRouteTag,
  maskIp,
  prettyBytes,
  routeToneClass,
  type NormalizedConnection,
} from '../helpers';

const PAGE_STEP = 250;

function formatHostPort(host: string, port: number): string {
  if (!host || port <= 0) return host;
  const needsBrackets = host.includes(':') && !host.startsWith('[');
  return `${needsBrackets ? `[${host}]` : host}:${port}`;
}

export interface ConnectionsTableProps {
  connections: NormalizedConnection[];
  closingId: string | null;
  coreRunning?: boolean;
  deviceNames?: Record<string, string>;
  desyncDomains?: Set<string>;
  onCloseConnection: (id: string) => void;
}

export function ConnectionsTable({
  connections,
  closingId,
  coreRunning = true,
  deviceNames,
  desyncDomains,
  onCloseConnection,
}: ConnectionsTableProps) {
  const [visibleCount, setVisibleCount] = useState(PAGE_STEP);

  if (connections.length === 0) {
    return (
      <div class="tachyon_monitoring-page__state">
        {tr('Активных соединений не найдено', 'No active connections found')}
      </div>
    );
  }

  const sliced = connections.slice(0, visibleCount);
  const remaining = connections.length - sliced.length;

  const handleCopy = (e: ClipboardEvent) => {
    if (typeof window === 'undefined' || typeof window.getSelection !== 'function') return;
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed) return;
    const anchor = sel.anchorNode;
    const el = anchor && anchor.nodeType === 1 ? (anchor as HTMLElement) : anchor?.parentElement;
    const target = el?.closest('[data-copy-value]') as HTMLElement | null;
    if (!target || !e.clipboardData) return;
    const full = target.getAttribute('data-copy-value') || '';
    const selected = sel.toString().replace(/\u2026/g, '').trim();
    if (full && selected.length >= 4 && full.includes(selected)) {
      e.clipboardData.setData('text/plain', full);
      e.preventDefault();
    }
  };

  const handleHostClick = (host: string) => {
    if (typeof window !== 'undefined' && typeof window.getSelection === 'function') {
      const sel = window.getSelection();
      if (sel && !sel.isCollapsed) return;
    }
    if (!host || host === '—') return;
    openRouteExplainModal({ initialTarget: host });
  };

  return (
    <div class="ty-stack" style={{ gap: '8px' }} onCopy={handleCopy}>
      <div class="tachyon_monitoring-page__table-wrap">
        <table class="tachyon_monitoring-page__table" style={{ fontVariantNumeric: 'tabular-nums' }}>
          <thead>
            <tr>
              <th>{tr('Хост', 'Host')}</th>
              <th>{tr('Тип', 'Type')}</th>
              <th>{tr('Маршрут', 'Route')}</th>
              <th>{tr('Время', 'Time')}</th>
              <th>{tr('↓ Загружено', '↓ Downloaded')}</th>
              <th>{tr('↑ Отдано', '↑ Uploaded')}</th>
              <th>{tr('Источник', 'Source')}</th>
              <th>{tr('Закрыть', 'Close')}</th>
            </tr>
          </thead>
          <tbody>
            {sliced.map((conn) => {
              const hostVal = conn.host || conn.dstIp || '—';
              const lowerHost = hostVal.toLowerCase();
              const isDesyncMatch = Boolean(
                desyncDomains &&
                  (desyncDomains.has(lowerHost) ||
                    Array.from(desyncDomains).some((d) => lowerHost === d || lowerHost.endsWith(`.${d}`))),
              );
              const friendlyDevice = deviceNames?.[conn.srcIp];
              const netLower = conn.network.toLowerCase();
              const netClass =
                netLower === 'tcp'
                  ? 'tachyon_monitoring-page__network tachyon_monitoring-page__network--tcp'
                  : netLower === 'quic'
                    ? 'tachyon_monitoring-page__network tachyon_monitoring-page__network--quic'
                    : netLower === 'udp'
                      ? 'tachyon_monitoring-page__network tachyon_monitoring-page__network--udp'
                      : 'tachyon_monitoring-page__network';
              const shortRoute = humanizeRouteTag(conn.outbound);
              const fullChain = conn.chains.length > 0
                ? conn.chains.map((c) => humanizeRouteTag(c)).join(' → ')
                : shortRoute;
              const routeTooltip = [
                fullChain,
                conn.rule ? `${tr('Правило', 'Rule')}: ${conn.rule}` : '',
                isDesyncMatch ? tr('Домен сопоставлен с профилем десинхронизации', 'Matched active desync domain profile') : '',
              ].filter(Boolean).join('\n');
              const isIpOnly = Boolean(conn.dstIp) && (!conn.host || conn.host === conn.dstIp);
              const dstFull = conn.dstIp ? formatHostPort(conn.dstIp, conn.dstPort) : '';
              const showDstSub = Boolean(dstFull) && !isIpOnly;
              const hostDisplay = isIpOnly
                ? dstFull
                : !conn.dstIp && conn.host && conn.dstPort > 0
                  ? formatHostPort(conn.host, conn.dstPort)
                  : hostVal;
              const maskedSrcIp = maskIp(conn.srcIp);

              return (
                <tr key={conn.id}>
                  <td>
                    <span
                      class="tachyon_monitoring-page__value tachyon_monitoring-page__host-link"
                      data-copy-value={hostDisplay}
                      title={isDesyncMatch ? `${hostDisplay} — ${tr('активный профиль десинхронизации', 'active desync domain profile')}` : hostDisplay}
                      onClick={() => handleHostClick(hostVal)}
                    >
                      {hostDisplay}
                    </span>
                    {showDstSub && (
                      <span
                        class="tachyon_monitoring-page__source-ip tachyon_monitoring-page__cell-sub"
                        data-copy-value={dstFull}
                      >
                        {dstFull}
                      </span>
                    )}
                  </td>
                  <td>
                    <span class={netClass}>{conn.network.toUpperCase()}</span>
                    {conn.source === 'conntrack' && (
                      <span class="tachyon_monitoring-page__ct-tag">CT</span>
                    )}
                  </td>
                  <td>
                    <span
                      class={`tachyon_monitoring-page__route ${routeToneClass(conn.outbound)}`}
                      data-copy-value={shortRoute}
                      title={routeTooltip}
                    >
                      {shortRoute}
                    </span>
                  </td>
                  <td class="ty-muted" style={{ fontSize: '12px' }}>
                    {formatDurationSince(conn.startTs)}
                  </td>
                  <td style={{ fontSize: '12px' }}>
                    {prettyBytes(conn.download)}
                  </td>
                  <td style={{ fontSize: '12px' }}>
                    {prettyBytes(conn.upload)}
                  </td>
                  <td title={friendlyDevice ? `${friendlyDevice} (${conn.srcIp})` : conn.srcIp}>
                    {friendlyDevice ? (
                      <span class="tachyon_monitoring-page__value tachyon_monitoring-page__source-value" data-copy-value={`${friendlyDevice} ${conn.srcIp}`}>
                        <span class="tachyon_monitoring-page__source-name">{friendlyDevice}</span>
                        <span class="tachyon_monitoring-page__source-ip">{maskedSrcIp}</span>
                      </span>
                    ) : (
                      <span class="tachyon_monitoring-page__value tachyon_monitoring-page__source-value tachyon_monitoring-page__source-value--ip-only" data-copy-value={conn.srcIp}>
                        {maskedSrcIp || '—'}
                      </span>
                    )}
                  </td>
                  <td>
                    {conn.source === 'core' ? (
                      <button
                        type="button"
                        class="btn tachyon_monitoring-page__row-action"
                        data-close-conn={conn.id}
                        disabled={!coreRunning || closingId === conn.id}
                        aria-label={tr(`Закрыть соединение ${hostDisplay}`, `Close connection ${hostDisplay}`)}
                        onClick={() => onCloseConnection(conn.id)}
                      >
                        <IconClose size={14} />
                      </button>
                    ) : (
                      <span class="ty-muted">—</span>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>

      {(remaining > 0 || visibleCount > PAGE_STEP) && (
        <div class="ty-row" style={{ justifyContent: 'center', gap: '8px', flexWrap: 'wrap' }}>
          <span class="ty-muted tabnum" style={{ fontSize: '12px' }}>
            {tr(`Показано ${sliced.length} из ${connections.length}`, `Showing ${sliced.length} of ${connections.length}`)}
          </span>
          {remaining > 0 && (
            <button type="button" class="btn btn-sm" onClick={() => setVisibleCount((c) => c + PAGE_STEP)}>
              {tr(`Показать ещё (${remaining})`, `Show more (${remaining})`)}
            </button>
          )}
          {visibleCount > PAGE_STEP && (
            <button type="button" class="btn btn-sm" onClick={() => setVisibleCount(PAGE_STEP)}>
              {tr('Свернуть', 'Collapse')}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
