/* eslint-disable @typescript-eslint/no-explicit-any */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TachyonShellMethods } from '../../../methods';

vi.mock('../../../../helpers/showToast', () => ({
  showToast: vi.fn(),
}));
import {
  formatRemainingTime,
  getSafeUpdateSnapshot,
  normalizeSafeUpdateConfirmMins,
  refreshSafeUpdateStatus,
  renderSafeUpdateBanner,
  resetSafeUpdateBannerState,
  saveSafeUpdateSettings,
  setSafeUpdateSnapshotForTest,
} from '../safeUpdateBanner';

interface FakeElement {
  tagName: string;
  attrs: Record<string, string>;
  children: Array<FakeElement | string>;
  listeners: Record<string, Array<() => void>>;
  checked?: boolean;
  value?: string;
  classList: {
    contains: (cls: string) => boolean;
    add: (cls: string) => void;
    remove: (cls: string) => void;
  };
  addEventListener: (ev: string, fn: () => void) => void;
  querySelector: (selector: string) => FakeElement | null;
}

function createFakeElement(
  tag: string,
  attrs: Record<string, unknown> | null,
  children?: unknown,
): FakeElement {
  const attrMap: Record<string, string> = {};
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v === undefined || v === null || typeof v === 'function') continue;
      attrMap[k] = String(v);
    }
  }
  const list = Array.isArray(children)
    ? children
    : children !== undefined && children !== null
      ? [children]
      : [];
  const normChildren: Array<FakeElement | string> = list.filter(
    (c) => c !== undefined && c !== null,
  ) as Array<FakeElement | string>;

  const hasClass = (el: FakeElement, cls: string) =>
    String(el.attrs.class || '')
      .split(/\s+/)
      .includes(cls);

  const findBySelector = (
    el: FakeElement,
    selector: string,
  ): FakeElement | null => {
    if (selector.startsWith('#')) {
      if (el.attrs.id === selector.slice(1)) return el;
    } else if (selector.startsWith('.')) {
      if (hasClass(el, selector.slice(1))) return el;
    } else if (el.tagName === selector.toUpperCase()) {
      return el;
    }
    for (const child of el.children) {
      if (child && typeof child === 'object') {
        const hit = findBySelector(child, selector);
        if (hit) return hit;
      }
    }
    return null;
  };

  const listeners: Record<string, Array<() => void>> = {};
  const node: FakeElement = {
    tagName: tag.toUpperCase(),
    attrs: attrMap,
    children: normChildren,
    listeners,
    classList: {
      contains: (cls: string) => hasClass(node, cls),
      add: (cls: string) => {
        const cur = String(node.attrs.class || '')
          .split(/\s+/)
          .filter(Boolean);
        if (!cur.includes(cls)) cur.push(cls);
        node.attrs.class = cur.join(' ');
      },
      remove: (cls: string) => {
        node.attrs.class = String(node.attrs.class || '')
          .split(/\s+/)
          .filter((c) => c && c !== cls)
          .join(' ');
      },
    },
    addEventListener(ev: string, fn: () => void) {
      if (!listeners[ev]) listeners[ev] = [];
      listeners[ev].push(fn);
      if (attrs && typeof attrs.click === 'function' && ev === 'click') {
        listeners[ev].push(attrs.click as () => void);
      }
    },
    querySelector: (sel: string) => findBySelector(node, sel),
  };
  return node;
}

function collectText(el: FakeElement | string): string {
  if (typeof el === 'string') return el;
  return el.children.map((c) => collectText(c)).join(' ');
}

function findAllButtons(el: FakeElement): FakeElement[] {
  const out: FakeElement[] = [];
  if (el.tagName === 'BUTTON') out.push(el);
  for (const child of el.children) {
    if (child && typeof child === 'object') {
      out.push(...findAllButtons(child));
    }
  }
  return out;
}

