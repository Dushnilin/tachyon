// @ts-nocheck
/* eslint-disable */
export interface ServiceCatalogItem {
  id: string;
  title: string;
  group?: string;
  tier?: string;
  confidence?: string;
  has_deep_probes?: boolean;
  advisory_note?: string;
}

export interface WarpAutoServiceCheck {
  check_id: string;
  ok: boolean;
  required?: boolean;
  status_code?: number;
  elapsed_ms?: number;
  bytes_transferred?: number;
  confidence?: string;
  error?: string;
}

export interface WarpAutoServiceEval {
  service_id: string;
  status: string;
  profile_version?: string;
  profile_tier?: string;
  confidence?: string;
  checked_unix?: number;
  latency_ms?: number;
  jitter_ms?: number;
  loss_pct?: number;
  failure_reason?: string;
  confidence_note?: string;
  verified_aspects?: string[];
  unverified_aspects?: string[];
  verification_scope?: string;
  checks?: WarpAutoServiceCheck[];
}

export interface WarpAutoSlotStatus {
  slot: number;
  tag: string;
  protocol?: string;
  endpoint?: string;
  colo?: string;
  colo_country?: string;
  exit_country?: string;
  latency_ms?: number;
  jitter_ms?: number;
  loss_pct?: number;
  health?: string;
  pinned?: boolean;
  manually_selected?: boolean;
  failover_bound?: boolean;
  service_and_matched?: boolean;
  service_any_matched?: boolean;
  service_evaluations?: Record<string, WarpAutoServiceEval>;
}

export interface ServiceBadgePresentation {
  label: string;
  kind:
    | 'verified'
    | 'partial'
    | 'generic'
    | 'insufficient'
    | 'not_tested'
    | 'stale'
    | 'unknown'
    | 'failed'
    | 'untested';
  bg: string;
  fg: string;
  border?: string;
  isGenericLimited: boolean;
}

export const FALLBACK_SERVICE_CATALOG: ServiceCatalogItem[] = [
  {
    id: 'telegram',
    title: 'Telegram',
    group: 'curated',
    tier: 'service_specific_app',
    confidence: 'high',
    has_deep_probes: true,
    advisory_note: '5-DC MTProto req_pq_multi + Web/API HTTPS',
  },
  {
    id: 'discord',
    title: 'Discord',
    group: 'curated',
    tier: 'service_specific_app',
    confidence: 'limited_auth',
    has_deep_probes: true,
    advisory_note: 'REST + WSS Upgrade verified; Voice UDP requires auth',
  },
  {
    id: 'youtube',
    title: 'YouTube',
    group: 'curated',
    tier: 'service_specific_app',
    confidence: 'limited_auth',
    has_deep_probes: true,
    advisory_note:
      'Control-plane & GGC mapping verified; videoplayback unverified without session',
  },
  {
    id: 'openai',
    title: 'OpenAI / ChatGPT',
    group: 'curated',
    tier: 'service_specific_app',
    confidence: 'high',
    has_deep_probes: true,
  },
  {
    id: 'github',
    title: 'GitHub',
    group: 'curated',
    tier: 'service_specific_app',
    confidence: 'high',
    has_deep_probes: true,
  },
  {
    id: 'whatsapp',
    title: 'WhatsApp',
    group: 'curated',
    tier: 'service_specific_app',
    confidence: 'medium',
    has_deep_probes: true,
  },
  {
    id: 'reddit',
    title: 'Reddit',
    group: 'curated',
    tier: 'service_specific_app',
    confidence: 'medium',
    has_deep_probes: true,
  },
];

export function parseServiceCsv(
  raw: string | string[] | null | undefined,
): string[] {
  const parts = Array.isArray(raw) ? raw : raw ? [String(raw)] : [];
  const out: string[] = [];
  for (const item of parts) {
    for (const tok of String(item).split(/[,;\s]+/)) {
      const clean = tok.trim().toLowerCase();
      if (clean && !out.includes(clean)) out.push(clean);
    }
  }
  return out;
}

export function formatServiceCsv(ids: string[]): string {
  return parseServiceCsv(ids).join(',');
}

