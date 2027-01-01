import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { endpoints } from '../api/endpoints';
import { getLang, initI18n, setLang } from '../i18n';
import { appStore } from '../store/appStore';
import { draftStore } from '../store/draftStore';
import { closeAllModals } from '../store/modalStore';
import { dismissToast, getToasts } from '../store/toastStore';
import { BUILTIN_THEMES } from '../theme/catalog';
import { ConfigHistoryModalContent } from '../components/ConfigHistoryModal';
import { LoginScreen } from '../components/LoginScreen';
import { ModalHost } from '../components/Modal';
import { ThemeModalContent, applyAndBroadcastTheme } from '../components/ThemeModal';
import { ThemePickerPanel } from '../components/ThemePickerPanel';
import { ToastHost } from '../components/ToastHost';
import { saveThemeConfig } from '../theme/engine';
import { HOLIDAY_MODE_STORAGE_KEY, setHolidayMode } from '../theme/holiday';
import { AppShell } from './AppShell';
import { NAV_GROUPS, NAV_ITEMS, isNavItemAllowed } from './navConfig';
import { lazyScreen } from './screenRegistry';

const mountedRoots: HTMLElement[] = [];

function mount(vnode: preact.ComponentChild): HTMLElement {
  const container = document.createElement('div');
  document.body.appendChild(container);
  mountedRoots.push(container);
  act(() => {
    render(vnode, container);
  });
  return container;
}

async function flushPromises(): Promise<void> {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
}

