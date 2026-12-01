import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createDnsBlockStatsController } from '../dnsBlockStatsPanel';
import {
  filterVisibleConnections,
  isExcludedRoutingName,
  type MonitoredConnection,
} from '../filters';
import {
  buildMonitoringWindowBar,
  extractClashPayloadFromCoreConnections,
  extractConntrackFromCoreConnections,
  sliceMonitoringWindowRows,
} from '../initController';

const g = globalThis as unknown as {
  document?: Document;
  E?: (
    tag: string,
    attrs?: Record<string, unknown>,
    children?: unknown,
  ) => unknown;
};

const originalDocument = g.document;
const originalE = g.E;

function makeMockNode(tag = 'div'): HTMLElement {
  const attrs: Record<string, string> = {};
  const node = {
    tagName: tag.toUpperCase(),
    className: '',
    hidden: false,
    textContent: '',
    value: '',
    onclick: null as null | (() => void),
    oninput: null as null | (() => void),
    children: [] as unknown[],
    replaceChildren: (...items: unknown[]) => {
      node.children = items;
    },
    setAttribute: (k: string, v: string) => {
      attrs[k] = String(v);
    },
    getAttribute: (k: string) => (k in attrs ? attrs[k] : null),
    contains: () => false,
    classList: {
      toggle: () => false,
      contains: () => false,
    },
  };
  return node as unknown as HTMLElement;
}

