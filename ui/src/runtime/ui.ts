/* eslint-disable @typescript-eslint/no-explicit-any */
import { baseclass } from './class';
import { E, dom } from './dom';
import { uci } from './uci';

let modalEscBound = false;

function ensureModalOverlay(): HTMLElement {
  let overlay = document.getElementById('modal_overlay');
  if (!overlay) {
    overlay = E('div', { id: 'modal_overlay' }) as HTMLElement;
    document.body.appendChild(overlay);
  }
  if (!modalEscBound && typeof document !== 'undefined') {
    modalEscBound = true;
    document.addEventListener('keydown', (ev: KeyboardEvent) => {
      if (ev.key === 'Escape' && document.body.classList.contains('modal-overlay-active')) {
        const activeModal = document.querySelector('#modal_overlay .modal');
        if (activeModal && !activeModal.hasAttribute('data-no-esc')) {
          const cancelBtn = activeModal.querySelector<HTMLButtonElement>(
            '.cbi-button-reset, [data-modal-cancel="true"]',
          );
          if (cancelBtn) {
            cancelBtn.click();
          }
        }
      }
    });
  }
  return overlay;
}

function ensureNotificationContainer(): HTMLElement {
  let box = document.getElementById('tachyon-ui-notifications');
  if (!box) {
    box = E('div', {
      id: 'tachyon-ui-notifications',
      style:
        'position:fixed;top:16px;right:16px;z-index:20000;display:flex;flex-direction:column;gap:8px;max-width:420px;pointer-events:none;',
    }) as HTMLElement;
    document.body.appendChild(box);
  }
  return box;
}

function validateDatatype(datatype: string | undefined, value: string, optional: boolean): true | string {
  const s = String(value ?? '').trim();
  if (!s) {
    return optional ? true : 'Must not be empty';
  }
  if (!datatype) return true;
  const dt = datatype.trim();
  if (dt === 'uinteger') {
    return /^\d+$/.test(s) ? true : 'Must be a non-negative integer';
  }
  if (dt === 'integer') {
    return /^-?\d+$/.test(s) ? true : 'Must be an integer';
  }
  if (dt === 'port') {
    const n = Number(s);
    return /^\d+$/.test(s) && n >= 0 && n <= 65535 ? true : 'Must be a valid port (0-65535)';
  }
  if (dt === 'ipaddr' || dt === 'ip4addr' || dt === 'cidr' || dt === 'cidr4') {
    return /^[0-9a-fA-F:./]+$/.test(s) ? true : 'Must be a valid IP address';
  }
  if (dt === 'host' || dt === 'hostname') {
    return /^[a-zA-Z0-9._:\-[\]]+$/.test(s) ? true : 'Must be a valid host';
  }
  const rangeMatch = dt.match(/^range\(\s*(-?\d+)\s*,\s*(-?\d+)\s*\)$/);
  if (rangeMatch) {
    const n = Number(s);
    const min = Number(rangeMatch[1]);
    const max = Number(rangeMatch[2]);
    return Number.isFinite(n) && n >= min && n <= max
      ? true
      : `Must be between ${min} and ${max}`;
  }
  return true;
}

