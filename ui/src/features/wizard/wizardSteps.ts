import type { JsonRecord, StoreSnapshot } from '../../api/types';
import { MAX_AMNEZIA_COUNTRIES, buildTrsUrl, parseLineList, parseStringList } from '../routes/types';

export { MAX_AMNEZIA_COUNTRIES };

export type WizardStep = 1 | 2 | 3 | 4;
export type WizardTargetMode = 'existing' | 'new' | 'pool_only';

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
  titleEn: string;
  descRu: string;
  descEn: string;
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
  directBypassDnsPreset?: 'yandex_udp' | 'yandex_dot' | 'yandex_doh' | 'adguard_udp' | 'custom';
  directBypassCustomDns?: string;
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

const AI_PRESET_KEYS = [
  'ai_all',
  'openai',
  'anthropic',
  'google_ai',
  'xai',
  'openrouter',
  'cursor',
  'perplexity',
  'copilot',
];

export const TRAFFIC_PRESETS: TrafficPreset[] = [
  { id: 'youtube', labelRu: 'YouTube и Google Video', labelEn: 'YouTube & Google Video', lists: ['youtube'] },
  { id: 'discord', labelRu: 'Discord (текст, голос и CDN)', labelEn: 'Discord (text, voice & CDN)', lists: ['discord'] },
  { id: 'telegram', labelRu: 'Telegram', labelEn: 'Telegram', lists: ['telegram'] },
  {
    id: 'ru_geoblock',
    labelRu: 'Базовый список РФ + Геоблок + SSL CA',
    labelEn: 'Base RU List + GeoBlock + SSL CA',
    lists: ['russia_inside', 'hodca'],
  },
  {
    id: 'antifilter_refilter',
    labelRu: 'Расширенный реестр РФ, Antifilter и Re:filter',
    labelEn: 'Extended RU Registry, Antifilter & Re:filter',
    lists: ['ru_blocked', 'refilter', 'antifilter'],
  },
  {
    id: 'ai',
    labelRu: 'Нейросети и ИИ (ChatGPT, Claude, Gemini, Cursor)',
    labelEn: 'AI Services (ChatGPT, Claude, Gemini, Cursor)',
    lists: [...AI_PRESET_KEYS],
  },
  {
    id: 'social',
    labelRu: 'Соцсети (Meta, X, TikTok, Pinterest)',
    labelEn: 'Social Media (Meta, X, TikTok, Pinterest)',
    lists: ['meta', 'twitter', 'tiktok', 'pinterest'],
  },
  {
    id: 'streaming',
    labelRu: 'Кино, музыка и стримы',
    labelEn: 'Streaming & Music',
    lists: ['spotify', 'netflix', 'twitch', 'hdrezka', 'anime'],
  },
  {
    id: 'gaming',
    labelRu: 'Игры (Roblox, Supercell, EA, FACEIT)',
    labelEn: 'Games (Roblox, Supercell, EA, FACEIT)',
    lists: ['roblox', 'supercell', 'origin', 'faceit'],
  },
  {
    id: 'dev_cloud',
    labelRu: 'Разработка и облачные CDN',
    labelEn: 'Dev & Cloud CDN',
    lists: ['github', 'docker', 'cloudflare', 'cloudfront', 'aws', 'gcp', 'hetzner', 'ovh', 'digitalocean'],
  },
  {
    id: 'ecosystems',
    labelRu: 'Экосистемы (Apple, Microsoft, Google Play)',
    labelEn: 'Ecosystems (Apple, Microsoft, Google Play)',
    lists: ['apple', 'microsoft', 'google_play'],
  },
  {
    id: 'media_extra',
    labelRu: 'Новости, торренты и Tor',
    labelEn: 'News, Torrents & Tor',
    lists: ['news', 'torrent', 'tor'],
  },
];

export const DIRECT_BYPASS_PRESETS: DirectBypassPreset[] = [
  { key: 'ru_whitelist', labelRu: 'Белый список РФ (банки, госпорталы, маркетплейсы)', labelEn: 'RU Whitelist (banks, gov, marketplaces)' },
  { key: 'ru_only_inside', labelRu: 'Строго из РФ (госпорталы и ЖКХ)', labelEn: 'Strictly inside RU (gov portals)' },
  { key: 'steam', labelRu: 'Steam (магазин и загрузки)', labelEn: 'Steam (store & downloads)' },
  { key: 'steam_cdn', labelRu: 'Steam CDN (только скачивание игр)', labelEn: 'Steam CDN (game downloads only)' },
  { key: 'cs2_dota2', labelRu: 'CS2 / Dota 2 (игровые серверы)', labelEn: 'CS2 / Dota 2 (game servers)' },
  { key: 'riot', labelRu: 'Riot Games (Valorant / LoL)', labelEn: 'Riot Games (Valorant / LoL)' },
  { key: 'epicgames', labelRu: 'Epic Games', labelEn: 'Epic Games' },
  { key: 'escapefromtarkov', labelRu: 'Escape from Tarkov', labelEn: 'Escape from Tarkov' },
  { key: 'apple', labelRu: 'Apple / App Store / iCloud', labelEn: 'Apple / App Store / iCloud' },
  { key: 'microsoft', labelRu: 'Microsoft / Xbox Live', labelEn: 'Microsoft / Xbox Live' },
];

export const WIZARD_GLOBAL_DNS_PRESETS: DnsPreset[] = [
  {
    id: 'keep',
    shortRu: 'Текущий DNS',
    shortEn: 'Keep Current',
    badge: 'UNCHANGED',
    descRu: 'Не менять глобальные настройки DNS роутера',
    descEn: 'Keep existing router DNS settings unchanged',
    dnsType: 'udp',
    servers: [],
    bootstrap: [],
  },
  {
    id: 'autotune',
    shortRu: 'Автоподбор DNS',
    shortEn: 'Auto-Tune DNS',
    badge: 'AUTO',
    descRu: 'Замер отклика и выбор самого быстрого доступного DNS',
    descEn: 'Measure latency and pick the fastest reachable DNS',
    dnsType: 'doh',
    servers: [],
    bootstrap: [],
  },
  {
    id: 'yandex_udp',
    shortRu: 'Яндекс DNS (UDP)',
    shortEn: 'Yandex DNS (UDP)',
    badge: '77.88.8.8',
    descRu: 'Низкий отклик в РФ и локальные CDN',
    descEn: 'Low latency in RU and local CDN resolution',
    dnsType: 'udp',
    servers: ['77.88.8.8', '77.88.8.1'],
    bootstrap: [],
  },
  {
    id: 'yandex_doh',
    shortRu: 'Яндекс DoH',
    shortEn: 'Yandex DoH',
    badge: 'HTTPS RU',
    descRu: 'Шифрованный DNS поверх HTTPS с локальными CDN',
    descEn: 'Encrypted DNS over HTTPS with local CDN accuracy',
    dnsType: 'doh',
    servers: ['https://common.dot.dns.yandex.net/dns-query'],
    bootstrap: ['77.88.8.8', '77.88.8.1'],
  },
  {
    id: 'cloudflare_udp',
    shortRu: 'Cloudflare (UDP)',
    shortEn: 'Cloudflare (UDP)',
    badge: '1.1.1.1',
    descRu: 'Быстрый незашифрованный UDP-резолвер Cloudflare 1.1.1.1',
    descEn: 'Fast plain UDP resolver Cloudflare 1.1.1.1',
    dnsType: 'udp',
    servers: ['1.1.1.1', '1.0.0.1'],
    bootstrap: [],
  },
  {
    id: 'cloudflare_doh',
    shortRu: 'Cloudflare DoH',
    shortEn: 'Cloudflare DoH',
    badge: '1.1.1.1',
    descRu: 'Шифрованный глобальный резолвер cloudflare-dns.com',
    descEn: 'Encrypted global DNS resolver (cloudflare-dns.com)',
    dnsType: 'doh',
    servers: ['https://cloudflare-dns.com/dns-query'],
    bootstrap: ['1.1.1.1', '1.0.0.1'],
  },
  {
    id: 'google_doh',
    shortRu: 'Google DoH',
    shortEn: 'Google DoH',
    badge: '8.8.8.8',
    descRu: 'Шифрованный глобальный DNS от Google',
    descEn: 'Encrypted global DNS over HTTPS by Google',
    dnsType: 'doh',
    servers: ['https://dns.google/dns-query'],
    bootstrap: ['8.8.8.8', '8.8.4.4'],
  },
  {
    id: 'adguard_doh',
    shortRu: 'AdGuard DoH',
    shortEn: 'AdGuard DoH',
    badge: 'ADBLOCK',
    descRu: 'Шифрованный DoH с фильтрацией рекламы и трекеров',
    descEn: 'Encrypted DoH with ad and tracker filtering',
    dnsType: 'doh',
    servers: ['https://dns.adguard-dns.com/dns-query'],
    bootstrap: ['94.140.14.14', '94.140.15.15'],
  },
  {
    id: 'quad9_doh',
    shortRu: 'Quad9 DoH',
    shortEn: 'Quad9 DoH',
    badge: '9.9.9.9',
    descRu: 'Шифрованный DNS с проверкой вредоносных доменов',
    descEn: 'Encrypted DNS with malicious domain protection',
    dnsType: 'doh',
    servers: ['https://dns.quad9.net/dns-query'],
    bootstrap: ['9.9.9.9', '149.112.112.112'],
  },
  {
    id: 'custom',
    shortRu: 'Свой DNS',
    shortEn: 'Custom DNS',
    badge: 'CUSTOM',
    descRu: 'Указать собственный адрес UDP / DoH / DoT',
    descEn: 'Enter a custom UDP / DoH / DoT server address',
    dnsType: 'doh',
    servers: [],
    bootstrap: [],
  },
];

