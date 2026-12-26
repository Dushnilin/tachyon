// @ts-nocheck
/* eslint-disable */
/* eslint-disable @typescript-eslint/no-explicit-any */
import { svgEl } from '../../../helpers/svgEl';
import { renderLoaderCircleIcon24 } from '../../../icons';
import { countryCodeToFlagEmoji, getCountryName } from '../../helpers/country';
import { tr } from '../../helpers/i18n';
import type { Tachyon } from '../../types';
import { renderFlagEmojis } from './partials/renderFlagEmojis';

const PRIVACY_MODE_STORAGE_KEY = 'tachyon_privacy_mode_v1';
export const PRIVACY_MODE_CHANGED_EVENT = 'tachyon:privacy-mode-changed';

let privacyHotkeyBound = false;

export function isPrivacyModeEnabled(): boolean {
  try {
    if (typeof document !== 'undefined' && document.body) {
      if (
        document.body.dataset?.tachyonPrivacy === 'true' ||
        document.body.classList?.contains('tachyon-privacy-mode')
      ) {
        return true;
      }
      if (document.body.dataset?.tachyonPrivacy === 'false') {
        return false;
      }
    }
    if (typeof localStorage !== 'undefined') {
      return localStorage.getItem(PRIVACY_MODE_STORAGE_KEY) === 'true';
    }
  } catch {
    // ignore storage/DOM errors
  }
  return false;
}

export function setPrivacyModeEnabled(enabled: boolean): void {
  const next = Boolean(enabled);
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(PRIVACY_MODE_STORAGE_KEY, next ? 'true' : 'false');
    }
  } catch {
    // ignore
  }
  try {
    if (typeof document !== 'undefined' && document.body) {
      document.body.dataset.tachyonPrivacy = next ? 'true' : 'false';
      document.body.classList?.toggle('tachyon-privacy-mode', next);
    }
  } catch {
    // ignore
  }
  try {
    if (
      typeof window !== 'undefined' &&
      typeof window.dispatchEvent === 'function' &&
      typeof CustomEvent !== 'undefined'
    ) {
      window.dispatchEvent(
        new CustomEvent(PRIVACY_MODE_CHANGED_EVENT, {
          detail: { enabled: next },
        }),
      );
    }
  } catch {
    // ignore
  }
}

export function togglePrivacyMode(): boolean {
  const next = !isPrivacyModeEnabled();
  setPrivacyModeEnabled(next);
  return next;
}

export function installPrivacyModeHotkey(): void {
  if (
    privacyHotkeyBound ||
    typeof document === 'undefined' ||
    typeof document.addEventListener !== 'function'
  ) {
    return;
  }
  privacyHotkeyBound = true;
  if (isPrivacyModeEnabled() && document.body) {
    document.body.dataset.tachyonPrivacy = 'true';
    document.body.classList?.add('tachyon-privacy-mode');
  }
  document.addEventListener('keydown', (ev: KeyboardEvent) => {
    if (!ev.altKey || ev.ctrlKey || ev.metaKey) return;
    const keyLower = String(ev.key || '').toLowerCase();
    const isP = ev.code === 'KeyP' || keyLower === 'p' || keyLower === 'з';
    if (!isP) return;
    const target = ev.target as HTMLElement | null;
    const tag = String(target?.tagName || '').toUpperCase();
    if (
      tag === 'INPUT' ||
      tag === 'TEXTAREA' ||
      tag === 'SELECT' ||
      target?.isContentEditable
    ) {
      return;
    }
    ev.preventDefault();
    togglePrivacyMode();
  });
}

export function maskPublicIp(ip: string, privacyEnabled: boolean): string {
  const trimmed = String(ip || '').trim();
  if (!trimmed) return '';
  if (!privacyEnabled) return trimmed;
  return trimmed.includes(':') ? '••••:••••:••••' : '•••.•••.•••.•••';
}

export interface ExitCountryState {
  loading: boolean;
  data: Tachyon.ExitCountryResult | null;
  error: string;
  activeNode: string;
}

