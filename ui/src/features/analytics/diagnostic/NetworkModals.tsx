import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { appStore, useAppSelector } from '../../../store/appStore';
import { draftStore } from '../../../store/draftStore';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import { asArray, asBool, asNumber, asRecord, asString, extractErrorMessage } from '../helpers';

/* Lazy openers for full beta.8 modals */
export function openDnsBenchmarkModal(): void {
  void import('../modals/DnsBenchmarkModal')
    .then((mod) => mod.openDnsBenchmarkModal())
    .catch(() => showToast(tr('Не удалось открыть бенчмарк DNS', 'Failed to open DNS benchmark'), 'error'));
}

export function openLeakCheckModal(): void {
  void import('../modals/LeakCheckModal')
    .then((mod) => mod.openLeakCheckModal())
    .catch(() => showToast(tr('Не удалось открыть проверку утечек', 'Failed to open leak check'), 'error'));
}

export function openStabilityModal(): void {
  void import('../modals/StabilityModal')
    .then((mod) => mod.openStabilityModal())
    .catch(() => showToast(tr('Не удалось открыть отчёт стабильности', 'Failed to open stability report'), 'error'));
}

export function openTlsProbeModal(): void {
  void import('../modals/TlsProbeModal')
    .then((mod) => mod.openTlsProbeModal())
    .catch(() => showToast(tr('Не удалось открыть TLS-пробу', 'Failed to open TLS probe'), 'error'));
}

