import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { FormRow, SwitchRow } from '../../components/FormRow';
import { IconEdit, IconGlobe, IconLayout, IconList, IconQrCode, IconRefresh, IconZap } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import '../../styles/routes.css';
import '../../styles/clients.css';
import { asRecord, asString } from '../dashboard/helpers';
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
  const hasMac = Boolean(device.mac.trim());
  const [customName, setCustomName] = useState(device.customName);
  const [note, setNote] = useState(device.note);
  const [staticLease, setStaticLease] = useState(hasMac ? device.staticLease : false);
  const [saving, setSaving] = useState(false);

  const handleSave = async () => {
    setSaving(true);
    try {
      await endpoints.devices.meta({
        ip: device.ip,
        mac: device.mac,
        custom_name: customName.trim(),
        note: note.trim(),
        static_lease: hasMac ? staticLease : false,
      });
      showToast(tr('Параметры устройства сохранены', 'Device settings saved'), 'success');
      onSaved();
      onClose();
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка сохранения', 'Save failed'), 'error');
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="ty-stack">
      <FormRow htmlFor="ty-dev-custom-name" label={tr('Имя', 'Name')}>
        <input id="ty-dev-custom-name" type="text" class="ty-input" value={customName} placeholder={device.hostname || device.ip} onInput={(e) => setCustomName((e.currentTarget as HTMLInputElement).value)} />
      </FormRow>
      <FormRow htmlFor="ty-dev-note" label={tr('Заметка', 'Note')}>
        <textarea id="ty-dev-note" class="ty-textarea" rows={2} value={note} onInput={(e) => setNote((e.currentTarget as HTMLTextAreaElement).value)} />
      </FormRow>
      <SwitchRow
        id="ty-dev-static-lease"
        label={tr('Статический DHCP', 'Static DHCP lease')}
        desc={
          hasMac
            ? tr(
                'Закрепляет текущий IP-адрес за MAC-адресом устройства в DHCP-сервере (dnsmasq).',
                'Reserves the current IP address for this device MAC address in the DHCP server (dnsmasq).',
              )
            : tr(
                'Требуется MAC-адрес устройства для создания статической DHCP-привязки.',
                'Device MAC address is required to create a static DHCP reservation.',
              )
        }
        checked={staticLease}
        disabled={!hasMac}
        onChange={setStaticLease}
      />
      <ModalActions>
        <button type="button" class="btn" onClick={onClose}>{tr('Отмена', 'Cancel')}</button>
        <button type="button" class="btn btn-primary" disabled={saving} onClick={() => void handleSave()}>{tr('Сохранить', 'Save')}</button>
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
  const [viewMode, setViewMode] = useState<'table' | 'cards'>('table');
  const [limitDrafts, setLimitDrafts] = useState<Record<string, { down: string; up: string }>>({});
  const [boostDurations, setBoostDurations] = useState<Record<string, string>>({});

  const liveLanDevices = asRecord(bootstrap?.live).lan_devices;

  const loadData = async () => {
    setLoading(true);
    try {
      const [netRes, qosRes] = await Promise.all([
        endpoints.devices.networkInterfaces().catch(() => null),
        endpoints.devices.qos().catch((err) => {
          showToast(err instanceof Error ? err.message : tr('Ошибка QoS', 'Failed to load QoS'), 'error');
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
    return raw.filter((s) => {
      if (!s || typeof s !== 'object' || s.enabled === false) return false;
      const act = asString(s.action).toLowerCase();
      return act !== 'dns' && act !== 'hosts';
    });
  }, [store?.sections]);

  const filteredDevices = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return devices;
    return devices.filter(
      (d) =>
        d.name.toLowerCase().includes(q) ||
        d.ip.toLowerCase().includes(q) ||
        d.mac.toLowerCase().includes(q) ||
        d.hostname.toLowerCase().includes(q) ||
        d.vendor.toLowerCase().includes(q),
    );
  }, [devices, search]);

  const onlineCount = devices.filter((d) => d.online).length;
  const qosOptions = useMemo(() => getQosProfileOptions(), []);
  const boostOptions = useMemo(() => getBoostDurationOptions(), []);

  const getLimitDraft = (dev: MergedLanDevice) =>
    limitDrafts[dev.ip] ?? {
      down: dev.limitDownBps > 0 ? String(Math.round(dev.limitDownBps / 125_000)) : '0',
      up: dev.limitUpBps > 0 ? String(Math.round(dev.limitUpBps / 125_000)) : '0',
    };

  const runDevAction = async (fn: () => Promise<unknown>, okMsg: string, reload: 'store' | 'data') => {
    try {
      await fn();
      await (reload === 'store' ? refreshStoreSnapshot().catch(() => null) : loadData());
      showToast(okMsg, 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка', 'Error'), 'error');
    }
  };

  const fullInterceptList = useMemo(() => {
    const raw = asRecord(store?.settings).selective_full_intercept_clients;
    return Array.isArray(raw) ? raw.map((v) => asString(v).trim()).filter(Boolean) : [];
  }, [store?.settings]);
  const selectiveEnabled = asRecord(store?.settings).selective_tproxy !== false;

  const isFullIntercept = (dev: MergedLanDevice) => {
    const ip = dev.ip.trim().toLowerCase();
    const mac = dev.mac.trim().toLowerCase();
    return fullInterceptList.some((v) => {
      const n = v.toLowerCase();
      return (ip && n === ip) || (mac && n === mac);
    });
  };

  const handleToggleFullIntercept = (dev: MergedLanDevice) => {
    const ip = dev.ip.trim().toLowerCase();
    const mac = dev.mac.trim().toLowerCase();
    const active = isFullIntercept(dev);
    const next = active
      ? fullInterceptList.filter((v) => {
          const n = v.toLowerCase();
          return n !== ip && (!mac || n !== mac);
        })
      : [...fullInterceptList, dev.ip.trim()];
    return runDevAction(
      () => endpoints.config.saveSettings({ selective_full_intercept_clients: next }),
      active
        ? tr('Полный перехват отключён', 'Full interception disabled')
        : tr('Включён полный перехват', 'Full interception enabled'),
      'store',
    );
  };

  const handleAssignSection = (ip: string, sectionId: string) =>
    runDevAction(
      () =>
        endpoints.devices.assign({
          ip,
          target_type: sectionId === '__direct__' ? 'direct' : 'section',
          target_id: sectionId,
        }),
      sectionId === '__direct__'
        ? tr('Устройство переведено в Direct (напрямую)', 'Device set to Direct bypass')
        : tr('Маршрут обновлён', 'Device route updated'),
      'store',
    );

  const handleApplyLimit = async (dev: MergedLanDevice) => {
    const draft = getLimitDraft(dev);
    const downMbps = Math.max(0, Math.floor(Number(draft.down) || 0));
    const upMbps = Math.max(0, Math.floor(Number(draft.up) || 0));
    await runDevAction(
      () =>
        endpoints.devices.limit({
          ip: dev.ip,
          download_mbps: downMbps,
          upload_mbps: upMbps,
          limit_down_bps: downMbps * 125_000,
          limit_up_bps: upMbps * 125_000,
        }),
      tr('Лимит применён', 'Speed limit applied'),
      'store',
    );
    setLimitDrafts((prev) => {
      const next = { ...prev };
      delete next[dev.ip];
      return next;
    });
  };

  const handleQosChange = (dev: MergedLanDevice, profile: string, durOverride?: number) =>
    runDevAction(
      () =>
        endpoints.devices.saveQos({
          ip: dev.ip,
          profile,
          duration_minutes: durOverride ?? (profile === 'boost' ? Number(boostDurations[dev.ip] ?? 30) : 0),
        }),
      tr('QoS обновлён', 'QoS profile updated'),
      'data',
    );

  const handleWol = (dev: MergedLanDevice) =>
    dev.mac
      ? runDevAction(() => endpoints.devices.wol({ mac: dev.mac, interface: 'br-lan' }), tr('WoL отправлен', 'Wake-on-LAN packet sent'), 'store')
      : showToast(tr('Нет MAC', 'MAC address is missing'), 'warn');

  const openEnrollModal = () => {
    const id = openModal({
      title: tr('Подключить устройство (QR)', 'Connect device (QR)'),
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

  const renderSectionSelect = (dev: MergedLanDevice) => (
    <select
      class="ty-select ty-device-table-select"
      data-device-section-select={dev.ip}
      value={dev.assignedSectionId}
      onChange={(ev) => void handleAssignSection(dev.ip, (ev.currentTarget as HTMLSelectElement).value)}
    >
      <option value="">{tr('По правилам', 'By rules')}</option>
      <option value="__direct__">{tr('Напрямую (Direct)', 'Direct (Bypass)')}</option>
      {sections.map((sec) => {
        const sid = asString(sec.id) || asString(sec['.name']);
        const slabel = asString(sec.label) || asString(sec.name) || sid;
        return <option key={sid} value={sid}>{slabel}</option>;
      })}
    </select>
  );

  const renderLimitInputs = (dev: MergedLanDevice) => {
    const draft = getLimitDraft(dev);
    const setDraft = (k: 'down' | 'up', v: string) =>
      setLimitDrafts((prev) => ({ ...prev, [dev.ip]: { ...draft, [k]: v } }));
    return (
      <div class="ty-row" style={{ gap: '4px', flexWrap: 'nowrap' }}>
        <input type="number" min={0} class="ty-input ty-tabnum ty-device-table-input" data-device-down={dev.ip} placeholder="↓" value={draft.down} onInput={(e) => setDraft('down', (e.currentTarget as HTMLInputElement).value)} />
        <input type="number" min={0} class="ty-input ty-tabnum ty-device-table-input" data-device-up={dev.ip} placeholder="↑" value={draft.up} onInput={(e) => setDraft('up', (e.currentTarget as HTMLInputElement).value)} />
        <button type="button" class="tachyon-studio-action-btn" onClick={() => void handleApplyLimit(dev)}>{tr('ОК', 'OK')}</button>
      </div>
    );
  };

  const renderQosControls = (dev: MergedLanDevice) => {
    const boostDur = boostDurations[dev.ip] ?? String(dev.qosBoostDurationMins || 30);
    const nowSec = Math.floor(Date.now() / 1000);
    const remainingSecs = dev.qosBoostUntil > nowSec ? dev.qosBoostUntil - nowSec : 0;
    const remMins = Math.floor(remainingSecs / 60);
    const remSecs = remainingSecs % 60;
    return (
      <div class="ty-row" style={{ gap: '4px', flexWrap: 'wrap', alignItems: 'center' }}>
        <select
          class="ty-select ty-device-table-select"
          data-device-qos-select={dev.ip}
          value={dev.qosProfile}
          onChange={(ev) => void handleQosChange(dev, (ev.currentTarget as HTMLSelectElement).value)}
        >
          {qosOptions.map((opt) => <option key={opt.value} value={opt.value}>{opt.label}</option>)}
        </select>
        {dev.qosProfile === 'boost' && (
          <>
            <select
              class="ty-select ty-device-table-select"
              style={{ maxWidth: '88px', minWidth: '68px' }}
              value={boostDur}
              onChange={(ev) => {
                const nextDur = (ev.currentTarget as HTMLSelectElement).value;
                setBoostDurations((prev) => ({ ...prev, [dev.ip]: nextDur }));
                void handleQosChange(dev, 'boost', Number(nextDur) || 0);
              }}
            >
              {boostOptions.map((opt) => <option key={opt.value} value={opt.value}>{opt.label}</option>)}
            </select>
            {remainingSecs > 0 && (
              <span
                class="tachyon-studio-badge ty-tabnum"
                data-device-qos-boost-timer={dev.ip}
                title={tr('Оставшееся время Boost и профиль возврата', 'Boost remaining time and revert profile')}
              >
                {`${remMins}:${String(remSecs).padStart(2, '0')} → ${dev.qosBaseProfile || 'normal'}`}
              </span>
            )}
          </>
        )}
      </div>
    );
  };

  const qosRuntime = asRecord(qosPayload?.runtime);
  const qosRuntimeLabel = asString(
    qosRuntime.mode || qosRuntime.engine || qosRuntime.backend || (qosRuntime.sqm ? 'SQM' : ''),
    '',
  ).trim();

  return (
    <section class="tachyon-studio-deck" data-screen="local-devices" data-view-mode={viewMode}>
      <div class="tachyon-studio-toolbar">
        <div class="tachyon-studio-toolbar__top">
          <div class="tachyon-studio-toolbar__titles">
            <span class="tachyon-studio-kicker">{tr('ЛОКАЛЬНАЯ СЕТЬ', 'LOCAL NETWORK')}</span>
            <h3 class="tachyon-studio-toolbar__title">{tr('Локальные устройства', 'Local Devices')}</h3>
            <p class="tachyon-studio-toolbar__subtitle">{tr('Маршруты, лимиты, QoS, WoL.', 'Device routing, speed limits, QoS profiles, and Wake-on-LAN.')}</p>
          </div>
          <div class="tachyon-studio-toolbar__actions">
            <button type="button" class="tachyon-studio-btn tachyon-studio-btn--ghost" disabled={loading} onClick={() => void loadData()}>
              <IconRefresh size={13} />
              <span>{tr('Обновить', 'Refresh')}</span>
            </button>
            <button type="button" class="tachyon-studio-btn tachyon-studio-btn--primary" onClick={openEnrollModal}>
              <IconQrCode size={13} />
              <span>{tr('Подключить устройство (QR)', 'Connect device (QR)')}</span>
            </button>
          </div>
        </div>
      </div>

      <div class="tachyon-studio-panel">
        <div class="tachyon-studio-panel__header">
          <div class="tachyon-studio-panel__header-top">
            <div class="tachyon-studio-panel__header-left">
              <h4 class="tachyon-studio-panel__title">{tr('Устройства LAN', 'LAN Devices')}</h4>
              <span class="tachyon-studio-toolbar__counter">
                {onlineCount} / {devices.length} {tr('в сети', 'online')}
              </span>
              {qosRuntimeLabel && (
                <span
                  class="tachyon-studio-badge"
                  data-qos-runtime-badge
                  title={tr('Активный механизм QoS', 'Active QoS runtime')}
                >
                  {`QoS: ${qosRuntimeLabel}`}
                </span>
              )}
            </div>
            <div class="tachyon-studio-panel__header-controls">
              <input
                type="search"
                class="ty-input tachyon-studio-search"
                value={search}
                placeholder={tr('Поиск…', 'Search…')}
                onInput={(ev) => setSearch((ev.currentTarget as HTMLInputElement).value)}
              />
              <div class="tachyon-studio-view-switch" role="group">
                <button
                  type="button"
                  class={`tachyon-studio-view-btn${viewMode === 'table' ? ' is-active' : ''}`}
                  aria-pressed={viewMode === 'table'}
                  onClick={() => setViewMode('table')}
                >
                  <IconList size={13} />
                  <span>{tr('Таблица', 'Table')}</span>
                </button>
                <button
                  type="button"
                  class={`tachyon-studio-view-btn${viewMode === 'cards' ? ' is-active' : ''}`}
                  aria-pressed={viewMode === 'cards'}
                  onClick={() => setViewMode('cards')}
                >
                  <IconLayout size={13} />
                  <span>{tr('Карточки', 'Cards')}</span>
                </button>
              </div>
            </div>
          </div>
        </div>

        {filteredDevices.length === 0 ? (
          <div class="ty-muted" style={{ textAlign: 'center', padding: '20px' }}>
            {loading ? tr('Загрузка…', 'Loading…') : tr('Устройства не найдены', 'No devices found')}
          </div>
        ) : viewMode === 'table' ? (
          <div class="tachyon-studio-server-table-wrap">
            <table class="tachyon-studio-server-table">
              <thead>
                <tr>
                  <th>{tr('Устройство', 'Device')}</th>
                  <th>{tr('Секция', 'Section')}</th>
                  <th>{tr('Лимит (Мбит/с)', 'Limit (Mbps)')}</th>
                  <th>QoS</th>
                  <th>{tr('Действия', 'Actions')}</th>
                </tr>
              </thead>
              <tbody>
                {filteredDevices.map((dev) => {
                  const metaLine = [dev.ip, dev.mac, dev.vendor].filter(Boolean).join(' • ');
                  return (
                    <tr key={dev.ip || dev.mac} data-device-ip={dev.ip}>
                      <td>
                        <div class="ty-row" style={{ gap: '7px', alignItems: 'center' }}>
                          <span
                            class={`tachyon-status-dot${dev.online ? ' is-ok' : ''}`}
                            title={dev.online ? tr('В сети', 'Online') : tr('Не в сети', 'Offline')}
                            style={{ width: '7px', height: '7px', flexShrink: 0 }}
                          />
                          <div style={{ minWidth: 0 }}>
                            <div class="tachyon-studio-card__title ty-f125">{dev.name}</div>
                            <div class="tachyon-studio-card__sid mono tabnum">{metaLine || '—'}</div>
                          </div>
                        </div>
                      </td>
                      <td>{dev.ip ? renderSectionSelect(dev) : '—'}</td>
                      <td>{dev.ip ? renderLimitInputs(dev) : '—'}</td>
                      <td>{dev.ip ? renderQosControls(dev) : '—'}</td>
                      <td>
                        <div class="ty-row" style={{ gap: '4px', flexWrap: 'nowrap' }}>
                          {dev.ip && (
                            <button
                              type="button"
                              class={`tachyon-studio-action-btn${dev.directBypass ? ' is-active' : ''}`}
                              title={dev.directBypass ? tr('Вернуть маршрутизацию по правилам', 'Restore routing by rules') : tr('Пустить напрямую (Direct)', 'Route directly (Direct)')}
                              aria-label={tr('Direct', 'Direct')}
                              data-device-direct={dev.ip}
                              onClick={() => void handleAssignSection(dev.ip, dev.directBypass ? '' : '__direct__')}
                            >
                              <IconGlobe size={12} />
                            </button>
                          )}
                          {dev.ip && selectiveEnabled && (
                            <button
                              type="button"
                              class={`tachyon-studio-action-btn${isFullIntercept(dev) ? ' is-active' : ''}`}
                              disabled={dev.directBypass}
                              title={isFullIntercept(dev) ? tr('Отключить полный перехват', 'Disable full interception') : tr('Полный перехват в селективном режиме', 'Full interception in selective mode')}
                              data-device-full-intercept={dev.ip}
                              onClick={() => void handleToggleFullIntercept(dev)}
                            >
                              {tr('Full', 'Full')}
                            </button>
                          )}
                          {dev.ip && (
                            <button type="button" class="tachyon-studio-action-btn" aria-label={tr('Изменить', 'Edit')} onClick={() => openMetaModal(dev)}>
                              <IconEdit size={12} />
                            </button>
                          )}
                          {dev.mac && (
                            <button type="button" class="tachyon-studio-action-btn" aria-label={tr('Разбудить (WoL)', 'WoL')} onClick={() => void handleWol(dev)}>
                              <IconZap size={12} />
                            </button>
                          )}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        ) : (
          <div class="ty-clients-grid">
            {filteredDevices.map((dev) => {
              const metaLine = [dev.ip, dev.mac, dev.vendor].filter(Boolean).join(' • ');
              return (
                <article key={dev.ip || dev.mac} class="ty-device-card" data-device-ip={dev.ip}>
                  <div class="ty-device-card__head">
                    <div style={{ minWidth: 0 }}>
                      <strong class="ty-f13">{dev.name}</strong>
                      <div class="ty-device-card__meta mono">{metaLine}</div>
                    </div>
                    <span class={`tachyon-studio-badge ${dev.online ? 'tachyon-studio-badge--proxy' : 'tachyon-studio-badge--dpi'}`}>
                      {dev.online ? tr('В сети', 'Online') : tr('Не в сети', 'Offline')}
                    </span>
                  </div>
                  {dev.ip && (
                    <div class="ty-stack ty-g6">
                      {renderSectionSelect(dev)}
                      {renderLimitInputs(dev)}
                      {renderQosControls(dev)}
                    </div>
                  )}
                  <div class="tachyon-studio-card__footer">
                    {dev.ip && (
                      <button
                        type="button"
                        class={`tachyon-studio-action-btn${dev.directBypass ? ' is-active' : ''}`}
                        onClick={() => void handleAssignSection(dev.ip, dev.directBypass ? '' : '__direct__')}
                      >
                        <IconGlobe size={12} />
                        <span>{dev.directBypass ? tr('Direct вкл.', 'Direct On') : 'Direct'}</span>
                      </button>
                    )}
                    {dev.ip && selectiveEnabled && (
                      <button
                        type="button"
                        class={`tachyon-studio-action-btn${isFullIntercept(dev) ? ' is-active' : ''}`}
                        disabled={dev.directBypass}
                        onClick={() => void handleToggleFullIntercept(dev)}
                      >
                        <span>{isFullIntercept(dev) ? tr('Full вкл.', 'Full On') : 'Full'}</span>
                      </button>
                    )}
                    {dev.ip && (
                      <button type="button" class="tachyon-studio-action-btn" onClick={() => openMetaModal(dev)}>
                        <IconEdit size={12} />
                        <span>{tr('Изменить', 'Edit')}</span>
                      </button>
                    )}
                    {dev.mac && (
                      <button type="button" class="tachyon-studio-action-btn" onClick={() => void handleWol(dev)}>
                        <IconZap size={12} />
                        <span>WoL</span>
                      </button>
                    )}
                  </div>
                </article>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
}

export default LocalDevicesView;
