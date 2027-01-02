import { render } from 'preact';
import { useState } from 'preact/hooks';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { apiClient } from '../../api/client';
import { endpoints } from '../../api/endpoints';
import { DashboardLayoutEditor } from '../../components/DashboardLayoutEditor';
import { ModalHost } from '../../components/Modal';
import { ToastHost } from '../../components/ToastHost';
import { DASHBOARD_PRESETS } from '../../helpers/dashboardCatalog';
import { buildFaviconUrls } from '../../helpers/brandGlyphs';
import { initI18n } from '../../i18n';
import { appStore } from '../../store/appStore';
import { closeAllModals } from '../../store/modalStore';
import { dismissToast, getToasts } from '../../store/toastStore';
import { openPriorityDetailsModal, openServerShareQrModal } from './DashboardModals';
import {
  buildDashboardSections,
  buildInboundSummary,
  computeAutoFullWidgetIds,
  computePolicySectionOrderWarning,
  createInboundRateTracker,
  type DashboardPresetId,
  type DashboardWidgetPlacement,
  decodeSubHeaderValue,
  DEFAULT_SECTION_TYPE_FILTER,
  extractCountryFromLabel,
  formatIpv6Badge,
  normalizeAdblockStats,
  parseConnectionsSnapshot,
  parseDashboardLayout,
} from './helpers';
import {
  parseFailureReason,
  PRIORITY_PROBE_CONCURRENCY,
  probeWithConcurrency,
  resolvePriorityLevelBadge,
} from './priorityUtils';
import { AdguardCard } from './AdguardCard';
import { ActiveClientsDrawer } from './ActiveClientsDrawer';
import { InboundServersStrip } from './InboundServersStrip';
import { RoutingSummaryCard } from './RoutingSummaryCard';
import { NODES_VIEW_STORAGE_KEY, SectionAccordion } from './SectionAccordion';
import { ServicesBar } from './ServicesBar';
import { TrafficChart } from './TrafficChart';
import DashboardView from './DashboardView';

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

async function flushPromises(times = 6): Promise<void> {
  for (let i = 0; i < times; i++) {
    await act(async () => {
      await Promise.resolve();
    });
  }
}

function setupRealBackendMocks() {
  vi.spyOn(endpoints.core, 'status').mockResolvedValue({
    ok: true,
    running: 1,
    enabled: 1,
    status: 'running & enabled',
    dns_configured: 1,
    lite_mode: 0,
    pid: 1234,
    memory_rss_mb: 14,
    uptime_seconds: 3720,
    uptime_pretty: '1h 2m',
    cpu_load_percent: 18,
    cpu_temp_c: 54,
    engine_version: '2.0.5-beta.9',
  } as unknown as Record<string, unknown>);

  // Real GET /api/telemetry payload (`{ system: HostSysInfo, live: LiveTelemetry }`)
  vi.spyOn(endpoints.monitoring, 'telemetry').mockResolvedValue({
    system: {
      cpu_temp_c: 54,
      panel_rss_bytes: 14 * 1024 * 1024,
      host_uptime_secs: 86400,
      inbound_mode: 'ebpf',
      fakeip_enabled: 1,
      ipv6_mode: 'auto',
      fakeip6_range: 'fc00::/18',
      leak_guard_active: true,
    },
    live: {
      core_running: true,
      core_pid: 4321,
      core_uptime_secs: 3600,
      core_rss_bytes: 38 * 1024 * 1024,
      dns_healthy: true,
      lan_devices: [
        {
          ip: '192.168.1.50',
          mac: 'AA:BB:CC:DD:EE:01',
          hostname: 'workstation-lan',
          custom_name: '',
        },
        {
          ip: '192.168.1.60',
          mac: 'AA:BB:CC:DD:EE:02',
          hostname: 'tv-box',
          custom_name: '',
        },
      ],
      node_latencies_ms: {
        'node-de-1': 51,
        'node-nl-1': 68,
      },
    },
  });

  // Real GET /api/core/connections payload (`{ connections: merged[], clash: { connections, downloadTotal, uploadTotal }, conntrack, honeypot_hits }`)
  vi.spyOn(endpoints.core, 'connections').mockResolvedValue({
    connections: [
      {
        id: 'c1',
        source: 'core',
        network: 'tcp',
        src_ip: '192.168.1.50',
        dst_ip: '142.250.1.1',
        dst_port: 443,
        host: 'youtube.com',
        outbound: 'main-urltest',
        rule: 'rule_set=youtube',
        upload: 1024 * 512,
        download: 1024 * 2048,
      },
      {
        id: 'c2',
        source: 'core',
        network: 'tcp',
        src_ip: '10.8.0.2',
        dst_ip: '93.184.216.34',
        dst_port: 443,
        host: 'example.org',
        outbound: 'main-urltest',
        rule: 'inbound=[srv-vless-home]',
        upload: 1024 * 128,
        download: 1024 * 1024,
      },
    ],
    clash: {
      downloadTotal: 1024 * 1024 * 120,
      uploadTotal: 1024 * 1024 * 35,
      connections: [
        {
          id: 'c1',
          upload: 1024 * 512,
          download: 1024 * 2048,
          chains: ['main-urltest', 'node-de-1'],
          rule: 'rule_set=youtube',
          metadata: {
            sourceIP: '192.168.1.50',
            host: 'youtube.com',
            inbound: 'tproxy-in',
          },
        },
        {
          id: 'c2',
          upload: 1024 * 128,
          download: 1024 * 1024,
          chains: ['main-urltest', 'node-nl-1'],
          rule: 'inbound=[srv-vless-home]',
          metadata: {
            sourceIP: '10.8.0.2',
            host: 'example.org',
            inbound: 'srv-vless-home',
          },
        },
      ],
    },
    conntrack: [],
    honeypot_hits: [],
  });

  vi.spyOn(endpoints.core, 'mode').mockResolvedValue({
    ok: true,
    mode: 'rule',
    mode_list: ['rule', 'global', 'direct'],
    live: true,
  });

  vi.spyOn(endpoints.routingProfiles, 'list').mockResolvedValue({
    ok: true,
    mode: 'auto',
    active_profile: 'rule',
    reason: 'default',
    profiles: [{ id: 'gaming', name: 'Игровой', enabled: true }],
  });

  // Real GET /api/runtime/section-state payload (`outboundMetadata`, `urltestGroups`, `priorityGroups`)
  vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({
    ok: true,
    section_cache: {
      sec_media: {
        section: 'sec_media',
        outboundMetadata: {
          names: {
            'node-de-1': 'DE Frankfurt',
            'node-nl-1': 'NL Amsterdam',
          },
          protocols: {
            'node-de-1': 'vless',
            'node-nl-1': 'vless',
          },
          transports: {
            'node-de-1': 'xhttp',
            'node-nl-1': 'grpc',
          },
        },
        urltestGroups: {
          'main-urltest': {
            displayName: 'Media Auto',
            outbounds: ['node-de-1', 'node-nl-1'],
          },
        },
        priorityGroups: {},
      },
    },
    priority: {},
    errors: {},
  });

  vi.spyOn(endpoints.core, 'telemetrySnapshot').mockResolvedValue({
    ok: true,
    failover: { groups: [] },
  });

  const exitSpy = vi.spyOn(endpoints.core, 'exitCountry').mockResolvedValue({
    ok: true,
    country_code: 'DE',
    ip: '198.51.100.10',
    source: 'ifconfig',
    active_node: 'node-de-1',
  });

  const blockStatsSpy = vi
    .spyOn(endpoints.dns, 'blockStats')
    .mockImplementation(async (period?: string) => {
      if (period === '1h') {
        return {
          ok: true,
          period: '1h',
          total_blocked: 12,
          unique_domains: 4,
          unique_clients: 2,
          top_domains: [
            {
              domain: 'ads.one.test',
              count: 7,
              matched_rule: '||ads.one.test^',
              list_source: 'oisd',
              last_seen: 1,
            },
          ],
          clients: [
            {
              client_ip: '192.168.1.50',
              client_name: 'Workstation',
              blocked_count: 7,
              unique_domains: 2,
              last_seen: 1,
              top_domains: [],
            },
          ],
          recent_events: [],
        };
      }
      if (period === '7d') {
        return {
          ok: true,
          period: '7d',
          total_blocked: 1450,
          unique_domains: 95,
          unique_clients: 8,
          top_domains: [
            {
              domain: 'tracker.week.test',
              count: 400,
              matched_rule: '||tracker.week.test^',
              list_source: 'oisd',
              last_seen: 1,
            },
          ],
          clients: [],
          recent_events: [],
        };
      }
      return {
        ok: true,
        period: '24h',
        total_blocked: 240,
        unique_domains: 28,
        unique_clients: 5,
        top_domains: [
          {
            domain: 'telemetry.day.test',
            count: 80,
            matched_rule: '||telemetry.day.test^',
            list_source: 'oisd',
            last_seen: 1,
          },
        ],
        clients: [
          {
            client_ip: '192.168.1.50',
            client_name: 'Workstation',
            blocked_count: 100,
            unique_domains: 12,
            last_seen: 1,
            top_domains: [],
          },
        ],
        recent_events: [
          {
            timestamp_unix: 1730000000,
            client_ip: '192.168.1.50',
            client_name: 'Workstation',
            domain: 'telemetry.day.test',
            matched_rule: '||telemetry.day.test^',
            list_source: 'oisd',
          },
        ],
      };
    });

  const setModeSpy = vi.spyOn(endpoints.core, 'setMode').mockResolvedValue({
    ok: true,
    mode: 'global',
  });

  vi.spyOn(endpoints.dns, 'clearBlockStats').mockResolvedValue({ ok: true });
  vi.spyOn(endpoints.servers, 'share').mockResolvedValue({
    ok: true,
    id: 'vless-home',
    label: 'Home VLESS',
    protocol: 'vless',
    uri: 'vless://uuid@example.test:443#Home',
    sub_url: '/sub/demo',
  });
  vi.spyOn(endpoints.sections, 'selectNode').mockResolvedValue({ ok: true });
  // Real POST /api/nodes/delay payload returns `delay_ms`
  const delaySpy = vi.spyOn(endpoints.core, 'nodeDelay').mockResolvedValue({
    ok: true,
    tag: 'node-de-1',
    delay_ms: 44,
  });

  return { exitSpy, blockStatsSpy, setModeSpy, delaySpy };
}

function setRealStoreState(edition: 'full' | 'light' = 'full') {
  appStore.setState({
    meta: { version: '2.0.5-beta.9', edition, auth_enabled: false },
    edition,
    capabilities: {
      edition,
      server_inbounds: edition === 'full',
      adguard_hosts: true,
      tg_bot: edition === 'full',
      parental: edition === 'full',
    },
    status: { ok: true, running: true, core_running: true },
    uiPrefs: {},
    store: {
      settings: {
        proxy_mode: 'ebpf',
        fakeip_enabled: true,
        lite_mode: false,
        ipv6_mode: 'auto',
      },
      // Real RoutingSection schema
      sections: [
        {
          id: 'sec_media',
          enabled: true,
          label: 'Медиа',
          connection_type: 'proxy',
          action: 'proxy',
          section_selection_mode: 'urltest',
          outbound_source_refs: ['src_eu'],
          outbound_group_ref: 'grp_main',
          balancer_refs: ['bal_auto'],
          active_selected_tag: 'node-de-1',
        },
        {
          id: 'sec_desync',
          enabled: true,
          label: 'Десинхронизация',
          connection_type: 'desync',
          desync_preset: 'split-tls',
        },
        {
          id: 'sec_disabled',
          enabled: false,
          label: 'Отключённая секция',
          connection_type: 'proxy',
          outbound_source_refs: ['src_eu'],
        },
      ],
      outbound_sources: [
        {
          id: 'src_eu',
          enabled: true,
          name: 'EU Sub',
          source_type: 'subscription',
          cached_nodes: [
            {
              tag: 'node-de-1',
              protocol: 'vless',
              server: 'de.example.test',
              server_port: 443,
              country: 'DE',
              outbound_json: { transport: { type: 'xhttp' } },
            },
            {
              tag: 'node-nl-1',
              protocol: 'vless',
              server: 'nl.example.test',
              server_port: 443,
              country: 'NL',
              outbound_json: { transport: { type: 'grpc' } },
            },
          ],
        },
      ],
      outbound_groups: [
        {
          id: 'grp_main',
          enabled: true,
          name: 'Main Group',
          source_refs: ['src_eu'],
          primary_refs: ['src_eu'],
          backup_refs: [],
        },
      ],
      balancers: [
        {
          id: 'bal_auto',
          enabled: true,
          name: 'Media Auto',
          balancer_type: 'urltest',
          mode: 'least_test',
        },
      ],
      // Real InboundServer schema (`country`, numeric `listen_port`, `listen_port_range`)
      servers: [
        {
          id: 'vless-home',
          label: 'Home VLESS',
          country: 'DE',
          enabled: true,
          protocol: 'vless',
          listen_port: 443,
          listen_port_range: '',
          public_port: 8443,
          security: 'reality',
          transport: 'tcp',
        },
        {
          id: 'mieru-range',
          label: 'Mieru Range',
          country: 'FI',
          enabled: true,
          protocol: 'mieru',
          listen_port: 0,
          listen_port_range: '2012-2022',
          public_port: 0,
        },
      ],
      // Real `device_registry` (`HashMap<String, DeviceMeta>`)
      device_registry: {
        'AA:BB:CC:DD:EE:01': {
          ip: '192.168.1.50',
          mac: 'AA:BB:CC:DD:EE:01',
          custom_name: 'Workstation',
          note: 'Office PC',
        },
      },
    },
  });
}

