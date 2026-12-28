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

export const NAV_ITEMS: readonly NavItemDef[] = [
  {
    key: 'dashboard',
    luciTab: 'dashboard',
    simpleVisible: true,
    labelRu: 'Дашборд',
    labelEn: 'Dashboard',
    subtitleRu: 'Состояние маршрутов и инфраструктуры в реальном времени',
    subtitleEn: 'Real-time routing and infrastructure status',
    icon: 'dashboard',
  },
  {
    key: 'section:sections',
    luciTab: 'section',
    parentMenu: 'routing',
    simpleVisible: true,
    labelRu: 'Секции маршрутов',
    labelEn: 'Routing Sections',
    subtitleRu: 'Правила направления трафика по сервисам и подключениям',
    subtitleEn: 'Traffic routing rules across services and connections',
    icon: 'route',
  },
  {
    key: 'section:outbounds',
    luciTab: 'section',
    parentMenu: 'routing',
    simpleVisible: true,
    labelRu: 'Узлы и подписки',
    labelEn: 'Nodes & Sources',
    subtitleRu: 'Глобальный пул подписок, прокси-ссылок, туннелей и Desync',
    subtitleEn: 'Global pool of subscriptions, proxy links, tunnels and Desync',
    icon: 'server',
  },
  {
    key: 'section:conditions',
    luciTab: 'section',
    parentMenu: 'routing',
    simpleVisible: true,
    labelRu: 'Условия трафика',
    labelEn: 'Traffic Conditions',
    subtitleRu: 'Атомарные и составные булевы правила фильтрации (AND / OR / NOT)',
    subtitleEn: 'Atomic and composite boolean traffic matching rules',
    icon: 'filter',
  },
  {
    key: 'section:balancers',
    luciTab: 'section',
    parentMenu: 'routing',
    simpleVisible: true,
    labelRu: 'Балансировщики',
    labelEn: 'Balancers',
    subtitleRu:
      'Политики автоматического выбора URLTest и отказоустойчивости Priority',
    subtitleEn: 'URLTest auto-selection and Priority failover policies',
    icon: 'shuffle',
  },
  /* @tachyon-full-only:start */
  {
    key: 'profile',
    luciTab: 'profile',
    parentMenu: 'clients',
    simpleVisible: true,
    fullOnly: true,
    capability: 'parental',
    labelRu: 'Семейные профили',
    labelEn: 'Family Profiles',
    subtitleRu:
      'Группировка домашних устройств, фильтрация контента и SafeSearch',
    subtitleEn: 'Group home devices, content filtering and SafeSearch',
    icon: 'users',
  },
  {
    key: 'schedule',
    luciTab: 'schedule',
    parentMenu: 'clients',
    simpleVisible: true,
    fullOnly: true,
    capability: 'parental',
    labelRu: 'Родительский контроль',
    labelEn: 'Parental Control',
    subtitleRu: 'Расписание доступа в интернет и лимиты по дням недели',
    subtitleEn: 'Internet access schedules and time rules',
    icon: 'clock',
  },
  {
    key: 'guest_mode',
    luciTab: 'guest_mode',
    parentMenu: 'clients',
    simpleVisible: true,
    fullOnly: true,
    capability: 'parental',
    labelRu: 'Гостевой режим',
    labelEn: 'Guest Mode',
    subtitleRu: 'Изоляция гостевых устройств от локальной сети и квоты трафика',
    subtitleEn: 'Isolate guest devices from LAN with daily quotas',
    icon: 'wifi',
  },
  {
    key: 'server',
    luciTab: 'server',
    parentMenu: 'clients',
    simpleVisible: true,
    fullOnly: true,
    capability: 'server_inbounds',
    labelRu: 'Серверы (Inbound)',
    labelEn: 'Inbound Servers',
    subtitleRu:
      'Собственные VPN и прокси-серверы на роутере для внешних устройств',
    subtitleEn: 'Host VPN and proxy servers on the router for external devices',
    icon: 'shield',
  },
  /* @tachyon-full-only:end */
  {
    key: 'local_devices',
    luciTab: 'local_devices',
    parentMenu: 'clients',
    simpleVisible: true,
    labelRu: 'Устройства LAN',
    labelEn: 'LAN Devices',
    subtitleRu:
      'Локальные клиенты сети, привязка к секциям, лимиты скорости и WoL',
    subtitleEn: 'Local network devices, section assignments, speed limits and WoL',
    icon: 'wifi',
  },
  {
    key: 'diagnostic',
    luciTab: 'diagnostic',
    parentMenu: 'analytics',
    simpleVisible: true,
    labelRu: 'Диагностика',
    labelEn: 'Diagnostics',
    subtitleRu:
      'Проверка сервисов, автодоктор, тест скорости DNS и трассировка правил',
    subtitleEn: 'Health checks, doctor, DNS benchmark and rule tracer',
    icon: 'wrench',
  },
  {
    key: 'monitoring',
    luciTab: 'monitoring',
    parentMenu: 'analytics',
    simpleVisible: true,
    labelRu: 'Мониторинг сессий',
    labelEn: 'Live Monitoring',
    subtitleRu:
      'Активные сессии, коннекты, домены и маршруты в реальном времени',
    subtitleEn: 'Live connections, domains and route inspection',
    icon: 'activity',
  },
  {
    key: 'settings:navigation',
    luciTab: 'settings',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'Дашборд и интерфейс',
    labelEn: 'Dashboard & Interface',
    subtitleRu: 'Пресеты дашборда, 2-колоночная раскладка виджетов и меню',
    subtitleEn: 'Dashboard presets, 2-column widget layout and menu order',
    icon: 'layout',
  },
  {
    key: 'settings:dns',
    luciTab: 'settings',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'DNS и защита',
    labelEn: 'DNS & Protection',
    subtitleRu:
      'Параметры DNS-резолвера, шифрования DoH/DoT и отказоустойчивости',
    subtitleEn: 'DNS resolver, DoH/DoT encryption and failover settings',
    icon: 'globe',
  },
  {
    key: 'settings:network',
    luciTab: 'settings',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'Сеть и TUN',
    labelEn: 'Network & TUN',
    subtitleRu: 'Параметры перехвата трафика, интерфейсов LAN/WAN и TUN',
    subtitleEn: 'Traffic interception, LAN/WAN interfaces and TUN settings',
    icon: 'network',
  },
  {
    key: 'settings:services',
    luciTab: 'settings',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'Сервисы и порты',
    labelEn: 'Services & Ports',
    subtitleRu: 'Порты прокси, панель YACD, P2P и сопутствующие службы',
    subtitleEn: 'Proxy ports, YACD panel, P2P and companion services',
    icon: 'settings',
  },
  {
    key: 'updates',
    luciTab: 'updates',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'Компоненты и ядро',
    labelEn: 'Components & Core',
    subtitleRu: 'Управление ядром Tachyon Core, модулями и обновлениями системы',
    subtitleEn: 'Manage Tachyon Core, components and updates',
    icon: 'download',
  },
  {
    key: 'settings:updates',
    luciTab: 'settings',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'Обновления и списки',
    labelEn: 'Lists & Presets',
    subtitleRu: 'Расписание обновления гео-баз, правил и компонентов',
    subtitleEn: 'Geo-databases, rulesets and component update schedule',
    icon: 'refresh',
  },
  {
    key: 'settings:ai',
    luciTab: 'settings',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'ИИ и Watchdog',
    labelEn: 'AI & Watchdog',
    subtitleRu: 'Автоматический сторож (Watchdog), восстановление и ИИ-агент',
    subtitleEn: 'Automated Watchdog recovery and AI diagnostics agent',
    icon: 'sparkles',
  },
  /* @tachyon-full-only:start */
  {
    key: 'telegram',
    luciTab: 'telegram',
    parentMenu: 'system',
    simpleVisible: true,
    fullOnly: true,
    capability: 'tg_bot',
    labelRu: 'Telegram-бот',
    labelEn: 'Telegram Bot',
    subtitleRu: 'Удалённое управление маршрутами и уведомления через Telegram',
    subtitleEn: 'Remote route control and notifications via Telegram',
    icon: 'external',
  },
  /* @tachyon-full-only:end */
  {
    key: 'settings:advanced',
    luciTab: 'settings',
    parentMenu: 'system',
    simpleVisible: true,
    labelRu: 'Расширенные настройки',
    labelEn: 'Advanced Settings',
    subtitleRu:
      'Параметры ядра, резервное копирование конфигурации и логирование',
    subtitleEn: 'Core settings, configuration backup and logging',
    icon: 'sliders',
  },
];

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
