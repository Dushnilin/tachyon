import type { ComponentChildren } from 'preact';
import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord, StoreSnapshot } from '../../api/types';
import { CommunityListPicker } from '../../components/CommunityListPicker';
import { IconCheck, IconSparkles, IconZap, TachyonLogo } from '../../components/Icons';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { appStore, isFullFeatureAvailable, useAppSelector } from '../../store/appStore';
import { draftStore } from '../../store/draftStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asRecord, asString } from '../dashboard/helpers';
import { AmneziaPremiumPanel } from '../routes/AmneziaPremiumPanel';
import { ClientHelloPreview } from '../routes/ClientHelloPreview';
import { getDesyncFoolingOptions, getDesyncModes, getDesyncPresets } from '../routes/types';
import './wizard.css';
import {
  CUSTOM_PROTO_LIST,
  DIRECT_BYPASS_PRESETS,
  TRAFFIC_PRESETS,
  WIZARD_GLOBAL_DNS_PRESETS,
  WIZARD_QUICK_PRESETS,
  applyGeneratedWarpToDraft,
  applyQuickInputToDraft,
  applyQuickPresetToDraft,
  buildTrsUrls,
  buildWizardPreviewPayload,
  buildWizardSourceId,
  buildWizardStorePayload,
  canMethodUseUrlTest,
  createInitialWizardDraft,
  detectQuickConnectionInput,
  expandPresetListKeys,
  getOutboundMethods,
  getPreviewInputText,
  parsePreviewResponse,
  resolveMeasuredDnsPreset,
  resolveWizardSourceName,
  resolveWizardSourceType,
  type DnsBenchmarkMeasurement,
  type FptnServerOption,
  type WizardDraft,
  type WizardMethodId,
  type WizardPreviewResult,
  type WizardSectionRef,
  type WizardStep,
} from './wizardSteps';

/* @tachyon-full-only:start */
type WarpAutoPanelComponent = typeof import('./WarpAutoWizardPanel').WarpAutoWizardPanel;

function LazyWarpAutoPanel(props: {
  sourceId: string;
  draft: WizardDraft;
  onPatch: (patch: Partial<WizardDraft>) => void;
}) {
  const [Comp, setComp] = useState<WarpAutoPanelComponent | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let active = true;
    import('./WarpAutoWizardPanel')
      .then((mod) => {
        if (active) setComp(() => mod.WarpAutoWizardPanel);
      })
      .catch(() => {
        if (active) setFailed(true);
      });
    return () => {
      active = false;
    };
  }, []);

  if (failed) {
    return (
      <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
        {tr('Не удалось загрузить панель WARP Auto', 'Failed to load WARP Auto panel')}
      </div>
    );
  }
  if (!Comp) {
    return (
      <div class="ty-muted" style={{ fontSize: '12px' }}>
        {tr('Загрузка WARP Auto...', 'Loading...')}
      </div>
    );
  }
  return <Comp {...props} />;
}

function openFuzzerLazily(): void {
  void import('../analytics/diagnostic/StrategyFuzzerModal')
    .then((mod) => {
      mod.openStrategyFuzzerModal();
    })
    .catch(() => {
      showToast(
        tr('Не удалось открыть подбор стратегии', 'Failed to open strategy fuzzer'),
        'error',
      );
    });
}
/* @tachyon-full-only:end */

/* @tachyon-full-only:start */
type InboundWizardComp = typeof import('./InboundWizardSteps').InboundWizardSteps;

function LazyInboundWizardSteps(props: {
  onBackToOutbound: () => void;
  onClose: () => void;
  onApplied: () => void;
}) {
  const [Comp, setComp] = useState<InboundWizardComp | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let active = true;
    import('./InboundWizardSteps')
      .then((mod) => {
        if (active) setComp(() => mod.InboundWizardSteps);
      })
      .catch(() => {
        if (active) setFailed(true);
      });
    return () => {
      active = false;
    };
  }, []);

  if (failed) {
    return (
      <div class="badge badge-danger" style={{ padding: '10px' }}>
        {tr('Не удалось загрузить мастер входящих серверов', 'Failed to load inbound server wizard')}
      </div>
    );
  }
  if (!Comp) {
    return <div class="ty-skeleton" style={{ height: '140px' }} />;
  }
  return <Comp {...props} />;
}
/* @tachyon-full-only:end */

export interface ConnectionWizardContentProps {
  modalId: string;
  onApplied?: () => void;
}

function readExistingSections(store: StoreSnapshot | null): WizardSectionRef[] {
  const raw = Array.isArray(store?.sections) ? store.sections : [];
  return raw
    .filter((item): item is JsonRecord => Boolean(item && typeof item === 'object'))
    .map((rec) => {
      const id = asString(rec.id);
      if (!id) return null;
      return { id, label: asString(rec.label || rec.name, id) };
    })
    .filter((item): item is WizardSectionRef => item !== null);
}

