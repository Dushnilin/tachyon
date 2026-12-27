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

function setupDefaultMocks() {
  vi.spyOn(endpoints.core, 'status').mockResolvedValue({
    ok: true,
    running: true,
    core_running: true,
    lite_mode: 0,
    memory_rss_mb: 14,
    uptime_seconds: 3720,
    uptime_pretty: '1h 2m',
    cpu_load_percent: 18,
    cpu_temp_c: 54,
    engine_version: '2.0.5-beta.9',
  });

  vi.spyOn(endpoints.monitoring, 'telemetry').mockResolvedValue({
    system: {
      cpu_temp_c: 54,
      inbound_mode: 'ebpf',
      fakeip_enabled: 1,
      ipv6_mode: 'auto',
      fakeip6_range: 'fc00::/18',
      leak_guard_active: true,
    },
    live: {
      core_running: true,
      core_service: {
        running: 1,
        memory_rss_mb: 38,
        uptime_seconds: 3600,
        uptime_pretty: '1h 0m',
      },
      dnsmasq: {
        running: 1,
        memory_rss_mb: 6,
        uptime_seconds: 7200,
        uptime_pretty: '2h 0m',
      },
    },
  });

  vi.spyOn(endpoints.core, 'connections').mockResolvedValue({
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
    profiles: [
      { id: 'gaming', name: 'Игровой', enabled: true },
    ],
  });

  vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({
    ok: true,
    section_cache: {
      sec_media: {
        active_tag: 'node-de-1',
        latency_ms: 51,
        protocol: 'vless',
        transports: ['xhttp', 'grpc', 'ws'],
        node_count: 21,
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
          top_domains: [{ domain: 'ads.one.test', count: 7, matched_rule: '||ads.one.test^', list_source: 'oisd', last_seen: 1 }],
          clients: [{ client_ip: '192.168.1.50', client_name: 'Workstation', blocked_count: 7, unique_domains: 2, last_seen: 1, top_domains: [] }],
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
          top_domains: [{ domain: 'tracker.week.test', count: 400, matched_rule: '||tracker.week.test^', list_source: 'oisd', last_seen: 1 }],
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
        top_domains: [{ domain: 'telemetry.day.test', count: 80, matched_rule: '||telemetry.day.test^', list_source: 'oisd', last_seen: 1 }],
        clients: [{ client_ip: '192.168.1.50', client_name: 'Workstation', blocked_count: 100, unique_domains: 12, last_seen: 1, top_domains: [] }],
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
  vi.spyOn(endpoints.core, 'nodeDelay').mockResolvedValue({ ok: true, delay: 44 });

  return { exitSpy, blockStatsSpy, setModeSpy };
}

function setStoreState(edition: 'full' | 'light' = 'full') {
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
      sections: [
        {
          id: 'sec_media',
          name: 'Media',
          label: 'Медиа',
          enabled: true,
          strategy: 'urltest',
          outbound_group: 'main-urltest',
          outbounds: [
            { tag: 'node-de-1', label: 'DE Frankfurt', protocol: 'vless', transport: 'xhttp' },
            { tag: 'node-nl-1', label: 'NL Amsterdam', protocol: 'vless', transport: 'grpc' },
          ],
        },
        {
          id: 'sec_desync',
          name: 'Desync',
          label: 'Десинхронизация',
          enabled: true,
          engine: 'desync',
          desync_preset: 'split-tls',
        },
      ],
      servers: [
        {
          id: 'vless-home',
          label: 'Home VLESS',
          enabled: true,
          protocol: 'vless',
          listen_port: '443',
          security: 'reality',
          transport: 'tcp',
        },
      ],
      devices: [{ ip: '192.168.1.50', name: 'Workstation', mac: 'AA:BB:CC:DD:EE:01' }],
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
    setStoreState('full');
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

  it('renders all 7 dashboard blocks with RU labels and metrics and never calls /api/ui/*', async () => {
    const { blockStatsSpy } = setupDefaultMocks();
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
    // KPI Strip
    expect(text).toContain('Клиенты');
    expect(text).toContain('Маршруты');
    expect(text).toContain('Трафик сессии');
    expect(text).toContain('Задержка');
    // Traffic Chart
    expect(text).toContain('График трафика');
    expect(text).toContain('Входящий');
    expect(text).toContain('Исходящий');
    // Routing Summary Card
    expect(text).toContain('Маршрутизация и правила');
    expect(text).toContain('Страна выхода');
    expect(text).toContain('Режим работы');
    expect(text).toContain('eBPF TC + Fake-IP');
    expect(text).toContain('Режим ядра');
    expect(text).toContain('Авто (Основной');
    expect(text).toContain('Эко-режим (Lite)');
    expect(text).toContain('Leak Guard');
    // Router Services Bar
    expect(text).toContain('Службы роутера');
    expect(text).toContain('Tachyon Core');
    expect(text).toContain('Dnsmasq (DNS)');
    // Inbound Servers Strip (full edition)
    expect(text).toContain('Входящие серверы');
    expect(text).toContain('Подписка (URL / QR)');
    expect(text).toContain('Серверы →');
    expect(text).toContain('Home VLESS');
    // Active Clients Drawer
    expect(text).toContain('Активные клиенты');
    expect(text).toContain('Workstation');
    // Routing Sections Card
    expect(text).toContain('Секции маршрутизации');
    expect(text).toContain('Типы секций');
    expect(text).toContain('Проверить все секции');
    expect(text).toContain('Core Desync');
    expect(text).toContain('51 ms');
    // AdGuard Card
    expect(text).toContain('Блокировка рекламы');
    expect(text).toContain('Заблокировано');
    expect(text).toContain('Домены');
    expect(text).toContain('Устройства');
    expect(text).toContain('Чаще всего:');
    expect(text).toContain('telemetry.day.test');

    expect(blockStatsSpy).toHaveBeenCalledWith('24h');

    const calledUrls = [
      ...apiGetSpy.mock.calls.map((c) => String(c[0])),
      ...apiPostSpy.mock.calls.map((c) => String(c[0])),
    ];
    expect(calledUrls.some((u) => u.startsWith('/api/ui/'))).toBe(false);
  });

  it('switches AdGuard period 1ч -> 24ч -> 7д and calls endpoints.dns.blockStats with selected period', async () => {
    const { blockStatsSpy } = setupDefaultMocks();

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
    expect(root.textContent).toContain('12');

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

  it('opens UrlTestDetailsModal, ServerShareQrModal, and renders stopped banner when core is stopped', async () => {
    setupDefaultMocks();
    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // Open UrlTest modal and select alternate node
    const strategyBtn = root.querySelector('.tachyon-strategy-btn') as HTMLButtonElement;
    expect(strategyBtn).not.toBeNull();
    act(() => {
      strategyBtn.click();
    });
    expect(document.querySelector('[data-modal-id="urltest-details"]')).not.toBeNull();
    const selectBtns = Array.from(
      document.querySelectorAll('[data-modal-id="urltest-details"] tbody button'),
    ) as HTMLButtonElement[];
    const selectable = selectBtns.find((b) => !b.disabled);
    expect(selectable).toBeDefined();
    await act(async () => {
      selectable!.click();
    });
    await flushPromises();
    expect(endpoints.sections.selectNode).toHaveBeenCalledWith({
      section_id: 'sec_media',
      tag: 'node-nl-1',
    });

    // Open ServerShareQrModal
    closeAllModals();
    const qrBtn = root.querySelector('.tachyon-inbound-card button') as HTMLButtonElement;
    expect(qrBtn).not.toBeNull();
    await act(async () => {
      qrBtn.click();
    });
    await flushPromises();
    expect(document.querySelector('[data-modal-id="server-share-qr"]')).not.toBeNull();
    expect(endpoints.servers.share).toHaveBeenCalledWith({ id: 'vless-home' });

    // Service-stopped banner
    closeAllModals();
    vi.spyOn(endpoints.core, 'status').mockResolvedValue({
      ok: true,
      running: false,
      core_running: false,
    });
    vi.spyOn(endpoints.monitoring, 'telemetry').mockResolvedValue({
      system: {},
      live: { core_running: false },
    });
    const rootStopped = mount(<DashboardView navKey="dashboard" />);
    await flushPromises();
    expect(rootStopped.textContent).toContain('Служба Tachyon остановлена.');
  });

  it('opens SectionTypesModal, AdguardJournalModal, and refreshes exit country via /api/exit-country', async () => {
    const { exitSpy } = setupDefaultMocks();

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // Exit country refresh
    const exitBtn = root.querySelector('[data-exit-country-indicator="1"]') as HTMLButtonElement;
    expect(exitBtn).not.toBeNull();
    const initialCalls = exitSpy.mock.calls.length;
    await act(async () => {
      exitBtn.click();
    });
    await flushPromises();
    expect(exitSpy.mock.calls.length).toBeGreaterThan(initialCalls);
    expect(exitSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ refresh: true }),
    );

    // SectionTypesModal
    const typesBtn = root.querySelector(
      '#dashboard-section-types-filter-button',
    ) as HTMLButtonElement;
    expect(typesBtn).not.toBeNull();
    act(() => {
      typesBtn.click();
    });
    expect(document.querySelector('[data-modal-id="section-types"]')).not.toBeNull();
    expect(document.body.textContent).toContain('Прокси и туннели');

    // Close and open AdguardJournalModal
    closeAllModals();
    const journalBtn = root.querySelector(
      '.tachyon-adblock-link-btn',
    ) as HTMLButtonElement;
    expect(journalBtn).not.toBeNull();
    act(() => {
      journalBtn.click();
    });
    expect(document.querySelector('[data-modal-id="adguard-journal"]')).not.toBeNull();
    expect(document.body.textContent).toContain('telemetry.day.test');
  });

  it('calls POST /api/core/mode when changing core mode dropdown', async () => {
    const { setModeSpy } = setupDefaultMocks();

    const root = mount(
      <>
        <DashboardView navKey="dashboard" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    const modeSelect = root.querySelector(
      '.tachyon-clash-mode-select',
    ) as HTMLSelectElement;
    expect(modeSelect).not.toBeNull();

    await act(async () => {
      modeSelect.value = 'global';
      modeSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();

    expect(setModeSpy).toHaveBeenCalledWith('global');
  });

  it('hides InboundServersStrip in light edition while keeping other blocks working', async () => {
    setupDefaultMocks();
    setStoreState('light');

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
});