export function filterServiceCatalog(
  items: ServiceCatalogItem[],
  query: string,
  includeGenericTrs = true,
): ServiceCatalogItem[] {
  const q = query.trim().toLowerCase();
  const base =
    Array.isArray(items) && items.length > 0 ? items : FALLBACK_SERVICE_CATALOG;
  return base.filter((it) => {
    const isGeneric =
      it.tier === 'generic_trs_limited' || it.has_deep_probes === false;
    if (!includeGenericTrs && isGeneric) return false;
    if (!q) return true;
    return (
      it.id.toLowerCase().includes(q) ||
      String(it.title || '')
        .toLowerCase()
        .includes(q) ||
      String(it.group || '')
        .toLowerCase()
        .includes(q) ||
      String(it.tier || '')
        .toLowerCase()
        .includes(q)
    );
  });
}

export function ttlForServiceStatus(status: string): number {
  switch (String(status || '').trim()) {
    case 'verified_profile':
      return 3600;
    case 'reachable_generic':
      return 1800;
    case 'partial':
      return 900;
    case 'failed':
      return 300;
    case 'insufficient_data':
    case 'unknown':
      return 60;
    default:
      return 0;
  }
}

export function classifyServiceBadge(
  ev?: WarpAutoServiceEval | null,
  catalogItem?: ServiceCatalogItem | null,
): ServiceBadgePresentation {
  const tier = String(ev?.profile_tier || catalogItem?.tier || '');
  const conf = String(ev?.confidence || catalogItem?.confidence || '');
  const scope = String(ev?.verification_scope || '');
  const isGenericLimited =
    tier === 'generic_trs_limited' || conf === 'limited_generic';
  const st = String(ev?.status || 'untested');

  if (
    st === 'reachable_generic' ||
    (st === 'verified_profile' && isGenericLimited)
  ) {
    return {
      label: 'TRS Generic (Limited)',
      kind: 'generic',
      bg: 'var(--warn-soft, rgba(255, 159, 10, 0.13))',
      fg: 'var(--warn, #ff9f0a)',
      border: 'var(--warn-border, rgba(255, 159, 10, 0.35))',
      isGenericLimited: true,
    };
  }
  if (st === 'verified_profile') {
    if (
      scope === 'infra_and_cdn_only' ||
      scope === 'url_acquisition_bot_gated'
    ) {
      return {
        label: 'API & CDN (No Playback)',
        kind: 'partial',
        bg: 'var(--warn-soft, rgba(255, 159, 10, 0.13))',
        fg: 'var(--warn, #ff9f0a)',
        border: 'var(--warn-border, rgba(255, 159, 10, 0.35))',
        isGenericLimited: false,
      };
    }
    if (scope === 'media_transfer_failed') {
      return {
        label: 'API OK (Media Failed)',
        kind: 'partial',
        bg: 'var(--warn-soft, rgba(255, 159, 10, 0.13))',
        fg: 'var(--warn, #ff9f0a)',
        border: 'var(--warn-border, rgba(255, 159, 10, 0.35))',
        isGenericLimited: false,
      };
    }
    if (scope === 'app_without_voice') {
      return {
        label: 'App OK (No Voice)',
        kind: 'verified',
        bg: 'var(--success-soft, rgba(48, 209, 88, 0.13))',
        fg: 'var(--success, #30d158)',
        border: 'var(--success-border, rgba(48, 209, 88, 0.34))',
        isGenericLimited: false,
      };
    }
    return {
      label: 'Verified',
      kind: 'verified',
      bg: 'var(--success-soft, rgba(48, 209, 88, 0.13))',
      fg: 'var(--success, #30d158)',
      border: 'var(--success-border, rgba(48, 209, 88, 0.34))',
      isGenericLimited: false,
    };
  }
  if (st === 'partial') {
    return {
      label: 'Partial',
      kind: 'partial',
      bg: 'var(--warn-soft, rgba(255, 159, 10, 0.13))',
      fg: 'var(--warn, #ff9f0a)',
      border: 'var(--warn-border, rgba(255, 159, 10, 0.35))',
      isGenericLimited,
    };
  }
  if (st === 'insufficient_data') {
    return {
      label: 'Insufficient Data',
      kind: 'insufficient',
      bg: 'var(--warn-soft, rgba(255, 159, 10, 0.13))',
      fg: 'var(--warn, #ff9f0a)',
      border: 'var(--warn-border, rgba(255, 159, 10, 0.35))',
      isGenericLimited,
    };
  }
  if (st === 'not_tested') {
    return {
      label: 'Not Tested',
      kind: 'not_tested',
      bg: 'var(--surface2, rgba(148, 163, 184, 0.12))',
      fg: 'var(--text2, #a1a1a6)',
      border: 'var(--border, rgba(255, 255, 255, 0.08))',
      isGenericLimited,
    };
  }
  if (st === 'stale') {
    return {
      label: 'Stale',
      kind: 'stale',
      bg: 'var(--surface2, rgba(148, 163, 184, 0.12))',
      fg: 'var(--text2, #a1a1a6)',
      border: 'var(--border, rgba(255, 255, 255, 0.08))',
      isGenericLimited,
    };
  }
  if (st === 'unknown') {
    return {
      label: 'Unknown',
      kind: 'unknown',
      bg: 'var(--surface2, rgba(148, 163, 184, 0.12))',
      fg: 'var(--text2, #a1a1a6)',
      border: 'var(--border, rgba(255, 255, 255, 0.08))',
      isGenericLimited,
    };
  }
  if (st === 'failed') {
    return {
      label: 'Failed',
      kind: 'failed',
      bg: 'var(--danger-soft, rgba(255, 69, 58, 0.13))',
      fg: 'var(--danger, #ff453a)',
      border: 'var(--danger-border, rgba(255, 69, 58, 0.36))',
      isGenericLimited,
    };
  }
  return {
    label: 'Untested',
    kind: 'untested',
    bg: 'var(--surface2, rgba(148, 163, 184, 0.12))',
    fg: 'var(--text2, #a1a1a6)',
    border: 'var(--border, rgba(255, 255, 255, 0.08))',
    isGenericLimited,
  };
}

