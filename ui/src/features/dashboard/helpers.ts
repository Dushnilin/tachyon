import type {
  Edition,
  EditionCapabilities,
  JsonRecord,
  RuntimeSectionStateResponse,
  StoreSnapshot,
  UiPrefs,
} from '../../api/types';
import { tr } from '../../i18n';

export type DashboardWidgetId =
  | 'kpi'
  | 'traffic_chart'
  | 'system_status'
  | 'router_services'
  | 'inbounds'
  | 'adblock'
  | 'active_clients'
  | 'routing_sections';

export type DashboardPresetId =
  | 'standard'
  | 'command_center'
  | 'noc_analytics'
  | 'bento_cards'
  | 'minimal_zen'
  | 'custom';

export interface DashboardWidgetPlacement {
  id: DashboardWidgetId;
  enabled: boolean;
  width: 'full' | 'half';
  view?: string;
}

export interface DashboardLayoutConfig {
  preset: DashboardPresetId;
  widgets: DashboardWidgetPlacement[];
}

export interface DashboardSectionTypeFilter {
  proxy: boolean;
  dpi: boolean;
  dns: boolean;
  direct: boolean;
  block: boolean;
}

export const SECTION_TYPES_STORAGE_KEY = 'tachyon_dashboard_section_types_v1';
export const INBOUNDS_COLLAPSE_STORAGE_KEY = 'tachyon_inbounds_collapsed_dashboard';
export const PRIVACY_MODE_STORAGE_KEY = 'tachyon_privacy_mode_v1';

export const DEFAULT_SECTION_TYPE_FILTER: DashboardSectionTypeFilter = {
  proxy: true,
  dpi: true,
  dns: false,
  direct: false,
  block: false,
};

export const DEFAULT_WIDGET_PLACEMENTS: DashboardWidgetPlacement[] = [
  { id: 'kpi', enabled: true, width: 'full', view: 'cards' },
  { id: 'traffic_chart', enabled: true, width: 'half', view: 'area' },
  { id: 'system_status', enabled: true, width: 'half', view: 'card' },
  { id: 'router_services', enabled: true, width: 'full', view: 'strip' },
  { id: 'inbounds', enabled: true, width: 'full', view: 'collapsible' },
  { id: 'adblock', enabled: true, width: 'full', view: 'compact_bar' },
  { id: 'active_clients', enabled: true, width: 'full', view: 'collapsible' },
  { id: 'routing_sections', enabled: true, width: 'full', view: 'rows' },
];

export const DASHBOARD_PRESET_ALIASES: Record<string, Exclude<DashboardPresetId, 'custom'>> = {
  classic: 'standard',
  compact: 'command_center',
  ops: 'noc_analytics',
  wide: 'bento_cards',
  minimal: 'minimal_zen',
};

export function normalizeDashboardPresetId(raw: unknown): DashboardPresetId {
  const s = typeof raw === 'string' ? raw.trim().toLowerCase() : '';
  if (s === 'standard' || s === 'command_center' || s === 'noc_analytics' || s === 'bento_cards' || s === 'minimal_zen' || s === 'custom') {
    return s;
  }
  return DASHBOARD_PRESET_ALIASES[s] ?? 'standard';
}

export { computeAutoFullWidgetIds } from '../../helpers/dashboardCatalog';

export interface TrafficHistoryPoint {
  ts: number;
  down: number;
  up: number;
}

export interface KpiMetrics {
  activeClients: number;
  activeConnections: number;
  activeSections: number;
  isLiteMode: boolean;
  proxyMode: string;
  downloadTotal: number;
  uploadTotal: number;
  downSpeed: number;
  upSpeed: number;
  avgLatencyMs: number;
  clientsHistory: number[];
  sectionsHistory: number[];
  trafficHistory: number[];
  latencyHistory: number[];
}

export interface ConnectionClient {
  ip: string;
  name: string;
  count: number;
  download: number;
  upload: number;
}

export interface TopDomainItem {
  domain: string;
  count: number;
  traffic: number;
}

export interface SectionMemberItem {
  tag: string;
  label: string;
  protocol: string;
  transport?: string;
  latencyMs: number;
  level?: number;
  levelName?: string;
  levelIndex?: number;
  active: boolean;
  sourceKey?: string;
  sourceName?: string;
  prefix?: string;
  prefixBg?: string;
  prefixColor?: string;
  hidden?: boolean;
  isAutoGroup?: boolean;
  groupKind?: 'urltest' | 'priority';
  groupTag?: string;
  exitCountry?: string;
  exitIp?: string;
  pinnedDomains?: string[];
}

export interface SubscriptionTrafficInfo {
  upload: number;
  download: number;
  used: number;
  total: number;
  remaining: number;
  isUnlimited: boolean;
}

export interface SubscriptionMetaItem {
  sourceId: string;
  sourceIndex: number;
  sourceKey: string;
  title: string;
  nodeCount: number;
  hiddenCount: number;
  totalCount: number;
  updatedAt?: number;
  expire?: number;
  refillAt?: number;
  traffic: SubscriptionTrafficInfo;
  webPageUrl?: string;
  supportUrl?: string;
  infoUrl?: string;
  announce?: string;
  guardStatus?: string;
  guardReason?: string;
  impactedSections?: string[];
  hidden?: boolean;
}

export interface NodeTelemetryInfo {
  ewma_rtt_ms?: number;
  jitter_ms?: number;
  loss_penalty?: number;
  penalty_ms?: number;
  quarantined?: boolean;
  quarantine_rem_s?: number;
  fail_count?: number;
  score?: number;
  last_error?: string;
}

export interface AutoGroupInfo {
  groupTag: string;
  displayName: string;
  kind: 'urltest' | 'priority';
  outbounds: string[];
  activeTag: string;
  latencyMs?: number;
  selectionMode: 'auto' | 'manual';
  url?: string;
  testingUrls: string[];
  multiUrlStrategy?: string;
  interval?: string;
  tolerance?: number;
  idleTimeout?: string;
  activeCheckInterval?: string;
  recoveryCheckInterval?: string;
  checkTimeout?: string;
  pickFastest?: boolean;
  switchToFasterSamePriority?: boolean;
  fastestCheckInterval?: string;
  interruptExistConnections?: boolean;
  fallbackActive?: boolean;
  passedUrls?: number;
  totalUrls?: number;
  urlDelays?: Record<string, Record<string, number>>;
  updatedAt?: number;
  levels: Array<{
    id: string;
    displayName: string;
    order: number;
    direct: boolean;
    outbounds: string[];
  }>;
  telemetry?: Record<string, NodeTelemetryInfo>;
}

export interface ConditionSummaryItem {
  id: string;
  name: string;
  type: string;
  op: 'AND' | 'OR';
  negated: boolean;
  chips: string[];
}

export interface DirectRuleGroup {
  label: string;
  items: string[];
}

export interface BalancerSummaryItem {
  id: string;
  name: string;
  type: string;
  interval?: string;
  tolerance?: number;
  nodesCount: number;
  activeTag?: string;
  groupTag?: string;
}

export interface SectionServiceStatus {
  status: 'running' | 'conflict' | 'stopped' | 'unconfigured';
  restarts: number;
  unstable: boolean;
  message: string;
}

export interface TempOverrideEntry {
  section_id: string;
  section_label?: string;
  target_tag: string;
  revert_tag: string;
  created_at: number;
  expires_at: number;
  remaining_secs: number;
  ttl_secs: number;
  reason: string;
}

export const TEMP_OVERRIDE_PRESETS = [
  { labelRu: '5 мин', labelEn: '5m', secs: 300 },
  { labelRu: '15 мин', labelEn: '15m', secs: 900 },
  { labelRu: '30 мин', labelEn: '30m', secs: 1800 },
  { labelRu: '1 час', labelEn: '1h', secs: 3600 },
  { labelRu: '4 часа', labelEn: '4h', secs: 14400 },
] as const;

export const RECENT_CLIENT_TTL_MS = 45_000;

export interface DashboardSectionItem {
  id: string;
  name: string;
  label: string;
  icon?: string;
  iconDomain?: string;
  category: keyof DashboardSectionTypeFilter;
  engineLabel: string;
  engineBadges: string[];
  protocolBadge: string;
  extraCount: number;
  transportBadges: string[];
  desyncPresetLabel?: string;
  protocolSummary: string;
  subtitle: string;
  col2Label: string;
  col2Value: string;
  col3Label: string;
  strategyType: 'urltest' | 'priority' | 'selector' | 'direct' | 'desync' | 'dns' | 'block';
  strategyLabel: string;
  activeSelectorTag?: string;
  activeTag: string;
  activeNodeLabel: string;
  download: number;
  upload: number;
  connections: number;
  latencyMs: number;
  hidden: boolean;
  hideTrafficAndConns: boolean;
  members: SectionMemberItem[];
  subscriptionMeta: SubscriptionMetaItem[];
  subscriptionSourceCount: number;
  autoGroups: AutoGroupInfo[];
  conditionRefs: string[];
  conditionSummaries: ConditionSummaryItem[];
  directRuleGroups: DirectRuleGroup[];
  balancerSummaries: BalancerSummaryItem[];
  serviceStatus?: SectionServiceStatus;
  serverDomainRules: string[];
  sectionOrderIndex: number;
  prefixBg?: string;
  prefixColor?: string;
}

export interface InboundConnectedClient {
  ip: string;
  name: string;
  activeConns: number;
  upload: number;
  download: number;
  targets: string[];
  chain: string;
  isOnline: boolean;
  lastSeenAt: number;
}

export interface InboundRuntimeStats {
  activeConns: number;
  activeClientsCount: number;
  download: number;
  upload: number;
  downSpeed: number;
  upSpeed: number;
  clients: InboundConnectedClient[];
}

export interface ServerInboundItem {
  id: string;
  label: string;
  country: string;
  enabled: boolean;
  protocol: string;
  protocolShort: string;
  security: string;
  transport: string;
  port: string;
  publicPort: string;
  behindReverseProxy: boolean;
  error?: string;
  stats: InboundRuntimeStats;
}

export interface InboundSummary {
  enabledCount: number;
  totalCount: number;
  totalActiveClients: number;
  totalActiveConns: number;
  totalDownload: number;
  totalUpload: number;
  totalDownSpeed: number;
  totalUpSpeed: number;
  servers: ServerInboundItem[];
}

export interface ServiceEntryInfo {
  running: boolean;
  pid?: number;
  memoryMb?: number;
  uptimeSeconds?: number;
  uptimePretty?: string;
}

export interface DashboardServicesInfo {
  tachyonRunning: boolean;
  liteMode: boolean;
  isEntware: boolean;
  cpuLoadPercent: number | null;
  cpuTempC: number | null;
  tachyon: ServiceEntryInfo;
  tachyonCore: ServiceEntryInfo;
  dnsmasq: ServiceEntryInfo | null;
}

export interface ExitCountryData {
  ok?: boolean;
  country_code?: string;
  ip?: string;
  source?: string;
  active_node?: string;
  error?: string;
}

export interface RoutingProfileItem {
  id: string;
  name: string;
  enabled: boolean;
}

export interface RoutingProfilesOverview {
  mode: string;
  active_profile: string;
  reason?: string;
  profiles: RoutingProfileItem[];
}

export type AdblockPeriod = '1h' | '24h' | '7d';

export interface AdblockDomainStat {
  domain: string;
  count: number;
  matched_rule: string;
  list_source: string;
  last_seen: number;
}

export interface AdblockClientStat {
  client_ip: string;
  client_name: string;
  blocked_count: number;
  unique_domains: number;
  last_seen: number;
  top_domains?: Array<{ domain: string; count: number }>;
}

export interface AdblockEventItem {
  timestamp_unix: number;
  client_ip: string;
  client_name: string;
  domain: string;
  matched_rule: string;
  list_source: string;
}

export interface AdblockStats {
  ok: boolean;
  period: AdblockPeriod;
  total_blocked: number;
  unique_domains: number;
  unique_clients: number;
  top_domains: AdblockDomainStat[];
  clients: AdblockClientStat[];
  recent_events: AdblockEventItem[];
  disabled?: boolean;
  error?: boolean;
}

export function asRecord(value: unknown): JsonRecord {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? (value as JsonRecord)
    : {};
}

export function asString(value: unknown, fallback = ''): string {
  return typeof value === 'string'
    ? value
    : typeof value === 'number' && Number.isFinite(value)
      ? String(value)
      : fallback;
}

export function asNumber(value: unknown, fallback = 0): number {
  if (typeof value === 'number' && Number.isFinite(value)) return value;
  if (typeof value === 'string' && value.trim()) {
    const parsed = Number(value);
    if (Number.isFinite(parsed)) return parsed;
  }
  return fallback;
}

export function asBool(value: unknown, fallback = false): boolean {
  if (typeof value === 'boolean') return value;
  if (typeof value === 'number') return value !== 0;
  if (typeof value === 'string') {
    const s = value.trim().toLowerCase();
    if (s === '1' || s === 'true' || s === 'yes' || s === 'on') return true;
    if (s === '0' || s === 'false' || s === 'no' || s === 'off') return false;
  }
  return fallback;
}