export function formatExitCountryTooltip(
  state: ExitCountryState,
  privacyEnabled = isPrivacyModeEnabled(),
): string {
  if (state.loading && !state.data) {
    return tr(
      'Определение страны фактического выхода...',
      'Checking actual exit country...',
    );
  }
  const d = state.data;
  if (!d || !d.ok) {
    const errText = d?.error || state.error;
    return [
      tr(
        'Не удалось определить фактическую страну выхода',
        'Failed to detect actual exit country',
      ),
      errText ? `${tr('Ошибка', 'Error')}: ${errText}` : '',
      tr('Нажмите, чтобы проверить снова', 'Click to retry'),
    ]
      .filter(Boolean)
      .join('\n');
  }

  const code = String(d.country_code || '')
    .trim()
    .toUpperCase();
  const countryName = code ? getCountryName(code) : '';
  const maskedIp = maskPublicIp(d.ip, privacyEnabled);
  const lines: string[] = [];
  if (code) {
    lines.push(
      `${tr('Фактический выход', 'Actual exit')}: ${countryName ? `${countryName} (${code})` : code}`,
    );
  }
  if (maskedIp) {
    lines.push(
      `${tr('Публичный IP', 'Public IP')}: ${maskedIp}${privacyEnabled ? ` (${tr('скрыт Alt+P', 'masked Alt+P')})` : ''}`,
    );
  }
  if (d.source) {
    lines.push(`${tr('Источник', 'Source')}: ${d.source}`);
  }
  if (d.active_node || state.activeNode) {
    lines.push(
      `${tr('Активный узел', 'Active node')}: ${d.active_node || state.activeNode}`,
    );
  }
  lines.push(tr('Нажмите для обновления', 'Click to refresh'));
  return lines.join('\n');
}

export function renderExitCountryIndicator(
  state: ExitCountryState,
  onRefresh: () => void,
  privacyEnabled = isPrivacyModeEnabled(),
): HTMLElement {
  const d = state.data;
  const code =
    d && d.ok
      ? String(d.country_code || '')
          .trim()
          .toUpperCase()
      : '';
  const flag = code ? countryCodeToFlagEmoji(code) : '';
  const tooltip = formatExitCountryTooltip(state, privacyEnabled);

  const labelText =
    state.loading && !code
      ? tr('Проверка...', 'Checking...')
      : code
        ? `${flag ? `${flag} ` : ''}${code}`
        : '—';

  const refreshIcon =
    typeof document !== 'undefined' &&
    typeof document.createElementNS === 'function'
      ? svgEl(
          'svg',
          {
            viewBox: '0 0 24 24',
            width: '11',
            height: '11',
            fill: 'none',
            stroke: 'currentColor',
            'stroke-width': '2',
            'stroke-linecap': 'round',
            'stroke-linejoin': 'round',
            class: `tachyon-exit-country-pill__icon${state.loading ? ' is-spinning' : ''}`,
            'aria-hidden': 'true',
          },
          [
            svgEl('path', { d: 'M21 12a9 9 0 1 1-2.64-6.36' }),
            svgEl('polyline', { points: '21 3 21 9 15 9' }),
          ],
        )
      : null;

  return E(
    'button',
    {
      type: 'button',
      class: [
        'tachyon-stat-pill',
        'tachyon-stat-pill--conns',
        'tachyon-exit-country-pill',
        state.loading ? 'is-loading' : '',
        d && d.ok && code ? 'is-ready' : '',
      ]
        .filter(Boolean)
        .join(' '),
      'data-exit-country-indicator': '1',
      'data-country-code': code,
      'data-privacy-masked': privacyEnabled ? 'true' : 'false',
      title: tooltip,
      'aria-label': tooltip,
      style:
        'cursor: pointer; display: inline-flex; align-items: center; gap: 5px; font-variant-numeric: tabular-nums;',
      click: (ev: MouseEvent) => {
        ev.preventDefault();
        ev.stopPropagation();
        onRefresh();
      },
    } as any,
    [
      E('span', { class: 'tachyon-exit-country-pill__label' }, labelText),
      ...(refreshIcon ? [refreshIcon] : []),
    ],
  );
}

export interface ExitCountryController {
  getState: () => ExitCountryState;
  fetchExitCountry: (opts?: {
    refresh?: boolean;
    node?: string;
  }) => Promise<ExitCountryState>;
  syncActiveNode: (activeNode: string) => void;
  reset: () => void;
}

