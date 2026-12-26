// @ts-nocheck
/* eslint-disable */
import {
  isValidPort,
  splitHostPort,
  unbracketHost,
} from '../validators/hostPort';
import { isIPv4, isIPv6 } from '../validators/validateIp';
import { parseCidrRange } from '../validators/validateSubnet';

export type MasqueProfile = 'cloudflare' | 'standard';
export type MasqueVhttpMode = 'auto' | 'h3' | 'h2';

export interface MasqueConfigEntry {
  name: string;
  server: string;
  server_port: number;
  profile: MasqueProfile;
  private_key: string;
  public_key: string;
  ip: string;
  ipv6: string;
  uri: string;
  mtu: number;
  vhttp: MasqueVhttpMode;
  sni: string;
  auth_token?: string;
  tls_insecure?: boolean;
}

export type MasqueParseErrorCode =
  | 'empty_file'
  | 'invalid_json'
  | 'invalid_object'
  | 'missing_endpoint'
  | 'invalid_endpoint'
  | 'invalid_port'
  | 'missing_private_key'
  | 'invalid_private_key'
  | 'missing_public_key'
  | 'invalid_public_key'
  | 'missing_local_ip'
  | 'invalid_ip';

export type MasqueEditErrorCode =
  | MasqueParseErrorCode
  | 'duplicate_entry'
  | 'invalid_index';

export type MasqueValidationResult =
  | { ok: true }
  | { ok: false; errorCode: MasqueParseErrorCode; errorMessage: string };

export type MasqueUpdateResult =
  | { ok: true; nextEntries: string[]; entry: MasqueConfigEntry }
  | { ok: false; errorCode: MasqueEditErrorCode; errorMessage: string };

export interface MasqueSourceBatchOutcome {
  changed: boolean;
  migratedFromScalar: boolean;
  nextEntries: string[];
  result: MasqueBatchImportResult;
}

export type MasqueParseResult =
  | { ok: true; entry: MasqueConfigEntry }
  | { ok: false; errorCode: MasqueParseErrorCode; errorMessage: string };

export interface MasqueImportFailure {
  fileName: string;
  errorCode: MasqueParseErrorCode;
  errorMessage: string;
}

export interface MasqueBatchImportResult {
  nextEntries: string[];
  addedCount: number;
  duplicateCount: number;
  failures: MasqueImportFailure[];
}

export interface MasqueScalarFields {
  name?: string;
  server?: string;
  server_port?: string | number;
  masque_profile?: string;
  masque_private_key?: string;
  masque_public_key?: string;
  masque_local_address?: string;
  masque_ipv6?: string;
  masque_mtu?: string | number;
  masque_uri?: string;
  masque_sni?: string;
  sni?: string;
  masque_vhttp_mode?: string;
  password?: string;
  insecure?: string | boolean;
}

const GENERIC_STEM_RE = /^(?:config|usque|masque)(?:\s*\(\d+\))?$/i;
const B64_ALPHABET =
  'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
const ID_EC_PUBLIC_KEY_OID_HEX = '2a8648ce3d0201';
// All four NIST prime curves use y² = x³ - 3x + b (mod p).
const NIST_CURVES: Record<
  string,
  { bytes: number; p: bigint; b: bigint; n: bigint }
> = {
  '2b81040021': {
    bytes: 28,
    p: 0xffffffffffffffffffffffffffffffff000000000000000000000001n,
    b: 0xb4050a850c04b3abf54132565044b0b7d7bfd8ba270b39432355ffb4n,
    n: 0xffffffffffffffffffffffffffff16a2e0b8f03e13dd29455c5c2a3dn,
  },
  '2a8648ce3d030107': {
    bytes: 32,
    p: 0xffffffff00000001000000000000000000000000ffffffffffffffffffffffffn,
    b: 0x5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604bn,
    n: 0xffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551n,
  },
  '2b81040022': {
    bytes: 48,
    p: 0xfffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffffn,
    b: 0xb3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875ac656398d8a2ed19d2a85c8edd3ec2aefn,
    n: 0xffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973n,
  },
  '2b81040023': {
    bytes: 66,
    p: 0x01ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffn,
    b: 0x51953eb9618e1c9a1f929a21a0b68540eea2da725b99b315f3b8b489918ef109e156193951ec7e937b1652c0bd3bb1bf073573df883d2c34f1ef451fd46b503f00n,
    n: 0x01fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffa51868783bf2f966b7fcc0148f709a5d03bb5c9b8899c47aebb6fb71e91386409n,
  },
};

function bytesToHex(bytes: Uint8Array, start: number, end: number): string {
  let hex = '';
  for (let i = start; i < end; i += 1) {
    hex += bytes[i].toString(16).padStart(2, '0');
  }
  return hex;
}

export function decodeStrictBase64(raw: unknown): Uint8Array | null {
  const s = normalizeMasqueKey(raw);
  if (!s || s.length % 4 !== 0) return null;
  if (!/^[A-Za-z0-9+/]+={0,2}$/.test(s)) return null;
  const pad = s.endsWith('==') ? 2 : s.endsWith('=') ? 1 : 0;
  const outLen = (s.length / 4) * 3 - pad;
  if (outLen <= 0) return null;
  const out = new Uint8Array(outLen);
  let outIdx = 0;
  for (let i = 0; i < s.length; i += 4) {
    const c0 = B64_ALPHABET.indexOf(s[i]);
    const c1 = B64_ALPHABET.indexOf(s[i + 1]);
    const isLast = i + 4 === s.length;
    const ch2 = s[i + 2];
    const ch3 = s[i + 3];
    if (ch2 === '=' && ch3 !== '=') return null;
    if (!isLast && (ch2 === '=' || ch3 === '=')) return null;
    const c2 = ch2 === '=' ? 0 : B64_ALPHABET.indexOf(ch2);
    const c3 = ch3 === '=' ? 0 : B64_ALPHABET.indexOf(ch3);
    if (c0 < 0 || c1 < 0 || c2 < 0 || c3 < 0) return null;
    if (ch3 === '=' && ch2 === '=' && (c1 & 0x0f) !== 0) return null;
    if (ch3 === '=' && ch2 !== '=' && (c2 & 0x03) !== 0) return null;

    const triplet = (c0 << 18) | (c1 << 12) | (c2 << 6) | c3;
    out[outIdx] = (triplet >> 16) & 0xff;
    outIdx += 1;
    if (ch2 !== '=') {
      out[outIdx] = (triplet >> 8) & 0xff;
      outIdx += 1;
    }
    if (ch3 !== '=') {
      out[outIdx] = triplet & 0xff;
      outIdx += 1;
    }
  }
  return out;
}