export const DynamicList = baseclass.extend({
  __init__(
    this: any,
    values?: string | string[] | null,
    choices?: Record<string, string> | null,
    options?: Record<string, any>,
  ) {
    this.values = Array.isArray(values)
      ? values.map((v) => String(v)).filter((v) => v.length > 0)
      : typeof values === 'string' && values.trim()
        ? [values.trim()]
        : [];
    this.choices = choices && typeof choices === 'object' ? choices : null;
    this.options = options || {};
    this.node = null;
  },

  render(this: any): HTMLElement {
    const root = E('div', {
      class: 'cbi-dynlist',
      tabindex: '0',
      id: this.options.id || null,
    });
    this.node = root;
    dom.bindClassInstance(root, this);

    const addInput = E('input', {
      type: 'text',
      class: 'cbi-input-text',
      placeholder: this.options.placeholder || '',
      disabled: this.options.readonly || this.options.disabled || false,
    }) as HTMLInputElement;

    const addBtn = E(
      'div',
      {
        class: 'btn cbi-button cbi-button-add',
        role: 'button',
        tabindex: '0',
        click: (ev: Event) => {
          ev.preventDefault();
          commitInput();
        },
      },
      '+',
    );

    const addRow = E('div', { class: 'add-item' }, [addInput, addBtn]);

    const emitChange = () => {
      root.dispatchEvent(new CustomEvent('cbi-dynlist-change', { bubbles: true }));
      root.dispatchEvent(new Event('change', { bubbles: true }));
      if (typeof this.options.onchange === 'function') {
        this.options.onchange(this.getValue());
      }
    };

    const makeItemNode = (val: string) => {
      const label = this.choices?.[val] ?? val;
      const itemEl = E(
        'div',
        {
          class: 'item',
          'data-value': val,
          tabindex: '0',
        },
        [
          E('span', {}, label),
          E(
            'button',
            {
              type: 'button',
              class: 'cbi-dynlist-remove',
              style:
                'margin-left:6px;background:none;border:none;color:inherit;cursor:pointer;opacity:0.75;padding:0 4px;',
              'aria-label': 'Remove',
              click: (ev: Event) => {
                ev.preventDefault();
                ev.stopPropagation();
                itemEl.remove();
                emitChange();
              },
            },
            '×',
          ),
        ],
      );
      return itemEl;
    };

    const commitInput = () => {
      const val = addInput.value.trim();
      if (!val) return;
      if (typeof this.options.validate === 'function') {
        const ok = this.options.validate(val);
        if (ok !== true) {
          addInput.classList.add('cbi-input-invalid');
          return;
        }
      }
      addInput.classList.remove('cbi-input-invalid');
      root.insertBefore(makeItemNode(val), addRow);
      addInput.value = '';
      emitChange();
    };

    addInput.addEventListener('keydown', (ev: KeyboardEvent) => {
      if (ev.key === 'Enter') {
        ev.preventDefault();
        commitInput();
      }
    });

    for (const v of this.values) {
      root.appendChild(makeItemNode(v));
    }
    root.appendChild(addRow);
    return root;
  },

  getValue(this: any): string[] {
    if (!this.node) return [...this.values];
    const items = Array.from(
      this.node.querySelectorAll('.item[data-value]'),
    ) as HTMLElement[];
    const out = items
      .map((el) => el.getAttribute('data-value') || '')
      .filter(Boolean);
    const pendingInput = this.node.querySelector(
      '.add-item > input[type="text"]',
    ) as HTMLInputElement | null;
    if (pendingInput && pendingInput.value.trim()) {
      out.push(pendingInput.value.trim());
    }
    return out;
  },

  setValue(this: any, vals: string | string[] | null): void {
    const arr = Array.isArray(vals)
      ? vals.map((v) => String(v)).filter(Boolean)
      : typeof vals === 'string' && vals.trim()
        ? [vals.trim()]
        : [];
    this.values = arr;
    if (!this.node) return;
    this.node.querySelectorAll('.item').forEach((el: Element) => el.remove());
    const addRow = this.node.querySelector('.add-item');
    for (const val of arr) {
      const item = E('div', { class: 'item', 'data-value': val }, [
        E('span', {}, this.choices?.[val] ?? val),
      ]);
      if (addRow) {
        this.node.insertBefore(item, addRow);
      } else {
        this.node.appendChild(item);
      }
    }
  },

  triggerValidation(this: any): boolean {
    return true;
  },
});

const tabSwitch = (tabEl: HTMLElement | string | null): void => {
  if (!tabEl) return;
  let targetLi: HTMLElement | null = null;
  if (typeof tabEl === 'string') {
    targetLi = document.querySelector<HTMLElement>(
      `.cbi-tabmenu > li[data-tab="${CSS.escape(tabEl)}"]`,
    );
  } else if (tabEl.tagName === 'LI') {
    targetLi = tabEl;
  } else if (tabEl.tagName === 'A' && tabEl.parentElement?.tagName === 'LI') {
    targetLi = tabEl.parentElement;
  } else if (tabEl.hasAttribute('data-tab')) {
    const key = tabEl.getAttribute('data-tab') || '';
    const scope = tabEl.parentElement || document;
    targetLi = scope.querySelector<HTMLElement>(
      `.cbi-tabmenu > li[data-tab="${CSS.escape(key)}"]`,
    );
  }

  if (!targetLi) return;
  const menu = targetLi.closest('.cbi-tabmenu');
  const container = menu?.parentElement;
  const tabKey = targetLi.getAttribute('data-tab') || '';
  if (!menu || !container || !tabKey) return;

  menu.querySelectorAll(':scope > li[data-tab]').forEach((li) => {
    const active = li.getAttribute('data-tab') === tabKey;
    li.classList.toggle('cbi-tab', active);
    li.classList.toggle('cbi-tab-disabled', !active);
  });

  const panes = Array.from(container.children).filter(
    (el) => el !== menu && el.hasAttribute('data-tab'),
  ) as HTMLElement[];
  for (const pane of panes) {
    const active = pane.getAttribute('data-tab') === tabKey;
    pane.setAttribute('data-tab-active', active ? 'true' : 'false');
    pane.classList.toggle('cbi-tab-disabled', !active);
    pane.style.display = active ? '' : 'none';
    if (active) {
      pane.dispatchEvent(
        new CustomEvent('cbi-tab-active', {
          bubbles: true,
          detail: { tab: tabKey },
        }),
      );
    }
  }
};

