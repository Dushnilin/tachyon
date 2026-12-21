/// <reference types="vite/client" />
import { describe, expect, it } from 'vitest';
import sectionSource from '../../views/section.ts?raw';
import settingsSource from '../../views/settings.ts?raw';

describe('section scenario overrides loading (#848)', () => {
  it('renders mode_overrides_json rows even before box is connected to DOM and refreshes cache on save', () => {
    const start = sectionSource.indexOf('let cachedRoutingProfilesOverview');
    expect(start).toBeGreaterThan(-1);
    const end = sectionSource.indexOf('const useInlineRulesetOption', start);
    expect(end).toBeGreaterThan(start);
    const block = sectionSource.slice(start, end);

    // Regression guard: LuCI inserts the widget element after renderWidget() returns,
    // so guarding renderRows() behind `box.isConnected` dropped microtask renders and
    // left "Загрузка сценариев…" stuck forever.
    expect(block).not.toContain('if (box.isConnected)');
    expect(block).toContain('renderRows(cachedRoutingProfilesOverview)');
    expect(block).toContain('tachyon:routing-profiles-changed');
    expect(settingsSource).toContain('tachyon:routing-profiles-changed');
  });
});
