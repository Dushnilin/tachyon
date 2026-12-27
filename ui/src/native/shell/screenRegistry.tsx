import type { ComponentChildren, ComponentType } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { tr } from '../i18n';
import { getNavItem, type NavKey } from './navConfig';

export interface ScreenProps {
  navKey: NavKey;
  openWizard?: () => void;
}

export type ScreenComponent = ComponentType<ScreenProps>;
export type ScreenLoader = () => Promise<{ default: ScreenComponent }>;

function ScreenSkeleton() {
  return (
    <div class="card ty-stack" role="status" aria-busy="true">
      <div class="ty-skeleton" style={{ height: '20px', width: '32%' }} />
      <div class="ty-skeleton" style={{ height: '14px', width: '58%' }} />
      <div class="ty-skeleton" style={{ height: '120px', width: '100%' }} />
    </div>
  );
}

function ScreenPlaceholder({ navKey }: ScreenProps) {
  const item = getNavItem(navKey);
  const title = item ? tr(item.labelRu, item.labelEn) : navKey;
  const subtitle = item ? tr(item.subtitleRu, item.subtitleEn) : '';
  return (
    <section class="card ty-stack" data-screen-placeholder={navKey}>
      <div class="card-title" style={{ marginBottom: 0 }}>
        {title}
      </div>
      {subtitle && (
        <p class="ty-muted" style={{ margin: 0, fontSize: '13px' }}>
          {subtitle}
        </p>
      )}
    </section>
  );
}

function createPlaceholderLoader(navKey: NavKey): ScreenLoader {
  return async () => ({
    default: (props: ScreenProps) => (
      <ScreenPlaceholder navKey={props.navKey ?? navKey} />
    ),
  });
}

const loaderCache = new Map<ScreenLoader, ScreenComponent>();

export function lazyScreen(loader: ScreenLoader): ScreenComponent {
  return function LazyScreenWrapper(props: ScreenProps) {
    const [Comp, setComp] = useState<ScreenComponent | null>(
      () => loaderCache.get(loader) ?? null,
    );
    const [failed, setFailed] = useState(false);

    useEffect(() => {
      const cached = loaderCache.get(loader);
      if (cached) {
        setComp(() => cached);
        return;
      }
      let active = true;
      setFailed(false);
      loader()
        .then((mod) => {
          loaderCache.set(loader, mod.default);
          if (active) setComp(() => mod.default);
        })
        .catch(() => {
          if (active) setFailed(true);
        });
      return () => {
        active = false;
      };
    }, []);

    if (failed) {
      return (
        <div class="card ty-stack" role="alert">
          <div class="card-title" style={{ marginBottom: 0 }}>
            {tr('Не удалось загрузить экран', 'Failed to load screen')}
          </div>
          <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
            {props.navKey}
          </p>
        </div>
      );
    }

    if (!Comp) return <ScreenSkeleton />;
    return <Comp {...props} />;
  };
}

export const ScreenRegistry: Partial<Record<NavKey, ScreenLoader>> = {
  dashboard: () => import('../features/dashboard/DashboardView'),
  'section:sections': () => import('../features/routes/SectionsView'),
  'section:outbounds': () => import('../features/routes/OutboundsView'),
  'section:conditions': () => import('../features/routes/ConditionsView'),
  'section:balancers': () => import('../features/routes/BalancersView'),
  /* @tachyon-full-only:start */
  profile: () => import('../features/clients/ProfilesView'),
  schedule: () => import('../features/clients/SchedulesView'),
  guest_mode: () => import('../features/clients/GuestModeView'),
  server: () => import('../features/clients/ServersView'),
  telegram: createPlaceholderLoader('telegram'),
  /* @tachyon-full-only:end */
  diagnostic: () => import('../features/analytics/diagnostic/DiagnosticView'),
  monitoring: () => import('../features/analytics/monitoring/MonitoringView'),
  'settings:navigation': createPlaceholderLoader('settings:navigation'),
  'settings:dns': createPlaceholderLoader('settings:dns'),
  'settings:network': createPlaceholderLoader('settings:network'),
  'settings:services': createPlaceholderLoader('settings:services'),
  updates: createPlaceholderLoader('updates'),
  'settings:updates': createPlaceholderLoader('settings:updates'),
  'settings:ai': createPlaceholderLoader('settings:ai'),
  'settings:advanced': createPlaceholderLoader('settings:advanced'),
};

const wrappedScreens = new Map<NavKey, ScreenComponent>();

function getWrappedScreen(navKey: NavKey): ScreenComponent {
  const existing = wrappedScreens.get(navKey);
  if (existing) return existing;
  const loader = ScreenRegistry[navKey];
  const comp: ScreenComponent = loader
    ? lazyScreen(loader)
    : (props: ScreenProps) => <ScreenPlaceholder navKey={props.navKey} />;
  wrappedScreens.set(navKey, comp);
  return comp;
}

export function renderActiveScreen(
  navKey: NavKey,
  opts?: { openWizard?: () => void },
): ComponentChildren {
  const Comp = getWrappedScreen(navKey);
  return <Comp navKey={navKey} openWizard={opts?.openWizard} />;
}
