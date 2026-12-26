// @ts-nocheck
/* eslint-disable */
import { ValidationResult } from './types';

function asciiHostname(hostname: string): string | null {
  if (
    !hostname ||
    /[\s@:/]/.test(hostname) ||
    hostname.startsWith('.') ||
    hostname.endsWith('.')
  ) {
    return null;
  }

  try {
    return new URL(`http://${hostname}`).hostname;
  } catch {
    return null;
  }
}

function validAsciiDomain(hostname: string, requireDot = true): boolean {
  if (!hostname || hostname.length > 253) {
    return false;
  }

  const parts = hostname.split('.');

  if (parts.some((part) => !part || part.length > 63)) {
    return false;
  }

  if (parts.some((part) => !/^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/.test(part))) {
    return false;
  }

  if (!requireDot) {
    return true;
  }

  if (parts.length < 2) {
    return false;
  }

  const tld = parts[parts.length - 1];
  return /^(?:[a-z]{2,}|xn--[a-z0-9-]{2,59})$/.test(tld);
}

function hasNonAscii(value: string): boolean {
  for (let i = 0; i < value.length; i++) {
    if (value.charCodeAt(i) > 127) {
      return true;
    }
  }

  return false;
}

export function toAsciiDomain(domain: string): string {
  const trimmed = `${domain || ''}`.trim();

  if (!trimmed || !hasNonAscii(trimmed)) {
    return trimmed;
  }

  let prefix = '';
  let core = trimmed;
  if (core.startsWith('*.')) {
    prefix = '*.';
    core = core.slice(2);
  } else if (core.startsWith('.')) {
    prefix = '.';
    core = core.slice(1);
  }

  const slashIndex = core.indexOf('/');
  const host = slashIndex >= 0 ? core.slice(0, slashIndex) : core;
  const path = slashIndex >= 0 ? core.slice(slashIndex) : '';

  try {
    const ascii = new URL(`http://${host}`).hostname;
    return ascii ? `${prefix}${ascii}${path}` : trimmed;
  } catch {
    return trimmed;
  }
}

export function normalizeDomainRuleToken(token: string): string {
  const raw = `${token || ''}`.trim();

  if (!raw) {
    return raw;
  }

  const prefixed = raw.match(/^([a-z_]+):(.*)$/i);

  if (prefixed) {
    // keyword:/regex: patterns are opaque, only hostname prefixes are transliterated.
    return /^(?:full|domain)$/i.test(prefixed[1])
      ? `${prefixed[1]}:${toAsciiDomain(prefixed[2])}`
      : raw;
  }

  return toAsciiDomain(raw);
}

export function normalizeDomainRuleText(text: string): string {
  return `${text || ''}`
    .split(/\r\n|\r|\n/)
    .map((line) => {
      const hash = line.indexOf('#');
      const slashes = line.indexOf('//');
      let comment = -1;
      if (hash >= 0 && slashes >= 0) comment = Math.min(hash, slashes);
      else if (hash >= 0) comment = hash;
      else if (slashes >= 0) comment = slashes;

      const body = comment >= 0 ? line.slice(0, comment) : line;
      const tail = comment >= 0 ? line.slice(comment) : '';

      if (!hasNonAscii(body)) {
        return line;
      }

      return (
        body.replace(/[^\s,]+/g, (token) => normalizeDomainRuleToken(token)) +
        tail
      );
    })
    .join('\n');
}

export function validateDomain(
  domain: string,
  allowDotTLD = false,
): ValidationResult {
  const normalized = `${domain || ''}`.trim();

  if (allowDotTLD) {
    const dotTld = normalized.startsWith('.') ? normalized.slice(1) : '';
    const ascii = asciiHostname(dotTld);
    if (ascii && !ascii.includes('.') && validAsciiDomain(ascii, false)) {
      return { valid: true, message: _('Valid') };
    }
  }

  const slashIndex = normalized.indexOf('/');
  const rawHost =
    slashIndex >= 0 ? normalized.slice(0, slashIndex) : normalized;
  const hostname = rawHost.startsWith('*.') ? rawHost.slice(2) : rawHost;
  const path = slashIndex >= 0 ? normalized.slice(slashIndex) : '';

  if (path && /\s/.test(path)) {
    return { valid: false, message: _('Invalid domain address') };
  }

  const ascii = asciiHostname(hostname);

  if (!ascii || !validAsciiDomain(ascii)) {
    return { valid: false, message: _('Invalid domain address') };
  }

  return { valid: true, message: _('Valid') };
}
