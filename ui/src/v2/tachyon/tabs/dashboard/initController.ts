// @ts-nocheck
/* eslint-disable */
/* eslint-disable @typescript-eslint/no-explicit-any */
import { TACHYON_UCI_PACKAGE } from '../../../constants';
import {
  canUseDirectClashApi,
  getClashWsUrl,
  isCopyableProxyLink,
  isUserActivelyScrolling,
  onMount,
  openPrefixColorPickerModal,
  preserveScrollForPage,
  renderOutboundTypeWithPopover,
  resolvePrefixBadgeStyle,
  svgEl,
} from '../../../helpers';
import { getCorePanelWsUrl } from '../../../helpers/getCorePanelWsUrl';
import { copyToClipboard } from '../../../helpers/copyToClipboard';
import {
  activateRoutingProfile,
  fetchClashConfigs,
  fetchCoreProxyLink,
  fetchRoutingProfiles,
  patchClashMode,
  pingTailscalePeerHost,
} from '../../services/corePanelApi.service';
import type { RoutingProfilesOverview } from '../../helpers/routingProfiles';
import { formatProfileLabel } from '../../helpers/routingProfiles';
import { showToast } from '../../../helpers/showToast';
import { prettyBytes } from '../../../helpers/prettyBytes';
import {
  renderAlertTriangleIcon,
  renderArrowUpRightIcon,
  renderCheckIcon,
  renderCopyIcon24,
  renderLayoutGridIcon,
  renderListIcon,
  renderLoaderCircleIcon24,
  renderRefreshCwIcon,
  renderSettingsIcon,
  renderXIcon,
  renderZapIcon,
} from '../../../icons';
import { CustomTachyonMethods, TachyonShellMethods } from '../../methods';
import { tr, isRussianLanguage } from '../../helpers/i18n';
import {
  getSubscriptionJobTargetSelector,
  getSubscriptionUpdateTargetKey,
} from '../../helpers/subscriptionUpdating';
import { activateAppShellNavKey } from '../../services/tab.service';
import {
  logger,
  markUiActionOwned,
  setLocalLatencyAction,
  setLocalSubscriptionAction,
  setLocalSubscriptionTargetAction,
  shouldNotifyOwnedUiAction,
  socket,
  store,
  StoreType,
  fetchTempOverrides,
  setTempOverride,
  clearTempOverride,
  isTempOverridesSupported,
  TEMP_OVERRIDE_PRESETS,
  type TempOverrideEntry,
} from '../../services';
import {
  clearDashboardGridHoverFreeze,
  getLatencyTestLabel,
  renderFlagEmojis,
  renderGlobalConfigErrorsBanner,
  renderSections,
  renderWidget,
  renderDualWidget,
  renderConnections,
  patchConnections,
  patchExistingClientRowsByIp,
  IConnection,
  renderKpiRow,
  patchKpiRow,
  renderTrafficChartCard,
  patchTrafficChartCard,
  renderDashboardSectionsAndNodes,
  renderSectionConditionsAndBalancersView,
  confirmAndApplyPolicySectionPriorityMoves,
  type PolicySectionMove,
} from './partials';
import {
  sortOutboundsForDashboard,
  sortUrlTestMembers,
} from '../../methods/custom/getDashboardSections';
import { fetchServicesInfo } from '../../fetchers/fetchServicesInfo';
import { fetchHostnames } from '../../fetchers/fetchHostnames';
import {
  EXPANDED_ROUTING_SECTIONS_KEY,
  getExpandedSections,
  toggleRoutingSectionExpansion,
  toggleSectionExpansion,
} from './actions';
import {
  aggregateClientConnections,
  aggregateTopDomains,
  ITopDomain,
} from './connections';
import {
  getAllActiveRoutes,
  isServiceGroup,
  isNonTestableOutboundType,
  ActiveRouteInfo,
} from './activeRoute';
import { ensureOutboundDisplayFlag } from '../../helpers/country';
import { getIPv6RuntimeSnapshot } from '../../helpers/ipv6Summary';
import { resolvePriorityLevelBadge } from './priorityLevelBadge';
import {
  formatPlatformBadge,
  getPlatformInfo,
  isEntwarePlatform,
} from '../../helpers/platformInfo';
import { getRouterUiPrefs, setRouterUiPrefs } from '../../helpers/uiPrefs';
import {
  createExitCountryController,
  createNodeExitCountryController,
  installPrivacyModeHotkey,
  isPrivacyModeEnabled,
  type NodeExitCountryEntry,
  PRIVACY_MODE_CHANGED_EVENT,
  renderExitCountryIndicator,
  renderNodeExitCountryCellContent,
} from './exitCountry';
import {
  computeConnectionRates,
  computeTrafficRates,
  ConnectionTrafficSample,
  createInitialConnectionRatesState,
  createInitialTrafficRatesState,
  TrafficSample,
  TrafficRatesState,
} from './metrics';
import {
  applyDashboardLayoutToDom,
  getWidgetViewMode,
  subscribeDashboardLayoutChanges,
} from './dashboardLayout';
import {
  getConfiguredServerInbounds,
  hasEnabledNativeTailscaleServer,
  renderInboundServersDashboardWidget,
  stopServerTabLifecycle,
} from './inboundServers';
import { renderAdblockDashboardWidget } from './adblockWidget';

const COLLAPSED_SOURCE_GROUPS_KEY = 'tachyon_collapsed_source_groups_v1';

function loadStringSetFromStorage(key: string): Set<string> {
  try {
    if (typeof localStorage !== 'undefined') {
      const raw = localStorage.getItem(key);
      if (raw) {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed)) {
          return new Set(parsed.map(String));
        }
      }
    }
  } catch {
    // ignore storage errors
  }
  return new Set<string>();
}

function saveStringSetToStorage(key: string, set: Set<string>): void {
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(key, JSON.stringify(Array.from(set)));
    }
  } catch {
    // ignore storage errors
  }
}

let expandedSections = getExpandedSections();
const expandedRoutingSections = loadStringSetFromStorage(
  EXPANDED_ROUTING_SECTIONS_KEY,
);
const sectionAccordionTabs = new Map<string, 'nodes' | 'conditions'>();
const DASHBOARD_NODES_VIEW_MODE_KEY = 'tachyon_dashboard_nodes_view_mode';
let dashboardShowHiddenOverride: boolean | null = null;

function isDashboardShowHidden(): boolean {
  return dashboardShowHiddenOverride !== null
    ? dashboardShowHiddenOverride
    : Boolean(getRouterUiPrefs()?.dashboard_show_hidden);
}

function toggleDashboardShowHidden() {
  const next = !isDashboardShowHidden();
  dashboardShowHiddenOverride = next;
  setRouterUiPrefs({ dashboard_show_hidden: next });
  void renderSectionsWidget(true);
}

function getDashboardNodesViewMode(): 'table' | 'tiles' {
  try {
    if (typeof localStorage !== 'undefined') {
      const saved = localStorage.getItem(DASHBOARD_NODES_VIEW_MODE_KEY);
      if (saved === 'tiles' || saved === 'table') {
        return saved;
      }
    }
  } catch {
    // ignore storage errors
  }
  return 'table';
}

function setDashboardNodesViewMode(mode: 'table' | 'tiles') {
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(DASHBOARD_NODES_VIEW_MODE_KEY, mode);
    }
  } catch {
    // ignore storage errors
  }
}

function toggleSectionExpanded(sectionCode: string) {
  const result = toggleSectionExpansion(expandedSections, sectionCode);
  expandedSections = result.nextSections;
  if (result.expanded && sectionCode === 'active_clients') {
    void fetchConnections();
  }
  void renderSectionsWidget();
  void renderConnectionsWidget();
}

function findDashboardSectionRowEl(codeOrName: string): HTMLElement | null {
  if (typeof document === 'undefined' || !codeOrName) return null;
  const allSections = getSectionsWithCustomLatencies();
  const sec = allSections.find(
    (s) => s.code === codeOrName || s.sectionName === codeOrName,
  );
  const metricKey = sec?.sectionName || codeOrName;
  return document.querySelector<HTMLElement>(
    `[data-section-row-metrics="${metricKey}"]`,
  );
}

function toggleRoutingSectionExpanded(sectionCode: string) {
  const prevRow = findDashboardSectionRowEl(sectionCode);
  const prevTop = prevRow ? prevRow.getBoundingClientRect().top : null;
  const sec = getSectionsWithCustomLatencies().find(
    (s) => s.code === sectionCode || s.sectionName === sectionCode,
  );
  const { nextSections } = toggleRoutingSectionExpansion(
    expandedRoutingSections,
    sec?.code || sectionCode,
    sec?.sectionName,
  );
  expandedRoutingSections.clear();
  for (const key of nextSections) {
    expandedRoutingSections.add(key);
  }
  saveStringSetToStorage(
    EXPANDED_ROUTING_SECTIONS_KEY,
    expandedRoutingSections,
  );

  const restoreRowAnchor = () => {
    const nextRow = findDashboardSectionRowEl(sectionCode);
    if (!nextRow || typeof window === 'undefined') return;
    const nextTop = nextRow.getBoundingClientRect().top;
    const targetTop = prevTop !== null && prevTop >= 12 ? prevTop : 16;
    const delta = nextTop - targetTop;
    if (Math.abs(delta) > 4) {
      const mainContent = document.getElementById('maincontent');
      if (mainContent && mainContent.scrollTop > 0) {
        mainContent.scrollTop += delta;
      } else {
        window.scrollBy(0, delta);
      }
    }
  };

  void renderSectionsWidget(true).then(() => {
    restoreRowAnchor();
    if (typeof requestAnimationFrame === 'function') {
      requestAnimationFrame(restoreRowAnchor);
    }
  });
}
import { getClashApiSecret } from '../../methods/custom/getClashApiSecret';
import {
  computeMultiUrlSummaryLatency,
  measurePriorityLatencies,
} from './priorityLatency';
import { Tachyon } from '../../types';
import {
  getCachedRuntimeUiState,
  refreshRuntimeUiState,
  subscribeRuntimeUiState,
} from '../../services/runtimeUiState.service';
import { isActiveLuciTab } from '../../helpers/isActiveLuciTab';
import { isTransientRpcError } from '../../helpers/isTransientRpcError';
import { shouldShowLoadingForRestoredAction } from '../../helpers/restoredActionLoading';
import { getServiceAvailability } from '../../helpers/serviceAvailability';
import { capSetSize, capMapSize } from '../../helpers/capCollectionSize';
import { nextPollDelayMs } from '../../helpers/adaptivePoll';

const SECTIONS_REFRESH_INTERVAL_MS = 15000;
const CONNECTIONS_POLL_INTERVAL_MS = 3000;
const LATENCY_TEST_BUTTON_CLASS = 'dashboard-sections-grid-item-test-latency';
const LATENCY_TEST_BUTTON_LABEL_CLASS =
  'dashboard-sections-grid-item-test-latency__label';
let sectionsRefreshTimer: ReturnType<typeof setInterval> | null = null;
let sectionsRefreshPromise: Promise<boolean> | null = null;
let sectionsRefreshQueued = false;
let actionStateUnsubscribe: (() => void) | null = null;
let dashboardMounted = false;
let dashboardMountId = 0;
let dashboardDataUpdatesStarted = false;
let dashboardDataUpdatesId = 0;
let connectionsRefreshTimer: ReturnType<typeof setInterval> | null = null;
let lastConnectionsPollAt = 0;
let lastConnectionsPollMs = 0;
let currentConnections: IConnection[] = [];
let currentTopDomains: ITopDomain[] = [];
let lastRawConnections: any[] = [];
let cachedHostnames = new Map<string, string>();
let directSocketsFailed = false;
let trafficRatesState: TrafficRatesState = createInitialTrafficRatesState();
let connectionRatesState = createInitialConnectionRatesState();
let connectionRates = new Map<string, TrafficSample>();
let activeTempOverrides: TempOverrideEntry[] = [];

async function refreshActiveTempOverrides(mountId: number) {
  if (!isTempOverridesSupported()) {
    if (activeTempOverrides.length > 0) {
      activeTempOverrides = [];
      void renderSectionsWidget();
    }
    return;
  }
  try {
    const next = await fetchTempOverrides();
    if (!dashboardMounted || mountId !== dashboardMountId) {
      return;
    }
    const prevJson = JSON.stringify(activeTempOverrides);
    const nextJson = JSON.stringify(next);
    if (prevJson !== nextJson) {
      activeTempOverrides = next;
      void renderSectionsWidget();
    }
  } catch {
    // Non-critical UI enrichment
  }
}

function findActiveTempOverrideForSection(section: {
  sectionName: string;
  code: string;
}): TempOverrideEntry | null {
  if (!isTempOverridesSupported()) {
    return null;
  }
  return (
    activeTempOverrides.find(
      (item) =>
        item.section_id === section.sectionName ||
        item.section_id === section.code ||
        `sel-${item.section_id}` === section.code,
    ) || null
  );
}

function updateRawConnections(connections: ConnectionTrafficSample[]) {
  const sample = computeConnectionRates(
    connections,
    Date.now(),
    connectionRatesState,
  );
  connectionRatesState = sample.nextState;
  connectionRates = sample.rates;
  lastRawConnections = connections;
  // A final idle snapshot may leave global totals unchanged, but section
  // speeds still need to return to zero.
  scheduleSectionDashboardWidgetsRender();
}
let pageUnloading = false;
const followedSubscriptionJobs = new Set<string>();
const followedLatencyJobs = new Set<string>();
const handledSubscriptionJobs = new Set<string>();
const handledLatencyJobs = new Set<string>();
const OWNED_LATENCY_STORAGE_KEY = 'tachyon:owned-latency-actions:v1';
const ownedLatencyJobs = new Map<string, boolean>();

function readStoredOwnedLatencyJobs(): Record<string, boolean> {
  if (typeof window === 'undefined') {
    return {};
  }
  try {
    const raw = window.sessionStorage?.getItem(OWNED_LATENCY_STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object') return {};
    const result: Record<string, boolean> = {};
    for (const [jobId, notified] of Object.entries(parsed)) {
      if (typeof jobId === 'string' && typeof notified === 'boolean') {
        result[jobId] = notified;
      }
    }
    return result;
  } catch {
    return {};
  }
}

function persistOwnedLatencyJobs() {
  capMapSize(ownedLatencyJobs, 100);
  if (typeof window === 'undefined') {
    return;
  }
  try {
    const obj: Record<string, boolean> = {};
    for (const [k, v] of ownedLatencyJobs) {
      obj[k] = v;
    }
    window.sessionStorage?.setItem(
      OWNED_LATENCY_STORAGE_KEY,
      JSON.stringify(obj),
    );
  } catch {
    // In-memory ownership still prevents duplicate toasts this session.
  }
}

function markLatencyJobOwned(jobId: string) {
  if (!jobId) {
    return;
  }
  const stored = readStoredOwnedLatencyJobs();
  for (const [k, v] of Object.entries(stored)) {
    if (!ownedLatencyJobs.has(k)) {
      ownedLatencyJobs.set(k, v);
    }
  }
  if (!ownedLatencyJobs.has(jobId)) {
    ownedLatencyJobs.set(jobId, false);
  }
  persistOwnedLatencyJobs();
}

function shouldNotifyOwnedLatencyJob(jobId: string): boolean {
  if (!jobId) {
    return false;
  }
  if (!ownedLatencyJobs.has(jobId)) {
    const stored = readStoredOwnedLatencyJobs();
    if (typeof stored[jobId] === 'boolean') {
      ownedLatencyJobs.set(jobId, stored[jobId]);
    }
  }
  if (ownedLatencyJobs.get(jobId) !== false) {
    return false;
  }
  ownedLatencyJobs.set(jobId, true);
  persistOwnedLatencyJobs();
  return true;
}

function getSectionDisplayName(sectionName: string): string {
  const section = store
    .get()
    .sectionsWidget.data.find((s) => s.sectionName === sectionName);
  return section?.displayName || sectionName;
}

// Teardown has to name the exact callbacks it registered. `/connections` is
// shared with the monitoring tab, so both a whole-manager reset and a
// whole-URL disconnect took the other tab's live listener down with them, and
// neither tab ever re-subscribed. Track what this tab handed to
// socket.subscribe() and unsubscribe exactly that: the manager drops the last
// listener for a URL on its own, so the shared socket stays up for whoever is
// still listening.
let clashSocketSubscriptions: Array<{
  url: string;
  listener: Parameters<typeof socket.subscribe>[1];
  onError: Parameters<typeof socket.subscribe>[2];
}> = [];

function trackClashSocketSubscription(
  url: string,
  listener: Parameters<typeof socket.subscribe>[1],
  onError: Parameters<typeof socket.subscribe>[2],
) {
  socket.subscribe(url, listener, onError);
  clashSocketSubscriptions.push({ url, listener, onError });
}

function unsubscribeClashSockets() {
  for (const { url, listener, onError } of clashSocketSubscriptions) {
    socket.unsubscribe(url, listener, onError);
  }
  clashSocketSubscriptions = [];
}

export const customProxyLatencies = new Map<string, number>();

export function normalizeClashProbeTag(code: string): string {
  const trimmed = String(code || '').trim();
  return trimmed === 'direct-out' ? 'direct' : trimmed;
}

function isDirectHealthCheckOutbound(
  outbound?: Pick<Tachyon.Outbound, 'code' | 'type'>,
): boolean {
  if (!outbound) return false;
  const code = String(outbound.code || '').trim();
  return (
    code === 'direct' ||
    code === 'direct-out' ||
    String(outbound.type || '')
      .trim()
      .toUpperCase() === 'DIRECT'
  );
}
const activeCountryFilters = new Map<string, string>();
const activeRegionFilters = new Map<string, string>();
const collapsedSourceGroups = loadStringSetFromStorage(
  COLLAPSED_SOURCE_GROUPS_KEY,
);
const singleTestingOutboundCodes: Record<string, boolean> = {};
let isTestingAllSections = false;
let selectedDashboardSectionCode = '';
let activeSectionModalTab: 'nodes' | 'conditions' = 'nodes';

let dashboardVisibilityPaused = false;
let privacyListenerBound = false;

function getPrimaryActiveOutboundTag(
  sections: Tachyon.OutboundGroup[],
): string {
  for (const sec of sections) {
    if (isServiceGroup(sec)) continue;
    const selected = sec.outbounds?.find((o) => o.selected);
    const code =
      selected?.priorityInfo?.selectedCode ||
      selected?.urlTestInfo?.selectedCode ||
      selected?.code;
    if (code && code !== 'direct-out') {
      return code;
    }
  }
  const activeRoutes = getAllActiveRoutes(sections);
  const proxyRoute = activeRoutes.find((r) => r.name && r.name !== 'Direct');
  return proxyRoute?.name || '';
}

const exitCountryController = createExitCountryController({
  fetcher: (opts) => TachyonShellMethods.getExitCountry(opts),
  onUpdate: () => {
    scheduleSystemServicesWidgetRender();
  },
  isActive: () => dashboardMounted,
});

function getNodeExitCountryContainers(): HTMLElement[] {
  if (
    typeof document === 'undefined' ||
    typeof document.getElementById !== 'function'
  ) {
    return [];
  }
  const containers: HTMLElement[] = [];
  const grid = document.getElementById('dashboard-sections-grid');
  if (grid) containers.push(grid);
  const modal = document.getElementById('tachyon-section-inspector-modal');
  if (modal) containers.push(modal);
  return containers;
}

function applyNodeExitCountryDomCell(
  cell: Element,
  entry: NodeExitCountryEntry | undefined,
  isRu: boolean,
  privacyEnabled: boolean,
) {
  const content = renderNodeExitCountryCellContent(entry, {
    isRu,
    privacyEnabled,
  });
  const title = content.getAttribute?.('title') || '';
  if (title) {
    cell.setAttribute('title', title);
  } else {
    cell.removeAttribute('title');
  }
  cell.replaceChildren(content);
}

function updateNodeExitCountryDomCell(
  nodeCode: string,
  entry: NodeExitCountryEntry | undefined,
) {
  const containers = getNodeExitCountryContainers();
  if (containers.length === 0) return;
  const isRu = isRussianLanguage();
  const privacyEnabled = isPrivacyModeEnabled();
  for (const container of containers) {
    if (typeof container.querySelectorAll !== 'function') continue;
    const cells = container.querySelectorAll('[data-exit-country-node]');
    cells.forEach((cell) => {
      if (cell.getAttribute('data-exit-country-node') !== nodeCode) return;
      applyNodeExitCountryDomCell(cell, entry, isRu, privacyEnabled);
    });
  }
}

const nodeExitCountryController = createNodeExitCountryController({
  fetcher: (opts) => TachyonShellMethods.getExitCountry(opts),
  onNodeUpdate: (nodeCode, entry) => {
    updateNodeExitCountryDomCell(nodeCode, entry);
  },
  isActive: () => dashboardMounted,
});

function refreshAllNodeExitCountryDomCells() {
  const containers = getNodeExitCountryContainers();
  if (containers.length === 0) return;
  const isRu = isRussianLanguage();
  const privacyEnabled = isPrivacyModeEnabled();
  for (const container of containers) {
    if (typeof container.querySelectorAll !== 'function') continue;
    const cells = container.querySelectorAll('[data-exit-country-node]');
    cells.forEach((cell) => {
      const nodeCode = cell.getAttribute('data-exit-country-node') || '';
      if (!nodeCode) return;
      applyNodeExitCountryDomCell(
        cell,
        nodeExitCountryController.getEntry(nodeCode),
        isRu,
        privacyEnabled,
      );
    });
  }
}

if (typeof window !== 'undefined') {
  window.addEventListener('pagehide', () => {
    pageUnloading = true;
  });
  window.addEventListener('pageshow', () => {
    pageUnloading = false;
  });
}

if (
  typeof document !== 'undefined' &&
  typeof document.addEventListener === 'function'
) {
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) {
      if (dashboardDataUpdatesStarted) {
        stopDashboardDataUpdates();
        dashboardVisibilityPaused = true;
      }
    } else if (dashboardVisibilityPaused) {
      dashboardVisibilityPaused = false;
      if (dashboardMounted && getDashboardServiceAvailability() !== 'stopped') {
        startDashboardDataUpdates();
      }
    }
  });
}

const probedPriorityMemberTags = new Map<string, number>();
const PRIORITY_PROBED_FAILED_RETRY_MS = 30_000;
let warmingPriorityLatencies = false;

function warmPrioritySectionLatencies(
  sections: Tachyon.OutboundGroup[],
  mountId: number,
) {
  if (warmingPriorityLatencies || !dashboardMounted) {
    return;
  }

  const now = Date.now();
  const pendingGroups: Array<{
    healthUrl?: string;
    members: Tachyon.PriorityMember[];
  }> = [];

  for (const section of sections) {
    if (isServiceGroup(section)) continue;
    for (const outbound of section.outbounds || []) {
      const info = outbound.priorityInfo;
      if (!info?.outbounds?.length) continue;
      const missingMembers = info.outbounds.filter((member) => {
        const code = String(member.code || '').trim();
        if (!code) return false;
        const probeTag = normalizeClashProbeTag(code);
        const cachedDelay =
          customProxyLatencies.get(code) ?? customProxyLatencies.get(probeTag);
        const lastProbedAt =
          probedPriorityMemberTags.get(code) ??
          probedPriorityMemberTags.get(probeTag);
        if (cachedDelay !== undefined && cachedDelay > 0) return false;
        if (lastProbedAt !== undefined) {
          if (
            cachedDelay !== -1 ||
            now - lastProbedAt < PRIORITY_PROBED_FAILED_RETRY_MS
          ) {
            return false;
          }
          customProxyLatencies.delete(code);
        }
        return !member.latency || member.latency === 0;
      });
      if (missingMembers.length > 0) {
        for (const m of missingMembers) {
          probedPriorityMemberTags.set(String(m.code || '').trim(), now);
        }
        capMapSize(probedPriorityMemberTags);
        pendingGroups.push({
          healthUrl: info.healthUrl,
          members: missingMembers,
        });
      }
    }
  }

  if (pendingGroups.length === 0) {
    return;
  }

  warmingPriorityLatencies = true;
  void (async () => {
    try {
      let anyMeasured = false;
      for (const group of pendingGroups) {
        if (
          !dashboardMounted ||
          mountId !== dashboardMountId ||
          getDashboardServiceAvailability() === 'stopped'
        ) {
          return;
        }
        const measured = await measurePriorityLatencies(group.members, {
          healthUrl: group.healthUrl,
          existing: customProxyLatencies,
          probe: (tag, timeout, healthUrl) =>
            TachyonShellMethods.getClashApiProxyLatency(
              normalizeClashProbeTag(tag),
              timeout,
              healthUrl,
            ),
        });
        if (measured.size > 0) {
          anyMeasured = true;
          measured.forEach((delay, tag) => {
            customProxyLatencies.set(tag, delay);
          });
          capMapSize(customProxyLatencies);
        }
      }
      if (
        anyMeasured &&
        dashboardMounted &&
        mountId === dashboardMountId &&
        getDashboardServiceAvailability() !== 'stopped'
      ) {
        void renderSectionsWidget();
        void fetchDashboardSections({ force: true });
      }
    } finally {
      warmingPriorityLatencies = false;
    }
  })();
}

// Fetchers

async function fetchDashboardSectionsOnce(mountId: number) {
  if (getDashboardServiceAvailability() === 'stopped') {
    return false;
  }

  const prev = store.get().sectionsWidget;
  const hasRenderedData = prev.data.length > 0;
  const nextLoading = prev.loading && !hasRenderedData;

  if (prev.failed !== false || prev.loading !== nextLoading) {
    store.set({
      sectionsWidget: {
        ...prev,
        failed: false,
        loading: nextLoading,
      },
    });
  }

  try {
    const { data, success, runtimeCached } =
      await CustomTachyonMethods.getDashboardSections();

    if (
      !dashboardMounted ||
      mountId !== dashboardMountId ||
      getDashboardServiceAvailability() === 'stopped'
    ) {
      return false;
    }

    if (!success) {
      throw new Error('failed to fetch dashboard sections');
    }

    const current = store.get().sectionsWidget;

    store.set({
      sectionsWidget: {
        ...current,
        loading: false,
        failed: false,
        data,
        runtimeCached,
      },
    });

    warmPrioritySectionLatencies(data, mountId);
    void refreshActiveTempOverrides(mountId);

    return true;
  } catch (error) {
    logger.error('[DASHBOARD]', 'fetchDashboardSections: failed', error);

    if (
      !dashboardMounted ||
      mountId !== dashboardMountId ||
      getDashboardServiceAvailability() === 'stopped'
    ) {
      return false;
    }

    const current = store.get().sectionsWidget;

    store.set({
      sectionsWidget: {
        ...current,
        loading: false,
        failed: current.data.length === 0,
        data: current.data,
      },
    });

    return false;
  }
}

async function fetchDashboardSections(options: { force?: boolean } = {}) {
  if (sectionsRefreshPromise) {
    if (options.force) {
      sectionsRefreshQueued = true;
    }

    return sectionsRefreshPromise;
  }

  const mountId = dashboardMountId;
  const promise = (async () => {
    let success = false;

    do {
      sectionsRefreshQueued = false;
      success = await fetchDashboardSectionsOnce(mountId);
    } while (
      sectionsRefreshQueued &&
      dashboardMounted &&
      mountId === dashboardMountId
    );

    return success;
  })();

  sectionsRefreshPromise = promise;

  try {
    return await promise;
  } finally {
    if (sectionsRefreshPromise === promise) {
      sectionsRefreshPromise = null;
    }
  }
}

function setSubscriptionUpdating(
  sectionName: string,
  updating: boolean,
  local = false,
  targetSelector?: number | string,
) {
  const sectionsWidget = store.get().sectionsWidget;
  const targetKey = getSubscriptionUpdateTargetKey(sectionName, targetSelector);

  if (targetKey) {
    if (local || !updating) {
      setLocalSubscriptionTargetAction(targetKey, updating && local);
    }

    const subscriptionUpdatingTargets = {
      ...sectionsWidget.subscriptionUpdatingTargets,
    };

    if (updating) {
      subscriptionUpdatingTargets[targetKey] = true;
    } else {
      delete subscriptionUpdatingTargets[targetKey];
    }

    store.set({
      sectionsWidget: {
        ...sectionsWidget,
        subscriptionUpdatingTargets,
      },
    });
    return;
  }

  if (local || !updating) {
    setLocalSubscriptionAction(sectionName, updating && local);
  }

  const subscriptionUpdatingSections = {
    ...sectionsWidget.subscriptionUpdatingSections,
  };

  if (updating) {
    subscriptionUpdatingSections[sectionName] = true;
  } else {
    delete subscriptionUpdatingSections[sectionName];
  }

  store.set({
    sectionsWidget: {
      ...sectionsWidget,
      subscriptionUpdatingSections,
    },
  });
}

function setSelectorSwitching(sectionName: string, tag?: string) {
  const sectionsWidget = store.get().sectionsWidget;
  const selectorSwitchingSections = {
    ...sectionsWidget.selectorSwitchingSections,
  };

  if (tag) {
    selectorSwitchingSections[sectionName] = tag;
  } else {
    delete selectorSwitchingSections[sectionName];
  }

  store.set({
    sectionsWidget: {
      ...sectionsWidget,
      selectorSwitchingSections,
    },
  });
}

function setLatencyFetching(
  sectionName: string,
  fetching: boolean,
  local = false,
  progress?: Tachyon.LatencyActionProgress,
) {
  if (local || !fetching) {
    setLocalLatencyAction(sectionName, fetching && local);
  }

  const sectionsWidget = store.get().sectionsWidget;
  const latencyFetchingSections = {
    ...sectionsWidget.latencyFetchingSections,
  };
  const latencyProgressSections = {
    ...sectionsWidget.latencyProgressSections,
  };

  if (fetching) {
    latencyFetchingSections[sectionName] = true;
    if (progress) {
      latencyProgressSections[sectionName] = progress;
    }
  } else {
    delete latencyFetchingSections[sectionName];
    delete latencyProgressSections[sectionName];
  }

  store.set({
    sectionsWidget: {
      ...sectionsWidget,
      latencyFetchingSections,
      latencyProgressSections,
    },
  });
}

async function completeSubscriptionUpdateJob(
  jobId: string,
  sectionName: string,
  response: Tachyon.MethodResponse<Tachyon.SubscriptionUpdateJobState>,
  targetSelector?: number | string,
) {
  const responseData = response.success ? response.data : undefined;
  const effectiveSelector =
    targetSelector ??
    (responseData
      ? getSubscriptionJobTargetSelector(responseData) || undefined
      : undefined);
  const resolvedTarget = String(responseData?.resolved_target || '').trim();
  const extraResolvedTarget =
    resolvedTarget &&
    resolvedTarget.toLowerCase() !== sectionName.toLowerCase() &&
    resolvedTarget !== String(effectiveSelector ?? '')
      ? resolvedTarget
      : undefined;
  const clearSubscriptionUpdatingState = () => {
    setSubscriptionUpdating(sectionName, false, false, effectiveSelector);
    if (extraResolvedTarget) {
      setSubscriptionUpdating(sectionName, false, false, extraResolvedTarget);
    }
  };

  if (pageUnloading) {
    clearSubscriptionUpdatingState();
    return;
  }

  if (jobId && handledSubscriptionJobs.has(jobId)) {
    clearSubscriptionUpdatingState();
    return;
  }

  const shouldNotify = jobId
    ? shouldNotifyOwnedUiAction('subscription', jobId)
    : false;
  const failed = !response.success || !response.data.success;
  const message = response.success
    ? response.data.message || _('Failed to update subscriptions')
    : response.error || _('Failed to update subscriptions');

  if (failed && isTransientRpcError(message)) {
    void refreshRuntimeUiState({ force: true });
    return;
  }

  if (jobId) {
    handledSubscriptionJobs.add(jobId);
    capSetSize(handledSubscriptionJobs);
  }

  clearSubscriptionUpdatingState();

  if (jobId && response.success) {
    void TachyonShellMethods.uiActionAck('subscription', jobId);
  }

  if (failed) {
    if (shouldNotify) {
      showToast(_('Failed to update subscriptions'), 'error');
    }
    return;
  }

  if (shouldNotify) {
    showToast(_('Subscriptions updated'), 'success');
  }
  void fetchDashboardSections({ force: true });
  void fetchServicesInfo();
  if (hasEnabledNativeTailscaleServer()) {
    void fetchTailscalePeers();
  }
}

async function followSubscriptionUpdateState(
  state: Tachyon.SubscriptionUpdateJobState,
) {
  const jobId = state.job_id;
  const sectionName = state.section || '';
  const targetSelector = getSubscriptionJobTargetSelector(state) || undefined;

  if (!jobId || !sectionName || followedSubscriptionJobs.has(jobId)) {
    return;
  }

  if (!state.running && handledSubscriptionJobs.has(jobId)) {
    return;
  }

  followedSubscriptionJobs.add(jobId);
  if (shouldShowLoadingForRestoredAction(state)) {
    setSubscriptionUpdating(sectionName, true, false, targetSelector);
  }

  try {
    const response = state.running
      ? await TachyonShellMethods.waitSubscriptionUpdateJob(jobId)
      : ({
          success: true,
          data: state,
        } as Tachyon.MethodSuccessResponse<Tachyon.SubscriptionUpdateJobState>);

    await completeSubscriptionUpdateJob(
      jobId,
      sectionName,
      response,
      targetSelector,
    );
  } catch (error) {
    logger.error('[DASHBOARD]', 'followSubscriptionUpdateState failed', error);
    if (!pageUnloading) {
      const message =
        error instanceof Error
          ? error.message
          : _('Failed to update subscriptions');

      setSubscriptionUpdating(sectionName, false, false, targetSelector);
      if (!isTransientRpcError(message)) {
        showToast(_('Failed to update subscriptions'), 'error');
      }
    }
  } finally {
    followedSubscriptionJobs.delete(jobId);
  }
}

