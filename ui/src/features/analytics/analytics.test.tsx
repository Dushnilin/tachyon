import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { endpoints } from '../../api/endpoints';
import { ModalHost } from '../../components/Modal';
import { ToastHost } from '../../components/ToastHost';
import { initI18n } from '../../i18n';
import { appStore } from '../../store/appStore';
import { closeAllModals } from '../../store/modalStore';
import { dismissToast, getToasts } from '../../store/toastStore';
import DiagnosticView from './diagnostic/DiagnosticView';
import { HealthChecksPanel } from './diagnostic/HealthChecksPanel';
import { ConnectionsTable } from './monitoring/ConnectionsTable';
import { DnsJournalTable } from './monitoring/DnsJournalTable';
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

async function waitForDialog(root: ParentNode, maxTries = 30): Promise<HTMLElement> {
  for (let i = 0; i < maxTries; i++) {
    const dlg = root.querySelector('[role="dialog"]') as HTMLElement | null;
    if (dlg) return dlg;
    await act(async () => {
      if (vi.isFakeTimers()) {
        await vi.advanceTimersByTimeAsync(10);
      } else {
        await new Promise((r) => setTimeout(r, 15));
      }
    });
    await flushPromises(4);
  }
  throw new Error('Dialog did not appear in time');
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
    if (url.startsWith('/api/diagnostics/dns-available')) {
      return jsonResponse({
        dns_type: 'doh',
        dns_server: 'cloudflare-dns.com/dns-query',
        dns_status: 1,
        dns_server_count: 2,
        dns_server_index: 0,
        bootstrap_dns_server: '1.1.1.1',
        bootstrap_dns_status: 1,
        bootstrap_dns_server_count: 2,
        bootstrap_dns_server_index: 0,
        dns_on_router: 1,
        dhcp_config_status: 1,
        dont_touch_dhcp: 0,
        dns_path_classification: 'ok',
        fakeip_collision: false,
      });
    }
    if (url.startsWith('/api/diagnostics/core-check')) {
      return jsonResponse({
        tachyon_core_installed: 1,
        tachyon_core_version_ok: 1,
        tachyon_core_service_exist: 1,
        tachyon_core_autostart_disabled: 1,
        tachyon_core_process_running: 1,
        tachyon_core_ports_listening: 1,
        tachyon_core_version: '0.7.8-beta.11',
        tachyon_core_bin_path: '/usr/bin/tachyon-core',
        tachyon_core_init_path: '/etc/init.d/tachyon-core',
        tachyon_core_listen_ports: '53, 1602, 9090',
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
    if (url.startsWith('/api/diagnostics/doctor/fix') && method === 'POST') {
      return jsonResponse({
        fixed: [],
        failed: [
          {
            ok: false,
            fix_id: 'switch_dns_doh',
            risk_tier: 'config_change',
            dry_run: false,
            message: 'Откат DNS из-за сбоя проверки',
            before_healthy: false,
            after_healthy: false,
            before_findings: 1,
            after_findings: 1,
            rolled_back: true,
            cooldown_blocked: false,
            duration_ms: 210,
          },
        ],
        skipped_needs_confirmation: [],
        advisory_only: [],
        final_report: {
          healthy: false,
          checks_total: 10,
          checks_passed: 9,
          summary: 'План завершён: 1 сбой',
          pipeline_nodes: [],
          findings: [
            {
              id: 'f-after',
              severity: 'warn',
              subsystem: 'dns',
              title: 'Задержка DNS после плана',
              detail: 'Требуется DoH',
              quick_fix_id: 'switch_dns_doh',
              quick_fix_label: 'Переключить на DoH',
              risk_tier: 'config_change',
            },
          ],
          report: 'doctor plan final report text',
        },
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
    if (url.startsWith('/api/dns/benchmark/start') && method === 'POST') {
      return jsonResponse({ success: true, running: true });
    }
    if (url.startsWith('/api/dns/benchmark/stop') && method === 'POST') {
      return jsonResponse({ success: true, running: false });
    }
    if (url.startsWith('/api/dns/benchmark/apply') && method === 'POST') {
      return jsonResponse({
        success: true,
        recommendation: {
          dns_type: 'doh',
          dns_upstream_mode: 'parallel',
          dns_server: ['https://dns.yandex.net/dns-query'],
          bootstrap_dns_server: ['77.88.8.8'],
          dns_fallback_server: ['1.1.1.1'],
          reason: 'Lowest latency across UDP/DoH probes',
        },
      });
    }
    if (url.startsWith('/api/dns/benchmark/status')) {
      return jsonResponse({
        success: true,
        running: false,
        completed: true,
        finished_at: 1700000200,
        progress: 100,
        current_server: '',
        results: [
          {
            id: 'yandex',
            provider: 'Yandex DNS',
            tag: 'ru',
            type: 'doh',
            address: 'https://dns.yandex.net/dns-query',
            latency: 11,
            lossPct: 0,
            status: 'excellent',
          },
          {
            id: 'timeout-srv',
            provider: 'Slow Resolver',
            tag: 'ext',
            type: 'udp',
            address: '198.51.100.53',
            latency: -1,
            lossPct: 100,
            status: 'failed',
          },
        ],
        recommendation: {
          dns_type: 'doh',
          dns_upstream_mode: 'parallel',
          dns_server: ['https://dns.yandex.net/dns-query'],
          bootstrap_dns_server: ['77.88.8.8'],
          dns_fallback_server: ['1.1.1.1'],
          reason: 'Lowest latency across UDP/DoH probes',
        },
      });
    }
    if (url.startsWith('/api/bootstrap')) {
      return jsonResponse({
        version: '2.0.5-beta.8',
        edition: 'full',
        store: {
          sections: [{ id: 'sec_proxy', label: 'Основной прокси', enabled: true }],
          settings: {
            dns_type: 'doh',
            dns_servers: ['https://dns.yandex.net/dns-query'],
          },
        },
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
    if (url.startsWith('/api/diagnostics/leak-check/start') && method === 'POST') {
      return jsonResponse({ success: true, job_id: 'leak-1', status: 'running', running: true, progress: 20, stage: 'ip' });
    }
    if (url.startsWith('/api/diagnostics/leak-check/status')) {
      return jsonResponse({
        success: true,
        job_id: 'leak-1',
        status: 'done',
        running: false,
        progress: 100,
        stage: 'done',
        data: {
          mode: 'plus',
          ip_leak: {
            proxy_online: true,
            leaked: false,
            direct_ip: '203.0.113.5',
            direct_country: 'RU',
            direct_isp: 'ISP-Direct',
            proxy_ip: '198.51.100.10',
            proxy_country: 'NL',
            proxy_org: 'EdgeNet',
          },
          ipv6_leak: { direct_ipv6: '', proxy_ipv6: '', ipv6_leaked: false, ipv6_leak_guard: true },
          dns_leak: {
            leaked: false,
            verdict: 'ok',
            dns_servers: [{ ip: '1.1.1.1', country: 'US', organization: 'Cloudflare Edge', type: 'doh', is_isp: false, is_public: true }],
            direct_dns_servers: [],
            router_dns_servers: [],
            wan_dns_capture: { interface: 'eth0', queries: 0, status: 'not_observed' },
            doh_tls_probe: { server: 'https://dns.quad9.net/dns-query', status: 'verified' },
            configured_dns: [{ tag: 'dns-main', server: 'dns.quad9.net', protocol: 'https', encrypted: true }],
          },
        },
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
    if (url.startsWith('/api/network/interfaces')) {
      return jsonResponse({
        raw_leases: [
          { ipaddr: '192.168.1.50', macaddr: 'aa:bb:cc:dd:ee:01', hostname: 'LivingRoom-TV' },
        ],
        host_hints: {},
      });
    }
    if (url.startsWith('/api/devices/bypass') && method === 'POST') {
      return jsonResponse({ success: true, ok: true, mode: 'direct', ip: '192.168.1.50' });
    }
    if (url.startsWith('/api/fuzzer/strategies')) {
      return jsonResponse({ success: true, available_engines: { desync: true } });
    }
    if (url.startsWith('/api/fuzzer/device-profiles')) {
      return jsonResponse({
        success: true,
        profiles: [
          { id: 'auto', name: 'Авто', description: 'Универсальный профиль' },
          { id: 'smart_tv', name: 'Smart TV', description: 'Без QUIC' },
        ],
      });
    }
    if (url.startsWith('/api/fuzzer/detect-dpi') && method === 'POST') {
      return jsonResponse({
        type: 'sni_filter',
        confidence: 92,
        summary: 'Detected ClientHello reset on transit node',
      });
    }
    if (url.startsWith('/api/fuzzer/patterns/reset') && method === 'POST') {
      return jsonResponse({
        success: true,
        patterns: {
          desync: {
            modes: ['fake_split', 'tlsrec'],
            split_poses: ['midsld'],
            fake_ttls: [4],
            fake_snis: ['ya.ru'],
            repeats: [2],
            split_delays: [1],
            udp_fakes: [false],
          },
          custom_strategies: [],
        },
      });
    }
    if (url.startsWith('/api/fuzzer/patterns') && method === 'POST') {
      return jsonResponse({ success: true });
    }
    if (url.startsWith('/api/fuzzer/patterns')) {
      return jsonResponse({
        success: true,
        patterns: {
          desync: {
            modes: ['fake_split', 'tlsrec'],
            split_poses: ['midsld', 'sni'],
            fake_ttls: [3, 4],
            fake_snis: ['www.google.com'],
            repeats: [1, 2],
            split_delays: [1],
            udp_fakes: [true, false],
          },
          custom_strategies: [],
        },
      });
    }
    if (url.startsWith('/api/fuzzer/start') && method === 'POST') {
      return jsonResponse({ success: true, job_id: 'fz-1' });
    }
    if (url.startsWith('/api/fuzzer/stop') && method === 'POST') {
      return jsonResponse({ success: true, running: false });
    }
    if (url.startsWith('/api/fuzzer/apply') && method === 'POST') {
      return jsonResponse({ success: true });
    }
    if (url.startsWith('/api/fuzzer/status')) {
      return jsonResponse({
        success: true,
        job_id: 'fz-1',
        running: false,
        progress_pct: 100,
        phase: 'completed',
        current_strategy: {
          id: 's1',
          name: 'TLS Record Split',
          engine: 'desync',
          args: '--mode=tlsrec --split-pos=midsld',
          description: 'Split TLS record at midsld',
        },
        dpi_detection: { type: 'sni_filter', confidence: 92 },
        best_strategy: {
          id: 's1',
          name: 'TLS Record Split',
          engine: 'desync',
          args: '--mode=tlsrec --split-pos=midsld',
          success: true,
          ttfb_ms: 27,
          speed_kbps: 4096,
          score: 98,
        },
        results: [
          {
            id: 's1',
            name: 'TLS Record Split',
            engine: 'desync',
            args: '--mode=tlsrec --split-pos=midsld',
            success: true,
            ttfb_ms: 27,
            jitter_ms: 3,
            speed_kbps: 4096,
            data_bytes: 65536,
            score: 98,
            passed_endpoints: 2,
            total_endpoints: 2,
            sub_probes: [
              { target_name: 'web', success: true, ttfb_ms: 27 },
              { target_name: 'cdn', success: true, ttfb_ms: 31 },
            ],
          },
          {
            id: 's2',
            name: 'TCP Multi-Split',
            engine: 'desync',
            args: '--mode=split',
            success: false,
            ttfb_ms: 0,
            speed_kbps: 0,
            score: 0,
            error: 'timeout',
          },
        ],
      });
    }
    if (url.startsWith('/api/fuzzer/inspect/start') && method === 'POST') {
      return jsonResponse({ success: true, running: true });
    }
    if (url.startsWith('/api/fuzzer/inspect/stop') && method === 'POST') {
      return jsonResponse({ success: true, running: false });
    }
    if (url.startsWith('/api/fuzzer/inspect/status')) {
      return jsonResponse({
        success: true,
        running: false,
        completed: 3,
        total: 4,
        current_line: 'checking target 3/4',
        progress_lines: ['probe 1/4 ok', 'probe 2/4 ok'],
        summary: {
          desync_verdict: 'confirmed_100',
          verdict_summary: 'Route stabilized across 2 consecutive runs',
          total_targets: 4,
          ok_plain: 1,
          solved_by_desync: 3,
          needs_tunnel: 0,
          skipped_dns: 0,
          raw_sockets: true,
          mem_available_mb: 320,
        },
        recommendation: {
          quic_action: 'keep',
          primary_strategy: 'fake_split_midsld',
          primary_apply_args: '--mode=fake_split --split-pos=midsld',
          secondary_apply_args: '--mode=tlsrec --split-pos=sni',
        },
        recommended_protocols: [
          {
            name: 'VLESS Reality',
            probability_pct: 95,
            transport: 'tcp/443',
            tier: 'top',
            reason: 'Matches standard TLS handshake profile',
            hint: 'Primary recommendation',
          },
        ],
      });
    }
    if (url.startsWith('/api/fuzzer/ai-synthesize') && method === 'POST') {
      return jsonResponse({
        success: true,
        custom_file: '/tmp/ai_synth.json',
        analysis: 'Synthesized 3 split/tlsrec candidates',
      });
    }
    if (url.startsWith('/api/fuzzer/history/clear') && method === 'POST') {
      return jsonResponse({ success: true });
    }
    if (url.startsWith('/api/fuzzer/history')) {
      return jsonResponse({
        success: true,
        entries: [
          {
            timestamp: 1700000000,
            target: 'youtube_suite',
            filter_diagnosis: {
              class_label: 'Селективная фильтрация TLS 1.3 по SNI',
              filter_class: 'sni',
              transport_class: 'sni',
            },
            best_strategy: { name: 'TLS Record Split', score: 98 },
            working_count: 3,
            total_tested: 5,
          },
        ],
      });
    }
    if (url.startsWith('/api/diagnostics/desync/scoreboard')) {
      return jsonResponse({
        fuzzer_summary: { best_strategy: { preset: 'fake_split', split_pos: 'midsld', seqovl: 4, tlsrec: true } },
        rows: [
          {
            source: 'auto',
            target: 'www.youtube.com',
            recipe: 'fake_split midsld',
            wins: 12,
            fails: 1,
            latency_ms: 28,
            healthy: true,
          },
        ],
      });
    }
    if (url.startsWith('/api/diagnostics/remediation/execute') && method === 'POST') {
      const body = init?.body ? JSON.parse(String(init.body)) : {};
      if (body.dry_run) {
        return jsonResponse({
          ok: true,
          dry_run: true,
          results: [
            {
              ok: true,
              fix_id: body.steps?.[0]?.fix_id || 'patch',
              dry_run: true,
              message: 'Предварительный просмотр',
              preview: {
                changes: [{ path: 'settings.dns_type', label: 'DNS type', before: 'udp', after: 'doh' }],
                restart_impact: 'hot_reload',
                writes_flash: true,
              },
            },
          ],
        });
      }
      return jsonResponse({
        ok: false,
        dry_run: false,
        results: [
          {
            ok: false,
            fix_id: body.steps?.[0]?.fix_id || 'patch',
            risk_tier: 'config_change',
            status: 'rolled_back',
            rolled_back: true,
            before_findings: 1,
            after_findings: 1,
            message: 'Откат DNS из-за сбоя проверки',
          },
        ],
      });
    }
    if (url.startsWith('/api/diagnostics/ai-chat') && method === 'POST') {
      return jsonResponse({
        ok: true,
        mode: 'local_fallback',
        answer: '### Диагноз\n- **Причина:** `dns` перегружен',
        llm_error: 'timeout',
        tool_trace: [{ tool: 'get_flight', duration_ms: 12, summary: '2 failures' }],
        remediation_plan: [],
      });
    }
    if (url.startsWith('/api/diagnostics/ai-doctor/last')) {
      return jsonResponse({ status: 'idle' });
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
        analysis: '### Диагноз\n- **Причина:** `dns` перегружен\n```sh\necho ok\n```',
        llm_error: 'timeout',
        tool_trace: [],
        remediation_plan: [
          {
            fix_id: 'flush_dns',
            label: 'Сбросить кэш DNS',
            reason: 'Снижает задержку',
            risk_tier: 'safe',
            advisory_only: false,
          },
          {
            fix_id: 'switch_dns_doh',
            label: 'Переключить DNS на DoH',
            reason: 'Обновляет конфигурацию DNS',
            risk_tier: 'config_change',
            advisory_only: false,
          },
        ],
        recommendations: [],
        similar_incidents: [],
        rag_docs: [],
      });
    }
    if (url.startsWith('/api/core/telemetry-snapshot')) {
      return jsonResponse({
        success: true,
        memory: {
          rss_bytes: 42 * 1024 * 1024,
          vm_bytes: 128 * 1024 * 1024,
          system_available_bytes: 512 * 1024 * 1024,
          total_ram_mb: 1024,
          pressure_level: 'elevated',
          under_pressure: true,
          connections: { active_connections: 14, device_buckets: 6 },
          dns: { cache_entries: 320, reverse_entries: 45, fakeip_entries: 128 },
        },
        traffic: {
          upload_bps: 128 * 1024,
          download_bps: 512 * 1024,
          upload_total: 524288,
          download_total: 1048576,
          proxied_upload: 300000,
          proxied_download: 800000,
          direct_upload: 224288,
          direct_download: 248576,
          total_devices: 8,
          active_connections: 14,
          history: [[64000, 256000], [128000, 512000]],
        },
        protocols: { tcp: 10, udp: 2, quic: 2 },
        outbounds: [
          { tag: 'sel-sec_proxy', display_name: 'NL Proxy', active_connections: 8, download: 700000, upload: 200000, recent_hits: 15 },
        ],
        failover: {
          any_on_backup: true,
          groups: [
            { tag: 'bal-main-prio', display_name: 'Main Failover', mode: 'failover', current: 'backup-de', current_display_name: 'DE Backup', on_backup: true, current_rtt_ms: 48, primary_failures: 2, primary_quarantine_rem_s: 30 },
          ],
        },
        leak: {
          ipv4: { outbound: 'direct-out', outbound_display_name: 'Прямой IPv4' },
          ipv6: { outbound: 'block', outbound_display_name: 'Блок IPv6', leak_risk: false },
          webrtc_stun: { outbound: 'proxy-nl', is_direct: false, leak_risk: false },
          dns: { engine_enabled: true },
        },
        flight: {
          count: 3,
          entries: [
            { id: 1, network: 'tcp', host: 'flight-fail.example', outbound: 'proxy-de', duration_ms: 210, download: 0, upload: 0, status: 'tls_timeout' },
          ],
        },
      });
    }
    if (url.startsWith('/api/core/route-recheck') && method === 'POST') {
      return jsonResponse({ ok: true });
    }
    if (url.startsWith('/api/core/autostart') && method === 'POST') {
      return jsonResponse({ ok: true });
    }
    if (url.startsWith('/api/core/config')) {
      const isRaw = url.includes('masked=0');
      return jsonResponse({
        ok: true,
        masked: !isRaw,
        format: 'yaml',
        config: `schema: tachyon/v1\napi:\n  secret: ${isRaw ? 'plain-key' : '"***"'}\n`,
      });
    }
    if (url.startsWith('/api/diagnostics/global-check')) {
      const isRaw = url.includes('masked=0');
      return jsonResponse({ ok: true, masked: !isRaw, report: isRaw ? 'DNS: 1.1.1.1' : 'DNS: [REDACTED]' });
    }
    if (url.startsWith('/api/diagnostics/nft-check')) {
      return jsonResponse({
        installed: true,
        table_exist: 1,
        table_name: 'inet TachyonTable',
        rules_mangle_exist: 1,
        rules_mangle_counters: 1,
        mangle_rules_count: 12,
        mangle_packets: 420,
        rules_mangle_output_exist: 1,
        rules_mangle_output_counters: 1,
        mangle_output_rules_count: 4,
        mangle_output_packets: 80,
        rules_proxy_exist: 1,
        rules_proxy_counters: 1,
        proxy_rules_count: 8,
        proxy_packets: 310,
        rules_other_mark_exist: 0,
      });
    }
    if (url.startsWith('/api/diagnostics/inbounds-check')) {
      return jsonResponse({
        success: true,
        enabled_count: 1,
        items: [
          {
            section: 'srv_1',
            label: 'VLESS Home',
            protocol: 'vless',
            routing_mode: 'direct',
            tag: 'vless-in',
            listen: '0.0.0.0',
            listen_port: 443,
            runtime_ok: 1,
            listening: 1,
            port_conflict: 0,
            firewall_required: 1,
            firewall_open: 0,
            routes_configured: 1,
          },
        ],
      });
    }
    if (url.startsWith('/api/diagnostics/proxy-check')) {
      return jsonResponse({ ok: true, report: 'Outbounds OK (2 active)' });
    }
    if (url.startsWith('/api/diagnostics/failover-restore') && method === 'POST') {
      return jsonResponse({ ok: true });
    }
    if (url.startsWith('/api/diagnostics/stability-report')) {
      return jsonResponse({
        timestamp: 1700000100,
        health: { score: 94, grade: 'optimal', penalties: [] },
        uptimes: {
          system: { seconds: 86400, pretty: '1d 0h 0m' },
          daemons: {
            'tachyon-core': { running: true, pid: 1234, pretty: '2h 1m' },
            watchdog: { running: true, pid: 1235, pretty: '2h 1m' },
          },
        },
        restarts_and_flaps: { wan_flaps: 0, watchdog_restarts: 1, engine_crashes: 0, dns_failovers: 0, config_rollbacks: 0 },
        resources: {
          memory: { total_kb: 1024 * 1024, available_kb: 512 * 1024, used_pct: 50, daemons_rss_kb: { 'tachyon-core': 43008 } },
          file_descriptors: { system_allocated: 120, system_max: 65536, daemons: { 'tachyon-core': 42 } },
        },
        service_health: { mode: 'adaptive', overall_status: 'healthy', root_cause: 'none' },
        adaptive_probes: { probes_executed: 12, probes_skipped: 4, priority_restores: 1 },
        recent_incidents: [
          { ts: 1700000050, severity: 'warn', subsystem: 'watchdog', message: 'Transient DNS timeout recovered' },
        ],
      });
    }
    if (url.startsWith('/api/diagnostics/server-probe-all') && method === 'POST') {
      return jsonResponse({ total_probed: 1, successful: 1, failed: 0, results: [] });
    }
    if (url.startsWith('/api/diagnostics/server-probe') && method === 'POST') {
      return jsonResponse({ tag: 'proxy-nl', status: 'ok', latency_ms: 42 });
    }
    if (url.startsWith('/api/diagnostics/server-stats/reset') && method === 'POST') {
      return jsonResponse({ success: true });
    }
    if (url.startsWith('/api/diagnostics/server-stats')) {
      return jsonResponse({
        total_servers: 1,
        healthy_count: 1,
        unhealthy_count: 0,
        untested_count: 0,
        avg_latency_ms: 42,
        servers: [
          { tag: 'proxy-nl', name: 'NL Edge', section: 'sec_proxy', type: 'vless', last_latency: 42, jitter: 4, success_rate: 100 },
        ],
      });
    }
    if (url.startsWith('/api/diagnostics/service-check/targets') && method === 'POST') {
      return jsonResponse([
        { section: 'YouTube', route_type: 'proxy', domain: 'www.youtube.com' },
      ]);
    }
    if (url.startsWith('/api/diagnostics/service-check/domain') && method === 'POST') {
      return jsonResponse([
        {
          section: 'YouTube',
          route_type: 'proxy',
          domain: 'www.youtube.com',
          ip: '198.18.0.15',
          dns_ms: 12,
          tcp_ms: 18,
          tls_ms: 35,
          http_ms: 61,
          status_class: 'OK',
          success: true,
          route_mismatch: true,
        },
      ]);
    }
    if (url.startsWith('/api/diagnostics/addresses') && method === 'DELETE') {
      return jsonResponse({ ok: true });
    }
    if (url.startsWith('/api/diagnostics/addresses')) {
      if (url.includes('format=')) {
        return textResponse('# exported list\n93.184.216.34 example.com\n', 'text/plain');
      }
      return jsonResponse({
        ok: true,
        counters: { quarantined: 1, flaky: 0, observe_only: 0, false_quarantine_total: 0, fail_open: false },
        addresses: [
          { host: 'cdn.example.com', ip: '93.184.216.34', state: 'quarantined', cause: 'tls_timeout', fail_count: 3, quarantine_until_ms: Date.now() + 90000 },
        ],
      });
    }
    if (url.startsWith('/api/diagnostics/config-plan')) {
      return jsonResponse({ warnings: ['Rule order conflict on sec_proxy'], route_warnings: [], route_regressions: [] });
    }
    if (url.startsWith('/api/diagnostics/fixes-catalog')) {
      return jsonResponse({ fixes: [{ id: 'flush_dns', risk_tier: 'safe', label: 'Сбросить кэш DNS' }] });
    }
    if (url.startsWith('/api/diagnostics/incidents')) {
      return jsonResponse({
        incidents: [{ id: 'inc-1', timestamp: 1700000000, trigger: 'watchdog', fix_id: 'flush_dns', outcome: 'ok', before_findings: 1, after_findings: 0, detail: 'Cleared cache' }],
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

      // System telemetry strip & 3-card CoreTelemetryWorkbench powered by /api/core/telemetry-snapshot
      expect(host.querySelector('.tachyon_diagnostic-page__right-bar__system-info')).not.toBeNull();
      expect(host.textContent).toContain('УЗЕЛ · ЯДРО · РАНТАЙМ');
      expect(host.textContent).toContain('GL-MT6000');
      expect(host.textContent).toContain('Пропускная способность и баланс трафика');
      expect(host.textContent).toContain('Ресурсы ядра, DNS-кэши и узлы');
      expect(host.textContent).toContain('Защита контура и Бортовой самописец');
      expect(host.textContent).toContain('42.0 MB'); // rss_bytes
      expect(host.textContent).toContain('128 MB'); // vm_bytes
      expect(host.textContent).toContain('512 MB'); // system_available_bytes
      expect(host.textContent).toContain('Нагрузка RAM'); // elevated pressure_level
      expect(host.textContent).toContain('flight-fail.example');
      expect(host.textContent).toContain('NL Proxy');
      expect(host.textContent).toContain('Main Failover');
      expect(host.querySelector('svg[aria-label="60s traffic chart"]')).not.toBeNull();

      // HealthChecksPanel starts idle with 6 "Не запущено" cards and NO auto-run banner
      expect(host.querySelector('.tachyon_diagnostic-summary-banner')).toBeNull();
      expect(host.textContent).toContain('Состояние системы и подсистем');
      expect(host.textContent).not.toContain('В модальном окне');
      const idleCards = Array.from(host.querySelectorAll('.tachyon_diagnostic_alert'));
      expect(idleCards.length).toBe(6);
      expect(idleCards.every((el) => el.textContent?.includes('Не запущено'))).toBe(true);
      expect(idleCards.every((el) => !el.textContent?.includes('Ожидание'))).toBe(true);

      // OperationsDock verbatim groups and button variants (no invented buttons)
      expect(host.textContent).not.toContain('Бенчмарк DNS');
      expect(host.textContent).not.toContain('Пакет поддержки / Blackbox');
      expect(host.textContent).not.toContain('Открыть мониторинг');
      expect(host.querySelectorAll('.tachyon-diag-btn--action').length).toBeGreaterThanOrEqual(12);
      expect(host.querySelectorAll('.tachyon-diag-btn--danger').length).toBe(3);
      expect(host.querySelectorAll('.tachyon-diag-btn--neutral').length).toBeGreaterThanOrEqual(6);

      // Trigger diagnostics explicitly -> opens modal immediately with 2-col grid
      clickButton(host, /Запустить диагностику/i);
      const diagModal = await waitForDialog(host);
      await flushPromises(16);
      expect(host.querySelector('.tachyon_diagnostic-summary-banner')).not.toBeNull();
      expect(diagModal.getAttribute('data-modal-id')).toBe('diag-full-checks');
      expect(diagModal.querySelector('.tachyon_diagnostic-modal__checks-grid')).not.toBeNull();
      expect(diagModal.textContent).toContain('Диагностика');
      closeAllModals();
      await flushPromises(4);

      // FakeIP check card must report ERROR when fakeip: false, fakeip_v4: false
      const fakeipCard = Array.from(host.querySelectorAll('.tachyon_diagnostic_alert')).find((el) =>
        el.textContent?.includes('FakeIP проверки'),
      );
      expect(fakeipCard).toBeDefined();
      expect(fakeipCard?.className).toContain('tachyon_diagnostic_alert--error');
      // Inbounds check card uses real Rust fields (firewall_required=1, firewall_open=0 -> error item => error card)
      const inboundsCard = Array.from(host.querySelectorAll('.tachyon_diagnostic_alert')).find((el) =>
        el.textContent?.includes('Inbounds проверки'),
      );
      expect(inboundsCard).toBeDefined();
      expect(inboundsCard?.className).toContain('tachyon_diagnostic_alert--error');
      expect(inboundsCard?.textContent).toContain('VLESS Home');
      expect(inboundsCard?.textContent).toContain('Порт в firewall для WAN');
      // Nftables checks must treat integer 1 from Rust as truthy (success)
      const nftCard = Array.from(host.querySelectorAll('.tachyon_diagnostic_alert')).find((el) =>
        el.textContent?.includes('Nftables проверки'),
      );
      expect(nftCard).toBeDefined();
      expect(nftCard?.className).toContain('tachyon_diagnostic_alert--success');
      // CoreTelemetryWorkbench reads Rust outbound_display_name on ipv4/ipv6 leak chips
      expect(host.textContent).toContain('Прямой IPv4');
      expect(host.textContent).toContain('Блок IPv6');

      // Doctor finding with quick fix
      expect(host.textContent).toContain('Задержка DNS выше нормы');
      expect(host.textContent).toContain('Сбросить кэш DNS');

      // Unified 6-column DNS Benchmark modal (opened directly; not in beta.8 OperationsDock)
      const { openDnsBenchmarkModal } = await import('./modals/DnsBenchmarkModal');
      act(() => {
        openDnsBenchmarkModal();
      });
      const dnsDialog = await waitForDialog(host);
      await flushPromises(12);
      expect(dnsDialog.getAttribute('aria-label') || host.textContent).toContain('Tachyon: Бенчмарк и автоподбор DNS');
      expect(dnsDialog.querySelector('.tachyon-dns-benchmark-modal')).not.toBeNull();
      expect(dnsDialog.querySelectorAll('thead th').length).toBe(6);
      expect(dnsDialog.textContent).toContain('Yandex DNS');
      expect(dnsDialog.textContent).toContain('Таймаут');
      expect(dnsDialog.textContent).not.toContain('9999');
      expect(dnsDialog.textContent).toContain('СБОЙ');
      expect(dnsDialog.textContent).toContain('Рекомендованная конфигурация DNS');
      expect(dnsDialog.textContent).toContain('Lowest latency across UDP/DoH probes');
      expect(fetchMock).not.toHaveBeenCalledWith(
        '/api/dns/benchmark/start',
        expect.anything(),
      );
      clickButton(dnsDialog, /Применить рекомендованный DNS/i);
      await flushPromises(10);
      expect(fetchMock).toHaveBeenCalledWith(
        '/api/dns/benchmark/apply',
        expect.objectContaining({ method: 'POST' }),
      );
      expect(appStore.getState().store?.settings?.dns_servers).toEqual([
        'https://dns.yandex.net/dns-query',
      ]);
      closeAllModals();
      await flushPromises(4);

      // Leak Check (async start -> status poll, Plus mode, IP isolation + DNS resolver tables)
      await import('./modals/LeakCheckModal');
      vi.useFakeTimers();
      clickButton(host, /Проверка утечек/i);
      const leakDialog = await waitForDialog(host);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1000);
      });
      await flushPromises(8);
      expect(leakDialog.textContent).toContain('203.0.113.5');
      expect(leakDialog.textContent).toContain('198.51.100.10');
      expect(leakDialog.textContent).toContain('Cloudflare Edge');
      expect(leakDialog.textContent).toContain('dns-main');
      // Toggle Plus mode after initial run completes and re-run
      const plusCb = leakDialog.querySelector('input[type="checkbox"]') as HTMLInputElement;
      act(() => {
        plusCb.checked = true;
        plusCb.dispatchEvent(new Event('change', { bubbles: true }));
      });
      expect(localStorage.getItem('tachyon.dns-leak.plus')).toBe('1');
      clickButton(leakDialog, /Повторить проверку/i);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1000);
      });
      await flushPromises(8);
      vi.useRealTimers();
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

      // Full 3-tab AI Doctor modal auto-runs on open with Markdown rendering & LAN Devices bypass toggle
      clickButton(host, /Запустить ИИ-доктора/i);
      const aiDialog = await waitForDialog(host);
      await flushPromises(10);
      expect(aiDialog.textContent).toContain('Повторить анализ');
      expect(aiDialog.textContent).toContain('Задержка DNS-резолвера');
      expect(aiDialog.querySelector('.ty-ai-md h3')?.textContent).toContain('Диагноз');
      expect(aiDialog.querySelector('.ty-ai-md code')?.textContent).toBe('dns');
      expect(aiDialog.querySelector('.ty-ai-md pre')?.textContent).toContain('echo ok');
      expect(localStorage.getItem('tachyon_ai_doctor_history')).toContain('Задержка DNS-резолвера');
      clickButton(aiDialog, /Переключить DNS на DoH/i);
      await flushPromises(8);
      const confirmDlg = Array.from(host.querySelectorAll('[role="dialog"]')).at(-1) as HTMLElement;
      expect(confirmDlg.textContent).toContain('DNS type: udp → doh');
      expect(confirmDlg.textContent).toContain('hot_reload');
      clickButton(confirmDlg, /Применить/i);
      await flushPromises(8);
      expect(
        fetchMock.mock.calls.some(([url]) => String(url).includes('/api/diagnostics/remediation/execute')),
      ).toBe(true);
      expect(aiDialog.textContent).toContain('Откат');
      expect(aiDialog.textContent).toContain('1 → 1');
      clickButton(aiDialog, /Устройства LAN/i);
      await flushPromises(10);
      expect(aiDialog.textContent).toContain('LivingRoom-TV');
      clickButton(aiDialog, /Прямой выход/i);
      await flushPromises(8);
      expect(fetchMock).toHaveBeenCalledWith(
        '/api/devices/bypass',
        expect.objectContaining({ method: 'POST' }),
      );
      clickButton(aiDialog, /История/i);
      await flushPromises(4);
      expect(aiDialog.textContent).toContain('Задержка DNS-резолвера');
      closeAllModals();
      await flushPromises(4);

      // AI Chat modal with quick prompt & LLM fallback warning
      clickButton(host, /ИИ Чат-ассистент/i);
      const chatDialog = await waitForDialog(host);
      await flushPromises(8);
      clickButton(chatDialog, /Проверить YouTube/i);
      await flushPromises(10);
      expect(
        fetchMock.mock.calls.some(([url]) => String(url).includes('/api/diagnostics/ai-chat')),
      ).toBe(true);
      expect(chatDialog.textContent).toContain('LLM fallback: timeout');
      expect(chatDialog.querySelector('.ty-ai-md h3')?.textContent).toContain('Диагноз');
      expect(chatDialog.textContent).toContain('Проверенные инструменты: 1');
      closeAllModals();
      await flushPromises(4);

      // YAML bugreport download via Blob
      clickButton(host, /Сгенерировать баг-репорт/i);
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
    await Promise.all([
      import('./modals/StrategyFuzzerModal'),
      import('./modals/StabilityModal'),
      import('./modals/TlsProbeModal'),
      import('./modals/RouteExplainModal'),
      import('./modals/ServiceCheckModal'),
      import('./modals/DoctorReportModal'),
      import('./modals/AddressesModal'),
      import('./modals/SupportModal'),
      import('./modals/SupportBundleModal'),
      import('./modals/UtilityModals'),
    ]);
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

    // Full 7-tab Strategy Fuzzer
    clickButton(host, /Подбор профилей десинхронизации/i);
    const fzDialog = await waitForDialog(host);
    await flushPromises(12);
    expect(fzDialog.querySelectorAll('[role="tab"]').length).toBe(7);
    const modeSelect = fzDialog.querySelector('#fz-mode') as HTMLSelectElement;
    expect(Array.from(modeSelect.options).some((o) => o.value === 'custom_only')).toBe(true);
    expect(Array.from(modeSelect.options).some((o) => o.value === 'custom')).toBe(false);
    clickButton(fzDialog, /Запустить бенчмарк/i);
    await flushPromises(10);
    expect(fzDialog.textContent).toContain('Завершено — TLS Record Split (--mode=tlsrec --split-pos=midsld)');
    expect(fzDialog.textContent).toContain('TLS Record Split');
    expect(fzDialog.textContent).toContain('27мс');
    expect(fzDialog.textContent).toContain('sni_filter');
    clickButton(fzDialog, /Применить лучшую/i);
    await flushPromises(6);
    expect(
      fetchMock.mock.calls.some(([url]) => String(url).includes('/api/fuzzer/apply')),
    ).toBe(true);

    // Tab 2: Path Inspector (completed/total -> 75%, progress_lines, current_line, secondary_apply_args)
    clickButton(fzDialog, /Инспектор маршрута/i);
    await flushPromises(8);
    expect(fzDialog.textContent).toContain('75%');
    expect(fzDialog.textContent).toContain('checking target 3/4');
    expect(fzDialog.textContent).toContain('probe 1/4 ok');
    expect(fzDialog.textContent).toContain('Применить резервную');
    expect(fzDialog.textContent).toContain('VLESS Reality');
    expect(fzDialog.textContent).toContain('95%');

    // Tab 3: Pattern Builder
    clickButton(fzDialog, /Конструктор паттернов/i);
    await flushPromises(6);
    clickButton(fzDialog, /^Сохранить$/);
    await flushPromises(6);
    expect(
      fetchMock.mock.calls.some(([url]) => String(url).includes('/api/fuzzer/patterns')),
    ).toBe(true);

    // Tab 4: My Strategies
    clickButton(fzDialog, /Мои стратегии/i);
    await flushPromises(4);
    expect(fzDialog.textContent).toContain('Добавить пользовательскую стратегию');

    // Tab 5: AI Doctor RAG
    clickButton(fzDialog, /AI Doctor RAG/i);
    await flushPromises(4);
    clickButton(fzDialog, /Синтезировать с ИИ/i);
    await flushPromises(10);
    expect(
      fetchMock.mock.calls.some(([url]) => String(url).includes('/api/fuzzer/ai-synthesize')),
    ).toBe(true);

    // Tab 6: History (reads filter_diagnosis.class_label)
    clickButton(fzDialog, /История/i);
    await flushPromises(8);
    expect(fzDialog.textContent).toContain('youtube_suite');
    expect(fzDialog.textContent).toContain('Селективная фильтрация TLS 1.3 по SNI');
    clickButton(fzDialog, /Очистить историю/i);
    await flushPromises(6);
    expect(
      fetchMock.mock.calls.some(([url]) => String(url).includes('/api/fuzzer/history/clear')),
    ).toBe(true);

    // Tab 7: L3 Scoreboard
    clickButton(fzDialog, /Таблица L3/i);
    await flushPromises(8);
    expect(fzDialog.querySelector('.ty-clienthello-vis')).not.toBeNull();
    expect(fzDialog.textContent).toContain('www.youtube.com');

    closeAllModals();
    await flushPromises(2);

    // 3-tab Stability & Server Fleet modal
    clickButton(host, /Отчёт о стабильности/i);
    const stabDialog = await waitForDialog(host);
    await flushPromises(10);
    expect(stabDialog.textContent).toContain('94% · Оптимально');
    expect(stabDialog.textContent).toContain('1d 0h 0m');
    expect(stabDialog.textContent).toContain('Tachyon Core');
    clickButton(stabDialog, /Парк серверов/i);
    await flushPromises(4);
    expect(stabDialog.textContent).toContain('NL Edge');
    expect(stabDialog.textContent).toContain('42 мс');
    clickButton(stabDialog, /Инциденты/i);
    await flushPromises(4);
    expect(stabDialog.textContent).toContain('Transient DNS timeout recovered');
    closeAllModals();
    await flushPromises(2);

    // Standalone TLS / Donor Probe modal (URL Test + TLS Probe + SNI Scan)
    clickButton(host, /TLS \/ донор-проба/i);
    const tlsDialog = await waitForDialog(host);
    await flushPromises(4);
    clickButton(tlsDialog, /Проверить TLS/i);
    await flushPromises(6);
    expect(tlsDialog.textContent).toContain('TLSv1.3');
    clickButton(tlsDialog, /Проверка URL/i);
    clickButton(tlsDialog, /Проверить узлы/i);
    await flushPromises(6);
    expect(tlsDialog.textContent).toContain('proxy-nl');
    expect(tlsDialog.textContent).toContain('44 ms');
    clickButton(tlsDialog, /Скан SNI/i);
    clickButton(tlsDialog, /Сканировать SNI/i);
    await flushPromises(6);
    expect(tlsDialog.textContent).toContain('www.microsoft.com');
    closeAllModals();
    await flushPromises(2);

    // Route Explain (presets + preflight banner) + structured Device Trace
    clickButton(host, /Анализатор решений маршрутизации/i);
    const routeDialog = await waitForDialog(host);
    await flushPromises(10);
    expect(routeDialog.textContent).toContain('Rule order conflict on sec_proxy');
    expect(routeDialog.textContent).toContain('Instagram (443/TCP)');
    expect(routeDialog.textContent).toContain('rule_set:youtube');
    clickButton(routeDialog, /Трассировка устройства/i);
    clickButton(routeDialog, /^Проверить$/i);
    await flushPromises(8);
    expect(routeDialog.textContent).toContain('Office-PC');
    expect(routeDialog.textContent).toContain('NL Proxy');
    expect(routeDialog.textContent).toContain('docs.example.com');
    closeAllModals();
    await flushPromises(2);

    // Service Check modal (auto-runs on open, mode toggle, 5 KPI cards, 7-col progressive table, route_mismatch)
    clickButton(host, /Проверить сервисы/i);
    const svcDialog = await waitForDialog(host);
    await flushPromises(12);
    expect(svcDialog.querySelectorAll('thead th').length).toBe(7);
    expect(svcDialog.textContent).toContain('www.youtube.com');
    expect(svcDialog.textContent).toContain('Фильтр по секции:');
    expect(svcDialog.textContent).toContain('198.18.0.15');
    expect(svcDialog.textContent).toContain('мимо прокси');
    clickButton(svcDialog, /Проверить (?:все|снова)/i);
    await flushPromises(12);
    expect(svcDialog.textContent).toContain('198.18.0.15');
    closeAllModals();
    await flushPromises(2);

    // Doctor Report modal (3 tabs: Diagnostics, DoctorPlanResult final_report unwrap, Self-Heal Journal)
    clickButton(host, /Запустить восстановление/i);
    const docDialog = await waitForDialog(host);
    await flushPromises(10);
    expect(docDialog.textContent).toContain('Задержка DNS выше нормы');
    clickButton(docDialog, /doctor --fix/i);
    await flushPromises(10);
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/diagnostics/doctor/fix',
      expect.objectContaining({
        method: 'POST',
        body: JSON.stringify({ allow_config: false }),
      }),
    );
    expect(docDialog.textContent).toContain('Задержка DNS после плана');
    clickButton(docDialog, /Журнал самовосстановления/i);
    await flushPromises(4);
    expect(docDialog.textContent).toContain('Cleared cache');
    closeAllModals();
    await flushPromises(2);

    // Addresses modal (5 KPI tiles, 6-col table)
    clickButton(host, /Адреса \(здоровье узлов\)/i);
    const addrDialog = await waitForDialog(host);
    await flushPromises(10);
    expect(addrDialog.textContent).toContain('cdn.example.com');
    expect(addrDialog.textContent).toContain('93.184.216.34');
    closeAllModals();
    await flushPromises(2);

    // Support Development donations modal (moved to AppShell footer & UpdatesView)
    const { openSupportModal } = await import('./modals/SupportModal');
    act(() => {
      openSupportModal();
    });
    const donateDialog = await waitForDialog(host);
    await flushPromises(4);
    expect(donateDialog.textContent).toContain('Boosty');
    expect(donateDialog.textContent).toContain('Bitcoin');
    expect(donateDialog.textContent).toContain('TON');
    closeAllModals();
    await flushPromises(2);

    // Support Bundle modal (opened directly; not in beta.8 OperationsDock)
    const { openSupportBundleModal } = await import('./modals/SupportBundleModal');
    act(() => {
      openSupportBundleModal();
    });
    const supDialog = await waitForDialog(host);
    await flushPromises(4);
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

    // Utility modals: Core Config (masked toggle) & Global Check
    clickButton(host, /Показать Tachyon Core конфигурацию/i);
    const cfgDialog = await waitForDialog(host);
    await flushPromises(6);
    expect(cfgDialog.textContent).toContain('***');
    closeAllModals();
    await flushPromises(2);

    // Speedtest modal auto-polls on mount (attaches to running test), Hetzner option, 2 decimals, cleanup on close
    clickButton(host, /Тест скорости/i);
    const spdDialog = await waitForDialog(host);
    await flushPromises(6);
    expect(spdDialog.textContent).toContain('Hetzner (DE)');
    await act(async () => {
      vi.advanceTimersByTime(750);
    });
    await flushPromises(6);
    expect(spdDialog.textContent).toContain('142.30 Mbps');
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

    expect(host.textContent).not.toContain('Запустить ИИ-доктора');
    expect(host.textContent).not.toContain('ИИ Чат-ассистент');
    expect(host.textContent).not.toContain('Подбор профилей десинхронизации');
    expect(host.textContent).not.toContain('DOCTOR · FUZZER');
    expect(host.textContent).toContain('DOCTOR');
    expect(host.textContent).toContain('Проверить сервисы');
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
        <ModalHost />
        <ToastHost />
      </div>,
    );
    await flushPromises(6);

    const connWs = FakeWebSocket.instances
      .filter((ws) => ws.url.includes('/api/core/ws/connections'))
      .pop();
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

    // Verify exact 3 beta.8 tabs and 8 table columns in order
    const tabButtons = Array.from(host.querySelectorAll('[role="tab"]'));
    expect(tabButtons.map((b) => b.querySelector('.tachyon_monitoring-page__tab-label')?.textContent)).toEqual([
      'Активные',
      'Закрытые',
      'Заблокированные',
    ]);
    expect(host.textContent).not.toContain('Домены');
    expect(host.textContent).not.toContain('Логи ядра');

    const headerCells = Array.from(host.querySelectorAll('.tachyon_monitoring-page__table thead th')).map((th) => th.textContent?.trim());
    expect(headerCells).toEqual([
      'Хост',
      'Тип',
      'Маршрут',
      'Время',
      '↓ Загружено',
      '↑ Отдано',
      'Источник',
      'Закрыть',
    ]);
    expect(host.querySelector('#monitoring-datasource-core .tachyon_monitoring-page__tab-label')?.textContent).toBe('Ядро Tachyon');
    expect(host.querySelector('#monitoring-datasource-conntrack .tachyon_monitoring-page__tab-label')?.textContent).toBe('Conntrack роутера');
    expect((host.querySelector('#monitoring-search') as HTMLInputElement | null)?.placeholder).toBe('Поиск');
    expect(host.querySelectorAll('.tachyon_monitoring-page__proto-chip').length).toBe(3);
    expect(host.querySelector('.tachyon_monitoring-page__route')).not.toBeNull();
    expect(host.textContent).not.toContain('REST polling');

    // Filter by rule string -> close-filtered dry-run preview modal -> confirm sends dry_run: false
    const searchInput = host.querySelector('#monitoring-search') as HTMLInputElement;
    setInputValue(searchInput, 'rule_set=youtube');
    await flushPromises(4);
    clickButton(host, /Сброс фильтра/i);
    const previewDlg = await waitForDialog(host);
    await flushPromises(6);
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/core/connections/close-filtered',
      expect.objectContaining({
        method: 'POST',
        body: JSON.stringify({ section: 'rule_set=youtube', dry_run: true }),
      }),
    );
    expect(previewDlg.textContent).toContain('Предпросмотр закрытия');
    clickButton(previewDlg, /Закрыть \(1\)/i);
    await flushPromises(6);
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/core/connections/close-filtered',
      expect.objectContaining({
        method: 'POST',
        body: JSON.stringify({ section: 'rule_set=youtube', dry_run: false }),
      }),
    );

    // Clear search -> github.com remains active, www.youtube.com moved to Closed
    setInputValue(searchInput, '');
    await flushPromises(4);
    expect(host.textContent).not.toContain('www.youtube.com');
    expect(host.textContent).toContain('github.com');

    // Port-only dstFilter (443) must NOT invoke broad backend close-filtered
    const dstInput = host.querySelector('#monitoring-destination-filter') as HTMLInputElement;
    const batchCallsBefore = fetchMock.mock.calls.filter(([u]) =>
      String(u).includes('/api/core/connections/close-filtered'),
    ).length;
    setInputValue(dstInput, '443');
    await flushPromises(4);
    clickButton(host, /Сброс фильтра/i);
    const portPreviewDlg = await waitForDialog(host);
    await flushPromises(4);
    const batchCallsAfter = fetchMock.mock.calls.filter(([u]) =>
      String(u).includes('/api/core/connections/close-filtered'),
    ).length;
    expect(batchCallsAfter).toBe(batchCallsBefore);
    clickButton(portPreviewDlg, /Отмена/i);
    setInputValue(dstInput, '');
    await flushPromises(4);

    // Close all (icon-only button) sends POST /api/core/connections/close with { id: '' }
    const closeAllBtn = host.querySelector('#monitoring-close-all') as HTMLButtonElement;
    expect(closeAllBtn).not.toBeNull();
    act(() => {
      closeAllBtn.click();
    });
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

    // Blocked / DNS Journal tab
    clickButton(host, /Заблокированные/i);
    await flushPromises(8);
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

  it('sanitizes HTML error payloads, renders 10-card beta.8 DiagnosticView matrix with real core engine_version, and uses MonitoringView tab classes', async () => {
    const { extractErrorMessage } = await import('./helpers');
    const clean = extractErrorMessage('<!DOCTYPE HTML><html><body>502 Bad Gateway</body></html> HTTP 502', 'Fallback');
    expect(clean).not.toContain('<!DOCTYPE');
    expect(clean).toContain('502');

    appStore.setState({
      status: {
        ok: true,
        running: true,
        engine_version: '0.7.8-beta.10',
        core_edition: 'full',
      },
      bootstrap: {
        ok: true,
        version: '2.0.5-beta.9',
        system: {
          mem_total_bytes: 512 * 1024 * 1024,
          mem_used_bytes: 128 * 1024 * 1024,
          flash_total_bytes: 128 * 1024 * 1024,
          flash_used_bytes: 32 * 1024 * 1024,
          zram_total_bytes: 256 * 1024 * 1024,
          zram_used_bytes: 16 * 1024 * 1024,
          load_avg: '0.10 / 0.20 / 0.30',
          host_uptime_secs: 3600,
          conntrack_count: 142,
          conntrack_max: 16384,
          total_sections_count: 2,
          active_sections_count: 1,
        },
        store: {
          settings: {
            dns_type: 'doh',
            proxy_mode: 'ebpf',
            fakeip_enabled: true,
            fakeip_inet6_range: '2001:2::/48',
            ipv6_mode: 'auto',
            ipv6_leak_guard: true,
          },
          sections: [{ id: 'sec1', enabled: true }, { id: 'sec2', enabled: false }],
        },
      },
      store: {
        settings: {
          dns_type: 'doh',
          proxy_mode: 'ebpf',
          fakeip_enabled: true,
          fakeip_inet6_range: '2001:2::/48',
          ipv6_mode: 'auto',
          ipv6_leak_guard: true,
        },
        sections: [{ id: 'sec1', enabled: true }, { id: 'sec2', enabled: false }],
      },
    });
    vi.stubGlobal('fetch', vi.fn(async () => jsonResponse({ ok: true })));
    const diagRoot = mount(<DiagnosticView navKey="diagnostic" />);
    await flushPromises(4);
    expect(diagRoot.querySelectorAll('.tachyon_diagnostic-page__right-bar__system-info__row').length).toBe(10);
    expect(diagRoot.textContent).toContain('0.7.8-beta.10');
    expect(diagRoot.textContent).not.toContain('0.7.8-beta.10 (full)');
    expect(diagRoot.textContent).toContain('Нагрузка и аптайм');
    expect(diagRoot.textContent).toContain('DNS и перехват');
    expect(diagRoot.textContent).toContain('DOH · eBPF TC');
    expect(diagRoot.textContent).toContain('IPv6 и защита от утечек');
    expect(diagRoot.textContent).toContain('Секции и сессии');
    expect(diagRoot.textContent).toContain('1 / 2');
    expect(diagRoot.textContent).toContain('Conntrack: 142 / 16384');
    expect(diagRoot.textContent).toContain('256');
    expect(diagRoot.textContent).toContain('128');
    expect(diagRoot.querySelector('.tachyon_diagnostic-page__checks-grid')).not.toBeNull();
    expect(diagRoot.querySelector('.tachyon_diagnostic-page__right-bar__actions')).not.toBeNull();
    expect(diagRoot.querySelector('.tachyon_diagnostic-page__left-bar__subtitle')?.textContent).toContain('DNS · ');

    const monRoot = mount(<MonitoringView navKey="monitoring" />);
    await flushPromises(2);
    expect(monRoot.querySelector('.tachyon_monitoring-page__tabs')).not.toBeNull();
    expect(monRoot.querySelector('.tachyon_monitoring-page__tab--active')).not.toBeNull();
  });

  it('Wave 2 analytics parity: Tachyon version+SHA card, mutually exclusive OperationsDock, adguard_hosts gating & localized period labels', async () => {
    appStore.setState({
      edition: 'full',
      capabilities: { adguard_hosts: true },
      status: { ok: true, running: true, version: '1.9.0', engine_version: '0.7.8-beta.10', core_edition: 'full' },
      bootstrap: {
        ok: true,
        version: '2.0.5-beta.8',
        system: { tachyon_version: '2.0.5-beta.8', tachyon_commit_sha: 'abcdef123456' },
      },
    });
    vi.stubGlobal('fetch', vi.fn(async (url: string) => {
      if (url.includes('/api/dns/block-stats')) {
        return jsonResponse({
          ok: true,
          period: '24h',
          total_blocked: 7,
          unique_clients: 1,
          unique_domains: 1,
          top_domains: [],
          clients: [],
          recent_events: [],
        });
      }
      return jsonResponse({ ok: true });
    }));

    const diagRoot = mount(<DiagnosticView navKey="diagnostic" />);
    await flushPromises(4);
    const firstRow = diagRoot.querySelector('.tachyon_diagnostic-page__right-bar__system-info__row');
    expect(firstRow?.textContent).toContain('Tachyon');
    expect(firstRow?.textContent).toContain('2.0.5-beta.8 (abcdef12)');
    expect(firstRow?.textContent).toContain('активен');
    const secondRow = diagRoot.querySelectorAll('.tachyon_diagnostic-page__right-bar__system-info__row')[1];
    expect(secondRow?.textContent).toContain('Watchdog');
    expect(secondRow?.textContent).toContain('Активен');
    expect(secondRow?.textContent).toContain('активен');
    expect(secondRow?.textContent).toContain('Автоконтроль сервисов');
    const thirdRow = diagRoot.querySelectorAll('.tachyon_diagnostic-page__right-bar__system-info__row')[2];
    expect(thirdRow?.textContent).toContain('Tachyon Core');
    expect(thirdRow?.textContent).toContain('0.7.8-beta.10');
    expect(thirdRow?.textContent).not.toContain('(full)');
    expect(thirdRow?.textContent).toContain('активен');

    // When running, OperationsDock shows Stop Tachyon and hides Start Tachyon
    expect(diagRoot.textContent).toContain('Остановить Tachyon');
    expect(diagRoot.textContent).not.toContain('Запустить Tachyon');

    // MonitoringView fetches block stats immediately on mount
    const monRoot = mount(<MonitoringView navKey="monitoring" />);
    await flushPromises(6);
    const blockedTab = monRoot.querySelector('#monitoring-tab-blocked');
    expect(blockedTab?.querySelector('.tachyon_monitoring-page__tab-label')?.textContent).toBe('Заблокированные');
    expect(blockedTab?.querySelector('.tachyon_monitoring-page__tab-badge')?.textContent).toBe('7');

    // Clicking Blocked tab shows localized period labels
    clickButton(monRoot, /Заблокированные/i);
    await flushPromises(4);
    expect(monRoot.textContent).toContain('1 час');
    expect(monRoot.textContent).toContain('24 часа');
    expect(monRoot.textContent).toContain('7 дней');

    // Light/disabled adguard_hosts hides Blocked tab
    appStore.setState({ capabilities: { adguard_hosts: false } });
    const monNoHosts = mount(<MonitoringView navKey="monitoring" />);
    await flushPromises(4);
    expect(monNoHosts.textContent).not.toContain('Заблокированные');

    // RouteExplainModal Device Trace resolves MAC from store.device_registry and surfaces backend errors
    const { openRouteExplainModal } = await import('./modals/RouteExplainModal');
    const traceSpy = vi.spyOn(endpoints.diagnostics, 'deviceTrace').mockResolvedValue({
      ok: true,
      ip: '192.168.1.55',
      device: { mac: 'aa:bb:cc:dd:ee:55', custom_name: 'Laptop' },
      connections: { total: 0, tcp_count: 0, udp_count: 0, by_outbound: {}, sample: [] },
    });
    appStore.setState({
      store: {
        devices: [],
        device_registry: { '192.168.1.55': { mac: 'AA:BB:CC:DD:EE:55', custom_name: 'Laptop' } },
      } as never,
    });
    const modalRoot = mount(<ModalHost />);
    act(() => {
      openRouteExplainModal({ initialTab: 'device', initialClientIp: 'aa:bb:cc:dd:ee:55' });
    });
    await flushPromises(6);
    expect(traceSpy).toHaveBeenCalledWith({
      ip: '192.168.1.55',
      mac: 'aa:bb:cc:dd:ee:55',
    });
    expect(modalRoot.textContent).toContain('192.168.1.55');
    act(() => {
      closeAllModals();
    });
    await flushPromises(2);

    // Unresolvable MAC forwards { mac } and renders clear error banner from backend
    traceSpy.mockRejectedValueOnce(new Error("Could not resolve IP address for MAC '00:11:22:33:44:99'"));
    act(() => {
      openRouteExplainModal({ initialTab: 'device', initialClientIp: '00:11:22:33:44:99' });
    });
    await flushPromises(6);
    expect(traceSpy).toHaveBeenCalledWith({ mac: '00:11:22:33:44:99' });
    expect(modalRoot.textContent).toContain('00:11:22:33:44:99');
    closeAllModals();
  });

  it('Wave 1 parity: version fallback from updates.components, CoreTelemetry live fallback, idle DnsBenchmarkModal & verbatim classes', async () => {
    appStore.setState({
      status: { ok: true, running: true, core_running: true },
      bootstrap: {
        ok: true,
        version: 'dev',
        system: {
          tachyon_version: 'dev',
          router_model: 'GL-MT6000',
          mem_total_bytes: 512 * 1024 * 1024,
          mem_used_bytes: 128 * 1024 * 1024,
          memory_total_mb: 512,
        },
        updates: {
          components: [{ id: 'tachyon', version: '2.0.5-beta.8' }],
        },
        live: {
          core_running: true,
          total_down_bps: 512,
          total_up_bps: 256,
          total_down_bytes: 10240,
          total_up_bytes: 4096,
          dns_cache_entries: 77,
          fakeip_v4_used: 19,
          throughput_history: [
            [1700000001, 512, 1024],
            { tx_bps: 1024, rx_bps: 2048 },
          ],
          lan_devices: [{ ip: '192.168.1.10' }, { ip: '192.168.1.11' }],
          outbound_health: [
            { tag: 'bal-main-prio', kind: 'Priority', selected: 'node-de', ewma_handshake_ms: 42 },
            { tag: 'sel-web', kind: 'Selector', selected: 'node-nl', ewma_handshake_ms: 61 },
          ],
        },
      },
    });

    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.startsWith('/api/core/telemetry-snapshot')) {
        return jsonResponse({ error: 'not found' }, 404);
      }
      if (url.startsWith('/api/telemetry')) {
        return jsonResponse({
          live: {
            total_down_bps: 2048,
            total_up_bps: 1024,
            throughput_history: [
              [1700000001, 1024, 2048],
            ],
          },
        });
      }
      if (url.startsWith('/api/core/connections')) {
        return jsonResponse({
          connections: [
            { network: 'udp', dst_port: 443, outbound: 'node-de', download: 3000, upload: 1000 },
            { network: 'tcp', dst_port: 443, outbound: 'direct-out', download: 1000, upload: 500 },
          ],
        });
      }
      if (url.startsWith('/api/core/memory')) {
        return jsonResponse({ rss_bytes: 32 * 1024 * 1024 });
      }
      if (url.startsWith('/api/dns/benchmark/status')) {
        return jsonResponse({ running: false, completed: false, results: [] });
      }
      return jsonResponse({ ok: true });
    });
    vi.stubGlobal('fetch', fetchMock);

    const root = mount(
      <>
        <DiagnosticView navKey="diagnostic" />
        <ModalHost />
      </>,
    );
    await flushPromises(10);

    // Exact DOM hierarchy & classes
    expect(root.querySelector('.tachyon_diagnostic-root')).not.toBeNull();
    expect(root.querySelector('.tachyon_diagnostic-system-strip')).not.toBeNull();
    expect(root.querySelector('.tachyon_diagnostic-core-telemetry-mount')).not.toBeNull();
    expect(root.querySelector('#diagnostic-status.tachyon_diagnostic-page')).not.toBeNull();
    expect(root.querySelector('.tachyon_diagnostic-sys-copy-btn')).not.toBeNull();
    const sysFirstRow = root.querySelector('.tachyon_diagnostic-page__right-bar__system-info__row');
    expect(sysFirstRow?.textContent).toContain('2.0.5-beta.8');
    expect(sysFirstRow?.textContent).not.toContain('dev');

    // Sparkline SVG height = 104
    expect(root.querySelector('.tachyon_diag-telemetry__sparkline')?.getAttribute('viewBox')).toBe('0 0 420 104');

    // CoreTelemetry live fallback hydration
    expect(root.textContent).toContain('2.00 KB/s');
    expect(root.textContent).toContain('1.00 KB/s');
    expect(root.textContent).toContain('77');
    expect(root.textContent).toContain('19');
    expect(root.textContent).toContain('QUIC/443: 1');
    expect(root.textContent).toContain('TCP: 1');
    expect(root.textContent).toContain('UDP: 1');
    expect(root.textContent).toContain('node-de');
    expect(root.textContent).toContain('42 ms');
    expect(root.textContent).toContain('Выбран');

    // DnsBenchmarkModal auto-starts when status shows no active or finished run
    const { openDnsBenchmarkModal } = await import('./modals/DnsBenchmarkModal');
    act(() => {
      openDnsBenchmarkModal();
    });
    const dlg = await waitForDialog(root);
    await flushPromises(8);
    expect(dlg.getAttribute('aria-label')).toBe('Tachyon: Бенчмарк и автоподбор DNS');
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/dns/benchmark/start',
      expect.objectContaining({ method: 'POST' }),
    );
    expect(dlg.textContent).toContain('Начать тест');
    closeAllModals();
  });

  it('Wave 8: Diagnostics modal real progress %, Fuzzer filter_diagnosis + apply recommended, UtilityModals Download & AutoRefresh', async () => {
    const { openDiagnosticsModal, openViewLogsModal, openCoreConfigModal, openGlobalCheckModal, openPrometheusMetricsModal } =
      await import('./modals/UtilityModals');
    const { openStrategyFuzzerModal } = await import('./modals/StrategyFuzzerModal');

    // 1. Diagnostics modal: real progress % + 2-col grid + xl width class
    const host = mount(
      <>
        <ModalHost />
        <ToastHost />
      </>,
    );
    act(() => {
      openDiagnosticsModal({
        running: true,
        completedCount: 3,
        activeCheckLabel: 'Nftables проверки',
        checks: [
          { id: 'dns', label: 'DNS проверки', status: 'ok', detail: 'OK', items: [{ key: 'Domain', value: 'youtube.com', state: 'ok' }] },
          { id: 'core', label: 'Tachyon Core проверки', status: 'ok', detail: 'OK', items: [] },
          { id: 'inbounds', label: 'Inbounds проверки', status: 'ok', detail: 'OK', items: [] },
          { id: 'nft', label: 'Nftables проверки', status: 'idle', detail: '', items: [] },
          { id: 'outbounds', label: 'Outbounds проверки', status: 'idle', detail: '', items: [] },
          { id: 'fakeip', label: 'FakeIP проверки', status: 'idle', detail: '', items: [] },
        ],
        onRunChecks: () => undefined,
      });
    });
    const diagDlg = await waitForDialog(host);
    expect(diagDlg.className).toContain('ty-modal--xl');
    expect(diagDlg.querySelector('.tachyon_diagnostic-modal__checks-grid')).not.toBeNull();
    expect(diagDlg.textContent).toContain('3 / 6');
    expect(diagDlg.textContent).toContain('Nftables проверки');
    expect(diagDlg.querySelector('[role="progressbar"]')?.getAttribute('aria-valuenow')).toBe('50');
    closeAllModals();
    await flushPromises(4);

    // 2. UtilityModals: Download button in all 4 modals + ViewLogs Auto-refresh Switch + Prometheus default off
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = String(input);
      if (url.includes('/api/logs')) return new Response(JSON.stringify({ logs: ['line 1'] }), { status: 200 });
      if (url.includes('/api/core/config')) return new Response(JSON.stringify({ config: '{}' }), { status: 200 });
      if (url.includes('/api/diagnostics/global-check')) return new Response(JSON.stringify({ report: 'ok' }), { status: 200 });
      if (url.includes('/api/core/metrics')) return new Response('tachyon_up 1\n', { status: 200 });
      if (url.includes('/api/fuzzer/status')) {
        return new Response(
          JSON.stringify({
            running: false,
            progress_pct: 100,
            dpi_detection: {
              type: 'rst',
              confidence: 92,
              summary: 'RST on ClientHello',
              filter_diagnosis: {
                transport_class: 'tls',
                filter_class: 'L2',
                class_label: 'Split + Fake',
                summary: 'SNI filter detected',
                probes: { host: 'example.com', control_sni: 'ya.ru', phase0_ok: true, phase0_ms: 21, tls13_ok: false, tls12_ok: false, repeat_ok: false },
                traits: ['control_sni_ok', 'sni_filtered_both_tls'],
                minimal_recommended_strategy: '--desync=fake,split2',
                recommendation_reason: 'Minimal working profile',
              },
            },
            results: [],
          }),
          { status: 200 },
        );
      }
      if (url.includes('/api/fuzzer/apply')) return new Response(JSON.stringify({ ok: true }), { status: 200 });
      return new Response(JSON.stringify({ ok: true }), { status: 200 });
    });

    for (const [opener, checkSwitch] of [
      [openViewLogsModal, 'logs'],
      [openCoreConfigModal, 'cfg'],
      [openGlobalCheckModal, 'gc'],
      [openPrometheusMetricsModal, 'prom'],
    ] as const) {
      act(() => opener());
      const dlg = await waitForDialog(host);
      await flushPromises(6);
      expect(dlg.textContent).toContain('Скачать');
      if (checkSwitch === 'logs') {
        const sw = dlg.querySelector('input[role="switch"]') as HTMLInputElement;
        expect(sw).not.toBeNull();
        expect(sw.checked).toBe(true);
      }
      if (checkSwitch === 'prom') {
        const cb = dlg.querySelector('input[type="checkbox"]') as HTMLInputElement;
        expect(cb).not.toBeNull();
        expect(cb.checked).toBe(false);
      }
      closeAllModals();
      await flushPromises(4);
    }

    // 3. Fuzzer filter_diagnosis + "Применить рекомендованную"
    act(() => openStrategyFuzzerModal({ initialRuleSection: 'sec_desync' }));
    const fzDlg = await waitForDialog(host);
    await flushPromises(10);
    expect(fzDlg.textContent).toContain('Диагностика сетевых фильтров');
    expect(fzDlg.textContent).toContain('L2 · Split + Fake');
    expect(fzDlg.textContent).toContain('--desync=fake,split2');
    clickButton(fzDlg, /Применить рекомендованную/i);
    await flushPromises(6);
    expect(fetchMock.mock.calls.some(([url]) => String(url).includes('/api/fuzzer/apply'))).toBe(true);
    closeAllModals();
  });

  it('Wave 11: Monitoring proto counts, reset row, ConnectionsTable window bar, DnsJournalTable order, HealthChecksPanel label', async () => {
    const monRoot = mount(<MonitoringView navKey="monitoring" />);
    await flushPromises();
    expect(monRoot.querySelectorAll('.tachyon_monitoring-page__proto-count').length).toBe(3);
    const triggers = Array.from(monRoot.querySelectorAll('.tachyon_monitoring-page__multiselect-trigger')) as HTMLButtonElement[];
    act(() => triggers[0].click());
    expect(monRoot.querySelector('.tachyon_monitoring-page__menu-list')?.textContent).toContain('Все источники');

    const conns = Array.from({ length: 260 }, (_, i) => ({
      id: `c${i}`,
      source: 'core' as const,
      network: 'tcp',
      srcIp: '192.168.1.2',
      dstIp: '1.1.1.1',
      dstPort: 443,
      host: `h${i}.example`,
      outbound: 'direct',
      chains: [],
      inbound: 'tproxy',
      rule: '',
      upload: 0,
      download: 0,
      startTs: 0,
    }));
    const tblRoot = mount(<ConnectionsTable connections={conns} closingId={null} onCloseConnection={() => {}} />);
    expect(tblRoot.textContent).toContain('Показано 250 из 260');
    act(() => clickButton(tblRoot, /Показать ещё/i));
    expect(tblRoot.textContent).toContain('Свернуть');

    vi.spyOn(endpoints.dns, 'blockStats').mockResolvedValue({
      ok: true,
      total_blocked: 5,
      unique_clients: 1,
      unique_domains: 1,
      top_domains: [{ domain: 'ads.example', count: 5, matched_rule: 'ads', list_source: 'ads.trs', last_seen: 1 }],
      clients: [{ client_ip: '192.168.1.10', client_name: 'Phone', blocked_count: 5, unique_domains: 1, last_seen: 1, top_domains: [] }],
      recent_events: [],
    });
    const dnsRoot = mount(<DnsJournalTable searchQuery="" />);
    await flushPromises();
    const dnsText = dnsRoot.textContent ?? '';
    expect(dnsText.indexOf('Топ заблокированных доменов')).toBeGreaterThan(-1);
    expect(dnsText.indexOf('Топ заблокированных доменов')).toBeLessThan(dnsText.indexOf('Клиенты (кликните'));

    vi.spyOn(endpoints.diagnostics, 'dnsAvailable').mockImplementation(() => new Promise(() => {}));
    const hcRoot = mount(<HealthChecksPanel />);
    act(() => clickButton(hcRoot, /Запустить диагностику/i));
    const runBtn = hcRoot.querySelector('.tachyon_diagnostic-run-btn') as HTMLButtonElement;
    expect(runBtn.textContent).toContain('Запустить диагностику');
    expect(runBtn.textContent).not.toContain('Проверяем, пожалуйста подождите');
    closeAllModals();
  });

  it('resolves desync connection_type, sel-<id> proxy chains, skipped nft, and YAML core config', async () => {
    appStore.setState({
      bootstrap: {
        version: '2.0.5-beta.9',
        system: { firewall_backend: 'nftables', tachyon_core_version: '0.7.8-beta.11' },
        live: { core_pid: 24655, core_memory_mb: 34.3 },
      } as never,
      store: {
        settings: { proxy_mode: 'ebpf' },
        sections: [
          { id: 'ByPass', label: 'ByPass', enabled: true, action: 'bypass', connection_type: 'direct' },
          { id: 'block', label: 'block', enabled: true, action: 'block', connection_type: 'block' },
          { id: 'DesyncYT', label: 'Youtube', enabled: true, action: 'connection', connection_type: 'desync' },
          { id: 'Discord', label: 'Discord', enabled: true, action: 'connection', connection_type: 'desync' },
          { id: 'Main', label: 'Main', enabled: true, action: 'connection', connection_type: 'proxy' },
        ],
      } as never,
    });
    vi.spyOn(endpoints.diagnostics, 'dnsAvailable').mockResolvedValue({
      dns_type: 'doh', dns_server: 'cloudflare-dns.com/dns-query', dns_status: 1, dns_server_count: 2, dns_server_index: 0,
      bootstrap_dns_server: '1.1.1.1', bootstrap_dns_status: 1, bootstrap_dns_server_count: 2, bootstrap_dns_server_index: 0,
      dns_on_router: 1, dhcp_config_status: 1, dont_touch_dhcp: 0, dns_path_classification: 'ok', fakeip_collision: false,
    });
    vi.spyOn(endpoints.diagnostics, 'coreCheck').mockResolvedValue({
      tachyon_core_installed: 1, tachyon_core_version_ok: 1, tachyon_core_service_exist: 1,
      tachyon_core_autostart_disabled: 1, tachyon_core_process_running: 1, tachyon_core_ports_listening: 1,
      tachyon_core_version: '0.7.8-beta.11', tachyon_core_bin_path: '/usr/bin/tachyon-core',
      tachyon_core_init_path: '/etc/init.d/tachyon-core', tachyon_core_listen_ports: '53, 1602, 9090',
    });
    vi.spyOn(endpoints.diagnostics, 'inboundsCheck').mockResolvedValue({ enabled_count: 0, items: [] });
    vi.spyOn(endpoints.diagnostics, 'nftCheck').mockResolvedValue({ not_applicable: 1, table_exist: 1 });
    vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({
      ok: true,
      section_cache: { Main: { outboundMetadata: { names: { 'de-game': 'Clouds DE' } } } },
    } as never);
    vi.spyOn(endpoints.core, 'telemetrySnapshot').mockResolvedValue({
      proxies: {
        'sel-Main': { type: 'Selector', now: 'de-game', history: [{ delay: 138 }] },
        'de-game': { type: 'VLESS', history: [{ delay: 132 }] },
      },
    });
    const delaySpy = vi.spyOn(endpoints.core, 'nodeDelay').mockResolvedValue({ ok: true, delay_ms: 132 });
    vi.spyOn(endpoints.dns, 'fakeipCheck').mockResolvedValue({ fakeip: true, fakeip_enabled: true, fakeip_v4: true, IP: '170.101.109.134', IPv4: '170.101.109.134', IPv6: 'fc00::2' });
    vi.spyOn(endpoints.diagnostics, 'ipCheck').mockResolvedValue({ fakeip: false, IP: '176.115.148.39', IPv4: '176.115.148.39' });
    vi.spyOn(endpoints.diagnostics, 'selfHealStatus').mockResolvedValue({ active_backoffs: [] });
    vi.spyOn(endpoints.diagnostics, 'doctor').mockResolvedValue({ findings: [] });

    const root = mount(<HealthChecksPanel />);
    act(() => clickButton(root, /Запустить диагностику/i));
    await flushPromises(16);

    expect(delaySpy).toHaveBeenCalledWith({ tag: 'de-game' });
    const outCard = Array.from(root.querySelectorAll('.tachyon_diagnostic_alert')).find((el) =>
      el.textContent?.includes('Outbounds проверки'),
    ) as HTMLElement | undefined;
    expect(outCard).toBeDefined();
    act(() => outCard!.click());
    await flushPromises(4);
    const text = root.textContent ?? '';
    expect(text).toContain('5/5 OK');
    expect(text).toContain('6/6 OK');
    expect(text).toContain('Активно (Десинхронизация)');
    expect(text).toContain('[Clouds DE] 132ms');
    expect(text).not.toContain('Нет ответа');
    expect(text).toContain('Неприменимо для текущего движка');
    closeAllModals();
  });
});

