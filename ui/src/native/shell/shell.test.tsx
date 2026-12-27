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
import { ToastHost } from '../components/ToastHost';
import { AppShell } from './AppShell';
import { NAV_GROUPS, NAV_ITEMS, isNavItemAllowed } from './navConfig';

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

  it('defines 5 navigation groups and 20 screens matching beta.8', () => {
    expect(NAV_GROUPS).toHaveLength(5);
    expect(NAV_ITEMS).toHaveLength(20);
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

  it('switches Simple/Advanced mode, sidebar position top/left, and RU/EN language', async () => {
    const root = mount(
      <>
        <AppShell />
        <ModalHost />
        <ToastHost />
      </>,
    );

    const layout = root.querySelector('.tachyon-shell-layout') as HTMLElement;
    expect(layout.getAttribute('data-sidebar-pos')).toBe('left');

    const advancedBtn = Array.from(
      root.querySelectorAll('.tachyon-mode-switcher__btn'),
    ).find((el) => el.textContent?.includes('Расширенный')) as HTMLButtonElement;
    expect(advancedBtn).toBeDefined();
    act(() => {
      advancedBtn.click();
    });
    expect(appStore.getState().uiMode).toBe('advanced');
    expect(advancedBtn.classList.contains('is-active')).toBe(true);

    const posBtn = root.querySelector(
      '.tachyon-topbar__sidebar-pos-btn',
    ) as HTMLButtonElement;
    act(() => {
      posBtn.click();
    });
    expect(layout.getAttribute('data-sidebar-pos')).toBe('top');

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

  it('opens CommandPalette on Ctrl+K and ThemeModal with all 18 themes', () => {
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
    act(() => {
      themeBtn.click();
    });

    const themeCards = document.querySelectorAll('[data-theme-card-id]');
    expect(themeCards.length).toBe(BUILTIN_THEMES.length);
    expect(themeCards.length).toBe(18);
  });

  it('hides profile, schedule, guest_mode, server, and telegram in light edition', () => {
    appStore.setState({
      edition: 'light',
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

    expect(rollbackSpy).toHaveBeenCalledWith('rev-1');
  });
});