function readDerTlv(
  bytes: Uint8Array,
  offset: number,
  limit: number,
): {
  tag: number;
  valStart: number;
  valEnd: number;
  nextOffset: number;
} | null {
  if (offset + 2 > limit) return null;
  const tag = bytes[offset];
  const lenByte = bytes[offset + 1];
  let len = 0;
  let valStart = offset + 2;
  if (lenByte < 0x80) {
    len = lenByte;
  } else {
    const numOctets = lenByte & 0x7f;
    if (numOctets === 0 || numOctets > 3 || valStart + numOctets > limit) {
      return null;
    }
    if (bytes[valStart] === 0) return null; // Non-minimal DER length
    for (let i = 0; i < numOctets; i += 1) {
      len = (len << 8) | bytes[valStart + i];
    }
    if (len < 128) return null; // Non-minimal DER length
    valStart += numOctets;
  }
  const valEnd = valStart + len;
  if (valEnd > limit) return null;
  return { tag, valStart, valEnd, nextOffset: valEnd };
}

/** Checks SEC1 ECPrivateKey DER structure expected by tachyon-core 0.7.0 (`x509.ParseECPrivateKey`). */
export function isValidMasquePrivateKeyB64(raw: unknown): boolean {
  const bytes = decodeStrictBase64(raw);
  if (!bytes) return false;
  const seq = readDerTlv(bytes, 0, bytes.length);
  if (!seq || seq.tag !== 0x30 || seq.nextOffset !== bytes.length) return false;

  const ver = readDerTlv(bytes, seq.valStart, seq.valEnd);
  if (
    !ver ||
    ver.tag !== 0x02 ||
    ver.valEnd - ver.valStart !== 1 ||
    bytes[ver.valStart] !== 0x01
  ) {
    return false;
  }

  const privOct = readDerTlv(bytes, ver.nextOffset, seq.valEnd);
  if (!privOct || privOct.tag !== 0x04) return false;
  const scalarLen = privOct.valEnd - privOct.valStart;
  if (scalarLen < 1) return false;
  let nonZero = false;
  for (let i = privOct.valStart; i < privOct.valEnd; i += 1) {
    if (bytes[i] !== 0) {
      nonZero = true;
      break;
    }
  }
  if (!nonZero) return false;

  let pos = privOct.nextOffset;
  let curve: (typeof NIST_CURVES)[string] | undefined;
  while (pos < seq.valEnd) {
    const elem = readDerTlv(bytes, pos, seq.valEnd);
    if (!elem) return false;
    if (elem.tag === 0xa0) {
      const oid = readDerTlv(bytes, elem.valStart, elem.valEnd);
      if (!oid || oid.tag !== 0x06 || oid.nextOffset !== elem.valEnd) {
        return false;
      }
      curve = NIST_CURVES[bytesToHex(bytes, oid.valStart, oid.valEnd)];
      if (!curve) return false;
    } else if (elem.tag === 0xa1) {
      const pubBits = readDerTlv(bytes, elem.valStart, elem.valEnd);
      if (
        !pubBits ||
        pubBits.tag !== 0x03 ||
        pubBits.nextOffset !== elem.valEnd ||
        pubBits.valEnd - pubBits.valStart < 2 ||
        bytes[pubBits.valStart] !== 0x00
      ) {
        return false;
      }
    } else {
      return false;
    }
    pos = elem.nextOffset;
  }

  return (
    curve !== undefined &&
    scalarLen <= curve.bytes &&
    BigInt('0x' + bytesToHex(bytes, privOct.valStart, privOct.valEnd)) < curve.n
  );
}

/** Checks X.509 SPKI EC public key DER structure expected by tachyon-core 0.7.0 (`x509.ParsePKIXPublicKey`). */
export function isValidMasquePublicKeyB64(raw: unknown): boolean {
  const bytes = decodeStrictBase64(raw);
  if (!bytes) return false;
  const seq = readDerTlv(bytes, 0, bytes.length);
  if (!seq || seq.tag !== 0x30 || seq.nextOffset !== bytes.length) return false;

  const alg = readDerTlv(bytes, seq.valStart, seq.valEnd);
  if (!alg || alg.tag !== 0x30) return false;
  const keyTypeOid = readDerTlv(bytes, alg.valStart, alg.valEnd);
  if (
    !keyTypeOid ||
    keyTypeOid.tag !== 0x06 ||
    bytesToHex(bytes, keyTypeOid.valStart, keyTypeOid.valEnd) !==
      ID_EC_PUBLIC_KEY_OID_HEX
  ) {
    return false;
  }
  const curveOid = readDerTlv(bytes, keyTypeOid.nextOffset, alg.valEnd);
  if (
    !curveOid ||
    curveOid.tag !== 0x06 ||
    curveOid.nextOffset !== alg.valEnd
  ) {
    return false;
  }
  const curve =
    NIST_CURVES[bytesToHex(bytes, curveOid.valStart, curveOid.valEnd)];
  if (!curve) return false;

  const bitStr = readDerTlv(bytes, alg.nextOffset, seq.valEnd);
  if (!bitStr || bitStr.tag !== 0x03 || bitStr.nextOffset !== seq.valEnd) {
    return false;
  }
  const pointStart = bitStr.valStart + 1;
  if (
    bitStr.valEnd - pointStart !== 1 + 2 * curve.bytes ||
    bytes[bitStr.valStart] !== 0 ||
    bytes[pointStart] !== 0x04
  ) {
    return false;
  }
  const xStart = pointStart + 1;
  const yStart = xStart + curve.bytes;
  const x = BigInt('0x' + bytesToHex(bytes, xStart, yStart));
  const y = BigInt('0x' + bytesToHex(bytes, yStart, bitStr.valEnd));
  return (
    x < curve.p &&
    y < curve.p &&
    (y * y - x * x * x + 3n * x - curve.b) % curve.p === 0n
  );
}

function isValidMasqueCidrValue(raw: string, family: 4 | 6): boolean {
  const norm = normalizeCidr(raw, family === 4 ? '/32' : '/128');
  if (!norm) return true;
  const parsed = parseCidrRange(norm);
  return Boolean(parsed && parsed.family === family);
}

