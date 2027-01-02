import { useEffect, useState } from 'preact/hooks';
import type { JsonRecord, StoreSnapshot, UiPrefs } from '../../api/types';
import { endpoints } from '../../api/endpoints';
import { appStore } from '../../store/appStore';
import { tr } from '../../i18n';
import { COUNTRY_NAME_BY_CODE, asBool, asNumber, asRecord, asString, countryCodeToFlag } from '../dashboard/helpers';

export type StudioViewMode = 'cards' | 'pipeline';
export type StudioScopeKey = 'sections' | 'outbounds' | 'conditions' | 'balancers' | 'servers';

export const TRS_BASE_URL =
  'https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon';

export const LISTS_BASE_URL =
  'https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release';

export const READY_NETWORK_INTERFACE_PRESETS: Record<string, string> = {
  wg0: 'wg0 (WireGuard)',
  awg0: 'awg0 (AmneziaWG)',
  tun0: 'tun0 (OpenVPN / TUN)',
  tailscale0: 'tailscale0 (Tailscale)',
  ovpn0: 'ovpn0 (OpenVPN)',
  wan: 'wan (WAN)',
  'pppoe-wan': 'pppoe-wan (PPPoE WAN)',
  eth0: 'eth0 (Ethernet 0)',
  eth1: 'eth1 (Ethernet 1)',
  'br-lan': 'br-lan (LAN Bridge)',
};

export const getBuiltInTrsPresets = (): Record<string, string> => ({
  [`${TRS_BASE_URL}/ru_blocked.trs`]: tr(
    'Tachyon Lists: Сводный реестр ограничений РФ (.trs) — [В Прокси / VPN или Desync]',
    'Tachyon Lists: RU Restricted Registry (.trs) — [Proxy / VPN or Desync]',
  ),
  [`${TRS_BASE_URL}/ru_blocked_all.trs`]: tr(
    'Tachyon Lists: Реестр ограничений РФ полный (.trs) — [В Прокси / VPN или Desync]',
    'Tachyon Lists: RU Restricted Registry Full (.trs) — [Proxy / VPN or Desync]',
  ),
  [`${TRS_BASE_URL}/antifilter.trs`]: tr(
    'Tachyon Lists: Antifilter Community (.trs) — [В Прокси / VPN или Desync]',
    'Tachyon Lists: Antifilter Community (.trs) — [Proxy / VPN or Desync]',
  ),
  [`${TRS_BASE_URL}/refilter.trs`]: tr(
    'Tachyon Lists: Re:filter (.trs) — [В Прокси / VPN]',
    'Tachyon Lists: Re:filter (.trs) — [Proxy / VPN]',
  ),
  [`${TRS_BASE_URL}/geoblock.trs`]: tr(
    'Tachyon Lists: Геоограничения зарубежных сервисов (.trs) — [Только в Прокси / VPN]',
    'Tachyon Lists: Geo-restricted Services (.trs) — [Proxy / VPN Only]',
  ),
  [`${TRS_BASE_URL}/ai_all.trs`]: tr(
    'Tachyon Lists: Зарубежные ИИ и нейросети (.trs) — [Только в Прокси / VPN]',
    'Tachyon Lists: Foreign AI Services (.trs) — [Proxy / VPN Only]',
  ),
  [`${TRS_BASE_URL}/ru_whitelist.trs`]: tr(
    'Tachyon Lists: Белый список РФ (.trs) — [Напрямую (Direct)]',
    'Tachyon Lists: RU Allowlist (.trs) — [Direct]',
  ),
  [`${TRS_BASE_URL}/ru_domains.trs`]: tr(
    'Tachyon Lists: Домены Рунета и СНГ (.trs) — [Напрямую (Direct)]',
    'Tachyon Lists: Runet & CIS Domains (.trs) — [Direct]',
  ),
  [`${TRS_BASE_URL}/ru_only_inside.trs`]: tr(
    'Tachyon Lists: Сервисы строго внутри РФ (.trs) — [Строго Напрямую (Direct)]',
    'Tachyon Lists: Strictly Domestic RU Services (.trs) — [Strictly Direct]',
  ),
  [`${TRS_BASE_URL}/push.trs`]: tr(
    'Tachyon Lists: Push-уведомления APNs/FCM (.trs) — [Напрямую (Direct)]',
    'Tachyon Lists: Push Notifications APNs/FCM (.trs) — [Direct]',
  ),
  [`${TRS_BASE_URL}/ads_hagezi_pro.trs`]: tr(
    'Tachyon Lists: Реклама и трекеры Hagezi Pro (.trs) — [Блокировать (Block)]',
    'Tachyon Lists: Hagezi Pro Ads & Trackers (.trs) — [Block]',
  ),
  [`${TRS_BASE_URL}/win_spy.trs`]: tr(
    'Tachyon Lists: Телеметрия Windows (.trs) — [Блокировать (Block)]',
    'Tachyon Lists: Windows Telemetry (.trs) — [Block]',
  ),
  [`${TRS_BASE_URL}/geoip_ru.trs`]: tr(
    'Tachyon Lists: GeoIP России (.trs) — [Напрямую (Direct)]',
    'Tachyon Lists: Russia GeoIP (.trs) — [Direct]',
  ),
});

