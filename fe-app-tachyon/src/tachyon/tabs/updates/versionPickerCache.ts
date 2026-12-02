import { Tachyon } from '../../types';

export const VERSION_PICKER_CACHE_TTL_MS = 60_000;

interface VersionPickerCacheEntry {
  releases: Tachyon.ComponentRelease[];
  cachedAt: number;
}

export function createVersionPickerCache(ttlMs = VERSION_PICKER_CACHE_TTL_MS) {
  const entries = new Map<string, VersionPickerCacheEntry>();

  function cacheKey(component: Tachyon.ComponentName, page: number) {
    return `${component}:${page}`;
  }

  return {
    get(
      component: Tachyon.ComponentName,
      page: number,
      now = Date.now(),
    ): Tachyon.ComponentRelease[] | undefined {
      const key = cacheKey(component, page);
      const entry = entries.get(key);
      if (!entry) {
        return undefined;
      }
      if (now - entry.cachedAt >= ttlMs) {
        entries.delete(key);
        return undefined;
      }
      return entry.releases;
    },

    set(
      component: Tachyon.ComponentName,
      page: number,
      releases: Tachyon.ComponentRelease[],
      now = Date.now(),
    ): void {
      entries.set(cacheKey(component, page), {
        releases,
        cachedAt: now,
      });
    },

    invalidate(component?: Tachyon.ComponentName): void {
      if (!component) {
        entries.clear();
        return;
      }
      const prefix = `${component}:`;
      for (const key of entries.keys()) {
        if (key.startsWith(prefix)) {
          entries.delete(key);
        }
      }
    },
  };
}
