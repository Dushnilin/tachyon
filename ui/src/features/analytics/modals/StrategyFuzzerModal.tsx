/* @tachyon-full-only:start */
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import {
  IconCheck,
  IconClock,
  IconGlobe,
  IconList,
  IconPlus,
  IconShield,
  IconSparkles,
  IconCircleStop,
  IconWrench,
  IconZap,
} from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { appStore } from '../../../store/appStore';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import { asArray, asBool, asNumber, asRecord, asString, extractErrorMessage } from '../helpers';
import {
  FuzzerAiRagTab,
  FuzzerCustomStrategiesTab,
  FuzzerHistoryTab,
  FuzzerPatternsTab,
  FuzzerScoreboardTab,
} from './FuzzerExtraTabs';
import { FuzzerPathInspectorTab } from './FuzzerPathInspectorTab';
import {
  buildFuzzerApplyDevicePayload,
  DEFAULT_DESYNC_PATTERNS,
  FALLBACK_DEVICE_PROFILES,
  inferDeviceProfileFromClient,
  normalizeCustomTargetsInput,
  resolveEffectiveDeviceProfile,
  targetSuiteOptions,
  type FuzzerDeviceProfile,
  type FuzzerModalOptions,
  type FuzzerPatternsConfig,
  type FuzzerRuleSection,
  type FuzzerStrategyResult,
  type FuzzerTabId,
  type SelectedLanDeviceForFuzzer,
} from './fuzzerTypes';
import { loadLanClientsForModal, type LanClientItem } from './lanClientsHelper';

function readRuleSections(): FuzzerRuleSection[] {
  const sections = asArray(appStore.getState().store?.sections);
  return sections.map((entry, idx) => {
    const rec = asRecord(entry);
    const id = asString(rec.id, asString(rec.name, `section_${idx + 1}`));
    const domains = asArray(rec.domains ?? rec.custom_domains)
      .map((d) => asString(d).trim())
      .filter(Boolean);
    return {
      id,
      label: asString(rec.label, asString(rec.name, id)),
      action: asString(rec.action, asString(rec.mode)),
      domains,
    };
  });
}

function parsePatterns(raw: unknown): FuzzerPatternsConfig {
  const root = asRecord(raw);
  const p = asRecord(root.patterns ?? root);
  const ds = asRecord(p.desync);
  return {
    desync: {
      modes: asArray(ds.modes).length ? asArray(ds.modes).map(String) : [...DEFAULT_DESYNC_PATTERNS.modes],
      split_poses: asArray(ds.split_poses).length
        ? (asArray(ds.split_poses) as Array<string | number>)
        : [...DEFAULT_DESYNC_PATTERNS.split_poses],
      fake_ttls: asArray(ds.fake_ttls).length
        ? asArray(ds.fake_ttls).map((v) => asNumber(v, 3))
        : [...DEFAULT_DESYNC_PATTERNS.fake_ttls],
      fake_snis: asArray(ds.fake_snis).length
        ? asArray(ds.fake_snis).map(String)
        : [...DEFAULT_DESYNC_PATTERNS.fake_snis],
      repeats: asArray(ds.repeats).length
        ? asArray(ds.repeats).map((v) => asNumber(v, 1))
        : [...DEFAULT_DESYNC_PATTERNS.repeats],
      split_delays: asArray(ds.split_delays).length
        ? asArray(ds.split_delays).map((v) => asNumber(v, 1))
        : [...DEFAULT_DESYNC_PATTERNS.split_delays],
      udp_fakes: asArray(ds.udp_fakes).length
        ? asArray(ds.udp_fakes).map((v) => asBool(v, false))
        : [...DEFAULT_DESYNC_PATTERNS.udp_fakes],
    },
    custom_strategies: asArray(p.custom_strategies).map((c) => {
      const cr = asRecord(c);
      return {
        name: asString(cr.name),
        args: asString(cr.args),
        engine: asString(cr.engine, 'desync'),
      };
    }),
  };
}

function parseDpiBanner(det: Record<string, unknown>, rawDiag: unknown) {
  const filterDiagnosis = rawDiag && typeof rawDiag === 'object' ? asRecord(rawDiag) : null;
  if (!asString(det.type) && !filterDiagnosis) return null;
  return {
    type: asString(det.type, 'unknown'),
    confidence: asNumber(det.confidence, 0),
    summary: asString(det.summary, asString(det.description, asString(det.details))),
    filterDiagnosis,
  };
}

function parseResults(raw: unknown): FuzzerStrategyResult[] {
  return asArray(raw).map((entry, idx) => {
    const r = asRecord(entry);
    const subProbes = asArray(r.sub_probes).map((sp) => {
      const sr = asRecord(sp);
      return {
        target_name: asString(sr.target_name, asString(sr.name)),
        success: asBool(sr.success, false),
        ttfb_ms: asNumber(sr.ttfb_ms, 0),
        error: asString(sr.error),
      };
    });
    return {
      id: asString(r.id, asString(r.preset, `strat-${idx}`)),
      name: asString(r.name, asString(r.label, asString(r.preset, `Strategy ${idx + 1}`))),
      engine: asString(r.engine, 'desync'),
      args: asString(r.args, asString(r.preset)),
      success: asBool(r.success, false),
      ttfb_ms: asNumber(r.ttfb_ms, asNumber(r.latency_ms, 0)),
      jitter_ms: r.jitter_ms !== undefined ? asNumber(r.jitter_ms, 0) : undefined,
      speed_kbps: asNumber(r.speed_kbps, 0),
      data_bytes: r.data_bytes !== undefined ? asNumber(r.data_bytes, 0) : undefined,
      score: asNumber(r.score, 0),
      passed_endpoints: r.passed_endpoints !== undefined ? asNumber(r.passed_endpoints, 0) : undefined,
      total_endpoints: r.total_endpoints !== undefined ? asNumber(r.total_endpoints, 0) : undefined,
      sub_probes: subProbes,
      error: asString(r.error),
    };
  });
}

