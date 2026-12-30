import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { confirmDialog } from '../../../components/ConfirmDialog';
import { ModalActions } from '../../../components/Modal';
import { Switch } from '../../../components/Switch';
import { tr } from '../../../i18n';
import { refreshBootstrap } from '../../../store/appStore';
import { draftStore } from '../../../store/draftStore';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import { downloadBlobFile } from '../../analytics/helpers';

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
    const timer = window.setInterval(() => {
      if (typeof document === 'undefined' || !document.hidden) {
        void load();
      }
    }, 10_000);
    return () => window.clearInterval(timer);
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

  const WATCHDOG_MODE_LABELS: Record<string, { ru: string; en: string }> = {
    observe: { ru: 'Только наблюдение', en: 'Observe only' },
    safe_auto: { ru: 'Безопасное автовосстановление', en: 'Safe auto-recovery' },
    full_auto: { ru: 'Полное автовосстановление', en: 'Full auto-recovery' },
    off: { ru: 'Выключен', en: 'Off' },
  };
  const running = Boolean(status?.running);
  const backoffs = Number(
    status?.backoff_count ??
      status?.backoffs ??
      (Array.isArray(status?.active_backoffs) ? status.active_backoffs.length : 0),
  );
  const restarts = Number(status?.restarts_10m ?? status?.restarts ?? 0);
  const modeRaw = String(status?.mode ?? status?.recovery_mode ?? '').trim();
  const mode = WATCHDOG_MODE_LABELS[modeRaw]
    ? tr(WATCHDOG_MODE_LABELS[modeRaw].ru, WATCHDOG_MODE_LABELS[modeRaw].en)
    : modeRaw;
  const lastAction = String(status?.last_action ?? '').trim().replace(/:(?=[^\s])/g, ': ');
  const emergencyBypass = Boolean(status?.emergency_bypass_active ?? status?.emergency_direct_bypass);

  return (
    <div class="tachyon-settings-list-card" data-watchdog-widget>
      {emergencyBypass && (
        <div class="tachyon-ipv6-warning-banner" role="alert">
          {tr(
            'Активирован аварийный прямой маршрут (emergency direct bypass). Проверьте состояние ядра и туннелей.',
            'Emergency direct bypass is active. Check core and tunnel health.',
          )}
        </div>
      )}

      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
        <div class="ty-row" style={{ gap: '8px' }}>
          <span class={`tachyon-status-dot-inline ${running ? 'is-ok' : 'is-danger'}`} />
          <span class="tachyon-stream-tag">
            {running
              ? tr('Watchdog активен', 'Watchdog active')
              : tr('Watchdog остановлен', 'Watchdog stopped')}
          </span>
        </div>
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          {running ? (
            <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void act('stop')}>
              {tr('Остановить', 'Stop')}
            </button>
          ) : (
            <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={() => void act('start')}>
              {tr('Запустить', 'Start')}
            </button>
          )}
          {backoffs > 0 && (
            <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void act('reset_backoff')}>
              {tr('Сбросить паузу', 'Reset backoff')}
            </button>
          )}
        </div>
      </div>

      <div class="ty-muted ty-tabnum" style={{ fontSize: '12px' }}>
        {mode ? `${tr('Режим', 'Mode')}: ${mode} · ` : ''}
        {lastAction ? `${tr('Последнее действие', 'Last action')}: ${lastAction} · ` : ''}
        {tr('Перезапуски (10 мин)', 'Restarts (10m)')}: {restarts} · {tr('Паузы (backoff)', 'Backoffs')}: {backoffs}
      </div>
    </div>
  );
}

interface SnapshotComponentBadge {
  id?: string;
  name?: string;
  version?: string;
}

interface SnapshotEntry {
  file?: string;
  id?: string;
  label?: string;
  name?: string;
  stamp?: string;
  created_at?: number | string;
  size?: number;
  components?: SnapshotComponentBadge[];
}

function formatByteSize(bytes?: number): string {
  if (typeof bytes !== 'number' || bytes <= 0) return '';
  return bytes < 1024 ? `${bytes} B` : bytes < 1048576 ? `${(bytes / 1024).toFixed(1)} KB` : `${(bytes / 1048576).toFixed(2)} MB`;
}

