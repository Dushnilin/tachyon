import { describe, expect, it } from 'vitest';
import { humanizeRuntimeTag } from '../../../helpers/humanizeTag';

describe('FE-FIX-FAILOVER-01 tag humanization & priority regressions', () => {
  it('humanizes bal- tags for hyphenated section ids cleanly and prefers longest balancer suffix match', () => {
    const knownLabel = humanizeRuntimeTag('bal-my-custom-sec-main', undefined, {
      context: {
        sections: [],
        balancers: [{ id: 'main', name: 'Primary Failover' }],
        servers: [],
        sources: [],
      },
    });
    expect(knownLabel).toBe('Primary Failover');

    const nestedSuffixLabel = humanizeRuntimeTag(
      'bal-my-custom-sec-eu-main',
      undefined,
      {
        context: {
          sections: [],
          balancers: [
            { id: 'main', name: 'Generic Main' },
            { id: 'eu-main', name: 'EU Primary Failover' },
          ],
          servers: [],
          sources: [],
        },
      },
    );
    expect(nestedSuffixLabel).toBe('EU Primary Failover');
  });

  it('humanizes structured bal_prio_ tags for hyphenated sections', () => {
    const structured = humanizeRuntimeTag(
      'bal-my-custom-sec-bal_prio_1',
      undefined,
      {
        context: {
          sections: [],
          balancers: [],
          servers: [],
          sources: [],
        },
      },
    );
    expect(structured).toBeTruthy();
    expect(structured).not.toBe('bal-my-custom-sec-bal_prio_1');
  });
});
