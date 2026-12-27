import { describe, it, expect, vi, beforeEach } from 'vitest';
import {
  baseclass,
  view,
  E,
  dom,
  form,
  fs,
  rpc,
  network,
  uci,
  ui,
  _,
} from './index';

describe('runtime: i18n & String.prototype.format', () => {
  it('translates RU strings and formats printf placeholders', () => {
    expect(_('Status')).toBe('Статус');
    expect(_('Hello %s', 'Tachyon')).toBe('Привет Tachyon');
    expect((_('Hello %s') as unknown as { format: (v: string) => string }).format('World')).toBe(
      'Привет World',
    );
  });
});

describe('runtime: class & dom', () => {
  it('supports baseclass.extend both as singleton exports and instantiable classes', () => {
    const Mod = baseclass.extend({
      greet(name: string) {
        return `hi ${name}`;
      },
    });
    expect((Mod as unknown as { greet: (n: string) => string }).greet('router')).toBe('hi router');
    const inst = new Mod();
    expect(inst.greet('lan')).toBe('hi lan');
  });

  it('builds DOM trees with E and resolves class instances via dom.findClassInstance', () => {
    const marker = { tag: 'map-inst', save: vi.fn() };
    const el = E('div', { class: 'cbi-map', 'data-test': '1' }, [
      E('span', {}, 'inner'),
    ]);
    dom.bindClassInstance(el, marker);
    const child = el.querySelector('span');
    expect(dom.findClassInstance(child)).toBe(marker);
    dom.callClassMethod(child, 'save');
    expect(marker.save).toHaveBeenCalledTimes(1);
    expect(view.extend({ render: () => el }).__isView).toBe(true);
  });
});

describe('runtime: uci store', () => {
  beforeEach(() => {
    uci.unload();
  });

  it('loads, mutates, tracks changes, reorders and applies via /api/ui/sections', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.includes('/api/ui/sections/apply')) {
        return new Response(
          JSON.stringify({
            ok: true,
            sections: {
              settings: { '.type': 'settings', '.name': 'settings', '.index': 0, lang: 'ru' },
              s1: { '.type': 'section', '.name': 's1', '.index': 1, label: 'Updated' },
            },
          }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        );
      }
      return new Response(
        JSON.stringify({
          ok: true,
          sections: {
            settings: { '.type': 'settings', '.name': 'settings', '.index': 0, lang: 'ru' },
            s1: { '.type': 'section', '.name': 's1', '.index': 1, label: 'Main' },
            s2: { '.type': 'section', '.name': 's2', '.index': 2, label: 'Youtube' },
          },
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      );
    });
    vi.stubGlobal('fetch', fetchMock);

    await uci.load('tachyon');
    expect(uci.get('tachyon', 's1', 'label')).toBe('Main');
    expect(uci.get('tachyon', 's1')).toBe('section');
    expect(uci.sections('tachyon', 'section')).toHaveLength(2);

    uci.set('tachyon', 's1', 'label', 'Updated');
    expect(uci.get('tachyon', 's1', 'label')).toBe('Updated');
    expect(uci.changes('tachyon').tachyon.length).toBeGreaterThan(0);

    const sid = uci.add('tachyon', 'section', 'Discord');
    uci.set('tachyon', sid, 'label', 'Discord');
    expect(uci.sections('tachyon', 'section').map((s) => s['.name'])).toEqual([
      's1',
      's2',
      'Discord',
    ]);

    uci.move('tachyon', 'Discord', 's1', false);
    expect(uci.sections('tachyon', 'section').map((s) => s['.name'])).toEqual([
      'Discord',
      's1',
      's2',
    ]);

    uci.remove('tachyon', 's2');
    expect(uci.sections('tachyon', 'section').map((s) => s['.name'])).toEqual([
      'Discord',
      's1',
    ]);

    await uci.apply();
    expect(Object.keys(uci.changes('tachyon'))).toHaveLength(0);
    expect(uci.get('tachyon', 's1', 'label')).toBe('Updated');
    vi.unstubAllGlobals();
  });
});

describe('runtime: form Map, GridSection modal, depends & validation', () => {
  beforeEach(() => {
    document.body.innerHTML = '';
    uci.unload();
    uci.state.values.tachyon = {
      settings: {
        '.type': 'settings',
        '.name': 'settings',
        '.index': 0,
        '.anonymous': false,
        mode: 'tproxy',
        tun_mtu: '1400',
      },
      s1: {
        '.type': 'section',
        '.name': 's1',
        '.index': 1,
        '.anonymous': false,
        label: 'Main',
        connection_type: 'proxy',
      },
    };
  });

  it('toggles visibility based on depends() and parses modal save', async () => {
    const m = new form.Map('tachyon', 'Tachyon');
    m.data.load = () => Promise.resolve(['tachyon']);
    const s = m.section(form.TypedSection, 'settings', 'Settings');
    s.cfgsections = () => ['settings'];
    s.tab('net', 'Network');
    const modeOpt = s.taboption('net', form.ListValue, 'mode', 'Mode');
    modeOpt.value('tproxy', 'TPROXY');
    modeOpt.value('tun', 'TUN');
    const mtuOpt = s.taboption('net', form.Value, 'tun_mtu', 'MTU');
    mtuOpt.depends('mode', 'tun');

    const root = await m.render();
    document.body.appendChild(root);

    const mtuRow = root.querySelector('[data-name="tun_mtu"]') as HTMLElement;
    expect(mtuRow.style.display).toBe('none');

    const sel = root.querySelector('select') as HTMLSelectElement;
    sel.value = 'tun';
    sel.dispatchEvent(new Event('change', { bubbles: true }));
    expect(mtuRow.style.display).toBe('');

    const grid = m.section(form.GridSection, 'section', 'Sections');
    const lbl = grid.option(form.Value, 'label', 'Label');
    lbl.validate = (_sid: string, val: string) => (val.trim() ? true : 'Required');
    await grid.renderMoreOptionsModal('s1');

    const activeModal = document.querySelector('#modal_overlay .cbi-modal');
    expect(activeModal).not.toBeNull();
    const input = activeModal?.querySelector('input[type="text"]') as HTMLInputElement;
    expect(input.value).toBe('Main');
    input.value = 'Primary';
    await grid.handleModalSave();
    expect(uci.get('tachyon', 's1', 'label')).toBe('Primary');
    expect(document.body.classList.contains('modal-overlay-active')).toBe(false);
  });
});

