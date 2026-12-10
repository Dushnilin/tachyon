/* eslint-disable @typescript-eslint/no-explicit-any */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  buildFaviconCandidateUrls,
  createSectionIconContent,
} from '../tabs/dashboard/partials/renderOverviewRow';

function createMockElement(
  tag: string,
  attrs: Record<string, any> = {},
  children: any[] = [],
) {
  const listeners = new Map<string, Array<(ev?: any) => void>>();
  const attrMap: Record<string, any> = { ...attrs };
  const el = {
    tagName: tag.toUpperCase(),
    attributes: attrMap,
    children,
    style: { display: attrs.style?.includes('display: none') ? 'none' : '' },
    naturalWidth: 0,
    naturalHeight: 0,
    setAttribute(key: string, val: string) {
      attrMap[key] = val;
      if (key === 'style' && typeof val === 'string') {
        el.style.display = val.includes('display: none') ? 'none' : '';
      }
    },
    getAttribute(key: string) {
      return attrMap[key];
    },
    addEventListener(event: string, cb: (ev?: any) => void) {
      const arr = listeners.get(event) || [];
      arr.push(cb);
      listeners.set(event, arr);
    },
    dispatchEvent(event: string) {
      for (const cb of listeners.get(event) || []) {
        cb({ type: event });
      }
    },
    cloneNode() {
      return createMockElement(tag, attrMap, []);
    },
    appendChild(ch: any) {
      children.push(ch);
      return ch;
    },
  };
  return el;
}

