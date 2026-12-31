import type { JsonRecord, StoreSnapshot } from '../../api/types';
import { MAX_AMNEZIA_COUNTRIES, buildTrsUrl, parseLineList, parseStringList } from '../routes/types';

export { MAX_AMNEZIA_COUNTRIES };

export type WizardStep = 1 | 2 | 3 | 4;
export type WizardTargetMode = 'existing' | 'new' | 'pool_only';
export type WizardDirection = 'outbound' | 'inbound';
export type DirectDnsPresetId = 'yandex_udp' | 'yandex_dot' | 'yandex_doh' | 'adguard_udp' | 'custom';

export type WizardMethodId =
  | 'subscription'
  | 'proxy_links'
  | 'amnezia_config'
  | 'amnezia_premium'
  | 'warp'
  | 'warp_auto'
  | 'fptn'
  | 'desync'
  | 'custom_proto';

export interface WizardSectionRef {
  id: string;
  label: string;
}

export interface OutboundMethodOption {
  id: WizardMethodId;
  titleRu: string;
  titleEn?: string;
  descRu: string;
  descEn?: string;
  badge: string;
  fullOnly?: boolean;
}

export interface CustomProtoOption {
  id: string;
  labelRu: string;
  labelEn: string;
  defaultPort?: string;
}

export interface WizardQuickPreset {
  id: string;
  titleRu: string;
  titleEn: string;
  badgeRu: string;
  badgeEn: string;
  descRu: string;
  descEn: string;
  requiresConnection: boolean;
  defaultSectionName: string;
  presetIds: string[];
  individualLists: string[];
  enableDirectGamesBypass: boolean;
  directBypassLists: string[];
  directBypassDnsPreset: DirectDnsPresetId;
  enableAdBlockSection: boolean;
  globalDnsPreset: string;
  enableAutoUrlTest: boolean;
  tagsRu: string[];
  tagsEn: string[];
}

export interface TrafficPreset {
  id: string;
  labelRu: string;
  labelEn: string;
  lists: string[];
}

export interface DirectBypassPreset {
  key: string;
  labelRu: string;
  labelEn: string;
}

export interface DnsPreset {
  id: string;
  shortRu: string;
  shortEn: string;
  badge: string;
  descRu: string;
  descEn: string;
  dnsType: 'udp' | 'doh' | 'dot';
  servers: string[];
  bootstrap: string[];
}

export interface QuickConnectionDetection {
  valid: boolean;
  method: WizardMethodId;
  count: number;
  summaryRu: string;
  summaryEn: string;
}

export interface WizardPreviewCountry {
  code: string;
  count: number;
}

export interface WizardPreviewProtocol {
  proto: string;
  count: number;
}

export interface WizardPreviewResult {
  ok: boolean;
  error?: string;
  total: number;
  accepted: number;
  skipped: number;
  title: string;
  uploadBytes: number;
  downloadBytes: number;
  totalBytes: number;
  expireUnix: number;
  countries: WizardPreviewCountry[];
  protocols: WizardPreviewProtocol[];
  nodes: JsonRecord[];
}

export interface FptnServerOption {
  name: string;
  host: string;
  port: number;
}

export interface WizardDraft {
  step: WizardStep;
  selectedQuickPresetId: string;
  quickInputText: string;
  method: WizardMethodId;
  connName: string;

  subUrl: string;
  subAutoUpdate?: boolean;
  subUpdateInterval?: string;
  subPrefixNodes?: string;
  proxyLinksText: string;
  amneziaText: string;

  amneziaPremiumKey: string;
  amneziaPremiumEndpoint: string;
  amneziaPremiumPublicKey: string;
  amneziaPremiumProtocol: string;
  amneziaPremiumCountries: string[];
  amneziaPremiumMeta: JsonRecord | null;

  warpPrivateKey: string;
  warpPeerPublicKey: string;
  warpLocalAddress: string;
  warpIpv6: string;
  warpServer: string;
  warpServerPort: string;
  warpReserved: string;
  warpMtu: number;
  warpFakePackets?: string;
  warpDeviceId: string;
  warpAwgVersion: string;
  warpAwgOptions: Record<string, string>;

  warpAutoProtocol: string;
  warpAutoCount: number;
  warpAutoServices: string[];
  warpAutoMatchMode: string;

  fptnToken: string;
  fptnSni: string;
  fptnBypassMethod: string;
  fptnPreferredServer: string;

  desyncPreset: string;
  desyncFakeSni: string;
  desyncMode: string;
  desyncFooling: string;
  desyncQuicFake: boolean;
  desyncTtl?: number;
  desyncRepeats?: number;
  desyncSplitPos?: string;
  desyncTlsrecFirst?: boolean;
  desyncSeqovl?: number;
  desyncOpts?: string;

  customProto: string;
  customServer: string;
  customPort: string;
  customUsername: string;
  customPassword: string;
  customSni: string;
  customInterfaceName: string;
  customJson: string;
  customMasqueUri: string;
  customOpenconnectProtocol: string;
  customOpenvpnConfig: string;
  customExtra?: Record<string, string | boolean | number>;

  targetMode: WizardTargetMode;
  targetExistingSection: string;
  appendListsToExisting: boolean;
  newSectionName: string;
  selectedLists: string[];
  customDomainsText: string;
  enableAutoUrlTest: boolean;
  enableDirectBypass: boolean;
  directBypassLists: string[];
  directBypassDnsPreset?: DirectDnsPresetId;
  directBypassCustomDns?: string;
  directBypassCustomDomains?: string;
  directBypassSourceIps?: string;
  enableAdBlockSection: boolean;
  globalDnsPreset: string;
  autotuneDnsType: 'udp' | 'doh' | 'dot' | '';
  autotuneDnsServers: string[];
  autotuneDnsBootstrap: string[];
  customGlobalDnsType: 'udp' | 'doh' | 'dot';
  customGlobalDnsServer: string;
  enableDnsDetour: boolean;
  ipv6Mode: 'off' | 'auto' | 'dual_stack' | 'tunnel_over_v4';
  wizardDnsStrategy?: 'prefer_ipv4' | 'prefer_ipv6' | 'ipv4_only' | 'ipv6_only';
  wizardIpv6LeakGuard?: boolean;
}

export interface DnsBenchmarkMeasurement {
  dnsType: 'udp' | 'doh' | 'dot';
  servers: string[];
  bootstrap: string[];
  label: string;
  latencyMs: number;
}

export const ADBLOCK_DEFAULT_LISTS = ['ads_hagezi_pro', 'win_spy', 'xiaomi_smarttv_ads'] as const;

const AI_PRESET_KEYS = [
  'ai_all', 'openai', 'anthropic', 'google_ai', 'xai', 'openrouter', 'cursor', 'perplexity', 'copilot',
];