export function validateMasqueEntry(
  entry: MasqueConfigEntry,
): MasqueValidationResult {
  const srv = unbracketHost(String(entry.server || '').trim());
  if (!srv || /\s/.test(srv)) {
    return {
      ok: false,
      errorCode: 'invalid_endpoint',
      errorMessage: 'Invalid server endpoint',
    };
  }
  if (
    !Number.isInteger(entry.server_port) ||
    entry.server_port < 1 ||
    entry.server_port > 65535
  ) {
    return {
      ok: false,
      errorCode: 'invalid_port',
      errorMessage: 'Port must be between 1 and 65535',
    };
  }

  const profile = normalizeMasqueProfile(entry.profile);
  const priv = normalizeMasqueKey(entry.private_key);
  const pub = normalizeMasqueKey(entry.public_key);

  if (profile === 'cloudflare') {
    if (!priv) {
      return {
        ok: false,
        errorCode: 'missing_private_key',
        errorMessage: 'Missing private_key',
      };
    }
    if (!isValidMasquePrivateKeyB64(priv)) {
      return {
        ok: false,
        errorCode: 'invalid_private_key',
        errorMessage: 'Invalid EC private_key (expected SEC1 Base64 DER / PEM)',
      };
    }
    if (!pub) {
      return {
        ok: false,
        errorCode: 'missing_public_key',
        errorMessage: 'Missing public_key for cloudflare profile',
      };
    }
    if (!isValidMasquePublicKeyB64(pub)) {
      return {
        ok: false,
        errorCode: 'invalid_public_key',
        errorMessage: 'Invalid EC public_key (expected SPKI Base64 DER / PEM)',
      };
    }
  } else {
    if (priv && !isValidMasquePrivateKeyB64(priv)) {
      return {
        ok: false,
        errorCode: 'invalid_private_key',
        errorMessage: 'Invalid EC private_key (expected SEC1 Base64 DER / PEM)',
      };
    }
    if (pub && !isValidMasquePublicKeyB64(pub)) {
      return {
        ok: false,
        errorCode: 'invalid_public_key',
        errorMessage: 'Invalid EC public_key (expected SPKI Base64 DER / PEM)',
      };
    }
  }

  const ip4 = normalizeCidr(entry.ip, '/32');
  const ip6 = normalizeCidr(entry.ipv6, '/128');
  if (!ip4 && !ip6) {
    return {
      ok: false,
      errorCode: 'missing_local_ip',
      errorMessage: 'At least one tunnel IPv4 or IPv6 address is required',
    };
  }
  if (
    (ip4 && !isValidMasqueCidrValue(ip4, 4)) ||
    (ip6 && !isValidMasqueCidrValue(ip6, 6))
  ) {
    return {
      ok: false,
      errorCode: 'invalid_ip',
      errorMessage: 'Invalid local tunnel IPv4 or IPv6 CIDR address',
    };
  }

  return { ok: true };
}

function sanitizeDisplayText(raw: string): string {
  return Array.from(String(raw || ''))
    .map((ch) => {
      const code = ch.charCodeAt(0);
      return code < 32 || code === 127 ? ' ' : ch;
    })
    .join('')
    .replace(/\s+/g, ' ')
    .trim();
}

function stripFilenameStem(filename?: string): string {
  const clean =
    String(filename || '')
      .split(/[\\/]/)
      .pop() || '';
  return sanitizeDisplayText(clean.replace(/\.json$/i, ''));
}

export function normalizeMasqueKey(raw: unknown): string {
  const s = String(raw ?? '').trim();
  if (!s) return '';
  if (s.includes('-----BEGIN')) {
    return s
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter((line) => line && !line.startsWith('-----'))
      .join('');
  }
  return s.replace(/\s+/g, '');
}

export function normalizeMasqueProfile(raw: unknown): MasqueProfile {
  const v = String(raw ?? '')
    .trim()
    .toLowerCase();
  return v === 'standard' ? 'standard' : 'cloudflare';
}

export function normalizeMasqueVhttp(raw: unknown): MasqueVhttpMode {
  const v = String(raw ?? '')
    .trim()
    .toLowerCase();
  if (v === 'h3') return 'h3';
  if (v === 'h2') return 'h2';
  return 'auto';
}

function normalizeCidr(raw: unknown, suffix: string): string {
  const s = String(raw ?? '').trim();
  if (!s) return '';
  return s.includes('/') ? s : `${s}${suffix}`;
}

export function extractPortFromMasqueFilename(
  filename: string,
  endpointHost?: string,
): number | null {
  const rawStem = stripFilenameStem(filename);
  if (!rawStem) return null;
  const stem = rawStem.replace(/\s*\(\d+\)$/, '').trim();
  if (!stem) return null;

  const normalizedEp = endpointHost ? unbracketHost(endpointHost.trim()) : '';

  const v4Match = stem.match(
    /(?:^|[-_])(\d{1,3}(?:\.\d{1,3}){3})[-_:](\d{1,5})$/,
  );
  if (v4Match) {
    const hostPart = v4Match[1];
    const portPart = v4Match[2];
    if (isIPv4(hostPart) && isValidPort(portPart)) {
      if (!normalizedEp || !isIPv4(normalizedEp) || hostPart === normalizedEp) {
        return Number(portPart);
      }
    }
  }

  const v6BracketMatch = stem.match(
    /(?:^|[-_])\[([0-9a-fA-F:]+)\][-_:](\d{1,5})$/,
  );
  if (v6BracketMatch) {
    const hostPart = v6BracketMatch[1];
    const portPart = v6BracketMatch[2];
    if (isIPv6(hostPart) && isValidPort(portPart)) {
      if (
        !normalizedEp ||
        !isIPv6(normalizedEp) ||
        hostPart.toLowerCase() === normalizedEp.toLowerCase()
      ) {
        return Number(portPart);
      }
    }
  }

  if (normalizedEp && isIPv6(normalizedEp)) {
    const escapedUnderscore = normalizedEp
      .replace(/:/g, '_')
      .replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const escapedDash = normalizedEp
      .replace(/:/g, '-')
      .replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const v6Match = stem.match(
      new RegExp(
        `(?:^|[-_])(?:${escapedUnderscore}|${escapedDash})[-_:](\\d{1,5})$`,
        'i',
      ),
    );
    if (v6Match && isValidPort(v6Match[1])) {
      return Number(v6Match[1]);
    }
  }

  return null;
}

export function deriveMasqueNodeNameFromFilename(
  filename?: string,
  fallbackTag?: string,
  fallbackEndpoint?: string,
): string {
  const stem = stripFilenameStem(filename);
  const cleanTag = sanitizeDisplayText(fallbackTag || '');
  if (stem) {
    if (GENERIC_STEM_RE.test(stem) && cleanTag) {
      return cleanTag;
    }
    return stem;
  }
  if (cleanTag) return cleanTag;
  const cleanEp = sanitizeDisplayText(fallbackEndpoint || '');
  return cleanEp ? `MASQUE ${cleanEp}` : 'MASQUE';
}

