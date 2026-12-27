import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { tr } from '../i18n';
import { IconChevronDown, IconClose, IconSearch } from './Icons';

export interface MultiSelectChoice {
  value: string;
  label: string;
  badge?: string;
  group?: string;
}

export interface SearchableMultiSelectProps {
  values: string[];
  onChange: (next: string[]) => void;
  choices: MultiSelectChoice[];
  allowCustom?: boolean;
  showChips?: boolean;
  placeholder?: string;
  disabled?: boolean;
  validateItem?: (v: string) => true | string;
  onBeforeOpen?: () => void;
}

export function SearchableMultiSelect({
  values,
  onChange,
  choices,
  allowCustom = false,
  showChips = false,
  placeholder,
  disabled = false,
  validateItem,
  onBeforeOpen,
}: SearchableMultiSelectProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [error, setError] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open || typeof document === 'undefined') return;
    const onPointerDown = (event: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.stopPropagation();
        setOpen(false);
      }
    };
    const doc = document;
    doc.addEventListener('mousedown', onPointerDown);
    doc.addEventListener('keydown', onKeyDown);
    return () => {
      doc.removeEventListener('mousedown', onPointerDown);
      doc.removeEventListener('keydown', onKeyDown);
    };
  }, [open]);

  const choiceMap = useMemo(() => {
    const map = new Map<string, MultiSelectChoice>();
    for (const choice of choices) {
      map.set(choice.value, choice);
    }
    return map;
  }, [choices]);

  const selectedSet = useMemo(() => new Set(values), [values]);

  const labelFor = (val: string) => choiceMap.get(val)?.label ?? val;

  const trimmedQuery = query.trim();
  const normalizedQuery = trimmedQuery.toLowerCase();

  const filtered = useMemo(() => {
    if (!normalizedQuery) return choices;
    return choices.filter((choice) => {
      return (
        choice.label.toLowerCase().includes(normalizedQuery) ||
        choice.value.toLowerCase().includes(normalizedQuery) ||
        (choice.badge?.toLowerCase().includes(normalizedQuery) ?? false) ||
        (choice.group?.toLowerCase().includes(normalizedQuery) ?? false)
      );
    });
  }, [choices, normalizedQuery]);

  const canAddCustom =
    allowCustom &&
    trimmedQuery.length > 0 &&
    !choiceMap.has(trimmedQuery) &&
    !selectedSet.has(trimmedQuery);

  const toggleOpen = () => {
    if (disabled) return;
    if (!open) {
      onBeforeOpen?.();
      setError(null);
    }
    setOpen((prev) => !prev);
  };

  const toggleValue = (val: string) => {
    if (disabled) return;
    if (selectedSet.has(val)) {
      onChange(values.filter((v) => v !== val));
    } else {
      onChange([...values, val]);
    }
  };

  const addCustom = () => {
    if (!canAddCustom || disabled) return;
    if (validateItem) {
      const verdict = validateItem(trimmedQuery);
      if (verdict !== true) {
        setError(verdict);
        return;
      }
    }
    setError(null);
    setQuery('');
    onChange([...values, trimmedQuery]);
  };

  const selectAllFiltered = () => {
    if (disabled) return;
    const next = [...values];
    const seen = new Set(next);
    for (const item of filtered) {
      if (!seen.has(item.value)) {
        seen.add(item.value);
        next.push(item.value);
      }
    }
    onChange(next);
  };

  const clearAll = () => {
    if (disabled) return;
    onChange([]);
  };

  const count = values.length;
  const preview = values.slice(0, 2).map(labelFor).join(', ');
  const suffix = count > 2 ? ', ...' : '';
  const triggerSummary =
    count === 0
      ? (placeholder ?? tr('Выберите элементы...', 'Select items...'))
      : `${tr('Выбрано', 'Selected')}: ${count} (${preview}${suffix})`;

  const hasGroups = filtered.some((c) => Boolean(c.group));
  let lastGroup: string | undefined;

  return (
    <div ref={rootRef} class={`tachyon-ms${open ? ' is-open' : ''}`}>
      {showChips && values.length > 0 && (
        <div class="tachyon-ms__chips">
          {values.map((val) => (
            <span key={val} class="tachyon-ms__chip">
              <span class="tachyon-ms__chip-label">{labelFor(val)}</span>
              <button
                type="button"
                class="tachyon-ms__chip-remove"
                disabled={disabled}
                aria-label={`${tr('Удалить', 'Remove')} ${labelFor(val)}`}
                onClick={() => toggleValue(val)}
              >
                <IconClose size={12} />
              </button>
            </span>
          ))}
        </div>
      )}

      <button
        type="button"
        class="tachyon-ms__trigger"
        disabled={disabled}
        aria-expanded={open}
        onClick={toggleOpen}
      >
        <span
          class={`tachyon-ms__trigger-text${count === 0 ? ' is-placeholder' : ''}`}
        >
          {triggerSummary}
        </span>
        <span class="tachyon-ms__trigger-meta">
          {count > 0 && <span class="tachyon-ms__count-badge">{count}</span>}
          <span class="tachyon-ms__chevron">
            <IconChevronDown size={14} />
          </span>
        </span>
      </button>

      {open && (
        <div class="tachyon-ms__panel" role="listbox" aria-multiselectable="true">
          <div class="tachyon-ms__search-row">
            <span class="tachyon-ms__search-icon">
              <IconSearch size={14} />
            </span>
            <input
              type="text"
              class="tachyon-ms__search-input"
              value={query}
              placeholder={tr('Поиск...', 'Search...')}
              onInput={(event) => {
                const target = event.currentTarget as HTMLInputElement;
                setQuery(target.value);
                if (error) setError(null);
              }}
              onKeyDown={(event) => {
                if (event.key === 'Enter' && canAddCustom) {
                  event.preventDefault();
                  addCustom();
                }
              }}
            />
            {query && (
              <button
                type="button"
                class="tachyon-ms__search-clear"
                aria-label={tr('Очистить поиск', 'Clear search')}
                onClick={() => {
                  setQuery('');
                  setError(null);
                }}
              >
                <IconClose size={12} />
              </button>
            )}
          </div>

          <div class="tachyon-ms__actions">
            <div class="tachyon-ms__actions-left">
              <button
                type="button"
                class="tachyon-ms__action-btn"
                disabled={filtered.length === 0}
                onClick={selectAllFiltered}
              >
                {tr('Выбрать видимые', 'Select visible')}
              </button>
              <button
                type="button"
                class="tachyon-ms__action-btn is-clear"
                disabled={values.length === 0}
                onClick={clearAll}
              >
                {tr('Очистить', 'Clear')}
              </button>
            </div>
            <button
              type="button"
              class="tachyon-ms__action-btn is-done"
              onClick={() => setOpen(false)}
            >
              {tr('Готово', 'Done')}
            </button>
          </div>

          {error && (
            <div class="tachyon-ms__error" role="alert">
              {error}
            </div>
          )}

          {canAddCustom && (
            <button
              type="button"
              class="tachyon-ms__custom-add-btn"
              onClick={addCustom}
            >
              {tr(`+ Добавить «${trimmedQuery}»`, `+ Add "${trimmedQuery}"`)}
            </button>
          )}

          <div class="tachyon-ms__list">
            {filtered.length === 0 ? (
              <div class="tachyon-ms__empty">
                {tr('Ничего не найдено', 'No matches found')}
              </div>
            ) : (
              filtered.map((choice) => {
                const selected = selectedSet.has(choice.value);
                const showGroupHeader =
                  hasGroups && choice.group && choice.group !== lastGroup;
                lastGroup = choice.group;
                return (
                  <div key={choice.value}>
                    {showGroupHeader && (
                      <div class="tachyon-ms__group-title">{choice.group}</div>
                    )}
                    <div
                      role="option"
                      aria-selected={selected}
                      tabIndex={0}
                      class={`tachyon-ms__option${selected ? ' is-selected' : ''}`}
                      onClick={() => toggleValue(choice.value)}
                      onKeyDown={(event) => {
                        if (event.key === 'Enter' || event.key === ' ') {
                          event.preventDefault();
                          toggleValue(choice.value);
                        }
                      }}
                    >
                      <input
                        type="checkbox"
                        class="tachyon-ms__checkbox"
                        checked={selected}
                        readOnly
                        tabIndex={-1}
                      />
                      <span class="tachyon-ms__option-label">{choice.label}</span>
                      {choice.badge && (
                        <span class="tachyon-ms__option-badge">{choice.badge}</span>
                      )}
                    </div>
                  </div>
                );
              })
            )}
          </div>
        </div>
      )}
    </div>
  );
}
