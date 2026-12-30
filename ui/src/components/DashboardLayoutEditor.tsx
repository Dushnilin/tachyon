import { useState } from 'preact/hooks';
import {
  IconActivity,
  IconCheck,
  IconCircleSlash,
  IconGlobe,
  IconLayout,
  IconPlus,
  IconRoute,
  IconServer,
  IconShield,
  IconSliders,
  IconSparkles,
  IconUsers,
  IconZap,
} from './Icons';
import { Switch } from './Switch';
import {
  loadSectionTypeFilter,
  saveSectionTypeFilter,
  type DashboardSectionTypeFilter,
} from '../features/dashboard/helpers';
import {
  DASHBOARD_PRESETS,
  DASHBOARD_WIDGET_META,
  computeAutoFullWidgetIds,
  type CatalogPresetId,
  type CatalogWidgetPlacement,
} from '../helpers/dashboardCatalog';
import { tr } from '../i18n';

export interface DashboardLayoutEditorProps {
  preset: string;
  widgets: CatalogWidgetPlacement[];
  autoFullIds?: Set<string>;
  presetAttr?: 'settings' | 'modal';
  sectionTypes?: DashboardSectionTypeFilter;
  onPickPreset: (presetId: Exclude<CatalogPresetId, 'custom'>) => void;
  onUpdateWidget: (idx: number, patch: Partial<CatalogWidgetPlacement>) => void;
  onMoveWidget: (idx: number, dir: -1 | 1) => void;
  onReorderWidget?: (fromIdx: number, toIdx: number) => void;
  onChangeSectionTypes?: (next: DashboardSectionTypeFilter) => void;
}

const SECTION_TYPE_DEFS: ReadonlyArray<{
  id: keyof DashboardSectionTypeFilter;
  titleRu: string;
  titleEn: string;
  descRu: string;
  descEn: string;
}> = [
  {
    id: 'proxy',
    titleRu: 'Прокси и туннели',
    titleEn: 'Proxy & Tunnels',
    descRu: 'Маршруты через внешние прокси-серверы: VLESS, Trojan, Shadowsocks, WireGuard, Hysteria2 и др.',
    descEn: 'Outbound proxy routes: VLESS, Trojan, Shadowsocks, WireGuard, Hysteria2, etc.',
  },
  {
    id: 'dpi',
    titleRu: 'Десинхронизация пакетов (Desync)',
    titleEn: 'Packet Desync (Desync)',
    descRu: 'Секции десинхронизации пакетов в ядре Tachyon Core (Desync).',
    descEn: 'Native packet desync sections in Tachyon Core (Desync).',
  },
  {
    id: 'dns',
    titleRu: 'Маршрутизация DNS',
    titleEn: 'DNS Routing',
    descRu: 'Направленные DNS-серверы и DoH/DoT резолверы (например, YandexDns, dns-ai).',
    descEn: 'Targeted upstream DNS servers and DoH/DoT resolvers.',
  },
  {
    id: 'direct',
    titleRu: 'Прямой выход мимо прокси (WAN / Bypass)',
    titleEn: 'Direct WAN Bypass',
    descRu: 'Секции прямого выхода в интернет без проксирования (ByPass, direct, WAN).',
    descEn: 'Sections routed directly via WAN without proxy (ByPass, direct, WAN).',
  },
  {
    id: 'block',
    titleRu: 'Блокировка трафика (Reject)',
    titleEn: 'Traffic Block (Reject)',
    descRu: 'Секции отклонения нежелательного трафика и правил блокировки.',
    descEn: 'Sections that reject matching traffic and filtering rules.',
  },
];

function renderPresetIcon(id: string) {
  switch (id) {
    case 'standard':
      return <IconLayout size={15} />;
    case 'command_center':
      return <IconRoute size={15} />;
    case 'noc_analytics':
      return <IconActivity size={15} />;
    case 'bento_cards':
      return <IconZap size={15} />;
    case 'minimal_zen':
      return <IconSparkles size={15} />;
    default:
      return <IconSliders size={15} />;
  }
}

