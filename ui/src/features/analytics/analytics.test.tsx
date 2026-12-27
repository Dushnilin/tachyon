import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ModalHost } from '../../components/Modal';
import { ToastHost } from '../../components/ToastHost';
import { initI18n } from '../../i18n';
import { appStore } from '../../store/appStore';
import { closeAllModals } from '../../store/modalStore';
import { dismissToast, getToasts } from '../../store/toastStore';
import DiagnosticView from './diagnostic/DiagnosticView';
import MonitoringView from './monitoring/MonitoringView';

const mountedRoots: HTMLElement[] = [];

function mount(vnode: preact.ComponentChild): HTMLElement {
  const container = document.createElement('div');
  document.body.appendChild(container);
  mountedRoots.push(container);
  act(() => {
    render(vnode, container);
  });
  return container;
}

async function flushPromises(times = 8): Promise<void> {
  for (let i = 0; i < times; i++) {
    await act(async () => {
      await Promise.resolve();
    });
  }
}

function clickButton(root: ParentNode, pattern: RegExp | string): HTMLButtonElement {
  const buttons = Array.from(root.querySelectorAll('button'));
  const match = buttons.find((btn) => {
    const text = (btn.textContent || '').trim();
    const aria = btn.getAttribute('aria-label') || '';
    return typeof pattern === 'string'
      ? text.includes(pattern) || aria.includes(pattern)
      : pattern.test(text) || pattern.test(aria);
  });
  if (!match) {
    throw new Error(
      `Button not found matching ${String(pattern)}. Available: ${buttons
        .map((b) => (b.textContent || b.getAttribute('aria-label') || '').trim())
        .join(' | ')}`,
    );
  }
  act(() => {
    match.click();
  });
  return match;
}

function setInputValue(el: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  act(() => {
    el.value = value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  });
}