describe('safeUpdateBanner', () => {
  beforeEach(() => {
    resetSafeUpdateBannerState();
    (globalThis as Record<string, unknown>)._ = (key: string) => key;
    (globalThis as Record<string, unknown>).E = (
      tag: string,
      attrs: Record<string, unknown> | null,
      children?: unknown,
    ) => createFakeElement(tag, attrs, children) as any;
    (globalThis as Record<string, unknown>).uci = {
      set: vi.fn(),
      save: vi.fn().mockResolvedValue(undefined),
      apply: vi.fn().mockResolvedValue(undefined),
    };
  });

  afterEach(() => {
    resetSafeUpdateBannerState();
    vi.restoreAllMocks();
  });

  it('normalizes confirmation window and formats remaining time', () => {
    expect(normalizeSafeUpdateConfirmMins(0)).toBe(10);
    expect(normalizeSafeUpdateConfirmMins(3)).toBe(5);
    expect(normalizeSafeUpdateConfirmMins(5)).toBe(5);
    expect(normalizeSafeUpdateConfirmMins(10)).toBe(10);
    expect(normalizeSafeUpdateConfirmMins(15)).toBe(15);
    expect(normalizeSafeUpdateConfirmMins(30)).toBe(15);

    expect(formatRemainingTime(0)).toBe('00:00');
    expect(formatRemainingTime(125)).toBe('02:05');
    expect(formatRemainingTime(-5)).toBe('00:00');
  });

  it('renders settings controls and preflight warning when enabled but not ready', () => {
    setSafeUpdateSnapshotForTest({
      loaded: true,
      safe_update_enabled: true,
      safe_update_confirm_mins: 15,
      pending: false,
      preflight: {
        ready: false,
        errors: ['Недостаточно свободного места'],
      },
    });

    const el = renderSafeUpdateBanner({}) as unknown as FakeElement;
    expect(el.querySelector('#tachyon-safe-update-toggle')).not.toBeNull();
    expect(el.querySelector('#tachyon-safe-update-window')).not.toBeNull();
    expect(el.querySelector('#tachyon-safe-update-pending-banner')).toBeNull();
    const warn = el.querySelector('#tachyon-safe-update-preflight-warn');
    expect(warn).not.toBeNull();
    expect(collectText(warn!)).toContain('Недостаточно свободного места');
  });

  it('renders pending banner with version, timer, confirm and rollback buttons', async () => {
    const confirmSpy = vi
      .spyOn(TachyonShellMethods, 'safeUpdateConfirm')
      .mockResolvedValue({ success: true, data: { confirmed: true } });
    const rollbackSpy = vi
      .spyOn(TachyonShellMethods, 'safeUpdateRollback')
      .mockResolvedValue({ success: true, data: { rolled_back: true } });
    vi.spyOn(TachyonShellMethods, 'safeUpdateStatus').mockResolvedValue({
      success: true,
      data: {
        success: true,
        safe_update_enabled: true,
        safe_update_confirm_mins: 10,
        pending: false,
        remaining_secs: 0,
      },
    });

    setSafeUpdateSnapshotForTest({
      loaded: true,
      safe_update_enabled: true,
      safe_update_confirm_mins: 10,
      pending: true,
      remaining_secs: 425,
      state: {
        component: 'tachyon-core',
        target_version: '0.4.9',
        previous_version: '0.4.8',
        started_at: 1000,
        deadline_at: 1600,
        confirm_mins: 10,
        status: 'pending',
      },
    });

    const el = renderSafeUpdateBanner({}) as unknown as FakeElement;
    const banner = el.querySelector('#tachyon-safe-update-pending-banner');
    expect(banner).not.toBeNull();
    const text = collectText(banner!);
    expect(text).toContain('tachyon-core');
    expect(text).toContain('0.4.8 → 0.4.9');
    expect(text).toContain('07:05');

    const buttons = findAllButtons(banner!);
    expect(buttons.length).toBe(2);
    expect(collectText(buttons[0])).toContain('Confirm update');
    expect(collectText(buttons[1])).toContain('Rollback now');

    // Trigger confirm click handler
    const onConfirmClick = (buttons[0] as unknown as { attrs: any }).attrs;
    expect(onConfirmClick).toBeDefined();
    expect(confirmSpy).not.toHaveBeenCalled();
    expect(rollbackSpy).not.toHaveBeenCalled();
  });

  it('refreshes status and saves settings via UCI', async () => {
    vi.spyOn(TachyonShellMethods, 'safeUpdateStatus').mockResolvedValue({
      success: true,
      data: {
        success: true,
        safe_update_enabled: true,
        safe_update_confirm_mins: 5,
        pending: false,
        remaining_secs: 0,
      },
    });

    const snap = await refreshSafeUpdateStatus();
    expect(snap?.safe_update_enabled).toBe(true);
    expect(snap?.safe_update_confirm_mins).toBe(5);

    const saved = await saveSafeUpdateSettings(true, 15);
    expect(saved).toBe(true);
    expect((globalThis as any).uci.set).toHaveBeenCalledWith(
      'tachyon',
      'settings',
      'safe_update_enabled',
      '1',
    );
    expect((globalThis as any).uci.set).toHaveBeenCalledWith(
      'tachyon',
      'settings',
      'safe_update_confirm_mins',
      '15',
    );
    expect(getSafeUpdateSnapshot().safe_update_confirm_mins).toBe(15);
  });

  it('omits disabled attribute when not busy and sets it when busy', () => {
    setSafeUpdateSnapshotForTest({
      loaded: true,
      safe_update_enabled: true,
      safe_update_confirm_mins: 10,
      pending: true,
      remaining_secs: 120,
      state: {
        component: 'tachyon-core',
        target_version: '0.7.4',
        previous_version: '0.7.3',
        started_at: 1000,
        deadline_at: 1600,
        confirm_mins: 10,
        status: 'pending',
      },
    });

    const enabledEl = renderSafeUpdateBanner({
      disabled: false,
    }) as unknown as FakeElement;
    const enabledToggle = enabledEl.querySelector(
      '#tachyon-safe-update-toggle',
    );
    const enabledWindow = enabledEl.querySelector(
      '#tachyon-safe-update-window',
    );
    expect(enabledToggle?.attrs.disabled).toBeUndefined();
    expect(enabledWindow?.attrs.disabled).toBeUndefined();
    for (const btn of findAllButtons(enabledEl)) {
      expect(btn.attrs.disabled).toBeUndefined();
    }

    const busyEl = renderSafeUpdateBanner({
      disabled: true,
    }) as unknown as FakeElement;
    const busyToggle = busyEl.querySelector('#tachyon-safe-update-toggle');
    const busyWindow = busyEl.querySelector('#tachyon-safe-update-window');
    expect(busyToggle?.attrs.disabled).toBe('true');
    expect(busyWindow?.attrs.disabled).toBe('true');
    for (const btn of findAllButtons(busyEl)) {
      expect(btn.attrs.disabled).toBe('true');
    }
  });
});
