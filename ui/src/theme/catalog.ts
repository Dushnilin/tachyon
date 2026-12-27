export const THEME_ID_STORAGE_KEY = 'tachyon_ui_theme_id';
export const THEME_MODE_STORAGE_KEY = 'tachyon_ui_theme_mode';
export const THEME_LIGHT_ID_STORAGE_KEY = 'tachyon_ui_theme_light_id';
export const THEME_DARK_ID_STORAGE_KEY = 'tachyon_ui_theme_dark_id';
export const THEME_SCHEDULE_START_STORAGE_KEY =
  'tachyon_ui_theme_schedule_start';
export const THEME_SCHEDULE_END_STORAGE_KEY = 'tachyon_ui_theme_schedule_end';
export const BG_ANIMATION_STORAGE_KEY = 'tachyon_ui_bg_animation';
export const FONT_SANS_STORAGE_KEY = 'tachyon_ui_font_sans';
export const FONT_MONO_STORAGE_KEY = 'tachyon_ui_font_mono';
export const FONT_SIZE_STORAGE_KEY = 'tachyon_ui_font_size';
export const CUSTOM_THEMES_STORAGE_KEY = 'tachyon_ui_custom_themes_v1';

export type ThemeScheme = 'dark' | 'light';
export type ThemeAutoMode = 'manual' | 'system' | 'schedule';
export type FontSansPresetId =
  | 'system'
  | 'geometric'
  | 'humanist'
  | 'mono'
  | 'serif';
export type FontMonoPresetId = 'system' | 'jetbrains' | 'cascadia' | 'plex';
export type FontSizePresetId = 'compact' | 'normal' | 'large';

export interface TypographyConfig {
  sans: FontSansPresetId;
  mono: FontMonoPresetId;
  size: FontSizePresetId;
}

export interface FontPresetDefinition<T extends string = string> {
  id: T;
  labelRu: string;
  labelEn: string;
  value: string;
}

export interface TachyonThemeColors {
  bg: string;
  surface: string;
  hover: string;
  elevated: string;
  accent: string;
  accentHover: string;
  text: string;
  text2: string;
  text3: string;
  success: string;
  warn: string;
  danger: string;
}

export interface TachyonThemeDefinition {
  id: string;
  name: string;
  scheme: ThemeScheme;
  builtin?: boolean;
  colors: TachyonThemeColors;
}

export const DEFAULT_THEME_ID = 'default-dark';
export const DEFAULT_LIGHT_THEME_ID = 'default-light';
export const DEFAULT_DARK_THEME_ID = 'default-dark';
export const DEFAULT_SCHEDULE_START = '22:00';
export const DEFAULT_SCHEDULE_END = '07:00';

export const FONT_SANS_PRESETS: ReadonlyArray<
  FontPresetDefinition<FontSansPresetId>
> = [
  {
    id: 'system',
    labelRu: 'Системный (Apple / UI)',
    labelEn: 'System (Apple / UI)',
    value:
      '"Twemoji Country Flags", -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", "Inter", system-ui, sans-serif',
  },
  {
    id: 'geometric',
    labelRu: 'Геометрический (Inter / Segoe)',
    labelEn: 'Geometric (Inter / Segoe)',
    value:
      '"Twemoji Country Flags", "Inter", "Segoe UI Variable", "Segoe UI", "Roboto", "Helvetica Neue", Arial, sans-serif',
  },
  {
    id: 'humanist',
    labelRu: 'Гуманистический (Ubuntu / Noto)',
    labelEn: 'Humanist (Ubuntu / Noto)',
    value:
      '"Twemoji Country Flags", "Ubuntu", "Cantarell", "Noto Sans", "DejaVu Sans", "Segoe UI", Tahoma, sans-serif',
  },
  {
    id: 'mono',
    labelRu: 'Терминальный (Mono)',
    labelEn: 'Terminal (Monospace)',
    value: 'var(--mono)',
  },
  {
    id: 'serif',
    labelRu: 'Книжный (Serif)',
    labelEn: 'Editorial (Serif)',
    value:
      '"Twemoji Country Flags", "Charter", "Iowan Old Style", Georgia, "Times New Roman", serif',
  },
];

export const FONT_MONO_PRESETS: ReadonlyArray<
  FontPresetDefinition<FontMonoPresetId>
