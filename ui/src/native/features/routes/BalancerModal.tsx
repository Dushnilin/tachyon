import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { DynamicList } from '../../components/DynamicList';
import { ModalActions } from '../../components/Modal';
import { SearchableMultiSelect } from '../../components/SearchableMultiSelect';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import {
  COMMON_COUNTRY_CHOICES,
  PORT_FILTER_CHOICES,
  PROTOCOL_FILTER_CHOICES,
  SECURITY_FILTER_CHOICES,
  TRANSPORT_FILTER_CHOICES,
  entityId,
  getBalancerModes,
  makeId,
  parseStringList,
} from './types';

export interface BalancerModalProps {
  initial?: JsonRecord | null;
  onClose: () => void;
  onSaved: () => void;
}

export function BalancerModal({ initial, onClose, onSaved }: BalancerModalProps) {
  const isNew = !initial || !entityId(initial);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  const [draft, setDraft] = useState<JsonRecord>(() => {
    const base: JsonRecord = initial ? { ...initial } : {};
    return {
      ...base,
      id: entityId(base) || makeId('bal'),
      enabled: base.enabled === undefined ? true : asBool(base.enabled, true),
      name: asString(base.name || base.label, ''),
      balancer_type: asString(base.balancer_type, 'urltest').toLowerCase(),
      mode: asString(base.mode, 'least_test').toLowerCase(),
      testing_url: asString(base.testing_url, 'https://www.gstatic.com/generate_204'),
      testing_urls: parseStringList(base.testing_urls),
      check_interval: asNumber(base.check_interval, 180),
      check_timeout: asString(base.check_timeout, ''),
      recovery_check_interval: asString(base.recovery_check_interval, ''),
      tolerance: asNumber(base.tolerance, 50),
      passive_check: base.passive_check === undefined ? true : asBool(base.passive_check, true),
      early_abort_threshold: asNumber(base.early_abort_threshold, 0),
      interrupt_exist_connections: asBool(base.interrupt_exist_connections, false),
      pick_fastest: asBool(base.pick_fastest, false),
      switch_to_faster_same_priority: asBool(base.switch_to_faster_same_priority, false),
      outbound_group_levels: parseStringList(base.outbound_group_levels),
      filter_mode: asString(base.filter_mode, ''),
      include_country_flags: parseStringList(base.include_country_flags),
      exclude_country_flags: parseStringList(base.exclude_country_flags),
      include_protocols: parseStringList(base.include_protocols),
      exclude_protocols: parseStringList(base.exclude_protocols),
      include_transports: parseStringList(base.include_transports),
      include_security_types: parseStringList(base.include_security_types),
      include_ports: parseStringList(base.include_ports),
      include_name_regex: asString(base.include_name_regex, ''),
      exclude_name_regex: asString(base.exclude_name_regex, ''),
    };
  });

  const patch = (partial: JsonRecord) => setDraft((prev) => ({ ...prev, ...partial }));
  const btype = asString(draft.balancer_type, 'urltest');

  const handleSave = async () => {
    const name = asString(draft.name).trim();
    if (!name) {
      setError(tr('Укажите название балансировщика.', 'Balancer name is required.'));
      return;
    }
    setSaving(true);
    setError('');
    try {
      const payload: JsonRecord = {
        ...draft,
        name,
        balancer_type: btype,
        check_interval: Number(draft.check_interval) || 180,
        tolerance: Number(draft.tolerance) || 50,
        early_abort_threshold: Number(draft.early_abort_threshold) || 0,
      };
      const resp = await endpoints.balancers.save(payload);
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Не удалось сохранить балансировщик', 'Failed to save balancer')));
        return;
      }
      showToast(
        isNew ? tr('Балансировщик создан', 'Balancer created') : tr('Балансировщик сохранён', 'Balancer saved'),
        'success',
      );
      onSaved();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="ty-stack">
      {error && (
        <div
          role="alert"
          style={{
            padding: '8px 10px',
            borderRadius: 'var(--r-btn)',
            background: 'var(--danger-soft)',
            border: '1px solid var(--danger-border)',
            color: 'var(--danger)',
            fontSize: '12px',
          }}
        >
          {error}
        </div>
      )}

      <div style={{ display: 'flex', gap: '16px', flexWrap: 'wrap' }}>
        <Switch
          checked={asBool(draft.enabled, true)}
          label={tr('Включён', 'Enabled')}
          onChange={(next) => patch({ enabled: next })}
        />
        <Switch
          checked={asBool(draft.passive_check, true)}
          label={tr('Пассивная проверка', 'Passive check')}
          onChange={(next) => patch({ passive_check: next })}
        />
        <Switch
          checked={asBool(draft.interrupt_exist_connections, false)}
          label={tr('Прерывать старые соединения', 'Interrupt existing connections')}
          onChange={(next) => patch({ interrupt_exist_connections: next })}
        />
      </div>

      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(210px, 1fr))', gap: '10px' }}>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Название', 'Name')}</span>
          <input
            type="text"
            class="ty-input"
            data-field="name"
            value={asString(draft.name)}
            onInput={(e) => patch({ name: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>

        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Тип', 'Type')}</span>
          <Select
            value={btype}
            onChange={(val) =>
              patch({
                balancer_type: val,
                mode: val === 'priority' ? 'priority' : 'least_test',
              })
            }
            options={[
              { value: 'urltest', label: 'URLTest (минимальная задержка)' },
              { value: 'priority', label: 'Priority (уровни приоритета)' },
            ]}
          />
        </label>

        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Стратегия выбора', 'Selection strategy')}</span>
          <Select
            value={asString(draft.mode, btype === 'priority' ? 'priority' : 'least_test')}
            onChange={(val) => patch({ mode: val })}
            options={getBalancerModes()}
          />
        </label>
      </div>

      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))', gap: '10px' }}>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>Testing URL</span>
          <input
            type="text"
            class="ty-input"
            value={asString(draft.testing_url)}
            onInput={(e) => patch({ testing_url: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Интервал проверки (с)', 'Check interval (s)')}</span>
          <input
            type="number"
            min={5}
            class="ty-input"
            data-field="check_interval"
            value={asNumber(draft.check_interval, 180)}
            onInput={(e) => patch({ check_interval: Number((e.currentTarget as HTMLInputElement).value) || 180 })}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Допуск задержки (мс)', 'Tolerance (ms)')}</span>
          <input
            type="number"
            min={0}
            class="ty-input"
            data-field="tolerance"
            value={asNumber(draft.tolerance, 50)}
            onInput={(e) => patch({ tolerance: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Таймаут проверки', 'Check timeout')}</span>
          <input
            type="text"
            class="ty-input"
            value={asString(draft.check_timeout)}
            placeholder="5s"
            onInput={(e) => patch({ check_timeout: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>
      </div>

      {btype === 'priority' && (
        <div class="ty-stack" style={{ gap: '6px' }}>
          <div style={{ display: 'flex', gap: '16px', flexWrap: 'wrap' }}>
            <Switch
              checked={asBool(draft.pick_fastest, false)}
              label={tr('Выбирать самый быстрый в уровне', 'Pick fastest in tier')}
              onChange={(next) => patch({ pick_fastest: next })}
            />
            <Switch
              checked={asBool(draft.switch_to_faster_same_priority, false)}
              label={tr('Переключаться на более быстрый того же приоритета', 'Switch to faster same priority')}
              onChange={(next) => patch({ switch_to_faster_same_priority: next })}
            />
          </div>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>
            {tr('Уровни приоритета (outbound_group_levels)', 'Priority tiers (outbound_group_levels)')}
          </span>
          <DynamicList
            values={parseStringList(draft.outbound_group_levels)}
            placeholder="src_primary"
            onChange={(next) => patch({ outbound_group_levels: next })}
          />
        </div>
      )}

      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
        <div class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Включить страны', 'Include countries')}</span>
          <SearchableMultiSelect
            values={parseStringList(draft.include_country_flags)}
            choices={COMMON_COUNTRY_CHOICES}
            showChips
            allowCustom
            onChange={(next) => patch({ include_country_flags: next })}
          />
        </div>
        <div class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Исключить страны', 'Exclude countries')}</span>
          <SearchableMultiSelect
            values={parseStringList(draft.exclude_country_flags)}
            choices={COMMON_COUNTRY_CHOICES}
            showChips
            allowCustom
            onChange={(next) => patch({ exclude_country_flags: next })}
          />
        </div>
        <div class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Протоколы', 'Protocols')}</span>
          <SearchableMultiSelect
            values={parseStringList(draft.include_protocols)}
            choices={PROTOCOL_FILTER_CHOICES}
            showChips
            onChange={(next) => patch({ include_protocols: next })}
          />
        </div>
        <div class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Транспорты', 'Transports')}</span>
          <SearchableMultiSelect
            values={parseStringList(draft.include_transports)}
            choices={TRANSPORT_FILTER_CHOICES}
            showChips
            onChange={(next) => patch({ include_transports: next })}
          />
        </div>
        <div class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>TLS / Security</span>
          <SearchableMultiSelect
            values={parseStringList(draft.include_security_types)}
            choices={SECURITY_FILTER_CHOICES}
            showChips
            onChange={(next) => patch({ include_security_types: next })}
          />
        </div>
        <div class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Порты', 'Ports')}</span>
          <SearchableMultiSelect
            values={parseStringList(draft.include_ports)}
            choices={PORT_FILTER_CHOICES}
            showChips
            allowCustom
            onChange={(next) => patch({ include_ports: next })}
          />
        </div>
      </div>

      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Regex включения', 'Include name regex')}</span>
          <input
            type="text"
            class="ty-input"
            style={{ fontFamily: 'var(--mono)' }}
            value={asString(draft.include_name_regex)}
            onInput={(e) => patch({ include_name_regex: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Regex исключения', 'Exclude name regex')}</span>
          <input
            type="text"
            class="ty-input"
            style={{ fontFamily: 'var(--mono)' }}
            value={asString(draft.exclude_name_regex)}
            onInput={(e) => patch({ exclude_name_regex: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>
      </div>

      <ModalActions>
        <button type="button" class="btn" onClick={onClose}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button
          type="button"
          class="btn btn-primary"
          disabled={saving}
          onClick={() => void handleSave()}
        >
          {saving ? tr('Сохранение…', 'Saving…') : tr('Сохранить', 'Save')}
        </button>
      </ModalActions>
    </div>
  );
}
