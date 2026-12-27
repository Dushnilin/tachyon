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
  file?: string;
  id?: string;
  label?: string;
  name?: string;
  stamp?: string;
  created_at?: number | string;
}

function formatSnapshotTime(raw?: number | string): string {
  if (raw === undefined || raw === null || raw === '') return '';
  if (typeof raw === 'number' && Number.isFinite(raw)) {
    const ms = raw > 1e12 ? raw : raw * 1000;
    return new Date(ms).toLocaleString();
  }
  const num = Number(raw);
  if (Number.isFinite(num) && /^\d+$/.test(String(raw).trim())) {
    const ms = num > 1e12 ? num : num * 1000;
    return new Date(ms).toLocaleString();
  }
  return String(raw);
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
      await endpoints.snapshots.save({ name: label.trim() || `manual-${Date.now()}` });
      setLabel('');
      await load();
      showToast(tr('Снимок сохранён', 'Snapshot saved'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка снимка', 'Snapshot error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const restore = async (fileKey: string) => {
    const ok = await confirmDialog({
      title: tr('Восстановить снимок?', 'Restore snapshot?'),
      message: tr('Текущая конфигурация будет заменена выбранным снимком.', 'Current configuration will be replaced by the selected snapshot.'),
      confirmLabel: tr('Восстановить', 'Restore'),
    });
    if (!ok) return;
    setBusy(true);
    try {
      await endpoints.snapshots.restore({ file: fileKey });
      await refreshBootstrap();
      draftStore.initBaseline(undefined);
      showToast(tr('Снимок восстановлен', 'Snapshot restored'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка восстановления', 'Restore failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const remove = async (fileKey: string) => {
    setBusy(true);
    try {
      await endpoints.snapshots.delete({ file: fileKey });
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
        items.map((item) => {
          const fileKey = String(item.file || item.id || '');
          const tsText = formatSnapshotTime(item.created_at) || item.stamp || '';
          return (
            <div key={fileKey} class="ty-snapshot-row">
              <div>
                <div style={{ fontSize: '13px', fontWeight: 500 }}>{item.name || item.label || fileKey}</div>
                {tsText && <div class="ty-muted mono" style={{ fontSize: '11px' }}>{tsText}</div>}
              </div>
              <div class="ty-row" style={{ gap: '6px' }}>
                <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void restore(fileKey)}>
                  {tr('Восстановить', 'Restore')}
                </button>
                <button type="button" class="btn btn-sm btn-danger" disabled={busy} onClick={() => void remove(fileKey)}>
                  {tr('Удалить', 'Delete')}
                </button>
              </div>
            </div>
          );
        })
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

interface WebrtcStunEntry {
  id: string;
  enabled: boolean;
  label: string;
  source: string;
  target_mode: 'cidr' | 'tailscale_derp';
  target_cidrs: string[];
  udp_ports: number[];
}

export function WebRtcStunWidget() {
  const [entries, setEntries] = useState<WebrtcStunEntry[]>([]);
  const [label, setLabel] = useState('');
  const [source, setSource] = useState('');
  const [targetMode, setTargetMode] = useState<'cidr' | 'tailscale_derp'>('tailscale_derp');
  const [targetCidrs, setTargetCidrs] = useState('');
  const [udpPorts, setUdpPorts] = useState('3478');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.webrtc.list();
      setEntries(Array.isArray(resp.exceptions) ? (resp.exceptions as WebrtcStunEntry[]) : []);
    } catch {
      setEntries([]);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const add = async () => {
    const src = source.trim();
    if (!src) return;
    const ports = udpPorts
      .split(/[\s,;]+/)
      .map((p) => Number(p.trim()))
      .filter((n) => Number.isInteger(n) && n >= 1 && n <= 65535);
    const cidrs = targetCidrs
      .split(/[\s,;]+/)
      .map((c) => c.trim())
      .filter(Boolean);
    if (ports.length === 0) {
      showToast(tr('Укажите корректные UDP-порты (1..65535)', 'Enter valid UDP ports (1..65535)'), 'error');
      return;
    }
    if (targetMode === 'cidr' && cidrs.length === 0) {
      showToast(tr('Укажите целевые IP/CIDR для режима cidr', 'Enter target IP/CIDR for cidr mode'), 'error');
      return;
    }
    const nextItem: WebrtcStunEntry = {
      id: `stun_${Date.now()}`,
      enabled: true,
      label: label.trim() || src,
      source: src,
      target_mode: targetMode,
      target_cidrs: targetMode === 'cidr' ? cidrs : [],
      udp_ports: ports,
    };
    setBusy(true);
    try {
      await endpoints.webrtc.save({ exceptions: [...entries, nextItem] });
      setLabel('');
      setSource('');
      setTargetCidrs('');
      setUdpPorts('3478');
      await load();
      showToast(tr('Исключение STUN добавлено', 'STUN exception added'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка STUN', 'STUN error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const remove = async (id: string) => {
    setBusy(true);
    try {
      await endpoints.webrtc.save({ exceptions: entries.filter((e) => e.id !== id) });
      await load();
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка удаления STUN', 'STUN remove failed'), 'error');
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
      <div class="tachyon-stream-settings-grid">
        <input
          type="text"
          class="ty-input"
          value={source}
          aria-label={tr('Источник (IP / CIDR / MAC)', 'Source (IP / CIDR / MAC)')}
          placeholder={tr('Источник: 192.168.1.50', 'Source: 192.168.1.50')}
          onInput={(e) => setSource((e.currentTarget as HTMLInputElement).value)}
        />
        <input
          type="text"
          class="ty-input"
          value={label}
          aria-label={tr('Название исключения', 'Exception label')}
          placeholder={tr('Метка (опционально)', 'Label (optional)')}
          onInput={(e) => setLabel((e.currentTarget as HTMLInputElement).value)}
        />
        <select
          class="ty-select"
          value={targetMode}
          aria-label={tr('Режим цели STUN', 'STUN target mode')}
          onChange={(e) =>
            setTargetMode(
              (e.currentTarget as HTMLSelectElement).value === 'cidr'
                ? 'cidr'
                : 'tailscale_derp',
            )
          }
        >
          <option value="tailscale_derp">Tailscale DERP</option>
          <option value="cidr">CIDR</option>
        </select>
        {targetMode === 'cidr' && (
          <input
            type="text"
            class="ty-input mono"
            value={targetCidrs}
            aria-label={tr('Целевые CIDR', 'Target CIDRs')}
            placeholder="203.0.113.0/24"
            onInput={(e) => setTargetCidrs((e.currentTarget as HTMLInputElement).value)}
          />
        )}
        <input
          type="text"
          class="ty-input mono"
          value={udpPorts}
          aria-label={tr('UDP-порты', 'UDP ports')}
          placeholder="3478, 41641"
          onInput={(e) => setUdpPorts((e.currentTarget as HTMLInputElement).value)}
        />
      </div>
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <button type="button" class="btn btn-sm btn-primary" disabled={busy || !source.trim()} onClick={() => void add()}>
          {tr('Добавить', 'Add')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void refreshDerp()}>
          {tr('Обновить DERP', 'Refresh DERP')}
        </button>
      </div>
      {entries.length > 0 && (
        <div class="ty-stack">
          {entries.map((e) => (
            <div key={e.id} class="ty-snapshot-row">
              <span class="mono" style={{ fontSize: '12px' }}>
                {e.label || e.source} · {e.source} → {e.target_mode} ({(e.udp_ports || []).join(',')})
              </span>
              <button type="button" class="btn btn-sm btn-danger" disabled={busy} onClick={() => void remove(e.id)}>
                {tr('Удалить', 'Delete')}
              </button>
            </div>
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
