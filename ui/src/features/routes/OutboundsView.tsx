import { useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import {
  IconActivity,
  IconLink,
  IconRefresh,
  IconWarning,
} from '../../components/Icons';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { appStore, useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asRecord, asString } from '../dashboard/helpers';
import '../../styles/routes.css';
import { OutboundGroupsPanel } from './OutboundGroupsPanel';
import { OutboundModal } from './OutboundModal';
import {
  RouteBusyBar,
  StudioCardActions,
  StudioDeckBody,
  StudioNodeTable,
  StudioOrderControls,
  StudioRouteActions,
  StudioSectionChips,
  cloneRouteEntity,
  decodeSubHeaderValue,
  deleteRouteEntity,
  execRouteSave,
  extractSourceNodes,
  formatLocalDateTimeWithTz,
  formatSubTrafficSummary,
  formatSubscriptionExpiryState,
  indexRefsByEntity,
  renderActionGlyph,
  shortenUrl,
  useRouteActionBusy,
  useSavedOrder,
} from './studioHelpers';
import { StudioDeckHeader } from './StudioDeckHeader';
import {
  entityId,
  entityLabel,
  isEnabled,
  normalizeSourceType,
  parseStringList,
  persistStudioViewMode,
  readStoreEntities,
  readStudioViewMode,
  refreshStoreSnapshot,
  sourceTypeLabel,
  type StudioViewMode,
} from './types';

interface ProbeRow {
  node: string;
  country: string;
  source: string;
  status: string;
  latencyMs: number;
  ok: boolean;
}

export default function OutboundsView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const uiPrefs = useAppSelector((s) => s.uiPrefs);
  const [viewMode, setViewMode] = useState<StudioViewMode>(() =>
    readStudioViewMode(uiPrefs, 'outbounds'),
  );
  const [search, setSearch] = useState('');
  const [selectedFilters, setSelectedFilters] = useState<string[]>([]);
  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({});
  const [announceFullIds, setAnnounceFullIds] = useState<Record<string, boolean>>({});
  const [sortBySource, setSortBySource] = useState<Record<string, { col: 'idx' | 'tag' | 'proto'; asc: boolean }>>({});
  const [copiedKey, setCopiedKey] = useState('');
  const [busyId, setBusyId] = useState<string | null>(null);
  const [dragId, setDragId] = useState<string | null>(null);
  const [dragOverId, setDragOverId] = useState<string | null>(null);
  const dragIdRef = useRef<string | null>(null);
  const [benchmarkBySource, setBenchmarkBySource] = useState<
    Record<string, Array<{ label: string; latencyMs: number; ok: boolean; error?: string }>>
  >({});
  const [probeUrl, setProbeUrl] = useState('https://www.gstatic.com/generate_204');
  const [probeTarget, setProbeTarget] = useState('all');
  const [probeLoading, setProbeLoading] = useState(false);
  const [probeSummary, setProbeSummary] = useState<string | null>(null);
  const [probeRows, setProbeRows] = useState<ProbeRow[]>([]);

  const { isBusy } = useRouteActionBusy();
  const entities = useMemo(() => readStoreEntities(store), [store]);

  const sectionsBySource = useMemo(
    () => indexRefsByEntity(entities.sections, (s) => parseStringList(s.outbound_source_refs)),
    [entities.sections],
  );
  const groupsBySource = useMemo(
    () =>
      indexRefsByEntity(entities.groups, (g) => [
        ...parseStringList(g.source_refs),
        ...parseStringList(g.primary_refs),
        ...parseStringList(g.backup_refs),
      ]),
    [entities.groups],
  );

  const { ordered: orderedSources, moveBy: saveMoveBy, moveTo: saveMoveTo } = useSavedOrder(
    'tachyon_outbounds_order_v1',
    entities.sources,
    entityId,
  );
  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return orderedSources.filter((src) => {
      const st = normalizeSourceType(src.source_type);
      if (selectedFilters.length > 0) {
        const match = selectedFilters.some((f) => {
          if (f === 'subscription') return st === 'subscription';
          if (f === 'links') return st === 'proxy_links';
          if (f === 'dpi') return st === 'desync';
          if (f === 'tunnel') return st !== 'subscription' && st !== 'proxy_links' && st !== 'desync';
          return st === f;
        });
        if (!match) return false;
      }
      if (!q) return true;
      return (
        entityLabel(src).toLowerCase().includes(q) ||
        entityId(src).toLowerCase().includes(q) ||
        st.includes(q)
      );
    });
  }, [entities.sources, search, selectedFilters]);

  const activeCount = entities.sources.filter((s) => isEnabled(s)).length;

  const changeViewMode = (mode: StudioViewMode) => {
    setViewMode(mode);
    persistStudioViewMode('outbounds', mode);
  };

  const openEditor = (src: JsonRecord | null) => {
    const modalId = openModal({
      title: src ? `${tr('Источник:', 'Source:')} ${entityLabel(src)}` : tr('Новый источник', 'New source'),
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
      mod.openQuickCreateOutboundModal((draft) => openEditor(draft));
    });
  };

  const handleAmneziaQuickSync = async (src: JsonRecord) => {
    const sid = entityId(src);
    const key = asString(src.amnezia_premium_key).trim();
    const countries = parseStringList(src.amnezia_premium_countries).slice(0, 3);
    if (!key || !countries.length) return openEditor(src);
    setBusyId(sid);
    try {
      await execRouteSave(
        () => endpoints.sources.amneziaSync({ id: sid, key, protocol: asString(src.amnezia_premium_protocol, 'auto'), countries }),
        tr('Синхронизировано', 'Synced'),
        undefined,
        { busyKey: sid, pendingMsg: tr('Сохранение…', 'Saving…') },
      );
    } finally {
      setBusyId(null);
    }
  };

  const handleToggle = (src: JsonRecord, next: boolean) =>
    execRouteSave(() => endpoints.sources.save({ ...src, enabled: next }), undefined, undefined, {
      busyKey: entityId(src),
    });

  const handleClone = (src: JsonRecord) =>
    cloneRouteEntity(src, 'src', endpoints.sources.save, tr('Клонировано', 'Cloned'));

  const handleRefresh = async (id: string) => {
    setBusyId(id || '__all__');
    try {
      await execRouteSave(() => endpoints.sources.refresh({ id }), tr('Обновлено', 'Updated'), undefined, {
        busyKey: id || '__all__',
        pendingMsg: tr('Обновление…', 'Updating…'),
      });
    } finally {
      setBusyId(null);
    }
  };

  const handleMove = (id: string, dir: number, toIndex?: number) => {
    const prevStore = appStore.getState().store;
    const storeKey = Array.isArray(prevStore?.outbound_sources)
      ? 'outbound_sources'
      : Array.isArray(prevStore?.sources)
        ? 'sources'
        : 'outbound_sources';
    const prevList = Array.isArray((prevStore as JsonRecord | null)?.[storeKey])
      ? [...((prevStore as JsonRecord)[storeKey] as JsonRecord[])]
      : [];
    const fromIdx = prevList.findIndex((s) => entityId(s) === id);
    if (fromIdx < 0) return;

    let targetIdx = toIndex;
    if (targetIdx === undefined && dir) {
      const peers = filtered.filter((s) => isEnabled(s) === isEnabled(prevList[fromIdx]));
      const peer = peers[peers.findIndex((s) => entityId(s) === id) + dir];
      if (peer) targetIdx = prevList.findIndex((s) => entityId(s) === entityId(peer));
    }
    const finalIdx = Math.max(0, Math.min(prevList.length - 1, targetIdx ?? fromIdx + dir));
    if (finalIdx === fromIdx) return;

    const nextList = [...prevList];
    nextList.splice(finalIdx, 0, nextList.splice(fromIdx, 1)[0]);
    if (prevStore) appStore.setState({ store: { ...prevStore, [storeKey]: nextList } });
    const targetId = prevList[finalIdx] ? entityId(prevList[finalIdx]) : '';
    if (toIndex !== undefined && targetId) saveMoveTo(id, targetId);
    else if (dir) saveMoveBy(id, dir);
  };

  const pickRows = (resp: JsonRecord): JsonRecord[] =>
    (([asRecord(resp.data).entries, resp.entries, resp.results, resp.nodes, resp.top].find(Array.isArray) ?? []) as unknown[])
      .filter((x): x is JsonRecord => Boolean(x) && typeof x === 'object');
  const rowMs = (x: JsonRecord) => asNumber(x.latency_ms ?? x.delay_ms ?? x.avg_ms ?? x.delay ?? x.rtt_ms, 0);
  const rowOk = (x: JsonRecord, fb: boolean) => asBool(x.reachable ?? x.ok ?? x.success, fb);

  const handleBenchmark = async (id: string) => {
    setBusyId(id);
    try {
      const resp = await endpoints.sources.benchmark({ id, probe_url: probeUrl.trim() || undefined });
      if (resp.ok === false) return showToast(asString(resp.error, tr('Ошибка', 'Error')), 'error');
      const rows = pickRows(resp).slice(0, 5).map((x, i) => {
        const ms = rowMs(x);
        return { label: asString(x.tag || x.name || x.server, `#${i + 1}`), latencyMs: ms, ok: rowOk(x, ms > 0), error: asString(x.error) || undefined };
      });
      const best = asNumber(resp.best_latency_ms ?? resp.latency_ms, 0);
      if (!rows.length && best > 0) rows.push({ label: tr('Лучший', 'Best'), latencyMs: best, ok: true, error: undefined });
      setBenchmarkBySource((prev) => ({ ...prev, [id]: rows }));
      showToast(rows[0]?.latencyMs ? `${tr('Бенчмарк:', 'Benchmark:')} ${rows[0].latencyMs} ms` : tr('Готово', 'Done'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    } finally {
      setBusyId(null);
    }
  };

  const handleDelete = (src: JsonRecord) =>
    deleteRouteEntity(
      tr('Удалить источник?', 'Delete source?'),
      entityLabel(src),
      () => endpoints.sources.delete(entityId(src)),
      tr('Удалено', 'Deleted'),
      entityId(src),
    );

  const handleProbeUrl = async () => {
    const url = probeUrl.trim();
    if (!url) return;
    setProbeLoading(true);
    setProbeSummary(null);
    setProbeRows([]);
    try {
      const resp = await endpoints.sources.probeUrl({
        url,
        group: probeTarget.trim() || 'all',
      });
      const ok = rowOk(resp, false);
      const ms0 = asNumber(resp.latency_ms ?? resp.delay, 0);
      const st0 = asNumber(resp.status_code ?? resp.http_status, 0);
      const parsedRows = pickRows(resp).map((x, i) => {
        const ms = rowMs(x);
        const code = asNumber(x.status_code ?? x.http_status, 0);
        const rOk = rowOk(x, ms > 0 || code > 0);
        return {
          node: asString(x.tag || x.name || x.node || x.target, `#${i + 1}`),
          country: asString(x.country || x.country_code || x.exit_country, '—'),
          source: asString(x.prefix || x.source || x.source_name, '—'),
          status: code > 0 ? `HTTP ${code}` : rOk ? tr('ОК', 'OK') : asString(x.error, tr('Нет ответа', 'No reply')),
          latencyMs: ms,
          ok: rOk,
        };
      });
      setProbeRows(parsedRows);
      const reachableCount = resp.reachable_count;
      const totalCount = resp.total_count;
      if (reachableCount !== undefined && totalCount !== undefined) {
        setProbeSummary(`${asNumber(reachableCount, 0)} / ${asNumber(totalCount, 0)}`);
      } else {
        setProbeSummary(
          ok
            ? `${tr('Доступен', 'Reachable')}${ms0 > 0 ? ` · ${ms0} ms` : ''}${st0 > 0 ? ` · HTTP ${st0}` : ''}`
            : asString(resp.error, tr('Недоступен', 'Unreachable')),
        );
      }
    } catch (err) {
      setProbeSummary(err instanceof Error ? err.message : String(err));
    } finally {
      setProbeLoading(false);
    }
  };

  const handleCopyLink = async (key: string, value: string) => {
    try {
      await navigator.clipboard?.writeText(value);
    } catch {
      // clipboard API unavailable
    }
    setCopiedKey(key);
    window.setTimeout(() => setCopiedKey((prev) => (prev === key ? '' : prev)), 1500);
  };

  const renderSourceCard = (src: JsonRecord, idx: number, listLen: number) => {
    const sid = entityId(src);
    const enabled = isEnabled(src);
    const st = normalizeSourceType(src.source_type);
    const nodes = extractSourceNodes(src);
    const lastErr = asString(src.sub_last_error);
    const lastUpdated = asNumber(src.last_updated_unix, 0);
    const updatedText = formatLocalDateTimeWithTz(lastUpdated);
    const urls = parseStringList(src.subscription_urls);
    const primaryUrl = urls[0] || asString(src.url);
    const prefix = asString(src.node_prefix).trim();
    const usedInSections = sectionsBySource.get(sid) ?? [];
    const usedInGroups = groupsBySource.get(sid) ?? [];
    const expanded = Boolean(expandedIds[sid]);

    const protoSet = new Set<string>();
    const transSet = new Set<string>();
    for (const n of nodes) {
      if (n.protocol && n.protocol !== 'NODE') protoSet.add(n.protocol);
      if (n.transport) transSet.add(n.transport);
    }
    const protos = Array.from(protoSet).slice(0, 4);
    const transports = Array.from(transSet).slice(0, 3);

    const typeBadge =
      st === 'subscription' ? `${tr('ПОДПИСКА', 'SUBSCRIPTION')} • ${nodes.length}`
        : st === 'proxy_links' ? `${tr('ССЫЛКИ', 'LINKS')}: ${nodes.length}`
          : st === 'desync' ? `DESYNC (${asString(src.desync_preset, 'auto')})`
            : st === 'fptn' || st === 'masque' ? st.toUpperCase()
              : sourceTypeLabel(st).toUpperCase();

    const subLine =
      st === 'subscription'
        ? [primaryUrl && shortenUrl(primaryUrl, 34, 12), updatedText && `${tr('Обновлено', 'Updated')}: ${updatedText}`].filter(Boolean).join(' • ') || tr('Нет URL', 'No URL')
        : st === 'proxy_links'
          ? `${tr('Узлов', 'Nodes')}: ${nodes.length}${protos.length ? ` (${protos.join(', ')})` : ''}`
          : st === 'amnezia_premium'
            ? `${asString(src.amnezia_premium_protocol, 'auto').toUpperCase()} • ${parseStringList(src.amnezia_premium_countries).join(', ') || tr('авто', 'auto')}`
            : (() => {
                const h = asString(src.server) || asString(src.wg_endpoint) || asString(src.interface_name);
                const p = asNumber(src.server_port, 0);
                return h ? (p > 0 ? `${h}:${p}` : h) : sourceTypeLabel(st);
              })();

    const decodedTitle = decodeSubHeaderValue(
      asString(src.sub_profile_title || asRecord(src.sub_meta).title || src.profile_title),
    );
    const decodedAnnounce = decodeSubHeaderValue(
      asString(src.sub_announce || asRecord(src.sub_meta).announce || src.announce),
    );
    const trafficText = formatSubTrafficSummary(src);
    const expiry = formatSubscriptionExpiryState({
      expire: (src.sub_expire ?? asRecord(src.sub_userinfo).expire) as number | string | null,
      updatedAt: lastUpdated,
      updateError: lastErr,
    });
    const announceLong = decodedAnnounce.length > 110 || decodedAnnounce.includes('\n');
    const showFullAnnounce = Boolean(announceFullIds[sid]);

    const sortState = sortBySource[sid] ?? { col: 'idx', asc: true };
    const sortedNodes = [...nodes]
      .map((n, i) => ({ ...n, origIdx: i + 1 }))
      .sort((a, b) => (sortState.asc ? 1 : -1) * (sortState.col === 'idx' ? a.origIdx - b.origIdx : (sortState.col === 'tag' ? a.tag : a.protocol).localeCompare(sortState.col === 'tag' ? b.tag : b.protocol)));
    const toggleSort = (col: 'idx' | 'tag' | 'proto') => {
      setSortBySource((prev) => {
        const cur = prev[sid] ?? { col: 'idx', asc: true };
        return { ...prev, [sid]: { col, asc: cur.col === col ? !cur.asc : true } };
      });
    };

    const toggleExpanded = () => setExpandedIds((p) => ({ ...p, [sid]: !p[sid] }));
    const globalIdx = entities.sources.findIndex((item) => entityId(item) === sid);
    const visiblePeers = filtered.filter((s) => isEnabled(s) === enabled);
    const visIdx = visiblePeers.findIndex((s) => entityId(s) === sid);
    const useVisibleBounds = visiblePeers.length > 1 && visIdx >= 0;
    const orderIdx = useVisibleBounds ? visIdx : Math.max(0, idx);
    const orderTotal = useVisibleBounds ? visiblePeers.length : listLen;

    return (
      <article
        key={sid}
        draggable
        onDragStart={(e: DragEvent) => {
          if ((e.target as HTMLElement | null)?.closest('input, textarea, select, button')) {
            e.preventDefault();
            return;
          }
          dragIdRef.current = sid;
          if (e.dataTransfer) {
            e.dataTransfer.effectAllowed = 'move';
            e.dataTransfer.setData('text/plain', sid);
          }
          window.requestAnimationFrame(() => setDragId(sid));
        }}
        onDragOver={(e: DragEvent) => {
          e.preventDefault();
          if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';
          if (dragOverId !== sid) setDragOverId(sid);
        }}
        onDragLeave={(e: DragEvent) => {
          const rel = e.relatedTarget as Node | null;
          if (rel && (e.currentTarget as HTMLElement).contains(rel)) return;
          if (dragOverId === sid) setDragOverId(null);
        }}
        onDragEnd={() => {
          dragIdRef.current = null;
          setDragId(null);
          setDragOverId(null);
        }}
        onDrop={(e: DragEvent) => {
          e.preventDefault();
          const fromId =
            dragIdRef.current || e.dataTransfer?.getData('text/plain') || dragId;
          dragIdRef.current = null;
          setDragOverId(null);
          setDragId(null);
          if (fromId && fromId !== sid && globalIdx >= 0) {
            handleMove(fromId, 0, globalIdx);
          }
        }}
        class={`tachyon-studio-card tachyon-studio-card--source tachyon-studio-card--source-compact${enabled ? '' : ' is-disabled'}${isBusy(sid) ? ' ty-card-busy' : ''}${expanded ? ' is-expanded' : ''}${dragOverId === sid ? ' is-drag-over' : ''}`}
        data-source-card={sid}
        data-busy={isBusy(sid) ? '1' : undefined}
      >
        <div class="tachyon-studio-card__head">
          <div class="tachyon-studio-card__identity ty-ptr" onClick={toggleExpanded}>
            <StudioOrderControls id={sid} index={orderIdx} total={orderTotal} onMove={(dir) => handleMove(sid, dir)} />
            <span class="tachyon-studio-card__icon">{renderActionGlyph(st === 'desync' ? 'desync' : 'proxy', st, 16)}</span>
            <div class="tachyon-studio-card__title-wrap">
              <div class="tachyon-studio-card__title-row">
                <span class="tachyon-studio-card__title">{entityLabel(src)}</span>
                <span class="tachyon-studio-badge tachyon-studio-badge--proxy">{typeBadge}</span>
                {protos.map((p) => <span key={p} class="tachyon-studio-badge tachyon-studio-badge--proto">{p}</span>)}
                {transports.map((t) => <span key={t} class="tachyon-studio-badge tachyon-studio-badge--transport">{t}</span>)}
                {prefix && <span class="tachyon-studio-badge tachyon-studio-badge--dpi">{prefix}</span>}
              </div>
              <div class="tachyon-studio-card__sid">{subLine}</div>
              {usedInGroups.length > 0 && (
                <div class="ty-row ty-g4 ty-fw ty-f11">
                  <span class="ty-muted">{tr('В группах:', 'Groups:')}</span>
                  {usedInGroups.map((g) => <span key={g} class="tachyon-studio-chip tachyon-studio-chip--balancer">{g}</span>)}
                </div>
              )}
            </div>
          </div>

          <div class="tachyon-studio-source-compact__right">
            <div class="tachyon-studio-source-compact__sections">
              <StudioSectionChips names={usedInSections} emptyLabel={tr('В пуле', 'Pool')} />
            </div>

            <div class="tachyon-studio-source-compact__actions">
              {st === 'subscription' && (
                <button
                  type="button"
                  class="tachyon-studio-action-btn"
                  disabled={busyId === sid}
                  onClick={() => void handleRefresh(sid)}
                >
                  <IconRefresh size={12} />
                  <span>{tr('Обновить', 'Refresh')}</span>
                </button>
              )}
              {st === 'amnezia_premium' && (
                <button
                  type="button"
                  class="tachyon-studio-action-btn"
                  data-amnezia-sync={sid}
                  disabled={busyId === sid}
                  onClick={() => void handleAmneziaQuickSync(src)}
                >
                  <IconRefresh size={12} />
                  <span>{tr('Синк', 'Sync')}</span>
                </button>
              )}
              {(st === 'subscription' || st === 'proxy_links') && (
                <button type="button" class="tachyon-studio-action-btn" data-benchmark-source={sid} disabled={busyId === sid} onClick={() => void handleBenchmark(sid)}><IconActivity size={12} /></button>
              )}
              <StudioCardActions
                editAttr={{ 'data-edit-source': sid }}
                onClone={() => void handleClone(src)}
                onEdit={() => openEditor(src)}
                onDelete={() => void handleDelete(src)}
                afterDelete={<Switch checked={enabled} onChange={(next) => void handleToggle(src, next)} />}
                expanded={expanded}
                onToggleExpand={toggleExpanded}
              />
            </div>
          </div>
        </div>

        {benchmarkBySource[sid] && benchmarkBySource[sid].length > 0 && (
          <div data-benchmark-results={sid} class="ty-stack tachyon-studio-bench-box">
            <div class="ty-row" style={{ justifyContent: 'space-between' }}>
              <strong>{tr('Результаты бенчмарка', 'Benchmark results')}</strong>
              <button
                type="button"
                class="tachyon-studio-action-btn"
                style={{ padding: '0 6px' }}
                onClick={() => setBenchmarkBySource((prev) => { const n = { ...prev }; delete n[sid]; return n; })}
              >×</button>
            </div>
            {benchmarkBySource[sid].map((row, rIdx) => (
              <div key={rIdx} class="ty-row" style={{ justifyContent: 'space-between' }}>
                <span class="tachyon-studio-card__title" style={{ fontWeight: 400, fontSize: '11.5px' }}>{row.label}</span>
                <span class="mono" style={{ color: row.ok ? 'var(--text)' : 'var(--danger)' }}>
                  {row.latencyMs > 0 ? `${row.latencyMs} ms` : (row.error ?? 'err')}
                </span>
              </div>
            ))}
          </div>
        )}

        {lastErr && (
          <div role="alert" class="tachyon-studio-card__order-warn is-danger">
            <IconWarning size={13} />
            <span>{lastErr}</span>
          </div>
        )}

        {expanded && (
          <div class="tachyon-studio-source-inspector">
            {primaryUrl && (
              <div class="tachyon-studio-source-inspector__row">
                <span class="tachyon-studio-source-inspector__label">URL:</span>
                <code class="tachyon-studio-source-inspector__code">{primaryUrl}</code>
              </div>
            )}
            {(st === 'subscription' || decodedTitle || trafficText || expiry.updatedAtText) && (
              <div class="tachyon-studio-source-inspector__row">
                <span class="tachyon-studio-source-inspector__label">{tr('Подписка:', 'Subscription:')}</span>
                {decodedTitle && <span>{tr('Провайдер:', 'Provider:')} <strong>{decodedTitle}</strong></span>}
                {trafficText && <span class="tabnum">{tr('Трафик:', 'Traffic:')} <strong>{trafficText}</strong></span>}
                <span style={{ color: expiry.isWarning ? 'var(--warn)' : undefined }}>{expiry.text}</span>
                {expiry.updatedAtText && <span class="ty-muted">{tr('Обновлено:', 'Updated:')} {expiry.updatedAtText}</span>}
              </div>
            )}
            {decodedAnnounce && (
              <div class="tachyon-studio-source-inspector__row">
                <span class="tachyon-studio-source-inspector__label">{tr('Объявление:', 'Announcement:')}</span>
                <span style={{ whiteSpace: 'pre-wrap' }}>
                  {announceLong && !showFullAnnounce ? `${decodedAnnounce.slice(0, 110)}…` : decodedAnnounce}
                </span>
                {announceLong && (
                  <button type="button" class="tachyon-studio-action-btn" onClick={() => setAnnounceFullIds((p) => ({ ...p, [sid]: !p[sid] }))}>
                    {showFullAnnounce ? tr('Свернуть', 'Show less') : tr('Ещё', 'Show more')}
                  </button>
                )}
              </div>
            )}
            {sortedNodes.length > 0 && (
              <StudioNodeTable
                nodes={sortedNodes}
                sort={sortState}
                onSort={toggleSort}
                copiedKey={copiedKey.startsWith(`${sid}:`) ? copiedKey.slice(sid.length + 1) : ''}
                onCopy={(k, link) => void handleCopyLink(`${sid}:${k}`, link)}
              />
            )}
          </div>
        )}
      </article>
    );
  };

  return (
    <section class="tachyon-studio-deck" data-view-mode={viewMode}>
      <RouteBusyBar />
      <StudioDeckHeader
        kicker={tr('ИСХОДЯЩИЕ УЗЛЫ', 'OUTBOUND SOURCES')}
        title={tr('Узлы и подписки', 'Nodes & Subscriptions')}
        panelTitle={tr('Узлы и подписки', 'Nodes & Subscriptions')}
        subtitle={tr('Подписки, Amnezia, WARP, FPTN.', 'Manage subscriptions, Amnezia, WARP, and FPTN sources.')}
        activeCount={activeCount}
        totalCount={entities.sources.length}
        viewMode={viewMode}
        onViewModeChange={changeViewMode}
        search={search}
        onSearchChange={setSearch}
        searchPlaceholder={tr('Поиск…', 'Search…')}
        selectedFilters={selectedFilters}
        onSelectedFiltersChange={setSelectedFilters}
        allFilterLabel={tr('Все источники', 'All Sources')}
        filterOptions={[
          { value: 'subscription', label: tr('Подписки', 'Subscriptions') },
          { value: 'links', label: tr('Прокси-ссылки', 'Proxy Links') },
          { value: 'tunnel', label: tr('Туннели и протоколы', 'Tunnels & Protocols') },
          { value: 'dpi', label: tr('Десинхронизация пакетов', 'Packet Desync') },
        ]}
        addLabel={tr('Добавить источник', 'Add source')}
        onAdd={openQuickCreate}
        extraActions={
          <>
            <button
              type="button"
              class="tachyon-studio-btn tachyon-studio-btn--ghost"
              disabled={busyId === '__all__'}
              onClick={() => void handleRefresh('')}
            >
              <IconRefresh size={14} />
              <span>{tr('Обновить все подписки', 'Refresh all subscriptions')}</span>
            </button>
            <StudioRouteActions />
            {/* @tachyon-full-only:start */}
            <button
              type="button"
              class="tachyon-studio-btn tachyon-studio-btn--ghost"
              data-connect-telegram-btn
              onClick={() => appStore.setState({ activeNav: 'telegram' })}
            >
              <IconLink size={14} />
              <span>{tr('Подключить через Telegram', 'Connect via Telegram')}</span>
            </button>
            {/* @tachyon-full-only:end */}
          </>
        }
      >
        <StudioDeckBody
          items={filtered}
          isActive={(s) => isEnabled(s)}
          bodyClass={viewMode === 'cards' ? 'tachyon-studio-body--cards' : 'tachyon-studio-body--pipeline'}
          emptyText={tr('Нет источников.', 'No outbound sources configured yet.')}
          renderItem={renderSourceCard}
        />
      </StudioDeckHeader>

      <OutboundGroupsPanel
        groups={entities.groups}
        sources={entities.sources}
        sections={entities.sections}
        balancers={entities.balancers}
        onChanged={() => void refreshStoreSnapshot()}
      />

      <div class="tachyon-studio-panel" data-url-prober>
        <div class="tachyon-studio-panel__header">
          <span class="tachyon-studio-kicker">{tr('ПРОВЕРКА ДОСТУПНОСТИ', 'LIVE CONNECTIVITY PROBER')}</span>
          <h4 class="tachyon-studio-panel__title">{tr('Проверка доступности URL', 'URL Reachability Prober')}</h4>
          <p class="tachyon-studio-toolbar__subtitle">{tr('Проверка отклика через выбранные узлы', 'Check URL reachability across active outbounds')}</p>
        </div>
        <div class="ty-fxc ty-fw ty-g8">
          <input
            type="text"
            class="ty-input"
            data-probe-url
            style={{ flex: '2 1 240px' }}
            value={probeUrl}
            placeholder="https://www.gstatic.com/generate_204"
            onInput={(e) => setProbeUrl((e.currentTarget as HTMLInputElement).value)}
          />
          <select
            class="ty-select"
            style={{ flex: '1 1 200px', width: 'auto' }}
            value={probeTarget}
            onChange={(e) => setProbeTarget((e.currentTarget as HTMLSelectElement).value)}
          >
            <option value="all">{tr('Все активные узлы', 'All active nodes')}</option>
            {([
              [entities.sources, 'src:', tr('Источник:', 'Source:')],
              [entities.balancers, 'bal:', tr('Балансировщик:', 'Balancer:')],
              [entities.groups, '', tr('Группа:', 'Group:')],
            ] as const).map(([list, valPrefix, pfx]) =>
              list.map((it) => {
                const val = `${valPrefix}${entityId(it)}`;
                return (
                  <option key={val} value={val}>{`${pfx} ${entityLabel(it)}`}</option>
                );
              }),
            )}
          </select>
          <button
            type="button"
            class="tachyon-studio-btn tachyon-studio-btn--primary"
            data-probe-submit
            disabled={probeLoading}
            onClick={() => void handleProbeUrl()}
          >
            <IconActivity size={13} />
            <span>{probeLoading ? tr('Проверка…', 'Checking…') : tr('Проверить', 'Check')}</span>
          </button>
          {probeSummary && (
            <span class="tachyon-studio-chip tabnum">{probeSummary}</span>
          )}
        </div>
        {probeRows.length > 0 && (
          <div class="tachyon-studio-server-table-wrap">
            <table class="tachyon-studio-server-table">
              <thead>
                <tr>
                  <th>{tr('Узел', 'Node')}</th>
                  <th>{tr('Страна', 'Country')}</th>
                  <th>{tr('Префикс / Источник', 'Prefix / Source')}</th>
                  <th>{tr('HTTP / Статус', 'Status')}</th>
                  <th>{tr('Задержка', 'Latency')}</th>
                </tr>
              </thead>
              <tbody>
                {probeRows.map((row, idx) => (
                  <tr key={`${row.node}-${idx}`}>
                    <td>{row.node}</td>
                    <td>{row.country}</td>
                    <td>{row.source}</td>
                    <td style={{ color: row.ok ? 'var(--success)' : 'var(--danger)' }}>{row.status}</td>
                    <td class="tabnum mono">{row.latencyMs > 0 ? `${row.latencyMs} ms` : '—'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>
    </section>
  );
}
