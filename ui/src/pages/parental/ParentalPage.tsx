import { useCallback, useEffect, useState } from 'preact/hooks';
import {
  deleteProfile,
  deleteSchedule,
  getStore,
  profileQuotaAction,
  saveGuestMode,
  saveProfile,
  saveSchedule,
} from '../../api/client';
import type {
  GuestModeConfig,
  ParentalProfile,
  ScheduleRule,
} from '../../api/types';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Input, Select, Tabs, Toggle } from '../../components/Controls';
import { Modal } from '../../components/Modal';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import { maskPrivateText } from '../../state/privacy';
import styles from '../sections/SectionsPage.module.css';

function splitLines(raw: string): string[] {
  return raw
    .split(/\r?\n|,/)
    .map((s) => s.trim())
    .filter(Boolean);
}

const DEFAULT_GUEST: GuestModeConfig = {
  enabled: false,
  mode: 'selected',
  guest_devices: [],
  trusted_devices: [],
  isolate_lan: true,
  block_router_admin: true,
  allow_proxy: true,
  daily_time_limit: 0,
  bandwidth_limit_mbps: 0,
  start_time: '',
  end_time: '',
};

export function ParentalPage() {
  const [tab, setTab] = useState('profiles');
  const [profiles, setProfiles] = useState<ParentalProfile[]>([]);
  const [schedules, setSchedules] = useState<ScheduleRule[]>([]);
  const [guest, setGuest] = useState<GuestModeConfig>(DEFAULT_GUEST);
  const [guestDevicesText, setGuestDevicesText] = useState('');
  const [loading, setLoading] = useState(true);

  const [profModalOpen, setProfModalOpen] = useState(false);
  const [editingProf, setEditingProf] = useState<ParentalProfile | null>(null);
  const [profLabel, setProfLabel] = useState('');
  const [profEnabled, setProfEnabled] = useState(true);
  const [profDevices, setProfDevices] = useState('');
  const [profQuota, setProfQuota] = useState('0');
  const [profSafeSearch, setProfSafeSearch] = useState(false);
  const [profBlockDoh, setProfBlockDoh] = useState(false);
  const [profDomains, setProfDomains] = useState('');

  const [schedModalOpen, setSchedModalOpen] = useState(false);
  const [editingSched, setEditingSched] = useState<ScheduleRule | null>(null);
  const [schedLabel, setSchedLabel] = useState('');
  const [schedEnabled, setSchedEnabled] = useState(true);
  const [schedAction, setSchedAction] = useState('block');
  const [schedStart, setSchedStart] = useState('22:00');
  const [schedEnd, setSchedEnd] = useState('07:00');
  const [schedDays, setSchedDays] = useState('mon,tue,wed,thu,fri,sat,sun');

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const store = await getStore();
      setProfiles(store.profiles || []);
      setSchedules(store.schedules || []);
      const gm = store.guest_mode || DEFAULT_GUEST;
      setGuest(gm);
      setGuestDevicesText((gm.guest_devices || []).join('\n'));
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const openProfileEditor = (p: ParentalProfile | null) => {
    setEditingProf(p);
    setProfLabel(p?.label || '');
    setProfEnabled(p ? p.enabled !== false : true);
    setProfDevices((p?.device_ips || []).join('\n'));
    setProfQuota(String(p?.daily_quota_minutes ?? 0));
    setProfSafeSearch(Boolean(p?.safe_search));
    setProfBlockDoh(Boolean(p?.block_doh));
    setProfDomains((p?.blocked_domains || []).join('\n'));
    setProfModalOpen(true);
  };

  const handleSaveProfile = async () => {
    if (!profLabel.trim()) {
      pushToast(t('sections.errNameRequired'), 'err');
      return;
    }
    try {
      await saveProfile({
        ...(editingProf || {}),
        id: editingProf?.id || `prof_${Date.now().toString(36)}`,
        label: profLabel.trim(),
        enabled: profEnabled,
        device_ips: splitLines(profDevices),
        daily_quota_minutes: Math.max(0, Number.parseInt(profQuota, 10) || 0),
        safe_search: profSafeSearch,
        block_doh: profBlockDoh,
        blocked_domains: splitLines(profDomains),
      });
      pushToast(t('settings.saved'), 'ok');
      setProfModalOpen(false);
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  const openScheduleEditor = (s: ScheduleRule | null) => {
    setEditingSched(s);
    setSchedLabel(s?.label || '');
    setSchedEnabled(s ? s.enabled !== false : true);
    setSchedAction(s?.action || 'block');
    setSchedStart(s?.start_time || '22:00');
    setSchedEnd(s?.end_time || '07:00');
    setSchedDays((s?.days || ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun']).join(','));
    setSchedModalOpen(true);
  };

  const handleSaveSchedule = async () => {
    if (!schedLabel.trim()) {
      pushToast(t('sections.errNameRequired'), 'err');
      return;
    }
    try {
      await saveSchedule({
        ...(editingSched || {}),
        id: editingSched?.id || `sched_${Date.now().toString(36)}`,
        label: schedLabel.trim(),
        enabled: schedEnabled,
        action: schedAction,
        start_time: schedStart.trim(),
        end_time: schedEnd.trim(),
        days: splitLines(schedDays),
      });
      pushToast(t('settings.saved'), 'ok');
      setSchedModalOpen(false);
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  const handleSaveGuest = async () => {
    try {
      await saveGuestMode({
        ...guest,
        guest_devices: splitLines(guestDevicesText),
      });
      pushToast(t('settings.saved'), 'ok');
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  const nowUnix = Math.floor(Date.now() / 1000);

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.parental')}</h1>
        {tab === 'profiles' && (
          <Button variant="primary" onClick={() => openProfileEditor(null)}>
            + {t('parental.addProfile')}
          </Button>
        )}
        {tab === 'schedules' && (
          <Button variant="primary" onClick={() => openScheduleEditor(null)}>
            + {t('parental.addSchedule')}
          </Button>
        )}
      </div>

      <Tabs
        activeId={tab}
        onSelect={setTab}
        items={[
          { id: 'profiles', label: t('parental.tabProfiles') },
          { id: 'schedules', label: t('parental.tabSchedules') },
          { id: 'guest', label: t('parental.tabGuest') },
        ]}
      />

      {tab === 'profiles' && (
        <Card>
          {loading && profiles.length === 0 ? (
            <p class={styles.muted}>{t('app.loading')}</p>
          ) : profiles.length === 0 ? (
            <p class={styles.muted}>{t('parental.emptyProfiles')}</p>
          ) : (
            <div class={styles.tableWrap}>
              <table class={styles.table}>
                <thead>
                  <tr>
                    <th>{t('common.status')}</th>
                    <th>{t('sections.name')}</th>
                    <th>{t('nav.devices')}</th>
                    <th>{t('parental.quota')}</th>
                    <th>{t('common.actions')}</th>
                  </tr>
                </thead>
                <tbody>
                  {profiles.map((p) => {
                    const paused = (p.paused_until_unix || 0) > nowUnix;
                    return (
                      <tr key={p.id}>
                        <td>
                          <Badge tone={paused ? 'warn' : p.enabled ? 'ok' : 'neutral'}>
                            {paused
                              ? t('parental.paused')
                              : p.enabled
                                ? t('common.on')
                                : t('common.off')}
                          </Badge>
                        </td>
                        <td>{p.label || p.id}</td>
                        <td>
                          {(p.device_ips || [])
                            .map((ip) => maskPrivateText(ip))
                            .join(', ') || '-'}
                        </td>
                        <td style={{ fontVariantNumeric: 'tabular-nums' }}>
                          {p.used_minutes_today ?? 0} /{' '}
                          {p.daily_quota_minutes ?? 0} min
                        </td>
                        <td>
                          <div class={styles.rowActions}>
                            <Button
                              size="sm"
                              onClick={() =>
                                void profileQuotaAction(p.id, 'add30').then(load)
                              }
                            >
                              +30m
                            </Button>
                            <Button
                              size="sm"
                              onClick={() =>
                                void profileQuotaAction(
                                  p.id,
                                  paused ? 'resume' : 'pause',
                                ).then(load)
                              }
                            >
                              {paused
                                ? t('parental.resume')
                                : t('parental.pause')}
                            </Button>
                            <Button
                              size="sm"
                              onClick={() =>
                                void profileQuotaAction(p.id, 'reset').then(load)
                              }
                            >
                              {t('parental.reset')}
                            </Button>
                            <Button
                              size="sm"
                              onClick={() => openProfileEditor(p)}
                            >
                              {t('common.edit')}
                            </Button>
                            <Button
                              size="sm"
                              variant="danger"
                              onClick={() =>
                                void deleteProfile(p.id).then(load)
                              }
                            >
                              {t('common.delete')}
                            </Button>
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </Card>
      )}

      {tab === 'schedules' && (
        <Card>
          {loading && schedules.length === 0 ? (
            <p class={styles.muted}>{t('app.loading')}</p>
          ) : schedules.length === 0 ? (
            <p class={styles.muted}>{t('parental.emptySchedules')}</p>
          ) : (
            <div class={styles.tableWrap}>
              <table class={styles.table}>
                <thead>
                  <tr>
                    <th>{t('common.status')}</th>
                    <th>{t('sections.name')}</th>
                    <th>{t('parental.window')}</th>
                    <th>{t('parental.days')}</th>
                    <th>{t('parental.action')}</th>
                    <th>{t('common.actions')}</th>
                  </tr>
                </thead>
                <tbody>
                  {schedules.map((s) => (
                    <tr key={s.id}>
                      <td>
                        <Badge tone={s.enabled ? 'ok' : 'neutral'}>
                          {s.enabled ? t('common.on') : t('common.off')}
                        </Badge>
                      </td>
                      <td>{s.label || s.id}</td>
                      <td style={{ fontVariantNumeric: 'tabular-nums' }}>
                        {s.start_time || '--:--'} - {s.end_time || '--:--'}
                      </td>
                      <td>{(s.days || []).join(', ') || '-'}</td>
                      <td>{s.action || 'block'}</td>
                      <td>
                        <div class={styles.rowActions}>
                          <Button
                            size="sm"
                            onClick={() => openScheduleEditor(s)}
                          >
                            {t('common.edit')}
                          </Button>
                          <Button
                            size="sm"
                            variant="danger"
                            onClick={() =>
                              void deleteSchedule(s.id).then(load)
                            }
                          >
                            {t('common.delete')}
                          </Button>
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </Card>
      )}

      {tab === 'guest' && (
        <Card title={t('parental.tabGuest')}>
          <div class={styles.formGrid}>
            <Toggle
              checked={guest.enabled}
              onChange={(next) => setGuest({ ...guest, enabled: next })}
              label={t('sections.enabled')}
            />
            <label class={styles.field}>
              <span>{t('sections.mode')}</span>
              <Select
                value={guest.mode || 'selected'}
                onChange={(ev) =>
                  setGuest({
                    ...guest,
                    mode: (ev.target as HTMLSelectElement).value,
                  })
                }
              >
                <option value="selected">selected</option>
                <option value="inverted">inverted</option>
              </Select>
            </label>
            <label class={styles.field}>
              <span>{t('parental.guestDevices')}</span>
              <textarea
                class={styles.textarea}
                rows={4}
                value={guestDevicesText}
                onInput={(ev) =>
                  setGuestDevicesText((ev.target as HTMLTextAreaElement).value)
                }
              />
            </label>
            <Toggle
              checked={guest.isolate_lan !== false}
              onChange={(next) => setGuest({ ...guest, isolate_lan: next })}
              label={t('parental.isolateLan')}
            />
            <Toggle
              checked={guest.block_router_admin !== false}
              onChange={(next) =>
                setGuest({ ...guest, block_router_admin: next })
              }
              label={t('parental.blockAdmin')}
            />
            <Toggle
              checked={guest.allow_proxy !== false}
              onChange={(next) => setGuest({ ...guest, allow_proxy: next })}
              label={t('parental.allowProxy')}
            />
            <label class={styles.field}>
              <span>{t('parental.dailyLimitMin')}</span>
              <Input
                type="number"
                value={String(guest.daily_time_limit ?? 0)}
                onInput={(ev) =>
                  setGuest({
                    ...guest,
                    daily_time_limit:
                      Number.parseInt(
                        (ev.target as HTMLInputElement).value,
                        10,
                      ) || 0,
                  })
                }
              />
            </label>
            <label class={styles.field}>
              <span>{t('parental.bandwidthMbps')}</span>
              <Input
                type="number"
                value={String(guest.bandwidth_limit_mbps ?? 0)}
                onInput={(ev) =>
                  setGuest({
                    ...guest,
                    bandwidth_limit_mbps:
                      Number.parseInt(
                        (ev.target as HTMLInputElement).value,
                        10,
                      ) || 0,
                  })
                }
              />
            </label>
            <div class={styles.rowActions}>
              <Button variant="primary" onClick={() => void handleSaveGuest()}>
                {t('app.save')}
              </Button>
            </div>
          </div>
        </Card>
      )}

      <Modal
        open={profModalOpen}
        title={editingProf ? t('common.edit') : t('parental.addProfile')}
        onClose={() => setProfModalOpen(false)}
        footer={
          <>
            <Button onClick={() => setProfModalOpen(false)}>
              {t('app.cancel')}
            </Button>
            <Button variant="primary" onClick={() => void handleSaveProfile()}>
              {t('app.save')}
            </Button>
          </>
        }
      >
        <div class={styles.formGrid}>
          <label class={styles.field}>
            <span>{t('sections.name')}</span>
            <Input
              value={profLabel}
              onInput={(ev) =>
                setProfLabel((ev.target as HTMLInputElement).value)
              }
            />
          </label>
          <label class={styles.field}>
            <span>{t('parental.dailyLimitMin')}</span>
            <Input
              type="number"
              value={profQuota}
              onInput={(ev) =>
                setProfQuota((ev.target as HTMLInputElement).value)
              }
            />
          </label>
          <label class={styles.field}>
            <span>{t('sections.deviceIps')}</span>
            <textarea
              class={styles.textarea}
              rows={3}
              value={profDevices}
              onInput={(ev) =>
                setProfDevices((ev.target as HTMLTextAreaElement).value)
              }
            />
          </label>
          <label class={styles.field}>
            <span>{t('parental.blockedDomains')}</span>
            <textarea
              class={styles.textarea}
              rows={3}
              value={profDomains}
              onInput={(ev) =>
                setProfDomains((ev.target as HTMLTextAreaElement).value)
              }
            />
          </label>
          <Toggle
            checked={profSafeSearch}
            onChange={setProfSafeSearch}
            label={t('parental.safeSearch')}
          />
          <Toggle
            checked={profBlockDoh}
            onChange={setProfBlockDoh}
            label={t('parental.blockDoh')}
          />
          <Toggle
            checked={profEnabled}
            onChange={setProfEnabled}
            label={t('sections.enabled')}
          />
        </div>
      </Modal>

      <Modal
        open={schedModalOpen}
        title={editingSched ? t('common.edit') : t('parental.addSchedule')}
        onClose={() => setSchedModalOpen(false)}
        footer={
          <>
            <Button onClick={() => setSchedModalOpen(false)}>
              {t('app.cancel')}
            </Button>
            <Button variant="primary" onClick={() => void handleSaveSchedule()}>
              {t('app.save')}
            </Button>
          </>
        }
      >
        <div class={styles.formGrid}>
          <label class={styles.field}>
            <span>{t('sections.name')}</span>
            <Input
              value={schedLabel}
              onInput={(ev) =>
                setSchedLabel((ev.target as HTMLInputElement).value)
              }
            />
          </label>
          <label class={styles.field}>
            <span>{t('parental.action')}</span>
            <Select
              value={schedAction}
              onChange={(ev) =>
                setSchedAction((ev.target as HTMLSelectElement).value)
              }
            >
              <option value="block">block</option>
              <option value="direct">direct</option>
              <option value="pause">pause</option>
            </Select>
          </label>
          <label class={styles.field}>
            <span>{t('parental.startTime')}</span>
            <Input
              type="time"
              value={schedStart}
              onInput={(ev) =>
                setSchedStart((ev.target as HTMLInputElement).value)
              }
            />
          </label>
          <label class={styles.field}>
            <span>{t('parental.endTime')}</span>
            <Input
              type="time"
              value={schedEnd}
              onInput={(ev) =>
                setSchedEnd((ev.target as HTMLInputElement).value)
              }
            />
          </label>
          <label class={styles.field}>
            <span>{t('parental.days')}</span>
            <Input
              value={schedDays}
              onInput={(ev) =>
                setSchedDays((ev.target as HTMLInputElement).value)
              }
            />
          </label>
          <Toggle
            checked={schedEnabled}
            onChange={setSchedEnabled}
            label={t('sections.enabled')}
          />
        </div>
      </Modal>
    </div>
  );
}
