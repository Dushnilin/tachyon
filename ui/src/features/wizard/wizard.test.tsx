import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord, StoreSnapshot } from '../../api/types';
import { ModalHost } from '../../components/Modal';
import { ToastHost } from '../../components/ToastHost';
import { initI18n } from '../../i18n';
import { AppShell } from '../../shell/AppShell';
import { appStore } from '../../store/appStore';
import { draftStore } from '../../store/draftStore';
import { closeAllModals, getModals } from '../../store/modalStore';
import { dismissToast, getToasts } from '../../store/toastStore';
import {
  ConnectionWizardContent,
  openConnectionWizardModal,
} from './ConnectionWizardModal';
import { WarpAutoWizardPanel } from './WarpAutoWizardPanel';
import { INBOUND_PROTOCOLS } from './InboundWizardSteps';
import {
  buildTrsUrls,
  buildWizardStorePayload,
  createInitialWizardDraft,
  detectQuickConnectionInput,
} from './wizardSteps';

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

async function flushPromises(): Promise<void> {
  await act(async () => {
    for (let i = 0; i < 6; i++) {
      await Promise.resolve();
    }
  });
}

function makeBaseStore(): StoreSnapshot {
  return {
    settings: {
      log_level: 'info',
      dns_type: 'udp',
      dns_servers: ['77.88.8.8'],
      bootstrap_dns_servers: ['77.88.8.8'],
    },
    sections: [],
    conditions: [],
    outbound_sources: [],
    balancers: [],
    outbound_groups: [],
    servers: [],
    profiles: [],
    schedules: [],
    guest_mode: {},
    telegram: {},
    device_registry: {},
    applied_migrations: [],
  };
}

function clickButtonByText(root: ParentNode, needle: string): HTMLButtonElement {
  const btn = Array.from(root.querySelectorAll('button')).find((el) =>
    el.textContent?.includes(needle),
  );
  if (!btn) {
    throw new Error(`Button containing "${needle}" not found`);
  }
  act(() => {
    btn.click();
  });
  return btn;
}

function setInputValue(el: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  act(() => {
    el.value = value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  });
}