export function StrategyFuzzerModalContent({
  modalId,
  options,
}: {
  modalId: string;
  options: FuzzerModalOptions;
}) {
  const rules = useMemo(() => readRuleSections(), []);
  const suites = useMemo(() => targetSuiteOptions(), []);
  const bootSys = asRecord(appStore.getState().bootstrap?.system);
  const coreInstalled =
    bootSys.tachyon_core_installed !== false &&
    bootSys.core_installed !== false;

  const [activeTab, setActiveTab] = useState<FuzzerTabId>('benchmark');
  const [mode, setMode] = useState('presets');
  const [timeoutSecs, setTimeoutSecs] = useState(2700);
  const [deviceProfiles, setDeviceProfiles] = useState<FuzzerDeviceProfile[]>([...FALLBACK_DEVICE_PROFILES]);
  const [selectedDeviceProfile, setSelectedDeviceProfile] = useState('auto');
  const [lanClients, setLanClients] = useState<LanClientItem[]>([]);
  const [selectedDevices, setSelectedDevices] = useState<SelectedLanDeviceForFuzzer[]>([]);
  const preferredSection = useMemo(
    () =>
      options.initialRuleSection ??
      rules.find((r) => (r.action || '').toLowerCase() === 'desync')?.id ??
      rules[0]?.id ??
      '',
    [options.initialRuleSection, rules],
  );
  const [selectedRuleSection, setSelectedRuleSection] = useState(preferredSection);
  const [selectedTargets, setSelectedTargets] = useState<string[]>(
    options.initialCustomDomains?.length ? ['custom'] : ['youtube_suite'],
  );
  const [customUrl, setCustomUrl] = useState(options.initialCustomDomains?.join('\n') ?? '');
  const [autoApply, setAutoApply] = useState(false);

  const [running, setRunning] = useState(false);
  const [progressPct, setProgressPct] = useState(0);
  const [statusText, setStatusText] = useState('');
  const [currentStrategy, setCurrentStrategy] = useState('');
  const [dpiBanner, setDpiBanner] = useState<{
    type: string;
    confidence: number;
    summary: string;
    filterDiagnosis?: Record<string, unknown> | null;
  } | null>(null);
  const [results, setResults] = useState<FuzzerStrategyResult[]>([]);
  const [bestStrategy, setBestStrategy] = useState<FuzzerStrategyResult | null>(null);
  const [filterMode, setFilterMode] = useState<'all' | 'success' | 'fast'>('all');
  const [error, setError] = useState('');

  const [patterns, setPatterns] = useState<FuzzerPatternsConfig>({
    desync: { ...DEFAULT_DESYNC_PATTERNS },
    custom_strategies: [],
  });
  const [aiBusy, setAiBusy] = useState(false);
  const [aiAnalysis, setAiAnalysis] = useState('');

  const pollTimerRef = useRef<number | null>(null);
  const isPollingRef = useRef(false);
  const mountedRef = useRef(true);
  const autoAppliedJobRef = useRef<string | null>(null);
  const stoppedManuallyRef = useRef(false);

  const stopPolling = () => {
    if (pollTimerRef.current !== null) {
      window.clearInterval(pollTimerRef.current);
      pollTimerRef.current = null;
    }
  };

  const applyStrategy = async (item: FuzzerStrategyResult) => {
    if (options.onApplyStrategy) {
      await options.onApplyStrategy(item.engine || 'desync', item.args, item);
      showToast(tr(`Стратегия применена: ${item.name}`, `Strategy applied: ${item.name}`), 'success');
      return;
    }
    try {
      if (selectedDevices.length > 0) {
        const payload = buildFuzzerApplyDevicePayload({
          args: item.args,
          selectedProfile: selectedDeviceProfile,
          selectedDevices,
          target: selectedTargets.join(','),
          baseSectionId: selectedRuleSection,
          strategyName: item.name,
        });
        const res = asRecord(await endpoints.fuzzer.applyDevice(payload));
        if (res.success === false || res.ok === false) {
          throw new Error(asString(res.error, tr('Не удалось применить стратегию', 'Failed to apply strategy')));
        }
        showToast(
          tr(`Применено "${item.name}" для ${payload.device_label}`, `Applied "${item.name}" -> ${payload.device_label}`),
          'success',
        );
      } else {
        const res = asRecord(
          await endpoints.fuzzer.apply({
            engine: item.engine || 'desync',
            args: item.args,
            target_rule: selectedRuleSection,
          }),
        );
        if (res.success === false || res.ok === false) {
          throw new Error(asString(res.error, tr('Не удалось применить стратегию', 'Failed to apply strategy')));
        }
        showToast(
          tr(`Применено "${item.name}"`, `Applied "${item.name}"`),
          'success',
        );
      }
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось применить стратегию', 'Failed to apply strategy')),
        'error',
      );
    }
  };

  const pollStatus = async () => {
    if (!mountedRef.current || isPollingRef.current) return;
    isPollingRef.current = true;
    try {
      const data = asRecord(await endpoints.fuzzer.status());
      if (!mountedRef.current) return;
      const isRun = asBool(data.running, false);
      setRunning(isRun);
      const pct = Math.max(0, Math.min(100, asNumber(data.progress_pct, asNumber(data.progress, 0))));
      setProgressPct(pct);
      let currentLabel = '';
      if (data.current_strategy && typeof data.current_strategy === 'object') {
        const cs = asRecord(data.current_strategy);
        const csName = asString(cs.name, asString(cs.id));
        const csArgs = asString(cs.args);
        currentLabel = csName && csArgs ? `${csName} (${csArgs})` : csName || csArgs;
      } else {
        currentLabel = asString(data.current_strategy);
      }
      setCurrentStrategy(currentLabel);
      setStatusText(
        asString(
          data.phase,
          asString(data.status, isRun ? tr('Выполняется...', 'Running...') : ''),
        ),
      );
      const errStr = asString(data.error);
      if (errStr) setError(errStr);

      const det = asRecord(data.dpi_detection);
      const nextBanner = parseDpiBanner(det, data.filter_diagnosis ?? det.filter_diagnosis);
      if (nextBanner) setDpiBanner(nextBanner);

      const parsedRows = parseResults(data.results ?? data.strategies);
      if (parsedRows.length > 0) setResults(parsedRows);

      const bestRec = data.best_strategy ? asRecord(data.best_strategy) : null;
      const bestItem = bestRec && asString(bestRec.args)
        ? parseResults([bestRec])[0]
        : parsedRows.find((r) => r.success) ?? null;
      setBestStrategy(bestItem);

      if (!isRun) {
        stopPolling();
        const jobId = asString(data.job_id);
        if (
          autoApply &&
          !stoppedManuallyRef.current &&
          !options.onApplyStrategy &&
          pct === 100 &&
          !asBool(data.aborted, false) &&
          !errStr &&
          bestItem &&
          jobId &&
          autoAppliedJobRef.current !== jobId
        ) {
          autoAppliedJobRef.current = jobId;
          try {
            if (selectedDevices.length > 0) {
              await endpoints.fuzzer.applyDevice(
                buildFuzzerApplyDevicePayload({
                  args: bestItem.args,
                  selectedProfile: selectedDeviceProfile,
                  selectedDevices,
                  target: selectedTargets.join(','),
                  baseSectionId: selectedRuleSection,
                  strategyName: bestItem.name,
                }),
              );
            } else {
              await endpoints.fuzzer.autoApply({ target_rule: selectedRuleSection });
            }
            showToast(
              tr(`Автоприменена лучшая стратегия: ${bestItem.name}`, `Auto-applied best strategy: ${bestItem.name}`),
              'success',
            );
          } catch (err) {
            showToast(extractErrorMessage(err, tr('Ошибка автоприменения', 'Auto-apply failed')), 'error');
          }
        }
      }
    } catch {
      // Transient polling errors are retried on the next tick.
    } finally {
      isPollingRef.current = false;
    }
  };

  useEffect(() => {
    mountedRef.current = true;
    void endpoints.fuzzer.strategies().catch(() => undefined);
    void endpoints.fuzzer
      .patterns()
      .then((res) => {
        if (mountedRef.current) setPatterns(parsePatterns(res));
      })
      .catch(() => undefined);
    void endpoints.fuzzer
      .deviceProfiles()
      .then((res) => {
        if (!mountedRef.current) return;
        const profs = asArray(asRecord(res).profiles ?? res).map((p) => {
          const pr = asRecord(p);
          return {
            id: asString(pr.id),
            name: asString(pr.name, asString(pr.name_en, asString(pr.id))),
            name_en: asString(pr.name_en),
            quic_policy: asString(pr.quic_policy),
            description: asString(pr.description),
          };
        }).filter((p) => p.id);
        if (profs.length > 0) setDeviceProfiles(profs);
      })
      .catch(() => undefined);
    void loadLanClientsForModal()
      .then((list) => {
        if (mountedRef.current) setLanClients(list);
      })
      .catch(() => undefined);
    void pollStatus();

    return () => {
      mountedRef.current = false;
      stopPolling();
    };
    // Initial hydration of profiles, patterns, LAN devices, and fuzzer status.
  }, []);

  const startPolling = () => {
    stopPolling();
    pollTimerRef.current = window.setInterval(() => {
      void pollStatus();
    }, 1200);
  };

  const handleToggleTarget = (value: string, checked: boolean) => {
    setSelectedTargets((prev) => {
      const next = new Set(prev);
      if (checked) {
        if (value === 'custom' && next.has('youtube_suite')) next.delete('youtube_suite');
        next.add(value);
      } else {
        next.delete(value);
      }
      if (next.size === 0) next.add('youtube_suite');
      return Array.from(next);
    });
  };

  const handleStartBenchmark = async () => {
    if (running) {
      stoppedManuallyRef.current = true;
      stopPolling();
      try {
        await endpoints.fuzzer.stop();
      } catch {
        // Ignore stop failure.
      }
      setRunning(false);
      await pollStatus();
      return;
    }

    let normalizedCustom = customUrl.trim();
    if (selectedTargets.includes('custom')) {
      const parsed = normalizeCustomTargetsInput(customUrl);
      if (!parsed.ok) {
        showToast(parsed.error, 'error');
        return;
      }
      normalizedCustom = parsed.normalized;
      setCustomUrl(normalizedCustom);
    }

    const targetParam = selectedTargets.join(',');
    setError('');
    stoppedManuallyRef.current = false;
    setRunning(true);
    setProgressPct(0);

    try {
      const detRes = await endpoints.fuzzer
        .detectDpi({ target: targetParam, custom_url: normalizedCustom })
        .catch(() => null);
      if (detRes && mountedRef.current) {
        const d = asRecord(detRes);
        const nextBanner = parseDpiBanner(d, d.filter_diagnosis);
        if (nextBanner) setDpiBanner(nextBanner);
      }

      const startRes = asRecord(
        await endpoints.fuzzer.start({
          engine: 'desync',
          target: targetParam,
          custom_url: normalizedCustom,
          rule_section: selectedRuleSection,
          mode,
          timeout_secs: timeoutSecs,
          device_profile: resolveEffectiveDeviceProfile(selectedDeviceProfile, selectedDevices),
        }),
      );
      if (startRes.success === false || startRes.ok === false) {
        setRunning(false);
        const msg = asString(startRes.error, tr('Не удалось запустить бенчмарк', 'Failed to start benchmark'));
        setError(msg);
        showToast(msg, 'error');
        return;
      }
      startPolling();
      await pollStatus();
    } catch (err) {
      setRunning(false);
      const msg = extractErrorMessage(err, tr('Не удалось запустить бенчмарк', 'Failed to start benchmark'));
      setError(msg);
      showToast(msg, 'error');
    }
  };

  const handleAiSynthesize = async (prompt: string) => {
    setAiBusy(true);
    try {
      const targetParam = selectedTargets.join(',');
      const res = asRecord(await endpoints.fuzzer.aiSynthesize({ target: targetParam, prompt }));
      if (res.success === false || res.ok === false) {
        throw new Error(asString(res.error, tr('Ошибка синтеза ИИ', 'AI synthesis failed')));
      }
      const nextAnalysis = asString(res.analysis, asString(res.rationale));
      if (nextAnalysis) setAiAnalysis(nextAnalysis);
      showToast(tr('ИИ сформировал стратегии — запуск проверки', 'AI synthesized strategies!'), 'success');
      setActiveTab('benchmark');
      stoppedManuallyRef.current = false;
      setRunning(true);
      await endpoints.fuzzer.start({
        engine: 'desync',
        target: targetParam,
        custom_url: customUrl.trim(),
        rule_section: selectedRuleSection,
        custom_file: asString(res.custom_file),
        mode: 'ai_custom',
        timeout_secs: timeoutSecs,
        device_profile: resolveEffectiveDeviceProfile(selectedDeviceProfile, selectedDevices),
      });
      startPolling();
      await pollStatus();
    } catch (err) {
      setRunning(false);
      showToast(extractErrorMessage(err, tr('Ошибка синтеза ИИ', 'AI synthesis failed')), 'error');
    } finally {
      setAiBusy(false);
    }
  };

  const handleUseSectionDomains = () => {
    const sec = rules.find((r) => r.id === selectedRuleSection);
    if (!sec?.domains?.length) {
      showToast(tr('В выбранной секции нет доменов', 'Selected section has no domains'), 'warn');
      return;
    }
    setCustomUrl(sec.domains.join('\n'));
    setSelectedTargets((prev) => (prev.includes('custom') ? prev : [...prev, 'custom']));
  };

  const toggleDeviceChip = (client: LanClientItem) => {
    const key = (client.mac || client.ip).toLowerCase();
    setSelectedDevices((prev) => {
      const exists = prev.some((d) => (d.mac || d.ip).toLowerCase() === key);
      if (exists) return prev.filter((d) => (d.mac || d.ip).toLowerCase() !== key);
      return [
        ...prev,
        {
          ip: client.ip,
          mac: client.mac,
          name: client.hostname || client.ip,
          inferredProfile: inferDeviceProfileFromClient(client),
        },
      ];
    });
  };

  const effectiveProfileId = resolveEffectiveDeviceProfile(selectedDeviceProfile, selectedDevices);
  const profileHint =
    deviceProfiles.find((p) => p.id === effectiveProfileId)?.description ??
    deviceProfiles[0]?.description ??
    '';

  const filteredResults = useMemo(() => {
    if (filterMode === 'success') return results.filter((r) => r.success);
    if (filterMode === 'fast') return results.filter((r) => r.success && r.speed_kbps > 1024);
    return results;
  }, [results, filterMode]);

  const tabs: Array<{ id: FuzzerTabId; label: string; icon: preact.ComponentChild }> = [
    { id: 'benchmark', label: tr('Бенчмарк и тестирование', 'Benchmark & Test'), icon: <IconZap size={13} /> },
    { id: 'inspector', label: tr('Инспектор маршрута', 'Path Inspector'), icon: <IconGlobe size={13} /> },
    { id: 'patterns', label: tr('Конструктор паттернов', 'Pattern Builder'), icon: <IconWrench size={13} /> },
    { id: 'custom', label: tr('Мои стратегии', 'My Strategies'), icon: <IconPlus size={13} /> },
    { id: 'ai', label: 'AI Doctor RAG', icon: <IconSparkles size={13} /> },
    { id: 'history', label: tr('История', 'History'), icon: <IconList size={13} /> },
    { id: 'scoreboard', label: tr('Таблица L3', 'L3 Scoreboard'), icon: <IconShield size={13} /> },
  ];

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class="ty-fuzzer-tabs" role="tablist">
        {tabs.map((tab) => (
          <button
            key={tab.id}
            type="button"
            role="tab"
            aria-selected={activeTab === tab.id}
            class={`btn btn-sm${activeTab === tab.id ? ' btn-primary' : ''}`}
            onClick={() => setActiveTab(tab.id)}
          >
            {tab.icon}
            {tab.label}
          </button>
        ))}
      </div>

      {activeTab === 'benchmark' && (
        <div class="ty-stack" style={{ gap: '12px' }}>
          <div class="ty-fuzzer-grid">
            <div class="ty-fuzzer-field">
              <label class="ty-fuzzer-label" for="fz-mode">
                {tr('Режим подбора', 'Search Mode')}
              </label>
              <select
                id="fz-mode"
                class="ty-select"
                value={mode}
                onChange={(e) => setMode((e.currentTarget as HTMLSelectElement).value)}
              >
                <option value="presets">{tr('Быстрый бенчмарк (пресеты ~30+)', 'Quick Benchmark (Presets ~30+)')}</option>
                <option value="adaptive">{tr('Адаптивный подбор', 'Adaptive Smart Fuzzing')}</option>
                <option value="combinatorial">{tr('Глубокая матрица (~150-300+)', 'Combinatorial Deep Fuzzing (~150-300+)')}</option>
                <option value="custom_only">{tr('Только мои стратегии', 'My Custom Strategies Only')}</option>
              </select>
            </div>

            <div class="ty-fuzzer-field">
              <label class="ty-fuzzer-label" for="fz-timeout">
                {tr('Таймаут бенчмарка', 'Benchmark Timeout')}
              </label>
              <select
                id="fz-timeout"
                class="ty-select"
                value={String(timeoutSecs)}
                onChange={(e) => setTimeoutSecs(Number((e.currentTarget as HTMLSelectElement).value))}
              >
                <option value="900">{tr('15 мин — быстрый', '15 min — Quick')}</option>
                <option value="1800">{tr('30 мин — стандарт', '30 min — Standard')}</option>
                <option value="2700">{tr('45 мин — глубокий (рекоменд.)', '45 min — Deep (Recommended)')}</option>
                <option value="3600">{tr('60 мин — полный', '60 min — Exhaustive')}</option>
                <option value="0">{tr('Без лимита', 'Unlimited')}</option>
              </select>
            </div>

            <div class="ty-fuzzer-field">
              <label class="ty-fuzzer-label" for="fz-profile">
                {tr('Профиль устройства', 'Device Profile')}
              </label>
              <select
                id="fz-profile"
                class="ty-select"
                value={selectedDeviceProfile}
                onChange={(e) => setSelectedDeviceProfile((e.currentTarget as HTMLSelectElement).value)}
              >
                {deviceProfiles.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </select>
              {profileHint && (
                <div class="ty-muted" style={{ fontSize: '11px', lineHeight: 1.35 }}>
                  {profileHint}
                </div>
              )}
            </div>

            {!options.onApplyStrategy && (
              <div class="ty-fuzzer-field">
                <label class="ty-fuzzer-label" for="fz-section">
                  {tr('Применить стратегию к секции', 'Apply Strategy To')}
                </label>
                <select
                  id="fz-section"
                  class="ty-select"
                  value={selectedRuleSection}
                  onChange={(e) => setSelectedRuleSection((e.currentTarget as HTMLSelectElement).value)}
                >
                  <option value="">{tr('— Выберите секцию —', '-- Select section --')}</option>
                  {rules.map((r) => (
                    <option key={r.id} value={r.id}>
                      {r.label}
                      {r.action ? ` [${r.action}]` : ''}
                    </option>
                  ))}
                </select>
              </div>
            )}
          </div>

          <div class="ty-fuzzer-field">
            <span class="ty-fuzzer-label">
              {tr('Привязать стратегию к устройствам LAN', 'Bind Strategy to LAN Devices')}
            </span>
            {lanClients.filter((c) => Boolean(c.ip.trim() || c.mac.trim())).length > 0 ? (
              <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px' }}>
                {lanClients
                  .filter((c) => Boolean(c.ip.trim() || c.mac.trim()))
                  .map((client) => {
                    const key = (client.mac || client.ip).toLowerCase();
                    const active = selectedDevices.some((d) => (d.mac || d.ip).toLowerCase() === key);
                    const rawHost = client.hostname.trim();
                    const displayName = rawHost && rawHost !== '—' && rawHost !== '-' ? rawHost : client.ip || client.mac;
                    const showIp = Boolean(client.ip.trim()) && displayName !== client.ip;
                    return (
                      <button
                        key={key}
                        type="button"
                        class={`ty-fuzzer-chip${active ? ' is-active' : ''}`}
                        onClick={() => toggleDeviceChip(client)}
                      >
                        {active && <IconCheck size={11} />}
                        <span>{displayName}</span>
                        {showIp && (
                          <span class="ty-muted mono" style={{ fontSize: '10px' }}>
                            {client.ip}
                          </span>
                        )}
                      </button>
                    );
                  })}
              </div>
            ) : (
              <div class="ty-muted" style={{ fontSize: '11.5px' }}>
                {tr('Активные устройства LAN не обнаружены', 'No active LAN devices found')}
              </div>
            )}
          </div>

          <div class="ty-fuzzer-field">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '6px' }}>
              <span class="ty-fuzzer-label">
                {tr('Целевые сервисы и наборы', 'Target Services / Suites')}
              </span>
              <div style={{ display: 'flex', flexWrap: 'wrap', gap: '5px', alignItems: 'center' }}>
                <button
                  type="button"
                  class="btn btn-sm"
                  style={{ fontSize: '11px', padding: '2px 7px' }}
                  onClick={() => setSelectedTargets(['youtube_suite', 'discord_suite', 'cs2_faceit_suite'])}
                >
                  YouTube + Discord + CS2
                </button>
                <button
                  type="button"
                  class="btn btn-sm"
                  style={{ fontSize: '11px', padding: '2px 7px' }}
                  onClick={() => setSelectedTargets(['cs2_faceit_suite', 'discord_suite'])}
                >
                  CS2 / Faceit + Discord (Games + UDP)
                </button>
                <button
                  type="button"
                  class="btn btn-sm"
                  style={{ fontSize: '11px', padding: '2px 7px' }}
                  onClick={() => setSelectedTargets(['youtube_suite'])}
                >
                  {tr('Только YouTube', 'YouTube Only')}
                </button>
              </div>
            </div>
            <div class="ty-fuzzer-suites">
              {suites.map((opt) => (
                <label key={opt.value} style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', cursor: 'pointer' }}>
                  <input
                    type="checkbox"
                    checked={selectedTargets.includes(opt.value)}
                    onChange={(e) => handleToggleTarget(opt.value, (e.currentTarget as HTMLInputElement).checked)}
                  />
                  <span>{opt.label}</span>
                </label>
              ))}
            </div>
            <div style={{ display: 'flex', gap: '8px', alignItems: 'center', flexWrap: 'wrap', marginTop: '4px' }}>
              <button type="button" class="btn btn-sm" onClick={handleUseSectionDomains}>
                {tr('Использовать домены из секции', 'Use domains from section')}
              </button>
              <label style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '12px', cursor: 'pointer' }}>
                <input
                  type="checkbox"
                  checked={autoApply}
                  onChange={(e) => setAutoApply((e.currentTarget as HTMLInputElement).checked)}
                />
                <span>{tr('Автоприменение лучшей стратегии', 'Auto-apply best strategy')}</span>
              </label>
            </div>
            {selectedTargets.includes('custom') && (
              <textarea
                class="ty-input mono"
                rows={3}
                style={{ width: '100%', resize: 'vertical', marginTop: '4px' }}
                placeholder={'youtube.com\ndiscord.com, example.org:8443/path\nudp://stun.l.google.com:19302'}
                value={customUrl}
                onInput={(e) => setCustomUrl((e.currentTarget as HTMLTextAreaElement).value)}
              />
            )}
          </div>

          {dpiBanner && (() => {
            const typeLabels: Record<string, string> = {
              rst: tr('Сброс TCP на транзите', 'Transit RST'),
              throttle: tr('Ограничение скорости', 'Throttling'),
              dns_block: tr('Фильтрация DNS', 'DNS Filter'),
              ip_block: tr('Таймаут IP', 'IP Timeout'),
              sandbox_error: tr('Ошибка песочницы', 'Sandbox Error'),
              unknown: tr('Фильтрация маршрута', 'Transit Filter'),
              none: tr('Прямое OK', 'Direct OK'),
            };
            const traitLabels: Record<string, string> = {
              control_sni_ok: tr('Контроль SNI OK', 'Control SNI OK'),
              control_sni_failed: tr('Контроль SNI FAIL', 'Control SNI FAIL'),
              tls13_filtered: tr('Лимит TLS 1.3', 'TLS 1.3 Limited'),
              tls12_filtered: tr('Лимит TLS 1.2', 'TLS 1.2 Limited'),
              ip_level_loss: tr('Потери IP', 'IP Loss'),
              post_handshake_cap: tr('Лимит 16–32 КБ', '16-32 KB Cap'),
              sni_filtered_both_tls: tr('SNI TLS 1.2/1.3', 'SNI TLS 1.2+1.3'),
            };
            const bannerCls =
              dpiBanner.type === 'none'
                ? 'tachyon-fuzzer-dpi-banner is-ok'
                : dpiBanner.type === 'rst' || dpiBanner.type === 'ip_block' || dpiBanner.type === 'sandbox_error'
                  ? 'tachyon-fuzzer-dpi-banner is-danger'
                  : 'tachyon-fuzzer-dpi-banner';
            const diag = dpiBanner.filterDiagnosis;
            const probes = diag ? asRecord(diag.probes) : {};
            const fmtP = (okKey: string, msKey: string, uKey?: string) => {
              if (uKey && asBool(probes[uKey], false)) return 'N/A';
              const ok = asBool(probes[okKey], false);
              const ms = asNumber(probes[msKey], 0);
              return ok ? `OK${ms > 0 ? ` (${ms} ms)` : ''}` : 'FAIL';
            };
            const probeParts: string[] = [];
            if (diag && Object.keys(probes).length > 0) {
              const host = asString(probes.host);
              const rip = asString(probes.resolved_ip);
              if (host) probeParts.push(`${tr('Цель', 'Target')}: ${rip ? `${host} (${rip})` : host}`);
              probeParts.push(`Phase 0 (${asString(probes.control_sni, 'control')}): ${fmtP('phase0_ok', 'phase0_ms')}`);
              probeParts.push(`TLS 1.3: ${fmtP('tls13_ok', 'tls13_ms', 'tls13_server_unsupported')}`);
              probeParts.push(`TLS 1.2: ${fmtP('tls12_ok', 'tls12_ms', 'tls12_server_unsupported')}`);
              if (typeof probes.repeat_ok === 'boolean') {
                probeParts.push(`${tr('Повтор', 'Repeat')}: ${probes.repeat_ok ? 'OK' : 'FAIL'}`);
              }
            }
            const tClass = asString(diag?.transport_class, 'unknown').toUpperCase();
            const fClass = asString(diag?.filter_class);
            const classLabel = asString(diag?.class_label);
            const badgeText = [fClass && fClass.toUpperCase() !== tClass ? `${tClass} / ${fClass}` : fClass || tClass, classLabel]
              .filter(Boolean)
              .join(' · ');
            const traits = diag ? asArray(diag.traits).map((t) => asString(t)).filter(Boolean) : [];
            const minStrat = asString(diag?.minimal_recommended_strategy);
            const canApplyRec =
              Boolean(minStrat) && minStrat !== 'none' && (Boolean(selectedRuleSection) || Boolean(options.onApplyStrategy));

            const rowStyle = { display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '6px' } as const;
            return (
              <div id="tachyon-fuzzer-dpi-banner" class={bannerCls}>
                <div style={rowStyle}>
                  <strong style={{ fontSize: '12.5px' }}>
                    {tr('Диагностика транзитного маршрута', 'Transit Path Diagnostics')}: {typeLabels[dpiBanner.type] || dpiBanner.type}
                  </strong>
                  {dpiBanner.confidence > 0 && (
                    <span class="badge badge-proto">{dpiBanner.confidence}% {tr('уверенность', 'confidence')}</span>
                  )}
                </div>
                {dpiBanner.summary && <div class="ty-muted" style={{ fontSize: '11.5px', marginTop: '4px' }}>{dpiBanner.summary}</div>}
                {diag && (
                  <div class="tachyon-fuzzer-filter-box">
                    <div style={{ ...rowStyle, marginBottom: '4px' }}>
                      <strong style={{ fontSize: '12px' }}>{tr('Диагностика сетевых фильтров', 'Network Filter Diagnosis')}</strong>
                      <span class="mono" style={{ fontSize: '11px', padding: '2px 6px', borderRadius: '4px', border: '1px solid var(--border)', fontWeight: 600 }}>
                        {badgeText}
                      </span>
                    </div>
                    {asString(diag.summary) && (
                      <div style={{ fontSize: '11.5px', opacity: 0.9, marginBottom: '6px' }}>{asString(diag.summary)}</div>
                    )}
                    {probeParts.length > 0 && (
                      <div class="mono" style={{ fontSize: '11px', opacity: 0.85, marginBottom: '6px', fontVariantNumeric: 'tabular-nums' }}>
                        {probeParts.join(' | ')}
                      </div>
                    )}
                    {traits.length > 0 && (
                      <div style={{ display: 'flex', flexWrap: 'wrap', gap: '4px', marginBottom: '6px' }}>
                        {traits.map((trait) => (
                          <span key={trait} class="badge badge-off" style={{ fontSize: '10px' }}>
                            {traitLabels[trait] || trait}
                          </span>
                        ))}
                      </div>
                    )}
                    <div style={{ ...rowStyle, justifyContent: 'flex-start', borderTop: '1px solid var(--border)', paddingTop: '6px', fontSize: '11.5px' }}>
                      <strong>{tr('Минимальная рекомендуемая стратегия:', 'Minimal Recommended Strategy:')}</strong>
                      <code class="mono" style={{ fontSize: '11px' }}>{minStrat || 'preset=auto'}</code>
                      {canApplyRec && (
                        <button
                          type="button"
                          class="btn btn-primary btn-sm"
                          style={{ padding: '2px 8px', fontSize: '11px' }}
                          onClick={() =>
                            void applyStrategy({
                              id: 'diagnosis_recommended',
                              name: asString(diag.recommended_strategy_name, tr('Рекомендованная стратегия', 'Recommended Strategy')),
                              engine: 'desync',
                              args: minStrat,
                              success: true,
                              ttfb_ms: 0,
                              speed_kbps: 0,
                              score: 0,
                            })
                          }
                        >
                          {tr('Применить рекомендованную', 'Apply Recommended')}
                        </button>
                      )}
                      {asString(diag.recommendation_reason) && (
                        <div class="ty-muted" style={{ width: '100%', fontSize: '11px' }}>
                          {asString(diag.recommendation_reason)}
                        </div>
                      )}
                    </div>
                  </div>
                )}
              </div>
            );
          })()}

          {(running || currentStrategy || progressPct > 0) && (
            <div class="ty-stack" style={{ gap: '6px' }}>
              <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: '12px', alignItems: 'center', gap: '8px' }}>
                <span style={{ display: 'inline-flex', alignItems: 'center', gap: '6px' }}>
                  <IconClock size={13} />
                  {statusText || tr('Готов', 'Ready')}
                  {currentStrategy ? ` — ${currentStrategy}` : ''}
                </span>
                <span class="ty-tabnum mono">{progressPct}%</span>
              </div>
              <div class="ty-bench-progress" role="progressbar" aria-valuenow={progressPct} aria-valuemin={0} aria-valuemax={100}>
                <div class="ty-bench-progress__fill" style={{ width: `${progressPct}%` }} />
              </div>
            </div>
          )}

          {error && (
            <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
              {error}
            </div>
          )}

          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '8px' }}>
            <div style={{ display: 'flex', gap: '6px', flexWrap: 'wrap' }}>
              <button
                type="button"
                class={`btn btn-sm${filterMode === 'all' ? ' btn-primary' : ''}`}
                onClick={() => setFilterMode('all')}
              >
                {tr('Все', 'All')} ({results.length})
              </button>
              <button
                type="button"
                class={`btn btn-sm${filterMode === 'success' ? ' btn-primary' : ''}`}
                onClick={() => setFilterMode('success')}
              >
                {tr('Успешные', 'Success')} ({results.filter((r) => r.success).length})
              </button>
              <button
                type="button"
                class={`btn btn-sm${filterMode === 'fast' ? ' btn-primary' : ''}`}
                onClick={() => setFilterMode('fast')}
              >
                {tr('Быстрые (>1 МБ/с)', 'Fast (>1 MB/s)')}
              </button>
            </div>
            <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
              {bestStrategy && (
                <button
                  type="button"
                  class="btn btn-sm"
                  style={{ borderColor: 'var(--success-border)', color: 'var(--ok)' }}
                  onClick={() => void applyStrategy(bestStrategy)}
                >
                  <IconCheck size={13} />
                  {tr('Применить лучшую', 'Apply Best Match')}
                </button>
              )}
              {!coreInstalled && !running && (
                <span class="badge badge-warn" style={{ alignSelf: 'center' }}>
                  {tr('Tachyon Core не установлен', 'Tachyon Core is not installed')}
                </span>
              )}
              <button
                type="button"
                class={`btn btn-sm${running ? ' btn-danger' : ' btn-primary'}`}
                disabled={!running && !coreInstalled}
                title={!coreInstalled ? tr('Сначала установите Tachyon Core', 'Install Tachyon Core first') : undefined}
                onClick={() => void handleStartBenchmark()}
              >
                {running ? <IconCircleStop size={13} /> : <IconZap size={13} />}
                {running
                  ? tr('Остановить', 'Stop Benchmark')
                  : tr('Запустить бенчмарк', 'Start Benchmark')}
              </button>
            </div>
          </div>

          <div class="ty-bench-table-wrap">
            <table class="ty-table">
              <thead>
                <tr>
                  <th style={{ width: '40px' }}>#</th>
                  <th>{tr('Стратегия и параметры', 'Strategy & Parameters')}</th>
                  <th>{tr('Статус / Набор', 'Status / Suite')}</th>
                  <th>TTFB</th>
                  <th>{tr('Скорость', 'Speed')}</th>
                  <th>{tr('Оценка', 'Score')}</th>
                  <th style={{ textAlign: 'center' }}>{tr('Действие', 'Action')}</th>
                </tr>
              </thead>
              <tbody>
                {filteredResults.length === 0 ? (
                  <tr>
                    <td colSpan={7} class="ty-muted" style={{ textAlign: 'center', padding: '20px' }}>
                      {tr(
                        'Результатов пока нет. Нажмите «Запустить бенчмарк».',
                        'No benchmark results yet. Configure options and click "Start Benchmark".',
                      )}
                    </td>
                  </tr>
                ) : (
                  filteredResults.map((item, idx) => {
                    const isBest = bestStrategy?.id === item.id;
                    return (
                      <tr key={`${item.id}-${idx}`} style={isBest ? { background: 'var(--hover)' } : undefined}>
                        <td class="ty-tabnum">{idx + 1}</td>
                        <td>
                          <div style={{ fontWeight: 600 }}>
                            {item.name}{' '}
                            {isBest && <span class="badge badge-on">{tr('ЛУЧШАЯ', 'BEST')}</span>}
                          </div>
                          <div class="mono ty-muted" style={{ fontSize: '10.5px', wordBreak: 'break-all' }}>
                            {item.args}
                          </div>
                        </td>
                        <td>
                          <span class={`badge ${item.success ? 'badge-ok' : 'badge-danger'}`}>
                            {item.success ? 'OK' : tr('Сбой', 'DROP')}
                          </span>
                          {item.total_endpoints !== undefined && item.total_endpoints > 1 && (
                            <div class="ty-muted ty-tabnum" style={{ fontSize: '10.5px', marginTop: '2px' }}>
                              {item.passed_endpoints ?? 0}/{item.total_endpoints} {tr('целей OK', 'endpoints OK')}
                            </div>
                          )}
                          {item.sub_probes && item.sub_probes.length > 1 && (
                            <div style={{ display: 'flex', flexWrap: 'wrap', gap: '3px', marginTop: '3px' }}>
                              {item.sub_probes.map((sp, spIdx) => (
                                <span
                                  key={`${sp.target_name ?? spIdx}-${spIdx}`}
                                  class={`ty-fuzzer-subprobe ${sp.success ? 'is-ok' : 'is-fail'}`}
                                  title={sp.error || ''}
                                >
                                  {sp.target_name || `#${spIdx + 1}`}:{' '}
                                  {sp.success ? `OK${sp.ttfb_ms ? ` ${sp.ttfb_ms}ms` : ''}` : 'DROP'}
                                </span>
                              ))}
                            </div>
                          )}
                          {!item.success && item.error && (
                            <div style={{ fontSize: '10.5px', color: 'var(--danger)', marginTop: '2px' }}>
                              {item.error}
                            </div>
                          )}
                        </td>
                        <td class="ty-tabnum">
                          {item.success ? (
                            <>
                              <div>{item.ttfb_ms}ms</div>
                              {item.jitter_ms !== undefined && item.jitter_ms > 0 && (
                                <div class="ty-muted" style={{ fontSize: '10px' }}>
                                  ±{item.jitter_ms}ms
                                </div>
                              )}
                            </>
                          ) : (
                            '—'
                          )}
                        </td>
                        <td class="ty-tabnum">
                          {item.success ? (
                            <>
                              <div>{(item.speed_kbps / 1024).toFixed(1)} MB/s</div>
                              {item.data_bytes !== undefined && item.data_bytes > 0 && (
                                <div class="ty-muted" style={{ fontSize: '10px' }}>
                                  {(item.data_bytes / 1024).toFixed(1)} KB
                                </div>
                              )}
                            </>
                          ) : (
                            '—'
                          )}
                        </td>
                        <td class="ty-tabnum" style={{ fontWeight: 600 }}>
                          {item.success ? item.score : 0}
                        </td>
                        <td style={{ textAlign: 'center', whiteSpace: 'nowrap' }}>
                          <button
                            type="button"
                            class="btn btn-sm"
                            disabled={!item.args}
                            onClick={() => void applyStrategy(item)}
                          >
                            {tr('Применить', 'Apply')}
                          </button>
                        </td>
                      </tr>
                    );
                  })
                )}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {activeTab === 'inspector' && (
        <FuzzerPathInspectorTab
          rules={rules}
          selectedRuleSection={selectedRuleSection}
          onSelectRuleSection={setSelectedRuleSection}
          hasCustomApply={Boolean(options.onApplyStrategy)}
          onApplyStrategy={applyStrategy}
        />
      )}

      {activeTab === 'patterns' && (
        <FuzzerPatternsTab patterns={patterns} onChange={setPatterns} />
      )}

      {activeTab === 'custom' && (
        <FuzzerCustomStrategiesTab patterns={patterns} onChange={setPatterns} />
      )}

      {activeTab === 'ai' && (
        <FuzzerAiRagTab onSynthesize={handleAiSynthesize} busy={aiBusy} analysis={aiAnalysis} />
      )}

      {activeTab === 'history' && <FuzzerHistoryTab />}

      {activeTab === 'scoreboard' && <FuzzerScoreboardTab />}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openStrategyFuzzerModal(options: FuzzerModalOptions = {}): void {
  const modalId = 'diag-strategy-fuzzer';
  openModal({
    id: modalId,
    title: tr('Автоподбор профилей десинхронизации (Fuzzer)', 'Strategy Fuzzer & Auto-Tuner'),
    size: 'xl',
    content: <StrategyFuzzerModalContent modalId={modalId} options={options} />,
  });
}
/* @tachyon-full-only:end */