const KNOWN_DNS_MAP: Record<
  string,
  { dnsType: 'udp' | 'doh' | 'dot'; servers: string[]; bootstrap: string[] }
> = {
  '1.1.1.1': {
    dnsType: 'doh',
    servers: ['https://cloudflare-dns.com/dns-query'],
    bootstrap: ['1.1.1.1', '1.0.0.1'],
  },
  '1.0.0.1': {
    dnsType: 'doh',
    servers: ['https://cloudflare-dns.com/dns-query'],
    bootstrap: ['1.1.1.1', '1.0.0.1'],
  },
  '8.8.8.8': {
    dnsType: 'doh',
    servers: ['https://dns.google/dns-query'],
    bootstrap: ['8.8.8.8', '8.8.4.4'],
  },
  '9.9.9.9': {
    dnsType: 'doh',
    servers: ['https://dns.quad9.net/dns-query'],
    bootstrap: ['9.9.9.9', '149.112.112.112'],
  },
  '94.140.14.14': {
    dnsType: 'doh',
    servers: ['https://dns.adguard-dns.com/dns-query'],
    bootstrap: ['94.140.14.14', '94.140.15.15'],
  },
  '77.88.8.8': {
    dnsType: 'udp',
    servers: ['77.88.8.8', '77.88.8.1'],
    bootstrap: [],
  },
  '77.88.8.1': {
    dnsType: 'udp',
    servers: ['77.88.8.8', '77.88.8.1'],
    bootstrap: [],
  },
};

export function resolveMeasuredDnsPreset(raw: JsonRecord): DnsBenchmarkMeasurement | null {
  const resultsRaw = Array.isArray(raw.results) ? raw.results : [];
  const reachable = resultsRaw
    .filter((item): item is JsonRecord => Boolean(item && typeof item === 'object'))
    .map((rec) => ({
      server: String(rec.server ?? '').trim(),
      protocol: String(rec.protocol ?? '').trim(),
      latencyMs: typeof rec.latency_ms === 'number' ? rec.latency_ms : Number(rec.latency_ms) || 9999,
      reachable: Boolean(rec.reachable),
    }))
    .filter((item) => item.server && item.reachable)
    .sort((a, b) => a.latencyMs - b.latencyMs);

  const best = reachable[0];
  if (best) {
    const mapped = KNOWN_DNS_MAP[best.server];
    if (mapped) {
      return {
        ...mapped,
        label: best.protocol || best.server,
        latencyMs: best.latencyMs,
      };
    }
    return {
      dnsType: best.protocol.toLowerCase().includes('doh') ? 'doh' : 'udp',
      servers: [best.server],
      bootstrap: [],
      label: best.protocol || best.server,
      latencyMs: best.latencyMs,
    };
  }

  const recommended = typeof raw.recommended === 'string' ? raw.recommended.trim() : '';
  if (recommended) {
    const mapped = KNOWN_DNS_MAP[recommended];
    if (mapped) {
      return { ...mapped, label: recommended, latencyMs: 0 };
    }
  }
  return null;
}

