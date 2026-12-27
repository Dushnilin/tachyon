import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { confirmDialog } from '../../../components/ConfirmDialog';
import { tr } from '../../../i18n';
import { refreshBootstrap } from '../../../store/appStore';
import { draftStore } from '../../../store/draftStore';
import { showToast } from '../../../store/toastStore';

export function WatchdogWidget() {
  const [status, setStatus] = useState<Record<string, unknown> | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.diagnostics.selfHealStatus();
      setStatus(resp);
    } catch {
      setStatus(null);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const act = async (action: 'start' | 'stop' | 'reset_backoff') => {
    setBusy(true);
    try {
      await endpoints.diagnostics.watchdogAction(action);
      await load();
      showToast(tr(`Команда Watchdog выполнена: ${action}`, `Watchdog action done: ${action}`), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка Watchdog', 'Watchdog error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="tachyon-settings-list-card">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
        <span class="tachyon-stream-tag">
          {status?.running
            ? tr('Watchdog активен', 'Watchdog active')
            : tr('Watchdog остановлен', 'Watchdog stopped')}
        </span>
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void act('start')}>
            {tr('Запустить', 'Start')}
          </button>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void act('stop')}>
            {tr('Остановить', 'Stop')}
          </button>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void act('reset_backoff')}>
            {tr('Сбросить паузу', 'Reset backoff')}
          </button>
        </div>
      </div>
    </div>
  );
}

interface SnapshotEntry {
  id: string;
  label?: string;
  name?: string;
  created_at?: string;
}

