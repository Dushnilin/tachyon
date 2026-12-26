// @ts-nocheck
/* eslint-disable */
/* eslint-disable @typescript-eslint/no-explicit-any */

export interface RouterUiPrefs {
  dashboard_layout?: any;
  studio_views?: Record<string, 'cards' | 'pipeline'>;
  ui_mode?: 'simple' | 'advanced';
  sidebar_pos?: 'left' | 'top';
  layout_width?: 'compact' | 'full';
  sidebar_collapsed?: boolean;
  topbar_collapsed?: boolean;
  dashboard_show_hidden?: boolean;
  [key: string]: any;
}

let pendingPatch: RouterUiPrefs = {};
let saveTimer: ReturnType<typeof setTimeout> | null = null;

function valuesEqual(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (!a || !b || typeof a !== 'object' || typeof b !== 'object') return false;
  try {
    return JSON.stringify(a) === JSON.stringify(b);
  } catch {
    return false;
  }
}

// Every UI preference is written through here, including settings that a
// component re-applies on each render. Dropping the keys whose value already
// matches keeps an idle page from flushing identical prefs to the router.
function pickChangedPrefs(
  current: RouterUiPrefs,
  patch: RouterUiPrefs,
): RouterUiPrefs {
  const changed: RouterUiPrefs = {};
  for (const key of Object.keys(patch)) {
    if (
      key === 'studio_views' &&
      patch.studio_views &&
      typeof patch.studio_views === 'object'
    ) {
      const currentViews = (current.studio_views || {}) as Record<
        string,
        'cards' | 'pipeline'
      >;
      const changedViews: Record<string, 'cards' | 'pipeline'> = {};
      for (const [type, mode] of Object.entries(patch.studio_views)) {
        if (currentViews[type] !== mode) {
          changedViews[type] = mode;
        }
      }
      if (Object.keys(changedViews).length > 0) {
        changed.studio_views = changedViews;
      }
      continue;
    }
    if (!valuesEqual(current[key], patch[key])) {
      changed[key] = patch[key];
    }
  }
  return changed;
}

export function getRouterUiPrefs(): RouterUiPrefs {
  const g = globalThis as any;
  if (g.__tachyonUiPrefs && typeof g.__tachyonUiPrefs === 'object') {
    return g.__tachyonUiPrefs;
  }
  try {
    const uciObj = g.uci;
    if (uciObj && typeof uciObj.get === 'function') {
      const raw = uciObj.get('tachyon', 'settings', 'ui_prefs_json');
      if (raw && typeof raw === 'string') {
        const parsed = JSON.parse(raw);
        if (parsed && typeof parsed === 'object') {
          g.__tachyonUiPrefs = parsed;
          return parsed;
        }
      }
    }
  } catch {
    // ignore parse errors
  }
  return {};
}

export function hydrateRouterUiPrefs(incoming: any): void {
  if (!incoming || typeof incoming !== 'object') return;
  const g = globalThis as any;
  const current =
    g.__tachyonUiPrefs && typeof g.__tachyonUiPrefs === 'object'
      ? g.__tachyonUiPrefs
      : {};
  const activePending: RouterUiPrefs = saveTimer ? pendingPatch : {};
  g.__tachyonUiPrefs = {
    ...current,
    ...incoming,
    ...activePending,
    studio_views: {
      ...(current.studio_views || {}),
      ...(incoming.studio_views || {}),
      ...(activePending.studio_views || {}),
    },
  };
}

export function setRouterUiPrefs(patch: RouterUiPrefs): void {
  if (!patch || typeof patch !== 'object') return;
  const g = globalThis as any;
  const hasRouterBackend =
    Boolean(g.__tachyonUiPrefs) ||
    typeof g.fs?.exec === 'function' ||
    typeof g.uci?.get === 'function';
  const hasFsExec = typeof g.fs?.exec === 'function';
  const current = getRouterUiPrefs();
  const changed = pickChangedPrefs(
    {
      ...current,
      ...pendingPatch,
      studio_views: {
        ...(current.studio_views || {}),
        ...(pendingPatch.studio_views || {}),
      },
    },
    patch,
  );
  if (Object.keys(changed).length === 0) {
    return;
  }

  if (hasRouterBackend) {
    const next: RouterUiPrefs = {
      ...current,
      ...changed,
    };
    if (changed.studio_views && typeof changed.studio_views === 'object') {
      next.studio_views = {
        ...(current.studio_views || {}),
        ...changed.studio_views,
      };
    }
    g.__tachyonUiPrefs = next;
  }

  // Without the router-side exec there is nowhere to flush a patch, so do not
  // accumulate pendingPatch or keep a timer alive just to drop it.
  if (!hasFsExec) {
    return;
  }

  pendingPatch = {
    ...pendingPatch,
    ...changed,
  };
  if (changed.studio_views && typeof changed.studio_views === 'object') {
    pendingPatch.studio_views = {
      ...(pendingPatch.studio_views || {}),
      ...changed.studio_views,
    };
  }

  if (saveTimer) {
    clearTimeout(saveTimer);
  }
  saveTimer = setTimeout(() => {
    saveTimer = null;
    const toSend = pendingPatch;
    pendingPatch = {};
    try {
      void Promise.resolve(
        g.fs.exec('/usr/bin/tachyon', ['set_ui_prefs', JSON.stringify(toSend)]),
      ).catch(() => null);
    } catch {
      // ignore exec errors
    }
  }, 150);
}
