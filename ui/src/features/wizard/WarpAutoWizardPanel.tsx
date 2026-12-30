import { useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { Select } from '../../components/Select';
import { tr } from '../../i18n';
import { appStore } from '../../store/appStore';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asRecord, asString } from '../dashboard/helpers';
import { resolveWizardSourceName, type WizardDraft } from './wizardSteps';

export interface WarpAutoWizardPanelProps {
  sourceId: string;
  draft: WizardDraft;
  onPatch: (patch: Partial<WizardDraft>) => void;
}

interface WarpAutoSlotRow {
  slot: number;
  tag: string;
  endpoint: string;
  health: string;
  pinned: boolean;
}

interface WarpAutoServiceOption {
  id: string;
  name: string;
}

function healthBadgeInfo(health: string): { cls: string; label: string } {
  const norm = health.trim().toLowerCase();
  if (norm === 'ok' || norm === 'healthy' || norm === 'ready' || norm === 'online') {
    return { cls: 'badge-ok', label: health };
  }
  if (norm === 'degraded' || norm === 'warn' || norm === 'warning' || norm === 'checking') {
    return { cls: 'badge-warn', label: health };
  }
  if (norm === 'error' || norm === 'failed' || norm === 'down' || norm === 'offline' || norm === 'unhealthy') {
    return { cls: 'badge-danger', label: health };
  }
  return { cls: 'badge-off', label: health || 'unknown' };
}

