/* eslint-disable @typescript-eslint/no-explicit-any */
import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => {
  class MockMutationObserver {
    observe() {}
    disconnect() {}
    takeRecords() {
      return [];
    }
  }
  (globalThis as any).MutationObserver = MockMutationObserver;

  const showModal = vi.fn();
  const hideModal = vi.fn();
  const executeShellCommand = vi.fn();

  const parentMap = new WeakMap<any, any>();
  const listenerMap = new WeakMap<
    any,
    Record<string, Array<(e?: any) => void>>
  >();

  function walkTree(root: any, visitor: (el: any) => boolean | void): boolean {
    if (!root || typeof root !== 'object') return false;
    if (visitor(root) === true) return true;
    const kids = Array.isArray(root.children) ? root.children : [];
    for (const child of kids) {
      if (walkTree(child, visitor)) return true;
    }
    return false;
  }

  function createDummyElement(tag: string) {
    const el: any = {
      tagName: tag.toUpperCase(),
      children: [] as any[],
      style: {} as Record<string, string>,
      value: '',
      checked: false,
      disabled: false,
      textContent: '',
      innerText: '',
      className: '',
      setAttribute(name: string, val: string) {
        if (name === 'id') el.id = val;
        if (name === 'type') el.type = val;
      },
      getAttribute(name: string) {
        return name in el ? String(el[name]) : null;
      },
      addEventListener(type: string, cb: (e?: any) => void) {
        let map = listenerMap.get(el);
        if (!map) {
          map = {};
          listenerMap.set(el, map);
        }
        map[type] = map[type] || [];
        map[type].push(cb);
      },
      removeEventListener(type: string, cb: (e?: any) => void) {
        const map = listenerMap.get(el);
        if (!map || !map[type]) return;
        map[type] = map[type].filter((fn) => fn !== cb);
      },
      dispatchEvent(ev: any) {
        const type = typeof ev === 'string' ? ev : ev?.type;
        const map = listenerMap.get(el);
        if (map && map[type]) {
          const eventObj =
            typeof ev === 'object'
              ? { target: el, ...ev }
              : { target: el, type };
          map[type].forEach((cb) => cb(eventObj));
        }
        return true;
      },
      querySelectorAll(selector: string) {
        const out: any[] = [];
        walkTree(el, (node) => {
          if (node === el) return;
          if (selector === 'option' && node.tagName === 'OPTION')
            out.push(node);
          else if (selector.startsWith('#') && node.id === selector.slice(1))
            out.push(node);
          else if (
            selector === 'input[type="checkbox"]' &&
            node.tagName === 'INPUT' &&
            node.type === 'checkbox'
          ) {
            out.push(node);
          } else if (node.tagName === selector.toUpperCase()) {
            out.push(node);
          }
        });
        return out;
      },
      querySelector(selector: string) {
        return el.querySelectorAll(selector)[0] || null;
      },
      replaceChildren: function (...nodes: any[]) {
        el.children = [];
        el.append(...nodes);
      },
      appendChild: function (node: any) {
        if (node == null) return node;
        if (typeof node === 'object') {
          parentMap.set(node, el);
          if (el.tagName === 'SELECT' && node.tagName === 'OPTION') {
            if (node.selected || el.value === '') {
              el.value = node.value ?? '';
            }
          }
        }
        el.children.push(node);
        return node;
      },
      append: function (...nodes: any[]) {
        nodes.forEach((node) =>
          el.appendChild(
            typeof node === 'string' ? { textContent: node } : node,
          ),
        );
      },
      remove: function () {
        const p = parentMap.get(el);
        if (p && Array.isArray(p.children)) {
          p.children = p.children.filter((c: any) => c !== el);
          parentMap.delete(el);
        }
      },
      classList: {
        add() {},
        remove() {},
        toggle() {},
      },
    };
    Object.defineProperty(el, 'options', {
      enumerable: false,
      get() {
        return el.children.filter((c: any) => c && c.tagName === 'OPTION');
      },
    });
    Object.defineProperty(el, 'isConnected', {
      enumerable: false,
      get() {
        let cur: any = el;
        while (cur) {
          if (cur === (globalThis as any).document.body) return true;
          cur = parentMap.get(cur);
        }
        return false;
      },
    });
    return el;
  }

  const bodyEl = createDummyElement('body');

  (globalThis as any).document = {
    body: bodyEl,
    createElement: (tag: string) => createDummyElement(tag) as any,
    createElementNS: (_ns: string, tag: string) =>
      createDummyElement(tag) as any,
    createTextNode: (text: string) => ({ textContent: String(text) }),
    getElementById: (id: string) => {
      let found: any = null;
      walkTree(bodyEl, (node) => {
        if (node.id === id) {
          found = node;
          return true;
        }
      });
      if (!found) {
        const modalRoot = (showModal as any).mock?.calls?.at(-1)?.[1];
        if (modalRoot) {
          walkTree(modalRoot, (node) => {
            if (node.id === id) {
              found = node;
              return true;
            }
          });
        }
      }
      return found;
    },
    addEventListener(type: string, cb: (e?: any) => void) {
      bodyEl.addEventListener(type, cb);
    },
    removeEventListener(type: string, cb: (e?: any) => void) {
      bodyEl.removeEventListener(type, cb);
    },
    querySelector: (sel: string) => bodyEl.querySelector(sel),
    querySelectorAll: (sel: string) => bodyEl.querySelectorAll(sel),
  };

  (globalThis as any).rpc = { declare: vi.fn() };
  (globalThis as any).uci = { sections: vi.fn().mockResolvedValue([]) };
  (globalThis as any).localStorage = { getItem: vi.fn(), setItem: vi.fn() };

  (globalThis as any).E = (tag: string, attrs?: any, children?: any) => {
    const el = (globalThis as any).document.createElement(tag);
    if (attrs) {
      const { style, ...rest } = attrs;
      for (const [k, v] of Object.entries(rest)) {
        if (
          typeof v === 'function' &&
          ['click', 'change', 'input', 'keydown'].includes(k)
        ) {
          el.addEventListener(k, v as (e?: any) => void);
        } else {
          el[k] = v;
        }
      }
      if (typeof style === 'string') {
        el.style.cssText = style;
      } else if (style && typeof style === 'object') {
        Object.assign(el.style, style);
      }
    }
    if (children !== undefined && children !== null) {
      if (Array.isArray(children)) {
        children.forEach((c) => {
          if (c !== null && c !== undefined && c !== false) {
            el.appendChild(
              typeof c === 'string' || typeof c === 'number'
                ? { textContent: String(c) }
                : c,
            );
          }
        });
      } else if (children !== false) {
        el.appendChild(
          typeof children === 'string' || typeof children === 'number'
            ? { textContent: String(children) }
            : children,
        );
      }
    }
    return el;
  };

  (globalThis as any)._ = (s: string) => s;
  (globalThis as any).sprintf = (s: string, ...args: any[]) => {
    let res = s;
    args.forEach((arg) => {
      res = res.replace(/%[sdj]/, String(arg));
    });
    return res;
  };

  (globalThis as any).ui = {
    showModal,
    hideModal,
  };

  return {
    showModal,
    hideModal,
    executeShellCommand,
  };
});