> = [
  {
    id: 'system',
    labelRu: 'Системный Mono',
    labelEn: 'System Mono',
    value:
      '"SF Mono", ui-monospace, "Cascadia Code", "JetBrains Mono", "Fira Code", Consolas, monospace',
  },
  {
    id: 'jetbrains',
    labelRu: 'JetBrains / Fira Code',
    labelEn: 'JetBrains / Fira Code',
    value:
      '"JetBrains Mono", "Fira Code", "Cascadia Code", ui-monospace, Consolas, monospace',
  },
  {
    id: 'cascadia',
    labelRu: 'Cascadia / Consolas',
    labelEn: 'Cascadia / Consolas',
    value:
      '"Cascadia Code", "Cascadia Mono", Consolas, "Courier New", monospace',
  },
  {
    id: 'plex',
    labelRu: 'IBM Plex / Roboto Mono',
    labelEn: 'IBM Plex / Roboto Mono',
    value:
      '"IBM Plex Mono", "Roboto Mono", "DejaVu Sans Mono", ui-monospace, monospace',
  },
];

export const FONT_SIZE_PRESETS: ReadonlyArray<
  FontPresetDefinition<FontSizePresetId>
> = [
  {
    id: 'compact',
    labelRu: 'Компактный (13px)',
    labelEn: 'Compact (13px)',
    value: '13px',
  },
  {
    id: 'normal',
    labelRu: 'Стандартный (14px)',
    labelEn: 'Default (14px)',
    value: '14px',
  },
  {
    id: 'large',
    labelRu: 'Крупный (15px)',
    labelEn: 'Large (15px)',
    value: '15px',
  },
];

export const DENSITY_PRESETS = FONT_SIZE_PRESETS;

