import type {
  BootstrapPayload,
  Edition,
  EditionCapabilities,
  StatusPayload,
} from '../api/types';
import { appStore } from '../store/appStore';

export type ParentMenuId = 'routing' | 'clients' | 'analytics' | 'system';

export type NavGroupId = 'dashboard' | ParentMenuId;

export type NavKey =
  | 'dashboard'
  | 'section:sections'
  | 'section:outbounds'
  | 'section:conditions'
  | 'section:balancers'
  | 'profile'
  | 'schedule'
  | 'guest_mode'
  | 'server'
  | 'local_devices'
  | 'diagnostic'
  | 'monitoring'
  | 'settings:navigation'
  | 'settings:dns'
  | 'settings:network'
  | 'settings:services'
  | 'updates'
  | 'settings:updates'
  | 'settings:ai'
  | 'telegram'
  | 'settings:advanced';

export type NavIconName =
  | 'dashboard'
  | 'route'
  | 'server'
  | 'filter'
  | 'shuffle'
  | 'users'
  | 'clock'
  | 'wifi'
  | 'shield'
  | 'wrench'
  | 'activity'
  | 'layout'
  | 'globe'
  | 'network'
  | 'settings'
  | 'download'
  | 'refresh'
  | 'sparkles'
  | 'external'
  | 'sliders';

export interface NavGroupDef {
  id: NavGroupId;
  labelRu: string;
  labelEn: string;
  icon: NavIconName;
}

export interface NavItemDef {
  key: NavKey;
  luciTab: string;
  parentMenu?: ParentMenuId;
  simpleVisible: boolean;
  fullOnly?: boolean;
  capability?: string;
  labelRu: string;
  labelEn: string;
  subtitleRu: string;
  subtitleEn: string;
  icon: NavIconName;
}

export interface AvailableComponentUpdate {
  id: 'tachyon' | 'tachyon-core';
  label: string;
  current: string;
  latest: string;
}

export const NAV_GROUPS: readonly NavGroupDef[] = [
  {
    id: 'dashboard',
    labelRu: 'Дашборд',
    labelEn: 'Dashboard',
    icon: 'dashboard',
  },
  {
    id: 'routing',
    labelRu: 'Маршруты',
    labelEn: 'Routing',
    icon: 'route',
  },
  {
    id: 'clients',
    labelRu: 'Клиенты и сеть',
    labelEn: 'Clients & Network',
    icon: 'users',
  },
  {
    id: 'analytics',
    labelRu: 'Аналитика',
    labelEn: 'Analytics',
    icon: 'activity',
  },
  {
    id: 'system',
    labelRu: 'Настройки',
    labelEn: 'Settings',
    icon: 'settings',
  },
];

type NavTuple = readonly [
  NavKey,
  string,
  ParentMenuId | '',
  string,
  string,
  string,
  string,
  NavIconName,
  string?,
];

const toNav = ([key, luciTab, pm, labelRu, labelEn, subtitleRu, subtitleEn, icon, cap]: NavTuple): NavItemDef => ({
  key,
  luciTab,
  ...(pm ? { parentMenu: pm } : {}),
  simpleVisible: true,
  ...(cap ? { fullOnly: true, capability: cap } : {}),
  labelRu,
  labelEn,
  subtitleRu,
  subtitleEn,
  icon,
});

