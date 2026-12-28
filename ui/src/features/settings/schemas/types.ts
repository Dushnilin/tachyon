import type { ComponentChildren } from 'preact';
import type { SchemaField, SchemaFieldType } from '../../../components/SchemaForm';
import type { SelectOption } from '../../../components/Select';
import type { MultiSelectChoice } from '../../../components/SearchableMultiSelect';
import { tr } from '../../../i18n';

export type SettingsSubTab =
  | 'navigation'
  | 'dns'
  | 'network'
  | 'services'
  | 'updates'
  | 'ai'
  | 'advanced';

export interface LocalizedChoice {
  value: string;
  labelRu: string;
  labelEn: string;
}

export interface SettingsSchemaContext {
  sections: Array<{ id: string; label: string; action?: string }>;
  interfaces: string[];
  clashUiUrl: string;
  presetLists?: Array<{ value: string; labelRu: string; labelEn: string }>;
  dnsType?: string;
  dnsSpeedPill?: (server: string) => ComponentChildren;
  dnsSpeedEnabled?: boolean;
  failClosedSections?: string[];
  isFullAvailable?: boolean;
  isKeenetic?: boolean;
  isEntware?: boolean;
  capabilities?: Record<string, unknown>;
}

export interface SettingsFieldSpec {
  /** Exact canonical settings option key for 100% parity checks */
  uciKey: string;
  /** Exact key in Rust GlobalSettings JSON (defaults to uciKey) */
  storeKey?: string;
  type: SchemaFieldType;
  labelRu: string;
  labelEn: string;
  descRu?: string;
  descEn?: string;
  placeholder?: string;
  placeholderRu?: string;
  placeholderEn?: string;
  defaultValue?: unknown;
  options?: LocalizedChoice[];
  choices?: LocalizedChoice[];
  dynlistChoices?: Record<string, string>;
  dynamicOptions?: (ctx: SettingsSchemaContext) => SelectOption[];
  dynamicChoices?: (ctx: SettingsSchemaContext) => MultiSelectChoice[];
  dynamicDynlistChoices?: (ctx: SettingsSchemaContext) => Record<string, string>;
  dynamicDesc?: (ctx: SettingsSchemaContext) => string | undefined;
  dynamicOutsideRight?: (
    ctx: SettingsSchemaContext,
  ) => ((val: string) => ComponentChildren) | undefined;
  dynlistClassName?: (ctx: SettingsSchemaContext) => string | undefined;
  inlineDynamicMs?: boolean;
  allowCustom?: boolean;
  showChips?: boolean;
  secret?: boolean;
  disabled?: boolean;
  min?: number;
  max?: number;
  step?: number;
  rows?: number;
  fullOnly?: boolean;
  keeneticOnly?: boolean;
  entwareOnly?: boolean;
  capability?: string;
  depends?: (values: Record<string, unknown>) => boolean;
  validate?: (
    value: unknown,
    values: Record<string, unknown>,
  ) => true | string;
}

export interface SettingsTabMeta {
  id: SettingsSubTab;
  navKey: `settings:${SettingsSubTab}`;
  titleRu: string;
  titleEn: string;
  subtitleRu: string;
  subtitleEn: string;
}

export function isTruthy(value: unknown): boolean {
  return (
    value === true ||
    value === 1 ||
    value === '1' ||
    value === 'true' ||
    value === 'yes' ||
    value === 'on'
  );
}

export function asText(value: unknown, fallback = ''): string {
  if (value === null || value === undefined) return fallback;
  return String(value);
}

export function validateRange(
  min: number,
  max: number,
  optional = true,
): (value: unknown) => true | string {
  return (value: unknown) => {
    if (optional && (value === '' || value === null || value === undefined)) {
      return true;
    }
    const num = Number(value);
    if (!Number.isFinite(num) || num < min || num > max) {
      return tr(
        `Введите значение от ${min} до ${max}`,
        `Enter a value between ${min} and ${max}`,
      );
    }
    return true;
  };
}

export function validateMin(
  min: number,
  optional = true,
): (value: unknown) => true | string {
  return (value: unknown) => {
    if (optional && (value === '' || value === null || value === undefined)) {
      return true;
    }
    const num = Number(value);
    if (!Number.isFinite(num) || num < min) {
      return tr(
        `Значение должно быть не меньше ${min}`,
        `Value must be at least ${min}`,
      );
    }
    return true;
  };
}

export function validatePort(optional = true): (value: unknown) => true | string {
  return validateRange(1, 65535, optional);
}