export const BUILTIN_THEMES: readonly TachyonThemeDefinition[] = [
  {
    id: 'default-dark',
    name: 'Default Dark',
    scheme: 'dark',
    builtin: true,
    colors: {
      bg: '#0b0b0c',
      surface: '#141416',
      hover: '#1c1c1f',
      elevated: '#26262b',
      accent: '#0a84ff',
      accentHover: '#409cff',
      text: '#f5f5f7',
      text2: '#a1a1a6',
      text3: '#7f7f84',
      success: '#30d158',
      warn: '#ff9f0a',
      danger: '#ff453a',
    },
  },
  {
    id: 'default-light',
    name: 'Default Light',
    scheme: 'light',
    builtin: true,
    colors: {
      bg: '#f5f7fb',
      surface: '#ffffff',
      hover: '#f1f5f9',
      elevated: '#e2e8f0',
      accent: '#0a84ff',
      accentHover: '#005bb5',
      text: '#0f172a',
      text2: '#334155',
      text3: '#475569',
      success: '#137337',
      warn: '#ac5009',
      danger: '#b91c1c',
    },
  },
  {
    id: 'legacy-dark',
    name: 'Legacy Dark',
    scheme: 'dark',
    builtin: true,
    colors: {
      bg: '#0d1117',
      surface: '#161b22',
      hover: '#1f2630',
      elevated: '#28313d',
      accent: '#58a6ff',
      accentHover: '#79c0ff',
      text: '#e6edf3',
      text2: '#919aa3',
      text3: '#7c8590',
      success: '#3fb950',
      warn: '#d29922',
      danger: '#f85850',
    },
  },
  {
    id: 'catppuccin',
    name: 'Catppuccin',
    scheme: 'dark',
    builtin: true,
    colors: {
      bg: '#1e1e2e',
      surface: '#242436',
      hover: '#313244',
      elevated: '#3b3d52',
      accent: '#89b4fa',
      accentHover: '#b4befe',
      text: '#cdd6f4',
      text2: '#a6adc8',
      text3: '#888da3',
      success: '#a6e3a1',
      warn: '#f9e2af',
      danger: '#f38ba8',
    },
  },
  {
    id: 'dracula',
    name: 'Dracula',
    scheme: 'dark',
    builtin: true,
    colors: {
      bg: '#282a36',
      surface: '#2f3241',
      hover: '#383b4d',
      elevated: '#44475a',
      accent: '#bd93f9',
      accentHover: '#d1b3ff',
      text: '#f8f8f2',
      text2: '#b6bbd2',
      text3: '#909bbe',
      success: '#50fa7b',
      warn: '#ffb86c',
      danger: '#ff9090',
    },
  },
  {
    id: 'everforest',
    name: 'Everforest',
    scheme: 'dark',
    builtin: true,
    colors: {
      bg: '#272e33',
      surface: '#2e383c',
      hover: '#374145',
      elevated: '#414b50',
      accent: '#a7c080',
      accentHover: '#b8d194',
      text: '#d3c6aa',
      text2: '#b3bdb6',
      text3: '#9ba399',
      success: '#a2d0ad',
      warn: '#dbbc7f',
      danger: '#eda2a3',
    },
  },
  {
    id: 'gruvbox-material',
    name: 'Gruvbox Material',
    scheme: 'dark',
    builtin: true,
    colors: {
      bg: '#1d2021',
      surface: '#282828',
      hover: '#32302f',
      elevated: '#3c3836',
      accent: '#d8a657',
      accentHover: '#e78a4e',
      text: '#d4be98',
      text2: '#afa28e',
      text3: '#9b8e82',
      success: '#a9b665',
      warn: '#e78a4e',
      danger: '#ee827c',
    },
  },
  {
    id: 'monokai',
    name: 'Monokai',
    scheme: 'dark',
    builtin: true,
    colors: {
      bg: '#272822',
      surface: '#2e2f29',
      hover: '#383a32',
      elevated: '#46483e',
      accent: '#a6e22e',
      accentHover: '#c4f35c',
      text: '#f8f8f2',
      text2: '#c2c2b4',
      text3: '#9c9783',
      success: '#a6e22e',
      warn: '#e6db74',
      danger: '#fc83ae',
    },
  },
  {
    id: 'nord',
    name: 'Nord',
    scheme: 'dark',
    builtin: true,
    colors: {
      bg: '#2e3440',
      surface: '#343b49',
      hover: '#3b4252',
      elevated: '#434c5e',
      accent: '#88c0d0',
      accentHover: '#8fbcbb',
      text: '#eceff4',
      text2: '#d8dee9',
      text3: '#9ba7b7',
      success: '#bbcfaa',
      warn: '#ebcb8b',
      danger: '#f4abb2',
    },
  },
  {
    id: 'one-dark-pro',
    name: 'One Dark Pro',
    scheme: 'dark',
    builtin: true,
    colors: {
      bg: '#21252b',
      surface: '#282c34',
      hover: '#323842',
      elevated: '#3e4451',
      accent: '#61afef',
      accentHover: '#82c4ff',
      text: '#abb2bf',
      text2: '#adb3bd',
      text3: '#8d95a2',
      success: '#9bc47c',
      warn: '#e5c07b',
      danger: '#e78d94',
    },
  },
  {
    id: 'tokyo-night',
    name: 'Tokyo Night',
    scheme: 'dark',
    builtin: true,
    colors: {
      bg: '#1a1b26',
      surface: '#202330',
      hover: '#292e42',
      elevated: '#343b58',
      accent: '#7aa2f7',
      accentHover: '#9ab7ff',
      text: '#c0caf5',
      text2: '#9ca7cf',
      text3: '#818ab0',
      success: '#9ece6a',
      warn: '#e0af68',
      danger: '#f7768e',
    },
  },
  {
    id: 'solarized-dark',
    name: 'Solarized Dark',
    scheme: 'dark',
    builtin: true,
    colors: {
      bg: '#002b36',
      surface: '#073642',
      hover: '#0d414f',
      elevated: '#144e5e',
      accent: '#268bd2',
      accentHover: '#30b9ae',
      text: '#eee8d5',
      text2: '#afbaba',
      text3: '#8a9da4',
      success: '#adc700',
      warn: '#d5a200',
      danger: '#ec918f',
    },
  },
  {
    id: 'vesper',
    name: 'Vesper',
    scheme: 'dark',
    builtin: true,
    colors: {
      bg: '#101010',
      surface: '#161616',
      hover: '#1f1f1f',
      elevated: '#282828',
      accent: '#ffc799',
      accentHover: '#ffd8b8',
      text: '#ffffff',
      text2: '#a0a0a0',
      text3: '#818181',
      success: '#99ffe4',
      warn: '#ffc799',
      danger: '#ff8080',
    },
  },
  {
    id: 'material-dark',
    name: 'Material Dark',
    scheme: 'dark',
    builtin: true,
    colors: {
      bg: '#121316',
      surface: '#1b1d22',
      hover: '#24272e',
      elevated: '#2e323b',
      accent: '#82aaff',
      accentHover: '#a5c2ff',
      text: '#eeffff',
      text2: '#b2ccd6',
      text3: '#7e84a6',
      success: '#c3e88d',
      warn: '#ffcb6b',
      danger: '#f07178',
    },
  },
  {
    id: 'everforest-light',
    name: 'Everforest Light',
    scheme: 'light',
    builtin: true,
    colors: {
      bg: '#edf2ec',
      surface: '#f8fbf7',
      hover: '#e2ebe0',
      elevated: '#d4e2d2',
      accent: '#237a54',
      accentHover: '#1a6142',
      text: '#1f2d27',
      text2: '#465c52',
      text3: '#62766d',
      success: '#276a3e',
      warn: '#98580c',
      danger: '#bb3939',
    },
  },
  {
    id: 'material-light',
    name: 'Material Light',
    scheme: 'light',
    builtin: true,
    colors: {
      bg: '#f5efe9',
      surface: '#fffcf9',
      hover: '#ede4db',
      elevated: '#e2d6ca',
      accent: '#bf4b28',
      accentHover: '#963619',
      text: '#221c18',
      text2: '#554941',
      text3: '#6c5f56',
      success: '#146637',
      warn: '#8f4f00',
      danger: '#b41f28',
    },
  },
  {
    id: 'apple-light',
    name: 'Apple Light',
    scheme: 'light',
    builtin: true,
    colors: {
      bg: '#f5f5f7',
      surface: '#ffffff',
      hover: '#ebebf0',
      elevated: '#e2e2e8',
      accent: '#0071e3',
      accentHover: '#005bb5',
      text: '#1d1d1f',
      text2: '#515154',
      text3: '#6e6e73',
      success: '#1d6d30',
      warn: '#ae4e00',
      danger: '#d30015',
    },
  },
  {
    id: 'gruvbox-light',
    name: 'Gruvbox Light',
    scheme: 'light',
    builtin: true,
    colors: {
      bg: '#f2e5bc',
      surface: '#fbf1c7',
      hover: '#ebdbb2',
      elevated: '#dfcfa0',
      accent: '#076678',
      accentHover: '#39694b',
      text: '#282828',
      text2: '#504945',
      text3: '#776a60',
      success: '#5c580b',
      warn: '#88580f',
      danger: '#9d0006',
    },
  },
];

