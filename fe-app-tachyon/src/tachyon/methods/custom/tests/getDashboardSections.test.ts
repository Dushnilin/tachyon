import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  getConfigSections: vi.fn(),
  getClashApiProxies: vi.fn(),
  getOutboundMetadata: vi.fn(),
  getSubscriptionMetadata: vi.fn(),
  getFptnStatus: vi.fn(),
  canUseDirectClashApi: vi.fn(),
  fsRead: vi.fn(),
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
  getProxyUrlTransport: (_link?: string) => undefined,
  formatOutboundType: (type?: string, transport?: string) =>
    transport ? `${type} (${transport.toUpperCase()})` : type || '',
  isCopyableProxyLink: (link?: string) => Boolean(link),
}));

import {
  applyDashboardServerFilter,
  getDashboardSections,
  resetDirectClashApiState,
  sortOutboundsForDashboard,
} from '../getDashboardSections';
import { ClashAPI, Tachyon } from '../../../types';

function proxy(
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

function proxySection(
  options: Partial<Tachyon.ConfigSection> = {},
): Tachyon.ConfigSection {
  return {
    '.name': 'main',
    '.type': 'section',
    enabled: '1',
    action: 'proxy',
    selector_proxy_links: ['vless://example#one'],
    urltests: ['urltest'],
    urltest_settings: urlTestSettings('urltest', {
      display_name: 'Fastest',
      urltest_filter_mode: 'exclude',
    }),
    ...options,
  };
}

function urlTestSettings(
  id: string,
  settings: Record<string, string> = {},
): string {
  return JSON.stringify({
    [id]: settings,
  });
}

function priorityGroup(
  id: string,
  options: Partial<Tachyon.ConfigSection> = {},
): Tachyon.ConfigSection {
  return {
    '.name': id,
    '.type': 'priority_group',
    section: 'main',
    name: 'Codex Priority',
    health_url: 'https://priority.example/204',
    active_check_interval: '5s',
    check_timeout: '2s',
    recovery_check_interval: '15s',
    pick_fastest: '0',
    switch_to_faster_same_priority: '0',
    fastest_check_interval: '3m',
    interrupt_exist_connections: '1',
    pin_dashboard: '1',
    ...options,
  };
}

function priorityLevel(
  id: string,
  options: Partial<Tachyon.ConfigSection> = {},
): Tachyon.ConfigSection {
  return {
    '.name': id,
    '.type': 'priority_level',
    group: 'pg_main',
    name: 'Germany',
    order: '0',
    detect_server_country: 'flag_emoji',
    regex: ['Included'],
    ...options,
  };
}

const clashProxies: Record<string, ClashAPI.ProxyBase> = {
  'main-out': proxy('Selector', {
    name: 'main-out',
    now: 'main-1-out',
    all: ['main-1-out', 'main-2-out', 'main-3-out', 'main-urltest-out'],
  }),
  'main-urltest-out': proxy('URLTest', {
    name: 'main-urltest-out',
    history: [{ time: '2026-05-27T00:00:00Z', delay: 10 }],
    all: ['main-1-out', 'main-3-out'],
  }),
  'main-1-out': proxy('VLESS', {
    name: 'Included 1',
    history: [{ time: '2026-05-27T00:00:00Z', delay: 100 }],
  }),
  'main-2-out': proxy('VLESS', {
    name: 'Filtered 2',
    history: [{ time: '2026-05-27T00:00:00Z', delay: 200 }],
  }),
  'main-3-out': proxy('VLESS', {
    name: 'Included 3',
    history: [{ time: '2026-05-27T00:00:00Z', delay: 300 }],
  }),
};

describe('getDashboardSections', () => {
  beforeEach(() => {
    resetDirectClashApiState();
    mocks.getConfigSections.mockReset();
    mocks.getClashApiProxies.mockReset();
    mocks.getOutboundMetadata.mockReset();
    mocks.getSubscriptionMetadata.mockReset();
    mocks.canUseDirectClashApi.mockReset();
    mocks.fsRead.mockReset();
    mocks.fsRead.mockRejectedValue(new Error('cache miss'));
    mocks.getOutboundMetadata.mockResolvedValue({ success: false });
    mocks.getSubscriptionMetadata.mockResolvedValue({ success: false });
    vi.stubGlobal('fs', { read: mocks.fsRead });
    vi.stubGlobal('window', undefined);
    vi.stubGlobal('fetch', undefined);

    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: { proxies: clashProxies },
    });
    mocks.canUseDirectClashApi.mockReturnValue(false);
  });

  it('keeps cached proxy data visible and clears its status on live recovery', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);
    mocks.getClashApiProxies.mockResolvedValueOnce({
      success: true,
      data: { proxies: clashProxies, tachyon_cached: true },
    });
    const cached = await getDashboardSections();
    expect(cached.data[0].outbounds.length).toBeGreaterThan(0);
    expect(cached.runtimeCached).toBe(true);
    const live = await getDashboardSections();
    expect(live.runtimeCached).toBe(false);
  });

  it('labels the large response file fallback as a cached snapshot', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);
    mocks.getClashApiProxies.mockResolvedValueOnce({ success: false });
    mocks.fsRead.mockImplementation(async (path: string) => {
      if (path.endsWith('/clash-proxies.json')) {
        return JSON.stringify({ proxies: clashProxies });
      }
      throw new Error('cache miss');
    });
    const cached = await getDashboardSections();
    expect(cached.data[0].outbounds.length).toBeGreaterThan(0);
    expect(cached.runtimeCached).toBe(true);
  });

  it('shows the full selector group by default', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(section.latencyTestCode).toBe('main-out');
    expect(section.latencyTestCodes).toEqual([
      'main-urltest-out',
      'main-1-out',
      'main-2-out',
      'main-3-out',
    ]);
    expect(section.outbounds.map((item) => item.code)).toEqual([
      'main-urltest-out',
      'main-1-out',
      'main-2-out',
      'main-3-out',
    ]);
  });

  it('hides every N/A server when hide_na_servers is enabled', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({ dashboard_hide_na_servers: '1' }),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-1-out',
            all: ['main-1-out', 'main-2-out', 'main-3-out'],
          }),
          'main-1-out': proxy('VLESS', {
            name: 'Included 1',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 100 }],
          }),
          'main-2-out': proxy('VLESS', { name: 'Never tested' }),
          'main-3-out': proxy('VLESS', {
            name: 'Included 3',
            history: [{ time: '2026-05-27T00:00:00Z', delay: -1 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(section.outbounds.map((item) => item.code)).toEqual(['main-1-out']);
  });

  it('preserves unpinned server order after failed probes when sorting is disabled', () => {
    const base = { type: 'VLESS', selected: false, displayName: 'Server' };
    const servers = [
      { ...base, code: 'timeout', latency: -1 },
      { ...base, code: 'slow', latency: 200 },
      { ...base, code: 'offline', latency: 0, runtimeAvailable: false },
      { ...base, code: 'fast', latency: 30 },
      { ...base, code: 'pinned', latency: -1 },
    ];

    const result = sortOutboundsForDashboard(servers, {
      pinnedCode: 'pinned',
      sortMode: 'default',
    });

    expect(result.map((server) => server.code)).toEqual([
      'pinned',
      'timeout',
      'slow',
      'offline',
      'fast',
    ]);
  });

  it('keeps N/A servers visible when hide_na_servers is disabled', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(section.outbounds.map((item) => item.code)).toEqual([
      'main-urltest-out',
      'main-1-out',
      'main-2-out',
      'main-3-out',
    ]);
  });

  it('scopes hide_na_servers to the configuring section and keeps N/A servers visible in other sections', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        '.name': 'main',
        dashboard_hide_na_servers: '1',
      }),
      proxySection({
        '.name': 'other',
        dashboard_hide_na_servers: '0',
      }),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-1-out',
            all: ['main-1-out', 'main-2-out'],
          }),
          'main-1-out': proxy('VLESS', {
            name: 'Main 1',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 100 }],
          }),
          'main-2-out': proxy('VLESS', { name: 'Main 2 untested' }),
          'other-out': proxy('Selector', {
            name: 'other-out',
            now: 'other-1-out',
            all: ['other-1-out', 'other-2-out'],
          }),
          'other-1-out': proxy('VLESS', {
            name: 'Other 1',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 150 }],
          }),
          'other-2-out': proxy('VLESS', { name: 'Other 2 untested' }),
        },
      },
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    expect(result.data).toHaveLength(2);

    const [mainSec, otherSec] = result.data;
    expect(mainSec.outbounds.map((item) => item.code)).toEqual(['main-1-out']);
    expect(otherSec.outbounds.map((item) => item.code)).toEqual([
      'other-urltest-out',
      'other-1-out',
      'other-2-out',
    ]);
  });

  it('does not hide N/A servers if the section configuring hide_na_servers is disabled', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        '.name': 'disabled_sec',
        enabled: '0',
        action: 'fptn',
        dashboard_hide_na_servers: '1',
      }),
      proxySection({
        '.name': 'main',
        enabled: '1',
        dashboard_hide_na_servers: '0',
      }),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-1-out',
            all: ['main-1-out', 'main-2-out'],
          }),
          'main-1-out': proxy('VLESS', {
            name: 'Main 1',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 100 }],
          }),
          'main-2-out': proxy('VLESS', { name: 'Main 2 untested' }),
        },
      },
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    expect(result.data).toHaveLength(1);

    const [mainSec] = result.data;
    expect(mainSec.outbounds.map((item) => item.code)).toEqual([
      'main-urltest-out',
      'main-1-out',
      'main-2-out',
    ]);
  });

  it('hydrates URLTest details from the section cache and Clash API', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          ...clashProxies,
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-urltest-out',
            all: ['main-1-out', 'main-2-out', 'main-3-out', 'main-urltest-out'],
          }),
          'main-urltest-out': proxy('URLTest', {
            name: 'main-urltest-out',
            now: 'main-3-out',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 10 }],
            all: ['main-1-out', 'main-3-out'],
          }),
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: {
            'main-1-out': 'First cached',
            'main-3-out': 'Third cached',
          },
          countries: {},
        },
        urltestGroups: {
          'main-urltest-out': {
            displayName: 'Fastest',
            outbounds: ['main-1-out', 'main-3-out', 'main-2-out'],
            url: 'https://probe.example/204',
            interval: '3m',
            tolerance: 50,
            interrupt_exist_connections: true,
          },
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;
    const urltest = section.outbounds.find(
      (item) => item.code === 'main-urltest-out',
    );

    expect(result.success).toBe(true);
    expect(urltest?.urlTestInfo).toMatchObject({
      code: 'main-urltest-out',
      displayName: 'Fastest',
      url: 'https://probe.example/204',
      interval: '3m',
      tolerance: 50,
      idleTimeout: '30m',
      interruptExistConnections: true,
      selectedCode: 'main-3-out',
      selectedName: 'Third cached',
    });
    expect(urltest?.urlTestInfo?.outbounds.map((item) => item.code)).toEqual([
      'main-3-out',
      'main-1-out',
      'main-2-out',
    ]);
    expect(urltest?.urlTestInfo?.outbounds[0]).toMatchObject({
      displayName: 'Third cached',
      latency: 300,
      type: 'VLESS',
      selected: true,
    });
    expect(urltest?.urlTestInfo?.outbounds[1]).toMatchObject({
      displayName: 'one',
      latency: 100,
      selected: false,
    });
  });

  it('marks URLTest group as manually selected when a hidden child is active in the selector', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-3-out',
            all: ['main-urltest-out'],
          }),
          'main-urltest-out': proxy('URLTest', {
            name: 'main-urltest-out',
            now: 'main-1-out',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 100 }],
            all: ['main-1-out', 'main-3-out'],
          }),
          'main-1-out': clashProxies['main-1-out'],
          'main-3-out': clashProxies['main-3-out'],
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: {
            'main-1-out': 'First server',
            'main-3-out': 'Third server',
          },
          countries: {},
        },
        urltestGroups: {
          'main-urltest-out': {
            displayName: 'Fastest',
            outbounds: ['main-1-out', 'main-3-out'],
          },
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;
    const urltest = section.outbounds.find(
      (item) => item.code === 'main-urltest-out',
    );

    expect(result.success).toBe(true);
    expect(urltest?.selected).toBe(true);
    expect(urltest?.urlTestInfo?.isManualSelection).toBe(true);
    expect(urltest?.urlTestInfo?.selectedCode).toBe('main-3-out');
    expect(urltest?.urlTestInfo?.selectedName).toBe('Third server');
  });

  it('keeps an empty configured URLTest visible when tachyon-core skipped the group', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        urltest_settings: urlTestSettings('urltest', {
          display_name: 'Empty URLTest',
          urltest_filter_mode: 'include',
        }),
      }),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-1-out',
            all: ['main-1-out'],
          }),
          'main-1-out': clashProxies['main-1-out'],
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        urltestGroups: {
          'main-urltest-out': {
            displayName: 'Empty URLTest',
            outbounds: [],
            url: 'https://probe.example/204',
            interval: '3m',
            tolerance: 50,
          },
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;
    const urltest = section.outbounds.find(
      (item) => item.code === 'main-urltest-out',
    );

    expect(result.success).toBe(true);
    expect(section.outbounds.map((item) => item.code)).toEqual([
      'main-urltest-out',
      'main-1-out',
    ]);
    expect(urltest).toMatchObject({
      displayName: 'Empty URLTest',
      type: 'URLTest',
      runtimeAvailable: false,
    });
    expect(urltest?.urlTestInfo?.selectedName).toBeUndefined();
    expect(urltest?.urlTestInfo?.outbounds).toEqual([]);
  });

  it('hydrates Priority dashboard details from config, cache and Clash API', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({ urltests: [], urltest_settings: undefined }),
      priorityGroup('pg_main'),
      priorityLevel('pl_de', {
        name: 'Germany',
        order: '0',
        detect_server_country: 'country_is',
      }),
      priorityLevel('pl_nl', {
        name: 'Netherlands',
        order: '1',
        regex: ['Filtered'],
      }),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          ...clashProxies,
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-priority-pg_main-out',
            all: ['main-1-out', 'main-2-out', 'main-priority-pg_main-out'],
          }),
          'main-priority-pg_main-out': proxy('Selector', {
            name: 'main-priority-pg_main-out',
            now: 'main-2-out',
            all: ['main-2-out', 'main-1-out'],
          }),
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: {
            'main-1-out': 'First cached',
            'main-2-out': 'Second cached',
          },
          countries: { 'main-2-out': 'DE' },
        },
        priorityGroups: {
          'main-priority-pg_main-out': {
            displayName: 'Codex Priority',
            health_url: 'https://priority.example/204',
            active_check_interval: '5s',
            check_timeout: '2s',
            recovery_check_interval: '15s',
            pick_fastest: false,
            switch_to_faster_same_priority: false,
            interrupt_exist_connections: true,
            outbounds: ['main-2-out', 'main-1-out'],
            levels: [
              {
                id: 'pl_de',
                displayName: 'Germany',
                order: 0,
                outbounds: ['main-2-out'],
              },
              {
                id: 'pl_nl',
                displayName: 'Netherlands',
                order: 1,
                outbounds: ['main-1-out'],
              },
            ],
          },
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;
    const priority = section.outbounds.find(
      (item) => item.code === 'main-priority-pg_main-out',
    );

    expect(result.success).toBe(true);
    expect(priority).toMatchObject({
      displayName: 'Codex Priority',
      type: 'Priority',
      selected: true,
    });
    expect(priority?.priorityInfo).toMatchObject({
      selectedCode: 'main-2-out',
      selectedName: 'Second cached',
      healthUrl: 'https://priority.example/204',
      activeCheckInterval: '5s',
      checkTimeout: '2s',
      recoveryCheckInterval: '15s',
      pickFastest: false,
      interruptExistConnections: true,
    });
    expect(
      priority?.priorityInfo?.outbounds.map((item) => ({
        code: item.code,
        levelIndex: item.levelIndex,
        levelName: item.levelName,
        selected: item.selected,
        country: item.country,
      })),
    ).toEqual([
      {
        code: 'main-2-out',
        levelIndex: 0,
        levelName: 'Germany',
        selected: true,
        country: 'DE',
      },
      {
        code: 'main-1-out',
        levelIndex: 1,
        levelName: 'Netherlands',
        selected: false,
        country: undefined,
      },
    ]);
  });

  it('keeps an empty Priority group visible when tachyon-core skipped the selector', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        selector_proxy_links: [],
        urltests: [],
        urltest_settings: undefined,
      }),
      priorityGroup('pg_empty', { name: 'Empty Priority' }),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: { proxies: {} },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        priorityGroups: {
          'main-priority-pg_empty-out': {
            displayName: 'Empty Priority',
            outbounds: [],
            levels: [],
            interrupt_exist_connections: true,
          },
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;
    const priority = section.outbounds.find(
      (item) => item.code === 'main-priority-pg_empty-out',
    );

    expect(result.success).toBe(true);
    expect(section.outbounds.map((item) => item.code)).toEqual([
      'main-priority-pg_empty-out',
    ]);
    expect(priority).toMatchObject({
      displayName: 'Empty Priority',
      type: 'Priority',
      runtimeAvailable: false,
      latency: 0,
    });
    expect(priority?.priorityInfo?.selectedName).toBeUndefined();
    expect(priority?.priorityInfo?.outbounds).toEqual([]);
  });

  it('keeps legacy URLTest sections compatible before migration', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        urltests: undefined,
        urltest_settings: undefined,
        urltest_enabled: '1',
        urltest_filter_mode: 'exclude',
      }),
    ]);

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(section.outbounds.map((item) => item.code)).toEqual([
      'main-urltest-out',
      'main-1-out',
      'main-2-out',
      'main-3-out',
    ]);
    expect(section.outbounds[0].displayName).toBe('Fastest');
  });

  it('supports multiple configured URLTest groups', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        urltests: undefined,
        urltest_settings: undefined,
      }),
      {
        '.name': 'cfg010001',
        '.type': 'urltest',
        section: 'main',
        name: 'Fast group',
      },
      {
        '.name': 'cfg010002',
        '.type': 'urltest',
        section: 'main',
        name: 'Stable group',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          ...clashProxies,
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-urltest-cfg010001-out',
            all: [
              'main-1-out',
              'main-urltest-cfg010002-out',
              'main-2-out',
              'main-urltest-cfg010001-out',
            ],
          }),
          'main-urltest-cfg010001-out': proxy('URLTest', {
            name: 'main-urltest-cfg010001-out',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 10 }],
            all: ['main-1-out'],
          }),
          'main-urltest-cfg010002-out': proxy('URLTest', {
            name: 'main-urltest-cfg010002-out',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 50 }],
            all: ['main-2-out'],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(section.outbounds.map((item) => item.code)).toEqual([
      'main-urltest-cfg010001-out',
      'main-urltest-cfg010002-out',
      'main-1-out',
      'main-2-out',
    ]);
    expect(section.outbounds.map((item) => item.displayName)).toEqual([
      'Fast group',
      'Stable group',
      'one',
      'Filtered 2',
    ]);
  });

  it('keeps non-built-in URLTest groups in selector order when latency sorting is disabled', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-2-out',
            all: [
              'main-2-out',
              'main-provider-urltest-out',
              'main-1-out',
              'main-urltest-out',
            ],
          }),
          'main-urltest-out': proxy('URLTest', {
            name: 'main-urltest-out',
            history: [{ time: '2026-06-11T00:00:00Z', delay: 10 }],
            all: ['main-2-out', 'main-1-out'],
          }),
          'main-provider-urltest-out': proxy('URLTest', {
            name: 'Provider URLTest',
            history: [{ time: '2026-06-11T00:00:00Z', delay: 150 }],
            all: ['provider-hidden-1-out'],
          }),
          'main-1-out': proxy('VLESS', {
            name: 'Fast leaf',
            history: [{ time: '2026-06-11T00:00:00Z', delay: 100 }],
          }),
          'main-2-out': proxy('VLESS', {
            name: 'Slow leaf',
            history: [{ time: '2026-06-11T00:00:00Z', delay: 300 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(section.latencyTestCodes).toEqual([
      'main-urltest-out',
      'main-2-out',
      'main-provider-urltest-out',
      'main-1-out',
    ]);
    expect(section.outbounds.map((item) => item.code)).toEqual([
      'main-urltest-out',
      'main-2-out',
      'main-provider-urltest-out',
      'main-1-out',
    ]);
  });

  it('sorts outbounds by latency only when enabled and does not prioritize URLTest groups except Fastest', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({ sort_by_latency: '1' }),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-2-out',
            all: [
              'main-2-out',
              'main-provider-urltest-out',
              'main-1-out',
              'main-urltest-out',
            ],
          }),
          'main-urltest-out': proxy('URLTest', {
            name: 'main-urltest-out',
            history: [{ time: '2026-06-11T00:00:00Z', delay: 10 }],
            all: ['main-2-out', 'main-1-out'],
          }),
          'main-provider-urltest-out': proxy('URLTest', {
            name: 'Provider URLTest',
            history: [{ time: '2026-06-11T00:00:00Z', delay: 150 }],
            all: ['provider-hidden-1-out'],
          }),
          'main-1-out': proxy('VLESS', {
            name: 'Fast leaf',
            history: [{ time: '2026-06-11T00:00:00Z', delay: 100 }],
          }),
          'main-2-out': proxy('VLESS', {
            name: 'Slow leaf',
            history: [{ time: '2026-06-11T00:00:00Z', delay: 300 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(section.latencyTestCodes).toEqual([
      'main-urltest-out',
      'main-1-out',
      'main-provider-urltest-out',
      'main-2-out',
    ]);
    expect(section.outbounds.map((item) => item.code)).toEqual([
      'main-urltest-out',
      'main-1-out',
      'main-provider-urltest-out',
      'main-2-out',
    ]);
  });

  it('sorts an unpinned configured URLTest group by latency', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        sort_by_latency: '1',
        urltest_settings: urlTestSettings('urltest', {
          display_name: 'Fastest',
          pin_dashboard: '0',
        }),
      }),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-2-out',
            all: ['main-2-out', 'main-1-out', 'main-urltest-out'],
          }),
          'main-urltest-out': proxy('URLTest', {
            name: 'main-urltest-out',
            history: [{ time: '2026-06-11T00:00:00Z', delay: 250 }],
            all: ['main-2-out', 'main-1-out'],
          }),
          'main-1-out': proxy('VLESS', {
            name: 'Fast leaf',
            history: [{ time: '2026-06-11T00:00:00Z', delay: 100 }],
          }),
          'main-2-out': proxy('VLESS', {
            name: 'Slow leaf',
            history: [{ time: '2026-06-11T00:00:00Z', delay: 300 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(section.outbounds.map((item) => item.code)).toEqual([
      'main-1-out',
      'main-urltest-out',
      'main-2-out',
    ]);
  });

  it('does not expose flag-emoji detected countries on dashboard outbounds', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        urltest_settings: urlTestSettings('urltest', {
          display_name: 'Fastest',
          urltest_filter_mode: 'exclude',
          detect_server_country: 'flag_emoji',
        }),
      }),
    ]);
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: {},
          countries: { 'main-1-out': 'US' },
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(
      section.outbounds.find((item) => item.code === 'main-1-out')?.country,
    ).toBeUndefined();
  });

  it('exposes country.is detected countries on dashboard outbounds', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        urltest_settings: urlTestSettings('urltest', {
          display_name: 'Fastest',
          urltest_filter_mode: 'exclude',
          detect_server_country: 'country_is',
        }),
      }),
    ]);
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: {},
          countries: { 'main-1-out': 'US' },
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(
      section.outbounds.find((item) => item.code === 'main-1-out')?.country,
    ).toBe('US');
  });

  it('ignores legacy link refs without a resolved proxy link', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        subscription_urls: ['https://subscription.example/list'],
      }),
    ]);
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        links: {},
        linkRefs: {
          'main-2-out': {
            sourceSection: 'main-subscription-1',
            sourceIndex: 1,
          },
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;
    const subscriptionOutbound = section.outbounds.find(
      (item) => item.code === 'main-2-out',
    );

    expect(result.success).toBe(true);
    expect(subscriptionOutbound?.link).toBe('');
    expect(subscriptionOutbound?.canCopyLink).toBe(false);
  });

  it('uses cached subscription links without a click-time backend lookup', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        subscription_urls: ['https://subscription.example/list'],
      }),
    ]);
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: { 'main-2-out': 'Provider Subscription' },
          countries: {},
        },
        links: {
          'main-2-out':
            'vless://00000000-0000-4000-8000-000000000002@example.com:443#Subscription',
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;
    const subscriptionOutbound = section.outbounds.find(
      (item) => item.code === 'main-2-out',
    );

    expect(result.success).toBe(true);
    expect(subscriptionOutbound?.link).toBe(
      'vless://00000000-0000-4000-8000-000000000002@example.com:443#Subscription',
    );
    expect(subscriptionOutbound?.displayName).toBe('Provider Subscription');
    expect(subscriptionOutbound?.canCopyLink).toBe(true);
  });

  it('does not expose countries when URLTest filtering is set to all servers', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        urltest_settings: urlTestSettings('urltest', {
          display_name: 'Fastest',
          detect_server_country: 'country_is',
          urltest_filter_mode: 'disabled',
        }),
      }),
    ]);
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: {},
          countries: { 'main-1-out': 'US' },
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(section.latencyTestCode).toBe('main-out');
    expect(section.latencyTestCodes).toEqual([
      'main-urltest-out',
      'main-1-out',
      'main-2-out',
      'main-3-out',
    ]);
    expect(section.outbounds.map((item) => item.code)).toContain('main-2-out');
    expect(
      section.outbounds.find((item) => item.code === 'main-1-out')?.country,
    ).toBeUndefined();
  });

  it('uses allocated tags for section names that collide with system tags', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        '.name': 'direct',
        urltests: [],
        urltest_settings: undefined,
        urltest_enabled: '0',
      }),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'direct-out-1': proxy('Selector', {
            name: 'direct-out-1',
            now: 'direct-1-out',
            all: ['direct-1-out'],
          }),
          'direct-1-out': proxy('VLESS', {
            name: 'Direct manual',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 100 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(section.code).toBe('direct-out-1');
    expect(section.outbounds.map((item) => item.code)).toEqual([
      'direct-1-out',
    ]);
  });

  it('shows legacy VPN interface sections as a Connection selector group', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'AWG',
        '.type': 'section',
        enabled: '1',
        action: 'vpn',
        interface: 'awg1',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'AWG-out': proxy('Selector', {
            name: 'AWG-out',
            now: 'AWG-interface-1-out',
            all: ['AWG-interface-1-out'],
          }),
          'AWG-interface-1-out': proxy('Direct', {
            name: 'awg1',
            history: [{ time: '2026-06-07T00:00:00Z', delay: 445 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(section.action).toBe('vpn');
    expect(section.withTagSelect).toBe(true);
    expect(section.proxyConfigType).toBe('interface');
    expect(section.outbounds[0]).toMatchObject({
      code: 'AWG-interface-1-out',
      displayName: 'awg1',
      selected: true,
    });
  });

  it('hydrates migrated interface children into the Connection selector group', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'AWG',
        '.type': 'section',
        enabled: '1',
        action: 'connection',
      },
      {
        '.name': 'cfg01',
        '.type': 'section_interface',
        section: 'AWG',
        name: 'awg1',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'AWG-out': proxy('Selector', {
            name: 'AWG-out',
            now: 'AWG-interface-1-out',
            all: ['AWG-interface-1-out'],
          }),
          'AWG-interface-1-out': proxy('Direct', {
            name: 'awg1',
            history: [{ time: '2026-07-13T00:00:00Z', delay: 445 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    const [section] = result.data;

    expect(result.success).toBe(true);
    expect(section.code).toBe('AWG-out');
    expect(section.withTagSelect).toBe(true);
    expect(section.proxyConfigType).toBe('interface');
    expect(section.outbounds[0]).toMatchObject({
      code: 'AWG-interface-1-out',
      displayName: 'awg1',
      selected: true,
    });
  });

  it('exposes Desync sections on the dashboard as service cards', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection(),
      {
        '.name': 'dpi',
        '.type': 'section',
        enabled: '1',
        action: 'desync',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          ...clashProxies,
          'dpi-out': proxy('Socks', {
            name: 'dpi-out',
            history: [{ time: '2026-06-10T00:00:00Z', delay: 20 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();

    expect(result.success).toBe(true);
    expect(result.data.map((section) => section.sectionName)).toEqual([
      'main',
      'dpi',
    ]);
  });

  it('exposes single-endpoint protocol sections (Mieru, AnyTLS, Snell, MASQUE, OpenVPN) on the dashboard', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'mieru_sec',
        '.type': 'section',
        enabled: '1',
        action: 'mieru',
      },
      {
        '.name': 'anytls_sec',
        '.type': 'section',
        enabled: '1',
        action: 'anytls',
      },
      {
        '.name': 'snell_sec',
        '.type': 'section',
        enabled: '1',
        action: 'snell',
      },
      {
        '.name': 'masque_sec',
        '.type': 'section',
        enabled: '1',
        action: 'masque',
      },
      {
        '.name': 'openvpn_sec',
        '.type': 'section',
        enabled: '1',
        action: 'openvpn',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'mieru_sec-out': proxy('Mieru', {
            name: 'mieru_sec-out',
            history: [{ time: '2026-09-09T00:00:00Z', delay: 42 }],
          }),
          'anytls_sec-out': proxy('AnyTLS', {
            name: 'anytls_sec-out',
            history: [{ time: '2026-09-09T00:00:00Z', delay: 60 }],
          }),
          'snell_sec-out': proxy('Snell', {
            name: 'snell_sec-out',
            history: [{ time: '2026-09-09T00:00:00Z', delay: 70 }],
          }),
          'masque_sec-out': proxy('MASQUE', {
            name: 'masque_sec-out',
            history: [{ time: '2026-09-09T00:00:00Z', delay: 80 }],
          }),
          'openvpn_sec-out': proxy('OpenVPN', {
            name: 'openvpn_sec-out',
            history: [{ time: '2026-09-09T00:00:00Z', delay: 90 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();

    expect(result.success).toBe(true);
    expect(result.data.map((s) => s.sectionName)).toEqual([
      'mieru_sec',
      'anytls_sec',
      'snell_sec',
      'masque_sec',
      'openvpn_sec',
    ]);
    expect(result.data[0].outbounds[0]).toMatchObject({
      code: 'mieru_sec-out',
      displayName: 'Mieru',
      type: 'Mieru',
      latency: 42,
      runtimeAvailable: true,
    });
    expect(result.data[1].outbounds[0]).toMatchObject({
      code: 'anytls_sec-out',
      displayName: 'AnyTLS',
      type: 'AnyTLS',
      latency: 60,
      runtimeAvailable: true,
    });
  });

  it('fetches Clash API proxies directly in the browser to avoid rpcd output limits', async () => {
    mocks.getConfigSections.mockResolvedValue([
      { '.name': 'settings', '.type': 'settings', yacd_secret_key: 'secret' },
      proxySection(),
    ]);
    mocks.canUseDirectClashApi.mockReturnValue(true);
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: () => Promise.resolve({ proxies: clashProxies }),
    });

    vi.stubGlobal('window', { location: { hostname: 'router.example' } });
    vi.stubGlobal('fetch', fetchMock);

    const result = await getDashboardSections();

    expect(result.success).toBe(true);
    expect(fetchMock).toHaveBeenCalledWith(
      'http://router.example:9090/proxies',
      expect.objectContaining({
        headers: { Authorization: 'Bearer secret' },
        signal: expect.anything(),
      }),
    );
    expect(mocks.getClashApiProxies).not.toHaveBeenCalled();
  });

  it('uses rpcd fallback when direct Clash API access times out', async () => {
    vi.useFakeTimers();

    try {
      mocks.getConfigSections.mockResolvedValue([proxySection()]);
      mocks.canUseDirectClashApi.mockReturnValue(true);
      const fetchMock = vi.fn(
        (_url: string, options?: RequestInit) =>
          new Promise<Response>((_resolve, reject) => {
            options?.signal?.addEventListener('abort', () =>
              reject(new Error('aborted')),
            );
          }),
      );

      vi.stubGlobal('fetch', fetchMock);

      const resultPromise = getDashboardSections();
      await vi.advanceTimersByTimeAsync(5000);
      const result = await resultPromise;

      expect(result.success).toBe(true);
      expect(mocks.getClashApiProxies).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('uses rpcd fallback when direct Clash API access is unsafe', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: () => Promise.resolve({ proxies: clashProxies }),
    });

    vi.stubGlobal('window', {
      location: { hostname: 'router.example', protocol: 'https:' },
    });
    vi.stubGlobal('fetch', fetchMock);

    const result = await getDashboardSections();

    expect(result.success).toBe(true);
    expect(fetchMock).not.toHaveBeenCalled();
    expect(mocks.getClashApiProxies).toHaveBeenCalledTimes(1);
  });

  it('resolves outbound prefix and cleans displayName from metadata and subscription settings', async () => {
    const sec = proxySection();
    sec.subscription_urls = ['https://example.com/sub.txt'];
    sec.subscription_url_settings = JSON.stringify({
      'https://example.com/sub.txt': {
        prefix_nodes: '1',
        node_prefix: 'Geodema Network',
      },
    });

    mocks.getConfigSections.mockResolvedValue([sec]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          ...clashProxies,
          'main-3-out': proxy('VLESS', {
            name: 'Geodema Network 🇫🇷 France',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 158 }],
          }),
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: {
            'main-3-out': 'Geodema Network 🇫🇷 France',
          },
          prefixes: {
            'main-3-out': 'Geodema Network',
          },
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;
    const outbound = section.outbounds.find(
      (item) => item.code === 'main-3-out',
    );

    expect(result.success).toBe(true);
    expect(outbound).toBeDefined();
    expect(outbound?.prefix).toBe('Geodema Network');
    expect(outbound?.displayName).toBe('🇫🇷 France');
  });

  it('returns FPTN section as a connection with servers and urltest on dashboard', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'fptn_sec',
        '.type': 'section',
        enabled: '1',
        action: 'fptn',
        access_token: 'test_token',
      },
    ]);
    // The backend now expands the token itself: the section tag is a selector
    // (the Clash API rejects a group switch against a urltest group with 400
    // "Must be a Selector"), members sit under `<tag>/<name>` exactly like the
    // core's own expansion, and the auto urltest group carries the section
    // cache's `-urltest-out` tag.
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'fptn_sec-out': proxy('Selector', {
            name: 'fptn_sec-out',
            now: 'fptn_sec-urltest-out',
            all: [
              'fptn_sec-urltest-out',
              'fptn_sec-out/Node-1',
              'fptn_sec-out/Node-2',
            ],
          }),
          'fptn_sec-urltest-out': proxy('URLTest', {
            name: 'fptn_sec-urltest-out',
            now: 'fptn_sec-out/Node-1',
            all: ['fptn_sec-out/Node-1', 'fptn_sec-out/Node-2'],
          }),
          'fptn_sec-out/Node-1': proxy('FPTN', {
            name: 'fptn_sec-out/Node-1',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 42 }],
          }),
          'fptn_sec-out/Node-2': proxy('FPTN', {
            name: 'fptn_sec-out/Node-2',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 84 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();

    expect(result.success).toBe(true);
    expect(result.data).toHaveLength(1);
    expect(result.data[0].sectionName).toBe('fptn_sec');
    expect(result.data[0].action).toBe('fptn');
    expect(result.data[0].withTagSelect).toBe(true);
    expect(result.data[0].proxyConfigType).toBe('selector');
    expect(result.data[0].serviceStatus).toBeUndefined();
    expect(result.data[0].outbounds.map((item) => item.code)).toEqual([
      'fptn_sec-urltest-out',
      'fptn_sec-out/Node-1',
      'fptn_sec-out/Node-2',
    ]);
    const firstNode = result.data[0].outbounds.find(
      (item) => item.code === 'fptn_sec-out/Node-1',
    );
    expect(firstNode?.displayName).toBe('Node-1');
    expect(firstNode?.prefix).toBe('fptn_sec-out');
  });

  it('excludes hidden outbound tags from dashboard section cards even if present in selector', async () => {
    const sec = proxySection();
    mocks.getConfigSections.mockResolvedValue([sec]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'main-out': proxy('Selector', {
            all: ['main-urltest-out', 'proxy-hidden-1', 'proxy-visible-2'],
            now: 'main-urltest-out',
          }),
          'main-urltest-out': proxy('URLTest', {
            all: ['proxy-hidden-1', 'proxy-visible-2'],
            now: 'proxy-visible-2',
          }),
          'proxy-hidden-1': proxy('VLESS', {
            name: 'Hidden Member Node',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 120 }],
          }),
          'proxy-visible-2': proxy('VLESS', {
            name: 'Visible Node',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 200 }],
          }),
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        hiddenOutboundTags: {
          'proxy-hidden-1': true,
        },
        links: {
          'proxy-hidden-1': 'vless://hidden',
          'proxy-visible-2': 'vless://visible',
        },
      }),
    );

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const [section] = result.data;
    const codes = section.outbounds.map((item) => item.code);
    expect(codes).toContain('main-urltest-out');
    expect(codes).toContain('proxy-visible-2');
    expect(codes).not.toContain('proxy-hidden-1');
  });

  it('marks a quarantined section with configError from the runtime errors file', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection(),
      proxySection({ '.name': 'other' }),
    ]);
    // The runtime writes a flat { section: reason } map when tachyon-core rejects
    // a section and init-config quarantines it; a missing file means every
    // section loaded fine.
    mocks.fsRead.mockImplementation((path: string) =>
      path.includes('section-errors')
        ? Promise.resolve(
            JSON.stringify({ main: 'outbounds[1]: missing required field' }),
          )
        : Promise.reject(new Error('cache miss')),
    );

    const result = await getDashboardSections();

    expect(result.success).toBe(true);
    expect(result.data[0].configError).toBe(
      'outbounds[1]: missing required field',
    );
    expect(result.data[1].configError).toBeUndefined();
  });

  it('leaves configError unset when the runtime errors file is absent', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);

    const result = await getDashboardSections();

    expect(result.success).toBe(true);
    expect(result.data[0].configError).toBeUndefined();
  });

  it('falls back to fs.read_direct when fs.read fails on large section-cache files (>256 KB)', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);
    const fsReadDirect = vi.fn().mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          transports: { 'main-1-out': 'xhttp' },
          details: { 'main-1-out': 'packet-up+xmux' },
        },
      }),
    );
    vi.stubGlobal('fs', {
      read: mocks.fsRead,
      read_direct: fsReadDirect,
    });

    const result = await getDashboardSections();

    expect(result.success).toBe(true);
    expect(fsReadDirect).toHaveBeenCalledWith(
      '/var/run/tachyon/section-cache/main.json',
      'text',
    );
    const node = result.data[0].outbounds.find((o) => o.code === 'main-1-out');
    expect(node?.transport).toBe('xhttp');
    expect(node?.details).toBe('packet-up+xmux');
  });

  it('exposes dashboardSettings and sorts outbounds by country_latency', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.type': 'settings',
        '.name': 'settings',
        dashboard_country_grouping: 'chips',
        dashboard_sort_mode: 'country_latency',
        dashboard_hover_freeze: '1',
      },
      proxySection({
        sort_by_latency: '1',
        selector_proxy_links: [
          'vless://de2@1.1.1.1:443#%F0%9F%87%A9%F0%9F%87%AA%20Germany%2002',
          'vless://de1@1.1.1.2:443#%F0%9F%87%A9%F0%9F%87%AA%20Germany%2001',
          'vless://nl1@1.1.1.3:443#%F0%9F%87%B3%F0%9F%87%B1%20Netherlands%2001',
        ],
      }),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'main-1-out': {
            name: '🇩🇪 Germany 02',
            type: 'Vless',
            history: [{ time: '2026', delay: 100 }],
            all: [],
            now: '',
          },
          'main-2-out': {
            name: '🇩🇪 Germany 01',
            type: 'Vless',
            history: [{ time: '2026', delay: 30 }],
            all: [],
            now: '',
          },
          'main-3-out': {
            name: '🇳🇱 Netherlands 01',
            type: 'Vless',
            history: [{ time: '2026', delay: 10 }],
            all: [],
            now: '',
          },
        },
      },
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const section = result.data[0];
    expect(section.dashboardSettings).toEqual({
      countryGrouping: 'chips',
      chipsGrouping: 'regions',
      countryChipsLatencyMode: 'min',
      sortMode: 'country_latency',
      hoverFreeze: true,
    });

    // In country_latency:
    // Germany (Германия) comes before Netherlands (Нидерланды) alphabetically in Russian.
    // Within Germany, Germany 01 (30ms) comes before Germany 02 (100ms).
    // Then Netherlands 01 (10ms).
    const codes = section.outbounds.map((o) => o.displayName);
    expect(codes).toEqual([
      'Fastest',
      '🇩🇪 Germany 01',
      '🇩🇪 Germany 02',
      '🇳🇱 Netherlands 01',
    ]);
  });

  it('respects dashboard_country_chips_latency_mode setting', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'settings',
        '.type': 'settings',
        dashboard_country_chips_latency_mode: 'max',
      },
      proxySection({
        dashboard_country_grouping: 'chips',
      }),
    ]);

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    expect(result.data[0].dashboardSettings?.countryChipsLatencyMode).toBe(
      'max',
    );
  });

  it('renders a modular desync outbound_source section as a Native Desync service section instead of VLESS', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'youtube',
        '.type': 'section',
        enabled: '1',
        connection_type: 'proxy',
        action: 'connection',
        outbound_source_refs: ['src_desync_youtube'],
      },
      {
        '.name': 'src_desync_youtube',
        '.type': 'outbound_source',
        source_type: 'desync',
        enabled: '1',
        desync_profile: 'disorder',
      },
    ]);

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    expect(result.data).toHaveLength(1);
    const [section] = result.data;
    expect(section.action).toBe('desync');
    expect(section.serviceStatus).toMatchObject({
      serviceType: 'desync',
      configured: true,
      ready: true,
      runningProcesses: 1,
      expectedProcesses: 1,
    });
    expect(section.outbounds).toHaveLength(1);
    expect(section.outbounds[0].type).toBe('DESYNC');
  });

  it('preserves JSON payloads with spaces in modular outbound_json sources on the Dashboard', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'tt_sec',
        '.type': 'section',
        enabled: '1',
        connection_type: 'proxy',
        action: 'connection',
        outbound_source_refs: ['src_json_tt_sec'],
      },
      {
        '.name': 'src_json_tt_sec',
        '.type': 'outbound_source',
        source_type: 'outbound_json',
        enabled: '1',
        outbound_jsons: [
          '{\n  "type": "trusttunnel",\n  "tag": "tt-node-1",\n  "server": "198.51.100.10",\n  "server_port": 443\n}',
        ],
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'tt_sec-out': proxy('Selector', {
            name: 'tt_sec-out',
            now: 'tt-node-1',
            all: ['tt-node-1'],
          }),
          'tt-node-1': proxy('TrustTunnel', {
            name: 'tt-node-1',
            history: [{ time: '2026-10-28T00:00:00Z', delay: 42 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    expect(result.data).toHaveLength(1);
    const [section] = result.data;
    expect(section.outbounds).toHaveLength(1);
    expect(section.outbounds[0].code).toBe('tt-node-1');
    expect(section.outbounds[0].selected).toBe(true);
  });

  it('shows a standalone custom_json WireGuard outbound by its source name', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'wg_sec',
        '.type': 'section',
        enabled: '1',
        connection_type: 'proxy',
        action: 'connection',
        outbound_source_refs: ['src_json_wg'],
      },
      {
        '.name': 'src_json_wg',
        '.type': 'outbound_source',
        source_type: 'custom_json',
        enabled: '1',
        custom_json: JSON.stringify(
          { type: 'wireguard', tag: 'wg-node-1' },
          null,
          2,
        ),
      },
    ]);
    mocks.fsRead.mockImplementation(async (path: string) => {
      if (!path.endsWith('/wg_sec.json')) throw new Error('cache miss');
      return JSON.stringify({
        outboundMetadata: {
          names: { 'wg-node-1': 'wg-node-1' },
          source_names: { 'wg-node-1': 'Office Router' },
        },
      });
    });
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: { 'wg-node-1': proxy('WireGuard', { name: 'wg-node-1' }) },
      },
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    expect(result.data[0].outbounds).toMatchObject([
      { code: 'wg-node-1', displayName: 'Office Router', selected: true },
    ]);
  });

  it('includes block, bypass, dns, and distinct desync sections on the Dashboard without merging separate desync sections', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'block',
        '.type': 'section',
        enabled: '1',
        action: 'block',
      },
      {
        '.name': 'ByPass',
        '.type': 'section',
        enabled: '1',
        action: 'bypass',
      },
      {
        '.name': 'YandexDns',
        '.type': 'section',
        enabled: '1',
        action: 'dns',
        dns_server: ['77.88.8.8', '77.88.8.1'],
      },
      {
        '.name': 'XboxDns',
        '.type': 'section',
        enabled: '1',
        label: 'dns-ai',
        action: 'dns',
        dns_server: 'https://dns.dns-ai.ru/dns-query',
      },
      {
        '.name': 'Youtube_Desync',
        '.type': 'section',
        enabled: '1',
        label: 'Youtube',
        action: 'connection',
        outbound_source_refs: ['Desync'],
      },
      {
        '.name': 'Discord',
        '.type': 'section',
        enabled: '1',
        action: 'connection',
        outbound_source_refs: ['Desync'],
      },
      {
        '.name': 'Desync',
        '.type': 'outbound_source',
        enabled: '1',
        source_type: 'desync',
      },
      proxySection({ '.name': 'Main', label: 'Main' }),
    ]);

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    expect(result.data.map((s) => s.sectionName)).toEqual([
      'block',
      'ByPass',
      'YandexDns',
      'XboxDns',
      'Youtube_Desync',
      'Discord',
      'Main',
    ]);
  });

  it('populates multiple testing URLs, multi-URL strategy, and active check interval on urlTestInfo', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        urltests: ['urltest'],
        urltest_settings: JSON.stringify({
          urltest: {
            display_name: 'Multi URL Group',
            testing_url: 'https://www.gstatic.com/generate_204',
            testing_urls: [
              'https://www.gstatic.com/generate_204',
              'https://cp.cloudflare.com/generate_204',
            ],
            multi_url_strategy: 'best_case_target',
            active_check_interval: '30s',
            check_interval: '3m',
          },
        }),
      }),
    ]);

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const urltestOutbound = result.data[0].outbounds.find(
      (o) => o.code === 'main-urltest-out',
    );
    expect(urltestOutbound?.urlTestInfo).toMatchObject({
      url: 'https://www.gstatic.com/generate_204',
      urls: [
        'https://www.gstatic.com/generate_204',
        'https://cp.cloudflare.com/generate_204',
      ],
      multiUrlStrategy: 'best_case_target',
      activeCheckInterval: '30s',
      interval: '3m',
    });
  });

  it('does not pull detached subscription sources into a section configured only with individual VLESS links', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'main',
        '.type': 'section',
        enabled: '1',
        action: 'connection',
        outbound_source_refs: ['src_links_main'],
        outbound_group_refs: ['grp_migrated_main'],
        balancer_refs: ['bal_fastest'],
      },
      {
        '.name': 'src_links_main',
        '.type': 'outbound_source',
        enabled: '1',
        source_type: 'proxy_links',
        proxy_links: [
          'vless://11111111-1111-1111-1111-111111111111@example.com:443?security=tls&type=xhttp#Moscow',
        ],
      },
      {
        '.name': 'src_sub_1',
        '.type': 'outbound_source',
        enabled: '1',
        source_type: 'subscription',
        url: 'https://provider.example/sub',
      },
      {
        '.name': 'grp_migrated_main',
        '.type': 'outbound_group',
        enabled: '1',
        source_refs: ['*'],
      },
      {
        '.name': 'bal_fastest',
        '.type': 'balancer',
        enabled: '1',
        balancer_type: 'urltest',
        name: 'Fastest',
        source_refs: ['src_sub_1'],
      },
      {
        '.name': 'sub_child_stale',
        '.type': 'subscription_url',
        section: 'main',
        url: 'https://provider.example/sub',
      },
    ]);

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    expect(result.data[0].subscriptionSourceCount).toBe(0);
    expect(result.data[0].subscriptionMetadata).toBeUndefined();
  });

  it('includes secondary subscription from explicit outbound_group_refs, subscription_urls array, and resolves sel-{sec} + base64 headers', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'Main',
        '.type': 'section',
        enabled: '1',
        action: 'connection',
        outbound_source_refs: ['sub_1'],
        outbound_group_refs: ['grp_sub_2'],
      },
      {
        '.name': 'sub_1',
        '.type': 'outbound_source',
        enabled: '1',
        source_type: 'subscription',
        name: 'Primary',
        url: 'https://sub1.example/sub',
      },
      {
        '.name': 'sub_2',
        '.type': 'outbound_source',
        enabled: '1',
        source_type: 'subscription',
        name: 'Secondary',
        subscription_urls: ['https://sub2.example/sub'],
      },
      {
        '.name': 'grp_sub_2',
        '.type': 'outbound_group',
        enabled: '1',
        source_refs: ['sub_2'],
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'sel-Main': {
            name: 'sel-Main',
            type: 'Selector',
            all: ['node-1', 'node-2'],
            now: 'node-2',
            history: [],
            udp: true,
          },
          'node-1': {
            name: 'node-1',
            type: 'VLESS',
            history: [{ delay: 40 }],
            udp: true,
          },
          'node-2': {
            name: 'node-2',
            type: 'VLESS',
            history: [{ delay: 55 }],
            udp: true,
          },
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: { 'node-1': 'DE 1', 'node-2': 'FI 2' },
          sources: { 'node-1': 'sub_1', 'node-2': 'sub_2' },
          source_ids: { 'node-1': 'sub_1', 'node-2': 'sub_2' },
        },
        subscriptionMetadata: [
          {
            sourceId: 'sub_1',
            sourceSection: 'Main-subscription-1',
            sourceIndex: 1,
            title: 'Primary',
            nodeCount: 1,
          },
          {
            sourceId: 'sub_2',
            sourceSection: 'Main-subscription-2',
            sourceIndex: 2,
            title: 'base64:U3RyZXNzS1ZO',
            announce: 'base64:SGVsbG8=',
            nodeCount: 1,
          },
        ],
      }),
    );

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    expect(result.data[0].code).toBe('sel-Main');
    expect(result.data[0].subscriptionSourceCount).toBe(2);
    expect(result.data[0].subscriptionMetadata?.length).toBe(2);
    expect(result.data[0].subscriptionMetadata?.[1].title).toBe('StressKVN');
    expect(result.data[0].subscriptionMetadata?.[1].announce).toBe('Hello');
    expect(
      result.data[0].outbounds.find((o) => o.code === 'node-1')?.sourceGroup,
    ).toBe('sub:1');
    expect(
      result.data[0].outbounds.find((o) => o.code === 'node-2')?.sourceGroup,
    ).toBe('sub:2');
    expect(
      result.data[0].outbounds.find((o) => o.code === 'node-2')?.selected,
    ).toBe(true);
  });

  it('keeps an unprobed secondary subscription in a Priority balancer visible under hide_na_servers until it is probed (#357)', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'Proxy',
        '.type': 'section',
        enabled: '1',
        action: 'connection',
        dashboard_hide_na_servers: '1',
        outbound_source_refs: ['Cloud_VPN', 'Vitalik_VPN'],
        balancer_refs: ['Priority'],
        balancer_settings: JSON.stringify({
          Priority: {
            outbound_group_levels: ['Cloud_VPN', 'Vitalik_VPN'],
          },
        }),
      },
      {
        '.name': 'Cloud_VPN',
        '.type': 'outbound_source',
        enabled: '1',
        source_type: 'subscription',
        name: 'Cloud VPN',
        url: 'https://cloud.example/sub',
        prefix_nodes: '1',
        node_prefix: 'Cloud',
      },
      {
        '.name': 'Vitalik_VPN',
        '.type': 'outbound_source',
        enabled: '1',
        source_type: 'subscription',
        name: 'Vitalik VPN',
        url: 'https://vitalik.example/sub',
        prefix_nodes: '1',
        node_prefix: 'Vitalik',
      },
      {
        '.name': 'Priority',
        '.type': 'balancer',
        enabled: '1',
        balancer_type: 'priority',
        name: 'Priority',
      },
    ]);
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: {
            'Proxy-sub-1-out': 'Cloud DE',
            'Proxy-sub-2-out': 'Cloud Dead',
            'Proxy-sub-3-out': 'Vitalik NL',
            'Proxy-sub-4-out': 'Vitalik FI',
          },
          sources: {
            'Proxy-sub-1-out': 'sub:1',
            'Proxy-sub-2-out': 'sub:1',
            'Proxy-sub-3-out': 'sub:2',
            'Proxy-sub-4-out': 'sub:2',
          },
        },
        priorityGroups: {
          'Proxy-priority-Priority-out': {
            displayName: 'Priority',
            outbounds: [
              'Proxy-sub-1-out',
              'Proxy-sub-2-out',
              'Proxy-sub-3-out',
              'Proxy-sub-4-out',
            ],
            levels: [
              {
                id: 'Priority_lvl_1',
                displayName: 'Cloud VPN',
                order: 0,
                outbounds: ['Proxy-sub-1-out', 'Proxy-sub-2-out'],
              },
              {
                id: 'Priority_lvl_2',
                displayName: 'Vitalik VPN',
                order: 1,
                outbounds: ['Proxy-sub-3-out', 'Proxy-sub-4-out'],
              },
            ],
          },
        },
      }),
    );

    // Before Vitalik_VPN (Level 1 / sub:2) has been probed at all:
    // Cloud Dead (in sub:1) is hidden, while Vitalik NL & FI remain visible.
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'Proxy-out': proxy('Selector', {
            name: 'Proxy-out',
            now: 'Proxy-priority-Priority-out',
            all: [
              'Proxy-priority-Priority-out',
              'Proxy-sub-1-out',
              'Proxy-sub-2-out',
              'Proxy-sub-3-out',
              'Proxy-sub-4-out',
            ],
          }),
          'Proxy-priority-Priority-out': proxy('Selector', {
            name: 'Proxy-priority-Priority-out',
            now: 'Proxy-sub-1-out',
            all: [
              'Proxy-sub-1-out',
              'Proxy-sub-2-out',
              'Proxy-sub-3-out',
              'Proxy-sub-4-out',
            ],
          }),
          'Proxy-sub-1-out': proxy('VLESS', {
            name: 'Cloud DE',
            history: [{ time: '2026-11-06T00:00:00Z', delay: 80 }],
          }),
          'Proxy-sub-2-out': proxy('VLESS', {
            name: 'Cloud Dead',
            history: [],
          }),
          'Proxy-sub-3-out': proxy('VLESS', {
            name: 'Vitalik NL',
            history: [],
          }),
          'Proxy-sub-4-out': proxy('VLESS', {
            name: 'Vitalik FI',
            history: [],
          }),
        },
      },
    });

    const beforeProbe = await getDashboardSections();
    expect(beforeProbe.success).toBe(true);
    expect(beforeProbe.data[0].outbounds.map((o) => o.code)).toEqual([
      'Proxy-priority-Priority-out',
      'Proxy-sub-1-out',
      'Proxy-sub-3-out',
      'Proxy-sub-4-out',
    ]);

    // Once Vitalik_VPN is probed in the background (Vitalik NL responds, Vitalik FI is dead):
    // Vitalik FI is hidden by hide_na_servers while Vitalik NL stays visible.
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'Proxy-out': proxy('Selector', {
            name: 'Proxy-out',
            now: 'Proxy-priority-Priority-out',
            all: [
              'Proxy-priority-Priority-out',
              'Proxy-sub-1-out',
              'Proxy-sub-2-out',
              'Proxy-sub-3-out',
              'Proxy-sub-4-out',
            ],
          }),
          'Proxy-priority-Priority-out': proxy('Selector', {
            name: 'Proxy-priority-Priority-out',
            now: 'Proxy-sub-1-out',
            all: [
              'Proxy-sub-1-out',
              'Proxy-sub-2-out',
              'Proxy-sub-3-out',
              'Proxy-sub-4-out',
            ],
          }),
          'Proxy-sub-1-out': proxy('VLESS', {
            name: 'Cloud DE',
            history: [{ time: '2026-11-06T00:00:00Z', delay: 80 }],
          }),
          'Proxy-sub-2-out': proxy('VLESS', {
            name: 'Cloud Dead',
            history: [],
          }),
          'Proxy-sub-3-out': proxy('VLESS', {
            name: 'Vitalik NL',
            history: [{ time: '2026-11-06T00:00:05Z', delay: 115 }],
          }),
          'Proxy-sub-4-out': proxy('VLESS', {
            name: 'Vitalik FI',
            history: [],
          }),
        },
      },
    });

    const afterProbe = await getDashboardSections();
    expect(afterProbe.success).toBe(true);
    expect(afterProbe.data[0].outbounds.map((o) => o.code)).toEqual([
      'Proxy-priority-Priority-out',
      'Proxy-sub-1-out',
      'Proxy-sub-3-out',
    ]);
  });

  it('derives URLTest group and member latency from URLTest telemetry when proxy history is empty', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-urltest',
            all: ['main-urltest', 'main-1-out', 'main-2-out'],
          }),
          'main-urltest': proxy('URLTest', {
            name: 'main-urltest',
            now: 'main-2-out',
            all: ['main-1-out', 'main-2-out'],
            history: [],
            telemetry: {
              'main-1-out': {
                rtt_ms: 0,
                ewma_rtt_ms: 0,
                quarantined: true,
              },
              'main-2-out': {
                rtt_ms: 34,
                ewma_rtt_ms: 36,
                quarantined: false,
              },
            },
          }),
          'main-1-out': proxy('AmneziaWG', {
            name: 'AmneziaWG',
            history: [],
          }),
          'main-2-out': proxy('VLESS', {
            name: 'Panthera NL',
            history: [],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const [section] = result.data;
    const urltestCard = section.outbounds.find(
      (item) => item.code === 'main-urltest',
    );
    const activeNodeCard = section.outbounds.find(
      (item) => item.code === 'main-2-out',
    );

    expect(urltestCard?.latency).toBe(34);
    expect(urltestCard?.urlTestInfo?.selectedCode).toBe('main-2-out');
    expect(
      urltestCard?.urlTestInfo?.outbounds.find((m) => m.code === 'main-2-out')
        ?.latency,
    ).toBe(34);
    expect(activeNodeCard?.latency).toBe(34);
  });

  it('ignores stale inline outbound_jsons and proxy_links when modular outbound_source_refs are attached', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'xhttp_443',
        '.type': 'outbound_source',
        enabled: '1',
        name: 'xhttp 443',
        source_type: 'subscription',
        url: 'https://sub.example.com/api/v1/sub',
        proxy_links: [
          'vless://11111111-1111-4111-8111-111111111111@stale.example:443#StaleSourceLink',
        ],
      } as Tachyon.ConfigSection,
      proxySection({
        '.name': 'main',
        outbound_source_refs: ['xhttp_443'],
        selector_proxy_links: [
          'vless://22222222-2222-4222-8222-222222222222@stale-inline.example:443#StaleInlineLink',
        ],
        outbound_jsons: [
          '{"type":"vless","tag":"stale-json-out","server":"stale-json.example","server_port":443,"uuid":"33333333-3333-4333-8333-333333333333"}',
        ],
      }),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: false,
      message: 'core starting',
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const [section] = result.data;
    const codes = section.outbounds.map((o) => o.code);
    const names = section.outbounds.map((o) => o.displayName);
    expect(codes).not.toContain('stale-json-out');
    expect(names).not.toContain('StaleSourceLink');
    expect(names).not.toContain('StaleInlineLink');
  });

  it('propagates hidden flags on sections, subscriptions, and manual outbound_source entries (#405)', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'sub_hidden',
        '.type': 'outbound_source',
        enabled: '1',
        hidden: '1',
        name: 'Hidden Sub',
        source_type: 'subscription',
        url: 'https://hidden.example.com/sub',
      } as Tachyon.ConfigSection,
      {
        '.name': 'sub_visible',
        '.type': 'outbound_source',
        enabled: '1',
        hidden: '0',
        name: 'Visible Sub',
        source_type: 'subscription',
        url: 'https://visible.example.com/sub',
      } as Tachyon.ConfigSection,
      {
        '.name': 'manual_hidden',
        '.type': 'outbound_source',
        enabled: '1',
        hidden: '1',
        name: 'Hidden Manual',
        source_type: 'proxy_links',
        proxy_links: [
          'vless://11111111-1111-4111-8111-111111111111@198.51.100.47:443#HiddenNode',
        ],
      } as Tachyon.ConfigSection,
      proxySection({
        '.name': 'mixed_sec',
        outbound_source_refs: ['sub_hidden', 'sub_visible', 'manual_hidden'],
      }),
      proxySection({
        '.name': 'solo_hidden_source_sec',
        outbound_source_refs: ['sub_hidden'],
      }),
      proxySection({
        '.name': 'explicit_hidden_sec',
        hidden: '1',
        outbound_source_refs: ['sub_visible'],
      }),
    ]);

    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'mixed_sec-out': {
            type: 'Selector',
            name: 'mixed_sec-out',
            now: 'vis-node',
            all: ['hid-sub-node', 'vis-node', 'hid-manual-node'],
            history: [],
          },
          'solo_hidden_source_sec-out': {
            type: 'Selector',
            name: 'solo_hidden_source_sec-out',
            now: 'solo-hid-node',
            all: ['solo-hid-node'],
            history: [],
          },
          'explicit_hidden_sec-out': {
            type: 'Selector',
            name: 'explicit_hidden_sec-out',
            now: 'exp-vis-node',
            all: ['exp-vis-node'],
            history: [],
          },
          'hid-sub-node': {
            type: 'VLESS',
            name: 'hid-sub-node',
            history: [{ delay: 30 }],
          },
          'vis-node': {
            type: 'VLESS',
            name: 'vis-node',
            history: [{ delay: 20 }],
          },
          'hid-manual-node': {
            type: 'VLESS',
            name: 'hid-manual-node',
            history: [{ delay: 40 }],
          },
          'solo-hid-node': {
            type: 'VLESS',
            name: 'solo-hid-node',
            history: [{ delay: 35 }],
          },
          'exp-vis-node': {
            type: 'VLESS',
            name: 'exp-vis-node',
            history: [{ delay: 25 }],
          },
        },
      },
    });

    mocks.fsRead.mockImplementation(async (filePath: string) => {
      if (filePath.includes('mixed_sec')) {
        return JSON.stringify({
          outboundMetadata: {
            names: {
              'hid-sub-node': 'Hidden Sub Node',
              'vis-node': 'Visible Sub Node',
              'hid-manual-node': 'HiddenNode',
            },
            sources: {
              'hid-sub-node': 'sub:1',
              'vis-node': 'sub:2',
              'hid-manual-node': 'manual',
            },
            source_ids: {
              'hid-sub-node': 'sub_hidden',
              'vis-node': 'sub_visible',
              'hid-manual-node': 'manual_hidden',
            },
          },
          subscriptionMetadata: [
            {
              title: 'Hidden Sub',
              sourceIndex: 1,
              sourceSection: 'mixed_sec-subscription-1',
            },
            {
              title: 'Visible Sub',
              sourceIndex: 2,
              sourceSection: 'mixed_sec-subscription-2',
            },
          ],
        });
      }
      throw new Error('cache miss');
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);

    const mixed = result.data.find((s) => s.sectionName === 'mixed_sec');
    const solo = result.data.find(
      (s) => s.sectionName === 'solo_hidden_source_sec',
    );
    const explicit = result.data.find(
      (s) => s.sectionName === 'explicit_hidden_sec',
    );

    expect(mixed?.hidden).toBeUndefined();
    expect(solo?.hidden).toBe(true);
    expect(explicit?.hidden).toBe(true);

    expect(
      mixed?.outbounds.find((o) => o.code === 'hid-sub-node')?.hidden,
    ).toBe(true);
    expect(
      mixed?.outbounds.find((o) => o.code === 'hid-manual-node')?.hidden,
    ).toBe(true);
    expect(
      mixed?.outbounds.find((o) => o.code === 'vis-node')?.hidden,
    ).toBeUndefined();

    expect(
      mixed?.subscriptionMetadata?.find((m) => m.sourceIndex === 1)?.hidden,
    ).toBe(true);
    expect(
      mixed?.subscriptionMetadata?.find((m) => m.sourceIndex === 2)?.hidden,
    ).toBeUndefined();
  });

  it('hydrates connection sections with source_type=csqtt and native source_type=wdtt, and renders standalone action=csqtt / action=wdtt', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'Main_Route',
        '.type': 'section',
        enabled: '1',
        action: 'connection',
        label: 'Main Route',
        section_selection_mode: 'priority_failover',
        outbound_source_refs: ['src_csqtt', 'src_wdtt', 'src_tt'],
      },
      {
        '.name': 'Direct_WDTT',
        '.type': 'section',
        enabled: '1',
        action: 'wdtt',
        label: 'Direct WDTT',
        warp_flow_uri: 'wdtt://example',
      },
      {
        '.name': 'Direct_CSQTT',
        '.type': 'section',
        enabled: '1',
        action: 'csqtt',
        label: 'Direct CSQTT',
        csqtt_server: 'vk.example.com',
        csqtt_server_port: '46000',
      },
      {
        '.name': 'src_csqtt',
        '.type': 'outbound_source',
        enabled: '1',
        name: 'CSQTT Primary',
        source_type: 'csqtt',
        csqtt_server: 'vk.example.com',
      },
      {
        '.name': 'src_wdtt',
        '.type': 'outbound_source',
        enabled: '1',
        name: 'WDTT Native',
        source_type: 'wdtt',
        warp_flow_uri: 'csqtt://connect?v=2&host=example.com',
      },
      {
        '.name': 'src_tt',
        '.type': 'outbound_source',
        enabled: '1',
        name: 'TrustTunnel Backup',
        source_type: 'trusttunnel',
        server: 'tt.example.com',
      },
    ]);

    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'Main_Route-out': proxy('Selector', {
            name: 'Main_Route-out',
            now: 'CSQTT Primary',
            all: ['CSQTT Primary', 'WDTT Native', 'TrustTunnel Backup'],
          }),
          'CSQTT Primary': proxy('wdtt', {
            name: 'CSQTT Primary',
            history: [{ time: '2026-11-16T00:00:00Z', delay: 42 }],
          }),
          'WDTT Native': proxy('wdtt', {
            name: 'WDTT Native',
            history: [{ time: '2026-11-16T00:00:00Z', delay: 55 }],
          }),
          'TrustTunnel Backup': proxy('trusttunnel', {
            name: 'TrustTunnel Backup',
            history: [{ time: '2026-11-16T00:00:00Z', delay: 80 }],
          }),
          'Direct_CSQTT-out': proxy('wdtt', {
            name: 'Direct_CSQTT-out',
            history: [{ time: '2026-11-16T00:00:00Z', delay: 33 }],
          }),
          'Direct_WDTT-out': proxy('wdtt', {
            name: 'Direct_WDTT-out',
            history: [{ time: '2026-11-16T00:00:00Z', delay: 44 }],
          }),
        },
      },
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);

    const mainRoute = result.data.find((s) => s.sectionName === 'Main_Route');
    expect(mainRoute).toBeDefined();
    expect(mainRoute?.action).toBe('connection');
    expect(mainRoute?.outbounds.map((o) => [o.displayName, o.type])).toEqual([
      ['CSQTT Primary', 'WDTT'],
      ['WDTT Native', 'WDTT'],
      ['TrustTunnel Backup', 'TrustTunnel'],
    ]);

    // When Clash API has no proxy entry yet, direct csqtt outbound_source falls back to ACTION_DISPLAY_NAMES['csqtt'] = 'CSQTT'
    mocks.getClashApiProxies.mockResolvedValueOnce({
      success: true,
      data: { proxies: {} },
    });
    const fallbackResult = await getDashboardSections();
    const fallbackMain = fallbackResult.data.find(
      (s) => s.sectionName === 'Main_Route',
    );
    expect(fallbackMain?.outbounds[0]?.displayName).toBe('CSQTT Primary');
    expect(fallbackMain?.outbounds[0]?.type).toBe('CSQTT');

    const directWdtt = result.data.find((s) => s.sectionName === 'Direct_WDTT');
    expect(directWdtt).toBeDefined();
    expect(directWdtt?.action).toBe('wdtt');
    expect(directWdtt?.outbounds[0]?.displayName).toBe('Direct WDTT');
    expect(directWdtt?.outbounds[0]?.type).toBe('WDTT');
    expect(directWdtt?.outbounds[0]?.latency).toBe(44);

    const directCsqtt = result.data.find(
      (s) => s.sectionName === 'Direct_CSQTT',
    );
    expect(directCsqtt).toBeDefined();
    expect(directCsqtt?.action).toBe('csqtt');
    expect(directCsqtt?.outbounds[0]?.displayName).toBe('Direct CSQTT');
    expect(directCsqtt?.outbounds[0]?.type).toBe('CSQTT');
    expect(directCsqtt?.outbounds[0]?.latency).toBe(33);
  });

  it('does not duplicate a single runtime node with a synthetic legacy manual fallback tag', async () => {
    const vlessUri =
      'vless://11111111-2222-3333-4444-555555555555@10.0.0.1:443?security=reality&sni=example.com#NodeOne';
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'SingleVless',
        '.type': 'section',
        enabled: '1',
        action: 'connection',
        outbound_source_refs: ['src_vless_1'],
      },
      {
        '.name': 'src_vless_1',
        '.type': 'outbound_source',
        enabled: '1',
        source_type: 'proxy_links',
        name: 'NodeOne',
        proxy_links: [vlessUri],
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          NodeOne: proxy('vless', {
            name: 'NodeOne',
            history: [{ time: '2026-11-20T12:00:00Z', delay: 42 }],
          }),
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        links: { NodeOne: vlessUri },
        outboundMetadata: {
          names: { NodeOne: 'NodeOne' },
          protocols: { NodeOne: 'vless' },
        },
      }),
    );

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const sec = result.data.find((s) => s.sectionName === 'SingleVless');
    expect(sec).toBeDefined();
    expect(sec?.outbounds.map((o) => o.code)).toEqual(['NodeOne']);
    expect(sec?.outbounds[0]?.latency).toBe(42);
  });

  it('includes live runtime Core members in URLTest details even when groupCache.outbounds is partial (#464)', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-urltest-out',
            all: ['main-urltest-out'],
          }),
          'main-urltest-out': proxy('URLTest', {
            name: 'main-urltest-out',
            now: 'main-1-out',
            history: [{ time: '2026-11-21T00:00:00Z', delay: 80 }],
            all: ['main-1-out', 'main-2-out', 'main-3-out'],
          }),
          'main-1-out': clashProxies['main-1-out'],
          'main-2-out': clashProxies['main-2-out'],
          'main-3-out': clashProxies['main-3-out'],
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: {
            'main-1-out': 'One',
            'main-2-out': 'Two',
            'main-3-out': 'Three',
          },
          countries: {},
        },
        urltestGroups: {
          'main-urltest-out': {
            displayName: 'Fastest',
            outbounds: ['main-1-out'],
            url: 'https://probe.example/204',
            interval: '3m',
            tolerance: 50,
          },
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;
    const urltest = section.outbounds.find(
      (item) => item.code === 'main-urltest-out',
    );

    expect(result.success).toBe(true);
    expect(urltest?.urlTestInfo?.outbounds.map((o) => o.code)).toEqual([
      'main-1-out',
      'main-2-out',
      'main-3-out',
    ]);
  });

  it('resolves source-prefixed Clash tag for single-endpoint actions like mieru', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'VDSina_Miery',
        '.type': 'section',
        enabled: '1',
        action: 'mieru',
        label: 'VDSina_Miery',
        outbound_source_refs: ['src_mieru_VDSina_Miery'],
      },
      {
        '.name': 'src_mieru_VDSina_Miery',
        '.type': 'outbound_source',
        enabled: '1',
        source_type: 'mieru',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'mieru-src_mieru_VDSina_Miery': proxy('Mieru', {
            name: 'mieru-src_mieru_VDSina_Miery',
            history: [{ time: '2026-11-22T10:00:00Z', delay: 118 }],
          }),
        },
      },
    });
    mocks.fsRead.mockResolvedValue('{}');

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const sec = result.data.find((s) => s.sectionName === 'VDSina_Miery');
    expect(sec).toBeDefined();
    expect(sec?.code).toBe('mieru-src_mieru_VDSina_Miery');
    expect(sec?.outbounds[0]?.code).toBe('mieru-src_mieru_VDSina_Miery');
    expect(sec?.outbounds[0]?.runtimeAvailable).toBe(true);
    expect(sec?.outbounds[0]?.latency).toBe(118);
  });

  it('falls back to runtime entry.value.all or empty-level groupCache for Priority details (#472)', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        urltests: undefined,
        urltest_settings: undefined,
        priority_groups: ['pg_main'],
        priority_group_settings: urlTestSettings('pg_main', {
          name: 'Failover Priority',
        }),
      }),
      priorityGroup('pg_main', { name: 'Failover Priority' }),
      priorityLevel('pl_de', { name: 'Tier 1', order: '0' }),
      priorityLevel('pl_nl', { name: 'Tier 2', order: '1' }),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          ...clashProxies,
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-priority-pg_main-out',
            all: ['main-priority-pg_main-out'],
          }),
          'main-priority-pg_main-out': proxy('URLTest', {
            name: 'main-priority-pg_main-out',
            now: 'main-2-out',
            all: ['main-1-out', 'main-2-out'],
          }),
        },
      },
    });

    // Case 1: section-cache has outboundMetadata only, no priorityGroups
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: { 'main-1-out': 'Node 1', 'main-2-out': 'Node 2' },
        },
      }),
    );

    const noCacheResult = await getDashboardSections();
    const prio1 = noCacheResult.data[0].outbounds.find(
      (item) => item.code === 'main-priority-pg_main-out',
    );
    expect(prio1?.priorityInfo?.selectedCode).toBe('main-2-out');
    expect(prio1?.priorityInfo?.outbounds).toHaveLength(2);
    expect(
      prio1?.priorityInfo?.outbounds.map((m) => ({
        code: m.code,
        selected: m.selected,
        levelName: m.levelName,
      })),
    ).toEqual([
      { code: 'main-1-out', selected: false, levelName: '' },
      { code: 'main-2-out', selected: true, levelName: '' },
    ]);

    // Case 2: section-cache has priorityGroups levels with empty outbounds: []
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: { 'main-1-out': 'Node 1', 'main-2-out': 'Node 2' },
        },
        priorityGroups: {
          'main-priority-pg_main-out': {
            displayName: 'Failover Priority',
            outbounds: ['main-2-out', 'main-1-out'],
            levels: [
              { id: 'pl_de', displayName: 'Tier 1', order: 0, outbounds: [] },
              { id: 'pl_nl', displayName: 'Tier 2', order: 1, outbounds: [] },
            ],
          },
        },
      }),
    );

    const emptyLevelResult = await getDashboardSections();
    const prio2 = emptyLevelResult.data[0].outbounds.find(
      (item) => item.code === 'main-priority-pg_main-out',
    );
    expect(prio2?.priorityInfo?.outbounds.map((m) => m.code)).toEqual([
      'main-2-out',
      'main-1-out',
    ]);
    expect(
      prio2?.priorityInfo?.outbounds.find((m) => m.code === 'main-2-out')
        ?.selected,
    ).toBe(true);

    // Case 3: section-cache has populated priorityGroups levels -> preserves tier names & indices
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: { 'main-1-out': 'Node 1', 'main-2-out': 'Node 2' },
        },
        priorityGroups: {
          'main-priority-pg_main-out': {
            displayName: 'Failover Priority',
            outbounds: ['main-2-out', 'main-1-out'],
            levels: [
              {
                id: 'pl_de',
                displayName: 'Tier 1',
                order: 0,
                outbounds: ['main-2-out'],
              },
              {
                id: 'pl_nl',
                displayName: 'Tier 2',
                order: 1,
                outbounds: ['main-1-out'],
              },
            ],
          },
        },
      }),
    );

    const populatedLevelResult = await getDashboardSections();
    const prio3 = populatedLevelResult.data[0].outbounds.find(
      (item) => item.code === 'main-priority-pg_main-out',
    );
    expect(
      prio3?.priorityInfo?.outbounds.map((m) => ({
        code: m.code,
        levelIndex: m.levelIndex,
        levelName: m.levelName,
      })),
    ).toEqual([
      { code: 'main-2-out', levelIndex: 0, levelName: 'Tier 1' },
      { code: 'main-1-out', levelIndex: 1, levelName: 'Tier 2' },
    ]);
  });

  it('never mixes priorityInfo and urlTestInfo on the same balancer outbound (#478)', async () => {
    // Case A: modular Priority balancer whose runtime Clash proxy has type URLTest + mode=priority or least_test
    for (const runtimeMode of ['priority', 'least_test'] as const) {
      mocks.getConfigSections.mockResolvedValue([
        proxySection({
          urltests: undefined,
          urltest_settings: undefined,
          balancer_refs: ['bal_auto'],
        }),
        {
          '.name': 'bal_auto',
          '.type': 'balancer',
          enabled: '1',
          balancer_type: 'priority',
          mode: 'priority',
          name: 'Auto',
          health_url: 'https://www.gstatic.com/generate_204',
          active_check_interval: '5s',
          check_timeout: '2s',
          recovery_check_interval: '15s',
        },
      ]);
      mocks.getClashApiProxies.mockResolvedValue({
        success: true,
        data: {
          proxies: {
            ...clashProxies,
            'main-out': proxy('Selector', {
              name: 'main-out',
              now: 'bal-main-bal_auto',
              all: ['bal-main-bal_auto'],
            }),
            'bal-main-bal_auto': proxy('URLTest', {
              name: 'bal-main-bal_auto',
              mode: runtimeMode,
              now: 'main-1-out',
              all: ['main-1-out', 'main-2-out'],
            }),
          },
        },
      });
      mocks.fsRead.mockResolvedValue(
        JSON.stringify({
          priorityGroups: {
            'bal-main-bal_auto': {
              displayName: 'Auto',
              health_url: 'https://www.gstatic.com/generate_204',
              outbounds: ['main-1-out', 'main-2-out'],
            },
          },
        }),
      );

      const res = await getDashboardSections();
      const autoOb = res.data[0].outbounds.find(
        (item) => item.code === 'bal-main-bal_auto',
      );
      expect(autoOb?.priorityInfo?.displayName).toBe('Auto');
      expect(autoOb?.priorityInfo?.healthUrl).toBe(
        'https://www.gstatic.com/generate_204',
      );
      expect(autoOb?.urlTestInfo).toBeUndefined();
    }

    // Case B: balancer_type='urltest' with mode='priority' or 'failover' classifies strictly as Priority
    for (const balMode of ['priority', 'failover'] as const) {
      mocks.getConfigSections.mockResolvedValue([
        proxySection({
          urltests: undefined,
          urltest_settings: undefined,
          balancer_refs: ['bal_auto'],
        }),
        {
          '.name': 'bal_auto',
          '.type': 'balancer',
          enabled: '1',
          balancer_type: 'urltest',
          mode: balMode,
          name: 'Auto',
          testing_url: 'https://www.gstatic.com/generate_204',
        },
      ]);
      mocks.getClashApiProxies.mockResolvedValue({
        success: true,
        data: {
          proxies: {
            ...clashProxies,
            'main-out': proxy('Selector', {
              name: 'main-out',
              now: 'bal-main-bal_auto',
              all: ['bal-main-bal_auto'],
            }),
            'bal-main-bal_auto': proxy('URLTest', {
              name: 'bal-main-bal_auto',
              mode: balMode,
              now: 'main-1-out',
              all: ['main-1-out', 'main-2-out'],
            }),
          },
        },
      });
      mocks.fsRead.mockResolvedValue(JSON.stringify({}));

      const res = await getDashboardSections();
      const autoOb = res.data[0].outbounds.find(
        (item) => item.code === 'bal-main-bal_auto',
      );
      expect(autoOb?.priorityInfo?.displayName).toBe('Auto');
      expect(autoOb?.urlTestInfo).toBeUndefined();
    }

    // Case C: balancer_type='urltest' with mode='stability' classifies strictly as URLTest
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        urltests: undefined,
        urltest_settings: undefined,
        balancer_refs: ['bal_auto'],
      }),
      {
        '.name': 'bal_auto',
        '.type': 'balancer',
        enabled: '1',
        balancer_type: 'urltest',
        mode: 'stability',
        name: 'Auto',
        testing_url: 'https://cp.cloudflare.com/generate_204',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          ...clashProxies,
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'bal-main-bal_auto',
            all: ['bal-main-bal_auto'],
          }),
          'bal-main-bal_auto': proxy('URLTest', {
            name: 'bal-main-bal_auto',
            mode: 'stability',
            now: 'main-1-out',
            all: ['main-1-out', 'main-2-out'],
          }),
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        urltestGroups: {
          'bal-main-bal_auto': {
            displayName: 'Auto',
            url: 'https://cp.cloudflare.com/generate_204',
            outbounds: ['main-1-out', 'main-2-out'],
          },
        },
      }),
    );

    const stabilityRes = await getDashboardSections();
    const stabilityOb = stabilityRes.data[0].outbounds.find(
      (item) => item.code === 'bal-main-bal_auto',
    );
    expect(stabilityOb?.urlTestInfo?.displayName).toBe('Auto');
    expect(stabilityOb?.urlTestInfo?.mode).toBe('stability');
    expect(stabilityOb?.priorityInfo).toBeUndefined();
  });

  it('applies dashboard_filter_mode and dashboard_include_outbounds to section pool and latencyTestCodes (#68)', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        action: 'connection',
        selector_proxy_links: undefined,
        urltests: undefined,
        urltest_settings: undefined,
        outbound_source_refs: ['src_sub'],
        dashboard_filter_mode: 'include',
        dashboard_include_outbounds: ['Germany 01'],
      }),
      {
        '.name': 'src_sub',
        '.type': 'outbound_source',
        source_type: 'subscription',
        name: 'MySub',
        url: 'https://sub.example.com',
        enabled: '1',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'sel-main': proxy('Selector', {
            name: 'sel-main',
            now: 'Germany 01',
            all: ['Germany 01', 'Netherlands 01', 'Finland 01'],
          }),
          'Germany 01': proxy('VLESS', {
            name: 'Germany 01',
            history: [{ time: '2026', delay: 45 }],
          }),
          'Netherlands 01': proxy('VLESS', {
            name: 'Netherlands 01',
            history: [{ time: '2026', delay: 55 }],
          }),
          'Finland 01': proxy('VLESS', {
            name: 'Finland 01',
            history: [{ time: '2026', delay: 65 }],
          }),
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: {
            'Germany 01': 'Germany 01',
            'Netherlands 01': 'Netherlands 01',
            'Finland 01': 'Finland 01',
          },
          protocols: {
            'Germany 01': 'vless',
            'Netherlands 01': 'vless',
            'Finland 01': 'vless',
          },
        },
      }),
    );

    const res = await getDashboardSections();
    expect(res.success).toBe(true);
    expect(res.data[0].outbounds.map((o) => o.code)).toEqual(['Germany 01']);
    expect(res.data[0].latencyTestCodes).toEqual(['Germany 01']);
  });

  it('maps interface outbound iface-* to friendly name, AmneziaWG type, selected=true and testable code (#492)', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        action: 'connection',
        selector_proxy_links: undefined,
        urltests: undefined,
        urltest_settings: undefined,
        outbound_source_refs: ['src_awg'],
      }),
      {
        '.name': 'src_awg',
        '.type': 'outbound_source',
        source_type: 'interface',
        interface_name: 'VPN',
        name: 'VPN WG',
        enabled: '1',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'iface-src_awg': proxy('Direct', {
            name: 'iface-src_awg',
            history: [{ time: '2026', delay: 42 }],
          }),
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: { 'iface-src_awg': 'VPN WG' },
          protocols: { 'iface-src_awg': 'amneziawg' },
        },
      }),
    );

    const res = await getDashboardSections();
    expect(res.success).toBe(true);
    const section = res.data[0];
    expect(section.outbounds).toHaveLength(1);
    expect(section.outbounds[0].displayName).toBe('VPN WG');
    expect(section.outbounds[0].prefix).toBeUndefined();
    expect(section.outbounds[0].type).toBe('AmneziaWG');
    expect(section.outbounds[0].selected).toBe(true);
    expect(section.latencyTestCode).toBe('iface-src_awg');
    expect(section.latencyTestCodes).toEqual(['iface-src_awg']);
  });

  it('marks URLTest group as manually selected even when the selected child node is listed in Selector.all', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-3-out',
            all: ['main-urltest-out', 'main-1-out', 'main-3-out'],
          }),
          'main-urltest-out': proxy('URLTest', {
            name: 'main-urltest-out',
            now: 'main-1-out',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 100 }],
            all: ['main-1-out', 'main-3-out'],
          }),
          'main-1-out': clashProxies['main-1-out'],
          'main-3-out': clashProxies['main-3-out'],
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: {
            'main-1-out': 'First server',
            'main-3-out': 'Third server',
          },
          countries: {},
        },
        urltestGroups: {
          'main-urltest-out': {
            displayName: 'Fastest',
            outbounds: ['main-1-out', 'main-3-out'],
          },
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;
    const urltest = section.outbounds.find(
      (item) => item.code === 'main-urltest-out',
    );
    const child3 = section.outbounds.find((item) => item.code === 'main-3-out');

    expect(result.success).toBe(true);
    expect(child3?.selected).toBe(true);
    expect(urltest?.selected).toBe(false);
    expect(urltest?.urlTestInfo?.isManualSelection).toBe(true);
    expect(urltest?.urlTestInfo?.selectedCode).toBe('main-3-out');
    expect(urltest?.urlTestInfo?.selectedName).toBe('Third server');
    expect(
      urltest?.urlTestInfo?.outbounds.find((m) => m.code === 'main-3-out')
        ?.selected,
    ).toBe(true);
    expect(
      urltest?.urlTestInfo?.outbounds.find((m) => m.code === 'main-1-out')
        ?.selected,
    ).toBe(false);
  });

  it('marks Priority group as manually selected even when the selected child node is listed in Selector.all', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({ urltests: [], urltest_settings: undefined }),
      priorityGroup('pg_main'),
      priorityLevel('pl_de', {
        name: 'Germany',
        order: '0',
      }),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          ...clashProxies,
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'main-2-out',
            all: ['main-1-out', 'main-2-out', 'main-priority-pg_main-out'],
          }),
          'main-priority-pg_main-out': proxy('Selector', {
            name: 'main-priority-pg_main-out',
            now: 'main-1-out',
            all: ['main-1-out', 'main-2-out'],
          }),
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        outboundMetadata: {
          names: {
            'main-1-out': 'First cached',
            'main-2-out': 'Second cached',
          },
          countries: {},
        },
        priorityGroups: {
          'main-priority-pg_main-out': {
            displayName: 'Codex Priority',
            health_url: 'https://priority.example/204',
            outbounds: ['main-1-out', 'main-2-out'],
            levels: [
              {
                id: 'pl_de',
                name: 'Germany',
                order: 0,
                outbounds: ['main-1-out', 'main-2-out'],
              },
            ],
          },
        },
      }),
    );

    const result = await getDashboardSections();
    const [section] = result.data;
    const priority = section.outbounds.find(
      (item) => item.code === 'main-priority-pg_main-out',
    );
    const child2 = section.outbounds.find((item) => item.code === 'main-2-out');

    expect(result.success).toBe(true);
    expect(child2?.selected).toBe(true);
    expect(priority?.selected).toBe(false);
    expect(priority?.priorityInfo?.isManualSelection).toBe(true);
    expect(priority?.priorityInfo?.selectedCode).toBe('main-2-out');
    expect(priority?.priorityInfo?.selectedName).toBe('Second cached');
  });

  it('runs config, section errors, clash proxies, and bulk metadata RPCs in parallel without per-section RPC waterfall', async () => {
    let resolveConfig!: (val: Tachyon.ConfigSection[]) => void;
    mocks.getConfigSections.mockImplementation(
      () =>
        new Promise<Tachyon.ConfigSection[]>((resolve) => {
          resolveConfig = resolve;
        }),
    );

    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'sec_a-out': proxy('Selector', {
            name: 'sec_a-out',
            now: 'a-1',
            all: ['a-1'],
          }),
          'a-1': proxy('VLESS', {
            name: 'a-1',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 42 }],
          }),
          'sec_b-out': proxy('Selector', {
            name: 'sec_b-out',
            now: 'b-1',
            all: ['b-1'],
          }),
          'b-1': proxy('VLESS', {
            name: 'b-1',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 84 }],
          }),
        },
      },
    });

    mocks.getOutboundMetadata.mockImplementation(async (section: string) => {
      if (section === 'all') {
        return {
          success: true,
          data: {
            names: { 'a-1': 'Alpha Node', 'b-1': 'Beta Node' },
            transports: { 'a-1': 'ws', 'b-1': 'grpc' },
          },
        };
      }
      throw new Error(
        `unexpected per-section outbound metadata RPC: ${section}`,
      );
    });

    mocks.getSubscriptionMetadata.mockImplementation(
      async (section: string) => {
        if (section === 'all') {
          return {
            success: true,
            data: [
              {
                sourceId: 'sub_a',
                sourceSection: 'sec_a-subscription-1',
                sourceIndex: 1,
                title: 'Alpha Sub',
                nodeCount: 1,
              },
              {
                sourceId: 'sub_b',
                sourceSection: 'sec_b-subscription-1',
                sourceIndex: 1,
                title: 'Beta Sub',
                nodeCount: 1,
              },
            ],
          };
        }
        throw new Error(
          `unexpected per-section subscription metadata RPC: ${section}`,
        );
      },
    );

    const pendingResult = getDashboardSections();

    // Before getConfigSections resolves, proxies, section-errors, and both bulk metadata calls are already in flight
    await Promise.resolve();
    expect(mocks.getClashApiProxies).toHaveBeenCalledTimes(1);
    expect(mocks.getOutboundMetadata).toHaveBeenCalledTimes(1);
    expect(mocks.getOutboundMetadata).toHaveBeenCalledWith('all');
    expect(mocks.getSubscriptionMetadata).toHaveBeenCalledTimes(1);
    expect(mocks.getSubscriptionMetadata).toHaveBeenCalledWith('all');
    expect(mocks.fsRead).toHaveBeenCalledWith(
      '/var/run/tachyon/section-errors.json',
    );

    resolveConfig([
      proxySection({
        '.name': 'sec_a',
        urltests: [],
        urltest_settings: undefined,
        detect_server_country: 'country_is',
        subscription_urls: ['https://a.example/sub'],
      }),
      proxySection({
        '.name': 'sec_b',
        urltests: [],
        urltest_settings: undefined,
        detect_server_country: 'country_is',
        subscription_urls: ['https://b.example/sub'],
      }),
    ]);

    const result = await pendingResult;
    expect(result.success).toBe(true);
    expect(result.data).toHaveLength(2);
    expect(mocks.getOutboundMetadata).toHaveBeenCalledTimes(1);
    expect(mocks.getSubscriptionMetadata).toHaveBeenCalledTimes(1);
    expect(result.data[0].outbounds[0]).toMatchObject({
      code: 'a-1',
      displayName: 'Alpha Node',
      transport: 'ws',
    });
    expect(result.data[0].subscriptionMetadata?.[0]?.title).toBe('Alpha Sub');
    expect(result.data[1].outbounds[0]).toMatchObject({
      code: 'b-1',
      displayName: 'Beta Node',
      transport: 'grpc',
    });
    expect(result.data[1].subscriptionMetadata?.[0]?.title).toBe('Beta Sub');
  });

  it('falls back to per-section metadata RPC only when a section is missing from both bulk response and section-cache', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        '.name': 'sec_bulk',
        urltests: [],
        urltest_settings: undefined,
        subscription_urls: ['https://bulk.example/sub'],
      }),
      proxySection({
        '.name': 'sec_cache',
        urltests: [],
        urltest_settings: undefined,
        subscription_urls: ['https://cache.example/sub'],
      }),
      proxySection({
        '.name': 'sec_fallback',
        urltests: [],
        urltest_settings: undefined,
        subscription_urls: ['https://fallback.example/sub'],
      }),
    ]);

    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'sec_bulk-out': proxy('Selector', {
            name: 'sec_bulk-out',
            now: 'bulk-1',
            all: ['bulk-1'],
          }),
          'bulk-1': proxy('VLESS', { name: 'bulk-1' }),
          'sec_cache-out': proxy('Selector', {
            name: 'sec_cache-out',
            now: 'cache-1',
            all: ['cache-1'],
          }),
          'cache-1': proxy('VLESS', { name: 'cache-1' }),
          'sec_fallback-out': proxy('Selector', {
            name: 'sec_fallback-out',
            now: 'fb-1',
            all: ['fb-1'],
          }),
          'fb-1': proxy('VLESS', { name: 'fb-1' }),
        },
      },
    });

    mocks.fsRead.mockImplementation(async (path: string) => {
      if (path === '/var/run/tachyon/section-cache/sec_cache.json') {
        return JSON.stringify({
          outboundMetadata: {
            names: { 'cache-1': 'Cached Node' },
          },
          subscriptionMetadata: [
            {
              sourceSection: 'sec_cache-subscription-1',
              sourceIndex: 1,
              title: 'Cached Sub',
              nodeCount: 1,
            },
          ],
        });
      }
      throw new Error('cache miss');
    });

    mocks.getOutboundMetadata.mockImplementation(async (section: string) => {
      if (section === 'all') {
        return {
          success: true,
          data: { names: { 'bulk-1': 'Bulk Node' } },
        };
      }
      if (section === 'sec_fallback') {
        return {
          success: true,
          data: { names: { 'fb-1': 'Fallback Node' } },
        };
      }
      return { success: false };
    });

    mocks.getSubscriptionMetadata.mockImplementation(
      async (section: string) => {
        if (section === 'all') {
          return {
            success: true,
            data: [
              {
                sourceSection: 'sec_bulk-subscription-1',
                sourceIndex: 1,
                title: 'Bulk Sub',
                nodeCount: 1,
              },
            ],
          };
        }
        if (section === 'sec_fallback') {
          return {
            success: true,
            data: [
              {
                sourceSection: 'sec_fallback-subscription-1',
                sourceIndex: 1,
                title: 'Fallback Sub',
                nodeCount: 1,
              },
            ],
          };
        }
        return { success: false };
      },
    );

    const result = await getDashboardSections();

    expect(result.success).toBe(true);
    expect(mocks.getOutboundMetadata.mock.calls.map((c) => c[0])).toEqual([
      'all',
      'sec_fallback',
    ]);
    expect(mocks.getSubscriptionMetadata.mock.calls.map((c) => c[0])).toEqual([
      'all',
      'sec_fallback',
    ]);
    expect(result.data[0].outbounds[0].displayName).toBe('Bulk Node');
    expect(result.data[1].outbounds[0].displayName).toBe('Cached Node');
    expect(result.data[2].outbounds[0].displayName).toBe('Fallback Node');
    expect(result.data[2].subscriptionMetadata?.[0]?.title).toBe(
      'Fallback Sub',
    );
  });

  it('prefers /tmp/tachyon-rs/ui-state/clash-proxies.json before /var/run/tachyon/ui-state/clash-proxies.json', async () => {
    mocks.getConfigSections.mockResolvedValue([proxySection()]);
    mocks.getClashApiProxies.mockResolvedValueOnce({ success: false });
    const attemptedPaths: string[] = [];
    mocks.fsRead.mockImplementation(async (path: string) => {
      attemptedPaths.push(path);
      if (path === '/tmp/tachyon-rs/ui-state/clash-proxies.json') {
        return JSON.stringify({ proxies: clashProxies });
      }
      throw new Error('cache miss');
    });

    const result = await getDashboardSections();

    expect(result.success).toBe(true);
    expect(result.runtimeCached).toBe(true);
    expect(attemptedPaths).toContain(
      '/tmp/tachyon-rs/ui-state/clash-proxies.json',
    );
    expect(attemptedPaths).not.toContain(
      '/var/run/tachyon/ui-state/clash-proxies.json',
    );
  });

  it('scopes bulk outbound metadata to the section and does not leak other sections into single-node WARP sections', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'src_awarp',
        '.type': 'outbound_source',
        source_type: 'warp',
        name: 'AWARP',
      },
      {
        '.name': 'sec_discord_warp',
        '.type': 'section',
        enabled: '1',
        action: 'proxy',
        outbound_source_refs: ['src_awarp'],
      },
      {
        '.name': 'sec_no_refs',
        '.type': 'section',
        enabled: '1',
        action: 'proxy',
        selector_proxy_links: ['vless://example#FallbackNode'],
      },
    ]);
    mocks.fsRead.mockRejectedValue(new Error('cache miss'));
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          WARPv3_91: proxy('WireGuard', { name: 'WARPv3_91' }),
          tmp_vpn_1: proxy('VLESS', { name: 'tmp_vpn_1' }),
          'desync-Desync': proxy('Desync', { name: 'desync-Desync' }),
          FallbackNode: proxy('VLESS', { name: 'FallbackNode' }),
        },
      },
    });
    mocks.getOutboundMetadata.mockImplementation(async (section: string) => {
      if (section === 'all') {
        return {
          success: true,
          data: {
            names: {
              WARPv3_91: 'WARPv3_91',
              tmp_vpn_1: 'tmp_vpn_1',
              'desync-Desync': 'desync-Desync',
            },
            source_ids: {
              WARPv3_91: 'src_awarp',
              tmp_vpn_1: 'src_tmp_vpn',
              'desync-Desync': 'src_desync',
            },
          },
        };
      }
      if (section === 'sec_no_refs') {
        return {
          success: true,
          data: { names: { FallbackNode: 'FallbackNode' } },
        };
      }
      return { success: false };
    });

    const result = await getDashboardSections();

    expect(result.success).toBe(true);
    const warpSection = result.data.find(
      (s) => s.sectionName === 'sec_discord_warp',
    );
    expect(warpSection).toBeTruthy();
    expect(warpSection!.outbounds.map((o) => o.code)).toEqual(['WARPv3_91']);
    expect(mocks.getOutboundMetadata.mock.calls.map((c) => c[0])).toEqual([
      'all',
      'sec_no_refs',
    ]);
  });

  it('does not leak unrelated nodes from getOutboundMetadata("all") into a single-node section without sel-<Section>', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        '.name': 'Main',
        outbound_source_refs: ['src_1cent'],
        selector_proxy_links: ['mieru://example#1cent'],
        urltests: undefined,
        urltest_settings: undefined,
        ...({ active_selected_tag: '1cent' } as Partial<Tachyon.ConfigSection>),
      }),
      proxySection({
        '.name': 'Youtube',
        outbound_source_refs: ['sub_akonit'],
        selector_proxy_links: ['vless://example#akonit'],
        urltests: undefined,
        urltest_settings: undefined,
      }),
    ]);

    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          '1cent': proxy('Mieru', {
            name: '1cent',
            history: [{ time: '2026-01-01T00:00:00Z', delay: 59 }],
          }),
          'akonit-node-1': proxy('VLESS', {
            name: 'akonit-node-1',
            history: [{ time: '2026-01-01T00:00:00Z', delay: 88 }],
          }),
          'akonit-node-2': proxy('Hysteria2', {
            name: 'akonit-node-2',
            history: [{ time: '2026-01-01T00:00:00Z', delay: 73 }],
          }),
          'sel-Youtube': proxy('Selector', {
            name: 'sel-Youtube',
            now: 'akonit-node-1',
            all: ['akonit-node-1', 'akonit-node-2'],
          }),
        },
      },
    });

    mocks.getOutboundMetadata.mockImplementation(async (target: string) => {
      if (target === 'all') {
        return {
          success: true,
          data: {
            names: {
              '1cent': '1cent',
              'akonit-node-1': 'Akonit 1',
              'akonit-node-2': 'Akonit 2',
            },
            protocols: {
              '1cent': 'Mieru',
              'akonit-node-1': 'VLESS',
              'akonit-node-2': 'Hysteria2',
            },
          },
        };
      }
      return {
        success: true,
        data: {
          names: { '1cent': '1cent' },
          protocols: { '1cent': 'Mieru' },
        },
      };
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const main = result.data.find((s) => s.sectionName === 'Main');
    expect(main).toBeDefined();
    expect(main?.outbounds.map((o) => o.code)).toEqual(['1cent']);
    expect(main?.outbounds[0].selected).toBe(true);
    expect(main?.outbounds[0].latency).toBe(59);
  });

  it('falls back to /tmp/tachyon-rs/section-cache/<section>.json when /var/run/tachyon/section-cache/<section>.json is missing', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        '.name': 'Main',
        outbound_source_refs: ['src_1cent'],
        selector_proxy_links: ['mieru://example#1cent'],
        urltests: undefined,
        urltest_settings: undefined,
      }),
    ]);

    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          '1cent': proxy('Mieru', {
            name: '1cent',
            history: [{ time: '2026-01-01T00:00:00Z', delay: 42 }],
          }),
          'akonit-node-1': proxy('VLESS', {
            name: 'akonit-node-1',
          }),
        },
      },
    });

    mocks.fsRead.mockImplementation(async (path: string) => {
      if (path === '/tmp/tachyon-rs/section-cache/Main.json') {
        return JSON.stringify({
          outboundMetadata: {
            names: { '1cent': '1cent' },
            protocols: { '1cent': 'Mieru' },
          },
        });
      }
      throw new Error('ENOENT');
    });

    mocks.getOutboundMetadata.mockResolvedValue({
      success: true,
      data: {
        names: { '1cent': '1cent', 'akonit-node-1': 'Akonit 1' },
      },
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const main = result.data.find((s) => s.sectionName === 'Main');
    expect(main?.outbounds.map((o) => o.code)).toEqual(['1cent']);
    expect(main?.outbounds[0].selected).toBe(true);
    expect(main?.outbounds[0].latency).toBe(42);
  });

  it('prevents cross-section sub:1 pollution from merging independent sources regardless of show_dashboard_metadata', async () => {
    const ps1Nodes = [
      'DE Alpha',
      'NL Beta',
      'FI Gamma',
      'US Delta',
      'SG Epsilon',
      'JP Zeta',
    ];
    const snNodes = ['SN Edge 1', 'SN Edge 2'];
    const aggNodes = ['DE Alpha-1', 'NL Beta-1', 'FI Gamma-1', 'FR Unique'];
    const allNodes = [...ps1Nodes, ...snNodes, ...aggNodes];

    const proxiesPayload: Record<string, ReturnType<typeof proxy>> = {
      'sel-Main': proxy('Selector', {
        name: 'sel-Main',
        now: 'DE Alpha',
        all: allNodes,
      }),
      'sel-OnlySN': proxy('Selector', {
        name: 'sel-OnlySN',
        now: 'SN Edge 1',
        all: snNodes,
      }),
    };
    for (const tag of allNodes) {
      proxiesPayload[tag] = proxy('VLESS', { name: tag });
    }
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: { proxies: proxiesPayload },
    });

    const bulkSourceIds: Record<string, string> = {};
    const bulkSourceNames: Record<string, string> = {};
    const bulkSourcesPolluted: Record<string, string> = {};
    const bulkNames: Record<string, string> = {};
    for (const t of ps1Nodes) {
      bulkNames[t] = t;
      bulkSourceIds[t] = 'ps1';
      bulkSourceNames[t] = 'PS1';
      bulkSourcesPolluted[t] = 'sub:1';
    }
    for (const t of snNodes) {
      bulkNames[t] = t;
      bulkSourceIds[t] = 'sn';
      bulkSourceNames[t] = 'sn';
      // Polluted by OnlySN where sn is subscription-1!
      bulkSourcesPolluted[t] = 'sub:1';
    }
    for (const t of aggNodes) {
      bulkNames[t] = t;
      bulkSourceIds[t] = 'agg';
      bulkSourceNames[t] = 'Aggregated';
      bulkSourcesPolluted[t] = 'sub:3';
    }

    mocks.fsRead.mockImplementation(async (path: string) => {
      if (path === '/var/run/tachyon/section-cache/Main.json') {
        return JSON.stringify({
          outboundMetadata: {
            names: bulkNames,
            source_ids: bulkSourceIds,
            source_names: bulkSourceNames,
            sources: {
              ...Object.fromEntries(ps1Nodes.map((t) => [t, 'sub:1'])),
              ...Object.fromEntries(snNodes.map((t) => [t, 'sub:2'])),
              ...Object.fromEntries(aggNodes.map((t) => [t, 'sub:3'])),
            },
          },
          subscriptionMetadata: [
            {
              sourceId: 'ps1',
              sourceSection: 'Main-subscription-1',
              sourceIndex: 1,
              title: 'StealthSurf VPN',
              nodeCount: 6,
            },
            {
              sourceId: 'sn',
              sourceSection: 'Main-subscription-2',
              sourceIndex: 2,
              title: 'South Networks',
              nodeCount: 2,
            },
            {
              sourceId: 'agg',
              sourceSection: 'Main-subscription-3',
              sourceIndex: 3,
              title: 'Aggregated Pool',
              nodeCount: 4,
            },
          ],
        });
      }
      throw new Error('cache miss');
    });

    mocks.getOutboundMetadata.mockImplementation(async (sec: string) => {
      if (sec === 'all') {
        return {
          success: true,
          data: {
            names: bulkNames,
            source_ids: bulkSourceIds,
            source_names: bulkSourceNames,
            sources: bulkSourcesPolluted,
          },
        };
      }
      return { success: false };
    });

    mocks.getSubscriptionMetadata.mockImplementation(async (sec: string) => {
      if (sec === 'all') {
        return {
          success: true,
          data: [
            {
              sourceId: 'ps1',
              sourceSection: 'Main-subscription-1',
              sourceIndex: 1,
              title: 'StealthSurf VPN',
              nodeCount: 6,
            },
            {
              sourceId: 'sn',
              sourceSection: 'Main-subscription-2',
              sourceIndex: 2,
              title: 'South Networks',
              nodeCount: 2,
            },
            {
              sourceId: 'agg',
              sourceSection: 'Main-subscription-3',
              sourceIndex: 3,
              title: 'Aggregated Pool',
              nodeCount: 4,
            },
            {
              sourceId: 'sn',
              sourceSection: 'OnlySN-subscription-1',
              sourceIndex: 1,
              title: 'South Networks',
              nodeCount: 2,
            },
          ],
        };
      }
      return { success: false };
    });

    const combos: Array<{ ps1Quota: string; snQuota: string }> = [
      { ps1Quota: '1', snQuota: '1' },
      { ps1Quota: '0', snQuota: '1' },
      { ps1Quota: '1', snQuota: '0' },
      { ps1Quota: '0', snQuota: '0' },
    ];

    for (const combo of combos) {
      mocks.getConfigSections.mockResolvedValue([
        {
          '.name': 'ps1',
          '.type': 'outbound_source',
          name: 'PS1',
          source_type: 'subscription',
          enabled: '1',
          subscription_urls: ['https://example.invalid/ps1'],
          show_dashboard_metadata: combo.ps1Quota,
        },
        {
          '.name': 'sn',
          '.type': 'outbound_source',
          name: 'sn',
          source_type: 'subscription',
          enabled: '1',
          subscription_urls: ['https://example.invalid/sn'],
          show_dashboard_metadata: combo.snQuota,
        },
        {
          '.name': 'agg',
          '.type': 'outbound_source',
          name: 'Aggregated',
          source_type: 'subscription',
          enabled: '1',
          subscription_urls: ['https://example.invalid/agg'],
          show_dashboard_metadata: '1',
        },
        proxySection({
          '.name': 'Main',
          outbound_source_refs: ['ps1', 'sn', 'agg'],
          urltests: undefined,
          urltest_settings: undefined,
        }),
        proxySection({
          '.name': 'OnlySN',
          outbound_source_refs: ['sn'],
          urltests: undefined,
          urltest_settings: undefined,
        }),
      ]);

      const result = await getDashboardSections();
      expect(result.success).toBe(true);
      const main = result.data.find((s) => s.sectionName === 'Main')!;
      expect(main).toBeDefined();

      const byGroup = {
        'sub:1': main.outbounds.filter((o) => o.sourceGroup === 'sub:1'),
        'sub:2': main.outbounds.filter((o) => o.sourceGroup === 'sub:2'),
        'sub:3': main.outbounds.filter((o) => o.sourceGroup === 'sub:3'),
      };
      expect(byGroup['sub:1'].map((o) => o.code)).toEqual(ps1Nodes);
      expect(byGroup['sub:2'].map((o) => o.code)).toEqual(snNodes);
      expect(byGroup['sub:3'].map((o) => o.code)).toEqual(aggNodes);
      expect(byGroup['sub:1'].every((o) => o.sourceId === 'ps1')).toBe(true);
      expect(byGroup['sub:2'].every((o) => o.sourceId === 'sn')).toBe(true);
      expect(byGroup['sub:3'].every((o) => o.sourceId === 'agg')).toBe(true);
      expect(
        main.outbounds.find((o) => o.code === 'DE Alpha-1')?.displayName,
      ).toBe('DE Alpha-1');

      const visibleSubIds = (main.subscriptionMetadata || []).map(
        (m) =>
          (m as Tachyon.SubscriptionMetadata & { sourceId?: string }).sourceId,
      );
      expect(visibleSubIds.includes('ps1')).toBe(combo.ps1Quota === '1');
      expect(visibleSubIds.includes('sn')).toBe(combo.snQuota === '1');
      expect(visibleSubIds.includes('agg')).toBe(true);
    }

    // Reorder sources in Main (sn first, ps1 second) + add & remove a node on reload
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'sn',
        '.type': 'outbound_source',
        name: 'sn',
        source_type: 'subscription',
        enabled: '1',
        subscription_urls: ['https://example.invalid/sn'],
        show_dashboard_metadata: '1',
      },
      {
        '.name': 'ps1',
        '.type': 'outbound_source',
        name: 'PS1',
        source_type: 'subscription',
        enabled: '1',
        subscription_urls: ['https://example.invalid/ps1'],
        show_dashboard_metadata: '0',
      },
      {
        '.name': 'agg',
        '.type': 'outbound_source',
        name: 'Aggregated',
        source_type: 'subscription',
        enabled: '1',
        subscription_urls: ['https://example.invalid/agg'],
        show_dashboard_metadata: '1',
      },
      proxySection({
        '.name': 'Main',
        outbound_source_refs: ['sn', 'ps1', 'agg'],
        urltests: undefined,
        urltest_settings: undefined,
      }),
    ]);
    const reloaded = await getDashboardSections();
    expect(reloaded.success).toBe(true);
    const reloadedMain = reloaded.data.find((s) => s.sectionName === 'Main')!;
    expect(
      reloadedMain.outbounds
        .filter((o) => o.sourceGroup === 'sub:1')
        .map((o) => o.code),
    ).toEqual(snNodes);
    expect(
      reloadedMain.outbounds
        .filter((o) => o.sourceGroup === 'sub:2')
        .map((o) => o.code),
    ).toEqual(ps1Nodes);
  });

  it('exposes multi-node MASQUE outbound sources individually with node names and MASQUE badges', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.name': 'src_mq_batch',
        '.type': 'outbound_source',
        enabled: '1',
        name: 'Warp Batch Source',
        source_type: 'masque',
        masque_configs: [
          JSON.stringify({
            name: 'warp-AMS-masque-162.159.198.1-4443',
            server: '162.159.198.1',
            server_port: 4443,
            profile: 'cloudflare',
            private_key: 'SYNTH_PRIV_1',
          }),
          JSON.stringify({
            name: 'warp-FRA-masque-162.159.198.2-8443',
            server: '162.159.198.2',
            server_port: 8443,
            profile: 'cloudflare',
            private_key: 'SYNTH_PRIV_2',
          }),
        ],
      } as Tachyon.ConfigSection,
      {
        '.name': 'src_mq_single',
        '.type': 'outbound_source',
        enabled: '1',
        name: 'Single Masque Source',
        source_type: 'masque',
        server: '162.159.198.9',
        server_port: 443,
        masque_private_key: 'SYNTH_SINGLE',
      } as Tachyon.ConfigSection,
      proxySection({
        '.name': 'mq_multi_sec',
        selector_proxy_links: undefined,
        outbound_source_refs: ['src_mq_batch'],
        urltests: undefined,
        urltest_settings: undefined,
      }),
      proxySection({
        '.name': 'mq_single_sec',
        selector_proxy_links: undefined,
        outbound_source_refs: ['src_mq_single'],
        urltests: undefined,
        urltest_settings: undefined,
      }),
    ]);

    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'sel-mq_multi_sec': proxy('Selector', {
            name: 'sel-mq_multi_sec',
            all: [
              'warp-AMS-masque-162.159.198.1-4443',
              'warp-FRA-masque-162.159.198.2-8443',
            ],
            now: 'warp-AMS-masque-162.159.198.1-4443',
          }),
          'warp-AMS-masque-162.159.198.1-4443': proxy('masque', {
            name: 'warp-AMS-masque-162.159.198.1-4443',
            history: [{ time: '2026-12-04T00:00:00Z', delay: 45 }],
          }),
          'warp-FRA-masque-162.159.198.2-8443': proxy('masque', {
            name: 'warp-FRA-masque-162.159.198.2-8443',
            history: [{ time: '2026-12-04T00:00:00Z', delay: 62 }],
          }),
          'Single Masque Source': proxy('masque', {
            name: 'Single Masque Source',
            history: [{ time: '2026-12-04T00:00:00Z', delay: 38 }],
          }),
        },
      },
    });
    mocks.getOutboundMetadata.mockImplementation(async (sec?: string) => {
      if (sec === 'mq_multi_sec') {
        return {
          success: true,
          data: {
            names: {
              'warp-AMS-masque-162.159.198.1-4443':
                'warp-AMS-masque-162.159.198.1-4443',
              'warp-FRA-masque-162.159.198.2-8443':
                'warp-FRA-masque-162.159.198.2-8443',
            },
            protocols: {
              'warp-AMS-masque-162.159.198.1-4443': 'masque',
              'warp-FRA-masque-162.159.198.2-8443': 'masque',
            },
            source_names: {
              'warp-AMS-masque-162.159.198.1-4443': 'Warp Batch Source',
              'warp-FRA-masque-162.159.198.2-8443': 'Warp Batch Source',
            },
          },
        };
      }
      if (sec === 'mq_single_sec') {
        return {
          success: true,
          data: {
            names: {
              'Single Masque Source': 'Single Masque Source',
            },
            protocols: {
              'Single Masque Source': 'masque',
            },
            source_names: {
              'Single Masque Source': 'Single Masque Source',
            },
          },
        };
      }
      return { success: false };
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);

    const multiSec = result.data.find((s) => s.sectionName === 'mq_multi_sec')!;
    expect(multiSec.proxyConfigType).toBe('selector');
    expect(multiSec.outbounds.map((o) => o.displayName)).toEqual([
      'warp-AMS-masque-162.159.198.1-4443',
      'warp-FRA-masque-162.159.198.2-8443',
    ]);
    expect(multiSec.outbounds.map((o) => o.type)).toEqual(['MASQUE', 'MASQUE']);

    const singleSec = result.data.find(
      (s) => s.sectionName === 'mq_single_sec',
    )!;
    expect(singleSec.proxyConfigType).toBe('outbound');
    expect(singleSec.outbounds[0]).toMatchObject({
      displayName: 'Single Masque Source',
      type: 'MASQUE',
    });
  });

  it('filters outbounds by country via applyDashboardServerFilter even when no source_ids/pool are selected (#668)', () => {
    const outbounds: Tachyon.Outbound[] = [
      {
        code: 'srv-fi-1',
        displayName: '🇫🇮 Finland Helsinki 1',
        type: 'VLESS',
        latency: 32,
        selected: false,
      },
      {
        code: 'srv-de-1',
        displayName: '🇩🇪 Germany Frankfurt 1',
        type: 'VLESS',
        latency: 45,
        selected: false,
      },
      {
        code: 'srv-nl-1',
        displayName: '🇳🇱 Netherlands Amsterdam 1',
        type: 'VLESS',
        latency: 50,
        selected: false,
      },
    ];

    const includeSection = proxySection({
      action: 'connection',
      dashboard_filter_mode: 'include',
      dashboard_include_countries: ['FI'],
    });
    const included = applyDashboardServerFilter(includeSection, outbounds);
    expect(included.map((o) => o.code)).toEqual(['srv-fi-1']);

    const excludeSection = proxySection({
      action: 'connection',
      dashboard_filter_mode: 'exclude',
      dashboard_exclude_countries: ['DE'],
    });
    const excluded = applyDashboardServerFilter(excludeSection, outbounds);
    expect(excluded.map((o) => o.code)).toEqual(['srv-fi-1', 'srv-nl-1']);
  });

  it('prefers protocol_labels over runtime WireGuard and supports wireguard source_type', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        '.name': 'wg_sec',
        action: 'proxy',
        selector_proxy_links: undefined,
        urltests: undefined,
        urltest_settings: undefined,
        outbound_source_refs: [
          's_wg',
          's_awg',
          's_awg30',
          's_awg31',
          's_warp',
          's_warp_awg',
        ],
      }),
      {
        '.name': 's_wg',
        '.type': 'outbound_source',
        source_type: 'wireguard',
        name: 'Plain WG',
        enabled: '1',
      },
      {
        '.name': 's_awg',
        '.type': 'outbound_source',
        source_type: 'awg',
        awg_server_address: '198.51.100.2',
        name: 'AWG Generic',
        enabled: '1',
      },
      {
        '.name': 's_awg30',
        '.type': 'outbound_source',
        source_type: 'awg',
        awg_server_address: '198.51.100.3',
        name: 'AWG 3.0',
        enabled: '1',
      },
      {
        '.name': 's_awg31',
        '.type': 'outbound_source',
        source_type: 'awg',
        awg_server_address: '198.51.100.4',
        name: 'AWG 3.1',
        enabled: '1',
      },
      {
        '.name': 's_warp',
        '.type': 'outbound_source',
        source_type: 'warp',
        name: 'WARP Plain',
        enabled: '1',
      },
      {
        '.name': 's_warp_awg',
        '.type': 'outbound_source',
        source_type: 'warp',
        name: 'WARP AWG',
        enabled: '1',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'sel-wg_sec': proxy('Selector', {
            now: 'wg-s_awg31',
            all: [
              'wg-s_wg',
              'wg-s_awg',
              'wg-s_awg30',
              'wg-s_awg31',
              'warp-s_warp',
              'warp-s_warp_awg',
            ],
          }),
          'wg-s_wg': proxy('WireGuard', { name: 'wg-s_wg' }),
          'wg-s_awg': proxy('WireGuard', { name: 'wg-s_awg' }),
          'wg-s_awg30': proxy('WireGuard', { name: 'wg-s_awg30' }),
          'wg-s_awg31': proxy('WireGuard', { name: 'wg-s_awg31' }),
          'warp-s_warp': proxy('WireGuard', { name: 'warp-s_warp' }),
          'warp-s_warp_awg': proxy('WireGuard', { name: 'warp-s_warp_awg' }),
        },
      },
    });
    mocks.getOutboundMetadata.mockResolvedValue({
      success: true,
      data: {
        names: {
          'wg-s_wg': 'Plain WG',
          'wg-s_awg': 'AWG Generic',
          'wg-s_awg30': 'AWG 3.0',
          'wg-s_awg31': 'AWG 3.1',
          'warp-s_warp': 'WARP Plain',
          'warp-s_warp_awg': 'WARP AWG',
        },
        protocols: {
          'wg-s_wg': 'wireguard',
          'wg-s_awg': 'amneziawg',
          'wg-s_awg30': 'amneziawg',
          'wg-s_awg31': 'amneziawg',
          'warp-s_warp': 'warp',
          'warp-s_warp_awg': 'warp',
        },
        protocol_labels: {
          'wg-s_wg': 'WireGuard',
          'wg-s_awg': 'AmneziaWG',
          'wg-s_awg30': 'AmneziaWG 3.0',
          'wg-s_awg31': 'AmneziaWG 3.1',
          'warp-s_warp': 'WARP',
          'warp-s_warp_awg': 'WARP (AWG)',
        },
      },
    });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const sec = result.data.find((s) => s.sectionName === 'wg_sec')!;
    expect(sec.outbounds.map((o) => [o.code, o.type])).toEqual([
      ['wg-s_wg', 'WireGuard'],
      ['wg-s_awg', 'AmneziaWG'],
      ['wg-s_awg30', 'AmneziaWG 3.0'],
      ['wg-s_awg31', 'AmneziaWG 3.1'],
      ['warp-s_warp', 'WARP'],
      ['warp-s_warp_awg', 'WARP (AWG)'],
    ]);
  });

  it('resolves a single direct AWG source (wg-<src_id>) without sel-<section> (#716)', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.type': 'section',
        '.name': 'main',
        name: 'main',
        label: 'Main',
        enabled: '1',
        action: 'proxy',
        outbound_source_refs: ['src_1773949164207'],
      },
      {
        '.type': 'outbound_source',
        '.name': 'src_1773949164207',
        name: 'Home AWG',
        source_type: 'awg',
        enabled: '1',
        amnezia_conf_text:
          '[Interface]\nPrivateKey=test\n[Peer]\nEndpoint=1.2.3.4:51820',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          'wg-src_1773949164207': proxy('WireGuard', {
            name: 'wg-src_1773949164207',
            history: [{ time: '2026-12-06T00:00:00Z', delay: 64 }],
          }),
        },
      },
    });
    mocks.getOutboundMetadata.mockResolvedValue({ success: false, data: null });

    const result = await getDashboardSections();
    expect(result.success).toBe(true);
    const sec = result.data.find((s) => s.sectionName === 'main')!;
    expect(sec.withTagSelect).toBe(false);
    expect(sec.code).toBe('wg-src_1773949164207');
    expect(sec.latencyTestCode).toBe('wg-src_1773949164207');
    expect(sec.outbounds).toHaveLength(1);
    expect(sec.outbounds[0]).toMatchObject({
      code: 'wg-src_1773949164207',
      displayName: 'Home AWG',
      latency: 64,
      type: 'AmneziaWG',
      selected: true,
      runtimeAvailable: true,
    });
  });

  it('does not leak priority active_check_interval=15s into urltest balancer when urltest_active_check_interval is empty (#857)', async () => {
    mocks.getConfigSections.mockResolvedValue([
      proxySection({
        urltests: undefined,
        urltest_settings: undefined,
        balancer_refs: ['bal_fast'],
      }),
      {
        '.name': 'bal_fast',
        '.type': 'balancer',
        enabled: '1',
        balancer_type: 'urltest',
        mode: 'least_test',
        name: 'Fast',
        testing_url: 'https://www.gstatic.com/generate_204',
        check_interval: '3m',
        active_check_interval: '15s',
        urltest_active_check_interval: '',
      },
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          ...clashProxies,
          'main-out': proxy('Selector', {
            name: 'main-out',
            now: 'bal-main-bal_fast',
            all: ['bal-main-bal_fast'],
          }),
          'bal-main-bal_fast': proxy('URLTest', {
            name: 'bal-main-bal_fast',
            mode: 'least_test',
            now: 'main-1-out',
            all: ['main-1-out', 'main-2-out'],
          }),
        },
      },
    });
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        urltestGroups: {
          'bal-main-bal_fast': {
            displayName: 'Fast',
            url: 'https://www.gstatic.com/generate_204',
            interval: '3m',
            active_check_interval: '',
            outbounds: ['main-1-out', 'main-2-out'],
          },
        },
      }),
    );

    const res = await getDashboardSections();
    const utOb = res.data[0].outbounds.find(
      (item) => item.code === 'bal-main-bal_fast',
    );
    expect(utOb?.urlTestInfo?.interval).toBe('3m');
    expect(utOb?.urlTestInfo?.activeCheckInterval).toBeUndefined();
  });

  it('preserves original outbound order when sortMode is default even for dead servers', async () => {
    mocks.getConfigSections.mockResolvedValue([
      {
        '.type': 'settings',
        '.name': 'settings',
        dashboard_sort_mode: 'default',
      },
      proxySection(),
    ]);
    mocks.getClashApiProxies.mockResolvedValue({
      success: true,
      data: {
        proxies: {
          ...clashProxies,
          'main-1-out': proxy('VLESS', {
            name: 'main-1-out',
            history: [{ time: '2026-05-27T00:00:00Z', delay: -1 }],
          }),
          'main-2-out': proxy('VLESS', {
            name: 'main-2-out',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 200 }],
          }),
          'main-3-out': proxy('VLESS', {
            name: 'main-3-out',
            history: [{ time: '2026-05-27T00:00:00Z', delay: 50 }],
          }),
        },
      },
    });
    const res = await getDashboardSections();
    expect(res.success).toBe(true);
    expect(res.data[0].outbounds.map((item) => item.code)).toEqual([
      'main-urltest-out',
      'main-1-out',
      'main-2-out',
      'main-3-out',
    ]);
  });
});
