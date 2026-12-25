import { signal } from '@preact/signals';

const STORAGE_KEY = 'tachyon_ui_privacy_mode_v1';

// Public connectivity check hosts and well-known test targets must remain readable
// even while privacy mode (Alt+P) masks private addresses and secrets.
const PRESERVED_PUBLIC_LITERALS = new Set([
  'gstatic.com',
  'www.gstatic.com',
  'connectivitycheck.gstatic.com',
  'gstatic.com/generate_204',
  'www.gstatic.com/generate_204',
  'connectivitycheck.gstatic.com/generate_204',
  'cp.cloudflare.com',
  'cp.cloudflare.com/generate_204',
  '1.1.1.1',
  '1.0.0.1',
  '8.8.8.8',
  '8.8.4.4',
  '9.9.9.9',
]);

function readInitialPrivacy(): boolean {
  try {
    return (
      typeof localStorage !== 'undefined' &&
      localStorage.getItem(STORAGE_KEY) === '1'
    );
  } catch {
    return false;
  }
}

export const privacyMode = signal<boolean>(readInitialPrivacy());

export function setPrivacyMode(enabled: boolean): void {
  privacyMode.value = enabled;
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(STORAGE_KEY, enabled ? '1' : '0');
    }
  } catch {
    // Ignore storage errors.
  }
}

export function togglePrivacyMode(): void {
  setPrivacyMode(!privacyMode.value);
}

function isPreservedHostOrUrl(raw: string): boolean {
  const clean = raw
    .trim()
    .toLowerCase()
    .replace(/^https?:\/\//, '')
    .replace(/\/+$/, '');
  return PRESERVED_PUBLIC_LITERALS.has(clean);
}

export function maskPrivateText(input: string): string {
  if (!privacyMode.value || !input) return input;
  const trimmed = input.trim();
  if (isPreservedHostOrUrl(trimmed)) return input;

  // Mask URLs except well-known public check endpoints.
  let out = input.replace(/https?:\/\/[^\s"'<>]+/gi, (match) =>
    isPreservedHostOrUrl(match) ? match : 'https://•••.•••/•••',
  );
  // Mask bearer / vpn:// / proxy share URIs.
  out = out.replace(
    /\b(?:vless|vmess|trojan|ss|hy2|hysteria2|tuic|vpn):\/\/[^\s"'<>]+/gi,
    '•••://•••',
  );
  // Mask IPv4 addresses except well-known public resolvers.
  out = out.replace(/\b(?:\d{1,3}\.){3}\d{1,3}\b/g, (ip) =>
    PRESERVED_PUBLIC_LITERALS.has(ip) ? ip : '•••.•••.•••.•••',
  );
  // Mask UUIDs.
  out = out.replace(
    /\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi,
    '••••••••-••••-••••-••••-••••••••••••',
  );
  return out;
}
