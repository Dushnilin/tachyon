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
    <>
      <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
        {DASHBOARD_PRESETS.map((p) => (
          <button
            key={p.id}
            type="button"
            class={`btn btn-sm ${preset === p.id ? 'btn-primary' : ''}`}
            data-dashboard-preset-btn={presetAttr === 'settings' ? p.id : undefined}
            data-customize-preset={presetAttr === 'modal' ? p.id : undefined}
            onClick={() => onPickPreset(p.id)}
          >
            {tr(p.ru, p.en)}
          </button>
        ))}
      </div>

      <div class="ty-stack" style={{ gap: '6px' }} data-dashboard-widget-editor>
        {widgets.map((w, idx) => {
          const meta = DASHBOARD_WIDGET_META.find((m) => m.id === w.id);
          const isAutoFull = autoFullIds?.has(w.id) ?? false;
          return (
            <div
              key={w.id}
              class="tachyon-layout-widget-row"
              data-layout-widget-row={presetAttr === 'settings' ? w.id : undefined}
              data-customize-widget={presetAttr === 'modal' ? w.id : undefined}
            >
              <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px', minWidth: '150px', flex: '1 1 160px' }}>
                <input
                  type="checkbox"
                  checked={w.enabled}
                  onChange={(ev) =>
                    onUpdateWidget(idx, {
                      enabled: (ev.currentTarget as HTMLInputElement).checked,
                    })
                  }
                />
                <span>{meta ? tr(meta.ru, meta.en) : w.id}</span>
                {isAutoFull && (
                  <span class="badge badge-off" title={tr('На всю ширину (нет пары)', 'Auto full width')}>
                    auto
                  </span>
                )}
              </label>

              <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                {meta && (
                  <select
                    class="ty-select"
                    style={{ width: 'auto', minHeight: '28px', fontSize: '11.5px' }}
                    aria-label={tr('Вид виджета', 'Widget view')}
                    value={w.view ?? meta.views[0].id}
                    onChange={(ev) =>
                      onUpdateWidget(idx, {
                        view: (ev.currentTarget as HTMLSelectElement).value,
                      })
                    }
                  >
                    {meta.views.map((v) => (
                      <option key={v.id} value={v.id}>
                        {tr(v.ru, v.en)}
                      </option>
                    ))}
                  </select>
                )}
                <button
                  type="button"
                  class="btn btn-sm"
                  aria-label={tr('Ширина колонки', 'Toggle width')}
                  onClick={() => onUpdateWidget(idx, { width: w.width === 'half' ? 'full' : 'half' })}
                >
                  {w.width === 'half' ? '50%' : '100%'}
                </button>
                <button type="button" class="btn btn-sm" disabled={idx === 0} aria-label={tr('Выше', 'Move up')} onClick={() => onMoveWidget(idx, -1)}>
                  ↑
                </button>
                <button type="button" class="btn btn-sm" disabled={idx === widgets.length - 1} aria-label={tr('Ниже', 'Move down')} onClick={() => onMoveWidget(idx, 1)}>
                  ↓
                </button>
              </div>
            </div>
          );
        })}
      </div>
    </>
  );
}
