export type CatalogWidgetId =
  | 'kpi'
  | 'traffic_chart'
  | 'system_status'
  | 'router_services'
  | 'inbounds'
  | 'adblock'
  | 'active_clients'
  | 'routing_sections';

export type CatalogPresetId =
  | 'standard'
  | 'command_center'
  | 'noc_analytics'
  | 'bento_cards'
  | 'minimal_zen'
  | 'custom';

export interface CatalogWidgetPlacement {
  id: CatalogWidgetId;
  enabled: boolean;
  width: 'full' | 'half';
  view?: string;
}

export interface WidgetViewMeta {
  id: string;
  ru: string;
  en: string;
  descRu: string;
  descEn: string;
}

export interface WidgetCatalogMeta {
  id: CatalogWidgetId;
  ru: string;
  en: string;
  descRu: string;
  descEn: string;
  views: ReadonlyArray<WidgetViewMeta>;
}

export interface PresetCatalogMeta {
  id: Exclude<CatalogPresetId, 'custom'>;
  badgeRu: string;
  badgeEn: string;
  ru: string;
  en: string;
  descRu: string;
  descEn: string;
  widgets: CatalogWidgetPlacement[];
}

type RawView = readonly [string, string, string, string, string];
type RawWidget = readonly [CatalogWidgetId, string, string, string, string, readonly RawView[]];
type RawPreset = readonly [
  Exclude<CatalogPresetId, 'custom'>,
  string,
  string,
  string,
  string,
  string,
  string,
  readonly (readonly [CatalogWidgetId, 0 | 1, 'f' | 'h', string])[],
];

