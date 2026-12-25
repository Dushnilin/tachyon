import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError, apiFetch, authStatus } from './client';

describe('apiFetch', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
    authStatus.value = 'authenticated';
  });

  it('parses JSON response on 200 OK', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        new Response(JSON.stringify({ ok: true, version: '2.0.5' }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        }),
      ),
    );
    const data = await apiFetch<{ ok: boolean; version: string }>('/api/status');
    expect(data).toEqual({ ok: true, version: '2.0.5' });
  });

  it('switches authStatus to unauthenticated on HTTP 401', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        new Response(JSON.stringify({ error: 'unauthorized' }), {
          status: 401,
        }),
      ),
    );
    await expect(apiFetch('/api/bootstrap')).rejects.toBeInstanceOf(ApiError);
    expect(authStatus.value).toBe('unauthenticated');
  });

  it('extracts structured error message on server failure', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        new Response(JSON.stringify({ error: 'gateway limit reached' }), {
          status: 400,
        }),
      ),
    );
    await expect(apiFetch('/api/store')).rejects.toThrow('gateway limit reached');
  });

  it('aborts and throws 408 on timeout', async () => {
    vi.useFakeTimers();
    vi.stubGlobal(
      'fetch',
      vi.fn((_url, init) => {
        return new Promise<Response>((_resolve, reject) => {
          init?.signal?.addEventListener('abort', () => {
            reject(new DOMException('Aborted', 'AbortError'));
          });
        });
      }),
    );
    const promise = apiFetch('/api/status', { timeoutMs: 200 });
    const assertion = expect(promise).rejects.toMatchObject({ status: 408 });
    await vi.advanceTimersByTimeAsync(250);
    await assertion;
  });
});