export const BUILT_IN_TRS_PRESETS: Record<string, string> = getBuiltInTrsPresets();

export const getBuiltInLstPresets = (): Record<string, string> => ({
  [`${LISTS_BASE_URL}/domains/ru_blocked.lst`]: tr(
    'Tachyon Lists: Реестр ограничений РФ — домены (.lst) — [В Прокси / VPN или Desync]',
    'Tachyon Lists: RU Restricted — Domains (.lst) — [Proxy / VPN or Desync]',
  ),
  [`${LISTS_BASE_URL}/domains/ru_blocked_all.lst`]: tr(
    'Tachyon Lists: Реестр ограничений РФ полный — домены (.lst) — [В Прокси / VPN или Desync]',
    'Tachyon Lists: RU Restricted Full — Domains (.lst) — [Proxy / VPN or Desync]',
  ),
  [`${LISTS_BASE_URL}/domains/antifilter.lst`]: tr(
    'Tachyon Lists: Antifilter Community — домены (.lst) — [В Прокси / VPN или Desync]',
    'Tachyon Lists: Antifilter Community — Domains (.lst) — [Proxy / VPN or Desync]',
  ),
  [`${LISTS_BASE_URL}/domains/refilter.lst`]: tr(
    'Tachyon Lists: Re:filter — домены (.lst) — [В Прокси / VPN]',
    'Tachyon Lists: Re:filter — Domains (.lst) — [Proxy / VPN]',
  ),
  [`${LISTS_BASE_URL}/domains/ru_whitelist.lst`]: tr(
    'Tachyon Lists: Белый список РФ — домены (.lst) — [Напрямую (Direct)]',
    'Tachyon Lists: RU Allowlist — Domains (.lst) — [Direct]',
  ),
  [`${LISTS_BASE_URL}/domains/ru_domains.lst`]: tr(
    'Tachyon Lists: Домены Рунета и СНГ — домены (.lst) — [Напрямую (Direct)]',
    'Tachyon Lists: Runet & CIS — Domains (.lst) — [Direct]',
  ),
  [`${LISTS_BASE_URL}/subnets/ru_blocked.lst`]: tr(
    'Tachyon Lists: Реестр ограничений РФ — подсети CIDR (.lst) — [В Прокси / VPN]',
    'Tachyon Lists: RU Restricted — CIDR Subnets (.lst) — [Proxy / VPN]',
  ),
  [`${LISTS_BASE_URL}/subnets/antifilter.lst`]: tr(
    'Tachyon Lists: Antifilter Community — подсети CIDR (.lst) — [В Прокси / VPN]',
    'Tachyon Lists: Antifilter Community — CIDR Subnets (.lst) — [Proxy / VPN]',
  ),
  [`${LISTS_BASE_URL}/subnets/refilter.lst`]: tr(
    'Tachyon Lists: Re:filter — подсети CIDR (.lst) — [В Прокси / VPN]',
    'Tachyon Lists: Re:filter — CIDR Subnets (.lst) — [Proxy / VPN]',
  ),
  [`${LISTS_BASE_URL}/subnets/ru_whitelist.lst`]: tr(
    'Tachyon Lists: Белый список РФ — подсети CIDR (.lst) — [Напрямую (Direct)]',
    'Tachyon Lists: RU Allowlist — CIDR Subnets (.lst) — [Direct]',
  ),
  [`${LISTS_BASE_URL}/subnets/ru_domains.lst`]: tr(
    'Tachyon Lists: Рунет и РФ — подсети CIDR (.lst) — [Напрямую (Direct)]',
    'Tachyon Lists: Runet & RU — CIDR Subnets (.lst) — [Direct]',
  ),
});

