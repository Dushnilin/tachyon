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
      ['cloudflare', 'Cloudflare (CDN и подсети)'],
      ['cloudfront', 'Amazon CloudFront'],
      ['aws', 'AWS (подсети ДЦ)'],
      ['gcp', 'Google Cloud (подсети ДЦ)'],
      ['akamai', 'Akamai CDN'],
      ['fastly', 'Fastly CDN'],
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
