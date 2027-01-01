import { useMemo, useState } from 'preact/hooks';
import type { JsonRecord } from '../../api/types';
import { Combobox } from '../../components/Combobox';
import { DynamicList } from '../../components/DynamicList';
import { FormRow, SwitchRow } from '../../components/FormRow';
import { ModalActions } from '../../components/Modal';
import { SearchableMultiSelect } from '../../components/SearchableMultiSelect';
import { Select } from '../../components/Select';
import { tr } from '../../i18n';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asBool, asString } from '../dashboard/helpers';
import { getFieldDesc } from './fieldDescs';
import {
  COMMON_COUNTRY_CHOICES,
  PORT_PRESET_MAP,
  PROTOCOL_FILTER_CHOICES,
  entityId,
  entityLabel,
  parseStringList,
} from './types';

export type BalancerSettingsMap = Record<string, JsonRecord>;

export function parseBalancerSettingsMap(raw: unknown): BalancerSettingsMap {
  if (!raw) return {};
  if (typeof raw === 'object' && !Array.isArray(raw)) {
    return { ...(raw as BalancerSettingsMap) };
  }
  const s = asString(raw).trim();
  if (!s) return {};
  try {
    const parsed = JSON.parse(s);
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed)
      ? (parsed as BalancerSettingsMap)
      : {};
  } catch {
    return {};
  }
}

export function summarizeSectionBalancerSettings(
  settingsMap: BalancerSettingsMap,
  bal: JsonRecord | undefined,
  balId: string,
): string {
  const balType = asString(bal?.balancer_type, 'urltest').trim().toLowerCase();
  const st = (settingsMap[balId] && typeof settingsMap[balId] === 'object'
    ? settingsMap[balId]
    : {}) as JsonRecord;
  if (balType === 'priority') {
    const secOverride = parseStringList(st.outbound_group_levels);
    if (secOverride.length > 0) {
      return tr(
        `Ступени: ${secOverride.length} (переопределение секции)`,
        `Tiers: ${secOverride.length} (section override)`,
      );
    }
    const balLevels = parseStringList(bal?.outbound_group_levels);
    if (balLevels.length > 0) {
      return tr(
        `Ступени: ${balLevels.length} (из балансировщика)`,
        `Tiers: ${balLevels.length} (inherited from balancer)`,
      );
    }
    return tr('Все подключения секции', 'All section connections');
  }
  const fmode = asString(st.filter_mode, 'disabled').trim().toLowerCase();
  if (!fmode || fmode === 'disabled') {
    return tr('Все серверы секции', 'All section servers');
  }
  if (fmode === 'include') return tr('Фильтр (включить)', 'Filtered (include)');
  if (fmode === 'exclude') return tr('Фильтр (исключить)', 'Filtered (exclude)');
  return tr('Фильтр (смешанный)', 'Filtered (mixed)');
}

function swapItems(list: string[], idx: number, dir: -1 | 1): string[] {
  const next = list.slice();
  const target = idx + dir;
  if (target < 0 || target >= next.length) return next;
  const tmp = next[idx];
  next[idx] = next[target];
  next[target] = tmp;
  return next;
}

const FILTER_ARRAY_KEYS = [
  'include_prefixes',
  'include_countries',
  'include_outbounds',
  'include_regex',
  'include_protocols',
  'include_transports',
  'include_securities',
  'include_ports',
  'exclude_prefixes',
  'exclude_countries',
  'exclude_outbounds',
  'exclude_regex',
  'exclude_protocols',
  'exclude_transports',
  'exclude_securities',
  'exclude_ports',
] as const;

export interface BalancerSectionSettingsModalProps {
  balId: string;
  balancer?: JsonRecord;
  initialEntry?: JsonRecord;
  groupLevelChoices: Record<string, string>;
  poolServerChoices: Record<string, string>;
  onClose: () => void;
  onApply: (nextEntry: JsonRecord | null) => void;
}

