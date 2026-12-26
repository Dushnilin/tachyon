// @ts-nocheck
/* eslint-disable */
import { canUseDirectClashApi, getClashWsUrl, onMount } from '../../../helpers';
import { getCorePanelWsUrl } from '../../../helpers/getCorePanelWsUrl';
import { tr } from '../../helpers/i18n';
import { hasEditionFeature } from '../../helpers/edition';
import { isActiveLuciTab } from '../../helpers/isActiveLuciTab';
import { showToast } from '../../../helpers/showToast';
import {
  renderPauseIcon24,
  renderPlayIcon24,
  renderSearchIcon24,
  renderXIcon24,
} from '../../../icons';
import { CustomTachyonMethods, TachyonShellMethods } from '../../methods';
import { getClashApiSecret } from '../../methods/custom/getClashApiSecret';
import { logger, socket, store, StoreType } from '../../services';
import {
  getCachedRuntimeUiState,
  refreshRuntimeUiState,
  subscribeRuntimeUiState,
} from '../../services/runtimeUiState.service';
import {
  getServiceAvailability,
  type ServiceAvailability,
} from '../../helpers/serviceAvailability';
import { createDnsBlockStatsController } from './dnsBlockStatsPanel';
import {
  type MonitoringTabId,
  type ConnectionSourceFilter,
  type ClashConnection,
  type LocalDeviceChoices,
  type ClashConnectionsPayload,
  type MonitoredConnection,
  normalizeConnectionsPayload,
  getConnectionDataSource,
  mergeCoreAndConntrackConnections,
  isExcludedRoutingName,
  isInternalOrRouterConnection,
  buildRouteDisplayNames,
  getRouteDisplayNameByTag,
  getRouteSections,
  hasExplicitDirectSection,
  shouldShowRouterConnections,
  isDirectOrDnsCoreRoute,
  getRoute,
  getRouteTooltip,
  getSelectedNodeLabel,
  getConnectionInterceptionMode,
  formatMatchedRuleSummary,
  getNetwork,
  getTargetCellParts,
  getSourceCellParts,
  getDeviceFilterLabel,
  getConnectionSourceIp,
  sortConnections,
  filterVisibleConnections,
  formatConnectionDuration,
  formatBytes,
} from './filters';
import { handleMonitoringValueCopy } from './clipboard';
import { normalizeString, parseStartedAt } from './formatters';
import { subscribeDashboardLayoutChanges } from '../dashboard/dashboardLayout';
import { nextPollDelayMs } from '../../helpers/adaptivePoll';

interface MonitoringControllerDependencies {
  loadLocalDeviceChoices?: () => Promise<LocalDeviceChoices>;
}

export const RENDER_INTERVAL_MS = 1000;
const CONNECTIONS_RPC_POLL_INTERVAL_MS = 3000;
const CLOSED_CONNECTION_LIMIT = 300;
const DEFAULT_VISIBLE_ROWS_LIMIT = 250;
const HTTP_CONNECTIONS_TIMEOUT_MS = 9000;
const UBUS_TRUNCATION_BYTE_THRESHOLD = 52_000;
const TRUNCATED_GRACE_MS = 12_000;
const ALL_FILTER_VALUE = 'all';
const DESYNC_DOMAINS_POLL_INTERVAL_MS = 6000;

interface DesyncDomainStrategyEntry {
  host: string;
  tier: number;
  recipe_id: number;
  mode: string;
  recipe_label: string;
  verified_32k: boolean;
  consecutive_fails: number;
  banned_mask: number;
  transport_class?: string;
}

const desyncDomainStrategyMap = new Map<string, DesyncDomainStrategyEntry>();
let desyncRouteTransportClass = '';
let lastDesyncDomainsFetchAt = 0;
let fetchingDesyncDomains = false;

function lookupDesyncDomainStrategy(
  host: string,
): DesyncDomainStrategyEntry | null {
  const clean = String(host || '')
    .trim()
    .replace(/:\d+$/, '')
    .toLowerCase();
  if (!clean || desyncDomainStrategyMap.size === 0) return null;
  const exact = desyncDomainStrategyMap.get(clean);
  if (exact) return exact;
  const parts = clean.split('.');
  for (let i = 1; i <= parts.length - 2; i++) {
    const parent = parts.slice(i).join('.');
    const hit = desyncDomainStrategyMap.get(parent);
    if (hit) return hit;
  }
  return null;
}

async function refreshDesyncDomainStrategiesIfStale() {
  if (
    typeof fetch !== 'function' ||
    fetchingDesyncDomains ||
    !monitoringMounted ||
    serviceAvailability !== 'running'
  ) {
    return;
  }
  const now = Date.now();
  if (now - lastDesyncDomainsFetchAt < DESYNC_DOMAINS_POLL_INTERVAL_MS) {
    return;
  }
  fetchingDesyncDomains = true;
  lastDesyncDomainsFetchAt = now;
  try {
    const res = await fetch('/api/diagnostics/desync/domains', {
      method: 'GET',
      credentials: 'same-origin',
      cache: 'no-store',
    });
    if (!res.ok) return;
    const data = (await res.json().catch(() => null)) as {
      ok?: boolean;
      profile?: { transport_class?: string };
      domains?: DesyncDomainStrategyEntry[];
    } | null;
    if (!data) return;
    if (typeof data.profile?.transport_class === 'string') {
      desyncRouteTransportClass = data.profile.transport_class;
    }
    if (Array.isArray(data.domains)) {
      desyncDomainStrategyMap.clear();
      for (const item of data.domains) {
        const key = String(item?.host || '')
          .trim()
          .toLowerCase();
        if (!key) continue;
        desyncDomainStrategyMap.set(key, {
          ...item,
          transport_class: desyncRouteTransportClass,
        });
      }
    }
  } catch {
    // Graceful degradation when core API is unavailable
  } finally {
    fetchingDesyncDomains = false;
  }
}

let dependencies: MonitoringControllerDependencies = {};
let monitoringMounted = false;
let monitoringMountId = 0;
let monitoringLifecycleRegistered = false;
let monitoringControllerInitialized = false;
let blockedTotalCount = 0;
let lastConnectionsPayloadTruncated = false;
let lastHttpConnectionsAvailable: boolean | null = null;
let visibleRowsLimit = DEFAULT_VISIBLE_ROWS_LIMIT;
const dnsBlockStatsController = createDnsBlockStatsController(undefined, {
  isPanelActive: () => monitoringMounted && activeTab === 'blocked',
  onError: (msg) => {
    showToast(
      msg ||
        tr('Не удалось очистить статистику DNS', 'Failed to clear DNS stats'),
      'error',
    );
  },
  onData: (data) => {
    blockedTotalCount = data.total_blocked || 0;
    const blockedButton = document.getElementById(
      'monitoring-tab-blocked',
    ) as HTMLButtonElement | null;
    if (blockedButton) {
      blockedButton.replaceChildren(
        ...renderTabButtonContent(
          tr('Заблокированные', 'Blocked'),
          blockedTotalCount,
        ),
      );
    }
  },
});
let serviceStateUnsubscribe: (() => void) | null = null;
let layoutChangeUnsubscribe: (() => void) | null = null;
let renderTimer: ReturnType<typeof setInterval> | null = null;
let connectionsPollTimer: ReturnType<typeof setInterval> | null = null;
let lastConnectionsPollAt = 0;
let lastConnectionsPollMs = 0;
let connectionsSocketUrl = '';
// Unsubscribe by callback identity, never by URL: monitoring and dashboard
// both listen on the same /connections URL, and socket.disconnect(url) wiped
// the whole listener set for it - taking the dashboard's subscription with it.
// Holding the exact refs handed to socket.subscribe() lets the stop and error
// paths drop only this tab's handler; the manager closes the socket itself once
// the last listener for the URL is gone.
let connectionsSocketSubscription: {
  listener: Parameters<typeof socket.subscribe>[1];
  onError: Parameters<typeof socket.subscribe>[2];
} | null = null;

function unsubscribeConnectionsSocket() {
  if (connectionsSocketSubscription && connectionsSocketUrl) {
    socket.unsubscribe(
      connectionsSocketUrl,
      connectionsSocketSubscription.listener,
      connectionsSocketSubscription.onError,
    );
  }
  connectionsSocketSubscription = null;
}

// Same signature as socket.subscribe(), so the call site stays unchanged apart
// from the name: what matters is that the callbacks are remembered here.
function trackConnectionsSocketSubscription(
  url: string,
  listener: Parameters<typeof socket.subscribe>[1],
  onError: Parameters<typeof socket.subscribe>[2],
) {
  connectionsSocketSubscription = { listener, onError };
  socket.subscribe(url, listener, onError);
}
let directConnectionsSocketFailedAt = 0;
const DIRECT_SOCKET_COOLDOWN_MS = 60_000;

function resolveMonitoringConnectionsWsUrl(clashApiSecret = ''): string {
  if (canUseDirectClashApi()) {
    return `${getClashWsUrl()}/connections?token=${clashApiSecret}`;
  }
  if (typeof WebSocket === 'undefined') {
    return '';
  }
  return typeof getCorePanelWsUrl === 'function'
    ? getCorePanelWsUrl('connections')
    : '';
}

function canUseConnectionsSocket(): boolean {
  if (
    Date.now() - directConnectionsSocketFailedAt <
    DIRECT_SOCKET_COOLDOWN_MS
  ) {
    return false;
  }
  return canUseDirectClashApi() || Boolean(resolveMonitoringConnectionsWsUrl());
}
let connectionsUpdatesId = 0;
let renderSkippedForSelection = false;
let pendingConnectionsPayload: ClashConnectionsPayload | null = null;
let pollingConnections = false;
let pollingConntrackSupplement = false;
let lastConntrackPollAt = 0;
let lastConntrackPollMs = 0;
let conntrackSupplementTimer: ReturnType<typeof setInterval> | null = null;
let latestConntrackConnections: ClashConnection[] = [];
let latestCoreConnections: ClashConnection[] = [];
let conntrackLoaded = false;

let activeTab: MonitoringTabId = 'active';
let selectedDataSourceFilter: ConnectionSourceFilter = 'all';
const selectedDeviceFilters = new Set<string>();
const selectedRouteFilters = new Set<string>();
const selectedNetworkFilters = new Set<string>();
let openDropdownId: 'device' | 'route' | null = null;
let searchQuery = '';
let sourceIpFilter = '';
let destinationFilter = '';
let localDeviceChoices: LocalDeviceChoices = {};
let lastDeviceFilterSignature = '';
let lastRouteFilterSignature = '';
let lastControlsSignature = '';
let lastDataSourceFilterSignature = '';
let loading = true;
let failed = false;
let closingAll = false;
let monitoringPaused = false;
let monitoringPausedAt: number | null = null;
let serviceAvailability: ServiceAvailability = 'loading';

const activeConnections = new Map<string, MonitoredConnection>();
const closedConnections = new Map<string, MonitoredConnection>();
const closingConnectionIds = new Set<string>();

function getRouteBadgeModifier(route: string): string {
  const routeLower = (route || '').toLowerCase();
  if (
    routeLower.includes('block') ||
    routeLower.includes('drop') ||
    routeLower.includes('reject')
  ) {
    return 'tachyon_monitoring-page__route--block';
  }
  if (routeLower.includes('dpi') || routeLower.includes('desync')) {
    return 'tachyon_monitoring-page__route--dpi';
  }
  if (
    routeLower.includes('direct') ||
    routeLower.includes('wan') ||
    routeLower.includes('bypass')
  ) {
    return 'tachyon_monitoring-page__route--direct';
  }
  if (
    routeLower.includes('proxy') ||
    routeLower.includes('vpn') ||
    routeLower.includes('vless') ||
    routeLower.includes('hysteria2') ||
    routeLower.includes('tuic') ||
    routeLower.includes('shadowsocks') ||
    routeLower.includes('trojan') ||
    routeLower.includes('wireguard') ||
    routeLower.includes('warp')
  ) {
    return 'tachyon_monitoring-page__route--proxy';
  }
  return '';
}

function getLocalDeviceFilterLabel(ip: string): string {
  const allConnections = [
    ...Array.from(activeConnections.values()),
    ...Array.from(closedConnections.values()),
  ];
  return getDeviceFilterLabel(ip, allConnections, localDeviceChoices);
}

function getLocalSourceCellParts(connection: MonitoredConnection) {
  return getSourceCellParts(connection, [], localDeviceChoices);
}

function getCurrentTabConnections(): MonitoredConnection[] {
  const all = Array.from(
    (activeTab === 'active' ? activeConnections : closedConnections).values(),
  );
  if (selectedDataSourceFilter === 'all') {
    return all;
  }
  if (selectedDataSourceFilter === 'core' && !hasExplicitDirectSection()) {
    return all.filter(
      (c) =>
        (c.dataSource || getConnectionDataSource(c)) === 'core' &&
        !isDirectOrDnsCoreRoute(getRoute(c)),
    );
  }
  return all.filter(
    (c) =>
      (c.dataSource || getConnectionDataSource(c)) === selectedDataSourceFilter,
  );
}

function getVisibleConnections(): MonitoredConnection[] {
  return filterVisibleConnections({
    dataSourceFilter: selectedDataSourceFilter,
    deviceFilters: selectedDeviceFilters,
    routeFilters: selectedRouteFilters,
    networkFilters: selectedNetworkFilters,
    sourceIpFilter,
    destinationFilter,
    hideUnmatchedDirectInCore: !hasExplicitDirectSection(),
    hideInternalRouterConnections: !shouldShowRouterConnections(),
    searchQuery,
    tab: activeTab,
    activeConnections: Array.from(activeConnections.values()),
    closedConnections: Array.from(closedConnections.values()),
    localDeviceChoices,
    allFilterValue: ALL_FILTER_VALUE,
    pausedAt: monitoringPausedAt,
  });
}

function setDataSourceFilter(next: ConnectionSourceFilter) {
  if (selectedDataSourceFilter === next) {
    return;
  }
  selectedDataSourceFilter = next;
  if (next === 'conntrack' || next === 'all') {
    void pollConntrackSupplement();
  }
  renderControls();
  renderConnections();
}

function moveConnectionToClosed(connection: MonitoredConnection, now: number) {
  closedConnections.set(connection.id, {
    ...connection,
    closedAt: now,
    lastSeenAt: now,
  });
}