/* MTU Scan (syncs store after apply) */
function MtuScanModalContent({ modalId }: { modalId: string }) {
  const [target, setTarget] = useState('1.1.1.1');
  const [scanning, setScanning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<JsonRecord | null>(null);

  const runScan = async () => {
    setScanning(true);
    setError(null);
    try {
      setResult(asRecord(await endpoints.diagnostics.mtuScan({ target: target.trim() || '1.1.1.1' })));
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка сканирования MTU', 'MTU scan failed')));
    } finally {
      setScanning(false);
    }
  };

  const recMtu = asNumber(result?.recommended_mtu, 0);
  const recWg = asNumber(result?.recommended_wg_mtu, 0);
  const allFailed = asBool(result?.all_failed, false);
  const rows = asArray(result?.results).map(asRecord);

  const applyMtu = async () => {
    if (!recMtu || allFailed) return;
    try {
      await endpoints.config.saveSettings({ tun_mtu: recMtu });
      draftStore.setField('settings', 'tun_mtu', recMtu);
      const prev = appStore.getState().store;
      if (prev) {
        appStore.setState({
          store: { ...prev, settings: { ...asRecord(prev.settings), tun_mtu: recMtu } },
        });
      }
      showToast(tr(`TUN MTU установлен: ${recMtu}`, `TUN MTU saved: ${recMtu}`), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось сохранить MTU', 'Failed to save MTU')), 'error');
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class="ty-muted" style={{ fontSize: '12px' }}>
        {tr('Проверяет фрагментацию DF-пакетами в диапазоне 1460..1280 байт.', 'Probes DF-packet fragmentation across 1460..1280 bytes.')}
      </div>
      <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 180px' }}
          value={target}
          onInput={(e) => setTarget((e.currentTarget as HTMLInputElement).value)}
          placeholder="1.1.1.1"
        />
        <button type="button" class="btn btn-primary" disabled={scanning} onClick={() => void runScan()}>
          {scanning ? tr('Сканирование...', 'Scanning...') : tr('Сканировать MTU', 'Scan MTU')}
        </button>
      </div>

      {error && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}

      {result && (
        <div class={`tachyon-health-card ${allFailed ? 'is-warn' : 'is-ok'}`} style={{ flexWrap: 'wrap' }}>
          <div style={{ fontSize: '12.5px', fontVariantNumeric: 'tabular-nums' }}>
            {allFailed
              ? tr('Узел не ответил на ICMP DF-запросы', 'Target did not reply to ICMP DF probes')
              : tr(`Рекомендуемый MTU: ${recMtu} (WireGuard/AWG: ${recWg})`, `Recommended MTU: ${recMtu} (WireGuard/AWG: ${recWg})`)}
          </div>
          {!allFailed && recMtu > 0 && (
            <button type="button" class="btn btn-sm" onClick={() => void applyMtu()}>
              {tr(`Применить MTU (${recMtu})`, `Apply MTU (${recMtu})`)}
            </button>
          )}
        </div>
      )}

      {rows.length > 0 && (
        <div class="tbl-wrap">
          <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
            <thead>
              <tr>
                <th>MTU</th>
                <th>ICMP Payload</th>
                <th>{tr('Статус', 'Status')}</th>
                <th style={{ textAlign: 'right' }}>{tr('Задержка', 'Latency')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row, idx) => {
                const ok = asBool(row.ok, false);
                return (
                  <tr key={`${asNumber(row.mtu, idx)}-${idx}`}>
                    <td>{asNumber(row.mtu, 0)}</td>
                    <td>{asNumber(row.payload_bytes, 0)} B</td>
                    <td><span class={`badge ${ok ? 'badge-ok' : 'badge-danger'}`}>{ok ? 'OK' : tr('Потеря / DF', 'Drop / DF')}</span></td>
                    <td style={{ textAlign: 'right' }}>{ok ? `${asNumber(row.latency_ms, 0)} ms` : '—'}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>{tr('Закрыть', 'Close')}</button>
      </ModalActions>
    </div>
  );
}

export function openMtuScanModal(): void {
  const modalId = 'diag-mtu-scan';
  openModal({
    id: modalId,
    title: tr('Автоподбор MTU (1460..1280)', 'MTU Auto Scan (1460..1280)'),
    size: 'lg',
    content: <MtuScanModalContent modalId={modalId} />,
  });
}

/* Speedtest (dynamic enabled sections + Hetzner + selectel default + poll on mount) */
function SpeedtestModalContent({ modalId }: { modalId: string }) {
  const storeSections = useAppSelector((s) => s.store?.sections);
  const [sizeMb, setSizeMb] = useState('25');
  const [section, setSection] = useState('direct');
  const [mirror, setMirror] = useState('selectel');
  const [snap, setSnap] = useState<JsonRecord | null>(null);
  const [error, setError] = useState<string | null>(null);
  const pollRef = useRef<ReturnType<typeof setInterval> | null>(null);
  const runningRef = useRef(false);
  const mountedRef = useRef(true);

  const sectionOptions = asArray(storeSections)
    .map(asRecord)
    .filter((sec) => sec.enabled !== false && sec.enabled !== '0')
    .map((sec) => {
      const id = asString(sec.id ?? sec['.name']).trim();
      const label = asString(sec.label ?? sec.name, id).trim() || id;
      const mixedPort = asBool(sec.mixed_proxy_enabled, false) && asNumber(sec.mixed_proxy_port, 0) > 0
        ? ` (:${asNumber(sec.mixed_proxy_port, 0)})`
        : '';
      return { id, label: `${label}${mixedPort}` };
    })
    .filter((sec) => sec.id && sec.id !== 'global' && sec.id !== 'default');

  const stopPolling = useCallback(() => {
    if (pollRef.current !== null) {
      clearInterval(pollRef.current);
      pollRef.current = null;
    }
  }, []);

  const pollStatus = useCallback(async () => {
    try {
      const next = asRecord(await endpoints.diagnostics.speedtestStatus());
      if (!mountedRef.current) return;
      const isRun = asBool(next.running, false);
      runningRef.current = isRun;
      setSnap(next);
      if (isRun && pollRef.current === null) {
        pollRef.current = setInterval(() => {
          void pollStatus();
        }, 600);
      } else if (!isRun) {
        stopPolling();
      }
    } catch (err) {
      if (!mountedRef.current) return;
      stopPolling();
      setError(extractErrorMessage(err, tr('Ошибка статуса замера', 'Speedtest status error')));
    }
  }, [stopPolling]);

  useEffect(() => {
    mountedRef.current = true;
    void pollStatus();
    return () => {
      mountedRef.current = false;
      stopPolling();
      if (runningRef.current) {
        runningRef.current = false;
        void endpoints.diagnostics.speedtestCancel().catch(() => undefined);
      }
    };
  }, [pollStatus, stopPolling]);

  const startTest = async () => {
    stopPolling();
    setError(null);
    try {
      const res = asRecord(await endpoints.diagnostics.speedtestStart({ size_mb: Number(sizeMb), section, mirror }));
      if (!mountedRef.current) return;
      runningRef.current = asBool(res.running, true);
      setSnap(res);
      pollRef.current = setInterval(() => {
        void pollStatus();
      }, 600);
    } catch (err) {
      if (!mountedRef.current) return;
      setError(extractErrorMessage(err, tr('Не удалось запустить замер', 'Speedtest failed to start')));
    }
  };

  const cancelTest = async () => {
    try {
      await endpoints.diagnostics.speedtestCancel();
      stopPolling();
      await pollStatus();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка отмены', 'Cancel failed')), 'error');
    }
  };

  const running = asBool(snap?.running, false);
  const totalBytes = asNumber(snap?.total_bytes, 0);
  const downloaded = asNumber(snap?.downloaded_bytes, 0);
  const pct = totalBytes > 0 ? Math.min(100, Math.round((downloaded / totalBytes) * 100)) : 0;
  const mbps = asNumber(snap?.mbps, 0).toFixed(2);
  const dlMb = (downloaded / (1024 * 1024)).toFixed(1);
  const totMb = asNumber(snap?.size_mb, Number(sizeMb) || 25);

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(130px, 1fr))', gap: '8px' }}>
        <select class="ty-select" aria-label={tr('Размер', 'Size')} value={sizeMb} disabled={running} onChange={(e) => setSizeMb((e.currentTarget as HTMLSelectElement).value)}>
          <option value="10">10 MB</option>
          <option value="25">25 MB</option>
          <option value="50">50 MB</option>
          <option value="100">100 MB</option>
        </select>
        <select class="ty-select" aria-label={tr('Канал', 'Target')} value={section} disabled={running} onChange={(e) => setSection((e.currentTarget as HTMLSelectElement).value)}>
          <option value="direct">{tr('Прямой WAN', 'Direct WAN')}</option>
          <option value="core">{tr('Через ядро', 'Through Core')}</option>
          {sectionOptions.map((opt) => (
            <option key={opt.id} value={opt.id}>{opt.label}</option>
          ))}
        </select>
        <select class="ty-select" aria-label={tr('Зеркало', 'Mirror')} value={mirror} disabled={running} onChange={(e) => setMirror((e.currentTarget as HTMLSelectElement).value)}>
          <option value="selectel">Selectel (RU)</option>
          <option value="cachefly">CacheFly (CDN)</option>
          <option value="cloudflare">Cloudflare</option>
          <option value="hetzner">Hetzner (DE)</option>
        </select>
      </div>

      <div style={{ display: 'flex', gap: '8px' }}>
        <button type="button" class="btn btn-primary" disabled={running} onClick={() => void startTest()}>
          {running ? tr('Идёт замер...', 'Running...') : tr('Запустить замер', 'Start speedtest')}
        </button>
        {running && (
          <button type="button" class="btn btn-danger" onClick={() => void cancelTest()}>
            {tr('Отменить', 'Cancel')}
          </button>
        )}
      </div>

      {error && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}

      {snap && (
        <div class="card ty-stack" style={{ gap: '8px', fontVariantNumeric: 'tabular-nums' }}>
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
            <span style={{ fontSize: '18px', fontWeight: 700 }}>{mbps} Mbps</span>
            <span class="badge badge-proto">{pct}%</span>
          </div>
          <div class="progress">
            <div class="progress-fill" style={{ width: `${Math.max(2, pct)}%` }} />
          </div>
          <div class="ty-muted" style={{ fontSize: '12px' }}>
            {dlMb} / {totMb} MB · {asNumber(snap.elapsed_ms, 0)} ms
            {!running && (asString(snap.status) === 'completed' || asString(snap.status) === 'cancelled' || asBool(snap.cancelled, false)) && (
              <> · <strong>{asBool(snap.cancelled, false) || asString(snap.status) === 'cancelled' ? tr('Отменено', 'Cancelled') : tr('Завершено', 'Completed')}</strong></>
            )}
          </div>
          {asString(snap.error) && <div class="badge badge-danger" style={{ whiteSpace: 'normal' }}>{asString(snap.error)}</div>}
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>{tr('Закрыть', 'Close')}</button>
      </ModalActions>
    </div>
  );
}

export function openSpeedtestModal(): void {
  const modalId = 'diag-speedtest';
  openModal({
    id: modalId,
    title: tr('Потоковый спидтест канала (10–100 МБ)', 'Channel Speedtest (10–100 MB)'),
    size: 'md',
    content: <SpeedtestModalContent modalId={modalId} />,
  });
}
