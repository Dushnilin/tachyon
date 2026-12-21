/* eslint-disable @typescript-eslint/no-explicit-any */
import { describe, it, expect } from 'vitest';
import {
  normalizeConnectionsPayload,
  getConnectionClientSocketKey,
  getConnectionDataSource,
  getConnectionTupleKey,
  mergeCoreAndConntrackConnections,
  getListValues,
  getUrlTestIds,
  getUrlTestTag,
  getDisplayName,
  buildRouteDisplayNames,
  getRoute,
  getRouteDisplayNameByTag,
  getRouteTagFromRule,
  getServerDisplayNameByInboundTag,
  getDeviceName,
  getServerSourceNameByIp,
  getDeviceFilterLabel,
  getSourceCellParts,
  getTargetCellParts,
  getNetwork,
  formatMatchedRuleSummary,
  getRouteTooltip,
  sortConnections,
  normalizeSearchValue,
  getSearchValues,
  isInternalOrRouterConnection,
  filterVisibleConnections,
  MonitoredConnection,
} from '../filters';

describe('monitoring filters and resolution', () => {
  it('normalizes connections payload', () => {
    expect(normalizeConnectionsPayload(null)).toEqual({});
    expect(normalizeConnectionsPayload([])).toEqual({});
    expect(normalizeConnectionsPayload('invalid')).toEqual({});
    expect(normalizeConnectionsPayload({ connections: [] })).toEqual({
      connections: [],
    });
  });

  it('extracts list values correctly', () => {
    expect(getListValues()).toEqual([]);
    expect(getListValues(['a', 'b', ''])).toEqual(['a', 'b']);
    expect(getListValues('one two   three')).toEqual(['one', 'two', 'three']);
  });

  it('determines urltest IDs and tags', () => {
    expect(getUrlTestIds({} as any)).toEqual([]);
    expect(getUrlTestIds({ urltest_enabled: '1' } as any)).toEqual(['urltest']);
    expect(getUrlTestIds({ urltests: ['t1', 't2'] } as any)).toEqual([
      't1',
      't2',
    ]);

    expect(getUrlTestTag('mysection', 'urltest')).toBe('mysection-urltest-out');
    expect(getUrlTestTag('mysection', 'custom')).toBe(
      'mysection-urltest-custom-out',
    );
  });

  it('resolves display name from section', () => {
    expect(
      getDisplayName({
        label: 'Label Name',
        name: 'Raw Name',
        '.name': 's1',
      } as any),
    ).toBe('Label Name');
    expect(getDisplayName({ name: 'Raw Name', '.name': 's1' } as any)).toBe(
      'Raw Name',
    );
    expect(getDisplayName({ '.name': 's1' } as any)).toBe('s1');
  });

  it('builds route display names and resolves tags correctly', () => {
    const { routeDisplayNames, serverDisplayNames } = buildRouteDisplayNames([
      {
        '.name': 'proxy_sec',
        '.type': 'section',
        label: 'My Proxy',
        enabled: '1',
      } as any,
      {
        '.name': 'srv1',
        '.type': 'server',
        label: 'Shadowsocks Inbound',
        enabled: '1',
      } as any,
    ]);

    expect(routeDisplayNames['bypass-out']).toBe('Bypass');
    expect(routeDisplayNames['proxy_sec-out']).toBe('My Proxy');
    expect(serverDisplayNames['server-srv1-in']).toBe('Shadowsocks Inbound');
    expect(serverDisplayNames['srv-srv1']).toBe('Shadowsocks Inbound');
    expect(serverDisplayNames['srv-srv1-inner']).toBe('Shadowsocks Inbound');

    expect(getRouteDisplayNameByTag('bypass-out')).toBe('Bypass');
    expect(getRouteDisplayNameByTag('proxy_sec-1-out')).toBe('My Proxy');
    expect(getRouteDisplayNameByTag('proxy_sec')).toBe('My Proxy');
    expect(getRouteDisplayNameByTag('nonexistent')).toBe('');

    expect(getServerDisplayNameByInboundTag('server-srv1-in')).toBe(
      'Shadowsocks Inbound',
    );
    expect(getServerDisplayNameByInboundTag('srv-srv1')).toBe(
      'Shadowsocks Inbound',
    );
  });

  it('extracts route tag from rule string', () => {
    expect(getRouteTagFromRule('rule => route("proxy_sec-out")')).toBe(
      'proxy_sec-out',
    );
    expect(getRouteTagFromRule("rule => route('bypass-out')")).toBe(
      'bypass-out',
    );
    expect(getRouteTagFromRule('invalid rule')).toBe('');
  });

  it('resolves device names and labels', () => {
    const devices = {
      '192.168.1.50': 'IP: 192.168.1.50 — Smart TV',
      '192.168.1.60': 'Laptop',
      '192.168.1.70': '192.168.1.70',
    };

    expect(getDeviceName('192.168.1.50', devices)).toBe('Smart TV');
    expect(getDeviceName('192.168.1.60', devices)).toBe('Laptop');
    expect(getDeviceName('192.168.1.70', devices)).toBe('');
    expect(getDeviceName('192.168.1.99', devices)).toBe('');

    expect(getDeviceFilterLabel('192.168.1.50', [], devices)).toBe(
      'Smart TV (192.168.1.50)',
    );
    expect(getDeviceFilterLabel('192.168.1.99', [], devices)).toBe(
      '192.168.1.99',
    );
  });

  it('resolves server source name by IP when connection inbound matches a known server', () => {
    buildRouteDisplayNames([
      {
        '.name': 'myserver',
        '.type': 'server',
        label: 'My Inbound Server',
        enabled: '1',
      } as any,
    ]);

    const conn: MonitoredConnection = {
      id: 'conn-1',
      lastSeenAt: Date.now(),
      metadata: {
        sourceIP: '10.0.0.5',
        type: 'mixed/server-myserver-in',
      },
    };

    expect(getServerSourceNameByIp('10.0.0.5', [conn])).toBe(
      'My Inbound Server',
    );
    expect(getServerSourceNameByIp('10.0.0.99', [conn])).toBe('');
  });

  it('formats cell parts for source and target', () => {
    const conn: MonitoredConnection = {
      id: 'c1',
      lastSeenAt: Date.now(),
      metadata: {
        sourceIP: '192.168.1.50',
        destinationIP: '1.1.1.1',
        destinationPort: 443,
        host: 'one.one.one.one',
        network: 'tcp',
      },
      chains: ['proxy_sec'],
    };

    const target = getTargetCellParts(conn);
    expect(target.primary).toBe('one.one.one.one');
    expect(target.searchValue).toContain('1.1.1.1');

    const source = getSourceCellParts(conn, [conn], {
      '192.168.1.50': 'IP: 192.168.1.50 — Smart TV',
    });
    expect(source.primary).toBe('Smart TV');
    expect(source.ip).toBe('192.168.1.50');
    expect(source.copyValue).toBe('Smart TV (192.168.1.50)');

    expect(getNetwork(conn)).toBe('tcp');
  });

  it('sorts connections correctly by tab', () => {
    const conn1: MonitoredConnection = {
      id: '1',
      lastSeenAt: 1000,
      start: '2026-01-01T00:00:00Z',
      closedAt: 5000,
    };
    const conn2: MonitoredConnection = {
      id: '2',
      lastSeenAt: 2000,
      start: '2026-01-01T00:01:00Z',
      closedAt: 3000,
    };

    const sortedActive = sortConnections([conn1, conn2], 'active');
    expect(sortedActive[0].id).toBe('2'); // conn2 started later

    const sortedClosed = sortConnections([conn1, conn2], 'closed');
    expect(sortedClosed[0].id).toBe('1'); // conn1 closed later (5000 vs 3000)
  });

  it('normalizes search value and extracts searchable tokens', () => {
    expect(normalizeSearchValue('  YouTube  COM ')).toBe('youtube com');

    const conn: MonitoredConnection = {
      id: 'conn-search-1',
      lastSeenAt: Date.now(),
      metadata: {
        sourceIP: '192.168.1.10',
        destinationIP: '8.8.8.8',
        destinationPort: 53,
        host: 'dns.google',
        network: 'udp',
      },
    };

    const searchTokens = getSearchValues(conn, [conn], {});
    expect(searchTokens).toContain('conn-search-1');
    expect(searchTokens).toContain('dns.google:53');
    expect(searchTokens).toContain('udp');
  });

  it('filters visible connections based on device, route, and search query', () => {
    buildRouteDisplayNames([
      {
        '.name': 'vpn_sec',
        '.type': 'section',
        label: 'VPN Tunnel',
        enabled: '1',
      } as any,
    ]);

    const activeConns: MonitoredConnection[] = [
      {
        id: '1',
        lastSeenAt: 1000,
        metadata: {
          sourceIP: '192.168.1.100',
          host: 'github.com',
          destinationPort: 443,
          network: 'tcp',
        },
        chains: ['vpn_sec'],
      },
      {
        id: '2',
        lastSeenAt: 1100,
        metadata: {
          sourceIP: '192.168.1.101',
          host: 'google.com',
          destinationPort: 443,
          network: 'tcp',
        },
        chains: ['bypass-out'],
      },
    ];

    // Filter by all
    const all = filterVisibleConnections({
      deviceFilter: 'all',
      routeFilter: 'all',
      searchQuery: '',
      tab: 'active',
      activeConnections: activeConns,
      closedConnections: [],
    });
    expect(all.length).toBe(2);

    // Filter by device
    const deviceFiltered = filterVisibleConnections({
      deviceFilter: '192.168.1.100',
      routeFilter: 'all',
      searchQuery: '',
      tab: 'active',
      activeConnections: activeConns,
      closedConnections: [],
    });
    expect(deviceFiltered.length).toBe(1);
    expect(deviceFiltered[0].id).toBe('1');

    // Filter by route
    const routeFiltered = filterVisibleConnections({
      deviceFilter: 'all',
      routeFilter: 'VPN Tunnel',
      searchQuery: '',
      tab: 'active',
      activeConnections: activeConns,
      closedConnections: [],
    });
    expect(routeFiltered.length).toBe(1);
    expect(routeFiltered[0].id).toBe('1');

    // Filter by search
    const searchFiltered = filterVisibleConnections({
      deviceFilter: 'all',
      routeFilter: 'all',
      searchQuery: 'google',
      tab: 'active',
      activeConnections: activeConns,
      closedConnections: [],
    });
    expect(searchFiltered.length).toBe(1);
    expect(searchFiltered[0].id).toBe('2');
  });

  it.each(['active', 'closed'] as const)(
    'searches session targets instead of candidate rule sets in the %s tab',
    (tab) => {
      const rule =
        'rule_set=[tachyon-community-rutracker_lampa-rs tachyon-community-youtube-rs] => route(desync-out)';
      const connections: MonitoredConnection[] = [
        {
          id: 'dota',
          lastSeenAt: 1000,
          metadata: { host: 'cdn.dota2.net', network: 'tcp' },
          rule,
        },
        {
          id: 'image',
          lastSeenAt: 1000,
          metadata: { host: 'i.ytimg.com', network: 'udp' },
          rulePayload: rule,
        },
        {
          id: 'tracker',
          lastSeenAt: 1000,
          metadata: { host: 'rutracker.net', network: 'tcp' },
          rule,
          rulePayload: rule,
        },
      ];
      const search = (searchQuery: string) =>
        filterVisibleConnections({
          deviceFilter: 'all',
          routeFilter: 'all',
          searchQuery,
          tab,
          activeConnections: tab === 'active' ? connections : [],
          closedConnections: tab === 'closed' ? connections : [],
        })
          .map((connection) => connection.id)
          .sort();

      expect(search('rutracker')).toEqual(['tracker']);
      expect(search('  RuTracker  ')).toEqual(['tracker']);
      expect(search('rutracker.net')).toEqual(['tracker']);
      expect(search('.net')).toEqual(['dota', 'tracker']);
      expect(search('.com')).toEqual(['image']);
      expect(search('rutracker_lampa')).toEqual([]);
      expect(search('community:rutracker_lampa')).toEqual([]);
      expect(search('youtube')).toEqual([]);
      expect(search('')).toEqual(['dota', 'image', 'tracker']);
    },
  );

  it('distinguishes QUIC from plain UDP and builds matched rule tooltips', () => {
    const plainUdp: MonitoredConnection = {
      id: 'u1',
      lastSeenAt: 1000,
      metadata: {
        network: 'udp',
        destinationIP: '8.8.8.8',
        destinationPort: 53,
      },
    };
    const quicByPort443Host: MonitoredConnection = {
      id: 'q1',
      lastSeenAt: 1000,
      metadata: {
        network: 'udp',
        host: 'gemini.google.com',
        destinationPort: 443,
      },
      chains: ['Main-out', 'NL VLESS #1'],
      rule: 'inbound=[tproxy-in tproxy6-in] rule_set=[Main-community-google_ai-rs] => route(Main-out)',
      rulePayload: 'rule_set=Main-community-google_ai-rs',
    };
    const quicByProtocol: MonitoredConnection = {
      id: 'q2',
      lastSeenAt: 1000,
      metadata: {
        network: 'udp',
        protocol: 'quic',
        destinationPort: 8443,
      },
    };

    expect(getNetwork(plainUdp)).toBe('udp');
    expect(getNetwork(quicByPort443Host)).toBe('quic');
    expect(getNetwork(quicByProtocol)).toBe('quic');

    expect(formatMatchedRuleSummary(quicByPort443Host)).toBe(
      'rule_set=community:google_ai',
    );
    const tooltip = getRouteTooltip(quicByPort443Host, 'Main');
    expect(tooltip).toContain('Section: Main');
    expect(tooltip).toContain(
      'Matched condition: rule_set=community:google_ai',
    );
    expect(tooltip).toContain('Node: NL VLESS #1');
  });

  it('filters connections by multiple selected routes, sources, and network protocols', () => {
    buildRouteDisplayNames([
      {
        '.name': 'main',
        '.type': 'section',
        label: 'Main',
        enabled: '1',
      } as any,
      {
        '.name': 'desync_youtube_section',
        '.type': 'section',
        label: 'desync_youtube_section',
        action: 'desync',
        enabled: '1',
      } as any,
    ]);

    const connections: MonitoredConnection[] = [
      {
        id: 'c1',
        lastSeenAt: 1000,
        chains: ['main-out'],
        metadata: {
          network: 'tcp',
          sourceIP: '192.168.1.8',
          host: 'api.telegram.org',
        },
      },
      {
        id: 'c2',
        lastSeenAt: 1000,
        chains: ['desync_youtube_section-out'],
        metadata: {
          network: 'udp',
          sourceIP: '192.168.1.44',
          host: 'www.youtube.com',
          destinationPort: 443,
        },
      },
      {
        id: 'c3',
        lastSeenAt: 1000,
        chains: ['bypass-out'],
        metadata: {
          network: 'tcp',
          sourceIP: 'vless_h',
          host: 'mtalk.google.com',
          destinationPort: 5228,
        },
      },
      {
        id: 'c4',
        lastSeenAt: 1000,
        chains: ['direct-out'],
        metadata: {
          network: 'udp',
          sourceIP: 'vless_h',
          destinationIP: '8.8.8.8',
          destinationPort: 53,
        },
      },
    ];

    const byTwoRoutes = filterVisibleConnections({
      routeFilters: new Set(['Main', 'Bypass']),
      searchQuery: '',
      tab: 'active',
      activeConnections: connections,
      closedConnections: [],
    });
    expect(byTwoRoutes.map((c) => c.id)).toEqual(['c1', 'c3']);

    const byTwoDevices = filterVisibleConnections({
      deviceFilters: ['192.168.1.44', 'vless_h'],
      searchQuery: '',
      tab: 'active',
      activeConnections: connections,
      closedConnections: [],
    });
    expect(byTwoDevices.map((c) => c.id)).toEqual(['c2', 'c3', 'c4']);

    const byQuicAndTcp = filterVisibleConnections({
      networkFilters: new Set(['quic', 'tcp']),
      searchQuery: '',
      tab: 'active',
      activeConnections: connections,
      closedConnections: [],
    });
    expect(byQuicAndTcp.map((c) => c.id)).toEqual(['c1', 'c2', 'c3']);
  });

  it('deduplicates core and conntrack connections by 5-tuple and filters by dataSourceFilter', () => {
    const coreConns = [
      {
        id: 'core-1',
        metadata: {
          network: 'tcp',
          sourceIP: '192.168.1.50',
          sourcePort: '54321',
          destinationIP: '142.250.74.110',
          destinationPort: '443',
          host: 'www.youtube.com',
        },
        chains: ['youtube-out'],
      },
    ];
    const conntrackConns = [
      {
        // Duplicate 5-tuple of core-1 -> must be deduplicated
        id: 'ct:tcp:192.168.1.50:54321:142.250.74.110:443',
        dataSource: 'conntrack' as const,
        metadata: {
          network: 'tcp',
          type: 'conntrack',
          sourceIP: '192.168.1.50',
          sourcePort: '54321',
          destinationIP: '142.250.74.110',
          destinationPort: '443',
        },
        chains: ['direct-out'],
      },
      {
        // Unique conntrack session bypassing core -> must be preserved
        id: 'ct:udp:192.168.1.50:60123:1.1.1.1:443',
        dataSource: 'conntrack' as const,
        metadata: {
          network: 'udp',
          type: 'conntrack',
          sourceIP: '192.168.1.50',
          sourcePort: '60123',
          destinationIP: '1.1.1.1',
          destinationPort: '443',
        },
        chains: ['desync-out'],
      },
    ];

    expect(getConnectionTupleKey(coreConns[0])).toBe(
      'tcp|192.168.1.50|54321|142.250.74.110|443',
    );
    const merged = mergeCoreAndConntrackConnections(coreConns, conntrackConns);
    expect(merged.map((c) => c.id)).toEqual([
      'core-1',
      'ct:udp:192.168.1.50:60123:1.1.1.1:443',
    ]);
    expect(getConnectionDataSource(merged[0])).toBe('core');
    expect(getConnectionDataSource(merged[1])).toBe('conntrack');

    const monitored = merged.map((c, idx) => ({
      ...c,
      id: c.id || String(idx),
      lastSeenAt: 1000,
    }));

    expect(
      filterVisibleConnections({
        dataSourceFilter: 'all',
        searchQuery: '',
        tab: 'active',
        activeConnections: monitored,
        closedConnections: [],
      }).map((c) => c.id),
    ).toEqual(['core-1', 'ct:udp:192.168.1.50:60123:1.1.1.1:443']);

    expect(
      filterVisibleConnections({
        dataSourceFilter: 'core',
        searchQuery: '',
        tab: 'active',
        activeConnections: monitored,
        closedConnections: [],
      }).map((c) => c.id),
    ).toEqual(['core-1']);

    expect(
      filterVisibleConnections({
        dataSourceFilter: 'conntrack',
        searchQuery: '',
        tab: 'active',
        activeConnections: monitored,
        closedConnections: [],
      }).map((c) => c.id),
    ).toEqual(['ct:udp:192.168.1.50:60123:1.1.1.1:443']);
  });

  it('resolves Tachyon 2.0 sel-*/bal-*/desync-* routes above direct and drops FakeIP/4-tuple conntrack ghosts', () => {
    buildRouteDisplayNames([
      {
        '.name': 'meta',
        '.type': 'section',
        label: 'Meta',
        enabled: '1',
        balancer_refs: ['bal_meta_fast'],
        outbound_source_refs: ['src_meta_vless'],
      },
      {
        '.name': 'youtube',
        '.type': 'section',
        label: 'YouTube',
        enabled: '1',
        outbound_source_refs: ['src_yt_desync'],
      },
      {
        '.name': 'bal_meta_fast',
        '.type': 'balancer',
        section: 'meta',
        enabled: '1',
        name: 'Fast',
      },
      {
        '.name': 'src_meta_vless',
        '.type': 'outbound_source',
        enabled: '1',
        name: 'VLESS Finland',
      },
      {
        '.name': 'src_yt_desync',
        '.type': 'outbound_source',
        enabled: '1',
        source_type: 'desync',
        name: 'Desync YT',
      },
    ]);

    expect(getRouteDisplayNameByTag('sel-meta')).toBe('Meta');
    expect(getRouteDisplayNameByTag('bal-meta-bal_meta_fast')).toBe('Meta');
    expect(getRouteDisplayNameByTag('desync-src_yt_desync')).toBe('YouTube');

    // Outermost-first chains with direct tail or empty destinationIP (FakeIP/sniffed)
    const coreInsta = {
      id: 'insta-1',
      chains: ['sel-meta', 'bal-meta-bal_meta_fast', 'direct'],
      metadata: {
        network: 'tcp',
        sourceIP: '192.168.1.50',
        sourcePort: '55111',
        destinationIP: '',
        destinationPort: '443',
        host: 'www.instagram.com',
      },
      rule: 'rule_set=meta => route(sel-meta)',
    };
    expect(getConnectionClientSocketKey(coreInsta)).toBe(
      'tcp|192.168.1.50|55111|443',
    );
    expect(getRoute({ ...coreInsta, lastSeenAt: 1000 })).toBe('Meta');

    const ctFakeIpGhost = {
      id: 'ct:tcp:192.168.1.50:55111:198.18.0.42:443',
      dataSource: 'conntrack' as const,
      chains: ['direct-out'],
      metadata: {
        network: 'tcp',
        type: 'conntrack',
        sourceIP: '192.168.1.50',
        sourcePort: '55111',
        destinationIP: '198.18.0.42',
        destinationPort: '443',
      },
    };
    const ctRealIpDup = {
      id: 'ct:tcp:192.168.1.50:55111:157.240.1.174:443',
      dataSource: 'conntrack' as const,
      chains: ['direct-out'],
      metadata: {
        network: 'tcp',
        type: 'conntrack',
        sourceIP: '192.168.1.50',
        sourcePort: '55111',
        destinationIP: '157.240.1.174',
        destinationPort: '443',
      },
    };
    const merged = mergeCoreAndConntrackConnections(
      [coreInsta],
      [ctFakeIpGhost, ctRealIpDup],
    );
    expect(merged.map((c) => c.id)).toEqual(['insta-1']);
  });

  it('keeps UDP conntrack connections with different destination IPs sharing the same local socket (#460)', () => {
    const coreUdp = {
      id: 'core-udp-1',
      chains: ['Main-out'],
      metadata: {
        network: 'udp',
        sourceIP: '192.168.1.50',
        sourcePort: '54321',
        destinationIP: '1.1.1.1',
        destinationPort: '443',
      },
    };
    const ctOtherDst = {
      id: 'ct:udp:192.168.1.50:54321:8.8.8.8:443',
      dataSource: 'conntrack' as const,
      chains: ['direct-out'],
      metadata: {
        network: 'udp',
        type: 'conntrack',
        sourceIP: '192.168.1.50',
        sourcePort: '54321',
        destinationIP: '8.8.8.8',
        destinationPort: '443',
      },
    };
    const ctSameDst = {
      id: 'ct:udp:192.168.1.50:54321:1.1.1.1:443',
      dataSource: 'conntrack' as const,
      chains: ['direct-out'],
      metadata: {
        network: 'udp',
        type: 'conntrack',
        sourceIP: '192.168.1.50',
        sourcePort: '54321',
        destinationIP: '1.1.1.1',
        destinationPort: '443',
      },
    };
    const merged = mergeCoreAndConntrackConnections(
      [coreUdp],
      [ctOtherDst, ctSameDst],
    );
    expect(merged.map((c) => c.id)).toEqual([
      'core-udp-1',
      'ct:udp:192.168.1.50:54321:8.8.8.8:443',
    ]);
  });

  it('filters connections by explicit direct route when selected in route filters (#492)', () => {
    const directConn = {
      id: 'core-direct-1',
      dataSource: 'core' as const,
      lastSeenAt: 1000,
      chains: ['direct-out'],
      metadata: {
        network: 'tcp',
        sourceIP: '192.168.1.50',
        destinationIP: '1.1.1.1',
        destinationPort: '443',
      },
    };
    const proxyConn = {
      id: 'core-proxy-1',
      dataSource: 'core' as const,
      lastSeenAt: 1000,
      chains: ['sel-Main', 'Main-1-out'],
      metadata: {
        network: 'tcp',
        sourceIP: '192.168.1.50',
        destinationIP: '8.8.8.8',
        destinationPort: '443',
      },
    };

    const filtered = filterVisibleConnections({
      tab: 'active',
      activeConnections: [directConn, proxyConn],
      closedConnections: [],
      routeFilters: new Set(['direct']),
      searchQuery: '',
    });
    expect(filtered.map((c) => c.id)).toEqual(['core-direct-1']);
  });

  it('does not leak shared outbound_source names into routeDisplayNames and normalizes kernel-conntrack to direct', () => {
    const { routeDisplayNames, routeSections } = buildRouteDisplayNames([
      {
        '.name': 'meta',
        '.type': 'section',
        label: 'Meta',
        enabled: '1',
        outbound_source_refs: ['src_shared'],
      },
      {
        '.name': 'youtube',
        '.type': 'section',
        label: 'YouTube',
        enabled: '1',
        outbound_source_refs: ['src_shared'],
      },
      {
        '.name': 'src_shared',
        '.type': 'outbound_source',
        enabled: '1',
        name: 'Shared VLESS Finland',
      },
    ]);

    expect(routeSections.map((s) => s.displayName)).toEqual([
      'YouTube',
      'Meta',
    ]);
    expect(routeDisplayNames['vless-src_shared']).toBeUndefined();

    expect(
      getRoute({
        id: 'c-shared',
        lastSeenAt: 1000,
        chains: ['sel-meta', 'vless-src_shared'],
        metadata: { network: 'tcp', sourceIP: '192.168.1.50' },
      }),
    ).toBe('Meta');

    expect(
      getRoute({
        id: 'ct-raw',
        dataSource: 'conntrack',
        lastSeenAt: 1000,
        chains: ['kernel-conntrack'],
        metadata: {
          network: 'tcp',
          type: 'conntrack',
          sourceIP: '10.121.160.41',
        },
      }),
    ).toBe('direct');
  });

  it('hides unmatched direct/DNS core traffic when hideUnmatchedDirectInCore is set unless explicit direct route filter or explicit direct section exists', () => {
    const resNoDirect = buildRouteDisplayNames([
      {
        '.name': 'main',
        '.type': 'section',
        label: 'Main',
        action: 'proxy',
        enabled: '1',
      },
    ]);
    expect(resNoDirect.hasExplicitDirectSection).toBe(false);

    const coreDirect = {
      id: 'core-direct',
      dataSource: 'core' as const,
      lastSeenAt: 1000,
      chains: ['direct'],
      metadata: { network: 'tcp', sourceIP: '192.168.1.10' },
    };
    const coreDns = {
      id: 'core-dns',
      dataSource: 'core' as const,
      lastSeenAt: 1000,
      chains: ['dns-out'],
      metadata: { network: 'udp', sourceIP: '192.168.1.10' },
    };
    const coreSection = {
      id: 'core-main',
      dataSource: 'core' as const,
      lastSeenAt: 1000,
      chains: ['sel-main'],
      metadata: { network: 'tcp', sourceIP: '192.168.1.10' },
    };

    const hidden = filterVisibleConnections({
      dataSourceFilter: 'core',
      hideUnmatchedDirectInCore: true,
      tab: 'active',
      activeConnections: [coreDirect, coreDns, coreSection],
      closedConnections: [],
      searchQuery: '',
    });
    expect(hidden.map((c) => c.id)).toEqual(['core-main']);

    const explicitFilter = filterVisibleConnections({
      dataSourceFilter: 'core',
      hideUnmatchedDirectInCore: true,
      routeFilters: new Set(['direct']),
      tab: 'active',
      activeConnections: [coreDirect, coreDns, coreSection],
      closedConnections: [],
      searchQuery: '',
    });
    expect(explicitFilter.map((c) => c.id)).toEqual(['core-direct']);

    const resWithDirect = buildRouteDisplayNames([
      {
        '.name': 'main',
        '.type': 'section',
        label: 'Main',
        action: 'proxy',
        enabled: '1',
      },
      {
        '.name': 'direct',
        '.type': 'section',
        label: 'RU Direct',
        enabled: '1',
      },
    ]);
    expect(resWithDirect.hasExplicitDirectSection).toBe(true);
  });

  it('maps runtime_outbound_tag and unique outboundMetadata source owners onto the routing section (e.g. WARPv1_28 -> sec_discord_warp)', () => {
    buildRouteDisplayNames(
      [
        {
          '.name': 'sec_discord_warp',
          '.type': 'section',
          label: 'sec_discord_warp',
          action: 'proxy',
          enabled: '1',
          outbound_source_refs: ['AWARP'],
          runtime_outbound_tag: 'WARPv1_28',
        },
        {
          '.name': 'sec_other',
          '.type': 'section',
          label: 'sec_other',
          action: 'proxy',
          enabled: '1',
          outbound_source_refs: ['SRC_OTHER'],
        },
        {
          '.name': 'AWARP',
          '.type': 'outbound_source',
          source_type: 'amnezia_config',
          enabled: '1',
        },
      ],
      {
        sources: {
          WARPv1_28: 'AWARP',
          'WARPv1_28-alt': 'AWARP',
        },
      },
    );

    const connPrimary = {
      id: 'warp-1',
      dataSource: 'core' as const,
      lastSeenAt: 1000,
      chains: ['WARPv1_28'],
      rule: 'rule_set=trs-discord => route(WARPv1_28)',
      metadata: { network: 'udp', sourceIP: '192.168.1.249' },
    };
    const connAlt = {
      id: 'warp-2',
      dataSource: 'core' as const,
      lastSeenAt: 1000,
      chains: ['WARPv1_28-alt'],
      metadata: { network: 'tcp', sourceIP: '192.168.1.249' },
    };

    expect(getRoute(connPrimary)).toBe('sec_discord_warp');
    expect(getRoute(connAlt)).toBe('sec_discord_warp');

    const filtered = filterVisibleConnections({
      dataSourceFilter: 'core',
      hideUnmatchedDirectInCore: true,
      routeFilters: new Set(['sec_discord_warp']),
      tab: 'active',
      activeConnections: [connPrimary, connAlt],
      closedConnections: [],
      searchQuery: '',
    });
    expect(filtered.map((c) => c.id)).toEqual(['warp-1', 'warp-2']);
  });

  it('hides loopback, service-mixed-in, dns-out and VPS infra endpoints when hideInternalRouterConnections is enabled', () => {
    buildRouteDisplayNames([
      {
        '.name': 'vps_src',
        '.type': 'outbound_source',
        source_type: 'vless',
        enabled: '1',
        server: '198.51.100.77',
        proxy_links: [
          'vless://11111111-1111-1111-1111-111111111111@vps.example.org:443#Node',
        ],
      } as any,
      {
        '.name': 'sec_vpn',
        '.type': 'section',
        label: 'sec_vpn',
        action: 'proxy',
        enabled: '1',
      } as any,
    ]);

    const conns: MonitoredConnection[] = [
      {
        id: 'loopback-bot',
        dataSource: 'core',
        lastSeenAt: 1000,
        chains: ['sec_vpn-out'],
        metadata: {
          network: 'tcp',
          sourceIP: '127.0.0.1',
          inbound: 'service-mixed-in',
          host: 'api.telegram.org',
        },
      },
      {
        id: 'dns-out-flow',
        dataSource: 'core',
        lastSeenAt: 1000,
        chains: ['dns-out'],
        metadata: {
          network: 'udp',
          sourceIP: '192.168.1.50',
          destinationIP: '8.8.8.8',
          type: 'dns',
        },
      },
      {
        id: 'vps-tunnel',
        dataSource: 'core',
        lastSeenAt: 1000,
        chains: ['direct-out'],
        metadata: {
          network: 'tcp',
          sourceIP: '192.168.1.50',
          destinationIP: '198.51.100.77',
          host: 'vps.example.org',
        },
      },
      {
        id: 'client-direct',
        dataSource: 'core',
        lastSeenAt: 1000,
        chains: ['direct-out'],
        metadata: {
          network: 'tcp',
          sourceIP: '192.168.1.50',
          destinationIP: '93.184.216.34',
          host: 'example.com',
        },
      },
      {
        id: 'client-vpn',
        dataSource: 'core',
        lastSeenAt: 1000,
        chains: ['sec_vpn-out'],
        metadata: {
          network: 'tcp',
          sourceIP: '192.168.1.50',
          destinationIP: '162.159.135.42',
          host: 'discord.com',
        },
      },
    ];

    expect(isInternalOrRouterConnection(conns[0])).toBe(true);
    expect(isInternalOrRouterConnection(conns[1])).toBe(true);
    expect(isInternalOrRouterConnection(conns[2])).toBe(true);
    expect(isInternalOrRouterConnection(conns[3])).toBe(false);
    expect(isInternalOrRouterConnection(conns[4])).toBe(false);

    const visibleInAll = filterVisibleConnections({
      dataSourceFilter: 'all',
      hideInternalRouterConnections: true,
      tab: 'active',
      activeConnections: conns,
      closedConnections: [],
      searchQuery: '',
    });
    expect(visibleInAll.map((c) => c.id)).toEqual([
      'client-direct',
      'client-vpn',
    ]);
  });

  it('exposes fakeIP, dnsUpstream, resolvedIP and dnsResolution in target parts and search', () => {
    const fakeIpRemoteConn: MonitoredConnection = {
      id: 'fakeip-remote',
      dataSource: 'core',
      lastSeenAt: 1000,
      chains: ['sec_vpn-out'],
      metadata: {
        network: 'tcp',
        sourceIP: '192.168.1.50',
        destinationIP: '198.18.0.42',
        destinationPort: '443',
        host: 'blocked.example',
        fakeIP: '198.18.0.42',
        dnsUpstream: 'dns-routed',
        dnsResolution: 'remote_proxy',
      },
    };
    const fakeParts = getTargetCellParts(fakeIpRemoteConn);
    expect(fakeParts.destinationIp).toBe('198.18.0.42 (FakeIP)');
    expect(fakeParts.dnsDetail).toContain('DNS: dns-routed');
    expect(fakeParts.dnsDetailTooltip).toContain('198.18.0.42');
    expect(fakeParts.searchValue).toContain('dns-routed');

    const localResolvedConn: MonitoredConnection = {
      id: 'local-resolved',
      dataSource: 'core',
      lastSeenAt: 1000,
      chains: ['sec_vpn-out'],
      metadata: {
        network: 'tcp',
        sourceIP: '192.168.1.50',
        destinationIP: '198.18.0.42',
        destinationPort: '443',
        host: 'resolved.example',
        fakeIP: '198.18.0.42',
        resolvedIP: '93.184.216.34',
        dnsUpstream: 'dns-default',
        dnsResolution: 'local',
      },
    };
    const localParts = getTargetCellParts(localResolvedConn);
    expect(localParts.dnsDetail).toContain('IP: 93.184.216.34');
    expect(localParts.searchValue).toContain('93.184.216.34');
  });
});
