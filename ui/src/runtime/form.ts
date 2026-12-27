/* eslint-disable @typescript-eslint/no-explicit-any */
import { baseclass } from './class';
import { E, dom } from './dom';
import { translate as _ } from './i18n';
import { uci } from './uci';
import { ui } from './ui';

function toList(val: any): string[] {
  if (Array.isArray(val)) return val.map((v) => String(v)).filter(Boolean);
  if (val === null || val === undefined || val === '') return [];
  return [String(val)];
}

function createJsonDataAdapter(initialData: Record<string, any>) {
  const store: Record<string, Record<string, any>> = {};
  if (initialData && typeof initialData === 'object') {
    for (const [k, v] of Object.entries(initialData)) {
      if (v && typeof v === 'object') {
        store[k] = {
          '.type': v['.type'] || k,
          '.name': v['.name'] || k,
          '.index': typeof v['.index'] === 'number' ? v['.index'] : 0,
          '.anonymous': Boolean(v['.anonymous']),
          ...v,
        };
      }
    }
  }
  return {
    load: () => Promise.resolve([]),
    save: () => Promise.resolve(),
    reset: () => {},
    sections: (_cfg: string, type?: string) =>
      Object.values(store).filter((s) => !type || s['.type'] === type),
    get: (_cfg: string, sid: string, opt?: string) => {
      const sec = store[sid];
      if (!sec) return null;
      return opt === undefined ? sec['.type'] : (sec[opt] ?? null);
    },
    set: (_cfg: string, sid: string, opt: string, val: any) => {
      store[sid] = store[sid] || { '.type': sid, '.name': sid, '.index': 0 };
      store[sid][opt] = val;
    },
    unset: (_cfg: string, sid: string, opt: string) => {
      if (store[sid]) delete store[sid][opt];
    },
    add: (_cfg: string, type: string, name?: string) => {
      const sid = name || `json_${Object.keys(store).length}`;
      store[sid] = { '.type': type, '.name': sid, '.index': Object.keys(store).length };
      return sid;
    },
    remove: (_cfg: string, sid: string) => {
      delete store[sid];
    },
    resolveSID: (_cfg: string, sid: string) => sid,
    move: () => true,
  };
}

function matchSingleDep(actual: any, expected: any): boolean {
  const actualArr = Array.isArray(actual)
    ? actual.map((v) => String(v))
    : actual === null || actual === undefined
      ? []
      : [String(actual)];
  const actualStr = actualArr.length > 0 ? actualArr[0] : '';

  if (expected instanceof RegExp) {
    return actualArr.some((v) => expected.test(v)) || expected.test(actualStr);
  }
  if (expected === true) {
    return actualArr.length > 0 && actualStr !== '' && actualStr !== '0' && actualStr !== 'false';
  }
  if (expected === false) {
    return actualArr.length === 0 || actualStr === '' || actualStr === '0' || actualStr === 'false';
  }
  const expStr = String(expected);
  if (expStr === '' && actualArr.length === 0) return true;
  if (actualArr.includes(expStr)) return true;
  return actualStr === expStr;
}