const WL = ' — Белый список РФ)';
export const DESYNC_FAKE_SNI_PRESETS: ReadonlyArray<readonly [string, string]> = (
  '|Авто (пул / ClientHello);padencap|padencap (max.ru);rndsni|rndsni;ya.ru|Яндекс!;vk.com|ВКонтакте!;max.ru|MAX!;gosuslugi.ru|Госуслуги!;sberbank.ru|Сбербанк!;tbank.ru|Т-Банк!;ozon.ru|Ozon!;wildberries.ru|Wildberries!;rutube.ru|Rutube!;dzen.ru|Дзен!;avito.ru|Авито!;rzd.ru|РЖД!;pochta.ru|Почта России!;2gis.ru|2ГИС!;mail.ru|Mail.ru!;fonts.google.com|fonts.google.com;www.google.com|www.google.com'
    .split(';')
    .map((e) => {
      const [v, l] = e.split('|');
      return [v, l.endsWith('!') ? `${v} (${l.slice(0, -1)}${WL}` : l] as const;
    })
);

export const FPTN_BYPASS_MODES: ReadonlyArray<readonly [string, string]> =
  'obfuscation|TLS Obfuscation;split|Packet Split;auto-sni|Auto-SNI;reality|Reality Mode;plain|Plain TLS'
    .split(';')
    .map((s) => s.split('|') as unknown as readonly [string, string]);

export const TRAFFIC_PRESETS: TrafficPreset[] = (
  [
    ['youtube', 'YouTube и Google Video', 'YouTube', ['youtube']],
    ['discord', 'Discord', 'Discord', ['discord']],
    ['telegram', 'Telegram', 'Telegram', ['telegram']],
    ['rkn_geoblock', 'РФ + Геоблок', 'RU + Geo', ['russia_inside', 'hodca']],
    ['antifilter_refilter', 'Antifilter / Re:filter', 'Antifilter', ['ru_blocked', 'refilter', 'antifilter']],
    ['ai', 'Нейросети и ИИ', 'AI', AI_PRESET_KEYS],
    ['social', 'Соцсети', 'Social', ['meta', 'twitter', 'tiktok', 'pinterest']],
    ['streaming', 'Кино и стримы', 'Streaming', ['spotify', 'netflix', 'twitch', 'hdrezka', 'anime']],
    ['gaming', 'Игры', 'Games', ['roblox', 'supercell', 'origin', 'faceit']],
    ['dev_cloud', 'Разработка и CDN', 'Dev/CDN', ['github', 'docker', 'cloudflare', 'cloudfront', 'aws', 'gcp', 'akamai', 'fastly', 'bunny', 'cdn77', 'cdn_web_assets', 'hetzner', 'ovh', 'digitalocean']],
    ['ecosystems', 'Экосистемы', 'Ecosystems', ['apple', 'microsoft', 'google_play']],
    ['media_extra', 'СМИ и Tor', 'News/Tor', ['news', 'torrent', 'tor']],
  ] as const
).map(([id, labelRu, labelEn, lists]) => ({ id, labelRu, labelEn, lists: [...lists] }));

export const DIRECT_BYPASS_PRESETS: DirectBypassPreset[] =
  'steam|Steam;steam_cdn|Steam CDN;consoles_cdn|CDN приставок|Consoles CDN;cs2_dota2|CS2 / Dota 2;riot|Riot Games;epicgames|Epic Games;escapefromtarkov|Escape from Tarkov;origin|EA App / Origin;faceit|FACEIT;microsoft|Microsoft / Xbox;apple|Apple / iCloud;google_play|Google Play;ru_whitelist|Белый список РФ|RU Whitelist;ru_banks_gov|Банки РФ и Госуслуги|RU Banks;ru_only_inside|Строго из РФ|RU Inside;kz_inside|Казахстан (внутри)|KZ Inside;ru_domains|Зоны .ru/.рф/.su/.by/.kz|Runet TLDs;russia_outside|Сервисы РФ|RU Services;push|Push (APNs/FCM)|Push;os_updates_cdn|Обновления ОС|OS Updates;captive_ntp_stun|Captive / NTP / STUN'
    .split(';')
    .map((e) => {
      const [key, labelRu, labelEn] = e.split('|');
      return { key, labelRu, labelEn: labelEn ?? labelRu };
    });

const Y_DOH = 'https://common.dot.dns.yandex.net/dns-query';
const Y_IPS = ['77.88.8.8', '77.88.8.1'];
const CF_IPS = ['1.1.1.1', '1.0.0.1'];
const CF_DOH = 'https://cloudflare-dns.com/dns-query';
const G_DOH = 'https://dns.google/dns-query';
const AG_DOH = 'https://dns.adguard-dns.com/dns-query';
const Q9_DOH = 'https://dns.quad9.net/dns-query';

export const DIRECT_BYPASS_DNS_PRESETS: ReadonlyArray<{
  id: DirectDnsPresetId;
  labelRu: string;
  labelEn: string;
  dnsType: 'udp' | 'dot' | 'doh';
  servers: string[];
}> = [
  { id: 'yandex_udp', labelRu: 'Яндекс UDP (77.88.8.8)', labelEn: 'Yandex UDP', dnsType: 'udp', servers: Y_IPS },
  { id: 'yandex_dot', labelRu: 'Яндекс DoT', labelEn: 'Yandex DoT', dnsType: 'dot', servers: ['common.dot.dns.yandex.net'] },
  { id: 'yandex_doh', labelRu: 'Яндекс DoH', labelEn: 'Yandex DoH', dnsType: 'doh', servers: [Y_DOH] },
  { id: 'adguard_udp', labelRu: 'AdGuard UDP', labelEn: 'AdGuard UDP', dnsType: 'udp', servers: ['94.140.14.14', '94.140.15.15'] },
  { id: 'custom', labelRu: 'Свой DNS', labelEn: 'Custom', dnsType: 'udp', servers: [] },
];

export const WIZARD_GLOBAL_DNS_PRESETS: DnsPreset[] = (
  [
    ['autotune', 'Автоподбор DNS', 'Auto-Tune', 'AUTO BEST', 'Замер DoH', 'Bench', 'doh', [Y_DOH], ['77.88.8.8', '1.1.1.1']],
    ['keep', 'Текущий DNS', 'Keep', 'UNCHANGED', 'Без изменений', 'Keep', 'udp', [], []],
    ['yandex_udp', 'Яндекс UDP', 'Yandex UDP', '77.88.8.8', 'RU CDN', 'RU CDN', 'udp', Y_IPS, Y_IPS],
    ['yandex_doh', 'Яндекс DoH', 'Yandex DoH', 'HTTPS RU', 'DoH РФ', 'RU DoH', 'doh', [Y_DOH], Y_IPS],
    ['cloudflare_doh', 'Cloudflare DoH', 'CF DoH', '1.1.1.1 HTTPS', 'DoH', 'DoH', 'doh', [CF_DOH], CF_IPS],
    ['cloudflare_udp', 'Cloudflare UDP', 'CF UDP', '1.1.1.1 UDP', 'UDP 53', 'UDP 53', 'udp', CF_IPS, CF_IPS],
    ['google_doh', 'Google DoH', 'Google DoH', '8.8.8.8 HTTPS', 'DoH', 'DoH', 'doh', [G_DOH], ['8.8.8.8', '8.8.4.4']],
    ['adguard_doh', 'AdGuard DoH', 'AdGuard DoH', 'ADBLOCK HTTPS', 'AdBlock', 'AdBlock', 'doh', [AG_DOH], ['94.140.14.14', '94.140.15.15']],
    ['quad9_doh', 'Quad9 DoH', 'Quad9 DoH', '9.9.9.9 HTTPS', 'Защита', 'Security', 'doh', [Q9_DOH], ['9.9.9.9', '149.112.112.112']],
    ['custom', 'Свой DNS', 'Custom', 'MANUAL', 'UDP/DoH/DoT', 'Manual', 'udp', [], []],
  ] as const
).map(([id, shortRu, shortEn, badge, descRu, descEn, dnsType, servers, bootstrap]) => ({
  id, shortRu, shortEn, badge, descRu, descEn, dnsType, servers: [...servers], bootstrap: [...bootstrap],
}));

