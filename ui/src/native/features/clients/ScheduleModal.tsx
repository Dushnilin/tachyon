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
import { entityId, entityLabel, makeId, parseLineList, parseStringList } from '../routes/types';
import {
  DOMAIN_PRESETS,
  getDayOptions,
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
    <div class="ty-stack">
      {error && (
        <div class="ty-form-row__error" role="alert">
          {error}
        </div>
      )}

      <div class="ty-form-row ty-form-row--switch">
        <label class="ty-form-row__label" for="ty-sched-enabled">
          {tr('Включить правило', 'Enable rule')}
        </label>
        <div class="ty-form-row__control">
          <Switch id="ty-sched-enabled" checked={enabled} onChange={setEnabled} />
        </div>
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-sched-label">
          {tr('Название правила', 'Rule name')}
        </label>
        <div class="ty-form-row__control">
          <input
            id="ty-sched-label"
            data-schedule-label="true"
            type="text"
            class="ty-input"
            value={label}
            placeholder={tr('Например: Ночной YouTube', 'e.g. Night YouTube')}
            onInput={(ev) => setLabel((ev.currentTarget as HTMLInputElement).value)}
          />
        </div>
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label">
          {tr('Семейные профили', 'Family profiles')}
        </label>
        <div class="ty-form-row__control">
          <SearchableMultiSelect
            values={profileRefs}
            choices={profileChoices}
            showChips
            placeholder={tr('Выберите профили...', 'Select profiles...')}
            onChange={setProfileRefs}
          />
        </div>
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label">
          {tr('Дополнительные устройства (IP / MAC)', 'Additional devices (IP / MAC)')}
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
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-sched-target">
          {tr('Область действия', 'Target scope')}
        </label>
        <div class="ty-form-row__control">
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
        </div>
      </div>

      {target === 'sections' && (
        <div class="ty-form-row">
          <label class="ty-form-row__label">{tr('Секции маршрутов', 'Routing sections')}</label>
          <div class="ty-form-row__control">
            <SearchableMultiSelect
              values={selectedSections}
              choices={sectionChoices}
              showChips
              onChange={setSelectedSections}
            />
          </div>
        </div>
      )}

      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-sched-action">
          {tr('Режим действия', 'Action mode')}
        </label>
        <div class="ty-form-row__control">
          <Select
            id="ty-sched-action"
            value={action}
            options={[
              { value: 'block', label: tr('Ограничивать в интервале', 'Restrict in interval') },
              { value: 'allow', label: tr('Разрешать ТОЛЬКО в интервале', 'Allow ONLY in interval') },
            ]}
            onChange={setAction}
          />
        </div>
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-sched-tmode">
          {tr('Режим времени', 'Active hours mode')}
        </label>
        <div class="ty-form-row__control">
          <Select
            id="ty-sched-tmode"
            value={timeMode}
            options={[
              { value: 'always', label: tr('Постоянно (24/7)', 'Always active (24/7)') },
              { value: 'interval', label: tr('По расписанию (интервал)', 'Scheduled hours (window)') },
            ]}
            onChange={setTimeMode}
          />
        </div>
      </div>

      {timeMode === 'interval' && (
        <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
          <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
            <label class="ty-form-row__label" for="ty-sched-start">
              {tr('Начало (ЧЧ:ММ)', 'Start (HH:MM)')}
            </label>
            <input
              id="ty-sched-start"
              data-schedule-start="true"
              type="text"
              class="ty-input mono"
              value={startTime}
              placeholder="22:00"
              onInput={(ev) => setStartTime((ev.currentTarget as HTMLInputElement).value)}
            />
          </div>
          <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
            <label class="ty-form-row__label" for="ty-sched-end">
              {tr('Конец (ЧЧ:ММ)', 'End (HH:MM)')}
            </label>
            <input
              id="ty-sched-end"
              data-schedule-end="true"
              type="text"
              class="ty-input mono"
              value={endTime}
              placeholder="08:00"
              onInput={(ev) => setEndTime((ev.currentTarget as HTMLInputElement).value)}
            />
          </div>
        </div>
      )}

      <div class="ty-form-row">
        <label class="ty-form-row__label">{tr('Дни недели', 'Days of week')}</label>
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
                {d.label.slice(0, 2)}
              </button>
            );
          })}
        </div>
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-sched-quota">
          {tr('Дневная квота (минут)', 'Daily quota (minutes)')}
        </label>
        <div class="ty-form-row__control">
          <input
            id="ty-sched-quota"
            type="number"
            min={0}
            max={1440}
            class="ty-input ty-tabnum"
            value={dailyQuota}
            onInput={(ev) => setDailyQuota((ev.currentTarget as HTMLInputElement).value)}
          />
        </div>
      </div>

      {target === 'domains' && (
        <>
          <div class="ty-form-row">
            <label class="ty-form-row__label" for="ty-sched-cmode">
              {tr('Режим списка доменов', 'Domain list mode')}
            </label>
            <div class="ty-form-row__control">
              <Select
                id="ty-sched-cmode"
                value={contentMode}
                options={[
                  { value: 'block', label: tr('Ограничить указанные', 'Restrict listed') },
                  { value: 'allow', label: tr('Разрешить только указанные', 'Allow only listed') },
                ]}
                onChange={setContentMode}
              />
            </div>
          </div>

          <div class="ty-form-row">
            <label class="ty-form-row__label" for="ty-sched-domains">
              {tr('Домены', 'Domains')}
            </label>
            <div class="ty-row" style={{ flexWrap: 'wrap', gap: '4px', marginBottom: '6px' }}>
              {DOMAIN_PRESETS.map((preset) => (
                <button
                  key={preset.key}
                  type="button"
                  class="btn btn-sm"
                  onClick={() => {
                    const merged = Array.from(
                      new Set([...parseLineList(blockedDomainsText), ...preset.domains]),
                    );
                    setBlockedDomainsText(merged.join('\n'));
                    setBlockedCategories((prev) =>
                      prev.includes(preset.key) ? prev : [...prev, preset.key],
                    );
                  }}
                >
                  + {tr(preset.labelRu, preset.labelEn)}
                </button>
              ))}
            </div>
            <div class="ty-form-row__control">
              <textarea
                id="ty-sched-domains"
                class="ty-textarea mono"
                rows={4}
                value={blockedDomainsText}
                placeholder={'youtube.com\ngooglevideo.com'}
                onInput={(ev) =>
                  setBlockedDomainsText((ev.currentTarget as HTMLTextAreaElement).value)
                }
              />
            </div>
          </div>
        </>
      )}

      <div class="ty-form-row ty-form-row--switch">
        <label class="ty-form-row__label" for="ty-sched-dns">
          {tr('Фильтрация на уровне DNS (NXDOMAIN)', 'Filter at DNS level (NXDOMAIN)')}
        </label>
        <div class="ty-form-row__control">
          <Switch id="ty-sched-dns" checked={dnsLevel} onChange={setDnsLevel} />
        </div>
      </div>

      <div class="ty-form-row ty-form-row--switch">
        <label class="ty-form-row__label" for="ty-sched-notify">
          {tr('Уведомления в Telegram', 'Notify in Telegram')}
        </label>
        <div class="ty-form-row__control">
          <Switch id="ty-sched-notify" checked={notify} onChange={setNotify} />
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
