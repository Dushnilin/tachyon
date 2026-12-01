/* eslint-disable @typescript-eslint/no-explicit-any */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { writeLocalStorageIfChanged } from '../storage';

describe('writeLocalStorageIfChanged', () => {
  const storage = new Map<string, string>();
  const setItem = vi.fn((key: string, value: string) => {
    storage.set(key, String(value));
  });

  beforeEach(() => {
    storage.clear();
    setItem.mockClear();
    (globalThis as any).localStorage = {
      getItem: (key: string) => storage.get(key) ?? null,
      setItem,
    };
  });

  afterEach(() => {
    delete (globalThis as any).localStorage;
  });

  it('writes a value that is not stored yet', () => {
    expect(writeLocalStorageIfChanged('key', 'one')).toBe(true);
    expect(storage.get('key')).toBe('one');
    expect(setItem).toHaveBeenCalledTimes(1);
  });

  it('skips the write when the stored value already matches', () => {
    writeLocalStorageIfChanged('key', 'one');

    expect(writeLocalStorageIfChanged('key', 'one')).toBe(false);
    expect(setItem).toHaveBeenCalledTimes(1);
  });

  it('writes again when the value actually changes', () => {
    writeLocalStorageIfChanged('key', 'one');

    expect(writeLocalStorageIfChanged('key', 'two')).toBe(true);
    expect(storage.get('key')).toBe('two');
    expect(setItem).toHaveBeenCalledTimes(2);
  });

  it('stays silent when localStorage is unavailable or throws', () => {
    delete (globalThis as any).localStorage;
    expect(writeLocalStorageIfChanged('key', 'one')).toBe(false);

    (globalThis as any).localStorage = {
      getItem: () => {
        throw new Error('denied');
      },
      setItem,
    };
    expect(writeLocalStorageIfChanged('key', 'one')).toBe(false);
  });
});
