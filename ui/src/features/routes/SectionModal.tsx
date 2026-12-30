import { useEffect, useMemo, useState } from 'preact/hooks';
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
import { DNS_SERVER_CHOICES_BY_PROTOCOL, nextDnsServersForProtocol } from '../settings/schemas/dns';
import { validateDnsServer } from '../settings/schemas/types';
import { ClientHelloPreview } from './ClientHelloPreview';
/* @tachyon-full-only:start */
import { openStrategyFuzzerModal } from '../analytics/diagnostic/StrategyFuzzerModal';
/* @tachyon-full-only:end */
import {
  COMMON_COUNTRY_CHOICES,
  FAKE_SNI_SUGGESTIONS,
  entityId,
  entityLabel,
  getDesyncFoolingOptions,
  getDesyncModes,
  getDesyncPresets,
  makeId,
  normalizeKeepSocket,
  parseLineList,
  parseStringList,
  sectionActionValue,
} from './types';

export interface SectionModalProps {
  initial?: JsonRecord | null;
  initialTab?: SectionTab | 'manual';
  allSections: JsonRecord[];
  conditions: JsonRecord[];
  sources: JsonRecord[];
  balancers: JsonRecord[];
  groups: JsonRecord[];
  onClose: () => void;
  onSaved: () => void;
}

type SectionTab = 'settings' | 'conditions' | 'servers' | 'awg_manual';

interface ModeOverrideEntry {
  mode: string;
  behavior: string;
  target_section_id: string;
  target_outbound: string;
  replace_conditions: boolean;
  domains: string[];
  condition_refs: string[];
}

interface ProfileChoice {
  id: string;
  name: string;
}

const NON_TUNNEL_RE = /^(block|bypass|direct|dns|desync|hosts)$/;
const NO_SERVER_TAB_RE = /^(block|bypass|direct|dns|hosts)$/;
const FILTER_CAPABLE_RE = /^(connection|proxy|outbound|vpn|fptn|group)$/;
const DETOUR_CAPABLE_RE = /^(connection|proxy|outbound|vpn|fptn|awg|csqtt)$/;
const DESYNC_FAKE_RE = /^(auto|custom|fake_split|fake_disorder|fake)$/;
const DESYNC_FOOLING_RE = /^(auto|custom|fake_split|fake_disorder|multi_disorder|fake)$/;
const DESYNC_TUNE_RE = /^(auto|custom|fake_split|fake_disorder|multi_disorder)$/;
const DESYNC_SPLIT_RE = /^(auto|custom|fake_split|fake_disorder|multi_disorder|multi_split|tlsrec|disorder|split|oob)$/;
const DESYNC_UDP_RE = /^(auto|custom|discord)$/;

function normalizeSelectionMode(raw: unknown): string {
  const s = asString(raw, 'auto').trim().toLowerCase();
  if (s === 'manual' || s === 'selector') return 'default';
  if (s === 'failover' || s === 'priority') return 'priority_failover';
  return s === 'default' || s === 'priority_failover' || s === 'auto' ? s : 'auto';
}

function normalizeSectionFilterMode(raw: unknown): string {
  const s = asString(raw, 'disabled').trim().toLowerCase();
  if (!s || s === 'all') return 'disabled';
  return s === 'include' || s === 'exclude' || s === 'mixed' ? s : 'disabled';
}

function parseModeOverrides(raw: unknown): ModeOverrideEntry[] {
  if (!Array.isArray(raw)) return [];
  const out: ModeOverrideEntry[] = [];
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue;
    const r = item as JsonRecord;
    const mode = asString(r.mode || r.profile_id).trim().toLowerCase();
    if (!mode) continue;
    const behavior = asString(r.behavior || r.action || 'inherit').trim().toLowerCase() || 'inherit';
    out.push({
      mode,
      behavior,
      target_section_id: asString(r.target_section_id || r.target_section).trim(),
      target_outbound: asString(r.target_outbound).trim(),
      replace_conditions: asBool(r.replace_conditions, false),
      domains: parseStringList(r.domains),
      condition_refs: parseStringList(r.condition_refs),
    });
  }
  return out;
}

function defaultRoutingProfileChoices(): ProfileChoice[] {
  return [
    { id: 'backup', name: tr('Резерв', 'Backup') },
    { id: 'whitelist', name: tr('Белые списки', 'Whitelist') },
  ];
}

const DROPPED_KEYS = 'routed_dns_server excluded_domains dns_server mode_overrides_json rule_set geoip_country ip_cidr access_token sni bypass_method preferred_server use_inline_ruleset client_ips name action_mode source_refs dns_query_mode selected_node_tag tailscale_exit_node group_members check_interval tolerance testing_url idle_timeout interrupt_exist_connections override_priority_levels selector_amnezia_configs outbound_jsons priority_group subscription_url openvpn_config server server_port amnezia_conf_text warp_device_id'.split(' ');

const INLINE_PROTOS = 'awg warp openvpn anytls snell mieru naive masque shadowtls trusttunnel tewfai csqtt wdtt openconnect'.split(' ');