export const WIZARD_QUICK_PRESETS: WizardQuickPreset[] = [
  {
    id: 'ru_all_in_one',
    titleRu: 'РФ: Всё включено (Рекомендуется)',
    titleEn: 'Russia: All-in-One (Recommended)',
    badgeRu: 'РЕКОМЕНДУЕТСЯ',
    badgeEn: 'RECOMMENDED',
    descRu:
      'YouTube, Discord, Telegram, ИИ-сервисы, соцсети, Spotify и базовый список РФ через подписку с автовыбором узла (URLTest). Банки РФ, госпорталы и игры идут напрямую.',
    descEn:
      'YouTube, Discord, Telegram, AI services, social networks, Spotify & base RU list via subscription with URLTest. RU banks, gov portals & games go direct.',
    requiresConnection: true,
    defaultSectionName: 'Main',
    presetIds: ['youtube', 'discord', 'telegram', 'ru_geoblock', 'ai'],
    individualLists: ['meta', 'twitter', 'spotify'],
    enableDirectGamesBypass: true,
    directBypassLists: ['ru_whitelist', 'ru_only_inside', 'steam', 'riot', 'epicgames'],
    enableAdBlockSection: false,
    globalDnsPreset: 'yandex_doh',
    enableAutoUrlTest: true,
    tagsRu: ['YouTube + Discord + TG', 'ИИ-сервисы', 'Банки РФ и Steam напрямую', 'URLTest'],
    tagsEn: ['YouTube + Discord + TG', 'AI Services', 'RU Banks & Steam Direct', 'URLTest'],
  },
  {
    id: 'ru_essential',
    titleRu: 'РФ: Базовая маршрутизация + ИИ',
    titleEn: 'Russia: Essential Routing + AI',
    badgeRu: 'БАЗОВЫЙ',
    badgeEn: 'ESSENTIAL',
    descRu:
      'Компактный профиль в 1 секцию: YouTube, Discord, Telegram, базовый список РФ и нейросети. Остальной трафик идёт напрямую.',
    descEn:
      'Single-section lightweight setup: YouTube, Discord, Telegram, base RU list and AI services. Everything else goes direct.',
    requiresConnection: true,
    defaultSectionName: 'Main',
    presetIds: ['youtube', 'discord', 'telegram', 'ru_geoblock', 'ai'],
    individualLists: [],
    enableDirectGamesBypass: false,
    directBypassLists: [],
    enableAdBlockSection: false,
    globalDnsPreset: 'keep',
    enableAutoUrlTest: true,
    tagsRu: ['YouTube + Discord + TG', 'Базовый список + ИИ', '1 секция'],
    tagsEn: ['YouTube + Discord + TG', 'Base List + AI', 'Single section'],
  },
  {
    id: 'ru_max_adblock',
    titleRu: 'РФ: Полный профиль + Антиреклама',
    titleEn: 'Russia: Full Profile + AdBlock',
    badgeRu: 'ПОЛНЫЙ + ADBLOCK',
    badgeEn: 'FULL + ADBLOCK',
    descRu:
      'Расширенные списки РФ, Antifilter, Re:filter, YouTube, Discord, Telegram, ИИ, соцсети, стриминги и фильтрация рекламы HaGeZi Pro.',
    descEn:
      'Extended RU/Antifilter/Re:filter lists, YouTube, Discord, Telegram, AI, social & streaming plus HaGeZi Pro AdBlock.',
    requiresConnection: true,
    defaultSectionName: 'Main',
    presetIds: [
      'youtube',
      'discord',
      'telegram',
      'ru_geoblock',
      'antifilter_refilter',
      'ai',
      'social',
      'streaming',
    ],
    individualLists: ['github', 'docker'],
    enableDirectGamesBypass: true,
    directBypassLists: ['ru_whitelist', 'ru_only_inside', 'steam', 'riot', 'epicgames'],
    enableAdBlockSection: true,
    globalDnsPreset: 'yandex_doh',
    enableAutoUrlTest: true,
    tagsRu: ['Расширенные списки', 'ИИ + Соцсети + Стримы', 'HaGeZi Pro'],
    tagsEn: ['Extended lists', 'AI + Social + Streaming', 'HaGeZi Pro'],
  },
  {
    id: 'gaming_stream',
    titleRu: 'Гейминг, Discord, YouTube и стримы',
    titleEn: 'Gaming, Discord, YouTube & Streaming',
    badgeRu: 'ИГРЫ',
    badgeEn: 'GAMING',
    descRu:
      'Discord, YouTube, Twitch, Roblox, Supercell, EA и FACEIT через прокси; Steam, Riot, Epic Games и Tarkov напрямую.',
    descEn:
      'Discord, YouTube, Twitch, Roblox, Supercell, EA & FACEIT via proxy; Steam, Riot, Epic Games & Tarkov direct.',
    requiresConnection: true,
    defaultSectionName: 'Main',
    presetIds: ['youtube', 'discord', 'gaming', 'ru_geoblock', 'ai'],
    individualLists: ['twitch', 'twitch_ads'],
    enableDirectGamesBypass: true,
    directBypassLists: ['steam', 'riot', 'epicgames', 'escapefromtarkov', 'ru_whitelist', 'ru_only_inside'],
    enableAdBlockSection: false,
    globalDnsPreset: 'yandex_udp',
    enableAutoUrlTest: true,
    tagsRu: ['Discord + YouTube + Twitch', 'Steam / Riot / Tarkov напрямую'],
    tagsEn: ['Discord + YouTube + Twitch', 'Steam / Riot / Tarkov Direct'],
  },
  {
    id: 'desync_no_vpn',
    titleRu: 'Без подписки: Десинхронизация пакетов (YouTube + Discord)',
    titleEn: 'No Subscription: Packet Desync (YouTube + Discord)',
    badgeRu: 'БЕЗ ПРОКСИ',
    badgeEn: 'NO PROXY',
    descRu:
      'Работает без внешнего сервера: включает адаптивную фрагментацию и десинхронизацию пакетов Tachyon Core Desync для YouTube и Discord.',
    descEn:
      'Works without an external proxy: enables adaptive packet fragmentation and desynchronization in Tachyon Core Desync for YouTube and Discord.',
    requiresConnection: false,
    defaultSectionName: 'Youtube',
    presetIds: ['youtube', 'discord'],
    individualLists: ['russia_inside'],
    enableDirectGamesBypass: false,
    directBypassLists: [],
    enableAdBlockSection: false,
    globalDnsPreset: 'yandex_doh',
    enableAutoUrlTest: false,
    tagsRu: ['Без подписки', 'Tachyon Core Desync', 'YouTube + Discord'],
    tagsEn: ['No subscription', 'Tachyon Core Desync', 'YouTube + Discord'],
  },
];

export const CUSTOM_PROTO_LIST: CustomProtoOption[] = [
  { id: 'anytls', labelRu: 'AnyTLS (TLS Padding Scheme)', labelEn: 'AnyTLS (TLS Padding Scheme)', defaultPort: '443' },
  { id: 'naive', labelRu: 'NaiveProxy (HTTPS / HTTP/3 QUIC)', labelEn: 'NaiveProxy (HTTPS / HTTP/3 QUIC)', defaultPort: '443' },
  { id: 'mieru', labelRu: 'Mieru (TCP / UDP Multiplexed)', labelEn: 'Mieru (TCP / UDP Multiplexed)', defaultPort: '2012-2022' },
  { id: 'snell', labelRu: 'Snell (v4–v6 + Obfs)', labelEn: 'Snell (v4–v6 + Obfs)', defaultPort: '443' },
  { id: 'masque', labelRu: 'MASQUE (HTTP/3 QUIC IP/UDP)', labelEn: 'MASQUE (HTTP/3 QUIC IP/UDP)', defaultPort: '443' },
  { id: 'trusttunnel', labelRu: 'TrustTunnel (HTTP/2 & HTTP/3)', labelEn: 'TrustTunnel (HTTP/2 & HTTP/3)', defaultPort: '443' },
  { id: 'tewfai', labelRu: 'TewFai (ML-KEM + Shaper)', labelEn: 'TewFai (ML-KEM + Shaper)', defaultPort: '8443' },
  { id: 'csqtt', labelRu: 'CSQTT / WDTT v3 (UDP / WebRTC)', labelEn: 'CSQTT / WDTT v3 (UDP / WebRTC)', defaultPort: '46000' },
  { id: 'shadowtls', labelRu: 'ShadowTLS v3', labelEn: 'ShadowTLS v3', defaultPort: '443' },
  { id: 'openconnect', labelRu: 'OpenConnect (SSL VPN)', labelEn: 'OpenConnect (SSL VPN)', defaultPort: '443' },
  { id: 'openvpn', labelRu: 'OpenVPN (.ovpn)', labelEn: 'OpenVPN (.ovpn)', defaultPort: '1194' },
  { id: 'tailscale', labelRu: 'Tailscale Mesh VPN', labelEn: 'Tailscale Mesh VPN' },
  { id: 'tor', labelRu: 'Tor Network (SOCKS5)', labelEn: 'Tor Network (SOCKS5)', defaultPort: '9050' },
  { id: 'interface', labelRu: 'Сетевой интерфейс роутера (wg0 / awg0 / tun0)', labelEn: 'Router Interface (wg0 / awg0 / tun0)' },
  { id: 'outbound_json', labelRu: 'Собственный JSON-аутбаунд (Tachyon Core)', labelEn: 'Custom JSON Outbound (Tachyon Core)' },
];