export function summarizePoolServiceMatches(
  slots: WarpAutoSlotStatus[],
  selectedServices: string[],
  matchMode: string,
  nowUnix = 0,
): {
  qualified: number;
  partial: number;
  stale: number;
  untested: number;
  total: number;
} {
  const active = (slots || []).filter(
    (s) => s && s.endpoint && s.health !== 'empty',
  );
  const svcs = parseServiceCsv(selectedServices);
  if (svcs.length === 0) {
    const healthy = active.filter((s) => s.health === 'healthy').length;
    return {
      qualified: healthy,
      partial: 0,
      stale: 0,
      untested: 0,
      total: active.length,
    };
  }
  const modeAny =
    String(matchMode || '')
      .trim()
      .toLowerCase() === 'any';
  let qualified = 0;
  let partial = 0;
  let stale = 0;
  let untested = 0;
  for (const s of active) {
    const evals =
      s.service_evaluations && typeof s.service_evaluations === 'object'
        ? s.service_evaluations
        : null;
    const hasAnyEvalRecord = Boolean(evals && Object.keys(evals).length > 0);
    if (!hasAnyEvalRecord) {
      const ok = modeAny
        ? Boolean(s.service_any_matched)
        : Boolean(s.service_and_matched);
      if (ok && s.health === 'healthy') {
        qualified += 1;
      } else if (s.service_any_matched) {
        partial += 1;
      } else {
        untested += 1;
      }
      continue;
    }

    let passCnt = 0;
    let partialFound = false;
    let slotStale = false;
    let slotUntested = false;
    for (const sid of svcs) {
      const ev = evals ? evals[sid] : undefined;
      if (!ev || ev.status === 'not_tested' || ev.status === 'untested') {
        slotUntested = true;
        continue;
      }
      const ttl = ttlForServiceStatus(ev.status);
      const checked = Number(ev.checked_unix || 0);
      const expired =
        ev.status === 'stale' ||
        (nowUnix > 0 && (checked <= 0 || ttl <= 0 || nowUnix - checked > ttl));
      if (expired) {
        slotStale = true;
        continue;
      }
      if (
        ev.status === 'verified_profile' ||
        ev.status === 'reachable_generic'
      ) {
        passCnt += 1;
      } else if (
        ev.status === 'partial' ||
        ev.status === 'insufficient_data' ||
        ev.status === 'unknown'
      ) {
        partialFound = true;
      }
    }

    if (slotStale) stale += 1;
    if (slotUntested) untested += 1;
    const andMatched = passCnt === svcs.length;
    const anyMatched = passCnt > 0;
    const matched = modeAny ? anyMatched : andMatched;
    if (matched && s.health === 'healthy') {
      qualified += 1;
    } else if (!matched && (anyMatched || partialFound)) {
      partial += 1;
    }
  }
  return { qualified, partial, stale, untested, total: active.length };
}

