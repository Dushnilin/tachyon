/* @tachyon-full-only:start */
import { tr } from '../../../i18n';

export type FuzzerTabId =
  | 'benchmark'
  | 'inspector'
  | 'patterns'
  | 'custom'
  | 'ai'
  | 'history'
  | 'scoreboard';

export interface FuzzerRuleSection {
  id: string;
  label: string;
  action?: string;
  isGlobal?: boolean;
  domains?: string[];
  communityLists?: string[];
  ruleSets?: string[];
}

export interface FuzzerSubProbe {
  target_name?: string;
  success?: boolean;
  ttfb_ms?: number;
  error?: string;
}

export interface FuzzerStrategyResult {
  id: string;
  name: string;
  engine: string;
  args: string;
  success: boolean;
  ttfb_ms: number;
  jitter_ms?: number;
  speed_kbps: number;
  data_bytes?: number;
  score: number;
  passed_endpoints?: number;
  total_endpoints?: number;
  sub_probes?: FuzzerSubProbe[];
  error?: string;
  is_best?: boolean;
}

export interface FuzzerDeviceProfile {
  id: string;
  name: string;
  name_en?: string;
  quic_policy?: string;
  description?: string;
}

export interface SelectedLanDeviceForFuzzer {
  ip: string;
  mac: string;
  name: string;
  inferredProfile: string;
}

export interface FuzzerCustomStrategy {
  name: string;
  args: string;
  engine?: string;
}

export interface FuzzerDesyncPatterns {
  modes: string[];
  split_poses: Array<string | number>;
  fake_ttls: number[];
  fake_snis: string[];
  repeats: number[];
  split_delays: number[];
  udp_fakes: boolean[];
}

export interface FuzzerPatternsConfig {
  desync: FuzzerDesyncPatterns;
  custom_strategies: FuzzerCustomStrategy[];
}

export interface FuzzerModalOptions {
  initialRuleSection?: string;
  initialCustomDomains?: string[];
  onApplyStrategy?: (
    engine: string,
    args: string,
    strategy: FuzzerStrategyResult,
  ) => void | Promise<void>;
}

export const DEFAULT_DESYNC_PATTERNS: FuzzerDesyncPatterns = {
  modes: ['fake_split', 'tlsrec', 'disorder', 'split', 'fake', 'oob'],
  split_poses: ['midsld', 'sni', 1, 2],
  fake_ttls: [3, 4, 5, 6, 8],
  fake_snis: ['www.google.com', 'dl.google.com', 'ya.ru'],
  repeats: [1, 2, 3, 4],
  split_delays: [1, 2, 3],
  udp_fakes: [true, false],
};

export function targetSuiteOptions(): Array<{ value: string; label: string }> {
  return [
    { value: 'youtube_suite', label: tr('YouTube (Web + 4K Stream + CDN)', 'YouTube (Web + 4K Stream + CDN)') },
    { value: 'discord_suite', label: tr('Discord (Gateway + Voice + CDN)', 'Discord (Gateway + Voice + CDN)') },
    { value: 'cs2_faceit_suite', label: tr('CS2 / Faceit / Cybershoke (Web + API + UDP)', 'CS2 / Faceit / Cybershoke (Web + API + UDP)') },
    { value: 'gaming_udp_suite', label: tr('Игровой и голосовой UDP (STUN + Source)', 'Gaming & Voice UDP (STUN + Source)') },
    { value: 'twitch_suite', label: tr('Twitch (Live Stream + HLS CDN)', 'Twitch (Live Stream + HLS CDN)') },
    { value: 'twitter_suite', label: tr('X / Twitter (API + Media CDN)', 'X / Twitter (API + Media CDN)') },
    { value: 'chatgpt_suite', label: tr('ChatGPT / OpenAI', 'ChatGPT / OpenAI Suite') },
    { value: 'instagram_suite', label: tr('Instagram / Meta (Web + CDN)', 'Instagram / Meta (Web + CDN)') },
    { value: 'telegram_suite', label: tr('Telegram (Web + Bot API)', 'Telegram (Web + Bot API)') },
    { value: 'rutracker_suite', label: tr('RuTracker', 'RuTracker Suite') },
    { value: 'quic_http3', label: tr('QUIC / HTTP/3 (UDP 443)', 'QUIC / HTTP/3 (UDP 443)') },
    { value: 'custom', label: tr('Свои URL / домены...', 'Custom Target URL(s)...') },
  ];
}

