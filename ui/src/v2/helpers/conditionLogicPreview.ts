// @ts-nocheck
/* eslint-disable */
export type ConditionCombinationMode =
  | 'and'
  | 'or'
  | 'not'
  | 'expr'
  | 'single'
  | 'none';

export interface ConditionLogicPreviewInput {
  conditionRefs: string[];
  conditionOperator?: string;
  conditionExpression?: string;
  conditionsById: Record<string, Record<string, unknown> | undefined>;
  sectionDirect?: Record<string, unknown>;
}

export interface ConditionLogicPreviewResult {
  visible: boolean;
  mode: ConditionCombinationMode;
  conditionLabels: string[];
  compiledPreview: string;
  hasSourceCondition: boolean;
  hasDestinationCondition: boolean;
  showAndSourceDestWarning: boolean;
}

function normalizeListValues(raw: unknown): string[] {
  if (Array.isArray(raw)) {
    return raw.map((v) => String(v ?? '').trim()).filter(Boolean);
  }
  if (typeof raw === 'string') {
    return raw
      .split(/[\s,;]+/)
      .map((v) => v.trim())
      .filter(Boolean);
  }
  return [];
}

function hasAnyKeyValues(
  obj: Record<string, unknown> | undefined,
  keys: readonly string[],
): boolean {
  if (!obj) return false;
  return keys.some((key) => normalizeListValues(obj[key]).length > 0);
}

const SOURCE_KEYS = [
  'source_ip_cidr',
  'source_ip_cidr_text',
  'source_macs',
  'source_policies',
  'fully_routed_ips',
  'fully_routed_ips_text',
] as const;

const DESTINATION_KEYS = [
  'community_lists',
  'community_subnets',
  'rule_set',
  'rule_set_with_subnets',
  'domain_ip_lists',
  'domain',
  'domain_text',
  'domain_suffix',
  'domain_suffix_text',
  'domain_keyword',
  'domain_keyword_text',
  'domain_regex',
  'domain_regex_text',
  'user_domains',
  'user_domains_text',
  'ip_cidr',
  'ip_cidr_text',
  'geoip_country',
] as const;

export function hasSourceConditionCriteria(
  obj: Record<string, unknown> | undefined,
): boolean {
  return hasAnyKeyValues(obj, SOURCE_KEYS);
}

export function hasDestinationConditionCriteria(
  obj: Record<string, unknown> | undefined,
): boolean {
  return hasAnyKeyValues(obj, DESTINATION_KEYS);
}

export function buildConditionLogicPreview(
  input: ConditionLogicPreviewInput,
): ConditionLogicPreviewResult {
  const refs = (input.conditionRefs || [])
    .map((id) => String(id || '').trim())
    .filter(Boolean);
  const expr = String(input.conditionExpression || '').trim();
  const rawOp = String(input.conditionOperator || 'or')
    .trim()
    .toLowerCase();

  const activeConditions = refs
    .map((id) => ({
      id,
      data: input.conditionsById[id],
    }))
    .filter((entry) => {
      if (!entry.data) return true;
      const enabled = entry.data.enabled;
      return enabled !== '0' && enabled !== 0 && enabled !== false;
    });

  const conditionLabels = activeConditions.map(({ id, data }) => {
    const label = data?.name || data?.label;
    return typeof label === 'string' && label.trim() ? label.trim() : id;
  });

  const hasCondSource = activeConditions.some(({ data }) =>
    hasSourceConditionCriteria(data),
  );
  const hasCondDest = activeConditions.some(({ data }) =>
    hasDestinationConditionCriteria(data),
  );
  const hasDirectSource = hasSourceConditionCriteria(input.sectionDirect);
  const hasDirectDest = hasDestinationConditionCriteria(input.sectionDirect);

  const hasSourceCondition = hasCondSource || hasDirectSource;
  const hasDestinationCondition = hasCondDest || hasDirectDest;

  let mode: ConditionCombinationMode = 'none';
  let compiledPreview = '';

  if (activeConditions.length >= 2) {
    if (expr) {
      mode = 'expr';
      compiledPreview = expr;
    } else if (rawOp === 'and') {
      mode = 'and';
      compiledPreview = conditionLabels.join(' AND ');
    } else if (rawOp === 'not') {
      mode = 'not';
      compiledPreview = `NOT (${conditionLabels.join(' OR ')})`;
    } else {
      mode = 'or';
      compiledPreview = conditionLabels.join(' OR ');
    }
  } else if (activeConditions.length === 1) {
    if (expr) {
      mode = 'expr';
      compiledPreview = expr;
    } else if (rawOp === 'not') {
      mode = 'not';
      compiledPreview = `NOT (${conditionLabels[0] || ''})`;
    } else {
      mode = 'single';
      compiledPreview = conditionLabels[0] || '';
    }
  } else if (hasDirectSource && hasDirectDest) {
    mode = 'and';
    compiledPreview = 'source_ip AND destination';
  }

  const showAndSourceDestWarning =
    hasSourceCondition &&
    hasDestinationCondition &&
    (mode === 'and' || (mode === 'expr' && /\bAND\b/i.test(expr)));

  return {
    visible: activeConditions.length >= 1 || showAndSourceDestWarning,
    mode,
    conditionLabels,
    compiledPreview,
    hasSourceCondition,
    hasDestinationCondition,
    showAndSourceDestWarning,
  };
}
