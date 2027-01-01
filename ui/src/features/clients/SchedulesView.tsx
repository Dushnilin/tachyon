import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import { IconClock, IconSettings, IconTrash } from '../../components/Icons';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import '../../styles/routes.css';
import '../../styles/clients.css';
import { asBool, asNumber, asRecord, asString } from '../dashboard/helpers';
import { StudioDeckHeader } from '../routes/StudioDeckHeader';
import { StudioDisabledTray, StudioOrderControls, useSavedOrder } from '../routes/studioHelpers';
import { entityId, entityLabel, parseStringList, refreshStoreSnapshot, type StudioViewMode } from '../routes/types';
import { ScheduleModal } from './ScheduleModal';
import { buildLanDeviceMultiSelectChoices, useLanDevices } from './lanDeviceChoices';
import {
  buildDeviceNameMap,
  formatDaysDisplay,
  isScheduleCurrentlyActive,
  mergeLanDevices,
  readClientsEntities,
} from './types';

export default function SchedulesView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const [search, setSearch] = useState('');
  const [viewMode, setViewMode] = useState<StudioViewMode>('cards');
  const [netPayload, setNetPayload] = useState<JsonRecord | null>(null);
  const [dragId, setDragId] = useState<string | null>(null);
  const [dragOverId, setDragOverId] = useState<string | null>(null);

  const entities = useMemo(() => readClientsEntities(store), [store]);
  const liveLanDevices = asRecord(bootstrap?.live).lan_devices;

  useEffect(() => {
    let active = true;
    endpoints.devices
      .networkInterfaces()
      .then((res) => {
        if (active) setNetPayload(res);
      })
      .catch(() => null);
    return () => {
      active = false;
    };
  }, []);

  const mergedDevices = useMemo(
    () => mergeLanDevices(netPayload, null, store, liveLanDevices),
    [netPayload, store, liveLanDevices],
  );
  const { devices: lanDevices, refresh: refreshLan } = useLanDevices();
  const deviceChoices = useMemo(
    () => buildLanDeviceMultiSelectChoices(lanDevices, 'ip_or_mac'),
    [lanDevices],
  );
  const deviceNameMap = useMemo(() => buildDeviceNameMap(mergedDevices), [mergedDevices]);

  const profileNameMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const p of entities.profiles) map.set(entityId(p), entityLabel(p));
    return map;
  }, [entities.profiles]);

  const sectionNameMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const s of entities.sections) map.set(entityId(s), entityLabel(s));
    return map;
  }, [entities.sections]);

  const { ordered: orderedSchedules, moveBy, moveTo } = useSavedOrder(
    'tachyon_schedules_order_v1',
    entities.schedules,
    entityId,
  );

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return orderedSchedules;
    return orderedSchedules.filter((rule) => {
      const label = entityLabel(rule).toLowerCase();
      const domains = parseStringList(rule.blocked_domains).join(' ').toLowerCase();
      return label.includes(q) || domains.includes(q);
    });
  }, [orderedSchedules, search]);

  const activeRules = filtered.filter((r) => asBool(r.enabled, true));
  const disabledRules = filtered.filter((r) => !asBool(r.enabled, true));
  const enabledCount = entities.schedules.filter((r) => asBool(r.enabled, true)).length;

  const openScheduleModal = (initial?: JsonRecord | null) => {
    const id = openModal({
      title: initial
        ? tr('Редактирование расписания', 'Edit Schedule Rule')
        : tr('Новое правило расписания', 'New Schedule Rule'),
      size: 'lg',
      content: (
        <ScheduleModal
          initial={initial}
          profiles={entities.profiles}
          sections={entities.sections}
          deviceChoices={deviceChoices}
          onRefreshDevices={() => void refreshLan(false)}
          onClose={() => closeModal(id)}
          onSaved={() => void refreshStoreSnapshot().catch(() => null)}
        />
      ),
    });
  };

  const handleToggle = async (rule: JsonRecord, next: boolean) => {
    try {
      await endpoints.schedules.save({ ...rule, id: entityId(rule), enabled: next });
      await refreshStoreSnapshot().catch(() => null);
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка обновления правила', 'Failed to update rule'), 'error');
    }
  };

  const handleDelete = async (rule: JsonRecord) => {
    const ruleId = entityId(rule);
    const ok = await confirmDialog({
      title: tr('Удалить правило', 'Delete rule'),
      message: tr(`Удалить правило «${entityLabel(rule)}»?`, `Delete schedule rule "${entityLabel(rule)}"?`),
      confirmLabel: tr('Удалить', 'Delete'),
      danger: true,
    });
    if (!ok) return;
    try {
      await endpoints.schedules.delete(ruleId);
      await refreshStoreSnapshot().catch(() => null);
      showToast(tr('Правило удалено', 'Rule deleted'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка удаления', 'Delete failed'), 'error');
    }
  };

  const renderRuleCard = (rule: JsonRecord, idx: number, total: number) => {
    const ruleId = entityId(rule);
    const enabled = asBool(rule.enabled, true);
    const activeNow = isScheduleCurrentlyActive(rule);
    const action = asString(rule.action, 'block');
    const target = asString(rule.target, 'domains');
    const profRefs = parseStringList(rule.profile_refs ?? rule.profile);
    const devIps = parseStringList(rule.device_ips ?? rule.device_ip);
    const secIds = parseStringList(rule.section_ids ?? rule.sections);
    const start = asString(rule.start_time, '');
    const end = asString(rule.end_time, '');
    const is24h = !start && !end;
    const domains = parseStringList(rule.blocked_domains);
    const quota = asNumber(rule.daily_quota_minutes, 0);
    const modeLabel =
      action === 'allow'
        ? is24h
          ? tr('Разрешать 24/7', 'Allow 24/7')
          : tr('Разрешать в интервале', 'Allow in window')
        : is24h
          ? tr('Блокировать 24/7', 'Block 24/7')
          : tr('Блокировать в интервале', 'Block in window');

    return (
      <article
        key={ruleId}
        draggable
        class={`tachyon-studio-card${enabled ? '' : ' is-disabled'}${dragOverId === ruleId ? ' is-drag-over' : ''}`}
        data-schedule-id={ruleId}
        onDragStart={() => setDragId(ruleId)}
        onDragOver={(ev) => { ev.preventDefault(); setDragOverId(ruleId); }}
        onDragLeave={() => { if (dragOverId === ruleId) setDragOverId(null); }}
        onDrop={(ev) => {
          ev.preventDefault();
          setDragOverId(null);
          if (dragId && dragId !== ruleId) moveTo(dragId, ruleId);
          setDragId(null);
        }}
      >
        <div class="tachyon-studio-card__head">
          <div class="tachyon-studio-card__identity">
            <StudioOrderControls id={ruleId} index={idx} total={total} onMove={(dir) => moveBy(ruleId, dir)} />
            <span class="tachyon-studio-card__icon">
              <IconClock size={16} />
            </span>
            <div class="tachyon-studio-card__title-wrap">
              <div class="tachyon-studio-card__title-row">
                <span class="tachyon-studio-card__title">{entityLabel(rule)}</span>
                <span class={`tachyon-studio-badge ${action === 'allow' ? 'ty-badge-allow' : 'ty-badge-block'}`}>
                  {modeLabel}
                </span>
                {is24h && (
                  <span class="tachyon-studio-badge tachyon-studio-badge--dpi">
                    {tr('Круглосуточно (24/7)', 'Always (24/7)')}
                  </span>
                )}
              </div>
              <div class="tachyon-studio-card__sid tabnum">
                {`${!is24h ? `${start || '00:00'} — ${end || '23:59'}` : tr('Круглосуточно (24/7)', 'Always (24/7)')} • ${formatDaysDisplay(rule.days)}`}
              </div>
            </div>
          </div>
          <div class="tachyon-studio-card__head-right">
            <Switch checked={enabled} onChange={(next) => void handleToggle(rule, next)} />
          </div>
        </div>

        <div class="tachyon-studio-card__pipeline">
          <div class="tachyon-studio-card__chips">
            <span class="tachyon-studio-chip tachyon-studio-chip--cond">
              {!enabled
                ? tr('Отключено', 'Disabled')
                : activeNow
                  ? action === 'allow'
                    ? tr('Активно (разрешено)', 'Active (Allowed)')
                    : tr('Активно (ограничение)', 'Active (Restricting)')
                  : tr('Ожидание', 'Pending')}
            </span>
            {target === 'all' ? (
              <span class="tachyon-studio-chip tachyon-studio-chip--cond">
                {tr('Весь интернет', 'All internet')}
              </span>
            ) : target === 'sections' || secIds.length > 0 ? (
              secIds.length === 0 ? (
                <span class="tachyon-studio-chip tachyon-studio-chip--cond">
                  {tr('Секции не выбраны', 'No sections selected')}
                </span>
              ) : (
                secIds.map((sid) => (
                  <span
                    key={sid}
                    class="tachyon-studio-chip tachyon-studio-chip--source"
                    data-schedule-section-badge={sid}
                  >
                    {sectionNameMap.get(sid) ?? sid}
                  </span>
                ))
              )
            ) : (
              <span class="tachyon-studio-chip tachyon-studio-chip--cond">
                {`${tr('Домены', 'Domains')} (${domains.length})`}
              </span>
            )}
            {quota > 0 && (
              <span class="tachyon-studio-chip tachyon-studio-chip--cond tabnum">
                {quota} {tr('мин/день', 'min/day')}
              </span>
            )}
            {profRefs.map((pid) => (
              <span key={pid} class="tachyon-studio-chip tachyon-studio-chip--source">
                {profileNameMap.get(pid) ?? pid}
              </span>
            ))}
            {devIps.map((ip) => {
              const resolved = deviceNameMap.get(ip) ?? deviceNameMap.get(ip.toUpperCase());
              return (
                <span key={ip} class="tachyon-studio-chip tachyon-studio-chip--cond mono">
                  {resolved ? `${resolved} (${ip})` : ip}
                </span>
              );
            })}
          </div>
        </div>

        <div class="tachyon-studio-card__footer">
          <button type="button" class="tachyon-studio-action-btn tachyon-studio-action-btn--primary" onClick={() => openScheduleModal(rule)}>
            <IconSettings size={13} />
            <span>{tr('Изменить', 'Edit')}</span>
          </button>
          <button type="button" class="tachyon-studio-action-btn tachyon-studio-action-btn--danger" aria-label={tr('Удалить', 'Delete')} onClick={() => void handleDelete(rule)}>
            <IconTrash size={13} />
          </button>
        </div>
      </article>
    );
  };

  const bodyClass =
    viewMode === 'cards' ? 'tachyon-studio-body--cards' : 'tachyon-studio-body--pipeline';

  return (
    <section class="tachyon-studio-deck" data-screen="schedules" data-view-mode={viewMode}>
      <StudioDeckHeader
        kicker={tr('РАСПИСАНИЕ ДОСТУПА', 'ACCESS SCHEDULES')}
        title={tr('Настройки родительского контроля', 'Parental control settings')}
        panelTitle={tr('Родительский контроль', 'Parental Control')}
        subtitle={tr('Расписание доступа в интернет и квоты по дням недели.', 'Internet access schedules and daily limits.')}
        activeCount={enabledCount}
        totalCount={entities.schedules.length}
        viewMode={viewMode}
        onViewModeChange={setViewMode}
        search={search}
        onSearchChange={setSearch}
        searchPlaceholder={tr('Поиск по названию или домену…', 'Search by name or domain…')}
        addLabel={tr('Добавить правило', 'Add rule')}
        onAdd={() => openScheduleModal(null)}
      >
        {filtered.length === 0 ? (
          <div class="ty-muted" style={{ textAlign: 'center', padding: '20px' }}>
            {tr('Правила расписания ещё не настроены', 'No schedule rules configured yet')}
          </div>
        ) : (
          <>
            {activeRules.length > 0 && (
              <div class={bodyClass}>
                {activeRules.map((r, i) => renderRuleCard(r, i, activeRules.length))}
              </div>
            )}
            <StudioDisabledTray count={disabledRules.length} forcedOpen={activeRules.length === 0}>
              <div class={bodyClass}>
                {disabledRules.map((r, i) => renderRuleCard(r, i, disabledRules.length))}
              </div>
            </StudioDisabledTray>
          </>
        )}
      </StudioDeckHeader>
    </section>
  );
}
