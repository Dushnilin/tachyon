import { useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { CommunityListPicker } from '../../components/CommunityListPicker';
import { DynamicList } from '../../components/DynamicList';
import { ModalActions } from '../../components/Modal';
import { SearchableMultiSelect } from '../../components/SearchableMultiSelect';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asString } from '../dashboard/helpers';
import { entityId, entityLabel, makeId, parseLineList, parseStringList } from './types';

export interface ConditionModalProps {
  initial?: JsonRecord | null;
  allConditions: JsonRecord[];
  onClose: () => void;
  onSaved: () => void;
}

type CondTab = 'general' | 'domains' | 'network';

function detectCycle(
  selfId: string,
  children: string[],
  allConditions: JsonRecord[],
): string | null {
  const byId = new Map<string, string[]>();
  for (const c of allConditions) {
    byId.set(entityId(c), parseStringList(c.children ?? c.members));
  }
  byId.set(selfId, children);
  const visited = new Set<string>();
  const walk = (id: string): boolean => {
    if (id === selfId && visited.size > 0) return true;
    if (visited.has(id)) return false;
    visited.add(id);
    for (const next of byId.get(id) ?? []) {
      if (walk(next)) return true;
    }
    return false;
  };
  for (const child of children) {
    if (child === selfId) return tr('Условие не может ссылаться на само себя.', 'Condition cannot reference itself.');
    visited.clear();
    visited.add(child);
    for (const next of byId.get(child) ?? []) {
      if (walk(next)) {
        return tr('Обнаружена циклическая ссылка между условиями.', 'Circular dependency detected between conditions.');
      }
    }
  }
  return null;
}

