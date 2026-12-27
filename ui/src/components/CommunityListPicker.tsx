import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../api/endpoints';
import { tr } from '../i18n';
import { closeModal, openModal } from '../store/modalStore';
import { ModalActions } from './Modal';

export interface CommunityListPickerProps {
  values: string[];
  onChange: (next: string[]) => void;
  disabled?: boolean;
}

type RouteKind = 'vpn' | 'dpi' | 'direct' | 'block';

interface ListMeta {
  key: string;
  label: string;
  route: RouteKind;
}

interface ListCategory {
  id: string;
  titleRu: string;
  titleEn: string;
  keys: string[];
}

const TRS_BASE_URL =
  'https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon';

export const LIST_CATALOG: ListMeta[] = [
  { key: 'russia_inside', label: 'Россия (внутри)', route: 'vpn' },
  { key: 'ukraine_inside', label: 'Украина (внутри)', route: 'vpn' },
  { key: 'belarus_inside', label: 'Беларусь (внутри)', route: 'vpn' },
  { key: 'geoblock', label: 'Геоблок (зарубежные сервисы)', route: 'vpn' },
  { key: 'ru_blocked', label: 'Сводный реестр ограничений (очищенный)', route: 'vpn' },
  { key: 'ru_blocked_all', label: 'Сводный реестр ограничений (полный)', route: 'vpn' },
  { key: 'block', label: 'Реестр сетевых ограничений', route: 'vpn' },
  { key: 'antifilter', label: 'Antifilter Community', route: 'vpn' },
  { key: 'refilter', label: 'Re:filter', route: 'vpn' },
  { key: 'ai_all', label: 'Нейросети и ИИ (все)', route: 'vpn' },
  { key: 'openai', label: 'OpenAI (ChatGPT / Sora)', route: 'vpn' },
  { key: 'anthropic', label: 'Anthropic (Claude AI)', route: 'vpn' },
  { key: 'google_ai', label: 'Google AI (Gemini / NotebookLM)', route: 'vpn' },
  { key: 'xai', label: 'xAI (Grok)', route: 'vpn' },
  { key: 'openrouter', label: 'OpenRouter, Poe, Groq, Mistral', route: 'vpn' },
  { key: 'cursor', label: 'Cursor, OpenCode, Windsurf', route: 'vpn' },
  { key: 'perplexity', label: 'Perplexity AI', route: 'vpn' },
  { key: 'copilot', label: 'Microsoft & GitHub Copilot', route: 'vpn' },
  { key: 'deepseek', label: 'DeepSeek / Manus', route: 'vpn' },
  { key: 'qwen', label: 'Qwen (Alibaba Cloud)', route: 'vpn' },
  { key: 'kimi', label: 'Kimi (Moonshot AI)', route: 'vpn' },
  { key: 'midjourney', label: 'Midjourney, Flux, Civitai', route: 'vpn' },
  { key: 'elevenlabs', label: 'ElevenLabs, Suno, Udio, Runway', route: 'vpn' },
  { key: 'ai_video', label: 'Kling, Hailuo, Luma, Pika, HeyGen', route: 'vpn' },
  { key: 'ai_cloud_gpu', label: 'RunPod, Vast.ai, Replicate, Fal.ai', route: 'vpn' },
  { key: 'huggingface', label: 'Hugging Face, Ollama, Character.AI', route: 'vpn' },
  { key: 'youtube', label: 'YouTube', route: 'dpi' },
  { key: 'youtube_images', label: 'YouTube (превью и статика)', route: 'dpi' },
  { key: 'discord', label: 'Discord', route: 'dpi' },
  { key: 'discord_voice', label: 'Discord Voice (UDP)', route: 'dpi' },
  { key: 'telegram', label: 'Telegram', route: 'vpn' },
  { key: 'meta', label: 'Meta (Instagram / Facebook / Threads)', route: 'vpn' },
  { key: 'whatsapp', label: 'WhatsApp', route: 'vpn' },
  { key: 'messengers', label: 'Signal, Viber, TeamSpeak, Matrix', route: 'vpn' },
  { key: 'twitter', label: 'X (Twitter)', route: 'vpn' },
  { key: 'reddit', label: 'Reddit', route: 'vpn' },
  { key: 'zoom_teams', label: 'Zoom, Meet, Teams, Webex, Slack', route: 'vpn' },
  { key: 'google_meet', label: 'Google Meet', route: 'vpn' },
  { key: 'linkedin', label: 'LinkedIn, Glassdoor, Indeed', route: 'vpn' },
  { key: 'twitch', label: 'Twitch', route: 'vpn' },
  { key: 'twitch_ads', label: 'Twitch (без рекламы и 1080p+)', route: 'vpn' },
  { key: 'kick', label: 'Kick', route: 'vpn' },
  { key: 'spotify', label: 'Spotify', route: 'vpn' },
  { key: 'soundcloud_music', label: 'SoundCloud, Deezer, Tidal', route: 'vpn' },
  { key: 'podcasts_radio', label: 'Подкасты, онлайн-радио и Audible', route: 'vpn' },
  { key: 'netflix', label: 'Netflix', route: 'vpn' },
  { key: 'streaming_west', label: 'Disney+, Max, Prime, Hulu, Plex', route: 'vpn' },
  { key: 'tmdb_metadata', label: 'Постеры и базы фильмов (TMDB, IMDb)', route: 'dpi' },
  { key: 'rutracker_lampa', label: 'RuTracker, Lampa, KinoPub, Flibusta', route: 'dpi' },
  { key: 'books_archives', label: 'Wayback, Sci-Hub, LibGen, Z-Library', route: 'dpi' },
  { key: 'patreon_creators', label: 'Patreon, Medium, Substack, Pixiv', route: 'vpn' },
  { key: 'tiktok', label: 'TikTok', route: 'vpn' },
  { key: 'hdrezka', label: 'HDRezka', route: 'vpn' },
  { key: 'anime', label: 'Аниме', route: 'vpn' },
  { key: 'pinterest', label: 'Pinterest', route: 'vpn' },
  { key: 'games_all', label: 'Игры и лаунчеры (все)', route: 'vpn' },
  { key: 'consoles_all', label: 'Игровые приставки (все)', route: 'vpn' },
  { key: 'steam', label: 'Steam', route: 'vpn' },
  { key: 'cs2_dota2', label: 'Valve Matchmaking (CS2 / Dota 2)', route: 'vpn' },
  { key: 'epicgames', label: 'Epic Games', route: 'vpn' },
  { key: 'ubisoft', label: 'Ubisoft Connect', route: 'vpn' },
  { key: 'warthunder', label: 'War Thunder / Gaijin', route: 'vpn' },
  { key: 'blizzard', label: 'Battle.net (Blizzard)', route: 'vpn' },
  { key: 'callofduty', label: 'Call of Duty и Demonware', route: 'vpn' },
  { key: 'riot', label: 'Riot Games', route: 'vpn' },
  { key: 'origin', label: 'EA App (Apex / Battlefield / FC)', route: 'vpn' },
  { key: 'xbox', label: 'Xbox Live / Game Pass', route: 'vpn' },
  { key: 'playstation', label: 'PlayStation Network', route: 'vpn' },
  { key: 'nintendo', label: 'Nintendo Switch', route: 'vpn' },
  { key: 'handheld_consoles', label: 'Steam Deck, ROG Ally, эмуляторы', route: 'vpn' },
  { key: 'console_homebrew', label: 'Ретро-сети и Homebrew приставок', route: 'vpn' },
  { key: 'meta_quest', label: 'VR-гарнитуры (Quest / Pico / Vive)', route: 'vpn' },
  { key: 'gog', label: 'GOG и CD Projekt RED', route: 'vpn' },
  { key: 'wargaming', label: 'Wargaming (EU)', route: 'vpn' },
  { key: 'hoyoverse', label: 'HoYoverse и Kuro Games', route: 'vpn' },
  { key: 'netease_tencent_games', label: 'Marvel Rivals, Delta Force, Naraka', route: 'vpn' },
  { key: 'japanese_publishers', label: 'Capcom, Bandai, FromSoftware, SEGA', route: 'vpn' },
  { key: 'minecraft', label: 'Minecraft и моддинг', route: 'vpn' },
  { key: 'rockstar', label: 'Rockstar Games и 2K', route: 'vpn' },
  { key: 'pubg', label: 'PUBG, THE FINALS, DayZ, Warframe', route: 'vpn' },
  { key: 'survival_coop', label: 'DBD, Rust, Hunt, Helldivers 2', route: 'dpi' },
  { key: 'mmorpg', label: 'MMORPG (PoE, GW2, FFXIV, ESO)', route: 'vpn' },
  { key: 'fighting_racing', label: 'Файтинги и симрейсинг', route: 'vpn' },
  { key: 'strategy_sim', label: 'Стратегии и авиасимуляторы', route: 'vpn' },
  { key: 'chess_boardgames', label: 'Chess.com, Lichess, Roll20', route: 'dpi' },
  { key: 'game_backends', label: 'Сетевые движки игр (Photon, Vivox)', route: 'dpi' },
  { key: 'gaming_mods_stats', label: 'Моды, оверлеи и стат-трекеры', route: 'vpn' },
  { key: 'roblox', label: 'Roblox', route: 'vpn' },
  { key: 'supercell', label: 'Supercell', route: 'vpn' },
  { key: 'escapefromtarkov', label: 'Escape from Tarkov', route: 'vpn' },
  { key: 'faceit', label: 'FACEIT', route: 'vpn' },
  { key: 'cloudflare', label: 'Cloudflare (CDN и подсети)', route: 'vpn' },
  { key: 'cloudfront', label: 'Amazon CloudFront', route: 'vpn' },
  { key: 'aws', label: 'AWS (подсети ДЦ)', route: 'vpn' },
  { key: 'gcp', label: 'Google Cloud (подсети ДЦ)', route: 'vpn' },
  { key: 'akamai', label: 'Akamai CDN', route: 'vpn' },
  { key: 'fastly', label: 'Fastly CDN', route: 'vpn' },
  { key: 'cdn_web_assets', label: 'Веб-CDN, шрифты и статика', route: 'vpn' },
  { key: 'hetzner', label: 'Hetzner (подсети ДЦ)', route: 'vpn' },
  { key: 'ovh', label: 'OVHcloud (подсети ДЦ)', route: 'vpn' },
  { key: 'digitalocean', label: 'DigitalOcean (подсети ДЦ)', route: 'vpn' },
  { key: 'vps_clouds', label: 'Облачные хостинги VPS', route: 'vpn' },
  { key: 'github', label: 'GitHub', route: 'vpn' },
  { key: 'docker', label: 'Docker Hub', route: 'vpn' },
  { key: 'jetbrains', label: 'JetBrains / Gradle', route: 'vpn' },
  { key: 'gitlab_notion', label: 'GitLab, Atlassian, Notion, Miro', route: 'vpn' },
  { key: 'figma_adobe', label: 'Figma, Canva, Adobe, Framer', route: 'vpn' },
  { key: 'gamedev_3d', label: '3D-графика, CAD и геймдев', route: 'vpn' },
  { key: 'pkg_registries', label: 'Пакетные менеджеры (npm, PyPI, Go)', route: 'vpn' },
  { key: 'paas_db', label: 'PaaS и облачные БД', route: 'vpn' },
  { key: 'linux_repos', label: 'Репозитории Linux', route: 'vpn' },
  { key: 'apple', label: 'Apple и iCloud', route: 'vpn' },
  { key: 'microsoft', label: 'Microsoft', route: 'vpn' },
  { key: 'google_services', label: 'Сервисы Google (без YouTube)', route: 'vpn' },
  { key: 'google_play', label: 'Google Play', route: 'vpn' },
  { key: 'captcha_auth', label: 'Капчи и единый вход SSO', route: 'vpn' },
  { key: 'security_passwords', label: 'Менеджеры паролей и антивирусы', route: 'vpn' },
  { key: 'cloud_storage', label: 'Облачные хранилища', route: 'dpi' },
  { key: 'cloud_gaming_remote', label: 'Облачный гейминг и удалённый ПК', route: 'vpn' },
  { key: 'smarthome_iot', label: 'Умный дом и 3D-печать', route: 'vpn' },
  { key: 'smarttv_apps', label: 'Smart TV: Tizen и webOS', route: 'vpn' },
  { key: 'tv_boxes', label: 'ТВ-приставки и медиаплееры', route: 'vpn' },
  { key: 'smart_cars', label: 'Умные автомобили и электрокары', route: 'direct' },
  { key: 'hodca', label: 'Центры сертификации SSL/TLS', route: 'vpn' },
  { key: 'doh_dot_dns', label: 'Публичные DoH / DoT DNS', route: 'vpn' },
  { key: 'speedtest', label: 'Speedtest и проверка IP', route: 'vpn' },
  { key: 'crypto', label: 'Криптовалюты и Web3', route: 'vpn' },
  { key: 'paypal_fintech', label: 'PayPal, Wise, Revolut, Stripe', route: 'vpn' },
  { key: 'travel_booking', label: 'Путешествия, отели и билеты', route: 'vpn' },
  { key: 'shopping_global', label: 'Зарубежный шопинг', route: 'vpn' },
  { key: 'edtech_learning', label: 'Обучение и IT-платформы', route: 'vpn' },
  { key: 'freelance_remote', label: 'Фриланс и удалённая работа', route: 'vpn' },
  { key: 'sports_fitness', label: 'Спорт, велотрекеры и фитнес', route: 'vpn' },
  { key: 'ru_whitelist', label: 'Белый список РФ (Direct)', route: 'direct' },
  { key: 'ru_banks_gov', label: 'Банки РФ и Госуслуги (Direct)', route: 'direct' },
  { key: 'ru_domains', label: 'Рунет и СНГ (Direct)', route: 'direct' },
  { key: 'ru_only_inside', label: 'Только из РФ (Direct)', route: 'direct' },
  { key: 'kz_inside', label: 'Казахстан (внутри, Direct)', route: 'direct' },
  { key: 'russia_outside', label: 'Россия (снаружи)', route: 'direct' },
  { key: 'push', label: 'Push-уведомления (Direct)', route: 'direct' },
  { key: 'os_updates_cdn', label: 'Обновления ОС и OTA (Direct)', route: 'direct' },
  { key: 'steam_cdn', label: 'Steam CDN (Direct)', route: 'direct' },
  { key: 'consoles_cdn', label: 'CDN приставок (Direct)', route: 'direct' },
  { key: 'captive_ntp_stun', label: 'Captive / NTP / STUN (Direct)', route: 'direct' },
  { key: 'news', label: 'СМИ и новости', route: 'dpi' },
  { key: 'torrent', label: 'Торренты и трекеры', route: 'dpi' },
  { key: 'tor', label: 'Tor и анонимайзеры', route: 'vpn' },
  { key: 'porn', label: 'Сайты 18+ (Adult)', route: 'dpi' },
  { key: 'ads_hagezi_pro', label: 'Реклама и трекеры — Hagezi Pro', route: 'block' },
  { key: 'ads_hagezi_ultimate', label: 'Hagezi Multi ULTIMATE', route: 'block' },
  { key: 'ads_hagezi_light', label: 'Hagezi Light', route: 'block' },
  { key: 'oisd_big', label: 'OISD Big', route: 'block' },
  { key: 'android_ads_block', label: 'Реклама в Android', route: 'block' },
  { key: 'gambling_block', label: 'Казино, букмекеры и слоты', route: 'block' },
  { key: 'phishing_malware_block', label: 'Фишинг и вредоносные сайты', route: 'block' },
  { key: 'telemetry_mobile_block', label: 'Мобильная телеметрия', route: 'block' },
  { key: 'win_spy', label: 'Телеметрия Windows', route: 'block' },
  { key: 'xiaomi_smarttv_ads', label: 'Реклама Xiaomi / Smart TV', route: 'block' },
  { key: 'et_spamhaus_block', label: 'Emerging Threats и Spamhaus DROP', route: 'block' },
  { key: 'hagezi_tif_ip_block', label: 'HaGeZi Threat Intelligence IP', route: 'block' },
  { key: 'botnet_attackers_ip_block', label: 'IPsum, CINS Army, GreenSnow', route: 'block' },
];

