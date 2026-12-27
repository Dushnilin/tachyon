import type { JsonRecord, StoreSnapshot, UiPrefs } from '../../api/types';
import { endpoints } from '../../api/endpoints';
import { appStore } from '../../store/appStore';
import { tr } from '../../i18n';
import { asBool, asNumber, asRecord, asString } from '../dashboard/helpers';

export type StudioViewMode = 'cards' | 'pipeline';
export type StudioScopeKey = 'sections' | 'outbounds' | 'conditions' | 'balancers';

export const TRS_BASE_URL =
  'https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon';

export const MAX_AMNEZIA_COUNTRIES = 3;

export function buildTrsUrl(name: string): string {
  const clean = name.trim().replace(/^community:/, '').replace(/\.trs$/i, '');
  return `${TRS_BASE_URL}/${clean}.trs`;
}

export function parseStringList(value: unknown): string[] {
  if (Array.isArray(value)) {
    return Array.from(
      new Set(
        value
          .map((item) => String(item ?? '').trim())
          .filter(Boolean),
      ),
    );
  }
  if (typeof value === 'string') {
    return Array.from(
      new Set(
        value
          .split(/[\r\n,;]+/)
          .map((item) => item.trim())
          .filter(Boolean),
      ),
    );
  }
  return [];
}

export function parseLineList(value: string): string[] {
  return Array.from(
    new Set(
      value
        .split(/\r?\n/)
        .map((s) => s.trim())
        .filter(Boolean),
    ),
  );
}

export function makeId(prefix: string): string {
  const rand = Math.random().toString(36).slice(2, 8);
  return `${prefix}_${Date.now().toString(36)}_${rand}`;
}

export function readStudioViewMode(
  prefs: UiPrefs | undefined,
  scope: StudioScopeKey,
): StudioViewMode {
  const map = asRecord(prefs?.studio_views);
  const raw = asString(map[scope]).toLowerCase();
  if (raw === 'pipeline' || raw === 'cards') return raw;
  try {
    const saved = window.localStorage.getItem(`tachyon_studio_view_${scope}`);
    if (saved === 'pipeline' || saved === 'cards') return saved;
  } catch {
    // ignore storage access issues
  }
  return 'cards';
}

export function persistStudioViewMode(
  scope: StudioScopeKey,
  mode: StudioViewMode,
): void {
  try {
    window.localStorage.setItem(`tachyon_studio_view_${scope}`, mode);
  } catch {
    // ignore storage access issues
  }
  const state = appStore.getState();
  const prevViews = asRecord(state.uiPrefs.studio_views);
  const nextPrefs: UiPrefs = {
    ...state.uiPrefs,
    studio_views: {
      ...prevViews,
      [scope]: mode,
    },
  };
  appStore.setState({ uiPrefs: nextPrefs });
  void endpoints.prefs.save({ studio_views: nextPrefs.studio_views }).catch(() => {
    // preference persistence is best-effort
  });
}

export interface RouteStoreEntities {
  sections: JsonRecord[];
  sources: JsonRecord[];
  conditions: JsonRecord[];
  balancers: JsonRecord[];
  groups: JsonRecord[];
}

export function readStoreEntities(store: StoreSnapshot | null | undefined): RouteStoreEntities {
  const raw = (store ?? {}) as JsonRecord;
  const pickArray = (primary: unknown, fallback?: unknown): JsonRecord[] => {
    const src = Array.isArray(primary)
      ? primary
      : Array.isArray(fallback)
        ? fallback
        : [];
    return src
      .filter((item): item is JsonRecord => Boolean(item) && typeof item === 'object')
      .map((item) => ({ ...item }));
  };
  return {
    sections: pickArray(raw.sections),
    sources: pickArray(raw.outbound_sources, raw.sources),
    conditions: pickArray(raw.conditions),
    balancers: pickArray(raw.balancers),
    groups: pickArray(raw.outbound_groups, raw.groups),
  };
}

export async function refreshStoreSnapshot(): Promise<StoreSnapshot> {
  const next = await endpoints.store.get();
  appStore.setState({ store: next });
  return next;
}

export function entityId(record: JsonRecord): string {
  return asString(record.id) || asString(record['.name']);
}

export function entityLabel(record: JsonRecord, fallback = ''): string {
  return (
    asString(record.label) ||
    asString(record.name) ||
    entityId(record) ||
    fallback
  );
}