export const AbstractValue = baseclass.extend({
  __init__(
    this: any,
    map: any,
    section: any,
    option: string,
    title?: string,
    description?: string,
  ) {
    this.map = map;
    this.section = section;
    this.config = map.config;
    this.option = option;
    this.title = title ?? option;
    this.description = description ?? '';
    this.deps = [];
    this.keylist = [];
    this.vallist = [];
    this.rmempty = true;
    this.optional = true;
    this.default = undefined;
    this.placeholder = '';
    this.datatype = undefined;
    this.readonly = false;
    this.modalonly = null;
    this.rawhtml = false;
    this.tab = null;
    this._uiElements = new Map<string, any>();
    this._valueNodes = new Map<string, HTMLElement>();
    this._cfgValues = new Map<string, any>();
    this._lastSid = null;
  },

  cbid(this: any, section_id: string): string {
    return `cbid.${this.config}.${section_id}.${this.option}`;
  },

  value(this: any, key: any, val?: any): any {
    if (!Array.isArray(this.keylist)) this.keylist = [];
    if (!Array.isArray(this.vallist)) this.vallist = [];
    const k = String(key);
    const v = val !== undefined ? val : k;
    const idx = this.keylist.indexOf(k);
    if (idx >= 0) {
      this.vallist[idx] = v;
    } else {
      this.keylist.push(k);
      this.vallist.push(v);
    }
    return this;
  },

  depends(this: any, field: string | Record<string, any>, value?: any): any {
    if (typeof field === 'string') {
      this.deps.push({ [field]: value });
    } else if (field && typeof field === 'object') {
      this.deps.push({ ...field });
    }
    return this;
  },

  load(this: any, section_id: string): any {
    return this.map.data.get(this.config, section_id, this.option);
  },

  cfgvalue(this: any, section_id: string, set_value?: any): any {
    if (!this._cfgValues) this._cfgValues = new Map<string, any>();
    if (arguments.length >= 2) {
      this._cfgValues.set(section_id, set_value);
      return set_value;
    }
    if (this._cfgValues.has(section_id)) {
      const cached = this._cfgValues.get(section_id);
      return cached === null || cached === undefined ? this.default : cached;
    }
    const v = this.map.data.get(this.config, section_id, this.option);
    return v === null || v === undefined ? this.default : v;
  },

  formvalue(this: any, section_id: string): any {
    const uiEl = this.getUIElement(section_id);
    if (uiEl && typeof uiEl.getValue === 'function') {
      return uiEl.getValue();
    }
    return this.cfgvalue(section_id);
  },

  getUIElement(this: any, section_id: string): any {
    return this._uiElements.get(section_id) || null;
  },

  isValid(this: any, section_id: string): boolean {
    const uiEl = this.getUIElement(section_id);
    if (!uiEl) return true;
    if (typeof uiEl.isValid === 'function') return Boolean(uiEl.isValid());
    const node = uiEl.node || uiEl;
    if (node instanceof Element) {
      return !node.classList.contains('cbi-input-invalid');
    }
    return true;
  },

  triggerValidation(this: any, section_id: string): boolean {
    const uiEl = this.getUIElement(section_id);
    if (uiEl && typeof uiEl.triggerValidation === 'function') {
      return Boolean(uiEl.triggerValidation());
    }
    return true;
  },

  _resolveDepValue(this: any, section_id: string, depKey: string): any {
    const negated = depKey.startsWith('!');
    const cleanKey = negated ? depKey.slice(1) : depKey;

    let actual: any;
    if (cleanKey.includes('.')) {
      const parts = cleanKey.split('.');
      if (parts.length === 3) {
        actual = this.map.data.get(parts[0], parts[1], parts[2]);
      } else if (parts.length === 2) {
        actual = this.map.data.get(this.config, parts[0], parts[1]);
      }
    } else {
      const sibling =
        typeof this.section?.getOption === 'function'
          ? this.section.getOption(cleanKey)
          : null;
      if (sibling) {
        actual = sibling.formvalue(section_id);
        if (actual === undefined || actual === null) {
          actual = sibling.cfgvalue(section_id);
        }
      } else {
        actual = this.map.data.get(this.config, section_id, cleanKey);
      }
    }
    return { actual, negated };
  },

  checkDepends(this: any, section_id?: string): boolean {
    const sid =
      section_id ||
      this._lastSid ||
      (typeof this.section?.cfgsections === 'function'
        ? this.section.cfgsections()[0]
        : null);
    if (!this.deps || this.deps.length === 0) {
      this._updateVisibility(sid, true);
      return true;
    }
    let matched = false;
    for (const group of this.deps) {
      let groupOk = true;
      for (const [depKey, expected] of Object.entries(group)) {
        if (depKey === '!contains') continue;
        const { actual, negated } = this._resolveDepValue(sid, depKey);
        const ok = matchSingleDep(actual, expected);
        if (negated ? ok : !ok) {
          groupOk = false;
          break;
        }
      }
      if (groupOk) {
        matched = true;
        break;
      }
    }
    this._updateVisibility(sid, matched);
    return matched;
  },

  _updateVisibility(this: any, section_id: string | null, visible: boolean): void {
    if (!section_id) return;
    const row = this._valueNodes.get(section_id);
    if (!row) return;
    row.classList.toggle('hidden', !visible);
    row.style.display = visible ? '' : 'none';
    row.setAttribute('data-depends-hidden', visible ? 'false' : 'true');
  },

  isActive(this: any, section_id: string): boolean {
    return this.checkDepends(section_id);
  },

  transformChoices(this: any): Record<string, any> | null {
    if (!this.keylist || this.keylist.length === 0) return null;
    const out: Record<string, any> = {};
    for (let i = 0; i < this.keylist.length; i++) {
      out[this.keylist[i]] = this.vallist[i] ?? this.keylist[i];
    }
    return out;
  },

  write(this: any, section_id: string, formvalue: any): void {
    this.map.data.set(this.config, section_id, this.option, formvalue);
  },

  remove(this: any, section_id: string): void {
    this.map.data.unset(this.config, section_id, this.option);
  },

  validate(this: any, _section_id: string, _value: any): true | string {
    return true;
  },

  parse(this: any, section_id: string): Promise<void> {
    if (!this.isActive(section_id)) {
      return Promise.resolve();
    }
    const fval = this.formvalue(section_id);
    const cval = this.cfgvalue(section_id);

    if (typeof this.validate === 'function') {
      const checkVal = Array.isArray(fval) ? fval.join(' ') : String(fval ?? '');
      const valid = this.validate(section_id, checkVal);
      if (valid !== true && valid !== undefined) {
        const msg = typeof valid === 'string' ? valid : _('Invalid value');
        const row = this._valueNodes.get(section_id);
        if (row) {
          row.classList.add('cbi-value-error');
        }
        return Promise.reject(new Error(`${this.title || this.option}: ${msg}`));
      }
    }

    const isEmpty =
      fval === null ||
      fval === undefined ||
      fval === '' ||
      (Array.isArray(fval) && fval.length === 0);

    if (isEmpty) {
      if (this.rmempty !== false) {
        if (cval !== null && cval !== undefined && cval !== '') {
          return Promise.resolve(this.remove(section_id));
        }
        return Promise.resolve();
      }
      if (this.default !== undefined) {
        return Promise.resolve(this.write(section_id, this.default));
      }
    }

    const same =
      JSON.stringify(fval ?? null) === JSON.stringify(cval ?? null);
    if (!same) {
      return Promise.resolve(this.write(section_id, fval));
    }
    return Promise.resolve();
  },

  renderWidget(this: any, section_id: string, _option_index: number, cfgvalue: any): HTMLElement {
    const id = `widget.${this.cbid(section_id)}`;
    const input = E('input', {
      id,
      type: this.password ? 'password' : 'text',
      class: 'cbi-input-text',
      value: cfgvalue ?? '',
      placeholder: this.placeholder || '',
      readonly: this.readonly || false,
    }) as HTMLInputElement;

    const uiEl = {
      node: input,
      getValue: () => input.value,
      setValue: (v: any) => {
        input.value = v ?? '';
      },
      triggerValidation: () => true,
    };
    this._uiElements.set(section_id, uiEl);
    dom.bindClassInstance(input, uiEl);

    const onChange = (ev: Event) => {
      if (typeof this.onchange === 'function') {
        this.onchange(ev, section_id, uiEl.getValue());
      }
      this.map?.checkDepends();
    };
    input.addEventListener('input', onChange);
    input.addEventListener('change', onChange);
    return input;
  },

  async render(this: any, option_index: number, section_id: string, in_table = false): Promise<HTMLElement> {
    this._lastSid = section_id;
    const cfgval = this.cfgvalue(section_id);
    const widget = await Promise.resolve(this.renderWidget(section_id, option_index, cfgval));

    if (in_table) {
      const td = E(
        'td',
        {
          class: 'td cbi-value-field',
          'data-name': this.option,
          'data-field': this.cbid(section_id),
        },
        widget,
      );
      this._valueNodes.set(section_id, td);
      return td;
    }

    const fieldId = this.cbid(section_id);
    const hasHtml =
      typeof this.description === 'string' &&
      /<[a-z!/][\s\S]*>/i.test(this.description);
    const descrNode = this.description
      ? E('div', { class: 'cbi-value-description' }, [
          hasHtml ? dom.parse(this.description) : this.description,
        ])
      : null;

    const row = E(
      'div',
      {
        class: 'cbi-value',
        id: `cbi-${this.config}-${section_id}-${this.option}`,
        'data-field': fieldId,
        'data-name': this.option,
        'data-widget': this.__widgetType || 'CBI.AbstractValue',
      },
      [
        this.title
          ? E(
              'label',
              { class: 'cbi-value-title', for: `widget.${fieldId}` },
              this.title,
            )
          : null,
        E('div', { class: 'cbi-value-field' }, [widget, descrNode]),
      ],
    );
    this._valueNodes.set(section_id, row);
    dom.bindClassInstance(row, this);
    return row;
  },
});