const CATEGORIES: ListCategory[] = [
  {
    id: 'popular',
    titleRu: 'Популярные',
    titleEn: 'Popular',
    keys: [
      'russia_inside',
      'geoblock',
      'youtube',
      'discord',
      'telegram',
      'ai_all',
      'openai',
      'meta',
      'twitter',
      'spotify',
      'steam',
      'cloudflare',
      'ru_whitelist',
    ],
  },
  {
    id: 'blocked',
    titleRu: 'Реестры',
    titleEn: 'Registries',
    keys: [
      'russia_inside',
      'ukraine_inside',
      'belarus_inside',
      'geoblock',
      'ru_blocked',
      'ru_blocked_all',
      'block',
      'antifilter',
      'refilter',
    ],
  },
  {
    id: 'ai',
    titleRu: 'ИИ',
    titleEn: 'AI',
    keys: [
      'ai_all',
      'openai',
      'anthropic',
      'google_ai',
      'xai',
      'openrouter',
      'cursor',
      'perplexity',
      'copilot',
      'deepseek',
      'qwen',
      'kimi',
      'midjourney',
      'elevenlabs',
      'ai_video',
      'ai_cloud_gpu',
      'huggingface',
    ],
  },
  {
    id: 'media',
    titleRu: 'Медиа и Соцсети',
    titleEn: 'Media & Social',
    keys: [
      'youtube',
      'youtube_images',
      'discord',
      'discord_voice',
      'telegram',
      'meta',
      'whatsapp',
      'messengers',
      'twitter',
      'reddit',
      'zoom_teams',
      'google_meet',
      'linkedin',
      'twitch',
      'twitch_ads',
      'kick',
      'spotify',
      'soundcloud_music',
      'podcasts_radio',
      'netflix',
      'streaming_west',
      'tmdb_metadata',
      'rutracker_lampa',
      'books_archives',
      'patreon_creators',
      'tiktok',
      'hdrezka',
      'anime',
      'pinterest',
    ],
  },
  {
    id: 'games',
    titleRu: 'Игры',
    titleEn: 'Games',
    keys: [
      'games_all',
      'consoles_all',
      'steam',
      'cs2_dota2',
      'epicgames',
      'ubisoft',
      'warthunder',
      'blizzard',
      'callofduty',
      'riot',
      'origin',
      'xbox',
      'playstation',
      'nintendo',
      'handheld_consoles',
      'console_homebrew',
      'meta_quest',
      'gog',
      'wargaming',
      'hoyoverse',
      'netease_tencent_games',
      'japanese_publishers',
      'minecraft',
      'rockstar',
      'pubg',
      'survival_coop',
      'mmorpg',
      'fighting_racing',
      'strategy_sim',
      'chess_boardgames',
      'gaming_mods_stats',
      'game_backends',
      'roblox',
      'supercell',
      'escapefromtarkov',
      'faceit',
    ],
  },
  {
    id: 'infra',
    titleRu: 'CDN и IT',
    titleEn: 'CDN & IT',
    keys: [
      'cloudflare',
      'cloudfront',
      'aws',
      'gcp',
      'akamai',
      'fastly',
      'cdn_web_assets',
      'hetzner',
      'ovh',
      'digitalocean',
      'vps_clouds',
      'github',
      'docker',
      'jetbrains',
      'gitlab_notion',
      'figma_adobe',
      'gamedev_3d',
      'pkg_registries',
      'paas_db',
      'linux_repos',
      'apple',
      'microsoft',
      'google_services',
      'google_play',
      'captcha_auth',
      'security_passwords',
      'cloud_storage',
      'cloud_gaming_remote',
      'smarthome_iot',
      'smarttv_apps',
      'tv_boxes',
      'smart_cars',
      'doh_dot_dns',
      'hodca',
      'speedtest',
      'crypto',
      'paypal_fintech',
      'travel_booking',
      'shopping_global',
      'edtech_learning',
      'freelance_remote',
      'sports_fitness',
    ],
  },
  {
    id: 'direct',
    titleRu: 'Прямой РФ',
    titleEn: 'Direct RU',
    keys: [
      'ru_whitelist',
      'ru_banks_gov',
      'ru_domains',
      'ru_only_inside',
      'kz_inside',
      'russia_outside',
      'push',
      'os_updates_cdn',
      'steam_cdn',
      'consoles_cdn',
      'captive_ntp_stun',
    ],
  },
  {
    id: 'other',
    titleRu: 'Фильтрация и прочее',
    titleEn: 'Filtering & Other',
    keys: [
      'news',
      'torrent',
      'tor',
      'porn',
      'ads_hagezi_pro',
      'ads_hagezi_ultimate',
      'ads_hagezi_light',
      'oisd_big',
      'android_ads_block',
      'telemetry_mobile_block',
      'gambling_block',
      'phishing_malware_block',
      'win_spy',
      'xiaomi_smarttv_ads',
      'et_spamhaus_block',
      'hagezi_tif_ip_block',
      'botnet_attackers_ip_block',
    ],
  },
  {
    id: 'all',
    titleRu: 'Все',
    titleEn: 'All',
    keys: LIST_CATALOG.map((item) => item.key),
  },
];

