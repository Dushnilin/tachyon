import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import {
  IconCpu,
  IconGamepad,
  IconLock,
  IconSettings,
  IconShield,
  IconTrash,
  IconUsers,
} from '../../components/Icons';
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
import { ProfileModal } from './ProfileModal';
import { buildLanDeviceMultiSelectChoices, useLanDevices } from './lanDeviceChoices';
import { buildDeviceNameMap, mergeLanDevices, readClientsEntities } from './types';

function renderProfileAvatar(avatar: string) {
  switch (avatar) {
    case 'gamer':
      return <IconGamepad size={16} />;
    case 'strict':
      return <IconLock size={16} />;
    case 'iot':
      return <IconCpu size={16} />;
    case 'toddler':
    case 'child':
    case 'teen':
    case 'phone':
    case 'laptop':
      return (
        <svg width={16} height={16} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          {avatar === 'phone' ? (
            <><rect x="7" y="2" width="10" height="20" rx="2" /><line x1="12" y1="18" x2="12.01" y2="18" /></>
          ) : avatar === 'laptop' ? (
            <><rect x="3" y="4" width="18" height="12" rx="2" /><line x1="2" y1="20" x2="22" y2="20" /></>
          ) : (
            <><circle cx="12" cy="8" r="4" /><path d="M6 20c0-3.3 2.7-6 6-6s6 2.7 6 6" /></>
          )}
        </svg>
      );
    default:
      return <IconUsers size={16} />;
  }
}

