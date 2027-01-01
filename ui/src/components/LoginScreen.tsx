import type { ComponentType } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { ApiError, AuthRequiredError, apiClient } from '../api/client';
import { endpoints } from '../api/endpoints';
import { tr } from '../i18n';
import { appStore } from '../store/appStore';
import { draftStore } from '../store/draftStore';
import { useHolidayState } from '../theme/holiday';
import { TachyonMark } from '../shell/AppShell';
import { IconEye } from './Icons';

function getLoginHolidayGreeting(): string {
  const now = new Date();
  if (now.getMonth() === 11) {
    return tr('С наступающим {year} годом', 'Happy upcoming {year}').replace(
      '{year}',
      String(now.getFullYear() + 1),
    );
  }
  if (now.getMonth() === 0) {
    return tr('С Новым {year} годом', 'Happy New Year {year}').replace(
      '{year}',
      String(now.getFullYear()),
    );
  }
  return tr('Праздничный режим активен', 'Holiday mode active');
}

export interface LoginScreenProps {
  onSuccess?: () => void | Promise<void>;
}

export function LoginScreen({ onSuccess }: LoginScreenProps) {
  const [username, setUsername] = useState('root');
  const [password, setPassword] = useState('');
  const [showPassword, setShowPassword] = useState(false);
  const [error, setError] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const mountedRef = useRef(true);
  const holiday = useHolidayState();
  const [holidayWidgets, setHolidayWidgets] = useState<{
    Canvas: ComponentType<{ snowOnly?: boolean }>;
    Extras: ComponentType;
  } | null>(null);
  const errConn = tr('Ошибка подключения', 'Connection error');
  const errAuth = tr('Неверный логин или пароль', 'Invalid username or password');

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (!holiday.active) {
      setHolidayWidgets(null);
      return;
    }
    let alive = true;
    void import('../effects/holidayCanvas')
      .then((mod) => {
        if (alive) {
          setHolidayWidgets({
            Canvas: mod.HolidayCanvas,
            Extras: mod.LoginHolidayExtras,
          });
        }
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [holiday.active]);

  const handleSubmit = async (ev: Event) => {
    ev.preventDefault();
    if (submitting) return;
    setError('');
    setSubmitting(true);
    try {
      const res = await endpoints.auth.login(username.trim(), password);
      if (res && res.ok === false) {
        if (mountedRef.current) setError(res.error || errAuth);
        return;
      }
      if (typeof res?.token === 'string' && res.token) apiClient.setSessionToken(res.token);
      apiClient.resetUnauthorizedNotice();
      if (onSuccess) {
        await onSuccess();
      } else {
        const boot = await appStore.refreshBootstrap();
        if (!boot) {
          if (mountedRef.current) setError(appStore.getState().error || errConn);
          return;
        }
        draftStore.initBaseline(boot.store ?? appStore.getState().store);
        appStore.setState({ authRequired: false });
        void appStore.refreshStatus();
      }
    } catch (err) {
      if (!mountedRef.current) return;
      if (err instanceof AuthRequiredError) {
        setError(errAuth);
      } else if (err instanceof ApiError) {
        setError(err.message || tr('Доступ запрещён', 'Access denied'));
      } else {
        setError(errConn);
      }
    } finally {
      if (mountedRef.current) {
        setSubmitting(false);
      }
    }
  };

  return (
    <div class="ty-login-screen">
      {holiday.active && holidayWidgets && <holidayWidgets.Canvas snowOnly />}
      <div class="ty-login-card">
        <div class="ty-row" style={{ gap: '10px' }}>
          <TachyonMark size={24} holidayActive={holiday.active} />
          <div>
            <h1
              style={{
                margin: 0,
                fontSize: '18px',
                fontWeight: 700,
                color: 'var(--text)',
                lineHeight: 1.2,
              }}
            >
              Tachyon
            </h1>
            <p
              class="ty-muted"
              style={{ margin: '2px 0 0', fontSize: '12px' }}
            >
              {tr(
                'Войдите, чтобы открыть панель управления',
                'Sign in to open the control panel',
              )}
            </p>
            {holiday.active && (
              <p class="ty-login-holiday-greeting" data-holiday-greeting="1">
                {getLoginHolidayGreeting()}
              </p>
            )}
            {holiday.active && holidayWidgets && <holidayWidgets.Extras />}
          </div>
        </div>

        <form class="ty-stack" onSubmit={handleSubmit}>
        <div class="tachyon-auth-field">
          <label class="tachyon-auth-label" for="ty-login-user">{tr('Логин', 'Username')}</label>
          <input id="ty-login-user" class="ty-input" type="text" autocomplete="username" value={username} placeholder={tr('Логин', 'Username')} disabled={submitting} onInput={(ev) => setUsername((ev.currentTarget as HTMLInputElement).value)} />
        </div>

          <div class="tachyon-auth-field">
            <label class="tachyon-auth-label" for="ty-login-pass">
              {tr('Пароль', 'Password')}
            </label>
            <div class="tachyon-auth-pw-wrap">
              <input
                id="ty-login-pass"
                class="ty-input"
                style={{ flex: 1 }}
                type={showPassword ? 'text' : 'password'}
                autocomplete="current-password"
                value={password}
                placeholder={tr('Пароль', 'Password')}
                disabled={submitting}
                onInput={(ev) =>
                  setPassword((ev.currentTarget as HTMLInputElement).value)
                }
              />
              <button
                type="button"
                class="tachyon-topbar__icon-btn"
                aria-label={
                  showPassword
                    ? tr('Скрыть пароль', 'Hide password')
                    : tr('Показать пароль', 'Show password')
                }
                onClick={() => setShowPassword((prev) => !prev)}
              >
                <IconEye size={14} />
              </button>
            </div>
          </div>

          {error && (
            <div class="tachyon-auth-error" role="alert">
              {error}
            </div>
          )}

          <button
            type="submit"
            class="btn btn-primary"
            style={{ width: '100%', minHeight: '34px', fontSize: '13px' }}
            disabled={submitting}
          >
            {submitting
              ? tr('Вход...', 'Signing in...')
              : tr('Войти', 'Sign In')}
          </button>
        </form>
      </div>
    </div>
  );
}