export const NAV_ITEMS: readonly NavItemDef[] = (
  [
    ['dashboard', 'dashboard', '', 'Дашборд', 'Dashboard', 'Состояние маршрутов и инфраструктуры в реальном времени', 'Real-time routing and infrastructure status', 'dashboard'],
    ['section:sections', 'section', 'routing', 'Секции маршрутов', 'Routing Sections', 'Правила направления трафика по сервисам и подключениям', 'Traffic routing rules across services and connections', 'route'],
    ['section:outbounds', 'section', 'routing', 'Узлы и подписки', 'Nodes & Sources', 'Глобальный пул подписок, прокси-ссылок, туннелей и Desync', 'Global pool of subscriptions, proxy links, tunnels and Desync', 'server'],
    ['section:conditions', 'section', 'routing', 'Условия трафика', 'Traffic Conditions', 'Атомарные и составные булевы правила фильтрации (AND / OR / NOT)', 'Atomic and composite boolean traffic matching rules', 'filter'],
    ['section:balancers', 'section', 'routing', 'Балансировщики', 'Balancers', 'Политики автоматического выбора URLTest и отказоустойчивости Priority', 'URLTest auto-selection and Priority failover policies', 'shuffle'],
    /* @tachyon-full-only:start */
    ['profile', 'profile', 'clients', 'Семейные профили', 'Family Profiles', 'Группировка домашних устройств, фильтрация контента и SafeSearch', 'Group home devices, content filtering and SafeSearch', 'users', 'parental'],
    ['schedule', 'schedule', 'clients', 'Родительский контроль', 'Parental Control', 'Расписание доступа в интернет и лимиты по дням недели', 'Internet access schedules and time rules', 'clock', 'parental'],
    ['guest_mode', 'guest_mode', 'clients', 'Гостевой режим', 'Guest Mode', 'Изоляция гостевых устройств от локальной сети и квоты трафика', 'Isolate guest devices from LAN with daily quotas', 'wifi', 'parental'],
    ['server', 'server', 'clients', 'Серверы (Inbound)', 'Inbound Servers', 'Собственные VPN и прокси-серверы на роутере для внешних устройств', 'Host VPN and proxy servers on the router for external devices', 'shield', 'server_inbounds'],
    /* @tachyon-full-only:end */
    ['local_devices', 'local_devices', 'clients', 'Устройства LAN', 'LAN Devices', 'Локальные клиенты сети, привязка к секциям, лимиты скорости и WoL', 'Local network devices, section assignments, speed limits and WoL', 'wifi'],
    ['diagnostic', 'diagnostic', 'analytics', 'Диагностика', 'Diagnostics', 'Проверка сервисов, автодоктор, тест скорости DNS и трассировка правил', 'Health checks, doctor, DNS benchmark and rule tracer', 'wrench'],
    ['monitoring', 'monitoring', 'analytics', 'Мониторинг сессий', 'Live Monitoring', 'Активные сессии, коннекты, домены и маршруты в реальном времени', 'Live connections, domains and route inspection', 'activity'],
    ['settings:navigation', 'settings', 'system', 'Дашборд и интерфейс', 'Dashboard & Interface', 'Пресеты дашборда, 2-колоночная раскладка виджетов и меню', 'Dashboard presets, 2-column widget layout and menu order', 'layout'],
    ['settings:dns', 'settings', 'system', 'DNS и защита', 'DNS & Protection', 'Параметры DNS-резолвера, шифрования DoH/DoT и отказоустойчивости', 'DNS resolver, DoH/DoT encryption and failover settings', 'globe'],
    ['settings:network', 'settings', 'system', 'Сеть и TUN', 'Network & TUN', 'Параметры перехвата трафика, интерфейсов LAN/WAN и TUN', 'Traffic interception, LAN/WAN interfaces and TUN settings', 'network'],
    ['settings:services', 'settings', 'system', 'Сервисы и порты', 'Services & Ports', 'Порты прокси, панель YACD, P2P и сопутствующие службы', 'Proxy ports, YACD panel, P2P and companion services', 'settings'],
    ['updates', 'updates', 'system', 'Компоненты и ядро', 'Components & Core', 'Управление ядром Tachyon Core, модулями и обновлениями системы', 'Manage Tachyon Core, components and updates', 'download'],
    ['settings:updates', 'settings', 'system', 'Обновления и списки', 'Lists & Presets', 'Расписание обновления гео-баз, правил и компонентов', 'Geo-databases, rulesets and component update schedule', 'refresh'],
    ['settings:ai', 'settings', 'system', 'ИИ и Watchdog', 'AI & Watchdog', 'Автоматический сторож (Watchdog), восстановление и ИИ-агент', 'Automated Watchdog recovery and AI diagnostics agent', 'sparkles'],
    /* @tachyon-full-only:start */
    ['telegram', 'telegram', 'system', 'Telegram-бот', 'Telegram Bot', 'Удалённое управление маршрутами и уведомления через Telegram', 'Remote route control and notifications via Telegram', 'external', 'tg_bot'],
    /* @tachyon-full-only:end */
    ['settings:advanced', 'settings', 'system', 'Расширенные настройки', 'Advanced Settings', 'Параметры ядра, резервное копирование конфигурации и логирование', 'Core settings, configuration backup and logging', 'sliders'],
  ] as readonly NavTuple[]
).map(toNav);

