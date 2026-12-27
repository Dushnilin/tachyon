import { useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { SidebarPos, UiMode } from '../../../api/types';
import { IconEye, IconPalette, IconPlus } from '../../../components/Icons';
import { Switch } from '../../../components/Switch';
import {
  applyAndBroadcastTheme,
  openThemeBuilderLazy,
  openThemeModal,
  useActiveTheme,
} from '../../../components/ThemeModal';
import { tr } from '../../../i18n';
import { appStore, isFullFeatureAvailable, useAppSelector } from '../../../store/appStore';
import { draftStore, useDraft } from '../../../store/draftStore';
import { showToast } from '../../../store/toastStore';
import { loadThemeConfig } from '../../../theme/engine';
import type {
  DashboardLayoutConfig,
  DashboardWidgetId,
  DashboardWidgetPlacement,
} from '../../dashboard/helpers';

export function UiQuickControlsWidget() {
  const uiMode = useAppSelector((s) => s.uiMode);
  const uiPrefs = useAppSelector((s) => s.uiPrefs);

  const sidebarPos: SidebarPos = uiPrefs.sidebar_pos === 'left' || uiPrefs.sidebar_pos === 'right'
    ? 'left'
    : 'top';
  const sidebarCollapsed = Boolean(uiPrefs.sidebar_collapsed);
  const topbarCollapsed = Boolean(uiPrefs.topbar_collapsed);
  const layoutWidth = uiPrefs.layout_width === 'full' ? 'full' : 'compact';

  const persist = async (patch: Record<string, unknown>) => {
    const cur = appStore.getState();
    const nextPrefs = { ...cur.uiPrefs, ...patch };
    appStore.setState({
      uiPrefs: nextPrefs,
      uiMode:
        patch.ui_mode === 'advanced'
          ? 'advanced'
          : patch.ui_mode === 'simple'
            ? 'simple'
            : cur.uiMode,
    });
    try {
      if (typeof localStorage !== 'undefined') {
        if (typeof patch.ui_mode === 'string') localStorage.setItem('tachyon_ui_mode_v1', patch.ui_mode);
        if (typeof patch.sidebar_pos === 'string') localStorage.setItem('tachyon_sidebar_pos_v1', patch.sidebar_pos);
        if (typeof patch.layout_width === 'string') localStorage.setItem('tachyon_layout_width_v1', patch.layout_width);
        if (typeof patch.sidebar_collapsed === 'boolean') localStorage.setItem('tachyon_sidebar_collapsed_v1', String(patch.sidebar_collapsed));
        if (typeof patch.topbar_collapsed === 'boolean') localStorage.setItem('tachyon_topbar_collapsed_v1', String(patch.topbar_collapsed));
      }
    } catch {
      // Ignore storage quota errors.
    }
    try {
      await endpoints.prefs.save(patch);
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось сохранить настройку интерфейса', 'Failed to save UI preference'),
        'error',
      );
    }
  };

  return (
    <div class="tachyon-ui-quick-controls" data-ui-quick-controls>
      <div class="tachyon-ui-quick-card">
        <div class="tachyon-ui-quick-card__title">
          {tr('Режим интерфейса', 'Interface mode')}
        </div>
        <div class="tachyon-ui-quick-card__desc">
          {tr(
            'Обычный скрывает низкоуровневые параметры, расширенный открывает все настройки.',
            'Simple hides low-level options; Advanced exposes all controls.',
          )}
        </div>
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          {(['simple', 'advanced'] as UiMode[]).map((mode) => (
            <button
              key={mode}
              type="button"
              class={`btn btn-sm ${uiMode === mode ? 'btn-primary' : ''}`}
              onClick={() => void persist({ ui_mode: mode })}
            >
              {mode === 'simple'
                ? tr('Обычный', 'Simple')
                : tr('Расширенный', 'Advanced')}
            </button>
          ))}
        </div>
      </div>

      <div class="tachyon-ui-quick-card">
        <div class="tachyon-ui-quick-card__title">
          {tr('Расположение и вид навигации', 'Navigation layout')}
        </div>
        <div class="tachyon-ui-quick-card__desc">
          {tr(
            'Боковое меню слева (полное или значки) либо верхняя горизонтальная полоса.',
            'Left sidebar (full or icon rail) or top horizontal navigation bar.',
          )}
        </div>
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          <button
            type="button"
            class={`btn btn-sm ${sidebarPos === 'left' && !sidebarCollapsed ? 'btn-primary' : ''}`}
            onClick={() => void persist({ sidebar_pos: 'left', sidebar_collapsed: false })}
          >
            {tr('Слева (полное)', 'Left (full)')}
          </button>
          <button
            type="button"
            class={`btn btn-sm ${sidebarPos === 'left' && sidebarCollapsed ? 'btn-primary' : ''}`}
            onClick={() => void persist({ sidebar_pos: 'left', sidebar_collapsed: true })}
          >
            {tr('Слева (значки)', 'Left (icons)')}
          </button>
          <button
            type="button"
            class={`btn btn-sm ${sidebarPos === 'top' ? 'btn-primary' : ''}`}
            onClick={() => void persist({ sidebar_pos: 'top' })}
          >
            {tr('Сверху', 'Top')}
          </button>
        </div>
      </div>

      {sidebarPos === 'left' && (
        <div class="tachyon-ui-quick-card">
          <div class="tachyon-ui-quick-card__title">
            {tr('Верхняя панель инструментов', 'Top toolbar')}
          </div>
          <div class="tachyon-ui-quick-card__desc">
            {tr(
              'Развёрнутая панель со всеми кнопками или компактный режим.',
              'Expanded toolbar with all quick actions or compact collapsed view.',
            )}
          </div>
          <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
            <button
              type="button"
              class={`btn btn-sm ${!topbarCollapsed ? 'btn-primary' : ''}`}
              onClick={() => void persist({ topbar_collapsed: false })}
            >
              {tr('Развёрнута', 'Expanded')}
            </button>
            <button
              type="button"
              class={`btn btn-sm ${topbarCollapsed ? 'btn-primary' : ''}`}
              onClick={() => void persist({ topbar_collapsed: true })}
            >
              {tr('Компактная', 'Compact')}
            </button>
          </div>
        </div>
      )}

      <div class="tachyon-ui-quick-card">
        <div class="tachyon-ui-quick-card__title">
          {tr('Ширина интерфейса', 'Interface width')}
        </div>
        <div class="tachyon-ui-quick-card__desc">
          {tr(
            'Компактный контейнер 1360px по центру или растягивание на весь экран.',
            'Centered 1360px container or full-bleed viewport width.',
          )}
        </div>
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          <button
            type="button"
            class={`btn btn-sm ${layoutWidth === 'compact' ? 'btn-primary' : ''}`}
            onClick={() => void persist({ layout_width: 'compact' })}
          >
            {tr('Компактная (1360px)', 'Compact (1360px)')}
          </button>
          <button
            type="button"
            class={`btn btn-sm ${layoutWidth === 'full' ? 'btn-primary' : ''}`}
            onClick={() => void persist({ layout_width: 'full' })}
          >
            {tr('Во всю ширину', 'Full width')}
          </button>
        </div>
      </div>
    </div>
  );
}

