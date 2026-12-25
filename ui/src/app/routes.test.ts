import { describe, expect, it } from 'vitest';
import { APP_ROUTES, resolveRouteFromPath } from './routes';

describe('APP_ROUTES', () => {
  it('includes all 15 routes in full edition without placeholders', () => {
    const ids = APP_ROUTES.map((r) => r.id);
    expect(ids).toEqual([
      'dashboard',
      'sections',
      'outbounds',
      'balancers',
      'conditions',
      'monitoring',
      'devices',
      'dns-speed-test',
      'wizard',
      'settings',
      'updates',
      'servers',
      'parental',
      'diagnostic',
      'studio',
    ]);
    for (const route of APP_ROUTES) {
      expect(route.load.toString()).not.toContain('PlaceholderPage');
    }
  });

  it('resolves root and legacy paths accurately', () => {
    expect(resolveRouteFromPath('/').id).toBe('dashboard');
    expect(resolveRouteFromPath('/servers').id).toBe('servers');
    expect(resolveRouteFromPath('/parental/').id).toBe('parental');
    expect(resolveRouteFromPath('/diagnostic').id).toBe('diagnostic');
    expect(resolveRouteFromPath('/studio').id).toBe('studio');
    expect(resolveRouteFromPath('/v2/servers').id).toBe('servers');
    expect(resolveRouteFromPath('/tachyon/section').id).toBe('sections');
    expect(resolveRouteFromPath('/cgi-bin/luci/admin/services/tachyon/local_devices').id).toBe('devices');
    expect(resolveRouteFromPath('/tachyon/dns_speed_test').id).toBe('dns-speed-test');
    expect(resolveRouteFromPath('/tachyon/server').id).toBe('servers');
    expect(resolveRouteFromPath('/unknown').id).toBe('dashboard');
  });
});
