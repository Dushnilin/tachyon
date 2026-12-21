/* eslint-disable @typescript-eslint/no-explicit-any */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createStudioUciSync } from '../studioDeck';

async function flushPromises(rounds = 8) {
  for (let i = 0; i < rounds; i += 1) {
    await Promise.resolve();
  }
}

describe('issue #626: studioDeck auto-applies UCI changes', () => {
  const g = globalThis as Record<string, any>;
  const savedGlobals: Record<string, any> = {};
  const keysToRestore = ['E', 'uci', 'ui', 'L', 'fetch'];

  beforeEach(() => {
    vi.useFakeTimers();
    for (const k of keysToRestore) {
      savedGlobals[k] = g[k];
    }
    g.E = (tag: string, attrs?: Record<string, any>, children?: any) => ({
      tag,
      attrs: attrs || {},
      children,
    });
    g.L = { env: { lang: 'en' } };
  });

  afterEach(() => {
    vi.useRealTimers();
    for (const k of keysToRestore) {
      if (savedGlobals[k] === undefined) {
        delete g[k];
      } else {
        g[k] = savedGlobals[k];
      }
    }
  });

  it('runs uci.save -> ui.changes.init -> ui.changes.apply(true) for a single change', async () => {
    const order: string[] = [];
    g.uci = {
      state: {},
      sections: () => [],
      save: vi.fn(async () => {
        order.push('save');
      }),
    };
    g.ui = {
      addNotification: vi.fn(),
      changes: {
        init: vi.fn(async () => {
          order.push('init');
        }),
        apply: vi.fn(async (unchecked: boolean) => {
          order.push(`apply:${String(unchecked)}`);
        }),
      },
    };

    const sync = createStudioUciSync(350);
    await sync.notifyChanged();
    expect(order).toEqual(['save', 'init']);

    await vi.advanceTimersByTimeAsync(349);
    expect(order).toEqual(['save', 'init']);

    await vi.advanceTimersByTimeAsync(1);
    await flushPromises();
    await sync.flushForTests();

    expect(order).toEqual(['save', 'init', 'apply:true']);
    expect(g.ui.addNotification).not.toHaveBeenCalled();
  });

  it('falls back to POST /cgi-bin/luci/admin/uci/apply_unchecked when ui.changes.apply is missing', async () => {
    const fetchMock = vi.fn(async () => ({
      ok: true,
      status: 200,
      text: async () => JSON.stringify({ success: true }),
    }));
    g.fetch = fetchMock;
    g.uci = {
      state: {},
      sections: () => [],
      save: vi.fn(async () => null),
    };
    g.ui = {
      addNotification: vi.fn(),
      changes: {
        init: vi.fn(async () => null),
      },
    };

    const sync = createStudioUciSync(350);
    await sync.notifyChanged();
    await vi.advanceTimersByTimeAsync(350);
    await flushPromises();
    await sync.flushForTests();

    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(fetchMock).toHaveBeenCalledWith(
      '/cgi-bin/luci/admin/uci/apply_unchecked',
      { method: 'POST' },
    );
    expect(g.ui.changes.init).toHaveBeenCalledTimes(2);
    expect(g.ui.addNotification).not.toHaveBeenCalled();

    // Non-ok response must surface an error notification rather than failing silently.
    fetchMock.mockResolvedValueOnce({
      ok: false,
      status: 500,
      text: async () => JSON.stringify({ success: false, error: 'apply boom' }),
    });
    await sync.notifyChanged();
    await vi.advanceTimersByTimeAsync(350);
    await flushPromises();
    await sync.flushForTests();

    expect(g.ui.addNotification).toHaveBeenCalledTimes(1);
  });

  it('coalesces 3 rapid clicks into a single apply after the last uci.save()', async () => {
    const events: string[] = [];
    let saveIdx = 0;
    g.uci = {
      state: {},
      sections: () => [],
      save: vi.fn(async () => {
        saveIdx += 1;
        events.push(`save#${saveIdx}`);
      }),
    };
    g.ui = {
      addNotification: vi.fn(),
      changes: {
        init: vi.fn(async () => {
          events.push('init');
        }),
        apply: vi.fn(async () => {
          events.push('apply');
        }),
      },
    };

    const sync = createStudioUciSync(350);
    const p1 = sync.notifyChanged();
    await vi.advanceTimersByTimeAsync(100);
    const p2 = sync.notifyChanged();
    await vi.advanceTimersByTimeAsync(100);
    const p3 = sync.notifyChanged();
    await Promise.all([p1, p2, p3]);

    expect(events.filter((e) => e.startsWith('save#'))).toEqual([
      'save#1',
      'save#2',
      'save#3',
    ]);
    expect(g.ui.changes.apply).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(350);
    await flushPromises();
    await sync.flushForTests();

    expect(g.ui.changes.apply).toHaveBeenCalledTimes(1);
    expect(events.lastIndexOf('apply')).toBeGreaterThan(
      events.lastIndexOf('save#3'),
    );
  });

  it('retries once on a transient XHR abort during uci.save and succeeds silently', async () => {
    const saveMock = vi
      .fn()
      .mockRejectedValueOnce(new Error('XHR request aborted by browser'))
      .mockResolvedValueOnce(null);
    g.uci = {
      state: {},
      sections: () => [],
      save: saveMock,
    };
    g.ui = {
      addNotification: vi.fn(),
      changes: {
        init: vi.fn(async () => null),
        apply: vi.fn(async () => null),
      },
    };

    const sync = createStudioUciSync(350);
    const savePromise = sync.notifyChanged();
    await vi.advanceTimersByTimeAsync(400);
    await savePromise;
    await vi.advanceTimersByTimeAsync(350);
    await flushPromises();
    await sync.flushForTests();

    expect(saveMock).toHaveBeenCalledTimes(2);
    expect(g.ui.changes.apply).toHaveBeenCalledTimes(1);
    expect(g.ui.addNotification).not.toHaveBeenCalled();
  });

  it('shows one error notification when two consecutive XHR aborts happen during uci.save', async () => {
    const saveMock = vi
      .fn()
      .mockRejectedValueOnce(new Error('XHR request aborted by browser'))
      .mockRejectedValueOnce(new Error('XHR request aborted by browser'));
    g.uci = {
      state: {},
      sections: () => [],
      save: saveMock,
    };
    g.ui = {
      addNotification: vi.fn(),
      changes: {
        init: vi.fn(async () => null),
        apply: vi.fn(async () => null),
      },
    };

    const sync = createStudioUciSync(350);
    const savePromise = sync.notifyChanged();
    await vi.advanceTimersByTimeAsync(400);
    await savePromise;
    await flushPromises();

    expect(saveMock).toHaveBeenCalledTimes(2);
    expect(g.ui.changes.apply).not.toHaveBeenCalled();
    expect(g.ui.addNotification).toHaveBeenCalledTimes(1);
  });
});
