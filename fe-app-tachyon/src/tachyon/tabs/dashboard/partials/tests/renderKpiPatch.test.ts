/* eslint-disable @typescript-eslint/no-explicit-any */
import { beforeAll, describe, expect, it } from 'vitest';
import {
  patchKpiRow,
  patchTrafficChartCard,
  renderKpiRow,
  renderTrafficChartCard,
} from '../renderOverviewRow';

interface MockElement {
  nodeType: number;
  tagName: string;
  attrs: Record<string, string>;
  style: Record<string, string>;
  children: MockElement[];
  parentNode: MockElement | null;
  _text: string;
  textContent: string;
  id: string;
  className: string;
  firstElementChild: MockElement | null;
  setAttribute(name: string, value: string): void;
  getAttribute(name: string): string | null;
  hasAttribute(name: string): boolean;
  removeAttribute(name: string): void;
  appendChild(child: any): any;
  append(...nodes: any[]): void;
  replaceChildren(...nodes: any[]): void;
  querySelector<T = MockElement>(selector: string): T | null;
  querySelectorAll<T = MockElement>(selector: string): T[];
}

function createMockElement(tag: string): MockElement {
  const attrs: Record<string, string> = {};
  const style: Record<string, string> = {};
  const el: MockElement = {
    nodeType: 1,
    tagName: tag.toUpperCase(),
    attrs,
    style,
    children: [],
    parentNode: null,
    _text: '',
    get textContent(): string {
      if (this.children.length === 0) return this._text;
      return this.children.map((c) => c.textContent).join('');
    },
    set textContent(val: string) {
      this._text = String(val ?? '');
      this.children = [];
    },
    get id(): string {
      return attrs.id || '';
    },
    set id(val: string) {
      attrs.id = val;
    },
    get className(): string {
      return attrs.class || '';
    },
    set className(val: string) {
      attrs.class = val;
    },
    get firstElementChild(): MockElement | null {
      return this.children[0] ?? null;
    },
    setAttribute(name: string, value: string) {
      attrs[name] = String(value);
    },
    getAttribute(name: string) {
      return Object.prototype.hasOwnProperty.call(attrs, name)
        ? attrs[name]
        : null;
    },
    hasAttribute(name: string) {
      return Object.prototype.hasOwnProperty.call(attrs, name);
    },
    removeAttribute(name: string) {
      delete attrs[name];
    },
    appendChild(child: any) {
      if (child == null) return child;
      if (typeof child === 'string' || typeof child === 'number') {
        this._text += String(child);
        return child;
      }
      child.parentNode = this;
      this.children.push(child);
      return child;
    },
    append(...nodes: any[]) {
      for (const n of nodes) {
        if (Array.isArray(n)) this.append(...n);
        else this.appendChild(n);
      }
    },
    replaceChildren(...nodes: any[]) {
      this.children = [];
      this._text = '';
      this.append(...nodes);
    },
    querySelector<T = MockElement>(selector: string): T | null {
      return (this.querySelectorAll<T>(selector)[0] ?? null) as T | null;
    },
    querySelectorAll<T = MockElement>(selector: string): T[] {
      const results: MockElement[] = [];
      const attrMatch = selector.match(/^\[([a-zA-Z0-9_-]+)(?:="([^"]*)")?\]$/);
      const idMatch = selector.match(/^#([a-zA-Z0-9_-]+)$/);
      const matchesNode = (node: MockElement): boolean => {
        if (attrMatch) {
          const [, attrName, attrVal] = attrMatch;
          if (attrVal === undefined) return node.hasAttribute(attrName);
          return node.getAttribute(attrName) === attrVal;
        }
        if (idMatch) {
          return node.getAttribute('id') === idMatch[1];
        }
        return node.tagName.toLowerCase() === selector.toLowerCase();
      };
      const walk = (node: MockElement) => {
        for (const child of node.children) {
          if (matchesNode(child)) results.push(child);
          walk(child);
        }
      };
      walk(this);
      return results as unknown as T[];
    },
  };
  return el;
}

function buildLuciElement(
  tag: string,
  attrs?: Record<string, any> | string | any[],
  children?: any,
): MockElement {
  const el = createMockElement(tag);
  let kids = children;
  if (
    attrs &&
    typeof attrs === 'object' &&
    !Array.isArray(attrs) &&
    !('nodeType' in attrs)
  ) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v === undefined || v === null || v === false) continue;
      if (typeof v === 'function') continue;
      el.setAttribute(k, v === true ? '' : String(v));
    }
  } else {
    kids = attrs;
  }
  const appendAny = (item: any) => {
    if (item == null || item === false) return;
    if (Array.isArray(item)) item.forEach(appendAny);
    else el.appendChild(item);
  };
  appendAny(kids);
  return el;
}

