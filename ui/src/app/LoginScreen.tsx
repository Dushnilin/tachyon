import { useState } from 'preact/hooks';
import { authMode, login } from '../api/client';
import { Button } from '../components/Button';
import { Input } from '../components/Controls';
import { TachyonMark } from '../components/Icon';
import { t } from '../i18n';
import styles from './LoginScreen.module.css';

export function LoginScreen({ onSuccess }: { onSuccess: () => void }) {
  const [username, setUsername] = useState('admin');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  const needUser = authMode.value === 'userpass';

  const onSubmit = async (ev: Event) => {
    ev.preventDefault();
    setBusy(true);
    setError('');
    try {
      await login(needUser ? { username, password } : { password });
      onSuccess();
    } catch (err) {
      setError(err instanceof Error ? err.message : t('auth.error'));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class={styles.wrap}>
      <form class={styles.card} onSubmit={(ev) => void onSubmit(ev)}>
        <div class={styles.brand}>
          <TachyonMark size={28} />
          <div>
            <h1 class={styles.title}>{t('auth.title')}</h1>
            <p class={styles.subtitle}>{t('auth.subtitle')}</p>
          </div>
        </div>

        {needUser && (
          <label class={styles.field}>
            <span>{t('auth.username')}</span>
            <Input
              type="text"
              value={username}
              autoComplete="username"
              onInput={(ev) => setUsername((ev.target as HTMLInputElement).value)}
              required
            />
          </label>
        )}

        <label class={styles.field}>
          <span>{t('auth.password')}</span>
          <Input
            type="password"
            value={password}
            autoComplete="current-password"
            autoFocus
            onInput={(ev) => setPassword((ev.target as HTMLInputElement).value)}
            required
          />
        </label>

        {error && <div class={styles.error}>{error}</div>}

        <Button type="submit" variant="primary" disabled={busy}>
          {busy ? t('app.loading') : t('auth.submit')}
        </Button>
      </form>
    </div>
  );
}
