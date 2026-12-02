import { describe, expect, it, vi } from 'vitest';
import { TACHYON_UCI_PACKAGE } from '../constants';

class MockMutationObserver {
  observe() {}
  disconnect() {}
  takeRecords() {
    return [];
  }
}

vi.stubGlobal('MutationObserver', MockMutationObserver);
vi.stubGlobal('document', {
  body: {},
  createElement: () => ({}),
  getElementById: () => null,
  querySelector: () => null,
  querySelectorAll: () => [],
});

const SCOPE_PREFIXES = [
  `[id^="cbi-${TACHYON_UCI_PACKAGE}"]`,
  '.tachyon-view',
  '#modal_overlay',
  '.cbi-modal',
];

function stripCssComments(css: string): string {
  return css.replace(/\/\*[\s\S]*?\*\//g, '');
}

function parseRuleBlocks(
  css: string,
): Array<{ selectors: string[]; body: string }> {
  const clean = stripCssComments(css);
  const blocks: Array<{ selectors: string[]; body: string }> = [];
  const ruleRe = /([^{}@]+)\{([^{}]*)\}/g;
  let match: RegExpExecArray | null;
  while ((match = ruleRe.exec(clean)) !== null) {
    const selectors = match[1]
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    blocks.push({ selectors, body: match[2].trim() });
  }
  return blocks;
}

describe('cbi-dropdown collapsed styles (Issue #642)', async () => {
  const { GlobalStyles } = await import('../styles');
  const blocks = parseRuleBlocks(GlobalStyles);

  it('never forces display: block on all collapsed ul:not(.dropdown) > li without [display] or [placeholder]', () => {
    for (const prefix of SCOPE_PREFIXES) {
      const bareSelector = `${prefix} .cbi-dropdown:not([open]) > ul:not(.dropdown) > li`;
      const matching = blocks.filter((b) => b.selectors.includes(bareSelector));
      expect(matching).toEqual([]);
    }
  });

  it('never forces display: block on all ul.preview > li without [display] or [placeholder]', () => {
    for (const prefix of SCOPE_PREFIXES) {
      const bareCollapsed = `${prefix} .cbi-dropdown > ul.preview > li`;
      const bareOpen = `${prefix} .cbi-dropdown[open] > ul.preview > li`;
      expect(
        blocks.filter(
          (b) =>
            b.selectors.includes(bareCollapsed) ||
            b.selectors.includes(bareOpen),
        ),
      ).toEqual([]);
    }
  });

  it('displays only [display] items and [empty] [placeholder] items when collapsed', () => {
    const visibleBlock = blocks.find(
      (b) =>
        b.selectors.includes(
          `[id^="cbi-${TACHYON_UCI_PACKAGE}"] .cbi-dropdown:not([open]) > ul:not(.dropdown) > li[display]`,
        ) && /display:\s*block\s*!important/.test(b.body),
    );
    expect(visibleBlock).toBeDefined();

    for (const prefix of SCOPE_PREFIXES) {
      expect(visibleBlock?.selectors).toContain(
        `${prefix} .cbi-dropdown:not([open]) > ul:not(.dropdown) > li[display]`,
      );
      expect(visibleBlock?.selectors).toContain(
        `${prefix} .cbi-dropdown[empty]:not([open]) > ul:not(.dropdown) > li[placeholder]`,
      );
      expect(visibleBlock?.selectors).toContain(
        `${prefix} .cbi-dropdown > ul.preview > li[display]`,
      );
      expect(visibleBlock?.selectors).toContain(
        `${prefix} .cbi-dropdown[empty] > ul.preview > li[placeholder]`,
      );
    }
  });

  it('explicitly hides unselected items and non-empty placeholders when collapsed', () => {
    const hiddenBlock = blocks.find(
      (b) =>
        b.selectors.includes(
          `[id^="cbi-${TACHYON_UCI_PACKAGE}"] .cbi-dropdown:not([open]) > ul:not(.dropdown) > li:not([display]):not([placeholder])`,
        ) && /display:\s*none\s*!important/.test(b.body),
    );
    expect(hiddenBlock).toBeDefined();

    for (const prefix of SCOPE_PREFIXES) {
      expect(hiddenBlock?.selectors).toContain(
        `${prefix} .cbi-dropdown:not([open]) > ul:not(.dropdown) > li:not([display]):not([placeholder])`,
      );
      expect(hiddenBlock?.selectors).toContain(
        `${prefix} .cbi-dropdown:not([open]):not([empty]) > ul:not(.dropdown) > li[placeholder]:not([display])`,
      );
      expect(hiddenBlock?.selectors).toContain(
        `${prefix} .cbi-dropdown > ul.preview > li:not([display]):not([placeholder])`,
      );
      expect(hiddenBlock?.selectors).toContain(
        `${prefix} .cbi-dropdown:not([empty]) > ul.preview > li[placeholder]:not([display])`,
      );
    }
  });

  it('keeps [multiple]:not([open]) > ul.dropdown hidden and restricts open ul.preview to active items', () => {
    const multiHidden = blocks.find(
      (b) =>
        b.selectors.includes(
          `[id^="cbi-${TACHYON_UCI_PACKAGE}"] .cbi-dropdown[multiple]:not([open]) > ul.dropdown`,
        ) && /display:\s*none\s*!important/.test(b.body),
    );
    expect(multiHidden).toBeDefined();

    const openPreview = blocks.find(
      (b) =>
        b.selectors.includes(
          '.tachyon-view .cbi-dropdown[open] > ul.preview > li[display]',
        ) && /display:\s*block\s*!important/.test(b.body),
    );
    expect(openPreview).toBeDefined();
    expect(openPreview?.selectors).toContain(
      '.tachyon-view .cbi-dropdown[open][empty] > ul.preview > li[placeholder]',
    );
  });
});