export function validateDuration(
  optional = true,
): (value: unknown) => true | string {
  return (value: unknown) => {
    const text = String(value ?? '').trim();
    if (!text) return optional ? true : tr('Укажите длительность', 'Enter a duration');
    if (!/^\d+(ms|s|m|h|d)?$/i.test(text)) {
      return tr(
        'Формат длительности: например 30m, 12h, 1d',
        'Duration format: e.g. 30m, 12h, 1d',
      );
    }
    return true;
  };
}

export function validateIpOrHost(
  optional = true,
): (value: unknown) => true | string {
  return (value: unknown) => {
    const text = String(value ?? '').trim();
    if (!text) return optional ? true : tr('Укажите адрес', 'Enter an address');
    if (/\s/.test(text)) {
      return tr('Адрес не должен содержать пробелы', 'Address must not contain spaces');
    }
    return true;
  };
}

export function sectionSelectOptions(
  ctx: SettingsSchemaContext,
  includeEmpty?: { labelRu: string; labelEn: string },
): SelectOption[] {
  const out: SelectOption[] = [];
  if (includeEmpty) {
    out.push({ value: '', label: tr(includeEmpty.labelRu, includeEmpty.labelEn) });
  }
  for (const sec of ctx.sections) {
    out.push({ value: sec.id, label: sec.label || sec.id });
  }
  return out;
}

export function tunnelSectionSelectOptions(
  ctx: SettingsSchemaContext,
  includeEmpty?: { labelRu: string; labelEn: string },
): SelectOption[] {
  const blocked = new Set(['block', 'bypass', 'direct', 'dns', 'desync']);
  const filtered = ctx.sections.filter(
    (s) => !s.action || !blocked.has(s.action.toLowerCase()),
  );
  const out: SelectOption[] = [];
  if (includeEmpty) {
    out.push({ value: '', label: tr(includeEmpty.labelRu, includeEmpty.labelEn) });
  }
  for (const sec of filtered) {
    out.push({ value: sec.id, label: sec.label || sec.id });
  }
  return out;
}

export function interfaceSelectOptions(
  ctx: SettingsSchemaContext,
  fallback: string[] = ['br-lan', 'wan'],
): SelectOption[] {
  const names = ctx.interfaces.length > 0 ? ctx.interfaces : fallback;
  return names.map((n) => ({ value: n, label: n }));
}

export function buildSettingsFields(
  specs: readonly SettingsFieldSpec[],
  ctx: SettingsSchemaContext,
): SchemaField[] {
  const out: SchemaField[] = [];
  for (const spec of specs) {
    if (spec.fullOnly && ctx.isFullAvailable === false) {
      continue;
    }
    if (spec.keeneticOnly && !ctx.isKeenetic) {
      continue;
    }
    if (spec.entwareOnly && !ctx.isEntware) {
      continue;
    }
    if (spec.capability && ctx.capabilities) {
      const capVal = ctx.capabilities[spec.capability];
      if (capVal === false || capVal === 0 || capVal === '0') {
        continue;
      }
    }
    const key = spec.storeKey ?? spec.uciKey;
    const options = spec.dynamicOptions
      ? spec.dynamicOptions(ctx)
      : spec.options?.map((o) => ({
          value: o.value,
          label: tr(o.labelRu, o.labelEn),
        }));
    const choices = spec.dynamicChoices
      ? spec.dynamicChoices(ctx)
      : spec.choices?.map((c) => ({
          value: c.value,
          label: tr(c.labelRu, c.labelEn),
        }));
    const dynlistChoices = spec.dynamicDynlistChoices
      ? spec.dynamicDynlistChoices(ctx)
      : spec.dynlistChoices;
    const description = spec.dynamicDesc
      ? spec.dynamicDesc(ctx)
      : spec.descRu || spec.descEn
        ? tr(spec.descRu ?? spec.descEn ?? '', spec.descEn ?? spec.descRu ?? '')
        : undefined;
    const placeholder =
      spec.placeholderRu || spec.placeholderEn
        ? tr(
            spec.placeholderRu ?? spec.placeholderEn ?? '',
            spec.placeholderEn ?? spec.placeholderRu ?? '',
          )
        : spec.placeholder;
    out.push({
      key,
      label: tr(spec.labelRu, spec.labelEn),
      type: spec.type,
      placeholder,
      description,
      disabled: spec.disabled,
      secret: spec.secret,
      options,
      choices,
      dynlistChoices,
      dynlistClassName: spec.dynlistClassName?.(ctx),
      inlineDynamicMs: spec.inlineDynamicMs,
      renderItemOutsideRight: spec.dynamicOutsideRight?.(ctx),
      allowCustom: spec.allowCustom,
      showChips: spec.showChips,
      min: spec.min,
      max: spec.max,
      step: spec.step,
      rows: spec.rows,
      depends: spec.depends,
      validate: spec.validate,
    });
  }
  return out;
}
