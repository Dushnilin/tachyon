// @ts-nocheck
/* eslint-disable */
/* eslint-disable @typescript-eslint/no-explicit-any */
import { svgEl } from '../helpers';
import { writeLocalStorageIfChanged } from '../helpers/storage';
import {
  isTabVisibleInUci,
  syncSubTabMenuVisibility,
} from './helpers/tabVisibility';
import { isTabAllowedInEdition } from './helpers/edition';
import {
  showToast,
  installLuciNotificationInterceptor,
} from '../helpers/showToast';
import { tr } from './helpers/i18n';
import {
  formatPanelDocumentTitle,
  resolveCustomRouterName,
} from './helpers/routerNameTitle';
import { getRouterUiPrefs, setRouterUiPrefs } from './helpers/uiPrefs';
import { renderTachyonUiMarkSvg } from '../icons/duckMascot';
import {
  renderZapIcon,
  renderPlusIcon,
  renderWandIcon,
  renderXIcon,
} from '../icons';
import { TachyonShellMethods } from './methods/shell';
import { fetchServicesInfo } from './fetchers/fetchServicesInfo';
import { store, StoreType } from './services/store.service';
import { ensureSystemInfo } from './services/systemInfo.service';
import { applyUiStateToStore } from './services/uiState.service';
import {
  activateAppShellNavKey,
  registerAppShellNavActivator,
} from './services/tab.service';
import { openConnectionWizardModal } from './connectionWizard';
import {
  openConfigHistoryModal,
  countUnsavedChanges,
  captureFormBaseline,
} from './configHistoryModal';

export { activateAppShellNavKey };
import {
  mountLanguageSelector,
  UiLanguageCapabilities,
} from './languageSelector';
import {
  fetchPanelAuthStatus,
  installPanelAuth401Interceptor,
  logoutPanelSession,
  PANEL_AUTH_CHANGED_EVENT,
} from './panelAuthCard';
import { createTopbarThemeDropdown } from './themes/themeControls';
import {
  BG_ANIMATION_CHANGED_EVENT,
  isBgAnimationEnabled,
  setBgAnimationEnabled,
} from './themes/themeCatalog';
import { initCommandPalette, openCommandPalette } from './commandPalette';

export type TachyonUiMode = 'simple' | 'advanced';
export type TachyonSidebarPos = 'left' | 'top';
export type TachyonLayoutWidth = 'compact' | 'full';

const UI_MODE_STORAGE_KEY = 'tachyon_ui_mode_v1';
const SIDEBAR_POS_STORAGE_KEY = 'tachyon_sidebar_pos_v1';
const LAYOUT_WIDTH_STORAGE_KEY = 'tachyon_ui_layout_width_v1';
const SIDEBAR_COLLAPSED_STORAGE_KEY = 'tachyon_sidebar_collapsed_v1';
const TOPBAR_COLLAPSED_STORAGE_KEY = 'tachyon_topbar_collapsed_v1';
const SIDEBAR_EXPANDED_MENUS_KEY = 'tachyon_sidebar_menus_v1';
const ACTIVE_NAV_STORAGE_KEY = 'tachyon_active_nav_key_v1';
const DISMISSED_UPDATE_SIG_KEY = 'tachyon_dismissed_update_sig_v1';

export interface AvailableComponentUpdate {
  id: 'tachyon' | 'tachyon-core';
  label: string;
  current: string;
  latest: string;
}

export function collectAvailableComponentUpdates(
  sysInfo: Partial<StoreType['diagnosticsSystemInfo']> | null | undefined,
  updatesChecks: Partial<StoreType['updatesChecks']> | null | undefined,
): AvailableComponentUpdate[] {
  const out: AvailableComponentUpdate[] = [];
  const pushIfOutdated = (
    id: 'tachyon' | 'tachyon-core',
    label: string,
    sysFlag: unknown,
    sysCur: string | undefined,
    sysLatest: string | undefined,
    checkEntry: StoreType['updatesChecks']['tachyon'] | undefined,
  ) => {
    if (checkEntry?.status === 'latest' || checkEntry?.status === 'dev') {
      return;
    }
    const checkOutdated =
      checkEntry?.status === 'outdated' ||
      checkEntry?.status === 'outdated_same_release';
    const sysOutdated = sysFlag === 1 || sysFlag === true || sysFlag === '1';
    if (!checkOutdated && !sysOutdated) {
      return;
    }
    const current = String(checkEntry?.current_version || sysCur || '').trim();
    const latest = String(checkEntry?.latest_version || sysLatest || '').trim();
    if (!latest) {
      return;
    }
    out.push({ id, label, current, latest });
  };

  pushIfOutdated(
    'tachyon',
    'Tachyon',
    sysInfo?.tachyon_update_available,
    sysInfo?.tachyon_version,
    sysInfo?.tachyon_latest_version,
    updatesChecks?.tachyon,
  );
  pushIfOutdated(
    'tachyon-core',
    'Tachyon Core',
    sysInfo?.tachyon_core_update_available,
    sysInfo?.tachyon_core_version,
    sysInfo?.tachyon_core_latest_version,
    updatesChecks?.['tachyon-core'],
  );
  return out;
}

export function getSavedActiveNavKey(): string | null {
  try {
    if (typeof localStorage !== 'undefined') {
      const val = localStorage.getItem(ACTIVE_NAV_STORAGE_KEY);
      if (val && typeof val === 'string') return val.trim() || null;
    }
  } catch {
    // ignore
  }
  const fromRouter = getRouterUiPrefs()?.active_nav_key;
  if (typeof fromRouter === 'string' && fromRouter.trim()) {
    return fromRouter.trim();
  }
  return null;
}

export function saveActiveNavKey(key: string): void {
  if (!key) return;
  writeLocalStorageIfChanged(ACTIVE_NAV_STORAGE_KEY, key);
  setRouterUiPrefs({ active_nav_key: key });
}

export function getUiMode(): TachyonUiMode {
  try {
    if (typeof localStorage !== 'undefined') {
      const val = localStorage.getItem(UI_MODE_STORAGE_KEY);
      if (val === 'basic') return 'simple';
      if (val === 'advanced' || val === 'simple') return val;
    }
  } catch {
    // ignore
  }
  const fromRouter = getRouterUiPrefs()?.ui_mode;
  if (String(fromRouter) === 'basic') return 'simple';
  if (fromRouter === 'advanced' || fromRouter === 'simple') return fromRouter;
  return 'simple';
}

export function setUiMode(mode: TachyonUiMode): void {
  writeLocalStorageIfChanged(UI_MODE_STORAGE_KEY, mode);
  setRouterUiPrefs({ ui_mode: mode });
  if (typeof document !== 'undefined' && document.body) {
    document.body.setAttribute('data-tachyon-ui-mode', mode);
  }
}

export function getSidebarPos(): TachyonSidebarPos {
  try {
    if (typeof localStorage !== 'undefined') {
      const val = localStorage.getItem(SIDEBAR_POS_STORAGE_KEY);
      if (val === 'top') return 'top';
      if (val === 'left' || val === 'right') return 'left';
    }
  } catch {
    // ignore
  }
  const fromRouter = String(getRouterUiPrefs()?.sidebar_pos ?? '');
  if (fromRouter === 'left' || fromRouter === 'right') {
    return 'left';
  }
  return 'top';
}

export function setSidebarPos(pos: TachyonSidebarPos): void {
  writeLocalStorageIfChanged(SIDEBAR_POS_STORAGE_KEY, pos);
  setRouterUiPrefs({ sidebar_pos: pos });
}

export function getLayoutWidth(): TachyonLayoutWidth {
  try {
    if (typeof localStorage !== 'undefined') {
      const val = localStorage.getItem(LAYOUT_WIDTH_STORAGE_KEY);
      if (val === 'compact' || val === 'full') return val;
    }
  } catch {
    // ignore
  }
  const fromRouter = String(getRouterUiPrefs()?.layout_width ?? '');
  if (fromRouter === 'full') return 'full';
  return 'compact';
}

export function setLayoutWidth(width: TachyonLayoutWidth): void {
  const normalized: TachyonLayoutWidth = width === 'full' ? 'full' : 'compact';
  writeLocalStorageIfChanged(LAYOUT_WIDTH_STORAGE_KEY, normalized);
  setRouterUiPrefs({ layout_width: normalized });
  if (typeof document !== 'undefined') {
    document.documentElement?.setAttribute?.('data-tachyon-width', normalized);
    document.body?.setAttribute?.('data-tachyon-width', normalized);
    document
      .querySelector?.('#cbi-tachyon')
      ?.setAttribute?.('data-tachyon-width', normalized);
    document
      .querySelector?.('.tachyon-shell-layout')
      ?.setAttribute?.('data-tachyon-width', normalized);
  }
}

export function getSidebarCollapsed(): boolean {
  try {
    if (typeof localStorage !== 'undefined') {
      const val = localStorage.getItem(SIDEBAR_COLLAPSED_STORAGE_KEY);
      if (val === 'true' || val === 'false') return val === 'true';
    }
  } catch {
    // ignore
  }
  const fromRouter = getRouterUiPrefs()?.sidebar_collapsed;
  return typeof fromRouter === 'boolean' ? fromRouter : false;
}

export function setSidebarCollapsed(collapsed: boolean): void {
  writeLocalStorageIfChanged(
    SIDEBAR_COLLAPSED_STORAGE_KEY,
    collapsed ? 'true' : 'false',
  );
  setRouterUiPrefs({ sidebar_collapsed: collapsed });
}

export function getTopbarCollapsed(): boolean {
  try {
    if (typeof localStorage !== 'undefined') {
      const val = localStorage.getItem(TOPBAR_COLLAPSED_STORAGE_KEY);
      if (val === 'true' || val === 'false') return val === 'true';
    }
  } catch {
    // ignore
  }
  const fromRouter = getRouterUiPrefs()?.topbar_collapsed;
  return typeof fromRouter === 'boolean' ? fromRouter : false;
}

export function setTopbarCollapsed(collapsed: boolean): void {
  writeLocalStorageIfChanged(
    TOPBAR_COLLAPSED_STORAGE_KEY,
    collapsed ? 'true' : 'false',
  );
  setRouterUiPrefs({ topbar_collapsed: collapsed });
}

function hasSavedExpandedMenus(): boolean {
  try {
    if (typeof localStorage !== 'undefined') {
      const raw = localStorage.getItem(SIDEBAR_EXPANDED_MENUS_KEY);
      if (raw !== null) return true;
    }
  } catch {
    // ignore
  }
  const fromRouter = getRouterUiPrefs()?.sidebar_expanded_menus;
  return Array.isArray(fromRouter);
}

function getExpandedMenus(): Set<string> {
  try {
    if (typeof localStorage !== 'undefined') {
      const raw = localStorage.getItem(SIDEBAR_EXPANDED_MENUS_KEY);
      if (raw !== null) {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed)) return new Set(parsed.map(String));
      }
    }
  } catch {
    // ignore
  }
  const fromRouter = getRouterUiPrefs()?.sidebar_expanded_menus;
  if (Array.isArray(fromRouter)) {
    return new Set(fromRouter.map(String));
  }
  return new Set();
}

function saveExpandedMenus(menus: Set<string>): void {
  const arr = Array.from(menus);
  writeLocalStorageIfChanged(SIDEBAR_EXPANDED_MENUS_KEY, JSON.stringify(arr));
  setRouterUiPrefs({ sidebar_expanded_menus: arr });
}

export interface NavItemDef {
  key: string;
  uciTabId: string;
  luciTab: string;
  subTab?: 'sections' | 'conditions' | 'outbounds' | 'balancers';
  settingsSubTab?:
    | 'dns'
    | 'network'
    | 'services'
    | 'updates'
    | 'ai'
    | 'navigation'
    | 'advanced';
  parentMenu?: 'routing' | 'clients' | 'analytics' | 'system';
  simpleVisible: boolean;
  labelRu: string;
  labelEn: string;
  subtitleRu: string;
  subtitleEn: string;
  iconPaths: Array<{ tag: string; attrs: Record<string, string> }>;
}

interface ParentMenuDef {
  id: 'routing' | 'clients' | 'analytics' | 'system';
  labelRu: string;
  labelEn: string;
  iconPaths: Array<{ tag: string; attrs: Record<string, string> }>;
}

const PARENT_MENUS: ParentMenuDef[] = [
  {
    id: 'routing',
    labelRu: 'Маршруты',
    labelEn: 'Routing',
    iconPaths: [
      { tag: 'circle', attrs: { cx: '6', cy: '19', r: '3' } },
      {
        tag: 'path',
        attrs: { d: 'M9 19h8.5a3.5 3.5 0 0 0 0-7h-11a3.5 3.5 0 0 1 0-7H15' },
      },
      { tag: 'circle', attrs: { cx: '18', cy: '5', r: '3' } },
    ],
  },
  {
    id: 'clients',
    labelRu: 'Клиенты и сеть',
    labelEn: 'Clients & Network',
    iconPaths: [
      {
        tag: 'path',
        attrs: { d: 'M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2' },
      },
      { tag: 'circle', attrs: { cx: '9', cy: '7', r: '4' } },
      { tag: 'path', attrs: { d: 'M22 21v-2a4 4 0 0 0-3-3.87' } },
      { tag: 'path', attrs: { d: 'M16 3.13a4 4 0 0 1 0 7.75' } },
    ],
  },
  {
    id: 'analytics',
    labelRu: 'Аналитика',
    labelEn: 'Analytics',
    iconPaths: [
      { tag: 'polyline', attrs: { points: '22 12 18 12 15 21 9 3 6 12 2 12' } },
    ],
  },
  {
    id: 'system',
    labelRu: 'Настройки',
    labelEn: 'Settings',
    iconPaths: [
      { tag: 'circle', attrs: { cx: '12', cy: '12', r: '3' } },
      {
        tag: 'path',
        attrs: {
          d: 'M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z',
        },
      },
    ],
  },
];

