// @ts-nocheck
/* eslint-disable */
export interface TvSkipCategoryOption {
  id: string;
  labelEn: string;
  labelRu: string;
}

export interface DiscoveredTvView {
  name: string;
  screen_id: string;
  location: string;
  ip?: string;
  youtube_state?: string;
  pairable?: boolean;
  source?: string;
}

export interface TvDeviceRuntimeView {
  id: string;
  name?: string;
  screen_id?: string;
  enabled?: boolean;
  online?: boolean;
  connected?: boolean;
  playback_state?: string;
  video_id?: string;
  channel_name?: string;
  current_time_secs?: number;
  ad_playing?: boolean;
  muted_by_us?: boolean;
  skipped_segments?: number;
  skipped_ads?: number;
  muted_ads?: number;
  last_error?: string;
}

export const TV_SKIP_CATEGORIES: readonly TvSkipCategoryOption[] = [
  {
    id: 'sponsor',
    labelEn: 'Sponsor segments',
    labelRu: 'Спонсорские вставки',
  },
  {
    id: 'selfpromo',
    labelEn: 'Self-promotion / merch',
    labelRu: 'Самореклама и мерч',
  },
  {
    id: 'interaction',
    labelEn: 'Subscribe / like reminders',
    labelRu: 'Призывы подписаться',
  },
  { id: 'intro', labelEn: 'Intro / animation', labelRu: 'Заставки и интро' },
  { id: 'outro', labelEn: 'Endcards / credits', labelRu: 'Финальные титры' },
  { id: 'preview', labelEn: 'Recap / preview', labelRu: 'Анонсы и повторы' },
  {
    id: 'music_offtopic',
    labelEn: 'Non-music in music videos',
    labelRu: 'Немузыкальные вставки в клипах',
  },
  {
    id: 'filler',
    labelEn: 'Filler tangent',
    labelRu: 'Оффтоп и затянутые паузы',
  },
] as const;

export function normalizeTvPairingCode(raw: string): string | null {
  const digits = String(raw || '').replace(/\D+/g, '');
  if (digits.length < 9 || digits.length > 12) {
    return null;
  }
  return digits.replace(/(\d{3})(?=\d)/g, '$1 ');
}

export function extractRawTvPairingDigits(raw: string): string {
  return String(raw || '').replace(/\D+/g, '');
}

export function parseChannelWhitelist(raw: string): string[] {
  const seen = new Set<string>();
  const result: string[] = [];
  for (const part of String(raw || '').split(/[\n,;]+/)) {
    const clean = part.trim();
    if (!clean) continue;
    const key = clean.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    result.push(clean);
  }
  return result;
}

export function formatPlaybackSeconds(seconds?: number): string {
  if (typeof seconds !== 'number' || !Number.isFinite(seconds) || seconds < 0) {
    return '0:00';
  }
  const total = Math.floor(seconds);
  const mins = Math.floor(total / 60);
  const secs = total % 60;
  return `${mins}:${secs < 10 ? '0' : ''}${secs}`;
}

export function formatTvDeviceStatus(
  dev: TvDeviceRuntimeView,
  isRu: boolean,
): string {
  if (!dev.enabled) {
    return isRu ? 'Отключён' : 'Disabled';
  }
  if (dev.ad_playing) {
    return isRu
      ? dev.muted_by_us
        ? 'Реклама (звук приглушён)'
        : 'Идёт реклама'
      : dev.muted_by_us
        ? 'Ad playing (muted)'
        : 'Ad playing';
  }
  if (dev.connected) {
    const state = dev.playback_state || (dev.video_id ? 'playing' : 'idle');
    const timeStr =
      typeof dev.current_time_secs === 'number' && dev.current_time_secs > 0
        ? ` · ${formatPlaybackSeconds(dev.current_time_secs)}`
        : '';
    if (dev.video_id) {
      return isRu
        ? `Подключён (${state})${timeStr}`
        : `Connected (${state})${timeStr}`;
    }
    return isRu ? 'Подключён (ожидание видео)' : 'Connected (idle)';
  }
  if (dev.online) {
    return isRu ? 'В сети (ожидает YouTube)' : 'Online (waiting for YouTube)';
  }
  return isRu ? 'Не в сети' : 'Offline';
}
