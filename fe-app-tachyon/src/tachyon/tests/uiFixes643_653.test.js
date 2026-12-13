import fs from 'node:fs';
import Module from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import { describe, expect, it, vi } from 'vitest';

const testDir = path.dirname(fileURLToPath(import.meta.url));
const viewsDir = path.resolve(testDir, '../../views');

function createMockUci(initial = {}) {
  const store = {};
  for (const [k, v] of Object.entries(initial)) {
    store[k] = { ...v };
  }
  return {
    store,
    state: {
      values: { tachyon: store },
      creates: { tachyon: {} },
      changes: { tachyon: {} },
      deletes: { tachyon: {} },
    },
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
    resolveSID: (_pkg, sid) => sid,
    remove: vi.fn((_pkg, sid) => {
      delete store[sid];
    }),
  };
}

function createFormMock() {
  const createdOptions = [];
  const formProto = {
    write: () => {},
    cfgvalue: function (sid, setValue) {
      if (arguments.length === 2) {
        this.__lastSetValue = setValue;
        return setValue;
      }
      return this.__stored?.[sid];
    },
    load: vi.fn(() => Promise.resolve([])),
    value: () => {},
    depends: () => {},
  };
  const makeClass = (typeName, proto = formProto) => {
    const cls = function () {};
    cls.prototype = { ...proto, _type: typeName };
    cls.extend = (ext) => {
      const sub = makeClass(typeName, { ...cls.prototype, ...(ext || {}) });
      sub.prototype.super = function (method, ...args) {
        const fn = cls.prototype[method];
        return typeof fn === 'function' ? fn.apply(this, args) : undefined;
      };
      return sub;
    };
    return cls;
  };
  const SectionMixin = {
    ...formProto,
    tab: () => {},
    option: function (Cls, name) {
      const proto = Cls && Cls.prototype ? Cls.prototype : formProto;
      const opt = {
        _class: Cls,
        option: name,
        value: () => {},
        depends: () => {},
        cfgvalue: proto.cfgvalue,
        load: proto.load,
      };
      createdOptions.push(opt);
      return opt;
    },
    taboption: function (_tab, Cls, name) {
      return this.option(Cls, name);
    },
  };
  return {
    createdOptions,
    Value: makeClass('Value'),
    ListValue: makeClass('ListValue'),
    DynamicList: makeClass('DynamicList'),
    Flag: makeClass('Flag'),
    TextValue: makeClass('TextValue'),
    DummyValue: makeClass('DummyValue'),
    SectionValue: makeClass('SectionValue'),
    GridSection: makeClass('GridSection', {
      ...SectionMixin,
      addModalOptions: vi.fn(),
      renderMoreOptionsModal: vi.fn(() => Promise.resolve()),
      handleModalCancel: vi.fn(),
      render: vi.fn(() => Promise.resolve(null)),
    }),
    TableSection: makeClass('TableSection', SectionMixin),
    TypedSection: makeClass('TypedSection', SectionMixin),
    NamedSection: makeClass('NamedSection', SectionMixin),
    Map: function () {},
    JSONMap: function () {},
  };
}

