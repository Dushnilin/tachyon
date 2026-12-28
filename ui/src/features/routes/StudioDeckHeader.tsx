import type { ComponentChildren } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { IconChevronDown, IconFilter, IconLayout, IconList, IconPlus } from '../../components/Icons';
import { tr } from '../../i18n';
import type { StudioViewMode } from './types';

export interface FilterSelectOption {
  value: string;
  label: string;
}

export interface StudioDeckHeaderProps {
  kicker?: string;
  title: string;
  panelTitle?: string;
  subtitle?: string;
  activeCount: number;
  totalCount: number;
  viewMode: StudioViewMode;
  onViewModeChange: (mode: StudioViewMode) => void;
  search?: string;
  onSearchChange?: (value: string) => void;
  searchPlaceholder?: string;
  filterOptions?: FilterSelectOption[];
  selectedFilters?: string[];
  onSelectedFiltersChange?: (values: string[]) => void;
  filterLabel?: string;
  allFilterLabel?: string;
  addLabel: string;
  onAdd: () => void;
  extraActions?: ComponentChildren;
  children?: ComponentChildren;
}

export function StudioDeckHeader({
  kicker,
  title,
  panelTitle,
  subtitle,
  activeCount,
  totalCount,
  viewMode,
  onViewModeChange,
  search,
  onSearchChange,
  searchPlaceholder,
  filterOptions,
  selectedFilters,
  onSelectedFiltersChange,
  filterLabel,
  allFilterLabel,
  addLabel,
  onAdd,
  extraActions,
  children,
}: StudioDeckHeaderProps) {
  const [filterOpen, setFilterOpen] = useState(false);
  const dropdownRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!filterOpen) return;
    const onDocClick = (e: MouseEvent) => {
      if (dropdownRef.current && !dropdownRef.current.contains(e.target as Node)) {
        setFilterOpen(false);
      }
    };
    document.addEventListener('click', onDocClick);
    return () => document.removeEventListener('click', onDocClick);
  }, [filterOpen]);

  const activeFilterList = selectedFilters ?? [];
  const allLabel = allFilterLabel ?? filterLabel ?? tr('Фильтр', 'Filter');
  const filterTriggerText = (() => {
    if (activeFilterList.length === 0) return allLabel;
    const chosen = (filterOptions ?? []).filter((f) => activeFilterList.includes(f.value));
    if (chosen.length === 1) return chosen[0].label;
    return `${tr('Фильтр', 'Filter')}: ${activeFilterList.length}`;
  })();
  const toggleFilterOption = (val: string) => {
    if (!onSelectedFiltersChange) return;
    onSelectedFiltersChange(
      activeFilterList.includes(val)
        ? activeFilterList.filter((x) => x !== val)
        : [...activeFilterList, val],
    );
  };

  return (
    <>
      <div class="tachyon-studio-toolbar">
        <div class="tachyon-studio-toolbar__top">
          <div class="tachyon-studio-toolbar__titles">
            {kicker && <span class="tachyon-studio-kicker">{kicker}</span>}
            <h3 class="tachyon-studio-toolbar__title">{title}</h3>
            {subtitle && <p class="tachyon-studio-toolbar__subtitle">{subtitle}</p>}
          </div>

          <div class="tachyon-studio-toolbar__actions">
            {extraActions}
            <button
              type="button"
              class="tachyon-studio-btn tachyon-studio-btn--primary"
              onClick={onAdd}
            >
              <IconPlus size={14} />
              <span>{addLabel}</span>
            </button>
          </div>
        </div>
      </div>

      <div class="tachyon-studio-panel">
        <div class="tachyon-studio-panel__header">
          <div class="tachyon-studio-panel__header-top">
            <div class="tachyon-studio-panel__header-left">
              <h4 class="tachyon-studio-panel__title">{panelTitle ?? title}</h4>
              <span class="tachyon-studio-toolbar__counter">
                {activeCount} / {totalCount} {tr('активно', 'active')}
              </span>
            </div>

            <div class="tachyon-studio-panel__header-controls">
              {onSearchChange && (
                <input
                  type="search"
                  class="ty-input tachyon-studio-search"
                  value={search ?? ''}
                  placeholder={searchPlaceholder ?? tr('Поиск…', 'Search…')}
                  onInput={(e) => onSearchChange((e.currentTarget as HTMLInputElement).value)}
                />
              )}

              {filterOptions && onSelectedFiltersChange && (
                <div class="tachyon-studio-filter-dropdown" ref={dropdownRef}>
                  <button
                    type="button"
                    class={`tachyon-studio-filter-trigger${filterOpen ? ' is-open' : ''}${activeFilterList.length > 0 ? ' is-active' : ''}`}
                    aria-expanded={filterOpen}
                    onClick={(e) => {
                      e.stopPropagation();
                      setFilterOpen((prev) => !prev);
                    }}
                  >
                    <IconFilter size={13} />
                    <span>{filterTriggerText}</span>
                    <IconChevronDown size={12} />
                  </button>
                  {filterOpen && (
                    <div class="tachyon-studio-filter-menu" role="menu">
                      {allFilterLabel && (
                        <label
                          class={`tachyon-studio-filter-option${activeFilterList.length === 0 ? ' is-checked' : ''}`}
                        >
                          <input
                            type="checkbox"
                            checked={activeFilterList.length === 0}
                            onChange={() => onSelectedFiltersChange([])}
                          />
                          <span>{allFilterLabel}</span>
                        </label>
                      )}
                      {filterOptions.map((opt) => (
                        <label
                          key={opt.value}
                          class={`tachyon-studio-filter-option${activeFilterList.includes(opt.value) ? ' is-checked' : ''}`}
                        >
                          <input
                            type="checkbox"
                            checked={activeFilterList.includes(opt.value)}
                            onChange={() => toggleFilterOption(opt.value)}
                          />
                          <span>{opt.label}</span>
                        </label>
                      ))}
                    </div>
                  )}
                </div>
              )}

              <div class="tachyon-studio-view-switch" role="group">
                <button
                  type="button"
                  class={`tachyon-studio-view-btn${viewMode === 'pipeline' ? ' is-active' : ''}`}
                  aria-pressed={viewMode === 'pipeline'}
                  onClick={() => onViewModeChange('pipeline')}
                >
                  <IconList size={13} />
                  <span>{tr('Конвейер', 'Pipeline')}</span>
                </button>
                <button
                  type="button"
                  class={`tachyon-studio-view-btn${viewMode === 'cards' ? ' is-active' : ''}`}
                  aria-pressed={viewMode === 'cards'}
                  onClick={() => onViewModeChange('cards')}
                >
                  <IconLayout size={13} />
                  <span>{tr('Карточки', 'Cards')}</span>
                </button>
              </div>
            </div>
          </div>
        </div>

        {children}
      </div>
    </>
  );
}
