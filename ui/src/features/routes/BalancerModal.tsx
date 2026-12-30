import { useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { DynamicList } from '../../components/DynamicList';
import { FormRow, SwitchRow } from '../../components/FormRow';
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

function swapItems<T>(arr: T[], idx: number, dir: -1 | 1): T[] {
  const nextIdx = idx + dir;
  if (nextIdx < 0 || nextIdx >= arr.length) return arr;
  const copy = [...arr];
  [copy[idx], copy[nextIdx]] = [copy[nextIdx], copy[idx]];
  return copy;
}

export function BalancerModal({ initial, allSections, onClose, onSaved }: BalancerModalProps) {
  const isNew = !initial || !entityId(initial);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [countryInputs, setCountryInputs] = useState<Record<number, string>>({});
  const [newGroupLevel, setNewGroupLevel] = useState('');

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
      filter_mode: asString(base.filter_mode, 'disabled') || 'disabled',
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
  const mode = asString(draft.mode, 'least_test');
  const isPriority = btype === 'priority';
  const currentId = entityId(draft);
  const linkedSections = useMemo(() => {
    if (isNew || !currentId || !Array.isArray(allSections)) return [];
    return allSections.filter((sec) => parseStringList(sec.balancer_refs).includes(currentId));
  }, [allSections, currentId, isNew]);

  const groupLevels = parseStringList(draft.outbound_group_levels);
  const tiers = normalizePriorityTiers(draft.priority_levels);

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

  const filterPickers: Array<[string, string, Array<{ value: string; label: string }>, boolean]> = [
    ['include_country_flags', tr('Включить страны', 'Include countries'), COMMON_COUNTRY_CHOICES, true],
    ['exclude_country_flags', tr('Исключить страны', 'Exclude countries'), COMMON_COUNTRY_CHOICES, true],
    ['include_protocols', tr('Протоколы', 'Protocols'), PROTOCOL_FILTER_CHOICES, false],
    ['include_transports', tr('Транспорты', 'Transports'), TRANSPORT_FILTER_CHOICES, false],
    ['include_security_types', tr('Типы защиты', 'Security types'), SECURITY_FILTER_CHOICES, false],
    ['include_ports', tr('Порты', 'Ports'), PORT_FILTER_CHOICES, true],
  ];

  const moveTier = (idx: number, dir: -1 | 1) => {
    patch({ priority_levels: swapItems(tiers, idx, dir) });
  };

  return (
    <div class="ty-stack">
      {error && (
        <div role="alert" class="badge badge-danger" style={{ whiteSpace: 'normal' }}>
          {error}
        </div>
      )}

      <div class="ty-schema-form">
        <SwitchRow
          label={tr('Включить', 'Enable')}
          checked={asBool(draft.enabled, true)}
          onChange={(next) => patch({ enabled: next })}
        />
        <FormRow label={tr('Название балансировщика', 'Balancer name')}>
          <input
            type="text"
            class="ty-input"
            data-field="name"
            value={asString(draft.name)}
            onInput={(e) => patch({ name: (e.currentTarget as HTMLInputElement).value })}
          />
        </FormRow>
        <FormRow label={tr('Тип балансировщика', 'Balancer type')}>
          <Select
            value={btype}
            onChange={(val) =>
              patch({
                balancer_type: val,
                mode: val === 'priority' ? 'priority' : 'least_test',
              })
            }
            options={[
              { value: 'urltest', label: tr('URLTest (минимальная задержка)', 'URLTest (lowest latency)') },
              {
                value: 'priority',
                label: tr(
                  'Приоритет (упорядоченные ступени отказоустойчивости)',
                  'Priority (ordered failover tiers)',
                ),
              },
            ]}
          />
        </FormRow>

        {!isPriority && (
          <FormRow label={tr('Режим выбора URLTest', 'URLTest selection mode')}>
            <Select value={mode} onChange={(val) => patch({ mode: val })} options={getBalancerModes()} />
          </FormRow>
        )}

        {!isPriority && mode === 'sticky' && (
          <FormRow label={tr('Ключ привязки (Sticky Hash)', 'Sticky Hash key')}>
            <Select
              value={asString(draft.sticky_hash)}
              onChange={(val) => patch({ sticky_hash: val })}
              options={[
                { value: '', label: tr('По умолчанию', 'Default') },
                { value: 'source_ip', label: tr('IP клиента (LAN)', 'Client IP (LAN)') },
                { value: 'domain', label: tr('Домен', 'Domain') },
                { value: 'dest_ip', label: tr('IP назначения', 'Destination IP') },
                { value: 'dest_port', label: tr('Порт назначения', 'Destination port') },
                { value: 'process', label: tr('Локальный процесс', 'Local process') },
              ]}
            />
          </FormRow>
        )}

        {!isPriority && mode === 'quota' && (
          <FormRow label={tr('Квота трафика на узел (МиБ)', 'Traffic quota per node (MiB)')}>
            <input
              type="number"
              min={0}
              class="ty-input ty-tabnum"
              data-field="quota_mib"
              value={asNumber(draft.quota_mib, 0) || ''}
              placeholder="0"
              onInput={(e) => patch({ quota_mib: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
            />
          </FormRow>
        )}

        <FormRow label={tr('URL проверки доступности', 'Availability check URL')}>
          <input
            type="text"
            class="ty-input"
            value={asString(draft.testing_url)}
            onInput={(e) => patch({ testing_url: (e.currentTarget as HTMLInputElement).value })}
          />
        </FormRow>
        <FormRow label={tr('Дополнительные URL проверки доступности (Multi-URL)', 'Additional check URLs (Multi-URL)')}>
          <div data-field="testing_urls">
            <DynamicList
              values={parseStringList(draft.testing_urls)}
              placeholder="https://cp.cloudflare.com/generate_204"
              onChange={(next) => patch({ testing_urls: next })}
            />
          </div>
        </FormRow>
        <FormRow label={tr('Стратегия оценки Multi-URL', 'Multi-URL evaluation strategy')}>
          <div data-field="multi_url_strategy">
            <Select
              value={asString(draft.multi_url_strategy)}
              onChange={(val) => patch({ multi_url_strategy: val })}
              options={[
                { value: '', label: tr('По умолчанию', 'Default') },
                { value: 'worst_case', label: tr('По худшему (все URL)', 'Worst case (all URLs)') },
                { value: 'best_case', label: tr('По лучшему (любой URL)', 'Best case (any URL)') },
                {
                  value: 'best_case_target',
                  label: tr(
                    'Лучший пинг + проверка целей (100% URL должны быть доступны, пинг по основному URL #1)',
                    'Best-case + Target check (100% URLs must pass, latency measured by primary URL #1)',
                  ),
                },
                { value: 'average', label: tr('Среднее значение', 'Average') },
              ]}
            />
          </div>
        </FormRow>
        <FormRow label={tr('Дополнительные URL проверки здоровья', 'Additional health check URLs')}>
          <div data-field="health_urls">
            <DynamicList
              values={parseStringList(draft.health_urls)}
              placeholder="https://www.gstatic.com/generate_204"
              onChange={(next) => patch({ health_urls: next })}
            />
          </div>
        </FormRow>
        <FormRow label={tr('Ожидаемые HTTP-коды ответа по URL', 'Expected HTTP status codes by URL')}>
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
        </FormRow>
        <FormRow label={tr('Интервал проверки', 'Check interval')}>
          <input
            type="number"
            min={5}
            class="ty-input ty-tabnum"
            data-field="check_interval"
            value={asNumber(draft.check_interval, 180)}
            onInput={(e) => patch({ check_interval: Number((e.currentTarget as HTMLInputElement).value) || 180 })}
          />
        </FormRow>
        <FormRow label={tr('Случайный разброс интервала проверки (Jitter)', 'Check interval jitter (seconds)')}>
          <input
            type="number"
            min={0}
            class="ty-input ty-tabnum"
            data-field="check_interval_jitter"
            value={asNumber(draft.check_interval_jitter, 0)}
            onInput={(e) =>
              patch({ check_interval_jitter: Math.max(0, Math.floor(Number((e.currentTarget as HTMLInputElement).value) || 0)) })
            }
          />
        </FormRow>

        {!isPriority ? (
          <>
            <FormRow label={tr('Интервал активной проверки', 'Active check interval')}>
              <input
                type="text"
                class="ty-input mono"
                data-field="urltest_active_check_interval"
                value={asString(draft.urltest_active_check_interval)}
                placeholder={tr('Отключено (например: 10s)', 'Disabled (e.g. 10s)')}
                onInput={(e) => patch({ urltest_active_check_interval: (e.currentTarget as HTMLInputElement).value })}
              />
            </FormRow>
            <FormRow label={tr('Допуск задержки (мс)', 'Tolerance (ms)')}>
              <input
                type="number"
                min={0}
                class="ty-input ty-tabnum"
                data-field="tolerance"
                value={asNumber(draft.tolerance, 50)}
                onInput={(e) => patch({ tolerance: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </FormRow>
            <FormRow label={tr('Таймаут простоя', 'Idle timeout')}>
              <input
                type="text"
                class="ty-input mono"
                data-field="idle_timeout"
                value={asString(draft.idle_timeout)}
                placeholder="30m"
                onInput={(e) => patch({ idle_timeout: (e.currentTarget as HTMLInputElement).value })}
              />
            </FormRow>
            <FormRow label={tr('Активный пул узлов', 'Active node pool')}>
              <div data-field="balancer_pool">
                <DynamicList
                  values={parseStringList(draft.balancer_pool)}
                  placeholder="src_main"
                  onChange={(next) => patch({ balancer_pool: next })}
                />
              </div>
            </FormRow>
          </>
        ) : (
          <>
            <FormRow label={tr('Интервал активной проверки', 'Active check interval')}>
              <input
                type="text"
                class="ty-input mono"
                data-field="active_check_interval"
                value={asString(draft.active_check_interval)}
                placeholder="60s"
                onInput={(e) => patch({ active_check_interval: (e.currentTarget as HTMLInputElement).value })}
              />
            </FormRow>
            <FormRow label={tr('Таймаут проверки', 'Check timeout')}>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.check_timeout)}
                placeholder="5s"
                onInput={(e) => patch({ check_timeout: (e.currentTarget as HTMLInputElement).value })}
              />
            </FormRow>
            <FormRow label={tr('Интервал проверки восстановления', 'Recovery check interval')}>
              <input
                type="text"
                class="ty-input mono"
                data-field="recovery_check_interval"
                value={asString(draft.recovery_check_interval)}
                placeholder="30s"
                onInput={(e) => patch({ recovery_check_interval: (e.currentTarget as HTMLInputElement).value })}
              />
            </FormRow>
            <SwitchRow
              label={tr('Выбирать самый быстрый узел', 'Pick fastest node')}
              checked={asBool(draft.pick_fastest, false)}
              onChange={(next) => patch({ pick_fastest: next })}
            />
            <SwitchRow
              label={tr('Выбирать самый быстрый сервер внутри активной ступени', 'Pick fastest server in active tier')}
              checked={asBool(draft.switch_to_faster_same_priority, false)}
              onChange={(next) => patch({ switch_to_faster_same_priority: next })}
            />
            <FormRow label={tr('Интервал поиска более быстрого сервера', 'Fastest server check interval')}>
              <input
                type="text"
                class="ty-input mono"
                data-field="fastest_check_interval"
                value={asString(draft.fastest_check_interval)}
                placeholder="30s"
                onInput={(e) => patch({ fastest_check_interval: (e.currentTarget as HTMLInputElement).value })}
              />
            </FormRow>
            <FormRow label={tr('Общие уровни приоритета (группы / источники / серверы)', 'Shared priority tiers (groups / sources / servers)')}>
              <div class="ty-stack" style={{ gap: '6px' }} data-field="outbound_group_levels">
                {groupLevels.map((lvl, idx) => (
                  <div key={`${lvl}-${idx}`} class="ty-priority-tier">
                    <span class="mono" style={{ fontSize: '12px', flex: 1 }}>{lvl}</span>
                    <button
                      type="button"
                      class="btn btn-sm"
                      disabled={idx === 0}
                      aria-label={tr('Выше', 'Move up')}
                      onClick={() => patch({ outbound_group_levels: swapItems(groupLevels, idx, -1) })}
                    >
                      ↑
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm"
                      disabled={idx === groupLevels.length - 1}
                      aria-label={tr('Ниже', 'Move down')}
                      onClick={() => patch({ outbound_group_levels: swapItems(groupLevels, idx, 1) })}
                    >
                      ↓
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm btn-danger"
                      onClick={() => patch({ outbound_group_levels: groupLevels.filter((_, i) => i !== idx) })}
                    >
                      ×
                    </button>
                  </div>
                ))}
                <div class="ty-row" style={{ gap: '6px' }}>
                  <input
                    type="text"
                    class="ty-input mono"
                    value={newGroupLevel}
                    placeholder="src_primary"
                    onInput={(e) => setNewGroupLevel((e.currentTarget as HTMLInputElement).value)}
                  />
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => {
                      const v = newGroupLevel.trim();
                      if (!v) return;
                      patch({ outbound_group_levels: [...groupLevels, v] });
                      setNewGroupLevel('');
                    }}
                  >
                    + {tr('Добавить', 'Add')}
                  </button>
                </div>
              </div>
            </FormRow>
            <FormRow label={tr('Правила ступеней приоритета', 'Priority tier rules')}>
              <div class="ty-stack" style={{ gap: '6px' }} data-field="priority_levels">
                <div class="ty-row" style={{ justifyContent: 'flex-end' }}>
                  <button
                    type="button"
                    class="btn btn-sm"
                    data-add-priority-tier
                    onClick={() =>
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
                      })
                    }
                  >
                    + {tr('Добавить уровень', 'Add tier')}
                  </button>
                </div>
                {tiers.map((tier, idx) => {
                  const updateTier = (partial: Partial<PriorityTierDraft>) =>
                    patch({
                      priority_levels: tiers.map((t, i) => (i === idx ? { ...t, ...partial } : t)),
                    });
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
                        onChange={(e) => updateTier({ filter_mode: (e.currentTarget as HTMLSelectElement).value })}
                      >
                        <option value="include">{tr('Включить', 'Include')}</option>
                        <option value="exclude">{tr('Исключить', 'Exclude')}</option>
                        <option value="mixed">{tr('Смешанный', 'Mixed')}</option>
                        <option value="all_remaining">{tr('Все оставшиеся', 'All remaining')}</option>
                      </select>
                      <input
                        type="text"
                        class="ty-input"
                        style={{ flex: '1 1 110px' }}
                        value={countryInputs[idx] ?? tier.include_countries.join(', ')}
                        placeholder="NL, DE"
                        onInput={(e) => {
                          const rawVal = (e.currentTarget as HTMLInputElement).value;
                          setCountryInputs((prev) => ({ ...prev, [idx]: rawVal }));
                          updateTier({ include_countries: parseStringList(rawVal) });
                        }}
                        onBlur={() =>
                          setCountryInputs((prev) => {
                            const next = { ...prev };
                            delete next[idx];
                            return next;
                          })
                        }
                      />
                      <input
                        type="text"
                        class="ty-input"
                        style={{ flex: '1 1 100px' }}
                        value={tier.exclude_countries.join(', ')}
                        placeholder={tr('Искл: RU', 'Excl: RU')}
                        onInput={(e) => updateTier({ exclude_countries: parseStringList((e.currentTarget as HTMLInputElement).value) })}
                      />
                      <input
                        type="text"
                        class="ty-input mono"
                        style={{ flex: '1 1 110px' }}
                        value={tier.include_servers.join(', ')}
                        placeholder={tr('Вкл серверы', 'Incl servers')}
                        onInput={(e) => updateTier({ include_servers: parseStringList((e.currentTarget as HTMLInputElement).value) })}
                      />
                      <input
                        type="text"
                        class="ty-input mono"
                        style={{ flex: '1 1 110px' }}
                        value={tier.exclude_servers.join(', ')}
                        placeholder={tr('Искл серверы', 'Excl servers')}
                        onInput={(e) => updateTier({ exclude_servers: parseStringList((e.currentTarget as HTMLInputElement).value) })}
                      />
                      <input
                        type="text"
                        class="ty-input mono"
                        style={{ flex: '1 1 110px' }}
                        value={tier.include_regex}
                        placeholder={tr('Включить по Regex', 'Include by Regex')}
                        onInput={(e) => updateTier({ include_regex: (e.currentTarget as HTMLInputElement).value })}
                      />
                      <input
                        type="text"
                        class="ty-input mono"
                        style={{ flex: '1 1 110px' }}
                        value={tier.exclude_regex}
                        placeholder={tr('Исключить по Regex', 'Exclude by Regex')}
                        onInput={(e) => updateTier({ exclude_regex: (e.currentTarget as HTMLInputElement).value })}
                      />
                      <Switch
                        checked={tier.direct}
                        label={tr('Напрямую', 'Direct')}
                        onChange={(next) => updateTier({ direct: next })}
                      />
                      <button
                        type="button"
                        class="btn btn-sm"
                        disabled={idx === 0}
                        aria-label={tr('Выше', 'Move up')}
                        onClick={() => moveTier(idx, -1)}
                      >
                        ↑
                      </button>
                      <button
                        type="button"
                        class="btn btn-sm"
                        disabled={idx === tiers.length - 1}
                        aria-label={tr('Ниже', 'Move down')}
                        onClick={() => moveTier(idx, 1)}
                      >
                        ↓
                      </button>
                      <button
                        type="button"
                        class="btn btn-sm btn-danger"
                        onClick={() => {
                          setCountryInputs((prev) => {
                            const reindexed: Record<number, string> = {};
                            for (const [rawKey, val] of Object.entries(prev)) {
                              const k = Number(rawKey);
                              if (k < idx) reindexed[k] = val;
                              else if (k > idx) reindexed[k - 1] = val;
                            }
                            return reindexed;
                          });
                          patch({ priority_levels: tiers.filter((_, i) => i !== idx) });
                        }}
                      >
                        ×
                      </button>
                    </div>
                  );
                })}
              </div>
            </FormRow>
          </>
        )}

        <SwitchRow
          label={tr('Пассивная детекция сбоев', 'Passive failure detection')}
          checked={asBool(draft.passive_check, true)}
          onChange={(next) => patch({ passive_check: next })}
        />
        <FormRow label={tr('Раннее переключение при серии сбоев', 'Early switch on consecutive failures')}>
          <Select
            value={draft.early_abort === true ? '1' : draft.early_abort === false ? '0' : ''}
            onChange={(val) => patch({ early_abort: val === '1' ? true : val === '0' ? false : null })}
            options={[
              { value: '', label: tr('Авто', 'Auto') },
              { value: '1', label: tr('Включено', 'Enabled') },
              { value: '0', label: tr('Выключено', 'Disabled') },
            ]}
          />
        </FormRow>
        <FormRow label={tr('Порог ошибок для раннего переключения', 'Error threshold for early switch')}>
          <input
            type="number"
            min={0}
            class="ty-input ty-tabnum"
            data-field="early_abort_threshold"
            value={asNumber(draft.early_abort_threshold, 0) || ''}
            placeholder="0"
            onInput={(e) => patch({ early_abort_threshold: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
          />
        </FormRow>
        <FormRow label={tr('Длительность карантина узла', 'Node quarantine duration')}>
          <input
            type="text"
            class="ty-input mono"
            data-field="early_abort_quarantine"
            value={asString(draft.early_abort_quarantine)}
            placeholder="5m"
            onInput={(e) => patch({ early_abort_quarantine: (e.currentTarget as HTMLInputElement).value })}
          />
        </FormRow>
        <SwitchRow
          label={tr('Разрывать текущие соединения при переключении', 'Interrupt existing connections on switch')}
          checked={asBool(draft.interrupt_exist_connections, false)}
          onChange={(next) => patch({ interrupt_exist_connections: next })}
        />
        <FormRow label={tr('Режим фильтров', 'Filter mode')}>
          <Select
            value={asString(draft.filter_mode, 'disabled') || 'disabled'}
            onChange={(val) => patch({ filter_mode: val })}
            options={[
              { value: 'disabled', label: tr('Отключено (все узлы)', 'Disabled (All nodes)') },
              { value: 'exclude', label: tr('Исключить', 'Exclude') },
              { value: 'include', label: tr('Включить', 'Include') },
              { value: 'mixed', label: tr('Смешанный', 'Mixed') },
            ]}
          />
        </FormRow>
        {(() => {
          const fm = asString(draft.filter_mode, 'disabled') || 'disabled';
          const showInc = fm === 'include' || fm === 'mixed';
          const showExc = fm === 'exclude' || fm === 'mixed';
          if (!showInc && !showExc) return null;
          return (
            <>
              {filterPickers
                .filter(([key]) => (key.startsWith('include_') ? showInc : showExc))
                .map(([key, label, choices, allowCustom]) => (
                  <FormRow key={key} label={label}>
                    <SearchableMultiSelect
                      values={parseStringList(draft[key])}
                      choices={choices}
                      showChips
                      allowCustom={allowCustom}
                      onChange={(next) => patch({ [key]: next })}
                    />
                  </FormRow>
                ))}
              {showInc && (
                <FormRow label={tr('Включить по Regex', 'Include by Regex')}>
                  <input
                    type="text"
                    class="ty-input mono"
                    value={asString(draft.include_name_regex)}
                    onInput={(e) => patch({ include_name_regex: (e.currentTarget as HTMLInputElement).value })}
                  />
                </FormRow>
              )}
              {showExc && (
                <FormRow label={tr('Исключить по Regex', 'Exclude by Regex')}>
                  <input
                    type="text"
                    class="ty-input mono"
                    value={asString(draft.exclude_name_regex)}
                    onInput={(e) => patch({ exclude_name_regex: (e.currentTarget as HTMLInputElement).value })}
                  />
                </FormRow>
              )}
            </>
          );
        })()}
        <FormRow label={tr('Используется в секциях', 'Used in sections')}>
          <div data-field="_target_sections">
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
        </FormRow>
      </div>

      <ModalActions>
        <button type="button" class="btn" onClick={onClose}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button type="button" class="btn btn-primary" disabled={saving} onClick={() => void handleSave()}>
          {saving ? tr('Сохранение…', 'Saving…') : tr('Сохранить', 'Save')}
        </button>
      </ModalActions>
    </div>
  );
}