export function sectionActionValue(record: JsonRecord): string {
  return (
    asString(record.connection_type) ||
    asString(record.action) ||
    'proxy'
  ).toLowerCase();
}

export function sectionActionBadge(action: string): {
  label: string;
  variant: 'proxy' | 'dpi' | 'bypass' | 'dns' | 'block';
} {
  switch (action) {
    case 'desync':
    case 'zapret':
    case 'zapret2':
    case 'byedpi':
      return { label: action === 'desync' ? 'Desync' : action.toUpperCase(), variant: 'dpi' };
    case 'direct':
    case 'bypass':
      return { label: tr('Напрямую', 'Direct'), variant: 'bypass' };
    case 'block':
      return { label: tr('Блокировка', 'Block'), variant: 'block' };
    case 'dns':
    case 'hosts':
      return { label: action === 'hosts' ? 'Hosts' : 'DNS', variant: 'dns' };
    case 'awg':
      return { label: 'AmneziaWG', variant: 'proxy' };
    case 'warp':
      return { label: 'WARP', variant: 'proxy' };
    case 'fptn':
      return { label: 'FPTN', variant: 'proxy' };
    case 'tailscale':
      return { label: 'Tailscale', variant: 'proxy' };
    default:
      return { label: tr('Прокси', 'Proxy'), variant: 'proxy' };
  }
}

export function normalizeSourceType(raw: unknown): string {
  const st = asString(raw, 'subscription').toLowerCase();
  if (st === 'custom_json' || st === 'json') return 'outbound_json';
  if (st === 'links') return 'proxy_links';
  return st || 'subscription';
}

export interface SourceTypeChoice {
  value: string;
  label: string;
  group: 'popular' | 'tunnel' | 'direct' | 'other';
}

export function getSourceTypeChoices(): SourceTypeChoice[] {
  return [
    { value: 'subscription', label: tr('Подписка (URL)', 'Subscription URL'), group: 'popular' },
    {
      value: 'proxy_links',
      label: tr('Ссылки прокси (vless://, hysteria2://, ss://)', 'Proxy Links (vless://, hysteria2://, ss://)'),
      group: 'popular',
    },
    {
      value: 'amnezia_premium',
      label: tr('Amnezia Premium (ключ vpn://)', 'Amnezia Premium (vpn:// key)'),
      group: 'popular',
    },
    {
      value: 'amnezia_config',
      label: tr('Amnezia / AmneziaWG (.conf / vpn://)', 'Amnezia / AmneziaWG (.conf / vpn://)'),
      group: 'popular',
    },
    { value: 'awg', label: 'AmneziaWG / WireGuard', group: 'tunnel' },
    { value: 'wireguard', label: 'WireGuard', group: 'tunnel' },
    { value: 'warp', label: 'Cloudflare WARP', group: 'tunnel' },
    /* @tachyon-full-only:start */
    { value: 'warp_auto', label: 'Cloudflare WARP Auto', group: 'tunnel' },
    /* @tachyon-full-only:end */
    { value: 'fptn', label: tr('FPTN VPN (токен fptn://)', 'FPTN VPN (fptn:// token)'), group: 'tunnel' },
    { value: 'vless', label: 'VLESS', group: 'direct' },
    { value: 'trojan', label: 'Trojan', group: 'direct' },
    { value: 'vmess', label: 'VMess', group: 'direct' },
    { value: 'shadowsocks', label: 'Shadowsocks', group: 'direct' },
    { value: 'hysteria2', label: 'Hysteria2', group: 'direct' },
    { value: 'tuic', label: 'TUIC', group: 'direct' },
    { value: 'anytls', label: 'AnyTLS', group: 'direct' },
    { value: 'naive', label: 'NaiveProxy (HTTPS / QUIC)', group: 'direct' },
    { value: 'mieru', label: 'Mieru', group: 'direct' },
    { value: 'snell', label: 'Snell', group: 'direct' },
    { value: 'masque', label: 'MASQUE (HTTP/3 QUIC)', group: 'tunnel' },
    { value: 'openvpn', label: 'OpenVPN (.ovpn)', group: 'tunnel' },
    { value: 'openconnect', label: 'OpenConnect (ocserv)', group: 'tunnel' },
    { value: 'shadowtls', label: 'ShadowTLS v3', group: 'direct' },
    { value: 'trusttunnel', label: 'TrustTunnel', group: 'tunnel' },
    { value: 'tewfai', label: 'TewFai', group: 'tunnel' },
    { value: 'csqtt', label: 'CSQTT / WDTT v3', group: 'tunnel' },
    { value: 'wdtt', label: 'WDTT (native)', group: 'tunnel' },
    { value: 'tailscale', label: 'Tailscale Mesh VPN', group: 'tunnel' },
    { value: 'tor', label: tr('Tor (SOCKS5)', 'Tor Network (SOCKS5)'), group: 'other' },
    { value: 'mtproto', label: 'Telegram WS Proxy / MTProto', group: 'other' },
    {
      value: 'desync',
      label: tr('Desync (фрагментация TCP/UDP)', 'Desync (TCP/UDP Fragmentation)'),
      group: 'other',
    },
    {
      value: 'interface',
      label: tr('Сетевой интерфейс (TUN/WG)', 'Network Interface (TUN/WG)'),
      group: 'other',
    },
    {
      value: 'outbound_json',
      label: tr('Tachyon Core Outbound JSON', 'Tachyon Core Outbound JSON'),
      group: 'other',
    },
  ];
}

