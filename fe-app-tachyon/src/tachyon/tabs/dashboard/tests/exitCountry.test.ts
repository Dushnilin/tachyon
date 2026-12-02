/* eslint-disable @typescript-eslint/no-explicit-any */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  createExitCountryController,
  createNodeExitCountryController,
  formatExitCountryTooltip,
  isPrivacyModeEnabled,
  maskPublicIp,
  renderExitCountryIndicator,
  renderNodeExitCountryCellContent,
  setPrivacyModeEnabled,
} from '../exitCountry';

function createMockEl(tag: string): any {
  const attrs: Record<string, string> = {};
  const listeners: Record<string, Array<(ev: any) => void>> = {};
  const el: any = {
    tagName: tag.toUpperCase(),
    children: [] as any[],
    style: {},
    className: '',
    textContent: '',
    setAttribute(k: string, v: string) {
      attrs[k] = String(v);
      if (k === 'class') el.className = String(v);
    },
    getAttribute: (k: string) => attrs[k] ?? null,
    addEventListener(type: string, cb: (ev: any) => void) {
      if (!listeners[type]) listeners[type] = [];
      listeners[type].push(cb);
    },
    click() {
      const ev = { preventDefault() {}, stopPropagation() {} };
      (listeners.click || []).forEach((fn) => fn(ev));
    },
    appendChild(child: any) {
      if (child != null && child !== '') {
        el.children.push(child);
      }
      return child;
    },
  };
  return el;
}

describe('Issue #499: Dashboard actual exit country indicator', () => {
  beforeEach(() => {
    const store = new Map<string, string>();
    (globalThis as any).localStorage = {
      getItem: (k: string) => (store.has(k) ? store.get(k)! : null),
      setItem: (k: string, v: string) => store.set(k, String(v)),
    };
    const body = createMockEl('body');
    body.dataset = {};
    body.classList = {
      _set: new Set<string>(),
      add(c: string) {
        this._set.add(c);
      },
      remove(c: string) {
        this._set.delete(c);
      },
      toggle(c: string, force?: boolean) {
        const should = force !== undefined ? force : !this._set.has(c);
        if (should) this._set.add(c);
        else this._set.delete(c);
        return should;
      },
      contains(c: string) {
        return this._set.has(c);
      },
    };
    (globalThis as any).document = {
      documentElement: { lang: 'ru' },
      body,
      createElementNS: (_ns: string, tag: string) => createMockEl(tag),
      addEventListener: () => {},
    };
    (globalThis as any).window = {
      dispatchEvent: () => true,
    };
    (globalThis as any).E = (tag: string, attrs?: any, children?: any) => {
      const el = createMockEl(tag);
      if (attrs) {
        for (const [k, v] of Object.entries(attrs)) {
          if (v === undefined || v === null) continue;
          if (k === 'click' && typeof v === 'function') {
            el.addEventListener('click', v as any);
          } else {
            el.setAttribute(k, String(v));
          }
        }
      }
      const add = (c: any) => {
        if (c == null || c === '') return;
        if (Array.isArray(c)) c.forEach(add);
        else if (typeof c === 'object') el.appendChild(c);
        else el.textContent += String(c);
      };
      add(children);
      return el;
    };
    setPrivacyModeEnabled(false);
  });

  it('renders flag + ISO country code, shows IP/source in tooltip, and masks IP under Alt+P privacy mode', () => {
    const onRefresh = vi.fn();
    const state = {
      loading: false,
      activeNode: 'nl-ams-01',
      error: '',
      data: {
        ok: true,
        country_code: 'NL',
        ip: '203.0.113.42',
        active_node: 'nl-ams-01',
        source: 'cloudflare',
        checked_at: 1700000000,
        cached: false,
      },
    };

    const elPublic = renderExitCountryIndicator(state, onRefresh, false);
    expect(elPublic.getAttribute('data-exit-country-indicator')).toBe('1');
    expect(elPublic.getAttribute('data-country-code')).toBe('NL');
    expect(elPublic.children[0].textContent).toContain('NL');
    expect(elPublic.children[0].textContent).toContain('🇳🇱');
    expect(elPublic.getAttribute('title')).toContain('203.0.113.42');
    expect(elPublic.getAttribute('title')).toContain('cloudflare');

    // Click triggers manual refresh callback
    elPublic.click();
    expect(onRefresh).toHaveBeenCalledTimes(1);

    // Privacy mode masks IP while preserving flag + 2-letter code
    setPrivacyModeEnabled(true);
    expect(isPrivacyModeEnabled()).toBe(true);
    const elPrivate = renderExitCountryIndicator(state, onRefresh, true);
    expect(elPrivate.children[0].textContent).toContain('🇳🇱');
    expect(elPrivate.children[0].textContent).toContain('NL');
    expect(elPrivate.getAttribute('title')).not.toContain('203.0.113.42');
    expect(elPrivate.getAttribute('title')).toContain('•••.•••.•••.•••');
    expect(maskPublicIp('2001:db8::1', true)).toBe('••••:••••:••••');
    expect(formatExitCountryTooltip(state, true)).not.toContain('203.0.113.42');
  });

  it('auto-updates on active node switch and ignores stale out-of-order responses', async () => {
    let resolveFirst!: (val: any) => void;
    let resolveSecond!: (val: any) => void;
    const calls: Array<{ refresh?: boolean; node?: string }> = [];

    const fetcher = vi.fn((opts?: { refresh?: boolean; node?: string }) => {
      calls.push({ ...opts });
      return new Promise<any>((resolve) => {
        if (calls.length === 1) resolveFirst = resolve;
        else resolveSecond = resolve;
      });
    });

    const updates: any[] = [];
    const ctrl = createExitCountryController({
      fetcher,
      onUpdate: (st) => updates.push(st),
    });

    // Initial node sync -> fetch #1 (cached allowed)
    ctrl.syncActiveNode('de-fra-01');
    expect(calls[0]).toEqual({ refresh: false, node: 'de-fra-01' });

    // User switches active node BEFORE fetch #1 resolves -> fetch #2 (refresh=true)
    ctrl.syncActiveNode('nl-ams-02');
    expect(calls[1]).toEqual({ refresh: true, node: 'nl-ams-02' });

    // Resolve fetch #2 FIRST (NL)
    resolveSecond({
      success: true,
      data: {
        ok: true,
        country_code: 'NL',
        ip: '198.51.100.22',
        active_node: 'nl-ams-02',
        source: 'cloudflare',
        checked_at: 1700000010,
        cached: false,
      },
    });
    await Promise.resolve();
    expect(ctrl.getState().data?.country_code).toBe('NL');

    // Now stale fetch #1 resolves LATE (DE) — MUST BE IGNORED
    resolveFirst({
      success: true,
      data: {
        ok: true,
        country_code: 'DE',
        ip: '198.51.100.11',
        active_node: 'de-fra-01',
        source: 'ipwhois',
        checked_at: 1700000001,
        cached: false,
      },
    });
    await Promise.resolve();

    expect(ctrl.getState().data?.country_code).toBe('NL');
    expect(ctrl.getState().activeNode).toBe('nl-ams-02');
    expect(updates[updates.length - 1]?.data?.country_code).toBe('NL');
  });
});

