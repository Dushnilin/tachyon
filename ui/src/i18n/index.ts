import { signal } from '@preact/signals';
import enDict from './en.json';
import ruDict from './ru.json';

export type Locale = 'ru' | 'en';
export type TranslationKey = keyof typeof enDict;

const DICTS: Record<Locale, Record<TranslationKey, string>> = {
  en: enDict,
  ru: ruDict,
};

const STORAGE_KEY = 'tachyon_ui_lang_v1';

function detectInitialLocale(): Locale {
  try {
    const saved =
      typeof localStorage !== 'undefined'
        ? localStorage.getItem(STORAGE_KEY)
        : null;
    if (saved === 'ru' || saved === 'en') return saved;
  } catch {
    // Ignore storage errors.
  }
  if (typeof navigator !== 'undefined') {
    return navigator.language.toLowerCase().startsWith('ru') ? 'ru' : 'en';
  }
  return 'ru';
}

export const locale = signal<Locale>(detectInitialLocale());

export function setLocale(next: Locale): void {
  locale.value = next;
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(STORAGE_KEY, next);
    }
  } catch {
    // Ignore storage errors.
  }
  if (typeof document !== 'undefined') {
    document.documentElement.lang = next;
  }
}

export function t(
  key: TranslationKey,
  params?: Record<string, string | number>,
): string {
  const dict = DICTS[locale.value] || DICTS.ru;
  let value = dict[key] ?? DICTS.en[key] ?? key;
  if (params) {
    for (const [k, v] of Object.entries(params)) {
      value = value.replaceAll(`{${k}}`, String(v));
    }
  }
  return value;
}
