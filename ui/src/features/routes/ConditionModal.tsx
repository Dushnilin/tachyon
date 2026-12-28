import { useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { CommunityListPicker } from '../../components/CommunityListPicker';
import { DynamicList } from '../../components/DynamicList';
import { FormRow, SwitchRow } from '../../components/FormRow';
import { ModalActions } from '../../components/Modal';
import { SearchableMultiSelect } from '../../components/SearchableMultiSelect';
import { Select } from '../../components/Select';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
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

const LEGACY_KEYS = [
  'operator',
  'ip_cidr',
  'excluded_ips',
  'geoip_country',
  'source_ip_cidr',
  'label',
  'members',
  'excluded_domains',
  'ip_cidrs',
] as const;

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
      user_subnets: parseStringList(base.user_subnets ?? base.ip_cidr),
      exclude_subnets: parseStringList(base.exclude_subnets),
      asn_list: parseStringList(base.asn_list),
      geoip_codes: parseStringList(base.geoip_codes ?? base.geoip_country),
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
      rule_set_with_subnets: parseStringList(base.rule_set_with_subnets),
      domain_ip_lists: parseStringList(base.domain_ip_lists),
      fully_routed_ips: parseStringList(base.fully_routed_ips),
      source_policies: parseStringList(base.source_policies),
      clash_modes: parseStringList(base.clash_modes),
      use_inline_ruleset: asBool(base.use_inline_ruleset, false),
      override_address: asString(base.override_address, ''),
      override_port: asNumber(base.override_port, 0),
      udp_timeout: asString(base.udp_timeout, ''),
      protocol: parseStringList(base.protocol),
      excluded_protocol: parseStringList(base.excluded_protocol),
      geoip_mode: asString(base.geoip_mode, 'include'),
    };
  });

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
      const out: JsonRecord = { ...draft, name };
      for (const key of LEGACY_KEYS) delete out[key];
      out.override_port = Math.max(0, Math.min(65535, Math.floor(Number(out.override_port) || 0)));
      const resp = await endpoints.conditions.save(out);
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

  const tabs: Array<[CondTab, string]> = [
    ['general', tr('Основное и логика', 'General & Logic')],
    ['domains', tr('Домены и списки', 'Domains & Lists')],
    ['network', tr('Устройства, IP и порты', 'Devices, IPs & Ports')],
  ];

  const listFields: Array<[string, string, string]> = [
    ['rule_set', tr('Наборы правил (.trs / .srs / .json / URL)', 'Rule sets (.trs / .srs / .json / URL)'), 'https://.../list.trs'],
    ['rule_set_with_subnets', tr('Наборы правил с подсетями', 'Rule sets with subnets'), 'https://.../list.trs'],
    ['domain_ip_lists', tr('Текстовые списки доменов и IP (.lst / .txt)', 'Text domain and IP lists (.lst / .txt)'), 'https://.../list.txt'],
    ['remote_domain_lists', tr('Удалённые списки доменов (.trs / URL)', 'Remote domain lists (.trs / URL)'), 'https://.../list.trs'],
    ['remote_subnet_lists', tr('Удалённые списки подсетей', 'Remote subnet lists'), 'https://.../subnets.txt'],
    ['user_subnets', tr('IP-адреса и подсети назначения (CIDR)', 'Destination IPs and subnets (CIDR)'), '1.1.1.0/24'],
  ];

  const csvNetFields: Array<[string, string, string]> = [
    ['ports', tr('Порты назначения', 'Destination ports'), '443, 8443'],
    ['source_ports', tr('Порты источника', 'Source ports'), '1024-65535'],
    ['exclude_ports', tr('Исключённые порты', 'Excluded ports'), '80'],
    ['fully_routed_ips', tr('Полностью маршрутизируемые IP / хосты (напрямую в NFT)', 'Fully routed IPs / hosts (direct in NFT)'), '192.168.1.50'],
    ['exclude_subnets', tr('Исключённые целевые подсети (CIDR)', 'Excluded destination subnets (CIDR)'), '10.0.0.0/8'],
    ['exclude_client_ips', tr('Исключённые устройства-источники (IP / MAC клиента)', 'Excluded source devices (client IP / MAC)'), '192.168.1.10'],
    ['source_hostnames', tr('Имена устройств-источников', 'Source device hostnames'), 'apple-tv'],
    ['source_inbounds', tr('Входящие серверы (захват трафика)', 'Inbound servers (traffic capture)'), 'vless-in'],
    ['dscp', tr('DSCP-метки (QoS)', 'DSCP tags (QoS)'), 'ef, af41'],
    ['source_policies', tr('Политики Keenetic источника', 'Source Keenetic policies'), 'Policy0'],
    ['clash_modes', tr('Режимы Clash', 'Clash modes'), 'rule, global'],
    ['protocol', tr('Фильтр типа трафика', 'Traffic type filter'), 'tls, quic, http'],
    ['excluded_protocol', tr('Исключить типы трафика', 'Exclude traffic types'), 'dns'],
  ];

  const textNetFields: Array<[string, string, string]> = [
    ['time_window', tr('Окно времени', 'Time window'), '22:00-08:00'],
    ['override_address', tr('Переопределить целевой адрес', 'Override destination address'), '127.0.0.1'],
    ['udp_timeout', tr('UDP-таймаут для правила', 'UDP timeout for rule'), '5m'],
  ];

  const geoCsvFields: Array<[string, string, string]> = [
    ['geoip_codes', tr('Страны GeoIP (ISO)', 'GeoIP countries (ISO)'), 'ru, de'],
    ['geosite_codes', tr('Категории GeoSite', 'GeoSite categories'), 'youtube, openai'],
    ['asn_list', tr('Номера ASN', 'ASN list'), 'AS13335'],
  ];

  const dedupeDomains = () => {
    const seen = new Set<string>();
    const out: string[] = [];
    for (const line of parseStringList(draft.domains)) {
      const k = line.trim();
      if (!k || seen.has(k)) continue;
      seen.add(k);
      out.push(k);
    }
    patch({ domains: out });
  };

  return (
    <div class="ty-stack">
      <div class="ty-tabs" role="tablist">
        {tabs.map(([id, label]) => (
          <button
            key={id}
            type="button"
            role="tab"
            aria-selected={tab === id}
            class={`ty-tab${tab === id ? ' is-active' : ''}`}
            onClick={() => setTab(id)}
          >
            {label}
          </button>
        ))}
      </div>

      {error && (
        <div role="alert" class="badge badge-danger" style={{ whiteSpace: 'normal' }}>
          {error}
        </div>
      )}

      {tab === 'general' && (
        <div class="ty-schema-form">
          <SwitchRow
            label={tr('Включить', 'Enable')}
            checked={asBool(draft.enabled, true)}
            onChange={(next) => patch({ enabled: next })}
          />
          <SwitchRow
            label={tr('Инвертировать условие (НЕ / NOT)', 'Invert condition (NOT)')}
            checked={asBool(draft.invert, false)}
            onChange={(next) => patch({ invert: next })}
          />
          <FormRow label={tr('Название условия', 'Condition name')}>
            <input
              type="text"
              class="ty-input"
              data-field="name"
              value={asString(draft.name)}
              placeholder={tr('Например: Видео-домены', 'e.g. Video domains')}
              onInput={(e) => patch({ name: (e.currentTarget as HTMLInputElement).value })}
            />
          </FormRow>
          <FormRow label={tr('Тип условия', 'Condition type')}>
            <Select
              value={ctype}
              onChange={(val) => patch({ condition_type: val })}
              options={[
                { value: 'atomic', label: tr('Атомарные условия', 'Atomic conditions') },
                { value: 'all', label: tr('Составное булево правило (И / AND)', 'Composite boolean rule (AND)') },
                { value: 'any', label: tr('Составное булево правило (ИЛИ / OR)', 'Composite boolean rule (OR)') },
                { value: 'not', label: tr('Составное булево правило (НЕ / NOT)', 'Composite boolean rule (NOT)') },
                { value: 'composite', label: tr('Составное булево правило (И / ИЛИ / НЕ)', 'Composite boolean rule (AND / OR / NOT)') },
              ]}
            />
          </FormRow>
          {isComposite && (
            <>
              <FormRow label={tr('Входящие условия', 'Member conditions')}>
                <SearchableMultiSelect
                  values={parseStringList(draft.children)}
                  choices={memberChoices}
                  showChips
                  onChange={(next) => patch({ children: next })}
                />
              </FormRow>
              <FormRow label={tr('Расширенное булево выражение', 'Extended boolean expression')}>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.expression)}
                  placeholder="(cond_a AND cond_b) AND NOT cond_c"
                  onInput={(e) => patch({ expression: (e.currentTarget as HTMLInputElement).value })}
                />
              </FormRow>
            </>
          )}
        </div>
      )}

      {tab === 'domains' && (
        <div class="ty-schema-form">
          <FormRow label={tr('Списки сервисов сообщества', 'Community service lists')}>
            <CommunityListPicker
              values={parseStringList(draft.community_lists)}
              onChange={(next) => patch({ community_lists: next })}
            />
          </FormRow>
          <SwitchRow
            label={tr('Маршрутизировать подсети из списков сообщества', 'Route subnets from community lists')}
            checked={asBool(draft.community_subnets, true)}
            onChange={(next) => patch({ community_subnets: next })}
          />
          <FormRow label={tr('Домены и суффиксы', 'Domains and suffixes')}>
            <div class="ty-stack" style={{ gap: '4px' }}>
              <div class="ty-row" style={{ justifyContent: 'flex-end' }}>
                <button type="button" class="btn btn-sm" data-cond-dedupe-domains onClick={dedupeDomains}>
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
          </FormRow>
          <FormRow label={tr('Автоопределённые домены', 'Auto-detected domains')}>
            <textarea
              class="ty-input mono"
              rows={2}
              data-field="user_domains"
              value={parseStringList(draft.user_domains).join('\n')}
              onInput={(e) => patch({ user_domains: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })}
            />
          </FormRow>
          <FormRow label={tr('Исключённые домены', 'Excluded domains')}>
            <textarea
              class="ty-input"
              rows={2}
              value={parseStringList(draft.exclude_domains).join('\n')}
              onInput={(e) => patch({ exclude_domains: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })}
            />
          </FormRow>
          {listFields.map(([key, label, ph]) => (
            <FormRow key={key} label={label}>
              <DynamicList
                values={parseStringList(draft[key])}
                placeholder={ph}
                onChange={(next) => patch({ [key]: next })}
              />
            </FormRow>
          ))}
          <SwitchRow
            label={tr('Встроенный Rule-Set (type: inline)', 'Inline Rule-Set (type: inline)')}
            checked={asBool(draft.use_inline_ruleset, false)}
            onChange={(next) => patch({ use_inline_ruleset: next })}
          />
          <FormRow label={tr('Режим GeoIP', 'GeoIP mode')}>
            <Select
              value={asString(draft.geoip_mode, 'include')}
              onChange={(val) => patch({ geoip_mode: val })}
              options={[
                { value: 'include', label: tr('Включить выбранные страны', 'Include selected countries') },
                { value: 'exclude', label: tr('Исключить выбранные страны', 'Exclude selected countries') },
                { value: 'exclude_direct', label: tr('Исключить выбранные страны (напрямую)', 'Exclude selected countries (direct)') },
                { value: 'include_all', label: tr('Включить выбранные страны и весь остальной трафик', 'Include selected countries and all other traffic') },
              ]}
            />
          </FormRow>
          {geoCsvFields.map(([key, label, ph]) => (
            <FormRow key={key} label={label}>
              <input
                type="text"
                class="ty-input"
                value={parseStringList(draft[key]).join(', ')}
                placeholder={ph}
                onInput={(e) => patch({ [key]: parseStringList((e.currentTarget as HTMLInputElement).value) })}
              />
            </FormRow>
          ))}
        </div>
      )}

      {tab === 'network' && (
        <div class="ty-schema-form">
          <FormRow label={tr('IP-адреса и подсети устройств-источников', 'Source device IPs and subnets')}>
            <DynamicList
              values={parseStringList(draft.client_ips)}
              placeholder="192.168.1.50"
              onChange={(next) => patch({ client_ips: next })}
            />
          </FormRow>
          <FormRow label={tr('MAC-адреса устройств-источников', 'Source device MAC addresses')}>
            <DynamicList
              values={parseStringList(draft.source_macs)}
              placeholder="AA:BB:CC:11:22:33"
              onChange={(next) => patch({ source_macs: next })}
            />
          </FormRow>
          <FormRow label={tr('Транспортный протокол', 'Transport protocol')}>
            <Select
              value={asString(draft.l4_proto)}
              onChange={(val) => patch({ l4_proto: val })}
              options={[
                { value: '', label: tr('Любой', 'Any') },
                { value: 'tcp', label: 'TCP' },
                { value: 'udp', label: 'UDP' },
              ]}
            />
          </FormRow>
          {csvNetFields.map(([key, label, ph]) => (
            <FormRow key={key} label={label}>
              <input
                type="text"
                class="ty-input mono"
                data-field={key}
                value={parseStringList(draft[key]).join(', ')}
                placeholder={ph}
                onInput={(e) => patch({ [key]: parseStringList((e.currentTarget as HTMLInputElement).value) })}
              />
            </FormRow>
          ))}
          {textNetFields.map(([key, label, ph]) => (
            <FormRow key={key} label={label}>
              <input
                type="text"
                class="ty-input mono"
                data-field={key}
                value={asString(draft[key])}
                placeholder={ph}
                onInput={(e) => patch({ [key]: (e.currentTarget as HTMLInputElement).value })}
              />
            </FormRow>
          ))}
          <FormRow label={tr('Переопределить целевой порт', 'Override destination port')}>
            <input
              type="number"
              min={0}
              max={65535}
              class="ty-input mono ty-tabnum"
              data-field="override_port"
              value={asNumber(draft.override_port, 0) || ''}
              placeholder="0"
              onInput={(e) =>
                patch({
                  override_port: Math.max(
                    0,
                    Math.min(65535, Math.floor(Number((e.currentTarget as HTMLInputElement).value) || 0)),
                  ),
                })
              }
            />
          </FormRow>
        </div>
      )}

      <div
        class="ty-row"
        style={{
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
        <button type="button" class="btn btn-sm" data-draft-trace onClick={() => void handleDraftTrace()}>
          {tr('Проверить черновик', 'Test draft')}
        </button>
        {draftTraceResult && <span class="tachyon-studio-chip mono">{draftTraceResult}</span>}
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
