import { useMemo, useState } from 'preact/hooks';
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

const LIST_CATALOG: ListMeta[] = [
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
  { key: 'netflix', label: 'Netflix', route: 'vpn' },
  { key: 'streaming_west', label: 'Disney+, Max, Prime, Hulu, Plex', route: 'vpn' },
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
  { key: 'riot', label: 'Riot Games', route: 'vpn' },
  { key: 'xbox', label: 'Xbox Live / Game Pass', route: 'vpn' },
  { key: 'playstation', label: 'PlayStation Network', route: 'vpn' },
  { key: 'nintendo', label: 'Nintendo Switch', route: 'vpn' },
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
  { key: 'hetzner', label: 'Hetzner (подсети ДЦ)', route: 'vpn' },
  { key: 'ovh', label: 'OVHcloud (подсети ДЦ)', route: 'vpn' },
  { key: 'digitalocean', label: 'DigitalOcean (подсети ДЦ)', route: 'vpn' },
  { key: 'github', label: 'GitHub', route: 'vpn' },
  { key: 'docker', label: 'Docker Hub', route: 'vpn' },
  { key: 'jetbrains', label: 'JetBrains / Gradle', route: 'vpn' },
  { key: 'apple', label: 'Apple и iCloud', route: 'vpn' },
  { key: 'microsoft', label: 'Microsoft', route: 'vpn' },
  { key: 'google_services', label: 'Сервисы Google (без YouTube)', route: 'vpn' },
  { key: 'google_play', label: 'Google Play', route: 'vpn' },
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
  { key: 'ads_hagezi_pro', label: 'Реклама и трекеры — Hagezi Pro', route: 'block' },
  { key: 'ads_hagezi_ultimate', label: 'Hagezi Multi ULTIMATE', route: 'block' },
  { key: 'ads_hagezi_light', label: 'Hagezi Light', route: 'block' },
  { key: 'oisd_big', label: 'OISD Big', route: 'block' },
  { key: 'android_ads_block', label: 'Реклама в Android', route: 'block' },
  { key: 'phishing_malware_block', label: 'Фишинг и вредоносные сайты', route: 'block' },
  { key: 'telemetry_mobile_block', label: 'Мобильная телеметрия', route: 'block' },
  { key: 'win_spy', label: 'Телеметрия Windows', route: 'block' },
  { key: 'xiaomi_smarttv_ads', label: 'Реклама Xiaomi / Smart TV', route: 'block' },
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
      'netflix',
      'streaming_west',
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
      'riot',
      'xbox',
      'playstation',
      'nintendo',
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
      'hetzner',
      'ovh',
      'digitalocean',
      'github',
      'docker',
      'jetbrains',
      'apple',
      'microsoft',
      'google_services',
      'google_play',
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
    titleRu: 'Фильтрация рекламы',
    titleEn: 'Ad Filtering',
    keys: [
      'ads_hagezi_pro',
      'ads_hagezi_ultimate',
      'ads_hagezi_light',
      'oisd_big',
      'android_ads_block',
      'phishing_malware_block',
      'telemetry_mobile_block',
      'win_spy',
      'xiaomi_smarttv_ads',
    ],
  },
  {
    id: 'all',
    titleRu: 'Все',
    titleEn: 'All',
    keys: LIST_CATALOG.map((item) => item.key),
  },
];

const SUPERSETS: Readonly<Record<string, readonly string[]>> = {
  ru_blocked_all: ['antifilter'],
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
    'supercell',
    'escapefromtarkov',
    'faceit',
  ],
  zoom_teams: ['google_meet'],
  twitch: ['twitch_ads'],
};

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
    const modalId = openModal({
      title: `${item.label} (.trs)`,
      size: 'md',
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
      const message =
        err instanceof Error
          ? err.message
          : tr('Не удалось загрузить список', 'Failed to load list preview');
      openModal({
        id: modalId,
        title: `${item.label} (.trs)`,
        size: 'md',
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