export const COMMUNITY_LIST_SUPERSETS: Readonly<
  Record<string, readonly string[]>
> = {
  ru_blocked_all: ['antifilter'],
  ru_domains: ['geosite_ru'],
  ai_all: [
    'openai',
    'anthropic',
    'xai',
    'openrouter',
    'cursor',
    'perplexity',
    'copilot',
    'deepseek',
    'qwen',
    'kimi',
    'midjourney',
    'elevenlabs',
    'ai_video',
    'ai_cloud_gpu',
    'huggingface',
  ],
  games_all: [
    'steam',
    'ubisoft',
    'warthunder',
    'blizzard',
    'riot',
    'gog',
    'wargaming',
    'japanese_publishers',
    'minecraft',
    'rockstar',
    'survival_coop',
    'mmorpg',
    'fighting_racing',
    'chess_boardgames',
    'supercell',
    'escapefromtarkov',
    'faceit',
  ],
  zoom_teams: ['google_meet'],
  twitch: ['twitch_ads'],
};

const SUPERSETS = COMMUNITY_LIST_SUPERSETS;

const AI_PRESET_KEYS = ['ai_all', 'google_ai', 'google_services'];

const ROUTE_LABEL: Record<RouteKind, string> = {
  vpn: 'VPN',
  dpi: 'VPN / Desync',
  direct: 'Direct',
  block: 'Block',
};

