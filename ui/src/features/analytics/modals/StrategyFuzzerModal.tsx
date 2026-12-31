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

const INCOMPATIBLE_FUZZER_ACTIONS = new Set(['block', 'reject', 'direct', 'bypass', 'dns', 'hosts']);

const COMMUNITY_LIST_PROBE_DOMAINS: Record<string, readonly string[]> = {
  youtube: ['www.youtube.com', 'googlevideo.com'],
  youtube_images: ['i.ytimg.com', 'yt3.ggpht.com'],
  discord: ['discord.com', 'gateway.discord.gg', 'cdn.discordapp.com'],
  twitch: ['www.twitch.tv', 'usher.ttvnw.net'],
  twitter: ['x.com', 'api.x.com'],
  meta: ['www.instagram.com', 'www.facebook.com'],
  instagram: ['www.instagram.com', 'scontent.cdninstagram.com'],
  telegram: ['web.telegram.org', 'api.telegram.org'],
  openai: ['chatgpt.com', 'api.openai.com'],
  chatgpt: ['chatgpt.com', 'api.openai.com'],
  rutracker: ['rutracker.org'],
  roblox: ['www.roblox.com', 'apis.roblox.com'],
  cloud_phones_emulators: ['geelark.com', 'vmoscloud.com'],
  antidetect_browsers: ['dolphin-anty.com', 'multilogin.com'],
};

const MAX_FUZZER_SECTION_DOMAINS = 20;

function collectDomainTokens(raw: unknown, out: Set<string>): void {
  const items = Array.isArray(raw)
    ? raw
    : typeof raw === 'string'
      ? raw.split(/[\r\n,;\t ]+/)
      : [];
  for (const entry of items) {
    const noComment = String(entry ?? '').split('#')[0].trim();
    if (!noComment || noComment.startsWith('!')) continue;
    const low = noComment.toLowerCase();
    if (low.startsWith('regexp:') || low.startsWith('keyword:') || low.startsWith('domain_keyword:') || low.startsWith('domain_regex:')) {
      continue;
    }
    const cleaned = low
      .replace(/^(?:domain|domain_suffix|full):/, '')
      .replace(/^\*\./, '')
      .replace(/^\.+/, '')
      .replace(/\.+$/, '');
    if (!cleaned || !cleaned.includes('.') || cleaned.includes('/')) continue;
    if (/^\d+(?:\.\d+){3}$/.test(cleaned) || cleaned.includes(':')) continue;
    if (!/^[a-z0-9.-]+$/.test(cleaned)) continue;
    out.add(cleaned);
  }
}

function collectListTokens(raw: unknown, out: Set<string>, lowercase = false): void {
  const items = Array.isArray(raw)
    ? raw
    : typeof raw === 'string'
      ? raw.split(/[\r\n,;\t ]+/)
      : [];
  for (const entry of items) {
    const trimmed = String(entry ?? '').trim();
    if (!trimmed) continue;
    out.add(lowercase ? trimmed.toLowerCase() : trimmed);
  }
}

