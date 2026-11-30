import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  isModalElementActive,
  notifyModalHidden,
  registerModalCleanup,
} from '../modalLifecycle';

function installMockDom() {
  const classes = new Set<string>();
  const listeners = new Map<string, Set<() => void>>();
  const prevDoc = (globalThis as { document?: unknown }).document;
  const prevCustomEvent = (globalThis as { CustomEvent?: unknown }).CustomEvent;

  (globalThis as { CustomEvent?: unknown }).CustomEvent = class {
    type: string;
    constructor(type: string) {
      this.type = type;
    }
  };

  (globalThis as { document?: unknown }).document = {
    body: {
      classList: {
        add: (c: string) => classes.add(c),
        remove: (c: string) => classes.delete(c),
        contains: (c: string) => classes.has(c),
      },
    },
    addEventListener: (ev: string, cb: () => void) => {
      if (!listeners.has(ev)) listeners.set(ev, new Set());
      listeners.get(ev)?.add(cb);
    },
    removeEventListener: (ev: string, cb: () => void) => {
      listeners.get(ev)?.delete(cb);
    },
    dispatchEvent: (ev: { type?: string }) => {
      const type = String(ev?.type || '');
      for (const cb of listeners.get(type) || []) {
        cb();
      }
      return true;
    },
  };

  return () => {
    if (prevDoc === undefined) {
      delete (globalThis as { document?: unknown }).document;
    } else {
      (globalThis as { document?: unknown }).document = prevDoc;
    }
    if (prevCustomEvent === undefined) {
      delete (globalThis as { CustomEvent?: unknown }).CustomEvent;
    } else {
      (globalThis as { CustomEvent?: unknown }).CustomEvent = prevCustomEvent;
    }
  };
}

describe('FE-OPT-POLL-01 modalLifecycle', () => {
  let restoreDom: (() => void) | null = null;

  beforeEach(() => {
    restoreDom = installMockDom();
  });

  afterEach(() => {
    restoreDom?.();
    restoreDom = null;
  });

  it('detects inactive modal when body overlay class is removed even if node remains connected', () => {
    const fakeOverlay = {};
    const fakeEl = {
      isConnected: true,
      closest: (sel: string) => (sel === '#modal_overlay' ? fakeOverlay : null),
    } as unknown as Element;

    document.body.classList.add('modal-overlay-active');
    expect(isModalElementActive(fakeEl, true)).toBe(true);

    document.body.classList.remove('modal-overlay-active');
    expect(isModalElementActive(fakeEl, true)).toBe(false);
  });

  it('invokes cleanup once when notifyModalHidden is dispatched immediately even < 1s after opening', () => {
    document.body.classList.add('modal-overlay-active');
    const fakeEl = {
      isConnected: true,
      closest: () => ({}),
    } as unknown as Element;
    const onClose = vi.fn();
    const dispose = registerModalCleanup(fakeEl, onClose);

    document.body.classList.remove('modal-overlay-active');
    notifyModalHidden();
    notifyModalHidden();

    expect(onClose).toHaveBeenCalledTimes(1);
    dispose();
  });
});