function trimClosedConnections() {
  const sorted = sortConnections(
    Array.from(closedConnections.values()),
    'closed',
  );

  sorted.slice(CLOSED_CONNECTION_LIMIT).forEach((connection) => {
    closedConnections.delete(connection.id);
  });
}

function applyCoreAndConntrackSnapshot(
  clash: ClashConnectionsPayload,
  conntrack: ClashConnection[] | null,
) {
  if (conntrack !== null) {
    conntrackLoaded = true;
    latestConntrackConnections = conntrack;
  }
  applyConnectionsPayload(clash);
}

function applyConnectionsPayload(payload: ClashConnectionsPayload) {
  if (monitoringPaused) {
    pendingConnectionsPayload = payload;
    return;
  }

  const mountId = monitoringMountId;
  const now = Date.now();
  const incomingIds = new Set<string>();
  const baseConnectionsRaw = Array.isArray(payload.connections)
    ? payload.connections
    : [];
  const baseConnections = shouldShowRouterConnections()
    ? baseConnectionsRaw
    : baseConnectionsRaw.filter((c) => !isInternalOrRouterConnection(c));
  latestCoreConnections = baseConnections;
  const rawConnections =
    latestConntrackConnections.length > 0
      ? mergeCoreAndConntrackConnections(
          baseConnections,
          latestConntrackConnections,
        )
      : baseConnections;

  rawConnections.forEach((rawConnection) => {
    const id = normalizeString(rawConnection.id);
    if (!id) {
      return;
    }

    incomingIds.add(id);
    closedConnections.delete(id);
    const prev = activeConnections.get(id);
    const startedAtMs =
      prev && prev.start === rawConnection.start && prev.startedAtMs != null
        ? prev.startedAtMs
        : parseStartedAt({ start: rawConnection.start, lastSeenAt: now });
    activeConnections.set(id, {
      ...rawConnection,
      dataSource: getConnectionDataSource(rawConnection),
      id,
      lastSeenAt: now,
      startedAtMs,
    });
  });

  Array.from(activeConnections.entries()).forEach(([id, connection]) => {
    if (!incomingIds.has(id)) {
      if (
        lastConnectionsPayloadTruncated &&
        getConnectionDataSource(connection) === 'core' &&
        now - connection.lastSeenAt < TRUNCATED_GRACE_MS
      ) {
        return;
      }
      activeConnections.delete(id);
      moveConnectionToClosed(connection, now);
    }
  });

  trimClosedConnections();
  loading = false;
  failed = false;

  if (monitoringMounted && mountId === monitoringMountId) {
    renderControls();
    renderConnections();
  }
}

function setTab(tab: MonitoringTabId) {
  if (activeTab === tab) {
    return;
  }

  activeTab = tab;
  visibleRowsLimit = DEFAULT_VISIBLE_ROWS_LIMIT;
  renderControls();
  if (tab === 'blocked' && hasEditionFeature('adguard_hosts')) {
    void dnsBlockStatsController.refresh();
  }
  renderConnections();
}

function getKnownSourceIps(): string[] {
  const ips = new Set<string>();

  activeConnections.forEach((connection) => {
    const ip = getConnectionSourceIp(connection);
    if (ip) {
      ips.add(ip);
    }
  });

  closedConnections.forEach((connection) => {
    const ip = getConnectionSourceIp(connection);
    if (ip) {
      ips.add(ip);
    }
  });

  const labelsByIp = new Map<string, string>();
  ips.forEach((ip) => {
    labelsByIp.set(ip, getLocalDeviceFilterLabel(ip));
  });

  return Array.from(ips).sort((a, b) => {
    const byLabel = (labelsByIp.get(a) || a).localeCompare(
      labelsByIp.get(b) || b,
    );
    return byLabel || a.localeCompare(b);
  });
}

function isFilterableRouteName(name: string): boolean {
  const normalized = normalizeString(name);
  if (!normalized || normalized === '-') return false;
  const lower = normalized.toLowerCase();
  if (lower === 'direct') return true;
  const sections = getRouteSections();
  if (sections.length > 0) {
    return sections.some(
      (s) => normalizeString(s.displayName).toLowerCase() === lower,
    );
  }
  return !isExcludedRoutingName(normalized);
}

function getAvailableRoutes(): string[] {
  const uniqueRoutes = new Set<string>();
  const sections = getRouteSections();

  sections.forEach(({ displayName }) => {
    if (displayName) uniqueRoutes.add(displayName);
  });

  let hasDirectConnection = false;
  const collectConnectionRoute = (connection: MonitoredConnection) => {
    const route = getRoute(connection);
    if (!route || route === '-') return;
    if (route.toLowerCase() === 'direct') {
      hasDirectConnection = true;
      return;
    }
    if (sections.length === 0 && isFilterableRouteName(route)) {
      uniqueRoutes.add(route);
    }
  };

  activeConnections.forEach(collectConnectionRoute);
  closedConnections.forEach(collectConnectionRoute);

  if (
    hasExplicitDirectSection() ||
    (hasDirectConnection && selectedDataSourceFilter !== 'core')
  ) {
    uniqueRoutes.add('direct');
  }

  selectedRouteFilters.forEach((route) => {
    if (route && route !== '-' && isFilterableRouteName(route)) {
      uniqueRoutes.add(route);
    }
  });

  return Array.from(uniqueRoutes)
    .filter((name) => isFilterableRouteName(name))
    .sort((a, b) => {
      const aDirect = a.toLowerCase() === 'direct';
      const bDirect = b.toLowerCase() === 'direct';
      if (aDirect !== bDirect) return aDirect ? 1 : -1;
      return a.localeCompare(b);
    });
}

function getRouteConnectionCounts(): Map<string, number> {
  const counts = new Map<string, number>();
  getCurrentTabConnections().forEach((connection) => {
    const route = getRoute(connection);
    if (route && route !== '-') {
      counts.set(route, (counts.get(route) || 0) + 1);
    }
  });
  return counts;
}

function getDeviceConnectionCounts(): Map<string, number> {
  const counts = new Map<string, number>();
  getCurrentTabConnections().forEach((connection) => {
    const ip = getConnectionSourceIp(connection);
    if (ip) {
      counts.set(ip, (counts.get(ip) || 0) + 1);
    }
  });
  return counts;
}

function getNetworkConnectionCounts(): Map<string, number> {
  const counts = new Map<string, number>();
  getCurrentTabConnections().forEach((connection) => {
    const net = (getNetwork(connection) || '').toLowerCase();
    if (net) {
      counts.set(net, (counts.get(net) || 0) + 1);
    }
  });
  return counts;
}

function setDropdownOpen(target: 'device' | 'route' | null) {
  openDropdownId = target;

  const deviceWrap = document.getElementById('monitoring-device-filter-wrap');
  const deviceTrigger = document.getElementById(
    'monitoring-device-filter-trigger',
  );
  const deviceMenu = document.getElementById('monitoring-device-filter-menu');

  const routeWrap = document.getElementById('monitoring-route-filter-wrap');
  const routeTrigger = document.getElementById(
    'monitoring-route-filter-trigger',
  );
  const routeMenu = document.getElementById('monitoring-route-filter-menu');

  const isDeviceOpen = target === 'device';
  const isRouteOpen = target === 'route';

  if (deviceWrap) {
    deviceWrap.classList.toggle(
      'tachyon_monitoring-page__multiselect--open',
      isDeviceOpen,
    );
  }
  if (deviceTrigger) {
    deviceTrigger.setAttribute('aria-expanded', String(isDeviceOpen));
  }
  if (deviceMenu) {
    deviceMenu.hidden = !isDeviceOpen;
    if (isDeviceOpen) {
      deviceMenu.removeAttribute('hidden');
    } else {
      deviceMenu.setAttribute('hidden', '');
    }
  }

  if (routeWrap) {
    routeWrap.classList.toggle(
      'tachyon_monitoring-page__multiselect--open',
      isRouteOpen,
    );
  }
  if (routeTrigger) {
    routeTrigger.setAttribute('aria-expanded', String(isRouteOpen));
  }
  if (routeMenu) {
    routeMenu.hidden = !isRouteOpen;
    if (isRouteOpen) {
      routeMenu.removeAttribute('hidden');
    } else {
      routeMenu.setAttribute('hidden', '');
    }
  }
}

function updateFilterCountsInContainer(
  container: HTMLElement,
  counts: Map<string, number>,
) {
  container
    .querySelectorAll<HTMLElement>('[data-filter-count]')
    .forEach((badge) => {
      const key = badge.getAttribute('data-filter-count') || '';
      const count = counts.get(key) || 0;
      const nextText = String(count);
      if (badge.textContent !== nextText) {
        badge.textContent = nextText;
      }
    });
}

function renderRouteFilterOptions() {
  const menu = document.getElementById('monitoring-route-filter-menu');
  const labelEl = document.getElementById('monitoring-route-filter-label');
  const trigger = document.getElementById(
    'monitoring-route-filter-trigger',
  ) as HTMLButtonElement | null;
  if (!menu || !labelEl) return;

  const routes = getAvailableRoutes();
  const routeCounts = getRouteConnectionCounts();

  if (selectedRouteFilters.size === 0) {
    labelEl.textContent = _('All Routes');
  } else if (selectedRouteFilters.size === 1) {
    labelEl.textContent = Array.from(selectedRouteFilters)[0];
  } else {
    labelEl.textContent = `${_('Routes')}: ${selectedRouteFilters.size}`;
  }

  if (trigger) {
    trigger.classList.toggle(
      'tachyon_monitoring-page__multiselect-trigger--active',
      selectedRouteFilters.size > 0,
    );
    trigger.disabled =
      serviceAvailability === 'stopped' && selectedDataSourceFilter === 'core';
  }

  const signature = [
    Array.from(selectedRouteFilters).sort().join(','),
    ...routes,
  ].join('|');

  if (signature === lastRouteFilterSignature) {
    updateFilterCountsInContainer(menu, routeCounts);
    return;
  }

  lastRouteFilterSignature = signature;

  const allChecked = selectedRouteFilters.size === 0;
  const header = E('div', { class: 'tachyon_monitoring-page__menu-header' }, [
    E('label', { class: 'tachyon_monitoring-page__check-all' }, [
      E('input', {
        type: 'checkbox',
        class: 'tachyon_monitoring-page__checkbox',
        ...(allChecked ? { checked: true } : {}),
        change: () => {
          selectedRouteFilters.clear();
          lastRouteFilterSignature = '';
          renderControls();
          renderConnections();
        },
      }),
      E('span', {}, _('All Routes')),
    ]),
    ...(selectedRouteFilters.size > 0
      ? [
          E(
            'button',
            {
              type: 'button',
              class: 'tachyon_monitoring-page__menu-reset',
              click: (e: MouseEvent) => {
                e.stopPropagation();
                selectedRouteFilters.clear();
                lastRouteFilterSignature = '';
                renderControls();
                renderConnections();
              },
            },
            _('Reset'),
          ),
        ]
      : []),
  ]);

  const items =
    routes.length > 0
      ? routes.map((routeName) => {
          const isChecked = selectedRouteFilters.has(routeName);
          const count = routeCounts.get(routeName) || 0;
          const badgeModifier = getRouteBadgeModifier(routeName);
          const badgeClass = ['tachyon_monitoring-page__route', badgeModifier]
            .filter(Boolean)
            .join(' ');
          const countBadge = E(
            'span',
            { class: 'tachyon_monitoring-page__check-count' },
            String(count),
          );
          countBadge.setAttribute('data-filter-count', routeName);

          return E(
            'label',
            {
              class: `tachyon_monitoring-page__check-item${
                isChecked ? ' tachyon_monitoring-page__check-item--checked' : ''
              }`,
            },
            [
              E('input', {
                type: 'checkbox',
                class: 'tachyon_monitoring-page__checkbox',
                value: routeName,
                ...(isChecked ? { checked: true } : {}),
                change: (e: Event) => {
                  const target = e.target as HTMLInputElement;
                  if (target.checked) {
                    selectedRouteFilters.add(routeName);
                  } else {
                    selectedRouteFilters.delete(routeName);
                  }
                  lastRouteFilterSignature = '';
                  renderControls();
                  renderConnections();
                },
              }),
              E(
                'span',
                { class: 'tachyon_monitoring-page__check-label' },
                E('span', { class: badgeClass }, routeName),
              ),
              countBadge,
            ],
          );
        })
      : [
          E(
            'div',
            { class: 'tachyon_monitoring-page__menu-empty' },
            _('No routes'),
          ),
        ];

  menu.replaceChildren(
    header,
    E('div', { class: 'tachyon_monitoring-page__menu-list' }, items),
  );
}