describe('native AppShell & chrome', () => {
  beforeEach(async () => {
    localStorage.clear();
    await initI18n('ru');
    closeAllModals();
    for (const toast of getToasts()) {
      dismissToast(toast.id);
    }
    draftStore.initBaseline({
      settings: { log_level: 'info' },
      telegram: {},
      guest_mode: {},
    });
    appStore.setState({
      meta: { version: '2.0.5-beta.9', auth_enabled: true, edition: 'full' },
      bootstrap: null,
      store: { settings: { log_level: 'info' }, telegram: {}, guest_mode: {} },
      status: { ok: true, running: true, core_running: true },
      edition: 'full',
      capabilities: {
        edition: 'full',
        parental: true,
        server_inbounds: true,
        tg_bot: true,
      },
      authRequired: false,
      activeNav: 'dashboard',
      uiMode: 'simple',
      uiPrefs: {},
      loading: false,
      error: null,
    });
    vi.spyOn(endpoints.prefs, 'save').mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.core, 'status').mockResolvedValue({
      ok: true,
      running: true,
      core_running: true,
    });
  });

  afterEach(() => {
    while (mountedRoots.length > 0) {
      const container = mountedRoots.pop();
      if (container) {
        act(() => {
          render(null, container);
        });
        container.remove();
      }
    }
    closeAllModals();
    for (const toast of getToasts()) {
      dismissToast(toast.id);
    }
    vi.restoreAllMocks();
    document.body.innerHTML = '';
  });

  it('defines 5 navigation groups and 21 screens including local_devices', () => {
    expect(NAV_GROUPS).toHaveLength(5);
    expect(NAV_ITEMS).toHaveLength(21);
    const localDev = NAV_ITEMS.find((i) => i.key === 'local_devices');
    expect(localDev).toBeDefined();
    expect(isNavItemAllowed(localDev!, 'full', { edition: 'full' })).toBe(true);
    expect(isNavItemAllowed(localDev!, 'light', { edition: 'light' })).toBe(true);
  });

  it('hides history badge when dirtyCount is 0 and expands button with .has-badge when dirty', () => {
    const root = mount(
      <>
        <AppShell />
        <ModalHost />
        <ToastHost />
      </>,
    );

    const historyBtn = root.querySelector('.tachyon-topbar__history-btn') as HTMLButtonElement;
    expect(historyBtn).not.toBeNull();
    expect(historyBtn.classList.contains('has-badge')).toBe(false);
    const badge = historyBtn.querySelector('.tachyon-history-btn__badge') as HTMLElement;
    expect(badge.classList.contains('is-hidden')).toBe(true);
    expect(badge.textContent).toBe('');

    act(() => {
      draftStore.setField('settings', 'log_level', 'debug');
    });

    expect(historyBtn.classList.contains('has-badge')).toBe(true);
    expect(badge.classList.contains('is-hidden')).toBe(false);
    expect(badge.textContent).toBe('1');
  });

  it('defaults sidebarPos to top, renders mobile toggle in top mode, and toggles top/left + mode + RU/EN', async () => {
    const root = mount(
      <>
        <AppShell />
        <ModalHost />
        <ToastHost />
      </>,
    );

    const layout = root.querySelector('.tachyon-shell-layout') as HTMLElement;
    expect(layout.getAttribute('data-sidebar-pos')).toBe('top');
    // Top mode omits Eco Mode button and renders verbatim 1600x900 background SVG
    expect(root.querySelector('.tachyon-topbar__eco-btn')).toBeNull();
    expect(root.querySelector('.tachyon-bg-layer svg')?.getAttribute('viewBox')).toBe(
      '0 0 1600 900',
    );
    // History icon uses clock + back arrow path
    expect(
      root.querySelector('.tachyon-topbar__history-btn svg path')?.getAttribute('d'),
    ).toBe('M3 12a9 9 0 1 0 3-6.7L3 8');

    const mobileHeader = root.querySelector('.tachyon-mobile-header') as HTMLElement;
    expect(mobileHeader).not.toBeNull();
    const mobileBtn = mobileHeader.querySelector(
      '.tachyon-mobile-menu-btn',
    ) as HTMLButtonElement;
    expect(mobileBtn).not.toBeNull();
    act(() => {
      mobileBtn.click();
    });
    expect(
      root.querySelector('.tachyon-sidebar')?.classList.contains('is-mobile-open'),
    ).toBe(true);
    // In top mode, opening the mobile drawer renders full expandable accordion submenus + group count badges.
    expect(root.querySelectorAll('.tachyon-sidebar__nav-count').length).toBe(4);
    const routingParentMobile = root.querySelector(
      '[data-nav-parent="routing"]',
    ) as HTMLButtonElement;
    expect(routingParentMobile).not.toBeNull();
    act(() => {
      routingParentMobile.click();
    });
    expect(root.querySelector('[data-nav-key="section:outbounds"]')).not.toBeNull();
    expect(root.querySelector('[data-nav-key="local_devices"]')).not.toBeNull();

    const advancedBtn = Array.from(
      root.querySelectorAll('.tachyon-mode-switcher__btn'),
    ).find((el) => el.textContent?.includes('Расширенный')) as HTMLButtonElement;
    expect(advancedBtn).toBeDefined();
    act(() => {
      advancedBtn.click();
    });
    expect(appStore.getState().uiMode).toBe('advanced');
    expect(document.documentElement.dataset.tachyonUiMode).toBe('advanced');
    expect(advancedBtn.classList.contains('is-active')).toBe(true);

    const posBtn = root.querySelector(
      '.tachyon-topbar__sidebar-pos-btn',
    ) as HTMLButtonElement;
    act(() => {
      posBtn.click();
    });
    expect(layout.getAttribute('data-sidebar-pos')).toBe('left');
    // Left mode shows Eco button, omits sidebar CTA, omits submenu icons, renders status footer
    expect(root.querySelector('.tachyon-topbar__eco-btn')).not.toBeNull();
    expect(root.querySelector('.tachyon-sidebar__cta-wrap')).toBeNull();
    expect(root.querySelector('.tachyon-sidebar__subitem svg')).toBeNull();
    const statusCard = root.querySelector('.tachyon-sidebar__footer .tachyon-sidebar__status-card');
    expect(statusCard).not.toBeNull();
    expect(statusCard?.textContent).toContain('Ядро: Tachyon Core');
    // Bg animation button renders 3 waves; disabling adds red diagonal line
    const bgBtn = root.querySelector('.tachyon-topbar__bg-anim-btn') as HTMLButtonElement;
    expect(bgBtn.querySelectorAll('path').length).toBe(3);
    act(() => {
      bgBtn.click();
    });
    expect(bgBtn.querySelector('line')?.getAttribute('stroke')).toBe('#ff453a');

    const langBtn = root.querySelector(
      '.tachyon-topbar__lang-btn',
    ) as HTMLButtonElement;
    expect(langBtn.textContent).toContain('RU');
    act(() => {
      langBtn.click();
    });
    const enOption = root.querySelector(
      '[data-lang-option="en"]',
    ) as HTMLButtonElement;
    expect(enOption).not.toBeNull();
    await act(async () => {
      enOption.click();
      await Promise.resolve();
    });
    expect(getLang()).toBe('en');
    expect(langBtn.textContent).toContain('EN');
    await setLang('ru');
  });

  it('hydrates sidebarPos, layoutWidth, sidebarCollapsed, uiMode from uiPrefs and activeNav from localStorage', () => {
    localStorage.setItem('tachyon_active_nav_v1', 'monitoring');
    appStore.setState({
      uiPrefs: {
        sidebar_pos: 'left',
        layout_width: 'full',
        sidebar_collapsed: true,
        ui_mode: 'advanced',
      },
    });

    const root = mount(
      <>
        <AppShell />
        <ModalHost />
        <ToastHost />
      </>,
    );

    const appRoot = root.querySelector('.tachyon-app-root') as HTMLElement;
    const layout = root.querySelector('.tachyon-shell-layout') as HTMLElement;
    expect(layout.getAttribute('data-sidebar-pos')).toBe('left');
    expect(layout.getAttribute('data-sidebar-collapsed')).toBe('true');
    expect(appRoot.getAttribute('data-layout-width')).toBe('full');
    expect(appStore.getState().uiMode).toBe('advanced');
    expect(appStore.getState().activeNav).toBe('monitoring');
  });

  it('expands collapsed left sidebar and navigates when clicking a parent menu group', () => {
    appStore.setState({
      uiPrefs: {
        sidebar_pos: 'left',
        sidebar_collapsed: true,
      },
    });

    const root = mount(
      <>
        <AppShell />
        <ModalHost />
        <ToastHost />
      </>,
    );

    const layout = root.querySelector('.tachyon-shell-layout') as HTMLElement;
    expect(layout.getAttribute('data-sidebar-collapsed')).toBe('true');

    const routingParent = Array.from(
      root.querySelectorAll('.tachyon-sidebar__nav-parent'),
    ).find((el) => el.textContent?.includes('Маршруты')) as HTMLButtonElement;
    expect(routingParent).toBeDefined();

    act(() => {
      routingParent.click();
    });

    expect(layout.getAttribute('data-sidebar-collapsed')).toBe('false');
    expect(appStore.getState().activeNav).toBe('section:sections');
  });

  it('highlights the scheduled day/night theme in ThemeModal and topbar pill', async () => {
    vi.useFakeTimers();
    try {
      // 02:00 local time -> night -> darkThemeId (dracula)
      vi.setSystemTime(new Date(2026, 5, 1, 2, 0, 0));
      await saveThemeConfig({
        mode: 'schedule',
        themeId: 'default-dark',
        lightThemeId: 'apple-light',
        darkThemeId: 'dracula',
        scheduleStart: '22:00',
        scheduleEnd: '07:00',
      });

      const root = mount(
        <>
          <AppShell />
          <ThemeModalContent />
          <ModalHost />
          <ToastHost />
        </>,
      );

      const draculaCard = root.querySelector(
        '[data-theme-card-id="dracula"]',
      ) as HTMLButtonElement;
      expect(draculaCard.classList.contains('is-active')).toBe(true);
      expect(
        root.querySelector('.tachyon-topbar__theme-btn')?.textContent,
      ).toContain('Dracula');
    } finally {
      vi.useRealTimers();
    }
  });

  it('opens CommandPalette on Ctrl+K, inline topbar theme dropdown, and ThemeModal with all 19 themes', async () => {
    const root = mount(
      <>
        <AppShell />
        <ModalHost />
        <ToastHost />
      </>,
    );

    act(() => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }),
      );
    });

    const cmdkBox = document.querySelector('.tachyon-cmdk-box');
    expect(cmdkBox).not.toBeNull();
    const cmdkInput = document.querySelector('.tachyon-cmdk-input') as HTMLInputElement;
    expect(cmdkInput).not.toBeNull();

    act(() => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
      );
    });
    expect(document.querySelector('.tachyon-cmdk-box')).toBeNull();

    const themeBtn = root.querySelector(
      '.tachyon-topbar__theme-btn',
    ) as HTMLButtonElement;
    expect(themeBtn).not.toBeNull();
    expect(themeBtn.classList.contains('tachyon-theme-trigger')).toBe(true);
    act(() => {
      themeBtn.click();
    });

    // Inline dropdown renders auto modes, all themes with swatch pairs, anim toggle, create & settings
    const dropdown = root.querySelector('.tachyon-theme-menu') as HTMLElement;
    expect(dropdown).not.toBeNull();
    expect(dropdown.querySelectorAll('[data-theme-auto-mode]').length).toBe(2);
    expect(dropdown.querySelectorAll('[data-theme-id]').length).toBe(BUILTIN_THEMES.length);
    expect(dropdown.querySelector('.tachyon-theme-menu__swatch-pair')).not.toBeNull();
    expect(dropdown.querySelector('[data-theme-menu-anim]')).not.toBeNull();
    expect(dropdown.querySelector('[data-theme-menu-create]')).not.toBeNull();

    const settingsBtn = dropdown.querySelector('[data-theme-menu-settings]') as HTMLButtonElement;
    expect(settingsBtn).not.toBeNull();
    act(() => {
      settingsBtn.click();
    });
    for (let i = 0; i < 40 && document.querySelectorAll('[data-theme-card-id]').length < 19; i++) {
      await act(async () => {
        await new Promise((r) => setTimeout(r, 15));
      });
    }
    await flushPromises();

    const themeCards = document.querySelectorAll('[data-theme-card-id]');
    expect(themeCards.length).toBe(BUILTIN_THEMES.length);
    expect(themeCards.length).toBe(19);
  });

  it('hides profile, schedule, guest_mode, server, and telegram in light edition', () => {
    appStore.setState({
      edition: 'light',
      uiPrefs: { sidebar_pos: 'left' },
      capabilities: {
        edition: 'light',
        parental: false,
        server_inbounds: false,
        tg_bot: false,
      },
    });

    const hiddenKeys = ['profile', 'schedule', 'guest_mode', 'server', 'telegram'];
    for (const key of hiddenKeys) {
      const item = NAV_ITEMS.find((i) => i.key === key)!;
      expect(isNavItemAllowed(item, 'light', { edition: 'light' })).toBe(false);
    }

    const root = mount(
      <>
        <AppShell />
        <ModalHost />
        <ToastHost />
      </>,
    );

    for (const key of hiddenKeys) {
      expect(root.querySelector(`[data-nav-key="${key}"]`)).toBeNull();
    }
    expect(root.querySelector('[data-nav-key="dashboard"]')).not.toBeNull();
    expect(root.querySelector('[data-nav-key="section:sections"]')).not.toBeNull();
    expect(root.querySelector('[data-nav-key="local_devices"]')).not.toBeNull();
  });

  it('wires tab_order and show_tab_* live, toggles Eco Mode, searches entities in CommandPalette, and opens ThemeBuilderModal', async () => {
    const saveSettingsSpy = vi
      .spyOn(endpoints.config, 'saveSettings')
      .mockResolvedValue({ ok: true });
    draftStore.initBaseline({
      settings: {
        show_tab_balancers: false,
        tab_order: ['dashboard', 'monitoring', 'diagnostic'],
      },
      telegram: {},
      guest_mode: {},
    });
    appStore.setState({
      uiPrefs: { sidebar_pos: 'left' },
      store: {
        settings: { show_tab_balancers: false },
        sections: [{ id: 'sec_media', label: 'Streaming Media', action: 'proxy' }],
        outbound_sources: [{ id: 'sub_eu', label: 'EU Nodes Sub', type: 'subscription' }],
        balancers: [{ id: 'bal_fast', label: 'Fastest EU' }],
        conditions: [{ id: 'cond_home', label: 'Home LAN Only' }],
      },
    });

    const root = mount(
      <>
        <AppShell />
        <ModalHost />
        <ToastHost />
      </>,
    );

    // Hidden via show_tab_balancers=false
    expect(root.querySelector('[data-nav-key="section:balancers"]')).toBeNull();

    // Eco Mode toggle calls saveSettings({ lite_mode: true }) and refreshes status
    const refreshSpy = vi.spyOn(appStore, 'refreshStatus').mockResolvedValue();
    const ecoBtn = root.querySelector('.tachyon-topbar__eco-btn') as HTMLButtonElement;
    expect(ecoBtn).not.toBeNull();
    expect(ecoBtn.title).toContain('nice 15');
    await act(async () => {
      ecoBtn.click();
      await Promise.resolve();
    });
    expect(saveSettingsSpy).toHaveBeenCalledWith({ lite_mode: true });
    expect(refreshSpy).toHaveBeenCalledTimes(1);

    // CommandPalette live search finds configured section & navigates
    act(() => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }),
      );
    });
    const cmdkInput = document.querySelector('.tachyon-cmdk-input') as HTMLInputElement;
    act(() => {
      cmdkInput.value = 'Streaming Media';
      cmdkInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    const option = document.querySelector('.tachyon-cmdk-item') as HTMLButtonElement;
    expect(option.textContent).toContain('Streaming Media');
    act(() => {
      option.click();
    });
    expect(appStore.getState().activeNav).toBe('section:sections');

    // Topbar theme dropdown opens ThemeBuilderModal with 12 color pickers & JSON import
    const themeBtn = root.querySelector('.tachyon-topbar__theme-btn') as HTMLButtonElement;
    act(() => {
      themeBtn.click();
    });
    const builderTrigger = root.querySelector('[data-theme-menu-create]') as HTMLButtonElement;
    expect(builderTrigger).not.toBeNull();
    await act(async () => {
      builderTrigger.click();
      await Promise.resolve();
    });
    for (
      let i = 0;
      i < 40 && document.querySelectorAll('[data-theme-color-token]').length < 12;
      i++
    ) {
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
    }
    await flushPromises();
    expect(document.querySelectorAll('[data-theme-color-token]').length).toBe(12);
    const nameInput = document.querySelector('[data-theme-builder-name]') as HTMLInputElement;
    act(() => {
      nameInput.value = 'Slate Custom';
      nameInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => {
      (document.querySelector('[data-theme-builder-save]') as HTMLButtonElement).click();
    });
    await flushPromises();
    expect(localStorage.getItem('tachyon_ui_custom_themes_v1')).toContain('Slate Custom');
  });

  it('renders LoginScreen, posts to /api/login, and clears authRequired on success', async () => {
    appStore.setState({ authRequired: true });
    const loginSpy = vi
      .spyOn(endpoints.auth, 'login')
      .mockResolvedValue({ ok: true });
    const onSuccess = vi.fn(() => {
      appStore.setState({ authRequired: false });
    });

    const root = mount(<LoginScreen onSuccess={onSuccess} />);

    const userInput = root.querySelector('input[type="text"]') as HTMLInputElement;
    const passInput = root.querySelector('input[type="password"]') as HTMLInputElement;
    const form = root.querySelector('form') as HTMLFormElement;

    act(() => {
      userInput.value = 'admin';
      userInput.dispatchEvent(new Event('input', { bubbles: true }));
      passInput.value = 'secret';
      passInput.dispatchEvent(new Event('input', { bubbles: true }));
    });

    await act(async () => {
      form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      await Promise.resolve();
    });

    expect(loginSpy).toHaveBeenCalledWith('admin', 'secret');
    expect(onSuccess).toHaveBeenCalledTimes(1);
    expect(appStore.getState().authRequired).toBe(false);
    const submitBtn = root.querySelector('button[type="submit"]') as HTMLButtonElement;
    expect(submitBtn.disabled).toBe(false);
  });

  it('renders unsaved diffs and revisions in ConfigHistoryModal and calls rollback API on confirmation', async () => {
    draftStore.setField('settings', 'log_level', 'debug');
    const historySpy = vi.spyOn(endpoints.history, 'list').mockResolvedValue({
      ok: true,
      lkg_available: true,
      lkg_observing: false,
      active_revision_id: 'rev-2',
      revisions: [
        {
          id: 'rev-2',
          timestamp: 1730000100,
          source: 'save',
          status: 'working',
          added: 0,
          changed: 1,
          removed: 0,
          total_changes: 1,
          truncated: 0,
          changes: [
            {
              scope: 'settings',
              target: 'settings',
              field: 'log_level',
              kind: 'changed',
              before: 'info',
              after: 'warn',
            },
          ],
        },
        {
          id: 'rev-1',
          timestamp: 1730000000,
          source: 'save',
          status: 'working',
          added: 0,
          changed: 1,
          removed: 0,
          total_changes: 1,
          truncated: 0,
          changes: [],
        },
      ],
    });
    const rollbackSpy = vi
      .spyOn(endpoints.history, 'rollback')
      .mockResolvedValue({ ok: true });
    vi.spyOn(endpoints.bootstrap, 'get').mockResolvedValue({
      edition: 'full',
      store: { settings: { log_level: 'info' } },
    });

    const root = mount(
      <>
        <ConfigHistoryModalContent />
        <ModalHost />
        <ToastHost />
      </>,
    );

    expect(root.textContent).toContain('log_level');
    expect(root.textContent).toContain('debug');

    const revisionsTab = root.querySelector(
      '[data-history-tab="revisions"]',
    ) as HTMLButtonElement;
    await act(async () => {
      revisionsTab.click();
    });
    await flushPromises();

    expect(historySpy).toHaveBeenCalledTimes(1);
    expect(root.textContent).toContain('rev-1');

    const rollbackBtn = root.querySelector(
      '[data-rollback-id="rev-1"]',
    ) as HTMLButtonElement;
    expect(rollbackBtn).not.toBeNull();
    act(() => {
      rollbackBtn.click();
    });

    const confirmBtn = Array.from(
      document.querySelectorAll('.ty-modal__actions button'),
    ).find((b) => b.classList.contains('btn-danger')) as HTMLButtonElement;
    expect(confirmBtn).toBeDefined();

    await act(async () => {
      confirmBtn.click();
    });
    await flushPromises();

    expect(rollbackSpy).toHaveBeenCalledWith('rev-1', 'after');
  });

  it('uses beta.8 status labels per layout, filters factory router names, and nests left-mode topbar inside workspace', () => {
    appStore.setState({
      meta: {
        version: '2.0.5-beta.9',
        auth_enabled: false,
        edition: 'full',
        router_name: 'Tachyon Router',
      },
      uiPrefs: { sidebar_pos: 'top' },
      status: { ok: true, running: true, core_running: true },
    });

    const topRoot = mount(
      <>
        <AppShell />
        <ModalHost />
      </>,
    );
    expect(topRoot.querySelector('.tachyon-sidebar__brand-router')).toBeNull();
    expect(topRoot.querySelector('.tachyon-sidebar__brand .tachyon-status-pill')?.textContent).toContain('Работает');
    expect(topRoot.querySelector('.tachyon-sidebar__brand .tachyon-status-pill')?.textContent).not.toContain('Система работает');

    act(() => {
      render(null, topRoot);
    });
    appStore.setState({
      meta: {
        version: '2.0.5-beta.9',
        auth_enabled: false,
        edition: 'full',
        router_name: 'Home-GW',
      },
      uiPrefs: { sidebar_pos: 'left' },
    });
    localStorage.setItem('tachyon_sidebar_pos_v1', 'left');

    const leftRoot = mount(
      <>
        <AppShell />
        <ModalHost />
      </>,
    );
    expect(leftRoot.querySelector('.tachyon-sidebar__brand-router')?.textContent).toBe('Home-GW');
    const mainWs = leftRoot.querySelector('.tachyon-main-workspace');
    expect(mainWs).not.toBeNull();
    expect(mainWs?.firstElementChild?.classList.contains('tachyon-topbar')).toBe(true);
    expect(leftRoot.querySelector('.tachyon-sidebar__status-row')?.textContent).toContain('Система работает');
    // Theme broadcast listener syncs bgAnimation state immediately
    act(() => {
      applyAndBroadcastTheme({ bgAnimation: false });
    });
    expect(leftRoot.querySelector('.tachyon-topbar__bg-anim-btn')?.getAttribute('aria-pressed')).toBe('false');
    act(() => {
      applyAndBroadcastTheme({ bgAnimation: true });
    });
    expect(leftRoot.querySelector('.tachyon-topbar__bg-anim-btn')?.getAttribute('aria-pressed')).toBe('true');

    act(() => {
      appStore.setState({ status: { ok: true, running: false, core_running: false } });
    });
    expect(leftRoot.querySelector('.tachyon-sidebar__status-row')?.textContent).toContain('Остановлена');
  });

  it('uses OR semantics for isRunning and shows subnav tabs in left-sidebar mode for multi-subtab groups', () => {
    appStore.setState({
      activeNav: 'diagnostic',
      uiPrefs: { sidebar_pos: 'left' },
      status: { ok: true, running: true, core_running: false },
      bootstrap: null,
    });
    localStorage.setItem('tachyon_sidebar_pos_v1', 'left');

    const root = mount(
      <>
        <AppShell />
        <ModalHost />
      </>,
    );
    expect(root.querySelector('.tachyon-sidebar__status-row')?.textContent).toContain('Система работает');
    expect(root.querySelector('.tachyon-subnav')).not.toBeNull();
    expect(root.querySelectorAll('.tachyon-subnav__item').length).toBeGreaterThan(1);

    act(() => {
      appStore.setState({
        status: { ok: true, running: false, core_running: false },
        bootstrap: { live: { core_running: true } },
      });
    });
    expect(root.querySelector('.tachyon-sidebar__status-row')?.textContent).toContain('Система работает');
  });

  it('renders SVG language flags, updates document.title, shows simple-mode quickbar hint, and dismisses update banner with id@latest', async () => {
    appStore.setState({
      activeNav: 'settings:dns',
      uiMode: 'simple',
      meta: { version: '2.0.5-beta.9', auth_enabled: false, edition: 'full', router_name: 'Office-GW' },
      uiPrefs: { sidebar_pos: 'left' },
      bootstrap: {
        updates: {
          tachyon: {
            status: 'outdated',
            current_version: '2.0.5-beta.8',
            latest_version: '2.0.5-beta.9',
          },
        },
      },
    });
    localStorage.setItem('tachyon_sidebar_pos_v1', 'left');

    const root = mount(
      <>
        <AppShell />
        <ModalHost />
      </>,
    );

    // Inline SVG flag (no emoji) in language selector and dropdown
    const langBtn = root.querySelector('.tachyon-lang-btn') as HTMLButtonElement;
    expect(langBtn.querySelector('svg')).not.toBeNull();
    expect(langBtn.textContent).not.toMatch(/🇷🇺|🇬🇧/);
    act(() => {
      langBtn.click();
    });
    expect(root.querySelectorAll('.tachyon-lang-option svg').length).toBeGreaterThanOrEqual(2);
    expect(root.querySelector('.tachyon-lang-option__native')).not.toBeNull();

    // Document title includes custom router name and active section
    expect(document.title).toContain('Office-GW');
    expect(document.title).toContain('— Tachyon');

    // Subitem dot + Save & Apply icon + no simple-mode promotional hint
    expect(root.querySelector('.tachyon-sidebar__subitem-dot')).not.toBeNull();
    const saveBtn = root.querySelector('.tachyon-pane-quickbar__save-btn') as HTMLButtonElement;
    expect(saveBtn?.querySelector('svg')).not.toBeNull();
    expect(root.querySelector('.tachyon-pane-quickbar__mode-hint')).toBeNull();

    // Update banner classes + id@latest dismiss key
    expect(root.querySelector('.tachyon-update-banner__action')).not.toBeNull();
    const dismissBtn = root.querySelector('.tachyon-update-banner__dismiss') as HTMLButtonElement;
    expect(dismissBtn).not.toBeNull();
    act(() => {
      dismissBtn.click();
    });
    expect(localStorage.getItem('tachyon_dismissed_update_sig_v1')).toBe('tachyon@2.0.5-beta.9');
    expect(root.querySelector('.tachyon-update-banner')).toBeNull();
  });

  it('strictly follows isSaveBarNavKey for showSaveBar even when dirtyCount > 0 on dashboard', () => {
    appStore.setState({ activeNav: 'dashboard', uiMode: 'simple' });
    const root = mount(
      <>
        <AppShell />
        <ModalHost />
      </>,
    );

    expect(root.querySelector('.tachyon-pane-quickbar__save-btn')).toBeNull();
    act(() => {
      draftStore.setField('settings', 'log_level', 'debug');
    });
    expect(root.querySelector('.tachyon-pane-quickbar__save-btn')).toBeNull();
    expect(root.querySelector('.tachyon-pane-quickbar__mode-hint')).toBeNull();
  });

  it('reloads once on chunk load error and renders Retry / Reload buttons when reload already ran within 15s', async () => {
    sessionStorage.clear();
    const reloadSpy = vi.fn();
    const origLoc = window.location;
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...origLoc, reload: reloadSpy },
    });

    try {
      const failingLoader = vi
        .fn()
        .mockRejectedValueOnce(new Error('Failed to fetch dynamically imported module /assets/x.js'));
      const ScreenA = lazyScreen(failingLoader);
      mount(<ScreenA navKey="dashboard" />);
      await flushPromises();
      expect(reloadSpy).toHaveBeenCalledTimes(1);
      expect(sessionStorage.getItem('tachyon_chunk_reload_ts')).not.toBeNull();

      let calls = 0;
      const retryLoader = vi.fn(() => {
        calls++;
        if (calls === 1) {
          return Promise.reject(new Error('Failed to fetch dynamically imported module /assets/y.js'));
        }
        return Promise.resolve({
          default: () => <div data-recovered-screen="1">Recovered</div>,
        });
      });
      const ScreenB = lazyScreen(retryLoader);
      const root = mount(<ScreenB navKey="monitoring" />);
      await flushPromises();
      expect(reloadSpy).toHaveBeenCalledTimes(1);
      const alertEl = root.querySelector('[role="alert"]');
      expect(alertEl).not.toBeNull();
      const buttons = Array.from(alertEl?.querySelectorAll('button') ?? []);
      const retryBtn = buttons.find((b) => b.textContent?.includes('Повторить')) as HTMLButtonElement;
      const reloadBtn = buttons.find((b) => b.textContent?.includes('Обновить страницу')) as HTMLButtonElement;
      expect(retryBtn).toBeDefined();
      expect(reloadBtn).toBeDefined();

      await act(async () => {
        retryBtn.click();
      });
      await flushPromises();
      expect(root.querySelector('[data-recovered-screen="1"]')).not.toBeNull();
    } finally {
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: origLoc,
      });
    }
  });

  it('omits holiday effects off-season and enables garland, santa cap, lazy canvas, 5-click toast, Konami turbo, and midnight fireworks in holiday window', async () => {
    await import('../effects/holidayCanvas');
    vi.useFakeTimers();
    try {
      setHolidayMode('auto');
      vi.setSystemTime(new Date(2026, 6, 15, 12, 0, 0));
      const offRoot = mount(
        <>
          <AppShell />
          <LoginScreen />
          <ToastHost />
        </>,
      );
      await flushPromises();
      expect(offRoot.querySelector('[data-holiday-cap="1"]')).toBeNull();
      expect(offRoot.querySelector('.ty-holiday-garland')).toBeNull();
      expect(offRoot.querySelector('.ty-holiday-canvas')).toBeNull();
      expect(offRoot.querySelector('[data-holiday-greeting="1"]')).toBeNull();

      act(() => {
        render(null, offRoot);
      });

      vi.setSystemTime(new Date(2026, 11, 31, 23, 59, 57));
      const onRoot = mount(
        <>
          <AppShell />
          <ToastHost />
        </>,
      );
      for (let i = 0; i < 30 && !onRoot.querySelector('.ty-holiday-canvas'); i++) {
        await act(async () => {
          vi.advanceTimersByTime(10);
          await Promise.resolve();
        });
      }
      await flushPromises();

      expect(onRoot.querySelector('.tachyon-bg-layer svg')?.getAttribute('viewBox')).toBe('0 0 1600 900');
      const cap = onRoot.querySelector('[data-holiday-cap="1"]');
      expect(cap).not.toBeNull();
      expect(cap?.getAttribute('stroke-width')).toBe('1.6');
      const garland = onRoot.querySelector('.ty-holiday-garland');
      expect(garland).not.toBeNull();
      expect(garland?.querySelectorAll('.ty-holiday-garland__led').length).toBe(12);
      expect(onRoot.querySelector('.ty-holiday-canvas')).not.toBeNull();

      // 5 rapid clicks on brand mark
      const logoWrap = onRoot.querySelector('.tachyon-sidebar__logo-wrap') as HTMLElement;
      expect(logoWrap).not.toBeNull();
      for (let i = 0; i < 5; i++) {
        act(() => {
          logoWrap.click();
        });
      }
      expect(getToasts().some((t) => t.message.includes('Нов') || t.message.includes('Празд'))).toBe(true);

      // Konami code inside input is ignored
      const tempInput = document.createElement('input');
      document.body.appendChild(tempInput);
      const konami = [
        'ArrowUp', 'ArrowUp', 'ArrowDown', 'ArrowDown',
        'ArrowLeft', 'ArrowRight', 'ArrowLeft', 'ArrowRight',
        'b', 'a',
      ];
      for (const key of konami) {
        act(() => {
          tempInput.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
        });
      }
      expect(document.documentElement.dataset.holidayTurbo).toBeUndefined();
      tempInput.remove();

      // Konami code on window toggles turbo mode
      for (const key of konami) {
        act(() => {
          window.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
        });
      }
      expect(document.documentElement.dataset.holidayTurbo).toBe('1');
      expect(getToasts().some((t) => t.message.includes('Турбо-поток Тахиона активирован'))).toBe(true);

      // Midnight transition 23:59:57 -> 00:00:02
      await act(async () => {
        vi.advanceTimersByTime(5000);
        await Promise.resolve();
      });
      expect(localStorage.getItem('tachyon_ny_celebrated_2027')).toBe('1');
      expect(getToasts().some((t) => t.message.includes('00:00! С Новым годом!'))).toBe(true);
    } finally {
      delete document.documentElement.dataset.holidayTurbo;
      setHolidayMode('auto');
      vi.useRealTimers();
    }
  });

  it('renders LoginScreen holiday greeting for Dec 31 and Jan 2, ThemePickerPanel holiday toggle + seasonal badge, and hidden Ctrl+K commands', async () => {
    vi.useFakeTimers();
    try {
      setHolidayMode('auto');
      vi.setSystemTime(new Date(2026, 11, 31, 18, 0, 0));
      const decLogin = mount(<LoginScreen />);
      await flushPromises();
      expect(decLogin.querySelector('[data-holiday-cap="1"]')).not.toBeNull();
      expect(decLogin.querySelector('[data-holiday-greeting="1"]')?.textContent).toBe('С наступающим 2027 годом');

      vi.setSystemTime(new Date(2027, 0, 2, 10, 0, 0));
      const janLogin = mount(<LoginScreen />);
      await flushPromises();
      expect(janLogin.querySelector('[data-holiday-greeting="1"]')?.textContent).toBe('С Новым 2027 годом');

      // ThemePickerPanel shows Winter Frost seasonal badge and holiday mode segmented control
      const pickerRoot = mount(<ThemePickerPanel />);
      const winterCard = pickerRoot.querySelector('[data-theme-card-id="winter-frost"]');
      expect(winterCard).not.toBeNull();
      expect(winterCard?.textContent).toContain('Сезонная');
      const offBtn = pickerRoot.querySelector('[data-holiday-mode-btn="off"]') as HTMLButtonElement;
      expect(offBtn).not.toBeNull();
      act(() => {
        offBtn.click();
      });
      expect(localStorage.getItem(HOLIDAY_MODE_STORAGE_KEY)).toBe('off');

      // CommandPalette hides holiday commands when query is empty, shows on matching query
      const shellRoot = mount(
        <>
          <AppShell />
          <ToastHost />
        </>,
      );
      act(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }));
      });
      expect(shellRoot.textContent).not.toContain('Запустить тахионный салют');
      const cmdkInput = document.querySelector('.tachyon-cmdk-input') as HTMLInputElement;
      expect(cmdkInput.textContent).toBe('');
      expect(document.body.textContent).not.toContain('Запустить тахионный салют');

      act(() => {
        cmdkInput.value = 'снег';
        cmdkInput.dispatchEvent(new Event('input', { bubbles: true }));
      });
      const snowItem = Array.from(document.querySelectorAll('.tachyon-cmdk-item')).find((el) =>
        el.textContent?.includes('Вызвать зимнюю метель'),
      ) as HTMLButtonElement;
      expect(snowItem).toBeDefined();
      act(() => {
        snowItem.click();
      });
      expect(localStorage.getItem(HOLIDAY_MODE_STORAGE_KEY)).toBe('on');

      // Re-open Ctrl+K and test Winter Frost holiday command
      act(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }));
      });
      const cmdkInput2 = document.querySelector('.tachyon-cmdk-input') as HTMLInputElement;
      act(() => {
        cmdkInput2.value = 'новый год';
        cmdkInput2.dispatchEvent(new Event('input', { bubbles: true }));
      });
      const nyItem = Array.from(document.querySelectorAll('.tachyon-cmdk-item')).find((el) =>
        el.textContent?.includes('Winter Frost'),
      ) as HTMLButtonElement;
      expect(nyItem).toBeDefined();
      act(() => {
        nyItem.click();
      });
      await flushPromises();
      expect(document.documentElement.getAttribute('data-tachyon-theme')).toBe('winter-frost');
    } finally {
      setHolidayMode('auto');
      vi.useRealTimers();
    }
  });

  it('triggers distributed easter eggs (tree, snowman, garland, brand show rehearsal) and launches all modes via CommandPalette', async () => {
    await import('../effects/holidayCanvas');
    vi.useFakeTimers();
    try {
      setHolidayMode('on');
      const shellRoot = mount(
        <>
          <AppShell />
          <ToastHost />
        </>,
      );
      for (let i = 0; i < 30 && !shellRoot.querySelector('.ty-holiday-canvas'); i++) {
        await act(async () => {
          vi.advanceTimersByTime(10);
          await Promise.resolve();
        });
      }
      expect(shellRoot.querySelector('.ty-holiday-canvas')).not.toBeNull();

      // Garland click cycles mode
      const garland = shellRoot.querySelector('.ty-holiday-garland') as HTMLButtonElement;
      expect(garland).not.toBeNull();
      const initialGarlandMode = garland.getAttribute('data-holiday-garland-mode');
      act(() => {
        garland.click();
      });
      await flushPromises();
      expect(garland.getAttribute('data-holiday-garland-mode')).not.toBe(initialGarlandMode);

      // 5 rapid clicks on brand logo open Packet Defender arcade
      const logo = shellRoot.querySelector('.tachyon-sidebar__logo-wrap') as HTMLElement;
      expect(logo).not.toBeNull();
      expect(logo.getAttribute('title')).toContain('5 раз');
      for (let i = 0; i < 5; i++) {
        act(() => {
          logo.click();
        });
      }
      await flushPromises();
      expect(shellRoot.querySelector('[data-holiday-overlay="arcade"]')).not.toBeNull();

      // Escape closes arcade
      act(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
      });
      await flushPromises();
      expect(shellRoot.querySelector('[data-holiday-overlay="arcade"]')).toBeNull();

      // Footer greeting button opens greeting overlay
      const greetingBtn = shellRoot.querySelector('[data-holiday-greeting-btn="1"]') as HTMLButtonElement;
      expect(greetingBtn).not.toBeNull();
      act(() => {
        greetingBtn.click();
      });
      await flushPromises();
      expect(shellRoot.querySelector('[data-holiday-overlay="greeting"]')).not.toBeNull();
      act(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
      });
      await flushPromises();
      expect(shellRoot.querySelector('[data-holiday-overlay="greeting"]')).toBeNull();

      // 3 clicks on sidebar tree open interactive fireworks
      const tree = shellRoot.querySelector('[data-holiday-tree="1"]') as HTMLButtonElement;
      expect(tree).not.toBeNull();
      for (let i = 0; i < 3; i++) {
        act(() => {
          tree.click();
        });
      }
      await flushPromises();
      expect(shellRoot.querySelector('[data-holiday-overlay="fireworks_interactive"]')).not.toBeNull();
      act(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
      });
      await flushPromises();

      // 1 click on footer snowman shows bubble; 3 rapid clicks open Packet Defender arcade
      const snowman = shellRoot.querySelector('[data-holiday-snowman="1"]') as HTMLButtonElement;
      expect(snowman).not.toBeNull();
      act(() => {
        snowman.click();
      });
      await flushPromises();
      expect(shellRoot.querySelector('.ty-holiday-snowman__bubble')).not.toBeNull();
      act(() => {
        snowman.click();
        snowman.click();
      });
      await flushPromises();
      expect(shellRoot.querySelector('[data-holiday-overlay="arcade"]')).not.toBeNull();
      act(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
      });
      await flushPromises();

      // CommandPalette query 'easter' reveals all interactive modes
      act(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }));
      });
      const input = document.querySelector('.tachyon-cmdk-input') as HTMLInputElement;
      act(() => {
        input.value = 'easter';
        input.dispatchEvent(new Event('input', { bubbles: true }));
      });
      const labels = Array.from(document.querySelectorAll('.tachyon-cmdk-item')).map(
        (el) => el.textContent || '',
      );
      expect(labels.some((t) => t.includes('Packet Defender'))).toBe(true);
      expect(labels.some((t) => t.includes('Matrix-поток'))).toBe(true);
      expect(labels.some((t) => t.includes('traceroute 2027'))).toBe(true);
      expect(labels.some((t) => t.includes('Обратный отсчёт'))).toBe(true);
      expect(labels.some((t) => t.includes('Интерактивный салют'))).toBe(true);

      // Close palette before launching modes through it
      act(() => {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
      });

      for (const [matchText, modeAttr] of [
        ['Packet Defender', 'arcade'],
        ['Matrix-поток', 'matrix'],
        ['traceroute 2027', 'trace2027'],
        ['Обратный отсчёт', 'countdown'],
        ['Новогоднее поздравление 2027', 'greeting'],
        ['Интерактивный салют', 'fireworks_interactive'],
      ] as const) {
        act(() => {
          window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }));
        });
        const inp = document.querySelector('.tachyon-cmdk-input') as HTMLInputElement;
        act(() => {
          inp.value = 'easter';
          inp.dispatchEvent(new Event('input', { bubbles: true }));
        });
        const btn = Array.from(document.querySelectorAll('.tachyon-cmdk-item')).find((el) =>
          el.textContent?.includes(matchText),
        ) as HTMLButtonElement;
        expect(btn).toBeDefined();
        act(() => {
          btn.click();
        });
        await flushPromises();
        expect(shellRoot.querySelector(`[data-holiday-overlay="${modeAttr}"]`)).not.toBeNull();

        act(() => {
          window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
        });
        await flushPromises();
        expect(shellRoot.querySelector(`[data-holiday-overlay="${modeAttr}"]`)).toBeNull();
      }
    } finally {
      setHolidayMode('auto');
      vi.useRealTimers();
    }
  });

  it('auto-launches trace2027 greeting flow on Jan 5 when 00:00 was missed', async () => {
    await import('../effects/holidayCanvas');
    vi.useFakeTimers();
    try {
      localStorage.removeItem('tachyon_ny_celebrated_2027');
      vi.setSystemTime(new Date(2027, 0, 5, 14, 30, 0));
      setHolidayMode('auto');
      const shellRoot = mount(
        <>
          <AppShell />
          <ToastHost />
        </>,
      );
      for (let i = 0; i < 30 && !shellRoot.querySelector('.ty-holiday-canvas'); i++) {
        await act(async () => {
          vi.advanceTimersByTime(10);
          await Promise.resolve();
        });
      }
      expect(shellRoot.querySelector('.ty-holiday-canvas')).not.toBeNull();
      await act(async () => {
        vi.advanceTimersByTime(1100);
        await Promise.resolve();
      });
      expect(localStorage.getItem('tachyon_ny_celebrated_2027')).toBe('1');
      expect(shellRoot.querySelector('[data-holiday-overlay="trace2027"]')).not.toBeNull();
    } finally {
      localStorage.removeItem('tachyon_ny_celebrated_2027');
      setHolidayMode('auto');
      vi.useRealTimers();
    }
  });

  it('persists expanded left sidebar menu groups in localStorage across remounts', async () => {
    const key = 'tachyon_sidebar_expanded_v1';
    localStorage.removeItem(key);
    appStore.setState({
      activeNav: 'dashboard',
      uiPrefs: { sidebar_pos: 'left', sidebar_collapsed: false, ui_mode: 'advanced' },
    });
    const r1 = mount(<AppShell><div>body</div></AppShell>);
    const settingsBtn = r1.querySelector('[data-nav-parent="system"]') as HTMLButtonElement;
    expect(settingsBtn).not.toBeNull();
    expect(settingsBtn.getAttribute('aria-expanded')).toBe('false');
    act(() => settingsBtn.click());
    expect(settingsBtn.getAttribute('aria-expanded')).toBe('true');
    expect(JSON.parse(localStorage.getItem(key) || '{}').system).toBe(true);

    const r2 = mount(<AppShell><div>body</div></AppShell>);
    const settingsBtn2 = r2.querySelector('[data-nav-parent="system"]') as HTMLButtonElement;
    expect(settingsBtn2.getAttribute('aria-expanded')).toBe('true');
    localStorage.removeItem(key);
  });

  it('CommandPalette does not close when drag-select starts inside and releases on overlay (#35694)', async () => {
    const { CommandPalette } = await import('../components/CommandPalette');
    const onClose = vi.fn();
    const root = mount(
      <CommandPalette
        open={true}
        onClose={onClose}
        navItems={[]}
        onNavigate={() => {}}
        onOpenThemes={() => {}}
        onToggleEco={() => {}}
        ecoActive={false}
        uiMode="advanced"
        onSetUiMode={() => {}}
        layoutWidth="wide"
        onSetLayoutWidth={() => {}}
        onRestartService={() => {}}
      />,
    );
    const overlay = root.querySelector('.tachyon-cmdk-overlay') as HTMLElement;
    const box = root.querySelector('.tachyon-cmdk-box') as HTMLElement;
    expect(overlay).not.toBeNull();
    expect(box).not.toBeNull();
    act(() => {
      box.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      overlay.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });
    expect(onClose).not.toHaveBeenCalled();

    act(() => {
      overlay.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      overlay.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('LoginScreen keeps authRequired when bootstrap fails, uses Bearer token, and does not await refreshStatus (#35720)', async () => {
    const { apiClient } = await import('../api/client');
    appStore.setState({ authRequired: true, error: null });
    vi.spyOn(endpoints.auth, 'login').mockResolvedValue({ ok: true, token: 'tok-123' });
    const bootSpy = vi.spyOn(appStore, 'refreshBootstrap').mockImplementation(async () => {
      appStore.setState({ error: 'Bootstrap timeout' });
      return null;
    });
    const setTokSpy = vi.spyOn(apiClient, 'setSessionToken');

    const root = mount(<LoginScreen />);
    const passInput = root.querySelector('input[type="password"]') as HTMLInputElement;
    const form = root.querySelector('form') as HTMLFormElement;
    act(() => {
      passInput.value = 'secret';
      passInput.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await act(async () => {
      form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    });
    await flushPromises(4);

    expect(setTokSpy).toHaveBeenCalledWith('tok-123');
    expect(appStore.getState().authRequired).toBe(true);
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('Bootstrap timeout');
    expect((root.querySelector('button[type="submit"]') as HTMLButtonElement).disabled).toBe(false);

    // Now succeed bootstrap and keep refreshStatus pending forever -> login must still complete.
    bootSpy.mockResolvedValue({
      edition: 'full',
      store: { settings: { router_name: 'R5S' } },
    } as never);
    vi.spyOn(appStore, 'refreshStatus').mockImplementation(() => new Promise(() => {}));
    await act(async () => {
      form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    });
    await flushPromises(4);
    expect(appStore.getState().authRequired).toBe(false);
    expect(draftStore.getScopeValues('settings').router_name).toBe('R5S');
  });

  it('LoginScreen renders HolidayCanvas with snowOnly and does not open fullscreen overlay on Jan 1 (#35720)', async () => {
    vi.useFakeTimers();
    try {
      setHolidayMode('auto');
      vi.setSystemTime(new Date(2027, 0, 1, 12, 0, 0));
      localStorage.removeItem('tachyon_ny_celebrated_2027');
      const root = mount(<LoginScreen />);
      for (let i = 0; i < 30 && !root.querySelector('.ty-holiday-canvas'); i++) {
        await act(async () => {
          vi.advanceTimersByTime(10);
          await Promise.resolve();
        });
      }
      expect(root.querySelector('.ty-holiday-canvas')).not.toBeNull();
      expect(root.querySelector('[data-holiday-overlay]')).toBeNull();
      expect(localStorage.getItem('tachyon_ny_celebrated_2027')).toBeNull();
    } finally {
      setHolidayMode('auto');
      vi.useRealTimers();
    }
  });
});