export const BUILT_IN_LST_PRESETS: Record<string, string> = getBuiltInLstPresets();

export const MAX_AMNEZIA_COUNTRIES = 3;

export function buildTrsUrl(name: string): string {
  const clean = name.trim().replace(/^community:/, '').replace(/\.trs$/i, '');
  return `${TRS_BASE_URL}/${clean}.trs`;
}

function isCommentLine(line: string): boolean {
  return line.startsWith('#') || line.startsWith('//');
}

export function parseStringList(value: unknown): string[] {
  if (Array.isArray(value)) {
    const seen = new Set<string>();
    const out: string[] = [];
    for (const item of value) {
      const s = String(item ?? '').trim();
      if (!s) continue;
      if (isCommentLine(s)) {
        out.push(s);
      } else if (!seen.has(s)) {
        seen.add(s);
        out.push(s);
      }
    }
    return out;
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
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of value.split(/\r?\n/)) {
    const s = raw.trim();
    if (!s) continue;
    if (isCommentLine(s)) {
      out.push(s);
    } else if (!seen.has(s)) {
      seen.add(s);
      out.push(s);
    }
  }
  return out;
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
  return scope === 'sections' ? 'pipeline' : 'cards';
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

export const mapPairs = (s: string) =>
  s.split(';').map((e) => {
    const i = e.indexOf(':');
    return i < 0 ? { value: e, label: e } : { value: e.slice(0, i), label: e.slice(i + 1) };
  });

const groupChoices = (group: SourceTypeChoice['group'], s: string): SourceTypeChoice[] =>
  mapPairs(s).map((p) => ({ ...p, group }));

export function getSourceTypeChoices(): SourceTypeChoice[] {
  return [
    { value: 'subscription', label: tr('Подписка (URL)', 'Subscription URL'), group: 'popular' },
    { value: 'proxy_links', label: tr('Ссылки прокси (vless://, hysteria2://, ss://)', 'Proxy Links (vless://, hysteria2://, ss://)'), group: 'popular' },
    { value: 'amnezia_premium', label: tr('Amnezia Premium (ключ vpn://)', 'Amnezia Premium (vpn:// key)'), group: 'popular' },
    { value: 'amnezia_config', label: tr('Amnezia / AmneziaWG (.conf / vpn://)', 'Amnezia / AmneziaWG (.conf / vpn://)'), group: 'popular' },
    ...groupChoices('tunnel', 'awg:AmneziaWG / WireGuard;wireguard:WireGuard;warp:Cloudflare WARP'),
    /* @tachyon-full-only:start */
    { value: 'warp_auto', label: 'Cloudflare WARP Auto', group: 'tunnel' },
    /* @tachyon-full-only:end */
    { value: 'fptn', label: tr('FPTN VPN (токен fptn://)', 'FPTN VPN (fptn:// token)'), group: 'tunnel' },
    ...groupChoices('direct', 'vless:VLESS;trojan:Trojan;vmess:VMess;shadowsocks:Shadowsocks;hysteria2:Hysteria2;tuic:TUIC;anytls:AnyTLS;naive:NaiveProxy (HTTPS / QUIC);mieru:Mieru;snell:Snell'),
    ...groupChoices('tunnel', 'masque:MASQUE (HTTP/3 QUIC);openvpn:OpenVPN (.ovpn);openconnect:OpenConnect (ocserv)'),
    { value: 'shadowtls', label: 'ShadowTLS v3', group: 'direct' },
    ...groupChoices('tunnel', 'trusttunnel:TrustTunnel;tewfai:TewFai;csqtt:CSQTT / WDTT v3;wdtt:WDTT (native);tailscale:Tailscale Mesh VPN'),
    { value: 'tor', label: tr('Tor (SOCKS5)', 'Tor Network (SOCKS5)'), group: 'other' },
    { value: 'mtproto', label: 'Telegram WS Proxy / MTProto', group: 'other' },
    { value: 'desync', label: tr('Desync (фрагментация TCP/UDP)', 'Desync (TCP/UDP Fragmentation)'), group: 'other' },
    { value: 'interface', label: tr('Сетевой интерфейс (TUN/WG)', 'Network Interface (TUN/WG)'), group: 'other' },
    { value: 'outbound_json', label: tr('Tachyon Core Outbound JSON', 'Tachyon Core Outbound JSON'), group: 'other' },
  ];
}

export function sourceTypeLabel(raw: unknown): string {
  const normalized = normalizeSourceType(raw);
  const found = getSourceTypeChoices().find((item) => item.value === normalized);
  return found ? found.label : normalized.toUpperCase();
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
    ...mapPairs(
      'fake_split:Fake + Split (RAW Fake + MidSLD Split);fake_disorder:Fake + Disorder (RAW Fake + Out-of-order MidSLD);multi_disorder:Multi-Disorder (TLSRec + Fake + 3-way);multi_split:Multi-Split (3-way TLS Record + SNI + MidSLD);tlsrec:TLS Record Fragmentation (tlsrec, midsld);disorder:Disorder (Out-of-order TCP Split);split:TCP Split Only (midsld);fake:Fake Packet Injection Only (RAW/TTL);oob:TCP Urgent OOB Desync (midsld);gt1:GT1 — UDP Gaming (1 fake, 1-2);gt2:GT2 — UDP Gaming (5 fakes, 1-2);gt3:GT3 — UDP Gaming (5 fakes, 1-3);gt4:GT4 — UDP Gaming (10 fakes, 1-4)',
    ),
    { value: 'custom', label: tr('Свои параметры', 'Custom parameters') },
  ];
}