function renderDeviceFilterOptions() {
  const menu = document.getElementById('monitoring-device-filter-menu');
  const labelEl = document.getElementById('monitoring-device-filter-label');
  const trigger = document.getElementById(
    'monitoring-device-filter-trigger',
  ) as HTMLButtonElement | null;

  if (!menu || !labelEl) {
    return;
  }

  const sourceIps = getKnownSourceIps();
  selectedDeviceFilters.forEach((ip) => {
    if (ip && !sourceIps.includes(ip)) {
      sourceIps.push(ip);
    }
  });
  const deviceCounts = getDeviceConnectionCounts();

  if (selectedDeviceFilters.size === 0) {
    labelEl.textContent = _('All sources');
  } else if (selectedDeviceFilters.size === 1) {
    const onlyIp = Array.from(selectedDeviceFilters)[0];
    labelEl.textContent = getLocalDeviceFilterLabel(onlyIp);
  } else {
    labelEl.textContent = `${_('Source')}: ${selectedDeviceFilters.size}`;
  }

  if (trigger) {
    trigger.classList.toggle(
      'tachyon_monitoring-page__multiselect-trigger--active',
      selectedDeviceFilters.size > 0,
    );
    trigger.disabled =
      serviceAvailability === 'stopped' && selectedDataSourceFilter === 'core';
  }

  const signature = [
    Array.from(selectedDeviceFilters).sort().join(','),
    ...sourceIps.map((ip) => `${ip}:${getLocalDeviceFilterLabel(ip)}`),
  ].join('|');

  if (signature === lastDeviceFilterSignature) {
    updateFilterCountsInContainer(menu, deviceCounts);
    return;
  }

  lastDeviceFilterSignature = signature;

  const allChecked = selectedDeviceFilters.size === 0;
  const header = E('div', { class: 'tachyon_monitoring-page__menu-header' }, [
    E('label', { class: 'tachyon_monitoring-page__check-all' }, [
      E('input', {
        type: 'checkbox',
        class: 'tachyon_monitoring-page__checkbox',
        ...(allChecked ? { checked: true } : {}),
        change: () => {
          selectedDeviceFilters.clear();
          lastDeviceFilterSignature = '';
          renderControls();
          renderConnections();
        },
      }),
      E('span', {}, _('All sources')),
    ]),
    ...(selectedDeviceFilters.size > 0
      ? [
          E(
            'button',
            {
              type: 'button',
              class: 'tachyon_monitoring-page__menu-reset',
              click: (e: MouseEvent) => {
                e.stopPropagation();
                selectedDeviceFilters.clear();
                lastDeviceFilterSignature = '';
                renderControls();
                renderConnections();
              },
            },
            _('Reset'),
          ),
        ]
      : []),
  ]);

  const items =
    sourceIps.length > 0
      ? sourceIps.map((ip) => {
          const isChecked = selectedDeviceFilters.has(ip);
          const count = deviceCounts.get(ip) || 0;
          const label = getLocalDeviceFilterLabel(ip);
          const countBadge = E(
            'span',
            { class: 'tachyon_monitoring-page__check-count' },
            String(count),
          );
          countBadge.setAttribute('data-filter-count', ip);

          return E(
            'label',
            {
              class: `tachyon_monitoring-page__check-item${
                isChecked ? ' tachyon_monitoring-page__check-item--checked' : ''
              }`,
            },
            [
              E('input', {
                type: 'checkbox',
                class: 'tachyon_monitoring-page__checkbox',
                value: ip,
                ...(isChecked ? { checked: true } : {}),
                change: (e: Event) => {
                  const target = e.target as HTMLInputElement;
                  if (target.checked) {
                    selectedDeviceFilters.add(ip);
                  } else {
                    selectedDeviceFilters.delete(ip);
                  }
                  lastDeviceFilterSignature = '';
                  renderControls();
                  renderConnections();
                },
              }),
              E(
                'span',
                {
                  class: 'tachyon_monitoring-page__check-label',
                  title: label,
                },
                label,
              ),
              countBadge,
            ],
          );
        })
      : [
          E(
            'div',
            { class: 'tachyon_monitoring-page__menu-empty' },
            _('No active connections'),
          ),
        ];

  menu.replaceChildren(
    header,
    E('div', { class: 'tachyon_monitoring-page__menu-list' }, items),
  );
}

function renderNetworkFilterControls() {
  const group = document.getElementById('monitoring-network-filters');
  if (!group) return;

  const netCounts = getNetworkConnectionCounts();
  const isStopped =
    serviceAvailability === 'stopped' && selectedDataSourceFilter === 'core';

  group
    .querySelectorAll<HTMLLabelElement>('.tachyon_monitoring-page__proto-chip')
    .forEach((chip) => {
      const input = chip.querySelector<HTMLInputElement>(
        'input[type="checkbox"]',
      );
      const proto = (input?.value || '').toLowerCase();
      const isChecked = selectedNetworkFilters.has(proto);
      chip.classList.toggle(
        'tachyon_monitoring-page__proto-chip--checked',
        isChecked,
      );
      if (input) {
        input.checked = isChecked;
        input.disabled = isStopped;
      }
      const count = netCounts.get(proto) || 0;
      let countEl = chip.querySelector<HTMLElement>(
        '.tachyon_monitoring-page__proto-count',
      );
      if (!countEl) {
        countEl = E(
          'span',
          { class: 'tachyon_monitoring-page__proto-count' },
          String(count),
        );
        chip.appendChild(countEl);
      } else if (countEl.textContent !== String(count)) {
        countEl.textContent = String(count);
      }
    });
}

function setButtonActive(button: HTMLElement | null, active: boolean) {
  if (!button) {
    return;
  }

  button.classList.toggle('tachyon_monitoring-page__tab--active', active);
}

function renderTabButtonContent(label: string, count: number | null) {
  return count === null
    ? [E('span', { class: 'tachyon_monitoring-page__tab-label' }, label)]
    : [
        E('span', { class: 'tachyon_monitoring-page__tab-label' }, label),
        E(
          'span',
          { class: 'tachyon_monitoring-page__tab-badge' },
          String(count),
        ),
      ];
}

function renderDataSourceFilterControls() {
  const allBtn = document.getElementById(
    'monitoring-datasource-all',
  ) as HTMLButtonElement | null;
  const coreBtn = document.getElementById(
    'monitoring-datasource-core',
  ) as HTMLButtonElement | null;
  const ctBtn = document.getElementById(
    'monitoring-datasource-conntrack',
  ) as HTMLButtonElement | null;

  const allTabList = Array.from(
    (activeTab === 'active' ? activeConnections : closedConnections).values(),
  );
  const allowDirectInCore = hasExplicitDirectSection();
  let coreCount = 0;
  let ctCount = 0;
  allTabList.forEach((c) => {
    if (getConnectionDataSource(c) === 'conntrack') {
      ctCount++;
    } else if (allowDirectInCore || !isDirectOrDnsCoreRoute(getRoute(c))) {
      coreCount++;
    }
  });
  const totalDisplayCount = allTabList.length;

  const signature = [
    activeTab,
    selectedDataSourceFilter,
    totalDisplayCount,
    coreCount,
    ctCount,
    conntrackLoaded ? '1' : '0',
    allowDirectInCore ? '1' : '0',
  ].join('|');

  if (signature !== lastDataSourceFilterSignature) {
    lastDataSourceFilterSignature = signature;

    if (allBtn) {
      allBtn.replaceChildren(
        ...renderTabButtonContent(_('All'), totalDisplayCount),
      );
    }
    if (coreBtn) {
      coreBtn.replaceChildren(
        ...renderTabButtonContent(_('Tachyon Core'), coreCount),
      );
    }
    if (ctBtn) {
      const ctBadgeCount =
        conntrackLoaded || ctCount > 0 || selectedDataSourceFilter !== 'core'
          ? ctCount
          : null;
      ctBtn.replaceChildren(
        ...renderTabButtonContent(_('Router Conntrack'), ctBadgeCount),
      );
    }
  }

  setButtonActive(allBtn, selectedDataSourceFilter === 'all');
  setButtonActive(coreBtn, selectedDataSourceFilter === 'core');
  setButtonActive(ctBtn, selectedDataSourceFilter === 'conntrack');
}

function renderControls() {
  const activeButton = document.getElementById(
    'monitoring-tab-active',
  ) as HTMLButtonElement | null;
  if (activeButton && !activeButton.onclick) {
    bindControls();
  }
  const closedButton = document.getElementById(
    'monitoring-tab-closed',
  ) as HTMLButtonElement | null;
  const blockedButton = document.getElementById(
    'monitoring-tab-blocked',
  ) as HTMLButtonElement | null;
  const closeAllButton = document.getElementById(
    'monitoring-close-all',
  ) as HTMLButtonElement | null;
  const closeFilteredButton = document.getElementById(
    'monitoring-close-filtered',
  ) as HTMLButtonElement | null;
  const traceButton = document.getElementById(
    'monitoring-device-trace',
  ) as HTMLButtonElement | null;
  const pauseToggleButton = document.getElementById(
    'monitoring-pause-toggle',
  ) as HTMLButtonElement | null;
  const isBlockedTab = activeTab === 'blocked';
  const isCoreOnlyStopped =
    serviceAvailability === 'stopped' && selectedDataSourceFilter === 'core';
  const hasActiveCoreConnections = Array.from(activeConnections.values()).some(
    (c) => getConnectionDataSource(c) === 'core',
  );
  const controlsSignature = [
    activeTab,
    activeConnections.size,
    closedConnections.size,
    blockedTotalCount,
    monitoringPaused ? '1' : '0',
    serviceAvailability,
    selectedDataSourceFilter,
    closingAll ? '1' : '0',
    hasActiveCoreConnections ? '1' : '0',
    isCoreOnlyStopped ? '1' : '0',
  ].join('|');
  const shouldRewriteControls = controlsSignature !== lastControlsSignature;

  if (shouldRewriteControls) {
    lastControlsSignature = controlsSignature;

    if (activeButton) {
      activeButton.replaceChildren(
        ...renderTabButtonContent(_('Active'), activeConnections.size),
      );
    }

    if (closedButton) {
      closedButton.replaceChildren(
        ...renderTabButtonContent(_('Closed'), closedConnections.size),
      );
    }

    if (blockedButton) {
      blockedButton.replaceChildren(
        ...renderTabButtonContent(
          tr('Заблокированные', 'Blocked'),
          blockedTotalCount,
        ),
      );
    }

    if (closeAllButton) {
      closeAllButton.replaceChildren(renderXIcon24());
    }

    if (pauseToggleButton) {
      pauseToggleButton.replaceChildren(
        monitoringPaused ? renderPlayIcon24() : renderPauseIcon24(),
      );
    }
  }

  if (activeButton) {
    activeButton.disabled = isCoreOnlyStopped;
  }

  if (closedButton) {
    closedButton.disabled = isCoreOnlyStopped;
  }

  if (blockedButton) {
    blockedButton.disabled = false;
  }

  setButtonActive(activeButton, activeTab === 'active');
  setButtonActive(closedButton, activeTab === 'closed');
  setButtonActive(blockedButton, isBlockedTab);

  document
    .querySelector('.tachyon_monitoring-page__filters')
    ?.classList.toggle(
      'tachyon_monitoring-page__filters--hidden',
      isBlockedTab,
    );
  document
    .querySelector('.tachyon_monitoring-page__actions')
    ?.classList.toggle(
      'tachyon_monitoring-page__actions--hidden',
      isBlockedTab,
    );
  document
    .getElementById('monitoring-connections')
    ?.classList.toggle('tachyon_monitoring-page__body--hidden', isBlockedTab);
  document
    .getElementById('monitoring-dns-block-stats')
    ?.classList.toggle(
      'tachyon_monitoring-page__dns-panel--hidden',
      !isBlockedTab,
    );

  if (closeAllButton) {
    closeAllButton.disabled =
      serviceAvailability === 'stopped' ||
      !hasActiveCoreConnections ||
      closingAll;
  }

  if (closeFilteredButton) {
    const hasFilter =
      selectedDeviceFilters.size > 0 ||
      selectedRouteFilters.size > 0 ||
      sourceIpFilter.trim().length > 0 ||
      searchQuery.trim().length > 0 ||
      destinationFilter.trim().length > 0;
    closeFilteredButton.disabled =
      serviceAvailability === 'stopped' ||
      !hasActiveCoreConnections ||
      !hasFilter ||
      closingAll;
  }

  if (traceButton) {
    traceButton.disabled = false;
  }

  if (pauseToggleButton) {
    const title = monitoringPaused ? _('Resume updates') : _('Pause updates');
    pauseToggleButton.title = title;
    pauseToggleButton.setAttribute('aria-label', title);
    pauseToggleButton.disabled = isCoreOnlyStopped;
    pauseToggleButton.classList.toggle(
      'tachyon_monitoring-page__icon-button--active',
      monitoringPaused,
    );
  }

  const searchIcon = document.querySelector(
    '.tachyon_monitoring-page__search-icon',
  );
  if (searchIcon && searchIcon.childNodes.length === 0) {
    searchIcon.replaceChildren(renderSearchIcon24());
  }

  renderDataSourceFilterControls();
  renderDeviceFilterOptions();
  renderRouteFilterOptions();
  renderNetworkFilterControls();

  const searchInput = document.getElementById(
    'monitoring-search',
  ) as HTMLInputElement | null;

  if (searchInput) {
    searchInput.disabled = isCoreOnlyStopped;
  }
}

function renderValue(value: string, className = '', customTitle?: string) {
  const text = value || '-';
  const tooltipText = customTitle || text;
  const element = E(
    'span',
    {
      class: ['tachyon_monitoring-page__value', className]
        .filter(Boolean)
        .join(' '),
      title: tooltipText,
    },
    text,
  );

  element.setAttribute('data-copy-value', text);
  if (customTitle && customTitle !== text) {
    element.setAttribute('data-rule-tooltip', customTitle);
  }

  return element;
}

function renderSourceValue(source: ReturnType<typeof getSourceCellParts>) {
  const fullText = source.copyValue || source.primary || '-';
  const title = [fullText, source.inbound].filter(Boolean).join('\n');

  if (!source.ip) {
    const element = E(
      'span',
      {
        class:
          'tachyon_monitoring-page__value tachyon_monitoring-page__source-value tachyon_monitoring-page__source-value--ip-only',
        title,
      },
      source.primary || '-',
    );

    element.setAttribute('data-copy-value', fullText);

    return element;
  }

  const element = E(
    'span',
    {
      class:
        'tachyon_monitoring-page__value tachyon_monitoring-page__source-value',
      title,
    },
    [
      E(
        'span',
        { class: 'tachyon_monitoring-page__source-name' },
        source.primary,
      ),
      E('span', { class: 'tachyon_monitoring-page__source-ip' }, source.ip),
    ],
  );

  element.setAttribute('data-copy-value', fullText);

  return element;
}

function renderTableCell(label: string, children: (Node | string)[]) {
  const cell = E('td', {}, children);
  cell.setAttribute('data-label', label);
  return cell;
}