export function SectionModal({
  initial,
  initialTab,
  allSections,
  conditions,
  sources,
  balancers,
  groups,
  onClose,
  onSaved,
}: SectionModalProps) {
  const isNew = !initial || !entityId(initial);
  const [tab, setTab] = useState<SectionTab>(() => {
    const startTab = initialTab === 'manual' ? 'awg_manual' : (initialTab ?? 'settings');
    return NO_SERVER_TAB_RE.test(sectionActionValue(initial ?? {})) && (startTab === 'servers' || startTab === 'awg_manual')
      ? 'settings'
      : startTab;
  });
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [modeOverrides, setModeOverrides] = useState<ModeOverrideEntry[]>(() =>
    parseModeOverrides(initial?.mode_overrides),
  );
  const [profileChoices, setProfileChoices] = useState<ProfileChoice[]>(defaultRoutingProfileChoices);

  useEffect(() => {
    let active = true;
    const listPromise = endpoints.routingProfiles?.list?.();
    if (!listPromise || typeof listPromise.then !== 'function') return;
    listPromise
      .then((resp) => {
        if (!active) return;
        const raw = Array.isArray(resp?.profiles) ? (resp.profiles as JsonRecord[]) : [];
        const loaded: ProfileChoice[] = [];
        const seen = new Set<string>();
        for (const p of raw) {
          const id = asString(p.id).trim().toLowerCase();
          if (!id || seen.has(id)) continue;
          seen.add(id);
          loaded.push({ id, name: asString(p.label || p.name || id) });
        }
        if (loaded.length > 0) setProfileChoices(loaded);
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, []);

  const [draft, setDraft] = useState<JsonRecord>(() => {
    const base: JsonRecord = initial ? { ...initial } : {};
    const action = sectionActionValue(base);
    const out: JsonRecord = { ...base };
    for (const k of 'description icon_domain prefix_text condition_expression section_health_url fail_policy outbound_detour_section ipv6_support bind_interface desync_fooling desync_fake_sni nfqws2_opt fptn_access_token fptn_sni dns_hosts dns_detour_section fptn_preferred_server desync_udp_fake_payload desync_udp_out_range desync_opts fail_policy_expected_status packet_encoding override_address udp_timeout mixed_proxy_username mixed_proxy_password'.split(' ')) out[k] = asString(base[k], '');
    for (const k of 'mixed_proxy_port desync_fake_ttl desync_repeats desync_split_delay_ms desync_seqovl desync_wsize desync_udp_repeats desync_udp_fake_ttl desync_udplen fail_policy_timeout fail_policy_threshold fail_policy_recover_threshold fail_policy_cooldown fail_policy_check_interval fail_policy_recover_interval override_port'.split(' ')) out[k] = asNumber(base[k], 0);
    for (const k of 'hidden selector_auto_failover outbound_detour_enabled mixed_proxy_enabled routed_dns_enabled routed_dns_use_global dns_use_wan disable_fakeip desync_tlsrec_first desync_syndata desync_ipfrag hosts_list_auto_update dns_detour_enabled sort_by_latency resolve_real_ip_for_routing match_all mixed_proxy_auth_enabled'.split(' ')) out[k] = asBool(base[k], false);
    for (const k of 'condition_refs outbound_source_refs balancer_refs outbound_group_refs outbound_group_levels routed_dns_servers dns_servers domains ports hosts_list_urls fail_policy_urls community_lists domain_ip_lists global_rules user_domains source_ip_cidr excluded_ips exclude_subnets dscp default_interface_address interface_address protocol excluded_protocol source_inbounds server_domain_rules anycast_ip_overrides source_hostnames source_policies clash_modes section_include_prefixes section_exclude_prefixes section_include_countries section_exclude_countries section_include_regex section_exclude_regex interfaces'.split(' ')) out[k] = parseStringList(base[k]);
    return {
      ...out,
      id: entityId(base) || makeId('sec'),
      enabled: base.enabled === undefined ? true : asBool(base.enabled, true),
      label: asString(base.label || base.name, ''),
      connection_type: action,
      action,
      condition_operator: asString(base.condition_operator, 'or'),
      section_selection_mode: normalizeSelectionMode(base.section_selection_mode),
      desync_preset: asString(base.desync_preset, 'auto'),
      desync_mode: asString(base.desync_mode, 'fake_split'),
      desync_auto_tune: base.desync_auto_tune === undefined ? true : asBool(base.desync_auto_tune, true),
      desync_split_pos: asString(base.desync_split_pos, 'midsld'),
      desync_udp_fake: base.desync_udp_fake === undefined ? true : asBool(base.desync_udp_fake, true),
      desync_udp_keep_socket: normalizeKeepSocket(base.desync_udp_keep_socket),
      hosts_list_update_interval: asString(base.hosts_list_update_interval, '24h'),
      dns_servers: parseStringList(base.dns_servers ?? base.dns_server),
      dns_type: asString(base.dns_type, 'udp'),
      dns_upstream_mode: asString(base.dns_upstream_mode, 'parallel'),
      fptn_bypass_method: asString(base.fptn_bypass_method, 'obfuscation'),
      fail_policy: asString(base.fail_policy, 'keep') || 'keep',
      fail_policy_check_direct: base.fail_policy_check_direct === undefined ? true : asBool(base.fail_policy_check_direct, true),
      geoip_mode: asString(base.geoip_mode, 'include'),
      geoip_codes: parseStringList(base.geoip_codes ?? base.geoip_country),
      community_subnets: base.community_subnets === undefined ? true : asBool(base.community_subnets, true),
      rule_set_urls: parseStringList(base.rule_set_urls ?? base.rule_set),
      user_subnets: parseStringList(base.user_subnets ?? base.ip_cidr),
      fully_routed_ips: parseStringList(base.fully_routed_ips ?? base.client_ips),
      exclude_domains: parseStringList(base.exclude_domains ?? base.excluded_domains),
      routed_dns_type: asString(base.routed_dns_type, 'udp'),
      section_filter_mode: normalizeSectionFilterMode(base.section_filter_mode),
    };
  });

  const patch = (partial: JsonRecord) => setDraft((prev) => ({ ...prev, ...partial }));
  const action = sectionActionValue(draft);
  const isDesync = action === 'desync';
  const desyncPreset = asString(draft.desync_preset, 'auto');

  const conditionChoices = useMemo(
    () => conditions.map((c) => ({ value: entityId(c), label: entityLabel(c), badge: asString(c.condition_type, 'atomic') })),
    [conditions],
  );
  const sourceChoices = useMemo(
    () => sources.map((s) => ({ value: entityId(s), label: entityLabel(s), badge: asString(s.source_type, 'subscription') })),
    [sources],
  );
  const balancerChoices = useMemo(
    () => balancers.map((b) => ({ value: entityId(b), label: entityLabel(b), badge: asString(b.balancer_type, 'urltest') })),
    [balancers],
  );
  const groupChoices = useMemo(
    () => groups.map((g) => ({ value: entityId(g), label: entityLabel(g) })),
    [groups],
  );
  const otherSections = useMemo(
    () => allSections.filter((s) => entityId(s) !== entityId(draft)),
    [allSections, draft],
  );
  const tunnelOtherSections = useMemo(
    () => otherSections.filter((s) => !NON_TUNNEL_RE.test(sectionActionValue(s))),
    [otherSections],
  );
  const dnsProtocol = asString(draft.dns_type, 'udp').toLowerCase();
  const dnsServerChoices = useMemo(() => {
    const map = DNS_SERVER_CHOICES_BY_PROTOCOL[dnsProtocol] ?? DNS_SERVER_CHOICES_BY_PROTOCOL.udp;
    return Object.entries(map).map(([value, label]) => ({ value, label }));
  }, [dnsProtocol]);
  const handleDnsTypeChange = (nextType: string) => {
    const nextPatch: JsonRecord = { dns_type: nextType };
    if (!asBool(draft.dns_use_wan, false)) {
      const nextServers = nextDnsServersForProtocol(parseStringList(draft.dns_servers), nextType);
      if (nextServers) nextPatch.dns_servers = nextServers;
    }
    patch(nextPatch);
  };
  const setProfileOverride = (modeId: string, behavior: string, targetSectionId?: string) => {
    const mode = modeId.trim().toLowerCase();
    setModeOverrides((prev) => {
      const existing = prev.find((o) => o.mode === mode);
      if (behavior === 'inherit') {
        return prev.filter((o) => o.mode !== mode);
      }
      const nextEntry: ModeOverrideEntry = existing
        ? {
            ...existing,
            behavior,
            target_section_id:
              behavior === 'section'
                ? (targetSectionId !== undefined ? targetSectionId : existing.target_section_id)
                : '',
          }
        : {
            mode,
            behavior,
            target_section_id: behavior === 'section' ? (targetSectionId ?? '') : '',
            target_outbound: '',
            replace_conditions: false,
            domains: [],
            condition_refs: [],
          };
      return existing ? prev.map((o) => (o.mode === mode ? nextEntry : o)) : [...prev, nextEntry];
    });
  };

  const logicPreview = useMemo(() => {
    const condMap = new Map(conditions.map((c) => [entityId(c), entityLabel(c)]));
    const refs = parseStringList(draft.condition_refs);
    const expr = asString(draft.condition_expression).trim();
    const op = asString(draft.condition_operator, 'or').toUpperCase();
    const parts: string[] = [];
    if (expr) {
      parts.push(expr);
    } else if (refs.length > 0) {
      const labels = refs.map((r) => condMap.get(r) || r);
      parts.push(op === 'NOT' ? `NOT (${labels.join(' OR ')})` : labels.join(` ${op} `));
    }
    const doms = parseStringList(draft.domains);
    if (doms.length) parts.push(`${tr('Домены', 'Domains')}: ${doms.slice(0, 4).join(', ')}${doms.length > 4 ? '…' : ''}`);
    const lists = parseStringList(draft.community_lists);
    if (lists.length) parts.push(`${tr('Списки', 'Lists')}: ${lists.join(', ')}`);
    const geo = parseStringList(draft.geoip_codes);
    if (geo.length) parts.push(`GeoIP: ${geo.join(', ').toUpperCase()}`);
    return parts.join(' • ');
  }, [conditions, draft.condition_refs, draft.condition_operator, draft.condition_expression, draft.domains, draft.community_lists, draft.geoip_codes]);

  const handleSave = async () => {
    const label = asString(draft.label).trim();
    if (!label) {
      setError(tr('Укажите название секции.', 'Section name is required.'));
      setTab('settings');
      return;
    }
    if (action === 'dns') {
      const dnsList = parseStringList(draft.dns_servers);
      if (!asBool(draft.dns_use_wan, false) && dnsList.length === 0) {
        setError(
          tr(
            'Добавьте хотя бы один DNS-сервер или включите WAN DNS провайдера',
            'Add at least one DNS server or enable WAN ISP DNS',
          ),
        );
        setTab('settings');
        return;
      }
      for (const srv of dnsList) {
        const verdict = validateDnsServer(srv);
        if (verdict !== true) {
          setError(verdict);
          setTab('settings');
          return;
        }
      }
      if (asBool(draft.dns_detour_enabled, false) && !asString(draft.dns_detour_section).trim()) {
        setError(
          tr(
            'Выберите секцию для маршрутизации DNS',
            'Select a section for DNS detour',
          ),
        );
        setTab('settings');
        return;
      }
    }
    setSaving(true);
    setError('');
    try {
      const parsedModeOverrides = modeOverrides
        .filter((ov) => ov.mode && ov.behavior && ov.behavior !== 'inherit')
        .map((ov) => ({
          mode: ov.mode,
          behavior: ov.behavior,
          target_section_id: ov.behavior === 'section' ? ov.target_section_id : '',
          target_outbound: ov.target_outbound || '',
          replace_conditions: Boolean(ov.replace_conditions),
          domains: ov.domains,
          condition_refs: ov.condition_refs,
        }));

      const payload: JsonRecord = {
        ...draft,
        label,
        connection_type: action,
        action,
        mixed_proxy_port: Number(draft.mixed_proxy_port) || 0,
        override_port: Math.max(0, Math.min(65535, Math.floor(Number(draft.override_port) || 0))),
        desync_fake_ttl: Number(draft.desync_fake_ttl) || 0,
        desync_repeats: Number(draft.desync_repeats) || 0,
        desync_split_delay_ms: Number(draft.desync_split_delay_ms) || 0,
        desync_seqovl: Number(draft.desync_seqovl) || 0,
        desync_wsize: Number(draft.desync_wsize) || 0,
        desync_udp_repeats: Number(draft.desync_udp_repeats) || 0,
        desync_udp_fake_ttl: Number(draft.desync_udp_fake_ttl) || 0,
        desync_udplen: Number(draft.desync_udplen) || 0,
        desync_udp_keep_socket: normalizeKeepSocket(draft.desync_udp_keep_socket),
        global_rules: parseStringList(draft.global_rules),
        default_interface_address: parseStringList(draft.default_interface_address),
        interface_address: parseStringList(draft.interface_address),
        section_include_regex: parseStringList(draft.section_include_regex),
        section_exclude_regex: parseStringList(draft.section_exclude_regex),
        routed_dns_servers: parseStringList(draft.routed_dns_servers),
        dns_servers: parseStringList(draft.dns_servers),
        exclude_domains: parseStringList(draft.exclude_domains),
        rule_set_urls: parseStringList(draft.rule_set_urls),
        geoip_codes: parseStringList(draft.geoip_codes),
        user_subnets: parseStringList(draft.user_subnets),
        mode_overrides: parsedModeOverrides,
      };
      for (const dropped of DROPPED_KEYS) delete payload[dropped];
      for (const k of Object.keys(payload)) {
        if (k.startsWith('awg_')) delete payload[k];
      }
      const resp = await endpoints.sections.save(payload);
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Не удалось сохранить секцию', 'Failed to save section')));
        return;
      }
      showToast(isNew ? tr('Секция создана', 'Section created') : tr('Секция сохранена', 'Section saved'), 'success');
      onSaved();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const tabs: Array<[SectionTab, string]> = NO_SERVER_TAB_RE.test(action)
    ? [
        ['settings', tr('Настройки', 'Settings')],
        ['conditions', tr('Условия', 'Conditions')],
      ]
    : [
        ['settings', tr('Настройки', 'Settings')],
        ['conditions', tr('Условия', 'Conditions')],
        ['servers', tr('Серверы', 'Servers')],
        ['awg_manual', tr('Ручная настройка', 'Manual setup')],
      ];
  const selMode = normalizeSelectionMode(draft.section_selection_mode);
  const filterMode = normalizeSectionFilterMode(draft.section_filter_mode);
  const isCustomDesync = desyncPreset === 'custom';
  const showIncFilter = filterMode === 'include' || filterMode === 'mixed';
  const showExcFilter = filterMode === 'exclude' || filterMode === 'mixed';

  const condCsvFields: Array<[string, string]> = [
    ['geoip_codes', tr('Коды GeoIP', 'GeoIP codes')],
    ['global_rules', tr('Глобальные правила', 'Global rules')],
    ['user_domains', tr('Автоопределённые домены', 'Auto-detected domains')],
    ['exclude_domains', tr('Исключённые домены', 'Excluded domains')],
    ['rule_set_urls', tr('Ссылки на наборы правил', 'Rule-set URLs')],
    ['domain_ip_lists', tr('Текстовые списки доменов и IP (.lst / .txt)', 'Text domain and IP lists (.lst / .txt)')],
    ['user_subnets', tr('Подсети назначения (CIDR)', 'Destination subnets (CIDR)')],
    ['source_ip_cidr', tr('Подсети источников (CIDR)', 'Source IP CIDR')],
    ['fully_routed_ips', tr('Полностью маршрутизируемые IP / хосты', 'Fully routed IPs / hosts')],
    ['excluded_ips', tr('Исключённые IP клиентов', 'Excluded client IPs')],
    ['exclude_subnets', tr('Исключённые подсети', 'Excluded subnets')],
    ['dscp', tr('DSCP-метки (QoS)', 'DSCP tags (QoS)')],
    ['protocol', tr('Типы трафика', 'Traffic types')],
    ['excluded_protocol', tr('Исключённые типы трафика', 'Excluded traffic types')],
    ['source_inbounds', tr('Входящие серверы', 'Inbound servers')],
    ['server_domain_rules', tr('Правила доменов для серверов', 'Domain-to-server rules')],
    ['anycast_ip_overrides', tr('Переопределения Anycast IP', 'Anycast IP overrides')],
    ['source_hostnames', tr('Имена устройств-источников', 'Source device hostnames')],
    ['source_policies', tr('Политики Keenetic', 'Keenetic policies')],
    ['clash_modes', tr('Режимы Clash API', 'Clash API modes')],
    ['default_interface_address', tr('Адреса интерфейса по умолчанию', 'Default interface addresses')],
    ['interface_address', tr('Адреса интерфейса', 'Interface addresses')],
  ];

  const failTuningNums: Array<[string, string]> = [
    ['fail_policy_timeout', tr('Таймаут (мс)', 'Timeout (ms)')],
    ['fail_policy_threshold', tr('Порог ошибок', 'Fail threshold')],
    ['fail_policy_recover_threshold', tr('Порог восстановления', 'Recover threshold')],
    ['fail_policy_cooldown', tr('Пауза (сек)', 'Cooldown (s)')],
    ['fail_policy_check_interval', tr('Интервал проверки (сек)', 'Check interval (s)')],
    ['fail_policy_recover_interval', tr('Интервал восстановления (сек)', 'Recover interval (s)')],
  ];

  const desyncNums: Array<[string, string, string, number, boolean]> = [
    ['desync_fake_ttl', tr('TTL подставного пакета', 'Fake packet TTL'), '4', 64, DESYNC_FAKE_RE.test(desyncPreset)],
    ['desync_repeats', tr('Повторы подставного пакета', 'Fake packet repeats'), '2', 20, DESYNC_FAKE_RE.test(desyncPreset)],
    ['desync_split_delay_ms', tr('Задержка между фрагментами (мс)', 'Split delay (ms)'), '2', 500, desyncPreset === 'auto' || isCustomDesync],
    ['desync_seqovl', tr('Перекрытие SEQ (байт)', 'SEQ overlap (bytes)'), '0', 1400, isCustomDesync],
    ['desync_wsize', tr('Размер окна TCP', 'TCP window size'), '', 65535, isCustomDesync],
  ];

  const sectionActionOpts = [
    { value: 'connection', label: tr('Подключение', 'Connection') },
    { value: 'proxy', label: tr('Прокси / Туннель', 'Proxy / Tunnel') },
    { value: 'group', label: tr('Группа секций', 'Section group') },
    { value: 'desync', label: tr('Desync (фрагментация пакетов)', 'Desync (packet fragmentation)') },
    { value: 'bypass', label: tr('Напрямую (обмен без прокси)', 'Direct (no proxy)') },
    { value: 'direct', label: tr('Напрямую', 'Direct') },
    { value: 'block', label: tr('Блокировать', 'Block') },
    { value: 'dns', label: tr('Только DNS', 'DNS only') },
    ...'hosts:Hosts|awg:AmneziaWG|warp:Cloudflare WARP|masque:MASQUE|naive:NaiveProxy|anytls:AnyTLS|snell:Snell|mieru:Mieru|shadowtls:ShadowTLS|trusttunnel:TrustTunnel|tewfai:TewFai|csqtt:CSQTT|wdtt:WDTT|openconnect:OpenConnect|openvpn:OpenVPN|fptn:FPTN|tailscale:Tailscale'
      .split('|')
      .map((e) => {
        const [value, label] = e.split(':');
        return { value, label };
      }),
  ];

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

      {tab === 'settings' && (
        <div class="ty-schema-form">
          <SwitchRow label={tr('Включить', 'Enable')} checked={asBool(draft.enabled, true)} onChange={(next) => patch({ enabled: next })} />
          <SwitchRow label={tr('Скрыть на дашборде', 'Hide on dashboard')} checked={asBool(draft.hidden, false)} onChange={(next) => patch({ hidden: next })} />
          <FormRow label={tr('Имя секции', 'Section name')}>
            <input
              type="text"
              class="ty-input"
              data-field="label"
              value={asString(draft.label)}
              placeholder={tr('Например: Видео и стриминг', 'e.g. Streaming')}
              onInput={(e) => patch({ label: (e.currentTarget as HTMLInputElement).value })}
            />
          </FormRow>
          <FormRow label={tr('Действие', 'Action')}>
            <Select
              value={action}
              onChange={(val) => {
                patch({ connection_type: val, action: val });
              }}
              options={sectionActionOpts}
            />
          </FormRow>
          <FormRow label={tr('Домен иконки сайта (favicon.ico)', 'Site icon domain (favicon.ico)')}>
            <input type="text" class="ty-input" value={asString(draft.icon_domain)} placeholder="youtube.com" onInput={(e) => patch({ icon_domain: (e.currentTarget as HTMLInputElement).value })} />
          </FormRow>
          <FormRow label={tr('Префикс бейджа', 'Badge prefix')}>
            <input type="text" class="ty-input" value={asString(draft.prefix_text)} placeholder="RU / EU" onInput={(e) => patch({ prefix_text: (e.currentTarget as HTMLInputElement).value })} />
          </FormRow>

          {action === 'dns' && (
            <>
              <FormRow
                label={tr('Протокол DNS', 'DNS protocol')}
                desc={tr('Протокол DNS, используемый резолвером', 'DNS protocol used by the resolver')}
              >
                <Select
                  value={asString(draft.dns_type, 'udp')}
                  onChange={handleDnsTypeChange}
                  options={[
                    { value: 'doh', label: tr('DNS через HTTPS (DoH)', 'DNS over HTTPS (DoH)') },
                    { value: 'dot', label: tr('DNS через TLS (DoT)', 'DNS over TLS (DoT)') },
                    { value: 'doq', label: tr('DNS через QUIC (DoQ)', 'DNS over QUIC (DoQ)') },
                    { value: 'udp', label: 'UDP' },
                  ]}
                />
              </FormRow>
              <FormRow
                label={tr('DNS-сервер', 'DNS server')}
                desc={tr(
                  'DNS для доменов секции с failover. Префиксы: udp://, tcp://, tls://, https://, quic://, h3://, tdns://.',
                  'Section DNS with failover (udp://, tcp://, tls://, https://, quic://, h3://, tdns://).',
                )}
              >
                <SearchableMultiSelect
                  values={parseStringList(draft.dns_servers)}
                  choices={dnsServerChoices}
                  allowCustom
                  showChips
                  placeholder={tr('Необязательно, если включён WAN DNS', 'Optional when WAN DNS is enabled')}
                  validateItem={validateDnsServer}
                  onChange={(next) => patch({ dns_servers: next })}
                />
              </FormRow>
              <FormRow
                label={tr('Режим опроса DNS', 'DNS query mode')}
                desc={tr('Параллельно — всем сразу; последовательно — по очереди.', 'Parallel queries all at once; sequential tries one by one.')}
              >
                <Select
                  value={asString(draft.dns_upstream_mode, 'parallel')}
                  onChange={(val) => patch({ dns_upstream_mode: val })}
                  options={[
                    {
                      value: 'parallel',
                      label: tr(
                        'Параллельно (запрос всем серверам сразу, быстрее)',
                        'Parallel (query all servers simultaneously, faster)',
                      ),
                    },
                    {
                      value: 'sequential',
                      label: tr(
                        'Последовательно (по очереди до первого ответа)',
                        'Sequential (try servers one by one until first reply)',
                      ),
                    },
                    {
                      value: 'fastest',
                      label: tr(
                        'Самый быстрый (выбор сервера с минимальной задержкой)',
                        'Fastest (prefer lowest latency server)',
                      ),
                    },
                  ]}
                />
              </FormRow>
              <SwitchRow
                label={tr('Использовать DNS провайдера с порта WAN', 'Use ISP DNS from WAN port')}
                desc={tr('Через DNS-серверы, полученные на WAN.', 'Use upstream DNS servers from WAN.')}
                checked={asBool(draft.dns_use_wan, false)}
                onChange={(next) => patch({ dns_use_wan: next })}
              />
            </>
          )}

          {action !== 'block' && action !== 'hosts' && (
            <SwitchRow
              label={tr('Без FakeIP (возвращать реальные IP-адреса)', 'Bypass FakeIP (resolve real IP addresses)')}
              desc={tr(
                'Реальные IP вместо FakeIP (домены через TLS SNI и DNS reverse_mapping; ECH/QUIC могут не попасть).',
                'Real IPs instead of FakeIP (domain rules rely on TLS SNI and DNS reverse_mapping; ECH/QUIC may miss).',
              )}
              checked={asBool(draft.disable_fakeip, false)}
              onChange={(next) => patch({ disable_fakeip: next })}
            />
          )}

          {action === 'dns' && (
            <>
              <SwitchRow
                label={tr('DNS через секцию', 'DNS through section')}
                desc={tr('Направить DNS-запросы через другую секцию.', 'Route DNS queries through another section.')}
                checked={asBool(draft.dns_detour_enabled, false)}
                onChange={(next) => patch({ dns_detour_enabled: next })}
              />
              {asBool(draft.dns_detour_enabled, false) && (
                <FormRow label={tr('DNS-запросы через секцию', 'DNS requests through section')}>
                  <Select
                    value={asString(draft.dns_detour_section)}
                    onChange={(val) => patch({ dns_detour_section: val })}
                    options={[
                      { value: '', label: '—' },
                      ...tunnelOtherSections.map((s) => ({ value: entityId(s), label: entityLabel(s) })),
                    ]}
                  />
                </FormRow>
              )}
            </>
          )}

          {action === 'hosts' && (
            <>
              <SwitchRow label={tr('Автообновление списков hosts', 'Auto-update hosts lists')} checked={asBool(draft.hosts_list_auto_update, false)} onChange={(next) => patch({ hosts_list_auto_update: next })} />
              <FormRow label={tr('Интервал обновления списков hosts', 'Hosts list update interval')}>
                <input type="text" class="ty-input mono" value={asString(draft.hosts_list_update_interval, '24h')} onInput={(e) => patch({ hosts_list_update_interval: (e.currentTarget as HTMLInputElement).value })} />
              </FormRow>
              <FormRow label={tr('Записи hosts', 'Hosts entries')}>
                <textarea class="ty-input mono" rows={3} value={asString(draft.dns_hosts)} placeholder="1.2.3.4 example.com" onInput={(e) => patch({ dns_hosts: (e.currentTarget as HTMLTextAreaElement).value })} />
              </FormRow>
              <FormRow label={tr('Ссылки на списки hosts', 'Hosts list URLs')}>
                <textarea class="ty-input mono" rows={2} value={parseStringList(draft.hosts_list_urls).join('\n')} onInput={(e) => patch({ hosts_list_urls: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })} />
              </FormRow>
            </>
          )}

          {action === 'fptn' && (
            <>
              <FormRow label={tr('Токен доступа FPTN', 'FPTN access token')}>
                <input type="text" class="ty-input" data-field="fptn_access_token" value={asString(draft.fptn_access_token)} placeholder="fptn://..." onInput={(e) => patch({ fptn_access_token: (e.currentTarget as HTMLInputElement).value })} />
              </FormRow>
              <FormRow label="FPTN SNI">
                <input type="text" class="ty-input" data-field="fptn_sni" value={asString(draft.fptn_sni)} onInput={(e) => patch({ fptn_sni: (e.currentTarget as HTMLInputElement).value })} />
              </FormRow>
              <FormRow label={tr('Метод транспорта FPTN', 'FPTN transport method')}>
                <Select
                  value={asString(draft.fptn_bypass_method, 'obfuscation')}
                  onChange={(val) => patch({ fptn_bypass_method: val })}
                  options={[{ value: 'obfuscation', label: tr('Обфускация', 'Obfuscation') }, { value: 'sni_reality', label: 'SNI Reality' }, { value: 'none', label: 'Direct TLS' }]}
                />
              </FormRow>
              <FormRow label={tr('Предпочитаемый сервер FPTN', 'Preferred FPTN server')}>
                <input type="text" class="ty-input mono" value={asString(draft.fptn_preferred_server)} onInput={(e) => patch({ fptn_preferred_server: (e.currentTarget as HTMLInputElement).value })} />
              </FormRow>
            </>
          )}

          {action === 'group' && (
            <div class="ty-device-card ty-stack" style={{ gap: '4px' }} data-section-group-info>
              <span style={{ fontSize: '12.5px', color: 'var(--text2)' }}>
                {tr(
                  'Состав, интервал и таймауты задаются в разделе «Балансировщики». Привяжите его на вкладке «Серверы».',
                  'Members, interval, and timeouts are configured in "Balancers". Link it on the "Servers" tab.',
                )}
              </span>
            </div>
          )}

          {INLINE_PROTOS.includes(action) && (
            <div class="ty-device-card ty-stack" style={{ gap: '4px' }} data-section-inline-proto={action}>
              <strong style={{ fontSize: '12.5px' }}>{action.toUpperCase()}</strong>
              <span style={{ fontSize: '12.5px', color: 'var(--text2)' }}>
                {tr(
                  `Параметры ${action.toUpperCase()} настраиваются в «Узлы и подписки». Привяжите источник во вкладке «Серверы».`,
                  `${action.toUpperCase()} parameters are configured in "Nodes & Subscriptions". Link the source on "Servers".`,
                )}
              </span>
            </div>
          )}

          {isDesync && (
            <>
              <FormRow label={tr('Пресет Desync', 'Desync preset')}>
                <Select value={desyncPreset} onChange={(val) => patch({ desync_preset: val })} options={getDesyncPresets()} />
              </FormRow>
              {isCustomDesync && (
                <FormRow label={tr('Режим Desync', 'Desync mode')}>
                  <Select value={asString(draft.desync_mode, 'fake_split')} onChange={(val) => patch({ desync_mode: val })} options={getDesyncModes()} />
                </FormRow>
              )}
              {DESYNC_FOOLING_RE.test(desyncPreset) && (
                <FormRow label={tr('Модификация подставного пакета (Fooling)', 'Fake packet fooling')}>
                  <Select value={asString(draft.desync_fooling)} onChange={(val) => patch({ desync_fooling: val })} options={getDesyncFoolingOptions()} />
                </FormRow>
              )}
              {DESYNC_TUNE_RE.test(desyncPreset) && (
                <SwitchRow label={tr('Адаптивное автообучение (Adaptive 3.0)', 'Adaptive 3.0 auto-learning')} checked={asBool(draft.desync_auto_tune, true)} onChange={(next) => patch({ desync_auto_tune: next })} />
              )}
              {DESYNC_SPLIT_RE.test(desyncPreset) && (
                <FormRow label={tr('Позиция разделения', 'Split position')}>
                  <input type="text" class="ty-input" data-field="desync_split_pos" value={asString(draft.desync_split_pos, 'midsld')} placeholder="midsld" onInput={(e) => patch({ desync_split_pos: (e.currentTarget as HTMLInputElement).value })} />
                </FormRow>
              )}
              {DESYNC_FAKE_RE.test(desyncPreset) && (
                <FormRow label={tr('SNI подставного пакета', 'Fake packet SNI')}>
                  <input type="text" class="ty-input" list="ty-fake-sni-list" value={asString(draft.desync_fake_sni)} placeholder="ya.ru" onInput={(e) => patch({ desync_fake_sni: (e.currentTarget as HTMLInputElement).value })} />
                  <datalist id="ty-fake-sni-list">
                    {FAKE_SNI_SUGGESTIONS.map((sni) => <option key={sni} value={sni} />)}
                  </datalist>
                </FormRow>
              )}
              {desyncNums.filter(([, , , , show]) => show).map(([k, label, ph, max]) => (
                <FormRow key={k} label={label}>
                  <input type="number" min={0} max={max} class="ty-input ty-tabnum" value={asNumber(draft[k], 0) || ''} placeholder={ph} onInput={(e) => patch({ [k]: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                </FormRow>
              ))}
              <FormRow label={tr('Дополнительные параметры Desync', 'Extra Desync flags')}>
                <input type="text" class="ty-input mono" data-field="desync_opts" value={asString(draft.desync_opts)} placeholder="quic_mode=reject" onInput={(e) => patch({ desync_opts: (e.currentTarget as HTMLInputElement).value })} />
              </FormRow>
              {(isCustomDesync || desyncPreset === 'fake_split' || desyncPreset === 'fake_disorder') && (
                <SwitchRow label={tr('Сначала фрагментация TLS-записи', 'Split TLS record first')} checked={asBool(draft.desync_tlsrec_first, false)} onChange={(next) => patch({ desync_tlsrec_first: next })} />
              )}
              {isCustomDesync && (
                <>
                  <SwitchRow label={tr('Данные в SYN-пакете', 'Data in SYN packet')} checked={asBool(draft.desync_syndata, false)} onChange={(next) => patch({ desync_syndata: next })} />
                  <SwitchRow label={tr('Фрагментация IP-пакетов', 'IP packet fragmentation')} checked={asBool(draft.desync_ipfrag, false)} onChange={(next) => patch({ desync_ipfrag: next })} />
                </>
              )}
              {DESYNC_UDP_RE.test(desyncPreset) && (
                <SwitchRow label={tr('Подставные UDP-пакеты (QUIC / голос)', 'Fake UDP packets (QUIC / voice)')} checked={asBool(draft.desync_udp_fake, true)} onChange={(next) => patch({ desync_udp_fake: next })} />
              )}
              {asBool(draft.desync_udp_fake, true) && (
                <>
                  {DESYNC_UDP_RE.test(desyncPreset) && (
                    <>
                      <FormRow label={tr('Повторы UDP-пакета', 'UDP packet repeats')}>
                        <input type="number" min={0} max={20} class="ty-input ty-tabnum" value={asNumber(draft.desync_udp_repeats, 0) || ''} onInput={(e) => patch({ desync_udp_repeats: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                      </FormRow>
                      <FormRow label={tr('TTL подставного UDP-пакета', 'Fake UDP packet TTL')}>
                        <input type="number" min={0} max={64} class="ty-input ty-tabnum" value={asNumber(draft.desync_udp_fake_ttl, 0) || ''} onInput={(e) => patch({ desync_udp_fake_ttl: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                      </FormRow>
                    </>
                  )}
                  {isCustomDesync && (
                    <FormRow label={tr('Дополнение длины UDP (байт)', 'UDP length padding (bytes)')}>
                      <input type="number" min={0} max={1472} class="ty-input ty-tabnum" value={asNumber(draft.desync_udplen, 0) || ''} onInput={(e) => patch({ desync_udplen: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                    </FormRow>
                  )}
                  <FormRow label={tr('Полезная нагрузка UDP (HEX)', 'UDP fake payload (HEX)')}>
                    <input type="text" class="ty-input mono" value={asString(draft.desync_udp_fake_payload)} onInput={(e) => patch({ desync_udp_fake_payload: (e.currentTarget as HTMLInputElement).value })} />
                  </FormRow>
                  <FormRow label={tr('Диапазон исходящих UDP-пакетов', 'Outbound UDP packet range')}>
                    <input type="text" class="ty-input mono" value={asString(draft.desync_udp_out_range)} placeholder="a1-4" onInput={(e) => patch({ desync_udp_out_range: (e.currentTarget as HTMLInputElement).value })} />
                  </FormRow>
                </>
              )}
              <FormRow label={tr('Удерживать UDP-сокет', 'Keep UDP socket')}>
                <Select
                  value={normalizeKeepSocket(draft.desync_udp_keep_socket)}
                  onChange={(val) => patch({ desync_udp_keep_socket: val })}
                  options={[
                    { value: '', label: tr('По умолчанию', 'Default') },
                    { value: '1', label: tr('Включено', 'Enabled') },
                    { value: '0', label: tr('Выключено', 'Disabled') },
                  ]}
                />
              </FormRow>
              <div class="ty-form-row">
                <ClientHelloPreview
                  mode={asString(draft.desync_mode, 'fake_split')}
                  splitPos={asString(draft.desync_split_pos, 'midsld')}
                  seqovl={asNumber(draft.desync_seqovl, 0)}
                  tlsrecFirst={asBool(draft.desync_tlsrec_first, false)}
                />
                {/* @tachyon-full-only:start */}
                <div style={{ marginTop: '6px' }}>
                  <button
                    type="button"
                    class="btn btn-sm"
                    data-section-open-fuzzer
                    onClick={() => openStrategyFuzzerModal()}
                  >
                    {tr('Открыть Strategy Fuzzer', 'Open Strategy Fuzzer')}
                  </button>
                </div>
                {/* @tachyon-full-only:end */}
              </div>
            </>
          )}

          <FormRow label={tr('Политика отказа секции', 'Section fail policy')}>
            <Select
              value={asString(draft.fail_policy, 'keep') || 'keep'}
              onChange={(val) => patch({ fail_policy: val })}
              options={[
                { value: 'keep', label: tr('Сохранить (по умолчанию)', 'Keep (default behavior)') },
                { value: 'block', label: tr('Fail-Closed (блокировать)', 'Fail-Closed (block)') },
                { value: 'direct', label: tr('Fail-Open (напрямую)', 'Fail-Open (direct)') },
              ]}
            />
          </FormRow>
          {(asString(draft.fail_policy) === 'block' || asString(draft.fail_policy) === 'direct') && (
            <div class="ty-stack" data-section-fail-policy-tuning style={{ paddingLeft: '12px', borderLeft: '2px solid var(--border)' }}>
              {failTuningNums.map(([k, label]) => (
                <FormRow key={k} label={label}>
                  <input type="number" min={0} class="ty-input ty-tabnum" data-field={k} value={asNumber(draft[k], 0) || ''} onInput={(e) => patch({ [k]: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                </FormRow>
              ))}
              <FormRow label={tr('Ожидаемые HTTP-коды ответа', 'Expected HTTP status')}>
                <input type="text" class="ty-input mono" data-field="fail_policy_expected_status" placeholder="200,204" value={asString(draft.fail_policy_expected_status)} onInput={(e) => patch({ fail_policy_expected_status: (e.currentTarget as HTMLInputElement).value })} />
              </FormRow>
              <FormRow label={tr('URL проверки политики отказа', 'Fail policy check URLs')}>
                <DynamicList values={parseStringList(draft.fail_policy_urls)} placeholder="https://www.gstatic.com/generate_204" onChange={(next) => patch({ fail_policy_urls: next })} />
              </FormRow>
              <SwitchRow label={tr('Проверять прямое соединение WAN', 'Check direct WAN connectivity')} checked={asBool(draft.fail_policy_check_direct, false)} onChange={(next) => patch({ fail_policy_check_direct: next })} />
            </div>
          )}
          <FormRow label={tr('IPv6 в секции', 'Section IPv6')}>
            <Select
              value={asString(draft.ipv6_support)}
              onChange={(val) => patch({ ipv6_support: val })}
              options={[
                { value: '', label: tr('Авто', 'Auto') },
                { value: 'true', label: tr('Включён', 'Enabled') },
                { value: 'false', label: tr('Отключён', 'Disabled') },
              ]}
            />
          </FormRow>
          <FormRow label={tr('UDP over TCP (инкапсуляция UDP)', 'UDP over TCP (UDP encapsulation)')}>
            <Select
              value={asString(draft.packet_encoding)}
              onChange={(val) => patch({ packet_encoding: val })}
              options={[{ value: '', label: tr('Авто', 'Auto') }, { value: 'packetaddr', label: 'packetaddr' }, { value: 'xudp', label: 'xudp' }]}
            />
          </FormRow>
          <SwitchRow label={tr('Сортировать по задержке', 'Sort by latency')} checked={asBool(draft.sort_by_latency, false)} onChange={(next) => patch({ sort_by_latency: next })} />
          <SwitchRow label={tr('Разрешать реальный IP для маршрутизации', 'Resolve real IP for routing')} checked={asBool(draft.resolve_real_ip_for_routing, false)} onChange={(next) => patch({ resolve_real_ip_for_routing: next })} />
        </div>
      )}

      {tab === 'conditions' && (
        <div class="ty-schema-form">
          <FormRow label={tr('Условия из пула', 'Pool conditions')}>
            <SearchableMultiSelect values={parseStringList(draft.condition_refs)} choices={conditionChoices} showChips placeholder={tr('Выберите условия…', 'Select conditions…')} onChange={(next) => patch({ condition_refs: next })} />
          </FormRow>
          <FormRow label={tr('Режим объединения условий в секции', 'Condition combination mode')}>
            <Select
              value={asString(draft.condition_operator, 'or')}
              onChange={(val) => patch({ condition_operator: val })}
              options={[
                { value: 'or', label: tr('ИЛИ (OR)', 'OR') },
                { value: 'and', label: tr('И (AND)', 'AND') },
                { value: 'not', label: tr('НЕ (NOT)', 'NOT') },
              ]}
            />
          </FormRow>
          <FormRow label={tr('Логическая формула условий (опционально)', 'Logical condition expression (optional)')}>
            <input type="text" class="ty-input mono" value={asString(draft.condition_expression)} placeholder="cond_a AND NOT cond_b" onInput={(e) => patch({ condition_expression: (e.currentTarget as HTMLInputElement).value })} />
          </FormRow>
          <FormRow label={tr('Скомпилированная логика условия', 'Compiled condition logic')}>
            <div
              class="ty-muted mono"
              data-section-logic-preview
              style={{ fontSize: '11.5px', padding: '6px 8px', borderRadius: 'var(--r-btn)', border: '1px solid var(--border)', background: 'var(--bg)' }}
            >
              {logicPreview || tr('Нет привязанных условий', 'No linked conditions')}
            </div>
          </FormRow>
          <SwitchRow label={tr('Маршрутизированный DNS', 'Routed DNS')} checked={asBool(draft.routed_dns_enabled, false)} onChange={(next) => patch({ routed_dns_enabled: next })} />
          {asBool(draft.routed_dns_enabled, false) && (
            <>
              <SwitchRow label={tr('Использовать глобальные DNS-серверы', 'Use global DNS servers')} checked={asBool(draft.routed_dns_use_global, false)} onChange={(next) => patch({ routed_dns_use_global: next })} />
              <FormRow label={tr('Протокол маршрутизированного DNS', 'Routed DNS protocol')}>
                <Select value={asString(draft.routed_dns_type, 'udp')} onChange={(val) => patch({ routed_dns_type: val })} options={[{ value: 'udp', label: 'UDP' }, { value: 'dot', label: 'DoT' }, { value: 'doh', label: 'DoH' }, { value: 'doq', label: 'DoQ' }]} />
              </FormRow>
            </>
          )}
          <FormRow label={tr('Серверы маршрутизированного DNS', 'Routed DNS servers')}>
            <DynamicList values={parseStringList(draft.routed_dns_servers)} placeholder="1.1.1.1 / https://dns.google/dns-query" onChange={(next) => patch({ routed_dns_servers: next })} />
          </FormRow>
          <FormRow label={tr('Домены', 'Domains')}>
            <textarea
              class="ty-textarea mono"
              rows={5}
              data-field="domains"
              value={parseStringList(draft.domains).join('\n')}
              placeholder={'example.com\nsub.example.org'}
              onInput={(e) => patch({ domains: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })}
            />
          </FormRow>
          <FormRow label={tr('Порты', 'Ports')}>
            <DynamicList values={parseStringList(draft.ports)} placeholder="27015-27050" onChange={(next) => patch({ ports: next })} />
          </FormRow>
          <FormRow label={tr('Списки сервисов сообщества', 'Community service lists')}>
            <CommunityListPicker values={parseStringList(draft.community_lists)} onChange={(next) => patch({ community_lists: next })} />
          </FormRow>
          <SwitchRow label={tr('Маршрутизировать подсети из списков сообщества', 'Route subnets from community lists')} checked={asBool(draft.community_subnets, true)} onChange={(next) => patch({ community_subnets: next })} />
          <SwitchRow label={tr('Маршрутизировать весь трафик (глобальное правило)', 'Route all traffic (global rule)')} checked={asBool(draft.match_all, false)} onChange={(next) => patch({ match_all: next })} />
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
          {condCsvFields.map(([k, label]) => (
            <FormRow key={k} label={label}>
              <input type="text" class="ty-input mono" data-field={k} value={parseStringList(draft[k]).join(', ')} onInput={(e) => patch({ [k]: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
            </FormRow>
          ))}
          <FormRow label={tr('Подмена адреса назначения', 'Override destination address')}>
            <input type="text" class="ty-input mono" value={asString(draft.override_address)} onInput={(e) => patch({ override_address: (e.currentTarget as HTMLInputElement).value })} />
          </FormRow>
          <FormRow label={tr('Подмена порта назначения', 'Override destination port')}>
            <input type="number" min={0} max={65535} class="ty-input mono ty-tabnum" data-field="override_port" value={asNumber(draft.override_port, 0) || ''} onInput={(e) => patch({ override_port: Math.max(0, Math.min(65535, Math.floor(Number((e.currentTarget as HTMLInputElement).value) || 0))) })} />
          </FormRow>
          <FormRow label={tr('Таймаут UDP-сессии', 'UDP session timeout')}>
            <input type="text" class="ty-input mono" value={asString(draft.udp_timeout)} onInput={(e) => patch({ udp_timeout: (e.currentTarget as HTMLInputElement).value })} />
          </FormRow>
          <div class="ty-stack" style={{ gap: '6px' }} data-field="mode_overrides">
            <div style={{ fontSize: '12.5px', fontWeight: 500 }}>
              {tr('Поведение в сценариях (Резерв / Белые списки)', 'Scenario overrides (Fallback / Allowlists)')}
            </div>
            {profileChoices.map((profile) => {
              const cur = modeOverrides.find((o) => o.mode === profile.id);
              const behavior = cur?.behavior ?? 'inherit';
              return (
                <FormRow key={profile.id} label={profile.name}>
                  <div class="ty-stack" style={{ gap: '6px' }} data-mode-override-row={profile.id}>
                    <Select
                      value={behavior}
                      onChange={(val) => setProfileOverride(profile.id, val)}
                      options={[
                        { value: 'inherit', label: tr('Как обычно (без изменений)', 'Default (no override)') },
                        { value: 'disable', label: tr('Отключить секцию в сценарии', 'Disable section in scenario') },
                        { value: 'direct', label: tr('Напрямую (без прокси)', 'Direct (no proxy)') },
                        { value: 'block', label: tr('Блокировать', 'Block') },
                        { value: 'section', label: tr('Перенаправить в другую секцию', 'Redirect to another section') },
                      ]}
                    />
                    {behavior === 'section' && (
                      <Select
                        value={cur?.target_section_id ?? ''}
                        onChange={(val) => setProfileOverride(profile.id, 'section', val)}
                        options={[
                          { value: '', label: tr('— Выберите секцию —', '— Select section —') },
                          ...otherSections.map((s) => ({ value: entityId(s), label: entityLabel(s) })),
                        ]}
                      />
                    )}
                  </div>
                </FormRow>
              );
            })}
          </div>
        </div>
      )}

      {tab === 'servers' && (
        <div class="ty-schema-form">
          <FormRow label={tr('Подключения из пула (по порядку приоритета)', 'Pool connections (in priority order)')}>
            <SearchableMultiSelect values={parseStringList(draft.outbound_source_refs)} choices={sourceChoices} showChips placeholder={tr('Выберите источники…', 'Select sources…')} onChange={(next) => patch({ outbound_source_refs: next })} />
          </FormRow>
          <FormRow label={tr('Балансировщики (URLTest / Priority)', 'Balancers (URLTest / Priority)')}>
            <SearchableMultiSelect values={parseStringList(draft.balancer_refs)} choices={balancerChoices} showChips placeholder={tr('Выберите балансировщики…', 'Select balancers…')} onChange={(next) => patch({ balancer_refs: next })} />
          </FormRow>
          <FormRow label={tr('Группы серверов из пула (опционально)', 'Pool server groups (optional)')}>
            <SearchableMultiSelect values={parseStringList(draft.outbound_group_refs)} choices={groupChoices} showChips placeholder={tr('Выберите группы…', 'Select groups…')} onChange={(next) => patch({ outbound_group_refs: next })} />
          </FormRow>
          {parseStringList(draft.outbound_group_levels).length > 0 && (
            <FormRow label={tr('Ступени приоритета (группы / источники / серверы)', 'Priority tiers (groups / sources / servers)')}>
              <DynamicList values={parseStringList(draft.outbound_group_levels)} placeholder="lvl1:src_sub_1" onChange={(next) => patch({ outbound_group_levels: next })} />
            </FormRow>
          )}
          <FormRow label={tr('Режим работы нескольких подключений в секции', 'Multi-connection selection mode')}>
            <Select
              value={selMode}
              onChange={(val) => patch({ section_selection_mode: val })}
              options={[
                { value: 'auto', label: tr('Авто (каскад при нескольких)', 'Auto (failover when mixed)') },
                { value: 'priority_failover', label: tr('Каскадный приоритет (Failover)', 'Priority Failover') },
                { value: 'default', label: tr('Ручной выбор на дашборде', 'Manual Selector') },
              ]}
            />
          </FormRow>
          {(selMode === 'priority_failover' || Boolean(asString(draft.section_health_url).trim())) && (
            <FormRow label={tr('URL проверки доступности для переключения (Failover)', 'Health check URL for failover')}>
              <input type="text" class="ty-input" value={asString(draft.section_health_url)} placeholder="https://www.gstatic.com/generate_204" onInput={(e) => patch({ section_health_url: (e.currentTarget as HTMLInputElement).value })} />
            </FormRow>
          )}
          <SwitchRow label={tr('Автопереключение при сбое (в ручном выборе)', 'Auto failover on error (selector mode)')} checked={asBool(draft.selector_auto_failover, false)} onChange={(next) => patch({ selector_auto_failover: next })} />
          {DETOUR_CAPABLE_RE.test(action) && (
            <>
              <SwitchRow label={tr('Каскадное подключение', 'Cascade connection')} checked={asBool(draft.outbound_detour_enabled, false)} onChange={(next) => patch({ outbound_detour_enabled: next })} />
              {asBool(draft.outbound_detour_enabled, false) && (
                <FormRow label={tr('Подключаться через', 'Connect via')}>
                  <Select
                    value={asString(draft.outbound_detour_section)}
                    onChange={(val) => patch({ outbound_detour_section: val })}
                    options={[{ value: '', label: '—' }, ...otherSections.map((s) => ({ value: entityId(s), label: entityLabel(s) }))]}
                  />
                </FormRow>
              )}
            </>
          )}
          {FILTER_CAPABLE_RE.test(action) && (
            <>
              <FormRow label={tr('Режим фильтрации узлов', 'Node filter mode')}>
                <Select
                  value={filterMode}
                  onChange={(val) => patch({ section_filter_mode: val })}
                  options={[
                    { value: 'disabled', label: tr('Отключено (все узлы)', 'Disabled (All nodes)') },
                    { value: 'exclude', label: tr('Исключить', 'Exclude') },
                    { value: 'include', label: tr('Включить', 'Include') },
                    { value: 'mixed', label: tr('Смешанный', 'Mixed') },
                  ]}
                />
              </FormRow>
              {showIncFilter && (
                <>
                  <FormRow label={tr('Страны включения', 'Include countries')}>
                    <SearchableMultiSelect values={parseStringList(draft.section_include_countries)} choices={COMMON_COUNTRY_CHOICES} showChips allowCustom onChange={(next) => patch({ section_include_countries: next })} />
                  </FormRow>
                  <FormRow label={tr('Префиксы включения', 'Include prefixes')}>
                    <input type="text" class="ty-input mono" data-field="section_include_prefixes" value={parseStringList(draft.section_include_prefixes).join(', ')} onInput={(e) => patch({ section_include_prefixes: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
                  </FormRow>
                  <FormRow label={tr('Включить по Regex', 'Include by Regex')}>
                    <input type="text" class="ty-input mono" data-field="section_include_regex" value={parseStringList(draft.section_include_regex).join(', ')} onInput={(e) => patch({ section_include_regex: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
                  </FormRow>
                </>
              )}
              {showExcFilter && (
                <>
                  <FormRow label={tr('Страны исключения', 'Exclude countries')}>
                    <SearchableMultiSelect values={parseStringList(draft.section_exclude_countries)} choices={COMMON_COUNTRY_CHOICES} showChips allowCustom onChange={(next) => patch({ section_exclude_countries: next })} />
                  </FormRow>
                  <FormRow label={tr('Префиксы исключения', 'Exclude prefixes')}>
                    <input type="text" class="ty-input mono" data-field="section_exclude_prefixes" value={parseStringList(draft.section_exclude_prefixes).join(', ')} onInput={(e) => patch({ section_exclude_prefixes: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
                  </FormRow>
                  <FormRow label={tr('Исключить по Regex', 'Exclude by Regex')}>
                    <input type="text" class="ty-input mono" data-field="section_exclude_regex" value={parseStringList(draft.section_exclude_regex).join(', ')} onInput={(e) => patch({ section_exclude_regex: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
                  </FormRow>
                </>
              )}
              <FormRow label={tr('Интерфейсы', 'Interfaces')}>
                <input type="text" class="ty-input mono" data-field="interfaces" value={parseStringList(draft.interfaces).join(', ')} onInput={(e) => patch({ interfaces: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
              </FormRow>
            </>
          )}
        </div>
      )}

      {tab === 'awg_manual' && (
        <div class="ty-schema-form">
          <div class="ty-device-card ty-stack" style={{ gap: '4px', marginBottom: '8px' }} data-section-awg-info>
            <strong style={{ fontSize: '12.5px' }}>AmneziaWG 2.0 / 3.0 / 3.1</strong>
            <span style={{ fontSize: '12.5px', color: 'var(--text2)' }}>
              {tr(
                'Ключи и обфускация AmneziaWG задаются в разделе «Узлы и подписки».',
                'AmneziaWG keys and obfuscation are configured under "Nodes & Subscriptions".',
              )}
            </span>
          </div>
          <FormRow label={tr('Исходящий интерфейс', 'Bind interface')}>
            <input type="text" class="ty-input" value={asString(draft.bind_interface)} placeholder="eth0 / wg0" onInput={(e) => patch({ bind_interface: (e.currentTarget as HTMLInputElement).value })} />
          </FormRow>
          {!NON_TUNNEL_RE.test(action) && (
            <>
              <SwitchRow label={tr('Включить смешанный прокси', 'Enable mixed proxy')} checked={asBool(draft.mixed_proxy_enabled, false)} onChange={(next) => patch({ mixed_proxy_enabled: next })} />
              {asBool(draft.mixed_proxy_enabled, false) && (
                <>
                  <FormRow label={tr('Порт смешанного прокси', 'Mixed proxy port')}>
                    <input type="number" min={0} max={65535} class="ty-input ty-tabnum" value={asNumber(draft.mixed_proxy_port, 0) || ''} onInput={(e) => patch({ mixed_proxy_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                  </FormRow>
                  <SwitchRow label={tr('Включить аутентификацию смешанного прокси', 'Enable mixed proxy authentication')} checked={asBool(draft.mixed_proxy_auth_enabled, false)} onChange={(next) => patch({ mixed_proxy_auth_enabled: next })} />
                  {asBool(draft.mixed_proxy_auth_enabled, false) && (
                    <>
                      <FormRow label={tr('Имя пользователя смешанного прокси', 'Mixed proxy username')}>
                        <input type="text" class="ty-input" value={asString(draft.mixed_proxy_username)} onInput={(e) => patch({ mixed_proxy_username: (e.currentTarget as HTMLInputElement).value })} />
                      </FormRow>
                      <FormRow label={tr('Пароль смешанного прокси', 'Mixed proxy password')}>
                        <input type="password" class="ty-input" value={asString(draft.mixed_proxy_password)} onInput={(e) => patch({ mixed_proxy_password: (e.currentTarget as HTMLInputElement).value })} />
                      </FormRow>
                    </>
                  )}
                </>
              )}
            </>
          )}
          <FormRow label={tr('Описание', 'Description')}>
            <input type="text" class="ty-input" value={asString(draft.description)} onInput={(e) => patch({ description: (e.currentTarget as HTMLInputElement).value })} />
          </FormRow>
          {isDesync && (
            <FormRow label={tr('Ручные аргументы Desync', 'Manual Desync flags')}>
              <input type="text" class="ty-input mono" value={asString(draft.nfqws2_opt)} onInput={(e) => patch({ nfqws2_opt: (e.currentTarget as HTMLInputElement).value })} />
            </FormRow>
          )}
        </div>
      )}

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
