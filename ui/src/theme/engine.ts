import { endpoints } from '../api/endpoints';
import {
  BG_ANIMATION_STORAGE_KEY,
  BUILTIN_THEMES,
  DEFAULT_DARK_THEME_ID,
  DEFAULT_LIGHT_THEME_ID,
  DEFAULT_SCHEDULE_END,
  DEFAULT_SCHEDULE_START,
  DEFAULT_THEME_ID,
  FONT_MONO_PRESETS,
  FONT_MONO_STORAGE_KEY,
  FONT_SANS_PRESETS,
  FONT_SANS_STORAGE_KEY,
  FONT_SIZE_PRESETS,
  FONT_SIZE_STORAGE_KEY,
  THEME_DARK_ID_STORAGE_KEY,
  THEME_ID_STORAGE_KEY,
  THEME_LIGHT_ID_STORAGE_KEY,
  THEME_MODE_STORAGE_KEY,
  THEME_SCHEDULE_END_STORAGE_KEY,
  THEME_SCHEDULE_START_STORAGE_KEY,
  computeThemeCssVars,
  computeTypographyCssVars,
  loadCustomThemes,
  type FontMonoPresetId,
  type FontSansPresetId,
  type FontSizePresetId,
  type TachyonThemeDefinition,
  type ThemeAutoMode,
} from './catalog';

export interface ThemeConfig {
  themeId: string;
  mode: ThemeAutoMode;
  lightThemeId: string;
  darkThemeId: string;
  scheduleStart: string;
  scheduleEnd: string;
  fontSans: FontSansPresetId;
  fontMono: FontMonoPresetId;
  fontSize: FontSizePresetId;
  bgAnimation: boolean;
}

const DEFAULT_CONFIG: ThemeConfig = {
  themeId: DEFAULT_THEME_ID,
  mode: 'manual',
  lightThemeId: DEFAULT_LIGHT_THEME_ID,
  darkThemeId: DEFAULT_DARK_THEME_ID,
  scheduleStart: DEFAULT_SCHEDULE_START,
  scheduleEnd: DEFAULT_SCHEDULE_END,
  fontSans: 'system',
  fontMono: 'system',
  fontSize: 'normal',
  bgAnimation: true,
};

function writeStorageIfChanged(key: string, value: string): void {
  if (typeof localStorage === 'undefined') return;
  try {
    if (localStorage.getItem(key) !== value) {
      localStorage.setItem(key, value);
    }
  } catch {
    // Ignore storage quota errors.
  }
}

export function getAllThemes(): TachyonThemeDefinition[] {
  return [...BUILTIN_THEMES, ...loadCustomThemes()];
}

function getThemeById(id?: string | null): TachyonThemeDefinition {
  const target = String(id ?? '').trim();
  return getAllThemes().find((item) => item.id === target) ?? BUILTIN_THEMES[0];
}

function parseMinutes(hhmm: string, fallbackMinutes: number): number {
  const match = /^(\d{1,2}):(\d{2})$/.exec(hhmm.trim());
  if (!match) return fallbackMinutes;
  const h = Number(match[1]);
  const m = Number(match[2]);
  if (h < 0 || h > 23 || m < 0 || m > 59) return fallbackMinutes;
  return h * 60 + m;
}

