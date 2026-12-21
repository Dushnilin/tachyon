import { describe, expect, it } from 'vitest';

import {
  VERSION_PICKER_CACHE_TTL_MS,
  createVersionPickerCache,
} from '../versionPickerCache';
import type { Tachyon } from '../../../types';

function makeRelease(tag: string): Tachyon.ComponentRelease {
  return {
    tag,
    name: tag,
    published: '2026-12-02T16:55:24Z',
    prerelease: tag.includes('-'),
    release_url: `https://github.com/Dushnilin/tachyon/releases/tag/${tag}`,
    body: `Release ${tag}`,
  };
}

describe('versionPickerCache', () => {
  it('stores and retrieves cached release pages until TTL expires', () => {
    const cache = createVersionPickerCache(60_000);
    const page1 = [makeRelease('v2.0.0-rc.9')];

    cache.set('tachyon', 1, page1, 1_000);

    expect(cache.get('tachyon', 1, 30_000)).toEqual(page1);
    expect(cache.get('tachyon', 1, 60_999)).toEqual(page1);
    expect(cache.get('tachyon', 1, 61_000)).toBeUndefined();
    expect(cache.get('tachyon', 1, 61_000)).toBeUndefined();
    expect(VERSION_PICKER_CACHE_TTL_MS).toBe(60_000);
  });

  it('invalidates only the requested component or clears all entries', () => {
    const cache = createVersionPickerCache();
    const tachyonP1 = [makeRelease('v2.0.0-rc.9')];
    const tachyonP2 = [makeRelease('v2.0.0-rc.4')];
    const coreP1 = [makeRelease('v0.7.0-rc.5')];

    cache.set('tachyon', 1, tachyonP1, 1_000);
    cache.set('tachyon', 2, tachyonP2, 1_000);
    cache.set('tachyon-core', 1, coreP1, 1_000);

    cache.invalidate('tachyon');

    expect(cache.get('tachyon', 1, 2_000)).toBeUndefined();
    expect(cache.get('tachyon', 2, 2_000)).toBeUndefined();
    expect(cache.get('tachyon-core', 1, 2_000)).toEqual(coreP1);

    cache.invalidate();

    expect(cache.get('tachyon-core', 1, 2_000)).toBeUndefined();
  });

  it('keeps release pages isolated per update channel and invalidates all channels for a component', () => {
    const cache = createVersionPickerCache();
    const stableP1 = [makeRelease('v2.0.0')];
    const betaP1 = [makeRelease('v2.0.1-rc.2'), makeRelease('v2.0.0')];
    const coreBetaP1 = [makeRelease('v0.7.1'), makeRelease('v0.7.0-rc.7')];

    cache.set('tachyon', 1, stableP1, 1_000, 'stable');
    cache.set('tachyon', 1, betaP1, 1_000, 'beta');
    cache.set('tachyon-core', 1, coreBetaP1, 1_000, 'beta');

    expect(cache.get('tachyon', 1, 2_000, 'stable')).toEqual(stableP1);
    expect(cache.get('tachyon', 1, 2_000, 'beta')).toEqual(betaP1);
    expect(cache.get('tachyon', 1, 2_000, 'auto')).toBeUndefined();

    cache.invalidate('tachyon');

    expect(cache.get('tachyon', 1, 2_000, 'stable')).toBeUndefined();
    expect(cache.get('tachyon', 1, 2_000, 'beta')).toBeUndefined();
    expect(cache.get('tachyon-core', 1, 2_000, 'beta')).toEqual(coreBetaP1);
  });
});
