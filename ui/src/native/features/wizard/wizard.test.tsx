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
    expect(dialog.textContent).toContain('Шаг 1');

    // Step 1: select Subscription protocol card -> advances to Step 2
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
    clickButtonByText(dialog, 'Применить и запустить');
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
});
