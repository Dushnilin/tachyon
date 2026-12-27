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

export interface WidgetCatalogMeta {
  id: CatalogWidgetId;
  ru: string;
  en: string;
  views: ReadonlyArray<{ id: string; ru: string; en: string }>;
}

const RAW_META: readonly (readonly [CatalogWidgetId, string, string, readonly (readonly [string, string, string])[]])[] = [
  ['kpi', 'Сводные метрики (KPI)', 'KPI Metrics', [
    ['cards', 'Карточки', 'Cards'], ['compact_strip', 'Лента', 'Strip'],
    ['stat_pills', 'Плитки', 'Pills'], ['glass_telemetry', 'Капсулы', 'Capsules'],
    ['minimal_counters', 'Счётчики', 'Counters'],
  ]],
  ['routing_sections', 'Секции маршрутизации', 'Routing Sections', [
    ['rows', 'Строки', 'Rows'], ['cards_grid', 'Bento', 'Cards Grid'],
    ['compact_tiles', 'Плитки', 'Tiles'], ['protocol_matrix', 'Матрица', 'Matrix'],
  ]],
  ['traffic_chart', 'Монитор трафика', 'Traffic', [
    ['area', 'Area', 'Area'], ['bars', 'Бары', 'Bars'],
    ['gauges', 'Шкалы', 'Gauges'], ['dual_telemetry', 'Табло', 'Dual'],
  ]],
  ['system_status', 'Сводка системы', 'System', [
    ['card', 'Карточка', 'Card'], ['tiles', '2×2', '2×2'],
    ['banner', 'Баннер', 'Banner'], ['cockpit_hud', 'HUD', 'HUD'],
  ]],
  ['router_services', 'Службы роутера', 'Services', [
    ['strip', 'Лента', 'Strip'], ['cards', 'Карточки', 'Cards'],
    ['minimal', 'LED', 'LED'], ['resource_bars', 'RAM', 'RAM'],
  ]],
  ['active_clients', 'Активные клиенты', 'Clients', [
    ['collapsible', 'Список', 'List'], ['expanded', 'Таблица', 'Table'],
    ['domains_focus', 'Домены', 'Domains'], ['client_cards', 'Карточки', 'Cards'],
  ]],
  ['inbounds', 'Входящие серверы', 'Inbounds', [
    ['collapsible', 'Панель', 'Panel'], ['expanded_cards', 'Карточки', 'Cards'],
    ['compact_chips', 'Чипы', 'Chips'], ['port_matrix', 'Матрица', 'Matrix'],
  ]],
  ['adblock', 'Блокировка рекламы', 'Adblock', [
    ['compact_bar', 'Сводка', 'Compact'], ['top_domains', 'Домены', 'Domains'],
    ['clients_focus', 'Устройства', 'Devices'], ['minimal_pill', 'Плашка', 'Minimal'],
  ]],
];

const RAW_PRESETS: readonly (readonly [Exclude<CatalogPresetId, 'custom'>, string, string, readonly (readonly [CatalogWidgetId, 0 | 1, 'f' | 'h', string])[]])[] = [
  ['standard', 'Классический', 'Standard', [
    ['kpi', 1, 'f', 'cards'], ['traffic_chart', 1, 'h', 'area'],
    ['system_status', 1, 'h', 'card'], ['router_services', 1, 'f', 'strip'],
    ['inbounds', 1, 'f', 'collapsible'], ['adblock', 1, 'f', 'compact_bar'],
    ['active_clients', 1, 'f', 'collapsible'], ['routing_sections', 1, 'f', 'rows'],
  ]],
  ['command_center', 'Центр управления', 'Command Center', [
    ['routing_sections', 1, 'f', 'rows'], ['kpi', 1, 'f', 'compact_strip'],
    ['traffic_chart', 1, 'h', 'gauges'], ['system_status', 1, 'h', 'tiles'],
    ['router_services', 1, 'f', 'minimal'], ['adblock', 1, 'h', 'compact_bar'],
    ['inbounds', 1, 'h', 'compact_chips'], ['active_clients', 1, 'f', 'collapsible'],
  ]],
  ['noc_analytics', 'Аналитика и трафик', 'NOC Analytics', [
    ['kpi', 1, 'f', 'glass_telemetry'], ['traffic_chart', 1, 'f', 'bars'],
    ['active_clients', 1, 'h', 'client_cards'], ['router_services', 1, 'h', 'resource_bars'],
    ['routing_sections', 1, 'f', 'protocol_matrix'], ['system_status', 1, 'h', 'cockpit_hud'],
    ['adblock', 1, 'h', 'top_domains'], ['inbounds', 1, 'f', 'port_matrix'],
  ]],
  ['bento_cards', 'Плиточный Bento', 'Bento Cards', [
    ['routing_sections', 1, 'f', 'cards_grid'], ['kpi', 1, 'f', 'stat_pills'],
    ['traffic_chart', 1, 'h', 'dual_telemetry'], ['system_status', 1, 'h', 'tiles'],
    ['router_services', 1, 'h', 'cards'], ['adblock', 1, 'h', 'top_domains'],
    ['active_clients', 1, 'h', 'domains_focus'], ['inbounds', 1, 'h', 'expanded_cards'],
  ]],
  ['minimal_zen', 'Минимализм', 'Minimal Zen', [
    ['kpi', 1, 'f', 'minimal_counters'], ['routing_sections', 1, 'f', 'compact_tiles'],
    ['system_status', 1, 'h', 'banner'], ['router_services', 1, 'h', 'minimal'],
    ['adblock', 1, 'f', 'minimal_pill'], ['traffic_chart', 0, 'h', 'gauges'],
    ['active_clients', 0, 'f', 'collapsible'], ['inbounds', 0, 'f', 'compact_chips'],
  ]],
];

export const DASHBOARD_WIDGET_META: readonly WidgetCatalogMeta[] = RAW_META.map(
  ([id, ru, en, views]) => ({
    id,
    ru,
    en,
    views: views.map(([vid, vru, ven]) => ({ id: vid, ru: vru, en: ven })),
  }),
);

export const DASHBOARD_PRESETS: ReadonlyArray<{
  id: Exclude<CatalogPresetId, 'custom'>;
  ru: string;
  en: string;
  widgets: CatalogWidgetPlacement[];
}> = RAW_PRESETS.map(([id, ru, en, list]) => ({
  id,
  ru,
  en,
  widgets: list.map(([wid, on, w, view]) => ({
    id: wid,
    enabled: on === 1,
    width: w === 'h' ? 'half' : 'full',
    view,
  })),
}));
