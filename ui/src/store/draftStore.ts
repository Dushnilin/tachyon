import { useEffect, useState } from 'preact/hooks';
import { endpoints } from '../api/endpoints';
import type {
  ApplyBatchPayload,
  DraftScope,
  JsonRecord,
  SecretsPayload,
  StoreSnapshot,
} from '../api/types';

export const DRAFT_SCOPES: readonly DraftScope[] = [
  'settings',
  'telegram',
  'guest_mode',
];

export const SECRET_SETTINGS_FIELDS = [
  'agent_api_token',
  'yacd_secret_key',
  'clash_api_secret',
  'server_subscription_token',
] as const;

export type SecretSettingsField = (typeof SECRET_SETTINGS_FIELDS)[number];

const SECRET_SETTINGS_SET = new Set<string>(SECRET_SETTINGS_FIELDS);
const REDACTED_SENTINEL = '[REDACTED]';

export interface DraftDiffItem {
  scope: DraftScope;
  key: string;
  before: unknown;
  after: unknown;
  beforeDisplay: string;
  afterDisplay: string;
  sensitive: boolean;
}

type Listener = () => void;

const MAX_DISPLAY_CHARS = 120;

export function isSensitiveFieldName(field: string): boolean {
  const k = String(field || '')
    .trim()
    .toLowerCase();
  if (!k) return false;
  if (k === 'awg_disable_cookies') return false;
  return (
    k === 'key' ||
    k.includes('password') ||
    k.includes('secret') ||
    k.includes('token') ||
    k.includes('private_key') ||
    k.includes('preshared_key') ||
    k.includes('header_protection_key') ||
    k.includes('psk') ||
    k.includes('uuid') ||
    k.includes('auth_key') ||
    k.includes('api_key') ||
    k.includes('cookie') ||
    k.includes('short_id')
  );
}

function isRedactedSentinel(value: unknown): boolean {
  return typeof value === 'string' && value.trim() === REDACTED_SENTINEL;
}

function isEmptyRawValue(raw: unknown): boolean {
  if (raw === null || raw === undefined) return true;
  if (typeof raw === 'string') return raw.length === 0;
  if (Array.isArray(raw)) return raw.length === 0;
  return false;
}

function truncateValue(input: string, maxChars = MAX_DISPLAY_CHARS): string {
  if (input.length <= maxChars) return input;
  return `${input.slice(0, maxChars)}...`;
}

function formatDiffValue(field: string, raw: unknown): string {
  if (isSensitiveFieldName(field)) {
    return isEmptyRawValue(raw) ? '' : '***';
  }
  if (raw === null || raw === undefined) return '';
  if (Array.isArray(raw)) {
    if (raw.length === 0) return '[]';
    const joined = raw.map((item) => String(item ?? '')).join(', ');
    return truncateValue(
      raw.length > 4 ? `[${raw.length}]: ${joined}` : `[${joined}]`,
    );
  }
  if (typeof raw === 'object') {
    try {
      return truncateValue(JSON.stringify(raw));
    } catch {
      return '[object]';
    }
  }
  return truncateValue(String(raw));
}

function cloneValue<T>(value: T): T {
  if (Array.isArray(value)) {
    return value.map((item) => cloneValue(item)) as unknown as T;
  }
  if (value && typeof value === 'object') {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
      out[k] = cloneValue(v);
    }
    return out as T;
  }
  return value;
}

function normalizeScalar(raw: unknown): string | number | boolean | null {
  if (raw === null || raw === undefined) return '';
  if (typeof raw === 'boolean') return raw ? '1' : '0';
  if (typeof raw === 'number') return Number.isNaN(raw) ? '' : String(raw);
  if (typeof raw === 'string') {
    if (raw === 'true') return '1';
    if (raw === 'false') return '0';
    return raw;
  }
  return null;
}

