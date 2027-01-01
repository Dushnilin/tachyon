import type { ComponentChildren, ComponentType } from 'preact';
import { useCallback, useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../api/endpoints';
import type { SidebarPos, UiMode } from '../api/types';
import { CommandPalette } from '../components/CommandPalette';
import {
  IconActivity,
  IconCheck,
  IconChevronDown,
  IconChevronLeft,
  IconChevronRight,
  IconChevronUp,
  IconClock,
  IconClose,
  IconDashboard,
  IconDownload,
  IconExternalLink,
  IconFilter,
  IconGlobe,
  IconHeart,
  IconLayout,
  IconLogOut,
  IconMenu,
  IconNetwork,
  IconPlay,
  IconPlus,
  IconRefresh,
  IconRoute,
  IconSearch,
  IconSend,
  IconServer,
  IconSettings,
  IconShield,
  IconShuffle,
  IconSliders,
  IconSparkles,
  IconCircleStop,
  IconUsers,
  IconWifi,
  IconWrench,
  IconZap,
} from '../components/Icons';
import {
  applyAndBroadcastTheme,
  openThemeBuilderLazy,
  openThemeModalLazy,
  subscribeActiveTheme,
  useActiveTheme,
} from '../theme/activeTheme';
import { getLang, setLang, tr, useLang } from '../i18n';
import { appStore, useAppSelector } from '../store/appStore';
import { draftStore, useDraft } from '../store/draftStore';
import { showToast } from '../store/toastStore';
import { getAllThemes, loadThemeConfig } from '../theme/engine';
import {
  cycleHolidayGarlandMode,
  getHolidayGarlandMode,
  nextHolidayGreeting,
  openHolidayFeature,
  startHolidayShow,
  triggerHolidayBlizzard,
  triggerHolidayFireworks,
  useHolidayState,
  type HolidayGarlandMode,
} from '../theme/holiday';
import {
  NAV_GROUPS,
  collectAvailableUpdates,
  getNavItem,
  getVisibleNavItems,
  isSaveBarNavKey,
  type NavIconName,
  type NavItemDef,
  type NavKey,
  type ParentMenuId,
} from './navConfig';
import { renderActiveScreen } from './screenRegistry';

const ACTIVE_NAV_KEY = 'tachyon_active_nav_v1';
const UI_MODE_KEY = 'tachyon_ui_mode_v1';
const SIDEBAR_POS_KEY = 'tachyon_sidebar_pos_v1';
const LAYOUT_WIDTH_KEY = 'tachyon_layout_width_v1';
const SIDEBAR_COLLAPSED_KEY = 'tachyon_sidebar_collapsed_v1';
const SIDEBAR_EXPANDED_KEY = 'tachyon_sidebar_expanded_v1';
const TOPBAR_COLLAPSED_KEY = 'tachyon_topbar_collapsed_v1';
const DISMISSED_UPDATE_SIG_KEY = 'tachyon_dismissed_update_sig_v1';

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
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(key, value);
    }
  } catch {
    // Ignore storage quota errors.
  }
}

function resolveSidebarPos(prefs?: { sidebar_pos?: unknown }): SidebarPos {
  const saved = readStorage(SIDEBAR_POS_KEY);
  if (saved === 'top') return 'top';
  if (saved === 'left' || saved === 'right') return 'left';
  const fromPrefs = String(prefs?.sidebar_pos ?? '');
  if (fromPrefs === 'left' || fromPrefs === 'right') return 'left';
  return 'top';
}

function resolveLayoutWidth(prefs?: { layout_width?: unknown }): 'compact' | 'full' {
  const saved = readStorage(LAYOUT_WIDTH_KEY);
  if (saved === 'compact' || saved === 'full') return saved;
  const fromPrefs = String(prefs?.layout_width ?? '');
  if (fromPrefs === 'compact' || fromPrefs === 'full') return fromPrefs;
  return 'compact';
}

function resolveSidebarCollapsed(prefs?: { sidebar_collapsed?: unknown }): boolean {
  const saved = readStorage(SIDEBAR_COLLAPSED_KEY);
  if (saved === 'true') return true;
  if (saved === 'false') return false;
  return Boolean(prefs?.sidebar_collapsed);
}

function resolveTopbarCollapsed(prefs?: { topbar_collapsed?: unknown }): boolean {
  const saved = readStorage(TOPBAR_COLLAPSED_KEY);
  if (saved === 'true') return true;
  if (saved === 'false') return false;
  return Boolean(prefs?.topbar_collapsed);
}

function resolveUiMode(prefs?: { ui_mode?: unknown }): UiMode {
  const saved = readStorage(UI_MODE_KEY);
  if (saved === 'simple' || saved === 'advanced') return saved;
  return prefs?.ui_mode === 'advanced' ? 'advanced' : 'simple';
}

function NavIcon({ name, size = 15 }: { name: NavIconName; size?: number }) {
  switch (name) {
    case 'dashboard':
      return <IconDashboard size={size} />;
    case 'route':
      return <IconRoute size={size} />;
    case 'server':
      return <IconServer size={size} />;
    case 'filter':
      return <IconFilter size={size} />;
    case 'shuffle':
      return <IconShuffle size={size} />;
    case 'users':
      return <IconUsers size={size} />;
    case 'clock':
      return <IconClock size={size} />;
    case 'wifi':
      return <IconWifi size={size} />;
    case 'shield':
      return <IconShield size={size} />;
    case 'wrench':
      return <IconWrench size={size} />;
    case 'activity':
      return <IconActivity size={size} />;
    case 'layout':
      return <IconLayout size={size} />;
    case 'globe':
      return <IconGlobe size={size} />;
    case 'network':
      return <IconNetwork size={size} />;
    case 'settings':
      return <IconSettings size={size} />;
    case 'download':
      return <IconDownload size={size} />;
    case 'refresh':
      return <IconRefresh size={size} />;
    case 'sparkles':
      return <IconSparkles size={size} />;
    case 'external':
      return <IconExternalLink size={size} />;
    case 'sliders':
      return <IconSliders size={size} />;
  }
}

function TachyonMark({
  size = 20,
  holidayActive = false,
}: {
  size?: number;
  holidayActive?: boolean;
}) {
  const [capShaking, setCapShaking] = useState(false);
  const capTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => {
    return () => {
      if (capTimerRef.current !== null) clearTimeout(capTimerRef.current);
    };
  }, []);

  const handleCapClick = (ev: MouseEvent) => {
    ev.stopPropagation();
    triggerHolidayBlizzard(4000);
    setCapShaking(true);
    if (capTimerRef.current !== null) clearTimeout(capTimerRef.current);
    capTimerRef.current = setTimeout(() => {
      setCapShaking(false);
      capTimerRef.current = null;
    }, 600);
  };

  return (
    <svg
      viewBox="0 0 24 24"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      stroke-width="1.6"
      stroke-linecap="round"
      stroke-linejoin="round"
      class="tachyon-ui-mark"
      aria-label="Tachyon"
      style={{ color: 'var(--accent)', flexShrink: 0, overflow: 'visible' }}
    >
      <circle cx="12" cy="12" r="10" />
      <path d="m8 12 4-8 1 6h3l-4 8-1-6z" />
      {holidayActive && (
        <g
          data-holiday-cap="1"
          stroke-width="1.6"
          class={capShaking ? 'is-shaking' : undefined}
          onClick={handleCapClick}
        >
          <path
            d="M11.5 5.2 C13.5 1.2, 18.8 1.5, 20.8 5.6 L19.2 8.2 Z"
            fill="#dc2626"
            stroke="#dc2626"
            stroke-linejoin="round"
          />
          <path
            d="M10.8 5.4 L19.8 8.6"
            stroke="#f8fafc"
            stroke-linecap="round"
          />
          <circle cx="21.2" cy="6.2" r="1.5" fill="#f8fafc" stroke="none" />
        </g>
      )}
    </svg>
  );
}

const GARLAND_COLORS = ['var(--accent)', 'var(--success)', 'var(--warn)'] as const;

