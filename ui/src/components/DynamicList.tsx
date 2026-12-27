import type { ComponentChildren } from 'preact';
import { useId, useState } from 'preact/hooks';
import { tr } from '../i18n';

export interface DynamicListProps {
  values: string[];
  onChange: (next: string[]) => void;
  choices?: Record<string, string>;
  placeholder?: string;
  disabled?: boolean;
  validate?: (v: string) => true | string;
  renderItemLeft?: (val: string) => ComponentChildren;
  renderItemRight?: (val: string) => ComponentChildren;
  renderItemOutsideRight?: (val: string) => ComponentChildren;
  hideAddRow?: boolean;
  addButtonLabel?: string;
  onAddButtonClick?: () => void;
  className?: string;
}

export function DynamicList({
  values,
  onChange,
  choices,
  placeholder,
  disabled = false,
  validate,
  renderItemLeft,
  renderItemRight,
  renderItemOutsideRight,
  hideAddRow = false,
  addButtonLabel,
  onAddButtonClick,
  className,
}: DynamicListProps) {
  const [draft, setDraft] = useState('');
  const [error, setError] = useState<string | null>(null);
  const datalistId = useId();

  const addItem = () => {
    if (disabled) return;
    const value = draft.trim();
    if (!value) return;
    if (validate) {
      const verdict = validate(value);
      if (verdict !== true) {
        setError(verdict);
        return;
      }
    }
    if (values.includes(value)) {
      setError(tr('Значение уже добавлено', 'Value already added'));
      return;
    }
    setError(null);
    setDraft('');
    onChange([...values, value]);
  };

  const removeAt = (idx: number) => {
    if (disabled) return;
    onChange(values.filter((_, i) => i !== idx));
  };

  const choiceEntries = choices ? Object.entries(choices) : [];

  return (
    <div class={['ty-dynlist', className].filter(Boolean).join(' ')}>
      {values.map((val, idx) => (
        <div key={`${val}-${idx}`} class="item ty-dynlist__item">
          <div class="ty-dynlist__item-main">
            {renderItemLeft && (
              <span
                class="ty-dynlist__left"
                onClick={(event) => event.stopPropagation()}
              >
                {renderItemLeft(val)}
              </span>
            )}
            <span class="ty-dynlist__label">{choices?.[val] ?? val}</span>
            {renderItemRight && (
              <span
                class="ty-dynlist__right"
                onClick={(event) => event.stopPropagation()}
              >
                {renderItemRight(val)}
              </span>
            )}
            <button
              type="button"
              class="ty-dynlist__remove"
              disabled={disabled}
              aria-label={tr('Удалить элемент', 'Remove item')}
              onClick={(event) => {
                event.stopPropagation();
                removeAt(idx);
              }}
            >
              ×
            </button>
          </div>
          {renderItemOutsideRight && (
            <span
              class="ty-dynlist__outside-right"
              onClick={(event) => event.stopPropagation()}
            >
              {renderItemOutsideRight(val)}
            </span>
          )}
        </div>
      ))}

      {!hideAddRow && (
        <div class="ty-dynlist__add-row">
          {onAddButtonClick ? (
            <button
              type="button"
              class="btn btn-sm ty-dynlist__add-btn"
              disabled={disabled}
              onClick={onAddButtonClick}
            >
              {addButtonLabel ?? tr('Добавить', 'Add')}
            </button>
          ) : (
            <>
              <input
                type="text"
                class="ty-input"
                list={choiceEntries.length > 0 ? datalistId : undefined}
                value={draft}
                disabled={disabled}
                placeholder={placeholder ?? tr('Добавить значение...', 'Add value...')}
                onInput={(event) => {
                  const target = event.currentTarget as HTMLInputElement;
                  setDraft(target.value);
                  if (error) setError(null);
                }}
                onKeyDown={(event) => {
                  if (event.key === 'Enter') {
                    event.preventDefault();
                    addItem();
                  }
                }}
              />
              {choiceEntries.length > 0 && (
                <datalist id={datalistId}>
                  {choiceEntries.map(([k, label]) => (
                    <option key={k} value={k}>
                      {label}
                    </option>
                  ))}
                </datalist>
              )}
              <button
                type="button"
                class="btn btn-sm ty-dynlist__add-btn"
                disabled={disabled}
                onClick={addItem}
              >
                {addButtonLabel ?? tr('Добавить', 'Add')}
              </button>
            </>
          )}
        </div>
      )}

      {error && (
        <div class="ty-dynlist__error" role="alert">
          {error}
        </div>
      )}
    </div>
  );
}
