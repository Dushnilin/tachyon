import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, AuthRequiredError, apiClient } from '../api/client';
import { endpoints } from '../api/endpoints';
import { createWsStream, type WsStreamState } from '../api/ws';
import { getLang, initI18n, setLang, t, tr } from '../i18n';
import {
  DENSITY_PRESETS,
  FONT_MONO_PRESETS,
  FONT_SANS_PRESETS,
  FONT_SIZE_PRESETS,
  THEMES,
} from '../theme/catalog';
import { applyThemeConfig, loadThemeConfig, saveThemeConfig } from '../theme/engine';
import {
  HOLIDAY_MODE_STORAGE_KEY,
  getHolidayMode,
  isHolidayActive,
  isHolidayDateWindow,
  nextHolidayGreeting,
  setHolidayMode,
  subscribeHoliday,
  toggleHolidayTurbo,
} from '../theme/holiday';
import { appStore } from './appStore';
import { draftStore, isSensitiveFieldName } from './draftStore';
import { modalStore } from './modalStore';
import { toastStore } from './toastStore';

function mockJsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

describe('apiClient', () => {
  const originalFetch = globalThis.fetch;

  beforeEach(() => {
    apiClient.resetUnauthorizedNotice();
  });

  afterEach(() => {
    globalThis.fetch = originalFetch;
    vi.restoreAllMocks();
  });

  it('notifies onUnauthorized once for parallel 401 responses and rejects with AuthRequiredError', async () => {
    const listener = vi.fn();
    const unsub = apiClient.onUnauthorized(listener);
    globalThis.fetch = vi.fn(async () =>
      mockJsonResponse({ error: 'unauthorized' }, 401),
    ) as typeof fetch;

    const results = await Promise.allSettled([
      apiClient.get('/api/store'),
      apiClient.get('/api/status'),
    ]);

    expect(results[0].status).toBe('rejected');
    expect(results[1].status).toBe('rejected');
    expect((results[0] as PromiseRejectedResult).reason).toBeInstanceOf(
      AuthRequiredError,
    );
    expect((results[1] as PromiseRejectedResult).reason).toBeInstanceOf(
      AuthRequiredError,
    );
    expect(listener).toHaveBeenCalledTimes(1);
    unsub();
  });

  it('throws ApiError with status and payload on non-401 failure', async () => {
    globalThis.fetch = vi.fn(async () =>
      mockJsonResponse({ ok: false, error: 'bad input' }, 400),
    ) as typeof fetch;

    await expect(apiClient.post('/api/settings/save', {})).rejects.toMatchObject({
      name: 'ApiError',
      status: 400,
      payload: { ok: false, error: 'bad input' },
    });
    await expect(apiClient.post('/api/settings/save', {})).rejects.toBeInstanceOf(
      ApiError,
    );
  });

  it('preserves JSON error message on 401 for auth-exempt /api/login', async () => {
    const listener = vi.fn();
    const unsub = apiClient.onUnauthorized(listener);
    globalThis.fetch = vi.fn(async () =>
      mockJsonResponse({ error: 'Invalid credentials' }, 401),
    ) as typeof fetch;

    await expect(
      apiClient.post('/api/login', { username: 'root', password: 'bad' }),
    ).rejects.toMatchObject({
      name: 'ApiError',
      status: 401,
      message: 'Invalid credentials',
    });
    expect(listener).not.toHaveBeenCalled();
    unsub();
  });
});

describe('createWsStream', () => {
  const originalWs = globalThis.WebSocket;

  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
    globalThis.WebSocket = originalWs;
    vi.restoreAllMocks();
  });

  it('falls back to fallbackPoll on error and clears all timers on stop()', async () => {
    const instances: FakeWebSocket[] = [];
    class FakeWebSocket {
      static CONNECTING = 0;
      static OPEN = 1;
      static CLOSING = 2;
      static CLOSED = 3;
      readyState = FakeWebSocket.CONNECTING;
      onopen: (() => void) | null = null;
      onmessage: ((ev: { data: string }) => void) | null = null;
      onerror: (() => void) | null = null;
      onclose: (() => void) | null = null;
      url: string;
      close = vi.fn(() => {
        this.readyState = FakeWebSocket.CLOSED;
      });
      constructor(url: string) {
        this.url = url;
        instances.push(this);
      }
    }
    globalThis.WebSocket = FakeWebSocket as unknown as typeof WebSocket;

    const states: WsStreamState[] = [];
    const onMessage = vi.fn();
    const fallbackPoll = vi.fn(async () => ({ up: 10, down: 20 }));

    const stream = createWsStream<{ up: number; down: number }>(
      '/api/core/ws/traffic',
      {
        onMessage,
        onStateChange: (s) => states.push(s),
        fallbackPoll,
        pollIntervalMs: 1000,
        baseBackoffMs: 5000,
        maxBackoffMs: 10000,
      },
    );

    stream.start();
    expect(instances).toHaveLength(1);
    expect(states).toContain('connecting');

    instances[0].onerror?.();
    instances[0].onclose?.();
    await Promise.resolve();
    await vi.advanceTimersByTimeAsync(1100);

    expect(states).toContain('polling');
    expect(fallbackPoll).toHaveBeenCalled();
    expect(onMessage).toHaveBeenCalledWith({ up: 10, down: 20 });

    const callsBeforeStop = fallbackPoll.mock.calls.length;
    stream.stop();
    await vi.advanceTimersByTimeAsync(20000);

    expect(states[states.length - 1]).toBe('closed');
    expect(fallbackPoll).toHaveBeenCalledTimes(callsBeforeStop);
    expect(instances).toHaveLength(1);
  });
});