describe('DashboardView (1-to-1 with v2.0.5-beta.8)', () => {
  const originalWebSocket = globalThis.WebSocket;

  beforeEach(async () => {
    localStorage.clear();
    await initI18n('ru');
    closeAllModals();
    for (const t of getToasts()) dismissToast(t.id);
    // Force deterministic polling fallback in unit tests
    // @ts-expect-error test override
    globalThis.WebSocket = undefined;
    setRealStoreState('full');
  });

  afterEach(() => {
    globalThis.WebSocket = originalWebSocket;
    while (mountedRoots.length > 0) {
      const el = mountedRoots.pop();
      if (el) {
        act(() => {
          render(null, el);
        });
        el.remove();
      }
    }
    closeAllModals();
    for (const t of getToasts()) dismissToast(t.id);
    vi.restoreAllMocks();
    document.body.innerHTML = '';
  });

  it('renders all 7 dashboard blocks from REAL Rust backend schemas and filters disabled sections', async () => {
    const { blockStatsSpy } = setupRealBackendMocks();
    const apiGetSpy = vi.spyOn(apiClient, 'get');
    const apiPostSpy = vi.spyOn(apiClient, 'post');

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    const text = root.textContent || '';
    // KPI Strip: disabled section excluded -> activeSections === 2
    expect(root.querySelector('[data-kpi-val="routes"]')?.textContent).toBe('2');
    expect(text).toContain('Клиенты');
    expect(text).toContain('155 MB');
    expect(text).toContain('51 ms');
    // Traffic Chart
    expect(text).toContain('График трафика');
    expect(text).toContain('Входящий');
    expect(text).toContain('Исходящий');
    // Routing Summary Card
    expect(text).toContain('Маршрутизация и правила');
    expect(text).toContain('eBPF TC + Fake-IP');
    expect(text).toContain('Авто (Основной');
    expect(text).toContain('Leak Guard');
    // Router Services Bar: real RAM + uptime from telemetry.live.core_rss_bytes / core_uptime_secs
    expect(text).toContain('Службы роутера');
    expect(text).toContain('Tachyon Core');
    expect(text).toContain('38 MB');
    expect(text).toContain('1h 0m');
    expect(text).toContain('Dnsmasq (DNS)');
    // Inbound Servers Strip: real country flag, numeric listen_port -> public_port, and listen_port_range
    expect(text).toContain('Входящие серверы');
    expect(text).toContain('Home VLESS');
    expect(text).toContain(':443 → :8443');
    expect(text).toContain('2012-2022');
    // Active Clients Drawer starts collapsed by default (beta.8 parity)
    expect(text).toContain('Активные клиенты');
    const clientsToggle = root.querySelector(
      '.tachyon-clients-drawer .tachyon-inbounds-header',
    ) as HTMLElement;
    expect(clientsToggle.getAttribute('aria-expanded')).toBe('false');
    expect(root.querySelector('.tachyon-clients-body')).toBeNull();
    act(() => {
      clientsToggle.click();
    });
    expect(clientsToggle.getAttribute('aria-expanded')).toBe('true');
    expect(root.textContent || '').toContain('Workstation');
    // No customize toolbar above KPI (beta.8 parity)
    expect(root.querySelector('.tachyon-dashboard-toolbar')).toBeNull();
    // Routing Summary Card has no platform badge and uses colons + localized mode options
    expect(root.querySelector('.tachyon-dual-card__header')?.textContent).not.toContain('openwrt');
    expect(text).toContain('Страна выхода:');
    expect(text).toContain('Режим работы:');
    expect(text).toContain('По правилам (Rule)');
    // Default section filter hides dns/direct/block
    expect(DEFAULT_SECTION_TYPE_FILTER).toEqual({
      proxy: true,
      dpi: true,
      dns: false,
      direct: false,
      block: false,
    });
    // Routing Sections Card: real schema + disabled section excluded + 6-col row
    expect(root.querySelectorAll('.tachyon-routing-row').length).toBeGreaterThanOrEqual(2);
    expect(text).toContain('Секции маршрутизации');
    expect(text).toContain('Медиа');
    expect(text).toContain('DE Frankfurt');
    expect(text).toContain('Core Desync');
    expect(text).not.toContain('Отключённая секция');
    // AdGuard Card
    expect(text).toContain('Блокировка рекламы');
    expect(text).toContain('telemetry.day.test');

    expect(blockStatsSpy).toHaveBeenCalledWith('24h');
    const calledUrls = [
      ...apiGetSpy.mock.calls.map((c) => String(c[0])),
      ...apiPostSpy.mock.calls.map((c) => String(c[0])),
    ];
    expect(calledUrls.some((u) => u.startsWith('/api/ui/'))).toBe(false);
  });

  it('reads flat merged connections fallback when clash.connections is empty', async () => {
    setupRealBackendMocks();
    vi.spyOn(endpoints.core, 'connections').mockResolvedValue({
      connections: [
        {
          id: 'ct-1',
          source: 'conntrack',
          src_ip: '192.168.1.60',
          dst_ip: '1.1.1.1',
          host: 'cloudflare.com',
          outbound: 'direct-out',
          download: 4096,
          upload: 1024,
        },
      ],
      clash: { connections: [], downloadTotal: 5120, uploadTotal: 1024 },
      conntrack: [],
      honeypot_hits: [],
    });

    const root = mount(<DashboardView navKey="dashboard" />);
    await flushPromises();
    const clientsToggle = root.querySelector(
      '.tachyon-clients-drawer .tachyon-inbounds-header',
    ) as HTMLElement;
    act(() => {
      clientsToggle.click();
    });
    expect(root.textContent).toContain('tv-box');
    expect(root.textContent).toContain('cloudflare.com');
  });

  it('switches AdGuard period 1ч -> 24ч -> 7д and calls endpoints.dns.blockStats with selected period', async () => {
    const { blockStatsSpy } = setupRealBackendMocks();

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    const findPeriodBtn = (label: string) =>
      Array.from(root.querySelectorAll('.tachyon-adblock-period-btn')).find(
        (b) => b.textContent?.trim() === label,
      ) as HTMLButtonElement;

    await act(async () => {
      findPeriodBtn('1ч').click();
    });
    await flushPromises();
    expect(blockStatsSpy).toHaveBeenCalledWith('1h');
    expect(root.textContent).toContain('ads.one.test');

    await act(async () => {
      findPeriodBtn('24ч').click();
    });
    await flushPromises();
    expect(blockStatsSpy).toHaveBeenCalledWith('24h');
    expect(root.textContent).toContain('telemetry.day.test');

    await act(async () => {
      findPeriodBtn('7д').click();
    });
    await flushPromises();
    expect(blockStatsSpy).toHaveBeenCalledWith('7d');
    expect(root.textContent).toContain('tracker.week.test');
    expect(root.textContent).toContain('1.4k');
  });

  it('keeps manual core mode (rule/global/direct) selected without snapping back to auto', async () => {
    const { setModeSpy } = setupRealBackendMocks();

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    const modeSelect = root.querySelector('.tachyon-clash-mode-select') as HTMLSelectElement;
    expect(modeSelect.value).toBe('auto');

    await act(async () => {
      modeSelect.value = 'rule';
      modeSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(setModeSpy).toHaveBeenCalledWith('rule');
    expect(modeSelect.value).toBe('rule');

    await act(async () => {
      modeSelect.value = 'global';
      modeSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(setModeSpy).toHaveBeenCalledWith('global');
    expect(modeSelect.value).toBe('global');
  });

  it('reads delay_ms from /api/nodes/delay when testing all sections and opens all modals', async () => {
    const { exitSpy, delaySpy } = setupRealBackendMocks();

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // Test all sections uses `delay_ms` (44 ms)
    const testAllBtn = root.querySelector('#dashboard-test-all-sections-button') as HTMLButtonElement;
    await act(async () => {
      testAllBtn.click();
    });
    await flushPromises();
    expect(delaySpy).toHaveBeenCalledWith({ tag: 'node-de-1', timeout: 8000 });
    expect(root.textContent).toContain('44 ms');

    // Refresh exit country
    const exitBtn = root.querySelector('[data-exit-country-indicator="1"]') as HTMLButtonElement;
    await act(async () => {
      exitBtn.click();
    });
    await flushPromises();
    expect(exitSpy).toHaveBeenLastCalledWith(expect.objectContaining({ refresh: true }));

    // SectionTypesModal
    act(() => {
      (root.querySelector('#dashboard-section-types-filter-button') as HTMLButtonElement).click();
    });
    await vi.waitFor(() => {
      expect(document.querySelector('[data-modal-id="section-types"]')).not.toBeNull();
    });
    act(() => {
      closeAllModals();
    });

    // AdguardJournalModal
    act(() => {
      (root.querySelector('.tachyon-adblock-link-btn') as HTMLButtonElement).click();
    });
    await vi.waitFor(() => {
      expect(document.querySelector('[data-modal-id="adguard-journal"]')).not.toBeNull();
    });
    act(() => {
      closeAllModals();
    });

    // UrlTestDetailsModal + NO snake SVG inside table td + select node
    act(() => {
      (root.querySelector('.tachyon-strategy-btn') as HTMLButtonElement).click();
    });
    await vi.waitFor(() => {
      expect(document.querySelector('[data-modal-id="urltest-details"]')).not.toBeNull();
    });
    expect(
      document.querySelector(
        '[data-modal-id="urltest-details"] .tachyon_dashboard-page__outbound-grid__item__snake',
      ),
    ).toBeNull();
    const selectBtns = Array.from(
      document.querySelectorAll('[data-modal-id="urltest-details"] tbody button'),
    ) as HTMLButtonElement[];
    const selectable = selectBtns.find((b) => !b.disabled && b.textContent?.includes('Выбрать'));
    expect(selectable).toBeDefined();
    await act(async () => {
      selectable!.click();
    });
    await flushPromises();
    expect(endpoints.sections.selectNode).toHaveBeenCalledWith({
      section_id: 'sec_media',
      tag: 'node-nl-1',
    });
    act(() => {
      closeAllModals();
    });

    // Inbound card bottom row has [ⓘ] and [⚙] per card (no QR/icons in top row)
    expect(root.querySelector('.tachyon-inbound-card__top button')).toBeNull();
    expect(
      root
        .querySelector('.tachyon-inbound-card')
        ?.querySelectorAll('.tachyon-inbound-card__actions .tachyon-inbound-mini-btn').length,
    ).toBe(2);

    // ServerShareQrModal still loads and renders QR SVG directly
    act(() => {
      openServerShareQrModal({
        id: 'vless-home',
        label: 'Home VLESS',
        country: 'DE',
        enabled: true,
        protocol: 'vless',
        protocolShort: 'VLESS',
        security: 'reality',
        transport: 'TCP',
        port: '443',
        publicPort: '8443',
        behindReverseProxy: false,
        stats: {
          activeConns: 0,
          activeClientsCount: 0,
          download: 0,
          upload: 0,
          downSpeed: 0,
          upSpeed: 0,
        },
      });
    });
    await flushPromises(12);
    expect(document.querySelector('[data-modal-id="server-share-qr"]')).not.toBeNull();
    await vi.waitFor(() => {
      expect(endpoints.servers.share).toHaveBeenCalledWith({ id: 'vless-home' });
      expect(
        document.querySelector('[data-modal-id="server-share-qr"] img')?.getAttribute('src'),
      ).toContain('data:image/svg+xml,');
    });
  });

  it('hides InboundServersStrip in light edition while keeping other blocks working', async () => {
    setupRealBackendMocks();
    setRealStoreState('light');

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    const text = root.textContent || '';
    expect(root.querySelector('[data-widget-id="inbounds"]')).toBeNull();
    expect(text).not.toContain('Входящие серверы');
    expect(text).toContain('Клиенты');
    expect(text).toContain('График трафика');
    expect(text).toContain('Маршрутизация и правила');
    expect(text).toContain('Службы роутера');
    expect(text).toContain('Активные клиенты');
    expect(text).toContain('Секции маршрутизации');
    expect(text).toContain('Блокировка рекламы');
  });

  it('renders beta.8 stopped dashed card and hides live widget grid when service is stopped', async () => {
    setupRealBackendMocks();
    vi.spyOn(endpoints.core, 'status').mockResolvedValue({
      ok: true,
      running: 0,
      enabled: 1,
      status: 'stopped',
    } as unknown as Record<string, unknown>);
    setRealStoreState('full');

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    const page = root.querySelector('#dashboard-status');
    expect(page?.classList.contains('tachyon_dashboard-page--service-stopped')).toBe(true);
    expect(root.querySelector('.tachyon_dashboard-page__service-stopped')?.textContent).toContain(
      'остановлена',
    );
    expect(root.querySelector('#dashboard-customize-button')).toBeNull();
    expect(root.querySelector('.tachyon-dashboard-layout')).toBeNull();
  });

  it('supports beta.8 preset aliases, auto-full orphan span, and all viewModes', async () => {
    setupRealBackendMocks();
    setRealStoreState('full');
    appStore.setState({
      uiPrefs: {
        dashboard_layout: {
          preset: 'ops',
          widgets: [
            { id: 'kpi', enabled: true, width: 'full', view: 'glass_telemetry' },
            { id: 'traffic_chart', enabled: true, width: 'half', view: 'dual_telemetry' },
            { id: 'system_status', enabled: true, width: 'full', view: 'cockpit_hud' },
            { id: 'router_services', enabled: true, width: 'full', view: 'resource_bars' },
            { id: 'inbounds', enabled: true, width: 'full', view: 'port_matrix' },
            { id: 'adblock', enabled: true, width: 'full', view: 'top_domains' },
            { id: 'active_clients', enabled: true, width: 'full', view: 'client_cards' },
            { id: 'routing_sections', enabled: true, width: 'full', view: 'protocol_matrix' },
          ],
        },
      },
    });

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    expect(root.querySelector('#dashboard-status')?.getAttribute('data-dashboard-preset')).toBe(
      'noc_analytics',
    );
    // traffic_chart is an orphan half widget followed by full -> auto-full span
    expect(root.querySelector('[data-widget-id="traffic_chart"]')?.getAttribute('data-auto-full')).toBe(
      '1',
    );
    expect(root.querySelector('[data-kpi-view="glass_telemetry"]')).not.toBeNull();
    expect(root.querySelector('[data-chart-view="dual_telemetry"]')).not.toBeNull();
    expect(root.querySelector('[data-system-view="cockpit_hud"]')).not.toBeNull();
    expect(root.querySelector('[data-services-view="resource_bars"]')).not.toBeNull();
    expect(root.querySelector('.tachyon-inbounds-chip-grid--matrix')).not.toBeNull();
    expect(root.querySelector('[data-clients-view="client_cards"]')).not.toBeNull();
    expect(root.querySelector('[data-sections-view="protocol_matrix"]')).not.toBeNull();
    expect(root.querySelector('[data-adblock-view="top_domains"]')).not.toBeNull();

    // Customize button is removed from above KPI (beta.8 parity)
    expect(root.querySelector('#dashboard-customize-button')).toBeNull();
    const ipv6Info = formatIpv6Badge({}, { ipv6_effective_state: 'tunnel_over_v4', fakeip_inet6_range: '2001:2::/48', ipv6_leak_guard: true });
    expect(ipv6Info.label).toContain('Через IPv4-туннель');
    expect(ipv6Info.label).toContain('FakeIPv6 2001:2::/48');
    expect(ipv6Info.label).toContain('Leak Guard');
  });

  it('pins server_domain_rules as tag=domain, renders custom section icon/domain, and refreshes NodeDetailsModal members', async () => {
    setupRealBackendMocks();
    setRealStoreState('full');
    const curStore = appStore.getState().store!;
    const baseSections = Array.isArray(curStore.sections) ? (curStore.sections as Record<string, unknown>[]) : [];
    appStore.setState({
      store: {
        ...curStore,
        sections: baseSections.map((s) =>
          s.id === 'sec_media'
            ? { ...s, icon: 'zap', icon_domain: 'youtube.com', server_domain_rules: ['node-de-1=old.example', 'node-nl-1=stay.example'] }
            : s,
        ),
      },
    });
    const saveSecSpy = vi.spyOn(endpoints.sections, 'save').mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.sources, 'refresh').mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.store, 'get').mockImplementation(async () => ({
      ...appStore.getState().store!,
      outbound_sources: [
        {
          id: 'src_eu',
          name: 'EU Sub',
          source_type: 'subscription',
          cached_nodes: [
            { tag: 'node-de-1', name: 'DE-1', protocol: 'vless' },
            { tag: 'node-nl-1', name: 'NL-1', protocol: 'vless' },
            { tag: 'node-fi-new', name: 'FI-NEW', protocol: 'vless' },
          ],
        },
      ],
    }));

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // Custom section icon & icon_domain rendered on RoutingSectionsCard
    const iconBtn = root.querySelector('[data-section-id="sec_media"] [data-section-icon="zap"]');
    expect(iconBtn).not.toBeNull();
    expect(iconBtn?.getAttribute('data-section-icon-domain')).toBe('youtube.com');

    // Open NodeDetailsModal
    act(() => {
      (root.querySelector('.tachyon-strategy-btn') as HTMLButtonElement).click();
    });
    let modal!: HTMLElement;
    await vi.waitFor(() => {
      modal = document.querySelector('[data-modal-id="urltest-details"]') as HTMLElement;
      expect(modal).not.toBeNull();
    });

    // Pin domain -> must write `<tag>=<domain1, domain2>` and remove duplicate from other rule
    const pinInput = modal.querySelector('input[placeholder="example.com"]') as HTMLInputElement;
    act(() => {
      pinInput.value = 'old.example';
      pinInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const pinSelect = modal.querySelector('.tachyon-inspector-tools select') as HTMLSelectElement;
    act(() => {
      pinSelect.value = 'node-nl-1';
      pinSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    const pinBtn = Array.from(modal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Закрепить'),
    ) as HTMLButtonElement;
    await act(async () => {
      pinBtn.click();
    });
    await flushPromises();
    expect(saveSecSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        id: 'sec_media',
        server_domain_rules: ['node-nl-1=stay.example, old.example'],
      }),
    );

    // Refresh subscriptions updates members list inside open modal
    const refBtn = Array.from(modal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Обновить подписки'),
    ) as HTMLButtonElement;
    await act(async () => {
      refBtn.click();
    });
    await flushPromises();
    expect(modal.textContent).toContain('FI-NEW');
  });

  it('covers final polish: InboundServersStrip pills, ActiveClientsDrawer header, RoutingSectionsCard probe btn, and settings.fakeip_inet6_range', async () => {
    const ipv6 = formatIpv6Badge(
      { ipv6_mode: 'tunnel_over_v4', fakeip_enabled: true, fakeip_inet6_range: 'fd99::/48' },
      {},
    );
    expect(ipv6.label).toContain('fd99::/48');

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // InboundServersStrip: 4 separate traffic pills and soft-accent Servers button
    const trafficPills = root.querySelectorAll('.tachyon-inbounds-header__actions .tachyon-traffic-pill');
    expect(trafficPills.length).toBe(4);
    const srvBtn = Array.from(root.querySelectorAll('.tachyon-inbounds-header__actions button')).find((b) =>
      b.textContent?.includes('Серверы'),
    ) as HTMLButtonElement;
    expect(srvBtn.classList.contains('tachyon-inbounds-sub-btn')).toBe(true);
    expect(srvBtn.classList.contains('btn-primary')).toBe(false);

    // ActiveClientsDrawer: clean header without count badge or Clients button
    const drawerHeader = root.querySelector('.tachyon-clients-drawer .tachyon-inbounds-header');
    expect(drawerHeader).not.toBeNull();
    expect(drawerHeader?.querySelector('.badge-proto')).toBeNull();
    expect(drawerHeader?.querySelector('button')).toBeNull();

    // RoutingSectionsCard: neutral secondary button for Probe all sections
    const testAllBtn = root.querySelector('#dashboard-test-all-sections-button') as HTMLButtonElement;
    expect(testAllBtn).not.toBeNull();
    expect(testAllBtn.classList.contains('btn-primary')).toBe(false);
  });

  it('expands inline section accordion with tabs, view switch persistence, subscription meta, country chips, and 6-column sortable table', async () => {
    setupRealBackendMocks();
    const curStore = appStore.getState().store!;
    appStore.setState({
      store: {
        ...curStore,
        sections: [
          {
            id: 'sec_media',
            name: 'Media',
            label: 'Media',
            enabled: true,
            connection_type: 'proxy',
            outbound_source_refs: ['src_eu'],
            condition_refs: ['cond_media'],
            server_domain_rules: ['node-de-1=chatgpt.com'],
          },
          {
            id: 'sec_dpi',
            name: 'Desync',
            label: 'Desync',
            enabled: true,
            connection_type: 'desync',
            desync_preset: 'youtube',
          },
        ],
        conditions: [
          {
            id: 'cond_media',
            name: 'AI Sites',
            condition_type: 'domains',
            logic: 'OR',
            negate: true,
            domains: ['openai.com'],
            geosite: ['category-ai-!cn'],
          },
        ],
        outbound_sources: [
          {
            id: 'src_eu',
            name: 'EU Sub',
            source_type: 'subscription',
            cached_nodes: [
              { tag: 'node-de-1', name: '🇩🇪 DE-1', protocol: 'vless', transport: 'grpc' },
              { tag: 'node-nl-1', name: '🇳🇱 NL-1', protocol: 'trojan', transport: 'ws' },
              { tag: 'node-jp-1', name: '🇯🇵 JP-1', protocol: 'hysteria2' },
            ],
          },
        ],
      },
    });
    vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({
      ok: true,
      priority: {
        'bal-sec_media-p1': {
          selected_tag: 'node-de-1',
          mode: 'manual',
          fallback_active: true,
          passed_urls: 1,
          total_urls: 2,
          updated_at: Math.floor(Date.now() / 1000) - 5,
          telemetry: {
            'node-de-1': { ewma_rtt_ms: 42, jitter_ms: 4, loss_penalty: 2, quarantined: true, quarantine_rem_s: 12 },
          },
        },
      },
      section_cache: {
        sec_media: {
          subscriptionMetadata: [
            {
              sourceId: 'src_eu',
              sourceIndex: 1,
              title: 'base64:0KLQtdGB0YIg0J/QvtC00L/QuNGB0LrQsA==',
              nodeCount: 3,
              hiddenCount: 1,
              totalCount: 4,
              updatedAt: Math.floor(Date.now() / 1000) - 120,
              traffic: { upload: 1024, download: 2048, used: 3072, total: 10240, remaining: 7168, isUnlimited: false },
              guardStatus: 'kept_lkg_empty',
              guardReason: 'empty response',
              announce: 'Maintenance tonight',
            },
          ],
          outboundMetadata: {
            names: { 'node-de-1': '🇩🇪 DE-1', 'node-nl-1': '🇳🇱 NL-1', 'node-jp-1': '🇯🇵 JP-1' },
            protocols: { 'node-de-1': 'vless', 'node-nl-1': 'trojan', 'node-jp-1': 'hysteria2' },
            sources: { 'node-de-1': 'sub:1', 'node-nl-1': 'sub:1', 'node-jp-1': 'sub:1' },
            source_names: { 'node-de-1': 'EU Sub', 'node-nl-1': 'EU Sub', 'node-jp-1': 'EU Sub' },
          },
          priorityGroups: {
            'bal-sec_media-p1': {
              displayName: 'EU Priority',
              outbounds: ['node-de-1', 'node-nl-1'],
              health_url: 'https://www.gstatic.com/generate_204',
              health_urls: ['https://www.gstatic.com/generate_204', 'https://cp.cloudflare.com'],
              active_check_interval: '15s',
              recovery_check_interval: '30s',
              levels: [
                { id: 'lvl-1', displayName: '🇩🇪 DE-1', order: 0, direct: false, outbounds: ['node-de-1'] },
                { id: 'lvl-2', displayName: 'Backup EU', order: 1, direct: false, outbounds: ['node-nl-1'] },
              ],
            },
          },
        },
        sec_dpi: { status: 'conflict', restarts: 3, unstable: true, statusMessage: 'port busy' },
      },
      errors: {},
    });
    const exitProbeSpy = vi.spyOn(endpoints.core, 'nodeExit').mockResolvedValue({ ok: true, country_code: 'DE', ip: '1.2.3.4' });

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // Base64 subscription title decoded
    expect(decodeSubHeaderValue('base64:0KLQtdGB0YIg0J/QvtC00L/QuNGB0LrQsA==')).toBe('Тест Подписка');

    // Click proxy section row -> expands inline accordion
    const mediaRow = root.querySelector('[data-section-id="sec_media"]') as HTMLElement;
    act(() => {
      mediaRow.click();
    });
    expect(mediaRow.classList.contains('is-expanded')).toBe(true);
    const acc = root.querySelector('[data-section-accordion="sec_media"]') as HTMLElement;
    expect(acc).not.toBeNull();
    await vi.waitFor(() => {
      expect(acc.querySelector('.tachyon_dashboard-page__subscription-meta__progress-bar')).not.toBeNull();
    });
    expect(acc.textContent).toContain('Maintenance tonight');
    expect(acc.textContent).toContain('empty response');
    expect(acc.querySelector('.tachyon_dashboard-page__auto-groups')).not.toBeNull();
    expect(acc.querySelector('.tachyon_dashboard-page__country-chips-container')).not.toBeNull();

    // Default view matches v2.0.5-beta.8 ('table')
    const initialTable = acc.querySelector('.tachyon-dashboard-nodes-table') as HTMLTableElement;
    expect(initialTable).not.toBeNull();
    expect(initialTable.querySelectorAll('thead th').length).toBe(6);

    // Switch to Tiles view and back to Table view, verify persistence under new key
    act(() => {
      (acc.querySelector('[data-nodes-view-btn="tiles"]') as HTMLButtonElement).click();
    });
    expect(localStorage.getItem('tachyon_dashboard_nodes_view_mode')).toBe('tiles');
    expect(acc.querySelectorAll('.tachyon_dashboard-page__outbound-grid__item').length).toBeGreaterThanOrEqual(3);

    act(() => {
      (acc.querySelector('[data-nodes-view-btn="table"]') as HTMLButtonElement).click();
    });
    expect(localStorage.getItem('tachyon_dashboard_nodes_view_mode')).toBe('table');
    const table = acc.querySelector('.tachyon-dashboard-nodes-table') as HTMLTableElement;
    expect(table).not.toBeNull();
    expect(table.querySelectorAll('thead th').length).toBe(6);

    await act(async () => {
      (table.querySelector('.tachyon-dashboard-nodes-table__cell--exit-country-clickable') as HTMLElement).click();
    });
    await flushPromises();
    expect(exitProbeSpy).toHaveBeenCalled();

    // Switch to Conditions tab -> shows NOT (!) badge + chips
    act(() => {
      (acc.querySelector('[data-accordion-tab="conditions"]') as HTMLButtonElement).click();
    });
    expect(acc.textContent).toContain('NOT (!)');
    expect(acc.textContent).toContain('List: openai.com');
    expect(acc.textContent).toContain('GeoSite: category-ai-!cn');

    // Service section expands directly onto Conditions tab
    const dpiRow = root.querySelector('[data-section-id="sec_dpi"]') as HTMLElement;
    act(() => {
      dpiRow.click();
    });
    const dpiAcc = root.querySelector('[data-section-accordion="sec_dpi"]') as HTMLElement;
    await vi.waitFor(() => {
      expect(dpiAcc.querySelector('[data-accordion-tab="conditions"]')?.classList.contains('is-active')).toBe(true);
    });
    act(() => {
      (dpiAcc.querySelector('[data-accordion-tab="nodes"]') as HTMLButtonElement).click();
    });
    expect(dpiAcc.textContent).toContain('Конфликт');
    expect(dpiAcc.textContent).toContain('Нестабильно');
    expect(dpiAcc.textContent).toContain('port busy');
  });

  it('handles policy section order warning, pin sites modal, temp override modal & pills, and section inspector modal', async () => {
    setupRealBackendMocks();
    const curStore = appStore.getState().store!;
    appStore.setState({
      store: {
        ...curStore,
        sections: [
          { id: 'sec_media', name: 'Media', label: 'Media', enabled: true, connection_type: 'proxy', outbound_source_refs: ['src_eu'], server_domain_rules: [] },
          { id: 'sec_block', name: 'Block', label: 'Ad Block', enabled: true, connection_type: 'block' },
        ],
      },
    });
    const warn = computePolicySectionOrderWarning(appStore.getState().store!);
    expect(warn?.moves).toEqual([{ from: 'sec_block', to: 'sec_media' }]);

    const previewSpy = vi.spyOn(endpoints.diagnostics, 'previewSectionReorder').mockResolvedValue({
      ok: true,
      plan: { route_warnings: ['Rule shift detected'], route_regressions: [] },
    });
    const reorderSpy = vi.spyOn(endpoints.sections, 'reorder').mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.sections, 'tempOverrides').mockResolvedValue({
      ok: true,
      overrides: [
        { section_id: 'sec_media', target_tag: 'node-nl-1', revert_tag: 'node-de-1', created_at: 1, expires_at: 999999, remaining_secs: 600, ttl_secs: 900, reason: 'ui' },
      ],
    });
    const clearOvSpy = vi.spyOn(endpoints.sections, 'clearTempOverrides').mockResolvedValue({ ok: true });

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // Policy warning banner rendered + preflight conflict modal -> confirm -> reorder
    expect(root.querySelector('[data-section-order-warning="1"]')).not.toBeNull();
    await act(async () => {
      (root.querySelector('[data-section-order-move-above="1"]') as HTMLButtonElement).click();
    });
    await flushPromises();
    expect(previewSpy).toHaveBeenCalledWith([{ from: 'sec_block', to: 'sec_media' }]);
    const confirmModal = document.querySelector('[data-modal-id="policy-reorder-confirm"]');
    expect(confirmModal).not.toBeNull();
    await act(async () => {
      const applyBtn = Array.from(confirmModal!.querySelectorAll('button')).find((b) =>
        b.textContent?.includes('Применить всё равно'),
      ) as HTMLButtonElement;
      applyBtn.click();
    });
    await flushPromises();
    expect(reorderSpy).toHaveBeenCalledWith({ id: 'sec_block', to_index: 0 });

    // Multi-move reorder (#915): moving BlockA then BypassB above Main must produce [BlockA, BypassB, Main]
    reorderSpy.mockClear();
    const prevSectionsStore = appStore.getState().store!;
    appStore.setState({
      store: {
        ...curStore,
        sections: [
          { id: 'sec_main', name: 'Main', label: 'Main', enabled: true, connection_type: 'proxy', outbound_source_refs: ['src_eu'], server_domain_rules: [] },
          { id: 'sec_block_a', name: 'BlockA', label: 'BlockA', enabled: true, connection_type: 'block' },
          { id: 'sec_bypass_b', name: 'BypassB', label: 'BypassB', enabled: true, connection_type: 'bypass' },
        ],
      },
    });
    const multiWarn = computePolicySectionOrderWarning(appStore.getState().store!);
    expect(multiWarn?.moves).toEqual([
      { from: 'sec_block_a', to: 'sec_main' },
      { from: 'sec_bypass_b', to: 'sec_main' },
    ]);
    await flushPromises();
    await act(async () => {
      (root.querySelector('[data-section-order-move-above="1"]') as HTMLButtonElement).click();
    });
    await flushPromises();
    const confirmModal2 = document.querySelector('[data-modal-id="policy-reorder-confirm"]');
    expect(confirmModal2).not.toBeNull();
    await act(async () => {
      const applyBtn2 = Array.from(confirmModal2!.querySelectorAll('button')).find((b) =>
        b.textContent?.includes('Применить всё равно'),
      ) as HTMLButtonElement;
      applyBtn2.click();
    });
    await flushPromises();
    expect(reorderSpy.mock.calls.map((c) => c[0])).toEqual([
      { id: 'sec_block_a', to_index: 0 },
      { id: 'sec_bypass_b', to_index: 1 },
    ]);
    appStore.setState({ store: prevSectionsStore });
    await flushPromises();

    // Temp override pill visible on section row + banner in accordion + revert works
    expect(root.querySelector('[data-temp-override-row-pill="sec_media"]')).not.toBeNull();
    act(() => {
      (root.querySelector('[data-section-id="sec_media"]') as HTMLElement).click();
    });
    const acc = root.querySelector('[data-section-accordion="sec_media"]') as HTMLElement;
    await vi.waitFor(() => {
      expect(acc.querySelector('[data-temp-override-banner="sec_media"]')).not.toBeNull();
    });
    await act(async () => {
      (acc.querySelector('[data-clear-temp-override="sec_media"]') as HTMLButtonElement).click();
    });
    await flushPromises();
    expect(clearOvSpy).toHaveBeenCalledWith({ section_id: 'sec_media' });

    // Pin sites modal opens with quick chips
    await act(async () => {
      (acc.querySelector('[data-pin-sites-btn="node-de-1"]') as HTMLButtonElement).click();
    });
    await vi.waitFor(() => {
      expect(document.querySelector('[data-pin-sites-modal="node-de-1"]')).not.toBeNull();
    });
    const pinModal = document.querySelector('[data-pin-sites-modal="node-de-1"]') as HTMLElement;
    act(() => {
      (pinModal.querySelector('[data-pin-quick="chatgpt.com"]') as HTMLButtonElement).click();
    });
    expect((pinModal.querySelector('textarea') as HTMLTextAreaElement).value).toContain('chatgpt.com');
  });

  it('verifies priorityUtils, concurrency cap, Priority modal telemetry, inbound live rates, adblock bars, and rich layout editor', async () => {
    // resolvePriorityLevelBadge
    expect(
      resolvePriorityLevelBadge({ levelName: '🇩🇪 DE-1', levelIndex: 0, displayName: 'DE-1' }, 'DE-1'),
    ).toBe('[#1]');
    expect(
      resolvePriorityLevelBadge({ levelName: 'Backup EU', levelIndex: 1, displayName: 'NL-1' }, 'NL-1'),
    ).toBe('[Backup EU]');

    // parseFailureReason strips generic delay test string
    expect(parseFailureReason({ message: 'an error occurred in the delay test' })).toBe('');
    expect(parseFailureReason({ reason: 'tls handshake timeout' })).toBe('tls handshake timeout');

    // Concurrency cap strictly <= PRIORITY_PROBE_CONCURRENCY (8)
    let inflight = 0;
    let peak = 0;
    await probeWithConcurrency(Array.from({ length: 20 }, (_, i) => i), PRIORITY_PROBE_CONCURRENCY, async () => {
      inflight += 1;
      peak = Math.max(peak, inflight);
      await Promise.resolve();
      inflight -= 1;
      return 1;
    });
    expect(peak).toBeLessThanOrEqual(8);

    // Priority modal renders level badges, telemetry pills, fallback badge & switch-to-auto
    const root = mount(
      <>
        <ModalHost />
        <ToastHost />
      </>,
    );
    const fakeSection = {
      id: 'sec_p',
      name: 'Prio',
      label: 'Prio',
      category: 'proxy' as const,
      engineLabel: 'VLESS',
      engineBadges: [],
      protocolBadge: 'VLESS',
      extraCount: 0,
      transportBadges: [],
      protocolSummary: 'VLESS',
      subtitle: '',
      col2Label: 'Server',
      col2Value: 'DE-1',
      col3Label: 'Selector',
      strategyType: 'priority' as const,
      strategyLabel: 'Priority',
      activeTag: 'node-de-1',
      activeNodeLabel: 'DE-1',
      download: 0,
      upload: 0,
      connections: 0,
      latencyMs: 42,
      hidden: false,
      hideTrafficAndConns: false,
      members: [
        { tag: 'node-de-1', label: 'DE-1', protocol: 'VLESS', latencyMs: 42, level: 1, levelName: '🇩🇪 DE-1', levelIndex: 0, active: true },
        { tag: 'node-nl-1', label: 'NL-1', protocol: 'VLESS', latencyMs: 88, level: 2, levelName: 'Backup EU', levelIndex: 1, active: false },
      ],
      subscriptionMeta: [],
      subscriptionSourceCount: 0,
      autoGroups: [
        {
          groupTag: 'bal-sec_p-p1',
          displayName: 'EU Prio',
          kind: 'priority' as const,
          outbounds: ['node-de-1', 'node-nl-1'],
          activeTag: 'node-de-1',
          selectionMode: 'manual' as const,
          url: 'https://www.gstatic.com/generate_204',
          testingUrls: ['https://www.gstatic.com/generate_204', 'https://cp.cloudflare.com'],
          activeCheckInterval: '15s',
          recoveryCheckInterval: '30s',
          pickFastest: true,
          interruptExistConnections: false,
          fallbackActive: true,
          passedUrls: 1,
          totalUrls: 2,
          updatedAt: Math.floor(Date.now() / 1000) - 3,
          levels: [],
          telemetry: {
            'node-de-1': { ewma_rtt_ms: 42, jitter_ms: 3, loss_penalty: 5, quarantined: true, quarantine_rem_s: 9 },
          },
        },
      ],
      conditionRefs: [],
      conditionSummaries: [],
      directRuleGroups: [],
      balancerSummaries: [],
      serverDomainRules: [],
      sectionOrderIndex: 0,
    };
    act(() => {
      openPriorityDetailsModal(
        fakeSection,
        vi.fn(async () => {}),
        vi.fn(async () => 50),
        fakeSection.autoGroups[0],
      );
    });
    const pModal = document.querySelector('[data-modal-id="priority-details"]') as HTMLElement;
    expect(pModal.textContent).toContain('[#1]');
    expect(pModal.textContent).toContain('[Backup EU]');
    expect(pModal.textContent).toContain('Fallback (1/2 URL)');
    expect(pModal.textContent).toContain('EWMA 42ms');
    expect(pModal.textContent).toContain('Джиттер ±3мс');
    expect(pModal.textContent).toContain('Штраф 5');
    expect(pModal.textContent).toContain('Карантин 9с');
    expect(pModal.textContent).toContain('Перейти на автовыбор');

    // Live inbound speed deltas via tracker
    const tracker = createInboundRateTracker();
    const srvStore = { servers: [{ id: 'srv1', label: 'VLESS Home', protocol: 'vless', listen_port: 443, enabled: true }] };
    const snap1 = parseConnectionsSnapshot({ connections: [{ id: 'c1', metadata: { inbound: 'srv-srv1', sourceIP: '10.0.0.2', host: 'example.com' }, download: 1000, upload: 500, chains: ['Main'] }] }, srvStore, {});
    buildInboundSummary(srvStore, snap1, {}, tracker, 1000);
    const snap2 = parseConnectionsSnapshot({ connections: [{ id: 'c1', metadata: { inbound: 'srv-srv1', sourceIP: '10.0.0.2', host: 'example.com' }, download: 3000, upload: 1500, chains: ['Main'] }] }, srvStore, {});
    const sum2 = buildInboundSummary(srvStore, snap2, {}, tracker, 3000);
    expect(sum2.totalDownSpeed).toBe(1000);
    expect(sum2.totalUpSpeed).toBe(500);
    expect(sum2.servers[0].stats.clients[0].isOnline).toBe(true);

    // InboundServersStrip: tailscale Running pill + error pill
    const tsRoot = mount(
      <InboundServersStrip
        isRunning={true}
        summary={{
          enabledCount: 2,
          totalCount: 2,
          totalActiveClients: 0,
          totalActiveConns: 0,
          totalDownload: 0,
          totalUpload: 0,
          totalDownSpeed: 0,
          totalUpSpeed: 0,
          servers: [
            { id: 'ts1', label: 'Mesh', country: '', enabled: true, protocol: 'tailscale', protocolShort: 'Tailscale', security: '', transport: '', port: 'Mesh', publicPort: '', behindReverseProxy: false, stats: { activeConns: 0, activeClientsCount: 0, download: 0, upload: 0, downSpeed: 0, upSpeed: 0, clients: [] } },
            { id: 'bad1', label: 'Broken', country: '', enabled: true, protocol: 'vless', protocolShort: 'VLESS', security: '', transport: '', port: '443', publicPort: '', behindReverseProxy: false, error: 'bind failed', stats: { activeConns: 0, activeClientsCount: 0, download: 0, upload: 0, downSpeed: 0, upSpeed: 0, clients: [] } },
          ],
        }}
        onOpenSubscription={() => {}}
        onOpenServers={() => {}}
        onShowServerQr={() => {}}
        onOpenServerSettings={() => {}}
      />,
    );
    expect(tsRoot.textContent).toContain('Работает');
    expect(tsRoot.querySelector('.tachyon-inbound-chip__error-pill')).not.toBeNull();

    // AdguardCard proportional bars, list_source, client.top_domains[0], minimal_pill & error Waiting badge
    const abStats = normalizeAdblockStats(
      {
        ok: true,
        total_blocked: 120,
        unique_domains: 12,
        unique_clients: 3,
        top_domains: [{ domain: 'ads.example.com', count: 80, list_source: '/etc/lists/oisd.trs' }],
        clients: [{ client_ip: '192.168.1.50', client_name: 'TV', blocked_count: 60, top_domains: [{ domain: 'track.tv', count: 40 }] }],
      },
      '24h',
      false,
      false,
    );
    const abRoot = mount(
      <AdguardCard stats={abStats} period="24h" loading={false} viewMode="top_domains" onSelectPeriod={() => {}} onRefresh={() => {}} onOpenJournal={() => {}} />,
    );
    expect(abRoot.querySelector('.tachyon-adblock-bar__fill')).not.toBeNull();
    expect(abRoot.textContent).toContain('oisd');

    const abClients = mount(
      <AdguardCard stats={abStats} period="24h" loading={false} viewMode="clients_focus" onSelectPeriod={() => {}} onRefresh={() => {}} onOpenJournal={() => {}} />,
    );
    expect(abClients.textContent).toContain('track.tv');

    const abMin = mount(
      <AdguardCard stats={abStats} period="24h" loading={false} viewMode="minimal_pill" onSelectPeriod={() => {}} onRefresh={() => {}} onOpenJournal={() => {}} />,
    );
    expect(abMin.textContent).toContain('12 дом.');
    expect(abMin.textContent).toContain('3 устр.');
    expect(abMin.textContent).toContain('ads.example.com');

    const abErr = mount(
      <AdguardCard stats={normalizeAdblockStats(null, '24h', false, true)} period="24h" loading={false} onSelectPeriod={() => {}} onRefresh={() => {}} onOpenJournal={() => {}} />,
    );
    expect(abErr.textContent).toContain('Ожидание');

    // Rich 2-column DashboardLayoutEditor preset cards, mini-schematics, width toggle, hidden tray & drag-and-drop
    const initialLayout = parseDashboardLayout({});
    function LayoutEditorHarness() {
      const [preset, setPreset] = useState<DashboardPresetId>(initialLayout.preset);
      const [widgets, setWidgets] = useState<DashboardWidgetPlacement[]>(() =>
        initialLayout.widgets.map((w) => ({ ...w })),
      );
      return (
        <DashboardLayoutEditor
          preset={preset}
          widgets={widgets}
          autoFullIds={computeAutoFullWidgetIds(widgets)}
          presetAttr="modal"
          onPickPreset={(id) => {
            const def = DASHBOARD_PRESETS.find((p) => p.id === id) ?? DASHBOARD_PRESETS[0];
            setPreset(def.id);
            setWidgets(def.widgets.map((w) => ({ ...w })));
          }}
          onUpdateWidget={(idx, patch) => {
            setPreset('custom');
            setWidgets((prev) => prev.map((w, i) => (i === idx ? { ...w, ...patch } : w)));
          }}
          onMoveWidget={(idx, dir) => {
            const target = idx + dir;
            if (target < 0 || target >= widgets.length) return;
            setPreset('custom');
            setWidgets((prev) => {
              const next = [...prev];
              [next[idx], next[target]] = [next[target], next[idx]];
              return next;
            });
          }}
          onReorderWidget={(fromIdx, toIdx) => {
            if (fromIdx === toIdx) return;
            setPreset('custom');
            setWidgets((prev) => {
              const next = [...prev];
              const [moved] = next.splice(fromIdx, 1);
              next.splice(toIdx, 0, moved);
              return next;
            });
          }}
        />
      );
    }
    const cust = mount(<LayoutEditorHarness />);
    expect(cust.querySelectorAll('.tachyon-dash-preset-card').length).toBe(5);
    expect(cust.querySelectorAll('.tachyon-dash-preset-card__preview').length).toBe(5);
    expect(cust.querySelectorAll('.tachyon-visual-canvas-grid').length).toBe(1);
    expect(cust.querySelectorAll('.tachyon-dash-view-chip').length).toBeGreaterThan(20);
    expect(cust.querySelectorAll('.tachyon-dash-view-chip svg.tachyon-view-mini-schematic').length).toBeGreaterThan(20);

    // Toggle first widget to 50% and hide it -> moves to hidden tray
    const kpiCard = cust.querySelector('[data-customize-widget="kpi"]') as HTMLElement;
    const hideBtn = kpiCard.querySelector('.tachyon-dash-widget-row__check') as HTMLButtonElement;
    act(() => {
      hideBtn.click();
    });
    const tray = cust.querySelector('[data-dashboard-hidden-tray]') as HTMLElement;
    expect(tray).not.toBeNull();
    expect(tray.querySelector('[data-customize-widget="kpi"]')).not.toBeNull();
    expect(root).not.toBeNull();

    // Drag-and-drop reorders slots inside the visual board
    const beforeIds = Array.from(
      cust.querySelectorAll('[data-dashboard-widget-editor] [data-customize-widget]'),
    ).map((el) => el.getAttribute('data-customize-widget'));
    const firstSlot = cust.querySelector('[data-dashboard-widget-editor] [data-customize-widget]') as HTMLElement;
    const thirdSlot = cust.querySelectorAll('[data-dashboard-widget-editor] [data-customize-widget]')[2] as HTMLElement;
    const fromIdx = firstSlot.getAttribute('data-slot-idx') ?? '0';
    const dt = {
      effectAllowed: 'move',
      setData: () => {},
      getData: () => fromIdx,
    };
    act(() => {
      const ds = new Event('dragstart', { bubbles: true });
      Object.defineProperty(ds, 'dataTransfer', { value: dt });
      firstSlot.dispatchEvent(ds);
      const dp = new Event('drop', { bubbles: true, cancelable: true });
      Object.defineProperty(dp, 'dataTransfer', { value: dt });
      thirdSlot.dispatchEvent(dp);
    });
    const afterIds = Array.from(
      cust.querySelectorAll('[data-dashboard-widget-editor] [data-customize-widget]'),
    ).map((el) => el.getAttribute('data-customize-widget'));
    expect(afterIds).not.toEqual(beforeIds);
    expect(afterIds[2]).toBe(beforeIds[0]);
  });

  it('matches real Rust contracts: schema fields, object findings/regressions, hiddenOutboundTags map, source refresh id, prefixed dedup, balancerSummaries, failed probe ERR, and switch-to-auto', async () => {
    setupRealBackendMocks();
    const curStore = appStore.getState().store!;
    appStore.setState({
      store: {
        ...curStore,
        sections: [
          {
            id: 'sec_rust',
            name: 'RustSec',
            label: 'RustSec',
            enabled: true,
            connection_type: 'proxy',
            outbound_source_refs: ['src_prefixed'],
            condition_refs: ['cond_all', 'cond_not'],
            balancer_refs: ['bal_only'],
            user_domains: ['direct.example'],
            community_lists: ['ru-blocked'],
            geosite_codes: ['youtube'],
            geoip_codes: ['us'],
            user_subnets: ['10.10.0.0/16'],
            rule_set: ['rs-inline'],
            rule_set_urls: ['https://example.com/list.trs'],
          },
          {
            id: 'sec_block',
            name: 'Block',
            label: 'Block',
            enabled: true,
            connection_type: 'block',
          },
        ],
        conditions: [
          {
            id: 'cond_all',
            name: 'All Rule',
            condition_type: 'all',
            community_lists: ['openai'],
            user_domains: ['api.openai.com'],
            geosite_codes: ['openai'],
            geoip_codes: ['eu'],
            rule_set: ['rs-a'],
            rule_set_with_subnets: ['rs-b'],
            source_ips: ['192.168.1.25'],
            source_macs: ['AA:BB:CC:DD:EE:FF'],
            dst_ports: ['443'],
            children: ['child_1'],
          },
          {
            id: 'cond_not',
            name: 'Negated Rule',
            condition_type: 'not',
            invert: false,
            user_subnets: ['192.168.99.0/24'],
          },
        ],
        balancers: [
          { id: 'bal_only', name: 'Static Bal', balancer_type: 'priority', check_interval: 30, tolerance: 50 },
        ],
        outbound_sources: [
          {
            id: 'src_prefixed',
            name: 'Prefixed Sub',
            source_type: 'subscription',
            node_prefix: '[EU] ',
            cached_nodes: [
              { tag: 'raw-de-1', name: 'DE-1', protocol: 'vless' },
            ],
          },
        ],
      },
    });
    vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({
      ok: true,
      priority: {},
      section_cache: {
        sec_rust: {
          subscriptionMetadata: [
            {
              sourceId: 'src_prefixed',
              sourceIndex: 1,
              title: 'Prefixed Sub',
              nodeCount: 2,
              hiddenCount: 1,
              totalCount: 3,
              traffic: { upload: 0, download: 0, used: 0, total: 0, remaining: 0, isUnlimited: true },
            },
          ],
          outboundMetadata: {
            names: { '[EU] raw-de-1': '🇩🇪 EU DE-1', 'node-hidden': 'Hidden A', 'node-meta-hidden': 'Hidden B' },
            protocols: { '[EU] raw-de-1': 'vless', 'node-hidden': 'vless', 'node-meta-hidden': 'vless' },
            source_ids: { '[EU] raw-de-1': 'src_prefixed', 'node-hidden': 'src_prefixed', 'node-meta-hidden': 'src_prefixed' },
            sources: { '[EU] raw-de-1': 'sub:1', 'node-hidden': 'sub:1', 'node-meta-hidden': 'sub:1' },
            hidden: { 'node-meta-hidden': true },
          },
          hiddenOutboundTags: { 'node-hidden': true },
        },
      },
      errors: {},
    });
    const refreshSpy = vi.spyOn(endpoints.sources, 'refresh').mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.core, 'nodeDelay').mockRejectedValue(new Error('timeout'));
    vi.spyOn(endpoints.diagnostics, 'previewSectionReorder').mockResolvedValue({
      ok: true,
      plan: {
        route_warnings: [{ code: 'shadow', severity: 'warn', section_id: 'sec_block', shadowed_by: 'sec_rust', sample: 'ads.example', message: 'Block shadowed by RustSec' }],
        route_regressions: [{ target: 'example.com', before_section: 'sec_rust', before_outbound: 'p', after_section: 'sec_block', after_outbound: 'reject', undetermined: false, reason: 'order' }],
      },
    });

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // 1. Real RouteGuardFinding & RouteRegressionDiff objects formatted in conflict modal
    await act(async () => {
      (root.querySelector('[data-section-order-move-above="1"]') as HTMLButtonElement).click();
    });
    await flushPromises();
    const conflictModal = document.querySelector('[data-modal-id="policy-reorder-confirm"]') as HTMLElement;
    expect(conflictModal.textContent).toContain('Block shadowed by RustSec');
    expect(conflictModal.textContent).toContain('example.com: sec_rust → sec_block (order)');
    act(() => closeAllModals());

    // 2. Expand accordion: verify prefixed dedup + hiddenOutboundTags object map
    act(() => {
      (root.querySelector('[data-section-id="sec_rust"]') as HTMLElement).click();
    });
    const acc = root.querySelector('[data-section-accordion="sec_rust"]') as HTMLElement;
    await vi.waitFor(() => {
      expect(acc.querySelectorAll('[data-outbound-tag]').length).toBeGreaterThan(0);
    });
    const tags = Array.from(acc.querySelectorAll('[data-outbound-tag]')).map((el) => el.getAttribute('data-outbound-tag'));
    expect(tags).toContain('[EU] raw-de-1');
    expect(tags).not.toContain('raw-de-1');
    expect(tags).not.toContain('node-hidden');
    expect(tags).not.toContain('node-meta-hidden');

    // 3. Refresh subscriptions sends { id: 'sec_rust' } (not { section_id })
    const refBtn = Array.from(acc.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Обновить подписки'),
    ) as HTMLButtonElement;
    await act(async () => {
      refBtn.click();
    });
    await flushPromises();
    expect(refreshSpy).toHaveBeenCalledWith({ id: 'sec_rust' });

    // 4. Failed latency probe marks node as ERR (-1) instead of staying '—'
    const latBtn = acc.querySelector('.tachyon-outbound-latency') as HTMLButtonElement;
    await act(async () => {
      latBtn.click();
    });
    await flushPromises();
    expect(acc.querySelector('.tachyon-outbound-latency')?.textContent).toBe('ERR');

    // 5. Conditions tab renders real Rust TrafficCondition, RoutingSection & balancerSummaries fallback
    act(() => {
      (acc.querySelector('[data-accordion-tab="conditions"]') as HTMLButtonElement).click();
    });
    expect(acc.textContent).toContain('AND');
    expect(acc.textContent).toContain('NOT (!)');
    expect(acc.textContent).toContain('List: openai');
    expect(acc.textContent).toContain('List: api.openai.com');
    expect(acc.textContent).toContain('GeoSite: openai');
    expect(acc.textContent).toContain('GeoIP: eu');
    expect(acc.textContent).toContain('RuleSet: rs-a');
    expect(acc.textContent).toContain('RuleSet: rs-b');
    expect(acc.textContent).toContain('Client: 192.168.1.25');
    expect(acc.textContent).toContain('MAC: AA:BB:CC:DD:EE:FF');
    expect(acc.textContent).toContain('Port: 443');
    expect(acc.textContent).toContain('Member: child_1');
    expect(acc.textContent).toContain('direct.example');
    expect(acc.textContent).toContain('ru-blocked');
    expect(acc.textContent).toContain('10.10.0.0/16');
    expect(acc.textContent).toContain('https://example.com/list.trs');
    expect(acc.querySelector('[data-balancer-summary="bal_only"]')).not.toBeNull();
    expect(acc.textContent).toContain('Static Bal');

    // 6. Switch to auto resolves effective active member instead of raw bal-... tag
    const autoGroup = {
      groupTag: 'bal-sec_rust-p1',
      displayName: 'Auto Group',
      kind: 'priority' as const,
      outbounds: ['[EU] raw-de-1'],
      activeTag: '[EU] raw-de-1',
      selectionMode: 'manual' as const,
      testingUrls: [],
      levels: [],
    };
    const selSpy = vi.fn(async () => {});
    act(() => {
      openPriorityDetailsModal(
        {
          id: 'sec_rust',
          name: 'RustSec',
          label: 'RustSec',
          category: 'proxy',
          engineLabel: 'VLESS',
          engineBadges: [],
          protocolBadge: 'VLESS',
          extraCount: 0,
          transportBadges: [],
          protocolSummary: 'VLESS',
          subtitle: '',
          col2Label: 'Server',
          col2Value: 'DE-1',
          col3Label: 'Selector',
          strategyType: 'priority',
          strategyLabel: 'Priority',
          activeTag: '[EU] raw-de-1',
          activeNodeLabel: '🇩🇪 EU DE-1',
          download: 0,
          upload: 0,
          connections: 0,
          latencyMs: 0,
          hidden: false,
          hideTrafficAndConns: false,
          members: [{ tag: '[EU] raw-de-1', label: '🇩🇪 EU DE-1', protocol: 'VLESS', latencyMs: 40, level: 1, active: true }],
          subscriptionMeta: [],
          subscriptionSourceCount: 0,
          autoGroups: [autoGroup],
          conditionRefs: [],
          conditionSummaries: [],
          directRuleGroups: [],
          balancerSummaries: [],
          serverDomainRules: [],
          sectionOrderIndex: 0,
        },
        selSpy,
        async () => 40,
        autoGroup,
      );
    });
    const pModal = document.querySelector('[data-modal-id="priority-details"]') as HTMLElement;
    const autoBtn = Array.from(pModal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Перейти на автовыбор'),
    ) as HTMLButtonElement;
    await act(async () => {
      autoBtn.click();
    });
    await flushPromises();
    expect(selSpy).toHaveBeenCalledWith('sec_rust', 'bal-sec_rust-p1');
    expect(pModal.querySelector('dd strong')?.textContent).toBe('🇩🇪 EU DE-1');
    act(() => closeAllModals());
  });

  it('resolves Priority level badges from group.levels and falls back to [#N] when levels are empty', async () => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    act(() => {
      render(<ModalHost />, host);
    });
    try {
      const baseSection = {
        id: 'sec_lvl',
        name: 'Levels Sec',
        label: 'Levels Sec',
        category: 'proxy' as const,
        engineLabel: 'VLESS',
        engineBadges: [],
        protocolBadge: 'VLESS',
        extraCount: 0,
        transportBadges: [],
        protocolSummary: 'VLESS',
        subtitle: '',
        col2Label: 'Server',
        col2Value: 'Node A',
        col3Label: 'Selector',
        strategyType: 'priority' as const,
        strategyLabel: 'Priority',
        activeTag: 'n1',
        activeNodeLabel: 'Node A',
        download: 0,
        upload: 0,
        connections: 0,
        latencyMs: 30,
        hidden: false,
        hideTrafficAndConns: false,
        members: [
          { tag: 'n1', label: 'Node A', protocol: 'vless', latencyMs: 30, active: true },
          { tag: 'n2', label: 'Node B', protocol: 'vless', latencyMs: 50, active: false },
        ],
        subscriptionMeta: [],
        subscriptionSourceCount: 0,
        autoGroups: [],
        conditionRefs: [],
        conditionSummaries: [],
        directRuleGroups: [],
        balancerSummaries: [],
        serverDomainRules: [],
        sectionOrderIndex: 0,
      };

      // Case 1: group.levels maps member tags -> displayName
      act(() => {
        openPriorityDetailsModal(
          baseSection,
          vi.fn(async () => {}),
          vi.fn(async () => 40),
          {
            groupTag: 'grp-lvl',
            displayName: 'Priority',
            kind: 'priority',
            outbounds: ['n1', 'n2'],
            activeTag: 'n1',
            selectionMode: 'auto',
            testingUrls: [],
            levels: [
              { id: 'l1', displayName: 'Primary EU', order: 0, direct: false, outbounds: ['n1'] },
              { id: 'l2', displayName: 'Fallback US', order: 1, direct: false, outbounds: ['n2'] },
            ],
          },
        );
      });
      const m1 = document.querySelector('[data-modal-id="priority-details"]') as HTMLElement;
      expect(m1.textContent).toContain('[Primary EU]');
      expect(m1.textContent).toContain('[Fallback US]');
      expect(m1.querySelector('.tachyon_dashboard-page__outbound-grid__item__snake')).toBeNull();
      act(() => closeAllModals());

      // Case 2: empty group.levels and no member.levelName -> [#1], [#2] (never raw "[1]")
      act(() => {
        openPriorityDetailsModal(
          baseSection,
          vi.fn(async () => {}),
          vi.fn(async () => 40),
          {
            groupTag: 'grp-empty',
            displayName: 'Priority',
            kind: 'priority',
            outbounds: ['n1', 'n2'],
            activeTag: 'n1',
            selectionMode: 'auto',
            testingUrls: [],
            levels: [],
          },
        );
      });
      const m2 = document.querySelector('[data-modal-id="priority-details"]') as HTMLElement;
      expect(m2.textContent).toContain('[#1]');
      expect(m2.textContent).toContain('[#2]');
      expect(m2.textContent).not.toContain('[1]');
      act(() => closeAllModals());
    } finally {
      render(null, host);
      host.remove();
    }
  });

  it('groups subscriptions in table mode, highlights only active selector, resolves nested URLTest protocols, and renders muted exit-country error', () => {
    const store = {
      sections: [
        {
          id: 'Main',
          name: 'Main',
          label: 'Main',
          enabled: true,
          connection_type: 'proxy',
          outbound_source_refs: [],
          server_domain_rules: [],
        },
      ],
      outbound_sources: [],
      outbound_groups: [],
      balancers: [],
      conditions: [],
    };
    const runtimeState = {
      ok: true,
      priority: {},
      errors: {},
      section_cache: {
        Main: {
          subscriptionMetadata: [
            {
              sourceId: 'sub10',
              sourceIndex: 10,
              title: 'Tachyon',
              nodeCount: 1,
              hiddenCount: 0,
              totalCount: 1,
              traffic: { upload: 0, download: 0, used: 1024, total: 10240, remaining: 9216, isUnlimited: false },
            },
            {
              sourceId: 'sub2',
              sourceIndex: 2,
              title: 'SoftPortal',
              nodeCount: 1,
              hiddenCount: 0,
              totalCount: 1,
              traffic: { upload: 0, download: 0, used: 2048, total: 10240, remaining: 8192, isUnlimited: false },
            },
            {
              sourceId: 'sub1',
              sourceIndex: 1,
              title: 'Cloud VPN',
              nodeCount: 2,
              hiddenCount: 0,
              totalCount: 2,
              traffic: { upload: 0, download: 0, used: 512, total: 0, remaining: 0, isUnlimited: true },
            },
          ],
          outboundMetadata: {
            names: {
              'clouds-auto-fast': 'Clouds ⚡ Авто — Быстрый',
              'cloud-fi': '🇫🇮 WireGuard',
              'sp-de': '🇩🇪 DE Soft',
              'ty-nl': '🇳🇱 NL Tachyon',
              'manual-us': '🇺🇸 US Manual',
              'manual-raw': 'Relay Node',
            },
            protocols: {
              'clouds-auto-fast': 'urltest',
              'cloud-fi': 'vless',
              'sp-de': 'vless',
              'ty-nl': 'vless',
              'manual-us': 'vless',
              'manual-raw': 'vless',
            },
            countries: {
              'clouds-auto-fast': 'FI',
            },
            sources: {
              'clouds-auto-fast': 'sub:1',
              'cloud-fi': 'sub:1',
              'sp-de': 'sub:2',
              'ty-nl': 'sub:10',
            },
            source_names: {
              'clouds-auto-fast': 'Cloud VPN',
              'cloud-fi': 'Cloud VPN',
              'sp-de': 'SoftPortal',
              'ty-nl': 'Tachyon',
            },
          },
          priorityGroups: {
            'bal-Main-Priority': {
              displayName: 'Priority',
              outbounds: ['cloud-fi', 'sp-de'],
            },
          },
          urltestGroups: {
            'bal-Main-Stability': {
              displayName: 'Stability',
              outbounds: ['clouds-auto-fast', 'ty-nl'],
            },
          },
        },
      },
    };
    const liveObj = {
      node_latencies_ms: {},
      outbound_health: [
        { tag: 'sel-Main', selected: 'bal-Main-Stability', kind: 'Selector' },
        { tag: 'bal-Main-Stability', selected: 'clouds-auto-fast', ewma_handshake_ms: 53, kind: 'URLTest' },
        { tag: 'bal-Main-Priority', selected: 'cloud-fi', ewma_handshake_ms: 41, kind: 'Priority' },
        { tag: 'clouds-auto-fast', selected: 'cloud-fi', ewma_handshake_ms: 53, kind: 'URLTest' },
      ],
      group_selection_history: {
        'bal-Main-Priority': { last_selected: 'sp-de' },
      },
    };
    const failoverGroups = [
      { tag: 'sel-Main', current: 'bal-Main-Stability', type: 'Selector' },
      { tag: 'bal-Main-Stability', current: 'clouds-auto-fast', current_rtt_ms: 53, type: 'URLTest' },
    ];

    const sections = buildDashboardSections(
      store,
      runtimeState,
      parseConnectionsSnapshot(null, store, liveObj),
      new Map(),
      new Map(),
      liveObj,
      failoverGroups,
    );
    expect(sections).toHaveLength(1);
    const main = sections[0];

    expect(main.activeSelectorTag).toBe('bal-Main-Stability');
    expect(main.strategyType).toBe('urltest');
    expect(main.strategyLabel).toBe('Stability (URLTest)');
    expect(main.activeTag).toBe('cloud-fi');
    expect(main.protocolBadge).toBe('VLESS');
    expect(main.members.every((m) => !m.active)).toBe(true);

    const nestedAuto = main.members.find((m) => m.tag === 'clouds-auto-fast')!;
    expect(nestedAuto.protocol).toBe('URLTest');
    expect(nestedAuto.exitCountry).toBe('FI');
    expect(nestedAuto.latencyMs).toBe(53);

    const stabilityAg = main.autoGroups.find((g) => g.groupTag === 'bal-Main-Stability')!;
    const priorityAg = main.autoGroups.find((g) => g.groupTag === 'bal-Main-Priority')!;
    expect(stabilityAg.activeTag).toBe('clouds-auto-fast');
    expect(stabilityAg.latencyMs).toBe(53);
    expect(priorityAg.activeTag).toBe('cloud-fi');
    expect(priorityAg.latencyMs).toBe(41);

    // Legacy view key fallback respected when new key is absent
    localStorage.setItem('tachyon_dashboard_nodes_view_v1', 'tiles');
    localStorage.removeItem(NODES_VIEW_STORAGE_KEY);
    const onSelectNode = vi.fn();
    const onOpenAutoGroupDetails = vi.fn();
    const exitProbes = new Map<string, { loading?: boolean; country?: string; ip?: string; error?: string }>([
      ['manual-raw', { error: 'timeout' }],
    ]);

    const rootLegacy = mount(
      <SectionAccordion
        section={main}
        exitProbes={exitProbes}
        onSelectNode={onSelectNode}
        onTestSectionLatency={vi.fn()}
        onTestNodeLatency={vi.fn()}
        onRefreshSubs={vi.fn()}
        onCopyNodeLink={vi.fn()}
        onPinSites={vi.fn()}
        onProbeExitCountry={vi.fn()}
        onOpenAutoGroupDetails={onOpenAutoGroupDetails}
        onOpenRoutes={vi.fn()}
      />,
    );
    expect(rootLegacy.querySelector('[data-nodes-view-btn="tiles"]')?.classList.contains('is-active')).toBe(true);

    // Switch to table mode and verify numeric subscription grouping + independent tables
    act(() => {
      (rootLegacy.querySelector('[data-nodes-view-btn="table"]') as HTMLButtonElement).click();
    });
    expect(localStorage.getItem(NODES_VIEW_STORAGE_KEY)).toBe('table');

    const headers = Array.from(rootLegacy.querySelectorAll('.tachyon_dashboard-page__subscription-meta'));
    expect(headers.map((h) => h.textContent)).toHaveLength(4);
    expect(headers[0].textContent).toContain('Cloud VPN');
    expect(headers[1].textContent).toContain('SoftPortal');
    expect(headers[2].textContent).toContain('Tachyon');
    expect(headers[3].textContent).toContain('Отдельные серверы');

    const tablesBefore = rootLegacy.querySelectorAll('.tachyon-dashboard-nodes-table');
    expect(tablesBefore.length).toBe(4);

    // Native order preserved initially (matches main.members order, not forced latency sort) and inactive headers show ↕
    const firstTableHeaders = Array.from(tablesBefore[0].querySelectorAll('thead th'));
    expect(firstTableHeaders[0].textContent).toContain('↕');
    const sub1Members = main.members.filter((m) => m.sourceKey === 'sub:1');
    const sub1Rows = Array.from(tablesBefore[0].querySelectorAll('tbody tr'));
    expect(sub1Rows[0].getAttribute('data-outbound-tag')).toBe(sub1Members[0].tag);
    expect(sub1Rows[1].getAttribute('data-outbound-tag')).toBe(sub1Members[1].tag);
    expect(tablesBefore[0].textContent).toContain('URLTest');

    // Sort indicator cycles ↑ -> ↓ -> ↕ (reset to native order)
    act(() => {
      (firstTableHeaders[0] as HTMLElement).click();
    });
    expect(firstTableHeaders[0].textContent).toContain('↑');
    act(() => {
      (firstTableHeaders[0] as HTMLElement).click();
    });
    expect(firstTableHeaders[0].textContent).toContain('↓');
    act(() => {
      (firstTableHeaders[0] as HTMLElement).click();
    });
    expect(firstTableHeaders[0].textContent).toContain('↕');
    expect(tablesBefore[0].querySelector('tbody tr')?.getAttribute('data-outbound-tag')).toBe(sub1Members[0].tag);

    // Muted '—' with error tooltip for failed exit-country probe (never bright red 'Ошибка' text)
    const errCell = rootLegacy.querySelector('[data-exit-country-state="error"]') as HTMLElement;
    expect(errCell).not.toBeNull();
    expect(errCell.textContent).toBe('—');
    expect(errCell.classList.contains('is-error')).toBe(true);
    expect(errCell.closest('td')?.getAttribute('title')).toContain('timeout');

    // Auto-groups: ONLY Stability is active (never both Priority and Stability)
    const activeAutoCards = rootLegacy.querySelectorAll('.tachyon_dashboard-page__auto-group-card.is-active');
    expect(activeAutoCards.length).toBe(1);
    expect(activeAutoCards[0].getAttribute('data-auto-group-tag')).toBe('bal-Main-Stability');

    // Click Priority auto-group card selects it; clicking Details stops propagation
    const prioCard = rootLegacy.querySelector('[data-auto-group-tag="bal-Main-Priority"]') as HTMLElement;
    act(() => {
      prioCard.click();
    });
    expect(onSelectNode).toHaveBeenCalledWith('Main', 'bal-Main-Priority');
    onSelectNode.mockClear();
    const detailsBtn = prioCard.querySelector('button') as HTMLButtonElement;
    act(() => {
      detailsBtn.click();
    });
    expect(onOpenAutoGroupDetails).toHaveBeenCalledTimes(1);
    expect(onSelectNode).not.toHaveBeenCalled();

    // Conditions tab also highlights ONLY Stability
    act(() => {
      (rootLegacy.querySelector('[data-accordion-tab="conditions"]') as HTMLButtonElement).click();
    });
    const activeCondCards = rootLegacy.querySelectorAll('.tachyon-sec-modal__card.is-active');
    expect(activeCondCards.length).toBe(1);
    expect(activeCondCards[0].textContent).toContain('Stability');

    // Back to nodes tab -> collapse SoftPortal only hides SoftPortal's table
    act(() => {
      (rootLegacy.querySelector('[data-accordion-tab="nodes"]') as HTMLButtonElement).click();
    });
    const subHeaders = Array.from(rootLegacy.querySelectorAll('.tachyon_dashboard-page__subscription-meta'));
    act(() => {
      (subHeaders[1] as HTMLElement).click();
    });
    expect(rootLegacy.querySelectorAll('.tachyon-dashboard-nodes-table').length).toBe(3);

    // Filter by country DE -> only SoftPortal group remains (empty groups omitted)
    act(() => {
      (subHeaders[1] as HTMLElement).click();
    });
    act(() => {
      (rootLegacy.querySelector('.tachyon_dashboard-page__country-chips__header') as HTMLElement).click();
    });
    const deChip = Array.from(rootLegacy.querySelectorAll('.tachyon_dashboard-page__country-chip')).find((c) =>
      c.textContent?.includes('DE') || c.textContent?.includes('Германия'),
    ) as HTMLButtonElement;
    expect(deChip).toBeDefined();
    act(() => {
      deChip.click();
    });
    expect(rootLegacy.querySelectorAll('.tachyon_dashboard-page__subscription-meta').length).toBe(1);
    expect(rootLegacy.querySelector('.tachyon_dashboard-page__subscription-meta')?.textContent).toContain('SoftPortal');
  });

  it('Wave 1 parity: Priority modal verbatim Russian fields/classes & AdguardCard classes', () => {
    const root = mount(
      <>
        <ModalHost />
        <AdguardCard
          stats={{
            ok: true,
            period: '24h',
            total_blocked: 0,
            unique_domains: 0,
            unique_clients: 0,
            top_domains: [],
            clients: [],
            recent_events: [],
          }}
          period="24h"
          loading={false}
          onSelectPeriod={() => {}}
          onRefresh={() => {}}
          onOpenJournal={() => {}}
        />
      </>,
    );
    expect(root.querySelector('.tachyon-adblock-card')).not.toBeNull();
    expect(root.querySelector('.tachyon-adblock-badge')).not.toBeNull();
    expect(root.querySelector('.tachyon-adblock-empty')?.textContent).toContain(
      'Чисто — блокировок за выбранный период нет',
    );

    const prioSection = {
      id: 'sec_w1',
      name: 'Prio W1',
      label: 'Prio W1',
      category: 'proxy' as const,
      engineLabel: 'VLESS',
      engineBadges: [],
      protocolBadge: 'VLESS',
      extraCount: 0,
      transportBadges: [],
      protocolSummary: 'VLESS',
      subtitle: '',
      col2Label: 'Server',
      col2Value: 'DE-1',
      col3Label: 'Selector',
      strategyType: 'priority' as const,
      strategyLabel: 'Priority',
      activeTag: 'de-1',
      activeNodeLabel: 'DE-1',
      download: 0,
      upload: 0,
      connections: 0,
      latencyMs: 35,
      hidden: false,
      hideTrafficAndConns: false,
      members: [{ tag: 'de-1', label: 'DE-1', protocol: 'VLESS', latencyMs: 35, active: true }],
      subscriptionMeta: [],
      subscriptionSourceCount: 0,
      autoGroups: [
        {
          groupTag: 'bal-w1',
          displayName: 'W1 Priority',
          kind: 'priority' as const,
          outbounds: ['de-1'],
          activeTag: 'de-1',
          selectionMode: 'auto' as const,
          testingUrls: [],
          activeCheckInterval: '15s',
          checkTimeout: '8s',
          recoveryCheckInterval: '60s',
          pickFastest: true,
          switchToFasterSamePriority: true,
          fastestCheckInterval: '45s',
          interruptExistConnections: true,
          levels: [],
        },
      ],
      conditionRefs: [],
      conditionSummaries: [],
      directRuleGroups: [],
      balancerSummaries: [],
      serverDomainRules: [],
      sectionOrderIndex: 0,
    };
    act(() => {
      openPriorityDetailsModal(
        prioSection,
        vi.fn(async () => {}),
        vi.fn(async () => 35),
        prioSection.autoGroups[0],
      );
    });
    const modal = root.querySelector('[data-modal-id="priority-details"]') as HTMLElement;
    expect(modal.querySelector('.tachyon_dashboard-page__urltest-details')).not.toBeNull();
    expect(modal.textContent).toContain('Таймаут недоступности');
    expect(modal.textContent).toContain('8s');
    expect(modal.textContent).toContain('Интервал проверки высших уровней');
    expect(modal.textContent).toContain('Выбирать самый быстрый узел');
    expect(modal.textContent).toContain('Автовыбор самого быстрого узла уровня');
    expect(modal.textContent).toContain('Интервал поиска более быстрого сервера');
    expect(modal.textContent).toContain('45s');
    expect(modal.textContent).toContain('Прерывать соединения');
    closeAllModals();
  });

  it('Wave 11: renders exact beta.8 widget viewModes, Private MAC popover, and SectionAccordion direct edit action', () => {
    const sumRoot = mount(
      <RoutingSummaryCard
        isRunning
        isLiteMode={false}
        mode="rule"
        modeList={['rule']}
        profilesOverview={null}
        connectionsCount={4}
        activeSectionsCount={2}
        activeClientsCount={1}
        cpuLoadPercent={12}
        cpuTempC={52}
        exitCountry={null}
        exitCountryLoading={false}
        privacyMode={false}
        viewMode="cockpit_hud"
        onRefreshExitCountry={() => {}}
        onChangeMode={() => {}}
        onActivateProfile={() => {}}
        onToggleLiteMode={() => {}}
      />,
    );
    expect(sumRoot.querySelector('.tachyon-system-hud-card')).not.toBeNull();
    expect(sumRoot.textContent).toContain('Приборная панель ядра (HUD)');
    expect(sumRoot.textContent).toContain('ЯДРО АКТИВНО');
    expect(sumRoot.querySelector('.tachyon-system-hud-cell.is-accent-1')).not.toBeNull();

    const srvInfo = {
      tachyonRunning: true,
      liteMode: false,
      cpuLoadPercent: 18,
      cpuTempC: 48,
      tachyon: { running: true, pid: 100, memoryMb: '24' },
      tachyonCore: { running: true, pid: 101, memoryMb: '40' },
      dnsmasq: null,
    };
    const srvRoot = mount(<ServicesBar info={srvInfo} viewMode="resource_bars" />);
    expect(srvRoot.querySelector('.tachyon-router-services-resource-wrap')).not.toBeNull();
    expect(srvRoot.querySelector('.tachyon-router-service-res-card')).not.toBeNull();

    const chartRoot = mount(<TrafficChart enabled={false} viewMode="dual_telemetry" />);
    expect(chartRoot.querySelector('.tachyon-traffic-chart-card--dual-telemetry')).not.toBeNull();
    expect(chartRoot.textContent).toContain('ПРИЁМ (RX)');
    expect(chartRoot.textContent).toContain('ОТДАЧА (TX)');

    const cliRoot = mount(
      <ActiveClientsDrawer
        clients={[{ ip: '192.168.1.9', name: 'AA:BB:CC:DD:EE:FF', count: 2, download: 1024, upload: 512 }]}
        topDomains={[{ domain: 'example.com', count: 2, traffic: 1536 }]}
        viewMode="domains_focus"
        onOpenClients={() => {}}
      />,
    );
    expect(cliRoot.querySelector('.tachyon-clients-container--domains-focus')).not.toBeNull();
    expect(cliRoot.querySelector('.tachyon_proto-popover--mac')).not.toBeNull();

    const onEditSection = vi.fn();
    const onOpenRoutes = vi.fn();
    const onOpenInModal = vi.fn();
    const accRoot = mount(
      <SectionAccordion
        section={{
          id: 'sec_main',
          name: 'main',
          label: 'Main',
          category: 'proxy',
          subtitle: '',
          col2Label: '',
          col2Value: '',
          col3Label: '',
          strategyType: 'manual',
          strategyLabel: 'Manual',
          activeTag: 'n1',
          activeNodeLabel: 'Node 1',
          latencyMs: 30,
          download: 0,
          upload: 0,
          connections: 0,
          hidden: false,
          hideTrafficAndConns: false,
          subscriptionSourceCount: 0,
          subscriptionMeta: [],
          members: [{ tag: 'n1', label: 'Node 1', protocol: 'VLESS', latencyMs: 30, active: true, hidden: false }],
          autoGroups: [],
          conditionRefs: [],
          conditionSummaries: [],
          directRuleGroups: [],
          balancerSummaries: [],
          serverDomainRules: [],
          sectionOrderIndex: 0,
        }}
        onSelectNode={() => {}}
        onTestSectionLatency={() => {}}
        onTestNodeLatency={() => {}}
        onRefreshSubs={() => {}}
        onCopyNodeLink={() => {}}
        onPinSites={() => {}}
        onProbeExitCountry={() => {}}
        onOpenAutoGroupDetails={() => {}}
        onOpenInModal={onOpenInModal}
        onEditSection={onEditSection}
        onOpenRoutes={onOpenRoutes}
      />,
    );
    act(() => {
      (accRoot.querySelector('[data-configure-section="sec_main"]') as HTMLButtonElement).click();
    });
    expect(onEditSection).toHaveBeenCalledTimes(1);
    expect(onOpenRoutes).not.toHaveBeenCalled();
    expect(
      accRoot.querySelector('[data-open-section-inspector="sec_main"]')?.className,
    ).toContain('tachyon-sec-accordion__action-btn--sm');
    expect(
      accRoot.querySelector('[data-nodes-view-btn="tiles"] svg'),
    ).not.toBeNull();
  });

  it('beta.8 parity fixes: NodeDetailsModal telemetry/prefix/idle/scope, InboundClients, PolicyReorder, Customize, SectionInspector title sync & PinSites', async () => {
    const {
      openInboundClientsModal,
      openPolicyReorderConflictModal,
      openUrlTestDetailsModal,
    } = await import('./DashboardModals');
    const { openDashboardCustomizeModal, openSectionIconPickerModal } = await import('./DashboardCustomizeModal');
    const { openSectionInspectorModal } = await import('./SectionInspectorModal');
    const { openPinSitesToServerModal } = await import('./PinSitesModal');

    mount(
      <>
        <ModalHost />
        <ToastHost />
      </>,
    );

    const onReturn = vi.fn();
    const urltestSec = {
      id: 'sec_ut',
      name: 'ut',
      label: 'Media UT',
      category: 'proxy' as const,
      engineLabel: 'VLESS',
      engineBadges: [],
      protocolBadge: 'VLESS',
      extraCount: 0,
      transportBadges: [],
      protocolSummary: 'VLESS',
      subtitle: '',
      col2Label: 'Server',
      col2Value: 'DE-1',
      col3Label: 'Selector',
      strategyType: 'urltest' as const,
      strategyLabel: 'URLTest',
      activeTag: 'de-1',
      activeNodeLabel: 'DE-1',
      download: 0,
      upload: 0,
      connections: 0,
      latencyMs: 30,
      hidden: false,
      hideTrafficAndConns: false,
      members: [
        { tag: 'de-1', label: 'DE-1', protocol: 'VLESS', latencyMs: 30, active: true, prefix: 'EU' },
      ],
      subscriptionMeta: [],
      subscriptionSourceCount: 0,
      autoGroups: [
        {
          groupTag: 'bal-ut',
          displayName: 'Auto UT',
          kind: 'urltest' as const,
          outbounds: ['de-1'],
          activeTag: 'de-1',
          selectionMode: 'auto' as const,
          testingUrls: [],
          interval: '5m',
          activeCheckInterval: '30s',
          idleTimeout: '15m',
          tolerance: 80,
          levels: [],
          telemetry: {
            'de-1': {
              active_conns: 4,
              throughput_kib_s: 512,
              transferred_kib: 2048,
            } as unknown as NonNullable<import('./helpers').AutoGroupInfo['telemetry']>[string],
          },
        },
      ],
      conditionRefs: [],
      conditionSummaries: [],
      directRuleGroups: [],
      balancerSummaries: [],
      serverDomainRules: [],
      sectionOrderIndex: 0,
    };

    act(() => {
      openUrlTestDetailsModal(
        urltestSec,
        vi.fn(async () => {}),
        vi.fn(async () => 30),
        urltestSec.autoGroups[0],
        onReturn,
      );
    });
    const utModal = document.querySelector('[data-modal-id="urltest-details"]') as HTMLElement;
    expect(utModal.textContent).toContain('Таймаут простоя');
    expect(utModal.textContent).toContain('15m');
    expect(utModal.textContent).toContain('активный узел');
    expect(utModal.textContent).toContain('4 соед.');
    expect(utModal.textContent).toContain('512 KiB/s');
    expect(utModal.textContent).toContain('2.0 MiB');

    const pfxBadge = utModal.querySelector('[data-node-prefix-badge="EU"]') as HTMLButtonElement;
    expect(pfxBadge).not.toBeNull();
    act(() => pfxBadge.click());
    const pfxModal = document.querySelector('[data-modal-id="prefix-color-picker"]') as HTMLElement;
    expect(pfxModal).not.toBeNull();
    act(() => {
      (Array.from(pfxModal.querySelectorAll('button')).find((b) => b.textContent?.includes('Сохранить')) as HTMLButtonElement).click();
    });
    expect(document.querySelector('[data-modal-id="prefix-color-picker"]')).toBeNull();

    const closeUtBtn = Array.from(utModal.querySelectorAll('button')).find((b) => b.textContent === 'Закрыть') as HTMLButtonElement;
    act(() => closeUtBtn.click());
    expect(onReturn).toHaveBeenCalledTimes(1);

    // InboundClientsModal: protocolFull + security, 2 targets, port tooltip
    act(() => {
      openInboundClientsModal(
        {
          id: 'srv1',
          label: 'Home VLESS',
          country: 'NL',
          enabled: true,
          protocol: 'vless',
          protocolShort: 'VLESS',
          security: 'reality',
          transport: 'TCP',
          port: '443',
          publicPort: '',
          behindReverseProxy: false,
          stats: {
            activeConns: 2,
            activeClientsCount: 1,
            download: 100,
            upload: 50,
            downSpeed: 0,
            upSpeed: 0,
            clients: [
              {
                ip: '10.0.0.2',
                name: 'Phone',
                activeConns: 2,
                download: 100,
                upload: 50,
                targets: ['a.com', 'b.com', 'c.com'],
                chain: 'proxy',
                isOnline: true,
                lastSeenAt: 1,
              },
            ],
          },
        },
        true,
      );
    });
    const inbModal = document.querySelector('[data-modal-id="dashboard-inbound-clients"]') as HTMLElement;
    expect(inbModal.getAttribute('aria-label')).toContain('VLESS • reality');
    expect(inbModal.textContent).toContain('a.com, b.com');
    expect(inbModal.textContent).not.toContain('c.com');
    expect(inbModal.querySelector('[data-inbound-port-badge="443"]')?.getAttribute('title')).toContain('прослушивается');
    act(() => closeAllModals());

    // PolicyReorderConflictModal: structured warnings + undetermined regression
    act(() => {
      openPolicyReorderConflictModal(
        [{ code: 'W01', message: 'Shadow warning' }],
        [{ target: 'x.com', before_section: 'a', before_outbound: 'p', after_section: 'b', after_outbound: 'reject', undetermined: true, reason: 'order' }],
        () => {},
      );
    });
    const prModal = document.querySelector('[data-modal-id="policy-reorder-confirm"]') as HTMLElement;
    expect(prModal.textContent).toContain('[W01]');
    expect(prModal.textContent).toContain('Shadow warning');
    expect(prModal.textContent).toContain('Undetermined');
    act(() => closeAllModals());

    // DashboardCustomizeModal + Section 3
    act(() => openDashboardCustomizeModal());
    const custModal = document.querySelector('[data-modal-id="dashboard-customize"]') as HTMLElement;
    expect(custModal.getAttribute('aria-label')).toContain('Настройка виджетов и пресетов дашборда');
    expect(custModal.querySelector('[data-dashboard-section-types]')).not.toBeNull();
    act(() => closeAllModals());

    // SectionIconPickerModal: Auto (by rules) preserves prefixText + new presets
    act(() => openSectionIconPickerModal({ id: 'sec_ut', label: 'Media UT' }));
    const iconModal = document.querySelector('[data-modal-id="section-icon-picker"]') as HTMLElement;
    expect(iconModal.textContent).toContain('Claude');
    expect(iconModal.textContent).toContain('Roblox');
    const pfxInput = iconModal.querySelector('[data-icon-prefix-text]') as HTMLInputElement;
    act(() => {
      pfxInput.value = 'AI';
      pfxInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => (iconModal.querySelector('[data-auto-rules-icon]') as HTMLButtonElement).click());
    expect(pfxInput.value).toBe('AI');
    act(() => closeAllModals());

    // SectionInspectorModal title sync
    const sec2 = { ...urltestSec, id: 'sec_2', label: 'Gaming' };
    act(() => {
      openSectionInspectorModal({
        initialSectionId: 'sec_ut',
        sections: [urltestSec, sec2],
        onSelectNode: () => {},
        onTestSectionLatency: () => {},
        onTestNodeLatency: () => {},
        onRefreshSubs: () => {},
        onCopyNodeLink: () => {},
        onPinSites: () => {},
        onProbeExitCountry: () => {},
        onOpenAutoGroupDetails: () => {},
        onOpenRoutes: () => {},
      });
    });
    const inspModal = document.querySelector('[data-modal-id="section-inspector"]') as HTMLElement;
    expect(inspModal.getAttribute('aria-label')).toBe('Media UT');
    const sec2Pill = Array.from(inspModal.querySelectorAll('.tachyon-sec-modal__switch-pill')).find((b) =>
      b.textContent?.includes('Gaming'),
    ) as HTMLButtonElement;
    act(() => sec2Pill.click());
    expect(document.querySelector('[data-modal-id="section-inspector"]')?.getAttribute('aria-label')).toBe('Gaming');
    act(() => closeAllModals());

    // PinSitesModal hides Clear when existingDomains.length === 0
    act(() => {
      openPinSitesToServerModal(urltestSec, urltestSec.members[0]);
    });
    const pinEmpty = document.querySelector('[data-modal-id="pin-sites-modal"]') as HTMLElement;
    expect(Array.from(pinEmpty.querySelectorAll('button')).some((b) => b.textContent === 'Очистить')).toBe(false);
    act(() => closeAllModals());
  });

  it('Bug Report #1 & Dashboard parity TDD: partial section_cache, merged subs, wildcard/balancer/section refs, fallback subscriptionMeta, store_generation auto-refresh, lazy DashboardModals, service section click & tab label, RoutingSummaryCard no slice', async () => {
    const { RoutingSectionsCard } = await import('./RoutingSectionsCard');

    // 1. helpers.ts: partial section_cache does not hide other cached_nodes, expands merged_subscription_ids,
    // wildcard source_refs '*', balancer_refs, section_refs (with cycle guard), and synthesizes fallback subscriptionMeta.
    const complexStore = {
      settings: {},
      sections: [
        {
          id: 'sec_main',
          name: 'Main',
          label: 'Main',
          enabled: true,
          connection_type: 'proxy',
          outbound_source_refs: ['src_merged'],
          outbound_group_ref: 'grp_wildcard',
          balancer_refs: ['bal_refs'],
          section_refs: ['sec_ref_a'],
        },
        {
          id: 'sec_ref_a',
          name: 'RefA',
          label: 'RefA',
          enabled: true,
          connection_type: 'proxy',
          outbound_source_refs: ['src_from_sec'],
          section_refs: ['sec_main'], // cycle back to sec_main
        },
        {
          id: 'sec_direct',
          name: 'Direct',
          label: 'Direct',
          enabled: true,
          connection_type: 'direct',
        },
        {
          id: 'sec_desync_only',
          name: 'Desync',
          label: 'Desync',
          enabled: true,
          connection_type: 'desync',
          desync_preset: 'auto',
          outbounds: [{ tag: 'desync-tag', protocol: 'desync', label: 'Desync' }],
        },
      ],
      outbound_sources: [
        {
          id: 'src_merged',
          enabled: true,
          name: 'Merged Sub',
          source_type: 'merged_subscription',
          merged_subscription_ids: ['src_sub_partial', 'src_sub_child'],
        },
        {
          id: 'src_sub_partial',
          enabled: true,
          name: 'Partial Sub',
          sub_profile_title: 'Provider Alpha',
          source_type: 'subscription',
          updated_unix: 1700000100,
          sub_expire_unix: 1800000000,
          sub_traffic_used: 512,
          sub_traffic_total: 2048,
          sub_web_page_url: 'https://alpha.example',
          sub_support_url: 'https://t.me/alpha',
          sub_announce: 'Maintenance notice',
          sub_last_error: 'Timeout once',
          cached_nodes: [
            { tag: 'alpha-1', protocol: 'vless', name: 'Alpha 1' },
            { tag: 'alpha-2', protocol: 'vless', name: 'Alpha 2' },
          ],
        },
        {
          id: 'src_sub_child',
          enabled: true,
          name: 'Child Sub',
          source_type: 'subscription',
          cached_nodes: [{ tag: 'child-1', protocol: 'trojan', name: 'Child 1' }],
        },
        {
          id: 'src_wild',
          enabled: true,
          name: 'Wildcard Proxy',
          source_type: 'proxy_links',
          cached_nodes: [{ tag: 'wild-1', protocol: 'vless', name: 'Wild 1' }],
        },
        {
          id: 'src_desync_skip',
          enabled: true,
          name: 'Desync Src',
          source_type: 'desync',
          cached_nodes: [{ tag: 'should-not-appear-via-wildcard', protocol: 'desync' }],
        },
        {
          id: 'src_disabled',
          enabled: false,
          name: 'Disabled Src',
          source_type: 'subscription',
          cached_nodes: [{ tag: 'disabled-1', protocol: 'vless' }],
        },
        {
          id: 'src_bal',
          enabled: true,
          name: 'Bal Src',
          source_type: 'proxy_links',
          cached_nodes: [{ tag: 'bal-node-1', protocol: 'hy2', name: 'Bal 1' }],
        },
        {
          id: 'src_from_sec',
          enabled: true,
          name: 'Sec Ref Src',
          source_type: 'proxy_links',
          cached_nodes: [{ tag: 'secref-1', protocol: 'tuic', name: 'SecRef 1' }],
        },
      ],
      outbound_groups: [
        { id: 'grp_wildcard', enabled: true, name: 'Wildcard', source_refs: ['*'] },
        { id: 'grp_from_bal', enabled: true, name: 'FromBal', source_refs: ['src_bal'] },
      ],
      balancers: [
        {
          id: 'bal_refs',
          enabled: true,
          name: 'BalRefs',
          balancer_type: 'urltest',
          source_refs: ['src_bal'],
          outbound_group_refs: ['grp_from_bal'],
        },
      ],
      conditions: [],
    };

    // Cold/partial runtimeState: only alpha-1 is in outboundMetadata.source_ids, and subscriptionMetadata is empty!
    const partialRuntime = {
      ok: true,
      priority: {},
      errors: {},
      section_cache: {
        sec_main: {
          outboundMetadata: {
            names: { 'alpha-1': 'Alpha 1' },
            source_ids: { 'alpha-1': 'src_sub_partial' },
          },
        },
      },
    };

    const built = buildDashboardSections(
      complexStore,
      partialRuntime,
      parseConnectionsSnapshot(null, complexStore, {}),
      new Map(),
      new Map(),
      {},
      [],
    );
    const mainSec = built.find((s) => s.id === 'sec_main')!;
    const tags = mainSec.members.map((m) => m.tag);
    expect(tags).toEqual(
      expect.arrayContaining(['alpha-1', 'alpha-2', 'child-1', 'wild-1', 'bal-node-1', 'secref-1']),
    );
    expect(tags).not.toContain('should-not-appear-via-wildcard');
    expect(tags).not.toContain('disabled-1');

    // Fallback subscriptionMeta synthesized from store.outbound_sources
    const alphaMeta = mainSec.subscriptionMeta.find((sm) => sm.sourceId === 'src_sub_partial');
    expect(alphaMeta).toBeDefined();
    expect(alphaMeta?.title).toBe('Provider Alpha');
    expect(alphaMeta?.nodeCount).toBe(2);
    expect(alphaMeta?.traffic.used).toBe(512);
    expect(alphaMeta?.traffic.total).toBe(2048);
    expect(alphaMeta?.webPageUrl).toBe('https://alpha.example');
    expect(alphaMeta?.supportUrl).toBe('https://t.me/alpha');
    expect(alphaMeta?.announce).toBe('Maintenance notice');
    expect(alphaMeta?.guardReason).toBe('Timeout once');
    expect(mainSec.members.find((m) => m.tag === 'alpha-2')?.sourceKey).toBe(alphaMeta?.sourceKey);

    // 2. DashboardView: store_generation advance reloads store + sectionState, and no duplicate bottom customize button
    setupRealBackendMocks();
    const storeGetSpy = vi.spyOn(endpoints.store, 'get').mockResolvedValue({
      ...appStore.getState().store!,
      outbound_sources: [
        {
          id: 'src_eu',
          enabled: true,
          name: 'EU Sub',
          source_type: 'subscription',
          cached_nodes: [
            { tag: 'node-de-1', protocol: 'vless', name: 'DE-1' },
            { tag: 'node-nl-1', protocol: 'vless', name: 'NL-1' },
            { tag: 'node-sg-new', protocol: 'vless', name: 'SG-NEW' },
          ],
        },
      ],
    });
    const rtSpy = vi.spyOn(endpoints.runtime, 'sectionState');
    vi.spyOn(endpoints.monitoring, 'telemetry').mockResolvedValue({
      system: { cpu_temp_c: 50, inbound_mode: 'ebpf' },
      live: { core_running: true, store_generation: 7 },
    });

    const dashRoot = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises(10);
    expect(storeGetSpy).toHaveBeenCalledTimes(1);
    expect(rtSpy).toHaveBeenCalled();
    expect(dashRoot.querySelector('[data-dashboard-customize-trigger]')).toBeNull();

    // 3. Test all sections only tests proxy sections with members > 0 (not dpi/desync or empty proxy)
    const testAllSpy = vi.fn();
    const dpiSec = built.find((s) => s.id === 'sec_desync_only')!;
    const emptyProxy = { ...mainSec, id: 'sec_empty', members: [] };
    const cardOnlyNonProxy = mount(
      <RoutingSectionsCard
        sections={[dpiSec, emptyProxy]}
        typeFilter={{ ...DEFAULT_SECTION_TYPE_FILTER, direct: true }}
        showHidden={false}
        testingAll={false}
        onOpenSectionTypes={vi.fn()}
        onToggleShowHidden={vi.fn()}
        onTestAll={testAllSpy}
        onOpenStrategyModal={vi.fn()}
        onTestSectionLatency={vi.fn()}
        onOpenRoutes={vi.fn()}
      />,
    );
    expect(cardOnlyNonProxy.querySelector('#dashboard-test-all-sections-button')).toBeNull();

    // 4. Clicking service section row or latency button calls onToggleExpand rather than onOpenRoutes
    const directSec = built.find((s) => s.id === 'sec_direct')!;
    const onToggleExpand = vi.fn();
    const onOpenRoutes = vi.fn();
    const svcGridRoot = mount(
      <RoutingSectionsCard
        sections={[directSec]}
        typeFilter={{ ...DEFAULT_SECTION_TYPE_FILTER, direct: true }}
        showHidden={false}
        testingAll={false}
        viewMode="cards_grid"
        onToggleExpand={onToggleExpand}
        onOpenSectionTypes={vi.fn()}
        onToggleShowHidden={vi.fn()}
        onTestAll={vi.fn()}
        onOpenStrategyModal={vi.fn()}
        onTestSectionLatency={vi.fn()}
        onOpenRoutes={onOpenRoutes}
      />,
    );
    // Hides .tachyon-section-card__foot when hideTrafficAndConns is true
    expect(svcGridRoot.querySelector('.tachyon-section-card__foot')).toBeNull();
    act(() => {
      (svcGridRoot.querySelector('[data-row-metric="latency"]') as HTMLButtonElement).click();
    });
    expect(onToggleExpand).toHaveBeenCalledWith('sec_direct');
    expect(onOpenRoutes).not.toHaveBeenCalled();

    // 5. SectionAccordion first tab is 'Статус секции' when section.category !== 'proxy'
    const svcAccRoot = mount(
      <SectionAccordion
        section={directSec}
        onSelectNode={vi.fn()}
        onTestSectionLatency={vi.fn()}
        onTestNodeLatency={vi.fn()}
        onRefreshSubs={vi.fn()}
        onCopyNodeLink={vi.fn()}
        onPinSites={vi.fn()}
        onProbeExitCountry={vi.fn()}
        onOpenAutoGroupDetails={vi.fn()}
        onOpenRoutes={vi.fn()}
      />,
    );
    expect(svcAccRoot.querySelector('[data-accordion-tab="nodes"]')?.textContent).toBe('Статус секции');

    // 6. RoutingSummaryCard renders all 10 items (including Platform when cpuText & platformBadge exist)
    const sumRoot = mount(
      <RoutingSummaryCard
        isRunning={true}
        isLiteMode={false}
        mode="rule"
        modeList={['rule', 'global', 'direct']}
        profilesOverview={null}
        connectionsCount={5}
        activeSectionsCount={2}
        activeClientsCount={1}
        cpuLoadPercent={25}
        cpuTempC={52}
        settings={{ proxy_mode: 'tproxy', ipv6_mode: 'auto' }}
        system={{ platform: 'aarch64-openwrt' }}
        exitCountry={{ ok: true, country_code: 'DE', ip: '1.2.3.4' }}
        exitCountryLoading={false}
        privacyMode={false}
        viewMode="card"
        onRefreshExitCountry={vi.fn()}
        onChangeMode={vi.fn()}
        onActivateProfile={vi.fn()}
        onToggleLiteMode={vi.fn()}
      />,
    );
    expect(sumRoot.querySelectorAll('.tachyon-summary-row').length).toBe(10);
    expect(sumRoot.textContent).toContain('aarch64-openwrt');
  });

  it('classifies sections strictly by connection_type/action rather than id substrings or stale desync_preset', () => {
    const emptyParsed = parseConnectionsSnapshot(null);
    const sections = buildDashboardSections(
      {
        sections: [
          {
            id: 'ir_blocked',
            label: 'IR-BLOCKED',
            enabled: true,
            action: 'connection',
            connection_type: 'proxy',
          },
          {
            id: 'dns_service',
            label: 'DNS-SERVICE',
            enabled: true,
            action: 'connection',
            connection_type: 'proxy',
          },
          {
            id: 'bypass',
            label: 'Bypass ID Proxy',
            enabled: true,
            action: 'connection',
            connection_type: 'proxy',
          },
          {
            id: 'stale_desync_proxy',
            label: 'Stale Desync Proxy',
            enabled: true,
            action: 'connection',
            connection_type: 'proxy',
            desync_preset: 'custom_cli',
          },
          {
            id: 'real_block',
            label: 'SECURITY',
            enabled: true,
            action: 'block',
            connection_type: 'block',
          },
          {
            id: 'real_direct',
            label: 'DIRECT',
            enabled: true,
            action: 'bypass',
            connection_type: 'direct',
          },
          {
            id: 'real_dns',
            label: 'DNS',
            enabled: true,
            action: 'dns',
            connection_type: 'dns',
          },
          {
            id: 'real_hosts',
            label: 'HOSTS',
            enabled: true,
            action: 'hosts',
            connection_type: 'hosts',
          },
          {
            id: 'real_desync',
            label: 'YouTube',
            enabled: true,
            action: 'connection',
            connection_type: 'desync',
            desync_preset: 'custom_cli',
          },
          {
            id: 'legacy_preset_only',
            label: 'Legacy Desync',
            enabled: true,
            desync_preset: 'custom_cli',
          },
        ],
      },
      null,
      emptyParsed,
      new Map(),
      new Map(),
    );

    const byId = new Map(sections.map((s) => [s.id, s.category]));
    expect(byId.get('ir_blocked')).toBe('proxy');
    expect(byId.get('dns_service')).toBe('proxy');
    expect(byId.get('bypass')).toBe('proxy');
    expect(byId.get('stale_desync_proxy')).toBe('proxy');
    expect(byId.get('real_block')).toBe('block');
    expect(byId.get('real_direct')).toBe('direct');
    expect(byId.get('real_dns')).toBe('dns');
    expect(byId.get('real_hosts')).toBe('dns');
    expect(byId.get('real_desync')).toBe('dpi');
    expect(byId.get('legacy_preset_only')).toBe('dpi');

    const visibleByDefault = sections
      .filter((s) => DEFAULT_SECTION_TYPE_FILTER[s.category])
      .map((s) => s.id);
    expect(visibleByDefault).toContain('ir_blocked');
    expect(visibleByDefault).toContain('dns_service');
    expect(visibleByDefault).toContain('bypass');
    expect(visibleByDefault).toContain('stale_desync_proxy');
    expect(visibleByDefault).toContain('real_desync');
    expect(visibleByDefault).not.toContain('real_block');
    expect(visibleByDefault).not.toContain('real_direct');
    expect(visibleByDefault).not.toContain('real_dns');
    expect(visibleByDefault).not.toContain('real_hosts');
  });

  it('does not duplicate collision-renamed section_cache nodes with raw cached_nodes tags', () => {
    const emptyParsed = parseConnectionsSnapshot(null, null, null);
    const store = {
      sections: [
        {
          id: 'Ai_2',
          label: 'Ai_Warf',
          enabled: true,
          action: 'connection',
          connection_type: 'proxy',
          outbound_source_refs: ['Ai'],
        },
      ],
      outbound_sources: [
        {
          id: 'Ai',
          name: 'Ai',
          enabled: true,
          source_type: 'proxy_links',
          cached_nodes: [
            { tag: 'ru_node03-R5S', protocol: 'vless' },
            { tag: 'ru_node01-R5S', protocol: 'vless' },
          ],
        },
      ],
    };
    const runtimeState = {
      section_cache: {
        Ai_2: {
          outboundMetadata: {
            names: {
              'ru_node03-R5S-2': 'ru_node03-R5S-2',
              'ru_node01-R5S-2': 'ru_node01-R5S-2',
            },
            protocols: {
              'ru_node03-R5S-2': 'vless',
              'ru_node01-R5S-2': 'vless',
            },
          },
        },
      },
    };
    const withRuntime = buildDashboardSections(store, runtimeState, emptyParsed, new Map(), new Map());
    expect(withRuntime).toHaveLength(1);
    expect(withRuntime[0].members.map((m) => m.tag).sort()).toEqual([
      'ru_node01-R5S-2',
      'ru_node03-R5S-2',
    ]);

    const withoutRuntime = buildDashboardSections(store, null, emptyParsed, new Map(), new Map());
    expect(withoutRuntime).toHaveLength(1);
    expect(withoutRuntime[0].members.map((m) => m.tag).sort()).toEqual([
      'ru_node01-R5S',
      'ru_node03-R5S',
    ]);
  });

  it('does not duplicate multi-word prefixed or renamed nodes when matching metaNames', () => {
    const emptyParsed = parseConnectionsSnapshot(null, null, null);
    const store = {
      sections: [
        {
          id: 'YT',
          label: 'YouTube',
          enabled: true,
          action: 'connection',
          connection_type: 'proxy',
          outbound_source_refs: ['src_eu'],
        },
      ],
      outbound_sources: [
        {
          id: 'src_eu',
          name: 'EU',
          enabled: true,
          source_type: 'proxy_links',
          cached_nodes: [
            { tag: '🇩🇪 Germany', protocol: 'vless' },
            { tag: 'Netherlands Fast', protocol: 'vless' },
          ],
        },
      ],
    };
    const runtimeState = {
      section_cache: {
        YT: {
          outboundMetadata: {
            names: {
              '[YT] 🇩🇪 Germany-2': '[YT] 🇩🇪 Germany-2',
              'nl-renamed': 'Netherlands Fast',
            },
            protocols: {
              '[YT] 🇩🇪 Germany-2': 'vless',
              'nl-renamed': 'vless',
            },
          },
        },
      },
    };
    const secs = buildDashboardSections(store, runtimeState, emptyParsed, new Map(), new Map());
    expect(secs).toHaveLength(1);
    expect(secs[0].members.map((m) => m.tag).sort()).toEqual([
      '[YT] 🇩🇪 Germany-2',
      'nl-renamed',
    ]);
  });

  it('shows count of sections hidden by default section type filter on Section Types button', async () => {
    const { RoutingSectionsCard } = await import('./RoutingSectionsCard');
    const emptyParsed = parseConnectionsSnapshot(null, null, null);
    const secs = buildDashboardSections(
      {
        sections: [
          { id: 'main', label: 'Main', enabled: true, action: 'connection', connection_type: 'proxy' },
          { id: 'bypass', label: 'Bypass', enabled: true, action: 'bypass', connection_type: 'direct' },
        ],
      },
      null,
      emptyParsed,
      new Map(),
      new Map(),
    );
    const root = mount(
      <RoutingSectionsCard
        sections={secs}
        typeFilter={DEFAULT_SECTION_TYPE_FILTER}
        showHidden={false}
        testingAll={false}
        latencyFetchingId={null}
        onOpenSectionTypes={() => {}}
        onToggleShowHidden={() => {}}
        onTestAll={() => {}}
        onOpenStrategyModal={() => {}}
        onTestSectionLatency={() => {}}
        onTestNodeLatency={() => {}}
        onSelectNode={() => {}}
        onRefreshSubs={() => {}}
        onCopyNodeLink={() => {}}
        onPinSites={() => {}}
        onProbeExitCountry={() => {}}
        onOpenRoutes={() => {}}
      />,
    );
    const btn = root.querySelector('#dashboard-section-types-filter-button') as HTMLButtonElement;
    expect(btn).not.toBeNull();
    expect(btn.textContent).toContain('(1)');
  });

  it('sorts section members by ascending latency when sort_by_latency is enabled', async () => {
    const emptyParsed = parseConnectionsSnapshot(null, null, null);
    const makeStore = (sortByLatency: boolean) => ({
      sections: [
        {
          id: 'Main',
          label: 'Main',
          enabled: true,
          action: 'connection',
          connection_type: 'proxy',
          sort_by_latency: sortByLatency,
          outbound_source_refs: ['src_1'],
        },
      ],
      outbound_sources: [
        {
          id: 'src_1',
          name: 'Sub 1',
          enabled: true,
          source_type: 'proxy_links',
          cached_nodes: [
            { tag: 'n-slow', protocol: 'vless', name: 'Slow' },
            { tag: 'n-err', protocol: 'vless', name: 'Err' },
            { tag: 'n-fast', protocol: 'vless', name: 'Fast' },
            { tag: 'n-none', protocol: 'vless', name: 'None' },
            { tag: 'n-mid', protocol: 'vless', name: 'Mid' },
          ],
        },
      ],
    });
    const latencies = new Map<string, number>([
      ['n-slow', 120],
      ['n-err', -1],
      ['n-fast', 49],
      ['n-none', 0],
      ['n-mid', 78],
    ]);

    const unsorted = buildDashboardSections(makeStore(false), null, emptyParsed, latencies, new Map());
    expect(unsorted[0].members.map((m) => m.tag)).toEqual([
      'n-slow',
      'n-err',
      'n-fast',
      'n-none',
      'n-mid',
    ]);

    const sorted = buildDashboardSections(makeStore(true), null, emptyParsed, latencies, new Map());
    expect(sorted[0].members.map((m) => m.tag)).toEqual([
      'n-fast',
      'n-mid',
      'n-slow',
      'n-err',
      'n-none',
    ]);

    localStorage.setItem(NODES_VIEW_STORAGE_KEY, 'table');
    const root = mount(
      <SectionAccordion
        section={sorted[0]}
        onSelectNode={() => {}}
        onTestSectionLatency={() => {}}
        onTestNodeLatency={() => {}}
        onRefreshSubs={() => {}}
        onCopyNodeLink={() => {}}
        onPinSites={() => {}}
        onProbeExitCountry={() => {}}
        onOpenAutoGroupDetails={() => {}}
        onOpenRoutes={() => {}}
      />,
    );
    const rows = Array.from(root.querySelectorAll('.tachyon-dashboard-nodes-table tbody tr'));
    expect(rows.map((r) => r.getAttribute('data-outbound-tag'))).toEqual([
      'n-fast',
      'n-mid',
      'n-slow',
      'n-err',
      'n-none',
    ]);
    localStorage.removeItem(NODES_VIEW_STORAGE_KEY);
  });

  it('respects authoritative filtered section_cache, scopes URLTest modal to group.outbounds, persists collapsed subscriptions, and probes primary proxy exit country', async () => {
    // 1. Authoritative section_cache (with `section` key) must NOT mix back filtered-out cached_nodes
    const filteredStore = {
      sections: [
        {
          id: 'Filtered',
          label: 'Filtered',
          enabled: true,
          action: 'connection',
          connection_type: 'proxy',
          outbound_source_refs: ['sub_big'],
        },
      ],
      outbound_sources: [
        {
          id: 'sub_big',
          name: 'Big Sub',
          enabled: true,
          source_type: 'subscription',
          cached_nodes: [
            { tag: 'n1', protocol: 'vless', name: 'N1' },
            { tag: 'n2', protocol: 'vless', name: 'N2' },
            { tag: 'n3', protocol: 'vless', name: 'N3' },
            { tag: 'n4', protocol: 'vless', name: 'N4' },
            { tag: 'n5', protocol: 'vless', name: 'N5' },
          ],
        },
      ],
    };
    const filteredRuntime = {
      section_cache: {
        Filtered: {
          section: 'Filtered',
          outboundMetadata: {
            names: { n1: 'N1', n2: 'N2' },
            protocols: { n1: 'vless', n2: 'vless' },
            sources: { n1: 'sub:1', n2: 'sub:1' },
          },
          urltestGroups: {
            'bal-Filtered-grp': {
              displayName: 'Filtered Auto',
              outbounds: ['n1', 'n2'],
            },
          },
          subscriptionMetadata: [
            { sourceId: 'sub_big', sourceIndex: 1, title: 'Big Sub', nodeCount: 2, totalCount: 5 },
          ],
        },
      },
    };
    const built = buildDashboardSections(
      filteredStore,
      filteredRuntime,
      parseConnectionsSnapshot(null, filteredStore, {}),
      new Map(),
      new Map(),
    );
    expect(built[0].members.map((m) => m.tag)).toEqual(['n1', 'n2']);

    // 2. NodeDetailsModal must scope rows to group.outbounds even if section.members is larger
    const { openUrlTestDetailsModal } = await import('./DashboardModals');
    const wideSection = {
      ...built[0],
      members: ['n1', 'n2', 'n3', 'n4'].map((t, i) => ({
        tag: t,
        label: t.toUpperCase(),
        protocol: 'VLESS',
        latencyMs: 30 + i * 10,
        level: i + 1,
        levelIndex: i,
        active: i === 0,
        sourceKey: 'sub:1',
      })),
    };
    const modalRoot = mount(<ModalHost />);
    act(() => {
      openUrlTestDetailsModal(
        wideSection,
        async () => {},
        async () => 40,
        wideSection.autoGroups[0],
      );
    });
    const modalRows = Array.from(modalRoot.querySelectorAll('tbody tr'));
    expect(modalRows.length).toBe(2);
    expect(modalRoot.textContent).toContain('N1');
    expect(modalRoot.textContent).toContain('N2');
    expect(modalRoot.textContent).not.toContain('N3');
    expect(modalRoot.textContent).not.toContain('N4');
    const { closeModal } = await import('../../store/modalStore');
    closeModal('urltest-details');

    // 3. Collapsed subscription persists in localStorage across remounts
    const collapseKey = 'tachyon_dash_sub_collapsed_Filtered';
    localStorage.removeItem(collapseKey);
    const acc1 = mount(
      <SectionAccordion
        section={built[0]}
        onSelectNode={() => {}}
        onTestSectionLatency={() => {}}
        onTestNodeLatency={() => {}}
        onRefreshSubs={() => {}}
        onCopyNodeLink={() => {}}
        onPinSites={() => {}}
        onProbeExitCountry={() => {}}
        onOpenAutoGroupDetails={() => {}}
        onOpenRoutes={() => {}}
      />,
    );
    const subHeader = acc1.querySelector('.tachyon_dashboard-page__subscription-meta--collapsible') as HTMLElement;
    expect(subHeader).not.toBeNull();
    act(() => subHeader.click());
    expect(JSON.parse(localStorage.getItem(collapseKey) || '[]')).toEqual(['sub:1']);
    const acc2 = mount(
      <SectionAccordion
        section={built[0]}
        onSelectNode={() => {}}
        onTestSectionLatency={() => {}}
        onTestNodeLatency={() => {}}
        onRefreshSubs={() => {}}
        onCopyNodeLink={() => {}}
        onPinSites={() => {}}
        onProbeExitCountry={() => {}}
        onOpenAutoGroupDetails={() => {}}
        onOpenRoutes={() => {}}
      />,
    );
    expect(
      acc2
        .querySelector('.tachyon_dashboard-page__subscription-meta--collapsible')
        ?.classList.contains('tachyon_dashboard-page__subscription-meta--collapsed'),
    ).toBe(true);
    localStorage.removeItem(collapseKey);
  });

  it('issue #920: extracts ISO codes after +/comma and expands collapsed subscription on country filter', async () => {
    expect(extractCountryFromLabel('kz_osnova (+KZ)')).toBe('KZ');
    expect(extractCountryFromLabel('main_cascade (+NL, +DE, +PL)')).toBe('NL');

    const collapseKey = 'tachyon_dash_sub_collapsed_Cascade';
    localStorage.setItem(collapseKey, JSON.stringify(['sub:1']));
    const section = buildDashboardSections(
      {
        sections: [
          {
            id: 'Cascade',
            label: 'Cascade',
            enabled: true,
            action: 'connection',
            connection_type: 'proxy',
            outbound_source_refs: ['sub1'],
          },
        ],
        outbound_sources: [
          { id: 'sub1', name: 'MainSub', source_type: 'subscription', enabled: true },
        ],
      },
      {
        section_cache: {
          Cascade: {
            section: 'Cascade',
            subscriptionMetadata: [{ sourceId: 'sub1', sourceIndex: 1, title: 'MainSub', nodeCount: 2 }],
            outboundMetadata: {
              names: { kz_node: 'kz_osnova (+KZ)', de_node: 'de_edge (+DE)' },
              protocols: { kz_node: 'vless', de_node: 'vless' },
              sources: { kz_node: 'sub:1', de_node: 'sub:1' },
            },
          },
        },
      },
      parseConnectionsSnapshot([], null, {}),
      new Map(),
      new Map(),
      {},
      [],
    )[0];

    const root = mount(
      <SectionAccordion
        section={section}
        onSelectNode={() => {}}
        onTestSectionLatency={() => {}}
        onTestNodeLatency={() => {}}
        onRefreshSubs={() => {}}
        onCopyNodeLink={() => {}}
        onPinSites={() => {}}
        onProbeExitCountry={() => {}}
        onOpenAutoGroupDetails={() => {}}
        onOpenRoutes={() => {}}
      />,
    );
    expect(
      root
        .querySelector('.tachyon_dashboard-page__subscription-meta--collapsible')
        ?.classList.contains('tachyon_dashboard-page__subscription-meta--collapsed'),
    ).toBe(true);

    act(() => {
      (root.querySelector('.tachyon_dashboard-page__country-chips__header') as HTMLElement).click();
    });
    const kzChip = Array.from(root.querySelectorAll('.tachyon_dashboard-page__country-chip')).find((el) =>
      (el.textContent || '').includes('Казахстан') || (el.textContent || '').includes('Kazakhstan'),
    ) as HTMLButtonElement;
    expect(kzChip).toBeTruthy();
    act(() => kzChip.click());
    expect(
      root
        .querySelector('.tachyon_dashboard-page__subscription-meta--collapsible')
        ?.classList.contains('tachyon_dashboard-page__subscription-meta--collapsed'),
    ).toBe(false);
    expect(root.textContent).toContain('kz_osnova (+KZ)');
    expect(root.textContent).not.toContain('de_edge (+DE)');
    localStorage.removeItem(collapseKey);
  });

  it('compact_tiles clips long section title wrapper so it does not overlap status indicator', async () => {
    const { RoutingSectionsCard } = await import('./RoutingSectionsCard');
    const sec = buildDashboardSections(
      {
        sections: [
          {
            id: 'adblock',
            label: 'Блокировка рекламы и телеметрии',
            enabled: true,
            action: 'block',
            connection_type: 'block',
          },
        ],
        outbound_sources: [],
      },
      { section_cache: {} },
      parseConnectionsSnapshot([], null, {}),
      new Map(),
      new Map(),
      {},
      [],
    );
    const root = mount(
      <RoutingSectionsCard
        sections={sec}
        typeFilter={{ ...DEFAULT_SECTION_TYPE_FILTER, block: true }}
        viewMode="compact_tiles"
        showHidden={false}
        testingAll={false}
        latencyFetchingId={null}
        onOpenSectionTypes={() => {}}
        onToggleShowHidden={() => {}}
        onTestAll={() => {}}
        onOpenStrategyModal={() => {}}
        onTestSectionLatency={() => {}}
        onTestNodeLatency={() => {}}
        onSelectNode={() => {}}
        onRefreshSubs={() => {}}
        onCopyNodeLink={() => {}}
        onPinSites={() => {}}
        onProbeExitCountry={() => {}}
        onOpenRoutes={() => {}}
      />,
    );
    const titleWrap = root.querySelector('.tachyon-routing-compact-tile .ty-row') as HTMLElement;
    expect(titleWrap).not.toBeNull();
    expect(titleWrap.style.minWidth).toBe('0px');
    expect(titleWrap.style.overflow).toBe('hidden');
  });

  it('excludes disabled sources from active section subscriptionMeta, nodes, and protocols (#35683)', () => {
    const sections = buildDashboardSections(
      {
        sections: [
          {
            id: 'sec_main',
            label: 'Main Rule',
            enabled: true,
            action: 'connection',
            connection_type: 'proxy',
            outbound_source_refs: ['sub_on', 'sub_off'],
          },
        ],
        outbound_sources: [
          {
            id: 'sub_on',
            name: 'Sub On',
            source_type: 'subscription',
            enabled: true,
            cached_nodes: [{ tag: 'EnabledNode', type: 'vless', transport: 'tcp' }],
          },
          {
            id: 'sub_off',
            name: 'Sub Off',
            source_type: 'subscription',
            enabled: false,
            cached_nodes: [{ tag: 'DisabledNode', type: 'hysteria2', transport: 'quic' }],
          },
        ],
      },
      {
        section_cache: {
          sec_main: {
            subscriptionMetadata: [
              { sourceId: 'sub_on', sourceIndex: 1, title: 'Sub On', nodeCount: 1, totalCount: 1 },
              { sourceId: 'sub_off', sourceIndex: 2, title: 'Sub Off', nodeCount: 1, totalCount: 1 },
            ],
          },
        },
      },
      parseConnectionsSnapshot([], null, {}),
      new Map(),
      new Map(),
      {},
      [],
    );
    expect(sections).toHaveLength(1);
    const sec = sections[0];
    expect(sec.subscriptionMeta.map((m) => m.sourceId)).toEqual(['sub_on']);
    expect(sec.members.map((n) => n.tag)).toContain('EnabledNode');
    expect(sec.members.map((n) => n.tag)).not.toContain('DisabledNode');
    expect(sec.protocolSummary.toLowerCase()).not.toContain('hysteria2');
  });

  it('#924 renders favicon.ico img for explicit icon_domain (even named Main) and falls back across providers and 1x1 stubs', async () => {
    expect(buildFaviconUrls('www.debian.org')).toEqual([
      'https://www.debian.org/favicon.ico',
      'https://favicon.yandex.net/favicon/v2/https://www.debian.org/?size=32',
      'https://www.google.com/s2/favicons?domain=www.debian.org&sz=64',
      'https://icons.duckduckgo.com/ip3/www.debian.org.ico',
    ]);
    expect(buildFaviconUrls('госуслуги.рф')[0]).toBe('https://xn--c1aapkosapc.xn--p1ai/favicon.ico');
    expect(buildFaviconUrls('192.168.1.10:8080')).toEqual([
      'https://192.168.1.10:8080/favicon.ico',
      'http://192.168.1.10:8080/favicon.ico',
      'https://192.168.1.10:8080/favicon.png',
      'http://192.168.1.10:8080/favicon.png',
    ]);
    expect(buildFaviconUrls('javascript:alert(1)')).toEqual([]);

    setupRealBackendMocks();
    setRealStoreState('full');
    const curStore = appStore.getState().store!;
    const baseSections = Array.isArray(curStore.sections) ? (curStore.sections as Record<string, unknown>[]) : [];
    appStore.setState({
      store: {
        ...curStore,
        sections: baseSections.map((s) =>
          s.id === 'sec_media' ? { ...s, name: 'Main', label: 'Main', icon: '', icon_domain: 'www.debian.org' } : s,
        ),
      },
    });
    const root = mount(<DashboardView navKey="dashboard" />);
    await flushPromises();

    const getImg = () => root.querySelector('[data-section-id="sec_media"] img.tachyon-favicon') as HTMLImageElement | null;
    expect(getImg()?.getAttribute('src')).toBe('https://www.debian.org/favicon.ico');

    // Error moves to Yandex v2
    act(() => { getImg()!.dispatchEvent(new Event('error')); });
    expect(getImg()?.getAttribute('src')).toBe('https://favicon.yandex.net/favicon/v2/https://www.debian.org/?size=32');

    // 1x1 stub on load moves to Google s2
    act(() => {
      const img = getImg()!;
      Object.defineProperty(img, 'naturalWidth', { configurable: true, value: 1 });
      Object.defineProperty(img, 'naturalHeight', { configurable: true, value: 1 });
      img.dispatchEvent(new Event('load'));
    });
    expect(getImg()?.getAttribute('src')).toBe('https://www.google.com/s2/favicons?domain=www.debian.org&sz=64');

    // Next two errors move to DuckDuckGo then built-in SVG fallback
    act(() => { getImg()!.dispatchEvent(new Event('error')); });
    expect(getImg()?.getAttribute('src')).toBe('https://icons.duckduckgo.com/ip3/www.debian.org.ico');
    act(() => { getImg()!.dispatchEvent(new Event('error')); });
    expect(getImg()).toBeNull();
    expect(root.querySelector('[data-section-id="sec_media"] [data-section-icon-domain="www.debian.org"] svg')).not.toBeNull();
  });

  it('keeps manual selector strategy when no balancer is assigned and multiple servers exist (#926)', () => {
    const store = {
      settings: {},
      sections: [
        {
          id: 'sec_manual',
          label: 'Manual Multi',
          enabled: true,
          action: 'proxy',
          selection_mode: 'default',
          balancer_refs: [],
          outbound_source_refs: ['src_multi'],
        },
      ],
      outbound_sources: [
        {
          id: 'src_multi',
          name: 'Multi Source',
          enabled: true,
          source_type: 'proxy_links',
          cached_nodes: [
            { tag: 'node-1', name: 'Node 1', protocol: 'vless', server: '1.1.1.1', server_port: 443 },
            { tag: 'node-2', name: 'Node 2', protocol: 'vless', server: '2.2.2.2', server_port: 443 },
          ],
        },
      ],
      balancers: [],
    } as Record<string, unknown>;
    const items = buildDashboardSections(
      store,
      {},
      parseConnectionsSnapshot({}),
      new Map(),
      new Map(),
    );
    const item = items.find((s) => s.id === 'sec_manual');
    expect(item).toBeDefined();
    expect(item?.strategyType).toBe('selector');
    expect(item?.strategyLabel).toBe('Ручной выбор');
  });

  it('collapses and persists AdguardCard state on dashboard (#35726)', () => {
    const stats = normalizeAdblockStats(
      { total_blocked: 42, unique_domains: 5, unique_clients: 2, top_domains: [{ domain: 'ads.example', count: 10 }] },
      '24h',
    );
    const root = mount(
      <AdguardCard
        stats={stats}
        period="24h"
        loading={false}
        viewMode="compact_bar"
        onSelectPeriod={() => {}}
        onRefresh={() => {}}
        onOpenJournal={() => {}}
      />,
    );
    expect(root.querySelector('.tachyon-adblock-metrics')).not.toBeNull();
    const header = root.querySelector('.tachyon-adblock-header') as HTMLElement;
    expect(header.getAttribute('aria-expanded')).toBe('true');

    // Period button click must not toggle collapse
    const periodBtn = root.querySelector('.tachyon-adblock-period-btn') as HTMLButtonElement;
    act(() => periodBtn.click());
    expect(root.querySelector('.tachyon-adblock-metrics')).not.toBeNull();

    // Header click collapses and persists
    act(() => header.click());
    expect(root.querySelector('.tachyon-adblock-metrics')).toBeNull();
    expect(header.getAttribute('aria-expanded')).toBe('false');
    expect(localStorage.getItem('tachyon_adblock_collapsed_dashboard')).toBe('1');
    expect(root.textContent).toContain('42');

    // Remount honors persisted collapsed state
    const root2 = mount(
      <AdguardCard
        stats={stats}
        period="24h"
        loading={false}
        viewMode="compact_bar"
        onSelectPeriod={() => {}}
        onRefresh={() => {}}
        onOpenJournal={() => {}}
      />,
    );
    expect(root2.querySelector('.tachyon-adblock-metrics')).toBeNull();
  });
});
