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
import { entityId, entityLabel, makeId, parseLineList, parseStringList } from '../routes/types';
import {
  DOMAIN_PRESETS,
  getDayOptions,
  getDayShortLabel,
  isValidIpOrMac,
  isValidTimeHHMM,
} from './types';

export interface ScheduleModalProps {
  initial?: JsonRecord | null;
  profiles: JsonRecord[];
  sections: JsonRecord[];
  deviceChoices: MultiSelectChoice[];
  onClose: () => void;
  onSaved: () => void;
}

export function ScheduleModal({
  initial,
  profiles,
  sections,
  deviceChoices,
  onClose,
  onSaved,
}: ScheduleModalProps) {
  const isNew = !initial || !entityId(initial);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  const [id] = useState(() => (initial ? entityId(initial) : '') || makeId('sched'));
  const [enabled, setEnabled] = useState(() =>
    initial?.enabled === undefined ? true : asBool(initial.enabled, true),
  );
  const [label, setLabel] = useState(() => asString(initial?.label || initial?.name, ''));
  const [profileRefs, setProfileRefs] = useState<string[]>(() =>
    parseStringList(initial?.profile_refs ?? initial?.profile),
  );
  const [deviceIps, setDeviceIps] = useState<string[]>(() =>
    parseStringList(initial?.device_ips ?? initial?.device_ip),
  );
  const [target, setTarget] = useState(() => asString(initial?.target, 'domains'));
  const [selectedSections, setSelectedSections] = useState<string[]>(() =>
    parseStringList(initial?.sections),
  );
  const [action, setAction] = useState(() => asString(initial?.action, 'block'));
  const [timeMode, setTimeMode] = useState(() => {
    const rawMode = asString(initial?.time_mode, '');
    if (rawMode === 'always' || rawMode === 'interval') return rawMode;
    return asString(initial?.start_time) || asString(initial?.end_time) ? 'interval' : 'always';
  });
  const [startTime, setStartTime] = useState(() => asString(initial?.start_time, '22:00'));
  const [endTime, setEndTime] = useState(() => asString(initial?.end_time, '08:00'));
  const [days, setDays] = useState<string[]>(() => parseStringList(initial?.days));
  const [dailyQuota, setDailyQuota] = useState(() =>
    String(asNumber(initial?.daily_quota_minutes, 0)),
  );
  const [blockedDomainsText, setBlockedDomainsText] = useState(() =>
    parseStringList(initial?.blocked_domains).join('\n'),
  );
  const [blockedCategories, setBlockedCategories] = useState<string[]>(() =>
    parseStringList(initial?.blocked_categories),
  );
  const [contentMode, setContentMode] = useState(() => asString(initial?.mode, 'block'));
  const [dnsLevel, setDnsLevel] = useState(() => {
    if (initial?.dns_level === undefined || initial?.dns_level === '') return true;
    return asBool(initial.dns_level, true);
  });
  const [notify, setNotify] = useState(() => asBool(initial?.notify, false));

  const profileChoices: MultiSelectChoice[] = profiles.map((p) => ({
    value: entityId(p),
    label: entityLabel(p),
  }));
  const sectionChoices: MultiSelectChoice[] = sections.map((s) => ({
    value: entityId(s),
    label: entityLabel(s),
  }));
  const dayOptions = getDayOptions();

  const toggleDay = (dayVal: string) => {
    setDays((prev) =>
      prev.includes(dayVal) ? prev.filter((d) => d !== dayVal) : [...prev, dayVal],
    );
  };

  const handleSave = async () => {
    const invalidDev = deviceIps.find((d) => !isValidIpOrMac(d));
    if (invalidDev) {
      setError(tr(`Некорректный IP или MAC: ${invalidDev}`, `Invalid IP or MAC: ${invalidDev}`));
      return;
    }
    if (timeMode === 'interval') {
      if (!isValidTimeHHMM(startTime) || !isValidTimeHHMM(endTime)) {
        setError(tr('Формат времени: ЧЧ:ММ (например, 22:00)', 'Expected HH:MM format (e.g. 22:00)'));
        return;
      }
    }
    const quotaNum = Number(dailyQuota === '' ? 0 : dailyQuota);
    if (!Number.isInteger(quotaNum) || quotaNum < 0 || quotaNum > 1440) {
      setError(
        tr('Квота должна быть от 0 до 1440 минут', 'Quota must be between 0 and 1440 minutes'),
      );
      return;
    }

    const payload: JsonRecord = {
      id,
      enabled,
      label: label.trim() || id,
      profile_refs: profileRefs,
      device_ips: deviceIps,
      target,
      sections: target === 'sections' ? selectedSections : [],
      action,
      time_mode: timeMode,
      start_time: timeMode === 'interval' ? startTime.trim() : '',
      end_time: timeMode === 'interval' ? endTime.trim() : '',
      days,
      daily_quota_minutes: quotaNum,
      blocked_domains: target === 'domains' ? parseLineList(blockedDomainsText) : [],
      blocked_categories: target === 'domains' ? blockedCategories : [],
      mode: contentMode,
      dns_level: dnsLevel ? '1' : '0',
      notify,
    };

    setSaving(true);
    setError('');
    try {
      await endpoints.schedules.save(payload);
      showToast(
        isNew
          ? tr('Правило расписания создано', 'Schedule rule created')
          : tr('Правило расписания обновлено', 'Schedule rule updated'),
        'success',
      );
      onSaved();
      onClose();
    } catch (err) {
      setError(
        err instanceof Error ? err.message : tr('Ошибка сохранения правила', 'Failed to save rule'),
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

      <SwitchRow id="ty-sched-enabled" label={tr('Включить правило', 'Enable rule')} checked={enabled} onChange={setEnabled} />
      <FormRow htmlFor="ty-sched-label" label={tr('Название правила', 'Rule name')}>
        <input
          id="ty-sched-label"
          data-schedule-label="true"
          type="text"
          class="ty-input"
          value={label}
          placeholder={tr('Например: Ночной YouTube', 'e.g. Night YouTube')}
          onInput={(ev) => setLabel((ev.currentTarget as HTMLInputElement).value)}
        />
      </FormRow>
      <FormRow label={tr('Семейные профили', 'Family profiles')}>
        <SearchableMultiSelect
          values={profileRefs}
          choices={profileChoices}
          showChips
          placeholder={tr('Выберите профили...', 'Select profiles...')}
          onChange={setProfileRefs}
        />
      </FormRow>
      <FormRow label={tr('Дополнительные устройства (IP / MAC)', 'Additional devices (IP / MAC)')}>
        <SearchableMultiSelect
          values={deviceIps}
          choices={deviceChoices}
          allowCustom
          showChips
          placeholder={tr('192.168.1.150 или AA:BB:CC:DD:EE:FF', '192.168.1.150 or AA:BB:CC:DD:EE:FF')}
          onChange={setDeviceIps}
        />
      </FormRow>
      <FormRow htmlFor="ty-sched-target" label={tr('Область действия', 'Target scope')}>
        <Select
          id="ty-sched-target"
          value={target}
          options={[
            { value: 'domains', label: tr('Указанные домены', 'Specified domains') },
            { value: 'all', label: tr('Весь интернет', 'All internet') },
            { value: 'sections', label: tr('Выбранные секции маршрутов', 'Specific routing sections') },
          ]}
          onChange={setTarget}
        />
      </FormRow>
      {target === 'sections' && (
        <FormRow label={tr('Секции маршрутов', 'Routing sections')}>
          <SearchableMultiSelect values={selectedSections} choices={sectionChoices} showChips onChange={setSelectedSections} />
        </FormRow>
      )}
      <FormRow htmlFor="ty-sched-action" label={tr('Режим действия', 'Action mode')}>
        <Select
          id="ty-sched-action"
          value={action}
          options={[
            { value: 'block', label: tr('Ограничивать в интервале', 'Restrict in interval') },
            { value: 'allow', label: tr('Разрешать ТОЛЬКО в интервале', 'Allow ONLY in interval') },
          ]}
          onChange={setAction}
        />
      </FormRow>
      <FormRow htmlFor="ty-sched-tmode" label={tr('Режим времени', 'Active hours mode')}>
        <Select
          id="ty-sched-tmode"
          value={timeMode}
          options={[
            { value: 'always', label: tr('Постоянно (24/7)', 'Always active (24/7)') },
            { value: 'interval', label: tr('По расписанию (интервал)', 'Scheduled hours (window)') },
          ]}
          onChange={setTimeMode}
        />
      </FormRow>
      {timeMode === 'interval' && (
        <>
          <FormRow htmlFor="ty-sched-start" label={tr('Начало (ЧЧ:ММ)', 'Start (HH:MM)')}>
            <input
              id="ty-sched-start"
              data-schedule-start="true"
              type="text"
              class="ty-input mono"
              value={startTime}
              placeholder="22:00"
              onInput={(ev) => setStartTime((ev.currentTarget as HTMLInputElement).value)}
            />
          </FormRow>
          <FormRow htmlFor="ty-sched-end" label={tr('Конец (ЧЧ:ММ)', 'End (HH:MM)')}>
            <input
              id="ty-sched-end"
              data-schedule-end="true"
              type="text"
              class="ty-input mono"
              value={endTime}
              placeholder="08:00"
              onInput={(ev) => setEndTime((ev.currentTarget as HTMLInputElement).value)}
            />
          </FormRow>
        </>
      )}
      <FormRow label={tr('Дни недели', 'Days of week')}>
        <div class="ty-row" style={{ flexWrap: 'wrap', gap: '4px' }}>
          {dayOptions.map((d) => {
            const active = days.includes(d.value);
            return (
              <button
                key={d.value}
                type="button"
                class={`btn btn-sm ${active ? 'btn-primary' : ''}`}
                aria-pressed={active}
                onClick={() => toggleDay(d.value)}
              >
                {getDayShortLabel(d.value)}
              </button>
            );
          })}
        </div>
      </FormRow>
      <FormRow htmlFor="ty-sched-quota" label={tr('Дневная квота (минут)', 'Daily quota (minutes)')}>
        <input
          id="ty-sched-quota"
          type="number"
          min={0}
          max={1440}
          class="ty-input ty-tabnum"
          value={dailyQuota}
          onInput={(ev) => setDailyQuota((ev.currentTarget as HTMLInputElement).value)}
        />
      </FormRow>
      {target === 'domains' && (
        <>
          <FormRow htmlFor="ty-sched-cmode" label={tr('Режим списка доменов', 'Domain list mode')}>
            <Select
              id="ty-sched-cmode"
              value={contentMode}
              options={[
                { value: 'block', label: tr('Ограничить указанные', 'Restrict listed') },
                { value: 'allow', label: tr('Разрешить только указанные', 'Allow only listed') },
              ]}
              onChange={setContentMode}
            />
          </FormRow>
          <FormRow htmlFor="ty-sched-domains" label={tr('Домены', 'Domains')}>
            <div class="ty-row" style={{ flexWrap: 'wrap', gap: '4px', marginBottom: '6px' }}>
              {DOMAIN_PRESETS.map((preset) => (
                <button
                  key={preset.key}
                  type="button"
                  class="btn btn-sm"
                  onClick={() => {
                    const merged = Array.from(new Set([...parseLineList(blockedDomainsText), ...preset.domains]));
                    setBlockedDomainsText(merged.join('\n'));
                    setBlockedCategories((prev) => (prev.includes(preset.key) ? prev : [...prev, preset.key]));
                  }}
                >
                  + {tr(preset.labelRu, preset.labelEn)}
                </button>
              ))}
            </div>
            <textarea
              id="ty-sched-domains"
              class="ty-textarea mono"
              rows={4}
              value={blockedDomainsText}
              placeholder={'youtube.com\ngooglevideo.com'}
              onInput={(ev) => setBlockedDomainsText((ev.currentTarget as HTMLTextAreaElement).value)}
            />
          </FormRow>
        </>
      )}
      <SwitchRow id="ty-sched-dns" label={tr('Фильтрация на уровне DNS (NXDOMAIN)', 'Filter at DNS level (NXDOMAIN)')} checked={dnsLevel} onChange={setDnsLevel} />
      <SwitchRow id="ty-sched-notify" label={tr('Уведомления в Telegram', 'Notify in Telegram')} checked={notify} onChange={setNotify} />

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
