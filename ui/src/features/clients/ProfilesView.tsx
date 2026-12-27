import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import {
  IconEdit,
  IconLock,
  IconPlus,
  IconSearch,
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
import { asBool, asNumber, asRecord, asString } from '../dashboard/helpers';
import '../../styles/clients.css';
import { entityId, entityLabel, parseStringList, refreshStoreSnapshot } from '../routes/types';
import { LocalDevicesView } from './LocalDevicesView';
import { ProfileModal } from './ProfileModal';
import { buildDeviceChoices, readClientsEntities } from './types';

type ProfilesTab = 'profiles' | 'devices';

export default function ProfilesView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const [tab, setTab] = useState<ProfilesTab>('profiles');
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

  const filteredProfiles = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return entities.profiles;
    return entities.profiles.filter((p) => {
      const label = entityLabel(p).toLowerCase();
      const devs = parseStringList(p.device_ips ?? p.device_ip).join(' ').toLowerCase();
      return label.includes(q) || devs.includes(q);
    });
  }, [entities.profiles, search]);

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
      showToast(
        err instanceof Error ? err.message : tr('Не удалось обновить профиль', 'Failed to update profile'),
        'error',
      );
    }
  };

  const handleQuotaAction = async (
    profId: string,
    action: 'add30' | 'pause' | 'resume' | 'reset',
  ) => {
    try {
      await endpoints.profiles.quota({ id: profId, action });
      await refreshStoreSnapshot().catch(() => null);
      showToast(tr('Квота профиля обновлена', 'Profile quota updated'), 'success');
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка обновления квоты', 'Failed to update quota'),
        'error',
      );
    }
  };

  const handleDelete = async (profile: JsonRecord) => {
    const profId = entityId(profile);
    const ok = await confirmDialog({
      title: tr('Удалить профиль', 'Delete profile'),
      message: tr(
        `Удалить семейный профиль «${entityLabel(profile)}»?`,
        `Delete family profile "${entityLabel(profile)}"?`,
      ),
      confirmLabel: tr('Удалить', 'Delete'),
      danger: true,
    });
    if (!ok) return;
    try {
      await endpoints.profiles.delete(profId);
      await refreshStoreSnapshot().catch(() => null);
      showToast(tr('Профиль удалён', 'Profile deleted'), 'success');
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка удаления', 'Delete failed'),
        'error',
      );
    }
  };

  const nowSec = Math.floor(Date.now() / 1000);

  return (
    <section class="ty-stack" data-screen="profiles">
      <div class="card ty-stack">
        <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
          <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
            <button
              type="button"
              class={`btn btn-sm ${tab === 'profiles' ? 'btn-primary' : ''}`}
              onClick={() => setTab('profiles')}
            >
              {tr('Семейные профили', 'Family Profiles')} ({entities.profiles.length})
            </button>
            <button
              type="button"
              class={`btn btn-sm ${tab === 'devices' ? 'btn-primary' : ''}`}
              onClick={() => setTab('devices')}
            >
              {tr('Устройства LAN', 'LAN Devices')}
            </button>
          </div>

          {tab === 'profiles' && (
            <button
              type="button"
              class="btn btn-primary btn-sm"
              onClick={() => openProfileModal(null)}
            >
              <IconPlus size={14} />
              <span>{tr('Добавить профиль', 'Add profile')}</span>
            </button>
          )}
        </div>

        {tab === 'profiles' && (
          <div class="ty-row" style={{ gap: '8px' }}>
            <IconSearch size={14} />
            <input
              type="search"
              class="ty-input"
              value={search}
              placeholder={tr('Поиск по названию, IP или MAC...', 'Search by name, IP or MAC...')}
              onInput={(ev) => setSearch((ev.currentTarget as HTMLInputElement).value)}
            />
          </div>
        )}
      </div>

      {tab === 'devices' ? (
        <LocalDevicesView navKey="profile" />
      ) : filteredProfiles.length === 0 ? (
        <div class="card ty-muted" style={{ textAlign: 'center', padding: '24px' }}>
          {tr('Семейные профили ещё не настроены', 'No family profiles configured yet')}
        </div>
      ) : (
        <div class="ty-clients-grid">
          {filteredProfiles.map((prof) => {
            const profId = entityId(prof);
            const enabled = asBool(prof.enabled, true);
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
              <article key={profId} class="ty-profile-card" data-profile-id={profId}>
                <div class="ty-device-card__head">
                  <div class="ty-row" style={{ gap: '8px', minWidth: 0 }}>
                    <IconUsers size={16} />
                    <div style={{ minWidth: 0 }}>
                      <strong style={{ fontSize: '14px' }}>{entityLabel(prof)}</strong>
                      <div class="ty-muted" style={{ fontSize: '11.5px' }}>
                        {asString(prof.avatar, 'child')} · {devices.length}{' '}
                        {tr('устр.', 'dev.')}
                      </div>
                    </div>
                  </div>
                  <Switch
                    checked={enabled}
                    onChange={(next) => void handleToggle(prof, next)}
                  />
                </div>

                {devices.length > 0 && (
                  <div class="ty-row" style={{ flexWrap: 'wrap', gap: '4px' }}>
                    {devices.map((dev) => (
                      <span key={dev} class="badge mono" style={{ fontSize: '11px' }}>
                        {dev}
                      </span>
                    ))}
                  </div>
                )}

                <div class="ty-stack" style={{ gap: '4px' }}>
                  <div class="ty-device-card__meta" style={{ justifyContent: 'space-between' }}>
                    <span>{tr('Дневная квота', 'Daily quota')}</span>
                    <strong class="ty-tabnum">
                      {quota > 0
                        ? `${used} / ${quota} ${tr('мин', 'min')}`
                        : tr('Без лимита', 'Unlimited')}
                    </strong>
                  </div>
                  {quota > 0 && (
                    <div
                      style={{
                        height: '6px',
                        borderRadius: '4px',
                        background: 'var(--surface-2, rgba(128,128,128,0.2))',
                        overflow: 'hidden',
                      }}
                    >
                      <div
                        style={{
                          width: `${quotaPct}%`,
                          height: '100%',
                          background: quotaPct >= 100 ? 'var(--danger, #e53e3e)' : 'var(--accent)',
                        }}
                      />
                    </div>
                  )}
                </div>

                <div class="ty-row" style={{ flexWrap: 'wrap', gap: '4px' }}>
                  {safeSearch && (
                    <span class="badge badge-ok" style={{ display: 'inline-flex', gap: '3px' }}>
                      <IconShield size={11} />
                      SafeSearch
                    </span>
                  )}
                  {blockDoh && (
                    <span class="badge" style={{ display: 'inline-flex', gap: '3px' }}>
                      <IconLock size={11} />
                      DoH/DoT
                    </span>
                  )}
                  {domains.length > 0 && (
                    <span class="badge">
                      {domains.length} {tr('доменов', 'domains')}
                    </span>
                  )}
                  {notify && <span class="badge">Telegram</span>}
                  {isPaused && <span class="badge badge-warn">{tr('На паузе', 'Paused')}</span>}
                </div>

                <div class="ty-row" style={{ flexWrap: 'wrap', gap: '4px' }}>
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => void handleQuotaAction(profId, 'add30')}
                  >
                    {tr('+30 мин', '+30 min')}
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() =>
                      void handleQuotaAction(profId, isPaused ? 'resume' : 'pause')
                    }
                  >
                    {isPaused ? tr('Возобновить', 'Resume') : tr('Пауза 1 ч', 'Pause 1h')}
                  </button>
                  {used > 0 && (
                    <button
                      type="button"
                      class="btn btn-sm"
                      onClick={() => void handleQuotaAction(profId, 'reset')}
                    >
                      {tr('Сброс', 'Reset')}
                    </button>
                  )}
                </div>

                <div class="ty-row" style={{ gap: '6px', marginTop: 'auto' }}>
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => openProfileModal(prof)}
                  >
                    <IconEdit size={13} />
                    <span>{tr('Изменить', 'Edit')}</span>
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm btn-danger"
                    onClick={() => void handleDelete(prof)}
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
