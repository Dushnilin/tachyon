import type { ComponentType } from 'preact';
import { useCallback, useEffect, useState } from 'preact/hooks';
import {
  authStatus,
  getAuthStatus,
  getBootstrap,
  type BootstrapResponse,
} from '../api/client';
import { ToastHost } from '../components/Toast';
import { t } from '../i18n';
import { AppShell } from './AppShell';
import { LoginScreen } from './LoginScreen';
import {
  resolveRouteFromPath,
  type RouteDef,
  type RouteId,
} from './routes';

export function App() {
  const [route, setRoute] = useState<RouteDef>(() =>
    resolveRouteFromPath(window.location.pathname),
  );
  const [bootstrap, setBootstrap] = useState<BootstrapResponse | null>(null);
  const [PageComp, setPageComp] = useState<ComponentType | null>(null);

  const loadBootstrap = useCallback(async () => {
    try {
      const data = await getBootstrap();
      setBootstrap(data);
    } catch {
      // Auth interceptor handles 401; page renders inline errors.
    }
  }, []);

  useEffect(() => {
    void getAuthStatus().catch(() => {
      authStatus.value = 'unauthenticated';
    });
  }, []);

  useEffect(() => {
    const onPop = () => setRoute(resolveRouteFromPath(window.location.pathname));
    window.addEventListener('popstate', onPop);
    return () => window.removeEventListener('popstate', onPop);
  }, []);

  useEffect(() => {
    if (authStatus.value === 'authenticated') {
      void loadBootstrap();
    }
  }, [authStatus.value, loadBootstrap]);

  useEffect(() => {
    if (authStatus.value !== 'authenticated') return;
    let cancelled = false;
    setPageComp(null);
    void route
      .load({ bootstrap, onRefresh: () => void loadBootstrap() })
      .then((Comp) => {
        if (!cancelled) setPageComp(() => Comp);
      });
    return () => {
      cancelled = true;
    };
  }, [route, bootstrap, authStatus.value, loadBootstrap]);

  const navigate = (id: RouteId) => {
    const nextPath = id === 'dashboard' ? '/v2/' : `/v2/${id}`;
    if (window.location.pathname !== nextPath) {
      window.history.pushState(null, '', nextPath);
    }
    setRoute(resolveRouteFromPath(nextPath));
  };

  return (
    <>
      {authStatus.value === 'loading' ? (
        <div
          style={{
            minHeight: '100vh',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            color: 'var(--ty-text-2)',
          }}
        >
          {t('app.loading')}
        </div>
      ) : authStatus.value === 'unauthenticated' ? (
        <LoginScreen onSuccess={() => void loadBootstrap()} />
      ) : (
        <AppShell
          activeRoute={route}
          bootstrap={bootstrap}
          onNavigate={navigate}
        >
          {PageComp ? (
            <PageComp />
          ) : (
            <div style={{ color: 'var(--ty-text-2)' }}>{t('app.loading')}</div>
          )}
        </AppShell>
      )}
      <ToastHost />
    </>
  );
}