function parseExplicitJsonPort(obj: Record<string, unknown>): {
  present: boolean;
  port: number | null;
} {
  const raw =
    obj.server_port !== undefined &&
    obj.server_port !== null &&
    obj.server_port !== ''
      ? obj.server_port
      : obj.port !== undefined && obj.port !== null && obj.port !== ''
        ? obj.port
        : obj.endpoint_port !== undefined &&
            obj.endpoint_port !== null &&
            obj.endpoint_port !== ''
          ? obj.endpoint_port
          : undefined;
  if (raw === undefined) {
    return { present: false, port: null };
  }
  if (typeof raw === 'number') {
    if (Number.isInteger(raw) && raw >= 1 && raw <= 65535) {
      return { present: true, port: raw };
    }
    return { present: true, port: null };
  }
  const s = String(raw).trim();
  if (!s) return { present: false, port: null };
  return { present: true, port: isValidPort(s) ? Number(s) : null };
}

function parseEndpointWithRawPortCheck(
  rawEndpoint: string,
): { host: string; port?: number; invalidPort?: boolean } | null {
  const trimmed = rawEndpoint.trim();
  if (!trimmed) return null;

  const parsed = splitHostPort(trimmed);
  if (parsed) {
    if (parsed.port !== undefined) {
      if (!isValidPort(parsed.port)) {
        return { host: parsed.host, invalidPort: true };
      }
      return { host: parsed.host, port: Number(parsed.port) };
    }
    return { host: parsed.host };
  }

  if (trimmed.startsWith('[')) {
    const bracketClose = trimmed.indexOf(']:');
    if (bracketClose > 1) {
      const candidatePort = trimmed.slice(bracketClose + 2).trim();
      if (candidatePort && !isValidPort(candidatePort)) {
        return { host: trimmed.slice(1, bracketClose), invalidPort: true };
      }
    }
  } else {
    const firstColon = trimmed.indexOf(':');
    const lastColon = trimmed.lastIndexOf(':');
    if (firstColon > 0 && firstColon === lastColon) {
      const candidatePort = trimmed.slice(firstColon + 1).trim();
      if (candidatePort && !isValidPort(candidatePort)) {
        return { host: trimmed.slice(0, firstColon), invalidPort: true };
      }
    }
  }

  return null;
}

function hasMalformedMasqueFields(obj: Record<string, unknown>): boolean {
  const scalarFields = [
    'endpoint_v4',
    'endpoint_v6',
    'server',
    'server_port',
    'port',
    'endpoint_port',
    'profile',
    'private_key',
    'public_key',
    'endpoint_pub_key',
    'ip',
    'ipv4',
    'ipv6',
    'mtu',
    'sni',
    'server_name',
    'uri',
    'auth_token',
    'tag',
    'name',
    'vhttp',
  ];
  const isComposite = (value: unknown) =>
    value !== null && typeof value === 'object';
  const tls = obj.tls;
  return (
    scalarFields.some((key) => isComposite(obj[key])) ||
    (tls !== null &&
      typeof tls === 'object' &&
      isComposite((tls as Record<string, unknown>).server_name))
  );
}

export function parseUsqueJsonToMasqueEntry(
  rawText: string,
  filename?: string,
): MasqueParseResult {
  const trimmed = String(rawText || '').trim();
  if (!trimmed) {
    return {
      ok: false,
      errorCode: 'empty_file',
      errorMessage: 'File is empty',
    };
  }

  let parsedUnknown: unknown;
  try {
    parsedUnknown = JSON.parse(trimmed);
  } catch {
    return {
      ok: false,
      errorCode: 'invalid_json',
      errorMessage: 'Invalid JSON syntax',
    };
  }

  if (
    !parsedUnknown ||
    typeof parsedUnknown !== 'object' ||
    Array.isArray(parsedUnknown)
  ) {
    return {
      ok: false,
      errorCode: 'invalid_object',
      errorMessage: 'Expected a JSON object',
    };
  }

  const cfg = parsedUnknown as Record<string, unknown>;
  if (hasMalformedMasqueFields(cfg)) {
    return {
      ok: false,
      errorCode: 'invalid_object',
      errorMessage: 'Invalid MASQUE field type',
    };
  }
  const rawEp = String(
    cfg.endpoint_v4 || cfg.endpoint_v6 || cfg.server || '',
  ).trim();
  if (!rawEp) {
    return {
      ok: false,
      errorCode: 'missing_endpoint',
      errorMessage: 'Missing endpoint_v4, endpoint_v6, or server',
    };
  }

  const epParsed = parseEndpointWithRawPortCheck(rawEp);
  if (!epParsed || !epParsed.host) {
    return {
      ok: false,
      errorCode: 'invalid_endpoint',
      errorMessage: 'Invalid server endpoint',
    };
  }
  if (epParsed.invalidPort) {
    return {
      ok: false,
      errorCode: 'invalid_port',
      errorMessage: 'Port must be between 1 and 65535',
    };
  }

  const jsonPort = parseExplicitJsonPort(cfg);
  if (jsonPort.present && jsonPort.port === null) {
    return {
      ok: false,
      errorCode: 'invalid_port',
      errorMessage: 'Port must be between 1 and 65535',
    };
  }

  const port =
    epParsed.port ??
    jsonPort.port ??
    extractPortFromMasqueFilename(filename || '', epParsed.host) ??
    443;

  const profile = normalizeMasqueProfile(cfg.profile);
  const privateKey = normalizeMasqueKey(cfg.private_key);
  const publicKey = normalizeMasqueKey(cfg.endpoint_pub_key ?? cfg.public_key);
  const ip = normalizeCidr(cfg.ipv4 ?? cfg.ip, '/32');
  const ipv6 = normalizeCidr(cfg.ipv6, '/128');
  const rawMtu = Number(cfg.mtu);
  const mtu =
    Number.isFinite(rawMtu) && rawMtu > 0
      ? Math.min(65535, Math.round(rawMtu))
      : 1280;
  const tlsObj =
    cfg.tls && typeof cfg.tls === 'object' && !Array.isArray(cfg.tls)
      ? (cfg.tls as Record<string, unknown>)
      : null;
  const sni = sanitizeDisplayText(
    String(cfg.sni ?? cfg.server_name ?? (tlsObj && tlsObj.server_name) ?? ''),
  );
  const uri = String(cfg.uri ?? '').trim();
  const authToken = String(cfg.auth_token ?? '').trim();
  const tlsInsecure = Boolean(
    cfg.tls_insecure === true ||
      cfg.insecure === true ||
      (tlsObj && tlsObj.insecure === true),
  );

  const fallbackTag = String(cfg.tag ?? cfg.name ?? '').trim();
  const name = deriveMasqueNodeNameFromFilename(
    filename,
    fallbackTag,
    epParsed.host,
  );

  const entry: MasqueConfigEntry = {
    name,
    server: epParsed.host,
    server_port: port,
    profile,
    private_key: privateKey,
    public_key: publicKey,
    ip,
    ipv6,
    uri,
    mtu,
    vhttp: normalizeMasqueVhttp(cfg.vhttp),
    sni,
    ...(authToken ? { auth_token: authToken } : {}),
    ...(tlsInsecure ? { tls_insecure: true } : {}),
  };

  const valid = validateMasqueEntry(entry);
  if (!valid.ok) {
    return valid;
  }

  return { ok: true, entry };
}

