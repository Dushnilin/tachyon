import { describe, expect, it } from 'vitest';
import { isTabVisibleInUci, syncSubTabMenuVisibility } from '../tabVisibility';

function uciMap(
  values: Record<string, string>,
): (option: string) => string | undefined {
  return (option) => values[option];
}

describe('isTabVisibleInUci', () => {
  it('shows the server tab when the plural option is on and the legacy one is off', () => {
    const get = uciMap({ show_tab_servers: '1', show_tab_server: '0' });
    expect(isTabVisibleInUci('server', get)).toBe(true);
  });

  it('hides the server tab when the plural option is off, even if legacy is on', () => {
    const get = uciMap({ show_tab_servers: '0', show_tab_server: '1' });
    expect(isTabVisibleInUci('server', get)).toBe(false);
  });

  it('falls back to the legacy singular option when the plural one is unset', () => {
    expect(isTabVisibleInUci('server', uciMap({ show_tab_server: '0' }))).toBe(
      false,
    );
    expect(isTabVisibleInUci('server', uciMap({ show_tab_server: '1' }))).toBe(
      true,
    );
  });

  it('shows tabs by default when no options are set', () => {
    expect(isTabVisibleInUci('server', uciMap({}))).toBe(true);
    expect(isTabVisibleInUci('profile', uciMap({}))).toBe(true);
    expect(isTabVisibleInUci('schedule', uciMap({}))).toBe(true);
    expect(isTabVisibleInUci('monitoring', uciMap({}))).toBe(true);
  });

  it('applies the same plural precedence to profile and schedule', () => {
    expect(
      isTabVisibleInUci(
        'profile',
        uciMap({ show_tab_profiles: '1', show_tab_profile: '0' }),
      ),
    ).toBe(true);
    expect(
      isTabVisibleInUci(
        'schedule',
        uciMap({ show_tab_parental: '1', show_tab_schedule: '0' }),
      ),
    ).toBe(true);
    expect(
      isTabVisibleInUci(
        'profile',
        uciMap({ show_tab_profiles: '0', show_tab_profile: '1' }),
      ),
    ).toBe(false);
    expect(
      isTabVisibleInUci(
        'schedule',
        uciMap({ show_tab_parental: '0', show_tab_schedule: '1' }),
      ),
    ).toBe(false);
  });

  it('keeps navigation and generic tabs on their own options', () => {
    expect(isTabVisibleInUci('settings', uciMap({}))).toBe(true);
    expect(
      isTabVisibleInUci('monitoring', uciMap({ show_tab_monitoring: '0' })),
    ).toBe(false);
    expect(
      isTabVisibleInUci(
        'outbounds',
        uciMap({ show_tab_section: '0', show_tab_outbounds: '1' }),
      ),
    ).toBe(false);
    expect(
      isTabVisibleInUci('section', uciMap({ show_tab_sections: '0' })),
    ).toBe(false);
    expect(
      isTabVisibleInUci(
        'section',
        uciMap({ show_tab_section: '1', show_tab_sections: '0' }),
      ),
    ).toBe(true);
    expect(
      isTabVisibleInUci(
        'settings_advanced',
        uciMap({ show_tab_settings_advanced: '0' }),
      ),
    ).toBe(false);
    expect(
      isTabVisibleInUci('settings_ai', uciMap({ show_tab_settings_ai: '0' })),
    ).toBe(false);
  });
});

describe('syncSubTabMenuVisibility', () => {
  it('hides disabled subtabs and collapses the tab menu when <= 1 tab remains visible', () => {
    const makeLi = (attr: string, val: string) => ({
      style: { display: '' },
      getAttribute: (name: string) => (name === attr ? val : null),
    });
    const settingsTabs = [
      makeLi('data-tab', 'navigation'),
      makeLi('data-tab', 'dns'),
      makeLi('data-tab', 'network'),
    ];
    const settingsMenu = {
      style: { display: '' },
      querySelectorAll: () => settingsTabs,
    };
    const root = {
      querySelectorAll: (sel: string) =>
        sel === '.cbi-tabmenu' ? [settingsMenu] : [],
    };

    const hiddenCfg = uciMap({
      show_tab_settings_dns: '0',
      show_tab_settings_network: '0',
    });
    const visibleCount = syncSubTabMenuVisibility(
      root,
      '.cbi-tabmenu',
      ':scope > li[data-tab]',
      (li) => {
        const tab = li.getAttribute('data-tab') || '';
        return tab === 'navigation' ? 'settings' : `settings_${tab}`;
      },
      (key) => isTabVisibleInUci(key, hiddenCfg),
    );
    expect(visibleCount).toBe(1);
    expect(settingsTabs[0].style.display).toBe('');
    expect(settingsTabs[1].style.display).toBe('none');
    expect(settingsTabs[2].style.display).toBe('none');
    expect(settingsMenu.style.display).toBe('none');

    const partialCfg = uciMap({
      show_tab_settings_dns: '1',
      show_tab_settings_network: '0',
    });
    const visibleTwo = syncSubTabMenuVisibility(
      root,
      '.cbi-tabmenu',
      ':scope > li[data-tab]',
      (li) => {
        const tab = li.getAttribute('data-tab') || '';
        return tab === 'navigation' ? 'settings' : `settings_${tab}`;
      },
      (key) => isTabVisibleInUci(key, partialCfg),
    );
    expect(visibleTwo).toBe(2);
    expect(settingsTabs[1].style.display).toBe('');
    expect(settingsTabs[2].style.display).toBe('none');
    expect(settingsMenu.style.display).toBe('');
  });
});
