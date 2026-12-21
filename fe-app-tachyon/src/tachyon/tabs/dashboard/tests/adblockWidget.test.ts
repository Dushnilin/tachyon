import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  createEmptyDnsBlockStats,
  type DnsBlockStatsResponse,
} from '../../../helpers/dnsBlockStats';

interface MockEl {
  tagName: string;
  attrs: Record<string, string>;
  listeners: Record<string, Array<(ev: unknown) => void>>;
  children: Array<MockEl | string>;
  textContent: string;
  classList: { contains: (cls: string) => boolean };
  querySelectorAll: (selector: string) => MockEl[];
  click: () => void;
}

function collectText(node: MockEl | string): string {
  if (typeof node === 'string') return node;
  return node.children.map(collectText).join('');
}

function collectByClass(
  root: MockEl,
  cls: string,
  out: MockEl[] = [],
): MockEl[] {
  if (root.classList?.contains(cls)) {
    out.push(root);
  }
  for (const child of root.children || []) {
    if (typeof child !== 'string') {
      collectByClass(child, cls, out);
    }
  }
  return out;
}

function makeElement(
  tag: string,
  attrs?: Record<string, unknown> | null,
  children?: unknown,
): MockEl {
  const el: MockEl = {
    tagName: tag.toUpperCase(),
    attrs: {},
    listeners: {},
    children: [],
    get textContent() {
      return collectText(this);
    },
    classList: {
      contains(cls: string) {
        return String(el.attrs.class || '')
          .split(/\s+/)
          .includes(cls);
      },
    },
    querySelectorAll(selector: string) {
      const cls = selector.startsWith('.') ? selector.slice(1) : selector;
      return collectByClass(el, cls);
    },
    click() {
      for (const fn of el.listeners.click || []) {
        fn({
          preventDefault: () => {},
          stopPropagation: () => {},
        });
      }
    },
  };
  if (attrs && typeof attrs === 'object') {
    for (const [key, val] of Object.entries(attrs)) {
      if (val == null) continue;
      if (key === 'click' && typeof val === 'function') {
        el.listeners.click = el.listeners.click || [];
        el.listeners.click.push(val as (ev: unknown) => void);
      } else {
        el.attrs[key] = String(val);
      }
    }
  }
  const appendChild = (child: unknown) => {
    if (child == null || child === false) return;
    if (Array.isArray(child)) {
      child.forEach(appendChild);
    } else if (typeof child === 'object' && 'tagName' in child) {
      el.children.push(child as MockEl);
    } else {
      el.children.push(String(child));
    }
  };
  appendChild(children);
  return el;
}

describe('adblockWidget', () => {
  beforeEach(() => {
    const g = globalThis as Record<string, unknown>;
    g.E = makeElement;
    g._ = (s: string) => s;
    g.L = { env: { lang: 'ru' } };
    g.document = {
      documentElement: { lang: 'ru' },
      querySelector: () => null,
      createElementNS: (_ns: string, tag: string) => ({
        tagName: tag.toUpperCase(),
        attrs: {} as Record<string, string>,
        children: [] as unknown[],
        setAttribute(k: string, v: string) {
          this.attrs[k] = v;
        },
        appendChild(c: unknown) {
          this.children.push(c);
          return c;
        },
      }),
    };
  });

  const sampleStats: DnsBlockStatsResponse = {
    ...createEmptyDnsBlockStats('24h'),
    total_blocked: 1420,
    unique_clients: 4,
    unique_domains: 87,
    top_domains: [
      {
        domain: 'ads.example.com',
        count: 512,
        matched_rule: 'rule_set=[trs-ads_hagezi_ultimate] => route(block)',
        list_source: 'trs-ads_hagezi_ultimate',
        last_seen: 1734400000,
      },
      {
        domain: 'metrics.tracker.net',
        count: 240,
        matched_rule: 'rule_set=[trs-ads_hagezi_pro] => route(block)',
        list_source: 'trs-ads_hagezi_pro',
        last_seen: 1734399000,
      },
    ],
    clients: [
      {
        client_ip: '192.168.1.42',
        client_name: 'Pixel-9',
        blocked_count: 900,
        unique_domains: 12,
        last_seen: 1734400000,
        top_domains: [
          {
            domain: 'ads.example.com',
            count: 512,
            matched_rule: 'rule_set=[trs-ads_hagezi_ultimate] => route(block)',
            list_source: 'trs-ads_hagezi_ultimate',
            last_seen: 1734400000,
          },
        ],
      },
    ],
  };

  it('renders laconic compact_bar, top_domains, clients_focus and minimal_pill views', async () => {
    const { buildAdblockDashboardCard } = await import('../adblockWidget');
    const onSelectPeriod = vi.fn();
    const onRefresh = vi.fn();

    const compact = buildAdblockDashboardCard(
      sampleStats,
      'compact_bar',
      onSelectPeriod,
      onRefresh,
    ) as unknown as MockEl;
    expect(compact.textContent).toContain('1.4k');
    expect(compact.textContent).toContain('87');
    expect(compact.textContent).toContain('ads.example.com');

    const domains = buildAdblockDashboardCard(
      sampleStats,
      'top_domains',
      onSelectPeriod,
      onRefresh,
    ) as unknown as MockEl;
    expect(domains.querySelectorAll('.tachyon-adblock-row').length).toBe(2);
    expect(domains.textContent).toContain('metrics.tracker.net');

    const clients = buildAdblockDashboardCard(
      sampleStats,
      'clients_focus',
      onSelectPeriod,
      onRefresh,
    ) as unknown as MockEl;
    expect(clients.textContent).toContain('Pixel-9 (192.168.1.42)');
    expect(clients.textContent).toContain('900');

    const minimal = buildAdblockDashboardCard(
      sampleStats,
      'minimal_pill',
      onSelectPeriod,
      onRefresh,
    ) as unknown as MockEl;
    expect(minimal.classList.contains('is-minimal')).toBe(true);
    expect(minimal.textContent).toContain('1.4k');

    const periodBtn = compact.querySelectorAll(
      '.tachyon-adblock-period-btn',
    )[0];
    periodBtn.click();
    expect(onSelectPeriod).toHaveBeenCalledWith('1h');
  });
});