export const ui: Record<string, any> = {
  DynamicList,

  showModal(
    title: any,
    children: any,
    ...classes: string[]
  ): HTMLElement {
    const overlay = ensureModalOverlay();
    while (overlay.firstChild) {
      overlay.removeChild(overlay.firstChild);
    }
    const modal = E('div', {
      class: ['modal', 'cbi-modal', ...classes.filter(Boolean)].join(' '),
      role: 'dialog',
      'aria-modal': 'true',
    });
    if (title !== null && title !== undefined && title !== '') {
      modal.appendChild(E('h4', {}, title));
    }
    if (children !== null && children !== undefined) {
      dom.append(modal, children);
    }
    overlay.appendChild(modal);
    document.body.classList.add('modal-overlay-active');
    return modal;
  },

  hideModal(): void {
    const overlay = document.getElementById('modal_overlay');
    if (overlay) {
      while (overlay.firstChild) {
        overlay.removeChild(overlay.firstChild);
      }
    }
    document.body.classList.remove('modal-overlay-active');
  },

  addNotification(
    title: any,
    children: any,
    ...classes: string[]
  ): HTMLElement {
    const box = ensureNotificationContainer();
    const el = E(
      'div',
      {
        class: ['alert-message', ...classes.filter(Boolean)].join(' '),
        style:
          'pointer-events:auto;padding:10px 14px;border-radius:10px;background:var(--surface,#141416);color:var(--text,#f5f5f7);border:1px solid var(--border-strong,rgba(255,255,255,0.15));box-shadow:0 12px 32px rgba(0,0,0,0.45);font-size:13px;',
      },
      [
        title ? E('h4', { style: 'margin:0 0 4px 0;font-size:13px;' }, title) : null,
        children,
      ],
    );
    box.appendChild(el);
    window.setTimeout(() => {
      if (el.isConnected) el.remove();
    }, 6500);
    return el;
  },

  addTimeLimitedNotification(
    title: any,
    children: any,
    timeout = 5000,
    ...classes: string[]
  ): HTMLElement {
    const el = ui.addNotification(title, children, ...classes);
    if (typeof timeout === 'number' && timeout > 0) {
      window.setTimeout(() => {
        if (el.isConnected) el.remove();
      }, timeout);
    }
    return el;
  },

  addValidator(
    el: HTMLElement | null,
    datatype?: string,
    optional = true,
    vfunc?: (val: string) => true | string,
  ): () => boolean {
    if (!el) return () => true;
    const run = (): boolean => {
      const val = 'value' in el ? String((el as HTMLInputElement).value ?? '') : '';
      let res: true | string = validateDatatype(datatype, val, optional);
      if (res === true && typeof vfunc === 'function') {
        res = vfunc(val);
      }
      const valid = res === true;
      el.classList.toggle('cbi-input-invalid', !valid);
      const wrap = el.closest('.cbi-value');
      if (wrap) {
        wrap.classList.toggle('cbi-value-error', !valid);
        const existingErr = wrap.querySelector('.cbi-value-error-msg');
        if (!valid) {
          const msg = typeof res === 'string' ? res : 'Invalid value';
          if (existingErr) {
            existingErr.textContent = msg;
          } else {
            const field = wrap.querySelector('.cbi-value-field') || wrap;
            field.appendChild(
              E(
                'div',
                {
                  class: 'cbi-value-error-msg',
                  style: 'color:var(--danger,#ff453a);font-size:12px;margin-top:4px;',
                },
                msg,
              ),
            );
          }
        } else if (existingErr) {
          existingErr.remove();
        }
      }
      return valid;
    };
    el.addEventListener('input', run);
    el.addEventListener('blur', run);
    return run;
  },

  createHandlerFn(ctx: any, method: string | ((...args: any[]) => any), ...boundArgs: any[]) {
    return function (this: any, ev?: Event) {
      const target = (ev?.currentTarget as HTMLElement | null) || null;
      if (target) {
        target.classList.add('spinning');
        if ('disabled' in target) (target as HTMLButtonElement).disabled = true;
      }
      const fn = typeof method === 'function' ? method : ctx?.[method];
      return Promise.resolve()
        .then(() =>
          typeof fn === 'function' ? fn.apply(ctx || this, [...boundArgs, ev]) : null,
        )
        .finally(() => {
          if (target) {
            target.classList.remove('spinning');
            if ('disabled' in target) (target as HTMLButtonElement).disabled = false;
          }
        });
    };
  },

  html(str: string): Node {
    return dom.parse(str);
  },

  changes: {
    changes: {} as Record<string, any>,
    init(): Promise<void> {
      return Promise.resolve();
    },
    setIndicator(n: number): void {
      const count = Number(n) || 0;
      document.dispatchEvent(
        new CustomEvent('tachyon-uci-changes', { detail: { count } }),
      );
    },
    async apply(_unchecked?: boolean): Promise<void> {
      await uci.apply();
      ui.changes.changes = {};
      ui.changes.setIndicator(0);
    },
  },

  tabs: {
    initTabGroup(container: HTMLElement | null): void {
      if (!container) return;
      const menu = container.querySelector(':scope > .cbi-tabmenu');
      if (!menu) return;
      const items = Array.from(menu.querySelectorAll(':scope > li[data-tab]')) as HTMLElement[];
      if (items.length === 0) return;

      for (const li of items) {
        const link = li.querySelector('a') || li;
        if (!(link as any).__tachyonTabBound) {
          (link as any).__tachyonTabBound = true;
          link.addEventListener('click', (ev: Event) => {
            ev.preventDefault();
            tabSwitch(li);
          });
        }
      }

      const active =
        items.find((li) => li.classList.contains('cbi-tab')) || items[0];
      if (active) {
        tabSwitch(active);
      }
    },

    switchTab: tabSwitch,
  },
};