export function resolveMeasuredDnsPreset(raw: JsonRecord): DnsBenchmarkMeasurement | null {
  const resultsRaw = Array.isArray(raw.results) ? raw.results : [];
  const lookup = (ip: string) => {
    const id = ip.startsWith('1.') ? 'cloudflare_doh' : ip.startsWith('8.') ? 'google_doh' : ip.startsWith('9.') ? 'quad9_doh' : ip.startsWith('94.') ? 'adguard_doh' : ip.startsWith('77.') ? 'yandex_udp' : '';
    const p = WIZARD_GLOBAL_DNS_PRESETS.find((x) => x.id === id);
    return p ? { dnsType: p.dnsType, servers: [...p.servers], bootstrap: id === 'yandex_udp' ? [] : [...p.bootstrap] } : null;
  };
  const best = resultsRaw
    .filter((i): i is JsonRecord => Boolean(i && typeof i === 'object'))
    .map((r) => ({ s: String(r.server ?? '').trim(), p: String(r.protocol ?? '').trim(), ms: Number(r.latency_ms) || 9999, ok: Boolean(r.reachable) }))
    .filter((i) => i.s && i.ok)
    .sort((a, b) => a.ms - b.ms)[0];
  if (best) {
    const m = lookup(best.s);
    return m ? { ...m, label: best.p || best.s, latencyMs: best.ms } : { dnsType: /doh/i.test(best.p) ? 'doh' : 'udp', servers: [best.s], bootstrap: [], label: best.p || best.s, latencyMs: best.ms };
  }
  const rec = typeof raw.recommended === 'string' ? raw.recommended.trim() : '';
  const m = rec ? lookup(rec) : null;
  return m ? { ...m, label: rec, latencyMs: 0 } : null;
}

const BASE_DIRECT = 'ru_whitelist,ru_only_inside,steam,riot,epicgames';
const BASE_P = 'youtube,discord,telegram,rkn_geoblock,ai';
const TY = 'YouTube + Discord + TG';
export const WIZARD_QUICK_PRESETS: WizardQuickPreset[] = [
  ['ru_all_in_one', 'РФ: Всё включено', 'RU All', 'РЕКОМЕНДУЕТСЯ', 'TOP', 'YT, Discord, TG, ИИ, РФ (URLTest); банки/игры напрямую.', 'YT/DC/TG/AI/RU + direct.', 'Main', 1, 'yandex_doh', BASE_P, 'meta,twitter,spotify', BASE_DIRECT, 1, 'yandex_udp', 1, `${TY},ChatGPT / Gemini / Claude,Банки РФ и Steam — напрямую,Авто-выбор узла (URLTest)`, `${TY},AI,Direct,URLTest`],
  ['ru_essential', 'РФ: Базовый + ИИ', 'RU Base', 'БАЗОВЫЙ', 'BASE', '1 секция: YT, Discord, TG, РФ и ИИ.', '1 sec: YT/DC/TG/RU/AI.', 'Main', 1, 'keep', BASE_P, '', '', 0, 'yandex_udp', 1, `${TY},РФ + ИИ,1 секция`, `${TY},RU/AI,1 sec`],
  ['ru_max_adblock', 'РФ: Полный + AdBlock', 'RU Full', 'ПОЛНЫЙ + ADBLOCK', 'FULL', 'РФ, Re:filter, ИИ, стримы, HaGeZi Pro.', 'Full RU + HaGeZi.', 'Main', 1, 'yandex_doh', `${BASE_P},antifilter_refilter,social,streaming`, 'github,docker', BASE_DIRECT, 1, 'yandex_udp', 1, 'РФ + Re:filter,ИИ + Соцсети,HaGeZi,Игры напрямую', 'Re:filter,AI,HaGeZi,Direct'],
  ['gaming_stream', 'Гейминг и Стримы', 'Gaming', 'ИГРЫ И СТРИМЫ', 'GAMES', 'Discord, YT, Twitch, EA; Steam/Riot напрямую.', 'Gaming + YT; Steam direct.', 'Main', 1, 'yandex_udp', 'youtube,discord,gaming,rkn_geoblock,ai', 'twitch,twitch_ads', 'steam,riot,epicgames,escapefromtarkov,ru_whitelist,ru_only_inside', 1, 'yandex_udp', 1, 'Discord + YT + Twitch,Roblox / EA,Steam / Riot напрямую', 'DC/YT,EA,Direct'],
  ['dpi_desync_no_vpn', 'Без подписки: Core Desync', 'Desync', 'БЕЗ ПРОКСИ', 'NO VPN', 'Десинк пакетов для YT и Discord.', 'Core Desync for YT/DC.', 'Youtube', 0, 'yandex_doh', 'youtube,discord', 'russia_inside', '', 0, 'yandex_udp', 0, 'Без подписки,Core Desync,YT + Discord', 'No sub,Desync,YT/DC'],
].map((a) => {
  const sp = (v: string | number) => String(v).split(',').filter(Boolean);
  return {
    id: a[0] as string, titleRu: a[1] as string, titleEn: a[2] as string, badgeRu: a[3] as string, badgeEn: a[4] as string,
    descRu: a[5] as string, descEn: a[6] as string, defaultSectionName: a[7] as string, requiresConnection: Boolean(a[8]),
    globalDnsPreset: a[9] as string, presetIds: sp(a[10]), individualLists: sp(a[11]), directBypassLists: sp(a[12]),
    enableDirectGamesBypass: Boolean(a[13]), directBypassDnsPreset: a[14] as DirectDnsPresetId, enableAutoUrlTest: Boolean(a[15]),
    enableAdBlockSection: a[0] === 'ru_max_adblock', tagsRu: sp(a[16]), tagsEn: sp(a[17]),
  };
});

export const CUSTOM_PROTO_LIST: CustomProtoOption[] =
  'anytls|AnyTLS|443;naive|NaiveProxy|443;mieru|Mieru|2012-2022;snell|Snell|443;masque|MASQUE|443;trusttunnel|TrustTunnel|443;tewfai|TewFai|8443;csqtt|CSQTT / WDTT v3|46000;shadowtls|ShadowTLS v3|443;openconnect|OpenConnect|443;openvpn|OpenVPN|1194;tailscale|Tailscale;tor|Tor SOCKS5|9050;interface|Интерфейс (wg0/awg0/tun0)||Interface;outbound_json|JSON outbound'
    .split(';')
    .map((e) => {
      const [id, labelRu, defaultPort, labelEn] = e.split('|');
      return { id, labelRu, labelEn: labelEn || labelRu, defaultPort: defaultPort || undefined };
    });

