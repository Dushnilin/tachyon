import { describe, expect, it } from 'vitest';
import { resolvePinnedTargetVersionForAction } from '../notifications';

describe('resolvePinnedTargetVersionForAction (#746)', () => {
  it('pins latest_tag on install even when targetVersion is absent on button', () => {
    const pinned = resolvePinnedTargetVersionForAction(
      { component: 'tachyon', action: 'install' },
      { latest_version: '2.0.1', latest_tag: 'v2.0.1' },
      '2.0.1',
    );
    expect(pinned).toBe('v2.0.1');
  });

  it('falls back to latest_version / expectedLatestVersion when latest_tag is absent', () => {
    const pinned = resolvePinnedTargetVersionForAction(
      { component: 'tachyon-core', action: 'install' },
      { latest_version: '0.7.4' },
      '0.7.4',
    );
    expect(pinned).toBe('0.7.4');
  });

  it('prefers explicit button.targetVersion for install_version and ignores for check/reinstall', () => {
    expect(
      resolvePinnedTargetVersionForAction(
        {
          component: 'tachyon',
          action: 'install_version',
          targetVersion: 'v2.0.0',
        },
        { latest_version: '2.0.1', latest_tag: 'v2.0.1' },
        '2.0.1',
      ),
    ).toBe('v2.0.0');

    expect(
      resolvePinnedTargetVersionForAction(
        { component: 'tachyon', action: 'reinstall' },
        { latest_version: '2.0.1', latest_tag: 'v2.0.1' },
        '2.0.1',
      ),
    ).toBeUndefined();
  });
});
