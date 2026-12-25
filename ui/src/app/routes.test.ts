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

  it('resolves full-only paths accurately', () => {
    expect(resolveRouteFromPath('/v2/servers').id).toBe('servers');
    expect(resolveRouteFromPath('/v2/parental/').id).toBe('parental');
    expect(resolveRouteFromPath('/v2/diagnostic').id).toBe('diagnostic');
    expect(resolveRouteFromPath('/v2/studio').id).toBe('studio');
    expect(resolveRouteFromPath('/v2/unknown').id).toBe('dashboard');
  });
});