const META_MAP = new Map<string, ListMeta>(LIST_CATALOG.map((item) => [item.key, item]));

export function CommunityListPicker({
  values,
  onChange,
  disabled = false,
}: CommunityListPickerProps) {
  const [category, setCategory] = useState<string>('popular');
  const [search, setSearch] = useState('');
  const [hoveredKey, setHoveredKey] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const previewReqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const selectedSet = useMemo(() => new Set(values), [values]);

  const subsumedBy = useMemo(() => {
    const map = new Map<string, string[]>();
    for (const parent of selectedSet) {
      const children = SUPERSETS[parent];
      if (!children) continue;
      for (const child of children) {
        const list = map.get(child) ?? [];
        if (!list.includes(parent)) list.push(parent);
        map.set(child, list);
      }
    }
    return map;
  }, [selectedSet]);

  const visibleItems = useMemo(() => {
    const q = search.trim().toLowerCase();
    const pool = q
      ? LIST_CATALOG
      : (CATEGORIES.find((c) => c.id === category)?.keys ?? [])
          .map((key) => META_MAP.get(key))
          .filter((item): item is ListMeta => Boolean(item));
    if (!q) return pool;
    return pool.filter(
      (item) =>
        item.key.toLowerCase().includes(q) ||
        item.label.toLowerCase().includes(q),
    );
  }, [category, search]);

  const toggleList = (key: string) => {
    if (disabled) return;
    if (selectedSet.has(key)) {
      onChange(values.filter((v) => v !== key));
      return;
    }
    if (subsumedBy.has(key)) return;
    const redundantChildren = new Set(SUPERSETS[key] ?? []);
    const next = values.filter((v) => !redundantChildren.has(v));
    next.push(key);
    onChange(next);
  };

  const applyAiPreset = () => {
    if (disabled) return;
    const merged = new Set(values);
    for (const key of AI_PRESET_KEYS) merged.add(key);
    const children = new Set(SUPERSETS.ai_all ?? []);
    onChange(Array.from(merged).filter((k) => !children.has(k)));
  };

  const openPreview = async (item: ListMeta) => {
    const url = `${TRS_BASE_URL}/${item.key}.trs`;
    const reqId = ++previewReqRef.current;
    let closed = false;
    const modalId = openModal({
      title: `${item.label} (.trs)`,
      size: 'md',
      onClose: () => {
        closed = true;
      },
      content: (
        <div class="ty-muted" style={{ fontSize: '12.5px' }}>
          {tr('Загрузка предпросмотра...', 'Loading preview...')}
        </div>
      ),
    });

    try {
      const resp = await endpoints.rulesets.preview({
        source: item.key,
        url,
        format: 'trs',
        limit: 100,
      });
      if (!mountedRef.current || closed || previewReqRef.current !== reqId) {
        return;
      }
      const rawItems = Array.isArray(resp.items)
        ? resp.items
        : Array.isArray(resp.entries)
          ? resp.entries
          : Array.isArray(resp.sample)
            ? resp.sample
            : [];
      const total = typeof resp.total === 'number' ? resp.total : rawItems.length;
      const lines = rawItems.map((entry) => String(entry)).join('\n');

      openModal({
        id: modalId,
        title: `${item.label} (.trs)`,
        size: 'md',
        onClose: () => {
          closed = true;
        },
        content: (
          <div class="ty-stack">
            <div class="mono ty-muted" style={{ overflowWrap: 'anywhere' }}>
              {url}
            </div>
            <div style={{ fontSize: '12px', color: 'var(--text2)' }}>
              {tr(`Всего записей: ${total}`, `Total entries: ${total}`)}
            </div>
            <pre class="logs-box" style={{ margin: 0 }}>
              {lines || tr('Предпросмотр пуст', 'Preview is empty')}
            </pre>
            <ModalActions>
              <button
                type="button"
                class="btn"
                onClick={() => closeModal(modalId)}
              >
                {tr('Закрыть', 'Close')}
              </button>
            </ModalActions>
          </div>
        ),
      });
    } catch (err) {
      if (!mountedRef.current || closed || previewReqRef.current !== reqId) {
        return;
      }
      const message =
        err instanceof Error
          ? err.message
          : tr('Не удалось загрузить список', 'Failed to load list preview');
      openModal({
        id: modalId,
        title: `${item.label} (.trs)`,
        size: 'md',
        onClose: () => {
          closed = true;
        },
        content: (
          <div class="ty-stack">
            <div class="tachyon-auth-error">{message}</div>
            <ModalActions>
              <button
                type="button"
                class="btn"
                onClick={() => closeModal(modalId)}
              >
                {tr('Закрыть', 'Close')}
              </button>
            </ModalActions>
          </div>
        ),
      });
    }
  };

  const activeHintItem = hoveredKey ? META_MAP.get(hoveredKey) : undefined;

  return (
    <div class="tachyon-ruleset-picker">
      <div class="tachyon-ruleset-picker__hint-bar">
        <div class="tachyon-ruleset-picker__hint-head">
          <span class="tachyon-ruleset-picker__hint-title">
            {activeHintItem
              ? activeHintItem.label
              : tr('Каталог наборов правил (.trs)', 'Rule-set catalog (.trs)')}
          </span>
          {activeHintItem && (
            <span
              class={`tachyon-ruleset-picker__hint-badge is-${activeHintItem.route}`}
            >
              {ROUTE_LABEL[activeHintItem.route]}
            </span>
          )}
        </div>
        <div class="tachyon-ruleset-picker__hint-desc">
          {activeHintItem
            ? `${TRS_BASE_URL}/${activeHintItem.key}.trs`
            : tr(
                `Выбрано наборов: ${values.length}. Нажмите на значок «i» для предпросмотра записей.`,
                `Selected rule-sets: ${values.length}. Click "i" to preview entries.`,
              )}
        </div>
      </div>

      <div class="tachyon-ruleset-picker__cats-block">
        <div class="tachyon-ruleset-picker__presets-bar">
          <div class="tachyon-ruleset-picker__cats">
            {CATEGORIES.map((cat) => (
              <button
                key={cat.id}
                type="button"
                class={`tachyon-ruleset-picker__cat-btn${category === cat.id && !search ? ' is-active' : ''}`}
                disabled={disabled}
                onClick={() => {
                  setCategory(cat.id);
                  setSearch('');
                }}
              >
                {tr(cat.titleRu, cat.titleEn)}
              </button>
            ))}
          </div>
          <div class="ty-row">
            <button
              type="button"
              class="tachyon-ruleset-picker__preset-btn"
              disabled={disabled}
              onClick={applyAiPreset}
            >
              {tr('Пресет: ИИ', 'Preset: AI')}
            </button>
            <button
              type="button"
              class="tachyon-ruleset-picker__preset-btn is-clear"
              disabled={disabled || values.length === 0}
              onClick={() => onChange([])}
            >
              {tr('Сбросить', 'Clear')}
            </button>
          </div>
        </div>
      </div>

      <div class="tachyon-ruleset-picker__list-block">
        <input
          type="text"
          class="tachyon-ruleset-picker__search"
          value={search}
          disabled={disabled}
          placeholder={tr('Поиск набора правил...', 'Search rule-set...')}
          onInput={(event) => {
            setSearch((event.currentTarget as HTMLInputElement).value);
          }}
        />
        {visibleItems.length === 0 ? (
          <div class="tachyon-ruleset-picker__empty">
            {tr('Подходящие наборы не найдены', 'No matching rule-sets')}
          </div>
        ) : (
          <div class="tachyon-ruleset-picker__grid">
            {visibleItems.map((item) => {
              const selected = selectedSet.has(item.key);
              const parents = subsumedBy.get(item.key);
              const subsumed = Boolean(parents && parents.length > 0 && !selected);
              return (
                <button
                  key={item.key}
                  type="button"
                  data-list-key={item.key}
                  disabled={disabled || subsumed}
                  title={
                    subsumed
                      ? tr(
                          `Уже включено в: ${parents?.join(', ')}`,
                          `Already covered by: ${parents?.join(', ')}`,
                        )
                      : item.label
                  }
                  class={`tachyon-ruleset-picker__chip${selected ? ' is-selected' : ''}${subsumed ? ' is-subsumed' : ''}`}
                  onMouseEnter={() => setHoveredKey(item.key)}
                  onMouseLeave={() => setHoveredKey(null)}
                  onClick={() => toggleList(item.key)}
                >
                  <span class="tachyon-ruleset-picker__chip-label">
                    {item.label}
                  </span>
                  <span
                    class={`tachyon-ruleset-picker__chip-route is-${item.route}`}
                  >
                    {ROUTE_LABEL[item.route]}
                  </span>
                  <span
                    role="button"
                    tabIndex={0}
                    class="tachyon-ruleset-picker__chip-info"
                    aria-label={tr('Предпросмотр', 'Preview')}
                    onClick={(event) => {
                      event.stopPropagation();
                      void openPreview(item);
                    }}
                    onKeyDown={(event) => {
                      if (event.key === 'Enter' || event.key === ' ') {
                        event.preventDefault();
                        event.stopPropagation();
                        void openPreview(item);
                      }
                    }}
                  >
                    i
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