export function prettyBytes(bytes: number): string {
  const n = Math.max(0, Number.isFinite(bytes) ? bytes : 0);
  if (n < 1024) return `${Math.round(n)} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let val = n / 1024;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  const decimals = val >= 100 ? 0 : val >= 10 ? 1 : 2;
  return `${val.toFixed(decimals)} ${units[idx]}`;
}

export function formatCompactCount(value: number): string {
  const n = Math.max(0, Math.round(Number(value) || 0));
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 10_000) return `${Math.round(n / 1000)}k`;
  if (n >= 1_000) return `${(n / 1000).toFixed(1)}k`;
  return String(n);
}

export function countryCodeToFlag(code: string): string {
  const clean = code.trim().toUpperCase();
  if (!/^[A-Z]{2}$/.test(clean)) return '';
  return String.fromCodePoint(
    0x1f1e6 + clean.charCodeAt(0) - 65,
    0x1f1e6 + clean.charCodeAt(1) - 65,
  );
}

export function maskIp(ip: string, privacyEnabled: boolean): string {
  const trimmed = ip.trim();
  if (!trimmed || !privacyEnabled) return trimmed;
  return trimmed.includes(':') ? '••••:••••:••••' : '•••.•••.•••.•••';
}

export function readPrivacyMode(): boolean {
  try {
    if (typeof document !== 'undefined' && document.body) {
      if (
        document.body.dataset.tachyonPrivacy === 'true' ||
        document.body.classList.contains('tachyon-privacy-mode')
      ) {
        return true;
      }
    }
    if (typeof localStorage !== 'undefined') {
      return localStorage.getItem(PRIVACY_MODE_STORAGE_KEY) === 'true';
    }
  } catch {
    // ignore storage errors
  }
  return false;
}

export function formatUptime(seconds?: number, pretty?: string): string {
  if (pretty && pretty.trim()) return pretty.trim();
  if (!seconds || !Number.isFinite(seconds) || seconds <= 0) return '';
  const total = Math.floor(seconds);
  const days = Math.floor(total / 86400);
  const hours = Math.floor((total % 86400) / 3600);
  const mins = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${mins}m`;
  if (mins > 0) return `${mins}m`;
  return `${Math.max(1, secs)}s`;
}

export function formatTrafficModeLabel(
  settings?: JsonRecord,
  system?: JsonRecord,
): string {
  const rawMode = asString(
    system?.inbound_mode ?? system?.proxy_mode ?? settings?.inbound_mode ?? settings?.proxy_mode,
    'tproxy',
  )
    .trim()
    .toLowerCase();
  const tunStack = asString(system?.tun_stack ?? settings?.tun_stack).trim().toLowerCase();
  const base =
    rawMode === 'tun'
      ? tunStack
        ? `TUN (${tunStack})`
        : 'TUN'
      : rawMode === 'socks'
        ? 'SOCKS/HTTP'
        : rawMode === 'ebpf'
          ? 'eBPF TC'
          : rawMode === 'redirect'
            ? 'Redirect'
            : 'TProxy';
  const fakeIpRaw = system?.fakeip_enabled ?? settings?.fakeip_enabled;
  const fakeIpEnabled = fakeIpRaw === undefined ? true : asBool(fakeIpRaw, true);
  return fakeIpEnabled ? `${base} + Fake-IP` : base;
}

export function formatIpv6Badge(settings?: JsonRecord, system?: JsonRecord): {
  label: string;
  tone: 'ok' | 'warn' | 'muted';
  tooltip: string;
} {
  const rawMode = asString(system?.ipv6_mode ?? settings?.ipv6_mode, 'auto')
    .trim()
    .toLowerCase();
  const ipv6Mode =
    rawMode === 'off' || rawMode === 'disabled' || rawMode === 'none' || rawMode === 'ipv4_only'
      ? 'off'
      : rawMode === 'dual_stack' || rawMode === 'ipv4_ipv6' || rawMode === 'on' || rawMode === 'full'
        ? 'dual_stack'
        : rawMode === 'tunnel_over_v4' || rawMode === 'v6_over_v4' || rawMode === 'tunnel'
          ? 'tunnel_over_v4'
          : 'auto';

  const pdFirst =
    Array.isArray(system?.wan6_pd) && system.wan6_pd.length > 0
      ? asString(system.wan6_pd[0])
      : '';
  const wan6 = asString(system?.wan6_prefix ?? system?.wan6_label ?? pdFirst ?? system?.wan_ipv6).trim();
  const fakeIp6Range = asString(
    system?.fakeip_inet6_range ??
      system?.fakeip6_range ??
      settings?.fakeip_inet6_range ??
      settings?.fakeip6_range,
    '2001:2::/48',
  ).trim();
  const fakeIpEnabled = asBool(system?.fakeip_enabled ?? settings?.fakeip_enabled, true);
  const leakGuardActive = asBool(
    system?.leak_guard_active ?? system?.ipv6_leak_guard ?? settings?.ipv6_leak_guard,
    true,
  );

  const rawEff = asString(system?.ipv6_effective_state).trim().toLowerCase();
  let effectiveState: 'disabled' | 'leak_guard' | 'tunnel_over_v4' | 'full';
  if (
    rawEff === 'disabled' ||
    rawEff === 'leak_guard' ||
    rawEff === 'tunnel_over_v4' ||
    rawEff === 'full'
  ) {
    effectiveState = rawEff;
  } else if (ipv6Mode === 'off') {
    effectiveState = leakGuardActive ? 'leak_guard' : 'disabled';
  } else if (ipv6Mode === 'tunnel_over_v4') {
    effectiveState = 'tunnel_over_v4';
  } else if (ipv6Mode === 'dual_stack') {
    effectiveState = 'full';
  } else {
    effectiveState = wan6 ? 'full' : leakGuardActive ? 'leak_guard' : 'disabled';
  }

  let modeLabel: string;
  if (effectiveState === 'full') {
    modeLabel =
      ipv6Mode === 'auto'
        ? tr('IPv4 + IPv6: Авто (Dual-Stack)', 'IPv4 + IPv6: Auto (Dual-Stack)')
        : tr('IPv4 + IPv6: Двойной стек (Dual-Stack)', 'IPv4 + IPv6: Full Dual-Stack');
  } else if (effectiveState === 'tunnel_over_v4') {
    modeLabel = tr('IPv4 + IPv6: Через IPv4-туннель', 'IPv4 + IPv6: Over IPv4 Tunnel');
  } else if (effectiveState === 'leak_guard') {
    modeLabel =
      ipv6Mode === 'auto'
        ? tr('IPv4 + IPv6: Авто (IPv4 + Leak Guard)', 'IPv4 + IPv6: Auto (IPv4 + Leak Guard)')
        : tr('Только IPv4 (без IPv6 на устройствах)', 'IPv4 Only (no IPv6 on LAN devices)');
  } else {
    modeLabel = tr('Только IPv4 (без IPv6 на устройствах)', 'IPv4 Only (no IPv6 on LAN devices)');
  }

  const parts: string[] = [modeLabel];
  if (wan6) {
    parts.push(`WAN6 ${wan6}`);
  } else if (fakeIpEnabled && effectiveState !== 'disabled') {
    parts.push(`FakeIPv6 ${fakeIp6Range}`);
  }
  if (leakGuardActive) {
    parts.push('Leak Guard');
  }
  const tone =
    leakGuardActive || effectiveState === 'full' || effectiveState === 'tunnel_over_v4'
      ? 'ok'
      : effectiveState === 'disabled'
        ? 'muted'
        : 'warn';
  const tooltip = [
    `${tr('Режим', 'Mode')}: ${ipv6Mode} (${effectiveState})`,
    `WAN6: ${wan6 || tr('не обнаружен', 'not detected')}`,
    `FakeIPv6: ${fakeIpEnabled ? fakeIp6Range : tr('выкл', 'off')}`,
    `Leak Guard: ${leakGuardActive ? tr('вкл', 'on') : tr('выкл', 'off')}`,
  ].join(' | ');
  return { label: parts.join(' · '), tone, tooltip };
}

export function formatActiveServersCount(enabled: number, total: number): string {
  if (enabled === total) {
    const isOne = enabled % 10 === 1 && enabled % 100 !== 11;
    return `${enabled} ${tr(isOne ? 'активный' : 'активных', 'active')}`;
  }
  return `${enabled} / ${total} ${tr('активных', 'active')}`;
}

export function loadSectionTypeFilter(): DashboardSectionTypeFilter {
  try {
    if (typeof localStorage !== 'undefined') {
      const raw = localStorage.getItem(SECTION_TYPES_STORAGE_KEY);
      if (raw) {
        const parsed = JSON.parse(raw) as Partial<DashboardSectionTypeFilter>;
        return {
          proxy: parsed.proxy !== false,
          dpi: parsed.dpi !== false,
          dns: Boolean(parsed.dns),
          direct: Boolean(parsed.direct),
          block: Boolean(parsed.block),
        };
      }
    }
  } catch {
    // ignore storage errors
  }
  return { ...DEFAULT_SECTION_TYPE_FILTER };
}

export function saveSectionTypeFilter(filter: DashboardSectionTypeFilter): void {
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(SECTION_TYPES_STORAGE_KEY, JSON.stringify(filter));
    }
  } catch {
    // ignore storage errors
  }
}

export function parseDashboardLayout(prefs?: UiPrefs): DashboardLayoutConfig {
  const rawLayout = prefs?.dashboard_layout;
  const preset = normalizeDashboardPresetId(rawLayout?.preset);
  const rawWidgets = Array.isArray(rawLayout?.widgets) ? rawLayout.widgets : [];
  const seen = new Set<DashboardWidgetId>();
  const validIds = new Set<DashboardWidgetId>(DEFAULT_WIDGET_PLACEMENTS.map((w) => w.id));
  const widgets: DashboardWidgetPlacement[] = [];

  for (const item of rawWidgets) {
    const rec = asRecord(item);
    const id = asString(rec.id) as DashboardWidgetId;
    if (!validIds.has(id) || seen.has(id)) continue;
    seen.add(id);
    const def = DEFAULT_WIDGET_PLACEMENTS.find((w) => w.id === id);
    const rawView = asString(rec.view, def?.view ?? 'default');
    widgets.push({
      id,
      enabled: rec.enabled === undefined ? (def?.enabled ?? true) : asBool(rec.enabled, true),
      width: rec.width === 'half' ? 'half' : rec.width === 'full' ? 'full' : (def?.width ?? 'full'),
      view: id === 'inbounds' && rawView === 'expanded' ? 'expanded_cards' : rawView,
    });
  }

  for (const def of DEFAULT_WIDGET_PLACEMENTS) {
    if (!seen.has(def.id)) {
      widgets.push({ ...def });
    }
  }

  return { preset, widgets };
}

export function isServerInboundsEnabled(
  edition: Edition,
  capabilities: EditionCapabilities,
): boolean {
  if (edition !== 'full') return false;
  if (capabilities.server_inbounds === false) return false;
  return true;
}

export function isAdguardEnabled(capabilities: EditionCapabilities): boolean {
  return capabilities.adguard_hosts !== false;
}

export function parseServicesInfo(
  status: JsonRecord | null,
  telemetry: JsonRecord | null,
  bootstrapLive: JsonRecord | null,
  bootstrapSystem?: JsonRecord | null,
): DashboardServicesInfo {
  const live = asRecord(telemetry?.live ?? bootstrapLive);
  const serviceNode = asRecord(live.service);
  const tachyonNode = asRecord(serviceNode.tachyon);
  const coreNode = asRecord(serviceNode.tachyon_core ?? live.core_service ?? live.tachyon_core);
  const dnsmasqNode = serviceNode.dnsmasq ?? live.dnsmasq ?? status?.dnsmasq;
  const sys = asRecord(telemetry?.system ?? bootstrapSystem);
  const platform = asRecord(status?.platform_info);

  const coreRunning = asBool(
    live.core_running ??
      status?.core_running ??
      status?.running ??
      coreNode.running ??
      tachyonNode.running,
    false,
  );
  const tachyonRunning = asBool(
    status?.running ?? tachyonNode.running ?? coreRunning,
    coreRunning,
  );
  const liteMode = asBool(status?.lite_mode ?? tachyonNode.lite_mode, false);
  const isEntware = asBool(
    platform.is_entware ?? sys.platform === 'entware',
    false,
  );

  const cpuLoadRaw =
    status?.cpu_load_percent ?? tachyonNode.cpu_load_percent ?? sys.cpu_load_percent;
  const cpuTempRaw = status?.cpu_temp_c ?? tachyonNode.cpu_temp_c ?? sys.cpu_temp_c;
  const cpuLoadPercent =
    typeof cpuLoadRaw === 'number' && Number.isFinite(cpuLoadRaw)
      ? Math.max(0, Math.min(100, Math.round(cpuLoadRaw)))
      : null;
  const cpuTempC =
    typeof cpuTempRaw === 'number' && Number.isFinite(cpuTempRaw) && cpuTempRaw > 0
      ? Math.round(cpuTempRaw)
      : null;

  const bytesToMb = (bytes: number): number =>
    bytes > 0 ? Math.max(1, Math.round(bytes / (1024 * 1024))) : 0;

  const tachyonMemMb =
    asNumber(status?.memory_rss_mb ?? tachyonNode.memory_rss_mb, 0) ||
    bytesToMb(asNumber(live.daemon_rss_bytes, 0)) ||
    bytesToMb(asNumber(sys.panel_rss_bytes, 0));
  const tachyonUptimeSec = asNumber(
    status?.uptime_seconds ?? tachyonNode.uptime_seconds ?? live.daemon_uptime_secs,
    0,
  );

  const coreMemMb =
    asNumber(coreNode.memory_rss_mb, 0) || bytesToMb(asNumber(live.core_rss_bytes, 0));
  const coreUptimeSec = asNumber(
    live.core_uptime_secs ?? coreNode.uptime_seconds,
    0,
  );
  const corePid = asNumber(live.core_pid ?? coreNode.pid, 0) || undefined;

  let dnsmasq: ServiceEntryInfo | null = null;
  if (!isEntware) {
    if (dnsmasqNode && typeof dnsmasqNode === 'object') {
      const dm = asRecord(dnsmasqNode);
      const dmSec = asNumber(dm.uptime_seconds ?? dm.uptime_secs, 0);
      dnsmasq = {
        running: asBool(dm.running, false),
        pid: asNumber(dm.pid, 0) || undefined,
        memoryMb: asNumber(dm.memory_rss_mb, 0) || undefined,
        uptimeSeconds: dmSec || undefined,
        uptimePretty: formatUptime(dmSec, asString(dm.uptime_pretty)),
      };
    } else if (live.dns_healthy !== undefined) {
      dnsmasq = {
        running: asBool(live.dns_healthy, false),
      };
    }
  }

  return {
    tachyonRunning,
    liteMode,
    isEntware,
    cpuLoadPercent,
    cpuTempC,
    tachyon: {
      running: tachyonRunning,
      pid: asNumber(status?.pid ?? tachyonNode.pid, 0) || undefined,
      memoryMb: tachyonMemMb || undefined,
      uptimeSeconds: tachyonUptimeSec || undefined,
      uptimePretty: formatUptime(
        tachyonUptimeSec,
        asString(status?.uptime_pretty ?? tachyonNode.uptime_pretty),
      ),
    },
    tachyonCore: {
      running: asBool(live.core_running ?? coreNode.running, coreRunning),
      pid: corePid,
      memoryMb: coreMemMb || undefined,
      uptimeSeconds: coreUptimeSec || undefined,
      uptimePretty: formatUptime(coreUptimeSec, asString(coreNode.uptime_pretty)),
    },
    dnsmasq,
  };
}

