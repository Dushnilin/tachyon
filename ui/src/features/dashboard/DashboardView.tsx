import type { ComponentChildren } from 'preact';
import { useCallback, useEffect, useMemo, useRef, useState } from 'preact/hooks';
import '../../styles/dashboard.css';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord, RuntimeSectionStateResponse } from '../../api/types';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { appStore, useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { ActiveClientsDrawer } from './ActiveClientsDrawer';
import { AdguardCard } from './AdguardCard';
import {
  openAdguardJournalModal,
  openPriorityDetailsModal,
  openSectionTypesModal,
  openUrlTestDetailsModal,
} from './DashboardModals';
/* @tachyon-full-only:start */
import { InboundServersStrip } from './InboundServersStrip';
import { openServerShareQrModal } from './DashboardModals';
/* @tachyon-full-only:end */
import {
  asBool,
  asNumber,
  asRecord,
  asString,
  buildDashboardSections,
  buildInboundSummary,
  computeAutoFullWidgetIds,
  isAdguardEnabled,
  isServerInboundsEnabled,
  loadSectionTypeFilter,
  normalizeAdblockStats,
  normalizeRoutingProfiles,
  parseConnectionsSnapshot,
  parseDashboardLayout,
  parseServicesInfo,
  readPrivacyMode,
  type AdblockPeriod,
  type AdblockStats,
  type DashboardSectionItem,
  type DashboardSectionTypeFilter,
  type ExitCountryData,
  type RoutingProfilesOverview,
  type ServerInboundItem,
} from './helpers';
import { KpiStrip } from './KpiStrip';
import { RoutingSectionsCard } from './RoutingSectionsCard';
import { RoutingSummaryCard } from './RoutingSummaryCard';
import { ServicesBar } from './ServicesBar';
import { TrafficChart } from './TrafficChart';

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
  const [connectionsRaw, setConnectionsRaw] = useState<JsonRecord | null>(null);
  const [runtimeState, setRuntimeState] = useState<RuntimeSectionStateResponse | null>(null);
  const [exitCountry, setExitCountry] = useState<ExitCountryData | null>(null);
  const [exitLoading, setExitLoading] = useState(false);

  const [coreMode, setCoreMode] = useState('rule');
  const [modeList, setModeList] = useState<string[]>(['rule', 'global', 'direct']);
  const [modeSwitching, setModeSwitching] = useState(false);
  const [profilesOverview, setProfilesOverview] = useState<RoutingProfilesOverview | null>(null);
  const [liteBusy, setLiteBusy] = useState(false);

  const [adblockPeriod, setAdblockPeriod] = useState<AdblockPeriod>('24h');
  const [adblockStats, setAdblockStats] = useState<AdblockStats>(() =>
    normalizeAdblockStats(null, '24h', !isAdguardEnabled(capabilities)),
  );
  const [adblockLoading, setAdblockLoading] = useState(false);

  const [typeFilter, setTypeFilter] = useState<DashboardSectionTypeFilter>(loadSectionTypeFilter);
  const [showHidden, setShowHidden] = useState<boolean>(Boolean(uiPrefs.dashboard_show_hidden));
  const [tailscaleStatus, setTailscaleStatus] = useState<JsonRecord | null>(null);
  const [testingAll, setTestingAll] = useState(false);
  const [latencyOverrides, setLatencyOverrides] = useState<Map<string, number>>(() => new Map());
  const [selectedOverrides, setSelectedOverrides] = useState<Map<string, string>>(() => new Map());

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
  const storeRef = useRef(store);
  storeRef.current = store;
  const latencyOverridesRef = useRef(latencyOverrides);
  latencyOverridesRef.current = latencyOverrides;
  const selectedOverridesRef = useRef(selectedOverrides);
  selectedOverridesRef.current = selectedOverrides;
  const bootstrapLiveRef = useRef(asRecord(bootstrap?.live));
  bootstrapLiveRef.current = asRecord(bootstrap?.live);
  const adblockAllowed = isAdguardEnabled(capabilities);

  useEffect(() => {
    mountedRef.current = true;
    const onPrivacy = () => setPrivacyMode(readPrivacyMode());
    window.addEventListener('tachyon:privacy-mode-changed', onPrivacy);
    return () => {
      mountedRef.current = false;
      window.removeEventListener('tachyon:privacy-mode-changed', onPrivacy);
    };
  }, []);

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
        setAdblockStats(normalizeAdblockStats(res, period, false));
      } catch {
        if (!mountedRef.current) return;
        setAdblockStats(normalizeAdblockStats(null, period, false));
      } finally {
        if (mountedRef.current) setAdblockLoading(false);
      }
    },
    [adblockAllowed],
  );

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

  const loadDashboardSnapshot = useCallback(async () => {
    const [statusRes, telRes, connRes, modeRes, profRes, rtRes] = await Promise.allSettled([
      endpoints.core.status(),
      endpoints.monitoring.telemetry(),
      endpoints.core.connections(),
      endpoints.core.mode(),
      endpoints.routingProfiles.list(),
      endpoints.runtime.sectionState(),
    ]);

    if (!mountedRef.current) return;

    if (statusRes.status === 'fulfilled') {
      setStatusData(statusRes.value as JsonRecord);
      appStore.setState({ status: statusRes.value });
    }
    const nextTelemetry = telRes.status === 'fulfilled' ? telRes.value : null;
    if (nextTelemetry) {
      setTelemetry(nextTelemetry);
    }
    const nextConnsRaw = connRes.status === 'fulfilled' ? connRes.value : null;
    if (nextConnsRaw) {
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
    const nextRt = rtRes.status === 'fulfilled' ? rtRes.value : null;
    if (nextRt) {
      setRuntimeState(nextRt);
    }

    // Append sparkline samples on every completed poll tick (no leading zeros before first fetch).
    const liveObj = asRecord(nextTelemetry?.live ?? bootstrapLiveRef.current);
    const failoverGroups = asRecord(nextTelemetry?.failover).groups;
    const parsedNow = parseConnectionsSnapshot(nextConnsRaw, storeRef.current, liveObj);
    const secsNow = buildDashboardSections(
      storeRef.current,
      nextRt,
      parsedNow,
      latencyOverridesRef.current,
      selectedOverridesRef.current,
      asRecord(liveObj.node_latencies_ms),
      failoverGroups,
    );
    const latVals = secsNow.map((s) => s.latencyMs).filter((ms) => ms > 0);
    const avgLat =
      latVals.length > 0 ? Math.round(latVals.reduce((sum, v) => sum + v, 0) / latVals.length) : 0;
    if (connRes.status === 'fulfilled') {
      setClientsHist((prev) => pushBounded(prev, parsedNow.clients.length));
    }
    setSectionsHist((prev) => pushBounded(prev, secsNow.length));
    setLatencyHist((prev) => pushBounded(prev, avgLat));
    setSnapshotLoaded(true);
  }, []);

  useEffect(() => {
    void loadDashboardSnapshot();
    void refreshExitCountry(false);
    const timer = window.setInterval(() => {
      void loadDashboardSnapshot();
    }, 5000);
    return () => {
      window.clearInterval(timer);
    };
  }, [loadDashboardSnapshot, refreshExitCountry]);

  useEffect(() => {
    void loadAdblock(adblockPeriod);
  }, [adblockPeriod, loadAdblock]);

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
        asRecord(liveObj.node_latencies_ms),
        asRecord(telemetry?.failover).groups,
      ),
    [store, runtimeState, parsedConns, latencyOverrides, selectedOverrides, liveObj, telemetry?.failover],
  );

  const inboundSummary = useMemo(
    () => buildInboundSummary(store, parsedConns, asRecord(runtimeState?.errors)),
    [store, parsedConns, runtimeState?.errors],
  );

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
      const res = await endpoints.core.nodeDelay({ tag });
      const delay = asNumber(res.delay_ms ?? res.delay ?? res.latency_ms, 0);
      if (delay > 0 && mountedRef.current) {
        setLatencyOverrides((prev) => {
          const next = new Map(prev);
          next.set(tag, delay);
          return next;
        });
      }
      return delay;
    } catch {
      return 0;
    }
  }, []);

  // Warm latencies for active proxy sections in background after initial snapshot resolves.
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
    },
    [probeNodeDelay],
  );

  const handleTestAllSections = useCallback(async () => {
    setTestingAll(true);
    try {
      await Promise.allSettled(
        sections.map(async (sec) => {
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
    await endpoints.sections.selectNode({ section_id: sectionId, tag });
    if (!mountedRef.current) return;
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
    showToast(tr('Активный узел обновлён', 'Active node updated'), 'success');
  }, []);

  const handleOpenStrategyModal = useCallback(
    (section: DashboardSectionItem) => {
      if (section.strategyType === 'priority') {
        openPriorityDetailsModal(section, handleSelectSectionNode, probeNodeDelay);
      } else {
        openUrlTestDetailsModal(section, handleSelectSectionNode, probeNodeDelay);
      }
    },
    [handleSelectSectionNode, probeNodeDelay],
  );

  const navigateTo = useCallback((navKey: string) => {
    appStore.setState({ activeNav: navKey });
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
  const openInboundClients = (srv: ServerInboundItem) => {
    void import('../clients/ServerClientsModal').then((mod) => {
      openModal({
        id: 'dashboard-inbound-clients',
        title: `${tr('Клиенты сервера', 'Server Clients')}: ${srv.label}`,
        size: 'lg',
        content: (
          <mod.ServerClientsModal
            serverId={srv.id}
            serverLabel={srv.label}
            protocol={srv.protocol}
            onClose={() => closeModal('dashboard-inbound-clients')}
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
        onOpenSubscription={() => navigateTo('server')}
        onOpenServers={() => navigateTo('server')}
        onShowServerQr={(srv) => openServerShareQrModal(srv)}
        onOpenServerSettings={() => navigateTo('server')}
        onOpenServerClients={openInboundClients}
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
              void refreshExitCountry(true, sections[0]?.activeTag || undefined)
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
            onOpenSectionTypes={() => openSectionTypesModal(typeFilter, setTypeFilter)}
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
            onOpenRoutes={() => navigateTo('section:sections')}
            onEditSectionIcon={openIconPicker}
          />
        );
      case 'adblock':
        return (
          <AdguardCard
            stats={adblockStats}
            period={adblockPeriod}
            loading={adblockLoading}
            viewMode={view}
            onSelectPeriod={(p) => setAdblockPeriod(p)}
            onRefresh={() => void loadAdblock(adblockPeriod)}
            onOpenJournal={() =>
              openAdguardJournalModal(adblockStats, adblockPeriod, () => {
                void loadAdblock(adblockPeriod);
              })
            }
          />
        );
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
