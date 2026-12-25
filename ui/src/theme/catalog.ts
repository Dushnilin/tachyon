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
  colors: TachyonThemeColors;
}

export const DEFAULT_THEME_ID = 'default-dark';
export const DEFAULT_DARK_THEME_ID = 'default-dark';
export const DEFAULT_LIGHT_THEME_ID = 'default-light';
export const DEFAULT_SCHEDULE_START = '22:00';
export const DEFAULT_SCHEDULE_END = '07:00';

export const FONT_SANS_PRESETS: readonly FontPresetDefinition<FontSansPresetId>[] =
  [
    {
      id: 'system',
      labelRu: 'Системный (Apple / UI)',
      labelEn: 'System (Apple / UI)',
      value:
        '-apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", "Inter", system-ui, sans-serif',
    },
    {
      id: 'geometric',
      labelRu: 'Геометрический (Inter / Segoe)',
      labelEn: 'Geometric (Inter / Segoe)',
      value:
        '"Inter", "Segoe UI Variable", "Segoe UI", "Roboto", "Helvetica Neue", Arial, sans-serif',
    },
    {
      id: 'humanist',
      labelRu: 'Гуманистический (Ubuntu / Noto)',
      labelEn: 'Humanist (Ubuntu / Noto)',
      value:
        '"Ubuntu", "Cantarell", "Noto Sans", "DejaVu Sans", "Segoe UI", Tahoma, sans-serif',
    },
    {
      id: 'mono',
      labelRu: 'Терминальный (Mono)',
      labelEn: 'Terminal (Monospace)',
      value: 'var(--ty-font-mono)',
    },
    {
      id: 'serif',
      labelRu: 'Книжный (Serif)',
      labelEn: 'Editorial (Serif)',
      value: '"Charter", "Iowan Old Style", Georgia, "Times New Roman", serif',
    },
  ];

export const FONT_MONO_PRESETS: readonly FontPresetDefinition<FontMonoPresetId>[] =
  [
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

export const FONT_SIZE_PRESETS: readonly FontPresetDefinition<FontSizePresetId>[] =
  [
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

export const BUILTIN_THEMES: readonly TachyonThemeDefinition[] = [
  {
    id: 'default-dark',
    name: 'Default Dark',
    scheme: 'dark',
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

export function findThemeById(id: string): TachyonThemeDefinition {
  return (
    BUILTIN_THEMES.find((t) => t.id === id) ||
    BUILTIN_THEMES.find((t) => t.id === DEFAULT_THEME_ID) ||
    BUILTIN_THEMES[0]
  );
}