describe('Monitoring Performance & Reliability fixes', () => {
  beforeEach(() => {
    const bodyEl = makeMockNode('div');
    g.E = (tag: string) => makeMockNode(tag);
    g.document = {
      hidden: false,
      documentElement: { lang: 'en' },
      querySelector: () => null,
      getElementById: (id: string) =>
        id === 'monitoring-dns-block-stats-body' ? bodyEl : null,
    } as unknown as Document;
  });

  afterEach(() => {
    g.document = originalDocument;
    g.E = originalE;
    vi.restoreAllMocks();
  });

  it('unwraps native Clash connections from /api/core/connections wrapper while rejecting flat-only payloads', () => {
    const nativeConn = {
      id: 'clash-1',
      metadata: {
        network: 'tcp',
        sourceIP: '192.168.1.10',
        sourcePort: '51000',
        destinationIP: '1.1.1.1',
        destinationPort: '443',
        host: 'example.com',
      },
      chains: ['PrimaryNode'],
      rule: 'Match',
      upload: 120,
      download: 240,
      start: '2026-11-29T12:00:00Z',
    };

    const wrapper = {
      connections: [
        {
          id: 'clash-1',
          source: 'core',
          network: 'tcp',
          src_ip: '192.168.1.10',
          dst_ip: '1.1.1.1',
          dst_port: 443,
          host: 'example.com',
          outbound: 'PrimaryNode',
          rule: 'Match',
          upload: 120,
          download: 240,
        },
      ],
      clash: {
        connections: [nativeConn],
        uploadTotal: 120,
        downloadTotal: 240,
      },
      conntrack: [
        {
          id: 'ct-0',
          source: 'conntrack',
          network: 'udp',
          client_ip: '192.168.1.25',
          client_port: '5353',
          target_host: '8.8.8.8',
          target_port: '53',
          chain: 'kernel-conntrack',
          rule: 'nf_conntrack',
          upload: 64,
          download: 64,
        },
      ],
    };

    const extracted = extractClashPayloadFromCoreConnections(wrapper);
    expect(extracted?.connections).toEqual([nativeConn]);

    const conntrack = extractConntrackFromCoreConnections(wrapper);
    expect(conntrack).toHaveLength(1);
    expect(conntrack?.[0]?.id).toBe('ct:udp:192.168.1.25:5353:8.8.8.8:53');
    expect(conntrack?.[0]?.dataSource).toBe('conntrack');
    expect(conntrack?.[0]?.chains).toEqual(['direct-out']);
    expect(conntrack?.[0]?.metadata?.sourceIP).toBe('192.168.1.25');
    expect(conntrack?.[0]?.metadata?.destinationIP).toBe('8.8.8.8');
    expect(
      extractConntrackFromCoreConnections({
        clash: { connections: [] },
        conntrack: [],
      }),
    ).toEqual([]);

    expect(
      extractClashPayloadFromCoreConnections({ connections: [nativeConn] }),
    ).toEqual({ connections: [nativeConn] });

    expect(
      extractClashPayloadFromCoreConnections({
        connections: [wrapper.connections[0]],
      }),
    ).toBeNull();
  });

  it('does not falsely exclude user route sections containing wan/direct substrings', () => {
    expect(isExcludedRoutingName('Taiwan Route')).toBe(false);
    expect(isExcludedRoutingName('My Direct Node')).toBe(false);
    expect(isExcludedRoutingName('block', 'block')).toBe(true);
    expect(isExcludedRoutingName('YandexDns', 'dns')).toBe(true);
  });

  it('skips AdGuard DNS block-stats fetch on mount when blocked panel is inactive', async () => {
    let active = false;
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({
        ok: true,
        period: '24h',
        total_blocked: 7,
        top_domains: [],
        top_clients: [],
        recent_events: [],
      }),
    });

    const ctrl = createDnsBlockStatsController(
      fetchMock as unknown as typeof fetch,
      { isPanelActive: () => active },
    );
    ctrl.mount();
    await Promise.resolve();
    expect(fetchMock).not.toHaveBeenCalled();

    active = true;
    await ctrl.refresh();
    expect(fetchMock).toHaveBeenCalledTimes(1);
    ctrl.unmount();
  });

  it('filters, sorts, and paginates across 10,000 connections while preserving full dataset access and UBUS truncation notice', () => {
    g.E = ((
      tag: string,
      attrs: Record<string, unknown> = {},
      children?: unknown,
    ) => {
      const node = makeMockNode(tag) as unknown as {
        className: string;
        children: unknown[];
        textContent: string;
        onclick: null | (() => void);
      };
      node.className = typeof attrs?.class === 'string' ? attrs.class : '';
      node.onclick =
        typeof attrs?.click === 'function' ? (attrs.click as () => void) : null;
      const list = Array.isArray(children)
        ? children
        : children !== undefined && children !== null
          ? [children]
          : [];
      node.children = list;
      node.textContent = list
        .map((c) =>
          typeof c === 'string'
            ? c
            : String((c as { textContent?: string })?.textContent || ''),
        )
        .join('');
      return node as unknown as HTMLElement;
    }) as typeof g.E;

    const total10k: MonitoredConnection[] = Array.from(
      { length: 10000 },
      (_, idx) => {
        const startSec = 1700000000 + idx;
        return {
          id: `conn-${idx}`,
          dataSource: 'core',
          metadata: {
            network: idx % 2 === 0 ? 'tcp' : 'udp',
            sourceIP:
              idx === 9500 ? '192.168.1.99' : `192.168.1.${(idx % 50) + 1}`,
            sourcePort: String(40000 + (idx % 2000)),
            destinationIP: '93.184.216.34',
            destinationPort: '443',
            host: `svc-${String(idx).padStart(4, '0')}.example.com`,
          },
          chains: [idx === 9500 ? 'SpecialRoute' : 'PrimaryNode'],
          rule: 'Match',
          upload: 100,
          download: 200,
          lastSeenAt: startSec * 1000,
          startedAtMs: startSec * 1000,
          start: new Date(startSec * 1000).toISOString(),
        };
      },
    );

    // Search finds item #9500 even if user only renders 250 default rows initially
    const initialWindow = sliceMonitoringWindowRows(total10k, 250);
    expect(initialWindow).toHaveLength(250);

    const search9500 = filterVisibleConnections({
      activeConnections: total10k,
      closedConnections: [],
      tab: 'active',
      searchQuery: 'svc-9500.example.com',
    });
    expect(search9500.map((c) => c.id)).toEqual(['conn-9500']);

    const routeFiltered = filterVisibleConnections({
      activeConnections: total10k,
      closedConnections: [],
      tab: 'active',
      routeFilters: new Set(['SpecialRoute']),
      searchQuery: '',
    });
    expect(routeFiltered.map((c) => c.id)).toEqual(['conn-9500']);

    const sortedAll = filterVisibleConnections({
      activeConnections: total10k.slice(0, 1000),
      closedConnections: [],
      tab: 'active',
      searchQuery: '',
    });
    expect(sortedAll[0]?.id).toBe('conn-999');
    expect(sortedAll[999]?.id).toBe('conn-0');

    // Pagination +250, Show all (Number.MAX_SAFE_INTEGER persists across live growth), and Collapse
    let limit = 250;
    const bar250 = buildMonitoringWindowBar({
      totalCount: 1000,
      displayedCount: sliceMonitoringWindowRows(sortedAll, limit).length,
      defaultLimit: 250,
      truncated: false,
      onShowMore: () => {
        limit += 250;
      },
      onShowAll: () => {
        limit = Number.MAX_SAFE_INTEGER;
      },
      onCollapse: () => {
        limit = 250;
      },
    }) as unknown as {
      children: Array<{
        className: string;
        textContent: string;
        onclick: (() => void) | null;
      }>;
    } | null;
    expect(bar250).not.toBeNull();
    const btns = bar250!.children.filter((c) => c.onclick);
    expect(btns.map((b) => b.textContent)).toEqual(['+250', 'Show all']);
    btns[0]?.onclick?.();
    expect(limit).toBe(500);
    btns[1]?.onclick?.();
    expect(limit).toBe(Number.MAX_SAFE_INTEGER);

    // Live growth 1000 -> 1010 keeps all 1010 rows visible until Collapse
    const grown1010 = total10k.slice(0, 1010);
    const allShown = sliceMonitoringWindowRows(grown1010, limit);
    expect(allShown).toHaveLength(1010);
    const barExpanded = buildMonitoringWindowBar({
      totalCount: 1010,
      displayedCount: allShown.length,
      defaultLimit: 250,
      truncated: false,
      onShowMore: () => {},
      onShowAll: () => {},
      onCollapse: () => {
        limit = 250;
      },
    }) as unknown as {
      children: Array<{
        className: string;
        textContent: string;
        onclick: (() => void) | null;
      }>;
    } | null;
    expect(barExpanded).not.toBeNull();
    expect(
      barExpanded!.children.some((c) => c.textContent.includes('1010')),
    ).toBe(true);
    barExpanded!.children.find((c) => c.onclick)?.onclick?.();
    expect(limit).toBe(250);

    // Truncated UBUS response must display explicit warning banner even when count <= 250
    const truncatedBar = buildMonitoringWindowBar({
      totalCount: 180,
      displayedCount: 180,
      defaultLimit: 250,
      truncated: true,
      onShowMore: () => {},
      onShowAll: () => {},
      onCollapse: () => {},
    }) as unknown as {
      children: Array<{ className: string; textContent: string }>;
    } | null;
    expect(truncatedBar).not.toBeNull();
    expect(
      truncatedBar!.children.some((c) =>
        c.className.includes('tachyon_monitoring-page__trunc-warn'),
      ),
    ).toBe(true);
  });
});