export async function completeLatencyTestJob(
  jobId: string,
  sectionName: string,
  response?: Tachyon.MethodResponse<Tachyon.LatencyActionState>,
  testedTags: string[] = [],
) {
  setLatencyFetching(sectionName, false);

  if (pageUnloading) {
    return;
  }

  if (jobId && handledLatencyJobs.has(jobId)) {
    return;
  }

  const shouldNotify = jobId ? shouldNotifyOwnedLatencyJob(jobId) : false;
  const failed = Boolean(
    response && (!response.success || !response.data.success),
  );
  const errorMessage = response
    ? response.success
      ? response.data.message
      : response.error
    : undefined;

  if (jobId) {
    handledLatencyJobs.add(jobId);
    capSetSize(handledLatencyJobs);
  }

  if (jobId && (!response || response.success)) {
    void TachyonShellMethods.uiActionAck('latency', jobId);
  }

  const label = getSectionDisplayName(sectionName);
  if (failed) {
    if (shouldNotify) {
      showToast(
        errorMessage ||
          tr(
            `Не удалось проверить задержку (${label})`,
            `Latency test failed (${label})`,
          ),
        'error',
      );
    }
    return;
  }

  if (shouldNotify) {
    if (testedTags.length > 0) {
      const responding = testedTags.filter(
        (t) => (customProxyLatencies.get(t) ?? 0) > 0,
      ).length;
      showToast(
        responding > 0
          ? tr(
              `Задержка (${label}): ответили ${responding}/${testedTags.length}`,
              `Latency test (${label}): ${responding}/${testedTags.length} responding`,
            )
          : tr(
              `Задержка (${label}): нет ответа (0/${testedTags.length})`,
              `Latency test (${label}): 0/${testedTags.length} responding`,
            ),
        responding > 0 ? 'success' : 'error',
      );
    } else {
      showToast(
        tr(
          `Проверка задержки (${label}) завершена`,
          `Latency test (${label}) completed`,
        ),
        'success',
      );
    }
  }

  void fetchDashboardSections({ force: true });
}

export async function followLatencyTestState(
  state: Tachyon.LatencyActionState,
) {
  const jobId = state.job_id;
  const sectionName = state.section || '';

  if (!jobId || !sectionName || followedLatencyJobs.has(jobId)) {
    return;
  }

  if (!state.running && handledLatencyJobs.has(jobId)) {
    return;
  }

  followedLatencyJobs.add(jobId);
  if (shouldShowLoadingForRestoredAction(state)) {
    setLatencyFetching(sectionName, true, false, state.progress);
  }

  try {
    const response: Tachyon.MethodResponse<Tachyon.LatencyActionState> =
      state.running
        ? await TachyonShellMethods.waitLatencyTestJob(
            jobId,
            Date.now(),
            (progressState) => {
              if (progressState.running && progressState.progress) {
                setLatencyFetching(
                  sectionName,
                  true,
                  false,
                  progressState.progress,
                );
              }
            },
          )
        : { success: true, data: state };

    const testedTags = extractTestedTags(
      state.latency_type,
      sectionName,
      state.tag,
    );
    if (response.success && response.data.success && testedTags.length > 0) {
      const startedAtMs =
        typeof state.started_at === 'number'
          ? state.started_at > 1e11
            ? state.started_at
            : state.started_at * 1000
          : 0;
      await applyTestedLatenciesResults(
        testedTags,
        startedAtMs,
        undefined,
        response.data.results,
      );
    }

    await completeLatencyTestJob(jobId, sectionName, response, testedTags);
  } catch (error) {
    logger.error('[DASHBOARD]', 'followLatencyTestState failed', error);
    if (!pageUnloading) {
      setLatencyFetching(sectionName, false);
      if (shouldNotifyOwnedLatencyJob(jobId)) {
        const label = getSectionDisplayName(sectionName);
        const errMsg = error instanceof Error ? error.message : '';
        showToast(
          errMsg ||
            tr(
              `Не удалось проверить задержку (${label})`,
              `Latency test failed (${label})`,
            ),
          'error',
        );
      }
    }
  } finally {
    followedLatencyJobs.delete(jobId);
  }
}

function followDashboardActionsFromUiState(uiState: Tachyon.UiState) {
  for (const state of uiState.actions.subscription || []) {
    if (state.running || (state.job_id && state.section)) {
      void followSubscriptionUpdateState(state);
    } else if (state.job_id && !handledSubscriptionJobs.has(state.job_id)) {
      handledSubscriptionJobs.add(state.job_id);
      void TachyonShellMethods.uiActionAck('subscription', state.job_id);
    }
  }

  for (const state of uiState.actions.latency || []) {
    if (state.running || (state.job_id && state.section)) {
      void followLatencyTestState(state);
    } else if (state.job_id && !handledLatencyJobs.has(state.job_id)) {
      handledLatencyJobs.add(state.job_id);
      void TachyonShellMethods.uiActionAck('latency', state.job_id);
    }
  }
}

function startActionStateWatcher() {
  if (actionStateUnsubscribe) {
    return;
  }

  actionStateUnsubscribe = subscribeRuntimeUiState((uiState) => {
    if (dashboardMounted) {
      followDashboardActionsFromUiState(uiState);
    }
  });
}

function stopActionStateWatcher() {
  if (!actionStateUnsubscribe) {
    return;
  }

  actionStateUnsubscribe();
  actionStateUnsubscribe = null;
}

async function connectToClashSockets(dataUpdatesId: number) {
  const mountId = dashboardMountId;

  const useDirectClashWs = canUseDirectClashApi();
  const panelTrafficWsUrl =
    typeof getCorePanelWsUrl === 'function' ? getCorePanelWsUrl('traffic') : '';
  const panelConnectionsWsUrl =
    typeof getCorePanelWsUrl === 'function'
      ? getCorePanelWsUrl('connections')
      : '';
  if (
    !useDirectClashWs &&
    (typeof WebSocket === 'undefined' ||
      !panelTrafficWsUrl ||
      !panelConnectionsWsUrl)
  ) {
    directSocketsFailed = true;
    logger.info(
      '[DASHBOARD]',
      'direct Clash API websocket unavailable, relying on polling fallback',
    );
    return;
  }

  const clashApiSecret = await getClashApiSecret();

  if (
    !dashboardMounted ||
    mountId !== dashboardMountId ||
    dataUpdatesId !== dashboardDataUpdatesId ||
    getDashboardServiceAvailability() === 'stopped'
  ) {
    return;
  }

  unsubscribeClashSockets();

  trackClashSocketSubscription(
    useDirectClashWs
      ? `${getClashWsUrl()}/traffic?token=${clashApiSecret}`
      : panelTrafficWsUrl,
    (msg) => {
      if (
        dataUpdatesId !== dashboardDataUpdatesId ||
        getDashboardServiceAvailability() === 'stopped'
      ) {
        return;
      }

      directSocketsFailed = false;
      const parsedMsg = JSON.parse(msg);

      store.set({
        bandwidthWidget: {
          loading: false,
          failed: false,
          data: { up: parsedMsg.up, down: parsedMsg.down },
        },
      });
    },
    (_err) => {
      if (
        dataUpdatesId !== dashboardDataUpdatesId ||
        getDashboardServiceAvailability() === 'stopped'
      ) {
        return;
      }

      directSocketsFailed = true;
      unsubscribeClashSockets();
      logger.warn(
        '[DASHBOARD]',
        'connectToClashSockets - traffic: socket failed, using polling fallback',
        getClashWsUrl(),
      );
    },
  );

  const isLiteMode = Boolean(store.get().servicesInfoWidget.data?.liteMode);
  if (isLiteMode && !expandedSections.has('active_clients')) {
    logger.info(
      '[DASHBOARD]',
      'Tachyon Lite active: skipping /connections WebSocket stream while client list is collapsed',
    );
    return;
  }

  trackClashSocketSubscription(
    useDirectClashWs
      ? `${getClashWsUrl()}/connections?token=${clashApiSecret}`
      : panelConnectionsWsUrl,
    (msg) => {
      if (
        dataUpdatesId !== dashboardDataUpdatesId ||
        getDashboardServiceAvailability() === 'stopped'
      ) {
        return;
      }

      directSocketsFailed = false;
      const parsedMsg = JSON.parse(msg);

      if (Array.isArray(parsedMsg.connections)) {
        updateRawConnections(parsedMsg.connections);
        currentConnections = aggregateClientConnections(
          parsedMsg.connections,
          cachedHostnames,
        );
        currentTopDomains = aggregateTopDomains(parsedMsg.connections);
      }

      store.set({
        trafficTotalWidget: {
          loading: false,
          failed: false,
          data: {
            downloadTotal: parsedMsg.downloadTotal,
            uploadTotal: parsedMsg.uploadTotal,
          },
        },
        systemInfoWidget: {
          loading: false,
          failed: false,
          data: {
            connections: parsedMsg.connections?.length,
            memory: parsedMsg.memory,
          },
        },
      });

      if (
        Array.isArray(parsedMsg.connections) &&
        expandedSections.has('active_clients')
      ) {
        renderConnectionsWidget();
      }
      renderInboundServersDashboardWidget({
        rawConnections: lastRawConnections,
        hostnames: cachedHostnames,
      });
    },
    (_err) => {
      if (
        dataUpdatesId !== dashboardDataUpdatesId ||
        getDashboardServiceAvailability() === 'stopped'
      ) {
        return;
      }

      directSocketsFailed = true;
      unsubscribeClashSockets();
      logger.warn(
        '[DASHBOARD]',
        'connectToClashSockets - connections: socket failed, using polling fallback',
        getClashWsUrl(),
      );
    },
  );
}

function getDashboardServiceAvailability() {
  const service = store.get().servicesInfoWidget;

  return getServiceAvailability({
    loading: service.loading,
    failed: service.failed,
    running: service.data.tachyonRunning,
  });
}

function stopDashboardDataUpdates() {
  dashboardDataUpdatesStarted = false;
  dashboardDataUpdatesId += 1;

  if (sectionsRefreshTimer) {
    clearInterval(sectionsRefreshTimer);
    sectionsRefreshTimer = null;
  }
  if (connectionsRefreshTimer) {
    clearInterval(connectionsRefreshTimer);
    connectionsRefreshTimer = null;
  }

  sectionsRefreshQueued = false;
  // Only this tab's listeners, not socket.resetAll(): the monitoring tab holds
  // its own subscription to the same /connections URL and would go silent.
  unsubscribeClashSockets();
  currentConnections = [];
  connectionRatesState = createInitialConnectionRatesState();
  connectionRates.clear();
}

function startDashboardDataUpdates() {
  if (
    dashboardDataUpdatesStarted ||
    !dashboardMounted ||
    getDashboardServiceAvailability() === 'stopped'
  ) {
    return;
  }

  if (typeof document !== 'undefined' && document.hidden) {
    dashboardVisibilityPaused = true;
    return;
  }

  dashboardDataUpdatesStarted = true;
  const dataUpdatesId = ++dashboardDataUpdatesId;
  void fetchDashboardSections({ force: true });
  void connectToClashSockets(dataUpdatesId);
  sectionsRefreshTimer = setInterval(() => {
    void fetchDashboardSections();
  }, SECTIONS_REFRESH_INTERVAL_MS);

  void fetchConnections();
  connectionsRefreshTimer = setInterval(() => {
    // A snapshot that costs the router more than SLOW_POLL_THRESHOLD_MS slows
    // the whole cadence down instead of stacking spawns on an already busy
    // box; the next allowed poll is derived from how long the last one took.
    if (
      Date.now() - lastConnectionsPollAt <
      nextPollDelayMs(lastConnectionsPollMs, CONNECTIONS_POLL_INTERVAL_MS)
    ) {
      return;
    }
    void fetchConnections();
  }, CONNECTIONS_POLL_INTERVAL_MS);
}

function syncDashboardServiceAvailability() {
  const availability = getDashboardServiceAvailability();
  const stopped = availability === 'stopped';
  const container = document.getElementById('dashboard-status');

  container?.classList.toggle(
    'tachyon_dashboard-page--service-stopped',
    stopped,
  );

  if (stopped) {
    stopDashboardDataUpdates();
    void renderSystemServicesWidget();
    return;
  }

  startDashboardDataUpdates();
}

// Handlers

function parseJsonErrorPayload(raw: string): Record<string, any> | null {
  const trimmed = raw.trim();
  if (!trimmed.includes('{')) return null;
  const candidates = [trimmed];
  const match = trimmed.match(/(\{[\s\S]*\})/);
  if (match && match[1] !== trimmed) {
    candidates.push(match[1]);
  }
  for (const candidate of candidates) {
    try {
      const parsed = JSON.parse(candidate);
      if (parsed && typeof parsed === 'object') {
        return parsed as Record<string, any>;
      }
    } catch {
      // ignore invalid JSON
    }
  }
  return null;
}

function isGroupNotFoundIndicator(
  errorCode: unknown,
  text: unknown,
  parsed: Record<string, any> | null,
): boolean {
  if (errorCode === 'group_not_found' || parsed?.error === 'group_not_found') {
    return true;
  }
  const combined = [
    typeof text === 'string' ? text : '',
    typeof parsed?.message === 'string' ? parsed.message : '',
    typeof parsed?.error === 'string' ? parsed.error : '',
  ]
    .join(' ')
    .toLowerCase();
  if (
    combined.includes('group_not_found') ||
    combined.includes('does not exist')
  ) {
    return true;
  }
  if (parsed && parsed.success === false && !parsed.message && !parsed.error) {
    return true;
  }
  return false;
}

export function formatGroupSwitchError(resOrErr: any): string {
  const notActiveMsg = _(
    'Section is not active in the routing core yet — click Save & Apply first, or check section configuration.',
  );
  const fallbackMsg = _('Failed to switch proxy');
  if (resOrErr == null) return fallbackMsg;

  if (typeof resOrErr === 'string') {
    const trimmed = resOrErr.trim();
    if (!trimmed) return fallbackMsg;
    const parsed = parseJsonErrorPayload(trimmed);
    if (isGroupNotFoundIndicator(undefined, trimmed, parsed)) {
      return notActiveMsg;
    }
    if (parsed) {
      const detail =
        typeof parsed.message === 'string' && parsed.message.trim()
          ? parsed.message.trim()
          : typeof parsed.error === 'string' && parsed.error.trim()
            ? parsed.error.trim()
            : '';
      return detail || fallbackMsg;
    }
    return trimmed;
  }

  if (typeof resOrErr === 'object') {
    const candidates = [
      resOrErr.data && typeof resOrErr.data === 'object' ? resOrErr.data : null,
      resOrErr,
    ].filter(Boolean) as Record<string, any>[];

    for (const obj of candidates) {
      const msgStr = typeof obj.message === 'string' ? obj.message.trim() : '';
      const errStr = typeof obj.error === 'string' ? obj.error.trim() : '';
      const dataStr = typeof obj.data === 'string' ? obj.data.trim() : '';
      for (const rawStr of [errStr, msgStr, dataStr]) {
        const parsed = rawStr ? parseJsonErrorPayload(rawStr) : null;
        if (isGroupNotFoundIndicator(obj.error, rawStr, parsed)) {
          return notActiveMsg;
        }
        if (parsed) {
          const detail =
            typeof parsed.message === 'string' && parsed.message.trim()
              ? parsed.message.trim()
              : typeof parsed.error === 'string' && parsed.error.trim()
                ? parsed.error.trim()
                : '';
          if (detail) return detail;
        }
      }
      if (isGroupNotFoundIndicator(obj.error, msgStr || errStr, null)) {
        return notActiveMsg;
      }
    }

    for (const obj of candidates) {
      const msgStr = typeof obj.message === 'string' ? obj.message.trim() : '';
      if (msgStr) return msgStr;
      const errStr = typeof obj.error === 'string' ? obj.error.trim() : '';
      if (errStr) return errStr;
    }
  }

  return fallbackMsg;
}

async function handleChooseOutbound(
  sectionName: string,
  selector: string,
  tag: string,
) {
  const sectionsWidget = store.get().sectionsWidget;
  const section = sectionsWidget.data.find(
    (item) => item.sectionName === sectionName,
  );

  if (
    !section?.withTagSelect ||
    sectionsWidget.selectorSwitchingSections[sectionName]
  ) {
    return;
  }

  setSelectorSwitching(sectionName, tag);

  try {
    const res = await TachyonShellMethods.setClashApiGroupProxy(selector, tag);
    const resAny = res as any;
    const dataAny = resAny?.data as any;
    if (resAny && (!resAny.success || (dataAny && dataAny.success === false))) {
      showToast(
        formatGroupSwitchError(!resAny.success ? resAny : dataAny),
        'error',
      );
    } else if (isTempOverridesSupported()) {
      activeTempOverrides = activeTempOverrides.filter(
        (item) =>
          item.section_id !== sectionName &&
          `sel-${item.section_id}` !== selector &&
          item.section_id !== selector,
      );
    }
    await fetchDashboardSections({ force: true });
    void exitCountryController.fetchExitCountry({ refresh: true, node: tag });
  } catch (error: any) {
    showToast(formatGroupSwitchError(error), 'error');
  } finally {
    setSelectorSwitching(sectionName);
  }
}

async function handleClearTempOverride(sectionId: string) {
  if (!isTempOverridesSupported()) {
    return;
  }
  try {
    const res = await clearTempOverride(sectionId);
    if (!res.ok) {
      showToast(res.error || _('Failed to revert temporary override'), 'error');
      return;
    }
    activeTempOverrides = activeTempOverrides.filter(
      (item) => item.section_id !== sectionId,
    );
    showToast(_('Temporary routing override reverted'), 'success');
    await fetchDashboardSections({ force: true });
    void renderSectionsWidget(true);
  } catch (err: any) {
    showToast(
      err?.message || _('Failed to revert temporary override'),
      'error',
    );
  }
}

function openTempOverrideModal(
  sectionName: string,
  _selector: string,
  tag: string,
  displayName: string,
) {
  if (!isTempOverridesSupported()) {
    return;
  }
  const isRu = isRussianLanguage();
  const presetBtns = TEMP_OVERRIDE_PRESETS.map((preset) =>
    E(
      'button',
      {
        type: 'button',
        class: 'btn cbi-button-action',
        style: 'min-width: 78px;',
        click: async () => {
          ui.hideModal();
          setSelectorSwitching(sectionName, tag);
          try {
            const res = await setTempOverride(
              sectionName,
              tag,
              preset.secs,
              'ui',
            );
            if (!res.ok) {
              showToast(
                res.error || _('Failed to set temporary override'),
                'error',
              );
              return;
            }
            if (res.override) {
              activeTempOverrides = [
                ...activeTempOverrides.filter(
                  (item) => item.section_id !== sectionName,
                ),
                res.override,
              ];
            }
            showToast(
              _('Temporary switch applied with automatic revert'),
              'success',
            );
            await fetchDashboardSections({ force: true });
            void renderSectionsWidget(true);
          } finally {
            setSelectorSwitching(sectionName);
          }
        },
      },
      isRu ? preset.labelRu : preset.labelEn,
    ),
  );

  ui.showModal(_('Temporary switch duration'), [
    E(
      'p',
      { style: 'margin: 0 0 12px 0; color: var(--text2);' },
      `${displayName || tag} — ${_('Select how long this node stays active before automatically returning to your previous or Priority selection.')}`,
    ),
    E(
      'div',
      {
        style: 'display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 14px;',
      },
      presetBtns,
    ),
    E('div', { class: 'right' }, [
      E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button-neutral',
          click: () => ui.hideModal(),
        },
        _('Close'),
      ),
    ]),
  ]);
}

type DashboardSectionItem = StoreType['sectionsWidget']['data'][number];

function serializeSectionLatencyTag(
  section: DashboardSectionItem,
  tag: string[],
): string {
  const hasGroupChildren = Boolean(
    section.sectionName &&
      section.outbounds?.some(
        (o) =>
          Boolean(o.urlTestInfo?.outbounds?.length) ||
          Boolean(o.priorityInfo?.outbounds?.length),
      ),
  );
  if ((tag.length > 40 || hasGroupChildren) && section.sectionName) {
    return `@section:${section.sectionName}`;
  }
  return JSON.stringify(tag);
}

function expandSectionTestableTags(
  section: DashboardSectionItem | undefined,
  baseTags: string[],
): string[] {
  if (!section?.outbounds?.length) {
    return baseTags;
  }
  const seen = new Set<string>(baseTags);
  const result = [...baseTags];
  for (const outbound of section.outbounds) {
    if (baseTags.length > 0 && !seen.has(outbound.code)) {
      continue;
    }
    for (const member of outbound.urlTestInfo?.outbounds || []) {
      if (member?.code && !seen.has(member.code)) {
        seen.add(member.code);
        result.push(member.code);
      }
    }
    for (const member of outbound.priorityInfo?.outbounds || []) {
      if (member?.code && !seen.has(member.code)) {
        seen.add(member.code);
        result.push(member.code);
      }
    }
  }
  return result;
}

function getInitialLatencyProgress(
  latencyType: Tachyon.LatencyActionState['latency_type'],
  tag: string,
  sectionName?: string,
): Tachyon.LatencyActionProgress | undefined {
  if (latencyType !== 'proxy_list') {
    return undefined;
  }

  if (tag.startsWith('@section:')) {
    const secName = sectionName || tag.slice(9);
    const section = store
      .get()
      .sectionsWidget.data.find((s) => s.sectionName === secName);
    const baseTags = section?.latencyTestCodes?.length
      ? section.latencyTestCodes
      : (section?.outbounds || [])
          .filter((o) => !isNonTestableOutboundType(o.type))
          .map((o) => o.code);
    const total = expandSectionTestableTags(section, baseTags).length;
    return total > 0 ? { completed: 0, total, failed: 0 } : undefined;
  }

  try {
    const tags = JSON.parse(tag);
    if (!Array.isArray(tags)) {
      return undefined;
    }

    const validTags = tags.filter(
      (item): item is string => typeof item === 'string' && item.length > 0,
    );
    const section = sectionName
      ? store
          .get()
          .sectionsWidget.data.find((s) => s.sectionName === sectionName)
      : undefined;
    const total = expandSectionTestableTags(section, validTags).length;

    return total > 0 ? { completed: 0, total, failed: 0 } : undefined;
  } catch {
    return undefined;
  }
}

export function extractTestedTags(
  latencyType: Tachyon.LatencyActionState['latency_type'],
  sectionName: string,
  tag: string,
): string[] {
  if (latencyType === 'proxy_list') {
    if (tag.startsWith('@section:')) {
      const secName = sectionName || tag.slice(9);
      const section = store
        .get()
        .sectionsWidget.data.find((s) => s.sectionName === secName);
      if (section && isServiceGroup(section)) {
        return [];
      }
      if (section?.latencyTestCodes?.length) {
        return expandSectionTestableTags(section, [
          ...section.latencyTestCodes,
        ]);
      }
      if (section?.outbounds) {
        const base = section.outbounds
          .filter((o) => !isNonTestableOutboundType(o.type))
          .map((o) => o.code);
        return expandSectionTestableTags(section, base);
      }
      return [];
    }
    try {
      const parsed = JSON.parse(tag);
      if (Array.isArray(parsed)) {
        const validTags = parsed.filter(
          (item): item is string => typeof item === 'string' && item.length > 0,
        );
        const section = sectionName
          ? store
              .get()
              .sectionsWidget.data.find((s) => s.sectionName === sectionName)
          : undefined;
        return expandSectionTestableTags(section, validTags);
      }
    } catch {
      return [];
    }
  }

  if (latencyType === 'group') {
    const section = store
      .get()
      .sectionsWidget.data.find((s) => s.sectionName === sectionName);
    if (section && isServiceGroup(section)) {
      return [];
    }
    if (section?.outbounds) {
      const base = section.outbounds
        .filter((o) => !isNonTestableOutboundType(o.type))
        .map((o) => o.code);
      return expandSectionTestableTags(section, base);
    }
    return [];
  }

  if (latencyType === 'proxy') {
    const parsedTag = tag.startsWith('[')
      ? (JSON.parse(tag)[0] as string)
      : tag;
    return parsedTag ? [parsedTag] : [];
  }

  return [];
}

export async function applyTestedLatenciesResults(
  testedTags: string[],
  testStartedAt = 0,
  beforeTimes?: Map<string, string>,
  jobResults?: Record<string, number>,
) {
  const hasJobResults = Boolean(
    jobResults && Object.keys(jobResults).length > 0,
  );
  if ((!testedTags || testedTags.length === 0) && !hasJobResults) {
    return;
  }

  try {
    const proxiesRes = await TachyonShellMethods.getClashApiProxies();
    const proxiesData =
      proxiesRes.success && proxiesRes.data ? proxiesRes.data : null;
    if (!proxiesData && !hasJobResults) {
      return;
    }

    const proxies = (proxiesData as any)?.proxies || {};
    const telemetry = (proxiesData as any)?.telemetry || {};
    const getTelemetryDelay = (t: string): number => {
      const entry = telemetry[t] || telemetry[t.trim()];
      const rtt = entry?.rtt_ms ?? entry?.ewma_rtt_ms;
      return typeof rtt === 'number' && Number.isFinite(rtt) && rtt > 0
        ? Math.round(rtt)
        : 0;
    };
    const isFreshMeasurement = (
      currentTime: string,
      prevTime?: string,
    ): boolean => {
      if (!currentTime) {
        return false;
      }
      const historyTimestamp = Date.parse(currentTime);
      const isFreshTimestamp =
        testStartedAt > 0 &&
        Number.isFinite(historyTimestamp) &&
        historyTimestamp >= testStartedAt - 15000;
      return (
        isFreshTimestamp ||
        prevTime == null ||
        (prevTime != null && currentTime !== prevTime)
      );
    };

    if (hasJobResults && jobResults) {
      for (const [rTag, ms] of Object.entries(jobResults)) {
        if (typeof ms === 'number' && Number.isFinite(ms) && ms > 0) {
          customProxyLatencies.set(rTag, Math.round(ms));
        }
      }
    }

    const targetTags = hasJobResults
      ? Array.from(
          new Set([...(testedTags || []), ...Object.keys(jobResults || {})]),
        )
      : testedTags;

    for (const tag of targetTags) {
      const hasExplicitJobResult = Boolean(
        hasJobResults &&
          jobResults &&
          Object.prototype.hasOwnProperty.call(jobResults, tag),
      );
      const jobDelayRaw = hasExplicitJobResult ? jobResults![tag] : undefined;
      const jobDelay =
        typeof jobDelayRaw === 'number' &&
        Number.isFinite(jobDelayRaw) &&
        jobDelayRaw > 0
          ? Math.round(jobDelayRaw)
          : 0;

      const proxy = proxies[tag] || proxies[tag.trim()];
      const latest = proxy?.history?.[0];
      const delay = typeof latest?.delay === 'number' ? latest.delay : 0;
      const currentTime = typeof latest?.time === 'string' ? latest.time : '';
      const prevTime = beforeTimes?.get(tag);
      const isNewMeasurement = isFreshMeasurement(currentTime, prevTime);

      const childTags: string[] = [];
      if (typeof proxy?.now === 'string' && proxy.now.trim()) {
        childTags.push(proxy.now.trim());
      }
      if (Array.isArray(proxy?.all)) {
        for (const c of proxy.all) {
          if (typeof c === 'string' && c.trim()) childTags.push(c.trim());
        }
      }
      for (const cTag of childTags) {
        const cJobRaw = hasJobResults ? jobResults?.[cTag] : undefined;
        if (
          typeof cJobRaw === 'number' &&
          Number.isFinite(cJobRaw) &&
          cJobRaw > 0
        ) {
          customProxyLatencies.set(cTag, Math.round(cJobRaw));
          continue;
        }
        const cLatest = proxies[cTag]?.history?.[0];
        const cDelay = typeof cLatest?.delay === 'number' ? cLatest.delay : 0;
        const cTime = typeof cLatest?.time === 'string' ? cLatest.time : '';
        const cPrevTime = beforeTimes?.get(cTag);
        if (isFreshMeasurement(cTime, cPrevTime) && cDelay > 0) {
          customProxyLatencies.set(cTag, cDelay);
        }
      }

      if (jobDelay > 0) {
        customProxyLatencies.set(tag, jobDelay);
      } else if (isNewMeasurement && delay > 0) {
        customProxyLatencies.set(tag, delay);
      } else if (
        hasJobResults &&
        !hasExplicitJobResult &&
        childTags.length === 0
      ) {
        // Node was not tested in this backend job: preserve existing Clash
        // history/telemetry rather than marking it unreachable (-1).
        if (delay > 0) {
          customProxyLatencies.set(tag, delay);
        } else {
          const telDelay = getTelemetryDelay(tag);
          if (telDelay > 0) {
            customProxyLatencies.set(tag, telDelay);
          }
        }
      } else {
        let derivedDelay = 0;
        for (const cTag of childTags) {
          const cCustom = customProxyLatencies.get(cTag);
          if (typeof cCustom === 'number' && cCustom > 0) {
            derivedDelay =
              derivedDelay > 0 ? Math.min(derivedDelay, cCustom) : cCustom;
            if (cTag === proxy?.now) {
              derivedDelay = cCustom;
              break;
            }
          }
          const cLatest = proxies[cTag]?.history?.[0];
          const cDelay =
            typeof cLatest?.delay === 'number' && cLatest.delay > 0
              ? cLatest.delay
              : getTelemetryDelay(cTag);
          if (cDelay > 0) {
            derivedDelay =
              derivedDelay > 0 ? Math.min(derivedDelay, cDelay) : cDelay;
            if (cTag === proxy?.now) {
              derivedDelay = cDelay;
              break;
            }
          }
        }
        if (derivedDelay <= 0) {
          derivedDelay = getTelemetryDelay(tag);
        }
        if (derivedDelay > 0) {
          customProxyLatencies.set(tag, derivedDelay);
        } else if (!hasJobResults || hasExplicitJobResult) {
          customProxyLatencies.set(tag, -1);
        }
      }
    }

    capMapSize(customProxyLatencies);
    clearDashboardGridHoverFreeze();
    void renderSectionsWidget();
  } catch (error) {
    logger.warn(
      '[DASHBOARD]',
      'Failed to apply tested latencies results',
      error,
    );
  }
}

export async function handleTestLatency(
  latencyType: Tachyon.LatencyActionState['latency_type'],
  sectionName: string,
  tag: string,
  timeout?: string,
) {
  if (store.get().sectionsWidget.latencyFetchingSections[sectionName]) {
    return;
  }

  setLatencyFetching(
    sectionName,
    true,
    true,
    getInitialLatencyProgress(latencyType, tag, sectionName),
  );
  let jobId = '';
  let ownsJobFollow = false;
  let completed = false;
  const testedTags = extractTestedTags(latencyType, sectionName, tag);
  const testStartedAt = Date.now();
  const beforeTimes = new Map<string, string>();
  const label = getSectionDisplayName(sectionName);
  const snapshotBeforePromise =
    testedTags.length > 0 && latencyType !== 'proxy'
      ? TachyonShellMethods.getClashApiProxies()
          .then((beforeProxiesRes) => {
            if (beforeProxiesRes.success && beforeProxiesRes.data) {
              const proxies = (beforeProxiesRes.data as any)?.proxies || {};
              for (const t of testedTags) {
                const time = (proxies[t] || proxies[t.trim()])?.history?.[0]
                  ?.time;
                if (typeof time === 'string') {
                  beforeTimes.set(t, time);
                }
              }
            }
          })
          .catch((e) => {
            logger.debug(
              '[DASHBOARD]',
              'snapshot proxies before test failed',
              e,
            );
          })
      : Promise.resolve();

  try {
    if (latencyType === 'proxy') {
      const parsedTag = tag.startsWith('[') ? JSON.parse(tag)[0] : tag;
      const probeTag = normalizeClashProbeTag(parsedTag);
      const response = await TachyonShellMethods.getClashApiProxyLatency(
        probeTag,
        timeout,
      );
      let measuredDelay = -1;
      if (response.success && response.data) {
        const delay = (response.data as any)?.delay;
        if (typeof delay === 'number' && delay > 0) {
          measuredDelay = delay;
        } else {
          const groupDelays = Object.values(response.data || {}).filter(
            (v): v is number => typeof v === 'number' && v > 0,
          );
          measuredDelay =
            groupDelays.length > 0 ? Math.min(...groupDelays) : -1;
        }
      }
      customProxyLatencies.set(tag, measuredDelay);
      if (probeTag && probeTag !== tag) {
        customProxyLatencies.set(probeTag, measuredDelay);
      }
      capMapSize(customProxyLatencies);
      setLatencyFetching(sectionName, false);
      completed = true;
      if (!pageUnloading) {
        if (measuredDelay > 0) {
          showToast(
            tr(
              `Задержка (${label}): ${measuredDelay} мс`,
              `Latency (${label}): ${measuredDelay} ms`,
            ),
            'success',
          );
        } else if (!response.success) {
          showToast(
            response.error ||
              tr(
                `Не удалось проверить задержку (${label})`,
                `Latency test failed (${label})`,
              ),
            'error',
          );
        } else {
          showToast(
            tr(`${label}: узел не отвечает`, `${label}: unreachable`),
            'error',
          );
        }
      }
      void fetchDashboardSections({ force: true });
    } else {
      await snapshotBeforePromise;
      const startResponse = await TachyonShellMethods.latencyTestStart(
        latencyType,
        sectionName,
        tag,
        timeout,
      );

      if (!startResponse.success || !startResponse.data?.job_id) {
        setLatencyFetching(sectionName, false);
        completed = true;
        if (!pageUnloading) {
          showToast(
            (!startResponse.success && startResponse.error) ||
              tr(
                `Не удалось запустить проверку задержки (${label})`,
                `Failed to start latency test (${label})`,
              ),
            'error',
          );
        }
        return;
      }

      jobId = startResponse.data.job_id;
      markLatencyJobOwned(jobId);
      if (followedLatencyJobs.has(jobId)) {
        completed = true;
        return;
      }

      followedLatencyJobs.add(jobId);
      ownsJobFollow = true;
      const waitResponse = await TachyonShellMethods.waitLatencyTestJob(
        jobId,
        Date.now(),
        (state) => {
          if (state.running && state.progress) {
            setLatencyFetching(sectionName, true, true, state.progress);
          }
        },
      );
      if (waitResponse.success && waitResponse.data.success) {
        await applyTestedLatenciesResults(
          testedTags,
          testStartedAt,
          beforeTimes,
          waitResponse.data.results,
        );
      }
      await completeLatencyTestJob(
        jobId,
        sectionName,
        waitResponse,
        testedTags,
      );
      completed = true;
    }
  } catch (error) {
    logger.error('[DASHBOARD]', 'handleTestLatency: failed', error);
    if (!pageUnloading) {
      const shouldToast = !jobId || shouldNotifyOwnedLatencyJob(jobId);
      if (shouldToast) {
        const errMsg = error instanceof Error ? error.message : '';
        showToast(
          errMsg ||
            tr(
              `Не удалось проверить задержку (${label})`,
              `Latency test failed (${label})`,
            ),
          'error',
        );
      }
    }
  } finally {
    if (ownsJobFollow) {
      followedLatencyJobs.delete(jobId);
    }

    if (!completed) {
      setLatencyFetching(sectionName, false);
    }
  }
}

