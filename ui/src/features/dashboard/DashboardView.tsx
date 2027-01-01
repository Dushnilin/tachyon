import type { ComponentChildren } from 'preact';
import { useCallback, useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord, RuntimeSectionStateResponse } from '../../api/types';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { appStore, useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { ActiveClientsDrawer } from './ActiveClientsDrawer';
/* @tachyon-full-only:start */
import { AdguardCard } from './AdguardCard';
/* @tachyon-full-only:end */
import type {
  PolicyReorderRegressionItem,
  PolicyReorderWarningItem,
} from './DashboardModals';
/* @tachyon-full-only:start */
import { InboundServersStrip } from './InboundServersStrip';
/* @tachyon-full-only:end */
import {
  asBool,
  asNumber,
  asRecord,
  asString,
  buildDashboardSections,
  /* @tachyon-full-only:start */
  buildInboundSummary,
  /* @tachyon-full-only:end */
  computeAutoFullWidgetIds,
  computePolicySectionOrderWarning,
  /* @tachyon-full-only:start */
  createInboundRateTracker,
  isAdguardEnabled,
  /* @tachyon-full-only:end */
  isServerInboundsEnabled,
  loadSectionTypeFilter,
  /* @tachyon-full-only:start */
  normalizeAdblockStats,
  /* @tachyon-full-only:end */
  normalizeRoutingProfiles,
  parseConnectionsSnapshot,
  parseDashboardLayout,
  parseServicesInfo,
  readPrivacyMode,
  type AdblockPeriod,
  type AdblockStats,
  type AutoGroupInfo,
  type DashboardSectionItem,
  type DashboardSectionTypeFilter,
  type ExitCountryData,
  type PolicyOrderWarning,
  type RoutingProfilesOverview,
  type SectionMemberItem,
  type ServerInboundItem,
  type TempOverrideEntry,
} from './helpers';
import { KpiStrip } from './KpiStrip';
import { PRIORITY_PROBE_CONCURRENCY, probeWithConcurrency } from './priorityUtils';
import { RoutingSectionsCard } from './RoutingSectionsCard';
import { RoutingSummaryCard } from './RoutingSummaryCard';
import { ServicesBar } from './ServicesBar';
import { TrafficChart } from './TrafficChart';

let dashboardModalsPromise: Promise<typeof import('./DashboardModals')> | null = null;

function loadDashboardModals(): Promise<typeof import('./DashboardModals')> {
  if (!dashboardModalsPromise) {
    dashboardModalsPromise = import('./DashboardModals');
  }
  return dashboardModalsPromise;
}

function pushBounded(list: number[], val: number, max = 20): number[] {
  const next = list.length >= max ? list.slice(list.length - max + 1) : [...list];
  next.push(val);
  return next;
}

export default function DashboardView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const edition = useAppSelector((s) => s.edition);
  const capabilities = useAppSelector((s) => s.capabilities);
  const uiPrefs = useAppSelector((s) => s.uiPrefs);
  const globalStatus = useAppSelector((s) => s.status);

  const [statusData, setStatusData] = useState<JsonRecord | null>(null);
  const [snapshotLoaded, setSnapshotLoaded] = useState(false);
  const [telemetry, setTelemetry] = useState<JsonRecord | null>(null);
  const [telemetrySnapshot, setTelemetrySnapshot] = useState<JsonRecord | null>(null);
  const [connectionsRaw, setConnectionsRaw] = useState<JsonRecord | null>(null);
  const [runtimeState, setRuntimeState] = useState<RuntimeSectionStateResponse | null>(null);
  const [exitCountry, setExitCountry] = useState<ExitCountryData | null>(null);
  const [exitLoading, setExitLoading] = useState(false);

  const [coreMode, setCoreMode] = useState('rule');
  const [modeList, setModeList] = useState<string[]>(['rule', 'global', 'direct']);
  const [modeSwitching, setModeSwitching] = useState(false);
  const [profilesOverview, setProfilesOverview] = useState<RoutingProfilesOverview | null>(null);
  const [liteBusy, setLiteBusy] = useState(false);

  /* @tachyon-full-only:start */
  const [adblockPeriod, setAdblockPeriod] = useState<AdblockPeriod>('24h');
  const [adblockStats, setAdblockStats] = useState<AdblockStats>(() =>
    normalizeAdblockStats(null, '24h', !isAdguardEnabled(capabilities)),
  );
  const [adblockLoading, setAdblockLoading] = useState(false);
  /* @tachyon-full-only:end */

  const [typeFilter, setTypeFilter] = useState<DashboardSectionTypeFilter>(loadSectionTypeFilter);
  const [showHidden, setShowHidden] = useState<boolean>(Boolean(uiPrefs.dashboard_show_hidden));
  const [tailscaleStatus, setTailscaleStatus] = useState<JsonRecord | null>(null);
  const [testingAll, setTestingAll] = useState(false);
  const [latencyOverrides, setLatencyOverrides] = useState<Map<string, number>>(() => new Map());
  const [selectedOverrides, setSelectedOverrides] = useState<Map<string, string>>(() => new Map());

  const [expandedIds, setExpandedIds] = useState<Set<string>>(() => {
    try {
      if (typeof localStorage !== 'undefined') {
        const raw = localStorage.getItem('tachyon_dashboard_expanded_sections');
        if (raw) {
          const parsed = JSON.parse(raw);
          if (Array.isArray(parsed)) return new Set(parsed.map(String));
        }
      }
    } catch {
      // ignore storage errors
    }
    return new Set();
  });
  const [selectorSwitchingTag, setSelectorSwitchingTag] = useState<string | null>(null);
  const [latencyFetchingId, setLatencyFetchingId] = useState<string | null>(null);
  const [subRefreshingId, setSubRefreshingId] = useState<string | null>(null);
  const [movingPolicy, setMovingPolicy] = useState(false);
  const [exitProbes, setExitProbes] = useState<
    Map<string, { loading?: boolean; country?: string; ip?: string; error?: string }>
  >(() => new Map());
  const [tempOverrides, setTempOverrides] = useState<TempOverrideEntry[]>([]);

  const [downSpeed, setDownSpeed] = useState(0);
  const [upSpeed, setUpSpeed] = useState(0);
  const [clientsHist, setClientsHist] = useState<number[]>([]);
  const [sectionsHist, setSectionsHist] = useState<number[]>([]);
  const [trafficHist, setTrafficHist] = useState<number[]>([]);
  const [latencyHist, setLatencyHist] = useState<number[]>([]);
  const [privacyMode, setPrivacyMode] = useState<boolean>(readPrivacyMode);

  const mountedRef = useRef(true);
  const manualModeSelectedRef = useRef(false);
  const probedTagsRef = useRef<Map<string, number>>(new Map());
  /* @tachyon-full-only:start */
  const inboundRateTrackerRef = useRef(createInboundRateTracker());
  /* @tachyon-full-only:end */
  const storeRef = useRef(store);
  storeRef.current = store;
  const latencyOverridesRef = useRef(latencyOverrides);
  latencyOverridesRef.current = latencyOverrides;
  const selectedOverridesRef = useRef(selectedOverrides);
  selectedOverridesRef.current = selectedOverrides;
  const telemetryRef = useRef(telemetry);
  telemetryRef.current = telemetry;
  const telemetrySnapshotRef = useRef(telemetrySnapshot);
  telemetrySnapshotRef.current = telemetrySnapshot;
  const runtimeStateRef = useRef(runtimeState);
  runtimeStateRef.current = runtimeState;
  const lastFullRefreshRef = useRef(0);
  const bootstrapLiveRef = useRef(asRecord(bootstrap?.live));
  bootstrapLiveRef.current = asRecord(bootstrap?.live);
  const lastStoreGenRef = useRef(asNumber(asRecord(bootstrap?.live).store_generation, 0));
  /* @tachyon-full-only:start */
  const adblockAllowed = isAdguardEnabled(capabilities);
  /* @tachyon-full-only:end */

  useEffect(() => {
    mountedRef.current = true;
    const onPrivacy = () => setPrivacyMode(readPrivacyMode());
    window.addEventListener('tachyon:privacy-mode-changed', onPrivacy);
    return () => {
      mountedRef.current = false;
      window.removeEventListener('tachyon:privacy-mode-changed', onPrivacy);
    };
  }, []);

  /* @tachyon-full-only:start */
  const loadAdblock = useCallback(
    async (period: AdblockPeriod) => {
      if (!adblockAllowed) {
        setAdblockStats(normalizeAdblockStats(null, period, true));
        return;
      }
      setAdblockLoading(true);
      try {
        const res = await endpoints.dns.blockStats(period);
        if (!mountedRef.current) return;
        setAdblockStats(normalizeAdblockStats(res, period, false, false));
      } catch {
        if (!mountedRef.current) return;
        setAdblockStats(normalizeAdblockStats(null, period, false, true));
      } finally {
        if (mountedRef.current) setAdblockLoading(false);
      }
    },
    [adblockAllowed],
  );
  /* @tachyon-full-only:end */

  const refreshExitCountry = useCallback(async (refresh = false, node?: string) => {
    setExitLoading(true);
    try {
      const res = await endpoints.core.exitCountry({
        refresh: refresh || undefined,
        node: node || undefined,
      });
      if (!mountedRef.current) return;
      setExitCountry({
        ok: asBool(res.ok, true),
        country_code: asString(res.country_code),
        ip: asString(res.ip),
        source: asString(res.source),
        active_node: asString(res.active_node),
        error: asString(res.error) || undefined,
      });
    } catch (err) {
      if (!mountedRef.current) return;
      setExitCountry({
        ok: false,
        error: err instanceof Error ? err.message : tr('Ошибка запроса', 'Request failed'),
      });
    } finally {
      if (mountedRef.current) setExitLoading(false);
    }
  }, []);

  const loadTempOverrides = useCallback(async () => {
    /* @tachyon-full-only:start */
    if (edition !== 'full') return;
    try {
      const res = await endpoints.sections.tempOverrides();
      if (!mountedRef.current) return;
      const list = Array.isArray(res.overrides) ? res.overrides : [];
      setTempOverrides(
        list.map((raw) => {
          const r = asRecord(raw);
          return {
            section_id: asString(r.section_id),
            section_label: asString(r.section_label) || undefined,
            target_tag: asString(r.target_tag),
            revert_tag: asString(r.revert_tag),
            created_at: asNumber(r.created_at, 0),
            expires_at: asNumber(r.expires_at, 0),
            remaining_secs: asNumber(r.remaining_secs, 0),
            ttl_secs: asNumber(r.ttl_secs, 0),
            reason: asString(r.reason),
          };
        }).filter((o) => Boolean(o.section_id)),
      );
    } catch {
      // ignore polling error when temp-overrides unsupported
    }
    /* @tachyon-full-only:end */
  }, [edition]);

  const loadDashboardSnapshot = useCallback(
    async (mode: 'full' | 'light' = 'full') => {
      let nextTelemetry = telemetryRef.current;
      let nextSnapshot = telemetrySnapshotRef.current;
      let nextConnsRaw: JsonRecord | null = null;
      let nextRt = runtimeStateRef.current;
      let connsLoaded = false;

      if (mode === 'light') {
        const [statusRes, telRes, connRes] = await Promise.allSettled([
          endpoints.core.status(),
          endpoints.monitoring.telemetry(),
          endpoints.core.connections(),
        ]);

        if (!mountedRef.current) return;

        if (statusRes.status === 'fulfilled') {
          setStatusData(statusRes.value as JsonRecord);
          appStore.setState({ status: statusRes.value });
        }
        if (telRes.status === 'fulfilled') {
          nextTelemetry = telRes.value;
          telemetryRef.current = nextTelemetry;
          setTelemetry(nextTelemetry);
        }
        if (connRes.status === 'fulfilled') {
          nextConnsRaw = connRes.value;
          connsLoaded = true;
          setConnectionsRaw(nextConnsRaw);
        }
      } else {
        const [statusRes, telRes, snapRes, connRes, modeRes, profRes, rtRes] =
          await Promise.allSettled([
            endpoints.core.status(),
            endpoints.monitoring.telemetry(),
            endpoints.core.telemetrySnapshot(),
            endpoints.core.connections(),
            endpoints.core.mode(),
            endpoints.routingProfiles.list(),
            endpoints.runtime.sectionState(),
          ]);

        if (!mountedRef.current) return;

        lastFullRefreshRef.current = Date.now();

        if (statusRes.status === 'fulfilled') {
          setStatusData(statusRes.value as JsonRecord);
          appStore.setState({ status: statusRes.value });
        }
        if (telRes.status === 'fulfilled') {
          nextTelemetry = telRes.value;
          telemetryRef.current = nextTelemetry;
          setTelemetry(nextTelemetry);
        }
        if (snapRes.status === 'fulfilled') {
          nextSnapshot = snapRes.value;
          telemetrySnapshotRef.current = nextSnapshot;
          setTelemetrySnapshot(nextSnapshot);
        }
        if (connRes.status === 'fulfilled') {
          nextConnsRaw = connRes.value;
          connsLoaded = true;
          setConnectionsRaw(nextConnsRaw);
        }
        if (modeRes.status === 'fulfilled') {
          const m = asString(modeRes.value.mode, 'rule').trim();
          if (m) setCoreMode(m);
          const list = Array.isArray(modeRes.value.mode_list)
            ? modeRes.value.mode_list.map((v) => asString(v).trim()).filter(Boolean)
            : [];
          if (list.length > 0) setModeList(list);
        }
        if (profRes.status === 'fulfilled') {
          const nextOv = normalizeRoutingProfiles(profRes.value);
          if (nextOv && manualModeSelectedRef.current) {
            setProfilesOverview({ ...nextOv, mode: 'manual' });
          } else {
            setProfilesOverview(nextOv);
          }
        }
        if (rtRes.status === 'fulfilled') {
          nextRt = rtRes.value;
          runtimeStateRef.current = nextRt;
          setRuntimeState(nextRt);
        }
      }

      const liveObj = asRecord(nextTelemetry?.live ?? bootstrapLiveRef.current);
      const nextStoreGen = asNumber(
        asRecord(nextTelemetry).store_generation || liveObj.store_generation,
        0,
      );
      if (nextStoreGen > lastStoreGenRef.current) {
        lastStoreGenRef.current = nextStoreGen;
        const [freshStoreRes, freshRtRes] = await Promise.allSettled([
          endpoints.store.get(),
          endpoints.runtime.sectionState(),
        ]);
        if (!mountedRef.current) return;
        if (freshStoreRes.status === 'fulfilled' && freshStoreRes.value) {
          storeRef.current = freshStoreRes.value;
          appStore.setState({ store: freshStoreRes.value });
        }
        if (freshRtRes.status === 'fulfilled' && freshRtRes.value) {
          nextRt = freshRtRes.value;
          runtimeStateRef.current = nextRt;
          setRuntimeState(nextRt);
        }
      }
      const failoverGroups =
        asRecord(nextSnapshot?.failover).groups ?? asRecord(nextTelemetry?.failover).groups;
      const parsedNow = parseConnectionsSnapshot(nextConnsRaw, storeRef.current, liveObj);
      const secsNow = buildDashboardSections(
        storeRef.current,
        nextRt,
        parsedNow,
        latencyOverridesRef.current,
        selectedOverridesRef.current,
        liveObj,
        failoverGroups,
      );
      const latVals = secsNow.map((s) => s.latencyMs).filter((ms) => ms > 0);
      const avgLat =
        latVals.length > 0 ? Math.round(latVals.reduce((sum, v) => sum + v, 0) / latVals.length) : 0;
      if (connsLoaded) {
        setClientsHist((prev) => pushBounded(prev, parsedNow.clients.length));
      }
      setSectionsHist((prev) => pushBounded(prev, secsNow.length));
      setLatencyHist((prev) => pushBounded(prev, avgLat));
      setSnapshotLoaded(true);
      if (mode === 'full') {
        void loadTempOverrides();
      }
    },
    [loadTempOverrides],
  );

  useEffect(() => {
    void loadDashboardSnapshot('full');
    void refreshExitCountry(false);
    let tickCount = 0;
    const timer = window.setInterval(() => {
      if (document.hidden) return;
      tickCount += 1;
      if (tickCount % 6 === 0) {
        void loadDashboardSnapshot('full');
      } else {
        void loadDashboardSnapshot('light');
      }
    }, 5000);
    const onVisibilityChange = () => {
      if (document.hidden) return;
      const elapsed = Date.now() - lastFullRefreshRef.current;
      if (elapsed >= 30_000) {
        tickCount = 0;
        void loadDashboardSnapshot('full');
      } else {
        void loadDashboardSnapshot('light');
      }
    };
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange', onVisibilityChange);
    };
  }, [loadDashboardSnapshot, refreshExitCountry]);

  /* @tachyon-full-only:start */
  useEffect(() => {
    void loadAdblock(adblockPeriod);
  }, [adblockPeriod, loadAdblock]);
  /* @tachyon-full-only:end */

  const liveObj = useMemo(
    () => asRecord(telemetry?.live ?? bootstrap?.live),
    [telemetry?.live, bootstrap?.live],
  );

  const servicesInfo = useMemo(
    () =>
      parseServicesInfo(
        statusData ?? (globalStatus as JsonRecord | null),
        telemetry,
        asRecord(bootstrap?.live),
        asRecord(bootstrap?.system),
      ),
    [statusData, globalStatus, telemetry, bootstrap?.live, bootstrap?.system],
  );

  const tailscaleEnabled = asBool(asRecord(store?.settings).tailscale_enabled, false);
  useEffect(() => {
    if (!tailscaleEnabled || !servicesInfo.tachyonRunning) {
      setTailscaleStatus(null);
      return;
    }
    let active = true;
    endpoints.tailscale
      .status()
      .then((res) => {
        if (active) setTailscaleStatus(res);
      })
      .catch(() => {
        if (active) setTailscaleStatus(null);
      });
    return () => {
      active = false;
    };
  }, [tailscaleEnabled, servicesInfo.tachyonRunning]);

  const parsedConns = useMemo(
    () => parseConnectionsSnapshot(connectionsRaw, store, liveObj),
    [connectionsRaw, store, liveObj],
  );

  const sections = useMemo(
    () =>
      buildDashboardSections(
        store,
        runtimeState,
        parsedConns,
        latencyOverrides,
        selectedOverrides,
        liveObj,
        asRecord(telemetrySnapshot?.failover).groups ?? asRecord(telemetry?.failover).groups,
      ),
    [
      store,
      runtimeState,
      parsedConns,
      latencyOverrides,
      selectedOverrides,
      liveObj,
      telemetrySnapshot?.failover,
      telemetry?.failover,
    ],
  );

  const primaryProxySection = useMemo(
    () => sections.find((s) => s.category === 'proxy' && s.activeTag) ?? sections[0],
    [sections],
  );

  const policyWarning = useMemo(() => computePolicySectionOrderWarning(store), [store]);

  /* @tachyon-full-only:start */
  const inboundSummary = useMemo(
    () =>
      buildInboundSummary(
        store,
        parsedConns,
        asRecord(runtimeState?.errors),
        inboundRateTrackerRef.current,
      ),
    [store, parsedConns, runtimeState?.errors],
  );
  /* @tachyon-full-only:end */

  const avgLatencyMs = useMemo(() => {
    const vals = sections.map((s) => s.latencyMs).filter((ms) => ms > 0);
    if (vals.length === 0) return 0;
    return Math.round(vals.reduce((sum, v) => sum + v, 0) / vals.length);
  }, [sections]);

  const handleTrafficSample = useCallback((down: number, up: number) => {
    setDownSpeed(down);
    setUpSpeed(up);
    setTrafficHist((prev) => pushBounded(prev, down + up));
  }, []);

  const handleChangeMode = useCallback(async (nextMode: string) => {
    setModeSwitching(true);
    try {
      await endpoints.core.setMode(nextMode);
      if (!mountedRef.current) return;
      manualModeSelectedRef.current = true;
      setCoreMode(nextMode);
      setProfilesOverview((prev) =>
        prev ? { ...prev, mode: 'manual', active_profile: nextMode } : prev,
      );
      showToast(
        tr(`Режим ядра переключён: ${nextMode}`, `Core mode switched: ${nextMode}`),
        'success',
      );
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось переключить режим ядра', 'Failed to switch core mode'),
        'error',
      );
    } finally {
      if (mountedRef.current) setModeSwitching(false);
    }
  }, []);

  const handleActivateProfile = useCallback(async (profile: string) => {
    setModeSwitching(true);
    try {
      const res = await endpoints.routingProfiles.activate({ profile });
      if (!mountedRef.current) return;
      manualModeSelectedRef.current = profile !== 'auto';
      const nextOv = normalizeRoutingProfiles(res);
      if (nextOv) setProfilesOverview(nextOv);
      if (profile === 'auto') setCoreMode('rule');
      showToast(
        tr(`Сценарий переключён: ${profile}`, `Routing profile switched: ${profile}`),
        'success',
      );
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось переключить сценарий', 'Failed to switch routing profile'),
        'error',
      );
    } finally {
      if (mountedRef.current) setModeSwitching(false);
    }
  }, []);

  const handleToggleLiteMode = useCallback(async () => {
    const next = !servicesInfo.liteMode;
    setLiteBusy(true);
    try {
      await endpoints.config.saveSettings({ lite_mode: next });
      if (!mountedRef.current) return;
      setStatusData((prev) => ({ ...(prev ?? {}), lite_mode: next ? 1 : 0 }));
      showToast(
        next
          ? tr('Эко-режим Lite включён', 'Lite eco mode enabled')
          : tr('Эко-режим Lite выключен', 'Lite eco mode disabled'),
        'success',
      );
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось переключить эко-режим', 'Failed to toggle Lite mode'),
        'error',
      );
    } finally {
      if (mountedRef.current) setLiteBusy(false);
    }
  }, [servicesInfo.liteMode]);

  const probeNodeDelay = useCallback(async (tag: string): Promise<number> => {
    try {
      const res = await endpoints.core.nodeDelay({ tag, timeout: 8000 });
      const delay = asNumber(res.delay_ms ?? res.delay ?? res.latency_ms, 0);
      if (mountedRef.current) {
        setLatencyOverrides((prev) => {
          const next = new Map(prev);
          next.set(tag, delay > 0 ? delay : -1);
          return next;
        });
      }
      return delay;
    } catch {
      if (mountedRef.current) {
        setLatencyOverrides((prev) => {
          const next = new Map(prev);
          next.set(tag, -1);
          return next;
        });
      }
      return -1;
    }
  }, []);

  useEffect(() => {
    if (!snapshotLoaded || !servicesInfo.tachyonRunning) return;
    const now = Date.now();
    const pending = sections.filter((sec) => {
      if (sec.category !== 'proxy' || sec.latencyMs > 0) return false;
      const target = sec.activeTag || sec.members[0]?.tag;
      if (!target) return false;
      const last = probedTagsRef.current.get(target);
      return last === undefined || now - last >= 30_000;
    });
    if (pending.length === 0) return;
    for (const sec of pending) {
      const target = sec.activeTag || sec.members[0]?.tag;
      if (!target) continue;
      probedTagsRef.current.set(target, now);
      void probeNodeDelay(target).then((delay) => {
        if (delay > 0 && mountedRef.current) {
          setLatencyOverrides((prev) => {
            const next = new Map(prev);
            next.set(sec.id, delay);
            return next;
          });
        }
      });
    }
  }, [snapshotLoaded, servicesInfo.tachyonRunning, sections, probeNodeDelay]);

  const handleTestSectionLatency = useCallback(
    async (sec: DashboardSectionItem) => {
      setLatencyFetchingId(sec.id);
      try {
        if (expandedIds.has(sec.id) && sec.members.length > 0) {
          await probeWithConcurrency(sec.members, PRIORITY_PROBE_CONCURRENCY, async (m) => {
            const delay = await probeNodeDelay(m.tag);
            if (m.tag === sec.activeTag && delay > 0 && mountedRef.current) {
              setLatencyOverrides((prev) => {
                const next = new Map(prev);
                next.set(sec.id, delay);
                return next;
              });
            }
            return delay;
          });
        } else {
          const target = sec.activeTag || sec.members[0]?.tag;
          if (!target) return;
          const delay = await probeNodeDelay(target);
          if (delay > 0 && mountedRef.current) {
            setLatencyOverrides((prev) => {
              const next = new Map(prev);
              next.set(sec.id, delay);
              return next;
            });
          }
        }
      } finally {
        if (mountedRef.current) setLatencyFetchingId((cur) => (cur === sec.id ? null : cur));
      }
    },
    [probeNodeDelay, expandedIds],
  );

  const handleTestNodeLatency = useCallback(
    async (sectionId: string, tag: string) => {
      const delay = await probeNodeDelay(tag);
      const sec = sections.find((s) => s.id === sectionId);
      if (sec && sec.activeTag === tag && delay > 0 && mountedRef.current) {
        setLatencyOverrides((prev) => {
          const next = new Map(prev);
          next.set(sectionId, delay);
          return next;
        });
      }
    },
    [probeNodeDelay, sections],
  );

  const handleTestAllSections = useCallback(async () => {
    setTestingAll(true);
    try {
      await Promise.allSettled(
        sections
          .filter((sec) => sec.category === 'proxy' && sec.members.length > 0)
          .map(async (sec) => {
            const target = sec.activeTag || sec.members[0]?.tag;
            if (!target) return;
            const delay = await probeNodeDelay(target);
            if (delay > 0 && mountedRef.current) {
              setLatencyOverrides((prev) => {
                const next = new Map(prev);
                next.set(sec.id, delay);
                return next;
              });
            }
          }),
      );
    } finally {
      if (mountedRef.current) setTestingAll(false);
    }
  }, [sections, probeNodeDelay]);

  const handleSelectSectionNode = useCallback(async (sectionId: string, tag: string) => {
    setSelectorSwitchingTag(tag);
    try {
      await endpoints.sections.selectNode({ section_id: sectionId, tag });
      if (!mountedRef.current) return;
      const isAutoGroupTag =
        tag.startsWith('bal-') ||
        sections.some((s) => s.id === sectionId && s.autoGroups.some((ag) => ag.groupTag === tag));
      setSelectedOverrides((prev) => {
        const next = new Map(prev);
        next.set(sectionId, tag);
        return next;
      });
      setLatencyOverrides((prev) => {
        if (!prev.has(sectionId)) return prev;
        const next = new Map(prev);
        next.delete(sectionId);
        return next;
      });
      if (isAutoGroupTag) {
        void Promise.allSettled([
          endpoints.runtime.sectionState(),
          endpoints.core.telemetrySnapshot(),
        ]).then(([rtRes, snapRes]) => {
          if (!mountedRef.current) return;
          const rtVal = rtRes.status === 'fulfilled' ? rtRes.value : null;
          const snapVal = snapRes.status === 'fulfilled' ? snapRes.value : null;
          if (rtVal) setRuntimeState(rtVal);
          if (snapVal) setTelemetrySnapshot(snapVal);
          const prioSelected = asString(asRecord(asRecord(rtVal?.priority)[sectionId]).selected_tag).trim();
          const snapGroups = Array.isArray(asRecord(snapVal?.failover).groups)
            ? (asRecord(snapVal?.failover).groups as unknown[])
            : [];
          const snapConfirmed = snapGroups.some((raw) => {
            const g = asRecord(raw);
            const gTag = asString(g.tag ?? g.group).trim();
            return (
              (gTag === `sel-${sectionId}` || gTag === sectionId) &&
              asString(g.current ?? g.selected ?? g.selected_tag).trim() === tag
            );
          });
          if (prioSelected === tag || snapConfirmed) {
            setSelectedOverrides((prev) => {
              if (prev.get(sectionId) !== tag) return prev;
              const next = new Map(prev);
              next.delete(sectionId);
              return next;
            });
          }
        });
      }
      showToast(tr('Активный узел обновлён', 'Active node updated'), 'success');
      if (primaryProxySection?.id === sectionId) {
        void refreshExitCountry(true, tag);
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка переключения', 'Switch failed'), 'error');
    } finally {
      if (mountedRef.current) setSelectorSwitchingTag((cur) => (cur === tag ? null : cur));
    }
  }, [sections, primaryProxySection?.id, refreshExitCountry]);

  const handleRefreshSubs = useCallback(async (sectionId: string, sourceId?: string) => {
    setSubRefreshingId(sourceId ?? sectionId);
    try {
      await endpoints.sources.refresh({ id: sourceId ?? sectionId });
      const [freshStoreRes, freshRtRes] = await Promise.allSettled([
        endpoints.store.get(),
        endpoints.runtime.sectionState(),
      ]);
      if (!mountedRef.current) return;
      if (freshStoreRes.status === 'rejected') throw freshStoreRes.reason;
      storeRef.current = freshStoreRes.value;
      appStore.setState({ store: freshStoreRes.value });
      if (freshRtRes.status === 'fulfilled' && freshRtRes.value) {
        runtimeStateRef.current = freshRtRes.value;
        setRuntimeState(freshRtRes.value);
      }
      showToast(tr('Подписки обновлены', 'Subscriptions refreshed'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка обновления подписок', 'Failed to refresh subscriptions'), 'error');
    } finally {
      if (mountedRef.current) setSubRefreshingId(null);
    }
  }, []);

  const handleCopyNodeLink = useCallback(
    async (sectionId: string, tag: string) => {
      try {
        const cachedLinks = asRecord(asRecord(runtimeState?.section_cache)[sectionId]).links;
        let link = asString(asRecord(cachedLinks)[tag]).trim();
        if (!link) {
          const res = await endpoints.core.proxiesLink({ name: tag });
          link = asString(res.link ?? res.url ?? res.uri).trim();
        }
        if (!link) throw new Error(tr('Ссылка не найдена', 'Link not found'));
        await navigator.clipboard.writeText(link);
        showToast(tr('Ссылка скопирована', 'Link copied'), 'success');
      } catch (err) {
        showToast(err instanceof Error ? err.message : tr('Не удалось скопировать ссылку', 'Failed to copy link'), 'error');
      }
    },
    [runtimeState?.section_cache],
  );

  const handleProbeExitCountry = useCallback(async (tag: string) => {
    setExitProbes((prev) => {
      const next = new Map(prev);
      next.set(tag, { loading: true });
      return next;
    });
    try {
      const res = await endpoints.core.nodeExit({ tag });
      if (!mountedRef.current) return;
      const country = asString(res.country_code ?? res.country).toUpperCase();
      const ip = asString(res.ip);
      const error = !asBool(res.ok, Boolean(country || ip))
        ? asString(res.error, tr('Ошибка', 'Error'))
        : undefined;
      setExitProbes((prev) => {
        const next = new Map(prev);
        next.set(tag, { loading: false, country, ip, error });
        return next;
      });
    } catch (err) {
      if (!mountedRef.current) return;
      setExitProbes((prev) => {
        const next = new Map(prev);
        next.set(tag, { loading: false, error: err instanceof Error ? err.message : tr('Ошибка', 'Error') });
        return next;
      });
    }
  }, []);

  const handleOpenPinSites = useCallback((sec: DashboardSectionItem, member: SectionMemberItem) => {
    void import('./PinSitesModal').then((mod) => {
      mod.openPinSitesToServerModal(sec, member);
    });
  }, []);

  const handleOpenTempOverride = useCallback(
    (sec: DashboardSectionItem, member: SectionMemberItem) => {
      /* @tachyon-full-only:start */
      void import('./TempOverrideModal').then((mod) => {
        mod.openTempOverrideModal(sec.id, member.tag, member.label, (entry) => {
          if (entry) {
            setTempOverrides((prev) => [
              ...prev.filter((item) => item.section_id !== sec.id),
              entry,
            ]);
          }
          void loadTempOverrides();
        });
      });
      /* @tachyon-full-only:end */
      void sec;
      void member;
    },
    [loadTempOverrides],
  );

  const handleClearTempOverride = useCallback(
    async (sectionId: string) => {
      /* @tachyon-full-only:start */
      try {
        await endpoints.sections.clearTempOverrides({ section_id: sectionId });
        if (!mountedRef.current) return;
        setTempOverrides((prev) => prev.filter((item) => item.section_id !== sectionId));
        showToast(tr('Временное закрепление отменено', 'Temporary override cleared'), 'success');
      } catch (err) {
        showToast(err instanceof Error ? err.message : tr('Ошибка отмены', 'Failed to clear override'), 'error');
      }
      /* @tachyon-full-only:end */
      void sectionId;
    },
    [],
  );

  const executePolicyReorder = useCallback(async (warning: PolicyOrderWarning) => {
    setMovingPolicy(true);
    try {
      const order = (Array.isArray(storeRef.current?.sections)
        ? (storeRef.current?.sections as JsonRecord[])
        : []
      ).map((s) => asString(s.id ?? s['.name']));
      for (const move of warning.moves) {
        const from = order.indexOf(move.from);
        if (from < 0) continue;
        const next = order.filter((_, i) => i !== from);
        const to = next.indexOf(move.to);
        if (to < 0) continue;
        await endpoints.sections.reorder({ id: move.from, to_index: to });
        next.splice(to, 0, move.from);
        order.splice(0, order.length, ...next);
      }
      const freshStore = await endpoints.store.get();
      if (!mountedRef.current) return;
      appStore.setState({ store: freshStore });
      showToast(tr('Порядок секций обновлён', 'Section order updated'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка изменения порядка', 'Failed to reorder sections'), 'error');
    } finally {
      if (mountedRef.current) setMovingPolicy(false);
    }
  }, []);

  const handleMovePolicySectionsAbove = useCallback(
    async (warning: PolicyOrderWarning) => {
      try {
        const res = await endpoints.diagnostics.previewSectionReorder(warning.moves);
        const plan = asRecord(res.plan ?? res);
        const normalizeWarning = (raw: unknown): PolicyReorderWarningItem | null => {
          if (typeof raw === 'string') return raw.trim() || null;
          if (!raw || typeof raw !== 'object') return null;
          const obj = asRecord(raw);
          return {
            code: asString(obj.code).trim() || undefined,
            message: asString(obj.message).trim() || undefined,
            section_id: asString(obj.section_id).trim() || undefined,
            shadowed_by: asString(obj.shadowed_by).trim() || undefined,
            sample: asString(obj.sample).trim() || undefined,
          };
        };
        const normalizeRegression = (raw: unknown): PolicyReorderRegressionItem | null => {
          if (typeof raw === 'string') return raw.trim() || null;
          if (!raw || typeof raw !== 'object') return null;
          const obj = asRecord(raw);
          return {
            target: asString(obj.target).trim() || undefined,
            before_section: asString(obj.before_section).trim() || undefined,
            before_outbound: asString(obj.before_outbound).trim() || undefined,
            after_section: asString(obj.after_section).trim() || undefined,
            after_outbound: asString(obj.after_outbound).trim() || undefined,
            undetermined: asBool(obj.undetermined, false) || undefined,
            reason: asString(obj.reason).trim() || undefined,
            message: asString(obj.message).trim() || undefined,
          };
        };
        const warnings = Array.isArray(plan.route_warnings)
          ? plan.route_warnings.map(normalizeWarning).filter((x): x is PolicyReorderWarningItem => x !== null)
          : [];
        const regressions = Array.isArray(plan.route_regressions)
          ? plan.route_regressions.map(normalizeRegression).filter((x): x is PolicyReorderRegressionItem => x !== null)
          : [];
        if (warnings.length > 0 || regressions.length > 0) {
          void loadDashboardModals().then((mod) => {
            mod.openPolicyReorderConflictModal(warnings, regressions, () => {
              void executePolicyReorder(warning);
            });
          });
          return;
        }
      } catch {
        // proceed with reorder even if preflight endpoint failed
      }
      await executePolicyReorder(warning);
    },
    [executePolicyReorder],
  );

  const handleOpenStrategyModal = useCallback(
    (section: DashboardSectionItem, autoGroup?: AutoGroupInfo, onReturnToInspector?: () => void) => {
      const kind = autoGroup?.kind ?? section.strategyType;
      void loadDashboardModals().then((mod) => {
        if (kind === 'priority') {
          mod.openPriorityDetailsModal(
            section,
            handleSelectSectionNode,
            probeNodeDelay,
            autoGroup,
            onReturnToInspector,
          );
        } else {
          mod.openUrlTestDetailsModal(
            section,
            handleSelectSectionNode,
            probeNodeDelay,
            autoGroup,
            onReturnToInspector,
          );
        }
      });
    },
    [handleSelectSectionNode, probeNodeDelay],
  );

  const navigateTo = useCallback((navKey: string) => {
    appStore.setState({ activeNav: navKey });
  }, []);

  const handleEditSection = useCallback(
    (section: DashboardSectionItem) => {
      const curStore = storeRef.current;
      const rawSections = Array.isArray(curStore?.sections)
        ? (curStore.sections as JsonRecord[])
        : [];
      const initial = rawSections.find((s) => asString(s.id ?? s['.name']) === section.id) ?? null;
      if (!initial) {
        navigateTo('section:sections');
        return;
      }
      void import('../routes/SectionModal').then((mod) => {
        openModal({
          id: 'dashboard-section-edit',
          title: `${tr('Настроить', 'Configure')}: ${section.label}`,
          size: 'xl',
          content: (
            <mod.SectionModal
              initial={initial}
              allSections={rawSections}
              conditions={Array.isArray(curStore?.conditions) ? (curStore.conditions as JsonRecord[]) : []}
              sources={
                Array.isArray(curStore?.outbound_sources)
                  ? (curStore.outbound_sources as JsonRecord[])
                  : Array.isArray(curStore?.sources)
                    ? (curStore.sources as JsonRecord[])
                    : []
              }
              balancers={Array.isArray(curStore?.balancers) ? (curStore.balancers as JsonRecord[]) : []}
              groups={
                Array.isArray(curStore?.outbound_groups)
                  ? (curStore.outbound_groups as JsonRecord[])
                  : Array.isArray(curStore?.groups)
                    ? (curStore.groups as JsonRecord[])
                    : []
              }
              onClose={() => closeModal('dashboard-section-edit')}
              onSaved={() => {
                void endpoints.store.get().then((fresh) => {
                  appStore.setState({ store: fresh });
                });
              }}
            />
          ),
        });
      });
    },
    [navigateTo],
  );

  const handleOpenSectionInspector = useCallback(
    (section: DashboardSectionItem) => {
      void import('./SectionInspectorModal').then((mod) => {
        mod.openSectionInspectorModal({
          initialSectionId: section.id,
          sections,
          showHidden,
          selectorSwitchingTag,
          tempOverrides,
          exitProbes,
          onSelectNode: (secId, tag) => void handleSelectSectionNode(secId, tag),
          onTestSectionLatency: (sec) => void handleTestSectionLatency(sec),
          onTestNodeLatency: (secId, tag) => void handleTestNodeLatency(secId, tag),
          onRefreshSubs: (secId, srcId) => void handleRefreshSubs(secId, srcId),
          onCopyNodeLink: (secId, tag) => void handleCopyNodeLink(secId, tag),
          onPinSites: handleOpenPinSites,
          onTempOverride: edition === 'full' ? handleOpenTempOverride : undefined,
          onClearTempOverride: edition === 'full' ? (secId) => void handleClearTempOverride(secId) : undefined,
          onProbeExitCountry: (tag) => void handleProbeExitCountry(tag),
          onOpenAutoGroupDetails: (sec, ag) =>
            handleOpenStrategyModal(sec, ag, () => handleOpenSectionInspector(sec)),
          onOpenCondition: () => navigateTo('section:conditions'),
          onEditSection: handleEditSection,
          onOpenRoutes: () => navigateTo('section:sections'),
        });
      });
    },
    [
      sections,
      showHidden,
      selectorSwitchingTag,
      tempOverrides,
      exitProbes,
      edition,
      handleSelectSectionNode,
      handleTestSectionLatency,
      handleTestNodeLatency,
      handleRefreshSubs,
      handleCopyNodeLink,
      handleOpenPinSites,
      handleOpenTempOverride,
      handleClearTempOverride,
      handleProbeExitCountry,
      handleOpenStrategyModal,
      handleEditSection,
      navigateTo,
    ],
  );

  const toggleExpand = useCallback((sectionId: string) => {
    setExpandedIds((prev) => {
      const next = new Set(prev);
      if (next.has(sectionId)) next.delete(sectionId);
      else next.add(sectionId);
      try {
        if (typeof localStorage !== 'undefined') {
          localStorage.setItem('tachyon_dashboard_expanded_sections', JSON.stringify(Array.from(next)));
        }
      } catch {
        // ignore storage errors
      }
      return next;
    });
  }, []);

  const layout = useMemo(() => parseDashboardLayout(uiPrefs), [uiPrefs]);
  const autoFullIds = useMemo(() => computeAutoFullWidgetIds(layout.widgets), [layout.widgets]);
  const placementOf = (id: string) => layout.widgets.find((w) => w.id === id);

  const openIconPicker = useCallback((section: DashboardSectionItem) => {
    void import('./DashboardCustomizeModal').then((mod) => {
      mod.openSectionIconPickerModal(section);
    });
  }, []);

  const settings = asRecord(store?.settings);
  const system = asRecord(telemetry?.system ?? bootstrap?.system);
  const showInbounds = isServerInboundsEnabled(edition, capabilities);

  let inboundsNode: ComponentChildren = null;
  /* @tachyon-full-only:start */
  const openServerSettingsModal = (srv: ServerInboundItem) => {
    const rawServers = Array.isArray(store?.servers) ? (store?.servers as JsonRecord[]) : [];
    const rawSections = Array.isArray(store?.sections) ? (store?.sections as JsonRecord[]) : [];
    const initial = rawServers.find((s) => asString(s.id ?? s['.name']) === srv.id) ?? null;
    void import('../clients/ServerModal').then((mod) => {
      openModal({
        id: 'dashboard-server-settings',
        title: `${tr('Настройки сервера', 'Server Settings')}: ${srv.label}`,
        size: 'lg',
        content: (
          <mod.ServerModal
            initial={initial}
            sections={rawSections}
            onClose={() => closeModal('dashboard-server-settings')}
            onSaved={() => {
              void endpoints.store.get().then((fresh) => {
                appStore.setState({ store: fresh });
              });
            }}
          />
        ),
      });
    });
  };
  const openServerSubModal = () => {
    const rawServers = Array.isArray(store?.servers) ? (store?.servers as JsonRecord[]) : [];
    void import('../clients/ServerSubscriptionModal').then((mod) => {
      openModal({
        id: 'dashboard-server-subscription',
        title: tr('Общая подписка (URL / QR)', 'Shared Subscription (URL / QR)'),
        size: 'lg',
        content: (
          <mod.ServerSubscriptionModal
            settings={settings}
            servers={rawServers}
            onClose={() => closeModal('dashboard-server-subscription')}
            onSaved={() => {
              void endpoints.store.get().then((fresh) => {
                appStore.setState({ store: fresh });
              });
            }}
          />
        ),
      });
    });
  };
  if (showInbounds) {
    inboundsNode = (
      <InboundServersStrip
        summary={inboundSummary}
        isRunning={servicesInfo.tachyonRunning}
        viewMode={placementOf('inbounds')?.view}
        onOpenSubscription={openServerSubModal}
        onOpenServers={() => navigateTo('server')}
        onShowServerQr={(srv) => {
          void loadDashboardModals().then((mod) => {
            mod.openServerShareQrModal(srv);
          });
        }}
        onOpenServerSettings={openServerSettingsModal}
        onOpenServerClients={(srv) => {
          void loadDashboardModals().then((mod) => {
            mod.openInboundClientsModal(srv, servicesInfo.tachyonRunning);
          });
        }}
      />
    );
  }
  /* @tachyon-full-only:end */

  const renderWidget = (id: string, view?: string): ComponentChildren => {
    switch (id) {
      case 'kpi':
        return (
          <KpiStrip
            viewMode={view}
            metrics={{
              activeClients: parsedConns.clients.length,
              activeConnections: parsedConns.totalConnections,
              activeSections: sections.length,
              isLiteMode: servicesInfo.liteMode,
              proxyMode: asString(system.inbound_mode ?? settings.proxy_mode, 'tproxy'),
              downloadTotal: parsedConns.downloadTotal,
              uploadTotal: parsedConns.uploadTotal,
              downSpeed,
              upSpeed,
              avgLatencyMs,
              clientsHistory: clientsHist,
              sectionsHistory: sectionsHist,
              trafficHistory: trafficHist,
              latencyHistory: latencyHist,
            }}
          />
        );
      case 'traffic_chart':
        return (
          <TrafficChart
            enabled={servicesInfo.tachyonRunning}
            viewMode={view}
            onSample={handleTrafficSample}
          />
        );
      case 'system_status':
        return (
          <RoutingSummaryCard
            isRunning={servicesInfo.tachyonRunning}
            isLiteMode={servicesInfo.liteMode}
            liteBusy={liteBusy}
            mode={coreMode}
            modeList={modeList}
            modeSwitching={modeSwitching}
            profilesOverview={profilesOverview}
            connectionsCount={parsedConns.totalConnections}
            activeSectionsCount={sections.length}
            activeClientsCount={parsedConns.clients.length}
            cpuLoadPercent={servicesInfo.cpuLoadPercent}
            cpuTempC={servicesInfo.cpuTempC}
            settings={settings}
            system={system}
            exitCountry={exitCountry}
            exitCountryLoading={exitLoading}
            privacyMode={privacyMode}
            viewMode={view}
            onRefreshExitCountry={() =>
              void refreshExitCountry(true, primaryProxySection?.activeTag || undefined)
            }
            onChangeMode={(m) => void handleChangeMode(m)}
            onActivateProfile={(p) => void handleActivateProfile(p)}
            onToggleLiteMode={() => void handleToggleLiteMode()}
          />
        );
      case 'router_services':
        return <ServicesBar info={servicesInfo} viewMode={view} />;
      case 'inbounds':
        return inboundsNode;
      case 'active_clients':
        return (
          <ActiveClientsDrawer
            clients={parsedConns.clients}
            topDomains={parsedConns.topDomains}
            viewMode={view}
            onOpenClients={() => navigateTo('monitoring')}
          />
        );
      case 'routing_sections':
        return (
          <RoutingSectionsCard
            sections={sections}
            typeFilter={typeFilter}
            showHidden={showHidden}
            testingAll={testingAll}
            viewMode={view}
            expandedIds={expandedIds}
            policyWarning={policyWarning}
            movingPolicy={movingPolicy}
            tempOverrides={tempOverrides}
            selectorSwitchingTag={selectorSwitchingTag}
            exitProbes={exitProbes}
            latencyFetchingId={latencyFetchingId}
            subRefreshingId={subRefreshingId}
            onToggleExpand={toggleExpand}
            onMovePolicySectionsAbove={(w) => void handleMovePolicySectionsAbove(w)}
            onOpenSectionTypes={() => {
              void loadDashboardModals().then((mod) => {
                mod.openSectionTypesModal(typeFilter, setTypeFilter);
              });
            }}
            onToggleShowHidden={() => {
              const next = !showHidden;
              setShowHidden(next);
              const curPrefs = appStore.getState().uiPrefs;
              appStore.setState({
                uiPrefs: { ...curPrefs, dashboard_show_hidden: next },
              });
              void endpoints.prefs.save({ dashboard_show_hidden: next }).catch(() => {});
            }}
            onTestAll={() => void handleTestAllSections()}
            onOpenStrategyModal={handleOpenStrategyModal}
            onTestSectionLatency={(sec) => void handleTestSectionLatency(sec)}
            onTestNodeLatency={(secId, tag) => void handleTestNodeLatency(secId, tag)}
            onSelectNode={(secId, tag) => void handleSelectSectionNode(secId, tag)}
            onRefreshSubs={(secId, srcId) => void handleRefreshSubs(secId, srcId)}
            onCopyNodeLink={(secId, tag) => void handleCopyNodeLink(secId, tag)}
            onPinSites={handleOpenPinSites}
            onTempOverride={edition === 'full' ? handleOpenTempOverride : undefined}
            onClearTempOverride={
              edition === 'full' ? (secId) => void handleClearTempOverride(secId) : undefined
            }
            onProbeExitCountry={(tag) => void handleProbeExitCountry(tag)}
            onOpenInModal={handleOpenSectionInspector}
            onOpenCondition={() => navigateTo('section:conditions')}
            onEditSection={handleEditSection}
            onOpenRoutes={() => navigateTo('section:sections')}
            onEditSectionIcon={openIconPicker}
          />
        );
      /* @tachyon-full-only:start */
      case 'adblock':
        return (
          <AdguardCard
            stats={adblockStats}
            period={adblockPeriod}
            loading={adblockLoading}
            viewMode={view}
            onSelectPeriod={(p) => setAdblockPeriod(p)}
            onRefresh={() => void loadAdblock(adblockPeriod)}
            onOpenJournal={() => {
              void loadDashboardModals().then((mod) => {
                mod.openAdguardJournalModal(adblockStats, adblockPeriod, () => {
                  void loadAdblock(adblockPeriod);
                });
              });
            }}
          />
        );
      /* @tachyon-full-only:end */
      default:
        return null;
    }
  };

  const visibleWidgets = layout.widgets.filter((w) => {
    if (!w.enabled) return false;
    if (w.id === 'inbounds' && !inboundsNode) return false;
    return true;
  });

  const tsPeers = Array.isArray(tailscaleStatus?.peers)
    ? (tailscaleStatus?.peers as JsonRecord[])
    : [];
  const showTailscaleSlot =
    servicesInfo.tachyonRunning && (tailscaleEnabled || Boolean(tailscaleStatus?.running) || tsPeers.length > 0);

  return (
    <div
      id="dashboard-status"
      class={`tachyon-dashboard tachyon_dashboard-page${
        !servicesInfo.tachyonRunning ? ' tachyon_dashboard-page--service-stopped' : ''
      }`}
      data-dashboard-preset={layout.preset}
    >
      {!servicesInfo.tachyonRunning && (
        <div
          class="tachyon-service-stopped-banner tachyon_dashboard-page__service-stopped"
          role="status"
        >
          {tr(
            'Служба Tachyon остановлена. Запустите сервис для отображения дашборда.',
            'Tachyon service is stopped. Start the service to display the dashboard.',
          )}
        </div>
      )}

      {servicesInfo.tachyonRunning && (
        <div class="tachyon-dashboard-layout">
          {visibleWidgets.map((w, idx) => {
            const isAutoFull = autoFullIds.has(w.id);
            const spanFull = w.width !== 'half' || isAutoFull;
            return (
              <div
                key={w.id}
                data-widget-id={w.id}
                data-widget-width={w.width}
                data-widget-view={w.view ?? 'default'}
                data-auto-full={isAutoFull ? '1' : undefined}
                class={`tachyon-widget-slot ${
                  spanFull ? 'tachyon-widget-slot--full' : 'tachyon-widget-slot--half'
                }`}
                style={{ order: idx + 1 }}
              >
                {renderWidget(w.id, w.view)}
              </div>
            );
          })}

          {showTailscaleSlot && (
            <div
              id="dashboard-widget-tailscale"
              class="tachyon-widget-slot tachyon-widget-slot--full"
              style={{ order: 99 }}
            >
              <div class="tachyon-traffic-chart-card">
                <div class="tachyon-dual-card__header">
                  <span class="tachyon-dual-card__title-text">Tailscale Mesh</span>
                  <span class={`badge ${asBool(tailscaleStatus?.running, tailscaleEnabled) ? 'badge-ok' : 'badge-off'}`}>
                    {asBool(tailscaleStatus?.running, tailscaleEnabled)
                      ? tr('Подключён', 'Connected')
                      : tr('Ожидание', 'Pending')}
                  </span>
                </div>
                <div class="ty-row" style={{ flexWrap: 'wrap', gap: '8px', fontSize: '12.5px' }}>
                  <span class="tachyon-stat-pill tabnum">
                    {tsPeers.length} {tr('пиров', 'peers')}
                  </span>
                  {asString(tailscaleStatus?.ip) && (
                    <span class="badge badge-proto mono">{asString(tailscaleStatus?.ip)}</span>
                  )}
                </div>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
