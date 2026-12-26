// @ts-nocheck
/* eslint-disable */
import { extractMasqueEntries } from '../../../helpers/masqueConfigList';
import { prettyBytes } from '../../../helpers/prettyBytes';
import { humanizeRuntimeTag } from '../../helpers/humanizeTag';
import { tr } from '../../helpers/i18n';
import { cleanBalancerTagId, getOutboundTagBySection } from '../../runtimeTags';
import { Tachyon } from '../../types';
import { getDashboardSectionTypeFilter } from '../dashboard/dashboardLayout';
import {
  formatDuration,
  formatEndpoint,
  normalizeString,
  parseStartedAt,
} from './formatters';

export type MonitoringTabId = 'active' | 'closed' | 'blocked';
export type ConnectionDataSource = 'core' | 'conntrack';
export type ConnectionSourceFilter = 'all' | 'core' | 'conntrack';

export type LocalDeviceChoices = Record<string, string>;

export interface ClashConnectionMetadata {
  chains?: string[];
  destinationIP?: string;
  destinationPort?: string | number;
  dnsMode?: string;
  dnsResolution?: string;
  dnsUpstream?: string;
  fakeIP?: string;
  host?: string;
  inbound?: string;
  network?: string;
  processPath?: string;
  protocol?: string;
  resolvedIP?: string;
  sniffProtocol?: string;
  sourceIP?: string;
  sourcePort?: string | number;
  type?: string;
}

export interface ClashConnection {
  chains?: string[];
  dataSource?: ConnectionDataSource;
  download?: number;
  id?: string;
  metadata?: ClashConnectionMetadata;
  rule?: string;
  rulePayload?: string;
  start?: string;
  upload?: number;
}

export interface ClashConnectionsPayload {
  connections?: ClashConnection[];
}

export interface MonitoredConnection extends ClashConnection {
  id: string;
  closedAt?: number;
  lastSeenAt: number;
  startedAtMs?: number;
}

export function getConnectionDataSource(
  connection: ClashConnection,
): ConnectionDataSource {
  if (
    connection.dataSource === 'conntrack' ||
    normalizeString(connection.id).startsWith('ct:') ||
    normalizeString(connection.metadata?.type).toLowerCase() === 'conntrack'
  ) {
    return 'conntrack';
  }
  return 'core';
}

export function getConnectionTupleKey(connection: ClashConnection): string {
  const meta = connection.metadata || {};
  const proto = normalizeString(meta.network || 'tcp').toLowerCase();
  const src = normalizeString(meta.sourceIP);
  const sport = normalizeString(meta.sourcePort);
  const dst = normalizeString(meta.destinationIP);
  const dport = normalizeString(meta.destinationPort);
  if (!src || !sport || !dst || !dport) {
    return '';
  }
  return `${proto}|${src}|${sport}|${dst}|${dport}`;
}

export function getConnectionClientSocketKey(
  connection: ClashConnection,
): string {
  const meta = connection.metadata || {};
  const proto = normalizeString(meta.network || 'tcp').toLowerCase();
  const src = normalizeString(meta.sourceIP);
  const sport = normalizeString(meta.sourcePort);
  const dport = normalizeString(meta.destinationPort);
  if (!src || !sport || !dport) {
    return '';
  }
  return `${proto}|${src}|${sport}|${dport}`;
}

function isFakeIpV4(ip: string): boolean {
  const parts = normalizeString(ip).split('.');
  if (parts.length !== 4) return false;
  const nums = parts.map((p) => Number(p));
  if (nums.some((n) => !Number.isInteger(n) || n < 0 || n > 255)) return false;
  return nums[0] === 198 && (nums[1] & 0xfe) === 18;
}

export function mergeCoreAndConntrackConnections(
  coreConnections: ClashConnection[] = [],
  conntrackConnections: ClashConnection[] = [],
): ClashConnection[] {
  const result: ClashConnection[] = [];
  const seenTuples = new Set<string>();
  const seenClientSockets = new Set<string>();
  const seenIds = new Set<string>();

  for (const conn of coreConnections) {
    if (!conn || typeof conn !== 'object') continue;
    const id = normalizeString(conn.id);
    if (id) seenIds.add(id);
    const tkey = getConnectionTupleKey(conn);
    if (tkey) seenTuples.add(tkey);
    const dst = normalizeString(conn.metadata?.destinationIP);
    const skey = getConnectionClientSocketKey(conn);
    // Match by client socket without dst only when core omitted destinationIP;
    // otherwise two UDP peers on the same (src, sport, dport) would collide.
    if (!dst && skey) seenClientSockets.add(skey);
    result.push({
      ...conn,
      dataSource: getConnectionDataSource(conn),
    });
  }

  for (const ct of conntrackConnections) {
    if (!ct || typeof ct !== 'object') continue;
    const dst = normalizeString(ct.metadata?.destinationIP);
    if (isFakeIpV4(dst)) continue;
    const id = normalizeString(ct.id);
    if (id && seenIds.has(id)) continue;
    const tkey = getConnectionTupleKey(ct);
    if (tkey && seenTuples.has(tkey)) continue;
    const skey = getConnectionClientSocketKey(ct);
    if (skey && seenClientSockets.has(skey)) continue;
    if (id) seenIds.add(id);
    if (tkey) seenTuples.add(tkey);
    if (!dst && skey) seenClientSockets.add(skey);
    result.push({
      ...ct,
      dataSource: 'conntrack',
    });
  }

  return result;
}

export function normalizeConnectionsPayload(
  value: unknown,
): ClashConnectionsPayload {
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    return {};
  }

  return value as ClashConnectionsPayload;
}

export function getListValues(value?: string[] | string): string[] {
  if (!value) {
    return [];
  }

  if (Array.isArray(value)) {
    return value.map((item) => normalizeString(item)).filter(Boolean);
  }

  return normalizeString(value)
    .split(/\s+/)
    .map((item) => item.trim())
    .filter(Boolean);
}

