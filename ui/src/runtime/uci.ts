/* eslint-disable @typescript-eslint/no-explicit-any */

export type UciSectionData = Record<string, any> & {
  '.type': string;
  '.name': string;
  '.index': number;
  '.anonymous': boolean;
};

interface UciInternalState {
  values: Record<string, Record<string, UciSectionData>>;
  changes: Record<string, Record<string, Record<string, any>>>;
  creates: Record<string, Record<string, UciSectionData>>;
  deletes: Record<string, Record<string, true | Record<string, true>>>;
  reorders: Record<string, string[]>;
}

const loadedPackages = new Set<string>();
const loadPromises = new Map<string, Promise<string[]>>();
let sidCounter = 1;

function isEmptyUciValue(v: any): boolean {
  if (v === null || v === undefined || v === '') return true;
  if (Array.isArray(v)) return v.length === 0;
  return false;
}

function uciValuesEqual(a: any, b: any): boolean {
  if (isEmptyUciValue(a) && isEmptyUciValue(b)) return true;
  if (Array.isArray(a) && Array.isArray(b)) {
    return (
      a.length === b.length && a.every((item, i) => String(item) === String(b[i]))
    );
  }
  const norm = (x: any) =>
    typeof x === 'boolean' ? (x ? '1' : '0') : String(x ?? '');
  return norm(a) === norm(b);
}

function cloneVal<T>(v: T): T {
  if (Array.isArray(v)) return [...v] as unknown as T;
  if (v && typeof v === 'object') return { ...(v as any) };
  return v;
}

function nextIndexFor(pkg: string): number {
  let maxIdx = -1;
  const vals = uci.state.values[pkg] || {};
  for (const sec of Object.values(vals)) {
    const idx = Number(sec?.['.index']);
    if (Number.isFinite(idx) && idx > maxIdx) maxIdx = idx;
  }
  const creates = uci.state.creates[pkg] || {};
  for (const sec of Object.values(creates)) {
    const idx = Number(sec?.['.index']);
    if (Number.isFinite(idx) && idx > maxIdx) maxIdx = idx;
  }
  return maxIdx + 1;
}

function generateSid(pkg: string): string {
  for (;;) {
    const hex = (0x100000 + ((Date.now() + sidCounter++) & 0x7fffff))
      .toString(16)
      .slice(-6);
    const sid = `cfg${hex}`;
    if (
      !uci.state.values[pkg]?.[sid] &&
      !uci.state.creates[pkg]?.[sid]
    ) {
      return sid;
    }
  }
}

function buildMergedSectionMap(pkg: string): Record<string, UciSectionData> {
  const out: Record<string, UciSectionData> = {};
  const vals = uci.state.values[pkg] || {};
  const creates = uci.state.creates[pkg] || {};
  const changes = uci.state.changes[pkg] || {};
  const deletes = uci.state.deletes[pkg] || {};

  for (const [sid, raw] of Object.entries(vals)) {
    if (deletes[sid] === true) continue;
    const copy: UciSectionData = { ...raw };
    for (const [k, v] of Object.entries(copy)) {
      copy[k] = cloneVal(v);
    }
    const delOpts = deletes[sid];
    if (delOpts && typeof delOpts === 'object') {
      for (const k of Object.keys(delOpts)) {
        delete copy[k];
      }
    }
    const chgOpts = changes[sid];
    if (chgOpts) {
      for (const [k, v] of Object.entries(chgOpts)) {
        copy[k] = cloneVal(v);
      }
    }
    out[sid] = copy;
  }

  for (const [sid, raw] of Object.entries(creates)) {
    if (deletes[sid] === true) continue;
    const copy: UciSectionData = { ...raw };
    for (const [k, v] of Object.entries(copy)) {
      copy[k] = cloneVal(v);
    }
    out[sid] = copy;
  }

  const order = uci.state.reorders[pkg];
  if (Array.isArray(order) && order.length > 0) {
    const rank = new Map<string, number>();
    order.forEach((sid, idx) => rank.set(sid, idx));
    let tail = order.length;
    for (const [sid, sec] of Object.entries(out)) {
      const r = rank.get(sid);
      sec['.index'] = r !== undefined ? r : tail++;
    }
  }

  return out;
}

