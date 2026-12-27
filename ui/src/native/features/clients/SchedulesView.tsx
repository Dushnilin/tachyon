import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import { IconClock, IconEdit, IconPlus, IconSearch, IconTrash } from '../../components/Icons';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asRecord, asString } from '../dashboard/helpers';
import '../../styles/clients.css';
import { entityId, entityLabel, parseStringList, refreshStoreSnapshot } from '../routes/types';
import { ScheduleModal } from './ScheduleModal';
import {
  buildDeviceChoices,
  formatDaysDisplay,
  isScheduleCurrentlyActive,
  readClientsEntities,
} from './types';

export default function SchedulesView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const [search, setSearch] = useState('');
  const [netPayload, setNetPayload] = useState<JsonRecord | null>(null);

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

  const deviceChoices = useMemo(
    () => buildDeviceChoices(netPayload, store, liveLanDevices),
    [netPayload, store, liveLanDevices],
  );

  const profileNameMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const p of entities.profiles) map.set(entityId(p), entityLabel(p));
    return map;
  }, [entities.profiles]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return entities.schedules;
    return entities.schedules.filter((rule) => {
      const label = entityLabel(rule).toLowerCase();
      const domains = parseStringList(rule.blocked_domains).join(' ').toLowerCase();
      return label.includes(q) || domains.includes(q);
    });
  }, [entities.schedules, search]);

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
      showToast(
        err instanceof Error ? err.message : tr('Ошибка обновления правила', 'Failed to update rule'),
        'error',
      );
    }
  };

  const handleDelete = async (rule: JsonRecord) => {
    const ruleId = entityId(rule);
    const ok = await confirmDialog({
      title: tr('Удалить правило', 'Delete rule'),
      message: tr(
        `Удалить правило «${entityLabel(rule)}»?`,
        `Delete schedule rule "${entityLabel(rule)}"?`,
      ),
      confirmLabel: tr('Удалить', 'Delete'),
      danger: true,
    });
    if (!ok) return;
    try {
      await endpoints.schedules.delete(ruleId);
      await refreshStoreSnapshot().catch(() => null);
      showToast(tr('Правило удалено', 'Rule deleted'), 'success');
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка удаления', 'Delete failed'),
        'error',
      );
    }
  };

  return (
    <section class="ty-stack" data-screen="schedules">
      <div class="card ty-stack">
        <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
          <div class="ty-stack" style={{ gap: '2px' }}>
            <div class="card-title" style={{ marginBottom: 0 }}>
              {tr('Родительский контроль', 'Parental Control')} ({entities.schedules.length})
            </div>
            <div class="ty-muted" style={{ fontSize: '12.5px' }}>
              {tr(
                'Расписание доступа в интернет и квоты по дням недели',
                'Internet access schedules and daily limits',
              )}
            </div>
          </div>

          <button
            type="button"
            class="btn btn-primary btn-sm"
            onClick={() => openScheduleModal(null)}
          >
            <IconPlus size={14} />
            <span>{tr('Добавить правило', 'Add rule')}</span>
          </button>
        </div>

        <div class="ty-row" style={{ gap: '8px' }}>
          <IconSearch size={14} />
          <input
            type="search"
            class="ty-input"
            value={search}
            placeholder={tr('Поиск по названию или домену...', 'Search by name or domain...')}
            onInput={(ev) => setSearch((ev.currentTarget as HTMLInputElement).value)}
          />
        </div>
      </div>

      {filtered.length === 0 ? (
        <div class="card ty-muted" style={{ textAlign: 'center', padding: '24px' }}>
          {tr('Правила расписания ещё не настроены', 'No schedule rules configured yet')}
        </div>
      ) : (
        <div class="ty-clients-grid">
          {filtered.map((rule) => {
            const ruleId = entityId(rule);
            const enabled = asBool(rule.enabled, true);
            const activeNow = isScheduleCurrentlyActive(rule);
            const action = asString(rule.action, 'block');
            const target = asString(rule.target, 'domains');
            const profRefs = parseStringList(rule.profile_refs ?? rule.profile);
            const devIps = parseStringList(rule.device_ips ?? rule.device_ip);
            const start = asString(rule.start_time, '');
            const end = asString(rule.end_time, '');
            const domains = parseStringList(rule.blocked_domains);
            const quota = asNumber(rule.daily_quota_minutes, 0);

            return (
              <article key={ruleId} class="ty-schedule-card" data-schedule-id={ruleId}>
                <div class="ty-device-card__head">
                  <div class="ty-row" style={{ gap: '8px', minWidth: 0 }}>
                    <IconClock size={16} />
                    <div style={{ minWidth: 0 }}>
                      <strong style={{ fontSize: '14px' }}>{entityLabel(rule)}</strong>
                      <div class="ty-device-card__meta">
                        <span>
                          {start || end
                            ? `${start || '00:00'} — ${end || '23:59'}`
                            : tr('Круглосуточно (24/7)', 'Always (24/7)')}
                        </span>
                        <span>· {formatDaysDisplay(rule.days)}</span>
                      </div>
                    </div>
                  </div>
                  <Switch
                    checked={enabled}
                    onChange={(next) => void handleToggle(rule, next)}
                  />
                </div>

                <div class="ty-row" style={{ flexWrap: 'wrap', gap: '4px' }}>
                  <span
                    class={`badge ${
                      !enabled
                        ? ''
                        : activeNow
                          ? action === 'allow'
                            ? 'badge-ok'
                            : 'badge-warn'
                          : ''
                    }`}
                  >
                    {!enabled
                      ? tr('Отключено', 'Disabled')
                      : activeNow
                        ? action === 'allow'
                          ? tr('Активно (разрешено)', 'Active (Allowed)')
                          : tr('Активно (ограничение)', 'Active (Restricting)')
                        : tr('Ожидание', 'Pending')}
                  </span>
                  <span class="badge">
                    {target === 'all'
                      ? tr('Весь интернет', 'All internet')
                      : target === 'sections'
                        ? tr('Секции', 'Sections')
                        : `${tr('Домены', 'Domains')} (${domains.length})`}
                  </span>
                  {quota > 0 && (
                    <span class="badge ty-tabnum">
                      {quota} {tr('мин/день', 'min/day')}
                    </span>
                  )}
                </div>

                {(profRefs.length > 0 || devIps.length > 0) && (
                  <div class="ty-row" style={{ flexWrap: 'wrap', gap: '4px' }}>
                    {profRefs.map((pid) => (
                      <span key={pid} class="badge">
                        {profileNameMap.get(pid) ?? pid}
                      </span>
                    ))}
                    {devIps.map((ip) => (
                      <span key={ip} class="badge mono">
                        {ip}
                      </span>
                    ))}
                  </div>
                )}

                <div class="ty-row" style={{ gap: '6px', marginTop: 'auto' }}>
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => openScheduleModal(rule)}
                  >
                    <IconEdit size={13} />
                    <span>{tr('Изменить', 'Edit')}</span>
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm btn-danger"
                    onClick={() => void handleDelete(rule)}
                  >
                    <IconTrash size={13} />
                    <span>{tr('Удалить', 'Delete')}</span>
                  </button>
                </div>
              </article>
            );
          })}
        </div>
      )}
    </section>
  );
}