function renderConnectionRow(connection: MonitoredConnection) {
  const target = getTargetCellParts(connection);
  const source = getLocalSourceCellParts(connection);
  const isClosing = closingConnectionIds.has(connection.id);
  const isConntrack = getConnectionDataSource(connection) === 'conntrack';
  const closeButton =
    activeTab === 'active' && !isConntrack
      ? E(
          'button',
          {
            class: 'btn cbi-button tachyon_monitoring-page__row-action',
            title: _('Close connection'),
            'aria-label': _('Close connection'),
            type: 'button',
            value: connection.id,
            ...(isClosing ? { disabled: true } : {}),
          },
          [renderXIcon24()],
        )
      : E('span', {}, '-');

  const network = getNetwork(connection);
  const networkLower = (network || '').toLowerCase();
  const networkClass =
    networkLower === 'tcp'
      ? 'tachyon_monitoring-page__network tachyon_monitoring-page__network--tcp'
      : networkLower === 'quic'
        ? 'tachyon_monitoring-page__network tachyon_monitoring-page__network--quic'
        : networkLower === 'udp'
          ? 'tachyon_monitoring-page__network tachyon_monitoring-page__network--udp'
          : 'tachyon_monitoring-page__network';

  const route = getRoute(connection);
  const routeModifier = getRouteBadgeModifier(route);
  const routeClass = ['tachyon_monitoring-page__route', routeModifier]
    .filter(Boolean)
    .join(' ');
  const rawRouteTooltip = getRouteTooltip(connection, route);
  const isDesyncRoute =
    route.toLowerCase().includes('desync') ||
    (Array.isArray(connection.chains) &&
      connection.chains.some((c) =>
        String(c).toLowerCase().includes('desync'),
      ));
  const dsEntry = isDesyncRoute
    ? lookupDesyncDomainStrategy(
        target.primary || connection.metadata?.host || '',
      )
    : null;
  const routeTooltip = dsEntry
    ? [
        rawRouteTooltip,
        `${tr('Стратегия Desync', 'Desync Strategy')}: ${dsEntry.recipe_label || dsEntry.mode || '-'}`,
        `${tr('Уровень подбора', 'Tier')}: L${dsEntry.tier} (${dsEntry.verified_32k ? tr('подтверждено 32 КБ', '32 KB verified') : `${tr('отказы', 'fails')}: ${dsEntry.consecutive_fails}`})`,
        dsEntry.transport_class
          ? `${tr('Профиль канала', 'Channel Profile')}: ${dsEntry.transport_class}`
          : '',
      ]
        .filter(Boolean)
        .join('\n')
    : rawRouteTooltip;

  const networkBadge = renderValue(network, networkClass);
  if (networkLower) {
    networkBadge.setAttribute('data-filter-network', networkLower);
  }
  const interceptionMode = getConnectionInterceptionMode(connection);
  const typeCellChildren: HTMLElement[] = [networkBadge];
  if (interceptionMode) {
    typeCellChildren.push(
      E(
        'span',
        {
          class: 'tachyon_monitoring-page__source-ip',
          style: 'margin-left: 4px; font-size: 11px; opacity: 0.78;',
          title: tr('Способ перехвата', 'Interception mode'),
        },
        interceptionMode,
      ),
    );
  }

  const routeBadge = renderValue(route, routeClass, routeTooltip);
  if (isFilterableRouteName(route)) {
    routeBadge.setAttribute('data-filter-route', route);
  }
  const routeCellChildren: HTMLElement[] = [routeBadge];
  const selectedNode = getSelectedNodeLabel(connection, route);
  const matchedRule = formatMatchedRuleSummary(connection);
  if (dsEntry) {
    const shortStrat = dsEntry.recipe_label || dsEntry.mode || '';
    if (shortStrat) {
      routeCellChildren.push(
        E(
          'span',
          {
            class: 'tachyon_monitoring-page__route',
            title: routeTooltip,
            style:
              'margin-left: 4px; font-size: 10px; opacity: 0.85; border: 1px solid currentColor; padding: 1px 5px; border-radius: 4px;',
          },
          `L${dsEntry.tier}: ${shortStrat}`,
        ),
      );
    }
  } else if (selectedNode || matchedRule) {
    const subParts = [selectedNode, matchedRule].filter(Boolean);
    routeCellChildren.push(
      E(
        'span',
        {
          class: 'tachyon_monitoring-page__source-ip',
          title: routeTooltip,
          style:
            'display: block; font-size: 11px; opacity: 0.78; margin-top: 2px;',
        },
        subParts.join(' · '),
      ),
    );
  }

  const hostCellChildren: HTMLElement[] = [renderValue(target.primary)];
  if (target.destinationIp) {
    hostCellChildren.push(
      E(
        'span',
        {
          class: 'tachyon_monitoring-page__source-ip',
          style: 'display: block; font-size: 11px; opacity: 0.75;',
        },
        target.destinationIp,
      ),
    );
  }
  if (target.dnsDetail) {
    hostCellChildren.push(
      E(
        'span',
        {
          class: 'tachyon_monitoring-page__source-ip',
          title: target.dnsDetailTooltip,
          style: 'display: block; font-size: 11px; opacity: 0.72;',
        },
        target.dnsDetail,
      ),
    );
  }

  const row = E(
    'tr',
    {
      class: isClosing ? 'tachyon_monitoring-page__row--closing' : '',
    },
    [
      renderTableCell(_('Host'), hostCellChildren),
      renderTableCell(_('Type'), typeCellChildren),
      renderTableCell(_('Route'), routeCellChildren),
      renderTableCell(_('Time'), [
        renderValue(formatConnectionDuration(connection)),
      ]),
      renderTableCell(_('Downloaded'), [
        renderValue(formatBytes(connection.download)),
      ]),
      renderTableCell(_('Uploaded'), [
        renderValue(formatBytes(connection.upload)),
      ]),
      renderTableCell(_('Source'), [renderSourceValue(source)]),
      renderTableCell(_('Close'), [closeButton]),
    ],
  );

  row.setAttribute('data-connection-id', connection.id);
  row.setAttribute('data-row-signature', getConnectionRowSignature(connection));

  return row;
}

function renderStateRow(text: string, className = '') {
  return E('tr', { class: 'tachyon_monitoring-page__state-row' }, [
    E(
      'td',
      {
        class: 'tachyon_monitoring-page__state-cell',
        colSpan: 8,
      },
      [
        E(
          'div',
          {
            class: ['tachyon_monitoring-page__state', className]
              .filter(Boolean)
              .join(' '),
          },
          text,
        ),
      ],
    ),
  ]);
}

export function sliceMonitoringWindowRows<T>(
  rows: readonly T[],
  limit: number,
): T[] {
  if (!Number.isFinite(limit) || limit < 0) {
    return rows.slice();
  }
  return limit >= rows.length ? rows.slice() : rows.slice(0, limit);
}

export interface MonitoringWindowBarOptions {
  totalCount: number;
  displayedCount: number;
  defaultLimit: number;
  truncated: boolean;
  onShowMore: () => void;
  onShowAll: () => void;
  onCollapse: () => void;
}

export function buildMonitoringWindowBar(
  options: MonitoringWindowBarOptions,
): HTMLElement | null {
  const {
    totalCount,
    displayedCount,
    defaultLimit,
    truncated,
    onShowMore,
    onShowAll,
    onCollapse,
  } = options;
  if (
    !truncated &&
    totalCount <= displayedCount &&
    displayedCount <= defaultLimit
  ) {
    return null;
  }
  const parts: (HTMLElement | string)[] = [];
  if (truncated) {
    parts.push(
      E(
        'span',
        {
          class: 'tachyon_monitoring-page__trunc-warn',
          style:
            'font-size:12px;color:var(--orange,#ff9f0a);margin-right:auto;',
        },
        tr(
          'Ответ UBUS ограничен 56 КБ — показана часть активных соединений.',
          'UBUS response is capped at 56 KiB — showing a partial snapshot.',
        ),
      ),
    );
  }
  if (totalCount > displayedCount || displayedCount > defaultLimit) {
    parts.push(
      E(
        'span',
        {
          class: 'tachyon_monitoring-page__window-count',
          style: 'font-size:12px;color:var(--text2,#a1a1a6);',
        },
        `${tr('Показано', 'Showing')} ${displayedCount} ${tr('из', 'of')} ${totalCount}`,
      ),
    );
  }
  if (totalCount > displayedCount) {
    parts.push(
      E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button tachyon_monitoring-page__tab',
          click: onShowMore,
        },
        `+${defaultLimit}`,
      ),
      E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button tachyon_monitoring-page__tab',
          click: onShowAll,
        },
        tr('Показать все', 'Show all'),
      ),
    );
  } else if (displayedCount > defaultLimit) {
    parts.push(
      E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button tachyon_monitoring-page__tab',
          click: onCollapse,
        },
        `${tr('Свернуть', 'Collapse')} (${defaultLimit})`,
      ),
    );
  }
  return E(
    'div',
    {
      class: 'tachyon_monitoring-page__window-bar',
      style:
        'display:flex;align-items:center;gap:8px;flex-wrap:wrap;padding:8px 4px;',
    },
    parts,
  );
}

function renderWindowBar(totalCount: number, displayedCount: number) {
  return buildMonitoringWindowBar({
    totalCount,
    displayedCount,
    defaultLimit: DEFAULT_VISIBLE_ROWS_LIMIT,
    truncated: lastConnectionsPayloadTruncated,
    onShowMore: () => {
      visibleRowsLimit += DEFAULT_VISIBLE_ROWS_LIMIT;
      renderConnections({ force: true });
    },
    onShowAll: () => {
      visibleRowsLimit = Number.MAX_SAFE_INTEGER;
      renderConnections({ force: true });
    },
    onCollapse: () => {
      visibleRowsLimit = DEFAULT_VISIBLE_ROWS_LIMIT;
      renderConnections({ force: true });
    },
  });
}

function renderConnectionsTable(
  connections: MonitoredConnection[],
  state?: { text: string; className?: string },
) {
  const rows = state
    ? [renderStateRow(state.text, state.className)]
    : connections.map(renderConnectionRow);

  return E('div', { class: 'tachyon_monitoring-page__table-wrap' }, [
    E(
      'table',
      { class: 'table cbi-section-table tachyon_monitoring-page__table' },
      [
        E('thead', {}, [
          E('tr', {}, [
            E('th', {}, _('Host')),
            E('th', {}, _('Type')),
            E('th', {}, _('Route')),
            E('th', {}, _('Time')),
            E('th', {}, `\u2193 ${_('Downloaded')}`),
            E('th', {}, `\u2191 ${_('Uploaded')}`),
            E('th', {}, _('Source')),
            E('th', {}, _('Close')),
          ]),
        ]),
        E('tbody', {}, rows),
      ],
    ),
  ]);
}

function isNodeInsideMonitoring(node: Node | null): boolean {
  const root = document.getElementById('monitoring-status');
  return Boolean(root && node && root.contains(node));
}

function isTextSelectionInsideMonitoring(): boolean {
  const selection = window.getSelection?.();
  if (!selection || selection.isCollapsed) {
    return false;
  }

  return (
    isNodeInsideMonitoring(selection.anchorNode) ||
    isNodeInsideMonitoring(selection.focusNode)
  );
}

function syncMonitoringWindowBar(
  container: HTMLElement,
  totalCount: number,
  displayedCount: number,
) {
  const existing = container.querySelector(
    '.tachyon_monitoring-page__window-bar',
  );
  const next = renderWindowBar(totalCount, displayedCount);
  if (!next) {
    existing?.remove();
    return;
  }
  if (existing) {
    existing.replaceWith(next);
  } else {
    container.appendChild(next);
  }
}

function renderConnections(options: { force?: boolean } = {}) {
  if (activeTab === 'blocked') {
    return;
  }
  const container = document.getElementById('monitoring-connections');
  if (!container) {
    return;
  }

  if (!options.force && isTextSelectionInsideMonitoring()) {
    renderSkippedForSelection = true;
    return;
  }

  renderSkippedForSelection = false;
  const scrollWrapBefore = container.querySelector(
    '.tachyon_monitoring-page__table-wrap',
  ) as HTMLElement | null;
  const previousScrollLeft = scrollWrapBefore
    ? scrollWrapBefore.scrollLeft
    : container.scrollLeft;
  const previousScrollTop = scrollWrapBefore
    ? scrollWrapBefore.scrollTop
    : container.scrollTop;

  if (
    serviceAvailability === 'stopped' &&
    selectedDataSourceFilter === 'core'
  ) {
    container.replaceChildren(
      renderConnectionsTable([], {
        text: _(
          'Tachyon service is stopped. Start the service to display connections.',
        ),
      }),
    );
    return;
  }

  if (loading) {
    container.replaceChildren(
      renderConnectionsTable([], {
        text: _('Loading connections'),
        className: 'tachyon_monitoring-page__state--loading',
      }),
    );
    return;
  }

  if (failed) {
    container.replaceChildren(
      renderConnectionsTable([], {
        text: _('Connections are unavailable'),
        className: 'tachyon_monitoring-page__state--error',
      }),
    );
    return;
  }

  const allVisible = getVisibleConnections();

  if (allVisible.length === 0) {
    container.replaceChildren(
      renderConnectionsTable([], {
        text:
          activeTab === 'active'
            ? _('No active connections')
            : _('No closed connections'),
      }),
    );
    syncMonitoringWindowBar(container, 0, 0);
    return;
  }

  const windowed = sliceMonitoringWindowRows(allVisible, visibleRowsLimit);
  patchConnectionRows(windowed);
  syncMonitoringWindowBar(container, allVisible.length, windowed.length);

  const scrollWrapAfter = container.querySelector(
    '.tachyon_monitoring-page__table-wrap',
  ) as HTMLElement | null;
  if (scrollWrapAfter) {
    scrollWrapAfter.scrollLeft = previousScrollLeft;
    scrollWrapAfter.scrollTop = previousScrollTop;
  } else {
    container.scrollLeft = previousScrollLeft;
  }
}

// Structural parts of a row: when only duration/bytes change the row is
// patched in place instead of being rebuilt, which keeps text selection and
// avoids re-creating hundreds of nodes on every render tick.
function getConnectionRowSignature(connection: MonitoredConnection): string {
  const target = getTargetCellParts(connection);
  const source = getLocalSourceCellParts(connection);

  return [
    target.primary,
    target.destinationIp,
    target.dnsDetail,
    getNetwork(connection),
    getConnectionInterceptionMode(connection),
    getRoute(connection),
    getSelectedNodeLabel(connection),
    formatMatchedRuleSummary(connection),
    source.primary,
    source.ip,
    source.inbound,
    closingConnectionIds.has(connection.id) ? 'closing' : 'open',
  ].join('|');
}

