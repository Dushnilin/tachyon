import { useMemo, useState } from 'preact/hooks';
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
  entityLabel,
  getBalancerModes,
  makeId,
  parseStringList,
} from './types';

export interface BalancerModalProps {
  initial?: JsonRecord | null;
  allSections?: JsonRecord[];
  onClose: () => void;
  onSaved: () => void;
}

interface PriorityTierDraft {
  name: string;
  direct: boolean;
  filter_mode: string;
  include_countries: string[];
  exclude_countries: string[];
  include_servers: string[];
  exclude_servers: string[];
  include_regex: string;
  exclude_regex: string;
}

function normalizePriorityTiers(raw: unknown): PriorityTierDraft[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((item): item is JsonRecord => Boolean(item) && typeof item === 'object')
    .map((item, idx) => ({
      name: asString(item.name, `${tr('Уровень', 'Tier')} ${idx + 1}`),
      direct: asBool(item.direct, false),
      filter_mode: asString(item.filter_mode, 'include'),
      include_countries: parseStringList(item.include_countries),
      exclude_countries: parseStringList(item.exclude_countries),
      include_servers: parseStringList(item.include_servers),
      exclude_servers: parseStringList(item.exclude_servers),
      include_regex: asString(item.include_regex, ''),
      exclude_regex: asString(item.exclude_regex, ''),
    }));
}

