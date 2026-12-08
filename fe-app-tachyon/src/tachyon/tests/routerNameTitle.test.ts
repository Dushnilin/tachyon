import { describe, expect, it } from 'vitest';
import {
  formatPanelDocumentTitle,
  resolveCustomRouterName,
} from '../helpers/routerNameTitle';

describe('routerNameTitle', () => {
  it('prefers settings router_name, falls back to sysInfo/telegram, ignores factory default', () => {
    expect(
      resolveCustomRouterName(null, 'OpenWrt Tachyon', 'OpenWrt Tachyon'),
    ).toBe('');
    expect(
      resolveCustomRouterName(
        { router_name: 'Office-GW' },
        '  Home-MT6000  ',
        'Dacha',
      ),
    ).toBe('Home-MT6000');
    expect(
      resolveCustomRouterName({ router_name: 'Office-GW' }, '', 'Dacha'),
    ).toBe('Office-GW');
    expect(resolveCustomRouterName(null, '', 'Dacha')).toBe('Dacha');
  });

  it('formats browser tab title when custom router name is set', () => {
    expect(formatPanelDocumentTitle('', 'Overview', 'Tachyon v2.0.2')).toBe(
      'Tachyon v2.0.2',
    );
    expect(
      formatPanelDocumentTitle('OpenWrt Tachyon', 'Overview', 'Tachyon'),
    ).toBe('Tachyon');
    expect(formatPanelDocumentTitle('Home MT6000', 'Overview', 'Tachyon')).toBe(
      'Home MT6000 · Overview — Tachyon',
    );
    expect(formatPanelDocumentTitle('Home MT6000', '', 'Tachyon')).toBe(
      'Home MT6000 — Tachyon',
    );
  });
});