export default function ProfilesView(_props: ScreenProps) {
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

  const { ordered: orderedProfiles, moveBy, moveTo } = useSavedOrder(
    'tachyon_profiles_order_v1',
    entities.profiles,
    entityId,
  );

  const filteredProfiles = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return orderedProfiles;
    return orderedProfiles.filter((p) => {
      const label = entityLabel(p).toLowerCase();
      const devs = parseStringList(p.device_ips ?? p.device_ip).join(' ').toLowerCase();
      return label.includes(q) || devs.includes(q);
    });
  }, [orderedProfiles, search]);

  const activeProfiles = filteredProfiles.filter((p) => asBool(p.enabled, true));
  const disabledProfiles = filteredProfiles.filter((p) => !asBool(p.enabled, true));
  const activeCount = entities.profiles.filter((p) => asBool(p.enabled, true)).length;

  const openProfileModal = (initial?: JsonRecord | null) => {
    const id = openModal({
      title: initial
        ? tr('Редактирование профиля', 'Edit Profile')
        : tr('Новый семейный профиль', 'New Family Profile'),
      size: 'lg',
      content: (
        <ProfileModal
          initial={initial}
          deviceChoices={deviceChoices}
          onRefreshDevices={() => void refreshLan(false)}
          onClose={() => closeModal(id)}
          onSaved={() => void refreshStoreSnapshot().catch(() => null)}
        />
      ),
    });
  };

  const handleToggle = async (profile: JsonRecord, next: boolean) => {
    try {
      await endpoints.profiles.save({ ...profile, id: entityId(profile), enabled: next });
      await refreshStoreSnapshot().catch(() => null);
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Не удалось обновить профиль', 'Failed to update profile'), 'error');
    }
  };

  const handleQuotaAction = async (profId: string, action: 'add30' | 'pause' | 'resume' | 'reset') => {
    try {
      await endpoints.profiles.quota({ id: profId, action });
      await refreshStoreSnapshot().catch(() => null);
      showToast(tr('Квота профиля обновлена', 'Profile quota updated'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка обновления квоты', 'Failed to update quota'), 'error');
    }
  };

  const handleDelete = async (profile: JsonRecord) => {
    const profId = entityId(profile);
    const ok = await confirmDialog({
      title: tr('Удалить профиль', 'Delete profile'),
      message: tr(`Удалить семейный профиль «${entityLabel(profile)}»?`, `Delete family profile "${entityLabel(profile)}"?`),
      confirmLabel: tr('Удалить', 'Delete'),
      danger: true,
    });
    if (!ok) return;
    try {
      await endpoints.profiles.delete(profId);
      await refreshStoreSnapshot().catch(() => null);
      showToast(tr('Профиль удалён', 'Profile deleted'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка удаления', 'Delete failed'), 'error');
    }
  };

  const nowSec = Math.floor(Date.now() / 1000);

  const renderProfileCard = (prof: JsonRecord, idx: number, total: number) => {
    const profId = entityId(prof);
    const enabled = asBool(prof.enabled, true);
    const avatar = asString(prof.avatar, 'child').toLowerCase();
    const devices = parseStringList(prof.device_ips ?? prof.device_ip);
    const quota = asNumber(prof.daily_quota_minutes, 0);
    const used = asNumber(prof.used_minutes_today, 0);
    const pausedUntil = asNumber(prof.paused_until_unix, 0);
    const isPaused = pausedUntil > nowSec;
    const safeSearch = asBool(prof.safe_search, false);
    const blockDoh = asBool(prof.block_doh, false);
    const domains = parseStringList(prof.blocked_domains);
    const notify = asBool(prof.notify, false);
    const quotaPct = quota > 0 ? Math.min(100, Math.round((used / quota) * 100)) : 0;

    return (
      <article
        key={profId}
        draggable
        class={`tachyon-studio-card${enabled ? '' : ' is-disabled'}${dragOverId === profId ? ' is-drag-over' : ''}`}
        data-profile-id={profId}
        data-profile-avatar={avatar}
        onDragStart={() => setDragId(profId)}
        onDragOver={(ev) => { ev.preventDefault(); setDragOverId(profId); }}
        onDragLeave={() => { if (dragOverId === profId) setDragOverId(null); }}
        onDrop={(ev) => {
          ev.preventDefault();
          setDragOverId(null);
          if (dragId && dragId !== profId) moveTo(dragId, profId);
          setDragId(null);
        }}
      >
        <div class="tachyon-studio-card__head">
          <div class="tachyon-studio-card__identity">
            <StudioOrderControls id={profId} index={idx} total={total} onMove={(dir) => moveBy(profId, dir)} />
            <span class="tachyon-studio-card__icon">
              {renderProfileAvatar(avatar)}
            </span>
            <div class="tachyon-studio-card__title-wrap">
              <div class="tachyon-studio-card__title-row">
                <span class="tachyon-studio-card__title">{entityLabel(prof)}</span>
                {safeSearch && (
                  <span class="tachyon-studio-badge ty-badge-safesearch">
                    <IconShield size={10} /> SafeSearch
                  </span>
                )}
                {blockDoh && (
                  <span class="tachyon-studio-badge ty-badge-doh">
                    <IconLock size={10} /> Anti-Bypass (DoH)
                  </span>
                )}
                {domains.length > 0 && (
                  <span class="tachyon-studio-badge tachyon-studio-badge--block">
                    {domains.length} {tr('сайтов', 'sites')}
                  </span>
                )}
                {notify && (
                  <span class="tachyon-studio-badge ty-badge-tg">Telegram</span>
                )}
                {isPaused && (
                  <span class="tachyon-studio-badge tachyon-studio-badge--warning">
                    {tr('На паузе', 'Paused')}
                  </span>
                )}
              </div>
              <div class="tachyon-studio-card__sid tabnum">
                {quota > 0
                  ? `${tr('Квота:', 'Quota:')} ${used} / ${quota} ${tr('мин', 'min')}`
                  : tr('Без лимита времени', 'Unlimited time')}
                {` • ${devices.length} ${tr('устр.', 'dev.')}`}
              </div>
            </div>
          </div>
          <div class="tachyon-studio-card__head-right">
            <Switch checked={enabled} onChange={(next) => void handleToggle(prof, next)} />
          </div>
        </div>

        <div class="tachyon-studio-card__pipeline">
          {quota > 0 && (
            <div style={{ width: '100%', height: '5px', borderRadius: '4px', background: 'rgba(148,163,184,0.18)', overflow: 'hidden' }}>
              <div style={{ width: `${quotaPct}%`, height: '100%', background: quotaPct >= 100 ? 'var(--danger)' : 'var(--accent)' }} />
            </div>
          )}
          <div class="tachyon-studio-card__chips">
            {devices.length > 0 ? (
              devices.map((dev) => {
                const resolved = deviceNameMap.get(dev) ?? deviceNameMap.get(dev.toUpperCase());
                return (
                  <span key={dev} class="tachyon-studio-chip tachyon-studio-chip--cond mono">
                    {resolved ? `${resolved} (${dev})` : dev}
                  </span>
                );
              })
            ) : (
              <span class="tachyon-studio-chip tachyon-studio-chip--muted">
                {tr('Устройства не назначены', 'No devices assigned')}
              </span>
            )}
          </div>
        </div>

        <div class="tachyon-studio-card__footer">
          <button type="button" class="tachyon-studio-action-btn" onClick={() => void handleQuotaAction(profId, 'add30')}>
            {tr('+30 мин', '+30 min')}
          </button>
          <button type="button" class="tachyon-studio-action-btn" onClick={() => void handleQuotaAction(profId, isPaused ? 'resume' : 'pause')}>
            {isPaused ? tr('Возобновить', 'Resume') : tr('Пауза 1 ч', 'Pause 1h')}
          </button>
          {used > 0 && (
            <button type="button" class="tachyon-studio-action-btn" onClick={() => void handleQuotaAction(profId, 'reset')}>
              {tr('Сброс', 'Reset')}
            </button>
          )}
          <button type="button" class="tachyon-studio-action-btn tachyon-studio-action-btn--primary" onClick={() => openProfileModal(prof)}>
            <IconSettings size={13} />
            <span>{tr('Изменить', 'Edit')}</span>
          </button>
          <button type="button" class="tachyon-studio-action-btn tachyon-studio-action-btn--danger" aria-label={tr('Удалить', 'Delete')} onClick={() => void handleDelete(prof)}>
            <IconTrash size={13} />
          </button>
        </div>
      </article>
    );
  };

  const bodyClass =
    viewMode === 'cards' ? 'tachyon-studio-body--cards' : 'tachyon-studio-body--pipeline';

  return (
    <section class="tachyon-studio-deck" data-screen="profiles" data-view-mode={viewMode}>
      <StudioDeckHeader
        kicker={tr('СЕМЕЙНЫЕ ПОЛИТИКИ', 'FAMILY POLICIES')}
        title={tr('Настройки семейных профилей', 'Family profiles settings')}
        panelTitle={tr('Семейные профили', 'Family Profiles')}
        subtitle={tr('Квоты, SafeSearch, DoH и фильтры по группам устройств.', 'Quotas, SafeSearch, DoH and filters per device group.')}
        activeCount={activeCount}
        totalCount={entities.profiles.length}
        viewMode={viewMode}
        onViewModeChange={setViewMode}
        search={search}
        onSearchChange={setSearch}
        searchPlaceholder={tr('Поиск по названию, IP или MAC…', 'Search by name, IP or MAC…')}
        addLabel={tr('Добавить профиль', 'Add profile')}
        onAdd={() => openProfileModal(null)}
      >
        {filteredProfiles.length === 0 ? (
          <div class="ty-muted" style={{ textAlign: 'center', padding: '20px' }}>
            {tr('Профили не настроены', 'No profiles yet')}
          </div>
        ) : (
          <>
            {activeProfiles.length > 0 && (
              <div class={bodyClass}>
                {activeProfiles.map((p, i) => renderProfileCard(p, i, activeProfiles.length))}
              </div>
            )}
            <StudioDisabledTray count={disabledProfiles.length} forcedOpen={activeProfiles.length === 0}>
              <div class={bodyClass}>
                {disabledProfiles.map((p, i) => renderProfileCard(p, i, disabledProfiles.length))}
              </div>
            </StudioDisabledTray>
          </>
        )}
      </StudioDeckHeader>
    </section>
  );
}