export function getDesyncModes() {
  return mapPairs(
    'fake_split;fake_disorder;fakedsplit:fakedsplit (Deep SeqOvl);fakeddisorder:fakeddisorder (Deep SeqOvl);firstbyte:firstbyte (1B PSH=0);multi_disorder;multi_split;tlsrec;disorder;split;fake;oob;disoob;none:none (UDP only)',
  );
}

export function getDesyncFoolingOptions() {
  return [
    { value: '', label: tr('По умолчанию (TCP MD5 / авто)', 'Default (TCP MD5 / Auto)') },
    ...mapPairs(
      'md5:TCP MD5 (Option 19);md5_badack:TCP MD5 + BadAck + TS-Up;badack:BadAck + TS-Up;datanoack:datanoack (No ACK + MD5);autottl:Auto-TTL (RTT hops);timestamp:TCP Timestamp PAWS;badseq;badsum;badseq_badack_badsum:badseq + badack + badsum;pastseq;randseq;tcbteardown:tcbteardown (RST + FIN|ACK);ip6routing:ip6routing (IPv6);ip6destopt:ip6destopt (IPv6);finrst;hopbyhop:hopbyhop2 (IPv6)',
    ),
  ];
}

export const FAKE_SNI_SUGGESTIONS = 'ya.ru vk.com max.ru gosuslugi.ru sberbank.ru tbank.ru ozon.ru wildberries.ru rutube.ru dzen.ru avito.ru rzd.ru pochta.ru 2gis.ru mail.ru fonts.google.com www.google.com padencap rndsni'.split(' ');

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

export const COMMON_COUNTRY_CHOICES = Object.entries(COUNTRY_NAME_BY_CODE)
  .filter(([c]) => c !== 'UK')
  .map(([value, [, en]]) => ({ value, label: `${countryCodeToFlag(value)} ${value} - ${en}` }));

export const GEOIP_COUNTRY_CHOICES = Object.entries(COUNTRY_NAME_BY_CODE)
  .filter(([c]) => c !== 'UK')
  .map(([value, [, en]]) => ({
    value: value.toLowerCase(),
    label: `${countryCodeToFlag(value)} ${en} (${value.toLowerCase()})`,
  }));

