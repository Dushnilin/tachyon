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
});
