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
  seasonal?: boolean;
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

const BUILTIN_THEMES_PACKED =
  'default-dark,Default Dark,d,0b0b0c,141416,1c1c1f,26262b,0a84ff,409cff,f5f5f7,a1a1a6,7f7f84,30d158,ff9f0a,ff453a;default-light,Default Light,l,f5f7fb,ffffff,f1f5f9,e2e8f0,0a84ff,005bb5,0f172a,334155,475569,137337,ac5009,b91c1c;legacy-dark,Legacy Dark,d,0d1117,161b22,1f2630,28313d,58a6ff,79c0ff,e6edf3,919aa3,7c8590,3fb950,d29922,f85850;catppuccin,Catppuccin,d,1e1e2e,242436,313244,3b3d52,89b4fa,b4befe,cdd6f4,a6adc8,888da3,a6e3a1,f9e2af,f38ba8;dracula,Dracula,d,282a36,2f3241,383b4d,44475a,bd93f9,d1b3ff,f8f8f2,b6bbd2,909bbe,50fa7b,ffb86c,ff9090;everforest,Everforest,d,272e33,2e383c,374145,414b50,a7c080,b8d194,d3c6aa,b3bdb6,9ba399,a2d0ad,dbbc7f,eda2a3;gruvbox-material,Gruvbox Material,d,1d2021,282828,32302f,3c3836,d8a657,e78a4e,d4be98,afa28e,9b8e82,a9b665,e78a4e,ee827c;monokai,Monokai,d,272822,2e2f29,383a32,46483e,a6e22e,c4f35c,f8f8f2,c2c2b4,9c9783,a6e22e,e6db74,fc83ae;nord,Nord,d,2e3440,343b49,3b4252,434c5e,88c0d0,8fbcbb,eceff4,d8dee9,9ba7b7,bbcfaa,ebcb8b,f4abb2;one-dark-pro,One Dark Pro,d,21252b,282c34,323842,3e4451,61afef,82c4ff,abb2bf,adb3bd,8d95a2,9bc47c,e5c07b,e78d94;tokyo-night,Tokyo Night,d,1a1b26,202330,292e42,343b58,7aa2f7,9ab7ff,c0caf5,9ca7cf,818ab0,9ece6a,e0af68,f7768e;solarized-dark,Solarized Dark,d,002b36,073642,0d414f,144e5e,268bd2,30b9ae,eee8d5,afbaba,8a9da4,adc700,d5a200,ec918f;vesper,Vesper,d,101010,161616,1f1f1f,282828,ffc799,ffd8b8,ffffff,a0a0a0,818181,99ffe4,ffc799,ff8080;material-dark,Material Dark,d,121316,1b1d22,24272e,2e323b,82aaff,a5c2ff,eeffff,b2ccd6,7e84a6,c3e88d,ffcb6b,f07178;everforest-light,Everforest Light,l,edf2ec,f8fbf7,e2ebe0,d4e2d2,237a54,1a6142,1f2d27,465c52,62766d,276a3e,98580c,bb3939;material-light,Material Light,l,f5efe9,fffcf9,ede4db,e2d6ca,bf4b28,963619,221c18,554941,6c5f56,146637,8f4f00,b41f28;apple-light,Apple Light,l,f5f5f7,ffffff,ebebf0,e2e2e8,0071e3,005bb5,1d1d1f,515154,6e6e73,1d6d30,ae4e00,d30015;gruvbox-light,Gruvbox Light,l,f2e5bc,fbf1c7,ebdbb2,dfcfa0,076678,39694b,282828,504945,776a60,5c580b,88580f,9d0006';

export const BUILTIN_THEMES: readonly TachyonThemeDefinition[] = [
  ...BUILTIN_THEMES_PACKED.split(';').map((row) => {
    const [id, name, sc, bg, surface, hover, elevated, accent, accentHover, text, text2, text3, success, warn, danger] = row.split(',');
    const h = (v: string) => `#${v}`;
    return {
      id,
      name,
      scheme: (sc === 'l' ? 'light' : 'dark') as ThemeScheme,
      builtin: true,
      colors: {
        bg: h(bg), surface: h(surface), hover: h(hover), elevated: h(elevated),
        accent: h(accent), accentHover: h(accentHover), text: h(text), text2: h(text2),
        text3: h(text3), success: h(success), warn: h(warn), danger: h(danger),
      },
    };
  }),
  {
    id: 'winter-frost',
    name: 'Winter Frost',
    scheme: 'dark',
    builtin: true,
    seasonal: true,
    colors: {
      bg: '#0b111b',
      surface: '#111a27',
      hover: '#182436',
      elevated: '#162233',
      accent: '#7dd3fc',
      accentHover: '#bae6fd',
      text: '#f1f5f9',
      text2: '#94a3b8',
      text3: '#64748b',
      success: '#34d399',
      warn: '#fbbf24',
      danger: '#f87171',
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
  const rawMono = findPresetValue(FONT_MONO_PRESETS, cfg.mono);
  const mono = rawMono.includes('Twemoji Country Flags')
    ? rawMono
    : `"Twemoji Country Flags", ${rawMono}`;
  const size = findPresetValue(FONT_SIZE_PRESETS, cfg.size);
  return {
    '--sans': sans,
    '--mono': mono,
    '--tachyon-font-mono': mono,
    '--font-mono': mono,
    '--tachyon-font-size': size,
  };
}