export const THEMES = BUILTIN_THEMES;

export const CUSTOM_THEME_COLOR_FIELDS: ReadonlyArray<{
  key: keyof TachyonThemeColors;
  labelRu: string;
  labelEn: string;
}> = [
  { key: 'bg', labelRu: 'Фон страницы', labelEn: 'Background' },
  { key: 'surface', labelRu: 'Карточки', labelEn: 'Surface' },
  { key: 'hover', labelRu: 'Наведение', labelEn: 'Hover' },
  { key: 'elevated', labelRu: 'Приподнятый фон', labelEn: 'Elevated' },
  { key: 'accent', labelRu: 'Акцент', labelEn: 'Accent' },
  { key: 'accentHover', labelRu: 'Акцент (наведение)', labelEn: 'Accent hover' },
  { key: 'text', labelRu: 'Основной текст', labelEn: 'Primary text' },
  { key: 'text2', labelRu: 'Вторичный текст', labelEn: 'Secondary text' },
  { key: 'text3', labelRu: 'Приглушённый текст', labelEn: 'Muted text' },
  { key: 'success', labelRu: 'Успех', labelEn: 'Success' },
  { key: 'warn', labelRu: 'Предупреждение', labelEn: 'Warning' },
  { key: 'danger', labelRu: 'Ошибка', labelEn: 'Danger' },
];

export function stripJsonComments(raw: string): string {
  let out = '';
  let inStr = false;
  let escaped = false;
  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i];
    const next = raw[i + 1];
    if (inStr) {
      out += ch;
      if (escaped) {
        escaped = false;
      } else if (ch === '\\') {
        escaped = true;
      } else if (ch === '"') {
        inStr = false;
      }
      continue;
    }
    if (ch === '"') {
      inStr = true;
      out += ch;
      continue;
    }
    if (ch === '/' && next === '/') {
      while (i < raw.length && raw[i] !== '\n') i++;
      out += '\n';
      continue;
    }
    if (ch === '/' && next === '*') {
      i += 2;
      while (i < raw.length && !(raw[i] === '*' && raw[i + 1] === '/')) i++;
      i++;
      continue;
    }
    out += ch;
  }
  return out.replace(/,\s*([}\]])/g, '$1');
}