export function BalancerModal({ initial, allSections, onClose, onSaved }: BalancerModalProps) {
  const isNew = !initial || !entityId(initial);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [countryInputs, setCountryInputs] = useState<Record<number, string>>({});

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
      multi_url_strategy: asString(base.multi_url_strategy, ''),
      health_urls: parseStringList(base.health_urls),
      check_interval: asNumber(base.check_interval, 180),
      check_timeout: asString(base.check_timeout, ''),
      recovery_check_interval: asString(base.recovery_check_interval, ''),
      active_check_interval: asString(base.active_check_interval, ''),
      urltest_active_check_interval: asString(base.urltest_active_check_interval, ''),
      fastest_check_interval: asString(base.fastest_check_interval, ''),
      idle_timeout: asString(base.idle_timeout, ''),
      check_interval_jitter: asNumber(base.check_interval_jitter, 0),
      expected_status_by_url:
        base.expected_status_by_url && typeof base.expected_status_by_url === 'object'
          ? base.expected_status_by_url
          : {},
      sticky_hash: asString(base.sticky_hash, ''),
      balancer_pool: parseStringList(base.balancer_pool),
      quota_mib: asNumber(base.quota_mib, 0),
      tolerance: asNumber(base.tolerance, 50),
      passive_check: base.passive_check === undefined ? true : asBool(base.passive_check, true),
      early_abort:
        base.early_abort === true || base.early_abort === '1'
          ? true
          : base.early_abort === false || base.early_abort === '0'
            ? false
            : null,
      early_abort_threshold: asNumber(base.early_abort_threshold, 0),
      early_abort_quarantine: asString(base.early_abort_quarantine, ''),
      interrupt_exist_connections: asBool(base.interrupt_exist_connections, false),
      pick_fastest: asBool(base.pick_fastest, false),
      switch_to_faster_same_priority: asBool(base.switch_to_faster_same_priority, false),
      outbound_group_levels: parseStringList(base.outbound_group_levels),
      priority_levels: normalizePriorityTiers(base.priority_levels),
      filter_mode: asString(base.filter_mode, ''),
      include_country_flags: parseStringList(base.include_country_flags),
      exclude_country_flags: parseStringList(base.exclude_country_flags),
      include_protocols: parseStringList(base.include_protocols),
      exclude_protocols: parseStringList(base.exclude_protocols),
      include_transports: parseStringList(base.include_transports),
      exclude_transports: parseStringList(base.exclude_transports),
      include_security_types: parseStringList(base.include_security_types),
      exclude_security_types: parseStringList(base.exclude_security_types),
      include_ports: parseStringList(base.include_ports),
      exclude_ports: parseStringList(base.exclude_ports),
      include_prefixes: parseStringList(base.include_prefixes),
      exclude_prefixes: parseStringList(base.exclude_prefixes),
      include_name_regex: asString(base.include_name_regex, ''),
      exclude_name_regex: asString(base.exclude_name_regex, ''),
    };
  });

  const patch = (partial: JsonRecord) => setDraft((prev) => ({ ...prev, ...partial }));
  const btype = asString(draft.balancer_type, 'urltest');
  const currentId = entityId(draft);
  const linkedSections = useMemo(() => {
    if (isNew || !currentId || !Array.isArray(allSections)) return [];
    return allSections.filter((sec) => parseStringList(sec.balancer_refs).includes(currentId));
  }, [allSections, currentId, isNew]);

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
        check_interval_jitter: Math.max(0, Math.floor(Number(draft.check_interval_jitter) || 0)),
        tolerance: Number(draft.tolerance) || 50,
        quota_mib: Math.max(0, Math.floor(Number(draft.quota_mib) || 0)),
        early_abort_threshold: Number(draft.early_abort_threshold) || 0,
      };
      if (payload.early_abort === null || payload.early_abort === '') {
        delete payload.early_abort;
      }
      delete payload.label;
      delete payload.interval_secs;
      delete payload.tolerance_ms;
      delete payload.probe_url;
      delete payload.sticky_hash_field;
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

      <div class="ty-form-grid">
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

      <div class="ty-form-grid">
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
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Интервал восстановления', 'Recovery interval')}</span>
          <input
            type="text"
            class="ty-input"
            data-field="recovery_check_interval"
            value={asString(draft.recovery_check_interval)}
            placeholder="30s"
            onInput={(e) => patch({ recovery_check_interval: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Порог раннего сброса', 'Early-abort threshold')}</span>
          <input
            type="number"
            min={0}
            class="ty-input"
            data-field="early_abort_threshold"
            value={asNumber(draft.early_abort_threshold, 0) || ''}
            placeholder="0"
            onInput={(e) =>
              patch({ early_abort_threshold: Number((e.currentTarget as HTMLInputElement).value) || 0 })
            }
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Карантин раннего сброса', 'Early-abort quarantine')}</span>
          <input
            type="text"
            class="ty-input mono"
            data-field="early_abort_quarantine"
            value={asString(draft.early_abort_quarantine)}
            placeholder="5m"
            onInput={(e) => patch({ early_abort_quarantine: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>
        {btype === 'urltest' ? (
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{tr('Интервал активной проверки', 'Active Check Interval')}</span>
            <input
              type="text"
              class="ty-input mono"
              data-field="urltest_active_check_interval"
              value={asString(draft.urltest_active_check_interval)}
              placeholder={tr('Отключено (например: 10s)', 'Disabled (e.g. 10s)')}
              onInput={(e) => patch({ urltest_active_check_interval: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
        ) : (
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{tr('Активный интервал', 'Active check interval')}</span>
            <input
              type="text"
              class="ty-input mono"
              data-field="active_check_interval"
              value={asString(draft.active_check_interval)}
              placeholder="60s"
              onInput={(e) => patch({ active_check_interval: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
        )}
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Быстрый интервал', 'Fastest check interval')}</span>
          <input
            type="text"
            class="ty-input mono"
            data-field="fastest_check_interval"
            value={asString(draft.fastest_check_interval)}
            placeholder="30s"
            onInput={(e) => patch({ fastest_check_interval: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Таймаут простоя (idle)', 'Idle timeout')}</span>
          <input
            type="text"
            class="ty-input mono"
            data-field="idle_timeout"
            value={asString(draft.idle_timeout)}
            placeholder="30m"
            onInput={(e) => patch({ idle_timeout: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Разброс интервала, сек (jitter)', 'Check interval jitter (s)')}</span>
          <Select
            value={String(asNumber(draft.check_interval_jitter, 0))}
            onChange={(val) => patch({ check_interval_jitter: Math.max(0, Math.floor(Number(val) || 0)) })}
            options={[
              { value: '0', label: tr('Без разброса (0 с)', 'None (0s)') },
              { value: '15', label: '15 s' },
              { value: '30', label: '30 s' },
              { value: '60', label: '60 s' },
            ]}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>early_abort</span>
          <Select
            value={draft.early_abort === true ? '1' : draft.early_abort === false ? '0' : ''}
            onChange={(val) => patch({ early_abort: val === '1' ? true : val === '0' ? false : null })}
            options={[
              { value: '', label: tr('По умолчанию', 'Default') },
              { value: '1', label: tr('Включено', 'Enabled') },
              { value: '0', label: tr('Отключено', 'Disabled') },
            ]}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>Sticky Hash</span>
          <input
            type="text"
            class="ty-input mono"
            data-field="sticky_hash"
            value={asString(draft.sticky_hash)}
            placeholder="source_ip,domain"
            onInput={(e) => patch({ sticky_hash: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Квота (MiB)', 'Quota (MiB)')}</span>
          <input
            type="number"
            min={0}
            class="ty-input ty-tabnum"
            data-field="quota_mib"
            value={asNumber(draft.quota_mib, 0) || ''}
            placeholder="0"
            onInput={(e) => patch({ quota_mib: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Стратегия нескольких URL', 'Multi-URL strategy')}</span>
          <Select
            value={asString(draft.multi_url_strategy)}
            onChange={(val) => patch({ multi_url_strategy: val })}
            options={[
              { value: '', label: tr('По умолчанию', 'Default') },
              { value: 'fastest', label: 'fastest' },
              { value: 'all', label: 'all' },
              { value: 'any', label: 'any' },
              { value: 'majority', label: 'majority' },
            ]}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Режим фильтров', 'Filter mode')}</span>
          <Select
            value={asString(draft.filter_mode)}
            onChange={(val) => patch({ filter_mode: val })}
            options={[
              { value: '', label: tr('По умолчанию', 'Default') },
              { value: 'include', label: 'include' },
              { value: 'exclude', label: 'exclude' },
              { value: 'mixed', label: 'mixed' },
            ]}
          />
        </label>
      </div>

      <div class="ty-form-grid">
        <div class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>
            {tr('Дополнительные Testing URL (testing_urls)', 'Additional testing URLs (testing_urls)')}
          </span>
          <div data-field="testing_urls">
            <DynamicList
              values={parseStringList(draft.testing_urls)}
              placeholder="https://cp.cloudflare.com/generate_204"
              onChange={(next) => patch({ testing_urls: next })}
            />
          </div>
        </div>
        <div class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>
            {tr('Health URL (health_urls)', 'Health URLs (health_urls)')}
          </span>
          <div data-field="health_urls">
            <DynamicList
              values={parseStringList(draft.health_urls)}
              placeholder="https://www.gstatic.com/generate_204"
              onChange={(next) => patch({ health_urls: next })}
            />
          </div>
        </div>
        <div class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>
            {tr('Пул балансировщика (balancer_pool)', 'Balancer pool (balancer_pool)')}
          </span>
          <div data-field="balancer_pool">
            <DynamicList
              values={parseStringList(draft.balancer_pool)}
              placeholder="src_main"
              onChange={(next) => patch({ balancer_pool: next })}
            />
          </div>
        </div>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>
            {tr('Коды ответа по URL (expected_status_by_url)', 'Expected status by URL')}
          </span>
          <textarea
            class="ty-textarea mono"
            rows={2}
            data-field="expected_status_by_url"
            placeholder="https://www.gstatic.com/generate_204=200,204"
            value={Object.entries((draft.expected_status_by_url ?? {}) as Record<string, unknown>)
              .map(([u, codes]) => `${u}=${Array.isArray(codes) ? codes.join(',') : String(codes ?? '')}`)
              .join('\n')}
            onInput={(e) => {
              const map: Record<string, number[]> = {};
              for (const line of (e.currentTarget as HTMLTextAreaElement).value.split(/\r?\n/)) {
                const idx = line.indexOf('=');
                if (idx <= 0) continue;
                const url = line.slice(0, idx).trim();
                const codes = line
                  .slice(idx + 1)
                  .split(',')
                  .map((c) => Number(c.trim()))
                  .filter((n) => Number.isInteger(n) && n >= 100 && n <= 599);
                if (url && codes.length) map[url] = codes;
              }
              patch({ expected_status_by_url: map });
            }}
          />
        </label>
      </div>

      {btype === 'priority' && (
        <div class="ty-stack" style={{ gap: '8px' }}>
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

          <div class="ty-stack" style={{ gap: '6px' }} data-field="priority_levels">
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: '8px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>
                {tr('Правила уровней (priority_levels)', 'Priority level rules (priority_levels)')}
              </span>
              <button
                type="button"
                class="btn btn-sm"
                data-add-priority-tier
                onClick={() => {
                  const tiers = normalizePriorityTiers(draft.priority_levels);
                  patch({
                    priority_levels: [
                      ...tiers,
                      {
                        name: `${tr('Уровень', 'Tier')} ${tiers.length + 1}`,
                        direct: false,
                        filter_mode: 'include',
                        include_countries: [],
                        exclude_countries: [],
                        include_servers: [],
                        exclude_servers: [],
                        include_regex: '',
                        exclude_regex: '',
                      },
                    ],
                  });
                }}
              >
                + {tr('Добавить уровень', 'Add tier')}
              </button>
            </div>
            {normalizePriorityTiers(draft.priority_levels).map((tier, idx) => {
              const updateTier = (partial: Partial<PriorityTierDraft>) => {
                const next = normalizePriorityTiers(draft.priority_levels).map((t, i) =>
                  i === idx ? { ...t, ...partial } : t,
                );
                patch({ priority_levels: next });
              };
              return (
                <div key={idx} class="ty-priority-tier" style={{ flexWrap: 'wrap' }}>
                  <input
                    type="text"
                    class="ty-input"
                    style={{ flex: '1 1 130px' }}
                    value={tier.name}
                    placeholder={tr('Название уровня', 'Tier name')}
                    onInput={(e) => updateTier({ name: (e.currentTarget as HTMLInputElement).value })}
                  />
                  <select
                    class="ty-select"
                    style={{ width: 'auto', minWidth: '120px' }}
                    value={tier.filter_mode}
                    onChange={(e) =>
                      updateTier({ filter_mode: (e.currentTarget as HTMLSelectElement).value })
                    }
                  >
                    <option value="include">include</option>
                    <option value="exclude">exclude</option>
                    <option value="mixed">mixed</option>
                    <option value="all_remaining">all_remaining</option>
                  </select>
                  <input
                    type="text"
                    class="ty-input"
                    style={{ flex: '1 1 120px' }}
                    value={countryInputs[idx] ?? tier.include_countries.join(', ')}
                    placeholder="NL, DE"
                    onInput={(e) => {
                      const rawVal = (e.currentTarget as HTMLInputElement).value;
                      setCountryInputs((prev) => ({ ...prev, [idx]: rawVal }));
                      updateTier({
                        include_countries: parseStringList(rawVal),
                      });
                    }}
                    onBlur={() => {
                      setCountryInputs((prev) => {
                        const next = { ...prev };
                        delete next[idx];
                        return next;
                      });
                    }}
                  />
                  <input
                    type="text"
                    class="ty-input"
                    style={{ flex: '1 1 110px' }}
                    value={tier.exclude_countries.join(', ')}
                    placeholder={tr('Искл: RU', 'Excl: RU')}
                    onInput={(e) => updateTier({ exclude_countries: parseStringList((e.currentTarget as HTMLInputElement).value) })}
                  />
                  <input
                    type="text"
                    class="ty-input mono"
                    style={{ flex: '1 1 120px' }}
                    value={tier.include_servers.join(', ')}
                    placeholder={tr('Вкл серверы', 'Incl servers')}
                    onInput={(e) => updateTier({ include_servers: parseStringList((e.currentTarget as HTMLInputElement).value) })}
                  />
                  <input
                    type="text"
                    class="ty-input mono"
                    style={{ flex: '1 1 120px' }}
                    value={tier.exclude_servers.join(', ')}
                    placeholder={tr('Искл серверы', 'Excl servers')}
                    onInput={(e) => updateTier({ exclude_servers: parseStringList((e.currentTarget as HTMLInputElement).value) })}
                  />
                  <input
                    type="text"
                    class="ty-input mono"
                    style={{ flex: '1 1 110px' }}
                    value={tier.include_regex}
                    placeholder="Incl regex"
                    onInput={(e) => updateTier({ include_regex: (e.currentTarget as HTMLInputElement).value })}
                  />
                  <input
                    type="text"
                    class="ty-input mono"
                    style={{ flex: '1 1 110px' }}
                    value={tier.exclude_regex}
                    placeholder="Excl regex"
                    onInput={(e) => updateTier({ exclude_regex: (e.currentTarget as HTMLInputElement).value })}
                  />
                  <Switch
                    checked={tier.direct}
                    label="direct"
                    onChange={(next) => updateTier({ direct: next })}
                  />
                  <button
                    type="button"
                    class="btn btn-sm btn-danger"
                    onClick={() => {
                      const next = normalizePriorityTiers(draft.priority_levels).filter(
                        (_, i) => i !== idx,
                      );
                      setCountryInputs((prev) => {
                        const reindexed: Record<number, string> = {};
                        for (const [rawKey, val] of Object.entries(prev)) {
                          const k = Number(rawKey);
                          if (k < idx) reindexed[k] = val;
                          else if (k > idx) reindexed[k - 1] = val;
                        }
                        return reindexed;
                      });
                      patch({ priority_levels: next });
                    }}
                  >
                    ×
                  </button>
                </div>
              );
            })}
          </div>
        </div>
      )}

      <div class="ty-form-grid">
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

      <div class="ty-form-grid">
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

      <div class="ty-stack" style={{ gap: '4px' }} data-field="_target_sections">
        <span style={{ fontSize: '12px', fontWeight: 500 }}>
          {tr('Используется в секциях', 'Used in sections')}
        </span>
        {linkedSections.length > 0 ? (
          <div class="tachyon-studio-card__chips">
            {linkedSections.map((sec) => (
              <span key={entityId(sec)} class="tachyon-studio-chip tachyon-studio-chip--source">
                {entityLabel(sec)}
              </span>
            ))}
          </div>
        ) : (
          <span class="ty-muted" style={{ fontSize: '12px' }}>
            {tr('Пока не привязан к секциям', 'Not linked to any section yet')}
          </span>
        )}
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
