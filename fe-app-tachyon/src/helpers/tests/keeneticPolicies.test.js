import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { describe, expect, it, vi } from 'vitest';

const view = readFileSync(
  new URL('../../views/settings.ts', import.meta.url),
  'utf8',
);
const code = view.slice(
  view.indexOf('function createKeeneticPoliciesOption('),
  view.indexOf('function createSettingsContent('),
);

function element(tag, attrs = {}, children = []) {
  const events = {};
  return {
    tag,
    ...attrs,
    children,
    addEventListener(name, callback) {
      events[name] = callback;
    },
    fire(name) {
      return events[name]();
    },
    appendChild(child) {
      this.children.push(child);
    },
    replaceChildren(...nodes) {
      this.children = nodes;
    },
  };
}

const policies = [
  { id: 'Policy1', description: '<test>' },
  { id: 'Policy2', description: 'Office' },
];

async function render({
  proxyMode = 'tproxy',
  dnsMode = 'redirect',
  ebpf,
  late = false,
  selected,
  enabled = true,
  payload = { status: 'ok', policies },
} = {}) {
  const values = selected
    ? { keenetic_policy_mode: 'selected', keenetic_policy_ids: selected }
    : {};
  const option = {};
  const section = {
    taboption: (_tab, _type, _id, title) => Object.assign(option, { title }),
  };
  const capabilities = {
    keeneticEbpfSupported: ebpf,
    async loadPlatform() {
      await Promise.resolve();
      this.keeneticPolicies = enabled;
    },
  };
  const uci = {
    get: (_pkg, _id, key) => values[key],
    set: vi.fn((_pkg, _id, key, value) => {
      values[key] = value;
    }),
    unset: vi.fn((_pkg, _id, key) => {
      delete values[key];
    }),
  };
  const exec = vi.fn(async () => ({
    code: 0,
    stdout: JSON.stringify(payload),
  }));
  function field(option, value, choices) {
    const select = {
      value,
      options: choices.map((v) => ({ value: v, disabled: false })),
    };
    return {
      option,
      select,
      disabled: () =>
        select.options.filter((v) => v.disabled).map((v) => v.value),
      renderWidget() {
        return { ...element('div'), querySelector: () => select };
      },
    };
  }
  const proxy = field('proxy_mode', proxyMode, [
    'tproxy',
    'tun',
    'socks',
    'ebpf',
  ]);
  const dns = field('entware_dns_mode', dnsMode, ['redirect', 'override']);
  runInNewContext(
    code + '\ncreateKeeneticPoliciesOption(section, capabilities, proxy, dns);',
    {
      section,
      capabilities,
      proxy,
      dns,
      form: {},
      fs: { exec },
      uci,
      UCI_PACKAGE: 'tachyon',
      document: { createTextNode: (text) => ({ text }) },
      E: element,
      _tr: (_ru, en) => en,
    },
  );
  expect(option.checkDepends()).toBe(false);
  await option.load('settings');
  if (!late) proxy.renderWidget('settings');
  const root = option.renderWidget('settings');
  if (late) proxy.renderWidget('settings');
  dns.renderWidget('settings');
  const [mode, panel] = root.children;
  const [refresh, status, choices] = panel?.children ?? [];
  if (refresh?.disabled)
    await vi.waitFor(() => expect(refresh.disabled).toBe(false));
  const boxes = () => choices.children.map((row) => row.children[0]);
  const change = async (control, value) => {
    if (control.type === 'checkbox') control.checked = value;
    else control.value = value;
    await control.fire('change');
    if (refresh.disabled)
      await vi.waitFor(() => expect(refresh.disabled).toBe(false));
  };
  const update = async (response) => {
    exec.mockResolvedValueOnce({ code: 0, stdout: JSON.stringify(response) });
    await refresh.fire('click');
  };
  return {
    option,
    proxy,
    dns,
    mode,
    panel,
    exec,
    update,
    status,
    choices,
    boxes,
    change,
    uci,
    values,
  };
}

