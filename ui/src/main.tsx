import { render } from 'preact';
import './styles/tokens.css';
import './styles/components.css';
import './styles/shell.css';
import './styles/dashboard.css';
import { apiClient } from './api/client';
import { endpoints } from './api/endpoints';
import type { Lang } from './api/types';
import { LoginScreen } from './components/LoginScreen';
import { ModalHost } from './components/Modal';
import { ToastHost } from './components/ToastHost';
import { initI18n, useLang } from './i18n';
import { AppShell } from './shell/AppShell';
import { appStore, useAppSelector } from './store/appStore';
import { draftStore } from './store/draftStore';
import { closeAllModals } from './store/modalStore';
import { applyThemeConfig, loadThemeConfig } from './theme/engine';

function App() {
  useLang();
  const authRequired = useAppSelector((s) => s.authRequired);

  return (
    <>
      {authRequired ? <LoginScreen /> : <AppShell />}
      <ModalHost />
      <ToastHost />
    </>
  );
}

export async function bootstrap(mountTarget?: HTMLElement | null): Promise<void> {
  applyThemeConfig(loadThemeConfig());

  apiClient.onUnauthorized(() => {
    closeAllModals();
    appStore.setState({ authRequired: true, loading: false });
  });

  const [authRes, metaRes] = await Promise.allSettled([
    endpoints.auth.status(),
    endpoints.meta.get(),
  ]);

  const auth = authRes.status === 'fulfilled' ? authRes.value : null;
  const meta = metaRes.status === 'fulfilled' ? metaRes.value : null;

  const metaLang: Lang | undefined =
    meta?.lang && meta.lang.toLowerCase().startsWith('en')
      ? 'en'
      : meta?.lang && meta.lang.toLowerCase().startsWith('ru')
        ? 'ru'
        : undefined;

  await initI18n(metaLang);

  const authEnabled = Boolean(auth?.auth_enabled ?? meta?.auth_enabled);
  const authenticated = !authEnabled || Boolean(auth?.authenticated);

  appStore.setState({
    meta: meta
      ? {
          ...meta,
          auth_enabled: authEnabled,
        }
      : { auth_enabled: authEnabled },
    edition: meta?.edition ?? appStore.getState().edition,
    capabilities: meta?.edition_capabilities ?? appStore.getState().capabilities,
    authRequired: !authenticated,
  });

  if (authenticated) {
    await appStore.refreshBootstrap();
    draftStore.initBaseline(appStore.getState().store);
    await appStore.refreshStatus();
  }

  const rootEl =
    mountTarget ??
    document.getElementById('view') ??
    document.getElementById('app');
  if (rootEl) {
    render(<App />, rootEl);
  }
}

if (typeof document !== 'undefined') {
  const autoRoot =
    document.getElementById('view') ?? document.getElementById('app');
  if (autoRoot) {
    void bootstrap(autoRoot);
  }
}
