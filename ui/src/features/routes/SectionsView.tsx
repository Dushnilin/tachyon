import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord, RuntimeSectionStateResponse } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import {
  IconChevronDown,
  IconChevronRight,
  IconEdit,
  IconTrash,
  IconWarning,
} from '../../components/Icons';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asNumber, asRecord, asString, prettyBytes } from '../dashboard/helpers';
import '../../styles/routes.css';
import { SectionModal } from './SectionModal';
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
  sectionActionBadge,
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

export default function SectionsView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const uiPrefs = useAppSelector((s) => s.uiPrefs);
  const [viewMode, setViewMode] = useState<StudioViewMode>(() =>
    readStudioViewMode(uiPrefs, 'sections'),
  );
  const [search, setSearch] = useState('');
  const [filterType, setFilterType] = useState('all');
  const [runtime, setRuntime] = useState<RuntimeSectionStateResponse | null>(null);
  const [dragId, setDragId] = useState<string | null>(null);
  const [dragOverId, setDragOverId] = useState<string | null>(null);

  const entities = useMemo(() => readStoreEntities(store), [store]);

  useEffect(() => {
    let active = true;
    endpoints.runtime
      .sectionState()
      .then((res) => {
        if (active) setRuntime(res);
      })
      .catch(() => {
        // runtime state is optional when core is stopped
      });
    return () => {
      active = false;
    };
  }, [store]);

  const condMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const c of entities.conditions) map.set(entityId(c), entityLabel(c));
    return map;
  }, [entities.conditions]);

  const srcMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const s of entities.sources) map.set(entityId(s), entityLabel(s));
    return map;
  }, [entities.sources]);

  const balMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const b of entities.balancers) map.set(entityId(b), entityLabel(b));
    return map;
  }, [entities.balancers]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return entities.sections.filter((sec) => {
      const act = sectionActionValue(sec);
      if (filterType !== 'all') {
        if (filterType === 'enabled' && !isEnabled(sec)) return false;
        if (filterType === 'disabled' && isEnabled(sec)) return false;
        if (filterType !== 'enabled' && filterType !== 'disabled' && act !== filterType) {
          return false;
        }
      }
      if (!q) return true;
      return (
        entityLabel(sec).toLowerCase().includes(q) ||
        entityId(sec).toLowerCase().includes(q) ||
        act.includes(q)
      );
    });
  }, [entities.sections, search, filterType]);

  const activeCount = useMemo(
    () => entities.sections.filter((s) => isEnabled(s)).length,
    [entities.sections],
  );

  const changeViewMode = (mode: StudioViewMode) => {
    setViewMode(mode);
    persistStudioViewMode('sections', mode);
  };

  const openEditor = (sec: JsonRecord | null) => {
    const modalId = openModal({
      title: sec && entityId(sec)
        ? `${tr('Редактировать секцию:', 'Edit section:')} ${entityLabel(sec)}`
        : tr('Новая секция маршрутизации', 'New routing section'),
      size: 'xl',
      content: (
        <SectionModal
          initial={sec}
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

  const openQuickCreate = () => {
    void import('./QuickCreateModal').then((mod) => {
      mod.openQuickCreateSectionModal((draft) => {
        openEditor(draft);
      });
    });
  };

  const handleToggle = async (sec: JsonRecord, next: boolean) => {
    try {
      const resp = await endpoints.sections.save({ ...sec, enabled: next });
      if (resp.ok === false) {
        showToast(asString(resp.error, tr('Ошибка сохранения', 'Save failed')), 'error');
        return;
      }
      await refreshStoreSnapshot();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    }
  };

  const handleMove = async (id: string, dir: number, toIndex?: number) => {
    try {
      const payload = toIndex !== undefined ? { id, to_index: toIndex } : { id, dir };
      const resp = await endpoints.sections.reorder(payload);
      if (resp.ok === false) {
        showToast(asString(resp.error, tr('Не удалось изменить порядок', 'Reorder failed')), 'error');
        return;
      }
      await refreshStoreSnapshot();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    }
  };

  const handleDelete = async (sec: JsonRecord) => {
    const ok = await confirmDialog({
      title: tr('Удалить секцию?', 'Delete section?'),
      message: tr(
        `Секция «${entityLabel(sec)}» будет удалена из конфигурации.`,
        `Section "${entityLabel(sec)}" will be removed from configuration.`,
      ),
      danger: true,
      confirmLabel: tr('Удалить', 'Delete'),
    });
    if (!ok) return;
    try {
      const resp = await endpoints.sections.delete(entityId(sec));
      if (resp.ok === false) {
        showToast(asString(resp.error, tr('Ошибка удаления', 'Delete failed')), 'error');
        return;
      }
      showToast(tr('Секция удалена', 'Section deleted'), 'success');
      await refreshStoreSnapshot();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    }
  };

  return (
    <section class="tachyon-studio-deck" data-view-mode={viewMode}>
      <StudioDeckHeader
        kicker={tr('МАРШРУТИЗАЦИЯ', 'ROUTING')}
        title={tr('Секции маршрутизации', 'Routing sections')}
        subtitle={tr(
          'Порядок обработки трафика, привязка условий, узлов, балансировщиков и Desync.',
          'Traffic evaluation order, linked conditions, outbounds, balancers, and Desync.',
        )}
        activeCount={activeCount}
        totalCount={entities.sections.length}
        viewMode={viewMode}
        onViewModeChange={changeViewMode}
        search={search}
        onSearchChange={setSearch}
        searchPlaceholder={tr('Поиск по названию, ID или типу…', 'Search by name, ID, or type…')}
        filterValue={filterType}
        onFilterChange={setFilterType}
        filterOptions={[
          { value: 'all', label: tr('Все секции', 'All sections') },
          { value: 'enabled', label: tr('Активные', 'Enabled') },
          { value: 'disabled', label: tr('Выключенные', 'Disabled') },
          { value: 'proxy', label: tr('Прокси', 'Proxy') },
          { value: 'desync', label: 'Desync' },
          { value: 'direct', label: tr('Напрямую', 'Direct') },
          { value: 'block', label: tr('Блокировка', 'Block') },
          { value: 'dns', label: 'DNS' },
        ]}
        addLabel={tr('Добавить секцию', 'Add section')}
        onAdd={openQuickCreate}
      />

      {filtered.length === 0 ? (
        <div class="tachyon-studio-panel">
          <div class="ty-muted" style={{ fontSize: '13px' }}>
            {tr('Секции не найдены.', 'No sections found.')}
          </div>
        </div>
      ) : (
        <div
          class={viewMode === 'cards' ? 'tachyon-studio-grid' : 'ty-stack'}
          style={viewMode === 'pipeline' ? { gap: '8px' } : undefined}
        >
          {filtered.map((sec, idx) => {
            const sid = entityId(sec);
            const enabled = isEnabled(sec);
            const action = sectionActionValue(sec);
            const badge = sectionActionBadge(action);
            const rt = readRuntimeInfo(runtime, sid);
            const condRefs = parseStringList(sec.condition_refs);
            const srcRefs = parseStringList(sec.outbound_source_refs);
            const balRefs = parseStringList(sec.balancer_refs);
            const globalIdx = entities.sections.findIndex((item) => entityId(item) === sid);
            const canMoveUp = globalIdx > 0;
            const canMoveDown = globalIdx >= 0 && globalIdx < entities.sections.length - 1;

            const condText =
              condRefs.length > 0
                ? condRefs.map((id) => condMap.get(id) ?? id).slice(0, 2).join(', ') +
                  (condRefs.length > 2 ? ` +${condRefs.length - 2}` : '')
                : tr('Весь трафик', 'All traffic');
            const targetText =
              action === 'desync'
                ? `Desync · ${asString(sec.desync_preset, 'auto')}`
                : balRefs.length > 0
                  ? balRefs.map((id) => balMap.get(id) ?? id).join(', ')
                  : srcRefs.length > 0
                    ? srcRefs.map((id) => srcMap.get(id) ?? id).slice(0, 2).join(', ') +
                      (srcRefs.length > 2 ? ` +${srcRefs.length - 2}` : '')
                    : badge.label;

            const dragProps = {
              draggable: true,
              onDragStart: () => setDragId(sid),
              onDragOver: (e: DragEvent) => {
                e.preventDefault();
                setDragOverId(sid);
              },
              onDragLeave: () => {
                if (dragOverId === sid) setDragOverId(null);
              },
              onDrop: (e: DragEvent) => {
                e.preventDefault();
                setDragOverId(null);
                if (dragId && dragId !== sid && globalIdx >= 0) {
                  void handleMove(dragId, 0, globalIdx);
                }
                setDragId(null);
              },
            };

            if (viewMode === 'pipeline') {
              return (
                <article
                  key={sid}
                  {...dragProps}
                  class={`tachyon-studio-pipeline-row${enabled ? '' : ' is-disabled'}${dragOverId === sid ? ' is-drag-over' : ''}`}
                  data-section-card={sid}
                  data-pipeline-row={sid}
                >
                  <div class="ty-row" style={{ gap: '8px', minWidth: '170px' }}>
                    <span class="tachyon-studio-card__order">#{globalIdx >= 0 ? globalIdx + 1 : idx + 1}</span>
                    <strong style={{ fontSize: '13px', whiteSpace: 'nowrap' }}>{entityLabel(sec)}</strong>
                  </div>
                  <div class="ty-row" style={{ gap: '6px', flex: '1 1 auto', minWidth: 0 }}>
                    <span class="tachyon-studio-chip">{condText}</span>
                    <IconChevronRight size={12} />
                    <span class={`tachyon-studio-badge tachyon-studio-badge--${badge.variant}`}>
                      {targetText}
                    </span>
                  </div>
                  <div class="ty-row" style={{ gap: '8px', flexShrink: 0 }}>
                    {(rt.down > 0 || rt.up > 0) && (
                      <span class="ty-muted tabnum" style={{ fontSize: '11.5px', whiteSpace: 'nowrap' }}>
                        {`${prettyBytes(rt.down)} / ${prettyBytes(rt.up)}`}
                      </span>
                    )}
                    {rt.latencyMs > 0 && (
                      <span class="tachyon-studio-chip tabnum">{rt.latencyMs} ms</span>
                    )}
                    <Switch checked={enabled} onChange={(next) => void handleToggle(sec, next)} />
                    <button
                      type="button"
                      class="btn btn-sm"
                      aria-label={tr('Поднять выше', 'Move up')}
                      data-move-up={sid}
                      disabled={!canMoveUp}
                      onClick={() => void handleMove(sid, -1)}
                    >
                      ↑
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm"
                      aria-label={tr('Опустить ниже', 'Move down')}
                      data-move-down={sid}
                      disabled={!canMoveDown}
                      onClick={() => void handleMove(sid, 1)}
                    >
                      ↓
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm"
                      data-edit-section={sid}
                      onClick={() => openEditor(sec)}
                    >
                      <IconEdit size={13} />
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm btn-danger"
                      aria-label={tr('Удалить секцию', 'Delete section')}
                      onClick={() => void handleDelete(sec)}
                    >
                      <IconTrash size={13} />
                    </button>
                  </div>
                </article>
              );
            }

            return (
              <article
                key={sid}
                {...dragProps}
                class={`tachyon-studio-card${enabled ? '' : ' is-disabled'}${dragOverId === sid ? ' is-drag-over' : ''}`}
                data-section-card={sid}
              >
                <div class="tachyon-studio-card__head">
                  <div class="tachyon-studio-card__identity">
                    <span class="tachyon-studio-card__order">#{globalIdx >= 0 ? globalIdx + 1 : idx + 1}</span>
                    <div style={{ minWidth: 0 }}>
                      <div style={{ fontWeight: 600, fontSize: '13.5px', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                        {entityLabel(sec)}
                      </div>
                      <div class="ty-muted" style={{ fontSize: '11px', fontFamily: 'var(--mono)' }}>
                        {sid}
                      </div>
                    </div>
                  </div>
                  <div style={{ display: 'flex', alignItems: 'center', gap: '6px' }}>
                    <span class={`tachyon-studio-badge tachyon-studio-badge--${badge.variant}`}>
                      {badge.label}
                    </span>
                    <Switch checked={enabled} onChange={(next) => void handleToggle(sec, next)} />
                  </div>
                </div>

                <div class="tachyon-studio-card__pipeline">
                  <span class="tachyon-studio-chip">{condText}</span>
                  <span class="tachyon-studio-card__pipe-arrow">
                    <IconChevronRight size={12} />
                  </span>
                  <span class="tachyon-studio-chip">{targetText}</span>
                </div>

                <div
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'space-between',
                    flexWrap: 'wrap',
                    gap: '8px',
                    fontSize: '12px',
                  }}
                >
                  <div style={{ display: 'flex', alignItems: 'center', gap: '10px', flexWrap: 'wrap', fontVariantNumeric: 'tabular-nums' }} class="ty-muted">
                    {rt.active && <span>{tr('Активен:', 'Active:')} <strong style={{ color: 'var(--text)' }}>{rt.active}</strong></span>}
                    {rt.latencyMs > 0 && <span>{rt.latencyMs} ms</span>}
                    {(rt.down > 0 || rt.up > 0) && (
                      <span>{`${prettyBytes(rt.down)} / ${prettyBytes(rt.up)}`}</span>
                    )}
                  </div>

                  <div style={{ display: 'flex', alignItems: 'center', gap: '4px' }}>
                    <button
                      type="button"
                      class="btn btn-sm"
                      aria-label={tr('Поднять выше', 'Move up')}
                      data-move-up={sid}
                      disabled={!canMoveUp}
                      onClick={() => void handleMove(sid, -1)}
                    >
                      <span style={{ display: 'inline-flex', transform: 'rotate(180deg)' }}>
                        <IconChevronDown size={13} />
                      </span>
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm"
                      aria-label={tr('Опустить ниже', 'Move down')}
                      data-move-down={sid}
                      disabled={!canMoveDown}
                      onClick={() => void handleMove(sid, 1)}
                    >
                      <IconChevronDown size={13} />
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm"
                      data-edit-section={sid}
                      onClick={() => openEditor(sec)}
                    >
                      <IconEdit size={13} />
                      <span>{tr('Изменить', 'Edit')}</span>
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm btn-danger"
                      aria-label={tr('Удалить секцию', 'Delete section')}
                      onClick={() => void handleDelete(sec)}
                    >
                      <IconTrash size={13} />
                    </button>
                  </div>
                </div>

                {rt.error && (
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
                    <span>{rt.error}</span>
                  </div>
                )}
              </article>
            );
          })}
        </div>
      )}
    </section>
  );
}
