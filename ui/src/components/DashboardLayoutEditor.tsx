import {
  IconActivity,
  IconLayout,
  IconRoute,
  IconServer,
  IconShield,
  IconSliders,
  IconSparkles,
  IconUsers,
  IconZap,
} from './Icons';
import {
  DASHBOARD_PRESETS,
  DASHBOARD_WIDGET_META,
  type CatalogPresetId,
  type CatalogWidgetPlacement,
} from '../helpers/dashboardCatalog';
import { tr } from '../i18n';

export interface DashboardLayoutEditorProps {
  preset: string;
  widgets: CatalogWidgetPlacement[];
  autoFullIds?: Set<string>;
  presetAttr?: 'settings' | 'modal';
  onPickPreset: (presetId: Exclude<CatalogPresetId, 'custom'>) => void;
  onUpdateWidget: (idx: number, patch: Partial<CatalogWidgetPlacement>) => void;
  onMoveWidget: (idx: number, dir: -1 | 1) => void;
}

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
      return (
        <svg width={15} height={15} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <circle cx="12" cy="12" r="10" />
          <line x1="4.93" y1="4.93" x2="19.07" y2="19.07" />
        </svg>
      );
    default:
      return <IconLayout size={15} />;
  }
}

export function DashboardLayoutEditor({
  preset,
  widgets,
  autoFullIds,
  presetAttr = 'settings',
  onPickPreset,
  onUpdateWidget,
  onMoveWidget,
}: DashboardLayoutEditorProps) {
  return (
    <div class="tachyon-layout-editor">
      <div class="tachyon-layout-presets-grid" role="group" aria-label={tr('Пресеты дашборда', 'Dashboard presets')}>
        {DASHBOARD_PRESETS.map((p) => {
          const active = preset === p.id;
          return (
            <button
              key={p.id}
              type="button"
              class={`tachyon-layout-preset-card${active ? ' is-active btn-primary' : ''}`}
              aria-pressed={active}
              data-dashboard-preset-btn={presetAttr === 'settings' ? p.id : undefined}
              data-customize-preset={presetAttr === 'modal' ? p.id : undefined}
              onClick={() => onPickPreset(p.id)}
            >
              <div class="tachyon-layout-preset-card__head">
                <span class="tachyon-layout-preset-card__icon">{renderPresetIcon(p.id)}</span>
                <span class="tachyon-layout-preset-card__title">{tr(p.ru, p.en)}</span>
                <span class={`badge ${active ? 'badge-ok' : 'badge-off'}`}>
                  {tr(p.badgeRu, p.badgeEn)}
                </span>
              </div>
              <span class="tachyon-layout-preset-card__desc">{tr(p.descRu, p.descEn)}</span>
            </button>
          );
        })}
      </div>

      <div class="ty-stack" style={{ gap: '8px' }} data-dashboard-widget-editor>
        {widgets.map((w, idx) => {
          const meta = DASHBOARD_WIDGET_META.find((m) => m.id === w.id);
          const isAutoFull = autoFullIds?.has(w.id) ?? false;
          const activeViewId = w.view ?? meta?.views[0]?.id ?? '';
          return (
            <div
              key={w.id}
              class={`tachyon-layout-widget-row${w.enabled ? '' : ' is-disabled'}`}
              data-layout-widget-row={presetAttr === 'settings' ? w.id : undefined}
              data-customize-widget={presetAttr === 'modal' ? w.id : undefined}
            >
              <div class="tachyon-layout-widget-row__top">
                <label class="tachyon-layout-widget-row__info">
                  <input
                    type="checkbox"
                    checked={w.enabled}
                    onChange={(ev) =>
                      onUpdateWidget(idx, {
                        enabled: (ev.currentTarget as HTMLInputElement).checked,
                      })
                    }
                  />
                  <span class="tachyon-layout-widget-row__icon">{renderWidgetIcon(w.id)}</span>
                  <span class="tachyon-layout-widget-row__text">
                    <span class="tachyon-layout-widget-row__title-line">
                      <strong>{meta ? tr(meta.ru, meta.en) : w.id}</strong>
                      {isAutoFull && (
                        <span class="badge badge-off" title={tr('На всю ширину (нет пары)', 'Auto full width')}>
                          auto
                        </span>
                      )}
                    </span>
                    {meta && (
                      <span class="tachyon-layout-widget-row__desc">{tr(meta.descRu, meta.descEn)}</span>
                    )}
                  </span>
                </label>

                <div class="tachyon-layout-widget-row__controls">
                  <button
                    type="button"
                    class="btn btn-sm"
                    aria-label={tr('Ширина колонки', 'Toggle width')}
                    onClick={() => onUpdateWidget(idx, { width: w.width === 'half' ? 'full' : 'half' })}
                  >
                    {w.width === 'half' ? '50%' : '100%'}
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm"
                    disabled={idx === 0}
                    aria-label={tr('Выше', 'Move up')}
                    onClick={() => onMoveWidget(idx, -1)}
                  >
                    ↑
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm"
                    disabled={idx === widgets.length - 1}
                    aria-label={tr('Ниже', 'Move down')}
                    onClick={() => onMoveWidget(idx, 1)}
                  >
                    ↓
                  </button>
                </div>
              </div>

              {meta && (
                <div class="tachyon-layout-view-grid" role="group" aria-label={tr('Вид виджета', 'Widget view')}>
                  {meta.views.map((v) => {
                    const selected = activeViewId === v.id;
                    return (
                      <button
                        key={v.id}
                        type="button"
                        class={`tachyon-layout-view-btn${selected ? ' is-active' : ''}`}
                        aria-pressed={selected}
                        data-view-option={v.id}
                        title={tr(v.descRu, v.descEn)}
                        onClick={() => onUpdateWidget(idx, { view: v.id })}
                      >
                        <span class="tachyon-layout-view-btn__label">{tr(v.ru, v.en)}</span>
                        <span class="tachyon-layout-view-btn__desc">{tr(v.descRu, v.descEn)}</span>
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