export function getTrafficProtocolChoices() {
  return mapPairs('bittorrent:BitTorrent / P2P;quic:QUIC (HTTP/3);stun:STUN;dns:DNS;http:HTTP;tls:TLS / HTTPS;ssh:SSH;rdp:RDP;tcp:TCP;udp:UDP;icmp:ICMP');
}

export function getGeoipModeOptions() {
  return [
    { value: 'include', label: tr('Включить выбранные страны', 'Include selected countries') },
    { value: 'exclude', label: tr('Исключить выбранные страны', 'Exclude selected countries') },
    { value: 'exclude_direct', label: tr('Исключить выбранные страны (напрямую)', 'Exclude selected countries (direct)') },
    { value: 'include_all', label: tr('Включить выбранные страны и весь остальной трафик', 'Include selected countries and all other traffic') },
  ];
}

export function getInboundServerChoices(store: StoreSnapshot | null | undefined) {
  const raw = Array.isArray(store?.servers) ? store.servers : [];
  return raw
    .filter((s): s is JsonRecord => Boolean(s) && typeof s === 'object')
    .map((s) => {
      const id = entityId(s);
      if (!id) return null;
      const lbl = asString(s.name || s.label, id);
      const proto = asString(s.protocol, 'vless').toUpperCase();
      const port = asString(s.listen_port || s.port);
      return { value: id, label: `${lbl} (${proto}${port ? ` :${port}` : ''}) [${id}]` };
    })
    .filter((x): x is { value: string; label: string } => Boolean(x));
}

export function getLanDeviceChoices(store: StoreSnapshot | null | undefined): Record<string, string> {
  const out: Record<string, string> = {};
  const reg = asRecord((store as JsonRecord | null | undefined)?.device_registry);
  for (const [ip, meta] of Object.entries(reg)) {
    const m = asRecord(meta);
    const name = asString(m.name || m.hostname);
    if (ip) out[ip] = name ? `${name} (${ip})` : ip;
  }
  const devs = Array.isArray(store?.devices) ? store.devices : [];
  for (const d of devs) {
    if (!d || typeof d !== 'object') continue;
    const rec = d as JsonRecord;
    const ip = asString(rec.ip || rec.ip_address);
    if (!ip || out[ip]) continue;
    const name = asString(rec.name || rec.hostname);
    out[ip] = name ? `${name} (${ip})` : ip;
  }
  return out;
}

export function getClashModeChoices(profiles?: Array<{ id: string; name?: string }>) {
  const base = ['rule', 'global', 'direct'].map((v) => ({ value: v, label: v }));
  const seen = new Set(['rule', 'global', 'direct']);
  for (const p of profiles ?? []) {
    if (!p.id || seen.has(p.id)) continue;
    seen.add(p.id);
    base.push({ value: p.id, label: p.name ? `${p.name} (${p.id})` : p.id });
  }
  return base;
}

export function isKeeneticHidden(): boolean {
  const s = appStore.getState();
  const plat = s.bootstrap?.platform ?? s.meta?.platform;
  return Boolean(plat && !plat.is_keenetic);
}

export const PROTOCOL_FILTER_CHOICES = 'vless hysteria2 tuic trojan vmess shadowsocks anytls naive amneziawg wireguard openvpn fptn mieru trusttunnel masque openconnect shadowtls snell warp tewfai csqtt tailscale tor desync socks http direct'
  .split(' ')
  .map((p) => ({ value: p, label: p }));

export const TRANSPORT_FILTER_CHOICES = 'tcp ws grpc http httpupgrade quic kcp xhttp'
  .split(' ')
  .map((t) => ({ value: t, label: t }));

export const SECURITY_FILTER_CHOICES = 'none tls reality'.split(' ').map((s) => ({ value: s, label: s }));

export const PORT_FILTER_CHOICES = '443 80 8443 2053 2083 2087 2096 8080'
  .split(' ')
  .map((p) => ({ value: p, label: p }));