async function handleTestSingleOutbound(
  _sectionName: string,
  outboundCode: string,
) {
  if (singleTestingOutboundCodes[outboundCode]) {
    return;
  }
  singleTestingOutboundCodes[outboundCode] = true;
  void renderSectionsWidget();

  const probeTag = normalizeClashProbeTag(outboundCode);
  try {
    const response = await TachyonShellMethods.getClashApiProxyLatency(
      probeTag,
      '2000',
    );
    let measured = -1;
    if (response.success && response.data) {
      const delay = (response.data as any)?.delay;
      if (typeof delay === 'number' && delay > 0) {
        measured = delay;
      } else {
        const groupDelays = Object.values(response.data || {}).filter(
          (v): v is number => typeof v === 'number' && v > 0,
        );
        measured = groupDelays.length > 0 ? Math.min(...groupDelays) : -1;
      }
    }
    customProxyLatencies.set(outboundCode, measured);
    if (probeTag && probeTag !== outboundCode) {
      customProxyLatencies.set(probeTag, measured);
    }
    capMapSize(customProxyLatencies);
  } catch (error) {
    logger.warn('[DASHBOARD]', 'Failed single proxy latency test', error);
    customProxyLatencies.set(outboundCode, -1);
    if (probeTag && probeTag !== outboundCode) {
      customProxyLatencies.set(probeTag, -1);
    }
  } finally {
    delete singleTestingOutboundCodes[outboundCode];
    void renderSectionsWidget();
    void renderTrafficTotalWidget();
  }
}

async function handleTestAllSections() {
  if (isTestingAllSections) {
    return;
  }
  isTestingAllSections = true;
  void renderSectionsWidget();

  try {
    const sectionsWidget = store.get().sectionsWidget;
    const taskFns: Array<() => Promise<void>> = [];
    for (const section of sectionsWidget.data) {
      if (!section.outbounds || section.outbounds.length === 0) {
        continue;
      }
      if (isServiceGroup(section)) {
        continue;
      }
      if (sectionsWidget.latencyFetchingSections[section.sectionName]) {
        continue;
      }
      const testable = section.outbounds.filter(
        (o) => !isNonTestableOutboundType(o.type),
      );
      if (testable.length === 0) {
        continue;
      }

      if (section.withTagSelect) {
        const tag = section.latencyTestCodes?.length
          ? section.latencyTestCodes
          : section.latencyTestCode || section.code;
        if (Array.isArray(tag)) {
          const serializedTag = serializeSectionLatencyTag(section, tag);
          taskFns.push(() =>
            handleTestLatency(
              'proxy_list',
              section.sectionName,
              serializedTag,
              section.latencyTestTimeout,
            ),
          );
        } else {
          taskFns.push(() =>
            handleTestLatency(
              'group',
              section.sectionName,
              tag,
              section.latencyTestTimeout,
            ),
          );
        }
      } else {
        taskFns.push(() =>
          handleTestLatency(
            'proxy',
            section.sectionName,
            testable[0].code,
            section.latencyTestTimeout,
          ),
        );
      }
    }
    if (taskFns.length > 0) {
      const maxConcurrency = 2;
      let cursor = 0;
      const runWorker = async () => {
        while (cursor < taskFns.length) {
          const idx = cursor++;
          await taskFns[idx]();
        }
      };
      await Promise.all(
        Array.from({ length: Math.min(maxConcurrency, taskFns.length) }, () =>
          runWorker(),
        ),
      );
    }
  } finally {
    isTestingAllSections = false;
    void renderSectionsWidget();
  }
}

async function handleCopyOutbound(outbound: Tachyon.Outbound) {
  let link = '';
  if (outbound.code) {
    try {
      const liveRes = await fetchCoreProxyLink(outbound.code);
      if (liveRes.success && liveRes.data) {
        link = String(liveRes.data.link || liveRes.data.uri || '').trim();
      }
    } catch {
      // fall back to static link below
    }
  }
  if (!link) {
    link = outbound.link || '';
  }

  if (link && isCopyableProxyLink(link)) {
    copyToClipboard(link);
    return;
  }
  showToast(_('Proxy link is unavailable'), 'error');
}

type LiveClashModeCache = {
  mode: string;
  modeList: string[];
  profilesOverview: RoutingProfilesOverview | null;
  loaded: boolean;
  fetching: boolean;
  switching: boolean;
};

const liveClashModeCache: LiveClashModeCache = {
  mode: 'rule',
  modeList: ['rule', 'global', 'direct'],
  profilesOverview: null,
  loaded: false,
  fetching: false,
  switching: false,
};

async function refreshLiveClashMode() {
  if (liveClashModeCache.fetching) return;
  liveClashModeCache.fetching = true;
  try {
    const [res, profRes] = await Promise.all([
      fetchClashConfigs(),
      fetchRoutingProfiles().catch(() => ({
        success: false as const,
        data: undefined,
      })),
    ]);
    if (profRes.success && profRes.data) {
      liveClashModeCache.profilesOverview = profRes.data;
    }
    if (res.success && res.data) {
      const d = res.data;
      if (typeof d.mode === 'string' && d.mode.trim()) {
        liveClashModeCache.mode = d.mode.trim();
      }
      const rawList = Array.isArray(d['mode-list'])
        ? d['mode-list']
        : Array.isArray(d.mode_list)
          ? d.mode_list
          : Array.isArray(d.modes)
            ? d.modes
            : null;
      if (rawList && rawList.length > 0) {
        const clean = rawList
          .map((m) => String(m || '').trim())
          .filter(Boolean);
        if (clean.length > 0) {
          liveClashModeCache.modeList = clean;
        }
      }
      if (
        liveClashModeCache.mode &&
        !liveClashModeCache.modeList.includes(liveClashModeCache.mode)
      ) {
        liveClashModeCache.modeList = [
          ...liveClashModeCache.modeList,
          liveClashModeCache.mode,
        ];
      }
      liveClashModeCache.loaded = true;
      void renderSystemServicesWidget();
    }
  } catch {
    // ignore background fetch failures
  } finally {
    liveClashModeCache.fetching = false;
  }
}

function renderLiveClashModeControl(isTachyonRunning: boolean): HTMLElement {
  if (
    isTachyonRunning &&
    !liveClashModeCache.loaded &&
    !liveClashModeCache.fetching
  ) {
    void refreshLiveClashMode();
  }
  const overview = liveClashModeCache.profilesOverview;
  const customProfiles = (overview?.profiles || []).filter((p) => p.enabled);
  if (customProfiles.length > 0 && overview) {
    const isAuto = overview.mode !== 'manual';
    const currentValue = isAuto ? 'auto' : overview.active_profile || 'rule';
    const autoTitle = `${tr('Авто', 'Auto')} (${formatProfileLabel(overview, true)}${overview.reason ? ` · ${overview.reason}` : ''})`;
    const options: Array<{ value: string; label: string }> = [
      { value: 'auto', label: autoTitle },
      { value: 'rule', label: tr('Основной (вручную)', 'Primary (manual)') },
      ...customProfiles.map((p) => ({
        value: p.id,
        label: p.name || p.id,
      })),
    ];
    return E(
      'select',
      {
        class: 'cbi-input-select tachyon-clash-mode-select',
        disabled:
          !isTachyonRunning || liveClashModeCache.switching ? true : undefined,
        title: overview.reason
          ? `${tr('Сценарий маршрутизации', 'Routing Profile')}: ${overview.reason}`
          : tr(
              'Переключение сценария маршрутизации в 1 клик',
              'One-click routing profile switcher',
            ),
        change: async (ev: Event) => {
          const el = ev.currentTarget as HTMLSelectElement | null;
          const nextProfile = el?.value?.trim();
          if (!nextProfile || liveClashModeCache.switching) return;
          liveClashModeCache.switching = true;
          if (el) el.disabled = true;
          try {
            const res = await activateRoutingProfile(nextProfile);
            if (!res.success) {
              showToast(
                res.error ||
                  tr(
                    'Не удалось переключить сценарий',
                    'Failed to switch routing profile',
                  ),
                'error',
              );
            } else if (res.data) {
              liveClashModeCache.profilesOverview = res.data;
              liveClashModeCache.mode = res.data.active_profile || 'rule';
              liveClashModeCache.loaded = true;
              const chosenLabel =
                nextProfile === 'auto'
                  ? formatProfileLabel(res.data, true)
                  : options.find((o) => o.value === nextProfile)?.label ||
                    nextProfile;
              showToast(
                tr(
                  `Сценарий переключён: «${chosenLabel}»`,
                  `Switched routing profile: "${chosenLabel}"`,
                ),
                'success',
              );
            }
          } catch (err: any) {
            showToast(
              err?.message ||
                tr(
                  'Не удалось переключить сценарий',
                  'Failed to switch routing profile',
                ),
              'error',
            );
          } finally {
            liveClashModeCache.switching = false;
            void renderSystemServicesWidget();
          }
        },
      } as any,
      options.map((opt) =>
        E(
          'option',
          {
            value: opt.value,
            selected: opt.value === currentValue ? true : undefined,
          },
          opt.label,
        ),
      ),
    );
  }
  const modes = liveClashModeCache.modeList.length
    ? liveClashModeCache.modeList
    : ['rule', 'global', 'direct'];
  const currentMode = liveClashModeCache.mode || modes[0] || 'rule';
  return E(
    'select',
    {
      class: 'cbi-input-select tachyon-clash-mode-select',
      disabled:
        !isTachyonRunning || liveClashModeCache.switching ? true : undefined,
      title: tr(
        'Мгновенное переключение clash_mode через PATCH /configs без перезапуска ядра',
        'Instant clash_mode switch via PATCH /configs without restarting the core',
      ),
      change: async (ev: Event) => {
        const el = ev.currentTarget as HTMLSelectElement | null;
        const nextMode = el?.value?.trim();
        if (!nextMode || liveClashModeCache.switching) return;
        liveClashModeCache.switching = true;
        if (el) el.disabled = true;
        try {
          const res = await patchClashMode(nextMode);
          if (res.success) {
            liveClashModeCache.mode = nextMode;
            liveClashModeCache.loaded = true;
            showToast(
              tr(
                `Режим ядра переключён на «${nextMode}» без перезапуска`,
                `Switched core mode to "${nextMode}" without restart`,
              ),
              'success',
            );
          } else {
            showToast(
              res.error ||
                tr(
                  'Не удалось переключить режим ядра',
                  'Failed to switch core mode',
                ),
              'error',
            );
          }
        } catch (err: any) {
          showToast(
            err?.message ||
              tr(
                'Не удалось переключить режим ядра',
                'Failed to switch core mode',
              ),
            'error',
          );
        } finally {
          liveClashModeCache.switching = false;
          void renderSystemServicesWidget();
        }
      },
    } as any,
    modes.map((m) =>
      E(
        'option',
        {
          value: m,
          selected: m === currentMode ? true : undefined,
        },
        m,
      ),
    ),
  );
}

function formatUrlTestModalValue(value: unknown) {
  if (typeof value === 'boolean') {
    return value ? _('Yes') : _('No');
  }

  const text = `${value ?? ''}`.trim();
  return text || _('No');
}

export function getUrlTestLatencyClass(latency: number) {
  // -1 is what the dashboard stores for "did not answer". It used to fall through
  // to the < 800 branch and paint a dead node green.
  if (!latency || latency < 0) {
    return 'tachyon_dashboard-page__outbound-grid__item__latency--empty';
  }

  if (latency < 800) {
    return 'tachyon_dashboard-page__outbound-grid__item__latency--green';
  }

  if (latency < 1500) {
    return 'tachyon_dashboard-page__outbound-grid__item__latency--yellow';
  }

  return 'tachyon_dashboard-page__outbound-grid__item__latency--red';
}

export function formatUrlTestLatency(latency: number) {
  return latency && latency > 0 ? `${latency}ms` : 'N/A';
}

function renderDetailsUrl(value: unknown) {
  const url = `${value ?? ''}`.trim();

  if (!/^https?:\/\//i.test(url)) {
    return E('span', {}, formatUrlTestModalValue(value));
  }

  return E(
    'a',
    {
      class: 'tachyon_dashboard-page__urltest-details__url',
      href: url,
      target: '_blank',
      rel: 'noopener noreferrer',
    },
    url,
  );
}

function normalizeDetailsUrlList(primaryUrl?: string, urls?: string[]) {
  const seen = new Set<string>();
  const result: string[] = [];
  for (const item of [...(urls || []), primaryUrl || '']) {
    const trimmed = `${item || ''}`.trim();
    if (trimmed && !seen.has(trimmed)) {
      seen.add(trimmed);
      result.push(trimmed);
    }
  }
  return result;
}

function renderDetailsUrls(primaryUrl?: string, urls?: string[]) {
  const list = normalizeDetailsUrlList(primaryUrl, urls);
  if (list.length <= 1) {
    return renderDetailsUrl(list[0] ?? primaryUrl);
  }

  return E(
    'div',
    { class: 'tachyon_dashboard-page__urltest-details__url-list' },
    list.map((url, idx) =>
      E('div', { class: 'tachyon_dashboard-page__urltest-details__url-item' }, [
        E(
          'span',
          { class: 'tachyon_dashboard-page__urltest-details__url-index' },
          `#${idx + 1}`,
        ),
        renderDetailsUrl(url),
      ]),
    ),
  );
}

function formatMultiUrlStrategyLabel(strategy?: string) {
  const key = `${strategy || 'worst_case'}`.trim().toLowerCase();
  if (key === 'best_case') {
    return _('At least one URL (best latency)');
  }
  if (key === 'best_case_target') {
    return _('Target URL #1 priority');
  }
  if (key === 'average') {
    return _('Average latency across URLs');
  }
  return _('All URLs must respond (worst latency)');
}

function formatBalancerModeLabel(mode?: string) {
  const key = `${mode || 'least_test'}`.trim().toLowerCase();
  switch (key) {
    case 'stability':
      return _('Stability (EWMA + RFC 3550 Jitter + Loss Penalty)');
    case 'sticky':
      return _('Sticky Flow (Rendezvous HRW by Client / Domain)');
    case 'least_load':
      return _('Least Load (Active Connections × RTT)');
    case 'weighted':
      return _('Weighted (Smooth WRR by 1/RTT²)');
    case 'passive':
      return _('Passive Circuit Breaker (Early-Abort Quarantine)');
    case 'hedged':
      return _('Hedged (Happy Eyeballs Parallel Backup)');
    case 'throughput':
      return _('Throughput (Active Bandwidth Decay)');
    case 'quota':
      return _('Quota (Traffic Quota Balancer)');
    case 'round_robin':
      return _('Round-Robin Pool');
    case 'failover':
      return _('Failover (Pin Current Until Failure)');
    case 'priority':
      return _('Priority (Ordered Failover Tiers)');
    default:
      return _('Fastest (Lowest RTT)');
  }
}

function shortenUrlForPopover(rawUrl: string, idx: number) {
  const trimmed = `${rawUrl || ''}`.trim();
  const stripped = trimmed.replace(/^https?:\/\//i, '').replace(/\/$/, '');
  const shortText =
    stripped.length > 32 ? `${stripped.slice(0, 29)}...` : stripped;
  return `#${idx + 1} ${shortText || trimmed}`;
}

function renderMemberUrlDelaysPopover(
  member: Tachyon.UrlTestMember,
  urls?: string[],
) {
  const memberDelays = member.urlDelays || {};
  const effectiveUrls = normalizeDetailsUrlList(undefined, [
    ...(urls || []),
    ...Object.keys(memberDelays),
  ]);

  if (effectiveUrls.length <= 1 && Object.keys(memberDelays).length === 0) {
    return null;
  }

  return E(
    'span',
    {
      class:
        'tachyon_dashboard-page__urltest-details__url-delays-trigger tachyon_proto-popover-trigger',
      tabIndex: 0,
      title: _('Latency by URL'),
    },
    [
      'i',
      E('div', { class: 'tachyon_proto-popover' }, [
        E('div', { class: 'tachyon_proto-popover__header' }, [
          E(
            'span',
            { class: 'tachyon_proto-popover__title' },
            _('Latency by URL'),
          ),
        ]),
        E(
          'div',
          { class: 'tachyon_proto-popover__rows' },
          effectiveUrls.map((url, idx) => {
            const rawDelayVal = memberDelays[url];
            const delayVal =
              rawDelayVal === undefined &&
              idx === 0 &&
              typeof member.latency === 'number' &&
              member.latency !== 0
                ? member.latency
                : rawDelayVal;
            const hasDelay = typeof delayVal === 'number' && delayVal > 0;
            const isFailed = typeof delayVal === 'number' && delayVal <= 0;
            return E('div', { class: 'tachyon_proto-popover__row' }, [
              E(
                'span',
                {
                  class: 'tachyon_proto-popover__key',
                  title: url,
                },
                shortenUrlForPopover(url, idx),
              ),
              E(
                'span',
                {
                  class: `tachyon_proto-popover__val ${getUrlTestLatencyClass(
                    hasDelay ? delayVal : -1,
                  )}`,
                },
                hasDelay ? `${delayVal}ms` : isFailed ? _('timeout') : 'N/A',
              ),
            ]);
          }),
        ),
      ]),
    ],
  );
}

function parseIntervalToSeconds(raw?: string, fallbackSec = 180) {
  const s = `${raw || ''}`.trim().toLowerCase();
  if (!s) return fallbackSec;
  if (/^\d+$/.test(s)) {
    const val = Number(s);
    return val > 0 ? val : fallbackSec;
  }
  let total = 0;
  let matched = false;
  const regex = /(\d+)\s*(h|m|s)/g;
  let m: RegExpExecArray | null;
  while ((m = regex.exec(s)) !== null) {
    matched = true;
    const n = Number(m[1]);
    const unit = m[2];
    if (unit === 'h') total += n * 3600;
    else if (unit === 'm') total += n * 60;
    else total += n;
  }
  return matched && total > 0 ? total : fallbackSec;
}

function formatCountdownSeconds(sec: number) {
  const clamped = Math.max(0, Math.floor(sec));
  if (clamped >= 60) {
    const mins = Math.floor(clamped / 60);
    const rem = clamped % 60;
    return `↻ ${mins}m ${rem}s`;
  }
  return `↻ ${clamped}s`;
}

export interface ModalLiveCheckSchedule {
  mode: 'active-only' | 'full-pool';
  timerIntervalRaw: string;
  timerIntervalSec: number;
  fullIntervalRaw?: string;
  fullIntervalSec: number | null;
}

export function resolveModalActiveMember<
  T extends Tachyon.UrlTestMember,
>(info: { selectedCode?: string; outbounds?: T[] }): T | undefined {
  const members = info.outbounds || [];
  if (info.selectedCode) {
    const byCode = members.find((member) => member.code === info.selectedCode);
    if (byCode) return byCode;
  }
  return members.find((member) => member.selected);
}

export function resolveModalLiveCheckSchedule(options: {
  activeCheckInterval?: string;
  fullInterval?: string;
  hasActiveTarget: boolean;
}): ModalLiveCheckSchedule {
  const activeRaw = `${options.activeCheckInterval || ''}`.trim();
  const fullRaw = `${options.fullInterval || ''}`.trim();
  const activeSec = activeRaw ? parseIntervalToSeconds(activeRaw, 0) : 0;
  const fullSec = fullRaw ? parseIntervalToSeconds(fullRaw, 0) : 0;

  if (
    activeSec > 0 &&
    options.hasActiveTarget &&
    (!fullSec || activeSec !== fullSec)
  ) {
    return {
      mode: 'active-only',
      timerIntervalRaw: activeRaw,
      timerIntervalSec: activeSec,
      fullIntervalRaw: fullSec > 0 ? fullRaw : undefined,
      fullIntervalSec: fullSec > 0 ? fullSec : null,
    };
  }

  const fallbackRaw = activeRaw || fullRaw || '3m';
  const fallbackSec = parseIntervalToSeconds(fallbackRaw, 180);
  return {
    mode: 'full-pool',
    timerIntervalRaw: fallbackRaw,
    timerIntervalSec: fallbackSec,
    fullIntervalRaw: fullSec > 0 ? fullRaw : fallbackRaw,
    fullIntervalSec: fullSec > 0 ? fullSec : fallbackSec,
  };
}

function renderLiveCheckField(
  intervalRaw?: string,
  updatedAtSec?: number,
  options?: {
    activeOnly?: boolean;
    fullIntervalRaw?: string;
  },
) {
  const labelText = `${intervalRaw || '3m'}`.trim() || '3m';
  const intervalSec = parseIntervalToSeconds(labelText, 180);
  const nowSec = Math.floor(Date.now() / 1000);
  const elapsed =
    updatedAtSec && updatedAtSec > 0 && nowSec >= updatedAtSec
      ? (nowSec - updatedAtSec) % intervalSec
      : 0;
  const remaining = Math.max(1, intervalSec - elapsed);
  const fullText = `${options?.fullIntervalRaw || ''}`.trim();
  const scopeLabel = options?.activeOnly
    ? fullText
      ? tr(
          `активный узел; полный пул каждые ${fullText}`,
          `active node; full pool every ${fullText}`,
        )
      : tr('активный узел', 'active node')
    : tr('весь пул', 'full pool');

  return E(
    'div',
    { class: 'tachyon_dashboard-page__urltest-details__live-check' },
    [
      E('span', {}, `${_('Every')} ${labelText} (${scopeLabel})`),
      E(
        'span',
        {
          class: 'tachyon_dashboard-page__urltest-details__live-timer',
        },
        formatCountdownSeconds(remaining),
      ),
    ],
  );
}

function getDetectedCountryFlag(country?: string) {
  const code = `${country || ''}`.trim().toUpperCase();

  if (!/^[A-Z]{2}$/.test(code)) {
    return '';
  }

  return String.fromCodePoint(
    ...code.split('').map((char) => 0x1f1e6 + char.charCodeAt(0) - 65),
  );
}

function renderDetailsMemberName(member: Tachyon.UrlTestMember) {
  const countryFlag = getDetectedCountryFlag(member.country);
  const displayTitle = countryFlag
    ? member.displayName
    : ensureOutboundDisplayFlag(member);
  const elements = countryFlag
    ? [
        E(
          'span',
          { class: 'tachyon_dashboard-page__urltest-details__country-badge' },
          countryFlag,
        ),
        ...renderFlagEmojis(displayTitle),
      ]
    : renderFlagEmojis(displayTitle);

  if (member.prefix) {
    const pStyle = resolvePrefixBadgeStyle(member.prefix);
    return [
      ...elements,
      E(
        'span',
        {
          class: 'tachyon_dashboard-page__outbound-grid__item__prefix-badge',
          style: `margin-left: 6px; background: ${pStyle.bg}; color: ${pStyle.color}; border: 1px solid ${pStyle.border}; font-weight: 600; cursor: pointer;`,
          title: _('Click to customize prefix colors'),
          click: (event: MouseEvent) =>
            openPrefixColorPickerModal(member.prefix!, event),
        },
        renderFlagEmojis(member.prefix),
      ),
    ];
  }

  return elements;
}

function renderUrlTestSelectedValue(info: Tachyon.UrlTestInfo) {
  const selectedMember = info.outbounds.find((member) => member.selected);
  const selectedName =
    selectedMember?.displayName || info.selectedName || info.selectedCode || '';
  const name = formatUrlTestModalValue(selectedName);

  if (name === _('No')) {
    return E('span', {}, name);
  }

  const modeBadge = info.isManualSelection
    ? E(
        'span',
        {
          class: 'badge badge-warning',
          style:
            'margin-left: 8px; padding: 2px 6px; font-size: 11px; background: rgba(255, 152, 0, 0.2); color: #ff9800; border-radius: 3px;',
        },
        _('Manual'),
      )
    : E(
        'span',
        {
          class: 'badge badge-info',
          style:
            'margin-left: 8px; padding: 2px 6px; font-size: 11px; background: rgba(33, 150, 243, 0.2); color: #2196f3; border-radius: 3px;',
        },
        _('Auto'),
      );

  return E(
    'span',
    { class: 'tachyon_dashboard-page__urltest-details__selected-value' },
    [
      E(
        'span',
        { class: 'tachyon_dashboard-page__urltest-details__selected-name' },
        selectedMember ? renderDetailsMemberName(selectedMember) : name,
      ),
      ...(selectedMember?.type
        ? [
            renderOutboundTypeWithPopover(
              selectedMember.type,
              selectedMember.transport,
              selectedMember.details,
              'tachyon_dashboard-page__urltest-details__selected-type',
            ),
          ]
        : []),
      ...(selectedMember
        ? [
            E(
              'span',
              { class: getUrlTestLatencyClass(selectedMember.latency) },
              formatUrlTestLatency(selectedMember.latency),
            ),
            ...(renderMemberUrlDelaysPopover(selectedMember, info.urls)
              ? [renderMemberUrlDelaysPopover(selectedMember, info.urls)!]
              : []),
          ]
        : []),
      modeBadge,
      ...(info.fallbackActive
        ? [
            E(
              'span',
              {
                class: 'badge badge-warning',
                title: _(
                  'No server reached all health check URLs; fallback mode is active (best partial match selected).',
                ),
                style:
                  'margin-left: 6px; padding: 2px 6px; font-size: 11px; background: rgba(245, 158, 11, 0.22); color: #f59e0b; border: 1px solid rgba(245, 158, 11, 0.45); border-radius: 3px; display: inline-flex; align-items: center; gap: 3px;',
              },
              [
                renderAlertTriangleIcon(11),
                E(
                  'span',
                  {},
                  `Fallback (${info.passedUrls ?? 1}/${info.totalUrls ?? 2} URL)`,
                ),
              ],
            ),
          ]
        : []),
    ],
  );
}

function renderUrlTestCopyButton(
  title: string,
  onClick: (event: MouseEvent) => void,
) {
  return E(
    'button',
    {
      type: 'button',
      class: 'btn tachyon_dashboard-page__urltest-details__copy-button',
      title,
      'aria-label': title,
      click: onClick,
    },
    renderCopyIcon24(),
  );
}

const modalNodesSortState = new Map<
  string,
  { col: 'name' | 'type' | 'latency'; dir: 'asc' | 'desc' }
>();

function renderCommonDetailsModal(
  info: any,
  fields: Array<{
    label: string;
    value?: unknown;
    children?: Array<HTMLElement | string>;
  }>,
  renderMemberName: (member: any) => any,
  isPriority: boolean,
  section?: Tachyon.OutboundGroup,
  outbound?: Tachyon.Outbound,
) {
  const isManual = Boolean(info.isManualSelection);
  const sortKey = `${section?.code || ''}:${outbound?.code || info.code || ''}`;
  const isRu =
    typeof document !== 'undefined' &&
    (document.documentElement?.lang || '').toLowerCase().startsWith('ru');
  const tableEl = E('div', {
    class: 'tachyon_dashboard-page__urltest-details__table',
  });
  const colInds = new Map<'name' | 'type' | 'latency', HTMLElement>();
  const colBtns = new Map<'name' | 'type' | 'latency', HTMLElement>();

  const populateModalRows = () => {
    const sortState = modalNodesSortState.get(sortKey);
    colInds.forEach((ind, col) => {
      const isActive = Boolean(sortState && sortState.col === col);
      ind.textContent = isActive
        ? sortState!.dir === 'asc'
          ? ' ▲'
          : ' ▼'
        : '';
      colBtns.get(col)?.classList.toggle('is-active', isActive);
    });

    const rawMembers: any[] = Array.isArray(info.outbounds)
      ? [...info.outbounds]
      : [];
    const sortedMembers = sortState
      ? rawMembers.sort((a, b) => {
          let cmp = 0;
          if (sortState.col === 'name') {
            cmp = String(a.displayName || a.code || '').localeCompare(
              String(b.displayName || b.code || ''),
              'ru',
            );
          } else if (sortState.col === 'type') {
            const ta = `${a.type || ''} ${a.transport || ''}`.trim();
            const tb = `${b.type || ''} ${b.transport || ''}`.trim();
            cmp = ta.localeCompare(tb, 'ru');
          } else if (sortState.col === 'latency') {
            const la =
              typeof a.latency === 'number' && a.latency > 0
                ? a.latency
                : a.latency < 0
                  ? 999998
                  : 999999;
            const lb =
              typeof b.latency === 'number' && b.latency > 0
                ? b.latency
                : b.latency < 0
                  ? 999998
                  : 999999;
            cmp = la - lb;
          }
          return sortState.dir === 'asc' ? cmp : -cmp;
        })
      : rawMembers;

    if (!sortedMembers.length) {
      tableEl.replaceChildren(
        E(
          'div',
          { class: 'tachyon_dashboard-page__urltest-details__empty' },
          _('Node list is empty'),
        ),
      );
      return;
    }

    tableEl.replaceChildren(
      ...sortedMembers.map((member: any) => {
        const isMemberActive =
          member.selected || member.code === info.selectedCode;

        return E(
          'div',
          {
            class: [
              'tachyon_dashboard-page__urltest-details__row',
              isMemberActive
                ? 'tachyon_dashboard-page__urltest-details__row--active'
                : '',
            ]
              .filter(Boolean)
              .join(' '),
          },
          [
            E(
              'div',
              {
                class: 'tachyon_dashboard-page__urltest-details__row-name',
              },
              isPriority
                ? [
                    E(
                      'b',
                      {
                        class:
                          'tachyon_dashboard-page__urltest-details__priority-name',
                      },
                      renderMemberName(member),
                    ),
                    ...(member.type
                      ? [
                          renderOutboundTypeWithPopover(
                            member.type,
                            member.transport,
                            member.details,
                            'tachyon_dashboard-page__urltest-details__row-type',
                          ),
                        ]
                      : []),
                  ]
                : [
                    E('b', {}, renderMemberName(member)),
                    ...(member.type
                      ? [
                          renderOutboundTypeWithPopover(
                            member.type,
                            member.transport,
                            member.details,
                            'tachyon_dashboard-page__urltest-details__row-type',
                          ),
                        ]
                      : []),
                  ],
            ),
            E(
              'div',
              {
                class: 'tachyon_dashboard-page__urltest-details__row-actions',
              },
              [
                E(
                  'div',
                  {
                    class: 'tachyon_dashboard-page__urltest-details__row-meta',
                  },
                  [
                    E(
                      'span',
                      {
                        class: getUrlTestLatencyClass(member.latency),
                        style: 'cursor: pointer; user-select: none;',
                        title: _('Click to test latency'),
                        click: async (ev: MouseEvent) => {
                          ev.preventDefault();
                          ev.stopPropagation();
                          const badgeEl =
                            ev.currentTarget as HTMLElement | null;
                          if (badgeEl) {
                            badgeEl.textContent = '…';
                          }
                          const urls = normalizeDetailsUrlList(
                            info.url || info.healthUrl,
                            info.urls || info.healthUrls,
                          );
                          const probeUrls =
                            urls.length > 0
                              ? urls
                              : ['https://www.gstatic.com/generate_204'];
                          const perUrlMap = await probeModalMultiUrlLatencies(
                            [member],
                            probeUrls,
                          );
                          const mDelays = perUrlMap.get(member.code);
                          if (mDelays) {
                            const positive = Object.values(mDelays).filter(
                              (d) => d > 0,
                            );
                            const nextLatency =
                              positive.length > 0 ? Math.max(...positive) : -1;
                            member.latency = nextLatency;
                            member.urlDelays = {
                              ...(member.urlDelays || {}),
                              ...mDelays,
                            };
                            customProxyLatencies.set(member.code, nextLatency);
                            capMapSize(customProxyLatencies);
                          }
                          populateModalRows();
                        },
                      },
                      formatUrlTestLatency(member.latency),
                    ),
                    ...(member.telemetry
                      ? (() => {
                          const t = member.telemetry!;
                          const tipParts: string[] = [];
                          if (t.ewma_rtt_ms)
                            tipParts.push(`EWMA: ${t.ewma_rtt_ms} ${_('ms')}`);
                          if (t.jitter_ms)
                            tipParts.push(
                              `${_('Jitter')}: ±${t.jitter_ms} ${_('ms')}`,
                            );
                          if (t.loss_penalty_ms)
                            tipParts.push(
                              `${_('Penalty')}: +${t.loss_penalty_ms} ${_('ms')}`,
                            );
                          if (t.active_conns)
                            tipParts.push(
                              `${_('Connections')}: ${t.active_conns}`,
                            );
                          if (t.throughput_kib_s)
                            tipParts.push(
                              `${_('Throughput')}: ${t.throughput_kib_s} ${_('KiB/s')}`,
                            );
                          if (t.transferred_kib)
                            tipParts.push(
                              `${_('Traffic')}: ${(t.transferred_kib / 1024).toFixed(1)} ${_('MiB')}`,
                            );
                          if (t.quarantined) {
                            return [
                              E(
                                'span',
                                {
                                  class: 'badge badge-warning',
                                  title: tipParts.join(' · '),
                                  style:
                                    'margin-left: 6px; padding: 1px 5px; font-size: 10px; font-variant-numeric: tabular-nums;',
                                },
                                `${_('Quarantine')} ${t.quarantine_rem_s || 0}${_('s')}`,
                              ),
                            ];
                          }
                          if (
                            tipParts.length > 0 &&
                            (t.jitter_ms ||
                              t.loss_penalty_ms ||
                              t.active_conns ||
                              t.throughput_kib_s)
                          ) {
                            const metricLabels: string[] = [];
                            if (t.jitter_ms) {
                              metricLabels.push(`±${t.jitter_ms} ${_('ms')}`);
                            }
                            if (t.loss_penalty_ms) {
                              metricLabels.push(
                                `+${t.loss_penalty_ms} ${_('ms')}`,
                              );
                            }
                            if (metricLabels.length === 0 && t.active_conns) {
                              metricLabels.push(
                                `${t.active_conns} ${_('conn.')}`,
                              );
                            }
                            if (
                              metricLabels.length === 0 &&
                              t.throughput_kib_s
                            ) {
                              metricLabels.push(
                                `${t.throughput_kib_s} ${_('KiB/s')}`,
                              );
                            }
                            return [
                              E(
                                'span',
                                {
                                  title: tipParts.join(' · '),
                                  style:
                                    'margin-left: 6px; font-size: 11px; opacity: 0.72; font-variant-numeric: tabular-nums;',
                                },
                                metricLabels.join(' · '),
                              ),
                            ];
                          }
                          return [];
                        })()
                      : []),
                    ...(renderMemberUrlDelaysPopover(
                      member,
                      info.urls || info.healthUrls,
                    )
                      ? [
                          renderMemberUrlDelaysPopover(
                            member,
                            info.urls || info.healthUrls,
                          )!,
                        ]
                      : []),
                  ],
                ),
                ...(section && section.withTagSelect
                  ? isMemberActive
                    ? [
                        E(
                          'span',
                          {
                            class:
                              'badge badge-success tachyon_dashboard-page__urltest-details__active-badge',
                          },
                          [
                            svgEl(
                              'svg',
                              {
                                width: '12',
                                height: '12',
                                viewBox: '0 0 24 24',
                                fill: 'none',
                                stroke: 'currentColor',
                                'stroke-width': '2',
                                'stroke-linecap': 'round',
                                'stroke-linejoin': 'round',
                              },
                              [
                                svgEl('polyline', {
                                  points: '20 6 9 17 4 12',
                                }),
                              ],
                            ),
                            _('Active'),
                          ],
                        ),
                      ]
                    : isPriority ||
                        section.outbounds.some((o) => o.code === member.code)
                      ? [
                          E(
                            'button',
                            {
                              type: 'button',
                              class:
                                'btn cbi-button tachyon_dashboard-page__urltest-details__select-btn',
                              click: async (event: MouseEvent) => {
                                event.preventDefault();
                                const btn =
                                  event.currentTarget as HTMLButtonElement | null;
                                if (btn) {
                                  btn.disabled = true;
                                }
                                try {
                                  const targetSelector =
                                    section.code || outbound?.code || '';
                                  await handleChooseOutbound(
                                    section.sectionName,
                                    targetSelector,
                                    member.code,
                                  );
                                  const updatedSection = store
                                    .get()
                                    .sectionsWidget.data.find(
                                      (s) =>
                                        s.sectionName === section.sectionName,
                                    );
                                  const updatedOutbound =
                                    updatedSection?.outbounds.find(
                                      (o) => o.code === outbound?.code,
                                    );
                                  if (updatedSection && updatedOutbound) {
                                    if (isPriority) {
                                      handleShowPriorityInfo(
                                        updatedSection,
                                        updatedOutbound,
                                      );
                                    } else {
                                      handleShowUrlTestInfo(
                                        updatedSection,
                                        updatedOutbound,
                                      );
                                    }
                                  } else {
                                    ui.hideModal();
                                  }
                                } finally {
                                  if (btn && btn.isConnected) {
                                    btn.disabled = false;
                                  }
                                }
                              },
                            },
                            _('Select'),
                          ),
                        ]
                      : []
                  : []),
                (() => {
                  const matchedOutbound = section?.outbounds?.find(
                    (o) =>
                      o.code === member.code ||
                      (member.displayName &&
                        o.displayName === member.displayName),
                  );
                  const effectiveLink = member.link || matchedOutbound?.link;
                  const canCopyMemberLink = Boolean(
                    member.canCopyLink ||
                      matchedOutbound?.canCopyLink ||
                      isCopyableProxyLink(effectiveLink),
                  );
                  return canCopyMemberLink
                    ? renderUrlTestCopyButton(_('Copy proxy link'), (event) => {
                        event.preventDefault();
                        void handleCopyOutbound({
                          ...matchedOutbound,
                          ...member,
                          link: effectiveLink,
                          canCopyLink: true,
                        });
                      })
                    : E('span', {
                        class:
                          'tachyon_dashboard-page__urltest-details__copy-placeholder',
                      });
                })(),
              ],
            ),
          ],
        );
      }),
    );
  };

  const makeSortPill = (col: 'name' | 'type' | 'latency', label: string) => {
    const ind = E('span', { style: 'font-size: 10px; opacity: 0.8;' });
    colInds.set(col, ind);
    const btn = E(
      'button',
      {
        type: 'button',
        class:
          'btn cbi-button tachyon_dashboard-page__urltest-details__sort-pill',
        click: (e: MouseEvent) => {
          e.preventDefault();
          const cur = modalNodesSortState.get(sortKey);
          if (cur && cur.col === col) {
            modalNodesSortState.set(sortKey, {
              col,
              dir: cur.dir === 'asc' ? 'desc' : 'asc',
            });
          } else {
            modalNodesSortState.set(sortKey, { col, dir: 'asc' });
          }
          populateModalRows();
        },
      },
      [E('span', {}, label), ind],
    );
    colBtns.set(col, btn);
    return btn;
  };

  populateModalRows();

  return E('div', { class: 'tachyon_dashboard-page__urltest-details' }, [
    E(
      'dl',
      { class: 'tachyon_dashboard-page__urltest-details__params' },
      fields.map(({ label, value, children }) =>
        E('div', { class: 'tachyon_dashboard-page__urltest-details__param' }, [
          E('dt', {}, label),
          E(
            'dd',
            {},
            children || [E('span', {}, formatUrlTestModalValue(value))],
          ),
        ]),
      ),
    ),
    E('div', { class: 'tachyon_dashboard-page__urltest-details__outbounds' }, [
      E(
        'div',
        {
          class: 'tachyon_dashboard-page__urltest-details__outbounds-title',
          style:
            'display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 8px;',
        },
        [
          E('span', {}, _('Nodes')),
          E(
            'div',
            {
              style:
                'display: inline-flex; align-items: center; gap: 6px; flex-wrap: wrap;',
            },
            [
              makeSortPill('name', isRu ? 'Сервер' : _('Server')),
              makeSortPill('type', isRu ? 'Протокол' : _('Protocol')),
              makeSortPill('latency', isRu ? 'Задержка' : _('Latency')),
            ],
          ),
        ],
      ),
      tableEl,
    ]),
    E('div', { class: 'tachyon_dashboard-page__urltest-details__footer' }, [
      ...(section && outbound && isManual
        ? [
            E(
              'button',
              {
                type: 'button',
                class: 'btn cbi-button cbi-button-apply',
                click: async (event: MouseEvent) => {
                  event.preventDefault();
                  const btn = event.currentTarget as HTMLButtonElement | null;
                  if (btn) {
                    btn.disabled = true;
                  }
                  await handleChooseOutbound(
                    section.sectionName,
                    section.code,
                    outbound.code,
                  );
                  const updatedSection = store
                    .get()
                    .sectionsWidget.data.find(
                      (s) => s.sectionName === section.sectionName,
                    );
                  const updatedOutbound = updatedSection?.outbounds.find(
                    (o) => o.code === outbound.code,
                  );
                  if (updatedSection && updatedOutbound) {
                    if (isPriority) {
                      handleShowPriorityInfo(updatedSection, updatedOutbound);
                    } else {
                      handleShowUrlTestInfo(updatedSection, updatedOutbound);
                    }
                  } else {
                    ui.hideModal();
                  }
                },
              },
              _('Switch to auto-selection'),
            ),
          ]
        : []),
      E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button cbi-button-neutral',
          click: () => {
            if (selectedDashboardSectionCode) {
              openSectionInspectorModal(selectedDashboardSectionCode);
            } else {
              ui.hideModal();
            }
          },
        },
        _('Close'),
      ),
    ]),
  ]);
}