export const OUTBOUND_METHODS: OutboundMethodOption[] = [
  {
    id: 'subscription',
    titleRu: 'Подписка (URL)',
    titleEn: 'Subscription (URL)',
    descRu: 'Ссылка https://... от провайдера с автозагрузкой и обновлением узлов по расписанию',
    descEn: 'HTTPS subscription link that imports and refreshes nodes automatically',
    badge: 'AUTO POOL',
  },
  {
    id: 'proxy_links',
    titleRu: 'Ключи и ссылки (VLESS, HY2, TUIC, SS...)',
    titleEn: 'Share Links (VLESS, HY2, TUIC, SS...)',
    descRu: 'Одна или несколько ссылок vless://, hysteria2://, tuic://, trojan://, vmess://, ss://, anytls:// и др.',
    descEn: 'One or more vless://, hysteria2://, tuic://, trojan://, vmess://, ss://, anytls:// links',
    badge: 'MULTI-LINK',
  },
  {
    id: 'amnezia_config',
    titleRu: 'Amnezia / WireGuard (vpn:// или .conf)',
    titleEn: 'Amnezia / WireGuard (vpn:// or .conf)',
    descRu: 'Ссылка vpn:// из приложения Amnezia или конфигурационный файл .conf',
    descEn: 'Paste a vpn:// link or upload a .conf tunnel file',
    badge: 'AWG / WG',
  },
  {
    id: 'desync',
    titleRu: 'Десинхронизация пакетов (Tachyon Core Desync)',
    titleEn: 'Packet Desync (Tachyon Core Desync)',
    descRu: 'Встроенная фрагментация и десинхронизация пакетов без внешнего прокси-сервера',
    descEn: 'Built-in packet fragmentation and desynchronization without an external proxy',
    badge: 'DESYNC',
  },
  {
    id: 'warp',
    titleRu: 'Cloudflare WARP',
    titleEn: 'Cloudflare WARP',
    descRu: 'Встроенный туннель Cloudflare с регистрацией ключей в 1 клик',
    descEn: 'Built-in Cloudflare tunnel with 1-click key registration',
    badge: 'TUNNEL',
  },
  /* @tachyon-full-only:start */
  {
    id: 'warp_auto',
    titleRu: 'Cloudflare WARP Auto',
    titleEn: 'Cloudflare WARP Auto',
    descRu: 'Управляемый пул WARP-слотов с автоподбором эндпоинтов и проверкой сервисов',
    descEn: 'Managed WARP slot pool with endpoint scanning and service checks',
    badge: 'AUTO WARP',
    fullOnly: true,
  },
  /* @tachyon-full-only:end */
  {
    id: 'fptn',
    titleRu: 'FPTN VPN (Токен доступа)',
    titleEn: 'FPTN VPN (Access Token)',
    descRu: 'Подключение по токену fptn:// или fptnb:// с декодированием серверов',
    descEn: 'Connect using an fptn:// or fptnb:// token with server decoding',
    badge: 'FPTN',
  },
  {
    id: 'amnezia_premium',
    titleRu: 'Amnezia Premium (Ключ vpn://)',
    titleEn: 'Amnezia Premium (vpn:// Key)',
    descRu: 'Проверка ключа, выбор до 3 стран и профили AWG / VLESS без массового опроса',
    descEn: 'Key inspection and 1-3 country selection with AWG / VLESS profiles',
    badge: 'PREMIUM',
  },
  {
    id: 'custom_proto',
    titleRu: 'Другой протокол / Интерфейс',
    titleEn: 'Other Protocol / Interface',
    descRu: 'AnyTLS, NaiveProxy, Mieru, Snell, MASQUE, TrustTunnel, TewFai, OpenVPN, Tor или интерфейс',
    descEn: 'AnyTLS, NaiveProxy, Mieru, Snell, MASQUE, TrustTunnel, TewFai, OpenVPN, Tor or interface',
    badge: 'PROTOS',
  },
];

export function getOutboundMethods(warpAutoEnabled: boolean): OutboundMethodOption[] {
  return OUTBOUND_METHODS.filter((m) => !m.fullOnly || warpAutoEnabled);
}

const CYRILLIC_MAP: Record<string, string> = {
  а: 'a',
  б: 'b',
  в: 'v',
  г: 'g',
  д: 'd',
  е: 'e',
  ё: 'yo',
  ж: 'zh',
  з: 'z',
  и: 'i',
  й: 'y',
  к: 'k',
  л: 'l',
  м: 'm',
  н: 'n',
  о: 'o',
  п: 'p',
  р: 'r',
  с: 's',
  т: 't',
  у: 'u',
  ф: 'f',
  х: 'kh',
  ц: 'ts',
  ч: 'ch',
  ш: 'sh',
  щ: 'shch',
  ъ: '',
  ы: 'y',
  ь: '',
  э: 'e',
  ю: 'yu',
  я: 'ya',
};

export function sanitizeId(raw: string, prefix: string): string {
  const lower = String(raw || '').toLowerCase().trim();
  let translit = '';
  for (const ch of lower) {
    translit += CYRILLIC_MAP[ch] ?? ch;
  }
  const slug = translit
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '')
    .slice(0, 32);
  return slug ? `${prefix}_${slug}` : `${prefix}_${Date.now().toString(36)}`;
}

export function compactVpnUri(raw: string): string {
  return String(raw || '').replace(/\s+/g, '').trim();
}

export function expandPresetListKeys(presetIds: string[], individualLists: string[]): string[] {
  const out = new Set<string>();
  for (const pid of presetIds) {
    const preset = TRAFFIC_PRESETS.find((p) => p.id === pid);
    if (!preset) continue;
    for (const key of preset.lists) out.add(key);
  }
  for (const key of individualLists) {
    if (key.trim()) out.add(key.trim());
  }
  return Array.from(out);
}

export function buildTrsUrls(keys: string[]): string[] {
  return Array.from(
    new Set(
      keys
        .map((k) => k.trim())
        .filter(Boolean)
        .map((k) => buildTrsUrl(k)),
    ),
  );
}

export function createInitialWizardDraft(existingSections: WizardSectionRef[]): WizardDraft {
  const firstPreset = WIZARD_QUICK_PRESETS[0];
  return {
    step: 1,
    selectedQuickPresetId: firstPreset.id,
    quickInputText: '',
    method: 'subscription',
    connName: '',

    subUrl: '',
    proxyLinksText: '',
    amneziaText: '',

    amneziaPremiumKey: '',
    amneziaPremiumEndpoint: '',
    amneziaPremiumPublicKey: '',
    amneziaPremiumProtocol: 'auto',
    amneziaPremiumCountries: [],
    amneziaPremiumMeta: null,

    warpPrivateKey: '',
    warpPeerPublicKey: '',
    warpLocalAddress: '172.16.0.2',
    warpIpv6: '',
    warpServer: 'engage.cloudflareclient.com',
    warpServerPort: '2408',
    warpReserved: '',
    warpMtu: 1280,
    warpDeviceId: '',
    warpAwgVersion: '2.0',
    warpAwgOptions: {},

    warpAutoProtocol: 'auto',
    warpAutoCount: 3,
    warpAutoServices: [],
    warpAutoMatchMode: 'all',

    fptnToken: '',
    fptnSni: '',
    fptnBypassMethod: 'obfuscation',
    fptnPreferredServer: '',

    desyncPreset: 'auto',
    desyncFakeSni: '',
    desyncMode: 'fake_split',
    desyncFooling: '',
    desyncQuicFake: true,

    customProto: 'anytls',
    customServer: '',
    customPort: '443',
    customUsername: '',
    customPassword: '',
    customSni: '',
    customInterfaceName: '',
    customJson: '',
    customMasqueUri: '',
    customOpenconnectProtocol: 'anyconnect',
    customOpenvpnConfig: '',

    targetMode: existingSections.length > 0 ? 'existing' : 'new',
    targetExistingSection: existingSections[0]?.id ?? '',
    appendListsToExisting: true,
    newSectionName: firstPreset.defaultSectionName,
    selectedLists: expandPresetListKeys(firstPreset.presetIds, firstPreset.individualLists),
    customDomainsText: '',
    enableAutoUrlTest: firstPreset.enableAutoUrlTest,
    enableDirectBypass: firstPreset.enableDirectGamesBypass,
    directBypassLists: [...firstPreset.directBypassLists],
    enableAdBlockSection: firstPreset.enableAdBlockSection,
    globalDnsPreset: firstPreset.globalDnsPreset,
    autotuneDnsType: '',
    autotuneDnsServers: [],
    autotuneDnsBootstrap: [],
    customGlobalDnsType: 'doh',
    customGlobalDnsServer: '',
    enableDnsDetour: false,
    ipv6Mode: 'auto',
  };
}

