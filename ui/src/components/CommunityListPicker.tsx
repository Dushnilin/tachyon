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

type CatRow = readonly [key: string, label: string, route?: RouteKind];

const CATEGORY_GROUPS: ReadonlyArray<{
  id: string;
  titleRu: string;
  titleEn: string;
  items: readonly CatRow[];
}> = [
  {
    id: 'blocked',
    titleRu: 'Реестры',
    titleEn: 'Registries',
    items: [
      ['russia_inside', 'Россия (внутри)'],
      ['ukraine_inside', 'Украина (внутри)'],
      ['belarus_inside', 'Беларусь (внутри)'],
      ['geoblock', 'Геоблок (зарубежные сервисы)'],
      ['ru_blocked', 'Сводный реестр ограничений (очищенный)'],
      ['ru_blocked_all', 'Сводный реестр ограничений (полный)'],
      ['block', 'Реестр сетевых ограничений'],
      ['antifilter', 'Antifilter Community'],
      ['refilter', 'Re:filter'],
    ],
  },
  {
    id: 'ai',
    titleRu: 'ИИ',
    titleEn: 'AI',
    items: [
      ['ai_all', 'Нейросети и ИИ (все)'],
      ['openai', 'OpenAI (ChatGPT / Sora)'],
      ['anthropic', 'Anthropic (Claude AI)'],
      ['google_ai', 'Google AI (Gemini / NotebookLM)'],
      ['xai', 'xAI (Grok)'],
      ['openrouter', 'OpenRouter, Poe, Groq, Mistral'],
      ['cursor', 'Cursor, OpenCode, Windsurf'],
      ['perplexity', 'Perplexity AI'],
      ['copilot', 'Microsoft & GitHub Copilot'],
      ['deepseek', 'DeepSeek / Manus'],
      ['qwen', 'Qwen (Alibaba Cloud)'],
      ['kimi', 'Kimi (Moonshot AI)'],
      ['midjourney', 'Midjourney, Flux, Civitai'],
      ['elevenlabs', 'ElevenLabs, Suno, Udio, Runway'],
      ['ai_video', 'Kling, Hailuo, Luma, Pika, HeyGen'],
      ['ai_cloud_gpu', 'RunPod, Vast.ai, Replicate, Fal.ai'],
      ['huggingface', 'Hugging Face, Ollama, Character.AI'],
    ],
  },
  {
    id: 'media',
    titleRu: 'Медиа и Соцсети',
    titleEn: 'Media & Social',
    items: [
      ['youtube', 'YouTube', 'dpi'],
      ['youtube_images', 'YouTube (превью и статика)', 'dpi'],
      ['discord', 'Discord', 'dpi'],
      ['discord_voice', 'Discord Voice (UDP)', 'dpi'],
      ['telegram', 'Telegram'],
      ['meta', 'Meta (Instagram / Facebook / Threads)'],
      ['whatsapp', 'WhatsApp'],
      ['messengers', 'Signal, Viber, TeamSpeak, Matrix'],
      ['twitter', 'X (Twitter)'],
      ['reddit', 'Reddit'],
      ['zoom_teams', 'Zoom, Meet, Teams, Webex, Slack'],
      ['google_meet', 'Google Meet'],
      ['linkedin', 'LinkedIn, Glassdoor, Indeed'],
      ['twitch', 'Twitch'],
      ['twitch_ads', 'Twitch (без рекламы и 1080p+)'],
      ['kick', 'Kick'],
      ['spotify', 'Spotify'],
      ['soundcloud_music', 'SoundCloud, Deezer, Tidal'],
      ['podcasts_radio', 'Подкасты, онлайн-радио и Audible'],
      ['netflix', 'Netflix'],
      ['streaming_west', 'Disney+, Max, Prime, Hulu, Plex'],
      ['tmdb_metadata', 'Постеры и базы фильмов (TMDB, IMDb)', 'dpi'],
      ['rutracker_lampa', 'RuTracker, Lampa, KinoPub, Flibusta', 'dpi'],
      ['books_archives', 'Wayback, Sci-Hub, LibGen, Z-Library', 'dpi'],
      ['patreon_creators', 'Patreon, Medium, Substack, Pixiv'],
      ['tiktok', 'TikTok'],
      ['hdrezka', 'HDRezka'],
      ['anime', 'Аниме'],
      ['pinterest', 'Pinterest'],
    ],
  },
  {
    id: 'games',
    titleRu: 'Игры',
    titleEn: 'Games',
    items: [
      ['games_all', 'Игры и лаунчеры (все)'],
      ['consoles_all', 'Игровые приставки (все)'],
      ['steam', 'Steam'],
      ['cs2_dota2', 'Valve Matchmaking (CS2 / Dota 2)'],
      ['epicgames', 'Epic Games'],
      ['ubisoft', 'Ubisoft Connect'],
      ['warthunder', 'War Thunder / Gaijin'],
      ['blizzard', 'Battle.net (Blizzard)'],
      ['callofduty', 'Call of Duty и Demonware'],
      ['riot', 'Riot Games'],
      ['origin', 'EA App (Apex / Battlefield / FC)'],
      ['xbox', 'Xbox Live / Game Pass'],
      ['playstation', 'PlayStation Network'],
      ['nintendo', 'Nintendo Switch'],
      ['handheld_consoles', 'Steam Deck, ROG Ally, эмуляторы'],
      ['console_homebrew', 'Ретро-сети и Homebrew приставок'],
      ['meta_quest', 'VR-гарнитуры (Quest / Pico / Vive)'],
      ['gog', 'GOG и CD Projekt RED'],
      ['wargaming', 'Wargaming (EU)'],
      ['hoyoverse', 'HoYoverse и Kuro Games'],
      ['netease_tencent_games', 'Marvel Rivals, Delta Force, Naraka'],
      ['japanese_publishers', 'Capcom, Bandai, FromSoftware, SEGA'],
      ['minecraft', 'Minecraft и моддинг'],
      ['rockstar', 'Rockstar Games и 2K'],
      ['pubg', 'PUBG, THE FINALS, DayZ, Warframe'],
      ['survival_coop', 'DBD, Rust, Hunt, Helldivers 2', 'dpi'],
      ['mmorpg', 'MMORPG (PoE, GW2, FFXIV, ESO)'],
      ['fighting_racing', 'Файтинги и симрейсинг'],
      ['strategy_sim', 'Стратегии и авиасимуляторы'],
      ['chess_boardgames', 'Chess.com, Lichess, Roll20', 'dpi'],
      ['gaming_mods_stats', 'Моды, оверлеи и стат-трекеры'],
      ['game_backends', 'Сетевые движки игр (Photon, Vivox)', 'dpi'],
      ['roblox', 'Roblox'],
      ['supercell', 'Supercell'],
      ['escapefromtarkov', 'Escape from Tarkov'],
      ['faceit', 'FACEIT'],
    ],
  },
  {
    id: 'infra',
    titleRu: 'CDN и IT',
    titleEn: 'CDN & IT',
    items: [
      ['cdn_all', 'Глобальные CDN (все)'],
      ['cloudflare', 'Cloudflare (CDN и подсети)'],
      ['cloudfront', 'Amazon CloudFront'],
      ['aws', 'AWS (подсети ДЦ)'],
      ['gcp', 'Google Cloud (подсети ДЦ)'],
      ['akamai', 'Akamai CDN'],
      ['fastly', 'Fastly CDN'],
      ['bunny', 'BunnyCDN'],
      ['cdn77', 'CDN77'],
      ['cdn_web_assets', 'Веб-CDN, шрифты и статика'],
      ['hetzner', 'Hetzner (подсети ДЦ)'],
      ['ovh', 'OVHcloud (подсети ДЦ)'],
      ['digitalocean', 'DigitalOcean (подсети ДЦ)'],
      ['vps_clouds', 'Облачные хостинги VPS'],
      ['github', 'GitHub'],
      ['docker', 'Docker Hub'],
      ['jetbrains', 'JetBrains / Gradle'],
      ['gitlab_notion', 'GitLab, Atlassian, Notion, Miro'],
      ['figma_adobe', 'Figma, Canva, Adobe, Framer'],
      ['gamedev_3d', '3D-графика, CAD и геймдев'],
      ['pkg_registries', 'Пакетные менеджеры (npm, PyPI, Go)'],
      ['paas_db', 'PaaS и облачные БД'],
      ['linux_repos', 'Репозитории Linux'],
      ['apple', 'Apple и iCloud'],
      ['microsoft', 'Microsoft'],
      ['google_services', 'Сервисы Google (без YouTube)'],
      ['google_play', 'Google Play'],
      ['captcha_auth', 'Капчи и единый вход SSO'],
      ['security_passwords', 'Менеджеры паролей и антивирусы'],
      ['cloud_storage', 'Облачные хранилища', 'dpi'],
      ['cloud_gaming_remote', 'Облачный гейминг и удалённый ПК'],
      ['cloud_phones_emulators', 'Облачные телефоны и эмуляторы'],
      ['antidetect_browsers', 'Антидетект-браузеры'],
      ['smarthome_iot', 'Умный дом и 3D-печать'],
      ['smarttv_apps', 'Smart TV: Tizen и webOS'],
      ['tv_boxes', 'ТВ-приставки и медиаплееры'],
      ['smart_cars', 'Умные автомобили и электрокары', 'direct'],
      ['doh_dot_dns', 'Публичные DoH / DoT DNS'],
      ['hodca', 'Центры сертификации SSL/TLS'],
      ['speedtest', 'Speedtest и проверка IP'],
      ['crypto', 'Криптовалюты и Web3'],
      ['paypal_fintech', 'PayPal, Wise, Revolut, Stripe'],
      ['travel_booking', 'Путешествия, отели и билеты'],
      ['shopping_global', 'Зарубежный шопинг'],
      ['edtech_learning', 'Обучение и IT-платформы'],
      ['freelance_remote', 'Фриланс и удалённая работа'],
      ['sports_fitness', 'Спорт, велотрекеры и фитнес'],
    ],
  },
  {
    id: 'direct',
    titleRu: 'Прямой РФ',
    titleEn: 'Direct RU',
    items: [
      ['ru_whitelist', 'Белый список РФ (Direct)', 'direct'],
      ['ru_banks_gov', 'Банки РФ и Госуслуги (Direct)', 'direct'],
      ['ru_domains', 'Рунет и СНГ (Direct)', 'direct'],
      ['ru_only_inside', 'Только из РФ (Direct)', 'direct'],
      ['kz_inside', 'Казахстан (внутри, Direct)', 'direct'],
      ['russia_outside', 'Россия (снаружи)', 'direct'],
      ['push', 'Push-уведомления (Direct)', 'direct'],
      ['os_updates_cdn', 'Обновления ОС и OTA (Direct)', 'direct'],
      ['steam_cdn', 'Steam CDN (Direct)', 'direct'],
      ['consoles_cdn', 'CDN приставок (Direct)', 'direct'],
      ['captive_ntp_stun', 'Captive / NTP / STUN (Direct)', 'direct'],
    ],
  },
  {
    id: 'other',
    titleRu: 'Фильтрация и прочее',
    titleEn: 'Filtering & Other',
    items: [
      ['news', 'СМИ и новости', 'dpi'],
      ['torrent', 'Торренты и трекеры', 'dpi'],
      ['tor', 'Tor и анонимайзеры'],
      ['porn', 'Сайты 18+ (Adult)', 'dpi'],
      ['ads_hagezi_pro', 'Реклама и трекеры — Hagezi Pro', 'block'],
      ['ads_hagezi_ultimate', 'Hagezi Multi ULTIMATE', 'block'],
      ['ads_hagezi_light', 'Hagezi Light', 'block'],
      ['oisd_big', 'OISD Big', 'block'],
      ['android_ads_block', 'Реклама в Android', 'block'],
      ['telemetry_mobile_block', 'Мобильная телеметрия', 'block'],
      ['gambling_block', 'Казино, букмекеры и слоты', 'block'],
      ['phishing_malware_block', 'Фишинг и вредоносные сайты', 'block'],
      ['win_spy', 'Телеметрия Windows', 'block'],
      ['xiaomi_smarttv_ads', 'Реклама Xiaomi / Smart TV', 'block'],
      ['et_spamhaus_block', 'Emerging Threats и Spamhaus DROP', 'block'],
      ['hagezi_tif_ip_block', 'HaGeZi Threat Intelligence IP', 'block'],
      ['botnet_attackers_ip_block', 'IPsum, CINS Army, GreenSnow', 'block'],
    ],
  },
];

