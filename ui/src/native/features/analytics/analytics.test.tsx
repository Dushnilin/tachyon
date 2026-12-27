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

function seedAppStore() {
  appStore.setState({
    edition: 'full',
    capabilities: {
      edition: 'full',
      ai_doctor: true,
      fuzzer: true,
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
    bootstrap: {
      version: '2.0.5-beta.8',
      edition: 'full',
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
        sections: [
          { id: 'sec_proxy', label: 'Основной прокси', enabled: true },
        ],
        settings: {
          dns_servers: ['1.1.1.1'],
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

function buildDiagnosticsFetchMock() {
  return vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    const method = (init?.method || 'GET').toUpperCase();

    if (url.startsWith('/api/core/memory-trim') && method === 'POST') {
      return jsonResponse({ ok: true });
    }
    if (url.startsWith('/api/core/memory')) {
      return jsonResponse({
        inuse: 32 * 1024 * 1024,
        oslimit: 128 * 1024 * 1024,
        rss_bytes: 40 * 1024 * 1024,
        goroutines: 42,
        pressure_level: 'normal',
      });
    }
    if (url.startsWith('/api/core/metrics')) {
      return textResponse(
        '# HELP tachyon_connections_active Active connections\ntachyon_connections_active 17\ntachyon_traffic_rx_bytes_total 1048576\ntachyon_traffic_tx_bytes_total 524288\n',
        'text/plain; version=0.0.4; charset=utf-8',
      );
    }
    if (url.startsWith('/api/core/stats')) {
      return jsonResponse({
        ok: true,
        active_connections: 17,
        upload_total: 524288,
        download_total: 1048576,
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
        ok: true,
        count: 1,
        entries: [{ ts: 1700000000, host: 'example.com', outbound: 'proxy-de', error: 'timeout' }],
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
        ips: ['10.20.0.12'],
        fakeip: true,
        latency_ms: 14,
      });
    }
    if (url.startsWith('/api/diagnostics/fakeip-check')) {
      return jsonResponse({
        ok: true,
        fakeip_enabled: true,
        v4_ok: true,
        exit_ip: '198.51.100.10',
        aaaa_suppressed: true,
      });
    }
    if (url.startsWith('/api/diagnostics/core-health')) {
      return jsonResponse({
        ok: true,
        healthy: true,
        uptime_secs: 7265,
        status: 'ok',
      });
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
        recommended: '1.1.1.1',
        results: [
          { server: '1.1.1.1', protocol: 'Cloudflare DoH (1.1.1.1)', latency_ms: 18, reachable: true },
          { server: '8.8.8.8', protocol: 'Google DoH (8.8.8.8)', latency_ms: 34, reachable: true },
        ],
        engine_dns_check: { ok: true },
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
    if (url.startsWith('/api/diagnostics/ip-check')) {
      return jsonResponse({
        ok: true,
        direct_ip: '203.0.113.5',
        proxy_ip: '198.51.100.10',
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

  it('renders DiagnosticView telemetry strip, 3-pane workbench, health checks, modals and downloads YAML bugreport', async () => {
    const fetchMock = buildDiagnosticsFetchMock();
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
    await flushPromises(12);

    // System telemetry strip & 3-pane workbench
    expect(host.querySelector('.tachyon_diagnostic-system-strip')).not.toBeNull();
    expect(host.textContent).toContain('GL-MT6000');
    expect(host.querySelector('.tachyon_diagnostic-workbench')).not.toBeNull();
    expect(host.textContent).toContain('tachyon_connections_active');
    expect(host.textContent).toContain('12500');

    // Health checks ran automatically and show Doctor finding with quick fix
    expect(host.textContent).toContain('Задержка DNS выше нормы');
    expect(host.textContent).toContain('Сбросить кэш DNS');

    // Re-run health checks explicitly
    clickButton(host, /Запустить проверку/i);
    await flushPromises(8);
    expect(
      fetchMock.mock.calls.some(([url]) => String(url).includes('/api/diagnostics/dns-check')),
    ).toBe(true);
    expect(
      fetchMock.mock.calls.some(([url]) => String(url).includes('/api/diagnostics/fakeip-check')),
    ).toBe(true);
    expect(
      fetchMock.mock.calls.some(([url]) => String(url).includes('/api/diagnostics/core-health')),
    ).toBe(true);

    // Open DNS Benchmark modal and run benchmark
    clickButton(host, /Бенчмарк DNS/i);
    await flushPromises(6);
    expect(host.querySelector('[role="dialog"]')?.textContent).toContain('DNS');
    clickButton(host.querySelector('[role="dialog"]')!, /Запустить/i);
    await flushPromises(8);
    expect(host.querySelector('[role="dialog"]')?.textContent).toContain('Cloudflare DoH');
    expect(host.querySelector('[role="dialog"]')?.textContent).toContain('18');
    closeAllModals();
    await flushPromises(4);

    // Open Leak Check modal
    clickButton(host, /Проверка утечек/i);
    await flushPromises(8);
    expect(host.querySelector('[role="dialog"]')?.textContent).toContain('198.18.0.0/15');
    expect(host.querySelector('[role="dialog"]')?.textContent).toContain('Защита FakeIP');
    closeAllModals();
    await flushPromises(4);

    // Open MTU Scan modal
    clickButton(host, /MTU/i);
    await flushPromises(6);
    clickButton(host.querySelector('[role="dialog"]')!, /Сканировать MTU/i);
    await flushPromises(8);
    expect(host.querySelector('[role="dialog"]')?.textContent).toContain('1420');
    expect(host.querySelector('[role="dialog"]')?.textContent).toContain('1360');
    closeAllModals();
    await flushPromises(4);

    // Open AI Doctor modal and run analysis
    clickButton(host, /AI Doctor/i);
    await flushPromises(6);
    clickButton(host.querySelector('[role="dialog"]')!, /Запустить AI Doctor/i);
    await flushPromises(8);
    expect(host.querySelector('[role="dialog"]')?.textContent).toContain('Задержка DNS-резолвера');
    expect(localStorage.getItem('tachyon_ai_doctor_history')).toContain('Задержка DNS-резолвера');
    closeAllModals();
    await flushPromises(4);

    // Download YAML bugreport via Blob
    clickButton(host, /баг-репорт/i);
    await flushPromises(8);
    expect(
      fetchMock.mock.calls.some(([url]) => String(url).includes('/api/diagnostics/bugreport')),
    ).toBe(true);
    expect(createObjectUrlSpy).toHaveBeenCalledTimes(1);
    const blobArg = createObjectUrlSpy.mock.calls[0]?.[0] as Blob;
    expect(blobArg).toBeInstanceOf(Blob);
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

  it('renders MonitoringView over WS, filters, switches tabs, closes single & filtered connections, and cleans up', async () => {
    vi.stubGlobal('WebSocket', FakeWebSocket as unknown as typeof WebSocket);

    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = (init?.method || 'GET').toUpperCase();
      if (url.startsWith('/api/core/connections/close-filtered') && method === 'POST') {
        return jsonResponse({ ok: true, closed: 1 });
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
          unique_clients: 2,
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
          logs: ['INFO core started'],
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
              inbound: 'tproxy-in',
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
              inbound: 'tproxy-in',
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

    expect(host.textContent).toContain('www.youtube.com');
    expect(host.textContent).toContain('github.com');

    // Filter by search string
    const searchInput = host.querySelector('input[type="search"]') as HTMLInputElement;
    expect(searchInput).not.toBeNull();
    setInputValue(searchInput, 'youtube');
    await flushPromises(4);
    expect(host.textContent).toContain('www.youtube.com');
    expect(host.textContent).not.toContain('github.com');

    // Close single connection
    const closeRowBtn = host.querySelector(
      'button[data-close-conn="conn-yt-1"]',
    ) as HTMLButtonElement;
    expect(closeRowBtn).not.toBeNull();
    act(() => {
      closeRowBtn.click();
    });
    await flushPromises(6);
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/core/connections/close',
      expect.objectContaining({
        method: 'POST',
        body: JSON.stringify({ id: 'conn-yt-1' }),
      }),
    );

    // Close filtered connections (search='youtube' => host filter)
    clickButton(host, /Закрыть отфильтрованные/i);
    await flushPromises(6);
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/core/connections/close-filtered',
      expect.objectContaining({
        method: 'POST',
        body: expect.stringContaining('"host":"youtube"'),
      }),
    );

    // Clear search and switch tabs: Домены (only github.com remains after closing conn-yt-1) -> Журнал DNS
    setInputValue(searchInput, '');
    await flushPromises(4);
    clickButton(host, /Домены/i);
    await flushPromises(4);
    expect(host.textContent).not.toContain('www.youtube.com');
    expect(host.textContent).toContain('github.com');

    clickButton(host, /Журнал DNS/i);
    await flushPromises(8);
    expect(
      fetchMock.mock.calls.some(([url]) => String(url).includes('/api/dns/block-stats')),
    ).toBe(true);
    expect(host.textContent).toContain('tracker.example.net');
    expect(host.textContent).toContain('42');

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
