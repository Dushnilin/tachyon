/* eslint-disable @typescript-eslint/no-explicit-any */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  buildFaviconCandidateUrls,
  createSectionIconContent,
  normalizeFaviconDomainInput,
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

  it('#759 builds multi-provider favicon candidate list prioritizing Yandex v2 before DuckDuckGo for gosuslugi.ru and happy-decoder.cc', () => {
    expect(buildFaviconCandidateUrls('gosuslugi.ru')).toEqual([
      'https://favicon.yandex.net/favicon/v2/https://gosuslugi.ru/?size=32',
      'https://gosuslugi.ru/favicon.ico',
      'https://www.google.com/s2/favicons?domain=gosuslugi.ru&sz=64',
      'https://icons.duckduckgo.com/ip3/gosuslugi.ru.ico',
    ]);
    expect(buildFaviconCandidateUrls('https://happy-decoder.cc/path')).toEqual([
      'https://favicon.yandex.net/favicon/v2/https://happy-decoder.cc/?size=32',
      'https://happy-decoder.cc/favicon.ico',
      'https://www.google.com/s2/favicons?domain=happy-decoder.cc&sz=64',
      'https://icons.duckduckgo.com/ip3/happy-decoder.cc.ico',
    ]);
  });

  it('#759 supports Cyrillic IDN domains via punycode normalization', () => {
    expect(normalizeFaviconDomainInput('госуслуги.рф')).toBe(
      'xn--c1aapkosapc.xn--p1ai',
    );
    expect(normalizeFaviconDomainInput('https://госуслуги.рф/lk')).toBe(
      'xn--c1aapkosapc.xn--p1ai',
    );
    expect(buildFaviconCandidateUrls('госуслуги.рф')).toEqual([
      'https://favicon.yandex.net/favicon/v2/https://xn--c1aapkosapc.xn--p1ai/?size=32',
      'https://xn--c1aapkosapc.xn--p1ai/favicon.ico',
      'https://www.google.com/s2/favicons?domain=xn--c1aapkosapc.xn--p1ai&sz=64',
      'https://icons.duckduckgo.com/ip3/xn--c1aapkosapc.xn--p1ai.ico',
    ]);
  });

  it('#759 supports public and private IP targets with optional ports and http scheme without leaking LAN IPs', () => {
    expect(buildFaviconCandidateUrls('1.1.1.1')).toEqual([
      'https://1.1.1.1/favicon.ico',
      'http://1.1.1.1/favicon.ico',
      'https://favicon.yandex.net/favicon/v2/https://1.1.1.1/?size=32',
      'https://www.google.com/s2/favicons?domain=1.1.1.1&sz=64',
    ]);
    expect(buildFaviconCandidateUrls('192.168.1.1')).toEqual([
      'https://192.168.1.1/favicon.ico',
      'http://192.168.1.1/favicon.ico',
      'https://192.168.1.1/favicon.png',
      'http://192.168.1.1/favicon.png',
    ]);
    expect(buildFaviconCandidateUrls('192.168.1.1:8080')).toEqual([
      'https://192.168.1.1:8080/favicon.ico',
      'http://192.168.1.1:8080/favicon.ico',
      'https://192.168.1.1:8080/favicon.png',
      'http://192.168.1.1:8080/favicon.png',
    ]);
    expect(normalizeFaviconDomainInput('http://192.168.1.1:8096/web')).toBe(
      'http://192.168.1.1:8096',
    );
    expect(buildFaviconCandidateUrls('http://192.168.1.1:8096/web')).toEqual([
      'http://192.168.1.1:8096/favicon.ico',
      'http://192.168.1.1:8096/favicon.png',
      'https://192.168.1.1:8096/favicon.ico',
    ]);

    const ipRoot = createSectionIconContent(
      { code: 'lan', sectionName: 'lan' } as any,
      { iconNodes: [createMockElement('path') as any] },
      'http://192.168.1.1/admin',
    ) as any;
    expect(ipRoot.children[0].getAttribute('src')).toBe(
      'http://192.168.1.1/favicon.ico',
    );
  });

  it('#759 rejects unsafe schemes, credentials, and invalid inputs', () => {
    expect(normalizeFaviconDomainInput('javascript:alert(1)')).toBe('');
    expect(buildFaviconCandidateUrls('javascript:alert(1)')).toEqual([]);
    expect(normalizeFaviconDomainInput('data:image/png;base64,AA')).toBe('');
    expect(buildFaviconCandidateUrls('data:image/png;base64,AA')).toEqual([]);
    expect(normalizeFaviconDomainInput('user:pass@example.com')).toBe('');
    expect(buildFaviconCandidateUrls('user:pass@example.com')).toEqual([]);
    expect(normalizeFaviconDomainInput('svg')).toBe('svg');
    expect(buildFaviconCandidateUrls('svg')).toEqual([]);
  });

  it('#759 advances favicon fallbacks on 1x1 placeholder loads and errors before showing SVG fallback', () => {
    const root = createSectionIconContent(
      { code: 'gov', sectionName: 'gov' } as any,
      { iconNodes: [createMockElement('path') as any] },
      'gosuslugi.ru',
    ) as any;

    const imgEl = root.children[0];
    const svgEl = root.children[1];
    expect(imgEl.getAttribute('src')).toBe(
      'https://favicon.yandex.net/favicon/v2/https://gosuslugi.ru/?size=32',
    );
    expect(svgEl.style.display).toBe('none');

    // 1st fallback via 1x1 transparent PNG response from yandex v2 -> direct favicon.ico
    imgEl.naturalWidth = 1;
    imgEl.naturalHeight = 1;
    imgEl.dispatchEvent('load');
    expect(imgEl.getAttribute('src')).toBe('https://gosuslugi.ru/favicon.ico');

    // 2nd fallback via error -> google
    imgEl.dispatchEvent('error');
    expect(imgEl.getAttribute('src')).toBe(
      'https://www.google.com/s2/favicons?domain=gosuslugi.ru&sz=64',
    );

    // 3rd fallback via error -> duckduckgo
    imgEl.dispatchEvent('error');
    expect(imgEl.getAttribute('src')).toBe(
      'https://icons.duckduckgo.com/ip3/gosuslugi.ru.ico',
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

  it('#726 / #631 unsets stale mieru listen_port_range on single port save, exposes Users action for mieru, and copies PAC data URL', async () => {
    const uciStore: Record<string, Record<string, any>> = {
      srv_mieru: {
        '.name': 'srv_mieru',
        protocol: 'mieru',
        listen_port: '2012',
        listen_port_range: '2012-2022',
      },
      srv_pac: {
        '.name': 'srv_pac',
        protocol: 'http',
        security: 'tls',
        public_host: 'proxy.example.com',
        listen_port: '8443',
      },
      srv_tailscale: {
        '.name': 'srv_tailscale',
        protocol: 'tailscale',
        label: 'Home Tailnet',
      },
    };
    const copiedTexts: string[] = [];
    let registeredController: Record<string, any> | null = null;
    let lastModalNodes: any[] = [];

    g._ = (s: string) => s;
    g.main = {
      TACHYON_UCI_PACKAGE: 'tachyon',
      isLightEdition: () => false,
      showToast: () => {},
      qrSvgDataUri: () => 'data:image/svg+xml;base64,',
      registerServerSectionController: (
        _sec: any,
        callbacks: Record<string, any>,
      ) => {
        registeredController = callbacks;
      },
    };
    g.rpc = { declare: () => () => Promise.resolve({}) };
    g.baseclass = { extend: (obj: any) => obj };
    g.dom = {
      append: (target: any, nodes: any[]) => {
        for (const n of nodes) {
          target.appendChild(n);
        }
      },
    };
    g.fs = { exec: () => Promise.resolve({ code: 0 }) };
    g.ui = {
      showModal: (_title: string, nodes: any[]) => {
        lastModalNodes = nodes;
      },
      hideModal: () => {},
      createHandlerFn: () => () => {},
    };
    g.location = { hostname: '192.168.1.1' };
    g.window = { location: { hostname: '192.168.1.1' } };
    g.document = {
      head: createMockElement('head'),
      body: {
        appendChild: (el: any) => el,
        removeChild: () => {},
      },
      getElementById: () => null,
      createElement: (tag: string) => {
        const el: any = createMockElement(tag);
        el.select = () => {};
        return el;
      },
      createElementNS: (_ns: string, tag: string) => createMockElement(tag),
      execCommand: (cmd: string) => {
        if (cmd === 'copy') return true;
        return false;
      },
    };
    const origCreateElement = g.document.createElement;
    let activeTextarea: any = null;
    g.document.createElement = (tag: string) => {
      const el = origCreateElement(tag);
      if (tag === 'textarea') {
        activeTextarea = el;
      }
      return el;
    };
    g.document.execCommand = (cmd: string) => {
      if (cmd === 'copy' && activeTextarea) {
        copiedTexts.push(String(activeTextarea.value ?? ''));
      }
      return true;
    };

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
      sections: () => Object.values(uciStore),
    };
    g.form = {
      Flag: 'Flag',
      Value: 'Value',
      ListValue: 'ListValue',
      DynamicList: 'DynamicList',
      TextValue: 'TextValue',
      DummyValue: 'DummyValue',
      GridSection: {
        prototype: {
          renderMoreOptionsModal: () => 'ok',
        },
      },
    };

    const serverMod = await import('../../views/server');
    const serverView = serverMod.default;
    const registeredOptions: Record<string, any> = {};
    const sectionRef: any = {
      uciconfig: 'tachyon',
      sectiontype: 'server',
      map: {
        config: 'tachyon',
        data: {
          get: (_cfg: string, sid: string) => uciStore[sid] ?? null,
        },
      },
      option: (_type: any, name: string) => {
        const opt: any = {
          option: name,
          depends: () => {},
          value: () => {},
          formvalue: () => null,
        };
        registeredOptions[name] = opt;
        return opt;
      },
    };

    const origE = g.E;
    g.E = (tag: string, attrs?: Record<string, any>, children?: any) => {
      const el: any = origE(tag, attrs, children);
      Object.defineProperty(el, 'lastElementChild', {
        get() {
          return el.children[el.children.length - 1] ?? null;
        },
      });
      Object.defineProperty(el, 'innerHTML', {
        get() {
          return '';
        },
        set(val: string) {
          if (val === '') el.children.length = 0;
        },
      });
      return el;
    };

    serverView.configureServerSection(sectionRef, {});
    serverView.createServerContent(sectionRef, {});

    // 1) Mieru single-port save unsets stale listen_port_range; range save does not fail.
    const listenPortOpt = registeredOptions.listen_port;
    expect(typeof listenPortOpt?.write).toBe('function');
    listenPortOpt.write('srv_mieru', '8443');
    expect(uciStore.srv_mieru.listen_port).toBe('8443');
    expect(uciStore.srv_mieru.listen_port_range).toBeUndefined();

    uciStore.srv_mieru.listen_port_range = '3000-3010';
    listenPortOpt.write('srv_mieru', '3000-3010');
    expect(uciStore.srv_mieru.listen_port).toBe('3000-3010');
    expect(uciStore.srv_mieru.listen_port_range).toBe('3000-3010');

    // 2) Mieru server row exposes Users button (MULTI_USER_SERVER_PROTOCOLS parity).
    const rowTd = sectionRef.renderRowActions('srv_mieru');
    const findButtons = (node: any, out: any[] = []): any[] => {
      if (!node || typeof node !== 'object') return out;
      if (node.tagName === 'BUTTON') out.push(node);
      for (const ch of node.children || []) findButtons(ch, out);
      return out;
    };
    const rowButtons = findButtons(rowTd);
    expect(
      rowButtons.some((b) =>
        String(b.attributes?.class || '').includes('fkp-server-clients-button'),
      ),
    ).toBe(true);

    // 3) HTTPS forward proxy info modal renders Copy PAC snippet and Copy PAC URL.
    expect(registeredController).not.toBeNull();
    registeredController!.showServerInfoModal('srv_pac');
    await new Promise((r) => setTimeout(r, 20));

    const modalButtons = findButtons({ children: lastModalNodes });
    const pacUrlBtn = modalButtons.find((b) =>
      (b.children || []).includes('Copy PAC URL'),
    );
    const pacSnippetBtn = modalButtons.find((b) =>
      (b.children || []).includes('Copy PAC snippet'),
    );
    expect(pacSnippetBtn).toBeDefined();
    expect(pacUrlBtn).toBeDefined();

    pacUrlBtn.attributes.click({ preventDefault: () => {} });
    const expectedPac =
      'function FindProxyForURL(url, host) {\n  return "HTTPS proxy.example.com:8443";\n}';
    expect(copiedTexts).toContain(
      `data:application/x-ns-proxy-autoconfig;charset=utf-8,${encodeURIComponent(expectedPac)}`,
    );

    // 4) Tailscale inbound info modal renders an informative notice instead of incomplete-config warning (#871).
    lastModalNodes = [];
    registeredController!.showServerInfoModal('srv_tailscale');
    await new Promise((r) => setTimeout(r, 20));

    const collectText = (node: any): string => {
      if (typeof node === 'string') return node;
      if (!node || typeof node !== 'object') return '';
      return (node.children || []).map(collectText).join(' ');
    };
    const modalRoot = lastModalNodes[0];
    const alertBox = modalRoot?.children?.[0];
    expect(String(alertBox?.attributes?.class || '')).toContain(
      'alert-message notice',
    );
    expect(String(alertBox?.attributes?.class || '')).not.toContain('warning');
    const modalText = collectText(alertBox);
    expect(modalText).toContain(
      'Client URI and QR export are not used for Tailscale',
    );
    expect(modalText).toContain('tailnet');
    expect(modalText).not.toContain('Client link is not available yet');
  });
});