vi.mock('../../../../helpers', async (importOriginal) => ({
  ...((await importOriginal()) as any),
  executeShellCommand: mocks.executeShellCommand,
}));

import { renderStrategyFuzzerModal } from '../partials/renderStrategyFuzzerModal';
import { TachyonShellMethods } from '../../../methods/shell';

describe('renderStrategyFuzzerModal', () => {
  beforeEach(() => {
    mocks.showModal.mockReset();
    mocks.hideModal.mockReset();
    mocks.executeShellCommand.mockReset();
    (globalThis as any).document.body.children = [];
    vi.restoreAllMocks();
    vi.spyOn(TachyonShellMethods, 'getFuzzerStatus').mockResolvedValue({
      success: true,
      data: {
        running: false,
        results: [],
      } as any,
    });
    vi.spyOn(TachyonShellMethods, 'getFuzzerStrategies').mockResolvedValue({
      success: true,
      data: {
        available_engines: {
          desync: true,
        },
        desync: [],
      } as any,
    });
    vi.spyOn(TachyonShellMethods, 'getFuzzerPatterns').mockResolvedValue({
      success: true,
      data: { patterns: { custom_strategies: [] } } as any,
    });
  });

  it('renders and displays the Strategy Fuzzer modal', () => {
    renderStrategyFuzzerModal(['youtube_rule', 'discord_rule']);

    expect(mocks.showModal).toHaveBeenCalledTimes(1);
    expect(mocks.showModal).toHaveBeenCalledWith(
      'Strategy Fuzzer & Auto-Tuner',
      expect.anything(),
    );
  });

  it('handles fuzzer status with successful probe results and best badge', async () => {
    vi.spyOn(TachyonShellMethods, 'getFuzzerStatus').mockResolvedValue({
      success: true,
      data: {
        running: false,
        progress_pct: 100,
        results: [
          {
            id: 'desync_fake_split_midsld',
            name: 'Fake Split (midsld)',
            engine: 'desync',
            args: '--mode=fake_split --split-pos=midsld --repeats=4',
            description: 'Native desync preset',
            success: true,
            http_code: 204,
            handshake_ms: 225,
            ttfb_ms: 271,
            speed_kbps: 2005,
            score: 1029,
            error: '',
            badge: 'Best Match',
          },
        ],
        best_strategy: {
          id: 'desync_fake_split_midsld',
          score: 1029,
        },
      } as any,
    });

    renderStrategyFuzzerModal(['youtube_rule']);

    expect(mocks.showModal).toHaveBeenCalledTimes(1);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(TachyonShellMethods.getFuzzerStatus).toHaveBeenCalled();
  });

  it('renders rule options with human-readable labels and UCI section IDs', () => {
    renderStrategyFuzzerModal([
      { id: 'direct', label: 'Провайдер Direct' },
      { id: 'jobvpn', label: 'Работа VPN' },
    ]);

    expect(mocks.showModal).toHaveBeenCalledTimes(1);
    expect(mocks.showModal).toHaveBeenCalledWith(
      'Strategy Fuzzer & Auto-Tuner',
      expect.anything(),
    );
  });

  it('excludes global provider fallback and filters rules applicable to the engine', () => {
    renderStrategyFuzzerModal([
      { id: 'youtube_sec', label: 'YouTube Rule', action: 'desync' },
      { id: 'discord_sec', label: 'Discord Rule', action: 'desync' },
      { id: 'other_sec', label: 'Other Rule', action: 'connection' },
    ]);

    expect(mocks.showModal).toHaveBeenCalledTimes(1);
    const modalEl = mocks.showModal.mock.calls[0][1];
    expect(modalEl).toBeDefined();

    // Check that Provider Default is NOT anywhere in the rendered modal
    const renderedText = JSON.stringify(modalEl);
    expect(renderedText).not.toContain('Provider Default (global fallback)');
    expect(renderedText).not.toContain('глобальный фоллбэк');
  });

  it('omits the redundant engine selector when native desync is the only engine', () => {
    renderStrategyFuzzerModal([
      { id: 'youtube_sec', label: 'YouTube Rule', action: 'desync' },
    ]);
    const modalEl = mocks.showModal.mock.calls[0][1];
    const selects = modalEl.querySelectorAll('select');
    const engineSelect = selects.find((sel: any) =>
      sel.options.some(
        (opt: any) => opt.value === 'desync' || opt.value === 'all',
      ),
    );
    expect(engineSelect).toBeUndefined();
    expect(JSON.stringify(modalEl)).not.toContain('DPI Engine');
  });

  it('shows native desync patterns tab without engine selector', async () => {
    renderStrategyFuzzerModal(
      [{ id: 'ds_sec', label: 'Desync Sec', action: 'desync' }],
      {
        availableEngines: {
          desync: true,
        },
      },
    );

    await new Promise((resolve) => setTimeout(resolve, 20));
    const modalEl = mocks.showModal.mock.calls[0][1];
    const selects = modalEl.querySelectorAll('select');
    const engineSelect = selects.find((sel: any) =>
      sel.options.some((opt: any) => opt.value === 'desync'),
    );
    expect(engineSelect).toBeUndefined();

    const buttons = modalEl.querySelectorAll('button');
    const patternsTabBtn = buttons.find((b: any) =>
      JSON.stringify(b).includes('Pattern Builder'),
    );
    patternsTabBtn.dispatchEvent({ type: 'click' });
    const customTabBtn = buttons.find((b: any) =>
      JSON.stringify(b).includes('My Strategies'),
    );
    customTabBtn.dispatchEvent({ type: 'click' });

    const serialized = JSON.stringify(modalEl);
    expect(serialized).toContain(
      'Native Desync (tachyon-core) Matrix Patterns',
    );
  });

  it('excludes global sections and plain connection sections without fallback', () => {
    renderStrategyFuzzerModal([
      { id: 'global', label: 'Global', action: 'desync' },
      {
        id: 'global_rule',
        label: 'Global All',
        action: 'desync',
        isGlobal: true,
      } as any,
      { id: 'proxy_conn', label: 'VPN Proxy', action: 'connection' },
      { id: 'empty_act', label: 'Direct', action: '' },
      { id: 'yt_dpi', label: 'YouTube Desync', action: 'desync' },
    ]);

    const modalEl = mocks.showModal.mock.calls[0][1];
    const selects = modalEl.querySelectorAll('select');
    const ruleSelect = selects.find((sel: any) =>
      sel.options.some((opt: any) => opt.value === 'yt_dpi'),
    );
    expect(ruleSelect).toBeDefined();
    const values = ruleSelect.options.map((o: any) => o.value);
    expect(values).toEqual(['yt_dpi']);
  });

  it('unchecks youtube_suite when custom is selected and normalizes bare multi-domain input', async () => {
    const startSpy = vi
      .spyOn(TachyonShellMethods, 'startFuzzer')
      .mockResolvedValue({
        success: true,
        data: { job_id: 'job_custom_1' } as any,
      });

    renderStrategyFuzzerModal([
      { id: 'yt_dpi', label: 'YouTube Desync', action: 'desync' },
    ]);

    const modalEl = mocks.showModal.mock.calls[0][1];
    const checkboxes = modalEl.querySelectorAll('input[type="checkbox"]');
    const ytCb = checkboxes[0];
    const customCb = checkboxes.find(
      (cb: any) =>
        cb !== ytCb &&
        !String(cb.id || '').includes('auto-apply') &&
        cb.checked === false,
    );
    // Custom checkbox is the last target suite checkbox before auto-apply
    expect(ytCb.checked).toBe(true);
    expect(checkboxes.length).toBeGreaterThanOrEqual(12);
    const customSuiteCb = checkboxes[11];
    customSuiteCb.checked = true;
    customSuiteCb.dispatchEvent({ type: 'change' });

    expect(ytCb.checked).toBe(false);
    expect(customCb).toBeDefined();

    const textareas = modalEl.querySelectorAll('textarea');
    expect(textareas.length).toBeGreaterThanOrEqual(1);
    textareas[0].value = 'youtube.com\ndiscord.com, example.org:8443/path';

    const buttons = modalEl.querySelectorAll('button');
    const startBtn = buttons.find((b: any) =>
      JSON.stringify(b).includes('Start Benchmark'),
    );
    startBtn.dispatchEvent({ type: 'click' });
    await new Promise((resolve) => setTimeout(resolve, 20));

    expect(startSpy).toHaveBeenCalledTimes(1);
    expect(startSpy.mock.calls[0][1]).toBe('custom');
    expect(startSpy.mock.calls[0][2]).toBe(
      'https://youtube.com\nhttps://discord.com\nhttps://example.org:8443/path',
    );
  });

  it('supports nestedModal overlay and onApplyStrategy without applyFuzzerStrategy RPC', async () => {
    const applyRpcSpy = vi.spyOn(TachyonShellMethods, 'applyFuzzerStrategy');
    const onApplyStrategy = vi.fn();

    vi.spyOn(TachyonShellMethods, 'getFuzzerStatus').mockResolvedValue({
      success: true,
      data: {
        running: false,
        progress_pct: 100,
        results: [
          {
            id: 'ds_1',
            name: 'Fake Split midsld',
            engine: 'desync',
            args: '--mode=fake_split --split-pos=midsld',
            description: 'Test',
            success: true,
            http_code: 200,
            handshake_ms: 45,
            ttfb_ms: 90,
            speed_kbps: 2048,
            score: 950,
          },
        ],
      } as any,
    });

    renderStrategyFuzzerModal(
      [{ id: 'yt_dpi', label: 'YouTube Desync', action: 'desync' }],
      {
        initialEngine: 'desync',
        initialRuleSection: 'yt_dpi',
        nestedModal: true,
        onApplyStrategy,
      },
    );

    expect(mocks.showModal).not.toHaveBeenCalled();
    expect((globalThis as any).document.body.children.length).toBe(1);

    await new Promise((resolve) => setTimeout(resolve, 20));

    const overlay = (globalThis as any).document.body.children[0];
    const applyBtn = overlay
      .querySelectorAll('button')
      .find((b: any) => JSON.stringify(b).includes('"Apply"') && !b.disabled);
    expect(applyBtn).toBeDefined();
    applyBtn.dispatchEvent({ type: 'click' });
    await new Promise((resolve) => setTimeout(resolve, 20));

    expect(onApplyStrategy).toHaveBeenCalledWith(
      'desync',
      '--mode=fake_split --split-pos=midsld',
      expect.objectContaining({ id: 'ds_1' }),
    );
    expect(applyRpcSpy).not.toHaveBeenCalled();
    expect((globalThis as any).document.body.children.length).toBe(0);
  });

  it('includes unlimited timeout option (0) and passes timeoutSeconds=0 to startFuzzer', async () => {
    const startSpy = vi
      .spyOn(TachyonShellMethods, 'startFuzzer')
      .mockResolvedValue({
        success: true,
        data: { job_id: 'job_unlim_1' } as any,
      });

    renderStrategyFuzzerModal([
      { id: 'yt_dpi', label: 'YouTube Desync', action: 'desync' },
    ]);

    const modalEl = mocks.showModal.mock.calls[0][1];
    const selects = modalEl.querySelectorAll('select');
    const timeoutSelect = selects.find((sel: any) =>
      sel.options.some((opt: any) => opt.value === '3600'),
    );
    expect(timeoutSelect).toBeDefined();
    expect(timeoutSelect.options.some((opt: any) => opt.value === '0')).toBe(
      true,
    );

    timeoutSelect.value = '0';
    timeoutSelect.dispatchEvent({ type: 'change' });

    const buttons = modalEl.querySelectorAll('button');
    const startBtn = buttons.find((b: any) =>
      JSON.stringify(b).includes('Start Benchmark'),
    );
    startBtn.dispatchEvent({ type: 'click' });
    await new Promise((resolve) => setTimeout(resolve, 20));

    expect(startSpy).toHaveBeenCalledTimes(1);
    expect(startSpy.mock.calls[0][6]).toBe(0);
  });

  it('renders filter_diagnosis card with transport class and minimal recommended strategy', async () => {
    vi.spyOn(TachyonShellMethods, 'startFuzzer').mockResolvedValue({
      success: true,
      data: { job_id: 'job_diag_1' } as any,
    });
    vi.spyOn(TachyonShellMethods, 'getFuzzerStatus').mockResolvedValue({
      success: true,
      data: {
        job_id: 'job_diag_1',
        running: false,
        completed: true,
        progress_pct: 100,
        dpi_detection: {
          type: 'rst',
          confidence: 92,
          details: 'TCP RST',
          recommended_engines: ['desync'],
          probe_metrics: {
            http_code: 0,
            handshake_ms: 15,
            ttfb_ms: 0,
            speed_kbps: 0,
            error: '',
          },
          filter_diagnosis: {
            transport_class: 'sni',
            filter_class: 'L0-',
            class_label: 'Селективная фильтрация TLS 1.3 по SNI',
            summary: 'Контрольный SNI проходит, TLS 1.3 останавливается.',
            traits: [
              'control_sni_ok',
              'tls13_only_snifilter',
              'filter_class_l0_minus',
            ],
            probes: {
              control_sni: 'www.gosuslugi.ru',
              phase0_ok: true,
              phase0_ms: 42,
              tls13_ok: false,
              tls12_ok: true,
              tls12_ms: 74,
              repeat_ok: false,
            },
            minimal_recommended_strategy:
              'mode=tlsrec split_pos=sni tlsrec_first=true',
            recommended_strategy_name: 'TLS Record Split @ SNI',
            recommendation_reason:
              'Достаточно фрагментации TLS Record (mode=tlsrec split_pos=sni tlsrec_first=true).',
          },
        },
        results: [],
      } as any,
    });

    renderStrategyFuzzerModal([
      { id: 'yt_dpi', label: 'YouTube Desync', action: 'desync' },
    ]);

    const modalEl = mocks.showModal.mock.calls[0][1];
    const startBtn = modalEl
      .querySelectorAll('button')
      .find((b: any) => JSON.stringify(b).includes('Start Benchmark'));
    startBtn.dispatchEvent({ type: 'click' });
    await new Promise((resolve) => setTimeout(resolve, 35));

    const htmlDump = JSON.stringify(modalEl);
    expect(htmlDump).toContain('Network Filter Diagnosis');
    expect(htmlDump).toContain('SNI / L0-');
    expect(htmlDump).toContain('42 ms');
    expect(htmlDump).toContain('74 ms');
    expect(htmlDump).toContain('mode=tlsrec split_pos=sni tlsrec_first=true');
    expect(htmlDump).toContain('Apply Recommended');
  });

  it('renders Path Inspector tab and applies strategy only on explicit user click', async () => {
    const onApplyStrategy = vi.fn();
    vi.spyOn(TachyonShellMethods, 'getFuzzerInspectStatus').mockResolvedValue({
      success: true,
      data: {
        running: false,
        phase: 'completed',
        backend: 'embedded',
        completed: 2,
        total: 2,
        report: {
          summary: {
            os: 'linux-aarch64',
            raw_sockets: true,
            routing_mark: '0x40000000',
            direct_mark_ok: true,
            egress_src_ip: '10.121.160.41',
            desync_verdict: 'confirmed_100',
            verdict_summary: 'confirmed 2/2',
            total_targets: 2,
            ok_plain: 0,
            solved_by_desync: 2,
            needs_tunnel: 0,
            skipped_dns: 0,
          },
          recommendation: {
            primary_strategy: 'multidisorder7:badseq-badack-badsum',
            primary_apply_args:
              'preset=custom mode=multi_disorder fooling=badseq_badack_badsum split_pos=1,sniext+1,host+1,midsld-2,midsld,midsld+2,endhost-1 fake_sni=ozon.ru',
            tachyon_desync: {
              desync_preset: 'custom',
              desync_mode: 'multi_disorder',
              desync_fooling: 'badseq_badack_badsum',
              desync_split_pos:
                '1,sniext+1,host+1,midsld-2,midsld,midsld+2,endhost-1',
              desync_fake_ttl: 0,
              desync_fake_sni: 'ozon.ru',
              desync_repeats: 0,
              desync_tlsrec_first: false,
              desync_host_fake: false,
              desync_seqovl: 0,
              desync_wsize: 0,
              desync_wscale: null,
              desync_ipfrag: false,
              desync_fake_payload: '',
            },
            quic_action: 'block_quic_udp_443',
            requires_tunnel: [],
          },
          failures: [
            {
              host: 'youtubei.googleapis.com',
              ip: '172.217.115.4',
              status: 'solved_by_desync',
              stage: 'stage2_server_hello',
              cause: 'silent_drop_or_timeout_sni_specific',
              filter_hop: 4,
              baseline_kbps: 0,
              solved_kbps: 142,
              solved_by: 'multidisorder7:badseq-badack-badsum',
              apply_args:
                'preset=custom mode=multi_disorder fooling=badseq_badack_badsum split_pos=1,sniext+1,host+1,midsld-2,midsld,midsld+2,endhost-1 fake_sni=ozon.ru',
              quic: 'timeout',
            },
          ],
          protocol_top: [
            {
              name: 'VLESS + REALITY + Vision',
              probability_pct: 93,
              tier: 'top',
              transport: 'TCP/443',
              reason: 'TCP/443 clean',
              hint: 'port 443 + vision',
            },
          ],
        },
      },
    });

    renderStrategyFuzzerModal(
      [{ id: 'yt_desync', label: 'YouTube Desync', action: 'desync' }],
      { onApplyStrategy },
    );

    const modalEl = mocks.showModal.mock.calls[0][1];
    const inspectorTabBtn = modalEl
      .querySelectorAll('button')
      .find((b: any) => JSON.stringify(b).includes('Path Inspector'));
    expect(inspectorTabBtn).toBeTruthy();

    inspectorTabBtn.dispatchEvent({ type: 'click' });
    await new Promise((resolve) => setTimeout(resolve, 35));

    // Must NOT auto-apply on completed report!
    expect(onApplyStrategy).not.toHaveBeenCalled();

    const htmlDump = JSON.stringify(modalEl);
    expect(htmlDump).toContain('multidisorder7:badseq-badack-badsum');
    expect(htmlDump).toContain('youtubei.googleapis.com');
    expect(htmlDump).toContain('VLESS + REALITY + Vision');
    expect(htmlDump).toContain('Direct WAN path');
    expect(htmlDump).toContain('10.121.160.41');
    expect(htmlDump).toContain('SO_MARK 0x40000000');
    expect(htmlDump).toContain('tachyon-inspector-table-wrap');
    expect(htmlDump).toContain('table-layout: fixed');
    expect(htmlDump).toContain('Solved (desync)');
    expect(htmlDump).toContain('SNI silent drop / timeout');

    const applyBtn = modalEl
      .querySelectorAll('button')
      .find((b: any) => JSON.stringify(b).includes('Apply Primary Strategy'));
    expect(applyBtn).toBeTruthy();
    applyBtn.dispatchEvent({ type: 'click' });
    await new Promise((resolve) => setTimeout(resolve, 10));

    expect(onApplyStrategy).toHaveBeenCalledTimes(1);
    expect(onApplyStrategy).toHaveBeenCalledWith(
      'desync',
      expect.stringContaining(
        'mode=multi_disorder fooling=badseq_badack_badsum',
      ),
      expect.objectContaining({ engine: 'desync' }),
    );
  });
});
