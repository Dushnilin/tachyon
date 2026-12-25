import { signal } from '@preact/signals';

export type AuthStatus = 'loading' | 'authenticated' | 'unauthenticated';
export type AuthMode = 'password' | 'userpass';

export interface AuthStatusResponse {
  auth_enabled?: boolean;
  authenticated?: boolean;
  mode?: string;
  auth_mode?: string;
  username?: string;
}

export interface BootstrapResponse {
  version?: string;
  tachyon_version?: string;
  core_version?: string;
  edition?: string;
  lang?: string;
  uptime_secs?: number;
  core_running?: boolean;
  sections_count?: number;
  sources_count?: number;
  tachyon_update_available?: boolean | number;
  tachyon_latest_version?: string;
  core_update_available?: boolean | number;
  core_latest_version?: string;
  settings?: Record<string, unknown>;
  routing_sections?: unknown[];
  outbound_sources?: unknown[];
  [key: string]: unknown;
}

export class ApiError extends Error {
  readonly status: number;
  readonly body: unknown;

  constructor(message: string, status: number, body: unknown = null) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.body = body;
  }
}

export const authStatus = signal<AuthStatus>('loading');
export const authMode = signal<AuthMode>('password');

export interface ApiFetchOptions {
  method?: 'GET' | 'POST' | 'PUT' | 'DELETE';
  body?: unknown;
  timeoutMs?: number;
  signal?: AbortSignal;
  skipAuthRedirect?: boolean;
}

function extractErrorMessage(body: unknown, status: number): string {
  if (body && typeof body === 'object') {
    const rec = body as Record<string, unknown>;
    const candidate = rec.error ?? rec.message ?? rec.detail;
    if (typeof candidate === 'string' && candidate.trim()) {
      return candidate.trim();
    }
  }
  if (typeof body === 'string' && body.trim()) {
    return body.trim();
  }
  return `HTTP ${status}`;
}

export async function apiFetch<T>(
  path: string,
  options: ApiFetchOptions = {},
): Promise<T> {
  const controller = new AbortController();
  const timeoutMs = options.timeoutMs ?? 15000;
  let timedOut = false;
  const timer = setTimeout(() => {
    timedOut = true;
    controller.abort();
  }, timeoutMs);

  const onExternalAbort = () => controller.abort();
  if (options.signal) {
    if (options.signal.aborted) {
      controller.abort();
    } else {
      options.signal.addEventListener('abort', onExternalAbort, { once: true });
    }
  }

  try {
    const headers: Record<string, string> = {
      Accept: 'application/json',
    };
    let payload: string | undefined;
    if (options.body !== undefined) {
      headers['Content-Type'] = 'application/json';
      payload = JSON.stringify(options.body);
    }
    const res = await fetch(path, {
      method: options.method ?? 'GET',
      credentials: 'same-origin',
      cache: 'no-store',
      headers,
      body: payload,
      signal: controller.signal,
    });

    if (res.status === 401 && !options.skipAuthRedirect) {
      authStatus.value = 'unauthenticated';
    }

    if (res.status === 204) {
      return undefined as T;
    }

    const rawText = await res.text();
    let parsed: unknown = null;
    if (rawText) {
      try {
        parsed = JSON.parse(rawText);
      } catch {
        parsed = rawText;
      }
    }

    if (!res.ok) {
      throw new ApiError(extractErrorMessage(parsed, res.status), res.status, parsed);
    }
    return parsed as T;
  } catch (err) {
    if (timedOut) {
      throw new ApiError(`Request timed out after ${timeoutMs}ms`, 408);
    }
    throw err;
  } finally {
    clearTimeout(timer);
    if (options.signal) {
      options.signal.removeEventListener('abort', onExternalAbort);
    }
  }
}

export async function getAuthStatus(): Promise<AuthStatusResponse> {
  const data = await apiFetch<AuthStatusResponse>('/api/auth/status', {
    skipAuthRedirect: true,
  });
  const mode = String(data.mode || data.auth_mode || 'password').toLowerCase();
  authMode.value = mode === 'userpass' ? 'userpass' : 'password';
  if (data.auth_enabled && !data.authenticated) {
    authStatus.value = 'unauthenticated';
  } else {
    authStatus.value = 'authenticated';
  }
  return data;
}

export async function login(credentials: {
  username?: string;
  password: string;
}): Promise<{ ok?: boolean; error?: string }> {
  const res = await apiFetch<{ ok?: boolean; error?: string }>('/api/login', {
    method: 'POST',
    body: credentials,
    skipAuthRedirect: true,
  });
  authStatus.value = 'authenticated';
  return res;
}

export async function logout(): Promise<void> {
  try {
    await apiFetch('/api/logout', { method: 'POST', skipAuthRedirect: true });
  } finally {
    authStatus.value = 'unauthenticated';
  }
}

export function getBootstrap(): Promise<BootstrapResponse> {
  return apiFetch<BootstrapResponse>('/api/bootstrap');
}

export function getStatus(): Promise<Record<string, unknown>> {
  return apiFetch<Record<string, unknown>>('/api/status');
}

export function getStore(): Promise<Record<string, unknown>> {
  return apiFetch<Record<string, unknown>>('/api/store');
}

export function saveUiPrefs(prefs: Record<string, unknown>): Promise<unknown> {
  return apiFetch('/api/ui/prefs', { method: 'POST', body: prefs });
}
