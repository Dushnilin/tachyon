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
  labelEn?: string;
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
  uiMode?: string;
  keeneticPolicyMode?: string;
  smartDetectMode?: string;
  lanClients?: Record<string, string>;
  lanDeviceChoicesIp?: MultiSelectChoice[];
  lanDeviceChoicesIpOrMac?: MultiSelectChoice[];
  onRefreshLanDevices?: () => void;
  dnsCacheSize?: number;
  capabilities?: Record<string, unknown>;
}

export interface SettingsFieldSpec {
  /** Exact canonical settings option key for 100% parity checks */
  uciKey: string;
  /** Exact key in Rust GlobalSettings JSON (defaults to uciKey) */
  storeKey?: string;
  type: SchemaFieldType;
  labelRu: string;
  labelEn?: string;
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
  dynamicDesc?: (
    ctx: SettingsSchemaContext,
    values?: Record<string, unknown>,
  ) => string | undefined;
  dynamicDisabled?: (ctx: SettingsSchemaContext) => boolean;
  dynamicOutsideRight?: (
    ctx: SettingsSchemaContext,
  ) => ((val: string) => ComponentChildren) | undefined;
  dynlistClassName?: (ctx: SettingsSchemaContext) => string | undefined;
  inlineDynamicMs?: boolean;
  allowCustom?: boolean;
  showChips?: boolean;
  dynamicOnBeforeOpen?: (ctx: SettingsSchemaContext) => (() => void) | undefined;
  secret?: boolean;
  disabled?: boolean;
  min?: number;
  max?: number;
  step?: number;
  rows?: number;
  fullOnly?: boolean;
  keeneticOnly?: boolean;
  entwareOnly?: boolean;
  hideOnEntware?: boolean;
  capability?: string;
  depends?: (values: Record<string, unknown>) => boolean;
  validate?: (
    value: unknown,
    values: Record<string, unknown>,
    ctx?: SettingsSchemaContext,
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

export function validateHttpUrl(
  optional = true,
): (value: unknown) => true | string {
  return (value: unknown) => {
    const text = String(value ?? '').trim();
    if (!text) return optional ? true : tr('Укажите URL', 'Enter a URL');
    try {
      const parsed = new URL(text);
      if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
        throw new Error('proto');
      }
      return true;
    } catch {
      return tr(
        'Укажите корректный HTTP/HTTPS URL',
        'Enter a valid HTTP/HTTPS URL',
      );
    }
  };
}

function parseIpv4Cidr(raw: string): [number, number] | null {
  const parts = raw.trim().split('/');
  if (parts.length !== 2 || !/^\d{1,2}$/.test(parts[1])) return null;
  const prefix = Number(parts[1]);
  if (prefix < 0 || prefix > 32) return null;
  const octets = parts[0].split('.');
  if (octets.length !== 4) return null;
  let addr = 0;
  for (const o of octets) {
    if (!/^\d{1,3}$/.test(o)) return null;
    const n = Number(o);
    if (n < 0 || n > 255) return null;
    addr = ((addr << 8) | n) >>> 0;
  }
  return [addr, prefix];
}

function expandIpv6(ip: string): number[] | null {
  const halves = ip.split('::');
  if (halves.length > 2) return null;
  const parsePart = (p: string): number[] | null => {
    if (!p) return [];
    const segs = p.split(':');
    const out: number[] = [];
    for (const s of segs) {
      if (!/^[0-9a-fA-F]{1,4}$/.test(s)) return null;
      out.push(parseInt(s, 16));
    }
    return out;
  };
  const left = parsePart(halves[0]);
  if (!left) return null;
  if (halves.length === 1) return left.length === 8 ? left : null;
  const right = parsePart(halves[1]);
  if (!right || left.length + right.length >= 8) return null;
  return [...left, ...new Array<number>(8 - left.length - right.length).fill(0), ...right];
}

function parseIpv6Cidr(raw: string): [bigint, number] | null {
  const parts = raw.trim().split('/');
  if (parts.length !== 2 || !/^\d{1,3}$/.test(parts[1])) return null;
  const prefix = Number(parts[1]);
  if (prefix < 0 || prefix > 128) return null;
  const groups = expandIpv6(parts[0]);
  if (!groups) return null;
  let addr = 0n;
  for (const g of groups) {
    addr = (addr << 16n) | BigInt(g);
  }
  return [addr, prefix];
}

function cidrsOverlap(a: string, b: string, family: 4 | 6): boolean {
  if (family === 4) {
    const pa = parseIpv4Cidr(a);
    const pb = parseIpv4Cidr(b);
    if (!pa || !pb) return false;
    const minPrefix = Math.min(pa[1], pb[1]);
    if (minPrefix === 0) return true;
    const mask = (~0 << (32 - minPrefix)) >>> 0;
    return ((pa[0] & mask) >>> 0) === ((pb[0] & mask) >>> 0);
  }
  const pa = parseIpv6Cidr(a);
  const pb = parseIpv6Cidr(b);
  if (!pa || !pb) return false;
  const shift = BigInt(128 - Math.min(pa[1], pb[1]));
  return (pa[0] >> shift) === (pb[0] >> shift);
}

export function validateCidrNoOverlap(
  family: 4 | 6,
  otherKey: string,
  otherDefault: string,
  overlapRu: string,
  overlapEn: string,
): (value: unknown, values: Record<string, unknown>) => true | string {
  return (value: unknown, values: Record<string, unknown>) => {
    const text = String(value ?? '').trim();
    if (!text) return true;
    const parsed = family === 4 ? parseIpv4Cidr(text) : parseIpv6Cidr(text);
    if (!parsed) {
      return family === 4
        ? tr('Некорректный IPv4 CIDR (пример: 198.18.0.0/15)', 'Invalid IPv4 CIDR (e.g. 198.18.0.0/15)')
        : tr('Некорректный IPv6 CIDR (пример: 2001:2::/48)', 'Invalid IPv6 CIDR (e.g. 2001:2::/48)');
    }
    const other = String(values[otherKey] ?? '').trim() || otherDefault;
    if (other && cidrsOverlap(text, other, family)) {
      return tr(overlapRu, overlapEn);
    }
    return true;
  };
}

export function validateTimeHHMM(value: unknown): true | string {
  const text = String(value ?? '').trim();
  if (!text) return true;
  if (!/^([01]?[0-9]|2[0-3]):[0-5][0-9]$/.test(text)) {
    return tr('Формат времени: ЧЧ:ММ (24ч, например 04:00)', 'Time format: HH:MM (24h, e.g. 04:00)');
  }
  return true;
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

const DNS_SCHEMES = /^(?:udp|tcp|tls|https|http|quic|h3|tdns):\/\//i;
const IPV4_OR_HOST_RE = /^[a-z0-9.-]+$/i;
const IPV6_BRACKET_RE = /^\[[0-9a-f:]+\](?::(\d{1,5}))?$/i;
const IPV6_BARE_RE = /^[0-9a-f:]+$/i;

function isValidPort(p?: string): boolean {
  return !p || (Number(p) >= 1 && Number(p) <= 65535);
}

export function validateDnsServer(raw: string): true | string {
  const s = raw.trim();
  const invalid = tr('Некорректный адрес DNS-сервера', 'Invalid DNS server address');
  if (!s || /\s/.test(s)) return invalid;
  if (/^https?:\/\//i.test(s)) {
    try {
      return new URL(s).hostname ? true : invalid;
    } catch {
      return invalid;
    }
  }
  const hasScheme = DNS_SCHEMES.test(s);
  if (s.includes('://') && !hasScheme) return invalid;
  const body = hasScheme ? s.slice(s.indexOf('://') + 3).split('/')[0] : s.split('/')[0];
  if (!body) return invalid;
  const br = body.match(IPV6_BRACKET_RE);
  if (br) return isValidPort(br[1]) ? true : invalid;
  const parts = body.split(':');
  if (parts.length > 2) return IPV6_BARE_RE.test(body) ? true : invalid;
  if (!parts[0] || !IPV4_OR_HOST_RE.test(parts[0])) return invalid;
  if (parts.length === 2 && (!/^\d{1,5}$/.test(parts[1]) || !isValidPort(parts[1]))) return invalid;
  return true;
}

export function validateDnsServerList(
  value: unknown,
  requireNonEmpty = true,
): true | string {
  if (Array.isArray(value)) {
    const list = value.map((item) => String(item ?? '').trim()).filter(Boolean);
    if (requireNonEmpty && list.length === 0) {
      return tr('Добавьте хотя бы один DNS-сервер', 'Add at least one DNS server');
    }
    for (const item of list) {
      const v = validateDnsServer(item);
      if (v !== true) return v;
    }
    return true;
  }
  const text = String(value ?? '').trim();
  if (!text) {
    return requireNonEmpty
      ? tr('Добавьте хотя бы один DNS-сервер', 'Add at least one DNS server')
      : true;
  }
  return validateDnsServer(text);
}

export function tunnelSectionSelectOptions(
  ctx: SettingsSchemaContext,
  includeEmpty?: { labelRu: string; labelEn: string },
): SelectOption[] {
  const blocked = new Set(['block', 'bypass', 'direct', 'dns', 'desync', 'hosts']);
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
    if (spec.hideOnEntware && ctx.isEntware) {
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
          label: tr(o.labelRu, o.labelEn ?? o.labelRu),
        }));
    const choices = spec.dynamicChoices
      ? spec.dynamicChoices(ctx)
      : spec.choices?.map((c) => ({
          value: c.value,
          label: tr(c.labelRu, c.labelEn ?? c.labelRu),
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
    const disabled = spec.dynamicDisabled ? spec.dynamicDisabled(ctx) : spec.disabled;
    out.push({
      key,
      label: tr(spec.labelRu, spec.labelEn ?? spec.labelRu),
      type: spec.type,
      placeholder,
      description,
      disabled,
      secret: spec.secret,
      options,
      choices,
      dynlistChoices,
      dynlistClassName: spec.dynlistClassName?.(ctx),
      inlineDynamicMs: spec.inlineDynamicMs,
      renderItemOutsideRight: spec.dynamicOutsideRight?.(ctx),
      allowCustom: spec.allowCustom,
      showChips: spec.showChips,
      onBeforeOpen: spec.dynamicOnBeforeOpen?.(ctx),
      min: spec.min,
      max: spec.max,
      step: spec.step,
      rows: spec.rows,
      depends: spec.depends,
      validate: spec.validate
        ? (value, values) => spec.validate!(value, values, ctx)
        : undefined,
    });
  }
  return out;
}
