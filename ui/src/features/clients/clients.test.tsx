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
import { LocalDevicesView } from './LocalDevicesView';
import ProfilesView from './ProfilesView';
import SchedulesView from './SchedulesView';
import GuestModeView from './GuestModeView';
import ServersView from './ServersView';
import { ServerModal } from './ServerModal';
import { ServerShareModal } from './ServerShareModal';
import { DeviceEnrollModal } from './DeviceEnrollModal';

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

function clickButtonByText(root: ParentNode, pattern: RegExp | string): HTMLButtonElement {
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

async function waitForEl(root: ParentNode, selector: string): Promise<HTMLElement> {
  for (let i = 0; i < 40; i++) {
    const el = root.querySelector(selector) as HTMLElement | null;
    if (el) return el;
    await act(async () => {
      await new Promise((r) => setTimeout(r, 10));
    });
  }
  throw new Error(`Timed out waiting for ${selector}`);
}

function setInputValue(el: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  act(() => {
    el.value = value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  });
}

function seedStore() {
  const store = {
    settings: {
      server_subscription_token: '[REDACTED]',
      server_sub_wan_enabled: false,
      server_sub_wan_port: 8449,
      server_sub_wan_domain: '',
      server_sub_wan_cert: '',
      server_sub_wan_key: '',
    },
    sections: [
      {
        id: 'sec_main',
        enabled: true,
        label: 'Основной маршрут',
        connection_type: 'proxy',
        action: 'proxy',
        fully_routed_ips: ['192.168.1.50'],
      },
      {
        id: 'sec_direct',
        enabled: true,
        label: 'Прямой выход',
        connection_type: 'direct',
        action: 'direct',
        fully_routed_ips: [],
      },
    ],
    device_registry: {
      '192.168.1.50': {
        ip: '192.168.1.50',
        mac: 'AA:BB:CC:DD:EE:01',
        custom_name: 'Рабочий ноутбук',
        note: 'Основное устройство',
        static_lease: true,
        limit_up_bps: 1_250_000,
        limit_down_bps: 6_250_000,
        qos_profile: 'gaming',
        qos_base_profile: 'normal',
        qos_boost_until: 0,
        qos_boost_duration_mins: 0,
      },
    },
    profiles: [
      {
        id: 'prof_kids',
        enabled: true,
        label: 'Детский профиль',
        avatar: 'child',
        device_ips: ['AA:BB:CC:DD:EE:02', '192.168.1.60'],
        safe_search: true,
        block_doh: true,
        daily_quota_minutes: 120,
        used_minutes_today: 45,
        paused_until_unix: 0,
        blocked_categories: ['adult'],
        blocked_domains: ['tiktok.com'],
        schedule_ref: 'sched_night',
        notify: true,
      },
    ],
    schedules: [
      {
        id: 'sched_night',
        enabled: true,
        label: 'Ночной режим',
        profile_refs: ['prof_kids'],
        device_ips: ['192.168.1.60'],
        target: 'domains',
        sections: [],
        action: 'block',
        time_mode: 'interval',
        start_time: '22:00',
        end_time: '08:00',
        days: ['monday', 'tuesday', 'wednesday', 'thursday', 'friday'],
        daily_quota_minutes: 0,
        blocked_domains: ['youtube.com'],
        blocked_categories: [],
        mode: 'block',
        dns_level: '1',
        notify: false,
      },
    ],
    guest_mode: {
      enabled: false,
      mode: 'selected',
      guest_devices: ['192.168.1.150'],
      trusted_devices: [],
      isolate_lan: true,
      block_router_admin: true,
      allow_proxy: true,
      daily_time_limit: 0,
      daily_traffic_limit: 0,
      bandwidth_limit_mbps: 10,
      allowed_ports: [80, 443],
      allowed_domains: [],
      landing_url: '',
      start_time: '08:00',
      end_time: '22:00',
      days: [],
      notify: false,
    },
    servers: [
      {
        id: 'srv_vless_1',
        enabled: true,
        label: 'Внешний VLESS',
        country: 'DE',
        protocol: 'vless',
        listen: '0.0.0.0',
        listen_port: 443,
        listen_port_range: '',
        public_host: 'vpn.example.com',
        public_port: 443,
        open_firewall_port: true,
        behind_reverse_proxy: false,
        routing_mode: 'rules',
        routing_section: '',
        security: 'reality',
        server_uuid: '11111111-1111-4111-8111-111111111111',
        password: '[REDACTED]',
        reality_private_key: '[REDACTED]',
        reality_public_key: 'pub-reality-key',
        reality_short_id: 'abcd1234',
        reality_handshake_server: 'www.microsoft.com',
        reality_handshake_server_port: 443,
        client_fingerprint: 'chrome',
        transport: 'tcp',
        vless_flow: 'xtls-rprx-vision',
        clients_managed: true,
        clients: [
          {
            id: 'cli_1',
            name: 'Телефон',
            enabled: true,
            uuid: '22222222-2222-4222-8222-222222222222',
            sub_id: 'sub123',
            up: 1024,
            down: 2048,
            total_limit_bytes: 1048576,
            expiry_time: 0,
            ip_limit: 2,
          },
        ],
      },
      {
        id: 'srv_awg_1',
        enabled: true,
        label: 'Домашний AWG',
        country: 'NL',
        protocol: 'awg',
        listen: '0.0.0.0',
        listen_port: 51820,
        public_host: 'awg.example.com',
        public_port: 51820,
        awg_version: '2.0',
        awg_local_address: '10.8.0.1/24',
        awg_private_key: '[REDACTED]',
        awg_server_public_key: 'srv-pub-key',
        awg_preshared_key: '[REDACTED]',
        clients_managed: false,
        clients: [],
      },
    ],
  };

  appStore.setState({
    edition: 'full',
    capabilities: { parental: true, server_inbounds: true },
    store,
    bootstrap: {
      edition: 'full',
      store,
      live: {
        lan_devices: [
          {
            ip: '192.168.1.50',
            mac: 'AA:BB:CC:DD:EE:01',
            hostname: 'work-laptop',
            online: true,
          },
          {
            ip: '192.168.1.60',
            mac: 'AA:BB:CC:DD:EE:02',
            hostname: 'kids-tablet',
            online: true,
          },
        ],
      },
    },
  });
  draftStore.initBaseline(store);
}

beforeEach(() => {
  initI18n('ru');
  vi.restoreAllMocks();
  closeAllModals();
  for (const t of getToasts()) dismissToast(t.id);
  seedStore();

  vi.spyOn(endpoints.devices, 'networkInterfaces').mockResolvedValue({
    ok: true,
    host_hints: {
      'AA:BB:CC:DD:EE:01': {
        name: 'Рабочий ноутбук',
        ipaddrs: ['192.168.1.50'],
        ip6addrs: [],
      },
      'AA:BB:CC:DD:EE:02': {
        name: 'Планшет',
        ipaddrs: ['192.168.1.60'],
        ip6addrs: [],
      },
    },
    dhcp_leases: {
      dhcp_leases: [
        { ipaddr: '192.168.1.50', macaddr: 'AA:BB:CC:DD:EE:01', hostname: 'work-laptop', expires: 3600 },
        { ipaddr: '192.168.1.60', macaddr: 'AA:BB:CC:DD:EE:02', hostname: 'kids-tablet', expires: 3600 },
      ],
      dhcp6_leases: [],
    },
    interfaces: [],
    devices: {},
  });

  vi.spyOn(endpoints.devices, 'qos').mockResolvedValue({
    ok: true,
    settings: {},
    runtime: { active: true },
    devices: [
      {
        ip: '192.168.1.50',
        custom_name: 'Рабочий ноутбук',
        mac: 'AA:BB:CC:DD:EE:01',
        qos_profile: 'gaming',
        base_profile: 'normal',
        qos_boost_until: 0,
        boost_duration_mins: 0,
        remaining_secs: 0,
      },
    ],
  });

  vi.spyOn(endpoints.store, 'get').mockImplementation(async () => appStore.getState().store!);
});

afterEach(() => {
  closeAllModals();
  for (const root of mountedRoots.splice(0)) {
    render(null, root);
    root.remove();
  }
  vi.restoreAllMocks();
});

describe('LocalDevicesView & DeviceEnrollModal', () => {
  it('assigns section, updates bandwidth limit, sends WoL, and opens DeviceEnrollModal with QR', async () => {
    const assignSpy = vi.spyOn(endpoints.devices, 'assign').mockResolvedValue({ ok: true });
    const limitSpy = vi.spyOn(endpoints.devices, 'limit').mockResolvedValue({ ok: true });
    const wolSpy = vi.spyOn(endpoints.devices, 'wol').mockResolvedValue({ ok: true });
    const enrollStatusSpy = vi.spyOn(endpoints.devices, 'enrollStatus').mockResolvedValue({
      ok: true,
      enrolled: false,
      pending: false,
      device_name: 'Home Router',
    });
    const enrollStartSpy = vi.spyOn(endpoints.devices, 'enrollStart').mockResolvedValue({
      ok: true,
      request_id: 'req_1',
      user_code: 'ABCD-1234',
      deep_link_tg: 'https://t.me/tachyon_bot?start=enroll_1',
      panel_fp: 'sha256:fp',
      expires_at: Math.floor(Date.now() / 1000) + 600,
    });

    const root = mount(
      <>
        <LocalDevicesView navKey="profile" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    expect(root.textContent).toContain('Рабочий ноутбук');
    expect(root.textContent).toContain('192.168.1.50');

    const card = root.querySelector('[data-device-ip="192.168.1.50"]') as HTMLElement;
    expect(card).not.toBeNull();

    // Assign section
    const sectionSelect = card.querySelector(
      '[data-device-section-select="192.168.1.50"]',
    ) as HTMLSelectElement;
    expect(sectionSelect).not.toBeNull();
    act(() => {
      sectionSelect.value = 'sec_direct';
      sectionSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(assignSpy).toHaveBeenCalledWith({
      ip: '192.168.1.50',
      target_type: 'section',
      target_id: 'sec_direct',
    });

    // Update bandwidth limit
    const downInput = card.querySelector(
      '[data-device-down="192.168.1.50"]',
    ) as HTMLInputElement;
    const upInput = card.querySelector(
      '[data-device-up="192.168.1.50"]',
    ) as HTMLInputElement;
    setInputValue(downInput, '100');
    setInputValue(upInput, '20');
    clickButtonByText(card, /^(ОК|Лимит|Применить лимит)$/i);
    await flushPromises();
    expect(limitSpy).toHaveBeenCalledWith({
      ip: '192.168.1.50',
      download_mbps: 100,
      upload_mbps: 20,
      limit_down_bps: 12_500_000,
      limit_up_bps: 2_500_000,
    });

    // Send Wake-on-LAN
    clickButtonByText(card, /WoL|Разбудить/i);
    await flushPromises();
    expect(wolSpy).toHaveBeenCalledWith({
      mac: 'AA:BB:CC:DD:EE:01',
      interface: 'br-lan',
    });

    // Open DeviceEnrollModal
    clickButtonByText(root, /Подключить устройство/i);
    await flushPromises();
    expect(enrollStatusSpy).toHaveBeenCalled();

    const dialog = root.querySelector('[role="dialog"]') as HTMLElement;
    expect(dialog).not.toBeNull();
    const inviteInput = dialog.querySelector(
      '[data-enroll-invite="true"]',
    ) as HTMLInputElement;
    setInputValue(inviteInput, 'tachyon://invite/abc?panel=https://panel.example.com');
    clickButtonByText(dialog, /Начать привязку|Получить код/i);
    await flushPromises();

    expect(enrollStartSpy).toHaveBeenCalled();
    expect(dialog.textContent).toContain('ABCD-1234');
    const qrImg = dialog.querySelector('img[alt="QR"]') as HTMLImageElement;
    expect(qrImg).not.toBeNull();
    expect(qrImg.src.startsWith('data:image/svg+xml,')).toBe(true);
  });
});

describe('ProfilesView & ProfileModal', () => {
  it('displays quota progress and saves new family profile with real schema fields', async () => {
    const saveSpy = vi.spyOn(endpoints.profiles, 'save').mockResolvedValue({ ok: true });
    const quotaSpy = vi.spyOn(endpoints.profiles, 'quota').mockResolvedValue({ ok: true });

    const root = mount(
      <>
        <ProfilesView navKey="profile" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    expect(root.textContent).toContain('Детский профиль');
    expect(root.textContent).toContain('45 / 120');

    // Quick quota action (+30m)
    clickButtonByText(root, /\+30/);
    await flushPromises();
    expect(quotaSpy).toHaveBeenCalledWith({ id: 'prof_kids', action: 'add30' });

    // Create new profile
    clickButtonByText(root, /Добавить профиль/i);
    await flushPromises();
    const dialog = root.querySelector('[role="dialog"]') as HTMLElement;
    expect(dialog).not.toBeNull();

    const labelInput = dialog.querySelector('[data-profile-label="true"]') as HTMLInputElement;
    const quotaInput = dialog.querySelector('[data-profile-quota="true"]') as HTMLInputElement;
    setInputValue(labelInput, 'Подросток');
    setInputValue(quotaInput, '180');

    clickButtonByText(dialog, /Сохранить/i);
    await flushPromises();

    expect(saveSpy).toHaveBeenCalledTimes(1);
    const payload = saveSpy.mock.calls[0][0];
    expect(payload.label).toBe('Подросток');
    expect(payload.daily_quota_minutes).toBe(180);
    expect(Array.isArray(payload.device_ips)).toBe(true);
    expect(Array.isArray(payload.blocked_domains)).toBe(true);
    expect(typeof payload.safe_search).toBe('boolean');
    expect(typeof payload.block_doh).toBe('boolean');
  });
});

describe('SchedulesView & ScheduleModal', () => {
  it('renders schedules and saves schedule rule using real ScheduleRule schema', async () => {
    const saveSpy = vi.spyOn(endpoints.schedules, 'save').mockResolvedValue({ ok: true });

    const root = mount(
      <>
        <SchedulesView navKey="schedule" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    expect(root.textContent).toContain('Ночной режим');
    expect(root.textContent).toContain('22:00');
    expect(root.textContent).toContain('08:00');

    clickButtonByText(root, /Добавить правило/i);
    await flushPromises();
    const dialog = root.querySelector('[role="dialog"]') as HTMLElement;
    expect(dialog).not.toBeNull();
    for (const dayLbl of ['Пн', 'Вт', 'Ср', 'Чт', 'Пт', 'Сб', 'Вс']) {
      expect(dialog.textContent).toContain(dayLbl);
    }

    const labelInput = dialog.querySelector('[data-schedule-label="true"]') as HTMLInputElement;
    const startInput = dialog.querySelector('[data-schedule-start="true"]') as HTMLInputElement;
    const endInput = dialog.querySelector('[data-schedule-end="true"]') as HTMLInputElement;
    setInputValue(labelInput, 'Школьные часы');
    if (startInput) setInputValue(startInput, '09:00');
    if (endInput) setInputValue(endInput, '14:00');

    clickButtonByText(dialog, /Сохранить/i);
    await flushPromises();

    expect(saveSpy).toHaveBeenCalledTimes(1);
    const payload = saveSpy.mock.calls[0][0];
    expect(payload.label).toBe('Школьные часы');
    expect(Array.isArray(payload.profile_refs)).toBe(true);
    expect(Array.isArray(payload.device_ips)).toBe(true);
    expect(typeof payload.dns_level).toBe('string');
  });
});

describe('GuestModeView', () => {
  it('updates draftStore dirtyCount on toggle and commits via applyAll()', async () => {
    const applyBatchSpy = vi
      .spyOn(endpoints.config, 'applyBatch')
      .mockResolvedValue({ ok: true, revision_id: 'rev_guest_1' });

    const root = mount(
      <>
        <GuestModeView navKey="guest_mode" />
        <ToastHost />
      </>,
    );
    await flushPromises();

    expect(draftStore.getDirtyCount()).toBe(0);

    const enabledRow = root.querySelector('[data-field-key="enabled"]') as HTMLElement;
    expect(enabledRow).not.toBeNull();
    const enabledToggle = enabledRow.querySelector('input[type="checkbox"], button[role="switch"]') as HTMLElement;
    expect(enabledToggle).not.toBeNull();
    act(() => {
      enabledToggle.click();
    });
    await flushPromises();

    expect(draftStore.getDirtyCount()).toBeGreaterThan(0);
    expect(draftStore.getField('guest_mode', 'enabled')).toBe(true);

    const isolateRow = root.querySelector('[data-field-key="isolate_lan"]') as HTMLElement;
    const isolateToggle = isolateRow.querySelector('input[type="checkbox"], button[role="switch"]') as HTMLElement;
    act(() => {
      isolateToggle.click();
    });
    await flushPromises();
    expect(draftStore.getDirtyCount()).toBe(2);

    await act(async () => {
      await draftStore.applyAll();
    });
    expect(applyBatchSpy).toHaveBeenCalledWith({
      apply: true,
      guest_mode: {
        enabled: true,
        isolate_lan: false,
      },
    });
    expect(draftStore.getDirtyCount()).toBe(0);
  });
});

describe('ServersView, ServerModal, ServerShareModal, ServerClientsModal', () => {
  it('renders server cards, opens Share QR modal, manages clients, and saves new server', async () => {
    const shareSpy = vi.spyOn(endpoints.servers, 'share').mockResolvedValue({
      ok: true,
      id: 'srv_vless_1',
      label: 'Внешний VLESS',
      protocol: 'vless',
      uri: 'vless://11111111-1111-4111-8111-111111111111@vpn.example.com:443?security=reality#DE',
      wg_conf: '',
      sub_url: '/sub/test-token-value',
    });
    const clientsSpy = vi.spyOn(endpoints.servers, 'clients').mockResolvedValue({
      ok: true,
      server_id: 'srv_vless_1',
      label: 'Внешний VLESS',
      protocol: 'vless',
      traffic_accounting_supported: true,
      clients_managed: true,
      active_count: 1,
      clients: [
        {
          id: 'cli_1',
          name: 'Телефон',
          enabled: true,
          status: 'active',
          uuid: '22222222-2222-4222-8222-222222222222',
          sub_id: 'sub123',
          up: 1024,
          down: 2048,
          total_limit_bytes: 1048576,
          expiry_time: 0,
          ip_limit: 2,
          uri: 'vless://22222222-2222-4222-8222-222222222222@vpn.example.com:443#phone',
          sub_url: '/sub/test-token-value/sub123',
        },
      ],
    });
    const toggleClientSpy = vi
      .spyOn(endpoints.servers, 'toggleClient')
      .mockResolvedValue({ ok: true });
    const resetTrafficSpy = vi
      .spyOn(endpoints.servers, 'resetClientTraffic')
      .mockResolvedValue({ ok: true });
    const deleteClientSpy = vi
      .spyOn(endpoints.servers, 'deleteClient')
      .mockResolvedValue({ ok: true });
    const saveServerSpy = vi
      .spyOn(endpoints.servers, 'save')
      .mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.servers, 'subWanStatus').mockResolvedValue({
      ok: true,
      sub_wan: {
        ready: true,
        enabled: false,
        openwrt_uhttpd_available: true,
        domain: '',
        port: 8449,
        cert_path: '',
        key_path: '',
        issues: [],
        wan_url: '',
      },
    });
    vi.spyOn(endpoints.servers, 'autoConfigure').mockResolvedValue({
      protocol: 'vless',
      listen_port: 8443,
      security: 'reality',
      server_uuid: '33333333-3333-4333-8333-333333333333',
      reality_private_key: 'gen-priv',
      reality_public_key: 'gen-pub',
      reality_short_id: '1234abcd',
      reality_handshake_server: 'www.microsoft.com',
      reality_handshake_server_port: 443,
      client_fingerprint: 'chrome',
      transport: 'tcp',
      vless_flow: 'xtls-rprx-vision',
    });

    const root = mount(
      <>
        <ServersView navKey="server" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    expect(root.textContent).toContain('Внешний VLESS');
    expect(root.textContent).toContain('Домашний AWG');

    const vlessCard = root.querySelector('[data-server-id="srv_vless_1"]') as HTMLElement;
    expect(vlessCard).not.toBeNull();

    // 1. Open Share QR modal
    clickButtonByText(vlessCard, /Подписка|QR/i);
    await flushPromises();
    expect(shareSpy).toHaveBeenCalledWith({ id: 'srv_vless_1' });
    let dialog = root.querySelector('[role="dialog"]') as HTMLElement;
    expect(dialog).not.toBeNull();
    const shareQr = dialog.querySelector('img[alt="QR"]') as HTMLImageElement;
    expect(shareQr).not.toBeNull();
    expect(shareQr.src.startsWith('data:image/svg+xml,')).toBe(true);
    act(() => closeAllModals());
    await flushPromises();

    // 2. Open Clients modal -> toggle, reset traffic, delete
    clickButtonByText(vlessCard, /Клиенты|Пиры/i);
    await flushPromises();
    expect(clientsSpy).toHaveBeenCalledWith('srv_vless_1');
    dialog = root.querySelector('[role="dialog"]') as HTMLElement;
    expect(dialog.textContent).toContain('Телефон');

    clickButtonByText(dialog, /Отключить/i);
    await flushPromises();
    expect(toggleClientSpy).toHaveBeenCalledWith({
      server_id: 'srv_vless_1',
      client_id: 'cli_1',
      enabled: false,
    });

    clickButtonByText(dialog, /Сбросить трафик/i);
    await flushPromises();
    expect(resetTrafficSpy).toHaveBeenCalledWith({
      server_id: 'srv_vless_1',
      client_id: 'cli_1',
    });

    clickButtonByText(dialog, /Удалить/i);
    await flushPromises();
    // Confirm dialog opens on top
    const dialogs = root.querySelectorAll('[role="dialog"]');
    const confirmModal = dialogs[dialogs.length - 1] as HTMLElement;
    clickButtonByText(confirmModal, /Удалить|Подтвердить/i);
    await flushPromises();
    expect(deleteClientSpy).toHaveBeenCalledWith({
      server_id: 'srv_vless_1',
      client_id: 'cli_1',
    });
    act(() => closeAllModals());
    await flushPromises();

    // 3. Create new server via QuickCreate -> ServerModal
    clickButtonByText(root, /Добавить сервер/i);
    const qInput = (await waitForEl(root, '[data-quick-create-name]')) as HTMLInputElement;
    setInputValue(qInput, 'Новый VLESS');
    act(() => (root.querySelector('[data-quick-create-confirm]') as HTMLButtonElement).click());
    await flushPromises();
    dialog = root.querySelector('[role="dialog"]') as HTMLElement;
    const labelInput = dialog.querySelector('[data-server-label="true"]') as HTMLInputElement;
    setInputValue(labelInput, 'Новый VLESS');
    clickButtonByText(dialog, /Авто-настройка/i);
    await flushPromises();
    clickButtonByText(dialog, /Сохранить/i);
    await flushPromises();

    expect(saveServerSpy).toHaveBeenCalledTimes(1);
    const savedPayload = saveServerSpy.mock.calls[0][0];
    expect(savedPayload.label).toBe('Новый VLESS');
    expect(savedPayload.protocol).toBe('vless');
    expect(savedPayload.listen_port).toBe(8443);
    expect(savedPayload.reality_private_key).toBe('gen-priv');
  });

  it('never overwrites [REDACTED] secret fields when editing an existing server', async () => {
    const saveServerSpy = vi
      .spyOn(endpoints.servers, 'save')
      .mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.servers, 'subWanStatus').mockResolvedValue({
      ok: true,
      sub_wan: { ready: true, enabled: false, issues: [] },
    });

    const root = mount(
      <>
        <ServersView navKey="server" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    const vlessCard = root.querySelector('[data-server-id="srv_vless_1"]') as HTMLElement;
    clickButtonByText(vlessCard, /Изменить/i);
    await flushPromises();
    const dialog = root.querySelector('[role="dialog"]') as HTMLElement;
    const labelInput = dialog.querySelector('[data-server-label="true"]') as HTMLInputElement;
    setInputValue(labelInput, 'Внешний VLESS (ред.)');
    clickButtonByText(dialog, /Сохранить/i);
    await flushPromises();

    expect(saveServerSpy).toHaveBeenCalledTimes(1);
    const saved = saveServerSpy.mock.calls[0][0];
    expect(saved.label).toBe('Внешний VLESS (ред.)');
    // Unchanged redacted secret fields stay intact as sentinel so backend never wipes them
    expect(saved.password).toBe('[REDACTED]');
    expect(saved.reality_private_key).toBe('[REDACTED]');
  });

  it('renders protocol forms for anytls, wdtt, tuic, hysteria2, shadowsocks, and mixed independent of socks_auth_enabled', async () => {
    vi.spyOn(endpoints.servers, 'subWanStatus').mockResolvedValue({
      ok: true,
      sub_wan: { ready: true, enabled: false, issues: [] },
    });

    const root = mount(
      <>
        <ServersView navKey="server" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    clickButtonByText(root, /Добавить сервер/i);
    const protoName = (await waitForEl(root, '[data-quick-create-name]')) as HTMLInputElement;
    setInputValue(protoName, 'Proto Test');
    act(() => (root.querySelector('[data-quick-create-confirm]') as HTMLButtonElement).click());
    await flushPromises();
    const dialog = root.querySelector('[role="dialog"]') as HTMLElement;
    const protoSelect = dialog.querySelector('#ty-srv-proto') as HTMLSelectElement;
    expect(protoSelect).not.toBeNull();

    const selectProto = (val: string) => {
      act(() => {
        protoSelect.value = val;
        protoSelect.dispatchEvent(new Event('change', { bubbles: true }));
      });
    };

    // anytls
    selectProto('anytls');
    await flushPromises();
    expect(dialog.querySelector('[data-server-anytls-padding="true"]')).not.toBeNull();
    expect(dialog.querySelector('[data-server-tls-block="true"]')).not.toBeNull();

    // wdtt
    selectProto('wdtt');
    await flushPromises();
    expect(dialog.querySelector('[data-server-wdtt-block="true"]')).not.toBeNull();
    expect(dialog.querySelector('[data-server-wdtt-mode="true"]')).not.toBeNull();

    // tuic: server_uuid + TLS
    selectProto('tuic');
    await flushPromises();
    expect(dialog.querySelector('[data-server-tuic-uuid="true"]')).not.toBeNull();
    expect(dialog.querySelector('[data-server-tls-block="true"]')).not.toBeNull();

    // hysteria2: TLS
    selectProto('hysteria2');
    await flushPromises();
    expect(dialog.querySelector('[data-server-tls-block="true"]')).not.toBeNull();

    // shadowsocks: plugin
    selectProto('shadowsocks');
    await flushPromises();
    expect(dialog.querySelector('[data-server-plugin="true"]')).not.toBeNull();

    // mixed: username/password independent of socks_auth_enabled (even when false in store)
    selectProto('mixed');
    await flushPromises();
    expect(dialog.querySelector('[data-server-http-mixed="true"]')).not.toBeNull();
    expect(dialog.querySelector('[data-server-username="true"]')).not.toBeNull();
  });

  it('opens global subscription modal and saves settings + rotated token without sending [REDACTED]', async () => {
    const saveSettingsSpy = vi
      .spyOn(endpoints.config, 'saveSettings')
      .mockResolvedValue({ ok: true });
    const saveSecretsSpy = vi
      .spyOn(endpoints.secrets, 'save')
      .mockResolvedValue({ ok: true, updated: ['server_subscription_token'] });
    vi.spyOn(endpoints.servers, 'subWanStatus').mockResolvedValue({
      ok: true,
      sub_wan: { ready: true, enabled: false, issues: [] },
    });

    const root = mount(
      <>
        <ServersView navKey="server" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    clickButtonByText(root, /Настроить подписку/i);
    await flushPromises();
    const dialog = root.querySelector('[role="dialog"]') as HTMLElement;
    expect(dialog).not.toBeNull();

    const hostInput = dialog.querySelector('[data-sub-host="true"]') as HTMLInputElement;
    setInputValue(hostInput, 'sub.example.com');
    const portInput = dialog.querySelector('[data-sub-port="true"]') as HTMLInputElement;
    setInputValue(portInput, '8443');

    // Rotate token explicitly
    clickButtonByText(dialog, /Сменить токен/i);
    await flushPromises();

    clickButtonByText(dialog, /Сохранить/i);
    await flushPromises();

    expect(saveSettingsSpy).toHaveBeenCalledTimes(1);
    const settingsPayload = saveSettingsSpy.mock.calls[0][0];
    expect(settingsPayload.server_subscription_host).toBe('sub.example.com');
    expect(settingsPayload.server_subscription_port).toBe(8443);
    expect('server_subscription_token' in settingsPayload).toBe(false);
    expect(JSON.stringify(settingsPayload)).not.toContain('[REDACTED]');

    expect(saveSecretsSpy).toHaveBeenCalledTimes(1);
    const secretPayload = saveSecretsSpy.mock.calls[0][0];
    expect(typeof secretPayload.server_subscription_token).toBe('string');
    expect(secretPayload.server_subscription_token).not.toBe('[REDACTED]');
    expect(secretPayload.server_subscription_token!.length).toBe(64);
  });
});

describe('DeviceEnrollModal offline bundle import', () => {
  it('sends expected_panel_fp and displays returned ack_uri', async () => {
    vi.spyOn(endpoints.devices, 'enrollStatus').mockResolvedValue({
      ok: true,
      enrolled: false,
      pending: false,
      panel_fp: '',
      device_name: 'Home Router',
    });
    const importSpy = vi.spyOn(endpoints.devices, 'enrollImportBundle').mockResolvedValue({
      ok: true,
      device_id: 'dev_1',
      ack_uri: 'tachyon://ack/xyz123',
      ack_json: '{"status":"applied"}',
    });

    const root = mount(
      <>
        <LocalDevicesView navKey="profile" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    clickButtonByText(root, /Подключить устройство/i);
    await flushPromises();
    const dialog = root.querySelector('[role="dialog"]') as HTMLElement;
    clickButtonByText(dialog, /Офлайн-пакет/i);
    await flushPromises();

    const bundleArea = dialog.querySelector('[data-enroll-bundle="true"]') as HTMLTextAreaElement;
    const fpInput = dialog.querySelector('[data-enroll-fp="true"]') as HTMLInputElement;
    setInputValue(bundleArea, '{"header":{"kind":"offline_enroll_response"}}');
    setInputValue(fpInput, 'sha256:expectedfp');
    clickButtonByText(dialog, /Импортировать пакет/i);
    await flushPromises();

    expect(importSpy).toHaveBeenCalledWith({
      bundle: '{"header":{"kind":"offline_enroll_response"}}',
      expected_panel_fp: 'sha256:expectedfp',
    });
    const ackBox = dialog.querySelector('[data-enroll-ack="true"]') as HTMLElement;
    expect(ackBox).not.toBeNull();
    const ackAreas = Array.from(ackBox.querySelectorAll('textarea')) as HTMLTextAreaElement[];
    expect(ackAreas.map((el) => el.value)).toEqual([
      'tachyon://ack/xyz123',
      '{"status":"applied"}',
    ]);
  });
});

describe('GuestModeView allowed_ports validation', () => {
  it('rejects invalid ports (70000 / abc) inline instead of silently dropping them', async () => {
    const root = mount(
      <>
        <GuestModeView navKey="guest_mode" />
        <ToastHost />
      </>,
    );
    await flushPromises();

    const portsRow = root.querySelector('[data-field-key="allowed_ports"]') as HTMLElement;
    expect(portsRow).not.toBeNull();
    const input = portsRow.querySelector('input[type="text"]') as HTMLInputElement;
    expect(input).not.toBeNull();

    setInputValue(input, '70000');
    clickButtonByText(portsRow, /Добавить/i);
    await flushPromises();
    expect(portsRow.querySelector('[role="alert"]')?.textContent).toMatch(/65535|диапазон/i);

    setInputValue(input, 'abc');
    clickButtonByText(portsRow, /Добавить/i);
    await flushPromises();
    expect(portsRow.querySelector('[role="alert"]')?.textContent).toMatch(/Некорректный порт|Invalid port/i);

    // Neither invalid port should have been added to draftStore
    expect(draftStore.getField('guest_mode', 'allowed_ports')).toEqual([80, 443]);
  });

  it('renders ServersView telemetry, pipeline toggle, quick templates, and ServerClientsModal expiry/edit', async () => {
    vi.spyOn(endpoints.servers, 'subWanStatus').mockResolvedValue({ ok: true, sub_wan: {} });
    vi.spyOn(endpoints.core, 'connections').mockResolvedValue({ connections: [], clash: { connections: [] } });
    vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({ ok: true, errors: {} });
    vi.spyOn(endpoints.servers, 'clients').mockResolvedValue({
      ok: true,
      clients: [
        {
          id: 'c_edit',
          name: 'Laptop',
          enabled: true,
          status: 'active',
          up: 10,
          down: 20,
          total_limit_bytes: 0,
          expiry_time: 0,
          ip_limit: 1,
        },
      ],
    });
    const saveClientSpy = vi.spyOn(endpoints.servers, 'saveClient').mockResolvedValue({ ok: true });

    const root = mount(
      <>
        <ServersView navKey="server" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // Live telemetry badge & status dot present
    expect(root.querySelector('[data-server-status-dot]')).not.toBeNull();
    expect(root.querySelector('[data-server-telemetry]')).not.toBeNull();

    // Switch to Pipeline mode & open Quick Templates via Add server button
    const pipeBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Конвейер'),
    ) as HTMLButtonElement;
    act(() => pipeBtn.click());
    expect(root.querySelector('[data-screen="servers"]')?.getAttribute('data-view-mode')).toBe(
      'pipeline',
    );
    clickButtonByText(root, /Добавить сервер/i);
    expect(await waitForEl(document, '[data-quick-create="server"]')).not.toBeNull();
    expect(document.querySelectorAll('[data-quick-template]').length).toBe(24);
    expect(document.querySelector('[data-quick-create-search]')).not.toBeNull();
    act(() => (document.querySelector('[data-quick-create="server"] button.btn') as HTMLButtonElement).click());

    // Open Clients modal -> verify expiry picker & inline edit save
    const cliBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Клиенты'),
    ) as HTMLButtonElement;
    act(() => cliBtn.click());
    await flushPromises();

    expect(document.querySelector('[data-new-client-expiry]')).not.toBeNull();
    act(() => (document.querySelector('[data-edit-client="c_edit"]') as HTMLButtonElement).click());
    const editForm = document.querySelector('[data-client-edit-form="c_edit"]') as HTMLElement;
    expect(editForm).not.toBeNull();
    const editName = editForm.querySelector('input[type="text"]') as HTMLInputElement;
    setInputValue(editName, 'Workstation');
    act(() => (document.querySelector('[data-save-client-edit="c_edit"]') as HTMLButtonElement).click());
    await flushPromises();
    expect(saveClientSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        client: expect.objectContaining({ id: 'c_edit', name: 'Workstation' }),
      }),
    );
  });

  it('round-trips client expiry_time in local time without UTC timezone shift', async () => {
    const localDt = new Date(2027, 5, 15, 14, 30, 0, 0);
    const expectedUnix = Math.floor(localDt.getTime() / 1000);
    const pad = (v: number) => String(v).padStart(2, '0');
    const expectedInput = `${localDt.getFullYear()}-${pad(localDt.getMonth() + 1)}-${pad(localDt.getDate())}T${pad(localDt.getHours())}:${pad(localDt.getMinutes())}`;

    vi.spyOn(endpoints.servers, 'clients').mockResolvedValue({
      ok: true,
      clients: [
        { id: 'c_exp', name: 'Phone', enabled: true, status: 'active', up: 0, down: 0, total_limit_bytes: 0, expiry_time: expectedUnix, ip_limit: 0 },
      ],
    });
    const saveClientSpy = vi.spyOn(endpoints.servers, 'saveClient').mockResolvedValue({ ok: true });
    const { ServerClientsModal } = await import('./ServerClientsModal');
    const root = mount(
      <>
        <ServerClientsModal serverId="srv_1" serverLabel="VLESS" protocol="vless" onClose={() => {}} />
        <ToastHost />
      </>,
    );
    await flushPromises();

    act(() => (root.querySelector('[data-edit-client="c_exp"]') as HTMLButtonElement).click());
    const editForm = root.querySelector('[data-client-edit-form="c_exp"]') as HTMLElement;
    const expiryInput = editForm.querySelector('input[type="datetime-local"]') as HTMLInputElement;
    expect(expiryInput.value).toBe(expectedInput);

    await act(async () => {
      (root.querySelector('[data-save-client-edit="c_exp"]') as HTMLButtonElement).click();
    });
    await flushPromises();
    expect(saveClientSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        client: expect.objectContaining({ id: 'c_exp', expiry_time: expectedUnix }),
      }),
    );
  });

  it('preserves real hostname and vendor in mergeLanDevices when custom_name and hint.name are empty', async () => {
    const { mergeLanDevices } = await import('./types');
    const store = {
      settings: {},
      sections: [],
      device_registry: {
        '192.168.1.50': { mac: 'AA:BB:CC:DD:EE:50', custom_name: '' },
      },
    };
    const liveLan = [
      { ip: '192.168.1.50', mac: 'AA:BB:CC:DD:EE:50', hostname: 'MacBook-Pro', vendor: 'Apple', online: true },
    ];
    const netPayload = {
      host_hints: {
        'AA:BB:CC:DD:EE:50': { ipaddrs: ['192.168.1.50'], name: '', offline: false },
      },
      dhcp_leases: { dhcp_leases: [] },
    };
    const list = mergeLanDevices(netPayload, null, store, liveLan);
    const dev = list.find((d) => d.ip === '192.168.1.50');
    expect(dev?.name).toBe('MacBook-Pro');
    expect(dev?.vendor).toBe('Apple');
  });

  it('hides TCP transport badge on AmneziaWG inbounds while keeping it on VLESS', async () => {
    const baseStore = (appStore.getState().store ?? {}) as Record<string, unknown>;
    const servers = (baseStore.servers as Array<Record<string, unknown>>).map((s) =>
      s.id === 'srv_awg_1' ? { ...s, transport: 'tcp' } : s,
    );
    appStore.setState({ store: { ...baseStore, servers } });

    vi.spyOn(endpoints.servers, 'subWanStatus').mockResolvedValue({ ok: true, sub_wan: {} });
    vi.spyOn(endpoints.core, 'connections').mockResolvedValue({ connections: [] });
    vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({ ok: true, errors: {} });

    const root = mount(<ServersView navKey="server" />);
    await flushPromises();

    const awgBadges = Array.from(
      root.querySelectorAll('[data-server-id="srv_awg_1"] .tachyon-studio-badge--transport'),
    ).map((el) => el.textContent?.trim());
    expect(awgBadges).not.toContain('TCP');

    const vlessBadges = Array.from(
      root.querySelectorAll('[data-server-id="srv_vless_1"] .tachyon-studio-badge--transport'),
    ).map((el) => el.textContent?.trim());
    expect(vlessBadges).toContain('TCP');
  });

  it('Wave 3: exposes extended ServerModal fields (MTProto/Tailscale/AWG/isolation), ServerShareModal CGNAT warning, and DeviceEnrollModal offline download', async () => {
    const srvMt = mount(
      <ServerModal initial={{ id: 's_mt', label: 'TG', protocol: 'mtproto', listen_port: 443 }} sections={[]} onClose={() => undefined} onSaved={() => undefined} />,
    );
    expect(srvMt.querySelector('[data-server-mtproto-block]')).not.toBeNull();
    expect(srvMt.querySelector('[data-server-isolation-block]')).not.toBeNull();
    const srvLabels = Array.from(srvMt.querySelectorAll('.ty-form-row__label')).map((el) => el.textContent ?? '');
    expect(srvLabels.some((lbl) => /[a-z]+_[a-z]+/.test(lbl))).toBe(false);

    const saveSrvSpy = vi.spyOn(endpoints.servers, 'save').mockResolvedValue({ ok: true });
    const srvTs = mount(
      <ServerModal initial={{ id: 's_ts', label: 'TS', protocol: 'tailscale', tailscale_exit_node: 'exit-1' }} sections={[]} onClose={() => undefined} onSaved={() => undefined} />,
    );
    expect(srvTs.querySelector('[data-server-ts-control-url]')).not.toBeNull();
    const saveTsBtn = Array.from(srvTs.querySelectorAll('button.btn-primary')).pop() as HTMLButtonElement;
    await act(async () => saveTsBtn.click());
    await flushPromises();
    const tsPayload = saveSrvSpy.mock.calls[0][0] as Record<string, unknown>;
    expect(tsPayload.tailscale_use_exit_node).toBe('exit-1');
    expect('tailscale_exit_node' in tsPayload).toBe(false);

    vi.spyOn(endpoints.servers, 'share').mockResolvedValue({
      ok: true,
      public_host: '100.64.1.5',
      uri: 'vless://u@100.64.1.5:443',
      fptn_token: 'fptn:tok',
      host_choices: [{ value: '100.64.1.5', label: 'CGNAT WAN' }],
    });
    const shareRoot = mount(
      <ServerShareModal serverId="s1" serverLabel="S1" protocol="fptn" onClose={() => undefined} />,
    );
    await flushPromises();
    expect(shareRoot.querySelector('.fkp-server-info-modal__container')).not.toBeNull();
    expect(shareRoot.querySelector('.fkp-server-info-modal__qr-col')).not.toBeNull();
    expect(shareRoot.querySelector('.fkp-server-info-modal__details-col')).not.toBeNull();
    expect(shareRoot.querySelector('[data-share-cgnat-warn]')).not.toBeNull();
    expect(shareRoot.querySelector('[data-share-mode-token]')).not.toBeNull();

    const gmRoot = mount(<GuestModeView navKey="guest_mode" />);
    expect(gmRoot.querySelectorAll('.tachyon-studio-panel').length).toBe(1);
    expect(gmRoot.querySelectorAll('.ty-schema-form').length).toBe(1);

    vi.spyOn(endpoints.devices, 'enrollStatus').mockResolvedValue({
      ok: true,
      enrolled: true,
      panel_fp: 'sha256:deadbeef',
    });
    vi.spyOn(endpoints.devices, 'enrollOfflineRequest').mockResolvedValue({
      ok: true,
      user_code: 'ABCD-1234',
      request_json: '{"req":1}',
    });
    const enrollRoot = mount(<DeviceEnrollModal onClose={() => undefined} />);
    await flushPromises();
    expect(enrollRoot.querySelector('[data-enroll-panel-fp]')?.textContent).toContain('sha256:deadbeef');
    const offlineTab = Array.from(enrollRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Офлайн'),
    ) as HTMLButtonElement;
    act(() => offlineTab.click());
    expect(enrollRoot.querySelector('[data-enroll-bundle-file]')).not.toBeNull();
    const genBtn = Array.from(enrollRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Сформировать офлайн-запрос'),
    ) as HTMLButtonElement;
    await act(async () => genBtn.click());
    await flushPromises();
    expect(enrollRoot.querySelector('[data-download-enroll-req]')).not.toBeNull();
  });

  it('Wave 11: ServersView mounts wizard/Telegram enroll/strip/grouped filters and Profiles/Schedules support reorder + avatars', async () => {
    const srvRoot = mount(
      <>
        <ServersView navKey="server" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();
    expect(srvRoot.querySelector('.tachyon-inbounds-strip')).not.toBeNull();
    expect(srvRoot.querySelector('[data-servers-wizard-btn]')).not.toBeNull();
    expect(srvRoot.querySelector('[data-servers-telegram-enroll]')).toBeNull();
    expect(srvRoot.querySelector('[data-quick-server-toggle]')).toBeNull();
    const filterBtn = srvRoot.querySelector('.tachyon-studio-filter-trigger') as HTMLButtonElement;
    expect(filterBtn.textContent).toContain('Все протоколы');
    act(() => filterBtn.click());
    expect(srvRoot.querySelector('.tachyon-studio-filter-menu')?.textContent).toContain('VLESS / Trojan / TLS');
    expect(srvRoot.querySelector('[data-move-up]')).not.toBeNull();

    const profRoot = mount(<ProfilesView navKey="profile" />);
    await flushPromises();
    expect(profRoot.querySelector('[data-profile-avatar="child"]')).not.toBeNull();
    expect(profRoot.querySelector('[data-move-up]')).not.toBeNull();

    const schedRoot = mount(<SchedulesView navKey="schedule" />);
    await flushPromises();
    expect(schedRoot.querySelector('[data-move-up]')).not.toBeNull();
  });

  it('beta.8 parity: ServerModal handles mieru port ranges, AWG 3.1 auto-defaults, conditional visibility, and live choices', async () => {
    vi.spyOn(endpoints.diagnostics, 'inboundsCheck').mockResolvedValue({
      success: true,
      lan_ip: '192.168.50.1',
      wan_ip: '203.0.113.5',
      ddns_domain: 'home.example.org',
    });
    const saveSrvSpy = vi.spyOn(endpoints.servers, 'save').mockResolvedValue({ ok: true });

    // 1. New VLESS Reality: auto-populates reality_short_id, exposes datalists, hides plugin_opts/client_fingerprint on TLS
    const vlessRoot = mount(
      <>
        <ServerModal initial={null} sections={[]} onClose={() => undefined} onSaved={() => undefined} />
        <ToastHost />
      </>,
    );
    await flushPromises();

    const listenInput = vlessRoot.querySelector('#ty-srv-listen') as HTMLInputElement;
    expect(listenInput).not.toBeNull();
    act(() => listenInput.focus());
    await flushPromises();
    const listenOptsText = Array.from(vlessRoot.querySelectorAll('[role="option"]')).map((o) => o.textContent ?? '').join(' ');
    expect(listenOptsText).toContain('192.168.50.1');

    const pubHostInput = vlessRoot.querySelector('#ty-srv-pub-host') as HTMLInputElement;
    expect(pubHostInput).not.toBeNull();
    act(() => pubHostInput.focus());
    await flushPromises();
    const pubHostOptsText = Array.from(vlessRoot.querySelectorAll('[role="option"]')).map((o) => o.textContent ?? '').join(' ');
    expect(pubHostOptsText).toContain('home.example.org');

    const shortIdInput = Array.from(vlessRoot.querySelectorAll('.ty-form-row')).find((r) =>
      r.textContent?.includes('Короткий ID Reality'),
    )?.querySelector('input') as HTMLInputElement;
    expect(shortIdInput.value).toMatch(/^[0-9a-f]{8}$/);

    // Switch VLESS security -> tls: client_fingerprint hides, TLS block shows
    const secSelect = vlessRoot.querySelector('#ty-srv-sec-mode') as HTMLSelectElement;
    act(() => {
      secSelect.value = 'tls';
      secSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(vlessRoot.textContent).not.toContain('Отпечаток TLS (Fingerprint)');

    // Switch protocol -> trojan: no 'reality' option
    const protoSelect = vlessRoot.querySelector('#ty-srv-proto') as HTMLSelectElement;
    act(() => {
      protoSelect.value = 'trojan';
      protoSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    const trojanSecOpts = Array.from(
      (vlessRoot.querySelector('#ty-srv-sec-mode') as HTMLSelectElement).options,
    ).map((o) => o.value);
    expect(trojanSecOpts).toEqual(['tls', 'none']);

    // Switch protocol -> shadowtls: no TLS block, only v3 and v2
    act(() => {
      protoSelect.value = 'shadowtls';
      protoSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(vlessRoot.querySelector('[data-server-tls-block="true"]')).toBeNull();

    // Switch protocol -> tewfai: renders TLS block
    act(() => {
      protoSelect.value = 'tewfai';
      protoSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(vlessRoot.querySelector('[data-server-tls-block="true"]')).not.toBeNull();

    // Switch protocol -> masque: has server_username
    act(() => {
      protoSelect.value = 'masque';
      protoSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(vlessRoot.textContent).toContain('Логин');

    // Switch protocol -> tailscale: hides listen/listen_port/open_firewall_port & shows Admin Console link
    act(() => {
      protoSelect.value = 'tailscale';
      protoSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(vlessRoot.querySelector('#ty-srv-listen')).toBeNull();
    expect(vlessRoot.querySelector('#ty-srv-fw')).toBeNull();
    expect(vlessRoot.querySelector('a[href="https://login.tailscale.com/admin/settings/keys"]')).not.toBeNull();

    // 2. Mieru port range save
    const mieruRoot = mount(
      <>
        <ServerModal
          initial={{ id: 'srv_m1', label: 'Mieru', protocol: 'mieru', listen_port: '2012-2022' }}
          sections={[]}
          onClose={() => undefined}
          onSaved={() => undefined}
        />
        <ToastHost />
      </>,
    );
    await flushPromises();
    const mieruPortInput = mieruRoot.querySelector('[data-mieru-port="true"]') as HTMLInputElement;
    expect(mieruPortInput.value).toBe('2012-2022');
    clickButtonByText(mieruRoot, /Сохранить/i);
    await flushPromises();
    expect(saveSrvSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        protocol: 'mieru',
        listen_port: 2012,
        listen_port_range: '2012-2022',
      }),
    );

    // 3. AWG 3.1 auto-defaults
    const awgRoot = mount(
      <>
        <ServerModal
          initial={{ id: 'srv_a1', label: 'AWG', protocol: 'awg', listen_port: 51820, awg_version: '2.0' }}
          sections={[]}
          onClose={() => undefined}
          onSaved={() => undefined}
        />
        <ToastHost />
      </>,
    );
    await flushPromises();
    const awgVerSelect = Array.from(awgRoot.querySelectorAll('.ty-form-row'))
      .find((r) => r.textContent?.includes('Версия AWG'))
      ?.querySelector('select') as HTMLSelectElement;
    act(() => {
      awgVerSelect.value = '3.1';
      awgVerSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(awgRoot.textContent).toContain('ContentPaddingAddition');
    expect(awgRoot.textContent).toContain('Rekey After Time');
    expect(awgRoot.textContent).toContain('Случайные трейлеры');
  });

  it('beta.8 parity: ServerClientsModal sends wg_public_key, appends ?format=conf, and pre-generates UUID for tewfai', async () => {
    const { ServerClientsModal } = await import('./ServerClientsModal');
    vi.spyOn(endpoints.servers, 'clients').mockResolvedValue({
      ok: true,
      server_id: 'srv_awg_1',
      label: 'Домашний AWG',
      protocol: 'awg',
      clients_managed: true,
      active_count: 1,
      clients: [
        {
          id: 'p1',
          name: 'PeerPubOnly',
          enabled: true,
          status: 'active',
          wg_public_key: 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=',
          wg_client_ip: '10.8.0.5/32',
          wg_conf: '',
          sub_url: '/sub/tok/p1',
          expiry_time: 0,
        },
      ],
    });
    const saveClientSpy = vi.spyOn(endpoints.servers, 'saveClient').mockResolvedValue({ ok: true });
    const writeTextSpy = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(window, 'isSecureContext', { value: true, configurable: true });
    Object.assign(navigator, { clipboard: { writeText: writeTextSpy } });

    const awgCliRoot = mount(
      <>
        <ServerClientsModal
          serverId="srv_awg_1"
          serverLabel="Домашний AWG"
          protocol="awg"
          onClose={() => undefined}
        />
        <ToastHost />
      </>,
    );
    await flushPromises();

    expect(awgCliRoot.querySelector('[data-wg-pubkey-only="true"]')).not.toBeNull();
    expect(awgCliRoot.querySelector('[data-copy-client-pubkey="p1"]')).not.toBeNull();
    clickButtonByText(awgCliRoot, /Подписка|Sub URL/i);
    await flushPromises();
    expect(writeTextSpy).toHaveBeenCalledWith(expect.stringContaining('?format=conf'));

    const nameInput = awgCliRoot.querySelector('input[placeholder*="Имя"]') as HTMLInputElement;
    const keyInput = awgCliRoot.querySelector('[data-new-client-secret="true"]') as HTMLInputElement;
    setInputValue(nameInput, 'Tablet');
    setInputValue(keyInput, 'BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=');
    clickButtonByText(awgCliRoot, /Добавить/i);
    await flushPromises();
    expect(saveClientSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        client: expect.objectContaining({
          name: 'Tablet',
          wg_public_key: 'BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=',
        }),
      }),
    );

    // TewFai pre-generates UUIDv4
    const tewRoot = mount(
      <ServerClientsModal serverId="srv_t1" serverLabel="TewFai" protocol="tewfai" onClose={() => undefined} />,
    );
    await flushPromises();
    const tewSecret = tewRoot.querySelector('[data-new-client-secret="true"]') as HTMLInputElement;
    expect(tewSecret.value).toMatch(/^[0-9a-f-]{36}$/i);
  });

  it('beta.8 parity: ServerShareModal rebuilds AWG conf by version, shows PAC for HTTP+TLS, and closes QR zoom on Esc', async () => {
    vi.spyOn(endpoints.servers, 'share').mockResolvedValue({
      ok: true,
      id: 'srv_awg_1',
      protocol: 'awg',
      awg_version: '3.1',
      wg_conf: '[Interface]\nPrivateKey = k\nJc = 4\nS1 = 20\nS3 = 20\nI1 = <r 32>\nHeaderProtectionKey = hpk\nRandomTrailers = on\n\n[Peer]\nPublicKey = spub\nEndpoint = 1.2.3.4:51820\n',
      vpn_uri: 'vpn://mock',
    });

    const awgShare = mount(
      <>
        <ServerShareModal serverId="srv_awg_1" serverLabel="AWG" protocol="awg" onClose={() => undefined} />
        <ToastHost />
      </>,
    );
    await flushPromises();

    expect(awgShare.querySelector('[data-awg-qr-format-hint="true"]')).not.toBeNull();
    const verSelect = awgShare.querySelector('#ty-share-awg-ver') as HTMLSelectElement;
    const optValues = Array.from(verSelect.options).map((o) => o.value);
    expect(optValues).toContain('1.0');
    expect(optValues).toContain('wg');

    act(() => {
      verSelect.value = '1.0';
      verSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    const confArea = awgShare.querySelector('textarea.fkp-server-info-modal__link:last-of-type') as HTMLTextAreaElement;
    expect(confArea.value).not.toContain('HeaderProtectionKey');
    expect(confArea.value).not.toContain('I1 =');
    expect(confArea.value).not.toContain('S3 =');
    expect(awgShare.querySelector('[data-share-awg-warn="true"]')).not.toBeNull();

    // Open QR zoom and close on Esc
    const qrImg = awgShare.querySelector('.fkp-server-info-modal__qr-image') as HTMLImageElement;
    act(() => qrImg.click());
    await flushPromises();
    expect(awgShare.querySelector('.fkp-server-qr-zoom-overlay')).not.toBeNull();
    act(() => {
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    await flushPromises();
    expect(awgShare.querySelector('.fkp-server-qr-zoom-overlay')).toBeNull();

    // HTTP + TLS PAC block
    vi.spyOn(endpoints.servers, 'share').mockResolvedValue({
      ok: true,
      id: 'srv_http_1',
      protocol: 'http',
      security: 'tls',
      public_host: 'proxy.example.com',
      listen_port: 8443,
      uri: 'https://u:p@proxy.example.com:8443#HTTP',
    });
    const httpShare = mount(
      <ServerShareModal serverId="srv_http_1" serverLabel="HTTP" protocol="http" onClose={() => undefined} />,
    );
    await flushPromises();
    expect(httpShare.querySelector('[data-share-proto-badge="true"]')?.textContent).toContain('+ TLS');
    expect(httpShare.querySelector('[data-share-pac-block="true"]')?.textContent).toContain('FindProxyForURL');
  });

  it('beta.8 parity: ProfileModal/ScheduleModal validate domains, ServerSubscriptionModal allows mtproto, and DeviceEnrollModal/LocalDevicesView match beta8', async () => {
    const { ProfileModal } = await import('./ProfileModal');
    const profSave = vi.spyOn(endpoints.profiles, 'save').mockResolvedValue({ ok: true });
    const profRoot = mount(
      <ProfileModal initial={null} deviceChoices={[]} onClose={() => undefined} onSaved={() => undefined} />,
    );
    setInputValue(profRoot.querySelector('[data-profile-label="true"]') as HTMLInputElement, 'Test');
    setInputValue(profRoot.querySelector('#ty-prof-domains') as HTMLTextAreaElement, 'invalid domain!!');
    clickButtonByText(profRoot, /Сохранить/i);
    await flushPromises();
    expect(profSave).not.toHaveBeenCalled();
    expect(profRoot.querySelector('[role="alert"]')).not.toBeNull();

    const { ServerSubscriptionModal } = await import('./ServerSubscriptionModal');
    const subRoot = mount(
      <ServerSubscriptionModal
        settings={{ server_subscription_mode: 'selected' }}
        servers={[{ id: 'srv_mt', label: 'TG', protocol: 'mtproto', enabled: true }]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(subRoot.querySelector('[data-sub-wan-cert-notice="true"]')).not.toBeNull();
    expect(subRoot.textContent).not.toContain('не поддерживается в подписке');

    vi.useFakeTimers();
    try {
      vi.spyOn(endpoints.devices, 'enrollStatus').mockResolvedValue({ ok: true, enrolled: false, pending: false });
      vi.spyOn(endpoints.devices, 'enrollStart').mockResolvedValue({
        ok: true,
        user_code: 'CODE-99',
        deep_link_tg: 'https://t.me/bot?start=99',
        panel_fp: 'TP-1234',
      });
      const pollSpy = vi.spyOn(endpoints.devices, 'enrollPoll').mockResolvedValue({ ok: true, enrolled: false });
      const enrollRoot = mount(<DeviceEnrollModal onClose={() => undefined} />);
      await act(async () => {
        await Promise.resolve();
      });
      setInputValue(enrollRoot.querySelector('[data-enroll-invite="true"]') as HTMLInputElement, 'tachyon://invite/x');
      clickButtonByText(enrollRoot, /Начать привязку/i);
      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(enrollRoot.querySelector('[data-enroll-open-tg="true"]')).not.toBeNull();
      expect(enrollRoot.querySelector('[data-enroll-pending-fp="true"]')?.textContent).toContain('TP-1234');
      await act(async () => {
        vi.advanceTimersByTime(2600);
        await Promise.resolve();
      });
      expect(pollSpy).toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it('parity A: ServersView toolbar removes Sub-WAN/Templates/Telegram, moves Sub-WAN to ServerSubscriptionModal details, gates Clients & Share/QR, and renders dynamic AWG version badge', async () => {
    const baseStore = (appStore.getState().store ?? {}) as Record<string, unknown>;
    const servers = [
      ...(baseStore.servers as Array<Record<string, unknown>>),
      { id: 'srv_awg_31', enabled: true, label: 'AWG 31', protocol: 'awg', listen_port: 51821, awg_version: '3.1' },
      { id: 'srv_mtproto', enabled: true, label: 'TG MTProto', protocol: 'mtproto', listen_port: 443 },
      { id: 'srv_shadowtls', enabled: true, label: 'ShadowTLS', protocol: 'shadowtls', listen_port: 8443 },
      { id: 'srv_ts', enabled: true, label: 'Tailscale', protocol: 'tailscale' },
      { id: 'srv_json', enabled: true, label: 'Raw JSON', protocol: 'json_inbound' },
    ];
    appStore.setState({ store: { ...baseStore, servers } });

    vi.spyOn(endpoints.servers, 'subWanStatus').mockResolvedValue({
      ok: true,
      sub_wan: { ready: true, enabled: false, domain: 'sub.example.com', port: 8449, cert_path: '', key_path: '', issues: [] },
    });
    const subWanApplySpy = vi.spyOn(endpoints.servers, 'subWanApply').mockResolvedValue({
      ok: true,
      sub_wan: { enabled: true, wan_url: 'https://sub.example.com:8449/sub/tok' },
    });
    vi.spyOn(endpoints.core, 'connections').mockResolvedValue({ connections: [] });
    vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({ ok: true, errors: {} });

    const root = mount(
      <>
        <ServersView navKey="server" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // Toolbar must not have Sub-WAN HTTPS, duplicate Шаблоны, or Connect via Telegram
    expect(root.textContent).not.toContain('Sub-WAN HTTPS');
    expect(root.querySelector('[data-quick-server-toggle]')).toBeNull();
    expect(root.querySelector('[data-servers-telegram-enroll]')).toBeNull();
    expect(root.querySelector('[data-sub-wan-panel]')).toBeNull();

    // Dynamic AWG version badge
    expect(root.querySelector('[data-server-id="srv_awg_1"]')?.textContent).toContain('AWG 2.0');
    expect(root.querySelector('[data-server-id="srv_awg_31"]')?.textContent).toContain('AWG 3.1');

    // Clients button gated to MULTI_USER_SERVER_PROTOCOLS
    const vlessCard = root.querySelector('[data-server-id="srv_vless_1"]') as HTMLElement;
    const mtprotoCard = root.querySelector('[data-server-id="srv_mtproto"]') as HTMLElement;
    const shadowtlsCard = root.querySelector('[data-server-id="srv_shadowtls"]') as HTMLElement;
    const tsCard = root.querySelector('[data-server-id="srv_ts"]') as HTMLElement;
    const jsonCard = root.querySelector('[data-server-id="srv_json"]') as HTMLElement;

    expect(vlessCard.textContent).toContain('Клиенты');
    expect(mtprotoCard.textContent).not.toContain('Клиенты');
    expect(shadowtlsCard.textContent).not.toContain('Клиенты');
    expect(tsCard.textContent).not.toContain('Клиенты');
    expect(jsonCard.textContent).not.toContain('Клиенты');

    // Share / QR hidden on tailscale & json_inbound, visible on vless & mtproto
    expect(vlessCard.textContent).toContain('QR');
    expect(mtprotoCard.textContent).toContain('QR');
    expect(tsCard.textContent).not.toContain('QR');
    expect(jsonCard.textContent).not.toContain('QR');

    // Sub-WAN lives inside <details> in ServerSubscriptionModal
    clickButtonByText(root, /Настроить подписку/i);
    await flushPromises();
    const dialog = root.querySelector('[role="dialog"]') as HTMLElement;
    const details = dialog.querySelector('details[data-sub-wan-details="true"]') as HTMLDetailsElement;
    expect(details).not.toBeNull();
    details.open = true;
    const applySubWanBtn = Array.from(details.querySelectorAll('button')).find((b) =>
      /Sub-WAN|Применить/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    expect(applySubWanBtn).not.toBeNull();
    act(() => applySubWanBtn.click());
    await flushPromises();
    expect(subWanApplySpy).toHaveBeenCalledTimes(1);
  });

  it('parity B: ServerModal enforces port-range gating, json_inbound firewall default, reverse-proxy auto-fill, vless_flow gating, reality port, openconnect cleanup, tailscale/mtproto defaults, and AWG 3.1 gating', async () => {
    const saveSpy = vi.spyOn(endpoints.servers, 'save').mockResolvedValue({ ok: true });
    const root = mount(
      <>
        <ServerModal initial={null} sections={[]} onClose={() => undefined} onSaved={() => undefined} />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // 1. listen_port_range hidden on VLESS, shown on Hysteria2
    expect(root.querySelector('#ty-srv-port-range')).toBeNull();

    // 4. vless_flow shown for VLESS + TCP + Reality, hidden when transport != tcp or security === none
    expect(root.querySelector('[data-server-vless-flow="true"]')).not.toBeNull();
    const transSelect = root.querySelector('#ty-srv-trans') as HTMLSelectElement;
    act(() => {
      transSelect.value = 'ws';
      transSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(root.querySelector('[data-server-vless-flow="true"]')).toBeNull();
    act(() => {
      transSelect.value = 'tcp';
      transSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    const secSelect = root.querySelector('#ty-srv-sec-mode') as HTMLSelectElement;
    act(() => {
      secSelect.value = 'none';
      secSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(root.querySelector('[data-server-vless-flow="true"]')).toBeNull();

    // 5. reality_handshake_server_port (default 443) shown when security === reality
    act(() => {
      secSelect.value = 'reality';
      secSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    const realityPortInput = root.querySelector('[data-server-reality-port="true"]') as HTMLInputElement;
    expect(realityPortInput).not.toBeNull();
    expect(realityPortInput.value).toBe('443');

    // 3. behind_reverse_proxy toggled true auto-fills listen='127.0.0.1' and open_firewall_port=false
    const rproxyToggle = root.querySelector('[data-server-reverse-proxy="true"]') as HTMLElement;
    const fwToggle = root.querySelector('#ty-srv-fw') as HTMLElement;
    const listenInput = root.querySelector('#ty-srv-listen') as HTMLInputElement;
    expect(listenInput.value).toBe('0.0.0.0');
    act(() => rproxyToggle.click());
    await flushPromises();
    expect(listenInput.value).toBe('127.0.0.1');
    expect(fwToggle.getAttribute('aria-checked')).toBe('false');

    // 1b. hysteria2 shows listen_port_range
    const protoSelect = root.querySelector('#ty-srv-proto') as HTMLSelectElement;
    act(() => {
      protoSelect.value = 'hysteria2';
      protoSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(root.querySelector('#ty-srv-port-range')).not.toBeNull();

    // 6. openconnect removes server_username / password
    act(() => {
      protoSelect.value = 'openconnect';
      protoSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(root.querySelector('#ty-srv-password')).toBeNull();
    expect(root.textContent).not.toContain('Логин');

    // 2. json_inbound defaults open_firewall_port to false
    act(() => {
      protoSelect.value = 'json_inbound';
      protoSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect((root.querySelector('#ty-srv-fw') as HTMLElement).getAttribute('aria-checked')).toBe('false');

    // 7. tailscale_control_url default & mtproto_tolerate_time_skewness boolean
    act(() => {
      protoSelect.value = 'tailscale';
      protoSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    const tsCtrl = root.querySelector('[data-server-ts-control-url="true"]') as HTMLInputElement;
    expect(tsCtrl.value).toBe('https://controlplane.tailscale.com');

    const mtRoot = mount(
      <ServerModal
        initial={{ id: 'srv_mt_new', label: 'MT', protocol: 'mtproto', listen_port: 443 }}
        sections={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    clickButtonByText(mtRoot, /Сохранить/i);
    await flushPromises();
    expect(saveSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        protocol: 'mtproto',
        mtproto_tolerate_time_skewness: expect.any(Boolean),
      }),
    );

    // 8. AWG 3.1-only fields (awg_random_trailers, awg_disable_cookies, awg_s3, awg_s4) gated on awg_version === '3.1'
    const awgRoot = mount(
      <ServerModal
        initial={{ id: 'srv_awg_gate', label: 'AWG', protocol: 'awg', listen_port: 51820, awg_version: '3.0' }}
        sections={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    expect(awgRoot.textContent).not.toContain('AWG S3');
    expect(awgRoot.textContent).not.toContain('AWG S4');
    expect(awgRoot.textContent).not.toContain('Случайные трейлеры');
    const awgVerSel = Array.from(awgRoot.querySelectorAll('.ty-form-row'))
      .find((r) => r.textContent?.includes('Версия AWG'))
      ?.querySelector('select') as HTMLSelectElement;
    act(() => {
      awgVerSel.value = '3.1';
      awgVerSel.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await flushPromises();
    expect(awgRoot.textContent).toContain('AWG S3');
    expect(awgRoot.textContent).toContain('AWG S4');
    expect(awgRoot.textContent).toContain('Случайные трейлеры');
  });

  it('parity C: SchedulesView renders individual section badges and GuestModeView defaults notify=true and clamps daily_time_limit <= 1440', async () => {
    const baseStore = (appStore.getState().store ?? {}) as Record<string, unknown>;
    const schedules = [
      ...(baseStore.schedules as Array<Record<string, unknown>>),
      {
        id: 'sched_secs',
        enabled: true,
        label: 'По секциям',
        target: 'sections',
        sections: ['sec_main', 'sec_unknown'],
        action: 'block',
        days: [],
      },
    ];
    const guestClean = { enabled: false, mode: 'selected' };
    appStore.setState({ store: { ...baseStore, schedules, guest_mode: guestClean } });
    draftStore.initBaseline({ ...baseStore, schedules, guest_mode: guestClean });

    const schedRoot = mount(<SchedulesView navKey="schedule" />);
    await flushPromises();
    const secCard = schedRoot.querySelector('[data-schedule-id="sched_secs"]') as HTMLElement;
    expect(secCard).not.toBeNull();
    expect(secCard.querySelector('[data-schedule-section-badge="sec_main"]')?.textContent).toContain('Основной маршрут');
    expect(secCard.querySelector('[data-schedule-section-badge="sec_unknown"]')?.textContent).toContain('sec_unknown');

    const guestRoot = mount(<GuestModeView navKey="guest_mode" />);
    await flushPromises();
    const notifyRow = guestRoot.querySelector('[data-field-key="notify"]') as HTMLElement;
    const notifyToggle = notifyRow.querySelector('input[type="checkbox"], button[role="switch"]') as HTMLElement;
    expect(notifyToggle.getAttribute('aria-checked')).toBe('true');

    const timeLimitRow = guestRoot.querySelector('[data-field-key="daily_time_limit"]') as HTMLElement;
    const timeLimitInput = timeLimitRow.querySelector('input[type="number"]') as HTMLInputElement;
    setInputValue(timeLimitInput, '2000');
    await flushPromises();
    expect(draftStore.getField('guest_mode', 'daily_time_limit')).toBeLessThanOrEqual(1440);

    // Guest devices uses checkbox SearchableMultiSelect instead of bare datalist
    const guestDevicesRow = guestRoot.querySelector('[data-field-key="guest_devices"]') as HTMLElement;
    const trigger = guestDevicesRow.querySelector('.tachyon-ms__trigger') as HTMLButtonElement;
    expect(trigger).not.toBeNull();
    act(() => trigger.click());
    await flushPromises();
    expect(guestDevicesRow.querySelector('input[type="checkbox"]')).not.toBeNull();
  });

  it('extractLanDevices sorts named reachable devices first, skips kernel netdevs, and supports MAC registry keys + vendor fallback', async () => {
    const { extractLanDevices, buildLanDeviceMultiSelectChoices } = await import('./lanDeviceChoices');
    const devices = extractLanDevices(
      {
        device_registry: {
          'AA:BB:CC:DD:EE:01': { custom_name: 'TV-LivingRoom' },
        },
      } as never,
      [
        { ip: '192.168.1.103', mac: '00:A6:2B:DD:79:B4', hostname: '', vendor: 'LAN Client', reachable: true },
        { ip: '192.168.1.143', mac: 'D8:5E:D3:AF:D9:6A', hostname: 'Dushnilin-PC', vendor: 'LAN Client', reachable: true },
        { ip: '192.168.1.155', mac: '11:22:33:44:55:66', hostname: '', vendor: 'Private MAC', reachable: false },
        { ip: '192.168.1.160', mac: '22:33:44:55:66:77', hostname: '', vendor: 'Sony Corp.', reachable: true },
      ],
      {
        interfaces: [],
        devices: {
          'br-lan': { name: 'br-lan', up: true, mac: 'DE:AD:BE:EF:00:01', ipaddrs: ['192.168.1.1/24'] },
          eth0: { name: 'eth0', up: true, mac: 'DE:AD:BE:EF:00:02', ipaddrs: [] },
        },
      },
    );
    expect(devices.some((d) => d.mac === 'DE:AD:BE:EF:00:01')).toBe(false);
    expect(devices.some((d) => d.mac === 'DE:AD:BE:EF:00:02')).toBe(false);
    expect(devices.map((d) => d.ip || d.mac)).toEqual([
      '192.168.1.143',
      '192.168.1.160',
      '192.168.1.103',
      'AA:BB:CC:DD:EE:01',
      '192.168.1.155',
    ]);
    const choices = buildLanDeviceMultiSelectChoices(devices, 'ip_or_mac', ['aa:bb:cc:dd:ee:01']);
    expect(choices[0].label).toBe('Dushnilin-PC (192.168.1.143)');
    expect(choices[1].label).toBe('Sony Corp. (192.168.1.160)');
    expect(choices.some((c) => c.label.includes('TV-LivingRoom (MAC: AA:BB:CC:DD:EE:01)'))).toBe(true);
    expect(choices.some((c) => c.label.includes('aa:bb:cc:dd:ee:01'))).toBe(false);
  });

  it('persists ServersView viewMode in uiPrefs.studio_views.servers', async () => {
    window.localStorage.removeItem('tachyon_studio_view_servers');
    const savePrefsSpy = vi.spyOn(endpoints.prefs, 'save').mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.core, 'connections').mockResolvedValue({ connections: [] });
    vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({ ok: true, errors: {} });
    appStore.setState({
      store: { sections: [], servers: [] },
      status: { running: true },
      uiPrefs: { studio_views: { servers: 'pipeline' } },
    });

    const root = mount(<ServersView navKey="server" />);
    await flushPromises();

    expect(root.querySelector('[data-screen="servers"]')?.getAttribute('data-view-mode')).toBe(
      'pipeline',
    );

    const cardsBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      /карточк|cards/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    expect(cardsBtn).toBeDefined();
    act(() => cardsBtn.click());
    await flushPromises();

    expect(root.querySelector('[data-screen="servers"]')?.getAttribute('data-view-mode')).toBe(
      'cards',
    );
    expect(savePrefsSpy).toHaveBeenCalledWith({
      studio_views: expect.objectContaining({ servers: 'cards' }),
    });
    expect(window.localStorage.getItem('tachyon_studio_view_servers')).toBe('cards');
    window.localStorage.removeItem('tachyon_studio_view_servers');
  });
});