function collectSectionAndConditionTargets(
  node: Record<string, unknown>,
  condMap: Map<string, Record<string, unknown>>,
  visited: Set<string>,
  domains: Set<string>,
  communityLists: Set<string>,
  ruleSets: Set<string>,
): void {
  for (const key of [
    'domains',
    'custom_domains',
    'user_domains',
    'domains_raw',
    'domain_suffix',
    'domain_suffix_text',
    'user_domains_text',
  ]) {
    collectDomainTokens(node[key], domains);
  }
  for (const rawPortRule of asArray(node.user_port_rules)) {
    const txt = asString(rawPortRule).split('#')[0].trim();
    if (!txt || txt.startsWith('[')) continue;
    const idx = txt.lastIndexOf(':');
    if (idx > 0) collectDomainTokens(txt.slice(0, idx), domains);
  }
  for (const rawOv of asArray(node.anycast_ip_overrides)) {
    const txt = asString(rawOv).split('#')[0].trim();
    const parts = txt.includes('=') ? txt.split('=') : txt.split(/\s+/);
    if (parts.length >= 2) {
      collectDomainTokens(parts[0], domains);
      collectDomainTokens(parts[1], domains);
    }
  }
  collectListTokens(node.community_lists, communityLists, true);
  for (const key of ['rule_set', 'rule_set_urls', 'rule_set_with_subnets', 'domain_ip_lists']) {
    collectListTokens(node[key], ruleSets, false);
  }
  for (const refKey of ['condition_refs', 'child_refs']) {
    for (const refVal of asArray(node[refKey])) {
      const refId = asString(refVal).trim();
      if (!refId || visited.has(refId)) continue;
      visited.add(refId);
      const cond = condMap.get(refId);
      if (!cond || cond.enabled === false || asBool(cond.invert, false)) continue;
      collectSectionAndConditionTargets(cond, condMap, visited, domains, communityLists, ruleSets);
    }
  }
}

function readRuleSections(): FuzzerRuleSection[] {
  const st = appStore.getState().store;
  const sections = asArray(st?.sections);
  const sources = asArray(st?.outbound_sources ?? (st as unknown as Record<string, unknown> | null)?.sources);
  const conditions = asArray(st?.conditions);
  const condMap = new Map<string, Record<string, unknown>>();
  for (const c of conditions) {
    const cr = asRecord(c);
    const cid = asString(cr.id, asString(cr['.name'], asString(cr.name))).trim();
    if (cid) condMap.set(cid, cr);
  }
  const desyncSourceIds = new Set<string>();
  for (const src of sources) {
    const sr = asRecord(src);
    if (asString(sr.source_type).toLowerCase() === 'desync') {
      const sid = asString(sr.id);
      if (sid) desyncSourceIds.add(sid);
    }
  }
  const out: FuzzerRuleSection[] = [];
  for (let idx = 0; idx < sections.length; idx++) {
    const rec = asRecord(sections[idx]);
    const id = asString(rec.id, asString(rec.name, `section_${idx + 1}`));
    const rawAction = asString(rec.action, asString(rec.mode)).toLowerCase();
    const connType = asString(rec.connection_type).toLowerCase();
    if (INCOMPATIBLE_FUZZER_ACTIONS.has(rawAction) || INCOMPATIBLE_FUZZER_ACTIONS.has(connType)) {
      continue;
    }
    const srcRefs = asArray(rec.outbound_source_refs).map((v) => asString(v));
    const isDesync =
      rawAction === 'desync' ||
      connType === 'desync' ||
      srcRefs.some((ref) => desyncSourceIds.has(ref));
    const domainSet = new Set<string>();
    const communitySet = new Set<string>();
    const ruleSetSet = new Set<string>();
    collectSectionAndConditionTargets(rec, condMap, new Set<string>(), domainSet, communitySet, ruleSetSet);
    out.push({
      id,
      label: asString(rec.label, asString(rec.name, id)),
      action: isDesync ? 'desync' : (connType || rawAction || 'proxy'),
      domains: Array.from(domainSet),
      communityLists: Array.from(communitySet),
      ruleSets: Array.from(ruleSetSet),
    });
  }
  return out;
}

