/* eslint-disable @typescript-eslint/no-explicit-any */
import { E } from './dom';
import { form } from './form';
import { network } from './network';

function buildInterfaceSelectOption(isNetwork: boolean) {
  return form.AbstractValue.extend({
    __init__(this: any, ...args: any[]) {
      form.AbstractValue.prototype.__init__.apply(this, args);
      this.multiple = false;
      this.nocreate = false;
      this.noaliases = false;
      this.nobridges = false;
      this.rmempty = true;
    },

    cfgvalue(this: any, section_id: string): any {
      const raw = this.map.data.get(this.config, section_id, this.option);
      const val = raw === null || raw === undefined ? this.default : raw;
      if (this.multiple) {
        if (Array.isArray(val)) return val.map((v) => String(v)).filter(Boolean);
        return typeof val === 'string' && val.trim()
          ? val.trim().split(/\s+/)
          : [];
      }
      if (Array.isArray(val)) return val[0] || '';
      return val ?? '';
    },

    renderWidget(this: any, section_id: string, _option_index: number, cfgvalue: any): HTMLElement {
      const id = `widget.${this.cbid(section_id)}`;
      const isMulti = Boolean(this.multiple);

      if (isMulti) {
        const selected = new Set<string>(
          Array.isArray(cfgvalue)
            ? cfgvalue.map((v) => String(v)).filter(Boolean)
            : typeof cfgvalue === 'string' && cfgvalue.trim()
              ? cfgvalue.trim().split(/\s+/)
              : [],
        );
        const wrap = E('div', {
          id,
          class: 'cbi-dropdown-multi',
          style: 'display:flex;flex-wrap:wrap;gap:6px;',
        });

        const checkboxes = new Map<string, HTMLInputElement>();
        const syncList = (names: string[]) => {
          const all = Array.from(new Set([...names, ...selected])).filter(Boolean);
          wrap.textContent = '';
          checkboxes.clear();
          for (const name of all) {
            const cb = E('input', {
              type: 'checkbox',
              value: name,
              checked: selected.has(name),
              disabled: this.readonly || false,
            }) as HTMLInputElement;
            cb.addEventListener('change', (ev: Event) => {
              if (cb.checked) selected.add(name);
              else selected.delete(name);
              if (typeof this.onchange === 'function') {
                this.onchange(ev, section_id, Array.from(selected));
              }
              this.map?.checkDepends();
            });
            checkboxes.set(name, cb);
            wrap.appendChild(
              E(
                'label',
                {
                  style:
                    'display:inline-flex;align-items:center;gap:6px;padding:4px 10px;border-radius:8px;border:1px solid var(--border,rgba(255,255,255,0.1));cursor:pointer;font-size:12px;',
                },
                [cb, E('span', {}, name)],
              ),
            );
          }
        };

        syncList(Array.from(selected));
        const loader = isNetwork ? network.getNetworks() : network.getDevices();
        loader
          .then((items: any[]) => {
            syncList(items.map((it) => it.getName()).filter(Boolean));
          })
          .catch(() => null);

        this._uiElements.set(section_id, {
          node: wrap,
          getValue: () => Array.from(selected),
          setValue: (vals: any) => {
            selected.clear();
            const arr = Array.isArray(vals) ? vals : vals ? [vals] : [];
            for (const v of arr) selected.add(String(v));
            checkboxes.forEach((cb, k) => {
              cb.checked = selected.has(k);
            });
          },
          triggerValidation: () => true,
        });
        return wrap;
      }

      const currentVal = String(cfgvalue || '');
      const sel = E('select', {
        id,
        class: 'cbi-input-select',
        disabled: this.readonly || false,
      }) as HTMLSelectElement;

      const populate = (names: string[]) => {
        const all = Array.from(new Set(['', ...names, currentVal]));
        const cur = sel.value || currentVal;
        sel.textContent = '';
        for (const n of all) {
          sel.appendChild(
            E('option', { value: n, selected: n === cur }, n || '—'),
          );
        }
        sel.value = cur;
      };

      populate(currentVal ? [currentVal] : []);
      const loader = isNetwork ? network.getNetworks() : network.getDevices();
      loader
        .then((items: any[]) => {
          populate(items.map((it) => it.getName()).filter(Boolean));
        })
        .catch(() => null);

      sel.addEventListener('change', (ev: Event) => {
        if (typeof this.onchange === 'function') {
          this.onchange(ev, section_id, sel.value);
        }
        this.map?.checkDepends();
      });

      this._uiElements.set(section_id, {
        node: sel,
        getValue: () => sel.value,
        setValue: (v: any) => {
          sel.value = String(v ?? '');
        },
        triggerValidation: () => true,
      });
      return sel;
    },
  });
}

export const widgets = {
  DeviceSelect: buildInterfaceSelectOption(false),
  NetworkSelect: buildInterfaceSelectOption(true),
};
