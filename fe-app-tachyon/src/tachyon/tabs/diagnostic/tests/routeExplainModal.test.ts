/* eslint-disable @typescript-eslint/no-explicit-any */
import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => {
  function createEl(tag: string) {
    const el: any = {
      tagName: tag.toUpperCase(),
      children: [] as any[],
      style: {} as Record<string, string>,
      textContent: '',
      innerHTML: '',
      class: '',
      value: '',
      setAttribute() {},
      getAttribute() {
        return null;
      },
      addEventListener() {},
      querySelectorAll: () => [],
      querySelector: () => null,
      replaceChildren(...nodes: any[]) {
        (this as any).children = nodes;
      },
      appendChild(node: any) {
        if (node && typeof node === 'object') {
          (this as any).children.push(node);
        } else if (node) {
          (this as any).textContent += String(node);
        }
      },
      append(...nodes: any[]) {
        nodes.forEach((n) => (this as any).appendChild(n));
      },
      classList: { add() {}, remove() {} },
    };
    return el;
  }

  (globalThis as any).document = {
    body: {} as any,
    documentElement: { lang: 'en' },
    createElement: (tag: string) => createEl(tag),
    createElementNS: (_ns: string, tag: string) => createEl(tag),
    getElementById: () => null,
    querySelector: () => null,
    querySelectorAll: () => [],
  };

  (globalThis as any).E = (tag: string, attrs?: any, children?: any) => {
    const el = (globalThis as any).document.createElement(tag);
    if (attrs) {
      const { style, ...rest } = attrs;
      Object.assign(el, rest);
      if (style && typeof style === 'string') {
        style.split(';').forEach((rule: string) => {
          const [k, v] = rule.split(':').map((s: string) => s.trim());
          if (k && v) el.style[k] = v;
        });
      } else if (style && typeof style === 'object') {
        Object.assign(el.style, style);
      }
    }
    if (children !== undefined && children !== null) {
      if (Array.isArray(children)) {
        children.forEach((c) => {
          if (c != null) el.appendChild(c);
        });
      } else {
        el.appendChild(children);
      }
    }
    return el;
  };

  (globalThis as any)._ = (str: string) => str;
  (globalThis as any).rpc = { declare: vi.fn() };
  (globalThis as any).uci = { sections: vi.fn().mockResolvedValue([]) };
  (globalThis as any).localStorage = { getItem: vi.fn(), setItem: vi.fn() };

  class MockMutationObserver {
    observe() {}
    disconnect() {}
    takeRecords() {
      return [];
    }
  }
  (globalThis as any).MutationObserver = MockMutationObserver;

  const showModal = vi.fn();
  const hideModal = vi.fn();
  (globalThis as any).ui = { showModal, hideModal, addNotification: vi.fn() };

  return { showModal, hideModal };
});

import { renderRouteExplainModal } from '../partials/renderRouteExplainModal';
import {
  FULL_EDITION_CAPABILITIES,
  LIGHT_EDITION_CAPABILITIES,
} from '../../../helpers/edition';
import {
  runtimeClient,
  type RouteExplainResult,
} from '../../../services/runtimeClient';
import { store } from '../../../services/store.service';

function collectText(node: any): string {
  if (!node || typeof node !== 'object') return String(node ?? '');
  let text = node.textContent || '';
  for (const child of node.children || []) {
    text += collectText(child);
  }
  return text;
}

function findByClass(node: any, cls: string): any[] {
  const results: any[] = [];
  if (!node || typeof node !== 'object') return results;
  if (typeof node.class === 'string' && node.class.includes(cls)) {
    results.push(node);
  }
  for (const child of node.children || []) {
    results.push(...findByClass(child, cls));
  }
  return results;
}

function getModalContent(): any {
  const calls = mocks.showModal.mock.calls;
  return calls[calls.length - 1]?.[1];
}