const SERVER_INBOUND_TAG_RE =
  /(?:^|\/)(?:srv-([A-Za-z0-9_.-]+?)|server-([A-Za-z0-9_.-]+)-in)(?:-inner)?$/;
const SERVER_INBOUND_RULE_RE =
  /inbound=\[?(?:srv-([A-Za-z0-9_.-]+?)|server-([A-Za-z0-9_.-]+)-in)(?:-inner)?(?=$|[\s\],)])/;

const SHORT_PROTO_LABELS: Record<string, string> = {
  vless: 'VLESS',
  vmess: 'VMess',
  trojan: 'Trojan',
  shadowsocks: 'SS',
  socks: 'SOCKS5',
  http: 'HTTP',
  mixed: 'Mixed',
  hysteria2: 'HY2',
  tuic: 'TUIC',
  anytls: 'AnyTLS',
  naive: 'Naive',
  awg: 'AWG',
  tailscale: 'Tailscale',
};

function extractInboundIdFromConn(conn: JsonRecord): string | null {
  const meta = asRecord(conn.metadata);
  const candidates = [meta.inbound, meta.inboundName, meta.inboundTag, meta.type];
  for (const c of candidates) {
    const val = asString(c).trim();
    if (!val) continue;
    const match = val.match(SERVER_INBOUND_TAG_RE);
    const id = match?.[1] ?? match?.[2];
    if (id) return id;
  }
  const rule = asString(conn.rule);
  if (rule) {
    const match = rule.match(SERVER_INBOUND_RULE_RE);
    const id = match?.[1] ?? match?.[2];
    if (id) return id;
  }
  return null;
}

export interface ParsedConnectionsSnapshot {
  downloadTotal: number;
  uploadTotal: number;
  totalConnections: number;
  clients: ConnectionClient[];
  topDomains: TopDomainItem[];
  trafficByChain: Map<string, { download: number; upload: number; count: number }>;
  inboundStats: Map<string, InboundRuntimeStats>;
  inboundRawConns: Array<{
    id: string;
    serverId: string;
    clientIp: string;
    clientName: string;
    upload: number;
    download: number;
    target: string;
    chain: string;
  }>;
  deviceNames: Map<string, string>;
}

export interface InboundRateTracker {
  lastTs: number;
  totalDown: number;
  totalUp: number;
  byServer: Map<string, { down: number; up: number }>;
  seenConns: Map<
    string,
    {
      serverId: string;
      clientIp: string;
      clientName: string;
      upload: number;
      download: number;
      target: string;
      chain: string;
      lastSeenAt: number;
    }
  >;
  closedServerTotals: Map<string, { upload: number; download: number }>;
  closedClientTotals: Map<
    string,
    Map<
      string,
      { name: string; upload: number; download: number; lastTarget: string; lastChain: string; lastSeenAt: number }
    >
  >;
}

export function createInboundRateTracker(): InboundRateTracker {
  return {
    lastTs: 0,
    totalDown: 0,
    totalUp: 0,
    byServer: new Map(),
    seenConns: new Map(),
    closedServerTotals: new Map(),
    closedClientTotals: new Map(),
  };
}

export function formatRemainingTtl(remainingSecs: number): string {
  const safe = Math.max(0, Math.floor(remainingSecs));
  const isRu =
    typeof document !== 'undefined' &&
    (document.documentElement?.lang || '').toLowerCase().startsWith('ru');
  if (safe < 60) return `${safe} ${isRu ? 'с' : 's'}`;
  const mins = Math.ceil(safe / 60);
  if (mins < 60) return `${mins} ${isRu ? 'мин' : 'm'}`;
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  if (remMins === 0) return `${hours} ${isRu ? 'ч' : 'h'}`;
  return `${hours}${isRu ? 'ч' : 'h'} ${remMins}${isRu ? 'м' : 'm'}`;
}

export function decodeSubHeaderValue(raw?: string | null): string {
  const s = typeof raw === 'string' ? raw.trim() : '';
  if (!s || !s.toLowerCase().startsWith('base64:')) return s;
  const enc = s.slice(7).trim();
  if (!enc) return s;
  try {
    let b64 = enc.replace(/-/g, '+').replace(/_/g, '/');
    const pad = b64.length % 4;
    if (pad === 1) return s;
    if (pad) b64 += '='.repeat(4 - pad);
    const bin = atob(b64);
    const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes).trim() || s;
  } catch {
    return s;
  }
}

export function formatListSourceLabel(raw: string): string {
  const clean = String(raw || '').trim();
  if (!clean) return '';
  const tail = clean.split(/[\\/]/).pop() ?? clean;
  return tail.replace(/\.(?:trs|srs|txt|list)$/i, '');
}

export function nodeLatencyTone(ms: number): 'fast' | 'medium' | 'slow' | 'neutral' {
  if (ms === 0 || Number.isNaN(ms)) return 'neutral';
  if (ms < 0) return 'slow';
  if (ms < 800) return 'fast';
  if (ms < 1500) return 'medium';
  return 'slow';
}

const REGION_BY_COUNTRY: Record<string, string> = (() => {
  const m: Record<string, string> = {};
  for (const [r, cs] of [
    ['EU', 'DE NL FI SE NO DK PL CZ FR GB UK IT ES PT AT CH BE IE LV LT EE RO BG HU SK HR SI GR LU IS UA MD'],
    ['CIS', 'BY RU KZ AM GE AZ UZ KG'], ['NA', 'US CA MX'], ['SA', 'BR AR CL CO'],
    ['AS', 'JP SG HK KR TW IN TH VN ID MY PH'], ['ME', 'TR AE IL SA QA'], ['OC', 'AU NZ'], ['AF', 'ZA EG NG'],
  ] as const) {
    for (const c of cs.split(' ')) m[c] = r;
  }
  return m;
})();

export const COUNTRY_NAME_BY_CODE: Record<string, [string, string]> = Object.fromEntries(
  'DE:Германия:Germany|NL:Нидерланды:Netherlands|FI:Финляндия:Finland|SE:Швеция:Sweden|NO:Норвегия:Norway|PL:Польша:Poland|FR:Франция:France|GB:Великобритания:UK|UK:Великобритания:UK|CH:Швейцария:Switzerland|AT:Австрия:Austria|CZ:Чехия:Czechia|ES:Испания:Spain|IT:Италия:Italy|EE:Эстония:Estonia|LV:Латвия:Latvia|LT:Литва:Lithuania|RO:Румыния:Romania|US:США:USA|CA:Канада:Canada|TR:Турция:Turkey|AE:ОАЭ:UAE|IL:Израиль:Israel|JP:Япония:Japan|SG:Сингапур:Singapore|HK:Гонконг:Hong Kong|KR:Корея:Korea|KZ:Казахстан:Kazakhstan|RU:Россия:Russia|BY:Беларусь:Belarus|UA:Украина:Ukraine|MD:Молдова:Moldova|AM:Армения:Armenia|GE:Грузия:Georgia|AU:Австралия:Australia|BR:Бразилия:Brazil|IN:Индия:India|CN:Китай:China'
    .split('|')
    .map((e) => {
      const [c, ru, en] = e.split(':');
      return [c, [ru, en]];
    }),
);

const FLAG_PAIR_EXTRACT_RE = /([\u{1F1E6}-\u{1F1FF}]{2})/u;
const COUNTRY_CODE_EXTRACT_RE = new RegExp(
  `(?:^|[\\s[\\]()\\-_+,/|:.])(${Object.keys(COUNTRY_NAME_BY_CODE).join('|')})(?:$|[\\s[\\]()\\-_+,/|:.])`,
  'i',
);

export function extractCountryFromLabel(label: string): string {
  const m = FLAG_PAIR_EXTRACT_RE.exec(label || '');
  if (m) {
    const chars = Array.from(m[1]);
    if (chars.length === 2) {
      const a = chars[0].codePointAt(0) ?? 0;
      const b = chars[1].codePointAt(0) ?? 0;
      if (a >= 0x1f1e6 && a <= 0x1f1ff && b >= 0x1f1e6 && b <= 0x1f1ff) {
        return String.fromCharCode(65 + a - 0x1f1e6, 65 + b - 0x1f1e6);
      }
    }
  }
  const codeMatch = COUNTRY_CODE_EXTRACT_RE.exec(label || '');
  return codeMatch ? codeMatch[1].toUpperCase() : '';
}

export function regionFromCountryCode(cc: string): string {
  const up = String(cc || '').trim().toUpperCase();
  return REGION_BY_COUNTRY[up] ?? (up ? 'OTHER' : '');
}

export function countryDisplayName(cc: string): string {
  const up = String(cc || '').trim().toUpperCase();
  const entry = COUNTRY_NAME_BY_CODE[up];
  if (!entry) return up || tr('Другие', 'Other');
  return tr(entry[0], entry[1]);
}

export function getPinnedDomainsForMember(
  rules: readonly string[],
  member: Pick<SectionMemberItem, 'tag' | 'label'>,
): string[] {
  const domains: string[] = [];
  const seen = new Set<string>();
  const labelLower = member.label.toLowerCase();
  for (const entry of rules) {
    const eq = entry.indexOf('=');
    if (eq <= 0) continue;
    const key = entry.slice(0, eq).trim();
    if (key !== member.tag && key.toLowerCase() !== labelLower) continue;
    for (const d of entry.slice(eq + 1).split(/[,\s]+/)) {
      const clean = d.trim();
      if (clean && !seen.has(clean.toLowerCase())) {
        seen.add(clean.toLowerCase());
        domains.push(clean);
      }
    }
  }
  return domains;
}

export interface PolicyOrderWarning {
  moves: Array<{ from: string; to: string }>;
  misplacedLabels: string[];
  firstRoutingLabel: string;
}

export function computePolicySectionOrderWarning(
  store: StoreSnapshot | null,
): PolicyOrderWarning | null {
  const rawSections = Array.isArray(store?.sections) ? store.sections : [];
  const enabled: Array<{ id: string; label: string; isPolicy: boolean }> = [];
  for (const item of rawSections) {
    const raw = asRecord(item);
    if (raw.enabled !== undefined && !asBool(raw.enabled, true)) continue;
    const id = asString(raw.id ?? raw['.name']).trim();
    if (!id) continue;
    const connType = asString(raw.connection_type ?? raw.engine ?? raw.mode ?? raw.action).trim().toLowerCase();
    const action = asString(raw.action).trim().toLowerCase();
    const idLow = id.toLowerCase();
    const isPolicy =
      connType === 'block' ||
      connType === 'reject' ||
      connType === 'direct' ||
      connType === 'bypass' ||
      action === 'block' ||
      action === 'reject' ||
      action === 'direct' ||
      idLow === 'bypass' ||
      idLow === 'block' ||
      idLow.startsWith('block_') ||
      idLow.startsWith('bypass_');
    enabled.push({ id, label: asString(raw.label || raw.display_name || raw.name, id), isPolicy });
  }
  const firstRoutingIdx = enabled.findIndex((s) => !s.isPolicy);
  if (firstRoutingIdx < 0) return null;
  const misplaced = enabled.slice(firstRoutingIdx + 1).filter((s) => s.isPolicy);
  if (misplaced.length === 0) return null;
  const targetId = enabled[firstRoutingIdx].id;
  return {
    moves: misplaced.map((m) => ({ from: m.id, to: targetId })),
    misplacedLabels: misplaced.map((m) => m.label),
    firstRoutingLabel: enabled[firstRoutingIdx].label,
  };
}