export function ConnectionWizardContent({ modalId, onApplied }: ConnectionWizardContentProps) {
  const store = useAppSelector((s) => s.store);
  const statusInfo = useAppSelector((s) => s.status ?? {});
  const sysInfo = useAppSelector((s) => s.bootstrap?.system ?? {});
  const edition = useAppSelector((s) => s.edition);
  const capabilities = useAppSelector((s) => s.capabilities);

  const existingSections = useMemo(() => readExistingSections(store), [store]);

  let warpAutoEnabled = false;
  let fuzzerEnabled = false;
  let inboundWizardEnabled = false;
  /* @tachyon-full-only:start */
  warpAutoEnabled =
    edition === 'full' && capabilities.warp_auto !== false && isFullFeatureAvailable('warp_auto');
  fuzzerEnabled =
    edition === 'full' && capabilities.fuzzer !== false && isFullFeatureAvailable('fuzzer');
  inboundWizardEnabled =
    edition === 'full' &&
    capabilities.server_inbounds !== false &&
    isFullFeatureAvailable('server_inbounds');
  /* @tachyon-full-only:end */
  void edition;
  void capabilities;
  void isFullFeatureAvailable;

  const methods = useMemo(() => getOutboundMethods(warpAutoEnabled), [warpAutoEnabled]);
  const [direction, setDirection] = useState<'outbound' | 'inbound'>('outbound');

  const [draft, setDraft] = useState<WizardDraft>(() =>
    createInitialWizardDraft(existingSections),
  );
  const [warpBusy, setWarpBusy] = useState(false);
  const [fptnBusy, setFptnBusy] = useState(false);
  const [fptnServers, setFptnServers] = useState<FptnServerOption[]>([]);
  const [previewBusy, setPreviewBusy] = useState(false);
  const [previewResult, setPreviewResult] = useState<WizardPreviewResult | null>(null);
  const [previewError, setPreviewError] = useState('');
  const [applyBusy, setApplyBusy] = useState(false);
  const [stepError, setStepError] = useState('');
  const [dnsBenchBusy, setDnsBenchBusy] = useState(false);
  const [dnsBenchError, setDnsBenchError] = useState('');
  const [dnsBenchProgress, setDnsBenchProgress] = useState<{ pct: number; server: string } | null>(null);
  const [dnsBenchResult, setDnsBenchResult] = useState<DnsBenchmarkMeasurement | null>(null);

  const patchDraft = (patch: Partial<WizardDraft>) => {
    setStepError('');
    setDraft((prev) => ({ ...prev, ...patch }));
  };

  const quickPreset = useMemo(
    () =>
      WIZARD_QUICK_PRESETS.find((p) => p.id === draft.selectedQuickPresetId) ??
      WIZARD_QUICK_PRESETS[0],
    [draft.selectedQuickPresetId],
  );
  const quickDetection = useMemo(
    () => detectQuickConnectionInput(draft.quickInputText),
    [draft.quickInputText],
  );

  const setStep = (next: WizardStep) => {
    setStepError('');
    setDraft((prev) => ({ ...prev, step: next }));
  };

  const selectMethod = (method: WizardMethodId) => {
    setStepError('');
    setPreviewResult(null);
    setPreviewError('');
    setDraft((prev) => ({ ...prev, method, step: 2 }));
  };

  const handleQuickStepThrough = () => {
    const withPreset = applyQuickPresetToDraft(draft, quickPreset.id, existingSections);
    if (draft.quickInputText.trim() || !quickPreset.requiresConnection) {
      const applied = applyQuickInputToDraft(withPreset, quickPreset, draft.quickInputText);
      if (!applied.ok) {
        setStepError(tr(applied.detection.summaryRu, applied.detection.summaryEn));
        return;
      }
      setDraft({ ...applied.next, step: 3 });
      return;
    }
    setDraft({ ...withPreset, step: 2 });
  };

  const handlePasteClipboard = async () => {
    try {
      if (typeof navigator !== 'undefined' && navigator.clipboard?.readText) {
        const text = await navigator.clipboard.readText();
        if (text.trim()) {
          patchDraft({ quickInputText: text.trim() });
        }
      }
    } catch {
      // Clipboard access denied; user can paste manually.
    }
  };

  const handleGenerateWarp = async () => {
    setWarpBusy(true);
    setStepError('');
    try {
      const resp = await endpoints.sources.warpRegister();
      if (!asBool(resp.ok, true)) {
        setStepError(
          asString(resp.error, tr('Не удалось сгенерировать ключи WARP', 'Failed to generate WARP keys')),
        );
        return;
      }
      setDraft((prev) => applyGeneratedWarpToDraft(prev, resp));
      showToast(
        tr('Ключи Cloudflare WARP сгенерированы', 'Cloudflare WARP keys generated'),
        'success',
      );
    } catch (err) {
      setStepError(err instanceof Error ? err.message : String(err));
    } finally {
      setWarpBusy(false);
    }
  };

  const handleDecodeFptn = async () => {
    const token = draft.fptnToken.trim();
    if (!token) {
      setStepError(tr('Введите токен fptn://', 'Enter an fptn:// access token'));
      return;
    }
    setFptnBusy(true);
    setStepError('');
    try {
      const resp = await endpoints.sources.fptnDecode(token);
      if (!asBool(resp.ok, false)) {
        setStepError(
          asString(resp.error, tr('Не удалось декодировать токен FPTN', 'Failed to decode FPTN token')),
        );
        return;
      }
      const serversRaw = Array.isArray(resp.servers) ? resp.servers : [];
      const servers = serversRaw.map((item, idx) => {
        const rec = asRecord(item);
        return {
          name: asString(rec.name || rec.host, `FPTN #${idx + 1}`),
          host: asString(rec.host),
          port: asNumber(rec.port, 443),
        };
      });
      setFptnServers(servers);
      if (servers.length > 0 && !draft.fptnPreferredServer) {
        patchDraft({ fptnPreferredServer: servers[0].name });
      }
      showToast(
        tr(`Найдено серверов FPTN: ${servers.length}`, `Decoded FPTN servers: ${servers.length}`),
        'success',
      );
    } catch (err) {
      setStepError(err instanceof Error ? err.message : String(err));
    } finally {
      setFptnBusy(false);
    }
  };

  const handleAmneziaFile = (ev: Event) => {
    const input = ev.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === 'string') {
        patchDraft({ amneziaText: reader.result });
      }
    };
    reader.readAsText(file);
  };

  const handlePreview = async () => {
    const rawInput = getPreviewInputText(draft);
    if (!rawInput) {
      setPreviewError(
        tr(
          'Для этого протокола предпросмотр по ссылке не требуется',
          'URL preview is not required for this protocol',
        ),
      );
      return;
    }
    setPreviewBusy(true);
    setPreviewError('');
    try {
      const resp = await endpoints.wizard.preview(buildWizardPreviewPayload(rawInput));
      const parsed = parsePreviewResponse(resp);
      setPreviewResult(parsed);
      if (!parsed.ok) {
        setPreviewError(
          parsed.error || tr('Не удалось распознать узлы', 'Failed to parse nodes'),
        );
      }
    } catch (err) {
      setPreviewError(err instanceof Error ? err.message : String(err));
      setPreviewResult(null);
    } finally {
      setPreviewBusy(false);
    }
  };

  const validateStep2 = (): boolean => {
    if (draft.method === 'subscription' && !draft.subUrl.trim()) {
      setStepError(tr('Укажите ссылку на подписку (URL)', 'Enter a subscription URL'));
      return false;
    }
    if (draft.method === 'proxy_links' && !draft.proxyLinksText.trim()) {
      setStepError(tr('Вставьте хотя бы одну прокси-ссылку', 'Paste at least one proxy link'));
      return false;
    }
    if (draft.method === 'amnezia_config' && !draft.amneziaText.trim()) {
      setStepError(tr('Вставьте конфиг .conf или ссылку vpn://', 'Paste a .conf configuration or vpn:// link'));
      return false;
    }
    if (draft.method === 'amnezia_premium' && !draft.amneziaPremiumKey.trim()) {
      setStepError(tr('Введите ключ подписки Amnezia Premium (vpn://)', 'Enter an Amnezia Premium subscription key (vpn://)'));
      return false;
    }
    if (draft.method === 'fptn' && !draft.fptnToken.trim()) {
      setStepError(tr('Введите токен доступа fptn://', 'Enter an fptn:// access token'));
      return false;
    }
    return true;
  };

  const handleNext = () => {
    if (draft.step === 2 && !validateStep2()) return;
    if (draft.step < 4) {
      setStep((draft.step + 1) as WizardStep);
    }
  };

  const handleBack = () => {
    if (draft.step > 1) {
      setStep((draft.step - 1) as WizardStep);
    }
  };

  const applyWizardDraft = async (nextDraft: WizardDraft, saveOnly = false) => {
    setApplyBusy(true);
    setStepError('');
    try {
      let baseStore = appStore.getState().store;
      try {
        const fetched = await endpoints.store.get();
        if (fetched && typeof fetched === 'object') {
          baseStore = fetched;
        }
      } catch {
        // Fallback to cached bootstrap store if GET /api/store is unavailable.
      }
      if (!baseStore) {
        baseStore = { settings: {} };
      }

      const payload = buildWizardStorePayload(baseStore, nextDraft, previewResult);
      const res = saveOnly
        ? await endpoints.store.put(payload as unknown as JsonRecord)
        : await endpoints.wizard.apply(payload);
      if (res && res.ok === false) {
        setStepError(
          asString(res.error, tr('Не удалось применить настройки', 'Failed to apply configuration')),
        );
        return;
      }
      const nextBootstrap = await appStore.refreshBootstrap();
      if (nextBootstrap?.store) {
        draftStore.initBaseline(nextBootstrap.store);
      }
      showToast(
        saveOnly
          ? tr('Настройки сохранены без применения', 'Settings saved without applying')
          : tr('Подключение добавлено и применено', 'Connection added and applied'),
        'success',
      );
      onApplied?.();
      closeModal(modalId);
    } catch (err) {
      setStepError(err instanceof Error ? err.message : String(err));
    } finally {
      setApplyBusy(false);
    }
  };

  const handleQuickLaunch = async () => {
    const withPreset = applyQuickPresetToDraft(draft, quickPreset.id, existingSections);
    const applied = applyQuickInputToDraft(withPreset, quickPreset, draft.quickInputText);
    if (!applied.ok) {
      setStepError(tr(applied.detection.summaryRu, applied.detection.summaryEn));
      return;
    }
    setDraft(applied.next);
    await applyWizardDraft(applied.next);
  };

  const handleRunDnsBenchmark = async () => {
    setDnsBenchBusy(true);
    setDnsBenchError('');
    setDnsBenchProgress({ pct: 0, server: '' });
    patchDraft({ globalDnsPreset: 'autotune' });
    try {
      let resp: JsonRecord | null = null;
      try {
        await endpoints.dns.benchmarkStart();
        for (let i = 0; i < 25; i++) {
          const st = await endpoints.dns.benchmarkStatus();
          const curSrv = asString(st.current_server);
          const pct = Math.max(0, Math.min(100, asNumber(st.progress_pct ?? st.progress, 0)));
          setDnsBenchProgress({ pct, server: curSrv });
          if (st.running === false || st.completed === true || Array.isArray(st.results)) {
            resp = st;
            break;
          }
          await new Promise((r) => window.setTimeout(r, 400));
        }
      } catch {
        resp = await endpoints.dns.benchmark();
      }
      if (!resp) {
        resp = await endpoints.dns.benchmark();
      }
      const measured = resolveMeasuredDnsPreset(resp);
      if (!measured) {
        setDnsBenchError(
          tr('Не удалось подобрать доступный DNS-сервер', 'No reachable DNS server found'),
        );
        return;
      }
      setDnsBenchResult(measured);
      patchDraft({
        globalDnsPreset: 'autotune',
        autotuneDnsType: measured.dnsType,
        autotuneDnsServers: measured.servers,
        autotuneDnsBootstrap: measured.bootstrap,
      });
      showToast(
        tr(
          `Выбран быстрый DNS: ${measured.label}${measured.latencyMs > 0 ? ` (${measured.latencyMs} мс)` : ''}`,
          `Selected fastest DNS: ${measured.label}${measured.latencyMs > 0 ? ` (${measured.latencyMs} ms)` : ''}`,
        ),
        'success',
      );
    } catch (err) {
      setDnsBenchError(err instanceof Error ? err.message : String(err));
    } finally {
      setDnsBenchBusy(false);
      setDnsBenchProgress(null);
    }
  };

  const handleApply = async (saveOnly = false) => {
    if (!validateStep2()) {
      setStep(2);
      return;
    }
    await applyWizardDraft(draft, saveOnly);
  };

  const toggleTrafficPreset = (lists: string[]) => {
    setDraft((prev) => {
      const current = new Set(prev.selectedLists);
      const allSelected = lists.every((k) => current.has(k));
      if (allSelected) {
        for (const k of lists) current.delete(k);
      } else {
        for (const k of lists) current.add(k);
      }
      return { ...prev, selectedLists: Array.from(current) };
    });
  };

  const toggleDirectBypassList = (key: string) => {
    setDraft((prev) => {
      const exists = prev.directBypassLists.includes(key);
      return {
        ...prev,
        directBypassLists: exists
          ? prev.directBypassLists.filter((k) => k !== key)
          : [...prev.directBypassLists, key],
      };
    });
  };

  const stepsMeta: Array<{ num: WizardStep; label: string }> = [
    { num: 1, label: tr('Шаг 1 · Тип', 'Step 1 · Type') },
    { num: 2, label: tr('Шаг 2 · Подключение', 'Step 2 · Connection') },
    { num: 3, label: tr('Шаг 3 · Маршрут и .trs', 'Step 3 · Route & .trs') },
    { num: 4, label: tr('Шаг 4 · Запуск', 'Step 4 · Apply') },
  ];

  const sourceIdPreview = buildWizardSourceId(draft);
  const trsUrlsPreview = useMemo(() => buildTrsUrls(draft.selectedLists), [draft.selectedLists]);
  const selectedDnsPreset =
    WIZARD_GLOBAL_DNS_PRESETS.find((p) => p.id === draft.globalDnsPreset) ??
    WIZARD_GLOBAL_DNS_PRESETS[0];

  let warpAutoSlot: ComponentChildren = null;
  /* @tachyon-full-only:start */
  if (warpAutoEnabled && draft.method === 'warp_auto') {
    warpAutoSlot = (
      <LazyWarpAutoPanel
        sourceId={sourceIdPreview}
        draft={draft}
        onPatch={patchDraft}
      />
    );
  }
  /* @tachyon-full-only:end */

  let fuzzerAction: ComponentChildren = null;
  /* @tachyon-full-only:start */
  if (fuzzerEnabled && draft.method === 'desync') {
    fuzzerAction = (
      <button
        type="button"
        class="btn btn-sm"
        data-wizard-open-fuzzer
        onClick={openFuzzerLazily}
      >
        <IconSparkles size={13} />
        <span>{tr('Подобрать стратегию (Fuzzer)', 'Auto-tune strategy (Fuzzer)')}</span>
      </button>
    );
  }
  /* @tachyon-full-only:end */

  let inboundWizardSlot: ComponentChildren = null;
  /* @tachyon-full-only:start */
  if (inboundWizardEnabled && direction === 'inbound') {
    inboundWizardSlot = (
      <div class="ty-wizard" data-connection-wizard data-wizard-direction="inbound">
        <LazyInboundWizardSteps
          onBackToOutbound={() => setDirection('outbound')}
          onClose={() => closeModal(modalId)}
          onApplied={() => onApplied?.()}
        />
      </div>
    );
  }
  /* @tachyon-full-only:end */

  if (inboundWizardSlot) {
    return inboundWizardSlot;
  }

  let inboundDirectionCard: ComponentChildren = null;
  /* @tachyon-full-only:start */
  if (inboundWizardEnabled) {
    inboundDirectionCard = (
      <button
        type="button"
        class="tachyon-wizard__choice-card"
        data-direction-btn="inbound"
        onClick={() => setDirection('inbound')}
      >
        <div class="tachyon-wizard__choice-head">
          <span class="ty-wizard__method-title">
            {tr('Входящий сервер на роутере (Инбаунд)', 'Inbound router server')}
          </span>
          <span class="tachyon-wizard__choice-badge">INBOUND</span>
        </div>
        <span class="ty-wizard__method-desc">{tr('Свой VLESS, AWG, Hysteria2 или SS сервер с QR.', 'Own VLESS, AWG, Hysteria2, or SS server with QR code.')}</span>
      </button>
    );
  }
  /* @tachyon-full-only:end */

  return (
    <div class="ty-wizard" data-connection-wizard data-wizard-direction="outbound">
      <div class="tachyon-wizard__header">
        <TachyonLogo size={28} />
        <div>
          <h3 class="tachyon-wizard__title">{tr('Мастер подключений', 'Connection Wizard')}</h3>
          <p class="tachyon-wizard__subtitle">{tr('Быстрый профиль или пошаговая настройка.', 'Choose a quick profile or step-by-step setup.')}</p>
        </div>
      </div>

      <div class="tachyon-wizard__steps" role="tablist">
        {stepsMeta.map((s) => (
          <button
            key={s.num}
            type="button"
            role="tab"
            aria-selected={draft.step === s.num}
            data-wizard-step={s.num}
            class={[
              'tachyon-wizard__step-pill',
              draft.step === s.num ? 'is-active' : '',
              draft.step > s.num ? 'is-done' : '',
            ]
              .filter(Boolean)
              .join(' ')}
            onClick={() => setStep(s.num)}
          >
            <span class="ty-wizard__step-num">
              {draft.step > s.num ? <IconCheck size={11} /> : s.num}
            </span>
            <span class="ty-wizard__step-label">{s.label}</span>
          </button>
        ))}
      </div>

      {stepError && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {stepError}
        </div>
      )}

      {draft.step === 1 && (
        <div class="ty-wizard__body">
          <div class="tachyon-wizard__quick-hero">
            <div class="tachyon-wizard__quick-hero-head">
              <div class="tachyon-wizard__quick-hero-titles">
                <div class="tachyon-wizard__quick-hero-title">
                  <IconZap size={16} />
                  <span>{tr('Быстрый выбор сценария', 'Quick presets')}</span>
                </div>
                <p class="tachyon-wizard__quick-hero-sub" style={{ margin: 0 }}>
                  {tr('Выберите готовый профиль маршрутизации или вставьте подписку / ссылку ниже.', 'Select a ready routing profile or paste a subscription / proxy link below.')}
                </p>
              </div>
            </div>

            <div class="tachyon-wizard__quick-presets-grid">
              {WIZARD_QUICK_PRESETS.map((preset) => {
                const selected = preset.id === quickPreset.id;
                const tags = tr('ru', 'en') === 'ru' ? preset.tagsRu : preset.tagsEn;
                return (
                  <button
                    key={preset.id}
                    type="button"
                    data-quick-preset-id={preset.id}
                    class={`tachyon-wizard__quick-preset-card${selected ? ' is-selected' : ''}`}
                    onClick={() =>
                      setDraft((prev) =>
                        applyQuickPresetToDraft(prev, preset.id, existingSections),
                      )
                    }
                  >
                    <div class="tachyon-wizard__quick-preset-top">
                      <span class="tachyon-wizard__quick-preset-title">
                        {tr(preset.titleRu, preset.titleEn)}
                      </span>
                      <span
                        class={`tachyon-wizard__quick-preset-badge${preset.id === 'ru_all_in_one' ? ' is-hit' : ''}`}
                      >
                        {tr(preset.badgeRu, preset.badgeEn)}
                      </span>
                    </div>
                    <span class="tachyon-wizard__quick-preset-desc">
                      {tr(preset.descRu, preset.descEn)}
                    </span>
                    <div class="ty-wizard__tags">
                      {tags.map((tag) => (
                        <span key={tag} class="ty-wizard__tag">
                          {tag}
                        </span>
                      ))}
                    </div>
                  </button>
                );
              })}
            </div>

            <div class="tachyon-wizard__quick-input-box">
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px' }}>
                <label class="ty-wizard__label">
                  {quickPreset.requiresConnection
                    ? tr('Ссылка на подписку или ключи прокси', 'Subscription URL or proxy links')
                    : tr('Подписка или ключи (необязательно для Desync)', 'Subscription URL or proxy links (optional for Desync)')}
                </label>
                <button
                  type="button"
                  class="btn btn-sm"
                  onClick={() => void handlePasteClipboard()}
                >
                  {tr('Вставить из буфера', 'Paste from clipboard')}
                </button>
              </div>
              <textarea
                class="ty-textarea"
                rows={2}
                data-wizard-quick-input
                value={draft.quickInputText}
                placeholder="https://... | vless://... | hysteria2://... | vpn://... | fptn://..."
                onInput={(e) =>
                  patchDraft({ quickInputText: (e.currentTarget as HTMLTextAreaElement).value })
                }
              />
              <div
                class={[
                  'tachyon-wizard__quick-detect',
                  !draft.quickInputText.trim()
                    ? 'is-idle'
                    : quickDetection.valid
                      ? 'is-valid'
                      : 'is-invalid',
                ]
                  .filter(Boolean)
                  .join(' ')}
              >
                {!draft.quickInputText.trim() && !quickPreset.requiresConnection
                  ? tr(
                      'Для этого сценария подписка не требуется — используется встроенный Tachyon Core Desync',
                      'No subscription required — built-in Tachyon Core Desync will be used',
                    )
                  : tr(quickDetection.summaryRu, quickDetection.summaryEn)}
              </div>
            </div>

            <div class="tachyon-wizard__quick-actions">
              <button
                type="button"
                class="btn btn-primary"
                data-wizard-quick-launch
                disabled={applyBusy}
                onClick={() => void handleQuickLaunch()}
              >
                {applyBusy
                  ? tr('Запуск...', 'Launching...')
                  : tr('Подключить и запустить в 1 клик', 'Connect & launch in 1 click')}
              </button>
              <button type="button" class="btn" disabled={applyBusy} onClick={handleQuickStepThrough}>
                {tr('Настроить детали по шагам (4 шага) →', 'Configure details step by step (4 steps) →')}
              </button>
            </div>
          </div>

          <div class="tachyon-wizard__manual-divider">
            {tr('Или выберите ручную пошаговую настройку', 'Or choose manual step-by-step setup')}
          </div>

          <div class="tachyon-wizard__cards-2col">
            <button
              type="button"
              class="tachyon-wizard__choice-card"
              data-direction-btn="outbound"
              onClick={() => {
                setDirection('outbound');
                setStep(2);
              }}
            >
              <div class="tachyon-wizard__choice-head">
                <span class="ty-wizard__method-title">
                  {tr('Исходящее подключение по шагам (Аутбаунд)', 'Outbound connection (step by step)')}
                </span>
                <span class="tachyon-wizard__choice-badge">OUTBOUND</span>
              </div>
              <span class="ty-wizard__method-desc">{tr('Подписки, VLESS, AWG, WARP, FPTN, Desync и .trs.', 'Subscriptions, VLESS, AWG, WARP, FPTN, Desync, and .trs.')}</span>
            </button>
            {inboundDirectionCard}
          </div>
        </div>
      )}

      {draft.step === 2 && (
        <div class="ty-wizard__body">
          <div class="ty-wizard__panel">
            <div class="ty-wizard__section-title">
              {tr('Выберите тип подключения', 'Choose connection method')}
            </div>
            <div class="tachyon-wizard__methods-grid">
              {methods.map((m) => (
                <button
                  key={m.id}
                  type="button"
                  data-wizard-method={m.id}
                  class={`tachyon-wizard__choice-card${draft.method === m.id ? ' is-selected' : ''}`}
                  onClick={() => selectMethod(m.id)}
                >
                  <div class="tachyon-wizard__choice-head">
                    <span class="ty-wizard__method-title">{tr(m.titleRu, m.titleEn)}</span>
                    <span class="tachyon-wizard__method-badge">{m.badge}</span>
                  </div>
                  <span class="ty-wizard__method-desc">{tr(m.descRu, m.descEn)}</span>
                </button>
              ))}
            </div>
          </div>

          <div class="ty-wizard__panel">
            <label class="ty-wizard__field">
              <span class="ty-wizard__label">{tr('Название подключения', 'Connection name')}</span>
              <input
                type="text"
                class="ty-input"
                data-wizard-conn-name
                value={draft.connName}
                placeholder={resolveWizardSourceName(draft)}
                onInput={(e) =>
                  patchDraft({ connName: (e.currentTarget as HTMLInputElement).value })
                }
              />
            </label>

            {draft.method === 'subscription' && (
              <div class="ty-stack" style={{ gap: '8px' }}>
                <div class="ty-wizard__field">
                  <label class="ty-wizard__label">
                    {tr('Ссылка на подписку (URL)', 'Subscription URL')}
                  </label>
                  <input
                    type="url"
                    class="ty-input"
                    data-wizard-sub-url
                    value={draft.subUrl}
                    placeholder="https://example.com/sub"
                    onInput={(e) =>
                      patchDraft({ subUrl: (e.currentTarget as HTMLInputElement).value })
                    }
                  />
                </div>
                <div class="ty-wizard__row-2">
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">{tr('Интервал обновления', 'Update interval')}</span>
                    <Select
                      value={draft.subUpdateInterval ?? '6h'}
                      options={[
                        { value: '1h', label: '1h' },
                        { value: '3h', label: '3h' },
                        { value: '6h', label: '6h' },
                        { value: '12h', label: '12h' },
                        { value: '24h', label: '24h' },
                      ]}
                      onChange={(val) => patchDraft({ subUpdateInterval: val })}
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">{tr('Префикс узлов (опц.)', 'Node prefix (opt.)')}</span>
                    <input
                      type="text"
                      class="ty-input"
                      value={draft.subPrefixNodes ?? ''}
                      placeholder="EU"
                      onInput={(e) =>
                        patchDraft({ subPrefixNodes: (e.currentTarget as HTMLInputElement).value })
                      }
                    />
                  </label>
                </div>
                <Switch
                  checked={draft.subAutoUpdate !== false}
                  onChange={(next) => patchDraft({ subAutoUpdate: next })}
                  label={tr('Автообновление подписки', 'Auto-update subscription')}
                />
              </div>
            )}

            {draft.method === 'proxy_links' && (
              <div class="ty-wizard__field">
                <label class="ty-wizard__label">
                  {tr('Прокси-ссылки (по одной на строку)', 'Proxy links (one per line)')}
                </label>
                <textarea
                  class="ty-textarea"
                  rows={6}
                  data-wizard-proxy-links
                  value={draft.proxyLinksText}
                  placeholder={'vless://...\nhysteria2://...\ntuic://...'}
                  onInput={(e) =>
                    patchDraft({ proxyLinksText: (e.currentTarget as HTMLTextAreaElement).value })
                  }
                />
              </div>
            )}

            {draft.method === 'amnezia_config' && (
              <div class="ty-wizard__field">
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '8px' }}>
                  <label class="ty-wizard__label">
                    {tr('Конфигурация AmneziaWG / WireGuard (.conf или vpn://)', 'AmneziaWG / WireGuard configuration (.conf or vpn://)')}
                  </label>
                  <div style={{ display: 'flex', gap: '6px', flexWrap: 'wrap' }}>
                    <label class="btn btn-sm" style={{ cursor: 'pointer' }}>
                      {tr('Загрузить .conf', 'Load .conf')}
                      <input type="file" accept=".conf,.txt" hidden onChange={handleAmneziaFile} />
                    </label>
                    <button
                      type="button"
                      class="btn btn-sm"
                      onClick={() => patchDraft({ method: 'amnezia_premium' })}
                    >
                      {tr('Это ключ Amnezia Premium?', 'Is this an Amnezia Premium key?')}
                    </button>
                  </div>
                </div>
                <textarea
                  class="ty-textarea"
                  rows={6}
                  data-wizard-amnezia-text
                  value={draft.amneziaText}
                  placeholder="[Interface]&#10;PrivateKey = ...&#10;..."
                  onInput={(e) =>
                    patchDraft({ amneziaText: (e.currentTarget as HTMLTextAreaElement).value })
                  }
                />
              </div>
            )}

            {draft.method === 'amnezia_premium' && (
              <AmneziaPremiumPanel
                sourceId={sourceIdPreview}
                isExisting={false}
                apiKey={draft.amneziaPremiumKey}
                endpoint={draft.amneziaPremiumEndpoint}
                publicKey={draft.amneziaPremiumPublicKey}
                protocol={draft.amneziaPremiumProtocol}
                countries={draft.amneziaPremiumCountries}
                metaRaw={draft.amneziaPremiumMeta}
                onApiKeyChange={(val) => patchDraft({ amneziaPremiumKey: val })}
                onEndpointChange={(val) => patchDraft({ amneziaPremiumEndpoint: val })}
                onPublicKeyChange={(val) => patchDraft({ amneziaPremiumPublicKey: val })}
                onProtocolChange={(val) => patchDraft({ amneziaPremiumProtocol: val })}
                onCountriesChange={(next) =>
                  patchDraft({ amneziaPremiumCountries: next.slice(0, 3) })
                }
                onMetaUpdate={(meta) => patchDraft({ amneziaPremiumMeta: meta })}
              />
            )}

            {draft.method === 'warp' && (
              <div class="ty-stack" style={{ gap: '10px' }}>
                <div>
                  <button
                    type="button"
                    class="btn btn-primary"
                    disabled={warpBusy}
                    onClick={() => void handleGenerateWarp()}
                  >
                    {warpBusy
                      ? tr('Регистрация ключей WARP...', 'Registering WARP keys...')
                      : tr(
                          'Сгенерировать ключи Cloudflare WARP в 1 клик',
                          'Auto-generate Cloudflare WARP keys in 1 click',
                        )}
                  </button>
                </div>
                <div class="ty-wizard__row-2">
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">{tr('Приватный ключ', 'Private key')}</span>
                    <input
                      type="text"
                      class="ty-input"
                      data-wizard-warp-priv
                      value={draft.warpPrivateKey}
                      onInput={(e) =>
                        patchDraft({ warpPrivateKey: (e.currentTarget as HTMLInputElement).value })
                      }
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">{tr('Публичный ключ узла', 'Peer public key')}</span>
                    <input
                      type="text"
                      class="ty-input"
                      data-wizard-warp-pub
                      value={draft.warpPeerPublicKey}
                      onInput={(e) =>
                        patchDraft({
                          warpPeerPublicKey: (e.currentTarget as HTMLInputElement).value,
                        })
                      }
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">{tr('Локальный IPv4', 'Local IPv4')}</span>
                    <input
                      type="text"
                      class="ty-input"
                      data-wizard-warp-addr
                      value={draft.warpLocalAddress}
                      onInput={(e) =>
                        patchDraft({
                          warpLocalAddress: (e.currentTarget as HTMLInputElement).value,
                        })
                      }
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">{tr('Endpoint (host:port)', 'Endpoint')}</span>
                    <input
                      type="text"
                      class="ty-input"
                      data-wizard-warp-endpoint
                      value={`${draft.warpServer}:${draft.warpServerPort}`}
                      onInput={(e) => {
                        const val = (e.currentTarget as HTMLInputElement).value.trim();
                        const m = val.match(/^\[?([^\]]+)\]?:(\d+)$/);
                        if (m) {
                          patchDraft({ warpServer: m[1], warpServerPort: m[2] });
                        } else {
                          patchDraft({ warpServer: val });
                        }
                      }}
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">Reserved</span>
                    <input
                      type="text"
                      class="ty-input"
                      data-wizard-warp-reserved
                      value={draft.warpReserved}
                      placeholder="12,34,56"
                      onInput={(e) =>
                        patchDraft({ warpReserved: (e.currentTarget as HTMLInputElement).value })
                      }
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">IPv6</span>
                    <input
                      type="text"
                      class="ty-input"
                      value={draft.warpIpv6}
                      onInput={(e) =>
                        patchDraft({ warpIpv6: (e.currentTarget as HTMLInputElement).value })
                      }
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">MTU</span>
                    <input
                      type="number"
                      class="ty-input tabnum"
                      value={String(draft.warpMtu || 1280)}
                      onInput={(e) =>
                        patchDraft({
                          warpMtu: Number((e.currentTarget as HTMLInputElement).value) || 1280,
                        })
                      }
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">Fake packets</span>
                    <input
                      type="text"
                      class="ty-input mono"
                      placeholder="1-3"
                      value={draft.warpFakePackets ?? ''}
                      onInput={(e) =>
                        patchDraft({
                          warpFakePackets: (e.currentTarget as HTMLInputElement).value,
                        })
                      }
                    />
                  </label>
                </div>
              </div>
            )}

            {warpAutoSlot}

            {draft.method === 'fptn' && (
              <div class="ty-stack" style={{ gap: '10px' }}>
                <label class="ty-wizard__field">
                  <span class="ty-wizard__label">{tr('Токен доступа FPTN (fptn://)', 'FPTN access token (fptn://)')}</span>
                  <textarea
                    class="ty-textarea"
                    rows={3}
                    data-wizard-fptn-token
                    value={draft.fptnToken}
                    placeholder="fptn://..."
                    onInput={(e) =>
                      patchDraft({ fptnToken: (e.currentTarget as HTMLTextAreaElement).value })
                    }
                  />
                </label>
                <div class="ty-wizard__pills">
                  <button
                    type="button"
                    class="btn btn-sm btn-primary"
                    disabled={fptnBusy}
                    onClick={() => void handleDecodeFptn()}
                  >
                    {fptnBusy
                      ? tr('Декодирование...', 'Decoding...')
                      : tr('Проверить токен', 'Decode token')}
                  </button>
                </div>
                {fptnServers.length > 0 && (
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">{tr('Предпочитаемый сервер FPTN', 'FPTN server')}</span>
                    <Select
                      value={draft.fptnPreferredServer}
                      options={fptnServers.map((s) => ({
                        value: s.name,
                        label: `${s.name} (${s.host}:${s.port})`,
                      }))}
                      onChange={(val) => patchDraft({ fptnPreferredServer: val })}
                    />
                  </label>
                )}
                <div class="ty-wizard__row-2">
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">SNI</span>
                    <input
                      type="text"
                      class="ty-input"
                      value={draft.fptnSni}
                      onInput={(e) =>
                        patchDraft({ fptnSni: (e.currentTarget as HTMLInputElement).value })
                      }
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">{tr('Режим транспорта', 'Transport mode')}</span>
                    <Select
                      value={draft.fptnBypassMethod}
                      options={[
                        { value: 'obfuscation', label: 'Obfuscation' },
                        { value: 'sni_reality', label: 'SNI Reality' },
                        { value: 'none', label: 'Direct TLS' },
                      ]}
                      onChange={(val) => patchDraft({ fptnBypassMethod: val })}
                    />
                  </label>
                </div>
              </div>
            )}

            {draft.method === 'desync' && (
              <div class="ty-stack" style={{ gap: '10px' }}>
                <div class="ty-wizard__row-2">
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">{tr('Пресет десинхронизации', 'Desync preset')}</span>
                    <Select
                      value={draft.desyncPreset}
                      options={getDesyncPresets()}
                      onChange={(val) => patchDraft({ desyncPreset: val })}
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">{tr('Режим фрагментации', 'Fragmentation mode')}</span>
                    <Select
                      value={draft.desyncMode}
                      options={getDesyncModes()}
                      onChange={(val) => patchDraft({ desyncMode: val })}
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">Fake SNI</span>
                    <input
                      type="text"
                      class="ty-input"
                      value={draft.desyncFakeSni}
                      placeholder="www.google.com"
                      onInput={(e) =>
                        patchDraft({ desyncFakeSni: (e.currentTarget as HTMLInputElement).value })
                      }
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">{tr('Метод заголовков', 'Header method')}</span>
                    <Select
                      value={draft.desyncFooling}
                      options={getDesyncFoolingOptions()}
                      onChange={(val) => patchDraft({ desyncFooling: val })}
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">TTL</span>
                    <input
                      type="number"
                      class="ty-input tabnum"
                      value={String(draft.desyncTtl ?? '')}
                      placeholder="auto"
                      onInput={(e) =>
                        patchDraft({
                          desyncTtl: Number((e.currentTarget as HTMLInputElement).value) || undefined,
                        })
                      }
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">{tr('Повторы (repeats)', 'Repeats')}</span>
                    <input
                      type="number"
                      class="ty-input tabnum"
                      value={String(draft.desyncRepeats ?? '')}
                      placeholder="1"
                      onInput={(e) =>
                        patchDraft({
                          desyncRepeats: Number((e.currentTarget as HTMLInputElement).value) || undefined,
                        })
                      }
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">Split pos</span>
                    <input
                      type="text"
                      class="ty-input mono"
                      value={draft.desyncSplitPos ?? ''}
                      placeholder="1,midsld"
                      onInput={(e) =>
                        patchDraft({ desyncSplitPos: (e.currentTarget as HTMLInputElement).value })
                      }
                    />
                  </label>
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">SeqOvl</span>
                    <input
                      type="number"
                      class="ty-input tabnum"
                      value={String(draft.desyncSeqovl ?? '')}
                      placeholder="0"
                      onInput={(e) =>
                        patchDraft({
                          desyncSeqovl: Number((e.currentTarget as HTMLInputElement).value) || undefined,
                        })
                      }
                    />
                  </label>
                </div>
                <Switch
                  checked={Boolean(draft.desyncTlsrecFirst)}
                  onChange={(next) => patchDraft({ desyncTlsrecFirst: next })}
                  label={tr('Разделение TLS Record до фрагментации (tlsrec_first)', 'Split TLS Record first (tlsrec_first)')}
                />
                <ClientHelloPreview
                  sampleHost={draft.desyncFakeSni || 'www.google.com'}
                  mode={draft.desyncMode}
                  splitPos={draft.desyncSplitPos || '1,midsld'}
                  seqovl={draft.desyncSeqovl ?? 0}
                  tlsrecFirst={Boolean(draft.desyncTlsrecFirst)}
                />
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
                  <Switch
                    checked={draft.desyncQuicFake}
                    onChange={(next) => patchDraft({ desyncQuicFake: next })}
                    label={tr('Фрагментация QUIC Initial (UDP 443)', 'Fragment QUIC Initial (UDP 443)')}
                  />
                  {fuzzerAction}
                </div>
              </div>
            )}

            {draft.method === 'custom_proto' && (
              <div class="ty-stack" style={{ gap: '10px' }}>
                <label class="ty-wizard__field">
                  <span class="ty-wizard__label">{tr('Протокол / интерфейс', 'Protocol / interface')}</span>
                  <Select
                    value={draft.customProto}
                    options={CUSTOM_PROTO_LIST.map((item) => ({
                      value: item.id,
                      label: tr(item.labelRu, item.labelEn),
                    }))}
                    onChange={(val) => {
                      const found = CUSTOM_PROTO_LIST.find((p) => p.id === val);
                      patchDraft({
                        customProto: val,
                        customPort: found?.defaultPort ?? draft.customPort,
                      });
                    }}
                  />
                </label>

                {draft.customProto === 'interface' ? (
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">{tr('Имя интерфейса', 'Interface name')}</span>
                    <input
                      type="text"
                      class="ty-input"
                      value={draft.customInterfaceName}
                      placeholder="wg0 / awg0 / tun0"
                      onInput={(e) =>
                        patchDraft({
                          customInterfaceName: (e.currentTarget as HTMLInputElement).value,
                        })
                      }
                    />
                  </label>
                ) : draft.customProto === 'masque' ? (
                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">MASQUE URI</span>
                    <input
                      type="text"
                      class="ty-input mono"
                      data-custom-masque-uri
                      value={draft.customMasqueUri}
                      placeholder="masque://host:443/..."
                      onInput={(e) =>
                        patchDraft({
                          customMasqueUri: (e.currentTarget as HTMLInputElement).value,
                        })
                      }
                    />
                  </label>
                ) : draft.customProto === 'openvpn' ? (
                  <div class="ty-stack" style={{ gap: '8px' }}>
                    <div class="ty-row" style={{ justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap' }}>
                      <span class="ty-wizard__label">{tr('Конфигурация OpenVPN (.ovpn)', 'OpenVPN configuration (.ovpn)')}</span>
                      <label class="btn btn-sm" style={{ cursor: 'pointer' }}>
                        {tr('Загрузить .ovpn', 'Load .ovpn')}
                        <input
                          type="file"
                          accept=".ovpn,.conf,.txt"
                          data-wizard-ovpn-file="true"
                          hidden
                          onChange={(e) => {
                            const inp = e.currentTarget as HTMLInputElement;
                            const file = inp.files?.[0];
                            if (!file) return;
                            void file.text().then((text) => patchDraft({ customOpenvpnConfig: text }));
                            inp.value = '';
                          }}
                        />
                      </label>
                    </div>
                    <div class="ty-wizard__row-2">
                      <label class="ty-wizard__field">
                        <span class="ty-wizard__label">{tr('Сервер', 'Server')}</span>
                        <input type="text" class="ty-input" value={draft.customServer} onInput={(e) => patchDraft({ customServer: (e.currentTarget as HTMLInputElement).value })} />
                      </label>
                      <label class="ty-wizard__field">
                        <span class="ty-wizard__label">{tr('Порт', 'Port')}</span>
                        <input type="text" class="ty-input" value={draft.customPort} onInput={(e) => patchDraft({ customPort: (e.currentTarget as HTMLInputElement).value })} />
                      </label>
                      <label class="ty-wizard__field">
                        <span class="ty-wizard__label">{tr('Логин', 'Username')}</span>
                        <input type="text" class="ty-input" value={draft.customUsername} onInput={(e) => patchDraft({ customUsername: (e.currentTarget as HTMLInputElement).value })} />
                      </label>
                      <label class="ty-wizard__field">
                        <span class="ty-wizard__label">{tr('Пароль', 'Password')}</span>
                        <input type="password" class="ty-input" value={draft.customPassword} onInput={(e) => patchDraft({ customPassword: (e.currentTarget as HTMLInputElement).value })} />
                      </label>
                    </div>
                    <textarea
                      class="ty-textarea"
                      rows={5}
                      data-custom-openvpn-config
                      value={draft.customOpenvpnConfig}
                      placeholder="client\ndev tun\nremote ..."
                      onInput={(e) =>
                        patchDraft({
                          customOpenvpnConfig: (e.currentTarget as HTMLTextAreaElement).value,
                        })
                      }
                    />
                  </div>
                ) : draft.customProto === 'outbound_json' ? (
                    <label class="ty-wizard__field">
                      <span class="ty-wizard__label">{tr('JSON исходящего узла', 'Outbound JSON')}</span>
                      <textarea
                        class="ty-textarea"
                        rows={6}
                        value={draft.customJson}
                        placeholder='{"type": "vless", "server": "..."}'
                        onInput={(e) =>
                          patchDraft({ customJson: (e.currentTarget as HTMLTextAreaElement).value })
                        }
                      />
                    </label>
                ) : (
                  <div class="ty-wizard__row-2">
                    <label class="ty-wizard__field">
                      <span class="ty-wizard__label">{tr('Сервер', 'Server')}</span>
                      <input
                        type="text"
                        class="ty-input"
                        value={draft.customServer}
                        onInput={(e) =>
                          patchDraft({ customServer: (e.currentTarget as HTMLInputElement).value })
                        }
                      />
                    </label>
                    <label class="ty-wizard__field">
                      <span class="ty-wizard__label">{tr('Порт', 'Port')}</span>
                      <input
                        type="text"
                        class="ty-input"
                        value={draft.customPort}
                        onInput={(e) =>
                          patchDraft({ customPort: (e.currentTarget as HTMLInputElement).value })
                        }
                      />
                    </label>
                    <label class="ty-wizard__field">
                      <span class="ty-wizard__label">{tr('Пользователь', 'Username')}</span>
                      <input
                        type="text"
                        class="ty-input"
                        value={draft.customUsername}
                        onInput={(e) =>
                          patchDraft({
                            customUsername: (e.currentTarget as HTMLInputElement).value,
                          })
                        }
                      />
                    </label>
                    <label class="ty-wizard__field">
                      <span class="ty-wizard__label">{tr('Пароль / ключ', 'Password / key')}</span>
                      <input
                        type="password"
                        class="ty-input"
                        value={draft.customPassword}
                        onInput={(e) =>
                          patchDraft({
                            customPassword: (e.currentTarget as HTMLInputElement).value,
                          })
                        }
                      />
                    </label>
                    <label class="ty-wizard__field">
                      <span class="ty-wizard__label">SNI</span>
                      <input
                        type="text"
                        class="ty-input"
                        value={draft.customSni}
                        onInput={(e) =>
                          patchDraft({ customSni: (e.currentTarget as HTMLInputElement).value })
                        }
                      />
                    </label>
                    {draft.customProto === 'openconnect' && (
                      <label class="ty-wizard__field">
                        <span class="ty-wizard__label">{tr('Протокол', 'Protocol')}</span>
                        <Select
                          value={draft.customOpenconnectProtocol}
                          options={[
                            { value: 'anyconnect', label: 'AnyConnect' },
                            { value: 'gp', label: 'GlobalProtect' },
                            { value: 'nc', label: 'Juniper / Ivanti' },
                            { value: 'pulse', label: 'Pulse Secure' },
                          ]}
                          onChange={(val) => patchDraft({ customOpenconnectProtocol: val })}
                        />
                      </label>
                    )}
                    {draft.customProto === 'anytls' && (
                      <>
                        <label class="ty-wizard__field">
                          <span class="ty-wizard__label">ALPN</span>
                          <input type="text" class="ty-input mono" placeholder="h2,http/1.1" value={String(draft.customExtra?.anytls_alpn ?? '')} onInput={(e) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), anytls_alpn: (e.currentTarget as HTMLInputElement).value } })} />
                        </label>
                        <label class="ty-wizard__field">
                          <span class="ty-wizard__label">{tr('Схема заполнения (Padding)', 'Padding scheme')}</span>
                          <input type="text" class="ty-input mono" value={String(draft.customExtra?.anytls_padding_scheme ?? '')} onInput={(e) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), anytls_padding_scheme: (e.currentTarget as HTMLInputElement).value } })} />
                        </label>
                      </>
                    )}
                    {draft.customProto === 'naive' && (
                      <>
                        <label class="ty-wizard__field">
                          <span class="ty-wizard__label">QUIC</span>
                          <Select value={String(Boolean(draft.customExtra?.naive_quic))} options={[{ value: 'false', label: 'HTTP/2' }, { value: 'true', label: 'QUIC / HTTP/3' }]} onChange={(val) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), naive_quic: val === 'true' } })} />
                        </label>
                        <label class="ty-wizard__field">
                          <span class="ty-wizard__label">{tr('Управление перегрузкой', 'Congestion control')}</span>
                          <input type="text" class="ty-input mono" placeholder="bbr" value={String(draft.customExtra?.naive_quic_congestion_control ?? '')} onInput={(e) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), naive_quic_congestion_control: (e.currentTarget as HTMLInputElement).value } })} />
                        </label>
                      </>
                    )}
                    {draft.customProto === 'mieru' && (
                      <>
                        <label class="ty-wizard__field">
                          <span class="ty-wizard__label">{tr('Транспорт', 'Transport')}</span>
                          <Select value={String(draft.customExtra?.mieru_transport ?? 'TCP')} options={[{ value: 'TCP', label: 'TCP' }, { value: 'UDP', label: 'UDP' }]} onChange={(val) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), mieru_transport: val } })} />
                        </label>
                        <label class="ty-wizard__field">
                          <span class="ty-wizard__label">{tr('Мультиплексирование', 'Multiplexing')}</span>
                          <input type="text" class="ty-input mono" placeholder="MULTIPLEXING_LOW" value={String(draft.customExtra?.mieru_multiplexing ?? '')} onInput={(e) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), mieru_multiplexing: (e.currentTarget as HTMLInputElement).value } })} />
                        </label>
                      </>
                    )}
                    {draft.customProto === 'snell' && (
                      <>
                        <label class="ty-wizard__field">
                          <span class="ty-wizard__label">{tr('Версия Snell', 'Snell version')}</span>
                          <Select value={String(draft.customExtra?.snell_version ?? '4')} options={[{ value: '4', label: 'v4' }, { value: '5', label: 'v5' }, { value: '6', label: 'v6' }]} onChange={(val) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), snell_version: val } })} />
                        </label>
                        <label class="ty-wizard__field">
                          <span class="ty-wizard__label">{tr('Обфускация', 'Obfuscation')}</span>
                          <input type="text" class="ty-input mono" placeholder="http / tls" value={String(draft.customExtra?.snell_obfs ?? '')} onInput={(e) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), snell_obfs: (e.currentTarget as HTMLInputElement).value } })} />
                        </label>
                      </>
                    )}
                    {draft.customProto === 'trusttunnel' && (
                      <label class="ty-wizard__field">
                        <span class="ty-wizard__label">QUIC / HTTP/3</span>
                        <Select value={String(Boolean(draft.customExtra?.trusttunnel_quic))} options={[{ value: 'false', label: 'HTTP/2' }, { value: 'true', label: 'HTTP/3 QUIC' }]} onChange={(val) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), trusttunnel_quic: val === 'true' } })} />
                      </label>
                    )}
                    {draft.customProto === 'tewfai' && (
                      <>
                        <label class="ty-wizard__field">
                          <span class="ty-wizard__label">{tr('Транспорт', 'Transport')}</span>
                          <input type="text" class="ty-input mono" placeholder="auto / quic / h2" value={String(draft.customExtra?.tewfai_transport ?? '')} onInput={(e) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), tewfai_transport: (e.currentTarget as HTMLInputElement).value } })} />
                        </label>
                        <label class="ty-wizard__field">
                          <span class="ty-wizard__label">{tr('Профиль маскирования', 'Morph profile')}</span>
                          <input type="text" class="ty-input mono" value={String(draft.customExtra?.tewfai_morph_profile ?? '')} onInput={(e) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), tewfai_morph_profile: (e.currentTarget as HTMLInputElement).value } })} />
                        </label>
                      </>
                    )}
                    {draft.customProto === 'csqtt' && (
                      <>
                        <label class="ty-wizard__field">
                          <span class="ty-wizard__label">{tr('Хеши CSQTT', 'CSQTT hashes')}</span>
                          <input type="text" class="ty-input mono" value={String(draft.customExtra?.csqtt_hashes ?? '')} onInput={(e) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), csqtt_hashes: (e.currentTarget as HTMLInputElement).value } })} />
                        </label>
                        <label class="ty-wizard__field">
                          <span class="ty-wizard__label">{tr('Сервер TURN', 'TURN server')}</span>
                          <input type="text" class="ty-input mono" value={String(draft.customExtra?.csqtt_turn_server ?? '')} onInput={(e) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), csqtt_turn_server: (e.currentTarget as HTMLInputElement).value } })} />
                        </label>
                      </>
                    )}
                    {draft.customProto === 'shadowtls' && (
                      <label class="ty-wizard__field">
                        <span class="ty-wizard__label">{tr('Версия ShadowTLS', 'ShadowTLS version')}</span>
                        <Select value={String(draft.customExtra?.shadowtls_version ?? '3')} options={[{ value: '1', label: 'v1' }, { value: '2', label: 'v2' }, { value: '3', label: 'v3' }]} onChange={(val) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), shadowtls_version: Number(val) } })} />
                      </label>
                    )}
                    {draft.customProto === 'tailscale' && (
                      <>
                        <label class="ty-wizard__field">
                          <span class="ty-wizard__label">{tr('Выходной узел', 'Exit node')}</span>
                          <input type="text" class="ty-input mono" value={String(draft.customExtra?.tailscale_exit_node ?? '')} onInput={(e) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), tailscale_exit_node: (e.currentTarget as HTMLInputElement).value } })} />
                        </label>
                        <div class="ty-wizard__field">
                          <Switch checked={Boolean(draft.customExtra?.tailscale_accept_routes)} onChange={(next) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), tailscale_accept_routes: next } })} label={tr('Принимать маршруты', 'Accept routes')} />
                        </div>
                      </>
                    )}
                    {draft.customProto === 'tor' && (
                      <label class="ty-wizard__field">
                        <span class="ty-wizard__label">{tr('Мосты Tor', 'Tor bridges')}</span>
                        <input type="text" class="ty-input mono" placeholder="obfs4 ..." value={String(draft.customExtra?.tor_bridges ?? '')} onInput={(e) => patchDraft({ customExtra: { ...(draft.customExtra ?? {}), tor_bridges: (e.currentTarget as HTMLInputElement).value } })} />
                      </label>
                    )}
                  </div>
                )}
              </div>
            )}
          </div>
        </div>
      )}

      {draft.step === 3 && (
        <div class="ty-wizard__body">
          <div class="ty-wizard__panel">
            <div class="ty-wizard__section-title">
              {tr('Куда направить подключение', 'Where to route this connection')}
            </div>

            <div class="ty-wizard__pills">
              {existingSections.length > 0 && (
                <button
                  type="button"
                  class={`btn btn-sm${draft.targetMode === 'existing' ? ' btn-primary' : ''}`}
                  onClick={() => patchDraft({ targetMode: 'existing' })}
                >
                  {tr('В существующую секцию', 'Existing section')}
                </button>
              )}
              <button
                type="button"
                class={`btn btn-sm${draft.targetMode === 'new' ? ' btn-primary' : ''}`}
                onClick={() => patchDraft({ targetMode: 'new' })}
              >
                {tr('+ Новая секция', '+ New section')}
              </button>
              <button
                type="button"
                class={`btn btn-sm${draft.targetMode === 'pool_only' ? ' btn-primary' : ''}`}
                onClick={() => patchDraft({ targetMode: 'pool_only' })}
              >
                {tr('Только в пул подключений', 'Pool only')}
              </button>
            </div>

            {draft.targetMode === 'existing' && existingSections.length > 0 && (
              <div class="ty-stack" style={{ gap: '8px' }}>
                <label class="ty-wizard__field">
                  <span class="ty-wizard__label">{tr('Секция маршрутизации', 'Routing section')}</span>
                  <Select
                    value={draft.targetExistingSection}
                    options={existingSections.map((s) => ({
                      value: s.id,
                      label: `${s.label} (${s.id})`,
                    }))}
                    onChange={(val) => patchDraft({ targetExistingSection: val })}
                  />
                </label>
                <Switch
                  checked={draft.appendListsToExisting}
                  onChange={(next) => patchDraft({ appendListsToExisting: next })}
                  label={tr('Добавить выбранные списки .trs в эту секцию', 'Append selected .trs lists to this section')}
                />
              </div>
            )}

            {draft.targetMode === 'new' && (
              <label class="ty-wizard__field">
                <span class="ty-wizard__label">{tr('Название новой секции', 'New section name')}</span>
                <input
                  type="text"
                  class="ty-input"
                  data-wizard-section-name
                  value={draft.newSectionName}
                  placeholder="Main"
                  onInput={(e) =>
                    patchDraft({ newSectionName: (e.currentTarget as HTMLInputElement).value })
                  }
                />
              </label>
            )}

            {draft.targetMode !== 'pool_only' &&
              (draft.targetMode === 'new' || draft.appendListsToExisting) && (
                <div class="ty-stack" style={{ gap: '10px' }}>
                  <div class="ty-wizard__field">
                    <span class="ty-wizard__label">
                      {tr('Быстрые наборы сервисов (.trs)', 'Quick service presets (.trs)')}
                    </span>
                    <div class="ty-wizard__chip-grid">
                      {WIZARD_QUICK_PRESETS.slice(0, 4).map((p) => {
                        const presetLists = expandPresetListKeys(p.presetIds, p.individualLists);
                        return (
                          <button
                            key={p.id}
                            type="button"
                            class={`btn btn-sm${draft.selectedQuickPresetId === p.id ? ' btn-primary' : ''}`}
                            onClick={() =>
                              patchDraft({
                                selectedQuickPresetId: p.id,
                                selectedLists: presetLists,
                                enableDirectBypass: p.enableDirectGamesBypass,
                                directBypassLists: [...p.directBypassLists],
                              })
                            }
                          >
                            {tr(p.badgeRu, p.badgeEn)}
                          </button>
                        );
                      })}
                    </div>
                  </div>

                  <div class="ty-wizard__field">
                    <span class="ty-wizard__label">
                      {tr('Быстрые категории сервисов (.trs)', 'Quick service categories (.trs)')}
                    </span>
                    <div class="ty-wizard__chip-grid" data-wizard-traffic-presets>
                      {TRAFFIC_PRESETS.map((tp) => {
                        const allSelected = tp.lists.every((k) => draft.selectedLists.includes(k));
                        return (
                          <button
                            key={tp.id}
                            type="button"
                            data-traffic-preset={tp.id}
                            class={`btn btn-sm${allSelected ? ' btn-primary' : ''}`}
                            aria-pressed={allSelected}
                            onClick={() => {
                              setDraft((prev) => {
                                const hasAll = tp.lists.every((k) =>
                                  prev.selectedLists.includes(k),
                                );
                                const next = hasAll
                                  ? prev.selectedLists.filter((k) => !tp.lists.includes(k))
                                  : Array.from(new Set([...prev.selectedLists, ...tp.lists]));
                                return { ...prev, selectedLists: next };
                              });
                            }}
                          >
                            {tr(tp.labelRu, tp.labelEn)}
                          </button>
                        );
                      })}
                    </div>
                  </div>

                  <CommunityListPicker
                    values={draft.selectedLists}
                    onChange={(next) => patchDraft({ selectedLists: next })}
                  />

                  <label class="ty-wizard__field">
                    <span class="ty-wizard__label">
                      {tr('Дополнительные домены (по одному на строку)', 'Additional domains (one per line)')}
                    </span>
                    <textarea
                      class="ty-textarea"
                      rows={2}
                      value={draft.customDomainsText}
                      placeholder="example.com"
                      onInput={(e) =>
                        patchDraft({
                          customDomainsText: (e.currentTarget as HTMLTextAreaElement).value,
                        })
                      }
                    />
                  </label>

                  <div class="ty-wizard__field">
                    <Switch
                      checked={draft.enableDirectBypass}
                      onChange={(next) => patchDraft({ enableDirectBypass: next })}
                      label={tr('Прямой маршрут для банков РФ и игр', 'Direct route for RU banks and games')}
                    />
                    {draft.enableDirectBypass && (
                      <div class="ty-wizard__chip-grid" style={{ marginTop: '6px' }}>
                        {DIRECT_BYPASS_PRESETS.map((item) => {
                          const active = draft.directBypassLists.includes(item.key);
                          return (
                            <button
                              key={item.key}
                              type="button"
                              class={`btn btn-sm${active ? ' btn-primary' : ''}`}
                              onClick={() => toggleDirectBypassList(item.key)}
                            >
                              {tr(item.labelRu, item.labelEn)}
                            </button>
                          );
                        })}
                      </div>
                    )}
                  </div>
                </div>
              )}

            {canMethodUseUrlTest(draft.method) && (
              <Switch
                checked={draft.enableAutoUrlTest}
                onChange={(next) => patchDraft({ enableAutoUrlTest: next })}
                label={tr(
                  'Автовыбор самого быстрого узла (URLTest)',
                  'Auto-select fastest node (URLTest)',
                )}
              />
            )}

            <Switch
              checked={draft.enableAdBlockSection}
              onChange={(next) => patchDraft({ enableAdBlockSection: next })}
              label={tr(
                'Добавить секцию блокировки рекламы (HaGeZi Pro)',
                'Add ad-blocking section (HaGeZi Pro)',
              )}
            />

            <div class="ty-wizard__preview-box">
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
                <span class="ty-wizard__section-title">
                  {tr('Предпросмотр подключения', 'Connection preview')}
                </span>
                <button
                  type="button"
                  class="btn btn-sm btn-primary"
                  disabled={previewBusy}
                  onClick={() => void handlePreview()}
                >
                  {previewBusy
                    ? tr('Проверка...', 'Checking...')
                    : tr('Предпросмотр', 'Preview')}
                </button>
              </div>

              {previewError && (
                <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '6px 8px' }}>
                  {previewError}
                </div>
              )}

              {previewResult && (
                <div class="ty-stack" style={{ gap: '6px', fontSize: '12px' }}>
                  <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap', alignItems: 'center' }}>
                    <span class={`badge ${previewResult.ok ? 'badge-ok' : 'badge-warn'}`}>
                      {tr(`Принято: ${previewResult.accepted}`, `Accepted: ${previewResult.accepted}`)}
                    </span>
                    <span class="badge badge-off">
                      {tr(`Пропущено: ${previewResult.skipped}`, `Skipped: ${previewResult.skipped}`)}
                    </span>
                    {previewResult.title && <strong>{previewResult.title}</strong>}
                  </div>
                  {previewResult.countries.length > 0 && (
                    <div class="ty-wizard__chip-grid">
                      {previewResult.countries.map((c) => (
                        <span key={c.code} class="badge badge-proto">
                          {c.code}: {c.count}
                        </span>
                      ))}
                    </div>
                  )}
                  {previewResult.protocols.length > 0 && (
                    <div class="ty-wizard__chip-grid">
                      {previewResult.protocols.map((p) => (
                        <span key={p.proto} class="badge badge-proto">
                          {p.proto}: {p.count}
                        </span>
                      ))}
                    </div>
                  )}
                </div>
              )}

              {!previewResult && !previewError && (
                <span class="ty-muted" style={{ fontSize: '12px' }}>
                  {tr(
                    'Нажмите «Предпросмотр», чтобы проверить подписку или ссылки перед применением.',
                    'Click Preview to parse the subscription or links before applying.',
                  )}
                </span>
              )}
            </div>

            {draft.targetMode !== 'pool_only' && (
              <div class="ty-wizard__field">
                <span class="ty-wizard__label">
                  {tr('Наборы правил', 'Rule sets')}: {draft.selectedLists.length}
                </span>
                <div class="ty-wizard__chip-grid">
                  {draft.selectedLists.slice(0, 12).map((key) => (
                    <button
                      key={key}
                      type="button"
                      class="btn btn-sm"
                      onClick={() => toggleTrafficPreset([key])}
                    >
                      {key}.trs
                    </button>
                  ))}
                  {draft.selectedLists.length > 12 && (
                    <span class="badge badge-off">+{draft.selectedLists.length - 12}</span>
                  )}
                </div>
              </div>
            )}
          </div>
        </div>
      )}

      {draft.step === 4 && (
        <div class="ty-wizard__body">
          <div class="ty-wizard__panel">
            <div class="ty-wizard__section-title">
              {tr('1. Основной DNS роутера', '1. Primary router DNS')}
            </div>
            <div class="tachyon-wizard__dns-presets-grid">
              {WIZARD_GLOBAL_DNS_PRESETS.map((preset) => {
                const isAuto = preset.id === 'autotune';
                let desc = tr(preset.descRu, preset.descEn);
                let badge = preset.badge;
                if (isAuto) {
                  if (dnsBenchBusy) {
                    desc = dnsBenchProgress?.server
                      ? tr(
                          `Проверка ${dnsBenchProgress.server} (${dnsBenchProgress.pct}%)`,
                          `Testing ${dnsBenchProgress.server} (${dnsBenchProgress.pct}%)`,
                        )
                      : tr('Замер задержки DNS-серверов...', 'Benchmarking DNS servers...');
                    badge = dnsBenchProgress ? `${dnsBenchProgress.pct}%` : '...';
                  } else if (dnsBenchError) {
                    desc = dnsBenchError;
                    badge = tr('Ошибка', 'Error');
                  } else if (dnsBenchResult) {
                    desc = `${dnsBenchResult.dnsType.toUpperCase()}: ${dnsBenchResult.servers.join(', ')}${dnsBenchResult.latencyMs > 0 ? ` (${dnsBenchResult.latencyMs} мс)` : ''}`;
                    badge = tr('Замерить', 'Re-test');
                  }
                }
                return (
                  <button
                    key={preset.id}
                    type="button"
                    data-wizard-dns={preset.id}
                    class={`ty-wizard__dns-card${draft.globalDnsPreset === preset.id ? ' is-active' : ''}`}
                    onClick={() => {
                      if (isAuto && !dnsBenchBusy) {
                        void handleRunDnsBenchmark();
                        return;
                      }
                      patchDraft({ globalDnsPreset: preset.id });
                    }}
                  >
                    <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '6px' }}>
                      <strong style={{ fontSize: '12px' }}>{tr(preset.shortRu, preset.shortEn)}</strong>
                      <span class="badge badge-proto">{badge}</span>
                    </div>
                    <span class="ty-muted" style={{ fontSize: '11px' }}>
                      {desc}
                    </span>
                  </button>
                );
              })}
            </div>

            {dnsBenchResult && (
              <div class="tachyon-wizard__dns-rec-card">
                <div style={{ fontWeight: 600, fontSize: '12.5px' }}>{tr('Рекомендованная схема DNS по замеру', 'Recommended DNS configuration')}</div>
                <div class="tachyon-wizard__dns-rec-grid">
                  {([
                    [tr('Основной', 'Primary'), dnsBenchResult.servers[0] || dnsBenchResult.label, dnsBenchResult.latencyMs > 0 ? `${dnsBenchResult.latencyMs} ms` : dnsBenchResult.dnsType.toUpperCase(), true],
                    [tr('Резервный', 'Backup'), dnsBenchResult.servers[1] || '1.1.1.1', dnsBenchResult.dnsType.toUpperCase(), false],
                    ['Bootstrap', dnsBenchResult.bootstrap || '77.88.8.8', 'UDP/53', false],
                  ] as const).map(([lbl, val, sub, win]) => (
                    <div key={lbl} class={`tachyon-wizard__dns-srv-chip${win ? ' is-winner' : ''}`}>
                      <span class="ty-wizard__summary-k">{lbl}</span>
                      <strong class="mono" style={{ fontSize: '11.5px' }}>{val}</strong>
                      <span class="ty-muted tabnum" style={{ fontSize: '10.5px' }}>{sub}</span>
                    </div>
                  ))}
                </div>
                {dnsBenchResult.servers.length > 0 && (
                  <div class="tachyon-wizard__dns-top-grid">
                    {dnsBenchResult.servers.slice(0, 4).map((srv, idx) => (
                      <div key={srv} class={`tachyon-wizard__dns-srv-chip${idx === 0 ? ' is-winner' : ''}`}>
                        <strong class="mono" style={{ fontSize: '11px' }}>{srv}</strong>
                        <span class="ty-muted" style={{ fontSize: '10.5px' }}>#{idx + 1} · {dnsBenchResult.dnsType.toUpperCase()}</span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {draft.globalDnsPreset === 'custom' && (
              <div class="ty-wizard__row-2" style={{ marginTop: '8px' }}>
                <label class="ty-wizard__field">
                  <span class="ty-wizard__label">{tr('Протокол DNS', 'DNS Protocol')}</span>
                  <Select
                    value={draft.customGlobalDnsType}
                    options={[
                      { value: 'udp', label: 'UDP (порт 53)' },
                      { value: 'doh', label: 'DNS over HTTPS (DoH)' },
                      { value: 'dot', label: 'DNS over TLS (DoT)' },
                    ]}
                    onChange={(val) =>
                      patchDraft({
                        customGlobalDnsType: (val as 'udp' | 'doh' | 'dot') || 'doh',
                      })
                    }
                  />
                </label>
                <label class="ty-wizard__field">
                  <span class="ty-wizard__label">{tr('Адрес DNS-сервера', 'DNS server address')}</span>
                  <input
                    type="text"
                    class="ty-input"
                    data-wizard-custom-dns
                    placeholder="77.88.8.8, 1.1.1.1 или https://..."
                    value={draft.customGlobalDnsServer}
                    onInput={(e) =>
                      patchDraft({
                        customGlobalDnsServer: (e.currentTarget as HTMLInputElement).value,
                      })
                    }
                  />
                </label>
              </div>
            )}

            {draft.targetMode !== 'pool_only' && (
              <div style={{ marginTop: '8px' }}>
                <Switch
                  checked={draft.enableDnsDetour}
                  onChange={(next) => patchDraft({ enableDnsDetour: next })}
                  label={tr(
                    'Направлять DNS-запросы через этот туннель (DNS Detour)',
                    'Route DNS queries through this tunnel (DNS Detour)',
                  )}
                />
              </div>
            )}

            <div class="ty-wizard__field" style={{ marginTop: '8px' }}>
              <span class="ty-wizard__label">{tr('Режим работы IPv6', 'IPv6 Mode')}</span>
              <div class="ty-row" style={{ gap: '6px', marginBottom: '4px', flexWrap: 'wrap' }}>
                <span class={`badge ${asBool((statusInfo as JsonRecord).wan6_up ?? sysInfo.wan6_ip, false) ? 'badge-ok' : 'badge-off'}`} data-wizard-wan6-pill>
                  WAN6: {asBool((statusInfo as JsonRecord).wan6_up ?? sysInfo.wan6_ip, false) ? tr('активен', 'active') : tr('нет', 'off')}
                </span>
                <span class="badge badge-proto" data-wizard-fakeipv6-pill>
                  FakeIPv6: {asString((statusInfo as JsonRecord).fakeip_ipv6_range ?? (store?.settings as JsonRecord | undefined)?.fakeip_ipv6_range, 'fdfe:dcba:9876::/48')}
                </span>
              </div>
              <Select
                value={draft.ipv6Mode}
                options={[
                  { value: 'auto', label: tr('Авто (по наличию WAN6)', 'Auto (detect WAN6)') },
                  { value: 'off', label: tr('Выключен (только IPv4)', 'Disabled (IPv4 only)') },
                  { value: 'dual_stack', label: tr('Dual-Stack (IPv4 + IPv6)', 'Dual-Stack (IPv4 + IPv6)') },
                  { value: 'tunnel_over_v4', label: tr('Туннель IPv6 поверх IPv4', 'IPv6 tunnel over IPv4') },
                ]}
                onChange={(val) =>
                  patchDraft({
                    ipv6Mode: val as 'off' | 'auto' | 'dual_stack' | 'tunnel_over_v4',
                  })
                }
              />
            </div>

            <div class="ty-wizard__row-2" style={{ marginTop: '8px' }}>
              <label class="ty-wizard__field">
                <span class="ty-wizard__label">{tr('Приоритет DNS IPv4/IPv6', 'DNS IPv4/IPv6 Priority')}</span>
                <Select
                  value={draft.wizardDnsStrategy ?? 'prefer_ipv4'}
                  options={[
                    { value: 'prefer_ipv4', label: tr('Предпочитать IPv4', 'Prefer IPv4') },
                    { value: 'prefer_ipv6', label: tr('Предпочитать IPv6', 'Prefer IPv6') },
                    { value: 'ipv4_only', label: tr('Только IPv4', 'IPv4 only') },
                    { value: 'ipv6_only', label: tr('Только IPv6', 'IPv6 only') },
                  ]}
                  onChange={(val) =>
                    patchDraft({
                      wizardDnsStrategy: val as 'prefer_ipv4' | 'prefer_ipv6' | 'ipv4_only' | 'ipv6_only',
                    })
                  }
                />
              </label>
              <div class="ty-wizard__field" style={{ justifyContent: 'flex-end' }}>
                <Switch
                  checked={draft.wizardIpv6LeakGuard !== false}
                  onChange={(next) => patchDraft({ wizardIpv6LeakGuard: next })}
                  label={tr('Защита от утечек IPv6 (Leak Guard)', 'IPv6 Leak Guard')}
                />
              </div>
            </div>

            {(draft.wizardDnsStrategy === 'prefer_ipv6' || draft.wizardDnsStrategy === 'ipv6_only') && (
              <div class="tachyon-auth-warn" role="status" style={{ marginTop: '6px' }}>
                {tr(
                  'При выборе приоритета IPv6 запросы AAAA будут использоваться в первую очередь — убедитесь, что провайдер и туннель поддерживают IPv6.',
                  'With IPv6 DNS priority enabled, AAAA responses are preferred — ensure your ISP and tunnel support IPv6.',
                )}
              </div>
            )}

            {draft.enableDirectBypass && (
              <div class="ty-stack" style={{ gap: '6px', marginTop: '8px' }}>
                <label class="ty-wizard__field">
                  <span class="ty-wizard__label">{tr('DNS для прямого маршрута (Direct)', 'Direct Route DNS Preset')}</span>
                  <Select
                    value={draft.directBypassDnsPreset ?? 'yandex_udp'}
                    options={[
                      { value: 'yandex_udp', label: tr('Яндекс UDP (77.88.8.8)', 'Yandex UDP (77.88.8.8)') },
                      { value: 'yandex_dot', label: tr('Яндекс DoT', 'Yandex DoT') },
                      { value: 'yandex_doh', label: tr('Яндекс DoH', 'Yandex DoH') },
                      { value: 'adguard_udp', label: tr('AdGuard UDP', 'AdGuard UDP') },
                      { value: 'custom', label: tr('Свой', 'Custom') },
                    ]}
                    onChange={(val) =>
                      patchDraft({
                        directBypassDnsPreset: val as 'yandex_udp' | 'yandex_dot' | 'yandex_doh' | 'adguard_udp' | 'custom',
                      })
                    }
                  />
                </label>
                {draft.directBypassDnsPreset === 'custom' && (
                  <input
                    type="text"
                    class="ty-input mono"
                    placeholder="77.88.8.8"
                    value={draft.directBypassCustomDns ?? ''}
                    onInput={(e) =>
                      patchDraft({ directBypassCustomDns: (e.currentTarget as HTMLInputElement).value })
                    }
                  />
                )}
                {draft.directBypassLists.includes('ru_whitelist') &&
                  draft.directBypassLists.includes('ru_only_inside') && (
                    <div class="tachyon-auth-warn" role="status" data-wizard-subsumption-warn>
                      {tr(
                        'Список ru_whitelist уже включает значительную часть доменов из ru_only_inside.',
                        'ru_whitelist already subsumes most domains from ru_only_inside.',
                      )}
                    </div>
                  )}
              </div>
            )}
          </div>

          <div class="ty-wizard__panel">
            <div class="ty-wizard__section-title">
              {tr('2. Сводка перед применением', '2. Summary before apply')}
            </div>
            <div class="ty-wizard__summary-grid">
              <div class="ty-wizard__summary-item">
                <span class="ty-wizard__summary-k">{tr('Подключение', 'Connection')}</span>
                <span class="ty-wizard__summary-v">{resolveWizardSourceName(draft)}</span>
              </div>
              <div class="ty-wizard__summary-item">
                <span class="ty-wizard__summary-k">{tr('Тип', 'Type')}</span>
                <span class="ty-wizard__summary-v">{resolveWizardSourceType(draft)}</span>
              </div>
              <div class="ty-wizard__summary-item">
                <span class="ty-wizard__summary-k">{tr('Маршрутизация', 'Routing target')}</span>
                <span class="ty-wizard__summary-v">
                  {draft.targetMode === 'pool_only'
                    ? tr('Только в пул', 'Pool only')
                    : draft.targetMode === 'existing'
                      ? draft.targetExistingSection
                      : draft.newSectionName || 'Main'}
                </span>
              </div>
              <div class="ty-wizard__summary-item">
                <span class="ty-wizard__summary-k">{tr('Балансировщик URLTest', 'URLTest balancer')}</span>
                <span class="ty-wizard__summary-v">
                  {draft.enableAutoUrlTest && canMethodUseUrlTest(draft.method)
                    ? tr('Включён', 'Enabled')
                    : tr('Отключён', 'Disabled')}
                </span>
              </div>
              <div class="ty-wizard__summary-item">
                <span class="ty-wizard__summary-k">DNS</span>
                <span class="ty-wizard__summary-v">
                  {tr(selectedDnsPreset.shortRu, selectedDnsPreset.shortEn)}
                </span>
              </div>
              <div class="ty-wizard__summary-item">
                <span class="ty-wizard__summary-k">{tr('Предпросмотр узлов', 'Previewed nodes')}</span>
                <span class="ty-wizard__summary-v">
                  {previewResult ? String(previewResult.accepted) : '—'}
                </span>
              </div>
            </div>

            {draft.targetMode !== 'pool_only' && trsUrlsPreview.length > 0 && (
              <div class="ty-wizard__field">
                <span class="ty-wizard__label">
                  {tr('Списки правил (.trs)', 'Rule-set lists (.trs)')} ({trsUrlsPreview.length})
                </span>
                <pre class="ty-wizard__code-list">{trsUrlsPreview.join('\n')}</pre>
              </div>
            )}

            {draft.method === 'amnezia_premium' && (
              <div class="ty-muted" style={{ fontSize: '12px' }}>
                {tr(
                  `Выбранные страны Amnezia Premium: ${draft.amneziaPremiumCountries.slice(0, 3).join(', ') || 'авто (до 3)'}`,
                  `Selected Amnezia Premium countries: ${draft.amneziaPremiumCountries.slice(0, 3).join(', ') || 'auto (max 3)'}`,
                )}
              </div>
            )}
          </div>
        </div>
      )}

      <div class="tachyon-wizard__footer">
        <div class="ty-wizard__footer-left">
          {draft.step > 1 && (
            <button type="button" class="btn" disabled={applyBusy} onClick={handleBack}>
              {tr('← Назад', '← Back')}
            </button>
          )}
        </div>
        <div class="tachyon-wizard__footer-right">
          <button type="button" class="btn" disabled={applyBusy} onClick={() => closeModal(modalId)}>
            {tr('Отмена', 'Cancel')}
          </button>
          {draft.step < 4 ? (
            <button type="button" class="btn btn-primary" onClick={handleNext}>
              {tr('Далее →', 'Next →')}
            </button>
          ) : (
            <>
              <button
                type="button"
                class="btn"
                disabled={applyBusy}
                data-wizard-save-only="true"
                onClick={() => void handleApply(true)}
              >
                {tr('Создать (в черновик)', 'Create (draft)')}
              </button>
              <button
                type="button"
                class="btn btn-primary"
                disabled={applyBusy}
                onClick={() => void handleApply(false)}
              >
                {applyBusy
                  ? tr('Применение...', 'Applying...')
                  : tr('Создать и применить', 'Create & apply')}
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

export function openConnectionWizardModal(opts?: { onApplied?: () => void }): void {
  const modalId = 'connection-wizard';
  openModal({
    id: modalId,
    title: tr('Мастер подключения Tachyon', 'Tachyon Connection Wizard'),
    size: 'xl',
    content: <ConnectionWizardContent modalId={modalId} onApplied={opts?.onApplied} />,
  });
}

export default ConnectionWizardContent;
