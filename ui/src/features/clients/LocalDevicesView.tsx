import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { IconEdit, IconQrCode, IconRefresh, IconSearch, IconZap } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asRecord, asString } from '../dashboard/helpers';
import '../../styles/clients.css';
import { refreshStoreSnapshot } from '../routes/types';
import { DeviceEnrollModal } from './DeviceEnrollModal';
import {
  getBoostDurationOptions,
  getQosProfileOptions,
  mergeLanDevices,
  type MergedLanDevice,
} from './types';

function DeviceMetaModal({
  device,
  onClose,
  onSaved,
}: {
  device: MergedLanDevice;
  onClose: () => void;
  onSaved: () => void;
}) {
  const [customName, setCustomName] = useState(device.customName);
  const [note, setNote] = useState(device.note);
  const [staticLease, setStaticLease] = useState(device.staticLease);
  const [saving, setSaving] = useState(false);

  const handleSave = async () => {
    setSaving(true);
    try {
      await endpoints.devices.meta({
        ip: device.ip,
        mac: device.mac,
        custom_name: customName.trim(),
        note: note.trim(),
        static_lease: staticLease,
      });
      showToast(tr('Параметры устройства сохранены', 'Device details saved'), 'success');
      onSaved();
      onClose();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка сохранения', 'Save failed'),
        'error',
      );
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="ty-stack">
      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-dev-custom-name">
          {tr('Пользовательское имя', 'Custom name')}
        </label>
        <div class="ty-form-row__control">
          <input
            id="ty-dev-custom-name"
            type="text"
            class="ty-input"
            value={customName}
            placeholder={device.hostname || device.ip}
            onInput={(ev) => setCustomName((ev.currentTarget as HTMLInputElement).value)}
          />
        </div>
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-dev-note">
          {tr('Заметка', 'Note')}
        </label>
        <div class="ty-form-row__control">
          <textarea
            id="ty-dev-note"
            class="ty-textarea"
            rows={2}
            value={note}
            onInput={(ev) => setNote((ev.currentTarget as HTMLTextAreaElement).value)}
          />
        </div>
      </div>

      <div class="ty-form-row ty-form-row--switch">
        <label class="ty-form-row__label" for="ty-dev-static-lease">
          {tr('Статическая аренда DHCP', 'Static DHCP lease')}
        </label>
        <div class="ty-form-row__control">
          <Switch
            id="ty-dev-static-lease"
            checked={staticLease}
            onChange={(next) => setStaticLease(next)}
          />
        </div>
      </div>

      <ModalActions>
        <button type="button" class="btn" onClick={onClose}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button type="button" class="btn btn-primary" disabled={saving} onClick={() => void handleSave()}>
          {tr('Сохранить', 'Save')}
        </button>
      </ModalActions>
    </div>
  );
}

