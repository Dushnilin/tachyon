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
    const init: RequestInit = {
      method,
      credentials: 'same-origin',
      cache: opts?.cache ?? 'no-store',
      headers,
    };

    if (body !== undefined) {
      if (typeof body === 'string' || body instanceof FormData) {
        init.body = body;
      } else {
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

  async get<T>(path: string, opts?: RequestOptions): Promise<T> {
    const res = await this.request('GET', path, undefined, opts);
    return this.parseJsonOrThrow<T>(res);
  }

  async post<T>(
    path: string,
    body?: unknown,
    opts?: RequestOptions,
  ): Promise<T> {
    const res = await this.request('POST', path, body, opts);
    return this.parseJsonOrThrow<T>(res);
  }

  async put<T>(
    path: string,
    body?: unknown,
    opts?: RequestOptions,
  ): Promise<T> {
    const res = await this.request('PUT', path, body, opts);
    return this.parseJsonOrThrow<T>(res);
  }

  async delete<T>(path: string, opts?: RequestOptions): Promise<T> {
    const res = await this.request('DELETE', path, undefined, opts);
    return this.parseJsonOrThrow<T>(res);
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
  if (payload && typeof payload === 'object') {
    const record = payload as Record<string, unknown>;
    if (typeof record.error === 'string' && record.error.trim()) {
      return sanitizeErrorText(record.error, status);
    }
    if (typeof record.message === 'string' && record.message.trim()) {
      return sanitizeErrorText(record.message, status);
    }
  }
  if (typeof payload === 'string' && payload.trim()) {
    return sanitizeErrorText(payload, status);
  }
  return `HTTP ${status}`;
}

export const apiClient = new ApiClient();
