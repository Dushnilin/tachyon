import { useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import { IconActivity, IconEdit, IconRefresh, IconTrash, IconWarning } from '../../components/Icons';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asRecord, asString } from '../dashboard/helpers';
import '../../styles/routes.css';
import { OutboundGroupsPanel } from './OutboundGroupsPanel';
import { OutboundModal } from './OutboundModal';
import { StudioDeckHeader } from './StudioDeckHeader';
import {
  entityId,
  entityLabel,
  formatUnixTime,
  isEnabled,
  normalizeSourceType,
  persistStudioViewMode,
  readStoreEntities,
  readStudioViewMode,
  refreshStoreSnapshot,
  sectionSourceSummary,
  sourceTypeLabel,
  type StudioViewMode,
} from './types';

export default function OutboundsView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const uiPrefs = useAppSelector((s) => s.uiPrefs);
  const [viewMode, setViewMode] = useState<StudioViewMode>(() =>
    readStudioViewMode(uiPrefs, 'outbounds'),
  );
  const [search, setSearch] = useState('');
  const [filterType, setFilterType] = useState('all');
  const [busyId, setBusyId] = useState<string | null>(null);
  const [benchmarkBySource, setBenchmarkBySource] = useState<Record<string, Array<{ label: string; latencyMs: number; ok: boolean; error?: string }>>>({});
  const [probeUrl, setProbeUrl] = useState('https://www.gstatic.com/generate_204');
  const [probeTarget, setProbeTarget] = useState('');
  const [probeLoading, setProbeLoading] = useState(false);
  const [probeResult, setProbeResult] = useState<string | null>(null);

  const entities = useMemo(() => readStoreEntities(store), [store]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return entities.sources.filter((src) => {
      const st = normalizeSourceType(src.source_type);
      if (filterType !== 'all' && st !== filterType) return false;
      if (!q) return true;
      return (
        entityLabel(src).toLowerCase().includes(q) ||
        entityId(src).toLowerCase().includes(q) ||
        st.includes(q)
      );
    });
  }, [entities.sources, search, filterType]);

  const activeCount = entities.sources.filter((s) => isEnabled(s)).length;

  const changeViewMode = (mode: StudioViewMode) => {
    setViewMode(mode);
    persistStudioViewMode('outbounds', mode);
  };

  const openEditor = (src: JsonRecord | null) => {
    const modalId = openModal({
      title: src
        ? `${tr('Редактировать источник:', 'Edit source:')} ${entityLabel(src)}`
        : tr('Новый источник узлов', 'New outbound source'),
      size: 'xl',
      content: (
        <OutboundModal
          initial={src}
          onClose={() => closeModal(modalId)}
          onSaved={() => void refreshStoreSnapshot()}
        />
      ),
    });
  };

  const openQuickCreate = () => {
    void import('./QuickCreateModal').then((mod) => {
      mod.openQuickCreateOutboundModal((sourceType) => {
        openEditor({ source_type: sourceType });
      });
    });
  };

  const handleAmneziaQuickSync = async (src: JsonRecord) => {
    const sid = entityId(src);
    const key = asString(src.amnezia_premium_key).trim();
    const countries = Array.isArray(src.amnezia_premium_countries)
      ? src.amnezia_premium_countries.map((c) => asString(c).trim()).filter(Boolean).slice(0, 3)
      : [];
    if (!key || countries.length === 0) {
      openEditor(src);
      return;
    }
    setBusyId(sid);
    try {
      const resp = await endpoints.sources.amneziaSync({
        id: sid,
        key,
        protocol: asString(src.amnezia_premium_protocol, 'auto'),
        countries,
      });
      if (resp.ok === false) {
        showToast(asString(resp.error, tr('Ошибка синхронизации Amnezia', 'Amnezia sync failed')), 'error');
        return;
      }
      showToast(tr('Конфиги Amnezia Premium обновлены', 'Amnezia Premium synced'), 'success');
      await refreshStoreSnapshot();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    } finally {
      setBusyId(null);
    }
  };

  const handleToggle = async (src: JsonRecord, next: boolean) => {
    try {
      const resp = await endpoints.sources.save({ ...src, enabled: next });
      if (resp.ok === false) {
        showToast(asString(resp.error, tr('Ошибка сохранения', 'Save failed')), 'error');
        return;
      }
      await refreshStoreSnapshot();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    }
  };

  const handleRefresh = async (id: string) => {
    setBusyId(id);
    try {
      const resp = await endpoints.sources.refresh({ id });
      if (resp.ok === false) {
        showToast(asString(resp.error, tr('Ошибка обновления', 'Refresh failed')), 'error');
        return;
      }
      showToast(tr('Подписка обновлена', 'Source refreshed'), 'success');
      await refreshStoreSnapshot();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    } finally {
      setBusyId(null);
    }
  };

  const handleBenchmark = async (id: string) => {
    setBusyId(id);
    try {
      const resp = await endpoints.sources.benchmark({ id, probe_url: probeUrl.trim() || undefined });
      if (resp.ok === false) {
        showToast(asString(resp.error, tr('Ошибка бенчмарка', 'Benchmark failed')), 'error');
        return;
      }
      const dataRec = asRecord(resp.data);
      const rawItems = [dataRec.entries, resp.entries, resp.results, resp.nodes, resp.top].find(Array.isArray) ?? [];
      const rows: Array<{ label: string; latencyMs: number; ok: boolean; error?: string }> = rawItems
        .filter((item): item is JsonRecord => Boolean(item) && typeof item === 'object')
        .slice(0, 5)
        .map((item, idx) => {
          const ms = asNumber(item.delay_ms ?? item.latency_ms ?? item.avg_ms ?? item.delay ?? item.rtt_ms, 0);
          return {
            label: asString(item.tag || item.name || item.server, `#${idx + 1}`),
            latencyMs: ms,
            ok: asBool(item.ok ?? item.success, ms > 0),
            error: asString(item.error) || undefined,
          };
        });
      if (rows.length === 0) {
        const bestMs = asNumber(resp.best_latency_ms ?? resp.latency_ms, 0);
        if (bestMs > 0) {
          rows.push({ label: tr('Лучший узел', 'Best node'), latencyMs: bestMs, ok: true });
        }
      }
      setBenchmarkBySource((prev) => ({ ...prev, [id]: rows }));
      showToast(
        rows.length > 0 && rows[0].latencyMs > 0
          ? `${tr('Бенчмарк завершён:', 'Benchmark finished:')} ${rows[0].latencyMs} ms`
          : tr('Бенчмарк завершён', 'Benchmark finished'),
        'success',
      );
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    } finally {
      setBusyId(null);
    }
  };

  const handleDelete = async (src: JsonRecord) => {
    const ok = await confirmDialog({
      title: tr('Удалить источник?', 'Delete source?'),
      message: tr(
        `Источник «${entityLabel(src)}» будет удалён.`,
        `Source "${entityLabel(src)}" will be removed.`,
      ),
      danger: true,
      confirmLabel: tr('Удалить', 'Delete'),
    });
    if (!ok) return;
    try {
      const resp = await endpoints.sources.delete(entityId(src));
      if (resp.ok === false) {
        showToast(asString(resp.error, tr('Ошибка удаления', 'Delete failed')), 'error');
        return;
      }
      showToast(tr('Источник удалён', 'Source deleted'), 'success');
      await refreshStoreSnapshot();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    }
  };

  const handleProbeUrl = async () => {
    const url = probeUrl.trim();
    if (!url) return;
    setProbeLoading(true);
    setProbeResult(null);
    try {
      const resp = await endpoints.sources.probeUrl({
        url,
        target: probeTarget.trim() || undefined,
      });
      const ok = asBool(resp.ok ?? resp.success, false);
      const latency = asNumber(resp.latency_ms ?? resp.delay, 0);
      const status = asNumber(resp.status_code ?? resp.http_status, 0);
      setProbeResult(
        ok
          ? `${tr('Доступен', 'OK')}${latency > 0 ? ` · ${latency} ms` : ''}${status > 0 ? ` · HTTP ${status}` : ''}`
          : asString(resp.error, tr('Недоступен', 'Unreachable')),
      );
    } catch (err) {
      setProbeResult(err instanceof Error ? err.message : String(err));
    } finally {
      setProbeLoading(false);
    }
  };

  return (
    <section class="tachyon-studio-deck" data-view-mode={viewMode}>
      <StudioDeckHeader
        kicker={tr('ИСХОДЯЩИЕ УЗЛЫ', 'OUTBOUND SOURCES')}
        title={tr('Узлы и подписки', 'Nodes & subscriptions')}
        subtitle={tr(
          'Подписки, Amnezia Premium, WARP, FPTN, WireGuard и прямые протоколы маршрутизации.',
          'Subscriptions, Amnezia Premium, WARP, FPTN, WireGuard, and direct routing protocols.',
        )}
        activeCount={activeCount}
        totalCount={entities.sources.length}
        viewMode={viewMode}
        onViewModeChange={changeViewMode}
        search={search}
        onSearchChange={setSearch}
        searchPlaceholder={tr('Поиск по названию или типу…', 'Search by name or type…')}
        filterValue={filterType}
        onFilterChange={setFilterType}
        filterOptions={[
          { value: 'all', label: tr('Все типы', 'All types') },
          { value: 'subscription', label: tr('Подписки', 'Subscriptions') },
          { value: 'proxy_links', label: tr('Ссылки прокси', 'Proxy links') },
          { value: 'amnezia_premium', label: 'Amnezia Premium' },
          { value: 'awg', label: 'AmneziaWG' },
          { value: 'warp', label: 'WARP' },
          { value: 'fptn', label: 'FPTN' },
          { value: 'vless', label: 'VLESS' },
        ]}
        addLabel={tr('Добавить источник', 'Add source')}
        onAdd={openQuickCreate}
      />

      <div class="tachyon-studio-panel" style={{ gap: '8px' }}>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px', alignItems: 'center' }}>
          <input
            type="text"
            class="ty-input"
            data-probe-url
            style={{ flex: '2 1 240px' }}
            value={probeUrl}
            placeholder="https://www.gstatic.com/generate_204"
            onInput={(e) => setProbeUrl((e.currentTarget as HTMLInputElement).value)}
          />
          <input
            type="text"
            class="ty-input"
            style={{ flex: '1 1 140px' }}
            value={probeTarget}
            placeholder={tr('Тег узла (или все)', 'Node tag (or all)')}
            onInput={(e) => setProbeTarget((e.currentTarget as HTMLInputElement).value)}
          />
          <button
            type="button"
            class="btn btn-sm"
            data-probe-submit
            disabled={probeLoading}
            onClick={() => void handleProbeUrl()}
          >
            <IconActivity size={13} />
            <span>{probeLoading ? tr('Проверка…', 'Probing…') : tr('Проверить URL', 'Probe URL')}</span>
          </button>
          {probeResult && (
            <span class="tachyon-studio-chip" style={{ fontVariantNumeric: 'tabular-nums' }}>
              {probeResult}
            </span>
          )}
        </div>
      </div>

      {filtered.length === 0 ? (
        <div class="tachyon-studio-panel">
          <div class="ty-muted" style={{ fontSize: '13px' }}>
            {tr('Источники не найдены.', 'No sources found.')}
          </div>
        </div>
      ) : (
        <div
          class={viewMode === 'cards' ? 'tachyon-studio-grid' : 'ty-stack'}
          style={viewMode === 'pipeline' ? { gap: '8px' } : undefined}
        >
          {filtered.map((src) => {
            const sid = entityId(src);
            const enabled = isEnabled(src);
            const st = normalizeSourceType(src.source_type);
            const cachedCount = Array.isArray(src.cached_nodes) ? src.cached_nodes.length : 0;
            const lastErr = asString(src.sub_last_error);
            const lastUpdated = asNumber(src.last_updated_unix, 0);

            return (
              <article
                key={sid}
                class={`tachyon-studio-card${enabled ? '' : ' is-disabled'}`}
                data-source-card={sid}
              >
                <div class="tachyon-studio-card__head">
                  <div class="tachyon-studio-card__identity">
                    <div style={{ minWidth: 0 }}>
                      <div style={{ fontWeight: 600, fontSize: '13.5px' }}>{entityLabel(src)}</div>
                      <div class="ty-muted" style={{ fontSize: '11px' }}>
                        {sourceTypeLabel(st)}
                      </div>
                    </div>
                  </div>
                  <div style={{ display: 'flex', alignItems: 'center', gap: '6px' }}>
                    <span class="tachyon-studio-badge tachyon-studio-badge--proto">
                      {cachedCount} {tr('узл.', 'nodes')}
                    </span>
                    <Switch checked={enabled} onChange={(next) => void handleToggle(src, next)} />
                  </div>
                </div>

                <div class="tachyon-studio-card__pipeline">
                  <span class="tachyon-studio-chip" style={{ fontFamily: 'var(--mono)', overflow: 'hidden', textOverflow: 'ellipsis' }}>
                    {sectionSourceSummary(src)}
                  </span>
                </div>

                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '6px', fontSize: '11.5px' }}>
                  <span class="ty-muted">
                    {lastUpdated > 0 ? formatUnixTime(lastUpdated) : tr('Не обновлялось', 'Not updated')}
                  </span>

                  <div style={{ display: 'flex', gap: '4px', flexWrap: 'wrap' }}>
                    {st === 'subscription' && (
                      <button
                        type="button"
                        class="btn btn-sm"
                        disabled={busyId === sid}
                        onClick={() => void handleRefresh(sid)}
                      >
                        <IconRefresh size={13} />
                        <span>{tr('Обновить', 'Refresh')}</span>
                      </button>
                    )}
                    {st === 'amnezia_premium' && (
                      <button
                        type="button"
                        class="btn btn-sm"
                        data-amnezia-sync={sid}
                        disabled={busyId === sid}
                        onClick={() => void handleAmneziaQuickSync(src)}
                      >
                        <IconRefresh size={13} />
                        <span>{tr('Синк', 'Sync')}</span>
                      </button>
                    )}
                    <button
                      type="button"
                      class="btn btn-sm"
                      data-benchmark-source={sid}
                      disabled={busyId === sid}
                      onClick={() => void handleBenchmark(sid)}
                    >
                      <IconActivity size={13} />
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm"
                      data-edit-source={sid}
                      onClick={() => openEditor(src)}
                    >
                      <IconEdit size={13} />
                      <span>{tr('Изменить', 'Edit')}</span>
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm btn-danger"
                      aria-label={tr('Удалить источник', 'Delete source')}
                      onClick={() => void handleDelete(src)}
                    >
                      <IconTrash size={13} />
                    </button>
                  </div>
                </div>

                {benchmarkBySource[sid] && benchmarkBySource[sid].length > 0 && (
                  <div
                    data-benchmark-results={sid}
                    class="ty-stack"
                    style={{
                      gap: '4px',
                      padding: '8px 10px',
                      borderRadius: 'var(--r-btn)',
                      border: '1px solid var(--border)',
                      background: 'var(--bg)',
                      fontSize: '11.5px',
                      fontVariantNumeric: 'tabular-nums',
                    }}
                  >
                    <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
                      <strong>{tr('Результаты бенчмарка', 'Benchmark results')}</strong>
                      <button
                        type="button"
                        class="btn btn-sm"
                        style={{ padding: '0 6px', fontSize: '11px' }}
                        onClick={() =>
                          setBenchmarkBySource((prev) => {
                            const next = { ...prev };
                            delete next[sid];
                            return next;
                          })
                        }
                      >
                        ×
                      </button>
                    </div>
                    {benchmarkBySource[sid].map((row, idx) => (
                      <div key={`${row.label}-${idx}`} style={{ display: 'flex', justifyContent: 'space-between', gap: '8px' }}>
                        <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                          {row.label}
                        </span>
                        <span style={{ color: row.ok ? 'var(--text)' : 'var(--danger)', fontFamily: 'var(--mono)' }}>
                          {row.latencyMs > 0 ? `${row.latencyMs} ms` : row.error ?? 'err'}
                        </span>
                      </div>
                    ))}
                  </div>
                )}

                {lastErr && (
                  <div
                    role="alert"
                    style={{
                      display: 'flex',
                      alignItems: 'center',
                      gap: '6px',
                      padding: '6px 8px',
                      borderRadius: 'var(--r-btn)',
                      background: 'var(--danger-soft)',
                      color: 'var(--danger)',
                      fontSize: '11.5px',
                    }}
                  >
                    <IconWarning size={13} />
                    <span>{lastErr}</span>
                  </div>
                )}
              </article>
            );
          })}
        </div>
      )}

      <OutboundGroupsPanel
        groups={entities.groups}
        sources={entities.sources}
        onChanged={() => void refreshStoreSnapshot()}
      />
    </section>
  );
}
