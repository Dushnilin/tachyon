/* eslint-disable @typescript-eslint/no-explicit-any */
import { describe, it, expect, vi, beforeEach } from 'vitest';

class MockMutationObserver {
  observe() {}
  disconnect() {}
  takeRecords() {
    return [];
  }
}
globalThis.MutationObserver = MockMutationObserver as any;

globalThis.document = {
  body: {} as any,
  createElement: () => ({}) as any,
  getElementById: () => null,
  querySelector: () => null,
  querySelectorAll: () => [],
} as any;

(globalThis as any).rpc = { declare: vi.fn() };
(globalThis as any).localStorage = { getItem: vi.fn(), setItem: vi.fn() };

vi.mock('../../../helpers', () => ({
  canUseDirectClashApi: vi.fn().mockReturnValue(true),
  getClashWsUrl: vi.fn().mockReturnValue('ws://127.0.0.1:9090'),
  onMount: vi.fn().mockImplementation(() => Promise.resolve()),
  prettyBytes: vi.fn().mockReturnValue('0 B'),
  showToast: vi.fn(),
}));

vi.mock('../../../services/runtimeUiState.service', () => ({
  getCachedRuntimeUiState: vi.fn().mockReturnValue(null),
  refreshRuntimeUiState: vi.fn().mockResolvedValue(null),
  subscribeRuntimeUiState: vi.fn(),
}));