export function parseConnectionsSnapshot(
  raw: JsonRecord | null,
  store?: StoreSnapshot | null,
  live?: JsonRecord | null,
): ParsedConnectionsSnapshot {
  const clash = asRecord(raw?.clash);
  const downloadTotal = asNumber(clash.downloadTotal ?? raw?.downloadTotal, 0);
  const uploadTotal = asNumber(clash.uploadTotal ?? raw?.uploadTotal, 0);
  const clashList = Array.isArray(clash.connections) ? clash.connections : null;
  const flatList = Array.isArray(raw?.connections) ? raw.connections : [];
  const list = clashList && clashList.length > 0 ? clashList : flatList;

  const deviceNames = new Map<string, string>();
  // Real backend source 1: `live.lan_devices`
  const lanDevices = Array.isArray(live?.lan_devices) ? live.lan_devices : [];
  for (const d of lanDevices) {
    const rec = asRecord(d);
    const ip = asString(rec.ip).trim();
    const name = asString(rec.custom_name || rec.hostname || rec.name).trim();
    if (ip && name) deviceNames.set(ip, name);
  }
  // Real backend source 2: `store.device_registry` (HashMap<String, DeviceMeta>)
  const registry = asRecord(store?.device_registry);
  for (const [key, val] of Object.entries(registry)) {
    const rec = asRecord(val);
    const ip = asString(rec.ip || (key.includes('.') || key.includes(':') ? key : '')).trim();
    const name = asString(rec.custom_name || rec.note || rec.name).trim();
    if (ip && name) deviceNames.set(ip, name);
  }
  // Legacy fallback: `store.devices`
  const legacyDevices = Array.isArray(store?.devices) ? store.devices : [];
  for (const d of legacyDevices) {
    const rec = asRecord(d);
    const ip = asString(rec.ip).trim();
    const name = asString(rec.name || rec.label || rec.hostname).trim();
    if (ip && name && !deviceNames.has(ip)) deviceNames.set(ip, name);
  }

  const clientMap = new Map<string, ConnectionClient>();
  const domainMap = new Map<string, TopDomainItem>();
  const trafficByChain = new Map<string, { download: number; upload: number; count: number }>();
  const inboundMap = new Map<
    string,
    { activeConns: number; clients: Set<string>; download: number; upload: number }
  >();
  const inboundRawConns: ParsedConnectionsSnapshot['inboundRawConns'] = [];

  for (let idx = 0; idx < list.length; idx++) {
    const conn = asRecord(list[idx]);
    const meta = asRecord(conn.metadata);
    const ip = asString(
      meta.sourceIP ?? meta.src_ip ?? conn.src_ip ?? conn.sourceIP,
      '',
    ).trim();
    const host = asString(
      meta.host ?? conn.host ?? meta.destinationIP ?? conn.dst_ip ?? meta.dst,
      '',
    ).trim();
    const dl = asNumber(conn.download, 0);
    const ul = asNumber(conn.upload, 0);

    if (ip) {
      const existing = clientMap.get(ip) ?? {
        ip,
        name: deviceNames.get(ip) ?? asString(meta.sourceName, ''),
        count: 0,
        download: 0,
        upload: 0,
      };
      existing.count += 1;
      existing.download += dl;
      existing.upload += ul;
      clientMap.set(ip, existing);
    }

    if (host) {
      const existingDom = domainMap.get(host) ?? { domain: host, count: 0, traffic: 0 };
      existingDom.count += 1;
      existingDom.traffic += dl + ul;
      domainMap.set(host, existingDom);
    }

    const chains = Array.isArray(conn.chains)
      ? conn.chains
      : conn.outbound
        ? [conn.outbound]
        : [];
    for (const ch of chains) {
      const tag = asString(ch).trim();
      if (!tag) continue;
      const prev = trafficByChain.get(tag) ?? { download: 0, upload: 0, count: 0 };
      prev.download += dl;
      prev.upload += ul;
      prev.count += 1;
      trafficByChain.set(tag, prev);
    }

    const srvId = extractInboundIdFromConn(conn);
    if (srvId) {
      const prevSrv = inboundMap.get(srvId) ?? {
        activeConns: 0,
        clients: new Set<string>(),
        download: 0,
        upload: 0,
      };
      prevSrv.activeConns += 1;
      if (ip) prevSrv.clients.add(ip);
      prevSrv.download += dl;
      prevSrv.upload += ul;
      inboundMap.set(srvId, prevSrv);
      const chainLabel = chains.map((c) => asString(c).trim()).filter(Boolean)[0] ?? '';
      inboundRawConns.push({
        id: asString(conn.id, `${srvId}:${ip}:${host}:${idx}`),
        serverId: srvId,
        clientIp: ip || '—',
        clientName: deviceNames.get(ip) ?? asString(meta.sourceName, ''),
        upload: ul,
        download: dl,
        target: host,
        chain: chainLabel,
      });
    }
  }

  const inboundStats = new Map<string, InboundRuntimeStats>();
  for (const [id, st] of inboundMap.entries()) {
    inboundStats.set(id, {
      activeConns: st.activeConns,
      activeClientsCount: st.clients.size,
      download: st.download,
      upload: st.upload,
      downSpeed: 0,
      upSpeed: 0,
      clients: [],
    });
  }

  return {
    downloadTotal,
    uploadTotal,
    totalConnections: list.length,
    clients: Array.from(clientMap.values()).sort(
      (a, b) => b.download + b.upload - (a.download + a.upload) || b.count - a.count,
    ),
    topDomains: Array.from(domainMap.values())
      .sort((a, b) => b.count - a.count || b.traffic - a.traffic)
      .slice(0, 8),
    trafficByChain,
    inboundStats,
    inboundRawConns,
    deviceNames,
  };
}

export function buildInboundSummary(
  store: StoreSnapshot | null,
  parsed: ParsedConnectionsSnapshot,
  errors?: JsonRecord,
  tracker?: InboundRateTracker,
  nowMs: number = Date.now(),
): InboundSummary {
  const rawServers = Array.isArray(store?.servers) ? store.servers : [];
  const servers: ServerInboundItem[] = [];
  let enabledCount = 0;
  let totalActiveClients = 0;
  let totalActiveConns = 0;
  let totalDownload = 0;
  let totalUpload = 0;
  let totalDownSpeed = 0;
  let totalUpSpeed = 0;

  const activeConnIds = new Set<string>();
  const activeByServer = new Map<string, Map<string, InboundConnectedClient>>();
  for (const c of parsed.inboundRawConns) {
    activeConnIds.add(c.id);
    let srvClients = activeByServer.get(c.serverId);
    if (!srvClients) {
      srvClients = new Map();
      activeByServer.set(c.serverId, srvClients);
    }
    const existing = srvClients.get(c.clientIp) ?? {
      ip: c.clientIp,
      name: c.clientName,
      activeConns: 0,
      upload: 0,
      download: 0,
      targets: [],
      chain: c.chain,
      isOnline: true,
      lastSeenAt: nowMs,
    };
    existing.activeConns += 1;
    existing.upload += c.upload;
    existing.download += c.download;
    if (c.target && !existing.targets.includes(c.target) && existing.targets.length < 5) {
      existing.targets.push(c.target);
    }
    if (c.chain && !existing.chain) existing.chain = c.chain;
    if (c.clientName && !existing.name) existing.name = c.clientName;
    srvClients.set(c.clientIp, existing);
  }

  let dtSec = 0;
  if (tracker) {
    if (tracker.lastTs > 0 && nowMs > tracker.lastTs) {
      dtSec = (nowMs - tracker.lastTs) / 1000;
    }
    // Fold closed connections into cumulative totals so recent clients stay visible for RECENT_CLIENT_TTL_MS
    for (const [id, prev] of tracker.seenConns.entries()) {
      if (activeConnIds.has(id)) continue;
      const closedSrv = tracker.closedServerTotals.get(prev.serverId) ?? { upload: 0, download: 0 };
      closedSrv.upload += prev.upload;
      closedSrv.download += prev.download;
      tracker.closedServerTotals.set(prev.serverId, closedSrv);
      let closedClients = tracker.closedClientTotals.get(prev.serverId);
      if (!closedClients) {
        closedClients = new Map();
        tracker.closedClientTotals.set(prev.serverId, closedClients);
      }
      const prevClient = closedClients.get(prev.clientIp) ?? {
        name: prev.clientName,
        upload: 0,
        download: 0,
        lastTarget: prev.target,
        lastChain: prev.chain,
        lastSeenAt: prev.lastSeenAt,
      };
      prevClient.upload += prev.upload;
      prevClient.download += prev.download;
      if (prev.target) prevClient.lastTarget = prev.target;
      if (prev.chain) prevClient.lastChain = prev.chain;
      prevClient.lastSeenAt = Math.max(prevClient.lastSeenAt, prev.lastSeenAt);
      closedClients.set(prev.clientIp, prevClient);
      tracker.seenConns.delete(id);
    }
    for (const c of parsed.inboundRawConns) {
      tracker.seenConns.set(c.id, {
        serverId: c.serverId,
        clientIp: c.clientIp,
        clientName: c.clientName,
        upload: c.upload,
        download: c.download,
        target: c.target,
        chain: c.chain,
        lastSeenAt: nowMs,
      });
    }
  }

  for (const item of rawServers) {
    const raw = asRecord(item);
    const id = asString(raw.id ?? raw['.name']).trim();
    if (!id) continue;
    const enabled = asBool(raw.enabled, true);
    if (enabled) enabledCount += 1;
    const protocol = asString(raw.protocol, 'vless').trim().toLowerCase();
    const protocolShort = SHORT_PROTO_LABELS[protocol] ?? protocol.toUpperCase();
    const rawSecurity = asString(raw.security, protocol === 'vless' ? 'reality' : '').trim();
    const security = rawSecurity.toLowerCase() === 'none' ? '' : rawSecurity;
    const transport = asString(raw.transport, protocol === 'vless' ? 'tcp' : '').trim().toUpperCase();
    const portRange = asString(raw.listen_port_range).trim();
    const listenPortNum = asNumber(raw.listen_port, 0);
    const port =
      protocol === 'tailscale'
        ? 'Mesh'
        : portRange || (listenPortNum > 0 ? String(listenPortNum) : asString(raw.listen_port, '443').trim());
    const pubPortNum = asNumber(raw.public_port, 0);
    const publicPort = pubPortNum > 0 ? String(pubPortNum) : '';

    const rawSt = parsed.inboundStats.get(id);
    const closedSrv = tracker?.closedServerTotals.get(id);
    const curDown = (rawSt?.download ?? 0) + (closedSrv?.download ?? 0);
    const curUp = (rawSt?.upload ?? 0) + (closedSrv?.upload ?? 0);
    let downSpeed = 0;
    let upSpeed = 0;
    if (tracker) {
      const prevSrv = tracker.byServer.get(id);
      if (prevSrv && dtSec >= 0.4) {
        downSpeed = Math.max(0, Math.round((curDown - prevSrv.down) / dtSec));
        upSpeed = Math.max(0, Math.round((curUp - prevSrv.up) / dtSec));
      }
      tracker.byServer.set(id, { down: curDown, up: curUp });
    }

    const clientsMap = new Map<string, InboundConnectedClient>();
    const activeClients = activeByServer.get(id);
    if (activeClients) {
      for (const [ip, cl] of activeClients.entries()) {
        clientsMap.set(ip, { ...cl, targets: [...cl.targets] });
      }
    }
    const closedClients = tracker?.closedClientTotals.get(id);
    if (closedClients) {
      for (const [ip, cl] of closedClients.entries()) {
        const active = clientsMap.get(ip);
        if (active) {
          active.download += cl.download;
          active.upload += cl.upload;
          if (!active.chain && cl.lastChain) active.chain = cl.lastChain;
          if (cl.lastTarget && !active.targets.includes(cl.lastTarget) && active.targets.length < 5) {
            active.targets.push(cl.lastTarget);
          }
        } else if (nowMs - cl.lastSeenAt <= RECENT_CLIENT_TTL_MS) {
          clientsMap.set(ip, {
            ip,
            name: cl.name || parsed.deviceNames.get(ip) || '',
            activeConns: 0,
            download: cl.download,
            upload: cl.upload,
            targets: cl.lastTarget ? [cl.lastTarget] : [],
            chain: cl.lastChain,
            isOnline: false,
            lastSeenAt: cl.lastSeenAt,
          });
        }
      }
    }
    const clients = Array.from(clientsMap.values()).sort(
      (a, b) => Number(b.isOnline) - Number(a.isOnline) || b.download + b.upload - (a.download + a.upload),
    );

    const st: InboundRuntimeStats = {
      activeConns: rawSt?.activeConns ?? 0,
      activeClientsCount: activeClients?.size ?? 0,
      download: curDown,
      upload: curUp,
      downSpeed,
      upSpeed,
      clients,
    };

    totalActiveClients += st.activeClientsCount;
    totalActiveConns += st.activeConns;
    totalDownload += st.download;
    totalUpload += st.upload;
    totalDownSpeed += downSpeed;
    totalUpSpeed += upSpeed;
    const errText = asString(errors?.[id]).trim() || undefined;
    servers.push({
      id,
      label: asString(raw.label || raw.name, id),
      country: asString(raw.country ?? raw.server_country, '').trim().toUpperCase(),
      enabled,
      protocol,
      protocolShort,
      security,
      transport,
      port,
      publicPort,
      behindReverseProxy: asBool(raw.behind_reverse_proxy, false),
      error: errText,
      stats: st,
    });
  }

  if (tracker) {
    if (tracker.lastTs > 0 && dtSec >= 0.4) {
      totalDownSpeed = Math.max(totalDownSpeed, Math.max(0, Math.round((totalDownload - tracker.totalDown) / dtSec)));
      totalUpSpeed = Math.max(totalUpSpeed, Math.max(0, Math.round((totalUpload - tracker.totalUp) / dtSec)));
    }
    tracker.lastTs = nowMs;
    tracker.totalDown = totalDownload;
    tracker.totalUp = totalUpload;
  }

  return {
    enabledCount,
    totalCount: servers.length,
    totalActiveClients,
    totalActiveConns,
    totalDownload,
    totalUpload,
    totalDownSpeed,
    totalUpSpeed,
    servers,
  };
}

function parseHiddenTags(raw: unknown): string[] {
  if (Array.isArray(raw)) {
    return raw.map((v) => asString(v).trim()).filter(Boolean);
  }
  if (raw && typeof raw === 'object') {
    return Object.entries(raw as Record<string, unknown>)
      .filter(([, v]) => Boolean(v))
      .map(([k]) => k.trim())
      .filter(Boolean);
  }
  return [];
}

function toStringList(value: unknown): string[] {
  if (Array.isArray(value)) {
    return value.map((v) => asString(v).trim()).filter(Boolean);
  }
  const single = asString(value).trim();
  return single ? [single] : [];
}

function toUniqueStrings(...sources: unknown[]): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const src of sources) {
    for (const item of toStringList(src)) {
      const key = item.toLowerCase();
      if (!seen.has(key)) {
        seen.add(key);
        out.push(item);
      }
    }
  }
  return out;
}

const META_PROTOCOL_TYPES = new Set([
  'URLTEST',
  'URL-TEST',
  'PRIORITY',
  'SELECTOR',
  'BALANCER',
  'LOADBALANCE',
  'FALLBACK',
  'AUTO',
  'GROUP',
]);