function normalizeServerSections(raw: any): Record<string, UciSectionData> {
  const out: Record<string, UciSectionData> = {};
  if (!raw || typeof raw !== 'object') return out;
  let fallbackIdx = 0;
  for (const [key, val] of Object.entries(raw)) {
    if (!val || typeof val !== 'object') continue;
    const obj = val as Record<string, any>;
    const sid = String(obj['.name'] || key);
    out[sid] = {
      ...obj,
      '.type': String(obj['.type'] || ''),
      '.name': sid,
      '.index':
        typeof obj['.index'] === 'number' ? obj['.index'] : fallbackIdx++,
      '.anonymous': Boolean(obj['.anonymous']),
    };
  }
  return out;
}

function clearPending(pkg?: string): void {
  if (pkg) {
    delete uci.state.changes[pkg];
    delete uci.state.creates[pkg];
    delete uci.state.deletes[pkg];
    delete uci.state.reorders[pkg];
    return;
  }
  uci.state.changes = {};
  uci.state.creates = {};
  uci.state.deletes = {};
  uci.state.reorders = {};
}

export const uci = {
  state: {
    values: {},
    changes: {},
    creates: {},
    deletes: {},
    reorders: {},
  } as UciInternalState,

  load(packages: string | string[]): Promise<string[]> {
    const list = Array.isArray(packages) ? packages : [packages];
    const tasks = list.map((pkg) => {
      if (loadedPackages.has(pkg)) {
        return Promise.resolve(pkg);
      }
      const existing = loadPromises.get(pkg);
      if (existing) {
        return existing.then(() => pkg);
      }
      const req = (async () => {
        if (pkg !== 'tachyon') {
          uci.state.values[pkg] = uci.state.values[pkg] || {};
          loadedPackages.add(pkg);
          return [pkg];
        }
        const res = await fetch('/api/ui/sections', {
          credentials: 'same-origin',
          cache: 'no-store',
        });
        if (!res.ok) {
          throw new Error(`Failed to load sections: HTTP ${res.status}`);
        }
        const data = await res.json();
        uci.state.values[pkg] = normalizeServerSections(data?.sections || {});
        loadedPackages.add(pkg);
        return [pkg];
      })().finally(() => {
        loadPromises.delete(pkg);
      });
      loadPromises.set(pkg, req);
      return req.then(() => pkg);
    });
    return Promise.all(tasks);
  },

  unload(packages?: string | string[]): void {
    if (!packages) {
      loadedPackages.clear();
      uci.state.values = {};
      clearPending();
      return;
    }
    const list = Array.isArray(packages) ? packages : [packages];
    for (const pkg of list) {
      loadedPackages.delete(pkg);
      delete uci.state.values[pkg];
      clearPending(pkg);
    }
  },

  resolveSID(pkg: string, sid: string): string | null {
    if (!sid) return null;
    if (typeof sid === 'string' && sid.startsWith('@')) {
      const m = sid.match(/^@([^[]+)\[(-?\d+)\]$/);
      if (m) {
        const list = uci.sections(pkg, m[1]);
        let idx = Number(m[2]);
        if (idx < 0) idx = list.length + idx;
        return list[idx]?.['.name'] || null;
      }
    }
    const merged = buildMergedSectionMap(pkg);
    return merged[sid] ? sid : sid;
  },

  sections(
    pkg: string,
    type?: string | ((sec: UciSectionData, sid: string) => void),
    cb?: (sec: UciSectionData, sid: string) => void,
  ): UciSectionData[] {
    let filterType: string | undefined;
    let callback = cb;
    if (typeof type === 'function') {
      callback = type;
    } else if (typeof type === 'string' && type.length > 0) {
      filterType = type;
    }

    const merged = buildMergedSectionMap(pkg);
    const list = Object.values(merged)
      .filter((sec) => !filterType || sec['.type'] === filterType)
      .sort((a, b) => (a['.index'] ?? 0) - (b['.index'] ?? 0));

    if (typeof callback === 'function') {
      for (const sec of list) {
        callback(sec, sec['.name']);
      }
    }
    return list;
  },

  get(pkg: string, sid: string, option?: string): any {
    const resolved = uci.resolveSID(pkg, sid);
    if (!resolved) return null;
    const merged = buildMergedSectionMap(pkg);
    const sec = merged[resolved];
    if (!sec) return null;
    if (option === undefined) {
      return sec['.type'] ?? null;
    }
    const val = sec[option];
    return val === undefined ? null : cloneVal(val);
  },

  get_first(pkg: string, type: string, option?: string): any {
    const first = uci.sections(pkg, type)[0];
    if (!first) return null;
    if (option === undefined) return first['.name'];
    const val = first[option];
    return val === undefined ? null : cloneVal(val);
  },

  add(pkg: string, type: string, name?: string): string {
    const sid = name && String(name).trim() ? String(name).trim() : generateSid(pkg);
    const anonymous = !(name && String(name).trim());
    uci.state.creates[pkg] = uci.state.creates[pkg] || {};
    if (uci.state.deletes[pkg]?.[sid] === true) {
      delete uci.state.deletes[pkg][sid];
    }
    uci.state.creates[pkg][sid] = {
      '.type': type,
      '.name': sid,
      '.index': nextIndexFor(pkg),
      '.anonymous': anonymous,
    };
    return sid;
  },

  set(pkg: string, sid: string, option: string, value: any): void {
    const resolved = uci.resolveSID(pkg, sid) || sid;
    if (!resolved || !option) return;

    if (
      value === null ||
      value === undefined ||
      value === '' ||
      (Array.isArray(value) && value.length === 0)
    ) {
      uci.unset(pkg, resolved, option);
      return;
    }

    const stored = Array.isArray(value)
      ? value.map((v) => String(v))
      : typeof value === 'boolean'
        ? value
          ? '1'
          : '0'
        : String(value);

    if (uci.state.creates[pkg]?.[resolved]) {
      uci.state.creates[pkg][resolved][option] = stored;
      return;
    }

    const delEntry = uci.state.deletes[pkg]?.[resolved];
    if (delEntry && typeof delEntry === 'object') {
      delete delEntry[option];
      if (Object.keys(delEntry).length === 0) {
        delete uci.state.deletes[pkg][resolved];
      }
    }

    const origVal = uci.state.values[pkg]?.[resolved]?.[option];
    if (origVal !== undefined && uciValuesEqual(origVal, stored)) {
      if (uci.state.changes[pkg]?.[resolved]) {
        delete uci.state.changes[pkg][resolved][option];
        if (Object.keys(uci.state.changes[pkg][resolved]).length === 0) {
          delete uci.state.changes[pkg][resolved];
        }
      }
      return;
    }

    uci.state.changes[pkg] = uci.state.changes[pkg] || {};
    uci.state.changes[pkg][resolved] = uci.state.changes[pkg][resolved] || {};
    uci.state.changes[pkg][resolved][option] = stored;
  },

  unset(pkg: string, sid: string, option: string): void {
    const resolved = uci.resolveSID(pkg, sid) || sid;
    if (!resolved || !option) return;

    if (uci.state.creates[pkg]?.[resolved]) {
      delete uci.state.creates[pkg][resolved][option];
      return;
    }

    if (uci.state.changes[pkg]?.[resolved]) {
      delete uci.state.changes[pkg][resolved][option];
      if (Object.keys(uci.state.changes[pkg][resolved]).length === 0) {
        delete uci.state.changes[pkg][resolved];
      }
    }

    const origVal = uci.state.values[pkg]?.[resolved]?.[option];
    if (!isEmptyUciValue(origVal)) {
      uci.state.deletes[pkg] = uci.state.deletes[pkg] || {};
      if (uci.state.deletes[pkg][resolved] !== true) {
        const map = (uci.state.deletes[pkg][resolved] as Record<string, true>) || {};
        map[option] = true;
        uci.state.deletes[pkg][resolved] = map;
      }
    }
  },

  remove(pkg: string, sid: string): void {
    const resolved = uci.resolveSID(pkg, sid) || sid;
    if (!resolved) return;

    if (uci.state.creates[pkg]?.[resolved]) {
      delete uci.state.creates[pkg][resolved];
      return;
    }

    if (uci.state.changes[pkg]?.[resolved]) {
      delete uci.state.changes[pkg][resolved];
    }

    uci.state.deletes[pkg] = uci.state.deletes[pkg] || {};
    uci.state.deletes[pkg][resolved] = true;
  },

  callDelete(pkg: string, sid: string, option?: string): Promise<void> {
    if (option) {
      uci.unset(pkg, sid, option);
    } else {
      uci.remove(pkg, sid);
    }
    return Promise.resolve();
  },

  move(pkg: string, sid1: string, sid2: string, after = false): boolean {
    const list = uci.sections(pkg).map((s) => s['.name']);
    const i1 = list.indexOf(sid1);
    const i2 = list.indexOf(sid2);
    if (i1 < 0 || i2 < 0 || i1 === i2) return false;
    list.splice(i1, 1);
    const target = list.indexOf(sid2);
    list.splice(after ? target + 1 : target, 0, sid1);
    uci.state.reorders[pkg] = list;
    return true;
  },

  reorder(pkg: string, order: string[]): void {
    if (!Array.isArray(order)) return;
    uci.state.reorders[pkg] = [...order];
  },

  changes(pkg?: string): Record<string, any[]> {
    const out: Record<string, any[]> = {};
    const pkgs = pkg
      ? [pkg]
      : Array.from(
          new Set([
            ...Object.keys(uci.state.changes),
            ...Object.keys(uci.state.creates),
            ...Object.keys(uci.state.deletes),
            ...Object.keys(uci.state.reorders),
          ]),
        );
    for (const p of pkgs) {
      const items: any[] = [];
      for (const [sid, sec] of Object.entries(uci.state.creates[p] || {})) {
        items.push(['add', sec['.type'], sid]);
        for (const [k, v] of Object.entries(sec)) {
          if (!k.startsWith('.')) items.push(['set', sid, k, v]);
        }
      }
      for (const [sid, opts] of Object.entries(uci.state.changes[p] || {})) {
        for (const [k, v] of Object.entries(opts)) {
          items.push(['set', sid, k, v]);
        }
      }
      for (const [sid, del] of Object.entries(uci.state.deletes[p] || {})) {
        if (del === true) {
          items.push(['remove', sid]);
        } else {
          for (const k of Object.keys(del)) {
            items.push(['remove', sid, k]);
          }
        }
      }
      if (uci.state.reorders[p]?.length) {
        uci.state.reorders[p].forEach((sid, idx) => {
          items.push(['order', sid, idx]);
        });
      }
      if (items.length > 0) {
        out[p] = items;
      }
    }
    return out;
  },

  reset(): void {
    clearPending();
  },

  async save(): Promise<void> {
    const merged = buildMergedSectionMap('tachyon');
    const res = await fetch('/api/ui/sections/apply', {
      method: 'POST',
      credentials: 'same-origin',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ sections: merged, apply: false }),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok || data?.ok === false) {
      throw new Error(data?.error || `Failed to save configuration: HTTP ${res.status}`);
    }
    if (data?.sections) {
      uci.state.values['tachyon'] = normalizeServerSections(data.sections);
    } else {
      uci.state.values['tachyon'] = merged;
    }
    clearPending('tachyon');
  },

  async apply(): Promise<void> {
    const hasPending = Object.keys(uci.changes('tachyon')).length > 0;
    const payload = hasPending
      ? { sections: buildMergedSectionMap('tachyon'), apply: true }
      : { apply: true };
    const res = await fetch('/api/ui/sections/apply', {
      method: 'POST',
      credentials: 'same-origin',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok || data?.ok === false) {
      throw new Error(data?.error || `Failed to apply configuration: HTTP ${res.status}`);
    }
    if (data?.sections) {
      uci.state.values['tachyon'] = normalizeServerSections(data.sections);
    }
    clearPending('tachyon');
  },
};
