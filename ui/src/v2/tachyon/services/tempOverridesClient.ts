// @ts-nocheck
/* eslint-disable */
import { executeShellCommand } from '../../helpers';
import { hasEditionFeature } from '../helpers/edition';
import { logger } from './logger.service';

export interface TempOverrideEntry {
  section_id: string;
  section_label?: string;
  target_tag: string;
  revert_tag: string;
  created_at: number;
  expires_at: number;
  remaining_secs: number;
  ttl_secs: number;
  reason: string;
}

export const TEMP_OVERRIDE_PRESETS = [
  { labelRu: '5 мин', labelEn: '5m', secs: 300 },
  { labelRu: '15 мин', labelEn: '15m', secs: 900 },
  { labelRu: '30 мин', labelEn: '30m', secs: 1800 },
  { labelRu: '1 час', labelEn: '1h', secs: 3600 },
  { labelRu: '4 часа', labelEn: '4h', secs: 14400 },
] as const;

export function isTempOverridesSupported(): boolean {
  if (
    typeof __TACHYON_EDITION__ === 'string' &&
    __TACHYON_EDITION__ !== 'full'
  ) {
    return false;
  }
  return hasEditionFeature('monitoring_full');
}

export function formatRemainingTtl(remainingSecs: number): string {
  const safe = Math.max(0, Math.floor(remainingSecs));
  const isRu =
    typeof document !== 'undefined' &&
    (document.documentElement?.lang || '').toLowerCase().startsWith('ru');
  if (safe < 60) {
    return `${safe} ${isRu ? 'с' : 's'}`;
  }
  const mins = Math.ceil(safe / 60);
  if (mins < 60) {
    return `${mins} ${isRu ? 'мин' : 'm'}`;
  }
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  if (remMins === 0) {
    return `${hours} ${isRu ? 'ч' : 'h'}`;
  }
  return `${hours}${isRu ? 'ч' : 'h'} ${remMins}${isRu ? 'м' : 'm'}`;
}

function parseJsonResponse<T>(raw: string, fallback: T): T {
  try {
    const trimmed = (raw || '').trim();
    const match = trimmed.match(/(\{[\s\S]*\}|\[[\s\S]*\])/);
    if (!match) return fallback;
    return JSON.parse(match[0]) as T;
  } catch (err) {
    logger.warn('[TEMP_OVERRIDES] JSON parse failed:', err);
    return fallback;
  }
}

export async function fetchTempOverrides(
  binaryPath = '/usr/bin/tachyon',
): Promise<TempOverrideEntry[]> {
  if (!isTempOverridesSupported()) {
    return [];
  }
  try {
    const res = await executeShellCommand({
      command: binaryPath,
      args: ['clash_api', 'get_temp_overrides'],
      timeout: 5000,
    });
    if (res.code === 0 && res.stdout) {
      const parsed = parseJsonResponse<{
        overrides?: TempOverrideEntry[];
      }>(res.stdout, {});
      return Array.isArray(parsed.overrides) ? parsed.overrides : [];
    }
  } catch (err) {
    logger.warn('[TEMP_OVERRIDES] fetch failed:', err);
  }
  return [];
}

export async function setTempOverride(
  sectionId: string,
  targetTag: string,
  ttlSecs: number,
  reason = 'ui',
  binaryPath = '/usr/bin/tachyon',
): Promise<{
  ok: boolean;
  override?: TempOverrideEntry;
  error?: string;
}> {
  if (!isTempOverridesSupported()) {
    return {
      ok: false,
      error: 'Temporary routing overrides require Tachyon Full edition',
    };
  }
  try {
    const res = await executeShellCommand({
      command: binaryPath,
      args: [
        'clash_api',
        'set_temp_override',
        sectionId,
        targetTag,
        String(Math.round(ttlSecs)),
        reason,
      ],
      timeout: 8000,
    });
    const parsed = parseJsonResponse<{
      success?: boolean;
      ok?: boolean;
      override?: TempOverrideEntry;
      error?: string;
    }>(res.stdout || '', {});
    const ok =
      res.code === 0 && parsed.success !== false && parsed.ok !== false;
    return {
      ok,
      override: parsed.override,
      error:
        parsed.error ||
        (!ok ? res.stderr || 'Failed to apply override' : undefined),
    };
  } catch (err) {
    return {
      ok: false,
      error: err instanceof Error ? err.message : String(err),
    };
  }
}

export async function clearTempOverride(
  sectionId: string,
  binaryPath = '/usr/bin/tachyon',
): Promise<{
  ok: boolean;
  reverted?: boolean;
  restored_tag?: string | null;
  error?: string;
}> {
  if (!isTempOverridesSupported()) {
    return {
      ok: false,
      error: 'Temporary routing overrides require Tachyon Full edition',
    };
  }
  try {
    const res = await executeShellCommand({
      command: binaryPath,
      args: ['clash_api', 'clear_temp_override', sectionId],
      timeout: 8000,
    });
    const parsed = parseJsonResponse<{
      success?: boolean;
      reverted?: boolean;
      restored_tag?: string | null;
      error?: string;
    }>(res.stdout || '', {});
    const ok = res.code === 0 && parsed.success !== false;
    return {
      ok,
      reverted: parsed.reverted,
      restored_tag: parsed.restored_tag ?? null,
      error:
        parsed.error ||
        (!ok ? res.stderr || 'Failed to clear override' : undefined),
    };
  } catch (err) {
    return {
      ok: false,
      error: err instanceof Error ? err.message : String(err),
    };
  }
}
