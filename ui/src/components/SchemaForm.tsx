import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import { tr } from '../i18n';
import { DynamicList } from './DynamicList';
import { IconEye } from './Icons';
import {
  SearchableMultiSelect,
  type MultiSelectChoice,
} from './SearchableMultiSelect';
import { Select, type SelectOption } from './Select';
import { Switch } from './Switch';

export type SchemaFieldType =
  | 'text'
  | 'number'
  | 'password'
  | 'textarea'
  | 'select'
  | 'combobox'
  | 'switch'
  | 'dynlist'
  | 'multiselect'
  | 'custom';

export interface DescriptionLink {
  text: string;
  href: string;
}

export interface SchemaField {
  key: string;
  label: string;
  type: SchemaFieldType;
  placeholder?: string;
  description?: string;
  descriptionLinks?: DescriptionLink[];
  disabled?: boolean;
  secret?: boolean;
  options?: SelectOption[];
  choices?: MultiSelectChoice[];
  dynlistChoices?: Record<string, string>;
  dynlistClassName?: string;
  inlineDynamicMs?: boolean;
  renderItemOutsideRight?: (val: string) => ComponentChildren;
  allowCustom?: boolean;
  showChips?: boolean;
  onBeforeOpen?: () => void;
  min?: number;
  max?: number;
  step?: number;
  rows?: number;
  depends?: (values: Record<string, unknown>) => boolean;
  validate?: (
    value: unknown,
    values: Record<string, unknown>,
  ) => true | string;
}

export interface SchemaFormProps {
  fields: SchemaField[];
  values: Record<string, unknown>;
  onChange: (key: string, val: unknown) => void;
  errors?: Record<string, string>;
  renderCustomWidget?: (
    field: SchemaField,
    values: Record<string, unknown>,
  ) => ComponentChildren;
}

const REDACTED_TOKEN = '[REDACTED]';

function isSafeHref(raw: string): boolean {
  const href = raw.trim();
  if (!href) return false;
  if (href.startsWith('/') && !href.startsWith('//')) return true;
  try {
    const parsed = new URL(href);
    return parsed.protocol === 'http:' || parsed.protocol === 'https:';
  } catch {
    return false;
  }
}

function renderSafeDescription(
  description?: string,
  links?: DescriptionLink[],
): ComponentChildren {
  const nodes: ComponentChildren[] = [];

  if (description) {
    const withoutDangerous = description
      .replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi, '')
      .replace(/<style\b[^>]*>[\s\S]*?<\/style>/gi, '');

    const anchorRe = /<a\s+[^>]*href=(?:"([^"]*)"|'([^']*)')[^>]*>([\s\S]*?)<\/a>/gi;
    let cursor = 0;
    let match: RegExpExecArray | null;
    let keyIdx = 0;

    while ((match = anchorRe.exec(withoutDangerous)) !== null) {
      if (match.index > cursor) {
        const plain = withoutDangerous
          .slice(cursor, match.index)
          .replace(/<[^>]+>/g, '');
        if (plain) nodes.push(plain);
      }
      const href = (match[1] ?? match[2] ?? '').trim();
      const text = match[3].replace(/<[^>]+>/g, '');
      if (isSafeHref(href) && text) {
        nodes.push(
          <a
            key={`desc-a-${keyIdx++}`}
            href={href}
            target="_blank"
            rel="noopener noreferrer"
          >
            {text}
          </a>,
        );
      } else if (text) {
        nodes.push(text);
      }
      cursor = match.index + match[0].length;
    }

    if (cursor < withoutDangerous.length) {
      const tail = withoutDangerous.slice(cursor).replace(/<[^>]+>/g, '');
      if (tail) nodes.push(tail);
    }
  }

  if (links && links.length > 0) {
    links.forEach((link, idx) => {
      if (!isSafeHref(link.href)) return;
      if (nodes.length > 0) nodes.push(' ');
      nodes.push(
        <a
          key={`ext-a-${idx}`}
          href={link.href}
          target="_blank"
          rel="noopener noreferrer"
        >
          {link.text}
        </a>,
      );
    });
  }

  return nodes.length > 0 ? nodes : null;
}

function asStringArray(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return value.map((item) => String(item));
}