export function inspectTargetOptions(): Array<{ value: string; label: string }> {
  return [
    { value: 'youtube_suite', label: 'YouTube (community-youtube.trs)' },
    { value: 'discord_suite', label: 'Discord (community-discord.trs)' },
    { value: 'cloudfront', label: 'CloudFront CDN' },
    { value: 'cloudflare', label: 'Cloudflare CDN' },
    { value: 'meta', label: 'Meta / Instagram' },
    { value: 'telegram', label: 'Telegram' },
    { value: 'twitter', label: 'X / Twitter' },
    { value: 'twitch', label: 'Twitch' },
    { value: 'roblox', label: 'Roblox' },
    { value: 'ai_all', label: tr('AI-сервисы', 'AI Services') },
    { value: 'custom', label: tr('Свои домены', 'Custom Domains') },
  ];
}

export const FALLBACK_DEVICE_PROFILES: readonly FuzzerDeviceProfile[] = [
  {
    id: 'auto',
    name: 'Общий / Авто (все устройства)',
    name_en: 'Auto / All Devices',
    quic_policy: 'optional',
    description: 'Универсальный профиль: проверка Web TLS + потоковый CDN + опциональный QUIC/HTTP3',
  },
  {
    id: 'desktop',
    name: 'ПК / Браузер (Chrome, Firefox, macOS/Linux)',
    name_en: 'Desktop / Browser',
    quic_policy: 'preferred',
    description: 'Приоритет гибридным стратегиям и сегментации крупных TLS ClientHello',
  },
  {
    id: 'mobile_android',
    name: 'Android (телефон / планшет)',
    name_en: 'Android Mobile',
    quic_policy: 'required',
    description: 'Упор на мобильный клиент: TLS + API + проверка QUIC UDP 443',
  },
  {
    id: 'mobile_ios',
    name: 'iPhone / iPad (iOS)',
    name_en: 'iPhone / iPad (iOS)',
    quic_policy: 'preferred',
    description: 'Оптимизация под iOS и чистую TCP-сегментацию без агрессивных OOB-флагов',
  },
  {
    id: 'smart_tv',
    name: 'Smart TV (LG WebOS, Samsung Tizen, Android TV, Apple TV)',
    name_en: 'Smart TV',
    quic_policy: 'disabled',
    description: 'Без UDP/QUIC (для стабильного буфера на ТВ), упор на потоковый CDN и ClientHello',
  },
  {
    id: 'console',
    name: 'Игровые консоли (PS5, Xbox, Switch)',
    name_en: 'Game Consoles',
    quic_policy: 'disabled',
    description: 'Без сложных OOB/MD5-флагов, надёжный TCP-handshake для консольных плееров',
  },
];

export function inferDeviceProfileFromClient(hint: { hostname?: string; mac?: string }): string {
  const s = `${hint.hostname ?? ''} ${hint.mac ?? ''}`.toLowerCase();
  if (/tizen|webos|bravia|hisense|philips|smart[-_ ]?tv|android[-_ ]?tv|apple[-_ ]?tv|mi[-_ ]?box|shield|chromecast|roku|lg[-_ ]?tv|samsung[-_ ]?tv|\btv\b/.test(s)) {
    return 'smart_tv';
  }
  if (/ps4|ps5|playstation|xbox|nintendo|switch|steamdeck/.test(s)) {
    return 'console';
  }
  if (/iphone|ipad|ipod|\bios\b|macbook|imac/.test(s)) {
    return /macbook|imac/.test(s) ? 'desktop' : 'mobile_ios';
  }
  if (/android|pixel|redmi|xiaomi|poco|oneplus|realme|honor|huawei|galaxy[-_ ]?(s|a|m|z|tab)|samsung/.test(s)) {
    return 'mobile_android';
  }
  if (/desktop|laptop|pc|workstation|win10|win11|windows|ubuntu|linux/.test(s)) {
    return 'desktop';
  }
  return 'auto';
}

export function resolveEffectiveDeviceProfile(
  selectedProfile: string,
  devices: SelectedLanDeviceForFuzzer[],
): string {
  if (selectedProfile && selectedProfile !== 'auto') return selectedProfile;
  const counts = new Map<string, number>();
  for (const dev of devices) {
    if (!dev.inferredProfile || dev.inferredProfile === 'auto') continue;
    counts.set(dev.inferredProfile, (counts.get(dev.inferredProfile) ?? 0) + 1);
  }
  let best = 'auto';
  let bestCount = 0;
  counts.forEach((cnt, prof) => {
    if (cnt > bestCount) {
      best = prof;
      bestCount = cnt;
    }
  });
  return best;
}

