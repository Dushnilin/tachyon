import { describe, expect, it } from 'vitest';
import { serverFilterNameMatches } from '../serverFilterName';

describe('serverFilterNameMatches with UI disambiguation markers', () => {
  it('matches duplicate pool suffixes (#2) and [PROTO+TRANS] badges against canonical server names', () => {
    expect(serverFilterNameMatches('[sub1] DE Relay (#2)', ['DE Relay'])).toBe(
      true,
    );
    expect(
      serverFilterNameMatches('[sub1] DE Relay (#2) [VLESS+WS]', ['DE Relay']),
    ).toBe(true);
    expect(
      serverFilterNameMatches('US East [HY2]', ['US East [154.77 GiB]']),
    ).toBe(true);
    expect(
      serverFilterNameMatches('[sub1] DE Relay (#2)', ['[sub1] DE Relay']),
    ).toBe(true);
  });

  it('does not match distinct server names or distinct leading [prefix] tags', () => {
    expect(serverFilterNameMatches('[sub1] DE Relay (#2)', ['NL Relay'])).toBe(
      false,
    );
    expect(serverFilterNameMatches('[US] Relay', ['[DE] Relay'])).toBe(false);
    expect(
      serverFilterNameMatches('[sub1] DE Relay', ['[sub2] DE Relay']),
    ).toBe(false);
    expect(
      serverFilterNameMatches('[LTE] Europe 1 [154.77 GiB]', [
        '[5G] Europe 1 [151.02 GiB]',
      ]),
    ).toBe(false);
  });
});