function ImportProfileModalContent({ onImported }: { onImported: () => Promise<void> }) {
  const [spec, setSpec] = useState('');
  const [preserveCurrent, setPreserveCurrent] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const fileRef = useRef<HTMLInputElement>(null);

  const submit = async () => {
    const trimmed = spec.trim();
    if (!trimmed) {
      setError('YAML / JSON');
      return;
    }
    setBusy(true);
    setError('');
    try {
      await endpoints.snapshots.importSnapshot({ spec: trimmed, preserve_subscriptions: preserveCurrent });
      await onImported();
      showToast(tr('Профиль импортирован', 'Profile imported'), 'success');
      closeModal();
    } catch (err) {
      setError(err instanceof Error ? err.message : tr('Ошибка импорта профиля', 'Profile import failed'));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="ty-stack" data-snapshot-import-modal>
      <div class="ty-row" style={{ gap: '8px', justifyContent: 'flex-end' }}>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => fileRef.current?.click()}>
          {tr('Импорт файла', 'Import file')}
        </button>
        <input
          ref={fileRef}
          type="file"
          accept=".json,.yaml,.yml"
          style={{ display: 'none' }}
          onChange={(ev) => {
            const file = (ev.currentTarget as HTMLInputElement).files?.[0];
            if (file) void file.text().then(setSpec);
          }}
        />
      </div>
      <textarea class="ty-textarea mono" rows={8} value={spec} placeholder="YAML / JSON..." onInput={(e) => setSpec((e.currentTarget as HTMLTextAreaElement).value)} />
      <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
        <input type="checkbox" checked={preserveCurrent} data-import-preserve-settings onChange={(e) => setPreserveCurrent((e.currentTarget as HTMLInputElement).checked)} />
        <span>{tr('Сохранить текущие настройки', 'Preserve current settings')}</span>
      </label>
      {error && <div role="alert" class="badge badge-danger">{error}</div>}
      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal()}>{tr('Отмена', 'Cancel')}</button>
        <button type="button" class="btn btn-primary" disabled={busy || !spec.trim()} onClick={() => void submit()}>{tr('Импорт', 'Import')}</button>
      </ModalActions>
    </div>
  );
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
  const [showPasteBox, setShowPasteBox] = useState(false);
  const [transferCode, setTransferCode] = useState('');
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
    const timer = window.setInterval(() => {
      if (typeof document === 'undefined' || !document.hidden) {
        void load();
      }
    }, 10_000);
    return () => window.clearInterval(timer);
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
      message: tr(
        'Текущая конфигурация будет заменена выбранным снимком.',
        'Current configuration will be replaced by the selected snapshot.',
      ),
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

  const downloadSnapshot = async (fileKey: string) => {
    setBusy(true);
    try {
      const resp = await endpoints.snapshots.exportSnapshot({ file: fileKey });
      const yaml = typeof resp.yaml === 'string' && resp.yaml.trim() ? resp.yaml : '';
      const base = `tachyon-snapshot-${fileKey.replace(/[^a-z0-9._-]+/gi, '_')}`;
      downloadBlobFile(
        yaml || JSON.stringify(resp, null, 2),
        `${base}.${yaml ? 'yaml' : 'json'}`,
        yaml ? 'application/x-yaml' : 'application/json',
      );
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка выгрузки снимка', 'Export failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const copyTransferCode = async () => {
    setBusy(true);
    try {
      const resp = await endpoints.diagnostics.ticketExport();
      const code = String(resp.ticket ?? resp.code ?? JSON.stringify(resp));
      await navigator.clipboard?.writeText(code);
      showToast(tr('Код переноса скопирован', 'Transfer code copied'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка экспорта кода', 'Failed to export code'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const importTransferCode = async () => {
    const code = transferCode.trim();
    if (!code) return;
    setBusy(true);
    try {
      await endpoints.diagnostics.ticketImport({ ticket: code });
      setTransferCode('');
      setShowPasteBox(false);
      await load();
      await refreshBootstrap();
      showToast(tr('Код переноса импортирован', 'Transfer code imported'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка импорта кода', 'Import code failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const showDiff = async (fileKey: string, titleLabel: string) => {
    setBusy(true);
    try {
      const resp = await endpoints.snapshots.diff({ file: fileKey });
      if (resp.success === false) {
        showToast(String(resp.message ?? 'Diff'), 'error');
        return;
      }
      const added = Number(resp.added_count ?? 0);
      const removed = Number(resp.removed_count ?? 0);
      const diffText = String(resp.diff ?? '');
      openModal({
        title: `Diff: ${String(resp.name || titleLabel)}`,
        size: 'lg',
        content: (
          <div class="ty-stack" data-snapshot-diff-modal>
            <span class={`badge ${added || removed ? 'badge-warn' : 'badge-ok'}`}>
              {`+${added} / -${removed}`}
            </span>
            {diffText && (
              <pre class="mono ty-textarea" style={{ maxHeight: '420px', overflow: 'auto', margin: 0, whiteSpace: 'pre-wrap' }}>
                {diffText}
              </pre>
            )}
            <ModalActions>
              <button type="button" class="btn" onClick={() => closeModal()}>{tr('Закрыть', 'Close')}</button>
            </ModalActions>
          </div>
        ),
      });
    } catch (err) {
      showToast(err instanceof Error ? err.message : 'Diff', 'error');
    } finally {
      setBusy(false);
    }
  };

  const openImportModal = () => {
    openModal({
      title: tr('Импорт профиля', 'Import Profile'),
      size: 'md',
      content: (
        <ImportProfileModalContent
          onImported={async () => {
            await load();
            await refreshBootstrap();
          }}
        />
      ),
    });
  };

  return (
    <div class="tachyon-settings-list-card" data-snapshots-widget>
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 200px', width: 'auto' }}
          value={label}
          placeholder={tr('Имя нового снимка…', 'New snapshot name…')}
          onInput={(e) => setLabel((e.currentTarget as HTMLInputElement).value)}
        />
        <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={() => void save()}>
          {tr('Создать снимок', 'Create snapshot')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={openImportModal}>
          {tr('Импорт профиля', 'Import Profile')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void copyTransferCode()}>
          {tr('Копировать код переноса', 'Copy Transfer Code')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => setShowPasteBox((v) => !v)}>
          {tr('Вставить код переноса', 'Paste Transfer Code')}
        </button>
      </div>

      {showPasteBox && (
        <div class="ty-stack" style={{ gap: '6px' }}>
          <textarea
            class="ty-textarea mono"
            rows={3}
            value={transferCode}
            placeholder={tr('Вставьте код переноса…', 'Paste transfer code…')}
            onInput={(e) => setTransferCode((e.currentTarget as HTMLTextAreaElement).value)}
          />
          <div class="ty-row" style={{ gap: '6px' }}>
            <button
              type="button"
              class="btn btn-sm btn-primary"
              disabled={busy || !transferCode.trim()}
              onClick={() => void importTransferCode()}
            >
              {tr('Применить код', 'Apply code')}
            </button>
            <button type="button" class="btn btn-sm" onClick={() => setShowPasteBox(false)}>
              {tr('Отмена', 'Cancel')}
            </button>
          </div>
        </div>
      )}

      <div class="ty-hint">
        {tr(
          'Хранится до 10 снимков; самые старые удаляются автоматически.',
          'Up to 10 snapshots are retained; the oldest are pruned automatically.',
        )}
      </div>

      {items.length === 0 ? (
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          {tr('Снимков пока нет.', 'No snapshots yet.')}
        </span>
      ) : (
        items.map((item) => {
          const fileKey = String(item.file || item.id || '');
          const titleLabel = item.name || item.label || fileKey;
          const tsText = formatSnapshotTime(item.created_at) || item.stamp || '';
          const sizeText = formatByteSize(item.size);
          const comps = Array.isArray(item.components) ? item.components : [];
          return (
            <div key={fileKey} class="ty-snapshot-row">
              <div class="ty-stack" style={{ gap: '2px' }}>
                <div style={{ fontSize: '13px', fontWeight: 500 }}>{titleLabel}</div>
                {(tsText || sizeText) && (
                  <div class="ty-muted mono ty-tabnum" style={{ fontSize: '11px' }}>
                    {[tsText, sizeText].filter(Boolean).join(' · ')}
                  </div>
                )}
                {comps.length > 0 && (
                  <div class="ty-row" style={{ gap: '4px', flexWrap: 'wrap' }}>
                    {comps.map((c, idx) => (
                      <span key={`${c.id ?? c.name ?? idx}`} class="tachyon-stream-tag mono">
                        {c.name || c.id}{c.version ? ` ${c.version}` : ''}
                      </span>
                    ))}
                  </div>
                )}
              </div>
              <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void showDiff(fileKey, titleLabel)}>
                  {tr('Diff', 'Diff')}
                </button>
                <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void downloadSnapshot(fileKey)}>
                  {tr('Скачать', 'Download')}
                </button>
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

const ALL_RECOVERY_IDS = [
  'sections',
  'conditions',
  'outbounds',
  'balancers',
  'settings',
  'servers',
  'clients',
  'telegram',
];
const ROUTES_RECOVERY_IDS = ['sections', 'conditions'];
const toggleCat = (list: string[], id: string) =>
  list.includes(id) ? list.filter((x) => x !== id) : [...list, id];

function CatChecks({
  ids,
  selected,
  onToggle,
  attr,
  counts,
}: {
  ids: string[];
  selected: string[];
  onToggle: (id: string) => void;
  attr: 'export' | 'restore';
  counts?: Record<string, number>;
}) {
  const labels: Record<string, string> = {
    sections: tr('Секции', 'Sections'),
    conditions: tr('Условия', 'Conditions'),
    outbounds: tr('Узлы', 'Nodes'),
    balancers: tr('Балансировщики', 'Balancers'),
    settings: tr('Настройки', 'Settings'),
    servers: tr('Серверы', 'Servers'),
    clients: tr('Клиенты', 'Clients'),
    telegram: 'Telegram',
  };
  return (
    <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
      {ALL_RECOVERY_IDS.filter((id) => ids.includes(id)).map((id) => (
        <label key={id} class="ty-row" style={{ gap: '4px', fontSize: '12px', cursor: 'pointer' }}>
          <input
            type="checkbox"
            {...(attr === 'export' ? { 'data-recovery-export-cat': id } : { 'data-recovery-restore-cat': id })}
            checked={selected.includes(id)}
            onChange={() => onToggle(id)}
          />
          <span>
            {labels[id] ?? id}
            {counts?.[id] !== undefined ? ` (${counts[id]})` : ''}
          </span>
        </label>
      ))}
    </div>
  );
}

export function RecoveryBundleWidget() {
  const [includeSecrets, setIncludeSecrets] = useState(false);
  const [exportCats, setExportCats] = useState<string[]>(ALL_RECOVERY_IDS);
  const [savePath, setSavePath] = useState('');
  const [verifyStatus, setVerifyStatus] = useState<string | null>(null);
  const [verifyOk, setVerifyOk] = useState<boolean | null>(null);
  const [loadedSrc, setLoadedSrc] = useState<{ raw?: string; path?: string } | null>(null);
  const [bundleCats, setBundleCats] = useState<string[]>([]);
  const [bundleCounts, setBundleCounts] = useState<Record<string, number>>({});
  const [bundleRedacted, setBundleRedacted] = useState(false);
  const [restoreCats, setRestoreCats] = useState<string[]>([]);
  const [restoreMode, setRestoreMode] = useState<'replace' | 'merge'>('replace');
  const [busy, setBusy] = useState(false);
  const verifyFileRef = useRef<HTMLInputElement>(null);

  const exportBundle = async () => {
    if (!exportCats.length) return;
    setBusy(true);
    try {
      const resp = await endpoints.diagnostics.recoveryBundle(includeSecrets, exportCats);
      const bundle = (resp.bundle ?? resp) as Record<string, unknown>;
      const yaml = typeof resp.yaml === 'string' && resp.yaml.trim() ? resp.yaml : '';
      downloadBlobFile(
        yaml || JSON.stringify(bundle, null, 2),
        `tachyon-recovery-${Date.now()}.${yaml ? 'yaml' : 'json'}`,
        yaml ? 'application/x-yaml' : 'application/json',
      );
      const filesCount = Array.isArray(bundle.files) ? bundle.files.length : 0;
      const sha = String(bundle.manifest_sha256 ?? '').slice(0, 12);
      setVerifyOk(true);
      setVerifyStatus(`${tr('Выгружено файлов', 'Exported files')}: ${filesCount}${sha ? ` · SHA: ${sha}` : ''}`);
      showToast(tr('Пакет восстановления выгружен', 'Recovery bundle exported'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка экспорта', 'Export failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const saveToDisk = async () => {
    const p = savePath.trim();
    if (!p || !exportCats.length) return;
    setBusy(true);
    try {
      const resp = await endpoints.diagnostics.saveRecoveryBundle({
        include_secrets: includeSecrets,
        save_path: p,
        categories: exportCats,
      });
      setVerifyOk(true);
      setVerifyStatus(`${tr('Сохранено в', 'Saved to')}: ${String(resp.saved_path ?? p)}`);
      showToast(tr('Пакет сохранён на диск', 'Saved to disk'), 'success');
    } catch (err) {
      setVerifyOk(false);
      const msg = err instanceof Error ? err.message : tr('Ошибка сохранения', 'Save failed');
      setVerifyStatus(msg);
      showToast(msg, 'error');
    } finally {
      setBusy(false);
    }
  };

  const runVerify = async (src: { raw?: string; path?: string }) => {
    setBusy(true);
    try {
      const resp = await endpoints.diagnostics.verifyRecovery(src);
      const ok = resp.ok !== false && resp.valid !== false && (!Array.isArray(resp.errors) || !resp.errors.length);
      setVerifyOk(ok);
      if (ok) {
        const filesCount = Number(resp.checked_files ?? resp.file_count ?? resp.files_checked ?? 0);
        const fmt = String(resp.format ?? 'yaml').toUpperCase();
        const cats = Array.isArray(resp.categories)
          ? resp.categories.map(String).filter((c) => ALL_RECOVERY_IDS.includes(c))
          : [];
        const rawCounts = (resp.counts && typeof resp.counts === 'object' ? resp.counts : {}) as Record<string, unknown>;
        const counts: Record<string, number> = {};
        for (const [k, v] of Object.entries(rawCounts)) counts[k] = Number(v ?? 0);
        setLoadedSrc(src);
        setBundleCats(cats);
        setBundleCounts(counts);
        setBundleRedacted(resp.include_secrets === false);
        setRestoreCats(cats);
        setVerifyStatus(`${tr('Пакет корректен', 'Bundle valid')} · ${fmt}${filesCount ? ` (${filesCount})` : ''}`);
      } else {
        setLoadedSrc(null);
        setBundleCats([]);
        setRestoreCats([]);
        const errs = Array.isArray(resp.errors) ? resp.errors.join('; ') : String(resp.error ?? 'Invalid');
        setVerifyStatus(`${tr('Ошибка проверки', 'Verification failed')}: ${errs}`);
      }
    } catch (err) {
      setVerifyOk(false);
      setLoadedSrc(null);
      setBundleCats([]);
      setRestoreCats([]);
      setVerifyStatus(err instanceof Error ? err.message : 'YAML / JSON');
    } finally {
      setBusy(false);
    }
  };

  const applyRestore = async () => {
    if (!loadedSrc || !restoreCats.length) return;
    const ok = await confirmDialog({
      title: tr('Восстановить из пакета?', 'Restore from bundle?'),
      message:
        restoreMode === 'merge'
          ? tr('Выбранные разделы будут объединены с текущими.', 'Selected sections will be merged.')
          : tr('Выбранные разделы будут заменены из пакета.', 'Selected sections will be replaced.'),
      confirmLabel: tr('Восстановить', 'Restore'),
    });
    if (!ok) return;
    setBusy(true);
    try {
      const resp = await endpoints.diagnostics.restoreRecovery({
        ...loadedSrc,
        categories: restoreCats,
        mode: restoreMode,
      });
      await refreshBootstrap();
      draftStore.initBaseline(undefined);
      const done = Array.isArray(resp.restored_categories) ? resp.restored_categories.length : restoreCats.length;
      setVerifyOk(true);
      setVerifyStatus(`${tr('Восстановлено', 'Restored')}: ${done}`);
      showToast(tr('Восстановлено', 'Restored'), 'success');
    } catch (err) {
      setVerifyOk(false);
      const msg = err instanceof Error ? err.message : tr('Ошибка восстановления', 'Restore failed');
      setVerifyStatus(msg);
      showToast(msg, 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="tachyon-settings-list-card" data-recovery-bundle-widget>
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '6px' }}>
        <span class="ty-muted" style={{ fontSize: '12px' }}>YAML</span>
        <div class="ty-row" style={{ gap: '6px' }}>
          <button type="button" class="btn btn-sm" onClick={() => setExportCats(ALL_RECOVERY_IDS)}>
            {tr('Всё', 'All')}
          </button>
          <button type="button" class="btn btn-sm" onClick={() => setExportCats(ROUTES_RECOVERY_IDS)}>
            {tr('Секции и условия', 'Sections & conditions')}
          </button>
        </div>
      </div>

      <CatChecks ids={ALL_RECOVERY_IDS} selected={exportCats} onToggle={(id) => setExportCats((p) => toggleCat(p, id))} attr="export" />

      <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
        <Switch checked={includeSecrets} onChange={setIncludeSecrets} />
        {tr('Включить секреты, пароли и ключи', 'Include secrets, passwords and keys')}
      </label>

      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input mono"
          style={{ flex: '1 1 220px' }}
          value={savePath}
          placeholder="/mnt/usb/tachyon-recovery.yaml"
          onInput={(e) => setSavePath((e.currentTarget as HTMLInputElement).value)}
        />
        <button type="button" class="btn btn-sm" disabled={busy || !savePath.trim() || !exportCats.length} onClick={() => void saveToDisk()}>
          {tr('Сохранить на USB/диск', 'Save to USB/Disk')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy || !savePath.trim()} onClick={() => void runVerify({ path: savePath.trim() })}>
          {tr('Восстановить с диска', 'Restore from Disk')}
        </button>
      </div>

      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <button type="button" class="btn btn-sm btn-primary" disabled={busy || !exportCats.length} onClick={() => void exportBundle()}>
          {tr('Скачать YAML', 'Download YAML')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => verifyFileRef.current?.click()}>
          {tr('Восстановить из файла', 'Restore from File')}
        </button>
        <input
          ref={verifyFileRef}
          type="file"
          accept=".yaml,.yml,.json"
          style={{ display: 'none' }}
          onChange={(ev) => {
            const input = ev.currentTarget as HTMLInputElement;
            const file = input.files?.[0];
            if (file) void file.text().then((raw) => runVerify({ raw }));
            input.value = '';
          }}
        />
      </div>

      {verifyStatus && (
        <div class={verifyOk ? 'tachyon-auth-success' : 'tachyon-auth-error'} role="status" style={{ fontSize: '12px' }}>
          {verifyStatus}
        </div>
      )}

      {verifyOk && loadedSrc && bundleCats.length > 0 && (
        <div class="ty-stack" style={{ gap: '8px', paddingTop: '6px', borderTop: '1px solid var(--border)' }} data-recovery-restore-panel>
          <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '6px' }}>
            <span style={{ fontSize: '12.5px', fontWeight: 500 }}>{tr('Восстановить', 'Restore')}</span>
            <select
              class="ty-select"
              style={{ width: 'auto', fontSize: '12px' }}
              data-recovery-restore-mode
              value={restoreMode}
              onChange={(e) => setRestoreMode((e.currentTarget as HTMLSelectElement).value as 'replace' | 'merge')}
            >
              <option value="replace">{tr('Заменить', 'Replace')}</option>
              <option value="merge">{tr('Объединить', 'Merge')}</option>
            </select>
          </div>
          <CatChecks
            ids={bundleCats}
            selected={restoreCats}
            onToggle={(id) => setRestoreCats((p) => toggleCat(p, id))}
            attr="restore"
            counts={bundleCounts}
          />
          {bundleRedacted && (
            <span class="ty-muted" style={{ fontSize: '11.5px' }}>
              {tr('Скрытые секреты не перезапишутся.', 'Redacted secrets are kept.')}
            </span>
          )}
          <div>
            <button
              type="button"
              class="btn btn-sm btn-primary"
              data-recovery-restore-btn
              disabled={busy || !restoreCats.length}
              onClick={() => void applyRestore()}
            >
              {tr('Восстановить выбранное', 'Restore selected')}
            </button>
          </div>
        </div>
      )}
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
    const timer = window.setInterval(() => {
      if (typeof document === 'undefined' || !document.hidden) {
        void load();
      }
    }, 10_000);
    return () => window.clearInterval(timer);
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

  const generations = Array.isArray(status?.generations) ? status.generations : [];
  const count = Number(status?.count ?? status?.snapshots_count ?? generations.length);
  const dir = String(status?.dir ?? status?.path ?? '').trim();
  const mountValid = status?.mount_valid !== false;
  const coreObj = status?.core && typeof status.core === 'object' ? (status.core as Record<string, unknown>) : null;
  const runtimeObj = status?.runtime && typeof status.runtime === 'object' ? (status.runtime as Record<string, unknown>) : null;
  const schemaVersion = coreObj?.schema_version ?? status?.schema_version;
  const lastRestore =
    runtimeObj?.last_restore && typeof runtimeObj.last_restore === 'object'
      ? (runtimeObj.last_restore as Record<string, unknown>)
      : null;
  const shaOk = status?.sha_valid ?? status?.verified;

  return (
    <div class="tachyon-settings-list-card">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
        <div class="ty-stack" style={{ gap: '2px' }}>
          <span class="ty-muted" style={{ fontSize: '12px' }}>
            {status?.last_saved
              ? `${tr('Последнее сохранение', 'Last saved')}: ${String(status.last_saved)}`
              : tr('Сохранений ещё не было', 'No checkpoints saved yet')}
          </span>
          <span class="ty-muted mono" style={{ fontSize: '11px' }}>
            {status?.enabled === false ? tr('Выключено', 'Disabled') : tr('Активно', 'Enabled')}
            {dir ? ` · ${dir}` : ''}
            {` · ${tr('поколений', 'generations')}: ${count}`}
            {schemaVersion !== undefined ? ` · schema v${String(schemaVersion)}` : ''}
            {lastRestore?.state ? ` · restore: ${String(lastRestore.state)}` : ''}
            {typeof shaOk === 'boolean' ? (shaOk ? ' · SHA OK' : ' · SHA ERR') : ''}
          </span>
          {!mountValid && status?.mount_error && (
            <span class="ty-bad" style={{ fontSize: '11.5px' }}>{String(status.mount_error)}</span>
          )}
        </div>
        <div class="ty-row" style={{ gap: '6px' }}>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void load()}>
            {tr('Обновить', 'Refresh')}
          </button>
          <button
            type="button"
            class="btn btn-sm btn-primary"
            disabled={busy || !mountValid}
            onClick={() => void save()}
          >
            {tr('Сохранить сейчас', 'Save now')}
          </button>
        </div>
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
  const [counters, setCounters] = useState<Record<string, { packets?: number; bytes?: number }>>({});
  const [derpInfo, setDerpInfo] = useState<Record<string, unknown> | null>(null);
  const [label, setLabel] = useState('');
  const [source, setSource] = useState('');
  const [targetMode, setTargetMode] = useState<'cidr' | 'tailscale_derp'>('tailscale_derp');
  const [targetCidrs, setTargetCidrs] = useState('');
  const [udpPorts, setUdpPorts] = useState('3478');
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState<{
    label: string;
    source: string;
    target_mode: 'cidr' | 'tailscale_derp';
    target_cidrs: string;
    udp_ports: string;
  } | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.webrtc.list();
      setEntries(Array.isArray(resp.exceptions) ? (resp.exceptions as WebrtcStunEntry[]) : []);
      if (resp.counters && typeof resp.counters === 'object') {
        setCounters(resp.counters as Record<string, { packets?: number; bytes?: number }>);
      }
      if (resp.derp && typeof resp.derp === 'object') {
        setDerpInfo(resp.derp as Record<string, unknown>);
      }
    } catch {
      setEntries([]);
    }
  }, []);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => {
      if (typeof document === 'undefined' || !document.hidden) {
        void load();
      }
    }, 10_000);
    return () => window.clearInterval(timer);
  }, [load]);

  const persistList = async (next: WebrtcStunEntry[], okMsgRu: string, okMsgEn: string) => {
    setBusy(true);
    try {
      await endpoints.webrtc.save({ exceptions: next });
      await load();
      showToast(tr(okMsgRu, okMsgEn), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка STUN', 'STUN error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const parseStunDraft = (d: { label: string; source: string; target_mode: 'cidr' | 'tailscale_derp'; target_cidrs: string; udp_ports: string }) => {
    const src = d.source.trim();
    const ports = d.udp_ports.split(/[\s,;]+/).map((p) => Number(p.trim())).filter((n) => Number.isInteger(n) && n >= 1 && n <= 65535);
    const cidrs = d.target_cidrs.split(/[\s,;]+/).map((c) => c.trim()).filter(Boolean);
    if (!src || ports.length === 0 || (d.target_mode === 'cidr' && cidrs.length === 0)) return null;
    return {
      label: d.label.trim() || src,
      source: src,
      target_mode: d.target_mode,
      target_cidrs: d.target_mode === 'cidr' ? cidrs : [],
      udp_ports: ports,
    };
  };

  const add = async () => {
    if (!source.trim()) return;
    const parsed = parseStunDraft({ label, source, target_mode: targetMode, target_cidrs: targetCidrs, udp_ports: udpPorts });
    if (!parsed) {
      showToast(tr('Ошибка STUN', 'STUN error'), 'error');
      return;
    }
    setLabel('');
    setSource('');
    setTargetCidrs('');
    setUdpPorts('3478');
    await persistList([...entries, { id: `stun_${Date.now()}`, enabled: true, ...parsed }], 'Исключение STUN добавлено', 'STUN exception added');
  };

  const toggleEntry = async (id: string) => {
    const next = entries.map((e) => (e.id === id ? { ...e, enabled: !e.enabled } : e));
    await persistList(next, 'Правило STUN обновлено', 'STUN rule updated');
  };

  const remove = async (id: string) => {
    if (editingId === id) {
      setEditingId(null);
      setEditDraft(null);
    }
    await persistList(entries.filter((e) => e.id !== id), 'Правило STUN удалено', 'STUN rule removed');
  };

  const startEdit = (e: WebrtcStunEntry) => {
    setEditingId(e.id);
    setEditDraft({
      label: e.label || '',
      source: e.source || '',
      target_mode: e.target_mode === 'cidr' ? 'cidr' : 'tailscale_derp',
      target_cidrs: (e.target_cidrs || []).join(', '),
      udp_ports: (e.udp_ports || []).join(', '),
    });
  };

  const renderStunFields = (
    val: { label: string; source: string; target_mode: 'cidr' | 'tailscale_derp'; target_cidrs: string; udp_ports: string },
    update: (next: Partial<typeof val>) => void,
    withAria = false,
  ) => (
    <div class="tachyon-stream-settings-grid">
      <input
        type="text"
        class="ty-input"
        value={val.source}
        aria-label={withAria ? tr('Источник (IP / CIDR / MAC)', 'Source (IP / CIDR / MAC)') : undefined}
        placeholder={tr('Источник: 192.168.1.50', 'Source: 192.168.1.50')}
        onInput={(ev) => update({ source: (ev.currentTarget as HTMLInputElement).value })}
      />
      <input
        type="text"
        class="ty-input"
        value={val.label}
        aria-label={withAria ? tr('Название исключения', 'Exception label') : undefined}
        placeholder={tr('Метка (опционально)', 'Label (optional)')}
        onInput={(ev) => update({ label: (ev.currentTarget as HTMLInputElement).value })}
      />
      <select
        class="ty-select"
        value={val.target_mode}
        aria-label={withAria ? tr('Режим цели STUN', 'STUN target mode') : undefined}
        onChange={(ev) => update({ target_mode: (ev.currentTarget as HTMLSelectElement).value === 'cidr' ? 'cidr' : 'tailscale_derp' })}
      >
        <option value="tailscale_derp">Tailscale DERP</option>
        <option value="cidr">CIDR</option>
      </select>
      {val.target_mode === 'cidr' && (
        <input
          type="text"
          class="ty-input mono"
          value={val.target_cidrs}
          aria-label={withAria ? tr('Целевые CIDR', 'Target CIDRs') : undefined}
          placeholder="203.0.113.0/24"
          onInput={(ev) => update({ target_cidrs: (ev.currentTarget as HTMLInputElement).value })}
        />
      )}
      <input
        type="text"
        class="ty-input mono"
        value={val.udp_ports}
        aria-label={withAria ? tr('UDP-порты', 'UDP ports') : undefined}
        placeholder="3478, 41641"
        onInput={(ev) => update({ udp_ports: (ev.currentTarget as HTMLInputElement).value })}
      />
    </div>
  );

  const saveEdit = async (id: string) => {
    const parsed = editDraft && parseStunDraft(editDraft);
    if (!parsed) {
      showToast(tr('Ошибка STUN', 'STUN error'), 'error');
      return;
    }
    const next = entries.map((e) => (e.id === id ? { ...e, ...parsed } : e));
    setEditingId(null);
    setEditDraft(null);
    await persistList(next, 'Правило STUN обновлено', 'STUN rule updated');
  };

  const refreshDerp = async () => {
    setBusy(true);
    try {
      await endpoints.webrtc.refreshDerp();
      await load();
      showToast(tr('Список DERP обновлён', 'DERP list refreshed'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка DERP', 'DERP error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const derpCount =
    derpInfo &&
    (derpInfo.ipv4_count !== undefined || derpInfo.ipv6_count !== undefined)
      ? Number(derpInfo.ipv4_count ?? 0) + Number(derpInfo.ipv6_count ?? 0)
      : Number(derpInfo?.count ?? derpInfo?.cidr_count ?? 0);

  return (
    <div class="tachyon-settings-list-card" data-webrtc-stun-widget>
      <div class="tachyon-ipv6-warning-banner" role="status">
        {tr(
          'Исключения STUN применяются на уровне маршрутизатора для указанных устройств и ослабляют защиту от утечек WebRTC для заданных портов.',
          'STUN exceptions apply device-wide for matched sources and relax WebRTC leak protection on the configured UDP ports.',
        )}
      </div>

      {derpInfo && (
        <div class="ty-muted mono" style={{ fontSize: '11.5px' }}>
          {tr('База DERP', 'DERP list')}: {derpCount} CIDR
          {derpInfo.updated_at ? ` · ${formatSnapshotTime(String(derpInfo.updated_at))}` : ''}
        </div>
      )}

      {renderStunFields(
        { label, source, target_mode: targetMode, target_cidrs: targetCidrs, udp_ports: udpPorts },
        (p) => {
          if (p.label !== undefined) setLabel(p.label);
          if (p.source !== undefined) setSource(p.source);
          if (p.target_mode !== undefined) setTargetMode(p.target_mode);
          if (p.target_cidrs !== undefined) setTargetCidrs(p.target_cidrs);
          if (p.udp_ports !== undefined) setUdpPorts(p.udp_ports);
        },
        true,
      )}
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
          {entries.map((e) => {
            const cnt = counters[e.id];
            const isEditing = editingId === e.id && editDraft !== null;
            return (
              <div key={e.id} class="ty-snapshot-row" style={{ flexDirection: 'column', alignItems: 'stretch', gap: '8px' }}>
                <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
                  <label class="ty-row" style={{ gap: '8px', flex: '1 1 200px' }}>
                    <Switch
                      checked={e.enabled !== false}
                      disabled={busy}
                      onChange={() => void toggleEntry(e.id)}
                    />
                    <span class="mono" style={{ fontSize: '12px' }}>
                      {e.label || e.source} · {e.source} → {e.target_mode} ({(e.udp_ports || []).join(',')})
                    </span>
                  </label>
                  <div class="ty-row" style={{ gap: '8px' }}>
                    {cnt && (
                      <span class="tachyon-stream-tag ty-tabnum">
                        {cnt.packets ?? 0} pkts / {cnt.bytes ?? 0} B
                      </span>
                    )}
                    <button
                      type="button"
                      class="btn btn-sm"
                      disabled={busy}
                      onClick={() => {
                        if (isEditing) {
                          setEditingId(null);
                          setEditDraft(null);
                        } else {
                          startEdit(e);
                        }
                      }}
                    >
                      {isEditing ? tr('Отмена', 'Cancel') : tr('Изменить', 'Edit')}
                    </button>
                    <button type="button" class="btn btn-sm btn-danger" disabled={busy} onClick={() => void remove(e.id)}>
                      {tr('Удалить', 'Delete')}
                    </button>
                  </div>
                </div>
                {isEditing && editDraft && (
                  <div class="ty-stack" style={{ gap: '6px' }} data-stun-inline-edit={e.id}>
                    {renderStunFields(editDraft, (p) => setEditDraft({ ...editDraft, ...p }))}
                    <div class="ty-row" style={{ gap: '6px' }}>
                      <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={() => void saveEdit(e.id)}>
                        {tr('Сохранить', 'Save')}
                      </button>
                    </div>
                  </div>
                )}
              </div>
            );
          })}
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

function ListUpdateProgressBody({
  onDone,
  onClose,
}: {
  onDone: (msg: string, ok: boolean) => void;
  onClose: () => void;
}) {
  const [step, setStep] = useState<0 | 1 | 2>(0);
  const [done, setDone] = useState(false);
  const [failed, setFailed] = useState(false);
  const [message, setMessage] = useState(
    tr('Подготовка к обновлению списков…', 'Preparing list update…'),
  );

  useEffect(() => {
    let active = true;
    let pollTimer: number | null = null;
    const runUpdate = async () => {
      try {
        setStep(1);
        setMessage(tr('Загрузка удалённых списков…', 'Downloading remote lists…'));
        const resp = await endpoints.updates.updateLists({});
        if (!active) return;
        const nestedResult =
          resp.result && typeof resp.result === 'object'
            ? (resp.result as Record<string, unknown>)
            : null;
        const failedCount = Number(resp.failed_count ?? nestedResult?.failed_count ?? 0) || 0;
        const lastError = String(
          resp.error ?? resp.last_error ?? nestedResult?.error ?? nestedResult?.last_error ?? '',
        );
        const applyMsg = String(
          resp.message ||
            nestedResult?.message ||
            tr('Обновление списков запущено', 'List update started'),
        );
        const rawStatus = String(resp.status ?? '').toLowerCase();
        const nestedFailed = nestedResult?.ok === false;
        if (resp.ok === false || nestedFailed || rawStatus === 'failed' || rawStatus === 'error') {
          const errMsg = lastError && !applyMsg.includes(lastError) ? `${applyMsg}: ${lastError}` : (lastError || applyMsg);
          setFailed(true);
          setDone(true);
          setMessage(errMsg);
          onDone(errMsg, false);
          return;
        }
        const doneMsg = failedCount > 0 && lastError && !applyMsg.includes(lastError)
          ? `${applyMsg} (${lastError})`
          : applyMsg;
        setStep(2);
        setMessage(tr('Применение правил…', 'Applying rules…'));
        const checkStatus = async (attempts: number) => {
          if (!active) return;
          try {
            const st = await endpoints.updates.status();
            if (!active) return;
            const stStr = String(st.status ?? '').toLowerCase();
            if (st.running === false || stStr === 'completed' || stStr === 'done' || stStr === 'ok' || stStr === 'idle' || attempts >= 15) {
              const isErr = stStr === 'failed' || stStr === 'error';
              const finalMsg = String(st.last_error ?? st.error ?? st.message ?? doneMsg);
              setFailed(isErr);
              setDone(true);
              setMessage(isErr ? finalMsg : String(st.message ?? doneMsg));
              onDone(isErr ? finalMsg : String(st.message ?? doneMsg), !isErr);
              return;
            }
          } catch {
            // Fall back to initial response once status polling fails.
            setDone(true);
            setMessage(doneMsg);
            onDone(doneMsg, true);
            return;
          }
          pollTimer = window.setTimeout(() => void checkStatus(attempts + 1), 800);
        };
        if (rawStatus === 'running' || resp.running === true) {
          pollTimer = window.setTimeout(() => void checkStatus(0), 600);
        } else {
          setDone(true);
          setMessage(doneMsg);
          onDone(doneMsg, true);
        }
      } catch (err) {
        if (!active) return;
        const msg = err instanceof Error ? err.message : tr('Ошибка обновления списков', 'List update failed');
        setFailed(true);
        setDone(true);
        setMessage(msg);
        onDone(msg, false);
      }
    };
    void runUpdate();
    return () => {
      active = false;
      if (pollTimer !== null) window.clearTimeout(pollTimer);
    };
  }, [onDone]);

  const steps = [
    tr('Подготовка', 'Preparing'),
    tr('Загрузка списков', 'Downloading lists'),
    tr('Применение правил', 'Applying rules'),
  ];

  return (
    <div class="ty-stack" data-list-update-progress-modal>
      <div class="tachyon-update-steps">
        {steps.map((label, idx) => {
          const isCurrent = !done && step === idx;
          const isComplete = done && !failed ? true : idx < step;
          return (
            <div
              key={label}
              class={`tachyon-update-step${isComplete ? ' is-done' : ''}${isCurrent ? ' is-active' : ''}${done && failed && step === idx ? ' is-error' : ''}`}
            >
              <span class="tachyon-update-step__num">{idx + 1}</span>
              <span>{label}</span>
            </div>
          );
        })}
      </div>
      <p style={{ margin: 0, fontSize: '13px', color: failed ? 'var(--danger)' : 'var(--text2)' }}>
        {message}
      </p>
      <ModalActions>
        <button type="button" class="btn btn-primary" disabled={!done} onClick={onClose}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function UpdateListsNowWidget() {
  const [busy, setBusy] = useState(false);
  const [resultText, setResultText] = useState('');
  const [updatedAt, setUpdatedAt] = useState<string>('');

  const loadStatus = () => {
    void endpoints.updates.status()
      .then((st) => {
        const ts = Number(st.updated_at ?? 0);
        if (ts > 0) setUpdatedAt(formatSnapshotTime(ts));
      })
      .catch(() => {});
  };

  useEffect(() => {
    loadStatus();
  }, []);

  const run = () => {
    setBusy(true);
    setResultText('');
    let modalId = '';
    modalId = openModal({
      title: tr('Обновление списков правил', 'Updating rule lists'),
      size: 'md',
      onClose: () => {
        setBusy(false);
      },
      content: (
        <ListUpdateProgressBody
          onDone={(msg, ok) => {
            setBusy(false);
            setResultText(msg);
            loadStatus();
            showToast(msg, ok ? 'success' : 'error');
          }}
          onClose={() => {
            if (modalId) closeModal(modalId);
          }}
        />
      ),
    });
  };

  return (
    <div class="ty-row" style={{ gap: '10px', flexWrap: 'wrap' }}>
      <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={run}>
        {busy ? tr('Обновление…', 'Updating…') : tr('Обновить списки сейчас', 'Update lists now')}
      </button>
      {updatedAt && (
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          {tr('Обновлено:', 'Updated:')} {updatedAt}
        </span>
      )}
      {resultText && (
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          {resultText}
        </span>
      )}
    </div>
  );
}