export function ConditionModal({
  initial,
  allConditions,
  onClose,
  onSaved,
}: ConditionModalProps) {
  const isNew = !initial || !entityId(initial);
  const [tab, setTab] = useState<CondTab>('general');
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [previewItems, setPreviewItems] = useState<string[] | null>(null);
  const [previewTitle, setPreviewTitle] = useState('');
  const [previewLoading, setPreviewLoading] = useState(false);
  const [draftTraceTarget, setDraftTraceTarget] = useState('youtube.com');
  const [draftTraceResult, setDraftTraceResult] = useState<string | null>(null);

  const [draft, setDraft] = useState<JsonRecord>(() => {
    const base: JsonRecord = initial ? { ...initial } : {};
    return {
      ...base,
      id: entityId(base) || makeId('cond'),
      enabled: base.enabled === undefined ? true : asBool(base.enabled, true),
      name: asString(base.name || base.label, ''),
      condition_type: asString(base.condition_type || base.operator, 'atomic'),
      children: parseStringList(base.children ?? base.members),
      expression: asString(base.expression, ''),
      invert: asBool(base.invert, false),
      community_lists: parseStringList(base.community_lists),
      community_subnets:
        base.community_subnets === undefined ? true : asBool(base.community_subnets, true),
      domains: parseStringList(base.domains),
      user_domains: parseStringList(base.user_domains),
      exclude_domains: parseStringList(base.exclude_domains),
      remote_domain_lists: parseStringList(base.remote_domain_lists),
      remote_subnet_lists: parseStringList(base.remote_subnet_lists),
      rule_set: parseStringList(base.rule_set),
      user_subnets: parseStringList(base.user_subnets),
      exclude_subnets: parseStringList(base.exclude_subnets),
      asn_list: parseStringList(base.asn_list),
      geoip_codes: parseStringList(base.geoip_codes),
      geosite_codes: parseStringList(base.geosite_codes),
      client_ips: parseStringList(base.client_ips),
      exclude_client_ips: parseStringList(base.exclude_client_ips),
      source_macs: parseStringList(base.source_macs),
      source_hostnames: parseStringList(base.source_hostnames),
      source_inbounds: parseStringList(base.source_inbounds),
      ports: parseStringList(base.ports),
      source_ports: parseStringList(base.source_ports),
      exclude_ports: parseStringList(base.exclude_ports),
      l4_proto: asString(base.l4_proto, ''),
      dscp: parseStringList(base.dscp),
      time_window: asString(base.time_window, ''),
      operator: asString(base.operator, 'all'),
      rule_set_with_subnets: parseStringList(base.rule_set_with_subnets),
      domain_ip_lists: parseStringList(base.domain_ip_lists),
      ip_cidr: parseStringList(base.ip_cidr),
      fully_routed_ips: parseStringList(base.fully_routed_ips),
      excluded_ips: parseStringList(base.excluded_ips),
      source_ip_cidr: parseStringList(base.source_ip_cidr),
      source_policies: parseStringList(base.source_policies),
      clash_modes: parseStringList(base.clash_modes),
      use_inline_ruleset: asBool(base.use_inline_ruleset, false),
      override_address: asString(base.override_address, ''),
      override_port: asString(base.override_port, ''),
      udp_timeout: asString(base.udp_timeout, ''),
      protocol: parseStringList(base.protocol),
      excluded_protocol: parseStringList(base.excluded_protocol),
      geoip_mode: asString(base.geoip_mode, 'include'),
      geoip_country: parseStringList(base.geoip_country),
    };
  });

  const deduplicateLines = (arr: string[]): string[] => {
    const seen = new Set<string>();
    const out: string[] = [];
    for (const line of arr) {
      const k = line.trim();
      if (!k || seen.has(k)) continue;
      seen.add(k);
      out.push(k);
    }
    return out;
  };

  const patch = (partial: JsonRecord) => setDraft((prev) => ({ ...prev, ...partial }));
  const ctype = asString(draft.condition_type, 'atomic').toLowerCase();
  const isComposite = ['all', 'any', 'not', 'composite', 'and', 'or'].includes(ctype);

  const memberChoices = useMemo(
    () =>
      allConditions
        .filter((c) => entityId(c) !== entityId(draft))
        .map((c) => ({
          value: entityId(c),
          label: entityLabel(c),
          badge: asString(c.condition_type, 'atomic'),
        })),
    [allConditions, draft],
  );

  const handlePreviewTrs = async (name: string) => {
    setPreviewLoading(true);
    setPreviewTitle(`${name}.trs`);
    setError('');
    try {
      const resp = await endpoints.rulesets.preview({
        name,
        format: 'trs',
        limit: 200,
      });
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Предпросмотр .trs недоступен', '.trs preview failed')));
        setPreviewItems(null);
        return;
      }
      const items = Array.isArray(resp.items) ? resp.items.map((x) => String(x)) : [];
      setPreviewItems(items);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setPreviewItems(null);
    } finally {
      setPreviewLoading(false);
    }
  };

  const handleDraftTrace = async () => {
    setError('');
    setDraftTraceResult(null);
    try {
      const resp = await endpoints.conditions.trace({
        mode: 'presence',
        target: draftTraceTarget.trim() || 'youtube.com',
        draft_condition: draft,
      });
      const section = asString(resp.matched_section || resp.section, 'direct');
      const reason = asString(resp.reason || resp.matched_rule, '');
      setDraftTraceResult(`${section}${reason ? ` · ${reason}` : ''}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleSave = async () => {
    const name = asString(draft.name).trim();
    if (!name) {
      setError(tr('Укажите название условия.', 'Condition name is required.'));
      setTab('general');
      return;
    }
    if (isComposite) {
      const cycleErr = detectCycle(entityId(draft), parseStringList(draft.children), allConditions);
      if (cycleErr) {
        setError(cycleErr);
        setTab('general');
        return;
      }
    }
    setSaving(true);
    setError('');
    try {
      const resp = await endpoints.conditions.save({ ...draft, name });
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Не удалось сохранить условие', 'Failed to save condition')));
        return;
      }
      showToast(
        isNew ? tr('Условие создано', 'Condition created') : tr('Условие сохранено', 'Condition saved'),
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

  const tabs: Array<{ id: CondTab; label: string }> = [
    { id: 'general', label: tr('Основное и логика', 'General & Logic') },
    { id: 'domains', label: tr('Домены и списки', 'Domains & Lists') },
    { id: 'network', label: tr('Устройства, IP и порты', 'Devices, IPs & Ports') },
  ];

  const selectedLists = parseStringList(draft.community_lists);

  return (
    <div class="ty-stack">
      <div class="ty-tabs" role="tablist">
        {tabs.map((item) => (
          <button
            key={item.id}
            type="button"
            role="tab"
            aria-selected={tab === item.id}
            class={`ty-tab${tab === item.id ? ' is-active' : ''}`}
            onClick={() => setTab(item.id)}
          >
            {item.label}
          </button>
        ))}
      </div>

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

      {tab === 'general' && (
        <div class="ty-stack">
          <div style={{ display: 'flex', gap: '16px', flexWrap: 'wrap' }}>
            <Switch
              checked={asBool(draft.enabled, true)}
              label={tr('Включено', 'Enabled')}
              onChange={(next) => patch({ enabled: next })}
            />
            <Switch
              checked={asBool(draft.invert, false)}
              label={tr('Инвертировать (NOT)', 'Invert (NOT)')}
              onChange={(next) => patch({ invert: next })}
            />
          </div>

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Название условия', 'Condition name')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="name"
                value={asString(draft.name)}
                placeholder={tr('Например: Видео-домены', 'e.g. Video domains')}
                onInput={(e) => patch({ name: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>

            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Тип условия', 'Condition type')}</span>
              <Select
                value={ctype}
                onChange={(val) => patch({ condition_type: val })}
                options={[
                  { value: 'atomic', label: tr('Атомарное (прямые правила)', 'Atomic matchers') },
                  { value: 'all', label: 'AND (all)' },
                  { value: 'any', label: 'OR (any)' },
                  { value: 'not', label: 'NOT' },
                  { value: 'composite', label: tr('Составное выражение', 'Composite expression') },
                ]}
              />
            </label>
          </div>

          {isComposite && (
            <div class="ty-stack">
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px', fontWeight: 500 }}>
                  {tr('Оператор объединения', 'Logical operator')}
                </span>
                <Select
                  value={asString(draft.operator, 'all')}
                  onChange={(val) => patch({ operator: val })}
                  options={[
                    { value: 'all', label: 'ALL (AND)' },
                    { value: 'any', label: 'ANY (OR)' },
                    { value: 'not', label: 'NOT' },
                  ]}
                />
              </label>
              <div class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px', fontWeight: 500 }}>
                  {tr('Вложенные условия (children)', 'Member conditions (children)')}
                </span>
                <SearchableMultiSelect
                  values={parseStringList(draft.children)}
                  choices={memberChoices}
                  showChips
                  onChange={(next) => patch({ children: next })}
                />
              </div>

              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px', fontWeight: 500 }}>
                  {tr('Булево выражение', 'Boolean expression')}
                </span>
                <input
                  type="text"
                  class="ty-input"
                  value={asString(draft.expression)}
                  placeholder="(cond_a AND cond_b) AND NOT cond_c"
                  onInput={(e) => patch({ expression: (e.currentTarget as HTMLInputElement).value })}
                />
              </label>
            </div>
          )}
        </div>
      )}

      {tab === 'domains' && (
        <div class="ty-stack">
          <div class="ty-stack" style={{ gap: '6px' }}>
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '8px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>
                {tr('Встроенные списки (.trs по умолчанию)', 'Community lists (.trs default)')}
              </span>
              <Switch
                checked={asBool(draft.community_subnets, true)}
                label={tr('Подключать подсети', 'Include subnets')}
                onChange={(next) => patch({ community_subnets: next })}
              />
            </div>
            <CommunityListPicker
              values={selectedLists}
              onChange={(next) => patch({ community_lists: next })}
            />
            {selectedLists.length > 0 && (
              <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px' }}>
                {selectedLists.map((listKey) => (
                  <button
                    key={listKey}
                    type="button"
                    class="btn btn-sm"
                    disabled={previewLoading}
                    onClick={() => void handlePreviewTrs(listKey)}
                  >
                    {tr('Предпросмотр', 'Preview')} {listKey}.trs
                  </button>
                ))}
              </div>
            )}
            {previewItems && (
              <div class="ty-stack" style={{ padding: '8px 10px', borderRadius: 'var(--r-btn)', border: '1px solid var(--border)', background: 'var(--bg)', gap: '4px' }}>
                <strong style={{ fontSize: '12px' }}>
                  {previewTitle} ({previewItems.length})
                </strong>
                <div style={{ maxHeight: '120px', overflowY: 'auto', fontFamily: 'var(--mono)', fontSize: '11.5px' }}>
                  {previewItems.join(', ')}
                </div>
              </div>
            )}
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <div class="ty-row" style={{ justifyContent: 'space-between', alignItems: 'center' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Свои домены / суффиксы (по строке)', 'Custom domains / suffixes')}</span>
              <button
                type="button"
                class="btn btn-sm"
                data-cond-dedupe-domains
                onClick={() => patch({ domains: deduplicateLines(parseStringList(draft.domains)) })}
              >
                {tr('Убрать дубликаты', 'Deduplicate')}
              </button>
            </div>
            <textarea
              class="ty-input"
              rows={3}
              value={parseStringList(draft.domains).join('\n')}
              placeholder="example.com"
              onInput={(e) => patch({ domains: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })}
            />
          </div>

          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Пользовательские домены (user_domains)', 'User domains (user_domains)')}</span>
            <textarea
              class="ty-input mono"
              rows={2}
              data-field="user_domains"
              value={parseStringList(draft.user_domains).join('\n')}
              onInput={(e) => patch({ user_domains: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })}
            />
          </label>

          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Исключённые домены', 'Excluded domains')}</span>
            <textarea
              class="ty-input"
              rows={2}
              value={parseStringList(draft.exclude_domains).join('\n')}
              onInput={(e) => patch({ exclude_domains: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })}
            />
          </label>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Rule-sets (rule_set)', 'Rule-sets (rule_set)')}</span>
            <DynamicList
              values={parseStringList(draft.rule_set)}
              placeholder="https://.../list.trs"
              onChange={(next) => patch({ rule_set: next })}
            />
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Удалённые списки подсетей', 'Remote subnet lists')}</span>
            <DynamicList
              values={parseStringList(draft.remote_subnet_lists)}
              placeholder="https://.../subnets.txt"
              onChange={(next) => patch({ remote_subnet_lists: next })}
            />
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Списки domain_ip_lists', 'domain_ip_lists')}</span>
            <DynamicList
              values={parseStringList(draft.domain_ip_lists)}
              placeholder="https://.../list.txt"
              onChange={(next) => patch({ domain_ip_lists: next })}
            />
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Rule-set с подсетями (rule_set_with_subnets)', 'Rule-set with subnets')}</span>
            <DynamicList
              values={parseStringList(draft.rule_set_with_subnets)}
              placeholder="https://.../list.trs"
              onChange={(next) => patch({ rule_set_with_subnets: next })}
            />
          </div>

          <Switch
            checked={asBool(draft.use_inline_ruleset, false)}
            label={tr('Встроенный rule-set (use_inline_ruleset)', 'Use inline ruleset')}
            onChange={(next) => patch({ use_inline_ruleset: next })}
          />

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>GeoIP Mode</span>
              <Select
                value={asString(draft.geoip_mode, 'include')}
                onChange={(val) => patch({ geoip_mode: val })}
                options={[
                  { value: 'include', label: 'include' },
                  { value: 'exclude', label: 'exclude' },
                ]}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>GeoIP Countries</span>
              <input
                type="text"
                class="ty-input mono"
                value={parseStringList(draft.geoip_country).join(', ')}
                placeholder="ru, de"
                onInput={(e) => patch({ geoip_country: parseStringList((e.currentTarget as HTMLInputElement).value) })}
              />
            </label>
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Удалённые списки доменов (.trs / URL)', 'Remote domain lists (.trs / URL)')}</span>
            <DynamicList
              values={parseStringList(draft.remote_domain_lists)}
              placeholder="https://raw.githubusercontent.com/.../list.trs"
              onChange={(next) => patch({ remote_domain_lists: next })}
            />
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Подсети (CIDR)', 'Subnets (CIDR)')}</span>
            <DynamicList
              values={parseStringList(draft.user_subnets)}
              placeholder="1.1.1.0/24"
              onChange={(next) => patch({ user_subnets: next })}
            />
          </div>

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>GeoIP</span>
              <input
                type="text"
                class="ty-input"
                value={parseStringList(draft.geoip_codes).join(', ')}
                placeholder="ru, de"
                onInput={(e) => patch({ geoip_codes: parseStringList((e.currentTarget as HTMLInputElement).value) })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>GeoSite</span>
              <input
                type="text"
                class="ty-input"
                value={parseStringList(draft.geosite_codes).join(', ')}
                placeholder="youtube, openai"
                onInput={(e) => patch({ geosite_codes: parseStringList((e.currentTarget as HTMLInputElement).value) })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>ASN</span>
              <input
                type="text"
                class="ty-input"
                value={parseStringList(draft.asn_list).join(', ')}
                placeholder="AS13335"
                onInput={(e) => patch({ asn_list: parseStringList((e.currentTarget as HTMLInputElement).value) })}
              />
            </label>
          </div>
        </div>
      )}

      {tab === 'network' && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
            <div class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('IP клиентов', 'Client IPs')}</span>
              <DynamicList
                values={parseStringList(draft.client_ips)}
                placeholder="192.168.1.50"
                onChange={(next) => patch({ client_ips: next })}
              />
            </div>

            <div class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('MAC-адреса', 'Source MACs')}</span>
              <DynamicList
                values={parseStringList(draft.source_macs)}
                placeholder="AA:BB:CC:11:22:33"
                onChange={(next) => patch({ source_macs: next })}
              />
            </div>
          </div>

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Порты назначения', 'Destination ports')}</span>
              <input
                type="text"
                class="ty-input"
                value={parseStringList(draft.ports).join(', ')}
                placeholder="443, 8443"
                onInput={(e) => patch({ ports: parseStringList((e.currentTarget as HTMLInputElement).value) })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Порты источника', 'Source ports')}</span>
              <input
                type="text"
                class="ty-input"
                value={parseStringList(draft.source_ports).join(', ')}
                onInput={(e) => patch({ source_ports: parseStringList((e.currentTarget as HTMLInputElement).value) })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>L4</span>
              <Select
                value={asString(draft.l4_proto)}
                onChange={(val) => patch({ l4_proto: val })}
                options={[
                  { value: '', label: tr('Любой', 'Any') },
                  { value: 'tcp', label: 'TCP' },
                  { value: 'udp', label: 'UDP' },
                ]}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Окно времени', 'Time window')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.time_window)}
                placeholder="22:00-08:00"
                onInput={(e) => patch({ time_window: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>ip_cidr</span>
              <input type="text" class="ty-input mono" data-field="ip_cidr" value={parseStringList(draft.ip_cidr).join(', ')} placeholder="1.1.1.0/24" onInput={(e) => patch({ ip_cidr: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>fully_routed_ips</span>
              <input type="text" class="ty-input mono" data-field="fully_routed_ips" value={parseStringList(draft.fully_routed_ips).join(', ')} onInput={(e) => patch({ fully_routed_ips: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>exclude_subnets</span>
              <input type="text" class="ty-input mono" data-field="exclude_subnets" value={parseStringList(draft.exclude_subnets).join(', ')} onInput={(e) => patch({ exclude_subnets: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>excluded_ips</span>
              <input type="text" class="ty-input mono" data-field="excluded_ips" value={parseStringList(draft.excluded_ips).join(', ')} onInput={(e) => patch({ excluded_ips: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>exclude_client_ips</span>
              <input type="text" class="ty-input mono" value={parseStringList(draft.exclude_client_ips).join(', ')} onInput={(e) => patch({ exclude_client_ips: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>source_ip_cidr</span>
              <input type="text" class="ty-input mono" value={parseStringList(draft.source_ip_cidr).join(', ')} onInput={(e) => patch({ source_ip_cidr: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>source_hostnames</span>
              <input type="text" class="ty-input mono" data-field="source_hostnames" value={parseStringList(draft.source_hostnames).join(', ')} onInput={(e) => patch({ source_hostnames: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>source_inbounds</span>
              <input type="text" class="ty-input mono" data-field="source_inbounds" value={parseStringList(draft.source_inbounds).join(', ')} onInput={(e) => patch({ source_inbounds: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>exclude_ports</span>
              <input type="text" class="ty-input mono" value={parseStringList(draft.exclude_ports).join(', ')} onInput={(e) => patch({ exclude_ports: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>dscp</span>
              <input type="text" class="ty-input mono" data-field="dscp" value={parseStringList(draft.dscp).join(', ')} placeholder="ef, af41" onInput={(e) => patch({ dscp: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>source_policies</span>
              <input type="text" class="ty-input mono" data-field="source_policies" value={parseStringList(draft.source_policies).join(', ')} onInput={(e) => patch({ source_policies: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>clash_modes</span>
              <input type="text" class="ty-input mono" data-field="clash_modes" value={parseStringList(draft.clash_modes).join(', ')} onInput={(e) => patch({ clash_modes: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>protocol</span>
              <input type="text" class="ty-input mono" value={parseStringList(draft.protocol).join(', ')} placeholder="tls, quic, http" onInput={(e) => patch({ protocol: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>excluded_protocol</span>
              <input type="text" class="ty-input mono" value={parseStringList(draft.excluded_protocol).join(', ')} onInput={(e) => patch({ excluded_protocol: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>override_address</span>
              <input type="text" class="ty-input mono" value={asString(draft.override_address)} onInput={(e) => patch({ override_address: (e.currentTarget as HTMLInputElement).value })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>override_port</span>
              <input type="text" class="ty-input mono" value={asString(draft.override_port)} onInput={(e) => patch({ override_port: (e.currentTarget as HTMLInputElement).value })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>udp_timeout</span>
              <input type="text" class="ty-input mono" value={asString(draft.udp_timeout)} placeholder="5m" onInput={(e) => patch({ udp_timeout: (e.currentTarget as HTMLInputElement).value })} />
            </label>
          </div>
        </div>
      )}

      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          flexWrap: 'wrap',
          gap: '8px',
          padding: '8px 10px',
          borderRadius: 'var(--r-btn)',
          border: '1px solid var(--border)',
          background: 'var(--bg)',
        }}
      >
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 180px' }}
          value={draftTraceTarget}
          placeholder="youtube.com"
          onInput={(e) => setDraftTraceTarget((e.currentTarget as HTMLInputElement).value)}
        />
        <button
          type="button"
          class="btn btn-sm"
          data-draft-trace
          onClick={() => void handleDraftTrace()}
        >
          {tr('Проверить черновик', 'Test draft')}
        </button>
        {draftTraceResult && (
          <span class="tachyon-studio-chip" style={{ fontFamily: 'var(--mono)' }}>
            {draftTraceResult}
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