function fuzzerPhaseLabel(raw: string, isRun: boolean): string {
  switch (raw.trim().toLowerCase()) {
    case '': return isRun ? tr('Выполняется…', 'Running…') : tr('Готов', 'Ready');
    case 'idle': return tr('Готов', 'Ready');
    case 'completed': case 'done': return tr('Завершено', 'Completed');
    case 'stopped': case 'cancelled': return tr('Остановлено', 'Stopped');
    case 'failed': case 'error': return tr('Ошибка', 'Error');
    case 'detecting_dpi': case 'diagnosing': return tr('Анализ маршрута', 'Path Diagnosis');
    case 'exploration': return tr('Подбор стратегий', 'Strategy Search');
    case 'verification': return tr('Верификация', 'Verification');
    case 'probing': return tr('Проверка узлов', 'Probing');
    default: return raw;
  }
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
  const [configOpen, setConfigOpen] = useState(true);
  const [devicesOpen, setDevicesOpen] = useState(false);
  const autoCollapsedRef = useRef(false);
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
        fuzzerPhaseLabel(asString(data.phase, asString(data.status)), isRun),
      );
      const errStr = asString(data.error);
      if (errStr) setError(errStr);

      const det = asRecord(data.dpi_detection);
      const nextBanner = parseDpiBanner(det, data.filter_diagnosis ?? det.filter_diagnosis);
      if (nextBanner) setDpiBanner(nextBanner);

      const parsedRows = parseResults(data.results ?? data.strategies);
      if (parsedRows.length > 0) {
        setResults(parsedRows);
        if (!autoCollapsedRef.current) {
          autoCollapsedRef.current = true;
          setConfigOpen(false);
        }
      }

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

  const handleUseSectionDomains = async () => {
    const sec = rules.find((r) => r.id === selectedRuleSection);
    if (!sec) {
      showToast(tr('В выбранной секции нет доменов', 'Selected section has no domains'), 'warn');
      return;
    }
    const collected = new Set<string>(sec.domains ?? []);
    for (const key of sec.communityLists ?? []) {
      const mapped = COMMUNITY_LIST_PROBE_DOMAINS[key];
      if (mapped) {
        for (const d of mapped) collected.add(d);
      }
    }
    if (collected.size === 0) {
      const previewReqs: Array<{ name?: string; url?: string; limit: number }> = [];
      for (const listName of sec.communityLists ?? []) {
        if (previewReqs.length >= 3) break;
        previewReqs.push({ name: `community:${listName}`, limit: MAX_FUZZER_SECTION_DOMAINS });
      }
      for (const ref of sec.ruleSets ?? []) {
        if (previewReqs.length >= 3) break;
        previewReqs.push(
          /^https?:\/\//i.test(ref)
            ? { url: ref, limit: MAX_FUZZER_SECTION_DOMAINS }
            : { name: ref, limit: MAX_FUZZER_SECTION_DOMAINS },
        );
      }
      for (const req of previewReqs) {
        if (collected.size >= MAX_FUZZER_SECTION_DOMAINS) break;
        const res = await endpoints.rulesets.preview(req).catch(() => null);
        if (res && mountedRef.current) {
          collectDomainTokens(asRecord(res).items, collected);
        }
      }
    }
    const list = Array.from(collected).slice(0, MAX_FUZZER_SECTION_DOMAINS);
    if (list.length === 0) {
      showToast(tr('В выбранной секции нет доменов', 'Selected section has no domains'), 'warn');
      return;
    }
    setCustomUrl(list.join('\n'));
    setSelectedTargets((prev) => (prev.includes('custom') ? prev : [...prev, 'custom']));
    setConfigOpen(true);
    showToast(
      tr(`Загружено доменов из секции: ${list.length}`, `Loaded ${list.length} domains from section`),
      'success',
    );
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
    <div class="ty-stack ty-g12">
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
        <div class="ty-fuzzer-body">
          <div class="ty-fuzzer-cfg">
            <div class="ty-fuzzer-cfg__panel">
              <div class="ty-fuzzer-grid">
                <div class="ty-fuzzer-field">
                  <label class="ty-fuzzer-label" for="fz-mode">{tr('Режим подбора', 'Search Mode')}</label>
                  <select id="fz-mode" class="ty-select" value={mode} onChange={(e) => setMode((e.currentTarget as HTMLSelectElement).value)}>
                    <option value="presets">{tr('Быстрый (пресеты ~30+)', 'Quick (Presets ~30+)')}</option>
                    <option value="adaptive">{tr('Адаптивный подбор', 'Adaptive Smart')}</option>
                    <option value="combinatorial">{tr('Глубокая матрица (~150+)', 'Combinatorial (~150+)')}</option>
                    <option value="custom_only">{tr('Только мои стратегии', 'My Strategies Only')}</option>
                  </select>
                </div>

                <div class="ty-fuzzer-field">
                  <label class="ty-fuzzer-label" for="fz-timeout">{tr('Таймаут', 'Timeout')}</label>
                  <select id="fz-timeout" class="ty-select" value={String(timeoutSecs)} onChange={(e) => setTimeoutSecs(Number((e.currentTarget as HTMLSelectElement).value))}>
                    <option value="900">{tr('15 мин — быстрый', '15 min — Quick')}</option>
                    <option value="1800">{tr('30 мин — стандарт', '30 min — Standard')}</option>
                    <option value="2700">{tr('45 мин — глубокий', '45 min — Deep')}</option>
                    <option value="3600">{tr('60 мин — полный', '60 min — Full')}</option>
                    <option value="0">{tr('Без лимита', 'Unlimited')}</option>
                  </select>
                </div>

                <div class="ty-fuzzer-field">
                  <label class="ty-fuzzer-label" for="fz-profile" title={profileHint}>{tr('Профиль устройства', 'Device Profile')}</label>
                  <select id="fz-profile" class="ty-select" value={selectedDeviceProfile} title={profileHint} onChange={(e) => setSelectedDeviceProfile((e.currentTarget as HTMLSelectElement).value)}>
                    {deviceProfiles.map((p) => (
                      <option key={p.id} value={p.id}>{p.name}</option>
                    ))}
                  </select>
                </div>

                {!options.onApplyStrategy && (
                  <div class="ty-fuzzer-field">
                    <label class="ty-fuzzer-label" for="fz-section">{tr('Целевая секция', 'Target Section')}</label>
                    <select id="fz-section" class="ty-select" value={selectedRuleSection} onChange={(e) => setSelectedRuleSection((e.currentTarget as HTMLSelectElement).value)}>
                      <option value="">{tr('— Выберите секцию —', '-- Select section --')}</option>
                      {rules.map((r) => (
                        <option key={r.id} value={r.id}>
                          {r.label}{r.action ? ` [${r.action}]` : ''}
                        </option>
                      ))}
                    </select>
                  </div>
                )}
              </div>

              <div class="ty-fuzzer-row-head">
                <div class="ty-fuzzer-presets">
                  <button type="button" class="btn btn-sm" onClick={() => setConfigOpen((v) => !v)}>
                    {tr('Сервисы и цели', 'Target Services')}: {selectedTargets.length}
                    {configOpen ? ' ▴' : ' ▾'}
                  </button>
                  <button type="button" class="btn btn-sm" onClick={() => setDevicesOpen((v) => !v)}>
                    {selectedDevices.length > 0
                      ? `${tr('Устройства LAN', 'LAN Devices')}: ${selectedDevices.length}`
                      : tr('Устройства LAN', 'LAN Devices')}
                    {devicesOpen ? ' ▴' : ' ▾'}
                  </button>
                  <button type="button" class="btn btn-sm" onClick={() => void handleUseSectionDomains()}>
                    {tr('Домены из секции', 'Use section domains')}
                  </button>
                </div>
                <label class="ty-fuzzer-check">
                  <input type="checkbox" checked={autoApply} onChange={(e) => setAutoApply((e.currentTarget as HTMLInputElement).checked)} />
                  <span>{tr('Автоприменение лучшей', 'Auto-apply best')}</span>
                </label>
              </div>

              {configOpen && (
                <div class="ty-fuzzer-field">
                  <div class="ty-fuzzer-row-head">
                    <span class="ty-fuzzer-label">{tr('Наборы сервисов', 'Service Suites')}</span>
                    <div class="ty-fuzzer-presets">
                      <button type="button" class="btn btn-sm" onClick={() => setSelectedTargets(['youtube_suite', 'discord_suite', 'cs2_faceit_suite'])}>
                        YouTube + Discord + CS2
                      </button>
                      <button type="button" class="btn btn-sm" onClick={() => setSelectedTargets(['cs2_faceit_suite', 'discord_suite'])}>
                        {tr('Игры + Discord (UDP)', 'Games + Discord (UDP)')}
                      </button>
                      <button type="button" class="btn btn-sm" onClick={() => setSelectedTargets(['youtube_suite'])}>
                        {tr('Только YouTube', 'YouTube Only')}
                      </button>
                    </div>
                  </div>
                  <div class="ty-fuzzer-suites">
                    {suites.map((opt) => (
                      <label key={opt.value} class="ty-fuzzer-check">
                        <input
                          type="checkbox"
                          checked={selectedTargets.includes(opt.value)}
                          onChange={(e) => handleToggleTarget(opt.value, (e.currentTarget as HTMLInputElement).checked)}
                        />
                        <span>{opt.label}</span>
                      </label>
                    ))}
                  </div>
                  {selectedTargets.includes('custom') && (
                    <textarea
                      class="ty-input mono ty-fuzzer-custom"
                      rows={2}
                      placeholder={'youtube.com\ndiscord.com, example.org:8443/path'}
                      value={customUrl}
                      onInput={(e) => setCustomUrl((e.currentTarget as HTMLTextAreaElement).value)}
                    />
                  )}
                </div>
              )}

              {devicesOpen && (
                <div class="ty-fuzzer-devices">
                  {lanClients.filter((c) => Boolean(c.ip.trim() || c.mac.trim())).length > 0 ? (
                    lanClients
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
                            {showIp && <span class="ty-muted mono">{client.ip}</span>}
                          </button>
                        );
                      })
                  ) : (
                    <span class="ty-muted">{tr('Активные устройства LAN не обнаружены', 'No active LAN devices found')}</span>
                  )}
                </div>
              )}
            </div>
          </div>

          {dpiBanner && (() => {
            const typeLabels: Record<string, string> = {
              rst: tr('Сброс TCP на транзите', 'Transit RST'),
              throttle: tr('Ограничение скорости', 'Throttling'),
              dns_block: tr('Фильтрация DNS', 'DNS Filter'),
              ip_block: tr('Таймаут IP', 'IP Timeout'),
              sandbox_error: tr('Ошибка песочницы', 'Sandbox Error'),
              unknown: tr('Фильтрация маршрута', 'Transit Filter'),
              none: tr('Прямой доступ ОК', 'Direct OK'),
            };
            const traitLabels: Record<string, string> = {
              control_sni_ok: tr('Контроль ОК', 'Control OK'),
              control_sni_failed: tr('Контроль: сбой', 'Control fail'),
              tls13_filtered: tr('Фильтр TLS 1.3', 'TLS 1.3 filter'),
              tls12_filtered: tr('Фильтр TLS 1.2', 'TLS 1.2 filter'),
              tls13_ok: tr('TLS 1.3 ОК', 'TLS 1.3 OK'),
              tls12_ok: tr('TLS 1.2 ОК', 'TLS 1.2 OK'),
              tls13_only_snifilter: tr('SNI TLS 1.3', 'SNI TLS 1.3'),
              tls12_only_snifilter: tr('SNI TLS 1.2', 'SNI TLS 1.2'),
              tls13_not_supported_by_server: tr('Нет TLS 1.3', 'No TLS 1.3'),
              tls12_not_supported_by_server: tr('Нет TLS 1.2', 'No TLS 1.2'),
              ip_level_loss: tr('Ограничение IP', 'IP limit'),
              post_handshake_cap: tr('Лимит 16 КБ', '16 KB cap'),
              sni_filtered_both_tls: tr('SNI TLS 1.2/1.3', 'SNI TLS 1.2/1.3'),
              active_tcp_rst: tr('TCP RST', 'TCP RST'),
              post_sni_stall: tr('Замирание SNI', 'SNI stall'),
              tcp_syn_ok_tls_filtered: tr('TCP ОК, TLS сбой', 'TCP OK, TLS fail'),
              adaptive_repeat_failed: tr('Повтор: сбой', 'Repeat fail'),
              http_path_interference: tr('Фильтр HTTP', 'HTTP filter'),
              direct_clean: tr('Прямой ОК', 'Direct OK'),
              dns_failed: tr('Сбой DNS', 'DNS fail'),
              sandbox_error: tr('Сбой песочницы', 'Sandbox err'),
              filter_class_l0_minus: tr('Класс L0-', 'Class L0-'),
              filter_class_l0: tr('Класс L0', 'Class L0'),
              filter_class_l0_seqovl: tr('Класс L0+SeqOvl', 'Class L0+SeqOvl'),
              filter_class_l2: tr('Класс L2', 'Class L2'),
              filter_class_window: tr('Оконный фильтр', 'Window filter'),
            };
            const bannerCls =
              dpiBanner.type === 'none'
                ? 'tachyon-fuzzer-dpi-banner is-ok'
                : dpiBanner.type === 'rst' || dpiBanner.type === 'ip_block' || dpiBanner.type === 'sandbox_error'
                  ? 'tachyon-fuzzer-dpi-banner is-danger'
                  : 'tachyon-fuzzer-dpi-banner';
            const diag = dpiBanner.filterDiagnosis;
            const probes = diag ? asRecord(diag.probes) : {};
            const okTxt = tr('ОК', 'OK');
            const failTxt = tr('Сбой', 'FAIL');
            const naTxt = tr('Н/Д', 'N/A');
            const fmtP = (okKey: string, msKey: string, uKey?: string) => {
              if (uKey && asBool(probes[uKey], false)) return naTxt;
              const ok = asBool(probes[okKey], false);
              const ms = asNumber(probes[msKey], 0);
              return ok ? `${okTxt}${ms > 0 ? ` (${ms} ${tr('мс', 'ms')})` : ''}` : failTxt;
            };
            const probeParts: string[] = [];
            if (diag && Object.keys(probes).length > 0) {
              const host = asString(probes.host);
              const rip = asString(probes.resolved_ip);
              if (host) probeParts.push(`${tr('Цель', 'Target')}: ${rip ? `${host} (${rip})` : host}`);
              probeParts.push(`${tr('Контроль', 'Control')} (${asString(probes.control_sni, 'SNI')}): ${fmtP('phase0_ok', 'phase0_ms')}`);
              probeParts.push(`TLS 1.3: ${fmtP('tls13_ok', 'tls13_ms', 'tls13_server_unsupported')}`);
              probeParts.push(`TLS 1.2: ${fmtP('tls12_ok', 'tls12_ms', 'tls12_server_unsupported')}`);
              if (typeof probes.repeat_ok === 'boolean') {
                probeParts.push(`${tr('Повтор', 'Repeat')}: ${probes.repeat_ok ? okTxt : failTxt}`);
              }
            }
            const tClass = asString(diag?.transport_class, '').toUpperCase();
            const fClass = asString(diag?.filter_class);
            const classLabel = asString(diag?.class_label);
            const badgeText = [fClass && fClass.toUpperCase() !== tClass ? `${tClass} / ${fClass}` : fClass || tClass, classLabel]
              .filter(Boolean)
              .join(' · ');
            const traits = diag ? asArray(diag.traits).map((t) => asString(t)).filter(Boolean) : [];
            const minStrat = asString(diag?.minimal_recommended_strategy);
            const recName = asString(diag?.recommended_strategy_name);
            const canApplyRec =
              Boolean(minStrat) && minStrat !== 'none' && (Boolean(selectedRuleSection) || Boolean(options.onApplyStrategy));
            const singleSummary = asString(diag?.summary) || dpiBanner.summary;

            return (
              <div id="tachyon-fuzzer-dpi-banner" class={bannerCls}>
                <div class="ty-fuzzer-row-head">
                  <strong class="ty-fuzzer-diag__title">
                    {tr('Диагностика сетевых фильтров', 'Network Filter Diagnosis')}: {typeLabels[dpiBanner.type] || dpiBanner.type}
                  </strong>
                  <div class="ty-fuzzer-presets">
                    {badgeText && <span class="badge badge-off mono">{badgeText}</span>}
                    {dpiBanner.confidence > 0 && (
                      <span class="badge badge-proto">{dpiBanner.confidence}%</span>
                    )}
                  </div>
                </div>
                {singleSummary && <div class="ty-fuzzer-diag__sum">{singleSummary}</div>}
                {probeParts.length > 0 && (
                  <div class="ty-fuzzer-diag__probes mono">{probeParts.join(' · ')}</div>
                )}
                {traits.length > 0 && (
                  <div class="ty-fuzzer-diag__traits">
                    {traits.map((trait) => (
                      <span key={trait} class="badge badge-off">{traitLabels[trait] || trait}</span>
                    ))}
                  </div>
                )}
                {diag && (
                  <div class="ty-fuzzer-diag__rec">
                    <span>
                      <strong>{tr('Рекомендация:', 'Recommended:')}</strong>{' '}
                      {recName ? `${recName} ` : ''}
                      <code class="mono">{minStrat || 'preset=auto'}</code>
                    </span>
                    {canApplyRec && (
                      <button
                        type="button"
                        class="btn btn-primary btn-sm"
                        onClick={() =>
                          void applyStrategy({
                            id: 'diagnosis_recommended',
                            name: recName || tr('Рекомендованная стратегия', 'Recommended Strategy'),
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
                  </div>
                )}
              </div>
            );
          })()}

          {(running || currentStrategy || progressPct > 0) && (
            <div class="ty-fuzzer-prog">
              <div class="ty-fuzzer-row-head">
                <span class="ty-fuzzer-check">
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

          {error && <div class="badge badge-danger ty-stab__err">{error}</div>}

          <div class="ty-fuzzer-row-head">
            <div class="ty-fuzzer-presets">
              <button type="button" class={`btn btn-sm${filterMode === 'all' ? ' btn-primary' : ''}`} onClick={() => setFilterMode('all')}>
                {tr('Все', 'All')} ({results.length})
              </button>
              <button type="button" class={`btn btn-sm${filterMode === 'success' ? ' btn-primary' : ''}`} onClick={() => setFilterMode('success')}>
                {tr('Успешные', 'Success')} ({results.filter((r) => r.success).length})
              </button>
              <button type="button" class={`btn btn-sm${filterMode === 'fast' ? ' btn-primary' : ''}`} onClick={() => setFilterMode('fast')}>
                {tr('Быстрые (>1 МБ/с)', 'Fast (>1 MB/s)')}
              </button>
            </div>
            <div class="ty-fuzzer-presets">
              {bestStrategy && (
                <button type="button" class="btn btn-sm ty-fuzzer-best-btn" onClick={() => void applyStrategy(bestStrategy)}>
                  <IconCheck size={13} />
                  <span>{tr('Применить лучшую', 'Apply Best')}</span>
                </button>
              )}
              {!coreInstalled && !running && (
                <span class="badge badge-warn">{tr('Tachyon Core не установлен', 'Tachyon Core not installed')}</span>
              )}
              <button
                type="button"
                class={`btn btn-sm${running ? ' btn-danger' : ' btn-primary'}`}
                disabled={!running && !coreInstalled}
                title={!coreInstalled ? tr('Сначала установите Tachyon Core', 'Install Tachyon Core first') : undefined}
                onClick={() => void handleStartBenchmark()}
              >
                {running ? <IconCircleStop size={13} /> : <IconZap size={13} />}
                <span>{running ? tr('Остановить', 'Stop') : tr('Запустить бенчмарк', 'Start Benchmark')}</span>
              </button>
            </div>
          </div>

          <div class="ty-bench-table-wrap">
            <table class="ty-table">
              <thead>
                <tr>
                  <th style={{ width: '36px' }}>#</th>
                  <th>{tr('Стратегия и параметры', 'Strategy & Parameters')}</th>
                  <th>{tr('Статус / Цели', 'Status / Targets')}</th>
                  <th>TTFB</th>
                  <th>{tr('Скорость', 'Speed')}</th>
                  <th>{tr('Оценка', 'Score')}</th>
                  <th class="ty-num-c">{tr('Действие', 'Action')}</th>
                </tr>
              </thead>
              <tbody>
                {filteredResults.length === 0 ? (
                  <tr>
                    <td colSpan={7} class="ty-muted ty-stab__empty">
                      {tr(
                        'Результатов пока нет. Нажмите «Запустить бенчмарк».',
                        'No benchmark results yet. Click "Start Benchmark".',
                      )}
                    </td>
                  </tr>
                ) : (
                  filteredResults.map((item, idx) => {
                    const isBest = bestStrategy?.id === item.id;
                    return (
                      <tr key={`${item.id}-${idx}`} class={isBest ? 'ty-fuzzer-row--best' : undefined}>
                        <td class="ty-tabnum">{idx + 1}</td>
                        <td>
                          <div class="ty-fw-600">
                            {item.name}{' '}
                            {isBest && <span class="badge badge-on">{tr('ЛУЧШАЯ', 'BEST')}</span>}
                          </div>
                          <div class="mono ty-muted ty-fuzzer-args">{item.args}</div>
                        </td>
                        <td>
                          <span class={`badge ${item.success ? 'badge-ok' : 'badge-danger'}`}>
                            {item.success ? tr('ОК', 'OK') : tr('Сбой', 'FAIL')}
                          </span>
                          {item.total_endpoints !== undefined && item.total_endpoints > 1 && (
                            <div class="ty-muted ty-tabnum ty-fuzzer-args">
                              {item.passed_endpoints ?? 0}/{item.total_endpoints} {tr('целей', 'targets')}
                            </div>
                          )}
                          {item.sub_probes && item.sub_probes.length > 1 && (
                            <div class="ty-fuzzer-subprobes">
                              {item.sub_probes.map((sp, spIdx) => (
                                <span
                                  key={`${sp.target_name ?? spIdx}-${spIdx}`}
                                  class={`ty-fuzzer-subprobe ${sp.success ? 'is-ok' : 'is-fail'}`}
                                  title={sp.error || ''}
                                >
                                  {sp.target_name || `#${spIdx + 1}`}:{' '}
                                  {sp.success ? `${tr('ОК', 'OK')}${sp.ttfb_ms ? ` ${sp.ttfb_ms}${tr('мс', 'ms')}` : ''}` : tr('Сбой', 'FAIL')}
                                </span>
                              ))}
                            </div>
                          )}
                          {!item.success && item.error && (
                            <div class="ty-fuzzer-err">{item.error}</div>
                          )}
                        </td>
                        <td class="ty-tabnum">
                          {item.success ? (
                            <>
                              <div>{item.ttfb_ms}{tr('мс', 'ms')}</div>
                              {item.jitter_ms !== undefined && item.jitter_ms > 0 && (
                                <div class="ty-muted ty-fuzzer-args">±{item.jitter_ms}{tr('мс', 'ms')}</div>
                              )}
                            </>
                          ) : '—'}
                        </td>
                        <td class="ty-tabnum">
                          {item.success ? (
                            <>
                              <div>{(item.speed_kbps / 1024).toFixed(1)} {tr('МБ/с', 'MB/s')}</div>
                              {item.data_bytes !== undefined && item.data_bytes > 0 && (
                                <div class="ty-muted ty-fuzzer-args">{(item.data_bytes / 1024).toFixed(1)} {tr('КБ', 'KB')}</div>
                              )}
                            </>
                          ) : '—'}
                        </td>
                        <td class="ty-tabnum ty-fw-600">{item.success ? item.score : 0}</td>
                        <td class="ty-num-c ty-nowrap">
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