function jsonResponse(payload: unknown, status = 200): Response {
  return new Response(JSON.stringify(payload), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function textResponse(body: string, contentType = 'text/plain', status = 200): Response {
  return new Response(body, {
    status,
    headers: { 'Content-Type': contentType },
  });
}

function seedAppStore(overrides?: {
  edition?: 'full' | 'light';
  capabilities?: Record<string, unknown>;
  dnsServers?: string[];
}) {
  const edition = overrides?.edition ?? 'full';
  appStore.setState({
    edition,
    capabilities: overrides?.capabilities ?? {
      edition,
      ai_doctor: edition === 'full',
      fuzzer: edition === 'full',
      adguard_hosts: true,
      monitoring_full: true,
    },
    status: {
      ok: true,
      running: true,
      core_running: true,
      version: '2.0.5-beta.8',
      uptime: 7265,
    },
    store: {
      sections: [{ id: 'sec_proxy', label: 'Основной прокси', enabled: true }],
      settings: {
        dns_servers: overrides?.dnsServers ?? ['1.1.1.1', '8.8.8.8'],
        tun_mtu: 1400,
      },
    },
    bootstrap: {
      version: '2.0.5-beta.8',
      edition,
      platform: {
        os: 'openwrt',
        arch: 'aarch64',
        model: 'GL-MT6000',
        firewall_backend: 'nftables',
      },
      system: {
        router_model: 'GL-MT6000',
        platform: 'openwrt',
        firewall_backend: 'nftables',
        mem_used_bytes: 128 * 1024 * 1024,
        mem_total_bytes: 1024 * 1024 * 1024,
      },
      store: {
        sections: [{ id: 'sec_proxy', label: 'Основной прокси', enabled: true }],
        settings: {
          dns_servers: overrides?.dnsServers ?? ['1.1.1.1', '8.8.8.8'],
          tun_mtu: 1400,
        },
      },
    },
    activeNav: 'diagnostic',
    authRequired: false,
    loading: false,
    error: null,
  });
}

function buildDiagnosticsFetchMock(opts?: { fakeipOk?: boolean; speedtestRunning?: boolean }) {
  const fakeipOk = opts?.fakeipOk ?? true;
  let speedtestPolls = 0;

  return vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    const method = (init?.method || 'GET').toUpperCase();

    if (url.startsWith('/api/core/memory-trim') && method === 'POST') {
      return jsonResponse({ ok: true });
    }
    if (url.startsWith('/api/core/memory')) {
      return jsonResponse({
        rss_bytes: 42 * 1024 * 1024,
        vm_bytes: 128 * 1024 * 1024,
        system_available_bytes: 512 * 1024 * 1024,
        total_ram_mb: 1024,
        pressure_level: 'elevated',
        under_pressure: true,
      });
    }
    if (url.startsWith('/api/core/connections')) {
      return jsonResponse({
        connections: [],
        clash: {
          downloadTotal: 1048576,
          uploadTotal: 524288,
          connections: [
            {
              id: 'core-c-1',
              metadata: {
                network: 'tcp',
                sourceIP: '192.168.1.50',
                destinationIP: '1.1.1.1',
                destinationPort: '443',
                host: 'cloudflare.com',
              },
              chains: ['proxy-nl'],
              rule: 'final=proxy',
              download: 1048576,
              upload: 524288,
              start: new Date(Date.now() - 5000).toISOString(),
            },
          ],
        },
        conntrack: [],
        honeypot_hits: [],
      });
    }
    if (url.startsWith('/api/core/metrics')) {
      return textResponse(
        '# HELP tachyon_connections_active Active connections\ntachyon_connections_active 17\ntachyon_traffic_rx_bytes_total 1048576\n',
        'text/plain; version=0.0.4; charset=utf-8',
      );
    }
    if (url.startsWith('/api/core/stats')) {
      return jsonResponse({
        inbounds: { 'tproxy-in': { uplink: 100, downlink: 200 } },
        outbounds: { 'proxy-nl': { uplink: 100, downlink: 200 }, direct: { uplink: 50, downlink: 60 } },
        users: { alice: { uplink: 10, downlink: 20 } },
        inbound_users: { 'srv-1:alice': { uplink: 10, downlink: 20 } },
      });
    }
    if (url.startsWith('/api/ebpf/stats')) {
      return jsonResponse({
        ok: true,
        active: true,
        packets_total: 12500,
        bytes_total: 8388608,
        dropped_packets: 3,
      });
    }
    if (url.startsWith('/api/diagnostics/flight/clear') && method === 'POST') {
      return jsonResponse({ ok: true });
    }
    if (url.startsWith('/api/diagnostics/flight')) {
      return jsonResponse({
        records: [{ ts: 1700000000, host: 'flight-fail.example', outbound: 'proxy-de', status: 'tls_timeout' }],
        total: 3,
      });
    }
    if (url.startsWith('/api/diagnostics/blackbox/capture') && method === 'POST') {
      return jsonResponse({
        ok: true,
        blackbox: { id: 'bb-2', reason: 'manual', created_at: 1700000100 },
      });
    }
    if (url.startsWith('/api/diagnostics/blackbox')) {
      return jsonResponse({
        ok: true,
        items: [{ id: 'bb-1', reason: 'startup', created_at: 1700000000 }],
      });
    }
    if (url.startsWith('/api/diagnostics/dns-check') && method === 'POST') {
      return jsonResponse({
        ok: true,
        domain: 'www.youtube.com',
        ips: ['198.18.0.12'],
        fakeip: true,
        latency_ms: 14,
      });
    }
    if (url.startsWith('/api/diagnostics/fakeip-check')) {
      return jsonResponse({
        fakeip: fakeipOk,
        fakeip_enabled: true,
        selective_tproxy: false,
        fakeip_inet4_range: '198.18.0.0/15',
        fakeip_inet6_range: 'fc00::/18',
        fakeip_v4: fakeipOk,
        fakeip_v6: false,
        aaaa_suppressed: true,
        ipv6_effective_state: 'suppressed',
        IP: '198.51.100.10',
        IPv4: '198.51.100.10',
        IPv6: '',
      });
    }
    if (url.startsWith('/api/diagnostics/ip-check')) {
      return jsonResponse({
        fakeip: false,
        fakeip_enabled: true,
        selective_tproxy: false,
        fakeip_inet4_range: '198.18.0.0/15',
        fakeip_inet6_range: 'fc00::/18',
        ipv6_effective_state: 'suppressed',
        IP: '203.0.113.5',
        IPv4: '203.0.113.5',
        IPv6: '',
      });
    }
    if (url.startsWith('/api/diagnostics/core-health')) {
      return jsonResponse({ ok: true, healthy: true, uptime_secs: 7265, status: 'ok' });
    }
    if (url.startsWith('/api/diagnostics/service-health')) {
      return jsonResponse({
        service_health: { wan: { ok: true, latency_ms: 21 } },
        adaptive_probes: { total: 42 },
      });
    }
    if (url.startsWith('/api/diagnostics/self-heal/reset-backoff') && method === 'POST') {
      return jsonResponse({ ok: true, cleared: 2 });
    }
    if (url.startsWith('/api/diagnostics/self-heal/status')) {
      return jsonResponse({
        ok: true,
        enable_watchdog: true,
        mode: 'auto',
        watchdog_state: 'healthy',
        flash_writes_1h: 1,
        actions_10m: 0,
        active_backoffs: [{ target: 'dns', remaining_secs: 45 }],
        incidents: [],
      });
    }
    if (url.startsWith('/api/diagnostics/doctor')) {
      return jsonResponse({
        healthy: false,
        timestamp: 1700000000,
        checks_total: 10,
        checks_passed: 9,
        subsystems: [],
        findings: [
          {
            id: 'f-dns',
            severity: 'warn',
            subsystem: 'dns',
            title: 'Задержка DNS выше нормы',
            detail: 'Ответ резолвера 180 мс',
            quick_fix_id: 'flush_dns',
            quick_fix_label: 'Сбросить кэш DNS',
            root_cause: true,
            risk_tier: 'safe',
            evidence: {},
          },
        ],
        summary: 'Найдено 1 предупреждение',
        pipeline_nodes: [],
        root_causes: ['f-dns'],
      });
    }
    if (url.startsWith('/api/diagnostics/quick-fix') && method === 'POST') {
      return jsonResponse({
        ok: true,
        fix_id: 'flush_dns',
        risk_tier: 'safe',
        dry_run: false,
        message: 'Кэш DNS очищен',
        before_healthy: false,
        after_healthy: true,
        before_findings: 1,
        after_findings: 0,
        rolled_back: false,
        cooldown_blocked: false,
        duration_ms: 120,
      });
    }
    if (url.startsWith('/api/dns/benchmark') && method === 'POST') {
      return jsonResponse({
        recommended: '77.88.8.8',
        results: [
          { server: '77.88.8.8', protocol: 'Yandex DNS (77.88.8.8)', latency_ms: 11, reachable: true },
          { server: '1.1.1.1', protocol: 'Cloudflare DoH (1.1.1.1)', latency_ms: 18, reachable: true },
        ],
        engine_dns_check: { ok: true, domain: 'www.youtube.com', latency_ms: 9 },
      });
    }
    if (url.startsWith('/api/diagnostics/leak-check')) {
      return jsonResponse({
        ok: true,
        core_running: true,
        nft_table_active: true,
        fakeip_enabled: true,
        fakeip_range: '198.18.0.0/15',
        dns_listener: '127.0.0.42:53',
        dns_listener_reachable: true,
        dns_strategy: 'fakeip',
        webrtc_leak_protect: true,
        block_doh: true,
        ipv6_mode: 'suppress',
        ipv6_effective_state: 'suppressed',
        ipv6_leak_guard: true,
        direct_ipv6: '',
        proxy_ipv6: '',
        ipv6_leaked: false,
        verdict: 'Защита FakeIP и WebRTC-фильтр активны',
      });
    }
    if (url.startsWith('/api/diagnostics/mtu-scan') && method === 'POST') {
      return jsonResponse({
        ok: true,
        all_failed: false,
        probe_method: 'ping-df',
        target: '1.1.1.1',
        recommended_mtu: 1420,
        recommended_wg_mtu: 1360,
        results: [
          { mtu: 1460, payload_bytes: 1432, ok: false, latency_ms: 0 },
          { mtu: 1420, payload_bytes: 1392, ok: true, latency_ms: 19 },
        ],
      });
    }
    if (url.startsWith('/api/diagnostics/speedtest/start') && method === 'POST') {
      return jsonResponse({
        running: opts?.speedtestRunning ?? true,
        done: false,
        cancelled: false,
        size_mb: 25,
        total_bytes: 25 * 1024 * 1024,
        downloaded_bytes: 5 * 1024 * 1024,
        elapsed_ms: 500,
        mbps: 80.5,
        mode: 'direct',
        section: 'direct',
        mirror: 'cloudflare',
        error: '',
      });
    }
    if (url.startsWith('/api/diagnostics/speedtest/status')) {
      speedtestPolls += 1;
      return jsonResponse({
        running: speedtestPolls < 2,
        done: speedtestPolls >= 2,
        cancelled: false,
        size_mb: 25,
        total_bytes: 25 * 1024 * 1024,
        downloaded_bytes: speedtestPolls >= 2 ? 25 * 1024 * 1024 : 15 * 1024 * 1024,
        elapsed_ms: 1400,
        mbps: 142.3,
        mode: 'direct',
        section: 'direct',
        mirror: 'cloudflare',
        error: '',
      });
    }
    if (url.startsWith('/api/diagnostics/speedtest/cancel') && method === 'POST') {
      return jsonResponse({ ok: true });
    }
    if (url.startsWith('/api/diagnostics/urltest') && method === 'POST') {
      return jsonResponse({
        latencies: { 'proxy-nl': 44, 'proxy-de': 62 },
      });
    }
    if (url.startsWith('/api/diagnostics/probe-tls') && method === 'POST') {
      return jsonResponse({
        ok: true,
        engine: 'tachyon-core',
        target: 'www.cloudflare.com',
        tcp_ms: 12,
        tls_ms: 28,
        total_ms: 40,
        tls_version: 'TLSv1.3',
        error: null,
      });
    }
    if (url.startsWith('/api/diagnostics/sni-scan') && method === 'POST') {
      return jsonResponse({
        ok: true,
        best_sni: 'www.microsoft.com',
        candidates: [
          { domain: 'www.microsoft.com', reachable: true, latency_ms: 19, tls13: true, recommended: true },
        ],
        results: [
          { domain: 'www.microsoft.com', reachable: true, latency_ms: 19, tls13: true, recommended: true },
        ],
      });
    }
    if (url.startsWith('/api/diagnostics/route-explain') && method === 'POST') {
      return jsonResponse({
        client_ip: '192.168.1.100',
        target: 'youtube.com',
        port: 443,
        protocol: 'tcp',
        matched_section_id: 'sec_proxy',
        matched_section_label: 'Основной прокси',
        matched_section: 'sec_proxy',
        matched_condition_id: '',
        matched_reason: 'rule_set:youtube',
        resolved_outbound: 'proxy-nl',
        selected_outbound: 'proxy-nl',
        dns_strategy: 'fakeip',
        connection_type: 'proxy',
        steps: ['Matched rule_set:youtube', 'Outbound proxy-nl'],
        trace_steps: ['Matched rule_set:youtube', 'Outbound proxy-nl'],
      });
    }
    if (url.startsWith('/api/diagnostics/device-trace')) {
      return jsonResponse({
        ok: true,
        ip: '192.168.1.50',
        device: { custom_name: 'Office-PC', mac: 'aa:bb:cc:dd:ee:01' },
        qos: { active: true, profile: 'priority' },
        matched_sections: [{ id: 'sec_proxy', label: 'Основной прокси' }],
        connections: {
          total: 2,
          tcp_count: 1,
          udp_count: 1,
          by_outbound: { 'proxy-nl': 2 },
          by_outbound_labels: { 'proxy-nl': 'NL Proxy' },
          sample: [
            {
              id: 'dt-1',
              network: 'tcp',
              host: 'docs.example.com',
              outbound: 'proxy-nl',
              outbound_label: 'NL Proxy',
              rule: 'rule_set=docs',
            },
          ],
          error: null,
        },
        events: [{ level: 'info', message: 'Policy synced for 192.168.1.50' }],
      });
    }
    if (url.startsWith('/api/diagnostics/unlock-probe') && method === 'POST') {
      return jsonResponse({
        ok: true,
        services: [
          { service: 'YouTube', category: 'Media', host: 'www.youtube.com', reachable: true, latency_ms: 48 },
        ],
        results: [
          { service: 'YouTube', category: 'Media', host: 'www.youtube.com', reachable: true, latency_ms: 48 },
        ],
      });
    }
    if (url.startsWith('/api/diagnostics/address-check') && method === 'POST') {
      return jsonResponse({
        ok: true,
        results: [
          {
            host: 'example.com',
            ip: '93.184.216.34',
            port: 443,
            tcp: true,
            tls: true,
            ttfb_ms: 52,
            rate_kbps: 4200,
            verdict: 'healthy',
          },
        ],
      });
    }
    if (url.startsWith('/api/diagnostics/support-bundle')) {
      return jsonResponse({
        bundle_version: '2.0.5-beta.8',
        generated_at: 1700000100,
        system: { router_model: 'GL-MT6000' },
      });
    }
    if (url.startsWith('/api/diagnostics/fuzzer') && method === 'POST') {
      return jsonResponse({
        recommended_preset: 'tls_split',
        best_latency_ms: 27,
        strategies: [
          { preset: 'tls_split', label: 'TLS Record Split', success: true, latency_ms: 27 },
          { preset: 'multisplit', label: 'TCP Multi-Split', success: false, latency_ms: 9999 },
        ],
        results: [],
      });
    }
    if (url.startsWith('/api/diagnostics/ai-doctor') && method === 'POST') {
      return jsonResponse({
        ok: true,
        mode: 'local_fallback',
        provider: 'local',
        model: 'rules-v4',
        healthy: false,
        root_cause: 'Задержка DNS-резолвера',
        confidence: 0.85,
        analysis: 'Рекомендуется сбросить кэш DNS и проверить внешний резолвер.',
        tool_trace: [],
        remediation_plan: [
          {
            fix_id: 'flush_dns',
            label: 'Сбросить кэш DNS',
            reason: 'Снижает задержку',
            risk_tier: 'safe',
            advisory_only: false,
          },
        ],
        recommendations: [],
        similar_incidents: [],
        rag_docs: [],
        llm_error: null,
      });
    }
    if (url.startsWith('/api/diagnostics/bugreport')) {
      return textResponse(
        'meta:\n  schema: tachyon-bugreport/v1\nhealthy: true\n',
        'text/yaml; charset=utf-8',
      );
    }
    if (url.startsWith('/api/settings/save') && method === 'POST') {
      return jsonResponse({ ok: true });
    }
    return jsonResponse({ ok: true });
  });
}