export function buildDeployPayload(
  sourceId: string,
  mode: 'section' | 'balancer',
  targetId: string,
  slots?: number[],
): Record<string, unknown> {
  const payload: Record<string, unknown> = {
    source_id: sourceId.trim(),
    mode,
    target_id: targetId.trim(),
  };
  if (Array.isArray(slots) && slots.length > 0) {
    payload.slots = slots;
  }
  return payload;
}

export interface WarpAutoErrorBanner {
  summary: string;
  details: string;
}

export function formatWarpAutoErrorBanner(raw: string): WarpAutoErrorBanner {
  const normalized = String(raw || '')
    .replace(/\r\n/g, '\n')
    .trim();
  if (!normalized) {
    return { summary: '', details: '' };
  }
  const lines = normalized
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean);
  const firstLine = lines[0] || normalized;
  const hasTechTrace =
    lines.length > 1 ||
    normalized.length > 140 ||
    /\b(stderr:|curl:|exit\s+\d+)/i.test(normalized);
  if (!hasTechTrace) {
    return { summary: firstLine, details: '' };
  }
  let head = firstLine;
  const stderrIdx = firstLine.search(/\bstderr:/i);
  if (stderrIdx >= 12) {
    head = firstLine
      .slice(0, stderrIdx)
      .replace(/[:;\s-]+$/, '')
      .trim();
  }
  const summary =
    head.length > 140 ? `${head.slice(0, 137).trimEnd()}...` : head;
  return {
    summary,
    details: normalized,
  };
}

export const WARP_AUTO_DEFAULT_MASQUE_SNI =
  'consumer-masque.cloudflareclient.com';

export const WARP_AUTO_DEFAULT_AWG_I1 =
  '<r 2><b 0x858000010001000000000669636c6f756403636f6d0000010001c00c000100010000105a00044d583737>';

export const WARP_AUTO_AWG20_DEFAULTS = {
  jc: '4',
  jmin: '40',
  jmax: '70',
  s1: '0',
  s2: '0',
  h1: '1',
  h2: '2',
  h3: '3',
  h4: '4',
  mtu: '1280',
} as const;

export const WARP_AUTO_AWG31_DEFAULTS = {
  jc: '16',
  jmin: '40',
  jmax: '120',
  s1: '0',
  s2: '0',
  s3: '0',
  s4: '0',
  h1: '1',
  h2: '2',
  h3: '3',
  h4: '4',
  mtu: '1280',
  i1: WARP_AUTO_DEFAULT_AWG_I1,
  content_padding_addition: '16-128',
  random_trailers: true,
} as const;

export const WARP_AUTO_OVERRIDE_OPTION_KEYS = [
  'warp_auto_sni',
  'warp_auto_awg_jc',
  'warp_auto_awg_jmin',
  'warp_auto_awg_jmax',
  'warp_auto_awg_s1',
  'warp_auto_awg_s2',
  'warp_auto_awg_s3',
  'warp_auto_awg_s4',
  'warp_auto_awg_h1',
  'warp_auto_awg_h2',
  'warp_auto_awg_h3',
  'warp_auto_awg_h4',
  'warp_auto_awg_mtu',
  'warp_auto_awg_j1',
  'warp_auto_awg_j2',
  'warp_auto_awg_j3',
  'warp_auto_awg_i1',
  'warp_auto_awg_i2',
  'warp_auto_awg_i3',
  'warp_auto_awg_i4',
  'warp_auto_awg_i5',
] as const;

export type WarpAutoNormalizedProtocol =
  | 'auto'
  | 'awg20'
  | 'awg31'
  | 'masque'
  | 'masque-h2'
  | 'wg';

export interface WarpAutoTransportVisibility {
  protocol: WarpAutoNormalizedProtocol;
  showMasque: boolean;
  showAwgBase: boolean;
  showAwg31: boolean;
  showDualSeparator: boolean;
}

export function normalizeWarpAutoProtocol(
  raw?: string | null,
): WarpAutoNormalizedProtocol {
  const norm = String(raw ?? '')
    .trim()
    .toLowerCase();
  switch (norm) {
    case 'awg2':
    case 'awg20':
    case 'awg2.0':
    case 'amneziawg2':
    case 'amneziawg20':
    case 'amneziawg2.0':
      return 'awg20';
    case 'awg':
    case 'awg31':
    case 'amneziawg':
    case 'amneziawg31':
      return 'awg31';
    case 'masque':
    case 'masque-h3':
    case 'masque_h3':
    case 'h3':
      return 'masque';
    case 'masque-h2':
    case 'masque_h2':
    case 'h2':
      return 'masque-h2';
    case 'wg':
    case 'wireguard':
      return 'wg';
    default:
      return 'auto';
  }
}

