import fs from 'node:fs';
import Module from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import { describe, expect, it } from 'vitest';

const testDir = path.dirname(fileURLToPath(import.meta.url));
const balancersTsPath = path.resolve(testDir, '../../views/balancers.ts');
const sectionTsPath = path.resolve(testDir, '../../views/section.ts');

function createMockUci(initial = {}) {
  const store = {};
  for (const [k, v] of Object.entries(initial)) {
    store[k] = { ...v };
  }
  return {
    store,
    sections(_pkg, typeName) {
      return Object.entries(store)
        .filter(([, obj]) => obj['.type'] === typeName)
        .map(([name, obj]) => ({ '.name': name, ...obj }));
    },
    get(_pkg, sid, opt) {
      const obj = store[sid];
      if (!obj) return null;
      return opt ? (obj[opt] ?? null) : obj;
    },
    set(_pkg, sid, opt, val) {
      if (!store[sid]) store[sid] = { '.name': sid };
      store[sid][opt] = val;
    },
    unset(_pkg, sid, opt) {
      if (store[sid]) delete store[sid][opt];
    },
  };
}

function loadLuciView(tsPath, uciMock, extraExports = []) {
  const rawTs = fs.readFileSync(tsPath, 'utf8');
  const stripped = Module.stripTypeScriptTypes(rawTs, { mode: 'strip' });

  const extraObj = extraExports.length
    ? `const __extra = { ${extraExports.join(', ')} };`
    : 'const __extra = {};';
  const jsBody = stripped.replace(
    /^export default baseclass\.extend\([\s\S]*?\);\s*$/m,
    `${extraObj}\nreturn { __default: baseclass, __extra };`,
  );

  const formPrototype = {
    write: () => {},
    cfgvalue: () => '',
  };
  const makeOptionClass = (typeName, baseProto = formPrototype) => {
    const cls = function () {};
    cls.prototype = { ...baseProto, _type: typeName };
    cls.extend = (ext) =>
      makeOptionClass(typeName, { ...cls.prototype, ...(ext || {}) });
    return cls;
  };
  const formMock = {
    Value: makeOptionClass('Value'),
    ListValue: makeOptionClass('ListValue'),
    DynamicList: makeOptionClass('DynamicList'),
    Flag: makeOptionClass('Flag'),
    TextValue: makeOptionClass('TextValue'),
    DummyValue: makeOptionClass('DummyValue'),
    SectionValue: makeOptionClass('SectionValue'),
    GridSection: makeOptionClass('GridSection'),
    TableSection: makeOptionClass('TableSection'),
    NamedSection: makeOptionClass('NamedSection'),
    Map: function () {},
    JSONMap: function () {},
  };

  const dynamicListInstances = [];
  const baseDynamicListExt = makeOptionClass('UIDynamicList');
  class MockUIDynamicList {
    constructor(values, labels) {
      this.values = values;
      this.choices = labels;
      dynamicListInstances.push({ values, labels });
    }
    render() {
      return { isConnected: false };
    }
    getValue() {
      return this.values;
    }
  }
  MockUIDynamicList.extend = baseDynamicListExt.extend;

  const sandbox = {
    _: (s) => s,
    E: () => ({}),
    L: {
      toArray: (v) =>
        Array.isArray(v)
          ? v
          : v
            ? String(v).trim().split(/\s+/).filter(Boolean)
            : [],
      env: { lang: 'en' },
    },
    uci: uciMock,
    fs: {
      list: () => Promise.resolve([]),
      stat: () => Promise.reject(new Error('no fs')),
      read: () => Promise.resolve('{}'),
      read_direct: () => Promise.resolve('{}'),
      exec_direct: () => Promise.resolve('{}'),
      exec: () => Promise.resolve({ stdout: '{}' }),
    },
    ui: {
      DynamicList: MockUIDynamicList,
    },
    network: {
      getNetworks: () => Promise.resolve([]),
    },
    form: formMock,
    baseclass: {
      extend: (obj) => obj,
    },
    localDevices: {},
    main: {
      TACHYON_UCI_PACKAGE: 'tachyon',
      TACHYON_ACTION_PROVIDERS_AVAILABILITY_EVENT:
        'tachyon:action-providers-availability',
      TachyonShellMethods: {},
      getProxyUrlName: (l) => (l.includes('#') ? l.split('#')[1] : ''),
      extractMasqueNodeNames: () => [],
      DNS_SERVERS_BY_PROTOCOL: { udp: { '198.51.100.53': 'ExampleDNS' } },
      validateUrlTestUrl: () => true,
      validateRequiredCoreDuration: () => true,
      validateOptionalCoreDuration: () => true,
      validateUrlTestTolerance: () => true,
      urlTestUrlChoices: () => ['https://www.gstatic.com/generate_204'],
      formatDnsServerDisplay: (v) => v,
    },
    window: {
      setTimeout: () => 0,
      addEventListener: () => {},
      removeEventListener: () => {},
      dispatchEvent: () => true,
    },
    document: { querySelector: () => null, getElementById: () => null },
    Promise,
    Set,
    Map,
    Array,
    Object,
    String,
    RegExp,
    JSON,
    Error,
    TypeError,
    parseInt,
    decodeURIComponent,
    encodeURIComponent,
    Math,
  };

  const fn = new vm.Script(`(function() {\n${jsBody}\n})()`);
  const loaded = fn.runInNewContext(sandbox);
  return { ...loaded, dynamicListInstances };
}

