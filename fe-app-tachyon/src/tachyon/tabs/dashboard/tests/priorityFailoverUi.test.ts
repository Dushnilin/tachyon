import { describe, expect, it } from 'vitest';
import {
  RuntimeTagDisplayContext,
  humanizeRuntimeTag,
} from '../../../helpers/humanizeTag';

function makeContext(
  overrides: Partial<RuntimeTagDisplayContext> = {},
): RuntimeTagDisplayContext {
  return {
    exact: new Map<string, string>(),
    lower: new Map<string, string>(),
    sections: [],
    balancers: [],
    servers: [],
    ...overrides,
  };
}

describe('FE-FIX-FAILOVER-01 tag humanization & priority regressions', () => {
  it('humanizes bal- tags for hyphenated section ids cleanly and prefers longest balancer suffix match', () => {
    const knownLabel = humanizeRuntimeTag('bal-my-custom-sec-main', undefined, {
      context: makeContext({
        balancers: [{ id: 'main', name: 'Primary Failover' }],
      }),
    });
    expect(knownLabel).toBe('Primary Failover');

    const nestedSuffixLabel = humanizeRuntimeTag(
      'bal-my-custom-sec-eu-main',
      undefined,
      {
        context: makeContext({
          balancers: [
            { id: 'main', name: 'Generic Main' },
            { id: 'eu-main', name: 'EU Primary Failover' },
          ],
        }),
      },
    );
    expect(nestedSuffixLabel).toBe('EU Primary Failover');

    const explicitSectionMatch = humanizeRuntimeTag(
      'bal-my-custom-sec-eu-tier-1',
      undefined,
      {
        context: makeContext({
          sections: [
            { id: 'my', label: 'Short' },
            { id: 'my-custom-sec', label: 'Streaming' },
          ],
          balancers: [{ id: 'eu-tier-1', name: 'EU Tier 1' }],
        }),
      },
    );
    expect(explicitSectionMatch).toBe('EU Tier 1');
  });

  it('humanizes structured bal_prio_ and selector tags for hyphenated sections', () => {
    const structured = humanizeRuntimeTag(
      'bal-my-custom-sec-bal_prio_1',
      undefined,
      {
        context: makeContext(),
      },
    );
    expect(structured).toBeTruthy();
    expect(structured).not.toBe('bal-my-custom-sec-bal_prio_1');

    const selectorLabel = humanizeRuntimeTag('sel-my-custom-sec', undefined, {
      context: makeContext({
        sections: [{ id: 'my-custom-sec', label: 'Media Failover' }],
      }),
    });
    expect(selectorLabel).toBe('Media Failover');
  });

  it('prefers exact and lower-case display map hits when populated', () => {
    const exact = new Map<string, string>([
      ['bal-sec-a-prio', 'Mapped Priority Group'],
    ]);
    expect(
      humanizeRuntimeTag('bal-sec-a-prio', undefined, {
        context: makeContext({ exact }),
      }),
    ).toBe('Mapped Priority Group');
  });
});
