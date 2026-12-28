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
    'Clients, active sections, total traffic and average latency',
    [
      ['cards', 'Карточки', 'Cards', '4 карточки с мини-графиками динамики и бейджами', '4 cards with trend sparklines and status badges'],
      ['compact_strip', 'Лента', 'Strip', 'Единая узкая панель показателей без спарклайнов', 'Single slim horizontal bar with key metrics'],
      ['stat_pills', 'Плитки', 'Tiles', 'Контрастные цифровые плитки со скоростью и пингом', 'High-contrast digital tiles for speed and latency'],
      ['glass_telemetry', 'Капсулы', 'Capsules', 'Капсулы со шкалами заполнения и индикаторами пульса', 'Capsules with progress bars and pulse indicators'],
      ['minimal_counters', 'Счётчики', 'Counters', 'Чистые крупные числа с тонкими разделителями', 'Clean large numbers with subtle dividers'],
    ],
  ],
  [
    'routing_sections',
    'Секции маршрутизации',
    'Routing Sections',
    'Секции правил, протоколы, серверы и задержка',
    'Routing sections, protocols, servers and ping',
    [
      ['rows', 'Строки', 'Rows', 'Выровненные строки с аккордеоном и бейджами', 'Aligned rows with inline accordion and badges'],
      ['cards_grid', 'Bento', 'Cards Grid', 'Плиточные карточки с сервером, селектором и трафиком', 'Bento cards with server, selector and traffic'],
      ['compact_tiles', 'Плитки', 'Tiles', 'Плотные мини-плитки для быстрого обзора', 'Dense mini-tiles for quick status and click'],
      ['protocol_matrix', 'Матрица', 'Matrix', 'Таблица секций с акцентом на протокол и пинг', 'Structured matrix focused on protocol and ping'],
    ],
  ],
  [
    'traffic_chart',
    'Монитор трафика',
    'Traffic Monitor',
    'Динамика скорости входящего и исходящего потока',
    'Real-time download and upload throughput',
    [
      ['area', 'Area', 'Area', 'Плавные двухканальные кривые загрузки и отдачи', 'Smooth dual-channel curves with fill'],
      ['bars', 'Бары', 'Bars', 'Вертикальные столбики истории с пиками', 'Vertical speed bars with peak markers'],
      ['gauges', 'Шкалы', 'Gauges', 'Шкалы текущей и пиковой скорости Down/Up', 'Current and peak speed gauges'],
      ['dual_telemetry', 'Табло', 'Dual', 'Два крупных табло приёма и отдачи со спарклайном', 'Two large readouts with mini sparkline'],
    ],
  ],
  [
    'system_status',
    'Маршрутизация и система',
    'Routing & System',
    'Режим ядра, сценарии, нагрузка CPU и точка выхода',
    'Core mode, profiles, CPU load and exit country',
    [
      ['card', 'Карточка', 'Card', 'Сводная карточка статуса с быстрым переключением', 'Summary card with quick mode switching'],
      ['tiles', '2×2', '2×2', 'Плитки режима, Lite, соединений и клиентов', 'Tiles for mode, Lite, conns and clients'],
      ['banner', 'Баннер', 'Banner', 'Компактная строка статуса системы', 'Compact single-row status banner'],
      ['cockpit_hud', 'HUD', 'HUD', 'Телеметрическая панель ядра с индикаторами', 'Core telemetry HUD strip'],
    ],
  ],
  [
    'router_services',
    'Службы роутера',
    'Router Services',
    'Статус процессов Tachyon, Tachyon Core и Dnsmasq',
    'Status of Tachyon, Tachyon Core and Dnsmasq processes',
    [
      ['strip', 'Лента', 'Strip', 'Компактная лента служб с памятью и аптаймом', 'Compact service strip with RAM and uptime'],
      ['cards', 'Карточки', 'Cards', 'Отдельные мини-карточки для каждой службы', 'Individual cards per service with RAM'],
      ['minimal', 'LED', 'LED', 'Лаконичные теги служб со статус-индикатором', 'Minimal service pills with status LED'],
      ['resource_bars', 'RAM', 'RAM', 'Шкалы потребления памяти и нагрузки', 'Memory and resource usage bars'],
    ],
  ],
  [
    'active_clients',
    'Активные клиенты',
    'Active Clients',
    'Устройства локальной сети, соединения и топ доменов',
    'LAN devices, connections and top domains',
    [
      ['collapsible', 'Список', 'List', 'Компактная шапка со списком по клику', 'Compact header expanding client list'],
      ['expanded', 'Таблица', 'Table', 'Постоянно открытый список клиентов и трафика', 'Always-open table of clients and traffic'],
      ['domains_focus', 'Домены', 'Domains', 'Фокус на самых активных доменах', 'Focus on top active domains'],
      ['client_cards', 'Карточки', 'Cards', 'Плитки устройств с трафиком и сессиями', 'Device cards with traffic and sessions'],
    ],
  ],
  [
    'inbounds',
    'Входящие серверы',
    'Inbound Servers',
    'Собственные прокси/VPN-серверы на роутере',
    'Hosted proxy/VPN inbound servers on router',
    [
      ['collapsible', 'Панель', 'Panel', 'Сводная шапка со списком серверов по клику', 'Summary header with collapsible server grid'],
      ['expanded_cards', 'Карточки', 'Cards', 'Всегда открытая сетка карточек и QR-ссылок', 'Always-open grid of server cards and QR'],
      ['compact_chips', 'Чипы', 'Chips', 'Компактные чипы портов и статусов', 'Compact port and status chips'],
      ['port_matrix', 'Матрица', 'Matrix', 'Таблица серверов, портов и соединений', 'Structured table of servers and ports'],
    ],
  ],
  [
    'adblock',
    'Блокировка рекламы',
    'Adblock',
    'Счётчик заблокированных DNS-запросов, топ доменов и устройств',
    'Blocked DNS counters, top domains and devices',
    [
      ['compact_bar', 'Сводка', 'Compact', 'Счётчики за период и самый частый домен', 'Period counters and top blocked domain'],
      ['top_domains', 'Домены', 'Domains', 'Список топ заблокированных доменов со шкалами', 'Top blocked domains with bars'],
      ['clients_focus', 'Устройства', 'Devices', 'Топ устройств сети по числу блокировок', 'Top network devices by blocked count'],
      ['minimal_pill', 'Плашка', 'Minimal', 'Узкая карточка с главным счётчиком и топом', 'Slim card with main counter and top domain'],
    ],
  ],
];

const RAW_PRESETS: readonly RawPreset[] = [
  [
    'standard',
    'По умолчанию',
    'Default',
    'Классический',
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
