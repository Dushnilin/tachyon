import { describe, expect, it } from 'vitest';
import {
  filterVisibleConnections,
  getConnectionInterceptionMode,
  getSelectedNodeLabel,
  getTargetCellParts,
  type MonitoredConnection,
} from '../filters';

function mkConn(
  overrides: Partial<MonitoredConnection> & {
    metadata?: Partial<NonNullable<MonitoredConnection['metadata']>>;
  },
): MonitoredConnection {
  return {
    id: overrides.id || 'c1',
    lastSeenAt: 1000,
    download: 1024,
    upload: 512,
    chains: ['Main', 'VLESS-DE'],
    rule: 'domain_suffix(example.com)',
    rulePayload: 'example.com',
    ...overrides,
    metadata: {
      network: 'tcp',
      inbound: 'tproxy-in',
      sourceIP: '192.168.1.50',
      sourcePort: '51234',
      destinationIP: '93.184.216.34',
      destinationPort: '443',
      host: 'example.com',
      ...overrides.metadata,
    },
  };
}

describe('monitoring active connections display & filters', () => {
  it('shows both domain and real destinationIP in getTargetCellParts', () => {
    const conn = mkConn({ metadata: { destinationPort: '8443' } });
    const target = getTargetCellParts(conn);
    expect(target.primary).toBe('example.com:8443');
    expect(target.destinationIp).toBe('93.184.216.34');
    expect(target.port).toBe('8443');

    const fakeIpConn = mkConn({
      metadata: {
        host: 'api.example.com',
        destinationIP: '198.18.0.12',
        destinationPort: '443',
      },
    });
    expect(getTargetCellParts(fakeIpConn).destinationIp).toBe(
      '198.18.0.12 (FakeIP)',
    );
  });

  it('detects interception mode TProxy / TUN / FakeIP / direct', () => {
    expect(
      getConnectionInterceptionMode(
        mkConn({ metadata: { inbound: 'tproxy-in' } }),
      ),
    ).toBe('TProxy');
    expect(
      getConnectionInterceptionMode(
        mkConn({
          metadata: { inbound: 'tun-in', destinationIP: '198.18.0.5' },
        }),
      ),
    ).toBe('TUN · FakeIP');
    expect(
      getConnectionInterceptionMode(
        mkConn({ id: 'ct:1', dataSource: 'conntrack' }),
      ),
    ).toBe('direct');
  });

  it('extracts selected node label from chains', () => {
    const conn = mkConn({ chains: ['Main', 'VLESS-DE'] });
    expect(getSelectedNodeLabel(conn, 'Main')).toBe('VLESS-DE');
  });

  it('filters by sourceIpFilter and destinationFilter (IP and port)', () => {
    const c1 = mkConn({
      id: 'c1',
      metadata: {
        sourceIP: '192.168.1.50',
        destinationIP: '93.184.216.34',
        destinationPort: '443',
        host: 'example.com',
      },
    });
    const c2 = mkConn({
      id: 'c2',
      metadata: {
        sourceIP: '192.168.1.99',
        destinationIP: '1.1.1.1',
        destinationPort: '853',
        host: 'one.one.one.one',
      },
    });

    const bySource = filterVisibleConnections({
      tab: 'active',
      activeConnections: [c1, c2],
      closedConnections: [],
      searchQuery: '',
      sourceIpFilter: '192.168.1.50',
    });
    expect(bySource.map((c) => c.id)).toEqual(['c1']);

    const byDestPort = filterVisibleConnections({
      tab: 'active',
      activeConnections: [c1, c2],
      closedConnections: [],
      searchQuery: '',
      destinationFilter: ':853',
    });
    expect(byDestPort.map((c) => c.id)).toEqual(['c2']);

    const byDestIp = filterVisibleConnections({
      tab: 'active',
      activeConnections: [c1, c2],
      closedConnections: [],
      searchQuery: '',
      destinationFilter: '93.184.216.34',
    });
    expect(byDestIp.map((c) => c.id)).toEqual(['c1']);
  });
});