function renderWidgetIcon(id: string) {
  switch (id) {
    case 'kpi':
      return <IconActivity size={15} />;
    case 'routing_sections':
      return <IconRoute size={15} />;
    case 'traffic_chart':
      return <IconZap size={15} />;
    case 'system_status':
      return <IconSliders size={15} />;
    case 'router_services':
      return <IconServer size={15} />;
    case 'active_clients':
      return <IconUsers size={15} />;
    case 'inbounds':
      return <IconShield size={15} />;
    case 'adblock':
      return <IconCircleSlash size={15} />;
    default:
      return <IconLayout size={15} />;
  }
}

function GripDotsIcon() {
  return (
    <svg width={10} height={14} viewBox="0 0 10 14" fill="currentColor" aria-hidden="true">
      <circle cx="2.5" cy="2.5" r="1.2" />
      <circle cx="7.5" cy="2.5" r="1.2" />
      <circle cx="2.5" cy="7" r="1.2" />
      <circle cx="7.5" cy="7" r="1.2" />
      <circle cx="2.5" cy="11.5" r="1.2" />
      <circle cx="7.5" cy="11.5" r="1.2" />
    </svg>
  );
}

  const renderPresetMiniPreview = (presetWidgets: readonly CatalogWidgetPlacement[]) => {
    const enabled = presetWidgets.filter((w) => w.enabled).slice(0, 6);
    const autoFull = computeAutoFullWidgetIds(presetWidgets);
    return (
      <div class="tachyon-dash-preset-card__preview" aria-hidden="true">
        {enabled.map((w) => (
          <span
            key={w.id}
            class={`tachyon-dash-preset-card__preview-block ${
              w.width === 'half' && !autoFull.has(w.id) ? 'is-half' : 'is-full'
            }`}
          />
        ))}
      </div>
    );
  };

const MINI_RECTS: Record<string, readonly (readonly [number, number, number, number, number])[]> = {
  grid4: [
    [0.5, 1, 2.5, 8, 0.6],
    [4, 1, 2.5, 8, 0.6],
    [7.5, 1, 2.5, 8, 0.6],
    [11, 1, 2.5, 8, 0.6],
  ],
  strip: [
    [0.5, 3, 3.6, 4, 0.8],
    [5.2, 3, 3.6, 4, 0.8],
    [9.9, 3, 3.6, 4, 0.8],
  ],
  rows: [
    [0.5, 0.8, 13, 2, 0.6],
    [0.5, 4, 13, 2, 0.6],
    [0.5, 7.2, 13, 2, 0.6],
  ],
  bars: [
    [0.5, 5.5, 2.5, 3.8, 0.6],
    [4, 2, 2.5, 7.3, 0.6],
    [7.5, 4, 2.5, 5.3, 0.6],
    [11, 0.7, 2.5, 8.6, 0.6],
  ],
  gauges: [
    [0.5, 1, 13, 3.2, 0.8],
    [0.5, 5.8, 13, 3.2, 0.8],
  ],
  bento: [
    [0.5, 0.8, 5.8, 3.6, 0.7],
    [7.7, 0.8, 5.8, 3.6, 0.7],
    [0.5, 5.6, 5.8, 3.6, 0.7],
    [7.7, 5.6, 5.8, 3.6, 0.7],
  ],
};

function schematicKind(viewId: string): string {
  if (/^(cards|stat_pills|glass_telemetry|client_cards)$/.test(viewId)) return 'grid4';
  if (/^(compact_strip|minimal_counters|strip|minimal|banner|compact_chips)$/.test(viewId)) return 'strip';
  if (/^(rows|collapsible|expanded|port_matrix)$/.test(viewId)) return 'rows';
  if (/^(bars|resource_bars)$/.test(viewId)) return 'bars';
  if (/^(gauges|dual_telemetry|cockpit_hud)$/.test(viewId)) return 'gauges';
  if (/^(tiles|cards_grid|compact_tiles|protocol_matrix|expanded_cards)$/.test(viewId)) return 'bento';
  return 'wave';
}

