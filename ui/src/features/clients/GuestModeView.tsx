import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { SchemaForm, type SchemaField } from '../../components/SchemaForm';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { useAppSelector } from '../../store/appStore';
import { draftStore, useDraft } from '../../store/draftStore';
import '../../styles/routes.css';
import '../../styles/clients.css';
import { asRecord } from '../dashboard/helpers';
import {
  buildDeviceChoicesRecord,
  getDayOptions,
  isValidIpOrMac,
  isValidTimeHHMM,
} from './types';

function parsePorts(val: unknown): number[] {
  const rawList = Array.isArray(val) ? val : typeof val === 'string' ? val.split(/[\s,;]+/) : [];
  const out: number[] = [];
  for (const item of rawList) {
    const n = Number(String(item).trim());
    if (Number.isInteger(n) && n >= 1 && n <= 65535 && !out.includes(n)) out.push(n);
  }
  return out;
}

function validateIpMacList(val: unknown): true | string {
  const list = Array.isArray(val) ? val : typeof val === 'string' && val.trim() ? [val] : [];
  const bad = list.find((x) => String(x).trim() && !isValidIpOrMac(String(x)));
  return bad
    ? tr(`Некорректный IP или MAC: ${String(bad)}`, `Invalid IP or MAC: ${String(bad)}`)
    : true;
}

