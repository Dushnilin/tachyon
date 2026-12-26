// @ts-nocheck
/* eslint-disable */
import { ValidationResult } from './types';

/**
 * Names the first construct the Rust `regex` engine used by tachyon-core cannot
 * compile, or null when the pattern stays within what that engine supports.
 */
function unsupportedConstruct(pattern: string): string | null {
  let inClass = false;

  for (let i = 0; i < pattern.length; i++) {
    const ch = pattern[i];

    if (ch === '\\') {
      const next = pattern[i + 1] || '';
      if (next >= '1' && next <= '9') {
        return _('back-reference');
      }
      i++;
      continue;
    }

    if (inClass) {
      if (ch === ']') inClass = false;
      continue;
    }

    if (ch === '[') {
      inClass = true;
      continue;
    }

    if (ch !== '(' || pattern[i + 1] !== '?') {
      continue;
    }

    const rest = pattern.slice(i + 2);

    if (rest.startsWith('=')) return _('lookahead (?=...)');
    if (rest.startsWith('!')) return _('negative lookahead (?!...)');
    if (rest.startsWith('<=')) return _('lookbehind (?<=...)');
    if (rest.startsWith('<!')) return _('negative lookbehind (?<!...)');
    if (rest.startsWith('P=')) return _('named back-reference (?P=name)');
    if (rest.startsWith('>')) return _('atomic group (?>...)');
    if (/^[(?&]/.test(rest)) return _('conditional or recursive group');
  }

  return null;
}

/**
 * Rewrite the syntax JavaScript lacks (`(?i)`, `(?i:...)`, `(?P<name>...)`) so
 * the browser parser can still catch plain typos that the Rust engine rejects.
 */
function forBrowserParser(pattern: string): string {
  return pattern
    .replace(/\(\?P</g, '(?<')
    .replace(/\(\?[a-zA-Z-]+([:)])/g, (_match, tail) =>
      tail === ':' ? '(?:' : '',
    );
}

export function validateCoreRegex(pattern: string): ValidationResult {
  const normalized = pattern ? `${pattern}`.trim() : '';

  if (!normalized.length) {
    return { valid: false, message: _('Value cannot be empty') };
  }

  const unsupported = unsupportedConstruct(normalized);

  if (unsupported) {
    return {
      valid: false,
      message: `${_('Unsupported by the routing engine')}: ${unsupported}`,
    };
  }

  try {
    new RegExp(forBrowserParser(normalized));
  } catch (err) {
    const detail =
      err instanceof Error && err.message ? err.message : normalized;
    return {
      valid: false,
      message: `${_('Invalid regular expression')}: ${detail}`,
    };
  }

  return { valid: true, message: _('Valid') };
}
