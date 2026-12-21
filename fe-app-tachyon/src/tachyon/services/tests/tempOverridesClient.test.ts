import { beforeEach, describe, expect, it, vi } from 'vitest';

const { execMock } = vi.hoisted(() => ({
  execMock: vi.fn(),
}));

vi.mock('../../../helpers', async () => {
  const actual =
    await vi.importActual<typeof import('../../../helpers')>(
      '../../../helpers',
    );
  return {
    ...actual,
    executeShellCommand: execMock,
  };
});

import { store } from '../store.service';
import {
  FULL_EDITION_CAPABILITIES,
  LIGHT_EDITION_CAPABILITIES,
} from '../../helpers/edition';
import {
  clearTempOverride,
  fetchTempOverrides,
  formatRemainingTtl,
  isTempOverridesSupported,
  setTempOverride,
} from '../tempOverridesClient';

describe('tempOverridesClient', () => {
  beforeEach(() => {
    execMock.mockReset();
    store.reset(['diagnosticsSystemInfo']);
    store.set({
      diagnosticsSystemInfo: {
        ...store.get().diagnosticsSystemInfo,
        tachyon_edition: 'full',
        edition_capabilities: FULL_EDITION_CAPABILITIES,
      },
    });
    (globalThis as Record<string, unknown>).document = {
      documentElement: { lang: 'en' },
    };
  });

  it('formats remaining TTL in compact tabular units for RU and EN', () => {
    expect(formatRemainingTtl(42)).toBe('42 s');
    expect(formatRemainingTtl(900)).toBe('15 m');
    expect(formatRemainingTtl(3600)).toBe('1 h');
    expect(formatRemainingTtl(5400)).toBe('1h 30m');

    (globalThis as Record<string, unknown>).document = {
      documentElement: { lang: 'ru' },
    };
    expect(formatRemainingTtl(900)).toBe('15 мин');
    expect(formatRemainingTtl(5400)).toBe('1ч 30м');
  });

  it('fetches, sets, and clears temporary overrides over clash_api CLI bridge in Full edition', async () => {
    expect(isTempOverridesSupported()).toBe(true);

    execMock.mockResolvedValueOnce({
      code: 0,
      stdout: JSON.stringify({
        success: true,
        overrides: [
          {
            section_id: 'main',
            target_tag: 'Node-JP',
            revert_tag: '',
            created_at: 1000,
            expires_at: 1900,
            remaining_secs: 900,
            ttl_secs: 900,
            reason: 'ui',
          },
        ],
      }),
      stderr: '',
    });

    const list = await fetchTempOverrides();
    expect(list).toHaveLength(1);
    expect(list[0].target_tag).toBe('Node-JP');
    expect(execMock).toHaveBeenCalledWith({
      command: '/usr/bin/tachyon',
      args: ['clash_api', 'get_temp_overrides'],
      timeout: 5000,
    });

    execMock.mockResolvedValueOnce({
      code: 0,
      stdout: JSON.stringify({
        success: true,
        override: {
          section_id: 'main',
          target_tag: 'Node-US',
          revert_tag: 'Node-DE',
          created_at: 1000,
          expires_at: 2800,
          remaining_secs: 1800,
          ttl_secs: 1800,
          reason: 'ui',
        },
      }),
      stderr: '',
    });

    const setRes = await setTempOverride('main', 'Node-US', 1800, 'ui');
    expect(setRes.ok).toBe(true);
    expect(setRes.override?.revert_tag).toBe('Node-DE');
    expect(execMock).toHaveBeenLastCalledWith({
      command: '/usr/bin/tachyon',
      args: ['clash_api', 'set_temp_override', 'main', 'Node-US', '1800', 'ui'],
      timeout: 8000,
    });

    execMock.mockResolvedValueOnce({
      code: 0,
      stdout: JSON.stringify({
        success: true,
        reverted: true,
        restored_tag: 'Node-DE',
      }),
      stderr: '',
    });

    const clrRes = await clearTempOverride('main');
    expect(clrRes.ok).toBe(true);
    expect(clrRes.reverted).toBe(true);
    expect(clrRes.restored_tag).toBe('Node-DE');
  });

  it('returns clear error when kill-switch or validation rejects temporary override', async () => {
    execMock.mockResolvedValueOnce({
      code: 1,
      stdout: JSON.stringify({
        success: false,
        error: 'kill_switch_veto: temporary direct override is forbidden',
      }),
      stderr: '',
    });

    const res = await setTempOverride('main', 'direct', 300);
    expect(res.ok).toBe(false);
    expect(res.error).toContain('kill_switch_veto');
  });

  it('disables CLI calls cleanly when Light edition / monitoring_full is absent', async () => {
    store.set({
      diagnosticsSystemInfo: {
        ...store.get().diagnosticsSystemInfo,
        tachyon_edition: 'light',
        edition_capabilities: LIGHT_EDITION_CAPABILITIES,
      },
    });

    expect(isTempOverridesSupported()).toBe(false);
    expect(await fetchTempOverrides()).toEqual([]);

    const setRes = await setTempOverride('main', 'Node-US', 300);
    expect(setRes.ok).toBe(false);
    expect(setRes.error).toContain('Full');

    const clrRes = await clearTempOverride('main');
    expect(clrRes.ok).toBe(false);
    expect(clrRes.error).toContain('Full');

    expect(execMock).not.toHaveBeenCalled();
  });
});