export function serializeMasqueEntry(entry: MasqueConfigEntry): string {
  const out: Record<string, unknown> = {
    name: sanitizeDisplayText(entry.name) || 'MASQUE',
    server: unbracketHost(String(entry.server || '').trim()),
    server_port:
      Number.isInteger(entry.server_port) &&
      entry.server_port >= 1 &&
      entry.server_port <= 65535
        ? entry.server_port
        : 443,
    profile: normalizeMasqueProfile(entry.profile),
  };
  const priv = normalizeMasqueKey(entry.private_key);
  if (priv) out.private_key = priv;
  const pub = normalizeMasqueKey(entry.public_key);
  if (pub) out.public_key = pub;
  const ip = normalizeCidr(entry.ip, '/32');
  if (ip) out.ip = ip;
  const ipv6 = normalizeCidr(entry.ipv6, '/128');
  if (ipv6) out.ipv6 = ipv6;
  const uri = String(entry.uri || '').trim();
  if (uri) out.uri = uri;
  const mtu =
    Number.isFinite(entry.mtu) && entry.mtu > 0
      ? Math.min(65535, Math.round(entry.mtu))
      : 1280;
  out.mtu = mtu;
  out.vhttp = normalizeMasqueVhttp(entry.vhttp);
  const sni = sanitizeDisplayText(entry.sni || '');
  if (sni) out.sni = sni;
  const authToken = String(entry.auth_token || '').trim();
  if (authToken) out.auth_token = authToken;
  if (entry.tls_insecure) out.tls_insecure = true;
  return JSON.stringify(out);
}

export function parseStoredMasqueEntry(
  rawEntry: string,
  index = 0,
): MasqueConfigEntry | null {
  const trimmed = String(rawEntry || '').trim();
  if (!trimmed) return null;
  let parsedUnknown: unknown;
  try {
    parsedUnknown = JSON.parse(trimmed);
  } catch {
    return null;
  }
  if (
    !parsedUnknown ||
    typeof parsedUnknown !== 'object' ||
    Array.isArray(parsedUnknown)
  ) {
    return null;
  }
  const obj = parsedUnknown as Record<string, unknown>;
  if (hasMalformedMasqueFields(obj)) return null;
  const rawEp = String(
    obj.server ?? obj.endpoint_v4 ?? obj.endpoint_v6 ?? '',
  ).trim();
  if (!rawEp) return null;
  const epParsed = parseEndpointWithRawPortCheck(rawEp);
  if (!epParsed || !epParsed.host || epParsed.invalidPort) return null;

  const jsonPort = parseExplicitJsonPort(obj);
  if (jsonPort.present && jsonPort.port === null) return null;
  const port = epParsed.port ?? jsonPort.port ?? 443;

  const tlsObj =
    obj.tls && typeof obj.tls === 'object' && !Array.isArray(obj.tls)
      ? (obj.tls as Record<string, unknown>)
      : null;
  const rawMtu = Number(obj.mtu);
  const mtu =
    Number.isFinite(rawMtu) && rawMtu > 0
      ? Math.min(65535, Math.round(rawMtu))
      : 1280;
  const name =
    sanitizeDisplayText(String(obj.name ?? obj.tag ?? '')) ||
    `MASQUE #${index + 1}`;
  const authToken = String(obj.auth_token ?? '').trim();
  const tlsInsecure = Boolean(
    obj.tls_insecure === true ||
      obj.insecure === true ||
      (tlsObj && tlsObj.insecure === true),
  );

  return {
    name,
    server: epParsed.host,
    server_port: port,
    profile: normalizeMasqueProfile(obj.profile),
    private_key: normalizeMasqueKey(obj.private_key),
    public_key: normalizeMasqueKey(obj.public_key ?? obj.endpoint_pub_key),
    ip: normalizeCidr(obj.ip ?? obj.ipv4, '/32'),
    ipv6: normalizeCidr(obj.ipv6, '/128'),
    uri: String(obj.uri ?? '').trim(),
    mtu,
    vhttp: normalizeMasqueVhttp(obj.vhttp),
    sni: sanitizeDisplayText(
      String(
        obj.sni ?? obj.server_name ?? (tlsObj && tlsObj.server_name) ?? '',
      ),
    ),
    ...(authToken ? { auth_token: authToken } : {}),
    ...(tlsInsecure ? { tls_insecure: true } : {}),
  };
}

export function getMasqueEntryDedupKey(entry: MasqueConfigEntry): string {
  return JSON.stringify([
    unbracketHost(String(entry.server || '').trim()).toLowerCase(),
    entry.server_port || 443,
    normalizeMasqueProfile(entry.profile),
    normalizeMasqueKey(entry.private_key),
    normalizeMasqueKey(entry.public_key),
    normalizeCidr(entry.ip, '/32'),
    normalizeCidr(entry.ipv6, '/128'),
    String(entry.uri || '').trim(),
    Number.isFinite(entry.mtu) && entry.mtu > 0 ? Math.round(entry.mtu) : 1280,
    normalizeMasqueVhttp(entry.vhttp),
    sanitizeDisplayText(entry.sni || '').toLowerCase(),
    String(entry.auth_token || '').trim(),
    Boolean(entry.tls_insecure),
  ]);
}

export function ensureUniqueMasqueNodeName(
  baseName: string,
  usedNamesLower: Set<string>,
): string {
  const clean = sanitizeDisplayText(baseName) || 'MASQUE';
  if (!usedNamesLower.has(clean.toLowerCase())) {
    usedNamesLower.add(clean.toLowerCase());
    return clean;
  }
  for (let suffix = 2; suffix < 100_000; suffix += 1) {
    const candidate = `${clean} (${suffix})`;
    if (!usedNamesLower.has(candidate.toLowerCase())) {
      usedNamesLower.add(candidate.toLowerCase());
      return candidate;
    }
  }
  return `${clean} (${Date.now()})`;
}