function patchConnectionRows(visibleConnections: MonitoredConnection[]) {
  const currentTbody = container_queryConnectionsTbody();
  // A tbody showing a state message ("loading", "stopped", ...) contains no
  // keyed rows - replace the whole table shell instead of patching into it.
  const hasKeyedRows =
    currentTbody &&
    currentTbody.querySelector('tr[data-connection-id]') != null;

  if (!currentTbody || !hasKeyedRows) {
    document
      .getElementById('monitoring-connections')
      ?.replaceChildren(renderConnectionsTable(visibleConnections));
    return;
  }

  const tbody: HTMLElement = currentTbody;

  const existingRows = new Map<string, HTMLTableRowElement>();
  for (const row of Array.from(tbody.children) as HTMLTableRowElement[]) {
    const id = row.getAttribute('data-connection-id');
    if (id) {
      existingRows.set(id, row);
    }
  }

  const visibleIds = new Set<string>(visibleConnections.map((c) => c.id));
  for (const [id, row] of existingRows) {
    if (!visibleIds.has(id)) {
      row.remove();
      existingRows.delete(id);
    }
  }

  for (let i = 0; i < visibleConnections.length; i++) {
    const connection = visibleConnections[i];
    const signature = getConnectionRowSignature(connection);
    const existing = existingRows.get(connection.id);

    if (!existing) {
      const newRow = renderConnectionRow(connection);
      const refNode = tbody.children[i] || null;
      tbody.insertBefore(newRow, refNode);
      continue;
    }

    if (existing.getAttribute('data-row-signature') !== signature) {
      const replacement = renderConnectionRow(connection);
      tbody.replaceChild(replacement, existing);
      if (tbody.children[i] !== replacement) {
        tbody.insertBefore(replacement, tbody.children[i] || null);
      }
      continue;
    }

    // Patch volatile cells in place: Time, Downloaded, Uploaded.
    if (activeTab === 'active') {
      patchVolatileCells(existing, connection);
    }
    if (tbody.children[i] !== existing) {
      tbody.insertBefore(existing, tbody.children[i] || null);
    }
  }
}

function container_queryConnectionsTbody(): HTMLElement | null {
  return (
    document.getElementById('monitoring-connections')?.querySelector('tbody') ??
    null
  );
}

function patchVolatileCells(
  row: HTMLTableRowElement,
  connection: MonitoredConnection,
) {
  const cells = row.children;
  if (cells.length < 7) {
    return;
  }

  const volatileValues: Array<[number, string, string]> = [
    [3, _('Time'), formatConnectionDuration(connection)],
    [4, _('Downloaded'), formatBytes(connection.download)],
    [5, _('Uploaded'), formatBytes(connection.upload)],
  ];

  for (const [index, label, rawValue] of volatileValues) {
    const current = cells[index];
    const text = rawValue || '-';
    const span = current?.firstElementChild as HTMLElement | null;
    if (span && span.classList.contains('tachyon_monitoring-page__value')) {
      if (span.textContent !== text) {
        span.textContent = text;
        span.title = text;
        span.setAttribute('data-copy-value', text);
      }
    } else if (current) {
      row.replaceChild(renderTableCell(label, [renderValue(text)]), current);
    } else {
      row.appendChild(renderTableCell(label, [renderValue(text)]));
    }
  }
}

function flushRenderAfterSelection() {
  if (!renderSkippedForSelection || isTextSelectionInsideMonitoring()) {
    return;
  }

  renderConnections({ force: true });
}

function setMonitoringPaused(paused: boolean) {
  if (monitoringPaused === paused) {
    return;
  }

  monitoringPaused = paused;
  monitoringPausedAt = paused ? Date.now() : null;
  renderSkippedForSelection = false;
  renderControls();

  if (!paused) {
    const payload = pendingConnectionsPayload;
    pendingConnectionsPayload = null;

    if (payload) {
      applyConnectionsPayload(payload);
      return;
    }

    if (connectionsPollTimer) {
      void pollConnectionsSnapshot();
      return;
    }
  }

  renderConnections();
}

async function closeConnection(connectionId: string) {
  if (!connectionId || closingConnectionIds.has(connectionId)) {
    return;
  }

  closingConnectionIds.add(connectionId);
  renderConnections();

  try {
    const response =
      await TachyonShellMethods.closeClashApiConnection(connectionId);

    if (!response.success) {
      showToast(_('Failed to close connection'), 'error');
      return;
    }

    const now = Date.now();
    const connection = activeConnections.get(connectionId);
    if (connection) {
      activeConnections.delete(connectionId);
      moveConnectionToClosed(connection, now);
      trimClosedConnections();
      pendingConnectionsPayload = null;
      renderControls();
    }
  } catch (error) {
    logger.error('[MONITORING]', 'closeConnection: failed', error);
    showToast(_('Failed to close connection'), 'error');
  } finally {
    closingConnectionIds.delete(connectionId);
    renderConnections();
  }
}

async function closeAllConnections() {
  if (activeConnections.size === 0 || closingAll) {
    return;
  }

  closingAll = true;
  renderControls();

  try {
    const response = await TachyonShellMethods.closeAllClashApiConnections();

    if (!response.success) {
      showToast(_('Failed to close connections'), 'error');
      return;
    }

    const now = Date.now();
    Array.from(activeConnections.entries()).forEach(([id, connection]) => {
      if (getConnectionDataSource(connection) === 'core') {
        activeConnections.delete(id);
        moveConnectionToClosed(connection, now);
      }
    });
    pendingConnectionsPayload = null;
    trimClosedConnections();
  } catch (error) {
    logger.error('[MONITORING]', 'closeAllConnections: failed', error);
    showToast(_('Failed to close connections'), 'error');
  } finally {
    closingAll = false;
    renderControls();
    renderConnections();
  }
}

interface LuciUiModalApi {
  showModal?: (title: string, children: Node[]) => void;
  hideModal?: () => void;
}

function getMonitoringLuciUi(): LuciUiModalApi | null {
  const g = globalThis as unknown as { ui?: LuciUiModalApi };
  if (g.ui && typeof g.ui.showModal === 'function') {
    return g.ui;
  }
  const w = window as unknown as { ui?: LuciUiModalApi };
  if (w.ui && typeof w.ui.showModal === 'function') {
    return w.ui;
  }
  return null;
}

function resolveFilteredCloseCriteria(): {
  client_ip: string;
  host: string;
  outbound: string;
  section: string;
} {
  const explicitIp = sourceIpFilter.trim();
  const singleDeviceIp =
    !explicitIp && selectedDeviceFilters.size > 0
      ? Array.from(selectedDeviceFilters)[0] || ''
      : '';
  const client_ip = explicitIp || singleDeviceIp;
  const host = (destinationFilter.trim() || searchQuery.trim()).trim();
  const outbound =
    selectedRouteFilters.size > 0
      ? Array.from(selectedRouteFilters)[0] || ''
      : '';
  return { client_ip, host, outbound, section: '' };
}

async function closeFilteredConnections() {
  const criteria = resolveFilteredCloseCriteria();
  if (
    !criteria.client_ip &&
    !criteria.host &&
    !criteria.outbound &&
    !criteria.section
  ) {
    showToast(
      tr(
        'Укажите фильтр по устройству, домену или маршруту для выборочного сброса.',
        'Specify a device, host, or route filter before closing filtered connections.',
      ),
      'info',
    );
    return;
  }
  try {
    const dryRes = await fetch('/api/core/connections/close-filtered', {
      method: 'POST',
      credentials: 'same-origin',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ ...criteria, dry_run: true }),
    });
    const dryData = (await dryRes.json()) as {
      ok?: boolean;
      error?: string;
      matched?: number;
      sample?: Array<{
        id?: string;
        source_ip?: string;
        host?: string;
        outbound?: string;
        rule?: string;
      }>;
    };
    if (!dryRes.ok || !dryData.ok) {
      showToast(
        dryData.error ||
          tr(
            'Ошибка проверки фильтра',
            'Failed to inspect filtered connections',
          ),
        'error',
      );
      return;
    }
    const matched = Number(dryData.matched || 0);
    if (matched === 0) {
      showToast(
        tr(
          'Активные соединения core по выбранному фильтру не найдены.',
          'No active core connections matched the filter.',
        ),
        'info',
      );
      return;
    }

    const sampleNodes = (dryData.sample || []).slice(0, 8).map((item) =>
      E(
        'li',
        {
          style:
            'font-size:12px;line-height:1.45;font-variant-numeric:tabular-nums;',
        },
        `${item.source_ip || '-'} -> ${item.host || '-'} (${item.outbound || '-'})`,
      ),
    );

    const uiApi = getMonitoringLuciUi();
    const runExecute = async () => {
      try {
        const execRes = await fetch('/api/core/connections/close-filtered', {
          method: 'POST',
          credentials: 'same-origin',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ ...criteria, dry_run: false }),
        });
        const execData = (await execRes.json()) as {
          ok?: boolean;
          closed?: number;
          failed?: number;
          error?: string;
        };
        if (!execRes.ok || !execData.ok) {
          showToast(
            execData.error ||
              tr(
                'Не удалось сбросить соединения',
                'Failed to close connections',
              ),
            'error',
          );
          return;
        }
        showToast(
          tr(
            `Закрыто соединений: ${execData.closed || 0}`,
            `Closed connections: ${execData.closed || 0}`,
          ),
          'success',
        );
      } catch (err) {
        logger.error(
          '[MONITORING]',
          'closeFilteredConnections exec failed',
          err,
        );
        showToast(
          tr('Не удалось сбросить соединения', 'Failed to close connections'),
          'error',
        );
      }
    };

    if (!uiApi?.showModal) {
      await runExecute();
      return;
    }

    const cancelBtn = E(
      'button',
      {
        type: 'button',
        class: 'btn cbi-button',
        click: () => uiApi.hideModal?.(),
      },
      _('Cancel'),
    );
    const confirmBtn = E(
      'button',
      {
        type: 'button',
        class: 'btn cbi-button cbi-button-negative',
        click: () => {
          uiApi.hideModal?.();
          void runExecute();
        },
      },
      tr(`Сбросить (${matched})`, `Close (${matched})`),
    );

    uiApi.showModal(
      tr(
        'Подтверждение сброса соединений',
        'Confirm filtered connection reset',
      ),
      [
        E('div', { style: 'display:flex;flex-direction:column;gap:10px;' }, [
          E(
            'p',
            { style: 'margin:0;font-variant-numeric:tabular-nums;' },
            tr(
              `Найдено активных соединений: ${matched}. Фильтры: ${[
                criteria.client_ip && `IP=${criteria.client_ip}`,
                criteria.host && `Host=${criteria.host}`,
                criteria.outbound && `Outbound=${criteria.outbound}`,
              ]
                .filter(Boolean)
                .join(', ')}`,
              `Matched active connections: ${matched}. Filters: ${[
                criteria.client_ip && `IP=${criteria.client_ip}`,
                criteria.host && `Host=${criteria.host}`,
                criteria.outbound && `Outbound=${criteria.outbound}`,
              ]
                .filter(Boolean)
                .join(', ')}`,
            ),
          ),
          ...(sampleNodes.length > 0
            ? [
                E(
                  'ul',
                  {
                    style:
                      'margin:0;padding-left:18px;max-height:180px;overflow:auto;',
                  },
                  sampleNodes,
                ),
              ]
            : []),
          E(
            'div',
            {
              style:
                'display:flex;justify-content:flex-end;gap:8px;margin-top:8px;',
            },
            [cancelBtn, confirmBtn],
          ),
        ]),
      ],
    );
  } catch (err) {
    logger.error('[MONITORING]', 'closeFilteredConnections failed', err);
    showToast(
      tr(
        'Ошибка запроса фильтрации соединений',
        'Filtered close request failed',
      ),
      'error',
    );
  }
}

export function formatBoostRemainingCountdown(remainingSecs: number): string {
  const s = Math.max(0, Math.floor(remainingSecs));
  const mm = Math.floor(s / 60);
  const ss = s % 60;
  return `${String(mm).padStart(2, '0')}:${String(ss).padStart(2, '0')}`;
}

export function isQosPresetActive(
  activeProfile: string,
  boostDurationMins: number,
  remainingSecs: number,
  presetProfile: string,
  presetMins: number,
): boolean {
  const normActive = (activeProfile || 'normal').trim().toLowerCase();
  const normPreset = (presetProfile || '').trim().toLowerCase();
  if (normActive !== normPreset) return false;
  if (normActive !== 'boost') return true;
  if (boostDurationMins === presetMins) {
    return boostDurationMins > 0 || remainingSecs === 0;
  }
  return false;
}

export function formatDeviceTraceOutbound(
  conn: {
    outbound?: string;
    outbound_label?: string;
    final_node?: string;
    chains?: string[];
  },
  outboundLabels?: Record<string, string>,
): { primary: string; title: string } {
  const rawTag = conn.outbound || '-';
  const label =
    conn.outbound_label || (outboundLabels && outboundLabels[rawTag]) || rawTag;
  const finalNode = (conn.final_node || '').trim();
  const primary =
    finalNode && finalNode !== label ? `${label} → ${finalNode}` : label;
  const title =
    Array.isArray(conn.chains) && conn.chains.length > 0
      ? conn.chains.join(' → ')
      : rawTag;
  return { primary, title };
}

