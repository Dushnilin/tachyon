// @ts-nocheck
/* eslint-disable */
export interface AmneziaEntryMeta {
  name: string;
  endpoint: string;
  protocol: string;
  isVpnLink: boolean;
  raw: string;
}

const AWG_OBFUSCATION_KEY_RE =
  /(?:^|\n)\s*(?:Jc|Jmin|Jmax|S[1-4]|H[1-4]|I[1-5])\s*=/i;
const ENDPOINT_RE = /(?:^|\n)\s*Endpoint\s*=\s*([^\r\n#;]+)/i;

function detectProtocolFromConfigBody(configBody: string): {
  protocol: string;
  isVpnLink: boolean;
  endpoint: string;
} {
  const trimmed = configBody.trim();
  if (/^vpn:\/\//i.test(trimmed)) {
    return {
      protocol: 'Amnezia (vpn://)',
      isVpnLink: true,
      endpoint: '',
    };
  }
  const epMatch = trimmed.match(ENDPOINT_RE);
  const endpoint = epMatch ? epMatch[1].trim() : '';
  const isAwg = AWG_OBFUSCATION_KEY_RE.test(trimmed);
  return {
    protocol: isAwg ? 'AmneziaWG' : 'WireGuard',
    isVpnLink: false,
    endpoint,
  };
}

export function parseAmneziaEntryMeta(
  rawEntry: string,
  index: number,
): AmneziaEntryMeta {
  const raw = String(rawEntry || '').trim();
  const fallbackName = `Config #${index + 1}`;
  if (!raw) {
    return {
      name: fallbackName,
      endpoint: '',
      protocol: 'WireGuard',
      isVpnLink: false,
      raw,
    };
  }

  if (raw.startsWith('{')) {
    try {
      const parsed = JSON.parse(raw) as { name?: unknown; config?: unknown };
      if (parsed && typeof parsed === 'object') {
        const name =
          typeof parsed.name === 'string' && parsed.name.trim()
            ? parsed.name.trim()
            : fallbackName;
        const body =
          typeof parsed.config === 'string' ? parsed.config.trim() : '';
        const info = detectProtocolFromConfigBody(body);
        return {
          name,
          endpoint: info.endpoint,
          protocol: info.protocol,
          isVpnLink: info.isVpnLink,
          raw,
        };
      }
    } catch {
      // Fall through to raw config parsing
    }
  }

  const info = detectProtocolFromConfigBody(raw);
  return {
    name: info.isVpnLink ? `Amnezia #${index + 1}` : fallbackName,
    endpoint: info.endpoint,
    protocol: info.protocol,
    isVpnLink: info.isVpnLink,
    raw,
  };
}

function getAmneziaEntryDedupKey(rawEntry: string): string {
  const trimmed = String(rawEntry || '')
    .replace(/\r\n?/g, '\n')
    .trim();
  if (!trimmed) return '';
  if (trimmed.startsWith('{')) {
    try {
      const parsed = JSON.parse(trimmed) as { config?: unknown };
      if (
        parsed &&
        typeof parsed === 'object' &&
        typeof parsed.config === 'string'
      ) {
        const body = parsed.config.replace(/\r\n?/g, '\n').trim();
        if (body) return `cfg:${body}`;
      }
    } catch {
      // Ignore malformed JSON and fall back to raw key
    }
  }
  return `raw:${trimmed}`;
}

export function dedupeAmneziaEntries(entries: string[]): string[] {
  const out: string[] = [];
  const seenKeys = new Set<string>();
  for (const item of entries) {
    const trimmed = String(item || '').trim();
    if (!trimmed) continue;
    const key = getAmneziaEntryDedupKey(trimmed);
    if (!key || seenKeys.has(key)) continue;
    seenKeys.add(key);
    out.push(trimmed);
  }
  return out;
}

export function removeAmneziaEntryAt(
  entries: string[],
  index: number,
): string[] {
  return entries.filter((_, idx) => idx !== index);
}

export function promoteAmneziaEntryToPrimary(
  entries: string[],
  index: number,
): string[] {
  if (index <= 0 || index >= entries.length) {
    return [...entries];
  }
  const copy = [...entries];
  const [picked] = copy.splice(index, 1);
  return [picked, ...copy];
}

export function applyAmneziaConfTextUpdate(opts: {
  currentConfigs: string[];
  pastedText: string;
  defaultName: string;
  appendMode: boolean;
  splitEntries: (
    raw: string,
    defaultName?: string,
  ) => { vpnLinks: string[]; confBody: string; entries: string[] };
}): { nextConfigs: string[]; clearText: boolean } {
  const trimmed = String(opts.pastedText || '')
    .replace(/\r\n?/g, '\n')
    .trim();
  if (!trimmed) {
    return {
      nextConfigs: dedupeAmneziaEntries(opts.currentConfigs),
      clearText: true,
    };
  }
  const { entries: candidates } = opts.splitEntries(trimmed, opts.defaultName);
  const nextConfigs = opts.appendMode
    ? dedupeAmneziaEntries([...opts.currentConfigs, ...candidates])
    : dedupeAmneziaEntries(candidates);
  return {
    nextConfigs,
    clearText: true,
  };
}

export function applyAmneziaFileUpload(opts: {
  currentConfigs: string[];
  loadedFiles: Array<{ name: string; config: string }>;
  appendMode: boolean;
}): string[] {
  const validEntries = opts.loadedFiles
    .filter((item) => item && String(item.config || '').trim().length > 0)
    .map((item) =>
      JSON.stringify({
        name: String(item.name || '').trim() || 'AmneziaWG',
        config: String(item.config || '')
          .replace(/\r\n?/g, '\n')
          .trim(),
      }),
    );
  if (!validEntries.length) {
    return dedupeAmneziaEntries(opts.currentConfigs);
  }
  return opts.appendMode
    ? dedupeAmneziaEntries([...opts.currentConfigs, ...validEntries])
    : dedupeAmneziaEntries(validEntries);
}

const AWG_MULTI_VALUE_KEYS = new Set([
  'address',
  'local_address',
  'ip',
  'client_ip',
  'allowedips',
  'allowed_ips',
  'dns',
]);

export function splitWgAddresses(raw: unknown): string[] {
  const out: string[] = [];
  for (const part of String(raw || '').split(/[\s,]+/)) {
    const trimmed = part.trim();
    if (trimmed && !out.includes(trimmed)) {
      out.push(trimmed);
    }
  }
  return out;
}

export function stripWgIniInlineComment(rawValue: string): string {
  const trimmed = String(rawValue || '').trim();
  if (!trimmed || trimmed.startsWith('<')) return trimmed;
  const idx = trimmed.search(/[#;]/);
  return idx >= 0 ? trimmed.slice(0, idx).trim() : trimmed;
}

export function parseAwgConfigText(text: unknown): Record<string, string> {
  const kv: Record<string, string> = {};
  for (const raw of String(text || '').split(/\r?\n/)) {
    const trimmed = raw.trim();
    if (!trimmed || trimmed.startsWith('#') || trimmed.startsWith(';')) {
      continue;
    }
    if (/^\[[^\]]+\]$/.test(trimmed)) {
      continue;
    }
    const eq = trimmed.indexOf('=');
    if (eq <= 0) continue;
    const k = trimmed.slice(0, eq).trim().toLowerCase();
    const v = stripWgIniInlineComment(trimmed.slice(eq + 1));
    if (!v) continue;
    if (AWG_MULTI_VALUE_KEYS.has(k) && kv[k]) {
      kv[k] = `${kv[k]}, ${v}`;
    } else {
      kv[k] = v;
    }
  }
  return kv;
}

export function detectAwgVersionFromConf(
  kv: Record<string, string>,
): '2.0' | '3.0' | '3.1' {
  const hasV31Field = [
    'randomtrailers',
    'random_trailers',
    'disablecookies',
    'disable_cookies',
    'rekeyaftertime',
    'rekey_after_time',
    'rekeytimeout',
    'rekey_timeout',
    'rejectaftertime',
    'reject_after_time',
    'keepalivetimeout',
    'keepalive_timeout',
    'maxhandshakeattempts',
    'max_handshake_attempts',
  ].some((k) => kv[k] !== undefined && String(kv[k]).trim() !== '');
  if (hasV31Field) return '3.1';
  const hasV30Field = [
    'headerprotectionkey',
    'header_protection_key',
    'contentpaddingaddition',
    'content_padding_addition',
  ].some((k) => kv[k] !== undefined && String(kv[k]).trim() !== '');
  return hasV30Field ? '3.0' : '2.0';
}

const WARP_AWG_FIELD_PAIRS: ReadonlyArray<[string, string]> = [
  ['awg_version', 'version'],
  ['awg_keepalive', 'keepalive'],
  ['awg_jc', 'jc'],
  ['awg_jmin', 'jmin'],
  ['awg_jmax', 'jmax'],
  ['awg_s1', 's1'],
  ['awg_s2', 's2'],
  ['awg_s3', 's3'],
  ['awg_s4', 's4'],
  ['awg_h1', 'h1'],
  ['awg_h2', 'h2'],
  ['awg_h3', 'h3'],
  ['awg_h4', 'h4'],
  ['awg_i1', 'i1'],
  ['awg_i2', 'i2'],
  ['awg_i3', 'i3'],
  ['awg_i4', 'i4'],
  ['awg_i5', 'i5'],
  ['awg_j1', 'j1'],
  ['awg_j2', 'j2'],
  ['awg_j3', 'j3'],
  ['awg_itime', 'itime'],
  ['awg_content_padding_addition', 'content_padding_addition'],
];

export function extractWarpAwgFields(
  data: Record<string, unknown> | null | undefined,
): Record<string, string> {
  const result: Record<string, string> = {};
  if (!data || typeof data !== 'object') {
    return result;
  }
  for (const [uciKey, altKey] of WARP_AWG_FIELD_PAIRS) {
    const raw =
      data[uciKey] !== undefined && data[uciKey] !== null
        ? data[uciKey]
        : data[altKey];
    if (raw !== undefined && raw !== null && String(raw) !== '') {
      result[uciKey] = String(raw);
    }
  }
  const rawReserved = data.reserved ?? data.awg_reserved ?? data.wg_reserved;
  if (Array.isArray(rawReserved) && rawReserved.length === 3) {
    result.reserved = rawReserved.map((v) => String(v).trim()).join(',');
  } else if (
    rawReserved !== undefined &&
    rawReserved !== null &&
    String(rawReserved).trim() !== ''
  ) {
    result.reserved = String(rawReserved).trim();
  }
  return result;
}