export function detectQuickConnectionInput(rawText: string): QuickConnectionDetection {
  const trimmed = String(rawText || '').trim();
  if (!trimmed) {
    return {
      valid: false,
      method: 'subscription',
      count: 0,
      summaryRu: 'Вставьте ссылку https://..., ключи vless://, hy2://, tuic://, trojan://, ss://, fptn:// или vpn://',
      summaryEn: 'Paste an https:// URL or vless://, hy2://, tuic://, trojan://, ss://, fptn://, vpn:// links',
    };
  }

  const lines = trimmed
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean);
  const firstLine = lines[0] ?? '';

  if (/^fptnb?:\/\//i.test(firstLine)) {
    return {
      valid: true,
      method: 'fptn',
      count: 1,
      summaryRu: 'Распознан токен доступа FPTN VPN',
      summaryEn: 'FPTN VPN access token detected',
    };
  }

  if (/^vpn:\/\//i.test(firstLine)) {
    const looksPremium = /api_endpoint|api_key|cloud_api_key|amnezia-premium|auth_data/i.test(trimmed);
    if (looksPremium) {
      return {
        valid: true,
        method: 'amnezia_premium',
        count: 1,
        summaryRu: 'Распознан ключ подписки Amnezia Premium (vpn://)',
        summaryEn: 'Amnezia Premium subscription key (vpn://) detected',
      };
    }
    return {
      valid: true,
      method: 'amnezia_config',
      count: lines.filter((l) => /^vpn:\/\//i.test(l)).length || 1,
      summaryRu: 'Распознана конфигурация AmneziaWG / WireGuard',
      summaryEn: 'AmneziaWG / WireGuard configuration detected',
    };
  }

  if (/\[Interface\]/i.test(trimmed) || /\[Peer\]/i.test(trimmed)) {
    return {
      valid: true,
      method: 'amnezia_config',
      count: 1,
      summaryRu: 'Распознана конфигурация AmneziaWG / WireGuard (.conf)',
      summaryEn: 'AmneziaWG / WireGuard (.conf) configuration detected',
    };
  }

  const shareLinkRegex =
    /^(vless|vmess|trojan|ss|ssr|hysteria2|hy2|tuic|anytls|naive\+https|naive\+quic|naive|mierus?|snell|masque|trusttunnel|tewfai|csqtt|wdtt|qwdtt|socks5?|socks):\/\//i;
  const matchedLinks = lines.filter((l) => shareLinkRegex.test(l));
  if (matchedLinks.length > 0) {
    return {
      valid: true,
      method: 'proxy_links',
      count: matchedLinks.length,
      summaryRu: `Распознано прокси-ссылок: ${matchedLinks.length}`,
      summaryEn: `Proxy share links detected: ${matchedLinks.length}`,
    };
  }

  if (/^(https?:\/\/|(happ:\/\/)?crypt([2-5])?\/)\S+/i.test(firstLine)) {
    return {
      valid: true,
      method: 'subscription',
      count: 1,
      summaryRu: 'Распознана ссылка на подписку (URL)',
      summaryEn: 'Subscription URL detected',
    };
  }

  return {
    valid: false,
    method: 'subscription',
    count: 0,
    summaryRu: 'Формат не распознан — укажите ссылку https://... или ключи vless://, hy2://, tuic://, trojan://, ss://, vpn://',
    summaryEn: 'Unrecognized format — enter an https:// URL or vless://, hy2://, tuic://, trojan://, ss://, vpn:// links',
  };
}

export function applyQuickPresetToDraft(
  draft: WizardDraft,
  presetId: string,
  existingSections: WizardSectionRef[],
): WizardDraft {
  const preset =
    WIZARD_QUICK_PRESETS.find((p) => p.id === presetId) ?? WIZARD_QUICK_PRESETS[0];
  const match = existingSections.find(
    (s) =>
      s.id.toLowerCase() === preset.defaultSectionName.toLowerCase() ||
      s.label.toLowerCase() === preset.defaultSectionName.toLowerCase(),
  );
  return {
    ...draft,
    selectedQuickPresetId: preset.id,
    selectedLists: expandPresetListKeys(preset.presetIds, preset.individualLists),
    enableDirectBypass: preset.enableDirectGamesBypass,
    directBypassLists: [...preset.directBypassLists],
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
    return {
      ok: true,
      detection,
      next: {
        ...draft,
        method: 'desync',
        desyncPreset: 'auto',
        connName: draft.connName.trim() || 'Tachyon Desync',
      },
    };
  }

  if (!detection.valid) {
    return { ok: false, detection, next: draft };
  }

  const next: WizardDraft = { ...draft, method: detection.method };
  if (detection.method === 'subscription') {
    next.subUrl = trimmed.split(/\r?\n/)[0].trim();
    if (!next.connName.trim()) next.connName = 'Main Subscription';
  } else if (detection.method === 'proxy_links') {
    next.proxyLinksText = trimmed;
    if (!next.connName.trim()) next.connName = 'Proxy Nodes';
  } else if (detection.method === 'amnezia_config') {
    next.amneziaText = trimmed;
    if (!next.connName.trim()) next.connName = 'AmneziaWG';
  } else if (detection.method === 'amnezia_premium') {
    next.amneziaPremiumKey = compactVpnUri(trimmed);
    if (!next.connName.trim()) next.connName = 'Amnezia Premium';
  } else if (detection.method === 'fptn') {
    next.fptnToken = trimmed.split(/\r?\n/)[0].trim();
    if (!next.connName.trim()) next.connName = 'FPTN VPN';
  }
  return { ok: true, detection, next };
}

export function applyGeneratedWarpToDraft(draft: WizardDraft, data: JsonRecord): WizardDraft {
  let warpServer = draft.warpServer;
  let warpServerPort = draft.warpServerPort;

  if (typeof data.server_address === 'string' && data.server_address.trim()) {
    warpServer = data.server_address.trim();
  } else if (typeof data.server === 'string' && data.server.trim()) {
    warpServer = data.server.trim();
  }
  if (data.server_port !== undefined && data.server_port !== null && String(data.server_port).trim()) {
    warpServerPort = String(data.server_port).trim();
  }
  if (typeof data.endpoint === 'string' && data.endpoint.trim()) {
    const match = data.endpoint.trim().match(/^\[?([^\]]+)\]?:(\d+)$/);
    if (match) {
      warpServer = match[1];
      warpServerPort = match[2];
    }
  }

  let reserved = draft.warpReserved;
  if (Array.isArray(data.reserved)) {
    reserved = data.reserved.map((v) => String(v)).join(',');
  } else if (typeof data.reserved === 'string' && data.reserved.trim()) {
    reserved = data.reserved.trim();
  }

  const awgOptions: Record<string, string> = { ...draft.warpAwgOptions };
  const awgKeys = [
    'awg_jc',
    'awg_jmin',
    'awg_jmax',
    'awg_s1',
    'awg_s2',
    'awg_s3',
    'awg_s4',
    'awg_h1',
    'awg_h2',
    'awg_h3',
    'awg_h4',
    'awg_i1',
    'awg_i2',
    'awg_i3',
    'awg_i4',
    'awg_i5',
  ];
  for (const key of awgKeys) {
    if (data[key] !== undefined && data[key] !== null && String(data[key]) !== '') {
      awgOptions[key] = String(data[key]);
    }
  }

  return {
    ...draft,
    warpPrivateKey: typeof data.private_key === 'string' ? data.private_key : draft.warpPrivateKey,
    warpPeerPublicKey:
      typeof data.peer_public_key === 'string'
        ? data.peer_public_key
        : typeof data.public_key === 'string'
          ? data.public_key
          : draft.warpPeerPublicKey,
    warpLocalAddress:
      typeof data.local_address === 'string'
        ? data.local_address
        : typeof data.ipv4 === 'string'
          ? data.ipv4
          : draft.warpLocalAddress,
    warpIpv6:
      typeof data.ipv6_address === 'string'
        ? data.ipv6_address
        : typeof data.ipv6 === 'string'
          ? data.ipv6
          : draft.warpIpv6,
    warpServer,
    warpServerPort,
    warpReserved: reserved,
    warpMtu: typeof data.mtu === 'number' && data.mtu > 0 ? data.mtu : draft.warpMtu,
    warpDeviceId: typeof data.device_id === 'string' ? data.device_id : draft.warpDeviceId,
    warpAwgVersion:
      typeof data.awg_version === 'string' && data.awg_version.trim()
        ? data.awg_version.trim()
        : draft.warpAwgVersion,
    warpAwgOptions: awgOptions,
  };
}