export const Value = AbstractValue.extend({
  __widgetType: 'CBI.Value',
  renderWidget(this: any, section_id: string, _option_index: number, cfgvalue: any): HTMLElement {
    const id = `widget.${this.cbid(section_id)}`;
    const hasChoices = Array.isArray(this.keylist) && this.keylist.length > 0;
    const listId = hasChoices ? `${id}.datalist` : null;

    const input = E('input', {
      id,
      name: this.cbid(section_id),
      type: this.password ? 'password' : 'text',
      class: 'cbi-input-text',
      value: cfgvalue ?? '',
      placeholder: this.placeholder || '',
      readonly: this.readonly || false,
      list: listId,
    }) as HTMLInputElement;

    const validator = ui.addValidator(
      input,
      this.datatype,
      this.optional !== false && this.rmempty !== false,
      typeof this.validate === 'function'
        ? (v: string) => this.validate(section_id, v)
        : undefined,
    );

    const uiEl = {
      node: input,
      getValue: () => input.value,
      setValue: (v: any) => {
        input.value = v ?? '';
      },
      triggerValidation: validator,
    };
    this._uiElements.set(section_id, uiEl);
    dom.bindClassInstance(input, uiEl);

    const handleChange = (ev: Event) => {
      if (typeof this.onchange === 'function') {
        this.onchange(ev, section_id, input.value);
      }
      this.map?.checkDepends();
    };
    input.addEventListener('input', handleChange);
    input.addEventListener('change', handleChange);

    if (hasChoices && listId) {
      const datalist = E(
        'datalist',
        { id: listId },
        this.keylist.map((k: string, idx: number) =>
          E('option', { value: k }, String(this.vallist[idx] ?? k)),
        ),
      );
      const wrap = E('div', { style: 'display:contents' }, [input, datalist]);
      dom.bindClassInstance(wrap, uiEl);
      return wrap;
    }
    return input;
  },
});

export const TextValue = AbstractValue.extend({
  __widgetType: 'CBI.TextValue',
  renderWidget(this: any, section_id: string, _option_index: number, cfgvalue: any): HTMLElement {
    const id = `widget.${this.cbid(section_id)}`;
    const ta = E('textarea', {
      id,
      name: this.cbid(section_id),
      class: 'cbi-input-textarea',
      rows: this.rows || 5,
      cols: this.cols || null,
      placeholder: this.placeholder || '',
      readonly: this.readonly || false,
      wrap: this.wrap || null,
    }) as HTMLTextAreaElement;
    ta.value = cfgvalue ?? '';

    const uiEl = {
      node: ta,
      getValue: () => ta.value,
      setValue: (v: any) => {
        ta.value = v ?? '';
      },
      triggerValidation: () => true,
    };
    this._uiElements.set(section_id, uiEl);
    dom.bindClassInstance(ta, uiEl);

    const handleChange = (ev: Event) => {
      if (typeof this.onchange === 'function') {
        this.onchange(ev, section_id, ta.value);
      }
      this.map?.checkDepends();
    };
    ta.addEventListener('input', handleChange);
    ta.addEventListener('change', handleChange);
    return ta;
  },
});

export const Flag = AbstractValue.extend({
  __widgetType: 'CBI.Flag',
  __init__(this: any, ...args: any[]) {
    AbstractValue.prototype.__init__.apply(this, args);
    this.enabled = '1';
    this.disabled = '0';
    this.default = '0';
    this.rmempty = false;
  },

  cfgvalue(this: any, section_id: string): string {
    const raw = this.map.data.get(this.config, section_id, this.option);
    if (raw === null || raw === undefined || raw === '') {
      return String(this.default ?? this.disabled);
    }
    if (raw === true || raw === 1 || String(raw) === String(this.enabled)) {
      return String(this.enabled);
    }
    return String(this.disabled);
  },

  renderWidget(this: any, section_id: string, _option_index: number, cfgvalue: any): HTMLElement {
    const id = `widget.${this.cbid(section_id)}`;
    const checked =
      cfgvalue === true ||
      cfgvalue === 1 ||
      String(cfgvalue) === String(this.enabled);

    const cb = E('input', {
      id,
      name: this.cbid(section_id),
      type: 'checkbox',
      value: String(this.enabled),
      checked,
      disabled: this.readonly || false,
    }) as HTMLInputElement;

    const wrap = E('div', { class: 'cbi-checkbox' }, [
      cb,
      E('label', { for: id }, ''),
    ]);

    const uiEl = {
      node: cb,
      getValue: () => (cb.checked ? String(this.enabled) : String(this.disabled)),
      setValue: (v: any) => {
        cb.checked =
          v === true || v === 1 || String(v) === String(this.enabled);
      },
      triggerValidation: () => true,
    };
    this._uiElements.set(section_id, uiEl);
    dom.bindClassInstance(wrap, uiEl);
    dom.bindClassInstance(cb, uiEl);

    cb.addEventListener('change', (ev: Event) => {
      if (typeof this.onchange === 'function') {
        this.onchange(ev, section_id, uiEl.getValue());
      }
      this.map?.checkDepends();
    });
    return wrap;
  },
});