export const HEALTH_URL_PRESETS = [
  'https://www.gstatic.com/generate_204',
  'https://cp.cloudflare.com/generate_204',
  'https://www.google.com/generate_204',
  'https://connectivitycheck.gstatic.com/generate_204',
  'https://detectportal.firefox.com/success.txt',
  'https://1.1.1.1/cdn-cgi/trace',
];

export const HEALTH_URL_MAP: Record<string, string> = Object.fromEntries(
  HEALTH_URL_PRESETS.map((u) => [u, u.replace('https://', '')]),
);

export const DSCP_CHOICES: Record<string, string> = {
  '46': '46 — EF (Voice / Gaming)',
  '34': '34 — AF41 (Video)',
  '26': '26 — AF31 (Streaming)',
  '18': '18 — AF21 (Low-latency)',
  '10': '10 — AF11 (Bulk)',
  '8': '8 — CS1 (Background)',
  '0': '0 — Best Effort',
};

export const PORT_PRESET_MAP: Record<string, string> = {
  '443': '443 (HTTPS / QUIC)',
  '80': '80 (HTTP)',
  '53': '53 (DNS)',
  '8443': '8443 (Alt HTTPS)',
  '3478': '3478 (STUN / TURN)',
  '27015-27050': '27015-27050 (Steam / CS2)',
  '50000-50100': '50000-50100 (Discord Voice)',
};

export const WARP_AUTO_SERVICE_CHOICES = mapPairs(
  'youtube:YouTube;discord:Discord;telegram:Telegram;instagram:Instagram;twitter:X / Twitter;openai:ChatGPT / OpenAI;spotify:Spotify;twitch:Twitch;rutracker:RuTracker;netflix:Netflix;cloudflare:Cloudflare;github:GitHub',
);

export const TEWFAI_TRANSPORT_CHOICES = mapPairs('tcp;quic;h3_datagram;h3_stream;h2;ws;raw_tls');

export const TLS_ALPN_CHOICES = mapPairs('h3;h2;http/1.1');

export const getUtlsFingerprintOptions = () => [
  { value: '', label: tr('По умолчанию', 'Default') },
  ...mapPairs('chrome:Chrome;firefox:Firefox;safari:Safari;ios:iOS;edge:Edge;android:Android;random:Random;randomized:Randomized'),
];

let cachedIfaceList: Array<{ name: string; label: string }> | null = null;

export function useNetworkInterfaces() {
  const [ifaces, setIfaces] = useState<Array<{ name: string; label: string }>>(
    () => cachedIfaceList ?? [],
  );

  useEffect(() => {
    if (cachedIfaceList) return;
    const fn = endpoints.devices?.networkInterfaces;
    if (typeof fn !== 'function') return;
    let active = true;
    void fn()
      .then((resp) => {
        if (!active || !resp) return;
        const raw = Array.isArray(resp.interfaces) ? resp.interfaces : [];
        const seen = new Set<string>(['lo', 'loopback']);
        const parsed: Array<{ name: string; label: string }> = [];
        for (const item of raw) {
          if (typeof item === 'string') {
            const n = item.trim();
            if (n && !seen.has(n)) {
              seen.add(n);
              parsed.push({ name: n, label: n });
            }
          } else if (item && typeof item === 'object') {
            const r = asRecord(item);
            const dev = asString(r.device || r.ifname || r.name).trim();
            const logical = asString(r.name || r.interface).trim();
            const val = dev && !dev.startsWith('@') ? dev : logical;
            if (val && !seen.has(val)) {
              seen.add(val);
              parsed.push({
                name: val,
                label: logical && dev && logical !== dev ? `${val} (${logical})` : val,
              });
            }
          }
        }
        cachedIfaceList = parsed;
        setIfaces(parsed);
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, []);

  const choices: Record<string, string> = {};
  for (const it of ifaces) choices[it.name] = it.label;
  const options = [
    { value: '', label: tr('Авто (по умолчанию)', 'Automatic (default)') },
    ...ifaces.map((it) => ({ value: it.name, label: it.label })),
  ];
  return { ifaces, choices, options };
}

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

export function normalizeKeepSocket(raw: unknown): string {
  if (raw === true || raw === '1') return '1';
  if (raw === false || raw === '0') return '0';
  return '';
}