export function isNavItemAllowed(
  item: NavItemDef,
  edition: Edition = appStore.getState().edition,
  capabilities: EditionCapabilities = appStore.getState().capabilities,
): boolean {
  if (!item.fullOnly) return true;
  /* @tachyon-full-only:start */
  if (edition !== 'light') {
    if (!item.capability) return true;
    const capVal = capabilities[item.capability];
    return capVal === undefined ? true : Boolean(capVal);
  }
  /* @tachyon-full-only:end */
  return false;
}

const NAV_TAB_ID_MAP: Partial<Record<NavKey, string>> = {
  dashboard: 'dashboard',
  'section:sections': 'section',
  'section:outbounds': 'outbounds',
  'section:conditions': 'conditions',
  'section:balancers': 'balancers',
  profile: 'profile',
  schedule: 'schedule',
  guest_mode: 'guest_mode',
  server: 'server',
  local_devices: 'local_devices',
  diagnostic: 'diagnostic',
  monitoring: 'monitoring',
  'settings:navigation': 'settings:navigation',
  'settings:dns': 'settings_dns',
  'settings:network': 'settings_network',
  'settings:services': 'settings_services',
  'settings:advanced': 'settings_advanced',
  'settings:ai': 'settings_ai',
  'settings:updates': 'settings_updates',
  updates: 'updates',
  telegram: 'telegram',
};

const NAV_SHOW_FLAG_MAP: Partial<Record<NavKey, string>> = {
  'section:sections': 'show_tab_section',
  'section:outbounds': 'show_tab_outbounds',
  'section:conditions': 'show_tab_conditions',
  'section:balancers': 'show_tab_balancers',
  profile: 'show_tab_profile',
  schedule: 'show_tab_schedule',
  guest_mode: 'show_tab_guest_mode',
  server: 'show_tab_server',
  local_devices: 'show_tab_local_devices',
  diagnostic: 'show_tab_diagnostic',
  monitoring: 'show_tab_monitoring',
  'settings:dns': 'show_tab_settings_dns',
  'settings:network': 'show_tab_settings_network',
  'settings:services': 'show_tab_settings_services',
  'settings:advanced': 'show_tab_settings_advanced',
  'settings:ai': 'show_tab_settings_ai',
  'settings:updates': 'show_tab_settings_updates',
  updates: 'show_tab_updates',
  telegram: 'show_tab_telegram',
};

export function navKeyToTabId(key: NavKey): string {
  return NAV_TAB_ID_MAP[key] ?? key;
}

function isSettingFlagOff(value: unknown): boolean {
  return value === false || value === 0 || value === '0' || value === 'false';
}