export const ListValue = AbstractValue.extend({
  __widgetType: 'CBI.ListValue',
  renderWidget(this: any, section_id: string, _option_index: number, cfgvalue: any): HTMLElement {
    const id = `widget.${this.cbid(section_id)}`;
    const currentVal =
      cfgvalue !== null && cfgvalue !== undefined
        ? String(cfgvalue)
        : this.default !== undefined
          ? String(this.default)
          : '';

    const sel = E('select', {
      id,
      name: this.cbid(section_id),
      class: 'cbi-input-select',
      disabled: this.readonly || false,
    }) as HTMLSelectElement;

    const keys = Array.isArray(this.keylist) ? this.keylist : [];
    const vals = Array.isArray(this.vallist) ? this.vallist : [];
    let hasCurrent = false;
    for (let i = 0; i < keys.length; i++) {
      const k = String(keys[i]);
      const v = String(vals[i] ?? k);
      if (k === currentVal) hasCurrent = true;
      sel.appendChild(
        E('option', { value: k, selected: k === currentVal }, v),
      );
    }
    if (currentVal && !hasCurrent) {
      sel.appendChild(E('option', { value: currentVal, selected: true }, currentVal));
    }
    sel.value = currentVal;

    const uiEl = {
      node: sel,
      getValue: () => sel.value,
      setValue: (v: any) => {
        sel.value = v ?? '';
      },
      clearChoices: () => {
        while (sel.firstChild) sel.removeChild(sel.firstChild);
      },
      addChoices: (newKeys: any, newLabels?: Record<string, any> | null) => {
        const list = Array.isArray(newKeys)
          ? newKeys.map((k: any) => [String(k), String(newLabels?.[k] ?? k)])
          : newKeys && typeof newKeys === 'object'
            ? Object.entries(newKeys).map(([k, v]) => [String(k), String(v ?? k)])
            : [];
        for (const [k, label] of list) {
          sel.appendChild(E('option', { value: k }, label));
        }
      },
      triggerValidation: () => true,
    };
    this._uiElements.set(section_id, uiEl);
    dom.bindClassInstance(sel, uiEl);

    sel.addEventListener('change', (ev: Event) => {
      if (typeof this.onchange === 'function') {
        this.onchange(ev, section_id, sel.value);
      }
      this.map?.checkDepends();
    });
    return sel;
  },
});

export const DynamicListOption = AbstractValue.extend({
  __widgetType: 'CBI.DynamicList',
  cfgvalue(this: any, section_id: string): string[] {
    const raw = this.map.data.get(this.config, section_id, this.option);
    if (raw === null || raw === undefined) {
      return toList(this.default);
    }
    return toList(raw);
  },

  renderWidget(this: any, section_id: string, _option_index: number, cfgvalue: any): HTMLElement {
    const choices = this.transformChoices();
    const widget = new ui.DynamicList(toList(cfgvalue), choices, {
      id: `widget.${this.cbid(section_id)}`,
      placeholder: this.placeholder || '',
      readonly: this.readonly || false,
      validate:
        typeof this.validate === 'function'
          ? (val: string) => this.validate(section_id, val)
          : undefined,
      onchange: (vals: string[]) => {
        if (typeof this.onchange === 'function') {
          this.onchange(new Event('change'), section_id, vals);
        }
        this.map?.checkDepends();
      },
    });
    const node = widget.render();
    this._uiElements.set(section_id, widget);
    return node;
  },
});

export const MultiValue = AbstractValue.extend({
  __widgetType: 'CBI.MultiValue',
  cfgvalue(this: any, section_id: string): string[] {
    const raw = this.map.data.get(this.config, section_id, this.option);
    if (raw === null || raw === undefined) return toList(this.default);
    if (Array.isArray(raw)) return raw.map((v) => String(v)).filter(Boolean);
    return String(raw)
      .split(/\s+/)
      .map((v) => v.trim())
      .filter(Boolean);
  },

  renderWidget(this: any, section_id: string, _option_index: number, cfgvalue: any): HTMLElement {
    const selected = new Set(toList(cfgvalue));
    const root = E('div', {
      id: `widget.${this.cbid(section_id)}`,
      class: 'cbi-multivalue',
      style: 'display:flex;flex-wrap:wrap;gap:6px;',
    });

    const checkboxes: HTMLInputElement[] = [];
    const keys = Array.isArray(this.keylist) ? this.keylist : [];
    const vals = Array.isArray(this.vallist) ? this.vallist : [];
    for (let i = 0; i < keys.length; i++) {
      const k = String(keys[i]);
      const label = String(vals[i] ?? k);
      const cb = E('input', {
        type: 'checkbox',
        value: k,
        checked: selected.has(k),
        disabled: this.readonly || false,
      }) as HTMLInputElement;
      checkboxes.push(cb);
      cb.addEventListener('change', (ev: Event) => {
        if (typeof this.onchange === 'function') {
          this.onchange(ev, section_id, uiEl.getValue());
        }
        this.map?.checkDepends();
      });
      root.appendChild(
        E(
          'label',
          {
            style:
              'display:inline-flex;align-items:center;gap:6px;padding:4px 10px;border-radius:8px;border:1px solid var(--border,rgba(255,255,255,0.1));cursor:pointer;font-size:12px;',
          },
          [cb, E('span', {}, label)],
        ),
      );
    }

    const uiEl = {
      node: root,
      getValue: () => checkboxes.filter((c) => c.checked).map((c) => c.value),
      setValue: (vals: any) => {
        const set = new Set(toList(vals));
        for (const cb of checkboxes) cb.checked = set.has(cb.value);
      },
      triggerValidation: () => true,
    };
    this._uiElements.set(section_id, uiEl);
    dom.bindClassInstance(root, uiEl);
    return root;
  },
});

