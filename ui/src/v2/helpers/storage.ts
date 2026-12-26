// @ts-nocheck
/* eslint-disable */
// localStorage is synchronous: writing a value that is already stored still
// costs a disk-backed operation on the router's browser side and wakes every
// `storage` listener. Callers use this for prefs that can be re-applied on
// every render, where "set the same value again" is pure waste.
export function writeLocalStorageIfChanged(
  key: string,
  value: string,
): boolean {
  try {
    if (typeof localStorage === 'undefined') return false;
    if (localStorage.getItem(key) === value) return false;
    localStorage.setItem(key, value);
    return true;
  } catch {
    return false;
  }
}