export function dedupeMasqueEntries(rawEntries: string[]): string[] {
  const out: string[] = [];
  const seenKeys = new Set<string>();
  const usedNames = new Set<string>();
  rawEntries.forEach((raw, idx) => {
    const parsed = parseStoredMasqueEntry(raw, idx);
    if (!parsed) return;
    const dedupKey = getMasqueEntryDedupKey(parsed);
    if (seenKeys.has(dedupKey)) return;
    seenKeys.add(dedupKey);
    const uniqueName = ensureUniqueMasqueNodeName(parsed.name, usedNames);
    out.push(serializeMasqueEntry({ ...parsed, name: uniqueName }));
  });
  return out;
}

export function importUsqueFilesBatch(opts: {
  currentEntries: string[];
  files: Array<{ fileName: string; content: string }>;
}): MasqueBatchImportResult {
  const nextEntries = [...opts.currentEntries];
  const seenKeys = new Set<string>();
  const usedNames = new Set<string>();
  nextEntries.forEach((raw, idx) => {
    const parsed = parseStoredMasqueEntry(raw, idx);
    if (!parsed) return;
    seenKeys.add(getMasqueEntryDedupKey(parsed));
    usedNames.add(parsed.name.toLowerCase());
  });

  let addedCount = 0;
  let duplicateCount = 0;
  const failures: MasqueImportFailure[] = [];

  for (const file of opts.files) {
    const safeFileName =
      sanitizeDisplayText(
        String(file?.fileName || '')
          .split(/[\\/]/)
          .pop() || '',
      ) || 'unknown.json';
    const parsed = parseUsqueJsonToMasqueEntry(
      String(file?.content || ''),
      safeFileName,
    );
    if (!parsed.ok) {
      failures.push({
        fileName: safeFileName,
        errorCode: parsed.errorCode,
        errorMessage: parsed.errorMessage,
      });
      continue;
    }
    const dedupKey = getMasqueEntryDedupKey(parsed.entry);
    if (seenKeys.has(dedupKey)) {
      duplicateCount += 1;
      continue;
    }
    seenKeys.add(dedupKey);
    const uniqueName = ensureUniqueMasqueNodeName(parsed.entry.name, usedNames);
    nextEntries.push(
      serializeMasqueEntry({ ...parsed.entry, name: uniqueName }),
    );
    addedCount += 1;
  }

  return {
    nextEntries,
    addedCount,
    duplicateCount,
    failures,
  };
}

export function applyMasqueBatchImportToSource(opts: {
  currentEntries: string[];
  scalarExisting: MasqueConfigEntry | null;
  files: Array<{ fileName: string; content: string }>;
}): MasqueSourceBatchOutcome {
  const isMigratingFromScalar =
    opts.currentEntries.length === 0 && opts.scalarExisting !== null;
  const seedEntries =
    opts.currentEntries.length > 0
      ? opts.currentEntries
      : opts.scalarExisting
        ? [serializeMasqueEntry(opts.scalarExisting)]
        : [];
  const result = importUsqueFilesBatch({
    currentEntries: seedEntries,
    files: opts.files,
  });

  if (result.addedCount === 0) {
    return {
      changed: false,
      migratedFromScalar: false,
      nextEntries: [...opts.currentEntries],
      result,
    };
  }

  return {
    changed: true,
    migratedFromScalar: isMigratingFromScalar,
    nextEntries: result.nextEntries,
    result,
  };
}

export function updateMasqueEntryAt(
  rawEntries: string[],
  index: number,
  updated: MasqueConfigEntry,
): MasqueUpdateResult {
  if (index < 0 || index >= rawEntries.length) {
    return {
      ok: false,
      errorCode: 'invalid_index',
      errorMessage: 'Invalid node index',
    };
  }
  const normalized: MasqueConfigEntry = {
    ...updated,
    name: sanitizeDisplayText(updated.name) || 'MASQUE',
    server: unbracketHost(String(updated.server || '').trim()),
    profile: normalizeMasqueProfile(updated.profile),
    private_key: normalizeMasqueKey(updated.private_key),
    public_key: normalizeMasqueKey(updated.public_key),
    ip: normalizeCidr(updated.ip, '/32'),
    ipv6: normalizeCidr(updated.ipv6, '/128'),
    uri: String(updated.uri || '').trim(),
    vhttp: normalizeMasqueVhttp(updated.vhttp),
    sni: sanitizeDisplayText(updated.sni || ''),
  };

  const valid = validateMasqueEntry(normalized);
  if (!valid.ok) {
    return valid;
  }

  const targetKey = getMasqueEntryDedupKey(normalized);
  const usedNames = new Set<string>();
  for (let idx = 0; idx < rawEntries.length; idx += 1) {
    if (idx === index) continue;
    const other = parseStoredMasqueEntry(rawEntries[idx], idx);
    if (!other) continue;
    if (getMasqueEntryDedupKey(other) === targetKey) {
      return {
        ok: false,
        errorCode: 'duplicate_entry',
        errorMessage: 'Duplicate MASQUE node configuration already exists',
      };
    }
    usedNames.add(other.name.toLowerCase());
  }

  const uniqueName = ensureUniqueMasqueNodeName(normalized.name, usedNames);
  const finalEntry: MasqueConfigEntry = { ...normalized, name: uniqueName };
  const copy = [...rawEntries];
  copy[index] = serializeMasqueEntry(finalEntry);
  return { ok: true, nextEntries: copy, entry: finalEntry };
}

export function removeMasqueEntryAt(
  rawEntries: string[],
  index: number,
): string[] {
  return rawEntries.filter((_, idx) => idx !== index);
}

export function buildMasqueEntryFromScalarFields(
  fields: MasqueScalarFields,
): MasqueConfigEntry | null {
  const rawServer = String(fields.server || '').trim();
  if (!rawServer) return null;
  const epParsed = parseEndpointWithRawPortCheck(rawServer);
  if (!epParsed || !epParsed.host || epParsed.invalidPort) return null;

  const portStr = String(fields.server_port ?? '').trim();
  const port = epParsed.port ?? (isValidPort(portStr) ? Number(portStr) : 443);
  const priv = normalizeMasqueKey(fields.masque_private_key);
  const authToken = String(fields.password || '').trim();
  if (!priv && !authToken) return null;

  const rawMtu = Number(fields.masque_mtu);
  const mtu =
    Number.isFinite(rawMtu) && rawMtu > 0
      ? Math.min(65535, Math.round(rawMtu))
      : 1280;
  const insecureVal = String(fields.insecure ?? '')
    .trim()
    .toLowerCase();
  const tlsInsecure =
    fields.insecure === true || insecureVal === '1' || insecureVal === 'true';

  return {
    name: sanitizeDisplayText(fields.name || '') || epParsed.host,
    server: epParsed.host,
    server_port: port,
    profile: normalizeMasqueProfile(fields.masque_profile),
    private_key: priv,
    public_key: normalizeMasqueKey(fields.masque_public_key),
    ip: normalizeCidr(fields.masque_local_address, '/32'),
    ipv6: normalizeCidr(fields.masque_ipv6, '/128'),
    uri: String(fields.masque_uri || '').trim(),
    mtu,
    vhttp: normalizeMasqueVhttp(fields.masque_vhttp_mode),
    sni: sanitizeDisplayText(fields.masque_sni || fields.sni || ''),
    ...(authToken ? { auth_token: authToken } : {}),
    ...(tlsInsecure ? { tls_insecure: true } : {}),
  };
}