function HolidayGarland() {
  const [garlandMode, setGarlandMode] = useState<HolidayGarlandMode>(() =>
    getHolidayGarlandMode(),
  );
  return (
    <button
      type="button"
      class="ty-holiday-garland"
      data-holiday-garland-mode={garlandMode}
      title={tr('Переключить режим гирлянды', 'Switch garland mode')}
      aria-label={tr('Гирлянда', 'Garland')}
      onClick={() => setGarlandMode(cycleHolidayGarlandMode())}
    >
      {Array.from({ length: 12 }, (_, idx) => (
        <span
          key={idx}
          class="ty-holiday-garland__led"
          style={{
            background: GARLAND_COLORS[idx % GARLAND_COLORS.length],
            animationDelay: `${(idx % 4) * 0.45}s`,
          }}
        />
      ))}
    </button>
  );
}

const BG_PATHS: Array<[string, string, string, string]> = [
  ['M-100 140 C 420 40, 1080 280, 1700 90', '', 'var(--accent, #0a84ff)', '0.55'],
  ['M-100 290 C 480 190, 1020 420, 1700 240', ' s2', 'var(--text, #f5f5f7)', '0.32'],
  ['M-100 450 C 520 370, 1080 550, 1700 420', ' s3', 'var(--accent, #0a84ff)', '0.62'],
  ['M-100 620 C 460 520, 1120 710, 1700 580', ' s4', 'var(--accent-hover, #409cff)', '0.45'],
  ['M-100 780 C 540 680, 1060 840, 1700 740', ' s5', 'var(--text, #f5f5f7)', '0.28'],
  ['M 180 -60 C 420 320, 880 580, 1480 960', ' s2', 'var(--accent, #0a84ff)', '0.4'],
  ['M 640 -60 C 820 300, 1180 560, 1680 880', ' s4', 'var(--accent, #0a84ff)', '0.35'],
];

function BackgroundLayer() {
  return (
    <div class="tachyon-bg-layer" aria-hidden="true">
      <svg viewBox="0 0 1600 900" preserveAspectRatio="xMidYMid slice" fill="none">
        <g stroke="var(--bg-grid-stroke, rgba(255,255,255,0.028))" stroke-width="1">
          <path d={BG_PATHS.map((p) => p[0]).join(' ')} />
        </g>
        <g stroke-width="1.5" stroke-linecap="round">
          {BG_PATHS.map(([d, cls, stroke, op], i) => (
            <path key={i} class={`tachyon-stream${cls}`} stroke={stroke} stroke-opacity={op} d={d} />
          ))}
        </g>
      </svg>
    </div>
  );
}

function HistoryClockIcon() {
  return (
    <svg viewBox="0 0 24 24" width={14} height={14} fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M3 12a9 9 0 1 0 3-6.7L3 8" />
      <path d="M3 3v5h5M12 7v5l3 2" />
    </svg>
  );
}

function SidebarPosIcon({ isTop, compact }: { isTop: boolean; compact: boolean }) {
  return (
    <svg viewBox="0 0 24 24" width={14} height={14} fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" style={{ flexShrink: 0, marginRight: compact ? undefined : '2px' }}>
      <rect x="3" y="3" width="18" height="18" rx="2" />
      {isTop ? <line x1="9" y1="3" x2="9" y2="21" /> : <line x1="3" y1="9" x2="21" y2="9" />}
    </svg>
  );
}

function BgWavesIcon({ enabled, compact }: { enabled: boolean; compact: boolean }) {
  return (
    <svg viewBox="0 0 24 24" width={14} height={14} fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" style={{ flexShrink: 0, marginRight: compact ? undefined : '2px' }}>
      <path d="M2 6c3-2 6-2 9 0s6 2 9 0" opacity={enabled ? undefined : '0.35'} />
      <path d="M2 12c3-2 6-2 9 0s6 2 9 0" opacity={enabled ? undefined : '0.35'} />
      <path d="M2 18c3-2 6-2 9 0s6 2 9 0" opacity={enabled ? undefined : '0.35'} />
      {!enabled && <line x1="3" y1="21" x2="21" y2="3" stroke="#ff453a" stroke-width="2.2" />}
    </svg>
  );
}

function formatNavLabel(item: NavItemDef, uiMode: UiMode): string {
  if (item.key === 'settings:advanced' && uiMode === 'simple') {
    return tr('Система и бэкап', 'System & Backup');
  }
  return tr(item.labelRu, item.labelEn);
}

function formatPanelDocumentTitle(
  routerName: string,
  sectionLabel?: string,
  fallbackTitle = 'Tachyon',
): string {
  const cleanName = routerName.trim();
  if (!cleanName) return fallbackTitle || 'Tachyon';
  const cleanSection = typeof sectionLabel === 'string' ? sectionLabel.trim() : '';
  return cleanSection
    ? `${cleanName} · ${cleanSection} — Tachyon`
    : `${cleanName} — Tachyon`;
}

function FlagSvg({ code }: { code: 'ru' | 'en' }) {
  if (code === 'ru') {
    return (
      <svg viewBox="0 0 60 40" width={20} height={14} aria-hidden="true">
        <rect width="60" height="13.34" y="0" fill="#fff" />
        <rect width="60" height="13.34" y="13.33" fill="#0039a6" />
        <rect width="60" height="13.34" y="26.66" fill="#d52b1e" />
      </svg>
    );
  }
  return (
    <svg viewBox="0 0 60 30" width={20} height={14} aria-hidden="true">
      <clipPath id="ty-uk-c">
        <path d="M0 0v30h60V0z" />
      </clipPath>
      <clipPath id="ty-uk-d">
        <path d="M30 15h30v15zv15H0zH0V0zv0h30z" />
      </clipPath>
      <g clip-path="url(#ty-uk-c)">
        <path d="M0 0v30h60V0z" fill="#012169" />
        <path d="M0 0l60 30M60 0L0 30" stroke="#fff" stroke-width="6" />
        <path d="M0 0l60 30M60 0L0 30" clip-path="url(#ty-uk-d)" stroke="#c8102e" stroke-width="4" />
        <path d="M30 0v30M0 15h60" stroke="#fff" stroke-width="10" />
        <path d="M30 0v30M0 15h60" stroke="#c8102e" stroke-width="6" />
      </g>
    </svg>
  );
}

export interface AppShellProps {
  onOpenWizard?: () => void;
  children?: ComponentChildren;
}

