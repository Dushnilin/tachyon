/* eslint-disable @typescript-eslint/no-explicit-any */
import { describe, expect, it, vi } from 'vitest';

function createButton() {
  return {
    onclick: undefined as (() => void) | undefined,
    replaceChildren: vi.fn(),
    disabled: false,
    title: '',
    classList: { toggle: vi.fn() },
    setAttribute: vi.fn(),
    blur: vi.fn(),
  };
}

const buttons: Record<string, ReturnType<typeof createButton>> = {
  'monitoring-tab-active': createButton(),
  'monitoring-tab-closed': createButton(),
  'monitoring-tab-blocked': createButton(),
  'monitoring-datasource-all': createButton(),
  'monitoring-datasource-core': createButton(),
  'monitoring-datasource-conntrack': createButton(),
  'monitoring-close-all': createButton(),
  'monitoring-pause-toggle': createButton(),
};

function createSvgNode() {
  return { setAttribute: vi.fn(), appendChild: vi.fn() };
}

globalThis.document = {
  body: {} as any,
  documentElement: { lang: 'en' },
  createElement: () => ({}) as any,
  createElementNS: () => createSvgNode() as any,
  getElementById: (id: string) => buttons[id] ?? null,
  querySelector: () => null,
  querySelectorAll: () => [],
  addEventListener: vi.fn(),
  removeEventListener: vi.fn(),
} as any;

(globalThis as any).rpc = { declare: vi.fn() };
(globalThis as any).localStorage = { getItem: vi.fn(), setItem: vi.fn() };
(globalThis as any).E = (tag: string, attrs: any, children: any) => ({
  tag,
  attrs,
  children,
});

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

describe('monitoring renderControls guard', () => {
  it('rewrites tab buttons only when the visible control state changes', async () => {
    const { renderControls } = await import('../initController');
    const active = buttons['monitoring-tab-active'];
    const closed = buttons['monitoring-tab-closed'];

    renderControls();
    renderControls();

    expect(active.replaceChildren).toHaveBeenCalledTimes(1);
    expect(closed.replaceChildren).toHaveBeenCalledTimes(1);
    expect(
      buttons['monitoring-close-all'].replaceChildren,
    ).toHaveBeenCalledTimes(1);
    expect(
      buttons['monitoring-pause-toggle'].replaceChildren,
    ).toHaveBeenCalledTimes(1);

    // Switching the tab is a visible change and must still redraw the counters.
    closed.onclick?.();

    expect(active.replaceChildren).toHaveBeenCalledTimes(2);
    expect(closed.replaceChildren).toHaveBeenCalledTimes(2);
  });

  it('updates All, Tachyon Core and Router Conntrack badge counts accurately across data source filters', async () => {
    const { applyCoreAndConntrackSnapshot, renderControls } = await import(
      '../initController'
    );
    const ctButton = buttons['monitoring-datasource-conntrack'];
    const allButton = buttons['monitoring-datasource-all'];
    const coreButton = buttons['monitoring-datasource-core'];
    buttons['monitoring-tab-active'].onclick?.();
    coreButton.onclick?.();
    ctButton.replaceChildren.mockClear();
    allButton.replaceChildren.mockClear();
    coreButton.replaceChildren.mockClear();

    applyCoreAndConntrackSnapshot(
      {
        connections: [
          {
            id: 'core-1',
            dataSource: 'core',
            chains: ['sec_youtube-out'],
            metadata: {
              network: 'tcp',
              sourceIP: '192.168.1.10',
              destinationIP: '142.250.74.46',
              destinationPort: '443',
              host: 'youtube.com',
              type: 'tproxy',
            },
          },
          {
            id: 'core-direct',
            dataSource: 'core',
            chains: ['direct-out'],
            metadata: {
              network: 'tcp',
              sourceIP: '192.168.1.10',
              destinationIP: '93.184.216.34',
              destinationPort: '443',
              host: 'example.com',
              type: 'tproxy',
            },
          },
          {
            id: 'core-loopback',
            dataSource: 'core',
            chains: ['sec_youtube-out'],
            metadata: {
              network: 'tcp',
              sourceIP: '127.0.0.1',
              destinationIP: '149.154.167.220',
              destinationPort: '443',
              host: 'api.telegram.org',
              inbound: 'service-mixed-in',
              type: 'socks',
            },
          },
        ],
      },
      [
        {
          id: 'ct:udp:192.168.1.10:5000:1.1.1.1:443',
          dataSource: 'conntrack',
          chains: ['direct-out'],
          metadata: {
            network: 'udp',
            sourceIP: '192.168.1.10',
            destinationIP: '1.1.1.1',
            destinationPort: '443',
            type: 'conntrack',
          },
        },
        {
          id: 'ct:tcp:192.168.1.10:5001:8.8.4.4:443',
          dataSource: 'conntrack',
          chains: ['direct-out'],
          metadata: {
            network: 'tcp',
            sourceIP: '192.168.1.10',
            destinationIP: '8.8.4.4',
            destinationPort: '443',
            type: 'conntrack',
          },
        },
      ],
    );
    renderControls();

    const lastCtArgs =
      ctButton.replaceChildren.mock.calls[
        ctButton.replaceChildren.mock.calls.length - 1
      ];
    const lastCoreArgs =
      coreButton.replaceChildren.mock.calls[
        coreButton.replaceChildren.mock.calls.length - 1
      ];
    const lastAllArgs =
      allButton.replaceChildren.mock.calls[
        allButton.replaceChildren.mock.calls.length - 1
      ];
    expect(lastCtArgs?.some((n: any) => String(n?.children) === '2')).toBe(
      true,
    );
    expect(lastCoreArgs?.some((n: any) => String(n?.children) === '1')).toBe(
      true,
    );
    expect(lastAllArgs?.some((n: any) => String(n?.children) === '4')).toBe(
      true,
    );
  });
});
