import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.hoisted(() => {
  (globalThis as unknown as Record<string, unknown>)._ = (s: string) => s;
});

vi.mock('../../../helpers/i18n', () => ({
  tr: (ru: string, en: string) => en || ru,
}));

vi.mock('../../../../helpers/showToast', () => ({
  showToast: vi.fn(),
}));

const applyQuickFixMock = vi.fn();
vi.mock('../../../methods', () => ({
  TachyonShellMethods: {
    applyQuickFix: (...args: unknown[]) => applyQuickFixMock(...args),
  },
}));

import {
  executeQuickFix,
  formatFixLabel,
  parseQuickFixResponse,
} from '../quickFixClient';

describe('quickFixClient', () => {
  beforeEach(() => {
    applyQuickFixMock.mockReset();
  });

  it('treats outer success=true with inner data.ok=false as failure', () => {
    const parsed = parseQuickFixResponse(
      {
        success: true,
        data: { ok: false, success: false, message: 'permission denied' },
      },
      'fix_dnsmasq',
    );
    expect(parsed.ok).toBe(false);
    expect(parsed.message).toBe('permission denied');
  });

  it('marks rolled_back=true as not ok', () => {
    const parsed = parseQuickFixResponse(
      {
        success: true,
        data: {
          ok: true,
          rolled_back: true,
          message: 'reverted after regression',
          before_findings: 1,
          after_findings: 2,
        },
      },
      'fix_bootstrap_dns',
    );
    expect(parsed.ok).toBe(false);
    expect(parsed.rolledBack).toBe(true);
    expect(parsed.beforeFindings).toBe(1);
    expect(parsed.afterFindings).toBe(2);
  });

  it('marks cooldown_blocked=true as not ok and preserves remaining secs', () => {
    const parsed = parseQuickFixResponse(
      {
        success: true,
        data: {
          ok: false,
          cooldown_blocked: true,
          cooldown_remaining_secs: 45,
          message: 'wait before retry',
        },
      },
      'restart_core',
    );
    expect(parsed.ok).toBe(false);
    expect(parsed.cooldownBlocked).toBe(true);
    expect(parsed.cooldownRemainingSecs).toBe(45);
  });

  it('formats parameterized fix labels with target argument', () => {
    expect(formatFixLabel('reset_outbound_pool:node-1')).toContain('node-1');
    expect(formatFixLabel('repair_warp_auto:warp-eu')).toContain('warp-eu');
  });

  it('passes force option through executeQuickFix', async () => {
    applyQuickFixMock.mockResolvedValue({
      success: true,
      data: {
        ok: true,
        message: 'done',
        before_findings: 2,
        after_findings: 1,
      },
    });
    const res = await executeQuickFix('restart_core', {
      force: true,
      silentToast: true,
    });
    expect(applyQuickFixMock).toHaveBeenCalledWith('restart_core', {
      force: true,
      dryRun: undefined,
      async: undefined,
    });
    expect(res.ok).toBe(true);
    expect(res.beforeFindings).toBe(2);
    expect(res.afterFindings).toBe(1);
  });
});
