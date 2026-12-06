/// <reference types="vite/client" />
/* eslint-disable @typescript-eslint/no-explicit-any */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  attachPriorityTiersEditor,
  reorderPriorityTierValues,
  resolvePriorityTierDescriptor,
  resolvePriorityTierInheritance,
} from '../priorityTiersEditor';
import sectionSource from '../../views/section.ts?raw';
import balancersSource from '../../views/balancers.ts?raw';

function createTestDom() {
  class MockClassList {
    private set = new Set<string>();
    constructor(initial = '') {
      for (const token of initial.split(/\s+/).filter(Boolean)) {
        this.set.add(token);
      }
    }
    add(...tokens: string[]) {
      tokens.forEach((t) => this.set.add(t));
    }
    remove(...tokens: string[]) {
      tokens.forEach((t) => this.set.delete(t));
    }
    toggle(token: string, force?: boolean) {
      if (force === undefined) {
        if (this.set.has(token)) {
          this.set.delete(token);
          return false;
        }
        this.set.add(token);
        return true;
      }
      if (force) this.set.add(token);
      else this.set.delete(token);
      return force;
    }
    contains(token: string) {
      return this.set.has(token);
    }
    toString() {
      return Array.from(this.set).join(' ');
    }
  }

  let activeEl: any = null;
  const setActiveEl = (node: any) => {
    activeEl = node;
  };
  const bubbleEvent = (startNode: any, eventObj: any) => {
    let cur: any = startNode;
    let stopped = false;
    const origStop = eventObj.stopPropagation?.bind(eventObj);
    eventObj.stopPropagation = () => {
      stopped = true;
      origStop?.();
    };
    while (cur) {
      const list = (cur.listeners[eventObj.type] || []).slice();
      for (const fn of list) {
        fn(eventObj);
      }
      if (stopped || !eventObj.bubbles) break;
      cur = cur.parentNode;
    }
  };

  class MockNode {
    tagName = '';
    nodeType = 1;
    children: any[] = [];
    parentNode: any = null;
    attrs: Record<string, string> = {};
    listeners: Record<string, Array<(ev: any) => void>> = {};
    classList = new MockClassList();
    style: Record<string, string> = {};
    hidden = false;
    disabled = false;
    checked = false;
    value = '';
    scrollTop = 0;
    clientHeight = 220;
    scrollHeight = 400;
    private _text = '';

    constructor(tag: string) {
      this.tagName = tag.toUpperCase();
    }

    get id() {
      return this.attrs.id || '';
    }
    set id(val: string) {
      this.attrs.id = String(val || '');
    }

    get className() {
      return this.classList.toString();
    }
    set className(val: string) {
      this.classList = new MockClassList(val);
      this.attrs.class = val;
    }

    get textContent(): string {
      if (this.children.length === 0) return this._text;
      return this.children.map((c) => c.textContent ?? '').join('');
    }
    set textContent(val: string) {
      this.children.forEach((c) => {
        c.parentNode = null;
      });
      this.children = [];
      this._text = String(val ?? '');
    }

    get firstChild() {
      return this.children[0] || null;
    }

    getBoundingClientRect() {
      return {
        top: 0,
        bottom: 40,
        height: 40,
        left: 0,
        right: 300,
        width: 300,
      };
    }

    setAttribute(name: string, val: string) {
      this.attrs[name] = String(val);
      if (name === 'class') {
        this.classList = new MockClassList(String(val));
      } else if (name === 'hidden') {
        this.hidden = true;
      } else if (name === 'disabled') {
        this.disabled = true;
      } else if (name === 'value') {
        this.value = String(val);
      }
    }

    removeAttribute(name: string) {
      delete this.attrs[name];
      if (name === 'hidden') this.hidden = false;
      if (name === 'disabled') this.disabled = false;
    }

    getAttribute(name: string) {
      if (name === 'class') return this.classList.toString();
      if (name === 'value') return this.value;
      return this.attrs[name] ?? null;
    }

    appendChild(child: any) {
      if (!child) return child;
      if (child.nodeType === 11) {
        const list = child.children.slice();
        for (const sub of list) {
          this.appendChild(sub);
        }
        child.children = [];
        return child;
      }
      if (child.parentNode) {
        child.parentNode.removeChild(child);
      }
      child.parentNode = this;
      this.children.push(child);
      return child;
    }

    insertBefore(newNode: any, refNode: any) {
      if (!refNode) return this.appendChild(newNode);
      if (newNode.parentNode) {
        newNode.parentNode.removeChild(newNode);
      }
      newNode.parentNode = this;
      const idx = this.children.indexOf(refNode);
      if (idx >= 0) this.children.splice(idx, 0, newNode);
      else this.children.push(newNode);
      return newNode;
    }

    removeChild(child: any) {
      const idx = this.children.indexOf(child);
      if (idx >= 0) {
        this.children.splice(idx, 1);
        child.parentNode = null;
      }
      return child;
    }

    contains(target: any): boolean {
      if (target === this) return true;
      let cur: any = target?.parentNode;
      while (cur) {
        if (cur === this) return true;
        cur = cur.parentNode;
      }
      return false;
    }

    addEventListener(type: string, fn: (ev: any) => void) {
      if (!this.listeners[type]) this.listeners[type] = [];
      this.listeners[type].push(fn);
    }

    removeEventListener(type: string, fn: (ev: any) => void) {
      if (!this.listeners[type]) return;
      this.listeners[type] = this.listeners[type].filter((f) => f !== fn);
    }

    dispatchEvent(ev: any) {
      const eventObj =
        typeof ev === 'string' ? { type: ev, bubbles: true } : ev;
      if (!eventObj.target) {
        Object.defineProperty(eventObj, 'target', {
          value: this,
          configurable: true,
        });
      }
      bubbleEvent(this, eventObj);
      return true;
    }

    click() {
      if (this.disabled) return;
      if (this.tagName === 'INPUT' && this.attrs.type === 'checkbox') {
        this.checked = !this.checked;
      }
      this.dispatchEvent({
        type: 'click',
        bubbles: true,
        preventDefault() {},
        stopPropagation() {},
      });
    }

    focus() {
      setActiveEl(this);
    }

    matchesSimple(sel: string, root: any): boolean {
      const trimmed = sel.trim();
      if (!trimmed) return false;
      if (trimmed.startsWith(':scope > ')) {
        if (this.parentNode !== root) return false;
        return this.matchesSimple(trimmed.slice(':scope > '.length), root);
      }
      if (trimmed.includes(' > ')) {
        const [parentSel, childSel] = trimmed.split(' > ');
        return (
          this.matchesSimple(childSel, root) &&
          this.parentNode != null &&
          this.parentNode.matchesSimple(parentSel, root)
        );
      }
      const attrMatch = trimmed.match(/^([^{[]*)\[([^=\]]+)="([^"]*)"\]$/);
      if (attrMatch) {
        const [, baseSel, attrName, attrVal] = attrMatch;
        const baseOk = baseSel ? this.matchesSimple(baseSel, root) : true;
        return baseOk && this.getAttribute(attrName) === attrVal;
      }
      if (trimmed.startsWith('.')) {
        return this.classList.contains(trimmed.slice(1));
      }
      return this.tagName === trimmed.toUpperCase();
    }

    querySelectorAll(selector: string): any[] {
      const parts = selector.split(',').map((s) => s.trim());
      const results: any[] = [];
      const walk = (node: any) => {
        for (const child of node.children) {
          if (parts.some((p) => child.matchesSimple(p, this))) {
            results.push(child);
          }
          walk(child);
        }
      };
      walk(this);
      return results;
    }

    querySelector(selector: string): any {
      return this.querySelectorAll(selector)[0] || null;
    }
  }

  const docListeners: Record<string, Array<(ev: any) => void>> = {};
  const body = new MockNode('body');
  const head = new MockNode('head');
  const documentMock: any = {
    documentElement: { lang: 'ru' },
    head,
    body,
    get activeElement() {
      return activeEl;
    },
    createElement: (tag: string) => new MockNode(tag),
    createElementNS: (_ns: string, tag: string) => new MockNode(tag),
    createTextNode: (text: string) => {
      const n = new MockNode('#text');
      n.nodeType = 3;
      n.textContent = text;
      return n;
    },
    createDocumentFragment: () => {
      const f = new MockNode('#fragment');
      f.nodeType = 11;
      return f;
    },
    getElementById: (id: string) => {
      const walk = (node: any): any => {
        if (node.attrs?.id === id) return node;
        for (const ch of node.children || []) {
          const hit = walk(ch);
          if (hit) return hit;
        }
        return null;
      };
      return walk(head) || walk(body);
    },
    addEventListener: (type: string, fn: (ev: any) => void) => {
      if (!docListeners[type]) docListeners[type] = [];
      docListeners[type].push(fn);
    },
    removeEventListener: (type: string, fn: (ev: any) => void) => {
      if (!docListeners[type]) return;
      docListeners[type] = docListeners[type].filter((f) => f !== fn);
    },
  };

  return { MockNode, documentMock };
}

function createMockDynamicList(MockNode: any, initialValues: string[]) {
  let values = initialValues.slice();
  const node = new MockNode('div');
  node.className = 'cbi-dynlist';
  const addItem = new MockNode('div');
  addItem.className = 'add-item';
  node.appendChild(addItem);

  const widget: any = {
    options: { id: 'cbid.tachyon.settings.outbound_group_levels' },
    choices: {},
    getValue: () => values.slice(),
    setValue: (next: string[]) => {
      values = Array.isArray(next) ? next.slice() : [];
    },
  };

  return { node, widget, getStored: () => values.slice() };
}

describe('priorityTiersEditor', () => {
  const origDocument = (globalThis as any).document;
  const origWindow = (globalThis as any).window;
  const origUci = (globalThis as any).uci;

  beforeEach(() => {
    const { documentMock } = createTestDom();
    (globalThis as any).document = documentMock;
    (globalThis as any).window = {
      innerHeight: 900,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    };
  });

  afterEach(() => {
    (globalThis as any).document = origDocument;
    (globalThis as any).window = origWindow;
    (globalThis as any).uci = origUci;
  });

  it('renders numbered priority list with Primary badge on #1 and semantic type badges from stable IDs', () => {
    const { MockNode } = createTestDom();
    (globalThis as any).uci = {
      get: (_pkg: string, id: string, opt: string) => {
        if (opt !== '.type') return null;
        if (id === 'grp_eu') return 'outbound_group';
        if (id === 'src_ps1') return 'outbound_source';
        if (id === 'bal_fast') return 'balancer';
        return null;
      },
    };
    const { node, widget } = createMockDynamicList(MockNode, [
      'srv:DE Alpha',
      'src_ps1',
      'grp_eu',
      'bal_fast',
      'direct',
    ]);
    (globalThis as any).document.body.appendChild(node);

    const choices = [
      {
        value: 'srv:DE Alpha',
        label: 'Сервер: [PS1] DE Alpha [VLESS]',
        tierKind: 'server' as const,
        tierName: '[PS1] DE Alpha [VLESS]',
      },
      {
        value: 'src_ps1',
        label: 'Источник: PS1 [SUBSCRIPTION]',
        tierKind: 'source' as const,
        tierName: 'PS1 [SUBSCRIPTION]',
      },
      {
        value: 'grp_eu',
        label: 'Группа: Europe Pool',
        tierKind: 'group' as const,
        tierName: 'Europe Pool',
      },
      {
        value: 'bal_fast',
        label: 'Балансировщик: Fastest [URLTEST]',
        tierKind: 'balancer' as const,
        tierName: 'Fastest [URLTEST]',
      },
      {
        value: 'direct',
        label: 'Прямое подключение (резерв)',
        tierKind: 'direct' as const,
        tierName: 'Прямое подключение (резерв)',
      },
    ];

    attachPriorityTiersEditor(widget, node, { choices });

    const rows = node.querySelectorAll('.tachyon-prio__item');
    expect(rows).toHaveLength(5);

    const ranks = rows.map(
      (r: any) => r.querySelector('.tachyon-prio__rank')?.textContent,
    );
    expect(ranks).toEqual(['1', '2', '3', '4', '5']);

    expect(
      rows[0].querySelector('.tachyon-prio__primary-badge')?.textContent,
    ).toBe('Основной');
    expect(rows[1].querySelector('.tachyon-prio__primary-badge')).toBeNull();

    const typeBadges = rows.map(
      (r: any) => r.querySelector('.tachyon-prio__type-badge')?.textContent,
    );
    expect(typeBadges).toEqual([
      'Сервер',
      'Источник',
      'Группа',
      'Балансировщик',
      'Напрямую',
    ]);

    expect(rows[0].querySelector('.tachyon-prio__btn--up')?.disabled).toBe(
      true,
    );
    expect(rows[0].querySelector('.tachyon-prio__btn--down')?.disabled).toBe(
      false,
    );
    expect(rows[4].querySelector('.tachyon-prio__btn--down')?.disabled).toBe(
      true,
    );
  });

  it('reorders items via Up/Down buttons, Drag & Drop, Alt+Arrows, and Remove while updating saved config order', () => {
    const { MockNode } = createTestDom();
    const savedConfig: { outbound_group_levels: string[] } = {
      outbound_group_levels: ['srv:DE Alpha', 'srv:DE Alpha-1', 'direct'],
    };
    const { node, widget, getStored } = createMockDynamicList(
      MockNode,
      savedConfig.outbound_group_levels,
    );
    (globalThis as any).document.body.appendChild(node);

    const optionMock = {
      onchange: vi.fn((_ev: any, _sid: string, vals: string[]) => {
        savedConfig.outbound_group_levels = vals.slice();
      }),
    };

    const choices = [
      {
        value: 'srv:DE Alpha',
        label: 'Server: [PS1] DE Alpha [VLESS]',
        tierKind: 'server' as const,
        tierName: '[PS1] DE Alpha [VLESS]',
      },
      {
        value: 'srv:DE Alpha-1',
        label: 'Server: [Aggregated] DE Alpha [VLESS]',
        tierKind: 'server' as const,
        tierName: '[Aggregated] DE Alpha [VLESS]',
      },
      {
        value: 'direct',
        label: 'Direct Connection (Fallback)',
        tierKind: 'direct' as const,
        tierName: 'Direct Connection (Fallback)',
      },
    ];

    attachPriorityTiersEditor(widget, node, {
      choices,
      option: optionMock,
      sectionId: 'settings',
    });

    // Move second item (duplicate-named DE Alpha-1 from Aggregated) up to #1
    let rows = node.querySelectorAll('.tachyon-prio__item');
    rows[1].querySelector('.tachyon-prio__btn--up').click();

    expect(getStored()).toEqual(['srv:DE Alpha-1', 'srv:DE Alpha', 'direct']);
    expect(savedConfig.outbound_group_levels).toEqual([
      'srv:DE Alpha-1',
      'srv:DE Alpha',
      'direct',
    ]);

    rows = node.querySelectorAll('.tachyon-prio__item');
    expect(rows[0].getAttribute('data-value')).toBe('srv:DE Alpha-1');
    expect(
      rows[0].querySelector('.tachyon-prio__primary-badge'),
    ).not.toBeNull();
    expect(rows[1].querySelector('.tachyon-prio__primary-badge')).toBeNull();

    // Drag & Drop item 2 (direct) before item 0
    rows[2].dispatchEvent({
      type: 'dragstart',
      bubbles: true,
      preventDefault() {},
      dataTransfer: { effectAllowed: 'move', setData: vi.fn() },
    });
    rows[0].dispatchEvent({
      type: 'dragover',
      bubbles: true,
      clientY: 5,
      preventDefault() {},
      dataTransfer: { dropEffect: 'move' },
    });
    rows[0].dispatchEvent({
      type: 'drop',
      bubbles: true,
      preventDefault() {},
    });

    expect(savedConfig.outbound_group_levels).toEqual([
      'direct',
      'srv:DE Alpha-1',
      'srv:DE Alpha',
    ]);

    // Alt+ArrowDown moves item 0 down to index 1
    rows = node.querySelectorAll('.tachyon-prio__item');
    rows[0].dispatchEvent({
      type: 'keydown',
      altKey: true,
      key: 'ArrowDown',
      bubbles: true,
      preventDefault() {},
    });
    expect(savedConfig.outbound_group_levels).toEqual([
      'srv:DE Alpha-1',
      'direct',
      'srv:DE Alpha',
    ]);

    // Remove middle item ('direct')
    rows = node.querySelectorAll('.tachyon-prio__item');
    rows[1].querySelector('.tachyon-prio__btn--remove').click();
    expect(savedConfig.outbound_group_levels).toEqual([
      'srv:DE Alpha-1',
      'srv:DE Alpha',
    ]);
  });

  it('preserves user order across reopen, subscription refresh, long names, and 25+ tiers', () => {
    const { MockNode } = createTestDom();
    const longName =
      'Очень-длинное-название-сервера-с-префиксом-и-деталями-транспорта-VLESS-Reality-xhttp-Frankfurt-Main-Node-01';
    const manyChoices = Array.from({ length: 26 }, (_, i) => ({
      value: `srv:node-${i + 1}`,
      label:
        i === 0
          ? `Сервер: ${longName}`
          : `Сервер: Node ${String(i + 1).padStart(2, '0')} [VLESS]`,
      tierKind: 'server' as const,
      tierName:
        i === 0 ? longName : `Node ${String(i + 1).padStart(2, '0')} [VLESS]`,
    }));

    // User order intentionally reversed vs choice order
    const persistedOrder = manyChoices.map((c) => c.value).reverse();
    const { node, widget } = createMockDynamicList(MockNode, persistedOrder);
    (globalThis as any).document.body.appendChild(node);

    const handle = attachPriorityTiersEditor(widget, node, {
      choices: manyChoices,
    })!;
    expect(handle.getValues()).toEqual(persistedOrder);

    let rows = node.querySelectorAll('.tachyon-prio__item');
    expect(rows).toHaveLength(26);
    expect(
      rows[25].querySelector('.tachyon-prio__title-btn')?.textContent,
    ).toBe(longName);

    // Click long name to expand full title
    rows[25].querySelector('.tachyon-prio__title-btn').click();
    expect(rows[25].classList.contains('is-expanded')).toBe(true);
    expect(
      rows[25]
        .querySelector('.tachyon-prio__title-btn')
        ?.getAttribute('aria-expanded'),
    ).toBe('true');

    // Subscription refresh with reordered/updated choices must preserve user order
    handle.refreshChoices([
      ...manyChoices.slice().reverse(),
      {
        value: 'srv:new-node-27',
        label: 'Сервер: New Node 27',
        tierKind: 'server',
        tierName: 'New Node 27',
      },
    ]);
    expect(handle.getValues()).toEqual(persistedOrder);
    rows = node.querySelectorAll('.tachyon-prio__item');
    expect(rows).toHaveLength(26);
    expect(rows[0].getAttribute('data-value')).toBe('srv:node-26');
  });

  it('resolves descriptors cleanly and wires orderedPriorityTiers only to priority balancers in section.ts', () => {
    expect(reorderPriorityTierValues(['a', 'b', 'c'], 2, 0)).toEqual([
      'c',
      'a',
      'b',
    ]);
    const desc = resolvePriorityTierDescriptor(
      'direct',
      new Map([['direct', { value: 'direct', label: 'Direct Fallback' }]]),
    );
    expect(desc.kind).toBe('direct');

    const matches = sectionSource.match(/orderedPriorityTiers:\s*true/g) || [];
    expect(matches.length).toBe(2);
  });

  it('handles empty list, single item, thin SVG icons, no duplicate counter, and cancel without saving', () => {
    const { MockNode } = createTestDom();
    const savedConfig: Record<string, string[]> = {
      outbound_group_levels: ['ps1'],
    };

    // 1. Empty list
    const emptyDl = createMockDynamicList(MockNode, []);
    (globalThis as any).document.body.appendChild(emptyDl.node);
    const emptyHandle = attachPriorityTiersEditor(
      emptyDl.widget,
      emptyDl.node,
      {
        choices: [
          {
            value: 'ps1',
            label: 'Источник: PS1 [PS1]',
            tierKind: 'source',
            tierName: 'PS1 [PS1]',
          },
          {
            value: 'direct',
            label: 'Direct',
            tierKind: 'direct',
            tierName: 'Direct',
          },
        ],
      },
    )!;
    expect(emptyHandle.getValues()).toEqual([]);
    expect(emptyDl.node.querySelector('.tachyon-prio__empty')).not.toBeNull();
    expect(emptyDl.node.querySelector('.tachyon-prio__caption')?.hidden).toBe(
      true,
    );
    expect(emptyDl.node.querySelector('.tachyon-prio__count')).toBeNull();

    // 2. Single element
    emptyHandle.setValues(['ps1']);
    let rows = emptyDl.node.querySelectorAll('.tachyon-prio__item');
    expect(rows).toHaveLength(1);
    expect(rows[0].getAttribute('draggable')).toBe('false');
    expect(rows[0].querySelector('.tachyon-prio__btn--up')?.disabled).toBe(
      true,
    );
    expect(rows[0].querySelector('.tachyon-prio__btn--down')?.disabled).toBe(
      true,
    );
    expect(rows[0].querySelector('.tachyon-prio__btn--remove')?.disabled).toBe(
      false,
    );
    expect(
      rows[0].querySelector('.tachyon-prio__btn--up')?.querySelector('svg'),
    ).not.toBeNull();
    expect(
      rows[0].querySelector('.tachyon-prio__btn--down')?.querySelector('svg'),
    ).not.toBeNull();
    expect(
      rows[0].querySelector('.tachyon-prio__btn--remove')?.querySelector('svg'),
    ).not.toBeNull();
    expect(
      rows[0].querySelector('.tachyon-prio__drag')?.querySelector('svg'),
    ).not.toBeNull();

    // 3. Edit without committing to savedConfig ("Cancel" scenario), then reopen from savedConfig
    emptyHandle.setValues(['direct', 'ps1']);
    expect(emptyHandle.getValues()).toEqual(['direct', 'ps1']);
    // Simulate closing modal without clicking Save -> savedConfig stays unchanged;
    // reopening creates a fresh widget loaded from savedConfig:
    const reopenedDl = createMockDynamicList(
      MockNode,
      savedConfig.outbound_group_levels,
    );
    (globalThis as any).document.body.appendChild(reopenedDl.node);
    const reopenedHandle = attachPriorityTiersEditor(
      reopenedDl.widget,
      reopenedDl.node,
      {
        choices: [
          {
            value: 'ps1',
            label: 'Источник: PS1 [PS1]',
            tierKind: 'source',
            tierName: 'PS1 [PS1]',
          },
          {
            value: 'direct',
            label: 'Direct',
            tierKind: 'direct',
            tierName: 'Direct',
          },
        ],
      },
    )!;
    expect(reopenedHandle.getValues()).toEqual(['ps1']);
    rows = reopenedDl.node.querySelectorAll('.tachyon-prio__item');
    expect(rows).toHaveLength(1);
    expect(rows[0].getAttribute('data-value')).toBe('ps1');
  });

  it('inherits shared balancer tiers in section until explicitly overridden and resets cleanly (#717)', () => {
    const shared = ['grp_fast', 'src_backup', 'direct'];

    // 1. Default section with no override inherits shared balancer levels.
    const inherited = resolvePriorityTierInheritance({
      perBalancerLevels: [],
      sectionLegacyLevels: [],
      balancerLevels: shared,
    });
    expect(inherited.mode).toBe('inherited');
    expect(inherited.sectionOverrideLevels).toEqual([]);
    expect(inherited.balancerLevels).toEqual(shared);
    expect(inherited.effectiveLevels).toEqual(shared);

    // 2. Section override takes precedence over shared balancer levels.
    const overridden = resolvePriorityTierInheritance({
      perBalancerLevels: ['srv:Custom Node', 'direct'],
      sectionLegacyLevels: [],
      balancerLevels: shared,
    });
    expect(overridden.mode).toBe('override');
    expect(overridden.sectionOverrideLevels).toEqual([
      'srv:Custom Node',
      'direct',
    ]);
    expect(overridden.effectiveLevels).toEqual(['srv:Custom Node', 'direct']);

    // 3. Clearing section override falls back to shared balancer levels without mutating balancer.
    const afterReset = resolvePriorityTierInheritance({
      perBalancerLevels: [],
      sectionLegacyLevels: [],
      balancerLevels: shared,
    });
    expect(afterReset.mode).toBe('inherited');
    expect(afterReset.effectiveLevels).toEqual(shared);

    // 4. Views wire shared editor on balancers.ts and explicit override/reset on section.ts.
    expect(balancersSource).toContain("'outbound_group_levels'");
    expect(balancersSource).toContain('attachPriorityTiersEditor');
    expect(sectionSource).toContain("'override_priority_levels'");
    expect(sectionSource).toContain("'_reset_priority_override'");
    expect(sectionSource).not.toContain(
      'existing.outbound_group_levels = legacySec.length',
    );
  });
});