describe('Issue #641: Per-node exit country controller & cell rendering', () => {
  beforeEach(() => {
    const store = new Map<string, string>();
    (globalThis as any).localStorage = {
      getItem: (k: string) => (store.has(k) ? store.get(k)! : null),
      setItem: (k: string, v: string) => store.set(k, String(v)),
    };
    const body = createMockEl('body');
    body.dataset = {};
    body.classList = {
      _set: new Set<string>(),
      add(c: string) {
        this._set.add(c);
      },
      remove(c: string) {
        this._set.delete(c);
      },
      toggle(c: string, force?: boolean) {
        const should = force !== undefined ? force : !this._set.has(c);
        if (should) this._set.add(c);
        else this._set.delete(c);
        return should;
      },
      contains(c: string) {
        return this._set.has(c);
      },
    };
    (globalThis as any).document = {
      documentElement: { lang: 'ru' },
      body,
      createElementNS: (_ns: string, tag: string) => createMockEl(tag),
      addEventListener: () => {},
    };
    (globalThis as any).window = {
      dispatchEvent: () => true,
    };
    (globalThis as any).E = (tag: string, attrs?: any, children?: any) => {
      const el = createMockEl(tag);
      if (attrs) {
        for (const [k, v] of Object.entries(attrs)) {
          if (v === undefined || v === null) continue;
          if (k === 'click' && typeof v === 'function') {
            el.addEventListener('click', v as any);
          } else {
            el.setAttribute(k, String(v));
          }
        }
      }
      const add = (c: any) => {
        if (c == null || c === '') return;
        if (Array.isArray(c)) c.forEach(add);
        else if (typeof c === 'object') el.appendChild(c);
        else el.textContent += String(c);
      };
      add(children);
      return el;
    };
    setPrivacyModeEnabled(false);
  });

  it('loads valid cached results from localStorage on init and ignores expired entries', () => {
    const now = Date.now();
    localStorage.setItem(
      'tachyon_node_exit_countries_v1',
      JSON.stringify({
        'lv-rix-01': {
          countryCode: 'lv',
          ip: '198.51.100.10',
          checkedAt: now - 5 * 60 * 1000,
        },
        'old-expired': {
          countryCode: 'de',
          ip: '198.51.100.11',
          checkedAt: now - 40 * 60 * 1000,
        },
      }),
    );

    const fetcher = vi.fn().mockResolvedValue({
      success: true,
      data: {
        ok: true,
        country_code: 'DE',
        ip: '198.51.100.12',
        active_node: 'old-expired',
        source: 'cloudflare',
        checked_at: 1700000000,
        cached: false,
      },
    });
    const ctrl = createNodeExitCountryController({
      fetcher,
      onNodeUpdate: () => {},
    });

    const cached = ctrl.getEntry('lv-rix-01');
    expect(cached).toMatchObject({
      status: 'ok',
      countryCode: 'LV',
      ip: '198.51.100.10',
    });
    expect(ctrl.getEntry('old-expired')).toBeUndefined();

    // ensureNodes skips cached valid entry and direct-out, fetches only expired one
    ctrl.ensureNodes(['lv-rix-01', 'old-expired', 'direct-out']);
    expect(fetcher).toHaveBeenCalledTimes(1);
    expect(fetcher).toHaveBeenCalledWith({
      refresh: false,
      node: 'old-expired',
    });
  });

  it('limits concurrent fetches to <= 3 during bulk ensureNodes', async () => {
    let active = 0;
    let maxActive = 0;
    const resolvers = new Map<string, (val: any) => void>();

    const fetcher = vi.fn((opts: { refresh?: boolean; node: string }) => {
      active += 1;
      maxActive = Math.max(maxActive, active);
      return new Promise<any>((resolve) => {
        resolvers.set(opts.node, (val) => {
          active -= 1;
          resolve(val);
        });
      });
    });

    const ctrl = createNodeExitCountryController({
      fetcher,
      onNodeUpdate: () => {},
    });

    ctrl.ensureNodes(['n1', 'n2', 'n3', 'n4', 'n5', 'n6', 'n1']);
    expect(fetcher).toHaveBeenCalledTimes(3);
    expect(maxActive).toBe(3);

    // Resolve n1 -> n4 starts immediately
    resolvers.get('n1')!({
      success: true,
      data: {
        ok: true,
        country_code: 'NL',
        ip: '198.51.100.1',
        active_node: 'n1',
        source: 'cloudflare',
        checked_at: 1700000000,
        cached: false,
      },
    });
    await new Promise((r) => setTimeout(r, 0));

    expect(fetcher).toHaveBeenCalledTimes(4);
    expect(maxActive).toBe(3);

    // Resolve remaining nodes
    for (const node of ['n2', 'n3', 'n4', 'n5', 'n6']) {
      resolvers.get(node)?.({
        success: true,
        data: {
          ok: true,
          country_code: 'DE',
          ip: '198.51.100.2',
          active_node: node,
          source: 'cloudflare',
          checked_at: 1700000000,
          cached: false,
        },
      });
      await new Promise((r) => setTimeout(r, 0));
    }

    expect(fetcher).toHaveBeenCalledTimes(6);
    expect(maxActive).toBe(3);
    expect(ctrl.getEntry('n6')?.countryCode).toBe('DE');
  });

  it('refreshNode sends refresh=true only for that node and deduplicates concurrent refreshes', async () => {
    let resolveFn!: (val: any) => void;
    const fetcher = vi.fn(
      () =>
        new Promise<any>((resolve) => {
          resolveFn = resolve;
        }),
    );

    const ctrl = createNodeExitCountryController({
      fetcher,
      onNodeUpdate: () => {},
    });

    const p1 = ctrl.refreshNode('fi-hel-01');
    const p2 = ctrl.refreshNode('fi-hel-01');
    expect(fetcher).toHaveBeenCalledTimes(1);
    expect(fetcher).toHaveBeenCalledWith({ refresh: true, node: 'fi-hel-01' });

    resolveFn({
      success: true,
      data: {
        ok: true,
        country_code: 'FI',
        ip: '198.51.100.55',
        active_node: 'fi-hel-01',
        source: 'cloudflare',
        checked_at: 1700000000,
        cached: false,
      },
    });

    const [r1, r2] = await Promise.all([p1, p2]);
    expect(r1.status).toBe('ok');
    expect(r1.countryCode).toBe('FI');
    expect(r2.countryCode).toBe('FI');
  });

  it('sets status=error on ok:false, rejection, or mismatched active_node without substituting another country, and does not auto-retry', async () => {
    const fetcher = vi
      .fn()
      .mockResolvedValueOnce({
        success: true,
        data: {
          ok: true,
          country_code: 'LV',
          ip: '198.51.100.10',
          active_node: 'lv-rix-01',
          source: 'cloudflare',
          checked_at: 1700000000,
          cached: false,
        },
      })
      // Refresh returns ok: false (and even attempts to pass a fallback country_code)
      .mockResolvedValueOnce({
        success: true,
        data: {
          ok: false,
          country_code: 'RU',
          ip: '192.0.2.1',
          active_node: 'direct-out',
          source: 'none',
          checked_at: 1700000001,
          cached: false,
          error: 'proxy unreachable',
        },
      })
      // Second node rejects
      .mockRejectedValueOnce(new Error('timeout'))
      // Third node returns mismatched active_node
      .mockResolvedValueOnce({
        success: true,
        data: {
          ok: true,
          country_code: 'US',
          ip: '198.51.100.99',
          active_node: 'other-active-node',
          source: 'cloudflare',
          checked_at: 1700000002,
          cached: false,
        },
      });

    const ctrl = createNodeExitCountryController({
      fetcher,
      onNodeUpdate: () => {},
    });

    await ctrl.refreshNode('lv-rix-01');
    expect(ctrl.getEntry('lv-rix-01')?.countryCode).toBe('LV');

    // Refresh fails -> old countryCode MUST be cleared and status MUST become error
    const errRes = await ctrl.refreshNode('lv-rix-01');
    expect(errRes.status).toBe('error');
    expect(errRes.countryCode).toBeUndefined();
    expect(ctrl.getEntry('lv-rix-01')?.status).toBe('error');
    expect(ctrl.getEntry('lv-rix-01')?.countryCode).toBeUndefined();

    // Rejection -> error
    await ctrl.refreshNode('bad-node');
    expect(ctrl.getEntry('bad-node')?.status).toBe('error');
    expect(ctrl.getEntry('bad-node')?.countryCode).toBeUndefined();

    // Mismatched active_node -> error (must not substitute US from active node)
    await ctrl.refreshNode('de-fra-01');
    expect(ctrl.getEntry('de-fra-01')?.status).toBe('error');
    expect(ctrl.getEntry('de-fra-01')?.countryCode).toBeUndefined();

    // Subsequent ensureNodes MUST NOT auto-retry nodes in error state
    const callsBefore = fetcher.mock.calls.length;
    ctrl.ensureNodes(['lv-rix-01', 'bad-node', 'de-fra-01']);
    await new Promise((r) => setTimeout(r, 0));
    expect(fetcher).toHaveBeenCalledTimes(callsBefore);
  });

  it('renders cell content for loading, ok (with privacy masking), and error states', () => {
    const loadingEl = renderNodeExitCountryCellContent(
      { status: 'loading', loading: true },
      { isRu: true, privacyEnabled: false },
    );
    expect(loadingEl.getAttribute('data-exit-country-state')).toBe('loading');

    const okEl = renderNodeExitCountryCellContent(
      {
        status: 'ok',
        countryCode: 'LV',
        ip: '198.51.100.77',
        checkedAt: Date.now(),
      },
      { isRu: true, privacyEnabled: false },
    );
    expect(okEl.getAttribute('data-exit-country-state')).toBe('ok');
    expect(okEl.getAttribute('data-country-code')).toBe('LV');
    expect(okEl.getAttribute('title')).toContain('198.51.100.77');

    const okPrivateEl = renderNodeExitCountryCellContent(
      {
        status: 'ok',
        countryCode: 'LV',
        ip: '198.51.100.77',
        checkedAt: Date.now(),
      },
      { isRu: true, privacyEnabled: true },
    );
    expect(okPrivateEl.getAttribute('title')).not.toContain('198.51.100.77');
    expect(okPrivateEl.getAttribute('title')).toContain('•••.•••.•••.•••');

    const errEl = renderNodeExitCountryCellContent(
      { status: 'error', error: 'timeout' },
      { isRu: true, privacyEnabled: false },
    );
    expect(errEl.getAttribute('data-exit-country-state')).toBe('error');
    expect(errEl.textContent).toBe('—');
    expect(errEl.getAttribute('title')).toContain('timeout');
  });
});
