import { IconClose } from '../../../components/Icons';
import { tr } from '../../../i18n';
import {
  formatDurationSince,
  maskIp,
  prettyBytes,
  routeToneClass,
  type NormalizedConnection,
} from '../helpers';

export interface ConnectionsTableProps {
  connections: NormalizedConnection[];
  closingId: string | null;
  onCloseConnection: (id: string) => void;
}

export function ConnectionsTable({
  connections,
  closingId,
  onCloseConnection,
}: ConnectionsTableProps) {
  if (connections.length === 0) {
    return (
      <div class="ty-muted" style={{ padding: '20px', textAlign: 'center', fontSize: '13px' }}>
        {tr('Активных соединений не найдено', 'No active connections found')}
      </div>
    );
  }

  return (
    <div class="tbl-wrap">
      <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
        <thead>
          <tr>
            <th>{tr('Хост / назначение', 'Host / Destination')}</th>
            <th>{tr('Источник', 'Source')}</th>
            <th>{tr('Протокол', 'Proto')}</th>
            <th>{tr('Маршрут / цепочка', 'Route / Chain')}</th>
            <th>{tr('Правило', 'Rule')}</th>
            <th style={{ textAlign: 'right' }}>RX / TX</th>
            <th style={{ textAlign: 'right' }}>{tr('Время', 'Age')}</th>
            <th style={{ width: '40px' }} />
          </tr>
        </thead>
        <tbody>
          {connections.map((conn) => (
            <tr key={conn.id}>
              <td>
                <div style={{ fontWeight: 500 }}>{conn.host || conn.dstIp || '—'}</div>
                {conn.dstIp && conn.host !== conn.dstIp && (
                  <div class="ty-muted" style={{ fontSize: '11.5px', fontFamily: 'var(--mono)' }}>
                    {conn.dstIp}{conn.dstPort > 0 ? `:${conn.dstPort}` : ''}
                  </div>
                )}
              </td>
              <td style={{ fontFamily: 'var(--mono)', fontSize: '12px' }}>
                {maskIp(conn.srcIp) || '—'}
              </td>
              <td>
                <span class="badge badge-proto">{conn.network.toUpperCase()}</span>
                {conn.source === 'conntrack' && (
                  <span class="badge badge-off" style={{ marginLeft: '4px' }}>CT</span>
                )}
              </td>
              <td>
                <span class={routeToneClass(conn.outbound)} style={{ fontWeight: 500, fontSize: '12.5px' }}>
                  {conn.chains.length > 0 ? conn.chains.join(' → ') : conn.outbound}
                </span>
              </td>
              <td class="ty-muted" style={{ fontSize: '12px', maxWidth: '180px', overflowWrap: 'anywhere' }}>
                {conn.rule || '—'}
              </td>
              <td style={{ textAlign: 'right', fontSize: '12px', whiteSpace: 'nowrap' }}>
                {prettyBytes(conn.download)} / {prettyBytes(conn.upload)}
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
                    aria-label={tr(`Закрыть соединение ${conn.host}`, `Close connection ${conn.host}`)}
                    onClick={() => onCloseConnection(conn.id)}
                  >
                    <IconClose size={13} />
                  </button>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