export function createExitCountryController(deps: {
  fetcher: (opts?: {
    refresh?: boolean;
    node?: string;
  }) => Promise<Tachyon.MethodResponse<Tachyon.ExitCountryResult>>;
  onUpdate: (state: ExitCountryState) => void;
  isActive?: () => boolean;
}): ExitCountryController {
  let state: ExitCountryState = {
    loading: false,
    data: null,
    error: '',
    activeNode: '',
  };
  let requestSeq = 0;
  let lastTrackedNode = '';

  const emit = () => {
    deps.onUpdate({ ...state });
  };

  const fetchExitCountry = async (
    opts: { refresh?: boolean; node?: string } = {},
  ): Promise<ExitCountryState> => {
    if (deps.isActive && !deps.isActive()) {
      return { ...state };
    }
    const seq = ++requestSeq;
    const targetNode =
      opts.node !== undefined
        ? String(opts.node || '').trim()
        : state.activeNode;
    state = {
      ...state,
      loading: true,
      error: '',
      activeNode: targetNode,
    };
    emit();

    try {
      const res = await deps.fetcher({
        refresh: Boolean(opts.refresh),
        node: targetNode || undefined,
      });
      if (seq !== requestSeq || (deps.isActive && !deps.isActive())) {
        return { ...state };
      }
      if (res.success && res.data) {
        state = {
          loading: false,
          data: res.data,
          error: res.data.ok ? '' : res.data.error || '',
          activeNode: res.data.active_node || targetNode,
        };
      } else {
        state = {
          ...state,
          loading: false,
          error: !res.success ? res.error || '' : '',
        };
      }
    } catch (err: any) {
      if (seq !== requestSeq || (deps.isActive && !deps.isActive())) {
        return { ...state };
      }
      state = {
        ...state,
        loading: false,
        error: err?.message || String(err || ''),
      };
    }
    emit();
    return { ...state };
  };

  const syncActiveNode = (activeNode: string) => {
    const normalized = String(activeNode || '').trim();
    if (!normalized || normalized === lastTrackedNode) {
      return;
    }
    const hadPrevious = lastTrackedNode !== '';
    lastTrackedNode = normalized;
    void fetchExitCountry({
      refresh: hadPrevious,
      node: normalized,
    });
  };

  const reset = () => {
    requestSeq += 1;
    lastTrackedNode = '';
    state = {
      loading: false,
      data: null,
      error: '',
      activeNode: '',
    };
  };

  return {
    getState: () => ({ ...state }),
    fetchExitCountry,
    syncActiveNode,
    reset,
  };
}

export interface NodeExitCountryEntry {
  status: 'idle' | 'loading' | 'ok' | 'error';
  countryCode?: string;
  ip?: string;
  checkedAt?: number;
  error?: string;
  loading?: boolean;
}

export interface NodeExitCountryControllerDeps {
  fetcher: (opts: {
    refresh?: boolean;
    node: string;
  }) => Promise<Tachyon.MethodResponse<Tachyon.ExitCountryResult>>;
  onNodeUpdate: (nodeCode: string, entry: NodeExitCountryEntry) => void;
  isActive?: () => boolean;
  concurrency?: number;
  storageKey?: string;
  ttlMs?: number;
  maxEntries?: number;
}

export interface NodeExitCountryController {
  getEntry: (nodeCode: string) => NodeExitCountryEntry | undefined;
  ensureNodes: (nodeCodes: string[]) => void;
  refreshNode: (nodeCode: string) => Promise<NodeExitCountryEntry>;
  reset: () => void;
}