export function getPreviewInputText(draft: WizardDraft): string {
  if (draft.method === 'subscription') return draft.subUrl.trim();
  if (draft.method === 'proxy_links') return draft.proxyLinksText.trim();
  if (draft.method === 'amnezia_config') return draft.amneziaText.trim();
  if (draft.method === 'amnezia_premium') return compactVpnUri(draft.amneziaPremiumKey);
  if (draft.method === 'fptn') return draft.fptnToken.trim();
  return '';
}

export function buildWizardPreviewPayload(rawInput: string): { input: string } {
  return { input: rawInput.trim() };
}

export function parsePreviewResponse(raw: JsonRecord): WizardPreviewResult {
  const countriesRaw = Array.isArray(raw.countries) ? raw.countries : [];
  const protocolsRaw = Array.isArray(raw.protocols) ? raw.protocols : [];
  const nodesRaw = Array.isArray(raw.nodes) ? raw.nodes : [];

  const countries: WizardPreviewCountry[] = countriesRaw
    .filter((item): item is JsonRecord => Boolean(item && typeof item === 'object'))
    .map((item) => ({
      code: String(item.code ?? 'UN').toUpperCase(),
      count: typeof item.count === 'number' ? item.count : Number(item.count) || 0,
    }));

  const protocols: WizardPreviewProtocol[] = protocolsRaw
    .filter((item): item is JsonRecord => Boolean(item && typeof item === 'object'))
    .map((item) => ({
      proto: String(item.proto ?? 'unknown').toLowerCase(),
      count: typeof item.count === 'number' ? item.count : Number(item.count) || 0,
    }));

  const nodes = nodesRaw.filter(
    (item): item is JsonRecord => Boolean(item && typeof item === 'object'),
  );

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
    countries,
    protocols,
    nodes,
  };
}

export function resolveWizardSourceType(draft: WizardDraft): string {
  if (draft.method === 'custom_proto') return draft.customProto || 'anytls';
  return draft.method;
}

export function resolveWizardSourceName(draft: WizardDraft): string {
  const custom = draft.connName.trim();
  if (custom) return custom;
  if (draft.targetMode === 'new' && draft.newSectionName.trim()) {
    return draft.newSectionName.trim();
  }
  switch (draft.method) {
    case 'subscription':
      return 'Subscription';
    case 'proxy_links':
      return 'Proxy Nodes';
    case 'amnezia_config':
      return 'AmneziaWG';
    case 'amnezia_premium':
      return 'Amnezia Premium';
    case 'warp':
      return 'Cloudflare WARP';
    /* @tachyon-full-only:start */
    case 'warp_auto':
      return 'Cloudflare WARP Auto';
    /* @tachyon-full-only:end */
    case 'fptn':
      return 'FPTN VPN';
    case 'desync':
      return 'Tachyon Desync';
    case 'custom_proto':
      return (draft.customProto || 'custom').toUpperCase();
    default:
      return 'Connection';
  }
}

export function canMethodUseUrlTest(method: WizardMethodId): boolean {
  /* @tachyon-full-only:start */
  if (method === 'warp_auto') return true;
  /* @tachyon-full-only:end */
  return (
    method === 'subscription' ||
    method === 'amnezia_premium' ||
    method === 'proxy_links' ||
    method === 'amnezia_config'
  );
}

function resolveSectionConnectionType(sourceType: string): string {
  if (sourceType === 'desync') return 'desync';
  if (sourceType === 'warp') return 'warp';
  /* @tachyon-full-only:start */
  if (sourceType === 'warp_auto') return 'warp';
  /* @tachyon-full-only:end */
  if (sourceType === 'amnezia_config' || sourceType === 'awg' || sourceType === 'wireguard') {
    return 'awg';
  }
  if (sourceType === 'fptn') return 'fptn';
  if (sourceType === 'tailscale') return 'tailscale';
  if (sourceType === 'openvpn') return 'openvpn';
  if (sourceType === 'openconnect') return 'openconnect';
  if (sourceType === 'tewfai') return 'tewfai';
  return 'proxy';
}

function mergeUniqueStrings(base: unknown, extra: string[]): string[] {
  return Array.from(new Set([...parseStringList(base), ...extra.map((v) => v.trim()).filter(Boolean)]));
}

function parseOptionalU16(raw: string | undefined): number {
  const n = Number(raw ?? '');
  return Number.isFinite(n) && n >= 0 ? Math.round(n) : 0;
}

export function buildWizardSourceId(
  draft: WizardDraft,
  existingIds?: Iterable<string>,
): string {
  const taken = new Set(existingIds ? Array.from(existingIds, (x) => x.trim()).filter(Boolean) : []);
  const base =
    draft.method === 'warp' && draft.warpDeviceId
      ? 'warp_cf'
      : sanitizeId(resolveWizardSourceName(draft), 'src');
  if (!taken.has(base)) return base;
  let i = 2;
  while (taken.has(`${base}_${i}`)) i++;
  return `${base}_${i}`;
}