export function loadCustomThemes(): TachyonThemeDefinition[] {
  if (typeof localStorage === 'undefined') return [];
  try {
    const raw = localStorage.getItem(CUSTOM_THEMES_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    const out: TachyonThemeDefinition[] = [];
    for (const item of parsed) {
      if (!item || typeof item !== 'object') continue;
      const rec = item as Partial<TachyonThemeDefinition>;
      const id = String(rec.id ?? '').trim();
      const name = String(rec.name ?? '').trim();
      if (!id || !name || BUILTIN_THEMES.some((b) => b.id === id)) continue;
      const colors = normalizeThemeColors(rec.colors);
      const scheme: ThemeScheme =
        rec.scheme === 'light' || rec.scheme === 'dark'
          ? rec.scheme
          : inferSchemeFromBg(colors.bg);
      out.push({ id, name, scheme, colors });
    }
    return out;
  } catch {
    return [];
  }
}

export function saveCustomThemes(themes: TachyonThemeDefinition[]): void {
  if (typeof localStorage === 'undefined') return;
  try {
    localStorage.setItem(CUSTOM_THEMES_STORAGE_KEY, JSON.stringify(themes));
  } catch {
    // Ignore storage quota errors.
  }
}

export function upsertCustomTheme(
  def: Omit<TachyonThemeDefinition, 'id'> & { id?: string },
): TachyonThemeDefinition {
  const existing = loadCustomThemes();
  const cleanName = def.name.trim() || 'Custom Theme';
  const colors = normalizeThemeColors(def.colors);
  const scheme: ThemeScheme =
    def.scheme === 'light' || def.scheme === 'dark'
      ? def.scheme
      : inferSchemeFromBg(colors.bg);
  let id = String(def.id ?? '').trim();
  if (!id || BUILTIN_THEMES.some((b) => b.id === id)) {
    const slug = cleanName
      .toLowerCase()
      .replace(/[^a-z0-9_-]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 24);
    id = `custom-${slug || 'theme'}-${Date.now().toString(36)}`;
  }
  const saved: TachyonThemeDefinition = { id, name: cleanName, scheme, colors };
  const idx = existing.findIndex((t) => t.id === id);
  const next = idx >= 0 ? existing.map((t, i) => (i === idx ? saved : t)) : [...existing, saved];
  saveCustomThemes(next);
  return saved;
}

export function deleteCustomTheme(id: string): void {
  const next = loadCustomThemes().filter((t) => t.id !== id);
  saveCustomThemes(next);
}

export function exportThemeJson(theme: TachyonThemeDefinition): string {
  return JSON.stringify(
    {
      name: theme.name,
      scheme: theme.scheme,
      colors: normalizeThemeColors(theme.colors),
    },
    null,
    2,
  );
}

export function parseThemeImportText(raw: string): {
  name?: string;
  scheme?: ThemeScheme;
  colors: TachyonThemeColors;
} {
  const cleaned = stripJsonComments(String(raw ?? '').trim());
  const parsed = JSON.parse(cleaned) as Record<string, unknown>;
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error('Invalid theme JSON object');
  }
  const colorSource =
    parsed.colors && typeof parsed.colors === 'object' && !Array.isArray(parsed.colors)
      ? (parsed.colors as Partial<TachyonThemeColors>)
      : (parsed as Partial<TachyonThemeColors>);
  const colors = normalizeThemeColors(colorSource);
  const schemeRaw = String(parsed.scheme ?? '').trim().toLowerCase();
  const scheme: ThemeScheme =
    schemeRaw === 'light' || schemeRaw === 'dark'
      ? schemeRaw
      : inferSchemeFromBg(colors.bg);
  const name = typeof parsed.name === 'string' && parsed.name.trim()
    ? parsed.name.trim()
    : undefined;
  return { name, scheme, colors };
}