describe('monitoring initController', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    (globalThis as any).E = vi
      .fn()
      .mockImplementation((tag) => document.createElement(tag));
    (globalThis as any).ui = {
      showModal: vi.fn(),
      hideModal: vi.fn(),
      addNotification: vi.fn(),
    } as any;
    (globalThis as any).uci = {
      sections: vi.fn().mockResolvedValue([]),
    } as any;
  });

  it('should export initController function', async () => {
    const { initController } = await import('../initController');
    expect(typeof initController).toBe('function');
  });

  it('renders connection durations on the one-second display resolution', async () => {
    const { RENDER_INTERVAL_MS } = await import('../initController');
    expect(RENDER_INTERVAL_MS).toBe(1000);
  });

  it('should resolve route display names correctly for built-in and section tags', async () => {
    const { buildRouteDisplayNames, getRouteDisplayNameByTag, getRoute } =
      await import('../initController');

    buildRouteDisplayNames([
      {
        '.name': 'vpn',
        '.type': 'section',
        label: 'My VPN',
        enabled: '1',
      } as any,
      {
        '.name': 'desync',
        '.type': 'section',
        label: 'Desync YouTube',
        enabled: '1',
      } as any,
    ]);

    // Built-in tags
    expect(getRouteDisplayNameByTag('bypass-out')).toBe('Bypass');
    expect(getRouteDisplayNameByTag('direct-out')).toBe('direct');
    expect(getRouteDisplayNameByTag('tachyon-failover')).toBe('Failover');

    // Section root tags
    expect(getRouteDisplayNameByTag('vpn-out')).toBe('My VPN');
    expect(getRouteDisplayNameByTag('desync-out')).toBe('Desync YouTube');

    // Section sub-outbounds (numeric, named, priority, json)
    expect(getRouteDisplayNameByTag('vpn-1-out')).toBe('My VPN');
    expect(getRouteDisplayNameByTag('vpn-priority-1-out')).toBe('My VPN');
    expect(getRouteDisplayNameByTag('vpn-json-1-out')).toBe('My VPN');
    expect(getRouteDisplayNameByTag('vpn-interface-1-out')).toBe('My VPN');
    expect(getRouteDisplayNameByTag('desync-1-out')).toBe('Desync YouTube');

    // Direct section name matching
    expect(getRouteDisplayNameByTag('vpn')).toBe('My VPN');
    expect(getRouteDisplayNameByTag('desync')).toBe('Desync YouTube');

    // Unknown tag returns empty string
    expect(getRouteDisplayNameByTag('unknown-out')).toBe('');

    // getRoute helper with chains and fallback rule
    expect(
      getRoute({
        id: '1',
        metadata: {},
        chains: ['tproxy-in', 'vpn-priority-1-out'],
        lastSeenAt: Date.now(),
      } as any),
    ).toBe('My VPN');

    expect(
      getRoute({
        id: '2',
        metadata: {},
        chains: ['tproxy-in', 'desync-out'],
        lastSeenAt: Date.now(),
      } as any),
    ).toBe('Desync YouTube');

    expect(
      getRoute({
        id: '3',
        metadata: {},
        chains: [],
        rule: 'rule-1 => route("desync-out")',
        lastSeenAt: Date.now(),
      } as any),
    ).toBe('Desync YouTube');

    expect(
      getRoute({
        id: '4',
        metadata: {},
        chains: ['tachyon-failover'],
        lastSeenAt: Date.now(),
      } as any),
    ).toBe('Failover');
  });

  it('should exclude non-monitored actions (block, bypass, dns) from routeSections to avoid duplicates', async () => {
    const { buildRouteDisplayNames, getRouteSections } = await import(
      '../filters'
    );

    buildRouteDisplayNames([
      {
        '.name': 'my_vpn',
        '.type': 'section',
        label: 'My VPN',
        action: 'connection',
        enabled: '1',
      } as any,
      {
        '.name': 'block',
        '.type': 'section',
        label: 'block',
        action: 'block',
        enabled: '1',
      } as any,
      {
        '.name': 'ByPass',
        '.type': 'section',
        label: 'ByPass',
        action: 'bypass',
        enabled: '1',
      } as any,
      {
        '.name': 'YandexDns',
        '.type': 'section',
        label: 'YandexDns',
        action: 'dns',
        enabled: '1',
      } as any,
      {
        '.name': 'desync_yt',
        '.type': 'section',
        label: 'Desync YouTube',
        action: 'desync',
        enabled: '1',
      } as any,
      {
        '.name': 'media_dpi',
        '.type': 'section',
        label: 'Core Desync (Direct)',
        action: 'desync',
        enabled: '1',
      } as any,
    ]);

    const sections = getRouteSections();
    expect(sections.map((s) => s.displayName)).toEqual([
      'Desync YouTube',
      'Core Desync (Direct)',
      'My VPN',
    ]);
  });

  it('should retain packet desync sections including Core Desync (Direct) in routes filter', async () => {
    const { buildRouteDisplayNames, getRouteSections } = await import(
      '../filters'
    );
    buildRouteDisplayNames([
      {
        '.name': 'media_dpi',
        '.type': 'section',
        label: 'Core Desync (Direct)',
        action: 'desync',
        enabled: '1',
      } as any,
      {
        '.name': 'block',
        '.type': 'section',
        label: 'block',
        action: 'block',
        enabled: '1',
      } as any,
      {
        '.name': 'ByPass',
        '.type': 'section',
        label: 'ByPass',
        action: 'bypass',
        enabled: '1',
      } as any,
      {
        '.name': 'YandexDns',
        '.type': 'section',
        label: 'YandexDns',
        action: 'dns',
        enabled: '1',
      } as any,
      {
        '.name': 'dns-ai',
        '.type': 'section',
        label: 'dns-ai',
        action: 'dns',
        enabled: '1',
      } as any,
    ]);

    const uniqueRoutes = new Set<string>();
    getRouteSections().forEach(({ displayName }) => {
      if (displayName) uniqueRoutes.add(displayName);
    });

    const routes = Array.from(uniqueRoutes).filter((name) => {
      const lower = name.toLowerCase().trim();
      return lower !== '-' && !lower.includes('failover');
    });

    expect(routes).toContain('Core Desync (Direct)');
    expect(routes).not.toContain('block');
    expect(routes).not.toContain('ByPass');
    expect(routes).not.toContain('YandexDns');
    expect(routes).not.toContain('dns-ai');
  });

  it('highlights only the active QoS preset and formats boost countdown & trace outbounds', async () => {
    const {
      formatBoostRemainingCountdown,
      formatDeviceTraceOutbound,
      isQosPresetActive,
    } = await import('../initController');

    expect(isQosPresetActive('boost', 0, 0, 'boost', 0)).toBe(true);
    expect(isQosPresetActive('boost', 0, 0, 'boost', 15)).toBe(false);
    expect(isQosPresetActive('boost', 15, 600, 'boost', 0)).toBe(false);
    expect(isQosPresetActive('boost', 15, 600, 'boost', 15)).toBe(true);
    expect(isQosPresetActive('boost', 15, 600, 'boost', 30)).toBe(false);
    expect(isQosPresetActive('bulk', 0, 0, 'bulk', 0)).toBe(true);
    expect(isQosPresetActive('bulk', 0, 0, 'boost', 0)).toBe(false);

    expect(formatBoostRemainingCountdown(125)).toBe('02:05');
    expect(formatBoostRemainingCountdown(0)).toBe('00:00');

    expect(
      formatDeviceTraceOutbound({
        outbound: 'src-eu1',
        outbound_label: 'Основной VPN',
        final_node: 'Нидерланды 01',
        chains: ['tproxy-in', 'bal-main-fast', 'src-eu1'],
      }),
    ).toEqual({
      primary: 'Основной VPN → Нидерланды 01',
      title: 'tproxy-in → bal-main-fast → src-eu1',
    });

    expect(
      formatDeviceTraceOutbound({
        outbound: 'direct-out',
        outbound_label: 'Direct',
      }),
    ).toEqual({
      primary: 'Direct',
      title: 'direct-out',
    });
  });
});
