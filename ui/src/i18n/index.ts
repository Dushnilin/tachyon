import { useEffect, useState } from 'preact/hooks';
import type { Lang } from '../api/types';

const LANG_STORAGE_KEY = 'tachyon_lang';

let activeLang: Lang = 'ru';
let dictionary: Record<string, string> = {};
let ruList: string[] = [];
let ruLoaded = false;
let loadPromise: Promise<void> | null = null;
let i18nRevision = 0;
let retryTimer: ReturnType<typeof setTimeout> | null = null;
let retryListenersBound = false;
let ruRetryStep = 0;
const RU_BG_RETRY_DELAYS_MS = [500, 1000, 2000, 3000, 5000];
const listeners = new Set<() => void>();

function normalizeLang(raw?: string | null): Lang {
  return String(raw ?? '')
    .trim()
    .toLowerCase()
    .startsWith('en')
    ? 'en'
    : 'ru';
}

function syncDocumentLang(lang: Lang): void {
  if (typeof document !== 'undefined' && document.documentElement) {
    document.documentElement.lang = lang;
  }
}

function notify(): void {
  i18nRevision += 1;
  for (const listener of listeners) {
    listener();
  }
}

function clearRuRetryTimer(): void {
  if (retryTimer !== null) {
    clearTimeout(retryTimer);
    retryTimer = null;
  }
}

function handleRecoveryTrigger(): void {
  if (activeLang === 'ru' && !ruLoaded) {
    void ensureRuDictionary();
  }
}

function bindRecoveryListeners(): void {
  if (retryListenersBound || typeof window === 'undefined') return;
  retryListenersBound = true;
  window.addEventListener('online', handleRecoveryTrigger);
  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', handleRecoveryTrigger);
  }
}

function unbindRecoveryListeners(): void {
  if (!retryListenersBound || typeof window === 'undefined') return;
  retryListenersBound = false;
  window.removeEventListener('online', handleRecoveryTrigger);
  if (typeof document !== 'undefined') {
    document.removeEventListener('visibilitychange', handleRecoveryTrigger);
  }
}

function scheduleRuRetry(): void {
  if (
    ruLoaded ||
    activeLang !== 'ru' ||
    retryTimer !== null ||
    ruRetryStep >= RU_BG_RETRY_DELAYS_MS.length
  ) {
    return;
  }
  bindRecoveryListeners();
  const delay = RU_BG_RETRY_DELAYS_MS[ruRetryStep];
  ruRetryStep += 1;
  retryTimer = setTimeout(() => {
    retryTimer = null;
    if (activeLang === 'ru' && !ruLoaded) {
      void ensureRuDictionary();
    }
  }, delay);
}

function formatPrintf(template: string, args: unknown[]): string {
  if (args.length === 0) return template;
  let idx = 0;
  return String(template).replace(
    /%(?:(\d+)\$)?([#0\- +]*)(\d+)?(?:\.(\d+))?([%sdifuxX])/g,
    (match, pos, _flags, _width, prec, spec) => {
      if (spec === '%') return '%';
      const argIdx = pos ? Number(pos) - 1 : idx++;
      const val = args[argIdx];
      if (val === undefined || val === null) {
        return spec === 'd' || spec === 'i' || spec === 'f' ? '0' : '';
      }
      if (spec === 's') return String(val);
      if (spec === 'd' || spec === 'i') return String(Math.trunc(Number(val)));
      if (spec === 'u') return String(Math.max(0, Math.trunc(Number(val))));
      if (spec === 'f') {
        const num = Number(val);
        return prec !== undefined ? num.toFixed(Number(prec)) : String(num);
      }
      if (spec === 'x') return Math.trunc(Number(val)).toString(16);
      if (spec === 'X') return Math.trunc(Number(val)).toString(16).toUpperCase();
      return match;
    },
  );
}

async function ensureRuDictionary(): Promise<void> {
  if (ruLoaded) return;
  if (typeof __TACHYON_RU_DICT_EMPTY__ !== 'undefined' && __TACHYON_RU_DICT_EMPTY__) {
    ruLoaded = true;
    return;
  }
  if (loadPromise) return loadPromise;
  if (typeof fetch !== 'function') return;

  const buildId =
    typeof __TACHYON_BUILD_ID__ !== 'undefined'
      ? String(__TACHYON_BUILD_ID__)
      : String(Date.now());

  loadPromise = (async () => {
    const url = `/i18n/ru.json?v=${encodeURIComponent(buildId)}`;
    for (let i = 0; i < 2; i += 1) {
      try {
        const res = await fetch(url, { cache: 'no-cache' });
        if (res.ok) {
          const parsed = (await res.json()) as unknown;
          if (Array.isArray(parsed)) {
            ruList = parsed.map((v) => String(v ?? ''));
            ruLoaded = true;
          } else if (parsed && typeof parsed === 'object') {
            dictionary = parsed as Record<string, string>;
            ruLoaded = true;
          }
          if (ruLoaded) {
            ruRetryStep = 0;
            clearRuRetryTimer();
            unbindRecoveryListeners();
            notify();
          }
          break;
        }
      } catch {
        // Retry once below.
      }
      if (i === 0) await new Promise((r) => setTimeout(r, 250));
    }
    loadPromise = null;
    if (!ruLoaded) {
      scheduleRuRetry();
    }
  })();

  return loadPromise;
}

export async function initI18n(lang?: Lang): Promise<void> {
  let chosen: Lang = 'ru';
  if (lang === 'ru' || lang === 'en') {
    chosen = lang;
  } else {
    try {
      const saved =
        typeof localStorage !== 'undefined'
          ? localStorage.getItem(LANG_STORAGE_KEY)
          : null;
      if (saved) {
        chosen = normalizeLang(saved);
      }
    } catch {
      chosen = 'ru';
    }
  }
  activeLang = chosen;
  syncDocumentLang(chosen);
  if (chosen === 'ru') {
    await ensureRuDictionary();
  }
  notify();
}

export async function setLang(lang: Lang): Promise<void> {
  const norm = normalizeLang(lang);
  activeLang = norm;
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(LANG_STORAGE_KEY, norm);
    }
  } catch {
    // Ignore storage quota errors.
  }
  syncDocumentLang(norm);
  if (norm === 'ru') {
    await ensureRuDictionary();
  }
  notify();
}

export function getLang(): Lang {
  return activeLang;
}

export function useLang(): Lang {
  const [state, setState] = useState<{ lang: Lang; rev: number }>(() => ({
    lang: activeLang,
    rev: i18nRevision,
  }));
  useEffect(() => {
    const onChange = () => setState({ lang: activeLang, rev: i18nRevision });
    onChange();
    listeners.add(onChange);
    return () => {
      listeners.delete(onChange);
    };
  }, []);
  return state.lang;
}

export function t(key: string, ...args: unknown[]): string {
  const template =
    activeLang === 'ru' &&
    Object.prototype.hasOwnProperty.call(dictionary, key)
      ? dictionary[key]
      : key;
  return args.length > 0 ? formatPrintf(template, args) : template;
}

export function tr(ru: string | number, en: string): string {
  if (activeLang !== 'ru') return en;
  if (typeof ru === 'number') {
    return ru >= 0 && ru < ruList.length ? ruList[ru] : en;
  }
  return ru;
}

export function resetI18nForTests(): void {
  clearRuRetryTimer();
  unbindRecoveryListeners();
  activeLang = 'ru';
  dictionary = {};
  ruList = [];
  ruLoaded = false;
  loadPromise = null;
  i18nRevision = 0;
  ruRetryStep = 0;
}
