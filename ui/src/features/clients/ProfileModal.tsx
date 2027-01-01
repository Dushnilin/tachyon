import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { FormRow, SwitchRow } from '../../components/FormRow';
import { ModalActions } from '../../components/Modal';
import {
  SearchableMultiSelect,
  type MultiSelectChoice,
} from '../../components/SearchableMultiSelect';
import { Select } from '../../components/Select';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import { entityId, makeId, parseLineList, parseStringList } from '../routes/types';
import { DOMAIN_PRESETS, getAvatarPresets, isValidIpOrMac, validateDomainLines } from './types';

export interface ProfileModalProps {
  initial?: JsonRecord | null;
  deviceChoices: MultiSelectChoice[];
  onRefreshDevices?: () => void;
  onClose: () => void;
  onSaved: () => void;
}

export function ProfileModal({
  initial,
  deviceChoices,
  onRefreshDevices,
  onClose,
  onSaved,
}: ProfileModalProps) {
  const isNew = !initial || !entityId(initial);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  const [id] = useState(() => (initial ? entityId(initial) : '') || makeId('prof'));
  const [enabled, setEnabled] = useState(() =>
    initial?.enabled === undefined ? true : asBool(initial.enabled, true),
  );
  const [avatar, setAvatar] = useState(() => asString(initial?.avatar, 'child'));
  const [label, setLabel] = useState(() => asString(initial?.label || initial?.name, ''));
  const [deviceIps, setDeviceIps] = useState<string[]>(() =>
    parseStringList(initial?.device_ips ?? initial?.device_ip),
  );
  const [dailyQuota, setDailyQuota] = useState(() =>
    String(asNumber(initial?.daily_quota_minutes, 0)),
  );
  const [safeSearch, setSafeSearch] = useState(() =>
    initial?.safe_search === undefined ? true : asBool(initial.safe_search, true),
  );
  const [blockDoh, setBlockDoh] = useState(() =>
    initial?.block_doh === undefined ? true : asBool(initial.block_doh, true),
  );
  const [blockedDomainsText, setBlockedDomainsText] = useState(() =>
    parseStringList(initial?.blocked_domains).join('\n'),
  );
  const [blockedCategories, setBlockedCategories] = useState<string[]>(() =>
    parseStringList(initial?.blocked_categories),
  );
  const [notify, setNotify] = useState(() =>
    initial?.notify === undefined ? true : asBool(initial.notify, true),
  );

  const avatarOptions = getAvatarPresets();

  const applyPreset = (presetKey: string, domains: string[]) => {
    const current = parseLineList(blockedDomainsText);
    const merged = Array.from(new Set([...current, ...domains]));
    setBlockedDomainsText(merged.join('\n'));
    setBlockedCategories((prev) =>
      prev.includes(presetKey) ? prev : [...prev, presetKey],
    );
  };

  const handleSave = async () => {
    const trimmedLabel = label.trim();
    if (!trimmedLabel) {
      setError(tr('Укажите название профиля', 'Enter a profile name'));
      return;
    }
    const invalidDev = deviceIps.find((d) => !isValidIpOrMac(d));
    if (invalidDev) {
      setError(
        tr(
          `Некорректный IP или MAC-адрес: ${invalidDev}`,
          `Invalid IP or MAC address: ${invalidDev}`,
        ),
      );
      return;
    }
    const quotaNum = Number(dailyQuota === '' ? 0 : dailyQuota);
    if (!Number.isInteger(quotaNum) || quotaNum < 0 || quotaNum > 1440) {
      setError(
        tr(
          'Укажите целое число минут от 0 до 1440',
          'Enter a whole number of minutes between 0 and 1440',
        ),
      );
      return;
    }
    const domainLines = parseLineList(blockedDomainsText);
    const domainErr = validateDomainLines(domainLines);
    if (domainErr) {
      setError(domainErr);
      return;
    }
    const domainSet = new Set(domainLines.map((d) => d.toLowerCase()));
    const syncedCategories = blockedCategories.filter((catKey) => {
      const preset = DOMAIN_PRESETS.find((p) => p.key === catKey);
      return !preset || preset.domains.some((d) => domainSet.has(d.toLowerCase()));
    });

    const payload: JsonRecord = {
      id,
      enabled,
      label: trimmedLabel,
      avatar,
      device_ips: deviceIps,
      safe_search: safeSearch,
      block_doh: blockDoh,
      daily_quota_minutes: quotaNum,
      used_minutes_today: asNumber(initial?.used_minutes_today, 0),
      paused_until_unix: asNumber(initial?.paused_until_unix, 0),
      blocked_categories: syncedCategories,
      blocked_domains: domainLines,
      schedule_ref: asString(initial?.schedule_ref, ''),
      notify,
    };

    setSaving(true);
    setError('');
    try {
      await endpoints.profiles.save(payload);
      showToast(
        isNew
          ? tr('Профиль создан', 'Profile created')
          : tr('Профиль обновлён', 'Profile updated'),
        'success',
      );
      onSaved();
      onClose();
    } catch (err) {
      setError(
        err instanceof Error ? err.message : tr('Ошибка сохранения профиля', 'Failed to save profile'),
      );
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="ty-schema-form">
      {error && (
        <div class="ty-form-row__error" role="alert">
          {error}
        </div>
      )}

      <SwitchRow id="ty-prof-enabled" label={tr('Включить профиль', 'Enable profile')} checked={enabled} onChange={setEnabled} />
      <FormRow
        htmlFor="ty-prof-avatar"
        label={tr('Значок профиля', 'Profile icon')}
        desc={tr('Выберите визуальный значок для этого профиля.', 'Choose a visual icon for this profile.')}
      >
        <Select id="ty-prof-avatar" value={avatar} options={avatarOptions} onChange={setAvatar} />
      </FormRow>
      <FormRow
        htmlFor="ty-prof-label"
        label={tr('Название профиля', 'Profile name')}
        desc={tr(
          'Например: Детский (Алиса и Тим), Подросток, Школьный ПК, Гости.',
          'e.g. Kids (Alice & Tim), Teenager, School PC, Guests.',
        )}
      >
        <input
          id="ty-prof-label"
          data-profile-label="true"
          type="text"
          class="ty-input"
          value={label}
          placeholder={tr('Например: Детский', 'e.g. Kids')}
          onInput={(ev) => setLabel((ev.currentTarget as HTMLInputElement).value)}
        />
      </FormRow>
      <FormRow
        label={tr('Назначенные устройства (MAC / IP)', 'Assigned devices (MAC / IP)')}
        desc={tr(
          'MAC-адреса сохраняют привязку даже при смене IP по DHCP.',
          'MAC addresses keep matching even if IP changes via DHCP.',
        )}
      >
        <SearchableMultiSelect
          values={deviceIps}
          choices={deviceChoices}
          allowCustom
          showChips
          onBeforeOpen={onRefreshDevices}
          placeholder={tr('192.168.1.150 или AA:BB:CC:DD:EE:FF', '192.168.1.150 or AA:BB:CC:DD:EE:FF')}
          onChange={setDeviceIps}
        />
      </FormRow>
      <FormRow
        htmlFor="ty-prof-quota"
        label={tr('Дневная квота (минут)', 'Daily screen time quota (minutes)')}
        desc={tr(
          'Общее разрешённое время использования сети в день для устройств этого профиля. По достижении квоты доступ ограничивается до полуночи. Введите 0 для снятия ограничения.',
          'Total allowed network usage per day for devices in this profile. When the quota is reached, access is restricted until midnight. Enter 0 for unlimited.',
        )}
      >
        <input
          id="ty-prof-quota"
          data-profile-quota="true"
          type="number"
          min={0}
          max={1440}
          class="ty-input ty-tabnum"
          value={dailyQuota}
          onInput={(ev) => setDailyQuota((ev.currentTarget as HTMLInputElement).value)}
        />
      </FormRow>
      <SwitchRow
        id="ty-prof-safesearch"
        label={tr('SafeSearch и безопасный режим YouTube', 'Enforce SafeSearch & YouTube Restricted')}
        desc={tr(
          'Принудительно включает SafeSearch в Google, Яндекс, Bing, DuckDuckGo и строгий безопасный режим YouTube через DNS для всех устройств профиля.',
          'Forces SafeSearch on Google, Yandex, Bing, DuckDuckGo and Strict Restricted Mode on YouTube via DNS rewrite for all devices in this profile.',
        )}
        checked={safeSearch}
        onChange={setSafeSearch}
      />
      <SwitchRow
        id="ty-prof-doh"
        label={tr('Ограничение Private DNS / DoH / DoT', 'Restrict Private DNS / DoH / DoT')}
        desc={tr(
          'Закрывает порт 853 (DNS-over-TLS) и ограничивает шифрованный DNS и Private Relay на смартфонах для устройств этого профиля.',
          'Restricts port 853 (DNS-over-TLS) and prevents encrypted DNS or Private Relay on smartphones for devices in this profile.',
        )}
        checked={blockDoh}
        onChange={setBlockDoh}
      />
      <FormRow
        htmlFor="ty-prof-domains"
        label={tr('Ограниченные домены (24/7)', 'Restricted domains (24/7)')}
        desc={tr(
          'Всегда ограничивать эти домены для всех устройств профиля. Вводите по одному домену на строку или используйте кнопки категорий.',
          'Always restrict these domains for all devices in this profile. Enter one domain per line or use category preset buttons.',
        )}
      >
        <div class="ty-row" style={{ flexWrap: 'wrap', gap: '4px', marginBottom: '6px' }}>
          {DOMAIN_PRESETS.map((preset) => (
            <button
              key={preset.key}
              type="button"
              class="btn btn-sm"
              title={preset.domains.join(', ')}
              onClick={() => applyPreset(preset.key, preset.domains)}
            >
              + {tr(preset.labelRu, preset.labelEn)}
            </button>
          ))}
        </div>
        <textarea
          id="ty-prof-domains"
          class="ty-textarea mono"
          rows={4}
          value={blockedDomainsText}
          placeholder={'tiktok.com\nroblox.com'}
          onInput={(ev) => setBlockedDomainsText((ev.currentTarget as HTMLTextAreaElement).value)}
        />
      </FormRow>
      <SwitchRow
        id="ty-prof-notify"
        label={tr('Уведомления в Telegram', 'Telegram alerts')}
        desc={tr(
          'Отправлять уведомления в Telegram при исчерпании дневной квоты или обращении к ограниченным сайтам.',
          'Send Telegram alerts when daily screen time is exhausted or restricted sites are accessed.',
        )}
        checked={notify}
        onChange={setNotify}
      />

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