function stableStringify(value: unknown): string {
  if (Array.isArray(value)) {
    return `[${value.map((item) => stableStringify(item)).join(',')}]`;
  }
  if (value && typeof value === 'object') {
    const entries = Object.entries(value as Record<string, unknown>).sort(
      ([a], [b]) => a.localeCompare(b),
    );
    return `{${entries
      .map(([k, v]) => `${JSON.stringify(k)}:${stableStringify(v)}`)
      .join(',')}}`;
  }
  const norm = normalizeScalar(value);
  return JSON.stringify(norm !== null ? norm : value);
}

function valuesEqual(a: unknown, b: unknown): boolean {
  if (Array.isArray(a) && Array.isArray(b)) {
    if (a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) {
      if (!valuesEqual(a[i], b[i])) return false;
    }
    return true;
  }
  const normA = normalizeScalar(a);
  const normB = normalizeScalar(b);
  if (normA !== null && normB !== null) {
    return normA === normB;
  }
  return stableStringify(a) === stableStringify(b);
}

function createEmptyScopes(): Record<DraftScope, JsonRecord> {
  return {
    settings: {},
    telegram: {},
    guest_mode: {},
  };
}

let baseline: Record<DraftScope, JsonRecord> = createEmptyScopes();
let overrides: Record<DraftScope, JsonRecord> = createEmptyScopes();
let version = 0;
const listeners = new Set<Listener>();

function emit(): void {
  version += 1;
  for (const listener of listeners) {
    listener();
  }
}

export function initBaseline(storeSnapshot: StoreSnapshot | null | undefined): void {
  const next = createEmptyScopes();
  for (const scope of DRAFT_SCOPES) {
    const raw = storeSnapshot?.[scope];
    if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
      next[scope] = cloneValue(raw);
    }
  }
  baseline = next;
  overrides = createEmptyScopes();
  emit();
}

export function setField(scope: DraftScope, key: string, value: unknown): void {
  if (!key) return;
  const baseVal = baseline[scope][key];
  const keepsRedactedSecret =
    isRedactedSentinel(baseVal) &&
    (isSensitiveFieldName(key) || SECRET_SETTINGS_SET.has(key)) &&
    typeof value === 'string' &&
    value.trim() === '';
  if (isRedactedSentinel(value) || keepsRedactedSecret) {
    if (Object.prototype.hasOwnProperty.call(overrides[scope], key)) {
      delete overrides[scope][key];
      emit();
    }
    return;
  }

  if (valuesEqual(value, baseVal)) {
    if (Object.prototype.hasOwnProperty.call(overrides[scope], key)) {
      delete overrides[scope][key];
      emit();
    }
    return;
  }

  const prevOverride = overrides[scope][key];
  if (
    Object.prototype.hasOwnProperty.call(overrides[scope], key) &&
    valuesEqual(value, prevOverride)
  ) {
    return;
  }

  overrides[scope] = {
    ...overrides[scope],
    [key]: cloneValue(value),
  };
  emit();
}

export function getField<T = unknown>(scope: DraftScope, key: string): T {
  if (Object.prototype.hasOwnProperty.call(overrides[scope], key)) {
    return overrides[scope][key] as T;
  }
  return baseline[scope][key] as T;
}

export function getScopeValues(scope: DraftScope): JsonRecord {
  return {
    ...cloneValue(baseline[scope]),
    ...cloneValue(overrides[scope]),
  };
}

export function resetDraft(): void {
  if (getDirtyCount() === 0) return;
  overrides = createEmptyScopes();
  emit();
}

export function getDiffItems(): DraftDiffItem[] {
  const items: DraftDiffItem[] = [];
  for (const scope of DRAFT_SCOPES) {
    for (const [key, after] of Object.entries(overrides[scope])) {
      if (isRedactedSentinel(after)) continue;
      const before = baseline[scope][key];
      if (isRedactedSentinel(before) && isRedactedSentinel(after)) continue;
      if (valuesEqual(before, after)) continue;
      const sensitive = isSensitiveFieldName(key);
      items.push({
        scope,
        key,
        before,
        after,
        beforeDisplay: formatDiffValue(key, before),
        afterDisplay: formatDiffValue(key, after),
        sensitive,
      });
    }
  }
  return items;
}