export function BalancerSectionSettingsModal({
  balId,
  balancer,
  initialEntry,
  groupLevelChoices,
  poolServerChoices,
  onClose,
  onApply,
}: BalancerSectionSettingsModalProps) {
  const balType = asString(balancer?.balancer_type, 'urltest').trim().toLowerCase();
  const isPriority = balType === 'priority';
  const balLevels = useMemo(
    () => parseStringList(balancer?.outbound_group_levels),
    [balancer],
  );

  const [overrideLevels, setOverrideLevels] = useState<boolean>(() => {
    const existing = parseStringList(initialEntry?.outbound_group_levels);
    return existing.length > 0;
  });
  const [levels, setLevels] = useState<string[]>(() =>
    parseStringList(initialEntry?.outbound_group_levels),
  );
  const [newLevel, setNewLevel] = useState('');

  const [filterDraft, setFilterDraft] = useState<JsonRecord>(() => {
    const base = initialEntry && typeof initialEntry === 'object' ? initialEntry : {};
    const out: JsonRecord = {
      filter_mode: asString(base.filter_mode, 'disabled') || 'disabled',
      detect_server_country: asString(base.detect_server_country, 'flag_emoji') || 'flag_emoji',
      include_proxy_parameters: asBool(base.include_proxy_parameters, false),
      exclude_proxy_parameters: asBool(base.exclude_proxy_parameters, false),
    };
    for (const k of FILTER_ARRAY_KEYS) {
      out[k] = parseStringList(base[k]);
    }
    return out;
  });

  const patchFilter = (partial: JsonRecord) =>
    setFilterDraft((prev) => ({ ...prev, ...partial }));

  const fmode = asString(filterDraft.filter_mode, 'disabled').trim().toLowerCase();
  const showInc = fmode === 'include' || fmode === 'mixed';
  const showExc = fmode === 'exclude' || fmode === 'mixed';

  const handleSave = () => {
    if (isPriority) {
      if (overrideLevels && levels.length > 0) {
        onApply({ outbound_group_levels: levels });
      } else {
        onApply(null);
      }
      onClose();
      return;
    }
    if (!fmode || fmode === 'disabled') {
      onApply(null);
      onClose();
      return;
    }
    const cleaned: JsonRecord = {
      filter_mode: fmode,
      detect_server_country: asString(filterDraft.detect_server_country, 'flag_emoji') || 'flag_emoji',
    };
    const copyKeys = (keys: readonly string[]) => {
      for (const k of keys) {
        const vals = parseStringList(filterDraft[k]);
        if (vals.length > 0) cleaned[k] = vals;
      }
    };
    if (showInc) {
      copyKeys(['include_prefixes', 'include_countries', 'include_outbounds', 'include_regex']);
      if (asBool(filterDraft.include_proxy_parameters, false)) {
        cleaned.include_proxy_parameters = true;
        copyKeys(['include_protocols', 'include_transports', 'include_securities', 'include_ports']);
      }
    }
    if (showExc) {
      copyKeys(['exclude_prefixes', 'exclude_countries', 'exclude_outbounds', 'exclude_regex']);
      if (asBool(filterDraft.exclude_proxy_parameters, false)) {
        cleaned.exclude_proxy_parameters = true;
        copyKeys(['exclude_protocols', 'exclude_transports', 'exclude_securities', 'exclude_ports']);
      }
    }
    const hasIncludeCriterion =
      fmode !== 'include' ||
      Object.entries(cleaned).some(([k, v]) => {
        if (!k.startsWith('include_')) return false;
        if (Array.isArray(v)) return v.length > 0;
        return Boolean(v && v !== '0');
      });
    if (fmode === 'include' && !hasIncludeCriterion) {
      showToast(
        tr(
          'Фильтр «включить» не содержит критериев, все серверы будут исключены из этого балансировщика. Сохраните секцию.',
          'Include filter has no criteria specified, so all servers will be excluded from this balancer. Save the section to apply.',
        ),
        'warn',
      );
    } else {
      showToast(
        tr(
          'Настройки балансировщика обновлены в черновике. Сохраните секцию, чтобы применить изменения.',
          'Balancer settings updated in draft. Save the section to apply changes.',
        ),
        'info',
      );
    }
    onApply(cleaned);
    onClose();
  };

  const inheritedText = balLevels.length
    ? `${balLevels.map((v) => groupLevelChoices[v] ?? v).join(' → ')} (${tr(
        'изменения в балансировщике применяются автоматически',
        'changes made to the balancer apply automatically',
      )})`
    : tr(
        'Общие ступени для этого балансировщика пока не заданы. Настройте их на вкладке «Балансировщики» или включите переопределение ниже.',
        'No shared tiers configured on this balancer yet. Configure shared tiers on the Balancers page or enable a section override below.',
      );

  const rowDyn = (k: string, label: string, ph: string, choices?: Record<string, string>) => (
    <FormRow key={k} label={label} desc={getFieldDesc(k)} dataField={k}>
      {choices && Object.keys(choices).length > 0 ? (
        <SearchableMultiSelect
          values={parseStringList(filterDraft[k])}
          choices={Object.entries(choices).map(([value, lbl]) => ({ value, label: lbl || value }))}
          allowCustom
          showChips
          placeholder={ph}
          onChange={(next) => patchFilter({ [k]: next })}
        />
      ) : (
        <DynamicList
          values={parseStringList(filterDraft[k])}
          placeholder={ph}
          onChange={(next) => patchFilter({ [k]: next })}
        />
      )}
    </FormRow>
  );

  const balIdSafe = balancer ? entityId(balancer) : balId;

  return (
    <div class="ty-stack">
      <div class="ty-schema-form" data-balancer-settings-modal={balIdSafe}>
        {isPriority ? (
          <>
            <SwitchRow
              label={tr('Переопределить ступени для этой секции', 'Override Tiers for This Section')}
              desc={tr(
                'По умолчанию секция наследует общие ступени из балансировщика. Включите только если этой секции нужен свой порядок.',
                'By default this section inherits shared Priority Tiers from the balancer. Enable only if this section needs a custom tier order.',
              )}
              checked={overrideLevels}
              onChange={setOverrideLevels}
            />
            {!overrideLevels ? (
              <FormRow label={tr('Наследуется от балансировщика', 'Inherited from Balancer')}>
                <div
                  class="ty-muted"
                  style={{
                    fontSize: '12px',
                    padding: '6px 8px',
                    borderRadius: 'var(--r-btn)',
                    border: '1px solid var(--border)',
                    background: 'var(--bg)',
                  }}
                >
                  {inheritedText}
                </div>
              </FormRow>
            ) : (
              <>
                <FormRow
                  label={tr('Ступени приоритета секции (переопределение)', 'Section Priority Tiers (Override)')}
                  desc={tr(
                    'Упорядоченный список групп, источников, серверов или direct. Ступень 1 пробуется первой, затем 2 и т.д.',
                    "Ordered list of outbound groups, sources, individual servers, or 'direct' for fallback. Tier 1 is tried first.",
                  )}
                >
                  <div class="ty-stack" style={{ gap: '6px' }}>
                    {levels.map((lvl, idx) => (
                      <div key={`${lvl}-${idx}`} class="ty-priority-tier">
                        <span class="mono" style={{ fontSize: '12px', flex: 1 }}>
                          {groupLevelChoices[lvl] ?? lvl}
                        </span>
                        <button
                          type="button"
                          class="btn btn-sm"
                          disabled={idx === 0}
                          aria-label={tr('Выше', 'Move up')}
                          onClick={() => setLevels(swapItems(levels, idx, -1))}
                        >
                          ↑
                        </button>
                        <button
                          type="button"
                          class="btn btn-sm"
                          disabled={idx === levels.length - 1}
                          aria-label={tr('Ниже', 'Move down')}
                          onClick={() => setLevels(swapItems(levels, idx, 1))}
                        >
                          ↓
                        </button>
                        <button
                          type="button"
                          class="btn btn-sm btn-danger"
                          aria-label={tr('Удалить', 'Remove')}
                          onClick={() => setLevels(levels.filter((_, i) => i !== idx))}
                        >
                          ×
                        </button>
                      </div>
                    ))}
                    <div class="ty-row" style={{ gap: '6px' }}>
                      <div style={{ flex: '1 1 auto' }}>
                        <Combobox
                          className="mono"
                          value={newLevel}
                          options={groupLevelChoices}
                          placeholder="group:grp_eu / src_sub_1 / direct"
                          onChange={setNewLevel}
                        />
                      </div>
                      <button
                        type="button"
                        class="btn btn-sm"
                        data-bal-settings-add-tier
                        onClick={() => {
                          const v = newLevel.trim();
                          if (!v || levels.includes(v)) return;
                          setLevels([...levels, v]);
                          setNewLevel('');
                        }}
                      >
                        + {tr('Добавить', 'Add')}
                      </button>
                    </div>
                  </div>
                </FormRow>
                <FormRow
                  label={tr('Сброс переопределения', 'Reset Override')}
                  desc={tr(
                    'Очистить переопределение секции и вернуться к общим ступеням балансировщика.',
                    'Clear the section override and return to the shared tiers defined on the balancer.',
                  )}
                >
                  <button
                    type="button"
                    class="btn btn-sm btn-danger"
                    data-bal-settings-reset-tiers
                    onClick={() => {
                      setLevels([]);
                      setOverrideLevels(false);
                    }}
                  >
                    {tr('Сбросить к уровням балансировщика', 'Reset to balancer levels')}
                  </button>
                </FormRow>
              </>
            )}
          </>
        ) : (
          <>
            <FormRow
              label={tr('Отбор серверов в этой секции', 'Server Selection in This Section')}
              desc={tr(
                'Выберите, какие серверы из подключений этой секции участвуют в данном балансировщике.',
                'Choose which servers from the connections added to this section participate in this balancer.',
              )}
              dataField="filter_mode"
            >
              <Select
                value={fmode || 'disabled'}
                onChange={(val) => patchFilter({ filter_mode: val })}
                options={[
                  { value: 'disabled', label: tr('Все серверы секции', 'All section servers') },
                  { value: 'include', label: tr('Включить только выбранные', 'Include selected only') },
                  { value: 'exclude', label: tr('Исключить выбранные', 'Exclude selected') },
                  { value: 'mixed', label: tr('Смешанный (включить + исключить)', 'Mixed (include + exclude)') },
                ]}
              />
            </FormRow>
            {(showInc || showExc) && (
              <FormRow label={tr('Определять страну сервера', 'Detect server country')} dataField="detect_server_country">
                <Select
                  value={asString(filterDraft.detect_server_country, 'flag_emoji') || 'flag_emoji'}
                  onChange={(val) => patchFilter({ detect_server_country: val })}
                  options={[
                    { value: 'flag_emoji', label: tr('По эмодзи флага', 'Flag emoji') },
                    { value: 'auto', label: tr('Автоматически', 'Auto') },
                    { value: 'prefix', label: tr('По префиксу', 'By prefix') },
                    { value: 'name', label: tr('По имени', 'By name') },
                    { value: 'disabled', label: tr('Отключено', 'Disabled') },
                  ]}
                />
              </FormRow>
            )}
            {showInc && (
              <>
                {rowDyn('include_prefixes', tr('Включить префиксы', 'Include prefixes'), 'EU')}
                <FormRow label={tr('Включить страны', 'Include countries')} dataField="include_countries">
                  <SearchableMultiSelect
                    values={parseStringList(filterDraft.include_countries)}
                    choices={COMMON_COUNTRY_CHOICES}
                    allowCustom
                    showChips
                    onChange={(next) => patchFilter({ include_countries: next })}
                  />
                </FormRow>
                {rowDyn('include_outbounds', tr('Включить серверы', 'Include servers'), 'NL-1', poolServerChoices)}
                {rowDyn('include_regex', tr('Включить по Regex', 'Include by Regex'), '^DE|NL')}
                <SwitchRow
                  label={tr('Включить по параметрам прокси', 'Include by proxy parameters')}
                  desc={tr(
                    'Дополнительно фильтровать серверы по протоколу, транспорту, безопасности и портам.',
                    'Additionally filter servers by protocol, transport, security, and ports.',
                  )}
                  checked={asBool(filterDraft.include_proxy_parameters, false)}
                  onChange={(next) => patchFilter({ include_proxy_parameters: next })}
                />
                {asBool(filterDraft.include_proxy_parameters, false) && (
                  <>
                    <FormRow label={tr('Включить протоколы', 'Include protocols')} dataField="include_protocols">
                      <SearchableMultiSelect
                        values={parseStringList(filterDraft.include_protocols)}
                        choices={PROTOCOL_FILTER_CHOICES}
                        allowCustom
                        showChips
                        onChange={(next) => patchFilter({ include_protocols: next })}
                      />
                    </FormRow>
                    {rowDyn('include_transports', tr('Включить транспорты', 'Include transports'), 'ws, grpc')}
                    {rowDyn('include_securities', tr('Включить TLS/Security', 'Include security types'), 'tls, reality')}
                    {rowDyn('include_ports', tr('Включить порты', 'Include ports'), '443', PORT_PRESET_MAP)}
                  </>
                )}
              </>
            )}
            {showExc && (
              <>
                {rowDyn('exclude_prefixes', tr('Исключить префиксы', 'Exclude prefixes'), 'RU')}
                <FormRow label={tr('Исключить страны', 'Exclude countries')} dataField="exclude_countries">
                  <SearchableMultiSelect
                    values={parseStringList(filterDraft.exclude_countries)}
                    choices={COMMON_COUNTRY_CHOICES}
                    allowCustom
                    showChips
                    onChange={(next) => patchFilter({ exclude_countries: next })}
                  />
                </FormRow>
                {rowDyn('exclude_outbounds', tr('Исключить серверы', 'Exclude servers'), 'RU-1', poolServerChoices)}
                {rowDyn('exclude_regex', tr('Исключить по Regex', 'Exclude by Regex'), '\\|WL\\|')}
                <SwitchRow
                  label={tr('Исключить по параметрам прокси', 'Exclude by proxy parameters')}
                  desc={tr(
                    'Дополнительно исключать серверы по протоколу, транспорту, безопасности и портам.',
                    'Additionally exclude servers by protocol, transport, security, and ports.',
                  )}
                  checked={asBool(filterDraft.exclude_proxy_parameters, false)}
                  onChange={(next) => patchFilter({ exclude_proxy_parameters: next })}
                />
                {asBool(filterDraft.exclude_proxy_parameters, false) && (
                  <>
                    <FormRow label={tr('Исключить протоколы', 'Exclude protocols')} dataField="exclude_protocols">
                      <SearchableMultiSelect
                        values={parseStringList(filterDraft.exclude_protocols)}
                        choices={PROTOCOL_FILTER_CHOICES}
                        allowCustom
                        showChips
                        onChange={(next) => patchFilter({ exclude_protocols: next })}
                      />
                    </FormRow>
                    {rowDyn('exclude_transports', tr('Исключить транспорты', 'Exclude transports'), 'ws, grpc')}
                    {rowDyn('exclude_securities', tr('Исключить TLS/Security', 'Exclude security types'), 'tls, reality')}
                    {rowDyn('exclude_ports', tr('Исключить порты', 'Exclude ports'), '443', PORT_PRESET_MAP)}
                  </>
                )}
              </>
            )}
          </>
        )}
      </div>
      <ModalActions>
        <button type="button" class="btn" onClick={onClose}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button type="button" class="btn btn-primary" data-bal-settings-save onClick={handleSave}>
          {tr('Применить', 'Apply')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openBalancerSectionSettingsModal(
  props: Omit<BalancerSectionSettingsModalProps, 'onClose'>,
): string {
  const balType = asString(props.balancer?.balancer_type, 'urltest').trim().toUpperCase();
  const balName = props.balancer ? entityLabel(props.balancer) : props.balId;
  const balIdSafe = props.balancer ? entityId(props.balancer) : props.balId;
  const modalId = `balancer-settings-${balIdSafe}`;
  openModal({
    id: modalId,
    title: tr(
      `Настройки балансировщика в секции: [${balType}] ${balName}`,
      `Balancer settings in section: [${balType}] ${balName}`,
    ),
    size: 'lg',
    content: (
      <BalancerSectionSettingsModal
        {...props}
        onClose={() => closeModal(modalId)}
      />
    ),
  });
  return modalId;
}
