import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { logout, type BootstrapResponse } from '../api/client';
import { Badge } from '../components/Badge';
import { Button } from '../components/Button';
import { Input, Select } from '../components/Controls';
import { Icon, TachyonMark } from '../components/Icon';
import { Modal } from '../components/Modal';
import { locale, setLocale, t } from '../i18n';
import { privacyMode, togglePrivacyMode } from '../state/privacy';
import { BUILTIN_THEMES } from '../theme/catalog';
import { setThemeId, themeId } from '../theme/manager';
import { APP_ROUTES, type RouteDef, type RouteId } from './routes';
import styles from './AppShell.module.css';

const UI_MODE_KEY = 'tachyon_ui_mode_v1';
const SIDEBAR_COLLAPSED_KEY = 'tachyon_sidebar_collapsed_v1';

function readPref(key: string, fallback: string): string {
  try {
    return (
      (typeof localStorage !== 'undefined' && localStorage.getItem(key)) ||
      fallback
    );
  } catch {
    return fallback;
  }
}

function writePref(key: string, value: string): void {
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(key, value);
    }
  } catch {
    // Ignore storage errors.
  }
}

function collectUpdateLabels(b: BootstrapResponse | null): string[] {
  if (!b) return [];
  const items: string[] = [];
  if (
    (b.tachyon_update_available === true || b.tachyon_update_available === 1) &&
    b.tachyon_latest_version
  ) {
    items.push(`Tachyon ${b.tachyon_latest_version}`);
  }
  if (
    (b.core_update_available === true || b.core_update_available === 1) &&
    b.core_latest_version
  ) {
    items.push(`Core ${b.core_latest_version}`);
  }
  return items;
}

