import type { ComponentChildren } from 'preact';
import { useCallback, useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../api/endpoints';
import type { SidebarPos, UiMode } from '../api/types';
import { CommandPalette } from '../components/CommandPalette';
import { openConfigHistoryModal } from '../components/ConfigHistoryModal';
import {
  IconActivity,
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
  IconLayout,
  IconLogOut,
  IconMenu,
  IconNetwork,
  IconPlay,
  IconPlus,
  IconRefresh,
  IconRoute,
  IconSearch,
  IconServer,
  IconSettings,
  IconShield,
  IconShuffle,
  IconSidebar,
  IconSliders,
  IconSparkles,
  IconSquare,
  IconUsers,
  IconWifi,
  IconWrench,
  IconZap,
} from '../components/Icons';
import {
  applyAndBroadcastTheme,
  openThemeBuilderLazy,
  openThemeModal,
  useActiveTheme,
} from '../components/ThemeModal';
import { getLang, setLang, tr, useLang } from '../i18n';
import { appStore, useAppSelector } from '../store/appStore';
import { draftStore, useDraft } from '../store/draftStore';
import { showToast } from '../store/toastStore';
import { loadThemeConfig } from '../theme/engine';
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

function TachyonMark({ size = 20 }: { size?: number }) {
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
      style={{ color: 'var(--accent)', flexShrink: 0 }}
    >
      <circle cx="12" cy="12" r="10" />
      <path d="m8 12 4-8 1 6h3l-4 8-1-6z" />
    </svg>
  );
}

function BackgroundLayer() {
  return (
    <div class="tachyon-bg-layer" aria-hidden="true">
      <svg viewBox="0 0 1440 900" preserveAspectRatio="xMidYMid slice" fill="none">
        <g stroke="var(--bg-grid-stroke)" stroke-width="1">
          <path d="M0 180H1440M0 360H1440M0 540H1440M0 720H1440" />
          <path d="M240 0V900M480 0V900M720 0V900M960 0V900M1200 0V900" />
        </g>
        <g stroke="var(--accent)" stroke-opacity="0.16" stroke-width="1.4">
          <path class="tachyon-stream" d="M-80 210 C 260 120, 620 290, 1520 140" />
          <path class="tachyon-stream s2" d="M-80 420 C 340 310, 860 510, 1520 350" />
          <path class="tachyon-stream s3" d="M-80 650 C 420 560, 920 740, 1520 590" />
          <path class="tachyon-stream s4" d="M-80 790 C 360 720, 960 850, 1520 730" />
          <path class="tachyon-stream s5" d="M-80 95 C 460 190, 980 40, 1520 175" />
        </g>
      </svg>
    </div>
  );
}