function renderUrlTestInfoModal(
  outbound: Tachyon.Outbound,
  section?: Tachyon.OutboundGroup,
) {
  const info = outbound.urlTestInfo;

  if (!info) {
    return E('div', {}, _('URLTest details are unavailable'));
  }

  const liveSchedule = resolveModalLiveCheckSchedule({
    activeCheckInterval: info.activeCheckInterval,
    fullInterval: info.interval,
    hasActiveTarget: Boolean(resolveModalActiveMember(info)),
  });
  const effectiveUrls = normalizeDetailsUrlList(info.url, info.urls);
  const fields: Array<{
    label: string;
    value?: unknown;
    children?: Array<HTMLElement | string>;
  }> = [
    {
      label: _('Selected'),
      children: [renderUrlTestSelectedValue(info)],
    },
    ...(info.mode && info.mode !== 'least_test'
      ? [{ label: _('Algorithm'), value: formatBalancerModeLabel(info.mode) }]
      : []),
    {
      label: effectiveUrls.length > 1 ? _('Testing URLs') : _('Testing URL'),
      children: [renderDetailsUrls(info.url, info.urls)],
    },
    ...(effectiveUrls.length > 1 || info.multiUrlStrategy
      ? [
          {
            label: _('Multi-URL strategy'),
            value: formatMultiUrlStrategyLabel(info.multiUrlStrategy),
          },
        ]
      : []),
    {
      label: _('Live check'),
      children: [
        renderLiveCheckField(liveSchedule.timerIntervalRaw, info.updatedAt, {
          activeOnly: liveSchedule.mode === 'active-only',
          fullIntervalRaw:
            liveSchedule.mode === 'active-only' &&
            liveSchedule.fullIntervalSec &&
            liveSchedule.fullIntervalSec > liveSchedule.timerIntervalSec
              ? liveSchedule.fullIntervalRaw
              : undefined,
        }),
      ],
    },
    { label: _('Interval'), value: info.interval },
    {
      label: _('Tolerance'),
      value:
        info.tolerance != null && /^\d+$/.test(String(info.tolerance).trim())
          ? `${String(info.tolerance).trim()} ms`
          : info.tolerance,
    },
    { label: _('Idle timeout'), value: info.idleTimeout },
    {
      label: _('Interrupt connections'),
      value: info.interruptExistConnections,
    },
  ];

  return renderCommonDetailsModal(
    info,
    fields,
    (member) => renderDetailsMemberName(member),
    false,
    section,
    outbound,
  );
}

function applyPriorityDaemonStatusToInfo(
  info: Tachyon.UrlTestInfo | Tachyon.PriorityInfo,
  st: Record<string, any>,
) {
  let changed = false;
  if (st.fallback_active !== undefined) {
    info.fallbackActive = Boolean(st.fallback_active);
    info.passedUrls = Number(st.passed_urls || 0);
    info.totalUrls = Number(st.total_urls || 0);
    changed = true;
  }
  if (typeof st.updated_at === 'number' && st.updated_at > 0) {
    info.updatedAt = st.updated_at;
    changed = true;
  }
  if (
    typeof st.active_check_interval === 'string' &&
    st.active_check_interval
  ) {
    info.activeCheckInterval = st.active_check_interval;
    changed = true;
  }
  if (Array.isArray(st.urls) && st.urls.length > 0) {
    if ('urls' in info || !('healthUrls' in info)) {
      (info as Tachyon.UrlTestInfo).urls = st.urls.filter(Boolean);
    } else {
      (info as Tachyon.PriorityInfo).healthUrls = st.urls.filter(Boolean);
    }
    changed = true;
  }
  if (st.url_delays && typeof st.url_delays === 'object') {
    const delaysMap = st.url_delays as Record<string, Record<string, number>>;
    const effectiveUrls =
      'healthUrls' in info
        ? normalizeDetailsUrlList(info.healthUrl, info.healthUrls)
        : normalizeDetailsUrlList(
            (info as Tachyon.UrlTestInfo).url,
            (info as Tachyon.UrlTestInfo).urls,
          );
    info.outbounds = (info.outbounds || []).map((member) => {
      const mDelays = delaysMap[member.code];
      if (mDelays && typeof mDelays === 'object') {
        changed = true;
        const mergedUrlDelays = { ...(member.urlDelays || {}), ...mDelays };
        const derivedLatency =
          !member.latency || member.latency === 0
            ? computeMultiUrlSummaryLatency(
                mergedUrlDelays,
                effectiveUrls,
                info.multiUrlStrategy,
                member.latency,
              )
            : member.latency;
        if (derivedLatency && derivedLatency !== 0) {
          customProxyLatencies.set(member.code, derivedLatency);
        }
        return {
          ...member,
          latency: derivedLatency,
          urlDelays: mergedUrlDelays,
        };
      }
      return member;
    });
  }
  return changed;
}

async function probeModalMultiUrlLatencies(
  members: Tachyon.UrlTestMember[],
  urls: string[],
  groupTag?: string,
  onProgress?: (partial: Map<string, Record<string, number>>) => void,
): Promise<Map<string, Record<string, number>>> {
  const result = new Map<string, Record<string, number>>();
  const cleanUrls = urls.map((u) => `${u || ''}`.trim()).filter(Boolean);
  if (cleanUrls.length === 0 || !members.length) {
    return result;
  }

  const memberTags = members
    .map((m) => `${m.code || ''}`.trim())
    .filter(Boolean);
  const cleanGroupTag = `${groupTag || ''}`.trim();

  if (cleanGroupTag && memberTags.length > 1) {
    const fallbackTasks: Array<{ tag: string; url: string }> = [];
    for (const url of cleanUrls) {
      let batchMap: Record<string, number> | null = null;
      try {
        const batchRes = await TachyonShellMethods.getClashApiGroupLatency(
          cleanGroupTag,
          '3500',
          url,
        );
        if (
          batchRes.success &&
          batchRes.data &&
          typeof batchRes.data === 'object'
        ) {
          const rawData = batchRes.data as any;
          const delaysObj =
            rawData.delays && typeof rawData.delays === 'object'
              ? rawData.delays
              : rawData;
          if (delaysObj && typeof delaysObj === 'object') {
            batchMap = {};
            for (const [k, v] of Object.entries(delaysObj)) {
              if (k === 'success' || k === 'error') continue;
              const num = Number(v);
              if (Number.isFinite(num) && num > 0) {
                batchMap[k] = num;
              }
            }
          }
        }
      } catch {
        batchMap = null;
      }

      if (batchMap && Object.keys(batchMap).length > 0) {
        for (const tag of memberTags) {
          const d = batchMap[tag];
          if (typeof d === 'number' && d > 0) {
            const mapForTag = result.get(tag) || {};
            mapForTag[url] = d;
            result.set(tag, mapForTag);
          } else {
            fallbackTasks.push({ tag, url });
          }
        }
        onProgress?.(result);
      } else {
        for (const tag of memberTags) {
          fallbackTasks.push({ tag, url });
        }
      }
    }

    if (fallbackTasks.length > 0) {
      let fIdx = 0;
      const fConc = Math.min(6, fallbackTasks.length);
      const fWorker = async () => {
        while (fIdx < fallbackTasks.length) {
          const current = fallbackTasks[fIdx++];
          try {
            const res = await TachyonShellMethods.getClashApiProxyLatency(
              normalizeClashProbeTag(current.tag),
              '2500',
              current.url,
            );
            const delayVal =
              res.success &&
              res.data &&
              typeof (res.data as any).delay === 'number' &&
              (res.data as any).delay > 0
                ? Number((res.data as any).delay)
                : -1;
            const mapForTag = result.get(current.tag) || {};
            mapForTag[current.url] = delayVal;
            result.set(current.tag, mapForTag);
          } catch {
            const mapForTag = result.get(current.tag) || {};
            mapForTag[current.url] = -1;
            result.set(current.tag, mapForTag);
          }
        }
      };
      await Promise.all(Array.from({ length: fConc }, fWorker));
      onProgress?.(result);
    }
    return result;
  }

  const tasks: Array<{ tag: string; url: string }> = [];
  for (const tag of memberTags) {
    for (const url of cleanUrls) {
      tasks.push({ tag, url });
    }
  }

  let idx = 0;
  const concurrency = Math.min(6, tasks.length);
  const worker = async () => {
    while (idx < tasks.length) {
      const current = tasks[idx++];
      try {
        const res = await TachyonShellMethods.getClashApiProxyLatency(
          normalizeClashProbeTag(current.tag),
          '2500',
          current.url,
        );
        const delayVal =
          res.success &&
          res.data &&
          typeof (res.data as any).delay === 'number' &&
          (res.data as any).delay > 0
            ? Number((res.data as any).delay)
            : -1;
        const mapForTag = result.get(current.tag) || {};
        mapForTag[current.url] = delayVal;
        result.set(current.tag, mapForTag);
      } catch {
        const mapForTag = result.get(current.tag) || {};
        mapForTag[current.url] = -1;
        result.set(current.tag, mapForTag);
      }
    }
  };

  await Promise.all(Array.from({ length: concurrency }, worker));
  onProgress?.(result);
  return result;
}

function attachModalLiveCheckTimer(
  body: HTMLElement,
  intervalRaw: string | undefined,
  onCycleTriggered: () => Promise<void>,
) {
  if (typeof window === 'undefined') return;
  const intervalSec = parseIntervalToSeconds(intervalRaw, 180);
  let remaining = intervalSec;
  let probing = false;
  let seenOverlayActive = false;

  const isOverlayActive = () =>
    typeof document === 'undefined' ||
    !document.body ||
    Boolean(document.body.classList?.contains?.('modal-overlay-active'));

  const stopTimer = () => {
    window.clearInterval(timerId);
    if (typeof document !== 'undefined') {
      document.removeEventListener?.('tachyon-modal-hidden', onHidden);
    }
  };

  const onHidden = () => {
    if (!body.isConnected || !isOverlayActive()) {
      stopTimer();
    }
  };

  if (typeof document !== 'undefined') {
    document.addEventListener?.('tachyon-modal-hidden', onHidden);
  }

  const timerId = window.setInterval(() => {
    if (body.isConnected && isOverlayActive()) {
      seenOverlayActive = true;
    }
    if (!body.isConnected || (seenOverlayActive && !isOverlayActive())) {
      stopTimer();
      return;
    }
    const badge = body.querySelector<HTMLElement>(
      '.tachyon_dashboard-page__urltest-details__live-timer',
    );
    if (probing) {
      if (badge) badge.textContent = `↻ ${_('checking...')}`;
      return;
    }
    remaining -= 1;
    if (remaining <= 0) {
      remaining = intervalSec;
      probing = true;
      if (badge) badge.textContent = `↻ ${_('checking...')}`;
      void onCycleTriggered().finally(() => {
        probing = false;
        remaining = intervalSec;
      });
      return;
    }
    if (badge) {
      badge.textContent = formatCountdownSeconds(remaining);
    }
  }, 1000);
}

function syncUrlTestMembersWithLatencies(
  info: Tachyon.UrlTestInfo,
  section?: Tachyon.OutboundGroup,
  outbound?: Tachyon.Outbound,
) {
  const secOutboundByCode = new Map<string, Tachyon.Outbound>();
  (section?.outbounds || []).forEach((ob) => {
    secOutboundByCode.set(ob.code, ob);
  });

  info.outbounds = (info.outbounds || []).map((member) => {
    const customLat = customProxyLatencies.get(member.code);
    const secLat = secOutboundByCode.get(member.code)?.latency;
    const isSelected = member.selected || member.code === info.selectedCode;
    let nextLatency =
      customLat !== undefined
        ? customLat
        : typeof member.latency === 'number' && member.latency !== 0
          ? member.latency
          : typeof secLat === 'number' && secLat !== 0
            ? secLat
            : 0;
    if (
      nextLatency === 0 &&
      isSelected &&
      outbound &&
      typeof outbound.latency === 'number' &&
      outbound.latency > 0
    ) {
      nextLatency = outbound.latency;
    }
    return nextLatency !== member.latency
      ? { ...member, latency: nextLatency }
      : member;
  });
}

async function runModalScheduledLiveProbe(options: {
  info: {
    code?: string;
    selectedCode?: string;
    activeCheckInterval?: string;
    interval?: string;
    multiUrlStrategy?: string;
    outbounds: Tachyon.UrlTestMember[];
  };
  probeUrls: string[];
  groupTag?: string;
  lastFullProbeAtMs: number;
  isConnected: () => boolean;
  onFullProbeStarted: (startedAtMs: number) => void;
  onApplyPerUrlMap: (
    perUrlMap: Map<string, Record<string, number>>,
    urls: string[],
  ) => void;
}): Promise<void> {
  const { info, probeUrls, groupTag, isConnected } = options;
  if (probeUrls.length === 0 || !isConnected()) return;

  const activeMember = resolveModalActiveMember(info);
  const schedule = resolveModalLiveCheckSchedule({
    activeCheckInterval: info.activeCheckInterval,
    fullInterval: info.interval,
    hasActiveTarget: Boolean(activeMember),
  });

  const nowMs = Date.now();
  const shouldRunFullRefresh =
    schedule.mode === 'full-pool' ||
    (schedule.fullIntervalSec !== null &&
      schedule.fullIntervalSec > schedule.timerIntervalSec &&
      nowMs - options.lastFullProbeAtMs >= schedule.fullIntervalSec * 1000);

  if (shouldRunFullRefresh || !activeMember) {
    options.onFullProbeStarted(nowMs);
    const perUrlMap = await probeModalMultiUrlLatencies(
      info.outbounds || [],
      probeUrls,
      groupTag,
      groupTag
        ? (partial) => options.onApplyPerUrlMap(partial, probeUrls)
        : undefined,
    );
    options.onApplyPerUrlMap(perUrlMap, probeUrls);
    return;
  }

  // Probe only the active node during live-check ticks; fall back to a full-pool
  // probe only if the active node fails or reports dead.
  const activeMap = await probeModalMultiUrlLatencies(
    [activeMember],
    probeUrls,
  );
  if (!isConnected()) return;
  options.onApplyPerUrlMap(activeMap, probeUrls);

  const activeDelays = activeMap.get(activeMember.code);
  const activeLatency = activeDelays
    ? computeMultiUrlSummaryLatency(
        activeDelays,
        probeUrls,
        info.multiUrlStrategy,
        -1,
      )
    : -1;
  if (activeMap.size === 0 || activeLatency <= 0) {
    options.onFullProbeStarted(Date.now());
    const fullMap = await probeModalMultiUrlLatencies(
      info.outbounds || [],
      probeUrls,
      groupTag,
      groupTag
        ? (partial) => options.onApplyPerUrlMap(partial, probeUrls)
        : undefined,
    );
    options.onApplyPerUrlMap(fullMap, probeUrls);
  }
}

export function handleShowUrlTestInfo(
  section: Tachyon.OutboundGroup,
  outbound: Tachyon.Outbound,
) {
  if (!outbound.urlTestInfo) {
    return;
  }

  const info = outbound.urlTestInfo;
  syncUrlTestMembersWithLatencies(info, section, outbound);
  const body = E('div', {}, [renderUrlTestInfoModal(outbound, section)]);

  ui.showModal(
    `${_('URLTest details')}: ${
      outbound.urlTestInfo.displayName || outbound.displayName
    }`,
    body,
  );

  const repaintModal = () => {
    if (!body.isConnected) return;
    if (body.querySelector('.tachyon_proto-popover-trigger:hover')) return;
    syncUrlTestMembersWithLatencies(info, section, outbound);
    body.replaceChildren(
      renderUrlTestInfoModal(
        { ...outbound, urlTestInfo: { ...info } },
        section,
      ),
    );
  };

  const applyPerUrlMapToInfo = (
    perUrlMap: Map<string, Record<string, number>>,
    activeUrls?: string[],
  ) => {
    if (!body.isConnected || perUrlMap.size === 0) return;
    const targetUrls =
      activeUrls && activeUrls.length > 0
        ? activeUrls
        : normalizeDetailsUrlList(info.url, info.urls);
    info.updatedAt = Math.floor(Date.now() / 1000);
    info.outbounds = (info.outbounds || []).map((member) => {
      const mDelays = perUrlMap.get(member.code);
      if (!mDelays) return member;
      const mergedUrlDelays = { ...(member.urlDelays || {}), ...mDelays };
      const nextLatency = computeMultiUrlSummaryLatency(
        mergedUrlDelays,
        targetUrls,
        info.multiUrlStrategy,
        member.latency,
      );
      if (nextLatency !== 0) {
        customProxyLatencies.set(member.code, nextLatency);
      }
      return {
        ...member,
        latency: nextLatency,
        urlDelays: mergedUrlDelays,
      };
    });
    capMapSize(customProxyLatencies);
    repaintModal();
  };

  let lastFullProbeAtMs = Date.now();
  const runFullPoolProbe = async () => {
    const urls = normalizeDetailsUrlList(info.url, info.urls);
    const probeUrls =
      urls.length > 0 ? urls : ['https://www.gstatic.com/generate_204'];
    if (!body.isConnected) return;
    lastFullProbeAtMs = Date.now();
    const perUrlMap = await probeModalMultiUrlLatencies(
      info.outbounds || [],
      probeUrls,
      info.code,
      (partial) => applyPerUrlMapToInfo(partial, probeUrls),
    );
    applyPerUrlMapToInfo(perUrlMap, probeUrls);
  };

  if (typeof fs !== 'undefined' && typeof fs.read === 'function' && info.code) {
    const encCode = encodeURIComponent(info.code);
    fs.read(`/var/run/tachyon/priority/${encCode}.json`)
      .catch(() => fs.read(`/tmp/run/tachyon/priority/${encCode}.json`))
      .then((raw) => {
        if (
          !raw ||
          typeof raw !== 'string' ||
          !raw.trim().startsWith('{') ||
          !body.isConnected
        ) {
          return;
        }
        const st = JSON.parse(raw);
        if (
          st &&
          typeof st === 'object' &&
          applyPriorityDaemonStatusToInfo(info, st)
        ) {
          repaintModal();
        }
      })
      .catch(() => '')
      .finally(() => {
        const urls = normalizeDetailsUrlList(info.url, info.urls);
        const hasMissingUrlDelays =
          urls.length > 1 &&
          urls.some((u) =>
            (info.outbounds || []).some(
              (m) => !m.urlDelays || m.urlDelays[u] === undefined,
            ),
          );
        const hasMissingLatencies = (info.outbounds || []).some(
          (m) => !m.latency || m.latency === 0,
        );
        if (hasMissingUrlDelays || hasMissingLatencies) {
          void runFullPoolProbe();
        }
      });
  } else {
    const urls = normalizeDetailsUrlList(info.url, info.urls);
    const hasMissingLatencies = (info.outbounds || []).some(
      (m) => !m.latency || m.latency === 0,
    );
    if (urls.length > 1 || hasMissingLatencies) {
      void runFullPoolProbe();
    }
  }

  const liveSchedule = resolveModalLiveCheckSchedule({
    activeCheckInterval: info.activeCheckInterval,
    fullInterval: info.interval,
    hasActiveTarget: Boolean(resolveModalActiveMember(info)),
  });

  attachModalLiveCheckTimer(body, liveSchedule.timerIntervalRaw, async () => {
    const urls = normalizeDetailsUrlList(info.url, info.urls);
    const probeUrls =
      urls.length > 0 ? urls : ['https://www.gstatic.com/generate_204'];
    await runModalScheduledLiveProbe({
      info,
      probeUrls,
      groupTag: info.code,
      lastFullProbeAtMs,
      isConnected: () => body.isConnected,
      onFullProbeStarted: (startedAtMs) => {
        lastFullProbeAtMs = startedAtMs;
      },
      onApplyPerUrlMap: applyPerUrlMapToInfo,
    });
  });
}

function renderPrioritySelectedValue(info: Tachyon.PriorityInfo) {
  const selectedMember = info.outbounds.find((member) => member.selected);
  const selectedName =
    selectedMember?.displayName || info.selectedName || info.selectedCode || '';
  const name = formatUrlTestModalValue(selectedName);

  if (name === _('No')) {
    return E('span', {}, name);
  }

  const modeBadge = info.isManualSelection
    ? E(
        'span',
        {
          class: 'badge badge-warning',
          style:
            'margin-left: 8px; padding: 2px 6px; font-size: 11px; background: rgba(255, 152, 0, 0.2); color: #ff9800; border-radius: 3px;',
        },
        _('Manual'),
      )
    : E(
        'span',
        {
          class: 'badge badge-info',
          style:
            'margin-left: 8px; padding: 2px 6px; font-size: 11px; background: rgba(33, 150, 243, 0.2); color: #2196f3; border-radius: 3px;',
        },
        _('Auto'),
      );

  return E(
    'span',
    { class: 'tachyon_dashboard-page__urltest-details__selected-value' },
    [
      E(
        'span',
        {
          class: [
            'tachyon_dashboard-page__urltest-details__selected-name',
            selectedMember
              ? 'tachyon_dashboard-page__urltest-details__priority-name'
              : '',
          ]
            .filter(Boolean)
            .join(' '),
        },
        selectedMember ? renderPriorityMemberName(selectedMember) : name,
      ),
      ...(selectedMember?.type
        ? [
            renderOutboundTypeWithPopover(
              selectedMember.type,
              selectedMember.transport,
              selectedMember.details,
              'tachyon_dashboard-page__urltest-details__selected-type',
            ),
          ]
        : []),
      ...(selectedMember
        ? [
            E(
              'span',
              { class: getUrlTestLatencyClass(selectedMember.latency) },
              formatUrlTestLatency(selectedMember.latency),
            ),
            ...(renderMemberUrlDelaysPopover(selectedMember, info.healthUrls)
              ? [renderMemberUrlDelaysPopover(selectedMember, info.healthUrls)!]
              : []),
          ]
        : []),
      modeBadge,
      ...(info.fallbackActive
        ? [
            E(
              'span',
              {
                class: 'badge badge-warning',
                title: _(
                  'No server reached all health check URLs; fallback mode is active (best partial match selected).',
                ),
                style:
                  'margin-left: 6px; padding: 2px 6px; font-size: 11px; background: rgba(245, 158, 11, 0.22); color: #f59e0b; border: 1px solid rgba(245, 158, 11, 0.45); border-radius: 3px; display: inline-flex; align-items: center; gap: 3px;',
              },
              [
                renderAlertTriangleIcon(11),
                E(
                  'span',
                  {},
                  `Fallback (${info.passedUrls ?? 1}/${info.totalUrls ?? 2} URL)`,
                ),
              ],
            ),
          ]
        : []),
    ],
  );
}

function renderPriorityMemberName(member: Tachyon.PriorityMember) {
  const countryFlag = getDetectedCountryFlag(member.country);
  const displayTitle = countryFlag
    ? member.displayName
    : ensureOutboundDisplayFlag(member);
  const flagElements = countryFlag
    ? [
        E(
          'span',
          { class: 'tachyon_dashboard-page__urltest-details__country-badge' },
          countryFlag,
        ),
      ]
    : [];

  const levelBadge = resolvePriorityLevelBadge(member, displayTitle);
  const elements = [
    ...flagElements,
    ...(levelBadge
      ? [
          E(
            'span',
            {
              class: 'tachyon_dashboard-page__urltest-details__priority-level',
            },
            levelBadge,
          ),
        ]
      : []),
    ...renderFlagEmojis(displayTitle),
  ];

  if (member.prefix) {
    const pStyle = resolvePrefixBadgeStyle(member.prefix);
    return [
      ...elements,
      E(
        'span',
        {
          class: 'tachyon_dashboard-page__outbound-grid__item__prefix-badge',
          style: `margin-left: 6px; background: ${pStyle.bg}; color: ${pStyle.color}; border: 1px solid ${pStyle.border}; font-weight: 600; cursor: pointer;`,
          title: _('Click to customize prefix colors'),
          click: (event: MouseEvent) =>
            openPrefixColorPickerModal(member.prefix!, event),
        },
        renderFlagEmojis(member.prefix),
      ),
    ];
  }

  return elements;
}

