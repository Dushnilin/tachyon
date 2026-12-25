import { signal } from '@preact/signals';
import {
  BG_ANIMATION_STORAGE_KEY,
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
  findThemeById,
  type FontMonoPresetId,
  type FontSansPresetId,
  type FontSizePresetId,
  type TachyonThemeDefinition,
  type ThemeAutoMode,
} from './catalog';

function readStorage(key: string): string | null {
  try {
    return typeof localStorage !== 'undefined'
      ? localStorage.getItem(key)
      : null;
  } catch {
    return null;
  }
}

function writeStorage(key: string, value: string): void {
  try {
    if (typeof localStorage !== 'undefined' && localStorage.getItem(key) !== value) {
      localStorage.setItem(key, value);
    }
  } catch {
    // Ignore storage quota or sandbox errors.
  }
}

function parseMinutes(hhmm: string): number {
  const m = /^(\d{1,2}):(\d{2})$/.exec(hhmm.trim());
  if (!m) return 0;
  return (Number(m[1]) % 24) * 60 + (Number(m[2]) % 60);
}

function isDarkBySchedule(start: string, end: string, now = new Date()): boolean {
  const cur = now.getHours() * 60 + now.getMinutes();
  const s = parseMinutes(start);
  const e = parseMinutes(end);
  if (s === e) return false;
  return s < e ? cur >= s && cur < e : cur >= s || cur < e;
}

function resolveSystemDark(): boolean {
  if (typeof window === 'undefined' || !window.matchMedia) return true;
  return window.matchMedia('(prefers-color-scheme: dark)').matches;
}

export const themeId = signal<string>(
  readStorage(THEME_ID_STORAGE_KEY) || DEFAULT_THEME_ID,
);
export const themeMode = signal<ThemeAutoMode>(
  (readStorage(THEME_MODE_STORAGE_KEY) as ThemeAutoMode) || 'manual',
);
export const fontSans = signal<FontSansPresetId>(
  (readStorage(FONT_SANS_STORAGE_KEY) as FontSansPresetId) || 'system',
);
export const fontMono = signal<FontMonoPresetId>(
  (readStorage(FONT_MONO_STORAGE_KEY) as FontMonoPresetId) || 'system',
);
export const fontSize = signal<FontSizePresetId>(
  (readStorage(FONT_SIZE_STORAGE_KEY) as FontSizePresetId) || 'normal',
);
export const bgAnimation = signal<boolean>(
  readStorage(BG_ANIMATION_STORAGE_KEY) !== '0',
);

export function resolveEffectiveTheme(): TachyonThemeDefinition {
  const mode = themeMode.value;
  if (mode === 'system') {
    const id = resolveSystemDark()
      ? readStorage(THEME_DARK_ID_STORAGE_KEY) || DEFAULT_DARK_THEME_ID
      : readStorage(THEME_LIGHT_ID_STORAGE_KEY) || DEFAULT_LIGHT_THEME_ID;
    return findThemeById(id);
  }
  if (mode === 'schedule') {
    const start =
      readStorage(THEME_SCHEDULE_START_STORAGE_KEY) || DEFAULT_SCHEDULE_START;
    const end =
      readStorage(THEME_SCHEDULE_END_STORAGE_KEY) || DEFAULT_SCHEDULE_END;
    const id = isDarkBySchedule(start, end)
      ? readStorage(THEME_DARK_ID_STORAGE_KEY) || DEFAULT_DARK_THEME_ID
      : readStorage(THEME_LIGHT_ID_STORAGE_KEY) || DEFAULT_LIGHT_THEME_ID;
    return findThemeById(id);
  }
  return findThemeById(themeId.value);
}

export function applyThemeAndTypography(): TachyonThemeDefinition {
  const theme = resolveEffectiveTheme();
  if (typeof document !== 'undefined') {
    const root = document.documentElement;
    root.dataset.theme = theme.id;
    root.dataset.scheme = theme.scheme;
    root.style.colorScheme = theme.scheme;
    const c = theme.colors;
    root.style.setProperty('--ty-bg', c.bg);
    root.style.setProperty('--ty-surface', c.surface);
    root.style.setProperty('--ty-hover', c.hover);
    root.style.setProperty('--ty-elevated', c.elevated);
    root.style.setProperty('--ty-accent', c.accent);
    root.style.setProperty('--ty-accent-hover', c.accentHover);
    root.style.setProperty('--ty-text', c.text);
    root.style.setProperty('--ty-text-2', c.text2);
    root.style.setProperty('--ty-text-3', c.text3);
    root.style.setProperty('--ty-ok', c.success);
    root.style.setProperty('--ty-warn', c.warn);
    root.style.setProperty('--ty-err', c.danger);
    root.style.setProperty(
      '--ty-border',
      theme.scheme === 'dark'
        ? 'rgba(255, 255, 255, 0.09)'
        : 'rgba(15, 23, 42, 0.12)',
    );
    root.style.setProperty(
      '--ty-border-strong',
      theme.scheme === 'dark'
        ? 'rgba(255, 255, 255, 0.16)'
        : 'rgba(15, 23, 42, 0.22)',
    );

    const sansPreset =
      FONT_SANS_PRESETS.find((p) => p.id === fontSans.value) ||
      FONT_SANS_PRESETS[0];
    const monoPreset =
      FONT_MONO_PRESETS.find((p) => p.id === fontMono.value) ||
      FONT_MONO_PRESETS[0];
    const sizePreset =
      FONT_SIZE_PRESETS.find((p) => p.id === fontSize.value) ||
      FONT_SIZE_PRESETS[1];
    root.style.setProperty('--ty-font-sans', sansPreset.value);
    root.style.setProperty('--ty-font-mono', monoPreset.value);
    root.style.setProperty('--ty-font-size', sizePreset.value);
  }
  return theme;
}

export function setThemeId(id: string): void {
  const def = findThemeById(id);
  themeId.value = def.id;
  themeMode.value = 'manual';
  writeStorage(THEME_ID_STORAGE_KEY, def.id);
  writeStorage(THEME_MODE_STORAGE_KEY, 'manual');
  if (def.scheme === 'dark') {
    writeStorage(THEME_DARK_ID_STORAGE_KEY, def.id);
  } else {
    writeStorage(THEME_LIGHT_ID_STORAGE_KEY, def.id);
  }
  applyThemeAndTypography();
}

export function setThemeMode(mode: ThemeAutoMode): void {
  themeMode.value = mode;
  writeStorage(THEME_MODE_STORAGE_KEY, mode);
  applyThemeAndTypography();
}

export function setFontSizePreset(id: FontSizePresetId): void {
  fontSize.value = id;
  writeStorage(FONT_SIZE_STORAGE_KEY, id);
  applyThemeAndTypography();
}

export function setBgAnimationEnabled(enabled: boolean): void {
  bgAnimation.value = enabled;
  writeStorage(BG_ANIMATION_STORAGE_KEY, enabled ? '1' : '0');
}