const NAV_ITEMS: NavItemDef[] = [
  {
    key: 'dashboard',
    uciTabId: 'dashboard',
    luciTab: 'dashboard',
    simpleVisible: true,
    labelRu: 'Дашборд',
    labelEn: 'Dashboard',
    subtitleRu: 'Состояние маршрутов и инфраструктуры в реальном времени',
    subtitleEn: 'Real-time routing and infrastructure status',
    iconPaths: [
      {
        tag: 'rect',
        attrs: { x: '3', y: '3', width: '7', height: '7', rx: '1.5' },
      },
      {
        tag: 'rect',
        attrs: { x: '14', y: '3', width: '7', height: '7', rx: '1.5' },
      },
      {
        tag: 'rect',
        attrs: { x: '14', y: '14', width: '7', height: '7', rx: '1.5' },
      },
      {
        tag: 'rect',
        attrs: { x: '3', y: '14', width: '7', height: '7', rx: '1.5' },
      },
    ],
  },
  // Маршруты submenu
  {
    key: 'section:sections',
    uciTabId: 'section',
    luciTab: 'section',
    subTab: 'sections',
    parentMenu: 'routing',
    simpleVisible: true,
    labelRu: 'Секции маршрутов',
    labelEn: 'Routing Sections',
    subtitleRu: 'Правила направления трафика по сервисам и подключениям',
    subtitleEn: 'Traffic routing rules across services and connections',
    iconPaths: [
      { tag: 'circle', attrs: { cx: '6', cy: '19', r: '3' } },
      {
        tag: 'path',
        attrs: { d: 'M9 19h8.5a3.5 3.5 0 0 0 0-7h-11a3.5 3.5 0 0 1 0-7H15' },
      },
      { tag: 'circle', attrs: { cx: '18', cy: '5', r: '3' } },
    ],
  },
  {
    key: 'section:outbounds',
    uciTabId: 'outbounds',
    luciTab: 'section',
    subTab: 'outbounds',
    parentMenu: 'routing',
    simpleVisible: true,
    labelRu: 'Узлы и подписки',
    labelEn: 'Nodes & Sources',
    subtitleRu: 'Глобальный пул подписок, прокси-ссылок, туннелей и Desync',
    subtitleEn: 'Global pool of subscriptions, proxy links, tunnels and Desync',
    iconPaths: [
      {
        tag: 'rect',
        attrs: { x: '2', y: '3', width: '20', height: '7', rx: '2' },
      },
      {
        tag: 'rect',
        attrs: { x: '2', y: '14', width: '20', height: '7', rx: '2' },
      },
      { tag: 'line', attrs: { x1: '6', y1: '6.5', x2: '6.01', y2: '6.5' } },
      { tag: 'line', attrs: { x1: '6', y1: '17.5', x2: '6.01', y2: '17.5' } },
    ],
  },
  {
    key: 'section:conditions',
    uciTabId: 'conditions',
    luciTab: 'section',
    subTab: 'conditions',
    parentMenu: 'routing',
    simpleVisible: true,
    labelRu: 'Условия трафика',
    labelEn: 'Traffic Conditions',
    subtitleRu:
      'Атомарные и составные булевы правила фильтрации (AND / OR / NOT)',
    subtitleEn: 'Atomic and composite boolean traffic matching rules',
    iconPaths: [
      {
        tag: 'polygon',
        attrs: { points: '22 3 2 3 10 12.46 10 19 14 21 14 12.46 22 3' },
      },
    ],
  },
  {
    key: 'section:balancers',
    uciTabId: 'balancers',
    luciTab: 'section',
    subTab: 'balancers',
    parentMenu: 'routing',
    simpleVisible: true,
    labelRu: 'Балансировщики',
    labelEn: 'Balancers',
    subtitleRu:
      'Политики автоматического выбора URLTest и отказоустойчивости Priority',
    subtitleEn: 'URLTest auto-selection and Priority failover policies',
    iconPaths: [
      { tag: 'path', attrs: { d: 'M16 3h5v5' } },
      { tag: 'path', attrs: { d: 'M4 20 21 3' } },
      { tag: 'path', attrs: { d: 'M21 16v5h-5' } },
      { tag: 'path', attrs: { d: 'M15 15l6 6' } },
      { tag: 'path', attrs: { d: 'M4 4l5 5' } },
    ],
  },
  // Клиенты и сеть submenu
  {
    key: 'profile',
    uciTabId: 'profile',
    luciTab: 'profile',
    parentMenu: 'clients',
    simpleVisible: true,
    labelRu: 'Семейные профили',
    labelEn: 'Family Profiles',
    subtitleRu:
      'Группировка домашних устройств, фильтрация контента и SafeSearch',
    subtitleEn: 'Group home devices, content filtering and SafeSearch',
    iconPaths: [
      {
        tag: 'path',
        attrs: { d: 'M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2' },
      },
      { tag: 'circle', attrs: { cx: '9', cy: '7', r: '4' } },
    ],
  },
  {
    key: 'schedule',
    uciTabId: 'schedule',
    luciTab: 'schedule',
    parentMenu: 'clients',
    simpleVisible: true,
    labelRu: 'Родительский контроль',
    labelEn: 'Parental Control',
    subtitleRu: 'Расписание доступа в интернет и лимиты по дням недели',
    subtitleEn: 'Internet access schedules and time rules',
    iconPaths: [
      { tag: 'circle', attrs: { cx: '12', cy: '12', r: '10' } },
      { tag: 'polyline', attrs: { points: '12 6 12 12 16 14' } },
    ],
  },
  {
    key: 'guest_mode',
    uciTabId: 'guest_mode',
    luciTab: 'guest_mode',
    parentMenu: 'clients',
    simpleVisible: true,
    labelRu: 'Гостевой режим',
    labelEn: 'Guest Mode',
    subtitleRu: 'Изоляция гостевых устройств от локальной сети и квоты трафика',
    subtitleEn: 'Isolate guest devices from LAN with daily quotas',
    iconPaths: [
      { tag: 'path', attrs: { d: 'M5 12.55a11 11 0 0 1 14.08 0' } },
      { tag: 'path', attrs: { d: 'M1.42 9a16 16 0 0 1 21.16 0' } },
      { tag: 'path', attrs: { d: 'M8.53 16.11a6 6 0 0 1 6.95 0' } },
      { tag: 'line', attrs: { x1: '12', y1: '20', x2: '12.01', y2: '20' } },
    ],
  },
  {
    key: 'server',
    uciTabId: 'server',
    luciTab: 'server',
    parentMenu: 'clients',
    simpleVisible: true,
    labelRu: 'Серверы (Inbound)',
    labelEn: 'Inbound Servers',
    subtitleRu:
      'Собственные VPN и прокси-серверы на роутере для внешних устройств',
    subtitleEn: 'Host VPN and proxy servers on the router for external devices',
    iconPaths: [
      {
        tag: 'path',
        attrs: { d: 'M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z' },
      },
    ],
  },
  // Аналитика submenu
  {
    key: 'diagnostic',
    uciTabId: 'diagnostic',
    luciTab: 'diagnostic',
    parentMenu: 'analytics',
    simpleVisible: true,
    labelRu: 'Диагностика',
    labelEn: 'Diagnostics',
    subtitleRu:
      'Проверка сервисов, автодоктор, тест скорости DNS и трассировка правил',
    subtitleEn: 'Health checks, doctor, DNS benchmark and rule tracer',
    iconPaths: [
      {
        tag: 'path',
        attrs: {
          d: 'M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z',
        },
      },
    ],
  },
  {
    key: 'monitoring',
    uciTabId: 'monitoring',
    luciTab: 'monitoring',
    parentMenu: 'analytics',
    simpleVisible: true,
    labelRu: 'Мониторинг сессий',
    labelEn: 'Live Monitoring',
    subtitleRu:
      'Активные сессии, коннекты, домены и маршруты в реальном времени',
    subtitleEn: 'Live connections, domains and route inspection',
    iconPaths: [
      { tag: 'polyline', attrs: { points: '22 12 18 12 15 21 9 3 6 12 2 12' } },
    ],
  },
  // Настройки submenu
  {
    key: 'settings:navigation',
    uciTabId: 'settings',
    luciTab: 'settings',
    settingsSubTab: 'navigation',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'Дашборд и интерфейс',
    labelEn: 'Dashboard & Interface',
    subtitleRu: 'Пресеты дашборда, 2-колоночная раскладка виджетов и меню',
    subtitleEn: 'Dashboard presets, 2-column widget layout and menu order',
    iconPaths: [
      {
        tag: 'rect',
        attrs: { x: '3', y: '3', width: '18', height: '18', rx: '2' },
      },
      { tag: 'line', attrs: { x1: '9', y1: '3', x2: '9', y2: '21' } },
    ],
  },
  {
    key: 'settings:dns',
    uciTabId: 'settings_dns',
    luciTab: 'settings',
    settingsSubTab: 'dns',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'DNS и защита',
    labelEn: 'DNS & Protection',
    subtitleRu:
      'Параметры DNS-резолвера, шифрования DoH/DoT и отказоустойчивости',
    subtitleEn: 'DNS resolver, DoH/DoT encryption and failover settings',
    iconPaths: [
      { tag: 'circle', attrs: { cx: '12', cy: '12', r: '10' } },
      { tag: 'line', attrs: { x1: '2', y1: '12', x2: '22', y2: '12' } },
    ],
  },
  {
    key: 'settings:network',
    uciTabId: 'settings_network',
    luciTab: 'settings',
    settingsSubTab: 'network',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'Сеть и TUN',
    labelEn: 'Network & TUN',
    subtitleRu: 'Параметры перехвата трафика, интерфейсов LAN/WAN и TUN',
    subtitleEn: 'Traffic interception, LAN/WAN interfaces and TUN settings',
    iconPaths: [
      {
        tag: 'rect',
        attrs: { x: '2', y: '2', width: '20', height: '8', rx: '2' },
      },
      {
        tag: 'rect',
        attrs: { x: '2', y: '14', width: '20', height: '8', rx: '2' },
      },
    ],
  },
  {
    key: 'settings:services',
    uciTabId: 'settings_services',
    luciTab: 'settings',
    settingsSubTab: 'services',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'Сервисы и порты',
    labelEn: 'Services & Ports',
    subtitleRu: 'Порты прокси, панель YACD, P2P и сопутствующие службы',
    subtitleEn: 'Proxy ports, YACD panel, P2P and companion services',
    iconPaths: [{ tag: 'circle', attrs: { cx: '12', cy: '12', r: '3' } }],
  },
  {
    key: 'updates',
    uciTabId: 'updates',
    luciTab: 'updates',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'Компоненты и ядро',
    labelEn: 'Components & Core',
    subtitleRu:
      'Управление ядром Tachyon Core, модулями и обновлениями системы',
    subtitleEn: 'Manage Tachyon Core, components and updates',
    iconPaths: [
      {
        tag: 'path',
        attrs: {
          d: 'M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z',
        },
      },
      { tag: 'polyline', attrs: { points: '3.27 6.96 12 12.01 20.73 6.96' } },
      { tag: 'line', attrs: { x1: '12', y1: '22.08', x2: '12', y2: '12' } },
    ],
  },
  {
    key: 'settings:updates',
    uciTabId: 'settings_updates',
    luciTab: 'settings',
    settingsSubTab: 'updates',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'Обновления списков',
    labelEn: 'Lists & Presets',
    subtitleRu: 'Расписание обновления гео-баз, правил и компонентов',
    subtitleEn: 'Geo-databases, rulesets and component update schedule',
    iconPaths: [
      { tag: 'polyline', attrs: { points: '23 4 23 10 17 10' } },
      { tag: 'path', attrs: { d: 'M20.49 15a9 9 0 1 1-2.12-9.36L23 10' } },
    ],
  },
  {
    key: 'settings:ai',
    uciTabId: 'settings_ai',
    luciTab: 'settings',
    settingsSubTab: 'ai',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'ИИ и Watchdog',
    labelEn: 'AI & Watchdog',
    subtitleRu: 'Автоматический сторож (Watchdog), восстановление и ИИ-агент',
    subtitleEn: 'Automated Watchdog recovery and AI diagnostics agent',
    iconPaths: [
      {
        tag: 'path',
        attrs: {
          d: 'M12 2v4M12 18v4M4.93 4.93l2.83 2.83M16.24 16.24l2.83 2.83M2 12h4M18 12h4',
        },
      },
    ],
  },
  {
    key: 'telegram',
    uciTabId: 'telegram',
    luciTab: 'telegram',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'Telegram-бот',
    labelEn: 'Telegram Bot',
    subtitleRu: 'Удалённое управление маршрутами и уведомления через Telegram',
    subtitleEn: 'Remote route control and notifications via Telegram',
    iconPaths: [
      { tag: 'line', attrs: { x1: '22', y1: '2', x2: '11', y2: '13' } },
      { tag: 'polygon', attrs: { points: '22 2 15 22 11 13 2 9 22 2' } },
    ],
  },
  {
    key: 'settings:advanced',
    uciTabId: 'settings_advanced',
    luciTab: 'settings',
    settingsSubTab: 'advanced',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'Расширенные настройки',
    labelEn: 'Advanced Settings',
    subtitleRu:
      'Параметры ядра, резервное копирование конфигурации и логирование',
    subtitleEn: 'Core settings, configuration backup and logging',
    iconPaths: [
      {
        tag: 'path',
        attrs: {
          d: 'M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2z',
        },
      },
    ],
  },
];

function getUciGetter():
  | ((pkg: string, sec: string, opt: string) => any)
  | null {
  const lexicalUci = typeof uci !== 'undefined' ? (uci as any) : null;
  if (lexicalUci && typeof lexicalUci.get === 'function') {
    return (pkg, sec, opt) => lexicalUci.get(pkg, sec, opt);
  }
  const g = globalThis as any;
  if (g.uci && typeof g.uci.get === 'function') {
    return (pkg, sec, opt) => g.uci.get(pkg, sec, opt);
  }
  if (g.L?.uci && typeof g.L.uci.get === 'function') {
    return (pkg, sec, opt) => g.L.uci.get(pkg, sec, opt);
  }
  return null;
}

function isLuciTabVisibleInUci(
  tabId: string,
  customCheck?: (id: string) => boolean,
): boolean {
  if (!isTabAllowedInEdition(tabId)) return false;
  if (tabId === 'settings' || tabId === 'settings:navigation') return true;
  if (typeof customCheck === 'function') {
    try {
      return customCheck(tabId);
    } catch {
      // fall through to direct uci check
    }
  }
  const uciGet = getUciGetter();
  if (!uciGet) return true;
  return isTabVisibleInUci(tabId, (option) =>
    uciGet('tachyon', 'settings', option),
  );
}

function getLuciTabOrderFromUci(customOrder?: () => string[]): string[] {
  if (typeof customOrder === 'function') {
    try {
      const res = customOrder();
      if (Array.isArray(res) && res.length > 0) return res;
    } catch {
      // fall through
    }
  }
  const uciGet = getUciGetter();
  if (!uciGet) return [];
  const raw = uciGet('tachyon', 'settings', 'tab_order');
  if (Array.isArray(raw)) return raw;
  if (typeof raw === 'string' && raw.trim()) {
    return raw.trim().split(/\s+/);
  }
  return [];
}

function renderNavIcon(
  paths: Array<{ tag: string; attrs: Record<string, string> }>,
  size = 18,
): SVGElement {
  return svgEl(
    'svg',
    {
      viewBox: '0 0 24 24',
      width: String(size),
      height: String(size),
      fill: 'none',
      stroke: 'currentColor',
      'stroke-width': '2',
      'stroke-linecap': 'round',
      'stroke-linejoin': 'round',
      class: 'tachyon-sidebar__icon',
    },
    paths.map((p) => svgEl(p.tag as keyof SVGElementTagNameMap, p.attrs)),
  );
}

export interface MountAppShellOptions {
  mapEl?: HTMLElement;
  defaultNavKey?: string;
  capabilities?: UiLanguageCapabilities;
  uiCapabilities?: UiLanguageCapabilities;
  onSelectSectionSubTab?: (subKey: string) => void;
  getActiveSectionSubTab?: () => string;
  onReloadMap?: () => void;
  isTabVisible?: (luciTab: string) => boolean;
  getTabOrder?: () => string[];
}

let modalEnhancementsInstalled = false;