export const DummyValue = AbstractValue.extend({
  __widgetType: 'CBI.DummyValue',
  renderWidget(this: any, section_id: string, _option_index: number, cfgvalue: any): HTMLElement {
    const id = `widget.${this.cbid(section_id)}`;
    const content =
      cfgvalue !== null && cfgvalue !== undefined
        ? this.rawhtml && typeof cfgvalue === 'string'
          ? dom.parse(cfgvalue)
          : cfgvalue
        : '';
    const el = E('div', { id, class: 'cbi-value-dummy' }, content);
    const dummyUiEl = {
      node: el,
      getValue: () => cfgvalue,
      setValue: () => {},
      triggerValidation: () => true,
    };
    this._uiElements.set(section_id, dummyUiEl);
    dom.bindClassInstance(el, dummyUiEl);
    return el;
  },

  parse(): Promise<void> {
    return Promise.resolve();
  },
});

export const Button = AbstractValue.extend({
  __widgetType: 'CBI.Button',
  renderWidget(this: any, section_id: string): HTMLElement {
    const id = `widget.${this.cbid(section_id)}`;
    const styleCls = this.inputstyle ? `cbi-button-${this.inputstyle}` : 'cbi-button-action';
    const btn = E(
      'button',
      {
        id,
        type: 'button',
        class: `btn cbi-button ${styleCls}`,
        disabled: this.readonly || false,
        click: (ev: Event) => {
          ev.preventDefault();
          if (typeof this.onclick === 'function') {
            this.onclick(ev, section_id);
          }
        },
      },
      this.inputtitle || this.title || _('Action'),
    );
    const btnUiEl = {
      node: btn,
      getValue: () => null,
      setValue: () => {},
      triggerValidation: () => true,
    };
    this._uiElements.set(section_id, btnUiEl);
    dom.bindClassInstance(btn, btnUiEl);
    return btn;
  },

  parse(): Promise<void> {
    return Promise.resolve();
  },
});