beforeAll(() => {
  (globalThis as any).document = {
    documentElement: { lang: 'en' },
    querySelector: () => null,
    createElement: (tag: string) => createMockElement(tag),
    createElementNS: (_ns: string, tag: string) => createMockElement(tag),
    createTextNode: (text: string) => text,
  };
  (globalThis as any).E = buildLuciElement;
});

describe('dashboard in-place KPI & chart patching (anti-jitter)', () => {
  it('patches KPI nodes in-place without replacing DOM elements', () => {
    const container = document.createElement('div');
    const baseMetrics = {
      activeClients: 3,
      activeConnections: 36,
      activeSections: 2,
      downloadTotal: 414 * 1024 * 1024,
      uploadTotal: 12 * 1024 * 1024,
      downSpeed: 0,
      upSpeed: 0,
      avgLatencyMs: 60,
      isLiteMode: false,
      proxyMode: 'tproxy',
      clientsHistory: [2, 3],
      sectionsHistory: [2, 2],
      trafficHistory: [100, 200],
      latencyHistory: [65, 60],
    };

    for (const viewMode of [
      'cards',
      'compact_strip',
      'glass_telemetry',
      'minimal_counters',
      'stat_pills',
    ]) {
      container.replaceChildren(...renderKpiRow(baseMetrics, viewMode));
      const initialCards = Array.from(
        container.querySelectorAll<HTMLElement>('[data-kpi]'),
      );
      expect(initialCards).toHaveLength(4);

      const patched = patchKpiRow(
        container,
        {
          ...baseMetrics,
          activeClients: 5,
          activeConnections: 48,
          downSpeed: 512 * 1024,
          upSpeed: 64 * 1024,
          avgLatencyMs: 280,
          clientsHistory: [2, 3, 5],
          trafficHistory: [100, 200, 576 * 1024],
          latencyHistory: [65, 60, 280],
        },
        viewMode,
      );
      expect(patched).toBe(true);

      const afterCards = Array.from(
        container.querySelectorAll<HTMLElement>('[data-kpi]'),
      );
      expect(afterCards).toHaveLength(4);
      initialCards.forEach((node, idx) => {
        expect(afterCards[idx]).toBe(node);
      });

      expect(
        container.querySelector('[data-kpi-val="clients"]')?.textContent,
      ).toBe('5');
      expect(
        container.querySelector('[data-kpi-val="latency"]')?.textContent,
      ).toBe('280 ms');
      expect(
        container.querySelector('[data-kpi-sub="traffic"]')?.textContent,
      ).toContain('/s');
    }
  });

  it('returns false when view mode mismatches so caller can re-render cleanly', () => {
    const container = document.createElement('div');
    const metrics = {
      activeClients: 1,
      activeConnections: 2,
      activeSections: 1,
      downloadTotal: 1024,
      uploadTotal: 512,
      downSpeed: 10,
      upSpeed: 5,
      avgLatencyMs: 50,
      isLiteMode: false,
      clientsHistory: [1],
      sectionsHistory: [1],
      trafficHistory: [15],
      latencyHistory: [50],
    };
    container.replaceChildren(...renderKpiRow(metrics, 'cards'));
    expect(patchKpiRow(container, metrics, 'minimal_counters')).toBe(false);
  });

  it('patches traffic chart DOM in-place across ticks without replacing SVG/card', () => {
    const container = document.createElement('div');
    const history = [
      { ts: 1000, down: 1024, up: 512 },
      { ts: 2000, down: 2048, up: 1024 },
    ];
    for (const viewMode of ['area', 'dual_telemetry', 'gauges']) {
      const card = renderTrafficChartCard(history, 2048, 1024, viewMode);
      container.replaceChildren(card);
      const patched = patchTrafficChartCard(
        container,
        [...history, { ts: 3000, down: 4096, up: 2048 }],
        4096,
        2048,
        viewMode,
      );
      expect(patched).toBe(true);
      expect(container.firstElementChild).toBe(card);
      expect(
        container.querySelector('[data-chart-legend="down"]')?.textContent,
      ).toContain('4');
    }
  });
});