export function AppShell({ onOpenWizard, children }: AppShellProps) {
  useLang();
  const activeTheme = useActiveTheme();
  const { dirtyCount, applyAll } = useDraft();

  const meta = useAppSelector((s) => s.meta);
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const status = useAppSelector((s) => s.status);
  const store = useAppSelector((s) => s.store);
  const edition = useAppSelector((s) => s.edition);
  const capabilities = useAppSelector((s) => s.capabilities);
  const activeNav = useAppSelector((s) => s.activeNav) as NavKey;
  const uiMode = useAppSelector((s) => s.uiMode);
  const uiPrefs = useAppSelector((s) => s.uiPrefs);

  const [sidebarPos, setSidebarPos] = useState<SidebarPos>(() =>
    resolveSidebarPos(appStore.getState().uiPrefs),
  );
  const [layoutWidth, setLayoutWidth] = useState<'compact' | 'full'>(() =>
    resolveLayoutWidth(appStore.getState().uiPrefs),
  );
  const [sidebarCollapsed, setSidebarCollapsed] = useState<boolean>(() =>
    resolveSidebarCollapsed(appStore.getState().uiPrefs),
  );
  const [topbarCollapsed, setTopbarCollapsed] = useState<boolean>(() =>
    resolveTopbarCollapsed(appStore.getState().uiPrefs),
  );
  const [ecoBusy, setEcoBusy] = useState(false);
  const [ecoOverride, setEcoOverride] = useState<boolean | null>(null);
  const [mobileMenuOpen, setMobileMenuOpen] = useState(false);
  const [expandedMenus, setExpandedMenus] = useState<Record<string, boolean>>(() => {
    try {
      const saved = readStorage(SIDEBAR_EXPANDED_KEY);
      if (saved) {
        const parsed = JSON.parse(saved);
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
          return parsed as Record<string, boolean>;
        }
      }
    } catch {
      // ignore storage errors
    }
    return {};
  });
  const [cmdkOpen, setCmdkOpen] = useState(false);
  const [langMenuOpen, setLangMenuOpen] = useState(false);
  const [themeMenuOpen, setThemeMenuOpen] = useState(false);
  const [serviceBusy, setServiceBusy] = useState<'start' | 'stop' | 'restart' | null>(null);
  const [savingDraft, setSavingDraft] = useState(false);
  const [bgAnimEnabled, setBgAnimEnabled] = useState(
    () => loadThemeConfig().bgAnimation,
  );
  const [dismissedSig, setDismissedSig] = useState<string>(
    () => readStorage(DISMISSED_UPDATE_SIG_KEY) ?? '',
  );

  const langWrapRef = useRef<HTMLDivElement>(null);
  const themeWrapRef = useRef<HTMLDivElement>(null);
  const lastChildByParentRef = useRef<Partial<Record<ParentMenuId, NavKey>>>({});
  const brandClicksRef = useRef<number[]>([]);
  const statusClicksRef = useRef<number[]>([]);
  const holiday = useHolidayState();
  const [holidayWidgets, setHolidayWidgets] = useState<{
    Canvas: ComponentType;
    Tree: ComponentType;
    Snowman: ComponentType;
    GreetingBtn: ComponentType;
  } | null>(null);

  useEffect(() => {
    if (!holiday.active) {
      setHolidayWidgets(null);
      return;
    }
    let alive = true;
    void import('../effects/holidayCanvas')
      .then((mod) => {
        if (alive) {
          setHolidayWidgets({
            Canvas: mod.HolidayCanvas,
            Tree: mod.HolidaySidebarTree,
            Snowman: mod.HolidayFooterSnowman,
            GreetingBtn: mod.HolidayGreetingButton,
          });
        }
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [holiday.active]);

  const liveSettings = {
    ...(store?.settings ?? {}),
    ...draftStore.getScopeValues('settings'),
  };
  const visibleItems = getVisibleNavItems(edition, capabilities, liveSettings);

  const activeItem = useMemo(
    () => visibleItems.find((i) => i.key === activeNav) ?? visibleItems[0],
    [visibleItems, activeNav],
  );

  const resolvedNavKey: NavKey = activeItem?.key ?? 'dashboard';

  useEffect(() => {
    const savedNav = readStorage(ACTIVE_NAV_KEY);
    const defaultTabMap: Record<string, NavKey> = {
      dashboard: 'dashboard',
      section: 'section:sections',
      sections: 'section:sections',
      outbounds: 'section:outbounds',
      conditions: 'section:conditions',
      balancers: 'section:balancers',
      profile: 'profile',
      schedule: 'schedule',
      guest_mode: 'guest_mode',
      server: 'server',
      local_devices: 'local_devices',
      diagnostic: 'diagnostic',
      monitoring: 'monitoring',
      updates: 'updates',
      telegram: 'telegram',
      settings: 'settings:navigation',
      settings_navigation: 'settings:navigation',
      settings_dns: 'settings:dns',
      settings_network: 'settings:network',
      settings_services: 'settings:services',
      settings_updates: 'settings:updates',
      settings_ai: 'settings:ai',
      settings_advanced: 'settings:advanced',
    };
    const rawDefaultTab = String(appStore.getState().store?.settings?.default_tab ?? '').trim();
    const mappedDefault = defaultTabMap[rawDefaultTab];
    const targetNav = savedNav && getNavItem(savedNav) ? savedNav : mappedDefault;
    if (targetNav && targetNav !== activeNav && getNavItem(targetNav)) {
      const allowed = visibleItems.find((i) => i.key === targetNav);
      if (allowed) {
        appStore.setState({ activeNav: allowed.key });
      }
    }
    const initialMode = resolveUiMode(appStore.getState().uiPrefs);
    if (initialMode !== appStore.getState().uiMode) {
      appStore.setState({ uiMode: initialMode });
    }
    // Hydrate saved tab and mode once on mount.
  }, []);

  useEffect(() => {
    if (!readStorage(SIDEBAR_POS_KEY) && uiPrefs?.sidebar_pos !== undefined) {
      setSidebarPos(resolveSidebarPos(uiPrefs));
    }
    if (!readStorage(LAYOUT_WIDTH_KEY) && uiPrefs?.layout_width !== undefined) {
      setLayoutWidth(resolveLayoutWidth(uiPrefs));
    }
    if (
      !readStorage(SIDEBAR_COLLAPSED_KEY) &&
      uiPrefs?.sidebar_collapsed !== undefined
    ) {
      setSidebarCollapsed(resolveSidebarCollapsed(uiPrefs));
    }
    if (
      !readStorage(TOPBAR_COLLAPSED_KEY) &&
      uiPrefs?.topbar_collapsed !== undefined
    ) {
      setTopbarCollapsed(resolveTopbarCollapsed(uiPrefs));
    }
    if (!readStorage(UI_MODE_KEY) && uiPrefs?.ui_mode !== undefined) {
      const nextMode = resolveUiMode(uiPrefs);
      if (nextMode !== appStore.getState().uiMode) {
        appStore.setState({ uiMode: nextMode });
      }
    }
  }, [uiPrefs]);

  useEffect(() => {
    if (activeItem && activeItem.key !== activeNav) {
      appStore.setState({ activeNav: activeItem.key });
    }
  }, [activeItem, activeNav]);

  useEffect(() => {
    if (typeof document !== 'undefined') {
      document.documentElement.dataset.tachyonUiMode = uiMode;
      document.body.dataset.tachyonUiMode = uiMode;
    }
  }, [uiMode]);

  useEffect(() => {
    if (typeof document !== 'undefined') {
      document.documentElement.dataset.tachyonBgAnimation = bgAnimEnabled
        ? 'true'
        : 'false';
    }
  }, [bgAnimEnabled]);

  useEffect(() => {
    return subscribeActiveTheme(() => {
      setBgAnimEnabled(loadThemeConfig().bgAnimation);
    });
  }, []);

  useEffect(() => {
    if (activeItem?.parentMenu) {
      lastChildByParentRef.current[activeItem.parentMenu] = activeItem.key;
      setExpandedMenus((prev) =>
        prev[activeItem.parentMenu!]
          ? prev
          : { ...prev, [activeItem.parentMenu!]: true },
      );
    }
  }, [activeItem?.parentMenu, activeItem?.key]);

  useEffect(() => {
    const onKeyDown = (ev: KeyboardEvent) => {
      if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === 'k') {
        ev.preventDefault();
        setCmdkOpen((prev) => !prev);
      } else if (ev.key === 'Escape') {
        setLangMenuOpen(false);
        setThemeMenuOpen(false);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  useEffect(() => {
    if (!langMenuOpen && !themeMenuOpen) return;
    const onClickOutside = (ev: MouseEvent) => {
      if (!(ev.target instanceof Node)) return;
      if (langMenuOpen && langWrapRef.current && !langWrapRef.current.contains(ev.target)) {
        setLangMenuOpen(false);
      }
      if (themeMenuOpen && themeWrapRef.current && !themeWrapRef.current.contains(ev.target)) {
        setThemeMenuOpen(false);
      }
    };
    document.addEventListener('mousedown', onClickOutside);
    return () => document.removeEventListener('mousedown', onClickOutside);
  }, [langMenuOpen, themeMenuOpen]);

  const navigateTo = useCallback((key: NavKey) => {
    appStore.setState({ activeNav: key });
    writeStorage(ACTIVE_NAV_KEY, key);
    setMobileMenuOpen(false);
  }, []);

  const handleSetUiMode = useCallback((mode: UiMode) => {
    appStore.setState({ uiMode: mode });
    writeStorage(UI_MODE_KEY, mode);
    void endpoints.prefs.save({ ui_mode: mode }).catch(() => {});
  }, []);

  const handleToggleSidebarPos = useCallback(() => {
    setSidebarPos((prev) => {
      const next: SidebarPos = prev === 'top' ? 'left' : 'top';
      writeStorage(SIDEBAR_POS_KEY, next);
      void endpoints.prefs.save({ sidebar_pos: next }).catch(() => {});
      return next;
    });
  }, []);

  const handleSetLayoutWidth = useCallback((width: 'compact' | 'full') => {
    setLayoutWidth(width);
    writeStorage(LAYOUT_WIDTH_KEY, width);
    void endpoints.prefs.save({ layout_width: width }).catch(() => {});
  }, []);

  const handleToggleSidebarCollapsed = useCallback(() => {
    setSidebarCollapsed((prev) => {
      const next = !prev;
      writeStorage(SIDEBAR_COLLAPSED_KEY, String(next));
      void endpoints.prefs.save({ sidebar_collapsed: next }).catch(() => {});
      return next;
    });
  }, []);

  const handleToggleTopbarCollapsed = useCallback(() => {
    setTopbarCollapsed((prev) => {
      const next = !prev;
      writeStorage(TOPBAR_COLLAPSED_KEY, String(next));
      void endpoints.prefs.save({ topbar_collapsed: next }).catch(() => {});
      return next;
    });
  }, []);

  const rawEco = status?.lite_mode ?? bootstrap?.system?.lite_mode ?? store?.settings?.lite_mode;
  const ecoActive =
    ecoOverride !== null
      ? ecoOverride
      : rawEco === true || rawEco === 1 || rawEco === '1' || rawEco === 'true';

  const handleToggleEco = useCallback(async () => {
    if (ecoBusy) return;
    const next = !ecoActive;
    setEcoBusy(true);
    try {
      await endpoints.config.saveSettings({ lite_mode: next });
      setEcoOverride(next);
      void appStore.refreshStatus();
      showToast(
        next
          ? tr('Эко-режим Lite включён', 'Eco Mode (Lite) enabled')
          : tr('Эко-режим Lite выключен', 'Eco Mode (Lite) disabled'),
        'success',
      );
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось переключить эко-режим', 'Failed to toggle Eco Mode'),
        'error',
      );
    } finally {
      setEcoBusy(false);
    }
  }, [ecoBusy, ecoActive]);

  const handleToggleBgAnim = useCallback(() => {
    setBgAnimEnabled((prev) => {
      const next = !prev;
      void applyAndBroadcastTheme({ bgAnimation: next });
      return next;
    });
  }, []);

  const handleOpenWizard = useCallback(() => {
    if (onOpenWizard) {
      onOpenWizard();
      return;
    }
    void import('../features/wizard/ConnectionWizardModal')
      .then((mod) => {
        mod.openConnectionWizardModal();
      })
      .catch(() => {
        showToast(
          tr(
            'Не удалось открыть мастер подключения',
            'Failed to load setup wizard',
          ),
          'error',
        );
      });
  }, [onOpenWizard]);

  const handleOpenHistory = useCallback(() => {
    /* @tachyon-full-only:start */
    void import('../components/ConfigHistoryModal')
      .then((mod) => {
        mod.openConfigHistoryModal({
          onApplied: () => {
            void appStore.refreshStatus();
          },
        });
      })
      .catch(() => {
        showToast(
          tr('Не удалось открыть историю изменений', 'Failed to open change history'),
          'error',
        );
      });
    /* @tachyon-full-only:end */
  }, []);

  const handleServiceAction = useCallback(
    async (action: 'start' | 'stop' | 'restart') => {
      if (serviceBusy) return;
      setServiceBusy(action);
      try {
        if (action === 'start') {
          await endpoints.core.start();
          showToast(tr('Служба Tachyon запущена', 'Tachyon service started'), 'success');
        } else if (action === 'stop') {
          await endpoints.core.stop();
          showToast(tr('Служба Tachyon остановлена', 'Tachyon service stopped'), 'success');
        } else {
          await endpoints.core.restart();
          showToast(tr('Служба Tachyon перезапущена', 'Tachyon service restarted'), 'success');
        }
        await appStore.refreshStatus();
      } catch (err) {
        showToast(
          err instanceof Error
            ? err.message
            : tr('Ошибка управления службой', 'Service action failed'),
          'error',
        );
      } finally {
        setServiceBusy(null);
      }
    },
    [serviceBusy],
  );

  const handleSaveAndApply = useCallback(async () => {
    if (savingDraft || dirtyCount === 0) return;
    setSavingDraft(true);
    try {
      await applyAll();
      await appStore.refreshBootstrap();
      showToast(
        tr('Изменения сохранены и применены', 'Changes saved and applied'),
        'success',
      );
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось сохранить изменения', 'Failed to save changes'),
        'error',
      );
    } finally {
      setSavingDraft(false);
    }
  }, [savingDraft, dirtyCount, applyAll]);

  const handleLogout = useCallback(async () => {
    try {
      await endpoints.auth.logout();
    } catch {
      // Clear local auth gate regardless of remote error.
    }
    draftStore.resetDraft();
    appStore.setState({ authRequired: true });
  }, []);

  const isRunning = Boolean(status?.running || status?.core_running || bootstrap?.live?.core_running);
  const statusLabel = serviceBusy
    ? tr('Перезапуск...', 'Reloading...')
    : isRunning
      ? sidebarPos === 'top'
        ? tr('Работает', 'Running')
        : tr('Система работает', 'System running')
      : sidebarPos === 'top'
        ? tr('Остановлена', 'Stopped')
        : tr('Остановлена', 'Service stopped');
  const statusDotClass = serviceBusy ? 'is-warn' : isRunning ? 'is-ok' : 'is-danger';

  const authEnabled = Boolean(meta?.auth_enabled);
  const rawRouterName = String(meta?.router_name ?? '').trim();
  const factoryRouterNames = new Set([
    'openwrt tachyon',
    'tachyon router',
    'tachyon',
    'openwrt',
  ]);
  const routerName = factoryRouterNames.has(rawRouterName.toLowerCase())
    ? ''
    : rawRouterName;
  const currentLang = getLang();
  const activeNavLabel = activeItem ? formatNavLabel(activeItem, uiMode) : '';

  useEffect(() => {
    if (typeof document !== 'undefined') {
      document.title = formatPanelDocumentTitle(routerName, activeNavLabel, 'Tachyon');
    }
  }, [routerName, activeNavLabel, currentLang]);

  const updates = useMemo(
    () => collectAvailableUpdates(bootstrap, status),
    [bootstrap, status],
  );
  const updateSig = updates.map((u) => `${u.id}@${u.latest}`).join('|');
  const showUpdateBanner =
    updates.length > 0 &&
    updateSig !== dismissedSig &&
    resolvedNavKey !== 'updates';

  const activeParentId = activeItem?.parentMenu;
  const subItems = useMemo(
    () =>
      activeParentId
        ? visibleItems.filter((i) => i.parentMenu === activeParentId)
        : [],
    [visibleItems, activeParentId],
  );
  const showSaveBar = isSaveBarNavKey(resolvedNavKey);
  const showSubnavTabs = sidebarPos === 'top' ? subItems.length > 0 : subItems.length > 1;
  const showSubnavRow = showSubnavTabs || showSaveBar;

  const renderHistoryButton = (extraClass: string, iconOnly: boolean) => (
    <button
      type="button"
      class={[
        'tachyon-topbar__icon-btn',
        'tachyon-history-btn',
        iconOnly ? 'tachyon-history-btn--icon' : '',
        dirtyCount > 0 ? 'has-badge' : '',
        extraClass,
      ]
        .filter(Boolean)
        .join(' ')}
      title={tr('История изменений и быстрый откат', 'Change history and quick rollback')}
      aria-label={tr('История изменений и быстрый откат', 'Change history and quick rollback')}
      onClick={handleOpenHistory}
    >
      <HistoryClockIcon />
      {!iconOnly && <span>{tr('Изменения', 'Changes')}</span>}
      <span
        class={`tachyon-history-btn__badge${dirtyCount > 0 ? '' : ' is-hidden'}`}
      >
        {dirtyCount > 0 ? String(dirtyCount) : ''}
      </span>
    </button>
  );

  const renderServiceControls = () => (
    <div class="tachyon-topbar__service-controls">
      {serviceBusy ? (
        <button
          type="button"
          class="tachyon-topbar__service-btn tachyon-topbar__service-btn--busy"
          disabled
        >
          <span class="tachyon-status-dot is-warn" />
          <span>
            {serviceBusy === 'start'
              ? tr('Запуск...', 'Starting...')
              : serviceBusy === 'stop'
                ? tr('Остановка...', 'Stopping...')
                : tr('Перезапуск...', 'Restarting...')}
          </span>
        </button>
      ) : isRunning ? (
        <>
          <button
            type="button"
            class="tachyon-topbar__service-btn tachyon-topbar__service-btn--stop"
            title={tr('Остановить службу Tachyon', 'Stop Tachyon service')}
            onClick={() => void handleServiceAction('stop')}
          >
            <IconCircleStop size={12} />
            <span>{tr('Остановить', 'Stop')}</span>
          </button>
          <button
            type="button"
            class="tachyon-topbar__service-btn tachyon-topbar__service-btn--restart"
            title={tr('Перезапустить службу Tachyon', 'Restart Tachyon service')}
            aria-label={tr('Перезапустить службу Tachyon', 'Restart Tachyon service')}
            onClick={() => void handleServiceAction('restart')}
          >
            <IconRefresh size={13} />
            <span>{tr('Перезапуск', 'Restart')}</span>
          </button>
        </>
      ) : (
        <button
          type="button"
          class="tachyon-topbar__service-btn tachyon-topbar__service-btn--start"
          title={tr('Запустить службу Tachyon', 'Start Tachyon service')}
          onClick={() => void handleServiceAction('start')}
        >
          <IconPlay size={12} />
          <span>{tr('Запустить', 'Start')}</span>
        </button>
      )}
    </div>
  );

  const renderModeSwitcher = () => (
    <div
      class="tachyon-mode-switcher"
      role="group"
      aria-label={tr('Режим интерфейса', 'Interface Mode')}
    >
      <button
        type="button"
        class={`tachyon-mode-switcher__btn${uiMode === 'simple' ? ' is-active' : ''}`}
        title={tr(
          'Обычный режим: базовые настройки и быстрый мастер подключений',
          'Simple mode: basic settings and quick connection wizard',
        )}
        onClick={() => handleSetUiMode('simple')}
      >
        {tr('Обычный', 'Simple')}
      </button>
      <button
        type="button"
        class={`tachyon-mode-switcher__btn${uiMode === 'advanced' ? ' is-active' : ''}`}
        title={tr(
          'Расширенный режим: все разделы, условия, балансировщики и тонкие настройки',
          'Advanced mode: all tabs, conditions, balancers and expert settings',
        )}
        onClick={() => handleSetUiMode('advanced')}
      >
        {tr('Расширенный', 'Advanced')}
      </button>
    </div>
  );

  const renderLangDropdown = () => {
    const langLabel = tr('Язык интерфейса', 'Interface language');
    return (
      <div ref={langWrapRef} class="tachyon-topbar__lang-slot">
        <div class={`tachyon-lang-selector${langMenuOpen ? ' is-open' : ''}`}>
          <button
            type="button"
            class="tachyon-topbar__icon-btn tachyon-topbar__lang-btn tachyon-lang-btn"
            aria-expanded={langMenuOpen}
            aria-haspopup="listbox"
            title={langLabel}
            onClick={() => {
              setThemeMenuOpen(false);
              setLangMenuOpen((prev) => !prev);
            }}
          >
            <span class="tachyon-lang-flag">
              <FlagSvg code={currentLang === 'ru' ? 'ru' : 'en'} />
            </span>
            <span class="tachyon-lang-code">{currentLang === 'ru' ? 'RU' : 'EN'}</span>
            <span class="tachyon-lang-caret" aria-hidden="true">▾</span>
          </button>
          {langMenuOpen && (
            <div class="tachyon-lang-menu" role="listbox">
              <div class="tachyon-lang-menu__header">{langLabel}</div>
            {(
              [
                { code: 'en', native: 'English', sub: 'English' },
                { code: 'ru', native: 'Русский', sub: 'Russian' },
              ] as const
            ).map((opt) => {
              const isCurrent = currentLang === opt.code;
              return (
                <button
                  key={opt.code}
                  type="button"
                  role="option"
                  aria-selected={isCurrent}
                  data-lang-option={opt.code}
                  class={`tachyon-lang-option${isCurrent ? ' is-active' : ''}`}
                  onClick={() => {
                    setLangMenuOpen(false);
                    void setLang(opt.code);
                  }}
                >
                  <span class="tachyon-lang-flag">
                    <FlagSvg code={opt.code} />
                  </span>
                  <span class="tachyon-lang-option__text">
                    <span class="tachyon-lang-option__native">{opt.native}</span>
                    <span class="tachyon-lang-option__sub">{opt.sub}</span>
                  </span>
                  {isCurrent && (
                    <span class="tachyon-lang-option__badge tachyon-lang-option__badge--active">
                      <IconCheck size={12} />
                    </span>
                  )}
                </button>
              );
            })}
          </div>
        )}
      </div>
    </div>
    );
  };

  const renderEcoButton = () => (
    <button
      type="button"
      class={`tachyon-topbar__eco-btn${ecoActive ? ' is-active' : ''}`}
      aria-pressed={ecoActive}
      disabled={ecoBusy}
      title={tr(
        'Эко-режим (Tachyon Lite): nice 15, ct mark Short-Circuit + connlimit и пауза фоновых проверок',
        'Tachyon Lite eco mode: nice 15, ct mark Short-Circuit + connlimit, background check hibernation',
      )}
      onClick={() => void handleToggleEco()}
    >
      <IconZap size={14} />
      <span>
        {ecoActive
          ? tr('Эко-режим: Вкл', 'Eco Mode: On')
          : tr('Эко-режим', 'Eco Mode')}
      </span>
    </button>
  );

  const renderSearchBtn = () => (
    <button
      type="button"
      class="tachyon-topbar__icon-btn tachyon-cmdk-trigger"
      title={tr('Быстрый поиск и команды (Ctrl+K)', 'Quick search and commands (Ctrl+K)')}
      aria-label={tr('Поиск', 'Search')}
      onClick={() => {
        setMobileMenuOpen(false);
        setCmdkOpen(true);
      }}
    >
      <IconSearch size={14} />
      <span>{tr('Поиск', 'Search')}</span>
      <kbd class="tachyon-cmdk-kbd">Ctrl+K</kbd>
    </button>
  );

  const renderWizardBtn = () => (
    <button
      type="button"
      class="tachyon-topbar__wizard-btn"
      title={tr('Добавить подключение (Мастер настройки)', 'Add Connection (Setup Wizard)')}
      onClick={() => {
        setMobileMenuOpen(false);
        handleOpenWizard();
      }}
    >
      <IconPlus size={14} />
      <span>{tr('Подключение', 'Connection')}</span>
    </button>
  );

  const renderSidebarPosBtn = (compact: boolean) => (
    <button
      type="button"
      class={`tachyon-topbar__icon-btn tachyon-topbar__sidebar-pos-btn${compact ? '' : ' has-label'}`}
      aria-label={
        sidebarPos === 'top'
          ? tr('Переключить на боковую панель', 'Switch to left sidebar menu')
          : tr('Переключить на верхнее меню', 'Switch to top horizontal menu')
      }
      title={
        sidebarPos === 'top'
          ? tr('Переключить на боковую панель', 'Switch to left sidebar menu')
          : tr('Переключить на верхнее меню', 'Switch to top horizontal menu')
      }
      onClick={handleToggleSidebarPos}
    >
      <SidebarPosIcon isTop={sidebarPos === 'top'} compact={compact} />
      {!compact && (
        <span>
          {sidebarPos === 'top'
            ? tr('Боковое', 'Sidebar')
            : tr('Верхнее', 'Top bar')}
        </span>
      )}
    </button>
  );

  const renderBgAnimBtn = (compact: boolean) => (
    <button
      type="button"
      class={`tachyon-topbar__icon-btn tachyon-topbar__bg-anim-btn${compact ? '' : ' has-label'}${bgAnimEnabled ? ' is-active' : ' is-disabled'}`}
      title={
        bgAnimEnabled
          ? tr('Фоновая анимация: включена (нажмите, чтобы отключить)', 'Background animation: Enabled (click to disable)')
          : tr('Фоновая анимация: отключена (нажмите, чтобы включить)', 'Background animation: Disabled (click to enable)')
      }
      aria-label={
        bgAnimEnabled
          ? tr('Фоновая анимация: включена', 'Background animation: Enabled')
          : tr('Фоновая анимация: отключена', 'Background animation: Disabled')
      }
      aria-pressed={bgAnimEnabled}
      onClick={handleToggleBgAnim}
    >
      <BgWavesIcon enabled={bgAnimEnabled} compact={compact} />
      {!compact && (
        <span>
          {bgAnimEnabled
            ? tr('Анимация', 'Animation')
            : tr('Без анимации', 'No animation')}
        </span>
      )}
    </button>
  );

  const renderThemeAndLang = () => {
    const themeCfg = loadThemeConfig();
    const browserLabel = tr('Как в браузере', 'Browser');
    const scheduleLabel = tr('По расписанию', 'Schedule');
    const modeLabel =
      themeCfg.mode === 'system'
        ? browserLabel
        : themeCfg.mode === 'schedule'
          ? `${scheduleLabel} ${themeCfg.scheduleStart}–${themeCfg.scheduleEnd}`
          : '';
    const allThemes = themeMenuOpen ? getAllThemes() : [];
    const checkMark = (
      <span class="tachyon-theme-menu__check">
        <IconCheck size={13} />
      </span>
    );

    return (
      <>
        <div ref={themeWrapRef} class="tachyon-theme-dropdown-wrap">
          <button
            type="button"
            class={`tachyon-topbar__icon-btn tachyon-topbar__theme-btn tachyon-theme-trigger${themeMenuOpen ? ' is-open' : ''}`}
            aria-expanded={themeMenuOpen}
            aria-haspopup="menu"
            title={`${tr('Тема интерфейса', 'Interface Theme')}: ${activeTheme.name}${modeLabel ? ` (${modeLabel})` : ''}`}
            onClick={() => {
              setLangMenuOpen(false);
              setThemeMenuOpen((prev) => !prev);
            }}
          >
            <span
              class="tachyon-theme-trigger__dot tachyon-theme-pill-dot"
              style={{ background: activeTheme.colors.accent }}
              aria-hidden="true"
            />
            <span class="tachyon-theme-trigger__name">{activeTheme.name}</span>
          </button>
          {themeMenuOpen && (
            <div class="tachyon-theme-menu tachyon-theme-dropdown" role="menu">
              {(
                [
                  ['system', browserLabel],
                  ['schedule', `${scheduleLabel} (${themeCfg.scheduleStart}–${themeCfg.scheduleEnd})`],
                ] as const
              ).map(([mode, label]) => (
                <button
                  key={mode}
                  type="button"
                  role="menuitem"
                  class={`tachyon-theme-menu__item${themeCfg.mode === mode ? ' is-active' : ''}`}
                  data-theme-auto-mode={mode}
                  onClick={() => {
                    void applyAndBroadcastTheme({ mode });
                    setThemeMenuOpen(false);
                  }}
                >
                  <span class="tachyon-theme-menu__label">{label}</span>
                  {themeCfg.mode === mode && checkMark}
                </button>
              ))}
              <div class="tachyon-theme-menu__sep" />
              {allThemes.map((t) => {
                const isCurrent = t.id === activeTheme.id;
                return (
                  <button
                    key={t.id}
                    type="button"
                    role="menuitem"
                    class={`tachyon-theme-menu__item${isCurrent ? ' is-active' : ''}`}
                    data-theme-id={t.id}
                    onClick={() => {
                      void applyAndBroadcastTheme({ mode: 'manual', themeId: t.id });
                      setThemeMenuOpen(false);
                    }}
                  >
                    <span class="tachyon-theme-menu__swatch-pair">
                      <span
                        class="tachyon-theme-menu__swatch-bg"
                        style={{ background: t.colors.bg }}
                      />
                      <span
                        class="tachyon-theme-menu__swatch-accent"
                        style={{ background: t.colors.accent }}
                      />
                    </span>
                    <span class="tachyon-theme-menu__label">
                      {t.id === 'winter-frost' ? tr('Зимняя ночь', 'Winter Frost') : t.name}
                      {t.seasonal && (
                        <span class="tachyon-theme-card__seasonal-badge">
                          {tr('Сезонная', 'Seasonal')}
                        </span>
                      )}
                    </span>
                    {isCurrent && checkMark}
                  </button>
                );
              })}
              <div class="tachyon-theme-menu__sep" />
              <button
                type="button"
                role="menuitem"
                class={`tachyon-theme-menu__item${bgAnimEnabled ? ' is-active' : ''}`}
                data-theme-menu-anim
                onClick={() => handleToggleBgAnim()}
              >
                <span class="tachyon-theme-menu__label">
                  {bgAnimEnabled
                    ? tr('✓ Анимация фона: Вкл', '✓ Background animation: On')
                    : tr('○ Анимация фона: Выкл', '○ Background animation: Off')}
                </span>
              </button>
              <button
                type="button"
                role="menuitem"
                class="tachyon-theme-menu__item tachyon-theme-menu__item--create"
                data-theme-menu-create
                onClick={() => {
                  setThemeMenuOpen(false);
                  openThemeBuilderLazy();
                }}
              >
                {tr('+ Создать свою тему…', '+ Create custom theme…')}
              </button>
              <button
                type="button"
                role="menuitem"
                class="tachyon-theme-menu__item"
                data-theme-menu-settings
                onClick={() => {
                  setThemeMenuOpen(false);
                  openThemeModalLazy();
                }}
              >
                {tr('Все настройки тем…', 'All theme settings…')}
              </button>
            </div>
          )}
        </div>

        {renderLangDropdown()}

        {authEnabled && (
          <button
            type="button"
            class="tachyon-topbar__icon-btn tachyon-topbar__logout-btn"
            title={tr('Выйти из панели', 'Sign out')}
            aria-label={tr('Выйти из панели', 'Sign out')}
            onClick={() => void handleLogout()}
          >
            <IconLogOut size={14} />
          </button>
        )}
      </>
    );
  };

  const renderTopbarControls = (compact: boolean) => (
    <>
      {renderSearchBtn()}
      {/* @tachyon-full-only:start */}
      {renderHistoryButton('tachyon-topbar__history-btn', true)}
      {/* @tachyon-full-only:end */}
      {renderWizardBtn()}
      {compact && (
        <>
          <span class="tachyon-topbar__divider" aria-hidden="true" />
          {renderModeSwitcher()}
        </>
      )}
      {renderSidebarPosBtn(compact)}
      {renderBgAnimBtn(compact)}
      {renderThemeAndLang()}
      {!compact && (
        <button
          type="button"
          class="tachyon-topbar__icon-btn tachyon-topbar__collapse-btn"
          aria-expanded={!topbarCollapsed}
          aria-label={
            topbarCollapsed
              ? tr('Развернуть верхнюю панель', 'Expand top bar')
              : tr('Свернуть верхнюю панель', 'Collapse top bar')
          }
          title={
            topbarCollapsed
              ? tr('Развернуть верхнюю панель', 'Expand top bar')
              : tr('Свернуть верхнюю панель', 'Collapse top bar')
          }
          onClick={handleToggleTopbarCollapsed}
        >
          {topbarCollapsed ? <IconChevronDown size={14} /> : <IconChevronUp size={14} />}
        </button>
      )}
    </>
  );

  const handleBrandClick = useCallback(() => {
    const now = Date.now();
    const recent = brandClicksRef.current.filter((ts) => now - ts <= 1600);
    recent.push(now);
    if (recent.length >= 5) {
      brandClicksRef.current = [];
      if (holiday.active) {
        triggerHolidayFireworks(3200);
        openHolidayFeature('arcade');
        showToast(nextHolidayGreeting(), 'info');
      }
    } else {
      brandClicksRef.current = recent;
    }
    if (sidebarCollapsed && sidebarPos === 'left') {
      handleToggleSidebarCollapsed();
    } else {
      navigateTo('dashboard');
    }
  }, [
    holiday.active,
    sidebarCollapsed,
    sidebarPos,
    handleToggleSidebarCollapsed,
    navigateTo,
  ]);

  const renderBrandBlock = (inlineStatus: boolean) => {
    const logoLabel = sidebarCollapsed
      ? tr('Развернуть боковое меню', 'Expand sidebar')
      : holiday.active
        ? tr(
            'Открыть дашборд (а если потыкать 5 раз, вдруг там что-то есть?)',
            'Open dashboard (try clicking 5 times, something might be hidden)',
          )
        : tr('Открыть дашборд', 'Open dashboard');
    return (
      <div class="tachyon-sidebar__brand">
        <div
          class="tachyon-sidebar__logo-wrap"
          role="button"
          tabIndex={0}
          title={logoLabel}
          aria-label={logoLabel}
          onClick={handleBrandClick}
          onKeyDown={(ev) => {
            if (ev.key === 'Enter' || ev.key === ' ') {
              ev.preventDefault();
              handleBrandClick();
            }
          }}
        >
          <TachyonMark
            size={sidebarCollapsed ? 22 : 20}
            holidayActive={holiday.active}
          />
        </div>
      <div class="tachyon-sidebar__brand-text">
        <div class="tachyon-sidebar__brand-title">
          <span class="tachyon-sidebar__brand-name">Tachyon</span>
          {routerName && (
            <span class="tachyon-sidebar__brand-router" title={routerName}>
              {routerName}
            </span>
          )}
        </div>
        <div class="tachyon-sidebar__brand-sub">
          {uiMode === 'simple'
            ? tr('Обычный режим', 'Simple Mode')
            : tr('Расширенный режим', 'Advanced Mode')}
        </div>
      </div>

      {inlineStatus && (
        <span class={`tachyon-status-pill ${statusDotClass}`}>
          <span class={`tachyon-status-dot ${statusDotClass}`} />
          <span>{statusLabel}</span>
        </span>
      )}

      {sidebarPos === 'left' && (
        <button
          type="button"
          class="tachyon-sidebar__collapse-btn"
          aria-label={
            sidebarCollapsed
              ? tr('Развернуть меню', 'Expand menu')
              : tr('Свернуть меню', 'Collapse menu')
          }
          title={
            sidebarCollapsed
              ? tr('Развернуть меню', 'Expand menu')
              : tr('Свернуть меню', 'Collapse menu')
          }
          onClick={handleToggleSidebarCollapsed}
        >
          {sidebarCollapsed ? (
            <IconChevronRight size={14} />
          ) : (
            <IconChevronLeft size={14} />
          )}
        </button>
      )}
    </div>
    );
  };

  const showNestedMenu = sidebarPos === 'left' || mobileMenuOpen;

  const renderSidebarNav = () => (
    <nav
      class={`tachyon-sidebar__nav${mobileMenuOpen ? ' is-mobile-open' : ''}`}
      aria-label={tr('Навигация Tachyon', 'Tachyon navigation')}
    >
      {NAV_GROUPS.map((group) => {
        if (group.id === 'dashboard') {
          const dash = visibleItems.find((i) => i.key === 'dashboard');
          if (!dash) return null;
          const isActive = resolvedNavKey === 'dashboard';
          return (
            <div key="dashboard" class="tachyon-sidebar__menu-block">
              <button
                type="button"
                data-nav-key="dashboard"
                class={`tachyon-sidebar__nav-item${isActive ? ' is-active' : ''}`}
                onClick={() => navigateTo('dashboard')}
              >
                <NavIcon name={dash.icon} />
                <span class="tachyon-sidebar__nav-label">
                  {formatNavLabel(dash, uiMode)}
                </span>
              </button>
            </div>
          );
        }

        const parentId = group.id as ParentMenuId;
        const groupItems = visibleItems.filter((i) => i.parentMenu === parentId);
        if (groupItems.length === 0) return null;

        const hasActiveChild = groupItems.some((i) => i.key === resolvedNavKey);
        const isOpen =
          showNestedMenu && (expandedMenus[parentId] ?? hasActiveChild);
        const showParentUpdateBadge =
          parentId === 'system' && updates.length > 0;

        return (
          <div key={group.id} class="tachyon-sidebar__menu-block">
            <button
              type="button"
              data-nav-parent={parentId}
              class={`tachyon-sidebar__nav-item tachyon-sidebar__nav-parent${
                hasActiveChild ? ' has-active-child' : ''
              }`}
              aria-expanded={showNestedMenu ? isOpen : undefined}
              onClick={() => {
                if (!showNestedMenu) {
                  const remembered = lastChildByParentRef.current[parentId];
                  const target =
                    remembered && groupItems.some((i) => i.key === remembered)
                      ? remembered
                      : groupItems[0].key;
                  navigateTo(target);
                  return;
                }
                if (sidebarPos === 'left' && sidebarCollapsed) {
                  setSidebarCollapsed(false);
                  writeStorage(SIDEBAR_COLLAPSED_KEY, 'false');
                  void endpoints.prefs.save({ sidebar_collapsed: false }).catch(() => {});
                  setExpandedMenus((prev) => {
                    const next = { ...prev, [parentId]: true };
                    writeStorage(SIDEBAR_EXPANDED_KEY, JSON.stringify(next));
                    return next;
                  });
                  if (!hasActiveChild && groupItems[0]) {
                    navigateTo(groupItems[0].key);
                  }
                  return;
                }
                setExpandedMenus((prev) => {
                  const next = {
                    ...prev,
                    [parentId]: !(prev[parentId] ?? hasActiveChild),
                  };
                  writeStorage(SIDEBAR_EXPANDED_KEY, JSON.stringify(next));
                  return next;
                });
              }}
            >
              <NavIcon name={group.icon} />
              <span class="tachyon-sidebar__nav-label">
                {tr(group.labelRu, group.labelEn)}
              </span>
              {showParentUpdateBadge && (
                <span class="tachyon-sidebar__update-badge" data-parent-update-badge>
                  {updates.length}
                </span>
              )}
              {showNestedMenu && (
                <>
                  <span class="tachyon-sidebar__nav-count">
                    {groupItems.length}
                  </span>
                  <IconChevronDown
                    size={13}
                    className={`tachyon-sidebar__chevron${isOpen ? ' is-open' : ''}`}
                  />
                </>
              )}
            </button>

            {showNestedMenu && (
              <div class={`tachyon-sidebar__submenu${isOpen ? ' is-open' : ''}`}>
                {groupItems.map((sub) => {
                  const isSubActive = sub.key === resolvedNavKey;
                  const showUpdateBadge = sub.key === 'updates' && updates.length > 0;
                  return (
                    <button
                      key={sub.key}
                      type="button"
                      data-nav-key={sub.key}
                      class={`tachyon-sidebar__subitem${isSubActive ? ' is-active' : ''}`}
                      onClick={() => navigateTo(sub.key)}
                    >
                      <span class="tachyon-sidebar__subitem-dot" aria-hidden="true" />
                      <span class="tachyon-sidebar__subitem-label">
                        {formatNavLabel(sub, uiMode)}
                      </span>
                      {showUpdateBadge && (
                        <span class="tachyon-sidebar__update-badge">
                          {updates.length}
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        );
      })}
    </nav>
  );

  return (
    <div
      class="tachyon-app-root"
      data-layout-width={layoutWidth}
      data-topbar-collapsed={String(topbarCollapsed && sidebarPos === 'left')}
    >
      <BackgroundLayer />
      {holiday.active && holidayWidgets && <holidayWidgets.Canvas />}

      {sidebarPos === 'top' && (
        <header class="tachyon-topbar tachyon-mobile-header">
          <div class="tachyon-topbar__left">
            <button
              type="button"
              class="tachyon-topbar__icon-btn tachyon-mobile-menu-btn"
              aria-label={tr('Меню разделов', 'Navigation menu')}
              aria-expanded={mobileMenuOpen}
              onClick={() => setMobileMenuOpen((prev) => !prev)}
            >
              {mobileMenuOpen ? <IconClose size={16} /> : <IconMenu size={16} />}
            </button>
            <button
              type="button"
              class="tachyon-topbar__brand-btn"
              onClick={handleBrandClick}
            >
              <TachyonMark size={18} holidayActive={holiday.active} />
              <span class="tachyon-topbar__brand-name">Tachyon</span>
            </button>
            {activeItem && (
              <span class="tachyon-mobile-active-label">
                {formatNavLabel(activeItem, uiMode)}
              </span>
            )}
            <span class={`tachyon-status-pill ${statusDotClass}`}>
              <span class={`tachyon-status-dot ${statusDotClass}`} />
              <span>{statusLabel}</span>
            </span>
          </div>
        </header>
      )}

      <div
        class="tachyon-shell-layout"
        data-sidebar-pos={sidebarPos}
        data-sidebar-collapsed={String(sidebarCollapsed)}
      >
        <aside
          class={`tachyon-sidebar${mobileMenuOpen ? ' is-mobile-open' : ''}`}
        >
          {sidebarPos === 'top' && holiday.active && <HolidayGarland />}
          {renderBrandBlock(sidebarPos === 'top')}
          {renderSidebarNav()}
          <div class="tachyon-sidebar__footer">
            {sidebarPos === 'top' ? (
              <div class="tachyon-topbar__right">
                {renderServiceControls()}
                {renderTopbarControls(true)}
              </div>
            ) : (
              <div class="tachyon-sidebar__footer-row">
                <div
                  class="tachyon-sidebar__status-card"
                  onClick={() => {
                    if (!holiday.active) return;
                    const now = Date.now();
                    const recent = statusClicksRef.current.filter((t) => now - t <= 1500);
                    recent.push(now);
                    if (recent.length >= 3) {
                      statusClicksRef.current = [];
                      startHolidayShow(false);
                    } else {
                      statusClicksRef.current = recent;
                    }
                  }}
                >
                  <div class="tachyon-sidebar__status-row">
                    <span class={`tachyon-status-dot ${statusDotClass}`} />
                    <span>{statusLabel}</span>
                  </div>
                  <div class="tachyon-sidebar__status-meta">
                    {tr('Ядро: Tachyon Core', 'Engine: Tachyon Core')}
                  </div>
                </div>
              </div>
            )}
          </div>
        </aside>

        <main class="tachyon-main-workspace">
          {sidebarPos === 'left' && (
            <header
              class={`tachyon-topbar${topbarCollapsed ? ' is-collapsed' : ''}`}
            >
              {holiday.active && <HolidayGarland />}
              <div class="tachyon-topbar__left">
                <button
                  type="button"
                  class="tachyon-topbar__icon-btn tachyon-mobile-menu-btn"
                  aria-label={tr('Меню разделов', 'Navigation menu')}
                  aria-expanded={mobileMenuOpen}
                  onClick={() => setMobileMenuOpen((prev) => !prev)}
                >
                  {mobileMenuOpen ? <IconClose size={16} /> : <IconMenu size={16} />}
                </button>
                {renderModeSwitcher()}
                {renderEcoButton()}
                {renderServiceControls()}
              </div>
              <div class="tachyon-topbar__right">{renderTopbarControls(false)}</div>
            </header>
          )}

          {showUpdateBanner && (
            <div class="tachyon-update-banner" role="status">
              <div class="tachyon-update-banner__lead">
                <IconDownload size={15} />
                <span>
                  {tr('Доступно обновление:', 'Update available:')}{' '}
                  {updates
                    .map((u) =>
                      u.current
                        ? `${u.label} ${u.current} -> ${u.latest}`
                        : `${u.label} ${u.latest}`,
                    )
                    .join(' · ')}
                </span>
              </div>
              <div class="tachyon-update-banner__controls">
                <button
                  type="button"
                  class="tachyon-update-banner__action"
                  onClick={() => navigateTo('updates')}
                >
                  {tr('Открыть обновления', 'Open Updates')}
                </button>
                <button
                  type="button"
                  class="tachyon-update-banner__dismiss"
                  title={tr('Скрыть уведомление', 'Dismiss notice')}
                  aria-label={tr('Скрыть уведомление', 'Dismiss notice')}
                  onClick={() => {
                    setDismissedSig(updateSig);
                    writeStorage(DISMISSED_UPDATE_SIG_KEY, updateSig);
                  }}
                >
                  <IconClose size={13} />
                </button>
              </div>
            </div>
          )}

          {showSubnavRow && (
            <div class={`tachyon-topbar tachyon-topbar--subnav${dirtyCount > 0 ? ' is-sticky' : ''}`}>
              {showSubnavTabs && (
                <div class="tachyon-subnav" role="tablist">
                  {subItems.map((sub) => (
                    <button
                      key={sub.key}
                      type="button"
                      role="tab"
                      aria-selected={sub.key === resolvedNavKey}
                      data-nav-key={sub.key}
                      class={`tachyon-subnav__item${
                        sub.key === resolvedNavKey ? ' is-active' : ''
                      }`}
                      onClick={() => navigateTo(sub.key)}
                    >
                      <span>{formatNavLabel(sub, uiMode)}</span>
                      {sub.key === 'updates' && updates.length > 0 && (
                        <span class="tachyon-sidebar__update-badge">
                          {updates.length}
                        </span>
                      )}
                    </button>
                  ))}
                </div>
              )}

              {showSaveBar && (
                <div class="tachyon-subnav-actions">
                  {/* @tachyon-full-only:start */}
                  {renderHistoryButton('tachyon-subnav-history-btn', false)}
                  {/* @tachyon-full-only:end */}
                  <button
                    type="button"
                    class="btn btn-primary tachyon-pane-quickbar__save-btn"
                    disabled={savingDraft || dirtyCount === 0}
                    onClick={() => void handleSaveAndApply()}
                  >
                    <IconCheck size={14} />
                    <span>
                      {savingDraft
                        ? tr('Применение...', 'Applying...')
                        : tr('Сохранить и применить', 'Save & Apply')}
                    </span>
                  </button>
                </div>
              )}
            </div>
          )}

          <div class="tachyon-workspace-body">
            {children ??
              renderActiveScreen(resolvedNavKey, {
                openWizard: handleOpenWizard,
              })}
          </div>
          <footer class="tachyon-footer">
            {holiday.active && holidayWidgets && <holidayWidgets.Tree />}
            <a class="tachyon-footer__link" href="https://github.com/Dushnilin/tachyon#readme" target="_blank" rel="noopener noreferrer">
              <IconExternalLink size={12} />
              <span>{tr('Страница проекта', 'Project Page')}</span>
            </a>
            <span class="tachyon-footer__sep" aria-hidden="true">·</span>
            <a class="tachyon-footer__link" href="https://t.me/tachyon_proxy" target="_blank" rel="noopener noreferrer">
              <IconSend size={12} />
              <span>{tr('Telegram канал', 'Telegram Channel')}</span>
            </a>
            <span class="tachyon-footer__sep" aria-hidden="true">·</span>
            <button
              type="button"
              class="tachyon-footer__link"
              onClick={() => void import('../features/analytics/modals/SupportModal').then((m) => m.openSupportModal())}
            >
              <IconHeart size={12} />
              <span>{tr('Поддержать разработку', 'Support Development')}</span>
            </button>
            {holiday.active && holidayWidgets && (
              <>
                <span class="tachyon-footer__sep" aria-hidden="true">·</span>
                <holidayWidgets.GreetingBtn />
              </>
            )}
            {holiday.active && holidayWidgets && <holidayWidgets.Snowman />}
          </footer>
        </main>
      </div>

      <CommandPalette
        open={cmdkOpen}
        onClose={() => setCmdkOpen(false)}
        navItems={visibleItems}
        onNavigate={navigateTo}
        onOpenWizard={handleOpenWizard}
        onOpenHistory={handleOpenHistory}
        onOpenThemes={() => openThemeModalLazy()}
        onOpenThemeBuilder={() => openThemeBuilderLazy()}
        store={store}
        ecoActive={ecoActive}
        onToggleEco={() => void handleToggleEco()}
        uiMode={uiMode}
        onSetUiMode={handleSetUiMode}
        layoutWidth={layoutWidth}
        onSetLayoutWidth={handleSetLayoutWidth}
        onRestartService={() => void handleServiceAction('restart')}
      />
    </div>
  );
}
