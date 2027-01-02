import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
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
import SectionsView from './SectionsView';
import OutboundsView from './OutboundsView';
import ConditionsView from './ConditionsView';
import BalancersView from './BalancersView';
import { ClientHelloPreview } from './ClientHelloPreview';
import { RuleTracerCard } from './RuleTracerCard';
import { OutboundModal } from './OutboundModal';
import { ConditionModal } from './ConditionModal';
import { BalancerModal } from './BalancerModal';
import { OutboundGroupsPanel } from './OutboundGroupsPanel';
import { SectionModal } from './SectionModal';
import {
  BALANCER_QUICK_TEMPLATES,
  CONDITION_QUICK_TEMPLATES,
  SECTION_QUICK_TEMPLATES,
} from './QuickCreateModal';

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

function setInputValue(el: HTMLInputElement, value: string): void {
  act(() => {
    el.value = value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  });
}

async function flushPromises(times = 6): Promise<void> {
  for (let i = 0; i < times; i++) {
    await act(async () => {
      await Promise.resolve();
    });
  }
}

async function waitForSelector(root: ParentNode, selector: string): Promise<Element | null> {
  for (let i = 0; i < 30; i++) {
    const el = root.querySelector(selector);
    if (el) return el;
    await act(async () => {
      await new Promise((r) => setTimeout(r, 10));
    });
  }
  return root.querySelector(selector);
}

function seedStore() {
  appStore.setState({
    edition: 'full',
    uiPrefs: { studio_views: {} },
    status: {
      ok: true,
      running: true,
      core_running: true,
    },
    store: {
      settings: {},
      sections: [
        {
          id: 'sec_video',
          enabled: true,
          label: 'Видео и стриминг',
          connection_type: 'desync',
          action: 'desync',
          desync_preset: 'auto',
          desync_mode: 'fake_split',
          desync_split_pos: 'midsld',
          desync_fake_ttl: 4,
          desync_fake_sni: 'ya.ru',
          desync_auto_tune: true,
          desync_udp_fake: true,
          condition_refs: ['cond_video'],
          outbound_source_refs: ['src_sub_1'],
          balancer_refs: ['bal_fast'],
          outbound_group_levels: ['lvl1:src_sub_1'],
        },
        {
          id: 'sec_work',
          enabled: false,
          label: 'Рабочие ресурсы',
          connection_type: 'proxy',
          action: 'proxy',
          condition_refs: [],
          outbound_source_refs: ['src_sub_1'],
          balancer_refs: [],
        },
      ],
      outbound_sources: [
        {
          id: 'src_sub_1',
          enabled: true,
          name: 'Основная подписка',
          source_type: 'subscription',
          subscription_urls: ['https://example.com/sub'],
          cached_nodes: [
            {
              tag: 'nl-1',
              protocol: 'vless',
              server: 'nl1.example.com',
              server_port: 443,
              country: 'NL',
              outbound_json: {},
            },
          ],
          last_updated_unix: 1700000000,
        },
        {
          id: 'src_amz_1',
          enabled: true,
          name: 'Amnezia Premium Key',
          source_type: 'amnezia_premium',
          amnezia_premium_key: 'vpn://demo-key-123',
          amnezia_premium_protocol: 'auto',
          amnezia_premium_countries: ['DE'],
          amnezia_premium_meta: {
            subscription_status: 'active',
            active_countries: ['DE'],
            locations: [
              { country_code: 'DE', country_name: 'Germany', protocols: ['awg', 'vless'] },
              { country_code: 'NL', country_name: 'Netherlands', protocols: ['awg', 'vless'] },
              { country_code: 'FI', country_name: 'Finland', protocols: ['awg'] },
              { country_code: 'US', country_name: 'United States', protocols: ['vless'] },
            ],
          },
          cached_nodes: [],
        },
      ],
      conditions: [
        {
          id: 'cond_video',
          enabled: true,
          name: 'Видео-домены',
          condition_type: 'atomic',
          community_lists: ['youtube'],
          community_subnets: true,
          domains: ['googlevideo.com'],
        },
      ],
      balancers: [
        {
          id: 'bal_fast',
          enabled: true,
          name: 'Быстрый пул',
          balancer_type: 'urltest',
          mode: 'least_test',
          testing_url: 'https://www.gstatic.com/generate_204',
          check_interval: 180,
          tolerance: 50,
          passive_check: true,
        },
        {
          id: 'bal_prio',
          enabled: true,
          name: 'Резервный приоритет',
          balancer_type: 'priority',
          mode: 'priority',
          outbound_group_levels: ['src_sub_1'],
          priority_levels: [
            {
              name: 'Уровень 1',
              filter_mode: 'include',
              include_countries: ['NL'],
            },
          ],
        },
      ],
      outbound_groups: [
        {
          id: 'grp_eu',
          enabled: true,
          name: 'Европа',
        },
      ],
    },
  });
}

