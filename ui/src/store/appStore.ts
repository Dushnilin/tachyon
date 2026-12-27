import { useEffect, useState } from 'preact/hooks';
import { AuthRequiredError, apiClient } from '../api/client';
import { endpoints } from '../api/endpoints';
import type {
  BootstrapPayload,
  Edition,
  EditionCapabilities,
  PanelMeta,
  StatusPayload,
  StoreSnapshot,
  UiMode,
  UiPrefs,
} from '../api/types';

export interface AppState {
  meta: PanelMeta | null;
  bootstrap: BootstrapPayload | null;
  store: StoreSnapshot | null;
  status: StatusPayload | null;
  edition: Edition;
  capabilities: EditionCapabilities;
  authRequired: boolean;
  activeNav: string;
  uiMode: UiMode;
  uiPrefs: UiPrefs;
  loading: boolean;
  error: string | null;
}

type Listener = () => void;

function defaultEdition(): Edition {
  if (typeof __TACHYON_EDITION__ !== 'undefined' && __TACHYON_EDITION__ === 'light') {
    return 'light';
  }
  return 'full';
}

function shallowEqual(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (
    typeof a !== 'object' ||
    typeof b !== 'object' ||
    a === null ||
    b === null
  ) {
    return false;
  }
  if (Array.isArray(a) || Array.isArray(b)) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) {
      return false;
    }
    for (let i = 0; i < a.length; i++) {
      if (!Object.is(a[i], b[i])) return false;
    }
    return true;
  }
  const objA = a as Record<string, unknown>;
  const objB = b as Record<string, unknown>;
  const keysA = Object.keys(objA);
  const keysB = Object.keys(objB);
  if (keysA.length !== keysB.length) return false;
  for (const key of keysA) {
    if (!Object.prototype.hasOwnProperty.call(objB, key)) return false;
    if (!Object.is(objA[key], objB[key])) return false;
  }
  return true;
}

const initialState: AppState = {
  meta: null,
  bootstrap: null,
  store: null,
  status: null,
  edition: defaultEdition(),
  capabilities: {},
  authRequired: false,
  activeNav: 'dashboard',
  uiMode: 'simple',
  uiPrefs: {},
  loading: false,
  error: null,
};

let state: AppState = { ...initialState };
const listeners = new Set<Listener>();

function emit(): void {
  for (const listener of listeners) {
    listener();
  }
}

export function getState(): AppState {
  return state;
}

export function setState(
  patch: Partial<AppState> | ((prev: AppState) => Partial<AppState>),
): void {
  const partial = typeof patch === 'function' ? patch(state) : patch;
  let changed = false;
  const next: AppState = { ...state };
  for (const key of Object.keys(partial) as Array<keyof AppState>) {
    if (!Object.is(state[key], partial[key])) {
      (next as unknown as Record<string, unknown>)[key] = partial[key];
      changed = true;
    }
  }
  if (!changed) return;
  state = next;
  emit();
}

export function subscribe(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useAppSelector<T>(
  selector: (s: AppState) => T,
  equalityFn: (a: T, b: T) => boolean = shallowEqual,
): T {
  const [selected, setSelected] = useState<T>(() => selector(state));
  useEffect(() => {
    const check = () => {
      const next = selector(state);
      setSelected((prev) => (equalityFn(prev, next) ? prev : next));
    };
    check();
    return subscribe(check);
  }, [selector, equalityFn]);
  return selected;
}

export async function refreshBootstrap(): Promise<BootstrapPayload | null> {
  setState({ loading: true, error: null });
  try {
    const data = await endpoints.bootstrap.get();
    const prefs = data.ui_prefs ?? {};
    const uiMode: UiMode =
      prefs.ui_mode === 'advanced' ? 'advanced' : 'simple';
    const edition: Edition =
      data.edition === 'light' || data.edition === 'full'
        ? data.edition
        : state.edition;
    setState({
      bootstrap: data,
      store: data.store ?? state.store,
      edition,
      capabilities: data.edition_capabilities ?? state.capabilities,
      uiPrefs: prefs,
      uiMode,
      authRequired: false,
      loading: false,
      error: null,
    });
    return data;
  } catch (err) {
    if (err instanceof AuthRequiredError) {
      setState({ authRequired: true, loading: false, error: null });
      return null;
    }
    const message = err instanceof Error ? err.message : 'Bootstrap failed';
    setState({ loading: false, error: message });
    return null;
  }
}

export async function refreshStatus(): Promise<StatusPayload | null> {
  try {
    const data = await endpoints.core.status();
    setState({ status: data, authRequired: false });
    return data;
  } catch (err) {
    if (err instanceof AuthRequiredError) {
      setState({ authRequired: true });
    }
    return null;
  }
}

export function isFullFeatureAvailable(capability?: string): boolean {
  /* @tachyon-full-only:start */
  if (state.edition === 'full') {
    if (!capability) return true;
    const capVal = state.capabilities[capability];
    return capVal === undefined ? true : Boolean(capVal);
  }
  /* @tachyon-full-only:end */
  return false;
}

apiClient.onUnauthorized(() => {
  setState({ authRequired: true, loading: false });
});

export const appStore = {
  getState,
  setState,
  subscribe,
  refreshBootstrap,
  refreshStatus,
  isFullFeatureAvailable,
};