class FakeWebSocket {
  static instances: FakeWebSocket[] = [];
  static shouldFail = false;

  readonly url: string;
  onopen: ((ev: Event) => void) | null = null;
  onmessage: ((ev: MessageEvent) => void) | null = null;
  onerror: ((ev: Event) => void) | null = null;
  onclose: ((ev: CloseEvent) => void) | null = null;
  closed = false;

  constructor(url: string) {
    this.url = url;
    FakeWebSocket.instances.push(this);
    if (FakeWebSocket.shouldFail) {
      queueMicrotask(() => {
        if (!this.closed) {
          this.onerror?.(new Event('error'));
          this.onclose?.(new CloseEvent('close'));
        }
      });
    }
  }

  emitOpen() {
    this.onopen?.(new Event('open'));
  }

  emitJson(data: unknown) {
    this.onmessage?.(new MessageEvent('message', { data: JSON.stringify(data) }));
  }

  close() {
    this.closed = true;
  }
}

describe('Analytics: DiagnosticView & MonitoringView', () => {
  beforeEach(async () => {
    await initI18n('ru');
    localStorage.clear();
    seedAppStore();
    FakeWebSocket.instances = [];
    FakeWebSocket.shouldFail = false;
  });

  afterEach(() => {
    closeAllModals();
    for (const toast of [...getToasts()]) {
      dismissToast(toast.id);
    }
    while (mountedRoots.length > 0) {
      const el = mountedRoots.pop()!;
      render(null, el);
      el.remove();
    }
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('renders DiagnosticView with real Rust schemas, fails FakeIP properly, merges DNS backups, and downloads YAML bugreport', async () => {
    const fetchMock = buildDiagnosticsFetchMock({ fakeipOk: false });
    vi.stubGlobal('fetch', fetchMock);

    const origCreateObjectURL = URL.createObjectURL;
    const origRevokeObjectURL = URL.revokeObjectURL;
    const createObjectUrlSpy = vi.fn().mockReturnValue('blob:tachyon-bugreport');
    const revokeObjectUrlSpy = vi.fn();
    Object.defineProperty(URL, 'createObjectURL', {
      configurable: true,
      writable: true,
      value: createObjectUrlSpy,
    });
    Object.defineProperty(URL, 'revokeObjectURL', {
      configurable: true,
      writable: true,
      value: revokeObjectUrlSpy,
    });
    const anchorClickSpy = vi
      .spyOn(HTMLAnchorElement.prototype, 'click')
      .mockImplementation(() => {});

    try {
      const host = mount(
        <div>
          <DiagnosticView navKey="diagnostic" />
          <ModalHost />
          <ToastHost />
        </div>,
      );
      await flushPromises(14);

      // System telemetry strip & real memory/stats/flight/connections fields
      expect(host.querySelector('.tachyon_diagnostic-system-strip')).not.toBeNull();
      expect(host.textContent).toContain('GL-MT6000');
      expect(host.textContent).toContain('42.0 MB'); // rss_bytes
      expect(host.textContent).toContain('128 MB'); // vm_bytes
      expect(host.textContent).toContain('512 MB'); // system_available_bytes
      expect(host.textContent).toContain('elevated'); // pressure_level
      expect(host.textContent).toContain('in:1 · out:2 · u:1 · iu:1'); // /api/core/stats
      expect(host.textContent).toContain('flight-fail.example (tls_timeout)'); // records + status
      expect(host.textContent).toContain('tachyon_connections_active');
      expect(host.textContent).toContain('12500');

      // FakeIP check must report ERROR when fakeip: false, fakeip_v4: false
      const fakeipCard = Array.from(host.querySelectorAll('.tachyon-health-card')).find((el) =>
        el.textContent?.includes('FakeIP'),
      );
      expect(fakeipCard).toBeDefined();
      expect(fakeipCard?.className).toContain('is-error');
      expect(fakeipCard?.textContent).toContain('Ошибка');

      // Doctor finding with quick fix
      expect(host.textContent).toContain('Задержка DNS выше нормы');
      expect(host.textContent).toContain('Сбросить кэш DNS');

      // DNS Benchmark: preserves backup DNS servers and shows engine_dns_check
      clickButton(host, /Бенчмарк DNS/i);
      await flushPromises(6);
      clickButton(host.querySelector('[role="dialog"]')!, /Запустить/i);
      await flushPromises(8);
      const dnsDialog = host.querySelector('[role="dialog"]')!;
      expect(dnsDialog.textContent).toContain('Yandex DNS');
      expect(dnsDialog.textContent).toContain('Проверка DNS ядра');
      expect(dnsDialog.textContent).toContain('9 ms');
      clickButton(dnsDialog, /Применить лучший/i);
      await flushPromises(6);
      expect(fetchMock).toHaveBeenCalledWith(
        '/api/settings/save',
        expect.objectContaining({
          method: 'POST',
          body: JSON.stringify({ dns_servers: ['77.88.8.8', '1.1.1.1', '8.8.8.8'] }),
        }),
      );
      expect(appStore.getState().store?.settings?.dns_servers).toEqual([
        '77.88.8.8',
        '1.1.1.1',
        '8.8.8.8',
      ]);
      closeAllModals();
      await flushPromises(4);

      // Leak Check fetches ipCheck + fakeipCheck and displays both real IP fields
      clickButton(host, /Проверка утечек/i);
      await flushPromises(10);
      const leakDialog = host.querySelector('[role="dialog"]')!;
      expect(leakDialog.textContent).toContain('203.0.113.5');
      expect(leakDialog.textContent).toContain('198.51.100.10');
      expect(leakDialog.textContent).toContain('198.18.0.0/15');
      closeAllModals();
      await flushPromises(4);

      // MTU Scan modal
      clickButton(host, /MTU/i);
      await flushPromises(6);
      clickButton(host.querySelector('[role="dialog"]')!, /Сканировать MTU/i);
      await flushPromises(8);
      expect(host.querySelector('[role="dialog"]')?.textContent).toContain('1420');
      expect(host.querySelector('[role="dialog"]')?.textContent).toContain('1360');
      closeAllModals();
      await flushPromises(4);

      // AI Doctor modal
      clickButton(host, /AI Doctor/i);
      await flushPromises(6);
      clickButton(host.querySelector('[role="dialog"]')!, /Запустить AI Doctor/i);
      await flushPromises(8);
      expect(host.querySelector('[role="dialog"]')?.textContent).toContain('Задержка DNS-резолвера');
      expect(localStorage.getItem('tachyon_ai_doctor_history')).toContain('Задержка DNS-резолвера');
      closeAllModals();
      await flushPromises(4);

      // YAML bugreport download via Blob
      clickButton(host, /баг-репорт/i);
      await flushPromises(8);
      expect(
        fetchMock.mock.calls.some(([url]) => String(url).includes('/api/diagnostics/bugreport')),
      ).toBe(true);
      expect(createObjectUrlSpy).toHaveBeenCalledTimes(1);
      expect(createObjectUrlSpy.mock.calls[0]?.[0]).toBeInstanceOf(Blob);
      expect(anchorClickSpy).toHaveBeenCalledTimes(1);
      expect(revokeObjectUrlSpy).toHaveBeenCalledTimes(1);
    } finally {
      Object.defineProperty(URL, 'createObjectURL', {
        configurable: true,
        writable: true,
        value: origCreateObjectURL,
      });
      Object.defineProperty(URL, 'revokeObjectURL', {
        configurable: true,
        writable: true,
        value: origRevokeObjectURL,
      });
    }
  });

  it('covers Stability, RouteExplain/DeviceTrace, ServiceCheck ({ host }), Support, StrategyFuzzer, and Speedtest polling cleanup', async () => {
    vi.useFakeTimers();
    const fetchMock = buildDiagnosticsFetchMock({ fakeipOk: true, speedtestRunning: true });
    vi.stubGlobal('fetch', fetchMock);

    const host = mount(
      <div>
        <DiagnosticView navKey="diagnostic" />
        <ModalHost />
        <ToastHost />
      </div>,
    );
    await flushPromises(10);

    // Strategy Fuzzer
    clickButton(host, /Подбор стратегии/i);
    await flushPromises(4);
    clickButton(host.querySelector('[role="dialog"]')!, /Запустить подбор/i);
    await flushPromises(6);
    expect(host.querySelector('[role="dialog"]')?.textContent).toContain('tls_split');
    expect(host.querySelector('[role="dialog"]')?.textContent).toContain('27 ms');
    closeAllModals();
    await flushPromises(2);

    // Stability modal (URL Test + TLS Probe + SNI Scan)
    clickButton(host, /Стабильность/i);
    await flushPromises(4);
    const stabDialog = host.querySelector('[role="dialog"]')!;
    clickButton(stabDialog, /Проверить узлы/i);
    await flushPromises(6);
    expect(stabDialog.textContent).toContain('proxy-nl');
    expect(stabDialog.textContent).toContain('44 ms');
    clickButton(stabDialog, /TLS Probe/i);
    clickButton(stabDialog, /Проверить TLS/i);
    await flushPromises(6);
    expect(stabDialog.textContent).toContain('TLSv1.3');
    clickButton(stabDialog, /SNI Scan/i);
    clickButton(stabDialog, /Сканировать SNI/i);
    await flushPromises(6);
    expect(stabDialog.textContent).toContain('www.microsoft.com');
    closeAllModals();
    await flushPromises(2);

    // Route Explain + structured Device Trace (no <pre>)
    clickButton(host, /Трассировка маршрута/i);
    await flushPromises(4);
    const routeDialog = host.querySelector('[role="dialog"]')!;
    clickButton(routeDialog, /Проверить маршрут/i);
    await flushPromises(6);
    expect(routeDialog.textContent).toContain('rule_set:youtube');
    clickButton(routeDialog, /Трассировка устройства/i);
    clickButton(routeDialog, /Проверить маршрут/i);
    await flushPromises(6);
    expect(routeDialog.querySelector('pre')).toBeNull();
    expect(routeDialog.textContent).toContain('Office-PC');
    expect(routeDialog.textContent).toContain('NL Proxy');
    expect(routeDialog.textContent).toContain('docs.example.com');
    closeAllModals();
    await flushPromises(2);

    // Service Check (unlock-probe + address-check with { host } payload & structured table)
    clickButton(host, /Проверка сервисов/i);
    await flushPromises(4);
    const svcDialog = host.querySelector('[role="dialog"]')!;
    clickButton(svcDialog, /Проверить сервисы/i);
    await flushPromises(6);
    expect(svcDialog.textContent).toContain('YouTube');
    clickButton(svcDialog, /Проверить адрес/i);
    await flushPromises(6);
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/diagnostics/address-check',
      expect.objectContaining({
        method: 'POST',
        body: JSON.stringify({ host: 'example.com' }),
      }),
    );
    expect(svcDialog.querySelector('pre')).toBeNull();
    expect(svcDialog.textContent).toContain('93.184.216.34');
    expect(svcDialog.textContent).toContain('healthy');
    closeAllModals();
    await flushPromises(2);

    // Support modal (Support Bundle + Blackbox capture)
    clickButton(host, /Пакет поддержки/i);
    await flushPromises(4);
    const supDialog = host.querySelector('[role="dialog"]')!;
    clickButton(supDialog, /Собрать Support Bundle/i);
    await flushPromises(6);
    expect(supDialog.textContent).toContain('2.0.5-beta.8');
    clickButton(supDialog, /Снять Blackbox/i);
    await flushPromises(6);
    expect(
      fetchMock.mock.calls.some(([url]) => String(url).includes('/api/diagnostics/blackbox/capture')),
    ).toBe(true);
    closeAllModals();
    await flushPromises(2);

    // Speedtest modal polling & cleanup on close
    clickButton(host, /Замер скорости/i);
    await flushPromises(4);
    clickButton(host.querySelector('[role="dialog"]')!, /Запустить замер/i);
    await flushPromises(6);
    await act(async () => {
      vi.advanceTimersByTime(750);
    });
    await flushPromises(6);
    expect(host.querySelector('[role="dialog"]')?.textContent).toContain('142.3 Mbps');
    const pollsBeforeClose = fetchMock.mock.calls.filter(([url]) =>
      String(url).includes('/api/diagnostics/speedtest/status'),
    ).length;
    closeAllModals();
    await flushPromises(2);
    await act(async () => {
      vi.advanceTimersByTime(5000);
    });
    const pollsAfterClose = fetchMock.mock.calls.filter(([url]) =>
      String(url).includes('/api/diagnostics/speedtest/status'),
    ).length;
    expect(pollsAfterClose).toBe(pollsBeforeClose);
  });

  it('hides AI Doctor and Strategy Fuzzer in light edition / disabled capabilities', async () => {
    seedAppStore({
      edition: 'light',
      capabilities: { ai_doctor: false, fuzzer: false, adguard_hosts: false },
    });
    vi.stubGlobal('fetch', buildDiagnosticsFetchMock({ fakeipOk: true }));

    const host = mount(
      <div>
        <DiagnosticView navKey="diagnostic" />
        <ModalHost />
      </div>,
    );
    await flushPromises(10);

    expect(host.textContent).not.toContain('AI Doctor');
    expect(host.textContent).not.toContain('Подбор стратегии');
    expect(host.textContent).toContain('Бенчмарк DNS');
  });

  it('renders MonitoringView over WS with Closed tab, Close all, accurate close-filtered, Core Logs REST fallback, and cleanup', async () => {
    vi.stubGlobal('WebSocket', FakeWebSocket as unknown as typeof WebSocket);

    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = (init?.method || 'GET').toUpperCase();
      if (url.startsWith('/api/core/connections/close-filtered') && method === 'POST') {
        return jsonResponse({ ok: true, matched: 1, closed: 1 });
      }
      if (url.startsWith('/api/core/connections/close') && method === 'POST') {
        return jsonResponse({ ok: true });
      }
      if (url.startsWith('/api/core/connections')) {
        return jsonResponse({
          connections: [],
          clash: { connections: [], downloadTotal: 0, uploadTotal: 0 },
          conntrack: [],
          honeypot_hits: [],
        });
      }
      if (url.startsWith('/api/dns/block-stats')) {
        return jsonResponse({
          ok: true,
          period: '24h',
          generated_at: 1700000100,
          total_blocked: 42,
          unique_clients: 1,
          unique_domains: 1,
          clients: [
            {
              client_ip: '192.168.1.50',
              client_name: 'Workstation',
              blocked_count: 42,
              unique_domains: 1,
              last_seen: 1700000100,
              top_domains: [],
            },
          ],
          top_domains: [
            {
              domain: 'tracker.example.net',
              count: 42,
              matched_rule: '||tracker.example.net^',
              list_source: 'adguard-base',
              last_seen: 1700000100,
            },
          ],
          top_rules: [],
          top_lists: [],
          recent_events: [],
        });
      }
      if (url.startsWith('/api/agent/v1/logs')) {
        return jsonResponse({
          logs: ['INFO core started', 'WARN retry dns'],
          events: [],
        });
      }
      return jsonResponse({ ok: true });
    });
    vi.stubGlobal('fetch', fetchMock);

    const host = mount(
      <div>
        <MonitoringView navKey="monitoring" />
        <ToastHost />
      </div>,
    );
    await flushPromises(6);

    const connWs = FakeWebSocket.instances.find((ws) =>
      ws.url.includes('/api/core/ws/connections'),
    );
    expect(connWs).toBeDefined();

    act(() => {
      connWs!.emitOpen();
      connWs!.emitJson({
        downloadTotal: 300000,
        uploadTotal: 40000,
        connections: [
          {
            id: 'conn-yt-1',
            metadata: {
              network: 'tcp',
              sourceIP: '192.168.1.50',
              destinationIP: '142.250.74.14',
              destinationPort: '443',
              host: 'www.youtube.com',
            },
            chains: ['proxy-nl', 'sec_proxy'],
            rule: 'rule_set=youtube',
            download: 204800,
            upload: 24576,
            start: new Date(Date.now() - 12000).toISOString(),
          },
          {
            id: 'conn-gh-2',
            metadata: {
              network: 'udp',
              sourceIP: '192.168.1.60',
              destinationIP: '140.82.121.4',
              destinationPort: '443',
              host: 'github.com',
            },
            chains: ['direct-out'],
            rule: 'final=direct',
            download: 8192,
            upload: 4096,
            start: new Date(Date.now() - 5000).toISOString(),
          },
        ],
      });
    });
    await flushPromises(4);

    // Filter by rule string -> close-filtered sends `section`, NOT `host`, and prunes matched conn
    const searchInput = host.querySelector('input[type="search"]') as HTMLInputElement;
    setInputValue(searchInput, 'rule_set=youtube');
    await flushPromises(4);
    clickButton(host, /Закрыть отфильтрованные/i);
    await flushPromises(6);
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/core/connections/close-filtered',
      expect.objectContaining({
        method: 'POST',
        body: JSON.stringify({ section: 'rule_set=youtube' }),
      }),
    );

    // Clear search -> github.com remains active, www.youtube.com moved to Closed
    setInputValue(searchInput, '');
    await flushPromises(4);
    expect(host.textContent).not.toContain('www.youtube.com');
    expect(host.textContent).toContain('github.com');

    // Close all sends POST /api/core/connections/close with { id: '' }
    clickButton(host, /Закрыть все/i);
    await flushPromises(6);
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/core/connections/close',
      expect.objectContaining({
        method: 'POST',
        body: JSON.stringify({ id: '' }),
      }),
    );

    // Closed tab shows both closed connections
    clickButton(host, /Закрытые/i);
    await flushPromises(4);
    expect(host.textContent).toContain('www.youtube.com');
    expect(host.textContent).toContain('github.com');

    // DNS Journal tab
    clickButton(host, /Журнал DNS/i);
    await flushPromises(8);
    expect(host.textContent).toContain('tracker.example.net');
    expect(host.textContent).toContain('42');

    // Core Logs tab falls back to REST when WS fails
    FakeWebSocket.shouldFail = true;
    clickButton(host, /Логи ядра/i);
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushPromises(8);
    expect(host.textContent).toContain('INFO core started');
    expect(host.textContent).toContain('WARN retry dns');

    // Unmount cleans up WebSocket
    const root = mountedRoots.pop()!;
    act(() => {
      render(null, root);
    });
    root.remove();
    expect(connWs!.closed).toBe(true);
  });

  it('falls back to REST polling when WebSocket fails and clears poll timer on unmount', async () => {
    vi.useFakeTimers();
    FakeWebSocket.shouldFail = true;
    vi.stubGlobal('WebSocket', FakeWebSocket as unknown as typeof WebSocket);

    let pollCount = 0;
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.startsWith('/api/core/connections')) {
        pollCount += 1;
        return jsonResponse({
          connections: [
            {
              id: 'flat-1',
              source: 'conntrack',
              network: 'tcp',
              src_ip: '192.168.1.99',
              dst_ip: '1.1.1.1',
              dst_port: 443,
              host: 'fallback-host.example',
              outbound: 'direct-out',
              rule: 'nf_conntrack',
              upload: 512,
              download: 1024,
            },
          ],
          clash: { connections: [], downloadTotal: 1024, uploadTotal: 512 },
          conntrack: [],
          honeypot_hits: [],
        });
      }
      return jsonResponse({ ok: true });
    });
    vi.stubGlobal('fetch', fetchMock);

    const host = mount(<MonitoringView navKey="monitoring" />);
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushPromises(8);

    expect(pollCount).toBeGreaterThanOrEqual(1);
    expect(host.textContent).toContain('fallback-host.example');

    const root = mountedRoots.pop()!;
    act(() => {
      render(null, root);
    });
    root.remove();

    const pollsAfterUnmount = pollCount;
    await act(async () => {
      vi.advanceTimersByTime(10000);
    });
    expect(pollCount).toBe(pollsAfterUnmount);
  });
});