export function renderNodeExitCountryCellContent(
  entry: NodeExitCountryEntry | undefined,
  options: { isRu: boolean; privacyEnabled?: boolean },
): HTMLElement {
  const isRu = Boolean(options?.isRu);
  const privacyEnabled = options?.privacyEnabled ?? isPrivacyModeEnabled();

  const createSpinner = () =>
    typeof document !== 'undefined' &&
    typeof document.createElementNS === 'function'
      ? renderLoaderCircleIcon24()
      : E('span', { class: 'tachyon-exit-country-spinner' }, '…');

  if (entry?.loading && !entry?.countryCode) {
    const title = isRu
      ? 'Определение страны выхода...'
      : 'Checking exit country...';
    return E(
      'span',
      {
        class: 'tachyon-dashboard-nodes-table__exit-country-value is-loading',
        title,
        'data-exit-country-state': 'loading',
      } as any,
      [createSpinner()],
    );
  }

  if (entry?.status === 'ok' && entry?.countryCode) {
    const code = String(entry.countryCode).trim().toUpperCase();
    const countryName = getCountryName(code, isRu ? 'ru' : 'en');
    const maskedIp = entry.ip ? maskPublicIp(entry.ip, privacyEnabled) : '';
    const lines: string[] = [];
    lines.push(countryName ? `${countryName} (${code})` : code);
    if (maskedIp) {
      lines.push(
        `IP: ${maskedIp}${privacyEnabled ? ` (${isRu ? 'скрыт Alt+P' : 'masked Alt+P'})` : ''}`,
      );
    }
    lines.push(isRu ? 'Нажмите для обновления' : 'Click to refresh');
    const title = lines.join('\n');
    const flag = countryCodeToFlagEmoji(code);
    const flagNodes =
      flag &&
      typeof document !== 'undefined' &&
      typeof document.createElementNS === 'function'
        ? renderFlagEmojis(flag)
        : flag
          ? [flag]
          : [];

    return E(
      'span',
      {
        class: [
          'tachyon-dashboard-nodes-table__exit-country-value',
          'is-ready',
          entry.loading ? 'is-loading' : '',
        ]
          .filter(Boolean)
          .join(' '),
        title,
        'data-exit-country-state': 'ok',
        'data-country-code': code,
        'data-privacy-masked': privacyEnabled ? 'true' : 'false',
      } as any,
      [
        ...flagNodes,
        E(
          'span',
          { class: 'tachyon-dashboard-nodes-table__exit-country-code' },
          code,
        ),
        ...(entry.loading ? [createSpinner()] : []),
      ],
    );
  }

  const isErr = entry?.status === 'error';
  const titleLines: string[] = [];
  if (isErr) {
    titleLines.push(
      isRu
        ? 'Не удалось определить страну выхода'
        : 'Failed to detect exit country',
    );
    if (entry?.error) {
      titleLines.push(`${isRu ? 'Ошибка' : 'Error'}: ${entry.error}`);
    }
    titleLines.push(isRu ? 'Нажмите для повторной проверки' : 'Click to retry');
  } else {
    titleLines.push(isRu ? 'Нажмите для проверки' : 'Click to check');
  }
  const title = titleLines.join('\n');

  return E(
    'span',
    {
      class: `tachyon-dashboard-nodes-table__exit-country-value ${
        isErr ? 'is-error' : 'is-idle'
      }`,
      title,
      'data-exit-country-state': isErr ? 'error' : 'idle',
    } as any,
    '—',
  );
}