describe('ConnectionWizard (native 4-step)', () => {
  beforeEach(async () => {
    localStorage.clear();
    await initI18n('ru');
    closeAllModals();
    for (const toast of getToasts()) {
      dismissToast(toast.id);
    }
    const baseStore = makeBaseStore();
    draftStore.initBaseline(baseStore);
    appStore.setState({
      meta: { version: '2.0.5-beta.9', auth_enabled: false, edition: 'full' },
      bootstrap: { edition: 'full', store: baseStore },
      store: baseStore,
      status: { ok: true, running: true, core_running: true },
      edition: 'full',
      capabilities: {
        edition: 'full',
        parental: true,
        server_inbounds: true,
        tg_bot: true,
        fuzzer: true,
        warp_auto: true,
      },
      authRequired: false,
      activeNav: 'dashboard',
      uiMode: 'simple',
      uiPrefs: {},
      loading: false,
      error: null,
    });
    vi.spyOn(endpoints.prefs, 'save').mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.core, 'status').mockResolvedValue({
      ok: true,
      running: true,
      core_running: true,
    });
  });

  afterEach(() => {
    while (mountedRoots.length > 0) {
      const container = mountedRoots.pop();
      if (container) {
        act(() => {
          render(null, container);
        });
        container.remove();
      }
    }
    closeAllModals();
    for (const toast of getToasts()) {
      dismissToast(toast.id);
    }
    vi.restoreAllMocks();
    document.body.innerHTML = '';
  });

  it('detects input formats and builds .trs URLs with max 3 Amnezia countries', () => {
    expect(detectQuickConnectionInput('https://sub.example.com/list').method).toBe('subscription');
    expect(detectQuickConnectionInput('vless://uuid@host:443#DE').method).toBe('proxy_links');
    expect(detectQuickConnectionInput('fptn://token123').method).toBe('fptn');
    expect(detectQuickConnectionInput('[Interface]\nPrivateKey = abc').method).toBe('amnezia_config');

    const trsUrls = buildTrsUrls(['youtube', 'discord']);
    expect(trsUrls.every((u) => u.endsWith('.trs'))).toBe(true);
    expect(trsUrls.some((u) => u.endsWith('.srs'))).toBe(false);

    const draft = createInitialWizardDraft([]);
    draft.method = 'amnezia_premium';
    draft.connName = 'Amnezia Prem';
    draft.amneziaPremiumKey = 'vpn://test';
    draft.amneziaPremiumCountries = ['DE', 'NL', 'FI', 'SE', 'US'];
    const payload = buildWizardStorePayload(makeBaseStore(), draft, null);
    const sources = payload.outbound_sources as JsonRecord[];
    expect(sources[0].amnezia_premium_countries).toEqual(['DE', 'NL', 'FI']);
  });

  it('navigates all 4 steps, previews, applies full RouterStoreData, refreshes bootstrap, and closes modal', async () => {
    const previewSpy = vi.spyOn(endpoints.wizard, 'preview').mockResolvedValue({
      ok: true,
      total: 3,
      accepted: 3,
      skipped: 1,
      title: 'My Provider Sub',
      upload_bytes: 1024,
      download_bytes: 2048,
      total_bytes: 1073741824,
      expire_unix: 1800000000,
      countries: [
        { code: 'DE', count: 2 },
        { code: 'NL', count: 1 },
      ],
      protocols: [
        { proto: 'vless', count: 2 },
        { proto: 'hysteria2', count: 1 },
      ],
      nodes: [
        { tag: 'DE-1', protocol: 'vless', country: 'DE', server: 'de.example.com', server_port: 443 },
        { tag: 'DE-2', protocol: 'vless', country: 'DE', server: 'de2.example.com', server_port: 443 },
        { tag: 'NL-1', protocol: 'hysteria2', country: 'NL', server: 'nl.example.com', server_port: 8443 },
      ],
    });
    const storeGetSpy = vi.spyOn(endpoints.store, 'get').mockResolvedValue(makeBaseStore());
    const applySpy = vi.spyOn(endpoints.wizard, 'apply').mockResolvedValue({
      ok: true,
      plan: { restart_core: false },
    });
    const bootstrapSpy = vi.spyOn(endpoints.bootstrap, 'get').mockResolvedValue({
      edition: 'full',
      edition_capabilities: { edition: 'full', fuzzer: true, warp_auto: true },
      store: {
        ...makeBaseStore(),
        outbound_sources: [{ id: 'src_my_sub', name: 'My Sub', source_type: 'subscription' }],
      },
    });

    mount(
      <>
        <ModalHost />
        <ToastHost />
      </>,
    );

    act(() => {
      openConnectionWizardModal();
    });
    await flushPromises();

    expect(getModals()).toHaveLength(1);
    const dialog = document.querySelector('[role="dialog"]') as HTMLElement;
    expect(dialog).not.toBeNull();
    expect(dialog.textContent).toContain('Мастер подключения Tachyon');
    expect(dialog.querySelector('[data-wizard-step="1"]')?.textContent).toContain('Тип');
    expect(dialog.querySelector('[data-wizard-step="2"]')?.textContent).toContain('Подключение');
    expect(dialog.querySelector('[data-wizard-step="3"]')?.textContent).toContain('Маршрут и списки');
    expect(dialog.querySelector('[data-wizard-step="4"]')?.textContent).toContain('DNS и Игры / РФ');
    expect(dialog.querySelector('.tachyon-project-logo')?.getAttribute('width')).toBe('42');
    const footerFirst = dialog.querySelector('.tachyon-wizard__footer > button');
    expect(footerFirst?.textContent).toContain('Отмена');

    // Step 1: click OUTBOUND direction card -> advances to Step 2 with method grid
    expect(dialog.querySelector('[data-wizard-direction-switch]')).toBeNull();
    expect(dialog.querySelector('[data-wizard-method="subscription"]')).toBeNull();
    expect(dialog.querySelector('.tachyon-wizard__quick-preset-badge.is-hit')).not.toBeNull();
    const outboundDir = dialog.querySelector('[data-direction-btn="outbound"]') as HTMLButtonElement;
    expect(outboundDir).not.toBeNull();
    act(() => {
      outboundDir.click();
    });

    // Step 2: select Subscription protocol card
    const subCard = dialog.querySelector('[data-wizard-method="subscription"]') as HTMLButtonElement;
    expect(subCard).not.toBeNull();
    act(() => {
      subCard.click();
    });

    expect(dialog.querySelector('[data-wizard-step="2"]')?.classList.contains('is-active')).toBe(true);

    // Step 2: fill name & subscription URL
    const nameInput = dialog.querySelector('[data-wizard-conn-name]') as HTMLInputElement;
    const urlInput = dialog.querySelector('[data-wizard-sub-url]') as HTMLInputElement;
    setInputValue(nameInput, 'My Sub');
    setInputValue(urlInput, 'https://sub.example.com/api/v1/client/subscribe');

    clickButtonByText(dialog, 'Далее');
    expect(dialog.querySelector('[data-wizard-step="3"]')?.classList.contains('is-active')).toBe(true);

    // Step 3: click preview button -> POST /api/wizard/preview
    clickButtonByText(dialog, 'Предпросмотр');
    await flushPromises();

    expect(previewSpy).toHaveBeenCalledWith({
      input: 'https://sub.example.com/api/v1/client/subscribe',
    });
    expect(dialog.textContent).toContain('My Provider Sub');
    expect(dialog.textContent).toContain('DE');
    expect(dialog.textContent).toContain('vless');

    // Advance to Step 4
    clickButtonByText(dialog, 'Далее');
    expect(dialog.querySelector('[data-wizard-step="4"]')?.classList.contains('is-active')).toBe(true);
    expect(dialog.textContent).toContain('.trs');

    // Apply -> GET /api/store -> POST /api/wizard/apply -> GET /api/bootstrap -> close modal
    clickButtonByText(dialog, 'Создать и применить');
    await flushPromises();

    expect(storeGetSpy).toHaveBeenCalledTimes(1);
    expect(applySpy).toHaveBeenCalledTimes(1);
    const appliedBody = applySpy.mock.calls[0][0] as JsonRecord;
    const appliedSources = appliedBody.outbound_sources as JsonRecord[];
    const appliedSections = appliedBody.sections as JsonRecord[];
    const appliedBalancers = appliedBody.balancers as JsonRecord[];

    expect(appliedSources).toHaveLength(1);
    expect(appliedSources[0].source_type).toBe('subscription');
    expect(appliedSources[0].subscription_urls).toEqual([
      'https://sub.example.com/api/v1/client/subscribe',
    ]);
    expect(appliedSources[0].cached_nodes).toHaveLength(3);
    expect(appliedSections.length).toBeGreaterThanOrEqual(1);
    const mainSection = appliedSections[0];
    const ruleSetUrls = mainSection.rule_set_urls as string[];
    expect(ruleSetUrls.length).toBeGreaterThan(0);
    expect(ruleSetUrls.every((u) => u.endsWith('.trs'))).toBe(true);
    expect(appliedBalancers.length).toBeGreaterThanOrEqual(1);

    expect(bootstrapSpy).toHaveBeenCalledTimes(1);
    expect(getModals()).toHaveLength(0);
  });

  it('generates Cloudflare WARP keys in 1 click via POST /api/sources/warp-register', async () => {
    const warpSpy = vi.spyOn(endpoints.sources, 'warpRegister').mockResolvedValue({
      ok: true,
      success: true,
      source_id: 'warp_cf',
      device_id: 'dev-123',
      private_key: 'PRIV_KEY_B64',
      peer_public_key: 'PEER_PUB_B64',
      public_key: 'PEER_PUB_B64',
      client_public_key: 'CLIENT_PUB_B64',
      server_address: '162.159.192.1',
      server: '162.159.192.1',
      server_port: 2408,
      endpoint: '162.159.192.1:2408',
      local_address: '172.16.0.2',
      ipv4: '172.16.0.2',
      ipv6_address: '2606:4700:110:8a36::2',
      ipv6: '2606:4700:110:8a36::2',
      reserved: [12, 34, 56],
      mtu: 1280,
      awg_version: '2.0',
      awg_jc: 4,
      awg_jmin: 40,
      awg_jmax: 70,
      awg_s1: 0,
      awg_s2: 0,
      awg_h1: '1',
      awg_h2: '2',
      awg_h3: '3',
      awg_h4: '4',
      awg_i1: '<b 0xc0>',
    });

    const root = mount(
      <>
        <ConnectionWizardContent modalId="wiz-warp" />
        <ToastHost />
      </>,
    );

    act(() => {
      (root.querySelector('[data-direction-btn="outbound"]') as HTMLButtonElement).click();
    });
    const warpCard = root.querySelector('[data-wizard-method="warp"]') as HTMLButtonElement;
    act(() => {
      warpCard.click();
    });

    clickButtonByText(root, 'Сгенерировать ключи Cloudflare WARP в 1 клик');
    await flushPromises();

    expect(warpSpy).toHaveBeenCalledTimes(1);
    expect((root.querySelector('[data-wizard-warp-priv]') as HTMLInputElement).value).toBe(
      'PRIV_KEY_B64',
    );
    expect((root.querySelector('[data-wizard-warp-pub]') as HTMLInputElement).value).toBe(
      'PEER_PUB_B64',
    );
    expect((root.querySelector('[data-wizard-warp-addr]') as HTMLInputElement).value).toBe(
      '172.16.0.2',
    );
    expect((root.querySelector('[data-wizard-warp-endpoint]') as HTMLInputElement).value).toBe(
      '162.159.192.1:2408',
    );
    expect((root.querySelector('[data-wizard-warp-reserved]') as HTMLInputElement).value).toBe(
      '12,34,56',
    );
  });

  it('inspects Amnezia Premium key and enforces max 3 country selection', async () => {
    const inspectSpy = vi.spyOn(endpoints.sources, 'amneziaInspect').mockResolvedValue({
      ok: true,
      info: {
        api_endpoint: 'https://api.amnezia.test',
        default_protocol: 'awg',
        available_countries: [
          { country_code: 'DE', country_name: 'Germany', protocols: ['awg'] },
          { country_code: 'NL', country_name: 'Netherlands', protocols: ['awg'] },
          { country_code: 'FI', country_name: 'Finland', protocols: ['awg'] },
          { country_code: 'SE', country_name: 'Sweden', protocols: ['awg'] },
        ],
      },
      available_protocols: ['awg'],
    });

    const root = mount(
      <>
        <ConnectionWizardContent modalId="wiz-amz" />
        <ToastHost />
      </>,
    );

    act(() => {
      (root.querySelector('[data-direction-btn="outbound"]') as HTMLButtonElement).click();
    });
    const amzCard = root.querySelector(
      '[data-wizard-method="amnezia_premium"]',
    ) as HTMLButtonElement;
    act(() => {
      amzCard.click();
    });

    const keyInput = root.querySelector('[data-amnezia-panel] textarea') as HTMLTextAreaElement;
    expect(keyInput).not.toBeNull();
    setInputValue(keyInput, 'vpn://test-premium-key');

    clickButtonByText(root, 'Проверить ключ');
    await flushPromises();

    expect(inspectSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        key: 'vpn://test-premium-key',
      }),
    );

    const de = root.querySelector('[data-amz-country="DE"]') as HTMLButtonElement;
    const nl = root.querySelector('[data-amz-country="NL"]') as HTMLButtonElement;
    const fi = root.querySelector('[data-amz-country="FI"]') as HTMLButtonElement;
    const se = root.querySelector('[data-amz-country="SE"]') as HTMLButtonElement;

    act(() => {
      de.click();
    });
    act(() => {
      nl.click();
    });
    act(() => {
      fi.click();
    });

    expect(de.getAttribute('aria-pressed')).toBe('true');
    expect(nl.getAttribute('aria-pressed')).toBe('true');
    expect(fi.getAttribute('aria-pressed')).toBe('true');
    expect(se.disabled).toBe(true);
    expect(root.textContent).toContain('(3/3)');
  });

  it('decodes FPTN token via POST /api/outbounds/fptn-decode', async () => {
    const decodeSpy = vi.spyOn(endpoints.sources, 'fptnDecode').mockResolvedValue({
      ok: true,
      servers: [
        { name: 'DE-Frankfurt', host: 'de.fptn.test', port: 443 },
        { name: 'NL-Amsterdam', host: 'nl.fptn.test', port: 443 },
      ],
    });

    const root = mount(
      <>
        <ConnectionWizardContent modalId="wiz-fptn" />
        <ToastHost />
      </>,
    );

    act(() => {
      (root.querySelector('[data-direction-btn="outbound"]') as HTMLButtonElement).click();
    });
    act(() => {
      (root.querySelector('[data-wizard-method="fptn"]') as HTMLButtonElement).click();
    });

    const tokenInput = root.querySelector('[data-wizard-fptn-token]') as HTMLTextAreaElement;
    setInputValue(tokenInput, 'fptn://encoded-token-value');

    clickButtonByText(root, 'Проверить токен');
    await flushPromises();

    expect(decodeSpy).toHaveBeenCalledWith('fptn://encoded-token-value');
    expect(root.textContent).toContain('DE-Frankfurt');
    expect(root.textContent).toContain('NL-Amsterdam');
  });

  it('hides warp_auto and StrategyFuzzer button in light edition / disabled capabilities', () => {
    appStore.setState({
      edition: 'light',
      capabilities: { edition: 'light', fuzzer: false, warp_auto: false },
    });

    const root = mount(
      <>
        <ConnectionWizardContent modalId="wiz-light" />
        <ToastHost />
      </>,
    );

    act(() => {
      (root.querySelector('[data-direction-btn="outbound"]') as HTMLButtonElement).click();
    });
    expect(root.querySelector('[data-wizard-method="warp_auto"]')).toBeNull();
    act(() => {
      (root.querySelector('[data-wizard-method="desync"]') as HTMLButtonElement).click();
    });
    expect(root.querySelector('[data-wizard-open-fuzzer]')).toBeNull();
  });

  it('clicking "+ Подключение" in AppShell lazy-loads and opens ConnectionWizardModal', async () => {
    const root = mount(
      <>
        <AppShell />
        <ModalHost />
        <ToastHost />
      </>,
    );

    const wizardBtn = root.querySelector('.tachyon-topbar__wizard-btn') as HTMLButtonElement;
    expect(wizardBtn).not.toBeNull();

    act(() => {
      wizardBtn.click();
    });
    await flushPromises();
    // Wait a tick for dynamic import resolution in jsdom
    await act(async () => {
      await new Promise((r) => setTimeout(r, 20));
    });

    expect(getModals().some((m) => m.id === 'connection-wizard')).toBe(true);
    expect(document.querySelector('[data-wizard-step="1"]')).not.toBeNull();
  });

  it('persists warp_auto source before scan/reset/export and passes id to every warp-auto endpoint', async () => {
    const saveSpy = vi.spyOn(endpoints.sources, 'save').mockResolvedValue({ ok: true });
    const statusSpy = vi.spyOn(endpoints.warpAuto, 'status').mockResolvedValue({
      ok: true,
      native_scanner_available: true,
      sources: [],
    });
    const servicesSpy = vi.spyOn(endpoints.warpAuto, 'services').mockResolvedValue({
      ok: true,
      services: [{ id: 'youtube', name: 'YouTube' }],
    });
    const scanSpy = vi.spyOn(endpoints.warpAuto, 'scan').mockResolvedValue({ ok: true });
    const cancelSpy = vi.spyOn(endpoints.warpAuto, 'cancel').mockResolvedValue({ ok: true });
    const resetSpy = vi.spyOn(endpoints.warpAuto, 'reset').mockResolvedValue({ ok: true });
    const exportSpy = vi
      .spyOn(endpoints.warpAuto, 'exportConfig')
      .mockResolvedValue({ ok: true, slots: [] });
    vi.spyOn(endpoints.bootstrap, 'get').mockResolvedValue({
      edition: 'full',
      store: {
        ...makeBaseStore(),
        outbound_sources: [
          { id: 'src_warp_auto_test', source_type: 'warp_auto', name: 'WARP Auto Test' },
        ],
      },
    });

    const draft = createInitialWizardDraft([]);
    draft.method = 'warp_auto';
    draft.connName = 'WARP Auto Test';

    const root = mount(
      <>
        <WarpAutoWizardPanel
          sourceId="src_warp_auto_test"
          draft={draft}
          onPatch={vi.fn()}
        />
        <ToastHost />
      </>,
    );
    await flushPromises();

    expect(statusSpy).toHaveBeenCalledWith('src_warp_auto_test');
    expect(servicesSpy).toHaveBeenCalledTimes(1);

    clickButtonByText(root, 'Сканировать');
    await flushPromises();
    expect(saveSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        id: 'src_warp_auto_test',
        source_type: 'warp_auto',
      }),
    );
    expect(scanSpy).toHaveBeenCalledWith({ id: 'src_warp_auto_test', async: true });
    expect(saveSpy.mock.invocationCallOrder[0]).toBeLessThan(scanSpy.mock.invocationCallOrder[0]);

    clickButtonByText(root, 'Отменить');
    await flushPromises();
    expect(cancelSpy).toHaveBeenCalledWith('src_warp_auto_test');

    clickButtonByText(root, 'Сбросить');
    await flushPromises();
    expect(resetSpy).toHaveBeenCalledWith('src_warp_auto_test');

    clickButtonByText(root, 'Экспорт');
    await flushPromises();
    expect(exportSpy).toHaveBeenCalledWith('src_warp_auto_test');
  });

  it('Step 4 runs real DNS benchmark for autotune and applies custom DNS, detour, and IPv6 mode', async () => {
    const benchSpy = vi.spyOn(endpoints.dns, 'benchmark').mockResolvedValue({
      recommended: '1.1.1.1',
      results: [
        { server: '1.1.1.1', protocol: 'Cloudflare DoH (1.1.1.1)', latency_ms: 14, reachable: true },
        { server: '77.88.8.8', protocol: 'Yandex DNS (77.88.8.8)', latency_ms: 28, reachable: true },
      ],
    });
    vi.spyOn(endpoints.store, 'get').mockResolvedValue(makeBaseStore());
    const applySpy = vi.spyOn(endpoints.wizard, 'apply').mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.bootstrap, 'get').mockResolvedValue({
      edition: 'full',
      store: makeBaseStore(),
    });

    const root = mount(
      <>
        <ConnectionWizardContent modalId="wiz-dns" />
        <ToastHost />
      </>,
    );

    act(() => {
      (root.querySelector('[data-direction-btn="outbound"]') as HTMLButtonElement).click();
    });
    act(() => {
      (root.querySelector('[data-wizard-method="desync"]') as HTMLButtonElement).click();
    });
    act(() => {
      (root.querySelector('[data-wizard-step="4"]') as HTMLButtonElement).click();
    });

    // Click Auto-Tune DNS -> must call POST /api/dns/benchmark and NOT hardcode Yandex
    act(() => {
      (root.querySelector('[data-wizard-dns="autotune"]') as HTMLButtonElement).click();
    });
    await flushPromises();

    expect(benchSpy).toHaveBeenCalledTimes(1);
    expect(root.textContent).toContain('cloudflare-dns.com');
    expect(root.textContent).toContain('14 мс');

    // Toggle DNS detour & select dual_stack IPv6
    const detourCheckbox = Array.from(root.querySelectorAll('label')).find((el) =>
      el.textContent?.includes('DNS Detour'),
    )?.querySelector('input[type="checkbox"]') as HTMLInputElement;
    expect(detourCheckbox).toBeDefined();
    act(() => {
      detourCheckbox.checked = true;
      detourCheckbox.dispatchEvent(new Event('change', { bubbles: true }));
    });
    const ipv6Select = Array.from(root.querySelectorAll('select')).find((sel) =>
      Array.from(sel.options).some((opt) => opt.value === 'dual_stack'),
    ) as HTMLSelectElement;
    expect(ipv6Select).toBeDefined();
    act(() => {
      ipv6Select.value = 'dual_stack';
      ipv6Select.dispatchEvent(new Event('change', { bubbles: true }));
    });

    clickButtonByText(root, 'Создать и применить');
    await flushPromises();

    const applied = applySpy.mock.calls[0][0] as JsonRecord;
    const settings = applied.settings as JsonRecord;
    expect(settings.dns_type).toBe('doh');
    expect(settings.dns_servers).toEqual(['https://cloudflare-dns.com/dns-query']);
    expect(settings.dns_detour_enabled).toBe(true);
    expect(settings.dns_detour_section).toBeTruthy();
    expect(settings.ipv6_mode).toBe('dual_stack');
    expect(settings.enable_ipv6).toBe(true);

    // Also test custom DNS server serialization
    const customDraft = createInitialWizardDraft([]);
    customDraft.globalDnsPreset = 'custom';
    customDraft.customGlobalDnsType = 'dot';
    customDraft.customGlobalDnsServer = '9.9.9.9, 149.112.112.112';
    const customPayload = buildWizardStorePayload(makeBaseStore(), customDraft, null);
    const customSettings = customPayload.settings as JsonRecord;
    expect(customSettings.dns_type).toBe('dot');
    expect(customSettings.dns_servers).toEqual(['9.9.9.9', '149.112.112.112']);
  });

  it('Step 1 1-click quick launch applies preset + pasted subscription URL immediately', async () => {
    vi.spyOn(endpoints.store, 'get').mockResolvedValue(makeBaseStore());
    const applySpy = vi.spyOn(endpoints.wizard, 'apply').mockResolvedValue({ ok: true });
    const bootstrapSpy = vi.spyOn(endpoints.bootstrap, 'get').mockResolvedValue({
      edition: 'full',
      store: makeBaseStore(),
    });

    const root = mount(
      <>
        <ConnectionWizardContent modalId="wiz-quick" />
        <ToastHost />
      </>,
    );

    const quickInput = root.querySelector('[data-wizard-quick-input]') as HTMLTextAreaElement;
    setInputValue(quickInput, 'https://fast.example.com/sub');

    const launchBtn = root.querySelector('[data-wizard-quick-launch]') as HTMLButtonElement;
    expect(launchBtn).not.toBeNull();
    expect(launchBtn.textContent).toContain('Подключить и запустить в 1 клик');

    act(() => {
      launchBtn.click();
    });
    await flushPromises();

    expect(applySpy).toHaveBeenCalledTimes(1);
    const body = applySpy.mock.calls[0][0] as JsonRecord;
    const sources = body.outbound_sources as JsonRecord[];
    expect(sources[0].source_type).toBe('subscription');
    expect(sources[0].subscription_urls).toEqual(['https://fast.example.com/sub']);
    expect(bootstrapSpy).toHaveBeenCalledTimes(1);
  });

  it('supports Inbound direction flow, Step 3 TRAFFIC_PRESETS + AdBlock toggle, and avoids WARP ID collision', async () => {
    const base = makeBaseStore();
    base.outbound_sources = [{ id: 'warp_cf', name: 'WARP 1', source_type: 'warp' }];
    appStore.setState({ edition: 'full', capabilities: { server_inbounds: true }, store: base });

    const root = mount(
      <>
        <ConnectionWizardContent modalId="wiz-p4" />
        <ToastHost />
      </>,
    );

    // Step 1 shows Outbound / Inbound direction toggle in full edition
    expect(root.querySelector('[data-direction-btn="inbound"]')).not.toBeNull();

    // Switch to Step 3 -> 12 TRAFFIC_PRESETS toggles (Direct Bypass & AdBlock are on Step 4)
    act(() => {
      (root.querySelector('[data-wizard-step="3"]') as HTMLButtonElement).click();
    });
    expect(root.querySelectorAll('[data-traffic-preset]').length).toBe(12);
    expect(root.querySelector('[data-direct-preset]')).toBeNull();

    // Switch to Step 4 -> 21 DIRECT_BYPASS_PRESETS + AdBlock + custom domains/LAN IPs
    act(() => {
      (root.querySelector('[data-wizard-step="4"]') as HTMLButtonElement).click();
    });
    expect(root.querySelectorAll('[data-direct-preset]').length).toBe(21);
    expect(root.querySelector('[data-wizard-direct-domains]')).not.toBeNull();
    expect(root.querySelector('[data-wizard-direct-ips]')).not.toBeNull();
    expect(root.textContent).toContain('HaGeZi PRO');

    // Switch to Step 2 custom_proto=masque -> shows MASQUE URI input
    act(() => {
      (root.querySelector('[data-wizard-step="2"]') as HTMLButtonElement).click();
    });
    act(() => {
      (root.querySelector('[data-wizard-method="custom_proto"]') as HTMLButtonElement).click();
    });
    const protoSel = root.querySelector('select') as HTMLSelectElement;
    act(() => {
      protoSel.value = 'masque';
      protoSel.dispatchEvent(new Event('change', { bubbles: true }));
    });
    expect(root.querySelector('[data-custom-masque-uri]')).not.toBeNull();

    // Switch to Inbound Wizard flow and wait for lazy chunk
    act(() => {
      (root.querySelector('[data-wizard-step="1"]') as HTMLButtonElement).click();
    });
    act(() => {
      (root.querySelector('[data-direction-btn="inbound"]') as HTMLButtonElement).click();
    });
    for (let i = 0; i < 30; i++) {
      if (root.querySelector('[data-inbound-proto="vless"]')) break;
      await act(async () => {
        await new Promise((r) => setTimeout(r, 10));
      });
    }
    expect(root.querySelector('[data-inbound-proto="vless"]')).not.toBeNull();

    // Check second WARP source ID avoids collision with existing warp_cf
    const { buildWizardSourceId, createInitialWizardDraft } = await import('./wizardSteps');
    const warpDraft = { ...createInitialWizardDraft([]), method: 'warp' as const, warpDeviceId: 'dev2' };
    expect(buildWizardSourceId(warpDraft, ['warp_cf'])).toBe('warp_cf_2');
  });

  it('InboundWizardSteps calls autoConfigure + cryptoKeygen and includes server_uuid for VLESS Reality and defaults for AWG', async () => {
    const autoSpy = vi.spyOn(endpoints.servers, 'autoConfigure').mockImplementation(async (payload) => {
      if ((payload as JsonRecord)?.protocol === 'awg') {
        return { ok: true, awg_local_address: '10.66.66.1/24', wg_private_key: 'wg-priv-1', wg_public_key: 'wg-pub-1' };
      }
      return { ok: true, server_uuid: 'auto-uuid' };
    });
    const keygenSpy = vi.spyOn(endpoints.servers, 'cryptoKeygen').mockResolvedValue({
      private_key: 'priv-1',
      public_key: 'pub-1',
      short_id: 'abcd1234',
      uuid: '11111111-2222-4333-8444-555555555555',
    });
    const saveSrvSpy = vi.spyOn(endpoints.servers, 'save').mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.store, 'get').mockResolvedValue(makeBaseStore());

    const { InboundWizardSteps } = await import('./InboundWizardSteps');
    const root = mount(<InboundWizardSteps onBackToOutbound={() => {}} onClose={() => {}} onApplied={() => {}} />);

    // 1. VLESS Reality creates server with server_uuid + reality_* keys
    act(() => (root.querySelector('[data-inbound-next]') as HTMLButtonElement).click());
    await act(async () => {
      (root.querySelector('[data-inbound-create]') as HTMLButtonElement).click();
    });
    await flushPromises();
    expect(autoSpy).toHaveBeenCalledWith({ protocol: 'vless' });
    expect(keygenSpy).toHaveBeenCalledWith({ type: 'reality' });
    expect(saveSrvSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        protocol: 'vless',
        server_uuid: '11111111-2222-4333-8444-555555555555',
        reality_private_key: 'priv-1',
        reality_public_key: 'pub-1',
        reality_short_id: 'abcd1234',
      }),
    );

    // 2. AWG merges autoConfigure defaults into saved payload
    act(() => (root.querySelector('[data-inbound-step="2"]') as HTMLButtonElement).click());
    act(() => (root.querySelector('[data-inbound-proto="awg"]') as HTMLButtonElement).click());
    act(() => (root.querySelector('[data-inbound-next]') as HTMLButtonElement).click());
    await act(async () => {
      (root.querySelector('[data-inbound-create]') as HTMLButtonElement).click();
    });
    await flushPromises();
    expect(autoSpy).toHaveBeenCalledWith({ protocol: 'awg' });
    expect(saveSrvSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        protocol: 'awg',
        awg_local_address: '10.66.66.1/24',
        wg_private_key: 'wg-priv-1',
      }),
    );
  });

  it('Wave 3: exposes all 24 inbound protocols and wizard DNS strategy / IPv6 Leak Guard / Save-without-apply', async () => {
    expect(INBOUND_PROTOCOLS.length).toBe(24);
    const ids = new Set(INBOUND_PROTOCOLS.map((p) => p.id));
    for (const needed of ['vless', 'awg', 'awg2', 'tewfai', 'wdtt', 'mieru', 'trusttunnel', 'naive', 'masque', 'openconnect', 'fptn', 'mtproto', 'tailscale', 'json_inbound']) {
      expect(ids.has(needed)).toBe(true);
    }

    const draft = createInitialWizardDraft([]);
    draft.method = 'custom_proto';
    draft.customProto = 'anytls';
    draft.customExtra = { anytls_alpn: 'h2, http/1.1', snell_version: '5', csqtt_hashes: 'h1\nh2', tor_bridges: 'obfs4 a' };
    draft.enableDirectBypass = true;
    draft.directBypassLists = ['ru_whitelist'];
    draft.directBypassDnsPreset = 'yandex_doh';
    draft.wizardDnsStrategy = 'prefer_ipv6';
    draft.wizardIpv6LeakGuard = true;
    const payload = buildWizardStorePayload(makeBaseStore(), draft, null);
    expect((payload.settings as JsonRecord).dns_strategy).toBe('prefer_ipv6');
    expect((payload.settings as JsonRecord).ipv6_leak_guard).toBe(true);
    const bypassSec = (payload.sections as JsonRecord[]).find((s) => s.id === 'sec_direct_bypass')!;
    expect(Array.isArray(bypassSec.routed_dns_servers)).toBe(true);
    expect('routed_dns_server' in bypassSec).toBe(false);
    const src = (payload.outbound_sources as JsonRecord[])[0];
    expect(src.anytls_alpn).toEqual(['h2', 'http/1.1']);
    expect(src.snell_version).toBe(5);
    expect(src.csqtt_hashes).toEqual(['h1', 'h2']);
    expect(src.tor_bridges).toEqual(['obfs4 a']);

    const dDraft = createInitialWizardDraft([]);
    dDraft.method = 'desync';
    dDraft.desyncTtl = 5;
    const dPayload = buildWizardStorePayload(makeBaseStore(), dDraft, null);
    const dSrc = (dPayload.outbound_sources as JsonRecord[])[0];
    expect(dSrc.desync_ttl).toBe(5);
    expect('desync_fake_ttl' in dSrc).toBe(false);
  });

  it('does not render dead VK Endpoint input for csqtt in Step 2', async () => {
    const { ConnectionWizardContent } = await import('./ConnectionWizardModal');
    const host = document.createElement('div');
    document.body.appendChild(host);
    try {
      const { render } = await import('preact');
      const { act } = await import('preact/test-utils');
      act(() => {
        render(<ConnectionWizardContent modalId="w_test" />, host);
      });
      // Advance to Step 2 and pick custom_proto -> csqtt
      const step2Btn = host.querySelector('[data-wizard-step="2"]') as HTMLButtonElement;
      act(() => step2Btn.click());
      const customBtn = host.querySelector('[data-wizard-method="custom_proto"]') as HTMLButtonElement;
      act(() => customBtn.click());
      const protoSel = host.querySelector('select') as HTMLSelectElement;
      act(() => {
        protoSel.value = 'csqtt';
        protoSel.dispatchEvent(new Event('change', { bubbles: true }));
      });
      expect(host.textContent).toContain('Хеши CSQTT');
      expect(host.textContent).toContain('Сервер TURN');
      expect(host.textContent).not.toContain('VK Endpoint');
    } finally {
      const { render } = await import('preact');
      render(null, host);
      host.remove();
    }
  });

  it('Wave 9: 1-to-1 parity with v2.0.5-beta.8 wizard (initialDirection, presets, custom_proto, IPv6 lock, Step 2 bar, fptn, desync)', async () => {
    const { TRAFFIC_PRESETS, DIRECT_BYPASS_PRESETS, DESYNC_FAKE_SNI_PRESETS, FPTN_BYPASS_MODES, ADBLOCK_DEFAULT_LISTS, applyQuickPresetToDraft, parseOvpnProfile } = await import('./wizardSteps');
    const devCloud = TRAFFIC_PRESETS.find((t) => t.id === 'dev_cloud')!;
    expect(devCloud.lists.length).toBe(14);
    expect(devCloud.lists).toEqual(expect.arrayContaining(['akamai', 'fastly', 'bunny', 'cdn77', 'cdn_web_assets']));
    expect(DIRECT_BYPASS_PRESETS.length).toBe(21);
    expect(DESYNC_FAKE_SNI_PRESETS.length).toBe(20);
    expect(FPTN_BYPASS_MODES.map(([v]) => v)).toEqual(['obfuscation', 'split', 'auto-sni', 'reality', 'plain']);
    expect([...ADBLOCK_DEFAULT_LISTS]).toEqual(['ads_hagezi_pro', 'win_spy', 'xiaomi_smarttv_ads']);

    // Inbound badges & default ports
    const byId = new Map(INBOUND_PROTOCOLS.map((p) => [p.id, p]));
    expect(byId.get('vless')?.badge).toBe('РЕКОМЕНДУЕТСЯ');
    expect(byId.get('mieru')?.defaultPort).toBe('2012-2022');
    expect(byId.get('mixed')?.defaultPort).toBe(2080);
    expect(byId.get('shadowsocks')?.badge).toBe('LIGHTWEIGHT');

    // ru_max_adblock 3 lists + yandex_dot without tls:// + direct bypass custom domains/IPs
    const adDraft = applyQuickPresetToDraft(createInitialWizardDraft([]), 'ru_max_adblock', []);
    adDraft.directBypassDnsPreset = 'yandex_dot';
    adDraft.directBypassCustomDomains = 'lesta.ru, tanki.su';
    adDraft.directBypassSourceIps = '192.168.1.50';
    adDraft.ipv6Mode = 'off';
    const adPayload = buildWizardStorePayload(makeBaseStore(), adDraft, null);
    const adSec = (adPayload.sections as JsonRecord[]).find((s) => s.id === 'sec_adblock')!;
    expect(adSec.community_lists).toEqual(['ads_hagezi_pro', 'win_spy', 'xiaomi_smarttv_ads']);
    const dirSec = (adPayload.sections as JsonRecord[]).find((s) => s.id === 'sec_direct_bypass')!;
    expect(dirSec.routed_dns_servers).toEqual(['common.dot.dns.yandex.net']);
    expect(dirSec.user_domains).toEqual(['lesta.ru', 'tanki.su']);
    expect(dirSec.source_ip_cidr).toEqual(['192.168.1.50']);
    expect((adPayload.settings as JsonRecord).dns_strategy).toBe('ipv4_only');

    // OpenVPN parser
    expect(parseOvpnProfile('proto tcp\nremote vpn.test 4443\ncipher AES-128-GCM')).toEqual({
      server: 'vpn.test',
      port: '4443',
      proto: 'tcp',
      cipher: 'AES-128-GCM',
    });

    // initialDirection opens Step 2 directly with unified header visible
    const inboundHost = mount(
      <>
        <ModalHost />
        <ToastHost />
      </>,
    );
    act(() => {
      openConnectionWizardModal({ initialDirection: 'inbound' });
    });
    await flushPromises();
    const dlg = inboundHost.ownerDocument.querySelector('[role="dialog"]') as HTMLElement;
    expect(dlg.querySelector('[data-wizard-direction="inbound"]')).not.toBeNull();
    expect(dlg.querySelector('.tachyon-wizard__header')).not.toBeNull();
    expect(dlg.querySelector('[data-wizard-step="2"]')?.classList.contains('is-active')).toBe(true);
    expect(dlg.textContent).toContain('Протокол сервера');
    closeAllModals();

    // Hides 5th no-proxy desync preset when tachyon-core not installed
    appStore.setState({ bootstrap: { edition: 'full', store: makeBaseStore(), system: { tachyon_core_installed: false } } });
    const noCoreRoot = mount(<ConnectionWizardContent modalId="wiz-nocore" />);
    expect(noCoreRoot.querySelector('[data-quick-preset-id="dpi_desync_no_vpn"]')).toBeNull();
    appStore.setState({ bootstrap: { edition: 'full', store: makeBaseStore(), system: { tachyon_core_installed: true } } });

    // Step 2: quick-launch bar, fptn manual server, desync 20 SNI + opts + Fuzzer callback, custom_proto fields & iface chips
    vi.spyOn(endpoints.devices, 'networkInterfaces').mockResolvedValue({ interfaces: [{ name: 'wg_test0' }] });
    vi.spyOn(endpoints.sources, 'warpRegister').mockResolvedValue({ ok: true, private_key: 'AUTO_PRIV', peer_public_key: 'AUTO_PUB', server: '162.159.192.1', server_port: 2408 });
    vi.spyOn(endpoints.store, 'get').mockResolvedValue(makeBaseStore());
    const applySpy = vi.spyOn(endpoints.wizard, 'apply').mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.bootstrap, 'get').mockResolvedValue({ edition: 'full', store: makeBaseStore() });

    const root = mount(<><ConnectionWizardContent modalId="wiz-w9" initialDirection="outbound" /><ToastHost /></>);
    expect(root.querySelector('[data-wizard-step="2"]')?.classList.contains('is-active')).toBe(true);
    expect(root.querySelector('[data-wizard-step2-preset-bar]')).not.toBeNull();

    // WARP defaults & auto-register on empty key submit
    act(() => (root.querySelector('[data-wizard-method="warp"]') as HTMLButtonElement).click());
    expect((root.querySelector('[data-wizard-warp-addr]') as HTMLInputElement).value).toBe('172.16.0.2/32');
    expect((root.querySelector('[data-wizard-warp-endpoint]') as HTMLInputElement).value).toBe('162.159.192.1:2408');
    act(() => (root.querySelector('[data-wizard-step2-quick-apply]') as HTMLButtonElement).click());
    await flushPromises();
    expect((applySpy.mock.calls[0][0] as JsonRecord).outbound_sources).toEqual(
      expect.arrayContaining([expect.objectContaining({ warp_private_key: 'AUTO_PRIV' })]),
    );

    // FPTN 5 modes + manual server before decode
    act(() => (root.querySelector('[data-wizard-method="fptn"]') as HTMLButtonElement).click());
    expect((root.querySelector('[data-wizard-fptn-mode]') as HTMLSelectElement).options.length).toBe(5);
    expect(root.querySelector('[data-wizard-fptn-server]')).not.toBeNull();

    // Desync 20 SNI + Fuzzer onApplyStrategy unlocks custom desync_opts
    const fuzzerSpy = vi.spyOn(await import('../analytics/diagnostic/StrategyFuzzerModal'), 'openStrategyFuzzerModal').mockImplementation(() => {});
    act(() => (root.querySelector('[data-wizard-method="desync"]') as HTMLButtonElement).click());
    expect((root.querySelector('[data-wizard-fake-sni-select]') as HTMLSelectElement).options.length).toBe(21);
    expect(root.querySelector('[data-wizard-desync-opts]')).toBeNull();
    act(() => (root.querySelector('[data-wizard-open-fuzzer]') as HTMLButtonElement).click());
    await flushPromises();
    expect(fuzzerSpy).toHaveBeenCalledTimes(1);
    const fuzzerOpts = fuzzerSpy.mock.calls[0][0];
    act(() => {
      void fuzzerOpts?.onApplyStrategy?.('desync', 'mode=disorder split_pos=midsld', { id: '1', name: 's1', engine: 'desync', args: 'mode=disorder split_pos=midsld', success: true, ttfb_ms: 10, speed_kbps: 100, score: 1 });
    });
    expect((root.querySelector('[data-wizard-desync-opts]') as HTMLInputElement).value).toBe('mode=disorder split_pos=midsld');

    // custom_proto checks: anytls (no username), openconnect (7 protocols), tailscale (no server), interface chips
    act(() => (root.querySelector('[data-wizard-method="custom_proto"]') as HTMLButtonElement).click());
    const sel = () => root.querySelector('select') as HTMLSelectElement;
    const pick = (v: string) => act(() => { sel().value = v; sel().dispatchEvent(new Event('change', { bubbles: true })); });
    expect(root.textContent).not.toContain('Имя пользователя');
    pick('openconnect');
    const ocOpts = Array.from(root.querySelectorAll('select')[1].options).map((o) => o.value);
    expect(ocOpts).toEqual(['anyconnect', 'gp', 'fortinet', 'pulse', 'nc', 'f5', 'array']);
    pick('tailscale');
    expect(root.textContent).not.toContain('TLS SNI');
    expect(root.textContent).toContain('Control URL');
    pick('masque');
    expect(root.querySelector('[data-custom-masque-uri]')).not.toBeNull();
    expect(root.textContent).toContain('vHTTP');
    pick('interface');
    await flushPromises();
    expect(root.querySelector('[data-iface-chip="wg0"]')).not.toBeNull();
    expect(root.querySelector('[data-iface-chip="wg_test0"]')).not.toBeNull();
    act(() => (root.querySelector('[data-iface-chip="wg_test0"]') as HTMLButtonElement).click());
    expect((root.querySelector('input[placeholder="wg0, awg0, tun0"]') as HTMLInputElement).value).toBe('wg_test0');

    // Step 4 IPv6 off lock & warning only on ipv6_only
    act(() => (root.querySelector('[data-wizard-step="4"]') as HTMLButtonElement).click());
    expect(root.querySelector('[data-wizard-ipv6-only-warn]')).toBeNull();
    const ipv6Sel = Array.from(root.querySelectorAll('select')).find((s) => Array.from(s.options).some((o) => o.value === 'off')) as HTMLSelectElement;
    act(() => { ipv6Sel.value = 'off'; ipv6Sel.dispatchEvent(new Event('change', { bubbles: true })); });
    expect(root.querySelector('[data-wizard-dns-ipv4-locked]')?.textContent).toContain('Только DNS IPv4 (A) — фиксировано');
    act(() => { ipv6Sel.value = 'dual_stack'; ipv6Sel.dispatchEvent(new Event('change', { bubbles: true })); });
    const stratSel = Array.from(root.querySelectorAll('select')).find((s) => Array.from(s.options).some((o) => o.value === 'ipv6_only')) as HTMLSelectElement;
    act(() => { stratSel.value = 'prefer_ipv6'; stratSel.dispatchEvent(new Event('change', { bubbles: true })); });
    expect(root.querySelector('[data-wizard-ipv6-only-warn]')).toBeNull();
    act(() => { stratSel.value = 'ipv6_only'; stratSel.dispatchEvent(new Event('change', { bubbles: true })); });
    expect(root.querySelector('[data-wizard-ipv6-only-warn]')).not.toBeNull();
  });

  it('Wave 9 review fixes: mieru server_ports, canonical proto defaults, anytls tls_insecure without padding_scheme, interface single-select', async () => {
    // 1. mieru port range emits server_ports + numeric first server_port
    const mDraft = createInitialWizardDraft([]);
    mDraft.method = 'custom_proto';
    mDraft.customProto = 'mieru';
    mDraft.customServer = 'm.example.com';
    mDraft.customPort = '2012-2022';
    const mSrc = (buildWizardStorePayload(makeBaseStore(), mDraft, null).outbound_sources as JsonRecord[])[0];
    expect(mSrc.server_ports).toEqual(['2012-2022']);
    expect(mSrc.server_port).toBe(2012);
    expect(mSrc.mieru_transport).toBe('TCP');
    expect(mSrc.mieru_multiplexing).toBe('MULTIPLEXING_HIGH');
    expect(mSrc.mieru_handshake_mode).toBe('HANDSHAKE_STANDARD');

    // 2. untouched protocol default switch/select values are emitted into payload
    const sDraft = createInitialWizardDraft([]);
    sDraft.method = 'custom_proto';
    sDraft.customProto = 'snell';
    sDraft.customServer = 's.example.com';
    const sSrc = (buildWizardStorePayload(makeBaseStore(), sDraft, null).outbound_sources as JsonRecord[])[0];
    expect(sSrc.snell_version).toBe(4);
    expect(sSrc.snell_obfs).toBe('tls');
    expect(sSrc.snell_uot).toBe(true);

    const ttDraft = createInitialWizardDraft([]);
    ttDraft.method = 'custom_proto';
    ttDraft.customProto = 'trusttunnel';
    ttDraft.customServer = 't.example.com';
    const ttSrc = (buildWizardStorePayload(makeBaseStore(), ttDraft, null).outbound_sources as JsonRecord[])[0];
    expect(ttSrc.trusttunnel_health_check).toBe(true);

    // 3. anytls uses tls_insecure (not insecure) and drops dead outbound anytls_padding_scheme
    const aDraft = createInitialWizardDraft([]);
    aDraft.method = 'custom_proto';
    aDraft.customProto = 'anytls';
    aDraft.customServer = 'a.example.com';
    aDraft.customExtra = { tls_insecure: true };
    const aSrc = (buildWizardStorePayload(makeBaseStore(), aDraft, null).outbound_sources as JsonRecord[])[0];
    expect(aSrc.tls_insecure).toBe(true);
    expect('insecure' in aSrc).toBe(false);

    // 4. UI: anytls has no Padding field & toggles tls_insecure; interface chips are multi-select
    vi.spyOn(endpoints.devices, 'networkInterfaces').mockResolvedValue({ interfaces: [{ name: 'wg_a' }, { name: 'wg_b' }] });
    const root = mount(<ConnectionWizardContent modalId="wiz-w9-fix" initialDirection="outbound" />);
    act(() => (root.querySelector('[data-wizard-method="custom_proto"]') as HTMLButtonElement).click());
    expect(root.textContent).not.toContain('Padding');
    const insecCb = root.querySelector('input[type="checkbox"]') as HTMLInputElement;
    expect(insecCb).not.toBeNull();
    const sel = root.querySelector('select') as HTMLSelectElement;
    act(() => { sel.value = 'interface'; sel.dispatchEvent(new Event('change', { bubbles: true })); });
    await flushPromises();
    const ifaceInput = root.querySelector('input[placeholder="wg0, awg0, tun0"]') as HTMLInputElement;
    act(() => (root.querySelector('[data-iface-chip="wg_a"]') as HTMLButtonElement).click());
    expect(ifaceInput.value).toBe('wg_a');
    act(() => (root.querySelector('[data-iface-chip="wg_b"]') as HTMLButtonElement).click());
    expect(ifaceInput.value).toBe('wg_a, wg_b');
    act(() => (root.querySelector('[data-iface-chip="wg_b"]') as HTMLButtonElement).click());
    expect(ifaceInput.value).toBe('wg_a');
  });

  it('beta.8 parity fixes: desync split select, tailscale hint, collapsible catalog, Step 4 subsumption, InboundWizardSteps routing & WarpAutoWizardPanel', async () => {
    const { InboundWizardSteps } = await import('./InboundWizardSteps');

    // 1. InboundWizardSteps hides section option when existingSections.length === 0
    const inbRoot = mount(<InboundWizardSteps onBackToOutbound={() => {}} onClose={() => {}} onApplied={() => {}} />);
    act(() => (inbRoot.querySelector('[data-inbound-next]') as HTMLButtonElement).click());
    const routeSel = Array.from(inbRoot.querySelectorAll('select')).find((s) =>
      Array.from(s.options).some((o) => o.value === 'rules'),
    ) as HTMLSelectElement;
    expect(Array.from(routeSel.options).some((o) => o.value === 'section')).toBe(false);

    // 2. ConnectionWizardModal: desync split pos select (15 curated + custom), tailscale hint, Step 3 catalog toggle, Step 4 ru_only_inside subsumed by ru_whitelist
    const root = mount(<ConnectionWizardContent modalId="wiz-beta8-parity" initialDirection="outbound" />);
    act(() => (root.querySelector('[data-wizard-method="desync"]') as HTMLButtonElement).click());
    const dPresetSel = Array.from(root.querySelectorAll('select')).find((s) =>
      Array.from(s.options).some((o) => o.value === 'custom'),
    ) as HTMLSelectElement;
    act(() => {
      dPresetSel.value = 'custom';
      dPresetSel.dispatchEvent(new Event('change', { bubbles: true }));
    });
    const splitSelect = Array.from(root.querySelectorAll('select')).find((s) =>
      Array.from(s.options).some((o) => o.value === 'midsld'),
    ) as HTMLSelectElement;
    expect(splitSelect).toBeDefined();
    expect(splitSelect.options.length).toBe(16);

    act(() => (root.querySelector('[data-wizard-method="custom_proto"]') as HTMLButtonElement).click());
    const protoSel = root.querySelector('select') as HTMLSelectElement;
    act(() => {
      protoSel.value = 'tailscale';
      protoSel.dispatchEvent(new Event('change', { bubbles: true }));
    });
    expect(root.querySelector('[data-tailscale-auth-hint]')?.textContent).toContain('логах сервиса');

    // Step 3: collapsible catalog toggle
    act(() => (root.querySelector('[data-wizard-step="3"]') as HTMLButtonElement).click());
    expect(root.querySelector('.tachyon-ruleset-picker')).toBeNull();
    const catToggle = root.querySelector('[data-wizard-toggle-catalog]') as HTMLButtonElement;
    act(() => catToggle.click());
    expect(root.querySelector('.tachyon-ruleset-picker')).not.toBeNull();

    // Step 4: ru_whitelist disables ru_only_inside with ⊂ indicator
    act(() => (root.querySelector('[data-wizard-step="4"]') as HTMLButtonElement).click());
    const ruOnlyBtn = root.querySelector('[data-direct-preset="ru_only_inside"]') as HTMLButtonElement;
    expect(ruOnlyBtn.disabled).toBe(true);
    expect(ruOnlyBtn.querySelector('[data-direct-subsumed="ru_whitelist"]')?.textContent).toBe('⊂');

    // 3. WarpAutoWizardPanel matchMode + health badge
    vi.spyOn(endpoints.warpAuto, 'status').mockResolvedValue({
      ok: true,
      native_scanner_available: true,
      sources: [
        {
          source_id: 'src_warp_h',
          slots: [{ slot: 1, tag: 'warp-1', endpoint: '162.159.192.1:2408', health: 'healthy', pinned: false }],
        },
      ],
    });
    vi.spyOn(endpoints.warpAuto, 'services').mockResolvedValue({
      ok: true,
      services: [{ id: 'youtube', name: 'YouTube' }],
    });
    const wDraft = createInitialWizardDraft([]);
    wDraft.method = 'warp_auto';
    const wRoot = mount(<WarpAutoWizardPanel sourceId="src_warp_h" draft={wDraft} onPatch={vi.fn()} />);
    await flushPromises();
    expect(wRoot.querySelector('[data-warp-auto-match-mode]')).not.toBeNull();
    expect(wRoot.querySelector('[data-warp-slot-health="1"]')?.textContent).toBe('healthy');
  });

  it('TDD parity: desync custom gating, Step 2 validation for amnezia, Step 3 preview gating, InboundWizardSteps json_inbound port & SNI gating', async () => {
    const { InboundWizardSteps } = await import('./InboundWizardSteps');

    const root = mount(
      <>
        <ConnectionWizardContent modalId="wiz-tdd-parity" initialDirection="outbound" />
        <ToastHost />
      </>,
    );

    // 1. Desync gates manual low-level params on desyncPreset === 'custom'
    act(() => (root.querySelector('[data-wizard-method="desync"]') as HTMLButtonElement).click());
    expect(root.querySelector('[data-wizard-desync-opts]')).toBeNull();
    expect(root.textContent).not.toContain('Позиция разбиения (Split Pos)');
    expect(root.textContent).not.toContain('Метод заголовков');

    const presetSel = Array.from(root.querySelectorAll('select')).find((s) =>
      Array.from(s.options).some((o) => o.value === 'custom'),
    ) as HTMLSelectElement;
    act(() => {
      presetSel.value = 'custom';
      presetSel.dispatchEvent(new Event('change', { bubbles: true }));
    });
    expect(root.querySelector('[data-wizard-desync-opts]')).not.toBeNull();
    expect(root.textContent).toContain('Позиция разбиения (Split Pos)');
    expect(root.textContent).toContain('Метод заголовков');

    // 2. Step 2 validation blocks advancing with empty amnezia_config or amnezia_premium
    act(() => (root.querySelector('[data-wizard-method="amnezia_config"]') as HTMLButtonElement).click());
    clickButtonByText(root, 'Далее');
    expect(root.querySelector('[data-wizard-step="2"]')?.classList.contains('is-active')).toBe(true);
    expect(root.textContent).toContain('Вставьте .conf или vpn://');

    act(() => (root.querySelector('[data-wizard-method="amnezia_premium"]') as HTMLButtonElement).click());
    clickButtonByText(root, 'Далее');
    expect(root.querySelector('[data-wizard-step="2"]')?.classList.contains('is-active')).toBe(true);
    expect(root.textContent).toContain('Введите ключ vpn://');

    // 3. Step 3 preview box shown only for subscription, proxy_links, amnezia_config
    act(() => (root.querySelector('[data-wizard-method="warp"]') as HTMLButtonElement).click());
    clickButtonByText(root, 'Далее');
    expect(root.querySelector('[data-wizard-step="3"]')?.classList.contains('is-active')).toBe(true);
    expect(root.querySelector('.ty-wizard__preview-box')).toBeNull();

    act(() => (root.querySelector('[data-wizard-step="2"]') as HTMLButtonElement).click());
    act(() => (root.querySelector('[data-wizard-method="proxy_links"]') as HTMLButtonElement).click());
    setInputValue(root.querySelector('[data-wizard-proxy-links]') as HTMLTextAreaElement, 'vless://u@h:443#A');
    clickButtonByText(root, 'Далее');
    expect(root.querySelector('.ty-wizard__preview-box')).not.toBeNull();

    // 4. InboundWizardSteps: json_inbound shows port input; SNI hidden for shadowsocks/awg/socks/mtproto and shown for vless/hysteria2
    const inb = mount(<InboundWizardSteps onBackToOutbound={() => {}} onClose={() => {}} onApplied={() => {}} />);
    act(() => (inb.querySelector('[data-inbound-proto="json_inbound"]') as HTMLButtonElement).click());
    act(() => (inb.querySelector('[data-inbound-next]') as HTMLButtonElement).click());
    expect(inb.querySelector('[data-inbound-port]')).not.toBeNull();
    expect(inb.querySelector('[data-inbound-sni]')).toBeNull();

    for (const nonTls of ['shadowsocks', 'awg', 'socks', 'mtproto']) {
      act(() => (inb.querySelector('[data-inbound-step="2"]') as HTMLButtonElement).click());
      act(() => (inb.querySelector(`[data-inbound-proto="${nonTls}"]`) as HTMLButtonElement).click());
      act(() => (inb.querySelector('[data-inbound-next]') as HTMLButtonElement).click());
      expect(inb.querySelector('[data-inbound-sni]')).toBeNull();
    }

    for (const tlsProto of ['vless', 'hysteria2']) {
      act(() => (inb.querySelector('[data-inbound-step="2"]') as HTMLButtonElement).click());
      act(() => (inb.querySelector(`[data-inbound-proto="${tlsProto}"]`) as HTMLButtonElement).click());
      act(() => (inb.querySelector('[data-inbound-next]') as HTMLButtonElement).click());
      expect(inb.querySelector('[data-inbound-sni]')).not.toBeNull();
    }
  });
});