export function translateMasqueErrorReason(
  errorCode: MasqueEditErrorCode,
  trFn: (ru: string, en: string) => string,
): string {
  switch (errorCode) {
    case 'empty_file':
      return trFn('пустой файл', 'empty file');
    case 'invalid_json':
      return trFn('некорректный JSON', 'invalid JSON syntax');
    case 'invalid_object':
      return trFn('ожидается JSON-объект', 'expected JSON object');
    case 'missing_endpoint':
      return trFn(
        'не указан endpoint_v4 / endpoint_v6 / server',
        'missing endpoint_v4 / endpoint_v6 / server',
      );
    case 'invalid_endpoint':
      return trFn('некорректный адрес сервера', 'invalid server endpoint');
    case 'invalid_port':
      return trFn('некорректный порт (1–65535)', 'invalid port (1-65535)');
    case 'missing_private_key':
      return trFn('отсутствует private_key', 'missing private_key');
    case 'invalid_private_key':
      return trFn(
        'некорректный EC private_key (ожидается SEC1 Base64 DER / PEM)',
        'invalid EC private_key (expected SEC1 Base64 DER / PEM)',
      );
    case 'missing_public_key':
      return trFn(
        'отсутствует public_key для профиля cloudflare',
        'missing public_key for cloudflare profile',
      );
    case 'invalid_public_key':
      return trFn(
        'некорректный EC public_key (ожидается SPKI Base64 DER / PEM)',
        'invalid EC public_key (expected SPKI Base64 DER / PEM)',
      );
    case 'missing_local_ip':
      return trFn(
        'не указан туннельный IPv4 или IPv6 (ip / ipv6)',
        'missing tunnel IPv4 or IPv6 (ip / ipv6)',
      );
    case 'invalid_ip':
      return trFn(
        'некорректный туннельный IPv4/IPv6 CIDR',
        'invalid tunnel IPv4/IPv6 CIDR',
      );
    case 'duplicate_entry':
      return trFn(
        'узел с такой конфигурацией уже существует в источнике',
        'a node with this configuration already exists in this source',
      );
    case 'invalid_index':
      return trFn('некорректный индекс узла', 'invalid node index');
  }
}

export function formatMasqueImportSummary(
  result: MasqueBatchImportResult,
  trFn: (ru: string, en: string) => string,
): {
  level: 'info' | 'warning' | 'error';
  headline: string;
  details: string[];
} {
  const parts: string[] = [];
  parts.push(
    trFn(
      `Импортировано: ${result.addedCount}`,
      `Imported: ${result.addedCount}`,
    ),
  );
  if (result.duplicateCount > 0) {
    parts.push(
      trFn(
        `дубликатов пропущено: ${result.duplicateCount}`,
        `duplicates skipped: ${result.duplicateCount}`,
      ),
    );
  }
  if (result.failures.length > 0) {
    parts.push(
      trFn(
        `с ошибкой: ${result.failures.length}`,
        `failed: ${result.failures.length}`,
      ),
    );
  }
  const headline = `${trFn('Пакетный импорт MASQUE', 'MASQUE batch import')}: ${parts.join(', ')}`;

  const maxDetails = 5;
  const details = result.failures
    .slice(0, maxDetails)
    .map(
      (f) => `${f.fileName}: ${translateMasqueErrorReason(f.errorCode, trFn)}`,
    );
  if (result.failures.length > maxDetails) {
    const rest = result.failures.length - maxDetails;
    details.push(trFn(`… и ещё ${rest}`, `… and ${rest} more`));
  }

  const level: 'info' | 'warning' | 'error' =
    result.failures.length === 0
      ? 'info'
      : result.addedCount > 0 || result.duplicateCount > 0
        ? 'warning'
        : 'error';

  return { level, headline, details };
}

function rawListFromUnknown(raw: unknown): string[] {
  if (Array.isArray(raw)) {
    return raw.map((v) => String(v ?? '').trim()).filter(Boolean);
  }
  if (typeof raw === 'string' && raw.trim()) {
    return [raw.trim()];
  }
  return [];
}

export function formatMasqueEffectiveTag(
  rawName: string,
  prefix?: string,
): string {
  const name = sanitizeDisplayText(rawName) || 'MASQUE';
  const pfx = sanitizeDisplayText(prefix || '');
  return pfx && !name.startsWith(pfx) ? `${pfx} ${name}` : name;
}

export function extractMasqueEntries(raw: unknown): MasqueConfigEntry[] {
  return rawListFromUnknown(raw)
    .map((item, idx) => parseStoredMasqueEntry(item, idx))
    .filter((item): item is MasqueConfigEntry => item !== null);
}

export function extractMasqueNodeNames(
  raw: unknown,
  opts?: { prefix?: string; fallbackId?: string },
): string[] {
  const list = rawListFromUnknown(raw);
  const pfx = sanitizeDisplayText(opts?.prefix || '');
  const fallbackId = String(opts?.fallbackId || '').trim();
  const names: string[] = [];
  const seen = new Set<string>();
  list.forEach((rawItem, idx) => {
    const parsed = parseStoredMasqueEntry(rawItem, idx);
    let nodeName = parsed ? parsed.name : '';
    if (!nodeName) {
      try {
        const obj = JSON.parse(rawItem) as { name?: unknown; tag?: unknown };
        nodeName = sanitizeDisplayText(String(obj?.name ?? obj?.tag ?? ''));
      } catch {
        // Ignore invalid JSON entry
      }
    }
    if (!nodeName) {
      nodeName = fallbackId
        ? idx === 0
          ? `masque-${fallbackId}`
          : `masque-${fallbackId}-${idx}`
        : `MASQUE #${idx + 1}`;
    }
    const tag = formatMasqueEffectiveTag(nodeName, pfx);
    if (tag && !seen.has(tag)) {
      seen.add(tag);
      names.push(tag);
    }
  });
  return names;
}