export function getVisibleNavItems(
  edition: Edition = appStore.getState().edition,
  capabilities: EditionCapabilities = appStore.getState().capabilities,
  settings?: Record<string, unknown> | null,
): NavItemDef[] {
  const allowed = NAV_ITEMS.filter((item) => {
    if (!isNavItemAllowed(item, edition, capabilities)) return false;
    if (!settings) return true;
    // Pinned core screens stay visible so users can always navigate back to settings.
    if (item.key === 'dashboard' || item.key === 'settings:navigation') return true;
    const flag = NAV_SHOW_FLAG_MAP[item.key];
    if (flag && isSettingFlagOff(settings[flag])) return false;
    return true;
  });

  const rawOrder = settings?.tab_order;
  if (!Array.isArray(rawOrder) || rawOrder.length === 0) return allowed;
  const orderList = rawOrder.map((v) => String(v ?? '').trim()).filter(Boolean);
  const rank = (item: NavItemDef): number => {
    if (item.key === 'dashboard') return -1;
    const id = navKeyToTabId(item.key);
    const idx = orderList.indexOf(id);
    if (idx >= 0) return idx;
    const altIdx = orderList.indexOf(item.key);
    if (altIdx >= 0) return altIdx;
    if (item.key === 'settings:navigation') {
      const navAlias = orderList.indexOf('settings_navigation');
      if (navAlias >= 0) return navAlias;
      const legacyIdx = orderList.indexOf('settings');
      if (legacyIdx >= 0) return legacyIdx;
    }
    return orderList.length + NAV_ITEMS.indexOf(item);
  };
  const sorted = [...allowed].sort((a, b) => rank(a) - rank(b));
  const settingsNavIdx = sorted.findIndex((i) => i.key === 'settings:navigation');
  if (settingsNavIdx >= 0) {
    const firstSysIdx = sorted.findIndex((i) => i.parentMenu === 'system');
    if (firstSysIdx >= 0 && settingsNavIdx > firstSysIdx) {
      const [pinned] = sorted.splice(settingsNavIdx, 1);
      sorted.splice(firstSysIdx, 0, pinned);
    }
  }
  return sorted;
}

export function getNavItem(key: string): NavItemDef | undefined {
  return NAV_ITEMS.find((item) => item.key === key);
}

export function isSaveBarNavKey(key: string): boolean {
  return (
    key.startsWith('settings:') || key === 'telegram' || key === 'guest_mode'
  );
}

export function collectAvailableUpdates(
  bootstrap: BootstrapPayload | null | undefined,
  status: StatusPayload | null | undefined,
): AvailableComponentUpdate[] {
  const out: AvailableComponentUpdate[] = [];
  const updatesObj = (bootstrap?.updates ?? {}) as Record<string, unknown>;
  const sysInfo = (bootstrap?.system ?? status ?? {}) as Record<string, unknown>;

  const pushIfOutdated = (
    id: 'tachyon' | 'tachyon-core',
    label: string,
    sysFlag: unknown,
    sysCur: unknown,
    sysLatest: unknown,
    checkRaw: unknown,
  ) => {
    const check =
      checkRaw && typeof checkRaw === 'object'
        ? (checkRaw as Record<string, unknown>)
        : undefined;
    const checkStatus = String(check?.status ?? '');
    if (checkStatus === 'latest' || checkStatus === 'dev') return;
    const checkOutdated =
      checkStatus === 'outdated' || checkStatus === 'outdated_same_release';
    const sysOutdated = sysFlag === 1 || sysFlag === true || sysFlag === '1';
    if (!checkOutdated && !sysOutdated) return;
    const current = String(check?.current_version ?? sysCur ?? '').trim();
    const latest = String(check?.latest_version ?? sysLatest ?? '').trim();
    if (!latest) return;
    out.push({ id, label, current, latest });
  };

  pushIfOutdated(
    'tachyon',
    'Tachyon',
    sysInfo.tachyon_update_available,
    sysInfo.tachyon_version,
    sysInfo.tachyon_latest_version,
    updatesObj.tachyon,
  );
  pushIfOutdated(
    'tachyon-core',
    'Tachyon Core',
    sysInfo.tachyon_core_update_available,
    sysInfo.tachyon_core_version,
    sysInfo.tachyon_core_latest_version,
    updatesObj['tachyon-core'],
  );

  return out;
}