async function openDeviceTraceModal(initialIp?: string) {
  const uiApi = getMonitoringLuciUi();
  if (!uiApi?.showModal) return;

  let boostCountdownTimer: ReturnType<typeof setInterval> | null = null;
  const clearBoostCountdown = () => {
    if (boostCountdownTimer !== null) {
      clearInterval(boostCountdownTimer);
      boostCountdownTimer = null;
    }
  };

  const knownIps = getKnownSourceIps();
  let currentIp =
    (initialIp || '').trim() ||
    sourceIpFilter.trim() ||
    (selectedDeviceFilters.size > 0
      ? Array.from(selectedDeviceFilters)[0] || ''
      : '') ||
    knownIps[0] ||
    '';

  const ipInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: currentIp,
    placeholder: '192.168.1.x',
    style: 'min-width:170px;font-variant-numeric:tabular-nums;',
  }) as HTMLInputElement;

  const ipSelect = E(
    'select',
    {
      class: 'cbi-input-select',
      style: 'min-width:190px;',
    },
    [
      E(
        'option',
        { value: '' },
        tr('-- Выберите устройство --', '-- Select device --'),
      ),
      ...knownIps.map((ip) =>
        E(
          'option',
          { value: ip, ...(ip === currentIp ? { selected: true } : {}) },
          getLocalDeviceFilterLabel(ip),
        ),
      ),
    ],
  ) as HTMLSelectElement;

  const loadBtn = E(
    'button',
    { type: 'button', class: 'btn cbi-button cbi-button-action' },
    tr('Проверить', 'Inspect'),
  );
  const bodyEl = E('div', {
    style:
      'display:flex;flex-direction:column;gap:12px;max-height:62vh;overflow:auto;',
  });

  async function applyQos(ip: string, profile: string, durationMinutes = 0) {
    try {
      const res = await fetch('/api/devices/qos', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          ip,
          profile,
          duration_minutes: durationMinutes,
        }),
      });
      const data = (await res.json()) as {
        ok?: boolean;
        error?: string;
        qos_profile?: string;
      };
      if (!res.ok || !data.ok) {
        showToast(
          data.error || tr('Не удалось применить QoS', 'Failed to apply QoS'),
          'error',
        );
        return;
      }
      showToast(
        tr(
          `QoS обновлён (${ip}: ${data.qos_profile || profile})`,
          `QoS updated (${ip}: ${data.qos_profile || profile})`,
        ),
        'success',
      );
      await loadTrace(ip);
    } catch (err) {
      logger.error('[MONITORING]', 'applyQos failed', err);
      showToast(tr('Ошибка применения QoS', 'QoS update failed'), 'error');
    }
  }

  async function loadTrace(ip: string) {
    clearBoostCountdown();
    const trimmed = ip.trim();
    if (!trimmed) {
      bodyEl.replaceChildren(
        E(
          'div',
          { style: 'opacity:0.8;font-size:13px;' },
          tr(
            'Введите или выберите локальный IP-адрес устройства.',
            'Enter or select a local device IP address.',
          ),
        ),
      );
      return;
    }
    bodyEl.replaceChildren(
      E(
        'div',
        { style: 'opacity:0.8;font-size:13px;' },
        tr(
          'Загрузка диагностики устройства...',
          'Loading device diagnostics...',
        ),
      ),
    );
    try {
      const res = await fetch(
        `/api/diagnostics/device-trace?ip=${encodeURIComponent(trimmed)}`,
        { credentials: 'same-origin' },
      );
      const data = (await res.json()) as {
        ok?: boolean;
        error?: string;
        ip?: string;
        device?: {
          custom_name?: string;
          hostname?: string;
          mac?: string;
          note?: string;
          qos_profile?: string;
        } | null;
        qos?: {
          profile?: string;
          base_profile?: string;
          boost_until?: number;
          boost_duration_mins?: number;
          remaining_secs?: number;
          runtime?: {
            tc_available?: boolean;
            smart_queue?: boolean;
            cake_diffserv?: boolean;
            sqm_active?: boolean;
            dscp_only?: boolean;
            mode?: string;
          };
        };
        matched_sections?: Array<{
          id?: string;
          label?: string;
          action?: string;
          scope?: string;
        }>;
        connections?: {
          total?: number;
          tcp_count?: number;
          udp_count?: number;
          by_outbound?: Record<string, number>;
          by_outbound_labels?: Record<string, string>;
          sample?: Array<{
            network?: string;
            host?: string;
            port?: string;
            dst_ip?: string;
            fake_ip?: string;
            dns_upstream?: string;
            resolved_ip?: string;
            dns_resolution?: string;
            outbound?: string;
            outbound_label?: string;
            final_node?: string;
            chains?: string[];
            rule?: string;
          }>;
        };
        events?: Array<{
          ts?: number;
          level?: string;
          component?: string;
          message?: string;
        }>;
      };
      if (!res.ok || !data.ok) {
        bodyEl.replaceChildren(
          E(
            'div',
            { style: 'color:var(--tachyon-danger, #dc2626);font-size:13px;' },
            data.error || tr('Ошибка трассировки', 'Device trace failed'),
          ),
        );
        return;
      }

      const activeQos = (data.qos?.profile || 'normal').toLowerCase();
      const baseQos = (data.qos?.base_profile || '').toLowerCase();
      const boostDurationMins = Number(data.qos?.boost_duration_mins || 0);
      let remaining = Number(data.qos?.remaining_secs || 0);
      const qosPresets: Array<{
        label: string;
        profile: string;
        mins: number;
      }> = [
        { label: 'Normal', profile: 'normal', mins: 0 },
        { label: 'Gaming', profile: 'gaming', mins: 0 },
        { label: 'Bulk', profile: 'bulk', mins: 0 },
        { label: 'Boost', profile: 'boost', mins: 0 },
        { label: 'Boost 15m', profile: 'boost', mins: 15 },
        { label: 'Boost 30m', profile: 'boost', mins: 30 },
        { label: 'Boost 60m', profile: 'boost', mins: 60 },
      ];

      const qosButtons = qosPresets.map((preset) => {
        const isCurrent = isQosPresetActive(
          activeQos,
          boostDurationMins,
          remaining,
          preset.profile,
          preset.mins,
        );
        return E(
          'button',
          {
            type: 'button',
            class: isCurrent
              ? 'btn cbi-button cbi-button-positive'
              : 'btn cbi-button',
            click: () => {
              void applyQos(trimmed, preset.profile, preset.mins);
            },
          },
          preset.label,
        );
      });

      const sectionsList = (data.matched_sections || []).map((sec) =>
        E(
          'span',
          {
            style:
              'display:inline-flex;align-items:center;gap:4px;padding:2px 8px;border:1px solid rgba(148,163,184,0.35);border-radius:4px;font-size:12px;',
          },
          `${sec.label || sec.id || '-'} (${sec.action || '-'} · ${sec.scope || 'global'})`,
        ),
      );

      const outboundLabels = data.connections?.by_outbound_labels || {};
      const outboundEntries = Object.entries(
        data.connections?.by_outbound || {},
      ).map(([k, v]) => `${outboundLabels[k] || k}: ${v}`);

      const connRows = (data.connections?.sample || []).map((c) => {
        const { primary, title } = formatDeviceTraceOutbound(c, outboundLabels);
        const dnsInfoParts: string[] = [];
        if (c.fake_ip) {
          dnsInfoParts.push(`FakeIP: ${c.fake_ip}`);
        } else if (c.dst_ip && c.dst_ip !== c.host) {
          dnsInfoParts.push(`IP: ${c.dst_ip}`);
        }
        if (c.dns_upstream) {
          dnsInfoParts.push(`DNS: ${c.dns_upstream}`);
        }
        if (c.resolved_ip && c.resolved_ip !== c.dst_ip) {
          dnsInfoParts.push(`Resolved: ${c.resolved_ip}`);
        } else if (c.dns_resolution === 'remote_proxy') {
          dnsInfoParts.push(tr('DNS: на стороне прокси', 'DNS: remote proxy'));
        }
        const hostCellNodes: HTMLElement[] = [
          E('div', {}, `${c.host || '-'}${c.port ? `:${c.port}` : ''}`),
        ];
        if (dnsInfoParts.length > 0) {
          hostCellNodes.push(
            E(
              'div',
              { style: 'font-size:11px;opacity:0.75;' },
              dnsInfoParts.join(' · '),
            ),
          );
        }
        return E('tr', {}, [
          E(
            'td',
            { style: 'padding:4px 6px;font-size:12px;' },
            c.network || '-',
          ),
          E('td', { style: 'padding:4px 6px;font-size:12px;' }, hostCellNodes),
          E('td', { style: 'padding:4px 6px;font-size:12px;', title }, primary),
          E('td', { style: 'padding:4px 6px;font-size:12px;' }, c.rule || '-'),
        ]);
      });

      const formatQosStatusText = (remSecs: number) => {
        let suffix = '';
        if (activeQos === 'boost') {
          if (remSecs > 0) {
            suffix = ` (${formatBoostRemainingCountdown(remSecs)})`;
          } else {
            suffix = ` (${tr('постоянно', 'permanent')})`;
          }
          if (baseQos && baseQos !== 'boost') {
            suffix += ` → ${baseQos}`;
          }
        }
        return `QoS: ${activeQos}${suffix}`;
      };
      const qosStatusSpan = E('span', {}, formatQosStatusText(remaining));
      const runtimeInfo = data.qos?.runtime;
      const runtimeNotice = runtimeInfo
        ? E(
            'div',
            {
              style: runtimeInfo.dscp_only
                ? 'font-size:12px;opacity:0.82;line-height:1.35;'
                : 'font-size:12px;color:var(--tachyon-success, #16a34a);line-height:1.35;',
            },
            runtimeInfo.dscp_only
              ? tr(
                  'Режим DSCP-маркировки: пакеты размечаются правилами nftables (для шейпинга/CAKE включите SQM в настройках при наличии tc).',
                  'DSCP marking mode: packets are marked via nftables (enable SQM in settings with tc installed for CAKE/fq_codel shaping).',
                )
              : tr(
                  `SQM активен (${runtimeInfo.mode === 'sqm_cake' ? 'CAKE diffserv' : 'fq_codel'})`,
                  `SQM active (${runtimeInfo.mode === 'sqm_cake' ? 'CAKE diffserv' : 'fq_codel'})`,
                ),
          )
        : null;

      const deviceDisplayName =
        data.device?.custom_name || data.device?.hostname || '-';

      const eventItems = (data.events || [])
        .slice(0, 10)
        .map((ev) =>
          E(
            'li',
            { style: 'font-size:12px;line-height:1.4;' },
            `[${ev.component || 'core'}] ${ev.message || ''}`,
          ),
        );

      bodyEl.replaceChildren(
        E(
          'div',
          {
            style:
              'padding:10px;border:1px solid rgba(148,163,184,0.28);border-radius:6px;display:flex;flex-direction:column;gap:8px;',
          },
          [
            E(
              'div',
              {
                style:
                  'display:flex;flex-wrap:wrap;gap:12px;font-size:13px;font-variant-numeric:tabular-nums;',
              },
              [
                E('span', {}, `IP: ${data.ip || trimmed}`),
                E('span', {}, `${tr('Имя', 'Name')}: ${deviceDisplayName}`),
                E('span', {}, `MAC: ${data.device?.mac || '-'}`),
                qosStatusSpan,
              ],
            ),
            E(
              'div',
              { style: 'display:flex;flex-wrap:wrap;gap:6px;' },
              qosButtons,
            ),
            ...(runtimeNotice ? [runtimeNotice] : []),
          ],
        ),
        E('div', { style: 'display:flex;flex-direction:column;gap:6px;' }, [
          E(
            'strong',
            { style: 'font-size:13px;' },
            tr('Совпавшие секции маршрутизации', 'Matched routing sections'),
          ),
          E(
            'div',
            { style: 'display:flex;flex-wrap:wrap;gap:6px;' },
            sectionsList.length > 0
              ? sectionsList
              : [
                  E(
                    'span',
                    { style: 'opacity:0.7;font-size:12px;' },
                    tr('Нет совпадений', 'No matching sections'),
                  ),
                ],
          ),
        ]),
        E('div', { style: 'display:flex;flex-direction:column;gap:6px;' }, [
          E(
            'strong',
            { style: 'font-size:13px;font-variant-numeric:tabular-nums;' },
            tr(
              `Активные соединения: ${data.connections?.total || 0} (TCP ${data.connections?.tcp_count || 0} / UDP ${data.connections?.udp_count || 0})`,
              `Active connections: ${data.connections?.total || 0} (TCP ${data.connections?.tcp_count || 0} / UDP ${data.connections?.udp_count || 0})`,
            ),
          ),
          ...(outboundEntries.length > 0
            ? [
                E(
                  'div',
                  {
                    style:
                      'font-size:12px;opacity:0.85;font-variant-numeric:tabular-nums;',
                  },
                  outboundEntries.join(' · '),
                ),
              ]
            : []),
          ...(connRows.length > 0
            ? [
                E('table', { class: 'table', style: 'width:100%;' }, [
                  E('tr', { class: 'tr table-titles' }, [
                    E(
                      'th',
                      { style: 'padding:4px 6px;font-size:12px;' },
                      'Proto',
                    ),
                    E(
                      'th',
                      { style: 'padding:4px 6px;font-size:12px;' },
                      'Target',
                    ),
                    E(
                      'th',
                      { style: 'padding:4px 6px;font-size:12px;' },
                      'Outbound',
                    ),
                    E(
                      'th',
                      { style: 'padding:4px 6px;font-size:12px;' },
                      'Rule',
                    ),
                  ]),
                  ...connRows,
                ]),
              ]
            : []),
        ]),
        ...(eventItems.length > 0
          ? [
              E(
                'div',
                { style: 'display:flex;flex-direction:column;gap:4px;' },
                [
                  E(
                    'strong',
                    { style: 'font-size:13px;' },
                    tr('Недавние события', 'Recent events'),
                  ),
                  E('ul', { style: 'margin:0;padding-left:18px;' }, eventItems),
                ],
              ),
            ]
          : []),
      );
      if (activeQos === 'boost' && remaining > 0) {
        boostCountdownTimer = setInterval(() => {
          if (!bodyEl.isConnected) {
            clearBoostCountdown();
            return;
          }
          remaining = Math.max(0, remaining - 1);
          qosStatusSpan.textContent = formatQosStatusText(remaining);
          if (remaining <= 0) {
            clearBoostCountdown();
            void loadTrace(trimmed);
          }
        }, 1000);
      }
    } catch (err) {
      logger.error('[MONITORING]', 'loadTrace failed', err);
      bodyEl.replaceChildren(
        E(
          'div',
          { style: 'color:var(--tachyon-danger, #dc2626);font-size:13px;' },
          tr(
            'Сетевая ошибка загрузки трассировки',
            'Network error loading trace',
          ),
        ),
      );
    }
  }

  ipSelect.onchange = () => {
    if (ipSelect.value) {
      currentIp = ipSelect.value;
      ipInput.value = currentIp;
      void loadTrace(currentIp);
    }
  };
  loadBtn.onclick = () => {
    currentIp = ipInput.value.trim();
    void loadTrace(currentIp);
  };

  uiApi.showModal(
    tr('Трассировка устройства и приоритет QoS', 'Device Trace & QoS'),
    [
      E('div', { style: 'display:flex;flex-direction:column;gap:12px;' }, [
        E(
          'div',
          { style: 'display:flex;flex-wrap:wrap;gap:8px;align-items:center;' },
          [ipSelect, ipInput, loadBtn],
        ),
        bodyEl,
        E('div', { style: 'display:flex;justify-content:flex-end;' }, [
          E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button',
              click: () => {
                clearBoostCountdown();
                uiApi.hideModal?.();
              },
            },
            _('Close'),
          ),
        ]),
      ]),
    ],
  );
  void loadTrace(currentIp);
}

