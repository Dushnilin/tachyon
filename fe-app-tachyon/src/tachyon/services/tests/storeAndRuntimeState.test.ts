import { describe, expect, it, vi } from 'vitest';
import { StoreService } from '../store.service';
import { TachyonLogWatcher } from '../tachyonLogWatcher.service';

describe('FE-OPT-STATE-01 regressions', () => {
  it('subscribeKey short-circuits unchanged object references without invoking listener', () => {
    const heavy = {
      items: Array.from({ length: 200 }, (_, i) => ({
        id: `n-${i}`,
        name: `Node ${i}`,
      })),
    };
    const store = new StoreService({
      heavy,
      counter: 1,
    });
    const listener = vi.fn();
    const unsub = store.subscribeKey('heavy', listener);

    const callsBefore = listener.mock.calls.length;
    store.set({ counter: 2 });
    store.set({ counter: 3 });

    expect(listener.mock.calls.length).toBe(callsBefore);
    unsub();
  });

  it('StoreService.reset emits only actually changed keys', () => {
    const store = new StoreService({
      a: { x: 1 },
      b: { y: 2 },
    });
    const listener = vi.fn();
    store.subscribe(listener);
    listener.mockClear();

    store.set({ a: { x: 9 } });
    listener.mockClear();
    store.reset(['a']);

    expect(listener).toHaveBeenCalledTimes(1);
    expect(Object.keys(listener.mock.calls[0][2])).toEqual(['a']);
  });

  it('TachyonLogWatcher pause clears interval and resume restores polling', async () => {
    vi.useFakeTimers();
    const watcher = TachyonLogWatcher.getInstance();
    try {
      watcher.stop();
      watcher.reset();
      const fetcher = vi.fn().mockResolvedValue('line-a');

      watcher.init(fetcher, { intervalMs: 1000 });
      watcher.start();
      await Promise.resolve();
      await Promise.resolve();
      expect(fetcher).toHaveBeenCalledTimes(1);

      watcher.pause();
      await vi.advanceTimersByTimeAsync(5000);
      expect(fetcher).toHaveBeenCalledTimes(1);

      watcher.resume();
      await Promise.resolve();
      await Promise.resolve();
      expect(fetcher).toHaveBeenCalledTimes(2);
      await vi.advanceTimersByTimeAsync(1000);
      expect(fetcher).toHaveBeenCalledTimes(3);
    } finally {
      watcher.stop();
      vi.useRealTimers();
    }
  });
});
