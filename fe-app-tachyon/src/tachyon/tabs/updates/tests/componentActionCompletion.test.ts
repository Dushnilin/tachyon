import { describe, expect, it } from 'vitest';

import {
  isNoOpInstallResult,
  shouldApplyCompletedComponentActionResult,
} from '../componentActionCompletion';

describe('shouldApplyCompletedComponentActionResult', () => {
  it('does not restore completed check results that were already handled before reload', () => {
    expect(
      shouldApplyCompletedComponentActionResult(
        { action: 'check_update' },
        false,
      ),
    ).toBe(false);
  });

  it('applies completed check results when this UI still owns the pending notification', () => {
    expect(
      shouldApplyCompletedComponentActionResult(
        { action: 'check_update' },
        true,
      ),
    ).toBe(true);
  });

  it('always applies completed mutating actions because they reflect real system state', () => {
    expect(
      shouldApplyCompletedComponentActionResult({ action: 'install' }, false),
    ).toBe(true);
    expect(
      shouldApplyCompletedComponentActionResult({ action: 'remove' }, false),
    ).toBe(true);
  });
});

describe('isNoOpInstallResult', () => {
  it('treats install with changed=false or changed=0 as no-op', () => {
    expect(isNoOpInstallResult({ action: 'install', changed: false })).toBe(
      true,
    );
    expect(
      isNoOpInstallResult({
        action: 'install',
        changed: 0 as unknown as boolean,
      }),
    ).toBe(true);
  });

  it('treats actual updates and reinstall as real changes', () => {
    expect(isNoOpInstallResult({ action: 'install', changed: true })).toBe(
      false,
    );
    expect(
      isNoOpInstallResult({
        action: 'install',
        changed: 1 as unknown as boolean,
      }),
    ).toBe(false);
    expect(isNoOpInstallResult({ action: 'reinstall', changed: false })).toBe(
      false,
    );
  });
});
