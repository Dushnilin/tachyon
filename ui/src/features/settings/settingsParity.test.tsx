import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { endpoints } from '../../api/endpoints';
import { ModalHost } from '../../components/Modal';
import { ToastHost } from '../../components/ToastHost';
import { initI18n } from '../../i18n';
import { appStore } from '../../store/appStore';
import { draftStore } from '../../store/draftStore';
import { closeAllModals } from '../../store/modalStore';
import { dismissToast, getToasts } from '../../store/toastStore';
import { ALL_SETTINGS_SCHEMAS, type SettingsSubTab } from './schemas';
import SettingsTabView from './SettingsTabView';
import UpdatesView from './UpdatesView';
import TelegramView from './TelegramView';
import { PanelAuthWidget, DashboardLayoutWidget, TabsOrderWidget, ComponentsVisibilityWidget, UiThemeWidget } from './widgets/InterfaceWidgets';
import { RoutingProfilesWidget, Ipv6SummaryWidget, KeeneticRciWidget } from './widgets/NetworkWidgets';
import { SnapshotsWidget, WebRtcStunWidget, RecoveryBundleWidget } from './widgets/SystemWidgets';
import { TvSkipPanelWidget, SmartDetectDomainsWidget, SmartDetectSectionsWidget } from './widgets/ServiceWidgets';
import { openUpdateProgressModal } from './UpdateProgressModal';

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

const FROZEN_SETTINGS_KEYS_BY_TAB: Record<SettingsSubTab, readonly string[]> = {
  navigation: [
    '_ui_quick_controls_widget',
    'router_name',
    '_ui_theme_widget',
    '_panel_auth_widget',
    '_dashboard_layout_widget',
    'default_tab',
    '_tabs_order_widget',
    '_components_visibility_widget',
  ],
  dns: [
    '_dns_benchmark_btn',
    '_dns_speed_test',
    'dns_type',
    'dns_upstream_mode',
    'dns_server',
    'bootstrap_dns_server',
    'dns_fallback_server',
    'fallback_wan_main',
    'fallback_wan_bootstrap',
    'dns_check_interval',
    'dns_recovery_check_interval',
    'dns_check_timeout',
    'dns_failure_threshold',
    'dns_recovery_threshold',
    'dns_rewrite_ttl',
    'dns_turbo_cache',
    'dns_local_cache',
    'dns_cache_size',
    'entware_dns_mode',
    'entware_dns_port',
    '_keenetic_rci_token',
    'dns_strategy',
    '_dns_strategy_ipv4_locked',
    'fakeip_enabled',
    'fakeip_inet4_range',
    'fakeip_inet6_range',
    'fakeip_exclude',
    'dns_fastest_ip',
    'dns_fastest_ip_timeout_ms',
    'dns_reverse_mapping',
    'sniff_ips_excluded',
    'sniff_domains_excluded',
    'dns_strip_svcb_hints',
    'dns_desync_doh_dot',
    'dns_detour_enabled',
    'dns_detour_section',
    'dns_optimistic',
    'dns_optimistic_timeout',
    'dns_serve_stale',
    'dns_serve_stale_timeout',
    'store_rdrc',
    'dns_mdns_enabled',
    'dns_dhcp_fallback',
    'dns_response_guard',
    'dns_response_spoof_rcodes',
    'dns_response_spoof_answers',
  ],
  network: [
    'keenetic_policy_mode',
    'routing_strategy',
    'default_tunnel_section',
    'ipv6_mode',
    'ipv6_leak_guard',
    '_ipv6_simple_summary',
    'proxy_mode',
    'selective_tproxy',
    'ebpf_auto_fallback_tproxy',
    'ebpf_stats_enabled',
    'ebpf_dscp_enabled',
    'ebpf_default_dscp',
    'ebpf_interfaces',
    'game_console_optimizer',
    'game_console_ips',
    'tun_kill_switch',
    'tun_interface',
    'tun_stack',
    'tun_auto_route',
    'tun_mtu',
    'tun_gso',
    'tun_endpoint_independent_nat',
    'tun_udp_timeout',
    'tun_inet4',
    'tun_inet6',
    'smart_queue',
    'qos_cake_diffserv',
    'qos_inbound_limit_kbps',
    'tcp_profile',
    'selector_auto_failover',
    'source_network_interfaces',
    'excluded_ips',
    'enable_output_network_interface',
    'output_network_interface',
    'mwan3_compat',
    'enable_badwan_interface_monitoring',
    'show_router_connections',
    'badwan_monitored_interfaces',
    'badwan_reload_delay',
    'wan_failover_enabled',
    'wan_failover_primary',
    'wan_failover_backup',
    'wan_failover_probe_hosts',
    'wan_failover_failure_threshold',
    'wan_failover_recovery_threshold',
    '_routing_profiles_panel',
    'route_router_traffic',
    'route_router_traffic_section',
    'tcp_bbr',
  ],
  services: [
    'tailscale_web_access',
    'luci_launcher_url',
    'luci_launcher_auto_open',
    '_browser_extension',
    'enable_yacd',
    'enable_yacd_wan_access',
    'yacd_secret_key',
    'disable_quic',
    'block_doh',
    'dns_intercept_all',
    'wifi_calling_direct',
    'corporate_vpn_direct',
    'corporate_vpn_gateways',
    'bittorrent_policy',
    'p2p_ports',
    'desync_addr_health',
    'desync_addr_fail_threshold',
    'desync_addr_quarantine_secs',
    'desync_addr_probe_attribution',
    'priority_desync_degradation_failover',
    'desync_extra',
    '_tachyon_stream_panel',
    '_tachyon_tv_skip_panel',
    'smart_detect',
    'smart_detect_mode',
    'smart_detect_section',
    '_smart_detect_sections',
    'smart_detect_expand_to_root',
    'smart_detect_exclude',
    'smart_detect_exclude_lists',
    'smart_detect_exclude_clients',
    'smart_detect_exclude_ips',
    '_smart_detect_domains',
  ],
  updates: [
    'list_update_enabled',
    'github_token',
    'update_interval',
    '_update_lists_now',
    'download_all_presets',
    'component_update_channel',
    'component_update_check_enabled',
    'component_update_check_interval',
    'component_auto_update_enabled',
    'component_auto_update_mode',
    'component_auto_update_time',
    'component_auto_update_window_start',
    'component_auto_update_window_end',
    'component_auto_update_max_connections',
    'component_auto_update_max_clients',
    'component_auto_update_targets',
    'component_backup_enabled',
    'latency_test_url',
    'latency_test_mode',
    'download_lists_via_proxy',
    'download_lists_via_proxy_section',
    'download_components_via_proxy',
    'download_components_via_proxy_section',
  ],
  ai: [
    'enable_watchdog',
    'self_heal_mode',
    'agent_api_token',
    'enable_ai_doctor',
    'ai_doctor_provider',
    'ai_doctor_model',
    'ai_doctor_lang',
    'ai_doctor_timeout',
    'ai_doctor_api_key',
    'ai_doctor_custom_url',
    'enable_rag',
    '_watchdog_status',
    'ai_proxy_health_enabled',
    'ai_proxy_health_interval',
    'ai_proxy_health_fail_threshold',
    'ai_proxy_health_url',
    'emergency_direct_bypass',
    'ai_dns_continuous_enabled',
    'ai_dns_interval',
    'ai_reload_dedup_enabled',
    'ai_metrics_enabled',
    'ai_metrics_retention_hours',
    'ai_smart_cooldowns_enabled',
    'ai_config_validation_enabled',
    'ai_graceful_degradation_enabled',
    'ai_persistent_smart_detect',
    'ai_adaptive_intervals_enabled',
    'service_health_mode',
    'adaptive_probes_enabled',
    'ai_anomaly_detection_enabled',
    'ai_anomaly_reconnect_threshold',
  ],
  advanced: [
    'lite_mode',
    'dont_touch_dhcp',
    'section_failover_enabled',
    'section_failover_threshold',
    'config_path',
    'cache_path',
    'adaptive_checkpoint_enabled',
    'adaptive_checkpoint_dir',
    'adaptive_checkpoint_interval_secs',
    '_adaptive_checkpoint_panel',
    'log_level',
    'webrtc_leak_protect',
    '_webrtc_stun_exceptions_panel',
    'dns_doq_ech',
    'qos_priority_engine',
    'warp_proxy_section',
    '_reset_settings',
    '_snapshots',
    '_recovery_bundle',
    'clash_mode',
    'core_overlay_path',
  ],
};

const TWELVE_DOMAINS = [
  'google.com',
  'youtube.com',
  'facebook.com',
  'instagram.com',
  'chatgpt.com',
  'x.com',
  'whatsapp.com',
  'reddit.com',
  'wikipedia.org',
  'amazon.com',
  'tiktok.com',
  'pinterest.com',
];

function seedBaseStore(settingsOverride: Record<string, unknown> = {}) {
  const store = {
    settings: {
      router_name: 'Home-GW',
      default_tab: 'dashboard',
      dns_type: 'doh',
      dns_upstream_mode: 'sequential',
      dns_servers: ['https://dns.google/dns-query'],
      bootstrap_dns_servers: ['77.88.8.8'],
      dns_fallback_servers: ['1.1.1.1'],
      ipv6_mode: 'auto',
      fakeip_enabled: true,
      proxy_mode: 'tproxy',
      routing_strategy: 'split',
      enable_yacd: true,
      yacd_secret_key: '[REDACTED]',
      disable_quic: false,
      disable_quic_mode: 'off',
      dns_intercept_all: false,
      dns_intercept_all_mode: 'auto',
      webrtc_leak_protect: false,
      webrtc_leak_protect_mode: 'auto',
      enable_watchdog: true,
      self_heal_mode: 'safe_auto',
      agent_api_token: '[REDACTED]',
      enable_ai_doctor: true,
      component_update_channel: 'auto',
      list_update_enabled: true,
      smart_detect: true,
      smart_detect_section: '',
      smart_detect_sections: ['sec_video'],
      ...settingsOverride,
    },
    telegram: {
      enabled: true,
      bot_token: '[REDACTED]',
      admin_ids: [123456],
      router_name: 'Home-GW',
      poll_interval: 5,
      notify_crash: true,
      notify_restart: true,
      notify_server_switch: true,
      notify_subscription: true,
      notify_dns_leak: true,
      notify_cert: false,
      notify_auto_update: true,
      notify_honeypot: true,
      notify_parental: true,
      notify_smart_detect: true,
      notify_failover: true,
      notify_wan: true,
      notify_update_available: true,
      notify_route_alert: true,
      notify_fleet: true,
      bot_proxy_section: '',
      bot_direct_fallback: true,
      fallback_socks: '',
      daily_report_enabled: false,
      daily_report_hour: 9,
      alert_cooldown_secs: 60,
      quiet_hours_critical_bypass: true,
      language: 'ru',
      marker_style: 'text',
      quiet_hours_enabled: false,
      quiet_hours_start: '23:00',
      quiet_hours_end: '07:00',
      webhook_secret: '',
    },
    sections: [
      { id: 'sec_video', label: 'Видео', action: 'proxy', enabled: true },
      { id: 'sec_work', label: 'Работа', action: 'proxy', enabled: true },
    ],
  };

  appStore.setState({
    edition: 'full',
    capabilities: {
      edition: 'full',
      tg_bot: true,
      stream: true,
      tv_skip: true,
      mcp: true,
    },
    platform: { os: 'linux', is_openwrt: true, is_keenetic: false },
    bootstrap: {
      version: '2.0.0-beta.1',
      edition: 'full',
      store,
      system: {
        tachyon_version: '2.0.0-beta.1',
        tachyon_core_version: '1.9.0',
      },
    },
    store,
  });
  draftStore.initBaseline(store);
}

