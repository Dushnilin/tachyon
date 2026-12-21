/// <reference types="vite/client" />
/* eslint-disable @typescript-eslint/no-explicit-any */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  attachSearchableCheckboxMultiSelect,
  attachSearchableMultiSelectToOption,
  createSearchableCheckboxMultiSelect,
  extractChoiceLabelText,
  normalizeMultiSelectChoices,
} from '../searchableCheckboxMultiSelect';
import balancersSource from '../../views/balancers.ts?raw';
import conditionsSource from '../../views/conditions.ts?raw';
import localDevicesSource from '../../views/local_devices.ts?raw';
import outboundsSource from '../../views/outbounds.ts?raw';
import parentalSource from '../../views/parental.ts?raw';
import sectionSource from '../../views/section.ts?raw';
import settingsSource from '../../views/settings.ts?raw';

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
    clientHeight = 200;
    scrollHeight = 200;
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

    get nextElementSibling() {
      if (!this.parentNode) return null;
      const idx = this.parentNode.children.indexOf(this);
      return idx >= 0 && idx + 1 < this.parentNode.children.length
        ? this.parentNode.children[idx + 1]
        : null;
    }

    get previousElementSibling() {
      if (!this.parentNode) return null;
      const idx = this.parentNode.children.indexOf(this);
      return idx > 0 ? this.parentNode.children[idx - 1] : null;
    }

    get firstChild() {
      return this.children[0] || null;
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
      if (newNode.nodeType === 11) {
        const list = newNode.children.slice();
        for (const sub of list) {
          this.insertBefore(sub, refNode);
        }
        newNode.children = [];
        return newNode;
      }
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

    replaceChildren(...nodes: any[]) {
      this.children.forEach((c) => {
        c.parentNode = null;
      });
      this.children = [];
      this._text = '';
      for (const n of nodes) {
        if (n) this.appendChild(n);
      }
    }

    contains(target: any): boolean {
      if (!target) return false;
      let cur: any = target;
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
      if (trimmed.includes(' ')) {
        const parts = trimmed.split(/\s+/);
        const lastSel = parts[parts.length - 1];
        if (!this.matchesSimple(lastSel, root)) return false;
        let cur: any = this.parentNode;
        let idx = parts.length - 2;
        while (cur && idx >= 0) {
          if (cur.matchesSimple(parts[idx], root)) {
            idx -= 1;
          }
          cur = cur.parentNode;
        }
        return idx < 0;
      }
      if (trimmed.startsWith('input[type="') && trimmed.endsWith('"]')) {
        const expected = trimmed.slice('input[type="'.length, -2);
        return this.tagName === 'INPUT' && this.attrs.type === expected;
      }
      if (trimmed.startsWith('[data-value="') && trimmed.endsWith('"]')) {
        const expected = trimmed.slice('[data-value="'.length, -2);
        return this.attrs['data-value'] === expected;
      }
      if (trimmed.startsWith('[data-action="') && trimmed.endsWith('"]')) {
        const expected = trimmed.slice('[data-action="'.length, -2);
        return this.attrs['data-action'] === expected;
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
    dispatchEvent: (ev: any) => {
      for (const fn of (docListeners[ev.type] || []).slice()) {
        fn(ev);
      }
    },
  };

  return {
    documentMock,
    MockNode,
    getActiveElement: () => activeEl,
    clearActiveElement: () => {
      activeEl = null;
    },
  };
}

describe('searchableCheckboxMultiSelect', () => {
  let domEnv: ReturnType<typeof createTestDom>;

  beforeEach(() => {
    domEnv = createTestDom();
    (globalThis as any).document = domEnv.documentMock;
    (globalThis as any).window = { innerHeight: 900 };
    (globalThis as any).E = undefined;
  });

  afterEach(() => {
    delete (globalThis as any).document;
    delete (globalThis as any).window;
    delete (globalThis as any).E;
  });

  it('normalizes array, object, and tuple choices cleanly without duplicates', () => {
    expect(
      normalizeMultiSelectChoices({
        ru: 'Russia (ru)',
        us: 'United States (us)',
      }),
    ).toEqual([
      { value: 'ru', label: 'Russia (ru)' },
      { value: 'us', label: 'United States (us)' },
    ]);
    expect(
      normalizeMultiSelectChoices([
        ['de', 'Germany'],
        'fr',
        { value: 'de', label: 'Duplicate' },
      ]),
    ).toEqual([
      { value: 'de', label: 'Germany' },
      { value: 'fr', label: 'fr' },
    ]);
  });

  it('renders chips with remove buttons, opens on trigger click, toggles checkboxes without closing, and closes on Escape/outside click', () => {
    const onChange = vi.fn();
    const modal = domEnv.documentMock.createElement('div');
    const modalEscSpy = vi.fn();
    modal.addEventListener('keydown', modalEscSpy);
    domEnv.documentMock.body.appendChild(modal);

    const ms = createSearchableCheckboxMultiSelect({
      choices: [
        { value: 'ru', label: 'Russia (ru)' },
        { value: 'de', label: 'Germany (de)' },
        { value: 'nl', label: 'Netherlands (nl)' },
      ],
      values: ['ru'],
      placeholder: '-- Select countries --',
      onChange,
    });
    modal.appendChild(ms.element);

    // Initially closed: 0 option rows rendered lazily, 1 chip rendered
    expect(ms.isOpen()).toBe(false);
    expect(ms.listElement.querySelectorAll('.tachyon-ms__option').length).toBe(
      0,
    );
    expect(ms.chipsElement.querySelectorAll('.tachyon-ms__chip').length).toBe(
      1,
    );
    expect(ms.trigger.textContent).toContain('Russia (ru)');

    // Open dropdown -> autofocuses search input
    ms.trigger.click();
    expect(ms.isOpen()).toBe(true);
    expect(domEnv.getActiveElement()).toBe(ms.searchInput);
    expect(ms.listElement.querySelectorAll('.tachyon-ms__option').length).toBe(
      3,
    );

    // Click row for Germany -> stays OPEN, updates chips and selected values
    const deRow = ms.listElement.querySelector('[data-value="de"]') as any;
    deRow.click();
    expect(ms.isOpen()).toBe(true);
    expect(ms.getValues()).toEqual(['ru', 'de']);
    expect(ms.chipsElement.querySelectorAll('.tachyon-ms__chip').length).toBe(
      2,
    );
    expect(onChange).toHaveBeenLastCalledWith(['ru', 'de'], { source: 'user' });

    // Remove Russia via chip × button -> stays open and updates values
    const ruChipRemove = ms.chipsElement.querySelector(
      '[data-value="ru"] .tachyon-ms__chip-remove',
    ) as any;
    ruChipRemove.click();
    expect(ms.getValues()).toEqual(['de']);
    expect(ms.isOpen()).toBe(true);
    expect(
      (
        ms.listElement.querySelector(
          '[data-value="ru"] input[type="checkbox"]',
        ) as any
      ).checked,
    ).toBe(false);

    // Escape inside search input closes panel and stops propagation (modal does not receive Escape)
    let escPropagated = true;
    ms.searchInput.dispatchEvent({
      type: 'keydown',
      key: 'Escape',
      bubbles: true,
      preventDefault() {},
      stopPropagation() {
        escPropagated = false;
      },
    } as any);
    expect(ms.isOpen()).toBe(false);
    expect(escPropagated).toBe(false);
    expect(modalEscSpy).not.toHaveBeenCalled();

    // Open again and click outside -> closes
    ms.trigger.click();
    expect(ms.isOpen()).toBe(true);
    const outside = domEnv.documentMock.createElement('div');
    domEnv.documentMock.body.appendChild(outside);
    domEnv.documentMock.dispatchEvent({
      type: 'pointerdown',
      target: outside,
    } as any);
    expect(ms.isOpen()).toBe(false);
  });

  it('filters by label and value, clears search with ×, and handles Enter on single match', () => {
    const ms = createSearchableCheckboxMultiSelect({
      choices: [
        { value: 'srv_de_01', label: 'Frankfurt Node [VLESS]' },
        { value: 'srv_nl_02', label: 'Amsterdam Edge [HY2]' },
        { value: 'srv_us_03', label: 'New York Core [TUIC]' },
      ],
    });
    domEnv.documentMock.body.appendChild(ms.element);
    ms.open();

    // Search by value substring
    ms.searchInput.value = 'nl_02';
    ms.searchInput.dispatchEvent({ type: 'input', bubbles: true } as any);
    let rows = ms.listElement.querySelectorAll('.tachyon-ms__option');
    expect(rows.length).toBe(1);
    expect(rows[0].getAttribute('data-value')).toBe('srv_nl_02');

    // Enter when 1 match toggles it without closing
    ms.searchInput.dispatchEvent({
      type: 'keydown',
      key: 'Enter',
      bubbles: true,
      preventDefault() {},
      stopPropagation() {},
    } as any);
    expect(ms.getValues()).toEqual(['srv_nl_02']);
    expect(ms.isOpen()).toBe(true);

    // Clear search button restores all 3 items
    const clearBtn = ms.panel.querySelector('.tachyon-ms__search-clear') as any;
    expect(clearBtn.hidden).toBe(false);
    clearBtn.click();
    expect(ms.searchInput.value).toBe('');
    rows = ms.listElement.querySelectorAll('.tachyon-ms__option');
    expect(rows.length).toBe(3);
  });

  it('renders 1500+ servers in batches (120 initially + Show more / scroll + full search)', () => {
    const hugeChoices = Array.from({ length: 1500 }, (_, i) => ({
      value: `srv_${i + 1}`,
      label:
        i === 1449 ? 'Tokyo Premium 1450 [VLESS]' : `Server #${i + 1} [VLESS]`,
    }));

    const ms = createSearchableCheckboxMultiSelect({
      choices: hugeChoices,
      batchSize: 120,
      selectVisibleLimit: 300,
    });
    domEnv.documentMock.body.appendChild(ms.element);

    // Closed: 0 option rows in DOM
    expect(ms.listElement.querySelectorAll('.tachyon-ms__option').length).toBe(
      0,
    );

    // Open: only first 120 rendered, "Select visible" hidden because 1500 > 300 without search
    ms.open();
    expect(ms.listElement.querySelectorAll('.tachyon-ms__option').length).toBe(
      120,
    );
    const selectVisibleBtn = ms.panel.querySelector(
      '[data-action="select-visible"]',
    ) as any;
    expect(selectVisibleBtn.hidden).toBe(true);

    // Click "Show more" -> renders 240 rows
    const moreBtn = ms.listElement.querySelector(
      '.tachyon-ms__more-btn',
    ) as any;
    expect(moreBtn).toBeTruthy();
    expect(moreBtn.textContent).toContain('1380');
    moreBtn.click();
    expect(ms.listElement.querySelectorAll('.tachyon-ms__option').length).toBe(
      240,
    );

    // Scroll near bottom -> loads next batch (360 rows)
    const listAny = ms.listElement as any;
    listAny.scrollTop = 950;
    listAny.clientHeight = 200;
    listAny.scrollHeight = 1000;
    ms.listElement.dispatchEvent({ type: 'scroll' } as any);
    expect(ms.listElement.querySelectorAll('.tachyon-ms__option').length).toBe(
      360,
    );

    // Search matches item #1450 across all 1500 choices AND enables "Select visible"
    ms.searchInput.value = 'Tokyo Premium';
    ms.searchInput.dispatchEvent({ type: 'input', bubbles: true } as any);
    const matched = ms.listElement.querySelectorAll('.tachyon-ms__option');
    expect(matched.length).toBe(1);
    expect(matched[0].getAttribute('data-value')).toBe('srv_1450');
    expect(selectVisibleBtn.hidden).toBe(false);

    // "Select visible" checks Tokyo Premium 1450
    selectVisibleBtn.click();
    expect(ms.getValues()).toEqual(['srv_1450']);

    // Clear all resets selection
    const clearAllBtn = ms.panel.querySelector(
      '[data-action="clear-all"]',
    ) as any;
    clearAllBtn.click();
    expect(ms.getValues()).toEqual([]);
  });

  it('supports allowCustom with validateItem and preserves selected values across refreshChoices()', () => {
    const ms = createSearchableCheckboxMultiSelect({
      choices: [
        { value: '1.1.1.1', label: 'Cloudflare (1.1.1.1)' },
        { value: '8.8.8.8', label: 'Google (8.8.8.8)' },
      ],
      values: ['9.9.9.9'],
      allowCustom: true,
      validateItem: (val) =>
        /^\d+\.\d+\.\d+\.\d+$/.test(val) ? true : 'Invalid IP',
    });
    domEnv.documentMock.body.appendChild(ms.element);
    ms.open();

    // Invalid custom value shows error and is not added
    ms.searchInput.value = 'not-an-ip';
    ms.searchInput.dispatchEvent({ type: 'input', bubbles: true } as any);
    const addBtn = ms.panel.querySelector('.tachyon-ms__custom-add-btn') as any;
    addBtn.click();
    expect(ms.getValues()).toEqual(['9.9.9.9']);
    expect((ms.panel.querySelector('.tachyon-ms__error') as any).hidden).toBe(
      false,
    );

    // Valid custom IP is added
    ms.searchInput.value = '77.88.8.8';
    ms.searchInput.dispatchEvent({ type: 'input', bubbles: true } as any);
    addBtn.click();
    expect(ms.getValues()).toEqual(['9.9.9.9', '77.88.8.8']);

    // refreshChoices updates labels without losing existing/custom selection
    ms.refreshChoices([
      { value: '77.88.8.8', label: 'Yandex DNS (77.88.8.8)' },
      { value: '1.1.1.1', label: 'Cloudflare DoH' },
    ]);
    expect(ms.getValues()).toEqual(['9.9.9.9', '77.88.8.8']);
    expect(
      (ms.chipsElement.querySelector('[data-value="77.88.8.8"]') as any)
        .textContent,
    ).toContain('Yandex DNS (77.88.8.8)');
  });

  it('syncs cleanly with LuCI ui.DynamicList & form.DynamicList (hidden inputs, getValue, setValue, events, and non-DOM stubs)', () => {
    const doc = domEnv.documentMock;
    const dlNode = doc.createElement('div');
    dlNode.className = 'cbi-dynlist';
    dlNode.id = 'cbid.tachyon.Main.include_countries';
    const addItem = doc.createElement('div');
    addItem.className = 'add-item';
    dlNode.appendChild(addItem);

    let currentVals = ['ru'];
    const renderHiddenItems = (vals: string[]) => {
      for (const el of dlNode.querySelectorAll('.item')) {
        dlNode.removeChild(el);
      }
      vals.forEach((v, idx) => {
        const item = doc.createElement('div');
        item.className = 'item';
        item.setAttribute('data-index', String(idx));
        const hid = doc.createElement('input');
        hid.setAttribute('type', 'hidden');
        hid.setAttribute('name', dlNode.id);
        hid.value = v;
        item.appendChild(hid);
        dlNode.insertBefore(item, addItem);
      });
    };
    renderHiddenItems(currentVals);

    const mockWidget: any = {
      node: dlNode,
      choices: { ru: 'Russia (ru)', de: 'Germany (de)', fi: 'Finland (fi)' },
      options: { id: dlNode.id, disabled: false },
      render: () => dlNode,
      getValue: () => currentVals.slice(),
      setValue: (vals: string[]) => {
        currentVals = vals.slice();
        renderHiddenItems(currentVals);
      },
    };

    const onchangeSpy = vi.fn();
    const dynChangeEvents: any[] = [];
    dlNode.addEventListener('cbi-dynlist-change', (ev: any) =>
      dynChangeEvents.push(ev),
    );

    const mockOption: any = {
      cbid: () => dlNode.id,
      keylist: ['ru', 'de', 'fi'],
      vallist: ['Russia (ru)', 'Germany (de)', 'Finland (fi)'],
      placeholder: '-- Select --',
      onchange: onchangeSpy,
      getUIElement: () => mockWidget,
      renderWidget: () => dlNode,
      formvalue: () => mockWidget.getValue(),
    };

    attachSearchableMultiSelectToOption(mockOption);
    const rendered = mockOption.renderWidget('Main', 0, ['ru']);
    doc.body.appendChild(rendered);

    const handle = (rendered as any).__tachyonMultiSelectHandle;
    expect(handle).toBeTruthy();
    expect(rendered.classList.contains('tachyon-dynlist-has-ms')).toBe(true);

    // Toggle Finland inside dropdown -> updates widget.getValue(), formvalue(), hidden inputs, and dispatches cbi-dynlist-change
    handle.open();
    (handle.listElement.querySelector('[data-value="fi"]') as any).click();
    expect(mockWidget.getValue()).toEqual(['ru', 'fi']);
    expect(mockOption.formvalue('Main')).toEqual(['ru', 'fi']);
    expect(
      Array.from(dlNode.querySelectorAll('.item > input[type="hidden"]')).map(
        (i: any) => i.value,
      ),
    ).toEqual(['ru', 'fi']);
    expect(dynChangeEvents.length).toBe(1);
    expect(onchangeSpy).toHaveBeenCalledTimes(1);

    // External widget.setValue(['de']) updates multiselect chips & checkboxes
    mockWidget.setValue(['de']);
    expect(handle.getValues()).toEqual(['de']);
    expect(
      handle.chipsElement.querySelectorAll('.tachyon-ms__chip').length,
    ).toBe(1);
    expect(
      (
        handle.listElement.querySelector(
          '[data-value="de"] input[type="checkbox"]',
        ) as any
      ).checked,
    ).toBe(true);
    expect(
      (
        handle.listElement.querySelector(
          '[data-value="fi"] input[type="checkbox"]',
        ) as any
      ).checked,
    ).toBe(false);

    // showChips: false keeps .item elements visible for SettingsDynamicList / DNS speed test
    const settingsNode = doc.createElement('div');
    settingsNode.className = 'cbi-dynlist';
    const settingsHandle = attachSearchableCheckboxMultiSelect(
      { getValue: () => [], setValue: () => {} },
      settingsNode,
      { choices: [{ value: 'bal1', label: 'Balancer 1' }], showChips: false },
    );
    expect(
      settingsNode.classList.contains('tachyon-dynlist-has-ms-items-visible'),
    ).toBe(true);
    expect(settingsHandle?.chipsElement.hidden).toBe(true);

    // Minimal non-DOM stub (e.g. VM test sandbox) safely returns stub untouched
    const stubOpt: any = { renderWidget: () => ({ style: {} }) };
    attachSearchableMultiSelectToOption(stubOpt);
    expect(stubOpt.renderWidget('s', 0, [])).toEqual({ style: {} });
  });

  it('lazily resolves LuCI widget via getUIElement/dom.findClassInstance and preserves .fkp-dynlist-settings in showChips: false mode', () => {
    const doc = domEnv.documentMock;
    const dlNode = doc.createElement('div');
    dlNode.className = 'cbi-dynlist fkp-connections-dynlist';
    dlNode.id = 'cbid.tachyon.Main.balancer_refs';
    const addItemEl = doc.createElement('div');
    addItemEl.className = 'add-item';
    dlNode.appendChild(addItemEl);

    const makeSettingsItem = (val: string, label: string) => {
      const item = doc.createElement('div');
      item.className = 'item';
      const hid = doc.createElement('input');
      hid.setAttribute('type', 'hidden');
      hid.setAttribute('name', dlNode.id);
      hid.value = val;
      const lbl = doc.createElement('span');
      lbl.className = 'fkp-dynlist-label';
      lbl.textContent = label;
      const gear = doc.createElement('span');
      gear.className = 'fkp-dynlist-settings';
      gear.textContent = '⚙';
      item.appendChild(hid);
      item.appendChild(lbl);
      item.appendChild(gear);
      return item;
    };

    const existingItem = makeSettingsItem('bal1', 'Balancer 1');
    dlNode.insertBefore(existingItem, addItemEl);

    let mounted = false;
    let currentVals = ['bal1'];
    const lazyWidget: any = {
      node: dlNode,
      choices: { bal1: 'Balancer 1', bal2: 'Balancer 2' },
      options: { id: dlNode.id },
      getValue: () => currentVals.slice(),
      setValue: (vals: string[]) => {
        currentVals = vals.slice();
        for (const el of dlNode.querySelectorAll('.item')) {
          dlNode.removeChild(el);
        }
        for (const v of currentVals) {
          dlNode.insertBefore(
            makeSettingsItem(v, lazyWidget.choices[v] || v),
            addItemEl,
          );
        }
      },
    };

    const widgetChangeEvents: any[] = [];
    dlNode.addEventListener('widget-change', (ev: any) =>
      widgetChangeEvents.push(ev),
    );

    const lazyOption: any = {
      cbid: () => dlNode.id,
      getUIElement: () => (mounted ? lazyWidget : null),
    };

    // During renderWidget(), node is detached so getUIElement() returns null
    const handle = attachSearchableCheckboxMultiSelect(null, dlNode, {
      choices: [
        { value: 'bal1', label: 'Balancer 1' },
        { value: 'bal2', label: 'Balancer 2' },
      ],
      showChips: false,
      option: lazyOption,
      sectionId: 'Main',
    });
    expect(handle).toBeTruthy();

    // Node gets mounted in DOM later -> lazyWidget becomes resolvable
    doc.body.appendChild(dlNode);
    mounted = true;

    handle!.open();
    (handle!.listElement.querySelector('[data-value="bal2"]') as any).click();
    expect(lazyWidget.getValue()).toEqual(['bal1', 'bal2']);
    expect(widgetChangeEvents.length).toBe(1);

    const itemsAfterLazy = dlNode.querySelectorAll('.item');
    expect(itemsAfterLazy.length).toBe(2);
    expect(
      itemsAfterLazy[0].querySelector('.fkp-dynlist-settings'),
    ).toBeTruthy();
    expect(
      itemsAfterLazy[1].querySelector('.fkp-dynlist-settings'),
    ).toBeTruthy();

    // Fallback when widget stays null (no setValue): diff preserves existing .item and its .fkp-dynlist-settings
    const fallbackNode = doc.createElement('div');
    fallbackNode.className = 'cbi-dynlist';
    const fbAdd = doc.createElement('div');
    fbAdd.className = 'add-item';
    const fbItem1 = makeSettingsItem('k1', 'Key 1');
    fallbackNode.appendChild(fbItem1);
    fallbackNode.appendChild(fbAdd);

    const fbHandle = attachSearchableCheckboxMultiSelect(null, fallbackNode, {
      choices: [
        { value: 'k1', label: 'Key 1' },
        { value: 'k2', label: 'Key 2' },
      ],
      showChips: false,
    });
    fbHandle!.open();
    (fbHandle!.listElement.querySelector('[data-value="k2"]') as any).click();

    const fbItems = fallbackNode.querySelectorAll('.item');
    expect(fbItems.length).toBe(2);
    // Original item node and its gear button were preserved, not wiped!
    expect(fbItems[0]).toBe(fbItem1);
    expect(fbItems[0].querySelector('.fkp-dynlist-settings')).toBeTruthy();
    // Items remain positioned before .tachyon-ms
    expect(
      fallbackNode.children.indexOf(fbItems[1]) <
        fallbackNode.children.indexOf(fbHandle!.element),
    ).toBe(true);
  });

  it('wires searchable checkbox multiselect across all targeted choice-backed DynamicList views without breaking communityListPicker', () => {
    expect(sectionSource).toContain('attachSearchableCheckboxMultiSelect');
    expect(sectionSource).toContain('attachSearchableMultiSelectToOption');
    expect(sectionSource).toContain('attachCommunityListPicker');
    expect(balancersSource).toContain('attachSearchableMultiSelectToOption');
    expect(conditionsSource).toContain('attachSearchableMultiSelectToOption');
    expect(conditionsSource).toContain('attachCommunityListPicker');
    expect(parentalSource).toContain('attachSearchableMultiSelectToOption');
    expect(localDevicesSource).toContain('attachSearchableCheckboxMultiSelect');
    expect(settingsSource).toContain('attachSearchableCheckboxMultiSelect');
    expect(settingsSource).toContain('attachSearchableMultiSelectToOption');

    // outbounds.ts server pool checklist picker uses batched rendering (120) instead of hard 200 cap
    expect(outboundsSource).toContain('attachSearchableMultiSelectToOption');
    expect(outboundsSource).toContain('BATCH_SIZE = 120');
    expect(outboundsSource).not.toContain('filtered.slice(0, 200)');
  });

  it('toggles checkbox directly without preventDefault, validates errors, and keeps .item before .tachyon-ms in showChips:false mode', () => {
    const doc = domEnv.documentMock;
    const ms = createSearchableCheckboxMultiSelect({
      choices: [
        { value: '1.1.1.1', label: 'Cloudflare' },
        { value: 'bad-dns', label: 'Invalid DNS' },
      ],
      values: [],
      validateItem: (val) => (val === 'bad-dns' ? 'Invalid server' : true),
    });
    doc.body.appendChild(ms.element);
    ms.open();

    const validCheckbox = ms.listElement.querySelector(
      '[data-value="1.1.1.1"] input[type="checkbox"]',
    ) as any;
    let prevented = false;
    validCheckbox.checked = !validCheckbox.checked;
    validCheckbox.dispatchEvent({
      type: 'click',
      bubbles: true,
      preventDefault() {
        prevented = true;
      },
      stopPropagation() {},
    });
    expect(prevented).toBe(false);
    expect(ms.getValues()).toEqual(['1.1.1.1']);
    expect(validCheckbox.checked).toBe(true);

    // Repeat click on checkbox unchecks without preventDefault
    validCheckbox.checked = !validCheckbox.checked;
    validCheckbox.dispatchEvent({
      type: 'click',
      bubbles: true,
      preventDefault() {
        prevented = true;
      },
      stopPropagation() {},
    });
    expect(prevented).toBe(false);
    expect(ms.getValues()).toEqual([]);
    expect(validCheckbox.checked).toBe(false);

    // Invalid item stays unchecked and displays validation error
    const badCheckbox = ms.listElement.querySelector(
      '[data-value="bad-dns"] input[type="checkbox"]',
    ) as any;
    badCheckbox.checked = true;
    badCheckbox.dispatchEvent({
      type: 'click',
      bubbles: true,
      preventDefault() {},
      stopPropagation() {},
    });
    expect(ms.getValues()).toEqual([]);
    expect(badCheckbox.checked).toBe(false);
    expect(
      (ms.panel.querySelector('.tachyon-ms__error') as any)?.textContent,
    ).toBe('Invalid server');

    // UIDynamicList simulation in showChips:false mode keeps .item before .tachyon-ms even when compareDocumentPosition reports misplaced order
    const dlNode = doc.createElement('div');
    dlNode.className = 'cbi-dynlist';
    dlNode.id = 'cbid.tachyon.settings.bootstrap_dns_server';
    const addItemEl = doc.createElement('div');
    addItemEl.className = 'add-item';
    dlNode.appendChild(addItemEl);
    doc.body.appendChild(dlNode);

    let vals: string[] = [];
    const widget: any = {
      node: dlNode,
      choices: { '1.1.1.1': 'Cloudflare', '8.8.8.8': 'Google' },
      options: { id: dlNode.id },
      getValue: () => vals.slice(),
      setValue: (next: string[]) => {
        vals = next.slice();
        for (const el of dlNode.querySelectorAll('.item')) {
          dlNode.removeChild(el);
        }
        for (const v of vals) {
          const item = doc.createElement('div');
          item.className = 'item';
          const hid = doc.createElement('input');
          hid.setAttribute('type', 'hidden');
          hid.value = v;
          item.appendChild(hid);
          // Simulate browser compareDocumentPosition against .tachyon-ms
          item.compareDocumentPosition = (other: any) =>
            dlNode.children.indexOf(other) < dlNode.children.indexOf(item)
              ? 2
              : 4;
          dlNode.insertBefore(item, addItemEl);
        }
      },
    };

    const handle = attachSearchableCheckboxMultiSelect(widget, dlNode, {
      choices: [
        { value: '1.1.1.1', label: 'Cloudflare' },
        { value: '8.8.8.8', label: 'Google' },
      ],
      showChips: false,
      allowCustom: true,
    })!;
    handle.open();
    const cb = handle.listElement.querySelector(
      '[data-value="1.1.1.1"] input[type="checkbox"]',
    ) as any;
    cb.click();
    expect(handle.getValues()).toEqual(['1.1.1.1']);
    expect(cb.checked).toBe(true);
    const items = dlNode.querySelectorAll('.item');
    expect(items.length).toBe(1);
    expect(
      dlNode.children.indexOf(items[0]) <
        dlNode.children.indexOf(handle.element),
    ).toBe(true);
  });

  it('extracts readable labels from DOM fragments and avoids [object DocumentFragment]', () => {
    const doc = domEnv.documentMock;
    const frag = doc.createElement('div');
    const icon = doc.createElement('img');
    const shortSpan = doc.createElement('span');
    shortSpan.className = 'hide-open';
    shortSpan.textContent = 'wg0';
    const longSpan = doc.createElement('span');
    longSpan.className = 'hide-close';
    longSpan.textContent = 'WireGuard Device: wg0';
    frag.appendChild(icon);
    frag.appendChild(shortSpan);
    frag.appendChild(longSpan);

    expect(extractChoiceLabelText(frag, 'wg0')).toBe('WireGuard Device: wg0');
    expect(extractChoiceLabelText('[object DocumentFragment]', 'wg0')).toBe(
      'wg0',
    );

    const normalized = normalizeMultiSelectChoices({
      wg0: frag as any,
      eth0: {
        toString: () => '[object DocumentFragment]',
        childNodes: [{ textContent: 'Ethernet Adapter: eth0' }],
      } as any,
    });
    expect(normalized).toEqual([
      { value: 'wg0', label: 'WireGuard Device: wg0' },
      { value: 'eth0', label: 'Ethernet Adapter: eth0' },
    ]);

    const dlNode = doc.createElement('div');
    const addItemEl = doc.createElement('div');
    addItemEl.className = 'add-item';
    dlNode.appendChild(addItemEl);
    doc.body.appendChild(dlNode);

    const widget: any = {
      node: dlNode,
      choices: { wg0: frag },
      options: { id: 'cbid.tachyon.sec1.interfaces' },
      getValue: () => [],
      setValue: () => {},
    };

    const handle = attachSearchableCheckboxMultiSelect(widget, dlNode, {
      showChips: false,
      allowCustom: true,
    })!;
    handle.open();
    const rowLabel = handle.listElement.querySelector(
      '[data-value="wg0"] .tachyon-ms__option-label',
    ) as any;
    expect(rowLabel?.textContent).toBe('WireGuard Device: wg0');

    handle.refreshChoices([{ value: 'awg0', label: frag as any }]);
    const refreshedLabel = handle.listElement.querySelector(
      '[data-value="awg0"] .tachyon-ms__option-label',
    ) as any;
    expect(refreshedLabel?.textContent).toBe('WireGuard Device: wg0');
  });

  it('keeps network interface choices as plain labels and maps section_interface IDs in section.ts', () => {
    expect(sectionSource).toContain('formatNetworkInterfaceChoiceLabel');
    expect(sectionSource).not.toContain(
      'option.value(name, renderNetworkInterfaceChoice(device))',
    );
    expect(sectionSource).toContain('InterfaceSettingsDynamicList');
    expect(sectionSource).toMatch(
      /InterfaceSettingsDynamicList[\s\S]*childItemInputValue\([\s\S]*'section_interface'/,
    );
    expect(sectionSource).toContain(
      'findChildItemForInput(section_id, settings, value)',
    );
  });

  it('persists and reloads condition members and source_inbounds via attachSearchableMultiSelectToOption (#691)', () => {
    const doc = domEnv.documentMock;
    const dlNode = doc.createElement('div');
    dlNode.className = 'cbi-dynlist';
    dlNode.id = 'cbid.tachyon.cond_comp.members';
    const addItem = doc.createElement('div');
    addItem.className = 'add-item';
    dlNode.appendChild(addItem);
    doc.body.appendChild(dlNode);

    const opt: any = {
      keylist: ['cond_a', 'cond_b', 'cond_c'],
      vallist: ['Cond A', 'Cond B', 'Cond C'],
      cbid: (sid: string) => `cbid.tachyon.${sid}.members`,
      getUIElement: () => null,
      formvalue: () => [],
      renderWidget: () => dlNode,
    };

    attachSearchableMultiSelectToOption(opt);

    // 1. Initial render with saved cfgvalue when underlying LuCI uiEl is unavailable
    opt.renderWidget('cond_comp', 0, ['cond_a']);
    const handle = opt.__tachyonMultiSelectBySection.get('cond_comp');
    expect(handle).toBeTruthy();
    expect(handle.getValues()).toEqual(['cond_a']);

    // 2. User selects a second member condition; formvalue must return both
    handle.open();
    const rowB = handle.listElement.querySelector(
      '[data-value="cond_b"]',
    ) as any;
    expect(rowB).toBeTruthy();
    rowB.click();
    expect(handle.getValues()).toEqual(['cond_a', 'cond_b']);
    expect(opt.formvalue('cond_comp')).toEqual(['cond_a', 'cond_b']);

    // 3. Verify conditions.ts has explicit write/remove for both members and source_inbounds
    expect(conditionsSource).toContain(
      "setArrayIfChanged(sectionId, 'members', arr)",
    );
    expect(conditionsSource).toContain(
      "setArrayIfChanged(sectionId, 'source_inbounds', arr)",
    );
    expect(conditionsSource).toContain(
      "uci.get(UCI_PACKAGE, sectionId, 'children')",
    );
  });

  it('clears legacy wg_* / warp_ipv* aliases and reads short AWG keys in outbounds.ts (#689)', () => {
    expect(outboundsSource).toContain(
      "uci.unset('tachyon', section_id, 'wg_local_address');",
    );
    expect(outboundsSource).toContain(
      "uci.unset('tachyon', section_id, 'wg_reserved');",
    );
    expect(outboundsSource).toContain(
      "data[k] !== undefined ? data[k] : data[k.replace(/^awg_/, '')]",
    );
    expect(outboundsSource).toContain(
      "uci.unset('tachyon', section_id, 'warp_ipv4');",
    );
    expect(outboundsSource).toContain(
      "uci.unset('tachyon', section_id, 'warp_ipv6');",
    );
    expect(outboundsSource).toContain(
      "uci.set('tachyon', section_id, 'warp_local_address', out);",
    );
  });
});
