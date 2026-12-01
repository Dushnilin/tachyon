/* eslint-disable @typescript-eslint/no-explicit-any */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const fsExec = vi.fn().mockResolvedValue({});

async function importUiPrefs() {
  vi.resetModules();
  return import('../uiPrefs');
}

describe('setRouterUiPrefs', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    fsExec.mockClear();
    (globalThis as any).fs = { exec: fsExec };
    delete (globalThis as any).uci;
    delete (globalThis as any).__tachyonUiPrefs;
  });

  afterEach(() => {
    vi.useRealTimers();
    delete (globalThis as any).fs;
    delete (globalThis as any).uci;
    delete (globalThis as any).__tachyonUiPrefs;
  });

  it('flushes a patch once and ignores an identical follow-up write', async () => {
    const { setRouterUiPrefs } = await importUiPrefs();

    setRouterUiPrefs({ ui_mode: 'advanced' });
    await vi.advanceTimersByTimeAsync(200);
    expect(fsExec).toHaveBeenCalledTimes(1);
    expect(JSON.parse(fsExec.mock.calls[0][1][1])).toEqual({
      ui_mode: 'advanced',
    });

    setRouterUiPrefs({ ui_mode: 'advanced' });
    await vi.advanceTimersByTimeAsync(200);
    expect(fsExec).toHaveBeenCalledTimes(1);
  });

  it('still flushes a real change and merges it with nothing stale', async () => {
    const { setRouterUiPrefs } = await importUiPrefs();

    setRouterUiPrefs({ ui_mode: 'advanced' });
    await vi.advanceTimersByTimeAsync(200);
    setRouterUiPrefs({ ui_mode: 'simple' });
    await vi.advanceTimersByTimeAsync(200);

    expect(fsExec).toHaveBeenCalledTimes(2);
    expect(JSON.parse(fsExec.mock.calls[1][1][1])).toEqual({
      ui_mode: 'simple',
    });
  });

  it('compares nested studio_views per entity instead of by reference', async () => {
    const { setRouterUiPrefs } = await importUiPrefs();

    setRouterUiPrefs({ studio_views: { section: 'cards' } });
    await vi.advanceTimersByTimeAsync(200);
    setRouterUiPrefs({ studio_views: { section: 'cards' } });
    await vi.advanceTimersByTimeAsync(200);
    expect(fsExec).toHaveBeenCalledTimes(1);

    setRouterUiPrefs({
      studio_views: { section: 'cards', server: 'pipeline' },
    });
    await vi.advanceTimersByTimeAsync(200);
    expect(fsExec).toHaveBeenCalledTimes(2);
    expect(JSON.parse(fsExec.mock.calls[1][1][1])).toEqual({
      studio_views: { server: 'pipeline' },
    });
  });

  it('does not arm a flush timer when there is no router-side exec', async () => {
    delete (globalThis as any).fs;
    const { setRouterUiPrefs } = await importUiPrefs();

    setRouterUiPrefs({ ui_mode: 'advanced' });

    expect(vi.getTimerCount()).toBe(0);
    expect((globalThis as any).__tachyonUiPrefs).toEqual(undefined);
  });
});