const RAW_META: readonly RawWidget[] = [
  [
    'kpi',
    'Сводные метрики (KPI)',
    'Summary Metrics (KPI)',
    'Клиенты, активные секции, общий трафик и средняя задержка',
    'Clients, active sections, total traffic and latency',
    [
      ['cards', 'Карточки со спарклайнами', 'Sparkline Cards', '4 карточки со спарклайнами и бейджами', '4 cards with sparklines and badges'],
      ['compact_strip', 'Компактная лента (1 строка)', 'Compact Strip (1 Row)', 'Узкая панель показателей', 'Slim metrics bar'],
      ['stat_pills', 'Крупные плашки-индикаторы', 'Large Stat Tiles', 'Цифровые плитки скорости и пинга', 'Digital speed and ping tiles'],
      ['glass_telemetry', 'Телеметрические капсулы', 'Telemetry Capsules', 'Капсулы со шкалами и пульсом', 'Capsules with bars and pulse'],
      ['minimal_counters', 'Строгая типографика', 'Minimal Counters', 'Крупные числа с разделителями', 'Large numbers with dividers'],
    ],
  ],
  [
    'routing_sections',
    'Секции маршрутизации',
    'Routing Sections',
    'Правила, протоколы, серверы и задержка',
    'Rules, protocols, servers and ping',
    [
      ['rows', 'Выровненные строки (Таблица)', 'Aligned Rows (Table)', 'Строки с бейджами протоколов', 'Rows with protocol badges'],
      ['cards_grid', 'Сетка карточек (Bento 2–3 в ряд)', 'Cards Grid (Bento 2–3 per row)', 'Карточки с сервером и трафиком', 'Cards with node and traffic'],
      ['compact_tiles', 'Компактные мини-плитки', 'Compact Mini-Tiles', 'Плотные плитки 3–4 в ряд', 'Dense 3–4 col tiles'],
      ['protocol_matrix', 'Матрица протоколов (2 в ряд)', 'Protocol Matrix (2-Col)', '2 колонки: узел и задержка', '2-col matrix: node and ping'],
    ],
  ],
  [
    'traffic_chart',
    'Монитор трафика реального времени',
    'Real-Time Traffic Monitor',
    'Скорость загрузки и отдачи',
    'Live download and upload speed',
    [
      ['area', 'Волновой график (Area SVG)', 'Wave Chart (Area SVG)', 'Двухканальные кривые с заливкой', 'Dual-channel area curves'],
      ['bars', 'Столбчатый спектр (Гистограмма)', 'Bar Spectrum (Histogram)', 'Столбики скорости с пиками', 'Speed bars with peaks'],
      ['gauges', 'Спидометры и шкалы нагрузки', 'Speed Gauges & Load Bars', 'Шкалы Downlink / Uplink', 'Downlink / Uplink bars'],
      ['dual_telemetry', 'Цифровые табло RX / TX', 'Digital RX / TX Readouts', 'Два табло RX/TX со спарклайном', 'Dual RX/TX readouts'],
    ],
  ],
  [
    'system_status',
    'Маршрутизация и система',
    'Routing & System Status',
    'Режим TProxy, Lite и счётчики ядра',
    'TProxy mode, Lite and counters',
    [
      ['card', 'Классическая карточка', 'Classic Card', 'Список параметров и эко-режима', 'Parameters and eco toggle'],
      ['tiles', 'Плитки параметров 2×2', '2×2 Parameter Tiles', 'Режим, Lite, соединения, клиенты', 'Mode, Lite, conns, clients'],
      ['banner', 'Горизонтальный баннер', 'Horizontal Banner', 'Строка статуса и Lite', 'Status row with Lite'],
      ['cockpit_hud', 'Приборная панель (HUD)', 'Cockpit HUD', 'Телеметрия режима и нагрузки', 'Mode and load HUD'],
    ],
  ],
  [
    'router_services',
    'Службы роутера',
    'Router Services',
    'Статус Tachyon, Tachyon Core и Dnsmasq',
    'Tachyon, Tachyon Core and Dnsmasq status',
    [
      ['strip', 'Горизонтальная лента', 'Horizontal Strip', 'Лента служб с RAM и аптаймом', 'Strip with RAM and uptime'],
      ['cards', 'Карточки служб', 'Service Cards', 'Мини-карточки служб', 'Per-service cards'],
      ['minimal', 'Мини-пилюли с огоньком', 'Minimal LED Pills', 'Теги со статус-индикатором', 'Tags with LED dot'],
      ['resource_bars', 'Плитки ресурсов (RAM)', 'Resource Bars (RAM)', 'Шкалы памяти служб', 'Service RAM bars'],
    ],
  ],
  [
    'active_clients',
    'Активные клиенты и домены',
    'Active Clients & Domains',
    'Устройства LAN, трафик и топ доменов',
    'LAN devices, traffic and top domains',
    [
      ['collapsible', 'Сворачиваемый список', 'Collapsible List', 'Раскрывается по клику', 'Expands on click'],
      ['expanded', 'Всегда развёрнутая таблица', 'Always Expanded Table', 'Открытый список клиентов', 'Open client table'],
      ['domains_focus', 'Витрина доменов + чипы клиентов', 'Top Domains + Client Chips', 'Топ доменов и чипы устройств', 'Top domains and device chips'],
      ['client_cards', 'Карточки устройств (Сетка)', 'Device Cards Grid', 'Сетка устройств и сессий', 'Grid of devices and sessions'],
    ],
  ],
  [
    'inbounds',
    'Входящие серверы (Inbounds)',
    'Inbound Servers',
    'Серверы на роутере',
    'Self-hosted router servers',
    [
      ['collapsible', 'Сворачиваемая панель', 'Collapsible Panel', 'Список серверов по клику', 'Expandable server list'],
      ['expanded_cards', 'Развёрнутые карточки серверов', 'Expanded Server Cards', 'Сетка карточек и QR', 'Server cards and QR'],
      ['compact_chips', 'Компактные чипы портов', 'Compact Port Chips', 'Чипы портов и клиентов', 'Port and client chips'],
      ['port_matrix', 'Таблица портов и протоколов', 'Port & Protocol Matrix', 'Таблица портов и пиров', 'Ports and peers table'],
    ],
  ],
  [
    'adblock',
    'Блокировка рекламы (Adblock)',
    'Adblock & DNS Filter',
    'Заблокированные DNS-запросы',
    'Blocked DNS counters',
    [
      ['compact_bar', 'Лаконичная сводка', 'Laconic Summary', 'Счётчики и топ домен', 'Counters and top domain'],
      ['top_domains', 'Топ доменов', 'Top Domains', 'Список доменов со шкалами', 'Domains with bars'],
      ['clients_focus', 'По устройствам', 'By Devices', 'Топ устройств по блокировкам', 'Top devices by blocks'],
      ['minimal_pill', 'Минималистичная плашка', 'Minimal Strip', 'Узкая карточка со счётчиком', 'Slim counter strip'],
    ],
  ],
];