export function SchemaForm({
  fields,
  values,
  onChange,
  errors,
  renderCustomWidget,
}: SchemaFormProps) {
  const [revealedKeys, setRevealedKeys] = useState<Record<string, boolean>>({});
  const [emptyNumberKeys, setEmptyNumberKeys] = useState<Record<string, boolean>>({});

  const toggleReveal = (key: string) => {
    setRevealedKeys((prev) => ({ ...prev, [key]: !prev[key] }));
  };

  return (
    <div class="ty-schema-form">
      {fields.map((field) => {
        if (field.depends && !field.depends(values)) {
          return null;
        }

        const rawVal = values[field.key];
        const validationVerdict = field.validate
          ? field.validate(rawVal, values)
          : true;
        const fieldError =
          errors?.[field.key] ??
          (field.type === 'number' && emptyNumberKeys[field.key]
            ? tr('Введите число', 'Enter a number')
            : undefined) ??
          (validationVerdict !== true ? validationVerdict : undefined);

        const descNode = renderSafeDescription(
          field.description,
          field.descriptionLinks,
        );

        const fieldId = `ty-field-${field.key}`;

        if (field.type === 'switch') {
          const checked =
            rawVal === true || rawVal === 1 || rawVal === '1' || rawVal === 'true';
          return (
            <div
              key={field.key}
              class="ty-form-row ty-form-row--switch"
              data-field-key={field.key}
            >
              <label class="ty-form-row__label" for={fieldId}>
                {field.label}
              </label>
              <div class="ty-form-row__control">
                <Switch
                  id={fieldId}
                  checked={checked}
                  disabled={field.disabled}
                  onChange={(next) => onChange(field.key, next)}
                />
                {descNode && <div class="ty-form-row__desc">{descNode}</div>}
              </div>
              {fieldError && (
                <div class="ty-form-row__error" role="alert">
                  {fieldError}
                </div>
              )}
            </div>
          );
        }

        let control: ComponentChildren;
        if (field.type === 'custom') {
          control = renderCustomWidget?.(field, values) ?? null;
        } else if (field.type === 'select') {
          control = (
            <Select
              id={fieldId}
              value={String(rawVal ?? '')}
              options={field.options ?? []}
              disabled={field.disabled}
              onChange={(val) => onChange(field.key, val)}
            />
          );
        } else if (field.type === 'combobox') {
          const listId = `${fieldId}-list`;
          control = (
            <>
              <input
                id={fieldId}
                type="text"
                list={listId}
                class="ty-input"
                value={String(rawVal ?? '')}
                placeholder={field.placeholder}
                disabled={field.disabled}
                onInput={(event) =>
                  onChange(
                    field.key,
                    (event.currentTarget as HTMLInputElement).value,
                  )
                }
              />
              <datalist id={listId}>
                {(field.options ?? []).map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </datalist>
            </>
          );
        } else if (field.type === 'textarea') {
          control = (
            <textarea
              id={fieldId}
              class="ty-textarea"
              rows={field.rows ?? 4}
              value={String(rawVal ?? '')}
              placeholder={field.placeholder}
              disabled={field.disabled}
              onInput={(event) =>
                onChange(
                  field.key,
                  (event.currentTarget as HTMLTextAreaElement).value,
                )
              }
            />
          );
        } else if (field.type === 'number') {
          const isCleared = Boolean(emptyNumberKeys[field.key]);
          control = (
            <input
              id={fieldId}
              type="number"
              class="ty-input ty-tabnum"
              min={field.min}
              max={field.max}
              step={field.step}
              value={
                isCleared
                  ? ''
                  : rawVal === undefined || rawVal === null
                    ? ''
                    : String(rawVal)
              }
              placeholder={field.placeholder}
              disabled={field.disabled}
              onInput={(event) => {
                const text = (event.currentTarget as HTMLInputElement).value;
                if (text.trim() === '') {
                  setEmptyNumberKeys((prev) =>
                    prev[field.key] ? prev : { ...prev, [field.key]: true },
                  );
                  return;
                }
                const parsed = Number(text);
                if (!Number.isFinite(parsed)) {
                  setEmptyNumberKeys((prev) =>
                    prev[field.key] ? prev : { ...prev, [field.key]: true },
                  );
                  return;
                }
                setEmptyNumberKeys((prev) => {
                  if (!prev[field.key]) return prev;
                  const next = { ...prev };
                  delete next[field.key];
                  return next;
                });
                onChange(field.key, parsed);
              }}
            />
          );
        } else if (field.type === 'dynlist') {
          const itemValidate = field.validate
            ? (item: string) => field.validate!(item, values)
            : undefined;
          control = (
            <DynamicList
              values={asStringArray(rawVal)}
              choices={field.dynlistChoices}
              placeholder={field.placeholder}
              disabled={field.disabled}
              validate={itemValidate}
              className={field.dynlistClassName}
              renderItemOutsideRight={field.renderItemOutsideRight}
              onChange={(next) => onChange(field.key, next)}
            />
          );
        } else if (field.type === 'multiselect') {
          const itemList = asStringArray(rawVal);
          const itemValidate = field.validate
            ? (item: string) => field.validate!(item, values)
            : undefined;
          const choiceLabels = new Map(
            (field.choices ?? []).map((c) => [c.value, c.label]),
          );
          const outsideRight = field.renderItemOutsideRight;
          control = outsideRight || field.inlineDynamicMs ? (
            <div
              class={[
                'ty-dynlist',
                'tachyon-dynlist-has-ms-items-visible',
                field.dynlistClassName,
              ]
                .filter(Boolean)
                .join(' ')}
            >
              {itemList.map((val, idx) => (
                <div key={`${val}-${idx}`} class="item ty-dynlist__item">
                  <div class="ty-dynlist__item-main">
                    <span class="ty-dynlist__label">{choiceLabels.get(val) ?? val}</span>
                    <button
                      type="button"
                      class="ty-dynlist__remove"
                      disabled={field.disabled}
                      aria-label={tr('Удалить элемент', 'Remove item')}
                      onClick={(event) => {
                        event.stopPropagation();
                        onChange(
                          field.key,
                          itemList.filter((_, i) => i !== idx),
                        );
                      }}
                    >
                      ×
                    </button>
                  </div>
                  {outsideRight && (
                    <span
                      class="ty-dynlist__outside-right"
                      onClick={(event) => event.stopPropagation()}
                    >
                      {outsideRight(val)}
                    </span>
                  )}
                </div>
              ))}
              <SearchableMultiSelect
                values={itemList}
                choices={field.choices ?? []}
                allowCustom={field.allowCustom}
                showChips={false}
                placeholder={field.placeholder}
                disabled={field.disabled}
                validateItem={itemValidate}
                onBeforeOpen={field.onBeforeOpen}
                onChange={(next) => onChange(field.key, next)}
              />
            </div>
          ) : (
            <SearchableMultiSelect
              values={itemList}
              choices={field.choices ?? []}
              allowCustom={field.allowCustom}
              showChips={field.showChips ?? true}
              placeholder={field.placeholder}
              disabled={field.disabled}
              validateItem={itemValidate}
              onBeforeOpen={field.onBeforeOpen}
              onChange={(next) => onChange(field.key, next)}
            />
          );
        } else if (field.type === 'password' || field.secret) {
          const isRedacted = rawVal === REDACTED_TOKEN;
          const revealed = Boolean(revealedKeys[field.key]);
          control = (
            <div class="ty-secret-wrap">
              <input
                id={fieldId}
                type={revealed ? 'text' : 'password'}
                class="ty-input mono"
                autoComplete="new-password"
                data-1p-ignore="true"
                data-lpignore="true"
                value={isRedacted ? '' : String(rawVal ?? '')}
                placeholder={
                  isRedacted
                    ? tr(
                        'Сохранён (введите новое значение для замены)',
                        'Saved (enter a new value to replace)',
                      )
                    : field.placeholder
                }
                disabled={field.disabled}
                onInput={(event) =>
                  onChange(
                    field.key,
                    (event.currentTarget as HTMLInputElement).value,
                  )
                }
              />
              <button
                type="button"
                class="btn btn-sm ty-secret-toggle"
                disabled={field.disabled}
                aria-label={
                  revealed
                    ? tr('Скрыть значение', 'Hide value')
                    : tr('Показать значение', 'Show value')
                }
                aria-pressed={revealed}
                onClick={() => toggleReveal(field.key)}
              >
                <IconEye size={14} />
              </button>
            </div>
          );
        } else {
          control = (
            <input
              id={fieldId}
              type="text"
              class="ty-input"
              value={String(rawVal ?? '')}
              placeholder={field.placeholder}
              disabled={field.disabled}
              onInput={(event) =>
                onChange(
                  field.key,
                  (event.currentTarget as HTMLInputElement).value,
                )
              }
            />
          );
        }

        return (
          <div key={field.key} class="ty-form-row" data-field-key={field.key}>
            <label class="ty-form-row__label" for={fieldId}>
              {field.label}
            </label>
            <div class="ty-form-row__control">{control}</div>
            {descNode && <div class="ty-form-row__desc">{descNode}</div>}
            {fieldError && (
              <div class="ty-form-row__error" role="alert">
                {fieldError}
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}