export function buildFuzzerApplyDevicePayload(params: {
  args: string;
  selectedProfile: string;
  selectedDevices: SelectedLanDeviceForFuzzer[];
  target: string;
  baseSectionId?: string;
  strategyName?: string;
}) {
  const effectiveProfile = resolveEffectiveDeviceProfile(params.selectedProfile, params.selectedDevices);
  const label =
    params.selectedDevices.length === 1
      ? params.selectedDevices[0].name || params.selectedDevices[0].ip || params.selectedDevices[0].mac || effectiveProfile
      : params.selectedDevices.length > 1
        ? `${params.selectedDevices[0].name || params.selectedDevices[0].ip} +${params.selectedDevices.length - 1}`
        : effectiveProfile || 'device';

  return {
    args: params.args,
    device_profile: effectiveProfile,
    device_label: label,
    source_ips: Array.from(new Set(params.selectedDevices.map((d) => d.ip.trim()).filter(Boolean))),
    source_macs: Array.from(new Set(params.selectedDevices.map((d) => d.mac.trim()).filter(Boolean))),
    target: params.target,
    base_section_id: params.baseSectionId ?? '',
    strategy_name: params.strategyName ?? '',
  };
}

export function normalizeCustomTargetsInput(
  raw: string,
): { ok: true; normalized: string; count: number } | { ok: false; error: string } {
  const parts = raw
    .split(/[\r\n,;\t ]+/)
    .map((s) => s.trim())
    .filter(Boolean);

  if (parts.length === 0) {
    return {
      ok: false,
      error: tr('Укажите хотя бы один домен или URL', 'Please enter at least one domain or URL'),
    };
  }

  const forbiddenCharsRe = /[\s'"\\`$;&|<>()[\]{}]/;
  const hostRe = /^([A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?\.)+[A-Za-z]{2,63}$|^([0-9]{1,3}\.){3}[0-9]{1,3}$/;
  const normalizedList: string[] = [];
  const seen = new Set<string>();

  for (const rawTok of parts) {
    const cleaned = rawTok.replace(/^\*\./, '').replace(/^\.+/, '');
    if (!cleaned || forbiddenCharsRe.test(cleaned)) {
      return {
        ok: false,
        error: `${tr('Некорректный домен или URL', 'Invalid target domain or URL')}: ${rawTok}`,
      };
    }
    const protoMatch = cleaned.match(/^(https?|udp):\/\/(.+)$/i);
    let candidate = '';
    if (protoMatch) {
      const scheme = protoMatch[1].toLowerCase();
      const rest = protoMatch[2];
      const hp = rest.match(/^([^/:]+)(?::([0-9]{1,5}))?(\/.*)?$/);
      if (!hp || !hostRe.test(hp[1])) {
        return {
          ok: false,
          error: `${tr('Некорректный домен или URL', 'Invalid target domain or URL')}: ${rawTok}`,
        };
      }
      if (hp[2] && (Number(hp[2]) < 1 || Number(hp[2]) > 65535)) {
        return {
          ok: false,
          error: `${tr('Некорректный порт', 'Invalid port')}: ${rawTok}`,
        };
      }
      candidate = `${scheme}://${rest}`;
    } else {
      if (cleaned.includes('://')) {
        return {
          ok: false,
          error: `${tr('Некорректный домен или URL', 'Invalid target domain or URL')}: ${rawTok}`,
        };
      }
      const bare = cleaned.match(/^([^/:]+)(?::([0-9]{1,5}))?(\/.*)?$/);
      if (!bare || !hostRe.test(bare[1])) {
        return {
          ok: false,
          error: `${tr('Некорректный домен или URL', 'Invalid target domain or URL')}: ${rawTok}`,
        };
      }
      if (bare[2] && (Number(bare[2]) < 1 || Number(bare[2]) > 65535)) {
        return {
          ok: false,
          error: `${tr('Некорректный порт', 'Invalid port')}: ${rawTok}`,
        };
      }
      candidate = `https://${bare[1]}${bare[2] ? `:${bare[2]}` : ''}${bare[3] ?? ''}`;
    }
    if (!seen.has(candidate)) {
      seen.add(candidate);
      normalizedList.push(candidate);
    }
  }

  return { ok: true, normalized: normalizedList.join('\n'), count: normalizedList.length };
}
/* @tachyon-full-only:end */
