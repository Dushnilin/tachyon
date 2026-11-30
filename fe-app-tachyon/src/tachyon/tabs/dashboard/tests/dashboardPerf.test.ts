import { describe, expect, it } from 'vitest';
import { buildSectionPinnedRuleIndex } from '../partials/renderSections';
import { Tachyon } from '../../../types';

describe('FE-OPT-DASH-01 regressions', () => {
  it('indexes exact codes, prefixed display names, first duplicate only, and non-leaf group codes in O(N+R)', () => {
    const leaves = Array.from({ length: 1200 }, (_, i) => ({
      code: `out-${i}`,
      displayName: i === 5 || i === 6 ? 'Node Duplicate' : `Node ${i}`,
      prefix: i < 600 ? 'SubA' : 'SubB',
      country: 'DE',
    })) as unknown as Tachyon.Outbound[];

    const groupOutbound = {
      code: 'bal-main',
      displayName: 'Group Balancer',
      urlTestInfo: { outbounds: leaves },
    } as unknown as Tachyon.Outbound;

    const section = {
      sectionName: 'sec_main',
      outbounds: [groupOutbound, ...leaves],
    } as unknown as Tachyon.OutboundGroup;

    const rules = [
      'out-0=example.com,foo.org',
      'SubA: Node Duplicate=dup-prefixed.org',
      'Node Duplicate=first-dup.org',
      'bal-main=group-pinned.org',
    ];

    const index = buildSectionPinnedRuleIndex(rules, section);
    expect(index.hasLeaves).toBe(true);
    expect(index.domainsByCode.get('out-0')).toEqual(['example.com', 'foo.org']);
    expect(index.domainsByCode.get('out-5')).toEqual([
      'dup-prefixed.org',
      'first-dup.org',
    ]);
    expect(index.domainsByCode.get('out-6')).toBeUndefined();
    expect(index.domainsByCode.get('bal-main')).toEqual(['group-pinned.org']);
  });
});