function normalizeProtoLabel(raw: string): string {
  const clean = raw.trim().toLowerCase();
  if (!clean) return '';
  if (clean === 'hy2' || clean === 'hysteria2' || clean === 'hysteria') return 'HY2';
  if (clean === 'ss' || clean === 'shadowsocks') return 'SS';
  if (clean === 'awg' || clean === 'amneziawg') return 'AmneziaWG';
  if (clean === 'wg' || clean === 'wireguard') return 'WireGuard';
  if (clean === 'vless') return 'VLESS';
  if (clean === 'vmess') return 'VMess';
  if (clean === 'trojan') return 'Trojan';
  if (clean === 'tuic') return 'TUIC';
  if (clean === 'anytls') return 'AnyTLS';
  if (clean === 'naive' || clean === 'naiveproxy') return 'Naive';
  if (clean === 'warp') return 'WARP';
  if (clean === 'socks' || clean === 'socks5') return 'SOCKS5';
  const upper = raw.trim().toUpperCase();
  return META_PROTOCOL_TYPES.has(upper) ? '' : upper;
}

function normalizeMemberProtoLabel(raw: string): string {
  const base = normalizeProtoLabel(raw);
  if (base) return base;
  const clean = raw.trim().toLowerCase();
  if (clean === 'urltest' || clean === 'url-test') return 'URLTest';
  if (clean === 'priority') return 'Priority';
  if (clean === 'selector') return 'Selector';
  if (clean === 'fallback') return 'Fallback';
  return '';
}

function parseLinkProtoAndTransport(link: string): { protocol: string; transport: string } {
  const trimmed = link.trim();
  const schemeMatch = /^([a-z0-9+.-]+):\/\//i.exec(trimmed);
  if (!schemeMatch) return { protocol: '', transport: '' };
  const protocol = normalizeProtoLabel(schemeMatch[1]);
  let transport = '';
  try {
    const qIdx = trimmed.indexOf('?');
    if (qIdx >= 0) {
      const qs = trimmed.slice(qIdx + 1).split('#')[0];
      const params = new URLSearchParams(qs);
      const t = (params.get('type') || params.get('net') || params.get('network') || '').trim().toUpperCase();
      if (t && t !== 'RAW' && t !== 'TCP' && t !== 'NONE') {
        transport = t === 'HTTPUPGRADE' ? 'HTTPUpgrade' : t;
      }
    }
  } catch {
    // ignore malformed link query strings
  }
  return { protocol, transport };
}

function formatDesyncPresetLabel(presetRaw: string): string {
  const p = (presetRaw || 'auto').trim().toLowerCase();
  if (p === 'auto' || p === 'disorder') return 'Auto (TCP/UDP)';
  if (p === 'google_youtube' || p === 'youtube') return 'YouTube / QUIC';
  if (p === 'discord') return 'Discord (Voice/UDP)';
  if (p === 'custom') return 'Custom CLI';
  return presetRaw;
}

function resolveSectionSubtitle(
  name: string,
  label: string,
  category: keyof DashboardSectionTypeFilter,
  desyncPresetLabel?: string,
): string {
  const key = `${name} ${label}`.toLowerCase();
  let desc = tr('Маршрутизация по правилам секции', 'Section traffic rule');
  if (key.includes('main') || key.includes('основн')) {
    desc = tr('Основной маршрут', 'Primary routing rule');
  } else if (key.includes('youtube') || key.includes('ютуб')) {
    desc = tr('Видеостриминг и сервисы Google', 'Video streaming & Google services');
  } else if (key.includes('discord') || key.includes('дискорд')) {
    desc = tr('Голосовой и текстовый чат', 'Voice and text chat');
  } else if (key.includes('telegram') || key.includes('телеграм')) {
    desc = tr('Мессенджер и медиафайлы', 'Messenger & media');
  } else if (key.includes('openai') || key.includes('chatgpt') || key.includes('gemini') || key.includes('claude')) {
    desc = tr('Нейросети и ИИ-платформы', 'AI platforms & APIs');
  } else if (category === 'block') {
    desc = tr('Блокировка рекламы и нежелательного трафика', 'Ad & unwanted traffic blocking');
  } else if (category === 'direct') {
    desc = tr('Прямой выход мимо прокси (WAN)', 'Direct routing bypassing proxy (WAN)');
  } else if (category === 'dns') {
    desc = tr('Маршрутизация DNS-запросов по условиям', 'Conditional DNS query routing');
  } else if (category === 'dpi') {
    desc = tr('Модификация пакетов и десинхронизация', 'Packet desync & modification');
  }
  if (category === 'dpi' && desyncPresetLabel) {
    return `Core Desync (${desyncPresetLabel}) • ${desc}`;
  }
  return desc;
}

function extractTransportFromOutboundJson(rawJson: unknown): string {
  const ob = asRecord(rawJson);
  const tr = asRecord(ob.transport);
  const raw = asString(tr.type).trim().toUpperCase();
  return raw && raw !== 'TCP' && raw !== 'RAW' ? raw : '';
}

function classifySection(raw: JsonRecord): keyof DashboardSectionTypeFilter {
  const connType = asString(raw.connection_type ?? raw.engine ?? raw.mode)
    .trim()
    .toLowerCase();
  const action = asString(raw.action).trim().toLowerCase();
  const effective = connType || action;
  if (
    effective.includes('desync') ||
    effective === 'dpi' ||
    action.includes('desync') ||
    action === 'dpi'
  ) {
    return 'dpi';
  }
  if (
    effective === 'block' ||
    effective === 'reject' ||
    action === 'block' ||
    action === 'reject'
  ) {
    return 'block';
  }
  if (
    effective === 'direct' ||
    effective === 'bypass' ||
    action === 'direct' ||
    action === 'bypass'
  ) {
    return 'direct';
  }
  if (
    effective === 'dns' ||
    effective === 'hosts' ||
    action === 'dns' ||
    action === 'hosts'
  ) {
    return 'dns';
  }
  if (!effective && Boolean(raw.desync_preset)) {
    return 'dpi';
  }
  return 'proxy';
}