export default function GuestModeView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const draft = useDraft();
  const [netPayload, setNetPayload] = useState<JsonRecord | null>(null);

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

  const deviceChoicesRecord = useMemo(
    () => buildDeviceChoicesRecord(netPayload, store, liveLanDevices),
    [netPayload, store, liveLanDevices],
  );

  const scopeValues = draft.getScopeValues('guest_mode');
  const storeGuest = asRecord(store?.guest_mode);
  const mergedValues: JsonRecord = {
    enabled: false,
    mode: 'selected',
    guest_devices: [],
    trusted_devices: [],
    isolate_lan: true,
    block_router_admin: true,
    allow_proxy: true,
    daily_time_limit: 0,
    daily_traffic_limit: 0,
    bandwidth_limit_mbps: 0,
    allowed_ports: [],
    allowed_domains: [],
    landing_url: '',
    start_time: '',
    end_time: '',
    days: [],
    notify: false,
    ...storeGuest,
    ...scopeValues,
  };

  const formValues: JsonRecord = {
    ...mergedValues,
    allowed_ports: Array.isArray(mergedValues.allowed_ports)
      ? mergedValues.allowed_ports.map((p) => String(p))
      : [],
  };

  const dayChoices = useMemo(
    () => getDayOptions().map((d) => ({ value: d.value, label: d.label })),
    [],
  );

  const policyFields: SchemaField[] = useMemo(
    () => [
      { key: 'enabled', label: tr('Включить гостевой режим', 'Enable Guest Mode'), type: 'switch' },
      {
        key: 'mode',
        label: tr('Режим политики', 'Policy Mode'),
        type: 'select',
        description: tr(
          'Выбранные: гостями считаются только указанные устройства. Инвертированный: все устройства кроме доверенных.',
          'Selected: specified devices become guests. Inverted: all devices except trusted ones.',
        ),
        options: [
          { value: 'selected', label: tr('Выбранные устройства — гости', 'Selected devices are guests') },
          { value: 'inverted', label: tr('Все устройства гости, кроме доверенных', 'All guests except trusted') },
        ],
      },
      {
        key: 'guest_devices',
        label: tr('Гостевые устройства (MAC / IP)', 'Guest Devices (MAC / IP)'),
        type: 'dynlist',
        placeholder: '192.168.1.150 or AA:BB:CC:DD:EE:FF',
        dynlistChoices: deviceChoicesRecord,
        depends: (v) => String(v.mode || 'selected') === 'selected',
        validate: validateIpMacList,
      },
      {
        key: 'trusted_devices',
        label: tr('Доверенные устройства (MAC / IP)', 'Trusted Devices (MAC / IP)'),
        type: 'dynlist',
        placeholder: '192.168.1.100 or AA:BB:CC:DD:EE:FF',
        dynlistChoices: deviceChoicesRecord,
        depends: (v) => String(v.mode) === 'inverted',
        validate: validateIpMacList,
      },
    ],
    [deviceChoicesRecord],
  );

  const isolationFields: SchemaField[] = useMemo(
    () => [
      {
        key: 'isolate_lan',
        label: tr('Изолировать локальную сеть (LAN)', 'Isolate Local LAN'),
        type: 'switch',
        description: tr(
          'Ограничить доступ гостевых устройств к другим узлам локальной сети.',
          'Prevent guest devices from accessing other local network devices.',
        ),
      },
      {
        key: 'block_router_admin',
        label: tr('Закрыть доступ к панели роутера', 'Block Router Administration'),
        type: 'switch',
        description: tr(
          'Ограничить доступ к веб-интерфейсу, SSH и API роутера (DHCP и DNS остаются доступны).',
          'Restrict access to web UI, SSH and router API while keeping DHCP and DNS available.',
        ),
      },
      { key: 'allow_proxy', label: tr('Разрешить маршрутизацию через секции', 'Allow Routed Sections'), type: 'switch' },
      { key: 'notify', label: tr('Уведомления в Telegram', 'Telegram Alerts'), type: 'switch' },
    ],
    [],
  );

  const quotaFields: SchemaField[] = useMemo(
    () => [
      { key: 'daily_time_limit', label: tr('Дневной лимит времени (минут)', 'Daily Time Limit (minutes)'), type: 'number', min: 0, max: 1440, placeholder: '0' },
      { key: 'daily_traffic_limit', label: tr('Дневной лимит трафика (МБ)', 'Daily Traffic Limit (MB)'), type: 'number', min: 0, placeholder: '0' },
      { key: 'bandwidth_limit_mbps', label: tr('Ограничение скорости (Мбит/с)', 'Bandwidth Limit (Mbps)'), type: 'number', min: 0, placeholder: '0' },
      {
        key: 'allowed_ports',
        label: tr('Разрешённые порты', 'Allowed Ports'),
        type: 'dynlist',
        placeholder: '80, 443',
        validate: (val) => {
          const checkOne = (raw: unknown): true | string => {
            const s = String(raw ?? '').trim();
            if (!s) return true;
            if (!/^\d+$/.test(s)) return tr(`Некорректный порт: ${s} (ожидается число 1–65535)`, `Invalid port: ${s} (expected 1–65535)`);
            const n = Number(s);
            return Number.isInteger(n) && n >= 1 && n <= 65535
              ? true
              : tr(`Порт вне диапазона 1–65535: ${s}`, `Port out of range 1–65535: ${s}`);
          };
          if (Array.isArray(val)) {
            for (const item of val) {
              const res = checkOne(item);
              if (res !== true) return res;
            }
            return true;
          }
          return checkOne(val);
        },
      },
      { key: 'allowed_domains', label: tr('Разрешённые домены', 'Allowed Domains'), type: 'dynlist', placeholder: 'example.com' },
      { key: 'landing_url', label: tr('Страница приветствия (URL)', 'Landing URL'), type: 'text', placeholder: 'https://example.com' },
      {
        key: 'start_time',
        label: tr('Время начала доступа (ЧЧ:ММ)', 'Allowed Start Time (HH:MM)'),
        type: 'text',
        placeholder: '08:00',
        validate: (val) => (isValidTimeHHMM(String(val ?? '')) ? true : tr('Формат времени: ЧЧ:ММ', 'Expected HH:MM format')),
      },
      {
        key: 'end_time',
        label: tr('Время окончания доступа (ЧЧ:ММ)', 'Allowed End Time (HH:MM)'),
        type: 'text',
        placeholder: '22:00',
        validate: (val) => (isValidTimeHHMM(String(val ?? '')) ? true : tr('Формат времени: ЧЧ:ММ', 'Expected HH:MM format')),
      },
      { key: 'days', label: tr('Дни недели', 'Allowed Days of Week'), type: 'multiselect', choices: dayChoices, showChips: true },
    ],
    [dayChoices],
  );

  const handleFieldChange = (key: string, val: unknown) => {
    if (key === 'allowed_ports') {
      draftStore.setField('guest_mode', key, parsePorts(val));
      return;
    }
    if (key === 'daily_time_limit' || key === 'daily_traffic_limit' || key === 'bandwidth_limit_mbps') {
      draftStore.setField('guest_mode', key, val === '' ? 0 : Math.max(0, Number(val) || 0));
      return;
    }
    draftStore.setField('guest_mode', key, val);
  };

  return (
    <section class="tachyon-studio-deck" data-screen="guest-mode">
      <div class="tachyon-studio-toolbar">
        <div class="tachyon-studio-toolbar__top">
          <div class="tachyon-studio-toolbar__titles">
            <span class="tachyon-studio-kicker">{tr('ИЗОЛЯЦИЯ ГОСТЕЙ', 'GUEST ISOLATION')}</span>
            <h3 class="tachyon-studio-toolbar__title">{tr('Гостевой режим', 'Guest Mode')}</h3>
            <p class="tachyon-studio-toolbar__subtitle">
              {tr(
                'Изоляция гостевых устройств от локальной сети и дневные квоты. Изменения применяются через «Сохранить и применить».',
                'Isolate guest devices from LAN with daily quotas. Changes commit via "Save & apply".',
              )}
            </p>
          </div>
          {draft.dirtyCount > 0 && (
            <div class="tachyon-studio-toolbar__actions">
              <span class="tachyon-studio-badge tachyon-studio-badge--warning ty-tabnum">
                {tr('Несохранено', 'Unsaved')}: {draft.dirtyCount}
              </span>
            </div>
          )}
        </div>
      </div>

      <div class="tachyon-studio-panel">
        <div class="tachyon-studio-panel__header">
          <h4 class="tachyon-studio-panel__title">{tr('1. Политика и устройства', '1. Policy & devices')}</h4>
        </div>
        <SchemaForm fields={policyFields} values={formValues} onChange={handleFieldChange} />
      </div>

      <div class="tachyon-studio-panel">
        <div class="tachyon-studio-panel__header">
          <h4 class="tachyon-studio-panel__title">{tr('2. Изоляция и доступ', '2. Isolation & access')}</h4>
        </div>
        <SchemaForm fields={isolationFields} values={formValues} onChange={handleFieldChange} />
      </div>

      <div class="tachyon-studio-panel">
        <div class="tachyon-studio-panel__header">
          <h4 class="tachyon-studio-panel__title">{tr('3. Квоты, порты и расписание', '3. Quotas, ports & schedule')}</h4>
        </div>
        <SchemaForm fields={quotaFields} values={formValues} onChange={handleFieldChange} />
      </div>
    </section>
  );
}