export function buildWizardStorePayload(
  baseStore: StoreSnapshot,
  draft: WizardDraft,
  preview: WizardPreviewResult | null,
): StoreSnapshot {
  const cloned = JSON.parse(JSON.stringify(baseStore ?? {})) as StoreSnapshot;
  const settings: JsonRecord = { ...(cloned.settings ?? {}) };
  const sources = Array.isArray(cloned.outbound_sources)
    ? [...(cloned.outbound_sources as JsonRecord[])]
    : [];
  const sections = Array.isArray(cloned.sections)
    ? [...(cloned.sections as JsonRecord[])]
    : [];
  const balancers = Array.isArray(cloned.balancers)
    ? [...(cloned.balancers as JsonRecord[])]
    : [];

  const sourceType = resolveWizardSourceType(draft);
  const sourceName = resolveWizardSourceName(draft);
  const existingSourceIds = sources.map((s) => String(s.id ?? ''));
  const sourceId = buildWizardSourceId(draft, existingSourceIds);

  const source: JsonRecord = {
    id: sourceId,
    enabled: true,
    name: sourceName,
    source_type: sourceType,
  };

  if (sourceType === 'subscription') {
    const cleanUrl = draft.subUrl.trim();
    source.subscription_urls = cleanUrl ? [cleanUrl] : [];
    source.subscription_update_interval = draft.subUpdateInterval || '6h';
    if (draft.subAutoUpdate !== undefined) {
      source.subscription_update_enabled = draft.subAutoUpdate;
    }
    if (draft.subPrefixNodes?.trim()) {
      source.node_prefix = draft.subPrefixNodes.trim();
    }
    if (preview && preview.nodes.length > 0) {
      source.cached_nodes = preview.nodes;
      if (preview.title) source.sub_title = preview.title;
      source.sub_upload_bytes = preview.uploadBytes;
      source.sub_download_bytes = preview.downloadBytes;
      source.sub_total_bytes = preview.totalBytes;
      source.sub_expire_unix = preview.expireUnix;
    }
  } else if (sourceType === 'proxy_links') {
    source.proxy_links = parseLineList(draft.proxyLinksText);
    if (preview && preview.nodes.length > 0) {
      source.cached_nodes = preview.nodes;
    }
  } else if (sourceType === 'amnezia_config') {
    const trimmed = draft.amneziaText.trim();
    if (/\[Interface\]/i.test(trimmed)) {
      source.amnezia_conf_text = trimmed;
    } else {
      source.amnezia_configs = parseLineList(trimmed).map(compactVpnUri);
    }
    if (preview && preview.nodes.length > 0) {
      source.cached_nodes = preview.nodes;
    }
  } else if (sourceType === 'amnezia_premium') {
    source.amnezia_premium_key = compactVpnUri(draft.amneziaPremiumKey);
    source.amnezia_premium_endpoint = draft.amneziaPremiumEndpoint.trim();
    source.amnezia_premium_public_key = draft.amneziaPremiumPublicKey.trim();
    source.amnezia_premium_protocol = draft.amneziaPremiumProtocol || 'auto';
    source.amnezia_premium_countries = Array.from(
      new Set(draft.amneziaPremiumCountries.map((c) => c.trim().toUpperCase()).filter(Boolean)),
    ).slice(0, MAX_AMNEZIA_COUNTRIES);
    if (draft.amneziaPremiumMeta) {
      source.amnezia_premium_meta = draft.amneziaPremiumMeta;
    }
  } else if (sourceType === 'warp') {
    source.warp_device_id = draft.warpDeviceId;
    source.warp_private_key = draft.warpPrivateKey.trim();
    source.warp_peer_public_key = draft.warpPeerPublicKey.trim();
    source.warp_local_address = draft.warpLocalAddress.trim();
    source.warp_ipv4 = draft.warpLocalAddress.trim();
    source.warp_ipv6 = draft.warpIpv6.trim();
    source.warp_server = draft.warpServer.trim();
    source.warp_server_port = parseOptionalU16(draft.warpServerPort) || 2408;
    source.warp_reserved = draft.warpReserved.trim();
    source.warp_mtu = draft.warpMtu || 1280;
    if (draft.warpFakePackets?.trim()) source.warp_fake_packets = draft.warpFakePackets.trim();
    source.wg_private_key = draft.warpPrivateKey.trim();
    source.wg_peer_public_key = draft.warpPeerPublicKey.trim();
    source.wg_local_address = draft.warpLocalAddress.trim();
    source.wg_endpoint = `${draft.warpServer.trim()}:${parseOptionalU16(draft.warpServerPort) || 2408}`;
    source.wg_reserved = draft.warpReserved.trim();
    source.wg_mtu = draft.warpMtu || 1280;
    source.awg_version = draft.warpAwgVersion || '2.0';
    for (const [k, v] of Object.entries(draft.warpAwgOptions)) {
      if (k === 'awg_jc' || k === 'awg_jmin' || k === 'awg_jmax' || k === 'awg_s1' || k === 'awg_s2' || k === 'awg_s3' || k === 'awg_s4') {
        source[k] = parseOptionalU16(v);
      } else {
        source[k] = v;
      }
    }
  /* @tachyon-full-only:start */
  } else if (sourceType === 'warp_auto') {
    source.warp_auto_protocol = draft.warpAutoProtocol || 'auto';
    source.warp_auto_count = Math.max(1, Math.min(8, draft.warpAutoCount || 3));
    source.warp_auto_services = draft.warpAutoServices;
    source.warp_auto_match_mode = draft.warpAutoMatchMode || 'all';
  /* @tachyon-full-only:end */
  } else if (sourceType === 'fptn') {
    source.fptn_access_token = draft.fptnToken.trim();
    source.fptn_sni = draft.fptnSni.trim();
    source.fptn_bypass_method = draft.fptnBypassMethod || 'obfuscation';
    source.fptn_preferred_server = draft.fptnPreferredServer.trim();
  } else if (sourceType === 'desync') {
    source.desync_preset = draft.desyncPreset || 'auto';
    source.desync_auto_tune = draft.desyncPreset === 'auto';
    source.desync_fake_sni = draft.desyncFakeSni.trim();
    source.desync_mode = draft.desyncMode || 'fake_split';
    source.desync_fooling = draft.desyncFooling.trim();
    source.desync_quic_fake = draft.desyncQuicFake;
    if (draft.desyncTtl !== undefined) source.desync_ttl = draft.desyncTtl;
    if (draft.desyncRepeats !== undefined) source.desync_repeats = draft.desyncRepeats;
    if (draft.desyncSplitPos?.trim()) source.desync_split_pos = draft.desyncSplitPos.trim();
    if (draft.desyncTlsrecFirst !== undefined) source.desync_tlsrec_first = draft.desyncTlsrecFirst;
    if (draft.desyncSeqovl !== undefined) source.desync_seqovl = draft.desyncSeqovl;
  } else if (draft.method === 'custom_proto') {
    source.server = draft.customServer.trim();
    source.server_port = parseOptionalU16(draft.customPort);
    source.username = draft.customUsername.trim();
    source.password = draft.customPassword;
    source.sni = draft.customSni.trim();
    source.tls_sni = draft.customSni.trim();
    if (draft.customExtra) {
      const listKeys = new Set(['anytls_alpn', 'csqtt_hashes', 'tor_bridges']);
      for (const [k, v] of Object.entries(draft.customExtra)) {
        if (v === '' || v === undefined) continue;
        if (listKeys.has(k)) {
          source[k] = Array.isArray(v)
            ? v.map((x) => String(x).trim()).filter(Boolean)
            : String(v)
                .split(/[\r\n,]+/)
                .map((s) => s.trim())
                .filter(Boolean);
        } else if (k === 'snell_version') {
          const n = Math.floor(Number(v));
          if (Number.isFinite(n) && n > 0) source[k] = n;
        } else if (k === 'csqtt_vk_endpoint') {
          continue;
        } else {
          source[k] = v;
        }
      }
    }
    if (draft.customProto === 'interface') {
      source.interface_name = draft.customInterfaceName.trim();
    } else if (draft.customProto === 'outbound_json') {
      source.custom_json = draft.customJson.trim();
    } else if (draft.customProto === 'masque') {
      source.masque_uri = draft.customMasqueUri.trim();
    } else if (draft.customProto === 'openconnect') {
      source.openconnect_protocol = draft.customOpenconnectProtocol || 'anyconnect';
    } else if (draft.customProto === 'openvpn') {
      source.openvpn_config = draft.customOpenvpnConfig.trim();
    }
  }

  const existingSrcIdx = sources.findIndex((s) => String(s.id ?? '') === sourceId);
  if (existingSrcIdx >= 0) {
    sources[existingSrcIdx] = { ...sources[existingSrcIdx], ...source };
  } else {
    sources.push(source);
  }

  let balancerId = '';
  if (draft.enableAutoUrlTest && canMethodUseUrlTest(draft.method)) {
    balancerId = sanitizeId(`${sourceName}_auto`, 'bal');
    const balancer: JsonRecord = {
      id: balancerId,
      enabled: true,
      name: `${sourceName} URLTest`,
      balancer_type: 'urltest',
      mode: 'least_test',
      testing_url: 'https://www.gstatic.com/generate_204',
      check_interval: 180,
      tolerance: 50,
      passive_check: true,
      balancer_pool: [sourceId],
    };
    const existingBalIdx = balancers.findIndex((b) => String(b.id ?? '') === balancerId);
    if (existingBalIdx >= 0) {
      balancers[existingBalIdx] = balancer;
    } else {
      balancers.push(balancer);
    }
  }

  const selectedLists = Array.from(
    new Set(draft.selectedLists.map((k) => k.trim()).filter(Boolean)),
  );
  const trsUrls = buildTrsUrls(selectedLists);
  const customDomains = parseLineList(draft.customDomainsText);
  const connType = resolveSectionConnectionType(sourceType);

  let resolvedTargetSectionId = '';
  if (draft.targetMode === 'existing' && draft.targetExistingSection) {
    const idx = sections.findIndex((s) => String(s.id ?? '') === draft.targetExistingSection);
    if (idx >= 0) {
      resolvedTargetSectionId = draft.targetExistingSection;
      const target = { ...sections[idx] };
      target.outbound_source_refs = mergeUniqueStrings(target.outbound_source_refs, [sourceId]);
      if (balancerId) {
        target.balancer_refs = mergeUniqueStrings(target.balancer_refs, [balancerId]);
      }
      if (draft.appendListsToExisting) {
        target.community_lists = mergeUniqueStrings(target.community_lists, selectedLists);
        target.rule_set_urls = mergeUniqueStrings(target.rule_set_urls, trsUrls);
        if (customDomains.length > 0) {
          target.user_domains = mergeUniqueStrings(target.user_domains, customDomains);
        }
      }
      sections[idx] = target;
    }
  } else if (draft.targetMode === 'new') {
    const secLabel = draft.newSectionName.trim() || sourceName;
    const secId = sanitizeId(secLabel, 'sec');
    resolvedTargetSectionId = secId;
    const newSection: JsonRecord = {
      id: secId,
      enabled: true,
      label: secLabel,
      connection_type: connType,
      action: connType,
      outbound_source_refs: [sourceId],
      balancer_refs: balancerId ? [balancerId] : [],
      community_lists: selectedLists,
      community_subnets: true,
      rule_set_urls: trsUrls,
      user_domains: customDomains,
    };
    const existingSecIdx = sections.findIndex((s) => String(s.id ?? '') === secId);
    if (existingSecIdx >= 0) {
      sections[existingSecIdx] = { ...sections[existingSecIdx], ...newSection };
    } else {
      sections.push(newSection);
    }
  }

  if (draft.enableDirectBypass && draft.directBypassLists.length > 0) {
    const bypassLists = Array.from(
      new Set(draft.directBypassLists.map((k) => k.trim()).filter(Boolean)),
    );
    const bypassId = 'sec_direct_bypass';
    const bypassSection: JsonRecord = {
      id: bypassId,
      enabled: true,
      label: 'Direct (RU / Games)',
      connection_type: 'direct',
      action: 'direct',
      outbound_source_refs: [],
      balancer_refs: [],
      community_lists: bypassLists,
      community_subnets: true,
      rule_set_urls: buildTrsUrls(bypassLists),
      user_domains: [],
    };
    if (draft.directBypassDnsPreset === 'yandex_udp') {
      bypassSection.routed_dns_type = 'udp';
      bypassSection.routed_dns_servers = ['77.88.8.8'];
    } else if (draft.directBypassDnsPreset === 'yandex_dot') {
      bypassSection.routed_dns_type = 'dot';
      bypassSection.routed_dns_servers = ['tls://common.dot.dns.yandex.net'];
    } else if (draft.directBypassDnsPreset === 'yandex_doh') {
      bypassSection.routed_dns_type = 'doh';
      bypassSection.routed_dns_servers = ['https://common.dot.dns.yandex.net/dns-query'];
    } else if (draft.directBypassDnsPreset === 'adguard_udp') {
      bypassSection.routed_dns_type = 'udp';
      bypassSection.routed_dns_servers = ['94.140.14.14'];
    } else if (draft.directBypassDnsPreset === 'custom' && draft.directBypassCustomDns?.trim()) {
      bypassSection.routed_dns_servers = draft.directBypassCustomDns
        .split(/[\r\n,;]+/)
        .map((s) => s.trim())
        .filter(Boolean);
    }
    const idx = sections.findIndex((s) => String(s.id ?? '') === bypassId);
    if (idx >= 0) {
      sections[idx] = { ...sections[idx], ...bypassSection };
    } else {
      sections.push(bypassSection);
    }
  }

  if (draft.enableAdBlockSection) {
    const adBlockId = 'sec_adblock';
    const adBlockSection: JsonRecord = {
      id: adBlockId,
      enabled: true,
      label: 'AdBlock (HaGeZi Pro)',
      connection_type: 'block',
      action: 'block',
      outbound_source_refs: [],
      balancer_refs: [],
      community_lists: ['ads_hagezi_pro'],
      community_subnets: false,
      rule_set_urls: buildTrsUrls(['ads_hagezi_pro']),
      user_domains: [],
    };
    const idx = sections.findIndex((s) => String(s.id ?? '') === adBlockId);
    if (idx >= 0) {
      sections[idx] = { ...sections[idx], ...adBlockSection };
    } else {
      sections.push(adBlockSection);
    }
  }

  if (draft.globalDnsPreset === 'autotune') {
    if (draft.autotuneDnsServers.length > 0 && draft.autotuneDnsType) {
      settings.dns_type = draft.autotuneDnsType;
      settings.dns_servers = [...draft.autotuneDnsServers];
      if (draft.autotuneDnsBootstrap.length > 0) {
        settings.bootstrap_dns_servers = [...draft.autotuneDnsBootstrap];
      }
    }
  } else if (draft.globalDnsPreset === 'custom') {
    const customServers = draft.customGlobalDnsServer
      .split(/[\r\n,;]+/)
      .map((s) => s.trim())
      .filter(Boolean);
    if (customServers.length > 0) {
      settings.dns_type = draft.customGlobalDnsType;
      settings.dns_servers = customServers;
    }
  } else {
    const dnsPreset = WIZARD_GLOBAL_DNS_PRESETS.find((p) => p.id === draft.globalDnsPreset);
    if (dnsPreset && dnsPreset.id !== 'keep' && dnsPreset.servers.length > 0) {
      settings.dns_type = dnsPreset.dnsType;
      settings.dns_servers = [...dnsPreset.servers];
      if (dnsPreset.bootstrap.length > 0) {
        settings.bootstrap_dns_servers = [...dnsPreset.bootstrap];
      }
    }
  }

  if (draft.targetMode !== 'pool_only') {
    settings.dns_detour_enabled = draft.enableDnsDetour;
    if (draft.enableDnsDetour && resolvedTargetSectionId) {
      settings.dns_detour_section = resolvedTargetSectionId;
    }
  }

  if (draft.ipv6Mode) {
    settings.ipv6_mode = draft.ipv6Mode;
    settings.enable_ipv6 = draft.ipv6Mode === 'dual_stack';
  }
  if (draft.wizardDnsStrategy) {
    settings.dns_strategy = draft.wizardDnsStrategy;
  }
  if (draft.wizardIpv6LeakGuard !== undefined) {
    settings.ipv6_leak_guard = draft.wizardIpv6LeakGuard;
  }

  cloned.settings = settings;
  cloned.outbound_sources = sources;
  cloned.sections = sections;
  cloned.balancers = balancers;
  cloned.conditions ??= [];
  cloned.outbound_groups ??= [];
  cloned.servers ??= [];
  cloned.profiles ??= [];
  cloned.schedules ??= [];
  cloned.guest_mode ??= {};
  cloned.telegram ??= {};
  cloned.device_registry ??= {};
  cloned.applied_migrations ??= [];

  return cloned;
}
