import { ADVANCED_SCHEMA } from './advanced';
import { AI_SCHEMA } from './ai';
import { DNS_SCHEMA } from './dns';
import { NAVIGATION_SCHEMA } from './navigation';
import { NETWORK_SCHEMA } from './network';
import { SERVICES_SCHEMA } from './services';
import { UPDATES_SCHEMA } from './updates';
import type {
  SettingsFieldSpec,
  SettingsSchemaContext,
  SettingsSubTab,
  SettingsTabMeta,
} from './types';

export { buildSettingsFields, isTruthy, asText } from './types';
export type {
  SettingsFieldSpec,
  SettingsSchemaContext,
  SettingsSubTab,
  SettingsTabMeta,
};

export const ALL_SETTINGS_SCHEMAS: Record<
  SettingsSubTab,
  readonly SettingsFieldSpec[]
> = {
  navigation: NAVIGATION_SCHEMA,
  dns: DNS_SCHEMA,
  network: NETWORK_SCHEMA,
  services: SERVICES_SCHEMA,
  updates: UPDATES_SCHEMA,
  ai: AI_SCHEMA,
  advanced: ADVANCED_SCHEMA,
};

export const SETTINGS_TAB_META: Record<SettingsSubTab, SettingsTabMeta> = {
  navigation: {
    id: 'navigation',
    navKey: 'settings:navigation',
    titleRu: 'Дашборд и интерфейс',
    titleEn: 'Dashboard & Interface',
    subtitleRu: 'Внешний вид, авторизация панели, виджеты и порядок вкладок',
    subtitleEn: 'Appearance, panel authentication, widgets and menu order',
  },
  dns: {
    id: 'dns',
    navKey: 'settings:dns',
    titleRu: 'DNS и защита',
    titleEn: 'DNS & Protection',
    subtitleRu: 'Резолверы, тест скорости DNS, FakeIP, кэш и проверка ответов',
    subtitleEn: 'Resolvers, DNS speed test, FakeIP, caching and verification',
  },
  network: {
    id: 'network',
    navKey: 'settings:network',
    titleRu: 'Сеть и TUN',
    titleEn: 'Network & TUN',
    subtitleRu: 'Режим перехвата TProxy/eBPF/TUN, IPv6, интерфейсы и отказоустойчивость WAN',
    subtitleEn: 'TProxy/eBPF/TUN interception, IPv6, interfaces and WAN failover',
  },
  services: {
    id: 'services',
    navKey: 'settings:services',
    titleRu: 'Сервисы и порты',
    titleEn: 'Services & Ports',
    subtitleRu: 'YACD, QUIC/P2P, Desync, сопутствующие службы и Smart Detect',
    subtitleEn: 'YACD, QUIC/P2P, Desync, companion services and Smart Detect',
  },
  updates: {
    id: 'updates',
    navKey: 'settings:updates',
    titleRu: 'Обновления и списки',
    titleEn: 'Lists & Presets',
    subtitleRu: 'Канал обновлений, расписание списков, автообновление и прокси-загрузка',
    subtitleEn: 'Update channel, ruleset schedule, auto-updates and proxy downloads',
  },
  ai: {
    id: 'ai',
    navKey: 'settings:ai',
    titleRu: 'ИИ и Watchdog',
    titleEn: 'AI & Watchdog',
    subtitleRu: 'Фоновый сторож, самовосстановление, метрики и LLM-диагностика',
    subtitleEn: 'Watchdog, self-healing, health metrics and LLM diagnostics',
  },
  advanced: {
    id: 'advanced',
    navKey: 'settings:advanced',
    titleRu: 'Расширенные настройки',
    titleEn: 'Advanced Settings',
    subtitleRu: 'Снимки, пакет восстановления, WebRTC, логирование и оверлей ядра',
    subtitleEn: 'Snapshots, recovery bundle, WebRTC, logging and core overlay',
  },
};
