import { useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import { IconEdit, IconHistory, IconTrash } from '../../components/Icons';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asNumber, asString } from '../dashboard/helpers';
import '../../styles/routes.css';
import { BalancerModal } from './BalancerModal';
import { StudioDeckHeader } from './StudioDeckHeader';
import { SwitchHistoryModal } from './SwitchHistoryModal';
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
  const [filterType, setFilterType] = useState('all');

  const entities = useMemo(() => readStoreEntities(store), [store]);

  const usageByBalancer = useMemo(() => {
    const map = new Map<string, string[]>();
    for (const sec of entities.sections) {
      const label = entityLabel(sec);
      for (const ref of parseStringList(sec.balancer_refs)) {
        const list = map.get(ref) ?? [];
        list.push(label);
        map.set(ref, list);
      }
    }
    return map;
  }, [entities.sections]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return entities.balancers.filter((bal) => {
      const bt = asString(bal.balancer_type, 'urltest').toLowerCase();
      if (filterType !== 'all' && bt !== filterType) return false;
      if (!q) return true;
      return (
        entityLabel(bal).toLowerCase().includes(q) ||
        entityId(bal).toLowerCase().includes(q) ||
        asString(bal.mode).toLowerCase().includes(q)
      );
    });
  }, [entities.balancers, search, filterType]);

  const activeCount = entities.balancers.filter((b) => isEnabled(b)).length;

  const changeViewMode = (mode: StudioViewMode) => {
    setViewMode(mode);
    persistStudioViewMode('balancers', mode);
  };

  const openEditor = (bal: JsonRecord | null) => {
    const modalId = openModal({
      title: bal
        ? `${tr('Редактировать балансировщик:', 'Edit balancer:')} ${entityLabel(bal)}`
        : tr('Новый балансировщик', 'New balancer'),
      size: 'xl',
      content: (
        <BalancerModal
          initial={bal}
          onClose={() => closeModal(modalId)}
          onSaved={() => void refreshStoreSnapshot()}
        />
      ),
    });
  };

  const openHistory = () => {
    openModal({
      title: tr('История переключений', 'Switch history'),
      size: 'lg',
      content: <SwitchHistoryModal />,
    });
  };

  const handleToggle = async (bal: JsonRecord, next: boolean) => {
    try {
      const resp = await endpoints.balancers.save({ ...bal, enabled: next });
      if (resp.ok === false) {
        showToast(asString(resp.error, tr('Ошибка сохранения', 'Save failed')), 'error');
        return;
      }
      await refreshStoreSnapshot();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    }
  };

  const handleDelete = async (bal: JsonRecord) => {
    const ok = await confirmDialog({
      title: tr('Удалить балансировщик?', 'Delete balancer?'),
      message: tr(
        `Балансировщик «${entityLabel(bal)}» будет удалён.`,
        `Balancer "${entityLabel(bal)}" will be removed.`,
      ),
      danger: true,
      confirmLabel: tr('Удалить', 'Delete'),
    });
    if (!ok) return;
    try {
      const resp = await endpoints.balancers.delete(entityId(bal));
      if (resp.ok === false) {
        showToast(asString(resp.error, tr('Ошибка удаления', 'Delete failed')), 'error');
        return;
      }
      showToast(tr('Балансировщик удалён', 'Balancer deleted'), 'success');
      await refreshStoreSnapshot();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    }
  };

  return (
    <section class="tachyon-studio-deck" data-view-mode={viewMode}>
      <StudioDeckHeader
        kicker={tr('ВЫБОР УЗЛА И РЕЗЕРВИРОВАНИЕ', 'FAILOVER & BALANCING')}
        title={tr('Балансировщики', 'Balancers')}
        subtitle={tr(
          'Политики URLTest и Priority, уровни резерва, фильтры стран и протоколов.',
          'URLTest and Priority policies, failover tiers, and country/protocol filters.',
        )}
        activeCount={activeCount}
        totalCount={entities.balancers.length}
        viewMode={viewMode}
        onViewModeChange={changeViewMode}
        search={search}
        onSearchChange={setSearch}
        searchPlaceholder={tr('Поиск балансировщика…', 'Search balancer…')}
        filterValue={filterType}
        onFilterChange={setFilterType}
        filterOptions={[
          { value: 'all', label: tr('Все типы', 'All types') },
          { value: 'urltest', label: 'URLTest' },
          { value: 'priority', label: 'Priority' },
        ]}
        addLabel={tr('Добавить балансировщик', 'Add balancer')}
        onAdd={() => openEditor(null)}
        extraActions={
          <button type="button" class="btn btn-sm" onClick={openHistory}>
            <IconHistory size={13} />
            <span>{tr('История переключений', 'Switch history')}</span>
          </button>
        }
      />

      {filtered.length === 0 ? (
        <div class="tachyon-studio-panel">
          <div class="ty-muted" style={{ fontSize: '13px' }}>
            {tr('Балансировщики не найдены.', 'No balancers found.')}
          </div>
        </div>
      ) : (
        <div
          class={viewMode === 'cards' ? 'tachyon-studio-grid' : 'ty-stack'}
          style={viewMode === 'pipeline' ? { gap: '8px' } : undefined}
        >
          {filtered.map((bal) => {
            const bid = entityId(bal);
            const enabled = isEnabled(bal);
            const btype = asString(bal.balancer_type, 'urltest').toLowerCase();
            const isPriority = btype === 'priority';
            const interval = asNumber(bal.check_interval, 180);
            const tolerance = asNumber(bal.tolerance, 50);
            const levels = parseStringList(bal.outbound_group_levels);
            const incCountries = parseStringList(bal.include_country_flags);
            const usedIn = usageByBalancer.get(bid) ?? [];

            return (
              <article
                key={bid}
                class={`tachyon-studio-card${enabled ? '' : ' is-disabled'}`}
                data-balancer-card={bid}
              >
                <div class="tachyon-studio-card__head">
                  <div class="tachyon-studio-card__identity">
                    <div style={{ minWidth: 0 }}>
                      <div style={{ fontWeight: 600, fontSize: '13.5px' }}>{entityLabel(bal)}</div>
                      <div class="ty-muted" style={{ fontSize: '11px', fontFamily: 'var(--mono)' }}>
                        {bid}
                      </div>
                    </div>
                  </div>
                  <div style={{ display: 'flex', alignItems: 'center', gap: '6px' }}>
                    <span class="tachyon-studio-badge tachyon-studio-badge--proxy">
                      {isPriority ? 'Priority' : 'URLTest'}
                    </span>
                    <Switch checked={enabled} onChange={(next) => void handleToggle(bal, next)} />
                  </div>
                </div>

                <div class="tachyon-studio-card__pipeline" style={{ fontVariantNumeric: 'tabular-nums' }}>
                  <span class="tachyon-studio-chip">{asString(bal.mode, isPriority ? 'priority' : 'least_test')}</span>
                  <span class="tachyon-studio-chip">{interval}s</span>
                  {!isPriority && <span class="tachyon-studio-chip">±{tolerance} ms</span>}
                  {levels.length > 0 && (
                    <span class="tachyon-studio-chip">
                      {levels.length} {tr('уровн.', 'tiers')}
                    </span>
                  )}
                  {incCountries.length > 0 && (
                    <span class="tachyon-studio-chip">{incCountries.join(', ')}</span>
                  )}
                </div>

                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap', fontSize: '12px' }}>
                  <span class="ty-muted">
                    {usedIn.length > 0
                      ? `${tr('В секциях:', 'Used in:')} ${usedIn.join(', ')}`
                      : tr('Не привязан к секциям', 'Not linked to sections')}
                  </span>

                  <div style={{ display: 'flex', gap: '4px' }}>
                    <button
                      type="button"
                      class="btn btn-sm"
                      data-edit-balancer={bid}
                      onClick={() => openEditor(bal)}
                    >
                      <IconEdit size={13} />
                      <span>{tr('Изменить', 'Edit')}</span>
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm btn-danger"
                      aria-label={tr('Удалить балансировщик', 'Delete balancer')}
                      onClick={() => void handleDelete(bal)}
                    >
                      <IconTrash size={13} />
                    </button>
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      )}
    </section>
  );
}