describe('draftStore', () => {
  const originalFetch = globalThis.fetch;

  afterEach(() => {
    globalThis.fetch = originalFetch;
    draftStore.resetDraft();
    vi.restoreAllMocks();
  });

  it('starts clean after initBaseline and normalizes boolean/string/array reverts to zero dirty count', () => {
    const storeSnapshot = {
      settings: {
        enabled: true,
        dns_domains: ['a.example', 'b.example'],
        ui_mode: 'simple',
        note: '',
        clash_api_secret: '[REDACTED]',
        agent_api_token: '[REDACTED]',
      },
      telegram: {
        enabled: false,
        bot_token: '[REDACTED]',
        allowed_users: ['123'],
      },
      guest_mode: {
        enabled: false,
        duration_mins: 60,
      },
    };

    draftStore.initBaseline(storeSnapshot);
    expect(draftStore.dirtyCount).toBe(0);
    expect(draftStore.getDiffItems()).toEqual([]);

    draftStore.setField('settings', 'ui_mode', 'advanced');
    expect(draftStore.dirtyCount).toBe(1);
    expect(draftStore.getDiffItems()).toHaveLength(1);

    // Revert with normalized equivalents
    draftStore.setField('settings', 'ui_mode', 'simple');
    draftStore.setField('settings', 'enabled', '1');
    draftStore.setField('settings', 'dns_domains', ['a.example', 'b.example']);
    draftStore.setField('settings', 'note', null);
    draftStore.setField('telegram', 'enabled', '0');

    expect(draftStore.dirtyCount).toBe(0);
    expect(draftStore.getDiffItems()).toEqual([]);
  });

  it('masks sensitive fields matching configHistoryModal and never diffs or sends [REDACTED]', async () => {
    expect(isSensitiveFieldName('clash_api_secret')).toBe(true);
    expect(isSensitiveFieldName('agent_api_token')).toBe(true);
    expect(isSensitiveFieldName('awg_disable_cookies')).toBe(false);
    expect(isSensitiveFieldName('short_id')).toBe(true);
    expect(isSensitiveFieldName('ui_mode')).toBe(false);

    draftStore.initBaseline({
      settings: {
        ui_mode: 'simple',
        clash_api_secret: '[REDACTED]',
        agent_api_token: '',
        yacd_secret_key: '[REDACTED]',
        server_subscription_token: '[REDACTED]',
      },
      telegram: {
        enabled: false,
        bot_token: '[REDACTED]',
      },
      guest_mode: {
        enabled: false,
      },
    });

    // Setting [REDACTED] on secret fields must never create a diff
    draftStore.setField('settings', 'clash_api_secret', '[REDACTED]');
    draftStore.setField('telegram', 'bot_token', '[REDACTED]');
    expect(draftStore.dirtyCount).toBe(0);

    // Regular + secret updates split across apply-batch and settings/secrets
    draftStore.setField('settings', 'ui_mode', 'advanced');
    draftStore.setField('settings', 'agent_api_token', 'new-agent-tok');
    draftStore.setField('telegram', 'enabled', true);

    const diffItems = draftStore.getDiffItems();
    const secretDiff = diffItems.find((item) => item.key === 'agent_api_token');
    expect(secretDiff?.afterDisplay).toBe('***');

    const calls: Array<{ url: string; body: unknown }> = [];
    globalThis.fetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = typeof input === 'string' ? input : input.toString();
      const body = init?.body ? JSON.parse(String(init.body)) : undefined;
      calls.push({ url, body });
      if (url === '/api/config/apply-batch') {
        return mockJsonResponse({ ok: true, revision_id: 'rev-42' });
      }
      if (url === '/api/settings/secrets') {
        return mockJsonResponse({ ok: true, updated: ['agent_api_token'] });
      }
      return mockJsonResponse({ ok: true });
    }) as typeof fetch;

    const res = await draftStore.applyAll();
    expect(res).toEqual({ ok: true, revision_id: 'rev-42' });

    const batchCall = calls.find((c) => c.url === '/api/config/apply-batch');
    const secretCall = calls.find((c) => c.url === '/api/settings/secrets');
    expect(batchCall).toBeDefined();
    expect(secretCall).toBeDefined();
    expect(batchCall?.body).toEqual({
      apply: true,
      settings: { ui_mode: 'advanced' },
      telegram: { enabled: true },
    });
    expect(secretCall?.body).toEqual({
      agent_api_token: 'new-agent-tok',
    });
    expect(JSON.stringify(calls)).not.toContain('[REDACTED]');
    expect(draftStore.dirtyCount).toBe(0);
  });
});