export function sourceTypeLabel(raw: unknown): string {
  const normalized = normalizeSourceType(raw);
  const found = getSourceTypeChoices().find((item) => item.value === normalized);
  return found ? found.label : normalized.toUpperCase();
}

export function sectionSourceSummary(source: JsonRecord): string {
  const st = normalizeSourceType(source.source_type);
  if (st === 'subscription') {
    const urls = parseStringList(source.subscription_urls);
    const cached = Array.isArray(source.cached_nodes) ? source.cached_nodes.length : 0;
    return urls.length > 0
      ? `${urls[0]}${urls.length > 1 ? ` +${urls.length - 1}` : ''} (${cached})`
      : `${cached} ${tr('узлов', 'nodes')}`;
  }
  if (st === 'proxy_links') {
    const links = parseStringList(source.proxy_links);
    return `${links.length} ${tr('ссылок', 'links')}`;
  }
  if (st === 'amnezia_premium') {
    const countries = parseStringList(source.amnezia_premium_countries);
    const proto = asString(source.amnezia_premium_protocol, 'auto').toUpperCase();
    return `${proto} · ${countries.length ? countries.join(', ') : tr('1 страна по умолч.', '1 default country')}`;
  }
  const host = asString(source.server) || asString(source.wg_endpoint) || asString(source.interface_name);
  const port = asNumber(source.server_port, 0);
  if (host) return port > 0 ? `${host}:${port}` : host;
  const cached = Array.isArray(source.cached_nodes) ? source.cached_nodes.length : 0;
  return cached > 0 ? `${cached} ${tr('узлов', 'nodes')}` : sourceTypeLabel(st);
}

export interface AmneziaLocation {
  country_code: string;
  country_name: string;
  protocols: string[];
}

export interface AmneziaMeta {
  description?: string;
  api_endpoint?: string;
  service_type?: string;
  subscription_status?: string;
  end_date?: string;
  expire_unix?: number;
  active_device_count?: number;
  max_device_count?: number;
  locations: AmneziaLocation[];
  active_countries: string[];
  last_error?: string;
  last_sync_unix?: number;
  rate_limited_until_unix?: number;
}

export function parseAmneziaLocations(raw: unknown): AmneziaLocation[] {
  if (!Array.isArray(raw)) return [];
  const out: AmneziaLocation[] = [];
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue;
    const rec = item as JsonRecord;
    const code = asString(rec.country_code || rec.code).toUpperCase();
    if (!code) continue;
    out.push({
      country_code: code,
      country_name: asString(rec.country_name || rec.name, code),
      protocols: parseStringList(rec.protocols),
    });
  }
  return out;
}

export function parseAmneziaMeta(raw: unknown): AmneziaMeta | null {
  if (!raw || typeof raw !== 'object') return null;
  const rec = raw as JsonRecord;
  return {
    description: asString(rec.description) || undefined,
    api_endpoint: asString(rec.api_endpoint) || undefined,
    service_type: asString(rec.service_type) || undefined,
    subscription_status: asString(rec.subscription_status) || undefined,
    end_date: asString(rec.end_date) || undefined,
    expire_unix: asNumber(rec.expire_unix, 0) || undefined,
    active_device_count:
      typeof rec.active_device_count === 'number' ? rec.active_device_count : undefined,
    max_device_count:
      typeof rec.max_device_count === 'number' ? rec.max_device_count : undefined,
    locations: parseAmneziaLocations(rec.locations),
    active_countries: parseStringList(rec.active_countries).map((c) => c.toUpperCase()),
    last_error: asString(rec.last_error) || undefined,
    last_sync_unix: asNumber(rec.last_sync_unix, 0) || undefined,
    rate_limited_until_unix: asNumber(rec.rate_limited_until_unix, 0) || undefined,
  };
}

