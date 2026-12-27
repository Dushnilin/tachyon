import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { SchemaForm, type SchemaField } from '../../components/SchemaForm';
import { IconWifi } from '../../components/Icons';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { useAppSelector } from '../../store/appStore';
import { draftStore, useDraft } from '../../store/draftStore';
import { asRecord } from '../dashboard/helpers';
import '../../styles/clients.css';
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
    if (Number.isInteger(n) && n >= 1 && n <= 65535 && !out.includes(n)) {
      out.push(n);
    }
  }
  return out;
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

  // SchemaForm dynlist expects string[]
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

  const fields: SchemaField[] = useMemo(
    () => [
      {
        key: 'enabled',
        label: tr('Включить гостевой режим', 'Enable Guest Mode'),
        type: 'switch',
      },
      {
        key: 'mode',
        label: tr('Режим политики', 'Policy Mode'),
        type: 'select',
        description: tr(
          'Выбранные: гостями считаются только указанные устройства. Инвертированный: все устройства кроме доверенных.',
          'Selected: specified devices become guests. Inverted: all devices except trusted ones.',
        ),
        options: [
          {
            value: 'selected',
            label: tr('Выбранные устройства — гости', 'Selected devices are guests'),
          },
          {
            value: 'inverted',
            label: tr('Все устройства гости, кроме доверенных', 'All guests except trusted'),
          },
        ],
      },
      {
        key: 'guest_devices',
        label: tr('Гостевые устройства (MAC / IP)', 'Guest Devices (MAC / IP)'),
        type: 'dynlist',
        placeholder: '192.168.1.150 or AA:BB:CC:DD:EE:FF',
        dynlistChoices: deviceChoicesRecord,
        depends: (v) => String(v.mode || 'selected') === 'selected',
        validate: (val) => {
          const list = Array.isArray(val) ? val : typeof val === 'string' && val.trim() ? [val] : [];
          const bad = list.find((x) => String(x).trim() && !isValidIpOrMac(String(x)));
          return bad
            ? tr(`Некорректный IP или MAC: ${String(bad)}`, `Invalid IP or MAC: ${String(bad)}`)
            : true;
        },
      },
      {
        key: 'trusted_devices',
        label: tr('Доверенные устройства (MAC / IP)', 'Trusted Devices (MAC / IP)'),
        type: 'dynlist',
        placeholder: '192.168.1.100 or AA:BB:CC:DD:EE:FF',
        dynlistChoices: deviceChoicesRecord,
        depends: (v) => String(v.mode) === 'inverted',
        validate: (val) => {
          const list = Array.isArray(val) ? val : typeof val === 'string' && val.trim() ? [val] : [];
          const bad = list.find((x) => String(x).trim() && !isValidIpOrMac(String(x)));
          return bad
            ? tr(`Некорректный IP или MAC: ${String(bad)}`, `Invalid IP or MAC: ${String(bad)}`)
            : true;
        },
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
      {
        key: 'allow_proxy',
        label: tr('Разрешить маршрутизацию через секции', 'Allow Routed Sections'),
        type: 'switch',
      },
      {
        key: 'daily_time_limit',
        label: tr('Дневной лимит времени (минут)', 'Daily Time Limit (minutes)'),
        type: 'number',
        min: 0,
        max: 1440,
        placeholder: '0',
      },
      {
        key: 'daily_traffic_limit',
        label: tr('Дневной лимит трафика (МБ)', 'Daily Traffic Limit (MB)'),
        type: 'number',
        min: 0,
        placeholder: '0',
      },
      {
        key: 'bandwidth_limit_mbps',
        label: tr('Ограничение скорости (Мбит/с)', 'Bandwidth Limit (Mbps)'),
        type: 'number',
        min: 0,
        placeholder: '0',
      },
      {
        key: 'allowed_ports',
        label: tr('Разрешённые порты', 'Allowed Ports'),
        type: 'dynlist',
        placeholder: '80, 443',
        validate: (val) => {
          const checkOne = (raw: unknown): true | string => {
            const s = String(raw ?? '').trim();
            if (!s) return true;
            if (!/^\d+$/.test(s)) {
              return tr(
                `Некорректный порт: ${s} (ожидается число 1–65535)`,
                `Invalid port: ${s} (expected 1–65535)`,
              );
            }
            const n = Number(s);
            if (!Number.isInteger(n) || n < 1 || n > 65535) {
              return tr(
                `Порт вне диапазона 1–65535: ${s}`,
                `Port out of range 1–65535: ${s}`,
              );
            }
            return true;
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
      {
        key: 'allowed_domains',
        label: tr('Разрешённые домены', 'Allowed Domains'),
        type: 'dynlist',
        placeholder: 'example.com',
      },
      {
        key: 'landing_url',
        label: tr('Страница приветствия (URL)', 'Landing URL'),
        type: 'text',
        placeholder: 'https://example.com',
      },
      {
        key: 'start_time',
        label: tr('Время начала доступа (ЧЧ:ММ)', 'Allowed Start Time (HH:MM)'),
        type: 'text',
        placeholder: '08:00',
        validate: (val) =>
          isValidTimeHHMM(String(val ?? ''))
            ? true
            : tr('Формат времени: ЧЧ:ММ', 'Expected HH:MM format'),
      },
      {
        key: 'end_time',
        label: tr('Время окончания доступа (ЧЧ:ММ)', 'Allowed End Time (HH:MM)'),
        type: 'text',
        placeholder: '22:00',
        validate: (val) =>
          isValidTimeHHMM(String(val ?? ''))
            ? true
            : tr('Формат времени: ЧЧ:ММ', 'Expected HH:MM format'),
      },
      {
        key: 'days',
        label: tr('Дни недели', 'Allowed Days of Week'),
        type: 'multiselect',
        choices: dayChoices,
        showChips: true,
      },
      {
        key: 'notify',
        label: tr('Уведомления в Telegram', 'Telegram Alerts'),
        type: 'switch',
      },
    ],
    [deviceChoicesRecord, dayChoices],
  );

  const handleFieldChange = (key: string, val: unknown) => {
    if (key === 'allowed_ports') {
      draftStore.setField('guest_mode', key, parsePorts(val));
      return;
    }
    if (
      key === 'daily_time_limit' ||
      key === 'daily_traffic_limit' ||
      key === 'bandwidth_limit_mbps'
    ) {
      draftStore.setField('guest_mode', key, val === '' ? 0 : Math.max(0, Number(val) || 0));
      return;
    }
    draftStore.setField('guest_mode', key, val);
  };

  return (
    <section class="ty-stack" data-screen="guest-mode">
      <div class="ty-guest-mode-card">
        <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
          <div class="ty-row" style={{ gap: '8px' }}>
            <IconWifi size={18} />
            <div>
              <div class="card-title" style={{ marginBottom: 0 }}>
                {tr('Гостевой режим', 'Guest Mode')}
              </div>
              <div class="ty-muted" style={{ fontSize: '12.5px' }}>
                {tr(
                  'Изоляция гостевых устройств от локальной сети и дневные квоты. Изменения применяются через кнопку «Сохранить и применить».',
                  'Isolate guest devices from LAN with daily quotas. Changes commit via "Save & apply".',
                )}
              </div>
            </div>
          </div>
          {draft.dirtyCount > 0 && (
            <span class="badge badge-warn ty-tabnum">
              {tr('Несохранено', 'Unsaved')}: {draft.dirtyCount}
            </span>
          )}
        </div>

        <SchemaForm
          fields={fields}
          values={formValues}
          onChange={handleFieldChange}
        />
      </div>
    </section>
  );
}