export function SnapshotsWidget() {
  const [items, setItems] = useState<SnapshotEntry[]>([]);
  const [label, setLabel] = useState('');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.snapshots.list();
      setItems(Array.isArray(resp.snapshots) ? (resp.snapshots as SnapshotEntry[]) : []);
    } catch {
      setItems([]);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const save = async () => {
    setBusy(true);
    try {
      await endpoints.snapshots.save({ label: label.trim() || `snapshot-${Date.now()}` });
      setLabel('');
      await load();
      showToast(tr('Снимок сохранён', 'Snapshot saved'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка снимка', 'Snapshot error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const restore = async (id: string) => {
    const ok = await confirmDialog({
      title: tr('Восстановить снимок?', 'Restore snapshot?'),
      message: tr('Текущая конфигурация будет заменена выбранным снимком.', 'Current configuration will be replaced by the selected snapshot.'),
      confirmLabel: tr('Восстановить', 'Restore'),
    });
    if (!ok) return;
    setBusy(true);
    try {
      await endpoints.snapshots.restore({ id });
      await refreshBootstrap();
      draftStore.initBaseline(undefined);
      showToast(tr('Снимок восстановлен', 'Snapshot restored'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка восстановления', 'Restore failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const remove = async (id: string) => {
    setBusy(true);
    try {
      await endpoints.snapshots.delete({ id });
      await load();
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка удаления', 'Delete failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="tachyon-settings-list-card">
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
          value={label}
          placeholder={tr('Имя нового снимка…', 'New snapshot name…')}
          onInput={(e) => setLabel((e.currentTarget as HTMLInputElement).value)}
        />
        <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={() => void save()}>
          {tr('Создать снимок', 'Create snapshot')}
        </button>
      </div>
      {items.length === 0 ? (
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          {tr('Снимков пока нет.', 'No snapshots yet.')}
        </span>
      ) : (
        items.map((item) => (
          <div key={item.id} class="ty-snapshot-row">
            <div>
              <div style={{ fontSize: '13px', fontWeight: 500 }}>{item.label || item.name || item.id}</div>
              {item.created_at && <div class="ty-muted mono" style={{ fontSize: '11px' }}>{item.created_at}</div>}
            </div>
            <div class="ty-row" style={{ gap: '6px' }}>
              <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void restore(item.id)}>
                {tr('Восстановить', 'Restore')}
              </button>
              <button type="button" class="btn btn-sm btn-danger" disabled={busy} onClick={() => void remove(item.id)}>
                {tr('Удалить', 'Delete')}
              </button>
            </div>
          </div>
        ))
      )}
    </div>
  );
}

export function RecoveryBundleWidget() {
  const [busy, setBusy] = useState(false);

  const exportBundle = async () => {
    setBusy(true);
    try {
      const resp = await endpoints.diagnostics.recoveryBundle();
      const blob = new Blob([JSON.stringify(resp, null, 2)], { type: 'application/json' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `tachyon-recovery-${Date.now()}.json`;
      a.click();
      URL.revokeObjectURL(url);
      showToast(tr('Пакет восстановления выгружен', 'Recovery bundle exported'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка экспорта', 'Export failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="tachyon-settings-list-card">
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={() => void exportBundle()}>
          {tr('Скачать пакет восстановления', 'Download Recovery Bundle')}
        </button>
      </div>
    </div>
  );
}

export function AdaptiveCheckpointWidget() {
  const [status, setStatus] = useState<Record<string, unknown> | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      setStatus(await endpoints.diagnostics.desyncCheckpointStatus());
    } catch {
      setStatus(null);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const save = async () => {
    setBusy(true);
    try {
      await endpoints.diagnostics.desyncCheckpointSave({});
      await load();
      showToast(tr('Контрольная точка сохранена', 'Checkpoint saved'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка сохранения', 'Save failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="tachyon-settings-list-card">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          {status?.last_saved
            ? `${tr('Последнее сохранение', 'Last saved')}: ${String(status.last_saved)}`
            : tr('Сохранений ещё не было', 'No checkpoints saved yet')}
        </span>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void save()}>
          {tr('Сохранить сейчас', 'Save now')}
        </button>
      </div>
    </div>
  );
}

export function WebRtcStunWidget() {
  const [entries, setEntries] = useState<Array<{ host?: string; label?: string }>>([]);
  const [host, setHost] = useState('');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.webrtc.list();
      setEntries(Array.isArray(resp.exceptions) ? (resp.exceptions as Array<{ host?: string; label?: string }>) : []);
    } catch {
      setEntries([]);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const add = async () => {
    const val = host.trim();
    if (!val) return;
    setBusy(true);
    try {
      await endpoints.webrtc.save({ exceptions: [...entries, { host: val, label: val }] });
      setHost('');
      await load();
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка STUN', 'STUN error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const refreshDerp = async () => {
    setBusy(true);
    try {
      await endpoints.webrtc.refreshDerp();
      showToast(tr('Список DERP обновлён', 'DERP list refreshed'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка DERP', 'DERP error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="tachyon-settings-list-card">
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
          value={host}
          placeholder="stun.example.com"
          onInput={(e) => setHost((e.currentTarget as HTMLInputElement).value)}
        />
        <button type="button" class="btn btn-sm" disabled={busy || !host.trim()} onClick={() => void add()}>
          {tr('Добавить', 'Add')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void refreshDerp()}>
          {tr('Обновить DERP', 'Refresh DERP')}
        </button>
      </div>
      {entries.length > 0 && (
        <div class="tachyon-stream-tags">
          {entries.map((e, i) => (
            <span key={`${e.host ?? i}`} class="tachyon-stream-tag mono">
              {e.label || e.host}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

export function ResetSettingsWidget() {
  const [busy, setBusy] = useState(false);

  const handleReset = async () => {
    const ok = await confirmDialog({
      title: tr('Сбросить все настройки?', 'Reset all settings?'),
      message: tr(
        'Все правила, подписки и пользовательские DNS-серверы будут сброшены к значениям по умолчанию.',
        'All rules, subscriptions, and custom DNS servers will be restored to factory defaults.',
      ),
      confirmLabel: tr('Сбросить', 'Reset'),
      danger: true,
    });
    if (!ok) return;
    setBusy(true);
    try {
      await endpoints.history.resetSettings();
      await refreshBootstrap();
      showToast(tr('Настройки сброшены', 'Settings reset to defaults'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка сброса', 'Reset failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <button type="button" class="btn btn-danger btn-sm" disabled={busy} onClick={() => void handleReset()}>
        {tr('Сбросить настройки', 'Reset Settings')}
      </button>
    </div>
  );
}

export function UpdateListsNowWidget() {
  const [busy, setBusy] = useState(false);

  const run = async () => {
    setBusy(true);
    try {
      await endpoints.updates.updateLists({});
      showToast(tr('Обновление списков запущено', 'List update started'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка обновления списков', 'List update failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={() => void run()}>
        {busy ? tr('Обновление…', 'Updating…') : tr('Обновить списки сейчас', 'Update lists now')}
      </button>
    </div>
  );
}