export function getUrlTestIds(section: Tachyon.ConfigSection): string[] {
  const values = getListValues(section.urltests);
  return values.length
    ? values
    : section.urltest_enabled === '1'
      ? ['urltest']
      : [];
}

export function getUrlTestTag(sectionName: string, id: string): string {
  const cleanId = cleanBalancerTagId(sectionName, id);
  return getOutboundTagBySection(
    cleanId === 'urltest'
      ? `${sectionName}-urltest`
      : `${sectionName}-urltest-${cleanId}`,
  );
}

export function getDisplayName(section: Tachyon.ConfigSection): string {
  return (
    normalizeString(section.label) ||
    normalizeString(section.name) ||
    section['.name']
  );
}

let routeDisplayNames: Record<string, string> = {};
let serverDisplayNames: Record<string, string> = {};
let routeSections: Array<{ sectionName: string; displayName: string }> = [];
let explicitDirectSection = false;
let showRouterConnectionsEnabled = false;
let infraOutboundEndpoints = new Set<string>();

export function getRouteDisplayNames(): Record<string, string> {
  return routeDisplayNames;
}

export function getServerDisplayNames(): Record<string, string> {
  return serverDisplayNames;
}

export function getRouteSections(): Array<{
  sectionName: string;
  displayName: string;
}> {
  return routeSections;
}

export function hasExplicitDirectSection(): boolean {
  return explicitDirectSection;
}

export function shouldShowRouterConnections(): boolean {
  return showRouterConnectionsEnabled;
}

export function setShowRouterConnections(enabled: boolean): void {
  showRouterConnectionsEnabled = Boolean(enabled);
}

export function setInfraOutboundEndpoints(endpoints: Iterable<string>): void {
  const next = new Set<string>();
  for (const ep of endpoints) {
    const clean = normalizeString(ep).toLowerCase().replace(/\.$/, '');
    if (clean) next.add(clean);
  }
  infraOutboundEndpoints = next;
}