export const AbstractSection = baseclass.extend({
  __init__(
    this: any,
    map: any,
    sectiontype: string,
    title?: string,
    description?: string,
  ) {
    this.map = map;
    this.config = map.config;
    this.sectiontype = sectiontype;
    this.title = title ?? '';
    this.description = description ?? '';
    this.children = [];
    this.tabs = [];
    this.tab_names = [];
    this.anonymous = false;
    this.addremove = false;
    this.sortable = false;
    this.node = null;
  },

  tab(this: any, name: string, title?: string, description?: string): any {
    const existing = this.tabs.find((t: any) => t.name === name);
    if (existing) {
      if (title !== undefined) existing.title = title;
      if (description !== undefined) existing.description = description;
      return existing;
    }
    const entry = {
      name,
      title: title || name,
      description: description || '',
      children: [] as any[],
    };
    this.tabs.push(entry);
    this.tab_names.push(name);
    return entry;
  },

  taboption(
    this: any,
    tabName: string,
    OptionClass: any,
    name: string,
    title?: string,
    description?: string,
  ): any {
    let tabEntry = this.tabs.find((t: any) => t.name === tabName);
    if (!tabEntry) {
      tabEntry = this.tab(tabName, tabName);
    }
    const opt = new OptionClass(this.map, this, name, title, description);
    opt.tab = tabName;
    tabEntry.children.push(opt);
    this.children.push(opt);
    return opt;
  },

  option(
    this: any,
    OptionClass: any,
    name: string,
    title?: string,
    description?: string,
  ): any {
    const opt = new OptionClass(this.map, this, name, title, description);
    this.children.push(opt);
    return opt;
  },

  getOption(this: any, name: string): any {
    return this.children.find((c: any) => c && c.option === name) || null;
  },

  cfgsections(this: any): string[] {
    return this.map.data
      .sections(this.config, this.sectiontype)
      .map((s: any) => s['.name']);
  },

  cfgvalue(this: any, section_id: string, option: string): any {
    return this.map.data.get(this.config, section_id, option);
  },

  formvalue(this: any, section_id: string, option: string): any {
    const opt = this.getOption(option);
    return opt ? opt.formvalue(section_id) : null;
  },

  load(): Promise<void> {
    return Promise.resolve();
  },

  checkDepends(this: any): void {
    const sids = this.cfgsections();
    for (const sid of sids) {
      for (const opt of this.children) {
        if (opt && typeof opt.checkDepends === 'function') {
          opt.checkDepends(sid);
        }
      }
    }
  },

  async parse(this: any): Promise<void> {
    const sids = this.cfgsections();
    for (const sid of sids) {
      for (const opt of this.children) {
        if (opt && typeof opt.parse === 'function') {
          await opt.parse(sid);
        }
      }
    }
  },

  async renderOptionsForSection(this: any, section_id: string, forModal = false): Promise<HTMLElement> {
    const visibleOpts = this.children.filter((o: any) =>
      forModal ? o.modalonly !== false : o.modalonly !== true,
    );

    const node = E('div', {
      class:
        this.tabs.length > 0
          ? 'cbi-section-node cbi-section-node-tabbed'
          : 'cbi-section-node',
      'data-section-id': section_id,
    });

    if (this.tabs.length > 0) {
      const activeTabs = this.tabs.filter((t: any) =>
        t.children.some((o: any) =>
          forModal ? o.modalonly !== false : o.modalonly !== true,
        ),
      );
      if (activeTabs.length > 0) {
        const menu = E(
          'ul',
          { class: 'cbi-tabmenu' },
          activeTabs.map((t: any, idx: number) =>
            E(
              'li',
              {
                class: idx === 0 ? 'cbi-tab' : 'cbi-tab-disabled',
                'data-tab': t.name,
              },
              [E('a', { href: '#' }, t.title)],
            ),
          ),
        );
        node.appendChild(menu);

        const tabContainer = E('div', { class: 'cbi-tabcontainer' });
        for (let idx = 0; idx < activeTabs.length; idx++) {
          const t = activeTabs[idx];
          const pane = E('div', {
            class: idx === 0 ? '' : 'cbi-tab-disabled',
            'data-tab': t.name,
            'data-tab-title': t.title,
            'data-tab-active': idx === 0 ? 'true' : 'false',
            style: idx === 0 ? '' : 'display: none;',
          });
          if (t.description) {
            pane.appendChild(
              E('div', { class: 'cbi-tab-descr' }, t.description),
            );
          }
          for (let optIdx = 0; optIdx < t.children.length; optIdx++) {
            const opt = t.children[optIdx];
            if (forModal ? opt.modalonly === false : opt.modalonly === true) {
              continue;
            }
            const optNode = await Promise.resolve(opt.render(optIdx, section_id, false));
            if (optNode) pane.appendChild(optNode);
          }
          tabContainer.appendChild(pane);
        }
        node.appendChild(tabContainer);

        ui.tabs.initTabGroup(node);
        return node;
      }
    }

    for (let optIdx = 0; optIdx < visibleOpts.length; optIdx++) {
      const opt = visibleOpts[optIdx];
      const optNode = await Promise.resolve(opt.render(optIdx, section_id, false));
      if (optNode) node.appendChild(optNode);
    }
    return node;
  },

  async render(this: any): Promise<HTMLElement> {
    const el = E('div', {
      class: 'cbi-section',
      id: `cbi-${this.config}-${this.sectiontype}`,
      'data-section-type': this.sectiontype,
    });
    this.node = el;
    dom.bindClassInstance(el, this);

    if (this.title && !this.map?.tabbed) {
      el.appendChild(E('h3', {}, this.title));
    }
    if (this.description && !this.map?.tabbed) {
      el.appendChild(E('div', { class: 'cbi-section-descr' }, this.description));
    }

    const sids = this.cfgsections();
    for (const sid of sids) {
      const secNode = await this.renderOptionsForSection(sid, false);
      el.appendChild(secNode);
    }
    return el;
  },
});

export const TypedSection = AbstractSection.extend({});

export const NamedSection = AbstractSection.extend({
  __init__(
    this: any,
    map: any,
    section: string,
    sectiontype: string,
    title?: string,
    description?: string,
  ) {
    AbstractSection.prototype.__init__.call(
      this,
      map,
      sectiontype,
      title,
      description,
    );
    this.section = section;
  },

  cfgsections(this: any): string[] {
    return [this.section];
  },
});

export const TableSection = AbstractSection.extend({
  renderRowActions(this: any, sid: string): HTMLElement {
    return E('td', { class: 'td cbi-section-actions' }, [
      E('div', {}, [
        E(
          'button',
          {
            type: 'button',
            class: 'btn cbi-button cbi-button-edit',
            click: (ev: Event) => {
              ev.preventDefault();
              if (typeof this.renderMoreOptionsModal === 'function') {
                this.renderMoreOptionsModal(sid);
              }
            },
          },
          _('Edit'),
        ),
        this.addremove
          ? E(
              'button',
              {
                type: 'button',
                class: 'btn cbi-button cbi-button-remove',
                click: (ev: Event) => {
                  ev.preventDefault();
                  if (typeof this.handleRemove === 'function') {
                    this.handleRemove(sid);
                  }
                },
              },
              _('Delete'),
            )
          : null,
      ]),
    ]);
  },
});