function normalizeTime(raw: string | null, fallback: string): string {
  const match = /^(\d{1,2}):(\d{2})$/.exec(String(raw ?? '').trim());
  if (!match) return fallback;
  const h = Number(match[1]);
  const m = Number(match[2]);
  if (h < 0 || h > 23 || m < 0 || m > 59) return fallback;
  return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}`;
}

function isNightNow(startHHMM: string, endHHMM: string, now: Date): boolean {
  const start = parseMinutes(startHHMM, 22 * 60);
  const end = parseMinutes(endHHMM, 7 * 60);
  if (start === end) return false;
  const cur = now.getHours() * 60 + now.getMinutes();
  return start < end ? cur >= start && cur < end : cur >= start || cur < end;
}

function systemPrefersDark(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return true;
  }
  try {
    return Boolean(window.matchMedia('(prefers-color-scheme: dark)').matches);
  } catch {
    return true;
  }
}

export function loadThemeConfig(): ThemeConfig {
  if (typeof localStorage === 'undefined') return { ...DEFAULT_CONFIG };
  try {
    const rawTheme = String(localStorage.getItem(THEME_ID_STORAGE_KEY) ?? '').trim();
    const rawMode = String(localStorage.getItem(THEME_MODE_STORAGE_KEY) ?? '').trim();
    const mode: ThemeAutoMode =
      rawMode === 'system' || rawMode === 'schedule' ? rawMode : 'manual';
    const rawSans = String(localStorage.getItem(FONT_SANS_STORAGE_KEY) ?? '').trim();
    const rawMono = String(localStorage.getItem(FONT_MONO_STORAGE_KEY) ?? '').trim();
    const rawSize = String(localStorage.getItem(FONT_SIZE_STORAGE_KEY) ?? '').trim();

    return {
      themeId: rawTheme ? getThemeById(rawTheme).id : DEFAULT_THEME_ID,
      mode,
      lightThemeId: getThemeById(
        localStorage.getItem(THEME_LIGHT_ID_STORAGE_KEY) || DEFAULT_LIGHT_THEME_ID,
      ).id,
      darkThemeId: getThemeById(
        localStorage.getItem(THEME_DARK_ID_STORAGE_KEY) || DEFAULT_DARK_THEME_ID,
      ).id,
      scheduleStart: normalizeTime(
        localStorage.getItem(THEME_SCHEDULE_START_STORAGE_KEY),
        DEFAULT_SCHEDULE_START,
      ),
      scheduleEnd: normalizeTime(
        localStorage.getItem(THEME_SCHEDULE_END_STORAGE_KEY),
        DEFAULT_SCHEDULE_END,
      ),
      fontSans: FONT_SANS_PRESETS.some((p) => p.id === rawSans)
        ? (rawSans as FontSansPresetId)
        : DEFAULT_CONFIG.fontSans,
      fontMono: FONT_MONO_PRESETS.some((p) => p.id === rawMono)
        ? (rawMono as FontMonoPresetId)
        : DEFAULT_CONFIG.fontMono,
      fontSize: FONT_SIZE_PRESETS.some((p) => p.id === rawSize)
        ? (rawSize as FontSizePresetId)
        : DEFAULT_CONFIG.fontSize,
      bgAnimation: localStorage.getItem(BG_ANIMATION_STORAGE_KEY) !== 'false',
    };
  } catch {
    return { ...DEFAULT_CONFIG };
  }
}

export function resolveThemeId(cfg: ThemeConfig, now: Date = new Date()): string {
  if (cfg.mode === 'system') {
    return systemPrefersDark() ? cfg.darkThemeId : cfg.lightThemeId;
  }
  if (cfg.mode === 'schedule') {
    return isNightNow(cfg.scheduleStart, cfg.scheduleEnd, now)
      ? cfg.darkThemeId
      : cfg.lightThemeId;
  }
  return cfg.themeId;
}

export function resolveActiveTheme(
  cfg: ThemeConfig = loadThemeConfig(),
  now: Date = new Date(),
): TachyonThemeDefinition {
  return getThemeById(resolveThemeId(cfg, now));
}

export function applyThemeConfig(
  patch?: Partial<ThemeConfig>,
): TachyonThemeDefinition {
  const merged: ThemeConfig = {
    ...loadThemeConfig(),
    ...(patch ?? {}),
  };
  const theme = getThemeById(resolveThemeId(merged));

  if (typeof document !== 'undefined' && document.documentElement) {
    const root = document.documentElement;
    const vars = {
      ...computeThemeCssVars(theme),
      ...computeTypographyCssVars({
        sans: merged.fontSans,
        mono: merged.fontMono,
        size: merged.fontSize,
      }),
    };
    for (const [key, val] of Object.entries(vars)) {
      if (root.style.getPropertyValue(key) !== val) {
        root.style.setProperty(key, val);
      }
    }
    root.setAttribute('data-tachyon-theme', theme.id);
    root.setAttribute('data-tachyon-theme-scheme', theme.scheme);
    root.setAttribute('data-darkmode', theme.scheme === 'light' ? 'false' : 'true');
    root.setAttribute('data-tachyon-font-sans', merged.fontSans);
    root.setAttribute('data-tachyon-font-mono', merged.fontMono);
    root.setAttribute('data-tachyon-font-size', merged.fontSize);
    root.setAttribute(
      'data-tachyon-bg-animation',
      merged.bgAnimation ? 'true' : 'false',
    );
    if (document.head) {
      let meta = document.head.querySelector(
        'meta[name="color-scheme"]',
      ) as HTMLMetaElement | null;
      if (!meta) {
        meta = document.createElement('meta');
        meta.name = 'color-scheme';
        document.head.insertBefore(meta, document.head.firstChild);
      }
      meta.content = theme.scheme === 'light' ? 'light' : 'dark';
    }
  }

  return theme;
}

export async function saveThemeConfig(
  patch: Partial<ThemeConfig>,
): Promise<ThemeConfig> {
  const next: ThemeConfig = {
    ...loadThemeConfig(),
    ...patch,
  };
  next.themeId = getThemeById(next.themeId).id;
  next.lightThemeId = getThemeById(next.lightThemeId).id;
  next.darkThemeId = getThemeById(next.darkThemeId).id;

  writeStorageIfChanged(THEME_ID_STORAGE_KEY, next.themeId);
  writeStorageIfChanged(THEME_MODE_STORAGE_KEY, next.mode);
  writeStorageIfChanged(THEME_LIGHT_ID_STORAGE_KEY, next.lightThemeId);
  writeStorageIfChanged(THEME_DARK_ID_STORAGE_KEY, next.darkThemeId);
  writeStorageIfChanged(THEME_SCHEDULE_START_STORAGE_KEY, next.scheduleStart);
  writeStorageIfChanged(THEME_SCHEDULE_END_STORAGE_KEY, next.scheduleEnd);
  writeStorageIfChanged(FONT_SANS_STORAGE_KEY, next.fontSans);
  writeStorageIfChanged(FONT_MONO_STORAGE_KEY, next.fontMono);
  writeStorageIfChanged(FONT_SIZE_STORAGE_KEY, next.fontSize);
  writeStorageIfChanged(
    BG_ANIMATION_STORAGE_KEY,
    next.bgAnimation ? 'true' : 'false',
  );

  const applied = applyThemeConfig(next);
  try {
    await endpoints.prefs.save({ accent_theme: applied.id });
  } catch {
    // Keep local theme applied even if remote preference sync fails offline.
  }
  return next;
}