function addInfraEndpointToken(target: Set<string>, raw: unknown): void {
  let s = normalizeString(raw);
  if (!s) return;
  const schemeIdx = s.indexOf('://');
  if (schemeIdx !== -1) {
    s = s.slice(schemeIdx + 3);
  }
  s = s.split(/[/?#]/)[0]?.trim() || '';
  const atIdx = s.lastIndexOf('@');
  if (atIdx !== -1) {
    s = s.slice(atIdx + 1).trim();
  }
  let host = s;
  if (s.startsWith('[')) {
    const endIdx = s.indexOf(']');
    host = (endIdx !== -1 ? s.slice(1, endIdx) : s.slice(1)).trim();
  } else {
    const colonIdx = s.lastIndexOf(':');
    const firstColonIdx = s.indexOf(':');
    if (colonIdx !== -1 && colonIdx === firstColonIdx) {
      const portPart = s.slice(colonIdx + 1);
      if (/^\d+$/.test(portPart)) {
        host = s.slice(0, colonIdx).trim();
      }
    }
  }
  host = host.replace(/\.$/, '').toLowerCase();
  if (host && host !== 'localhost' && host !== '127.0.0.1' && host !== '::1') {
    target.add(host);
  }
}

function isLoopbackAddress(ip: string): boolean {
  const clean = normalizeString(ip).replace(/^\[|\]$/g, '');
  return (
    !clean ||
    clean === '127.0.0.1' ||
    clean === '::1' ||
    clean === '0.0.0.0' ||
    clean === '::' ||
    clean.startsWith('127.')
  );
}

export function isInternalOrRouterConnection(
  connection: ClashConnection,
  infraEndpoints: Set<string> = infraOutboundEndpoints,
): boolean {
  const meta = connection.metadata;
  const srcIp = normalizeString(meta?.sourceIP);
  if (isLoopbackAddress(srcIp)) {
    return true;
  }
  const inbound = normalizeString(meta?.inbound).toLowerCase();
  if (inbound === 'service-mixed-in') {
    return true;
  }
  const connType = normalizeString(meta?.type).toLowerCase();
  if (connType === 'dns') {
    return true;
  }
  const chains = Array.isArray(connection.chains)
    ? connection.chains
        .map((c) => normalizeString(c).toLowerCase())
        .filter(Boolean)
    : [];
  if (
    chains.length > 0 &&
    chains.every((c) => c === 'dns' || c === 'dns-out')
  ) {
    return true;
  }
  const dstIp = normalizeString(meta?.destinationIP).toLowerCase();
  if (dstIp && infraEndpoints.has(dstIp)) {
    return true;
  }
  const host = normalizeString(meta?.host).replace(/\.$/, '').toLowerCase();
  if (host && infraEndpoints.has(host)) {
    return true;
  }
  return false;
}

export function setRouteDisplayNames(
  names: Record<string, string>,
  servers: Record<string, string> = {},
  sections: Array<{ sectionName: string; displayName: string }> = [],
  hasDirectSection = false,
): void {
  routeDisplayNames = names;
  serverDisplayNames = servers;
  routeSections = sections;
  explicitDirectSection = hasDirectSection;
}

export function isDirectOrDnsCoreRoute(route: string): boolean {
  const lower = normalizeString(route).toLowerCase();
  return (
    !lower ||
    lower === '-' ||
    lower === 'direct' ||
    lower === 'direct-out' ||
    lower === 'dns' ||
    lower === 'dns-out' ||
    lower === 'bypass' ||
    lower === 'bypass-out'
  );
}

const EXACT_EXCLUDED_ROUTING_NAMES = new Set([
  'block',
  'block-out',
  'reject',
  'bypass',
  'bypass-out',
  'direct',
  'direct-out',
  'dns',
  'dns-out',
  'wan',
  'failover',
  'tachyon-failover',
  'kernel-conntrack',
  'conntrack',
  'nf_conntrack',
]);

export function isExcludedRoutingName(name: string, action = ''): boolean {
  const lower = normalizeString(name).toLowerCase();
  const act = normalizeString(action).toLowerCase();
  if (!lower || lower === '-') return true;
  if (act === 'connection') {
    return false;
  }
  if (
    !act &&
    routeSections.some(
      (s) =>
        s.displayName.toLowerCase() === lower ||
        s.sectionName.toLowerCase() === lower,
    )
  ) {
    return false;
  }
  if (act === 'desync' || lower.includes('desync')) {
    return false;
  }
  return (
    act === 'block' ||
    act === 'reject' ||
    act === 'bypass' ||
    act === 'direct' ||
    act === 'dns' ||
    EXACT_EXCLUDED_ROUTING_NAMES.has(lower) ||
    lower.includes('failover')
  );
}

export function buildRouteDisplayNames(
  sections: Tachyon.ConfigSection[],
  outboundMetadata?: Pick<Tachyon.GetOutboundMetadata, 'sources'> | null,
): {
  routeDisplayNames: Record<string, string>;
  serverDisplayNames: Record<string, string>;
  routeSections: Array<{ sectionName: string; displayName: string }>;
  hasExplicitDirectSection: boolean;
} {
  const map: Record<string, string> = {
    'bypass-out': 'Bypass',
    bypass: 'Bypass',
    'direct-out': 'direct',
    direct: 'direct',
    'lo-direct-out': 'direct',
    'lan-direct-out': 'direct',
    'kernel-conntrack': 'direct',
    conntrack: 'direct',
    nf_conntrack: 'direct',
    'block-out': 'block',
    block: 'block',
    reject: 'block',
    'dns-out': 'DNS',
    dns: 'DNS',
    'hijack-dns': 'DNS',
    'main-dns-server': 'DNS',
    'bootstrap-dns-server': 'DNS',
    'fallback-dns-server': 'DNS',
    'fakeip-dns-server': 'DNS',
    'tachyon-failover': 'Failover',
  };
  const serverMap: Record<string, string> = {};
  const routeSectionItems: Array<{ sectionName: string; displayName: string }> =
    [];
  let foundExplicitDirectSection = false;
  const urltestsBySection = new Map<string, string[]>();
  const balancersBySection = new Map<string, string[]>();
  const uniqueSourceOwners = new Map<string, string | null>();
  const SOURCE_TAG_PREFIXES = [
    'awgconf-',
    'awg-',
    'warp-',
    'ovpn-',
    'sub-',
    'link-',
    'fptn-',
    'iface-',
    'desync-',
    'wg-',
    'vless-',
    'vmess-',
    'trojan-',
    'ss-',
    'hy2-',
    'tuic-',
    'mieru-',
    'naive-',
    'anytls-',
    'snell-',
    'trusttunnel-',
    'tewfai-',
    'masque-',
    'openconnect-',
    'shadowtls-',
    'tailscale-',
    'custom-',
  ];

  sections
    .filter((section) => section['.type'] === 'urltest')
    .forEach((section) => {
      const owner = normalizeString(section.section);
      const id = normalizeString(section.id) || section['.name'];
      if (!owner || !id) {
        return;
      }

      urltestsBySection.set(owner, [
        ...(urltestsBySection.get(owner) || []),
        id,
      ]);
    });

  sections
    .filter(
      (section) => section['.type'] === 'balancer' && section.enabled !== '0',
    )
    .forEach((section) => {
      const owner = normalizeString(section.section);
      const id = normalizeString(section.id) || section['.name'];
      if (!owner || !id) {
        return;
      }
      balancersBySection.set(owner, [
        ...(balancersBySection.get(owner) || []),
        id,
      ]);
    });

  const DPI_SECTION_ACTIONS = new Set(['desync']);

  sections
    .filter((section) => section['.type'] === 'section')
    .filter((section) => section.enabled !== '0')
    .forEach((section) => {
      const sectionName = section['.name'];
      const displayName = getDisplayName(section);
      const action = normalizeString(section.action).toLowerCase();
      const connType = normalizeString(
        (section as { connection_type?: string }).connection_type,
      ).toLowerCase();
      const lowerName = normalizeString(sectionName).toLowerCase();
      const lowerDisplayName = normalizeString(displayName).toLowerCase();
      if (
        action === 'direct' ||
        connType === 'direct' ||
        lowerName === 'direct'
      ) {
        foundExplicitDirectSection = true;
      }

      if (!sectionName || !displayName) {
        return;
      }

      const isDpiSection =
        DPI_SECTION_ACTIONS.has(action) ||
        lowerName.includes('desync') ||
        lowerDisplayName.includes('desync');

      const typeFilter = getDashboardSectionTypeFilter();
      let isCategoryAllowed = true;
      if (isDpiSection) {
        isCategoryAllowed = typeFilter.dpi !== false;
      } else if (
        isExcludedRoutingName(sectionName, action) ||
        isExcludedRoutingName(displayName, action)
      ) {
        isCategoryAllowed = false;
      } else {
        isCategoryAllowed = typeFilter.proxy !== false;
      }

      if (isCategoryAllowed) {
        routeSectionItems.push({ sectionName, displayName });
      }
      map[getOutboundTagBySection(sectionName)] = displayName;
      map[`sel-${sectionName}`] = displayName;
      map[`desync-sec-${sectionName}`] = displayName;
      map[`tailscale-sec-${sectionName}`] = displayName;
      map[`${sectionName}-dns-server`] = displayName;
      map[`dns-${sectionName}`] = displayName;
      const runtimeTag = normalizeString(section.runtime_outbound_tag);
      if (runtimeTag && !map[runtimeTag]) {
        map[runtimeTag] = displayName;
      }
      const urltestIds =
        urltestsBySection.get(sectionName) || getUrlTestIds(section);
      urltestIds.forEach((id) => {
        map[getUrlTestTag(sectionName, id)] = displayName;
      });
      const balIds = new Set<string>([
        ...(balancersBySection.get(sectionName) || []),
        ...getListValues(
          (section as { balancer_refs?: string | string[] }).balancer_refs,
        ),
      ]);
      balIds.forEach((id) => {
        map[`bal-${sectionName}-${id}`] = displayName;
        map[`${sectionName}-urltest-${id}`] = displayName;
        map[`${sectionName}-priority-${id}`] = displayName;
      });
      getListValues(section.outbound_source_refs).forEach((srcId) => {
        if (!uniqueSourceOwners.has(srcId)) {
          uniqueSourceOwners.set(srcId, displayName);
        } else if (uniqueSourceOwners.get(srcId) !== displayName) {
          uniqueSourceOwners.set(srcId, null);
        }
      });
    });

  sections
    .filter(
      (section) =>
        section['.type'] === 'outbound_source' && section.enabled !== '0',
    )
    .forEach((source) => {
      const srcId = source['.name'];
      if (!srcId) return;
      const ownerLabel = uniqueSourceOwners.get(srcId) || '';
      const label = ownerLabel;
      if (!label) return;
      for (const prefix of SOURCE_TAG_PREFIXES) {
        const tag = `${prefix}${srcId}`;
        if (!map[tag]) {
          map[tag] = label;
        }
      }
      if (source.source_type === 'custom_json' && source.custom_json) {
        try {
          const parsed = JSON.parse(String(source.custom_json)) as Record<
            string,
            unknown
          >;
          const customTag =
            typeof parsed?.tag === 'string' ? normalizeString(parsed.tag) : '';
          if (customTag && !map[customTag]) {
            map[customTag] = label;
          }
        } catch {
          // ignore malformed custom json
        }
      }
    });

  if (
    outboundMetadata?.sources &&
    typeof outboundMetadata.sources === 'object'
  ) {
    for (const [tagRaw, srcIdRaw] of Object.entries(outboundMetadata.sources)) {
      const tag = normalizeString(tagRaw);
      const srcId = normalizeString(srcIdRaw);
      if (!tag || !srcId || map[tag]) continue;
      const ownerLabel = uniqueSourceOwners.get(srcId);
      if (ownerLabel) {
        map[tag] = ownerLabel;
      }
    }
  }

  const defaultDesyncSecs = sections.filter(
    (s) =>
      s['.type'] === 'section' &&
      s.enabled !== '0' &&
      (normalizeString(s.action).toLowerCase() === 'desync' ||
        normalizeString(s.connection_type).toLowerCase() === 'desync') &&
      getListValues(s.outbound_source_refs).length === 0,
  );
  if (defaultDesyncSecs.length === 1) {
    const dSec = defaultDesyncSecs[0];
    const dLabel = normalizeString(dSec.label || dSec.name || dSec['.name']);
    if (dLabel && !map['adaptive-desync-default']) {
      map['adaptive-desync-default'] = dLabel;
    }
  }

  sections
    .filter((section) => section['.type'] === 'server')
    .filter((section) => section.enabled !== '0')
    .forEach((section) => {
      const sectionName = section['.name'];
      const displayName = getDisplayName(section);

      if (!sectionName || !displayName) {
        return;
      }

      serverMap[`srv-${sectionName}`] = displayName;
      serverMap[`srv-${sectionName}-inner`] = displayName;
      serverMap[`server-${sectionName}-in`] = displayName;
      serverMap[`server-${sectionName}-in-inner`] = displayName;
    });

  const nextInfraEndpoints = new Set<string>();
  const settingsSec = sections.find(
    (section) => section['.type'] === 'settings',
  ) as Record<string, unknown> | undefined;
  if (settingsSec && 'show_router_connections' in settingsSec) {
    const rawShow = settingsSec.show_router_connections;
    showRouterConnectionsEnabled =
      rawShow === '1' || rawShow === 1 || rawShow === true;
  }

  sections
    .filter(
      (section) =>
        section['.type'] === 'outbound_source' && section.enabled !== '0',
    )
    .forEach((source) => {
      const rec = source as unknown as Record<string, unknown>;
      for (const field of [
        'server',
        'wg_endpoint',
        'warp_server',
        'fptn_preferred_server',
        'csqtt_server',
        'csqtt_turn_server',
      ]) {
        addInfraEndpointToken(nextInfraEndpoints, rec[field]);
      }
      for (const link of getListValues(
        rec.proxy_links as string[] | string | undefined,
      )) {
        addInfraEndpointToken(nextInfraEndpoints, link);
      }
      const confItems = [
        ...getListValues(rec.amnezia_configs as string[] | string | undefined),
        normalizeString(rec.amnezia_conf_text),
      ];
      for (const confText of confItems) {
        if (!confText) continue;
        for (const line of confText.split(/\r?\n/)) {
          const eqIdx = line.indexOf('=');
          if (
            eqIdx !== -1 &&
            line.slice(0, eqIdx).trim().toLowerCase() === 'endpoint'
          ) {
            addInfraEndpointToken(nextInfraEndpoints, line.slice(eqIdx + 1));
          }
        }
      }
      for (const mqEntry of extractMasqueEntries(rec.masque_configs)) {
        addInfraEndpointToken(nextInfraEndpoints, mqEntry.server);
      }
    });

  routeDisplayNames = map;
  serverDisplayNames = serverMap;
  routeSections = routeSectionItems.sort(
    (a, b) => b.sectionName.length - a.sectionName.length,
  );
  explicitDirectSection = foundExplicitDirectSection;
  infraOutboundEndpoints = nextInfraEndpoints;

  return {
    routeDisplayNames: map,
    serverDisplayNames: serverMap,
    routeSections,
    hasExplicitDirectSection: foundExplicitDirectSection,
  };
}

export function getRouteDisplayNameByTag(tag: string): string {
  if (!tag) {
    return '';
  }

  if (routeDisplayNames[tag]) {
    return routeDisplayNames[tag];
  }

  const manualSection = routeSections.find(({ sectionName }) => {
    if (
      tag === sectionName ||
      tag === `sel-${sectionName}` ||
      tag === `desync-sec-${sectionName}` ||
      tag === `tailscale-sec-${sectionName}` ||
      tag === `${sectionName}-dns-server` ||
      tag === `dns-${sectionName}` ||
      tag.startsWith(`bal-${sectionName}-`) ||
      tag.startsWith(`${sectionName}-urltest-`) ||
      tag.startsWith(`${sectionName}-priority-`)
    ) {
      return true;
    }
    return tag.startsWith(`${sectionName}-`) && tag.endsWith('-out');
  });

  if (manualSection?.displayName) {
    return manualSection.displayName;
  }

  if (tag.endsWith('-dns-server') || tag.startsWith('dns-')) {
    return 'DNS';
  }

  return '';
}

export function getRouteTagFromRule(rule?: string): string {
  const norm = normalizeString(rule);
  const match = norm.match(/=>\s*route\(([^)]+)\)/);
  if (match?.[1]) {
    return normalizeString(match[1]).replace(/^['"]|['"]$/g, '');
  }
  const directMatch = norm.match(
    /=>\s*(hijack-dns|reject|direct-out|bypass-out|block-out|dns-out|direct|bypass|block|dns)\b/i,
  );
  if (directMatch?.[1]) {
    return directMatch[1].toLowerCase();
  }
  const outboundMatch = norm.match(/\boutbound=([^\s,)]+)/i);
  if (outboundMatch?.[1]) {
    return normalizeString(outboundMatch[1]).replace(/^['"]|['"]$/g, '');
  }
  return '';
}

export function formatConnectionDuration(
  connection: MonitoredConnection,
  pausedAt?: number | null,
): string {
  const startedAt = parseStartedAt(connection);
  const finishedAt = connection.closedAt || pausedAt || Date.now();

  return formatDuration(finishedAt - startedAt);
}

export function formatBytes(value?: number): string {
  return prettyBytes(Number.isFinite(value) ? Number(value) : 0);
}

export function getConnectionSourceIp(connection: ClashConnection): string {
  return normalizeString(connection.metadata?.sourceIP);
}

export function getConnectionInboundTag(connection: ClashConnection): string {
  const metaExtra = connection.metadata as
    | (ClashConnection['metadata'] & {
        inbound?: string;
        inboundName?: string;
        inboundTag?: string;
      })
    | undefined;
  const inbound = normalizeString(
    metaExtra?.inbound || metaExtra?.inboundName || metaExtra?.inboundTag,
  );
  if (inbound) {
    return inbound;
  }

  const metadataType = normalizeString(connection.metadata?.type);
  const metadataTypeParts = metadataType.split('/');
  const metadataTag = normalizeString(
    metadataTypeParts.length > 1
      ? metadataTypeParts[metadataTypeParts.length - 1]
      : metadataType,
  );

  if (metadataTag) {
    return metadataTag;
  }

  const ruleInbound = normalizeString(connection.rule).match(
    /(?:^|\s)inbound=([^\s]+)/,
  );

  return normalizeString(ruleInbound?.[1]);
}

export function getServerDisplayNameByInboundTag(tag: string): string {
  return normalizeString(serverDisplayNames[tag]);
}

export function getDeviceName(
  ip: string,
  localDeviceChoices: LocalDeviceChoices = {},
): string {
  const raw = normalizeString(localDeviceChoices[ip]);
  if (!raw) return '';
  const match = raw.match(/^(?:IP|MAC):\s*[^\s—]+\s*—\s*(.+)$/i);
  if (match && match[1]) {
    return match[1].trim();
  }
  if (!raw.startsWith('IP:') && !raw.startsWith('MAC:') && raw !== ip) {
    return raw;
  }
  return '';
}

export function getServerSourceNameByIp(
  ip: string,
  connections: MonitoredConnection[] = [],
): string {
  if (!ip) {
    return '';
  }

  for (const connection of connections) {
    if (getConnectionSourceIp(connection) !== ip) {
      continue;
    }

    const serverName = getServerDisplayNameByInboundTag(
      getConnectionInboundTag(connection),
    );

    if (serverName) {
      return serverName;
    }
  }

  return '';
}

export function getDeviceFilterLabel(
  ip: string,
  connections: MonitoredConnection[] = [],
  localDeviceChoices: LocalDeviceChoices = {},
): string {
  const serverName = getServerSourceNameByIp(ip, connections);
  const deviceName = getDeviceName(ip, localDeviceChoices);
  const label = deviceName ? `${deviceName} (${ip})` : ip;
  return serverName ? `${label} · ${serverName}` : label;
}

export function getSourceCellParts(
  connection: MonitoredConnection,
  _connections: MonitoredConnection[] = [],
  localDeviceChoices: LocalDeviceChoices = {},
) {
  const ip = getConnectionSourceIp(connection);
  const inboundTag = getConnectionInboundTag(connection);
  const serverName = getServerDisplayNameByInboundTag(inboundTag);
  const deviceName = getDeviceName(ip, localDeviceChoices);
  const primary = (ip ? deviceName || ip : serverName || inboundTag) || '-';
  const copyValue = deviceName ? `${deviceName} (${ip})` : primary;

  return {
    primary,
    ip: deviceName ? ip : '',
    inbound: serverName || inboundTag,
    copyValue,
    searchValue: [deviceName, ip, serverName, inboundTag]
      .filter(Boolean)
      .join(' '),
  };
}

export function formatConnectionDnsResolutionLabel(resolution: string): string {
  switch (resolution) {
    case 'remote_proxy':
      return tr('удалённый прокси', 'remote proxy');
    case 'local':
      return tr('локально', 'local');
    case 'direct_ip':
      return tr('прямой IP', 'direct IP');
    default:
      return resolution;
  }
}

export function getTargetCellParts(connection: MonitoredConnection): {
  primary: string;
  destinationIp: string;
  dnsDetail: string;
  dnsDetailTooltip: string;
  port: string;
  searchValue: string;
} {
  const metadata = connection.metadata || {};
  const host = normalizeString(metadata.host);
  const rawDestinationIp = normalizeString(metadata.destinationIP);
  const fakeIp =
    normalizeString(metadata.fakeIP) ||
    (isFakeIpV4(rawDestinationIp) ? rawDestinationIp : '');
  const rawResolvedIp = normalizeString(metadata.resolvedIP);
  const resolvedIp =
    rawResolvedIp ||
    (rawDestinationIp &&
    rawDestinationIp !== fakeIp &&
    !isFakeIpV4(rawDestinationIp) &&
    rawDestinationIp !== host
      ? rawDestinationIp
      : '');
  const dnsUpstream = normalizeString(metadata.dnsUpstream);
  const dnsResolution = normalizeString(metadata.dnsResolution);
  const port = normalizeString(metadata.destinationPort);
  const primaryTarget = host || rawDestinationIp;
  const primary = primaryTarget ? formatEndpoint(primaryTarget, port) : '-';
  const destinationIp =
    host && rawDestinationIp && rawDestinationIp !== host
      ? isFakeIpV4(rawDestinationIp)
        ? `${rawDestinationIp} (FakeIP)`
        : rawDestinationIp
      : '';

  const dnsParts: string[] = [];
  if (fakeIp && !destinationIp.includes(fakeIp)) {
    dnsParts.push(`FakeIP: ${fakeIp}`);
  }
  if (dnsUpstream) {
    dnsParts.push(`DNS: ${dnsUpstream}`);
  }
  if (resolvedIp && resolvedIp !== rawDestinationIp) {
    dnsParts.push(`IP: ${resolvedIp}`);
  } else if (dnsResolution === 'remote_proxy') {
    dnsParts.push(tr('DNS: на стороне прокси', 'DNS: remote proxy'));
  } else if (dnsResolution === 'local' && dnsUpstream) {
    dnsParts.push(tr('локально', 'local'));
  }

  const tooltipParts: string[] = [];
  if (fakeIp) tooltipParts.push(`FakeIP: ${fakeIp}`);
  if (dnsUpstream) {
    tooltipParts.push(`${tr('DNS upstream', 'DNS upstream')}: ${dnsUpstream}`);
  }
  if (resolvedIp) {
    tooltipParts.push(`${tr('Реальный IP', 'Resolved IP')}: ${resolvedIp}`);
  } else if (dnsResolution === 'remote_proxy') {
    tooltipParts.push(
      tr(
        'Передано удалённому прокси — разрешение имени на стороне прокси',
        'Sent to remote proxy — resolved on the proxy side',
      ),
    );
  }
  if (dnsResolution) {
    tooltipParts.push(
      `${tr('Разрешение DNS', 'DNS resolution')}: ${formatConnectionDnsResolutionLabel(dnsResolution)}`,
    );
  }

  return {
    primary,
    destinationIp,
    dnsDetail: dnsParts.join(' · '),
    dnsDetailTooltip: tooltipParts.join('\n'),
    port,
    searchValue: [
      primary,
      host,
      rawDestinationIp,
      fakeIp,
      resolvedIp,
      dnsUpstream,
      port,
    ]
      .filter(Boolean)
      .join(' '),
  };
}

export function getConnectionInterceptionMode(
  connection: MonitoredConnection,
): string {
  if (getConnectionDataSource(connection) === 'conntrack') {
    return 'direct';
  }
  const metadata = connection.metadata || {};
  const inbound = normalizeString(metadata.inbound).toLowerCase();
  const metaType = normalizeString(metadata.type).toLowerCase();
  const dstIp = normalizeString(metadata.destinationIP);

  let mode = '';
  if (inbound.includes('tproxy') || metaType.includes('tproxy')) {
    mode = 'TProxy';
  } else if (inbound.includes('tun') || metaType.includes('tun')) {
    mode = 'TUN';
  } else if (inbound.includes('mixed') || metaType.includes('mixed')) {
    mode = 'Mixed';
  } else if (inbound.includes('socks') || metaType.includes('socks')) {
    mode = 'SOCKS';
  } else if (inbound.includes('http') || metaType.includes('http')) {
    mode = 'HTTP';
  } else if (inbound.includes('redir') || metaType.includes('redir')) {
    mode = 'Redirect';
  }

  if (isFakeIpV4(dstIp)) {
    return mode ? `${mode} · FakeIP` : 'FakeIP';
  }
  if (mode) {
    return mode;
  }
  const route = getRoute(connection);
  return route.toLowerCase() === 'direct' ? 'direct' : '';
}

const GENERIC_ROUTE_TAGS = new Set([
  'direct',
  'direct-out',
  'lo-direct-out',
  'lan-direct-out',
  'bypass',
  'bypass-out',
  'block',
  'block-out',
  'reject',
  'dns',
  'dns-out',
  'hijack-dns',
]);

export function getRoute(connection: MonitoredConnection): string {
  const chains = Array.isArray(connection.chains)
    ? connection.chains
    : Array.isArray(connection.metadata?.chains)
      ? connection.metadata.chains
      : [];
  const fallbackRouteTag = getRouteTagFromRule(connection.rule);
  const specificChainTag = chains.find((tag) => {
    const clean = normalizeString(tag);
    if (!clean || GENERIC_ROUTE_TAGS.has(clean.toLowerCase())) {
      return false;
    }
    const display = getRouteDisplayNameByTag(clean);
    return Boolean(display && !GENERIC_ROUTE_TAGS.has(display.toLowerCase()));
  });
  if (specificChainTag) {
    return (
      getRouteDisplayNameByTag(specificChainTag) ||
      normalizeString(specificChainTag)
    );
  }
  if (
    fallbackRouteTag &&
    !GENERIC_ROUTE_TAGS.has(fallbackRouteTag.toLowerCase())
  ) {
    const fallbackDisplay = getRouteDisplayNameByTag(fallbackRouteTag);
    if (
      fallbackDisplay &&
      !GENERIC_ROUTE_TAGS.has(fallbackDisplay.toLowerCase())
    ) {
      return fallbackDisplay;
    }
  }
  const routeTag = [...chains]
    .reverse()
    .find((tag) => Boolean(getRouteDisplayNameByTag(tag)));
  const rawChainTag = [...chains]
    .map((tag) => normalizeString(tag))
    .reverse()
    .find((clean) => {
      if (!clean) return false;
      const lower = clean.toLowerCase();
      return (
        !GENERIC_ROUTE_TAGS.has(lower) &&
        !lower.endsWith('-in') &&
        !getServerDisplayNameByInboundTag(clean)
      );
    });
  const cleanFallback =
    fallbackRouteTag &&
    !GENERIC_ROUTE_TAGS.has(fallbackRouteTag.toLowerCase()) &&
    !fallbackRouteTag.toLowerCase().endsWith('-in')
      ? normalizeString(fallbackRouteTag)
      : '';
  const route =
    getRouteDisplayNameByTag(routeTag || '') ||
    getRouteDisplayNameByTag(fallbackRouteTag) ||
    (getConnectionDataSource(connection) === 'conntrack' ? 'direct' : '') ||
    normalizeString(routeTag) ||
    cleanFallback ||
    rawChainTag ||
    normalizeString(fallbackRouteTag);

  return route || '-';
}

export function getNetwork(connection: MonitoredConnection): string {
  const metadata = connection.metadata || {};
  const rawNet = normalizeString(metadata.network).toLowerCase();
  const proto = normalizeString(metadata.protocol).toLowerCase();
  const sniffProto = normalizeString(metadata.sniffProtocol).toLowerCase();
  const metaType = normalizeString(metadata.type).toLowerCase();
  const ruleStr = normalizeString(connection.rule).toLowerCase();

  if (
    rawNet === 'quic' ||
    proto === 'quic' ||
    sniffProto === 'quic' ||
    metaType.includes('quic') ||
    /\bprotocol=quic\b/.test(ruleStr)
  ) {
    return 'quic';
  }

  if (rawNet === 'udp') {
    const portNum = Number(metadata.destinationPort);
    const hasSniffedHost = Boolean(normalizeString(metadata.host));
    if (portNum === 443 && hasSniffedHost) {
      return 'quic';
    }
  }

  return rawNet || '-';
}

function extractReadableRulePart(raw: string): string {
  if (!raw) return '';
  return raw
    .replace(/\binbound=\[[^\]]+\]\s*/gi, '')
    .replace(/\binbound=[^\s]+\s*/gi, '')
    .replace(/([a-z0-9_.-]+)-community-([a-z0-9_.-]+)-rs\b/gi, 'community:$2')
    .replace(/\bcommunity-([a-z0-9_.-]+)-rs\b/gi, 'community:$1')
    .replace(/\s+/g, ' ')
    .trim();
}

export function formatMatchedRuleSummary(
  connection: MonitoredConnection,
): string {
  const payload = normalizeString(connection.rulePayload);
  const rule = normalizeString(connection.rule);
  if (payload) {
    return extractReadableRulePart(payload);
  }
  if (rule) {
    return extractReadableRulePart(rule);
  }
  return '';
}

export function getSelectedNodeLabel(
  connection: MonitoredConnection,
  routeLabel?: string,
): string {
  const resolvedRoute = routeLabel || getRoute(connection);
  const chains = Array.isArray(connection.chains)
    ? connection.chains
    : Array.isArray(connection.metadata?.chains)
      ? connection.metadata.chains
      : [];
  const leafNode = normalizeString(chains[chains.length - 1]);
  const leafDisplay = getRouteDisplayNameByTag(leafNode);
  if (
    leafNode &&
    leafNode !== resolvedRoute &&
    leafDisplay !== resolvedRoute &&
    leafNode !== `${resolvedRoute}-out` &&
    !leafNode.endsWith('-out') &&
    !leafNode.startsWith('sel-') &&
    !leafNode.startsWith('desync-sec-') &&
    !leafNode.startsWith('tailscale-sec-') &&
    !GENERIC_ROUTE_TAGS.has(leafNode.toLowerCase())
  ) {
    return humanizeRuntimeTag(leafNode, leafDisplay, {
      directBlockLabels: false,
    });
  }
  return '';
}

export function getRouteTooltip(
  connection: MonitoredConnection,
  routeLabel?: string,
): string {
  const resolvedRoute = routeLabel || getRoute(connection);
  const lines: string[] = [];
  if (resolvedRoute && resolvedRoute !== '-') {
    lines.push(`${tr('Секция', 'Section')}: ${resolvedRoute}`);
  }

  const payload = normalizeString(connection.rulePayload);
  const rule = normalizeString(connection.rule);
  if (payload) {
    lines.push(
      `${tr('Сработавшее условие', 'Matched condition')}: ${extractReadableRulePart(payload)}`,
    );
  }
  if (rule) {
    const cleanedRule = extractReadableRulePart(rule);
    if (cleanedRule && cleanedRule !== extractReadableRulePart(payload)) {
      lines.push(`${tr('Правило', 'Rule')}: ${cleanedRule}`);
    }
  }

  const selectedNode = getSelectedNodeLabel(connection, resolvedRoute);
  if (selectedNode) {
    lines.push(`${tr('Узел', 'Node')}: ${selectedNode}`);
  }

  return lines.join('\n') || resolvedRoute || '-';
}

export function sortConnections(
  connections: MonitoredConnection[],
  tab: MonitoringTabId,
): MonitoredConnection[] {
  return [...connections].sort((a, b) => {
    if (tab === 'closed') {
      return (b.closedAt || 0) - (a.closedAt || 0);
    }

    return parseStartedAt(b) - parseStartedAt(a);
  });
}

export function normalizeSearchValue(value: string): string {
  return value.toLowerCase().replace(/\s+/g, ' ').trim();
}

export function getSearchValues(
  connection: MonitoredConnection,
  connections: MonitoredConnection[] = [],
  localDeviceChoices: LocalDeviceChoices = {},
  pausedAt?: number | null,
): string[] {
  const target = getTargetCellParts(connection);
  const source = getSourceCellParts(
    connection,
    connections,
    localDeviceChoices,
  );

  const net = getNetwork(connection);
  const dstPort = normalizeString(connection.metadata?.destinationPort);
  return [
    connection.id,
    getConnectionDataSource(connection),
    getConnectionInterceptionMode(connection),
    target.primary,
    target.destinationIp,
    dstPort,
    net,
    net === 'quic' ? 'udp' : '',
    getRoute(connection),
    getSelectedNodeLabel(connection),
    // Rule expressions can list unrelated candidate rule sets for this route.
    formatConnectionDuration(connection, pausedAt),
    formatBytes(connection.download),
    formatBytes(connection.upload),
    source.primary,
    source.copyValue,
    source.searchValue,
  ].filter(Boolean);
}

export interface FilterConnectionsOptions {
  dataSourceFilter?: ConnectionSourceFilter;
  deviceFilter?: string;
  routeFilter?: string;
  deviceFilters?: Iterable<string>;
  routeFilters?: Iterable<string>;
  networkFilters?: Iterable<string>;
  sourceIpFilter?: string;
  destinationFilter?: string;
  hideUnmatchedDirectInCore?: boolean;
  hideInternalRouterConnections?: boolean;
  searchQuery: string;
  tab: MonitoringTabId;
  activeConnections: MonitoredConnection[];
  closedConnections: MonitoredConnection[];
  localDeviceChoices?: LocalDeviceChoices;
  allFilterValue?: string;
  pausedAt?: number | null;
}

function normalizeMultiFilterSet(
  multiValues: Iterable<string> | undefined,
  singleValue: string | undefined,
  allFilterValue: string,
): Set<string> {
  const result = new Set<string>();
  if (multiValues) {
    for (const item of multiValues) {
      const normalized = normalizeString(item);
      if (normalized && normalized !== allFilterValue) {
        result.add(normalized);
      }
    }
  } else if (singleValue && singleValue !== allFilterValue) {
    result.add(singleValue);
  }
  return result;
}

export function filterVisibleConnections(
  options: FilterConnectionsOptions,
): MonitoredConnection[] {
  const {
    dataSourceFilter = 'all',
    deviceFilter,
    routeFilter,
    deviceFilters,
    routeFilters,
    networkFilters,
    sourceIpFilter = '',
    destinationFilter = '',
    hideUnmatchedDirectInCore = false,
    hideInternalRouterConnections = false,
    searchQuery,
    tab,
    activeConnections,
    closedConnections,
    localDeviceChoices = {},
    allFilterValue = 'all',
    pausedAt,
  } = options;

  const normalizedSourceFilter: ConnectionSourceFilter =
    dataSourceFilter === 'core' || dataSourceFilter === 'conntrack'
      ? dataSourceFilter
      : 'all';

  const activeDeviceSet = normalizeMultiFilterSet(
    deviceFilters,
    deviceFilter,
    allFilterValue,
  );
  const activeRouteSet = normalizeMultiFilterSet(
    routeFilters,
    routeFilter,
    allFilterValue,
  );
  const activeNetworkSet = new Set<string>();
  if (networkFilters) {
    for (const net of networkFilters) {
      const normalized = normalizeString(net).toLowerCase();
      if (normalized && normalized !== allFilterValue) {
        activeNetworkSet.add(normalized);
      }
    }
  }

  const allConnections = [...activeConnections, ...closedConnections];
  const sourceList = tab === 'active' ? activeConnections : closedConnections;
  const sorted = sortConnections(sourceList, tab);
  const normalizedSearch = normalizeSearchValue(searchQuery);
  const normalizedSourceIpFilter = normalizeSearchValue(sourceIpFilter);
  const normalizedDestFilter = normalizeSearchValue(destinationFilter);

  return sorted.filter((connection) => {
    const sourceKind = getConnectionDataSource(connection);
    if (
      hideInternalRouterConnections &&
      sourceKind === 'core' &&
      isInternalOrRouterConnection(connection)
    ) {
      return false;
    }
    if (
      normalizedSourceFilter !== 'all' &&
      sourceKind !== normalizedSourceFilter
    ) {
      return false;
    }

    const sourceIp = getConnectionSourceIp(connection);
    const isMatchingDevice =
      activeDeviceSet.size === 0 || activeDeviceSet.has(sourceIp);

    if (normalizedSourceIpFilter) {
      const sourceParts = getSourceCellParts(
        connection,
        allConnections,
        localDeviceChoices,
      );
      const sourceMatches = [
        sourceIp,
        sourceParts.primary,
        sourceParts.ip,
        sourceParts.searchValue,
      ].some((v) => normalizeSearchValue(v).includes(normalizedSourceIpFilter));
      if (!sourceMatches) {
        return false;
      }
    }

    if (normalizedDestFilter) {
      const targetParts = getTargetCellParts(connection);
      const dstIp = normalizeString(connection.metadata?.destinationIP);
      const dstHost = normalizeString(connection.metadata?.host);
      const dstPort = normalizeString(connection.metadata?.destinationPort);
      const destMatches = [
        targetParts.primary,
        targetParts.destinationIp,
        dstIp,
        dstHost,
        dstPort,
        dstPort ? `:${dstPort}` : '',
        dstIp && dstPort ? `${dstIp}:${dstPort}` : '',
      ].some((v) => normalizeSearchValue(v).includes(normalizedDestFilter));
      if (!destMatches) {
        return false;
      }
    }

    const connRoute = getRoute(connection);
    if (
      normalizedSourceFilter === 'core' &&
      hideUnmatchedDirectInCore &&
      activeRouteSet.size === 0 &&
      isDirectOrDnsCoreRoute(connRoute)
    ) {
      return false;
    }
    const isMatchingRoute =
      activeRouteSet.size === 0 || activeRouteSet.has(connRoute);

    const connNet = (getNetwork(connection) || '').toLowerCase();
    const isMatchingNetwork =
      activeNetworkSet.size === 0 || activeNetworkSet.has(connNet);

    if (!isMatchingDevice || !isMatchingRoute || !isMatchingNetwork) {
      return false;
    }

    if (!normalizedSearch) {
      return true;
    }

    return getSearchValues(
      connection,
      allConnections,
      localDeviceChoices,
      pausedAt,
    ).some((value) => normalizeSearchValue(value).includes(normalizedSearch));
  });
}