export function WarpAutoWizardPanel({ sourceId, draft, onPatch }: WarpAutoWizardPanelProps) {
  const [busy, setBusy] = useState(false);
  const [scannerReady, setScannerReady] = useState(true);
  const [scanning, setScanning] = useState(false);
  const [slots, setSlots] = useState<WarpAutoSlotRow[]>([]);
  const [services, setServices] = useState<WarpAutoServiceOption[]>([]);
  const [exportText, setExportText] = useState('');
  const [statusError, setStatusError] = useState('');
  const persistedKeyRef = useRef('');

  const ensureSourcePersisted = async (): Promise<boolean> => {
    const payload: JsonRecord = {
      id: sourceId,
      enabled: true,
      name: resolveWizardSourceName(draft),
      source_type: 'warp_auto',
      warp_auto_protocol: draft.warpAutoProtocol || 'auto',
      warp_auto_count: Math.max(1, Math.min(8, draft.warpAutoCount || 3)),
      warp_auto_services: draft.warpAutoServices,
      warp_auto_match_mode: draft.warpAutoMatchMode || 'all',
    };
    const key = JSON.stringify(payload);
    const existingSources = Array.isArray(appStore.getState().store?.outbound_sources)
      ? (appStore.getState().store?.outbound_sources as JsonRecord[])
      : [];
    const existsInStore = existingSources.some(
      (s) => asString(s.id) === sourceId && asString(s.source_type) === 'warp_auto',
    );
    if (existsInStore && persistedKeyRef.current === key) {
      return true;
    }
    const res = await endpoints.sources.save(payload);
    if (res && res.ok === false) {
      setStatusError(
        asString(res.error, tr('Не удалось сохранить источник WARP Auto', 'Failed to save WARP Auto source')),
      );
      return false;
    }
    persistedKeyRef.current = key;
    await appStore.refreshBootstrap();
    return true;
  };

  const loadStatusAndServices = async () => {
    setStatusError('');
    const [statusRes, servicesRes] = await Promise.allSettled([
      endpoints.warpAuto.status(sourceId),
      endpoints.warpAuto.services(),
    ]);
    if (statusRes.status === 'fulfilled') {
      const data = asRecord(statusRes.value);
      setScannerReady(asBool(data.native_scanner_available, true));
      const srcList = (Array.isArray(data.sources) ? data.sources : []).map(asRecord);
      const target =
        srcList.find((s) => asString(s.source_id) === sourceId) ??
        (data.source && typeof data.source === 'object' ? asRecord(data.source) : null) ??
        null;
      if (target) {
        setScanning(asBool(target.scanning, false));
        const rawSlots = (Array.isArray(target.slots) ? target.slots : []).map((item) => {
          const rec = asRecord(item);
          return {
            slot: asNumber(rec.slot, 0),
            tag: asString(rec.tag, `slot-${asNumber(rec.slot, 0)}`),
            endpoint: asString(rec.endpoint),
            health: asString(rec.health, 'unknown'),
            pinned: asBool(rec.pinned, false),
          };
        });
        setSlots(rawSlots.filter((s) => s.slot > 0));
      }
    } else {
      setStatusError(
        statusRes.reason instanceof Error
          ? statusRes.reason.message
          : tr('Не удалось получить статус WARP Auto', 'Failed to fetch WARP Auto status'),
      );
    }

    if (servicesRes.status === 'fulfilled') {
      const svcData = asRecord(servicesRes.value);
      const list = (Array.isArray(svcData.services) ? svcData.services : [])
        .map((item) => {
          const rec = asRecord(item);
          const id = asString(rec.id || rec.key);
          if (!id) return null;
          return { id, name: asString(rec.name || rec.label, id) };
        })
        .filter((x): x is WarpAutoServiceOption => x !== null);
      setServices(list.slice(0, 18));
    }
  };

  useEffect(() => {
    persistedKeyRef.current = '';
    void loadStatusAndServices();
  }, [sourceId]);

  const toggleService = (id: string) => {
    const exists = draft.warpAutoServices.includes(id);
    const next = exists
      ? draft.warpAutoServices.filter((v) => v !== id)
      : [...draft.warpAutoServices, id];
    onPatch({ warpAutoServices: next });
  };

  const handleScan = async () => {
    setBusy(true);
    setStatusError('');
    try {
      if (!(await ensureSourcePersisted())) return;
      const res = await endpoints.warpAuto.scan({ id: sourceId, async: true });
      if (res && asBool(res.ok, true)) {
        setScanning(true);
        showToast(tr('Сканирование WARP Auto запущено', 'WARP Auto scan started'), 'success');
      } else {
        setStatusError(asString(res?.error, tr('Не удалось запустить сканирование', 'Scan failed')));
      }
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleCancel = async () => {
    setBusy(true);
    try {
      await endpoints.warpAuto.cancel(sourceId);
      setScanning(false);
      showToast(tr('Сканирование остановлено', 'Scan cancelled'), 'info');
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleReset = async () => {
    setBusy(true);
    setStatusError('');
    try {
      if (!(await ensureSourcePersisted())) return;
      await endpoints.warpAuto.reset(sourceId);
      setSlots([]);
      showToast(tr('Результаты WARP Auto сброшены', 'WARP Auto results reset'), 'info');
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleTogglePin = async (row: WarpAutoSlotRow) => {
    setStatusError('');
    try {
      if (!(await ensureSourcePersisted())) return;
      await endpoints.warpAuto.pin({ id: sourceId, slot: row.slot, pinned: !row.pinned });
      setSlots((prev) =>
        prev.map((item) =>
          item.slot === row.slot ? { ...item, pinned: !item.pinned } : item,
        ),
      );
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleDeploy = async () => {
    setBusy(true);
    setStatusError('');
    try {
      if (!(await ensureSourcePersisted())) return;
      await endpoints.warpAuto.deploy({ source_id: sourceId, mode: 'balancer' });
      showToast(tr('Слоты WARP Auto развёрнуты в балансировщик', 'WARP Auto slots deployed'), 'success');
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleExport = async () => {
    setBusy(true);
    setStatusError('');
    try {
      if (!(await ensureSourcePersisted())) return;
      const data: JsonRecord = await endpoints.warpAuto.exportConfig(sourceId);
      setExportText(JSON.stringify(data, null, 2));
    } catch (err) {
      setStatusError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="ty-wizard__warp-auto" data-wizard-warp-auto>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
        <div class="ty-wizard__section-title">
          {tr('Cloudflare WARP Auto (управляемый пул)', 'Cloudflare WARP Auto (managed pool)')}
        </div>
        <span class={`badge ${scannerReady ? 'badge-ok' : 'badge-warn'}`}>
          {scanning
            ? tr('Сканирование', 'Scanning')
            : scannerReady
              ? tr('Сканер готов', 'Scanner ready')
              : tr('Ожидание', 'Idle')}
        </span>
      </div>

      <div class="ty-wizard__row-2">
        <label class="ty-wizard__field">
          <span class="ty-wizard__label">{tr('Протокол', 'Protocol')}</span>
          <Select
            value={draft.warpAutoProtocol}
            options={[
              { value: 'auto', label: tr('Авто (AWG / MASQUE)', 'Auto (AWG / MASQUE)') },
              { value: 'awg', label: 'AmneziaWG' },
              { value: 'masque', label: 'MASQUE (HTTP/3)' },
            ]}
            onChange={(val) => onPatch({ warpAutoProtocol: val })}
          />
        </label>
        <label class="ty-wizard__field">
          <span class="ty-wizard__label">{tr('Количество слотов', 'Slot count')}</span>
          <input
            type="number"
            min={1}
            max={8}
            class="ty-input"
            value={String(draft.warpAutoCount)}
            onInput={(e) => {
              const n = Number((e.currentTarget as HTMLInputElement).value);
              onPatch({ warpAutoCount: Number.isFinite(n) ? Math.max(1, Math.min(8, n)) : 3 });
            }}
          />
        </label>
      </div>

      {services.length > 0 && (
        <div class="ty-wizard__field">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
            <span class="ty-wizard__label">
              {tr('Проверяемые сервисы', 'Service checks')}
            </span>
            <label class="ty-row" style={{ gap: '6px', fontSize: '12px' }}>
              <span class="ty-muted">{tr('Совпадение:', 'Match mode:')}</span>
              <select
                class="ty-select"
                data-warp-auto-match-mode
                style={{ width: 'auto', minHeight: '28px', fontSize: '12px' }}
                value={draft.warpAutoMatchMode || 'all'}
                onChange={(e) => onPatch({ warpAutoMatchMode: (e.currentTarget as HTMLSelectElement).value })}
              >
                <option value="all">{tr('Все сервисы (all)', 'All services (all)')}</option>
                <option value="any">{tr('Хотя бы один (any)', 'Any service (any)')}</option>
              </select>
            </label>
          </div>
          <div class="ty-wizard__chip-grid">
            {services.map((svc) => {
              const active = draft.warpAutoServices.includes(svc.id);
              return (
                <button
                  key={svc.id}
                  type="button"
                  class={`btn btn-sm${active ? ' btn-primary' : ''}`}
                  onClick={() => toggleService(svc.id)}
                >
                  {svc.name}
                </button>
              );
            })}
          </div>
        </div>
      )}

      <div class="ty-wizard__pills">
        <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={() => void handleScan()}>
          {tr('Сканировать', 'Scan')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void handleCancel()}>
          {tr('Отменить', 'Cancel')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void handleReset()}>
          {tr('Сбросить', 'Reset')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void handleDeploy()}>
          {tr('Развернуть слоты', 'Deploy slots')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void handleExport()}>
          {tr('Экспорт', 'Export')}
        </button>
      </div>

      {slots.length > 0 && (
        <div class="ty-stack" style={{ gap: '4px' }}>
          {slots.map((row) => {
            const hInfo = healthBadgeInfo(row.health);
            return (
              <div
                key={row.slot}
                style={{
                  display: 'flex',
                  justifyContent: 'space-between',
                  alignItems: 'center',
                  gap: '8px',
                  padding: '6px 8px',
                  borderRadius: 'var(--r-xs)',
                  border: '1px solid var(--border)',
                  fontSize: '12px',
                  fontVariantNumeric: 'tabular-nums',
                }}
              >
                <span style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', flexWrap: 'wrap' }}>
                  <span>#{row.slot} {row.tag} · {row.endpoint || '—'}</span>
                  <span class={`badge ${hInfo.cls}`} data-warp-slot-health={row.slot}>
                    {hInfo.label}
                  </span>
                </span>
                <button
                  type="button"
                  class={`btn btn-sm${row.pinned ? ' btn-primary' : ''}`}
                  onClick={() => void handleTogglePin(row)}
                >
                  {row.pinned ? tr('Закреплён', 'Pinned') : tr('Закрепить', 'Pin')}
                </button>
              </div>
            );
          })}
        </div>
      )}

      {statusError && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '6px 8px' }}>
          {statusError}
        </div>
      )}

      {exportText && <pre class="ty-wizard__code-list">{exportText}</pre>}
    </div>
  );
}
