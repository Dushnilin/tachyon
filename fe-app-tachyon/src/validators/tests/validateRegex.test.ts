import { describe, expect, it } from 'vitest';
import { validateCoreRegex } from '../validateRegex';

describe('validateCoreRegex', () => {
  it('rejects lookahead and lookbehind the Rust engine cannot compile', () => {
    expect(validateCoreRegex('^ads(?!\\.example\\.com)').valid).toBe(false);
    expect(validateCoreRegex('(?=foo)bar').valid).toBe(false);
    expect(validateCoreRegex('(?<=a)b').valid).toBe(false);
    expect(validateCoreRegex('(?<!a)b').valid).toBe(false);
  });

  it('rejects back-references and named back-references', () => {
    expect(validateCoreRegex('(a)\\1').valid).toBe(false);
    expect(validateCoreRegex('(?P<x>a)(?P=x)').valid).toBe(false);
  });

  it('accepts constructs the kernel supports', () => {
    expect(validateCoreRegex('^(.+\\.)?example\\.com$').valid).toBe(true);
    expect(validateCoreRegex('(?:foo|bar)\\.example').valid).toBe(true);
    expect(validateCoreRegex('(?i)^example\\.(com|org)$').valid).toBe(true);
    expect(validateCoreRegex('(?P<name>a+)b').valid).toBe(true);
    expect(validateCoreRegex('^[а-яё]+\\.рф$').valid).toBe(true);
  });

  it('ignores brackets and escaped digits inside the pattern body', () => {
    expect(validateCoreRegex('^a[(?=!]b$').valid).toBe(true);
    expect(validateCoreRegex('^a(b)\\1c$').valid).toBe(false);
    expect(validateCoreRegex('^a[\\1]c$').valid).toBe(false);
  });

  it('reports a plain syntax error from the browser parser', () => {
    expect(validateCoreRegex('(unclosed').valid).toBe(false);
  });
});
