import { E } from './dom';
import { getActiveLang } from './i18n';

export interface AuthGateResult {
  authenticated: boolean;
  authEnabled: boolean;
  serverLang?: string;
}

export async function checkAuthStatus(): Promise<AuthGateResult> {
  try {
    const [authRes, metaRes] = await Promise.all([
      fetch('/api/auth/status', { credentials: 'same-origin', cache: 'no-store' }),
      fetch('/api/panel/meta', { credentials: 'same-origin', cache: 'no-store' }).catch(
        () => null,
      ),
    ]);
    const auth = authRes.ok ? await authRes.json().catch(() => ({})) : {};
    const meta = metaRes && metaRes.ok ? await metaRes.json().catch(() => ({})) : {};
    const authEnabled = Boolean(auth?.auth_enabled);
    const authenticated = !authEnabled || Boolean(auth?.authenticated);
    return {
      authenticated,
      authEnabled,
      serverLang: typeof meta?.lang === 'string' ? meta.lang : undefined,
    };
  } catch {
    return { authenticated: true, authEnabled: false };
  }
}

export function renderStandaloneLoginScreen(
  container: HTMLElement,
  onSuccess: () => void,
): void {
  const isRu = getActiveLang() === 'ru';
  container.textContent = '';

  const userInput = E('input', {
    type: 'text',
    autocomplete: 'username',
    value: 'root',
    placeholder: isRu ? 'Логин' : 'Username',
    style:
      'width:100%;box-sizing:border-box;padding:10px 12px;border-radius:10px;border:1px solid rgba(255,255,255,0.14);background:#0b0b0c;color:#f5f5f7;font-size:14px;',
  }) as HTMLInputElement;

  const passInput = E('input', {
    type: 'password',
    autocomplete: 'current-password',
    placeholder: isRu ? 'Пароль' : 'Password',
    style:
      'width:100%;box-sizing:border-box;padding:10px 12px;border-radius:10px;border:1px solid rgba(255,255,255,0.14);background:#0b0b0c;color:#f5f5f7;font-size:14px;',
  }) as HTMLInputElement;

  const errEl = E('div', {
    style: 'color:#ff453a;font-size:12px;min-height:16px;',
  });

  const submitBtn = E(
    'button',
    {
      type: 'submit',
      style:
        'width:100%;padding:10px 14px;border-radius:10px;border:none;background:#0a84ff;color:#fff;font-size:14px;font-weight:600;cursor:pointer;',
    },
    isRu ? 'Войти' : 'Sign In',
  ) as HTMLButtonElement;

  const formEl = E(
    'form',
    {
      style: 'display:flex;flex-direction:column;gap:12px;',
      submit: async (ev: Event) => {
        ev.preventDefault();
        errEl.textContent = '';
        submitBtn.disabled = true;
        try {
          const res = await fetch('/api/login', {
            method: 'POST',
            credentials: 'same-origin',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({
              username: userInput.value.trim(),
              password: passInput.value,
            }),
          });
          const data = await res.json().catch(() => ({}));
          if (!res.ok || data?.ok === false) {
            errEl.textContent =
              data?.error ||
              (isRu ? 'Неверный логин или пароль' : 'Invalid credentials');
            submitBtn.disabled = false;
            return;
          }
          onSuccess();
        } catch {
          errEl.textContent = isRu ? 'Ошибка подключения' : 'Connection error';
          submitBtn.disabled = false;
        }
      },
    },
    [
      E(
        'h2',
        { style: 'margin:0 0 4px 0;font-size:20px;font-weight:700;color:#f5f5f7;' },
        'Tachyon',
      ),
      E(
        'p',
        { style: 'margin:0 0 8px 0;font-size:13px;color:#a1a1a6;' },
        isRu
          ? 'Введите учётные данные панели управления'
          : 'Enter control panel credentials',
      ),
      userInput,
      passInput,
      errEl,
      submitBtn,
    ],
  );

  const card = E(
    'div',
    {
      style:
        'width:100%;max-width:360px;padding:28px;border-radius:16px;background:#141416;border:1px solid rgba(255,255,255,0.1);box-shadow:0 24px 48px rgba(0,0,0,0.55);',
    },
    [formEl],
  );

  const screen = E(
    'div',
    {
      style:
        'min-height:100vh;display:flex;align-items:center;justify-content:center;padding:24px;background:#0b0b0c;font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Inter,system-ui,sans-serif;',
    },
    [card],
  );

  container.appendChild(screen);
  passInput.focus();
}