function renderPriorityInfoModal(
  outbound: Tachyon.Outbound,
  section?: Tachyon.OutboundGroup,
) {
  const info = outbound.priorityInfo;

  if (!info) {
    return E('div', {}, _('Priority details are unavailable'));
  }

  const liveSchedule = resolveModalLiveCheckSchedule({
    activeCheckInterval: info.activeCheckInterval,
    hasActiveTarget: Boolean(resolveModalActiveMember(info)),
  });
  const effectiveUrls = normalizeDetailsUrlList(
    info.healthUrl,
    info.healthUrls,
  );
  const fields: Array<{
    label: string;
    value?: unknown;
    children?: Array<HTMLElement | string>;
  }> = [
    {
      label: _('Selected'),
      children: [renderPrioritySelectedValue(info)],
    },
    {
      label: effectiveUrls.length > 1 ? _('Check URLs') : _('Check URL'),
      children: [renderDetailsUrls(info.healthUrl, info.healthUrls)],
    },
    ...(effectiveUrls.length > 1 || info.multiUrlStrategy
      ? [
          {
            label: _('Multi-URL strategy'),
            value: formatMultiUrlStrategyLabel(info.multiUrlStrategy),
          },
        ]
      : []),
    {
      label: _('Live check'),
      children: [
        renderLiveCheckField(liveSchedule.timerIntervalRaw, info.updatedAt, {
          activeOnly: liveSchedule.mode === 'active-only',
        }),
      ],
    },
    {
      label: _('Check interval'),
      value: info.activeCheckInterval,
    },
    { label: _('Unavailability timeout'), value: info.checkTimeout },
    {
      label: _('Higher-level check interval'),
      value: info.recoveryCheckInterval,
    },
    {
      label: _('Select the fastest node'),
      value: info.pickFastest,
    },
    {
      label: _('Automatically select the fastest node in the current level'),
      value: info.switchToFasterSamePriority,
    },
    ...(info.switchToFasterSamePriority
      ? [
          {
            label: _('Faster server search interval'),
            value: info.fastestCheckInterval,
          },
        ]
      : []),
    {
      label: _('Interrupt connections'),
      value: info.interruptExistConnections,
    },
  ];

  return renderCommonDetailsModal(
    info,
    fields,
    (member) => renderPriorityMemberName(member),
    true,
    section,
    outbound,
  );
}

export function handleShowPriorityInfo(
  section: Tachyon.OutboundGroup,
  outbound: Tachyon.Outbound,
) {
  if (!outbound.priorityInfo) {
    return;
  }

  const info = outbound.priorityInfo;
  const body = E('div', {}, [renderPriorityInfoModal(outbound, section)]);

  ui.showModal(
    `${_('Priority details')}: ${
      outbound.priorityInfo.displayName || outbound.displayName
    }`,
    body,
  );

  const repaintModal = () => {
    if (!body.isConnected) return;
    if (body.querySelector('.tachyon_proto-popover-trigger:hover')) return;
    body.replaceChildren(
      renderPriorityInfoModal(
        { ...outbound, priorityInfo: { ...info } },
        section,
      ),
    );
  };

  if (typeof fs !== 'undefined' && typeof fs.read === 'function' && info.code) {
    const encCode = encodeURIComponent(info.code);
    fs.read(`/var/run/tachyon/priority/${encCode}.json`)
      .catch(() => fs.read(`/tmp/run/tachyon/priority/${encCode}.json`))
      .then((raw) => {
        if (
          !raw ||
          typeof raw !== 'string' ||
          !raw.trim().startsWith('{') ||
          !body.isConnected
        ) {
          return;
        }
        const st = JSON.parse(raw);
        if (
          st &&
          typeof st === 'object' &&
          applyPriorityDaemonStatusToInfo(info, st)
        ) {
          repaintModal();
        }
      })
      .catch(() => '');
  }

  // A priority group is a plain selector over raw server tags, so tachyon-core never
  // measures it and every fallback-level node reads N/A - even though the members
  // are reachable and the priority daemon probes them on its own schedule. Ask the
  // same Clash API the daemon asks, then repaint the modal with the numbers.
  void measurePriorityLatencies(info.outbounds || [], {
    healthUrl: info.healthUrl,
    existing: customProxyLatencies,
    probe: (tag, timeout, healthUrl) =>
      TachyonShellMethods.getClashApiProxyLatency(
        normalizeClashProbeTag(tag),
        timeout,
        healthUrl,
      ),
    // The core says what failed: the dial, the tls handshake, the status the
    // server answered with. "An error occurred in the delay test" on its own
    // leaves the user with nothing to act on.
    onFailure: (tag, reason) => {
      showToast(`${tag}: ${reason}`, 'error');
    },
  }).then((measured) => {
    if (measured.size === 0 || !body.isConnected) {
      return;
    }

    measured.forEach((delay, tag) => {
      customProxyLatencies.set(tag, delay);
    });
    capMapSize(customProxyLatencies);

    info.outbounds = (info.outbounds || []).map((member) => {
      const delay = measured.get(String(member.code || ''));
      return delay === undefined ? member : { ...member, latency: delay };
    });

    repaintModal();
  });

  const applyPriorityPerUrlMapToInfo = (
    perUrlMap: Map<string, Record<string, number>>,
    urls: string[],
  ) => {
    if (!body.isConnected || perUrlMap.size === 0) return;
    info.updatedAt = Math.floor(Date.now() / 1000);
    info.outbounds = (info.outbounds || []).map((member) => {
      const mDelays = perUrlMap.get(member.code);
      if (!mDelays) return member;
      const mergedUrlDelays = { ...(member.urlDelays || {}), ...mDelays };
      const nextLatency = computeMultiUrlSummaryLatency(
        mergedUrlDelays,
        urls,
        info.multiUrlStrategy,
        member.latency,
      );
      if (nextLatency !== 0) {
        customProxyLatencies.set(member.code, nextLatency);
      }
      return {
        ...member,
        latency: nextLatency,
        urlDelays: mergedUrlDelays,
      };
    });
    capMapSize(customProxyLatencies);
    repaintModal();
  };

  let lastFullProbeAtMs = Date.now();
  const liveSchedule = resolveModalLiveCheckSchedule({
    activeCheckInterval: info.activeCheckInterval,
    hasActiveTarget: Boolean(resolveModalActiveMember(info)),
  });

  attachModalLiveCheckTimer(body, liveSchedule.timerIntervalRaw, async () => {
    const urls = normalizeDetailsUrlList(info.healthUrl, info.healthUrls);
    if (urls.length === 0 || !body.isConnected) return;
    await runModalScheduledLiveProbe({
      info,
      probeUrls: urls,
      lastFullProbeAtMs,
      isConnected: () => body.isConnected,
      onFullProbeStarted: (startedAtMs) => {
        lastFullProbeAtMs = startedAtMs;
      },
      onApplyPerUrlMap: applyPriorityPerUrlMapToInfo,
    });
  });
}

async function handleUpdateSubscription(
  section: Tachyon.OutboundGroup,
  sourceIndex?: number,
  sourceId?: string,
) {
  const normalizedSourceId =
    typeof sourceId === 'string' ? sourceId.trim() : '';
  const targetSourceSelector =
    normalizedSourceId ||
    (typeof sourceIndex === 'number' && sourceIndex > 0
      ? sourceIndex
      : undefined);

  const currentSw = store.get().sectionsWidget;
  const targetKey = getSubscriptionUpdateTargetKey(
    section.sectionName,
    targetSourceSelector,
  );
  if (currentSw.subscriptionUpdatingSections[section.sectionName]) {
    return;
  }
  if (targetKey && currentSw.subscriptionUpdatingTargets[targetKey]) {
    return;
  }

  setSubscriptionUpdating(
    section.sectionName,
    true,
    true,
    targetSourceSelector,
  );
  let jobId = '';
  let ownsJobFollow = false;

  try {
    const startResponse = await TachyonShellMethods.subscriptionUpdateStart(
      section.sectionName,
      targetSourceSelector,
    );

    if (!startResponse.success) {
      throw new Error(startResponse.error);
    }

    jobId = startResponse.data.job_id;
    markUiActionOwned('subscription', jobId);
    if (followedSubscriptionJobs.has(jobId)) {
      return;
    }

    followedSubscriptionJobs.add(jobId);
    ownsJobFollow = true;
    const response = await TachyonShellMethods.waitSubscriptionUpdateJob(jobId);
    await completeSubscriptionUpdateJob(
      jobId,
      section.sectionName,
      response,
      targetSourceSelector,
    );
  } catch (error) {
    logger.error('[DASHBOARD]', 'handleUpdateSubscription: failed', error);
    if (!pageUnloading) {
      const message =
        error instanceof Error
          ? error.message
          : _('Failed to update subscriptions');

      setSubscriptionUpdating(
        section.sectionName,
        false,
        false,
        targetSourceSelector,
      );
      if (!isTransientRpcError(message)) {
        showToast(_('Failed to update subscriptions'), 'error');
      }
    }
  } finally {
    if (ownsJobFollow) {
      followedSubscriptionJobs.delete(jobId);
    }
  }
}

function shallowRecordEqual<T>(
  left: Record<string, T>,
  right: Record<string, T>,
) {
  const leftKeys = Object.keys(left);
  const rightKeys = Object.keys(right);

  if (leftKeys.length !== rightKeys.length) {
    return false;
  }

  return leftKeys.every((key) => left[key] === right[key]);
}

function canUpdateLatencyProgressInline(
  prev: StoreType['sectionsWidget'],
  next: StoreType['sectionsWidget'],
) {
  return (
    prev.loading === next.loading &&
    prev.failed === next.failed &&
    prev.data === next.data &&
    shallowRecordEqual(
      prev.latencyFetchingSections,
      next.latencyFetchingSections,
    ) &&
    shallowRecordEqual(
      prev.subscriptionUpdatingSections,
      next.subscriptionUpdatingSections,
    ) &&
    shallowRecordEqual(
      prev.subscriptionUpdatingTargets,
      next.subscriptionUpdatingTargets,
    ) &&
    shallowRecordEqual(
      prev.selectorSwitchingSections,
      next.selectorSwitchingSections,
    )
  );
}

const CONNECTION_LATENCY_ACTIONS = new Set([
  'vpn',
  'awg',
  'warp',
  'anytls',
  'snell',
  'mieru',
  'naive',
  'masque',
  'openvpn',
  'openconnect',
  'tewfai',
  'trusttunnel',
  'shadowtls',
  'desync',
]);

function isConnectionLatencySection(section: Tachyon.OutboundGroup): boolean {
  return (
    !section.withTagSelect &&
    CONNECTION_LATENCY_ACTIONS.has(section.action || '')
  );
}

function getActiveLatencyButtonLabel(
  section: Tachyon.OutboundGroup,
  latProgress?: Tachyon.LatencyActionProgress,
): string {
  return isConnectionLatencySection(section)
    ? _('Checking Connection...')
    : getLatencyTestLabel(latProgress);
}

export function canTestSectionLatency(section: Tachyon.OutboundGroup): boolean {
  if (isServiceGroup(section)) {
    return section.latencyTestCode === 'direct';
  }
  if (section.withTagSelect) {
    return true;
  }
  return (section.outbounds || []).some(
    (o) => !isNonTestableOutboundType(o.type) || isDirectHealthCheckOutbound(o),
  );
}

function triggerSectionLatencyTest(section: Tachyon.OutboundGroup) {
  if (isServiceGroup(section)) {
    if (section.latencyTestCode === 'direct') {
      void handleTestLatency(
        'proxy',
        section.sectionName,
        section.outbounds?.[0]?.code || 'direct',
        section.latencyTestTimeout,
      );
    }
    return;
  }
  if (section.withTagSelect) {
    const tag = section.latencyTestCodes?.length
      ? section.latencyTestCodes
      : section.latencyTestCode || section.code;
    if (Array.isArray(tag)) {
      const serializedTag = serializeSectionLatencyTag(section, tag);
      void handleTestLatency(
        'proxy_list',
        section.sectionName,
        serializedTag,
        section.latencyTestTimeout,
      );
      return;
    }
    void handleTestLatency(
      'group',
      section.sectionName,
      tag,
      section.latencyTestTimeout,
    );
    return;
  }
  const testable = (section.outbounds || []).filter(
    (o) => !isNonTestableOutboundType(o.type) || isDirectHealthCheckOutbound(o),
  );
  if (testable.length) {
    void handleTestLatency(
      'proxy',
      section.sectionName,
      testable[0].code,
      section.latencyTestTimeout,
    );
  }
}

function renderSectionSubscriptionButton(
  section: Tachyon.OutboundGroup,
  isSubUpdating: boolean,
): HTMLElement {
  return E(
    'button',
    {
      type: 'button',
      class: 'btn cbi-button tachyon-sec-accordion__action-btn',
      disabled: isSubUpdating ? true : undefined,
      click: (e: MouseEvent) => {
        e.preventDefault();
        if (!isSubUpdating) {
          void handleUpdateSubscription(section);
        }
      },
    },
    isSubUpdating
      ? [renderLoaderCircleIcon24(), E('span', {}, _('Updating...'))]
      : [renderRefreshCwIcon(13), E('span', {}, _('Update subscriptions'))],
  );
}

function renderSectionLatencyButton(
  section: Tachyon.OutboundGroup,
  isLatFetching: boolean,
  latProgress?: Tachyon.LatencyActionProgress,
): HTMLElement {
  return E(
    'button',
    {
      type: 'button',
      class: `btn cbi-button tachyon-sec-accordion__action-btn ${LATENCY_TEST_BUTTON_CLASS}`,
      'data-latency-section': section.sectionName,
      disabled: isLatFetching ? true : undefined,
      click: (e: MouseEvent) => {
        e.preventDefault();
        if (isLatFetching) return;
        triggerSectionLatencyTest(section);
      },
    },
    isLatFetching
      ? [
          renderLoaderCircleIcon24(),
          E(
            'span',
            { class: LATENCY_TEST_BUTTON_LABEL_CLASS },
            getActiveLatencyButtonLabel(section, latProgress),
          ),
        ]
      : [
          renderZapIcon(12),
          E(
            'span',
            { class: LATENCY_TEST_BUTTON_LABEL_CLASS },
            _('Test latency'),
          ),
        ],
  );
}

function findLatencyTestButtons(
  sectionName: string,
  container?: HTMLElement | null,
): HTMLButtonElement[] {
  const modalRoot = document.getElementById('tachyon-section-inspector-modal');
  const roots = [modalRoot, container].filter((root): root is HTMLElement =>
    Boolean(root),
  );
  const seen = new Set<HTMLButtonElement>();
  const buttons: HTMLButtonElement[] = [];

  for (const root of roots) {
    for (const button of Array.from(
      root.querySelectorAll<HTMLButtonElement>(`.${LATENCY_TEST_BUTTON_CLASS}`),
    )) {
      const targetSection =
        button.dataset?.latencySection ??
        button.getAttribute?.('data-latency-section');
      if (targetSection === sectionName && !seen.has(button)) {
        seen.add(button);
        buttons.push(button);
      }
    }
  }

  return buttons;
}

export function updateLatencyProgressInline(
  sectionsWidget: StoreType['sectionsWidget'],
) {
  const container = document.getElementById('dashboard-sections-grid');
  const modalRoot = document.getElementById('tachyon-section-inspector-modal');

  if (!container && !modalRoot) {
    return false;
  }

  let allUpdated = true;
  for (const section of sectionsWidget.data) {
    if (!sectionsWidget.latencyFetchingSections[section.sectionName]) {
      continue;
    }

    const buttons = findLatencyTestButtons(section.sectionName, container);
    if (buttons.length === 0) {
      allUpdated = false;
      continue;
    }

    const text = getActiveLatencyButtonLabel(
      section,
      sectionsWidget.latencyProgressSections[section.sectionName],
    );

    for (const button of buttons) {
      const label = button.querySelector<HTMLElement>(
        `.${LATENCY_TEST_BUTTON_LABEL_CLASS}`,
      );
      if (!label) {
        allUpdated = false;
        continue;
      }
      if (label.textContent !== text) {
        label.textContent = text;
      }
    }
  }

  return allUpdated;
}

// Renderer

let sectionsRenderFrame: number | null = null;
let sectionsRenderTimer: ReturnType<typeof setTimeout> | null = null;
function scheduleSectionsWidgetRender() {
  if (sectionsRenderFrame !== null || sectionsRenderTimer !== null) return;
  const run = () => {
    sectionsRenderFrame = null;
    sectionsRenderTimer = null;
    void renderSectionsWidget();
  };
  if (
    isUserActivelyScrolling() ||
    typeof requestAnimationFrame === 'undefined'
  ) {
    sectionsRenderTimer = setTimeout(run, isUserActivelyScrolling() ? 250 : 16);
    return;
  }
  sectionsRenderFrame = requestAnimationFrame(run);
}

function getSectionsWithCustomLatencies(): Tachyon.OutboundGroup[] {
  const sectionsWidget = store.get().sectionsWidget;

  return sectionsWidget.data.map((section) => {
    const skipSectionLatency = isServiceGroup(section);
    const sortMode = section.dashboardSettings?.sortMode || 'latency';
    const mappedOutbounds = section.outbounds.map((outbound) => {
      const isDirectProbe = isDirectHealthCheckOutbound(outbound);
      if (
        (skipSectionLatency || isNonTestableOutboundType(outbound.type)) &&
        !isDirectProbe
      ) {
        return {
          ...outbound,
          latency: 0,
        };
      }
      const probeTag = normalizeClashProbeTag(outbound.code);
      const customLatency =
        customProxyLatencies.get(outbound.code) ??
        (probeTag !== outbound.code
          ? customProxyLatencies.get(probeTag)
          : undefined);
      let latency = customLatency == null ? outbound.latency : customLatency;

      const urlTestInfo = outbound.urlTestInfo
        ? (() => {
            const membersWithLatency = outbound.urlTestInfo.outbounds.map(
              (member) => ({
                ...member,
                latency: customProxyLatencies.has(member.code)
                  ? customProxyLatencies.get(member.code)!
                  : member.latency,
              }),
            );
            const sortedMembers = sortUrlTestMembers(membersWithLatency);
            let selectedCode = outbound.urlTestInfo.selectedCode;
            let selectedName = outbound.urlTestInfo.selectedName;
            const currentSelectedMember = sortedMembers.find(
              (m) => m.code === selectedCode,
            );
            const bestAliveMember = sortedMembers.find((m) => m.latency > 0);
            if (
              bestAliveMember &&
              (!currentSelectedMember || currentSelectedMember.latency <= 0)
            ) {
              selectedCode = bestAliveMember.code;
              selectedName = bestAliveMember.displayName;
            }
            const activeMember = sortedMembers.find(
              (m) => m.code === selectedCode,
            );
            if (activeMember && activeMember.latency !== 0) {
              latency = activeMember.latency;
            }
            return {
              ...outbound.urlTestInfo,
              selectedCode,
              selectedName,
              outbounds: sortedMembers.map((m) => ({
                ...m,
                selected: m.code === selectedCode,
              })),
            };
          })()
        : undefined;

      const priorityInfo = outbound.priorityInfo
        ? {
            ...outbound.priorityInfo,
            outbounds: outbound.priorityInfo.outbounds.map((member) => ({
              ...member,
              latency: customProxyLatencies.has(member.code)
                ? customProxyLatencies.get(member.code)!
                : member.latency,
            })),
          }
        : undefined;
      if (priorityInfo && (!latency || latency === 0)) {
        const activePriorityMember =
          priorityInfo.outbounds.find(
            (m) => m.code === priorityInfo!.selectedCode,
          ) || priorityInfo.outbounds.find((m) => m.selected);
        if (activePriorityMember && activePriorityMember.latency !== 0) {
          latency = activePriorityMember.latency;
        }
      }

      return {
        ...outbound,
        latency,
        ...(isDirectProbe && customLatency !== undefined
          ? { runtimeAvailable: customLatency > 0 }
          : {}),
        urlTestInfo,
        priorityInfo,
      };
    });

    return {
      ...section,
      outbounds: skipSectionLatency
        ? mappedOutbounds
        : sortOutboundsForDashboard(mappedOutbounds, {
            sortByLatency: sortMode !== 'default',
            sortMode,
          }),
    };
  });
}

export function renderSectionInspectorModalContent(
  section: Tachyon.OutboundGroup,
  allSections: Tachyon.OutboundGroup[],
  proxySectionCount: number,
): HTMLElement {
  const sectionsWidget = store.get().sectionsWidget;
  const bwData = store.get().bandwidthWidget.data;
  const totData = store.get().trafficTotalWidget.data;

  const sectionSwitcher =
    allSections.length > 1
      ? E(
          'div',
          { class: 'tachyon-sec-modal__switcher' },
          allSections.map((sec) => {
            const isSelected = sec.code === section.code;
            return E(
              'button',
              {
                type: 'button',
                class: `tachyon-sec-modal__switch-pill ${
                  isSelected ? 'is-active' : ''
                }`,
                click: (e: MouseEvent) => {
                  e.preventDefault();
                  selectedDashboardSectionCode = sec.code;
                  openSectionInspectorModal(sec.code);
                  void renderSectionsWidget();
                },
              },
              renderFlagEmojis(sec.displayName || sec.sectionName || sec.code),
            );
          }),
        )
      : null;

  const tabsBar = E('div', { class: 'tachyon-sec-accordion__tabs' }, [
    E(
      'button',
      {
        type: 'button',
        class: `btn cbi-button tachyon-sec-accordion__tab-btn ${
          activeSectionModalTab === 'nodes' ? 'is-active' : ''
        }`,
        click: (e: MouseEvent) => {
          e.preventDefault();
          activeSectionModalTab = 'nodes';
          openSectionInspectorModal(section.code);
        },
      },
      [E('span', {}, tr('Узлы и балансировщики', 'Nodes & Balancers'))],
    ),
    E(
      'button',
      {
        type: 'button',
        class: `btn cbi-button tachyon-sec-accordion__tab-btn ${
          activeSectionModalTab === 'conditions' ? 'is-active' : ''
        }`,
        click: (e: MouseEvent) => {
          e.preventDefault();
          activeSectionModalTab = 'conditions';
          openSectionInspectorModal(section.code);
        },
      },
      [E('span', {}, tr('Условия и правила', 'Conditions & Rules'))],
    ),
  ]);

  const currentNodesViewMode = getDashboardNodesViewMode();
  const hasServerNodes =
    !isServiceGroup(section) &&
    Boolean(
      (section.outbounds || []).some((o) => !o.urlTestInfo && !o.priorityInfo),
    );
  const isSubUpdating = Boolean(
    sectionsWidget.subscriptionUpdatingSections[section.sectionName],
  );
  const isLatFetching = Boolean(
    sectionsWidget.latencyFetchingSections[section.sectionName],
  );
  const latProgress =
    sectionsWidget.latencyProgressSections[section.sectionName];

  const renderNodesHeaderControls = (inModal: boolean): HTMLElement[] => {
    const controls: HTMLElement[] = [];
    if (hasServerNodes) {
      controls.push(
        E('div', { class: 'tachyon-nodes-view-switch' }, [
          E(
            'button',
            {
              type: 'button',
              class: `btn cbi-button tachyon-nodes-view-switch__btn ${
                currentNodesViewMode === 'table' ? 'is-active' : ''
              }`,
              click: (e: MouseEvent) => {
                e.preventDefault();
                setDashboardNodesViewMode('table');
                if (inModal) {
                  openSectionInspectorModal(section.code);
                } else {
                  void renderSectionsWidget(true);
                }
              },
            },
            [renderListIcon(12), E('span', {}, tr('Таблица', 'Table'))],
          ),
          E(
            'button',
            {
              type: 'button',
              class: `btn cbi-button tachyon-nodes-view-switch__btn ${
                currentNodesViewMode === 'tiles' ? 'is-active' : ''
              }`,
              click: (e: MouseEvent) => {
                e.preventDefault();
                setDashboardNodesViewMode('tiles');
                if (inModal) {
                  openSectionInspectorModal(section.code);
                } else {
                  void renderSectionsWidget(true);
                }
              },
            },
            [renderLayoutGridIcon(12), E('span', {}, tr('Плитки', 'Tiles'))],
          ),
        ]),
      );
    }
    if ((section.subscriptionSourceCount || 0) > 0) {
      controls.push(renderSectionSubscriptionButton(section, isSubUpdating));
    }
    if (canTestSectionLatency(section)) {
      controls.push(
        renderSectionLatencyButton(section, isLatFetching, latProgress),
      );
    }
    return controls;
  };

  const modalHeaderControls =
    activeSectionModalTab === 'nodes' ? renderNodesHeaderControls(true) : [];
  const modalHeaderBar = E('div', { class: 'tachyon-sec-accordion__header' }, [
    tabsBar,
    ...(modalHeaderControls.length > 0
      ? [
          E(
            'div',
            { class: 'tachyon-sec-accordion__actions' },
            modalHeaderControls,
          ),
        ]
      : []),
  ]);

  const tabBody =
    activeSectionModalTab === 'nodes'
      ? E('div', { class: 'tachyon-sec-modal__nodes-pane' }, [
          renderSections({
            loading: false,
            failed: false,
            section,
            hideSectionHeader: true,
            showHidden: isDashboardShowHidden(),
            nodesViewMode: currentNodesViewMode,
            onChangeNodesViewMode: (mode) => {
              setDashboardNodesViewMode(mode);
              openSectionInspectorModal(section.code);
            },
            isCollapsed: false,
            onToggleCollapse: () => {
              toggleRoutingSectionExpanded(section.code);
            },
            collapsedSourceGroups,
            onToggleSourceGroupCollapse: (groupKey: string) => {
              if (collapsedSourceGroups.has(groupKey)) {
                collapsedSourceGroups.delete(groupKey);
              } else {
                collapsedSourceGroups.add(groupKey);
              }
              saveStringSetToStorage(
                COLLAPSED_SOURCE_GROUPS_KEY,
                collapsedSourceGroups,
              );
              void renderSectionsWidget(true);
            },
            activeCountryFilter: activeCountryFilters.get(section.sectionName),
            onFilterCountry: (sectionName: string, countryCode?: string) => {
              if (countryCode) {
                activeCountryFilters.set(sectionName, countryCode);
              } else {
                activeCountryFilters.delete(sectionName);
              }
              void renderSectionsWidget(true);
            },
            activeRegionFilter: activeRegionFilters.get(section.sectionName),
            onFilterRegion: (sectionName: string, regionCode?: string) => {
              if (regionCode && regionCode !== 'all') {
                activeRegionFilters.set(sectionName, regionCode);
              } else {
                activeRegionFilters.delete(sectionName);
              }
              void renderSectionsWidget(true);
            },
            onTestLatency: (tag: string | string[]) => {
              if (Array.isArray(tag)) {
                const serializedTag = serializeSectionLatencyTag(section, tag);
                void handleTestLatency(
                  'proxy_list',
                  section.sectionName,
                  serializedTag,
                  section.latencyTestTimeout,
                );
                return;
              }
              if (section.withTagSelect) {
                void handleTestLatency(
                  'group',
                  section.sectionName,
                  tag,
                  section.latencyTestTimeout,
                );
                return;
              }
              void handleTestLatency(
                'proxy',
                section.sectionName,
                tag,
                section.latencyTestTimeout,
              );
            },
            onChooseOutbound: (sectionName, selector, tag) => {
              void handleChooseOutbound(sectionName, selector, tag);
            },
            onCopyOutbound: (_sec, outbound) => {
              void handleCopyOutbound(outbound);
            },
            onShowUrlTestInfo: (sec, outbound) => {
              handleShowUrlTestInfo(sec, outbound);
            },
            onShowPriorityInfo: (sec, outbound) => {
              handleShowPriorityInfo(sec, outbound);
            },
            onUpdateSubscription: (sec, sourceIndex, sourceId) => {
              void handleUpdateSubscription(sec, sourceIndex, sourceId);
            },
            latencyFetching: isLatFetching,
            latencyProgress: latProgress,
            subscriptionUpdating: isSubUpdating,
            subscriptionUpdatingTargets:
              sectionsWidget.subscriptionUpdatingTargets,
            selectorSwitchingTag:
              sectionsWidget.selectorSwitchingSections[section.sectionName],
            onTestSingleOutbound: (sectionName, outboundCode) => {
              void handleTestSingleOutbound(sectionName, outboundCode);
            },
            testingOutboundCodes: singleTestingOutboundCodes,
            getNodeExitCountry: (nodeCode) =>
              nodeExitCountryController.getEntry(nodeCode),
            onEnsureNodeExitCountries: (nodeCodes) => {
              nodeExitCountryController.ensureNodes(nodeCodes);
            },
            onRefreshNodeExitCountry: (nodeCode) => {
              void nodeExitCountryController.refreshNode(nodeCode);
            },
            activeTempOverride: findActiveTempOverrideForSection(section),
            onSetTempOverride: isTempOverridesSupported()
              ? (secName, selector, tag, displayName) => {
                  openTempOverrideModal(secName, selector, tag, displayName);
                }
              : undefined,
            onClearTempOverride: isTempOverridesSupported()
              ? (secId) => {
                  void handleClearTempOverride(secId);
                }
              : undefined,
            sectionStats: getSectionConnectionStats(
              section.sectionName || 'main',
              proxySectionCount || 1,
              lastRawConnections,
              {
                downloadTotal: totData?.downloadTotal,
                uploadTotal: totData?.uploadTotal,
                downSpeed: bwData?.down,
                upSpeed: bwData?.up,
              },
              connectionRates,
              section,
            ),
          }),
        ])
      : E('div', { class: 'tachyon-sec-modal__conditions-pane' }, [
          renderSectionConditionsAndBalancersView(section, {
            onShowUrlTestInfo: (sec, outbound) => {
              handleShowUrlTestInfo(sec, outbound);
            },
            onShowPriorityInfo: (sec, outbound) => {
              handleShowPriorityInfo(sec, outbound);
            },
            onChooseOutbound: (sectionName, selector, tag) => {
              void handleChooseOutbound(sectionName, selector, tag);
            },
          }),
        ]);

  return E(
    'div',
    {
      id: 'tachyon-section-inspector-modal',
      class: 'tachyon-section-inspector-modal',
    },
    [
      ...(sectionSwitcher ? [sectionSwitcher] : []),
      modalHeaderBar,
      tabBody,
      E('div', { class: 'tachyon-sec-modal__footer' }, [
        E(
          'button',
          {
            type: 'button',
            class:
              'btn cbi-button tachyon-sec-accordion__action-btn tachyon-sec-accordion__action-btn--primary',
            click: (e: MouseEvent) => {
              e.preventDefault();
              const targetSecId = section.sectionName || section.code;
              selectedDashboardSectionCode = '';
              ui.hideModal();
              const openEntity = (globalThis as any).__tachyonOpenEntityModal;
              if (typeof openEntity === 'function' && targetSecId) {
                openEntity('section', targetSecId, 'sections');
                return;
              }
              if (activateAppShellNavKey('section:sections')) {
                return;
              }
              const navSub = document.querySelector<HTMLElement>(
                '.tachyon-sidebar__subitem[data-nav-key="section:sections"]',
              );
              if (navSub) {
                navSub.click();
              } else {
                const topTab = document.querySelector<HTMLElement>(
                  '.cbi-tabmenu > li[data-tab="cbi-tachyon-section"] a',
                );
                topTab?.click();
              }
            },
          },
          [
            renderSettingsIcon(13),
            E(
              'span',
              {},
              tr('Настроить секцию и правила →', 'Configure section & rules →'),
            ),
          ],
        ),
        E(
          'button',
          {
            type: 'button',
            class:
              'btn cbi-button cbi-button-neutral tachyon-sec-accordion__action-btn',
            click: (e: MouseEvent) => {
              e.preventDefault();
              selectedDashboardSectionCode = '';
              ui.hideModal();
              void renderSectionsWidget(true);
            },
          },
          _('Close'),
        ),
      ]),
    ],
  );
}

