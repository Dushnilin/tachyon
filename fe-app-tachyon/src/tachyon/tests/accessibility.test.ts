import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  _resetCommandPaletteForTests,
  closeCommandPalette,
  openCommandPalette,
} from '../commandPalette';

interface MockDocState {
  activeElement: MockEl | null;
  body: MockEl;
}

class MockEl {
  tagName: string;
  id = '';
  className = '';
  value = '';
  isConnected = false;
  parent: MockEl | null = null;
  children: MockEl[] = [];
  style: Record<string, string> = { cssText: '' };
  private attrs = new Map<string, string>();
  private listeners = new Map<string, Array<(ev: Event) => void>>();
  private docState: MockDocState;

  constructor(tag: string, docState: MockDocState) {
    this.tagName = tag.toUpperCase();
    this.docState = docState;
  }

  setAttribute(k: string, v: string) {
    const val = String(v);
    this.attrs.set(k, val);
    if (k === 'id') this.id = val;
    if (k === 'class') this.className = val;
  }

  getAttribute(k: string): string | null {
    if (k === 'id' && this.id) return this.id;
    return this.attrs.has(k) ? this.attrs.get(k)! : null;
  }

  appendChild(child: MockEl) {
    child.parent = this;
    child.markConnected(this.isConnected);
    this.children.push(child);
    return child;
  }

  replaceChildren(...nodes: MockEl[]) {
    for (const prev of this.children) {
      prev.parent = null;
      prev.markConnected(false);
    }
    this.children = [];
    for (const node of nodes) {
      this.appendChild(node);
    }
  }

  remove() {
    if (this.parent) {
      this.parent.children = this.parent.children.filter((c) => c !== this);
      this.parent = null;
    }
    this.markConnected(false);
  }

  markConnected(val: boolean) {
    this.isConnected = val;
    for (const c of this.children) {
      c.markConnected(val);
    }
  }

  focus() {
    this.docState.activeElement = this;
  }

  addEventListener(type: string, cb: (ev: Event) => void) {
    const list = this.listeners.get(type) || [];
    list.push(cb);
    this.listeners.set(type, list);
  }

  removeEventListener(type: string, cb: (ev: Event) => void) {
    const list = this.listeners.get(type) || [];
    this.listeners.set(
      type,
      list.filter((fn) => fn !== cb),
    );
  }

  dispatchEvent(ev: Event): boolean {
    const list = this.listeners.get(ev.type) || [];
    for (const cb of [...list]) {
      cb(ev);
    }
    return !ev.defaultPrevented;
  }

  private matchesSimple(sel: string): boolean {
    const s = sel.trim();
    if (s.startsWith('#')) return this.id === s.slice(1);
    if (s.startsWith('.')) {
      const cls = s.slice(1);
      return this.className.split(/\s+/).includes(cls);
    }
    if (s === '[role="option"]') return this.getAttribute('role') === 'option';
    return this.tagName.toLowerCase() === s.toLowerCase();
  }

  querySelector(sel: string): MockEl | null {
    for (const c of this.children) {
      if (c.matchesSimple(sel)) return c;
      const hit = c.querySelector(sel);
      if (hit) return hit;
    }
    return null;
  }

  querySelectorAll(sel: string): MockEl[] {
    const out: MockEl[] = [];
    for (const c of this.children) {
      if (c.matchesSimple(sel)) out.push(c);
      out.push(...c.querySelectorAll(sel));
    }
    return out;
  }
}

class MockKeyboardEvent {
  type: string;
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  cancelable: boolean;
  defaultPrevented = false;
  propagationStopped = false;

  constructor(
    type: string,
    init: {
      key?: string;
      ctrlKey?: boolean;
      metaKey?: boolean;
      shiftKey?: boolean;
      cancelable?: boolean;
    } = {},
  ) {
    this.type = type;
    this.key = init.key || '';
    this.ctrlKey = Boolean(init.ctrlKey);
    this.metaKey = Boolean(init.metaKey);
    this.shiftKey = Boolean(init.shiftKey);
    this.cancelable = Boolean(init.cancelable);
  }

  preventDefault() {
    this.defaultPrevented = true;
  }

  stopPropagation() {
    this.propagationStopped = true;
  }
}

const g = globalThis as unknown as {
  document?: Document;
  KeyboardEvent?: typeof KeyboardEvent;
};

const originalDocument = g.document;
const originalKeyboardEvent = g.KeyboardEvent;

describe('Tachyon Accessibility guards', () => {
  beforeEach(() => {
    const state = {
      activeElement: null,
      body: null as unknown as MockEl,
    } as MockDocState;
    state.body = new MockEl('body', state);
    state.body.isConnected = true;

    const docMock = {
      get activeElement() {
        return state.activeElement as unknown as Element | null;
      },
      body: state.body as unknown as HTMLElement,
      createElement: (tag: string) =>
        new MockEl(tag, state) as unknown as HTMLElement,
      createTextNode: (text: string) => {
        const el = new MockEl('#text', state);
        el.value = text;
        return el as unknown as Text;
      },
      querySelector: (sel: string) =>
        state.body.querySelector(sel) as unknown as Element | null,
      querySelectorAll: (sel: string) =>
        state.body.querySelectorAll(sel) as unknown as NodeListOf<Element>,
      getElementById: (id: string) =>
        state.body.querySelector(`#${id}`) as unknown as HTMLElement | null,
      addEventListener: () => {},
      removeEventListener: () => {},
    };

    g.document = docMock as unknown as Document;
    g.KeyboardEvent = MockKeyboardEvent as unknown as typeof KeyboardEvent;
  });

  afterEach(() => {
    _resetCommandPaletteForTests();
    g.document = originalDocument;
    g.KeyboardEvent = originalKeyboardEvent;
    vi.restoreAllMocks();
  });

  it('assigns ARIA dialog/combobox/listbox/option semantics and restores focus on Escape', () => {
    _resetCommandPaletteForTests();
    const triggerBtn = document.createElement('button');
    document.body.appendChild(triggerBtn);
    triggerBtn.focus();

    openCommandPalette({
      getNavItems: () => [
        { key: 'dashboard', labelRu: 'Дашборд', labelEn: 'Dashboard' },
      ],
    });

    const box = document.querySelector('.tachyon-cmdk-box');
    const input = document.getElementById('tachyon-cmdk-input');
    const list = document.getElementById('tachyon-cmdk-list');
    const firstOpt = list?.querySelector('[role="option"]');

    expect(box?.getAttribute('role')).toBe('dialog');
    expect(box?.getAttribute('aria-modal')).toBe('true');
    expect(input?.getAttribute('role')).toBe('combobox');
    expect(list?.getAttribute('role')).toBe('listbox');
    expect(firstOpt?.getAttribute('role')).toBe('option');
    expect(firstOpt?.getAttribute('aria-selected')).toBe('true');

    const escEv = new KeyboardEvent('keydown', {
      key: 'Escape',
      cancelable: true,
    });
    const stopSpy = vi.spyOn(escEv, 'stopPropagation');
    input?.dispatchEvent(escEv);

    expect(stopSpy).toHaveBeenCalled();
    expect(document.activeElement).toBe(triggerBtn);

    closeCommandPalette();
    triggerBtn.remove();
  });
});
