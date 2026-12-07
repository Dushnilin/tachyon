import { describe, expect, it } from 'vitest';
import {
  normalizeDomainRuleText,
  normalizeDomainRuleToken,
  toAsciiDomain,
  validateDomain,
} from '../validateDomain';

describe('toAsciiDomain', () => {
  it('encodes unicode hostnames into punycode', () => {
    expect(toAsciiDomain('яндекс.рф')).toBe('xn--d1acpjx3f.xn--p1ai');
    expect(toAsciiDomain('пример.рф')).toBe('xn--e1afmkfd.xn--p1ai');
  });

  it('keeps ascii hostnames byte for byte', () => {
    expect(toAsciiDomain('example.com')).toBe('example.com');
    expect(toAsciiDomain('xn--d1acpjx3f.xn--p1ai')).toBe(
      'xn--d1acpjx3f.xn--p1ai',
    );
    expect(toAsciiDomain('Example.COM')).toBe('Example.COM');
  });
});

describe('normalizeDomainRuleToken', () => {
  it('transliterates hostname prefixes and bare domains', () => {
    expect(normalizeDomainRuleToken('full:яндекс.рф')).toBe(
      'full:xn--d1acpjx3f.xn--p1ai',
    );
    expect(normalizeDomainRuleToken('domain:почта.рф')).toBe(
      'domain:xn--80a1acny.xn--p1ai',
    );
  });

  it('leaves keyword and regex patterns untouched', () => {
    expect(normalizeDomainRuleToken('keyword:яндекс')).toBe('keyword:яндекс');
    expect(normalizeDomainRuleToken('regex:^пример\\.рф$')).toBe(
      'regex:^пример\\.рф$',
    );
  });
});

describe('normalizeDomainRuleText', () => {
  it('produces the punycode the core config needs', () => {
    expect(normalizeDomainRuleText('яндекс.рф')).toBe('xn--d1acpjx3f.xn--p1ai');
    expect(normalizeDomainRuleText('яндекс.рф\nvk.com')).toBe(
      'xn--d1acpjx3f.xn--p1ai\nvk.com',
    );
  });

  it('keeps comments and ascii-only lines intact', () => {
    const text = 'яндекс.рф // наш поиск\nvk.com # соцсеть\nexample.org';

    expect(normalizeDomainRuleText(text)).toBe(
      'xn--d1acpjx3f.xn--p1ai // наш поиск\nvk.com # соцсеть\nexample.org',
    );
  });
});

describe('validateDomain', () => {
  it('accepts cyrillic domains and wildcards that the normalizer turns into punycode', () => {
    expect(validateDomain('яндекс.рф').valid).toBe(true);
    expect(validateDomain('*.яндекс.рф').valid).toBe(true);
    expect(validateDomain('.рф', true).valid).toBe(true);
    expect(validateDomain('.ygg', true).valid).toBe(true);
    expect(toAsciiDomain('*.яндекс.рф')).toBe('*.xn--d1acpjx3f.xn--p1ai');
  });

  it('still rejects garbage', () => {
    expect(validateDomain('не домен').valid).toBe(false);
    expect(validateDomain('http://яндекс.рф/путь с пробелом').valid).toBe(
      false,
    );
  });
});