describe('theme catalog and engine', () => {
  const originalFetch = globalThis.fetch;

  beforeEach(() => {
    localStorage.clear();
    document.documentElement.removeAttribute('style');
    document.documentElement.removeAttribute('data-tachyon-theme');
    document.documentElement.removeAttribute('data-tachyon-theme-scheme');
  });

  afterEach(() => {
    globalThis.fetch = originalFetch;
    vi.restoreAllMocks();
  });

  it('exports all 19 themes (including seasonal winter-frost), 5 sans fonts, 4 mono fonts, and 3 density presets', () => {
    expect(THEMES).toHaveLength(19);
    const winter = THEMES.find((theme) => theme.id === 'winter-frost');
    expect(winter).toMatchObject({
      id: 'winter-frost',
      name: 'Winter Frost',
      scheme: 'dark',
      builtin: true,
      seasonal: true,
      colors: {
        bg: '#0b111b',
        accent: '#7dd3fc',
      },
    });
    expect(FONT_SANS_PRESETS).toHaveLength(5);
    expect(FONT_MONO_PRESETS).toHaveLength(4);
    expect(FONT_SIZE_PRESETS).toHaveLength(3);
    expect(DENSITY_PRESETS).toHaveLength(3);
  });

  it('evaluates holiday date window, mode persistence, turbo toggle, and neutral greetings', () => {
    expect(isHolidayDateWindow(new Date(2026, 11, 19, 23, 59))).toBe(false);
    expect(isHolidayDateWindow(new Date(2026, 11, 20, 0, 0))).toBe(true);
    expect(isHolidayDateWindow(new Date(2026, 11, 31, 12, 0))).toBe(true);
    expect(isHolidayDateWindow(new Date(2027, 0, 1, 0, 0))).toBe(true);
    expect(isHolidayDateWindow(new Date(2027, 0, 10, 23, 59))).toBe(true);
    expect(isHolidayDateWindow(new Date(2027, 0, 11, 0, 0))).toBe(false);

    expect(getHolidayMode()).toBe('auto');
    expect(isHolidayActive('on', new Date(2026, 6, 15))).toBe(true);
    expect(isHolidayActive('off', new Date(2026, 11, 31))).toBe(false);
    expect(isHolidayActive('auto', new Date(2026, 11, 31))).toBe(true);
    expect(isHolidayActive('auto', new Date(2026, 6, 15))).toBe(false);

    const listener = vi.fn();
    const unsub = subscribeHoliday(listener);
    setHolidayMode('on');
    expect(localStorage.getItem(HOLIDAY_MODE_STORAGE_KEY)).toBe('on');
    expect(getHolidayMode()).toBe('on');
    expect(listener).toHaveBeenCalled();

    const firstTurbo = toggleHolidayTurbo();
    expect(firstTurbo).toBe(true);
    expect(document.documentElement.dataset.holidayTurbo).toBe('1');
    const secondTurbo = toggleHolidayTurbo();
    expect(secondTurbo).toBe(false);
    expect(document.documentElement.dataset.holidayTurbo).toBeUndefined();
    unsub();

    const g1 = nextHolidayGreeting();
    const g2 = nextHolidayGreeting();
    const g3 = nextHolidayGreeting();
    expect(g1).not.toBe(g2);
    expect([g1, g2, g3].every((g) => g.length > 10)).toBe(true);
  });

  it('applies apple-light and default-dark css vars and persists accent_theme', async () => {
    applyThemeConfig({ themeId: 'apple-light' });
    expect(document.documentElement.getAttribute('data-tachyon-theme-scheme')).toBe(
      'light',
    );
    expect(
      document.documentElement.style.getPropertyValue('--color-scheme'),
    ).toBe('light');
    expect(document.documentElement.style.getPropertyValue('--bg')).toBe(
      '#f5f5f7',
    );

    applyThemeConfig({ themeId: 'default-dark' });
    expect(document.documentElement.getAttribute('data-tachyon-theme-scheme')).toBe(
      'dark',
    );
    expect(document.documentElement.style.getPropertyValue('--bg')).toBe(
      '#0b0b0c',
    );

    const fetchMock = vi.fn(async () => mockJsonResponse({ ok: true }));
    globalThis.fetch = fetchMock as typeof fetch;

    await saveThemeConfig({
      themeId: 'nord',
      fontSans: 'geometric',
      fontMono: 'jetbrains',
      fontSize: 'compact',
    });
    expect(loadThemeConfig()).toMatchObject({
      themeId: 'nord',
      fontSans: 'geometric',
      fontMono: 'jetbrains',
      fontSize: 'compact',
    });
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/ui/prefs',
      expect.objectContaining({
        method: 'POST',
        body: JSON.stringify({ accent_theme: 'nord' }),
      }),
    );
  });
});

