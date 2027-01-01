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
import { appStore } from '../../store/appStore';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import {
  useLanDeviceChoices,
  useLanDevices,
} from '../clients/lanDeviceChoices';
import { getFieldDesc } from './fieldDescs';
import {
  DSCP_CHOICES,
  GEOIP_COUNTRY_CHOICES,
  PORT_PRESET_MAP,
  entityId,
  entityLabel,
  getBuiltInLstPresets,
  getBuiltInTrsPresets,
  getClashModeChoices,
  getGeoipModeOptions,
  getInboundServerChoices,
  getTrafficProtocolChoices,
  isKeeneticHidden,
  makeId,
  parseLineList,
  parseStringList,
  readStoreEntities,
} from './types';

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

const LEGACY_KEYS = 'operator ip_cidr excluded_ips geoip_country source_ip_cidr label members excluded_domains ip_cidrs'.split(' ');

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

  const storeSnap = appStore.getState().store;
  const allStoreSections = useMemo(
    () => readStoreEntities(storeSnap).sections.filter((s) => Boolean(entityId(s))),
    [storeSnap],
  );
  const selfCondId = entityId(initial ?? {});
  const initialTargetSections = useMemo(
    () =>
      selfCondId
        ? allStoreSections
            .filter((s) => parseStringList(s.condition_refs).includes(selfCondId))
            .map((s) => entityId(s))
        : [],
    [allStoreSections, selfCondId],
  );
  const [targetSections, setTargetSections] = useState<string[]>(initialTargetSections);
  const sectionChoices = useMemo(
    () => allStoreSections.map((s) => ({ value: entityId(s), label: entityLabel(s) })),
    [allStoreSections],
  );

  const [draft, setDraft] = useState<JsonRecord>(() => {
    const base: JsonRecord = initial ? { ...initial } : {};
    const out: JsonRecord = { ...base };
    for (const k of 'expression l4_proto time_window override_address udp_timeout'.split(' ')) out[k] = asString(base[k], '');
    for (const k of 'community_lists domains user_domains exclude_domains remote_domain_lists remote_subnet_lists rule_set exclude_subnets asn_list geosite_codes client_ips exclude_client_ips source_macs source_hostnames source_inbounds ports source_ports exclude_ports dscp rule_set_with_subnets domain_ip_lists fully_routed_ips source_policies clash_modes protocol excluded_protocol'.split(' ')) out[k] = parseStringList(base[k]);
    const uniqMerge = (...parts: unknown[]): string[] => {
      const seen = new Set<string>();
      const res: string[] = [];
      for (const p of parts) {
        for (const item of parseStringList(p)) {
          if (!item || seen.has(item)) continue;
          seen.add(item);
          res.push(item);
        }
      }
      return res;
    };
    const rawType = asString(base.condition_type, '').toLowerCase();
    const rawOp = asString(base.operator, '').toLowerCase();
    let conditionType = rawType || rawOp || 'atomic';
    if (conditionType === 'composite') {
      conditionType = rawOp === 'or' || rawOp === 'any' ? 'any' : rawOp === 'not' ? 'not' : 'all';
    }
    return {
      ...out,
      id: entityId(base) || makeId('cond'),
      enabled: base.enabled === undefined ? true : asBool(base.enabled, true),
      name: asString(base.name || base.label, ''),
      condition_type: conditionType,
      children: parseStringList(base.children ?? base.members),
      invert: asBool(base.invert, false),
      community_subnets: base.community_subnets === undefined ? true : asBool(base.community_subnets, true),
      domains: uniqMerge(base.domains, base.domain, base.domain_suffix, base.domain_keyword, base.domain_regex),
      exclude_domains: uniqMerge(base.exclude_domains, base.excluded_domains),
      client_ips: uniqMerge(base.client_ips, base.source_ip_cidr),
      exclude_client_ips: uniqMerge(base.exclude_client_ips, base.excluded_ips),
      user_subnets: uniqMerge(base.user_subnets, base.ip_cidr, base.ip_cidrs),
      geoip_codes: uniqMerge(base.geoip_codes, base.geoip_country),
      use_inline_ruleset: asBool(base.use_inline_ruleset, false),
      override_port: asNumber(base.override_port, 0),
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
      const cid = entityId(out);
      const wantSet = new Set(targetSections);
      const initSet = new Set(initialTargetSections);
      const changed =
        wantSet.size !== initSet.size || [...wantSet].some((id) => !initSet.has(id));
      if (changed && cid) {
        for (const sec of allStoreSections) {
          const sid = entityId(sec);
          const curRefs = parseStringList(sec.condition_refs);
          const has = curRefs.includes(cid);
          const want = wantSet.has(sid);
          if (want !== has) {
            const nextRefs = want ? [...curRefs, cid] : curRefs.filter((x) => x !== cid);
            await endpoints.sections.save({ ...sec, condition_refs: nextRefs });
          }
        }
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

  const tabs: Array<[CondTab, string]> = isComposite
    ? [['general', tr('Основное и логика', 'General & Logic')]]
    : [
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
  ];

  const inboundChoices = useMemo(() => getInboundServerChoices(storeSnap), [storeSnap]);
  const { refresh: refreshLan } = useLanDevices();
  const lanIpChoices = useLanDeviceChoices('ip', [
    ...parseStringList(draft.client_ips),
    ...parseStringList(draft.fully_routed_ips),
  ]).choices;
  const lanMacChoices = useLanDeviceChoices('mac', parseStringList(draft.source_macs)).choices;
  const lanIpOrMacChoices = useLanDeviceChoices('ip_or_mac', parseStringList(draft.exclude_client_ips)).choices;
  const trafficChoices = useMemo(() => getTrafficProtocolChoices(), []);
  const clashChoices = useMemo(() => getClashModeChoices(), []);
  const showKeenetic = !isKeeneticHidden() || parseStringList(draft.source_policies).length > 0;

  const netListFields: Array<[string, string, string]> = [
    ['ports', tr('Порты назначения', 'Destination ports'), '443, 8443'],
    ['source_ports', tr('Порты источника', 'Source ports'), '1024-65535'],
    ['exclude_ports', tr('Исключённые порты', 'Excluded ports'), '80'],
    ['exclude_subnets', tr('Исключённые целевые подсети (CIDR)', 'Excluded destination subnets (CIDR)'), '10.0.0.0/8'],
    ['source_hostnames', tr('Имена устройств-источников', 'Source device hostnames'), 'workstation'],
    ['dscp', tr('DSCP-метки (QoS)', 'DSCP tags (QoS)'), '46, 0x2e, 34'],
  ];

  const textNetFields: Array<[string, string, string]> = [
    ['time_window', tr('Окно времени', 'Time window'), '22:00-08:00'],
    ['override_address', tr('Переопределить целевой адрес', 'Override destination address'), '127.0.0.1'],
    ['udp_timeout', tr('UDP-таймаут для правила', 'UDP timeout for rule'), '5m'],
  ];

  const geoExtraLists: Array<[string, string, string]> = [
    ['geosite_codes', tr('Категории GeoSite', 'GeoSite categories'), 'youtube'],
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

  const rowLst = (k: string, lbl: string, ph?: string, choices?: Record<string, string>) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)} dataField={k}>
      {choices && Object.keys(choices).length > 0 ? (
        <SearchableMultiSelect
          values={parseStringList(draft[k])}
          choices={Object.entries(choices).map(([value, label]) => ({ value, label: label || value }))}
          allowCustom
          showChips
          placeholder={ph}
          onChange={(next) => patch({ [k]: next })}
        />
      ) : (
        <DynamicList values={parseStringList(draft[k])} placeholder={ph} onChange={(next) => patch({ [k]: next })} />
      )}
    </FormRow>
  );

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
            desc={getFieldDesc('enabled')}
            checked={asBool(draft.enabled, true)}
            onChange={(next) => patch({ enabled: next })}
          />
          <SwitchRow
            label={tr('Инвертировать условие (НЕ / NOT)', 'Invert condition (NOT)')}
            desc={getFieldDesc('invert')}
            checked={asBool(draft.invert, false)}
            onChange={(next) => patch({ invert: next })}
          />
          <FormRow label={tr('Название условия', 'Condition name')} desc={getFieldDesc('name')}>
            <input
              type="text"
              class="ty-input"
              data-field="name"
              value={asString(draft.name)}
              placeholder={tr('Например: Видео-домены', 'e.g. Video domains')}
              onInput={(e) => patch({ name: (e.currentTarget as HTMLInputElement).value })}
            />
          </FormRow>
          <FormRow label={tr('Тип условия', 'Condition type')} desc={getFieldDesc('condition_type')}>
            <Select
              value={ctype === 'composite' ? 'all' : ctype}
              onChange={(val) => {
                patch({ condition_type: val });
                if (val !== 'atomic' && tab !== 'general') setTab('general');
              }}
              options={[
                { value: 'atomic', label: tr('Атомарные условия', 'Atomic conditions') },
                { value: 'all', label: tr('Составное булево правило (И / AND)', 'Composite boolean rule (AND)') },
                { value: 'any', label: tr('Составное булево правило (ИЛИ / OR)', 'Composite boolean rule (OR)') },
                { value: 'not', label: tr('Составное булево правило (НЕ / NOT)', 'Composite boolean rule (NOT)') },
              ]}
            />
          </FormRow>
          {sectionChoices.length > 0 && (
            <FormRow label={tr('Используется в секциях', 'Used in sections')} dataField="_target_sections">
              <SearchableMultiSelect
                values={targetSections}
                choices={sectionChoices}
                showChips
                placeholder={tr('Выберите секции…', 'Select sections…')}
                onChange={setTargetSections}
              />
            </FormRow>
          )}
          {isComposite && (
            <>
              <FormRow label={tr('Входящие условия', 'Member conditions')} desc={getFieldDesc('children')}>
                <SearchableMultiSelect
                  values={parseStringList(draft.children)}
                  choices={memberChoices}
                  showChips
                  onChange={(next) => patch({ children: next })}
                />
              </FormRow>
              <FormRow label={tr('Расширенное булево выражение', 'Extended boolean expression')} desc={getFieldDesc('condition_expression')}>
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

      {!isComposite && tab === 'domains' && (
        <div class="ty-schema-form">
          <FormRow label={tr('Списки сервисов сообщества', 'Community service lists')} desc={getFieldDesc('community_lists')}>
            <CommunityListPicker
              values={parseStringList(draft.community_lists)}
              onChange={(next) => patch({ community_lists: next })}
            />
          </FormRow>
          <SwitchRow
            label={tr('Маршрутизировать подсети из списков сообщества', 'Route subnets from community lists')}
            desc={getFieldDesc('community_subnets')}
            checked={asBool(draft.community_subnets, true)}
            onChange={(next) => patch({ community_subnets: next })}
          />
          <FormRow label={tr('Домены и суффиксы', 'Domains and suffixes')} desc={getFieldDesc('domains')}>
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
          <FormRow label={tr('Автоопределённые домены', 'Auto-detected domains')} desc={getFieldDesc('user_domains')}>
            <textarea
              class="ty-input mono"
              rows={2}
              data-field="user_domains"
              value={parseStringList(draft.user_domains).join('\n')}
              onInput={(e) => patch({ user_domains: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })}
            />
          </FormRow>
          <FormRow label={tr('Исключённые домены', 'Excluded domains')} desc={getFieldDesc('exclude_domains')}>
            <textarea
              class="ty-input"
              rows={2}
              value={parseStringList(draft.exclude_domains).join('\n')}
              onInput={(e) => patch({ exclude_domains: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })}
            />
          </FormRow>
          {listFields.map(([key, label, ph]) =>
            rowLst(
              key,
              label,
              ph,
              key === 'rule_set' || key === 'rule_set_with_subnets'
                ? getBuiltInTrsPresets()
                : key === 'domain_ip_lists'
                  ? getBuiltInLstPresets()
                  : undefined,
            ),
          )}
          <FormRow label={tr('IP-адреса и подсети назначения (CIDR)', 'Destination IPs and subnets (CIDR)')} desc={getFieldDesc('user_subnets')}>
            <textarea class="ty-textarea mono" rows={3} data-field="user_subnets" value={parseStringList(draft.user_subnets).join('\n')} placeholder="1.1.1.0/24" onInput={(e) => patch({ user_subnets: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })} />
          </FormRow>
          <SwitchRow
            label={tr('Встроенный Rule-Set (type: inline)', 'Inline Rule-Set (type: inline)')}
            desc={getFieldDesc('use_inline_ruleset')}
            checked={asBool(draft.use_inline_ruleset, false)}
            onChange={(next) => patch({ use_inline_ruleset: next })}
          />
          <FormRow label={tr('Режим GeoIP', 'GeoIP mode')} desc={getFieldDesc('geoip_mode')}>
            <Select
              value={asString(draft.geoip_mode, 'include')}
              onChange={(val) => patch({ geoip_mode: val })}
              options={getGeoipModeOptions()}
            />
          </FormRow>
          <FormRow label={tr('Коды GeoIP', 'GeoIP codes')} desc={getFieldDesc('geoip_codes')} dataField="geoip_codes">
            <SearchableMultiSelect
              values={parseStringList(draft.geoip_codes)}
              choices={GEOIP_COUNTRY_CHOICES}
              allowCustom
              showChips
              onChange={(next) => patch({ geoip_codes: next })}
            />
          </FormRow>
          {geoExtraLists.map(([key, label, ph]) => rowLst(key, label, ph))}
        </div>
      )}

      {!isComposite && tab === 'network' && (
        <div class="ty-schema-form">
          <FormRow label={tr('IP-адреса и подсети устройств-источников', 'Source device IPs and subnets')} desc={getFieldDesc('client_ips')} dataField="client_ips">
            <SearchableMultiSelect
              values={parseStringList(draft.client_ips)}
              choices={lanIpChoices}
              allowCustom
              showChips
              placeholder={tr('Выберите устройства (имя / IP)…', 'Select devices (name / IP)…')}
              onBeforeOpen={() => refreshLan(false)}
              onChange={(next) => patch({ client_ips: next })}
            />
          </FormRow>
          <FormRow label={tr('MAC-адреса устройств-источников', 'Source device MAC addresses')} desc={getFieldDesc('source_macs')} dataField="source_macs">
            <SearchableMultiSelect
              values={parseStringList(draft.source_macs)}
              choices={lanMacChoices}
              allowCustom
              showChips
              placeholder={tr('Выберите устройства (имя / MAC)…', 'Select devices (name / MAC)…')}
              onBeforeOpen={() => refreshLan(false)}
              onChange={(next) => patch({ source_macs: next })}
            />
          </FormRow>
          <FormRow label={tr('Полностью маршрутизируемые IP / хосты (напрямую в NFT)', 'Fully routed IPs / hosts (direct in NFT)')} desc={getFieldDesc('fully_routed_ips')} dataField="fully_routed_ips">
            <SearchableMultiSelect
              values={parseStringList(draft.fully_routed_ips)}
              choices={lanIpChoices}
              allowCustom
              showChips
              placeholder={tr('Выберите устройства (имя / IP)…', 'Select devices (name / IP)…')}
              onBeforeOpen={() => refreshLan(false)}
              onChange={(next) => patch({ fully_routed_ips: next })}
            />
          </FormRow>
          <FormRow label={tr('Исключённые устройства-источники (IP / MAC клиента)', 'Excluded source devices (client IP / MAC)')} desc={getFieldDesc('exclude_client_ips')} dataField="exclude_client_ips">
            <SearchableMultiSelect
              values={parseStringList(draft.exclude_client_ips)}
              choices={lanIpOrMacChoices}
              allowCustom
              showChips
              placeholder={tr('Выберите устройства (имя / IP / MAC)…', 'Select devices (name / IP / MAC)…')}
              onBeforeOpen={() => refreshLan(false)}
              onChange={(next) => patch({ exclude_client_ips: next })}
            />
          </FormRow>
          <FormRow label={tr('Транспортный протокол', 'Transport protocol')} desc={getFieldDesc('l4_proto')}>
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
          {netListFields.map(([key, label, ph]) =>
            rowLst(
              key,
              label,
              ph,
              key === 'dscp'
                ? DSCP_CHOICES
                : key.includes('port')
                  ? PORT_PRESET_MAP
                  : undefined,
            ),
          )}
          {([
            ['source_inbounds', tr('Входящие серверы', 'Inbound servers'), inboundChoices, true],
            ['clash_modes', tr('Режимы Clash API', 'Clash API modes'), clashChoices, true],
            ['protocol', tr('Типы трафика', 'Traffic types'), trafficChoices, false],
            ['excluded_protocol', tr('Исключённые типы трафика', 'Excluded traffic types'), trafficChoices, false],
          ] as const).map(([k, lbl, ch, custom]) => (
            <FormRow key={k} label={lbl} desc={getFieldDesc(k)} dataField={k}>
              <SearchableMultiSelect
                values={parseStringList(draft[k])}
                choices={ch}
                allowCustom={custom}
                showChips
                onChange={(next) => patch({ [k]: next })}
              />
            </FormRow>
          ))}
          {showKeenetic && rowLst('source_policies', tr('Политики Keenetic', 'Keenetic policies'), 'Policy0')}
          {textNetFields.map(([key, label, ph]) => (
            <FormRow key={key} label={label} desc={getFieldDesc(key)}>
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
          <FormRow label={tr('Переопределить целевой порт', 'Override destination port')} desc={getFieldDesc('override_port')}>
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