export function getDesyncPresets() {
  return [
    {
      value: 'auto',
      label: tr(
        'Adaptive 2.0 (автообучение: ClientHello + RAW + cache.db)',
        'Adaptive 2.0 (auto-learning: ClientHello + RAW + cache.db)',
      ),
    },
    { value: 'fake_split', label: 'Fake + Split (RAW Fake + MidSLD Split)' },
    { value: 'fake_disorder', label: 'Fake + Disorder (RAW Fake + Out-of-order MidSLD)' },
    { value: 'multi_disorder', label: 'Multi-Disorder (TLSRec + Fake + 3-way)' },
    { value: 'multi_split', label: 'Multi-Split (3-way TLS Record + SNI + MidSLD)' },
    { value: 'tlsrec', label: 'TLS Record Fragmentation (tlsrec, midsld)' },
    { value: 'disorder', label: 'Disorder (Out-of-order TCP Split)' },
    { value: 'split', label: 'TCP Split Only (midsld)' },
    { value: 'fake', label: 'Fake Packet Injection Only (RAW/TTL)' },
    { value: 'oob', label: 'TCP Urgent OOB Desync (midsld)' },
    { value: 'custom', label: tr('Свои параметры', 'Custom parameters') },
  ];
}

export function getDesyncModes() {
  return [
    { value: 'fake_split', label: 'fake_split' },
    { value: 'fake_disorder', label: 'fake_disorder' },
    { value: 'fakedsplit', label: 'fakedsplit (Deep SeqOvl)' },
    { value: 'fakeddisorder', label: 'fakeddisorder (Deep SeqOvl)' },
    { value: 'firstbyte', label: 'firstbyte (1B PSH=0)' },
    { value: 'multi_disorder', label: 'multi_disorder' },
    { value: 'multi_split', label: 'multi_split' },
    { value: 'tlsrec', label: 'tlsrec' },
    { value: 'disorder', label: 'disorder' },
    { value: 'split', label: 'split' },
    { value: 'fake', label: 'fake' },
    { value: 'oob', label: 'oob' },
    { value: 'disoob', label: 'disoob' },
  ];
}

export function getDesyncFoolingOptions() {
  return [
    { value: '', label: tr('По умолчанию (TCP MD5 / авто)', 'Default (TCP MD5 / Auto)') },
    { value: 'md5', label: 'TCP MD5 (Option 19)' },
    { value: 'md5_badack', label: 'TCP MD5 + BadAck + TS-Up' },
    { value: 'badack', label: 'BadAck + TS-Up' },
    { value: 'datanoack', label: 'datanoack (No ACK + MD5)' },
    { value: 'autottl', label: 'Auto-TTL (RTT hops)' },
    { value: 'timestamp', label: 'TCP Timestamp PAWS' },
    { value: 'badseq', label: 'badseq' },
    { value: 'badsum', label: 'badsum' },
    { value: 'badseq_badack_badsum', label: 'badseq + badack + badsum' },
    { value: 'pastseq', label: 'pastseq' },
    { value: 'randseq', label: 'randseq' },
    { value: 'tcbteardown', label: 'tcbteardown (RST + FIN|ACK)' },
    { value: 'ip6routing', label: 'ip6routing (IPv6)' },
    { value: 'ip6destopt', label: 'ip6destopt (IPv6)' },
    { value: 'finrst', label: 'finrst' },
    { value: 'hopbyhop', label: 'hopbyhop2 (IPv6)' },
  ];
}

export const FAKE_SNI_SUGGESTIONS = [
  'ya.ru',
  'vk.com',
  'max.ru',
  'gosuslugi.ru',
  'sberbank.ru',
  'tbank.ru',
  'ozon.ru',
  'wildberries.ru',
  'rutube.ru',
  'dzen.ru',
  'avito.ru',
  'rzd.ru',
  'pochta.ru',
  '2gis.ru',
  'mail.ru',
  'fonts.google.com',
  'www.google.com',
  'padencap',
  'rndsni',
];