function loadView(fileName, overrides = {}, extraExports = []) {
  const rawTs = fs.readFileSync(path.join(viewsDir, fileName), 'utf8');
  const stripped = Module.stripTypeScriptTypes(rawTs, { mode: 'strip' });
  const extraObj = extraExports.length
    ? `const __extra = { ${extraExports.join(', ')} };`
    : 'const __extra = {};';
  const jsBody = stripped.replace(
    /^export default (?:baseclass|view)\.extend\([\s\S]*?\);\s*$/m,
    `${extraObj}\nreturn { __extra, __exported: EntryPointFallback };`,
  );

  const withoutImportExport = jsBody
    .replace(/^import\s+[\s\S]*?from\s+['"][^'"]+['"];\s*$/gm, '')
    .replace(/^import\s+['"][^'"]+['"];\s*$/gm, '');

  const formMock = overrides.form || createFormMock();
  const sandbox = {
    _: (s) => s,
    E:
      overrides.E ||
      (() => ({
        style: {},
        classList: { add() {}, remove() {} },
        querySelector: () => null,
        querySelectorAll: () => [],
        appendChild: () => {},
        addEventListener: () => {},
      })),
    L: {
      toArray: (v) =>
        Array.isArray(v)
          ? v
          : v
            ? String(v).trim().split(/\s+/).filter(Boolean)
            : [],
      bind: (fn, ctx) => fn.bind(ctx),
      resource: (p) => p,
      env: { lang: 'en' },
    },
    uci: overrides.uci || createMockUci(),
    fs: {
      stat: () => Promise.reject(new Error('no fs')),
      read: () => Promise.resolve('{}'),
      read_direct: () => Promise.resolve('{}'),
      exec_direct: () => Promise.resolve('{}'),
      exec: () => Promise.resolve({ stdout: '{}' }),
    },
    ui: {
      DynamicList: formMock.DynamicList,
      hideModal: vi.fn(),
      addNotification: vi.fn(),
      changes: { init: vi.fn(), setIndicator: vi.fn() },
    },
    network: {
      getDevices: () => Promise.resolve([]),
      getNetworks: () => Promise.resolve([]),
    },
    rpc: { declare: () => () => Promise.resolve({}) },
    dom: overrides.dom || { findClassInstance: () => null },
    widgets: {
      DeviceSelect: createFormMock().ListValue,
      NetworkSelect: createFormMock().ListValue,
    },
    form: formMock,
    baseclass: { extend: (obj) => obj },
    view: { extend: (obj) => obj },
    window: {
      setTimeout: () => 0,
      clearTimeout: () => {},
      addEventListener: () => {},
      removeEventListener: () => {},
      dispatchEvent: () => {},
    },
    document: {
      createElement: () => ({ style: {}, classList: { add() {} } }),
      getElementById: () => null,
      querySelector: () => null,
      querySelectorAll: () => [],
    },
    main: {
      TACHYON_UCI_PACKAGE: 'tachyon',
      TACHYON_ACTION_PROVIDERS_AVAILABILITY_EVENT: 'tachyon:avail',
      TACHYON_SETTINGS_SECTION_ID: 'settings',
      hasEditionFeature: () => true,
      formatSnapshotStamp: (s) => s,
      buildTachyonShellSection: () => ({}),
      createTabSection: () => ({}),
      getUiLanguage: () => 'en',
      attachSearchableCheckboxMultiSelect: () => {},
      attachSearchableMultiSelectToOption: () => {},
      attachCommunityListPicker: () => {},
      TachyonShellMethods: {},
      ...(overrides.main || {}),
    },
    section: overrides.section || {},
    settings: {},
    conditions: {},
    outbounds: {},
    balancers: {},
    server: {},
    parental: {},
    dashboard: {},
    monitoring: {},
    diagnostic: {},
    updates: {},
    localDevices: {},
    dnsSpeedTest: {},
    EntryPointFallback: {},
    Promise,
    JSON,
    Map,
    Set,
    Array,
    Object,
    String,
    Number,
    Boolean,
    RegExp,
    Error,
    Math,
    Date,
    console: globalThis.console,
  };

  const patched = withoutImportExport.replace(
    'return { __extra, __exported: EntryPointFallback };',
    'return { __extra };',
  );
  const fn = new vm.Script(`(function() {\n${patched}\n})()`).runInNewContext(
    sandbox,
  );
  return { extra: fn.__extra, formMock, sandbox };
}