export function renderSectionAccordionBody(
  section: Tachyon.OutboundGroup,
  proxySectionCount: number,
): HTMLElement {
  const sectionsWidget = store.get().sectionsWidget;
  const bwData = store.get().bandwidthWidget.data;
  const totData = store.get().trafficTotalWidget.data;
  const secKey = section.sectionName || section.code;
  const defaultTab = isServiceGroup(section) ? 'conditions' : 'nodes';
  const currentTab = sectionAccordionTabs.get(secKey) || defaultTab;
  const currentNodesViewMode = getDashboardNodesViewMode();
  const hasServerNodes =
    !isServiceGroup(section) &&
    Boolean(
      (section.outbounds || []).some((o) => !o.urlTestInfo && !o.priorityInfo),
    );
  const isSubUpdating = Boolean(
    sectionsWidget.subscriptionUpdatingSections[section.sectionName],
  );
  const isLatFetching = Boolean(
    sectionsWidget.latencyFetchingSections[section.sectionName],
  );
  const latProgress =
    sectionsWidget.latencyProgressSections[section.sectionName];

  const headerActions: HTMLElement[] = [
    ...(currentTab === 'nodes' && hasServerNodes
      ? [
          E('div', { class: 'tachyon-nodes-view-switch' }, [
            E(
              'button',
              {
                type: 'button',
                class: `btn cbi-button tachyon-nodes-view-switch__btn ${
                  currentNodesViewMode === 'table' ? 'is-active' : ''
                }`,
                click: (e: MouseEvent) => {
                  e.preventDefault();
                  setDashboardNodesViewMode('table');
                  void renderSectionsWidget(true);
                },
              },
              [renderListIcon(12), E('span', {}, tr('Таблица', 'Table'))],
            ),
            E(
              'button',
              {
                type: 'button',
                class: `btn cbi-button tachyon-nodes-view-switch__btn ${
                  currentNodesViewMode === 'tiles' ? 'is-active' : ''
                }`,
                click: (e: MouseEvent) => {
                  e.preventDefault();
                  setDashboardNodesViewMode('tiles');
                  void renderSectionsWidget(true);
                },
              },
              [renderLayoutGridIcon(12), E('span', {}, tr('Плитки', 'Tiles'))],
            ),
          ]),
        ]
      : []),
    ...(currentTab === 'nodes' && (section.subscriptionSourceCount || 0) > 0
      ? [renderSectionSubscriptionButton(section, isSubUpdating)]
      : []),
    ...(currentTab === 'nodes' && canTestSectionLatency(section)
      ? [renderSectionLatencyButton(section, isLatFetching, latProgress)]
      : []),
    E(
      'button',
      {
        type: 'button',
        class:
          'btn cbi-button tachyon-sec-accordion__action-btn tachyon-sec-accordion__action-btn--sm',
        title: tr('Открыть в модальном окне', 'Open in modal'),
        click: (e: MouseEvent) => {
          e.preventDefault();
          activeSectionModalTab = currentTab;
          openSectionInspectorModal(section.code);
        },
      },
      [renderArrowUpRightIcon(12)],
    ),
    E(
      'button',
      {
        type: 'button',
        class:
          'btn cbi-button tachyon-sec-accordion__action-btn tachyon-sec-accordion__action-btn--sm',
        title: tr('Настроить секцию и правила', 'Configure section & rules'),
        click: (e: MouseEvent) => {
          e.preventDefault();
          const targetSecId = section.sectionName || section.code;
          const openEntity = (globalThis as any).__tachyonOpenEntityModal;
          if (typeof openEntity === 'function' && targetSecId) {
            openEntity('section', targetSecId, 'sections');
            return;
          }
          if (activateAppShellNavKey('section:sections')) {
            return;
          }
          const navSub = document.querySelector<HTMLElement>(
            '.tachyon-sidebar__subitem[data-nav-key="section:sections"]',
          );
          if (navSub) {
            navSub.click();
          } else {
            const topTab = document.querySelector<HTMLElement>(
              '.cbi-tabmenu > li[data-tab="cbi-tachyon-section"] a',
            );
            topTab?.click();
          }
        },
      },
      [renderSettingsIcon(12)],
    ),
  ];

  const tabsBar = E('div', { class: 'tachyon-sec-accordion__header' }, [
    E('div', { class: 'tachyon-sec-accordion__tabs' }, [
      E(
        'button',
        {
          type: 'button',
          class: `btn cbi-button tachyon-sec-accordion__tab-btn ${
            currentTab === 'nodes' ? 'is-active' : ''
          }`,
          click: (e: MouseEvent) => {
            e.preventDefault();
            sectionAccordionTabs.set(secKey, 'nodes');
            void renderSectionsWidget(true);
          },
        },
        [E('span', {}, tr('Узлы и балансировщики', 'Nodes & Balancers'))],
      ),
      E(
        'button',
        {
          type: 'button',
          class: `btn cbi-button tachyon-sec-accordion__tab-btn ${
            currentTab === 'conditions' ? 'is-active' : ''
          }`,
          click: (e: MouseEvent) => {
            e.preventDefault();
            sectionAccordionTabs.set(secKey, 'conditions');
            void renderSectionsWidget(true);
          },
        },
        [E('span', {}, tr('Условия и правила', 'Conditions & Rules'))],
      ),
    ]),
    ...(headerActions.length > 0
      ? [E('div', { class: 'tachyon-sec-accordion__actions' }, headerActions)]
      : []),
  ]);

  const tabBody =
    currentTab === 'nodes'
      ? E('div', { class: 'tachyon-sec-modal__nodes-pane' }, [
          renderSections({
            loading: false,
            failed: false,
            section,
            hideSectionHeader: true,
            showHidden: isDashboardShowHidden(),
            nodesViewMode: currentNodesViewMode,
            onChangeNodesViewMode: (mode) => {
              setDashboardNodesViewMode(mode);
              void renderSectionsWidget(true);
            },
            isCollapsed: false,
            onToggleCollapse: () => {
              toggleRoutingSectionExpanded(section.code);
            },
            collapsedSourceGroups,
            onToggleSourceGroupCollapse: (groupKey: string) => {
              if (collapsedSourceGroups.has(groupKey)) {
                collapsedSourceGroups.delete(groupKey);
              } else {
                collapsedSourceGroups.add(groupKey);
              }
              saveStringSetToStorage(
                COLLAPSED_SOURCE_GROUPS_KEY,
                collapsedSourceGroups,
              );
              void renderSectionsWidget(true);
            },
            activeCountryFilter: activeCountryFilters.get(section.sectionName),
            onFilterCountry: (sectionName: string, countryCode?: string) => {
              if (countryCode) {
                activeCountryFilters.set(sectionName, countryCode);
              } else {
                activeCountryFilters.delete(sectionName);
              }
              void renderSectionsWidget(true);
            },
            activeRegionFilter: activeRegionFilters.get(section.sectionName),
            onFilterRegion: (sectionName: string, regionCode?: string) => {
              if (regionCode && regionCode !== 'all') {
                activeRegionFilters.set(sectionName, regionCode);
              } else {
                activeRegionFilters.delete(sectionName);
              }
              void renderSectionsWidget(true);
            },
            onTestLatency: (tag: string | string[]) => {
              if (Array.isArray(tag)) {
                const serializedTag = serializeSectionLatencyTag(section, tag);
                void handleTestLatency(
                  'proxy_list',
                  section.sectionName,
                  serializedTag,
                  section.latencyTestTimeout,
                );
                return;
              }
              if (section.withTagSelect) {
                void handleTestLatency(
                  'group',
                  section.sectionName,
                  tag,
                  section.latencyTestTimeout,
                );
                return;
              }
              void handleTestLatency(
                'proxy',
                section.sectionName,
                tag,
                section.latencyTestTimeout,
              );
            },
            onChooseOutbound: (sectionName, selector, tag) => {
              void handleChooseOutbound(sectionName, selector, tag);
            },
            onCopyOutbound: (_sec, outbound) => {
              void handleCopyOutbound(outbound);
            },
            onShowUrlTestInfo: (sec, outbound) => {
              handleShowUrlTestInfo(sec, outbound);
            },
            onShowPriorityInfo: (sec, outbound) => {
              handleShowPriorityInfo(sec, outbound);
            },
            onUpdateSubscription: (sec, sourceIndex, sourceId) => {
              void handleUpdateSubscription(sec, sourceIndex, sourceId);
            },
            latencyFetching: isLatFetching,
            latencyProgress: latProgress,
            subscriptionUpdating: isSubUpdating,
            subscriptionUpdatingTargets:
              sectionsWidget.subscriptionUpdatingTargets,
            selectorSwitchingTag:
              sectionsWidget.selectorSwitchingSections[section.sectionName],
            onTestSingleOutbound: (sectionName, outboundCode) => {
              void handleTestSingleOutbound(sectionName, outboundCode);
            },
            testingOutboundCodes: singleTestingOutboundCodes,
            getNodeExitCountry: (nodeCode) =>
              nodeExitCountryController.getEntry(nodeCode),
            onEnsureNodeExitCountries: (nodeCodes) => {
              nodeExitCountryController.ensureNodes(nodeCodes);
            },
            onRefreshNodeExitCountry: (nodeCode) => {
              void nodeExitCountryController.refreshNode(nodeCode);
            },
            activeTempOverride: findActiveTempOverrideForSection(section),
            onSetTempOverride: isTempOverridesSupported()
              ? (secName, selector, tag, displayName) => {
                  openTempOverrideModal(secName, selector, tag, displayName);
                }
              : undefined,
            onClearTempOverride: isTempOverridesSupported()
              ? (secId) => {
                  void handleClearTempOverride(secId);
                }
              : undefined,
            sectionStats: getSectionConnectionStats(
              section.sectionName || 'main',
              proxySectionCount || 1,
              lastRawConnections,
              {
                downloadTotal: totData?.downloadTotal,
                uploadTotal: totData?.uploadTotal,
                downSpeed: bwData?.down,
                upSpeed: bwData?.up,
              },
              connectionRates,
              section,
            ),
          }),
        ])
      : E('div', { class: 'tachyon-sec-modal__conditions-pane' }, [
          renderSectionConditionsAndBalancersView(section, {
            onShowUrlTestInfo: (sec, outbound) => {
              handleShowUrlTestInfo(sec, outbound);
            },
            onShowPriorityInfo: (sec, outbound) => {
              handleShowPriorityInfo(sec, outbound);
            },
            onChooseOutbound: (sectionName, selector, tag) => {
              void handleChooseOutbound(sectionName, selector, tag);
            },
          }),
        ]);

  return E('div', { class: 'tachyon-sec-accordion__inner' }, [
    tabsBar,
    tabBody,
  ]);
}

function openSectionInspectorModal(sectionCode: string) {
  const allSections = getSectionsWithCustomLatencies();
  const section =
    allSections.find((s) => s.code === sectionCode) || allSections[0];
  if (!section) return;
  selectedDashboardSectionCode = section.code;
  const totalSectionCount = Math.max(1, allSections.length);

  const titleText = `${tr('Секция', 'Section')}: ${
    section.displayName || section.sectionName || section.code
  }`;
  const content = renderSectionInspectorModalContent(
    section,
    allSections,
    totalSectionCount,
  );
  ui.showModal(titleText, [content]);
}

let movingPolicySections = false;

async function handleMovePolicySectionsAbove(
  moves: PolicySectionMove[],
): Promise<void> {
  if (movingPolicySections || moves.length === 0) {
    return;
  }

  movingPolicySections = true;
  void renderSectionsWidget(true);
  try {
    await confirmAndApplyPolicySectionPriorityMoves(moves, {
      onSuccess: async () => {
        await fetchDashboardSections({ force: true });
      },
    });
  } finally {
    movingPolicySections = false;
    void renderSectionsWidget(true);
  }
}

async function renderSectionsWidget(forceImmediate = false) {
  logger.debug('[DASHBOARD]', 'renderSectionsWidget');
  const sectionsWidget = store.get().sectionsWidget;
  const container = document.getElementById('dashboard-sections-grid');

  if (!container) {
    return;
  }

  if (!forceImmediate && isUserActivelyScrolling()) {
    scheduleSectionsWidgetRender();
    return;
  }

  const sectionsWithCustomLatencies = getSectionsWithCustomLatencies();

  if (sectionsWidget.loading || sectionsWidget.failed) {
    const renderedWidget = renderSections({
      loading: sectionsWidget.loading,
      failed: sectionsWidget.failed,
      section: {
        code: '',
        sectionName: '',
        displayName: '',
        outbounds: [],
        withTagSelect: false,
      },
      isCollapsed: false,
      onToggleCollapse: () => {},
      onTestLatency: () => {},
      onChooseOutbound: () => {},
      onCopyOutbound: () => {},
      onShowUrlTestInfo: () => {},
      onShowPriorityInfo: () => {},
      onUpdateSubscription: () => {},
      latencyFetching: false,
      latencyProgress: undefined,
      subscriptionUpdating: false,
      selectorSwitchingTag: undefined,
    });

    return preserveScrollForPage(() => {
      container.replaceChildren(renderedWidget);
    }, container);
  }

  const totalSectionCount = Math.max(1, sectionsWithCustomLatencies.length);
  const bwData = store.get().bandwidthWidget.data;
  const totData = store.get().trafficTotalWidget.data;

  const existingModal = document.getElementById(
    'tachyon-section-inspector-modal',
  );
  if (!existingModal && selectedDashboardSectionCode) {
    // Keep selection only while a modal is active
    const anyModalOpen = document.body.classList.contains(
      'modal-overlay-active',
    );
    if (!anyModalOpen) {
      selectedDashboardSectionCode = '';
    }
  }

  const dashboardBlocks = renderDashboardSectionsAndNodes({
    sections: sectionsWithCustomLatencies,
    selectedSectionCode: selectedDashboardSectionCode,
    expandedSections: expandedRoutingSections,
    showHidden: isDashboardShowHidden(),
    onToggleShowHidden: toggleDashboardShowHidden,
    onToggleExpandSection: (sectionCode: string) => {
      toggleRoutingSectionExpanded(sectionCode);
    },
    onOpenSectionModal: (sectionCode: string) => {
      selectedDashboardSectionCode = sectionCode;
      openSectionInspectorModal(sectionCode);
      void renderSectionsWidget();
    },
    renderSectionAccordionContent: (sec) =>
      renderSectionAccordionBody(sec, totalSectionCount),
    onSelectSection: (sectionCode: string) => {
      toggleRoutingSectionExpanded(sectionCode);
    },
    getSectionStats: (sec) =>
      getSectionConnectionStats(
        sec.sectionName || 'main',
        totalSectionCount,
        lastRawConnections,
        {
          downloadTotal: totData?.downloadTotal,
          uploadTotal: totData?.uploadTotal,
          downSpeed: bwData?.down,
          upSpeed: bwData?.up,
        },
        connectionRates,
        sec,
      ),
    isTestingAllSections,
    onTestAllSections: () => {
      void handleTestAllSections();
    },
    latencyFetchingSections: sectionsWidget.latencyFetchingSections,
    latencyProgressSections: sectionsWidget.latencyProgressSections,
    subscriptionUpdatingSections: sectionsWidget.subscriptionUpdatingSections,
    selectorSwitchingSections: sectionsWidget.selectorSwitchingSections,
    testingOutboundCodes: singleTestingOutboundCodes,
    activeCountryFilters,
    onFilterCountry: (sectionName: string, countryCode?: string) => {
      if (countryCode) {
        activeCountryFilters.set(sectionName, countryCode);
      } else {
        activeCountryFilters.delete(sectionName);
      }
      void renderSectionsWidget();
    },
    onTestSectionLatency: (section) => {
      triggerSectionLatencyTest(section);
    },
    onTestSingleOutbound: (sectionName, outboundCode) => {
      void handleTestSingleOutbound(sectionName, outboundCode);
    },
    onChooseOutbound: (sectionName, selector, tag) => {
      void handleChooseOutbound(sectionName, selector, tag);
    },
    onCopyOutbound: (_section, outbound) => {
      handleCopyOutbound(outbound);
    },
    onShowUrlTestInfo: (section, outbound) => {
      handleShowUrlTestInfo(section, outbound);
    },
    onShowPriorityInfo: (section, outbound) => {
      handleShowPriorityInfo(section, outbound);
    },
    onUpdateSubscription: (section, sourceIndex, sourceId) => {
      void handleUpdateSubscription(section, sourceIndex, sourceId);
    },
    onSectionTypesChanged: () => {
      void renderSectionsWidget();
    },
    onMovePolicySectionsAbove: handleMovePolicySectionsAbove,
    isMovingPolicySections: movingPolicySections,
    tempOverrides: isTempOverridesSupported() ? activeTempOverrides : [],
    onClearTempOverride: isTempOverridesSupported()
      ? (secId) => {
          void handleClearTempOverride(secId);
        }
      : undefined,
  });

  if (existingModal && selectedDashboardSectionCode) {
    const activeSec = sectionsWithCustomLatencies.find(
      (s) => s.code === selectedDashboardSectionCode,
    );
    if (activeSec) {
      const updatedModalContent = renderSectionInspectorModalContent(
        activeSec,
        sectionsWithCustomLatencies,
        totalSectionCount,
      );
      preserveScrollForPage(() => {
        existingModal.replaceWith(updatedModalContent);
      }, existingModal);
    }
  }

  const globalConfigErrorsBanner = renderGlobalConfigErrorsBanner(
    sectionsWithCustomLatencies,
  );

  const cachedStatus = sectionsWidget.runtimeCached
    ? E(
        'div',
        { role: 'status', style: 'grid-column: 1 / -1;' },
        tr(
          'Показан сохранённый снимок узлов. Текущее состояние может отличаться.',
          'Showing a cached proxy snapshot. The current state may differ.',
        ),
      )
    : null;
  return preserveScrollForPage(() => {
    container.replaceChildren(
      ...(cachedStatus ? [cachedStatus] : []),
      ...(globalConfigErrorsBanner ? [globalConfigErrorsBanner] : []),
      ...dashboardBlocks,
    );
  }, container);
}

function renderStoreWidget(
  containerId: string,
  storeKey:
    | 'bandwidthWidget'
    | 'trafficTotalWidget'
    | 'systemInfoWidget'
    | 'servicesInfoWidget'
    | 'tailscaleWidget',
  title: string,
  getItems: (data: any) => Array<{
    key?: string | HTMLElement;
    value: string | HTMLElement | (string | HTMLElement)[];
    attributes?: {
      class?: string;
      title?: string;
      [key: string]: string | undefined;
    };
  }>,
  debugName: string,
) {
  logger.debug('[DASHBOARD]', debugName);
  const widgetState = store.get()[storeKey];
  const container = document.getElementById(containerId);
  if (!container) return;

  if (widgetState.loading || widgetState.failed) {
    const renderedWidget = renderWidget({
      loading: widgetState.loading,
      failed: widgetState.failed,
      title: '',
      items: [],
    });
    return container.replaceChildren(renderedWidget);
  }

  const renderedWidget = renderWidget({
    loading: widgetState.loading,
    failed: widgetState.failed,
    title: title,
    items: getItems(widgetState.data),
  });
  container.replaceChildren(renderedWidget);
}

let fetchConnectionsInFlight = false;

async function fetchConnections() {
  if (fetchConnectionsInFlight) {
    return;
  }
  const isLiteMode = Boolean(store.get().servicesInfoWidget.data?.liteMode);
  const hasEnabledInbounds = getConfiguredServerInbounds().some(
    (s) => s.enabled,
  );
  const shouldFetchHostnames =
    cachedHostnames.size === 0 ||
    expandedSections.has('active_clients') ||
    hasEnabledInbounds;
  const hasActiveWsTransport =
    canUseDirectClashApi() ||
    (typeof WebSocket !== 'undefined' &&
      Boolean(
        typeof getCorePanelWsUrl === 'function'
          ? getCorePanelWsUrl('connections')
          : '',
      ));
  const needsFallbackPolling =
    directSocketsFailed || !hasActiveWsTransport || isLiteMode;
  if (!needsFallbackPolling && !shouldFetchHostnames) {
    return;
  }
  fetchConnectionsInFlight = true;
  const pollStartedAt = Date.now();
  lastConnectionsPollAt = pollStartedAt;
  try {
    if (!needsFallbackPolling && lastRawConnections.length > 0) {
      const hostnames = await fetchHostnames();
      if (hostnames === cachedHostnames && currentConnections.length > 0) {
        // Same hostnames and the socket already keeps currentConnections in
        // step with lastRawConnections: there is nothing to re-aggregate.
        return;
      }
      if (hostnames.size > 0) {
        cachedHostnames = hostnames;
      }
      currentConnections = aggregateClientConnections(
        lastRawConnections,
        cachedHostnames,
      );
      void renderSystemInfoWidget();
      renderConnectionsWidget();
      renderInboundServersDashboardWidget({
        rawConnections: lastRawConnections,
        hostnames: cachedHostnames,
      });
      return;
    }

    const [res, hostnames] = await Promise.all([
      TachyonShellMethods.getClashApiConnections(),
      shouldFetchHostnames
        ? fetchHostnames()
        : Promise.resolve(cachedHostnames),
    ]);
    if (shouldFetchHostnames && hostnames.size > 0) {
      cachedHostnames = hostnames;
    }
    if (res.success && res.data && typeof res.data === 'object') {
      const payload = res.data as any;

      if (Array.isArray(payload.connections)) {
        updateRawConnections(payload.connections);
        currentConnections = aggregateClientConnections(
          payload.connections,
          cachedHostnames,
        );
        currentTopDomains = aggregateTopDomains(payload.connections);
      }
      renderInboundServersDashboardWidget({
        rawConnections: lastRawConnections,
        hostnames: cachedHostnames,
      });

      if (needsFallbackPolling) {
        const downloadTotal = Number(payload.downloadTotal) || 0;
        const uploadTotal = Number(payload.uploadTotal) || 0;
        const memory = Number(payload.memory) || 0;
        const connCount = Array.isArray(payload.connections)
          ? payload.connections.length
          : 0;

        const now = Date.now();
        const { rates, nextState } = computeTrafficRates(
          uploadTotal,
          downloadTotal,
          now,
          trafficRatesState,
        );
        trafficRatesState = nextState;

        store.set({
          bandwidthWidget: {
            loading: false,
            failed: false,
            data: rates,
          },
          trafficTotalWidget: {
            loading: false,
            failed: false,
            data: { downloadTotal, uploadTotal },
          },
          systemInfoWidget: {
            loading: false,
            failed: false,
            data: { connections: connCount, memory },
          },
        });
      } else if (shouldFetchHostnames) {
        void renderSystemInfoWidget();
      }
    }
  } catch (_e) {
    // Ignore connections fetch errors
  } finally {
    lastConnectionsPollMs = Date.now() - pollStartedAt;
    fetchConnectionsInFlight = false;
  }
  scheduleConnectionsWidgetRender();
}

let connectionsRenderFrame: number | null = null;
let connectionsWidgetHovered = false;
let connectionsHoverDeferredTimer: ReturnType<typeof setTimeout> | null = null;

function isConnectionsHoverActive(container: HTMLElement): boolean {
  if (connectionsWidgetHovered) {
    try {
      const el = container.querySelector(
        '.tachyon-client-row:hover, .tachyon_proto-popover-trigger:hover, .tachyon_proto-popover:hover, .tachyon-clients-container:hover',
      );
      if (el) return true;
    } catch {
      return true;
    }
  }
  try {
    return Boolean(
      container.querySelector(
        '.tachyon-client-row:hover, .tachyon_proto-popover-trigger:hover, .tachyon_proto-popover:hover, .tachyon-clients-container:hover',
      ),
    );
  } catch {
    return false;
  }
}

function attachConnectionsWidgetHoverListeners(container: HTMLElement) {
  if (container.dataset.tachyonHoverBound === '1') return;
  container.dataset.tachyonHoverBound = '1';
  container.addEventListener('mouseenter', () => {
    connectionsWidgetHovered = true;
  });
  container.addEventListener('mouseleave', () => {
    connectionsWidgetHovered = false;
    if (connectionsHoverDeferredTimer !== null) {
      clearTimeout(connectionsHoverDeferredTimer);
      connectionsHoverDeferredTimer = null;
    }
    scheduleConnectionsWidgetRender();
  });
}

let connectionsRenderTimer: ReturnType<typeof setTimeout> | null = null;
function scheduleConnectionsWidgetRender() {
  if (connectionsRenderFrame !== null || connectionsRenderTimer !== null)
    return;
  const run = () => {
    connectionsRenderFrame = null;
    connectionsRenderTimer = null;
    renderConnectionsWidget();
  };
  if (
    isUserActivelyScrolling() ||
    typeof requestAnimationFrame === 'undefined'
  ) {
    connectionsRenderTimer = setTimeout(
      run,
      isUserActivelyScrolling() ? 250 : 16,
    );
    return;
  }
  connectionsRenderFrame = requestAnimationFrame(run);
}

function renderConnectionsWidget() {
  const container = document.getElementById('dashboard-connections-grid');
  if (!container) return;

  attachConnectionsWidgetHoverListeners(container);

  if (isUserActivelyScrolling()) {
    scheduleConnectionsWidgetRender();
    return;
  }

  const clientsViewMode = getWidgetViewMode('active_clients') || 'collapsible';
  const isCollapsed =
    clientsViewMode === 'expanded' || clientsViewMode === 'domains_focus'
      ? false
      : !expandedSections.has('active_clients');

  // Fast-path in-place DOM update without replacing children
  if (
    patchConnections(
      container,
      currentConnections,
      isCollapsed,
      currentTopDomains,
      clientsViewMode,
    )
  ) {
    return;
  }

  const clientsContainer = container.querySelector(
    '.tachyon-clients-container',
  );
  const wasCollapsed = !clientsContainer;
  const isCollapseToggled = isCollapsed !== wasCollapsed;

  // If order changed or clients connected/disconnected while user is hovering over
  // rows or popovers, do not recreate DOM underneath their cursor.
  // Patch existing row values in-place and defer full re-render until hover ends.
  if (!isCollapseToggled && isConnectionsHoverActive(container)) {
    patchExistingClientRowsByIp(container, currentConnections);

    if (connectionsHoverDeferredTimer === null) {
      connectionsHoverDeferredTimer = setTimeout(() => {
        connectionsHoverDeferredTimer = null;
        scheduleConnectionsWidgetRender();
      }, 1000);
    }
    return;
  }

  if (connectionsHoverDeferredTimer !== null) {
    clearTimeout(connectionsHoverDeferredTimer);
    connectionsHoverDeferredTimer = null;
  }

  preserveScrollForPage(() => {
    container.replaceChildren(
      renderConnections(
        currentConnections,
        isCollapsed,
        () => toggleSectionExpanded('active_clients'),
        currentTopDomains,
        clientsViewMode,
      ),
    );
  }, container);
}

const GENERIC_OUTBOUND_TAGS = new Set([
  'direct',
  'direct-out',
  'block',
  'block-out',
  'bypass',
  'bypass-out',
  'reject',
  'dns-out',
]);

function collectSectionOwnedTags(
  section?: Tachyon.OutboundGroup,
  sectionName?: string,
): Set<string> {
  const tags = new Set<string>();
  const pushTag = (raw?: string) => {
    const normalized = String(raw || '')
      .trim()
      .toLowerCase();
    if (normalized && !GENERIC_OUTBOUND_TAGS.has(normalized)) {
      tags.add(normalized);
    }
  };
  const sid = String(section?.sectionName || sectionName || '').trim();
  let hasExplicitDesyncTag = false;
  let isDesyncSection =
    String((section as any)?.connectionType || '').toLowerCase() === 'desync';

  if (section) {
    pushTag(section.code);
    for (const ob of section.outbounds || []) {
      if (!ob) continue;
      if (String(ob.type || '').toLowerCase() === 'desync') {
        isDesyncSection = true;
      }
      if (
        String(ob.code || '')
          .toLowerCase()
          .startsWith('desync-')
      ) {
        hasExplicitDesyncTag = true;
      }
      pushTag(ob.code);
      for (const child of ob.urlTestInfo?.outbounds || []) {
        pushTag(child?.code);
      }
      for (const child of ob.priorityInfo?.outbounds || []) {
        pushTag(child?.code);
      }
    }
  }

  const uciSec =
    sid && typeof uci !== 'undefined' && typeof uci.get === 'function'
      ? uci.get(TACHYON_UCI_PACKAGE, sid)
      : null;
  if (uciSec) {
    const action = String(uciSec.action || '').toLowerCase();
    const connType = String(uciSec.connection_type || '').toLowerCase();
    if (
      action === 'desync' ||
      action === 'zapret' ||
      action === 'zapret2' ||
      connType === 'desync' ||
      connType === 'zapret' ||
      connType === 'zapret2'
    ) {
      isDesyncSection = true;
    }
  }

  const sourceRefsRaw =
    (section as any)?.outbound_source_refs ?? uciSec?.outbound_source_refs;
  const sourceRefs = Array.isArray(sourceRefsRaw)
    ? sourceRefsRaw.map((v: unknown) => String(v || '').trim()).filter(Boolean)
    : typeof sourceRefsRaw === 'string'
      ? sourceRefsRaw.split(/\s+/).filter(Boolean)
      : [];
  for (const srcId of sourceRefs) {
    const srcSec =
      typeof uci !== 'undefined' && typeof uci.get === 'function'
        ? uci.get(TACHYON_UCI_PACKAGE, srcId)
        : null;
    const stype = String(srcSec?.source_type || '').toLowerCase();
    if (stype === 'desync' || stype === 'zapret' || stype === 'zapret2') {
      isDesyncSection = true;
      hasExplicitDesyncTag = true;
      pushTag(`desync-${srcId}`);
    }
  }

  if (isDesyncSection && !hasExplicitDesyncTag) {
    pushTag('adaptive-desync-default');
  }
  return tags;
}

export function getSectionConnectionStats(
  sectionName: string,
  totalProxySections: number,
  rawConns: ConnectionTrafficSample[],
  totals: {
    downloadTotal?: number;
    uploadTotal?: number;
    downSpeed?: number;
    upSpeed?: number;
  },
  rates: ReadonlyMap<string, TrafficSample> = new Map(),
  section?: Tachyon.OutboundGroup,
) {
  const target = (sectionName || '').toLowerCase();
  const outbound = `${target}-out`;
  const selectorTag = `sel-${target}`;
  const balancerPrefix = `bal-${target}-`;
  const desyncSecTag = `desync-sec-${target}`;
  const tailscaleSecTag = `tailscale-sec-${target}`;
  const urltestPrefix = `${target}-urltest-`;
  const priorityPrefix = `${target}-priority-`;
  const outboundRule = `route(${outbound})`;
  const targetRule = `route(${target})`;
  const selectorRule = `route(${selectorTag})`;
  const desyncSecRule = `route(${desyncSecTag})`;
  const tailscaleSecRule = `route(${tailscaleSecTag})`;
  const ruleSetPrefix = `rule_set=${target}-`;
  const bracketPrefix = `[${target}-`;
  const spacePrefix = ` ${target}-`;
  const sectionOwnedTags = collectSectionOwnedTags(section, sectionName);

  const isOtherSectionGroupTag = (chain: string): boolean =>
    (chain.startsWith('sel-') && chain !== selectorTag) ||
    (chain.startsWith('bal-') && !chain.startsWith(balancerPrefix)) ||
    (chain.startsWith('desync-sec-') && chain !== desyncSecTag) ||
    (chain.startsWith('tailscale-sec-') && chain !== tailscaleSecTag) ||
    (chain.includes('-urltest-') && !chain.startsWith(urltestPrefix)) ||
    (chain.includes('-priority-') && !chain.startsWith(priorityPrefix));

  const matchesTarget = (c: ConnectionTrafficSample): boolean => {
    const rawChains = Array.isArray(c.chains)
      ? c.chains
      : Array.isArray((c as any).metadata?.chains)
        ? (c as any).metadata.chains
        : [];
    let matchedDirectSection = false;
    let matchedOwnedLeaf = false;
    let ownedByOtherSectionGroup = false;
    rawChains.forEach((rawTag: unknown) => {
      const chain = String(rawTag).toLowerCase();
      if (
        chain === target ||
        chain === outbound ||
        chain === selectorTag ||
        chain === desyncSecTag ||
        chain === tailscaleSecTag ||
        chain.startsWith(balancerPrefix) ||
        chain.startsWith(urltestPrefix) ||
        chain.startsWith(priorityPrefix)
      ) {
        matchedDirectSection = true;
      } else if (isOtherSectionGroupTag(chain)) {
        ownedByOtherSectionGroup = true;
      }
      if (sectionOwnedTags.has(chain)) {
        matchedOwnedLeaf = true;
      }
    });
    if (matchedDirectSection) return true;
    if (matchedOwnedLeaf && !ownedByOtherSectionGroup) return true;

    const ruleStr = String(
      (c as any).rule || (c as any).rulePayload || '',
    ).toLowerCase();
    if (
      ruleStr &&
      (ruleStr.includes(outboundRule) ||
        ruleStr.includes(targetRule) ||
        ruleStr.includes(selectorRule) ||
        ruleStr.includes(desyncSecRule) ||
        ruleStr.includes(tailscaleSecRule) ||
        ruleStr.includes(ruleSetPrefix) ||
        ruleStr.includes(bracketPrefix) ||
        ruleStr.includes(spacePrefix))
    ) {
      return true;
    }
    if (ruleStr && !ownedByOtherSectionGroup && sectionOwnedTags.size > 0) {
      for (const ownedTag of sectionOwnedTags) {
        if (ruleStr.includes(`route(${ownedTag})`)) {
          return true;
        }
      }
    }
    return false;
  };

  if (
    totalProxySections <= 1 &&
    (rawConns.length === 0 || rawConns.every(matchesTarget))
  ) {
    return {
      conns: rawConns.length,
      upload: totals.uploadTotal || 0,
      download: totals.downloadTotal || 0,
      downSpeed: totals.downSpeed || 0,
      upSpeed: totals.upSpeed || 0,
    };
  }

  let conns = 0;
  let upload = 0;
  let download = 0;
  let downSpeed = 0;
  let upSpeed = 0;

  for (const c of rawConns) {
    if (matchesTarget(c)) {
      conns++;
      upload += Number(c.upload) || 0;
      download += Number(c.download) || 0;
      const rate = c.id ? rates.get(c.id) : undefined;
      downSpeed += rate?.down || 0;
      upSpeed += rate?.up || 0;
    }
  }

  return {
    conns,
    upload,
    download,
    downSpeed,
    upSpeed,
  };
}

const kpiClientsHistory: number[] = [];
const kpiSectionsHistory: number[] = [];
const kpiTrafficHistory: number[] = [];
const kpiLatencyHistory: number[] = [];
const trafficChartHistory: Array<{ ts: number; down: number; up: number }> = [];

function pushBoundedSample(arr: number[], value: number, maxLen = 28) {
  arr.push(Number.isFinite(value) && value >= 0 ? value : 0);
  if (arr.length > maxLen) {
    arr.shift();
  }
}

