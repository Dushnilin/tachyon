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

const loaderCache = new Map<ScreenLoader, ScreenComponent>();
const CHUNK_RELOAD_TS_KEY = 'tachyon_chunk_reload_ts';
const CHUNK_RELOAD_WINDOW_MS = 15_000;

function isChunkLoadError(err: unknown): boolean {
  const msg = err instanceof Error ? err.message : String(err ?? '');
  return /Failed to fetch dynamically imported module|Importing a module script failed|Loading chunk/i.test(
    msg,
  );
}

export function lazyScreen(loader: ScreenLoader): ScreenComponent {
  return function LazyScreenWrapper(props: ScreenProps) {
    const [Comp, setComp] = useState<ScreenComponent | null>(
      () => loaderCache.get(loader) ?? null,
    );
    const [failed, setFailed] = useState(false);
    const [attempt, setAttempt] = useState(0);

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
        .catch((err) => {
          if (!active) return;
          if (isChunkLoadError(err) && typeof sessionStorage !== 'undefined') {
            try {
              const raw = sessionStorage.getItem(CHUNK_RELOAD_TS_KEY);
              const prevTs = raw ? Number(raw) : 0;
              const now = Date.now();
              if (
                !Number.isFinite(prevTs) ||
                prevTs <= 0 ||
                now - prevTs >= CHUNK_RELOAD_WINDOW_MS
              ) {
                sessionStorage.setItem(CHUNK_RELOAD_TS_KEY, String(now));
                window.location.reload();
                return;
              }
            } catch {
              // Ignore sessionStorage errors and show fallback UI.
            }
          }
          setFailed(true);
        });
      return () => {
        active = false;
      };
    }, [attempt]);

    if (failed) {
      return (
        <div class="card ty-stack" role="alert">
          <div class="card-title" style={{ marginBottom: 0 }}>
            {tr('Не удалось загрузить экран', 'Failed to load screen')}
          </div>
          <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
            {props.navKey}
          </p>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <button
              type="button"
              class="btn btn-sm"
              onClick={() => setAttempt((n) => n + 1)}
            >
              {tr('Повторить', 'Retry')}
            </button>
            <button
              type="button"
              class="btn btn-sm btn-primary"
              onClick={() => window.location.reload()}
            >
              {tr('Обновить страницу', 'Reload page')}
            </button>
          </div>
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
  telegram: () => import('../features/settings/TelegramView'),
  /* @tachyon-full-only:end */
  local_devices: () => import('../features/clients/LocalDevicesView'),
  diagnostic: () => import('../features/analytics/diagnostic/DiagnosticView'),
  monitoring: () => import('../features/analytics/monitoring/MonitoringView'),
  'settings:navigation': () => import('../features/settings/SettingsTabView'),
  'settings:dns': () => import('../features/settings/SettingsTabView'),
  'settings:network': () => import('../features/settings/SettingsTabView'),
  'settings:services': () => import('../features/settings/SettingsTabView'),
  updates: () => import('../features/settings/UpdatesView'),
  'settings:updates': () => import('../features/settings/SettingsTabView'),
  'settings:ai': () => import('../features/settings/SettingsTabView'),
  'settings:advanced': () => import('../features/settings/SettingsTabView'),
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