export function computeMasqueNodeRenames(
  prevEntries: string[],
  nextEntries: string[],
  opts?: {
    prevPrefix?: string;
    nextPrefix?: string;
    explicitRenames?: Array<[string, string]>;
  },
): Map<string, string> {
  const prevParsed = extractMasqueEntries(prevEntries);
  const nextParsed = extractMasqueEntries(nextEntries);
  const prevPfx = sanitizeDisplayText(opts?.prevPrefix || '');
  const nextPfx = sanitizeDisplayText(opts?.nextPrefix || '');

  const nextRawSet = new Set(nextParsed.map((e) => e.name));
  const nextEffSet = new Set(
    nextParsed.map((e) => formatMasqueEffectiveTag(e.name, nextPfx)),
  );

  const renames = new Map<string, string>();
  const addPair = (oldRaw: string, newRaw: string) => {
    const oRaw = sanitizeDisplayText(oldRaw);
    const nRaw = sanitizeDisplayText(newRaw);
    if (!oRaw || !nRaw) return;
    if (oRaw !== nRaw && !nextRawSet.has(oRaw) && nextRawSet.has(nRaw)) {
      renames.set(oRaw, nRaw);
    }
    const oEff = formatMasqueEffectiveTag(oRaw, prevPfx);
    const nEff = formatMasqueEffectiveTag(nRaw, nextPfx);
    if (oEff !== nEff && !nextEffSet.has(oEff) && nextEffSet.has(nEff)) {
      renames.set(oEff, nEff);
    }
  };

  if (Array.isArray(opts?.explicitRenames) && opts.explicitRenames.length > 0) {
    const chain = new Map<string, string>();
    for (const [fromRaw, toRaw] of opts.explicitRenames) {
      const f = sanitizeDisplayText(fromRaw);
      const t = sanitizeDisplayText(toRaw);
      if (!f || !t || f === t) continue;
      chain.set(f, t);
    }
    for (const prev of prevParsed) {
      let cur = prev.name;
      const visited = new Set<string>([cur]);
      while (chain.has(cur)) {
        const nxt = chain.get(cur)!;
        if (visited.has(nxt)) break;
        visited.add(nxt);
        cur = nxt;
      }
      if (cur !== prev.name) {
        addPair(prev.name, cur);
      }
    }
  }

  // Fallback matching by immutable config identity when names changed without explicit log
  const prevByKey = new Map<string, string[]>();
  prevParsed.forEach((e) => {
    const k = getMasqueEntryDedupKey(e);
    const arr = prevByKey.get(k) || [];
    arr.push(e.name);
    prevByKey.set(k, arr);
  });
  const nextByKey = new Map<string, string[]>();
  nextParsed.forEach((e) => {
    const k = getMasqueEntryDedupKey(e);
    const arr = nextByKey.get(k) || [];
    arr.push(e.name);
    nextByKey.set(k, arr);
  });
  for (const [k, oldNames] of prevByKey.entries()) {
    const newNames = nextByKey.get(k);
    if (
      oldNames.length === 1 &&
      newNames &&
      newNames.length === 1 &&
      !renames.has(oldNames[0])
    ) {
      addPair(oldNames[0], newNames[0]);
    }
  }

  // Handle source-level prefix changes when raw node names remained identical
  if (prevPfx !== nextPfx) {
    for (const prev of prevParsed) {
      if (nextRawSet.has(prev.name)) {
        addPair(prev.name, prev.name);
      }
    }
  }

  return renames;
}

export function rewriteMasqueNodeRef(
  rawRef: string,
  renameMap: Map<string, string>,
): string {
  const raw = String(rawRef || '').trim();
  if (!raw || renameMap.size === 0) return rawRef;
  if (raw.startsWith('srv:')) {
    const inner = raw.slice(4).trim();
    const mapped = renameMap.get(inner);
    return mapped ? `srv:${mapped}` : rawRef;
  }
  const mapped = renameMap.get(raw);
  return mapped ?? rawRef;
}

function rewriteStringListWithRenames(
  rawVal: unknown,
  renameMap: Map<string, string>,
): { changed: boolean; value: unknown } {
  if (Array.isArray(rawVal)) {
    let changed = false;
    const next = rawVal.map((item) => {
      if (typeof item !== 'string') return item;
      const rewritten = rewriteMasqueNodeRef(item, renameMap);
      if (rewritten !== item) changed = true;
      return rewritten;
    });
    return { changed, value: next };
  }
  if (typeof rawVal === 'string' && rawVal.trim()) {
    const rewritten = rewriteMasqueNodeRef(rawVal, renameMap);
    return { changed: rewritten !== rawVal, value: rewritten };
  }
  return { changed: false, value: rawVal };
}

export function rewriteMasqueBalancerSettingsJson(
  rawJson: string,
  renameMap: Map<string, string>,
): { changed: boolean; value: string } {
  const trimmed = String(rawJson || '').trim();
  if (!trimmed || renameMap.size === 0) {
    return { changed: false, value: rawJson };
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    return { changed: false, value: rawJson };
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    return { changed: false, value: rawJson };
  }
  const root = parsed as Record<string, unknown>;
  let changed = false;
  const listFields = [
    'outbound_group_levels',
    'include_outbounds',
    'exclude_outbounds',
    'include_servers',
    'exclude_servers',
  ];
  for (const balId of Object.keys(root)) {
    const cfg = root[balId];
    if (!cfg || typeof cfg !== 'object' || Array.isArray(cfg)) continue;
    const cfgObj = cfg as Record<string, unknown>;
    for (const field of listFields) {
      if (!(field in cfgObj)) continue;
      const res = rewriteStringListWithRenames(cfgObj[field], renameMap);
      if (res.changed) {
        cfgObj[field] = res.value;
        changed = true;
      }
    }
  }
  return changed
    ? { changed: true, value: JSON.stringify(root) }
    : { changed: false, value: rawJson };
}

export function rewriteMasqueDomainRules(
  rules: string[],
  renameMap: Map<string, string>,
): { changed: boolean; value: string[] } {
  if (!rules.length || renameMap.size === 0) {
    return { changed: false, value: rules };
  }
  let changed = false;
  const next = rules.map((line) => {
    const eqIdx = line.indexOf('=');
    if (eqIdx <= 0) return line;
    const lhs = line.slice(0, eqIdx).trim();
    const mapped = renameMap.get(lhs);
    if (!mapped || mapped === lhs) return line;
    changed = true;
    return `${mapped}=${line.slice(eqIdx + 1)}`;
  });
  return changed
    ? { changed: true, value: next }
    : { changed: false, value: rules };
}
