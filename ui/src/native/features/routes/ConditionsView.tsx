import { useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import { IconEdit, IconTrash } from '../../components/Icons';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asBool, asString } from '../dashboard/helpers';
import '../../styles/routes.css';
import { ConditionModal } from './ConditionModal';
import { RuleTracerCard } from './RuleTracerCard';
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

export default function ConditionsView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const uiPrefs = useAppSelector((s) => s.uiPrefs);
  const [viewMode, setViewMode] = useState<StudioViewMode>(() =>
    readStudioViewMode(uiPrefs, 'conditions'),
  );
  const [search, setSearch] = useState('');
  const [filterType, setFilterType] = useState('all');

  const entities = useMemo(() => readStoreEntities(store), [store]);

  const usageByCondition = useMemo(() => {
    const map = new Map<string, string[]>();
    for (const sec of entities.sections) {
      const label = entityLabel(sec);
      for (const ref of parseStringList(sec.condition_refs)) {
        const list = map.get(ref) ?? [];
        list.push(label);
        map.set(ref, list);
      }
    }
    return map;
  }, [entities.sections]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return entities.conditions.filter((c) => {
      const ct = asString(c.condition_type, 'atomic').toLowerCase();
      if (filterType === 'atomic' && ct !== 'atomic') return false;
      if (filterType === 'composite' && ct === 'atomic') return false;
      if (!q) return true;
      return (
        entityLabel(c).toLowerCase().includes(q) ||
        entityId(c).toLowerCase().includes(q) ||
        parseStringList(c.community_lists).join(' ').toLowerCase().includes(q) ||
        parseStringList(c.domains).join(' ').toLowerCase().includes(q)
      );
    });
  }, [entities.conditions, search, filterType]);

  const activeCount = entities.conditions.filter((c) => isEnabled(c)).length;

  const changeViewMode = (mode: StudioViewMode) => {
    setViewMode(mode);
    persistStudioViewMode('conditions', mode);
  };

  const openEditor = (cond: JsonRecord | null) => {
    const modalId = openModal({
      title: cond
        ? `${tr('Редактировать условие:', 'Edit condition:')} ${entityLabel(cond)}`
        : tr('Новое условие трафика', 'New traffic condition'),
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

  const handleToggle = async (cond: JsonRecord, next: boolean) => {
    try {
      const resp = await endpoints.conditions.save({ ...cond, enabled: next });
      if (resp.ok === false) {
        showToast(asString(resp.error, tr('Ошибка сохранения', 'Save failed')), 'error');
        return;
      }
      await refreshStoreSnapshot();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    }
  };

  const handleDelete = async (cond: JsonRecord) => {
    const ok = await confirmDialog({
      title: tr('Удалить условие?', 'Delete condition?'),
      message: tr(
        `Условие «${entityLabel(cond)}» будет удалено и отвязано от секций.`,
        `Condition "${entityLabel(cond)}" will be deleted and detached from sections.`,
      ),
      danger: true,
      confirmLabel: tr('Удалить', 'Delete'),
    });
    if (!ok) return;
    try {
      const resp = await endpoints.conditions.delete(entityId(cond));
      if (resp.ok === false) {
        showToast(asString(resp.error, tr('Ошибка удаления', 'Delete failed')), 'error');
        return;
      }
      showToast(tr('Условие удалено', 'Condition deleted'), 'success');
      await refreshStoreSnapshot();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    }
  };

  return (
    <section class="tachyon-studio-deck" data-view-mode={viewMode}>
      <StudioDeckHeader
        kicker={tr('ПРАВИЛА ТРАФИКА', 'TRAFFIC MATCHERS')}
        title={tr('Условия и списки', 'Conditions & lists')}
        subtitle={tr(
          'Атомарные предикаты и составные булевы правила (AND / OR / NOT) со списками .trs.',
          'Atomic predicates and composite boolean rules (AND / OR / NOT) with .trs rule-sets.',
        )}
        activeCount={activeCount}
        totalCount={entities.conditions.length}
        viewMode={viewMode}
        onViewModeChange={changeViewMode}
        search={search}
        onSearchChange={setSearch}
        searchPlaceholder={tr('Поиск по имени, домену или списку…', 'Search by name, domain, or list…')}
        filterValue={filterType}
        onFilterChange={setFilterType}
        filterOptions={[
          { value: 'all', label: tr('Все условия', 'All conditions') },
          { value: 'atomic', label: tr('Атомарные', 'Atomic') },
          { value: 'composite', label: tr('Составные (AND/OR/NOT)', 'Composite (AND/OR/NOT)') },
        ]}
        addLabel={tr('Добавить условие', 'Add condition')}
        onAdd={() => openEditor(null)}
      />

      {filtered.length === 0 ? (
        <div class="tachyon-studio-panel">
          <div class="ty-muted" style={{ fontSize: '13px' }}>
            {tr('Условия не найдены.', 'No conditions found.')}
          </div>
        </div>
      ) : (
        <div
          class={viewMode === 'cards' ? 'tachyon-studio-grid' : 'ty-stack'}
          style={viewMode === 'pipeline' ? { gap: '8px' } : undefined}
        >
          {filtered.map((cond) => {
            const cid = entityId(cond);
            const enabled = isEnabled(cond);
            const ctype = asString(cond.condition_type, 'atomic').toLowerCase();
            const isInvert = asBool(cond.invert, false);
            const lists = parseStringList(cond.community_lists);
            const domains = parseStringList(cond.domains);
            const usedIn = usageByCondition.get(cid) ?? [];

            return (
              <article
                key={cid}
                class={`tachyon-studio-card${enabled ? '' : ' is-disabled'}`}
                data-condition-card={cid}
              >
                <div class="tachyon-studio-card__head">
                  <div class="tachyon-studio-card__identity">
                    <div style={{ minWidth: 0 }}>
                      <div style={{ fontWeight: 600, fontSize: '13.5px' }}>{entityLabel(cond)}</div>
                      <div class="ty-muted" style={{ fontSize: '11px', fontFamily: 'var(--mono)' }}>
                        {cid}
                      </div>
                    </div>
                  </div>
                  <div style={{ display: 'flex', alignItems: 'center', gap: '6px' }}>
                    {isInvert && (
                      <span class="tachyon-studio-badge tachyon-studio-badge--warning">NOT</span>
                    )}
                    <span class="tachyon-studio-badge tachyon-studio-badge--proto">
                      {ctype.toUpperCase()}
                    </span>
                    <Switch checked={enabled} onChange={(next) => void handleToggle(cond, next)} />
                  </div>
                </div>

                <div class="tachyon-studio-card__pipeline">
                  {lists.length > 0 && (
                    <span class="tachyon-studio-chip">
                      {lists.slice(0, 3).map((l) => `${l}.trs`).join(', ')}
                      {lists.length > 3 ? ` +${lists.length - 3}` : ''}
                    </span>
                  )}
                  {domains.length > 0 && (
                    <span class="tachyon-studio-chip">
                      {`${domains.length} ${tr('доменов', 'domains')}`}
                    </span>
                  )}
                  {lists.length === 0 && domains.length === 0 && (
                    <span class="tachyon-studio-chip">
                      {asString(cond.expression) || tr('Настроенные критерии', 'Custom criteria')}
                    </span>
                  )}
                </div>

                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap', fontSize: '12px' }}>
                  <span class="ty-muted">
                    {usedIn.length > 0
                      ? `${tr('В секциях:', 'Used in:')} ${usedIn.join(', ')}`
                      : tr('Не привязано к секциям', 'Not linked to sections')}
                  </span>

                  <div style={{ display: 'flex', gap: '4px' }}>
                    <button
                      type="button"
                      class="btn btn-sm"
                      data-edit-condition={cid}
                      onClick={() => openEditor(cond)}
                    >
                      <IconEdit size={13} />
                      <span>{tr('Изменить', 'Edit')}</span>
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm btn-danger"
                      aria-label={tr('Удалить условие', 'Delete condition')}
                      onClick={() => void handleDelete(cond)}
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

      <RuleTracerCard />
    </section>
  );
}