export function getDirtyCount(): number {
  return getDiffItems().length;
}

export async function applyAll(): Promise<{ ok: boolean; revision_id?: string }> {
  const diff = getDiffItems();
  if (diff.length === 0) {
    return { ok: true };
  }

  const batchPayload: ApplyBatchPayload = { apply: true };
  const secretsPayload: SecretsPayload = {};
  let hasBatch = false;
  let hasSecrets = false;

  for (const item of diff) {
    if (isRedactedSentinel(item.after)) continue;
    if (item.scope === 'settings' && SECRET_SETTINGS_SET.has(item.key)) {
      secretsPayload[item.key as SecretSettingsField] = String(item.after ?? '');
      hasSecrets = true;
      continue;
    }
    const target = (batchPayload[item.scope] ?? {}) as JsonRecord;
    target[item.key] = cloneValue(item.after);
    batchPayload[item.scope] = target;
    hasBatch = true;
  }

  let revisionId: string | undefined;
  let reloadError: string | undefined;

  // Save secrets before applyBatch so core reload sees updated secrets.
  if (hasSecrets) {
    const secretsResp = await endpoints.secrets.save(secretsPayload);
    if (secretsResp.ok === false) {
      throw new Error(secretsResp.error || 'Failed to save secrets');
    }
    if (secretsResp.reload_error || secretsResp.applied === false) {
      reloadError = secretsResp.reload_error || 'Core reload failed after saving secrets';
    }
    // Immediately promote committed secret keys so a subsequent applyBatch failure
    // does not leave already-persisted secrets marked dirty.
    for (const item of diff) {
      if (item.scope === 'settings' && SECRET_SETTINGS_SET.has(item.key)) {
        const hasVal = String(item.after ?? '').trim().length > 0;
        baseline.settings[item.key] = hasVal ? REDACTED_SENTINEL : '';
        delete overrides.settings[item.key];
      }
    }
    emit();
  }

  if (hasBatch) {
    const batchResp = await endpoints.config.applyBatch(batchPayload);
    if (batchResp.ok === false) {
      throw new Error(batchResp.error || 'Failed to apply configuration');
    }
    if (typeof batchResp.revision_id === 'string' && batchResp.revision_id) {
      revisionId = batchResp.revision_id;
    }
    if (batchResp.reload_error || batchResp.applied === false) {
      reloadError = batchResp.reload_error || 'Core reload failed after saving configuration';
    }
  }

  // Promote committed values into baseline without retaining plaintext secrets.
  for (const item of diff) {
    if (item.scope === 'settings' && SECRET_SETTINGS_SET.has(item.key)) {
      const hasVal = String(item.after ?? '').trim().length > 0;
      baseline.settings[item.key] = hasVal ? REDACTED_SENTINEL : '';
    } else if (isSensitiveFieldName(item.key)) {
      baseline[item.scope][item.key] = isEmptyRawValue(item.after)
        ? ''
        : REDACTED_SENTINEL;
    } else {
      baseline[item.scope][item.key] = cloneValue(item.after);
    }
  }
  overrides = createEmptyScopes();
  emit();

  if (reloadError) {
    throw new Error(`Configuration saved, but reload failed: ${reloadError}`);
  }

  return revisionId ? { ok: true, revision_id: revisionId } : { ok: true };
}

export function subscribeDraft(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useDraft() {
  const [, setTick] = useState(version);
  useEffect(() => {
    setTick(version);
    return subscribeDraft(() => setTick(version));
  }, []);
  const diffItems = getDiffItems();
  return {
    diffItems,
    dirtyCount: diffItems.length,
    initBaseline,
    setField,
    getField,
    getScopeValues,
    resetDraft,
    applyAll,
  };
}

export const draftStore = {
  initBaseline,
  setField,
  getField,
  getScopeValues,
  resetDraft,
  getDiffItems,
  getDirtyCount,
  get dirtyCount(): number {
    return getDirtyCount();
  },
  applyAll,
  subscribe: subscribeDraft,
};