export function buildDashboardSections(
  store: StoreSnapshot | null,
  runtimeState: RuntimeSectionStateResponse | null,
  parsed: ParsedConnectionsSnapshot,
  latencyOverrides: Map<string, number>,
  selectedOverrides: Map<string, string>,
  liveLatencies?: JsonRecord | null,
  failoverGroups?: unknown,
): DashboardSectionItem[] {
  const rawSections = Array.isArray(store?.sections) ? store.sections : [];
  const rawSources = Array.isArray(store?.outbound_sources) ? store.outbound_sources : [];
  const rawGroups = Array.isArray(store?.outbound_groups) ? store.outbound_groups : [];
  const rawBalancers = Array.isArray(store?.balancers) ? store.balancers : [];
  const rawConditions = Array.isArray(store?.conditions) ? store.conditions : [];

  const conditionsById = new Map<string, JsonRecord>();
  for (const c of rawConditions) {
    const rec = asRecord(c);
    const cid = asString(rec.id).trim();
    if (cid) conditionsById.set(cid, rec);
  }

  const sourcesById = new Map<string, JsonRecord>();
  const nodeByTag = new Map<
    string,
    { label: string; protocol: string; transport: string; sourceId: string; sourceName: string; isSub: boolean }
  >();
  const sourceMetaById = new Map<string, { protocols: string[]; transports: string[] }>();

  for (const s of rawSources) {
    const src = asRecord(s);
    const sid = asString(src.id).trim();
    const sName = decodeSubHeaderValue(asString(src.sub_profile_title || src.sub_title || src.name || sid));
    const isSub = asString(src.source_type).trim().toLowerCase() === 'subscription';
    if (sid) sourcesById.set(sid, src);
    const srcProtos = new Set<string>();
    const srcTransports = new Set<string>();
    const cachedNodes = Array.isArray(src.cached_nodes) ? src.cached_nodes : [];
    for (const cn of cachedNodes) {
      const node = asRecord(cn);
      const tag = asString(node.tag).trim();
      const proto = normalizeProtoLabel(asString(node.protocol));
      const transport =
        asString(node.transport).trim().toUpperCase() ||
        extractTransportFromOutboundJson(node.outbound_json);
      if (proto) srcProtos.add(proto);
      if (transport && transport !== 'TCP' && transport !== 'RAW') srcTransports.add(transport);
      if (!tag) continue;
      nodeByTag.set(tag, {
        label: asString(node.label || node.name, tag),
        protocol: proto || 'VLESS',
        transport: transport === 'TCP' || transport === 'RAW' ? '' : transport,
        sourceId: sid,
        sourceName: sName,
        isSub,
      });
    }
    const rawLinks = toStringList(src.links);
    const singleUrl = asString(src.url).trim();
    if (singleUrl.includes('://') && !/^https?:\/\//i.test(singleUrl)) {
      rawLinks.push(singleUrl);
    }
    for (const lnk of rawLinks) {
      const parsedLink = parseLinkProtoAndTransport(lnk);
      if (parsedLink.protocol) srcProtos.add(parsedLink.protocol);
      if (parsedLink.transport) srcTransports.add(parsedLink.transport);
    }
    const srcTypeProto = normalizeProtoLabel(asString(src.source_type));
    if (srcTypeProto && srcTypeProto !== 'SUBSCRIPTION' && srcTypeProto !== 'LINKS' && srcTypeProto !== 'MANUAL' && srcTypeProto !== 'DESYNC') {
      srcProtos.add(srcTypeProto);
    }
    if (sid) {
      sourceMetaById.set(sid, {
        protocols: Array.from(srcProtos),
        transports: Array.from(srcTransports),
      });
    }
  }

  const rawLive = asRecord(liveLatencies);
  const liveLat =
    rawLive.node_latencies_ms && typeof rawLive.node_latencies_ms === 'object'
      ? asRecord(rawLive.node_latencies_ms)
      : rawLive;

  const liveGroupByTag = new Map<string, { selected?: string; rttMs?: number; kind?: string }>();
  const mergeLiveGroup = (tag: string, patch: { selected?: string; rttMs?: number; kind?: string }) => {
    const k = tag.trim();
    if (!k) return;
    const prev = liveGroupByTag.get(k);
    liveGroupByTag.set(k, {
      selected: prev?.selected || (patch.selected?.trim() || undefined),
      rttMs:
        prev?.rttMs && prev.rttMs > 0
          ? prev.rttMs
          : patch.rttMs && patch.rttMs > 0
            ? Math.round(patch.rttMs)
            : undefined,
      kind: prev?.kind || (patch.kind?.trim() || undefined),
    });
  };

  const failoverRttByKey = new Map<string, number>();
  if (Array.isArray(failoverGroups)) {
    for (const fg of failoverGroups) {
      const rec = asRecord(fg);
      const rtt = asNumber(rec.current_rtt_ms ?? rec.rtt_ms ?? rec.latency_ms, 0);
      const sel = asString(rec.current ?? rec.active_tag ?? rec.selected_tag).trim();
      const kind = asString(rec.type ?? rec.kind).trim();
      if (rec.tag) mergeLiveGroup(asString(rec.tag), { selected: sel, rttMs: rtt, kind });
      if (rec.group) mergeLiveGroup(asString(rec.group), { selected: sel, rttMs: rtt, kind });
      if (rtt <= 0) continue;
      for (const k of [asString(rec.group), asString(rec.tag), asString(rec.section_id), asString(rec.active_tag)]) {
        if (k.trim()) failoverRttByKey.set(k.trim(), Math.round(rtt));
      }
    }
  }

  if (Array.isArray(rawLive.outbound_health)) {
    for (const item of rawLive.outbound_health) {
      const rec = asRecord(item);
      const tag = asString(rec.tag ?? rec.group).trim();
      if (!tag) continue;
      const sel = asString(rec.selected ?? rec.current ?? rec.active_tag).trim();
      const rtt = asNumber(rec.ewma_handshake_ms ?? rec.current_rtt_ms ?? rec.rtt_ms ?? rec.latency_ms, 0);
      const kind = asString(rec.kind ?? rec.type).trim();
      mergeLiveGroup(tag, { selected: sel, rttMs: rtt, kind });
    }
  }

  const groupSelHistory = asRecord(rawLive.group_selection_history);
  for (const [k, v] of Object.entries(groupSelHistory)) {
    const rec = asRecord(v);
    const sel = asString(rec.last_selected ?? rec.selected ?? rec.current).trim();
    if (sel) mergeLiveGroup(k, { selected: sel });
  }

  for (const [k, info] of liveGroupByTag.entries()) {
    if (info.rttMs && info.rttMs > 0 && !failoverRttByKey.has(k)) {
      failoverRttByKey.set(k, info.rttMs);
    }
  }

  const groupsById = new Map<string, JsonRecord>();
  for (const g of rawGroups) {
    const grp = asRecord(g);
    const gid = asString(grp.id).trim();
    if (gid) groupsById.set(gid, grp);
  }

  const balancersById = new Map<string, JsonRecord>();
  for (const b of rawBalancers) {
    const bal = asRecord(b);
    const bid = asString(bal.id).trim();
    if (bid) balancersById.set(bid, bal);
  }

  const sectionsById = new Map<string, JsonRecord>();
  for (const s of rawSections) {
    const sec = asRecord(s);
    const sid = asString(sec.id ?? sec['.name']).trim();
    if (sid) sectionsById.set(sid, sec);
  }

  const sectionCache = asRecord(runtimeState?.section_cache);
  const priorityMap = asRecord(runtimeState?.priority);

  const resolveLatency = (tag: string, fallback = 0): number => {
    if (!tag) return fallback;
    const override = latencyOverrides.get(tag);
    if (override !== undefined && override !== 0) return override;
    const fromLive = asNumber(liveLat[tag], 0);
    if (fromLive > 0) return fromLive;
    const fromFg = failoverRttByKey.get(tag);
    if (fromFg && fromFg > 0) return fromFg;
    return fallback;
  };

  return rawSections
    .map((entry, sectionOrderIndex): DashboardSectionItem | null => {
      const raw = asRecord(entry);
      // Filter disabled sections so they are not rendered or counted as active.
      if (raw.enabled !== undefined && !asBool(raw.enabled, true)) return null;

      const id = asString(raw.id ?? raw['.name']).trim();
      if (!id) return null;
      const name = asString(raw.name, id).trim();
      const label = asString(raw.label || raw.display_name, name).trim();
      const category = classifySection(raw);
      const hidden = asBool(raw.hidden ?? raw.dashboard_hidden, false);
      const cache = asRecord(sectionCache[id]);
      const meta = asRecord(cache.outboundMetadata);
      const metaNames = asRecord(meta.names);
      const metaProtos = asRecord(meta.protocols);
      const metaProtoLabels = asRecord(meta.protocol_labels);
      const metaCountries = asRecord(meta.countries);
      const metaTransports = asRecord(meta.transports);
      const metaSources = asRecord(meta.sources);
      const metaSourceNames = asRecord(meta.source_names);
      const metaPrefixes = asRecord(meta.prefixes);
      const hiddenTagsSet = new Set<string>([
        ...parseHiddenTags(cache.hiddenOutboundTags),
        ...parseHiddenTags(meta.hidden),
      ]);
      for (const [k, v] of Object.entries(meta)) {
        if (v && typeof v === 'object' && !Array.isArray(v) && asBool(asRecord(v).hidden, false)) {
          hiddenTagsSet.add(k);
        }
      }
      const metaNamesKeys = Object.keys(metaNames).filter((k) => k.trim());
      const urltestGroups = asRecord(cache.urltestGroups);
      const priorityGroups = asRecord(cache.priorityGroups);
      const prio = asRecord(priorityMap[id]);
      const serverDomainRules = toStringList(raw.server_domain_rules);
      const rawPrefixBg = asString(raw.prefix_bg).trim() || undefined;
      const rawPrefixColor = asString(raw.prefix_color).trim() || undefined;

      const rawSubMeta = Array.isArray(cache.subscriptionMetadata)
        ? cache.subscriptionMetadata
        : [];
      const subscriptionMeta: SubscriptionMetaItem[] = rawSubMeta
        .filter((item) => {
          const sid = asString(asRecord(item).sourceId).trim();
          const src = sid ? sourcesById.get(sid) : undefined;
          return !src || src.enabled === undefined || asBool(src.enabled, true);
        })
        .map((item, idx) => {
        const rec = asRecord(item);
        const trRec = asRecord(rec.traffic);
        const sIdx = asNumber(rec.sourceIndex, idx + 1);
        const total = asNumber(trRec.total, 0);
        const used = asNumber(trRec.used, asNumber(trRec.upload, 0) + asNumber(trRec.download, 0));
        return {
          sourceId: asString(rec.sourceId, `sub-${sIdx}`),
          sourceIndex: sIdx,
          sourceKey: `sub:${sIdx}`,
          title: decodeSubHeaderValue(asString(rec.title, `Subscription #${sIdx}`)),
          nodeCount: asNumber(rec.nodeCount, 0),
          hiddenCount: asNumber(rec.hiddenCount, 0),
          totalCount: asNumber(rec.totalCount, asNumber(rec.nodeCount, 0)),
          updatedAt: asNumber(rec.updatedAt, 0) || undefined,
          expire: asNumber(rec.expire, 0) || undefined,
          refillAt: asNumber(rec.refillAt, 0) || undefined,
          traffic: {
            upload: asNumber(trRec.upload, 0),
            download: asNumber(trRec.download, 0),
            used,
            total,
            remaining: asNumber(trRec.remaining, Math.max(0, total - used)),
            isUnlimited: asBool(trRec.isUnlimited, total === 0),
          },
          webPageUrl: asString(rec.webPageUrl).trim() || undefined,
          supportUrl: asString(rec.supportUrl).trim() || undefined,
          infoUrl: asString(rec.infoUrl).trim() || undefined,
          announce: decodeSubHeaderValue(asString(rec.announce)) || undefined,
          guardStatus: asString(rec.guardStatus).trim() || undefined,
          guardReason: asString(rec.guardReason).trim() || undefined,
          impactedSections: toStringList(rec.impactedSections),
          hidden: asBool(rec.hidden, false),
        };
      });
      const subSourceIndexById = new Map<string, number>();
      subscriptionMeta.forEach((sm) => subSourceIndexById.set(sm.sourceId, sm.sourceIndex));

      const transports = new Set<string>();
      const protocols = new Set<string>();
      const memberTags = new Set<string>();
      const levelByTag = new Map<string, { level: number; levelName: string; levelIndex: number }>();

      // Collect refs from real RoutingSection schema
      const groupRefs = Array.from(
        new Set([...toStringList(raw.outbound_group_ref), ...toStringList(raw.outbound_group_refs)]),
      );
      const balancerRefs = toStringList(raw.balancer_refs);
      const conditionRefs = toStringList(raw.condition_refs);

      const visitedSourceIds = new Set<string>();
      const referencedSourceIds = new Set<string>();
      const isProxyOrSubSource = (src: JsonRecord): boolean => {
        if (src.enabled !== undefined && !asBool(src.enabled, true)) return false;
        const st = asString(src.source_type).trim().toLowerCase();
        return (
          st !== 'desync' &&
          st !== 'direct' &&
          st !== 'block' &&
          st !== 'reject' &&
          st !== 'dns' &&
          st !== 'hosts'
        );
      };

      const cacheIsAuthoritative =
        metaNamesKeys.length > 0 &&
        (Boolean(cache.section) ||
          Object.keys(priorityGroups).length > 0 ||
          Object.keys(urltestGroups).length > 0);

      const isCollisionRenamedInMeta = (baseTag: string): boolean => {
        if (metaNamesKeys.length === 0) return false;
        const suffixRe = /^(?:-\d+)+$/;
        return metaNamesKeys.some((mk) => {
          if (mk === baseTag || asString(metaNames[mk]).trim() === baseTag) return true;
          if (mk.startsWith(`${baseTag}-`) && suffixRe.test(mk.slice(baseTag.length))) return true;
          if (mk.endsWith(` ${baseTag}`)) return true;
          const spIdx = mk.indexOf(` ${baseTag}-`);
          return spIdx >= 0 && suffixRe.test(mk.slice(spIdx + 1 + baseTag.length));
        });
      };

      const addSourceNodes = (sid: string) => {
        const cleanSid = sid.trim();
        if (!cleanSid || visitedSourceIds.has(cleanSid)) return;
        visitedSourceIds.add(cleanSid);
        const src = sourcesById.get(cleanSid);
        if (!src || (src.enabled !== undefined && !asBool(src.enabled, true))) return;
        referencedSourceIds.add(cleanSid);
        const sm = sourceMetaById.get(cleanSid);
        if (sm) {
          for (const p of sm.protocols) protocols.add(p);
          for (const t of sm.transports) transports.add(t);
        }
        for (const mergedSid of toStringList(src.merged_subscription_ids)) {
          addSourceNodes(mergedSid);
        }
        if (cacheIsAuthoritative) return;
        const nodePrefix = asString(src.node_prefix).trim();
        const cachedNodes = Array.isArray(src.cached_nodes) ? src.cached_nodes : [];
        for (const cn of cachedNodes) {
          const tag = asString(asRecord(cn).tag).trim();
          if (!tag) continue;
          const alreadyPrefixed =
            metaNamesKeys.length > 0 &&
            (metaNames[tag] !== undefined ||
              isCollisionRenamedInMeta(tag) ||
              (nodePrefix
                ? metaNamesKeys.some(
                    (mk) =>
                      mk.startsWith(nodePrefix) &&
                      (mk.endsWith(tag) ||
                        (mk.includes(tag) && /^(?:-\d+)+$/.test(mk.slice(mk.lastIndexOf(tag) + tag.length)))),
                  )
                : false));
          if (alreadyPrefixed || memberTags.has(tag)) continue;
          memberTags.add(tag);
        }
      };

      const addSourceRef = (ref: string) => {
        if (ref === '*') {
          for (const s of rawSources) {
            const src = asRecord(s);
            const sid = asString(src.id).trim();
            if (sid && isProxyOrSubSource(src)) addSourceNodes(sid);
          }
        } else {
          addSourceNodes(ref);
        }
      };

      const visitedGroupIds = new Set<string>();
      const expandGroupRefs = (gid: string) => {
        const cleanGid = gid.trim();
        if (!cleanGid || visitedGroupIds.has(cleanGid)) return;
        visitedGroupIds.add(cleanGid);
        const grp = groupsById.get(cleanGid);
        if (!grp) return;
        for (const ref of toStringList(grp.source_refs)) addSourceRef(ref);
        for (const ref of toStringList(grp.primary_refs)) {
          if (ref === '*' || sourcesById.has(ref)) addSourceRef(ref);
          else memberTags.add(ref);
        }
        for (const ref of toStringList(grp.backup_refs)) {
          if (ref === '*' || sourcesById.has(ref)) addSourceRef(ref);
          else memberTags.add(ref);
        }
      };

      const visitedBalancerIds = new Set<string>();
      const expandBalancerRefs = (bid: string) => {
        const cleanBid = bid.trim();
        if (!cleanBid || visitedBalancerIds.has(cleanBid)) return;
        visitedBalancerIds.add(cleanBid);
        const bal = balancersById.get(cleanBid);
        if (!bal) return;
        for (const ref of toStringList(bal.source_refs)) addSourceRef(ref);
        for (const gid of [
          ...toStringList(bal.outbound_group_ref),
          ...toStringList(bal.outbound_group_refs),
        ]) {
          expandGroupRefs(gid);
        }
      };

      const visitedSectionIds = new Set<string>();
      const expandSectionRefs = (secRec: JsonRecord, secId: string) => {
        if (!secId || visitedSectionIds.has(secId)) return;
        visitedSectionIds.add(secId);
        for (const sid of toStringList(secRec.outbound_source_refs)) addSourceRef(sid);
        for (const gid of [
          ...toStringList(secRec.outbound_group_ref),
          ...toStringList(secRec.outbound_group_refs),
        ]) {
          expandGroupRefs(gid);
        }
        for (const bid of toStringList(secRec.balancer_refs)) expandBalancerRefs(bid);
        for (const childSecId of toStringList(secRec.section_refs)) {
          const childRec = sectionsById.get(childSecId);
          if (childRec) expandSectionRefs(childRec, childSecId);
        }
      };

      expandSectionRefs(raw, id);

      let nextFallbackSubIdx =
        subscriptionMeta.reduce((mx, item) => Math.max(mx, item.sourceIndex), 0) + 1;
      for (const sid of referencedSourceIds) {
        if (subSourceIndexById.has(sid)) continue;
        const src = sourcesById.get(sid);
        if (!src) continue;
        if (asString(src.source_type).trim().toLowerCase() !== 'subscription') continue;
        const cachedNodes = Array.isArray(src.cached_nodes) ? src.cached_nodes : [];
        const sIdx = nextFallbackSubIdx++;
        const upload = asNumber(src.sub_traffic_upload ?? src.sub_upload_bytes, 0);
        const download = asNumber(src.sub_traffic_download ?? src.sub_download_bytes, 0);
        const total = asNumber(src.sub_traffic_total ?? src.sub_total_bytes, 0);
        const used = asNumber(src.sub_traffic_used, upload + download);
        const lastError = asString(src.sub_last_error).trim();
        const guardStatus =
          asString(src.sub_guard_status).trim() || (lastError ? 'error' : undefined);
        subscriptionMeta.push({
          sourceId: sid,
          sourceIndex: sIdx,
          sourceKey: `sub:${sIdx}`,
          title: decodeSubHeaderValue(
            asString(src.sub_profile_title || src.sub_title || src.name || src.id || sid),
          ),
          nodeCount: cachedNodes.length,
          hiddenCount: 0,
          totalCount: cachedNodes.length,
          updatedAt: asNumber(src.updated_unix ?? src.sub_updated_unix, 0) || undefined,
          expire: asNumber(src.sub_expire_unix, 0) || undefined,
          refillAt: asNumber(src.sub_refill_unix, 0) || undefined,
          traffic: {
            upload,
            download,
            used,
            total,
            remaining: Math.max(0, total - used),
            isUnlimited: total === 0,
          },
          webPageUrl: asString(src.sub_web_page_url).trim() || undefined,
          supportUrl: asString(src.sub_support_url).trim() || undefined,
          infoUrl: asString(src.sub_info_url).trim() || undefined,
          announce: decodeSubHeaderValue(asString(src.sub_announce)) || undefined,
          guardStatus,
          guardReason: lastError || undefined,
          hidden: asBool(src.hidden, false),
        });
        subSourceIndexById.set(sid, sIdx);
      }

      // Collect tags, levels & auto-selection group info from runtime section_cache
      const autoGroups: AutoGroupInfo[] = [];
      let hasPriorityCache = false;
      let hasUrltestCache = false;
      let cacheGroupTag = '';
      for (const [gTag, gVal] of Object.entries(priorityGroups)) {
        hasPriorityCache = true;
        if (!cacheGroupTag) cacheGroupTag = gTag;
        const grp = asRecord(gVal);
        const outList = toStringList(grp.outbounds);
        for (const t of outList) memberTags.add(t);
        const levelsRaw = Array.isArray(grp.levels) ? grp.levels : [];
        const parsedLevels = levelsRaw.map((lvl, idx) => {
          const lvlRec = asRecord(lvl);
          const lvlOuts = toStringList(lvlRec.outbounds);
          const lvlDisp = asString(lvlRec.displayName || lvlRec.id, String(idx + 1));
          for (const t of lvlOuts) {
            if (!levelByTag.has(t)) {
              levelByTag.set(t, { level: idx + 1, levelName: lvlDisp, levelIndex: idx });
            }
          }
          return {
            id: asString(lvlRec.id, `level-${idx + 1}`),
            displayName: lvlDisp,
            order: asNumber(lvlRec.order, idx),
            direct: asBool(lvlRec.direct, false),
            outbounds: lvlOuts,
          };
        });
        const rtPrio = asRecord(priorityMap[gTag] ?? prio);
        const rawUrlDelays = asRecord(rtPrio.url_delays);
        const urlDelays: Record<string, Record<string, number>> = {};
        for (const [uKey, uVal] of Object.entries(rawUrlDelays)) {
          const inner = asRecord(uVal);
          const map: Record<string, number> = {};
          for (const [tKey, ms] of Object.entries(inner)) {
            const num = asNumber(ms, 0);
            if (num !== 0) map[tKey] = num;
          }
          urlDelays[uKey] = map;
        }
        const rawTel = asRecord(rtPrio.telemetry ?? rtPrio.node_telemetry);
        const telemetry: Record<string, NodeTelemetryInfo> = {};
        for (const [tKey, tVal] of Object.entries(rawTel)) {
          const trRec = asRecord(tVal);
          telemetry[tKey] = {
            ewma_rtt_ms: asNumber(trRec.ewma_rtt_ms, 0) || undefined,
            jitter_ms: asNumber(trRec.jitter_ms, 0) || undefined,
            loss_penalty: asNumber(trRec.loss_penalty, 0) || undefined,
            penalty_ms: asNumber(trRec.penalty_ms, 0) || undefined,
            quarantined: asBool(trRec.quarantined, false),
            quarantine_rem_s: asNumber(trRec.quarantine_rem_s, 0) || undefined,
            fail_count: asNumber(trRec.fail_count, 0) || undefined,
            score: asNumber(trRec.score, 0) || undefined,
            last_error: asString(trRec.last_error).trim() || undefined,
          };
        }
        const rtMode = asString(rtPrio.mode).trim().toLowerCase();
        const liveInfo = liveGroupByTag.get(gTag);
        const agActiveTag =
          asString(rtPrio.selected_tag ?? rtPrio.active_tag ?? rtPrio.now).trim() ||
          liveInfo?.selected ||
          outList[0] ||
          '';
        const agLatencyMs =
          resolveLatency(gTag, 0) ||
          resolveLatency(agActiveTag, 0) ||
          liveInfo?.rttMs ||
          0;
        autoGroups.push({
          groupTag: gTag,
          displayName: asString(grp.displayName, gTag),
          kind: 'priority',
          outbounds: outList,
          activeTag: agActiveTag,
          latencyMs: agLatencyMs > 0 ? Math.round(agLatencyMs) : undefined,
          selectionMode: rtMode === 'manual' ? 'manual' : 'auto',
          url: asString(grp.health_url).trim() || undefined,
          testingUrls: toStringList(grp.health_urls),
          multiUrlStrategy: asString(grp.multi_url_strategy).trim() || undefined,
          activeCheckInterval: asString(rtPrio.active_check_interval || grp.active_check_interval).trim() || undefined,
          recoveryCheckInterval: asString(grp.recovery_check_interval).trim() || undefined,
          checkTimeout: asString(grp.check_timeout).trim() || undefined,
          pickFastest: asBool(grp.pick_fastest, false),
          switchToFasterSamePriority: asBool(grp.switch_to_faster_same_priority, false),
          fastestCheckInterval: asString(grp.fastest_check_interval).trim() || undefined,
          interruptExistConnections: asBool(grp.interrupt_exist_connections, false),
          fallbackActive: asBool(rtPrio.fallback_active, false),
          passedUrls: rtPrio.passed_urls !== undefined ? asNumber(rtPrio.passed_urls, 0) : undefined,
          totalUrls: rtPrio.total_urls !== undefined ? asNumber(rtPrio.total_urls, 0) : undefined,
          urlDelays: Object.keys(urlDelays).length > 0 ? urlDelays : undefined,
          updatedAt: asNumber(rtPrio.updated_at, 0) || undefined,
          levels: parsedLevels,
          telemetry: Object.keys(telemetry).length > 0 ? telemetry : undefined,
        });
      }
      for (const [gTag, gVal] of Object.entries(urltestGroups)) {
        hasUrltestCache = true;
        if (!cacheGroupTag) cacheGroupTag = gTag;
        const grp = asRecord(gVal);
        const outList = toStringList(grp.outbounds);
        for (const t of outList) memberTags.add(t);
        const rtUrl = asRecord(priorityMap[gTag]);
        const rtMode = asString(rtUrl.mode).trim().toLowerCase();
        const liveInfo = liveGroupByTag.get(gTag);
        const agActiveTag =
          asString(rtUrl.selected_tag ?? rtUrl.active_tag ?? rtUrl.now).trim() ||
          liveInfo?.selected ||
          asString(cache.active_tag).trim() ||
          outList[0] ||
          '';
        const agLatencyMs =
          resolveLatency(gTag, 0) ||
          resolveLatency(agActiveTag, 0) ||
          liveInfo?.rttMs ||
          0;
        autoGroups.push({
          groupTag: gTag,
          displayName: asString(grp.displayName, gTag),
          kind: 'urltest',
          outbounds: outList,
          activeTag: agActiveTag,
          latencyMs: agLatencyMs > 0 ? Math.round(agLatencyMs) : undefined,
          selectionMode: rtMode === 'manual' ? 'manual' : 'auto',
          url: asString(grp.url).trim() || undefined,
          testingUrls: toStringList(grp.testing_urls),
          multiUrlStrategy: asString(grp.multi_url_strategy).trim() || undefined,
          interval: asString(grp.interval).trim() || undefined,
          tolerance: asNumber(grp.tolerance, 0) || undefined,
          idleTimeout: asString(grp.idle_timeout).trim() || undefined,
          activeCheckInterval: asString(grp.active_check_interval).trim() || undefined,
          interruptExistConnections: asBool(grp.interrupt_exist_connections, false),
          fallbackActive: asBool(rtUrl.fallback_active, false),
          passedUrls: rtUrl.passed_urls !== undefined ? asNumber(rtUrl.passed_urls, 0) : undefined,
          totalUrls: rtUrl.total_urls !== undefined ? asNumber(rtUrl.total_urls, 0) : undefined,
          updatedAt: asNumber(rtUrl.updated_at, 0) || undefined,
          levels: [],
        });
      }

      // Also include any tags from outboundMetadata.names
      for (const tag of Object.keys(metaNames)) {
        if (tag.trim()) memberTags.add(tag.trim());
      }

      let members: SectionMemberItem[] = [];
      if (memberTags.size > 0) {
        members = Array.from(memberTags).map((tag, idx) => {
          const fromSource = nodeByTag.get(tag);
          const rawSectionProto = normalizeProtoLabel(asString(metaProtos[tag])) || fromSource?.protocol || '';
          if (rawSectionProto) protocols.add(rawSectionProto);
          const proto =
            asString(metaProtoLabels[tag]).trim() ||
            normalizeMemberProtoLabel(asString(metaProtos[tag])) ||
            normalizeMemberProtoLabel(liveGroupByTag.get(tag)?.kind ?? '') ||
            fromSource?.protocol ||
            'VLESS';
          const rawTr = (asString(metaTransports[tag]) || fromSource?.transport || '').trim().toUpperCase();
          const trLabel = rawTr && rawTr !== 'TCP' && rawTr !== 'RAW' ? rawTr : '';
          if (trLabel) transports.add(trLabel);
          const dispLabel = asString(metaNames[tag]) || fromSource?.label || tag;
          const metaSrcKey = asString(metaSources[tag]).trim();
          const subIdx = fromSource?.isSub ? subSourceIndexById.get(fromSource.sourceId) : undefined;
          const sourceKey = metaSrcKey || (subIdx ? `sub:${subIdx}` : 'manual');
          const sourceName = asString(metaSourceNames[tag]).trim() || fromSource?.sourceName || '';
          const lvl = levelByTag.get(tag);
          const memberObj: SectionMemberItem = {
            tag,
            label: dispLabel,
            protocol: proto,
            transport: trLabel || undefined,
            latencyMs: resolveLatency(tag, 0),
            level: lvl?.level ?? idx + 1,
            levelName: lvl?.levelName,
            levelIndex: lvl?.levelIndex ?? idx,
            active: false,
            sourceKey,
            sourceName: sourceName || undefined,
            prefix: asString(metaPrefixes[tag]).trim() || undefined,
            prefixBg: rawPrefixBg,
            prefixColor: rawPrefixColor,
            hidden: hiddenTagsSet.has(tag),
            exitCountry:
              asString(metaCountries[tag]).trim().toUpperCase() ||
              extractCountryFromLabel(dispLabel) ||
              undefined,
          };
          const pinned = getPinnedDomainsForMember(serverDomainRules, memberObj);
          if (pinned.length > 0) memberObj.pinnedDomains = pinned;
          return memberObj;
        });
      } else {
        // Fallback for minimal/legacy `raw.outbounds`
        const rawOutbounds = Array.isArray(raw.outbounds) ? raw.outbounds : [];
        members = rawOutbounds.map((ob, idx) => {
          const rec = asRecord(ob);
          const tag = asString(rec.tag ?? rec.code ?? rec.id, `node-${idx + 1}`).trim();
          const rawSectionProto = normalizeProtoLabel(asString(rec.protocol ?? rec.type));
          if (rawSectionProto) protocols.add(rawSectionProto);
          const proto = normalizeMemberProtoLabel(asString(rec.protocol ?? rec.type)) || 'VLESS';
          const rawTr = asString(rec.transport).trim().toUpperCase();
          const trLabel = rawTr && rawTr !== 'TCP' && rawTr !== 'RAW' ? rawTr : '';
          if (trLabel) transports.add(trLabel);
          const dispLabel = asString(rec.label ?? rec.name, tag);
          const memberObj: SectionMemberItem = {
            tag,
            label: dispLabel,
            protocol: proto,
            transport: trLabel || undefined,
            latencyMs: resolveLatency(tag, asNumber(rec.latency_ms ?? rec.latency, 0)),
            level: asNumber(rec.priority ?? rec.level, idx + 1),
            levelIndex: idx,
            active: false,
            sourceKey: 'manual',
            exitCountry: extractCountryFromLabel(dispLabel) || undefined,
          };
          const pinned = getPinnedDomainsForMember(serverDomainRules, memberObj);
          if (pinned.length > 0) memberObj.pinnedDomains = pinned;
          return memberObj;
        });
      }

      const conditionSummaries: ConditionSummaryItem[] = conditionRefs
        .map((cid): ConditionSummaryItem | null => {
          const cond = conditionsById.get(cid);
          if (!cond) return null;
          const chips: string[] = [];
          const pushChips = (prefix: string, ...sources: unknown[]) => {
            for (const v of toUniqueStrings(...sources)) chips.push(`${prefix}: ${v}`);
          };
          pushChips(
            'List',
            cond.community_lists,
            cond.user_domains,
            cond.domains,
            cond.domain_list,
            cond.custom_domains,
            cond.remote_domain_lists,
            cond.remote_subnet_lists,
            cond.user_subnets,
          );
          pushChips('GeoSite', cond.geosite_codes, cond.geosite, cond.geosite_categories);
          pushChips('GeoIP', cond.geoip_codes, cond.geoip, cond.geoip_categories);
          pushChips('RuleSet', cond.rule_set, cond.rule_set_with_subnets, cond.rule_sets, cond.rulesets);
          pushChips('Client', cond.source_ips, cond.client_ips, cond.fully_routed_ips, cond.source_ip_cidr);
          pushChips('MAC', cond.source_macs, cond.client_macs, cond.source_mac);
          pushChips('Port', cond.dst_ports, cond.ports, cond.source_ports);
          pushChips('Member', cond.children, cond.members, cond.member_refs);
          const rawCondType = asString(cond.condition_type ?? cond.type, 'atomic').trim().toLowerCase();
          const opRaw = asString(cond.logic ?? cond.operator ?? cond.match_mode, '').trim().toUpperCase();
          const isAll = rawCondType === 'all' || opRaw === 'AND';
          const isNot = rawCondType === 'not' || asBool(cond.invert ?? cond.negate, false);
          return {
            id: cid,
            name: asString(cond.name || cond.label, cid),
            type: rawCondType || 'rule',
            op: isAll ? 'AND' : 'OR',
            negated: isNot,
            chips,
          };
        })
        .filter((x): x is ConditionSummaryItem => x !== null);

      const directRuleGroups: DirectRuleGroup[] = [];
      const addDirectGroup = (grpLabel: string, ...sources: unknown[]) => {
        const list = toUniqueStrings(...sources);
        if (list.length > 0) directRuleGroups.push({ label: grpLabel, items: list });
      };
      addDirectGroup(tr('Домены', 'Domains'), raw.user_domains, raw.domains, raw.custom_domains);
      addDirectGroup(tr('Списки', 'Lists'), raw.community_lists);
      addDirectGroup('GeoSite', raw.geosite_codes, raw.geosite, raw.geosite_categories);
      addDirectGroup('GeoIP', raw.geoip_codes, raw.geoip, raw.geoip_categories);
      addDirectGroup('RuleSet', raw.rule_set, raw.rule_set_with_subnets, raw.rule_set_urls);
      addDirectGroup(tr('Подсети / IP', 'Subnets / IP'), raw.user_subnets, raw.subnets, raw.ip_cidr);
      addDirectGroup(tr('Закрепления', 'Pinned sites'), serverDomainRules);

      const balancerSummaries: BalancerSummaryItem[] = balancerRefs
        .map((bid): BalancerSummaryItem | null => {
          const bal = balancersById.get(bid);
          if (!bal) return null;
          const bTag = `bal-${id}-${bid}`;
          const matchedAg = autoGroups.find((ag) => ag.groupTag === bTag);
          return {
            id: bid,
            name: asString(bal.name || bal.label, bid),
            type: asString(bal.balancer_type, 'urltest').toUpperCase(),
            interval: matchedAg?.interval || (asNumber(bal.check_interval, 0) > 0 ? `${asNumber(bal.check_interval, 0)}s` : undefined),
            tolerance: matchedAg?.tolerance ?? (asNumber(bal.tolerance, 0) || undefined),
            nodesCount: matchedAg?.outbounds.length ?? members.length,
            activeTag: matchedAg?.activeTag,
            groupTag: matchedAg?.groupTag,
          };
        })
        .filter((x): x is BalancerSummaryItem => x !== null);

      for (const t of toStringList(cache.transports)) {
        const up = t.toUpperCase();
        if (up && up !== 'TCP' && up !== 'RAW') transports.add(up);
      }

      const firstBalancer = balancerRefs.map((bid) => balancersById.get(bid)).find(Boolean);
      const balancerType = asString(firstBalancer?.balancer_type).trim().toLowerCase();
      const selMode = asString(
        raw.section_selection_mode ?? raw.strategy ?? raw.selector_type,
      )
        .trim()
        .toLowerCase();

      const groupKey =
        cacheGroupTag ||
        asString(raw.outbound_group ?? raw.selector ?? groupRefs[0] ?? balancerRefs[0], id).trim();

      const liveSelector = liveGroupByTag.get(`sel-${id}`) ?? liveGroupByTag.get(id);
      const activeSelectorTag =
        selectedOverrides.get(id) ??
        (asString(prio.selected_tag).trim() ||
          liveSelector?.selected ||
          asString(raw.active_selected_tag || cache.active_tag).trim());

      const matchedAg = activeSelectorTag
        ? autoGroups.find((ag) => ag.groupTag === activeSelectorTag)
        : undefined;

      let effectiveActiveTag = matchedAg?.activeTag || activeSelectorTag || '';
      if (matchedAg || (activeSelectorTag && liveGroupByTag.has(activeSelectorTag))) {
        const visited = new Set<string>();
        let cur = matchedAg ? matchedAg.groupTag : activeSelectorTag;
        let hops = 0;
        while (cur && hops < 4 && !visited.has(cur)) {
          visited.add(cur);
          const nextSel =
            liveGroupByTag.get(cur)?.selected ||
            (cur === matchedAg?.groupTag ? matchedAg.activeTag : undefined);
          if (!nextSel || nextSel === cur || visited.has(nextSel)) break;
          cur = nextSel;
          hops += 1;
        }
        if (cur && cur !== matchedAg?.groupTag) {
          effectiveActiveTag = cur;
        }
      }

      const activeTag = effectiveActiveTag || activeSelectorTag || members[0]?.tag || '';
      for (const m of members) {
        m.active = Boolean(activeSelectorTag && m.tag === activeSelectorTag);
      }
      if (asBool(raw.sort_by_latency, false) && members.length > 1) {
        members.sort((a, b) =>
          a.latencyMs > 0 && b.latencyMs > 0
            ? a.latencyMs - b.latencyMs
            : a.latencyMs > 0
              ? -1
              : b.latencyMs > 0
                ? 1
                : 0,
        );
      }

      const activeMember =
        members.find((m) => m.active) ??
        (activeTag ? members.find((m) => m.tag === activeTag) : undefined) ??
        members[0];
      const strategyType: DashboardSectionItem['strategyType'] =
        category === 'dpi'
          ? 'desync'
          : category === 'direct'
            ? 'direct'
            : category === 'dns'
              ? 'dns'
              : category === 'block'
                ? 'block'
                : matchedAg
                  ? matchedAg.kind
                  : hasPriorityCache ||
                      selMode === 'priority' ||
                      balancerType === 'priority' ||
                      Object.keys(prio).length > 0
                    ? 'priority'
                    : hasUrltestCache ||
                        selMode === 'urltest' ||
                        balancerType === 'urltest' ||
                        groupKey.includes('urltest') ||
                        members.length > 1
                      ? 'urltest'
                      : 'selector';

      const engineBadges: string[] = [];
      let engineLabel = '';
      let protocolSummary = '';
      let protocolBadge = '';
      let extraCount = 0;
      let transportBadges: string[] = [];
      let desyncPresetLabel: string | undefined;
      let col2Label = tr('Сервер', 'Server');
      let col2Value = activeMember?.label || activeTag || '';
      let col3Label = tr('Селектор', 'Selector');
      let strategyLabel = tr('Ручной выбор', 'Manual');
      const hideTrafficAndConns =
        category === 'direct' || category === 'dns' || category === 'block';

      if (category === 'dpi') {
        const presetRaw = asString(raw.desync_preset, 'auto').trim() || 'auto';
        desyncPresetLabel = formatDesyncPresetLabel(presetRaw);
        protocolBadge = 'Core Desync';
        engineBadges.push('Core Desync');
        engineLabel = `Core Desync (${desyncPresetLabel})`;
        col2Label = tr('Движок', 'Engine');
        col2Value = 'Tachyon Core (Desync)';
        col3Label = tr('Стратегия', 'Strategy');
        strategyLabel = `Desync • ${desyncPresetLabel}`;
      } else if (category === 'direct') {
        protocolBadge = 'WAN';
        engineBadges.push('WAN');
        engineLabel = tr('Прямой выход (WAN)', 'Direct (WAN)');
        col2Label = tr('Маршрут', 'Route');
        col2Value = tr('Прямой выход (WAN)', 'Direct (WAN)');
        col3Label = tr('Режим', 'Mode');
        strategyLabel = tr('Напрямую (мимо прокси)', 'Direct bypass');
      } else if (category === 'dns') {
        protocolBadge = 'DNS';
        engineBadges.push('DNS');
        const dnsSrv = asString(raw.dns_server, 'DoH/DoT');
        engineLabel = dnsSrv;
        col2Label = tr('DNS-сервер', 'DNS server');
        col2Value = dnsSrv;
        col3Label = tr('Протокол', 'Protocol');
        strategyLabel = 'DNS';
      } else if (category === 'block') {
        protocolBadge = 'Reject';
        engineBadges.push('Reject');
        engineLabel = tr('Блокировка', 'Reject');
        col2Label = tr('Действие', 'Action');
        col2Value = tr('Блокировка (Reject)', 'Block (Reject)');
        col3Label = tr('Правило', 'Rule');
        strategyLabel = 'Reject';
      } else {
        const mainProto =
          normalizeProtoLabel(asString(cache.protocol)) ||
          (activeMember?.protocol ? normalizeProtoLabel(activeMember.protocol) : '') ||
          Array.from(protocols)[0] ||
          'VLESS';
        const nodeCount = asNumber(cache.node_count, members.length);
        extraCount = Math.max(0, nodeCount - 1);
        transportBadges = Array.from(transports).slice(0, 3);
        protocolBadge = mainProto;
        protocolSummary = [mainProto, extraCount > 0 ? `+${extraCount}` : '', ...transportBadges]
          .filter(Boolean)
          .join(' ');
        if (protocolSummary) engineBadges.push(protocolSummary);
        engineLabel = activeMember?.label || activeTag || mainProto;
        col2Label = tr('Сервер', 'Server');
        col2Value = activeMember?.label || activeTag || mainProto;
        col3Label = tr('Селектор', 'Selector');
        const balName = asString(firstBalancer?.name || firstBalancer?.label).trim();
        strategyLabel = matchedAg
          ? `${matchedAg.displayName} (${matchedAg.kind === 'urltest' ? 'URLTest' : 'Priority'})`
          : strategyType === 'urltest'
            ? balName
              ? `${balName} (URLTest)`
              : 'Stability (URLTest)'
            : strategyType === 'priority'
              ? balName
                ? `${balName} (Priority)`
                : 'Priority'
              : tr('Ручной выбор', 'Manual');
      }

      const chainTraffic =
        parsed.trafficByChain.get(groupKey) ??
        parsed.trafficByChain.get(activeTag) ??
        parsed.trafficByChain.get(id) ??
        { download: 0, upload: 0, count: 0 };

      const sectionLatency =
        (latencyOverrides.get(id) ??
          (matchedAg?.latencyMs ||
            (activeSelectorTag ? resolveLatency(activeSelectorTag, 0) : 0) ||
            (activeTag ? resolveLatency(activeTag, 0) : 0))) ||
        failoverRttByKey.get(groupKey) ||
        failoverRttByKey.get(id) ||
        asNumber(cache.latency_ms, activeMember?.latencyMs ?? 0);

      const subtitle = resolveSectionSubtitle(name, label, category, desyncPresetLabel);
      const serviceStatus: SectionServiceStatus | undefined =
        category !== 'proxy'
          ? {
              status: asString(cache.status).toLowerCase() === 'conflict'
                ? 'conflict'
                : asString(cache.status).toLowerCase() === 'stopped'
                  ? 'stopped'
                  : category === 'dpi' || category === 'dns' || category === 'direct' || category === 'block'
                    ? 'running'
                    : 'unconfigured',
              restarts: asNumber(cache.restarts, 0),
              unstable: asBool(cache.unstable, false),
              message: asString(cache.statusMessage || cache.message).trim() || subtitle,
            }
          : undefined;

      return {
        id,
        name,
        label,
        icon: asString(raw.icon).trim() || undefined,
        iconDomain: asString(raw.icon_domain).trim() || undefined,
        category,
        engineLabel,
        engineBadges,
        protocolBadge,
        extraCount,
        transportBadges,
        desyncPresetLabel,
        protocolSummary,
        subtitle,
        col2Label,
        col2Value,
        col3Label,
        strategyType,
        strategyLabel,
        activeSelectorTag: activeSelectorTag || undefined,
        activeTag,
        activeNodeLabel: activeMember?.label || activeTag,
        download: chainTraffic.download,
        upload: chainTraffic.upload,
        connections: chainTraffic.count,
        latencyMs: Math.round(sectionLatency),
        hidden,
        hideTrafficAndConns,
        members,
        subscriptionMeta,
        subscriptionSourceCount: subscriptionMeta.length,
        autoGroups,
        conditionRefs,
        conditionSummaries,
        directRuleGroups,
        balancerSummaries,
        serviceStatus,
        serverDomainRules,
        sectionOrderIndex,
        prefixBg: rawPrefixBg,
        prefixColor: rawPrefixColor,
      };
    })
    .filter((item): item is DashboardSectionItem => item !== null);
}

