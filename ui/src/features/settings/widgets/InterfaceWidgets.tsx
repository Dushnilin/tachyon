import { useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { SidebarPos, UiMode } from '../../../api/types';
import { IconPalette } from '../../../components/Icons';
import { Switch } from '../../../components/Switch';
import { openThemeModal } from '../../../components/ThemeModal';
import { tr } from '../../../i18n';
import { appStore, useAppSelector } from '../../../store/appStore';
import { draftStore, useDraft } from '../../../store/draftStore';
import { showToast } from '../../../store/toastStore';

export function UiQuickControlsWidget() {
  const uiMode = useAppSelector((s) => s.uiMode);
  const uiPrefs = useAppSelector((s) => s.uiPrefs);

  const persist = async (patch: Record<string, unknown>) => {
    const nextPrefs = { ...appStore.getState().uiPrefs, ...patch };
    appStore.setState({
      uiPrefs: nextPrefs,
      uiMode:
        patch.ui_mode === 'advanced'
          ? 'advanced'
          : patch.ui_mode === 'simple'
            ? 'simple'
            : appStore.getState().uiMode,
    });
    try {
      await endpoints.prefs.save(patch);
    } catch (err) {
      showToast(err instanceof Error
            ? err.message
            : tr('Не удалось сохранить настройку интерфейса', 'Failed to save UI preference'), 'error');
    }
  };

  return (
    <div class="ty-stack">
      <div class="ty-row" style={{ flexWrap: 'wrap', gap: '8px' }}>
        <span class="ty-muted" style={{ fontSize: '12px', minWidth: '120px' }}>
          {tr('Режим интерфейса', 'Interface mode')}
        </span>
        {(['simple', 'advanced'] as UiMode[]).map((mode) => (
          <button
            key={mode}
            type="button"
            class={`btn btn-sm ${uiMode === mode ? 'btn-primary' : ''}`}
            onClick={() => void persist({ ui_mode: mode })}
          >
            {mode === 'simple'
              ? tr('Простой', 'Simple')
              : tr('Расширенный', 'Advanced')}
          </button>
        ))}
      </div>
      <div class="ty-row" style={{ flexWrap: 'wrap', gap: '8px' }}>
        <span class="ty-muted" style={{ fontSize: '12px', minWidth: '120px' }}>
          {tr('Позиция меню', 'Menu position')}
        </span>
        {(['left', 'top', 'right'] as SidebarPos[]).map((pos) => (
          <button
            key={pos}
            type="button"
            class={`btn btn-sm ${(uiPrefs.sidebar_pos ?? 'left') === pos ? 'btn-primary' : ''}`}
            onClick={() => void persist({ sidebar_pos: pos })}
          >
            {pos === 'left'
              ? tr('Слева', 'Left')
              : pos === 'top'
                ? tr('Сверху', 'Top')
                : tr('Справа', 'Right')}
          </button>
        ))}
      </div>
      <div class="ty-row" style={{ flexWrap: 'wrap', gap: '16px' }}>
        <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
          <Switch
            checked={Boolean(uiPrefs.sidebar_collapsed)}
            onChange={(next) => void persist({ sidebar_collapsed: next })}
          />
          {tr('Свернуть боковое меню', 'Collapse sidebar')}
        </label>
        <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
          <Switch
            checked={Boolean(uiPrefs.topbar_collapsed)}
            onChange={(next) => void persist({ topbar_collapsed: next })}
          />
          {tr('Компактная верхняя панель', 'Compact top bar')}
        </label>
      </div>
    </div>
  );
}

export function UiThemeWidget() {
  return (
    <div>
      <button type="button" class="btn btn-sm" onClick={() => openThemeModal()}>
        <IconPalette size={14} />
        {tr('Настроить тему оформления', 'Customize theme')}
      </button>
    </div>
  );
}

export function PanelAuthWidget() {
  const metaAuthEnabled = useAppSelector((s) => s.meta?.auth_enabled);
  const metaAuthMode = useAppSelector((s) => s.meta?.auth_mode);
  const [authEnabled, setAuthEnabled] = useState<boolean>(metaAuthEnabled ?? true);
  const [authMode, setAuthMode] = useState<'luci' | 'custom'>(
    metaAuthMode === 'custom' ? 'custom' : 'luci',
  );
  const [username, setUsername] = useState('admin');
  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [busy, setBusy] = useState(false);

  const handleSave = async () => {
    if (authMode === 'custom' && newPassword && newPassword !== confirm) {
      showToast(tr('Пароли не совпадают', 'Passwords do not match'), 'error');
      return;
    }
    setBusy(true);
    try {
      const resp = await endpoints.auth.updateCredentials({
        auth_enabled: authEnabled,
        auth_mode: authMode,
        username: username.trim() || 'admin',
        ...(newPassword ? { new_password: newPassword } : {}),
        ...(currentPassword ? { current_password: currentPassword } : {}),
      });
      if (resp.ok === false) {
        throw new Error(resp.error || 'Failed to update credentials');
      }
      setCurrentPassword('');
      setNewPassword('');
      setConfirm('');
      showToast(tr('Параметры входа обновлены', 'Login credentials updated'), 'success');
    } catch (err) {
      showToast(err instanceof Error
            ? err.message
            : tr('Ошибка сохранения учётных данных', 'Failed to save credentials'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="tachyon-settings-list-card">
      <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
        <Switch
          checked={authEnabled}
          onChange={(next) => setAuthEnabled(next)}
        />
        {tr('Требовать вход в панель', 'Require panel authentication')}
      </label>
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <button
          type="button"
          class={`btn btn-sm ${authMode === 'luci' ? 'btn-primary' : ''}`}
          onClick={() => setAuthMode('luci')}
        >
          {tr('Учётные данные роутера (LuCI)', 'Router (LuCI) credentials')}
        </button>
        <button
          type="button"
          class={`btn btn-sm ${authMode === 'custom' ? 'btn-primary' : ''}`}
          onClick={() => setAuthMode('custom')}
        >
          {tr('Отдельный логин и пароль', 'Separate login & password')}
        </button>
      </div>
      <div class="tachyon-stream-settings-grid">
        <input
          type="password"
          class="ty-input"
          value={currentPassword}
          aria-label={tr('Текущий пароль', 'Current password')}
          placeholder={tr('Текущий пароль (для подтверждения)', 'Current password (required to change)')}
          onInput={(e) => setCurrentPassword((e.currentTarget as HTMLInputElement).value)}
        />
        {authMode === 'custom' && (
          <>
            <input
              type="text"
              class="ty-input"
              value={username}
              aria-label={tr('Логин', 'Username')}
              placeholder={tr('Логин', 'Username')}
              onInput={(e) => setUsername((e.currentTarget as HTMLInputElement).value)}
            />
            <input
              type="password"
              class="ty-input"
              value={newPassword}
              aria-label={tr('Новый пароль', 'New password')}
              placeholder={tr('Новый пароль', 'New password')}
              onInput={(e) => setNewPassword((e.currentTarget as HTMLInputElement).value)}
            />
            <input
              type="password"
              class="ty-input"
              value={confirm}
              aria-label={tr('Подтверждение пароля', 'Confirm password')}
              placeholder={tr('Подтверждение пароля', 'Confirm password')}
              onInput={(e) => setConfirm((e.currentTarget as HTMLInputElement).value)}
            />
          </>
        )}
      </div>
      <div>
        <button
          type="button"
          class="btn btn-primary btn-sm"
          disabled={busy}
          onClick={() => void handleSave()}
        >
          {tr('Применить авторизацию', 'Apply login settings')}
        </button>
      </div>
    </div>
  );
}

const DASHBOARD_PRESETS = [
  { id: 'standard', ru: 'Стандартный', en: 'Standard' },
  { id: 'compact', ru: 'Компактный', en: 'Compact' },
  { id: 'ops', ru: 'Мониторинг', en: 'Operations' },
  { id: 'minimal', ru: 'Минимальный', en: 'Minimal' },
  { id: 'wide', ru: 'Широкий', en: 'Wide' },
] as const;

export function DashboardLayoutWidget() {
  useDraft();
  const selected = String(draftStore.getField('settings', 'dashboard_preset') ?? 'standard');

  const pick = (presetId: string) => {
    draftStore.setField('settings', 'dashboard_preset', presetId);
  };

  return (
    <div class="tachyon-settings-list-card">
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        {DASHBOARD_PRESETS.map((p) => (
          <button
            key={p.id}
            type="button"
            class={`btn btn-sm ${selected === p.id ? 'btn-primary' : ''}`}
            onClick={() => pick(p.id)}
          >
            {tr(p.ru, p.en)}
          </button>
        ))}
      </div>
      <span class="ty-muted" style={{ fontSize: '12px' }}>
        {tr(
          'Пресет применяется к дашборду после нажатия «Сохранить и применить».',
          'Preset applies to the dashboard after clicking Save & Apply.',
        )}
      </span>
    </div>
  );
}

const TAB_ITEMS: Array<{ id: string; flag: string; ru: string; en: string }> = [
  { id: 'dashboard', flag: 'show_tab_dashboard', ru: 'Дашборд', en: 'Dashboard' },
  { id: 'section', flag: 'show_tab_section', ru: 'Секции маршрутов', en: 'Routing Sections' },
  /* @tachyon-full-only:start */
  { id: 'server', flag: 'show_tab_server', ru: 'Серверы', en: 'Servers' },
  { id: 'profile', flag: 'show_tab_profile', ru: 'Семейные профили', en: 'Profiles' },
  { id: 'schedule', flag: 'show_tab_schedule', ru: 'Родительский контроль', en: 'Schedules' },
  { id: 'guest_mode', flag: 'show_tab_guest_mode', ru: 'Гостевой режим', en: 'Guest Mode' },
  /* @tachyon-full-only:end */
  { id: 'local_devices', flag: 'show_tab_local_devices', ru: 'Устройства', en: 'Devices' },
  { id: 'monitoring', flag: 'show_tab_monitoring', ru: 'Мониторинг', en: 'Monitoring' },
  { id: 'diagnostic', flag: 'show_tab_diagnostic', ru: 'Диагностика', en: 'Diagnostics' },
  { id: 'updates', flag: 'show_tab_updates', ru: 'Компоненты', en: 'Components' },
  /* @tachyon-full-only:start */
  { id: 'telegram', flag: 'show_tab_telegram', ru: 'Telegram-бот', en: 'Telegram Bot' },
  /* @tachyon-full-only:end */
];

export function TabsOrderWidget() {
  useDraft();
  const rawOrder = draftStore.getField('settings', 'tab_order');
  const order = Array.isArray(rawOrder)
    ? (rawOrder as string[])
    : TAB_ITEMS.map((t) => t.id);

  const move = (idx: number, dir: -1 | 1) => {
    const target = idx + dir;
    if (target < 0 || target >= order.length) return;
    const next = [...order];
    [next[idx], next[target]] = [next[target], next[idx]];
    draftStore.setField('settings', 'tab_order', next);
  };

  const orderedDefs = [
    ...order
      .map((id) => TAB_ITEMS.find((t) => t.id === id))
      .filter((x): x is (typeof TAB_ITEMS)[number] => Boolean(x)),
    ...TAB_ITEMS.filter((t) => !order.includes(t.id)),
  ];

  return (
    <div class="tachyon-settings-list-card">
      {orderedDefs.map((tab, idx) => {
        const visible = draftStore.getField('settings', tab.flag) !== false;
        return (
          <div
            key={tab.id}
            class="ty-row"
            style={{ justifyContent: 'space-between', gap: '8px' }}
          >
            <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
              <Switch
                checked={visible}
                onChange={(next) => draftStore.setField('settings', tab.flag, next)}
              />
              {tr(tab.ru, tab.en)}
            </label>
            <div class="ty-row" style={{ gap: '4px' }}>
              <button
                type="button"
                class="btn btn-sm"
                disabled={idx === 0}
                aria-label={tr('Выше', 'Move up')}
                onClick={() => move(idx, -1)}
              >
                ↑
              </button>
              <button
                type="button"
                class="btn btn-sm"
                disabled={idx === orderedDefs.length - 1}
                aria-label={tr('Ниже', 'Move down')}
                onClick={() => move(idx, 1)}
              >
                ↓
              </button>
            </div>
          </div>
        );
      })}
    </div>
  );
}

const COMPONENT_CARDS = [
  { id: 'tachyon', ru: 'Tachyon', en: 'Tachyon' },
  { id: 'tachyon-core', ru: 'Tachyon Core', en: 'Tachyon Core' },
  { id: 'rulesets', ru: 'Списки правил (.trs)', en: 'Rule sets (.trs)' },
];

export function ComponentsVisibilityWidget() {
  useDraft();
  const hiddenRaw = draftStore.getField('settings', 'hidden_tabs');
  const hidden = Array.isArray(hiddenRaw) ? (hiddenRaw as string[]) : [];

  const toggle = (cardId: string, show: boolean) => {
    const key = `comp:${cardId}`;
    const next = show
      ? hidden.filter((h) => h !== key)
      : hidden.includes(key)
        ? hidden
        : [...hidden, key];
    draftStore.setField('settings', 'hidden_tabs', next);
  };

  return (
    <div class="tachyon-settings-list-card">
      {COMPONENT_CARDS.map((card) => {
        const key = `comp:${card.id}`;
        return (
          <label
            key={card.id}
            class="ty-row"
            style={{ justifyContent: 'space-between', fontSize: '12.5px' }}
          >
            <span>{tr(card.ru, card.en)}</span>
            <Switch
              checked={!hidden.includes(key)}
              onChange={(show) => toggle(card.id, show)}
            />
          </label>
        );
      })}
    </div>
  );
}