export const LIST_CATALOG: ListMeta[] = CATEGORY_GROUPS.flatMap((g) =>
  g.items.map(([key, label, route = 'vpn']) => ({ key, label, route })),
);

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
  ...CATEGORY_GROUPS.map((g) => ({
    id: g.id,
    titleRu: g.titleRu,
    titleEn: g.titleEn,
    keys: g.items.map(([key]) => key),
  })),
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
  cdn_all: ['cloudflare', 'cloudfront', 'fastly', 'akamai', 'bunny', 'cdn77'],
};

const SUPERSETS = COMMUNITY_LIST_SUPERSETS;

const AI_PRESET_KEYS = ['ai_all', 'google_ai', 'google_services'];
const BASE_RU_PRESET_KEYS = ['russia_inside', 'youtube', 'discord', 'telegram', 'ai_all'];
const MEDIA_PRESET_KEYS = ['youtube', 'discord', 'telegram', 'meta', 'twitter', 'spotify'];

export const DOMAIN_LIST_HINTS: Readonly<Record<string, { ru: string; en: string }>> = {
  russia_inside: {
    ru: 'Ресурсы с сетевыми ограничениями в РФ (соцсети, медиа, сервисы)',
    en: 'Services with regional access restrictions in RU',
  },
  ukraine_inside: {
    ru: 'Ресурсы с региональными ограничениями в Украине',
    en: 'Services with regional access restrictions in UA',
  },
  belarus_inside: {
    ru: 'Ресурсы и платформы с ограничениями доступа в Беларуси',
    en: 'Resources with access restrictions in BY',
  },
  geoblock: {
    ru: 'Зарубежные сервисы с ограничениями по IP (PayPal, Notion, Adobe, Jira)',
    en: 'Foreign services enforcing IP-based geo-restrictions',
  },
  ru_blocked: {
    ru: 'Очищенный и дедуплицированный реестр ограничений доступа РФ',
    en: 'Deduplicated registry of restricted domains in RU',
  },
  ru_blocked_all: {
    ru: 'Полная выгрузка реестра ограничений доступа РФ (повышенный расход RAM)',
    en: 'Full restricted domain registry for RU (higher RAM usage)',
  },
  block: {
    ru: 'Домены из сводного реестра сетевых ограничений РФ',
    en: 'Domains from the consolidated RU restriction list',
  },
  antifilter: {
    ru: 'Список сообщества для доменов с фильтрацией на маршруте',
    en: 'Community list of domains subject to transit filtering',
  },
  refilter: {
    ru: 'Выверенный список доменов с сетевыми ограничениями без дублей',
    en: 'Curated list of restricted domains without duplicates',
  },
  ai_all: {
    ru: 'Все зарубежные ИИ-платформы: OpenAI, Claude, Grok, Cursor, Perplexity и др.',
    en: 'All AI services: OpenAI, Claude, Grok, Cursor, Perplexity, etc.',
  },
  openai: {
    ru: 'ChatGPT, Sora, OpenAI API и статические ресурсы',
    en: 'ChatGPT, Sora, OpenAI API and static assets',
  },
  anthropic: {
    ru: 'Claude AI, Claude Code и Anthropic API',
    en: 'Claude AI, Claude Code and Anthropic API',
  },
  google_ai: {
    ru: 'Google Gemini, AI Studio, NotebookLM и Vertex AI',
    en: 'Google Gemini, AI Studio, NotebookLM and Vertex AI',
  },
  xai: { ru: 'Grok и сервисы xAI', en: 'Grok and xAI services' },
  openrouter: {
    ru: 'OpenRouter, Poe, Groq, Mistral и агрегаторы инференса',
    en: 'OpenRouter, Poe, Groq, Mistral and inference providers',
  },
  cursor: {
    ru: 'Cursor, OpenCode, Windsurf и ИИ-инструменты разработки',
    en: 'Cursor, OpenCode, Windsurf and AI coding tools',
  },
  perplexity: { ru: 'Perplexity AI и AI-поиск', en: 'Perplexity AI and search' },
  copilot: { ru: 'GitHub Copilot и Microsoft Copilot', en: 'GitHub & Microsoft Copilot' },
  deepseek: { ru: 'DeepSeek и Manus', en: 'DeepSeek and Manus' },
  qwen: { ru: 'Qwen (Alibaba Cloud AI)', en: 'Qwen (Alibaba Cloud AI)' },
  kimi: { ru: 'Kimi (Moonshot AI)', en: 'Kimi (Moonshot AI)' },
  midjourney: { ru: 'Midjourney, Flux и Civitai', en: 'Midjourney, Flux and Civitai' },
  elevenlabs: { ru: 'ElevenLabs, Suno, Udio и Runway', en: 'ElevenLabs, Suno, Udio and Runway' },
  ai_video: { ru: 'Kling AI, Hailuo, Luma, Pika и HeyGen', en: 'Kling AI, Hailuo, Luma, Pika and HeyGen' },
  ai_cloud_gpu: { ru: 'RunPod, Vast.ai, Replicate и Fal.ai', en: 'RunPod, Vast.ai, Replicate and Fal.ai' },
  huggingface: { ru: 'Hugging Face, Ollama и Character.AI', en: 'Hugging Face, Ollama and Character.AI' },
  youtube: {
    ru: 'YouTube, YouTube Music и видеопотоки googlevideo.com',
    en: 'YouTube, YouTube Music and googlevideo.com streams',
  },
  youtube_images: {
    ru: 'Обложки и аватарки YouTube без тяжёлых видеопотоков',
    en: 'YouTube thumbnails and avatars without video streams',
  },
  discord: {
    ru: 'Discord: чаты, медиа-CDN и голосовые шлюзы',
    en: 'Discord: text chat, media CDN and voice gateways',
  },
  discord_voice: {
    ru: 'Только голосовые и видео-UDP шлюзы Discord',
    en: 'Discord UDP voice and video gateways only',
  },
  telegram: {
    ru: 'Telegram, веб-клиенты, Telegraph и подсети DC1–DC5',
    en: 'Telegram, web clients, Telegraph and DC1–DC5 subnets',
  },
  meta: {
    ru: 'Instagram, Facebook, Threads и медиа-CDN Meta',
    en: 'Instagram, Facebook, Threads and Meta CDN',
  },
  whatsapp: { ru: 'Домены и звонки WhatsApp отдельно от Meta', en: 'WhatsApp domains separate from Meta' },
  messengers: { ru: 'Signal, Viber, TeamSpeak и Matrix', en: 'Signal, Viber, TeamSpeak and Matrix' },
  twitter: { ru: 'X (Twitter), t.co и медиа-CDN twimg.com', en: 'X (Twitter), t.co and twimg.com' },
  reddit: { ru: 'Reddit и медиа-CDN v.redd.it / i.redd.it', en: 'Reddit and media CDNs' },
  zoom_teams: { ru: 'Zoom, Google Meet, MS Teams, Webex и Slack', en: 'Zoom, Meet, Teams, Webex and Slack' },
  google_meet: { ru: 'Видеоконференции Google Meet', en: 'Google Meet video calls' },
  linkedin: { ru: 'LinkedIn, Glassdoor и Indeed', en: 'LinkedIn, Glassdoor and Indeed' },
  twitch: { ru: 'Twitch, видеопотоки и чат', en: 'Twitch streams and chat' },
  twitch_ads: { ru: 'Манифесты качества видео Twitch (1080p+)', en: 'Twitch stream manifest domains' },
  kick: { ru: 'Стриминговая платформа Kick', en: 'Kick streaming platform' },
  spotify: { ru: 'Музыкальный стриминг Spotify и аудио-CDN', en: 'Spotify streaming and audio CDN' },
  soundcloud_music: { ru: 'SoundCloud, Deezer, Tidal и Genius', en: 'SoundCloud, Deezer, Tidal and Genius' },
  podcasts_radio: { ru: 'Хостинги подкастов, онлайн-радио и Audible', en: 'Podcast CDNs, online radio and Audible' },
  netflix: { ru: 'Netflix, видеопотоки и статика', en: 'Netflix video streams and assets' },
  streaming_west: { ru: 'Disney+, Max, Prime Video, Hulu и Plex', en: 'Disney+, Max, Prime Video, Hulu and Plex' },
  tmdb_metadata: { ru: 'Метаданные и постеры TMDB, IMDb и TheTVDB', en: 'TMDB, IMDb and TheTVDB metadata' },
  rutracker_lampa: { ru: 'RuTracker, Lampa, KinoPub и книжные библиотеки', en: 'RuTracker, Lampa, KinoPub and libraries' },
  books_archives: { ru: 'Wayback Machine, Sci-Hub, LibGen и Z-Library', en: 'Wayback Machine, Sci-Hub, LibGen and Z-Library' },
  patreon_creators: { ru: 'Patreon, Medium, Substack, DeviantArt и Pixiv', en: 'Patreon, Medium, Substack and creator platforms' },
  tiktok: { ru: 'TikTok и медиа-CDN ByteDance', en: 'TikTok and ByteDance media CDN' },
  hdrezka: { ru: 'HDRezka и видео-балансеры', en: 'HDRezka and streaming mirrors' },
  anime: { ru: 'Аниме-порталы и плееры', en: 'Anime portals and players' },
  pinterest: { ru: 'Pinterest и CDN изображений', en: 'Pinterest and image CDNs' },
  games_all: { ru: 'Все основные игровые лаунчеры и платформы', en: 'All major game launchers and platforms' },
  consoles_all: { ru: 'Xbox Live, PSN, Nintendo Switch и VR-шлемы', en: 'Xbox Live, PSN, Nintendo Switch and VR' },
  steam: { ru: 'Магазин, сообщество и инвентарь Steam', en: 'Steam Store, community and inventory' },
  cs2_dota2: { ru: 'Соревновательные серверы Valve SDR (CS2, Dota 2)', en: 'Valve SDR matchmaking servers' },
  epicgames: { ru: 'Epic Games Store, Fortnite и EasyAntiCheat', en: 'Epic Games Store, Fortnite and EAC' },
  ubisoft: { ru: 'Ubisoft Connect и сервисы авторизации', en: 'Ubisoft Connect and auth services' },
  warthunder: { ru: 'War Thunder и игры Gaijin', en: 'War Thunder and Gaijin games' },
  blizzard: { ru: 'Battle.net, Blizzard и Activision', en: 'Battle.net, Blizzard and Activision' },
  callofduty: { ru: 'Call of Duty и шлюзы Demonware', en: 'Call of Duty and Demonware relays' },
  riot: { ru: 'Riot Games (Valorant, LoL, Vanguard)', en: 'Riot Games (Valorant, LoL, Vanguard)' },
  origin: { ru: 'EA App (Apex, Battlefield, EA FC)', en: 'EA App (Apex, Battlefield, EA FC)' },
  xbox: { ru: 'Xbox Live, Game Pass и вход Microsoft', en: 'Xbox Live, Game Pass and Microsoft auth' },
  playstation: { ru: 'PlayStation Network (PSN / Remote Play)', en: 'PlayStation Network (PSN / Remote Play)' },
  nintendo: { ru: 'Nintendo Switch / eShop / Switch Online', en: 'Nintendo Switch / eShop / Switch Online' },
  handheld_consoles: { ru: 'Steam Deck, ROG Ally и эмуляторы', en: 'Steam Deck, ROG Ally and emulators' },
  console_homebrew: { ru: 'Альтернативные онлайн-серверы классических консолей', en: 'Retro console online networks' },
  meta_quest: { ru: 'VR-гарнитуры Meta Quest, Pico и Vive', en: 'Meta Quest, Pico and Vive VR headsets' },
  gog: { ru: 'GOG и CD Projekt RED', en: 'GOG and CD Projekt RED' },
  wargaming: { ru: 'Серверы Wargaming EU', en: 'Wargaming EU servers' },
  hoyoverse: { ru: 'HoYoverse и Kuro Games', en: 'HoYoverse and Kuro Games' },
  netease_tencent_games: { ru: 'Marvel Rivals, Delta Force, Naraka и игры NetEase/Tencent', en: 'Marvel Rivals, Delta Force and NetEase/Tencent games' },
  japanese_publishers: { ru: 'FromSoftware, Bandai Namco, Capcom и SEGA', en: 'FromSoftware, Bandai Namco, Capcom and SEGA' },
  minecraft: { ru: 'Minecraft, Mojang и платформы модов', en: 'Minecraft, Mojang and mod registries' },
  rockstar: { ru: 'Rockstar Games, GTA Online, FiveM и 2K', en: 'Rockstar Games, FiveM and 2K' },
  pubg: { ru: 'PUBG, THE FINALS, DayZ и Warframe', en: 'PUBG, THE FINALS, DayZ and Warframe' },
  survival_coop: { ru: 'Dead by Daylight, Rust, Hunt и Helldivers 2', en: 'Dead by Daylight, Rust, Hunt and Helldivers 2' },
  mmorpg: { ru: 'Path of Exile, Guild Wars 2, FFXIV, ESO, Albion', en: 'PoE, GW2, FFXIV, ESO and Albion' },
  fighting_racing: { ru: 'MK1, Tekken 8, Street Fighter 6 и симрейсинг', en: 'Fighting games and sim-racing' },
  strategy_sim: { ru: 'Paradox, Civilization и Flight Simulator', en: 'Paradox, Civilization and MSFS' },
  chess_boardgames: { ru: 'Chess.com, Lichess, GeoGuessr и Roll20', en: 'Chess.com, Lichess, GeoGuessr and Roll20' },
  gaming_mods_stats: { ru: 'Менеджеры модов, оверлеи и трекеры статистики', en: 'Mod managers, overlays and stat trackers' },
  game_backends: { ru: 'Сетевые движки игр и войс-чат (Photon, Vivox, PlayFab)', en: 'Multiplayer backends and voice (Photon, Vivox)' },
  roblox: { ru: 'Roblox', en: 'Roblox' },
  supercell: { ru: 'Supercell (Brawl Stars, Clash)', en: 'Supercell games' },
  escapefromtarkov: { ru: 'Escape from Tarkov', en: 'Escape from Tarkov' },
  faceit: { ru: 'FACEIT (CS2)', en: 'FACEIT matchmaking' },
  cdn_all: { ru: 'Сводный список: Cloudflare, CloudFront, Fastly, Akamai, BunnyCDN и CDN77', en: 'Combined CDN list: Cloudflare, CloudFront, Fastly, Akamai, BunnyCDN and CDN77' },
  cloudflare: { ru: 'Домены и подсети Cloudflare CDN', en: 'Cloudflare CDN domains and subnets' },
  cloudfront: { ru: 'Подсети Amazon CloudFront CDN', en: 'Amazon CloudFront CDN subnets' },
  aws: { ru: 'IP-подсети Amazon Web Services', en: 'Amazon Web Services IP ranges' },
  gcp: { ru: 'IP-подсети Google Cloud Platform', en: 'Google Cloud Platform IP ranges' },
  akamai: { ru: 'Подсети Akamai CDN', en: 'Akamai CDN IP ranges' },
  fastly: { ru: 'Домены и подсети Fastly CDN', en: 'Fastly CDN domains and subnets' },
  bunny: { ru: 'Официальные подсети BunnyCDN (AS200325)', en: 'BunnyCDN official BGP IP ranges (AS200325)' },
  cdn77: { ru: 'Официальные подсети CDN77 (AS60068)', en: 'CDN77 official BGP IP ranges (AS60068)' },
  cdn_web_assets: { ru: 'jsDelivr, cdnjs, unpkg и Google Fonts', en: 'jsDelivr, cdnjs, unpkg and Google Fonts' },
  hetzner: { ru: 'IP-подсети датацентров Hetzner', en: 'Hetzner datacenter IP ranges' },
  ovh: { ru: 'IP-подсети датацентров OVHcloud', en: 'OVHcloud datacenter IP ranges' },
  digitalocean: { ru: 'IP-подсети хостинга DigitalOcean', en: 'DigitalOcean IP ranges' },
  vps_clouds: { ru: 'Oracle Cloud, Contabo, Vercel, Railway, Vultr, Linode, Scaleway, BuyVM и др.', en: 'Oracle Cloud, Contabo, Vercel, Railway, Vultr, Linode, Scaleway, BuyVM and others' },
  github: { ru: 'GitHub, Raw, Actions и GHCR', en: 'GitHub, Raw, Actions and GHCR' },
  docker: { ru: 'Docker Hub и реестры контейнеров', en: 'Docker Hub and container registries' },
  jetbrains: { ru: 'JetBrains, Android Studio, Gradle и Maven', en: 'JetBrains, Android Studio and Gradle' },
  gitlab_notion: { ru: 'GitLab, Atlassian, Notion, Miro и Sentry', en: 'GitLab, Atlassian, Notion, Miro and Sentry' },
  figma_adobe: { ru: 'Figma, Canva, Adobe Creative Cloud и Framer', en: 'Figma, Canva, Adobe and Framer' },
  gamedev_3d: { ru: 'Unity, Autodesk, Blender и Fab', en: 'Unity, Autodesk, Blender and Fab' },
  pkg_registries: { ru: 'HashiCorp, npm, PyPI, Crates.io и Go Proxy', en: 'npm, PyPI, Crates.io, Go Proxy and HashiCorp' },
  paas_db: { ru: 'Vercel, Supabase, Fly.io, Render, Netlify и Heroku', en: 'Vercel, Supabase, Fly.io, Render and Netlify' },
  linux_repos: { ru: 'Flathub, Snap, Launchpad, AUR, Proxmox и дистрибутивы Linux', en: 'Linux package repositories and distros' },
  apple: { ru: 'Apple, App Store, iCloud и Apple Intelligence', en: 'Apple, App Store, iCloud and Apple Intelligence' },
  microsoft: { ru: 'Microsoft, Windows Update, Office 365 и Azure', en: 'Microsoft, Windows Update, Office 365 and Azure' },
  google_services: { ru: 'Поиск, Почта, Диск и Карты Google (без YouTube)', en: 'Google Search, Gmail, Drive and Maps (excl. YouTube)' },
  google_play: { ru: 'Google Play и загрузка Android APK', en: 'Google Play and Android APK downloads' },
  captcha_auth: { ru: 'Капчи Turnstile, reCAPTCHA, hCaptcha и SSO', en: 'Captcha widgets and SSO providers' },
  security_passwords: { ru: 'Bitwarden, 1Password, Proton и антивирусы', en: 'Password managers, Proton and antivirus updates' },
  cloud_storage: { ru: 'MEGA, Dropbox, WeTransfer и Pixeldrain', en: 'MEGA, Dropbox, WeTransfer and cloud drives' },
  cloud_gaming_remote: { ru: 'GeForce NOW, Parsec, AnyDesk, TeamViewer и Tailscale', en: 'Cloud gaming and remote desktop tools' },
  cloud_phones_emulators: { ru: 'GeeLark, VMOS Cloud, DuoPlus, Redfinger, LDCloud, BlueStacks и Nox', en: 'GeeLark, VMOS Cloud, DuoPlus, Redfinger, LDCloud, BlueStacks and Nox' },
  antidetect_browsers: { ru: 'Dolphin{anty}, Indigo, Multilogin, Octo, AdsPower, GoLogin, Vision и др.', en: 'Dolphin{anty}, Indigo, Multilogin, Octo, AdsPower, GoLogin, Vision and others' },
  smarthome_iot: { ru: 'Home Assistant, Bambu Lab, Tuya и Aqara', en: 'Smart home and 3D printing cloud services' },
  smarttv_apps: { ru: 'Samsung Smart Hub (Tizen) и LG webOS', en: 'Samsung Tizen and LG webOS Smart TV services' },
  tv_boxes: { ru: 'Apple TV, Android TV, Shield, Fire TV и Plex', en: 'TV boxes and media player services' },
  smart_cars: { ru: 'Телематика и OTA-серверы автомобилей (прямой маршрут)', en: 'Connected car telematics and OTA (Direct)' },
  doh_dot_dns: { ru: 'Публичные шифрованные DoH / DoT DNS-резолверы', en: 'Public DoH / DoT DNS resolvers' },
  hodca: { ru: 'Серверы проверки сертификатов OCSP / CRL (CA)', en: 'SSL/TLS OCSP and CRL certificate authorities' },
  speedtest: { ru: 'Speedtest, Fast.com, 2ip и проверка IP', en: 'Speed tests and IP check services' },
  crypto: { ru: 'Криптобиржи, кошельки и TradingView', en: 'Crypto exchanges, wallets and TradingView' },
  paypal_fintech: { ru: 'PayPal, Wise, Revolut, Stripe и Payoneer', en: 'PayPal, Wise, Revolut, Stripe and Payoneer' },
  travel_booking: { ru: 'Booking, Airbnb, TripAdvisor и Flightradar24', en: 'Booking, Airbnb, TripAdvisor and Flightradar24' },
  shopping_global: { ru: 'iHerb, Amazon, eBay, Poizon и StockX', en: 'iHerb, Amazon, eBay, Poizon and StockX' },
  edtech_learning: { ru: 'Coursera, Udemy, Quizlet, Duolingo и LeetCode', en: 'Coursera, Udemy, Quizlet, Duolingo and LeetCode' },
  freelance_remote: { ru: 'Upwork, Fiverr, Toptal, Deel и Remote.com', en: 'Upwork, Fiverr, Toptal, Deel and Remote.com' },
  sports_fitness: { ru: 'Strava, Garmin Connect, Zwift и Flashscore', en: 'Strava, Garmin Connect, Zwift and Flashscore' },
  ru_whitelist: {
    ru: 'Прямой выход: Госуслуги, банки РФ, маркетплейсы, Яндекс и VK',
    en: 'Direct WAN: RU government portals, banks, marketplaces and services',
  },
  ru_banks_gov: {
    ru: 'Прямой выход: компактный список банков РФ, СБП и Госуслуг',
    en: 'Direct WAN: compact list of RU banks and government portals',
  },
  ru_domains: {
    ru: 'Прямой выход: домены .ru, .рф, .su, .by, .kz и компании РФ',
    en: 'Direct WAN: .ru/.рф/.su/.by/.kz TLDs and RU companies',
  },
  ru_only_inside: {
    ru: 'Прямой выход: сервисы, доступные только с локальных IP-адресов РФ',
    en: 'Direct WAN: portals accepting RU ISP IPs only',
  },
  kz_inside: {
    ru: 'Прямой выход (Казахстан): Kaspi, Halyk, eGov и локальные сервисы',
    en: 'Direct WAN (Kazakhstan): Kaspi, Halyk, eGov and local services',
  },
  russia_outside: {
    ru: 'Сервисы РФ для доступа из зарубежных сетей или напрямую',
    en: 'RU services for outbound RU exit or Direct WAN',
  },
  push: {
    ru: 'Прямой выход: push-уведомления Apple APNs, Google FCM, Xiaomi, Huawei',
    en: 'Direct WAN: Apple APNs, Google FCM and mobile push servers',
  },
  os_updates_cdn: {
    ru: 'Прямой выход: загрузка обновлений Windows, Apple и Android OTA',
    en: 'Direct WAN: Windows, Apple and Android OS update CDNs',
  },
  steam_cdn: {
    ru: 'Прямой выход: серверы скачивания игр Steam (ставить выше правила Steam)',
    en: 'Direct WAN: Steam game download CDNs (place above Steam rule)',
  },
  consoles_cdn: {
    ru: 'Прямой выход: CDN загрузок Xbox, PSN, Nintendo, Quest и SteamOS',
    en: 'Direct WAN: console game download CDNs',
  },
  captive_ntp_stun: {
    ru: 'Прямой выход: Captive Portal, синхронизация времени NTP и STUN',
    en: 'Direct WAN: Captive Portal checks, NTP time sync and STUN',
  },
  news: { ru: 'Информационные агентства и новостные порталы', en: 'News agencies and media portals' },
  torrent: { ru: 'Торрент-трекеры и анонсеры', en: 'Torrent trackers and announcers' },
  tor: { ru: 'Сеть Tor, каталоги мостов и анонимайзеры', en: 'Tor network, bridge directories and anonymizers' },
  porn: { ru: 'Сайты и видео-CDN категории 18+', en: 'Adult websites and video CDNs' },
  ads_hagezi_pro: { ru: 'Фильтрация рекламы, трекеров и фишинга (HaGeZi Pro)', en: 'Ad, tracker and phishing filter (HaGeZi Pro)' },
  ads_hagezi_ultimate: { ru: 'Строгая фильтрация рекламы и трекеров (HaGeZi Ultimate)', en: 'Strict ad and tracker filter (HaGeZi Ultimate)' },
  ads_hagezi_light: { ru: 'Облегчённая фильтрация рекламы (HaGeZi Light)', en: 'Lightweight ad filter (HaGeZi Light)' },
  oisd_big: { ru: 'Сбалансированный фильтр рекламы и трекеров (OISD Big)', en: 'Balanced ad and tracker filter (OISD Big)' },
  android_ads_block: { ru: 'Блокировка рекламных SDK в играх и приложениях Android', en: 'Android in-app and game ad SDK filter' },
  telemetry_mobile_block: { ru: 'Блокировка мобильной телеметрии и трекинговых SDK', en: 'Mobile OS telemetry and analytics SDK filter' },
  gambling_block: { ru: 'Блокировка онлайн-казино, ставок и слотов', en: 'Gambling, betting and casino domain filter' },
  phishing_malware_block: { ru: 'Защита от фишинга, скама и вредоносных доменов', en: 'Phishing, scam and malware protection filter' },
  win_spy: { ru: 'Блокировка телеметрии и отчётов диагностики Windows', en: 'Windows telemetry and diagnostic endpoints filter' },
  xiaomi_smarttv_ads: { ru: 'Блокировка рекламы MIUI/HyperOS и Smart TV', en: 'Xiaomi MIUI/HyperOS and Smart TV ad filter' },
  et_spamhaus_block: { ru: 'Исходящий IP-фильтр угроз Emerging Threats и Spamhaus DROP', en: 'Emerging Threats and Spamhaus DROP IP blocklist' },
  hagezi_tif_ip_block: { ru: 'IP-фильтр вредоносных узлов HaGeZi Threat Intelligence', en: 'HaGeZi Threat Intelligence malicious IP blocklist' },
  botnet_attackers_ip_block: { ru: 'IP-фильтр ботнетов и атакующих узлов (IPsum, CINS, GreenSnow)', en: 'Botnet and attacker IP blocklist (IPsum, CINS, GreenSnow)' },
};