export function installModalHeaderCloseEnhancements(): void {
  if (typeof document === 'undefined' || modalEnhancementsInstalled) return;
  modalEnhancementsInstalled = true;

  const hideActiveModal = () => {
    const g = globalThis as any;
    if (
      typeof ui !== 'undefined' &&
      typeof (ui as any)?.hideModal === 'function'
    ) {
      (ui as any).hideModal();
    } else if (g.ui && typeof g.ui.hideModal === 'function') {
      g.ui.hideModal();
    } else if (g.L?.hideModal && typeof g.L.hideModal === 'function') {
      g.L.hideModal();
    } else {
      document.body?.classList?.remove?.('modal-overlay-active');
    }
    if (typeof CustomEvent === 'function' && typeof document !== 'undefined') {
      document.dispatchEvent?.(new CustomEvent('tachyon-modal-hidden'));
    }
  };

  const injectHeaderCloseButton = (modalEl: HTMLElement | null) => {
    if (!modalEl) return;
    if (modalEl.querySelector('.tachyon-modal__header-close')) return;
    const headingEl = modalEl.querySelector<HTMLElement>(
      ':scope > h4, :scope > h3, :scope > .tachyon-wizard > .tachyon-wizard__header',
    );
    if (!headingEl || headingEl.classList.contains('tachyon-wizard__header')) {
      return;
    }
    headingEl.classList.add('tachyon-modal__sticky-header');
    const closeBtn = E(
      'button',
      {
        type: 'button',
        class: 'tachyon-modal__header-close',
        title: `${tr('Закрыть', 'Close')} (Esc)`,
        'aria-label': tr('Закрыть', 'Close'),
        click: (ev: MouseEvent) => {
          ev.preventDefault();
          ev.stopPropagation();
          hideActiveModal();
        },
      } as any,
      [renderXIcon(14)],
    );
    headingEl.appendChild(closeBtn);
  };

  const scanOverlay = () => {
    if (typeof document.querySelectorAll !== 'function') return;
    const modals = document.querySelectorAll<HTMLElement>(
      '#modal_overlay > .modal, .cbi-modal, .modal',
    );
    modals.forEach((m) => injectHeaderCloseButton(m));
  };

  scanOverlay();

  if (typeof MutationObserver === 'function' && document.body) {
    let scanScheduled = false;
    const scheduleScan = () => {
      if (scanScheduled) return;
      scanScheduled = true;
      const run = () => {
        scanScheduled = false;
        if (document.body?.classList.contains('modal-overlay-active')) {
          scanOverlay();
        }
      };
      if (typeof requestAnimationFrame === 'function') {
        requestAnimationFrame(run);
      } else {
        setTimeout(run, 16);
      }
    };

    const bodyObserver = new MutationObserver(() => {
      if (document.body.classList.contains('modal-overlay-active')) {
        scheduleScan();
      }
    });
    bodyObserver.observe(document.body, {
      attributes: true,
      attributeFilter: ['class'],
      childList: true,
    });

    const overlayRoot = document.getElementById('modal_overlay');
    if (overlayRoot) {
      const overlayObserver = new MutationObserver(() => {
        if (document.body.classList.contains('modal-overlay-active')) {
          scheduleScan();
        }
      });
      overlayObserver.observe(overlayRoot, {
        childList: true,
      });
    }
  }

  document.addEventListener('keydown', (ev: KeyboardEvent) => {
    if (ev.defaultPrevented) return;
    if (
      ev.key === 'Escape' &&
      document.body?.classList.contains('modal-overlay-active')
    ) {
      const topOverlay = document.querySelector(
        '#tachyon-cmdk-overlay, .tachyon-theme-modal-overlay, .tachyon-nested-fuzzer-overlay',
      );
      if (topOverlay) return;
      ev.preventDefault();
      hideActiveModal();
    }
  });
}

const activeShellState: {
  activeNavKey: string;
  initialized?: boolean;
  restoringTab?: boolean;
  activatingProgrammatically?: boolean;
  navActivationSeq?: number;
  lastChildByParent?: Record<string, string>;
  mountedMapEl?: HTMLElement | null;
  options?: MountAppShellOptions;
  renderFn?: () => void;
} = {
  activeNavKey: 'dashboard',
  initialized: false,
  restoringTab: false,
  activatingProgrammatically: false,
  navActivationSeq: 0,
  lastChildByParent: {},
  mountedMapEl: null,
};

export function setShellRestoringTab(restoring: boolean): void {
  activeShellState.restoringTab = Boolean(restoring);
}

export function setActiveShellNavKey(key: string): void {
  if (!key) return;
  activeShellState.navActivationSeq =
    (activeShellState.navActivationSeq || 0) + 1;
  activeShellState.activeNavKey = key;
  const item = NAV_ITEMS.find((i) => i.key === key);
  if (item?.parentMenu) {
    if (!activeShellState.lastChildByParent) {
      activeShellState.lastChildByParent = {};
    }
    activeShellState.lastChildByParent[item.parentMenu] = item.key;
  }
  saveActiveNavKey(key);
  if (typeof activeShellState.renderFn === 'function') {
    activeShellState.renderFn();
  }
}

export function refreshTachyonAppShell(): void {
  if (typeof activeShellState.renderFn === 'function') {
    activeShellState.renderFn();
  }
}

function switchSettingsInternalSubTab(
  settingsSec: HTMLElement | null,
  subTabKey: string,
  skipNativeClick = false,
): void {
  if (!settingsSec || !subTabKey) return;
  const targetLi = settingsSec.querySelector<HTMLElement>(
    `.cbi-tabmenu > li[data-tab="${subTabKey}"]`,
  );
  const targetLink = targetLi?.querySelector<HTMLAnchorElement>('a');
  if (!skipNativeClick && targetLi && targetLink) {
    // Ensure cbi-tab-disabled is present before click so LuCI ui.tabs.switchTab processes it
    targetLi.classList.add('cbi-tab-disabled');
    targetLink.click();
  }

  settingsSec
    .querySelectorAll<HTMLElement>('.cbi-tabmenu > li[data-tab]')
    .forEach((li) => {
      const isMatch = li.getAttribute('data-tab') === subTabKey;
      li.classList.toggle('cbi-tab', isMatch);
      li.classList.toggle('cbi-tab-disabled', !isMatch);
    });

  settingsSec
    .querySelectorAll<HTMLElement>(
      '.cbi-section-node > [data-tab], .cbi-tabcontainer > [data-tab]',
    )
    .forEach((pane) => {
      const isMatch = pane.getAttribute('data-tab') === subTabKey;
      pane.classList.toggle('cbi-tab', isMatch);
      pane.classList.toggle('cbi-tab-disabled', !isMatch);
      pane.setAttribute('data-tab-active', isMatch ? 'true' : 'false');
      pane.style.display = isMatch ? '' : 'none';
      if (isMatch) {
        pane.style.height = 'auto';
        pane.style.opacity = '1';
        pane.style.overflow = 'visible';
      } else {
        pane.style.height = '';
        pane.style.opacity = '';
        pane.style.overflow = '';
      }
    });
}

function formatSidebarEngineLabel(): string {
  return tr('Ядро: Tachyon Core', 'Engine: Tachyon Core');
}