export function getWarpAutoTransportVisibility(
  rawProto?: string | null,
): WarpAutoTransportVisibility {
  const protocol = normalizeWarpAutoProtocol(rawProto);
  switch (protocol) {
    case 'masque':
    case 'masque-h2':
      return {
        protocol,
        showMasque: true,
        showAwgBase: false,
        showAwg31: false,
        showDualSeparator: false,
      };
    case 'awg20':
      return {
        protocol,
        showMasque: false,
        showAwgBase: true,
        showAwg31: false,
        showDualSeparator: false,
      };
    case 'awg31':
      return {
        protocol,
        showMasque: false,
        showAwgBase: true,
        showAwg31: true,
        showDualSeparator: false,
      };
    case 'auto':
      return {
        protocol,
        showMasque: true,
        showAwgBase: true,
        showAwg31: true,
        showDualSeparator: true,
      };
    case 'wg':
      return {
        protocol,
        showMasque: false,
        showAwgBase: false,
        showAwg31: false,
        showDualSeparator: false,
      };
  }
}

export function getWarpAutoAwgPlaceholders(rawProto?: string | null) {
  return normalizeWarpAutoProtocol(rawProto) === 'awg20'
    ? WARP_AUTO_AWG20_DEFAULTS
    : WARP_AUTO_AWG31_DEFAULTS;
}

export function formatWarpAutoAwgDefaultsSummary(
  rawProto?: string | null,
): string {
  if (normalizeWarpAutoProtocol(rawProto) === 'awg20') {
    return 'Jc 4 · Jmin 40 · Jmax 70 · S1–S2 0 · H1–H4 1–4 · MTU 1280';
  }
  return 'Jc 16 · Jmin 40 · Jmax 120 · S1–S4 0 · H1–H4 1–4 · MTU 1280 · I1 DNS · Pad 16-128';
}

export function validateWarpAutoOverrideInt(
  val: string | null | undefined,
  min: number,
  max: number,
): boolean {
  const trimmed = String(val ?? '').trim();
  if (!trimmed) return true;
  if (!/^\d+$/.test(trimmed)) return false;
  const n = Number(trimmed);
  return Number.isSafeInteger(n) && n >= min && n <= max;
}

export function validateWarpAutoAwgHInput(val?: string | null): boolean {
  const trimmed = String(val ?? '').trim();
  if (!trimmed) return true;
  const parsePart = (raw: string): number | null => {
    if (!/^-?\d+$/.test(raw)) return null;
    const n = Number(raw);
    if (!Number.isSafeInteger(n)) return null;
    if (n >= 0 && n <= 0xffffffff) return n;
    if (n >= -0x80000000 && n < 0) return n >>> 0;
    return null;
  };
  if (/^-?\d+$/.test(trimmed)) {
    const u = parsePart(trimmed);
    return u !== null && u !== 0;
  }
  const dashIdx = trimmed.indexOf('-', 1);
  if (dashIdx <= 0) return false;
  const left = trimmed.slice(0, dashIdx).trim();
  const right = trimmed.slice(dashIdx + 1).trim();
  if (!left || !right || !/^-?\d+$/.test(left) || !/^-?\d+$/.test(right)) {
    return false;
  }
  const lo = Number(left);
  const hi = Number(right);
  const uLo = parsePart(left);
  const uHi = parsePart(right);
  if (
    !Number.isSafeInteger(lo) ||
    !Number.isSafeInteger(hi) ||
    uLo === null ||
    uHi === null ||
    lo > hi ||
    uLo > uHi
  ) {
    return false;
  }
  return !(uLo === 0 && uHi === 0);
}

export function validateWarpAutoHostname(val?: string | null): boolean {
  const trimmed = String(val ?? '').trim();
  if (!trimmed) return true;
  if (
    trimmed.length > 253 ||
    trimmed.startsWith('-') ||
    trimmed.startsWith('.') ||
    trimmed.endsWith('.') ||
    trimmed.includes('..') ||
    !trimmed.includes('.') ||
    /[^A-Za-z0-9.-]/.test(trimmed)
  ) {
    return false;
  }
  return trimmed
    .split('.')
    .every(
      (lbl) =>
        lbl.length >= 1 &&
        lbl.length <= 63 &&
        !lbl.startsWith('-') &&
        !lbl.endsWith('-'),
    );
}