export function LocalDevicesView(_props: Partial<ScreenProps>) {
  const store = useAppSelector((s) => s.store);
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const [netPayload, setNetPayload] = useState<JsonRecord | null>(null);
  const [qosPayload, setQosPayload] = useState<JsonRecord | null>(null);
  const [loading, setLoading] = useState(false);
  const [search, setSearch] = useState('');
  const [limitDrafts, setLimitDrafts] = useState<Record<string, { down: string; up: string }>>({});
  const [boostDurations, setBoostDurations] = useState<Record<string, string>>({});

  const liveLanDevices = asRecord(bootstrap?.live).lan_devices;

  const loadData = async () => {
    setLoading(true);
    try {
      const [netRes, qosRes] = await Promise.all([
        endpoints.devices.networkInterfaces().catch(() => null),
        endpoints.devices.qos().catch((err) => {
          showToast(
            err instanceof Error
              ? err.message
              : tr('Не удалось загрузить настройки QoS', 'Failed to load QoS settings'),
            'error',
          );
          return null;
        }),
      ]);
      setNetPayload(netRes);
      setQosPayload(qosRes);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void loadData();
  }, []);

  const devices = useMemo(
    () => mergeLanDevices(netPayload, qosPayload, store, liveLanDevices),
    [netPayload, qosPayload, store, liveLanDevices],
  );

  const sections = useMemo(() => {
    const raw = (store?.sections ?? []) as JsonRecord[];
    return raw.filter((s) => Boolean(s) && typeof s === 'object');
  }, [store?.sections]);

  const filteredDevices = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return devices;
    return devices.filter(
      (d) =>
        d.name.toLowerCase().includes(q) ||
        d.ip.toLowerCase().includes(q) ||
        d.mac.toLowerCase().includes(q) ||
        d.hostname.toLowerCase().includes(q),
    );
  }, [devices, search]);

  const qosOptions = useMemo(() => getQosProfileOptions(), []);
  const boostOptions = useMemo(() => getBoostDurationOptions(), []);

  const getLimitDraft = (dev: MergedLanDevice) => {
    const existing = limitDrafts[dev.ip];
    if (existing) return existing;
    return {
      down: dev.limitDownBps > 0 ? String(Math.round(dev.limitDownBps / 125_000)) : '0',
      up: dev.limitUpBps > 0 ? String(Math.round(dev.limitUpBps / 125_000)) : '0',
    };
  };

  const handleAssignSection = async (ip: string, sectionId: string) => {
    try {
      await endpoints.devices.assign({
        ip,
        target_type: 'section',
        target_id: sectionId,
      });
      await refreshStoreSnapshot().catch(() => null);
      showToast(tr('Маршрут устройства обновлён', 'Device route updated'), 'success');
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Не удалось назначить секцию', 'Failed to assign section'),
        'error',
      );
    }
  };

  const handleApplyLimit = async (dev: MergedLanDevice) => {
    const draft = getLimitDraft(dev);
    const downMbps = Math.max(0, Math.floor(Number(draft.down) || 0));
    const upMbps = Math.max(0, Math.floor(Number(draft.up) || 0));
    try {
      await endpoints.devices.limit({
        ip: dev.ip,
        download_mbps: downMbps,
        upload_mbps: upMbps,
        limit_down_bps: downMbps * 125_000,
        limit_up_bps: upMbps * 125_000,
      });
      await refreshStoreSnapshot().catch(() => null);
      showToast(tr('Лимит скорости применён', 'Bandwidth limit applied'), 'success');
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка установки лимита', 'Failed to set limit'),
        'error',
      );
    }
  };

  const handleQosChange = async (dev: MergedLanDevice, profile: string) => {
    const dur = profile === 'boost' ? Number(boostDurations[dev.ip] ?? 30) : 0;
    try {
      await endpoints.devices.saveQos({
        ip: dev.ip,
        profile,
        duration_minutes: dur,
      });
      await loadData();
      showToast(tr('Профиль QoS обновлён', 'QoS profile updated'), 'success');
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка QoS', 'QoS update failed'),
        'error',
      );
    }
  };

  const handleWol = async (dev: MergedLanDevice) => {
    if (!dev.mac) {
      showToast(tr('У устройства не указан MAC-адрес', 'Device has no MAC address'), 'warn');
      return;
    }
    try {
      await endpoints.devices.wol({ mac: dev.mac, interface: 'br-lan' });
      showToast(tr('Пакет Wake-on-LAN отправлен', 'Wake-on-LAN packet sent'), 'success');
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка Wake-on-LAN', 'Wake-on-LAN failed'),
        'error',
      );
    }
  };

  const openEnrollModal = () => {
    const id = openModal({
      title: tr('Подключить устройство (QR)', 'Enroll Device (QR)'),
      size: 'md',
      content: <DeviceEnrollModal onClose={() => closeModal(id)} />,
    });
  };

  const openMetaModal = (dev: MergedLanDevice) => {
    const id = openModal({
      title: `${dev.name} (${dev.ip})`,
      size: 'sm',
      content: (
        <DeviceMetaModal
          device={dev}
          onClose={() => closeModal(id)}
          onSaved={() => {
            void refreshStoreSnapshot().catch(() => null);
            void loadData();
          }}
        />
      ),
    });
  };

  return (
    <section class="ty-stack" data-screen="local-devices">
      <div class="card ty-stack">
        <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
          <div class="ty-stack" style={{ gap: '2px' }}>
            <div class="card-title" style={{ marginBottom: 0 }}>
              {tr('Локальные устройства', 'Local Devices')}
            </div>
            <div class="ty-muted" style={{ fontSize: '12.5px' }}>
              {tr(
                `Найдено устройств: ${devices.length}`,
                `Detected devices: ${devices.length}`,
              )}
            </div>
          </div>

          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <button type="button" class="btn btn-primary btn-sm" onClick={openEnrollModal}>
              <IconQrCode size={14} />
              <span>{tr('Подключить устройство (QR)', 'Connect device (QR)')}</span>
            </button>
            <button type="button" class="btn btn-sm" disabled={loading} onClick={() => void loadData()}>
              <IconRefresh size={14} />
              <span>{tr('Обновить', 'Refresh')}</span>
            </button>
          </div>
        </div>

        <div class="ty-row" style={{ gap: '8px' }}>
          <IconSearch size={14} />
          <input
            type="search"
            class="ty-input"
            value={search}
            placeholder={tr('Поиск по имени, IP или MAC...', 'Search by name, IP or MAC...')}
            onInput={(ev) => setSearch((ev.currentTarget as HTMLInputElement).value)}
          />
        </div>
      </div>

      {filteredDevices.length === 0 ? (
        <div class="card ty-muted" style={{ textAlign: 'center', padding: '24px' }}>
          {loading
            ? tr('Загрузка списка устройств...', 'Loading devices...')
            : tr('Устройства не найдены', 'No devices found')}
        </div>
      ) : (
        <div class="ty-clients-grid">
          {filteredDevices.map((dev) => {
            const draft = getLimitDraft(dev);
            const boostDur = boostDurations[dev.ip] ?? String(dev.qosBoostDurationMins || 30);
            return (
              <article
                key={dev.ip || dev.mac}
                class="ty-device-card"
                data-device-ip={dev.ip}
              >
                <div class="ty-device-card__head">
                  <div style={{ minWidth: 0 }}>
                    <strong style={{ fontSize: '13.5px' }}>{dev.name}</strong>
                    <div class="ty-device-card__meta mono">
                      {dev.ip && <span>{dev.ip}</span>}
                      {dev.mac && <span>{dev.mac}</span>}
                    </div>
                  </div>
                  <span class={`badge ${dev.online ? 'badge-ok' : ''}`}>
                    {dev.online ? tr('В сети', 'Online') : tr('Не в сети', 'Offline')}
                  </span>
                </div>

                {dev.note && (
                  <div class="ty-muted" style={{ fontSize: '12px' }}>
                    {dev.note}
                  </div>
                )}

                {dev.ip && (
                  <>
                    <div class="ty-form-row" style={{ gap: '4px' }}>
                      <label class="ty-form-row__label" style={{ fontSize: '11.5px' }}>
                        {tr('Секция маршрутизации', 'Routing section')}
                      </label>
                      <select
                        class="ty-select"
                        data-device-section-select={dev.ip}
                        value={dev.assignedSectionId}
                        onChange={(ev) =>
                          void handleAssignSection(
                            dev.ip,
                            (ev.currentTarget as HTMLSelectElement).value,
                          )
                        }
                      >
                        <option value="">{tr('По правилам (по умолчанию)', 'By rules (default)')}</option>
                        {sections.map((sec) => {
                          const sid = asString(sec.id) || asString(sec['.name']);
                          const slabel = asString(sec.label) || asString(sec.name) || sid;
                          return (
                            <option key={sid} value={sid}>
                              {slabel}
                            </option>
                          );
                        })}
                      </select>
                    </div>

                    <div class="ty-form-row" style={{ gap: '4px' }}>
                      <label class="ty-form-row__label" style={{ fontSize: '11.5px' }}>
                        {tr('Лимит скорости (Мбит/с)', 'Bandwidth limit (Mbps)')}
                      </label>
                      <div class="ty-row" style={{ gap: '6px' }}>
                        <input
                          type="number"
                          min={0}
                          class="ty-input ty-tabnum"
                          data-device-down={dev.ip}
                          placeholder={tr('Загрузка', 'Down')}
                          value={draft.down}
                          onInput={(ev) =>
                            setLimitDrafts((prev) => ({
                              ...prev,
                              [dev.ip]: {
                                ...draft,
                                down: (ev.currentTarget as HTMLInputElement).value,
                              },
                            }))
                          }
                        />
                        <input
                          type="number"
                          min={0}
                          class="ty-input ty-tabnum"
                          data-device-up={dev.ip}
                          placeholder={tr('Отдача', 'Up')}
                          value={draft.up}
                          onInput={(ev) =>
                            setLimitDrafts((prev) => ({
                              ...prev,
                              [dev.ip]: {
                                ...draft,
                                up: (ev.currentTarget as HTMLInputElement).value,
                              },
                            }))
                          }
                        />
                        <button
                          type="button"
                          class="btn btn-sm"
                          onClick={() => void handleApplyLimit(dev)}
                        >
                          {tr('Лимит', 'Limit')}
                        </button>
                      </div>
                    </div>

                    <div class="ty-form-row" style={{ gap: '4px' }}>
                      <label class="ty-form-row__label" style={{ fontSize: '11.5px' }}>
                        {tr('Приоритет QoS', 'QoS Priority')}
                      </label>
                      <div class="ty-row" style={{ gap: '6px' }}>
                        <select
                          class="ty-select"
                          data-device-qos-select={dev.ip}
                          value={dev.qosProfile}
                          onChange={(ev) =>
                            void handleQosChange(
                              dev,
                              (ev.currentTarget as HTMLSelectElement).value,
                            )
                          }
                        >
                          {qosOptions.map((opt) => (
                            <option key={opt.value} value={opt.value}>
                              {opt.label}
                            </option>
                          ))}
                        </select>
                        {dev.qosProfile === 'boost' && (
                          <select
                            class="ty-select"
                            style={{ maxWidth: '115px' }}
                            value={boostDur}
                            onChange={(ev) => {
                              const nextDur = (ev.currentTarget as HTMLSelectElement).value;
                              setBoostDurations((prev) => ({ ...prev, [dev.ip]: nextDur }));
                              void endpoints.devices
                                .saveQos({
                                  ip: dev.ip,
                                  profile: 'boost',
                                  duration_minutes: Number(nextDur) || 0,
                                })
                                .then(() => loadData())
                                .catch(() => null);
                            }}
                          >
                            {boostOptions.map((opt) => (
                              <option key={opt.value} value={opt.value}>
                                {opt.label}
                              </option>
                            ))}
                          </select>
                        )}
                      </div>
                    </div>
                  </>
                )}

                <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap', marginTop: 'auto' }}>
                  {dev.ip && (
                    <button type="button" class="btn btn-sm" onClick={() => openMetaModal(dev)}>
                      <IconEdit size={13} />
                      <span>{tr('Изменить', 'Edit')}</span>
                    </button>
                  )}
                  {dev.mac && (
                    <button type="button" class="btn btn-sm" onClick={() => void handleWol(dev)}>
                      <IconZap size={13} />
                      <span>{tr('Разбудить (WoL)', 'Wake (WoL)')}</span>
                    </button>
                  )}
                </div>
              </article>
            );
          })}
        </div>
      )}
    </section>
  );
}

export default LocalDevicesView;