describe('Phase 4 Doctor, AI Doctor, AI Chat and Markdown', () => {
  it('renders h2 and ordered lists in AiDoctorMarkdown', async () => {
    const { AiDoctorMarkdown } = await import('./modals/AiDoctorMarkdown');
    const root = mount(<AiDoctorMarkdown report={'## План\n1. Первый шаг\n2. Второй шаг\n- Пункт'} />);
    expect(root.querySelector('h2')?.textContent).toBe('План');
    const olItems = Array.from(root.querySelectorAll('ol li')).map((el) => el.textContent);
    expect(olItems).toEqual(['Первый шаг', 'Второй шаг']);
    expect(root.querySelectorAll('ul li').length).toBe(1);
  });

  it('builds DoctorReportModal text report, uses retry_in_secs, catalog fields, dry-run preview and unresolved toast', async () => {
    const { openDoctorReportModal } = await import('./modals/DoctorReportModal');
    const execCalls: Array<Record<string, unknown>> = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const body = init?.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : {};
        if (url.startsWith('/api/diagnostics/doctor')) {
          return jsonResponse({
            healthy: false,
            checks_total: 4,
            checks_passed: 3,
            summary: 'DNS issue detected',
            subsystems: [{ name: 'DNS', status: 'warn', detail: 'slow' }],
            findings: [
              {
                id: 'f1',
                severity: 'warning',
                title: 'DNS slow',
                detail: 'timeout',
                quick_fix_id: 'switch_to_doh',
                quick_fix_label: 'Switch DoH',
                risk_tier: 'config_change',
              },
              {
                id: 'f2',
                severity: 'warning',
                title: 'Hidden OpenWrt fix',
                detail: 'skip me',
                quick_fix_id: 'fix_dnsmasq',
                quick_fix_label: 'Fix dnsmasq',
                risk_tier: 'disruptive',
              },
            ],
          });
        }
        if (url.startsWith('/api/diagnostics/fixes-catalog')) {
          return jsonResponse({
            ok: true,
            items: [
              {
                id: 'switch_to_doh',
                risk_tier: 'config_change',
                description: 'Enables DoH resolver',
                writes_flash: true,
                applicable: true,
              },
              {
                id: 'fix_dnsmasq',
                risk_tier: 'disruptive',
                description: 'OpenWrt dnsmasq',
                writes_flash: false,
                applicable: false,
              },
            ],
          });
        }
        if (url.startsWith('/api/diagnostics/self-heal/status')) {
          return jsonResponse({ active_backoffs: [{ action: 'fix_dns', retry_in_secs: 42 }] });
        }
        if (url.startsWith('/api/diagnostics/incidents')) {
          return jsonResponse({ incidents: [] });
        }
        if (url.startsWith('/api/diagnostics/remediation/execute')) {
          execCalls.push(body);
          if (body.dry_run) {
            return jsonResponse({
              ok: true,
              dry_run: true,
              results: [
                {
                  ok: true,
                  fix_id: 'switch_to_doh',
                  preview: {
                    changes: [{ path: 'settings.dns_type', label: 'DNS', before: 'udp', after: 'doh' }],
                    restart_impact: 'hot_reload',
                    writes_flash: true,
                  },
                },
              ],
            });
          }
          return jsonResponse({
            ok: false,
            results: [
              {
                ok: false,
                fix_id: 'switch_to_doh',
                status: 'unresolved',
                target_resolved: false,
                before_findings: 1,
                after_findings: 1,
                message: 'Issue persists after DoH',
              },
            ],
          });
        }
        return jsonResponse({ ok: true });
      }),
    );

    const host = mount(
      <div>
        <ModalHost />
        <ToastHost />
      </div>,
    );
    act(() => openDoctorReportModal());
    const dlg = await waitForDialog(host);
    await flushPromises(12);

    expect(dlg.textContent).toContain('DNS slow');
    expect(dlg.textContent).toContain('Enables DoH resolver');
    expect(dlg.textContent).toContain('flash');
    expect(dlg.textContent).not.toContain('Hidden OpenWrt fix');

    clickButton(dlg, /Switch DoH/i);
    await flushPromises(8);
    const confirmDlg = Array.from(host.querySelectorAll('[role="dialog"]')).at(-1) as HTMLElement;
    expect(confirmDlg.textContent).toContain('DNS: udp → doh');
    expect(confirmDlg.textContent).toContain('hot_reload');
    clickButton(confirmDlg, /Применить/i);
    await flushPromises(12);

    expect(execCalls[0]).toMatchObject({ dry_run: true, confirm_high_risk: false });
    expect(execCalls[1]).toMatchObject({ dry_run: false, confirm_high_risk: true });
    expect(getToasts().some((t) => t.kind === 'warn' && t.message.includes('Issue persists'))).toBe(true);

    clickButton(dlg, /Журнал самовосстановления/i);
    await flushPromises(4);
    expect(dlg.textContent).toContain('fix_dns (42s)');

    clickButton(dlg, /Текстовый отчёт/i);
    await flushPromises(4);
    expect(dlg.textContent).toContain('DNS issue detected');
    expect(dlg.textContent).toContain('DNS: WARN');
    expect(dlg.textContent).not.toContain('Отчёт пуст');
    closeAllModals();
  });

  it('AiDoctorModal skips duplicate doctor(), uses backend pipeline_nodes, shows llm_error/tool_trace and executes TypedConfigPatch', async () => {
    closeAllModals();
    const { openAiDoctorModal } = await import('./modals/AiDoctorModal');
    const doctorSpy = vi.fn();
    const execCalls: Array<Record<string, unknown>> = [];
    const patch = { op: 'set_section_fakeip', section_id: 'sec_proxy', disable_fakeip: false };

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const body = init?.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : {};
        if (url.startsWith('/api/diagnostics/doctor')) {
          doctorSpy();
          return jsonResponse({ findings: [] });
        }
        if (url.startsWith('/api/diagnostics/ai-doctor/last')) {
          return jsonResponse({ status: 'idle' });
        }
        if (url.startsWith('/api/diagnostics/ai-doctor')) {
          return jsonResponse({
            ok: true,
            mode: 'local_fallback',
            root_cause: 'FakeIP disabled',
            report: '## Анализ\n1. Включить FakeIP',
            llm_error: '401 Unauthorized',
            model_adjusted: 'model switched to gpt-4o-mini',
            pipeline_nodes: [
              { id: 'dns', label: 'DNS Cascade', status: 'warn', detail: 'slow' },
              { id: 'core', label: 'Core Engine', status: 'err', detail: 'down' },
            ],
            tool_trace: [{ tool: 'get_desync_and_failover', duration_ms: 19, summary: 'ok' }],
            remediation_plan: [
              {
                fix_id: 'patch:set_section_fakeip:sec_proxy',
                label: 'Enable FakeIP',
                reason: 'Fix resolution',
                risk_tier: 'config_change',
                advisory_only: false,
                patch,
              },
            ],
          });
        }
        if (url.startsWith('/api/diagnostics/remediation/execute')) {
          execCalls.push(body);
          if (body.dry_run) {
            return jsonResponse({
              ok: true,
              dry_run: true,
              results: [
                {
                  ok: true,
                  preview: {
                    changes: [{ path: 'sections.sec_proxy.disable_fakeip', label: 'disable_fakeip', before: 'true', after: 'false' }],
                    restart_impact: 'hot_reload',
                    writes_flash: true,
                  },
                },
              ],
            });
          }
          return jsonResponse({
            ok: true,
            results: [
              {
                ok: true,
                status: 'resolved',
                target_resolved: true,
                before_findings: 2,
                after_findings: 0,
                message: 'FakeIP enabled',
              },
            ],
          });
        }
        return jsonResponse({ ok: true });
      }),
    );

    const host = mount(
      <div>
        <ModalHost />
        <ToastHost />
      </div>,
    );
    act(() => openAiDoctorModal({ autoRun: true }));
    const dlg = await waitForDialog(host);
    await flushPromises(12);

    expect(doctorSpy).not.toHaveBeenCalled();
    expect(dlg.textContent).toContain('DNS Cascade');
    expect(dlg.textContent).toContain('Core Engine');
    expect(dlg.textContent).toContain('401 Unauthorized');
    expect(dlg.textContent).toContain('model switched to gpt-4o-mini');
    expect(dlg.textContent).toContain('Проверенные инструменты: 1');
    expect(dlg.textContent).toContain('get_desync_and_failover');

    clickButton(dlg, /Enable FakeIP/i);
    await flushPromises(8);
    const confirmDlg = Array.from(host.querySelectorAll('[role="dialog"]')).at(-1) as HTMLElement;
    expect(confirmDlg.textContent).toContain('disable_fakeip: true → false');
    clickButton(confirmDlg, /Применить/i);
    await flushPromises(10);

    expect(execCalls[0]).toMatchObject({ steps: [{ patch }], dry_run: true, confirm_high_risk: false });
    expect(execCalls[1]).toMatchObject({ steps: [{ patch }], dry_run: false, confirm_high_risk: true });
    expect(dlg.textContent).toContain('Исправлено (2 → 0)');
    closeAllModals();
  });

  it('AiChatModal sends history to /api/diagnostics/ai-chat and executes remediation_plan step', async () => {
    closeAllModals();
    const { openAiChatModal } = await import('./modals/AiChatModal');
    const chatPayloads: Array<Record<string, unknown>> = [];
    const execCalls: Array<Record<string, unknown>> = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const body = init?.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : {};
        if (url.startsWith('/api/diagnostics/ai-chat')) {
          chatPayloads.push(body);
          return jsonResponse({
            ok: true,
            answer: '## Совет\n1. Сбросить кэш DNS',
            tool_trace: [{ tool: 'run_live_probe', duration_ms: 88, summary: 'timeout' }],
            remediation_plan: [
              { fix_id: 'flush_core_dns', label: 'Flush DNS', reason: 'Clear stale', risk_tier: 'safe', advisory_only: false },
            ],
          });
        }
        if (url.startsWith('/api/diagnostics/remediation/execute')) {
          execCalls.push(body);
          return jsonResponse({
            ok: true,
            results: [{ ok: true, status: 'resolved', before_findings: 1, after_findings: 0, message: 'Flushed' }],
          });
        }
        return jsonResponse({ ok: true });
      }),
    );

    const host = mount(
      <div>
        <ModalHost />
        <ToastHost />
      </div>,
    );
    act(() => openAiChatModal());
    const dlg = await waitForDialog(host);
    const input = dlg.querySelector('input[type="text"]') as HTMLInputElement;
    setInputValue(input, 'Первый вопрос');
    clickButton(dlg, /Отправить/i);
    await flushPromises(10);

    setInputValue(input, 'Второй вопрос');
    clickButton(dlg, /Отправить/i);
    await flushPromises(10);

    expect(chatPayloads.length).toBe(2);
    expect(chatPayloads[1]?.message).toBe('Второй вопрос');
    const sentHistory = chatPayloads[1]?.history as Array<{ role: string; content: string }>;
    expect(sentHistory.some((m) => m.role === 'user' && m.content === 'Первый вопрос')).toBe(true);
    expect(dlg.querySelector('.ty-ai-md h2')?.textContent).toBe('Совет');
    expect(dlg.querySelector('.ty-ai-md ol li')?.textContent).toBe('Сбросить кэш DNS');

    clickButton(dlg, /Flush DNS/i);
    await flushPromises(8);
    expect(execCalls[0]).toMatchObject({ steps: [{ fix_id: 'flush_core_dns' }], dry_run: false, confirm_high_risk: false });
    expect(dlg.textContent).toContain('Исправлено (1 → 0)');
    closeAllModals();
  });

  it('parseFixOutcome treats status=failed with target_resolved=false as error, not unresolved', async () => {
    const { parseFixOutcome } = await import('./modals/remediationUi');
    expect(parseFixOutcome({ ok: false, status: 'failed', target_resolved: false, message: 'boom' })).toMatchObject({
      state: 'error',
      tone: 'error',
    });
    expect(parseFixOutcome({ ok: false, status: 'unresolved', target_resolved: false, message: 'still broken' })).toMatchObject({
      state: 'unresolved',
      tone: 'warn',
    });
    expect(parseFixOutcome({ ok: false, status: 'rolled_back', rolled_back: true, target_resolved: false })).toMatchObject({
      state: 'rollback',
      tone: 'warn',
    });
  });

  it('FlightRecorderModal classifies statuses, filters records, displays full telemetry and clears ring', async () => {
    let cleared = false;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = (init?.method || 'GET').toUpperCase();
        if (url.startsWith('/api/diagnostics/flight/clear') && method === 'POST') {
          cleared = true;
          return jsonResponse({ ok: true });
        }
        if (url.startsWith('/api/diagnostics/flight')) {
          return jsonResponse({
            count: 3,
            total_in_ring: 128,
            blocked_ring_total: 40,
            entries: [
              {
                id: 1704,
                timestamp_ms: 1798621050755,
                status: 'error',
                stage: 'relay',
                network: 'tcp',
                host: 'discord.com',
                destination: '162.159.135.232:443',
                source: '192.168.1.143:18245',
                inbound: 'ebpf/ebpf-in',
                outbound: 'desync-discord_desync',
                leaf_outbound: 'desync-discord_desync',
                desync_strategy: '#19 FakeSplit/DataNoAck (verified_32k)',
                dns_upstream: 'https://1.1.1.1/dns-query',
                resolved_ips: ['162.159.135.232'],
                rule: 'rule_set=trs-discord => route(desync-discord_desync)',
                dial_ms: 25,
                ttfb_ms: 29,
                duration_ms: 3750,
                download: 234,
                upload: 600,
                error_kind: 'connect_timeout',
                error_detail: 'desync: upstream stalled in cap window',
              },
              {
                id: 1705,
                timestamp_ms: 1798621060000,
                status: 'dial_failed',
                stage: 'dial',
                network: 'tcp',
                host: 'o278969.ingest.sentry.io',
                destination: 'o278969.ingest.sentry.io:443',
                source: '192.168.1.143:37181',
                inbound: 'ebpf/ebpf-in',
                outbound: 'block',
                leaf_outbound: 'block',
                rule: 'rule_set=[trs-ads_hagezi_pro] => route(block)',
                error_kind: 'io_other',
                error_detail: 'blocked by outbound',
              },
              {
                id: 1706,
                timestamp_ms: 1798621070000,
                status: 'closed_by_api',
                stage: 'completed',
                network: 'udp',
                host: 'ru.p2psy2.mijia.tech',
                destination: '169.197.116.186:32100',
                source: '192.168.1.195:27925',
                inbound: 'ebpf/ebpf-in',
                outbound: 'sel-Main',
                leaf_outbound: 'Estonia Edge',
                duration_ms: 180021,
                download: 20,
                upload: 284,
              },
            ],
          });
        }
        return jsonResponse({ ok: true });
      }),
    );

    const { openFlightRecorderModal, classifyFlightRecord } = await import('./modals/FlightRecorderModal');
    expect(classifyFlightRecord({ status: 'dial_failed', outbound: 'block', error_detail: 'blocked by outbound' }).text).toBe('BLK');
    expect(classifyFlightRecord({ status: 'closed_by_api', stage: 'completed' }).text).toBe('OK');
    expect(classifyFlightRecord({ status: 'error', error_kind: 'connect_timeout' }).text).toBe('ERR');

    const host = mount(
      <div>
        <ModalHost />
        <ToastHost />
      </div>,
    );
    act(() => openFlightRecorderModal());
    const dlg = await waitForDialog(host);
    await flushPromises(8);

    // Full telemetry of selected first entry is rendered
    expect(dlg.textContent).toContain('#19 FakeSplit/DataNoAck (verified_32k)');
    expect(dlg.textContent).toContain('desync: upstream stalled in cap window');
    expect(dlg.textContent).toContain('162.159.135.232:443');
    expect(dlg.textContent).toContain('192.168.1.143:18245');
    expect(dlg.textContent).toContain('https://1.1.1.1/dns-query');
    expect(dlg.textContent).toContain('rule_set=trs-discord => route(desync-discord_desync)');

    // Protocol filter UDP narrows list to the UDP entry and shows leaf node
    clickButton(dlg, /^UDP$/);
    await flushPromises(4);
    expect(dlg.textContent).toContain('Estonia Edge');
    expect(dlg.textContent).not.toContain('o278969.ingest.sentry.io');

    // Clear button hits POST /api/diagnostics/flight/clear
    clickButton(dlg, /Очистить/i);
    await flushPromises(6);
    expect(cleared).toBe(true);
    closeAllModals();
  });
});

