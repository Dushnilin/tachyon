import fs from 'node:fs';
import path from 'node:path';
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
import { PanelAuthWidget, DashboardLayoutWidget, TabsOrderWidget, ComponentsVisibilityWidget } from './widgets/InterfaceWidgets';
import { RoutingProfilesWidget } from './widgets/NetworkWidgets';
import { SnapshotsWidget, WebRtcStunWidget } from './widgets/SystemWidgets';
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

function extractSettingsTsTabOptions(): Record<string, string[]> {
  const settingsTsPath = path.resolve(
    process.cwd(),
    'src/v2/views/settings.ts',
  );
  const src = fs.readFileSync(settingsTsPath, 'utf8');
  const byTab: Record<string, string[]> = {};
  const re = /section\.taboption\(/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(src)) !== null) {
    let depth = 0;
    let i = m.index + m[0].length - 1;
    let inStr: string | null = null;
    let escaped = false;
    const args: string[] = [];
    let cur = '';
    for (; i < src.length; i++) {
      const ch = src[i];
      if (inStr) {
        cur += ch;
        if (escaped) escaped = false;
        else if (ch === '\\') escaped = true;
        else if (ch === inStr) inStr = null;
        continue;
      }
      if (ch === "'" || ch === '"' || ch === '`') {
        inStr = ch;
        cur += ch;
        continue;
      }
      if (ch === '(' || ch === '{' || ch === '[') {
        if (depth === 0 && ch === '(') {
          depth = 1;
          continue;
        }
        depth++;
        cur += ch;
      } else if (ch === ')' || ch === '}' || ch === ']') {
        depth--;
        if (depth === 0) {
          if (cur.trim()) args.push(cur.trim());
          break;
        }
        cur += ch;
      } else if (ch === ',' && depth === 1) {
        args.push(cur.trim());
        cur = '';
      } else {
        cur += ch;
      }
    }
    const tab = (args[0] ?? '').replace(/^['"]|['"]$/g, '');
    const key = (args[2] ?? '').replace(/^['"]|['"]$/g, '');
    if (!/^[a-z0-9_]+$/i.test(tab) || !/^_?[a-z0-9_]+$/i.test(key)) continue;
    if (!byTab[tab]) byTab[tab] = [];
    byTab[tab].push(key);
  }
  return byTab;
}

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

  it('covers 100% of all section.taboption keys in ui/src/v2/views/settings.ts (0 missing)', () => {
    const sourceByTab = extractSettingsTsTabOptions();
    const expectedTabs = Object.keys(sourceByTab) as SettingsSubTab[];
    let totalExpected = 0;
    const missing: string[] = [];

    for (const tab of expectedTabs) {
      const schema = ALL_SETTINGS_SCHEMAS[tab];
      expect(schema, `Missing schema for tab ${tab}`).toBeDefined();
      const covered = new Set(schema.map((f) => f.uciKey));
      for (const key of sourceByTab[tab]) {
        totalExpected += 1;
        if (!covered.has(key)) {
          missing.push(`${tab}:${key}`);
        }
      }
    }

    expect(totalExpected).toBeGreaterThanOrEqual(203);
    expect(missing).toEqual([]);
  });

  it('renders DNS speed test ping pills (including new draft server), runs test, opens 12-domain results modal and domains config modal', async () => {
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

    // Verify all 3 initial DNS lists have `—` ping pills outside-right
    let pills = Array.from(
      root.querySelectorAll('.tachyon-dns-speed-value'),
    ) as HTMLButtonElement[];
    expect(pills.length).toBe(3);
    expect(pills.every((p) => p.textContent?.trim() === '—')).toBe(true);

    // Add a new unsaved draft server to dns_servers and verify it gets a pill too
    const dnsRow = root.querySelector('[data-field-key="dns_servers"]');
    expect(dnsRow).not.toBeNull();
    const addInput = dnsRow!.querySelector(
      '.ty-dynlist__add-row input',
    ) as HTMLInputElement;
    const addBtn = dnsRow!.querySelector(
      '.ty-dynlist__add-btn',
    ) as HTMLButtonElement;
    act(() => {
      addInput.value = 'https://cloudflare-dns.com/dns-query';
      addInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => {
      addBtn.click();
    });
    await flushPromises();

    pills = Array.from(
      root.querySelectorAll('.tachyon-dns-speed-value'),
    ) as HTMLButtonElement[];
    expect(pills.length).toBe(4);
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
    expect(pairSpy).toHaveBeenCalledWith({ tv_code: '123-456-789' });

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

    // 4. Widgets reflect draftStore.resetDraft() immediately (no stale useState)
    const dashW = mount(<DashboardLayoutWidget />);
    const tabsW = mount(<TabsOrderWidget />);
    const compW = mount(<ComponentsVisibilityWidget />);
    const sdSecW = mount(<SmartDetectSectionsWidget />);
    act(() => {
      draftStore.setField('settings', 'dashboard_preset', 'wide');
      draftStore.setField('settings', 'tab_order', ['section', 'dashboard']);
      draftStore.setField('settings', 'hidden_tabs', ['comp:tachyon']);
      draftStore.setField('settings', 'smart_detect_sections', []);
    });
    await flushPromises();
    expect(Array.from(dashW.querySelectorAll('button')).find((b) => b.textContent?.includes('Широкий'))?.className).toContain('btn-primary');
    expect((sdSecW.querySelector('input[type="checkbox"]') as HTMLInputElement).checked).toBe(false);
    act(() => {
      draftStore.resetDraft();
    });
    await flushPromises();
    expect(Array.from(dashW.querySelectorAll('button')).find((b) => b.textContent?.includes('Стандартный'))?.className).toContain('btn-primary');
    expect((sdSecW.querySelector('input[type="checkbox"]') as HTMLInputElement).checked).toBe(true);
    expect(tabsW.textContent).toContain('Дашборд');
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

    const testBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Тест'),
    ) as HTMLButtonElement;
    expect(testBtn).toBeDefined();
    act(() => {
      testBtn.click();
    });
    await flushPromises();
    expect(testSpy).toHaveBeenCalledTimes(1);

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
});
