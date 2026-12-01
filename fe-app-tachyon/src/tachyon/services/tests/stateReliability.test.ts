import { afterEach, describe, expect, it, vi } from 'vitest';
import { createBaseApiRequest } from '../../api';
import {
  ConfigHistoryRollbackResponse,
  isRollbackWrittenReloadFailure,
} from '../../configHistoryModal';

describe('FE-FIX-STATE-01 reliability contracts', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('extracts structured JSON error details from non-OK responses', async () => {
    (globalThis as { _?: (s: string) => string })._ = (s: string) => s;
    const res = await createBaseApiRequest(
      async () =>
        ({
          ok: false,
          status: 500,
          statusText: 'Internal Server Error',
          text: async () => JSON.stringify({ error: 'core reload failed' }),
        }) as unknown as Response,
    );

    expect(res).toEqual({ success: false, message: 'core reload failed' });
  });

  it('handles 204 No Content without throwing JSON parse error', async () => {
    const res = await createBaseApiRequest(
      async () =>
        ({
          ok: true,
          status: 204,
          statusText: 'No Content',
        }) as unknown as Response,
    );

    expect(res.success).toBe(true);
  });

  it('matches merged #590 rollback API responses without unsafe casts', () => {
    const reloadFailed500: ConfigHistoryRollbackResponse = {
      ok: false,
      success: false,
      reload_ok: false,
      restored_id: 'snap-1',
      lkg: false,
      error:
        'Откат сохранён, но применение конфигурации ядром завершилось с ошибкой',
    };
    expect(isRollbackWrittenReloadFailure(reloadFailed500)).toBe(true);

    expect(
      isRollbackWrittenReloadFailure({
        ok: true,
        success: true,
        reload_ok: true,
        restored_id: 'snap-1',
        lkg: false,
      }),
    ).toBe(false);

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
