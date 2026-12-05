import { describe, expect, it } from 'vitest';
import { BUILTIN_THEMES } from '../themes/themeCatalog';

function hexToRgb(hex: string): [number, number, number] {
  const clean = hex.replace(/^#/, '');
  return [
    parseInt(clean.slice(0, 2), 16),
    parseInt(clean.slice(2, 4), 16),
    parseInt(clean.slice(4, 6), 16),
  ];
}

function compositeOver(
  fg: [number, number, number],
  bg: [number, number, number],
  alpha: number,
): [number, number, number] {
  return [
    Math.round(fg[0] * alpha + bg[0] * (1 - alpha)),
    Math.round(fg[1] * alpha + bg[1] * (1 - alpha)),
    Math.round(fg[2] * alpha + bg[2] * (1 - alpha)),
  ];
}

function relativeLuminance([r, g, b]: [number, number, number]): number {
  const [rl, gl, bl] = [r, g, b].map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * rl + 0.7152 * gl + 0.0722 * bl;
}

function contrastRatio(
  c1: [number, number, number],
  c2: [number, number, number],
): number {
  const l1 = relativeLuminance(c1);
  const l2 = relativeLuminance(c2);
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

describe('Built-in theme WCAG 2.1 AA contrast invariants', () => {
  it('ensures text, text2, and text3 meet >= 4.5:1 on surface and text2 meets >= 4.5:1 on elevated', () => {
    expect(BUILTIN_THEMES.length).toBeGreaterThanOrEqual(18);
    for (const theme of BUILTIN_THEMES) {
      const surface = hexToRgb(theme.colors.surface);
      const elevated = hexToRgb(theme.colors.elevated);
      expect(
        contrastRatio(hexToRgb(theme.colors.text), surface),
        `${theme.id}: text on surface`,
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        contrastRatio(hexToRgb(theme.colors.text2), surface),
        `${theme.id}: text2 on surface`,
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        contrastRatio(hexToRgb(theme.colors.text3), surface),
        `${theme.id}: text3 on surface`,
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        contrastRatio(hexToRgb(theme.colors.text2), elevated),
        `${theme.id}: text2 on elevated`,
      ).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('ensures semantic status tokens (success, warn, danger, accentHover) meet >= 4.5:1 on surface and soft pills', () => {
    for (const theme of BUILTIN_THEMES) {
      const surface = hexToRgb(theme.colors.surface);
      const hover = hexToRgb(theme.colors.hover);
      const isLight = theme.scheme === 'light';
      const successAlpha = isLight ? 0.11 : 0.13;
      const dangerAlpha = isLight ? 0.1 : 0.13;

      const success = hexToRgb(theme.colors.success);
      const warn = hexToRgb(theme.colors.warn);
      const danger = hexToRgb(theme.colors.danger);
      const accentText = hexToRgb(theme.colors.accentHover);

      expect(
        contrastRatio(success, compositeOver(success, surface, successAlpha)),
        `${theme.id}: success on success-soft/surface`,
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        contrastRatio(success, compositeOver(success, hover, successAlpha)),
        `${theme.id}: success on success-soft/hover`,
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        contrastRatio(warn, compositeOver(warn, surface, successAlpha)),
        `${theme.id}: warn on warn-soft/surface`,
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        contrastRatio(danger, compositeOver(danger, surface, dangerAlpha)),
        `${theme.id}: danger on danger-soft/surface`,
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        contrastRatio(accentText, surface),
        `${theme.id}: accentHover on surface`,
      ).toBeGreaterThanOrEqual(4.5);
      expect(
        contrastRatio(accentText, hover),
        `${theme.id}: accentHover on hover`,
      ).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('keeps Material Light visually distinct from Apple Light (different bg and accent)', () => {
    const materialLight = BUILTIN_THEMES.find((t) => t.id === 'material-light');
    const appleLight = BUILTIN_THEMES.find((t) => t.id === 'apple-light');
    expect(materialLight).toBeDefined();
    expect(appleLight).toBeDefined();
    expect(materialLight?.colors.bg).not.toBe(appleLight?.colors.bg);
    expect(materialLight?.colors.accent).not.toBe(appleLight?.colors.accent);
  });
});