function makeMockRouteReport(
  overrides: Partial<RouteExplainResult> = {},
): RouteExplainResult {
  return {
    success: true,
    query: {
      client: '192.168.1.100',
      target: 'instagram.com',
      port: 443,
      proto: 'tcp',
    },
    verdict: 'proxied',
    matched_section: 'main_proxy',
    matched_rule: {
      type: 'community',
      value: 'meta',
      section: 'main_proxy',
      action: 'outbound',
    },
    stages: {
      '1_client_classification': {
        stage: 1,
        name: 'client_classification',
        client: '192.168.1.100',
        is_excluded: false,
        details: 'Client is an active LAN host (prerouting chain).',
      },
      '2_target_classification': {
        stage: 2,
        name: 'target_classification',
        target: 'instagram.com',
        target_type: 'domain',
        port: 443,
        proto: 'tcp',
        is_private_ip: false,
        details: 'Target is a public domain.',
      },
      '3_section_matching': {
        stage: 3,
        name: 'section_matching',
        matched_section: 'main_proxy',
        section_label: 'Main Proxy',
        action: 'outbound',
        rule_type: 'community',
        rule_value: 'meta',
        details: "Matched section 'main_proxy' by community 'meta'.",
      },
      '4_dns_decision': {
        stage: 4,
        name: 'dns_decision',
        mode: 'fakeip',
        resolver: 'Tachyon Core FakeIP (127.0.0.1:5353)',
        details: 'Domain resolved by Tachyon Core FakeIP resolver.',
      },
      '5_nftables_interception': {
        stage: 5,
        name: 'nftables_interception',
        table: 'TachyonTable',
        chain: 'prerouting',
        intercepted: true,
        fwmark: '0x1010000',
        action: 'meta mark set 0x1010000 tproxy to :1602 accept',
        details: 'Diverted via TProxy on port 1602.',
      },
      '6_policy_routing': {
        stage: 6,
        name: 'policy_routing',
        table: 'tachyon (100)',
        ip_rule: 'from all fwmark 0x1010000/0x1010000 lookup tachyon',
        route: 'local default dev lo table tachyon',
        details: 'Packet diverted to loopback.',
      },
      '7_engine_outbound': {
        stage: 7,
        name: 'engine_outbound',
        engine: 'tachyon-core',
        group_tag: 'main_proxy-out',
        selected_node: 'NL-Reality-1',
        node_type: 'vless',
        details: 'Engine routes packet to NL-Reality-1.',
      },
    },
    explanation: {
      en: "Traffic from 192.168.1.100 to instagram.com:443 matches section 'main_proxy'.",
      ru: 'Трафик от 192.168.1.100 к instagram.com:443 совпадает с секцией «Main Proxy».',
    },
    ...overrides,
  };
}