export function createNodeExitCountryController(
  deps: NodeExitCountryControllerDeps,
): NodeExitCountryController {
  const serviceNodeCodes = new Set([
    'direct',
    'direct-out',
    'block',
    'block-out',
    'reject',
    'dns-out',
  ]);
  const concurrency = Math.max(1, deps.concurrency ?? 3);
  const storageKey = deps.storageKey || 'tachyon_node_exit_countries_v1';
  const ttlMs = deps.ttlMs ?? 30 * 60 * 1000;
  const maxEntries = Math.max(1, deps.maxEntries ?? 200);

  interface QueuedCheck {
    nodeCode: string;
    refresh: boolean;
    seq: number;
    waiters: Array<(entry: NodeExitCountryEntry) => void>;
  }

  interface InFlightCheck {
    refresh: boolean;
    seq: number;
    promise: Promise<NodeExitCountryEntry>;
  }

  const entries = new Map<string, NodeExitCountryEntry>();
  const inFlight = new Map<string, InFlightCheck>();
  const queue: QueuedCheck[] = [];
  const nodeSeqs = new Map<string, number>();
  let activeCount = 0;
  let generation = 0;

  const isActive = () => !deps.isActive || deps.isActive();

  const isExpired = (entry: NodeExitCountryEntry, now = Date.now()) =>
    typeof entry.checkedAt !== 'number' ||
    !Number.isFinite(entry.checkedAt) ||
    now - entry.checkedAt > ttlMs;

  const persistCache = () => {
    try {
      if (typeof localStorage === 'undefined') return;
      const now = Date.now();
      const valid = Array.from(entries.entries())
        .filter(
          ([, entry]) =>
            entry.status === 'ok' &&
            Boolean(entry.countryCode) &&
            !isExpired(entry, now),
        )
        .sort((a, b) => (b[1].checkedAt || 0) - (a[1].checkedAt || 0))
        .slice(0, maxEntries);
      const payload: Record<
        string,
        { countryCode: string; ip?: string; checkedAt: number }
      > = {};
      for (const [code, entry] of valid) {
        payload[code] = {
          countryCode: entry.countryCode!,
          ...(entry.ip ? { ip: entry.ip } : {}),
          checkedAt: entry.checkedAt!,
        };
      }
      localStorage.setItem(storageKey, JSON.stringify(payload));
    } catch {
      // ignore storage errors
    }
  };

  const loadCache = () => {
    try {
      if (typeof localStorage === 'undefined') return;
      const raw = localStorage.getItem(storageKey);
      if (!raw) return;
      const parsed = JSON.parse(raw);
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
        return;
      }
      const now = Date.now();
      const loaded: Array<[string, NodeExitCountryEntry]> = [];
      for (const [rawCode, rawVal] of Object.entries(parsed)) {
        const code = String(rawCode || '').trim();
        if (!code || serviceNodeCodes.has(code.toLowerCase())) continue;
        if (!rawVal || typeof rawVal !== 'object') continue;
        const val = rawVal as Record<string, unknown>;
        const cc = String(val.countryCode || '')
          .trim()
          .toUpperCase();
        const checkedAt = Number(val.checkedAt);
        if (!cc || !Number.isFinite(checkedAt) || now - checkedAt > ttlMs) {
          continue;
        }
        const ip = typeof val.ip === 'string' ? val.ip.trim() : '';
        loaded.push([
          code,
          {
            status: 'ok',
            countryCode: cc,
            ...(ip ? { ip } : {}),
            checkedAt,
          },
        ]);
      }
      loaded
        .sort((a, b) => (b[1].checkedAt || 0) - (a[1].checkedAt || 0))
        .slice(0, maxEntries)
        .forEach(([code, entry]) => {
          entries.set(code, entry);
        });
    } catch {
      // ignore storage/parse errors
    }
  };

  loadCache();

  const runCheck = async (
    nodeCode: string,
    refresh: boolean,
    seq: number,
    gen: number,
  ): Promise<NodeExitCountryEntry> => {
    activeCount += 1;
    try {
      const res = await deps.fetcher({
        refresh,
        node: nodeCode,
      });
      if (gen !== generation || !isActive()) {
        const cur = entries.get(nodeCode);
        return cur ? { ...cur } : { status: 'idle' };
      }
      if ((nodeSeqs.get(nodeCode) || 0) !== seq) {
        const cur = entries.get(nodeCode);
        return cur ? { ...cur } : { status: 'idle' };
      }
      if (!res || !res.success) {
        const errEntry: NodeExitCountryEntry = {
          status: 'error',
          error: res?.error || 'Unavailable',
          loading: false,
        };
        entries.set(nodeCode, errEntry);
        persistCache();
        deps.onNodeUpdate(nodeCode, { ...errEntry });
        return { ...errEntry };
      }
      const data = res.data;
      const returnedNode = String(data?.active_node || '').trim();
      const nodeMismatch = Boolean(returnedNode && returnedNode !== nodeCode);
      const countryCode = String(data?.country_code || '')
        .trim()
        .toUpperCase();
      if (!data?.ok || !countryCode || nodeMismatch) {
        const error = nodeMismatch
          ? 'Node mismatch'
          : data?.error || 'Unavailable';
        const errEntry: NodeExitCountryEntry = {
          status: 'error',
          error,
          loading: false,
        };
        entries.set(nodeCode, errEntry);
        persistCache();
        deps.onNodeUpdate(nodeCode, { ...errEntry });
        return { ...errEntry };
      }
      const okEntry: NodeExitCountryEntry = {
        status: 'ok',
        countryCode,
        ...(data.ip ? { ip: String(data.ip).trim() } : {}),
        checkedAt: Date.now(),
        loading: false,
      };
      entries.set(nodeCode, okEntry);
      persistCache();
      deps.onNodeUpdate(nodeCode, { ...okEntry });
      return { ...okEntry };
    } catch (err: any) {
      if (gen !== generation || !isActive()) {
        const cur = entries.get(nodeCode);
        return cur ? { ...cur } : { status: 'idle' };
      }
      if ((nodeSeqs.get(nodeCode) || 0) !== seq) {
        const cur = entries.get(nodeCode);
        return cur ? { ...cur } : { status: 'idle' };
      }
      const errEntry: NodeExitCountryEntry = {
        status: 'error',
        error: err?.message || String(err || ''),
        loading: false,
      };
      entries.set(nodeCode, errEntry);
      persistCache();
      deps.onNodeUpdate(nodeCode, { ...errEntry });
      return { ...errEntry };
    } finally {
      activeCount = Math.max(0, activeCount - 1);
      const cur = inFlight.get(nodeCode);
      if (cur && cur.seq === seq) {
        inFlight.delete(nodeCode);
      }
      if (gen === generation && isActive()) {
        drainQueue();
      }
    }
  };

  function drainQueue() {
    if (!isActive()) return;
    while (activeCount < concurrency && queue.length > 0) {
      const next = queue.shift()!;
      const gen = generation;
      const promise = runCheck(next.nodeCode, next.refresh, next.seq, gen);
      inFlight.set(next.nodeCode, {
        refresh: next.refresh,
        seq: next.seq,
        promise,
      });
      if (next.waiters.length > 0) {
        void promise.then((entry) => {
          next.waiters.forEach((resolve) => resolve(entry));
        });
      }
    }
  }

  const getEntry = (nodeCode: string): NodeExitCountryEntry | undefined => {
    const code = String(nodeCode || '').trim();
    if (!code) return undefined;
    const entry = entries.get(code);
    if (!entry) return undefined;
    if (entry.status === 'ok' && !entry.loading && isExpired(entry)) {
      entries.delete(code);
      return undefined;
    }
    return { ...entry };
  };

  const ensureNodes = (nodeCodes: string[]) => {
    if (!isActive()) return;
    const seen = new Set<string>();
    let enqueued = false;
    for (const raw of nodeCodes || []) {
      const code = String(raw || '').trim();
      if (!code || seen.has(code) || serviceNodeCodes.has(code.toLowerCase())) {
        continue;
      }
      seen.add(code);
      if (inFlight.has(code)) continue;
      if (queue.some((q) => q.nodeCode === code)) continue;
      const existing = entries.get(code);
      if (existing) {
        if (existing.status === 'loading' || existing.loading) continue;
        if (existing.status === 'error') continue;
        if (existing.status === 'ok' && !isExpired(existing)) continue;
      }
      const seq = (nodeSeqs.get(code) || 0) + 1;
      nodeSeqs.set(code, seq);
      const loadingEntry: NodeExitCountryEntry = {
        status: 'loading',
        loading: true,
      };
      entries.set(code, loadingEntry);
      deps.onNodeUpdate(code, { ...loadingEntry });
      queue.push({ nodeCode: code, refresh: false, seq, waiters: [] });
      enqueued = true;
    }
    if (enqueued) {
      drainQueue();
    }
  };

  const refreshNode = (nodeCode: string): Promise<NodeExitCountryEntry> => {
    const code = String(nodeCode || '').trim();
    if (!code) {
      return Promise.resolve({ status: 'error', error: 'Invalid node' });
    }
    if (!isActive()) {
      const cur = entries.get(code);
      return Promise.resolve(cur ? { ...cur } : { status: 'idle' });
    }
    const existingInFlight = inFlight.get(code);
    if (existingInFlight && existingInFlight.refresh) {
      return existingInFlight.promise;
    }
    const existingQueuedIdx = queue.findIndex((q) => q.nodeCode === code);
    if (existingQueuedIdx !== -1 && queue[existingQueuedIdx].refresh) {
      return new Promise<NodeExitCountryEntry>((resolve) => {
        queue[existingQueuedIdx].waiters.push(resolve);
      });
    }
    if (existingQueuedIdx !== -1) {
      queue.splice(existingQueuedIdx, 1);
    }

    const seq = (nodeSeqs.get(code) || 0) + 1;
    nodeSeqs.set(code, seq);

    const existing = entries.get(code);
    const loadingEntry: NodeExitCountryEntry =
      existing && existing.status === 'ok' && existing.countryCode
        ? {
            ...existing,
            loading: true,
          }
        : {
            status: 'loading',
            loading: true,
          };
    entries.set(code, loadingEntry);
    deps.onNodeUpdate(code, { ...loadingEntry });

    return new Promise<NodeExitCountryEntry>((resolve) => {
      queue.unshift({
        nodeCode: code,
        refresh: true,
        seq,
        waiters: [resolve],
      });
      drainQueue();
    });
  };

  const reset = () => {
    generation += 1;
    const pending = queue.splice(0, queue.length);
    for (const item of pending) {
      const current = entries.get(item.nodeCode);
      const fallback: NodeExitCountryEntry = current
        ? { ...current, loading: false }
        : { status: 'idle' };
      item.waiters.forEach((resolve) => resolve(fallback));
    }
    inFlight.clear();
    for (const [code, entry] of entries.entries()) {
      if (entry.status === 'loading') {
        entries.delete(code);
      } else if (entry.loading) {
        entries.set(code, { ...entry, loading: false });
      }
    }
    persistCache();
  };

  return {
    getEntry,
    ensureNodes,
    refreshNode,
    reset,
  };
}