describe('i18n', () => {
  const originalFetch = globalThis.fetch;

  afterEach(() => {
    globalThis.fetch = originalFetch;
    vi.restoreAllMocks();
  });

  it('loads ru.json lazily, formats %s placeholders, and switches tr() language', async () => {
    const fetchMock = vi.fn(async () =>
      mockJsonResponse({
        'Successful queries: %s / %s': 'Успешных запросов: %s / %s',
      }),
    );
    globalThis.fetch = fetchMock as typeof fetch;

    await initI18n('ru');
    expect(getLang()).toBe('ru');
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(t('Successful queries: %s / %s', 12, 12)).toBe(
      'Успешных запросов: 12 / 12',
    );
    expect(tr('Дашборд', 'Dashboard')).toBe('Дашборд');

    await setLang('en');
    expect(getLang()).toBe('en');
    expect(t('Successful queries: %s / %s', 12, 12)).toBe(
      'Successful queries: 12 / 12',
    );
    expect(tr('Дашборд', 'Dashboard')).toBe('Dashboard');
  });
});

describe('appStore, modalStore, toastStore', () => {
  it('updates subscribers cleanly', () => {
    const listener = vi.fn();
    const unsub = appStore.subscribe(listener);
    appStore.setState({ activeNav: 'routing', uiMode: 'advanced' });
    expect(appStore.getState().activeNav).toBe('routing');
    expect(appStore.getState().uiMode).toBe('advanced');
    expect(listener).toHaveBeenCalledTimes(1);
    unsub();

    const id = modalStore.openModal({ title: 'Test' });
    expect(modalStore.getModals()).toHaveLength(1);
    modalStore.closeModal(id);
    expect(modalStore.getModals()).toHaveLength(0);

    const toastId = toastStore.showToast('Saved', 'success', 0);
    expect(toastStore.getToasts()).toHaveLength(1);
    toastStore.dismissToast(toastId);
    expect(toastStore.getToasts()).toHaveLength(0);
  });
});

describe('draftStore.applyAll', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('saves secrets before applyBatch and promotes committed secrets if applyBatch fails', async () => {
    draftStore.initBaseline({
      settings: { dns_type: 'udp', clash_api_secret: '[REDACTED]' },
    });
    draftStore.setField('settings', 'dns_type', 'doh');
    draftStore.setField('settings', 'clash_api_secret', 'new-secret');

    const callOrder: string[] = [];
    vi.spyOn(endpoints.secrets, 'save').mockImplementation(async () => {
      callOrder.push('secrets');
      return { ok: true, updated: ['clash_api_secret'], applied: true };
    });
    vi.spyOn(endpoints.config, 'applyBatch').mockImplementation(async () => {
      callOrder.push('batch');
      return { ok: false, error: 'batch failed' };
    });

    await expect(draftStore.applyAll()).rejects.toThrow('batch failed');
    expect(callOrder).toEqual(['secrets', 'batch']);
    expect(draftStore.getField('settings', 'clash_api_secret')).toBe('[REDACTED]');
    expect(
      draftStore.getDiffItems().some((d) => d.key === 'clash_api_secret'),
    ).toBe(false);
    expect(draftStore.getDiffItems().some((d) => d.key === 'dns_type')).toBe(true);
  });

  it('throws reload error when applyBatch saves revision with applied=false', async () => {
    draftStore.initBaseline({ settings: { dns_type: 'udp' } });
    draftStore.setField('settings', 'dns_type', 'doh');

    vi.spyOn(endpoints.config, 'applyBatch').mockResolvedValue({
      ok: true,
      revision_id: 'rev-42',
      applied: false,
      reload_error: 'core check failed',
    });

    await expect(draftStore.applyAll()).rejects.toThrow('core check failed');
    expect(draftStore.getDiffItems()).toHaveLength(0);
    expect(draftStore.getField('settings', 'dns_type')).toBe('doh');
  });
});
