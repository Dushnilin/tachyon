/* eslint-disable @typescript-eslint/no-explicit-any */

const LANG_STORAGE_KEY = 'tachyon_lang';

let activeLang: 'ru' | 'en' = 'ru';
let dict: Record<string, string> = {};

function formatPrintf(template: string, args: any[]): string {
  if (!args.length) return template;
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

export function installStringFormat(): void {
  const proto = String.prototype as any;
  if (typeof proto.format !== 'function') {
    Object.defineProperty(proto, 'format', {
      configurable: true,
      writable: true,
      value: function (this: string, ...args: any[]) {
        return formatPrintf(String(this), args);
      },
    });
  }
}

export function translate(key: string, ...args: any[]): string {
  const raw =
    activeLang === 'ru' && Object.prototype.hasOwnProperty.call(dict, key)
      ? dict[key]
      : key;
  return args.length ? formatPrintf(raw, args) : raw;
}

export function getActiveLang(): 'ru' | 'en' {
  return activeLang;
}

export function setActiveLangStorage(lang: string): 'ru' | 'en' {
  const norm: 'ru' | 'en' = String(lang || '')
    .toLowerCase()
    .startsWith('en')
    ? 'en'
    : 'ru';
  activeLang = norm;
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(LANG_STORAGE_KEY, norm);
    }
  } catch {
    // ignore storage quota errors
  }
  syncDocumentLang(norm);
  return norm;
}

export function syncDocumentLang(lang: 'ru' | 'en'): void {
  if (typeof document !== 'undefined' && document.documentElement) {
    document.documentElement.lang = lang;
  }
  const g = globalThis as any;
  if (g.L && g.L.env) {
    g.L.env.lang = lang;
  }
}

export function setDictionary(map: Record<string, string>, lang: 'ru' | 'en' = 'ru'): void {
  dict = map || {};
  activeLang = lang;
  syncDocumentLang(lang);
}

export async function initI18n(serverLang?: string): Promise<'ru' | 'en'> {
  installStringFormat();
  let chosen: 'ru' | 'en' = 'ru';
  try {
    const saved =
      typeof localStorage !== 'undefined'
        ? localStorage.getItem(LANG_STORAGE_KEY)
        : null;
    if (saved) {
      chosen = saved.toLowerCase().startsWith('en') ? 'en' : 'ru';
    } else if (serverLang && serverLang !== 'auto') {
      chosen = serverLang.toLowerCase().startsWith('en') ? 'en' : 'ru';
    }
  } catch {
    chosen = 'ru';
  }

  activeLang = chosen;
  syncDocumentLang(chosen);

  if (chosen === 'ru' && typeof fetch === 'function') {
    const buildId =
      typeof __TACHYON_BUILD_ID__ !== 'undefined'
        ? String(__TACHYON_BUILD_ID__)
        : String(Date.now());
    try {
      const res = await fetch(`/i18n/ru.json?v=${encodeURIComponent(buildId)}`, {
        cache: 'no-cache',
        credentials: 'same-origin',
      });
      if (res.ok) {
        const parsed = await res.json();
        if (parsed && typeof parsed === 'object') {
          dict = parsed as Record<string, string>;
        }
      }
    } catch {
      // keep fallback dictionary
    }
  } else {
    dict = {};
  }

  return activeLang;
}