function createBalancersOptionRecorder() {
  const options = [];
  const sectionMock = {
    option: (_cls, name) => {
      const opt = {
        name,
        deps: [],
        depends: (a, b) => {
          opt.deps.push(b !== undefined ? { [String(a)]: b } : a);
        },
        value: () => {},
      };
      options.push(opt);
      return opt;
    },
  };
  return { options, sectionMock };
}

describe('Priority balancer tier choices for desync sources', () => {
  it('exposes enabled desync sources in balancers.ts Priority tiers only and keeps disabled ones hidden unless saved', () => {
    const uciMock = createMockUci({
      bal_prio: {
        '.type': 'balancer',
        enabled: '1',
        name: 'Hybrid Priority',
        balancer_type: 'priority',
      },
      bal_prio_other: {
        '.type': 'balancer',
        enabled: '1',
        name: 'Other Priority',
        balancer_type: 'priority',
      },
      bal_ut: {
        '.type': 'balancer',
        enabled: '1',
        name: 'Fastest URLTest',
        balancer_type: 'urltest',
        mode: 'least_test',
      },
      grp_backup: {
        '.type': 'outbound_group',
        enabled: '1',
        name: 'Backup Group',
        source_refs: ['src_proxy'],
      },
      src_proxy: {
        '.type': 'outbound_source',
        enabled: '1',
        name: 'Main Sub',
        source_type: 'subscription',
      },
      src_desync: {
        '.type': 'outbound_source',
        enabled: '1',
        name: 'Adaptive Desync',
        source_type: 'desync',
      },
      src_desync_prefixed: {
        '.type': 'outbound_source',
        enabled: '1',
        name: 'Edge Desync',
        source_type: 'desync',
        node_prefix: 'EDGE',
      },
      src_desync_disabled: {
        '.type': 'outbound_source',
        enabled: '0',
        name: 'Disabled Desync',
        source_type: 'desync',
      },
    });

    const loaded = loadLuciView(balancersTsPath, uciMock, [
      'currentBalancerPriorityTierChoices',
      'createBalancersContent',
    ]);

    const choices = loaded.__extra.currentBalancerPriorityTierChoices(
      'bal_prio',
      [],
    );
    const values = choices.map((c) => c.value);

    expect(values).toContain('grp_backup');
    expect(values).toContain('bal_ut');
    expect(values).toContain('src_proxy');
    expect(values).toContain('src_desync');
    expect(values).toContain('src_desync_prefixed');
    expect(values).toContain('direct');
    expect(values).not.toContain('bal_prio');
    expect(values).not.toContain('bal_prio_other');
    expect(values).not.toContain('src_desync_disabled');

    expect(choices.find((c) => c.value === 'src_desync')).toMatchObject({
      value: 'src_desync',
      label: 'Source: Adaptive Desync [DESYNC]',
      tierKind: 'source',
      tierName: 'Adaptive Desync [DESYNC]',
    });
    expect(
      choices.find((c) => c.value === 'src_desync_prefixed'),
    ).toMatchObject({
      value: 'src_desync_prefixed',
      label: 'Source: Edge Desync [EDGE]',
      tierKind: 'source',
      tierName: 'Edge Desync [EDGE]',
    });

    const withSavedDisabled = loaded.__extra.currentBalancerPriorityTierChoices(
      'bal_prio',
      ['src_desync_disabled'],
    );
    expect(
      withSavedDisabled.find((c) => c.value === 'src_desync_disabled'),
    ).toMatchObject({
      value: 'src_desync_disabled',
      label: 'Source: Disabled Desync',
      tierKind: 'source',
    });

    const { options, sectionMock } = createBalancersOptionRecorder();
    loaded.__extra.createBalancersContent(sectionMock);
    const tierOpt = options.find((o) => o.name === 'outbound_group_levels');
    expect(tierOpt?.deps).toEqual([{ balancer_type: 'priority' }]);
    expect(options.find((o) => o.name === 'source_refs')).toBeUndefined();
    expect(options.find((o) => o.name === 'group_refs')).toBeUndefined();

    tierOpt.cbid = (sid) => `cbid.tachyon.${sid}.outbound_group_levels`;
    tierOpt.map = { readonly: false };
    tierOpt.renderWidget('bal_prio', 0, ['src_desync', 'src_proxy']);
    const rendered =
      loaded.dynamicListInstances[loaded.dynamicListInstances.length - 1];
    expect(rendered.values).toEqual(['src_desync', 'src_proxy']);
    expect(rendered.labels.src_desync).toBe('Source: Adaptive Desync [DESYNC]');
  });

  it('keeps wildcard * groups and urltest pools excluding desync in section.ts while exposing enabled desync in section Priority tiers', () => {
    const uciMock = createMockUci({
      src_proxy_a: {
        '.type': 'outbound_source',
        enabled: '1',
        name: 'Proxy A',
        source_type: 'proxy_links',
        proxy_links: ['vless://1@198.51.100.10:443#ProxyA'],
      },
      src_proxy_b: {
        '.type': 'outbound_source',
        enabled: '1',
        name: 'Proxy B',
        source_type: 'subscription',
      },
      src_desync: {
        '.type': 'outbound_source',
        enabled: '1',
        name: 'Adaptive Desync',
        source_type: 'desync',
      },
      src_desync_prefixed: {
        '.type': 'outbound_source',
        enabled: '1',
        name: 'Edge Desync',
        source_type: 'desync',
        node_prefix: 'EDGE',
      },
      src_desync_disabled: {
        '.type': 'outbound_source',
        enabled: '0',
        name: 'Disabled Desync',
        source_type: 'desync',
      },
      grp_wildcard: {
        '.type': 'outbound_group',
        enabled: '1',
        name: 'All Proxy Pool',
        source_refs: ['*'],
      },
      bal_ut: {
        '.type': 'balancer',
        enabled: '1',
        name: 'Auto URLTest',
        balancer_type: 'urltest',
        mode: 'least_test',
      },
      bal_prio: {
        '.type': 'balancer',
        enabled: '1',
        name: 'Hybrid Priority',
        balancer_type: 'priority',
        outbound_group_levels: ['src_desync', 'src_proxy_a'],
      },
      Sec_Wildcard: {
        '.type': 'section',
        enabled: '1',
        action: 'proxy',
        outbound_group_ref: 'grp_wildcard',
      },
      Sec_Urltest: {
        '.type': 'section',
        enabled: '1',
        action: 'proxy',
        balancer_refs: ['bal_ut'],
      },
      Sec_Priority: {
        '.type': 'section',
        enabled: '1',
        action: 'connection',
        balancer_refs: ['bal_prio'],
      },
    });

    const loaded = loadLuciView(sectionTsPath, uciMock, [
      'resolveEffectiveSectionOutboundSourceIds',
      'currentSectionPriorityTierChoices',
      'currentOutboundNameChoices',
    ]);

    const wildcardEff =
      loaded.__extra.resolveEffectiveSectionOutboundSourceIds('Sec_Wildcard');
    expect(wildcardEff.effectiveSourceIds).toEqual([
      'src_proxy_a',
      'src_proxy_b',
    ]);
    expect(wildcardEff.effectiveSourceIds).not.toContain('src_desync');

    const urltestEff =
      loaded.__extra.resolveEffectiveSectionOutboundSourceIds('Sec_Urltest');
    expect(urltestEff.effectiveSourceIds).toEqual([
      'src_proxy_a',
      'src_proxy_b',
    ]);
    expect(urltestEff.effectiveSourceIds).not.toContain('src_desync');

    const prioEff =
      loaded.__extra.resolveEffectiveSectionOutboundSourceIds('Sec_Priority');
    expect(prioEff.effectiveSourceIds).toEqual(['src_desync', 'src_proxy_a']);
    expect(prioEff.effectiveSourceIds).not.toContain('src_proxy_b');

    const secTierChoices = loaded.__extra.currentSectionPriorityTierChoices(
      'Sec_Priority',
      [],
    );
    const secTierValues = secTierChoices.map((c) => c.value);
    expect(secTierValues).toContain('grp_wildcard');
    expect(secTierValues).toContain('bal_ut');
    expect(secTierValues).toContain('src_proxy_a');
    expect(secTierValues).toContain('src_desync');
    expect(secTierValues).toContain('src_desync_prefixed');
    expect(secTierValues).not.toContain('src_desync_disabled');
    expect(secTierValues).not.toContain('bal_prio');
    expect(secTierChoices.find((c) => c.value === 'src_desync')).toMatchObject({
      value: 'src_desync',
      label: 'Source: Adaptive Desync [DESYNC]',
      tierKind: 'source',
      tierName: 'Adaptive Desync [DESYNC]',
    });
    expect(
      secTierChoices.find((c) => c.value === 'src_desync_prefixed'),
    ).toMatchObject({
      value: 'src_desync_prefixed',
      label: 'Source: Edge Desync [EDGE]',
      tierKind: 'source',
      tierName: 'Edge Desync [EDGE]',
    });

    const outboundChoices = loaded.__extra.currentOutboundNameChoices(
      'Sec_Priority',
      [],
    );
    const outboundValues = outboundChoices.map((c) => c.value);
    expect(outboundValues).toContain('ProxyA');
    expect(outboundValues).not.toContain('src_desync');
    expect(outboundValues).not.toContain('Adaptive Desync');

    const withSavedDisabled = loaded.__extra.currentSectionPriorityTierChoices(
      'Sec_Priority',
      ['src_desync_disabled'],
    );
    expect(
      withSavedDisabled.find((c) => c.value === 'src_desync_disabled'),
    ).toMatchObject({
      value: 'src_desync_disabled',
      label: 'Source: Disabled Desync',
      tierKind: 'source',
    });

    const sectionSrc = fs.readFileSync(sectionTsPath, 'utf8');
    const refs = sectionSrc.match(/currentSectionPriorityTierChoices/g) || [];
    expect(refs.length).toBe(5);
  });
});