export const GridSection = TableSection.extend({
  __init__(this: any, ...args: any[]) {
    AbstractSection.prototype.__init__.apply(this, args);
    this.addremove = true;
    this.anonymous = false;
    this._activeModalMap = null;
    this._previousModalMap = null;
    this.addedSection = null;
  },

  getActiveModalMap(this: any): HTMLElement | null {
    return this._activeModalMap || null;
  },

  getPreviousModalMap(this: any): HTMLElement | null {
    return this._previousModalMap || null;
  },

  handleAdd(this: any, _ev?: Event, name?: string): Promise<any> {
    const sid = this.map.data.add(
      this.config,
      this.sectiontype,
      this.anonymous ? undefined : name,
    );
    this.addedSection = sid;
    this.map.addedSection = sid;
    return Promise.resolve(this.renderMoreOptionsModal(sid));
  },

  handleRemove(this: any, section_id: string): Promise<void> {
    this.map.data.remove(this.config, section_id);
    if (typeof this._refreshStudioDeck === 'function') {
      this._refreshStudioDeck();
    }
    return Promise.resolve();
  },

  renderSectionAdd(this: any): HTMLElement {
    const nameInput = !this.anonymous
      ? (E('input', {
          type: 'text',
          class: 'cbi-section-create-name',
          placeholder: _('New section name'),
        }) as HTMLInputElement)
      : null;

    const addBtn = E(
      'button',
      {
        type: 'button',
        class: 'btn cbi-button cbi-button-add',
        click: (ev: Event) => {
          ev.preventDefault();
          const name = nameInput ? nameInput.value.trim() : undefined;
          this.handleAdd(ev, name);
        },
      },
      this.addbtntitle || _('Add'),
    );

    return E('div', { class: 'cbi-section-create' }, [nameInput, addBtn]);
  },

  renderRowActions(this: any, sid: string): HTMLElement {
    return E('td', { class: 'td cbi-section-actions' }, [
      E('div', {}, [
        E(
          'button',
          {
            type: 'button',
            class: 'btn cbi-button cbi-button-edit',
            click: (ev: Event) => {
              ev.preventDefault();
              this.renderMoreOptionsModal(sid);
            },
          },
          _('Edit'),
        ),
        this.addremove
          ? E(
              'button',
              {
                type: 'button',
                class: 'btn cbi-button cbi-button-remove',
                click: (ev: Event) => {
                  ev.preventDefault();
                  this.handleRemove(sid);
                },
              },
              _('Delete'),
            )
          : null,
      ]),
    ]);
  },

  async render(this: any): Promise<HTMLElement> {
    const el = E('div', {
      class: 'cbi-section cbi-tblsection',
      id: `cbi-${this.config}-${this.sectiontype}`,
      'data-section-type': this.sectiontype,
    });
    this.node = el;
    dom.bindClassInstance(el, this);

    if (this.title && !this.map?.tabbed) {
      el.appendChild(E('h3', {}, this.title));
    }
    if (this.description && !this.map?.tabbed) {
      el.appendChild(E('div', { class: 'cbi-section-descr' }, this.description));
    }

    const tableCols = this.children.filter((o: any) => o.modalonly !== true);
    const sids = this.cfgsections();

    const rows: HTMLElement[] = [];
    for (const sid of sids) {
      const cells: HTMLElement[] = [];
      for (let idx = 0; idx < tableCols.length; idx++) {
        const cell = await Promise.resolve(tableCols[idx].render(idx, sid, true));
        if (cell) cells.push(cell);
      }
      const actions = await Promise.resolve(this.renderRowActions(sid));
      if (actions) cells.push(actions);
      rows.push(E('tr', { class: 'tr cbi-section-table-row', 'data-sid': sid }, cells));
    }

    const table = E('table', { class: 'table cbi-section-table' }, [
      E('tr', { class: 'tr table-titles' }, [
        ...tableCols.map((o: any) => E('th', { class: 'th' }, o.title || o.option)),
        E('th', { class: 'th cbi-section-actions' }, ''),
      ]),
      ...rows,
    ]);

    el.appendChild(table);
    if (this.addremove) {
      el.appendChild(this.renderSectionAdd());
    }
    return el;
  },

  async renderMoreOptionsModal(this: any, section_id: string): Promise<HTMLElement> {
    const modalMap = new MapCtor(this.config);
    modalMap.data = this.map.data;
    modalMap.parentSection = this;
    if (this.addedSection === section_id) {
      modalMap.addedSection = section_id;
    }

    const modalSection = modalMap.section(
      NamedSection,
      section_id,
      this.sectiontype,
    );
    modalMap.section = section_id;
    modalSection.tabs = [];
    modalSection.tab_names = [];
    modalSection.children = [];

    for (const t of this.tabs) {
      modalSection.tab(t.name, t.title, t.description);
    }

    for (const origOpt of this.children) {
      if (!origOpt || origOpt.modalonly === false) continue;
      const clonedOpt = Object.create(origOpt);
      clonedOpt.map = modalMap;
      clonedOpt.section = modalSection;
      clonedOpt._uiElements = new Map();
      clonedOpt._valueNodes = new Map();
      clonedOpt._cfgValues = new Map();
      clonedOpt._lastSid = section_id;
      modalSection.children.push(clonedOpt);
      if (clonedOpt.tab) {
        const tabEntry = modalSection.tabs.find((t: any) => t.name === clonedOpt.tab);
        if (tabEntry) {
          tabEntry.children.push(clonedOpt);
        }
      }
    }

    const modalContent = E('div', {
      class: 'cbi-map',
      id: `cbi-modal-${this.config}-${section_id}`,
      'data-map': this.config,
    });
    modalMap.rootNode = modalContent;
    dom.bindClassInstance(modalContent, modalMap);

    const renderedModalOpts = await modalSection.renderOptionsForSection(section_id, true);
    modalContent.appendChild(renderedModalOpts);
    modalMap.checkDepends();

    const titleText =
      typeof this.modaltitle === 'function'
        ? this.modaltitle(section_id)
        : this.modaltitle || this.title || section_id;

    const cancelBtn = E(
      'button',
      {
        type: 'button',
        class: 'btn cbi-button cbi-button-reset',
        'data-modal-cancel': 'true',
        click: (ev: Event) => {
          ev.preventDefault();
          this.handleModalCancel(modalMap, ev);
        },
      },
      _('Dismiss'),
    );

    const saveBtn = E(
      'button',
      {
        type: 'button',
        class: 'btn cbi-button cbi-button-positive important',
        click: (ev: Event) => {
          ev.preventDefault();
          this.handleModalSave(modalMap, ev);
        },
      },
      _('Save'),
    );

    const footer = E('div', { class: 'right button-row' }, [cancelBtn, saveBtn]);

    this._previousModalMap = this._activeModalMap;
    this._activeModalMap = modalContent;

    ui.showModal(titleText, [modalContent, footer]);
    return modalContent;
  },

  handleModalSave(this: any, modalMap: any, _ev?: Event): Promise<boolean> {
    const targetMap =
      modalMap ||
      (this._activeModalMap ? dom.findClassInstance(this._activeModalMap) : null);
    if (!targetMap) {
      ui.hideModal();
      return Promise.resolve(true);
    }
    return Promise.resolve(targetMap.parse()).then(() => {
      this._activeModalMap = this._previousModalMap || null;
      this._previousModalMap = null;
      this.addedSection = null;
      if (this.map) this.map.addedSection = null;
      ui.hideModal();
      return true;
    });
  },

  handleModalCancel(this: any, modalMap?: any, _ev?: Event): Promise<boolean> {
    const targetMap =
      modalMap ||
      (this._activeModalMap ? dom.findClassInstance(this._activeModalMap) : null);
    const addedSid = targetMap?.addedSection || this.addedSection;
    if (addedSid && this.map?.data?.state?.creates?.[this.config]?.[addedSid]) {
      this.map.data.remove(this.config, addedSid);
    }
    this._activeModalMap = this._previousModalMap || null;
    this._previousModalMap = null;
    this.addedSection = null;
    if (this.map) this.map.addedSection = null;
    ui.hideModal();
    return Promise.resolve(false);
  },
});

