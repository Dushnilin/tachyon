import type { ComponentChildren } from 'preact';
import { IconLayout, IconList, IconPlus } from '../../components/Icons';
import { tr } from '../../i18n';
import type { StudioViewMode } from './types';

export interface FilterSelectOption {
  value: string;
  label: string;
}

export interface StudioDeckHeaderProps {
  kicker?: string;
  title: string;
  subtitle?: string;
  activeCount: number;
  totalCount: number;
  viewMode: StudioViewMode;
  onViewModeChange: (mode: StudioViewMode) => void;
  search?: string;
  onSearchChange?: (value: string) => void;
  searchPlaceholder?: string;
  filterValue?: string;
  filterOptions?: FilterSelectOption[];
  onFilterChange?: (value: string) => void;
  filterLabel?: string;
  addLabel: string;
  onAdd: () => void;
  extraActions?: ComponentChildren;
}

export function StudioDeckHeader({
  kicker,
  title,
  subtitle,
  activeCount,
  totalCount,
  viewMode,
  onViewModeChange,
  search,
  onSearchChange,
  searchPlaceholder,
  filterValue,
  filterOptions,
  onFilterChange,
  filterLabel,
  addLabel,
  onAdd,
  extraActions,
}: StudioDeckHeaderProps) {
  return (
    <div class="tachyon-studio-toolbar">
      <div class="tachyon-studio-toolbar__top">
        <div class="tachyon-studio-toolbar__titles">
          {kicker && (
            <span
              class="ty-muted"
              style={{
                fontSize: '10.5px',
                fontWeight: 600,
                letterSpacing: '0.06em',
                textTransform: 'uppercase',
              }}
            >
              {kicker}
            </span>
          )}
          <div style={{ display: 'flex', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
            <h2 class="tachyon-studio-toolbar__title" style={{ margin: 0 }}>
              {title}
            </h2>
            <span class="tachyon-studio-card__order" aria-label={tr('Активно / всего', 'Active / total')}>
              {activeCount}/{totalCount}
            </span>
          </div>
          {subtitle && (
            <span class="tachyon-studio-toolbar__subtitle">{subtitle}</span>
          )}
        </div>

        <div class="tachyon-studio-toolbar__actions">
          {extraActions}
          <div
            role="group"
            aria-label={tr('Режим отображения', 'View mode')}
            style={{
              display: 'inline-flex',
              borderRadius: 'var(--r-btn)',
              border: '1px solid var(--border)',
              overflow: 'hidden',
            }}
          >
            <button
              type="button"
              class={`btn btn-sm${viewMode === 'cards' ? ' btn-primary' : ''}`}
              aria-pressed={viewMode === 'cards'}
              style={{ border: 'none', borderRadius: 0 }}
              onClick={() => onViewModeChange('cards')}
            >
              <IconLayout size={13} />
              <span>{tr('Карточки', 'Cards')}</span>
            </button>
            <button
              type="button"
              class={`btn btn-sm${viewMode === 'pipeline' ? ' btn-primary' : ''}`}
              aria-pressed={viewMode === 'pipeline'}
              style={{ border: 'none', borderRadius: 0 }}
              onClick={() => onViewModeChange('pipeline')}
            >
              <IconList size={13} />
              <span>{tr('Конвейер', 'Pipeline')}</span>
            </button>
          </div>

          <button type="button" class="btn btn-primary btn-sm" onClick={onAdd}>
            <IconPlus size={14} />
            <span>{addLabel}</span>
          </button>
        </div>
      </div>

      {(onSearchChange || (filterOptions && onFilterChange)) && (
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            flexWrap: 'wrap',
            gap: '8px',
          }}
        >
          {onSearchChange && (
            <input
              type="search"
              class="ty-input"
              style={{ flex: '1 1 220px', maxWidth: '380px' }}
              value={search ?? ''}
              placeholder={searchPlaceholder ?? tr('Поиск…', 'Search…')}
              onInput={(e) => onSearchChange((e.currentTarget as HTMLInputElement).value)}
            />
          )}
          {filterOptions && onFilterChange && (
            <select
              class="ty-select"
              aria-label={filterLabel ?? tr('Фильтр', 'Filter')}
              style={{ width: 'auto', minWidth: '150px' }}
              value={filterValue ?? 'all'}
              onChange={(e) => onFilterChange((e.currentTarget as HTMLSelectElement).value)}
            >
              {filterOptions.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </select>
          )}
        </div>
      )}
    </div>
  );
}