function formatNavLabel(item: NavItemDef, uiMode: UiMode): string {
  if (item.key === 'settings:advanced' && uiMode === 'simple') {
    return tr('Система и бэкап', 'System & Backup');
  }
  return tr(item.labelRu, item.labelEn);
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
  const [expandedMenus, setExpandedMenus] = useState<Record<string, boolean>>({});
  const [cmdkOpen, setCmdkOpen] = useState(false);
  const [langMenuOpen, setLangMenuOpen] = useState(false);
  const [serviceBusy, setServiceBusy] = useState<'start' | 'stop' | 'restart' | null>(null);
  const [savingDraft, setSavingDraft] = useState(false);
  const [bgAnimEnabled, setBgAnimEnabled] = useState(
    () => loadThemeConfig().bgAnimation,
  );
  const [dismissedSig, setDismissedSig] = useState<string>(
    () => readStorage(DISMISSED_UPDATE_SIG_KEY) ?? '',
  );

  const langWrapRef = useRef<HTMLDivElement>(null);
  const lastChildByParentRef = useRef<Partial<Record<ParentMenuId, NavKey>>>({});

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
    if (savedNav && savedNav !== activeNav && getNavItem(savedNav)) {
      const allowed = visibleItems.find((i) => i.key === savedNav);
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
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  useEffect(() => {
    if (!langMenuOpen) return;
    const onClickOutside = (ev: MouseEvent) => {
      if (
        langWrapRef.current &&
        ev.target instanceof Node &&
        !langWrapRef.current.contains(ev.target)
      ) {
        setLangMenuOpen(false);
      }
    };
    document.addEventListener('mousedown', onClickOutside);
    return () => document.removeEventListener('mousedown', onClickOutside);
  }, [langMenuOpen]);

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
    openConfigHistoryModal({
      onApplied: () => {
        void appStore.refreshStatus();
      },
    });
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

  const isRunning = Boolean(status?.core_running ?? status?.running);
  const statusLabel = isRunning
    ? tr('Работает', 'Running')
    : tr('Остановлена', 'Stopped');
  const statusDotClass = isRunning ? 'is-ok' : 'is-danger';

  const authEnabled = Boolean(meta?.auth_enabled);
  const routerName = String(meta?.router_name ?? '').trim();
  const currentLang = getLang();

  const updates = useMemo(
    () => collectAvailableUpdates(bootstrap, status),
    [bootstrap, status],
  );
  const updateSig = updates.map((u) => `${u.id}:${u.latest}`).join('|');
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
  const showSaveBar = isSaveBarNavKey(resolvedNavKey) || dirtyCount > 0;
  const showSubnavRow = (sidebarPos === 'top' && subItems.length > 0) || showSaveBar;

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
      <IconRefresh size={14} />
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
            <IconSquare size={12} />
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

  const renderLangDropdown = () => (
    <div ref={langWrapRef} class="tachyon-topbar__lang-slot">
      <button
        type="button"
        class="tachyon-topbar__icon-btn tachyon-topbar__lang-btn"
        aria-expanded={langMenuOpen}
        aria-haspopup="menu"
        title={tr('Язык интерфейса', 'Interface language')}
        onClick={() => setLangMenuOpen((prev) => !prev)}
      >
        <span aria-hidden="true">{currentLang === 'ru' ? '🇷🇺' : '🇬🇧'}</span>
        <span>{currentLang === 'ru' ? 'RU' : 'EN'}</span>
        <span aria-hidden="true" style={{ fontSize: '10px', opacity: 0.7 }}>
          ▾
        </span>
      </button>
      {langMenuOpen && (
        <div class="tachyon-lang-menu" role="menu">
          <button
            type="button"
            role="menuitem"
            data-lang-option="ru"
            class={`tachyon-lang-menu__item${currentLang === 'ru' ? ' is-active' : ''}`}
            onClick={() => {
              setLangMenuOpen(false);
              void setLang('ru');
            }}
          >
            <span>🇷🇺 Русский (RU)</span>
          </button>
          <button
            type="button"
            role="menuitem"
            data-lang-option="en"
            class={`tachyon-lang-menu__item${currentLang === 'en' ? ' is-active' : ''}`}
            onClick={() => {
              setLangMenuOpen(false);
              void setLang('en');
            }}
          >
            <span>🇬🇧 English (EN)</span>
          </button>
        </div>
      )}
    </div>
  );

  const renderTopbarControls = () => (
    <>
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

      {renderHistoryButton('tachyon-topbar__history-btn', true)}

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

      <span class="tachyon-topbar__divider" aria-hidden="true" />

      {renderModeSwitcher()}

      <button
        type="button"
        class={`tachyon-topbar__icon-btn tachyon-topbar__eco-btn${ecoActive ? ' is-active' : ''}`}
        aria-pressed={ecoActive}
        disabled={ecoBusy}
        title={
          ecoActive
            ? tr('Эко-режим Lite включён (снижена нагрузка)', 'Eco Mode (Lite) active')
            : tr('Включить эко-режим Lite (снизить нагрузку CPU/RAM)', 'Enable Eco Mode (Lite) to reduce CPU/RAM')
        }
        onClick={() => void handleToggleEco()}
      >
        <IconZap size={13} />
        <span>{tr('Эко', 'Eco')}</span>
      </button>

      {sidebarPos === 'left' && (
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

      <button
        type="button"
        class="tachyon-topbar__icon-btn tachyon-topbar__sidebar-pos-btn"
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
        <IconSidebar size={14} />
      </button>

      <button
        type="button"
        class={`tachyon-topbar__icon-btn tachyon-topbar__bg-anim-btn${bgAnimEnabled ? ' is-active' : ' is-disabled'}`}
        title={
          bgAnimEnabled
            ? tr('Фоновая анимация: включена', 'Background animation: Enabled')
            : tr('Фоновая анимация: отключена', 'Background animation: Disabled')
        }
        aria-label={
          bgAnimEnabled
            ? tr('Фоновая анимация: включена', 'Background animation: Enabled')
            : tr('Фоновая анимация: отключена', 'Background animation: Disabled')
        }
        aria-pressed={bgAnimEnabled}
        onClick={handleToggleBgAnim}
      >
        <IconSparkles size={14} />
      </button>

      <button
        type="button"
        class="tachyon-topbar__icon-btn tachyon-topbar__theme-btn"
        title={tr('Выбрать тему и шрифты', 'Choose theme and fonts')}
        onClick={() => openThemeModal()}
      >
        <span
          class="tachyon-theme-pill-dot"
          style={{ background: activeTheme.colors.accent }}
          aria-hidden="true"
        />
        <span>{activeTheme.name}</span>
      </button>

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

  const renderBrandBlock = (inlineStatus: boolean) => (
    <div class="tachyon-sidebar__brand">
      <div
        class="tachyon-sidebar__logo-wrap"
        role="button"
        tabIndex={0}
        aria-label={
          sidebarCollapsed
            ? tr('Развернуть боковое меню', 'Expand sidebar')
            : tr('Открыть дашборд', 'Open dashboard')
        }
        onClick={() => {
          if (sidebarCollapsed && sidebarPos === 'left') {
            handleToggleSidebarCollapsed();
          } else {
            navigateTo('dashboard');
          }
        }}
        onKeyDown={(ev) => {
          if (ev.key === 'Enter' || ev.key === ' ') {
            ev.preventDefault();
            if (sidebarCollapsed && sidebarPos === 'left') {
              handleToggleSidebarCollapsed();
            } else {
              navigateTo('dashboard');
            }
          }
        }}
      >
        <TachyonMark size={sidebarCollapsed ? 22 : 20} />
      </div>
      <div class="tachyon-sidebar__brand-text">
        <div class="tachyon-sidebar__brand-title">
          <span>Tachyon</span>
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

  const showNestedMenu = sidebarPos === 'left' || mobileMenuOpen;

  const renderSidebarNav = () => (
    <nav
      class={`tachyon-sidebar__nav${mobileMenuOpen ? ' is-mobile-open' : ''}`}
      aria-label={tr('Навигация Tachyon', 'Tachyon navigation')}
    >
      {sidebarPos === 'left' && (
        <div class="tachyon-sidebar__cta-wrap">
          <button
            type="button"
            class="btn btn-primary tachyon-sidebar__wizard-btn"
            onClick={() => {
              setMobileMenuOpen(false);
              handleOpenWizard();
            }}
          >
            <IconPlus size={14} />
            <span class="tachyon-sidebar__wizard-btn-text">
              {tr('Подключение', 'Connection')}
            </span>
          </button>
        </div>
      )}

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
          showNestedMenu && (Boolean(expandedMenus[parentId]) || hasActiveChild);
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
                  setExpandedMenus((prev) => ({ ...prev, [parentId]: true }));
                  if (!hasActiveChild && groupItems[0]) {
                    navigateTo(groupItems[0].key);
                  }
                  return;
                }
                setExpandedMenus((prev) => ({
                  ...prev,
                  [parentId]: !(prev[parentId] ?? hasActiveChild),
                }));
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
                      <NavIcon name={sub.icon} size={14} />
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
              onClick={() => navigateTo('dashboard')}
            >
              <TachyonMark size={18} />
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

      {sidebarPos === 'left' && (
        <header
          class={`tachyon-topbar${topbarCollapsed ? ' is-collapsed' : ''}`}
        >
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
              onClick={() => navigateTo('dashboard')}
            >
              <TachyonMark size={18} />
              <span class="tachyon-topbar__brand-name">Tachyon</span>
            </button>
            <span class={`tachyon-status-pill ${statusDotClass}`}>
              <span class={`tachyon-status-dot ${statusDotClass}`} />
              <span>{statusLabel}</span>
            </span>
            {renderServiceControls()}
          </div>
          <div class="tachyon-topbar__right">{renderTopbarControls()}</div>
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
          {renderBrandBlock(sidebarPos === 'top')}
          {renderSidebarNav()}
          <div class="tachyon-sidebar__footer">
            {sidebarPos === 'top' ? (
              <div class="tachyon-topbar__right">
                {renderServiceControls()}
                {renderTopbarControls()}
              </div>
            ) : (
              <div class="tachyon-sidebar__status-card">
                <div class="tachyon-sidebar__status-row">
                  <span class={`tachyon-status-dot ${statusDotClass}`} />
                  <span>{statusLabel}</span>
                </div>
                <div class="tachyon-sidebar__status-meta">
                  {tr('Ядро: Tachyon Core', 'Engine: Tachyon Core')}
                </div>
              </div>
            )}
          </div>
        </aside>

        <main class="tachyon-main-workspace">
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
                  class="btn btn-primary"
                  onClick={() => navigateTo('updates')}
                >
                  {tr('Открыть обновления', 'Open Updates')}
                </button>
                <button
                  type="button"
                  class="tachyon-topbar__icon-btn"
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
            <div class="tachyon-topbar tachyon-topbar--subnav">
              {sidebarPos === 'top' && subItems.length > 0 && (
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
                  {renderHistoryButton('tachyon-subnav-history-btn', false)}
                  <button
                    type="button"
                    class="btn btn-primary"
                    disabled={savingDraft || dirtyCount === 0}
                    onClick={() => void handleSaveAndApply()}
                  >
                    {savingDraft
                      ? tr('Применение...', 'Applying...')
                      : tr('Сохранить и применить', 'Save & Apply')}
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
        </main>
      </div>

      <CommandPalette
        open={cmdkOpen}
        onClose={() => setCmdkOpen(false)}
        navItems={visibleItems}
        onNavigate={navigateTo}
        onOpenWizard={handleOpenWizard}
        onOpenHistory={handleOpenHistory}
        onOpenThemes={() => openThemeModal()}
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
