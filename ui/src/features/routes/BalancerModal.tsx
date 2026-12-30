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
import { appStore } from '../../store/appStore';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import { getFieldDesc } from './fieldDescs';
import {
  COMMON_COUNTRY_CHOICES,
  HEALTH_URL_MAP,
  HEALTH_URL_PRESETS,
  PORT_FILTER_CHOICES,
  PROTOCOL_FILTER_CHOICES,
  SECURITY_FILTER_CHOICES,
  TRANSPORT_FILTER_CHOICES,
  entityId,
  entityLabel,
  getBalancerModes,
  makeId,
  normalizeSourceType,
  parseStringList,
  readStoreEntities,
  sectionActionValue,
} from './types';

const NON_TUNNEL_SECTION_RE = /^(block|bypass|direct|dns|desync|hosts)$/;
const isPoolCapableSection = (s: JsonRecord) => {
  const act = asString(s.action).toLowerCase();
  const ct = asString(s.connection_type).toLowerCase();
  if (act === 'desync' || ct === 'desync') return false;
  return !NON_TUNNEL_SECTION_RE.test(sectionActionValue(s));
};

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
  const storeSnap = appStore.getState().store;
  const effectiveSections = useMemo(() => {
    const list = Array.isArray(allSections) && allSections.length > 0 ? allSections : readStoreEntities(storeSnap).sections;
    return list.filter((s) => Boolean(entityId(s)));
  }, [allSections, storeSnap]);
  const initialTargetSections = useMemo(
    () =>
      !isNew && currentId
        ? effectiveSections
            .filter((sec) => parseStringList(sec.balancer_refs).includes(currentId))
            .map((sec) => entityId(sec))
        : [],
    [effectiveSections, currentId, isNew],
  );
  const [targetSections, setTargetSections] = useState<string[]>(initialTargetSections);
  const sectionChoices = useMemo(
    () => effectiveSections.filter(isPoolCapableSection).map((sec) => ({ value: entityId(sec), label: entityLabel(sec) })),
    [effectiveSections],
  );

  const groupLevels = parseStringList(draft.outbound_group_levels);
  const tiers = normalizePriorityTiers(draft.priority_levels);
  const poolChoices = useMemo(() => {
    const { sources, groups, balancers } = readStoreEntities(storeSnap);
    const grp = groups
      .filter((g) => Boolean(entityId(g)))
      .map((g) => ({ value: `group:${entityId(g)}`, label: `${tr('Группа', 'Group')}: ${entityLabel(g)}`, badge: tr('группа', 'group') }));
    const src = sources
      .filter((s) => Boolean(entityId(s)) && normalizeSourceType(s.source_type) !== 'desync')
      .map((s) => ({ value: entityId(s), label: entityLabel(s), badge: asString(s.source_type) }));
    const urltestBals = balancers
      .filter((b) => Boolean(entityId(b)) && entityId(b) !== currentId && asString(b.balancer_type, 'urltest').toLowerCase() !== 'priority')
      .map((b) => ({ value: entityId(b), label: `${tr('Балансировщик', 'Balancer')}: ${entityLabel(b)}`, badge: 'urltest' }));
    return [...grp, ...src, ...urltestBals, { value: 'direct', label: tr('Напрямую (direct — резерв)', 'Direct (fallback)'), badge: 'direct' }];
  }, [storeSnap, currentId]);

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
      const bid = entityId(payload);
      const wantSet = new Set(targetSections);
      const initSet = new Set(initialTargetSections);
      const changed =
        wantSet.size !== initSet.size || [...wantSet].some((id) => !initSet.has(id));
      if (changed && bid) {
        for (const sec of effectiveSections) {
          const sid = entityId(sec);
          const curRefs = parseStringList(sec.balancer_refs);
          const has = curRefs.includes(bid);
          const want = wantSet.has(sid);
          if (want !== has) {
            const nextRefs = want ? [...curRefs, bid] : curRefs.filter((x) => x !== bid);
            await endpoints.sections.save({ ...sec, balancer_refs: nextRefs });
          }
        }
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
    ['include_protocols', tr('Включить протоколы', 'Include protocols'), PROTOCOL_FILTER_CHOICES, false],
    ['exclude_protocols', tr('Исключить протоколы', 'Exclude protocols'), PROTOCOL_FILTER_CHOICES, false],
    ['include_transports', tr('Включить транспорты', 'Include transports'), TRANSPORT_FILTER_CHOICES, false],
    ['exclude_transports', tr('Исключить транспорты', 'Exclude transports'), TRANSPORT_FILTER_CHOICES, false],
    ['include_security_types', tr('Включить типы защиты', 'Include security types'), SECURITY_FILTER_CHOICES, false],
    ['exclude_security_types', tr('Исключить типы защиты', 'Exclude security types'), SECURITY_FILTER_CHOICES, false],
    ['include_ports', tr('Включить порты', 'Include ports'), PORT_FILTER_CHOICES, true],
    ['exclude_ports', tr('Исключить порты', 'Exclude ports'), PORT_FILTER_CHOICES, true],
  ];

  const moveTier = (idx: number, dir: -1 | 1) => {
    patch({ priority_levels: swapItems(tiers, idx, dir) });
  };
  const rowTxt = (k: string, lbl: string, ph?: string, cls = 'mono', df?: string) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)}>
      <input type="text" class={`ty-input${cls ? ` ${cls}` : ''}`} data-field={df ?? k} value={asString(draft[k])} placeholder={ph} onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })} />
    </FormRow>
  );
  const rowSw = (k: string, lbl: string, def = false) => (
    <SwitchRow key={k} label={lbl} desc={getFieldDesc(k)} checked={asBool(draft[k], def)} onChange={(next) => patch({ [k]: next })} />
  );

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
          desc={getFieldDesc('enabled')}
          checked={asBool(draft.enabled, true)}
          onChange={(next) => patch({ enabled: next })}
        />
        <FormRow label={tr('Название балансировщика', 'Balancer name')} desc={getFieldDesc('name')}>
          <input
            type="text"
            class="ty-input"
            data-field="name"
            value={asString(draft.name)}
            onInput={(e) => patch({ name: (e.currentTarget as HTMLInputElement).value })}
          />
        </FormRow>
        <FormRow label={tr('Тип балансировщика', 'Balancer type')} desc={getFieldDesc('balancer_type')}>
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
          <FormRow label={tr('Режим выбора URLTest', 'URLTest selection mode')} desc={getFieldDesc('mode')}>
            <Select value={mode} onChange={(val) => patch({ mode: val })} options={getBalancerModes()} />
          </FormRow>
        )}

        {!isPriority && (mode === 'sticky' || mode === 'round_robin') && (
          <FormRow label={tr('Ключ привязки (Sticky Hash)', 'Sticky Hash components')} desc={getFieldDesc('sticky_hash')} dataField="sticky_hash">
            <SearchableMultiSelect
              values={parseStringList(draft.sticky_hash)}
              choices={[
                { value: 'source_ip', label: tr('IP клиента (source_ip)', 'Client LAN IP (source_ip)') },
                { value: 'destination_ip', label: tr('IP назначения (destination_ip)', 'Destination IP (destination_ip)') },
                { value: 'domain', label: tr('Домен eTLD+1 (domain)', 'Registrable domain (domain)') },
                { value: 'destination_port', label: tr('Порт назначения (destination_port)', 'Destination port (destination_port)') },
                { value: 'source_port', label: tr('Порт источника (source_port)', 'Source port (source_port)') },
                { value: 'protocol', label: tr('Протокол (protocol)', 'Protocol (protocol)') },
              ]}
              showChips
              allowCustom
              placeholder={tr('По умолчанию', 'Default')}
              onChange={(next) => patch({ sticky_hash: next.join(',') })}
            />
          </FormRow>
        )}

        {!isPriority && mode === 'quota' && (
          <FormRow label={tr('Квота трафика на узел (МиБ)', 'Traffic quota per node (MiB)')} desc={getFieldDesc('quota_mib')}>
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

        {!isPriority && (
          <>
            <FormRow label={tr('URL проверки доступности', 'Availability check URL')} desc={getFieldDesc('testing_url')}>
              <input
                type="text"
                class="ty-input"
                list="ty-bal-health-urls"
                data-field="testing_url"
                value={asString(draft.testing_url)}
                onInput={(e) => patch({ testing_url: (e.currentTarget as HTMLInputElement).value })}
              />
              <datalist id="ty-bal-health-urls">{HEALTH_URL_PRESETS.map((u) => <option key={u} value={u} />)}</datalist>
            </FormRow>
            <FormRow label={tr('Дополнительные URL проверки доступности (Multi-URL)', 'Additional check URLs (Multi-URL)')} desc={getFieldDesc('testing_urls')}>
              <div data-field="testing_urls">
                <DynamicList
                  values={parseStringList(draft.testing_urls)}
                  choices={HEALTH_URL_MAP}
                  placeholder="https://cp.cloudflare.com/generate_204"
                  onChange={(next) => patch({ testing_urls: next })}
                />
              </div>
            </FormRow>
          </>
        )}
        <FormRow label={tr('Стратегия оценки Multi-URL', 'Multi-URL evaluation strategy')} desc={getFieldDesc('multi_url_strategy')}>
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
        {isPriority && (
          <FormRow label={tr('Дополнительные URL проверки здоровья', 'Additional health check URLs')} desc={getFieldDesc('health_urls')}>
            <div data-field="health_urls">
              <DynamicList
                values={parseStringList(draft.health_urls)}
                choices={HEALTH_URL_MAP}
                placeholder="https://www.gstatic.com/generate_204"
                onChange={(next) => patch({ health_urls: next })}
              />
            </div>
          </FormRow>
        )}
        <FormRow label={tr('Ожидаемые HTTP-коды ответа по URL', 'Expected HTTP status codes by URL')} desc={getFieldDesc('expected_status_by_url')}>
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
        {!isPriority ? (
          <>
            <FormRow label={tr('Интервал проверки', 'Check interval')} desc={getFieldDesc('check_interval')}>
              <input
                type="number"
                min={5}
                class="ty-input ty-tabnum"
                data-field="check_interval"
                value={asNumber(draft.check_interval, 180)}
                onInput={(e) => patch({ check_interval: Number((e.currentTarget as HTMLInputElement).value) || 180 })}
              />
            </FormRow>
            <FormRow label={tr('Случайный разброс интервала проверки (Jitter)', 'Check interval jitter (seconds)')} desc={getFieldDesc('check_interval_jitter')}>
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
            {rowTxt('urltest_active_check_interval', tr('Интервал активной проверки', 'Active check interval'), tr('Отключено (например: 10s)', 'Disabled (e.g. 10s)'))}
            <FormRow label={tr('Допуск задержки (мс)', 'Tolerance (ms)')} desc={getFieldDesc('tolerance')}>
              <input type="number" min={0} class="ty-input ty-tabnum" data-field="tolerance" value={asNumber(draft.tolerance, 50)} onInput={(e) => patch({ tolerance: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
            </FormRow>
            {rowTxt('idle_timeout', tr('Таймаут простоя', 'Idle timeout'), '30m')}
            <FormRow label={tr('Активный пул узлов', 'Active node pool')} desc={getFieldDesc('balancer_pool')}>
              <div data-field="balancer_pool">
                <SearchableMultiSelect values={parseStringList(draft.balancer_pool)} choices={poolChoices} allowCustom showChips placeholder={tr('Выберите источники или группы…', 'Select sources or groups…')} onChange={(next) => patch({ balancer_pool: next })} />
              </div>
            </FormRow>
          </>
        ) : (
          <>
            {rowTxt('active_check_interval', tr('Интервал активной проверки', 'Active check interval'), '60s')}
            {rowTxt('check_timeout', tr('Таймаут проверки', 'Check timeout'), '5s')}
            {rowTxt('recovery_check_interval', tr('Интервал проверки восстановления', 'Recovery check interval'), '30s')}
            {rowSw('pick_fastest', tr('Выбирать самый быстрый узел', 'Pick fastest node'))}
            {rowSw('switch_to_faster_same_priority', tr('Выбирать самый быстрый сервер внутри активной ступени', 'Pick fastest server in active tier'))}
            {asBool(draft.switch_to_faster_same_priority, false) && (
              <>
                {rowTxt('fastest_check_interval', tr('Интервал поиска более быстрого сервера', 'Fastest server check interval'), '30s')}
                <FormRow label={tr('Допуск задержки (мс)', 'Tolerance (ms)')} desc={getFieldDesc('tolerance')}>
                  <input type="number" min={0} class="ty-input ty-tabnum" data-field="tolerance" value={asNumber(draft.tolerance, 50)} onInput={(e) => patch({ tolerance: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                </FormRow>
              </>
            )}
            <FormRow label={tr('Общие уровни приоритета (группы / источники / серверы)', 'Shared priority tiers (groups / sources / servers)')} desc={getFieldDesc('outbound_group_levels')}>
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
                    list="ty-bal-lvl-choices"
                    value={newGroupLevel}
                    placeholder="src_primary"
                    onInput={(e) => setNewGroupLevel((e.currentTarget as HTMLInputElement).value)}
                  />
                  <datalist id="ty-bal-lvl-choices">{poolChoices.map((c) => <option key={c.value} value={c.value}>{c.label}</option>)}</datalist>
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
            <FormRow label={tr('Правила ступеней приоритета', 'Priority tier rules')} desc={getFieldDesc('priority_levels')}>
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

        {rowSw('passive_check', tr('Пассивная детекция сбоев', 'Passive failure detection'), true)}
        <FormRow label={tr('Раннее переключение при серии сбоев', 'Early switch on consecutive failures')} desc={getFieldDesc('early_abort')}>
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
        <FormRow label={tr('Порог ошибок для раннего переключения', 'Error threshold for early switch')} desc={getFieldDesc('early_abort_threshold')}>
          <input type="number" min={0} class="ty-input ty-tabnum" data-field="early_abort_threshold" value={asNumber(draft.early_abort_threshold, 0) || ''} placeholder="0" onInput={(e) => patch({ early_abort_threshold: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
        </FormRow>
        {rowTxt('early_abort_quarantine', tr('Длительность карантина узла', 'Node quarantine duration'), '5m')}
        {rowSw('interrupt_exist_connections', tr('Разрывать текущие соединения при переключении', 'Interrupt existing connections on switch'))}
        <FormRow label={tr('Режим фильтров', 'Filter mode')} desc={getFieldDesc('filter_mode')}>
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
                  <FormRow key={key} label={label} desc={getFieldDesc(key)} dataField={key}>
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
                <>
                  <FormRow label={tr('Включить префиксы подписок', 'Include subscription prefixes')} desc={getFieldDesc('include_prefixes')} dataField="include_prefixes">
                    <DynamicList values={parseStringList(draft.include_prefixes)} placeholder="VIP" onChange={(next) => patch({ include_prefixes: next })} />
                  </FormRow>
                  <FormRow label={tr('Включить по Regex', 'Include by Regex')} desc={getFieldDesc('include_name_regex')}>
                    <input
                      type="text"
                      class="ty-input mono"
                      value={asString(draft.include_name_regex)}
                      onInput={(e) => patch({ include_name_regex: (e.currentTarget as HTMLInputElement).value })}
                    />
                  </FormRow>
                </>
              )}
              {showExc && (
                <>
                  <FormRow label={tr('Исключить префиксы подписок', 'Exclude subscription prefixes')} desc={getFieldDesc('exclude_prefixes')} dataField="exclude_prefixes">
                    <DynamicList values={parseStringList(draft.exclude_prefixes)} placeholder="TEST" onChange={(next) => patch({ exclude_prefixes: next })} />
                  </FormRow>
                  <FormRow label={tr('Исключить по Regex', 'Exclude by Regex')} desc={getFieldDesc('exclude_name_regex')}>
                    <input
                      type="text"
                      class="ty-input mono"
                      value={asString(draft.exclude_name_regex)}
                      onInput={(e) => patch({ exclude_name_regex: (e.currentTarget as HTMLInputElement).value })}
                    />
                  </FormRow>
                </>
              )}
            </>
          );
        })()}
        <FormRow label={tr('Используется в секциях', 'Used in sections')}>
          <div data-field="_target_sections">
            <SearchableMultiSelect
              values={targetSections}
              choices={sectionChoices}
              showChips
              placeholder={tr('Пока не привязан к секциям', 'Not linked to any section yet')}
              onChange={setTargetSections}
            />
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
