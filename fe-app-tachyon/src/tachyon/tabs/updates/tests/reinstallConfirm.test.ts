/* eslint-disable @typescript-eslint/no-explicit-any */
import { beforeEach, describe, expect, it, vi } from 'vitest';

function createDummyElement(tag: string) {
  return {
    tagName: tag.toUpperCase(),
    children: [] as any[],
    style: {} as Record<string, string>,
    textContent: '',
    listeners: {} as Record<string, (...args: any[]) => void>,
    setAttribute() {},
    getAttribute() {
      return null;
    },
    addEventListener(event: string, fn: (...args: any[]) => void) {
      this.listeners[event] = fn;
    },
    click() {
      this.listeners.click?.();
    },
    appendChild(node: any) {
      this.children.push(node);
    },
    classList: {
      add() {},
      remove() {},
    },
  };
}

globalThis.document = {
  body: {} as any,
  createElement: (tag: string) => createDummyElement(tag) as any,
  createElementNS: (_ns: string, tag: string) => createDummyElement(tag) as any,
  createTextNode: (text: string) => ({ textContent: text }) as any,
} as any;

(globalThis as any).E = (tag: string, attrs?: any, children?: any) => {
  const el = createDummyElement(tag);
  if (attrs) {
    const { style, click, ...rest } = attrs;
    Object.assign(el, rest);
    if (typeof click === 'function') {
      el.addEventListener('click', click);
    }
    if (typeof style === 'string') {
      el.style.cssText = style;
    } else if (style && typeof style === 'object') {
      Object.assign(el.style, style);
    }
  }
  if (children !== undefined) {
    el.children = Array.isArray(children) ? children : [children];
  }
  return el;
};

const mockUi = {
  showModal: vi.fn(),
  hideModal: vi.fn(),
};
(globalThis as any).ui = mockUi;
(globalThis as any)._ = (str: string) => str;

function collectButtons(node: any): any[] {
  if (!node || typeof node !== 'object') return [];
  const out: any[] = [];
  if (node.tagName === 'BUTTON') {
    out.push(node);
  }
  if (Array.isArray(node.children)) {
    for (const child of node.children) {
      out.push(...collectButtons(child));
    }
  }
  return out;
}

describe('reinstallConfirm', () => {
  beforeEach(() => {
    mockUi.showModal.mockReset();
    mockUi.hideModal.mockReset();
  });

  it('requires confirmation only for reinstall actions', async () => {
    const { shouldConfirmComponentAction } = await import(
      '../reinstallConfirm'
    );
    expect(shouldConfirmComponentAction({ action: 'reinstall' })).toBe(true);
    expect(shouldConfirmComponentAction({ action: 'install' })).toBe(false);
    expect(shouldConfirmComponentAction({ action: 'check_update' })).toBe(
      false,
    );
  });

  it('does not run onConfirm when cancelled and runs after confirming', async () => {
    const { confirmReinstallAction } = await import('../reinstallConfirm');
    const onConfirm = vi.fn();

    const reinstallAction = {
      key: 'tachyonReinstall' as const,
      text: 'Reinstall',
      icon: () => document.createElement('span') as any,
      component: 'tachyon' as const,
      action: 'reinstall' as const,
    };

    confirmReinstallAction(reinstallAction, onConfirm);
    expect(mockUi.showModal).toHaveBeenCalledTimes(1);
    const [title, body] = mockUi.showModal.mock.calls[0];
    expect(title).toBe('Reinstall Tachyon');

    const buttons = collectButtons(body);
    expect(buttons).toHaveLength(2);
    const [cancelBtn, confirmBtn] = buttons;

    cancelBtn.click();
    expect(mockUi.hideModal).toHaveBeenCalledTimes(1);
    expect(onConfirm).not.toHaveBeenCalled();

    confirmBtn.click();
    expect(mockUi.hideModal).toHaveBeenCalledTimes(2);
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it('confirms Tachyon Core reinstall before running onConfirm', async () => {
    const { confirmReinstallAction } = await import('../reinstallConfirm');
    const { getComponentActionKey } = await import(
      '../../../helpers/getComponentActionKey'
    );
    const onConfirm = vi.fn();

    expect(getComponentActionKey('tachyon-core', 'reinstall')).toBe(
      'tachyonCoreReinstall',
    );

    const reinstallAction = {
      key: 'tachyonCoreReinstall' as const,
      text: 'Reinstall',
      icon: () => document.createElement('span') as any,
      component: 'tachyon-core' as const,
      action: 'reinstall' as const,
    };

    confirmReinstallAction(reinstallAction, onConfirm);
    expect(mockUi.showModal).toHaveBeenCalledTimes(1);
    const [title, body] = mockUi.showModal.mock.calls[0];
    expect(title).toBe('Reinstall Tachyon Core');

    const buttons = collectButtons(body);
    expect(buttons).toHaveLength(2);
    const [cancelBtn, confirmBtn] = buttons;

    cancelBtn.click();
    expect(mockUi.hideModal).toHaveBeenCalledTimes(1);
    expect(onConfirm).not.toHaveBeenCalled();

    confirmBtn.click();
    expect(mockUi.hideModal).toHaveBeenCalledTimes(2);
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it('confirms warp-scanner removal before running onConfirm', async () => {
    const { confirmReinstallAction, shouldConfirmComponentAction } =
      await import('../reinstallConfirm');
    const { getComponentActionKey } = await import(
      '../../../helpers/getComponentActionKey'
    );
    const onConfirm = vi.fn();

    expect(shouldConfirmComponentAction({ action: 'remove' })).toBe(true);
    expect(getComponentActionKey('warp-scanner', 'remove')).toBe(
      'warpScannerRemove',
    );

    const removeAction = {
      key: 'warpScannerRemove' as const,
      text: 'Remove',
      icon: () => document.createElement('span') as any,
      component: 'warp-scanner' as const,
      action: 'remove' as const,
    };

    confirmReinstallAction(removeAction, onConfirm);
    expect(mockUi.showModal).toHaveBeenCalledTimes(1);
    const [title, body] = mockUi.showModal.mock.calls[0];
    expect(title).toBe('Remove WARP Scanner');

    const buttons = collectButtons(body);
    expect(buttons).toHaveLength(2);
    buttons[1].click();
    expect(mockUi.hideModal).toHaveBeenCalledTimes(1);
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });
});