export function AppShell({
  activeRoute,
  bootstrap,
  onNavigate,
  children,
}: {
  activeRoute: RouteDef;
  bootstrap: BootstrapResponse | null;
  onNavigate: (id: RouteId) => void;
  children: ComponentChildren;
}) {
  const [uiMode, setUiMode] = useState<'simple' | 'advanced'>(() =>
    readPref(UI_MODE_KEY, 'advanced') === 'simple' ? 'simple' : 'advanced',
  );
  const [collapsed, setCollapsed] = useState(
    () => readPref(SIDEBAR_COLLAPSED_KEY, '0') === '1',
  );
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [paletteQuery, setPaletteQuery] = useState('');

  useEffect(() => {
    const onKeyDown = (ev: KeyboardEvent) => {
      if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === 'k') {
        ev.preventDefault();
        setPaletteOpen((v) => !v);
        setPaletteQuery('');
      } else if (ev.altKey && ev.key.toLowerCase() === 'p') {
        ev.preventDefault();
        togglePrivacyMode();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  const visibleRoutes = APP_ROUTES.filter(
    (r) => uiMode === 'advanced' || !r.advancedOnly,
  );
  const paletteRoutes = APP_ROUTES.filter((r) =>
    t(r.labelKey).toLowerCase().includes(paletteQuery.trim().toLowerCase()),
  );
  const updateItems = collectUpdateLabels(bootstrap);

  const toggleUiMode = () => {
    const next = uiMode === 'simple' ? 'advanced' : 'simple';
    setUiMode(next);
    writePref(UI_MODE_KEY, next);
  };

  const toggleCollapsed = () => {
    const next = !collapsed;
    setCollapsed(next);
    writePref(SIDEBAR_COLLAPSED_KEY, next ? '1' : '0');
  };

  return (
    <div class={styles.layout}>
      <aside class={`${styles.sidebar} ${collapsed ? styles.collapsed : ''}`}>
        <div class={styles.brandRow}>
          <TachyonMark size={22} />
          {!collapsed && (
            <div class={styles.brandText}>
              <span class={styles.brandName}>{t('app.title')}</span>
              <Badge tone="neutral">
                {__TACHYON_EDITION__ === 'full'
                  ? t('app.edition.full')
                  : t('app.edition.light')}
              </Badge>
            </div>
          )}
        </div>

        <nav class={styles.nav} aria-label={t('app.title')}>
          {visibleRoutes.map((route) => {
            const isActive = route.id === activeRoute.id;
            return (
              <button
                key={route.id}
                type="button"
                class={`${styles.navItem} ${isActive ? styles.navActive : ''}`}
                title={t(route.labelKey)}
                onClick={() => onNavigate(route.id)}
              >
                <Icon name={route.icon} />
                {!collapsed && <span>{t(route.labelKey)}</span>}
              </button>
            );
          })}
        </nav>

        <div class={styles.sidebarFooter}>
          <button
            type="button"
            class={styles.navItem}
            onClick={toggleCollapsed}
            title={collapsed ? t('app.expand') : t('app.collapse')}
          >
            <Icon name="menu" />
            {!collapsed && (
              <span>{collapsed ? t('app.expand') : t('app.collapse')}</span>
            )}
          </button>
          <a class={styles.navItem} href="/">
            <Icon name="logout" />
            {!collapsed && <span>{t('app.legacyUi')}</span>}
          </a>
        </div>
      </aside>

      <div class={styles.mainCol}>
        <header class={styles.topbar}>
          <Button
            size="sm"
            variant="ghost"
            onClick={() => {
              setPaletteOpen(true);
              setPaletteQuery('');
            }}
          >
            <Icon name="search" size={14} />
            <span>{t('app.search')}</span>
          </Button>

          <div class={styles.topbarRight}>
            <Button size="sm" variant="ghost" onClick={toggleUiMode}>
              {uiMode === 'simple'
                ? t('app.mode.simple')
                : t('app.mode.advanced')}
            </Button>
            <Button
              size="sm"
              variant={privacyMode.value ? 'primary' : 'ghost'}
              onClick={togglePrivacyMode}
              title={
                privacyMode.value ? t('app.privacy.on') : t('app.privacy.off')
              }
            >
              <Icon name="shield" size={14} />
              <span>Alt+P</span>
            </Button>
            <Select
              class={styles.compactSelect}
              aria-label={t('app.theme')}
              value={themeId.value}
              onChange={(ev) =>
                setThemeId((ev.target as HTMLSelectElement).value)
              }
            >
              {BUILTIN_THEMES.map((th) => (
                <option key={th.id} value={th.id}>
                  {th.name}
                </option>
              ))}
            </Select>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setLocale(locale.value === 'ru' ? 'en' : 'ru')}
            >
              {locale.value.toUpperCase()}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => void logout()}>
              <Icon name="logout" size={14} />
            </Button>
          </div>
        </header>

        {updateItems.length > 0 && (
          <div class={styles.updateBanner}>
            <span>{t('update.banner', { items: updateItems.join(', ') })}</span>
            <Button size="sm" onClick={() => onNavigate('updates')}>
              {t('update.open')}
            </Button>
          </div>
        )}

        <main class={styles.content}>{children}</main>
      </div>

      <Modal
        open={paletteOpen}
        title={t('app.search')}
        onClose={() => setPaletteOpen(false)}
        maxWidth={440}
      >
        <div class={styles.paletteWrap}>
          <Input
            type="text"
            autoFocus
            value={paletteQuery}
            placeholder={t('palette.placeholder')}
            onInput={(ev) =>
              setPaletteQuery((ev.target as HTMLInputElement).value)
            }
          />
          <div class={styles.paletteList}>
            {paletteRoutes.length === 0 ? (
              <div class={styles.paletteEmpty}>{t('palette.empty')}</div>
            ) : (
              paletteRoutes.map((route) => (
                <button
                  key={route.id}
                  type="button"
                  class={styles.paletteItem}
                  onClick={() => {
                    onNavigate(route.id);
                    setPaletteOpen(false);
                  }}
                >
                  <Icon name={route.icon} size={15} />
                  <span>{t(route.labelKey)}</span>
                </button>
              ))
            )}
          </div>
        </div>
      </Modal>
    </div>
  );
}