export const OUTBOUND_METHODS: OutboundMethodOption[] = [
  { id: 'subscription', titleRu: 'Подписка (URL)', titleEn: 'Subscription', descRu: 'https://...', badge: 'AUTO POOL' },
  { id: 'proxy_links', titleRu: 'Ключи и ссылки', titleEn: 'Share Links', descRu: 'vless/hy2/tuic/ss', badge: 'MULTI-LINK' },
  { id: 'amnezia_config', titleRu: 'Amnezia / WG', descRu: 'vpn:// / .conf', badge: 'AWG / WG' },
  { id: 'desync', titleRu: 'Core Desync', descRu: 'Без прокси', descEn: 'No proxy', badge: 'DESYNC' },
  { id: 'warp', titleRu: 'Cloudflare WARP', descRu: '1-click keys', badge: 'TUNNEL' },
  /* @tachyon-full-only:start */
  { id: 'warp_auto', titleRu: 'WARP Auto', descRu: 'Пул слотов', descEn: 'Slot pool', badge: 'AUTO WARP', fullOnly: true },
  /* @tachyon-full-only:end */
  { id: 'fptn', titleRu: 'FPTN VPN', descRu: 'fptn:// token', badge: 'FPTN' },
  { id: 'amnezia_premium', titleRu: 'Amnezia Premium', descRu: 'vpn:// (до 3 стран)', descEn: 'vpn:// (max 3)', badge: 'PREMIUM' },
  { id: 'custom_proto', titleRu: 'Другой протокол', titleEn: 'Other Protocol', descRu: 'AnyTLS, Naive, Mieru, MASQUE, Tor', badge: 'PROTOS' },
];

export function getOutboundMethods(warpAutoEnabled: boolean): OutboundMethodOption[] {
  return OUTBOUND_METHODS.filter((m) => !m.fullOnly || warpAutoEnabled);
}

const CYR = 'абвгдеёжзийклмнопрстуфхцчшщъыьэюя';
const LAT = ['a', 'b', 'v', 'g', 'd', 'e', 'yo', 'zh', 'z', 'i', 'y', 'k', 'l', 'm', 'n', 'o', 'p', 'r', 's', 't', 'u', 'f', 'kh', 'ts', 'ch', 'sh', 'shch', '', 'y', '', 'e', 'yu', 'ya'];

export function sanitizeId(raw: string, prefix: string): string {
  let t = '';
  for (const ch of String(raw || '').toLowerCase().trim()) {
    const idx = CYR.indexOf(ch);
    t += idx >= 0 ? LAT[idx] : ch;
  }
  const slug = t.replace(/[^a-z0-9]+/g, '_').replace(/^_+|_+$/g, '').slice(0, 32);
  return slug ? `${prefix}_${slug}` : `${prefix}_${Date.now().toString(36)}`;
}

export function compactVpnUri(raw: string): string {
  return String(raw || '').replace(/\s+/g, '').trim();
}

export function expandPresetListKeys(presetIds: string[], individualLists: string[]): string[] {
  const out = new Set<string>();
  for (const pid of presetIds) {
    const preset = TRAFFIC_PRESETS.find((p) => p.id === pid);
    if (preset) for (const key of preset.lists) out.add(key);
  }
  for (const key of individualLists) if (key.trim()) out.add(key.trim());
  return Array.from(out);
}

export function buildTrsUrls(keys: string[]): string[] {
  return Array.from(new Set(keys.map((k) => k.trim()).filter(Boolean).map((k) => buildTrsUrl(k))));
}

export function parseOvpnProfile(raw: string): {
  server?: string;
  port?: string;
  proto?: 'udp' | 'tcp';
  cipher?: string;
} {
  const out: { server?: string; port?: string; proto?: 'udp' | 'tcp'; cipher?: string } = {};
  const rm = raw.match(/^\s*remote\s+(\S+)(?:\s+(\d+))?(?:\s+(udp|tcp))?/im);
  if (rm) {
    if (rm[1]) out.server = rm[1];
    if (rm[2]) out.port = rm[2];
    if (rm[3]) out.proto = rm[3].toLowerCase() as 'udp' | 'tcp';
  }
  const pm = raw.match(/^\s*proto\s+(udp|tcp)/im);
  if (pm?.[1]) out.proto = pm[1].toLowerCase() as 'udp' | 'tcp';
  const cm = raw.match(/^\s*cipher\s+(\S+)/im);
  if (cm?.[1]) out.cipher = cm[1];
  return out;
}

export function createInitialWizardDraft(existingSections: WizardSectionRef[]): WizardDraft {
  const first = WIZARD_QUICK_PRESETS[0];
  return {
    step: 1, selectedQuickPresetId: first.id, quickInputText: '', method: 'subscription', connName: '',
    subUrl: '', proxyLinksText: '', amneziaText: '',
    amneziaPremiumKey: '', amneziaPremiumEndpoint: '', amneziaPremiumPublicKey: '', amneziaPremiumProtocol: 'auto', amneziaPremiumCountries: [], amneziaPremiumMeta: null,
    warpPrivateKey: '', warpPeerPublicKey: 'bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=', warpLocalAddress: '172.16.0.2/32', warpIpv6: '',
    warpServer: '162.159.192.1', warpServerPort: '2408', warpReserved: '', warpMtu: 1280, warpDeviceId: '', warpAwgVersion: '2.0', warpAwgOptions: {},
    warpAutoProtocol: 'auto', warpAutoCount: 3, warpAutoServices: [], warpAutoMatchMode: 'all',
    fptnToken: '', fptnSni: '', fptnBypassMethod: 'obfuscation', fptnPreferredServer: '',
    desyncPreset: 'auto', desyncFakeSni: '', desyncMode: 'fake_split', desyncFooling: '', desyncQuicFake: true, desyncOpts: '',
    customProto: 'anytls', customServer: '', customPort: '443', customUsername: '', customPassword: '', customSni: '',
    customInterfaceName: '', customJson: '', customMasqueUri: '', customOpenconnectProtocol: 'anyconnect', customOpenvpnConfig: '',
    customExtra: {},
    targetMode: existingSections.length > 0 ? 'existing' : 'new', targetExistingSection: existingSections[0]?.id ?? '',
    appendListsToExisting: true, newSectionName: first.defaultSectionName,
    selectedLists: expandPresetListKeys(first.presetIds, first.individualLists), customDomainsText: '',
    enableAutoUrlTest: first.enableAutoUrlTest, enableDirectBypass: first.enableDirectGamesBypass,
    directBypassLists: [...first.directBypassLists], directBypassDnsPreset: first.directBypassDnsPreset,
    directBypassCustomDns: '', directBypassCustomDomains: '', directBypassSourceIps: '',
    enableAdBlockSection: first.enableAdBlockSection, globalDnsPreset: first.globalDnsPreset,
    autotuneDnsType: '', autotuneDnsServers: [], autotuneDnsBootstrap: [],
    customGlobalDnsType: 'doh', customGlobalDnsServer: '', enableDnsDetour: false,
    ipv6Mode: 'auto', wizardDnsStrategy: 'prefer_ipv4', wizardIpv6LeakGuard: true,
  };
}