describe('Task 7: Маршруты (StudioDeck, SectionModal, AmneziaPremium, RuleTracer, Balancers)', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    closeAllModals();
    for (const toast of getToasts()) dismissToast(toast.id);
    window.localStorage.clear();
    initI18n('ru');
    seedStore();

    vi.spyOn(endpoints.runtime, 'sectionState').mockResolvedValue({
      ok: true,
      priority: { sec_video: { active: 'nl-1', delay_ms: 42 } },
      section_cache: { sec_video: { active: 'nl-1', nodes: 4, down: 2048, up: 512 } },
      errors: {},
    });
    vi.spyOn(endpoints.core, 'connections').mockResolvedValue({
      connections: [],
    });
    vi.spyOn(endpoints.prefs, 'save').mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.store, 'get').mockImplementation(async () => appStore.getState().store ?? {});
  });

  afterEach(() => {
    closeAllModals();
    for (const root of mountedRoots.splice(0)) {
      render(null, root);
      root.remove();
    }
  });

  it('ClientHelloPreview updates segment ranges live when splitPos changes', () => {
    const root = mount(
      <ClientHelloPreview mode="fake_split" splitPos="midsld" sampleHost="www.youtube.com" />,
    );
    expect(root.textContent).toContain('#1 [0..52]');
    expect(root.textContent).toContain('52 Б');
    expect(root.textContent).toContain('#2 [52..76]');
    expect(root.textContent).toContain('24 Б');

    act(() => {
      render(
        <ClientHelloPreview mode="disorder" splitPos="1,10" sampleHost="www.youtube.com" />,
        root,
      );
    });
    expect(root.textContent).toContain('#1 [0..1]');
    expect(root.textContent).toContain('#2 [1..10]');
    expect(root.textContent).toContain('обратный порядок');
  });

  it('SectionsView toggles Карточки/Конвейер, opens 4-tab SectionModal, updates ClientHelloPreview live, and saves via POST /api/sections/save', async () => {
    const saveSpy = vi.spyOn(endpoints.sections, 'save').mockResolvedValue({ ok: true });
    const reorderSpy = vi.spyOn(endpoints.sections, 'reorder').mockResolvedValue({ ok: true });

    const root = mount(
      <>
        <SectionsView navKey="section:sections" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    expect(root.textContent).toContain('Видео и стриминг');
    // Default view mode for sections is pipeline (v2.0.5-beta.8 parity)
    expect(root.querySelector('[data-view-mode="pipeline"]')).toBeTruthy();

    // Disabled section sits inside collapsed disabled tray until expanded
    const trayToggle = root.querySelector('.tachyon-studio-disabled-tray__toggle') as HTMLButtonElement | null;
    if (trayToggle && trayToggle.getAttribute('aria-expanded') === 'false') {
      act(() => trayToggle.click());
    }
    expect(root.textContent).toContain('Рабочие ресурсы');

    // Switch to pipeline view explicitly
    const pipelineBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Конвейер'),
    );
    expect(pipelineBtn).toBeTruthy();
    act(() => pipelineBtn?.click());
    expect(root.querySelector('[data-view-mode="pipeline"]')).toBeTruthy();

    // Move second section up using real { id, dir } reorder contract
    const moveUpBtn = root.querySelector('[data-move-up="sec_work"]') as HTMLButtonElement | null;
    expect(moveUpBtn).toBeTruthy();
    act(() => moveUpBtn?.click());
    await flushPromises();
    expect(reorderSpy).toHaveBeenCalledWith({ id: 'sec_work', dir: -1 });

    // Open SectionModal via edit button
    const editBtn = root.querySelector('[data-edit-section="sec_video"]') as HTMLButtonElement | null;
    expect(editBtn).toBeTruthy();
    act(() => editBtn?.click());
    await flushPromises();

    const modal = root.querySelector('[role="dialog"]');
    expect(modal).toBeTruthy();
    expect(Array.from(modal?.querySelectorAll('[role="tab"]') ?? []).map((b) => b.textContent?.trim())).toEqual([
      'Настройки',
      'Условия',
    ]);
    expect(modal?.textContent).toContain('#1 [0..52]');

    // Update split_pos live and confirm preview updates
    const splitInput = modal?.querySelector(
      '[data-field="desync_split_pos"]',
    ) as HTMLInputElement | null;
    expect(splitInput).toBeTruthy();
    act(() => {
      if (splitInput) {
        splitInput.value = '1,20';
        splitInput.dispatchEvent(new Event('input', { bubbles: true }));
      }
    });
    expect(modal?.textContent).toContain('#1 [0..1]');
    expect(modal?.textContent).toContain('#2 [1..20]');

    // Save section
    const saveBtn = Array.from(modal?.querySelectorAll('button') ?? []).find((b) =>
      b.textContent?.includes('Сохранить'),
    );
    expect(saveBtn).toBeTruthy();
    act(() => saveBtn?.click());
    await flushPromises();

    expect(saveSpy).toHaveBeenCalledTimes(1);
    const savedPayload = saveSpy.mock.calls[0][0];
    expect(savedPayload.id).toBe('sec_video');
    expect(savedPayload.desync_split_pos).toBe('1,20');
  });

  it('OutboundsView + AmneziaPremiumPanel inspects key, enforces max 3 countries, shows captcha error, syncs; decodes FPTN and probes URL', async () => {
    const inspectSpy = vi.spyOn(endpoints.sources, 'amneziaInspect').mockResolvedValue({
      ok: true,
      info: {
        api_endpoint: 'https://gw.example.com',
        service_type: 'amnezia_premium',
        default_protocol: 'awg',
        available_countries: [
          { country_code: 'DE', country_name: 'Germany', protocols: ['awg', 'vless'] },
          { country_code: 'NL', country_name: 'Netherlands', protocols: ['awg', 'vless'] },
          { country_code: 'FI', country_name: 'Finland', protocols: ['awg'] },
          { country_code: 'US', country_name: 'United States', protocols: ['vless'] },
        ],
      },
      available_protocols: ['awg', 'vless'],
    });
    const syncSpy = vi.spyOn(endpoints.sources, 'amneziaSync').mockResolvedValue({
      ok: false,
      error: 'Amnezia gateway requires captcha verification (HTTP 402)',
      meta: { last_error: 'Amnezia gateway requires captcha verification (HTTP 402)' },
    });
    const fptnSpy = vi.spyOn(endpoints.sources, 'fptnDecode').mockResolvedValue({
      ok: true,
      servers: [{ name: 'EU-1', host: 'fptn.example.com', port: 443 }],
    });
    const probeSpy = vi.spyOn(endpoints.sources, 'probeUrl').mockResolvedValue({
      ok: true,
      success: true,
      latency_ms: 88,
      status_code: 204,
    });
    const saveSpy = vi.spyOn(endpoints.sources, 'save').mockResolvedValue({ ok: true });

    const root = mount(
      <>
        <OutboundsView navKey="section:outbounds" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // Probe custom URL
    const probeInput = root.querySelector('[data-probe-url]') as HTMLInputElement | null;
    expect(probeInput).toBeTruthy();
    act(() => {
      if (probeInput) {
        probeInput.value = 'https://www.gstatic.com/generate_204';
        probeInput.dispatchEvent(new Event('input', { bubbles: true }));
      }
    });
    const probeBtn = root.querySelector('[data-probe-submit]') as HTMLButtonElement | null;
    act(() => probeBtn?.click());
    await flushPromises();
    expect(probeSpy).toHaveBeenCalledWith(
      expect.objectContaining({ url: 'https://www.gstatic.com/generate_204' }),
    );
    expect(root.textContent).toContain('88');

    // Open Amnezia Premium modal
    const editAmz = root.querySelector('[data-edit-source="src_amz_1"]') as HTMLButtonElement | null;
    expect(editAmz).toBeTruthy();
    act(() => editAmz?.click());
    await flushPromises();

    const modal = root.querySelector('[role="dialog"]')!;
    const inspectBtn = Array.from(modal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Проверить ключ'),
    );
    expect(inspectBtn).toBeTruthy();
    act(() => inspectBtn?.click());
    await flushPromises();
    expect(inspectSpy).toHaveBeenCalledTimes(1);

    // Select NL and FI (DE is already selected -> 3 countries total), then confirm 4th (US) is blocked
    const nlChip = modal.querySelector('[data-amz-country="NL"]') as HTMLButtonElement;
    const fiChip = modal.querySelector('[data-amz-country="FI"]') as HTMLButtonElement;
    const usChip = modal.querySelector('[data-amz-country="US"]') as HTMLButtonElement;
    act(() => nlChip.click());
    act(() => fiChip.click());
    expect(usChip.disabled).toBe(true);
    act(() => usChip.click());
    expect(usChip.getAttribute('aria-pressed')).toBe('false');

    // Sync via explicit button and verify captcha error message renders
    const syncBtn = Array.from(modal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Синхронизировать'),
    );
    expect(syncBtn).toBeTruthy();
    act(() => syncBtn?.click());
    await flushPromises();
    expect(syncSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        id: 'src_amz_1',
        countries: ['DE', 'NL', 'FI'],
      }),
    );
    expect(modal.textContent).toContain('captcha');
    expect(modal.textContent).toContain('402');

    // Switch type to FPTN and decode token
    const typeSelect = modal.querySelector('[data-field="source_type"]') as HTMLSelectElement;
    act(() => {
      typeSelect.value = 'fptn';
      typeSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    const tokenInput = modal.querySelector('[data-field="fptn_access_token"]') as HTMLTextAreaElement;
    act(() => {
      tokenInput.value = 'fptn://demo-token';
      tokenInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const decodeBtn = Array.from(modal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Декодировать'),
    );
    act(() => decodeBtn?.click());
    await flushPromises();
    expect(fptnSpy).toHaveBeenCalledWith('fptn://demo-token');
    expect(modal.textContent).toContain('EU-1');

    const saveBtn = Array.from(modal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Сохранить'),
    );
    act(() => saveBtn?.click());
    await flushPromises();
    expect(saveSpy).toHaveBeenCalled();
  });

  it('ConditionsView + ConditionModal + RuleTracerCard selects .trs list, previews ruleset, traces draft_condition, and saves', async () => {
    const previewSpy = vi.spyOn(endpoints.rulesets, 'preview').mockResolvedValue({
      ok: true,
      items: ['youtube.com', 'googlevideo.com'],
      total: 2,
    });
    const traceSpy = vi.spyOn(endpoints.conditions, 'trace').mockResolvedValue({
      ok: true,
      mode: 'presence',
      matched_section: 'sec_video',
      outbound: 'desync',
      reason: 'community:youtube',
      presence_conditions: [{ id: 'cond_video', name: 'Видео-домены', hits: ['youtube.com'] }],
      presence_sections: [
        { id: 'sec_video', name: 'Видео и стриминг', action: 'desync', hits: ['youtube.com'] },
      ],
      steps: [{ stage: 'condition', result: 'match' }],
    });
    const saveSpy = vi.spyOn(endpoints.conditions, 'save').mockResolvedValue({ ok: true });

    const root = mount(
      <>
        <ConditionsView navKey="section:conditions" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // 2-mode RuleTracerCard in main view
    const tracerInput = root.querySelector('[data-tracer-search]') as HTMLInputElement;
    expect(tracerInput).toBeTruthy();
    act(() => {
      tracerInput.value = 'youtube.com';
      tracerInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const traceBtn = root.querySelector('[data-tracer-submit]') as HTMLButtonElement;
    act(() => traceBtn.click());
    await flushPromises();
    expect(traceSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        mode: 'presence',
        target: 'youtube.com',
      }),
    );
    expect(root.textContent).toContain('Видео-домены');

    // Open ConditionModal
    const editCond = root.querySelector('[data-edit-condition="cond_video"]') as HTMLButtonElement;
    act(() => editCond.click());
    await flushPromises();

    const modal = root.querySelector('[role="dialog"]')!;
    const domainsTab = Array.from(modal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Домены и списки'),
    );
    act(() => domainsTab?.click());
    await flushPromises();

    // Preview .trs ruleset
    const previewBtn = Array.from(modal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Предпросмотр') || b.textContent?.includes('Preview'),
    );
    if (previewBtn) {
      act(() => previewBtn.click());
      await flushPromises();
      expect(previewSpy).toHaveBeenCalledWith(
        expect.objectContaining({ name: 'youtube', format: 'trs' }),
      );
      expect(modal.textContent).toContain('googlevideo.com');
    }

    // Trace unsaved draft_condition
    const draftTraceBtn = modal.querySelector('[data-draft-trace]') as HTMLButtonElement;
    expect(draftTraceBtn).toBeTruthy();
    act(() => draftTraceBtn.click());
    await flushPromises();
    expect(traceSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        draft_condition: expect.objectContaining({
          id: 'cond_video',
          community_lists: ['youtube'],
        }),
      }),
    );

    // Save condition
    const saveBtn = Array.from(modal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Сохранить'),
    );
    act(() => saveBtn?.click());
    await flushPromises();
    expect(saveSpy).toHaveBeenCalledTimes(1);
    expect(saveSpy.mock.calls[0][0].community_lists).toContain('youtube');
  });

  it('BalancersView + BalancerModal + SwitchHistoryModal renders URLTest/Priority cards, opens history, and saves', async () => {
    const switchHistSpy = vi.spyOn(endpoints.core, 'switchHistory').mockResolvedValue({
      ok: true,
      events: [
        {
          timestamp: 1700001234,
          group: 'bal_fast',
          group_display_name: 'Быстрый пул',
          from: 'nl-1',
          to: 'de-2',
          reason: 'failover',
          source: 'core_failover',
          observed: true,
          priority: true,
          old_level: 0,
          new_level: 1,
          trigger: 'probe',
          from_delay_ms: 420,
          to_delay_ms: 38,
          probe: {
            member: 'nl-1',
            url: 'https://www.gstatic.com/generate_204',
            http_status: 504,
            latency_ms: 420,
          },
          policy: {
            mode: 'priority',
            priority_cost_limit_ms: 350,
            tolerance_applied: false,
          },
          quarantined_members: ['nl-1'],
        },
      ],
    });
    const saveSpy = vi.spyOn(endpoints.balancers, 'save').mockResolvedValue({ ok: true });

    const root = mount(
      <>
        <BalancersView navKey="section:balancers" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    expect(root.textContent).toContain('Быстрый пул');
    expect(root.textContent).toContain('URLTest');
    expect(root.textContent).toContain('Резервный приоритет');
    expect(root.textContent).toContain('Priority');

    // Open SwitchHistoryModal
    const histBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('История переключений'),
    );
    expect(histBtn).toBeTruthy();
    act(() => histBtn?.click());
    await flushPromises();
    expect(switchHistSpy).toHaveBeenCalledTimes(1);
    const histModal = root.querySelector('[role="dialog"]')!;
    expect(histModal.textContent).toContain('Переход на резерв');
    expect(histModal.textContent).toContain('nl-1');
    expect(histModal.textContent).toContain('de-2');
    expect(histModal.textContent).toContain('L0 → L1');
    expect(histModal.textContent).toContain('Периодическая проверка');
    expect(histModal.textContent).toContain('https://www.gstatic.com/generate_204');
    closeAllModals();
    await flushPromises();

    // Open BalancerModal and save
    const editBtn = root.querySelector('[data-edit-balancer="bal_fast"]') as HTMLButtonElement;
    act(() => editBtn.click());
    await flushPromises();

    const modal = root.querySelector('[role="dialog"]')!;
    const tolInput = modal.querySelector('[data-field="tolerance"]') as HTMLInputElement;
    act(() => {
      tolInput.value = '80';
      tolInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const saveBtn = Array.from(modal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Сохранить'),
    );
    act(() => saveBtn?.click());
    await flushPromises();

    expect(saveSpy).toHaveBeenCalledTimes(1);
    expect(saveSpy.mock.calls[0][0]).toEqual(
      expect.objectContaining({
        id: 'bal_fast',
        balancer_type: 'urltest',
        tolerance: 80,
      }),
    );
  });

  it('AmneziaPremiumPanel blocks sync on unsaved source and intercepts [REDACTED] key on inspect', async () => {
    const inspectSpy = vi.spyOn(endpoints.sources, 'amneziaInspect');
    const syncSpy = vi.spyOn(endpoints.sources, 'amneziaSync');

    const root = mount(
      <>
        <OutboundsView navKey="section:outbounds" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // Open NEW source modal via QuickCreate -> choose amnezia_premium -> Sync must be disabled
    const addBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Добавить источник'),
    );
    act(() => addBtn?.click());
    const quickPick = (await waitForSelector(
      root,
      '[data-quick-source-type="amnezia_premium"]',
    )) as HTMLButtonElement | null;
    expect(quickPick).not.toBeNull();
    act(() => quickPick!.click());
    setInputValue(root.querySelector('[data-quick-create-name]') as HTMLInputElement, 'Amnezia');
    act(() => (root.querySelector('[data-quick-create-confirm]') as HTMLButtonElement).click());
    await flushPromises();

    const newModal = root.querySelector('[role="dialog"]')!;
    const typeSelect = newModal.querySelector('[data-field="source_type"]') as HTMLSelectElement;
    act(() => {
      typeSelect.value = 'amnezia_premium';
      typeSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    const syncBtn = newModal.querySelector('[data-amz-sync]') as HTMLButtonElement;
    expect(syncBtn.disabled).toBe(true);
    act(() => syncBtn.click());
    await flushPromises();
    expect(syncSpy).not.toHaveBeenCalled();

    // Fill key as [REDACTED] and click Inspect -> must intercept locally and never send [REDACTED]
    const keyInput = newModal.querySelector('[data-field="amnezia_premium_key"]') as HTMLTextAreaElement;
    act(() => {
      keyInput.value = '[REDACTED]';
      keyInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const inspectBtn = Array.from(newModal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Проверить ключ'),
    );
    act(() => inspectBtn?.click());
    await flushPromises();
    expect(inspectSpy).not.toHaveBeenCalled();
    expect(newModal.textContent).toContain('Ключ уже сохранён на сервере');
  });

  it('OutboundModal renders and saves openconnect, mtproto, VLESS Reality, and desync_ttl fields', async () => {
    const saveSpy = vi.spyOn(endpoints.sources, 'save').mockResolvedValue({ ok: true });
    const root = mount(
      <>
        <OutboundsView navKey="section:outbounds" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    const addBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Добавить источник'),
    );
    act(() => addBtn?.click());
    const quickPick = (await waitForSelector(
      root,
      '[data-quick-source-type="subscription"]',
    )) as HTMLButtonElement | null;
    expect(quickPick).not.toBeNull();
    act(() => quickPick!.click());
    setInputValue(root.querySelector('[data-quick-create-name]') as HTMLInputElement, 'MultiTest');
    act(() => (root.querySelector('[data-quick-create-confirm]') as HTMLButtonElement).click());
    await flushPromises();

    const modal = root.querySelector('[role="dialog"]')!;
    const nameInput = modal.querySelector('[data-field="name"]') as HTMLInputElement;
    act(() => {
      nameInput.value = 'MultiTest';
      nameInput.dispatchEvent(new Event('input', { bubbles: true }));
    });

    const typeSelect = modal.querySelector('[data-field="source_type"]') as HTMLSelectElement;
    act(() => {
      typeSelect.value = 'openconnect';
      typeSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    expect(modal.querySelector('[data-field="openconnect_authgroup"]')).toBeTruthy();

    act(() => {
      typeSelect.value = 'mtproto';
      typeSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    expect(modal.querySelector('[data-field="mtproto_ws_path"]')).toBeTruthy();

    act(() => {
      typeSelect.value = 'vless';
      typeSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    const pubInput = modal.querySelector('[data-field="reality_public_key"]') as HTMLInputElement;
    const sidInput = modal.querySelector('[data-field="reality_short_id"]') as HTMLInputElement;
    const flowInput = modal.querySelector('[data-field="flow"]') as HTMLInputElement;
    expect(pubInput).toBeTruthy();
    expect(sidInput).toBeTruthy();
    expect(flowInput).toBeTruthy();
    act(() => {
      pubInput.value = 'pbk-demo';
      pubInput.dispatchEvent(new Event('input', { bubbles: true }));
      sidInput.value = 'abcd1234';
      sidInput.dispatchEvent(new Event('input', { bubbles: true }));
      flowInput.value = 'xtls-rprx-vision';
      flowInput.dispatchEvent(new Event('input', { bubbles: true }));
    });

    act(() => {
      typeSelect.value = 'desync';
      typeSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    const ttlInput = modal.querySelector('[data-field="desync_ttl"]') as HTMLInputElement;
    expect(ttlInput).toBeTruthy();
    act(() => {
      ttlInput.value = '7';
      ttlInput.dispatchEvent(new Event('input', { bubbles: true }));
    });

    const saveBtn = Array.from(modal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Сохранить'),
    );
    act(() => saveBtn?.click());
    await flushPromises();

    expect(saveSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        name: 'MultiTest',
        source_type: 'desync',
        desync_ttl: 7,
        desync_quic_fake: true,
        desync_auto_tune: true,
        reality_public_key: 'pbk-demo',
        reality_short_id: 'abcd1234',
        flow: 'xtls-rprx-vision',
      }),
    );
    expect('desync_udp_fake' in (saveSpy.mock.calls[0][0] as Record<string, unknown>)).toBe(false);
  });

  it('SectionModal displays dns_servers for action=dns and switches all 4 tabs', async () => {
    const root = mount(
      <>
        <SectionsView navKey="section:sections" />
        <ModalHost />
      </>,
    );
    await flushPromises();

    const addBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Добавить секцию'),
    );
    act(() => addBtn?.click());
    const quickPick = (await waitForSelector(
      root,
      '[data-quick-template="proxy"]',
    )) as HTMLButtonElement | null;
    expect(quickPick).not.toBeNull();
    act(() => quickPick!.click());
    setInputValue(root.querySelector('[data-quick-create-name]') as HTMLInputElement, 'ProxySec');
    act(() => (root.querySelector('[data-quick-create-confirm]') as HTMLButtonElement).click());
    await flushPromises();

    const modal = root.querySelector('[role="dialog"]')!;
    const actionSelect = modal.querySelectorAll('select')[0] as HTMLSelectElement;
    act(() => {
      actionSelect.value = 'dns';
      actionSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    expect(modal.textContent).toContain('DNS-сервер');
    const tabLabels = Array.from(modal.querySelectorAll('[role="tab"]')).map((b) => b.textContent?.trim());
    expect(tabLabels).toEqual(['Настройки', 'Условия']);

    const condTab = Array.from(modal.querySelectorAll('[role="tab"]')).find((b) =>
      b.textContent?.includes('Условия'),
    ) as HTMLButtonElement;
    expect(condTab).toBeTruthy();
    act(() => condTab.click());
    expect(condTab.getAttribute('aria-selected')).toBe('true');

    // Switch back to proxy to verify 3 tabs appear (no awg_manual)
    const setTab = Array.from(modal.querySelectorAll('[role="tab"]')).find((b) =>
      b.textContent?.includes('Настройки'),
    ) as HTMLButtonElement;
    act(() => setTab.click());
    act(() => {
      actionSelect.value = 'proxy';
      actionSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    expect(Array.from(modal.querySelectorAll('[role="tab"]')).map((b) => b.textContent?.trim())).toEqual([
      'Настройки',
      'Условия',
      'Серверы',
    ]);
    for (const label of ['Условия', 'Серверы']) {
      const tabBtn = Array.from(modal.querySelectorAll('[role="tab"]')).find((b) =>
        b.textContent?.includes(label),
      ) as HTMLButtonElement;
      expect(tabBtn).toBeTruthy();
      act(() => tabBtn.click());
      expect(tabBtn.getAttribute('aria-selected')).toBe('true');
    }
  });

  it('BalancerModal renders and saves testing_urls, recovery_check_interval, and priority_levels', async () => {
    const saveSpy = vi.spyOn(endpoints.balancers, 'save').mockResolvedValue({ ok: true });
    const root = mount(
      <>
        <BalancersView navKey="section:balancers" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    const editFast = root.querySelector('[data-edit-balancer="bal_fast"]') as HTMLButtonElement;
    act(() => editFast.click());
    await flushPromises();
    expect(root.querySelector('[role="dialog"] [data-field="testing_urls"]')).toBeTruthy();
    expect(root.querySelector('[role="dialog"] [data-field="health_urls"]')).toBeNull();
    closeAllModals();
    await flushPromises();

    const editPrio = root.querySelector('[data-edit-balancer="bal_prio"]') as HTMLButtonElement;
    act(() => editPrio.click());
    await flushPromises();

    const modal = root.querySelector('[role="dialog"]')!;
    expect(modal.querySelector('[data-field="testing_urls"]')).toBeNull();
    expect(modal.querySelector('[data-field="health_urls"]')).toBeTruthy();
    expect(modal.querySelector('[data-field="priority_levels"]')).toBeTruthy();
    const recInput = modal.querySelector('[data-field="recovery_check_interval"]') as HTMLInputElement;
    expect(recInput).toBeTruthy();
    act(() => {
      recInput.value = '45s';
      recInput.dispatchEvent(new Event('input', { bubbles: true }));
    });

    const addTierBtn = modal.querySelector('[data-add-priority-tier]') as HTMLButtonElement;
    act(() => addTierBtn.click());

    const saveBtn = Array.from(modal.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Сохранить'),
    );
    act(() => saveBtn?.click());
    await flushPromises();

    expect(saveSpy).toHaveBeenCalledTimes(1);
    const saved = saveSpy.mock.calls[0][0];
    expect(saved.recovery_check_interval).toBe('45s');
    expect(Array.isArray(saved.priority_levels)).toBe(true);
    expect((saved.priority_levels as unknown[]).length).toBe(2);
  });

  it('OutboundsView renders benchmark latency results on the source card', async () => {
    vi.spyOn(endpoints.sources, 'benchmark').mockResolvedValue({
      ok: true,
      results: [
        { tag: 'nl-1', latency_ms: 47, ok: true },
        { tag: 'de-2', latency_ms: 63, ok: true },
      ],
    });
    const root = mount(
      <>
        <OutboundsView navKey="section:outbounds" />
        <ToastHost />
      </>,
    );
    await flushPromises();

    const benchBtn = root.querySelector('[data-benchmark-source="src_sub_1"]') as HTMLButtonElement;
    expect(benchBtn).toBeTruthy();
    act(() => benchBtn.click());
    await flushPromises();

    const panel = root.querySelector('[data-benchmark-results="src_sub_1"]');
    expect(panel).toBeTruthy();
    expect(panel?.textContent).toContain('nl-1');
    expect(panel?.textContent).toContain('47 ms');
    expect(panel?.textContent).toContain('de-2');
    expect(panel?.textContent).toContain('63 ms');
  });

  it('supports OutboundGroups CRUD, data.entries/delay_ms benchmark, pipeline rows, and RuleTracer port validation', async () => {
    const saveGroupSpy = vi.spyOn(endpoints.groups, 'save').mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.sources, 'benchmark').mockResolvedValue({
      ok: true,
      data: {
        entries: [{ tag: 'fi-fast', delay_ms: 31, ok: true }],
      },
    });
    const root = mount(
      <>
        <OutboundsView navKey="section:outbounds" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    await flushPromises();

    // Benchmark data.entries + delay_ms parsing
    const benchBtn = root.querySelector('[data-benchmark-source="src_sub_1"]') as HTMLButtonElement;
    act(() => benchBtn.click());
    await flushPromises();
    expect(root.querySelector('[data-benchmark-results="src_sub_1"]')?.textContent).toContain(
      '31 ms',
    );

    // OutboundGroupsPanel create group
    const addGrpBtn = root.querySelector('[data-add-group]') as HTMLButtonElement;
    expect(addGrpBtn).not.toBeNull();
    act(() => addGrpBtn.click());
    const grpInput = (await waitForSelector(
      root,
      '[data-group-name-input]',
    )) as HTMLInputElement;
    act(() => {
      grpInput.value = 'EU Pool';
      grpInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => (root.querySelector('[data-group-save]') as HTMLButtonElement).click());
    await flushPromises();
    expect(saveGroupSpy).toHaveBeenCalledWith(
      expect.objectContaining({ name: 'EU Pool', fail_policy: 'last_alive' }),
    );
  });

  it('validates port 1..65535 in RuleTracerCard and renders distinct pipeline rows in SectionsView', async () => {
    const traceSpy = vi.spyOn(endpoints.conditions, 'trace').mockResolvedValue({ ok: true });
    const root = mount(
      <>
        <RuleTracerCard />
        <SectionsView navKey="section:sections" />
      </>,
    );
    await flushPromises();

    // Invalid port blocked locally
    const portInput = root.querySelector('input[placeholder*="443"]') as HTMLInputElement;
    act(() => {
      portInput.value = '99999';
      portInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => (root.querySelector('[data-tracer-submit]') as HTMLButtonElement).click());
    await flushPromises();
    expect(traceSpy).not.toHaveBeenCalled();
    expect(root.textContent).toContain('65535');

    // Switch SectionsView to pipeline mode -> renders distinct pipeline row
    const pipeBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Конвейер'),
    ) as HTMLButtonElement;
    act(() => pipeBtn.click());
    expect(root.querySelector('[data-pipeline-row]')).not.toBeNull();
  });

  it('uses valid multi_disorder preset in discord_desync and shows dns_use_wan, domains, and ports in SectionModal', async () => {
    const { SECTION_QUICK_TEMPLATES } = await import('./QuickCreateModal');
    const discordTpl = SECTION_QUICK_TEMPLATES.find((t) => t.id === 'discord_desync');
    expect(discordTpl?.draft.desync_preset).toBe('multi_disorder');

    const root = mount(
      <>
        <SectionsView navKey="section:sections" />
        <ModalHost />
      </>,
    );
    await flushPromises();

    // Open dns WAN ISP template -> dns_use_wan switch is present & checked
    const addBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Добавить секцию'),
    ) as HTMLButtonElement;
    act(() => addBtn.click());
    const dnsPick = (await waitForSelector(root, '[data-quick-template="dns"]')) as HTMLButtonElement;
    act(() => dnsPick.click());
    const wanCheck = root.querySelector('[data-quick-dns-wan]') as HTMLInputElement | null;
    expect(wanCheck).not.toBeNull();
    act(() => {
      wanCheck!.checked = true;
      wanCheck!.dispatchEvent(new Event('change', { bubbles: true }));
    });
    setInputValue(root.querySelector('[data-quick-create-name]') as HTMLInputElement, 'DNS ISP');
    act(() => (root.querySelector('[data-quick-create-confirm]') as HTMLButtonElement).click());
    await flushPromises();
    const modal = root.querySelector('[role="dialog"]') as HTMLElement;
    expect(modal.textContent).toContain('Использовать DNS провайдера с порта WAN');

    // Conditions tab exposes domains and rule_set_urls, and hides ports for dns
    const condTab = Array.from(modal.querySelectorAll('[role="tab"]')).find((b) =>
      b.textContent?.includes('Условия'),
    ) as HTMLButtonElement;
    act(() => condTab.click());
    expect(modal.textContent).toContain('Домены');
    expect(modal.textContent).not.toContain('Порты');
  });

  it('matches v2.0.5-beta.8 studio helpers: balancer badges, base64 sub headers, pluralRu, and URL Prober placement', async () => {
    const helpers = await import('./studioHelpers');
    expect(helpers.formatBalancerModeBadge('urltest', 'least_test')).toBe('URLTEST • АВТОВЫБОР');
    expect(helpers.formatBalancerModeBadge('urltest', 'stability')).toBe('STABILITY • БЕЗ ДЖИТТЕРА');
    expect(helpers.formatBalancerModeBadge('priority', 'priority')).toBe('PRIORITY • КАСКАД');
    expect(helpers.decodeSubHeaderValue('base64:0J/RgNC+0LLQsNC50LTQtdGA')).toBe('Провайдер');
    expect(helpers.pluralRu(1, 'пир', 'пира', 'пиров')).toBe('пир');
    expect(helpers.pluralRu(3, 'пир', 'пира', 'пиров')).toBe('пира');
    expect(helpers.pluralRu(5, 'пир', 'пира', 'пиров')).toBe('пиров');

    const root = mount(<OutboundsView navKey="section:outbounds" />);
    await flushPromises();
    const groupsEl = root.querySelector('[data-outbound-groups-panel]');
    const proberEl = root.querySelector('[data-url-prober]');
    expect(groupsEl).not.toBeNull();
    expect(proberEl).not.toBeNull();
    expect(
      Boolean(groupsEl && proberEl && (groupsEl.compareDocumentPosition(proberEl) & Node.DOCUMENT_POSITION_FOLLOWING)),
    ).toBe(true);
  });

  it('covers Wave 1 review fixes: URL Prober group contract, Outbounds view switch, Conditions/Balancers schema fields, Sections icon & Rules tab', async () => {
    const probeSpy = vi.spyOn(endpoints.sources, 'probeUrl').mockResolvedValue({
      ok: true,
      reachable_count: 2,
      total_count: 3,
      results: [
        { tag: 'nl-1', reachable: true, delay_ms: 42 },
        { tag: 'de-1', reachable: false, error: 'timeout' },
      ],
    });
    const outRoot = mount(<OutboundsView navKey="section:outbounds" />);
    await flushPromises();
    const sel = outRoot.querySelector('[data-url-prober] select') as HTMLSelectElement;
    const opts = Array.from(sel.options).map((o) => o.value);
    expect(opts).toContain('all');
    expect(opts).toContain('src:src_sub_1');
    expect(opts).toContain('bal:bal_fast');
    act(() => {
      sel.value = 'src:src_sub_1';
      sel.dispatchEvent(new Event('change', { bubbles: true }));
    });
    act(() => {
      (outRoot.querySelector('[data-probe-submit]') as HTMLButtonElement).click();
    });
    await flushPromises();
    expect(probeSpy).toHaveBeenCalledWith({
      url: 'https://www.gstatic.com/generate_204',
      group: 'src:src_sub_1',
    });
    expect(outRoot.textContent).toContain('2 / 3');

    const cardsBtn = Array.from(outRoot.querySelectorAll('.tachyon-studio-view-btn')).find((b) =>
      b.textContent?.includes('Карточки'),
    ) as HTMLButtonElement;
    act(() => cardsBtn.click());
    expect(outRoot.querySelector('.tachyon-studio-body--cards')).not.toBeNull();

    appStore.setState({
      store: {
        ...(appStore.getState().store as Record<string, unknown>),
        conditions: [
          {
            id: 'cond_ext',
            label: 'Ext Cond',
            enabled: true,
            condition_type: 'atomic',
            geoip_codes: ['RU'],
            source_inbounds: ['in_vless'],
            ip_cidrs: ['10.20.0.0/16'],
          },
        ],
        balancers: [
          {
            id: 'bal_hrw',
            label: 'Sticky Bal',
            enabled: true,
            balancer_type: 'urltest',
            mode: 'sticky',
            check_interval: 60,
            check_interval_jitter: 15,
            sticky_hash: 'src_ip',
            balancer_pool: ['n1', 'n2'],
          },
        ],
      },
    });
    const condRoot = mount(<ConditionsView navKey="section:conditions" />);
    await flushPromises();
    expect(condRoot.textContent).toContain('GeoIP: RU');
    expect(condRoot.textContent).toContain('Inbound: in_vless');
    expect(condRoot.textContent).toContain('10.20.0.0/16');

    const balRoot = mount(<BalancersView navKey="section:balancers" />);
    await flushPromises();
    expect(balRoot.textContent).toContain('±15s');
    expect(balRoot.textContent).toContain('HRW: src_ip');
    expect(balRoot.textContent).toContain('Пул: 2');

    const secRoot = mount(
      <>
        <SectionsView navKey="section:sections" />
        <ModalHost />
      </>,
    );
    await flushPromises();
    const iconBtn = secRoot.querySelector('[data-section-card="sec_video"] button.tachyon-studio-card__icon') as HTMLButtonElement | null;
    expect(iconBtn).not.toBeNull();
    const rulesBtn = Array.from(secRoot.querySelectorAll('[data-section-card="sec_video"] button')).find(
      (b) => b.textContent?.trim() === 'Правила',
    ) as HTMLButtonElement;
    act(() => rulesBtn.click());
    await flushPromises();
    const condTab = Array.from(secRoot.querySelectorAll('[role="dialog"] [role="tab"]')).find((b) =>
      b.textContent?.includes('Условия'),
    ) as HTMLButtonElement;
    expect(condTab.getAttribute('aria-selected')).toBe('true');
  });

  it('covers final polish: Balancers priority_levels fallback, Sections icon rules, and Outbounds probeTarget default', async () => {
    appStore.setState({
      store: {
        ...(appStore.getState().store as Record<string, unknown>),
        balancers: [
          {
            id: 'bal_empty_prio',
            label: 'Fallback Priority',
            enabled: true,
            balancer_type: 'priority',
            mode: 'priority',
            priority_levels: [],
            outbound_group_levels: ['grp_primary', 'grp_backup'],
          },
        ],
        sections: [
          {
            id: 'block',
            label: 'Block Ads',
            enabled: true,
            action: 'block',
            condition_refs: ['cond_tel'],
            community_lists: ['telemetry'],
          },
          {
            id: 'main',
            label: 'Main',
            enabled: true,
            action: 'proxy',
            condition_refs: ['cond_many'],
            outbound_source_refs: ['src_sub_1'],
          },
        ],
        conditions: [
          {
            id: 'cond_tel',
            label: 'Telemetry Block',
            enabled: true,
            community_lists: ['telemetry', 'ads'],
          },
          {
            id: 'cond_many',
            label: 'Main Bundle',
            enabled: true,
            community_lists: [
              'telegram',
              'youtube',
              'discord',
              'openai',
              'instagram',
              'netflix',
              'spotify',
            ],
          },
        ],
      },
    });

    const balRoot = mount(<BalancersView navKey="section:balancers" />);
    await flushPromises();
    expect(balRoot.textContent).toContain('#1: grp_primary');
    expect(balRoot.textContent).toContain('#2: grp_backup');

    const secRoot = mount(<SectionsView navKey="section:sections" />);
    await flushPromises();
    const blockIcon = secRoot.querySelector('[data-section-card="block"] .tachyon-studio-card__icon svg');
    expect(blockIcon).not.toBeNull();
    // Must render Ban icon (circle + line), NOT Telegram paper plane path
    expect(blockIcon?.querySelector('circle')).not.toBeNull();
    expect(blockIcon?.innerHTML).not.toContain('m22 2-7 20-4-9-9-4Z');

    const mainIcon = secRoot.querySelector('[data-section-card="main"] .tachyon-studio-card__icon svg');
    expect(mainIcon).not.toBeNull();
    expect(mainIcon?.innerHTML).not.toContain('m22 2-7 20-4-9-9-4Z');

    const outRoot = mount(<OutboundsView navKey="section:outbounds" />);
    await flushPromises();
    const sel = outRoot.querySelector('[data-url-prober] select') as HTMLSelectElement;
    expect(sel.value).toBe('all');
  });

  it('Wave 3 Round 1: enforces exact Rust serde payload types across Outbound, Section, Condition, Balancer modals and wires quick templates', async () => {
    expect(SECTION_QUICK_TEMPLATES.map((t) => t.id)).toEqual([
      'proxy',
      'dpi',
      'cs2_faceit',
      'discord_desync',
      'bypass',
      'block',
      'dns',
    ]);
    expect(CONDITION_QUICK_TEMPLATES.length).toBeGreaterThanOrEqual(3);
    expect(CONDITION_QUICK_TEMPLATES.every((t) => !('operator' in t.draft))).toBe(true);
    expect(BALANCER_QUICK_TEMPLATES.map((t) => t.id)).toEqual([
      'urltest',
      'stability',
      'sticky',
      'least_load',
      'weighted',
      'passive',
      'hedged',
      'throughput',
      'quota',
      'round_robin',
      'failover',
      'priority',
    ]);

    // 1. OutboundModal: canonical wg_* keys, bool custom_device_headers, string desync_udp_keep_socket, numeric ports/concurrency
    const saveSrc = vi.spyOn(endpoints.sources, 'save').mockResolvedValue({ ok: true });
    const obRoot = mount(
      <OutboundModal
        initial={{
          id: 'src_awg',
          name: 'AWG Test',
          source_type: 'awg',
          wg_endpoint: '1.2.3.4:51820',
          wg_local_address: '10.0.0.2/32',
          custom_device_headers: true,
          desync_udp_keep_socket: '1',
          csqtt_raw_port: 46000,
          anytls_min_idle_session: 2,
          naive_insecure_concurrency: 3,
        }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(obRoot.querySelector('[data-outbound-awg-block]')).not.toBeNull();
    expect(obRoot.querySelector('[data-field="wg_local_address"]')).not.toBeNull();
    act(() => (obRoot.querySelector('[data-outbound-tab="advanced"]') as HTMLButtonElement).click());
    expect(obRoot.querySelector('[data-outbound-advanced-tab]')).not.toBeNull();
    act(() => (obRoot.querySelector('button.btn-primary') as HTMLButtonElement).click());
    await flushPromises();
    const obPayload = saveSrc.mock.calls[0][0] as Record<string, unknown>;
    expect(obPayload.wg_endpoint).toBe('1.2.3.4:51820');
    expect(typeof obPayload.custom_device_headers).toBe('boolean');
    expect(obPayload.desync_udp_keep_socket).toBe('1');
    expect(typeof obPayload.csqtt_raw_port).toBe('number');
    expect(typeof obPayload.anytls_min_idle_session).toBe('number');
    expect(typeof obPayload.naive_insecure_concurrency).toBe('number');
    expect('awg_server_address' in obPayload).toBe(false);
    expect('warp_flow_uri' in obPayload).toBe(false);
    expect('openvpn_server' in obPayload).toBe(false);
    expect('tewfai_pqc_enabled' in obPayload).toBe(false);

    // 2. SectionModal: canonical types & no duplicate aliases / awg_* on RoutingSection payload
    const saveSec = vi.spyOn(endpoints.sections, 'save').mockResolvedValue({ ok: true });
    const secRoot = mount(
      <SectionModal
        initial={{
          id: 'sec_t',
          label: 'Test',
          action: 'desync',
          fail_policy: 'direct',
          override_port: 8443,
          global_rules: ['ads'],
          default_interface_address: ['10.0.0.1/24'],
          interface_address: ['10.0.0.2/24'],
          section_include_regex: ['^DE'],
          section_exclude_regex: ['^RU'],
          desync_udp_keep_socket: '1',
        }}
        allSections={[]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(secRoot.querySelector('[data-section-fail-policy-tuning]')).toBeNull();
    expect(secRoot.querySelector('[data-field="desync_opts"]')).not.toBeNull();
    expect(secRoot.querySelector('[data-section-open-fuzzer]')).not.toBeNull();
    expect(Array.from(secRoot.querySelectorAll('[role="tab"]')).map((el) => el.textContent?.trim())).toEqual([
      'Настройки',
      'Условия',
    ]);
    expect(secRoot.textContent).not.toContain('awg_private_key');
    expect(secRoot.textContent).not.toContain('fail_policy_timeout');
    expect(secRoot.textContent).not.toContain('sort_by_latency');
    expect(secRoot.textContent).not.toContain('packet_encoding');
    expect(secRoot.textContent).not.toContain('resolve_real_ip_for_routing');

    const saveSecBtn = Array.from(secRoot.querySelectorAll('button.btn-primary')).pop() as HTMLButtonElement;
    await act(async () => saveSecBtn.click());
    await flushPromises();
    const secPayload = saveSec.mock.calls[0][0] as Record<string, unknown>;
    expect(secPayload.override_port).toBe(8443);
    expect(Array.isArray(secPayload.global_rules)).toBe(true);
    expect(Array.isArray(secPayload.default_interface_address)).toBe(true);
    expect(Array.isArray(secPayload.interface_address)).toBe(true);
    expect(Array.isArray(secPayload.section_include_regex)).toBe(true);
    expect(Array.isArray(secPayload.section_exclude_regex)).toBe(true);
    expect(secPayload.desync_udp_keep_socket).toBe('1');
    expect('routed_dns_server' in secPayload).toBe(false);
    expect('excluded_domains' in secPayload).toBe(false);
    expect('dns_server' in secPayload).toBe(false);
    expect('mode_overrides_json' in secPayload).toBe(false);
    expect(Object.keys(secPayload).some((k) => k.startsWith('awg_'))).toBe(false);

    // Tunnel proxy section shows fail_policy tuning, packet_encoding, sort_by_latency, resolve_real_ip_for_routing, and 3 tabs (no awg_manual)
    const proxySecRoot = mount(
      <SectionModal
        initial={{ id: 'sec_proxy_t', label: 'ProxyT', action: 'proxy', fail_policy: 'direct' }}
        allSections={[]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(proxySecRoot.querySelector('[data-section-fail-policy-tuning]')).not.toBeNull();
    expect(proxySecRoot.textContent).toContain('Таймаут (мс)');
    expect(proxySecRoot.textContent).toContain('Порог восстановления');
    expect(proxySecRoot.textContent).toContain('UDP over TCP (инкапсуляция UDP)');
    expect(proxySecRoot.textContent).toContain('Сортировать по задержке');
    expect(proxySecRoot.textContent).toContain('Разрешать реальный IP для маршрутизации');
    expect(proxySecRoot.textContent).toContain('Проверять прямое соединение WAN');
    const tuningBlock = proxySecRoot.querySelector('[data-section-fail-policy-tuning]') as HTMLElement;
    expect(tuningBlock.querySelectorAll('.ty-form-row').length).toBeGreaterThan(0);
    expect(tuningBlock.querySelector('div[style*="grid-template-columns"]')).toBeNull();
    const serversTabBtn = Array.from(proxySecRoot.querySelectorAll('[role="tab"]')).find((el) =>
      el.textContent?.includes('Серверы'),
    ) as HTMLButtonElement;
    expect(serversTabBtn).toBeTruthy();
    act(() => serversTabBtn.click());
    expect(proxySecRoot.textContent).not.toContain('override_priority_levels');

    // Default fail_policy is 'keep' and hides fail-policy tuning block
    const keepSecRoot = mount(
      <SectionModal
        initial={{ id: 'sec_keep', label: 'Keep', action: 'proxy' }}
        allSections={[]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(keepSecRoot.querySelector('[data-section-fail-policy-tuning]')).toBeNull();
    expect(keepSecRoot.textContent).toContain('Сохранить (по умолчанию)');

    // 3. ConditionModal: no operator alias, numeric override_port, canonical user_subnets/geoip_codes
    const saveCond = vi.spyOn(endpoints.conditions, 'save').mockResolvedValue({ ok: true });
    const condRoot = mount(
      <ConditionModal
        initial={{ id: 'c_1', name: 'Rule', condition_type: 'atomic', operator: 'all', domains: ['a.com', 'a.com'], ip_cidr: ['1.1.1.0/24'], geoip_country: ['nl'] }}
        allConditions={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    const tabs = Array.from(condRoot.querySelectorAll('[role="tab"]')) as HTMLButtonElement[];
    act(() => tabs[1].click());
    expect(condRoot.querySelector('[data-field="user_domains"]')).not.toBeNull();
    expect(condRoot.querySelector('[data-cond-dedupe-domains]')).not.toBeNull();
    act(() => tabs[2].click());
    expect(condRoot.querySelector('[data-field="source_policies"]')).not.toBeNull();
    expect(condRoot.querySelector('[data-field="clash_modes"]')).not.toBeNull();
    expect(condRoot.querySelector('[data-field="override_port"]')).not.toBeNull();
    await act(async () => (condRoot.querySelector('button.btn-primary') as HTMLButtonElement).click());
    await flushPromises();
    const condPayload = saveCond.mock.calls[0][0] as Record<string, unknown>;
    expect('operator' in condPayload).toBe(false);
    expect('ip_cidr' in condPayload).toBe(false);
    expect('excluded_ips' in condPayload).toBe(false);
    expect('geoip_country' in condPayload).toBe(false);
    expect(typeof condPayload.override_port).toBe('number');
    expect(condPayload.user_subnets).toEqual(['1.1.1.0/24']);
    expect(condPayload.geoip_codes).toEqual(['nl']);

    // 4. BalancerModal: numeric check_interval_jitter (u32), tri-state early_abort, _target_sections
    const saveBal = vi.spyOn(endpoints.balancers, 'save').mockResolvedValue({ ok: true });
    const balRoot = mount(
      <BalancerModal
        initial={{ id: 'b_1', name: 'Bal', balancer_type: 'priority', check_interval_jitter: 30, priority_levels: [{ name: 'T1' }] }}
        allSections={[
          { id: 'sec_a', label: 'Секция A', balancer_refs: ['b_1'] },
          { id: 'sec_b', label: 'Секция B', balancer_refs: ['other'] },
        ]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(balRoot.querySelector('[data-field="early_abort_quarantine"]')).not.toBeNull();
    expect(balRoot.querySelector('[data-field="expected_status_by_url"]')).not.toBeNull();
    expect(balRoot.querySelector('[data-field="outbound_group_levels"]')).not.toBeNull();
    const targetSec = balRoot.querySelector('[data-field="_target_sections"]');
    expect(targetSec?.textContent).toContain('Секция A');
    expect(targetSec?.textContent).not.toContain('Секция B');
    await act(async () => (balRoot.querySelector('button.btn-primary') as HTMLButtonElement).click());
    await flushPromises();
    const balPayload = saveBal.mock.calls[0][0] as Record<string, unknown>;
    expect(balPayload.check_interval_jitter).toBe(30);
    expect(typeof balPayload.check_interval_jitter).toBe('number');
    expect('_target_sections' in balPayload).toBe(false);

    const unlinkedBalRoot = mount(
      <BalancerModal
        initial={{ id: 'b_unused', name: 'Unused', balancer_type: 'urltest' }}
        allSections={[{ id: 'sec_a', label: 'Секция A', balancer_refs: ['b_1'] }]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(unlinkedBalRoot.querySelector('[data-field="_target_sections"]')?.textContent).toContain(
      'Пока не привязан к секциям',
    );
    expect(unlinkedBalRoot.querySelector('[data-field="priority_levels"]')).toBeNull();
    expect(unlinkedBalRoot.querySelector('[data-field="outbound_group_levels"]')).toBeNull();
    expect(unlinkedBalRoot.textContent).not.toContain('testing_urls');
    expect(unlinkedBalRoot.textContent).not.toContain('balancer_pool');
    const musVals = Array.from(
      unlinkedBalRoot.querySelectorAll('[data-field="multi_url_strategy"] option'),
    ).map((o) => (o as HTMLOptionElement).value);
    expect(musVals).toEqual(['', 'worst_case', 'best_case', 'best_case_target', 'average']);

    // Wave 6 parity checks: no duplicate .trs preview buttons, no snake_case labels, multiline domains textarea, worst_case/best_case/average
    const condParity = mount(
      <ConditionModal
        initial={{ id: 'c_w6', name: 'Parity', condition_type: 'atomic', community_lists: ['youtube', 'discord'] }}
        allConditions={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    const cTabs = Array.from(condParity.querySelectorAll('[role="tab"]')) as HTMLButtonElement[];
    act(() => cTabs[1].click());
    expect(condParity.textContent).not.toContain('Предпросмотр youtube.trs');
    expect(condParity.textContent).not.toContain('user_domains');
    expect(condParity.textContent).not.toContain('rule_set');
    act(() => cTabs[2].click());
    const condLabels = Array.from(condParity.querySelectorAll('.ty-form-row__label')).map((el) => el.textContent ?? '');
    expect(condLabels.some((lbl) => /[a-z]+_[a-z]+/.test(lbl))).toBe(false);

    const secParity = mount(
      <SectionModal
        initial={{ id: 's_w6', label: 'SecW6', action: 'proxy', domains: ['a.com', 'b.com'] }}
        allSections={[]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    const sTabs = Array.from(secParity.querySelectorAll('[role="tab"]')) as HTMLButtonElement[];
    act(() => sTabs[1].click());
    const domArea = secParity.querySelector('textarea[data-field="domains"]') as HTMLTextAreaElement | null;
    expect(domArea).not.toBeNull();
    expect(domArea?.value).toBe('a.com\nb.com');

    const obParity = mount(
      <OutboundModal
        initial={{ id: 'src_w6', name: 'Sub', source_type: 'subscription' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    act(() => (obParity.querySelector('[data-outbound-tab="advanced"]') as HTMLButtonElement).click());
    const obLabels = Array.from(obParity.querySelectorAll('.ty-form-row__label')).map((el) => el.textContent ?? '');
    expect(obLabels.some((lbl) => /[a-z]+_[a-z]+/.test(lbl))).toBe(false);

    // 5. Quick templates wired into ConditionsView & BalancersView
    const cView = mount(<ConditionsView navKey="section:conditions" />);
    expect(cView.querySelector('[data-quick-conditions-btn]')).not.toBeNull();
    const bView = mount(<BalancersView navKey="section:balancers" />);
    expect(bView.querySelector('[data-quick-balancers-btn]')).not.toBeNull();
  });

  it('Wave 2 parity: localizes OutboundModal desync & OutboundGroupsPanel labels and exposes urltest_active_check_interval', async () => {
    const desyncOb = mount(
      <OutboundModal
        initial={{ id: 'src_d', name: 'Desync', source_type: 'desync' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    const desyncText = desyncOb.textContent ?? '';
    for (const raw of [
      'desync_repeats',
      'desync_split_delay_ms',
      'desync_udp_fake_payload',
      'desync_udp_out_range',
      'desync_udp_keep_socket',
    ]) {
      expect(desyncText).not.toContain(raw);
    }
    expect(desyncText).toContain('Удерживать UDP-сокет');
    expect(desyncText).toContain('Скрыть на дашборде');

    const grpRoot = mount(
      <>
        <OutboundGroupsPanel
          groups={[{ id: 'g1', name: 'EU' }]}
          sources={[]}
          onChanged={() => undefined}
        />
        <ModalHost />
      </>,
    );
    act(() => (grpRoot.querySelector('[data-add-group]') as HTMLButtonElement).click());
    const grpText = grpRoot.querySelector('[data-outbound-group-modal]')?.textContent ?? '';
    for (const raw of ['source_refs', 'primary_refs', 'backup_refs', 'include_servers', 'exclude_servers']) {
      expect(grpText).not.toContain(raw);
    }
    expect(grpText).toContain('Основные источники');
    expect(grpText).toContain('Включить серверы');

    const urltestBal = mount(
      <BalancerModal
        initial={{ id: 'b_ut', name: 'UT', balancer_type: 'urltest', urltest_active_check_interval: '10s' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(
      (urltestBal.querySelector('[data-field="urltest_active_check_interval"]') as HTMLInputElement)?.value,
    ).toBe('10s');

    // QuickCreate outbound preserves user-entered name and maps cs2_udp_desync -> source_type: 'desync'
    act(() => closeAllModals());
    const outRoot = mount(
      <>
        <OutboundsView navKey="section:outbounds" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    const addOutBtn = Array.from(outRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Добавить источник'),
    ) as HTMLButtonElement;
    act(() => addOutBtn.click());
    const cs2Pick = (await waitForSelector(
      outRoot,
      '[data-quick-source-type="cs2_udp_desync"]',
    )) as HTMLButtonElement;
    act(() => cs2Pick.click());
    setInputValue(outRoot.querySelector('[data-quick-create-name]') as HTMLInputElement, 'My CS2 Desync');
    act(() => (outRoot.querySelector('[data-quick-create-confirm]') as HTMLButtonElement).click());
    await flushPromises();
    const outName = (await waitForSelector(outRoot, '[data-field="name"]')) as HTMLInputElement;
    expect(outName.value).toBe('My CS2 Desync');
    const outDlg = outName.closest('[role="dialog"]')!;
    expect((outDlg.querySelector('[data-field="source_type"]') as HTMLSelectElement).value).toBe('desync');
  });

  it('Wave 11: StudioDeckHeader all-reset filter row, SectionsView toolbar/anticheat/ticket/tracer, Outbounds groups switch & Balancers pool filter', async () => {
    const saveSecSpy = vi.spyOn(endpoints.sections, 'save').mockResolvedValue({ ok: true });
    const traceSpy = vi.spyOn(endpoints.diagnostics, 'routeExplain').mockResolvedValue({
      ok: true,
      section: 'Main',
      action: 'proxy',
    });
    const ticketSpy = vi.spyOn(endpoints.diagnostics, 'ticketExport').mockResolvedValue({
      ok: true,
      ticket: 'tachyon://ticket/demo',
      counts: { subscriptions: 1, nodes: 2, trs_lists: 3 },
    });

    const secRoot = mount(
      <>
        <SectionsView navKey="section:sections" />
        <ModalHost />
        <ToastHost />
      </>,
    );
    expect(secRoot.querySelector('[data-sections-wizard-btn]')).not.toBeNull();
    const filterBtn = secRoot.querySelector('.tachyon-studio-filter-trigger') as HTMLButtonElement;
    expect(filterBtn.textContent).toContain('Все секции');
    act(() => filterBtn.click());
    expect(secRoot.querySelector('.tachyon-studio-filter-menu')?.textContent).toContain('Все секции');
    expect(secRoot.querySelector('.tachyon-studio-filter-menu')?.textContent).toContain('Десинхронизация пакетов');

    act(() => (secRoot.querySelector('[data-anticheat-toggle]') as HTMLButtonElement).click());
    await flushPromises();
    expect(saveSecSpy).toHaveBeenCalledWith(expect.objectContaining({ id: 'sec_anticheat_bypass', action: 'bypass' }));

    act(() => (secRoot.querySelector('[data-transfer-ticket-btn]') as HTMLButtonElement).click());
    await flushPromises();
    expect(ticketSpy).toHaveBeenCalledTimes(1);
    closeAllModals();

    const tracerInput = secRoot.querySelector('[data-section-route-tracer] input') as HTMLInputElement;
    setInputValue(tracerInput, 'youtube.com');
    act(() => (secRoot.querySelector('[data-section-route-tracer] button') as HTMLButtonElement).click());
    await flushPromises();
    expect(traceSpy).toHaveBeenCalledWith({ target: 'youtube.com' });
    expect(secRoot.querySelector('[data-section-route-tracer]')?.textContent).toContain('Main');

    const balRoot = mount(<BalancersView navKey="section:balancers" />);
    act(() => (balRoot.querySelector('.tachyon-studio-filter-trigger') as HTMLButtonElement).click());
    expect(balRoot.querySelector('.tachyon-studio-filter-menu')?.textContent).toContain('Пул / Балансировка');

    const condRoot = mount(<ConditionsView navKey="section:conditions" />);
    act(() => (condRoot.querySelector('.tachyon-studio-filter-trigger') as HTMLButtonElement).click());
    expect(condRoot.querySelector('.tachyon-studio-filter-menu')?.textContent).toContain('Привязанные к секциям');
  });

  it('Wave T14: SectionModal DNS DoH save, empty validation error, and #904 mode_overrides dropdown roundtrip', async () => {
    vi.spyOn(endpoints.routingProfiles, 'list').mockResolvedValue({
      ok: true,
      profiles: [
        { id: 'backup', name: 'Резерв' },
        { id: 'whitelist', name: 'Белые списки' },
      ],
    });
    const saveSpy = vi.spyOn(endpoints.sections, 'save').mockResolvedValue({ ok: true });

    // 1. Empty dns_servers with dns_use_wan=false shows validation error
    const emptyDnsRoot = mount(
      <SectionModal
        initial={{
          id: 'sec_dns_empty',
          label: 'Empty DNS',
          action: 'dns',
          dns_type: 'doh',
          dns_use_wan: false,
          dns_servers: [],
        }}
        allSections={[]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    const saveEmptyBtn = Array.from(emptyDnsRoot.querySelectorAll('button.btn-primary')).pop() as HTMLButtonElement;
    await act(async () => saveEmptyBtn.click());
    await flushPromises();
    expect(emptyDnsRoot.querySelector('[role="alert"]')?.textContent).toContain(
      'Добавьте хотя бы один DNS-сервер',
    );
    expect(saveSpy).not.toHaveBeenCalled();

    // 2. DNS section with DoH + https://1.1.1.1/dns-query + disable_fakeip: true saves cleanly
    const dohRoot = mount(
      <SectionModal
        initial={{
          id: 'sec_dns_doh',
          label: 'DoH Section',
          action: 'dns',
          dns_type: 'doh',
          dns_use_wan: false,
          dns_servers: ['https://1.1.1.1/dns-query'],
          disable_fakeip: true,
        }}
        allSections={[]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    const saveDohBtn = Array.from(dohRoot.querySelectorAll('button.btn-primary')).pop() as HTMLButtonElement;
    await act(async () => saveDohBtn.click());
    await flushPromises();
    expect(saveSpy).toHaveBeenCalledTimes(1);
    const dohPayload = saveSpy.mock.calls[0][0] as Record<string, unknown>;
    expect(dohPayload.dns_servers).toEqual(['https://1.1.1.1/dns-query']);
    expect(dohPayload.disable_fakeip).toBe(true);
    expect('dns_server' in dohPayload).toBe(false);

    // 3. #904: changing Белые списки dropdown serializes exact Rust SectionModeOverride and restores on reopen
    saveSpy.mockClear();
    const ovRoot = mount(
      <SectionModal
        initial={{ id: 'sec_ov', label: 'Main Proxy', action: 'proxy' }}
        allSections={[{ id: 'sec_fb', label: 'Fallback', action: 'proxy' }]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    const condTab = Array.from(ovRoot.querySelectorAll('[role="tab"]')).find((b) =>
      b.textContent?.includes('Условия'),
    ) as HTMLButtonElement;
    act(() => condTab.click());
    const wlSelect = ovRoot.querySelector('[data-mode-override-row="whitelist"] select') as HTMLSelectElement;
    expect(wlSelect).not.toBeNull();
    act(() => {
      wlSelect.value = 'disable';
      wlSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    const saveOvBtn = Array.from(ovRoot.querySelectorAll('button.btn-primary')).pop() as HTMLButtonElement;
    await act(async () => saveOvBtn.click());
    await flushPromises();
    expect(saveSpy).toHaveBeenCalledTimes(1);
    const ovPayload = saveSpy.mock.calls[0][0] as Record<string, unknown>;
    expect(ovPayload.mode_overrides).toEqual([
      {
        mode: 'whitelist',
        behavior: 'disable',
        target_section_id: '',
        target_outbound: '',
        replace_conditions: false,
        domains: [],
        condition_refs: [],
      },
    ]);

    // Re-open with saved override and verify selection restores
    const reopenRoot = mount(
      <SectionModal
        initial={{
          id: 'sec_ov',
          label: 'Main Proxy',
          action: 'proxy',
          mode_overrides: ovPayload.mode_overrides,
        }}
        allSections={[{ id: 'sec_fb', label: 'Fallback', action: 'proxy' }]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    const condTab2 = Array.from(reopenRoot.querySelectorAll('[role="tab"]')).find((b) =>
      b.textContent?.includes('Условия'),
    ) as HTMLButtonElement;
    act(() => condTab2.click());
    const wlSelect2 = reopenRoot.querySelector('[data-mode-override-row="whitelist"] select') as HTMLSelectElement;
    expect(wlSelect2.value).toBe('disable');

    // 4. OutboundModal & BalancerModal populate choices from Rust outbound_sources / outbound_groups keys
    appStore.setState({
      store: {
        sections: [{ id: 'sec_main', label: 'Main', action: 'proxy' }],
        outbound_sources: [
          { id: 'src_self', name: 'Clouds', source_type: 'subscription' },
          { id: 'src_other', name: 'SoftPortal', source_type: 'subscription' },
          { id: 'src_vless', name: 'DirectNode', source_type: 'vless' },
        ],
        outbound_groups: [{ id: 'grp_eu', name: 'EU Pool' }],
        conditions: [],
        balancers: [],
      },
    });
    const subRoot = mount(
      <OutboundModal
        initial={{ id: 'src_self', name: 'Clouds', source_type: 'subscription' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    act(() => (subRoot.querySelector('[data-outbound-tab="advanced"]') as HTMLButtonElement).click());
    const mergedTrigger = subRoot.querySelector('[data-field="merged_subscription_ids"] button') as HTMLButtonElement;
    expect(mergedTrigger).not.toBeNull();
    act(() => mergedTrigger.click());
    expect(subRoot.textContent).toContain('SoftPortal');
    expect(subRoot.textContent).not.toContain('DirectNode');

    const balPoolRoot = mount(
      <BalancerModal
        initial={{ id: 'bal_pool', name: 'PoolBal', balancer_type: 'urltest' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    const poolTrigger = balPoolRoot.querySelector('[data-field="balancer_pool"] button') as HTMLButtonElement;
    expect(poolTrigger).not.toBeNull();
    act(() => poolTrigger.click());
    expect(balPoolRoot.textContent).toContain('SoftPortal');
    expect(balPoolRoot.textContent).toContain('EU Pool');
  });

  it('v2.0.5-beta.8 parity: covers all 11 Routes modal fixes', async () => {
    const {
      READY_NETWORK_INTERFACE_PRESETS,
      BUILT_IN_TRS_PRESETS,
      BUILT_IN_LST_PRESETS,
    } = await import('./types');
    expect(Object.keys(READY_NETWORK_INTERFACE_PRESETS)).toContain('awg0');
    expect(Object.keys(BUILT_IN_TRS_PRESETS).length).toBe(13);
    expect(Object.keys(BUILT_IN_LST_PRESETS).length).toBe(11);

    // QuickCreateModal: no bogus numeric balancer_pool, tailscale defaults, URI auto-detect
    const stickyTpl = BALANCER_QUICK_TEMPLATES.find((t) => t.id === 'sticky');
    expect(stickyTpl?.draft.balancer_pool).toEqual([]);

    // DesyncFields: gt3 shows UDP fields + desync_domains_panel
    const gt3Root = mount(
      <OutboundModal
        initial={{ id: 'src_gt3', name: 'GT3', source_type: 'desync', desync_preset: 'gt3' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(gt3Root.textContent).toContain('Повторы UDP-пакета');
    expect(gt3Root.textContent).toContain('TTL подставного UDP-пакета');
    expect(gt3Root.querySelector('[data-desync-domains-panel]')).not.toBeNull();

    // SectionModal: fail_policy_check_direct gated on direct, geoip_mode defaults, AND conflict warning, hosts controls
    const secBlock = mount(
      <SectionModal
        initial={{ id: 'sec_blk', label: 'BlockSec', action: 'block', fail_policy: 'block' }}
        allSections={[]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(secBlock.textContent).not.toContain('Проверять прямое соединение WAN');
    expect((secBlock.querySelector('[data-field="dns_hosts"]') as HTMLElement | null)).toBeNull();

    const secAndWarn = mount(
      <SectionModal
        initial={{
          id: 'sec_warn',
          label: 'WarnSec',
          action: 'proxy',
          condition_operator: 'and',
          source_ip_cidr: ['192.168.1.50/32'],
          domains: ['youtube.com'],
        }}
        allSections={[]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(secAndWarn.querySelector('[data-dashboard-server-filter]')).not.toBeNull();
    const condTabBtn = Array.from(secAndWarn.querySelectorAll('[role="tab"]'))[1] as HTMLButtonElement;
    act(() => condTabBtn.click());
    expect(secAndWarn.querySelector('[data-section-logic-warning]')).not.toBeNull();

    const secHosts = mount(
      <SectionModal
        initial={{
          id: 'sec_hosts',
          label: 'HostsSec',
          action: 'hosts',
          dns_hosts: '# comment\n1.2.3.4 b.com\n1.2.3.4 a.com',
          hosts_list_urls: ['https://example.com/hosts.txt'],
          hosts_list_disabled: [],
        }}
        allSections={[]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(secHosts.textContent).toContain('Записей: 2');
    expect(secHosts.querySelector('[data-field="hosts_list_urls"] input[type="checkbox"]')).not.toBeNull();

    // ConditionModal: no 'composite' option, _target_sections present
    const condModal = mount(
      <ConditionModal
        initial={{ id: 'c_p', name: 'CondP', condition_type: 'atomic' }}
        allConditions={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    const cTypeOpts = Array.from(condModal.querySelectorAll('select option')).map((o) => (o as HTMLOptionElement).value);
    expect(cTypeOpts).toEqual(['atomic', 'all', 'any', 'not']);
    expect(condModal.querySelector('[data-field="_target_sections"]')).not.toBeNull();

    // BalancerModal: sticky_hash multi-select for round_robin, priority hides check_interval
    const balRr = mount(
      <BalancerModal
        initial={{ id: 'b_rr', name: 'RR', balancer_type: 'urltest', mode: 'round_robin', sticky_hash: 'source_ip,domain' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(balRr.querySelector('[data-field="sticky_hash"]')).not.toBeNull();
    expect(balRr.querySelector('[data-field="check_interval"]')).not.toBeNull();

    const balPrioGated = mount(
      <BalancerModal
        initial={{ id: 'b_pr', name: 'PR', balancer_type: 'priority', switch_to_faster_same_priority: false }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(balPrioGated.querySelector('[data-field="check_interval"]')).toBeNull();
    expect(balPrioGated.querySelector('[data-field="fastest_check_interval"]')).toBeNull();
    expect(balPrioGated.querySelector('[data-field="tolerance"]')).toBeNull();

    // studioHelpers: matchGroupNodes honors exclude_protocols and filter_mode=disabled
    const helpers = await import('./studioHelpers');
    const sampleSrcs = [
      {
        id: 's1',
        cached_nodes: [
          { tag: 'nl-vless', protocol: 'vless', country: 'NL' },
          { tag: 'de-ss', protocol: 'shadowsocks', country: 'DE' },
        ],
      },
    ];
    expect(
      helpers.matchGroupNodes({ filter_mode: 'exclude', exclude_protocols: ['shadowsocks'] }, sampleSrcs).map((n) => n.tag),
    ).toEqual(['nl-vless']);
    expect(
      helpers.matchGroupNodes({ filter_mode: 'disabled', exclude_protocols: ['shadowsocks'] }, sampleSrcs).map((n) => n.tag),
    ).toEqual(['nl-vless', 'de-ss']);
    expect(
      helpers
        .matchGroupNodes(
          {
            filter_mode: '',
            include_regex: ['^de'],
          },
          sampleSrcs,
        )
        .map((n) => n.tag),
    ).toEqual(['de-ss']);
    expect(
      helpers
        .matchGroupNodes(
          {
            exclude_regex: ['nl'],
            include_countries: ['DE'],
          },
          sampleSrcs,
        )
        .map((n) => n.tag),
    ).toEqual(['de-ss']);
    expect(
      helpers.summarizeOutboundGroup(
        { include_regex: ['^de'], exclude_regex: ['slow'], include_countries: ['DE'] },
        sampleSrcs,
      ),
    ).toEqual(expect.arrayContaining([expect.stringContaining('^de'), expect.stringContaining('slow'), expect.stringContaining('DE')]));
  });

  it('SectionModal parity: removes awg_manual, gates tabs/fields per action, supports live Desync profile selection and clean action switching', async () => {
    const saveSpy = vi.spyOn(endpoints.sections, 'save').mockResolvedValue({ ok: true });
    const allSections = [
      { id: 'sec_tunnel', label: 'TunnelProxy', action: 'proxy' },
      { id: 'sec_blk', label: 'BlockSec', action: 'block' },
      { id: 'sec_dns', label: 'DnsSec', action: 'dns' },
      { id: 'sec_desync_other', label: 'DesyncOther', action: 'connection', connection_type: 'desync' },
    ];
    const sources = [
      { id: 'src_sub', name: 'SubSource', source_type: 'subscription' },
      { id: 'src_awg', name: 'AwgSource', source_type: 'awg' },
      { id: 'src_desync', name: 'DesyncProfile1', source_type: 'desync' },
    ];

    // 1. Live router schema: action='connection', connection_type='desync' is treated as Desync
    const desyncRoot = mount(
      <SectionModal
        initial={{
          id: 'sec_desync_live',
          label: 'LiveDesync',
          action: 'connection',
          connection_type: 'desync',
          outbound_source_refs: ['src_desync'],
          nfqws2_opt: '--dpi-desync=fake',
          description: 'My desc',
        }}
        allSections={allSections}
        conditions={[]}
        sources={sources}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(Array.from(desyncRoot.querySelectorAll('[role="tab"]')).map((b) => b.textContent?.trim())).toEqual([
      'Настройки',
      'Условия',
    ]);
    expect(desyncRoot.querySelector('[data-field="nfqws2_opt"]')).not.toBeNull();
    expect(desyncRoot.querySelector('[data-field="description"]')).not.toBeNull();
    expect(desyncRoot.querySelector('[data-field="bind_interface"]')).toBeNull();
    expect(desyncRoot.querySelector('[data-field="mixed_proxy_enabled"]')).toBeNull();
    expect(desyncRoot.querySelector('[data-field="fail_policy"]')).toBeNull();
    expect(desyncRoot.querySelector('[data-field="packet_encoding"]')).toBeNull();

    const desyncProfileSel = desyncRoot.querySelector('[data-field="desync_profile"] select') as HTMLSelectElement | null;
    expect(desyncProfileSel).not.toBeNull();
    const profOpts = Array.from(desyncProfileSel!.options).map((o) => o.value);
    expect(profOpts).toEqual(['', 'src_desync']);
    expect(desyncProfileSel!.value).toBe('src_desync');

    // Switch to inline '' -> sets outbound_source_refs=[], action='desync', connection_type='desync'
    act(() => {
      desyncProfileSel!.value = '';
      desyncProfileSel!.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await act(async () => (desyncRoot.querySelector('button.btn-primary') as HTMLButtonElement).click());
    await flushPromises();
    expect(saveSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        action: 'desync',
        connection_type: 'desync',
        outbound_source_refs: [],
      }),
    );

    // Select DesyncProfile1 -> sets outbound_source_refs=['src_desync'], action='connection', connection_type='desync'
    act(() => {
      desyncProfileSel!.value = 'src_desync';
      desyncProfileSel!.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await act(async () => (desyncRoot.querySelector('button.btn-primary') as HTMLButtonElement).click());
    await flushPromises();
    expect(saveSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        action: 'connection',
        connection_type: 'desync',
        outbound_source_refs: ['src_desync'],
      }),
    );

    // Conditions tab on desync hides server_domain_rules and routed_dns_enabled
    const desyncCondTab = Array.from(desyncRoot.querySelectorAll('[role="tab"]'))[1] as HTMLButtonElement;
    act(() => desyncCondTab.click());
    expect(desyncRoot.querySelector('[data-field="server_domain_rules"]')).toBeNull();
    expect(desyncRoot.querySelector('[data-field="routed_dns_enabled"]')).toBeNull();

    // 2. Proxy section: on servers tab, auto-resets to settings when switching action to desync, filters detour & sources
    const proxyRoot = mount(
      <SectionModal
        initial={{
          id: 'sec_p',
          label: 'Proxy',
          action: 'proxy',
          outbound_source_refs: ['src_sub'],
          balancer_refs: ['bal_fast'],
          outbound_group_refs: ['grp_eu'],
          mixed_proxy_enabled: true,
        }}
        allSections={allSections}
        conditions={[]}
        sources={sources}
        balancers={[{ id: 'bal_fast', name: 'FastBal' }]}
        groups={[{ id: 'grp_eu', name: 'EUGroups' }]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(proxyRoot.querySelector('[data-field="bind_interface"]')).not.toBeNull();
    expect(proxyRoot.querySelector('[data-field="mixed_proxy_port"]')).not.toBeNull();
    expect(proxyRoot.querySelector('[data-field="nfqws2_opt"]')).toBeNull();
    const actionOpts = Array.from(
      (proxyRoot.querySelectorAll('select')[0] as HTMLSelectElement).options,
    ).map((o) => o.value);
    expect(actionOpts).not.toContain('awg');
    expect(actionOpts).not.toContain('warp');

    // Servers tab excludes desync source and filters detour sections
    const srvTab = Array.from(proxyRoot.querySelectorAll('[role="tab"]'))[2] as HTMLButtonElement;
    act(() => srvTab.click());
    expect(srvTab.getAttribute('aria-selected')).toBe('true');
    const srcBtns = proxyRoot.querySelectorAll('[data-field="outbound_source_refs"] button');
    const srcDropBtn = srcBtns[srcBtns.length - 1] as HTMLButtonElement;
    act(() => srcDropBtn.click());
    expect(proxyRoot.querySelector('[data-field="outbound_source_refs"]')?.textContent).toContain('SubSource');
    expect(proxyRoot.querySelector('[data-field="outbound_source_refs"]')?.textContent).not.toContain('DesyncProfile1');

    const detourChk = proxyRoot.querySelector('[data-field="outbound_detour_enabled"] input[type="checkbox"]') as HTMLInputElement;
    act(() => {
      detourChk.checked = true;
      detourChk.dispatchEvent(new Event('change', { bubbles: true }));
    });
    const detourSel = proxyRoot.querySelector('[data-field="outbound_detour_section"] select') as HTMLSelectElement;
    const detourOpts = Array.from(detourSel.options).map((o) => o.value);
    expect(detourOpts).toContain('sec_tunnel');
    expect(detourOpts).not.toContain('sec_blk');
    expect(detourOpts).not.toContain('sec_dns');
    expect(detourOpts).toContain('sec_desync_other');

    // Switch action back on settings -> wait: test auto-reset when action changes externally or via settings
    act(() => (Array.from(proxyRoot.querySelectorAll('[role="tab"]'))[0] as HTMLButtonElement).click());
    const actSel = proxyRoot.querySelectorAll('select')[0] as HTMLSelectElement;
    act(() => {
      actSel.value = 'desync';
      actSel.dispatchEvent(new Event('change', { bubbles: true }));
    });
    expect(Array.from(proxyRoot.querySelectorAll('[role="tab"]')).map((b) => b.textContent?.trim())).toEqual([
      'Настройки',
      'Условия',
    ]);
    await act(async () => (proxyRoot.querySelector('button.btn-primary') as HTMLButtonElement).click());
    await flushPromises();
    expect(saveSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        connection_type: 'desync',
        outbound_source_refs: [],
        balancer_refs: [],
        outbound_group_refs: [],
      }),
    );

    // 3. DNS & Block conditions gating
    const dnsRoot = mount(
      <SectionModal
        initial={{ id: 'sec_d', label: 'DNS', action: 'dns' }}
        allSections={allSections}
        conditions={[]}
        sources={sources}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(dnsRoot.querySelector('[data-field="ipv6_support"]')).toBeNull();
    act(() => (Array.from(dnsRoot.querySelectorAll('[role="tab"]'))[1] as HTMLButtonElement).click());
    expect(dnsRoot.querySelector('[data-field="domains"]')).not.toBeNull();
    expect(dnsRoot.querySelector('[data-field="rule_set_urls"]')).not.toBeNull();
    expect(dnsRoot.querySelector('[data-field="domain_ip_lists"]')).not.toBeNull();
    expect(dnsRoot.querySelector('[data-field="source_ip_cidr"]')).not.toBeNull();
    expect(dnsRoot.querySelector('[data-field="fully_routed_ips"]')).not.toBeNull();
    expect(dnsRoot.querySelector('[data-field="geoip_codes"]')).toBeNull();
    expect(dnsRoot.querySelector('[data-field="user_subnets"]')).toBeNull();
    expect(dnsRoot.querySelector('[data-field="ports"]')).toBeNull();
    expect(dnsRoot.querySelector('[data-field="mode_overrides"]')).toBeNull();

    const blkRoot = mount(
      <SectionModal
        initial={{ id: 'sec_b', label: 'Block', action: 'block' }}
        allSections={allSections}
        conditions={[]}
        sources={sources}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(blkRoot.querySelector('[data-field="ipv6_support"]')).toBeNull();
    act(() => (Array.from(blkRoot.querySelectorAll('[role="tab"]'))[1] as HTMLButtonElement).click());
    expect(blkRoot.querySelector('[data-field="geoip_codes"]')).toBeNull();
  });

  it('OutboundModal parity: hides advanced tab & _target_groups, fixes benchmark payload & gating, filters sections, and gates per-protocol fields', async () => {
    const benchSpy = vi.spyOn(endpoints.sources, 'benchmark').mockResolvedValue({ ok: true, results: [] });
    const warpSpy = vi.spyOn(endpoints.sources, 'warpRegister').mockResolvedValue({
      ok: true,
      private_key: 'wg-priv-1',
      peer_public_key: 'wg-pub-1',
      local_address: '172.16.0.2/32',
      server: '162.159.192.1',
      server_port: 2408,
      awg_jc: 5,
    });
    appStore.setState({
      store: {
        sections: [
          { id: 'sec_tun', label: 'TunnelEnabled', action: 'proxy', enabled: true },
          { id: 'sec_tun_off', label: 'TunnelDisabled', action: 'proxy', enabled: false },
          { id: 'sec_desync', label: 'DesyncSec', action: 'connection', connection_type: 'desync', enabled: true },
          { id: 'sec_blk', label: 'BlockSec', action: 'block', enabled: true },
        ],
        outbound_groups: [{ id: 'grp_1', name: 'Grp1' }],
      },
    });

    // 1. Subscription: Tab 2 title includes subscription, benchmark uses { id }, sectionOpts excludes disabled/non-tunnel
    const subRoot = mount(
      <OutboundModal
        initial={{
          id: 'src_sub_p',
          name: 'SubP',
          source_type: 'subscription',
          download_via_proxy_enabled: true,
        }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    const advTab = subRoot.querySelector('[data-outbound-tab="advanced"]') as HTMLButtonElement;
    expect(advTab.textContent).toContain('параметры подписки');
    act(() => advTab.click());
    const dlSel = subRoot.querySelector('[data-field="download_via_proxy_section"] select') as HTMLSelectElement;
    const dlVals = Array.from(dlSel.options).map((o) => o.value);
    expect(dlVals).toContain('sec_tun');
    expect(dlVals).not.toContain('sec_tun_off');
    expect(dlVals).not.toContain('sec_desync');
    expect(dlVals).not.toContain('sec_blk');
    const benchBtn = subRoot.querySelector('[data-outbound-benchmark-btn]') as HTMLButtonElement;
    expect(benchBtn).not.toBeNull();
    act(() => benchBtn.click());
    await flushPromises();
    expect(benchSpy).toHaveBeenCalledWith({ id: 'src_sub_p' });

    // Switching to desync while on advanced auto-resets to general and hides advanced tab & _target_groups
    act(() => (subRoot.querySelector('[data-outbound-tab="general"]') as HTMLButtonElement).click());
    act(() => advTab.click());
    act(() => (subRoot.querySelector('[data-outbound-tab="general"]') as HTMLButtonElement).click());
    const typeSelect = subRoot.querySelector('select[data-field="source_type"]') as HTMLSelectElement;
    act(() => {
      typeSelect.value = 'desync';
      typeSelect.dispatchEvent(new Event('change', { bubbles: true }));
    });
    expect(subRoot.querySelector('[data-outbound-tab="advanced"]')).toBeNull();
    expect(subRoot.querySelector('[data-field="_target_groups"]')).toBeNull();
    act(() => (subRoot.querySelector('[data-field="_target_sections"] button') as HTMLButtonElement).click());
    const secText = subRoot.querySelector('[data-field="_target_sections"]')?.textContent ?? '';
    expect(secText).toContain('DesyncSec');
    expect(secText).not.toContain('TunnelEnabled');

    // 2. AWG vs WireGuard: Generate WARP only on awg, AWG 3.1 fields gated on 3.1
    const wgRoot = mount(
      <OutboundModal
        initial={{ id: 'src_wg', name: 'WG', source_type: 'wireguard' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(wgRoot.textContent).not.toContain('Сгенерировать WARP');
    expect(wgRoot.querySelector('[data-outbound-tab="advanced"]')?.textContent).toBe('Дополнительные настройки');
    act(() => (wgRoot.querySelector('[data-outbound-tab="advanced"]') as HTMLButtonElement).click());
    expect(wgRoot.querySelector('[data-outbound-benchmark-btn]')).toBeNull();

    const awgRoot = mount(
      <OutboundModal
        initial={{ id: 'src_awg2', name: 'AWG2', source_type: 'awg', awg_version: '2.0' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(awgRoot.querySelector('[data-field="awg_random_trailers"]')).toBeNull();
    expect(awgRoot.querySelector('[data-field="awg_s3"]')).toBeNull();
    const genWarpBtn = Array.from(awgRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Сгенерировать WARP'),
    ) as HTMLButtonElement;
    expect(genWarpBtn).toBeTruthy();
    act(() => genWarpBtn.click());
    await flushPromises();
    expect(warpSpy).toHaveBeenCalledTimes(1);
    expect((awgRoot.querySelector('[data-field="wg_private_key"]') as HTMLInputElement).value).toBe('wg-priv-1');
    expect((awgRoot.querySelector('[data-field="wg_peer_public_key"]') as HTMLInputElement).value).toBe('wg-pub-1');
    expect((awgRoot.querySelector('[data-field="wg_local_address"]') as HTMLInputElement).value).toBe('172.16.0.2/32');

    // 3. Direct protocols, WDTT, MTProto, WARP Auto
    const vlessRoot = mount(
      <OutboundModal
        initial={{ id: 'src_vl', name: 'VL', source_type: 'vless', transport: 'tcp' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(vlessRoot.textContent).toContain('UUID');
    expect(vlessRoot.textContent).not.toContain('UUID / Пароль');
    expect(vlessRoot.querySelector('[data-field="transport_path"]')).toBeNull();
    expect(vlessRoot.querySelector('[data-field="transport_host"]')).toBeNull();

    const snellRoot = mount(
      <OutboundModal
        initial={{ id: 'src_sn', name: 'SN', source_type: 'snell', snell_obfs: '' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(snellRoot.querySelector('[data-field="snell_obfs_host"]')).toBeNull();

    const stlsRoot = mount(
      <OutboundModal
        initial={{ id: 'src_st', name: 'ST', source_type: 'shadowtls' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    const stlsOpts = Array.from(
      (stlsRoot.querySelector('[data-field="shadowtls_version"] select') as HTMLSelectElement).options,
    ).map((o) => o.value);
    expect(stlsOpts).toEqual(['3', '2']);

    const wdttRoot = mount(
      <OutboundModal
        initial={{ id: 'src_wd', name: 'WD', source_type: 'wdtt' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(wdttRoot.querySelector('[data-field="csqtt_server"]')).toBeNull();
    expect(wdttRoot.querySelector('[data-field="csqtt_server_port"]')).toBeNull();
    expect(wdttRoot.querySelector('[data-field="csqtt_password"]')).toBeNull();
    expect(wdttRoot.querySelector('[data-field="csqtt_mode"]')).toBeNull();

    const mtRoot = mount(
      <OutboundModal
        initial={{ id: 'src_mt', name: 'MT', source_type: 'mtproto', mtproto_telegram_ws: false }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    expect(mtRoot.querySelector('[data-field="password"]')).not.toBeNull();
    expect(mtRoot.querySelector('[data-field="mtproto_transport"]')).not.toBeNull();
    expect(mtRoot.querySelector('[data-field="mtproto_ws_path"]')).toBeNull();

    const warpAutoRoot = mount(
      <OutboundModal
        initial={{ id: 'src_wa', name: 'WA', source_type: 'warp_auto', warp_auto_protocol: 'masque' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    act(() => (warpAutoRoot.querySelector('[data-outbound-tab="advanced"]') as HTMLButtonElement).click());
    expect(warpAutoRoot.querySelector('[data-warp-auto-awg-overrides]')).toBeNull();
  });

  it('BalancerModal & OutboundGroupsPanel parity: filters desync/non-tunnel targets, gates URLs, and adds missing exclude/prefix filters', () => {
    appStore.setState({
      store: {
        sections: [
          { id: 'sec_tun', label: 'TunnelSec', action: 'proxy' },
          { id: 'sec_des', label: 'DesyncSec', action: 'connection', connection_type: 'desync' },
          { id: 'sec_blk', label: 'BlockSec', action: 'block' },
        ],
        outbound_sources: [
          { id: 'src_sub', name: 'SubSrc', source_type: 'subscription' },
          { id: 'src_des', name: 'DesyncSrc', source_type: 'desync' },
        ],
        outbound_groups: [{ id: 'g1', name: 'G1' }],
      },
    });
    const balRoot = mount(
      <BalancerModal
        initial={{ id: 'b_mix', name: 'MixBal', balancer_type: 'urltest', filter_mode: 'mixed' }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    act(() => (balRoot.querySelector('[data-field="_target_sections"] button') as HTMLButtonElement).click());
    const balSecTxt = balRoot.querySelector('[data-field="_target_sections"]')?.textContent ?? '';
    expect(balSecTxt).toContain('TunnelSec');
    expect(balSecTxt).not.toContain('DesyncSec');
    expect(balSecTxt).not.toContain('BlockSec');
    act(() => (balRoot.querySelector('[data-field="balancer_pool"] button') as HTMLButtonElement).click());
    const balPoolTxt = balRoot.querySelector('[data-field="balancer_pool"]')?.textContent ?? '';
    expect(balPoolTxt).toContain('SubSrc');
    expect(balPoolTxt).not.toContain('DesyncSrc');
    for (const f of ['exclude_protocols', 'exclude_transports', 'exclude_security_types', 'exclude_ports', 'include_prefixes', 'exclude_prefixes']) {
      expect(balRoot.querySelector(`[data-field="${f}"]`)).not.toBeNull();
    }

    const grpRoot = mount(
      <>
        <OutboundGroupsPanel
          groups={[{ id: 'g1', name: 'G1' }]}
          sources={[
            { id: 'src_sub', name: 'SubSrc', source_type: 'subscription' },
            { id: 'src_des', name: 'DesyncSrc', source_type: 'desync' },
          ]}
          sections={[
            { id: 'sec_tun', label: 'TunnelSec', action: 'proxy' },
            { id: 'sec_des', label: 'DesyncSec', action: 'desync' },
          ]}
          onChanged={() => undefined}
        />
        <ModalHost />
      </>,
    );
    act(() => (grpRoot.querySelector('[data-add-group]') as HTMLButtonElement).click());
    act(() => (grpRoot.querySelector('[data-field="_target_sections"] button') as HTMLButtonElement).click());
    const grpSecTxt = grpRoot.querySelector('[data-field="_target_sections"]')?.textContent ?? '';
    expect(grpSecTxt).toContain('TunnelSec');
    expect(grpSecTxt).not.toContain('DesyncSec');
    act(() => (grpRoot.querySelector('[data-field="source_refs"] button') as HTMLButtonElement).click());
    const grpSrcTxt = grpRoot.querySelector('[data-field="source_refs"]')?.textContent ?? '';
    expect(grpSrcTxt).toContain('SubSrc');
    expect(grpSrcTxt).not.toContain('DesyncSrc');
  });

  it('Views parity: DnD and up/down reordering across Outbounds/Conditions/Balancers, OutboundsView benchmark gating & refresh-all busy state, Telegram connect button', async () => {
    let resolveRefresh!: (v: Record<string, unknown>) => void;
    const refreshSpy = vi.spyOn(endpoints.sources, 'refresh').mockImplementation(
      () => new Promise((res) => { resolveRefresh = res; }),
    );
    appStore.setState({
      activeNav: 'section:sections',
      store: {
        sections: [{ id: 's1', label: 'S1', enabled: true, action: 'proxy' }],
        outbound_sources: [
          { id: 'src_1', name: 'Sub1', enabled: true, source_type: 'subscription' },
          { id: 'src_2', name: 'Desync2', enabled: true, source_type: 'desync' },
        ],
        conditions: [
          { id: 'c_1', name: 'Cond1', enabled: true },
          { id: 'c_2', name: 'Cond2', enabled: true },
        ],
        balancers: [
          { id: 'b_1', name: 'Bal1', enabled: true, balancer_type: 'urltest' },
          { id: 'b_2', name: 'Bal2', enabled: true, balancer_type: 'priority' },
        ],
      },
    });

    // 1. OutboundsView: benchmark only on subscription/proxy_links, refresh-all busy='__all__', move down + Telegram button
    const outRoot = mount(<OutboundsView navKey="section:outbounds" />);
    await flushPromises();
    expect(outRoot.querySelector('[data-benchmark-source="src_1"]')).not.toBeNull();
    expect(outRoot.querySelector('[data-benchmark-source="src_2"]')).toBeNull();
    expect(outRoot.querySelector('[data-move-down="src_1"]')).not.toBeNull();
    expect((outRoot.querySelector('[data-source-card="src_1"]') as HTMLElement).draggable).toBe(true);

    const refreshAllBtn = Array.from(outRoot.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Обновить все подписки'),
    ) as HTMLButtonElement;
    act(() => refreshAllBtn.click());
    expect(refreshAllBtn.disabled).toBe(true);
    const cardRefreshBtn = outRoot.querySelector('[data-source-card="src_1"] .tachyon-studio-action-btn') as HTMLButtonElement;
    expect(cardRefreshBtn.disabled).toBe(false);
    await act(async () => {
      resolveRefresh({ ok: true });
      await Promise.resolve();
    });
    expect(refreshSpy).toHaveBeenCalledWith({ id: '' });

    act(() => (outRoot.querySelector('[data-move-down="src_1"]') as HTMLButtonElement).click());
    expect((appStore.getState().store?.outbound_sources as Array<{ id: string }>).map((x) => x.id)).toEqual(['src_2', 'src_1']);

    // HTML5 Drag & Drop back src_1 before src_2
    const card1 = outRoot.querySelector('[data-source-card="src_1"]') as HTMLElement;
    const card2 = outRoot.querySelector('[data-source-card="src_2"]') as HTMLElement;
    act(() => {
      card1.dispatchEvent(new Event('dragstart', { bubbles: true }));
      card2.dispatchEvent(new Event('dragover', { bubbles: true, cancelable: true }));
    });
    expect(card2.classList.contains('is-drag-over')).toBe(true);
    act(() => {
      card2.dispatchEvent(new Event('drop', { bubbles: true, cancelable: true }));
    });
    expect((appStore.getState().store?.outbound_sources as Array<{ id: string }>).map((x) => x.id)).toEqual(['src_1', 'src_2']);

    const tgBtnOut = outRoot.querySelector('[data-connect-telegram-btn]') as HTMLButtonElement;
    expect(tgBtnOut).not.toBeNull();
    act(() => tgBtnOut.click());
    expect(appStore.getState().activeNav).toBe('telegram');

    // 2. ConditionsView: up/down & DnD reorder
    const condRoot = mount(<ConditionsView navKey="section:conditions" />);
    await flushPromises();
    expect(condRoot.querySelector('[data-move-down="c_1"]')).not.toBeNull();
    act(() => (condRoot.querySelector('[data-move-down="c_1"]') as HTMLButtonElement).click());
    expect((appStore.getState().store?.conditions as Array<{ id: string }>).map((x) => x.id)).toEqual(['c_2', 'c_1']);

    // 3. BalancersView: up/down & DnD reorder
    const balRoot = mount(<BalancersView navKey="section:balancers" />);
    await flushPromises();
    expect(balRoot.querySelector('[data-move-down="b_1"]')).not.toBeNull();
    act(() => (balRoot.querySelector('[data-move-down="b_1"]') as HTMLButtonElement).click());
    expect((appStore.getState().store?.balancers as Array<{ id: string }>).map((x) => x.id)).toEqual(['b_2', 'b_1']);

    // 4. SectionsView: Telegram connect button
    const secRoot = mount(<SectionsView navKey="section:sections" />);
    await flushPromises();
    expect(secRoot.querySelector('[data-connect-telegram-btn]')).not.toBeNull();
  });

  it('prevents Outbounds card overflow in cards view via wrapping and bounds in routes.css', () => {
    const css = readFileSync(resolve(__dirname, '../../styles/routes.css'), 'utf8');
    const actionsMatch = css.match(/\.tachyon-studio-source-compact__actions\{[^}]+\}/);
    expect(actionsMatch).not.toBeNull();
    expect(actionsMatch?.[0]).not.toContain('flex-wrap:nowrap');
    expect(actionsMatch?.[0]).toContain('flex-wrap:wrap');

    const cardsRightMatch = css.match(
      /\.tachyon-studio-body--cards\s+\.tachyon-studio-source-compact__right\{[^}]+\}/,
    );
    expect(cardsRightMatch).not.toBeNull();
    expect(cardsRightMatch?.[0]).toContain('width:100%');
    expect(cardsRightMatch?.[0]).toContain('max-width:100%');

    const cardHeadMatch = css.match(
      /\.tachyon-studio-body--cards\s+\.tachyon-studio-card--source-compact\s+\.tachyon-studio-card__head\{[^}]+\}/,
    );
    expect(cardHeadMatch).not.toBeNull();
    expect(cardHeadMatch?.[0]).toContain('flex-direction:column');
  });

  it('provides checkbox LAN device pickers for IP and MAC in ConditionModal and SectionModal', async () => {
    const netSpy = vi.spyOn(endpoints.devices, 'networkInterfaces').mockResolvedValue({
      ok: true,
      interfaces: ['br-lan', 'wan'],
      host_hints: {
        'AA:BB:CC:11:22:33': { ipaddrs: ['192.168.1.50'], name: 'workstation', offline: false },
      },
      dhcp_leases: {
        dhcp_leases: [
          { ipaddr: '192.168.1.60', macaddr: 'AA:BB:CC:44:55:66', hostname: 'smart-tv' },
        ],
      },
    });
    const { resetLanDeviceChoicesCache } = await import('../clients/lanDeviceChoices');
    resetLanDeviceChoicesCache();
    const saveCondSpy = vi.spyOn(endpoints.conditions, 'save').mockResolvedValue({ ok: true });

    const condRoot = mount(
      <ConditionModal initial={null} allConditions={[]} onClose={() => undefined} onSaved={() => undefined} />,
    );
    await flushPromises();
    const netTab = Array.from(condRoot.querySelectorAll('[role="tab"]')).find((el) =>
      /устройства|devices/i.test(el.textContent || ''),
    ) as HTMLButtonElement;
    act(() => netTab.click());
    await flushPromises();

    // client_ips checkbox selection by IP
    const clientIpField = condRoot.querySelector('[data-field="client_ips"]') as HTMLElement;
    act(() => (clientIpField.querySelector('.tachyon-ms__trigger') as HTMLButtonElement).click());
    await flushPromises();
    const ipCheck = clientIpField.querySelector('input[type="checkbox"]') as HTMLInputElement;
    expect(ipCheck).not.toBeNull();
    expect(clientIpField.textContent).toContain('192.168.1.50');
    act(() => ipCheck.click());
    await flushPromises();

    // source_macs checkbox selection by MAC
    const macField = condRoot.querySelector('[data-field="source_macs"]') as HTMLElement;
    act(() => (macField.querySelector('.tachyon-ms__trigger') as HTMLButtonElement).click());
    await flushPromises();
    const macCheck = macField.querySelector('input[type="checkbox"]') as HTMLInputElement;
    expect(macCheck).not.toBeNull();
    expect(macField.textContent).toContain('AA:BB:CC:11:22:33');
    act(() => macCheck.click());
    await flushPromises();

    // exclude_client_ips offers both IP and MAC
    const exclField = condRoot.querySelector('[data-field="exclude_client_ips"]') as HTMLElement;
    act(() => (exclField.querySelector('.tachyon-ms__trigger') as HTMLButtonElement).click());
    await flushPromises();
    expect(exclField.textContent).toContain('192.168.1.60');
    expect(exclField.textContent).toContain('AA:BB:CC:44:55:66');

    const nameInput = condRoot.querySelector('[data-field="name"]') as HTMLInputElement | null;
    if (nameInput) {
      setInputValue(nameInput, 'LAN Rule');
    } else {
      const genTab = Array.from(condRoot.querySelectorAll('[role="tab"]'))[0] as HTMLButtonElement;
      act(() => genTab.click());
      await flushPromises();
      setInputValue(condRoot.querySelector('[data-field="name"]') as HTMLInputElement, 'LAN Rule');
    }
    const saveBtn = Array.from(condRoot.querySelectorAll('button')).find((b) =>
      /сохранить|save/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => saveBtn.click());
    await flushPromises();
    expect(saveCondSpy).toHaveBeenCalledTimes(1);
    const payload = saveCondSpy.mock.calls[0][0] as Record<string, unknown>;
    expect(payload.client_ips).toHaveLength(1);
    expect(payload.source_macs).toHaveLength(1);

    // SectionModal also renders checkbox multi-selects for device fields
    const secRoot = mount(
      <SectionModal
        initial={{ id: 's_lan', label: 'LAN Sec', action: 'proxy' }}
        allSections={[]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    const condTab = Array.from(secRoot.querySelectorAll('[role="tab"]')).find((el) =>
      /условия|conditions/i.test(el.textContent || ''),
    ) as HTMLButtonElement;
    act(() => condTab.click());
    await flushPromises();
    const secSrcIp = secRoot.querySelector('[data-field="source_ip_cidr"]') as HTMLElement;
    act(() => (secSrcIp.querySelector('.tachyon-ms__trigger') as HTMLButtonElement).click());
    await flushPromises();
    expect(secSrcIp.querySelector('input[type="checkbox"]')).not.toBeNull();
    expect(secSrcIp.textContent).toContain('192.168.1.50');
    expect(netSpy).toHaveBeenCalled();
  });

  it('includes MantaRay/1.0.0 in OutboundModal User-Agent presets', async () => {
    const root = mount(
      <OutboundModal
        initial={{ id: 'sub_ua', name: 'SubUA', source_type: 'subscription', auto_user_agent: false }}
        allSources={[]}
        sections={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    const tabs = Array.from(root.querySelectorAll('[role="tab"]')) as HTMLButtonElement[];
    for (const tabBtn of tabs) {
      if (root.querySelector('#ty-ua-input')) break;
      act(() => tabBtn.click());
      await flushPromises();
    }
    const uaInput = root.querySelector('#ty-ua-input') as HTMLInputElement;
    expect(uaInput).not.toBeNull();
    act(() => uaInput.focus());
    await flushPromises();
    const values = Array.from(root.querySelectorAll('[role="option"] .ty-combobox__opt-label')).map((o) =>
      o.textContent?.trim(),
    );
    expect(values).toContain('MantaRay/1.0.0');
  });

  it('renders amnezia_configs as structured cards without raw JSON inputs', async () => {
    const saveSpy = vi.spyOn(endpoints.sources, 'save').mockResolvedValue({ ok: true });
    const root = mount(
      <OutboundModal
        initial={{
          id: 'src_awg_cards',
          name: 'WARP Pool',
          source_type: 'amnezia_config',
          amnezia_configs: [
            '{"name":"WARPv3_41","config":"[Interface]\\nPrivateKey = k\\nJc = 6\\n[Peer]\\nEndpoint = 162.159.192.1:2408"}',
            '{"name":"WARPv2_16","config":"[Interface]\\nPrivateKey = k2\\n[Peer]\\nEndpoint = 162.159.192.2:2408"}',
          ],
        }}
        allSources={[]}
        sections={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    const cards = Array.from(root.querySelectorAll('[data-amnezia-config-card]')) as HTMLElement[];
    expect(cards).toHaveLength(2);
    expect(cards[0].textContent).toContain('WARPv3_41');
    expect(cards[0].textContent).toContain('162.159.192.1:2408');
    expect(cards[0].textContent).toContain('AmneziaWG');
    expect(cards[1].textContent).toContain('WARPv2_16');
    expect(cards[1].textContent).toContain('162.159.192.2:2408');
    expect(cards[1].textContent).toContain('WireGuard');

    const textInputs = Array.from(root.querySelectorAll('input[type="text"], textarea')) as Array<HTMLInputElement | HTMLTextAreaElement>;
    for (const inp of textInputs) {
      expect(inp.value).not.toContain('{"name":"WARPv3_41"');
    }

    // Promote second config to primary
    const promoteBtn = Array.from(cards[1].querySelectorAll('button')).find((b) =>
      /сделать основным|set active/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => promoteBtn.click());
    await flushPromises();
    expect(root.querySelector('[data-amnezia-config-card="0"]')?.textContent).toContain('WARPv2_16');

    // Remove second card (now WARPv3_41)
    const removeBtn = Array.from(
      root.querySelector('[data-amnezia-config-card="1"]')?.querySelectorAll('button') ?? [],
    ).find((b) => /удалить|remove/i.test(b.textContent || '')) as HTMLButtonElement;
    act(() => removeBtn.click());
    await flushPromises();
    expect(root.querySelectorAll('[data-amnezia-config-card]')).toHaveLength(1);

    const saveBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      /сохранить|save/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => saveBtn.click());
    await flushPromises();
    expect(saveSpy).toHaveBeenCalled();
    const sent = saveSpy.mock.calls[0][0] as { amnezia_configs?: string[] };
    expect(sent.amnezia_configs).toHaveLength(1);
    expect(sent.amnezia_configs?.[0]).toContain('WARPv2_16');
  });

  it('shows UDP Desync order warning only for GT1-GT4 presets or UDP l4_proto below proxy', async () => {
    appStore.setState({
      store: {
        sections: [
          {
            id: 'Main',
            label: 'Main',
            enabled: true,
            action: 'connection',
            connection_type: 'proxy',
            outbound_source_refs: ['sub_main'],
          },
          {
            id: 'DesyncPlain',
            label: 'Zapret',
            enabled: true,
            action: 'desync',
            connection_type: 'desync',
            desync_udp_fake: true,
            outbound_source_refs: ['desync_plain'],
          },
          {
            id: 'DesyncUdp',
            label: 'GameUDP',
            enabled: true,
            action: 'desync',
            connection_type: 'desync',
            outbound_source_refs: ['desync_gt1'],
          },
        ],
        outbound_sources: [
          { id: 'sub_main', name: 'Sub', enabled: true, source_type: 'subscription' },
          { id: 'desync_plain', name: 'Zapret2', enabled: true, source_type: 'desync', desync_preset: 'adaptive' },
          { id: 'desync_gt1', name: 'GT1', enabled: true, source_type: 'desync', desync_preset: 'gt1' },
        ],
        conditions: [],
        balancers: [],
      },
    });
    const root = mount(<SectionsView />);
    await flushPromises();
    expect(root.querySelector('[data-section-card="DesyncPlain"] .tachyon-studio-card__order-warn')).toBeNull();
    expect(root.querySelector('[data-section-card="DesyncUdp"] .tachyon-studio-card__order-warn')).not.toBeNull();
  });

  it('preserves trailing Enter newline and #### heading comments in ConditionModal and SectionModal (#761)', async () => {
    const condSaveSpy = vi.spyOn(endpoints.conditions, 'save').mockResolvedValue({ ok: true });
    const condRoot = mount(
      <ConditionModal
        initial={{ id: 'cond_761', name: 'C761', enabled: true, domains: [] }}
        allConditions={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    const domTab = Array.from(condRoot.querySelectorAll('[role="tab"]')).find((b) =>
      /домены|domains/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => domTab.click());
    await flushPromises();
    const condTa = condRoot.querySelector('textarea') as HTMLTextAreaElement;
    act(() => {
      condTa.value = '#### 4pda ####\n4pda.ws\n';
      condTa.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await flushPromises();
    expect(condTa.value).toBe('#### 4pda ####\n4pda.ws\n');
    const condSaveBtn = Array.from(condRoot.querySelectorAll('button')).find((b) =>
      /сохранить|save/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => condSaveBtn.click());
    await flushPromises();
    expect(condSaveSpy).toHaveBeenCalled();
    expect((condSaveSpy.mock.calls[0][0] as { domains?: string[] }).domains).toEqual([
      '#### 4pda ####',
      '4pda.ws',
    ]);

    const secSaveSpy = vi.spyOn(endpoints.sections, 'save').mockResolvedValue({ ok: true });
    const secRoot = mount(
      <SectionModal
        initial={{ id: 'sec_761', label: 'S761', action: 'proxy', domains: [] }}
        allSections={[]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    const secCondTab = Array.from(secRoot.querySelectorAll('[role="tab"]'))[1] as HTMLButtonElement;
    act(() => secCondTab.click());
    await flushPromises();
    const secTa = secRoot.querySelector('textarea[data-field="domains"]') as HTMLTextAreaElement;
    act(() => {
      secTa.value = '#### Heading ####\nexample.com\n';
      secTa.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await flushPromises();
    expect(secTa.value).toBe('#### Heading ####\nexample.com\n');
    const secSaveBtn = Array.from(secRoot.querySelectorAll('button')).find((b) =>
      /сохранить|save/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => secSaveBtn.click());
    await flushPromises();
    expect(secSaveSpy).toHaveBeenCalled();
    expect((secSaveSpy.mock.calls[0][0] as { domains?: string[] }).domains).toEqual([
      '#### Heading ####',
      'example.com',
    ]);
  });

  it('opens per-section balancer settings gear modal for urltest and priority balancers (#914)', async () => {
    const saveSpy = vi.spyOn(endpoints.sections, 'save').mockResolvedValue({ ok: true });
    const balancers = [
      { id: 'bal_url', name: 'Fast EU', balancer_type: 'urltest', enabled: true },
      { id: 'bal_prio', name: 'Cascade', balancer_type: 'priority', enabled: true, outbound_group_levels: ['src_eu'] },
    ];
    const sources = [
      { id: 'src_eu', name: 'EU Sub', source_type: 'subscription', cached_nodes: [{ tag: 'NL-1', name: 'NL-1' }] },
    ];

    const root = mount(
      <>
        <SectionModal
          initial={{
            id: 'sec_914',
            label: 'Sec914',
            action: 'connection',
            connection_type: 'proxy',
            outbound_source_refs: ['src_eu'],
            balancer_refs: ['bal_url', 'bal_prio'],
            balancer_settings: '',
          }}
          initialTab="servers"
          allSections={[]}
          conditions={[]}
          sources={sources}
          balancers={balancers}
          groups={[]}
          onClose={() => undefined}
          onSaved={() => undefined}
        />
        <ModalHost />
      </>,
    );
    await flushPromises();

    // URLTest gear modal: filter_mode=include + include_outbounds=["NL-1"]
    const urlBtn = root.querySelector('[data-balancer-settings-btn="bal_url"]') as HTMLButtonElement;
    expect(urlBtn).not.toBeNull();
    act(() => urlBtn.click());
    await flushPromises();
    const urlModal = document.querySelector('[data-balancer-settings-modal="bal_url"]') as HTMLElement;
    expect(urlModal).not.toBeNull();
    const filterSel = urlModal.querySelector('[data-field="filter_mode"] button, [data-field="filter_mode"] select') as HTMLElement;
    expect(filterSel).not.toBeNull();
    if (filterSel.tagName === 'SELECT') {
      (filterSel as HTMLSelectElement).value = 'include';
      act(() => {
        filterSel.dispatchEvent(new Event('change', { bubbles: true }));
      });
    } else {
      act(() => filterSel.click());
      await flushPromises();
      const incOpt = Array.from(document.querySelectorAll('[role="option"], .ty-select__option')).find((el) =>
        /включить только выбранные|include selected/i.test(el.textContent || ''),
      ) as HTMLElement;
      expect(incOpt).not.toBeNull();
      act(() => incOpt.click());
    }
    await flushPromises();
    const incOutTrigger = urlModal.querySelector('[data-field="include_outbounds"] .tachyon-ms__trigger') as HTMLButtonElement;
    expect(incOutTrigger).not.toBeNull();
    act(() => incOutTrigger.click());
    await flushPromises();
    const nlOpt = Array.from(urlModal.querySelectorAll('[data-field="include_outbounds"] [role="option"]')).find((el) =>
      (el.textContent || '').includes('NL-1'),
    ) as HTMLElement;
    expect(nlOpt).not.toBeNull();
    act(() => nlOpt.click());
    await flushPromises();
    const applyUrl = document.querySelector('[data-bal-settings-save]') as HTMLButtonElement;
    act(() => applyUrl.click());
    await flushPromises();

    // Priority gear modal: enable override, add tier, verify saved JSON
    const prioBtn = root.querySelector('[data-balancer-settings-btn="bal_prio"]') as HTMLButtonElement;
    expect(prioBtn).not.toBeNull();
    act(() => prioBtn.click());
    await flushPromises();
    const prioModal = document.querySelector('[data-balancer-settings-modal="bal_prio"]') as HTMLElement;
    expect(prioModal).not.toBeNull();
    const overrideToggle = prioModal.querySelector('input[type="checkbox"], [role="switch"]') as HTMLButtonElement | HTMLInputElement;
    act(() => overrideToggle.click());
    await flushPromises();
    const tierInput = prioModal.querySelector('input[type="text"], input:not([type="checkbox"])') as HTMLInputElement;
    act(() => {
      tierInput.value = 'direct';
      tierInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await flushPromises();
    act(() => (prioModal.querySelector('[data-bal-settings-add-tier]') as HTMLButtonElement).click());
    await flushPromises();
    act(() => (document.querySelector('[data-bal-settings-save]') as HTMLButtonElement).click());
    await flushPromises();

    const saveBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      /сохранить|save/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => saveBtn.click());
    await flushPromises();
    expect(saveSpy).toHaveBeenCalled();
    const parsed = JSON.parse((saveSpy.mock.calls[0][0] as { balancer_settings: string }).balancer_settings);
    expect(parsed.bal_url.filter_mode).toBe('include');
    expect(parsed.bal_url.include_outbounds).toEqual(['NL-1']);
    expect(parsed.bal_prio.outbound_group_levels).toEqual(['direct']);

    // Reset override clears bal_prio from balancer_settings
    act(() => prioBtn.click());
    await flushPromises();
    act(() => (document.querySelector('[data-bal-settings-reset-tiers]') as HTMLButtonElement).click());
    await flushPromises();
    act(() => (document.querySelector('[data-bal-settings-save]') as HTMLButtonElement).click());
    await flushPromises();
    expect(root.querySelector('[data-balancer-settings-summary="bal_prio"]')?.textContent).toMatch(/из балансировщика|inherited/i);
  });

  it('BalancerModal toggles and saves exclude_nested_balancers', async () => {
    const saveSpy = vi.spyOn(endpoints.balancers, 'save').mockResolvedValue({ ok: true });
    const root = mount(
      <BalancerModal
        initial={{ id: 'bal_flat', name: 'Flat', balancer_type: 'urltest', mode: 'stability', exclude_nested_balancers: false }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    const labelEl = Array.from(root.querySelectorAll('label, .ty-form-row')).find((el) =>
      el.textContent?.includes('Исключить вложенные балансировщики'),
    );
    expect(labelEl).toBeTruthy();
    const toggle = labelEl!.querySelector('button[role="switch"], input[type="checkbox"]') as HTMLElement;
    expect(toggle).not.toBeNull();
    act(() => toggle.click());
    await flushPromises();
    const saveBtn = Array.from(root.querySelectorAll('button')).find((b) =>
      /сохранить|save/i.test(b.textContent || ''),
    ) as HTMLButtonElement;
    act(() => saveBtn.click());
    await flushPromises();
    expect(saveSpy).toHaveBeenCalled();
    expect((saveSpy.mock.calls[0][0] as { exclude_nested_balancers?: boolean }).exclude_nested_balancers).toBe(true);
  });

  it('cloneRouteEntity avoids duplicate label/name keys and SectionModal unifies bypass/direct', async () => {
    const { cloneRouteEntity } = await import('./studioHelpers');
    const secSave = vi.fn().mockResolvedValue({ ok: true });
    await cloneRouteEntity(
      { id: 'sec_orig', label: 'Main', name: 'LegacyName', action: 'direct', connection_type: 'direct' },
      'sec',
      secSave,
      'OK',
    );
    expect(secSave).toHaveBeenCalledTimes(1);
    const secPayload = secSave.mock.calls[0][0] as Record<string, unknown>;
    expect(String(secPayload.label)).toContain('Main');
    expect('name' in secPayload).toBe(false);

    const srcSave = vi.fn().mockResolvedValue({ ok: true });
    await cloneRouteEntity(
      { id: 'src_orig', name: 'SubA', source_type: 'subscription' },
      'src',
      srcSave,
      'OK',
    );
    expect(srcSave).toHaveBeenCalledTimes(1);
    const srcPayload = srcSave.mock.calls[0][0] as Record<string, unknown>;
    expect(String(srcPayload.name)).toContain('SubA');
    expect('label' in srcPayload).toBe(false);

    const modalRoot = mount(
      <SectionModal
        initial={{ id: 'sec_dir', label: 'DirectRU', action: 'direct', connection_type: 'direct', geoip_mode: '' }}
        allSections={[]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    expect(modalRoot.textContent).not.toContain('обмен без прокси');
    expect(modalRoot.textContent).toContain('обход без прокси');
    const actionSelect = Array.from(modalRoot.querySelectorAll('select')).find((sel) =>
      Array.from(sel.options).some((opt) => opt.value === 'bypass'),
    ) as HTMLSelectElement;
    expect(actionSelect).toBeDefined();
    expect(actionSelect.value).toBe('bypass');
    expect(Array.from(actionSelect.options).some((opt) => opt.value === 'direct')).toBe(false);

    const rulesModalRoot = mount(
      <SectionModal
        initial={{ id: 'sec_dir', label: 'DirectRU', action: 'direct', connection_type: 'direct', geoip_mode: '' }}
        initialTab="conditions"
        allSections={[]}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    const geoipSelect = rulesModalRoot.querySelector('[data-field="geoip_mode"] select') as HTMLSelectElement;
    expect(geoipSelect).not.toBeNull();
    expect(geoipSelect.value).toBe('include');
  });

  it('includes enabled desync sections in outbound_detour_section picker (#35673)', async () => {
    const allSections = [
      { id: 'sec_self', label: 'Self', enabled: true, action: 'connection', connection_type: 'proxy' },
      { id: 'sec_vpn2', label: 'VPN2', enabled: true, action: 'connection', connection_type: 'proxy' },
      { id: 'sec_ds', label: 'MyDesync', enabled: true, action: 'desync', connection_type: 'desync' },
      { id: 'sec_blk', label: 'Blk', enabled: true, action: 'block', connection_type: 'block' },
      { id: 'sec_byp', label: 'Byp', enabled: true, action: 'bypass', connection_type: 'direct' },
    ];
    const secRoot = mount(
      <SectionModal
        initial={{
          id: 'sec_self',
          label: 'Self',
          enabled: true,
          action: 'connection',
          connection_type: 'proxy',
          outbound_detour_enabled: true,
          outbound_detour_section: '',
        }}
        initialTab="servers"
        allSections={allSections}
        conditions={[]}
        sources={[]}
        balancers={[]}
        groups={[]}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    const secDetourSel = secRoot.querySelector('[data-field="outbound_detour_section"] select') as HTMLSelectElement;
    expect(secDetourSel).not.toBeNull();
    const secVals = Array.from(secDetourSel.options).map((o) => o.value);
    expect(secVals).toContain('sec_vpn2');
    expect(secVals).toContain('sec_ds');
    expect(secVals).not.toContain('sec_blk');
    expect(secVals).not.toContain('sec_byp');
    expect(secVals).not.toContain('sec_self');

    appStore.setState({
      store: { ...(appStore.getState().store ?? {}), sections: allSections },
    });
    const srcRoot = mount(
      <OutboundModal
        initial={{
          id: 'src_sub1',
          name: 'Sub1',
          enabled: true,
          source_type: 'subscription',
          outbound_detour_enabled: true,
          outbound_detour_section: '',
        }}
        onClose={() => undefined}
        onSaved={() => undefined}
      />,
    );
    await flushPromises();
    const advTab = Array.from(srcRoot.querySelectorAll('[role="tab"]')).find((b) =>
      b.textContent?.includes('Доп') || b.textContent?.includes('Advanced') || b.textContent?.includes('Сеть'),
    ) as HTMLButtonElement | undefined;
    if (advTab) act(() => advTab.click());
    await flushPromises();
    const srcDetourSel = srcRoot.querySelector('[data-field="outbound_detour_section"] select') as HTMLSelectElement;
    expect(srcDetourSel).not.toBeNull();
    const srcVals = Array.from(srcDetourSel.options).map((o) => o.value);
    expect(srcVals).toContain('sec_vpn2');
    expect(srcVals).toContain('sec_ds');
    expect(srcVals).not.toContain('sec_blk');
    expect(srcVals).not.toContain('sec_byp');
  });

  it('locks duplicate clicks and renders progress bar, busy card, and pending toast during route clone (#35677)', async () => {
    const { ToastHost } = await import('../../components/ToastHost');
    let resolveSave: ((v: JsonRecord) => void) | undefined;
    const saveSpy = vi.spyOn(endpoints.sections, 'save').mockImplementation(
      () =>
        new Promise<JsonRecord>((resolve) => {
          resolveSave = resolve;
        }),
    );
    appStore.setState({
      store: {
        ...(appStore.getState().store ?? {}),
        sections: [{ id: 'sec_clone_test', label: 'CloneMe', enabled: true, action: 'connection', connection_type: 'proxy' }],
      },
    });
    const root = mount(
      <>
        <SectionsView navKey="routes:sections" />
        <ToastHost />
      </>,
    );
    await flushPromises();
    const card = root.querySelector('[data-section-card="sec_clone_test"]') as HTMLElement;
    expect(card).not.toBeNull();
    const cloneBtn = Array.from(card.querySelectorAll('button')).find((b) =>
      /клон|clone/i.test(b.textContent || b.getAttribute('title') || b.getAttribute('aria-label') || ''),
    ) as HTMLButtonElement;
    expect(cloneBtn).toBeDefined();

    act(() => {
      cloneBtn.click();
      cloneBtn.click();
    });
    await flushPromises(2);

    expect(saveSpy).toHaveBeenCalledTimes(1);
    expect(root.querySelector('[data-route-busy-bar]')).not.toBeNull();
    expect(card.classList.contains('ty-card-busy')).toBe(true);
    expect(document.body.textContent).toMatch(/Клонирование…|Cloning…/);

    await act(async () => {
      resolveSave?.({ ok: true });
    });
    await flushPromises(6);

    expect(root.querySelector('[data-route-busy-bar]')).toBeNull();
    expect(card.classList.contains('ty-card-busy')).toBe(false);
    expect(document.body.textContent).toMatch(/Клонировано|Cloned/);
  });

  it('opens SectionRebuildModal, displays 4 blocks and YAML diff, and applies rebuild (#35667)', async () => {
    appStore.setState({
      store: {
        ...(appStore.getState().store ?? {}),
        sections: [{ id: 'sec_main', label: 'Main Legacy', enabled: true, action: 'proxy' }],
      },
    });
    const previewSpy = vi.spyOn(endpoints.sections, 'rebuildPreview').mockResolvedValue({
      ok: true,
      old_id: 'sec_main',
      new_id: 'sec_main_new',
      preserved: [{ field: 'domains', count: 2 }],
      new_defaults: [{ field: 'condition_operator', value: 'or' }],
      auto_migrated: [{ field: 'action', from: 'proxy', to: 'connection' }],
      conflicts: [{ field: 'outbound_source_refs', value: 'src_gone', action: 'stripped' }],
      references: [{ kind: 'settings', id: 'settings', label: 'default_tunnel_section', field: 'default_tunnel_section' }],
      old_yaml: 'id: sec_main\naction: proxy',
      new_yaml: 'id: sec_main_new\naction: connection',
      validation: { ok: true, errors: [] },
    });
    const applySpy = vi.spyOn(endpoints.sections, 'rebuildApply').mockResolvedValue({
      ok: true,
      old_id: 'sec_main',
      new_id: 'sec_main_new',
      rewired_count: 1,
    });
    const root = mount(
      <div>
        <SectionsView navKey="section:sections" />
        <ModalHost />
        <ToastHost />
      </div>,
    );
    await flushPromises(4);
    const rebuildBtn = root.querySelector('[data-rebuild-section="sec_main"]') as HTMLButtonElement;
    expect(rebuildBtn).not.toBeNull();
    act(() => rebuildBtn.click());
    await flushPromises(6);

    expect(previewSpy).toHaveBeenCalledWith({
      id: 'sec_main',
      apply_auto_migrations: true,
      strip_broken_refs: true,
    });
    const text = document.body.textContent ?? '';
    expect(text).toContain('Переносится без изменений');
    expect(text).toContain('Новые настройки версии');
    expect(text).toContain('Автоматические переносы');
    expect(text).toContain('Конфликты и устаревшие поля');
    expect(text).toContain('id: sec_main_new');

    const applyBtn = Array.from(document.querySelectorAll('button')).find((b) =>
      (b.textContent ?? '').includes('Создать новую секцию'),
    ) as HTMLButtonElement;
    expect(applyBtn).toBeTruthy();
    await act(async () => applyBtn.click());
    await flushPromises(6);

    expect(applySpy).toHaveBeenCalledWith({
      id: 'sec_main',
      disable_old: true,
      rewire_refs: true,
      apply_auto_migrations: true,
      strip_broken_refs: true,
    });
  });

  it('prepends Twemoji Country Flags to --mono and renders flags in country choices (#927)', async () => {
    const { computeTypographyCssVars } = await import('../../theme/catalog');
    const { COMMON_COUNTRY_CHOICES, GEOIP_COUNTRY_CHOICES } = await import('./types');
    const vars = computeTypographyCssVars({ sans: 'system', mono: 'system', size: 'md' });
    expect(vars['--mono']).toContain('Twemoji Country Flags');
    expect(vars['--tachyon-font-mono']).toContain('Twemoji Country Flags');
    expect(vars['--font-mono']).toContain('Twemoji Country Flags');

    const nlCommon = COMMON_COUNTRY_CHOICES.find((c) => c.value === 'NL');
    expect(nlCommon?.label).toContain('🇳🇱');
    expect(nlCommon?.label).toContain('NL');
    expect(nlCommon?.label).toContain('Netherlands');

    const nlGeo = GEOIP_COUNTRY_CHOICES.find((c) => c.value === 'nl');
    expect(nlGeo?.label).toContain('🇳🇱');
    expect(nlGeo?.label).toContain('Netherlands (nl)');
  });
});
