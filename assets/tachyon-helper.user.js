// ==UserScript==
// @name         Tachyon Router Helper
// @namespace    tachyon-router
// @version      __TACHYON_VERSION__
// @description  Быстрая маршрутизация доменов и диагностика сбоев напрямую через роутер Tachyon
// @match        *://*/*
// @exclude      *://127.0.0.1/*
// @exclude      *://localhost/*
// @grant        GM_xmlhttpRequest
// @grant        GM_getValue
// @grant        GM_setValue
// @grant        GM_registerMenuCommand
__TACHYON_CONNECT_LINE__
// @connect      *
// @run-at       document-idle
// @noframes
// @updateURL    __TACHYON_UPDATE_URL__
// @downloadURL  __TACHYON_UPDATE_URL__
// ==/UserScript==

(function () {
  'use strict';

  const DEFAULT_ROUTER_URL = __TACHYON_DEFAULT_URL_JSON__;
  const DEFAULT_API_TOKEN = __TACHYON_DEFAULT_TOKEN_JSON__;

  const KEY_URL = 'tachyon_url';
  const KEY_TOKEN = 'tachyon_token';
  const KEY_SECTION = 'tachyon_default_section';
  const KEY_FAB = 'tachyon_show_fab';
  const KEY_RELOAD = 'tachyon_auto_reload';
  const KEY_PANEL_HOTKEY = 'tachyon_panel_hotkey';
  const KEY_FAB_HOTKEY = 'tachyon_fab_hotkey';

  const DEFAULT_PANEL_HOTKEY = 'Ctrl+Alt+KeyT';
  const DEFAULT_FAB_HOTKEY = 'Ctrl+Alt+KeyH';
  const MODIFIER_CODES = new Set([
    'ControlLeft', 'ControlRight',
    'AltLeft', 'AltRight',
    'ShiftLeft', 'ShiftRight',
    'MetaLeft', 'MetaRight',
  ]);

  if (DEFAULT_ROUTER_URL && !String(GM_getValue(KEY_URL, '') || '').trim()) {
    GM_setValue(KEY_URL, DEFAULT_ROUTER_URL);
  }
  if (DEFAULT_API_TOKEN) {
    GM_setValue(KEY_TOKEN, DEFAULT_API_TOKEN);
  }

  const MULTI_PART_SUFFIXES = new Set([
    'co.uk', 'org.uk', 'ac.uk', 'gov.uk',
    'com.ru', 'org.ru', 'net.ru', 'msk.ru', 'spb.ru',
    'com.ua', 'org.ua', 'net.ua',
    'com.au', 'net.au', 'org.au',
    'co.jp', 'ne.jp', 'or.jp',
    'com.br', 'net.br', 'org.br',
    'com.tr', 'com.cn', 'net.cn', 'org.cn',
    'co.in', 'com.hk', 'co.kr', 'co.nz', 'co.il', 'co.za',
    'github.io', 'gitlab.io', 'pages.dev', 'workers.dev',
    'vercel.app', 'netlify.app', 'herokuapp.com', 'appspot.com',
    'googleapis.com', 'amazonaws.com', 'cloudfront.net',
    'azurewebsites.net', 'fastly.net', 'akamaiedge.net',
    'blogspot.com', 'wordpress.com', 'myshopify.com',
    'duckdns.org', 'ddns.net', 'no-ip.org',
  ]);

  function normalizeHotkeySpec(raw, fallback) {
    const s = String(raw || '').trim();
    if (!s) return fallback;
    const parts = s.split('+').map((p) => p.trim()).filter(Boolean);
    if (parts.length < 2) return fallback;
    const mods = [];
    let code = '';
    for (const p of parts) {
      const lp = p.toLowerCase();
      if (lp === 'ctrl' || lp === 'control') { if (!mods.includes('Ctrl')) mods.push('Ctrl'); }
      else if (lp === 'alt') { if (!mods.includes('Alt')) mods.push('Alt'); }
      else if (lp === 'shift') { if (!mods.includes('Shift')) mods.push('Shift'); }
      else if (lp === 'meta' || lp === 'cmd' || lp === 'win') { if (!mods.includes('Meta')) mods.push('Meta'); }
      else code = p;
    }
    if (!code || mods.length === 0) return fallback;
    if (!mods.includes('Ctrl') && !mods.includes('Alt') && !mods.includes('Meta')) return fallback;
    return mods.concat(code).join('+');
  }

  function eventToHotkeySpec(ev) {
    const code = String(ev.code || '').trim();
    if (!code || MODIFIER_CODES.has(code)) return '';
    if (!ev.ctrlKey && !ev.altKey && !ev.metaKey) return '';
    const mods = [];
    if (ev.ctrlKey) mods.push('Ctrl');
    if (ev.altKey) mods.push('Alt');
    if (ev.shiftKey) mods.push('Shift');
    if (ev.metaKey) mods.push('Meta');
    return mods.concat(code).join('+');
  }

  function formatHotkeyLabel(spec) {
    const norm = normalizeHotkeySpec(spec, '');
    if (!norm) return '';
    return norm
      .split('+')
      .map((part) => {
        if (/^Key[A-Z]$/.test(part)) return part.slice(3);
        if (/^Digit\d$/.test(part)) return part.slice(5);
        return part;
      })
      .join('+');
  }

  function matchesHotkey(ev, spec) {
    const norm = normalizeHotkeySpec(spec, '');
    if (!norm) return false;
    const parts = norm.split('+');
    const code = parts[parts.length - 1];
    const mods = new Set(parts.slice(0, -1));
    if (Boolean(ev.ctrlKey) !== mods.has('Ctrl')) return false;
    if (Boolean(ev.altKey) !== mods.has('Alt')) return false;
    if (Boolean(ev.shiftKey) !== mods.has('Shift')) return false;
    if (Boolean(ev.metaKey) !== mods.has('Meta')) return false;
    if (ev.code === code) return true;
    if (/^Key[A-Z]$/.test(code) && String(ev.key || '').toLowerCase() === code.slice(3).toLowerCase()) {
      return true;
    }
    return false;
  }

  function getConfig() {
    const rawUrl = String(GM_getValue(KEY_URL, DEFAULT_ROUTER_URL) || '').trim();
    return {
      url: rawUrl.replace(/\/+$/, ''),
      token: String(GM_getValue(KEY_TOKEN, '') || '').trim(),
      section: String(GM_getValue(KEY_SECTION, '') || '').trim(),
      showFab: GM_getValue(KEY_FAB, true) !== false,
      autoReload: GM_getValue(KEY_RELOAD, false) === true,
      panelHotkey: normalizeHotkeySpec(GM_getValue(KEY_PANEL_HOTKEY, DEFAULT_PANEL_HOTKEY), DEFAULT_PANEL_HOTKEY),
      fabHotkey: normalizeHotkeySpec(GM_getValue(KEY_FAB_HOTKEY, DEFAULT_FAB_HOTKEY), DEFAULT_FAB_HOTKEY),
    };
  }

  function isOwnRouterOrigin() {
    const cfg = getConfig();
    if (!cfg.url) return false;
    try {
      return new URL(cfg.url).host.toLowerCase() === location.host.toLowerCase();
    } catch {
      return false;
    }
  }

  function normalizeHostInput(raw) {
    let s = String(raw || '').trim();
    if (!s) return '';
    s = s.replace(/^https?:\/\//i, '');
    s = s.split(/[/?#]/)[0] || '';
    if (s.startsWith('[')) return '';
    s = (s.split(':')[0] || '').trim().toLowerCase();
    s = s.replace(/^\*\./, '').replace(/^\.+|\.+$/g, '');
    if (!s || !s.includes('.') || /^\d+(?:\.\d+){3}$/.test(s)) return '';
    if (!/^[a-z0-9.-]+$/.test(s)) return '';
    return s;
  }

  function toRootDomain(host) {
    const parts = host.split('.').filter(Boolean);
    if (parts.length <= 2) return host;
    const last2 = parts.slice(-2).join('.');
    if (MULTI_PART_SUFFIXES.has(last2) && parts.length >= 3) {
      return parts.slice(-3).join('.');
    }
    return last2;
  }

  function isFullscreen() {
    return Boolean(
      document.fullscreenElement ||
        document.webkitFullscreenElement ||
        document.mozFullScreenElement ||
        document.msFullscreenElement,
    );
  }

  function gmRequest(method, path, bodyObj) {
    const cfg = getConfig();
    if (!cfg.url) {
      return Promise.reject(new Error('Не указан адрес роутера в настройках'));
    }
    return new Promise((resolve, reject) => {
      const headers = {};
      if (bodyObj !== undefined) headers['Content-Type'] = 'application/json';
      if (cfg.token) headers.Authorization = 'Bearer ' + cfg.token;
      GM_xmlhttpRequest({
        method,
        url: cfg.url + path,
        headers,
        data: bodyObj === undefined ? undefined : JSON.stringify(bodyObj),
        anonymous: true,
        timeout: 10000,
        onload: (res) => {
          let parsed = null;
          try {
            parsed = res.responseText ? JSON.parse(res.responseText) : {};
          } catch {
            parsed = { raw: res.responseText };
          }
          if (res.status === 401 || res.status === 403) {
            reject(new Error('Ошибка доступа (' + res.status + '): проверьте API-токен'));
            return;
          }
          if (res.status >= 400) {
            const msg = (parsed && (parsed.error || parsed.message)) || ('HTTP ' + res.status);
            reject(new Error(String(msg)));
            return;
          }
          resolve(parsed);
        },
        ontimeout: () => reject(new Error('Таймаут соединения с роутером')),
        onerror: (err) => {
          const detail = err && (err.error || err.statusText) ? ' (' + String(err.error || err.statusText) + ')' : '';
          reject(new Error('Роутер недоступен: ' + cfg.url + detail + '. Проверьте доступ к роутеру и разрешение @connect в Tampermonkey'));
        },
      });
    });
  }

  function collectPageResources(currentHost) {
    const set = new Set();
    try {
      const entries = performance.getEntriesByType('resource') || [];
      for (const e of entries) {
        if (!e || !e.name) continue;
        try {
          const h = normalizeHostInput(new URL(e.name).hostname);
          if (h && h !== currentHost) set.add(h);
        } catch {
          // ignore invalid URLs
        }
        if (set.size >= 12) break;
      }
    } catch {
      // ignore Performance API restrictions
    }
    return Array.from(set);
  }

  function makeEl(tag, attrs, children) {
    const el = document.createElement(tag);
    if (attrs) {
      for (const [k, v] of Object.entries(attrs)) {
        if (v === undefined || v === null || v === false) continue;
        if (k === 'class') el.className = String(v);
        else if (k === 'style') el.style.cssText = String(v);
        else if (k === 'text') el.textContent = String(v);
        else if (k === 'checked') el.checked = Boolean(v);
        else if (k === 'disabled') el.disabled = Boolean(v);
        else if (k.startsWith('on') && typeof v === 'function') {
          el.addEventListener(k.slice(2).toLowerCase(), v);
        } else {
          el.setAttribute(k, String(v));
        }
      }
    }
    if (Array.isArray(children)) {
      for (const c of children) {
        if (c === null || c === undefined || c === false) continue;
        el.appendChild(typeof c === 'string' ? document.createTextNode(c) : c);
      }
    }
    return el;
  }

  function makeIcon(pathD, size) {
    const ns = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(ns, 'svg');
    svg.setAttribute('width', String(size || 14));
    svg.setAttribute('height', String(size || 14));
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('fill', 'none');
    svg.setAttribute('stroke', 'currentColor');
    svg.setAttribute('stroke-width', '2');
    svg.setAttribute('stroke-linecap', 'round');
    svg.setAttribute('stroke-linejoin', 'round');
    const path = document.createElementNS(ns, 'path');
    path.setAttribute('d', pathD);
    svg.appendChild(path);
    return svg;
  }

  const CSS = `
    :host { all: initial; display: block; }
    *, *::before, *::after { box-sizing: border-box; }
    .ty-root {
      font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Segoe UI', 'Inter', system-ui, sans-serif;
      font-size: 13px;
      line-height: 1.4;
      color: #f5f5f7;
    }
    .ty-fab {
      position: fixed;
      right: 16px;
      bottom: 16px;
      z-index: 2147483646;
      width: 34px;
      height: 34px;
      border-radius: 999px;
      border: 1px solid rgba(255,255,255,0.14);
      background: rgba(20,20,22,0.88);
      backdrop-filter: blur(12px);
      color: #409cff;
      display: flex;
      align-items: center;
      justify-content: center;
      cursor: pointer;
      box-shadow: 0 8px 24px rgba(0,0,0,0.45);
      transition: transform 150ms cubic-bezier(0.22,1,0.36,1), border-color 150ms;
    }
    .ty-fab:hover { transform: scale(1.06); border-color: rgba(10,132,255,0.55); color: #64d2ff; }
    .ty-panel {
      position: fixed;
      right: 16px;
      bottom: 58px;
      z-index: 2147483647;
      width: 420px;
      max-width: calc(100vw - 24px);
      max-height: calc(100vh - 80px);
      background: #141416;
      border: 1px solid rgba(255,255,255,0.12);
      border-radius: 12px;
      box-shadow: 0 24px 48px rgba(0,0,0,0.62), inset 0 1px 0 rgba(255,255,255,0.04);
      display: flex;
      flex-direction: column;
      overflow: hidden;
    }
    .ty-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      padding: 12px 14px;
      border-bottom: 1px solid rgba(255,255,255,0.08);
      background: #141416;
    }
    .ty-brand { display: flex; align-items: center; gap: 8px; font-weight: 600; font-size: 13.5px; color: #f5f5f7; }
    .ty-brand-dot { color: #0a84ff; display: flex; }
    .ty-close {
      border: 0; background: transparent; color: #a1a1a6; cursor: pointer;
      width: 26px; height: 26px; border-radius: 6px; display: flex; align-items: center; justify-content: center;
    }
    .ty-close:hover { background: #1c1c1f; color: #f5f5f7; }
    .ty-tabs {
      display: grid; grid-template-columns: repeat(3, 1fr); gap: 4px;
      padding: 8px 12px; background: #0b0b0c; border-bottom: 1px solid rgba(255,255,255,0.08);
    }
    .ty-tab {
      border: 1px solid transparent; background: transparent; color: #a1a1a6;
      padding: 6px 8px; border-radius: 8px; cursor: pointer; font-size: 12px; font-weight: 500;
      transition: background 140ms, color 140ms, border-color 140ms;
    }
    .ty-tab:hover { color: #f5f5f7; background: #1c1c1f; }
    .ty-tab.is-active { background: #1c1c1f; color: #f5f5f7; border-color: rgba(255,255,255,0.12); }
    .ty-body { padding: 12px 14px; overflow-y: auto; display: flex; flex-direction: column; gap: 10px; }
    .ty-card {
      background: #0b0b0c; border: 1px solid rgba(255,255,255,0.08);
      border-radius: 8px; padding: 10px; display: flex; flex-direction: column; gap: 8px;
    }
    .ty-row { display: flex; align-items: center; gap: 8px; }
    .ty-row-between { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
    .ty-mono { font-family: 'SF Mono', ui-monospace, 'Cascadia Code', 'JetBrains Mono', Consolas, monospace; font-variant-numeric: tabular-nums; }
    .ty-host { font-size: 13px; font-weight: 600; color: #f5f5f7; word-break: break-all; }
    .ty-muted { color: #a1a1a6; font-size: 11.5px; }
    .ty-badge {
      display: inline-flex; align-items: center; gap: 4px; padding: 2px 8px;
      border-radius: 6px; font-size: 11px; font-weight: 600; white-space: nowrap;
      border: 1px solid rgba(255,255,255,0.12); background: #1c1c1f; color: #a1a1a6;
    }
    .ty-badge.is-ok { background: rgba(48,209,88,0.13); border-color: rgba(48,209,88,0.34); color: #30d158; }
    .ty-badge.is-accent { background: rgba(10,132,255,0.16); border-color: rgba(10,132,255,0.36); color: #409cff; }
    .ty-badge.is-warn { background: rgba(255,159,10,0.13); border-color: rgba(255,159,10,0.35); color: #ff9f0a; }
    .ty-badge.is-bad { background: rgba(255,69,58,0.13); border-color: rgba(255,69,58,0.36); color: #ff453a; }
    .ty-seg { display: grid; grid-template-columns: 1fr 1fr; gap: 4px; background: #141416; padding: 3px; border-radius: 8px; border: 1px solid rgba(255,255,255,0.08); }
    .ty-seg button {
      border: 0; background: transparent; color: #a1a1a6; padding: 5px 8px; border-radius: 6px;
      cursor: pointer; font-size: 12px; font-weight: 500;
    }
    .ty-seg button.is-active { background: #26262b; color: #f5f5f7; }
    .ty-input, .ty-select {
      width: 100%; background: #0b0b0c; color: #f5f5f7;
      border: 1px solid rgba(255,255,255,0.12); border-radius: 8px;
      padding: 7px 10px; font-size: 12.5px; outline: none;
    }
    .ty-input:focus, .ty-select:focus { border-color: #0a84ff; }
    .ty-label { font-size: 11.5px; color: #a1a1a6; font-weight: 500; }
    .ty-actions { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; }
    .ty-btn {
      border: 1px solid rgba(255,255,255,0.12); background: #1c1c1f; color: #f5f5f7;
      border-radius: 8px; padding: 7px 10px; font-size: 12px; font-weight: 500;
      cursor: pointer; transition: background 140ms, border-color 140ms;
    }
    .ty-btn:hover:not(:disabled) { background: #26262b; border-color: rgba(255,255,255,0.2); }
    .ty-btn:disabled { opacity: 0.5; cursor: not-allowed; }
    .ty-btn-primary { background: #0a84ff; border-color: #0a84ff; color: #ffffff; grid-column: span 2; }
    .ty-btn-primary:hover:not(:disabled) { background: #409cff; border-color: #409cff; }
    .ty-btn-warn { background: rgba(255,159,10,0.13); border-color: rgba(255,159,10,0.35); color: #ff9f0a; grid-column: span 2; }
    .ty-btn-sm { padding: 4px 8px; font-size: 11.5px; border-radius: 6px; white-space: nowrap; }
    .ty-list { display: flex; flex-direction: column; gap: 4px; max-height: 155px; overflow-y: auto; }
    .ty-item {
      display: flex; align-items: center; justify-content: space-between; gap: 8px;
      padding: 5px 8px; border-radius: 6px; background: #141416; border: 1px solid rgba(255,255,255,0.06);
    }
    .ty-check { display: flex; align-items: center; gap: 7px; font-size: 12px; color: #f5f5f7; cursor: pointer; min-width: 0; }
    .ty-check input { accent-color: #0a84ff; cursor: pointer; }
    .ty-check span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .ty-status {
      padding: 7px 10px; border-radius: 8px; font-size: 12px;
      border: 1px solid rgba(255,255,255,0.08); background: #1c1c1f; color: #f5f5f7;
    }
    .ty-status.is-ok { background: rgba(48,209,88,0.13); border-color: rgba(48,209,88,0.34); color: #30d158; }
    .ty-status.is-bad { background: rgba(255,69,58,0.13); border-color: rgba(255,69,58,0.36); color: #ff453a; }
    .ty-link { color: #409cff; text-decoration: none; font-size: 12px; }
    .ty-link:hover { text-decoration: underline; }
    .ty-foot {
      display: flex; align-items: center; justify-content: space-between;
      padding: 8px 14px; border-top: 1px solid rgba(255,255,255,0.08); background: #0b0b0c;
      font-size: 11px; color: #7f7f84;
    }
  `;

  let hostEl = null;
  let shadow = null;
  let panelEl = null;
  let fabEl = null;

  const state = {
    open: false,
    tab: 'site',
    busy: false,
    scope: 'exact',
    selectedSection: getConfig().section,
    sections: [],
    failures: [],
    blocked: [],
    routeInfo: null,
    resources: [],
    selectedResources: new Set(),
    manualHost: '',
    notice: null,
    recordingHotkey: null,
    routerName: '',
    coreRunning: null,
    urlDraft: null,
    tokenDraft: null,
  };

  function currentHost() {
    return normalizeHostInput(location.hostname);
  }

  function activeDomain() {
    const h = currentHost();
    if (!h) return '';
    return state.scope === 'root' ? toRootDomain(h) : h;
  }

  function setNotice(text, kind) {
    state.notice = text ? { text, kind: kind || 'info' } : null;
    render();
  }

  function routeBadgeMeta(info) {
    if (!info) return { label: 'Проверка…', cls: '' };
    const out = String(info.outbound || info.target_outbound || '').toLowerCase();
    const act = String(info.action || '').toLowerCase();
    const sec = String(info.section_label || info.section_id || info.matched_section || '');
    if (act === 'block' || act === 'reject' || out === 'block' || out === 'reject') {
      return { label: 'Блокировка', cls: 'is-bad' };
    }
    if (out.includes('desync') || act === 'desync') {
      return { label: sec ? 'Desync · ' + sec : 'Desync', cls: 'is-accent' };
    }
    if (out === 'direct' || out === 'bypass' || act === 'direct' || act === 'bypass') {
      return { label: 'Напрямую (Direct)', cls: 'is-ok' };
    }
    if (sec || out) {
      return { label: sec || out, cls: 'is-accent' };
    }
    return { label: 'По умолчанию', cls: '' };
  }

  function sectionTagLabel(sec) {
    const act = String(sec.action || sec.connection_type || '').toLowerCase();
    if (act === 'desync') return 'Desync';
    if (act === 'direct' || act === 'bypass') return 'Direct';
    if (act === 'block' || act === 'reject') return 'Block';
    return 'Proxy';
  }

  async function refreshContext() {
    let ok = false;
    try {
      const ctx = await gmRequest('GET', '/api/extensions/context');
      state.sections = Array.isArray(ctx.sections) ? ctx.sections : [];
      state.failures = Array.isArray(ctx.recent_failures) ? ctx.recent_failures : [];
      state.blocked = Array.isArray(ctx.recent_blocked) ? ctx.recent_blocked : [];
      state.routerName = String(ctx.router_name || '');
      state.coreRunning = typeof ctx.core_running === 'boolean' ? ctx.core_running : null;
      if (!state.selectedSection || !state.sections.some((s) => s.id === state.selectedSection)) {
        const saved = getConfig().section;
        const preferred =
          state.sections.find((s) => s.id === saved) ||
          state.sections.find((s) => s.action !== 'block' && s.action !== 'direct' && s.action !== 'bypass') ||
          state.sections[0];
        if (preferred) state.selectedSection = preferred.id;
      }
      ok = true;
    } catch (err) {
      setNotice(err.message, 'bad');
    }
    render();
    return ok;
  }

  async function explainDomain(domain) {
    if (!domain) return;
    try {
      const res = await gmRequest('POST', '/api/diagnostics/route-explain', { domain });
      state.routeInfo = res;
    } catch {
      state.routeInfo = null;
    }
    render();
  }

  async function applyBatch(action, domains, sectionId) {
    if (!domains.length) {
      setNotice('Не выбран ни один домен', 'bad');
      return;
    }
    state.busy = true;
    setNotice('Применение…', 'info');
    try {
      const res = await gmRequest('POST', '/api/core/route-domains-batch', {
        action,
        section_id: sectionId || state.selectedSection,
        domains,
      });
      const changed = Number(res.changed || 0);
      if (action === 'add' && (sectionId || state.selectedSection)) {
        GM_setValue(KEY_SECTION, sectionId || state.selectedSection);
      }
      setNotice(
        changed > 0
          ? 'Готово: обновлено правил — ' + changed
          : 'Правило уже присутствует',
        'ok',
      );
      if (getConfig().autoReload && changed > 0 && state.tab === 'site') {
        setTimeout(() => location.reload(), 900);
      } else {
        void explainDomain(activeDomain());
        void refreshContext();
      }
    } catch (err) {
      setNotice(err.message, 'bad');
    } finally {
      state.busy = false;
      render();
    }
  }

  function renderSiteTab() {
    const h = currentHost();
    const target = activeDomain();
    const badge = routeBadgeMeta(state.routeInfo);
    const isBlocked = badge.cls === 'is-bad';
    const picked = [];
    if (target) picked.push(target);
    for (const r of state.selectedResources) {
      if (r !== target) picked.push(r);
    }

    const secSelect = makeEl(
      'select',
      {
        class: 'ty-select',
        onChange: (ev) => {
          state.selectedSection = ev.currentTarget.value;
          GM_setValue(KEY_SECTION, state.selectedSection);
        },
      },
      state.sections.map((s) =>
        makeEl('option', {
          value: s.id,
          text: (s.label || s.id) + ' [' + sectionTagLabel(s) + ']',
          selected: s.id === state.selectedSection ? 'selected' : null,
        }),
      ),
    );
    secSelect.value = state.selectedSection;

    const out = makeEl('div', { class: 'ty-body' }, [
      makeEl('div', { class: 'ty-card' }, [
        makeEl('div', { class: 'ty-row-between' }, [
          makeEl('span', { class: 'ty-host ty-mono', text: h || 'Недоступный хост' }),
          makeEl('span', { class: 'ty-badge ' + badge.cls, text: badge.label }),
        ]),
        state.routeInfo && state.routeInfo.outbound
          ? makeEl('div', { class: 'ty-muted ty-mono', text: 'Выход: ' + String(state.routeInfo.outbound) })
          : null,
        makeEl('div', { class: 'ty-seg' }, [
          makeEl('button', {
            type: 'button',
            class: state.scope === 'exact' ? 'is-active' : '',
            text: 'Точный домен',
            onClick: () => { state.scope = 'exact'; render(); },
          }),
          makeEl('button', {
            type: 'button',
            class: state.scope === 'root' ? 'is-active' : '',
            text: 'Корневой (' + (h ? toRootDomain(h) : '—') + ')',
            onClick: () => { state.scope = 'root'; render(); },
          }),
        ]),
      ]),

      state.resources.length > 0
        ? makeEl('div', { class: 'ty-card' }, [
            makeEl('div', { class: 'ty-label', text: 'Ресурсы страницы (' + state.resources.length + ')' }),
            makeEl(
              'div',
              { class: 'ty-list' },
              state.resources.map((resHost) =>
                makeEl('label', { class: 'ty-check' }, [
                  makeEl('input', {
                    type: 'checkbox',
                    checked: state.selectedResources.has(resHost),
                    onChange: (ev) => {
                      if (ev.currentTarget.checked) state.selectedResources.add(resHost);
                      else state.selectedResources.delete(resHost);
                      render();
                    },
                  }),
                  makeEl('span', { class: 'ty-mono', text: resHost }),
                ]),
              ),
            ),
          ])
        : null,

      makeEl('div', { class: 'ty-card' }, [
        makeEl('div', { class: 'ty-label', text: 'Целевая секция' }),
        state.sections.length > 0
          ? secSelect
          : makeEl('div', { class: 'ty-muted', text: 'Секции не загружены. Проверьте настройки подключения.' }),
        makeEl('div', { class: 'ty-actions' }, [
          makeEl('button', {
            type: 'button',
            class: 'ty-btn ty-btn-primary',
            disabled: state.busy || !picked.length || !state.selectedSection,
            text: picked.length > 1 ? 'Добавить в секцию (' + picked.length + ')' : 'Добавить в секцию',
            onClick: () => void applyBatch('add', picked, state.selectedSection),
          }),
          isBlocked
            ? makeEl('button', {
                type: 'button',
                class: 'ty-btn ty-btn-warn',
                disabled: state.busy || !picked.length,
                text: 'Разрешить в DNS-фильтре',
                onClick: () => void applyBatch('block_exclude', picked, ''),
              })
            : null,
          makeEl('button', {
            type: 'button',
            class: 'ty-btn',
            disabled: state.busy || !picked.length || !state.selectedSection,
            text: 'Исключить',
            onClick: () => void applyBatch('exclude', picked, state.selectedSection),
          }),
          makeEl('button', {
            type: 'button',
            class: 'ty-btn',
            disabled: state.busy || !picked.length,
            text: 'Убрать правило',
            onClick: () => void applyBatch('remove', picked, state.selectedSection),
          }),
        ]),
        makeEl('label', { class: 'ty-check' }, [
          makeEl('input', {
            type: 'checkbox',
            checked: getConfig().autoReload,
            onChange: (ev) => GM_setValue(KEY_RELOAD, ev.currentTarget.checked),
          }),
          makeEl('span', { text: 'Обновить вкладку после применения' }),
        ]),
      ]),
    ]);
    return out;
  }

  function renderFailuresTab() {
    const manualInput = makeEl('input', {
      type: 'text',
      class: 'ty-input ty-mono',
      placeholder: 'example.com или https://...',
      value: state.manualHost,
      onInput: (ev) => { state.manualHost = ev.currentTarget.value; },
    });

    const secSelect = makeEl(
      'select',
      {
        class: 'ty-select',
        onChange: (ev) => {
          state.selectedSection = ev.currentTarget.value;
          GM_setValue(KEY_SECTION, state.selectedSection);
        },
      },
      state.sections.map((s) =>
        makeEl('option', {
          value: s.id,
          text: (s.label || s.id) + ' [' + sectionTagLabel(s) + ']',
          selected: s.id === state.selectedSection ? 'selected' : null,
        }),
      ),
    );
    secSelect.value = state.selectedSection;

    return makeEl('div', { class: 'ty-body' }, [
      makeEl('div', { class: 'ty-card' }, [
        makeEl('div', { class: 'ty-label', text: 'Ручной ввод домена / URL' }),
        manualInput,
        state.sections.length > 0 ? secSelect : null,
        makeEl('div', { class: 'ty-row' }, [
          makeEl('button', {
            type: 'button',
            class: 'ty-btn ty-btn-sm',
            text: 'Проверить',
            onClick: () => {
              const d = normalizeHostInput(state.manualHost);
              if (!d) return setNotice('Некорректный домен', 'bad');
              gmRequest('POST', '/api/diagnostics/route-explain', { domain: d })
                .then((res) => setNotice(d + ' -> ' + (res.outbound || res.action || 'OK'), 'ok'))
                .catch((e) => setNotice(e.message, 'bad'));
            },
          }),
          makeEl('button', {
            type: 'button',
            class: 'ty-btn ty-btn-sm ty-btn-primary',
            style: 'grid-column: auto;',
            disabled: state.busy || !state.selectedSection,
            text: '+ В секцию',
            onClick: () => {
              const d = normalizeHostInput(state.manualHost);
              if (!d) return setNotice('Некорректный домен', 'bad');
              void applyBatch('add', [d], state.selectedSection);
            },
          }),
        ]),
      ]),

      makeEl('div', { class: 'ty-card' }, [
        makeEl('div', { class: 'ty-row-between' }, [
          makeEl('span', { class: 'ty-label', text: 'Недавние сбои (' + state.failures.length + ')' }),
          makeEl('button', {
            type: 'button',
            class: 'ty-btn ty-btn-sm',
            text: 'Обновить',
            onClick: () => void refreshContext(),
          }),
        ]),
        state.failures.length === 0
          ? makeEl('div', { class: 'ty-muted', text: 'Свежих сбойных доменов не зафиксировано' })
          : makeEl(
              'div',
              { class: 'ty-list' },
              state.failures.map((f) =>
                makeEl('div', { class: 'ty-item' }, [
                  makeEl('div', { style: 'min-width:0;' }, [
                    makeEl('div', { class: 'ty-mono', style: 'font-size:12px;overflow:hidden;text-overflow:ellipsis;', text: f.domain }),
                    makeEl('div', { class: 'ty-muted', text: [f.error_class, f.outbound].filter(Boolean).join(' · ') || 'сбой' }),
                  ]),
                  makeEl('button', {
                    type: 'button',
                    class: 'ty-btn ty-btn-sm',
                    disabled: state.busy || !state.selectedSection,
                    text: '+ Добавить',
                    onClick: () => void applyBatch('add', [f.domain], state.selectedSection),
                  }),
                ]),
              ),
            ),
      ]),

      state.blocked.length > 0
        ? makeEl('div', { class: 'ty-card' }, [
            makeEl('div', { class: 'ty-label', text: 'Недавно заблокированные DNS (' + state.blocked.length + ')' }),
            makeEl(
              'div',
              { class: 'ty-list' },
              state.blocked.map((dom) =>
                makeEl('div', { class: 'ty-item' }, [
                  makeEl('span', { class: 'ty-mono', style: 'font-size:12px;overflow:hidden;text-overflow:ellipsis;', text: dom }),
                  makeEl('button', {
                    type: 'button',
                    class: 'ty-btn ty-btn-sm',
                    disabled: state.busy,
                    text: 'Разрешить',
                    onClick: () => void applyBatch('block_exclude', [dom], ''),
                  }),
                ]),
              ),
            ),
          ])
        : null,
    ]);
  }

  function toggleFabVisibility() {
    ensureMounted();
    const nextShow = !getConfig().showFab;
    GM_setValue(KEY_FAB, nextShow);
    const fsHidden = isFullscreen();
    if (fabEl) {
      fabEl.style.display = nextShow && !isOwnRouterOrigin() && !fsHidden ? 'flex' : 'none';
    }
    const cfg = getConfig();
    if (state.open) {
      state.notice = {
        kind: 'info',
        text: nextShow
          ? 'Кнопка в углу показана (' + formatHotkeyLabel(cfg.fabHotkey) + ')'
          : 'Кнопка в углу скрыта (' + formatHotkeyLabel(cfg.fabHotkey) + ')',
      };
      render();
    }
  }

  function renderHotkeyRow(kind, label, value, defaultSpec) {
    const isRec = state.recordingHotkey === kind;
    return makeEl('div', { style: 'display:flex;align-items:center;gap:6px;margin-top:6px;' }, [
      makeEl('span', { style: 'flex:1;font-size:11.5px;color:#b8b8be;', text: label }),
      makeEl('button', {
        type: 'button',
        class: 'ty-btn ty-mono' + (isRec ? ' ty-btn-primary' : ''),
        style: 'min-width:118px;padding:4px 8px;font-size:11px;',
        text: isRec ? 'Нажмите…' : formatHotkeyLabel(value),
        title: 'Нажмите и введите сочетание клавиш (Esc — отмена)',
        onClick: () => {
          state.recordingHotkey = isRec ? null : kind;
          render();
        },
      }),
      makeEl('button', {
        type: 'button',
        class: 'ty-btn',
        style: 'padding:4px 7px;font-size:11px;',
        text: 'Сброс',
        onClick: () => {
          GM_setValue(kind === 'panel' ? KEY_PANEL_HOTKEY : KEY_FAB_HOTKEY, defaultSpec);
          if (state.recordingHotkey === kind) state.recordingHotkey = null;
          setNotice('Хоткей сброшен: ' + formatHotkeyLabel(defaultSpec), 'ok');
        },
      }),
    ]);
  }

  function renderSettingsTab() {
    const cfg = getConfig();
    if (state.urlDraft === null) state.urlDraft = cfg.url;
    if (state.tokenDraft === null) state.tokenDraft = cfg.token;
    const urlInput = makeEl('input', {
      type: 'text',
      class: 'ty-input ty-mono',
      placeholder: 'http://192.168.1.1:1680',
      value: state.urlDraft,
      onInput: (ev) => { state.urlDraft = ev.currentTarget.value; },
    });
    const tokInput = makeEl('input', {
      type: 'password',
      class: 'ty-input ty-mono',
      placeholder: 'agent_api_token',
      value: state.tokenDraft,
      onInput: (ev) => { state.tokenDraft = ev.currentTarget.value; },
    });

    return makeEl('div', { class: 'ty-body' }, [
      makeEl('div', { class: 'ty-card' }, [
        makeEl('div', { class: 'ty-label', text: 'Адрес панели Tachyon' }),
        urlInput,
        makeEl('div', { class: 'ty-label', text: 'Bearer API-токен (agent_api_token)' }),
        tokInput,
        makeEl('label', { class: 'ty-check' }, [
          makeEl('input', {
            type: 'checkbox',
            checked: cfg.showFab,
            onChange: (ev) => {
              GM_setValue(KEY_FAB, ev.currentTarget.checked);
              if (fabEl) fabEl.style.display = ev.currentTarget.checked && !isOwnRouterOrigin() ? 'flex' : 'none';
            },
          }),
          makeEl('span', { text: 'Показывать кнопку в углу страницы' }),
        ]),
        makeEl('div', { class: 'ty-label', style: 'margin-top:8px;', text: 'Горячие клавиши' }),
        renderHotkeyRow('panel', 'Открыть / закрыть окно', cfg.panelHotkey, DEFAULT_PANEL_HOTKEY),
        renderHotkeyRow('fab', 'Показать / скрыть кнопку', cfg.fabHotkey, DEFAULT_FAB_HOTKEY),
        makeEl('div', { class: 'ty-actions' }, [
          makeEl('button', {
            type: 'button',
            class: 'ty-btn ty-btn-primary',
            text: 'Сохранить и проверить',
            onClick: () => {
              const nextUrl = String(urlInput.value || '').trim().replace(/\/+$/, '');
              const nextTok = String(tokInput.value || '').trim();
              state.urlDraft = nextUrl;
              state.tokenDraft = nextTok;
              GM_setValue(KEY_URL, nextUrl);
              GM_setValue(KEY_TOKEN, nextTok);
              setNotice('Проверка подключения…', 'info');
              refreshContext().then((ok) => {
                if (ok && state.sections.length > 0) setNotice('Подключено к роутеру', 'ok');
              });
            },
          }),
          cfg.url
            ? makeEl('a', {
                class: 'ty-link',
                href: cfg.url,
                target: '_blank',
                rel: 'noopener',
                text: 'Открыть веб-панель',
              })
            : null,
        ]),
      ]),
    ]);
  }

  function render() {
    if (!shadow) return;
    const fsHidden = isFullscreen();
    if (hostEl) {
      hostEl.style.display = fsHidden ? 'none' : '';
    }
    if (fabEl) {
      fabEl.style.display = getConfig().showFab && !isOwnRouterOrigin() && !fsHidden ? 'flex' : 'none';
    }
    if (!state.open || fsHidden) {
      if (panelEl) panelEl.style.display = 'none';
      return;
    }
    if (panelEl) {
      panelEl.remove();
      panelEl = null;
    }
    const statusCls = state.notice
      ? state.notice.kind === 'ok'
        ? 'is-ok'
        : state.notice.kind === 'bad'
          ? 'is-bad'
          : ''
      : '';

    panelEl = makeEl('div', { class: 'ty-panel', role: 'dialog', 'aria-label': 'Tachyon Router Helper' }, [
      makeEl('div', { class: 'ty-head' }, [
        makeEl('div', { class: 'ty-brand' }, [
          makeEl('span', { class: 'ty-brand-dot' }, [makeIcon('M13 2 3 14h9l-1 8 10-12h-9l1-8z', 15)]),
          makeEl('span', { text: 'Tachyon Helper' }),
        ]),
        makeEl('button', {
          type: 'button',
          class: 'ty-close',
          title: 'Закрыть (Esc)',
          onClick: () => { state.open = false; render(); },
        }, [makeIcon('M18 6 6 18M6 6l12 12', 14)]),
      ]),
      makeEl('div', { class: 'ty-tabs' }, [
        makeEl('button', {
          type: 'button',
          class: 'ty-tab' + (state.tab === 'site' ? ' is-active' : ''),
          text: 'Сайт',
          onClick: () => { state.tab = 'site'; render(); },
        }),
        makeEl('button', {
          type: 'button',
          class: 'ty-tab' + (state.tab === 'failures' ? ' is-active' : ''),
          text: state.failures.length ? 'Сбои (' + state.failures.length + ')' : 'Сбои',
          onClick: () => { state.tab = 'failures'; render(); },
        }),
        makeEl('button', {
          type: 'button',
          class: 'ty-tab' + (state.tab === 'settings' ? ' is-active' : ''),
          text: 'Настройки',
          onClick: () => { state.tab = 'settings'; render(); },
        }),
      ]),
      state.notice ? makeEl('div', { style: 'padding:8px 14px 0;' }, [makeEl('div', { class: 'ty-status ' + statusCls, text: state.notice.text })]) : null,
      state.tab === 'site'
        ? renderSiteTab()
        : state.tab === 'failures'
          ? renderFailuresTab()
          : renderSettingsTab(),
      makeEl('div', { class: 'ty-foot' }, [
        makeEl('span', { text: (state.routerName || 'Tachyon') + (state.coreRunning === false ? ' · ядро остановлено' : '') }),
        makeEl('span', {
          class: 'ty-mono',
          text: formatHotkeyLabel(getConfig().panelHotkey) + ' · ' + formatHotkeyLabel(getConfig().fabHotkey),
        }),
      ]),
    ]);
    shadow.querySelector('.ty-root').appendChild(panelEl);
  }

  function ensureMounted() {
    if (hostEl && hostEl.isConnected) return;
    hostEl = null;
    shadow = null;
    panelEl = null;
    fabEl = null;
    hostEl = document.createElement('div');
    hostEl.id = 'tachyon-helper-host';
    shadow = hostEl.attachShadow({ mode: 'open' });
    let adopted = false;
    try {
      if (typeof CSSStyleSheet === 'function' && 'adoptedStyleSheets' in shadow) {
        const sheet = new CSSStyleSheet();
        sheet.replaceSync(CSS);
        shadow.adoptedStyleSheets = [sheet];
        adopted = true;
      }
    } catch {
      adopted = false;
    }
    if (!adopted) {
      const style = document.createElement('style');
      style.textContent = CSS;
      shadow.appendChild(style);
    }
    const root = makeEl('div', { class: 'ty-root' });
    fabEl = makeEl('button', {
      type: 'button',
      class: 'ty-fab',
      title:
        'Tachyon Router Helper (' +
        formatHotkeyLabel(getConfig().panelHotkey) +
        ' / кнопка: ' +
        formatHotkeyLabel(getConfig().fabHotkey) +
        ')',
      onClick: () => togglePanel('site'),
    }, [makeIcon('M13 2 3 14h9l-1 8 10-12h-9l1-8z', 15)]);
    root.appendChild(fabEl);
    shadow.appendChild(root);
    (document.body || document.documentElement).appendChild(hostEl);
  }

  function togglePanel(tab) {
    ensureMounted();
    if (tab && !state.open) state.tab = tab;
    else if (tab && state.open && state.tab !== tab) {
      state.tab = tab;
      render();
      return;
    }
    state.open = !state.open;
    if (state.open) {
      state.notice = null;
      state.resources = collectPageResources(currentHost());
      render();
      void refreshContext();
      void explainDomain(currentHost());
    } else {
      render();
    }
  }

  ensureMounted();
  render();

  function onKeyDown(ev) {
    if (ev.repeat) return;
    if (state.recordingHotkey) {
      ev.preventDefault();
      ev.stopPropagation();
      if (ev.key === 'Escape') {
        state.recordingHotkey = null;
        render();
        return;
      }
      const spec = eventToHotkeySpec(ev);
      if (!spec) return;
      const targetKey = state.recordingHotkey === 'panel' ? KEY_PANEL_HOTKEY : KEY_FAB_HOTKEY;
      GM_setValue(targetKey, spec);
      state.recordingHotkey = null;
      setNotice('Хоткей сохранён: ' + formatHotkeyLabel(spec), 'ok');
      return;
    }
    const cfg = getConfig();
    const isPanelDefaultExtras =
      cfg.panelHotkey === DEFAULT_PANEL_HOTKEY &&
      ((ev.altKey && !ev.ctrlKey && !ev.shiftKey && !ev.metaKey && ev.code === 'KeyQ') ||
        (ev.altKey && ev.shiftKey && !ev.ctrlKey && !ev.metaKey && (ev.code === 'KeyT' || String(ev.key || '').toLowerCase() === 't')));
    const isFabDefaultExtra =
      cfg.fabHotkey === DEFAULT_FAB_HOTKEY &&
      ev.altKey && ev.shiftKey && !ev.ctrlKey && !ev.metaKey && (ev.code === 'KeyH' || String(ev.key || '').toLowerCase() === 'h');
    if (matchesHotkey(ev, cfg.panelHotkey) || isPanelDefaultExtras) {
      ev.preventDefault();
      ev.stopPropagation();
      togglePanel('site');
    } else if (matchesHotkey(ev, cfg.fabHotkey) || isFabDefaultExtra) {
      ev.preventDefault();
      ev.stopPropagation();
      toggleFabVisibility();
    } else if (ev.key === 'Escape' && state.open) {
      state.open = false;
      state.recordingHotkey = null;
      render();
    }
  }

  function onFullscreenChange() {
    if (hostEl) {
      hostEl.style.display = isFullscreen() ? 'none' : '';
    }
    render();
  }

  document.addEventListener('keydown', onKeyDown, true);
  document.addEventListener('fullscreenchange', onFullscreenChange);
  document.addEventListener('webkitfullscreenchange', onFullscreenChange);
  document.addEventListener('mozfullscreenchange', onFullscreenChange);
  document.addEventListener('MSFullscreenChange', onFullscreenChange);

  if (typeof GM_registerMenuCommand === 'function') {
    const initCfg = getConfig();
    GM_registerMenuCommand(
      'Открыть Tachyon Helper (' + formatHotkeyLabel(initCfg.panelHotkey) + ' / Alt+Q)',
      () => togglePanel('site'),
    );
    GM_registerMenuCommand(
      'Показать / скрыть кнопку в углу (' + formatHotkeyLabel(initCfg.fabHotkey) + ')',
      () => toggleFabVisibility(),
    );
    GM_registerMenuCommand('Добавить текущий домен в секцию', () => {
      const h = currentHost();
      if (!h) return;
      ensureMounted();
      state.open = true;
      state.tab = 'site';
      render();
      void refreshContext().then((ok) => {
        if (ok && state.selectedSection) {
          void applyBatch('add', [h], state.selectedSection);
        }
      });
    });
    GM_registerMenuCommand('Настройки подключения', () => togglePanel('settings'));
  }
})();
