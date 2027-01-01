import { useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
/* @tachyon-full-only:start */
import { IconClock } from '../../components/Icons';
/* @tachyon-full-only:end */
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { appStore, useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { asBool, asNumber, asRecord, asString } from '../dashboard/helpers';
import '../../styles/routes.css';
import { BalancerModal } from './BalancerModal';
import {
  RouteBusyBar,
  StudioCardActions,
  StudioDeckBody,
  StudioOrderControls,
  StudioSectionChips,
  deleteRouteEntity,
  execRouteSave,
  formatBalancerModeBadge,
  indexRefsByEntity,
  renderActionGlyph,
  useRouteActionBusy,
  useSavedOrder,
} from './studioHelpers';
import { StudioDeckHeader } from './StudioDeckHeader';
/* @tachyon-full-only:start */
import { SwitchHistoryModal } from './SwitchHistoryModal';
/* @tachyon-full-only:end */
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

export default function BalancersView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const uiPrefs = useAppSelector((s) => s.uiPrefs);
  const [viewMode, setViewMode] = useState<StudioViewMode>(() =>
    readStudioViewMode(uiPrefs, 'balancers'),
  );
  const [search, setSearch] = useState('');
  const [selectedFilters, setSelectedFilters] = useState<string[]>([]);
  const [dragId, setDragId] = useState<string | null>(null);
  const [dragOverId, setDragOverId] = useState<string | null>(null);
  const dragIdRef = useRef<string | null>(null);

  const { isBusy } = useRouteActionBusy();
  const entities = useMemo(() => readStoreEntities(store), [store]);

  const usageByBalancer = useMemo(
    () => indexRefsByEntity(entities.sections, (s) => parseStringList(s.balancer_refs)),
    [entities.sections],
  );

  const { ordered: orderedBalancers, moveBy: saveMoveBy, moveTo: saveMoveTo } = useSavedOrder(
    'tachyon_balancers_order_v1',
    entities.balancers,
    entityId,
  );
  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const poolModes = new Set([
      'sticky', 'least_load', 'weighted', 'hedged', 'throughput', 'quota', 'round_robin', 'random',
    ]);
    return orderedBalancers.filter((bal) => {
      const bt = asString(bal.balancer_type, 'urltest').toLowerCase();
      const mode = asString(bal.mode).toLowerCase();
      const isPool = bt === 'pool' || (bt === 'urltest' && poolModes.has(mode)) || parseStringList(bal.balancer_pool).length > 0;
      if (selectedFilters.length > 0) {
        const match = selectedFilters.some((f) =>
          f === 'pool' ? isPool : f === 'urltest' ? bt === 'urltest' && !isPool : bt === f,
        );
        if (!match) return false;
      }
      if (!q) return true;
      return (
        entityLabel(bal).toLowerCase().includes(q) ||
        entityId(bal).toLowerCase().includes(q) ||
        mode.includes(q)
      );
    });
  }, [entities.balancers, search, selectedFilters]);

  const activeCount = entities.balancers.filter((b) => isEnabled(b)).length;

  const changeViewMode = (mode: StudioViewMode) => {
    setViewMode(mode);
    persistStudioViewMode('balancers', mode);
  };

  const openEditor = (bal: JsonRecord | null) => {
    const modalId = openModal({
      title: bal ? `${tr('Балансировщик:', 'Balancer:')} ${entityLabel(bal)}` : tr('Новый балансировщик', 'New balancer'),
      size: 'xl',
      content: (
        <BalancerModal
          initial={bal}
          allSections={entities.sections}
          onClose={() => closeModal(modalId)}
          onSaved={() => void refreshStoreSnapshot()}
        />
      ),
    });
  };

  /* @tachyon-full-only:start */
  const openHistory = () => {
    openModal({
      title: tr('История переключений', 'Switch history'),
      size: 'lg',
      content: <SwitchHistoryModal />,
    });
  };
  /* @tachyon-full-only:end */

  const openQuickCreate = () => {
    void import('./QuickCreateModal').then((mod) => {
      mod.openQuickCreateBalancerModal((draft) => openEditor(draft));
    });
  };

  const handleToggle = (bal: JsonRecord, next: boolean) =>
    execRouteSave(() => endpoints.balancers.save({ ...bal, enabled: next }), undefined, undefined, {
      busyKey: entityId(bal),
    });

  const handleDelete = (bal: JsonRecord) =>
    deleteRouteEntity(
      tr('Удалить балансировщик?', 'Delete balancer?'),
      entityLabel(bal),
      () => endpoints.balancers.delete(entityId(bal)),
      tr('Удалено', 'Deleted'),
      entityId(bal),
    );

  const handleMove = (id: string, dir: number, toIndex?: number) => {
    const prevStore = appStore.getState().store;
    const prevList = Array.isArray(prevStore?.balancers) ? [...(prevStore.balancers as JsonRecord[])] : [];
    const fromIdx = prevList.findIndex((b) => entityId(b) === id);
    if (fromIdx < 0) return;

    let targetIdx = toIndex;
    if (targetIdx === undefined && dir) {
      const peers = filtered.filter((b) => isEnabled(b) === isEnabled(prevList[fromIdx]));
      const peer = peers[peers.findIndex((b) => entityId(b) === id) + dir];
      if (peer) targetIdx = prevList.findIndex((b) => entityId(b) === entityId(peer));
    }
    const finalIdx = Math.max(0, Math.min(prevList.length - 1, targetIdx ?? fromIdx + dir));
    if (finalIdx === fromIdx) return;

    const nextList = [...prevList];
    nextList.splice(finalIdx, 0, nextList.splice(fromIdx, 1)[0]);
    if (prevStore) appStore.setState({ store: { ...prevStore, balancers: nextList } });
    const targetId = prevList[finalIdx] ? entityId(prevList[finalIdx]) : '';
    if (toIndex !== undefined && targetId) saveMoveTo(id, targetId);
    else if (dir) saveMoveBy(id, dir);
  };

  const renderBalancerCard = (bal: JsonRecord, idx: number, listLen: number) => {
    const bid = entityId(bal);
    const enabled = isEnabled(bal);
    const btype = asString(bal.balancer_type, 'urltest').toLowerCase();
    const bmode = asString(bal.mode, btype === 'priority' ? 'priority' : 'least_test');
    const isPriority = btype === 'priority';
    const interval = asNumber(bal.check_interval, 180);
    const jitter = asNumber(bal.check_interval_jitter, 0);
    const tolerance = asNumber(bal.tolerance, 50);
    const pool = parseStringList(bal.balancer_pool);
    const topN = asNumber(bal.pool_top_n ?? bal.top_n, 0);
    const quotaMib = asNumber(bal.quota_mib ?? bal.traffic_limit_mib, 0);
    const stickyHash = asString(bal.sticky_hash).trim();
    const interrupt = asBool(bal.interrupt_exist_connections, false);
    const rawPriorityLevels = Array.isArray(bal.priority_levels)
      ? bal.priority_levels
          .map((x) => (typeof x === 'string' ? x.trim() : asString(asRecord(x).name).trim()))
          .filter(Boolean)
      : [];
    const levels =
      rawPriorityLevels.length > 0
        ? rawPriorityLevels
        : parseStringList(bal.outbound_group_levels);
    const incCountries = parseStringList(bal.include_country_flags);
    const filterServers = parseStringList(bal.include_prefixes ?? bal.filter_keywords);
    const testingUrl = asString(bal.testing_url || parseStringList(bal.testing_urls)[0], 'https://www.gstatic.com/generate_204');
    const usedIn = usageByBalancer.get(bid) ?? [];
    const globalIdx = entities.balancers.findIndex((item) => entityId(item) === bid);
    const visiblePeers = filtered.filter((b) => isEnabled(b) === enabled);
    const visIdx = visiblePeers.findIndex((b) => entityId(b) === bid);
    const useVisibleBounds = visiblePeers.length > 1 && visIdx >= 0;
    const orderIdx = useVisibleBounds ? visIdx : Math.max(0, idx);
    const orderTotal = useVisibleBounds ? visiblePeers.length : listLen;

    return (
      <article
        key={bid}
        draggable
        onDragStart={(e: DragEvent) => {
          if ((e.target as HTMLElement | null)?.closest('input, textarea, select, button')) {
            e.preventDefault();
            return;
          }
          dragIdRef.current = bid;
          if (e.dataTransfer) {
            e.dataTransfer.effectAllowed = 'move';
            e.dataTransfer.setData('text/plain', bid);
          }
          window.requestAnimationFrame(() => setDragId(bid));
        }}
        onDragOver={(e: DragEvent) => {
          e.preventDefault();
          if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';
          if (dragOverId !== bid) setDragOverId(bid);
        }}
        onDragLeave={(e: DragEvent) => {
          const rel = e.relatedTarget as Node | null;
          if (rel && (e.currentTarget as HTMLElement).contains(rel)) return;
          if (dragOverId === bid) setDragOverId(null);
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
          if (fromId && fromId !== bid && globalIdx >= 0) {
            handleMove(fromId, 0, globalIdx);
          }
        }}
        class={`tachyon-studio-card${enabled ? '' : ' is-disabled'}${isBusy(bid) ? ' ty-card-busy' : ''}${dragOverId === bid ? ' is-drag-over' : ''}`}
        data-balancer-card={bid}
        data-busy={isBusy(bid) ? '1' : undefined}
      >
        <div class="tachyon-studio-card__head">
          <div class="tachyon-studio-card__identity">
            <StudioOrderControls id={bid} index={orderIdx} total={orderTotal} onMove={(dir) => handleMove(bid, dir)} />
            <span class="tachyon-studio-card__icon">
              {renderActionGlyph(isPriority ? 'priority' : 'urltest', '', 16)}
            </span>
            <div class="tachyon-studio-card__title-wrap">
              <div class="tachyon-studio-card__title-row">
                <span class="tachyon-studio-card__title">{entityLabel(bal)}</span>
                <span class="tachyon-studio-badge tachyon-studio-badge--proxy">
                  {formatBalancerModeBadge(btype, bmode)}
                </span>
              </div>
              <div class="tachyon-studio-card__sid">
                {`${usedIn.length > 0 ? `${tr('Секции:', 'Sections:')} ${usedIn.join(', ')}` : tr('Не привязан к секциям', 'Not linked to any section')} • ${isPriority ? tr('Каскад уровней', 'Priority cascade') : testingUrl}`}
              </div>
            </div>
          </div>

          <div class="tachyon-studio-card__head-right">
            <Switch checked={enabled} onChange={(next) => void handleToggle(bal, next)} />
          </div>
        </div>

        <div class="tachyon-studio-card__pipeline" style={{ fontVariantNumeric: 'tabular-nums' }}>
          <div class="tachyon-studio-card__pipe-stage">
            <span class="tachyon-studio-card__pipe-label">{tr('Политика и фильтры', 'Policy & filters')}</span>
            <div class="tachyon-studio-card__chips">
              <span class="tachyon-studio-chip tachyon-studio-chip--cond">
                {`${tr('Интервал:', 'Interval:')} ${interval}s${jitter > 0 ? ` ±${jitter}s` : ''}`}
              </span>
              {!isPriority && (
                <span class="tachyon-studio-chip tachyon-studio-chip--cond">
                  {`${tr('Допуск:', 'Tolerance:')} ±${tolerance} ms`}
                </span>
              )}
              {pool.length > 0 && (
                <span class="tachyon-studio-chip tachyon-studio-chip--cond">{`${tr('Пул:', 'Pool:')} ${pool.length}`}</span>
              )}
              {topN > 0 && (
                <span class="tachyon-studio-chip tachyon-studio-chip--cond">{`${tr('Топ:', 'Top:')} ${topN}`}</span>
              )}
              {(bmode === 'sticky' || stickyHash) && (
                <span class="tachyon-studio-chip tachyon-studio-chip--source">
                  {stickyHash ? `HRW: ${stickyHash}` : 'HRW'}
                </span>
              )}
              {quotaMib > 0 && (
                <span class="tachyon-studio-chip tachyon-studio-chip--cond">{`${tr('Лимит:', 'Quota:')} ${quotaMib} MiB`}</span>
              )}
              {interrupt && (
                <span class="tachyon-studio-chip tachyon-studio-chip--cond">{tr('Сброс сессий при смене', 'Interrupt connections')}</span>
              )}
              {isPriority &&
                levels.map((lvl, lIdx) => (
                  <span key={`${lvl}-${lIdx}`} class="tachyon-studio-chip tachyon-studio-chip--source">
                    {`#${lIdx + 1}: ${lvl}`}
                  </span>
                ))}
              {incCountries.length > 0 && (
                <span class="tachyon-studio-chip tachyon-studio-chip--cond">
                  {incCountries.join(', ')}
                </span>
              )}
              {filterServers.length > 0 && (
                <span class="tachyon-studio-chip tachyon-studio-chip--cond">
                  {filterServers.join(', ')}
                </span>
              )}
            </div>
          </div>

          {usedIn.length > 0 && (
            <>
              <span class="tachyon-studio-card__pipe-arrow" aria-hidden="true">➔</span>
              <div class="tachyon-studio-card__pipe-stage">
                <span class="tachyon-studio-card__pipe-label">{tr('Используется в секциях', 'Sections')}</span>
                <div class="tachyon-studio-card__chips">
                  <StudioSectionChips names={usedIn} />
                </div>
              </div>
            </>
          )}
        </div>

        <div class="tachyon-studio-card__footer">
          <StudioCardActions editAttr={{ 'data-edit-balancer': bid }} onEdit={() => openEditor(bal)} onDelete={() => void handleDelete(bal)} />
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
        kicker={tr('ВЫБОР УЗЛА И РЕЗЕРВИРОВАНИЕ', 'NODE SELECTION & FAILOVER')}
        title={tr('Настройки балансировщиков', 'Balancers')}
        panelTitle={tr('Балансировщики', 'Balancers')}
        subtitle={tr('URLTest, Priority и фильтры.', 'URLTest, Priority cascade, and pool filtering.')}
        activeCount={activeCount}
        totalCount={entities.balancers.length}
        viewMode={viewMode}
        onViewModeChange={changeViewMode}
        search={search}
        onSearchChange={setSearch}
        searchPlaceholder={tr('Поиск…', 'Search…')}
        selectedFilters={selectedFilters}
        onSelectedFiltersChange={setSelectedFilters}
        allFilterLabel={tr('Все балансировщики', 'All Balancers')}
        filterOptions={[
          { value: 'urltest', label: 'URLTest' },
          { value: 'priority', label: 'Priority' },
          { value: 'pool', label: tr('Пул / Балансировка', 'Pool / Load Balance') },
        ]}
        addLabel={tr('Добавить балансировщик', 'Add balancer')}
        onAdd={() => openEditor(null)}
        extraActions={
          <>
            <button
              type="button"
              class="tachyon-studio-btn tachyon-studio-btn--ghost"
              data-quick-balancers-btn
              onClick={openQuickCreate}
            >
              {tr('Шаблоны', 'Templates')}
            </button>
            {/* @tachyon-full-only:start */}
            <button type="button" class="tachyon-studio-btn tachyon-studio-btn--ghost" onClick={openHistory}>
              <IconClock size={13} />
              <span>{tr('История переключений', 'Switch history')}</span>
            </button>
            {/* @tachyon-full-only:end */}
          </>
        }
      >
        <StudioDeckBody
          items={filtered}
          isActive={(b) => isEnabled(b)}
          bodyClass={bodyClass}
          emptyText={tr('Нет балансировщиков.', 'No balancers configured yet.')}
          renderItem={renderBalancerCard}
        />
      </StudioDeckHeader>
    </section>
  );
}