describe('Settings 9 tabs (100% parity + widgets + Updates + Telegram)', () => {
  beforeEach(async () => {
    localStorage.clear();
    await initI18n('ru');
    seedBaseStore();
  });

  afterEach(() => {
    for (const root of mountedRoots.splice(0)) {
      act(() => {
        render(null, root);
      });
      root.remove();
    }
    closeAllModals();
    for (const t of [...getToasts()]) dismissToast(t.id);
    vi.restoreAllMocks();
  });

  it('covers 100% of all frozen canonical settings keys (208/208, 0 missing)', () => {
    const expectedTabs = Object.keys(FROZEN_SETTINGS_KEYS_BY_TAB) as SettingsSubTab[];
    let totalExpected = 0;
    const missing: string[] = [];

    for (const tab of expectedTabs) {
      const schema = ALL_SETTINGS_SCHEMAS[tab];
      expect(schema, `Missing schema for tab ${tab}`).toBeDefined();
      const covered = new Set(schema.map((f) => f.uciKey));
      for (const key of FROZEN_SETTINGS_KEYS_BY_TAB[tab]) {
        totalExpected += 1;
        if (!covered.has(key)) {
          missing.push(`${tab}:${key}`);
        }
      }
    }

    expect(totalExpected).toBe(211);
    expect(missing).toEqual([]);
  });

  it('renders DNS speed test ping pills (including new draft server), runs test, opens 12-domain results modal and domains config modal', async () => {
    appStore.setState({ uiMode: 'advanced' });
    vi.spyOn(endpoints.devices, 'networkInterfaces').mockResolvedValue({
      interfaces: [{ name: 'br-lan' }, { name: 'wan' }],
    });
    vi.spyOn(endpoints.dns, 'speedTestStatus')
      .mockResolvedValueOnce({
        ok: true,
        id: '',
        running: false,
        domains: TWELVE_DOMAINS,
        results: [],
      })
      .mockResolvedValue({
        ok: true,
        id: 'job-1',
        running: false,
        progress: 100,
        domains: TWELVE_DOMAINS,
        results: [
          {
            server: 'https://dns.google/dns-query',
            stats: {
              min: 1.2,
              median: 1.94,
              avg: 2.1,
              max: 4.5,
              success: 12,
              total: 12,
            },
            samples: TWELVE_DOMAINS.map((domain, idx) => ({
              domain,
              ok: true,
              ms: 1.2 + idx * 0.2,
            })),
          },
          {
            server: '77.88.8.8',
            stats: {
              min: 3.0,
              median: 4.2,
              avg: 4.4,
              max: 6.1,
              success: 12,
              total: 12,
            },
            samples: TWELVE_DOMAINS.map((domain) => ({
              domain,
              ok: true,
              ms: 4.2,
            })),
          },
          {
            server: '1.1.1.1',
            stats: {
              min: 2.0,
              median: 2.5,
              avg: 2.6,
              max: 3.8,
              success: 12,
              total: 12,
            },
            samples: TWELVE_DOMAINS.map((domain) => ({
              domain,
              ok: true,
              ms: 2.5,
            })),
          },
        ],
      });
    const startSpy = vi
      .spyOn(endpoints.dns, 'speedTestStart')
      .mockResolvedValue({ ok: true, success: true, id: 'job-1' });

    const root = mount(
      <>
        <SettingsTabView navKey="settings:dns" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // Idle DNS lists omit empty [—] ping pills until a test runs or completes
    let pills = Array.from(
      root.querySelectorAll('.tachyon-dns-speed-value'),
    ) as HTMLButtonElement[];
    expect(pills.length).toBe(0);

    // Add a new unsaved draft server to dns_servers via SearchableMultiSelect
    const dnsRow = root.querySelector('[data-field-key="dns_servers"]');
    expect(dnsRow).not.toBeNull();
    const msTrigger = dnsRow!.querySelector(
      '.tachyon-ms__trigger',
    ) as HTMLButtonElement;
    expect(msTrigger).not.toBeNull();
    act(() => {
      msTrigger.click();
    });
    await flushPromises();
    const cfOpt = Array.from(dnsRow!.querySelectorAll('[role="option"]')).find((el) =>
      el.textContent?.includes('cloudflare-dns.com (Cloudflare)'),
    ) as HTMLElement | undefined;
    expect(cfOpt).toBeDefined();
    act(() => {
      cfOpt!.click();
    });
    await flushPromises();

    pills = Array.from(
      root.querySelectorAll('.tachyon-dns-speed-value'),
    ) as HTMLButtonElement[];
    expect(pills.length).toBe(0);
    expect(draftStore.dirtyCount).toBe(1);

    // Open "Домены для проверки" modal via gear button and save custom domain list
    const gearBtn = root.querySelector(
      'button[aria-label="Домены для проверки"]',
    ) as HTMLButtonElement;
    expect(gearBtn).not.toBeNull();
    act(() => {
      gearBtn.click();
    });
    await flushPromises();
    expect(document.body.textContent).toContain('Домены для проверки');
    closeAllModals();
    await flushPromises();

    // Click "Протестировать скорость DNS"
    const runBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Протестировать скорость DNS'),
    ) as HTMLButtonElement;
    expect(runBtn).toBeDefined();
    act(() => {
      runBtn.click();
    });
    await flushPromises(12);

    expect(startSpy).toHaveBeenCalledTimes(1);
    const payload = startSpy.mock.calls[0][0] as {
      protocol?: string;
      servers?: string[];
      udp_servers?: string[];
      domains?: string[];
    };
    expect(payload.protocol).toBe('doh');
    expect(payload.servers).toEqual([
      'https://dns.google/dns-query',
      'https://cloudflare-dns.com/dns-query',
    ]);
    expect(payload.udp_servers).toEqual(['77.88.8.8', '1.1.1.1']);
    expect(payload.domains?.length).toBe(12);

    // Check rendered ping pill value `1.94 мс`
    pills = Array.from(
      root.querySelectorAll('.tachyon-dns-speed-value'),
    ) as HTMLButtonElement[];
    const googlePill = pills.find((p) => p.textContent?.includes('1.94 мс'));
    expect(googlePill).toBeDefined();

    // Click ping pill to open 12-domain results modal
    act(() => {
      googlePill!.click();
    });
    await flushPromises();
    const modal = document.querySelector('.ty-modal');
    expect(modal).not.toBeNull();
    expect(modal!.textContent).toContain('Результаты проверки DNS');
    expect(modal!.textContent).toContain('Минимум');
    expect(modal!.textContent).toContain('Медиана');
    expect(modal!.textContent).toContain('Среднее');
    expect(modal!.textContent).toContain('Максимум');
    expect(modal!.textContent).toContain('12 / 12');
    expect(
      modal!.querySelectorAll('.tachyon-dns-speed-results tbody tr').length,
    ).toBe(12);
  });

  it('handles depends rules in network, real YACD link in services, mode aliases, and secret routing without [REDACTED]', async () => {
    vi.spyOn(endpoints.devices, 'networkInterfaces').mockResolvedValue({
      interfaces: [{ name: 'br-lan' }, { name: 'wan' }],
    });
    vi.spyOn(endpoints.routingProfiles, 'list').mockResolvedValue({
      ok: true,
      profiles: [],
    });
    vi.spyOn(endpoints.keenetic, 'policies').mockResolvedValue({
      ok: true,
      policies: [],
    });
    vi.spyOn(endpoints.stream, 'status').mockResolvedValue({
      ok: true,
      installed: false,
      running: false,
    });
    vi.spyOn(endpoints.tvSkip, 'status').mockResolvedValue({
      ok: true,
      installed: false,
      running: false,
      devices: [],
    });
    vi.spyOn(endpoints.smartDetect, 'status').mockResolvedValue({
      ok: true,
      detected_domains: [],
    });
    vi.spyOn(endpoints.diagnostics, 'selfHealStatus').mockResolvedValue({
      ok: true,
      enabled: true,
      running: true,
    });

    // Network: switch proxy_mode -> tun reveals tun_mtu & tun_interface
    const netRoot = mount(<SettingsTabView navKey="settings:network" />);
    await flushPromises();
    expect(netRoot.querySelector('[data-field-key="tun_mtu"]')).toBeNull();
    expect(
      netRoot.querySelector('[data-field-key="tun_interface"]'),
    ).toBeNull();

    act(() => {
      draftStore.setField('settings', 'proxy_mode', 'tun');
    });
    await flushPromises();
    expect(netRoot.querySelector('[data-field-key="tun_mtu"]')).not.toBeNull();
    expect(
      netRoot.querySelector('[data-field-key="tun_interface"]'),
    ).not.toBeNull();

    // Services: YACD renders a real <a href> link & alias keys route to *_mode
    const svcRoot = mount(<SettingsTabView navKey="settings:services" />);
    await flushPromises();
    const yacdRow = svcRoot.querySelector('[data-field-key="enable_yacd"]');
    expect(yacdRow?.querySelector('a[href]')).not.toBeNull();

    act(() => {
      draftStore.setField('settings', 'disable_quic', 'tunneled');
      draftStore.setField('settings', 'dns_intercept_all_mode', '1');
    });
    await flushPromises();
    expect(draftStore.getField('settings', 'disable_quic')).toBe('tunneled');
    expect(draftStore.getField('settings', 'dns_intercept_all_mode')).toBe('1');

    // AI: editing agent_api_token routes to /api/settings/secrets, never sends [REDACTED]
    const aiRoot = mount(<SettingsTabView navKey="settings:ai" />);
    await flushPromises();
    const tokenInput = aiRoot.querySelector(
      '#ty-field-agent_api_token',
    ) as HTMLInputElement;
    expect(tokenInput).not.toBeNull();
    expect(tokenInput.value).toBe(''); // redacted sentinel never exposed as plaintext

    const applySpy = vi
      .spyOn(endpoints.config, 'applyBatch')
      .mockResolvedValue({ ok: true, revision_id: 'rev-1' });
    const secretsSpy = vi
      .spyOn(endpoints.secrets, 'save')
      .mockResolvedValue({ ok: true, updated: ['agent_api_token'] });

    act(() => {
      draftStore.setField('settings', 'agent_api_token', '[REDACTED]');
    });
    expect(
      draftStore
        .getDiffItems()
        .some((d) => d.key === 'agent_api_token' && d.after === '[REDACTED]'),
    ).toBe(false);

    act(() => {
      tokenInput.value = 'new-secret-token-42';
      tokenInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await flushPromises();
    expect(draftStore.dirtyCount).toBeGreaterThanOrEqual(4);

    await act(async () => {
      await draftStore.applyAll();
    });

    expect(applySpy).toHaveBeenCalledTimes(1);
    const batchArg = applySpy.mock.calls[0][0];
    expect(batchArg.settings?.proxy_mode).toBe('tun');
    expect(batchArg.settings?.disable_quic).toBe('tunneled');
    expect(batchArg.settings?.dns_intercept_all_mode).toBe('1');
    expect(batchArg.settings?.agent_api_token).toBeUndefined();

    expect(secretsSpy).toHaveBeenCalledWith({
      agent_api_token: 'new-secret-token-42',
    });
  });

  it('renders UpdatesView with real Rust components[] schema and UpdateProgressModal via /api/jobs', async () => {
    vi.spyOn(endpoints.updates, 'check').mockResolvedValue({
      ok: true,
      orchestrator_version: '2.0.0-beta.1',
      orchestrator_latest: '2.0.0-beta.2',
      core_installed: '1.9.0',
      core_latest: '1.9.0',
      components: [
        {
          id: 'tachyon',
          name: 'Tachyon',
          version: '2.0.0-beta.1',
          latest: '2.0.0-beta.2',
          installed: true,
          can_rollback: true,
        },
        {
          id: 'tachyon-core',
          name: 'Tachyon Core',
          version: '1.9.0',
          latest: '1.9.0',
          installed: true,
          can_rollback: false,
        },
      ],
    });
    vi.spyOn(endpoints.updates, 'safeUpdateStatus').mockResolvedValue({
      ok: true,
      safe_update_enabled: true,
      safe_update_confirm_mins: 10,
      pending: true,
      remaining_secs: 420,
      state: {
        component: 'tachyon',
        previous_version: '2.0.0-beta.1',
        target_version: '2.0.0-beta.2',
      },
    });
    const confirmSpy = vi
      .spyOn(endpoints.updates, 'safeUpdateConfirm')
      .mockResolvedValue({ ok: true });
    const compActionSpy = vi
      .spyOn(endpoints.components, 'action')
      .mockResolvedValue({
        ok: true,
        job_id: 'job-upd-1',
        result: { ok: true, message: 'Обновлено до 2.0.0-beta.2', logs: ['ok line'] },
      });
    const jobsSpy = vi.spyOn(endpoints.monitoring, 'jobs').mockResolvedValue({
      ok: true,
      jobs: [
        {
          id: 'job-async-2',
          kind: 'tachyon-core',
          status: 'done',
          progress_pct: 100,
          logs: ['step 1', 'done'],
          result: { ok: true, message: 'Ядро обновлено' },
        },
      ],
    });

    const root = mount(
      <>
        <UpdatesView navKey="updates" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises(10);

    expect(root.textContent).toContain('Tachyon');
    expect(root.textContent).toContain('Tachyon Core');
    expect(root.textContent).toContain('2.0.0-beta.2');

    // Safe update banner confirm action
    const confirmBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Подтвердить обновление'),
    ) as HTMLButtonElement;
    expect(confirmBtn).toBeDefined();
    act(() => {
      confirmBtn.click();
    });
    await flushPromises();
    expect(confirmSpy).toHaveBeenCalledTimes(1);

    // Channel selector change updates draftStore
    const channelSelect = root.querySelector(
      '#ty-updates-channel',
    ) as HTMLSelectElement;
    expect(channelSelect).not.toBeNull();
    act(() => {
      channelSelect.value = 'beta';
      channelSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(draftStore.getField('settings', 'component_update_channel')).toBe(
      'beta',
    );

    // Click Update button on Tachyon card (sync result modal)
    const updateBtn = Array.from(root.querySelectorAll('button')).find(
      (b) => b.textContent?.trim() === 'Обновить',
    ) as HTMLButtonElement;
    expect(updateBtn).toBeDefined();
    act(() => {
      updateBtn.click();
    });
    await flushPromises(10);
    expect(compActionSpy).toHaveBeenCalled();
    expect(document.body.textContent).toContain('Обновлено до 2.0.0-beta.2');

    // Async job modal polls /api/jobs instead of /api/updates/status
    closeAllModals();
    act(() => {
      openUpdateProgressModal({
        component: 'tachyon-core',
        action: 'update',
        jobId: 'job-async-2',
      });
    });
    await flushPromises(10);
    expect(jobsSpy).toHaveBeenCalledTimes(1);
    expect(document.body.textContent).toContain('Ядро обновлено');
  });

  it('matches real Rust payloads for PanelAuth, Snapshots, RoutingProfiles, WebRtcStun, TvSkip, SmartDetect', async () => {
    const authSpy = vi
      .spyOn(endpoints.auth, 'updateCredentials')
      .mockResolvedValue({ ok: true });
    const authRoot = mount(<PanelAuthWidget />);
    await flushPromises();
    const customModeBtn = Array.from(authRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Отдельный логин и пароль'),
    ) as HTMLButtonElement;
    act(() => customModeBtn.click());
    await flushPromises();
    const curPw = authRoot.querySelector('input[aria-label="Текущий пароль"]') as HTMLInputElement;
    const newPw = authRoot.querySelector('input[aria-label="Новый пароль"]') as HTMLInputElement;
    const confPw = authRoot.querySelector('input[aria-label="Подтверждение пароля"]') as HTMLInputElement;
    act(() => {
      curPw.value = 'oldpass';
      curPw.dispatchEvent(new Event('input', { bubbles: true }));
      newPw.value = 'newpass1';
      newPw.dispatchEvent(new Event('input', { bubbles: true }));
      confPw.value = 'newpass1';
      confPw.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const applyAuthBtn = Array.from(authRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Применить авторизацию'),
    ) as HTMLButtonElement;
    act(() => applyAuthBtn.click());
    await flushPromises();
    expect(authSpy).toHaveBeenCalledWith({
      auth_enabled: true,
      auth_mode: 'custom',
      username: 'admin',
      new_password: 'newpass1',
      current_password: 'oldpass',
    });

    // After switching to custom, renaming username alone must NOT demand a new password
    await flushPromises();
    const userInput = authRoot.querySelector('input[aria-label="Логин"]') as HTMLInputElement;
    expect(userInput).not.toBeNull();
    act(() => {
      userInput.value = 'admin2';
      userInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const applyAuthBtn2 = Array.from(authRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Применить авторизацию'),
    ) as HTMLButtonElement;
    expect(applyAuthBtn2.disabled).toBe(false);
    act(() => applyAuthBtn2.click());
    await flushPromises();
    expect(authRoot.querySelector('[role="alert"]')?.textContent ?? '').toBe('');
    expect(authSpy).toHaveBeenCalledTimes(2);
    expect(authSpy).toHaveBeenLastCalledWith({
      auth_enabled: true,
      auth_mode: 'custom',
      username: 'admin2',
    });

    // SnapshotsWidget: { name } on save, { file } on delete/restore, unix timestamp formatting
    vi.spyOn(endpoints.snapshots, 'list').mockResolvedValue({
      success: true,
      snapshots: [{ file: 'snap_1.json', id: 'snap_1.json', name: 'base', created_at: 1700000000 }],
    });
    const snapSaveSpy = vi.spyOn(endpoints.snapshots, 'save').mockResolvedValue({ ok: true });
    const snapDelSpy = vi.spyOn(endpoints.snapshots, 'delete').mockResolvedValue({ ok: true });
    const snapRoot = mount(<SnapshotsWidget />);
    await flushPromises();
    expect(snapRoot.textContent).not.toContain('1700000000');
    const snapInput = snapRoot.querySelector('input') as HTMLInputElement;
    act(() => {
      snapInput.value = 'before-upgrade';
      snapInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => {
      (Array.from(snapRoot.querySelectorAll('button')).find((b) =>
        b.textContent?.includes('Создать снимок'),
      ) as HTMLButtonElement).click();
    });
    await flushPromises();
    expect(snapSaveSpy).toHaveBeenCalledWith({ name: 'before-upgrade' });
    act(() => {
      (Array.from(snapRoot.querySelectorAll('button')).find((b) =>
        b.textContent?.includes('Удалить'),
      ) as HTMLButtonElement).click();
    });
    await flushPromises();
    expect(snapDelSpy).toHaveBeenCalledWith({ file: 'snap_1.json' });

    // RoutingProfilesWidget: { profile } on activate, full { profiles: [...] } on save
    vi.spyOn(endpoints.routingProfiles, 'list').mockResolvedValue({
      ok: true,
      active_profile: 'p1',
      profiles: [{ id: 'p1', name: 'Default', enabled: true }],
    });
    const rpActSpy = vi
      .spyOn(endpoints.routingProfiles, 'activate')
      .mockResolvedValue({ ok: true, active_profile: 'p1' });
    const rpSaveSpy = vi
      .spyOn(endpoints.routingProfiles, 'save')
      .mockResolvedValue({ ok: true });
    const rpRoot = mount(<RoutingProfilesWidget />);
    await flushPromises();
    act(() => {
      (Array.from(rpRoot.querySelectorAll('button')).find((b) =>
        b.textContent?.includes('Активен'),
      ) as HTMLButtonElement).click();
    });
    await flushPromises();
    expect(rpActSpy).toHaveBeenCalledWith({ profile: 'p1' });
    const rpInput = rpRoot.querySelector('input') as HTMLInputElement;
    act(() => {
      rpInput.value = 'Backup';
      rpInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => {
      (Array.from(rpRoot.querySelectorAll('button')).find((b) =>
        b.textContent?.includes('Сохранить текущий'),
      ) as HTMLButtonElement).click();
    });
    await flushPromises();
    const rpArg = rpSaveSpy.mock.calls[0][0] as { profiles: Array<{ id: string; name: string }> };
    expect(rpArg.profiles).toHaveLength(2);
    expect(rpArg.profiles[0]).toMatchObject({ id: 'p1', name: 'Default' });
    expect(rpArg.profiles[1]).toMatchObject({ id: 'backup', name: 'Backup', enabled: true });

    // WebRtcStunWidget: full WebrtcStunException shape
    vi.spyOn(endpoints.webrtc, 'list').mockResolvedValue({ ok: true, exceptions: [] });
    const stunSpy = vi.spyOn(endpoints.webrtc, 'save').mockResolvedValue({ ok: true });
    const stunRoot = mount(<WebRtcStunWidget />);
    await flushPromises();
    const srcInput = stunRoot.querySelector('input[aria-label="Источник (IP / CIDR / MAC)"]') as HTMLInputElement;
    const portsInput = stunRoot.querySelector('input[aria-label="UDP-порты"]') as HTMLInputElement;
    act(() => {
      srcInput.value = '192.168.1.50';
      srcInput.dispatchEvent(new Event('input', { bubbles: true }));
      portsInput.value = '3478, 41641';
      portsInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => {
      (Array.from(stunRoot.querySelectorAll('button')).find((b) =>
        b.textContent?.includes('Добавить'),
      ) as HTMLButtonElement).click();
    });
    await flushPromises();
    const stunArg = stunSpy.mock.calls[0][0] as { exceptions: Array<Record<string, unknown>> };
    expect(stunArg.exceptions[0]).toMatchObject({
      enabled: true,
      source: '192.168.1.50',
      target_mode: 'tailscale_derp',
      target_cidrs: [],
      udp_ports: [3478, 41641],
    });
    expect(typeof stunArg.exceptions[0].id).toBe('string');

    // TvSkipPanelWidget: { tv_code } on pair
    vi.spyOn(endpoints.tvSkip, 'status').mockResolvedValue({ ok: true, running: true, devices: [] });
    const pairSpy = vi.spyOn(endpoints.tvSkip, 'pair').mockResolvedValue({ ok: true });
    const tvRoot = mount(<TvSkipPanelWidget />);
    await flushPromises();
    const tvInput = tvRoot.querySelector('input') as HTMLInputElement;
    act(() => {
      tvInput.value = '123-456-789';
      tvInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => {
      (Array.from(tvRoot.querySelectorAll('button')).find((b) =>
        b.textContent?.includes('Привязать ТВ'),
      ) as HTMLButtonElement).click();
    });
    await flushPromises();
    expect(pairSpy).toHaveBeenCalledWith({ tv_code: '123456789' });

    // SmartDetectDomainsWidget: reads detected_domains
    vi.spyOn(endpoints.smartDetect, 'status').mockResolvedValue({
      ok: true,
      detected_domains: [{ domain: 'auto.example', section_id: 'sec_video', section: 'Видео' }],
    });
    const sdRoot = mount(<SmartDetectDomainsWidget />);
    await flushPromises();
    expect(sdRoot.textContent).toContain('auto.example');
  });

  it('hides full-only options in light edition, keeps [REDACTED] intact on clear, reverts disable_quic cleanly, syncs widgets on resetDraft, and blocks empty numeric writes', async () => {
    // 1. Edition light hides ai_doctor*, agent_api_token, smart_detect*
    appStore.setState({ edition: 'light', capabilities: { edition: 'light' } });
    const aiLight = mount(<SettingsTabView navKey="settings:ai" />);
    const svcLight = mount(<SettingsTabView navKey="settings:services" />);
    await flushPromises();
    expect(aiLight.querySelector('[data-field-key="agent_api_token"]')).toBeNull();
    expect(aiLight.querySelector('[data-field-key="enable_ai_doctor"]')).toBeNull();
    expect(aiLight.querySelector('[data-field-key="ai_persistent_smart_detect"]')).toBeNull();
    expect(aiLight.querySelector('[data-field-key="service_health_mode"]')).toBeNull();
    expect(aiLight.querySelector('[data-field-key="adaptive_probes_enabled"]')).toBeNull();
    expect(svcLight.querySelector('[data-field-key="smart_detect"]')).toBeNull();

    // Restore full edition for remaining assertions
    seedBaseStore({
      disable_quic: false,
      disable_quic_mode: 'off',
      dns_failure_threshold: 3,
      dashboard_preset: 'standard',
      tab_order: ['dashboard', 'section'],
      hidden_tabs: [],
      smart_detect_sections: ['sec_video'],
    });

    // 2. Typing into [REDACTED] secret and clearing back to '' keeps dirtyCount 0
    draftStore.setField('settings', 'agent_api_token', 'temp-val');
    expect(draftStore.dirtyCount).toBe(1);
    draftStore.setField('settings', 'agent_api_token', '');
    expect(draftStore.dirtyCount).toBe(0);

    // 3. disable_quic 'off' -> 'tunneled' -> 'off' returns dirtyCount to 0
    const svcFull = mount(<SettingsTabView navKey="settings:services" />);
    await flushPromises();
    const quicSel = svcFull.querySelector('#ty-field-disable_quic') as HTMLSelectElement;
    act(() => {
      quicSel.value = 'tunneled';
      quicSel.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(draftStore.dirtyCount).toBe(1);
    act(() => {
      quicSel.value = 'off';
      quicSel.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(draftStore.dirtyCount).toBe(0);

    // 4. Widgets reflect draftStore.resetDraft() immediately and use beta.8 presets + show_component_* keys
    vi.spyOn(endpoints.prefs, 'save').mockResolvedValue({ ok: true });
    const dashW = mount(<DashboardLayoutWidget />);
    const tabsW = mount(<TabsOrderWidget />);
    const compW = mount(<ComponentsVisibilityWidget />);
    const sdSecW = mount(<SmartDetectSectionsWidget />);
    act(() => {
      draftStore.setField('settings', 'dashboard_preset', 'command_center');
      draftStore.setField('settings', 'tab_order', ['section', 'dashboard']);
      draftStore.setField('settings', 'hidden_tabs', ['comp:fptn']);
      draftStore.setField('settings', 'smart_detect_sections', []);
    });
    await flushPromises();
    expect(
      dashW.querySelector('[data-dashboard-preset-btn="command_center"]')?.className,
    ).toContain('is-active');
    expect(
      dashW.querySelector('[data-dashboard-preset-btn="command_center"]')?.getAttribute('aria-pressed'),
    ).toBe('true');
    expect(dashW.querySelectorAll('[data-layout-widget-row]').length).toBe(8);
    expect((sdSecW.querySelector('input[type="checkbox"]') as HTMLInputElement).checked).toBe(false);
    act(() => {
      draftStore.resetDraft();
    });
    await flushPromises();
    expect(
      dashW.querySelector('[data-dashboard-preset-btn="standard"]')?.className,
    ).toContain('is-active');
    expect(
      dashW.querySelector('[data-dashboard-preset-btn="standard"]')?.getAttribute('aria-pressed'),
    ).toBe('true');
    expect((sdSecW.querySelector('input[type="checkbox"]') as HTMLInputElement).checked).toBe(true);
    expect(tabsW.textContent).toContain('Дашборд');
    expect(tabsW.textContent).toContain('Устройства LAN');
    expect(compW.textContent).toContain('Tachyon');

    // 5. Clearing number input shows error and never writes '' to draftStore
    const dnsRoot = mount(<SettingsTabView navKey="settings:dns" />);
    await flushPromises();
    const numInput = dnsRoot.querySelector('#ty-field-dns_failure_threshold') as HTMLInputElement;
    act(() => {
      numInput.value = '';
      numInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await flushPromises();
    expect(draftStore.getField('settings', 'dns_failure_threshold')).toBe(3);
    expect(dnsRoot.querySelector('[data-field-key="dns_failure_threshold"]')?.textContent).toContain('Введите число');
  });

  it('renders TelegramView with status, actions, test, 8-check diagnose, and telegram draft editing', async () => {
    vi.spyOn(endpoints.telegram, 'status').mockResolvedValue({
      ok: true,
      enabled: true,
      running: true,
      configured: true,
      router_name: 'Home-GW',
      bot_proxy_section: '',
    });
    const actionSpy = vi
      .spyOn(endpoints.telegram, 'action')
      .mockResolvedValue({ ok: true });
    const testSpy = vi
      .spyOn(endpoints.telegram, 'test')
      .mockResolvedValue({ ok: true, sent: 1 });
    const diagSpy = vi.spyOn(endpoints.telegram, 'diagnose').mockResolvedValue({
      ok: true,
      checks: Array.from({ length: 8 }, (_, idx) => ({
        id: `check_${idx + 1}`,
        name: `Проверка ${idx + 1}`,
        ok: true,
        detail: 'OK',
      })),
    });

    const root = mount(
      <>
        <TelegramView navKey="telegram" />
        <ToastHost />
      </>,
    );
    await flushPromises();

    expect(root.textContent).toContain('Запущен');

    const restartBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Перезапустить'),
    ) as HTMLButtonElement;
    expect(restartBtn).toBeDefined();
    act(() => {
      restartBtn.click();
    });
    await flushPromises();
    expect(actionSpy).toHaveBeenCalledWith('restart');

    const testInput = root.querySelector('#ty-tg-test-message') as HTMLInputElement;
    expect(testInput).not.toBeNull();
    act(() => {
      testInput.value = 'Ping';
      testInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const testBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Отправить тест'),
    ) as HTMLButtonElement;
    expect(testBtn).toBeDefined();
    act(() => {
      testBtn.click();
    });
    await flushPromises();
    expect(testSpy).toHaveBeenCalledWith({ message: 'Ping' });

    const diagBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Диагностика'),
    ) as HTMLButtonElement;
    expect(diagBtn).toBeDefined();
    act(() => {
      diagBtn.click();
    });
    await flushPromises();
    expect(diagSpy).toHaveBeenCalledTimes(1);
    expect(root.querySelectorAll('[data-tg-diag-check]').length).toBe(8);

    // Edit poll_interval via draftStore scope 'telegram'
    const pollInput = root.querySelector(
      '#ty-field-poll_interval',
    ) as HTMLInputElement;
    expect(pollInput).not.toBeNull();
    act(() => {
      pollInput.value = '15';
      pollInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await flushPromises();
    expect(draftStore.getField('telegram', 'poll_interval')).toBe(15);
    expect(draftStore.getDiffItems().some((d) => d.scope === 'telegram')).toBe(
      true,
    );
  });

  it('opens the unified 6-column DnsBenchmarkModal from Settings DNS tab', async () => {
    vi.spyOn(endpoints.dns, 'benchmarkStart').mockResolvedValue({ success: true });
    vi.spyOn(endpoints.dns, 'benchmarkStop').mockResolvedValue({ success: true });
    vi.spyOn(endpoints.dns, 'benchmarkStatus').mockResolvedValue({
      success: true,
      running: false,
      completed: true,
      progress: 100,
      results: [
        {
          id: 'cf',
          provider: 'Cloudflare',
          tag: 'global',
          type: 'doh',
          address: 'https://cloudflare-dns.com/dns-query',
          latency: 22,
          lossPct: 0,
          status: 'excellent',
        },
        {
          id: 'bad',
          provider: 'Unreachable',
          tag: 't',
          type: 'udp',
          address: '192.0.2.53',
          latency: -1,
          lossPct: 100,
          status: 'failed',
        },
      ],
      recommendation: {
        dns_type: 'doh',
        dns_upstream_mode: 'parallel',
        dns_server: ['https://cloudflare-dns.com/dns-query'],
        bootstrap_dns_server: ['1.1.1.1'],
        dns_fallback_server: ['8.8.8.8'],
        reason: 'Fastest DoH upstream',
      },
    });

    const root = mount(
      <>
        <SettingsTabView navKey="settings:dns" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    const benchBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      /Запустить бенчмарк DNS|Run DNS Benchmark/i.test(b.textContent ?? ''),
    ) as HTMLButtonElement;
    expect(benchBtn).toBeDefined();
    act(() => {
      benchBtn.click();
    });
    for (let i = 0; i < 20 && !root.querySelector('[role="dialog"]'); i++) {
      await act(async () => {
        await new Promise((r) => setTimeout(r, 15));
      });
      await flushPromises(4);
    }
    await flushPromises(16);

    const dialog = root.querySelector('[role="dialog"]');
    expect(dialog).not.toBeNull();
    expect(dialog!.querySelectorAll('thead th').length).toBe(6);
    expect(dialog!.textContent).toContain('Cloudflare');
    expect(dialog!.textContent).toContain('Таймаут');
    expect(dialog!.textContent).not.toContain('9999');
    expect(dialog!.textContent).toContain('Fastest DoH upstream');
  });

  it('covers Wave P3 parity: Keenetic gating, Updates edition switch/version picker/safe-update, and Telegram depends/bot_proxy_section', async () => {
    // Keenetic gating hides widgets on OpenWrt and shows on Keenetic
    appStore.setState({ meta: { edition: 'full', platform: { is_keenetic: false, kind: 'openwrt' } } });
    const dnsOpenwrt = mount(<SettingsTabView navKey="settings:dns" />);
    const netOpenwrt = mount(<SettingsTabView navKey="settings:network" />);
    await flushPromises();
    expect(dnsOpenwrt.querySelector('[data-field-key="_keenetic_rci_token"]')).toBeNull();
    expect(netOpenwrt.querySelector('[data-field-key="keenetic_policy_mode"]')).toBeNull();

    appStore.setState({ meta: { edition: 'full', platform: { is_keenetic: true, kind: 'keenetic' } } });
    const dnsKeenetic = mount(<SettingsTabView navKey="settings:dns" />);
    const netKeenetic = mount(<SettingsTabView navKey="settings:network" />);
    await flushPromises();
    expect(dnsKeenetic.querySelector('[data-field-key="_keenetic_rci_token"]')).not.toBeNull();
    expect(netKeenetic.querySelector('[data-field-key="keenetic_policy_mode"]')).not.toBeNull();

    // UpdatesView edition switch preflight & version picker
    vi.spyOn(endpoints.updates, 'check').mockResolvedValue({
      ok: true,
      components: [
        {
          id: 'tachyon',
          name: 'Tachyon',
          version: '2.0.5-beta.9',
          latest: '2.0.5-beta.9',
          current_sha: 'aaaaaaa',
          latest_sha: 'bbbbbbb',
          status: 'outdated_same_release',
          can_rollback: true,
        },
        {
          id: 'tachyon-core',
          name: 'Tachyon Core',
          version: '0.4.4',
          latest: '0.4.5',
          status: 'outdated',
          can_rollback: false,
        },
      ],
    });
    vi.spyOn(endpoints.updates, 'safeUpdateStatus').mockResolvedValue({
      ok: true,
      pending: false,
      safe_update_enabled: false,
      safe_update_confirm_mins: 10,
      remaining_secs: 0,
    });
    const preflightSpy = vi.spyOn(endpoints.updates, 'editionPreflight').mockResolvedValue({
      ok: true,
      warnings: ['Telegram bot will be paused in Light edition'],
    });
    const releasesSpy = vi.spyOn(endpoints.components, 'releases').mockResolvedValue([
      { tag: 'v0.4.5', version: '0.4.5', prerelease: false, body: '- Fix routing' },
    ]);
    vi.spyOn(endpoints.config, 'saveSettings').mockResolvedValue({ ok: true });

    const updRoot = mount(
      <>
        <UpdatesView navKey="updates" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises(10);
    expect(updRoot.textContent).toContain('aaaaaaa');
    expect(updRoot.textContent).toContain('bbbbbbb');
    expect(updRoot.querySelector('[data-safe-update-toggle]')).not.toBeNull();
    expect(updRoot.querySelector('[data-safe-update-window]')).not.toBeNull();

    const lightSwitchBtn = updRoot.querySelector('[data-edition-switch-btn="light"]') as HTMLButtonElement;
    act(() => {
      lightSwitchBtn.click();
    });
    await flushPromises(6);
    expect(preflightSpy).toHaveBeenCalledWith('light', true);
    expect(document.body.textContent).toContain('Telegram bot will be paused');

    closeAllModals();
    const versionsBtn = updRoot.querySelector('[data-versions-btn="tachyon-core"]') as HTMLButtonElement;
    act(() => {
      versionsBtn.click();
    });
    await flushPromises(6);
    expect(releasesSpy).toHaveBeenCalled();
    expect(document.body.textContent).toContain('v0.4.5');

    // TelegramView depends gating & distinct '' vs 'direct' bot_proxy_section
    vi.spyOn(endpoints.telegram, 'status').mockResolvedValue({ ok: true, running: false, configured: false });
    draftStore.setField('telegram', 'enabled', false);
    const tgOff = mount(<TelegramView navKey="telegram" />);
    await flushPromises();
    expect(tgOff.querySelector('#ty-field-bot_token')).not.toBeNull();
    expect(tgOff.querySelector('#ty-field-poll_interval')).toBeNull();

    draftStore.setField('telegram', 'enabled', true);
    const tgOn = mount(<TelegramView navKey="telegram" />);
    await flushPromises();
    const proxySel = tgOn.querySelector('#ty-field-bot_proxy_section') as HTMLSelectElement;
    expect(proxySel).not.toBeNull();
    const optVals = Array.from(proxySel.options).map((o) => o.value);
    expect(optVals).toContain('');
    expect(optVals).toContain('direct');
    expect(optVals).toContain('fallback_socks');
    expect(tgOn.textContent).not.toContain('PID:');
  });

  it('matches real Rust contracts for component job polling, routing profiles, hidden_tabs, safeUpdate errors, keenetic has_token, ipv6 interfaces, DERP/recovery counts, and smart_detect section_label', async () => {
    // 1. UpdateProgressModal polls endpoints.components.jobStatus + jobLog for comp-* jobs
    const jobStatusSpy = vi.spyOn(endpoints.components, 'jobStatus').mockResolvedValue({
      running: false,
      completed: true,
      success: false,
      phase: 'install',
      status: 'failed',
      exit_code: 1,
      error: 'checksum mismatch',
    });
    const jobLogSpy = vi.spyOn(endpoints.components, 'jobLog').mockResolvedValue({
      success: true,
      log: 'downloading...\nchecksum failed\n',
      offset: 31,
    });
    const monJobsSpy = vi.spyOn(endpoints.monitoring, 'jobs');
    mount(<ModalHost />);
    act(() => {
      openUpdateProgressModal({
        component: 'tachyon-core',
        action: 'install v0.4.5',
        jobId: 'comp-core-install-1',
        useComponentJobStatus: true,
      });
    });
    await flushPromises(10);
    expect(jobStatusSpy).toHaveBeenCalledWith('comp-core-install-1');
    expect(jobLogSpy).toHaveBeenCalledWith('comp-core-install-1', 0);
    expect(monJobsSpy).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain('checksum mismatch');
    expect(document.body.textContent).toContain('checksum failed');
    closeAllModals();

    // 2. RoutingProfilesWidget uses canonical trigger_mode=wan_backup & kick_connections=affected
    vi.spyOn(endpoints.routingProfiles, 'list').mockResolvedValue({
      ok: true,
      active_profile: '',
      profiles: [],
    });
    const rpSaveSpy = vi.spyOn(endpoints.routingProfiles, 'save').mockResolvedValue({ ok: true });
    const rpRoot = mount(<RoutingProfilesWidget />);
    await flushPromises();
    const backupBtn = Array.from(rpRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Резервный WAN'),
    ) as HTMLButtonElement;
    act(() => {
      backupBtn.click();
    });
    await flushPromises();
    const savedProfile = (rpSaveSpy.mock.calls[0][0] as { profiles: Array<Record<string, unknown>> }).profiles[0];
    expect(savedProfile.trigger_mode).toBe('wan_backup');
    expect(savedProfile.kick_connections).toBe('affected');

    // 3. ComponentsVisibilityWidget strictly contains Tachyon & Tachyon Core (fixed: true)
    const compRoot = mount(<ComponentsVisibilityWidget />);
    const compText = compRoot.textContent ?? '';
    expect(compText).toContain('Tachyon');
    expect(compText).toContain('Tachyon Core');
    expect(compText).not.toContain('FPTN');
    expect(compText).not.toContain('Direct Bypass');
    expect(compText).not.toContain('TorrServer Direct');

    // 4. UpdatesView strictly renders 2 components, ignores legacy extras, shows preflight warn, core mismatch, and preserved_full_config
    appStore.setState({ edition: 'light', status: { ok: true, core_edition: 'full' } });
    vi.spyOn(endpoints.updates, 'check').mockResolvedValue({
      ok: true,
      components: [
        { id: 'tachyon', name: 'Tachyon', version: '2.0.5-beta.8', status: 'latest' },
        { id: 'fptn', name: 'FPTN', version: 'не установлен', latest: '0.3.2' },
        { id: 'direct_bypass', name: 'Direct Bypass', version: 'встроен', latest: 'встроен' },
        { id: 'torrserver_direct', name: 'TorrServer Direct', version: 'выключен', latest: 'встроен' },
      ],
    });
    vi.spyOn(endpoints.updates, 'safeUpdateStatus').mockResolvedValue({
      ok: true,
      pending: false,
      safe_update_enabled: true,
      safe_update_confirm_mins: 10,
      preflight: {
        ready: false,
        errors: ['Insufficient disk space'],
        warnings: ['Low RAM'],
      },
    });
    vi.spyOn(endpoints.updates, 'editionPreflight').mockResolvedValue({
      success: true,
      current_core_edition: 'full',
      preserved_full_config: {
        has_preserved: true,
        servers: 2,
        telegram_enabled: true,
        hosts_lists: 3,
        warp_auto_sources: 1,
      },
    });
    vi.spyOn(endpoints.core, 'status').mockResolvedValue({
      ok: true,
      core_edition: '',
    });
    const updRoot = mount(<UpdatesView navKey="updates" />);
    await flushPromises(10);
    expect(updRoot.querySelectorAll('[data-component-card]').length).toBe(2);
    expect(updRoot.textContent).not.toContain('FPTN');
    expect(updRoot.textContent).not.toContain('Direct Bypass');
    expect(updRoot.textContent).not.toContain('TorrServer Direct');
    expect(updRoot.querySelector('[data-safe-update-errors]')?.textContent).toContain('Insufficient disk space');
    expect(updRoot.querySelector('[data-safe-update-warnings]')?.textContent).toContain('Low RAM');

    // When safe_update_enabled is false, preflight warnings must stay hidden
    vi.spyOn(endpoints.updates, 'safeUpdateStatus').mockResolvedValue({
      ok: true,
      pending: false,
      safe_update_enabled: false,
      safe_update_confirm_mins: 10,
      preflight: {
        ready: true,
        errors: [],
        warnings: ["предыдущий резервный комплект 'tachyon-core' отсутствует и будет создан перед установкой"],
      },
    });
    const updDisabledRoot = mount(<UpdatesView navKey="updates" />);
    await flushPromises(10);
    expect(updDisabledRoot.querySelector('[data-safe-update-warnings]')).toBeNull();
    expect(updRoot.textContent).toContain('Ядро: Full');
    expect(updRoot.textContent).toContain('Переключить ядро на Full');
    expect(updRoot.textContent).toContain('Telegram');
    expect(updRoot.textContent).toContain('списки hosts: 3');
    expect(updRoot.textContent).toContain('источники WARP Auto: 1');

    // 5. KeeneticRciWidget reads has_token
    vi.spyOn(endpoints.keenetic, 'rciTokenStatus').mockResolvedValue({
      ok: true,
      keenetic: true,
      has_token: true,
      valid: true,
    });
    const rciRoot = mount(<KeeneticRciWidget />);
    await flushPromises();
    expect(rciRoot.textContent).toContain('Токен настроен и проверен');

    // 6. Ipv6SummaryWidget reads global prefixes from /api/network/interfaces
    vi.spyOn(endpoints.devices, 'networkInterfaces').mockResolvedValue({
      ok: true,
      interfaces: [
        {
          interface: 'wan6',
          'ipv6-address': [
            { address: 'fe80::1', mask: 64 },
            { address: '2001:db8:1234::1', mask: 56 },
          ],
        },
      ],
    });
    const v6Root = mount(<Ipv6SummaryWidget />);
    await flushPromises();
    expect(v6Root.textContent).toContain('2001:db8:1234::1/56');
    expect(v6Root.textContent).not.toContain('fe80::1');

    // 7. WebRtcStunWidget sums ipv4_count + ipv6_count
    vi.spyOn(endpoints.webrtc, 'list').mockResolvedValue({
      ok: true,
      exceptions: [],
      derp: { present: true, ipv4_count: 14, ipv6_count: 6, updated_at: 1730000000 },
    });
    const stunRoot = mount(<WebRtcStunWidget />);
    await flushPromises();
    expect(stunRoot.textContent).toContain('База DERP: 20 CIDR');

    // 8. RecoveryBundleWidget reads checked_files
    vi.spyOn(endpoints.diagnostics, 'verifyRecovery').mockResolvedValue({
      ok: true,
      valid: true,
      checked_files: 3,
      errors: [],
    });
    const recRoot = mount(<RecoveryBundleWidget />);
    const fileInput = recRoot.querySelector('input[type="file"]') as HTMLInputElement;
    const fakeFile = { text: () => Promise.resolve('{"schema_version":1}') } as unknown as File;
    Object.defineProperty(fileInput, 'files', { value: [fakeFile], configurable: true });
    await act(async () => {
      fileInput.dispatchEvent(new Event('change', { bubbles: true }));
      await Promise.resolve();
    });
    await flushPromises();
    expect(recRoot.textContent).toContain('(3)');

    // 9. SmartDetectDomainsWidget renders section_label
    vi.spyOn(endpoints.smartDetect, 'status').mockResolvedValue({
      ok: true,
      detected_domains: [{ domain: 'label.example', section_id: 'sec_1', section_label: 'Стриминг' }],
    });
    const sdRoot = mount(<SmartDetectDomainsWidget />);
    await flushPromises();
    expect(sdRoot.textContent).toContain('Стриминг');
  });

  it('DashboardLayoutWidget normalizes legacy preset alias (ops -> noc_analytics)', async () => {
    draftStore.resetDraft();
    appStore.setState({
      uiPrefs: {
        dashboard_layout: {
          preset: 'ops',
          widgets: [{ id: 'kpi', enabled: true, width: 'full', view: 'glass_telemetry' }],
        },
      },
    });
    const root = mount(<DashboardLayoutWidget />);
    await flushPromises();

    const nocBtn = root.querySelector('[data-dashboard-preset-btn="noc_analytics"]') as HTMLButtonElement;
    expect(nocBtn).not.toBeNull();
    expect(nocBtn.classList.contains('is-active')).toBe(true);
    expect(nocBtn.getAttribute('aria-pressed')).toBe('true');
  });

  it('matches Wave 3 parity: pinned settings:navigation, 18 themes copy, Updates 3-block order, Telegram notify descs', async () => {
    const { getVisibleNavItems } = await import('../../shell/navConfig');
    const ordered = getVisibleNavItems('full', { edition: 'full', tg_bot: true }, {
      tab_order: ['settings_dns', 'settings_network', 'updates', 'settings_advanced'],
    });
    const sysKeys = ordered.filter((i) => i.parentMenu === 'system').map((i) => i.key);
    expect(sysKeys[0]).toBe('settings:navigation');

    const navSchema = ALL_SETTINGS_SCHEMAS.navigation;
    const themeField = navSchema.find((f) => f.uciKey === '_ui_theme_widget');
    expect(themeField?.descRu).toContain('19 готовых тем');
    expect(themeField?.descEn).toContain('19 built-in themes');

    vi.spyOn(endpoints.updates, 'check').mockResolvedValue({
      ok: true,
      components: [{ id: 'tachyon', current_version: '2.0.5-beta.8', latest_version: '2.0.5-beta.8', status: 'latest' }],
    });
    vi.spyOn(endpoints.updates, 'safeUpdateStatus').mockResolvedValue({ ok: true, pending: false });
    vi.spyOn(endpoints.updates, 'editionPreflight').mockResolvedValue({ ok: true });
    const updRoot = mount(<UpdatesView navKey="updates" />);
    await flushPromises(8);
    const safePanel = updRoot.querySelector('#tachyon-safe-update-panel');
    const compList = updRoot.querySelector('#tachyon_updates-components');
    const editionBar = updRoot.querySelector('#tachyon_updates-edition-card');
    expect(safePanel && compList && editionBar).toBeTruthy();
    expect(Boolean(safePanel!.compareDocumentPosition(compList!) & Node.DOCUMENT_POSITION_FOLLOWING)).toBe(true);
    expect(Boolean(compList!.compareDocumentPosition(editionBar!) & Node.DOCUMENT_POSITION_FOLLOWING)).toBe(true);
    expect(updRoot.textContent).not.toContain('Обновить списки (.trs)');

    vi.spyOn(endpoints.telegram, 'status').mockResolvedValue({ ok: true, running: false, configured: false });
    draftStore.setField('telegram', 'enabled', true);
    const tgRoot = mount(<TelegramView navKey="telegram" />);
    await flushPromises();
    expect(tgRoot.querySelector('[data-field-key="notify_server_switch"]')).not.toBeNull();
    expect(tgRoot.textContent).toContain('Переключение сервера');
    expect(tgRoot.textContent).toContain('переключается на другой сервер');
  });

  it('Wave 2 parity: VersionPicker channel/custom tag, Telegram bare hours, capability+entware gating, clash_mode combobox, UpdateLists modal', async () => {
    // 1. clash_mode is a combobox supporting custom slugs
    const advRoot = mount(<SettingsTabView navKey="settings:advanced" />);
    await flushPromises();
    const clashInput = advRoot.querySelector('#ty-field-clash_mode') as HTMLInputElement;
    expect(clashInput).not.toBeNull();
    expect(clashInput.tagName).toBe('INPUT');
    expect(clashInput.getAttribute('role')).toBe('combobox');
    act(() => clashInput.focus());
    await flushPromises();
    const clashOpts = Array.from(advRoot.querySelectorAll('[role="option"] .ty-combobox__opt-label')).map((el) => el.textContent?.trim());
    expect(clashOpts).toEqual(expect.arrayContaining(['rule', 'global', 'direct']));

    // 2. entware_dns_mode/port hidden on non-Entware OpenWrt
    appStore.setState({ meta: null, bootstrap: { ok: true, platform: { is_entware: false } } as never });
    const dnsNonEntware = mount(<SettingsTabView navKey="settings:dns" />);
    await flushPromises();
    expect(dnsNonEntware.querySelector('[data-field-key="entware_dns_mode"]')).toBeNull();
    expect(dnsNonEntware.querySelector('[data-field-key="entware_dns_port"]')).toBeNull();

    // 3. capability gating hides _tachyon_stream_panel when stream=false
    appStore.setState({
      edition: 'full',
      capabilities: { stream: false, tv_skip: true },
    });
    const svcRoot = mount(<SettingsTabView navKey="settings:services" />);
    await flushPromises();
    expect(svcRoot.querySelector('[data-field-key="_tachyon_stream_panel"]')).toBeNull();
    expect(svcRoot.querySelector('[data-field-key="_tachyon_tv_skip_panel"]')).not.toBeNull();

    // 4. TelegramView accepts bare hour "23" and "7"
    vi.spyOn(endpoints.telegram, 'status').mockResolvedValue({ ok: true, running: false, configured: true });
    draftStore.setField('telegram', 'enabled', true);
    draftStore.setField('telegram', 'quiet_hours_enabled', true);
    draftStore.setField('telegram', 'quiet_hours_start', '23');
    draftStore.setField('telegram', 'quiet_hours_end', '7');
    const tgRoot = mount(<TelegramView navKey="telegram" />);
    await flushPromises();
    expect(tgRoot.querySelector('[data-field-key="quiet_hours_start"] [role="alert"]')).toBeNull();
    expect(tgRoot.querySelector('[data-field-key="quiet_hours_end"] [role="alert"]')).toBeNull();
    expect(tgRoot.querySelector('[data-field-key="_test_telegram_connection"]')).not.toBeNull();

    // 5. VersionPickerModal has channel select, custom tag input, and count=5 pagination
    const releasesSpy = vi.spyOn(endpoints.components, 'releases').mockResolvedValue([
      { tag: 'v2.0.5-beta.8', version: '2.0.5-beta.8', prerelease: true },
    ]);
    vi.spyOn(endpoints.updates, 'check').mockResolvedValue({
      ok: true,
      components: [{ id: 'tachyon', version: '2.0.5-beta.8', latest: '2.0.5-beta.8', status: 'latest' }],
    });
    vi.spyOn(endpoints.updates, 'safeUpdateStatus').mockResolvedValue({ ok: true, pending: false });
    vi.spyOn(endpoints.updates, 'editionPreflight').mockResolvedValue({ ok: true });
    const updRoot = mount(
      <>
        <UpdatesView navKey="updates" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises(6);
    // Up-to-date component does not show primary Update button
    expect(updRoot.querySelector('[data-install-btn="tachyon"]')).toBeNull();
    const verBtn = updRoot.querySelector('[data-versions-btn="tachyon"]') as HTMLButtonElement;
    act(() => verBtn.click());
    await flushPromises(6);
    expect(releasesSpy).toHaveBeenCalledWith(expect.objectContaining({ component: 'tachyon', count: 5, page: 1 }));
    expect(document.body.querySelector('[data-version-picker-channel]')).not.toBeNull();
    expect(document.body.querySelector('[data-version-picker-custom-tag]')).not.toBeNull();
  });

  it('Round 1 regressions: UpdateProgressModal single onComplete, sequential Update All (core before tachyon), rollback unwrap, nested list update message', async () => {
    const { openUpdateProgressModal } = await import('./UpdateProgressModal');
    const { UpdateListsNowWidget } = await import('./widgets/SystemWidgets');

    // 1. UpdateProgressModal fires onComplete ONCE even when job status updates targetVersion & targetSha
    const onCompleteSpy = vi.fn();
    let statusCalls = 0;
    vi.spyOn(endpoints.components, 'jobStatus').mockImplementation(async () => {
      statusCalls += 1;
      if (statusCalls === 1) {
        return {
          success: true,
          running: true,
          completed: false,
          phase: 'downloading',
          latest_version: '2.0.6',
          latest_sha: '1234567abcdef',
          message: 'Downloading…',
        };
      }
      return {
        success: true,
        running: false,
        completed: true,
        status: 'completed',
        phase: 'completed',
        latest_version: '2.0.6',
        latest_sha: '1234567abcdef',
        message: 'Updated!',
      };
    });
    vi.spyOn(endpoints.components, 'jobLog').mockResolvedValue({ log: 'line\n', offset: 5 });

    vi.useFakeTimers();
    try {
      const host = mount(<ModalHost />);
      act(() => {
        openUpdateProgressModal({
          component: 'tachyon-core',
          componentTitle: 'Tachyon Core',
          action: 'install',
          jobId: 'comp-tachyon-core-install-1',
          useComponentJobStatus: true,
          currentVersion: '0.4.4',
          onComplete: onCompleteSpy,
        });
      });
      await vi.advanceTimersByTimeAsync(100);
      expect(host.querySelector('[data-update-version-badge]')?.textContent).toContain('2.0.6');
      expect(onCompleteSpy).toHaveBeenCalledTimes(0);

      await vi.advanceTimersByTimeAsync(1300);
      expect(onCompleteSpy).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(2500);
      expect(onCompleteSpy).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
      closeAllModals();
    }

    // 2. handleUpdateAll runs tachyon-core strictly BEFORE tachyon and awaits completion
    const order: string[] = [];
    vi.spyOn(endpoints.updates, 'check').mockResolvedValue({
      ok: true,
      components: [
        { id: 'tachyon', version: '2.0.5', latest: '2.0.6', status: 'outdated', backup_version: '2.0.4', can_rollback: true },
        { id: 'tachyon-core', version: '0.4.4', latest: '0.4.5', status: 'outdated' },
      ],
    });
    vi.spyOn(endpoints.updates, 'safeUpdateStatus').mockResolvedValue({ ok: true, pending: false });
    vi.spyOn(endpoints.updates, 'editionPreflight').mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.components, 'action').mockImplementation(async (payload) => {
      const comp = String(payload.component);
      const actName = String(payload.action);
      if (actName === 'rollback') {
        return {
          ok: true,
          success: true,
          result: { ok: true, result: { message: 'Восстановлен бэкап 2.0.4' } },
        };
      }
      order.push(comp);
      return { ok: true, success: true, result: { ok: true, message: `${comp} updated` } };
    });

    const updRoot = mount(
      <>
        <UpdatesView navKey="updates" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises(8);
    const updateAllBtn = Array.from(updRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Обновить всё'),
    ) as HTMLButtonElement;
    expect(updateAllBtn).toBeDefined();
    act(() => updateAllBtn.click());
    await flushPromises(10);
    expect(order).toEqual(['tachyon-core', 'tachyon']);

    // 3. Rollback unwraps nested result.result.message
    closeAllModals();
    const moreBtn = updRoot.querySelector('[data-component-card="tachyon"] button[aria-label]') as HTMLButtonElement;
    act(() => moreBtn.click());
    await flushPromises(4);
    const rollbackBtn = Array.from(updRoot.querySelectorAll('.tachyon_updates-menu__item')).find((b) =>
      b.textContent?.includes('Откатить (2.0.4)'),
    ) as HTMLButtonElement;
    expect(rollbackBtn).toBeDefined();
    act(() => rollbackBtn.click());
    await flushPromises(4);
    const confirmRollbackBtn = Array.from(document.querySelectorAll('.ty-modal button')).find((b) =>
      b.textContent?.trim() === 'Откатить',
    ) as HTMLButtonElement;
    expect(confirmRollbackBtn).toBeDefined();
    act(() => confirmRollbackBtn.click());
    await flushPromises(10);
    expect(document.body.textContent).toContain('Восстановлен бэкап 2.0.4');

    // 4. ListUpdateProgressBody reads nested result.message on sync completion
    closeAllModals();
    vi.spyOn(endpoints.updates, 'updateLists').mockResolvedValue({
      ok: true,
      result: { message: 'Синхронизировано списков: 14' },
    });
    const listsHost = mount(
      <>
        <UpdateListsNowWidget />
        <ModalHost />
        <ToastHost />
      </>,
    );
    const listsBtn = listsHost.querySelector('button') as HTMLButtonElement;
    act(() => listsBtn.click());
    await flushPromises(8);
    expect(document.body.textContent).toContain('Синхронизировано списков: 14');
  });

  it('Wave 3 parity: verbatim ru.po labels, tachyon.yaml default, DNS items above dropdown, PanelAuth, Telegram order, and UpdatesView beta.8 classes', async () => {
    const labelOf = (tab: SettingsSubTab, uciKey: string) =>
      ALL_SETTINGS_SCHEMAS[tab].find((f) => f.uciKey === uciKey)?.labelRu;

    expect(labelOf('navigation', 'router_name')).toBe('Название роутера');
    expect(labelOf('dns', '_dns_speed_test')).toBe('Проверка скорости DNS');
    expect(labelOf('dns', 'dns_server')).toBe('DNS-серверы');
    expect(
      ALL_SETTINGS_SCHEMAS.dns
        .find((f) => f.uciKey === 'dns_type')
        ?.options?.find((o) => o.value === 'doh')?.labelRu,
    ).toBe('DNS через HTTPS (DoH)');
    expect(labelOf('network', 'ipv6_mode')).toBe('Режим IPv6');
    expect(labelOf('services', 'disable_quic')).toBe('Отключить QUIC');
    expect(labelOf('updates', 'list_update_enabled')).toBe('Включить обновление списков');
    expect(labelOf('ai', '_watchdog_status')).toBe('Статус Watchdog');
    expect(labelOf('advanced', 'dont_touch_dhcp')).toBe('Не трогайте мой DHCP!');
    expect(labelOf('advanced', '_snapshots')).toBe('Снапшоты конфигурации');

    // advanced.ts defaults to /etc/tachyon/tachyon.yaml
    const configPathSpec = ALL_SETTINGS_SCHEMAS.advanced.find((f) => f.uciKey === 'config_path');
    expect(configPathSpec?.defaultValue).toBe('/etc/tachyon/tachyon.yaml');
    expect(configPathSpec?.options?.[0]?.labelRu).toBe('Flash (/etc/tachyon/tachyon.yaml)');
    expect(configPathSpec?.options?.every((o) => o.value.endsWith('.yaml'))).toBe(true);

    seedBaseStore({ core_config_path: '/etc/tachyon-core/config.json' });
    const advRoot = mount(<SettingsTabView navKey="settings:advanced" />);
    await flushPromises();
    const cfgSelect = advRoot.querySelector('#ty-field-core_config_path') as HTMLSelectElement;
    expect(cfgSelect?.value).toBe('/etc/tachyon/tachyon.yaml');

    // SchemaForm renders selected DNS items ABOVE .tachyon-ms dropdown trigger in BOTH simple and advanced modes
    vi.spyOn(endpoints.dns, 'speedTestStatus').mockResolvedValue({
      ok: true,
      id: '',
      running: false,
      domains: TWELVE_DOMAINS,
      results: [],
    });
    for (const mode of ['simple', 'advanced'] as const) {
      appStore.setState({ uiMode: mode });
      const dnsRoot = mount(<SettingsTabView navKey="settings:dns" />);
      await flushPromises();
      for (const key of ['dns_servers', 'bootstrap_dns_servers', 'dns_fallback_servers']) {
        const wrap = dnsRoot.querySelector(`[data-field-key="${key}"] .ty-dynlist`);
        expect(wrap, `Missing dynlist wrapper for ${key} (${mode})`).not.toBeNull();
        const children = Array.from(wrap!.children);
        const firstItemIdx = children.findIndex((el) => el.classList.contains('ty-dynlist__item'));
        const msIdx = children.findIndex((el) => el.classList.contains('tachyon-ms'));
        expect(firstItemIdx).toBeGreaterThanOrEqual(0);
        expect(msIdx).toBeGreaterThan(firstItemIdx);
      }
    }

    // PanelAuthWidget verbatim strings & classes
    vi.spyOn(endpoints.auth, 'status').mockResolvedValue({
      ok: true,
      auth_enabled: true,
      auth_mode: 'luci',
      username: 'root',
    });
    const authRoot = mount(<PanelAuthWidget />);
    await flushPromises();
    expect(authRoot.querySelector('.tachyon-auth-switch-row')).not.toBeNull();
    expect(authRoot.querySelector('.tachyon-auth-mode-tabs')).not.toBeNull();
    expect(authRoot.querySelector('.tachyon-auth-mode-btn.is-active')?.textContent).toContain(
      'Как в LuCI (по умолчанию)',
    );
    expect(authRoot.textContent).toContain('Требовать вход по логину и паролю');

    // TelegramView inline notify_* order before bot_proxy_section
    vi.spyOn(endpoints.telegram, 'status').mockResolvedValue({
      ok: true,
      running: true,
      configured: true,
    });
    const tgRoot = mount(<TelegramView navKey="telegram" />);
    await flushPromises();
    const tgKeys = Array.from(tgRoot.querySelectorAll('[data-field-key]')).map((el) =>
      el.getAttribute('data-field-key'),
    );
    expect(tgKeys.indexOf('notify_crash')).toBeGreaterThan(tgKeys.indexOf('poll_interval'));
    expect(tgKeys.indexOf('notify_crash')).toBeLessThan(tgKeys.indexOf('bot_proxy_section'));
    expect(tgKeys.indexOf('alert_cooldown_secs')).toBeLessThan(tgKeys.indexOf('bot_proxy_section'));

    // UpdatesView exact beta.8 class names
    vi.spyOn(endpoints.updates, 'check').mockResolvedValue({
      ok: true,
      components: [
        { id: 'tachyon', name: 'Tachyon', version: '2.0.5-beta.8', latest: '2.0.5-beta.9', installed: true },
        { id: 'tachyon-core', name: 'Tachyon Core', version: '1.9.0', latest: '1.9.0', installed: true },
      ],
    });
    vi.spyOn(endpoints.updates, 'safeUpdateStatus').mockResolvedValue({ ok: true, pending: false });
    const updRoot = mount(<UpdatesView navKey="updates" />);
    await flushPromises(8);
    expect(updRoot.querySelector('.tachyon_updates-row__name')?.textContent).toBe('Tachyon');
    expect(updRoot.querySelector('.tachyon_updates-status-dot')).not.toBeNull();
    expect(updRoot.querySelector('.tachyon_updates-channel-select')).not.toBeNull();
    expect(updRoot.querySelector('.tachyon_updates-menu-trigger')).not.toBeNull();
  });

  it('Wave 7 parity: silent DNS 404, CIDR/PAT/HH:MM/JSON/URL validators, Watchdog RU, PanelAuth, Recovery valid:false, mwan3 & AdaptiveCheckpoint', async () => {
    // 1. Silent DNS speed-test 404 on mount must not show error text
    vi.spyOn(endpoints.dns, 'speedTestStatus').mockRejectedValue(new Error('not found'));
    const dnsSilentRoot = mount(<SettingsTabView navKey="settings:dns" />);
    await flushPromises();
    expect(dnsSilentRoot.textContent).not.toContain('not found');

    // 2. Schema validators
    const fakeip4 = ALL_SETTINGS_SCHEMAS.dns.find((f) => f.uciKey === 'fakeip_inet4_range')!;
    expect(fakeip4.validate?.('bad-cidr', {})).not.toBe(true);
    expect(fakeip4.validate?.('172.19.0.0/24', { tun_inet4: '172.19.0.1/30' })).not.toBe(true);
    expect(fakeip4.validate?.('198.18.0.0/15', { tun_inet4: '172.19.0.1/30' })).toBe(true);

    const tun4 = ALL_SETTINGS_SCHEMAS.network.find((f) => f.uciKey === 'tun_inet4')!;
    expect(tun4.validate?.('198.18.0.1/30', { fakeip_inet4_range: '198.18.0.0/15' })).not.toBe(true);

    const ghTok = ALL_SETTINGS_SCHEMAS.updates.find((f) => f.uciKey === 'github_token')!;
    expect(ghTok.validate?.('bad', {})).not.toBe(true);
    expect(ghTok.validate?.('[REDACTED]', {})).toBe(true);
    expect(ghTok.validate?.('ghp_' + 'a'.repeat(36), {})).toBe(true);

    const winStart = ALL_SETTINGS_SCHEMAS.updates.find((f) => f.uciKey === 'component_auto_update_window_start')!;
    expect(winStart.validate?.('25:99', {})).not.toBe(true);
    expect(winStart.validate?.('04:30', {})).toBe(true);

    const latUrl = ALL_SETTINGS_SCHEMAS.updates.find((f) => f.uciKey === 'latency_test_url')!;
    expect(latUrl.type).toBe('combobox');
    expect(latUrl.validate?.('ftp://bad', {})).not.toBe(true);

    const desyncExtra = ALL_SETTINGS_SCHEMAS.services.find((f) => f.uciKey === 'desync_extra')!;
    expect(desyncExtra.validate?.('[1,2]', {})).not.toBe(true);
    expect(desyncExtra.validate?.('{"repeats":2}', {})).toBe(true);

    const cachePath = ALL_SETTINGS_SCHEMAS.advanced.find((f) => f.uciKey === 'cache_path')!;
    expect(cachePath.type).toBe('combobox');
    expect(cachePath.validate?.('relative/cache.db', {})).not.toBe(true);
    expect(cachePath.validate?.('/tmp/tachyon-core/cache.db', {})).toBe(true);

    const yacdKey = ALL_SETTINGS_SCHEMAS.services.find((f) => f.uciKey === 'yacd_secret_key')!;
    expect(
      yacdKey.validate?.('', { enable_yacd: true, enable_yacd_wan_access: true }, {
        sections: [],
        interfaces: [],
        clashUiUrl: '',
        uiMode: 'simple',
      }),
    ).toBe(true);

    // 3. TabsOrderWidget, DashboardLayoutWidget section 3, ComponentsVisibilityWidget subtitles
    const tabsRoot = mount(<TabsOrderWidget />);
    expect(tabsRoot.textContent).toContain('Обзор');
    expect(tabsRoot.textContent).toContain('Сбросить порядок по умолчанию');
    expect(tabsRoot.textContent).toContain('1.');
    const dlRoot = mount(<DashboardLayoutWidget />);
    expect(dlRoot.querySelector('[data-dashboard-section-types]')).not.toBeNull();
    expect(dlRoot.textContent).toContain('3. Отображаемые типы секций маршрутизации');
    const compVisRoot = mount(<ComponentsVisibilityWidget />);
    expect(compVisRoot.textContent).toContain('Панель управления и фоновые службы оркестратора');

    // 4. PanelAuthWidget custom badge includes username and handles supported: false
    vi.spyOn(endpoints.auth, 'status').mockResolvedValueOnce({
      ok: true,
      supported: true,
      auth_enabled: true,
      auth_mode: 'custom',
      username: 'opsadmin',
    });
    const authCustom = mount(<PanelAuthWidget />);
    await flushPromises();
    expect(authCustom.querySelector('[data-panel-auth-badge]')?.textContent).toContain('(opsadmin)');

    vi.spyOn(endpoints.auth, 'status').mockResolvedValueOnce({
      ok: true,
      supported: false,
    });
    const authUnsupported = mount(<PanelAuthWidget />);
    await flushPromises();
    expect(authUnsupported.querySelector('[data-panel-auth-badge]')?.textContent).toContain('Встроен в LuCI');

    // 5. WatchdogWidget localized mode, backoffs, colon spacing
    const { WatchdogWidget, AdaptiveCheckpointWidget } = await import('./widgets/SystemWidgets');
    vi.spyOn(endpoints.diagnostics, 'selfHealStatus').mockResolvedValue({
      ok: true,
      running: true,
      mode: 'safe_auto',
      last_action: 'L1:reset_outbound_pool',
      active_backoffs: [{ target: 'wg0' }],
    });
    const wdRoot = mount(<WatchdogWidget />);
    await flushPromises();
    expect(wdRoot.textContent).toContain('Безопасное автовосстановление');
    expect(wdRoot.textContent).toContain('L1: reset_outbound_pool');
    expect(wdRoot.textContent).toContain('Паузы (backoff): 1');

    // 6. AdaptiveCheckpointWidget disables Save now when mount_valid === false
    vi.spyOn(endpoints.diagnostics, 'desyncCheckpointStatus').mockResolvedValue({
      ok: true,
      mount_valid: false,
      mount_error: 'USB not mounted',
      generations: [],
      core: { schema_version: 2 },
    });
    const cpRoot = mount(<AdaptiveCheckpointWidget />);
    await flushPromises();
    const saveCpBtn = Array.from(cpRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Сохранить сейчас'),
    ) as HTMLButtonElement;
    expect(saveCpBtn.disabled).toBe(true);
    expect(cpRoot.textContent).toContain('schema v2');

    // 7. RecoveryBundleWidget rejects valid: false
    vi.spyOn(endpoints.diagnostics, 'verifyRecovery').mockResolvedValue({
      ok: true,
      valid: false,
      errors: [],
    });
    const recBad = mount(<RecoveryBundleWidget />);
    const recInput = recBad.querySelector('input[type="file"]') as HTMLInputElement;
    Object.defineProperty(recInput, 'files', {
      value: [{ text: () => Promise.resolve('{}') } as unknown as File],
      configurable: true,
    });
    await act(async () => {
      recInput.dispatchEvent(new Event('change', { bubbles: true }));
      await Promise.resolve();
    });
    await flushPromises();
    expect(recBad.querySelector('.tachyon-auth-error')).not.toBeNull();

    // 8. RoutingProfilesWidget active strip, Return to Auto, and mwan3 hook button
    vi.spyOn(endpoints.routingProfiles, 'list').mockResolvedValue({
      ok: true,
      active_profile: 'wl_1',
      mode: 'manual',
      profiles: [{ id: 'wl_1', name: 'Белые списки', enabled: true }],
      mwan3: { installed: true, running: true, hook_installed: false },
    });
    const mwanSpy = vi.spyOn(endpoints.routingProfiles, 'mwan3Hook').mockResolvedValue({
      ok: true,
      mwan3: { installed: true, running: true, hook_installed: true },
    });
    const rpWave7 = mount(<RoutingProfilesWidget />);
    await flushPromises();
    expect(rpWave7.textContent).toContain('Вернуть в Авто');
    const hookBtn = Array.from(rpWave7.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Подключить хук mwan3'),
    ) as HTMLButtonElement;
    expect(hookBtn).toBeDefined();
    act(() => hookBtn.click());
    await flushPromises();
    expect(mwanSpy).toHaveBeenCalledWith({ enabled: true });

    // 9. UpdateProgressModal success banner
    mount(<ModalHost />);
    openUpdateProgressModal({
      component: 'tachyon-core',
      action: 'update',
      result: { ok: true, message: 'Updated OK' },
    });
    await flushPromises();
    expect(document.querySelector('.tachyon-update-modal__success-banner')?.textContent).toContain(
      'Updated OK',
    );
    closeAllModals();

    // 10. Wave 10: inline UiThemeWidget renders full theme grid, mode bar, typography controls, and anim button
    const themeRoot = mount(<UiThemeWidget />);
    expect(themeRoot.querySelector('[data-theme-settings-card]')).not.toBeNull();
    expect(themeRoot.textContent).toContain('Цветовая тема интерфейса');
    expect(themeRoot.textContent).toContain('Активная тема:');
    expect(themeRoot.querySelectorAll('[data-theme-mode-btn]').length).toBe(3);
    expect(themeRoot.querySelector('#tachyon-font-sans-select')).not.toBeNull();
    expect(themeRoot.querySelector('#tachyon-font-mono-select')).not.toBeNull();
    expect(themeRoot.querySelectorAll('[data-font-size-btn]').length).toBe(3);
    expect(themeRoot.querySelector('[data-theme-anim-btn]')).not.toBeNull();
    expect(themeRoot.querySelectorAll('[data-theme-card-id]').length).toBeGreaterThanOrEqual(18);
  });

  it('Wave T14: Обновления и списки rename, Simple-mode Система и бэкап, 6 flipped defaults, PR #903 & #108', async () => {
    const { SETTINGS_TAB_META } = await import('./schemas');
    const { NAV_ITEMS } = await import('../../shell/navConfig');
    expect(SETTINGS_TAB_META.updates.titleRu).toBe('Обновления и списки');
    expect(NAV_ITEMS.find((i) => i.key === 'settings:updates')?.labelRu).toBe('Обновления и списки');

    const defaultOf = (tab: SettingsSubTab, key: string) =>
      ALL_SETTINGS_SCHEMAS[tab].find((f) => f.uciKey === key)?.defaultValue;
    expect(defaultOf('network', 'tun_endpoint_independent_nat')).toBe(false);
    expect(defaultOf('network', 'selector_auto_failover')).toBe(false);
    expect(defaultOf('services', 'enable_yacd')).toBe(false);
    expect(defaultOf('updates', 'component_update_check_enabled')).toBe(false);
    expect(defaultOf('ai', 'enable_rag')).toBe(false);
    expect(defaultOf('advanced', 'section_failover_enabled')).toBe(false);

    // Simple-mode heading for Tab 9 is 'Система и бэкап'
    appStore.setState({ uiMode: 'simple' });
    const advRoot = mount(<SettingsTabView navKey="settings:advanced" />);
    await flushPromises();
    expect(advRoot.querySelector('.card-title')?.textContent?.trim()).toBe('Система и бэкап');
    appStore.setState({ uiMode: 'advanced' });

    // beta.8 parity: tun_endpoint_independent_nat is restricted to tun mode only
    draftStore.setField('settings', 'proxy_mode', 'tproxy');
    const netRoot = mount(<SettingsTabView navKey="settings:network" />);
    await flushPromises();
    expect(netRoot.querySelector('[data-field-key="tun_endpoint_independent_nat"]')).toBeNull();
    act(() => draftStore.setField('settings', 'proxy_mode', 'ebpf'));
    await flushPromises();
    expect(netRoot.querySelector('[data-field-key="tun_endpoint_independent_nat"]')).toBeNull();
    act(() => draftStore.setField('settings', 'proxy_mode', 'tun'));
    await flushPromises();
    expect(netRoot.querySelector('[data-field-key="tun_endpoint_independent_nat"]')).not.toBeNull();
    act(() => draftStore.setField('settings', 'proxy_mode', 'socks'));
    await flushPromises();
    expect(netRoot.querySelector('[data-field-key="tun_endpoint_independent_nat"]')).toBeNull();

    // PR #903: smart_detect_exclude_clients & smart_detect_exclude_ips visible only when smart_detect=true & mode=plus
    draftStore.setField('settings', 'smart_detect', true);
    draftStore.setField('settings', 'smart_detect_mode', 'default');
    const svcRoot = mount(<SettingsTabView navKey="settings:services" />);
    await flushPromises();
    expect(svcRoot.querySelector('[data-field-key="smart_detect_exclude_clients"]')).toBeNull();
    expect(svcRoot.querySelector('[data-field-key="smart_detect_exclude_ips"]')).toBeNull();
    act(() => draftStore.setField('settings', 'smart_detect_mode', 'plus'));
    await flushPromises();
    expect(svcRoot.querySelector('[data-field-key="smart_detect_exclude_clients"]')).not.toBeNull();
    expect(svcRoot.querySelector('[data-field-key="smart_detect_exclude_ips"]')).not.toBeNull();

    // Telegram: fallback_socks option present, bot_token/admin_ids/router_name visible even when bot disabled
    draftStore.setField('telegram', 'enabled', false);
    const tgRoot = mount(<TelegramView navKey="telegram" />);
    await flushPromises();
    expect(tgRoot.querySelector('[data-field-key="bot_token"]')).not.toBeNull();
    expect(tgRoot.querySelector('[data-field-key="admin_ids"]')).not.toBeNull();
    expect(tgRoot.querySelector('[data-field-key="router_name"]')).not.toBeNull();
    act(() => draftStore.setField('telegram', 'enabled', true));
    await flushPromises();
    const proxySelect = tgRoot.querySelector('#ty-field-bot_proxy_section') as HTMLSelectElement;
    expect(Array.from(proxySelect.options).some((o) => o.value === 'fallback_socks')).toBe(true);
  });

  it('RecoveryBundleWidget supports selective YAML export, verify, and selective restore', async () => {
    const bundleSpy = vi.spyOn(endpoints.diagnostics, 'recoveryBundle').mockResolvedValue({
      ok: true,
      yaml: 'schema_version: 1\nformat: yaml\n',
      bundle: { schema_version: 1, files: [{ path: 'config.yaml' }], manifest_sha256: 'abcdef123456' },
    });
    const verifySpy = vi.spyOn(endpoints.diagnostics, 'verifyRecovery').mockResolvedValue({
      ok: true,
      valid: true,
      format: 'yaml',
      checked_files: 1,
      include_secrets: false,
      categories: ['sections', 'conditions'],
      counts: { sections: 3, conditions: 5 },
      errors: [],
    });
    const restoreSpy = vi.spyOn(endpoints.diagnostics, 'restoreRecovery').mockResolvedValue({
      ok: true,
      restored_categories: ['sections'],
    });
    const modalStore = await import('../../store/modalStore');

    const root = mount(<RecoveryBundleWidget />);
    const routesBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Секции и условия'),
    ) as HTMLButtonElement;
    await act(async () => {
      routesBtn.click();
    });
    const downloadBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Скачать YAML'),
    ) as HTMLButtonElement;
    await act(async () => {
      downloadBtn.click();
    });
    await flushPromises();
    expect(bundleSpy).toHaveBeenCalledWith(false, ['sections', 'conditions']);

    const fileInput = root.querySelector('input[type="file"]') as HTMLInputElement;
    const fakeFile = { text: () => Promise.resolve('schema_version: 1\nformat: yaml\n') } as unknown as File;
    Object.defineProperty(fileInput, 'files', { value: [fakeFile], configurable: true });
    await act(async () => {
      fileInput.dispatchEvent(new Event('change', { bubbles: true }));
      await Promise.resolve();
    });
    await flushPromises();
    expect(verifySpy).toHaveBeenCalledWith({ raw: 'schema_version: 1\nformat: yaml\n' });
    expect(root.querySelector('[data-recovery-restore-panel]')).not.toBeNull();
    expect(root.textContent).toContain('(3)');
    expect(root.textContent).toContain('(5)');

    // Uncheck conditions so only sections are restored in merge mode
    const condCb = root.querySelector('[data-recovery-restore-cat="conditions"]') as HTMLInputElement;
    await act(async () => {
      condCb.click();
    });
    const modeSel = root.querySelector('[data-recovery-restore-mode]') as HTMLSelectElement;
    await act(async () => {
      modeSel.value = 'merge';
      modeSel.dispatchEvent(new Event('change', { bubbles: true }));
    });
    const restoreBtn = root.querySelector('[data-recovery-restore-btn]') as HTMLButtonElement;
    await act(async () => {
      restoreBtn.click();
    });
    await flushPromises();
    // Confirm dialog opens via modalStore; click primary confirm button inside modal
    const activeModal = modalStore.getModals().at(-1);
    expect(activeModal).toBeDefined();
    const confirmRoot = mount(<>{activeModal?.content}</>);
    const confirmBtn = confirmRoot.querySelector('.btn-primary') as HTMLButtonElement;
    await act(async () => {
      confirmBtn.click();
    });
    await flushPromises();
    expect(restoreSpy).toHaveBeenCalledWith({
      raw: 'schema_version: 1\nformat: yaml\n',
      categories: ['sections'],
      mode: 'merge',
    });
  });

  it('v2.0.5-beta.8 parity: schemas, interface/section filtering, Watchdog depends, widgets, Transfer Code modals, Diff restore, Adaptive core_supported, ListUpdate close, and Telegram', async () => {
    const {
      KeeneticPolicySelectWidget,
    } = await import('./widgets/NetworkWidgets');
    const { StreamPanelWidget } = await import('./widgets/ServiceWidgets');
    const {
      AdaptiveCheckpointWidget,
      UpdateListsNowWidget,
    } = await import('./widgets/SystemWidgets');

    // 1. SettingsTabView: disabled sections filtered, interfaces filtered (lo/loopback/@*), log_level panic->fatal, dns_type fallback udp
    seedBaseStore({
      dns_type: undefined,
      log_level: 'panic',
      enable_badwan_interface_monitoring: true,
      badwan_monitored_interfaces: ['lan'],
      wan_failover_enabled: true,
      wan_failover_primary: 'wan',
      wan_failover_backup: 'wan2',
      routing_strategy: 'full_tunnel',
    });
    const curState = appStore.getState();
    const mixedSections = [
      { id: 'sec_ok', label: 'Tunnel OK', action: 'proxy', enabled: true },
      { id: 'sec_dis_bool', label: 'Disabled Bool', action: 'proxy', enabled: false },
      { id: 'sec_dis_str', label: 'Disabled Str', action: 'proxy', enabled: '0' },
      { id: 'sec_hosts', label: 'Hosts', action: 'hosts', enabled: true },
    ];
    appStore.setState({
      store: { ...(curState.store ?? {}), sections: mixedSections },
    });

    vi.spyOn(endpoints.devices, 'networkInterfaces').mockResolvedValue({
      interfaces: [
        { name: 'lo' },
        { name: 'loopback' },
        { name: '@wan6' },
        { name: 'br-lan' },
        { name: 'lan' },
        { name: 'wan' },
        { name: 'eth1' },
      ],
      clients: [{ ip: '192.168.1.77', mac: 'AA:BB:CC:DD:EE:77', hostname: 'ps5' }],
    });
    vi.spyOn(endpoints.routingProfiles, 'list').mockResolvedValue({ ok: true, profiles: [] });

    const netRoot = mount(<SettingsTabView navKey="settings:network" />);
    await flushPromises(8);

    const defTunnelOpts = Array.from(
      (netRoot.querySelector('#ty-field-default_tunnel_section') as HTMLSelectElement).options,
    ).map((o) => o.value);
    expect(defTunnelOpts).toContain('sec_ok');
    expect(defTunnelOpts).not.toContain('sec_dis_bool');
    expect(defTunnelOpts).not.toContain('sec_dis_str');
    expect(defTunnelOpts).not.toContain('sec_hosts');

    const wanPrimaryOpts = Array.from(
      (netRoot.querySelector('#ty-field-wan_failover_primary') as HTMLSelectElement).options,
    ).map((o) => o.value);
    expect(wanPrimaryOpts).toContain('wan');
    expect(wanPrimaryOpts).toContain('eth1');
    expect(wanPrimaryOpts).not.toContain('lo');
    expect(wanPrimaryOpts).not.toContain('loopback');
    expect(wanPrimaryOpts).not.toContain('@wan6');
    expect(wanPrimaryOpts).not.toContain('br-lan');

    // badwan_monitored_interfaces preserves saved 'lan' while excluding br-lan/lo/@wan6
    const badwanRow = netRoot.querySelector('[data-field-key="badwan_monitored_interfaces"]')!;
    expect(badwanRow.textContent).toContain('lan');
    expect(badwanRow.textContent).not.toContain('br-lan');

    // game_console_ips gets LAN device choices
    act(() => draftStore.setField('settings', 'game_console_optimizer', true));
    await flushPromises();
    const consoleSpec = ALL_SETTINGS_SCHEMAS.network.find((f) => f.uciKey === 'game_console_ips')!;
    expect(
      consoleSpec.dynamicDynlistChoices?.({
        sections: [],
        interfaces: [],
        clashUiUrl: '',
        lanClients: { '192.168.1.77': '192.168.1.77 — ps5' },
      }),
    ).toEqual({ '192.168.1.77': '192.168.1.77 — ps5' });

    const natSpec = ALL_SETTINGS_SCHEMAS.network.find(
      (f) => f.uciKey === 'tun_endpoint_independent_nat',
    )!;
    expect(natSpec.labelEn).toBe('Endpoint-independent NAT (Full Cone)');

    const advRoot = mount(<SettingsTabView navKey="settings:advanced" />);
    await flushPromises();
    expect((advRoot.querySelector('#ty-field-log_level') as HTMLSelectElement).value).toBe('fatal');

    // dns_type fallback to 'udp' when unset
    const speedStartSpy = vi
      .spyOn(endpoints.dns, 'speedTestStart')
      .mockResolvedValue({ ok: true, id: 'job-udp' });
    vi.spyOn(endpoints.dns, 'speedTestStatus').mockResolvedValue({
      ok: true,
      id: '',
      running: false,
      domains: TWELVE_DOMAINS,
      results: [],
    });
    const dnsRoot = mount(<SettingsTabView navKey="settings:dns" />);
    await flushPromises();
    const runDnsBtn = Array.from(dnsRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Протестировать скорость DNS'),
    ) as HTMLButtonElement;
    act(() => runDnsBtn.click());
    await flushPromises(6);
    expect(speedStartSpy).toHaveBeenCalledWith(expect.objectContaining({ protocol: 'udp' }));

    // 2. Schema validators: dns, services, updates, ai, advanced
    const fallbackDns = ALL_SETTINGS_SCHEMAS.dns.find((f) => f.uciKey === 'dns_fallback_server')!;
    expect(fallbackDns.validate?.(['bad host!'], {})).not.toBe(true);
    expect(fallbackDns.validate?.(['https://1.1.1.1/dns-query'], {})).not.toBe(true);
    expect(fallbackDns.validate?.(['1.1.1.1'], {})).toBe(true);

    const rewriteTtl = ALL_SETTINGS_SCHEMAS.dns.find((f) => f.uciKey === 'dns_rewrite_ttl')!;
    expect(rewriteTtl.min).toBe(0);
    expect(rewriteTtl.validate?.('0', {})).toBe(true);
    expect(rewriteTtl.validate?.('-1', {})).not.toBe(true);

    const fakeipExcl = ALL_SETTINGS_SCHEMAS.dns.find((f) => f.uciKey === 'fakeip_exclude')!;
    expect(fakeipExcl.validate?.(['invalid host!'], {})).not.toBe(true);
    expect(fakeipExcl.validate?.(['example.com', '192.168.0.0/16', 'fe80::/10'], {})).toBe(true);

    const dnsDetour = ALL_SETTINGS_SCHEMAS.dns.find((f) => f.uciKey === 'dns_detour_section')!;
    expect(dnsDetour.validate?.('', { dns_detour_enabled: true })).not.toBe(true);
    expect(dnsDetour.validate?.('sec_ok', { dns_detour_enabled: true })).toBe(true);

    const p2pPorts = ALL_SETTINGS_SCHEMAS.services.find((f) => f.uciKey === 'p2p_ports')!;
    expect(p2pPorts.validate?.('tcp:6881,udp:6881-6889,udp', {})).toBe(true);
    expect(p2pPorts.validate?.('tcp:70000', {})).not.toBe(true);
    expect(p2pPorts.validate?.('udp:9000-8000', {})).not.toBe(true);
    expect(p2pPorts.validate?.('icmp:123', {})).not.toBe(true);

    const autoTargets = ALL_SETTINGS_SCHEMAS.updates.find(
      (f) => f.uciKey === 'component_auto_update_targets',
    )!;
    expect(autoTargets.defaultValue).toEqual(['all']);

    const dlListsSec = ALL_SETTINGS_SCHEMAS.updates.find(
      (f) => f.uciKey === 'download_lists_via_proxy_section',
    )!;
    expect(dlListsSec.validate?.('', { download_lists_via_proxy: true })).not.toBe(true);
    const dlCompSec = ALL_SETTINGS_SCHEMAS.updates.find(
      (f) => f.uciKey === 'download_components_via_proxy_section',
    )!;
    expect(dlCompSec.validate?.('', { download_components_via_proxy: true })).not.toBe(true);

    for (const k of [
      'ai_proxy_health_interval',
      'ai_proxy_health_fail_threshold',
      'ai_proxy_health_url',
      'ai_dns_interval',
      'ai_metrics_retention_hours',
      'ai_anomaly_reconnect_threshold',
    ]) {
      const f = ALL_SETTINGS_SCHEMAS.ai.find((x) => x.uciKey === k)!;
      expect(
        f.depends?.({
          enable_watchdog: false,
          ai_proxy_health_enabled: true,
          ai_dns_continuous_enabled: true,
          ai_metrics_enabled: true,
          ai_anomaly_detection_enabled: true,
        }),
        `${k} must require enable_watchdog`,
      ).toBe(false);
    }

    const cpDir = ALL_SETTINGS_SCHEMAS.advanced.find((f) => f.uciKey === 'adaptive_checkpoint_dir')!;
    expect(cpDir.validate?.('relative/dir', {})).not.toBe(true);
    expect(cpDir.validate?.('/mnt/../etc', {})).not.toBe(true);
    expect(cpDir.validate?.('/mnt/usb/tachyon-adaptive', {})).toBe(true);

    const warpSec = ALL_SETTINGS_SCHEMAS.advanced.find((f) => f.uciKey === 'warp_proxy_section')!;
    const warpOpts = warpSec.dynamicOptions!({
      sections: [
        { id: 's1', label: 'Enabled', action: 'proxy', enabled: true } as never,
        { id: 's2', label: 'Disabled', action: 'proxy', enabled: false } as never,
      ],
      interfaces: [],
      clashUiUrl: '',
    });
    expect(warpOpts.some((o) => o.value === 's1')).toBe(true);
    expect(warpOpts.some((o) => o.value === 's2')).toBe(false);

    // 3. RoutingProfilesWidget conditional trigger_ifaces / default_tunnel_section & hosts/dns filter
    vi.spyOn(endpoints.routingProfiles, 'list').mockResolvedValue({
      ok: true,
      profiles: [
        {
          id: 'p_edit',
          name: 'Editable',
          trigger_mode: 'manual',
          routing_strategy_override: 'split',
        },
      ],
    });
    const rpRoot = mount(<RoutingProfilesWidget />);
    await flushPromises();
    const editBtn = Array.from(rpRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Настроить'),
    ) as HTMLButtonElement;
    act(() => editBtn.click());
    await flushPromises();
    expect(rpRoot.querySelector('input[aria-label="Интерфейсы триггера"]')).toBeNull();
    expect(rpRoot.querySelector('select[aria-label="Секция туннеля"]')).toBeNull();

    const trigSel = rpRoot.querySelector('select[aria-label="Триггер активации"]') as HTMLSelectElement;
    const stratSel = rpRoot.querySelector('select[aria-label="Переопределение стратегии"]') as HTMLSelectElement;
    act(() => {
      trigSel.value = 'wan_iface';
      trigSel.dispatchEvent(new Event('change', { bubbles: true }));
      stratSel.value = 'full_tunnel';
      stratSel.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(rpRoot.querySelector('input[aria-label="Интерфейсы триггера"]')).not.toBeNull();
    const tunSecSel = rpRoot.querySelector('select[aria-label="Секция туннеля"]') as HTMLSelectElement;
    expect(tunSecSel).not.toBeNull();
    expect(Array.from(tunSecSel.options).some((o) => o.value === 'sec_hosts')).toBe(false);

    // 4. KeeneticPolicySelectWidget detailed errors
    vi.spyOn(endpoints.keenetic, 'policies').mockResolvedValue({
      ok: false,
      status: 'token_required',
      stale: true,
      apply_failed: true,
      policies: [],
    });
    const kpRoot = mount(<KeeneticPolicySelectWidget />);
    await flushPromises();
    expect(kpRoot.textContent).toContain('Keenetic требует авторизацию');
    expect(kpRoot.textContent).toContain('Предыдущий список доступен только для чтения');
    expect(kpRoot.textContent).toContain('Последнее применение завершилось ошибкой');

    // KeeneticPolicySelectWidget renders description and tooltip for unmarked policy
    draftStore.setField('settings', 'keenetic_policy_mode', 'selected');
    vi.spyOn(endpoints.keenetic, 'policies').mockResolvedValue({
      ok: true,
      status: 'ok',
      policies: [
        { id: 'Policy0', description: 'Основная политика', mark: 0 },
        { id: 'Policy1', description: 'VPN Профиль', mark: 0x0ffffaaa },
      ],
    });
    const kpOkRoot = mount(<KeeneticPolicySelectWidget />);
    await flushPromises();
    const p0Btn = Array.from(kpOkRoot.querySelectorAll('button')).find((b) =>
      (b.textContent ?? '').includes('Основная политика'),
    );
    expect(p0Btn).toBeTruthy();
    expect(p0Btn?.getAttribute('title')).toContain('Policy0');
    expect(p0Btn?.getAttribute('title')).toContain('Приоритеты подключений');
    expect(kpOkRoot.textContent).toContain('VPN Профиль (0xffffaaa)');
    draftStore.setField('settings', 'keenetic_policy_mode', 'all');

    // 5. StreamPanelWidget intro, player URL label, NAND hint, range validation
    vi.spyOn(endpoints.stream, 'status').mockResolvedValue({
      ok: true,
      running: true,
      port: 8090,
      settings: { cache_size_mb: 32 },
    });
    const streamSaveSpy = vi.spyOn(endpoints.stream, 'saveSettings').mockResolvedValue({ ok: true });
    const streamRoot = mount(
      <>
        <StreamPanelWidget />
        <ToastHost />
      </>,
    );
    await flushPromises();
    expect(streamRoot.textContent).toContain('Lampa · Num · Kodi · VLC · DLNA');
    expect(streamRoot.textContent).toContain('URL плеера (Lampa / TorrServe / Kodi):');
    expect(streamRoot.textContent).toContain('NAND');
    const portInput = streamRoot.querySelector('input[type="number"]') as HTMLInputElement;
    act(() => {
      portInput.value = '99999';
      portInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const streamSaveBtn = Array.from(streamRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Сохранить настройки'),
    ) as HTMLButtonElement;
    act(() => streamSaveBtn.click());
    await flushPromises();
    expect(streamSaveSpy).not.toHaveBeenCalled();

    // 6. TvSkipPanelWidget: intro, totals, channel_name/last_error, fallback TV code button, invalid code rejection
    vi.spyOn(endpoints.tvSkip, 'status').mockResolvedValue({
      ok: true,
      running: true,
      total_skipped_segments: 7,
      total_skipped_ads: 3,
      devices: [
        {
          id: 'tv1',
          name: 'Living Room',
          connected: true,
          channel_name: 'TechChannel',
          last_error: 'timeout',
        },
      ],
    });
    vi.spyOn(endpoints.tvSkip, 'discover').mockResolvedValue({
      ok: true,
      devices: [{ name: 'Bedroom TV', ip: '192.168.1.99' }],
    });
    const tvPairSpy = vi.spyOn(endpoints.tvSkip, 'pair').mockResolvedValue({ ok: true });
    const tvRoot = mount(<TvSkipPanelWidget />);
    await flushPromises();
    expect(tvRoot.textContent).toContain('YouTube на ТВ → Настройки → Связать по ТВ-коду');
    expect(tvRoot.textContent).toContain('Пропущено сегментов: 7 · реклам: 3');
    expect(tvRoot.textContent).toContain('TechChannel');
    expect(tvRoot.textContent).toContain('timeout');
    const discBtn = Array.from(tvRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Найти ТВ в LAN'),
    ) as HTMLButtonElement;
    act(() => discBtn.click());
    await flushPromises();
    expect(tvRoot.textContent).toContain('Использовать ТВ-код');
    const codeInput = tvRoot.querySelector('input') as HTMLInputElement;
    act(() => {
      codeInput.value = '12345';
      codeInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const pairBtn = Array.from(tvRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Привязать ТВ'),
    ) as HTMLButtonElement;
    act(() => pairBtn.click());
    await flushPromises();
    expect(tvPairSpy).not.toHaveBeenCalled();

    // SmartDetectSectionsWidget excludes hosts and reject
    appStore.setState({
      store: {
        sections: [
          { id: 'sec_ok', label: 'Tunnel OK', action: 'proxy' },
          { id: 'sec_hosts', label: 'Hosts', action: 'hosts' },
          { id: 'sec_reject', label: 'Reject', action: 'reject' },
        ],
      },
    });
    const sdSecRoot = mount(<SmartDetectSectionsWidget />);
    expect(sdSecRoot.textContent).toContain('Tunnel OK');
    expect(sdSecRoot.textContent).not.toContain('Hosts');
    expect(sdSecRoot.textContent).not.toContain('Reject');

    // 7. SystemWidgets: Copy/Paste Transfer Code modals, Diff restore, Adaptive core_supported, ListUpdate mid-run close
    vi.spyOn(endpoints.snapshots, 'list').mockResolvedValue({
      success: true,
      snapshots: [{ file: 's1.json', name: 'Base' }],
    });
    const expSpy = vi.spyOn(endpoints.snapshots, 'exportSnapshot').mockResolvedValue({
      success: true,
      scope: 'routes',
      code: 'tachyon://rs2/routes/12345678/abc',
      counts: { sections: 2, servers: 4 },
    });
    const impSpy = vi.spyOn(endpoints.snapshots, 'importSnapshot').mockResolvedValue({
      success: true,
      scope: 'template',
      template: true,
      counts: { sections: 2, servers: 0 },
    });
    vi.spyOn(endpoints.snapshots, 'diff').mockResolvedValue({
      success: true,
      name: 'Base',
      has_changes: false,
      added_count: 0,
      removed_count: 0,
      diff: '',
    });

    const snapHost = mount(
      <>
        <SnapshotsWidget />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // Copy Transfer Code modal
    const copyCodeBtn = Array.from(snapHost.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Копировать код переноса'),
    ) as HTMLButtonElement;
    act(() => copyCodeBtn.click());
    await flushPromises();
    expect(expSpy).toHaveBeenCalledWith({ target: 'code:routes' });
    const copyModal = document.querySelector('[data-copy-transfer-modal]')!;
    expect(copyModal).not.toBeNull();
    expect(copyModal.textContent).toContain('Секции: 2');
    const fullRadio = copyModal.querySelector('input[value="full"]') as HTMLInputElement;
    act(() => {
      fullRadio.checked = true;
      fullRadio.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(expSpy).toHaveBeenCalledWith({ target: 'code:full' });
    closeAllModals();

    // Paste Transfer Code modal
    const pasteCodeBtn = Array.from(snapHost.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Вставить код переноса'),
    ) as HTMLButtonElement;
    act(() => pasteCodeBtn.click());
    await flushPromises();
    const pasteModal = document.querySelector('[data-paste-transfer-modal]')!;
    expect(pasteModal).not.toBeNull();
    const pasteArea = pasteModal.querySelector('textarea') as HTMLTextAreaElement;
    act(() => {
      pasteArea.value = 'tachyon://rs2/template/12345678/abc';
      pasteArea.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const previewBtn = Array.from(pasteModal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Предпросмотр кода'),
    ) as HTMLButtonElement;
    act(() => previewBtn.click());
    await flushPromises();
    expect(impSpy).toHaveBeenCalledWith({ spec: 'code-inspect:tachyon://rs2/template/12345678/abc' });
    expect(pasteModal.textContent).toContain('Шаблон без подписок и ключей');
    closeAllModals();

    // Diff modal: empty diff message, masked note, Restore button
    const diffBtn = Array.from(snapHost.querySelectorAll('button')).find((b) =>
      b.textContent?.trim() === 'Diff',
    ) as HTMLButtonElement;
    act(() => diffBtn.click());
    await flushPromises();
    const diffModal = document.querySelector('[data-snapshot-diff-modal]')!;
    expect(diffModal.textContent).toContain('Секреты и ключи скрыты как ***');
    expect(diffModal.textContent).toContain('Отличий от активной конфигурации нет (секреты скрыты).');
    expect(
      Array.from(diffModal.querySelectorAll('button')).some((b) =>
        b.textContent?.includes('Восстановить'),
      ),
    ).toBe(true);
    closeAllModals();

    // AdaptiveCheckpointWidget core_supported === false
    vi.spyOn(endpoints.diagnostics, 'desyncCheckpointStatus').mockResolvedValue({
      ok: true,
      core_supported: false,
      unavailable_reason: 'Requires tachyon-core >= 1.10',
    });
    const cpRoot = mount(<AdaptiveCheckpointWidget />);
    await flushPromises();
    expect(cpRoot.textContent).toContain('Requires tachyon-core >= 1.10');
    const cpSaveBtn = Array.from(cpRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Сохранить сейчас'),
    ) as HTMLButtonElement;
    expect(cpSaveBtn.disabled).toBe(true);

    // ListUpdateProgressBody allows closing mid-run with background toast
    vi.spyOn(endpoints.updates, 'updateLists').mockImplementation(() => new Promise(() => {}));
    const listsHost = mount(
      <>
        <UpdateListsNowWidget />
        <ModalHost />
        <ToastHost />
      </>,
    );
    const updListsBtn = listsHost.querySelector('button') as HTMLButtonElement;
    act(() => updListsBtn.click());
    await flushPromises();
    const updModal = document.querySelector('[data-list-update-progress-modal]')!;
    const closeUpdBtn = updModal.querySelector('button') as HTMLButtonElement;
    expect(closeUpdBtn.disabled).toBe(false);
    act(() => closeUpdBtn.click());
    await flushPromises();
    expect(getToasts().some((t) => t.message.includes('Обновление списков продолжится в фоне'))).toBe(true);

    // 8. TelegramView enforces non-empty admin_ids immediately & has descriptions on bot_direct_fallback / webhook_secret
    seedBaseStore();
    draftStore.setField('telegram', 'enabled', true);
    draftStore.setField('telegram', 'admin_ids', []);
    vi.spyOn(endpoints.telegram, 'status').mockResolvedValue({ ok: true, running: false, configured: true });
    const tgRoot = mount(<TelegramView navKey="telegram" />);
    await flushPromises();
    expect(tgRoot.querySelector('[data-field-key="admin_ids"] [role="alert"]')?.textContent).toContain(
      'Укажите хотя бы один Admin ID',
    );
    expect(tgRoot.querySelector('[data-field-key="bot_direct_fallback"]')?.textContent).toContain(
      'Telegram API',
    );
    expect(tgRoot.querySelector('[data-field-key="webhook_secret"]')?.textContent).toContain(
      'webhook',
    );
  });

  it('enforces Fail-Closed block policy, 4 quick-control cards, 19 themes copy, Telegram notify defaults, Updates install/rollback/channel/copy, and AI depends parity', async () => {
    const { UiQuickControlsWidget } = await import('./widgets/InterfaceWidgets');

    // A. Fail-Closed detection ('block' & 'fail_closed'), banners on network+advanced, and emergency_direct_bypass disabled/false
    seedBaseStore({ emergency_direct_bypass: true, enable_watchdog: true });
    const baseState = appStore.getState();
    appStore.setState({
      store: {
        ...(baseState.store ?? {}),
        sections: [
          { id: 'sec_vpn', label: 'VPN-Main', action: 'proxy', enabled: true, fail_policy: 'block' },
          { id: 'sec_off', label: 'Disabled-FC', action: 'proxy', enabled: false, fail_policy: 'block' },
          { id: 'sec_blk', label: 'BlockAction', action: 'block', enabled: true, fail_policy: 'block' },
        ],
      },
    });
    vi.spyOn(endpoints.devices, 'networkInterfaces').mockResolvedValue({ interfaces: [] });
    vi.spyOn(endpoints.routingProfiles, 'list').mockResolvedValue({ ok: true, profiles: [] });

    const netFcRoot = mount(<SettingsTabView navKey="settings:network" />);
    const advFcRoot = mount(<SettingsTabView navKey="settings:advanced" />);
    const aiFcRoot = mount(<SettingsTabView navKey="settings:ai" />);
    await flushPromises(6);

    expect(netFcRoot.querySelector('[data-fail-closed-note]')).toBeNull();
    expect(advFcRoot.querySelector('[data-fail-closed-note]')).toBeNull();

    const bypassInput = aiFcRoot.querySelector('#ty-field-emergency_direct_bypass') as HTMLInputElement;
    expect(bypassInput).not.toBeNull();
    expect(bypassInput.checked).toBe(false);
    expect(bypassInput.disabled).toBe(true);
    const bypassText = aiFcRoot.querySelector('[data-field-key="emergency_direct_bypass"]')?.textContent ?? '';
    expect(bypassText).toContain('VPN-Main');
    expect(bypassText).not.toContain('Disabled-FC');
    expect(bypassText).not.toContain('BlockAction');

    // B. UiQuickControlsWidget always renders all 4 cards even when sidebar_pos === 'top'
    appStore.setState({
      uiPrefs: { sidebar_pos: 'top', topbar_collapsed: false, layout_width: 'compact' },
    });
    const quickTopRoot = mount(<UiQuickControlsWidget />);
    expect(quickTopRoot.querySelectorAll('.tachyon-ui-quick-card').length).toBe(4);
    expect(quickTopRoot.textContent).toContain('Верхняя панель инструментов');

    // C. TelegramView defaults all 15 notify_* flags and quiet_hours_critical_bypass to true when omitted
    const tgBaseStore = {
      ...(appStore.getState().store ?? {}),
      telegram: {
        enabled: true,
        bot_token: '[REDACTED]',
        admin_ids: [123456],
        quiet_hours_enabled: true,
        notify_cert: false,
      },
    };
    appStore.setState({ store: tgBaseStore });
    draftStore.initBaseline(tgBaseStore);
    vi.spyOn(endpoints.telegram, 'status').mockResolvedValue({ ok: true, running: false, configured: true });

    const tgDefaultsRoot = mount(<TelegramView navKey="telegram" />);
    await flushPromises();
    const expectedDefaultTrueKeys = [
      'notify_crash',
      'notify_restart',
      'notify_server_switch',
      'notify_subscription',
      'notify_dns_leak',
      'notify_auto_update',
      'notify_smart_detect',
      'notify_failover',
      'notify_wan',
      'notify_update_available',
      'notify_parental',
      'notify_route_alert',
      'notify_fleet',
      'notify_honeypot',
      'quiet_hours_critical_bypass',
    ];
    for (const k of expectedDefaultTrueKeys) {
      const inp = tgDefaultsRoot.querySelector(`#ty-field-${k}`) as HTMLInputElement;
      expect(inp, `Missing switch ${k}`).not.toBeNull();
      expect(inp.checked, `${k} must default to true when omitted`).toBe(true);
    }
    const explicitFalseCert = tgDefaultsRoot.querySelector('#ty-field-notify_cert') as HTMLInputElement;
    expect(explicitFalseCert.checked).toBe(false);

    // D. UpdatesView: channel switch triggers live checkUpdates(true), !installed sends 'install'+confirm & hides Reinstall, rollback requires confirm, copy copies title+version
    seedBaseStore({ component_update_channel: 'auto' });
    const writeTextSpy = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: writeTextSpy },
      configurable: true,
    });

    const checkSpy = vi.spyOn(endpoints.updates, 'check').mockResolvedValue({
      ok: true,
      components: [
        {
          id: 'tachyon',
          version: '2.0.5-beta.8',
          latest: '2.0.5-beta.8',
          status: 'latest',
          installed: true,
          backup_version: '2.0.5-beta.7',
          can_rollback: true,
        },
        {
          id: 'tachyon-core',
          version: '—',
          latest: '0.4.5',
          status: 'not_installed',
          installed: false,
          can_rollback: false,
        },
      ],
    });
    vi.spyOn(endpoints.updates, 'safeUpdateStatus').mockResolvedValue({ ok: true, pending: false });
    vi.spyOn(endpoints.updates, 'editionPreflight').mockResolvedValue({ ok: true });
    const compActionSpy = vi.spyOn(endpoints.components, 'action').mockResolvedValue({
      ok: true,
      job_id: 'comp-job-1',
      result: { ok: true, message: 'OK' },
    });
    vi.spyOn(endpoints.components, 'jobStatus').mockResolvedValue({
      ok: true,
      completed: true,
      running: false,
      status: 'completed',
    });

    const updRoot = mount(
      <>
        <UpdatesView navKey="updates" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises(8);
    compActionSpy.mockClear();
    checkSpy.mockClear();

    // D.1 Channel change immediately triggers live check_update jobs + updates check
    const channelSel = updRoot.querySelector('#ty-updates-channel') as HTMLSelectElement;
    act(() => {
      channelSel.value = 'beta';
      channelSel.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises(10);
    expect(compActionSpy).toHaveBeenCalledWith({
      component: 'tachyon',
      action: 'set_update_channel',
      variant: 'beta',
    });
    expect(compActionSpy).toHaveBeenCalledWith({
      component: 'tachyon',
      action: 'check_update',
    });
    expect(compActionSpy).toHaveBeenCalledWith({
      component: 'tachyon-core',
      action: 'check_update',
    });
    expect(checkSpy).toHaveBeenCalled();

    // D.2 Uninstalled component hides Reinstall & primary Install asks confirm and sends 'install'
    const coreMoreBtn = updRoot.querySelector('[data-component-card="tachyon-core"] .tachyon_updates-menu-trigger') as HTMLButtonElement;
    act(() => coreMoreBtn.click());
    await flushPromises(4);
    const coreMenuText = Array.from(
      updRoot.querySelectorAll('[data-component-card="tachyon-core"] .tachyon_updates-menu__item'),
    ).map((el) => el.textContent?.trim());
    expect(coreMenuText).not.toContain('Переустановить');

    compActionSpy.mockClear();
    const coreInstallBtn = updRoot.querySelector('[data-install-btn="tachyon-core"]') as HTMLButtonElement;
    expect(coreInstallBtn).not.toBeNull();
    act(() => coreInstallBtn.click());
    await flushPromises(4);
    expect(compActionSpy).not.toHaveBeenCalled();
    const installConfirmBtn = Array.from(document.querySelectorAll('.ty-modal button')).find((b) =>
      b.textContent?.trim() === 'Установить',
    ) as HTMLButtonElement;
    expect(installConfirmBtn).toBeDefined();
    act(() => installConfirmBtn.click());
    await flushPromises(8);
    expect(compActionSpy).toHaveBeenCalledWith({
      component: 'tachyon-core',
      action: 'install',
    });

    // D.3 Rollback requires confirmation; cancelling aborts, confirming sends 'rollback'
    closeAllModals();
    compActionSpy.mockClear();
    const tachyonMoreBtn = updRoot.querySelector('[data-component-card="tachyon"] .tachyon_updates-menu-trigger') as HTMLButtonElement;
    act(() => tachyonMoreBtn.click());
    await flushPromises(4);
    const rollbackItem = Array.from(
      updRoot.querySelectorAll('[data-component-card="tachyon"] .tachyon_updates-menu__item'),
    ).find((b) => b.textContent?.includes('Откатить (2.0.5-beta.7)')) as HTMLButtonElement;
    expect(rollbackItem).toBeDefined();
    act(() => rollbackItem.click());
    await flushPromises(4);
    expect(compActionSpy).not.toHaveBeenCalled();
    const cancelBtn = Array.from(document.querySelectorAll('.ty-modal button')).find((b) =>
      b.textContent?.trim() === 'Отмена',
    ) as HTMLButtonElement;
    expect(cancelBtn).toBeDefined();
    act(() => cancelBtn.click());
    await flushPromises(4);
    expect(compActionSpy).not.toHaveBeenCalled();

    // Confirm rollback
    act(() => tachyonMoreBtn.click());
    await flushPromises(4);
    const rollbackItem2 = Array.from(
      updRoot.querySelectorAll('[data-component-card="tachyon"] .tachyon_updates-menu__item'),
    ).find((b) => b.textContent?.includes('Откатить (2.0.5-beta.7)')) as HTMLButtonElement;
    act(() => rollbackItem2.click());
    await flushPromises(4);
    const rollbackConfirmBtn = Array.from(document.querySelectorAll('.ty-modal button')).find((b) =>
      b.textContent?.trim() === 'Откатить',
    ) as HTMLButtonElement;
    expect(rollbackConfirmBtn).toBeDefined();
    act(() => rollbackConfirmBtn.click());
    await flushPromises(8);
    expect(compActionSpy).toHaveBeenCalledWith({
      component: 'tachyon',
      action: 'rollback',
    });

    // D.4 Copy version copies `${comp.title} ${comp.currentVersion}`
    closeAllModals();
    act(() => tachyonMoreBtn.click());
    await flushPromises(4);
    const copyItem = Array.from(
      updRoot.querySelectorAll('[data-component-card="tachyon"] .tachyon_updates-menu__item'),
    ).find((b) => b.textContent?.includes('Скопировать версию')) as HTMLButtonElement;
    expect(copyItem).toBeDefined();
    act(() => copyItem.click());
    await flushPromises(4);
    expect(writeTextSpy).toHaveBeenCalledWith('Tachyon 2.0.5-beta.8');

    // E. schemas/ai.ts depends match beta.8 for cloud and local providers
    const aiDoctorFields = [
      'ai_doctor_provider',
      'ai_doctor_model',
      'ai_doctor_lang',
      'ai_doctor_timeout',
      'ai_doctor_api_key',
      'ai_doctor_custom_url',
    ];
    for (const key of aiDoctorFields) {
      const spec = ALL_SETTINGS_SCHEMAS.ai.find((f) => f.uciKey === key)!;
      expect(spec.depends?.({ enable_ai_doctor: false, ai_doctor_provider: 'openai' })).toBe(false);
      expect(spec.depends?.({ enable_ai_doctor: true, ai_doctor_provider: 'openai' })).toBe(true);
      expect(spec.depends?.({ enable_ai_doctor: true, ai_doctor_provider: 'ollama' })).toBe(true);
      expect(spec.depends?.({ enable_ai_doctor: true, ai_doctor_provider: 'lmstudio' })).toBe(true);
    }
  });

  it('Stage 3 UX: simple-mode switch banner, dnsmasq note, and scheduled core restart schema', async () => {
    appStore.setState({ uiMode: 'simple' });
    draftStore.setField('settings', 'dont_touch_dhcp', false);
    const dnsRoot = mount(<SettingsTabView navKey="settings:dns" />);
    await flushPromises();
    expect(dnsRoot.querySelector('[data-dns-dnsmasq-note]')).not.toBeNull();
    const banner = dnsRoot.querySelector('[data-simple-mode-banner]');
    expect(banner).not.toBeNull();
    const switchBtn = dnsRoot.querySelector('[data-switch-advanced-btn]') as HTMLButtonElement;
    expect(switchBtn).not.toBeNull();
    act(() => switchBtn.click());
    await flushPromises();
    expect(appStore.getState().uiMode).toBe('advanced');

    expect(ALL_SETTINGS_SCHEMAS.updates.find((f) => f.uciKey === 'scheduled_core_restart_enabled')).toBeDefined();
    const timeSpec = ALL_SETTINGS_SCHEMAS.updates.find((f) => f.uciKey === 'scheduled_core_restart_time');
    expect(timeSpec?.defaultValue).toBe('04:30');
    expect(timeSpec?.depends?.({ scheduled_core_restart_enabled: false })).toBe(false);
    expect(timeSpec?.depends?.({ scheduled_core_restart_enabled: true })).toBe(true);
  });

  it('excludes both bypass and direct sections from failClosedSections warning', async () => {
    appStore.setState({
      storeSnapshot: {
        ...appStore.getState().storeSnapshot,
        sections: [
          {
            id: 'sec_dir',
            label: 'DirectSec',
            enabled: true,
            action: 'direct',
            fail_policy: 'block',
          },
          {
            id: 'sec_byp',
            label: 'BypassSec',
            enabled: true,
            action: 'bypass',
            fail_policy: 'block',
          },
        ],
      },
    });
    const root = mount(<SettingsTabView navKey="settings:dns" />);
    await flushPromises();
    expect(root.textContent).not.toContain('DirectSec');
    expect(root.textContent).not.toContain('BypassSec');
  });

  it('renders clickable compare link and same-release changes in UpdatesView and UpdateProgressModal', async () => {
    vi.spyOn(endpoints.updates, 'safeUpdateStatus').mockResolvedValue({
      ok: true,
      pending: false,
      safe_update_enabled: false,
      safe_update_confirm_mins: 10,
      remaining_secs: 0,
    });
    vi.spyOn(endpoints.updates, 'check').mockResolvedValue({
      ok: true,
      components: [
        {
          id: 'tachyon',
          name: 'Tachyon',
          repo: 'Dushnilin/tachyon',
          version: '2.0.5',
          latest: '2.0.5',
          current_sha: '2679d0c93',
          latest_sha: '9aa0d98b1',
          status: 'outdated_same_release',
          compare_commits: [
            {
              sha: '9aa0d98',
              message: 'fix: monitoring merge',
              date: '2027-01-01T15:00:00Z',
              url: 'https://github.com/Dushnilin/tachyon/commit/9aa0d98',
            },
          ],
          compare_total_commits: 1,
          release_notes: 'Base v2.0.5 notes',
          release_url: 'https://github.com/Dushnilin/tachyon/releases/tag/v2.0.5',
        },
        {
          id: 'tachyon-core',
          name: 'Tachyon Core',
          repo: 'Dushnilin/tachyon-core',
          version: '0.7.8',
          latest: '0.7.8',
          current_sha: 'aaaaaaa',
          latest_sha: 'bbbbbbb',
          status: 'outdated_same_release',
          compare_commits: [],
          release_notes: 'Core notes',
        },
      ],
    });
    const compareSpy = vi.spyOn(endpoints.components, 'compare').mockResolvedValue({
      ok: true,
      compare_url: 'https://github.com/Dushnilin/tachyon-core/compare/aaaaaaa...bbbbbbb',
      total_commits: 1,
      commits: [
        {
          sha: 'bbbbbbb',
          message: 'perf: tcp quickack',
          date: '2027-01-01T12:00:00Z',
          url: 'https://github.com/Dushnilin/tachyon-core/commit/bbbbbbb',
        },
      ],
    });

    const root = mount(
      <>
        <UpdatesView navKey="updates" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises(10);

    const compareLink = root.querySelector('[data-compare-link="tachyon"]') as HTMLAnchorElement;
    expect(compareLink).not.toBeNull();
    expect(compareLink.getAttribute('href')).toBe(
      'https://github.com/Dushnilin/tachyon/compare/2679d0c...9aa0d98',
    );
    expect(compareLink.getAttribute('target')).toBe('_blank');

    const changesBtn = root.querySelector(
      '[data-same-release-changes-btn="tachyon"]',
    ) as HTMLButtonElement;
    expect(changesBtn).not.toBeNull();
    act(() => changesBtn.click());
    await flushPromises(6);
    expect(document.body.querySelector('[data-same-release-changes]')).not.toBeNull();
    expect(document.body.textContent).toContain('fix: monitoring merge');

    closeAllModals();
    const coreChangesBtn = root.querySelector(
      '[data-same-release-changes-btn="tachyon-core"]',
    ) as HTMLButtonElement;
    act(() => coreChangesBtn.click());
    await flushPromises(6);
    expect(compareSpy).toHaveBeenCalledWith({
      component: 'tachyon-core',
      base: 'aaaaaaa',
      head: 'bbbbbbb',
    });
    expect(document.body.textContent).toContain('perf: tcp quickack');

    closeAllModals();
    openUpdateProgressModal({
      component: 'tachyon',
      componentTitle: 'Tachyon',
      action: 'update',
      repo: 'Dushnilin/tachyon',
      currentVersion: '2.0.5',
      targetVersion: '2.0.5',
      currentSha: '2679d0c93',
      targetSha: '9aa0d98b1',
      result: { ok: true, message: 'done' },
    });
    await flushPromises(4);
    const modalCompare = document.body.querySelector(
      '[data-update-compare-link]',
    ) as HTMLAnchorElement;
    expect(modalCompare).not.toBeNull();
    expect(modalCompare.getAttribute('href')).toBe(
      'https://github.com/Dushnilin/tachyon/compare/2679d0c...9aa0d98',
    );
  });

  it('ImportProfileModalContent surfaces success=false error and keeps modal open', async () => {
    const modalStore = await import('../../store/modalStore');
    vi.spyOn(endpoints.snapshots, 'list').mockResolvedValue({ success: true, snapshots: [] });
    vi.spyOn(endpoints.snapshots, 'importSnapshot').mockResolvedValue({
      success: false,
      message: 'Некорректный JSON',
    });
    const root = mount(<SnapshotsWidget />);
    await flushPromises();
    const importBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Импорт профиля'),
    ) as HTMLButtonElement;
    expect(importBtn).not.toBeNull();
    act(() => importBtn.click());
    await flushPromises();

    const activeModal = modalStore.getModals().at(-1);
    expect(activeModal).toBeDefined();
    const modalRoot = mount(<>{activeModal?.content}</>);
    const modal = modalRoot.querySelector('[data-snapshot-import-modal]')!;
    expect(modal).not.toBeNull();
    const textarea = modal.querySelector('textarea') as HTMLTextAreaElement;
    act(() => {
      textarea.value = '{"broken": true}';
      textarea.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await flushPromises();
    const submitBtn = Array.from(modal.querySelectorAll('button')).find(
      (b) => b.textContent?.trim() === 'Импорт',
    ) as HTMLButtonElement;
    await act(async () => {
      submitBtn.click();
    });
    await flushPromises(4);

    const alert = modalRoot.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain('Некорректный JSON');
    expect(modalStore.getModals().length).toBeGreaterThan(0);
    closeAllModals();
  });

  it('RecoveryBundleWidget re-syncs draftStore DNS settings on restore and uses custom filename', async () => {
    const modalStore = await import('../../store/modalStore');
    vi.spyOn(endpoints.diagnostics, 'recoveryBundle').mockResolvedValue({
      ok: true,
      yaml: 'schema_version: 1\nformat: yaml\n',
      bundle: { files: [], manifest_sha256: 'abc123def456' },
    });
    const dlAnchorClick = vi
      .spyOn(HTMLAnchorElement.prototype, 'click')
      .mockImplementation(() => {});
    const capturedDownloads: string[] = [];
    const origCreate = document.createElement.bind(document);
    vi.spyOn(document, 'createElement').mockImplementation((tag: string) => {
      const el = origCreate(tag);
      if (tag.toLowerCase() === 'a') {
        const origSetAttr = el.setAttribute.bind(el);
        el.setAttribute = (k: string, v: string) => {
          if (k === 'download') capturedDownloads.push(v);
          return origSetAttr(k, v);
        };
        Object.defineProperty(el, 'download', {
          configurable: true,
          get: () => capturedDownloads[capturedDownloads.length - 1] ?? '',
          set: (v: string) => {
            capturedDownloads.push(v);
          },
        });
      }
      return el;
    });
    vi.spyOn(endpoints.diagnostics, 'verifyRecovery').mockResolvedValue({
      ok: true,
      valid: true,
      checked_files: 1,
      format: 'yaml',
      include_secrets: true,
      categories: ['settings'],
      counts: { settings: 1 },
    });
    vi.spyOn(endpoints.diagnostics, 'restoreRecovery').mockResolvedValue({
      ok: true,
      restored_categories: ['settings'],
    });
    vi.spyOn(endpoints.bootstrap, 'get').mockResolvedValue({
      edition: 'full',
      store: {
        settings: {
          dns_type: 'doh',
          dns_servers: ['https://dns.google/dns-query'],
        },
      },
    } as never);

    const root = mount(<RecoveryBundleWidget />);
    const pathInput = root.querySelector('input[type="text"]') as HTMLInputElement;
    act(() => {
      pathInput.value = 'my-router';
      pathInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await flushPromises();
    const dlBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Скачать YAML'),
    ) as HTMLButtonElement;
    act(() => dlBtn.click());
    await flushPromises(4);
    expect(capturedDownloads).toContain('my-router.yaml');
    dlAnchorClick.mockRestore();

    const fileInput = root.querySelector('input[type="file"]') as HTMLInputElement;
    Object.defineProperty(fileInput, 'files', {
      configurable: true,
      value: [{ text: () => Promise.resolve('schema_version: 1\n') }],
    });
    act(() => fileInput.dispatchEvent(new Event('change', { bubbles: true })));
    await flushPromises(4);

    const restoreBtn = root.querySelector('[data-recovery-restore-btn]') as HTMLButtonElement;
    await act(async () => {
      restoreBtn.click();
    });
    await flushPromises(2);
    const activeModal = modalStore.getModals().at(-1);
    expect(activeModal).toBeDefined();
    const confirmRoot = mount(<>{activeModal?.content}</>);
    const confirmBtn = confirmRoot.querySelector('.btn-primary') as HTMLButtonElement;
    await act(async () => {
      confirmBtn.click();
    });
    await flushPromises(6);

    expect(draftStore.getScopeValues('settings').dns_type).toBe('doh');
    expect(draftStore.getScopeValues('settings').dns_servers).toEqual([
      'https://dns.google/dns-query',
    ]);
  });

  it('WatchdogWidget falls back to enable_watchdog when running field is absent', async () => {
    const { WatchdogWidget } = await import('./widgets/SystemWidgets');
    vi.spyOn(endpoints.diagnostics, 'selfHealStatus').mockResolvedValue({
      ok: true,
      enable_watchdog: true,
      mode: 'safe_auto',
    });
    const root = mount(<WatchdogWidget />);
    await flushPromises();
    expect(root.textContent).toContain('Watchdog активен');
  });
});