const RAW_PRESETS: readonly RawPreset[] = [
  [
    'standard',
    'По умолчанию',
    'Default',
    'Классический (Стандартный)',
    'Classic Standard',
    'Карточки KPI сверху, график + система в 2 колонки, службы, серверы, клиенты и секции',
    'KPI cards on top, chart + system side-by-side, services, inbounds, clients and sections',
    [
      ['kpi', 1, 'f', 'cards'],
      ['traffic_chart', 1, 'h', 'area'],
      ['system_status', 1, 'h', 'card'],
      ['router_services', 1, 'f', 'strip'],
      ['inbounds', 1, 'f', 'collapsible'],
      ['adblock', 1, 'f', 'compact_bar'],
      ['active_clients', 1, 'f', 'collapsible'],
      ['routing_sections', 1, 'f', 'rows'],
    ],
  ],
  [
    'command_center',
    'Маршруты',
    'Routing',
    'Центр управления',
    'Command Center',
    'Секции маршрутизации сверху, узкая лента KPI, шкалы и плитки системы 2×2',
    'Routing sections first, slim KPI strip, speed gauges and 2×2 system tiles',
    [
      ['routing_sections', 1, 'f', 'rows'],
      ['kpi', 1, 'f', 'compact_strip'],
      ['traffic_chart', 1, 'h', 'gauges'],
      ['system_status', 1, 'h', 'tiles'],
      ['router_services', 1, 'f', 'minimal'],
      ['adblock', 1, 'h', 'compact_bar'],
      ['inbounds', 1, 'h', 'compact_chips'],
      ['active_clients', 1, 'f', 'collapsible'],
    ],
  ],
  [
    'noc_analytics',
    'Трафик и NOC',
    'NOC Monitor',
    'Аналитика и трафик',
    'NOC & Traffic Analytics',
    'Капсулы KPI, широкий спектр трафика, карточки устройств и шкалы ресурсов служб',
    'Telemetry KPI capsules, wide bar spectrum, device cards and service resource bars',
    [
      ['kpi', 1, 'f', 'glass_telemetry'],
      ['traffic_chart', 1, 'f', 'bars'],
      ['active_clients', 1, 'h', 'client_cards'],
      ['router_services', 1, 'h', 'resource_bars'],
      ['routing_sections', 1, 'f', 'protocol_matrix'],
      ['system_status', 1, 'h', 'cockpit_hud'],
      ['adblock', 1, 'h', 'top_domains'],
      ['inbounds', 1, 'f', 'port_matrix'],
    ],
  ],
  [
    'bento_cards',
    'Модульный',
    'Bento Grid',
    'Плиточный Bento',
    'Bento Cards Grid',
    'Bento-карточки секций, цифровые табло трафика, витрина доменов и плитки 2×2',
    'Bento section cards, digital traffic readouts, top domains and 2×2 system tiles',
    [
      ['routing_sections', 1, 'f', 'cards_grid'],
      ['kpi', 1, 'f', 'stat_pills'],
      ['traffic_chart', 1, 'h', 'dual_telemetry'],
      ['system_status', 1, 'h', 'tiles'],
      ['router_services', 1, 'h', 'cards'],
      ['adblock', 1, 'h', 'top_domains'],
      ['active_clients', 1, 'h', 'domains_focus'],
      ['inbounds', 1, 'h', 'expanded_cards'],
    ],
  ],
  [
    'minimal_zen',
    'Лаконичный',
    'Minimal',
    'Минимализм',
    'Minimal Zen',
    'Только главное на одном экране: счётчики KPI, мини-плитки секций и статус служб',
    'Clean KPI counters, section mini-tiles and LED service pills on one screen',
    [
      ['kpi', 1, 'f', 'minimal_counters'],
      ['routing_sections', 1, 'f', 'compact_tiles'],
      ['system_status', 1, 'h', 'banner'],
      ['router_services', 1, 'h', 'minimal'],
      ['adblock', 1, 'f', 'minimal_pill'],
      ['traffic_chart', 0, 'h', 'gauges'],
      ['active_clients', 0, 'f', 'collapsible'],
      ['inbounds', 0, 'f', 'compact_chips'],
    ],
  ],
];

export const DASHBOARD_WIDGET_META: readonly WidgetCatalogMeta[] = RAW_META.map(
  ([id, ru, en, descRu, descEn, views]) => ({
    id,
    ru,
    en,
    descRu,
    descEn,
    views: views.map(([vid, vru, ven, vdru, vden]) => ({
      id: vid,
      ru: vru,
      en: ven,
      descRu: vdru,
      descEn: vden,
    })),
  }),
);

export const DASHBOARD_PRESETS: ReadonlyArray<PresetCatalogMeta> = RAW_PRESETS.map(
  ([id, badgeRu, badgeEn, ru, en, descRu, descEn, list]) => ({
    id,
    badgeRu,
    badgeEn,
    ru,
    en,
    descRu,
    descEn,
    widgets: list.map(([wid, on, w, view]) => ({
      id: wid,
      enabled: on === 1,
      width: w === 'h' ? 'half' : 'full',
      view,
    })),
  }),
);

export function computeAutoFullWidgetIds(
  widgets: readonly CatalogWidgetPlacement[],
): Set<CatalogWidgetId> {
  const autoFull = new Set<CatalogWidgetId>();
  const enabledList = widgets.filter((w) => w.enabled);
  let i = 0;
  while (i < enabledList.length) {
    const cur = enabledList[i];
    if (cur.width === 'half') {
      const next = enabledList[i + 1];
      if (next && next.width === 'half') {
        i += 2;
        continue;
      }
      autoFull.add(cur.id);
    }
    i += 1;
  }
  return autoFull;
}