export function getBalancerModes() {
  return [
    { value: 'least_test', label: tr('Fastest (минимальный RTT)', 'Fastest (Lowest RTT)') },
    {
      value: 'stability',
      label: tr('Stability (EWMA + jitter + потери)', 'Stability (EWMA + Jitter + Loss)'),
    },
    { value: 'sticky', label: tr('Sticky Flow (HRW по клиенту / домену)', 'Sticky Flow (HRW)') },
    { value: 'least_load', label: tr('Least Load (соединения × RTT)', 'Least Load (Conns × RTT)') },
    { value: 'weighted', label: tr('Weighted (WRR 1/RTT²)', 'Weighted (WRR 1/RTT²)') },
    { value: 'passive', label: tr('Passive Circuit Breaker (карантин)', 'Passive Circuit Breaker') },
    { value: 'hedged', label: tr('Hedged (параллельный резерв)', 'Hedged (Parallel Backup)') },
    { value: 'throughput', label: tr('Throughput (активная полоса)', 'Throughput (Bandwidth Decay)') },
    { value: 'quota', label: tr('Quota (квота трафика)', 'Quota (Traffic Quota)') },
    { value: 'round_robin', label: 'Round-Robin' },
    { value: 'failover', label: tr('Failover (удерживать до сбоя)', 'Failover (Pin Until Failure)') },
    { value: 'priority', label: tr('Priority (уровни приоритета)', 'Priority (Ordered Tiers)') },
  ];
}

export const COMMON_COUNTRY_CHOICES = [
  { value: 'NL', label: 'NL — Netherlands' },
  { value: 'DE', label: 'DE — Germany' },
  { value: 'FI', label: 'FI — Finland' },
  { value: 'FR', label: 'FR — France' },
  { value: 'GB', label: 'GB — United Kingdom' },
  { value: 'US', label: 'US — United States' },
  { value: 'SE', label: 'SE — Sweden' },
  { value: 'PL', label: 'PL — Poland' },
  { value: 'EE', label: 'EE — Estonia' },
  { value: 'LV', label: 'LV — Latvia' },
  { value: 'LT', label: 'LT — Lithuania' },
  { value: 'CH', label: 'CH — Switzerland' },
  { value: 'AT', label: 'AT — Austria' },
  { value: 'CZ', label: 'CZ — Czechia' },
  { value: 'TR', label: 'TR — Turkey' },
  { value: 'KZ', label: 'KZ — Kazakhstan' },
  { value: 'SG', label: 'SG — Singapore' },
  { value: 'JP', label: 'JP — Japan' },
  { value: 'HK', label: 'HK — Hong Kong' },
  { value: 'RU', label: 'RU — Russia' },
  { value: 'UA', label: 'UA — Ukraine' },
  { value: 'BY', label: 'BY — Belarus' },
];

export const PROTOCOL_FILTER_CHOICES = [
  'vless',
  'hysteria2',
  'tuic',
  'trojan',
  'vmess',
  'shadowsocks',
  'anytls',
  'naive',
  'amneziawg',
  'wireguard',
  'openvpn',
  'fptn',
  'mieru',
  'trusttunnel',
  'masque',
  'openconnect',
  'shadowtls',
  'snell',
  'warp',
  'tewfai',
  'csqtt',
  'tailscale',
  'tor',
  'desync',
  'socks',
  'http',
  'direct',
].map((p) => ({ value: p, label: p }));

export const TRANSPORT_FILTER_CHOICES = [
  'tcp',
  'ws',
  'grpc',
  'http',
  'httpupgrade',
  'quic',
  'kcp',
  'xhttp',
].map((t) => ({ value: t, label: t }));

export const SECURITY_FILTER_CHOICES = [
  { value: 'none', label: 'none' },
  { value: 'tls', label: 'tls' },
  { value: 'reality', label: 'reality' },
];

export const PORT_FILTER_CHOICES = ['443', '80', '8443', '2053', '2083', '2087', '2096', '8080'].map(
  (p) => ({ value: p, label: p }),
);

export function formatUnixTime(unix: number): string {
  if (!Number.isFinite(unix) || unix <= 0) return '—';
  const date = new Date(unix * 1000);
  if (Number.isNaN(date.getTime())) return '—';
  return date.toLocaleString();
}

export function isEnabled(record: JsonRecord, defaultValue = true): boolean {
  if (record.enabled === undefined) return defaultValue;
  return asBool(record.enabled, defaultValue);
}
