import { useState } from 'preact/hooks';
import { IconClose } from '../../../components/Icons';
import { tr } from '../../../i18n';
import {
  formatDurationSince,
  humanizeRouteTag,
  maskIp,
  prettyBytes,
  routeToneClass,
  type NormalizedConnection,
} from '../helpers';

const PAGE_STEP = 250;

export interface ConnectionsTableProps {
  connections: NormalizedConnection[];
  closingId: string | null;
  deviceNames?: Record<string, string>;
  desyncDomains?: Set<string>;
  onCloseConnection: (id: string) => void;
}

export function ConnectionsTable({
  connections,
  closingId,
  deviceNames,
  desyncDomains,
  onCloseConnection,
}: ConnectionsTableProps) {
  const [visibleCount, setVisibleCount] = useState(PAGE_STEP);

  if (connections.length === 0) {
    return (
      <div class="ty-muted" style={{ padding: '20px', textAlign: 'center', fontSize: '13px' }}>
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

  return (
    <div class="ty-stack" style={{ gap: '8px' }} onCopy={handleCopy}>
      <div class="tbl-wrap">
        <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
          <thead>
            <tr>
              <th>{tr('Хост / назначение', 'Host / Destination')}</th>
              <th>{tr('Источник', 'Source')}</th>
              <th>{tr('Протокол', 'Proto')}</th>
              <th>{tr('Маршрут / цепочка', 'Route / Chain')}</th>
              <th>{tr('Правило', 'Rule')}</th>
              <th style={{ textAlign: 'right' }}>{tr('↓ Принято', '↓ Downloaded')}</th>
              <th style={{ textAlign: 'right' }}>{tr('↑ Отправлено', '↑ Uploaded')}</th>
              <th style={{ textAlign: 'right' }}>{tr('Время', 'Age')}</th>
              <th style={{ width: '36px' }} />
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
              const chainLabel = conn.chains.length > 0
                ? conn.chains.map((c) => humanizeRouteTag(c)).join(' → ')
                : humanizeRouteTag(conn.outbound);
              const dstFull = conn.dstIp
                ? `${conn.dstIp}${conn.dstPort > 0 ? `:${conn.dstPort}` : ''}`
                : '';

              return (
                <tr key={conn.id}>
                  <td>
                    <div
                      class="tachyon_monitoring-page__value"
                      data-copy-value={hostVal}
                      style={{ fontWeight: 500, maxWidth: '240px', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}
                      title={isDesyncMatch ? `${hostVal} — ${tr('активный профиль десинхронизации', 'active desync domain profile')}` : hostVal}
                    >
                      {hostVal}
                    </div>
                    {dstFull && conn.host !== conn.dstIp && (
                      <div
                        class="ty-muted tachyon_monitoring-page__value"
                        data-copy-value={dstFull}
                        style={{ fontSize: '11.5px', fontFamily: 'var(--mono)' }}
                      >
                        {dstFull}
                      </div>
                    )}
                  </td>
                  <td
                    class="tachyon_monitoring-page__value"
                    data-copy-value={conn.srcIp}
                    style={{ fontFamily: 'var(--mono)', fontSize: '12px' }}
                    title={friendlyDevice ? `${friendlyDevice} (${conn.srcIp})` : conn.srcIp}
                  >
                    {friendlyDevice ? (
                      <>
                        <div style={{ fontFamily: 'inherit', fontWeight: 500 }}>{friendlyDevice}</div>
                        <div class="ty-muted" style={{ fontSize: '11px' }}>{maskIp(conn.srcIp)}</div>
                      </>
                    ) : (
                      maskIp(conn.srcIp) || '—'
                    )}
                  </td>
                  <td>
                    <span class={`badge badge-proto badge-proto--${conn.network.toLowerCase()}`}>{conn.network.toUpperCase()}</span>
                    {conn.source === 'conntrack' && (
                      <span class="badge badge-off" style={{ marginLeft: '4px' }}>CT</span>
                    )}
                  </td>
                  <td>
                    <span
                      class={routeToneClass(conn.outbound)}
                      style={{ fontWeight: 500, fontSize: '12.5px' }}
                      title={isDesyncMatch ? tr('Домен сопоставлен с профилем десинхронизации', 'Matched active desync domain profile') : conn.outbound}
                    >
                      {chainLabel}
                    </span>
                  </td>
                  <td
                    class="ty-muted tachyon_monitoring-page__value"
                    data-copy-value={conn.rule}
                    style={{ fontSize: '12px', maxWidth: '180px', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}
                    title={conn.rule}
                  >
                    {conn.rule || '—'}
                  </td>
                  <td style={{ textAlign: 'right', fontSize: '12px', whiteSpace: 'nowrap' }}>
                    {prettyBytes(conn.download)}
                  </td>
                  <td style={{ textAlign: 'right', fontSize: '12px', whiteSpace: 'nowrap' }}>
                    {prettyBytes(conn.upload)}
                  </td>
                  <td style={{ textAlign: 'right', fontSize: '12px', whiteSpace: 'nowrap' }} class="ty-muted">
                    {formatDurationSince(conn.startTs)}
                  </td>
                  <td>
                    {conn.source === 'core' && (
                      <button
                        type="button"
                        class="btn btn-icon btn-sm"
                        data-close-conn={conn.id}
                        disabled={closingId === conn.id}
                        aria-label={tr(`Закрыть соединение ${hostVal}`, `Close connection ${hostVal}`)}
                        onClick={() => onCloseConnection(conn.id)}
                      >
                        <IconClose size={13} />
                      </button>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>

      {remaining > 0 && (
        <div style={{ display: 'flex', justifyContent: 'center' }}>
          <button type="button" class="btn btn-sm" onClick={() => setVisibleCount((c) => c + PAGE_STEP)}>
            {tr(`Показать ещё (${remaining})`, `Show more (${remaining})`)}
          </button>
        </div>
      )}
    </div>
  );
}