const MapCtor = baseclass.extend({
  __init__(this: any, config: string, title?: string, description?: string) {
    this.config = config;
    this.title = title ?? '';
    this.description = description ?? '';
    this.children = [];
    this.tabbed = false;
    this.data = uci;
    this.rootNode = null;
  },

  section(this: any, SectionClass: any, ...args: any[]): any {
    const sec = new SectionClass(this, ...args);
    this.children.push(sec);
    return sec;
  },

  load(this: any): Promise<any> {
    return Promise.resolve(this.data.load(this.config)).then(() =>
      Promise.all(
        this.children.map((s: any) =>
          typeof s.load === 'function' ? s.load() : Promise.resolve(),
        ),
      ),
    );
  },

  findElement(this: any, attr: string, value: string): HTMLElement | null {
    const sel = `[${attr}="${CSS.escape(String(value))}"]`;
    return (
      this.rootNode?.querySelector(sel) ||
      document.querySelector(sel) ||
      null
    );
  },

  findElements(this: any, attr: string, value: string): Element[] {
    const sel = `[${attr}="${CSS.escape(String(value))}"]`;
    const scope = this.rootNode || document;
    return Array.from(scope.querySelectorAll(sel));
  },

  checkDepends(this: any): void {
    for (const sec of this.children) {
      if (sec && typeof sec.checkDepends === 'function') {
        sec.checkDepends();
      }
    }
  },

  async parse(this: any): Promise<void> {
    for (const sec of this.children) {
      if (sec && typeof sec.parse === 'function') {
        await sec.parse();
      }
    }
  },

  async save(this: any, cb?: () => any, _silent?: boolean): Promise<void> {
    await this.parse();
    await this.data.save();
    if (typeof cb === 'function') {
      await cb();
    }
  },

  async reset(this: any): Promise<HTMLElement> {
    if (typeof this.data.reset === 'function') {
      this.data.reset();
    }
    await this.load();
    return this.renderContents();
  },

  async renderContents(this: any): Promise<HTMLElement> {
    const root =
      this.rootNode ||
      E('div', {
        class: this.tabbed ? 'cbi-map cbi-map-tabbed' : 'cbi-map',
        id: `cbi-${this.config}`,
        'data-map': this.config,
      });
    root.classList.toggle('cbi-map-tabbed', Boolean(this.tabbed));
    this.rootNode = root;
    this.root = root;
    dom.bindClassInstance(root, this);

    while (root.firstChild) {
      root.removeChild(root.firstChild);
    }

    if (this.title) {
      root.appendChild(E('h2', { name: 'content' }, this.title));
    }
    if (this.description) {
      root.appendChild(E('div', { class: 'cbi-map-descr' }, this.description));
    }

    if (this.tabbed && this.children.length > 0) {
      const tabMenu = E('ul', { class: 'cbi-tabmenu' });
      root.appendChild(tabMenu);

      for (let idx = 0; idx < this.children.length; idx++) {
        const sec = this.children[idx];
        const tabKey = `cbi-${this.config}-${sec.sectiontype}`;
        tabMenu.appendChild(
          E(
            'li',
            {
              class: idx === 0 ? 'cbi-tab' : 'cbi-tab-disabled',
              'data-tab': tabKey,
            },
            [E('a', { href: '#' }, sec.title || sec.sectiontype)],
          ),
        );
        const secEl = await Promise.resolve(sec.render());
        if (secEl) {
          secEl.setAttribute('data-tab', tabKey);
          secEl.setAttribute('data-tab-title', sec.title || sec.sectiontype);
          secEl.setAttribute('data-tab-active', idx === 0 ? 'true' : 'false');
          if (idx !== 0) {
            secEl.classList.add('cbi-tab-disabled');
            secEl.style.display = 'none';
          }
          root.appendChild(secEl);
        }
      }

      ui.tabs.initTabGroup(root);
    } else {
      for (const sec of this.children) {
        const secEl = await Promise.resolve(sec.render());
        if (secEl) root.appendChild(secEl);
      }
    }

    this.checkDepends();
    return root;
  },

  async render(this: any): Promise<HTMLElement> {
    await this.load();
    return this.renderContents();
  },
});

export const JSONMap = MapCtor.extend({
  __init__(
    this: any,
    data: Record<string, any>,
    title?: string,
    description?: string,
  ) {
    MapCtor.prototype.__init__.call(this, 'json', title, description);
    this.data = createJsonDataAdapter(data || {});
  },
});

export const form = {
  Map: MapCtor,
  JSONMap,
  AbstractSection,
  TypedSection,
  NamedSection,
  TableSection,
  GridSection,
  AbstractValue,
  Value,
  TextValue,
  Flag,
  ListValue,
  DynamicList: DynamicListOption,
  MultiValue,
  DummyValue,
  Button,
};