export function normalizeHexColor(raw: unknown, fallback: string): string {
  const s = String(raw ?? '')
    .trim()
    .replace(/^#/, '');
  if (/^[0-9a-f]{3}$/i.test(s)) {
    const [r, g, b] = s.split('');
    return `#${r}${r}${g}${g}${b}${b}`.toLowerCase();
  }
  if (/^[0-9a-f]{6}$/i.test(s)) {
    return `#${s}`.toLowerCase();
  }
  if (/^[0-9a-f]{8}$/i.test(s)) {
    return `#${s.slice(0, 6)}`.toLowerCase();
  }
  return fallback.toLowerCase();
}

function hexToRgbTuple(hex: string, fallback = '20, 20, 22'): string {
  const norm = normalizeHexColor(hex, '');
  if (!/^#[0-9a-f]{6}$/i.test(norm)) return fallback;
  const n = parseInt(norm.slice(1), 16);
  return `${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}`;
}

export function inferSchemeFromBg(bgHex: string): ThemeScheme {
  const norm = normalizeHexColor(bgHex, '#0b0b0c');
  const n = parseInt(norm.slice(1), 16);
  const r = ((n >> 16) & 255) / 255;
  const g = ((n >> 8) & 255) / 255;
  const b = (n & 255) / 255;
  const lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return lum > 0.56 ? 'light' : 'dark';
}

export function normalizeThemeColors(
  partial: Partial<TachyonThemeColors> | null | undefined,
  base: TachyonThemeColors = BUILTIN_THEMES[0].colors,
): TachyonThemeColors {
  return {
    bg: normalizeHexColor(partial?.bg, base.bg),
    surface: normalizeHexColor(partial?.surface, base.surface),
    hover: normalizeHexColor(partial?.hover, base.hover),
    elevated: normalizeHexColor(partial?.elevated, base.elevated),
    accent: normalizeHexColor(partial?.accent, base.accent),
    accentHover: normalizeHexColor(
      partial?.accentHover,
      partial?.accent
        ? normalizeHexColor(partial.accent, base.accentHover)
        : base.accentHover,
    ),
    text: normalizeHexColor(partial?.text, base.text),
    text2: normalizeHexColor(partial?.text2, base.text2),
    text3: normalizeHexColor(partial?.text3, base.text3),
    success: normalizeHexColor(partial?.success, base.success),
    warn: normalizeHexColor(partial?.warn, base.warn),
    danger: normalizeHexColor(partial?.danger, base.danger),
  };
}

export function computeThemeCssVars(
  theme: TachyonThemeDefinition,
): Record<string, string> {
  const c = normalizeThemeColors(theme.colors);
  const isLight = theme.scheme === 'light';
  const surfaceRgb = hexToRgbTuple(
    c.surface,
    isLight ? '255, 255, 255' : '20, 20, 22',
  );
  const accentRgb = hexToRgbTuple(c.accent, '10, 132, 255');
  const successRgb = hexToRgbTuple(c.success, '48, 209, 88');
  const warnRgb = hexToRgbTuple(c.warn, '255, 159, 10');
  const dangerRgb = hexToRgbTuple(c.danger, '255, 69, 58');

  const border = isLight ? 'rgba(0, 0, 0, 0.10)' : 'rgba(255, 255, 255, 0.08)';
  const borderStrong = isLight
    ? 'rgba(0, 0, 0, 0.18)'
    : 'rgba(255, 255, 255, 0.15)';
  const accentSoft = `rgba(${accentRgb}, ${isLight ? '0.12' : '0.16'})`;
  const accentRing = `rgba(${accentRgb}, ${isLight ? '0.38' : '0.36'})`;
  const accentText = c.accentHover;
  const accentTextHover = isLight ? c.accent : c.accentHover;
  const successSoft = `rgba(${successRgb}, ${isLight ? '0.11' : '0.13'})`;
  const successBorder = `rgba(${successRgb}, ${isLight ? '0.32' : '0.34'})`;
  const warnSoft = `rgba(${warnRgb}, ${isLight ? '0.11' : '0.13'})`;
  const warnBorder = `rgba(${warnRgb}, ${isLight ? '0.34' : '0.35'})`;
  const dangerSoft = `rgba(${dangerRgb}, ${isLight ? '0.10' : '0.13'})`;
  const dangerBorder = `rgba(${dangerRgb}, ${isLight ? '0.32' : '0.36'})`;

  return {
    '--color-scheme': isLight ? 'light' : 'dark',
    '--bg': c.bg,
    '--surface': c.surface,
    '--bg2': c.surface,
    '--surface2': c.hover,
    '--hover': c.hover,
    '--elevated': c.elevated,
    '--accent': c.accent,
    '--accent-hover': c.accentHover,
    '--accent-fg':
      inferSchemeFromBg(c.accent) === 'light' ? '#0b0b0c' : '#ffffff',
    '--tachyon-theme-accent': c.accent,
    '--text': c.text,
    '--text2': c.text2,
    '--text3': c.text3,
    '--muted': c.text2,
    '--success': c.success,
    '--ok': c.success,
    '--warn': c.warn,
    '--warning': c.warn,
    '--danger': c.danger,
    '--border': border,
    '--border-strong': borderStrong,
    '--border-hi': borderStrong,
    '--surface-glass': `rgba(${surfaceRgb}, ${isLight ? '0.92' : '0.86'})`,
    '--topbar-glass': `rgba(${surfaceRgb}, ${isLight ? '0.96' : '0.94'})`,
    '--accent-soft': accentSoft,
    '--accent-ring': accentRing,
    '--accent-text': accentText,
    '--accent-text-hover': accentTextHover,
    '--success-soft': successSoft,
    '--success-border': successBorder,
    '--warn-soft': warnSoft,
    '--warn-border': warnBorder,
    '--danger-soft': dangerSoft,
    '--danger-border': dangerBorder,
    '--row-hover': isLight
      ? 'rgba(0, 0, 0, 0.03)'
      : 'rgba(255, 255, 255, 0.03)',
    '--bg-grid-stroke': isLight
      ? 'rgba(0, 0, 0, 0.05)'
      : 'rgba(255, 255, 255, 0.028)',
    '--modal-backdrop': isLight
      ? 'rgba(15, 23, 42, 0.36)'
      : 'rgba(0, 0, 0, 0.62)',
    '--shadow-card': isLight
      ? '0 2px 10px rgba(15, 23, 42, 0.06), inset 0 1px 0 rgba(255, 255, 255, 0.7)'
      : 'inset 0 1px 0 rgba(255, 255, 255, 0.04)',
    '--shadow-popover': isLight
      ? '0 16px 40px rgba(15, 23, 42, 0.16)'
      : '0 18px 44px rgba(0, 0, 0, 0.62)',
    '--shadow-modal': isLight
      ? '0 24px 48px rgba(15, 23, 42, 0.18)'
      : '0 24px 48px rgba(0, 0, 0, 0.58)',
    '--background-color-high': c.surface,
    '--background-color-medium': c.bg,
    '--background-color-low': c.hover,
    '--border-color-high': borderStrong,
    '--border-color-medium': border,
    '--border-color-low': isLight
      ? 'rgba(0, 0, 0, 0.07)'
      : 'rgba(255, 255, 255, 0.06)',
    '--text-color-high': c.text,
    '--text-color-medium': c.text2,
    '--text-color-low': c.text3,
    '--primary-color-high': c.accent,
    '--primary-color-medium': c.accent,
    '--primary-color-low': accentSoft,
    '--tachyon-text-primary': c.text,
    '--tachyon-bg-input': isLight ? c.hover : c.bg,
    '--tachyon-accent': c.accent,
    '--tachyon-accent-strong': c.accentHover,
    '--tachyon-accent-soft': accentSoft,
    '--tachyon-accent-border': accentRing,
    '--tachyon-accent-text': accentText,
    '--tachyon-accent-text-hover': accentTextHover,
    '--tachyon-success': c.success,
    '--tachyon-success-soft': successSoft,
    '--tachyon-success-border': successBorder,
    '--tachyon-warning': c.warn,
    '--tachyon-warning-soft': warnSoft,
    '--tachyon-warning-border': warnBorder,
    '--tachyon-danger': c.danger,
    '--tachyon-danger-soft': dangerSoft,
    '--tachyon-danger-border': dangerBorder,
  };
}

function findPresetValue<T extends string>(
  presets: ReadonlyArray<FontPresetDefinition<T>>,
  id: string,
): string {
  return (presets.find((p) => p.id === id) || presets[0]).value;
}

export function computeTypographyCssVars(
  cfg: TypographyConfig,
): Record<string, string> {
  const rawSans = findPresetValue(FONT_SANS_PRESETS, cfg.sans);
  const sans = rawSans.includes('Twemoji Country Flags')
    ? rawSans
    : `"Twemoji Country Flags", ${rawSans}`;
  const mono = findPresetValue(FONT_MONO_PRESETS, cfg.mono);
  const size = findPresetValue(FONT_SIZE_PRESETS, cfg.size);
  return {
    '--sans': sans,
    '--mono': mono,
    '--tachyon-font-mono': mono,
    '--font-mono': mono,
    '--tachyon-font-size': size,
  };
}
