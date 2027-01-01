import type { RequestOptions } from './types';

export class AuthRequiredError extends Error {
  readonly status = 401;

  constructor(message = 'Authentication required') {
    super(message);
    this.name = 'AuthRequiredError';
  }
}

export class ApiError extends Error {
  readonly status: number;
  readonly payload?: unknown;

  constructor(message: string, status: number, payload?: unknown) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.payload = payload;
  }
}

type UnauthorizedListener = () => void;

const AUTH_EXEMPT_PATHS = ['/api/login', '/login', '/api/auth/status'];

class ApiClient {
  private readonly unauthorizedListeners = new Set<UnauthorizedListener>();
  private unauthorizedNotified = false;
  private sessionToken = '';

  setSessionToken(tok?: string): void {
    this.sessionToken = tok?.trim() || '';
  }

  onUnauthorized(listener: UnauthorizedListener): () => void {
    this.unauthorizedListeners.add(listener);
    return () => {
      this.unauthorizedListeners.delete(listener);
    };
  }

  resetUnauthorizedNotice(): void {
    this.unauthorizedNotified = false;
  }

  private notifyUnauthorized(): void {
    if (this.unauthorizedNotified) return;
    this.unauthorizedNotified = true;
    for (const listener of this.unauthorizedListeners) {
      try {
        listener();
      } catch {
        // Isolate listener failures so other subscribers still run.
      }
    }
  }

  private isAuthExempt(path: string): boolean {
    const clean = path.split('?')[0];
    return AUTH_EXEMPT_PATHS.includes(clean);
  }

  private async request(
    method: string,
    path: string,
    body: unknown,
    opts?: RequestOptions,
  ): Promise<Response> {
    const headers: Record<string, string> = { ...(opts?.headers ?? {}) };
    if (this.sessionToken && !headers.Authorization) {
      headers.Authorization = `Bearer ${this.sessionToken}`;
    }
    const init: RequestInit = {
      method,
      credentials: 'same-origin',
      cache: opts?.cache ?? 'no-store',
      headers,
    };

    if (body !== undefined) {
      if (typeof body === 'string' || body instanceof FormData) init.body = body;
      else {
        headers['Content-Type'] ??= 'application/json';
        init.body = JSON.stringify(body);
      }
    }

    let timeoutId: ReturnType<typeof setTimeout> | null = null;
    let controller: AbortController | null = null;
    let abortRelay: (() => void) | null = null;

    if (opts?.timeoutMs && opts.timeoutMs > 0) {
      controller = new AbortController();
      if (opts.signal) {
        if (opts.signal.aborted) {
          controller.abort();
        } else {
          abortRelay = () => controller?.abort();
          opts.signal.addEventListener('abort', abortRelay, { once: true });
        }
      }
      timeoutId = setTimeout(() => controller?.abort(), opts.timeoutMs);
      init.signal = controller.signal;
    } else if (opts?.signal) {
      init.signal = opts.signal;
    }

    try {
      const response = await fetch(path, init);
      if (response.status === 401) {
        if (this.isAuthExempt(path)) {
          return response;
        }
        this.sessionToken = '';
        if (!opts?.skipUnauthorizedNotify) {
          this.notifyUnauthorized();
        }
        throw new AuthRequiredError();
      }
      if (response.ok) {
        this.unauthorizedNotified = false;
      }
      return response;
    } finally {
      if (timeoutId !== null) clearTimeout(timeoutId);
      if (abortRelay && opts?.signal) {
        opts.signal.removeEventListener('abort', abortRelay);
      }
    }
  }

  private async parseJsonOrThrow<T>(response: Response): Promise<T> {
    const text = await response.text();
    let payload: unknown = undefined;
    if (text.length > 0) {
      try {
        payload = JSON.parse(text);
      } catch {
        payload = text;
      }
    }
    if (!response.ok) {
      const message = extractErrorMessage(payload, response.status);
      throw new ApiError(message, response.status, payload);
    }
    return payload as T;
  }

  private async jsonReq<T>(m: string, p: string, b?: unknown, o?: RequestOptions): Promise<T> {
    return this.parseJsonOrThrow<T>(await this.request(m, p, b, o));
  }

  get<T>(p: string, o?: RequestOptions): Promise<T> {
    return this.jsonReq<T>('GET', p, undefined, o);
  }

  post<T>(p: string, b?: unknown, o?: RequestOptions): Promise<T> {
    return this.jsonReq<T>('POST', p, b, o);
  }

  put<T>(p: string, b?: unknown, o?: RequestOptions): Promise<T> {
    return this.jsonReq<T>('PUT', p, b, o);
  }

  delete<T>(p: string, o?: RequestOptions): Promise<T> {
    return this.jsonReq<T>('DELETE', p, undefined, o);
  }

  async getText(path: string, opts?: RequestOptions): Promise<string> {
    const res = await this.request('GET', path, undefined, opts);
    const text = await res.text();
    if (!res.ok) {
      throw new ApiError(
        extractErrorMessage(text, res.status),
        res.status,
        text,
      );
    }
    return text;
  }
}

const HTML_ERROR_RE = /<(?:!doctype|html|head|body)\b/i;

function sanitizeErrorText(raw: string, status?: number): string {
  const trimmed = raw.trim();
  if (!trimmed) return status ? `HTTP ${status}` : '';
  if (HTML_ERROR_RE.test(trimmed)) {
    return status
      ? `HTTP ${status}: non-JSON error response`
      : 'Non-JSON HTML error response';
  }
  const compact = trimmed.replace(/\s+/g, ' ');
  return compact.length > 160 ? `${compact.slice(0, 157)}...` : compact;
}

function extractErrorMessage(payload: unknown, status: number): string {
  const rec = payload && typeof payload === 'object' ? (payload as Record<string, unknown>) : null;
  const raw =
    typeof rec?.error === 'string' && rec.error.trim()
      ? rec.error
      : typeof rec?.message === 'string' && rec.message.trim()
        ? rec.message
        : typeof payload === 'string' && payload.trim()
          ? payload
          : '';
  return raw ? sanitizeErrorText(raw, status) : `HTTP ${status}`;
}

export const apiClient = new ApiClient();
