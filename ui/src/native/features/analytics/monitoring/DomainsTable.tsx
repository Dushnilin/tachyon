import { useMemo } from 'preact/hooks';
import { tr } from '../../../i18n';
import {
  formatTimestamp,
  prettyBytes,
  routeToneClass,
  type NormalizedConnection,
} from '../helpers';

interface DomainRow {
  domain: string;
  count: number;
  download: number;
  upload: number;
  outbound: string;
  lastSeenTs: number;
}

export interface DomainsTableProps {
  connections: NormalizedConnection[];
  onSelectDomain?: (domain: string) => void;
}

export function DomainsTable({ connections, onSelectDomain }: DomainsTableProps) {
  const rows = useMemo<DomainRow[]>(() => {
    const map = new Map<string, DomainRow>();
    for (const conn of connections) {
      const domain = conn.host || conn.dstIp || 'unknown';
      const existing = map.get(domain);
      if (existing) {
        existing.count += 1;
        existing.download += conn.download;
        existing.upload += conn.upload;
        if (conn.startTs > existing.lastSeenTs) {
          existing.lastSeenTs = conn.startTs;
          existing.outbound = conn.outbound;
        }
      } else {
        map.set(domain, {
          domain,
          count: 1,
          download: conn.download,
          upload: conn.upload,
          outbound: conn.outbound,
          lastSeenTs: conn.startTs,
        });
      }
    }
    return Array.from(map.values()).sort(
      (a, b) => b.download + b.upload - (a.download + a.upload),
    );
  }, [connections]);

  if (rows.length === 0) {
    return (
      <div class="ty-muted" style={{ padding: '20px', textAlign: 'center', fontSize: '13px' }}>
        {tr('Нет данных по доменам', 'No domain data yet')}
      </div>
    );
  }

  return (
    <div class="tbl-wrap">
      <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
        <thead>
          <tr>
            <th>{tr('Домен / хост', 'Domain / Host')}</th>
            <th style={{ textAlign: 'right' }}>{tr('Запросы', 'Hits')}</th>
            <th style={{ textAlign: 'right' }}>{tr('Трафик', 'Traffic')}</th>
            <th>{tr('Маршрут', 'Route')}</th>
            <th style={{ textAlign: 'right' }}>{tr('Последнее', 'Last seen')}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.domain}>
              <td>
                {onSelectDomain ? (
                  <button
                    type="button"
                    class="btn btn-icon btn-sm"
                    style={{ padding: 0, color: 'var(--text)', fontWeight: 500 }}
                    onClick={() => onSelectDomain(row.domain)}
                  >
                    {row.domain}
                  </button>
                ) : (
                  <span style={{ fontWeight: 500 }}>{row.domain}</span>
                )}
              </td>
              <td style={{ textAlign: 'right' }}>{row.count}</td>
              <td style={{ textAlign: 'right', whiteSpace: 'nowrap', fontSize: '12px' }}>
                {prettyBytes(row.download + row.upload)}
              </td>
              <td>
                <span class={routeToneClass(row.outbound)} style={{ fontSize: '12.5px', fontWeight: 500 }}>
                  {row.outbound}
                </span>
              </td>
              <td style={{ textAlign: 'right', fontSize: '12px' }} class="ty-muted">
                {formatTimestamp(row.lastSeenTs)}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
