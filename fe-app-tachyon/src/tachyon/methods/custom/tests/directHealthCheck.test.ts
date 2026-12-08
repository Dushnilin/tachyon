import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  getConfigSections: vi.fn(),
  getClashApiProxies: vi.fn(),
  getOutboundMetadata: vi.fn(),
  getSubscriptionMetadata: vi.fn(),
  getFptnStatus: vi.fn(),
  canUseDirectClashApi: vi.fn(),
}));

vi.mock('../getConfigSections', () => ({
  getConfigSections: mocks.getConfigSections,
}));

vi.mock('../../shell', () => ({
  TachyonShellMethods: {
    getClashApiProxies: mocks.getClashApiProxies,
    getOutboundMetadata: mocks.getOutboundMetadata,
    getSubscriptionMetadata: mocks.getSubscriptionMetadata,
    getFptnStatus: mocks.getFptnStatus,
  },
}));

vi.mock('../../../../helpers', () => ({
  canUseDirectClashApi: mocks.canUseDirectClashApi,
  getClashHttpUrl: () => 'http://router.example:9090',
  getProxyUrlName: (link?: string) =>
    link?.includes('#') ? decodeURIComponent(link.split('#').pop() || '') : '',
  getProxyUrlTransport: () => undefined,
  formatOutboundType: (type?: string, transport?: string) =>
    transport ? `${type} (${transport.toUpperCase()})` : type || '',
  isCopyableProxyLink: (link?: string) => Boolean(link),
}));

import {
  getDashboardSections,
  resetDirectClashApiState,
} from '../getDashboardSections';
import { ClashAPI, Tachyon } from '../../../types';

function makeProxy(
  type: string,
  options: Partial<ClashAPI.ProxyBase> = {},
): ClashAPI.ProxyBase {
  return {
    type,
    name: options.name || '',
    udp: true,
    history: options.history || [],
    now: options.now,
    all: options.all,
    ...(options.mode ? { mode: options.mode } : {}),
    ...(options.telemetry ? { telemetry: options.telemetry } : {}),
  };
}

describe('system direct HTTP/HTTPS health-check rendering', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetDirectClashApiState();
    mocks.canUseDirectClashApi.mockReturnValue(false);
    mocks.getOutboundMetadata.mockResolvedValue({ success: false });
    mocks.getSubscriptionMetadata.mockResolvedValue({ success: false });
    mocks.getFptnStatus.mockResolvedValue({ success: false });
    vi.stubGlobal('fs', {
      read: vi.fn().mockRejectedValue(new Error('cache miss')),
    });
  });

  it('shows measured ping for direct inside priority balancer when reachable', async () => {
    const configSections: Tachyon.ConfigSection[] = [
      {
        '.name': 'main',
        '.type': 'section',
        enabled: '1',
        action: 'proxy',
        priority_groups: ['prio'],
        priority_group_settings: JSON.stringify({
          prio: {
            name: 'Direct First',
            health_url: 'https://www.gstatic.com/generate_204',
            pin_dashboard: '1',
            levels: [
              {
                id: 'lvl1',
                displayName: 'Direct Tier',
                order: 0,
                direct: true,
                outbounds: ['direct'],
              },
              {
                id: 'lvl2',
                displayName: 'Proxy Tier',
                order: 1,
                outbounds: ['vless-eu'],
              },
            ],
          },
        }),
      },
    ];

    mocks.getConfigSections.mockResolvedValue(configSections);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'sel-main': makeProxy('Selector', {
            now: 'bal-main-prio',
            all: ['bal-main-prio', 'direct', 'vless-eu'],
          }),
          'bal-main-prio': makeProxy('Priority', {
            mode: 'priority',
            now: 'direct',
            all: ['direct', 'vless-eu'],
            telemetry: {
              direct: {
                rtt_ms: 24,
                ewma_rtt_ms: 24,
                quarantined: false,
                loss_penalty_ms: 0,
              },
            },
          }),
          direct: makeProxy('Direct', {
            history: [{ time: '2026-12-08T10:00:00Z', delay: 24 }],
          }),
          'vless-eu': makeProxy('VLESS', {
            history: [{ time: '2026-12-08T10:00:00Z', delay: 65 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const sections = result.data;
    const prio = sections[0].outbounds.find(
      (o) => o.code === 'bal-main-prio' || Boolean(o.priorityInfo),
    );
    const directMember = prio?.priorityInfo?.outbounds.find(
      (m) => m.code === 'direct',
    );
    expect(directMember?.latency).toBe(24);
  });

  it('marks direct inside priority balancer as -1 when history cleared and telemetry quarantined', async () => {
    const configSections: Tachyon.ConfigSection[] = [
      {
        '.name': 'main',
        '.type': 'section',
        enabled: '1',
        action: 'proxy',
        priority_groups: ['prio'],
        priority_group_settings: JSON.stringify({
          prio: {
            name: 'Direct First',
            health_url: 'https://www.gstatic.com/generate_204',
            pin_dashboard: '1',
            levels: [
              {
                id: 'lvl1',
                displayName: 'Direct Tier',
                order: 0,
                direct: true,
                outbounds: ['direct'],
              },
              {
                id: 'lvl2',
                displayName: 'Proxy Tier',
                order: 1,
                outbounds: ['vless-eu'],
              },
            ],
          },
        }),
      },
    ];

    mocks.getConfigSections.mockResolvedValue(configSections);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'sel-main': makeProxy('Selector', {
            now: 'bal-main-prio',
            all: ['bal-main-prio', 'direct', 'vless-eu'],
          }),
          'bal-main-prio': makeProxy('Priority', {
            mode: 'priority',
            now: 'vless-eu',
            all: ['direct', 'vless-eu'],
            telemetry: {
              direct: {
                rtt_ms: 0,
                ewma_rtt_ms: 24,
                quarantined: true,
                loss_penalty_ms: 5000,
              },
            },
          }),
          direct: makeProxy('Direct', { history: [] }),
          'vless-eu': makeProxy('VLESS', {
            history: [{ time: '2026-12-08T10:00:00Z', delay: 65 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const sections = result.data;
    const prio = sections[0].outbounds.find(
      (o) => o.code === 'bal-main-prio' || Boolean(o.priorityInfo),
    );
    const directMember = prio?.priorityInfo?.outbounds.find(
      (m) => m.code === 'direct',
    );
    expect(directMember?.latency).toBe(-1);
  });

  it('exposes latency and runtimeAvailable=true on direct/bypass section when direct proxy responds', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'ByPass',
        '.type': 'section',
        enabled: '1',
        action: 'bypass',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          direct: makeProxy('Direct', {
            history: [{ time: '2026-12-08T10:00:00Z', delay: 19 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const sections = result.data;
    expect(sections[0].latencyTestCode).toBe('direct');
    expect(sections[0].outbounds[0].latency).toBe(19);
    expect(sections[0].outbounds[0].runtimeAvailable).toBe(true);
  });

  it('marks direct/bypass section unavailable when direct fails probe in telemetry', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'ByPass',
        '.type': 'section',
        enabled: '1',
        action: 'direct',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          direct: makeProxy('Direct', {
            history: [],
            telemetry: {
              direct: {
                rtt_ms: 0,
                ewma_rtt_ms: 21,
                quarantined: true,
                loss_penalty_ms: 5000,
              },
            },
          }),
        },
      },
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const sections = result.data;
    expect(sections[0].latencyTestCode).toBe('direct');
    expect(sections[0].outbounds[0].latency).toBe(-1);
    expect(sections[0].outbounds[0].runtimeAvailable).toBe(false);
  });
});
