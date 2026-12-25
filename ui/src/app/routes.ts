import type { ComponentType } from 'preact';
import type { BootstrapResponse } from '../api/client';
import type { IconName } from '../components/Icon';
import type { TranslationKey } from '../i18n';

export type RouteId =
  | 'dashboard'
  | 'sections'
  | 'outbounds'
  | 'balancers'
  | 'conditions'
  | 'monitoring'
  | 'devices'
  | 'dns-speed-test'
  | 'settings'
  | 'wizard'
  | 'updates'
  | 'servers'
  | 'parental'
  | 'diagnostic'
  | 'studio';

export interface RouteDef {
  id: RouteId;
  labelKey: TranslationKey;
  icon: IconName;
  advancedOnly?: boolean;
  fullOnly?: boolean;
  load: (props: {
    bootstrap: BootstrapResponse | null;
    onRefresh: () => void;
  }) => Promise<ComponentType>;
}

const BASE_ROUTES: RouteDef[] = [
  {
    id: 'dashboard',
    labelKey: 'nav.dashboard',
    icon: 'dashboard',
    load: async (props) => {
      const mod = await import('../pages/DashboardPage');
      return () =>
        mod.DashboardPage({
          bootstrap: props.bootstrap,
          onRefresh: props.onRefresh,
        });
    },
  },
  {
    id: 'sections',
    labelKey: 'nav.sections',
    icon: 'sections',
    load: async () => {
      const mod = await import('../pages/sections/SectionsPage');
      return mod.SectionsPage;
    },
  },
  {
    id: 'outbounds',
    labelKey: 'nav.outbounds',
    icon: 'outbounds',
    load: async () => {
      const mod = await import('../pages/outbounds/OutboundsPage');
      return mod.OutboundsPage;
    },
  },
  {
    id: 'balancers',
    labelKey: 'nav.balancers',
    icon: 'balancers',
    advancedOnly: true,
    load: async () => {
      const mod = await import('../pages/balancers/BalancersPage');
      return mod.BalancersPage;
    },
  },
  {
    id: 'conditions',
    labelKey: 'nav.conditions',
    icon: 'conditions',
    advancedOnly: true,
    load: async () => {
      const mod = await import('../pages/conditions/ConditionsPage');
      return mod.ConditionsPage;
    },
  },
  {
    id: 'monitoring',
    labelKey: 'nav.monitoring',
    icon: 'monitoring',
    load: async () => {
      const mod = await import('../pages/monitoring/MonitoringPage');
      return mod.MonitoringPage;
    },
  },
  {
    id: 'devices',
    labelKey: 'nav.devices',
    icon: 'devices',
    load: async () => {
      const mod = await import('../pages/devices/DevicesPage');
      return mod.DevicesPage;
    },
  },
  {
    id: 'dns-speed-test',
    labelKey: 'nav.dnsSpeedTest',
    icon: 'dns',
    advancedOnly: true,
    load: async () => {
      const mod = await import('../pages/dns/DnsSpeedTestPage');
      return mod.DnsSpeedTestPage;
    },
  },
  {
    id: 'wizard',
    labelKey: 'nav.wizard',
    icon: 'wizard',
    load: async () => {
      const mod = await import('../pages/wizard/WizardPage');
      return mod.WizardPage;
    },
  },
  {
    id: 'settings',
    labelKey: 'nav.settings',
    icon: 'settings',
    load: async () => {
      const mod = await import('../pages/settings/SettingsPage');
      return mod.SettingsPage;
    },
  },
  {
    id: 'updates',
    labelKey: 'nav.updates',
    icon: 'updates',
    load: async () => {
      const mod = await import('../pages/updates/UpdatesPage');
      return mod.UpdatesPage;
    },
  },
];

const FULL_ONLY_ROUTES: RouteDef[] =
  __TACHYON_EDITION__ === 'full'
    ? [
        {
          id: 'servers',
          labelKey: 'nav.servers',
          icon: 'servers',
          fullOnly: true,
          load: async () => {
            const mod = await import('../pages/servers/ServersPage');
            return mod.ServersPage;
          },
        },
        {
          id: 'parental',
          labelKey: 'nav.parental',
          icon: 'parental',
          fullOnly: true,
          load: async () => {
            const mod = await import('../pages/parental/ParentalPage');
            return mod.ParentalPage;
          },
        },
        {
          id: 'diagnostic',
          labelKey: 'nav.diagnostic',
          icon: 'diagnostic',
          fullOnly: true,
          load: async () => {
            const mod = await import('../pages/diagnostic/DiagnosticPage');
            return mod.DiagnosticPage;
          },
        },
        {
          id: 'studio',
          labelKey: 'nav.studio',
          icon: 'studio',
          fullOnly: true,
          advancedOnly: true,
          load: async () => {
            const mod = await import('../pages/studio/StudioDeckPage');
            return mod.StudioDeckPage;
          },
        },
      ]
    : [];

export const APP_ROUTES: readonly RouteDef[] = [
  ...BASE_ROUTES,
  ...FULL_ONLY_ROUTES,
];

const LEGACY_ROUTE_ALIASES: Record<string, RouteId> = {
  section: 'sections',
  local_devices: 'devices',
  dns_speed_test: 'dns-speed-test',
  server: 'servers',
};

export function resolveRouteFromPath(pathname: string): RouteDef {
  const clean = pathname
    .replace(/^\/cgi-bin\/luci\/admin\/services\/tachyon\/?/, '')
    .replace(/^\/admin\/services\/tachyon\/?/, '')
    .replace(/^\/tachyon\/?/, '')
    .replace(/^\/v2\/?/, '')
    .replace(/^\/+/, '')
    .replace(/\/+$/, '')
    .toLowerCase();
  const normalized = LEGACY_ROUTE_ALIASES[clean] || clean;
  const matched = APP_ROUTES.find((r) => r.id === normalized);
  return matched || APP_ROUTES[0];
}