describe('issues #759 and #726 UI regression fixes', () => {
  const g = globalThis as Record<string, any>;
  const savedGlobals: Record<string, any> = {};
  const keysToSave = [
    'E',
    'document',
    'uci',
    'form',
    'ui',
    'rpc',
    'dom',
    'fs',
    'baseclass',
    'main',
    'window',
    'location',
    '_',
  ];

  beforeEach(() => {
    for (const k of keysToSave) {
      savedGlobals[k] = g[k];
    }
    g.E = (tag: string, attrs?: Record<string, any>, children?: any) =>
      createMockElement(
        tag,
        attrs || {},
        Array.isArray(children) ? children : children ? [children] : [],
      );
    g.document = {
      createElementNS: (_ns: string, tag: string) => createMockElement(tag),
    };
  });

  afterEach(() => {
    for (const k of keysToSave) {
      if (savedGlobals[k] === undefined) {
        delete g[k];
      } else {
        g[k] = savedGlobals[k];
      }
    }
    vi.restoreAllMocks();
  });

  it('#759 builds multi-provider favicon candidate list for gosuslugi.ru and happy-decoder.cc', () => {
    expect(buildFaviconCandidateUrls('gosuslugi.ru')).toEqual([
      'https://icons.duckduckgo.com/ip3/gosuslugi.ru.ico',
      'https://gosuslugi.ru/favicon.ico',
      'https://favicon.yandex.net/favicon/gosuslugi.ru',
      'https://www.google.com/s2/favicons?domain=gosuslugi.ru&sz=64',
    ]);
    expect(buildFaviconCandidateUrls('https://happy-decoder.cc/path')).toEqual([
      'https://icons.duckduckgo.com/ip3/happy-decoder.cc.ico',
      'https://happy-decoder.cc/favicon.ico',
      'https://favicon.yandex.net/favicon/happy-decoder.cc',
      'https://www.google.com/s2/favicons?domain=happy-decoder.cc&sz=64',
    ]);
  });

  it('#759 advances favicon fallbacks on error and 1x1 placeholder loads before showing SVG fallback', () => {
    const root = createSectionIconContent(
      { code: 'gov', sectionName: 'gov' } as any,
      { iconNodes: [createMockElement('path') as any] },
      'gosuslugi.ru',
    ) as any;

    const imgEl = root.children[0];
    const svgEl = root.children[1];
    expect(imgEl.getAttribute('src')).toBe(
      'https://icons.duckduckgo.com/ip3/gosuslugi.ru.ico',
    );
    expect(svgEl.style.display).toBe('none');

    // 1st fallback via HTTP 404/error
    imgEl.dispatchEvent('error');
    expect(imgEl.getAttribute('src')).toBe('https://gosuslugi.ru/favicon.ico');

    // 2nd fallback via error -> yandex
    imgEl.dispatchEvent('error');
    expect(imgEl.getAttribute('src')).toBe(
      'https://favicon.yandex.net/favicon/gosuslugi.ru',
    );

    // 3rd fallback via 1x1 transparent PNG response from yandex -> google
    imgEl.naturalWidth = 1;
    imgEl.naturalHeight = 1;
    imgEl.dispatchEvent('load');
    expect(imgEl.getAttribute('src')).toBe(
      'https://www.google.com/s2/favicons?domain=gosuslugi.ru&sz=64',
    );

    // Final error hides img and exposes SVG icon
    imgEl.dispatchEvent('error');
    expect(imgEl.style.display).toBe('none');
    expect(svgEl.style.display).toBe('');
  });

  it('#726-B2 server renderMoreOptionsModal reloads UCI cache when map.data.get returns null after save', async () => {
    const uciStore: Record<string, Record<string, any>> = {};
    const callOrder: string[] = [];

    g._ = (s: string) => s;
    g.main = { TACHYON_UCI_PACKAGE: 'tachyon' };
    g.rpc = { declare: () => () => Promise.resolve({}) };
    g.baseclass = { extend: (obj: any) => obj };
    g.dom = {};
    g.fs = { exec: () => Promise.resolve({ code: 0 }) };
    g.ui = {};
    g.location = { hostname: '192.168.1.1' };
    g.window = { location: { hostname: '192.168.1.1' } };
    g.uci = {
      get: (_pkg: string, sid: string, opt?: string) => {
        const obj = uciStore[sid];
        if (!obj) return null;
        return opt ? (obj[opt] ?? null) : obj;
      },
      set: (_pkg: string, sid: string, opt: string, val: any) => {
        uciStore[sid] = uciStore[sid] || { '.name': sid };
        uciStore[sid][opt] = val;
      },
      unset: (_pkg: string, sid: string, opt: string) => {
        if (uciStore[sid]) delete uciStore[sid][opt];
      },
      sections: () => [],
      unload: vi.fn(async (cfg: string) => {
        callOrder.push(`unload:${cfg}`);
      }),
      load: vi.fn(async (cfg: string) => {
        callOrder.push(`load:${cfg}`);
        uciStore.srv_new = { '.name': 'srv_new', protocol: 'vless' };
      }),
    };
    const superRender = vi.fn(function (this: any, sectionId: string) {
      callOrder.push(`super:${sectionId}`);
      if (!this.map.data.get(this.map.config, sectionId)) {
        throw new TypeError("Cannot read properties of null (reading '.name')");
      }
      return 'ok';
    });
    g.form = {
      GridSection: {
        prototype: {
          renderMoreOptionsModal: superRender,
        },
      },
    };

    const serverMod = await import('../../views/server');
    const serverView = serverMod.default;
    const sectionRef: any = {
      uciconfig: 'tachyon',
      map: {
        config: 'tachyon',
        data: {
          get: (_cfg: string, sid: string) => uciStore[sid] ?? null,
        },
      },
    };
    serverView.configureServerSection(sectionRef, {});

    const res = await sectionRef.renderMoreOptionsModal('srv_new', {});
    expect(res).toBe('ok');
    expect(callOrder).toEqual([
      'unload:tachyon',
      'load:tachyon',
      'super:srv_new',
    ]);
    expect(superRender).toHaveBeenCalledTimes(1);
  });

  it('#726-B3 renderMoreOptionsModal preserves pending creates and recovers missing section without crashing, and getClientPort reads json_inbound listen_port', async () => {
    const uciStore: Record<string, Record<string, any>> = {
      srv_json: {
        '.name': 'srv_json',
        protocol: 'json_inbound',
        inbound_json: JSON.stringify({ type: 'http', listen_port: 8444 }),
      },
    };
    const dataMapStore: Record<string, Record<string, any>> = {};
    const unloadSpy = vi.fn(async () => {});
    const loadSpy = vi.fn(async () => {});

    g._ = (s: string) => s;
    g.main = { TACHYON_UCI_PACKAGE: 'tachyon' };
    g.rpc = { declare: () => () => Promise.resolve({}) };
    g.baseclass = { extend: (obj: any) => obj };
    g.dom = {};
    g.fs = { exec: () => Promise.resolve({ code: 0 }) };
    g.ui = {};
    g.location = { hostname: '192.168.1.1' };
    g.window = { location: { hostname: '192.168.1.1' } };
    g.uci = {
      state: {
        creates: {
          tachyon: {
            srv_pending: { '.name': 'srv_pending', protocol: 'vless' },
          },
        },
      },
      get: (_pkg: string, sid: string, opt?: string) => {
        const obj = uciStore[sid] ?? dataMapStore[sid];
        if (!obj) return null;
        return opt ? (obj[opt] ?? null) : obj;
      },
      set: (_pkg: string, sid: string, opt: string, val: any) => {
        dataMapStore[sid] = dataMapStore[sid] || { '.name': sid };
        dataMapStore[sid][opt] = val;
      },
      unset: () => {},
      sections: () => [],
      unload: unloadSpy,
      load: loadSpy,
    };
    g.form = {
      GridSection: {
        prototype: {
          renderMoreOptionsModal: vi.fn(function (this: any, sid: string) {
            const rec = this.map.data.get(this.map.config, sid);
            if (!rec) {
              throw new TypeError(
                "Cannot read properties of null (reading '.name')",
              );
            }
            return rec['.name'];
          }),
        },
      },
    };

    const serverMod = await import('../../views/server');
    const serverView = serverMod.default;
    const sectionRef: any = {
      uciconfig: 'tachyon',
      sectiontype: 'server',
      map: {
        config: 'tachyon',
        data: {
          get: (_cfg: string, sid: string) => dataMapStore[sid] ?? null,
          add: (_cfg: string, _type: string, sid: string) => {
            dataMapStore[sid] = { '.name': sid };
            return sid;
          },
        },
      },
    };
    serverView.configureServerSection(sectionRef, {});

    const res = await sectionRef.renderMoreOptionsModal('srv_pending', {});
    expect(res).toBe('srv_pending');
    expect(unloadSpy).not.toHaveBeenCalled();
    expect(loadSpy).not.toHaveBeenCalled();
    expect(serverView.getClientPort('srv_json')).toBe('8444');
  });

  it('exposes all 23 server inbound protocols (plus AWG 3.1/2.0 presets) in Studio create templates and Connection Wizard', async () => {
    g._ = (s: string) => s;
    g.L = { tr: (ru: string, en: string) => en || ru };
    g.document = {
      documentElement: { lang: 'en' },
      querySelector: () => null,
      createElement: (tag: string) => createMockElement(tag),
    };

    const { getQuickCreateTemplates } = await import('../studioDeck');
    const { INBOUND_PROTOCOLS } = await import('../connectionWizard');

    const expectedProtocols = [
      'vless',
      'hysteria2',
      'awg',
      'tuic',
      'anytls',
      'shadowtls',
      'mieru',
      'tewfai',
      'wdtt',
      'trusttunnel',
      'naive',
      'masque',
      'openconnect',
      'fptn',
      'trojan',
      'vmess',
      'shadowsocks',
      'mtproto',
      'mixed',
      'socks',
      'http',
      'tailscale',
      'json_inbound',
    ];

    const studioTemplates = getQuickCreateTemplates('server');
    const studioProtos = new Set(
      studioTemplates.map((t) => String(t.defaults?.protocol || '')),
    );
    for (const proto of expectedProtocols) {
      expect(studioProtos.has(proto)).toBe(true);
    }
    expect(
      studioTemplates.some(
        (t) =>
          t.defaults?.protocol === 'awg' && t.defaults?.awg_version === '3.1',
      ),
    ).toBe(true);
    expect(
      studioTemplates.some(
        (t) =>
          t.defaults?.protocol === 'awg' && t.defaults?.awg_version === '2.0',
      ),
    ).toBe(true);

    const wizardIds = new Set(INBOUND_PROTOCOLS.map((p) => p.id));
    for (const proto of expectedProtocols) {
      expect(wizardIds.has(proto)).toBe(true);
    }
    expect(wizardIds.has('awg2')).toBe(true);
  });
});