describe('renderRouteExplainModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.showModal.mockReset();
    store.set({
      diagnosticsSystemInfo: {
        ...store.get().diagnosticsSystemInfo,
        tachyon_edition: 'full',
        edition_capabilities: { ...FULL_EDITION_CAPABILITIES },
      },
    });
    vi.spyOn(runtimeClient, 'explainRoute').mockResolvedValue(
      makeMockRouteReport(),
    );
  });

  it('opens the modal with the Route Decision Explainer title and auto-runs trace', async () => {
    renderRouteExplainModal('instagram.com');

    expect(mocks.showModal).toHaveBeenCalledTimes(1);
    expect(mocks.showModal).toHaveBeenCalledWith(
      'Route Decision Explainer',
      expect.anything(),
    );
    expect(runtimeClient.explainRoute).toHaveBeenCalledWith(
      '192.168.1.100',
      'instagram.com',
      443,
      'tcp',
    );

    await vi.waitFor(() => {
      const text = collectText(getModalContent());
      expect(text).toContain('PROXIED');
      expect(text).toContain('NL-Reality-1');
      expect(text).toContain('Client Classification');
      expect(text).toContain('Engine Outbound');
    });
  });

  it('renders BLOCKED verdict and warning alert when target is blocked', async () => {
    vi.spyOn(runtimeClient, 'explainRoute').mockResolvedValueOnce(
      makeMockRouteReport({
        verdict: 'blocked',
        matched_rule: {
          type: 'domain_suffix',
          value: 'ads.example.com',
          section: 'adblock',
          action: 'block',
        },
      }),
    );

    renderRouteExplainModal('ads.example.com');

    await vi.waitFor(() => {
      const content = getModalContent();
      const text = collectText(content);
      expect(text).toContain('BLOCKED');
      const warnings = findByClass(content, 'alert-message warning');
      expect(warnings.length).toBeGreaterThan(0);
    });
  });

  it('shows warning alert when explainRoute returns null', async () => {
    vi.spyOn(runtimeClient, 'explainRoute').mockResolvedValueOnce(null);

    renderRouteExplainModal('unknown.example.com');

    await vi.waitFor(() => {
      const content = getModalContent();
      const text = collectText(content);
      expect(text).toContain('Could not execute route explain command');
    });
  });

  it('renders live engine_route_check block, iptables label, and TUN policy badge', async () => {
    vi.spyOn(runtimeClient, 'explainRoute').mockResolvedValueOnce(
      makeMockRouteReport({
        verdict: 'proxied',
        selected_outbound: 'vless-nl',
        stages: {
          ...makeMockRouteReport().stages,
          '5_nftables_interception': {
            stage: 5,
            name: 'iptables Interception',
            table: 'iptables (filter/nat)',
            chain: 'TACHYON_FORWARD',
            intercepted: true,
            fwmark: '0x04000000',
            action: 'tun',
            details: 'Packet routed into TUN interface of tachyon-core',
          },
          '6_policy_routing': {
            stage: 6,
            name: 'Policy Routing (PBR)',
            table: 'tun (tun0)',
            ip_rule: 'dev tun0',
            route: 'default dev tun0',
            details: 'Traffic forwarded into TUN virtual interface',
          },
        },
        engine_route_check: {
          outbound: 'vless-nl',
          effective_outbound: 'vless-nl',
          outbound_type: 'vless',
          matched_rule: 'rule_set=youtube => vless-nl',
          probe: {
            routed: { outbound: 'vless-nl', ok: true, delay: 42 },
            direct: { outbound: 'direct', ok: false, error: 'timed out' },
            advice: 'ok',
          },
        },
      }),
    );

    renderRouteExplainModal('youtube.com');

    await vi.waitFor(() => {
      const text = collectText(getModalContent());
      expect(text).toContain('iptables Interception');
      expect(text).toContain('TUN');
      expect(text).toContain('Live core check (tachyon-core)');
      expect(text).toContain('vless-nl');
      expect(text).toContain('42 ms');
    });
  });

  it('renders preflight route conflicts and explicit Undetermined badge when reported by config_plan', async () => {
    vi.spyOn(runtimeClient, 'getConfigPlan').mockResolvedValueOnce({
      valid: true,
      restart_impact: 'hot_reload',
      errors: [],
      warnings: ['Shadowed section'],
      route_warnings: [
        {
          code: 'match_all_shadow',
          severity: 'warning',
          section_id: 'sec_block',
          shadowed_by: 'sec_all',
          sample: 'match_all',
          message: 'Shadowed by match_all',
        },
      ],
      route_regressions: [
        {
          target: 'unlisted-probe.example',
          before_section: 'sec_proxy',
          before_outbound: 'proxy',
          after_section: 'unknown',
          after_outbound: 'direct',
          undetermined: true,
          reason: 'undetermined after change: ruleset not readable',
        },
      ],
    });

    renderRouteExplainModal('youtube.com');

    await vi.waitFor(() => {
      const content = getModalContent();
      const guard = findByClass(content, 'tachyon-route-preflight-guard')[0];
      expect(guard).toBeDefined();
      const text = collectText(guard);
      expect(text).toContain('Preflight route conflicts');
      expect(text).toContain('match_all_shadow');
      expect(text).toContain('sec_block');
      expect(text).toContain('Undetermined');
    });
  });

  it('omits preflight route guard checks in Light edition', async () => {
    store.set({
      diagnosticsSystemInfo: {
        ...store.get().diagnosticsSystemInfo,
        tachyon_edition: 'light',
        edition_capabilities: { ...LIGHT_EDITION_CAPABILITIES },
      },
    });
    const planSpy = vi.spyOn(runtimeClient, 'getConfigPlan');

    renderRouteExplainModal('youtube.com');

    await vi.waitFor(() => {
      expect(mocks.showModal).toHaveBeenCalledTimes(1);
    });
    expect(planSpy).not.toHaveBeenCalled();
    const content = getModalContent();
    expect(findByClass(content, 'tachyon-route-preflight-guard')).toHaveLength(
      0,
    );
  });

  it('displays DNS upstream, resolution mode, FakeIP/resolved IPs, and simulation notice', async () => {
    vi.spyOn(runtimeClient, 'explainRoute').mockResolvedValueOnce({
      success: true,
      verdict: 'proxied',
      action: 'proxy',
      matched_section: 'VPN',
      outbound: 'sel-vpn',
      trace_kind: 'simulation',
      dns_resolution: 'remote_proxy',
      live_only_fields: ['fake_ip', 'resolved_ip'],
      stages: {
        '4_dns_decision': {
          stage: 4,
          name: 'DNS / FakeIP Decision',
          mode: 'fakeip',
          resolver: 'doh (https://1.1.1.1/dns-query)',
          dns_upstream: 'dns-routed',
          dns_resolution: 'remote_proxy',
          fake_ip: '198.18.0.55',
          resolved_ip: null,
          details: 'FakeIP mapping',
        },
      },
      engine_route_check: {
        outbound: 'sel-vpn',
        dns_upstream: 'dns-routed',
        dns_resolution: 'remote_proxy',
        fake_ip: '198.18.0.55',
        destination_addresses: ['198.18.0.55', '93.184.216.34'],
      },
    });

    renderRouteExplainModal('example.org');

    await vi.waitFor(() => {
      const content = getModalContent();
      const text = collectText(content);
      expect(text).toContain('dns-routed');
      expect(text).toContain('198.18.0.55');
      expect(text).toContain('93.184.216.34');
      expect(text).toContain('Resolved on remote proxy');
      expect(
        findByClass(content, 'tachyon-route-simulation-note').length,
      ).toBe(1);
    });
  });
});