describe('v2.0.5-beta.8 parity fixes for Diagnostic & Monitoring modals', () => {
  beforeEach(async () => {
    await initI18n('ru');
    localStorage.clear();
    seedAppStore();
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

  it('AddressesModal shows probing indicator and empty results message', async () => {
    let resolveCheck!: (res: Response) => void;
    vi.stubGlobal(
      'fetch',
      vi.fn((input: RequestInfo | URL) => {
        const url = String(input);
        if (url.startsWith('/api/diagnostics/address-check')) {
          return new Promise<Response>((resolve) => {
            resolveCheck = resolve;
          });
        }
        return Promise.resolve(jsonResponse({ ok: true, counters: {}, addresses: [] }));
      }),
    );

    const { openAddressesModal } = await import('./modals/AddressesModal');
    const host = mount(<ModalHost />);
    act(() => openAddressesModal());
    const dlg = await waitForDialog(host);
    await flushPromises(6);

    const hostInput = dlg.querySelector('input[placeholder="rr1---sn.googlevideo.com"]') as HTMLInputElement;
    setInputValue(hostInput, 'empty.example');
    clickButton(dlg, /^Проверить$/);
    await flushPromises(2);
    expect(dlg.textContent).toContain('Выполняется TCP/TLS-проверка...');

    resolveCheck(jsonResponse({ ok: true, results: [] }));
    await flushPromises(6);
    expect(dlg.textContent).toContain('Адреса не возвращены');
  });

  it('LeakCheckModal handles inconclusive, shared, disabled TLS verification, and empty detour', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.startsWith('/api/diagnostics/leak-check/start')) {
          return jsonResponse({
            data: {
              mode: 'plus',
              ip_leak: { proxy_online: true, direct_ip: '1.1.1.1', proxy_ip: '2.2.2.2' },
              dns_leak: {
                verdict: 'inconclusive',
                dns_leaked: false,
                router_dns_status: 'unavailable',
                dns_servers: [{ ip: '9.9.9.9', verdict: 'shared', is_public: true }],
                wan_dns_capture: { interface: 'eth0', queries: 0, status: 'not_observed' },
                doh_tls_probe: { server: 'https://dns.quad9.net/dns-query', status: 'verified', router_verification_disabled: true },
                configured_dns: [{ tag: 'dns-main', server: 'dns.quad9.net', protocol: 'https', encrypted: true }],
              },
            },
          });
        }
        return jsonResponse({ ok: true });
      }),
    );

    const { openLeakCheckModal } = await import('./modals/LeakCheckModal');
    const host = mount(<ModalHost />);
    act(() => openLeakCheckModal());
    const dlg = await waitForDialog(host);
    await flushPromises(8);

    expect(dlg.textContent).toContain('Владелец резолвера не подтверждён. Надёжный вердикт об утечке невозможен.');
    expect(dlg.textContent).toContain('Не подтверждён');
    expect(dlg.textContent).not.toContain('Публичный DNS');
    expect(dlg.textContent).toContain('Проверка TLS отключена в конфигурации DNS роутера');
    expect(dlg.textContent).toContain('Наблюдения за DNS роутера недоступны');
    expect(dlg.textContent).toContain('Явный detour для DNS не задан; действует стандартная маршрутизация');
    expect(dlg.querySelector('label[title*="Plus проверяет"]')).not.toBeNull();
  });

  it('RouteExplainModal renders undetermined, custom s5.name, rule_evidence, dns_resolution, Device Trace Select & QoS controls', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.startsWith('/api/diagnostics/config-plan')) {
        return jsonResponse({
          warnings: [],
          route_warnings: [],
          route_regressions: [{ target: 'discord.gg', undetermined: true, reason: 'No cached list' }],
        });
      }
      if (url.startsWith('/api/diagnostics/route-explain')) {
        return jsonResponse({
          verdict: 'proxied',
          stages: {
            '5_nftables_interception': { name: 'Custom eBPF Hook', table: 'inet', chain: 'tc', action: 'mark', intercepted: true },
          },
          engine_route_check: {
            outbound: 'sel-Main',
            matched_rule: 'domain_suffix:discord.gg',
            rule_evidence: 'rule_set:trs-discord',
            dns_resolution: 'remote_proxy',
          },
        });
      }
      if (url.startsWith('/api/network/interfaces')) {
        return jsonResponse({
          clients: [{ ip: '192.168.1.77', hostname: 'Studio-Mac' }],
        });
      }
      if (url.startsWith('/api/devices/qos') && (init?.method || 'GET').toUpperCase() === 'POST') {
        return jsonResponse({ ok: true, qos_profile: 'boost' });
      }
      if (url.startsWith('/api/diagnostics/device-trace')) {
        return jsonResponse({
          ok: true,
          ip: '192.168.1.77',
          device: { custom_name: 'Studio-Mac', mac: 'aa:bb:cc:dd:ee:77' },
          qos: {
            profile: 'boost',
            base_profile: 'gaming',
            boost_duration_mins: 15,
            remaining_secs: 75,
            runtime: { dscp_only: true },
          },
          matched_sections: [],
          connections: {
            total: 1,
            tcp_count: 1,
            udp_count: 0,
            by_outbound: {},
            sample: [
              {
                id: 'c1',
                network: 'tcp',
                host: 'stream.example',
                port: '443',
                fake_ip: '198.18.0.5',
                outbound: 'sel-Main',
                outbound_label: 'Main',
                final_node: 'Tokyo Edge',
                chains: ['sel-Main', 'Tokyo Edge'],
                rule: 'rule=main',
              },
            ],
          },
          events: [{ component: 'qos', message: 'Boost activated' }],
        });
      }
      return jsonResponse({ ok: true });
    });
    vi.stubGlobal('fetch', fetchMock);

    const { openRouteExplainModal } = await import('./modals/RouteExplainModal');
    const host = mount(
      <div>
        <ModalHost />
        <ToastHost />
      </div>,
    );
    act(() => openRouteExplainModal());
    const dlg = await waitForDialog(host);
    await flushPromises(10);

    expect(dlg.textContent).toContain('Не определено');
    expect(dlg.textContent).toContain('Custom eBPF Hook');
    expect(dlg.textContent).toContain('rule_set:trs-discord');
    expect(dlg.textContent).toContain('Домен разрешается на стороне удалённого прокси');

    clickButton(dlg, /Трассировка устройства/i);
    await flushPromises(8);
    const devSelect = dlg.querySelector('select') as HTMLSelectElement;
    expect(devSelect.textContent).toContain('— Выберите устройство —');
    expect(devSelect.textContent).toContain('Studio-Mac (192.168.1.77)');

    act(() => {
      devSelect.value = '192.168.1.77';
      devSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises(8);

    expect(dlg.textContent).toContain('aa:bb:cc:dd:ee:77');
    expect(dlg.textContent).toContain('boost (01:15) → gaming');
    expect(dlg.textContent).toContain('Режим DSCP-маркировки');
    expect(dlg.textContent).toContain('Нет совпадающих секций');
    expect(dlg.textContent).toContain('stream.example:443');
    expect(dlg.textContent).toContain('FakeIP: 198.18.0.5');
    expect(dlg.textContent).toContain('Main → Tokyo Edge');
    expect(dlg.textContent).toContain('[qos] Boost activated');

    clickButton(dlg, /^Boost 15м$/);
    await flushPromises(8);
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/devices/qos',
      expect.objectContaining({
        method: 'POST',
        body: JSON.stringify({ ip: '192.168.1.77', profile: 'boost', duration_minutes: 15 }),
      }),
    );
  });

  it('TlsProbeModal omits default http_get, NetworkModals show labels, UtilityModals sort & forward riskTier, DiagnosticView renders Entware & Support Bundle', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.startsWith('/api/diagnostics/mtu-scan')) {
        return jsonResponse({ ok: true, all_failed: true, target: '9.9.9.9', results: [] });
      }
      if (url.startsWith('/api/diagnostics/doctor/fix')) {
        return jsonResponse({ ok: true, message: 'Config fix applied' });
      }
      return jsonResponse({ ok: true });
    });
    vi.stubGlobal('fetch', fetchMock);

    const { openTlsProbeModal } = await import('./modals/TlsProbeModal');
    const { openMtuScanModal, openSpeedtestModal } = await import('./diagnostic/NetworkModals');
    const { openDiagnosticsModal } = await import('./modals/UtilityModals');

    const host = mount(
      <div>
        <ModalHost />
        <ToastHost />
      </div>,
    );

    // TlsProbeModal empty httpGet by default
    act(() => openTlsProbeModal());
    const tlsDlg = await waitForDialog(host);
    clickButton(tlsDlg, /Проверить TLS/i);
    await flushPromises(6);
    const tlsCall = fetchMock.mock.calls.find(([u]) => String(u).includes('/api/diagnostics/probe-tls'));
    expect(JSON.parse(String(tlsCall?.[1]?.body || '{}')).http_get).toBeUndefined();
    closeAllModals();
    await flushPromises(2);

    // NetworkModals labels + allFailed suggestion
    act(() => openMtuScanModal());
    const mtuDlg = await waitForDialog(host);
    expect(mtuDlg.textContent).toContain('Целевой хост');
    clickButton(mtuDlg, /Сканировать MTU/i);
    await flushPromises(6);
    expect(mtuDlg.textContent).toContain('(1.1.1.1, 8.8.8.8, 77.88.8.8)');
    closeAllModals();
    await flushPromises(2);

    act(() => openSpeedtestModal());
    const spdDlg = await waitForDialog(host);
    expect(spdDlg.textContent).toContain('Размер');
    expect(spdDlg.textContent).toContain('Канал');
    expect(spdDlg.textContent).toContain('Зеркало');
    closeAllModals();
    await flushPromises(2);

    // UtilityModals severity sorting + both repair buttons + per-item quickFix + riskTier forwarding
    const quickFixSpy = vi.fn();
    act(() =>
      openDiagnosticsModal({
        running: false,
        completedCount: 2,
        checks: [
          { id: 'ok1', label: 'OK Check', status: 'ok', detail: 'OK', items: [] },
          {
            id: 'err1',
            label: 'Error Check',
            status: 'error',
            detail: 'Failed',
            quickFix: { id: 'fix_card', label: 'Fix Card', riskTier: 'config_change' },
            items: [
              { key: 'Item1', value: 'Broken', state: 'error', quickFixId: 'fix_item', quickFixLabel: 'Fix Item' },
            ],
          },
        ],
        onRunChecks: () => undefined,
        onOpenDoctor: () => undefined,
        onOpenAiDoctor: () => undefined,
        onQuickFix: quickFixSpy as (fixId: string, label?: string) => void,
      }),
    );
    const diagDlg = await waitForDialog(host);
    const titles = Array.from(diagDlg.querySelectorAll('.tachyon_diagnostic_alert__title')).map((el) => el.textContent);
    expect(titles[0]).toContain('Error Check');
    expect(titles[1]).toContain('OK Check');
    expect(diagDlg.textContent).toContain('Автоисправление');
    expect(diagDlg.textContent).toContain('ИИ-доктор');
    clickButton(diagDlg, /Fix Card/i);
    expect(quickFixSpy).toHaveBeenCalledWith('fix_card', 'Fix Card', 'config_change');
    clickButton(diagDlg, /Fix Item/i);
    expect(quickFixSpy).toHaveBeenCalledWith('fix_item', 'Fix Item', 'safe');
    closeAllModals();
    await flushPromises(2);

    // Entware Environment row + Support Bundle button in OperationsDock
    appStore.setState({
      bootstrap: {
        version: '2.0.5-beta.8',
        platform: {
          is_entware: true,
          is_keenetic: true,
          storage_kind: 'usb_external',
          storage_fs: 'ext4',
          firewall: 'iptables',
          storage_mount: '/opt',
        },
        system: { router_model: 'Keenetic Peak' },
      },
    });
    const diagHost = mount(
      <div>
        <DiagnosticView navKey="diagnostic" />
        <ModalHost />
      </div>,
    );
    await flushPromises(6);
    expect(diagHost.textContent).toContain('Среда');
    expect(diagHost.textContent).toContain('Keenetic Entware · USB ext4 · iptables');
    expect(diagHost.textContent).toContain('/opt');
    expect(diagHost.textContent).toContain('Пакет поддержки');
    clickButton(diagHost, /Пакет поддержки/i);
    const sbDlg = await waitForDialog(diagHost);
    expect(sbDlg.getAttribute('data-modal-id')).toBe('diag-support-bundle');
    closeAllModals();
  });

  it('MonitoringView close-filtered aborts with toast when matched === 0 and shows filter summary when > 0', async () => {
    vi.stubGlobal('WebSocket', FakeWebSocket as unknown as typeof WebSocket);
    let matchedCount = 0;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.startsWith('/api/core/connections/close-filtered')) {
          return jsonResponse({
            ok: true,
            matched: matchedCount,
            sample: matchedCount > 0 ? [{ id: 'c1', source_ip: '192.168.1.50', host: 'example.com', outbound: 'direct' }] : [],
          });
        }
        return jsonResponse({ ok: true, connections: [] });
      }),
    );

    const host = mount(
      <div>
        <MonitoringView navKey="monitoring" />
        <ModalHost />
        <ToastHost />
      </div>,
    );
    await flushPromises(6);

    const searchInput = host.querySelector('#monitoring-search') as HTMLInputElement;
    setInputValue(searchInput, 'example.com');
    await flushPromises(2);

    clickButton(host, /Сброс фильтра/i);
    await flushPromises(6);
    expect(host.querySelector('[role="dialog"]')).toBeNull();
    expect(getToasts().some((t) => t.kind === 'info' && t.message.includes('Нет активных соединений ядра по текущему фильтру'))).toBe(true);

    matchedCount = 1;
    clickButton(host, /Сброс фильтра/i);
    const previewDlg = await waitForDialog(host);
    await flushPromises(4);
    expect(previewDlg.textContent).toContain('Фильтры: Хост=example.com');
    closeAllModals();
  });

  it('TDD parity: MonitoringView removes Router chip & disables close buttons when core stopped, OperationsDock disables service-dependent tools during transition, HealthChecksPanel Expand all / Collapse healthy', async () => {
    const { OperationsDock } = await import('./diagnostic/OperationsDock');

    // 1. MonitoringView: no Router chip, close buttons disabled when !coreRunning
    FakeWebSocket.instances = [];
    FakeWebSocket.shouldFail = false;
    vi.stubGlobal('WebSocket', FakeWebSocket as unknown as typeof WebSocket);
    appStore.setState({ status: { ok: true, running: false, core_running: false } });
    vi.stubGlobal(
      'fetch',
      vi.fn(async () =>
        jsonResponse({
          ok: true,
          connections: [
            {
              id: 'c-stopped-1',
              source: 'core',
              network: 'tcp',
              src_ip: '192.168.1.50',
              dst_ip: '1.1.1.1',
              dst_port: 443,
              host: 'example.com',
              outbound: 'direct',
              download: 100,
              upload: 50,
            },
          ],
          clash: { connections: [] },
        }),
      ),
    );

    const monHost = mount(<MonitoringView navKey="monitoring" />);
    await flushPromises(6);
    const connWs = FakeWebSocket.instances.find((ws) => ws.url.includes('/api/core/ws/connections'));
    expect(connWs).toBeDefined();
    act(() => {
      connWs!.emitOpen();
      connWs!.emitJson({
        connections: [
          {
            id: 'c-stopped-1',
            source: 'core',
            network: 'tcp',
            src_ip: '192.168.1.50',
            dst_ip: '1.1.1.1',
            dst_port: 443,
            host: 'example.com',
            outbound: 'direct',
            download: 100,
            upload: 50,
          },
        ],
      });
    });
    await flushPromises(4);
    expect(monHost.querySelector('.tachyon_monitoring-page__router-chip')).toBeNull();
    const closeAllBtn = monHost.querySelector('#monitoring-close-all') as HTMLButtonElement;
    expect(closeAllBtn.disabled).toBe(true);
    const rowCloseBtn = monHost.querySelector('[data-close-conn="c-stopped-1"]') as HTMLButtonElement;
    expect(rowCloseBtn).not.toBeNull();
    expect(rowCloseBtn.disabled).toBe(true);

    // 2. OperationsDock: disables service-dependent utility buttons while start/stop/restart transition is in progress
    let resolveRestart!: (v: JsonRecord) => void;
    vi.spyOn(endpoints.core, 'restart').mockImplementation(
      () =>
        new Promise((res) => {
          resolveRestart = res as (v: JsonRecord) => void;
        }),
    );
    appStore.setState({ status: { ok: true, running: true, core_running: true } });
    const dockHost = mount(
      <OperationsDock
        onOpenLeakCheck={vi.fn()}
        onOpenMtuScan={vi.fn()}
        onOpenSpeedtest={vi.fn()}
        onOpenStability={vi.fn()}
        onOpenTlsProbe={vi.fn()}
        onOpenRouteExplain={vi.fn()}
        onOpenServiceCheck={vi.fn()}
        onOpenAddresses={vi.fn()}
        onOpenDoctorReport={vi.fn()}
        onOpenViewLogs={vi.fn()}
        onOpenCoreConfig={vi.fn()}
        onOpenGlobalCheck={vi.fn()}
        onOpenSupportBundle={vi.fn()}
        onOpenPrometheusMetrics={vi.fn()}
      />,
    );
    const restartBtn = clickButton(dockHost, /Перезапустить Tachyon/i);
    expect(restartBtn.disabled).toBe(true);
    const leakBtn = Array.from(dockHost.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Проверка утечек IP и DNS'),
    ) as HTMLButtonElement;
    expect(leakBtn.disabled).toBe(true);
    const doctorBtn = Array.from(dockHost.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Запустить восстановление'),
    ) as HTMLButtonElement;
    expect(doctorBtn.disabled).toBe(true);
    await act(async () => {
      resolveRestart({ ok: true });
    });
    await flushPromises(4);
    expect(leakBtn.disabled).toBe(false);

    // 3. HealthChecksPanel: Expand all / Collapse healthy buttons
    vi.stubGlobal('fetch', buildDiagnosticsFetchMock({ fakeipOk: false }));
    const hcHost = mount(
      <>
        <HealthChecksPanel />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await act(async () => {
      clickButton(hcHost, /Запустить диагностику/i);
    });
    await flushPromises(12);
    closeAllModals();

    const expandAllBtn = hcHost.querySelector('[data-checks-expand-all]') as HTMLButtonElement;
    const collapseHealthyBtn = hcHost.querySelector('[data-checks-collapse-healthy]') as HTMLButtonElement;
    expect(expandAllBtn).not.toBeNull();
    expect(collapseHealthyBtn).not.toBeNull();

    act(() => expandAllBtn.click());
    expect(hcHost.querySelectorAll('.tachyon_diagnostic_alert--expanded').length).toBeGreaterThanOrEqual(4);

    act(() => collapseHealthyBtn.click());
    const expandedAlerts = Array.from(hcHost.querySelectorAll('.tachyon_diagnostic_alert--expanded'));
    expect(expandedAlerts.some((el) => el.classList.contains('tachyon_diagnostic_alert--success'))).toBe(false);
    expect(expandedAlerts.some((el) => el.classList.contains('tachyon_diagnostic_alert--error'))).toBe(true);
  });

  it('loads Fuzzer section domains from condition_refs, community_lists, and rulesets preview fallback', async () => {
    const { StrategyFuzzerModalContent } = await import('./modals/StrategyFuzzerModal');
    const previewSpy = vi.spyOn(endpoints.rulesets, 'preview').mockResolvedValue({
      ok: true,
      items: ['hdrezka.ag', 'rezka.ag', '198.51.100.1', '!skip.example'],
      total: 4,
    });
    vi.spyOn(endpoints.fuzzer, 'status').mockResolvedValue({ ok: true, running: false, results: [] });
    vi.spyOn(endpoints.fuzzer, 'deviceProfiles').mockResolvedValue({ ok: true, profiles: [] });
    vi.spyOn(endpoints.fuzzer, 'patterns').mockResolvedValue({ ok: true, patterns: {} });
    vi.spyOn(endpoints.devices, 'networkInterfaces').mockResolvedValue({ ok: true, arp: [], leases: [] });

    appStore.setState({
      store: {
        sections: [
          {
            id: 'Zapret2',
            label: 'Youtube',
            enabled: true,
            action: 'connection',
            connection_type: 'desync',
            condition_refs: ['cond_yt'],
          },
          {
            id: 'Movies',
            label: 'Movies',
            enabled: true,
            action: 'connection',
            connection_type: 'desync',
            condition_refs: ['cond_rezka'],
          },
        ],
        conditions: [
          {
            id: 'cond_yt',
            enabled: true,
            user_domains: ['custom-yt.example', 'domain:m.youtube.com'],
            community_lists: ['youtube', 'youtube_images'],
          },
          {
            id: 'cond_rezka',
            enabled: true,
            community_lists: ['hdrezka'],
          },
        ],
        outbound_sources: [],
      },
    });

    const host = mount(
      <>
        <StrategyFuzzerModalContent modalId="test-fuzzer" options={{ initialRuleSection: 'Zapret2' }} />
        <ToastHost />
      </>,
    );
    await flushPromises(8);

    await act(async () => {
      clickButton(host, /Домены из секции/i);
    });
    await flushPromises(6);

    const textarea = host.querySelector('textarea.ty-fuzzer-custom') as HTMLTextAreaElement | null;
    expect(textarea).not.toBeNull();
    expect(textarea?.value).toContain('custom-yt.example');
    expect(textarea?.value).toContain('m.youtube.com');
    expect(textarea?.value).toContain('www.youtube.com');
    expect(textarea?.value).toContain('googlevideo.com');
    expect(textarea?.value).toContain('i.ytimg.com');
    expect(textarea?.value).toContain('yt3.ggpht.com');
    expect(getToasts().some((t) => t.message.includes('нет доменов'))).toBe(false);

    // Switch to Movies section with unmapped community list -> preview API fallback
    const secSelect = host.querySelector('#fz-section') as HTMLSelectElement;
    act(() => {
      secSelect.value = 'Movies';
      secSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises(4);

    await act(async () => {
      clickButton(host, /Домены из секции/i);
    });
    await flushPromises(8);

    expect(previewSpy).toHaveBeenCalledWith({ name: 'community:hdrezka', limit: 20 });
    expect(textarea?.value).toContain('hdrezka.ag');
    expect(textarea?.value).toContain('rezka.ag');
    expect(textarea?.value).not.toContain('198.51.100.1');
    expect(textarea?.value).not.toContain('skip.example');
  });

  it('shows destination port for IP-only connections in ConnectionsTable (#913)', () => {
    const base = {
      source: 'core' as const,
      network: 'tcp',
      srcIp: '192.168.8.140',
      outbound: 'direct',
      chains: ['direct'],
      rule: '',
      download: 128,
      upload: 64,
      startTs: 0,
    };
    const conns = [
      { ...base, id: 'ipv4-port', dstIp: '134.168.255.247', dstPort: 21360, host: '134.168.255.247' },
      { ...base, id: 'ipv6-port', dstIp: '2a02:6b8::1', dstPort: 443, host: '2a02:6b8::1' },
      { ...base, id: 'domain-ip', dstIp: '1.1.1.1', dstPort: 443, host: 'web.poecdn.com' },
      { ...base, id: 'ipv4-noport', dstIp: '10.0.0.1', dstPort: 0, host: '10.0.0.1' },
    ];
    const root = mount(<ConnectionsTable connections={conns} closingId={null} onCloseConnection={() => {}} />);
    const rows = Array.from(root.querySelectorAll('tbody tr'));
    expect(rows.length).toBe(4);

    const row0Host = rows[0].querySelector('.tachyon_monitoring-page__host-link');
    expect(row0Host?.textContent).toBe('134.168.255.247:21360');
    expect(row0Host?.getAttribute('data-copy-value')).toBe('134.168.255.247:21360');
    expect(row0Host?.getAttribute('title')).toBe('134.168.255.247:21360');
    expect(rows[0].querySelector('.tachyon_monitoring-page__cell-sub')).toBeNull();

    const row1Host = rows[1].querySelector('.tachyon_monitoring-page__host-link');
    expect(row1Host?.textContent).toBe('[2a02:6b8::1]:443');
    expect(row1Host?.getAttribute('data-copy-value')).toBe('[2a02:6b8::1]:443');
    expect(rows[1].querySelector('.tachyon_monitoring-page__cell-sub')).toBeNull();

    const row2Host = rows[2].querySelector('.tachyon_monitoring-page__host-link');
    const row2Sub = rows[2].querySelector('.tachyon_monitoring-page__cell-sub');
    expect(row2Host?.textContent).toBe('web.poecdn.com');
    expect(row2Sub?.textContent).toBe('1.1.1.1:443');

    const row3Host = rows[3].querySelector('.tachyon_monitoring-page__host-link');
    expect(row3Host?.textContent).toBe('10.0.0.1');
    expect(rows[3].querySelector('.tachyon_monitoring-page__cell-sub')).toBeNull();
  });

  it('shows clear version-mismatch message instead of raw not found on HTTP 404 diagnostic checks', async () => {
    const { ApiError } = await import('../../api/client');
    vi.spyOn(endpoints.diagnostics, 'dnsAvailable').mockRejectedValue(new ApiError('not found', 404));
    vi.spyOn(endpoints.diagnostics, 'coreCheck').mockRejectedValue(new ApiError('not found', 404));
    vi.spyOn(endpoints.diagnostics, 'nftCheck').mockRejectedValue(new ApiError('not found', 404));
    vi.spyOn(endpoints.diagnostics, 'inboundsCheck').mockRejectedValue(new ApiError('not found', 404));
    vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({});
    vi.spyOn(endpoints.core, 'telemetrySnapshot').mockResolvedValue({});
    vi.spyOn(endpoints.dns, 'fakeipCheck').mockResolvedValue({ ok: true, fakeip_ok: true });

    const root = mount(
      <>
        <HealthChecksPanel />
        <ModalHost />
      </>,
    );
    await flushPromises();
    const runBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      /запустить|провер/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => runBtn.click());
    await flushPromises();
    await flushPromises();
    expect(root.textContent).toContain('404');
    expect(root.textContent).toContain('Ctrl+Shift+R');
  });

  it('probes direct interface outbound tag when no sel-<id> selector exists', async () => {
    appStore.setState({
      store: {
        sections: [
          {
            id: 'Main',
            label: 'Main',
            enabled: true,
            action: 'connection',
            connection_type: 'interface',
            outbound_source_refs: ['src_Phobos'],
          },
        ],
      },
    });
    vi.spyOn(endpoints.diagnostics, 'dnsAvailable').mockResolvedValue({ ok: true, dns_status: true, bootstrap_dns_status: true, dns_on_router: true, dhcp_config_status: true });
    vi.spyOn(endpoints.diagnostics, 'coreCheck').mockResolvedValue({ ok: true, tachyon_core_installed: true, tachyon_core_version_ok: true, tachyon_core_service_exist: true, tachyon_core_autostart_disabled: true, tachyon_core_process_running: true, tachyon_core_ports_listening: true });
    vi.spyOn(endpoints.diagnostics, 'nftCheck').mockResolvedValue({ ok: true, not_applicable: 1 });
    vi.spyOn(endpoints.diagnostics, 'inboundsCheck').mockResolvedValue({ ok: true, enabled_count: 0, items: [] });
    vi.spyOn(endpoints.dns, 'fakeipCheck').mockResolvedValue({ ok: true, fakeip_enabled: false });
    vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({
      section_cache: {
        Main: {
          outboundMetadata: {
            names: { 'iface-src_Phobos': 'phobos_wg' },
          },
        },
      },
    });
    vi.spyOn(endpoints.core, 'telemetrySnapshot').mockResolvedValue({
      proxies: {
        'iface-src_Phobos': { type: 'Direct', history: [{ delay: 76 }] },
      },
    });
    const delaySpy = vi.spyOn(endpoints.core, 'nodeDelay').mockResolvedValue({ ok: true, delay_ms: 76 });

    const root = mount(
      <>
        <HealthChecksPanel />
        <ModalHost />
      </>,
    );
    await flushPromises();
    const runBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      /запустить|провер/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => runBtn.click());
    await flushPromises();
    await flushPromises();
    expect(delaySpy).toHaveBeenCalledWith({ tag: 'iface-src_Phobos' });
    expect(root.textContent).toContain('76ms');
    expect(root.textContent).not.toContain('Нет ответа');
  });

  it('resolves single amnezia_config source tag from store when section_cache is empty', async () => {
    appStore.setState({
      store: {
        sections: [
          {
            id: 'Main',
            label: 'Main',
            enabled: true,
            action: 'connection',
            connection_type: 'proxy',
            outbound_source_refs: ['src_rtest'],
          },
        ],
        outbound_sources: [
          {
            id: 'src_rtest',
            name: 'rtest',
            enabled: true,
            source_type: 'amnezia_config',
          },
        ],
      },
      bootstrap: { system: { firewall_backend: 'nftables' } },
    });
    vi.spyOn(endpoints.diagnostics, 'dnsAvailable').mockResolvedValue({ ok: true, dns_status: true, bootstrap_dns_status: true, dns_on_router: true, dhcp_config_status: true });
    vi.spyOn(endpoints.diagnostics, 'coreCheck').mockResolvedValue({ ok: true, tachyon_core_installed: true, tachyon_core_version_ok: true, tachyon_core_service_exist: true, tachyon_core_autostart_disabled: true, tachyon_core_process_running: true, tachyon_core_ports_listening: true });
    vi.spyOn(endpoints.diagnostics, 'nftCheck').mockResolvedValue({ ok: true, not_applicable: 1 });
    vi.spyOn(endpoints.diagnostics, 'inboundsCheck').mockResolvedValue({ ok: true, enabled_count: 0, items: [] });
    vi.spyOn(endpoints.dns, 'fakeipCheck').mockResolvedValue({ ok: true, fakeip_enabled: false });
    vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({ section_cache: {} });
    vi.spyOn(endpoints.core, 'telemetrySnapshot').mockResolvedValue({
      proxies: {
        rtest: { type: 'WireGuard', history: [{ delay: 54 }] },
      },
    });
    const delaySpy = vi.spyOn(endpoints.core, 'nodeDelay').mockResolvedValue({ ok: true, delay_ms: 54 });

    const root = mount(
      <>
        <HealthChecksPanel />
        <ModalHost />
      </>,
    );
    await flushPromises();
    const runBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      /запустить|провер/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => runBtn.click());
    await flushPromises();
    await flushPromises();
    expect(delaySpy).toHaveBeenCalledWith({ tag: 'rtest' });
    expect(root.textContent).toContain('54ms');
    expect(root.textContent).not.toContain('Нет ответа');
  });

  it('resolves amnezia_config cached_nodes tags when explicit name is absent from liveProxies', async () => {
    appStore.setState({
      store: {
        sections: [
          {
            id: 'AWG',
            label: 'AWG',
            enabled: true,
            action: 'connection',
            connection_type: 'proxy',
            outbound_source_refs: ['src_awg'],
          },
        ],
        outbound_sources: [
          {
            id: 'src_awg',
            name: 'Amnezia',
            enabled: true,
            source_type: 'amnezia_config',
            cached_nodes: [{ tag: 'WARPv3_41', protocol: 'wireguard' }],
          },
        ],
      },
      bootstrap: { system: { firewall_backend: 'nftables' } },
    });
    vi.spyOn(endpoints.diagnostics, 'dnsAvailable').mockResolvedValue({ ok: true, dns_status: true, bootstrap_dns_status: true, dns_on_router: true, dhcp_config_status: true });
    vi.spyOn(endpoints.diagnostics, 'coreCheck').mockResolvedValue({ ok: true, tachyon_core_installed: true, tachyon_core_version_ok: true, tachyon_core_service_exist: true, tachyon_core_autostart_disabled: true, tachyon_core_process_running: true, tachyon_core_ports_listening: true });
    vi.spyOn(endpoints.diagnostics, 'nftCheck').mockResolvedValue({ ok: true, not_applicable: 1 });
    vi.spyOn(endpoints.diagnostics, 'inboundsCheck').mockResolvedValue({ ok: true, enabled_count: 0, items: [] });
    vi.spyOn(endpoints.dns, 'fakeipCheck').mockResolvedValue({ ok: true, fakeip_enabled: false });
    vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({
      section_cache: {
        AWG: {
          outboundMetadata: {
            names: { stale_old_tag: 'Old AWG' },
          },
        },
      },
    });
    vi.spyOn(endpoints.core, 'telemetrySnapshot').mockResolvedValue({
      proxies: {
        WARPv3_41: { type: 'WireGuard', history: [{ delay: 42 }] },
      },
    });
    const delaySpy = vi.spyOn(endpoints.core, 'nodeDelay').mockResolvedValue({ ok: true, delay_ms: 42 });

    const root = mount(
      <>
        <HealthChecksPanel />
        <ModalHost />
      </>,
    );
    await flushPromises();
    const runBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      /запустить|провер/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => runBtn.click());
    await flushPromises();
    await flushPromises();
    expect(delaySpy).toHaveBeenCalledWith({ tag: 'WARPv3_41' });
    expect(root.textContent).toContain('42ms');
    expect(root.textContent).not.toContain('Нет ответа');
  });

  it('uses section_outbound_tags from telemetrySnapshot for single-node keep sections and marks card error when items fail', async () => {
    // 1. Single-node keep sections resolve via section_outbound_tags instead of nonexistent sel-<id>
    appStore.setState({
      store: {
        sections: [
          {
            id: 'YouTube',
            label: 'YouTube',
            enabled: true,
            action: 'connection',
            connection_type: 'proxy',
            fail_policy: 'keep',
            outbound_source_refs: ['src_yt'],
          },
          {
            id: 'sec_mycpo7en_aklzuv',
            label: 'ru',
            enabled: true,
            action: 'connection',
            connection_type: 'proxy',
            fail_policy: 'keep',
            outbound_source_refs: ['src_ru'],
          },
        ],
        outbound_sources: [],
      },
      bootstrap: { system: { firewall_backend: 'nftables' } },
    });
    vi.spyOn(endpoints.diagnostics, 'dnsAvailable').mockResolvedValue({ ok: true, dns_status: true, bootstrap_dns_status: true, dns_on_router: true, dhcp_config_status: true });
    vi.spyOn(endpoints.diagnostics, 'coreCheck').mockResolvedValue({ ok: true, tachyon_core_installed: true, tachyon_core_version_ok: true, tachyon_core_service_exist: true, tachyon_core_autostart_disabled: true, tachyon_core_process_running: true, tachyon_core_ports_listening: true });
    vi.spyOn(endpoints.diagnostics, 'nftCheck').mockResolvedValue({ ok: true, not_applicable: 1 });
    vi.spyOn(endpoints.diagnostics, 'inboundsCheck').mockResolvedValue({ ok: true, enabled_count: 0, items: [] });
    vi.spyOn(endpoints.dns, 'fakeipCheck').mockResolvedValue({ ok: true, fakeip_enabled: false });
    vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({ section_cache: {} });
    vi.spyOn(endpoints.core, 'telemetrySnapshot').mockResolvedValue({
      proxies: {
        'YT-Relay': { type: 'Vless', history: [{ delay: 61 }] },
        'RU-Relay': { type: 'Vless', history: [{ delay: 29 }] },
      },
      section_outbound_tags: {
        YouTube: 'YT-Relay',
        sec_mycpo7en_aklzuv: 'RU-Relay',
      },
    });
    const delaySpy = vi.spyOn(endpoints.core, 'nodeDelay').mockImplementation(async (payload) => {
      const tag = String(payload.tag);
      if (tag === 'YT-Relay') return { ok: true, delay_ms: 61 };
      if (tag === 'RU-Relay') return { ok: true, delay_ms: 29 };
      return { ok: false, delay_ms: 0 };
    });

    const rootOk = mount(
      <>
        <HealthChecksPanel />
        <ModalHost />
      </>,
    );
    await flushPromises();
    const runBtnOk = Array.from(rootOk.querySelectorAll('button')).find((b) =>
      /запустить|провер/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => runBtnOk.click());
    await flushPromises();
    await flushPromises();
    expect(delaySpy).toHaveBeenCalledWith({ tag: 'YT-Relay' });
    expect(delaySpy).toHaveBeenCalledWith({ tag: 'RU-Relay' });
    expect(rootOk.textContent).toContain('61ms');
    expect(rootOk.textContent).toContain('29ms');
    expect(rootOk.textContent).not.toContain('Нет ответа');
    closeAllModals();

    // 2. Mixed ok + error outbound items set card status to error so modal header shows FAIL: 1
    vi.spyOn(endpoints.core, 'nodeDelay').mockImplementation(async (payload) => {
      if (String(payload.tag) === 'YT-Relay') return { ok: true, delay_ms: 55 };
      return { ok: false, delay_ms: 0 };
    });
    vi.spyOn(endpoints.core, 'telemetrySnapshot').mockResolvedValue({
      proxies: {
        'YT-Relay': { type: 'Vless', history: [{ delay: 55 }] },
        'RU-Relay': { type: 'Vless' },
      },
      section_outbound_tags: {
        YouTube: 'YT-Relay',
        sec_mycpo7en_aklzuv: 'RU-Relay',
      },
    });
    const rootErr = mount(
      <>
        <HealthChecksPanel />
        <ModalHost />
      </>,
    );
    await flushPromises();
    const runBtnErr = Array.from(rootErr.querySelectorAll('button')).find((b) =>
      /запустить|провер/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => runBtnErr.click());
    await flushPromises(10);
    const dlg = document.body.querySelector('[role="dialog"]') as HTMLElement;
    expect(dlg).not.toBeNull();
    expect(dlg.textContent).toContain('FAIL: 1');
    expect(dlg.textContent).not.toContain('FAIL: 0');
    closeAllModals();
  });

  it('MonitoringView preserves conntrack direct connections alongside live WS core frames', async () => {
    FakeWebSocket.instances = [];
    FakeWebSocket.shouldFail = false;
    vi.stubGlobal('WebSocket', FakeWebSocket as unknown as typeof WebSocket);
    vi.spyOn(endpoints.core, 'connections').mockResolvedValue({
      connections: [],
      conntrack: [
        {
          id: 'ct-direct-1',
          metadata: {
            network: 'tcp',
            sourceIP: '192.168.1.50',
            destinationIP: '77.88.8.8',
            destinationPort: '443',
            host: 'direct.yandex.ru',
          },
          chains: ['DIRECT'],
          rule: 'nf_conntrack',
          upload: 120,
          download: 340,
        },
      ],
    });
    const host = mount(<MonitoringView navKey="monitoring" />);
    await flushPromises(6);
    const connWs = FakeWebSocket.instances
      .filter((ws) => ws.url.includes('/api/core/ws/connections'))
      .pop();
    expect(connWs).toBeDefined();
    act(() => {
      connWs!.emitOpen();
      connWs!.emitJson({
        connections: [
          {
            id: 'core-proxy-1',
            metadata: {
              network: 'tcp',
              sourceIP: '192.168.1.50',
              destinationIP: '1.1.1.1',
              destinationPort: '443',
              host: 'proxied.example.com',
            },
            chains: ['ProxyNode'],
            rule: 'domain_suffix',
            upload: 500,
            download: 1000,
          },
        ],
      });
    });
    await flushPromises(8);
    expect(host.textContent).toContain('proxied.example.com');
    expect(host.textContent).toContain('direct.yandex.ru');

    // Subsequent WS frame without conntrack must not wipe out conntrack rows.
    act(() => {
      connWs!.emitJson({
        connections: [
          {
            id: 'core-proxy-2',
            metadata: {
              network: 'tcp',
              sourceIP: '192.168.1.50',
              destinationIP: '8.8.8.8',
              destinationPort: '443',
              host: 'proxied2.example.com',
            },
            chains: ['ProxyNode'],
            rule: 'domain_suffix',
            upload: 600,
            download: 1200,
          },
        ],
      });
    });
    await flushPromises(6);
    expect(host.textContent).toContain('proxied2.example.com');
    expect(host.textContent).toContain('direct.yandex.ru');
  });

  it('detects QUIC in root.connections and filters router loopback by default (#35694)', async () => {
    const { parseConnectionsPayload } = await import('./helpers');
    const parsed = parseConnectionsPayload({
      connections: [
        {
          id: 'ct-quic-1',
          source: 'conntrack',
          network: 'udp',
          src_ip: '192.168.1.50',
          dst_ip: '142.250.74.14',
          dst_port: 443,
          host: 'rr1.googlevideo.com',
          outbound: 'direct',
        },
        {
          id: 'lo-1',
          source: 'core',
          network: 'tcp',
          src_ip: '127.0.0.1',
          dst_ip: '1.1.1.1',
          dst_port: 443,
          host: 'internal.check',
          outbound: 'direct',
        },
      ],
    });
    expect(parsed.items.find((c) => c.id === 'ct-quic-1')?.network).toBe('quic');

    appStore.setState({
      status: { running: true, core_running: true },
      store: { ...(appStore.getState().store ?? {}), settings: { show_router_connections: false } },
    });
    vi.spyOn(endpoints.core, 'connections').mockResolvedValue({
      connections: [
        {
          id: 'lo-1',
          source: 'core',
          network: 'tcp',
          src_ip: '127.0.0.1',
          dst_ip: '1.1.1.1',
          dst_port: 443,
          host: 'loopback-secret.test',
          outbound: 'direct',
        },
        {
          id: 'lan-1',
          source: 'core',
          network: 'tcp',
          src_ip: '192.168.1.50',
          dst_ip: '8.8.8.8',
          dst_port: 443,
          host: 'lan-visible.test',
          outbound: 'Proxy',
        },
      ],
    });
    const host = mount(<MonitoringView navKey="monitoring" />);
    await flushPromises(6);
    const connWs = FakeWebSocket.instances
      .filter((ws) => ws.url.includes('/api/core/ws/connections'))
      .pop();
    expect(connWs).toBeDefined();
    act(() => {
      connWs!.emitOpen();
      connWs!.emitJson({
        connections: [
          {
            id: 'lo-1',
            metadata: {
              network: 'tcp',
              sourceIP: '127.0.0.1',
              destinationIP: '1.1.1.1',
              destinationPort: '443',
              host: 'loopback-secret.test',
            },
            chains: ['DIRECT'],
            rule: 'domain_suffix',
          },
          {
            id: 'lan-1',
            metadata: {
              network: 'tcp',
              sourceIP: '192.168.1.50',
              destinationIP: '8.8.8.8',
              destinationPort: '443',
              host: 'lan-visible.test',
            },
            chains: ['Proxy'],
            rule: 'domain_suffix',
          },
        ],
      });
    });
    await flushPromises(6);
    expect(host.textContent).toContain('lan-visible.test');
    expect(host.textContent).not.toContain('loopback-secret.test');
  });

  it('RouteExplainModal matches live selector/outbound_chain against static balancer without false mismatch', async () => {
    let engOutbound = {
      outbound: 'sel-main_rule',
      effective_outbound: 'FI TewfAI REALITY',
    };
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.startsWith('/api/diagnostics/config-plan')) {
          return jsonResponse({ warnings: [], errors: [] });
        }
        if (url.startsWith('/api/diagnostics/route-explain')) {
          return jsonResponse({
            ok: true,
            matched_section_id: 'main_rule',
            matched_section: 'main_rule',
            selected_outbound: 'bal-main_rule-Priority',
            connection_type: 'proxy',
            engine_route_check: engOutbound,
          });
        }
        return jsonResponse({ ok: true });
      }),
    );

    const { openRouteExplainModal } = await import('./modals/RouteExplainModal');
    const host = mount(
      <div>
        <ModalHost />
        <ToastHost />
      </div>,
    );
    act(() => openRouteExplainModal({ initialTarget: 'instagram.com' }));
    let dlg = await waitForDialog(host);
    await flushPromises(8);
    expect(dlg.textContent).toContain('FI TewfAI REALITY');
    expect(dlg.textContent).not.toContain('Статическая модель и выход ядра различаются');
    act(() => closeAllModals());
    await flushPromises(4);

    engOutbound = {
      outbound: 'sel-other_sec',
      effective_outbound: 'DE Other Node',
    };
    act(() => openRouteExplainModal({ initialTarget: 'instagram.com' }));
    dlg = await waitForDialog(host);
    await flushPromises(8);
    expect(dlg.textContent).toContain('DE Other Node');
    expect(dlg.textContent).toContain('Статическая модель и выход ядра различаются');
    act(() => closeAllModals());
  });

  it('CoreTelemetryWorkbench shows selective_tproxy direct bypass note instead of 100% / 0 B (0%)', async () => {
    const { CoreTelemetryWorkbench } = await import('./diagnostic/CoreTelemetryWorkbench');
    vi.spyOn(endpoints.core, 'telemetrySnapshot').mockResolvedValue({
      success: true,
      traffic: {
        proxied_download: 2048,
        proxied_upload: 1024,
        direct_download: 0,
        direct_upload: 0,
        selective_tproxy_direct_bypass: true,
      },
      protocols: { tcp: 1, udp: 0, quic: 0 },
      outbounds: [],
      failover: { groups: [] },
      leak: {},
      flight: { count: 0, entries: [] },
    });
    const host = mount(<CoreTelemetryWorkbench />);
    await flushPromises(6);
    expect(host.textContent).toContain('мимо ядра (Selective TProxy)');
    expect(host.textContent).not.toContain('(100%)');
    expect(host.textContent).not.toContain('0 B (0%)');
  });

  it('MonitoringView resolves device hostnames from lan_devices and device_registry MAC', async () => {
    FakeWebSocket.instances = [];
    FakeWebSocket.shouldFail = true;
    vi.stubGlobal('WebSocket', FakeWebSocket as unknown as typeof WebSocket);
    appStore.setState({
      bootstrap: {
        live: {
          lan_devices: [
            { ip: '192.168.1.40', mac: 'AA:BB:CC:DD:EE:40', hostname: 'nas-box' },
            { ip: '192.168.1.41', mac: 'AA:BB:CC:DD:EE:41', hostname: 'unknown-host' },
          ],
        },
      } as unknown as Record<string, unknown>,
      store: {
        sections: [],
        settings: {},
        devices: [],
        device_registry: {
          'aa:bb:cc:dd:ee:41': { custom_name: 'Work Laptop' },
        },
      } as unknown as Record<string, unknown>,
      status: { running: true, core_running: true },
    });
    vi.spyOn(endpoints.core, 'connections').mockResolvedValue({
      connections: [
        {
          id: 'c1',
          source: 'core',
          network: 'tcp',
          src_ip: '192.168.1.40',
          dst_ip: '1.1.1.1',
          dst_port: 443,
          outbound: 'direct',
        },
        {
          id: 'c2',
          source: 'core',
          network: 'tcp',
          src_ip: '192.168.1.41',
          dst_ip: '8.8.8.8',
          dst_port: 443,
          outbound: 'direct',
        },
      ],
    });
    const host = mount(<MonitoringView navKey="monitoring" />);
    await flushPromises(8);
    expect(host.textContent).toContain('nas-box');
    expect(host.textContent).toContain('Work Laptop');
  });
});