export function UiThemeWidget() {
  const activeTheme = useActiveTheme();
  const [cfg, setCfg] = useState(() => loadThemeConfig());

  const modeLabel =
    cfg.mode === 'system'
      ? tr('Как в браузере', 'Follow browser')
      : cfg.mode === 'schedule'
        ? `${tr('По расписанию', 'Schedule')} (${cfg.scheduleStart}–${cfg.scheduleEnd})`
        : tr('Вручную', 'Manual');

  const toggleAnim = (checked: boolean) => {
    setCfg((prev) => ({ ...prev, bgAnimation: checked }));
    void applyAndBroadcastTheme({ bgAnimation: checked });
  };

  return (
    <div class="tachyon-settings-list-card" data-theme-settings-card>
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '10px' }}>
        <div class="ty-row" style={{ gap: '10px', flexWrap: 'wrap' }}>
          <span
            class="tachyon-theme-pill-dot"
            style={{ width: '12px', height: '12px', background: activeTheme.colors.accent }}
          />
          <div>
            <div style={{ fontSize: '13px', fontWeight: 600 }}>{activeTheme.name}</div>
            <div class="ty-muted" style={{ fontSize: '11.5px' }}>
              {activeTheme.scheme === 'light' ? tr('Светлая', 'Light') : tr('Тёмная', 'Dark')} · {modeLabel}
            </div>
          </div>
        </div>
        <label class="ty-row" style={{ gap: '8px', fontSize: '12px' }}>
          <Switch checked={cfg.bgAnimation} onChange={toggleAnim} />
          {tr('Анимация фона', 'Background animation')}
        </label>
      </div>
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <button type="button" class="btn btn-sm btn-primary" onClick={() => openThemeModal()}>
          <IconPalette size={14} />
          <span>{tr('Настроить тему оформления', 'Customize theme')}</span>
        </button>
        <button
          type="button"
          class="btn btn-sm"
          onClick={() => openThemeBuilderLazy({ openJsonInitially: true })}
        >
          {tr('Импорт JSON', 'Import JSON')}
        </button>
        <button
          type="button"
          class="btn btn-sm"
          onClick={() => openThemeBuilderLazy()}
        >
          <IconPlus size={13} />
          <span>{tr('Своя тема', 'Custom theme')}</span>
        </button>
      </div>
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
  const [revealCurrent, setRevealCurrent] = useState(false);
  const [revealNew, setRevealNew] = useState(false);
  const [revealConfirm, setRevealConfirm] = useState(false);
  const [statusError, setStatusError] = useState('');
  const [statusOk, setStatusOk] = useState('');
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let active = true;
    endpoints.auth
      .status()
      .then((st) => {
        if (!active) return;
        if (typeof st.auth_enabled === 'boolean') setAuthEnabled(st.auth_enabled);
        if (st.auth_mode === 'custom' || st.auth_mode === 'luci') {
          setAuthMode(st.auth_mode);
        }
        if (typeof st.username === 'string' && st.username.trim()) {
          setUsername(st.username.trim());
        }
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, []);

  const badgeText = !authEnabled
    ? tr('Защита отключена', 'Protection disabled')
    : authMode === 'custom'
      ? tr('Отдельный пароль', 'Custom password')
      : tr('Пароль роутера (LuCI)', 'Router password (LuCI)');
  const badgeClass = !authEnabled
    ? 'tachyon-auth-badge is-warn'
    : 'tachyon-auth-badge is-ok';

  const handleSave = async () => {
    setStatusError('');
    setStatusOk('');
    if (authMode === 'custom' && newPassword) {
      if (newPassword.length < 4) {
        setStatusError(tr('Новый пароль должен быть не короче 4 символов', 'New password must be at least 4 characters'));
        return;
      }
      if (newPassword !== confirm) {
        setStatusError(tr('Пароли не совпадают', 'Passwords do not match'));
        return;
      }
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
        throw new Error(resp.error || tr('Не удалось обновить параметры входа', 'Failed to update credentials'));
      }
      setCurrentPassword('');
      setNewPassword('');
      setConfirm('');
      setStatusOk(tr('Параметры входа обновлены', 'Login credentials updated'));
      showToast(tr('Параметры входа обновлены', 'Login credentials updated'), 'success');
    } catch (err) {
      const msg =
        err instanceof Error
          ? err.message
          : tr('Ошибка сохранения учётных данных', 'Failed to save credentials');
      setStatusError(msg);
      showToast(msg, 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="tachyon-auth-card" data-panel-auth-card>
      <div class="tachyon-auth-header">
        <div>
          <div class="tachyon-auth-title">
            {tr('Авторизация панели', 'Panel authentication')}
          </div>
          <div class="tachyon-auth-sub">
            {tr(
              'Используйте учётные данные роутера (LuCI) или задайте отдельный логин и пароль для входа.',
              'Use router (LuCI) credentials or configure a separate login and password.',
            )}
          </div>
        </div>
        <span class={badgeClass} data-panel-auth-badge>
          {badgeText}
        </span>
      </div>

      {!authEnabled && (
        <div class="tachyon-auth-warn" role="alert">
          {tr(
            'Внимание: вход без пароля открывает управление маршрутизацией всем устройствам в сети.',
            'Warning: disabling authentication exposes routing controls to every device on the network.',
          )}
        </div>
      )}

      <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
        <Switch checked={authEnabled} onChange={(next) => setAuthEnabled(next)} />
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

      <div class="tachyon-auth-fields">
        <div class="tachyon-auth-field">
          <span class="tachyon-auth-label">{tr('Текущий пароль', 'Current password')}</span>
          <div class="tachyon-auth-pw-wrap">
            <input
              type={revealCurrent ? 'text' : 'password'}
              class="ty-input"
              autoComplete="current-password"
              data-lpignore="true"
              value={currentPassword}
              aria-label={tr('Текущий пароль', 'Current password')}
              placeholder={tr('Для подтверждения изменений', 'Required to apply changes')}
              onInput={(e) => setCurrentPassword((e.currentTarget as HTMLInputElement).value)}
            />
            <button
              type="button"
              class="btn btn-sm"
              aria-label={tr('Показать пароль', 'Toggle password visibility')}
              onClick={() => setRevealCurrent((v) => !v)}
            >
              <IconEye size={14} />
            </button>
          </div>
        </div>
        {authMode === 'custom' && (
          <>
            <div class="tachyon-auth-field">
              <span class="tachyon-auth-label">{tr('Логин', 'Username')}</span>
              <input
                type="text"
                class="ty-input"
                autoComplete="off"
                value={username}
                aria-label={tr('Логин', 'Username')}
                placeholder={tr('Логин', 'Username')}
                onInput={(e) => setUsername((e.currentTarget as HTMLInputElement).value)}
              />
            </div>
            <div class="tachyon-auth-field">
              <span class="tachyon-auth-label">{tr('Новый пароль', 'New password')}</span>
              <div class="tachyon-auth-pw-wrap">
                <input
                  type={revealNew ? 'text' : 'password'}
                  class="ty-input"
                  autoComplete="new-password"
                  data-lpignore="true"
                  value={newPassword}
                  aria-label={tr('Новый пароль', 'New password')}
                  placeholder={tr('Минимум 4 символа', 'At least 4 characters')}
                  onInput={(e) => setNewPassword((e.currentTarget as HTMLInputElement).value)}
                />
                <button
                  type="button"
                  class="btn btn-sm"
                  aria-label={tr('Показать новый пароль', 'Toggle new password visibility')}
                  onClick={() => setRevealNew((v) => !v)}
                >
                  <IconEye size={14} />
                </button>
              </div>
            </div>
            <div class="tachyon-auth-field">
              <span class="tachyon-auth-label">{tr('Подтверждение пароля', 'Confirm password')}</span>
              <div class="tachyon-auth-pw-wrap">
                <input
                  type={revealConfirm ? 'text' : 'password'}
                  class="ty-input"
                  autoComplete="new-password"
                  data-lpignore="true"
                  value={confirm}
                  aria-label={tr('Подтверждение пароля', 'Confirm password')}
                  placeholder={tr('Повторите новый пароль', 'Repeat new password')}
                  onInput={(e) => setConfirm((e.currentTarget as HTMLInputElement).value)}
                />
                <button
                  type="button"
                  class="btn btn-sm"
                  aria-label={tr('Показать подтверждение', 'Toggle confirm password visibility')}
                  onClick={() => setRevealConfirm((v) => !v)}
                >
                  <IconEye size={14} />
                </button>
              </div>
            </div>
          </>
        )}
      </div>

      {statusError && (
        <div class="tachyon-auth-error" role="alert">
          {statusError}
        </div>
      )}
      {statusOk && (
        <div class="tachyon-auth-success" role="status">
          {statusOk}
        </div>
      )}

      <div class="tachyon-auth-actions">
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

interface WidgetCatalogMeta {
  id: DashboardWidgetId;
  ru: string;
  en: string;
  views: ReadonlyArray<{ id: string; ru: string; en: string }>;
}

const DASHBOARD_WIDGET_META: readonly WidgetCatalogMeta[] = [
  {
    id: 'kpi',
    ru: 'Сводные метрики (KPI)',
    en: 'Summary Metrics (KPI)',
    views: [
      { id: 'cards', ru: 'Карточки со спарклайнами', en: 'Sparkline Cards' },
      { id: 'compact_strip', ru: 'Компактная лента', en: 'Compact Strip' },
      { id: 'stat_pills', ru: 'Крупные плитки', en: 'Stat Tiles' },
      { id: 'glass_telemetry', ru: 'Телеметрические капсулы', en: 'Telemetry Capsules' },
      { id: 'minimal_counters', ru: 'Строгие счётчики', en: 'Minimal Counters' },
    ],
  },
  {
    id: 'routing_sections',
    ru: 'Секции маршрутизации',
    en: 'Routing Sections',
    views: [
      { id: 'rows', ru: 'Строки (Таблица)', en: 'Rows (Table)' },
      { id: 'cards_grid', ru: 'Сетка карточек (Bento)', en: 'Bento Cards Grid' },
      { id: 'compact_tiles', ru: 'Мини-плитки', en: 'Compact Tiles' },
      { id: 'protocol_matrix', ru: 'Матрица протоколов', en: 'Protocol Matrix' },
    ],
  },
  {
    id: 'traffic_chart',
    ru: 'Монитор трафика',
    en: 'Traffic Monitor',
    views: [
      { id: 'area', ru: 'Волновой график (Area)', en: 'Wave Chart (Area)' },
      { id: 'bars', ru: 'Гистограмма', en: 'Histogram Bars' },
      { id: 'gauges', ru: 'Спидометры', en: 'Speed Gauges' },
      { id: 'dual_telemetry', ru: 'Цифровое табло', en: 'Dual Telemetry' },
    ],
  },
  {
    id: 'system_status',
    ru: 'Сводка и статус системы',
    en: 'System Status & Summary',
    views: [
      { id: 'card', ru: 'Карточка', en: 'Card' },
      { id: 'tiles', ru: 'Плитки 2×2', en: '2×2 Tiles' },
      { id: 'banner', ru: 'Горизонтальный баннер', en: 'Horizontal Banner' },
      { id: 'cockpit_hud', ru: 'Панель (HUD)', en: 'Cockpit HUD' },
    ],
  },
  {
    id: 'router_services',
    ru: 'Службы роутера',
    en: 'Router Services',
    views: [
      { id: 'strip', ru: 'Горизонтальная лента', en: 'Horizontal Strip' },
      { id: 'cards', ru: 'Карточки служб', en: 'Service Cards' },
      { id: 'minimal', ru: 'Мини-пилюли', en: 'Minimal Pills' },
      { id: 'resource_bars', ru: 'Шкалы памяти (RAM)', en: 'RAM Resource Bars' },
    ],
  },
  {
    id: 'active_clients',
    ru: 'Активные клиенты и домены',
    en: 'Active Clients & Domains',
    views: [
      { id: 'collapsible', ru: 'Сворачиваемый список', en: 'Collapsible List' },
      { id: 'expanded', ru: 'Развёрнутая таблица', en: 'Expanded Table' },
      { id: 'domains_focus', ru: 'Топ доменов + чипы', en: 'Top Domains + Chips' },
      { id: 'client_cards', ru: 'Карточки устройств', en: 'Device Cards' },
    ],
  },
  {
    id: 'inbounds',
    ru: 'Входящие серверы (Inbounds)',
    en: 'Inbound Servers',
    views: [
      { id: 'collapsible', ru: 'Сворачиваемая панель', en: 'Collapsible Panel' },
      { id: 'expanded_cards', ru: 'Карточки серверов', en: 'Expanded Cards' },
      { id: 'compact_chips', ru: 'Чипы портов', en: 'Port Chips' },
      { id: 'port_matrix', ru: 'Матрица портов', en: 'Port Matrix' },
    ],
  },
  {
    id: 'adblock',
    ru: 'Блокировка рекламы (Adblock)',
    en: 'Adblock & DNS Filter',
    views: [
      { id: 'compact_bar', ru: 'Лаконичная сводка', en: 'Compact Summary' },
      { id: 'top_domains', ru: 'Топ доменов', en: 'Top Domains' },
      { id: 'clients_focus', ru: 'По устройствам', en: 'By Devices' },
      { id: 'minimal_pill', ru: 'Минимальная плашка', en: 'Minimal Strip' },
    ],
  },
];

export const DASHBOARD_PRESETS: ReadonlyArray<{
  id: 'standard' | 'command_center' | 'noc_analytics' | 'bento_cards' | 'minimal_zen';
  ru: string;
  en: string;
  widgets: DashboardWidgetPlacement[];
}> = [
  {
    id: 'standard',
    ru: 'Классический',
    en: 'Standard',
    widgets: [
      { id: 'kpi', enabled: true, view: 'cards', width: 'full' },
      { id: 'traffic_chart', enabled: true, view: 'area', width: 'half' },
      { id: 'system_status', enabled: true, view: 'card', width: 'half' },
      { id: 'router_services', enabled: true, view: 'strip', width: 'full' },
      { id: 'inbounds', enabled: true, view: 'collapsible', width: 'full' },
      { id: 'adblock', enabled: true, view: 'compact_bar', width: 'full' },
      { id: 'active_clients', enabled: true, view: 'collapsible', width: 'full' },
      { id: 'routing_sections', enabled: true, view: 'rows', width: 'full' },
    ],
  },
  {
    id: 'command_center',
    ru: 'Центр управления',
    en: 'Command Center',
    widgets: [
      { id: 'routing_sections', enabled: true, view: 'rows', width: 'full' },
      { id: 'kpi', enabled: true, view: 'compact_strip', width: 'full' },
      { id: 'traffic_chart', enabled: true, view: 'gauges', width: 'half' },
      { id: 'system_status', enabled: true, view: 'tiles', width: 'half' },
      { id: 'router_services', enabled: true, view: 'minimal', width: 'full' },
      { id: 'adblock', enabled: true, view: 'compact_bar', width: 'half' },
      { id: 'inbounds', enabled: true, view: 'compact_chips', width: 'half' },
      { id: 'active_clients', enabled: true, view: 'collapsible', width: 'full' },
    ],
  },
  {
    id: 'noc_analytics',
    ru: 'Аналитика и Трафик',
    en: 'NOC Analytics',
    widgets: [
      { id: 'kpi', enabled: true, view: 'glass_telemetry', width: 'full' },
      { id: 'traffic_chart', enabled: true, view: 'bars', width: 'full' },
      { id: 'active_clients', enabled: true, view: 'client_cards', width: 'half' },
      { id: 'router_services', enabled: true, view: 'resource_bars', width: 'half' },
      { id: 'routing_sections', enabled: true, view: 'protocol_matrix', width: 'full' },
      { id: 'system_status', enabled: true, view: 'cockpit_hud', width: 'half' },
      { id: 'adblock', enabled: true, view: 'top_domains', width: 'half' },
      { id: 'inbounds', enabled: true, view: 'port_matrix', width: 'full' },
    ],
  },
  {
    id: 'bento_cards',
    ru: 'Плиточный Bento',
    en: 'Bento Cards',
    widgets: [
      { id: 'routing_sections', enabled: true, view: 'cards_grid', width: 'full' },
      { id: 'kpi', enabled: true, view: 'stat_pills', width: 'full' },
      { id: 'traffic_chart', enabled: true, view: 'dual_telemetry', width: 'half' },
      { id: 'system_status', enabled: true, view: 'tiles', width: 'half' },
      { id: 'router_services', enabled: true, view: 'cards', width: 'half' },
      { id: 'adblock', enabled: true, view: 'top_domains', width: 'half' },
      { id: 'active_clients', enabled: true, view: 'domains_focus', width: 'half' },
      { id: 'inbounds', enabled: true, view: 'expanded_cards', width: 'half' },
    ],
  },
  {
    id: 'minimal_zen',
    ru: 'Минимализм',
    en: 'Minimal Zen',
    widgets: [
      { id: 'kpi', enabled: true, view: 'minimal_counters', width: 'full' },
      { id: 'routing_sections', enabled: true, view: 'compact_tiles', width: 'full' },
      { id: 'system_status', enabled: true, view: 'banner', width: 'half' },
      { id: 'router_services', enabled: true, view: 'minimal', width: 'half' },
      { id: 'adblock', enabled: true, view: 'minimal_pill', width: 'full' },
      { id: 'traffic_chart', enabled: false, view: 'gauges', width: 'half' },
      { id: 'active_clients', enabled: false, view: 'collapsible', width: 'full' },
      { id: 'inbounds', enabled: false, view: 'compact_chips', width: 'full' },
    ],
  },
];

function resolveCurrentLayout(
  uiPrefsLayout: Record<string, unknown> | null | undefined,
  presetId: string,
): DashboardLayoutConfig {
  const basePreset =
    DASHBOARD_PRESETS.find((p) => p.id === presetId) ?? DASHBOARD_PRESETS[0];
  if (
    uiPrefsLayout &&
    Array.isArray(uiPrefsLayout.widgets) &&
    uiPrefsLayout.widgets.length > 0 &&
    String(uiPrefsLayout.preset ?? presetId) === presetId
  ) {
    const validIds = new Set(DASHBOARD_WIDGET_META.map((w) => w.id));
    const parsed: DashboardWidgetPlacement[] = [];
    for (const raw of uiPrefsLayout.widgets) {
      if (!raw || typeof raw !== 'object') continue;
      const rec = raw as Record<string, unknown>;
      const id = String(rec.id ?? '') as DashboardWidgetId;
      if (!validIds.has(id) || parsed.some((x) => x.id === id)) continue;
      parsed.push({
        id,
        enabled: rec.enabled !== false,
        width: rec.width === 'half' ? 'half' : 'full',
        view: typeof rec.view === 'string' && rec.view ? rec.view : 'default',
      });
    }
    for (const def of basePreset.widgets) {
      if (!parsed.some((x) => x.id === def.id)) parsed.push({ ...def });
    }
    return { preset: presetId, widgets: parsed };
  }
  return {
    preset: basePreset.id,
    widgets: basePreset.widgets.map((w) => ({ ...w })),
  };
}

export function DashboardLayoutWidget() {
  useDraft();
  const uiPrefs = useAppSelector((s) => s.uiPrefs);
  const selectedPreset = String(
    draftStore.getField('settings', 'dashboard_preset') ??
      (uiPrefs.dashboard_layout as { preset?: string } | null)?.preset ??
      'standard',
  );
  const layout = resolveCurrentLayout(
    uiPrefs.dashboard_layout as Record<string, unknown> | null | undefined,
    selectedPreset,
  );

  const commitLayout = (next: DashboardLayoutConfig) => {
    const curPrefs = appStore.getState().uiPrefs;
    appStore.setState({
      uiPrefs: {
        ...curPrefs,
        dashboard_layout: next as unknown as Record<string, unknown>,
      },
    });
    draftStore.setField('settings', 'dashboard_preset', next.preset);
    void endpoints.prefs
      .save({ dashboard_layout: next as unknown as Record<string, unknown> })
      .catch(() => undefined);
  };

  const pickPreset = (presetId: string) => {
    const preset =
      DASHBOARD_PRESETS.find((p) => p.id === presetId) ?? DASHBOARD_PRESETS[0];
    commitLayout({
      preset: preset.id,
      widgets: preset.widgets.map((w) => ({ ...w })),
    });
  };

  const updateWidget = (idx: number, patch: Partial<DashboardWidgetPlacement>) => {
    const nextWidgets = layout.widgets.map((w, i) =>
      i === idx ? { ...w, ...patch } : w,
    );
    commitLayout({ preset: 'custom', widgets: nextWidgets });
  };

  const moveWidget = (idx: number, dir: -1 | 1) => {
    const target = idx + dir;
    if (target < 0 || target >= layout.widgets.length) return;
    const nextWidgets = [...layout.widgets];
    [nextWidgets[idx], nextWidgets[target]] = [
      nextWidgets[target],
      nextWidgets[idx],
    ];
    commitLayout({ preset: 'custom', widgets: nextWidgets });
  };

  return (
    <div class="tachyon-settings-list-card" data-dashboard-layout-widget>
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        {DASHBOARD_PRESETS.map((p) => (
          <button
            key={p.id}
            type="button"
            data-dashboard-preset-btn={p.id}
            class={`btn btn-sm ${selectedPreset === p.id ? 'btn-primary' : ''}`}
            onClick={() => pickPreset(p.id)}
          >
            {tr(p.ru, p.en)}
          </button>
        ))}
      </div>

      <div class="ty-stack" style={{ gap: '6px' }} data-dashboard-widget-editor>
        {layout.widgets.map((w, idx) => {
          const meta = DASHBOARD_WIDGET_META.find((m) => m.id === w.id);
          return (
            <div key={w.id} class="tachyon-layout-widget-row" data-layout-widget-row={w.id}>
              <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px', minWidth: '170px', flex: '1 1 180px' }}>
                <input
                  type="checkbox"
                  checked={w.enabled}
                  onChange={(ev) =>
                    updateWidget(idx, {
                      enabled: (ev.currentTarget as HTMLInputElement).checked,
                    })
                  }
                />
                <span>{meta ? tr(meta.ru, meta.en) : w.id}</span>
              </label>

              <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                {meta && (
                  <select
                    class="ty-select"
                    style={{ width: 'auto', minHeight: '28px', fontSize: '11.5px', padding: '2px 24px 2px 8px' }}
                    aria-label={tr('Вид виджета', 'Widget view')}
                    value={w.view ?? meta.views[0].id}
                    onChange={(ev) =>
                      updateWidget(idx, {
                        view: (ev.currentTarget as HTMLSelectElement).value,
                      })
                    }
                  >
                    {meta.views.map((v) => (
                      <option key={v.id} value={v.id}>
                        {tr(v.ru, v.en)}
                      </option>
                    ))}
                  </select>
                )}

                <button
                  type="button"
                  class="btn btn-sm"
                  aria-label={tr('Переключить ширину', 'Toggle width')}
                  onClick={() =>
                    updateWidget(idx, {
                      width: w.width === 'half' ? 'full' : 'half',
                    })
                  }
                >
                  {w.width === 'half' ? '50%' : '100%'}
                </button>
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={idx === 0}
                  aria-label={tr('Выше', 'Move up')}
                  onClick={() => moveWidget(idx, -1)}
                >
                  ↑
                </button>
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={idx === layout.widgets.length - 1}
                  aria-label={tr('Ниже', 'Move down')}
                  onClick={() => moveWidget(idx, 1)}
                >
                  ↓
                </button>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}

interface TabOrderItemDef {
  id: string;
  flag: string;
  group: 'core' | 'routing' | 'clients' | 'analytics' | 'system';
  fixed?: boolean;
  fullOnly?: boolean;
  ru: string;
  en: string;
}

const TAB_ITEMS: readonly TabOrderItemDef[] = [
  { id: 'dashboard', flag: 'show_tab_dashboard', group: 'core', fixed: true, ru: 'Дашборд', en: 'Dashboard' },
  { id: 'section', flag: 'show_tab_section', group: 'routing', ru: 'Секции маршрутов', en: 'Routing Sections' },
  { id: 'outbounds', flag: 'show_tab_outbounds', group: 'routing', ru: 'Узлы и подписки', en: 'Nodes & Sources' },
  { id: 'conditions', flag: 'show_tab_conditions', group: 'routing', ru: 'Условия трафика', en: 'Traffic Conditions' },
  { id: 'balancers', flag: 'show_tab_balancers', group: 'routing', ru: 'Балансировщики', en: 'Balancers' },
  /* @tachyon-full-only:start */
  { id: 'server', flag: 'show_tab_server', group: 'clients', fullOnly: true, ru: 'Серверы (Inbound)', en: 'Servers' },
  { id: 'profile', flag: 'show_tab_profile', group: 'clients', fullOnly: true, ru: 'Семейные профили', en: 'Profiles' },
  { id: 'schedule', flag: 'show_tab_schedule', group: 'clients', fullOnly: true, ru: 'Родительский контроль', en: 'Schedules' },
  { id: 'guest_mode', flag: 'show_tab_guest_mode', group: 'clients', fullOnly: true, ru: 'Гостевой режим', en: 'Guest Mode' },
  /* @tachyon-full-only:end */
  { id: 'local_devices', flag: 'show_tab_local_devices', group: 'clients', ru: 'Устройства LAN', en: 'LAN Devices' },
  { id: 'monitoring', flag: 'show_tab_monitoring', group: 'analytics', ru: 'Мониторинг', en: 'Monitoring' },
  { id: 'diagnostic', flag: 'show_tab_diagnostic', group: 'analytics', ru: 'Диагностика', en: 'Diagnostics' },
  { id: 'settings:navigation', flag: 'show_tab_settings_navigation', group: 'system', fixed: true, ru: 'Дашборд и интерфейс', en: 'Dashboard & Interface' },
  { id: 'updates', flag: 'show_tab_updates', group: 'system', ru: 'Компоненты и ядро', en: 'Components' },
  /* @tachyon-full-only:start */
  { id: 'telegram', flag: 'show_tab_telegram', group: 'system', fullOnly: true, ru: 'Telegram-бот', en: 'Telegram Bot' },
  /* @tachyon-full-only:end */
  { id: 'settings_dns', flag: 'show_tab_settings_dns', group: 'system', ru: 'DNS и защита', en: 'DNS & Protection' },
  { id: 'settings_network', flag: 'show_tab_settings_network', group: 'system', ru: 'Сеть и TUN', en: 'Network & TUN' },
  { id: 'settings_services', flag: 'show_tab_settings_services', group: 'system', ru: 'Сервисы и порты', en: 'Services & Ports' },
  { id: 'settings_advanced', flag: 'show_tab_settings_advanced', group: 'system', ru: 'Расширенные настройки', en: 'Advanced' },
  { id: 'settings_ai', flag: 'show_tab_settings_ai', group: 'system', ru: 'ИИ и Watchdog', en: 'AI & Watchdog' },
  { id: 'settings_updates', flag: 'show_tab_settings_updates', group: 'system', ru: 'Обновления списков', en: 'Lists & Presets' },
];

const TAB_GROUPS: ReadonlyArray<{ id: TabOrderItemDef['group']; ru: string; en: string }> = [
  { id: 'core', ru: 'Основное', en: 'Core' },
  { id: 'routing', ru: 'Маршруты', en: 'Routing' },
  { id: 'clients', ru: 'Клиенты и сеть', en: 'Clients & Network' },
  { id: 'analytics', ru: 'Аналитика', en: 'Analytics' },
  { id: 'system', ru: 'Настройки', en: 'Settings' },
];

export function TabsOrderWidget() {
  useDraft();
  const isFull = isFullFeatureAvailable();
  const visibleCatalog = TAB_ITEMS.filter((t) => !t.fullOnly || isFull);
  const rawOrder = draftStore.getField('settings', 'tab_order');
  const defaultOrder = visibleCatalog.map((t) => t.id);
  const order = Array.isArray(rawOrder)
    ? [
        ...(rawOrder as string[]).filter((id) => visibleCatalog.some((t) => t.id === id)),
        ...defaultOrder.filter((id) => !(rawOrder as string[]).includes(id)),
      ]
    : defaultOrder;

  const moveWithinGroup = (group: TabOrderItemDef['group'], itemId: string, dir: -1 | 1) => {
    const groupIds = order.filter((id) => visibleCatalog.find((t) => t.id === id)?.group === group);
    const localIdx = groupIds.indexOf(itemId);
    const targetLocal = localIdx + dir;
    if (localIdx < 0 || targetLocal < 0 || targetLocal >= groupIds.length) return;
    const swapId = groupIds[targetLocal];
    const idxA = order.indexOf(itemId);
    const idxB = order.indexOf(swapId);
    if (idxA < 0 || idxB < 0) return;
    const next = [...order];
    [next[idxA], next[idxB]] = [next[idxB], next[idxA]];
    draftStore.setField('settings', 'tab_order', next);
  };

  const showAll = () => {
    for (const item of visibleCatalog) {
      draftStore.setField('settings', item.flag, true);
    }
  };

  const resetOrder = () => {
    draftStore.setField('settings', 'tab_order', defaultOrder);
    showAll();
  };

  return (
    <div class="ty-stack" data-tabs-order-widget>
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <button type="button" class="btn btn-sm" onClick={showAll}>
          {tr('Показать все разделы', 'Show all sections')}
        </button>
        <button type="button" class="btn btn-sm" onClick={resetOrder}>
          {tr('Сбросить порядок', 'Reset default order')}
        </button>
      </div>

      {TAB_GROUPS.map((grp) => {
        const items = order
          .map((id) => visibleCatalog.find((t) => t.id === id && t.group === grp.id))
          .filter((x): x is TabOrderItemDef => Boolean(x));
        if (items.length === 0) return null;
        return (
          <div key={grp.id} class="tachyon-settings-list-card">
            <div class="ty-row" style={{ justifyContent: 'space-between' }}>
              <strong style={{ fontSize: '12.5px' }}>{tr(grp.ru, grp.en)}</strong>
              <span class="tachyon-sidebar__nav-count">{items.length}</span>
            </div>
            {items.map((tab, idx) => {
              const visible = tab.fixed || draftStore.getField('settings', tab.flag) !== false;
              return (
                <div
                  key={tab.id}
                  class="ty-row"
                  style={{ justifyContent: 'space-between', gap: '8px' }}
                >
                  <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
                    <Switch
                      checked={visible}
                      disabled={tab.fixed}
                      onChange={(next) => {
                        if (!tab.fixed) draftStore.setField('settings', tab.flag, next);
                      }}
                    />
                    <span>{tr(tab.ru, tab.en)}</span>
                    {tab.fixed && (
                      <span class="tachyon-stream-tag">{tr('Закреплён', 'Pinned')}</span>
                    )}
                  </label>
                  {!tab.fixed && (
                    <div class="ty-row" style={{ gap: '4px' }}>
                      <button
                        type="button"
                        class="btn btn-sm"
                        disabled={idx === 0}
                        aria-label={tr('Выше', 'Move up')}
                        onClick={() => moveWithinGroup(grp.id, tab.id, -1)}
                      >
                        ↑
                      </button>
                      <button
                        type="button"
                        class="btn btn-sm"
                        disabled={idx === items.length - 1}
                        aria-label={tr('Ниже', 'Move down')}
                        onClick={() => moveWithinGroup(grp.id, tab.id, 1)}
                      >
                        ↓
                      </button>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        );
      })}
    </div>
  );
}

const COMPONENT_CARDS: ReadonlyArray<{
  id: string;
  ru: string;
  en: string;
  fixed?: boolean;
}> = [
  { id: 'tachyon', ru: 'Tachyon', en: 'Tachyon', fixed: true },
  { id: 'tachyon-core', ru: 'Tachyon Core', en: 'Tachyon Core', fixed: true },
  { id: 'fptn', ru: 'FPTN', en: 'FPTN' },
  { id: 'direct_bypass', ru: 'Direct Bypass', en: 'Direct Bypass' },
  { id: 'torrserver_direct', ru: 'TorrServer Direct', en: 'TorrServer Direct' },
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
    <div class="tachyon-settings-list-card" data-components-visibility-widget>
      {COMPONENT_CARDS.map((card) => {
        const key = `comp:${card.id}`;
        const visible = card.fixed || !hidden.includes(key);
        return (
          <label
            key={card.id}
            class="ty-row"
            style={{ justifyContent: 'space-between', fontSize: '12.5px' }}
          >
            <span class="ty-row" style={{ gap: '6px' }}>
              <span>{tr(card.ru, card.en)}</span>
              {card.fixed && (
                <span class="tachyon-stream-tag">{tr('Обязательный', 'Required')}</span>
              )}
            </span>
            <Switch
              checked={visible}
              disabled={card.fixed}
              onChange={(show) => {
                if (!card.fixed) {
                  toggle(card.id, show);
                }
              }}
            />
          </label>
        );
      })}
    </div>
  );
}