export async function renderSectionDashboardWidgets() {
  const container = document.getElementById('dashboard-widgets-sections-list');
  const kpiContainer = document.getElementById('dashboard-kpi-row');
  const chartContainer = document.getElementById(
    'dashboard-traffic-chart-card',
  );
  if (!container && !kpiContainer && !chartContainer) return;

  const sectionsWidget = store.get().sectionsWidget;
  const sectionsWithCustomLatencies = getSectionsWithCustomLatencies();

  const activeRoutes = getAllActiveRoutes(sectionsWithCustomLatencies);
  const isCheckingLatency =
    Object.keys(sectionsWidget.latencyFetchingSections || {}).length > 0 ||
    Object.keys(singleTestingOutboundCodes).length > 0;

  const bandwidth = store.get().bandwidthWidget.data;
  const total = store.get().trafficTotalWidget.data;
  const loading = sectionsWidget.loading;
  const failed = sectionsWidget.failed;

  const downSpeed = Number(bandwidth?.down) || 0;
  const upSpeed = Number(bandwidth?.up) || 0;
  const downloadTotal = Number(total?.downloadTotal) || 0;
  const uploadTotal = Number(total?.uploadTotal) || 0;
  const validLatencies = activeRoutes
    .map((r) => r.latency)
    .filter((lat) => typeof lat === 'number' && lat > 0);
  const avgLatencyMs =
    validLatencies.length > 0
      ? Math.round(
          validLatencies.reduce((acc, v) => acc + v, 0) / validLatencies.length,
        )
      : 0;

  pushBoundedSample(kpiClientsHistory, currentConnections.length, 20);
  pushBoundedSample(kpiSectionsHistory, activeRoutes.length, 20);
  pushBoundedSample(kpiTrafficHistory, downSpeed + upSpeed, 20);
  if (avgLatencyMs > 0) {
    pushBoundedSample(kpiLatencyHistory, avgLatencyMs, 20);
  }
  trafficChartHistory.push({ ts: Date.now(), down: downSpeed, up: upSpeed });
  if (trafficChartHistory.length > 30) {
    trafficChartHistory.shift();
  }

  if (kpiContainer) {
    const isLiteMode = Boolean(store.get().servicesInfoWidget.data?.liteMode);
    const diagSysInfo = store.get().diagnosticsSystemInfo;
    const activeProxyMode =
      diagSysInfo?.inbound_mode || diagSysInfo?.proxy_mode || 'tproxy';
    const kpiMetrics = {
      activeClients: currentConnections.length,
      activeConnections:
        store.get().systemInfoWidget.data?.connections ||
        lastRawConnections.length ||
        0,
      activeSections: activeRoutes.length,
      downloadTotal,
      uploadTotal,
      downSpeed,
      upSpeed,
      avgLatencyMs,
      isLiteMode,
      proxyMode: activeProxyMode,
      clientsHistory: kpiClientsHistory,
      sectionsHistory: kpiSectionsHistory,
      trafficHistory: kpiTrafficHistory,
      latencyHistory: kpiLatencyHistory,
    };
    if (!patchKpiRow(kpiContainer, kpiMetrics)) {
      preserveScrollForPage(() => {
        kpiContainer.replaceChildren(...renderKpiRow(kpiMetrics));
      }, kpiContainer);
    }
  }

  if (chartContainer) {
    if (
      !patchTrafficChartCard(
        chartContainer,
        trafficChartHistory,
        downSpeed,
        upSpeed,
      )
    ) {
      preserveScrollForPage(() => {
        chartContainer.replaceChildren(
          renderTrafficChartCard(trafficChartHistory, downSpeed, upSpeed),
        );
      }, chartContainer);
    }
  }

  // Patch compact section row metrics in-place inside #dashboard-sections-grid
  const sectionsGridEl = document.getElementById('dashboard-sections-grid');
  if (sectionsGridEl) {
    const totalSectionCount = Math.max(
      1,
      sectionsWithCustomLatencies.length,
      activeRoutes.length,
    );
    const rowMetricsNodes = Array.from(
      sectionsGridEl.querySelectorAll<HTMLElement>(
        '[data-section-row-metrics]',
      ),
    );
    for (const rowNode of rowMetricsNodes) {
      const secName =
        rowNode.getAttribute('data-section-row-metrics') || 'main';
      const matchedSec = sectionsWithCustomLatencies.find(
        (s) => s.sectionName === secName || s.code === secName,
      );
      const stats = getSectionConnectionStats(
        secName,
        totalSectionCount,
        lastRawConnections,
        {
          downloadTotal,
          uploadTotal,
          downSpeed,
          upSpeed,
        },
        connectionRates,
        matchedSec,
      );
      const totalEl = rowNode.querySelector<HTMLElement>(
        '[data-row-metric="session-total"]',
      );
      if (totalEl) {
        const nextTotal = prettyBytes(
          (stats.download || 0) + (stats.upload || 0),
        );
        if (totalEl.textContent !== nextTotal) totalEl.textContent = nextTotal;
        const trafficParent = totalEl.parentElement;
        if (trafficParent?.hasAttribute('title')) {
          const nextTitle = `↓ ${prettyBytes(stats.download || 0)} • ↑ ${prettyBytes(stats.upload || 0)}`;
          if (trafficParent.getAttribute('title') !== nextTitle) {
            trafficParent.setAttribute('title', nextTitle);
          }
        }
      }
      const downEl = rowNode.querySelector<HTMLElement>(
        '[data-row-metric="session-down"]',
      );
      if (downEl) {
        const nextDown = `↓ ${prettyBytes(stats.download || 0)}`;
        if (downEl.textContent !== nextDown) downEl.textContent = nextDown;
      }
      const upEl = rowNode.querySelector<HTMLElement>(
        '[data-row-metric="session-up"]',
      );
      if (upEl) {
        const nextUp = `↑ ${prettyBytes(stats.upload || 0)}`;
        if (upEl.textContent !== nextUp) upEl.textContent = nextUp;
      }
      const connsEl = rowNode.querySelector<HTMLElement>(
        '[data-row-metric="conns"]',
      );
      if (connsEl) {
        const nextConns = String(stats.conns);
        if (connsEl.textContent !== nextConns) connsEl.textContent = nextConns;
      }
    }
  }

  if (!container) return;

  const routesToRender: ActiveRouteInfo[] =
    activeRoutes.length > 0
      ? activeRoutes
      : [
          {
            sectionName: 'main',
            sectionDisplayName: 'Main',
            name: tr('Ожидание / Напрямую', 'Standby / Direct'),
            selector: '—',
            latency: -1,
            type: 'Proxy',
          },
        ];

  const totalProxySections = routesToRender.length;

  // Check if we can update existing cards in-place without touching DOM tree
  const existingCards = Array.from(
    container.querySelectorAll<HTMLElement>('[data-section-card]'),
  );
  const existingNames = existingCards.map((c) =>
    c.getAttribute('data-section-card'),
  );
  const newNames = routesToRender.map((r) => r.sectionName || 'main');

  const canUpdateInPlace =
    existingCards.length > 0 &&
    existingCards.length === routesToRender.length &&
    existingNames.every((name, i) => name === newNames[i]) &&
    !loading &&
    !failed;

  if (canUpdateInPlace) {
    routesToRender.forEach((route, idx) => {
      const card = existingCards[idx];
      const sectionName = route.sectionName || 'main';
      const matchedSec = sectionsWithCustomLatencies.find(
        (s) => s.sectionName === sectionName || s.code === sectionName,
      );
      const stats = getSectionConnectionStats(
        sectionName,
        totalProxySections,
        lastRawConnections,
        {
          downloadTotal: total.downloadTotal,
          uploadTotal: total.uploadTotal,
          downSpeed: bandwidth.down,
          upSpeed: bandwidth.up,
        },
        connectionRates,
        matchedSec,
      );

      const downPill = card.querySelector<HTMLElement>(
        '[data-metric="down-speed"]',
      );
      if (downPill) {
        const nextText = `↓ ${prettyBytes(stats.downSpeed)}/s`;
        if (downPill.textContent !== nextText) downPill.textContent = nextText;
      }

      const upPill = card.querySelector<HTMLElement>(
        '[data-metric="up-speed"]',
      );
      if (upPill) {
        const nextText = `↑ ${prettyBytes(stats.upSpeed)}/s`;
        if (upPill.textContent !== nextText) upPill.textContent = nextText;
      }

      const sDownPill = card.querySelector<HTMLElement>(
        '[data-metric="session-down"]',
      );
      const sUpPill = card.querySelector<HTMLElement>(
        '[data-metric="session-up"]',
      );
      if (sDownPill && sUpPill) {
        const nextDown = `↓ ${prettyBytes(stats.download || 0)}`;
        const nextUp = `↑ ${prettyBytes(stats.upload || 0)}`;
        if (sDownPill.textContent !== nextDown)
          sDownPill.textContent = nextDown;
        if (sUpPill.textContent !== nextUp) sUpPill.textContent = nextUp;
      } else {
        const sTraffic = card.querySelector<HTMLElement>(
          '[data-metric="session-traffic"]',
        );
        if (sTraffic) {
          const nextText = `▼ ${prettyBytes(stats.download || 0)} • ▲ ${prettyBytes(stats.upload || 0)}`;
          if (sTraffic.textContent !== nextText)
            sTraffic.textContent = nextText;
        }
      }

      const connsPill = card.querySelector<HTMLElement>(
        '[data-metric="conns"]',
      );
      if (connsPill) {
        const nextText = String(stats.conns);
        if (connsPill.textContent !== nextText)
          connsPill.textContent = nextText;
      }

      const latencyPill = card.querySelector<HTMLElement>(
        '[data-metric="latency"]',
      );
      if (latencyPill) {
        const hasPillClass = latencyPill.className.includes(
          'tachyon-latency-pill',
        );
        if (hasPillClass) {
          const latencyClass =
            route.latency > 0
              ? route.latency <= 150
                ? 'tachyon-latency-pill tachyon-latency-pill--fast'
                : route.latency <= 300
                  ? 'tachyon-latency-pill tachyon-latency-pill--medium'
                  : 'tachyon-latency-pill tachyon-latency-pill--slow'
              : 'tachyon-latency-pill tachyon-latency-pill--neutral';
          if (latencyPill.className !== latencyClass)
            latencyPill.className = latencyClass;
        } else {
          const latencyClass = route.latency > 0 ? 'tachyon-stat--down' : '';
          if (latencyPill.className !== latencyClass)
            latencyPill.className = latencyClass;
        }
        const latencyText =
          route.latency > 0
            ? `${route.latency}ms`
            : isCheckingLatency
              ? tr('Проверка...', 'Checking...')
              : '—';
        if (latencyPill.textContent !== latencyText)
          latencyPill.textContent = latencyText;
      }

      const serverEl = card.querySelector<HTMLElement>(
        '[data-metric="server"]',
      );
      if (serverEl) {
        if (serverEl.getAttribute('data-server-name') !== route.name) {
          serverEl.setAttribute('data-server-name', route.name);
          const flagNodes = renderFlagEmojis(
            ensureOutboundDisplayFlag({ displayName: route.name }),
          );
          serverEl.replaceChildren(
            ...(Array.isArray(flagNodes) ? flagNodes : [flagNodes]),
          );
        }
      }

      const selectorEl = card.querySelector<HTMLElement>(
        '[data-metric="selector"]',
      );
      if (selectorEl && selectorEl.textContent !== route.selector) {
        selectorEl.textContent = route.selector;
      }

      const protoEl = card.querySelector<HTMLElement>(
        '[data-metric="protocol"]',
      );
      if (protoEl) {
        const protoText = route.type || '—';
        if (protoEl.textContent !== protoText) protoEl.textContent = protoText;
      }
    });
    return;
  }

  // If full DOM re-creation is required, defer while user is actively scrolling
  if (isUserActivelyScrolling()) {
    scheduleSectionDashboardWidgetsRender();
    return;
  }

  const widgets = routesToRender.map((route) => {
    const sectionName = route.sectionName || 'main';
    const sectionDisplayName = route.sectionDisplayName || sectionName;
    const matchedSec = sectionsWithCustomLatencies.find(
      (s) => s.sectionName === sectionName || s.code === sectionName,
    );
    const stats = getSectionConnectionStats(
      sectionName,
      totalProxySections,
      lastRawConnections,
      {
        downloadTotal: total.downloadTotal,
        uploadTotal: total.uploadTotal,
        downSpeed: bandwidth.down,
        upSpeed: bandwidth.up,
      },
      connectionRates,
      matchedSec,
    );

    const latencyClass =
      route.latency > 0
        ? route.latency <= 150
          ? 'tachyon-latency-pill tachyon-latency-pill--fast'
          : route.latency <= 300
            ? 'tachyon-latency-pill tachyon-latency-pill--medium'
            : 'tachyon-latency-pill tachyon-latency-pill--slow'
        : 'tachyon-latency-pill tachyon-latency-pill--neutral';

    const latencyValue =
      route.latency > 0
        ? E('span', { class: latencyClass }, `${route.latency}ms`)
        : isCheckingLatency
          ? E('span', { class: latencyClass }, tr('Проверка...', 'Checking...'))
          : E('span', { class: latencyClass }, '—');

    const routeItems = [
      {
        key: tr('Сервер', 'Server'),
        value: E(
          'span',
          {
            class: 'tachyon-route-pill tachyon-route-pill--server',
            'data-metric': 'server',
            'data-server-name': route.name,
          } as any,
          renderFlagEmojis(
            ensureOutboundDisplayFlag({ displayName: route.name }),
          ),
        ),
      },
      {
        key: tr('Селектор', 'Selector'),
        value: E(
          'span',
          {
            class: 'tachyon-route-pill tachyon-route-pill--selector',
            'data-metric': 'selector',
          } as any,
          route.selector,
        ),
      },
      {
        key: tr('Задержка', 'Latency'),
        value: latencyValue,
      },
      {
        key: tr('Протокол', 'Protocol'),
        value:
          route.type && route.type !== '-'
            ? E(
                'span',
                {
                  'data-metric': 'protocol',
                  class: 'tachyon-protocol-pill',
                } as any,
                route.type,
              )
            : '-',
      },
    ];

    const trafficItems = [
      {
        key: tr('Входящий', 'Downlink'),
        value: E(
          'span',
          {
            class: 'tachyon-stat-pill tachyon-stat-pill--down',
            'data-metric': 'down-speed',
          } as any,
          `↓ ${prettyBytes(stats.downSpeed)}/s`,
        ),
      },
      {
        key: tr('Исходящий', 'Uplink'),
        value: E(
          'span',
          {
            class: 'tachyon-stat-pill tachyon-stat-pill--up',
            'data-metric': 'up-speed',
          } as any,
          `↑ ${prettyBytes(stats.upSpeed)}/s`,
        ),
      },
      {
        key:
          totalProxySections <= 1
            ? tr('За сессию', 'Session total')
            : tr('Трафик секции', 'Section traffic'),
        value: E('span', { class: 'tachyon-stat--session' } as any, [
          E(
            'span',
            {
              class: 'tachyon-traffic-pill tachyon-traffic-pill--down',
              'data-metric': 'session-down',
            } as any,
            `↓ ${prettyBytes(stats.download || 0)}`,
          ),
          E(
            'span',
            {
              class: 'tachyon-traffic-pill tachyon-traffic-pill--up',
              'data-metric': 'session-up',
            } as any,
            `↑ ${prettyBytes(stats.upload || 0)}`,
          ),
        ]),
      },
      {
        key: tr('Соединения', 'Connections'),
        value: E(
          'span',
          {
            class: 'tachyon-stat-pill tachyon-stat-pill--conns',
            'data-metric': 'conns',
          } as any,
          String(stats.conns),
        ),
      },
    ];

    return renderDualWidget({
      loading,
      failed,
      title: `${tr('Секция', 'Section')}: ${sectionDisplayName}`,
      badge: tr('Активна', 'Active'),
      attributes: {
        'data-section-card': sectionName,
      },
      columns: [
        {
          title: tr('Активный маршрут', 'Active Route'),
          items: routeItems,
        },
        {
          title: tr('Трафик и скорость', 'Traffic & Speed'),
          items: trafficItems,
        },
      ],
    });
  });

  preserveScrollForPage(() => {
    container.replaceChildren(...widgets);
  }, container);
}

export function formatDashboardTrafficModeLabel(sysData?: {
  inbound_mode?: string;
  proxy_mode?: string;
  tun_stack?: string;
  fakeip_enabled?: number;
}): string {
  const mode = String(sysData?.inbound_mode || sysData?.proxy_mode || 'tproxy')
    .trim()
    .toLowerCase();
  const baseLabel =
    mode === 'tun'
      ? sysData?.tun_stack
        ? `TUN (${String(sysData.tun_stack).trim().toLowerCase()})`
        : 'TUN'
      : mode === 'socks'
        ? 'SOCKS/HTTP'
        : mode === 'ebpf'
          ? 'eBPF TC'
          : mode === 'redirect'
            ? 'Redirect'
            : 'TProxy';
  const fakeIpEnabled =
    sysData?.fakeip_enabled == null ? true : Boolean(sysData.fakeip_enabled);
  return fakeIpEnabled ? `${baseLabel} + Fake-IP` : baseLabel;
}

export async function renderSystemServicesWidget() {
  const container = document.getElementById('dashboard-widget-system-services');
  if (!container) return;

  if (isUserActivelyScrolling()) {
    scheduleSystemServicesWidgetRender();
    return;
  }

  const sysState = store.get().systemInfoWidget;
  const srvState = store.get().servicesInfoWidget;
  const sections = store.get().sectionsWidget.data || [];
  const proxySections = sections.filter(
    (g) => !isServiceGroup(g) && g.outbounds && g.outbounds.length > 0,
  );

  const loading = sysState.loading && srvState.loading;
  const failed = sysState.failed && srvState.failed;
  const srvData = srvState.data;
  const isTachyonRunning = Boolean(srvData?.tachyonRunning);
  const connectionsCount = isTachyonRunning
    ? sysState.data?.connections || 0
    : 0;
  const activeSectionsCount = isTachyonRunning ? proxySections.length : 0;
  const activeClientsCount = isTachyonRunning ? currentConnections.length : 0;
  const isLiteMode = Boolean(srvData?.liteMode);

  const liteTooltip = tr(
    'Комплексный эко-режим для слабых MIPS/MIPSEL роутеров (QCA9531 / MT7628): пониженный приоритет прокси (nice 15), ускорение nftables через ct mark Short-Circuit + connlimit, сжатые лимиты conntrack (600с / 256КБ) и гибернация фоновых проверок при нагрузке',
    'Comprehensive eco mode for low-power MIPS/MIPSEL routers (QCA9531 / MT7628): lower proxy priority (nice 15), nftables ct mark Short-Circuit + connlimit, tighter conntrack limits (600s / 256KB), and Control Plane hibernation under heavy load',
  );

  const routingItems: Array<{
    key?: string | HTMLElement;
    value: string | HTMLElement | (string | HTMLElement)[];
    attributes?: Record<string, string>;
    onClick?: (e: MouseEvent) => void;
  }> = [
    {
      key: tr('Страна выхода', 'Exit Country'),
      value: renderExitCountryIndicator(
        exitCountryController.getState(),
        () => {
          const activeNode = getPrimaryActiveOutboundTag(sections);
          void exitCountryController.fetchExitCountry({
            refresh: true,
            node: activeNode || undefined,
          });
        },
      ),
    },
    {
      key: tr('Режим работы', 'Mode'),
      value: E(
        'span',
        { class: 'tachyon-mode-pill tachyon-mode-pill--active' },
        formatDashboardTrafficModeLabel(store.get().diagnosticsSystemInfo),
      ),
    },
    {
      key: tr('Режим ядра', 'Clash Mode'),
      value: renderLiveClashModeControl(isTachyonRunning),
    },
    {
      key: tr('Эко-режим (Lite)', 'Tachyon Lite'),
      value: E(
        'button',
        {
          type: 'button',
          class: isLiteMode
            ? 'tachyon-mode-pill tachyon-mode-pill--active'
            : 'tachyon-mode-pill',
          style: isLiteMode
            ? 'cursor: pointer; border: 1px solid var(--success-border); background: var(--success-soft); color: var(--success); font-weight: 600;'
            : 'cursor: pointer;',
          title: liteTooltip,
          click: async (event: MouseEvent) => {
            event.preventDefault();
            event.stopPropagation();
            const btn = event.currentTarget as HTMLButtonElement | null;
            if (btn) {
              btn.disabled = true;
              btn.textContent = tr('Применение...', 'Applying...');
            }
            const nextEnabled = !isLiteMode;
            try {
              const res = await TachyonShellMethods.setLiteMode(nextEnabled);
              if (res.success) {
                const currentSrv = store.get().servicesInfoWidget;
                store.set({
                  servicesInfoWidget: {
                    ...currentSrv,
                    data: {
                      ...currentSrv.data,
                      liteMode: nextEnabled ? 1 : 0,
                    },
                  },
                });
                showToast(
                  nextEnabled
                    ? tr(
                        'Эко-режим Tachyon Lite включён (nice 15 + ct mark Short-Circuit)',
                        'Tachyon Lite eco mode enabled (nice 15 + ct mark Short-Circuit)',
                      )
                    : tr(
                        'Эко-режим Tachyon Lite выключен',
                        'Tachyon Lite eco mode disabled',
                      ),
                  'success',
                );
                if (dashboardDataUpdatesStarted) {
                  stopDashboardDataUpdates();
                  startDashboardDataUpdates();
                }
                void refreshRuntimeUiState({ force: true });
              } else {
                showToast(
                  res.error ||
                    tr(
                      'Не удалось переключить Tachyon Lite',
                      'Failed to toggle Tachyon Lite',
                    ),
                  'error',
                );
                void renderSystemServicesWidget();
              }
            } catch (err: any) {
              showToast(
                err?.message ||
                  tr(
                    'Не удалось переключить Tachyon Lite',
                    'Failed to toggle Tachyon Lite',
                  ),
                'error',
              );
              void renderSystemServicesWidget();
            }
          },
        } as any,
        isLiteMode
          ? tr('Включён (MIPS Eco)', 'Enabled (MIPS Eco)')
          : tr('Выключен', 'Off'),
      ),
      attributes: {
        title: liteTooltip,
      },
    },
    {
      key: tr('Всего соединений', 'Active Connections'),
      value: E(
        'span',
        { class: 'tachyon-stat-value' },
        String(connectionsCount),
      ),
    },
    {
      key: tr('Секции правил', 'Routing Sections'),
      value: E(
        'span',
        { class: 'tachyon-stat-value' },
        String(activeSectionsCount),
      ),
    },
    {
      key: tr('Активные клиенты', 'Active Clients'),
      value: E(
        'span',
        { class: 'tachyon-stat-value' },
        String(activeClientsCount),
      ),
    },
  ];

  const cpuLoadPct =
    typeof srvData?.cpuLoadPercent === 'number' &&
    Number.isFinite(srvData.cpuLoadPercent)
      ? Math.max(0, Math.min(100, Math.round(srvData.cpuLoadPercent)))
      : null;
  const cpuTempC =
    typeof srvData?.cpuTempC === 'number' && Number.isFinite(srvData.cpuTempC)
      ? Math.round(srvData.cpuTempC)
      : null;

  if (cpuLoadPct !== null || cpuTempC !== null) {
    const cpuParts: string[] = [];
    if (cpuLoadPct !== null) {
      cpuParts.push(`${cpuLoadPct}%`);
    }
    if (cpuTempC !== null) {
      cpuParts.push(`${cpuTempC} °C`);
    }
    const isHot =
      (cpuTempC !== null && cpuTempC >= 80) ||
      (cpuLoadPct !== null && cpuLoadPct >= 90);
    const isWarm =
      !isHot &&
      ((cpuTempC !== null && cpuTempC >= 70) ||
        (cpuLoadPct !== null && cpuLoadPct >= 75));
    const pillStyle = isHot
      ? 'font-variant-numeric: tabular-nums; border-color: var(--danger-border); background: var(--danger-soft); color: var(--danger);'
      : isWarm
        ? 'font-variant-numeric: tabular-nums; border-color: var(--warn-border); background: var(--warn-soft); color: var(--warn);'
        : 'font-variant-numeric: tabular-nums;';
    const cpuTitleParts: string[] = [];
    if (cpuLoadPct !== null) {
      cpuTitleParts.push(`${tr('Нагрузка CPU', 'CPU Load')}: ${cpuLoadPct}%`);
    }
    if (cpuTempC !== null) {
      cpuTitleParts.push(
        `${tr('Температура SoC/CPU', 'SoC/CPU Temp')}: ${cpuTempC} °C`,
      );
    }
    routingItems.push({
      key: tr('Процессор (CPU)', 'CPU Load & Temp'),
      value: E(
        'span',
        {
          class: isHot || isWarm ? 'tachyon-stat-pill' : 'tachyon-stat-value',
          style: pillStyle,
          'data-cpu-telemetry': '1',
        } as any,
        cpuParts.join(' • '),
      ),
      attributes: {
        title: cpuTitleParts.join(' | '),
      },
    });
  }

  {
    const ipv6Snap = getIPv6RuntimeSnapshot(store.get().diagnosticsSystemInfo);
    const pillParts = [ipv6Snap.modeLabel];
    if (ipv6Snap.wan6Label) {
      pillParts.push(`WAN6 ${ipv6Snap.wan6Label}`);
    } else if (ipv6Snap.fakeIpEnabled) {
      pillParts.push(`FakeIPv6 ${ipv6Snap.fakeIp6Range}`);
    }
    if (ipv6Snap.leakGuardActive) {
      pillParts.push('Leak Guard');
    } else if (ipv6Snap.isWarning) {
      pillParts.push(tr('Проверьте IPv6/DNS', 'Check IPv6/DNS'));
    }

    const ipv6PillStyle = ipv6Snap.isWarning
      ? 'border-color: var(--warn-border); background: var(--warn-soft); color: var(--warn);'
      : ipv6Snap.leakGuardActive ||
          ipv6Snap.effectiveState === 'full' ||
          ipv6Snap.effectiveState === 'tunnel_over_v4'
        ? 'border-color: var(--success-border); background: var(--success-soft); color: var(--success);'
        : '';

    const tooltipParts = [
      `${tr('Режим', 'Mode')}: ${ipv6Snap.ipv6Mode} (${ipv6Snap.effectiveState})`,
      `WAN6: ${ipv6Snap.wan6Label || tr('не обнаружен', 'not detected')}`,
      `FakeIPv6: ${ipv6Snap.fakeIpEnabled ? ipv6Snap.fakeIp6Range : tr('выкл', 'off')}`,
      `Leak Guard: ${ipv6Snap.leakGuardActive ? tr('вкл', 'on') : tr('выкл', 'off')}`,
      `DNS: ${ipv6Snap.dnsStrategy}`,
    ];
    if (ipv6Snap.warningText) {
      tooltipParts.push(ipv6Snap.warningText);
    }

    routingItems.push({
      key: 'IPv6',
      value: E(
        'span',
        {
          class: 'tachyon-stat-pill tachyon-stat-pill--conns',
          style: ipv6PillStyle,
          'data-ipv6-telemetry': '1',
        } as any,
        pillParts.join(' · '),
      ),
      attributes: {
        title: tooltipParts.join(' | '),
      },
    });
  }

  {
    const platformInfo = getPlatformInfo(srvData?.platformInfo);
    if (platformInfo?.is_entware) {
      const badge = formatPlatformBadge(platformInfo);
      const badgeStyle = badge.warning
        ? 'border-color: var(--warn-border); background: var(--warn-soft); color: var(--warn);'
        : '';
      routingItems.push({
        key: tr('Среда', 'Environment'),
        value: E(
          'span',
          {
            class: `tachyon-stat-pill tachyon-stat-pill--conns tachyon-platform-badge${badge.warning ? ' is-warning' : ''}`,
            style: badgeStyle,
            'data-platform-badge': platformInfo.platform,
            'data-platform-warning': badge.warning ? 'true' : 'false',
          } as any,
          badge.warning ? `${badge.label} (!)` : badge.label,
        ),
        attributes: {
          title: badge.tooltip,
        },
      });
    }
  }

  const srvItems: Array<{
    key?: string | HTMLElement;
    value: string | HTMLElement | (string | HTMLElement)[];
    attributes?: Record<string, string>;
  }> = [];

  if (srvData) {
    const tachyonUptime = formatLocalizedUptime(
      srvData.tachyonUptimePretty,
      srvData.tachyonUptimeSeconds,
    );
    const tachyonTooltip = formatServiceTooltip({
      pid: srvData.tachyonPid,
      uptimePretty: tachyonUptime,
    });

    const tachyonCoreUptime = formatLocalizedUptime(
      srvData.tachyonCoreUptimePretty,
      srvData.tachyonCoreUptimeSeconds,
    );
    const tachyonCoreTooltip = formatServiceTooltip({
      pid: srvData.tachyonCorePid,
      uptimePretty: tachyonCoreUptime,
    });

    srvItems.push(
      renderServiceRowItem('Tachyon', {
        running: srvData.tachyonRunning,
        memoryMb: srvData.tachyonMemoryMb,
        uptimePretty: tachyonUptime,
        tooltip: tachyonTooltip,
      }),
      renderServiceRowItem('Tachyon Core', {
        running: srvData.tachyonCore,
        memoryMb: srvData.tachyonCoreMemoryMb,
        uptimePretty: tachyonCoreUptime,
        tooltip: tachyonCoreTooltip,
      }),
    );

    if (
      !isEntwarePlatform(srvData.platformInfo) &&
      srvData.dnsmasqRunning != null
    ) {
      const dnsmasqUptime = formatLocalizedUptime(
        srvData.dnsmasqUptimePretty,
        srvData.dnsmasqUptimeSeconds,
      );
      const dnsmasqTooltip = formatServiceTooltip({
        pid: srvData.dnsmasqPid,
        uptimePretty: dnsmasqUptime,
      });

      srvItems.push(
        renderServiceRowItem('Dnsmasq (DNS)', {
          running: srvData.dnsmasqRunning,
          memoryMb: srvData.dnsmasqMemoryMb,
          uptimePretty: dnsmasqUptime,
          tooltip: dnsmasqTooltip,
        }),
      );
    }

    if (cpuLoadPct !== null || cpuTempC !== null) {
      const cpuPills: HTMLElement[] = [];
      if (cpuLoadPct !== null) {
        cpuPills.push(
          E(
            'span',
            { class: 'tachyon-service-pill tachyon-service-pill--ram' },
            `${cpuLoadPct}%`,
          ),
        );
      }
      if (cpuTempC !== null) {
        cpuPills.push(
          E(
            'span',
            { class: 'tachyon-service-pill tachyon-service-pill--uptime' },
            `${cpuTempC} °C`,
          ),
        );
      }
      const cpuTitleParts: string[] = [];
      if (cpuLoadPct !== null) {
        cpuTitleParts.push(`${tr('Нагрузка CPU', 'CPU Load')}: ${cpuLoadPct}%`);
      }
      if (cpuTempC !== null) {
        cpuTitleParts.push(
          `${tr('Температура SoC/CPU', 'SoC/CPU Temp')}: ${cpuTempC} °C`,
        );
      }
      srvItems.push({
        key: E('span', { class: 'tachyon-service-key' }, [
          E('span', {
            class: 'tachyon-service-dot tachyon-service-dot--online',
          }),
          E('span', { class: 'tachyon-service-name' }, 'CPU'),
        ]),
        value: E('span', { class: 'tachyon-service-value' }, cpuPills),
        attributes: {
          title: cpuTitleParts.join(' • '),
          class: 'tachyon-service-row--running',
        },
      });
    }
  }

  const stripContainer = document.getElementById(
    'dashboard-router-services-strip',
  );
  const sysViewMode = getWidgetViewMode('system_status') || 'card';
  const srvViewMode = getWidgetViewMode('router_services') || 'strip';

  if (stripContainer) {
    let routingWidget: HTMLElement;
    if (sysViewMode === 'tiles' && !loading && !failed) {
      routingWidget = E(
        'div',
        {
          class:
            'tachyon_dashboard-page__widgets-section__item tachyon-dual-card tachyon-system-tiles-card',
          'data-system-view': 'tiles',
        },
        [
          E('div', { class: 'tachyon-dual-card__header' }, [
            E(
              'span',
              { class: 'tachyon-dual-card__title-text' },
              tr('Маршрутизация и система', 'Routing & System'),
            ),
            E('span', {
              class: `tachyon-routing-row__status-dot ${
                isTachyonRunning ? 'is-online' : 'is-offline'
              }`,
              title: isTachyonRunning
                ? tr('Работает', 'Running')
                : tr('Остановлен', 'Stopped'),
            }),
          ]),
          E(
            'div',
            { class: 'tachyon-system-tiles-grid' },
            routingItems.map((item) =>
              E(
                'div',
                {
                  class: 'tachyon-system-tile',
                  ...(item.attributes || {}),
                },
                [
                  E(
                    'span',
                    { class: 'tachyon-system-tile__label' },
                    item.key || '',
                  ),
                  E('div', { class: 'tachyon-system-tile__val' }, item.value),
                ],
              ),
            ),
          ),
        ],
      );
    } else if (sysViewMode === 'cockpit_hud' && !loading && !failed) {
      routingWidget = E(
        'div',
        {
          class:
            'tachyon_dashboard-page__widgets-section__item tachyon-dual-card tachyon-system-hud-card',
          'data-system-view': 'cockpit_hud',
        },
        [
          E('div', { class: 'tachyon-system-hud-card__head' }, [
            E('div', { class: 'tachyon-system-hud-card__title-wrap' }, [
              E('span', {
                class: `tachyon-routing-row__status-dot ${
                  isTachyonRunning ? 'is-online' : 'is-offline'
                }`,
              }),
              E(
                'span',
                { class: 'tachyon-dual-card__title-text' },
                tr('Приборная панель ядра (HUD)', 'Core Telemetry HUD'),
              ),
            ]),
            E(
              'span',
              {
                class: `tachyon-system-hud-card__status-pill ${
                  isTachyonRunning ? 'is-online' : 'is-offline'
                }`,
              },
              isTachyonRunning
                ? tr('ЯДРО АКТИВНО', 'CORE ONLINE')
                : tr('ОСТАНОВЛЕНО', 'STOPPED'),
            ),
          ]),
          E(
            'div',
            { class: 'tachyon-system-hud-grid' },
            routingItems.map((item, idx) =>
              E(
                'div',
                {
                  class: `tachyon-system-hud-cell is-accent-${(idx % 4) + 1}`,
                  ...(item.attributes || {}),
                },
                [
                  E(
                    'span',
                    { class: 'tachyon-system-hud-cell__label' },
                    item.key || '',
                  ),
                  E(
                    'div',
                    { class: 'tachyon-system-hud-cell__val' },
                    item.value,
                  ),
                ],
              ),
            ),
          ),
        ],
      );
    } else if (sysViewMode === 'banner' && !loading && !failed) {
      routingWidget = E(
        'div',
        {
          class:
            'tachyon_dashboard-page__widgets-section__item tachyon-dual-card tachyon-system-banner-card',
          'data-system-view': 'banner',
        },
        [
          E('div', { class: 'tachyon-system-banner-card__left' }, [
            E('span', {
              class: `tachyon-routing-row__status-dot ${
                isTachyonRunning ? 'is-online' : 'is-offline'
              }`,
              title: isTachyonRunning
                ? tr('Работает', 'Running')
                : tr('Остановлен', 'Stopped'),
            }),
            E(
              'strong',
              { class: 'tachyon-system-banner-card__title' },
              tr('Маршрутизация', 'Routing'),
            ),
          ]),
          E(
            'div',
            { class: 'tachyon-system-banner-card__items' },
            routingItems.map((item) =>
              E(
                'div',
                {
                  class: 'tachyon-system-banner-card__item',
                  ...(item.attributes || {}),
                },
                [
                  E(
                    'span',
                    { class: 'tachyon-system-banner-card__key' },
                    `${item.key || ''}:`,
                  ),
                  E(
                    'span',
                    { class: 'tachyon-system-banner-card__val' },
                    item.value,
                  ),
                ],
              ),
            ),
          ),
        ],
      );
    } else {
      routingWidget = renderDualWidget({
        loading,
        failed,
        title: tr('Маршрутизация и правила', 'Routing & Rules'),
        badge: isTachyonRunning
          ? tr('Активна', 'Active')
          : tr('Остановлена', 'Stopped'),
        attributes: {
          class:
            'tachyon-dual-card--system-pinned tachyon-dual-card--single-col',
          'data-system-view': 'card',
        },
        columns: [
          {
            items: routingItems,
          },
        ],
      });
    }

    const nextRoutingSig = `${sysViewMode}|${loading}|${failed}|${isTachyonRunning}|${isLiteMode}|${connectionsCount}|${activeSectionsCount}|${activeClientsCount}|${cpuLoadPct ?? ''}|${cpuTempC ?? ''}`;
    if (
      container.childElementCount === 0 ||
      container.getAttribute('data-routing-sig') !== nextRoutingSig
    ) {
      container.setAttribute('data-routing-sig', nextRoutingSig);
      preserveScrollForPage(() => {
        container.replaceChildren(routingWidget);
      }, container);
    }

    if (loading || failed || srvItems.length === 0) {
      if (stripContainer.childElementCount > 0) {
        stripContainer.removeAttribute('data-strip-sig');
        stripContainer.replaceChildren();
      }
    } else {
      const nextStripSig = [
        srvViewMode,
        srvData?.tachyonRunning,
        srvData?.tachyonPid ?? '',
        srvData?.tachyonMemoryMb ?? '',
        srvData?.tachyonUptimeSeconds ?? '',
        srvData?.tachyonUptimePretty ?? '',
        srvData?.tachyonCore,
        srvData?.tachyonCorePid ?? '',
        srvData?.tachyonCoreMemoryMb ?? '',
        srvData?.tachyonCoreUptimeSeconds ?? '',
        srvData?.tachyonCoreUptimePretty ?? '',
        srvData?.dnsmasqRunning ?? '',
        srvData?.dnsmasqPid ?? '',
        srvData?.dnsmasqMemoryMb ?? '',
        srvData?.dnsmasqUptimeSeconds ?? '',
        srvData?.dnsmasqUptimePretty ?? '',
        isEntwarePlatform(srvData?.platformInfo),
        cpuLoadPct ?? '',
        cpuTempC ?? '',
      ].join('|');

      if (
        stripContainer.childElementCount === 0 ||
        stripContainer.getAttribute('data-strip-sig') !== nextStripSig
      ) {
        stripContainer.setAttribute('data-strip-sig', nextStripSig);
        let stripNode: HTMLElement;
        if (srvViewMode === 'cards') {
          stripNode = E(
            'div',
            {
              class:
                'tachyon_dashboard-page__widgets-section__item tachyon-router-services-cards-wrap',
              'data-services-view': 'cards',
            },
            [
              E('div', { class: 'tachyon-router-services-cards-head' }, [
                E(
                  'span',
                  { class: 'tachyon-router-services-bar__title' },
                  tr('Службы роутера', 'Router Services'),
                ),
              ]),
              E(
                'div',
                { class: 'tachyon-router-services-cards-grid' },
                srvItems.map((item) => {
                  const rowAttrs: Record<string, unknown> = {
                    class:
                      `tachyon-router-service-card ${item?.attributes?.class || ''}`.trim(),
                  };
                  if (item?.attributes?.title) {
                    rowAttrs.title = item.attributes.title;
                  }
                  return E('div', rowAttrs, [
                    E(
                      'div',
                      { class: 'tachyon-router-service-card__top' },
                      item.key || '',
                    ),
                    E(
                      'div',
                      { class: 'tachyon-router-service-card__bottom' },
                      item.value,
                    ),
                  ]);
                }),
              ),
            ],
          );
        } else if (srvViewMode === 'resource_bars') {
          stripNode = E(
            'div',
            {
              class:
                'tachyon_dashboard-page__widgets-section__item tachyon-router-services-cards-wrap tachyon-router-services-resource-wrap',
              'data-services-view': 'resource_bars',
            },
            [
              E('div', { class: 'tachyon-router-services-cards-head' }, [
                E(
                  'span',
                  { class: 'tachyon-router-services-bar__title' },
                  tr(
                    'Ресурсы служб роутера (RAM)',
                    'Router Services Resources (RAM)',
                  ),
                ),
              ]),
              E(
                'div',
                { class: 'tachyon-router-services-resource-grid' },
                srvItems.map((item, idx) => {
                  const titleStr = String(item?.attributes?.title || '');
                  const mbMatch = titleStr.match(
                    /(\d+(?:\.\d+)?)\s*(?:MB|МБ)/i,
                  );
                  const mbVal = mbMatch ? parseFloat(mbMatch[1]) : 12 + idx * 8;
                  const pct = Math.min(
                    100,
                    Math.max(8, Math.round((mbVal / 128) * 100)),
                  );
                  const rowAttrs: Record<string, unknown> = {
                    class:
                      `tachyon-router-service-res-card ${item?.attributes?.class || ''}`.trim(),
                  };
                  if (item?.attributes?.title) {
                    rowAttrs.title = item.attributes.title;
                  }
                  return E('div', rowAttrs, [
                    E(
                      'div',
                      { class: 'tachyon-router-service-res-card__top' },
                      [
                        E(
                          'div',
                          { class: 'tachyon-router-service-card__top' },
                          item.key || '',
                        ),
                        E(
                          'div',
                          { class: 'tachyon-router-service-card__bottom' },
                          item.value,
                        ),
                      ],
                    ),
                    E(
                      'div',
                      { class: 'tachyon-router-service-res-card__bar' },
                      [
                        E('div', {
                          class: 'tachyon-router-service-res-card__bar-fill',
                          style: `width: ${pct}%;`,
                        }),
                      ],
                    ),
                  ]);
                }),
              ),
            ],
          );
        } else if (srvViewMode === 'minimal') {
          stripNode = E(
            'div',
            {
              class:
                'tachyon_dashboard-page__widgets-section__item tachyon-router-services-bar tachyon-router-services-bar--minimal',
              'data-services-view': 'minimal',
            },
            [
              E(
                'span',
                { class: 'tachyon-router-services-bar__title' },
                tr('Службы', 'Services'),
              ),
              E(
                'div',
                { class: 'tachyon-router-services-bar__list' },
                srvItems.map((item) => {
                  const rowAttrs: Record<string, unknown> = {
                    class:
                      `tachyon-router-services-bar__item tachyon-router-services-bar__item--minimal ${item?.attributes?.class || ''}`.trim(),
                  };
                  if (item?.attributes?.title) {
                    rowAttrs.title = item.attributes.title;
                  }
                  return E('div', rowAttrs, [
                    E(
                      'span',
                      { class: 'tachyon-router-services-bar__item-key' },
                      item.key || '',
                    ),
                  ]);
                }),
              ),
            ],
          );
        } else {
          stripNode = E(
            'div',
            {
              class:
                'tachyon_dashboard-page__widgets-section__item tachyon-router-services-bar',
              'data-services-view': 'strip',
            },
            [
              E(
                'span',
                { class: 'tachyon-router-services-bar__title' },
                tr('Службы роутера', 'Router Services'),
              ),
              E(
                'div',
                { class: 'tachyon-router-services-bar__list' },
                srvItems.map((item) => {
                  const rowAttrs: Record<string, unknown> = {
                    class:
                      `tachyon-router-services-bar__item ${item?.attributes?.class || ''}`.trim(),
                  };
                  if (item?.attributes?.title) {
                    rowAttrs.title = item.attributes.title;
                  }
                  return E('div', rowAttrs, [
                    E(
                      'span',
                      { class: 'tachyon-router-services-bar__item-key' },
                      item.key || '',
                    ),
                    E(
                      'span',
                      { class: 'tachyon-router-services-bar__item-val' },
                      item.value,
                    ),
                  ]);
                }),
              ),
            ],
          );
        }
        preserveScrollForPage(() => {
          stripContainer.replaceChildren(stripNode);
        }, stripContainer);
      }
    }
    return;
  }

  const widget = renderDualWidget({
    loading,
    failed,
    title: tr('Система и сервисы', 'System & Services'),
    badge: tr('Активна', 'Active'),
    attributes: {
      class: 'tachyon-dual-card--system-pinned',
    },
    columns: [
      {
        title: tr('Маршрутизация и правила', 'Routing & Rules'),
        items: routingItems,
      },
      {
        title: tr('Службы роутера', 'Router Services'),
        items: srvItems,
      },
    ],
  });

  preserveScrollForPage(() => {
    container.replaceChildren(widget);
  }, container);
}

