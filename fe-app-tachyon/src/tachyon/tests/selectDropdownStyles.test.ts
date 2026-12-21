import { describe, expect, it } from 'vitest';

import { GlobalStyles } from '../../styles';
import { styles as DashboardStyles } from '../tabs/dashboard/styles';
import { styles as UpdatesStyles } from '../tabs/updates/styles';

describe('select and dropdown responsive styles', () => {
  it('styles all native selects across workspace and modals without 36px max-height clamping', () => {
    expect(GlobalStyles).not.toContain('max-height: 36px !important;');
    for (const selector of [
      '.tachyon-workspace-body select:not([multiple]):not([size]):not(.tachyon-wa-select__native)',
      '#modal_overlay > .modal select:not([multiple]):not([size]):not(.tachyon-wa-select__native)',
      '.cbi-modal select:not([multiple]):not([size]):not(.tachyon-wa-select__native)',
      '.tachyon-theme-modal-overlay select:not([multiple]):not([size]):not(.tachyon-wa-select__native)',
    ]) {
      expect(GlobalStyles).toContain(selector);
    }
    expect(GlobalStyles).toContain('appearance: none !important;');
    expect(GlobalStyles).toContain('padding: 6px 32px 6px 10px !important;');
    expect(GlobalStyles).toContain(
      '.tachyon-workspace-body select.tachyon-clash-mode-select',
    );
    expect(GlobalStyles).toContain('min-height: 28px !important;');
  });

  it('defines mobile touch-safe select sizing and prevents modal auto-zoom', () => {
    expect(GlobalStyles).toContain('min-height: 40px !important;');
    expect(GlobalStyles).toContain('height: auto !important;');
    expect(GlobalStyles).toContain('max-height: none !important;');
    expect(GlobalStyles).toContain('min-height: 36px !important;');
    expect(GlobalStyles).toContain('#modal_overlay > .modal select,');
    expect(GlobalStyles).toContain('.cbi-modal select,');
    expect(GlobalStyles).toContain('.tachyon-theme-modal-overlay select');
    expect(GlobalStyles).toContain('font-size: max(16px, 1em) !important;');
    expect(GlobalStyles).toContain('min-height: 38px;');
  });

  it('uses auto height and chevron clearance in updates tab selects', () => {
    expect(UpdatesStyles).toContain('height: auto !important;');
    expect(UpdatesStyles).toContain('padding: 5px 30px 5px 10px !important;');
    expect(UpdatesStyles).toContain('padding: 8px 36px 8px 12px !important;');
  });

  it('keeps mobile dropdowns, popovers, and safe-update controls within the viewport', () => {
    expect(UpdatesStyles).toContain('.tachyon_updates-safe-settings__row');
    expect(UpdatesStyles).toContain('.tachyon_updates-safe-banner__actions');
    expect(UpdatesStyles).toContain('max-width: calc(100vw - 32px);');
    expect(UpdatesStyles).toContain('white-space: normal;');

    expect(GlobalStyles).toContain('.tachyon-lang-menu');
    expect(GlobalStyles).toContain('.tachyon-theme-menu');
    expect(GlobalStyles).toContain('max-width: calc(100vw - 24px);');

    expect(DashboardStyles).toContain(
      '.tachyon_dashboard-page__urltest-details__url-delays-trigger .tachyon_proto-popover',
    );
    expect(DashboardStyles).toContain('max-width: calc(100vw - 40px);');
  });
});