describe('Keenetic policy editor', () => {
  it.each([true, false])(
    'keeps unsaved restrictions across rendering order (late=%s)',
    async (late) => {
      const { mode, proxy, dns, change } = await render({
        selected: ['Policy2'],
        late,
        ebpf: true,
      });
      expect(proxy.disabled()).toEqual(['tun', 'socks', 'ebpf']);
      expect(dns.disabled()).toEqual(['override']);
      await change(mode, 'all');
      proxy.renderWidget('settings');
      expect(proxy.disabled()).toEqual([]);
      expect(dns.disabled()).toEqual([]);
      await change(mode, 'selected');
      expect(proxy.disabled()).toEqual(['tun', 'socks', 'ebpf']);
    },
  );

  it('only disables eBPF globally on explicit negative kernel support', async () => {
    const { option, proxy, mode, change } = await render({
      ebpf: false,
      proxyMode: 'ebpf',
    });
    expect(proxy.disabled()).toEqual(['ebpf']);
    expect(proxy.select.value).toBe('ebpf');
    await expect(option.parse()).rejects.toThrow(/kernel/);
    await change(mode, 'selected');
    await change(mode, 'all');
    expect(proxy.disabled()).toEqual(['ebpf']);
    expect((await render()).proxy.disabled()).toEqual([]);
    expect(
      (await render({ enabled: false, ebpf: false })).proxy.disabled(),
    ).toEqual([]);
  });

  it('preserves incompatible form values and validates them before writing policy IDs', async () => {
    const { proxy, dns, option, mode, change, boxes, uci } = await render({
      proxyMode: 'tun',
      dnsMode: 'override',
    });
    await change(mode, 'selected');
    await change(boxes()[0], true);
    expect(proxy.select.value).toBe('tun');
    await expect(option.parse()).rejects.toThrow(/TProxy/);
    proxy.select.value = 'tproxy';
    await expect(option.parse()).rejects.toThrow(/redirect/);
    expect(uci.set).not.toHaveBeenCalled();
    dns.select.value = 'redirect';
    await option.parse();
    expect(uci.set).toHaveBeenCalledTimes(2);
  });
  it('hides the editor on other platforms and does not change hidden settings', async () => {
    const { mode, option, exec, uci } = await render({
      enabled: false,
      selected: ['Policy1'],
    });
    expect(mode).toBeUndefined();
    await option.parse();
    expect(exec).not.toHaveBeenCalled();
    expect(uci.set).not.toHaveBeenCalled();
    expect(uci.unset).not.toHaveBeenCalled();
  });

  it('leaves old configs untouched, then requires a selection, using IDs and text labels', async () => {
    const { option, mode, panel, exec, boxes, choices, change, values, uci } =
      await render();
    expect(panel.hidden).toBe(true);
    await option.parse();
    expect(uci.set).not.toHaveBeenCalled();
    expect(exec).not.toHaveBeenCalled();
    await change(mode, 'selected');
    expect(exec).toHaveBeenCalledWith('/usr/bin/tachyon', [
      'get_keenetic_policies',
    ]);
    expect(choices.children[0].children[1].children[0].text).toBe(
      '<test> · Policy1',
    );
    await expect(option.parse()).rejects.toThrow(/at least one/);
    await change(boxes()[1], true);
    await option.parse();
    expect(values).toEqual({
      keenetic_policy_mode: 'selected',
      keenetic_policy_ids: ['Policy2'],
    });
  });

  it('saves repeated mode and ID changes in the same widget', async () => {
    const { option, mode, boxes, change, uci, values } = await render();
    await change(mode, 'selected');
    await change(boxes()[1], true);
    await option.parse();
    await change(boxes()[0], true);
    await option.parse();
    expect(values.keenetic_policy_ids).toEqual(['Policy2', 'Policy1']);
    await change(boxes()[0], false);
    await option.parse();
    expect(values.keenetic_policy_ids).toEqual(['Policy2']);
    await change(mode, 'all');
    await option.parse();
    expect(values).toEqual({ keenetic_policy_mode: 'all' });
    expect(uci.unset).toHaveBeenCalledTimes(1);
    await change(mode, 'selected');
    expect(boxes().every((box) => !box.checked)).toBe(true);
    await change(boxes()[1], true);
    await option.parse();
    expect(values).toEqual({
      keenetic_policy_mode: 'selected',
      keenetic_policy_ids: ['Policy2'],
    });
    uci.set.mockClear();
    await option.parse();
    expect(uci.set).not.toHaveBeenCalled();
  });

  it('shows inactive policies without treating them as deleted and preserves custom IDs', async () => {
    const { option, boxes, change, status, values } = await render({
      selected: ['VPN', 'Policy1'],
      payload: {
        status: 'ok',
        policies: [
          { id: 'VPN', mark: 16 },
          { id: 'Policy1', mark: 0 },
          { id: 'empty', mark: 0 },
        ],
      },
    });
    expect(boxes().map((box) => box.disabled)).toEqual([false, false, true]);
    expect(status.textContent).not.toMatch(/disappeared/);
    await expect(option.parse()).rejects.toThrow(/no mark/);
    await change(boxes()[1], false);
    await option.parse();
    expect(values.keenetic_policy_ids).toEqual(['VPN']);
    await change(boxes()[0], false);
    await expect(option.parse()).rejects.toThrow(/at least one/);
  });

  it('saves checkbox-only changes and preserves unsaved selections through rename and refresh', async () => {
    const { option, boxes, change, update, exec, values } = await render({
      selected: ['Policy2'],
    });
    expect(option.forcewrite).toBe(true);
    await change(boxes()[0], true);
    await update({
      status: 'ok',
      policies: [
        policies[0],
        { id: 'Policy2', description: 'New name' },
        { id: 'Policy3' },
      ],
    });
    expect(exec).toHaveBeenLastCalledWith('/usr/bin/tachyon', [
      'get_keenetic_policies',
      'refresh',
    ]);
    expect(boxes().map((box) => box.checked)).toEqual([true, true, false]);
    await option.parse();
    expect(values.keenetic_policy_ids).toEqual(['Policy2', 'Policy1']);
  });

  it('requires removing a disappeared ID even after it has been reused', async () => {
    const { option, boxes, change, update, values } = await render({
      selected: ['Policy1', 'Policy2'],
    });
    await update({ status: 'ok', policies: [policies[1]] });
    await expect(option.parse()).rejects.toThrow(/disappeared/);
    await update({ status: 'ok', policies, removed: ['Policy1'] });
    await expect(option.parse()).rejects.toThrow(/disappeared/);
    await change(boxes()[0], false);
    expect(boxes()[0].disabled).toBe(true);
    await option.parse();
    expect(values.keenetic_policy_ids).toEqual(['Policy2']);
  });

  it.each(['access_denied', 'token_required', 'invalid_token_file'])(
    'keeps stale choices read-only on %s and permits returning to all',
    async (status) => {
      const ui = await render({
        selected: ['Policy1'],
        payload: { status, stale: true, policies },
      });
      expect(ui.status.textContent).toMatch(
        /tachyon keenetic-token.*read-only/,
      );
      expect(ui.boxes().every((box) => box.disabled)).toBe(true);
      await expect(ui.option.parse()).rejects.toThrow(/read-only/);
      await ui.change(ui.mode, 'all');
      await ui.option.parse();
      expect(ui.values).toEqual({ keenetic_policy_mode: 'all' });
    },
  );
});
