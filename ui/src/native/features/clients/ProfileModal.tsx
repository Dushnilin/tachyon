import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { ModalActions } from '../../components/Modal';
import {
  SearchableMultiSelect,
  type MultiSelectChoice,
} from '../../components/SearchableMultiSelect';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import { entityId, makeId, parseLineList, parseStringList } from '../routes/types';
import { DOMAIN_PRESETS, getAvatarPresets, isValidIpOrMac } from './types';

export interface ProfileModalProps {
  initial?: JsonRecord | null;
  deviceChoices: MultiSelectChoice[];
  onClose: () => void;
  onSaved: () => void;
}

export function ProfileModal({
  initial,
  deviceChoices,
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
      blocked_categories: blockedCategories,
      blocked_domains: parseLineList(blockedDomainsText),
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
    <div class="ty-stack">
      {error && (
        <div class="ty-form-row__error" role="alert">
          {error}
        </div>
      )}

      <div class="ty-form-row ty-form-row--switch">
        <label class="ty-form-row__label" for="ty-prof-enabled">
          {tr('Включить профиль', 'Enable profile')}
        </label>
        <div class="ty-form-row__control">
          <Switch id="ty-prof-enabled" checked={enabled} onChange={setEnabled} />
        </div>
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-prof-avatar">
          {tr('Значок профиля', 'Profile icon')}
        </label>
        <div class="ty-form-row__control">
          <Select id="ty-prof-avatar" value={avatar} options={avatarOptions} onChange={setAvatar} />
        </div>
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-prof-label">
          {tr('Название профиля', 'Profile name')}
        </label>
        <div class="ty-form-row__control">
          <input
            id="ty-prof-label"
            data-profile-label="true"
            type="text"
            class="ty-input"
            value={label}
            placeholder={tr('Например: Детский', 'e.g. Kids')}
            onInput={(ev) => setLabel((ev.currentTarget as HTMLInputElement).value)}
          />
        </div>
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label">
          {tr('Назначенные устройства (MAC / IP)', 'Assigned devices (MAC / IP)')}
        </label>
        <div class="ty-form-row__control">
          <SearchableMultiSelect
            values={deviceIps}
            choices={deviceChoices}
            allowCustom
            showChips
            placeholder="192.168.1.150 or AA:BB:CC:DD:EE:FF"
            onChange={setDeviceIps}
          />
        </div>
        <div class="ty-form-row__desc">
          {tr(
            'MAC-адреса сохраняют привязку даже при смене IP по DHCP.',
            'MAC addresses keep matching even if IP changes via DHCP.',
          )}
        </div>
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-prof-quota">
          {tr('Дневная квота (минут)', 'Daily screen time quota (minutes)')}
        </label>
        <div class="ty-form-row__control">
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
        </div>
        <div class="ty-form-row__desc">
          {tr('0 — без ограничений.', '0 for unlimited.')}
        </div>
      </div>

      <div class="ty-form-row ty-form-row--switch">
        <label class="ty-form-row__label" for="ty-prof-safesearch">
          {tr('SafeSearch и безопасный режим YouTube', 'Enforce SafeSearch & YouTube Restricted')}
        </label>
        <div class="ty-form-row__control">
          <Switch id="ty-prof-safesearch" checked={safeSearch} onChange={setSafeSearch} />
        </div>
      </div>

      <div class="ty-form-row ty-form-row--switch">
        <label class="ty-form-row__label" for="ty-prof-doh">
          {tr('Фильтр шифрованного DNS (DoH / DoT)', 'Filter encrypted DNS (DoH / DoT)')}
        </label>
        <div class="ty-form-row__control">
          <Switch id="ty-prof-doh" checked={blockDoh} onChange={setBlockDoh} />
        </div>
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-prof-domains">
          {tr('Ограниченные домены (24/7)', 'Restricted domains (24/7)')}
        </label>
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
        <div class="ty-form-row__control">
          <textarea
            id="ty-prof-domains"
            class="ty-textarea mono"
            rows={4}
            value={blockedDomainsText}
            placeholder={'tiktok.com\nroblox.com'}
            onInput={(ev) =>
              setBlockedDomainsText((ev.currentTarget as HTMLTextAreaElement).value)
            }
          />
        </div>
      </div>

      <div class="ty-form-row ty-form-row--switch">
        <label class="ty-form-row__label" for="ty-prof-notify">
          {tr('Уведомления в Telegram', 'Telegram alerts')}
        </label>
        <div class="ty-form-row__control">
          <Switch id="ty-prof-notify" checked={notify} onChange={setNotify} />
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