export function getDomainListHint(key: string): string {
  const entry = DOMAIN_LIST_HINTS[key];
  return entry ? tr(entry.ru, entry.en) : '';
}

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
    return pool.filter((item) => {
      const hint = DOMAIN_LIST_HINTS[item.key];
      return (
        item.key.toLowerCase().includes(q) ||
        item.label.toLowerCase().includes(q) ||
        (hint ? hint.ru.toLowerCase().includes(q) || hint.en.toLowerCase().includes(q) : false)
      );
    });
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

  const applyPreset = (presetKeys: readonly string[]) => {
    if (disabled) return;
    const merged = Array.from(new Set([...values, ...presetKeys]));
    const covered = new Set<string>();
    for (const parent of merged) {
      for (const child of SUPERSETS[parent] ?? []) covered.add(child);
    }
    onChange(merged.filter((k) => !covered.has(k)));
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
  const activeHintText = activeHintItem ? getDomainListHint(activeHintItem.key) : '';
  const activeHintSubsumed = activeHintItem ? subsumedBy.get(activeHintItem.key) : undefined;

  return (
    <div class="tachyon-ruleset-picker">
      <div class="tachyon-ruleset-picker__hint-bar">
        <div class="tachyon-ruleset-picker__hint-head">
          <span class="tachyon-ruleset-picker__hint-title">
            {activeHintItem
              ? `${activeHintItem.label} (${activeHintItem.key})`
              : tr('Каталог наборов правил (.trs)', 'Rule-set catalog (.trs)')}
          </span>
          {activeHintItem && activeHintSubsumed && activeHintSubsumed.length > 0 ? (
            <span class="tachyon-ruleset-picker__hint-badge is-subsumed">
              {tr(`Входит в: ${activeHintSubsumed.join(', ')}`, `Included in: ${activeHintSubsumed.join(', ')}`)}
            </span>
          ) : activeHintItem ? (
            <span
              class={`tachyon-ruleset-picker__hint-badge is-${activeHintItem.route}`}
            >
              {ROUTE_LABEL[activeHintItem.route]}
            </span>
          ) : null}
        </div>
        <div class="tachyon-ruleset-picker__hint-desc">
          {activeHintItem
            ? (activeHintText || `${TRS_BASE_URL}/${activeHintItem.key}.trs`)
            : tr(
                `Выбрано наборов: ${values.length}. Нажмите на значок «i» для предпросмотра записей.`,
                `Selected rule-sets: ${values.length}. Click "i" to preview entries.`,
              )}
        </div>
      </div>

      {values.length > 0 && (
        <div
          class="ty-row"
          data-selected-rulesets
          style={{ gap: '6px', flexWrap: 'wrap' }}
        >
          {values.map((key) => {
            const label = META_MAP.get(key)?.label ?? key;
            return (
              <span
                key={key}
                class="tachyon-ruleset-picker__chip is-selected"
                style={{ width: 'auto', display: 'inline-flex', alignItems: 'center', gap: '6px' }}
              >
                <span class="tachyon-ruleset-picker__chip-label">{label}</span>
                <button
                  type="button"
                  disabled={disabled}
                  aria-label={tr(`Убрать ${label}`, `Remove ${label}`)}
                  data-remove-ruleset={key}
                  style={{
                    border: 'none',
                    background: 'transparent',
                    color: 'inherit',
                    cursor: disabled ? 'default' : 'pointer',
                    padding: '0 2px',
                    lineHeight: 1,
                    fontSize: '14px',
                  }}
                  onClick={(event) => {
                    event.stopPropagation();
                    if (!disabled) {
                      onChange(values.filter((v) => v !== key));
                    }
                  }}
                >
                  ×
                </button>
              </span>
            );
          })}
        </div>
      )}

      <div class="tachyon-ruleset-picker__cats-block">
        <div class="tachyon-ruleset-picker__presets-bar">
          <div class="tachyon-ruleset-picker__cats">
            {CATEGORIES.map((cat) => {
              const catCount =
                cat.id === 'all'
                  ? 0
                  : cat.keys.filter((k) => selectedSet.has(k)).length;
              return (
                <button
                  key={cat.id}
                  type="button"
                  data-ruleset-cat={cat.id}
                  class={`tachyon-ruleset-picker__cat-btn${category === cat.id && !search ? ' is-active' : ''}`}
                  disabled={disabled}
                  onClick={() => {
                    setCategory(cat.id);
                    setSearch('');
                  }}
                >
                  {tr(cat.titleRu, cat.titleEn)}
                  {catCount > 0 ? ` (${catCount})` : ''}
                </button>
              );
            })}
          </div>
          <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
            <button
              type="button"
              class="tachyon-ruleset-picker__preset-btn"
              data-ruleset-preset="base_ru"
              disabled={disabled}
              onClick={() => applyPreset(BASE_RU_PRESET_KEYS)}
            >
              {tr('+ Базовый РФ', '+ Base RU')}
            </button>
            <button
              type="button"
              class="tachyon-ruleset-picker__preset-btn"
              data-ruleset-preset="ai"
              disabled={disabled}
              onClick={() => applyPreset(AI_PRESET_KEYS)}
            >
              {tr('Пресет: ИИ', 'Preset: AI')}
            </button>
            <button
              type="button"
              class="tachyon-ruleset-picker__preset-btn"
              data-ruleset-preset="media"
              disabled={disabled}
              onClick={() => applyPreset(MEDIA_PRESET_KEYS)}
            >
              {tr('+ Медиа', '+ Media')}
            </button>
            <button
              type="button"
              class="tachyon-ruleset-picker__preset-btn is-clear"
              disabled={disabled || values.length === 0}
              onClick={() => onChange([])}
            >
              {tr('Очистить', 'Clear')}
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
              const itemHint = getDomainListHint(item.key);
              return (
                <button
                  key={item.key}
                  type="button"
                  data-list-key={item.key}
                  disabled={disabled || subsumed}
                  title={
                    subsumed
                      ? tr(
                          `Уже включено в: ${parents?.join(', ')}${itemHint ? ` — ${itemHint}` : ''}`,
                          `Already covered by: ${parents?.join(', ')}${itemHint ? ` — ${itemHint}` : ''}`,
                        )
                      : itemHint || item.label
                  }
                  class={`tachyon-ruleset-picker__chip${selected ? ' is-selected' : ''}${subsumed ? ' is-subsumed' : ''}`}
                  onMouseEnter={() => setHoveredKey(item.key)}
                  onMouseLeave={() => setHoveredKey(null)}
                  onFocus={() => setHoveredKey(item.key)}
                  onBlur={() => setHoveredKey(null)}
                  onClick={() => toggleList(item.key)}
                >
                  <span class="tachyon-ruleset-picker__chip-label">
                    {item.label}
                  </span>
                  {subsumed ? (
                    <span
                      class="tachyon-ruleset-picker__chip-route is-subsumed"
                      data-subsumed-by={parents![0]}
                    >
                      {`⊂ ${parents![0]}`}
                    </span>
                  ) : (
                    <span
                      class={`tachyon-ruleset-picker__chip-route is-${item.route}`}
                    >
                      {ROUTE_LABEL[item.route]}
                    </span>
                  )}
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
