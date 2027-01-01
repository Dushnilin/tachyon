import { useMemo } from 'preact/hooks';
import type { JsonRecord } from '../../api/types';
import { SchemaForm, type SchemaField } from '../../components/SchemaForm';
import { tr, useLang } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { useAppSelector } from '../../store/appStore';
import { draftStore, useDraft } from '../../store/draftStore';
import '../../styles/routes.css';
import '../../styles/clients.css';
import { asRecord } from '../dashboard/helpers';
import {
  buildLanDeviceMultiSelectChoices,
  useLanDevices,
} from './lanDeviceChoices';
import { PORT_PRESET_MAP } from '../routes/types';
import {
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
  const draft = useDraft();
  const { devices: lanDevices, refresh: refreshLanDevices } = useLanDevices();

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
    notify: true,
    ...storeGuest,
    ...scopeValues,
    ...(storeGuest.notify === undefined && scopeValues.notify === undefined ? { notify: true } : {}),
  };

  const guestDevChoices = useMemo(
    () =>
      buildLanDeviceMultiSelectChoices(
        lanDevices,
        'ip_or_mac',
        Array.isArray(mergedValues.guest_devices) ? mergedValues.guest_devices.map(String) : [],
      ),
    [lanDevices, mergedValues.guest_devices],
  );
  const trustedDevChoices = useMemo(
    () =>
      buildLanDeviceMultiSelectChoices(
        lanDevices,
        'ip_or_mac',
        Array.isArray(mergedValues.trusted_devices) ? mergedValues.trusted_devices.map(String) : [],
      ),
    [lanDevices, mergedValues.trusted_devices],
  );

  const formValues: JsonRecord = {
    ...mergedValues,
    allowed_ports: Array.isArray(mergedValues.allowed_ports)
      ? mergedValues.allowed_ports.map((p) => String(p))
      : [],
  };

  const lang = useLang();
  const dayChoices = useMemo(
    () => getDayOptions().map((d) => ({ value: d.value, label: d.label })),
    [lang],
  );

  const fields: SchemaField[] = useMemo(
    () => [
      { key: 'enabled', label: tr('Включить гостевой режим', 'Enable Guest Mode'), type: 'switch' },
      {
        key: 'mode',
        label: tr('Режим политики', 'Policy Mode'),
        type: 'select',
        description: tr(
          'Выбранные — указанные устройства; Инвертированный — все, кроме доверенных.',
          'Selected: listed devices; Inverted: all except trusted ones.',
        ),
        options: [
          { value: 'selected', label: tr('Выбранные устройства — гости', 'Selected Devices are Guests (Explicit list)') },
          { value: 'inverted', label: tr('Все устройства гости, кроме доверенных', 'All Devices are Guests EXCEPT Trusted (Zero-Trust)') },
        ],
      },
      {
        key: 'guest_devices',
        label: tr('Гостевые устройства (MAC / IP)', 'Guest Devices (MAC / IP)'),
        type: 'multiselect',
        placeholder: '192.168.1.150 or AA:BB:CC:DD:EE:FF',
        choices: guestDevChoices,
        allowCustom: true,
        showChips: true,
        onBeforeOpen: () => refreshLanDevices(false),
        depends: (v) => String(v.mode || 'selected') === 'selected',
        validate: validateIpMacList,
      },
      {
        key: 'trusted_devices',
        label: tr('Доверенные устройства (MAC / IP)', 'Trusted Master Devices (MAC / IP)'),
        type: 'multiselect',
        placeholder: '192.168.1.100 or AA:BB:CC:DD:EE:FF',
        choices: trustedDevChoices,
        allowCustom: true,
        showChips: true,
        onBeforeOpen: () => refreshLanDevices(false),
        depends: (v) => String(v.mode) === 'inverted',
        validate: validateIpMacList,
      },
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
      { key: 'allow_proxy', label: tr('Разрешить прокси-маршрутизацию', 'Allow Proxied Routing'), type: 'switch' },
      {
        key: 'daily_time_limit',
        label: tr('Дневной лимит времени (минут)', 'Daily Time Limit (minutes)'),
        type: 'number',
        min: 0,
        max: 1440,
        placeholder: '0',
        validate: (val) => {
          if (val === '' || val === null || val === undefined) return true;
          const n = Number(val);
          if (!Number.isInteger(n) || n < 0 || n > 1440) {
            return tr('Введите целое число минут от 0 до 1440', 'Enter a whole number of minutes between 0 and 1440');
          }
          return true;
        },
      },
      { key: 'daily_traffic_limit', label: tr('Дневной лимит трафика (МБ)', 'Daily Traffic Limit (MB)'), type: 'number', min: 0, placeholder: '0' },
      { key: 'bandwidth_limit_mbps', label: tr('Ограничение скорости (Мбит/с)', 'Bandwidth Limit (Mbps)'), type: 'number', min: 0, placeholder: '0' },
      {
        key: 'allowed_ports',
        label: tr('Разрешённые порты', 'Allowed Ports'),
        type: 'dynlist',
        dynlistChoices: PORT_PRESET_MAP,
        placeholder: '443',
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
        label: tr('Время начала доступа (ЧЧ:ММ)', 'Allowed Start Time'),
        type: 'text',
        placeholder: '08:00',
        validate: (val) => (isValidTimeHHMM(String(val ?? '')) ? true : tr('Формат времени: ЧЧ:ММ', 'Expected HH:MM format')),
      },
      {
        key: 'end_time',
        label: tr('Время окончания доступа (ЧЧ:ММ)', 'Allowed End Time'),
        type: 'text',
        placeholder: '22:00',
        validate: (val) => (isValidTimeHHMM(String(val ?? '')) ? true : tr('Формат времени: ЧЧ:ММ', 'Expected HH:MM format')),
      },
      { key: 'days', label: tr('Дни недели', 'Allowed Days of Week'), type: 'multiselect', choices: dayChoices, showChips: true },
      { key: 'notify', label: tr('Уведомления в Telegram', 'Telegram Alerts'), type: 'switch' },
    ],
    [guestDevChoices, trustedDevChoices, refreshLanDevices, dayChoices, lang],
  );

  const handleFieldChange = (key: string, val: unknown) => {
    if (key === 'allowed_ports') {
      draftStore.setField('guest_mode', key, parsePorts(val));
      return;
    }
    if (key === 'daily_time_limit') {
      const clamped = val === '' ? 0 : Math.min(1440, Math.max(0, Math.floor(Number(val) || 0)));
      draftStore.setField('guest_mode', key, clamped);
      return;
    }
    if (key === 'daily_traffic_limit' || key === 'bandwidth_limit_mbps') {
      draftStore.setField('guest_mode', key, val === '' ? 0 : Math.max(0, Number(val) || 0));
      return;
    }
    draftStore.setField('guest_mode', key, val);
  };

  return (
    <section class="tachyon-studio-deck" data-screen="guest-mode">
      <div class="tachyon-studio-panel">
        <div class="tachyon-studio-panel__header">
          <div class="tachyon-studio-panel__header-top">
            <div class="tachyon-studio-panel__titles">
              <h3 class="tachyon-studio-panel__title">{tr('Гостевой режим', 'Guest Mode')}</h3>
              <p class="tachyon-studio-panel__subtitle">
                {tr(
                  'Изоляция гостей от LAN, лимиты и расписание. Применяется через «Сохранить и применить».',
                  'Guest LAN isolation, quotas, and schedules. Commits via "Save & apply".',
                )}
              </p>
            </div>
            {draft.dirtyCount > 0 && (
              <span class="tachyon-studio-badge tachyon-studio-badge--warning ty-tabnum">
                {tr('Несохранено', 'Unsaved')}: {draft.dirtyCount}
              </span>
            )}
          </div>
        </div>
        <SchemaForm fields={fields} values={formValues} onChange={handleFieldChange} />
      </div>
    </section>
  );
}