describe('UI bugfix regressions (#643, #651, #652, #653)', () => {
  it('#651 & #653: preserves ListValue cfgvalue set_value forwarding for log_level and matches Rust AI watchdog defaults', () => {
    const rawSettings = fs.readFileSync(
      path.join(viewsDir, 'settings.ts'),
      'utf8',
    );
    const formMock = createFormMock();
    // settings.ts defines options inside createSettingsContent(section, ...)
    const stripped = Module.stripTypeScriptTypes(rawSettings, {
      mode: 'strip',
    }).replace(/^import\s+[\s\S]*?from\s+['"][^'"]+['"];\s*$/gm, '');
    const fnBody = stripped.replace(
      /^export default (?:baseclass|view)\.extend\([\s\S]*?\);\s*$/m,
      'return { createSettingsContent };',
    );
    const uci = createMockUci({
      settings: { '.type': 'settings', log_level: 'info' },
    });
    const listProto = formMock.ListValue.prototype;
    listProto.cfgvalue = function (sid, setVal) {
      if (arguments.length === 2) {
        this.__capturedSetValue = setVal;
        return setVal;
      }
      return uci.get('tachyon', sid, this.option);
    };
    const { createSettingsContent } = new vm.Script(
      `(function(require, _, E, L, uci, fs, ui, network, rpc, dom, widgets, form, baseclass, main, dns_speed_test, window, document) {\n${fnBody}\n})`,
    ).runInThisContext()(
      () => {},
      (s) => s,
      () => ({
        style: {},
        appendChild: () => {},
        classList: { add() {} },
        querySelector: () => null,
      }),
      {
        toArray: (v) => (Array.isArray(v) ? v : v ? [String(v)] : []),
        bind: (f, c) => f.bind(c),
        resource: (p) => p,
        env: { lang: 'en' },
      },
      uci,
      {
        read_direct: () => Promise.resolve('{}'),
        exec_direct: () => Promise.resolve('{}'),
        exec: () => Promise.resolve({ stdout: '{}' }),
      },
      { DynamicList: formMock.DynamicList, addNotification: vi.fn() },
      {
        getDevices: () => Promise.resolve([]),
        getNetworks: () => Promise.resolve([]),
      },
      { declare: () => () => Promise.resolve({}) },
      { findClassInstance: () => null },
      { DeviceSelect: formMock.ListValue, NetworkSelect: formMock.ListValue },
      formMock,
      { extend: (o) => o },
      new Proxy(
        {
          TACHYON_UCI_PACKAGE: 'tachyon',
          TACHYON_SETTINGS_SECTION_ID: 'settings',
          BOOTSTRAP_DNS_SERVER_OPTIONS: {},
          DNS_SERVER_OPTIONS: {},
          DNS_SERVERS_BY_PROTOCOL: { udp: {}, dot: {}, doh: {}, doq: {} },
          LATENCY_TEST_URL_OPTIONS: {},
          DEFAULT_LATENCY_TEST_URL: 'https://www.gstatic.com/generate_204',
          DOMAIN_LIST_OPTIONS: {},
          ROUTING_DOMAIN_OPTIONS: {},
          PRESET_RULESET_CHOICES: [],
          hasEditionFeature: () => true,
          formatSnapshotStamp: (s) => s,
          attachSearchableCheckboxMultiSelect: () => {},
          attachCommunityListPicker: () => {},
          getClashUIUrl: () => '',
          isEntwarePlatform: () => false,
          isTabAllowedInEdition: () => true,
          isTabVisibleInUci: () => true,
        },
        {
          get(target, prop) {
            return prop in target ? target[prop] : () => '';
          },
        },
      ),
      { createController: () => ({ render: () => ({}), mount: () => {} }) },
      { setTimeout: () => 0 },
      {
        createElement: () => ({ style: {} }),
        querySelector: () => null,
        querySelectorAll: () => [],
      },
    );

    const mockSection = {
      tab: () => {},
      option: formMock.GridSection.prototype.option,
      taboption: function (_tab, Cls, name, title, desc) {
        return this.option(Cls, name, title, desc);
      },
    };
    createSettingsContent(mockSection, [], {}, null, null);

    const logOpt = formMock.createdOptions.find(
      (o) => o.option === 'log_level',
    );
    expect(logOpt).toBeDefined();
    expect(logOpt.cfgvalue('settings', 'debug')).toBe('debug');
    expect(logOpt.__capturedSetValue).toBe('debug');
    expect(logOpt.cfgvalue('settings', 'panic')).toBe('fatal');
    expect(logOpt.__capturedSetValue).toBe('panic');
    expect(logOpt.cfgvalue('settings')).toBe('info');

    const adaptiveOpt = formMock.createdOptions.find(
      (o) => o.option === 'ai_adaptive_intervals_enabled',
    );
    const anomalyOpt = formMock.createdOptions.find(
      (o) => o.option === 'ai_anomaly_detection_enabled',
    );
    const thresholdOpt = formMock.createdOptions.find(
      (o) => o.option === 'ai_anomaly_reconnect_threshold',
    );
    expect(adaptiveOpt?.default).toBe('0');
    expect(anomalyOpt?.default).toBe('0');
    expect(thresholdOpt?.default).toBe('5');
  });

  it('#652: linking an existing Condition to a section does not wipe its community_lists during empty form sync', () => {
    const uci = createMockUci({
      sec1: { '.type': 'section', label: 'YouTube' },
      cond1: {
        '.type': 'condition',
        condition_type: 'atomic',
        community_lists: ['youtube', 'telegram'],
      },
    });
    const { extra } = loadView('section.ts', { uci }, [
      'captureInitialConditionRefs',
      'syncLinkedConditionOption',
    ]);

    extra.captureInitialConditionRefs('sec1');
    uci.set('tachyon', 'sec1', 'condition_refs', ['cond1']);
    extra.syncLinkedConditionOption('sec1', 'community_lists', null);
    expect(uci.get('tachyon', 'cond1', 'community_lists')).toEqual([
      'youtube',
      'telegram',
    ]);

    // When cond1 WAS already linked at modal open, clearing the option still syncs/unsets it.
    extra.captureInitialConditionRefs('sec1');
    extra.syncLinkedConditionOption('sec1', 'community_lists', null);
    expect(uci.get('tachyon', 'cond1', 'community_lists')).toBeNull();
  });

  it('#804: renders live _condition_logic_preview for >=1 condition with synchronously updated contents on condition_refs.onchange and protects 1->other pool switch', () => {
    const makeDomEl = (tag, attrs = {}, children = []) => {
      const node = {
        tag,
        attrs,
        style: {},
        children: [],
        textContent: '',
        set innerHTML(val) {
          if (val === '') {
            this.children = [];
            this.textContent = '';
          }
        },
        appendChild(ch) {
          this.children.push(ch);
          return ch;
        },
        closest: () => null,
        querySelector: () => null,
        querySelectorAll: () => [],
        addEventListener: () => {},
      };
      const items = Array.isArray(children) ? children : [children];
      items.forEach((item) => {
        if (item == null) return;
        if (typeof item === 'string') node.children.push(item);
        else node.children.push(item);
      });
      return node;
    };
    const flattenText = (node) => {
      if (node == null) return '';
      if (typeof node === 'string') return node;
      return (
        (node.textContent || '') +
        (node.children || []).map(flattenText).join(' ')
      );
    };

    const uci = createMockUci({
      sec1: {
        '.type': 'section',
        action: 'proxy',
        condition_refs: ['cond_ai'],
        community_lists: ['openai', 'anthropic', 'google_ai'],
      },
      cond_ai: {
        '.type': 'condition',
        name: 'AI & Cloud Services',
        condition_type: 'atomic',
        community_lists: ['openai', 'anthropic', 'google_ai'],
      },
      cond_custom: {
        '.type': 'condition',
        name: 'Custom Domains',
        condition_type: 'atomic',
        user_domains: ['custom.example'],
      },
    });

    const { extra: secExtra, formMock: secForm } = loadView(
      'section.ts',
      {
        uci,
        E: makeDomEl,
        main: {
          DOMAIN_LIST_OPTIONS: {
            openai: 'OpenAI',
            anthropic: 'Anthropic',
            google_ai: 'Google AI',
          },
        },
      },
      ['createSectionContent', 'captureInitialConditionRefs'],
    );
    const modalSec = {
      map: { data: {} },
      children: secForm.createdOptions,
      tab: () => {},
      option: secForm.GridSection.prototype.option,
      taboption: function (_tab, Cls, name, title, desc) {
        const opt = this.option(Cls, name, title, desc);
        opt.section = modalSec;
        return opt;
      },
    };
    secExtra.createSectionContent(modalSec);

    const condRefsOpt = secForm.createdOptions.find(
      (o) => o.option === 'condition_refs',
    );
    const condOpOpt = secForm.createdOptions.find(
      (o) => o.option === 'condition_operator',
    );
    const previewOpt = secForm.createdOptions.find(
      (o) => o.option === '_condition_logic_preview',
    );
    const commOpt = secForm.createdOptions.find(
      (o) => o.option === 'community_lists',
    );

    expect(condOpOpt.default).toBe('or');
    expect(condOpOpt.rmempty).toBe(false);

    let liveRefs = ['cond_ai'];
    condRefsOpt.formvalue = () => liveRefs;
    condOpOpt.formvalue = () => 'or';

    secExtra.captureInitialConditionRefs('sec1');
    const previewRoot = previewOpt.renderWidget('sec1');
    expect(previewRoot.style.display).toBe('');
    expect(flattenText(previewRoot)).toContain('AI & Cloud Services');
    expect(flattenText(previewRoot)).toContain('openai, anthropic, google_ai');

    // Synchronously update preview when user adds second condition via onchange
    liveRefs = ['cond_ai', 'cond_custom'];
    condRefsOpt.onchange({}, 'sec1', liveRefs);
    const twoText = flattenText(previewRoot);
    expect(twoText).toContain('[OR]');
    expect(twoText).toContain('AI & Cloud Services OR Custom Domains');
    expect(twoText).toContain('custom.example');

    // Switching 1 -> other (['cond_ai'] -> ['cond_custom']) must not overwrite cond_custom or leave stale mirror on sec1
    condRefsOpt.write('sec1', ['cond_custom']);
    commOpt.write('sec1', ['openai', 'anthropic', 'google_ai']);
    expect(uci.get('tachyon', 'sec1', 'condition_refs')).toEqual([
      'cond_custom',
    ]);
    expect(uci.get('tachyon', 'sec1', 'community_lists')).toBeNull();
    expect(uci.get('tachyon', 'cond_custom', 'community_lists')).toBeNull();
    expect(uci.get('tachyon', 'cond_ai', 'community_lists')).toEqual([
      'openai',
      'anthropic',
      'google_ai',
    ]);
  });

  it('#643: preserves disabled balancer_refs on section, prunes balancer_settings on unlink, and rolls back draft on parent modal cancel', () => {
    const uci = createMockUci({
      sec1: {
        '.type': 'section',
        action: 'proxy',
        balancer_refs: ['bal_active', 'bal_disabled'],
        balancer_settings: JSON.stringify({
          bal_active: { filter_mode: 'include' },
          bal_disabled: { filter_mode: 'exclude' },
        }),
      },
      bal_active: { '.type': 'balancer', enabled: '1', name: 'Active' },
      bal_disabled: { '.type': 'balancer', enabled: '0', name: 'Disabled' },
    });

    // 1. balancer_refs.cfgvalue must retain disabled balancers (#643)
    const { extra: secExtra, formMock: secForm } = loadView(
      'section.ts',
      { uci },
      ['createSectionContent'],
    );
    const modalSec = {
      map: { data: {} },
      tab: () => {},
      option: secForm.GridSection.prototype.option,
      taboption: function (_tab, Cls, name, title, desc) {
        return this.option(Cls, name, title, desc);
      },
    };
    secExtra.createSectionContent(modalSec);
    const balRefsOpt = secForm.createdOptions.find(
      (o) => o.option === 'balancer_refs',
    );
    expect(balRefsOpt.cfgvalue('sec1')).toEqual(['bal_active', 'bal_disabled']);

    // 2. Unlinking balancer from section in balancers.ts prunes its balancer_settings entry (#643)
    const { extra: balExtra } = loadView('balancers.ts', { uci }, [
      'updateSectionsRef',
    ]);
    balExtra.updateSectionsRef('balancer_refs', 'bal_disabled', []);
    expect(uci.get('tachyon', 'sec1', 'balancer_refs')).toEqual(['bal_active']);
    expect(JSON.parse(uci.get('tachyon', 'sec1', 'balancer_settings'))).toEqual(
      {
        bal_active: { filter_mode: 'include' },
      },
    );
    balExtra.updateSectionsRef('balancer_refs', 'bal_active', []);
    expect(uci.get('tachyon', 'sec1', 'balancer_refs')).toBeNull();
    expect(uci.get('tachyon', 'sec1', 'balancer_settings')).toBeNull();

    // 3. Parent modal cancel rolls back nested balancer_settings draft changes in tachyon.ts (#643)
    uci.set(
      'tachyon',
      'sec1',
      'balancer_settings',
      JSON.stringify({ bal_active: { filter_mode: 'include' } }),
    );
    const modalMap = { section: 'sec1', children: [] };
    const { extra: tachExtra } = loadView(
      'tachyon.ts',
      {
        uci,
        dom: { findClassInstance: () => modalMap },
      },
      ['configureGridSection'],
    );
    const sectionRef = {
      sectiontype: 'section',
      cfgsections: () => ['sec1'],
      children: [],
      renderMoreOptionsModal: vi.fn(() => Promise.resolve()),
      handleModalCancel: vi.fn(() => Promise.resolve()),
      handleModalSave: vi.fn(() => Promise.resolve()),
      getActiveModalMap: () => ({}),
      getPreviousModalMap: () => null,
    };
    tachExtra.configureGridSection(sectionRef, 'section', 'Sections', 'Add');
    sectionRef.renderMoreOptionsModal('sec1');
    uci.set(
      'tachyon',
      'sec1',
      'balancer_settings',
      JSON.stringify({ bal_active: { filter_mode: 'exclude' } }),
    );
    sectionRef.handleModalCancel(modalMap, null, false);
    expect(JSON.parse(uci.get('tachyon', 'sec1', 'balancer_settings'))).toEqual(
      {
        bal_active: { filter_mode: 'include' },
      },
    );
  });
});
