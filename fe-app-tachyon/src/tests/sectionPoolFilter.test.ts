/// <reference types="vite/client" />
import { describe, expect, it } from 'vitest';
import sectionSrc from '../views/section.ts?raw';
import stylesSrc from '../styles.ts?raw';

describe('section pool narrowing filter visibility and legacy binding', () => {
  it('exposes section_filter_mode and child filter fields for connection/fptn instead of __legacy_inline__', () => {
    const startIdx = sectionSrc.indexOf(
      '  const parseSectionPoolFilterValues =',
    );
    const endIdx = sectionSrc.indexOf(
      "  addAwgModeTitle(\n    '_awg_mode_import'",
      startIdx,
    );
    expect(startIdx).toBeGreaterThan(-1);
    expect(endIdx).toBeGreaterThan(startIdx);

    const poolBlock = sectionSrc.slice(startIdx, endIdx);
    expect(poolBlock).not.toContain('__legacy_inline__');
    expect(poolBlock).toContain("'section_filter_mode'");
    expect(poolBlock).toContain("o.depends('action', 'connection');");
    expect(poolBlock).toContain("o.depends('action', 'fptn');");

    for (const [primary, legacy, modes] of [
      ['section_include_prefixes', 'include_prefixes', "['include', 'mixed']"],
      ['section_exclude_prefixes', 'exclude_prefixes', "['exclude', 'mixed']"],
      [
        'section_include_countries',
        'include_countries',
        "['include', 'mixed']",
      ],
      [
        'section_exclude_countries',
        'exclude_countries',
        "['exclude', 'mixed']",
      ],
      ['section_include_regex', 'node_filter_allow', "['include', 'mixed']"],
      ['section_exclude_regex', 'node_filter_deny', "['exclude', 'mixed']"],
    ] as const) {
      expect(poolBlock).toContain(`'${primary}'`);
      expect(poolBlock).toContain(`'${legacy}'`);
      expect(poolBlock).toContain(modes);
    }
  });

  it('does not hide section_filter_mode in simple UI mode', () => {
    expect(stylesSrc).not.toContain('[data-name="section_filter_mode"]');
  });

  it('merges primary and legacy node_filter_deny without duplicates and unsets legacy keys on save', () => {
    const startIdx = sectionSrc.indexOf(
      '  const parseSectionPoolFilterValues =',
    );
    const bindEndIdx = sectionSrc.indexOf(
      "  o = section.taboption(\n    'settings',\n    form.ListValue,\n    'section_filter_mode'",
    );
    const helperCode = sectionSrc.slice(startIdx, bindEndIdx);

    const uciState: Record<string, Record<string, unknown>> = {
      Main: {
        section_filter_mode: 'exclude',
        section_exclude_regex: ['Без рекламы', 'LTE'],
        node_filter_deny: 'Без рекламы|LTE|Белые списки|Mobile filter',
      },
    };
    const unsetCalls: Array<[string, string, string]> = [];
    const uci = {
      get: (_pkg: string, sid: string, key: string) => uciState[sid]?.[key],
      unset: (pkg: string, sid: string, key: string) => {
        unsetCalls.push([pkg, sid, key]);
        if (uciState[sid]) delete uciState[sid][key];
      },
    };
    const protoCalls: string[] = [];
    const form = {
      DynamicList: {
        prototype: {
          write: (_sid: string, _val: unknown) => {
            protoCalls.push('write');
            return 'ok';
          },
          remove: (_sid: string) => {
            protoCalls.push('remove');
            return 'removed';
          },
        },
      },
    };

    const bind = new Function(
      'uci',
      'UCI_PACKAGE',
      'form',
      `${helperCode}\nreturn { mergeSectionPoolFilterValues, bindSectionPoolFilterOption };`,
    )(uci, 'tachyon', form) as {
      mergeSectionPoolFilterValues: (
        p: unknown,
        l: unknown,
        pipe?: boolean,
      ) => string[];
      bindSectionPoolFilterOption: (
        opt: Record<string, unknown>,
        primaryKey: string,
        legacyKey: string,
        modes: string[],
        pipe?: boolean,
      ) => void;
    };

    const opt: Record<string, unknown> = {
      dependsCalls: [] as unknown[],
      depends(cond: unknown) {
        (this.dependsCalls as unknown[]).push(cond);
      },
    };
    bind.bindSectionPoolFilterOption(
      opt,
      'section_exclude_regex',
      'node_filter_deny',
      ['exclude', 'mixed'],
      true,
    );

    const cfg = (opt.cfgvalue as (sid: string) => string[])('Main');
    expect(cfg).toEqual([
      'Без рекламы',
      'LTE',
      'Белые списки',
      'Mobile filter',
    ]);

    expect(
      (opt.write as (sid: string, val: unknown) => unknown)('Main', ['LTE']),
    ).toBe('ok');
    expect(protoCalls).toContain('write');
    expect(unsetCalls).toContainEqual(['tachyon', 'Main', 'node_filter_deny']);
    expect(uciState.Main.node_filter_deny).toBeUndefined();

    expect((opt.remove as (sid: string) => unknown)('Main')).toBe('removed');
    expect(protoCalls).toContain('remove');
  });
});
