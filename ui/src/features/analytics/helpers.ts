import { apiClient } from '../../api/client';
import type { JsonRecord } from '../../api/types';
import { tr } from '../../i18n';

export type DnsBlockPeriod = '1h' | '24h' | '7d' | 'all';

export interface NormalizedConnection {
  id: string;
  source: 'core' | 'conntrack';
  network: string;
  srcIp: string;
  dstIp: string;
  dstPort: number;
  host: string;
  outbound: string;
  chains: string[];
  inbound: string;
  rule: string;
  upload: number;
  download: number;
  startTs: number;
}

export interface DnsBlockDomainStat {
  domain: string;
  count: number;
  matchedRule: string;
  listSource: string;
  lastSeen: number;
}

export interface DnsBlockClientStat {
  clientIp: string;
  clientName: string;
  blockedCount: number;
  uniqueDomains: number;
  lastSeen: number;
  topDomains: DnsBlockDomainStat[];
}

export interface DnsBlockEventItem {
  timestampUnix: number;
  clientIp: string;
  clientName: string;
  domain: string;
  matchedRule: string;
  listSource: string;
}

export interface ParsedDnsBlockStats {
  period: DnsBlockPeriod;
  totalBlocked: number;
  uniqueClients: number;
  uniqueDomains: number;
  clients: DnsBlockClientStat[];
  topDomains: DnsBlockDomainStat[];
  recentEvents: DnsBlockEventItem[];
}

export interface PrometheusMetricRow {
  name: string;
  value: string;
  help: string;
}

export function asRecord(val: unknown): JsonRecord {
  return val && typeof val === 'object' && !Array.isArray(val)
    ? (val as JsonRecord)
    : {};
}

export function asArray(val: unknown): unknown[] {
  return Array.isArray(val) ? val : [];
}

export function asString(val: unknown, fallback = ''): string {
  if (typeof val === 'string') return val;
  if (typeof val === 'number' && Number.isFinite(val)) return String(val);
  return fallback;
}

export function asNumber(val: unknown, fallback = 0): number {
  const n = typeof val === 'number' ? val : Number(val);
  return Number.isFinite(n) ? n : fallback;
}

export function asBool(val: unknown, fallback = false): boolean {
  if (typeof val === 'boolean') return val;
  if (typeof val === 'number' && Number.isFinite(val)) return val !== 0;
  if (val === '1' || val === 'true') return true;
  if (val === '0' || val === 'false') return false;
  return fallback;
}

export function isEntwarePlatform(platform?: unknown): boolean {
  const plat = asRecord(platform);
  const kind = asString(plat.kind).toLowerCase();
  const os = asString(plat.os).toLowerCase();
  return Boolean(plat.is_keenetic || kind.includes('entware') || os.includes('entware') || os.includes('keenetic'));
}

export function isOpenWrtOnlyFix(fixId: string): boolean {
  const base = fixId.split(':')[0].toLowerCase();
  if (base === 'install_entware_netfilter_pkgs') return false;
  return base.includes('dnsmasq') || base.includes('odhcpd') || base.includes('uhttpd');
}

