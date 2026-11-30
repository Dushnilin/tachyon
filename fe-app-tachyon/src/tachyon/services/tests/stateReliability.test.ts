import { afterEach, describe, expect, it, vi } from 'vitest';
import { createBaseApiRequest } from '../../api';
import { isRollbackWrittenReloadFailure } from '../../configHistoryModal';

describe('FE-FIX-STATE-01 reliability contracts', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('extracts structured JSON error details from non-OK responses', async () => {
    (globalThis as { _?: (s: string) => string })._ = (s: string) => s;
    const res = await createBaseApiRequest(async () => ({
      ok: false,
      status: 500,
      statusText: 'Internal Server Error',
      text: async () => JSON.stringify({ error: 'core reload failed' }),
    } as unknown as Response));

    expect(res).toEqual({ success: false, message: 'core reload failed' });
  });

  it('handles 204 No Content without throwing JSON parse error', async () => {
    const res = await createBaseApiRequest(async () => ({
      ok: true,
      status: 204,
      statusText: 'No Content',
    } as unknown as Response));

    expect(res.success).toBe(true);
  });

  it('treats FIX-API-01 HTTP 500 { ok: false, reload_ok: false } rollback response as rollback written', () => {
    const fixApi01Response = {
      ok: false,
      success: false,
      reload_ok: false,
      restored_id: 'snap-1',
      error: 'core reload failed',
    };
    expect(isRollbackWrittenReloadFailure(fixApi01Response)).toBe(true);
    expect(
      isRollbackWrittenReloadFailure({
        ok: true,
        rollback_written: true,
        reload_ok: false,
      }),
    ).toBe(true);
    expect(
      isRollbackWrittenReloadFailure({
        ok: false,
        success: false,
        error: 'snapshot not found',
      }),
    ).toBe(false);
  });
});
