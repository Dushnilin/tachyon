import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { installLuciNotificationInterceptor, showToast } from '../showToast';

interface StubEl {
  tagName: string;
  className: string;
  type?: string;
  attrs: Record<string, string>;
  children: StubEl[];
  parentElement: StubEl | null;
  nextElementSibling: StubEl | null;
  listeners: Record<string, Array<(ev?: unknown) => void>>;
  _text: string;
  textContent: string;
  classList: {
    contains: (cls: string) => boolean;
    add: (cls: string) => void;
    remove: (cls: string) => void;
  };
  appendChild: (child: StubEl) => StubEl;
  removeChild: (child: StubEl) => StubEl;
  remove: () => void;
  setAttribute: (k: string, v: string) => void;
  addEventListener: (ev: string, fn: (ev?: unknown) => void) => void;
  click: () => void;
  querySelector: (selector: string) => StubEl | null;
  querySelectorAll: (selector: string) => StubEl[];
}

function makeStubEl(tag: string): StubEl {
  const classes = new Set<string>();
  const syncClass = (cls: string) => {
    classes.clear();
    for (const part of cls.split(/\s+/).filter(Boolean)) {
      classes.add(part);
    }
  };
  const el: StubEl = {
    tagName: tag.toUpperCase(),
    get className() {
      return Array.from(classes).join(' ');
    },
    set className(val: string) {
      syncClass(val);
    },
    attrs: {},
    children: [],
    parentElement: null,
    nextElementSibling: null,
    listeners: {},
    _text: '',
    get textContent(): string {
      return el._text + el.children.map((c) => c.textContent).join('');
    },
    set textContent(v: string) {
      el._text = v;
    },
    classList: {
      contains: (c) => classes.has(c),
      add: (c) => {
        classes.add(c);
      },
      remove: (c) => {
        classes.delete(c);
      },
    },
    appendChild(child) {
      if (child.parentElement) {
        child.parentElement.removeChild(child);
      }
      child.parentElement = el;
      el.children.push(child);
      return child;
    },
    removeChild(child) {
      const idx = el.children.indexOf(child);
      if (idx >= 0) {
        el.children.splice(idx, 1);
      }
      child.parentElement = null;
      return child;
    },
    remove() {
      if (el.parentElement) {
        el.parentElement.removeChild(el);
      }
    },
    setAttribute(k, v) {
      el.attrs[k] = v;
    },
    addEventListener(ev, fn) {
      (el.listeners[ev] ||= []).push(fn);
    },
    click() {
      let stopped = false;
      const ev = {
        stopPropagation: () => {
          stopped = true;
        },
      };
      for (const fn of el.listeners.click || []) {
        fn(ev);
      }
      if (!stopped && el.parentElement) {
        el.parentElement.click();
      }
    },
    querySelector(selector) {
      return el.querySelectorAll(selector)[0] ?? null;
    },
    querySelectorAll(selector) {
      const wantClass = selector.startsWith('.') ? selector.slice(1) : '';
      const out: StubEl[] = [];
      const walk = (node: StubEl) => {
        for (const c of node.children) {
          if (wantClass && c.classList.contains(wantClass)) {
            out.push(c);
          }
          walk(c);
        }
      };
      walk(el);
      return out;
    },
  };
  return el;
}

describe('showToast', () => {
  let body: StubEl;

  beforeEach(() => {
    vi.useFakeTimers();
    body = makeStubEl('body');
    const g = globalThis as unknown as Record<string, unknown>;
    g.document = {
      body,
      createElement: (tag: string) => makeStubEl(tag),
      querySelector: (sel: string) => body.querySelector(sel),
    };
    g.window = g;
    g.ui = undefined;
    g.L = undefined;
  });

  afterEach(() => {
    vi.useRealTimers();
    const g = globalThis as unknown as Record<string, unknown>;
    delete g.document;
    delete g.window;
  });

  it('renders close button that dismisses toast immediately', () => {
    showToast('Error loading widget', 'error', 0);
    const toast = body.querySelector('.toast');
    expect(toast).not.toBeNull();
    const closeBtn = toast?.querySelector('.toast-close') ?? null;
    expect(closeBtn).not.toBeNull();

    closeBtn?.click();
    vi.advanceTimersByTime(250);
    expect(body.querySelectorAll('.toast')).toHaveLength(0);
  });

  it('deduplicates active toasts with identical text and caps visible count at 4', () => {
    showToast('Same error', 'error', 5000);
    showToast('Same error', 'error', 5000);
    expect(body.querySelectorAll('.toast')).toHaveLength(1);

    showToast('Msg 2', 'info', 5000);
    showToast('Msg 3', 'info', 5000);
    showToast('Msg 4', 'info', 5000);
    showToast('Msg 5', 'info', 5000);

    const texts = body
      .querySelectorAll('.toast-text')
      .map((el) => el.textContent);
    expect(texts).toEqual(['Msg 2', 'Msg 3', 'Msg 4', 'Msg 5']);
  });

  it('auto-dismisses intercepted ui.addNotification error toasts', () => {
    const uiObj: Record<string, unknown> = {};
    (globalThis as unknown as Record<string, unknown>).ui = uiObj;
    installLuciNotificationInterceptor();

    const notify = uiObj.addNotification as (
      t: unknown,
      c: unknown,
      cls: string,
    ) => void;
    notify('Tachyon Error', 'Something failed', 'error');
    expect(body.querySelectorAll('.toast')).toHaveLength(1);

    vi.advanceTimersByTime(5000);
    expect(body.querySelectorAll('.toast')).toHaveLength(0);
  });
});
