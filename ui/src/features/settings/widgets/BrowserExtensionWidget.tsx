import { useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { tr } from '../../../i18n';
import { showToast } from '../../../store/toastStore';

export function BrowserExtensionWidget() {
  const [busy, setBusy] = useState(false);

  const prepare = async (rotateToken = false): Promise<string | null> => {
    setBusy(true);
    try {
      const resp = await endpoints.extensions.prepareUserscript(
        rotateToken ? { rotate_token: true } : undefined,
      );
      const url = typeof resp.install_url === 'string' ? resp.install_url.trim() : '';
      if (!url) throw new Error(tr('Не получена ссылка установки', 'Install URL missing'));
      return url;
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка подготовки скрипта', 'Failed to prepare script'),
        'error',
      );
      return null;
    } finally {
      setBusy(false);
    }
  };

  const handleInstall = async () => {
    const url = await prepare(false);
    if (!url) return;
    const a = document.createElement('a');
    a.href = url;
    a.target = '_blank';
    a.rel = 'noopener';
    document.body.appendChild(a);
    a.click();
    a.remove();
    showToast(
      tr('Ссылка открыта — подтвердите установку в Tampermonkey', 'Opened — confirm install in Tampermonkey'),
      'success',
    );
  };

  const handleCopy = async () => {
    const url = await prepare(false);
    if (!url) return;
    const full = url.startsWith('http') ? url : `${window.location.origin}${url}`;
    try {
      await navigator.clipboard?.writeText(full);
      showToast(tr('Ссылка установки скопирована (действует 5 мин)', 'Install URL copied (valid 5 min)'), 'success');
    } catch {
      showToast(tr('Не удалось скопировать ссылку', 'Failed to copy URL'), 'error');
    }
  };

  const handleRotate = async () => {
    const url = await prepare(true);
    if (!url) return;
    showToast(tr('API-токен обновлён — переустановите userscript', 'API token rotated — reinstall userscript'), 'success');
  };

  return (
    <div class="tachyon-settings-list-card" data-browser-extension-widget>
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <button type="button" class="btn btn-primary btn-sm" disabled={busy} onClick={() => void handleInstall()}>
          {tr('Установить в Tampermonkey', 'Install in Tampermonkey')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void handleCopy()}>
          {tr('Скопировать ссылку', 'Copy link')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void handleRotate()}>
          {tr('Сбросить токен', 'Rotate token')}
        </button>
      </div>
      <span class="ty-muted" style={{ fontSize: '12px' }}>
        {tr(
          'Горячие клавиши: Ctrl+Alt+T (или Alt+Q) открывает окно, Ctrl+Alt+H (или Alt+Shift+H) скрывает или показывает кнопку в углу. Хоткеи можно переназначить в настройках расширения. После установки обновите вкладку (F5); в Chrome/Edge включите «Разрешить пользовательские скрипты» в свойствах Tampermonkey. Ссылка с токеном действует 5 минут; @updateURL токен не передаёт.',
          'Hotkeys: Ctrl+Alt+T (or Alt+Q) toggles the popup, Ctrl+Alt+H (or Alt+Shift+H) hides or shows the corner button. Both can be rebound in extension settings. Reload tabs (F5) after install; in Chrome/Edge enable "Allow User Scripts" in Tampermonkey extension details. Tokenized link expires in 5 min; @updateURL omits the token.',
        )}
      </span>
    </div>
  );
}