let sectionWidgetsRenderFrame: number | null = null;
let sectionWidgetsRenderTimer: ReturnType<typeof setTimeout> | null = null;
function scheduleSectionDashboardWidgetsRender() {
  if (
    sectionWidgetsRenderFrame !== null ||
    sectionWidgetsRenderTimer !== null
  ) {
    return;
  }
  const run = () => {
    sectionWidgetsRenderFrame = null;
    sectionWidgetsRenderTimer = null;
    void renderSectionDashboardWidgets();
    renderInboundServersDashboardWidget({
      rawConnections: lastRawConnections,
      hostnames: cachedHostnames,
    });
  };
  if (
    isUserActivelyScrolling() ||
    typeof requestAnimationFrame === 'undefined'
  ) {
    sectionWidgetsRenderTimer = setTimeout(
      run,
      isUserActivelyScrolling() ? 250 : 16,
    );
    return;
  }
  sectionWidgetsRenderFrame = requestAnimationFrame(run);
}

let systemServicesRenderFrame: number | null = null;
let systemServicesRenderTimer: ReturnType<typeof setTimeout> | null = null;
function scheduleSystemServicesWidgetRender() {
  if (
    systemServicesRenderFrame !== null ||
    systemServicesRenderTimer !== null
  ) {
    return;
  }
  const run = () => {
    systemServicesRenderFrame = null;
    systemServicesRenderTimer = null;
    void renderSystemServicesWidget();
  };
  if (
    isUserActivelyScrolling() ||
    typeof requestAnimationFrame === 'undefined'
  ) {
    systemServicesRenderTimer = setTimeout(
      run,
      isUserActivelyScrolling() ? 250 : 16,
    );
    return;
  }
  systemServicesRenderFrame = requestAnimationFrame(run);
}

async function renderBandwidthWidget() {
  scheduleSectionDashboardWidgetsRender();
}

async function renderTrafficTotalWidget() {
  scheduleSectionDashboardWidgetsRender();
}

async function renderSystemInfoWidget() {
  scheduleSystemServicesWidgetRender();
}

async function renderServicesInfoWidget() {
  scheduleSystemServicesWidgetRender();
}

export function formatServiceRowValue(options: {
  running: boolean | number;
  memoryMb?: number;
  uptimePretty?: string;
  version?: string;
  extraSuffix?: string;
}): string {
  if (!options.running) {
    const versionPart = options.version
      ? ` [v${options.version.replace(/^v/, '')}]`
      : '';
    return `\u2717${versionPart}`;
  }

  const parts: string[] = ['\u2713'];
  if (options.memoryMb) {
    parts[0] += ` (${options.memoryMb} MB)`;
  }
  if (options.uptimePretty) {
    parts.push(options.uptimePretty);
  }
  let res = parts.join(' \u2022 ');
  if (options.version) {
    res += ` [v${options.version.replace(/^v/, '')}]`;
  }
  if (options.extraSuffix) {
    res += options.extraSuffix;
  }
  return res;
}

export function formatLocalizedUptime(
  uptimePretty?: string,
  uptimeSeconds?: number,
): string | undefined {
  if (uptimeSeconds != null && uptimeSeconds >= 0) {
    if (isRussianLanguage()) {
      if (uptimeSeconds < 60) return `${uptimeSeconds}с`;
      const min = Math.floor(uptimeSeconds / 60);
      if (min < 60) return `${min}м`;
      const hours = Math.floor(min / 60);
      const remMin = min % 60;
      if (hours < 24) return `${hours}ч ${remMin}м`;
      const days = Math.floor(hours / 24);
      const remHours = hours % 24;
      return `${days}д ${remHours}ч`;
    } else {
      if (uptimeSeconds < 60) return `${uptimeSeconds}s`;
      const min = Math.floor(uptimeSeconds / 60);
      if (min < 60) return `${min}m`;
      const hours = Math.floor(min / 60);
      const remMin = min % 60;
      if (hours < 24) return `${hours}h ${remMin}m`;
      const days = Math.floor(hours / 24);
      const remHours = hours % 24;
      return `${days}d ${remHours}h`;
    }
  }

  if (!uptimePretty) return undefined;

  if (!isRussianLanguage()) {
    return uptimePretty
      .replace(/(\d+)\s*д/g, '$1d ')
      .replace(/(\d+)\s*ч/g, '$1h ')
      .replace(/(\d+)\s*м/g, '$1m ')
      .replace(/(\d+)\s*с/g, '$1s ')
      .replace(/\s+/g, ' ')
      .trim();
  }

  return uptimePretty;
}

export function formatServiceTooltip(options: {
  pid?: number;
  uptimePretty?: string;
}): string | undefined {
  const parts: string[] = [];
  if (options.pid) {
    parts.push(`PID: ${options.pid}`);
  }
  if (options.uptimePretty) {
    parts.push(`${tr('Время работы', 'Uptime')}: ${options.uptimePretty}`);
  }
  return parts.length > 0 ? parts.join(' \u2022 ') : undefined;
}

export function renderServiceRowItem(
  name: string,
  options: {
    running: boolean | number;
    memoryMb?: number;
    uptimePretty?: string;
    version?: string;
    extraSuffix?: string;
    tooltip?: string;
  },
) {
  const isRunning = Boolean(options.running);
  const keyEl = E('span', { class: 'tachyon-service-key' }, [
    E('span', {
      class: `tachyon-service-dot ${isRunning ? 'tachyon-service-dot--online' : 'tachyon-service-dot--offline'}`,
    }),
    E('span', { class: 'tachyon-service-name' }, name),
  ]);

  const valueChildren: HTMLElement[] = [];
  if (isRunning) {
    const hasMemory = options.memoryMb != null && options.memoryMb > 0;
    const hasUptime = Boolean(options.uptimePretty);

    if (hasMemory) {
      valueChildren.push(
        E(
          'span',
          { class: 'tachyon-service-pill tachyon-service-pill--ram' },
          `${options.memoryMb} MB`,
        ),
      );
    } else if (hasUptime) {
      valueChildren.push(
        E(
          'span',
          {
            class:
              'tachyon-service-pill tachyon-service-pill--ram tachyon-service-pill--empty',
          },
          '—',
        ),
      );
    }

    if (hasUptime) {
      valueChildren.push(
        E(
          'span',
          { class: 'tachyon-service-pill tachyon-service-pill--uptime' },
          options.uptimePretty,
        ),
      );
    } else if (hasMemory) {
      valueChildren.push(
        E(
          'span',
          {
            class:
              'tachyon-service-pill tachyon-service-pill--uptime tachyon-service-pill--empty',
          },
          '—',
        ),
      );
    }

    if (options.version) {
      valueChildren.push(
        E(
          'span',
          { class: 'tachyon-service-pill tachyon-service-pill--version' },
          `v${options.version.replace(/^v/, '')}`,
        ),
      );
    }
    if (options.extraSuffix) {
      valueChildren.push(
        E(
          'span',
          { style: 'font-size: 11px; opacity: 0.8;' },
          options.extraSuffix,
        ),
      );
    }
    if (valueChildren.length === 0) {
      valueChildren.push(
        E(
          'span',
          { class: 'tachyon-service-pill tachyon-service-pill--active' },
          tr('Работает', 'Active'),
        ),
      );
    }
  } else {
    valueChildren.push(
      E(
        'span',
        { class: 'tachyon-service-pill tachyon-service-pill--stopped' },
        tr('Остановлен', 'Stopped'),
      ),
    );
    if (options.version) {
      valueChildren.push(
        E(
          'span',
          { class: 'tachyon-service-pill tachyon-service-pill--version' },
          `v${options.version.replace(/^v/, '')}`,
        ),
      );
    }
  }

  const valueEl = E('span', { class: 'tachyon-service-value' }, valueChildren);

  return {
    key: keyEl,
    value: valueEl,
    attributes: {
      class: isRunning
        ? 'tachyon_dashboard-page__widgets-section__item__row--success'
        : 'tachyon_dashboard-page__widgets-section__item__row--error',
      ...(options.tooltip ? { title: options.tooltip } : {}),
    },
  };
}

let latestTailscalePeersRequestId = 0;

async function fetchTailscalePeers() {
  const requestId = ++latestTailscalePeersRequestId;
  try {
    const response = await TachyonShellMethods.getTailscalePeers();
    if (requestId !== latestTailscalePeersRequestId) return;
    store.set({
      tailscaleWidget: {
        loading: false,
        failed: !response.success,
        data: response.success ? response.data : null,
      },
    });
  } catch {
    if (requestId !== latestTailscalePeersRequestId) return;
    store.set({
      tailscaleWidget: {
        loading: false,
        failed: true,
        data: store.get().tailscaleWidget.data,
      },
    });
  }
}

const tailscalePingState = new Map<
  string,
  { text: string; isDirect?: boolean; pending?: boolean }
>();

function peerRow(peer: Tachyon.TailscalePeer, defaultEndpointTag?: string) {
  const name = peer.name || peer.dns_name || peer.ips[0] || 'peer';
  const ip = peer.ips?.[0] || '';
  const epTag = peer.endpoint_tag || defaultEndpointTag || '';
  const pingKey = `${epTag}:${ip || name}`;
  const pingStatus = tailscalePingState.get(pingKey);
  const transportLabel =
    peer.active === true || peer.direct === true
      ? 'Direct UDP'
      : peer.derp || peer.relay || peer.active === false
        ? `DERP${peer.derp || peer.relay ? ` (${peer.derp || peer.relay})` : ''}`
        : '';

  const valueChildren: (string | HTMLElement | SVGSVGElement)[] = [
    peer.online ? renderCheckIcon(10) : renderXIcon(10),
    peer.online ? tr('В сети', 'Online') : tr('Не в сети', 'Offline'),
  ];
  if (peer.online && transportLabel) {
    valueChildren.push(
      E(
        'span',
        {
          style:
            'font-size:11px;padding:1px 5px;border-radius:4px;background:var(--background-color-low,#f1f5f9);opacity:0.9;',
        },
        transportLabel,
      ),
    );
  }
  if (pingStatus?.text) {
    valueChildren.push(
      E(
        'span',
        {
          style:
            'font-size:11px;font-variant-numeric:tabular-nums;font-weight:600;',
        },
        pingStatus.text,
      ),
    );
  }
  if (peer.online && ip) {
    valueChildren.push(
      E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button',
          style: 'padding:0 6px;font-size:11px;line-height:18px;height:20px;',
          disabled: pingStatus?.pending ? true : undefined,
          click: async (ev: MouseEvent) => {
            ev.preventDefault();
            ev.stopPropagation();
            tailscalePingState.set(pingKey, { text: '...', pending: true });
            void renderTailscaleWidget();
            try {
              const res = await pingTailscalePeerHost({
                address: ip,
                endpoint: epTag,
                timeoutMs: 3000,
              });
              if (res.success) {
                const latRaw = res.data?.latency_ms ?? res.data?.latency;
                const latLabel =
                  typeof latRaw === 'number'
                    ? `${Math.round(latRaw)} ms`
                    : typeof latRaw === 'string' && latRaw
                      ? latRaw
                      : 'OK';
                const isDirect =
                  typeof res.data?.direct === 'boolean'
                    ? res.data.direct
                    : typeof res.data?.active === 'boolean'
                      ? res.data.active
                      : undefined;
                const pathLabel =
                  isDirect === true
                    ? 'Direct UDP'
                    : isDirect === false
                      ? 'DERP'
                      : '';
                const text = pathLabel
                  ? `${latLabel} · ${pathLabel}`
                  : latLabel;
                tailscalePingState.set(pingKey, { text, isDirect });
                showToast(`${name} (${ip}): ${text}`, 'success');
              } else {
                tailscalePingState.set(pingKey, { text: 'ERR' });
                showToast(
                  res.error ||
                    tr('Ошибка ping Tailscale', 'Tailscale ping failed'),
                  'error',
                );
              }
            } catch (err: any) {
              tailscalePingState.set(pingKey, { text: 'ERR' });
              showToast(
                err?.message ||
                  tr('Ошибка ping Tailscale', 'Tailscale ping failed'),
                'error',
              );
            } finally {
              void renderTailscaleWidget();
            }
          },
        } as any,
        pingStatus?.pending ? '...' : 'Ping',
      ),
    );
  }

  return {
    key: ip ? `${name} (${ip})` : name,
    value: E(
      'span',
      {
        style:
          'display: inline-flex; align-items: center; gap: 6px; flex-wrap: wrap;',
      },
      valueChildren,
    ),
    attributes: {
      class: peer.online
        ? 'tachyon_dashboard-page__widgets-section__item__row--success'
        : 'tachyon_dashboard-page__widgets-section__item__row--error',
    },
  };
}

export async function renderTailscaleWidget() {
  const widgetState = store.get().tailscaleWidget;
  const container = document.getElementById('dashboard-widget-tailscale');
  if (!container) return;

  // Keep optional Tailscale slot hidden unless Tailscale is actually configured
  // or a native Tailscale server exists to drive the initial fetch.
  if (
    !widgetState.data?.configured &&
    (!hasEnabledNativeTailscaleServer() ||
      (!widgetState.loading && !widgetState.failed))
  ) {
    container.style.display = 'none';
    container.replaceChildren();
    return;
  }
  container.style.display = '';

  renderStoreWidget(
    'dashboard-widget-tailscale',
    'tailscaleWidget',
    'Tailscale',
    (data) => {
      type WidgetItem = {
        key: string | HTMLElement;
        value: string | HTMLElement | (string | HTMLElement)[];
        attributes?: Record<string, string>;
      };
      if (!data || !data.configured) return [] as WidgetItem[];
      const items: WidgetItem[] = [
        {
          key: tr('Состояние', 'State'),
          value:
            data.backend_state === 'Running'
              ? tr('Работает', 'Running')
              : data.backend_state || '—',
          attributes: {
            class:
              data.backend_state === 'Running'
                ? 'tachyon_dashboard-page__widgets-section__item__row--success'
                : 'tachyon_dashboard-page__widgets-section__item__row--error',
          },
        },
      ];
      if (data.self && data.self.ips.length) {
        items.push({
          key: tr('Этот роутер', 'This router'),
          value: data.self.ips[0],
        });
      }
      for (const peer of data.peers.slice(0, 5)) {
        if (!peer.online && !peer.name) continue;
        items.push(peerRow(peer, data.endpoint_tag));
      }
      if (data.peers.length > 5) {
        items.push({
          key: tr('Другие пиры', 'Other peers'),
          value: `+${data.peers.length - 5}`,
        });
      }
      return items;
    },
    'renderTailscaleWidget',
  );
}

function isStructurallyEqual(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) {
    return true;
  }
  if (
    a === null ||
    b === null ||
    typeof a !== 'object' ||
    typeof b !== 'object'
  ) {
    return false;
  }
  if (Array.isArray(a)) {
    if (!Array.isArray(b) || a.length !== b.length) {
      return false;
    }
    for (let i = 0; i < a.length; i += 1) {
      if (!isStructurallyEqual(a[i], b[i])) {
        return false;
      }
    }
    return true;
  }
  if (Array.isArray(b)) {
    return false;
  }
  const recA = a as Record<string, unknown>;
  const recB = b as Record<string, unknown>;
  const keysA = Object.keys(recA);
  const keysB = Object.keys(recB);
  let definedA = 0;
  for (let i = 0; i < keysA.length; i += 1) {
    const key = keysA[i];
    const valA = recA[key];
    if (valA === undefined) {
      continue;
    }
    definedA += 1;
    if (!isStructurallyEqual(valA, recB[key])) {
      return false;
    }
  }
  let definedB = 0;
  for (let i = 0; i < keysB.length; i += 1) {
    if (recB[keysB[i]] !== undefined) {
      definedB += 1;
    }
  }
  return definedA === definedB;
}

export function areOutboundGroupsEqual(
  prev: Tachyon.OutboundGroup[],
  next: Tachyon.OutboundGroup[],
): boolean {
  return isStructurallyEqual(prev, next);
}

export async function onStoreUpdate(
  next: StoreType,
  prev: StoreType,
  diff: Partial<StoreType>,
) {
  if (diff.sectionsWidget) {
    const inlineUpdated =
      canUpdateLatencyProgressInline(
        prev.sectionsWidget,
        next.sectionsWidget,
      ) && updateLatencyProgressInline(next.sectionsWidget);

    if (!inlineUpdated) {
      const dataChanged =
        prev.sectionsWidget.loading !== next.sectionsWidget.loading ||
        prev.sectionsWidget.failed !== next.sectionsWidget.failed ||
        prev.sectionsWidget.runtimeCached !==
          next.sectionsWidget.runtimeCached ||
        !areOutboundGroupsEqual(
          prev.sectionsWidget.data,
          next.sectionsWidget.data,
        );

      const actionStateChanged =
        !shallowRecordEqual(
          prev.sectionsWidget.subscriptionUpdatingSections,
          next.sectionsWidget.subscriptionUpdatingSections,
        ) ||
        !shallowRecordEqual(
          prev.sectionsWidget.subscriptionUpdatingTargets,
          next.sectionsWidget.subscriptionUpdatingTargets,
        ) ||
        !shallowRecordEqual(
          prev.sectionsWidget.latencyFetchingSections,
          next.sectionsWidget.latencyFetchingSections,
        ) ||
        !shallowRecordEqual(
          prev.sectionsWidget.selectorSwitchingSections,
          next.sectionsWidget.selectorSwitchingSections,
        );

      if (dataChanged || actionStateChanged) {
        scheduleSectionsWidgetRender();
        if (dataChanged) {
          renderTrafficTotalWidget();
          const activeNode = getPrimaryActiveOutboundTag(
            next.sectionsWidget.data || [],
          );
          if (activeNode) {
            exitCountryController.syncActiveNode(activeNode);
          }
        }
      }
    }
  }

  if (diff.bandwidthWidget || diff.trafficTotalWidget) {
    scheduleSectionDashboardWidgetsRender();
  }

  if (diff.systemInfoWidget || diff.servicesInfoWidget) {
    if (diff.servicesInfoWidget) {
      syncDashboardServiceAvailability();
    }
    scheduleSystemServicesWidgetRender();
  }

  if (diff.tailscaleWidget) {
    renderTailscaleWidget();
  }
}

export async function onPageMount() {
  onPageUnmount();
  expandedRoutingSections.clear();
  for (const code of loadStringSetFromStorage(EXPANDED_ROUTING_SECTIONS_KEY)) {
    expandedRoutingSections.add(code);
  }
  collapsedSourceGroups.clear();
  for (const key of loadStringSetFromStorage(COLLAPSED_SOURCE_GROUPS_KEY)) {
    collapsedSourceGroups.add(key);
  }

  dashboardMounted = true;
  dashboardMountId += 1;
  const mountId = dashboardMountId;
  const hasRuntimeSnapshot = Boolean(getCachedRuntimeUiState());

  installPrivacyModeHotkey();
  if (
    !privacyListenerBound &&
    typeof window !== 'undefined' &&
    typeof window.addEventListener === 'function'
  ) {
    privacyListenerBound = true;
    window.addEventListener(PRIVACY_MODE_CHANGED_EVENT, () => {
      if (dashboardMounted) {
        scheduleSystemServicesWidgetRender();
        refreshAllNodeExitCountryDomCells();
      }
    });
  }
  const initialActiveNode = getPrimaryActiveOutboundTag(
    store.get().sectionsWidget.data || [],
  );
  void exitCountryController.fetchExitCountry({
    refresh: false,
    node: initialActiveNode || undefined,
  });

  applyDashboardLayoutToDom();
  if (!layoutChangesUnsubscribe) {
    layoutChangesUnsubscribe = subscribeDashboardLayoutChanges(() => {
      if (!dashboardMounted) return;
      applyDashboardLayoutToDom();
      void renderSectionsWidget();
      void renderSectionDashboardWidgets();
      void renderSystemServicesWidget();
      renderConnectionsWidget();
      renderInboundServersDashboardWidget({
        rawConnections: lastRawConnections,
        hostnames: cachedHostnames,
      });
      void renderAdblockDashboardWidget();
    });
  }
  store.subscribe(onStoreUpdate);
  startActionStateWatcher();
  void renderSectionsWidget();
  void renderConnectionsWidget();
  void renderBandwidthWidget();
  void renderTrafficTotalWidget();
  void renderSystemInfoWidget();
  void renderServicesInfoWidget();
  void renderTailscaleWidget();
  renderInboundServersDashboardWidget({
    rawConnections: lastRawConnections,
    hostnames: cachedHostnames,
  });
  void renderAdblockDashboardWidget();
  syncDashboardServiceAvailability();
  if (hasEnabledNativeTailscaleServer()) {
    void fetchTailscalePeers();
  }

  void refreshRuntimeUiState({ force: true }).then((uiState) => {
    if (!dashboardMounted || mountId !== dashboardMountId) {
      return;
    }
    if (!uiState && !hasRuntimeSnapshot) {
      void fetchServicesInfo();
      if (hasEnabledNativeTailscaleServer()) {
        void fetchTailscalePeers();
      }
    }
  });
}

export function onPageUnmount() {
  dashboardMounted = false;
  dashboardMountId += 1;
  dashboardVisibilityPaused = false;
  movingPolicySections = false;
  exitCountryController.reset();
  nodeExitCountryController.reset();

  directSocketsFailed = false;
  trafficRatesState = createInitialTrafficRatesState();
  activeTempOverrides = [];

  if (sectionWidgetsRenderFrame !== null) {
    if (typeof cancelAnimationFrame !== 'undefined') {
      cancelAnimationFrame(sectionWidgetsRenderFrame);
    }
    sectionWidgetsRenderFrame = null;
  }
  if (sectionWidgetsRenderTimer !== null) {
    clearTimeout(sectionWidgetsRenderTimer);
    sectionWidgetsRenderTimer = null;
  }
  if (systemServicesRenderFrame !== null) {
    if (typeof cancelAnimationFrame !== 'undefined') {
      cancelAnimationFrame(systemServicesRenderFrame);
    }
    systemServicesRenderFrame = null;
  }
  if (systemServicesRenderTimer !== null) {
    clearTimeout(systemServicesRenderTimer);
    systemServicesRenderTimer = null;
  }
  if (connectionsRenderFrame !== null) {
    if (typeof cancelAnimationFrame !== 'undefined') {
      cancelAnimationFrame(connectionsRenderFrame);
    }
    connectionsRenderFrame = null;
  }
  if (connectionsRenderTimer !== null) {
    clearTimeout(connectionsRenderTimer);
    connectionsRenderTimer = null;
  }
  if (connectionsHoverDeferredTimer !== null) {
    clearTimeout(connectionsHoverDeferredTimer);
    connectionsHoverDeferredTimer = null;
  }
  connectionsWidgetHovered = false;
  if (sectionsRenderFrame !== null) {
    if (typeof cancelAnimationFrame !== 'undefined') {
      cancelAnimationFrame(sectionsRenderFrame);
    }
    sectionsRenderFrame = null;
  }
  if (sectionsRenderTimer !== null) {
    clearTimeout(sectionsRenderTimer);
    sectionsRenderTimer = null;
  }

  if (layoutChangesUnsubscribe) {
    layoutChangesUnsubscribe();
    layoutChangesUnsubscribe = null;
  }
  stopServerTabLifecycle();
  stopDashboardDataUpdates();
  stopActionStateWatcher();
  sectionsRefreshQueued = false;
  sectionsRefreshPromise = null;
  probedPriorityMemberTags.clear();
  warmingPriorityLatencies = false;
  store.unsubscribe(onStoreUpdate);
  store.reset(['bandwidthWidget', 'trafficTotalWidget', 'systemInfoWidget']);
}

let layoutChangesUnsubscribe: (() => void) | null = null;
let dashboardLifecycleRegistered = false;
let dashboardControllerInitialized = false;

function registerLifecycleListeners() {
  if (dashboardLifecycleRegistered) {
    return;
  }

  dashboardLifecycleRegistered = true;

  store.subscribe((next, prev, diff) => {
    if (
      diff.tabService &&
      next.tabService.current !== prev.tabService.current
    ) {
      logger.debug(
        '[DASHBOARD]',
        'active tab diff event, active tab:',
        diff.tabService.current,
      );
      const isDashboardVisible = next.tabService.current === 'dashboard';

      if (isDashboardVisible) {
        logger.debug(
          '[DASHBOARD]',
          'registerLifecycleListeners',
          'onPageMount',
        );
        return onPageMount();
      }

      if (!isDashboardVisible) {
        logger.debug(
          '[DASHBOARD]',
          'registerLifecycleListeners',
          'onPageUnmount',
        );
        return onPageUnmount();
      }
    }
  });
}

export async function initController(): Promise<void> {
  if (dashboardControllerInitialized) {
    return;
  }

  dashboardControllerInitialized = true;

  onMount('dashboard-status')
    .then(() => {
      logger.debug('[DASHBOARD]', 'initController', 'onMount');
      registerLifecycleListeners();
      if (
        store.get().tabService.current === 'dashboard' ||
        isActiveLuciTab('dashboard')
      ) {
        return onPageMount();
      }
    })
    .catch((error) => {
      logger.error('[DASHBOARD]', 'initController failed', error);
    });
}
