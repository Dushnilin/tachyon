/* eslint-disable @typescript-eslint/no-explicit-any */

const instanceMap = new WeakMap<Node, any>();

const BOOLEAN_ATTRS = new Set([
  'disabled',
  'checked',
  'selected',
  'readonly',
  'hidden',
  'multiple',
  'required',
  'open',
  'autofocus',
  'novalidate',
  'spellcheck',
]);

function applyAttr(el: HTMLElement, key: string, val: any): void {
  if (val === null || val === undefined || val === false) {
    return;
  }
  if (typeof val === 'function') {
    const evName = key.startsWith('on') ? key.slice(2).toLowerCase() : key;
    el.addEventListener(evName, val);
    return;
  }
  if (key === 'class' || key === 'className') {
    const cls = Array.isArray(val) ? val.filter(Boolean).join(' ') : String(val);
    if (cls) el.setAttribute('class', cls);
    return;
  }
  if (key === 'style') {
    if (typeof val === 'string') {
      el.setAttribute('style', val);
    } else if (typeof val === 'object') {
      Object.assign(el.style, val);
    }
    return;
  }
  if (key === 'innerHTML') {
    el.innerHTML = String(val);
    return;
  }
  if (key === 'value') {
    el.setAttribute('value', String(val));
    if ('value' in el) {
      (el as HTMLInputElement).value = String(val);
    }
    return;
  }
  if (BOOLEAN_ATTRS.has(key.toLowerCase())) {
    if (val === true || val === '' || val === key || val === 1 || val === '1') {
      el.setAttribute(key, key);
      if (key in el) {
        try {
          (el as any)[key] = true;
        } catch {
          // ignore read-only DOM properties
        }
      }
    }
    return;
  }
  el.setAttribute(key, String(val));
}

function appendChildValue(parent: Node, child: any): void {
  if (child === null || child === undefined || child === false) {
    return;
  }
  if (Array.isArray(child)) {
    for (const item of child) {
      appendChildValue(parent, item);
    }
    return;
  }
  if (typeof Node !== 'undefined' && child instanceof Node) {
    parent.appendChild(child);
    return;
  }
  if (typeof child === 'object' && typeof child.render === 'function') {
    const rendered = child.render();
    if (rendered) appendChildValue(parent, rendered);
    return;
  }
  parent.appendChild(document.createTextNode(String(child)));
}

export function E(
  tag: any,
  attrs?: Record<string, any> | any[] | string | number | Node | null,
  children?: any,
): any {
  if (Array.isArray(tag)) {
    const frag = document.createDocumentFragment();
    for (const item of tag) {
      appendChildValue(frag, item);
    }
    return frag;
  }
  if (typeof Node !== 'undefined' && tag instanceof Node) {
    return tag;
  }
  const tagName = String(tag || 'div');
  const el = document.createElement(tagName);

  const isPlainAttrs =
    attrs !== null &&
    attrs !== undefined &&
    typeof attrs === 'object' &&
    !Array.isArray(attrs) &&
    !(typeof Node !== 'undefined' && attrs instanceof Node);

  if (isPlainAttrs) {
    for (const [k, v] of Object.entries(attrs as Record<string, any>)) {
      applyAttr(el, k, v);
    }
    if (children !== undefined) {
      appendChildValue(el, children);
    }
  } else {
    if (attrs !== undefined) {
      appendChildValue(el, attrs);
    }
    if (children !== undefined) {
      appendChildValue(el, children);
    }
  }
  return el;
}

export const dom = {
  elem(node: unknown): node is Node {
    return typeof Node !== 'undefined' && node instanceof Node;
  },

  parse(html: string): Node {
    const tpl = document.createElement('template');
    tpl.innerHTML = String(html || '').trim();
    if (tpl.content.childNodes.length === 1) {
      return tpl.content.firstChild as Node;
    }
    return tpl.content;
  },

  append(node: Node | null | undefined, children: any): Node | null {
    if (!node) return null;
    if (typeof children === 'string' && /^\s*</.test(children) && />/.test(children)) {
      node.appendChild(dom.parse(children));
      return node;
    }
    appendChildValue(node, children);
    return node;
  },

  content(node: Node | null | undefined, children: any): Node | null {
    if (!node) return null;
    while (node.firstChild) {
      node.removeChild(node.firstChild);
    }
    return dom.append(node, children);
  },

  isEmpty(node: Node | null | undefined): boolean {
    if (!node) return true;
    for (let child = node.firstChild; child; child = child.nextSibling) {
      if (child.nodeType === 1) return false;
      if (child.nodeType === 3 && (child.nodeValue || '').trim() !== '') {
        return false;
      }
    }
    return true;
  },

  bindClassInstance(node: Node | null | undefined, inst: any): Node | null {
    if (!node) return null;
    instanceMap.set(node, inst);
    return node;
  },

  findClassInstance(node: Node | null | undefined): any {
    let cur: Node | null | undefined = node;
    while (cur) {
      if (instanceMap.has(cur)) {
        return instanceMap.get(cur);
      }
      cur = cur.parentNode;
    }
    return null;
  },

  callClassMethod(
    node: Node | null | undefined,
    method: string,
    ...args: any[]
  ): any {
    const inst = dom.findClassInstance(node);
    if (inst && typeof inst[method] === 'function') {
      return inst[method](...args);
    }
    return null;
  },

  parent(node: Node | null | undefined, selector: string): HTMLElement | null {
    if (!node || !(node instanceof Element)) return null;
    return node.closest(selector) as HTMLElement | null;
  },
};