function handleDocumentPointerDown(event: MouseEvent) {
  if (!openDropdownId) return;
  const target = event.target as Node | null;
  const deviceWrap = document.getElementById('monitoring-device-filter-wrap');
  const routeWrap = document.getElementById('monitoring-route-filter-wrap');

  if (
    openDropdownId === 'device' &&
    deviceWrap &&
    target &&
    deviceWrap.contains(target)
  ) {
    return;
  }
  if (
    openDropdownId === 'route' &&
    routeWrap &&
    target &&
    routeWrap.contains(target)
  ) {
    return;
  }

  setDropdownOpen(null);
}

function handleDocumentKeyDown(event: KeyboardEvent) {
  if (event.key === 'Escape' && openDropdownId) {
    setDropdownOpen(null);
  }
}

function bindControls() {
  const activeButton = document.getElementById('monitoring-tab-active');
  const closedButton = document.getElementById('monitoring-tab-closed');
  const blockedButton = document.getElementById('monitoring-tab-blocked');
  const dsAllButton = document.getElementById('monitoring-datasource-all');
  const dsCoreButton = document.getElementById('monitoring-datasource-core');
  const dsConntrackButton = document.getElementById(
    'monitoring-datasource-conntrack',
  );
  const deviceTrigger = document.getElementById(
    'monitoring-device-filter-trigger',
  );
  const routeTrigger = document.getElementById(
    'monitoring-route-filter-trigger',
  );
  const networkGroup = document.getElementById('monitoring-network-filters');
  const sourceIpInput = document.getElementById(
    'monitoring-source-ip-filter',
  ) as HTMLInputElement | null;
  const destinationInput = document.getElementById(
    'monitoring-destination-filter',
  ) as HTMLInputElement | null;
  const searchInput = document.getElementById(
    'monitoring-search',
  ) as HTMLInputElement | null;
  const closeAllButton = document.getElementById('monitoring-close-all');
  const closeFilteredButton = document.getElementById(
    'monitoring-close-filtered',
  );
  const traceButton = document.getElementById('monitoring-device-trace');
  const pauseToggleButton = document.getElementById('monitoring-pause-toggle');
  const connectionsContainer = document.getElementById(
    'monitoring-connections',
  );

  if (activeButton) {
    activeButton.onclick = () => setTab('active');
  }

  if (closedButton) {
    closedButton.onclick = () => setTab('closed');
  }

  if (blockedButton) {
    blockedButton.onclick = () => setTab('blocked');
  }

  if (dsAllButton) {
    dsAllButton.onclick = () => setDataSourceFilter('all');
  }
  if (dsCoreButton) {
    dsCoreButton.onclick = () => setDataSourceFilter('core');
  }
  if (dsConntrackButton) {
    dsConntrackButton.onclick = () => setDataSourceFilter('conntrack');
  }

  if (closeAllButton) {
    closeAllButton.onclick = () => {
      void closeAllConnections();
    };
  }

  if (closeFilteredButton) {
    closeFilteredButton.onclick = () => {
      void closeFilteredConnections();
    };
  }

  if (traceButton) {
    traceButton.onclick = () => {
      void openDeviceTraceModal();
    };
  }

  if (pauseToggleButton) {
    pauseToggleButton.onclick = () => {
      setMonitoringPaused(!monitoringPaused);
    };
  }

  if (deviceTrigger) {
    deviceTrigger.onclick = (event) => {
      event.stopPropagation();
      setDropdownOpen(openDropdownId === 'device' ? null : 'device');
    };
  }

  if (routeTrigger) {
    routeTrigger.onclick = (event) => {
      event.stopPropagation();
      setDropdownOpen(openDropdownId === 'route' ? null : 'route');
    };
  }

  if (networkGroup) {
    networkGroup.onchange = (event) => {
      const target = event.target as HTMLInputElement | null;
      if (!target || target.type !== 'checkbox') return;
      const proto = (target.value || '').toLowerCase();
      if (!proto) return;
      if (target.checked) {
        selectedNetworkFilters.add(proto);
      } else {
        selectedNetworkFilters.delete(proto);
      }
      renderControls();
      renderConnections();
    };
  }

  if (sourceIpInput) {
    sourceIpInput.oninput = () => {
      sourceIpFilter = sourceIpInput.value;
      renderControls();
      renderConnections();
    };
  }

  if (destinationInput) {
    destinationInput.oninput = () => {
      destinationFilter = destinationInput.value;
      renderControls();
      renderConnections();
    };
  }

  if (searchInput) {
    searchInput.oninput = () => {
      searchQuery = searchInput.value;
      renderControls();
      renderConnections();
    };
  }

  if (connectionsContainer) {
    connectionsContainer.onclick = (event) => {
      const target = event.target as HTMLElement | null;
      const button = target?.closest(
        '.tachyon_monitoring-page__row-action',
      ) as HTMLButtonElement | null;

      if (button?.value) {
        void closeConnection(button.value);
        return;
      }

      if (isTextSelectionInsideMonitoring()) {
        return;
      }

      const routeBadge = target?.closest<HTMLElement>('[data-filter-route]');
      if (routeBadge) {
        const routeValue = routeBadge.getAttribute('data-filter-route') || '';
        if (isFilterableRouteName(routeValue)) {
          if (selectedRouteFilters.has(routeValue)) {
            selectedRouteFilters.delete(routeValue);
          } else {
            selectedRouteFilters.add(routeValue);
          }
          lastRouteFilterSignature = '';
          renderControls();
          renderConnections();
          return;
        }
      }

      const netBadge = target?.closest<HTMLElement>('[data-filter-network]');
      if (netBadge) {
        const netValue = (
          netBadge.getAttribute('data-filter-network') || ''
        ).toLowerCase();
        if (netValue) {
          if (selectedNetworkFilters.has(netValue)) {
            selectedNetworkFilters.delete(netValue);
          } else {
            selectedNetworkFilters.add(netValue);
          }
          renderControls();
          renderConnections();
        }
      }
    };
  }
}

async function loadLocalDevices() {
  try {
    localDeviceChoices = (await dependencies.loadLocalDeviceChoices?.()) || {};
  } catch (error) {
    logger.warn('[MONITORING]', 'loadLocalDevices: failed', error);
    localDeviceChoices = {};
  } finally {
    renderControls();
    renderConnections();
  }
}

async function loadRouteDisplayNames() {
  try {
    const [sections, outMetaRes] = await Promise.all([
      CustomTachyonMethods.getConfigSections(),
      typeof TachyonShellMethods.getOutboundMetadata === 'function'
        ? TachyonShellMethods.getOutboundMetadata('all').catch(() => null)
        : Promise.resolve(null),
    ]);
    buildRouteDisplayNames(
      sections,
      outMetaRes && outMetaRes.success ? outMetaRes.data : undefined,
    );
    if (!shouldShowRouterConnections()) {
      for (const [id, conn] of Array.from(activeConnections.entries())) {
        if (
          getConnectionDataSource(conn) === 'core' &&
          isInternalOrRouterConnection(conn)
        ) {
          activeConnections.delete(id);
        }
      }
      for (const [id, conn] of Array.from(closedConnections.entries())) {
        if (
          getConnectionDataSource(conn) === 'core' &&
          isInternalOrRouterConnection(conn)
        ) {
          closedConnections.delete(id);
        }
      }
    }
  } catch (error) {
    logger.warn('[MONITORING]', 'loadRouteDisplayNames: failed', error);
    buildRouteDisplayNames([]);
  } finally {
    renderControls();
    renderConnections();
  }
}

async function pollConntrackSupplement() {
  if (
    pollingConntrackSupplement ||
    !monitoringMounted ||
    monitoringPaused ||
    serviceAvailability !== 'running' ||
    selectedDataSourceFilter === 'core'
  ) {
    return;
  }
  pollingConntrackSupplement = true;
  const pollStartedAt = Date.now();
  lastConntrackPollAt = pollStartedAt;
  try {
    const res = await TachyonShellMethods.getConntrackConnections();
    if (res.success) {
      const normalized = normalizeConnectionsPayload(res.data);
      conntrackLoaded = true;
      latestConntrackConnections = Array.isArray(normalized.connections)
        ? normalized.connections
        : [];
      if (
        monitoringMounted &&
        !monitoringPaused &&
        serviceAvailability === 'running'
      ) {
        applyConnectionsPayload({ connections: latestCoreConnections });
      }
    }
  } catch (_err) {
    // Ignore supplement polling errors
  } finally {
    lastConntrackPollMs = Date.now() - pollStartedAt;
    pollingConntrackSupplement = false;
  }
}

function startConntrackSupplementPolling() {
  if (conntrackSupplementTimer) {
    return;
  }
  void pollConntrackSupplement();
  conntrackSupplementTimer = setInterval(() => {
    if (
      Date.now() - lastConntrackPollAt <
      nextPollDelayMs(lastConntrackPollMs, CONNECTIONS_RPC_POLL_INTERVAL_MS)
    ) {
      return;
    }
    void pollConntrackSupplement();
  }, CONNECTIONS_RPC_POLL_INTERVAL_MS);
}

export function extractClashPayloadFromCoreConnections(
  raw: unknown,
): ClashConnectionsPayload | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return null;
  }
  const rec = raw as Record<string, unknown>;
  if ('clash' in rec) {
    const clash = rec.clash;
    if (
      !clash ||
      typeof clash !== 'object' ||
      Array.isArray(clash) ||
      !Array.isArray((clash as Record<string, unknown>).connections)
    ) {
      return null;
    }
    return clash as ClashConnectionsPayload;
  }
  if (!Array.isArray(rec.connections)) {
    return null;
  }
  if (rec.connections.length === 0) {
    return 'uploadTotal' in rec || 'downloadTotal' in rec
      ? (rec as ClashConnectionsPayload)
      : null;
  }
  const sample = rec.connections.find((item): item is Record<string, unknown> =>
    Boolean(item && typeof item === 'object' && !Array.isArray(item)),
  );
  if (
    sample &&
    'metadata' in sample &&
    typeof sample.metadata === 'object' &&
    sample.metadata !== null
  ) {
    return rec as ClashConnectionsPayload;
  }
  return null;
}

export function extractConntrackFromCoreConnections(
  raw: unknown,
): ClashConnection[] | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return null;
  }
  const rec = raw as Record<string, unknown>;
  if (!Array.isArray(rec.conntrack)) {
    return null;
  }
  const result: ClashConnection[] = [];
  rec.conntrack.forEach((entry, idx) => {
    if (!entry || typeof entry !== 'object' || Array.isArray(entry)) {
      return;
    }
    const item = entry as Record<string, unknown>;
    if (
      'metadata' in item &&
      typeof item.metadata === 'object' &&
      item.metadata !== null
    ) {
      result.push({
        ...(item as ClashConnection),
        dataSource: 'conntrack',
      });
      return;
    }
    const srcIp =
      typeof item.client_ip === 'string'
        ? item.client_ip
        : typeof item.src === 'string'
          ? item.src
          : typeof item.src_ip === 'string'
            ? item.src_ip
            : '';
    const dstIp =
      typeof item.target_host === 'string'
        ? item.target_host
        : typeof item.dst === 'string'
          ? item.dst
          : typeof item.dst_ip === 'string'
            ? item.dst_ip
            : '';
    const srcPort = item.client_port ?? item.sport ?? '';
    const dstPort = item.target_port ?? item.dport ?? item.dst_port ?? '';
    const network =
      typeof item.network === 'string'
        ? item.network
        : typeof item.proto === 'string'
          ? item.proto
          : 'tcp';
    const rawChain =
      typeof item.chain === 'string' && item.chain
        ? item.chain
        : typeof item.state === 'string' && item.state
          ? item.state
          : 'direct-out';
    const rawChainLower = rawChain.trim().toLowerCase();
    const chain =
      !rawChainLower ||
      rawChainLower === 'kernel-conntrack' ||
      rawChainLower === 'conntrack' ||
      rawChainLower === 'nf_conntrack'
        ? 'direct-out'
        : rawChain;
    const srcPortStr = srcPort != null ? String(srcPort) : '';
    const dstPortStr = dstPort != null ? String(dstPort) : '';
    const stableId =
      srcIp && dstIp
        ? `ct:${network}:${srcIp}:${srcPortStr}:${dstIp}:${dstPortStr}`
        : typeof item.id === 'string' && item.id
          ? item.id
          : `ct:${idx}`;
    result.push({
      id: stableId,
      dataSource: 'conntrack',
      metadata: {
        network,
        type: 'conntrack',
        sourceIP: srcIp,
        sourcePort: srcPortStr,
        destinationIP: dstIp,
        destinationPort: dstPortStr,
        host: dstIp,
      },
      upload: typeof item.upload === 'number' ? item.upload : 0,
      download: typeof item.download === 'number' ? item.download : 0,
      chains: [chain],
      rule: typeof item.rule === 'string' ? item.rule : 'nf_conntrack',
    });
  });
  return result;
}

async function fetchHttpCoreConnections(): Promise<{
  clash: ClashConnectionsPayload;
  conntrack: ClashConnection[] | null;
} | null> {
  if (typeof fetch !== 'function' || lastHttpConnectionsAvailable === false) {
    return null;
  }
  const controller =
    typeof AbortController === 'function' ? new AbortController() : null;
  const timeoutId = controller
    ? setTimeout(() => controller.abort(), HTTP_CONNECTIONS_TIMEOUT_MS)
    : null;
  try {
    const res = await fetch('/api/core/connections', {
      method: 'GET',
      credentials: 'same-origin',
      cache: 'no-store',
      signal: controller ? controller.signal : undefined,
    });
    if (res.status === 404 || res.status === 405 || res.status === 501) {
      lastHttpConnectionsAvailable = false;
      return null;
    }
    if (!res.ok) {
      return null;
    }
    const rawJson = (await res.json().catch(() => null)) as unknown;
    const clash = extractClashPayloadFromCoreConnections(rawJson);
    if (!clash) {
      return null;
    }
    const conntrack = extractConntrackFromCoreConnections(rawJson);
    lastHttpConnectionsAvailable = true;
    return { clash, conntrack };
  } catch {
    return null;
  } finally {
    if (timeoutId !== null) {
      clearTimeout(timeoutId);
    }
  }
}

