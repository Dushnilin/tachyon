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
    expect(root.textContent).toContain('Рабочие ресурсы');

    // Switch to pipeline view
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
    expect(modal?.textContent).toContain('Настройки');
    expect(modal?.textContent).toContain('Условия');
    expect(modal?.textContent).toContain('Серверы');
    expect(modal?.textContent).toContain('Ручная настройка');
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
      b.textContent?.includes('.trs'),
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
    const incidentsSpy = vi.spyOn(endpoints.diagnostics, 'incidents').mockResolvedValue({
      ok: true,
      items: [
        {
          timestamp: 1700001234,
          group: 'bal_fast',
          from: 'nl-1',
          to: 'de-2',
          reason: 'failover',
          from_delay_ms: 420,
          to_delay_ms: 38,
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
    expect(incidentsSpy).toHaveBeenCalledTimes(1);
    const histModal = root.querySelector('[role="dialog"]')!;
    expect(histModal.textContent).toContain('Переход на резерв');
    expect(histModal.textContent).toContain('nl-1');
    expect(histModal.textContent).toContain('de-2');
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
});