export function prettyBytes(bytes: number): string {
  const safe = Math.max(0, Number.isFinite(bytes) ? bytes : 0);
  if (safe < 1024) return `${Math.round(safe)} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let val = safe / 1024;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  return `${val >= 100 ? val.toFixed(0) : val >= 10 ? val.toFixed(1) : val.toFixed(2)} ${units[idx]}`;
}

export function formatUptime(totalSecs: number): string {
  const secs = Math.max(0, Math.floor(Number.isFinite(totalSecs) ? totalSecs : 0));
  const days = Math.floor(secs / 86400);
  const hours = Math.floor((secs % 86400) / 3600);
  const mins = Math.floor((secs % 3600) / 60);
  const rem = secs % 60;
  if (days > 0) return `${days}d ${hours}h ${mins}m`;
  if (hours > 0) return `${hours}h ${mins}m`;
  if (mins > 0) return `${mins}m ${rem}s`;
  return `${rem}s`;
}

export function formatTimestamp(unixSec: number): string {
  if (!unixSec || !Number.isFinite(unixSec)) return '—';
  const ms = unixSec > 1e12 ? unixSec : unixSec * 1000;
  try {
    return new Date(ms).toLocaleTimeString([], {
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
    });
  } catch {
    return String(unixSec);
  }
}

export function formatDurationSince(startTsMs: number): string {
  if (!startTsMs || !Number.isFinite(startTsMs)) return '—';
  return formatUptime((Date.now() - startTsMs) / 1000);
}

export function isPrivacyModeEnabled(): boolean {
  try {
    if (typeof localStorage === 'undefined') return false;
    return localStorage.getItem('tachyon_privacy_mode') === '1';
  } catch {
    return false;
  }
}

export function maskIp(ip: string): string {
  const clean = ip.trim();
  if (!clean || !isPrivacyModeEnabled()) return clean;
  if (clean.includes(':')) {
    const parts = clean.split(':');
    return `${parts.slice(0, 2).join(':')}:•••`;
  }
  const octets = clean.split('.');
  if (octets.length === 4) {
    return `${octets[0]}.${octets[1]}.•••.•••`;
  }
  return '•••';
}

export async function copyText(text: string): Promise<boolean> {
  try {
    if (typeof navigator !== 'undefined' && navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fallback below
  }
  try {
    if (typeof document === 'undefined') return false;
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.left = '-9999px';
    document.body.appendChild(ta);
    ta.focus();
    ta.select();
    const ok = typeof document.execCommand === 'function' ? document.execCommand('copy') : false;
    document.body.removeChild(ta);
    return ok;
  } catch {
    return false;
  }
}

export function downloadBlobFile(
  content: string,
  filename: string,
  mimeType: string,
): void {
  if (typeof document === 'undefined' || typeof URL === 'undefined') return;
  const blob = new Blob([content], { type: mimeType });
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = filename;
  link.rel = 'noopener';
  document.body.appendChild(link);
  try {
    link.click();
  } finally {
    document.body.removeChild(link);
    URL.revokeObjectURL(url);
  }
}

export async function downloadBugReportYaml(): Promise<void> {
  const yaml = await apiClient.getText('/api/diagnostics/bugreport');
  if (!yaml || !yaml.trim()) {
    throw new Error(tr('Сервер вернул пустой баг-репорт', 'Server returned empty bug report'));
  }
  downloadBlobFile(yaml, 'tachyon-bugreport.yaml', 'text/yaml;charset=utf-8');
}

export function parsePrometheusMetrics(raw: string): PrometheusMetricRow[] {
  const helpMap = new Map<string, string>();
  const rows: PrometheusMetricRow[] = [];
  for (const rawLine of raw.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line) continue;
    if (line.startsWith('# HELP ')) {
      const rest = line.slice(7).trim();
      const sp = rest.indexOf(' ');
      if (sp > 0) {
        helpMap.set(rest.slice(0, sp), rest.slice(sp + 1).trim());
      }
      continue;
    }
    if (line.startsWith('#')) continue;
    const match = line.match(/^([a-zA-Z_:][a-zA-Z0-9_:]*(?:\{[^}]*\})?)\s+(.+)$/);
    if (!match) continue;
    const fullName = match[1];
    const baseName = fullName.split('{')[0];
    rows.push({
      name: fullName,
      value: match[2].trim(),
      help: helpMap.get(baseName) ?? '',
    });
  }
  return rows;
}

function parseStartTimestamp(raw: unknown): number {
  if (typeof raw === 'number' && Number.isFinite(raw)) {
    return raw > 1e12 ? raw : raw * 1000;
  }
  if (typeof raw === 'string' && raw.trim()) {
    const parsed = Date.parse(raw);
    if (Number.isFinite(parsed)) return parsed;
  }
  return 0;
}

export function routeToneClass(outbound: string): string {
  const lower = outbound.toLowerCase();
  if (lower.includes('block') || lower.includes('reject') || lower.includes('drop')) {
    return 'tachyon_monitoring-page__route--block';
  }
  if (lower.includes('desync') || lower.includes('dpi')) {
    return 'tachyon_monitoring-page__route--dpi';
  }
  if (lower.includes('direct')) {
    return 'tachyon_monitoring-page__route--direct';
  }
  return 'tachyon_monitoring-page__route--proxy';
}

export interface ParsedConnectionsPayload {
  items: NormalizedConnection[];
  downloadTotal: number;
  uploadTotal: number;
}

export function parseConnectionsPayload(raw: unknown): ParsedConnectionsPayload {
  const root = asRecord(raw);
  const clashObj = asRecord(root.clash);
  const clashList = asArray(clashObj.connections);
  const directList = asArray(root.connections);

  let downloadTotal = asNumber(clashObj.downloadTotal ?? root.downloadTotal, 0);
  let uploadTotal = asNumber(clashObj.uploadTotal ?? root.uploadTotal, 0);

  const items: NormalizedConnection[] = [];
  const seen = new Set<string>();

  const pushClashItem = (entry: unknown) => {
    const rec = asRecord(entry);
    const meta = asRecord(rec.metadata);
    const id = asString(rec.id);
    if (id && seen.has(id)) return;
    if (id) seen.add(id);
    const chains = asArray(rec.chains)
      .map((c) => asString(c))
      .filter(Boolean);
    const dstIp = asString(meta.destinationIP);
    const dstPort = asNumber(meta.destinationPort, 0);
    const host = asString(meta.host) || dstIp;
    const rawNet = asString(meta.network, 'tcp').toLowerCase();
    const protoMeta = asString(meta.protocol).toLowerCase();
    const sniffProto = asString(meta.sniffProtocol).toLowerCase();
    const ruleStr = asString(rec.rule);
    const isQuic =
      rawNet === 'quic' ||
      protoMeta === 'quic' ||
      sniffProto === 'quic' ||
      /\bprotocol=quic\b/i.test(ruleStr) ||
      (rawNet === 'udp' && dstPort === 443 && Boolean(asString(meta.host)));
    items.push({
      id: id || `${asString(meta.sourceIP)}-${host}-${items.length}`,
      source: asString(rec.dataSource) === 'conntrack' || asString(meta.type).toLowerCase() === 'conntrack' ? 'conntrack' : 'core',
      network: isQuic ? 'quic' : rawNet,
      srcIp: asString(meta.sourceIP),
      dstIp,
      dstPort,
      host,
      outbound: chains[0] || asString(rec.outbound, 'direct'),
      chains,
      inbound: asString(meta.inbound),
      rule: ruleStr,
      upload: asNumber(rec.upload, 0),
      download: asNumber(rec.download, 0),
      startTs: parseStartTimestamp(rec.start),
    });
  };

  if (clashList.length > 0) {
    for (const item of clashList) {
      pushClashItem(item);
    }
  }

  for (const entry of directList) {
    const rec = asRecord(entry);
    if (rec.metadata && typeof rec.metadata === 'object') {
      pushClashItem(rec);
      continue;
    }
    const id = asString(rec.id);
    if (id && seen.has(id)) continue;
    if (id) seen.add(id);
    const dstIp = asString(rec.dst_ip);
    const host = asString(rec.host) || dstIp;
    const outbound = asString(rec.outbound, 'direct');
    items.push({
      id: id || `${asString(rec.src_ip)}-${host}-${items.length}`,
      source: asString(rec.source) === 'conntrack' ? 'conntrack' : 'core',
      network: asString(rec.network, 'tcp').toLowerCase(),
      srcIp: asString(rec.src_ip),
      dstIp,
      dstPort: asNumber(rec.dst_port, 0),
      host,
      outbound,
      chains: outbound ? [outbound] : [],
      inbound: asString(rec.inbound),
      rule: asString(rec.rule),
      upload: asNumber(rec.upload, 0),
      download: asNumber(rec.download, 0),
      startTs: parseStartTimestamp(rec.start),
    });
  }

  const conntrackList = asArray(root.conntrack);
  for (const entry of conntrackList) {
    const rec = asRecord(entry);
    const meta = asRecord(rec.metadata);
    const id = asString(rec.id) || `ct-${asString(meta.sourceIP ?? rec.src_ip)}-${asString(meta.destinationIP ?? rec.dst_ip)}-${items.length}`;
    if (seen.has(id)) continue;
    seen.add(id);
    const dstIp = asString(meta.destinationIP ?? rec.dst_ip);
    const dstPort = asNumber(meta.destinationPort ?? rec.dst_port, 0);
    const host = asString(meta.host ?? rec.host) || dstIp;
    const rawNet = asString(meta.network ?? rec.network, 'tcp').toLowerCase();
    const outbound = asArray(rec.chains).map((c) => asString(c)).filter(Boolean)[0] || asString(rec.outbound, 'direct');
    items.push({
      id,
      source: 'conntrack',
      network: rawNet === 'udp' && dstPort === 443 && Boolean(asString(meta.host ?? rec.host)) ? 'quic' : rawNet,
      srcIp: asString(meta.sourceIP ?? rec.src_ip),
      dstIp,
      dstPort,
      host,
      outbound,
      chains: outbound ? [outbound] : ['direct'],
      inbound: asString(meta.inbound ?? rec.inbound),
      rule: asString(rec.rule, 'conntrack'),
      upload: asNumber(rec.upload, 0),
      download: asNumber(rec.download, 0),
      startTs: parseStartTimestamp(rec.start),
    });
  }

  if (downloadTotal === 0 && items.length > 0) {
    downloadTotal = items.reduce((sum, item) => sum + item.download, 0);
  }
  if (uploadTotal === 0 && items.length > 0) {
    uploadTotal = items.reduce((sum, item) => sum + item.upload, 0);
  }

  return { items, downloadTotal, uploadTotal };
}

export function parseDnsBlockStats(
  raw: unknown,
  fallbackPeriod: DnsBlockPeriod,
): ParsedDnsBlockStats {
  const root = asRecord(raw);
  const periodRaw = asString(root.period, fallbackPeriod);
  const period: DnsBlockPeriod =
    periodRaw === '1h' || periodRaw === '24h' || periodRaw === '7d' || periodRaw === 'all'
      ? periodRaw
      : fallbackPeriod;

  const clients = asArray(root.clients).map((entry) => {
    const rec = asRecord(entry);
    const topDomains = asArray(rec.top_domains).map((d) => {
      const dr = asRecord(d);
      return {
        domain: asString(dr.domain),
        count: asNumber(dr.count, 0),
        matchedRule: asString(dr.matched_rule),
        listSource: asString(dr.list_source),
        lastSeen: asNumber(dr.last_seen, 0),
      };
    });
    return {
      clientIp: asString(rec.client_ip),
      clientName: asString(rec.client_name),
      blockedCount: asNumber(rec.blocked_count, 0),
      uniqueDomains: asNumber(rec.unique_domains, 0),
      lastSeen: asNumber(rec.last_seen, 0),
      topDomains,
    };
  });

  const topDomains = asArray(root.top_domains).map((entry) => {
    const rec = asRecord(entry);
    return {
      domain: asString(rec.domain),
      count: asNumber(rec.count, 0),
      matchedRule: asString(rec.matched_rule),
      listSource: asString(rec.list_source),
      lastSeen: asNumber(rec.last_seen, 0),
    };
  });

  const recentEvents = asArray(root.recent_events).map((entry) => {
    const rec = asRecord(entry);
    return {
      timestampUnix: asNumber(rec.timestamp_unix ?? rec.timestamp ?? rec.ts, 0),
      clientIp: asString(rec.client_ip),
      clientName: asString(rec.client_name),
      domain: asString(rec.domain),
      matchedRule: asString(rec.matched_rule),
      listSource: asString(rec.list_source),
    };
  });

  return {
    period,
    totalBlocked: asNumber(root.total_blocked, 0),
    uniqueClients: asNumber(root.unique_clients, clients.length),
    uniqueDomains: asNumber(root.unique_domains, topDomains.length),
    clients,
    topDomains,
    recentEvents,
  };
}

const HTML_ERROR_RE = /<(?:!doctype|html|head|body)\b/i;

export function extractErrorMessage(err: unknown, fallback: string): string {
  const raw =
    err instanceof Error && err.message.trim()
      ? err.message.trim()
      : typeof err === 'string' && err.trim()
        ? err.trim()
        : '';
  if (!raw) return fallback;
  if (HTML_ERROR_RE.test(raw)) {
    const statusMatch = raw.match(/\bHTTP\s+(\d{3})\b/i);
    return statusMatch
      ? `HTTP ${statusMatch[1]}: non-JSON error response`
      : fallback;
  }
  const compact = raw.replace(/\s+/g, ' ');
  return compact.length > 160 ? `${compact.slice(0, 157)}...` : compact;
}

export function humanizeRouteTag(rawTag: string, explicitDisplayName?: string): string {
  const explicit = (explicitDisplayName || '').trim();
  const raw = (rawTag || '').trim();
  if (explicit && explicit !== raw) return explicit;
  if (!raw) return explicit || '—';
  const balMatch = raw.match(/^bal-(.+?)-(?:bal_(?:prio_)?)?(.+)$/i);
  if (balMatch) return `${balMatch[1]} · ${balMatch[2]}`;
  const secMatch = raw.match(/^(?:sel|desync-sec|tailscale-sec)-(.+)$/i);
  if (secMatch?.[1]) return secMatch[1];
  if (raw === 'direct-out' || raw === 'kernel-conntrack' || raw === 'nf_conntrack') return 'direct';
  return raw;
}

export function formatListSourceLabel(raw: string): string {
  const clean = (raw || '').trim();
  if (!clean) return '—';
  const parts = clean.split('/');
  return parts[parts.length - 1] || clean;
}

export function isLoopbackIp(ip: string): boolean {
  const clean = (ip || '').trim().replace(/^\[|\]$/g, '');
  return (
    !clean ||
    clean === '127.0.0.1' ||
    clean === '::1' ||
    clean === '0.0.0.0' ||
    clean === '::' ||
    clean.startsWith('127.')
  );
}
