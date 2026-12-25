export const MAX_AMNEZIA_COUNTRIES = 3;

const SUPPORTED_SCHEMES = new Map<string, string>([
  ['vless', 'VLESS'],
  ['vmess', 'VMess'],
  ['trojan', 'Trojan'],
  ['ss', 'Shadowsocks'],
  ['hy2', 'Hysteria2'],
  ['hysteria2', 'Hysteria2'],
  ['tuic', 'TUIC'],
  ['socks', 'SOCKS5'],
  ['socks5', 'SOCKS5'],
  ['http', 'HTTP'],
  ['https', 'HTTPS'],
  ['vpn', 'Amnezia'],
  ['fptn', 'FPTN'],
  ['fptnb', 'FPTN'],
]);

export type ProxyUriResult =
  | { ok: true; protocol: string; label: string }
  | { ok: false; error: string };

export function validateProxyUri(raw: string): ProxyUriResult {
  const uri = raw.trim();
  if (!uri) {
    return { ok: false, error: 'Empty URI' };
  }
  const sep = uri.indexOf('://');
  if (sep <= 0) {
    return { ok: false, error: 'Missing URI scheme' };
  }
  const scheme = uri.slice(0, sep).toLowerCase();
  const label = SUPPORTED_SCHEMES.get(scheme);
  if (!label) {
    return { ok: false, error: `Unsupported scheme: ${scheme}` };
  }
  const rest = uri.slice(sep + 3).trim();
  if (!rest) {
    return { ok: false, error: 'URI payload is empty' };
  }

  // Opaque token/payload schemes (vpn://, fptn://, vmess:// base64) only need a non-empty body.
  if (
    scheme === 'vpn' ||
    scheme === 'fptn' ||
    scheme === 'fptnb' ||
    scheme === 'vmess'
  ) {
    return { ok: true, protocol: scheme, label };
  }

  try {
    const parsed = new URL(uri);
    if (!parsed.hostname) {
      return { ok: false, error: 'Missing host in URI' };
    }
    if (parsed.port) {
      const p = Number(parsed.port);
      if (!Number.isInteger(p) || p < 1 || p > 65535) {
        return { ok: false, error: `Invalid port: ${parsed.port}` };
      }
    }
    return { ok: true, protocol: scheme, label };
  } catch {
    return { ok: false, error: 'Malformed URI syntax' };
  }
}

export function validateProxyList(raw: string): {
  valid: string[];
  errors: Array<{ line: number; value: string; error: string }>;
} {
  const valid: string[] = [];
  const errors: Array<{ line: number; value: string; error: string }> = [];
  const lines = raw.split(/\r?\n/);
  lines.forEach((line, idx) => {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith('#')) return;
    const res = validateProxyUri(trimmed);
    if (res.ok) {
      valid.push(trimmed);
    } else {
      errors.push({ line: idx + 1, value: trimmed, error: res.error });
    }
  });
  return { valid, errors };
}

export function validateOutboundJson(raw: string):
  | { ok: true; parsed: Record<string, unknown> }
  | { ok: false; error: string } {
  const trimmed = raw.trim();
  if (!trimmed) {
    return { ok: false, error: 'JSON cannot be empty' };
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    return { ok: false, error: 'Invalid JSON syntax' };
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    return { ok: false, error: 'Outbound JSON must be an object' };
  }
  const obj = parsed as Record<string, unknown>;
  const kind = obj.type ?? obj.protocol;
  if (typeof kind !== 'string' || !kind.trim()) {
    return { ok: false, error: 'Missing required "type" or "protocol" field' };
  }
  return { ok: true, parsed: obj };
}

export function validateAmneziaCountries(raw: string):
  | { ok: true; countries: string[] }
  | { ok: false; error: string; countries: string[] } {
  const countries = Array.from(
    new Set(
      raw
        .split(/[\s,;]+/)
        .map((c) => c.trim().toUpperCase())
        .filter(Boolean),
    ),
  );
  if (countries.length > MAX_AMNEZIA_COUNTRIES) {
    return {
      ok: false,
      error: `Select at most ${MAX_AMNEZIA_COUNTRIES} countries`,
      countries: countries.slice(0, MAX_AMNEZIA_COUNTRIES),
    };
  }
  for (const cc of countries) {
    if (!/^[A-Z]{2,3}$/.test(cc)) {
      return {
        ok: false,
        error: `Invalid country code: ${cc}`,
        countries,
      };
    }
  }
  return { ok: true, countries };
}