export function normalizeAdblockStats(
  raw: JsonRecord | null,
  period: AdblockPeriod,
  disabled = false,
  error = false,
): AdblockStats {
  if (!raw || disabled) {
    return {
      ok: !disabled && !error,
      period,
      total_blocked: 0,
      unique_domains: 0,
      unique_clients: 0,
      top_domains: [],
      clients: [],
      recent_events: [],
      disabled,
      error,
    };
  }
  const topDomains = Array.isArray(raw.top_domains)
    ? raw.top_domains.map((item) => {
        const r = asRecord(item);
        return {
          domain: asString(r.domain),
          count: asNumber(r.count, 0),
          matched_rule: asString(r.matched_rule),
          list_source: asString(r.list_source),
          last_seen: asNumber(r.last_seen, 0),
        };
      }).filter((d) => Boolean(d.domain))
    : [];

  const clients = Array.isArray(raw.clients)
    ? raw.clients.map((item) => {
        const r = asRecord(item);
        const topRaw = Array.isArray(r.top_domains) ? r.top_domains : [];
        const top_domains = topRaw
          .map((t) => {
            const trRec = asRecord(t);
            const domain = asString(trRec.domain).trim();
            return domain ? { domain, count: asNumber(trRec.count, 0) } : null;
          })
          .filter((x): x is { domain: string; count: number } => x !== null);
        return {
          client_ip: asString(r.client_ip),
          client_name: asString(r.client_name),
          blocked_count: asNumber(r.blocked_count, 0),
          unique_domains: asNumber(r.unique_domains, 0),
          last_seen: asNumber(r.last_seen, 0),
          top_domains: top_domains.length > 0 ? top_domains : undefined,
        };
      }).filter((c) => Boolean(c.client_ip))
    : [];

  const recentEvents = Array.isArray(raw.recent_events)
    ? raw.recent_events.map((item) => {
        const r = asRecord(item);
        return {
          timestamp_unix: asNumber(r.timestamp_unix, 0),
          client_ip: asString(r.client_ip),
          client_name: asString(r.client_name),
          domain: asString(r.domain),
          matched_rule: asString(r.matched_rule),
          list_source: asString(r.list_source),
        };
      }).filter((e) => Boolean(e.domain))
    : [];

  return {
    ok: asBool(raw.ok, true),
    period,
    total_blocked: asNumber(raw.total_blocked, 0),
    unique_domains: asNumber(raw.unique_domains, topDomains.length),
    unique_clients: asNumber(raw.unique_clients, clients.length),
    top_domains: topDomains,
    clients,
    recent_events: recentEvents,
  };
}

export function normalizeRoutingProfiles(raw: JsonRecord | null): RoutingProfilesOverview | null {
  if (!raw) return null;
  const profilesRaw = Array.isArray(raw.profiles) ? raw.profiles : [];
  const profiles: RoutingProfileItem[] = profilesRaw
    .map((item) => {
      const r = asRecord(item);
      const id = asString(r.id).trim();
      if (!id) return null;
      return {
        id,
        name: asString(r.name, id),
        enabled: asBool(r.enabled, true),
      };
    })
    .filter((p): p is RoutingProfileItem => p !== null);

  return {
    mode: asString(raw.mode, 'auto'),
    active_profile: asString(raw.active_profile, 'rule'),
    reason: asString(raw.reason),
    profiles,
  };
}

export function latencyTone(ms: number): 'ok' | 'warn' | 'danger' | 'muted' {
  if (ms <= 0) return 'muted';
  if (ms <= 120) return 'ok';
  if (ms <= 250) return 'warn';
  return 'danger';
}