export function mountTachyonAppShell(options: MountAppShellOptions = {}): void {
  if (typeof document === 'undefined') return;
  installLuciNotificationInterceptor();
  installModalHeaderCloseEnhancements();
  installPanelAuth401Interceptor();
  activeShellState.options = options;

  let panelAuthEnabled = false;
  if (typeof window !== 'undefined') {
    void fetchPanelAuthStatus().then((st) => {
      if (st.supported && st.auth_enabled !== panelAuthEnabled) {
        panelAuthEnabled = st.auth_enabled;
        activeShellState.renderFn?.();
      }
    });
    if (typeof window.addEventListener === 'function') {
      const g = window as any;
      if (!g.__tachyonAuthListenerBound) {
        g.__tachyonAuthListenerBound = true;
        window.addEventListener(PANEL_AUTH_CHANGED_EVENT, (ev: any) => {
          if (typeof ev?.detail?.auth_enabled === 'boolean') {
            panelAuthEnabled = ev.detail.auth_enabled;
            activeShellState.renderFn?.();
          }
        });
      }
      if (!g.__tachyonBgAnimListenerBound) {
        g.__tachyonBgAnimListenerBound = true;
        window.addEventListener(BG_ANIMATION_CHANGED_EVENT, () => {
          activeShellState.renderFn?.();
        });
      }
    }
  }

  const mapEl =
    options.mapEl ||
    document.querySelector<HTMLElement>('#cbi-tachyon') ||
    document.querySelector<HTMLElement>('.cbi-map');
  if (!mapEl) return;

  let uiMode = getUiMode();
  let sidebarPos = getSidebarPos();
  let layoutWidth = getLayoutWidth();
  let sidebarCollapsed = getSidebarCollapsed();
  let topbarCollapsed = getTopbarCollapsed();
  let topbarServiceActionInFlight: 'start' | 'stop' | 'restart' | null = null;
  const expandedMenus = getExpandedMenus();
  if (!activeShellState.lastChildByParent) {
    activeShellState.lastChildByParent = {};
  }
  let shellLayoutRef: HTMLElement | null = null;

  // Reuse the baseline of the current form instance: a shell remount on the
  // same map must not make pending edits look saved. A new map instance gets
  // its own baseline; an applied save resets it explicitly below.
  captureFormBaseline();

  const refreshHistoryBadges = (): void => {
    const count = countUnsavedChanges();
    const targets: Array<{ querySelectorAll: (sel: string) => any }> = [];
    if (
      shellLayoutRef &&
      typeof shellLayoutRef.querySelectorAll === 'function'
    ) {
      targets.push(shellLayoutRef);
    }
    if (mapEl && typeof mapEl.querySelectorAll === 'function') {
      targets.push(mapEl);
    }
    if (
      typeof document !== 'undefined' &&
      typeof document.querySelectorAll === 'function'
    ) {
      targets.push(document);
    }
    const updated = new Set<unknown>();
    for (const root of targets) {
      const nodes = root.querySelectorAll('.tachyon-history-btn__badge');
      if (nodes && typeof nodes.forEach === 'function') {
        nodes.forEach((badge: HTMLElement) => {
          if (updated.has(badge)) return;
          updated.add(badge);
          badge.textContent = count > 0 ? String(count) : '';
          badge.classList?.toggle('is-hidden', count === 0);
        });
      }
    }
  };

  const createHistoryButton = (
    extraClass = '',
    iconOnly = false,
  ): HTMLElement => {
    const unsavedCount = countUnsavedChanges();
    const badge = E(
      'span',
      {
        class: `tachyon-history-btn__badge${unsavedCount > 0 ? '' : ' is-hidden'}`,
      },
      unsavedCount > 0 ? String(unsavedCount) : '',
    );
    const titleText = tr(
      'История изменений и быстрый откат',
      'Change history and quick rollback',
    );
    return E(
      'button',
      {
        type: 'button',
        class: [
          'tachyon-topbar__icon-btn',
          'tachyon-history-btn',
          iconOnly ? 'tachyon-history-btn--icon' : '',
          extraClass,
        ]
          .filter(Boolean)
          .join(' '),
        title: titleText,
        'aria-label': titleText,
        click: (ev: MouseEvent) => {
          ev.preventDefault();
          openConfigHistoryModal({
            onReloadMap: options.onReloadMap,
            onChangesUpdated: refreshHistoryBadges,
          });
        },
      } as any,
      [
        svgEl(
          'svg',
          {
            viewBox: '0 0 24 24',
            width: '14',
            height: '14',
            fill: 'none',
            stroke: 'currentColor',
            'stroke-width': '2',
            'stroke-linecap': 'round',
            'stroke-linejoin': 'round',
            'aria-hidden': 'true',
          },
          [
            svgEl('path', { d: 'M3 12a9 9 0 1 0 3-6.7L3 8' }),
            svgEl('path', { d: 'M3 3v5h5' }),
            svgEl('path', { d: 'M12 7v5l3 2' }),
          ],
        ),
        ...(iconOnly ? [] : [E('span', {}, tr('Изменения', 'Changes'))]),
        badge,
      ],
    );
  };

  const createSaveApplyButton = (extraClass = ''): HTMLElement =>
    E(
      'button',
      {
        type: 'button',
        class: [
          'tachyon-topbar__wizard-btn',
          'tachyon-pane-quickbar__save-btn',
          extraClass,
        ]
          .filter(Boolean)
          .join(' '),
        click: async (ev: MouseEvent) => {
          ev.preventDefault();
          const btn = ev.currentTarget as HTMLButtonElement | null;
          if (btn) btn.disabled = true;
          try {
            const g = globalThis as any;
            const mapInst = g.__tachyonMapInstance;
            if (mapInst && typeof mapInst.save === 'function') {
              await mapInst.save(null, false);
            } else if (g.L?.uci?.save) {
              await g.L.uci.save();
            }
            const applyRes = await fetch(
              '/api/ui/sections/apply',
              {
                method: 'POST',
              },
            );
            const rawApplyText = await applyRes.text().catch(() => '');
            let applyPayload: {
              ok?: boolean;
              reload_ok?: boolean;
              reload_error?: string;
              error?: string;
            } | null = null;
            if (rawApplyText) {
              try {
                applyPayload = JSON.parse(rawApplyText);
              } catch {
                applyPayload = null;
              }
            }
            if (
              !applyRes.ok ||
              applyPayload?.ok === false ||
              applyPayload?.reload_ok === false
            ) {
              if (
                g.L?.uci?.unload &&
                g.L?.uci?.load &&
                mapInst &&
                typeof mapInst.load === 'function'
              ) {
                try {
                  g.L.uci.unload('tachyon');
                  await g.L.uci.load('tachyon');
                  await mapInst.load();
                  if (typeof mapInst.renderContents === 'function') {
                    await mapInst.renderContents();
                  }
                } catch (reloadErr) {
                  console.warn(
                    'Failed to reload form after apply error:',
                    reloadErr,
                  );
                }
              }
              throw new Error(
                applyPayload?.error ||
                  applyPayload?.reload_error ||
                  rawApplyText.trim() ||
                  `HTTP ${applyRes.status}`,
              );
            }
            if (g.L?.ui?.changes) {
              g.L.ui.changes.changes = {};
              if (typeof g.L.ui.changes.setIndicator === 'function') {
                g.L.ui.changes.setIndicator(0);
              }
            }
            captureFormBaseline(true);
            refreshHistoryBadges();
            if (typeof TachyonShellMethods?.getUiState === 'function') {
              TachyonShellMethods.getUiState()
                .then((res) => {
                  if (res?.success && res.data) {
                    applyUiStateToStore(res.data);
                  }
                })
                .catch(() => null);
            }
            showToast(
              tr(
                'Настройки сохранены и применены',
                'Settings saved and applied',
              ),
              'success',
            );
          } catch (err: any) {
            showToast(
              err?.message ||
                tr('Ошибка сохранения настроек', 'Failed to save settings'),
              'error',
            );
          } finally {
            if (btn) btn.disabled = false;
          }
        },
      } as any,
      [
        svgEl(
          'svg',
          {
            viewBox: '0 0 24 24',
            width: '14',
            height: '14',
            fill: 'none',
            stroke: 'currentColor',
            'stroke-width': '2.2',
            'stroke-linecap': 'round',
            'stroke-linejoin': 'round',
          },
          [svgEl('polyline', { points: '20 6 9 17 4 12' })],
        ),
        E('span', {}, tr('Сохранить и применить', 'Save & Apply')),
      ],
    );

  const runTopbarServiceAction = async (
    action: 'start' | 'stop' | 'restart',
  ) => {
    if (topbarServiceActionInFlight) return;
    topbarServiceActionInFlight = action;
    const currentActions = store.get().diagnosticsActions;
    store.set({
      diagnosticsActions: {
        ...currentActions,
        [action]: { loading: true },
      },
    });
    renderSidebarAndTopbar();

    try {
      const startRes = await TachyonShellMethods.serviceActionStart(action);
      if (!startRes.success) {
        throw new Error(
          startRes.error || tr('Ошибка выполнения команды', 'Command failed'),
        );
      }
      const jobId = startRes.data.job_id;
      const waitRes = await TachyonShellMethods.waitServiceActionJob(jobId);
      if (!waitRes.success) {
        throw new Error(
          waitRes.error || tr('Ошибка выполнения команды', 'Command failed'),
        );
      }
      if (!waitRes.data.success) {
        throw new Error(
          waitRes.data.message ||
            tr('Ошибка выполнения команды', 'Command failed'),
        );
      }
      void TachyonShellMethods.uiActionAck('service', jobId);
      await fetchServicesInfo().catch(() => {});
      showToast(
        action === 'start'
          ? tr('Tachyon запущен', 'Tachyon started')
          : action === 'stop'
            ? tr('Tachyon остановлен', 'Tachyon stopped')
            : tr('Tachyon перезапущен', 'Tachyon restarted'),
        'success',
      );
    } catch (err: any) {
      await fetchServicesInfo().catch(() => {});
      showToast(
        err?.message ||
          tr(
            'Не удалось выполнить действие со службой',
            'Service action failed',
          ),
        'error',
      );
    } finally {
      topbarServiceActionInFlight = null;
      const latestActions = store.get().diagnosticsActions;
      store.set({
        diagnosticsActions: {
          ...latestActions,
          [action]: { loading: false },
        },
      });
      renderSidebarAndTopbar();
    }
  };

  const buildTopbarServiceControlsChildren = (): HTMLElement[] => {
    const state = store.get();
    const srv = state.servicesInfoWidget;
    const diagActions = state.diagnosticsActions;
    const running = Boolean(
      srv?.data?.tachyonRunning || srv?.data?.tachyonCore,
    );
    const statusStr = String(srv?.data?.tachyonStatus || '');
    const activeAction: 'start' | 'stop' | 'restart' | null =
      topbarServiceActionInFlight ||
      (diagActions?.start?.loading || statusStr === 'starting'
        ? 'start'
        : diagActions?.stop?.loading || statusStr === 'stopping'
          ? 'stop'
          : diagActions?.restart?.loading || statusStr === 'reloading'
            ? 'restart'
            : null);

    if (activeAction) {
      const busyLabel =
        activeAction === 'start'
          ? tr('Запуск...', 'Starting...')
          : activeAction === 'stop'
            ? tr('Остановка...', 'Stopping...')
            : tr('Перезапуск...', 'Restarting...');
      return [
        E(
          'button',
          {
            type: 'button',
            class:
              'tachyon-topbar__service-btn tachyon-topbar__service-btn--busy',
            disabled: true,
          } as any,
          [
            E('span', {
              class:
                'tachyon-sidebar__status-dot tachyon-sidebar__status-dot--warn',
            }),
            E('span', {}, busyLabel),
          ],
        ),
      ];
    }

    if (running) {
      return [
        E(
          'button',
          {
            type: 'button',
            class:
              'tachyon-topbar__service-btn tachyon-topbar__service-btn--stop',
            title: tr('Остановить службу Tachyon', 'Stop Tachyon service'),
            click: (ev: MouseEvent) => {
              ev.preventDefault();
              void runTopbarServiceAction('stop');
            },
          } as any,
          [
            svgEl(
              'svg',
              {
                viewBox: '0 0 24 24',
                width: '12',
                height: '12',
                fill: 'currentColor',
                stroke: 'none',
              },
              [
                svgEl('rect', {
                  x: '5',
                  y: '5',
                  width: '14',
                  height: '14',
                  rx: '2',
                }),
              ],
            ),
            E('span', {}, tr('Остановить', 'Stop')),
          ],
        ),
        E(
          'button',
          {
            type: 'button',
            class:
              'tachyon-topbar__service-btn tachyon-topbar__service-btn--restart',
            'aria-label': tr(
              'Перезапустить службу Tachyon',
              'Restart Tachyon service',
            ),
            title: tr(
              'Перезапустить службу Tachyon',
              'Restart Tachyon service',
            ),
            click: (ev: MouseEvent) => {
              ev.preventDefault();
              void runTopbarServiceAction('restart');
            },
          } as any,
          [
            svgEl(
              'svg',
              {
                viewBox: '0 0 24 24',
                width: '13',
                height: '13',
                fill: 'none',
                stroke: 'currentColor',
                'stroke-width': '2.2',
                'stroke-linecap': 'round',
                'stroke-linejoin': 'round',
              },
              [
                svgEl('path', {
                  d: 'M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8',
                }),
                svgEl('path', { d: 'M3 3v5h5' }),
              ],
            ),
            E('span', {}, tr('Перезапуск', 'Restart')),
          ],
        ),
      ];
    }

    return [
      E(
        'button',
        {
          type: 'button',
          class:
            'tachyon-topbar__service-btn tachyon-topbar__service-btn--start',
          title: tr('Запустить службу Tachyon', 'Start Tachyon service'),
          click: (ev: MouseEvent) => {
            ev.preventDefault();
            void runTopbarServiceAction('start');
          },
        } as any,
        [
          svgEl(
            'svg',
            {
              viewBox: '0 0 24 24',
              width: '12',
              height: '12',
              fill: 'currentColor',
              stroke: 'none',
            },
            [svgEl('polygon', { points: '6 4 20 12 6 20 6 4' })],
          ),
          E('span', {}, tr('Запустить', 'Start')),
        ],
      ),
    ];
  };

  const buildTopbarServiceControls = (): HTMLElement =>
    E(
      'div',
      { class: 'tachyon-topbar__service-controls' },
      buildTopbarServiceControlsChildren(),
    );

  setUiMode(uiMode);
  mapEl.classList.add('tachyon-app-shell');

  // Check if shell wrapper already exists inside mapEl
  let shellLayout = mapEl.querySelector<HTMLElement>(
    ':scope > .tachyon-shell-layout',
  );
  let sidebarEl: HTMLElement;
  let topbarEl: HTMLElement;
  let updateBannerEl: HTMLElement;
  let workspaceBodyEl: HTMLElement;

  if (!shellLayout) {
    sidebarEl = E('aside', { class: 'tachyon-sidebar' }, []);
    topbarEl = E('div', { class: 'tachyon-topbar', role: 'region' }, []);
    updateBannerEl = E(
      'div',
      {
        class: 'tachyon-update-banner is-hidden',
        role: 'status',
        'aria-live': 'polite',
      } as any,
      [],
    );
    workspaceBodyEl = E('div', { class: 'tachyon-workspace-body' }, []);

    const mainColumn = E(
      'div',
      { class: 'tachyon-main-workspace tachyon-shell-main' },
      [topbarEl, updateBannerEl, workspaceBodyEl],
    );

    shellLayout = E(
      'div',
      { id: 'tachyon-app-shell', class: 'tachyon-shell-layout' },
      [sidebarEl, mainColumn],
    );

    // Move all existing children of mapEl into workspaceBodyEl so .cbi-tabmenu
    // and .cbi-map-tabbed / .cbi-section[data-tab] share the same parent
    const existingChildren = Array.from(
      mapEl.childNodes || mapEl.children || [],
    );
    for (const child of existingChildren) {
      workspaceBodyEl.appendChild(child);
    }

    mapEl.appendChild(shellLayout);
  } else {
    sidebarEl = shellLayout.querySelector<HTMLElement>('.tachyon-sidebar')!;
    topbarEl = shellLayout.querySelector<HTMLElement>('.tachyon-topbar')!;
    workspaceBodyEl = shellLayout.querySelector<HTMLElement>(
      '.tachyon-workspace-body',
    )!;
    const existingBanner = shellLayout.querySelector<HTMLElement>(
      '.tachyon-update-banner',
    );
    if (existingBanner) {
      updateBannerEl = existingBanner;
    } else {
      updateBannerEl = E(
        'div',
        {
          class: 'tachyon-update-banner is-hidden',
          role: 'status',
          'aria-live': 'polite',
        } as any,
        [],
      );
      workspaceBodyEl.parentElement?.insertBefore(
        updateBannerEl,
        workspaceBodyEl,
      );
    }

    const strayChildren = Array.from(
      mapEl.childNodes || mapEl.children || [],
    ).filter((n) => n !== shellLayout);
    for (const stray of strayChildren) {
      workspaceBodyEl.appendChild(stray);
    }
  }
  shellLayoutRef = shellLayout;

  if (
    !mapEl.getAttribute?.('data-tachyon-history-watch') &&
    typeof mapEl.addEventListener === 'function'
  ) {
    mapEl.setAttribute?.('data-tachyon-history-watch', 'true');
    let userInteracted = false;
    let badgeDebounceTimer: ReturnType<typeof setTimeout> | null = null;
    const scheduleBadgeRefresh = () => {
      if (badgeDebounceTimer !== null) {
        clearTimeout(badgeDebounceTimer);
      }
      badgeDebounceTimer = setTimeout(() => {
        badgeDebounceTimer = null;
        refreshHistoryBadges();
      }, 180);
    };
    const handleFormInteraction = () => {
      userInteracted = true;
      scheduleBadgeRefresh();
    };
    mapEl.addEventListener('input', handleFormInteraction);
    mapEl.addEventListener('change', handleFormInteraction);
    setTimeout(() => {
      if (!userInteracted) {
        captureFormBaseline(false);
        refreshHistoryBadges();
      }
    }, 250);
  }

  const syncLuciThemeAccent = () => {
    if (typeof document === 'undefined' || typeof window === 'undefined') {
      return;
    }
    try {
      const root = document.documentElement;
      const rootStyle = window.getComputedStyle(root);
      const varCandidates = [
        '--primary-color-high',
        '--primary',
        '--main-color',
        '--bs-primary',
        '--color-primary',
      ];
      for (const prop of varCandidates) {
        const val = (rootStyle.getPropertyValue(prop) || '').trim();
        if (val) {
          root.style.setProperty('--tachyon-theme-accent', val);
          return;
        }
      }
      const probe = document.createElement('button');
      probe.className = 'btn cbi-button cbi-button-apply';
      probe.style.cssText =
        'position:fixed;left:-9999px;top:-9999px;visibility:hidden;pointer-events:none;';
      document.body.appendChild(probe);
      const probeStyle = window.getComputedStyle(probe);
      const bg = (probeStyle.backgroundColor || '').trim();
      probe.remove();
      if (
        bg &&
        bg !== 'transparent' &&
        bg !== 'rgba(0, 0, 0, 0)' &&
        bg !== 'rgb(255, 255, 255)' &&
        bg !== 'rgb(0, 0, 0)'
      ) {
        root.style.setProperty('--tachyon-theme-accent', bg);
      }
    } catch {
      // ignore
    }
  };

  const syncShellAttributes = () => {
    syncLuciThemeAccent();
    const collapsedStr =
      sidebarPos === 'left' && sidebarCollapsed ? 'true' : 'false';
    const isTopbarCollapsed = sidebarPos === 'left' && topbarCollapsed;
    const topbarCollapsedStr = isTopbarCollapsed ? 'true' : 'false';
    mapEl.setAttribute('data-ui-mode', uiMode);
    mapEl.setAttribute('data-sidebar-pos', sidebarPos);
    mapEl.setAttribute('data-tachyon-width', layoutWidth);
    mapEl.setAttribute('data-sidebar-collapsed', collapsedStr);
    mapEl.setAttribute('data-topbar-collapsed', topbarCollapsedStr);
    shellLayout!.setAttribute('data-ui-mode', uiMode);
    shellLayout!.setAttribute('data-sidebar-pos', sidebarPos);
    shellLayout!.setAttribute('data-tachyon-width', layoutWidth);
    shellLayout!.setAttribute('data-sidebar-collapsed', collapsedStr);
    shellLayout!.setAttribute('data-topbar-collapsed', topbarCollapsedStr);
    if (typeof document !== 'undefined') {
      document.documentElement?.setAttribute?.(
        'data-tachyon-width',
        layoutWidth,
      );
      document.body?.setAttribute?.('data-tachyon-width', layoutWidth);
    }
    topbarEl.setAttribute('data-collapsed', topbarCollapsedStr);
    topbarEl.classList.toggle('is-collapsed', isTopbarCollapsed);
    setUiMode(uiMode);
  };

  syncShellAttributes();

  // Detect active LuCI tab from DOM
  const detectCurrentNavKey = (hintTabName?: string): string => {
    const activeSection = workspaceBodyEl.querySelector<HTMLElement>(
      '.cbi-map-tabbed > .cbi-section[data-tab-active="true"], ' +
        ':scope > .cbi-section[data-tab-active="true"], ' +
        '.cbi-map-tabbed > .cbi-section.cbi-tab:not(.cbi-tab-disabled), ' +
        ':scope > .cbi-section.cbi-tab:not(.cbi-tab-disabled)',
    );
    const activeTabLi = mapEl.querySelector<HTMLElement>(
      ':scope > .cbi-tabmenu > li.cbi-tab:not(.cbi-tab-disabled), ' +
        '.tachyon-workspace-body > .cbi-tabmenu > li.cbi-tab:not(.cbi-tab-disabled)',
    );
    const rawTab =
      hintTabName ||
      activeSection?.getAttribute('data-tab') ||
      activeSection?.id ||
      activeTabLi?.getAttribute('data-tab') ||
      '';
    const cleanTab = rawTab.replace(/^cbi-tachyon-/, '');
    if (cleanTab === 'section') {
      const sub = options.getActiveSectionSubTab?.() || 'sections';
      return `section:${sub}`;
    }
    if (cleanTab === 'settings') {
      const settingsSec = mapEl.querySelector<HTMLElement>(
        '#cbi-tachyon-settings',
      );
      const activeSubLi = settingsSec?.querySelector<HTMLElement>(
        '.cbi-tabmenu > li.cbi-tab:not(.cbi-tab-disabled)',
      );
      const activeSubPane = settingsSec?.querySelector<HTMLElement>(
        '.cbi-section-node > [data-tab-active="true"], .cbi-tabcontainer > [data-tab-active="true"]',
      );
      const subKey =
        activeSubLi?.getAttribute('data-tab') ||
        activeSubPane?.getAttribute('data-tab') ||
        'dns';
      const matched = NAV_ITEMS.find(
        (i) => i.luciTab === 'settings' && i.settingsSubTab === subKey,
      );
      return matched ? matched.key : 'settings:dns';
    }
    const found = NAV_ITEMS.find((i) => i.luciTab === cleanTab);
    if (found) {
      return found.key;
    }
    return activeShellState.activeNavKey || 'dashboard';
  };

  const resolveDefaultNavKey = (key?: string): string => {
    if (!key || key === 'dashboard') return 'dashboard';
    if (key === 'section' || key === 'sections') {
      const sub = options.getActiveSectionSubTab?.() || 'sections';
      return `section:${sub}`;
    }
    if (key.startsWith('settings:')) return key;
    if (key === 'settings') return 'settings:dns';
    const found = NAV_ITEMS.find(
      (i) => i.key === key || i.luciTab === key || i.uciTabId === key,
    );
    return found ? found.key : 'dashboard';
  };

  const wasSameMapEl = activeShellState.mountedMapEl === mapEl;
  if (!wasSameMapEl) {
    activeShellState.lastChildByParent = {};
  }
  const lastChildByParent = activeShellState.lastChildByParent!;
  activeShellState.mountedMapEl = mapEl;
  const savedNavKey = getSavedActiveNavKey();
  const hadSavedMenus = hasSavedExpandedMenus();
  const hasExplicitHash =
    typeof window !== 'undefined' &&
    Boolean(window.location?.hash && window.location.hash !== '#');
  if (hasExplicitHash) {
    activeShellState.activeNavKey = detectCurrentNavKey();
    saveActiveNavKey(activeShellState.activeNavKey);
    activeShellState.initialized = true;
  } else if (wasSameMapEl && activeShellState.activeNavKey) {
    const resolvedCurrent = resolveDefaultNavKey(
      savedNavKey || activeShellState.activeNavKey,
    );
    activeShellState.activeNavKey = resolvedCurrent;
    activeShellState.initialized = true;
  } else if (savedNavKey) {
    const targetNavKey = resolveDefaultNavKey(savedNavKey);
    activeShellState.activeNavKey = targetNavKey;
    activeShellState.initialized = true;
  } else if (options.defaultNavKey) {
    const targetNavKey = resolveDefaultNavKey(options.defaultNavKey);
    activeShellState.activeNavKey = targetNavKey;
    activeShellState.initialized = true;
  } else if (!activeShellState.initialized || !activeShellState.activeNavKey) {
    const targetNavKey = resolveDefaultNavKey(options.defaultNavKey);
    activeShellState.activeNavKey = targetNavKey;
    activeShellState.initialized = true;
  }
  if (!hadSavedMenus) {
    const initialItem = NAV_ITEMS.find(
      (i) => i.key === activeShellState.activeNavKey,
    );
    if (initialItem?.parentMenu) {
      expandedMenus.add(initialItem.parentMenu);
    } else {
      expandedMenus.add('routing');
    }
    saveExpandedMenus(expandedMenus);
  }

  const syncTopLevelTabsDom = (targetLuciTab: string) => {
    const topTabItems = workspaceBodyEl.querySelectorAll<HTMLElement>(
      ':scope > .cbi-tabmenu > li[data-tab], .cbi-map-tabbed > .cbi-tabmenu > li[data-tab]',
    );
    topTabItems.forEach((li) => {
      const rawTab = li.getAttribute('data-tab') || '';
      const isTarget =
        rawTab === targetLuciTab || rawTab === `cbi-tachyon-${targetLuciTab}`;
      li.classList.toggle('cbi-tab', isTarget);
      li.classList.toggle('cbi-tab-disabled', !isTarget);
    });

    const allSections = workspaceBodyEl.querySelectorAll<HTMLElement>(
      '.cbi-map-tabbed > .cbi-section[id^="cbi-tachyon-"], :scope > .cbi-section[id^="cbi-tachyon-"]',
    );
    allSections.forEach((sec) => {
      const isTarget = sec.id === `cbi-tachyon-${targetLuciTab}`;
      sec.classList.toggle('cbi-tab', isTarget);
      sec.classList.toggle('cbi-tab-disabled', !isTarget);
      sec.setAttribute('data-tab-active', isTarget ? 'true' : 'false');
      if (isTarget) {
        sec.style.removeProperty('display');
      } else {
        sec.style.setProperty('display', 'none', 'important');
      }
    });
  };

  const activateNavItem = (item: NavItemDef) => {
    const mySeq = (activeShellState.navActivationSeq || 0) + 1;
    activeShellState.navActivationSeq = mySeq;
    activeShellState.activeNavKey = item.key;
    saveActiveNavKey(item.key);
    if (item.parentMenu) {
      lastChildByParent[item.parentMenu] = item.key;
    }
    sidebarEl.classList.remove('is-mobile-open');
    mapEl.setAttribute('data-mobile-menu-open', 'false');
    if (sidebarPos === 'top') {
      expandedMenus.clear();
      saveExpandedMenus(expandedMenus);
    } else if (item.parentMenu) {
      expandedMenus.add(item.parentMenu);
      saveExpandedMenus(expandedMenus);
    }

    // Apply sub-tab state BEFORE clicking the native LuCI top-level tab link:
    // LuCI ui.tabs.switchTab dispatches `cbi-tab-active` synchronously inside
    // tabLink.click(), so any listener inspecting DOM/sub-tab state must already
    // see the newly selected sub-tab rather than the previous one.
    if (item.luciTab === 'section' && item.subTab) {
      options.onSelectSectionSubTab?.(item.subTab);
    }

    if (item.luciTab === 'settings' && item.settingsSubTab) {
      const settingsSec = mapEl.querySelector<HTMLElement>(
        '#cbi-tachyon-settings',
      );
      switchSettingsInternalSubTab(settingsSec, item.settingsSubTab, true);
    }

    const tabLi = workspaceBodyEl.querySelector<HTMLElement>(
      `:scope > .cbi-tabmenu > li[data-tab="cbi-tachyon-${item.luciTab}"], ` +
        `:scope > .cbi-tabmenu > li[data-tab="${item.luciTab}"], ` +
        `.cbi-map-tabbed > .cbi-tabmenu > li[data-tab="cbi-tachyon-${item.luciTab}"], ` +
        `.cbi-map-tabbed > .cbi-tabmenu > li[data-tab="${item.luciTab}"]`,
    );
    const tabLink = tabLi?.querySelector<HTMLAnchorElement>('a');
    if (tabLi && tabLink) {
      // Guard against synchronous cbi-tab-active re-entrancy clobbering activeNavKey
      const prevActivating = Boolean(
        activeShellState.activatingProgrammatically,
      );
      activeShellState.activatingProgrammatically = true;
      try {
        // LuCI ui.tabs.switchTab returns early if li does not have .cbi-tab-disabled
        tabLi.classList.add('cbi-tab-disabled');
        tabLink.click();
      } finally {
        activeShellState.activatingProgrammatically = prevActivating;
      }
    }

    syncTopLevelTabsDom(item.luciTab);

    // Notify Store tabService so controllers (dashboard, monitoring, etc.) mount/unmount
    const currentTabService = store.get().tabService;
    if (currentTabService && currentTabService.current !== item.luciTab) {
      store.set({
        tabService: {
          ...currentTabService,
          current: item.luciTab as any,
        },
      });
    }

    if (item.luciTab === 'settings' && item.settingsSubTab) {
      const subTab = item.settingsSubTab;
      const settingsSec = mapEl.querySelector<HTMLElement>(
        '#cbi-tachyon-settings',
      );
      switchSettingsInternalSubTab(settingsSec, subTab, true);
      if (
        typeof window !== 'undefined' &&
        typeof window.setTimeout === 'function'
      ) {
        window.setTimeout(() => {
          if (
            activeShellState.navActivationSeq !== mySeq ||
            activeShellState.activeNavKey !== item.key
          ) {
            return;
          }
          const sec = mapEl.querySelector<HTMLElement>('#cbi-tachyon-settings');
          switchSettingsInternalSubTab(sec, subTab, true);
        }, 0);
      }
    }

    renderSidebarAndTopbar();
  };

  // Ensure initial active tab visibility is clean (hides any inactive tabs that LuCI left height:0)
  const initialActiveItem =
    NAV_ITEMS.find((i) => i.key === activeShellState.activeNavKey) ||
    NAV_ITEMS[0];
  syncTopLevelTabsDom(initialActiveItem.luciTab);

  // Also listen for LuCI's asynchronous ui.tabs initialization or internal sub-tab clicks
  if (!workspaceBodyEl.dataset.shellTabListenerAttached) {
    workspaceBodyEl.dataset.shellTabListenerAttached = 'true';
    workspaceBodyEl.addEventListener(
      'cbi-tab-active',
      (ev: Event) => {
        if (
          activeShellState.restoringTab ||
          activeShellState.activatingProgrammatically
        ) {
          return;
        }
        const targetSec = ev.target as HTMLElement | null;
        if (
          targetSec &&
          targetSec.classList.contains('cbi-section') &&
          targetSec.id.startsWith('cbi-tachyon-')
        ) {
          const tabName = targetSec.id.replace(/^cbi-tachyon-/, '');
          syncTopLevelTabsDom(tabName);
          const currentDef = NAV_ITEMS.find(
            (i) => i.key === activeShellState.activeNavKey,
          );
          const nextNavKey =
            currentDef && currentDef.luciTab === tabName
              ? currentDef.key
              : detectCurrentNavKey(tabName);
          activeShellState.activeNavKey = nextNavKey;
          const nextDef = NAV_ITEMS.find((i) => i.key === nextNavKey);
          if (nextDef?.parentMenu) {
            lastChildByParent[nextDef.parentMenu] = nextDef.key;
          }
          saveActiveNavKey(activeShellState.activeNavKey);
          renderSidebarAndTopbar();
        } else if (
          targetSec &&
          targetSec.closest('#cbi-tachyon-settings') &&
          targetSec.hasAttribute('data-tab')
        ) {
          const subKey = targetSec.getAttribute('data-tab') || '';
          const settingsSec = mapEl.querySelector<HTMLElement>(
            '#cbi-tachyon-settings',
          );
          switchSettingsInternalSubTab(settingsSec, subKey, true);
          const matched = NAV_ITEMS.find(
            (i) => i.luciTab === 'settings' && i.settingsSubTab === subKey,
          );
          if (matched) {
            activeShellState.navActivationSeq =
              (activeShellState.navActivationSeq || 0) + 1;
            activeShellState.activeNavKey = matched.key;
            if (matched.parentMenu) {
              lastChildByParent[matched.parentMenu] = matched.key;
            }
            saveActiveNavKey(matched.key);
            renderSidebarAndTopbar();
          }
        }
      },
      true,
    );
  }

  const langSlot = E('div', { class: 'tachyon-topbar__lang-slot' }, []);

  let refreshUpdateNotifications: () => void = () => {};

  const initialDocumentTitle =
    typeof document !== 'undefined' && document.title
      ? document.title
      : 'Tachyon';
  let lastRenderedRouterName = '';

  const getActiveCustomRouterName = () => {
    const uciGet = getUciGetter();
    return resolveCustomRouterName(
      store.get().diagnosticsSystemInfo,
      uciGet ? uciGet('tachyon', 'settings', 'router_name') : undefined,
      uciGet ? uciGet('tachyon', 'telegram', 'router_name') : undefined,
    );
  };

  const renderSidebarAndTopbar = () => {
    uiMode = getUiMode();
    sidebarPos = getSidebarPos();
    layoutWidth = getLayoutWidth();
    sidebarCollapsed = getSidebarCollapsed();
    topbarCollapsed = getTopbarCollapsed();
    syncShellAttributes();

    const tabOrder = getLuciTabOrderFromUci(options.getTabOrder);
    const sortByTabOrder = (items: NavItemDef[]): NavItemDef[] => {
      if (!tabOrder.length) return items;
      return items.slice().sort((a, b) => {
        const ka = a.uciTabId || a.luciTab;
        const kb = b.uciTabId || b.luciTab;
        if (ka === kb) return 0;
        let ia = tabOrder.indexOf(ka);
        if (ia === -1) ia = tabOrder.indexOf(a.luciTab);
        let ib = tabOrder.indexOf(kb);
        if (ib === -1) ib = tabOrder.indexOf(b.luciTab);
        if (ia === -1 && ib === -1) return 0;
        if (ia === -1) return 1;
        if (ib === -1) return -1;
        return ia - ib;
      });
    };

    const visibleItems = NAV_ITEMS.filter((item) => {
      const sectionNode = mapEl.querySelector(`#cbi-tachyon-${item.luciTab}`);
      if (!sectionNode) return false;
      if (
        !isLuciTabVisibleInUci(
          item.uciTabId || item.luciTab,
          options.isTabVisible,
        )
      ) {
        return false;
      }
      return true;
    });

    if (!visibleItems.some((i) => i.key === activeShellState.activeNavKey)) {
      const fallback =
        visibleItems.find(
          (i) =>
            i.luciTab === activeShellState.activeNavKey.replace(/:.*$/, ''),
        ) || visibleItems[0];
      if (fallback) {
        activeShellState.activeNavKey = fallback.key;
      }
    }

    // Build Navigation with Collapsible Submenus + In-Page Subtabs
    const navElements: HTMLElement[] = [];

    const ensureClientsInPageSubTabs = () => {
      const clientTabs = [
        {
          key: 'profile',
          label: tr('Семейные профили', 'Family Profiles'),
        },
        {
          key: 'schedule',
          label: tr('Родительский контроль', 'Parental Control'),
        },
        {
          key: 'guest_mode',
          label: tr('Гостевой режим', 'Guest Mode'),
        },
        {
          key: 'server',
          label: tr('Серверы (Inbound)', 'Inbound Servers'),
        },
      ].filter((ct) => visibleItems.some((vi) => vi.key === ct.key));

      for (const ct of clientTabs) {
        const secEl = mapEl.querySelector<HTMLElement>(
          `#cbi-tachyon-${ct.key}`,
        );
        if (!secEl) continue;
        let subMenu = secEl.querySelector<HTMLElement>(
          '.tachyon-clients-subtabs',
        );
        if (!subMenu) {
          subMenu = E('ul', {
            class: 'cbi-tabmenu tachyon-clients-subtabs',
          });
          secEl.insertBefore(subMenu, secEl.firstChild);
        }
        if (clientTabs.length <= 1) {
          subMenu.style.display = 'none';
          continue;
        }
        subMenu.style.display = '';
        subMenu.replaceChildren(
          ...clientTabs.map((tab) => {
            const isTabActive = activeShellState.activeNavKey === tab.key;
            return E(
              'li',
              {
                class: isTabActive ? 'cbi-tab' : 'cbi-tab-disabled',
                'data-tab': tab.key,
              } as any,
              [
                E(
                  'a',
                  {
                    href: '#',
                    click: (ev: MouseEvent) => {
                      ev.preventDefault();
                      ev.stopPropagation();
                      const targetDef =
                        visibleItems.find((vi) => vi.key === tab.key) ||
                        NAV_ITEMS.find((ni) => ni.key === tab.key);
                      if (targetDef) activateNavItem(targetDef);
                    },
                  } as any,
                  tab.label,
                ),
              ],
            );
          }),
        );
      }
    };
    ensureClientsInPageSubTabs();

    // 1. Direct top-level items (Обзор / Dashboard)
    const directItems = sortByTabOrder(
      visibleItems.filter((i) => !i.parentMenu),
    );
    for (const item of directItems) {
      const isActive = item.key === activeShellState.activeNavKey;
      const label = tr(item.labelRu, item.labelEn);
      navElements.push(
        E(
          'button',
          {
            type: 'button',
            class: `tachyon-sidebar__nav-item ${isActive ? 'is-active' : ''}`,
            title: label,
            'data-nav-key': item.key,
            click: (ev: MouseEvent) => {
              ev.preventDefault();
              activateNavItem(item);
            },
          } as any,
          [
            renderNavIcon(item.iconPaths, 16),
            E('span', { class: 'tachyon-sidebar__nav-label' }, label),
          ],
        ),
      );
    }

    // 2. Parent Menus (flat top-level tabs in desktop Top mode, collapsible tree on mobile <= 860px or Left sidebar mode)
    const isMobileMenuOpen = sidebarEl.classList.contains('is-mobile-open');
    const isCompactViewport =
      typeof window !== 'undefined' &&
      typeof window.matchMedia === 'function' &&
      window.matchMedia('(max-width: 860px)').matches;
    const showNestedMenu =
      sidebarPos !== 'top' || isCompactViewport || isMobileMenuOpen;
    mapEl.setAttribute(
      'data-mobile-menu-open',
      isMobileMenuOpen ? 'true' : 'false',
    );

    for (const parent of PARENT_MENUS) {
      const children = sortByTabOrder(
        visibleItems.filter((i) => i.parentMenu === parent.id),
      );
      if (children.length === 0) continue;

      const activeChild = children.find(
        (c) => c.key === activeShellState.activeNavKey,
      );
      if (activeChild) {
        lastChildByParent[parent.id] = activeChild.key;
      }
      const hasActiveChild = Boolean(activeChild);
      const isMenuExpanded = !showNestedMenu
        ? false
        : expandedMenus.has(parent.id) || hasActiveChild;
      const parentLabel = tr(parent.labelRu, parent.labelEn);

      const parentBtnChildren: any[] = [
        renderNavIcon(parent.iconPaths, 16),
        E('span', { class: 'tachyon-sidebar__nav-label' }, parentLabel),
      ];
      if (parent.id === 'system') {
        parentBtnChildren.push(
          E(
            'span',
            {
              class: 'tachyon-sidebar__update-badge is-hidden',
              'data-update-target': 'system',
            } as any,
            '',
          ),
        );
      }

      if (showNestedMenu) {
        const chevronSvg = svgEl(
          'svg',
          {
            viewBox: '0 0 24 24',
            width: '14',
            height: '14',
            fill: 'none',
            stroke: 'currentColor',
            'stroke-width': '2',
            'stroke-linecap': 'round',
            'stroke-linejoin': 'round',
            class: `tachyon-sidebar__chevron ${isMenuExpanded ? 'is-open' : ''}`,
          },
          [svgEl('polyline', { points: '6 9 12 15 18 9' })],
        );
        parentBtnChildren.push(
          E(
            'span',
            { class: 'tachyon-sidebar__nav-count' },
            String(children.length),
          ),
          chevronSvg,
        );
      }

      const parentBtn = E(
        'button',
        {
          type: 'button',
          class: [
            'tachyon-sidebar__nav-item',
            'tachyon-sidebar__nav-parent',
            hasActiveChild ? 'has-active-child' : '',
            isMenuExpanded ? 'is-expanded' : '',
          ]
            .filter(Boolean)
            .join(' '),
          title: parentLabel,
          'data-parent-menu': parent.id,
          ...(showNestedMenu
            ? { 'aria-expanded': isMenuExpanded ? 'true' : 'false' }
            : {}),
          click: (ev: MouseEvent) => {
            ev.preventDefault();
            ev.stopPropagation();
            if (!showNestedMenu) {
              const rememberedKey = lastChildByParent[parent.id];
              const targetChild =
                (rememberedKey
                  ? children.find((c) => c.key === rememberedKey)
                  : null) || children[0];
              if (!hasActiveChild && targetChild) {
                activateNavItem(targetChild);
              }
              return;
            }
            if (sidebarPos !== 'top' && sidebarCollapsed) {
              sidebarCollapsed = false;
              setSidebarCollapsed(false);
              expandedMenus.add(parent.id);
              saveExpandedMenus(expandedMenus);
              if (!hasActiveChild && children[0]) {
                activateNavItem(children[0]);
              } else {
                renderSidebarAndTopbar();
              }
              return;
            }

            if (expandedMenus.has(parent.id)) {
              expandedMenus.delete(parent.id);
              saveExpandedMenus(expandedMenus);
              renderSidebarAndTopbar();
            } else {
              expandedMenus.add(parent.id);
              saveExpandedMenus(expandedMenus);
              if (!isMobileMenuOpen && !hasActiveChild && children[0]) {
                activateNavItem(children[0]);
              } else {
                renderSidebarAndTopbar();
              }
            }
          },
        } as any,
        parentBtnChildren,
      );

      if (!showNestedMenu) {
        navElements.push(parentBtn);
        continue;
      }

      const subMenuEl = E(
        'div',
        {
          class: `tachyon-sidebar__submenu ${isMenuExpanded ? 'is-open' : ''}`,
        },
        children.map((child) => {
          const isChildActive = child.key === activeShellState.activeNavKey;
          const childLabel = tr(child.labelRu, child.labelEn);
          return E(
            'button',
            {
              type: 'button',
              class: `tachyon-sidebar__subitem ${isChildActive ? 'is-active' : ''}`,
              title: childLabel,
              'data-nav-key': child.key,
              click: (ev: MouseEvent) => {
                ev.preventDefault();
                ev.stopPropagation();
                activateNavItem(child);
              },
            } as any,
            [
              E('span', { class: 'tachyon-sidebar__subitem-dot' }),
              E(
                'span',
                { class: 'tachyon-sidebar__subitem-label' },
                childLabel,
              ),
              ...(child.key === 'updates'
                ? [
                    E(
                      'span',
                      {
                        class: 'tachyon-sidebar__update-badge is-hidden',
                        'data-update-target': 'updates',
                      } as any,
                      '',
                    ),
                  ]
                : []),
            ],
          );
        }),
      );

      navElements.push(
        E(
          'div',
          {
            class: `tachyon-sidebar__menu-block ${isMenuExpanded ? 'is-open' : ''}`,
          },
          [parentBtn, subMenuEl],
        ),
      );
    }

    // Service live status
    const srvState = store.get().servicesInfoWidget;
    const isRunning = Boolean(
      srvState?.data?.tachyonRunning || srvState?.data?.tachyonCore,
    );
    const isReloading = srvState?.data?.tachyonStatus === 'reloading';
    const isLiteMode = Boolean(srvState?.data?.liteMode);
    const isTopLayout = sidebarPos === 'top';
    const statusText = isReloading
      ? tr('Перезапуск...', 'Reloading...')
      : isRunning
        ? isTopLayout
          ? tr('Работает', 'Running')
          : tr('Система работает', 'System running')
        : isTopLayout
          ? tr('Остановлена', 'Stopped')
          : tr('Остановлена', 'Service stopped');
    const statusDotClass = isReloading
      ? 'tachyon-sidebar__status-dot--warn'
      : isRunning
        ? 'tachyon-sidebar__status-dot--ok'
        : 'tachyon-sidebar__status-dot--err';

    const activeNavItemDef =
      visibleItems.find((i) => i.key === activeShellState.activeNavKey) ||
      visibleItems[0] ||
      NAV_ITEMS[0];
    const activeNavLabel = tr(
      activeNavItemDef.labelRu,
      activeNavItemDef.labelEn,
    );
    const customRouterName = getActiveCustomRouterName();
    lastRenderedRouterName = customRouterName;
    if (typeof document !== 'undefined') {
      document.title = formatPanelDocumentTitle(
        customRouterName,
        activeNavLabel,
        initialDocumentTitle,
      );
    }

    if (
      typeof document !== 'undefined' &&
      !(sidebarEl as any)._mobileOutsideListener
    ) {
      (sidebarEl as any)._mobileOutsideListener = true;
      document.addEventListener('click', (ev: MouseEvent) => {
        const target = ev.target as Node | null;
        let changed = false;
        if (sidebarEl.classList.contains('is-mobile-open')) {
          if (target && !sidebarEl.contains(target)) {
            sidebarEl.classList.remove('is-mobile-open');
            mapEl.setAttribute('data-mobile-menu-open', 'false');
            changed = true;
          }
        }
        if (
          getSidebarPos() === 'top' &&
          expandedMenus.size > 0 &&
          target &&
          !sidebarEl.contains(target)
        ) {
          expandedMenus.clear();
          saveExpandedMenus(expandedMenus);
          changed = true;
        }
        if (changed) {
          renderSidebarAndTopbar();
        }
      });
      document.addEventListener('keydown', (ev: KeyboardEvent) => {
        if (
          ev.key === 'Escape' &&
          sidebarEl.classList.contains('is-mobile-open')
        ) {
          sidebarEl.classList.remove('is-mobile-open');
          mapEl.setAttribute('data-mobile-menu-open', 'false');
          renderSidebarAndTopbar();
        }
      });
      if (
        typeof window !== 'undefined' &&
        typeof window.matchMedia === 'function'
      ) {
        const mq = window.matchMedia('(max-width: 860px)');
        const onMqChange = () => {
          if (!mq.matches && sidebarEl.classList.contains('is-mobile-open')) {
            sidebarEl.classList.remove('is-mobile-open');
            mapEl.setAttribute('data-mobile-menu-open', 'false');
          }
          renderSidebarAndTopbar();
        };
        if (typeof mq.addEventListener === 'function') {
          mq.addEventListener('change', onMqChange);
        }
      }
    }

    const liteTooltip = tr(
      'Эко-режим (Tachyon Lite) для слабых роутеров: пониженный приоритет прокси (nice 15), ct mark Short-Circuit + connlimit и гибернация фоновых проверок при нагрузке',
      'Tachyon Lite eco mode for low-power routers: lower proxy priority (nice 15), ct mark Short-Circuit + connlimit and background check hibernation under load',
    );

    const closeMobileDrawerIfOpen = () => {
      if (sidebarEl.classList.contains('is-mobile-open')) {
        sidebarEl.classList.remove('is-mobile-open');
        mapEl.setAttribute('data-mobile-menu-open', 'false');
        renderSidebarAndTopbar();
      }
    };

    const buildSearchBtn = () =>
      E(
        'button',
        {
          type: 'button',
          class: 'tachyon-topbar__icon-btn tachyon-cmdk-trigger',
          title: tr(
            'Быстрый поиск и команды (Ctrl+K)',
            'Quick search and commands (Ctrl+K)',
          ),
          'aria-label': tr('Поиск', 'Search'),
          click: (ev: MouseEvent) => {
            ev.preventDefault();
            ev.stopPropagation();
            closeMobileDrawerIfOpen();
            openCommandPalette();
          },
        } as any,
        [
          svgEl(
            'svg',
            {
              viewBox: '0 0 24 24',
              width: '14',
              height: '14',
              fill: 'none',
              stroke: 'currentColor',
              'stroke-width': '1.9',
              'stroke-linecap': 'round',
              'stroke-linejoin': 'round',
            },
            [
              svgEl('circle', { cx: '11', cy: '11', r: '8' }),
              svgEl('path', { d: 'm21 21-4.3-4.3' }),
            ],
          ),
          E('span', {}, tr('Поиск', 'Search')),
          E('kbd', { class: 'tachyon-cmdk-kbd' }, 'Ctrl+K'),
        ],
      );

    const buildWizardBtn = () =>
      E(
        'button',
        {
          type: 'button',
          class: 'tachyon-topbar__wizard-btn',
          title: tr(
            'Добавить подключение (Мастер настройки)',
            'Add Connection (Setup Wizard)',
          ),
          click: () => {
            closeMobileDrawerIfOpen();
            openConnectionWizardModal({
              onComplete: ({ direction }) => {
                if (
                  direction === 'inbound' &&
                  isTabAllowedInEdition('server')
                ) {
                  const srvItem = NAV_ITEMS.find((i) => i.key === 'server');
                  if (srvItem) activateNavItem(srvItem);
                } else {
                  const secItem = NAV_ITEMS.find(
                    (i) => i.key === 'section:sections',
                  );
                  if (secItem) activateNavItem(secItem);
                }
                options.onReloadMap?.();
              },
            });
          },
        },
        [renderPlusIcon(14), E('span', {}, tr('Подключение', 'Connection'))],
      );

    const buildLogoutBtn = () =>
      panelAuthEnabled
        ? E(
            'button',
            {
              type: 'button',
              class: 'tachyon-topbar__icon-btn tachyon-topbar__logout-btn',
              title: tr('Выйти из панели', 'Sign out'),
              'aria-label': tr('Выйти из панели', 'Sign out'),
              click: (ev: MouseEvent) => {
                ev.preventDefault();
                ev.stopPropagation();
                void logoutPanelSession();
              },
            } as any,
            [
              svgEl(
                'svg',
                {
                  viewBox: '0 0 24 24',
                  width: '14',
                  height: '14',
                  fill: 'none',
                  stroke: 'currentColor',
                  'stroke-width': '1.9',
                  'stroke-linecap': 'round',
                  'stroke-linejoin': 'round',
                },
                [
                  svgEl('path', {
                    d: 'M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4',
                  }),
                  svgEl('polyline', { points: '16 17 21 12 16 7' }),
                  svgEl('line', { x1: '21', y1: '12', x2: '9', y2: '12' }),
                ],
              ),
            ],
          )
        : null;

    const buildModeSwitcher = () =>
      E(
        'div',
        {
          class: 'tachyon-mode-switcher',
          role: 'group',
          'aria-label': tr('Режим интерфейса', 'Interface Mode'),
        },
        [
          E(
            'button',
            {
              type: 'button',
              class: `tachyon-mode-switcher__btn ${uiMode === 'simple' ? 'is-active' : ''}`,
              title: tr(
                'Обычный режим: только базовые настройки и быстрый мастер подключений',
                'Simple mode: basic settings and quick connection wizard',
              ),
              click: () => {
                if (uiMode === 'simple') return;
                uiMode = 'simple';
                setUiMode('simple');
                renderSidebarAndTopbar();
              },
            },
            tr('Обычный', 'Simple'),
          ),
          E(
            'button',
            {
              type: 'button',
              class: `tachyon-mode-switcher__btn ${uiMode === 'advanced' ? 'is-active' : ''}`,
              title: tr(
                'Расширенный режим: все разделы, условия, балансировщики и тонкие настройки',
                'Advanced mode: all tabs, conditions, balancers and expert settings',
              ),
              click: () => {
                if (uiMode === 'advanced') return;
                uiMode = 'advanced';
                setUiMode('advanced');
                renderSidebarAndTopbar();
              },
            },
            tr('Расширенный', 'Advanced'),
          ),
        ],
      );

    const buildSidebarPosBtn = (compact: boolean) =>
      E(
        'button',
        {
          type: 'button',
          class: 'tachyon-topbar__icon-btn tachyon-topbar__sidebar-pos-btn',
          'aria-label':
            sidebarPos === 'top'
              ? tr(
                  'Переключить на боковую панель',
                  'Switch to left sidebar menu',
                )
              : tr(
                  'Переключить на верхнее меню',
                  'Switch to top horizontal menu',
                ),
          title:
            sidebarPos === 'top'
              ? tr(
                  'Переключить на боковую панель',
                  'Switch to left sidebar menu',
                )
              : tr(
                  'Переключить на верхнее меню',
                  'Switch to top horizontal menu',
                ),
          click: () => {
            const nextPos: TachyonSidebarPos =
              sidebarPos === 'top' ? 'left' : 'top';
            sidebarPos = nextPos;
            expandedMenus.clear();
            saveExpandedMenus(expandedMenus);
            setSidebarPos(nextPos);
            renderSidebarAndTopbar();
          },
        },
        [
          svgEl(
            'svg',
            {
              viewBox: '0 0 24 24',
              width: '14',
              height: '14',
              fill: 'none',
              stroke: 'currentColor',
              'stroke-width': '1.75',
              'stroke-linecap': 'round',
              'stroke-linejoin': 'round',
              style: compact
                ? 'flex-shrink: 0;'
                : 'margin-right: 5px; flex-shrink: 0;',
            },
            sidebarPos === 'top'
              ? [
                  svgEl('rect', {
                    x: '3',
                    y: '3',
                    width: '18',
                    height: '18',
                    rx: '2',
                  }),
                  svgEl('line', { x1: '9', y1: '3', x2: '9', y2: '21' }),
                ]
              : [
                  svgEl('rect', {
                    x: '3',
                    y: '3',
                    width: '18',
                    height: '18',
                    rx: '2',
                  }),
                  svgEl('line', { x1: '3', y1: '9', x2: '21', y2: '9' }),
                ],
          ),
          ...(compact
            ? []
            : [
                E(
                  'span',
                  {},
                  sidebarPos === 'top'
                    ? tr('Боковое', 'Sidebar')
                    : tr('Верхнее', 'Top bar'),
                ),
              ]),
        ],
      );

    const buildBgAnimationBtn = (compact: boolean) => {
      const isEnabled = isBgAnimationEnabled();
      return E(
        'button',
        {
          type: 'button',
          class: `tachyon-topbar__icon-btn tachyon-topbar__bg-anim-btn${isEnabled ? ' is-active' : ' is-disabled'}`,
          title: isEnabled
            ? tr(
                'Фоновая анимация: включена (нажмите, чтобы отключить)',
                'Background animation: Enabled (click to disable)',
              )
            : tr(
                'Фоновая анимация: отключена (нажмите, чтобы включить)',
                'Background animation: Disabled (click to enable)',
              ),
          'aria-label': isEnabled
            ? tr('Фоновая анимация: включена', 'Background animation: Enabled')
            : tr(
                'Фоновая анимация: отключена',
                'Background animation: Disabled',
              ),
          'aria-pressed': isEnabled ? 'true' : 'false',
          click: (ev: MouseEvent) => {
            ev.preventDefault();
            ev.stopPropagation();
            setBgAnimationEnabled(!isEnabled);
            renderSidebarAndTopbar();
          },
        } as any,
        [
          svgEl(
            'svg',
            {
              viewBox: '0 0 24 24',
              width: '14',
              height: '14',
              fill: 'none',
              stroke: 'currentColor',
              'stroke-width': '1.8',
              'stroke-linecap': 'round',
              'stroke-linejoin': 'round',
              style: compact
                ? 'flex-shrink: 0;'
                : 'margin-right: 5px; flex-shrink: 0;',
            },
            isEnabled
              ? [
                  svgEl('path', { d: 'M2 6c3-2 6-2 9 0s6 2 9 0' }),
                  svgEl('path', { d: 'M2 12c3-2 6-2 9 0s6 2 9 0' }),
                  svgEl('path', { d: 'M2 18c3-2 6-2 9 0s6 2 9 0' }),
                ]
              : [
                  svgEl('path', {
                    d: 'M2 6c3-2 6-2 9 0s6 2 9 0',
                    opacity: '0.35',
                  }),
                  svgEl('path', {
                    d: 'M2 12c3-2 6-2 9 0s6 2 9 0',
                    opacity: '0.35',
                  }),
                  svgEl('path', {
                    d: 'M2 18c3-2 6-2 9 0s6 2 9 0',
                    opacity: '0.35',
                  }),
                  svgEl('line', {
                    x1: '2',
                    y1: '2',
                    x2: '22',
                    y2: '22',
                    stroke: 'var(--danger, #ff453a)',
                    'stroke-width': '2',
                  }),
                ],
          ),
          ...(compact
            ? []
            : [
                E(
                  'span',
                  {},
                  isEnabled
                    ? tr('Анимация', 'Animation')
                    : tr('Без анимации', 'No animation'),
                ),
              ]),
        ],
      );
    };

    const buildStatusCard = (inlineTop: boolean) =>
      E(
        'div',
        {
          class: inlineTop
            ? 'tachyon-sidebar__status-card tachyon-sidebar__status-card--inline'
            : 'tachyon-sidebar__status-card',
          title: formatSidebarEngineLabel(),
        },
        [
          E('div', { class: 'tachyon-sidebar__status-row' }, [
            E('span', {
              class: `tachyon-sidebar__status-dot ${statusDotClass}`,
            }),
            E('span', { class: 'tachyon-sidebar__status-label' }, statusText),
          ]),
          E(
            'div',
            { class: 'tachyon-sidebar__status-meta' },
            formatSidebarEngineLabel(),
          ),
        ],
      );

    const logoWrapEl = E(
      'div',
      {
        class: 'tachyon-sidebar__logo-wrap',
        role: 'button',
        tabIndex: 0,
        'aria-label': sidebarCollapsed
          ? tr('Развернуть боковое меню', 'Expand sidebar')
          : tr('Открыть панель мониторинга', 'Go to Dashboard'),
        title: sidebarCollapsed
          ? tr('Развернуть боковое меню', 'Expand sidebar')
          : 'Tachyon',
        click: () => {
          if (sidebarCollapsed) {
            sidebarCollapsed = false;
            setSidebarCollapsed(false);
            renderSidebarAndTopbar();
          } else {
            const dash = NAV_ITEMS.find((i) => i.key === 'dashboard');
            if (dash) activateNavItem(dash);
          }
        },
      },
      [renderTachyonUiMarkSvg(sidebarCollapsed ? 22 : 20)],
    );
    logoWrapEl.setAttribute('tabindex', '0');
    logoWrapEl.addEventListener('keydown', (ev: KeyboardEvent) => {
      if (ev.key === 'Enter' || ev.key === ' ') {
        ev.preventDefault();
        if (sidebarCollapsed) {
          sidebarCollapsed = false;
          setSidebarCollapsed(false);
          renderSidebarAndTopbar();
        } else {
          const dash = NAV_ITEMS.find((i) => i.key === 'dashboard');
          if (dash) activateNavItem(dash);
        }
      }
    });

    const sidebarCollapseBtn = E(
      'button',
      {
        type: 'button',
        class: 'tachyon-sidebar__collapse-btn',
        'aria-label': sidebarCollapsed
          ? tr('Развернуть меню', 'Expand menu')
          : tr('Свернуть меню в значки', 'Collapse menu to icons'),
        title: sidebarCollapsed
          ? tr('Развернуть меню', 'Expand menu')
          : tr('Свернуть меню в значки', 'Collapse menu to icons'),
        click: (ev: MouseEvent) => {
          ev.preventDefault();
          ev.stopPropagation();
          sidebarCollapsed = !sidebarCollapsed;
          setSidebarCollapsed(sidebarCollapsed);
          renderSidebarAndTopbar();
        },
      },
      [
        svgEl(
          'svg',
          {
            viewBox: '0 0 24 24',
            width: '14',
            height: '14',
            fill: 'none',
            stroke: 'currentColor',
            'stroke-width': '1.85',
            'stroke-linecap': 'round',
            'stroke-linejoin': 'round',
          },
          [
            svgEl('polyline', {
              points: sidebarCollapsed ? '9 18 15 12 9 6' : '15 18 9 12 15 6',
            }),
          ],
        ),
      ],
    );
    sidebarCollapseBtn.setAttribute(
      'aria-expanded',
      sidebarCollapsed ? 'false' : 'true',
    );

    sidebarEl.replaceChildren(
      E('div', { class: 'tachyon-sidebar__brand' }, [
        logoWrapEl,
        E('div', { class: 'tachyon-sidebar__brand-text' }, [
          E(
            'div',
            { class: 'tachyon-sidebar__brand-title' },
            customRouterName
              ? [
                  E(
                    'span',
                    { class: 'tachyon-sidebar__brand-name' },
                    'Tachyon',
                  ),
                  E(
                    'span',
                    {
                      class: 'tachyon-sidebar__brand-router',
                      title: customRouterName,
                    },
                    customRouterName,
                  ),
                ]
              : 'Tachyon',
          ),
          E(
            'div',
            { class: 'tachyon-sidebar__brand-sub' },
            uiMode === 'simple'
              ? tr('Обычный режим', 'Simple Mode')
              : tr('Расширенный режим', 'Advanced Mode'),
          ),
        ]),
        ...(sidebarPos === 'top' ? [buildStatusCard(true)] : []),
        E(
          'button',
          {
            type: 'button',
            class: `tachyon-sidebar__mobile-toggle${isMobileMenuOpen ? ' is-open' : ''}`,
            'aria-expanded': isMobileMenuOpen ? 'true' : 'false',
            'aria-label': isMobileMenuOpen
              ? tr('Закрыть меню', 'Close menu')
              : tr('Открыть меню разделов', 'Open navigation menu'),
            title: isMobileMenuOpen
              ? tr('Закрыть меню', 'Close menu')
              : tr('Открыть меню разделов', 'Open navigation menu'),
            click: (ev: MouseEvent) => {
              ev.preventDefault();
              ev.stopPropagation();
              const nextOpen = !sidebarEl.classList.contains('is-mobile-open');
              sidebarEl.classList.toggle('is-mobile-open', nextOpen);
              mapEl.setAttribute(
                'data-mobile-menu-open',
                nextOpen ? 'true' : 'false',
              );
              renderSidebarAndTopbar();
            },
          } as any,
          [
            E('span', {
              class: `tachyon-sidebar__status-dot ${statusDotClass}`,
            }),
            E(
              'span',
              { class: 'tachyon-sidebar__mobile-toggle-label' },
              activeNavLabel,
            ),
            svgEl(
              'svg',
              {
                viewBox: '0 0 24 24',
                width: '16',
                height: '16',
                fill: 'none',
                stroke: 'currentColor',
                'stroke-width': '2',
                'stroke-linecap': 'round',
                'stroke-linejoin': 'round',
                class: 'tachyon-sidebar__mobile-toggle-icon',
                'aria-hidden': 'true',
              },
              isMobileMenuOpen
                ? [
                    svgEl('line', { x1: '6', y1: '6', x2: '18', y2: '18' }),
                    svgEl('line', { x1: '18', y1: '6', x2: '6', y2: '18' }),
                  ]
                : [
                    svgEl('line', { x1: '4', y1: '6', x2: '20', y2: '6' }),
                    svgEl('line', { x1: '4', y1: '12', x2: '20', y2: '12' }),
                    svgEl('line', { x1: '4', y1: '18', x2: '20', y2: '18' }),
                  ],
            ),
          ],
        ),
        sidebarCollapseBtn,
      ]),

      E(
        'nav',
        {
          class: 'tachyon-sidebar__nav',
          'aria-label': tr('Навигация Tachyon', 'Tachyon navigation'),
        },
        navElements,
      ),

      E(
        'div',
        { class: 'tachyon-sidebar__footer' },
        sidebarPos === 'top'
          ? [
              buildTopbarServiceControls(),
              buildSearchBtn(),
              createHistoryButton('tachyon-topbar__history-btn', true),
              buildWizardBtn(),
              E('span', {
                class: 'tachyon-topbar__divider',
              }),
              buildModeSwitcher(),
              buildSidebarPosBtn(true),
              buildBgAnimationBtn(true),
              createTopbarThemeDropdown(),
              langSlot,
              ...(panelAuthEnabled ? [buildLogoutBtn()!] : []),
            ]
          : [buildStatusCard(false)],
      ),
    );

    if (sidebarPos === 'top') {
      topbarEl.classList.add('tachyon-topbar--subnav');
      topbarEl.classList.remove('is-collapsed');
      topbarEl.setAttribute('data-collapsed', 'false');

      const activeParentId = activeNavItemDef.parentMenu;
      const subItems = activeParentId
        ? sortByTabOrder(
            visibleItems.filter((i) => i.parentMenu === activeParentId),
          )
        : [];
      const needsSaveBtn =
        activeNavItemDef.luciTab === 'settings' ||
        activeNavItemDef.luciTab === 'guest_mode' ||
        activeNavItemDef.luciTab === 'telegram';

      if (subItems.length === 0 && !needsSaveBtn) {
        topbarEl.style.display = 'none';
        topbarEl.replaceChildren();
      } else {
        topbarEl.style.display = '';
        const rowChildren: HTMLElement[] = [];
        if (subItems.length > 0) {
          rowChildren.push(
            E(
              'ul',
              { class: 'cbi-tabmenu tachyon-global-subtabs' },
              subItems.map((sub) => {
                const isSubActive = sub.key === activeShellState.activeNavKey;
                const subLabel =
                  sub.key === 'settings:advanced' && uiMode === 'simple'
                    ? tr('Система и бэкап', 'System & Backup')
                    : tr(sub.labelRu, sub.labelEn);
                return E(
                  'li',
                  {
                    class: isSubActive ? 'cbi-tab' : 'cbi-tab-disabled',
                    'data-nav-key': sub.key,
                    'data-tab': sub.key,
                  } as any,
                  [
                    E(
                      'a',
                      {
                        href: '#',
                        click: (ev: MouseEvent) => {
                          ev.preventDefault();
                          ev.stopPropagation();
                          activateNavItem(sub);
                        },
                      } as any,
                      sub.key === 'updates'
                        ? [
                            subLabel,
                            E(
                              'span',
                              {
                                class:
                                  'tachyon-sidebar__update-badge is-hidden',
                                'data-update-target': 'updates',
                              } as any,
                              '',
                            ),
                          ]
                        : subLabel,
                    ),
                  ],
                );
              }),
            ),
          );
        }
        if (needsSaveBtn) {
          rowChildren.push(
            E('div', { class: 'tachyon-subnav-actions' }, [
              createHistoryButton('tachyon-subnav-history-btn', false),
              createSaveApplyButton('tachyon-subnav-save-btn'),
            ]),
          );
        }
        topbarEl.replaceChildren(...rowChildren);
      }
    } else {
      topbarEl.classList.remove('tachyon-topbar--subnav');
      topbarEl.style.display = '';
      topbarEl.replaceChildren(
        E('div', { class: 'tachyon-topbar__left' }, [
          buildModeSwitcher(),
          E(
            'button',
            {
              type: 'button',
              class: `tachyon-topbar__eco-btn ${isLiteMode ? 'is-active' : ''}`,
              title: liteTooltip,
              click: async (ev: MouseEvent) => {
                ev.preventDefault();
                const btn = ev.currentTarget as HTMLButtonElement | null;
                const currentSrv = store.get().servicesInfoWidget;
                const curLite = Boolean(currentSrv?.data?.liteMode);
                const nextEnabled = !curLite;
                if (btn) {
                  btn.disabled = true;
                  btn.replaceChildren(renderZapIcon(14), E('span', {}, ' ...'));
                }
                try {
                  const res =
                    await TachyonShellMethods.setLiteMode(nextEnabled);
                  if (res.success) {
                    const latestSrv = store.get().servicesInfoWidget;
                    store.set({
                      servicesInfoWidget: {
                        ...latestSrv,
                        data: {
                          ...latestSrv.data,
                          liteMode: nextEnabled ? 1 : 0,
                        },
                      },
                    });
                    showToast(
                      nextEnabled
                        ? tr(
                            'Эко-режим Tachyon Lite включён',
                            'Tachyon Lite eco mode enabled',
                          )
                        : tr(
                            'Эко-режим Tachyon Lite выключен',
                            'Tachyon Lite eco mode disabled',
                          ),
                      'success',
                    );
                  } else {
                    showToast(
                      res.error ||
                        tr(
                          'Не удалось переключить Эко-режим',
                          'Failed to toggle Eco Mode',
                        ),
                      'error',
                    );
                  }
                } catch (err: any) {
                  showToast(
                    err?.message ||
                      tr(
                        'Не удалось переключить Эко-режим',
                        'Failed to toggle Eco Mode',
                      ),
                    'error',
                  );
                } finally {
                  renderSidebarAndTopbar();
                }
              },
            } as any,
            [
              renderZapIcon(14),
              E(
                'span',
                {},
                isLiteMode
                  ? tr('Эко-режим: Вкл', 'Eco Mode: On')
                  : tr('Эко-режим', 'Eco Mode'),
              ),
            ],
          ),
          buildTopbarServiceControls(),
        ]),
        E('div', { class: 'tachyon-topbar__right' }, [
          buildSearchBtn(),
          createHistoryButton('tachyon-topbar__history-btn', true),
          buildWizardBtn(),
          buildSidebarPosBtn(false),
          buildBgAnimationBtn(false),
          createTopbarThemeDropdown(),
          langSlot,
          ...(panelAuthEnabled ? [buildLogoutBtn()!] : []),
          (() => {
            const topbarCollapseBtn = E(
              'button',
              {
                type: 'button',
                class: 'tachyon-topbar__icon-btn tachyon-topbar__collapse-btn',
                'aria-label': topbarCollapsed
                  ? tr('Развернуть панель инструментов', 'Expand top toolbar')
                  : tr('Свернуть панель инструментов', 'Collapse top toolbar'),
                title: topbarCollapsed
                  ? tr('Развернуть панель инструментов', 'Expand top toolbar')
                  : tr('Свернуть панель инструментов', 'Collapse top toolbar'),
                click: () => {
                  topbarCollapsed = !topbarCollapsed;
                  setTopbarCollapsed(topbarCollapsed);
                  renderSidebarAndTopbar();
                },
              },
              [
                svgEl(
                  'svg',
                  {
                    viewBox: '0 0 24 24',
                    width: '14',
                    height: '14',
                    fill: 'none',
                    stroke: 'currentColor',
                    'stroke-width': '2',
                    'stroke-linecap': 'round',
                    'stroke-linejoin': 'round',
                  },
                  [
                    svgEl('polyline', {
                      points: topbarCollapsed
                        ? '6 9 12 15 18 9'
                        : '18 15 12 9 6 15',
                    }),
                  ],
                ),
              ],
            );
            topbarCollapseBtn.setAttribute(
              'aria-expanded',
              topbarCollapsed ? 'false' : 'true',
            );
            return topbarCollapseBtn;
          })(),
        ]),
      );
    }

    mountLanguageSelector(
      options.capabilities || options.uiCapabilities,
      langSlot,
    );

    // Sync Settings sub-tabs for Simple / Advanced mode and bind direct sub-tab click handlers
    const settingsSec = mapEl.querySelector<HTMLElement>(
      '#cbi-tachyon-settings',
    );
    if (settingsSec) {
      const advTabLink = settingsSec.querySelector<HTMLAnchorElement>(
        '.cbi-tabmenu > li[data-tab="advanced"] > a',
      );
      if (advTabLink) {
        if (!advTabLink.dataset.origLabel) {
          advTabLink.dataset.origLabel = advTabLink.textContent || '';
        }
        advTabLink.textContent =
          uiMode === 'simple'
            ? tr('Система и бэкап', 'System & Backup')
            : advTabLink.dataset.origLabel ||
              tr('Расширенные настройки', 'Advanced Settings');
      }

      syncSubTabMenuVisibility(
        settingsSec,
        '.cbi-tabmenu',
        ':scope > li[data-tab]',
        (li) => {
          const tab = String(li?.getAttribute?.('data-tab') || '').trim();
          if (!tab || tab === 'navigation') return 'settings';
          return `settings_${tab}`;
        },
        (visId) => isLuciTabVisibleInUci(visId, options.isTabVisible),
      );

      if (!settingsSec.dataset.shellSubTabDelegated) {
        settingsSec.dataset.shellSubTabDelegated = 'true';
        settingsSec.addEventListener(
          'click',
          (ev: MouseEvent) => {
            const target = ev.target as HTMLElement | null;
            const li = target?.closest<HTMLElement>(
              '.cbi-tabmenu > li[data-tab]',
            );
            if (!li || !settingsSec.contains(li)) return;
            const subKey = li.getAttribute('data-tab') || '';
            if (!subKey) return;
            ev.preventDefault();
            ev.stopPropagation();
            switchSettingsInternalSubTab(settingsSec, subKey, true);
            const matched = NAV_ITEMS.find(
              (i) => i.luciTab === 'settings' && i.settingsSubTab === subKey,
            );
            if (matched) {
              activeShellState.navActivationSeq =
                (activeShellState.navActivationSeq || 0) + 1;
              activeShellState.activeNavKey = matched.key;
              if (matched.parentMenu) {
                lastChildByParent[matched.parentMenu] = matched.key;
              }
              saveActiveNavKey(matched.key);
              renderSidebarAndTopbar();
            }
          },
          true,
        );
      }

      // Ensure active Settings sub-tab pane is visible if we are currently on a settings:* nav key
      if (activeShellState.activeNavKey.startsWith('settings:')) {
        const currentSubTab = activeShellState.activeNavKey.replace(
          /^settings:/,
          '',
        );
        if (currentSubTab) {
          switchSettingsInternalSubTab(settingsSec, currentSubTab, true);
        }
      }
    }

    const sectionPaneEl = mapEl.querySelector<HTMLElement>(
      '#cbi-tachyon-section',
    );
    if (sectionPaneEl) {
      syncSubTabMenuVisibility(
        sectionPaneEl,
        '.tachyon-section-subtabs',
        ':scope > li[data-subtab]',
        (li) => {
          const sub = String(li?.getAttribute?.('data-subtab') || '').trim();
          return sub === 'sections' ? 'section' : sub;
        },
        (visId) => isLuciTabVisibleInUci(visId, options.isTabVisible),
      );
    }

    // Mount Quick Action Toolbar banners across workspace panes
    const ensureQuickBar = (
      container: HTMLElement | null,
      barId: string,
      titleRu: string,
      titleEn: string,
      descRu: string,
      descEn: string,
      wizardDir?: 'outbound' | 'inbound',
    ) => {
      if (!container) return;
      let bar = container.querySelector<HTMLElement>(`#${barId}`);
      if (!bar) {
        bar = E('div', { id: barId, class: 'tachyon-pane-quickbar' }, []);
        container.insertBefore(bar, container.firstChild);
      }
      bar.replaceChildren(
        E('div', { class: 'tachyon-pane-quickbar__info' }, [
          E(
            'div',
            { class: 'tachyon-pane-quickbar__title' },
            tr(titleRu, titleEn),
          ),
          E(
            'div',
            { class: 'tachyon-pane-quickbar__desc' },
            tr(descRu, descEn),
          ),
        ]),
        E('div', { class: 'tachyon-pane-quickbar__actions' }, [
          ...(uiMode === 'simple'
            ? [
                E(
                  'button',
                  {
                    type: 'button',
                    class: 'tachyon-pane-quickbar__mode-hint',
                    click: () => {
                      uiMode = 'advanced';
                      setUiMode('advanced');
                      renderSidebarAndTopbar();
                    },
                  },
                  tr(
                    'Нужны тонкие параметры? Расширенный режим →',
                    'Need expert knobs? Advanced Mode →',
                  ),
                ),
              ]
            : []),
          ...(wizardDir
            ? [
                E(
                  'button',
                  {
                    type: 'button',
                    class: 'tachyon-pane-quickbar__wizard-btn',
                    click: () => {
                      openConnectionWizardModal({
                        initialDirection: wizardDir,
                        onComplete: ({ direction }) => {
                          if (
                            direction === 'inbound' &&
                            isTabAllowedInEdition('server')
                          ) {
                            const srvItem = NAV_ITEMS.find(
                              (i) => i.key === 'server',
                            );
                            if (srvItem) activateNavItem(srvItem);
                          } else {
                            const secItem = NAV_ITEMS.find(
                              (i) => i.key === 'section:sections',
                            );
                            if (secItem) activateNavItem(secItem);
                          }
                          options.onReloadMap?.();
                        },
                      });
                    },
                  },
                  [
                    renderWandIcon(14),
                    E(
                      'span',
                      {},
                      tr('Быстрый мастер настройки', 'Quick Setup Wizard'),
                    ),
                  ],
                ),
              ]
            : []),
          createHistoryButton('tachyon-pane-quickbar__history-btn', false),
          createSaveApplyButton('tachyon-pane-quickbar__save-btn'),
        ]),
      );
    };

    // Studio Deck panes (sections, outbounds, conditions, balancers, server,
    // profile, schedule) render their own compact header toolbar directly in
    // studioDeck.ts — only mount quickbars on non-deck panes below.
    ensureQuickBar(
      mapEl.querySelector<HTMLElement>('#cbi-tachyon-guest_mode'),
      'tachyon-quickbar-guest-mode',
      'Гостевой режим и квоты трафика',
      'Guest Mode & Traffic Quotas',
      'Изоляция гостевых устройств от локальной сети и панели роутера с поддержкой дневных лимитов трафика.',
      'Isolate guest devices from local LAN and router administration with daily traffic quotas.',
    );

    ensureQuickBar(
      mapEl.querySelector<HTMLElement>('#cbi-tachyon-telegram'),
      'tachyon-quickbar-telegram',
      'Telegram-бот управления роутером',
      'Telegram Remote Management Bot',
      'Удалённое переключение маршрутов, проверка пинга и уведомления о событиях через вашего Telegram-бота.',
      'Remote route switching, latency checks, and system alerts via your Telegram bot.',
    );

    if (settingsSec) {
      const activeSettingsNav =
        NAV_ITEMS.find(
          (i) =>
            i.luciTab === 'settings' && i.key === activeShellState.activeNavKey,
        ) ||
        NAV_ITEMS.find((i) => i.key === 'settings:dns') ||
        NAV_ITEMS[0];
      ensureQuickBar(
        settingsSec,
        'tachyon-quickbar-settings',
        activeSettingsNav.labelRu,
        activeSettingsNav.labelEn,
        activeSettingsNav.subtitleRu,
        activeSettingsNav.subtitleEn,
      );
    }

    refreshUpdateNotifications();
  };

  refreshUpdateNotifications = () => {
    if (!shellLayout) return;
    const st = store.get();
    const updates = collectAvailableComponentUpdates(
      st.diagnosticsSystemInfo,
      st.updatesChecks,
    );
    const countText = updates.length > 0 ? String(updates.length) : '';
    const badges = shellLayout.querySelectorAll<HTMLElement>(
      '.tachyon-sidebar__update-badge',
    );
    badges.forEach((badge) => {
      badge.textContent = countText;
      if (updates.length > 0) {
        badge.classList.remove('is-hidden');
      } else {
        badge.classList.add('is-hidden');
      }
    });

    if (updates.length === 0 || activeShellState.activeNavKey === 'updates') {
      updateBannerEl.classList.add('is-hidden');
      updateBannerEl.replaceChildren();
      return;
    }

    const sig = updates.map((u) => `${u.id}@${u.latest}`).join('|');
    let dismissedSig = '';
    try {
      if (typeof localStorage !== 'undefined') {
        dismissedSig = String(
          localStorage.getItem(DISMISSED_UPDATE_SIG_KEY) || '',
        );
      }
    } catch {
      dismissedSig = '';
    }
    if (dismissedSig === sig) {
      updateBannerEl.classList.add('is-hidden');
      updateBannerEl.replaceChildren();
      return;
    }

    const summary = updates
      .map((u) =>
        u.current
          ? `${u.label} ${u.current} -> ${u.latest}`
          : `${u.label} ${u.latest}`,
      )
      .join(' · ');

    const leadEl = E('div', { class: 'tachyon-update-banner__lead' }, [
      svgEl(
        'svg',
        {
          viewBox: '0 0 24 24',
          width: '15',
          height: '15',
          fill: 'none',
          stroke: 'currentColor',
          'stroke-width': '2',
          'stroke-linecap': 'round',
          'stroke-linejoin': 'round',
        },
        [
          svgEl('circle', { cx: '12', cy: '12', r: '10' }),
          svgEl('polyline', { points: '16 12 12 8 8 12' }),
          svgEl('line', { x1: '12', y1: '16', x2: '12', y2: '8' }),
        ],
      ),
      E(
        'span',
        {},
        `${tr('Доступно обновление:', 'Update available:')} ${summary}`,
      ),
    ]);

    const openUpdatesBtn = E(
      'button',
      {
        type: 'button',
        class: 'tachyon-update-banner__action',
        click: (ev: MouseEvent) => {
          ev?.preventDefault?.();
          ev?.stopPropagation?.();
          const updItem = NAV_ITEMS.find((i) => i.key === 'updates');
          if (updItem) {
            activateNavItem(updItem);
          }
        },
      } as any,
      tr('Открыть обновления', 'Open Updates'),
    );

    const dismissBtn = E(
      'button',
      {
        type: 'button',
        class: 'tachyon-update-banner__dismiss',
        title: tr('Скрыть уведомление', 'Dismiss notice'),
        'aria-label': tr('Скрыть уведомление', 'Dismiss notice'),
        click: (ev: MouseEvent) => {
          ev?.preventDefault?.();
          ev?.stopPropagation?.();
          try {
            if (typeof localStorage !== 'undefined') {
              localStorage.setItem(DISMISSED_UPDATE_SIG_KEY, sig);
            }
          } catch {
            // ignore
          }
          refreshUpdateNotifications();
        },
      } as any,
      [renderXIcon(12)],
    );

    const controlsEl = E('div', { class: 'tachyon-update-banner__controls' }, [
      openUpdatesBtn,
      dismissBtn,
    ]);

    updateBannerEl.replaceChildren(leadEl, controlsEl);
    updateBannerEl.classList.remove('is-hidden');
  };

  activeShellState.renderFn = renderSidebarAndTopbar;
  registerAppShellNavActivator((navKey: string): boolean => {
    const item = NAV_ITEMS.find(
      (i) => i.key === navKey || i.luciTab === navKey,
    );
    if (!item || !isTabAllowedInEdition(item.luciTab || item.key)) return false;
    activateNavItem(item);
    return true;
  });
  initCommandPalette({
    getNavItems: () =>
      NAV_ITEMS.filter((i) => isTabAllowedInEdition(i.luciTab || i.key)),
    activateNav: (navKey: string) => {
      const item = NAV_ITEMS.find(
        (i) => i.key === navKey || i.luciTab === navKey,
      );
      if (item && isTabAllowedInEdition(item.luciTab || item.key)) {
        activateNavItem(item);
      }
    },
    openWizard: () => {
      if (sidebarEl.classList.contains('is-mobile-open')) {
        sidebarEl.classList.remove('is-mobile-open');
        mapEl.setAttribute('data-mobile-menu-open', 'false');
        renderSidebarAndTopbar();
      }
      openConnectionWizardModal({
        onComplete: ({ direction }) => {
          const targetKey =
            direction === 'inbound' && isTabAllowedInEdition('server')
              ? 'server'
              : 'section:sections';
          const targetNav = NAV_ITEMS.find((i) => i.key === targetKey);
          if (targetNav) activateNavItem(targetNav);
          options.onReloadMap?.();
        },
      });
    },
    openHistory: () =>
      openConfigHistoryModal({
        onReloadMap: options.onReloadMap,
        onChangesUpdated: refreshHistoryBadges,
      }),
    getUiMode,
    setUiMode,
    getLayoutWidth,
    setLayoutWidth,
    toggleLiteMode: () => {
      const ecoBtn = shellLayoutRef?.querySelector<HTMLButtonElement>(
        '.tachyon-topbar__eco-btn',
      );
      ecoBtn?.click();
    },
    restartService: () => {
      void runTopbarServiceAction('restart');
    },
    refreshShell: () => renderSidebarAndTopbar(),
  });
  renderSidebarAndTopbar();

  const targetItem =
    NAV_ITEMS.find((i) => i.key === activeShellState.activeNavKey) ||
    NAV_ITEMS[0];
  if (
    targetItem &&
    (wasSameMapEl || Boolean(savedNavKey) || !hasExplicitHash)
  ) {
    activeShellState.restoringTab = true;
    activateNavItem(targetItem);
    const restoreSeq = activeShellState.navActivationSeq;
    if (
      typeof window !== 'undefined' &&
      typeof window.requestAnimationFrame === 'function'
    ) {
      window.requestAnimationFrame(() => {
        if (activeShellState.navActivationSeq === restoreSeq) {
          activateNavItem(targetItem);
        }
        activeShellState.restoringTab = false;
      });
    } else {
      activeShellState.restoringTab = false;
    }
  } else {
    activeShellState.restoringTab = false;
  }

  // Keep sidebar footer status and topbar eco button in sync with store updates
  if (!sidebarEl.dataset.storeSubAttached) {
    sidebarEl.dataset.storeSubAttached = 'true';
    store.subscribe((_next, _prev, diff) => {
      if (diff.servicesInfoWidget) {
        const srv = store.get().servicesInfoWidget;
        const dots = sidebarEl.querySelectorAll('.tachyon-sidebar__status-dot');
        const lbl = sidebarEl.querySelector('.tachyon-sidebar__status-label');
        const running = Boolean(srv?.data?.tachyonRunning);
        const reloading = srv?.data?.tachyonStatus === 'reloading';
        const dotClass = `tachyon-sidebar__status-dot ${
          reloading
            ? 'tachyon-sidebar__status-dot--warn'
            : running
              ? 'tachyon-sidebar__status-dot--ok'
              : 'tachyon-sidebar__status-dot--err'
        }`;
        dots.forEach((dot) => {
          dot.className = dotClass;
        });
        if (lbl) {
          const topMode = getSidebarPos() === 'top';
          lbl.textContent = reloading
            ? tr('Перезапуск...', 'Reloading...')
            : running
              ? topMode
                ? tr('Работает', 'Running')
                : tr('Система работает', 'System running')
              : topMode
                ? tr('Остановлена', 'Stopped')
                : tr('Остановлена', 'Service stopped');
        }
        const ecoBtn = shellLayout!.querySelector<HTMLButtonElement>(
          '.tachyon-topbar__eco-btn',
        );
        if (ecoBtn && !ecoBtn.disabled) {
          const isLite = Boolean(srv?.data?.liteMode);
          ecoBtn.replaceChildren(
            renderZapIcon(14),
            E(
              'span',
              {},
              isLite
                ? tr('Эко-режим: Вкл', 'Eco Mode: On')
                : tr('Эко-режим', 'Eco Mode'),
            ),
          );
        }
      }
      if (diff.servicesInfoWidget || diff.diagnosticsActions) {
        const oldControls = shellLayout!.querySelector<HTMLElement>(
          '.tachyon-topbar__service-controls',
        );
        if (oldControls) {
          oldControls.replaceChildren(...buildTopbarServiceControlsChildren());
        }
      }
      if (diff.diagnosticsSystemInfo || diff.servicesInfoWidget) {
        const metaEl = sidebarEl.querySelector('.tachyon-sidebar__status-meta');
        if (metaEl) {
          metaEl.textContent = formatSidebarEngineLabel();
        }
        if (getActiveCustomRouterName() !== lastRenderedRouterName) {
          renderSidebarAndTopbar();
        }
      }
      if (diff.diagnosticsSystemInfo || diff.updatesChecks) {
        refreshUpdateNotifications();
      }
    });
  }
  refreshUpdateNotifications();
  if (
    !store.get().diagnosticsSystemInfo?.loaded &&
    typeof (globalThis as any).L !== 'undefined'
  ) {
    ensureSystemInfo({ silent: true }).catch(() => null);
  }
}
