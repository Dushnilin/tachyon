/* eslint-disable @typescript-eslint/no-explicit-any */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { createDnsBlockStatsController } from '../dnsBlockStatsPanel';

const payload = {
  ok: true,
  period: '24h',
  generated_at: 1_700_000_000,
  total_blocked: 5,
  unique_clients: 1,
  unique_domains: 2,
  clients: [],
  top_domains: [],
  top_rules: [],
  top_lists: [],
  recent_events: [],
};

describe('dns block stats refresh guard', () => {
  let panelHidden = true;
  let body: { replaceChildren: ReturnType<typeof vi.fn> };

  beforeEach(() => {
    vi.useFakeTimers();
    panelHidden = true;
    body = { replaceChildren: vi.fn() };

    (globalThis as any).E = (tag: string, attrs: any, children: any) => ({
      tag,
      attrs,
      children,
    });
    (globalThis as any).document = {
      hidden: false,
      documentElement: { lang: 'en' },
      querySelector: () => null,
      getElementById: (id: string) => {
        if (id === 'monitoring-dns-block-stats-body') return body;
        if (id === 'monitoring-dns-block-stats') {
          return {
            classList: {
              contains: (name: string) =>
                name === 'tachyon_monitoring-page__dns-panel--hidden' &&
                panelHidden,
            },
          };
        }
        return null;
      },
    };
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('neither polls nor renders the hidden panel', async () => {
    const fetchImpl = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => payload,
    });
    const controller = createDnsBlockStatsController(fetchImpl as any);

    controller.mount();
    await vi.advanceTimersByTimeAsync(10_000);

    expect(fetchImpl).not.toHaveBeenCalled();
    expect(body.replaceChildren).not.toHaveBeenCalled();

    // Opening the Blocked tab makes the panel visible and allows a fetch again.
    panelHidden = false;
    await controller.refresh();

    expect(fetchImpl).toHaveBeenCalledTimes(1);
    expect(body.replaceChildren).toHaveBeenCalledTimes(1);

    controller.unmount();
  });

  it('does not rebuild identical data on the next poll', async () => {
    panelHidden = false;
    const fetchImpl = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => payload,
    });
    const controller = createDnsBlockStatsController(fetchImpl as any);

    controller.mount();
    await vi.advanceTimersByTimeAsync(0);
    expect(fetchImpl).toHaveBeenCalledTimes(1);
    expect(body.replaceChildren).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(10_000);

    expect(fetchImpl).toHaveBeenCalledTimes(2);
    expect(body.replaceChildren).toHaveBeenCalledTimes(1);

    controller.unmount();
  });
});
