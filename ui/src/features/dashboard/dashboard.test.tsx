import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { apiClient } from '../../api/client';
import { endpoints } from '../../api/endpoints';
import { ModalHost } from '../../components/Modal';
import { ToastHost } from '../../components/ToastHost';
import { initI18n } from '../../i18n';
import { appStore } from '../../store/appStore';
import { closeAllModals } from '../../store/modalStore';
import { dismissToast, getToasts } from '../../store/toastStore';
import { openDashboardCustomizeModal } from './DashboardCustomizeModal';
import { openServerShareQrModal } from './DashboardModals';
import { DEFAULT_SECTION_TYPE_FILTER, formatIpv6Badge, parseDashboardLayout } from './helpers';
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
    expect(delaySpy).toHaveBeenCalledWith({ tag: 'node-de-1' });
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
    expect(document.querySelector('[data-modal-id="section-types"]')).not.toBeNull();
    act(() => {
      closeAllModals();
    });

    // AdguardJournalModal
    act(() => {
      (root.querySelector('.tachyon-adblock-link-btn') as HTMLButtonElement).click();
    });
    expect(document.querySelector('[data-modal-id="adguard-journal"]')).not.toBeNull();
    act(() => {
      closeAllModals();
    });

    // UrlTestDetailsModal + running snake SVG on active node + select node
    act(() => {
      (root.querySelector('.tachyon-strategy-btn') as HTMLButtonElement).click();
    });
    expect(document.querySelector('[data-modal-id="urltest-details"]')).not.toBeNull();
    expect(
      document.querySelector(
        '[data-modal-id="urltest-details"] .tachyon_dashboard-page__outbound-grid__item__snake rect',
      ),
    ).not.toBeNull();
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
    await flushPromises();
    expect(document.querySelector('[data-modal-id="server-share-qr"]')).not.toBeNull();
    expect(endpoints.servers.share).toHaveBeenCalledWith({ id: 'vless-home' });
    expect(
      document.querySelector('[data-modal-id="server-share-qr"] img')?.getAttribute('src'),
    ).toContain('data:image/svg+xml,');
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

  it('supports beta.8 preset aliases, auto-full orphan span, all viewModes, and customize modal', async () => {
    setupRealBackendMocks();
    setRealStoreState('full');
    const prefsSpy = vi.spyOn(endpoints.prefs, 'save').mockResolvedValue({ ok: true });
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
    expect(root.querySelector('.tachyon-port-matrix')).not.toBeNull();
    expect(root.querySelector('[data-clients-view="client_cards"]')).not.toBeNull();
    expect(root.querySelector('[data-sections-view="protocol_matrix"]')).not.toBeNull();
    expect(root.querySelector('[data-adblock-view="top_domains"]')).not.toBeNull();

    // Customize button is removed from above KPI (beta.8 parity); test modal helper directly
    expect(root.querySelector('#dashboard-customize-button')).toBeNull();
    const ipv6Info = formatIpv6Badge({}, { ipv6_effective_state: 'tunnel_over_v4', fakeip_inet6_range: '2001:2::/48', ipv6_leak_guard: true });
    expect(ipv6Info.label).toContain('Через IPv4-туннель');
    expect(ipv6Info.label).toContain('FakeIPv6 2001:2::/48');
    expect(ipv6Info.label).toContain('Leak Guard');

    act(() => {
      openDashboardCustomizeModal(parseDashboardLayout(appStore.getState().uiPrefs));
    });
    for (let i = 0; i < 20; i++) {
      if (document.querySelector('[data-dashboard-customize-modal]')) break;
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
    }
    const custModal = document.querySelector('[data-dashboard-customize-modal]');
    expect(custModal).not.toBeNull();
    act(() => {
      (custModal!.querySelector('[data-customize-preset="minimal_zen"]') as HTMLButtonElement).click();
    });
    const saveBtn = Array.from(document.querySelectorAll('[data-modal-id="dashboard-customize"] button')).find(
      (b) => b.textContent?.includes('Сохранить'),
    ) as HTMLButtonElement;
    await act(async () => {
      saveBtn.click();
    });
    await flushPromises();
    expect(prefsSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        dashboard_layout: expect.objectContaining({ preset: 'minimal_zen' }),
      }),
    );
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
    const modal = document.querySelector('[data-modal-id="urltest-details"]') as HTMLElement;
    expect(modal).not.toBeNull();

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
});
