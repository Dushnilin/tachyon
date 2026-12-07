/* eslint-disable @typescript-eslint/no-explicit-any */
import { beforeAll, describe, expect, it } from 'vitest';

let balancersView: any;

describe('balancers cached pool choices normalization (#725)', () => {
  beforeAll(async () => {
    (globalThis as any)._ = (s: string) => s;
    (globalThis as any).main = { TACHYON_UCI_PACKAGE: 'tachyon' };
    (globalThis as any).baseclass = { extend: (obj: any) => obj };
    (globalThis as any).form = {};
    (globalThis as any).dom = {};
    (globalThis as any).ui = {};
    (globalThis as any).uci = {
      get: () => null,
      set: () => {},
      sections: () => [],
    };
    (globalThis as any).rpc = { declare: () => () => Promise.resolve({}) };
    (globalThis as any).fs = { exec: () => Promise.resolve({ code: 0 }) };
    const mod = await import('../../views/balancers');
    balancersView = mod.default;
  });

  it('normalizes both { value, label } objects and [name, label] tuples without TypeError', () => {
    expect(
      balancersView.normalizeCachedPoolServerEntry({
        value: 'de-01',
        label: 'Germany 01 [VLESS]',
      }),
    ).toEqual(['de-01', 'Germany 01 [VLESS]']);

    expect(
      balancersView.normalizeCachedPoolServerEntry(['nl-02', 'Netherlands 02']),
    ).toEqual(['nl-02', 'Netherlands 02']);

    expect(
      balancersView.normalizeCachedPoolServerEntry({ value: 'fi-03' }),
    ).toEqual(['fi-03', 'fi-03']);

    expect(balancersView.normalizeCachedPoolServerEntry(null)).toBeNull();
    expect(balancersView.normalizeCachedPoolServerEntry({})).toBeNull();
  });
});