export function detectQuickConnectionInput(rawText: string): QuickConnectionDetection {
  const trimmed = String(rawText || '').trim();
  if (!trimmed) {
    return { valid: false, method: 'subscription', count: 0, summaryRu: 'Вставьте https:// или ключи', summaryEn: 'Paste URL or links' };
  }
  const lines = trimmed.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  const first = lines[0] ?? '';
  if (/^fptnb?:\/\//i.test(first)) {
    return { valid: true, method: 'fptn', count: 1, summaryRu: '✓ Токен FPTN', summaryEn: '✓ FPTN token' };
  }
  if (/^vpn:\/\//i.test(first)) {
    if (/api_endpoint|api_key|cloud_api_key|amnezia-premium|auth_data/i.test(trimmed)) {
      return { valid: true, method: 'amnezia_premium', count: 1, summaryRu: '✓ Ключ Amnezia Premium (vpn://)', summaryEn: '✓ Amnezia Premium key' };
    }
    return { valid: true, method: 'amnezia_config', count: lines.filter((l) => /^vpn:\/\//i.test(l)).length || 1, summaryRu: '✓ Конфиг AmneziaWG / WG', summaryEn: '✓ AmneziaWG config' };
  }
  if (/\[Interface\]|\[Peer\]/i.test(trimmed)) {
    return { valid: true, method: 'amnezia_config', count: 1, summaryRu: '✓ Конфиг .conf', summaryEn: '✓ .conf config' };
  }
  const rx = /^(vless|vmess|trojan|ss|ssr|hysteria2|hy2|tuic|anytls|naive\+https|naive\+quic|naive|mierus?|snell|masque|trusttunnel|tewfai|csqtt|wdtt|qwdtt|socks5?|socks):\/\//i;
  const matched = lines.filter((l) => rx.test(l));
  if (matched.length > 0) {
    return { valid: true, method: 'proxy_links', count: matched.length, summaryRu: `✓ Прокси-ссылок: ${matched.length}`, summaryEn: `✓ Links: ${matched.length}` };
  }
  if (/^(https?:\/\/|(happ:\/\/)?crypt([2-5])?\/)\S+/i.test(first)) {
    return { valid: true, method: 'subscription', count: 1, summaryRu: '✓ Ссылка на подписку', summaryEn: '✓ Subscription URL' };
  }
  return { valid: false, method: 'subscription', count: 0, summaryRu: 'Формат не распознан', summaryEn: 'Unrecognized format' };
}

export function applyQuickPresetToDraft(draft: WizardDraft, presetId: string, existingSections: WizardSectionRef[]): WizardDraft {
  const preset = WIZARD_QUICK_PRESETS.find((p) => p.id === presetId) ?? WIZARD_QUICK_PRESETS[0];
  const match = existingSections.find(
    (s) => s.id.toLowerCase() === preset.defaultSectionName.toLowerCase() || s.label.toLowerCase() === preset.defaultSectionName.toLowerCase(),
  );
  return {
    ...draft,
    selectedQuickPresetId: preset.id,
    selectedLists: expandPresetListKeys(preset.presetIds, preset.individualLists),
    enableDirectBypass: preset.enableDirectGamesBypass,
    directBypassLists: [...preset.directBypassLists],
    directBypassDnsPreset: preset.directBypassDnsPreset,
    enableAdBlockSection: preset.enableAdBlockSection,
    globalDnsPreset: preset.globalDnsPreset || 'keep',
    enableAutoUrlTest: preset.enableAutoUrlTest,
    targetMode: match ? 'existing' : 'new',
    targetExistingSection: match ? match.id : draft.targetExistingSection,
    appendListsToExisting: match ? true : draft.appendListsToExisting,
    newSectionName: match ? draft.newSectionName : preset.defaultSectionName,
  };
}

export function applyQuickInputToDraft(
  draft: WizardDraft,
  preset: WizardQuickPreset,
  rawInput: string,
): { ok: boolean; next: WizardDraft; detection: QuickConnectionDetection } {
  const trimmed = String(rawInput || '').trim();
  const detection = detectQuickConnectionInput(trimmed);
  if (!preset.requiresConnection && !trimmed) {
    return { ok: true, detection, next: { ...draft, method: 'desync', desyncPreset: 'auto', connName: draft.connName.trim() || 'Tachyon Desync' } };
  }
  if (!detection.valid) return { ok: false, detection, next: draft };
  const next: WizardDraft = { ...draft, method: detection.method };
  const first = trimmed.split(/\r?\n/)[0].trim();
  if (detection.method === 'subscription') { next.subUrl = first; next.connName ||= 'Main Subscription'; }
  else if (detection.method === 'proxy_links') { next.proxyLinksText = trimmed; next.connName ||= 'Proxy Nodes'; }
  else if (detection.method === 'amnezia_config') { next.amneziaText = trimmed; next.connName ||= 'AmneziaWG'; }
  else if (detection.method === 'amnezia_premium') { next.amneziaPremiumKey = compactVpnUri(trimmed); next.connName ||= 'Amnezia Premium'; }
  else if (detection.method === 'fptn') { next.fptnToken = first; next.connName ||= 'FPTN VPN'; }
  return { ok: true, detection, next };
}

export function applyGeneratedWarpToDraft(draft: WizardDraft, data: JsonRecord): WizardDraft {
  let warpServer = String(data.server_address || data.server || '').trim() || draft.warpServer;
  let warpServerPort = data.server_port != null && String(data.server_port).trim() ? String(data.server_port).trim() : draft.warpServerPort;
  const epMatch = typeof data.endpoint === 'string' ? data.endpoint.trim().match(/^\[?([^\]]+)\]?:(\d+)$/) : null;
  if (epMatch) { warpServer = epMatch[1]; warpServerPort = epMatch[2]; }
  const reserved = Array.isArray(data.reserved) ? data.reserved.map(String).join(',') : (typeof data.reserved === 'string' && data.reserved.trim()) || draft.warpReserved;
  const awgOptions: Record<string, string> = { ...draft.warpAwgOptions };
  for (const s of 'jc,jmin,jmax,s1,s2,s3,s4,h1,h2,h3,h4,i1,i2,i3,i4,i5'.split(',')) {
    const k = `awg_${s}`;
    if (data[k] != null && String(data[k]) !== '') awgOptions[k] = String(data[k]);
  }
  return {
    ...draft,
    warpPrivateKey: typeof data.private_key === 'string' ? data.private_key : draft.warpPrivateKey,
    warpPeerPublicKey: typeof data.peer_public_key === 'string' ? data.peer_public_key : typeof data.public_key === 'string' ? data.public_key : draft.warpPeerPublicKey,
    warpLocalAddress: typeof data.local_address === 'string' ? data.local_address : typeof data.ipv4 === 'string' ? data.ipv4 : draft.warpLocalAddress,
    warpIpv6: typeof data.ipv6_address === 'string' ? data.ipv6_address : typeof data.ipv6 === 'string' ? data.ipv6 : draft.warpIpv6,
    warpServer, warpServerPort, warpReserved: reserved,
    warpMtu: typeof data.mtu === 'number' && data.mtu > 0 ? data.mtu : draft.warpMtu,
    warpDeviceId: typeof data.device_id === 'string' ? data.device_id : draft.warpDeviceId,
    warpAwgVersion: typeof data.awg_version === 'string' && data.awg_version.trim() ? data.awg_version.trim() : draft.warpAwgVersion,
    warpAwgOptions: awgOptions,
  };
}

export function getPreviewInputText(draft: WizardDraft): string {
  const m = draft.method;
  return m === 'subscription' ? draft.subUrl.trim() : m === 'proxy_links' ? draft.proxyLinksText.trim() : m === 'amnezia_config' ? draft.amneziaText.trim() : m === 'amnezia_premium' ? compactVpnUri(draft.amneziaPremiumKey) : m === 'fptn' ? draft.fptnToken.trim() : '';
}

export function buildWizardPreviewPayload(rawInput: string): { input: string } {
  return { input: rawInput.trim() };
}

export function parsePreviewResponse(raw: JsonRecord): WizardPreviewResult {
  const asArr = (v: unknown) => (Array.isArray(v) ? v : []).filter((i): i is JsonRecord => Boolean(i && typeof i === 'object'));
  const nodes = asArr(raw.nodes);
  return {
    ok: Boolean(raw.ok),
    error: typeof raw.error === 'string' ? raw.error : undefined,
    total: typeof raw.total === 'number' ? raw.total : nodes.length,
    accepted: typeof raw.accepted === 'number' ? raw.accepted : nodes.length,
    skipped: typeof raw.skipped === 'number' ? raw.skipped : 0,
    title: typeof raw.title === 'string' ? raw.title : '',
    uploadBytes: typeof raw.upload_bytes === 'number' ? raw.upload_bytes : 0,
    downloadBytes: typeof raw.download_bytes === 'number' ? raw.download_bytes : 0,
    totalBytes: typeof raw.total_bytes === 'number' ? raw.total_bytes : 0,
    expireUnix: typeof raw.expire_unix === 'number' ? raw.expire_unix : 0,
    countries: asArr(raw.countries).map((i) => ({ code: String(i.code ?? 'UN').toUpperCase(), count: Number(i.count) || 0 })),
    protocols: asArr(raw.protocols).map((i) => ({ proto: String(i.proto ?? 'unknown').toLowerCase(), count: Number(i.count) || 0 })),
    nodes,
  };
}

export function resolveWizardSourceType(draft: WizardDraft): string {
  return draft.method === 'custom_proto' ? draft.customProto || 'anytls' : draft.method;
}

export function resolveWizardSourceName(draft: WizardDraft): string {
  const custom = draft.connName.trim();
  if (custom) return custom;
  if (draft.targetMode === 'new' && draft.newSectionName.trim()) return draft.newSectionName.trim();
  const names: Record<string, string> = {
    subscription: 'Subscription', proxy_links: 'Proxy Nodes', amnezia_config: 'AmneziaWG', amnezia_premium: 'Amnezia Premium',
    warp: 'Cloudflare WARP', fptn: 'FPTN VPN', desync: 'Tachyon Desync', custom_proto: (draft.customProto || 'custom').toUpperCase(),
  };
  /* @tachyon-full-only:start */
  names.warp_auto = 'Cloudflare WARP Auto';
  /* @tachyon-full-only:end */
  return names[draft.method] ?? 'Connection';
}

export function canMethodUseUrlTest(method: WizardMethodId): boolean {
  /* @tachyon-full-only:start */
  if (method === 'warp_auto') return true;
  /* @tachyon-full-only:end */
  return method === 'subscription' || method === 'amnezia_premium' || method === 'proxy_links' || method === 'amnezia_config';
}

function resolveSectionConnectionType(sourceType: string): string {
  if (['desync', 'warp', 'fptn', 'tailscale', 'openvpn', 'openconnect', 'tewfai'].includes(sourceType)) return sourceType;
  /* @tachyon-full-only:start */
  if (sourceType === 'warp_auto') return 'warp';
  /* @tachyon-full-only:end */
  return ['amnezia_config', 'awg', 'wireguard'].includes(sourceType) ? 'awg' : 'proxy';
}

const mergeUnique = (base: unknown, extra: string[]) => Array.from(new Set([...parseStringList(base), ...extra.map((v) => v.trim()).filter(Boolean)]));
const splitTokens = (raw: string | undefined) => String(raw ?? '').split(/[\s,;]+/).map((s) => s.trim()).filter(Boolean);
const parseU16 = (raw: string | undefined) => { const n = Number(raw ?? ''); return Number.isFinite(n) && n >= 0 ? Math.round(n) : 0; };

export function buildWizardSourceId(draft: WizardDraft, existingIds?: Iterable<string>): string {
  const taken = new Set(existingIds ? Array.from(existingIds, (x) => x.trim()).filter(Boolean) : []);
  const base = draft.method === 'warp' && draft.warpDeviceId ? 'warp_cf' : sanitizeId(resolveWizardSourceName(draft), 'src');
  if (!taken.has(base)) return base;
  let i = 2;
  while (taken.has(`${base}_${i}`)) i++;
  return `${base}_${i}`;
}

export const PROTO_DEFAULTS: Record<string, Record<string, string | boolean>> = {
  naive: { naive_quic_congestion_control: 'bbr' },
  mieru: { mieru_transport: 'TCP', mieru_multiplexing: 'MULTIPLEXING_HIGH', mieru_handshake_mode: 'HANDSHAKE_STANDARD' },
  snell: { snell_version: '4', snell_obfs: 'tls', snell_uot: true },
  trusttunnel: { trusttunnel_health_check: true },
  csqtt: { csqtt_mode: 'csqtt', csqtt_obfs: 'audio' },
  shadowtls: { shadowtls_version: '3' },
  openvpn: { openvpn_proto: 'udp' },
  tailscale: { tailscale_accept_routes: true, tailscale_accept_dns: true },
};

const LIST_KEYS = new Set(['anytls_alpn', 'csqtt_hashes', 'csqtt_turn_urls', 'csqtt_vk_client_ids', 'tor_bridges']);
const NUM_KEYS = new Set(['anytls_min_idle_session', 'naive_insecure_concurrency', 'snell_version', 'masque_mtu', 'shadowtls_version', 'csqtt_workers', 'csqtt_mtu', 'csqtt_wg_port', 'csqtt_local_port']);

function upsertById(arr: JsonRecord[], item: JsonRecord): void {
  const idx = arr.findIndex((x) => String(x.id ?? '') === item.id);
  if (idx >= 0) arr[idx] = { ...arr[idx], ...item };
  else arr.push(item);
}

export function buildWizardStorePayload(
  baseStore: StoreSnapshot,
  draft: WizardDraft,
  preview: WizardPreviewResult | null,
): StoreSnapshot {
  const cloned = JSON.parse(JSON.stringify(baseStore ?? {})) as StoreSnapshot;
  const settings: JsonRecord = { ...(cloned.settings ?? {}) };
  const sources = Array.isArray(cloned.outbound_sources) ? [...(cloned.outbound_sources as JsonRecord[])] : [];
  const sections = Array.isArray(cloned.sections) ? [...(cloned.sections as JsonRecord[])] : [];
  const balancers = Array.isArray(cloned.balancers) ? [...(cloned.balancers as JsonRecord[])] : [];

  const sourceType = resolveWizardSourceType(draft);
  const sourceName = resolveWizardSourceName(draft);
  const sourceId = buildWizardSourceId(draft, sources.map((s) => String(s.id ?? '')));
  const source: JsonRecord = { id: sourceId, enabled: true, name: sourceName, source_type: sourceType };

  if (sourceType === 'subscription') {
    const cleanUrl = draft.subUrl.trim();
    source.subscription_urls = cleanUrl ? [cleanUrl] : [];
    source.subscription_update_interval = draft.subUpdateInterval || '6h';
    if (draft.subAutoUpdate !== undefined) source.subscription_update_enabled = draft.subAutoUpdate;
    if (draft.subPrefixNodes?.trim()) source.node_prefix = draft.subPrefixNodes.trim();
    if (preview?.nodes.length) {
      source.cached_nodes = preview.nodes;
      if (preview.title) source.sub_title = preview.title;
      source.sub_upload_bytes = preview.uploadBytes;
      source.sub_download_bytes = preview.downloadBytes;
      source.sub_total_bytes = preview.totalBytes;
      source.sub_expire_unix = preview.expireUnix;
    }
  } else if (sourceType === 'proxy_links') {
    source.proxy_links = parseLineList(draft.proxyLinksText);
    if (preview?.nodes.length) source.cached_nodes = preview.nodes;
  } else if (sourceType === 'amnezia_config') {
    const trimmed = draft.amneziaText.trim();
    if (/\[Interface\]/i.test(trimmed)) source.amnezia_conf_text = trimmed;
    else source.amnezia_configs = parseLineList(trimmed).map(compactVpnUri);
    if (preview?.nodes.length) source.cached_nodes = preview.nodes;
  } else if (sourceType === 'amnezia_premium') {
    source.amnezia_premium_key = compactVpnUri(draft.amneziaPremiumKey);
    source.amnezia_premium_endpoint = draft.amneziaPremiumEndpoint.trim();
    source.amnezia_premium_public_key = draft.amneziaPremiumPublicKey.trim();
    source.amnezia_premium_protocol = draft.amneziaPremiumProtocol || 'auto';
    source.amnezia_premium_countries = Array.from(new Set(draft.amneziaPremiumCountries.map((c) => c.trim().toUpperCase()).filter(Boolean))).slice(0, MAX_AMNEZIA_COUNTRIES);
    if (draft.amneziaPremiumMeta) source.amnezia_premium_meta = draft.amneziaPremiumMeta;
  } else if (sourceType === 'warp') {
    const port = parseU16(draft.warpServerPort) || 2408;
    const priv = draft.warpPrivateKey.trim();
    const pub = draft.warpPeerPublicKey.trim();
    const addr = draft.warpLocalAddress.trim();
    const srv = draft.warpServer.trim();
    const res = draft.warpReserved.trim();
    const mtu = draft.warpMtu || 1280;
    Object.assign(source, {
      warp_device_id: draft.warpDeviceId, warp_private_key: priv, warp_peer_public_key: pub,
      warp_local_address: addr, warp_ipv4: addr, warp_ipv6: draft.warpIpv6.trim(),
      warp_server: srv, warp_server_port: port, warp_reserved: res, warp_mtu: mtu,
      wg_private_key: priv, wg_peer_public_key: pub, wg_local_address: addr,
      wg_endpoint: `${srv}:${port}`, wg_reserved: res, wg_mtu: mtu, awg_version: draft.warpAwgVersion || '2.0',
    });
    if (draft.warpFakePackets?.trim()) source.warp_fake_packets = draft.warpFakePackets.trim();
    for (const [k, v] of Object.entries(draft.warpAwgOptions)) {
      source[k] = /^awg_(jc|jmin|jmax|s[1-4])$/.test(k) ? parseU16(v) : v;
    }
  /* @tachyon-full-only:start */
  } else if (sourceType === 'warp_auto') {
    Object.assign(source, {
      warp_auto_protocol: draft.warpAutoProtocol || 'auto',
      warp_auto_count: Math.max(1, Math.min(8, draft.warpAutoCount || 3)),
      warp_auto_services: draft.warpAutoServices,
      warp_auto_match_mode: draft.warpAutoMatchMode || 'all',
    });
  /* @tachyon-full-only:end */
  } else if (sourceType === 'fptn') {
    Object.assign(source, {
      fptn_access_token: draft.fptnToken.trim(), fptn_sni: draft.fptnSni.trim(),
      fptn_bypass_method: draft.fptnBypassMethod || 'obfuscation', fptn_preferred_server: draft.fptnPreferredServer.trim(),
    });
  } else if (sourceType === 'desync') {
    Object.assign(source, {
      desync_preset: draft.desyncPreset || 'auto', desync_auto_tune: draft.desyncPreset === 'auto',
      desync_fake_sni: draft.desyncFakeSni.trim(), desync_mode: draft.desyncMode || 'fake_split',
      desync_fooling: draft.desyncFooling.trim(), desync_quic_fake: draft.desyncQuicFake,
    });
    if (draft.desyncTtl !== undefined) source.desync_ttl = draft.desyncTtl;
    if (draft.desyncRepeats !== undefined) source.desync_repeats = draft.desyncRepeats;
    if (draft.desyncSplitPos?.trim()) source.desync_split_pos = draft.desyncSplitPos.trim();
    if (draft.desyncTlsrecFirst !== undefined) source.desync_tlsrec_first = draft.desyncTlsrecFirst;
    if (draft.desyncSeqovl !== undefined) source.desync_seqovl = draft.desyncSeqovl;
    if (draft.desyncOpts?.trim()) source.desync_opts = draft.desyncOpts.trim();
  } else if (draft.method === 'custom_proto') {
    const p = draft.customProto;
    const extra: Record<string, string | boolean | number> = {
      ...(PROTO_DEFAULTS[p] ?? {}),
      ...(draft.customExtra ?? {}),
    };
    if (p === 'interface') source.interface_name = draft.customInterfaceName.trim();
    else if (p === 'outbound_json') source.custom_json = draft.customJson.trim();
    else if (p === 'tor') {
      const tp = parseU16(draft.customPort) || 9050;
      source.server = String(extra.tor_socks_host ?? '').trim() || '127.0.0.1';
      source.server_port = tp;
      source.tor_socks_port = tp;
    } else if (p !== 'tailscale') {
      source.server = draft.customServer.trim();
      const rawPort = draft.customPort.trim();
      if (p === 'mieru' && /[-,]/.test(rawPort)) {
        const parts = rawPort.split(',').map((x) => x.trim()).filter(Boolean);
        if (parts.length) {
          source.server_ports = parts;
          const first = parts[0].match(/^\d+/);
          source.server_port = first ? Number(first[0]) : 0;
        }
      } else {
        source.server_port = parseU16(rawPort);
      }
      if (!['anytls', 'snell', 'masque', 'shadowtls', 'csqtt'].includes(p)) source.username = draft.customUsername.trim();
      source.password = draft.customPassword;
      if (draft.customSni.trim()) { source.sni = draft.customSni.trim(); source.tls_sni = draft.customSni.trim(); }
    }
    for (const [k, v] of Object.entries(extra)) {
      if (v === '' || v === undefined || k === 'csqtt_vk_endpoint' || k === 'tor_socks_host') continue;
      if (k === 'tailscale_exit_node') { if (p === 'tailscale') source.tailscale_use_exit_node = String(v).trim(); continue; }
      if (LIST_KEYS.has(k)) {
        const list = Array.isArray(v) ? v.map((x) => String(x).trim()).filter(Boolean) : String(v).split(/[\r\n,]+/).map((s) => s.trim()).filter(Boolean);
        if (list.length) source[k] = list;
      } else if (NUM_KEYS.has(k)) {
        const n = Math.floor(Number(v));
        if (Number.isFinite(n) && n > 0) source[k] = n;
      } else {
        source[k] = v;
      }
    }
    if (p === 'masque') source.masque_uri = String(extra.masque_uri ?? draft.customMasqueUri).trim();
    if (p === 'openconnect') source.openconnect_protocol = String(extra.openconnect_protocol || draft.customOpenconnectProtocol || 'anyconnect');
    if (p === 'openvpn') source.openvpn_config = draft.customOpenvpnConfig.trim();
  }
  upsertById(sources, source);

  let balancerId = '';
  if (draft.enableAutoUrlTest && canMethodUseUrlTest(draft.method)) {
    balancerId = sanitizeId(`${sourceName}_auto`, 'bal');
    upsertById(balancers, {
      id: balancerId, enabled: true, name: `${sourceName} URLTest`, balancer_type: 'urltest',
      mode: 'least_test', testing_url: 'https://www.gstatic.com/generate_204', check_interval: 180,
      tolerance: 50, passive_check: true, balancer_pool: [sourceId],
    });
  }

  const selectedLists = Array.from(new Set(draft.selectedLists.map((k) => k.trim()).filter(Boolean)));
  const trsUrls = buildTrsUrls(selectedLists);
  const customDomains = parseLineList(draft.customDomainsText);
  const connType = resolveSectionConnectionType(sourceType);
  let resolvedTargetSectionId = '';

  if (draft.targetMode === 'existing' && draft.targetExistingSection) {
    const idx = sections.findIndex((s) => String(s.id ?? '') === draft.targetExistingSection);
    if (idx >= 0) {
      resolvedTargetSectionId = draft.targetExistingSection;
      const target = { ...sections[idx] };
      target.outbound_source_refs = mergeUnique(target.outbound_source_refs, [sourceId]);
      if (balancerId) target.balancer_refs = mergeUnique(target.balancer_refs, [balancerId]);
      if (draft.appendListsToExisting) {
        target.community_lists = mergeUnique(target.community_lists, selectedLists);
        target.rule_set_urls = mergeUnique(target.rule_set_urls, trsUrls);
        if (customDomains.length) target.user_domains = mergeUnique(target.user_domains, customDomains);
      }
      sections[idx] = target;
    }
  } else if (draft.targetMode === 'new') {
    const secLabel = draft.newSectionName.trim() || sourceName;
    resolvedTargetSectionId = sanitizeId(secLabel, 'sec');
    upsertById(sections, {
      id: resolvedTargetSectionId, enabled: true, label: secLabel, connection_type: connType, action: connType,
      outbound_source_refs: [sourceId], balancer_refs: balancerId ? [balancerId] : [],
      community_lists: selectedLists, community_subnets: true, rule_set_urls: trsUrls, user_domains: customDomains,
    });
  }

  const bypassLists = Array.from(new Set(draft.directBypassLists.map((k) => k.trim()).filter(Boolean)));
  const bypassDomains = splitTokens(draft.directBypassCustomDomains);
  const bypassIps = splitTokens(draft.directBypassSourceIps);
  if (draft.enableDirectBypass && (bypassLists.length || bypassDomains.length || bypassIps.length)) {
    const bypassSection: JsonRecord = {
      id: 'sec_direct_bypass', enabled: true, label: 'Direct (RU / Games)', connection_type: 'direct', action: 'direct',
      outbound_source_refs: [], balancer_refs: [], community_lists: bypassLists, community_subnets: true,
      rule_set_urls: buildTrsUrls(bypassLists), user_domains: bypassDomains,
      ...(bypassIps.length ? { source_ip_cidr: bypassIps, fully_routed_ips: bypassIps } : {}),
    };
    const dnsOpt = DIRECT_BYPASS_DNS_PRESETS.find((p) => p.id === draft.directBypassDnsPreset);
    if (draft.directBypassDnsPreset === 'custom' && draft.directBypassCustomDns?.trim()) {
      bypassSection.routed_dns_type = 'udp';
      bypassSection.routed_dns_servers = splitTokens(draft.directBypassCustomDns);
    } else if (dnsOpt?.servers.length) {
      bypassSection.routed_dns_type = dnsOpt.dnsType;
      bypassSection.routed_dns_servers = [dnsOpt.servers[0]];
    }
    upsertById(sections, bypassSection);
  }

  if (draft.enableAdBlockSection) {
    const adLists = [...ADBLOCK_DEFAULT_LISTS];
    upsertById(sections, {
      id: 'sec_adblock', enabled: true, label: 'AdBlock (HaGeZi Pro)', connection_type: 'block', action: 'block',
      outbound_source_refs: [], balancer_refs: [], community_lists: adLists, community_subnets: false,
      rule_set_urls: buildTrsUrls(adLists), user_domains: [],
    });
  }

  if (draft.globalDnsPreset === 'autotune') {
    if (draft.autotuneDnsServers.length && draft.autotuneDnsType) {
      settings.dns_type = draft.autotuneDnsType;
      settings.dns_servers = [...draft.autotuneDnsServers];
      if (draft.autotuneDnsBootstrap.length) settings.bootstrap_dns_servers = [...draft.autotuneDnsBootstrap];
    }
  } else if (draft.globalDnsPreset === 'custom') {
    const customServers = splitTokens(draft.customGlobalDnsServer);
    if (customServers.length) { settings.dns_type = draft.customGlobalDnsType; settings.dns_servers = customServers; }
  } else {
    const p = WIZARD_GLOBAL_DNS_PRESETS.find((x) => x.id === draft.globalDnsPreset);
    if (p && p.id !== 'keep' && p.servers.length) {
      settings.dns_type = p.dnsType;
      settings.dns_servers = [...p.servers];
      if (p.bootstrap.length) settings.bootstrap_dns_servers = [...p.bootstrap];
    }
  }

  if (draft.targetMode !== 'pool_only') {
    settings.dns_detour_enabled = draft.enableDnsDetour;
    if (draft.enableDnsDetour && resolvedTargetSectionId) settings.dns_detour_section = resolvedTargetSectionId;
  }
  if (draft.ipv6Mode) {
    settings.ipv6_mode = draft.ipv6Mode;
    settings.enable_ipv6 = draft.ipv6Mode === 'dual_stack';
  }
  settings.dns_strategy = draft.ipv6Mode === 'off' ? 'ipv4_only' : draft.wizardDnsStrategy || 'prefer_ipv4';
  if (draft.wizardIpv6LeakGuard !== undefined) settings.ipv6_leak_guard = draft.wizardIpv6LeakGuard;

  Object.assign(cloned, { settings, outbound_sources: sources, sections, balancers });
  for (const k of ['conditions', 'outbound_groups', 'servers', 'profiles', 'schedules', 'applied_migrations'] as const) cloned[k] ??= [];
  for (const k of ['guest_mode', 'telegram', 'device_registry'] as const) cloned[k] ??= {};
  return cloned;
}