function renderViewMiniSchematic(viewId: string) {
  const rects = MINI_RECTS[schematicKind(viewId)];
  return (
    <svg
      class="tachyon-view-mini-schematic"
      width="14"
      height="10"
      viewBox="0 0 14 10"
      fill="currentColor"
      aria-hidden="true"
    >
      {rects ? (
        rects.map(([x, y, w, h, r], i) => <rect key={i} x={x} y={y} width={w} height={h} rx={r} />)
      ) : (
        <path d="M0.5 8Q3.8 1.5 7 5T13.5 2V9.2H.5Z" />
      )}
    </svg>
  );
}

export function DashboardLayoutEditor({
  preset,
  widgets,
  autoFullIds: providedAutoFullIds,
  presetAttr = 'settings',
  sectionTypes: controlledSectionTypes,
  onPickPreset,
  onUpdateWidget,
  onMoveWidget,
  onReorderWidget,
  onChangeSectionTypes,
}: DashboardLayoutEditorProps) {
  const [draggedIdx, setDraggedIdx] = useState<number | null>(null);
  const [dragOverIdx, setDragOverIdx] = useState<number | null>(null);
  const [localSectionTypes, setLocalSectionTypes] = useState<DashboardSectionTypeFilter>(() =>
    loadSectionTypeFilter(),
  );
  const activeSectionTypes = controlledSectionTypes ?? localSectionTypes;
  const showSectionTypesBlock =
    controlledSectionTypes !== undefined ||
    onChangeSectionTypes !== undefined ||
    presetAttr === 'modal';

  const toggleSectionType = (id: keyof DashboardSectionTypeFilter) => {
    const next = { ...activeSectionTypes, [id]: !activeSectionTypes[id] };
    setLocalSectionTypes(next);
    saveSectionTypeFilter(next);
    onChangeSectionTypes?.(next);
  };

  const autoFullIds = providedAutoFullIds ?? computeAutoFullWidgetIds(widgets);
  const movePrevLabel = tr('Выше', 'Move up');
  const moveNextLabel = tr('Ниже', 'Move down');

  const applyReorder = (fromIdx: number, toIdx: number) => {
    if (
      !Number.isFinite(fromIdx) ||
      fromIdx < 0 ||
      fromIdx >= widgets.length ||
      fromIdx === toIdx
    ) {
      return;
    }
    if (onReorderWidget) {
      onReorderWidget(fromIdx, toIdx);
      return;
    }
    const step: -1 | 1 = toIdx > fromIdx ? 1 : -1;
    for (let cur = fromIdx; cur !== toIdx; cur += step) {
      onMoveWidget(cur, step);
    }
  };

  const renderSlotCard = (w: CatalogWidgetPlacement, idx: number) => {
    const meta = DASHBOARD_WIDGET_META.find((m) => m.id === w.id);
    if (!meta) return null;
    const isHalf = w.width === 'half';
    const isAutoFull = autoFullIds.has(w.id);
    const activeViewId = w.view ?? meta.views[0]?.id ?? '';
    const activeViewObj = meta.views.find((v) => v.id === activeViewId) ?? meta.views[0];
    const spanBadgeText = !w.enabled
      ? tr('Скрыт', 'Hidden')
      : isAutoFull
        ? tr('50% → Авто 100%', '50% → Auto 100%')
        : isHalf
          ? tr('1/2 колонки (50%)', '1/2 column (50%)')
          : tr('Во всю ширину (100%)', 'Full width (100%)');

    const slotClass = [
      'tachyon-visual-slot-card',
      isHalf && !isAutoFull ? 'is-half' : 'is-full',
      isAutoFull ? 'is-auto-full' : '',
      !w.enabled ? 'is-disabled' : '',
      draggedIdx === idx ? 'is-dragging' : '',
      dragOverIdx === idx && draggedIdx !== idx ? 'is-drag-over' : '',
    ]
      .filter(Boolean)
      .join(' ');
    const visLabel = w.enabled
      ? tr('Скрыть виджет', 'Hide widget')
      : tr('Показать виджет', 'Show widget');

    return (
      <div
        key={w.id}
        class={slotClass}
        draggable
        data-slot-idx={String(idx)}
        data-layout-widget-row={presetAttr === 'settings' ? w.id : undefined}
        data-customize-widget={presetAttr === 'modal' ? w.id : undefined}
        onDragStart={(ev) => {
          setDraggedIdx(idx);
          if (ev.dataTransfer) {
            ev.dataTransfer.effectAllowed = 'move';
            ev.dataTransfer.setData('text/plain', String(idx));
          }
        }}
        onDragEnd={() => {
          setDraggedIdx(null);
          setDragOverIdx(null);
        }}
        onDragOver={(ev) => {
          ev.preventDefault();
          if (draggedIdx !== null && draggedIdx !== idx) {
            setDragOverIdx(idx);
          }
        }}
        onDragLeave={() => {
          setDragOverIdx((cur) => (cur === idx ? null : cur));
        }}
        onDrop={(ev) => {
          ev.preventDefault();
          const raw = ev.dataTransfer?.getData('text/plain') ?? '';
          const fromIdx =
            draggedIdx !== null ? draggedIdx : raw !== '' ? Number(raw) : NaN;
          setDraggedIdx(null);
          setDragOverIdx(null);
          applyReorder(fromIdx, idx);
        }}
      >
        <div class="tachyon-visual-slot-card__head">
          <span
            class="tachyon-visual-slot-card__drag-handle"
            title={tr('Перетащите для сортировки', 'Drag to reorder')}
          >
            <GripDotsIcon />
          </span>

          <button
            type="button"
            class={`tachyon-dash-widget-row__check${w.enabled ? ' is-checked' : ''}`}
            aria-pressed={w.enabled}
            aria-label={visLabel}
            title={visLabel}
            onClick={(ev) => {
              ev.stopPropagation();
              onUpdateWidget(idx, { enabled: !w.enabled });
            }}
          >
            {w.enabled ? <IconCheck size={12} /> : <IconPlus size={12} />}
          </button>

          <span class="tachyon-dash-widget-row__icon">{renderWidgetIcon(w.id)}</span>

          <div class="tachyon-dash-widget-row__info">
            <div class="tachyon-visual-slot-card__title-row">
              <span class="tachyon-dash-widget-row__title">
                {tr(meta.ru, meta.en)}
              </span>
              <span class="tachyon-visual-slot-card__span-badge">
                {spanBadgeText}
              </span>
            </div>
            <div class="tachyon-dash-widget-row__desc">
              {activeViewObj
                ? `${tr('Вид:', 'View:')} ${tr(activeViewObj.ru, activeViewObj.en)} — ${tr(activeViewObj.descRu, activeViewObj.descEn)}`
                : tr(meta.descRu, meta.descEn)}
            </div>
          </div>

          <div class="tachyon-visual-slot-card__controls">
            <div
              class="tachyon-dash-widget-row__width-group"
              role="group"
              aria-label={tr('Ширина колонки', 'Column width')}
            >
              <button
                type="button"
                class={`tachyon-dash-width-btn${w.width === 'full' ? ' is-active' : ''}`}
                aria-pressed={w.width === 'full'}
                onClick={(ev) => {
                  ev.stopPropagation();
                  if (w.width !== 'full') onUpdateWidget(idx, { width: 'full' });
                }}
              >
                100%
              </button>
              <button
                type="button"
                class={`tachyon-dash-width-btn${w.width === 'half' ? ' is-active' : ''}`}
                aria-pressed={w.width === 'half'}
                onClick={(ev) => {
                  ev.stopPropagation();
                  if (w.width !== 'half') onUpdateWidget(idx, { width: 'half' });
                }}
              >
                50%
              </button>
            </div>

            <div class="tachyon-dash-widget-row__order">
              <button
                type="button"
                class="btn tachyon-dash-order-btn"
                disabled={idx === 0}
                aria-label={movePrevLabel}
                title={movePrevLabel}
                onClick={(ev) => {
                  ev.stopPropagation();
                  onMoveWidget(idx, -1);
                }}
              >
                ← ↑
              </button>
              <button
                type="button"
                class="btn tachyon-dash-order-btn"
                disabled={idx === widgets.length - 1}
                aria-label={moveNextLabel}
                title={moveNextLabel}
                onClick={(ev) => {
                  ev.stopPropagation();
                  onMoveWidget(idx, 1);
                }}
              >
                ↓ →
              </button>
            </div>
          </div>
        </div>

        <div class="tachyon-visual-slot-card__views-wrap">
          <span class="tachyon-dash-widget-row__views-label">
            {tr('Стиль виджета:', 'Widget style:')}
          </span>
          <div
            class="tachyon-dash-widget-row__views"
            role="group"
            aria-label={tr('Вид виджета', 'Widget view')}
          >
            {meta.views.map((v) => {
              const selected = activeViewId === v.id;
              return (
                <button
                  key={v.id}
                  type="button"
                  class={`tachyon-dash-view-chip${selected ? ' is-active' : ''}`}
                  aria-pressed={selected}
                  data-view-option={v.id}
                  title={tr(v.descRu, v.descEn)}
                  onClick={(ev) => {
                    ev.stopPropagation();
                    onUpdateWidget(idx, { view: v.id, enabled: true });
                  }}
                >
                  {renderViewMiniSchematic(v.id)}
                  <span>{tr(v.ru, v.en)}</span>
                </button>
              );
            })}
          </div>
        </div>
      </div>
    );
  };

  const enabledIndices: number[] = [];
  const disabledIndices: number[] = [];
  widgets.forEach((w, i) => {
    if (w.enabled) enabledIndices.push(i);
    else disabledIndices.push(i);
  });

  return (
    <div class="tachyon-dash-editor">
      <div class="tachyon-dash-editor__section">
        <div class="tachyon-dash-editor__section-head">
          <span class="tachyon-dash-editor__section-title">
            {tr(
              '1. Готовые пресеты дашборда (5 вариантов)',
              '1. Dashboard Presets (5 layouts)',
            )}
          </span>
          <span class="tachyon-dash-editor__section-sub">
            {tr(
              '«Классический» повторяет базовый дашборд. Выберите пресет или настройте макет ниже',
              '"Classic" matches the default dashboard. Pick a preset or build your layout below',
            )}
          </span>
        </div>

        <div
          class="tachyon-dash-editor__presets-grid"
          role="group"
          aria-label={tr('Пресеты дашборда', 'Dashboard presets')}
        >
          {DASHBOARD_PRESETS.map((p) => {
            const active = preset === p.id;
            return (
              <button
                key={p.id}
                type="button"
                class={`tachyon-dash-preset-card${active ? ' is-selected is-active' : ''}`}
                aria-pressed={active}
                data-dashboard-preset-btn={presetAttr === 'settings' ? p.id : undefined}
                data-customize-preset={presetAttr === 'modal' ? p.id : undefined}
                onClick={() => onPickPreset(p.id)}
              >
                <div class="tachyon-dash-preset-card__top">
                  <span class="tachyon-dash-preset-card__icon">
                    {renderPresetIcon(p.id)}
                  </span>
                  <div class="tachyon-dash-preset-card__titles">
                    <span class="tachyon-dash-preset-card__title">
                      {tr(p.ru, p.en)}
                    </span>
                    <span class="tachyon-dash-preset-card__badge">
                      {tr(p.badgeRu, p.badgeEn)}
                    </span>
                  </div>
                  {renderPresetMiniPreview(p.widgets)}
                </div>
                <span class="tachyon-dash-preset-card__desc">
                  {tr(p.descRu, p.descEn)}
                </span>
              </button>
            );
          })}
        </div>
      </div>

      <div class="tachyon-dash-editor__section">
        <div class="tachyon-dash-editor__section-head">
          <span class="tachyon-dash-editor__section-title">
            {tr(
              '2. Визуальная раскладка дашборда (2-колоночный макет)',
              '2. Visual Dashboard Layout (2-Column Grid Canvas)',
            )}
          </span>
          <span class="tachyon-dash-editor__section-sub">
            {tr(
              'Перетаскивайте блоки (⋮⋮) или кнопками ←↑ / ↓→. Два соседних блока 50% встают в 2 колонки',
              'Drag blocks (⋮⋮) or use ←↑ / ↓→. Two adjacent 50% blocks sit in 2 columns',
            )}
          </span>
        </div>

        <div class="tachyon-visual-canvas-grid" data-dashboard-widget-editor>
          {enabledIndices.map((idx) => renderSlotCard(widgets[idx], idx))}
        </div>

        {disabledIndices.length > 0 && (
          <div class="tachyon-visual-hidden-tray" data-dashboard-hidden-tray>
            <div class="tachyon-visual-hidden-tray__title">
              {tr(
                'Скрытые виджеты (нажмите «+», чтобы вернуть на дашборд)',
                'Hidden widgets (click "+" to restore to dashboard)',
              )}
            </div>
            <div class="tachyon-visual-canvas-grid is-hidden-tray">
              {disabledIndices.map((idx) => renderSlotCard(widgets[idx], idx))}
            </div>
          </div>
        )}
      </div>

      {showSectionTypesBlock && (
        <div class="tachyon-dash-editor__section" data-dashboard-section-types>
          <div class="tachyon-dash-editor__section-head">
            <span class="tachyon-dash-editor__section-title">
              {tr(
                '3. Отображаемые типы секций маршрутизации',
                '3. Displayed Routing Section Types',
              )}
            </span>
            <span class="tachyon-dash-editor__section-sub">
              {tr(
                'Включайте или отключайте категории правил (прокси, desync, DNS, прямой выход, блокировка) в блоке секций дашборда',
                'Enable or disable rule categories (proxy, desync, DNS, direct WAN, block) in the dashboard sections block',
              )}
            </span>
          </div>

          <div class="tachyon-section-types-list">
            {SECTION_TYPE_DEFS.map((def) => {
              const active = Boolean(activeSectionTypes[def.id]);
              return (
                <div
                  key={def.id}
                  class={`tachyon-section-type-card${active ? ' is-active' : ''}`}
                >
                  <div class="tachyon-section-type-card__info">
                    <span class="tachyon-section-icon is-proxy">
                      {def.id === 'dpi' ? (
                        <IconZap size={14} />
                      ) : def.id === 'dns' || def.id === 'direct' ? (
                        <IconGlobe size={14} />
                      ) : def.id === 'block' ? (
                        <IconCircleSlash size={14} />
                      ) : (
                        <IconShield size={14} />
                      )}
                    </span>
                    <div class="tachyon-section-type-card__text">
                      <div class="ty-row">
                        <strong>{tr(def.titleRu, def.titleEn)}</strong>
                        <span class={`badge ${active ? 'badge-ok' : 'badge-off'}`}>
                          {active ? tr('Включено', 'Enabled') : tr('Скрыто', 'Hidden')}
                        </span>
                      </div>
                      <div class="ty-muted ty-f12">
                        {tr(def.descRu, def.descEn)}
                      </div>
                    </div>
                  </div>
                  <Switch checked={active} onChange={() => toggleSectionType(def.id)} />
                </div>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
