export function isValidIpv4(raw: string): boolean {
  const s = raw.trim();
  const parts = s.split('.');
  if (parts.length !== 4) return false;
  for (const part of parts) {
    if (!/^\d{1,3}$/.test(part)) return false;
    if (part.length > 1 && part.startsWith('0')) return false;
    const n = Number(part);
    if (n < 0 || n > 255) return false;
  }
  return true;
}

export function isValidIpv6(raw: string): boolean {
  let s = raw.trim();
  if (!s) return false;
  if (s.startsWith('[') && s.endsWith(']')) {
    s = s.slice(1, -1);
  }
  const zoneIdx = s.indexOf('%');
  if (zoneIdx >= 0) {
    const zone = s.slice(zoneIdx + 1);
    if (!/^[a-zA-Z0-9_.-]+$/.test(zone)) return false;
    s = s.slice(0, zoneIdx);
  }
  if (!s.includes(':') || s.includes(':::')) return false;
  const doubleColons = s.split('::');
  if (doubleColons.length > 2) return false;

  const validateGroup = (g: string) => /^[0-9a-fA-F]{1,4}$/.test(g);
  const parseSide = (side: string): string[] | null => {
    if (!side) return [];
    const tokens = side.split(':');
    for (let i = 0; i < tokens.length; i += 1) {
      if (i === tokens.length - 1 && tokens[i].includes('.')) {
        if (!isValidIpv4(tokens[i])) return null;
        return [...tokens.slice(0, -1), '0', '0'];
      }
      if (!validateGroup(tokens[i])) return null;
    }
    return tokens;
  };

  if (doubleColons.length === 2) {
    const left = parseSide(doubleColons[0]);
    const right = parseSide(doubleColons[1]);
    if (!left || !right) return false;
    return left.length + right.length < 8;
  }
  const full = parseSide(s);
  return full !== null && full.length === 8;
}

export function isValidIp(raw: string): boolean {
  return isValidIpv4(raw) || isValidIpv6(raw);
}

export function isValidCidr(raw: string): boolean {
  const s = raw.trim();
  const slash = s.indexOf('/');
  if (slash <= 0 || slash !== s.lastIndexOf('/')) return false;
  const addr = s.slice(0, slash);
  const prefixStr = s.slice(slash + 1);
  if (!/^\d{1,3}$/.test(prefixStr)) return false;
  const prefix = Number(prefixStr);
  if (isValidIpv4(addr)) return prefix >= 0 && prefix <= 32;
  if (isValidIpv6(addr)) return prefix >= 0 && prefix <= 128;
  return false;
}

export function isValidDomain(raw: string): boolean {
  const s = raw.trim().replace(/^\*\./, '').replace(/\.$/, '');
  if (!s || s.length > 253 || s.includes(' ')) return false;
  if (isValidIp(s)) return false;
  const labels = s.split('.');
  if (labels.length < 2) return false;
  for (const label of labels) {
    if (
      !label ||
      label.length > 63 ||
      !/^[a-zA-Z0-9](?:[a-zA-Z0-9-]*[a-zA-Z0-9])?$/.test(label)
    ) {
      return false;
    }
  }
  const tld = labels[labels.length - 1];
  return /[a-zA-Z]/.test(tld);
}

export function isValidHttpUrl(raw: string): boolean {
  const s = raw.trim();
  if (!s) return false;
  try {
    const u = new URL(s);
    return (u.protocol === 'http:' || u.protocol === 'https:') && Boolean(u.hostname);
  } catch {
    return false;
  }
}

export function isValidHostPort(raw: string): boolean {
  const s = raw.trim();
  if (!s) return false;
  let host = '';
  let portStr = '';
  if (s.startsWith('[')) {
    const close = s.indexOf(']');
    if (close < 0 || s[close + 1] !== ':') return false;
    host = s.slice(1, close);
    portStr = s.slice(close + 2);
    if (!isValidIpv6(host)) return false;
  } else {
    const colon = s.lastIndexOf(':');
    if (colon <= 0) return false;
    host = s.slice(0, colon);
    portStr = s.slice(colon + 1);
    if (!isValidIpv4(host) && !isValidDomain(host) && host !== 'localhost') {
      return false;
    }
  }
  if (!/^\d{1,5}$/.test(portStr)) return false;
  const port = Number(portStr);
  return port >= 1 && port <= 65535;
}

const DNS_SCHEMES = new Set([
  'udp:',
  'tcp:',
  'tls:',
  'https:',
  'quic:',
  'h3:',
]);

export function isValidDnsServer(raw: string): boolean {
  const s = raw.trim();
  if (!s) return false;
  if (isValidIp(s) || isValidHostPort(s)) return true;
  try {
    const u = new URL(s);
    return DNS_SCHEMES.has(u.protocol) && Boolean(u.hostname);
  } catch {
    return false;
  }
}

export function parseMultilineList(raw: string): string[] {
  return Array.from(
    new Set(
      raw
        .split(/[\r\n,;]+/)
        .map((item) => item.trim())
        .filter(Boolean),
    ),
  );
}
