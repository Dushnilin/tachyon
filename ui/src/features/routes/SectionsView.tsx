import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord, RuntimeSectionStateResponse } from '../../api/types';
import { IconCopy, IconFileText, IconGamepad, IconGlobe, IconLink, IconSearch, IconWarning } from '../../components/Icons';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { appStore, useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { asNumber, asRecord, asString, prettyBytes } from '../dashboard/helpers';
import { FaviconImg, buildFaviconUrls } from '../../helpers/brandGlyphs';
import '../../styles/routes.css';
import { SectionModal } from './SectionModal';
import { SectionRebuildModal } from './SectionRebuildModal';
import {
  RouteBusyBar,
  StudioCardActions,
  StudioDeckBody,
  StudioOrderControls,
  StudioRouteActions,
  cloneRouteEntity,
  deleteRouteEntity,
  execRouteSave,
  extractSourceNodes,
  renderActionGlyph,
  renderServiceGlyph,
  useRouteActionBusy,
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
  sectionActionValue,
  type StudioViewMode,
} from './types';

function readRuntimeInfo(
  runtime: RuntimeSectionStateResponse | null,
  secId: string,
): { active: string; latencyMs: number; down: number; up: number; error: string } {
  const prio = asRecord(asRecord(runtime?.priority)[secId]);
  const cache = asRecord(asRecord(runtime?.section_cache)[secId]);
  const errs = asRecord(runtime?.errors);
  return {
    active: asString(prio.active || cache.active || cache.selected, ''),
    latencyMs: asNumber(prio.delay_ms || prio.latency_ms || cache.delay_ms, 0),
    down: asNumber(cache.down || cache.download, 0),
    up: asNumber(cache.up || cache.upload, 0),
    error: asString(errs[secId], ''),
  };
}

const SIMPLE_ACTIONS = new Set(['block', 'direct', 'bypass', 'dns', 'hosts', 'desync']);

function resolveSectionActionDisplay(action: string): {
  label: string;
  tone: 'proxy' | 'dpi' | 'block' | 'bypass' | 'dns';
} {
  if (action === 'block') return { label: tr('Блокировка (Block)', 'Block'), tone: 'block' };
  if (action === 'bypass' || action === 'direct') return { label: tr('Напрямую (Bypass)', 'Bypass'), tone: 'bypass' };
  if (action === 'dns' || action === 'hosts') return { label: 'DNS', tone: 'dns' };
  if (action === 'desync') return { label: tr('Десинхронизация (Desync)', 'Desync'), tone: 'dpi' };
  return { label: tr('Туннель / Прокси', 'Proxy'), tone: 'proxy' };
}

export default function SectionsView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const uiPrefs = useAppSelector((s) => s.uiPrefs);
  const [viewMode, setViewMode] = useState<StudioViewMode>(() =>
    readStudioViewMode(uiPrefs, 'sections'),
  );
  const [search, setSearch] = useState('');
  const [selectedFilters, setSelectedFilters] = useState<string[]>([]);
  const [runtime, setRuntime] = useState<RuntimeSectionStateResponse | null>(null);
  const [dragId, setDragId] = useState<string | null>(null);
  const [dragOverId, setDragOverId] = useState<string | null>(null);
  const [reordering, setReordering] = useState(false);
  const dragIdRef = useRef<string | null>(null);
  const [traceTarget, setTraceTarget] = useState('');
  const [traceBusy, setTraceBusy] = useState(false);
  const [traceResult, setTraceResult] = useState<string>('');

  const { isBusy } = useRouteActionBusy();
  const entities = useMemo(() => readStoreEntities(store), [store]);
  const proxyMode = asString(asRecord(store?.settings).proxy_mode, 'redirect').toLowerCase();

  useEffect(() => {
    let active = true;
    endpoints.runtime
      .sectionState()
      .then((res) => {
        if (active) setRuntime(res);
      })
      .catch(() => null);
    return () => {
      active = false;
    };
  }, [store]);

  const toMap = (list: JsonRecord[]) => new Map(list.map((x) => [entityId(x), x]));
  const condMap = useMemo(() => toMap(entities.conditions), [entities.conditions]);
  const srcMap = useMemo(() => toMap(entities.sources), [entities.sources]);
  const balMap = useMemo(() => toMap(entities.balancers), [entities.balancers]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return entities.sections.filter((sec) => {
      const act = sectionActionValue(sec);
      if (selectedFilters.length > 0) {
        const match = selectedFilters.some((f) => {
          if (f === 'proxy') return !SIMPLE_ACTIONS.has(act);
          if (f === 'dpi') return act === 'desync';
          if (f === 'system') return act === 'dns' || act === 'hosts' || act === 'direct' || act === 'bypass' || act === 'block';
          return act === f;
        });
        if (!match) return false;
      }
      if (!q) return true;
      return (
        entityLabel(sec).toLowerCase().includes(q) ||
        entityId(sec).toLowerCase().includes(q) ||
        act.includes(q) ||
        parseStringList(sec.community_lists).join(' ').toLowerCase().includes(q)
      );
    });
  }, [entities.sections, search, selectedFilters]);

  const activeCount = useMemo(
    () => entities.sections.filter((s) => isEnabled(s)).length,
    [entities.sections],
  );

  const changeViewMode = (mode: StudioViewMode) => {
    setViewMode(mode);
    persistStudioViewMode('sections', mode);
  };

  const openEditor = (sec: JsonRecord | null, initialTab?: 'settings' | 'conditions' | 'servers' | 'manual') => {
    const modalId = openModal({
      title: sec && entityId(sec) ? `${tr('Секция:', 'Section:')} ${entityLabel(sec)}` : tr('Новая секция', 'New section'),
      size: 'xl',
      content: (
        <SectionModal
          initial={sec}
          initialTab={initialTab}
          allSections={entities.sections}
          conditions={entities.conditions}
          sources={entities.sources}
          balancers={entities.balancers}
          groups={entities.groups}
          onClose={() => closeModal(modalId)}
          onSaved={() => void refreshStoreSnapshot()}
        />
      ),
    });
  };

  const openRebuild = (sec: JsonRecord) => {
    const sid = entityId(sec);
    const label = entityLabel(sec);
    const modalId = openModal({
      title: `${tr('Пересоздать секцию', 'Rebuild section')}: ${label}`,
      size: 'xl',
      content: (
        <SectionRebuildModal
          sectionId={sid}
          sectionLabel={label}
          onClose={() => closeModal(modalId)}
          onApplied={() => void refreshStoreSnapshot()}
        />
      ),
    });
  };

  const openIconPicker = (sec: JsonRecord) => {
    const sid = entityId(sec);
    const label = entityLabel(sec);
    void import('../dashboard/DashboardCustomizeModal').then((mod) => {
      mod.openSectionIconPickerModal(
        { id: sid, label },
        () => void refreshStoreSnapshot(),
      );
    });
  };

  const acExisting = entities.sections.find((s) => entityId(s) === 'sec_anticheat_bypass');
  const acEnabled = Boolean(acExisting && isEnabled(acExisting));
  const toggleAntiCheat = () => {
    const next: JsonRecord = acExisting
      ? { ...acExisting, enabled: !acEnabled }
      : {
          id: 'sec_anticheat_bypass',
          enabled: true,
          label: tr('Исключить игровые античиты', 'Bypass Gaming Anti-Cheat'),
          action: 'bypass',
          community_lists: ['gaming_mods_stats', 'faceit', 'epicgames', 'riot', 'cs2_dota2'],
        };
    void execRouteSave(
      () => endpoints.sections.save(next),
      acEnabled ? tr('Отключено', 'Disabled') : tr('Сохранено', 'Saved'),
      undefined,
      { busyKey: 'sec_anticheat_bypass', pendingMsg: tr('Сохранение…', 'Saving…') },
    );
  };

  const runRuleTrace = async () => {
    const target = traceTarget.trim();
    if (!target) return;
    setTraceBusy(true);
    setTraceResult('');
    try {
      const res = await endpoints.diagnostics.routeExplain({ target });
      const sec = asString(res.section ?? res.matched_section ?? res.section_label);
      const act = asString(res.action ?? res.outbound);
      const rule = asString(res.reason ?? res.matched_rule);
      setTraceResult([sec || act || 'OK', act && sec ? `[${act}]` : '', rule ? `— ${rule}` : ''].filter(Boolean).join(' '));
    } catch (err) {
      setTraceResult(err instanceof Error ? err.message : String(err));
    } finally {
      setTraceBusy(false);
    }
  };

  const openQuickCreate = () => {
    void import('./QuickCreateModal').then((mod) => {
      mod.openQuickCreateSectionModal((draft) => openEditor(draft));
    });
  };

  const handleToggle = (sec: JsonRecord, next: boolean) =>
    execRouteSave(() => endpoints.sections.save({ ...sec, enabled: next }), undefined, undefined, {
      busyKey: entityId(sec),
    });

  const handleClone = (sec: JsonRecord) =>
    cloneRouteEntity(sec, 'sec', endpoints.sections.save, tr('Клонировано', 'Cloned'));

  const handleMove = async (id: string, dir: number, toIndex?: number) => {
    if (reordering) return;
    const prevStore = appStore.getState().store;
    const prevList = Array.isArray(prevStore?.sections) ? [...(prevStore.sections as JsonRecord[])] : [];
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
    if (prevStore) appStore.setState({ store: { ...prevStore, sections: nextList } });
    setReordering(true);
    try {
      const ok = await execRouteSave(
        () =>
          endpoints.sections.reorder(
            toIndex !== undefined || finalIdx !== fromIdx + dir ? { id, to_index: finalIdx } : { id, dir },
          ),
        undefined,
        undefined,
        { busyKey: id },
      );
      if (!ok && prevStore) appStore.setState({ store: prevStore });
    } finally {
      setReordering(false);
    }
  };

  const handleDelete = (sec: JsonRecord) =>
    deleteRouteEntity(
      tr('Удалить секцию?', 'Delete section?'),
      entityLabel(sec),
      () => endpoints.sections.delete(entityId(sec)),
      tr('Удалено', 'Deleted'),
      entityId(sec),
    );

  const renderSectionCard = (sec: JsonRecord) => {
    const sid = entityId(sec);
    const enabled = isEnabled(sec);
    const action = sectionActionValue(sec);
    const actDisp = resolveSectionActionDisplay(action);
    const rt = readRuntimeInfo(runtime, sid);
    const condRefs = parseStringList(sec.condition_refs);
    const srcRefs = parseStringList(sec.outbound_source_refs);
    const balRefs = parseStringList(sec.balancer_refs);
    const globalIdx = entities.sections.findIndex((item) => entityId(item) === sid);
    const label = entityLabel(sec);

    const serviceTags: string[] = [];
    const protoSet = new Set<string>();
    const transSet = new Set<string>();
    for (const cid of condRefs) {
      const cObj = condMap.get(cid);
      if (!cObj) continue;
      for (const tag of parseStringList(cObj.community_lists)) {
        if (!serviceTags.includes(tag)) serviceTags.push(tag);
      }
    }
    if (serviceTags.length === 0) {
      for (const tag of parseStringList(sec.community_lists)) {
        if (!serviceTags.includes(tag)) serviceTags.push(tag);
      }
    }
    if (action === 'desync') protoSet.add('DESYNC');
    for (const srcId of srcRefs) {
      const sObj = srcMap.get(srcId);
      if (!sObj) continue;
      const st = normalizeSourceType(sObj.source_type);
      if (st === 'subscription') protoSet.add(tr('Подписка', 'Subscription'));
      else if (st === 'desync') protoSet.add('DESYNC');
      else protoSet.add(st.toUpperCase());
      for (const n of extractSourceNodes(sObj).slice(0, 6)) {
        if (n.protocol && n.protocol !== 'NODE') protoSet.add(n.protocol);
        if (n.transport) transSet.add(n.transport);
      }
    }
    const protos = Array.from(protoSet).slice(0, 3);
    const transports = Array.from(transSet).slice(0, 3);
    const hasSourcePolicies = Array.isArray(sec.source_policies) && sec.source_policies.length > 0;
    const isUdpDesyncSection =
      enabled &&
      actDisp.tone !== 'block' &&
      actDisp.tone !== 'bypass' &&
      actDisp.tone !== 'dns' &&
      action !== 'hosts' &&
      (srcRefs.some((srcId) => /^gt[1-4]$/i.test(asString(srcMap.get(srcId)?.desync_preset))) ||
        condRefs.some((cid) => asString(condMap.get(cid)?.l4_proto).toLowerCase() === 'udp') ||
        asString(sec.l4_proto).toLowerCase() === 'udp');
    const hasVpnSectionAbove =
      isUdpDesyncSection &&
      globalIdx > 0 &&
      entities.sections.slice(0, globalIdx).some((aboveSec) => {
        if (!isEnabled(aboveSec)) return false;
        const aboveAct = sectionActionValue(aboveSec);
        if (aboveAct !== 'connection' && aboveAct !== 'proxy' && aboveAct !== 'vpn') return false;
        const aboveRefs = parseStringList(aboveSec.outbound_source_refs);
        const aboveBalRefs = parseStringList(aboveSec.balancer_refs);
        if (aboveRefs.length === 0 && aboveBalRefs.length === 0) return false;
        const allDesync =
          aboveBalRefs.length === 0 &&
          aboveRefs.length > 0 &&
          aboveRefs.every((srcId) => normalizeSourceType(srcMap.get(srcId)?.source_type) === 'desync');
        return !allDesync;
      });
    const isUdpDesyncBelowProxy = isUdpDesyncSection && hasVpnSectionAbove;

    const iconDomain = asString(sec.icon_domain).trim();
    const explicitIcon = iconDomain || asString(sec.icon).trim();
    const sidLower = sid.toLowerCase();
    const resolveFallbackIcon = () => {
      const iconName = asString(sec.icon).trim();
      if (iconName) {
        const g = renderServiceGlyph(iconName, 18);
        if (g) return g;
      }
      if (actDisp.tone === 'block') return renderActionGlyph('block', '', 18);
      if (actDisp.tone === 'bypass') return renderActionGlyph('direct', '', 18);
      if (actDisp.tone === 'dns') return renderActionGlyph('dns', '', 18);
      const byTitle = renderServiceGlyph(`${sid} ${label}`, 18);
      if (byTitle) return byTitle;
      if (sidLower === 'main') return <IconGlobe size={18} />;
      if (serviceTags.length <= 2 && serviceTags[0]) {
        const byTag = renderServiceGlyph(serviceTags[0], 18);
        if (byTag) return byTag;
      }
      return renderActionGlyph(action, '', 18);
    };
    const resolveCardIcon = () => {
      if (iconDomain) {
        const g = renderServiceGlyph(iconDomain, 18);
        if (g) return g;
        if (buildFaviconUrls(iconDomain).length > 0) {
          return <FaviconImg domain={iconDomain} size={18} fallback={resolveFallbackIcon()} />;
        }
      }
      if (explicitIcon && !iconDomain) {
        const g = renderServiceGlyph(explicitIcon, 18);
        if (g) return g;
      }
      return resolveFallbackIcon();
    };

    const visiblePeers = filtered.filter((s) => isEnabled(s) === enabled);
    const visIdx = visiblePeers.findIndex((s) => entityId(s) === sid);
    const useVisibleBounds = enabled && visiblePeers.length > 1 && visIdx >= 0;
    const orderIdx = useVisibleBounds ? visIdx : Math.max(0, globalIdx);
    const orderTotal = useVisibleBounds ? visiblePeers.length : entities.sections.length;

    return (
      <article
        key={sid}
        draggable={!reordering}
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
            void handleMove(fromId, 0, globalIdx);
          }
        }}
        class={`tachyon-studio-card${enabled ? '' : ' is-disabled'}${isBusy(sid) ? ' ty-card-busy' : ''}${dragOverId === sid ? ' is-drag-over' : ''}`}
        data-section-card={sid}
        data-busy={isBusy(sid) ? '1' : undefined}
        data-pipeline-row={viewMode === 'pipeline' ? sid : undefined}
      >
        <div class="tachyon-studio-card__head">
          <div class="tachyon-studio-card__identity">
            <StudioOrderControls
              id={sid}
              index={orderIdx}
              total={orderTotal}
              onMove={reordering ? undefined : (dir) => void handleMove(sid, dir)}
            />
            <button
              type="button"
              class={`tachyon-studio-card__icon${actDisp.tone === 'block' ? ' tachyon-studio-card__icon--block' : ''}`}
              title={asString(sec.icon_domain) || tr('Изменить иконку секции', 'Change section icon')}
              aria-label={`${tr('Иконка', 'Icon')} ${label}`}
              style={{ padding: 0, cursor: 'pointer' }}
              onClick={(e) => {
                e.stopPropagation();
                openIconPicker(sec);
              }}
            >
              {resolveCardIcon()}
            </button>
            <div class="tachyon-studio-card__title-wrap">
              <div class="tachyon-studio-card__title-row">
                <span class="tachyon-studio-card__title">{label}</span>
                <span class={`tachyon-studio-badge tachyon-studio-badge--${actDisp.tone}`}>
                  {actDisp.label}
                </span>
                {hasSourcePolicies && proxyMode !== 'tproxy' && (
                  <span class="tachyon-studio-badge tachyon-studio-badge--warning">TProxy</span>
                )}
                {protos.map((p) => (
                  <span key={p} class="tachyon-studio-badge tachyon-studio-badge--proto">
                    {p}
                  </span>
                ))}
                {transports.map((t) => (
                  <span key={t} class="tachyon-studio-badge tachyon-studio-badge--transport">
                    {t}
                  </span>
                ))}
              </div>
              <div class="tachyon-studio-card__sid">
                ID: {sid} • {serviceTags.length > 0 ? serviceTags.slice(0, 5).join(', ') : actDisp.label}
              </div>
            </div>
          </div>

          <div class="tachyon-studio-card__head-right">
            <Switch checked={enabled} onChange={(next) => void handleToggle(sec, next)} />
          </div>
        </div>

        {isUdpDesyncBelowProxy && (
          <div class="tachyon-studio-card__order-warn">
            <IconWarning size={13} />
            <span>{tr('UDP Desync ниже прокси — поднимите выше.', 'UDP Desync is below a proxy section — move it higher.')}</span>
          </div>
        )}

        <div class="tachyon-studio-card__pipeline">
          <div class="tachyon-studio-card__pipe-stage">
            <span class="tachyon-studio-card__pipe-label">{tr('Условия', 'Conditions')}</span>
            <div class="tachyon-studio-card__chips">
              {condRefs.length > 0 ? (
                condRefs.map((cid) => {
                  const cObj = condMap.get(cid);
                  const cLabel = cObj ? entityLabel(cObj) : cid;
                  const cLists = cObj ? parseStringList(cObj.community_lists) : [];
                  return (
                    <button
                      key={cid}
                      type="button"
                      class="tachyon-studio-chip tachyon-studio-chip--cond"
                      onClick={() => appStore.setState({ activeNav: 'section:conditions' })}
                    >
                      {renderServiceGlyph(cLists[0] || cLabel, 12)}
                      <span>{cLabel}</span>
                    </button>
                  );
                })
              ) : serviceTags.length > 0 ? (
                serviceTags.slice(0, 5).map((tag) => (
                  <span key={tag} class="tachyon-studio-chip tachyon-studio-chip--cond">
                    {renderServiceGlyph(tag, 12)}
                    <span>{tag}</span>
                  </span>
                ))
              ) : (
                <span class="tachyon-studio-chip tachyon-studio-chip--muted">{tr('Встроенные правила секции', 'Built-in section rules')}</span>
              )}
            </div>
          </div>

          <span class="tachyon-studio-card__pipe-arrow" aria-hidden="true">➔</span>

          <div class="tachyon-studio-card__pipe-stage">
            <span class="tachyon-studio-card__pipe-label">{tr('Выход', 'Outbound')}</span>
            <div class="tachyon-studio-card__chips">
              {action === 'block' && (
                <span class="tachyon-studio-chip tachyon-studio-chip--muted">
                  {tr('Блокировка (Reject)', 'Reject')}
                </span>
              )}
              {(action === 'direct' || action === 'bypass') && (
                <span class="tachyon-studio-chip tachyon-studio-chip--muted">
                  {tr('Прямой выход (WAN)', 'Direct WAN')}
                </span>
              )}
              {(action === 'dns' || action === 'hosts') && (
                <span class="tachyon-studio-chip tachyon-studio-chip--cond">
                  {asString(sec.dns_server) || tr('Глобальный DNS', 'Global DNS')}
                </span>
              )}
              {action === 'desync' && (
                <span class="tachyon-studio-chip tachyon-studio-chip--source">
                  {`Desync · ${asString(sec.desync_preset, 'auto')}`}
                </span>
              )}
              {srcRefs.map((srcId) => {
                const sObj = srcMap.get(srcId);
                return (
                  <button
                    key={srcId}
                    type="button"
                    class="tachyon-studio-chip tachyon-studio-chip--source"
                    onClick={() => appStore.setState({ activeNav: 'section:outbounds' })}
                  >
                    {sObj ? entityLabel(sObj) : srcId}
                  </button>
                );
              })}
              {balRefs.map((balId) => {
                const bObj = balMap.get(balId);
                const bt = asString(bObj?.balancer_type, 'urltest').toUpperCase();
                return (
                  <button
                    key={balId}
                    type="button"
                    class="tachyon-studio-chip tachyon-studio-chip--balancer"
                    onClick={() => appStore.setState({ activeNav: 'section:balancers' })}
                  >
                    {`${bObj ? entityLabel(bObj) : balId} (${bt === 'PRIORITY' ? 'PRIORITY' : 'URLTEST'})`}
                  </button>
                );
              })}
              {!SIMPLE_ACTIONS.has(action) && srcRefs.length === 0 && balRefs.length === 0 && (
                <span class="tachyon-studio-chip tachyon-studio-chip--muted">{tr('Не назначено', 'Unassigned')}</span>
              )}
            </div>
          </div>
        </div>

        {(rt.active || rt.latencyMs > 0 || rt.down > 0 || rt.up > 0) && (
          <div class="ty-muted tabnum ty-f11 ty-fx ty-g8 ty-fw">
            {rt.active && (
              <span>
                {tr('Активен:', 'Active:')} <strong style={{ color: 'var(--text)' }}>{rt.active}</strong>
              </span>
            )}
            {rt.latencyMs > 0 && <span>{rt.latencyMs} ms</span>}
            {(rt.down > 0 || rt.up > 0) && <span>{`${prettyBytes(rt.down)} / ${prettyBytes(rt.up)}`}</span>}
          </div>
        )}

        {rt.error && (
          <div role="alert" class="tachyon-studio-card__order-warn is-danger">
            <IconWarning size={13} />
            <span>{rt.error}</span>
          </div>
        )}

        <div class="tachyon-studio-card__footer">
          <button
            type="button"
            class="tachyon-studio-action-btn"
            onClick={() => openEditor(sec, 'conditions')}
          >
            <IconFileText size={13} />
            <span>{tr('Правила', 'Rules')}</span>
          </button>
          <button
            type="button"
            class="tachyon-studio-action-btn"
            data-rebuild-section={sid}
            onClick={() => openRebuild(sec)}
          >
            <span>{tr('Пересоздать', 'Rebuild')}</span>
          </button>
          <button
            type="button"
            class="tachyon-studio-action-btn"
            onClick={() => void handleClone(sec)}
          >
            <IconCopy size={12} />
            <span>{tr('Клон', 'Clone')}</span>
          </button>
          <StudioCardActions
            editAttr={{ 'data-edit-section': sid }}
            onEdit={() => openEditor(sec)}
            onDelete={() => void handleDelete(sec)}
          />
        </div>
      </article>
    );
  };

  const bodyClass =
    viewMode === 'cards' ? 'tachyon-studio-body--cards' : 'tachyon-studio-body--pipeline';

  return (
    <section class="tachyon-studio-deck" data-view-mode={viewMode}>
      <RouteBusyBar />
      <StudioDeckHeader
        kicker={tr('МАРШРУТИЗАЦИЯ', 'ROUTING')}
        title={tr('Настройки секций маршрутизации', 'Routing Sections')}
        panelTitle={tr('Секции маршрутизации', 'Routing Sections')}
        subtitle={tr('Приоритет сверху вниз: сначала Block и Direct, затем Desync, ниже Прокси/VPN.', 'Top-to-bottom priority: Block & Direct first, then Desync, then Proxy/VPN.')}
        activeCount={activeCount}
        totalCount={entities.sections.length}
        viewMode={viewMode}
        onViewModeChange={changeViewMode}
        search={search}
        onSearchChange={setSearch}
        searchPlaceholder={tr('Поиск…', 'Search…')}
        selectedFilters={selectedFilters}
        onSelectedFiltersChange={setSelectedFilters}
        allFilterLabel={tr('Все секции', 'All Sections')}
        filterOptions={[
          { value: 'proxy', label: tr('Прокси / VPN', 'Proxy / VPN') },
          { value: 'dpi', label: tr('Десинхронизация пакетов', 'Packet Desync') },
          { value: 'system', label: tr('DNS / Direct / Блок', 'DNS / Direct / Block') },
        ]}
        addLabel={tr('Добавить секцию', 'Add section')}
        onAdd={openQuickCreate}
        extraActions={
          <>
            <StudioRouteActions wizardAttr="" ticketAttr="" />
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
            <button type="button" class="tachyon-studio-btn tachyon-studio-btn--ghost" data-anticheat-toggle onClick={toggleAntiCheat}>
              <IconGamepad size={14} />
              <span>{acEnabled ? tr('Античиты: Direct вкл.', 'Anti-Cheat: Direct On') : tr('Исключить игровые античиты', 'Bypass Gaming Anti-Cheat')}</span>
            </button>
          </>
        }
      >
        <StudioDeckBody
          items={filtered}
          isActive={(s) => isEnabled(s)}
          bodyClass={bodyClass}
          emptyText={tr('Нет секций.', 'No routing sections configured yet.')}
          renderItem={(sec) => renderSectionCard(sec)}
        />
      </StudioDeckHeader>

      <div class="tachyon-studio-panel" data-section-route-tracer>
        <div class="ty-row ty-g8 ty-fw">
          <strong class="ty-f125">{tr('Трассировка', 'Trace')}</strong>
          <input
            type="text"
            class="ty-input"
            style={{ flex: '1 1 200px' }}
            placeholder="youtube.com / 1.1.1.1"
            value={traceTarget}
            onInput={(e) => setTraceTarget((e.currentTarget as HTMLInputElement).value)}
          />
          <button type="button" class="btn btn-sm btn-primary" disabled={traceBusy || !traceTarget.trim()} onClick={() => void runRuleTrace()}>
            <IconSearch size={13} />
            <span>{traceBusy ? tr('Проверка…', 'Checking…') : tr('Проверить', 'Explain')}</span>
          </button>
          {traceResult && <span class="tachyon-studio-chip mono">{traceResult}</span>}
        </div>
      </div>
    </section>
  );
}
