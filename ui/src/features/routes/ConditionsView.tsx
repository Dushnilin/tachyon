import { useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { appStore, useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { asBool, asString } from '../dashboard/helpers';
import '../../styles/routes.css';
import { ConditionModal } from './ConditionModal';
import { RuleTracerCard } from './RuleTracerCard';
import {
  RouteBusyBar,
  StudioCardActions,
  StudioDeckBody,
  StudioOrderControls,
  StudioSectionChips,
  deleteRouteEntity,
  execRouteSave,
  indexRefsByEntity,
  renderActionGlyph,
  renderServiceGlyph,
  useRouteActionBusy,
  useSavedOrder,
} from './studioHelpers';
import { StudioDeckHeader } from './StudioDeckHeader';
import {
  entityId,
  entityLabel,
  isEnabled,
  parseStringList,
  persistStudioViewMode,
  readStoreEntities,
  readStudioViewMode,
  refreshStoreSnapshot,
  type StudioViewMode,
} from './types';

function countDuplicates(values: string[]): number {
  const seen = new Set<string>();
  let dupes = 0;
  for (const raw of values) {
    const k = raw.trim().toLowerCase();
    if (!k) continue;
    if (seen.has(k)) dupes += 1;
    else seen.add(k);
  }
  return dupes;
}

export default function ConditionsView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const uiPrefs = useAppSelector((s) => s.uiPrefs);
  const [viewMode, setViewMode] = useState<StudioViewMode>(() =>
    readStudioViewMode(uiPrefs, 'conditions'),
  );
  const [search, setSearch] = useState('');
  const [selectedFilters, setSelectedFilters] = useState<string[]>([]);
  const [dragId, setDragId] = useState<string | null>(null);
  const [dragOverId, setDragOverId] = useState<string | null>(null);
  const dragIdRef = useRef<string | null>(null);

  const { isBusy } = useRouteActionBusy();
  const entities = useMemo(() => readStoreEntities(store), [store]);

  const usageByCondition = useMemo(
    () => indexRefsByEntity(entities.sections, (s) => parseStringList(s.condition_refs)),
    [entities.sections],
  );

  const { ordered: orderedConditions, moveBy: saveMoveBy, moveTo: saveMoveTo } = useSavedOrder(
    'tachyon_conditions_order_v1',
    entities.conditions,
    entityId,
  );
  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return orderedConditions.filter((c) => {
      const cid = entityId(c);
      if (selectedFilters.length > 0) {
        const match = selectedFilters.some((f) => {
          if (f === 'active') return (usageByCondition.get(cid)?.length ?? 0) > 0;
          if (f === 'services') return parseStringList(c.community_lists).length > 0;
          if (f === 'network') {
            return (
              parseStringList(c.domains).length > 0 ||
              parseStringList(c.user_domains).length > 0 ||
              parseStringList(c.user_subnets).length > 0 ||
              parseStringList(c.ip_cidrs).length > 0 ||
              parseStringList(c.ip_cidr).length > 0
            );
          }
          return true;
        });
        if (!match) return false;
      }
      if (!q) return true;
      return (
        entityLabel(c).toLowerCase().includes(q) ||
        entityId(c).toLowerCase().includes(q) ||
        parseStringList(c.community_lists).join(' ').toLowerCase().includes(q) ||
        parseStringList(c.domains).join(' ').toLowerCase().includes(q)
      );
    });
  }, [entities.conditions, search, selectedFilters]);

  const activeCount = entities.conditions.filter((c) => isEnabled(c)).length;

  const changeViewMode = (mode: StudioViewMode) => {
    setViewMode(mode);
    persistStudioViewMode('conditions', mode);
  };

  const openEditor = (cond: JsonRecord | null) => {
    const modalId = openModal({
      title: cond ? `${tr('Условие:', 'Condition:')} ${entityLabel(cond)}` : tr('Новое условие', 'New condition'),
      size: 'xl',
      content: (
        <ConditionModal
          initial={cond}
          allConditions={entities.conditions}
          onClose={() => closeModal(modalId)}
          onSaved={() => void refreshStoreSnapshot()}
        />
      ),
    });
  };

  const handleToggle = (cond: JsonRecord, next: boolean) =>
    execRouteSave(() => endpoints.conditions.save({ ...cond, enabled: next }), undefined, undefined, {
      busyKey: entityId(cond),
    });

  const openQuickCreate = () => {
    void import('./QuickCreateModal').then((mod) => {
      mod.openQuickCreateConditionModal((draft) => openEditor(draft));
    });
  };

  const handleDelete = (cond: JsonRecord) =>
    deleteRouteEntity(
      tr('Удалить условие?', 'Delete condition?'),
      entityLabel(cond),
      () => endpoints.conditions.delete(entityId(cond)),
      tr('Удалено', 'Deleted'),
      entityId(cond),
    );

  const handleMove = (id: string, dir: number, toIndex?: number) => {
    const prevStore = appStore.getState().store;
    const prevList = Array.isArray(prevStore?.conditions) ? [...(prevStore.conditions as JsonRecord[])] : [];
    const fromIdx = prevList.findIndex((c) => entityId(c) === id);
    if (fromIdx < 0) return;

    let targetIdx = toIndex;
    if (targetIdx === undefined && dir) {
      const peers = filtered.filter((c) => isEnabled(c) === isEnabled(prevList[fromIdx]));
      const peer = peers[peers.findIndex((c) => entityId(c) === id) + dir];
      if (peer) targetIdx = prevList.findIndex((c) => entityId(c) === entityId(peer));
    }
    const finalIdx = Math.max(0, Math.min(prevList.length - 1, targetIdx ?? fromIdx + dir));
    if (finalIdx === fromIdx) return;

    const nextList = [...prevList];
    nextList.splice(finalIdx, 0, nextList.splice(fromIdx, 1)[0]);
    if (prevStore) appStore.setState({ store: { ...prevStore, conditions: nextList } });
    const targetId = prevList[finalIdx] ? entityId(prevList[finalIdx]) : '';
    if (toIndex !== undefined && targetId) saveMoveTo(id, targetId);
    else if (dir) saveMoveBy(id, dir);
  };

  const renderConditionCard = (cond: JsonRecord, idx: number, listLen: number) => {
    const cid = entityId(cond);
    const enabled = isEnabled(cond);
    const ctype = asString(cond.condition_type, 'atomic').toLowerCase();
    const isInvert = asBool(cond.invert, false);
    const lists = parseStringList(cond.community_lists);
    const rawDomains = [
      ...(Array.isArray(cond.domains) ? cond.domains : []),
      ...(Array.isArray(cond.user_domains) ? cond.user_domains : []),
    ].map(String);
    const rawSubnets = [
      ...(Array.isArray(cond.user_subnets) ? cond.user_subnets : []),
      ...(Array.isArray(cond.ip_cidrs) ? cond.ip_cidrs : []),
      ...(Array.isArray(cond.ip_cidr) ? cond.ip_cidr : []),
    ].map(String);
    const domains = parseStringList(rawDomains);
    const subnets = parseStringList(rawSubnets);
    const geoip = parseStringList(cond.geoip_codes ?? cond.geoip);
    const ports = parseStringList(cond.ports ?? cond.port);
    const inbounds = parseStringList(cond.source_inbounds ?? cond.inbound_refs ?? cond.inbound);
    const dupes = countDuplicates(rawDomains) + countDuplicates(rawSubnets);
    const usedIn = usageByCondition.get(cid) ?? [];
    const globalIdx = entities.conditions.findIndex((item) => entityId(item) === cid);
    const visiblePeers = filtered.filter((c) => isEnabled(c) === enabled);
    const visIdx = visiblePeers.findIndex((c) => entityId(c) === cid);
    const useVisibleBounds = visiblePeers.length > 1 && visIdx >= 0;
    const orderIdx = useVisibleBounds ? visIdx : Math.max(0, idx);
    const orderTotal = useVisibleBounds ? visiblePeers.length : listLen;

    return (
      <article
        key={cid}
        draggable
        onDragStart={(e: DragEvent) => {
          if ((e.target as HTMLElement | null)?.closest('input, textarea, select, button')) {
            e.preventDefault();
            return;
          }
          dragIdRef.current = cid;
          if (e.dataTransfer) {
            e.dataTransfer.effectAllowed = 'move';
            e.dataTransfer.setData('text/plain', cid);
          }
          window.requestAnimationFrame(() => setDragId(cid));
        }}
        onDragOver={(e: DragEvent) => {
          e.preventDefault();
          if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';
          if (dragOverId !== cid) setDragOverId(cid);
        }}
        onDragLeave={(e: DragEvent) => {
          const rel = e.relatedTarget as Node | null;
          if (rel && (e.currentTarget as HTMLElement).contains(rel)) return;
          if (dragOverId === cid) setDragOverId(null);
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
          if (fromId && fromId !== cid && globalIdx >= 0) {
            handleMove(fromId, 0, globalIdx);
          }
        }}
        class={`tachyon-studio-card${enabled ? '' : ' is-disabled'}${isBusy(cid) ? ' ty-card-busy' : ''}${dragOverId === cid ? ' is-drag-over' : ''}`}
        data-condition-card={cid}
        data-busy={isBusy(cid) ? '1' : undefined}
      >
        <div class="tachyon-studio-card__head">
          <div class="tachyon-studio-card__identity">
            <StudioOrderControls id={cid} index={orderIdx} total={orderTotal} onMove={(dir) => handleMove(cid, dir)} />
            <span class="tachyon-studio-card__icon">
              {renderActionGlyph('dns', lists[0] || entityLabel(cond), 16)}
            </span>
            <div class="tachyon-studio-card__title-wrap">
              <div class="tachyon-studio-card__title-row">
                <span class="tachyon-studio-card__title">{entityLabel(cond)}</span>
                <span class="tachyon-studio-badge tachyon-studio-badge--proto">
                  {ctype === 'atomic' ? tr('АТОМАРНОЕ', 'ATOMIC') : tr('СОСТАВНОЕ', 'COMPOSITE')}
                </span>
                {isInvert && (
                  <span class="tachyon-studio-badge tachyon-studio-badge--block">
                    {tr('NOT (ИНВЕРСИЯ)', 'NOT (INVERTED)')}
                  </span>
                )}
                {dupes > 0 && (
                  <span class="tachyon-studio-badge tachyon-studio-badge--warning">
                    {tr(`Дубли: ${dupes}`, `Duplicates: ${dupes}`)}
                  </span>
                )}
              </div>
              <div class="tachyon-studio-card__sid">
                {usedIn.length > 0
                  ? `${tr('Секции:', 'Sections:')} ${usedIn.join(', ')}`
                  : tr('Не привязано к секциям', 'Not linked to any section')}
              </div>
            </div>
          </div>

          <div class="tachyon-studio-card__head-right">
            <Switch checked={enabled} onChange={(next) => void handleToggle(cond, next)} />
          </div>
        </div>

        <div class="tachyon-studio-card__pipeline">
          <div class="tachyon-studio-card__pipe-stage">
              <span class="tachyon-studio-card__pipe-label">{tr('Сводка правила', 'Rule summary')}</span>
            <div class="tachyon-studio-card__chips">
              {lists.map((l) => (
                <span key={l} class="tachyon-studio-chip tachyon-studio-chip--cond">
                  {renderServiceGlyph(l, 12)}
                  <span>{`${l}.trs`}</span>
                </span>
              ))}
              {inbounds.length > 0 && (
                <span class="tachyon-studio-chip tachyon-studio-chip--cond">
                  {`Inbound: ${inbounds.join(', ')}`}
                </span>
              )}
              {domains.slice(0, 4).map((d) => (
                <span key={d} class="tachyon-studio-chip tachyon-studio-chip--cond mono">{d}</span>
              ))}
              {domains.length > 4 && (
                <span class="tachyon-studio-chip tachyon-studio-chip--muted">
                  {`+${domains.length - 4} ${tr('доменов', 'domains')}`}
                </span>
              )}
              {subnets.slice(0, 3).map((s) => (
                <span key={s} class="tachyon-studio-chip tachyon-studio-chip--cond mono">{s}</span>
              ))}
              {subnets.length > 3 && (
                <span class="tachyon-studio-chip tachyon-studio-chip--muted">
                  {`+${subnets.length - 3} ${tr('подсетей', 'subnets')}`}
                </span>
              )}
              {geoip.length > 0 && (
                <span class="tachyon-studio-chip tachyon-studio-chip--cond">{`GeoIP: ${geoip.join(', ')}`}</span>
              )}
              {ports.length > 0 && (
                <span class="tachyon-studio-chip tachyon-studio-chip--cond">{`${tr('Порты:', 'Ports:')} ${ports.join(', ')}`}</span>
              )}
              {lists.length === 0 &&
                domains.length === 0 &&
                subnets.length === 0 &&
                geoip.length === 0 &&
                ports.length === 0 &&
                inbounds.length === 0 && (
                  <span class="tachyon-studio-chip tachyon-studio-chip--muted">
                    {asString(cond.expression) || tr('Настроенные критерии', 'Custom criteria')}
                  </span>
                )}
            </div>
          </div>

          <span class="tachyon-studio-card__pipe-arrow" aria-hidden="true">➔</span>

          <div class="tachyon-studio-card__pipe-stage">
            <span class="tachyon-studio-card__pipe-label">{tr('Используется в секциях', 'Used in sections')}</span>
            <div class="tachyon-studio-card__chips">
              <StudioSectionChips names={usedIn} emptyLabel={tr('Не привязано', 'Unassigned')} />
            </div>
          </div>
        </div>

        <div class="tachyon-studio-card__footer">
          <StudioCardActions editAttr={{ 'data-edit-condition': cid }} onEdit={() => openEditor(cond)} onDelete={() => void handleDelete(cond)} />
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
        kicker={tr('ПРАВИЛА ТРАФИКА', 'TRAFFIC RULES')}
        title={tr('Настройки условий и списков', 'Traffic Conditions & Lists')}
        panelTitle={tr('Условия и списки', 'Conditions & Lists')}
        subtitle={tr('Атомарные и составные правила .trs.', 'Atomic and composite .trs routing rules.')}
        activeCount={activeCount}
        totalCount={entities.conditions.length}
        viewMode={viewMode}
        onViewModeChange={changeViewMode}
        search={search}
        onSearchChange={setSearch}
        searchPlaceholder={tr('Поиск…', 'Search…')}
        selectedFilters={selectedFilters}
        onSelectedFiltersChange={setSelectedFilters}
        allFilterLabel={tr('Все условия', 'All Conditions')}
        filterOptions={[
          { value: 'active', label: tr('Привязанные к секциям', 'Attached to Sections') },
          { value: 'services', label: tr('Списки сервисов', 'Service Lists') },
          { value: 'network', label: tr('Домены и подсети', 'Domains & Subnets') },
        ]}
        addLabel={tr('Добавить условие', 'Add condition')}
        onAdd={() => openEditor(null)}
        extraActions={
          <button
            type="button"
            class="tachyon-studio-btn tachyon-studio-btn--ghost"
            data-quick-conditions-btn
            onClick={openQuickCreate}
          >
            {tr('Шаблоны', 'Templates')}
          </button>
        }
      >
        <StudioDeckBody
          items={filtered}
          isActive={(c) => isEnabled(c)}
          bodyClass={bodyClass}
          emptyText={tr('Нет условий.', 'No traffic conditions configured yet.')}
          renderItem={renderConditionCard}
        />
      </StudioDeckHeader>

      <RuleTracerCard />
    </section>
  );
}
