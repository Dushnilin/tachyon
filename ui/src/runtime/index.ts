/* eslint-disable @typescript-eslint/no-explicit-any */
import { baseclass, view } from './class';
import { E, dom } from './dom';
import { form } from './form';
import { fs } from './fs';
import {
  getActiveLang,
  initI18n,
  installStringFormat,
  setActiveLangStorage,
  setDictionary,
  translate,
} from './i18n';
import { network } from './network';
import { rpc } from './rpc';
import { uci } from './uci';
import { ui } from './ui';
import { widgets } from './widgets';

export {
  baseclass,
  view,
  E,
  dom,
  form,
  fs,
  network,
  rpc,
  uci,
  ui,
  widgets,
  translate as _,
  initI18n,
  getActiveLang,
  setActiveLangStorage,
  setDictionary,
};

let fetchPatched = false;

function installApplyInterceptor(): void {
  if (fetchPatched || typeof window === 'undefined' || typeof window.fetch !== 'function') {
    return;
  }
  fetchPatched = true;
  const origFetch = window.fetch.bind(window);
  window.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
    const url =
      typeof input === 'string'
        ? input
        : input instanceof URL
          ? input.href
          : input?.url || '';
    if (url.includes('/cgi-bin/luci/admin/uci/apply_unchecked')) {
      return uci
        .apply()
        .then(
          () =>
            new Response(JSON.stringify({ ok: true, success: true }), {
              status: 200,
              headers: { 'Content-Type': 'application/json' },
            }),
        )
        .catch(
          (err: any) =>
            new Response(
              JSON.stringify({
                ok: false,
                success: false,
                error: err?.message || 'Failed to apply configuration',
              }),
              {
                status: 400,
                headers: { 'Content-Type': 'application/json' },
              },
            ),
        );
    }
    return origFetch(input, init);
  }) as typeof window.fetch;
}

export function installGlobals(): void {
  installStringFormat();
  installApplyInterceptor();

  const localSessionData = new Map<string, any>();

  const L: Record<string, any> = {
    env: {
      lang: getActiveLang(),
      hostname: typeof window !== 'undefined' ? window.location.hostname : 'tachyon',
    },
    dom,
    ui,
    uci,
    bind<T extends (...args: any[]) => any>(fn: T, self: any, ...args: any[]) {
      return fn.bind(self, ...args);
    },
    toArray<T>(x: T | T[] | null | undefined): T[] {
      if (Array.isArray(x)) return x;
      if (x === null || x === undefined || x === '') return [];
      return [x];
    },
    resource(rel: string): string {
      const clean = String(rel || '').replace(/^\/+/, '');
      if (clean.startsWith('view/tachyon/fonts/')) {
        return `/fonts/${clean.slice('view/tachyon/fonts/'.length)}`;
      }
      return `/${clean}`;
    },
    showModal: ui.showModal,
    hideModal: ui.hideModal,
    session: {
      getLocalData(key: string): any {
        return localSessionData.has(key) ? localSessionData.get(key) : null;
      },
      setLocalData(key: string, val: any): void {
        if (val === null || val === undefined) {
          localSessionData.delete(key);
        } else {
          localSessionData.set(key, val);
        }
      },
    },
  };

  const g = globalThis as any;
  g.E = E;
  g._ = translate;
  g.L = L;
  if (typeof window !== 'undefined') {
    (window as any).E = E;
    (window as any)._ = translate;
    (window as any).L = L;
  }
}