describe('runtime: fs, rpc, network & ui.DynamicList', () => {
  it('routes fs.exec and rpc.declare through native REST APIs', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.includes('/api/ui/exec')) {
        return new Response(
          JSON.stringify({ ok: true, code: 0, stdout: '{"ok":true}', stderr: '' }),
          { status: 200 },
        );
      }
      if (url.includes('/api/network/interfaces')) {
        return new Response(
          JSON.stringify({
            ok: true,
            host_hints: { 'AA:BB:CC:DD:EE:FF': { name: 'Laptop', ipaddrs: ['192.168.1.50'] } },
            dhcp_leases: { dhcp_leases: [{ ipaddr: '192.168.1.50', hostname: 'Laptop' }] },
            interfaces: [{ interface: 'lan', l3_device: 'br-lan', up: true }],
            devices: { 'br-lan': { type: 'bridge', up: true } },
          }),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 200 });
    });
    vi.stubGlobal('fetch', fetchMock);

    const execRes = await fs.exec('/usr/bin/tachyon', ['get_ui_state']);
    expect(execRes.code).toBe(0);
    expect(execRes.stdout).toBe('{"ok":true}');

    const callHints = rpc.declare({ object: 'luci-rpc', method: 'getHostHints', expect: { '': {} } });
    const hints = await callHints();
    expect(hints['AA:BB:CC:DD:EE:FF'].name).toBe('Laptop');

    const devs = await network.getDevices();
    expect(devs.map((d) => d.getName())).toContain('br-lan');

    const dl = new ui.DynamicList(['example.com'], { 'example.com': 'Example' });
    const dlNode = dl.render();
    document.body.appendChild(dlNode);
    expect(dl.getValue()).toEqual(['example.com']);
    expect(dlNode.querySelector('.item input[type="hidden"]')).not.toBeNull();
    expect(dom.findClassInstance(dlNode)).toBe(dl);

    // clearChoices + addChoices + addItem with DOM Node + dispatchCbiDynlistChange
    dl.clearChoices();
    dl.addChoices(['a.test', 'b.test'], { 'a.test': 'Alpha', 'b.test': 'Beta' });
    expect(dl.choices['a.test']).toBe('Alpha');
    const customLabel = E('span', { class: 'fkp-dynlist-label' }, 'Custom Node');
    dl.addItem(dlNode, 'b.test', customLabel, false);
    expect(dl.getValue()).toEqual(['example.com', 'b.test']);
    expect(dlNode.querySelector('.fkp-dynlist-label')?.textContent).toBe('Custom Node');

    // Clicking a nested button (e.g. DNS speed ping pill) must NOT remove the item
    const firstItem = dlNode.querySelector('.item') as HTMLElement;
    const pingBtn = E('button', { type: 'button', class: 'tachyon-dns-speed-value' }, '12.3 ms');
    firstItem.appendChild(pingBtn);
    pingBtn.click();
    expect(dl.getValue()).toEqual(['example.com', 'b.test']);

    // Clicking the item itself removes it and emits cbi-dynlist-change
    const onChange = vi.fn();
    dlNode.addEventListener('cbi-dynlist-change', onChange);
    firstItem.click();
    expect(dl.getValue()).toEqual(['b.test']);
    expect(onChange).toHaveBeenCalledTimes(1);

    // uci.changes() returns exact LuCI tuple format and ignores no-op unset on empty values
    uci.unload();
    uci.state.values.tachyon = {
      src_1: {
        '.type': 'outbound_source',
        '.name': 'src_1',
        '.index': 0,
        '.anonymous': false,
        source_type: 'proxy_links',
        url: '',
        proxy_links: [],
      },
    };
    uci.unset('tachyon', 'src_1', 'url');
    uci.unset('tachyon', 'src_1', 'proxy_links');
    expect(uci.changes('tachyon')).toEqual({});
    uci.set('tachyon', 'src_1', 'source_type', 'subscription');
    expect(uci.changes('tachyon').tachyon).toEqual([
      ['set', 'src_1', 'source_type', 'subscription'],
    ]);
    uci.set('tachyon', 'src_1', 'source_type', 'proxy_links');
    expect(uci.changes('tachyon')).toEqual({});

    vi.unstubAllGlobals();
  });
});