async function pollConnectionsSnapshot() {
  if (
    pollingConnections ||
    !monitoringMounted ||
    monitoringPaused ||
    (serviceAvailability !== 'running' && serviceAvailability !== 'stopped')
  ) {
    return;
  }

  const mountId = monitoringMountId;
  pollingConnections = true;
  const pollStartedAt = Date.now();
  lastConnectionsPollAt = pollStartedAt;

  try {
    if (serviceAvailability === 'running') {
      void refreshDesyncDomainStrategiesIfStale();
      const httpResult = await fetchHttpCoreConnections();
      if (
        !monitoringMounted ||
        mountId !== monitoringMountId ||
        serviceAvailability !== 'running'
      ) {
        return;
      }
      if (httpResult) {
        lastConnectionsPayloadTruncated = false;
        applyCoreAndConntrackSnapshot(
          normalizeConnectionsPayload(httpResult.clash),
          httpResult.conntrack,
        );
        if (
          httpResult.conntrack === null &&
          selectedDataSourceFilter !== 'core' &&
          !conntrackSupplementTimer
        ) {
          startConntrackSupplementPolling();
        }
        return;
      }
    }

    const response =
      serviceAvailability === 'stopped'
        ? await TachyonShellMethods.getConntrackConnections()
        : await TachyonShellMethods.getClashApiConnections();

    if (
      !monitoringMounted ||
      mountId !== monitoringMountId ||
      (serviceAvailability !== 'running' && serviceAvailability !== 'stopped')
    ) {
      return;
    }

    if (!response.success) {
      failed = serviceAvailability === 'running';
      loading = false;
      renderConnections();
      return;
    }

    if (serviceAvailability === 'stopped') {
      lastConnectionsPayloadTruncated = false;
      conntrackLoaded = true;
      latestConntrackConnections = [];
    } else {
      const rawData = response.data as Record<string, unknown> | undefined;
      const connsArr = Array.isArray(rawData?.connections)
        ? rawData.connections
        : [];
      let approxBytes = 0;
      if (connsArr.length >= 25) {
        try {
          approxBytes = JSON.stringify(rawData).length;
        } catch {
          approxBytes = 0;
        }
      }
      lastConnectionsPayloadTruncated =
        Boolean(rawData?.truncated) ||
        approxBytes >= UBUS_TRUNCATION_BYTE_THRESHOLD;
      if (selectedDataSourceFilter !== 'core' && !conntrackSupplementTimer) {
        startConntrackSupplementPolling();
      }
    }
    applyConnectionsPayload(normalizeConnectionsPayload(response.data));
  } catch (error) {
    if (
      !monitoringMounted ||
      mountId !== monitoringMountId ||
      (serviceAvailability !== 'running' && serviceAvailability !== 'stopped')
    ) {
      return;
    }

    logger.error('[MONITORING]', 'connections polling failed', error);
    failed = serviceAvailability === 'running';
    loading = false;
    renderConnections();
  } finally {
    lastConnectionsPollMs = Date.now() - pollStartedAt;
    pollingConnections = false;
  }
}

function startConnectionsPolling() {
  if (connectionsPollTimer) {
    return;
  }

  void pollConnectionsSnapshot();
  connectionsPollTimer = setInterval(() => {
    if (
      Date.now() - lastConnectionsPollAt <
      nextPollDelayMs(lastConnectionsPollMs, CONNECTIONS_RPC_POLL_INTERVAL_MS)
    ) {
      return;
    }
    void pollConnectionsSnapshot();
  }, CONNECTIONS_RPC_POLL_INTERVAL_MS);
}

async function connectToConnectionsSocket(updatesId: number) {
  const mountId = monitoringMountId;
  const clashApiSecret = await getClashApiSecret();

  if (
    !monitoringMounted ||
    mountId !== monitoringMountId ||
    updatesId !== connectionsUpdatesId ||
    serviceAvailability !== 'running'
  ) {
    return;
  }

  unsubscribeConnectionsSocket();
  connectionsSocketUrl = resolveMonitoringConnectionsWsUrl(clashApiSecret);
  startConntrackSupplementPolling();

  trackConnectionsSocketSubscription(
    connectionsSocketUrl,
    (msg) => {
      if (
        updatesId !== connectionsUpdatesId ||
        serviceAvailability !== 'running'
      ) {
        return;
      }

      directConnectionsSocketFailedAt = 0;

      try {
        applyConnectionsPayload(JSON.parse(msg) as ClashConnectionsPayload);
      } catch (error) {
        logger.error('[MONITORING]', 'connections socket parse failed', error);
      }
    },
    (_err) => {
      if (
        !monitoringMounted ||
        mountId !== monitoringMountId ||
        updatesId !== connectionsUpdatesId ||
        serviceAvailability !== 'running'
      ) {
        return;
      }

      directConnectionsSocketFailedAt = Date.now();
      logger.warn(
        '[MONITORING]',
        'direct connections socket failed, falling back to polling',
        _err,
      );

      if (connectionsSocketUrl) {
        unsubscribeConnectionsSocket();
        connectionsSocketUrl = '';
      }

      if (conntrackSupplementTimer) {
        clearInterval(conntrackSupplementTimer);
        conntrackSupplementTimer = null;
      }

      startConnectionsPolling();
    },
  );
}

function startConnectionsUpdates() {
  if (serviceAvailability === 'stopped') {
    startConnectionsPolling();
    return;
  }

  if (serviceAvailability !== 'running') {
    return;
  }

  if (canUseConnectionsSocket()) {
    const updatesId = ++connectionsUpdatesId;
    void connectToConnectionsSocket(updatesId);
    return;
  }

  startConnectionsPolling();
}

function stopConnectionsUpdates() {
  connectionsUpdatesId += 1;

  if (connectionsPollTimer) {
    clearInterval(connectionsPollTimer);
    connectionsPollTimer = null;
  }

  if (conntrackSupplementTimer) {
    clearInterval(conntrackSupplementTimer);
    conntrackSupplementTimer = null;
  }

  if (connectionsSocketUrl) {
    unsubscribeConnectionsSocket();
    connectionsSocketUrl = '';
  }
}

function setServiceAvailability(next: ServiceAvailability) {
  if (serviceAvailability === next) {
    return;
  }

  serviceAvailability = next;

  if (next === 'running') {
    loading = true;
    failed = false;
    startConnectionsUpdates();
  } else {
    stopConnectionsUpdates();
    pendingConnectionsPayload = null;

    if (next === 'stopped') {
      loading = false;
      failed = false;
      closingConnectionIds.clear();
      startConnectionsUpdates();
    } else if (next === 'unavailable') {
      loading = false;
      failed = true;
    }
  }

  renderControls();
  renderConnections();
}

function watchServiceState() {
  serviceStateUnsubscribe?.();
  serviceStateUnsubscribe = subscribeRuntimeUiState((uiState) => {
    if (!monitoringMounted) {
      return;
    }

    setServiceAvailability(
      getServiceAvailability({
        loading: false,
        failed: false,
        running: Boolean(
          uiState.service.tachyon.running ||
            uiState.service.tachyon_core?.running,
        ),
      }),
    );
  });
}

function resetMonitoringState() {
  activeTab = 'active';
  selectedDataSourceFilter = 'all';
  visibleRowsLimit = DEFAULT_VISIBLE_ROWS_LIMIT;
  lastConnectionsPayloadTruncated = false;
  lastHttpConnectionsAvailable = null;
  conntrackLoaded = false;
  latestConntrackConnections = [];
  selectedDeviceFilters.clear();
  selectedRouteFilters.clear();
  selectedNetworkFilters.clear();
  setDropdownOpen(null);
  searchQuery = '';
  sourceIpFilter = '';
  destinationFilter = '';
  lastDeviceFilterSignature = '';
  lastRouteFilterSignature = '';
  lastControlsSignature = '';
  lastDataSourceFilterSignature = '';
  loading = true;
  failed = false;
  closingAll = false;
  monitoringPaused = false;
  monitoringPausedAt = null;
  serviceAvailability = 'loading';
  pendingConnectionsPayload = null;
  activeConnections.clear();
  closedConnections.clear();
  closingConnectionIds.clear();

  const sourceIpInput = document.getElementById(
    'monitoring-source-ip-filter',
  ) as HTMLInputElement | null;
  if (sourceIpInput) {
    sourceIpInput.value = '';
  }
  const destinationInput = document.getElementById(
    'monitoring-destination-filter',
  ) as HTMLInputElement | null;
  if (destinationInput) {
    destinationInput.value = '';
  }
  const searchInput = document.getElementById(
    'monitoring-search',
  ) as HTMLInputElement | null;
  if (searchInput) {
    searchInput.value = '';
  }
}

async function onPageMount() {
  onPageUnmount();

  monitoringMounted = true;
  monitoringMountId += 1;
  const mountId = monitoringMountId;

  resetMonitoringState();
  bindControls();
  renderControls();
  renderConnections();
  if (hasEditionFeature('adguard_hosts')) {
    dnsBlockStatsController.mount();
  }
  watchServiceState();

  void loadLocalDevices();
  void loadRouteDisplayNames();

  layoutChangeUnsubscribe?.();
  layoutChangeUnsubscribe = subscribeDashboardLayoutChanges(() => {
    void loadRouteDisplayNames();
  });

  if (getCachedRuntimeUiState()) {
    void refreshRuntimeUiState({ force: true });
  } else {
    const uiState = await refreshRuntimeUiState({ force: true });

    if (!monitoringMounted || mountId !== monitoringMountId) {
      return;
    }

    if (!uiState && serviceAvailability === 'loading') {
      setServiceAvailability('unavailable');
    }
  }

  document.addEventListener('selectionchange', flushRenderAfterSelection);
  document.addEventListener('copy', handleMonitoringValueCopy);
  document.addEventListener('mousedown', handleDocumentPointerDown);
  document.addEventListener('keydown', handleDocumentKeyDown);

  renderTimer = setInterval(() => {
    if (
      monitoringPaused ||
      activeTab !== 'active' ||
      activeConnections.size === 0 ||
      (typeof document !== 'undefined' && document.hidden)
    ) {
      return;
    }

    renderConnections();
  }, RENDER_INTERVAL_MS);
}

let monitoringVisibilityPaused = false;

function pauseMonitoringUpdates() {
  if (!monitoringMounted || monitoringVisibilityPaused) return;
  monitoringVisibilityPaused = true;
  if (renderTimer) {
    clearInterval(renderTimer);
    renderTimer = null;
  }
  stopConnectionsUpdates();
}

function resumeMonitoringUpdates() {
  if (!monitoringMounted || !monitoringVisibilityPaused) return;
  monitoringVisibilityPaused = false;
  if (serviceAvailability === 'running' || serviceAvailability === 'stopped') {
    startConnectionsUpdates();
  }
  if (!renderTimer) {
    renderTimer = setInterval(() => {
      if (
        monitoringPaused ||
        activeTab !== 'active' ||
        activeConnections.size === 0 ||
        (typeof document !== 'undefined' && document.hidden)
      ) {
        return;
      }
      renderConnections();
    }, RENDER_INTERVAL_MS);
  }
}

if (
  typeof document !== 'undefined' &&
  typeof document.addEventListener === 'function'
) {
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) {
      pauseMonitoringUpdates();
    } else {
      resumeMonitoringUpdates();
    }
  });
}

function onPageUnmount() {
  monitoringMounted = false;
  monitoringMountId += 1;
  monitoringVisibilityPaused = false;
  setDropdownOpen(null);
  dnsBlockStatsController.unmount();

  if (renderTimer) {
    clearInterval(renderTimer);
    renderTimer = null;
  }

  stopConnectionsUpdates();
  serviceStateUnsubscribe?.();
  serviceStateUnsubscribe = null;
  layoutChangeUnsubscribe?.();
  layoutChangeUnsubscribe = null;

  document.removeEventListener('selectionchange', flushRenderAfterSelection);
  document.removeEventListener('copy', handleMonitoringValueCopy);
  document.removeEventListener('mousedown', handleDocumentPointerDown);
  document.removeEventListener('keydown', handleDocumentKeyDown);
}

function registerLifecycleListeners() {
  if (monitoringLifecycleRegistered) {
    return;
  }

  monitoringLifecycleRegistered = true;

  store.subscribe(
    (next: StoreType, prev: StoreType, diff: Partial<StoreType>) => {
      if (
        diff.tabService &&
        next.tabService.current !== prev.tabService.current
      ) {
        const isMonitoringVisible = next.tabService.current === 'monitoring';

        if (isMonitoringVisible) {
          return onPageMount();
        }

        if (!isMonitoringVisible) {
          return onPageUnmount();
        }
      }
    },
  );
}

export async function initController(
  controllerDependencies: MonitoringControllerDependencies = {},
): Promise<void> {
  dependencies = {
    ...dependencies,
    ...controllerDependencies,
  };

  registerLifecycleListeners();

  if (monitoringControllerInitialized) {
    onMount('monitoring-status')
      .then(() => {
        if (monitoringMounted) {
          bindControls();
          renderControls();
          renderConnections();
        }
      })
      .catch((error) => {
        logger.error('[MONITORING]', 'initController refresh failed', error);
      });
    return;
  }

  monitoringControllerInitialized = true;

  onMount('monitoring-status')
    .then(() => {
      if (
        store.get().tabService.current === 'monitoring' ||
        isActiveLuciTab('monitoring')
      ) {
        return onPageMount();
      }
    })
    .catch((error) => {
      logger.error('[MONITORING]', 'initController failed', error);
    });
}

export {
  applyCoreAndConntrackSnapshot,
  buildRouteDisplayNames,
  getRouteDisplayNameByTag,
  getRoute,
  renderControls,
};
