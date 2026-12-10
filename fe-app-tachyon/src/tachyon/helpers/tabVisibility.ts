/* eslint-disable @typescript-eslint/no-explicit-any */

export type UciOptionGetter = (option: string) => any;

// The settings page writes the canonical option; the single-key name is kept
// for configs written by older builds. A set canonical option always wins, so
// a stale legacy value cannot hide a tab the user has enabled.
const TAB_OPTION_ALIASES: Record<
  string,
  { canonical: string; legacy: string }
> = {
  section: { canonical: 'show_tab_section', legacy: 'show_tab_sections' },
  server: { canonical: 'show_tab_servers', legacy: 'show_tab_server' },
  profile: { canonical: 'show_tab_profiles', legacy: 'show_tab_profile' },
  schedule: { canonical: 'show_tab_parental', legacy: 'show_tab_schedule' },
};

function isUnset(value: unknown): boolean {
  return value === undefined || value === null || value === '';
}

function isOff(value: unknown): boolean {
  return value === '0' || value === false || value === 0;
}

export function isTabVisibleInUci(
  tabId: string,
  get: UciOptionGetter,
): boolean {
  if (tabId === 'settings' || tabId === 'settings:navigation') return true;
  const alias = TAB_OPTION_ALIASES[tabId];
  if (alias) {
    const canonical = get(alias.canonical);
    if (!isUnset(canonical)) return !isOff(canonical);
    return !isOff(get(alias.legacy));
  }
  if (
    tabId === 'outbounds' ||
    tabId === 'conditions' ||
    tabId === 'balancers'
  ) {
    if (isOff(get('show_tab_section'))) return false;
  }
  return !isOff(get(`show_tab_${tabId}`));
}
