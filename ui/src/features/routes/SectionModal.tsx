import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { Combobox } from '../../components/Combobox';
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
import { DNS_SERVER_CHOICES_BY_PROTOCOL, nextDnsServersForProtocol } from '../settings/schemas/dns';
import { validateDnsServer } from '../settings/schemas/types';
import {
  useLanDeviceChoices,
  useLanDevices,
} from '../clients/lanDeviceChoices';
import { DesyncFields } from './DesyncFields';
import { getFieldDesc } from './fieldDescs';
import { LinesTextarea } from './LinesTextarea';
import {
  openBalancerSectionSettingsModal,
  parseBalancerSettingsMap,
  summarizeSectionBalancerSettings,
} from './BalancerSectionSettingsModal';
import {
  COMMON_COUNTRY_CHOICES,
  DSCP_CHOICES,
  GEOIP_COUNTRY_CHOICES,
  HEALTH_URL_MAP,
  PORT_PRESET_MAP,
  getBuiltInLstPresets,
  getBuiltInTrsPresets,
  PROTOCOL_FILTER_CHOICES,
  READY_NETWORK_INTERFACE_PRESETS,
  entityId,
  entityLabel,
  getClashModeChoices,
  getGeoipModeOptions,
  getInboundServerChoices,
  getTrafficProtocolChoices,
  isKeeneticHidden,
  makeId,
  mapPairs,
  normalizeKeepSocket,
  normalizeSourceType,
  parseStringList,
  sectionActionValue,
  useNetworkInterfaces,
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

type SectionTab = 'settings' | 'conditions' | 'servers';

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
const FILTER_CAPABLE_RE = /^(connection|proxy|outbound|vpn|fptn|group)$/;

function isSectionDesync(rec: JsonRecord): boolean {
  return (
    asString(rec.action).toLowerCase() === 'desync' ||
    asString(rec.connection_type).toLowerCase() === 'desync'
  );
}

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
const ICON_DOMAINS = 'youtube.com discord.com telegram.org instagram.com x.com tiktok.com chatgpt.com claude.ai spotify.com twitch.tv netflix.com store.steampowered.com roblox.com github.com rutracker.org cloudflare.com google.com'.split(' ');

function swapListItems(arr: string[], idx: number, dir: -1 | 1): string[] {
  const nextIdx = idx + dir;
  if (nextIdx < 0 || nextIdx >= arr.length) return arr;
  const copy = [...arr];
  [copy[idx], copy[nextIdx]] = [copy[nextIdx], copy[idx]];
  return copy;
}

function normalizeGitHubRawUrl(raw: string): string {
  return raw
    .trim()
    .replace(/^https?:\/\/github\.com\/([^/]+)\/([^/]+)\/blob\/(.+)$/, 'https://raw.githubusercontent.com/$1/$2/$3')
    .replace(/^https?:\/\/github\.com\/([^/]+)\/([^/]+)\/raw\/(.+)$/, 'https://raw.githubusercontent.com/$1/$2/$3');
}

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
    const startTab: SectionTab = initialTab === 'manual' ? 'settings' : (initialTab ?? 'settings');
    const initRec = initial ?? {};
    const initKind = isSectionDesync(initRec) ? 'desync' : sectionActionValue(initRec);
    return NON_TUNNEL_RE.test(initKind) && startTab === 'servers' ? 'settings' : startTab;
  });
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [hostsUpdating, setHostsUpdating] = useState(false);
  const [newHostsUrl, setNewHostsUrl] = useState('');
  const [newGroupLevel, setNewGroupLevel] = useState('');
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
    const initDesync = isSectionDesync(base);
    const action = initDesync ? 'desync' : sectionActionValue(base);
    const initAction = asString(base.action).toLowerCase() || action;
    const initConnType = initDesync
      ? 'desync'
      : asString(base.connection_type).toLowerCase() || (initAction === 'connection' ? 'proxy' : action);
    const out: JsonRecord = { ...base };
    for (const k of 'description icon_domain prefix_text condition_expression section_health_url fail_policy outbound_detour_section ipv6_support bind_interface desync_fooling desync_fake_sni desync_fake_payload nfqws2_opt fptn_access_token fptn_sni dns_hosts dns_detour_section fptn_preferred_server desync_udp_fake_payload desync_udp_out_range desync_opts fail_policy_expected_status packet_encoding override_address udp_timeout mixed_proxy_username mixed_proxy_password dashboard_filter_mode dashboard_detect_server_country balancer_settings'.split(' ')) out[k] = asString(base[k], '');
    for (const k of 'mixed_proxy_port desync_fake_ttl desync_repeats desync_split_delay_ms desync_seqovl desync_wsize desync_udp_repeats desync_udp_fake_ttl desync_udplen fail_policy_timeout fail_policy_threshold fail_policy_recover_threshold fail_policy_cooldown fail_policy_check_interval fail_policy_recover_interval override_port'.split(' ')) out[k] = asNumber(base[k], 0);
    for (const k of 'hidden selector_auto_failover ignore_order_conflicts outbound_detour_enabled mixed_proxy_enabled routed_dns_enabled routed_dns_use_global dns_use_wan disable_fakeip desync_tlsrec_first desync_host_fake desync_syndata desync_ipfrag hosts_list_auto_update dns_detour_enabled sort_by_latency resolve_real_ip_for_routing match_all mixed_proxy_auth_enabled dashboard_hide_na_servers dashboard_include_proxy_parameters dashboard_exclude_proxy_parameters'.split(' ')) out[k] = asBool(base[k], false);
    for (const k of 'condition_refs outbound_source_refs balancer_refs outbound_group_refs outbound_group_levels routed_dns_servers dns_servers domains ports hosts_list_urls hosts_list_disabled fail_policy_urls community_lists domain_ip_lists global_rules user_domains source_ip_cidr excluded_ips exclude_subnets source_macs dscp default_interface_address interface_address protocol excluded_protocol source_inbounds server_domain_rules anycast_ip_overrides source_hostnames source_policies clash_modes section_include_prefixes section_exclude_prefixes section_include_countries section_exclude_countries section_include_regex section_exclude_regex interfaces desync_sni_pool dashboard_include_countries dashboard_exclude_countries dashboard_include_protocols dashboard_exclude_protocols dashboard_include_outbounds dashboard_exclude_outbounds dashboard_include_groups dashboard_exclude_groups dashboard_include_transports dashboard_exclude_transports dashboard_include_securities dashboard_exclude_securities dashboard_include_ports dashboard_exclude_ports dashboard_include_regex dashboard_exclude_regex'.split(' ')) out[k] = parseStringList(base[k]);
    const defaultGeoipMode =
      action === 'bypass' || action === 'direct' || action === 'block' ? 'include' : 'exclude';
    return {
      ...out,
      id: entityId(base) || makeId('sec'),
      enabled: base.enabled === undefined ? true : asBool(base.enabled, true),
      label: asString(base.label || base.name, ''),
      connection_type: initConnType,
      action: initAction,
      condition_operator: asString(base.condition_operator, 'or'),
      section_selection_mode: normalizeSelectionMode(base.section_selection_mode),
      desync_preset: asString(base.desync_preset, 'auto'),
      desync_mode: asString(base.desync_mode, 'fake_split'),
      desync_auto_tune: base.desync_auto_tune === undefined ? true : asBool(base.desync_auto_tune, true),
      desync_split_pos: asString(base.desync_split_pos, 'midsld'),
      desync_udp_fake: base.desync_udp_fake === undefined ? true : asBool(base.desync_udp_fake, true),
      desync_fake_payload: asString(base.desync_fake_payload || base.desync_fake_tls, ''),
      desync_wscale: base.desync_wscale ?? null,
      desync_udp_keep_socket: normalizeKeepSocket(base.desync_udp_keep_socket),
      hosts_list_update_interval: asString(base.hosts_list_update_interval, '24h'),
      dns_servers: parseStringList(base.dns_servers ?? base.dns_server),
      dns_type: asString(base.dns_type, 'udp'),
      dns_upstream_mode: asString(base.dns_upstream_mode, 'parallel'),
      fptn_bypass_method: asString(base.fptn_bypass_method, 'obfuscation'),
      fail_policy: asString(base.fail_policy, 'keep') || 'keep',
      fail_policy_check_direct: base.fail_policy_check_direct === undefined ? true : asBool(base.fail_policy_check_direct, true),
      geoip_mode: asString(base.geoip_mode, '') || defaultGeoipMode,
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
  const isDesync = isSectionDesync(draft);
  const action = isDesync
    ? 'desync'
    : (asString(draft.action) || asString(draft.connection_type) || 'proxy').toLowerCase();
  const showServersTab = !NON_TUNNEL_RE.test(action);

  useEffect(() => {
    if (!showServersTab && tab === 'servers') {
      setTab('settings');
    }
  }, [showServersTab, tab]);

  const conditionChoices = useMemo(
    () => conditions.map((c) => ({ value: entityId(c), label: entityLabel(c), badge: asString(c.condition_type, 'atomic') })),
    [conditions],
  );
  const desyncSources = useMemo(
    () =>
      sources
        .filter((s) => normalizeSourceType(s.source_type) === 'desync' && Boolean(entityId(s)))
        .map((s) => ({ value: entityId(s), label: entityLabel(s) })),
    [sources],
  );
  const poolSourceChoices = useMemo(
    () =>
      sources
        .filter((s) => normalizeSourceType(s.source_type) !== 'desync')
        .map((s) => ({ value: entityId(s), label: entityLabel(s), badge: asString(s.source_type, 'subscription') })),
    [sources],
  );
  const selectedDesyncSource = useMemo(() => {
    const refs = parseStringList(draft.outbound_source_refs);
    const desyncIds = new Set(desyncSources.map((s) => s.value));
    return refs.find((id) => desyncIds.has(id)) ?? '';
  }, [draft.outbound_source_refs, desyncSources]);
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
  const detourOtherSections = useMemo(
    () => otherSections.filter((s) => isSectionDesync(s) || !NON_TUNNEL_RE.test(sectionActionValue(s))),
    [otherSections],
  );
  const dnsProtocol = asString(draft.dns_type, 'udp').toLowerCase();
  const dnsServerChoices = useMemo(() => {
    const map = DNS_SERVER_CHOICES_BY_PROTOCOL[dnsProtocol] ?? DNS_SERVER_CHOICES_BY_PROTOCOL.udp;
    return Object.entries(map).map(([value, label]) => ({ value, label }));
  }, [dnsProtocol]);
  const routedDnsProtocol = asString(draft.routed_dns_type, 'udp').toLowerCase();
  const routedDnsPresetMap = useMemo(
    () => DNS_SERVER_CHOICES_BY_PROTOCOL[routedDnsProtocol] ?? DNS_SERVER_CHOICES_BY_PROTOCOL.udp,
    [routedDnsProtocol],
  );
  const initialHealthUrlRef = useRef(Boolean(asString(draft.section_health_url).trim()));
  const trsPresetMap = useMemo(() => {
    const presets = getBuiltInTrsPresets();
    if (action !== 'dns') return presets;
    const out: Record<string, string> = {};
    for (const [k, v] of Object.entries(presets)) {
      if (!k.endsWith('/geoip_ru.trs')) out[k] = v;
    }
    return out;
  }, [action]);
  const lstPresetMap = useMemo(() => {
    const presets = getBuiltInLstPresets();
    if (action !== 'dns') return presets;
    const out: Record<string, string> = {};
    for (const [k, v] of Object.entries(presets)) {
      if (!k.includes('/release/subnets/')) out[k] = v;
    }
    return out;
  }, [action]);
  const poolServerChoices = useMemo(() => {
    const out: Record<string, string> = {};
    const selectedSrcIds = new Set(parseStringList(draft.outbound_source_refs));
    const pool = selectedSrcIds.size > 0
      ? sources.filter((s) => selectedSrcIds.has(entityId(s)))
      : sources;
    for (const s of pool) {
      const nodes = Array.isArray(s.cached_nodes) ? s.cached_nodes : [];
      for (const n of nodes) {
        const tag = typeof n === 'string' ? n : asString((n as JsonRecord)?.tag || (n as JsonRecord)?.name, '');
        if (tag && !out[tag]) out[tag] = tag;
      }
    }
    return out;
  }, [draft.outbound_source_refs, sources]);
  const globalRuleChoices = useMemo(() => {
    const out: Record<string, string> = {};
    for (const c of conditions) {
      const id = entityId(c);
      if (id) out[id] = entityLabel(c);
    }
    return out;
  }, [conditions]);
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

  const { logicPreview, andConflictWarning } = useMemo(() => {
    const condMap = new Map(conditions.map((c) => [entityId(c), c]));
    const refs = parseStringList(draft.condition_refs);
    const expr = asString(draft.condition_expression).trim();
    const op = asString(draft.condition_operator, 'or').toLowerCase();
    const parts: string[] = [];
    if (expr) {
      parts.push(expr);
    } else if (refs.length > 0) {
      const labels = refs.map((r) => {
        const c = condMap.get(r);
        return c ? entityLabel(c) : r;
      });
      parts.push(op === 'not' ? `NOT (${labels.join(' OR ')})` : labels.join(` ${op.toUpperCase()} `));
    }
    const doms = parseStringList(draft.domains);
    if (doms.length) parts.push(`${tr('Домены', 'Domains')}: ${doms.slice(0, 4).join(', ')}${doms.length > 4 ? '…' : ''}`);
    const lists = parseStringList(draft.community_lists);
    if (lists.length) parts.push(`${tr('Списки', 'Lists')}: ${lists.join(', ')}`);
    const geo = parseStringList(draft.geoip_codes);
    if (geo.length) parts.push(`GeoIP: ${geo.join(', ').toUpperCase()}`);

    const hasSourceKeys = (rec: JsonRecord) =>
      parseStringList(rec.source_ip_cidr ?? rec.client_ips).length > 0 ||
      parseStringList(rec.fully_routed_ips).length > 0 ||
      parseStringList(rec.source_macs).length > 0 ||
      parseStringList(rec.source_policies).length > 0 ||
      parseStringList(rec.source_hostnames).length > 0 ||
      parseStringList(rec.source_inbounds).length > 0;
    const hasDestKeys = (rec: JsonRecord) =>
      parseStringList(rec.domains).length > 0 ||
      parseStringList(rec.user_domains).length > 0 ||
      parseStringList(rec.user_subnets ?? rec.ip_cidr).length > 0 ||
      parseStringList(rec.community_lists).length > 0 ||
      parseStringList(rec.rule_set_urls ?? rec.rule_set).length > 0 ||
      parseStringList(rec.domain_ip_lists).length > 0 ||
      parseStringList(rec.geoip_codes).length > 0;

    const linkedConds = refs.map((r) => condMap.get(r)).filter((c): c is JsonRecord => Boolean(c));
    const hasSource = linkedConds.some(hasSourceKeys) || hasSourceKeys(draft);
    const hasDest = linkedConds.some(hasDestKeys) || hasDestKeys(draft);
    const isAndMode =
      linkedConds.length >= 2
        ? expr
          ? /\bAND\b/i.test(expr)
          : op === 'and'
        : op === 'not'
          ? false
          : hasSourceKeys(draft) && hasDestKeys(draft);

    return {
      logicPreview: parts.join(' • '),
      andConflictWarning: hasSource && hasDest && isAndMode,
    };
  }, [
    conditions,
    draft,
  ]);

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

      const hasDesyncRef = isDesync && Boolean(selectedDesyncSource);
      const saveAction = isDesync ? (hasDesyncRef ? 'connection' : 'desync') : action;
      const saveConnType = isDesync
        ? 'desync'
        : action === 'connection'
          ? (asString(draft.connection_type).toLowerCase() && asString(draft.connection_type).toLowerCase() !== 'desync'
              ? asString(draft.connection_type).toLowerCase()
              : 'proxy')
          : action;

      const payload: JsonRecord = {
        ...draft,
        label,
        connection_type: saveConnType,
        action: saveAction,
        balancer_settings: asString(draft.balancer_settings, ''),
        override_port: Math.max(0, Math.min(65535, Math.floor(Number(draft.override_port) || 0))),
        desync_udp_keep_socket: normalizeKeepSocket(draft.desync_udp_keep_socket),
        desync_wscale: draft.desync_wscale === '' || draft.desync_wscale == null ? null : Math.min(14, Math.max(0, Math.floor(Number(draft.desync_wscale) || 0))),
        mode_overrides: parsedModeOverrides,
      };
      for (const k of 'mixed_proxy_port desync_fake_ttl desync_repeats desync_split_delay_ms desync_seqovl desync_wsize desync_udp_repeats desync_udp_fake_ttl desync_udplen'.split(' ')) payload[k] = Number(draft[k]) || 0;
      for (const k of 'desync_sni_pool global_rules default_interface_address interface_address section_include_regex section_exclude_regex routed_dns_servers dns_servers exclude_domains rule_set_urls geoip_codes user_subnets hosts_list_disabled source_macs dashboard_include_countries dashboard_exclude_countries dashboard_include_protocols dashboard_exclude_protocols dashboard_include_outbounds dashboard_exclude_outbounds dashboard_include_groups dashboard_exclude_groups dashboard_include_transports dashboard_exclude_transports dashboard_include_securities dashboard_exclude_securities dashboard_include_ports dashboard_exclude_ports dashboard_include_regex dashboard_exclude_regex'.split(' ')) payload[k] = parseStringList(draft[k]);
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

  const tabs: Array<[SectionTab, string]> = showServersTab
    ? [
        ['settings', tr('Настройки', 'Settings')],
        ['conditions', tr('Условия', 'Conditions')],
        ['servers', tr('Серверы', 'Servers')],
      ]
    : [
        ['settings', tr('Настройки', 'Settings')],
        ['conditions', tr('Условия', 'Conditions')],
      ];
  const selMode = normalizeSelectionMode(draft.section_selection_mode);
  const filterMode = normalizeSectionFilterMode(draft.section_filter_mode);
  const showIncFilter = filterMode === 'include' || filterMode === 'mixed';
  const showExcFilter = filterMode === 'exclude' || filterMode === 'mixed';

  const storeSnap = appStore.getState().store;
  const inboundChoices = useMemo(() => getInboundServerChoices(storeSnap), [storeSnap]);
  const { refresh: refreshLan } = useLanDevices();
  const lanIpChoices = useLanDeviceChoices('ip', [
    ...parseStringList(draft.source_ip_cidr),
    ...parseStringList(draft.fully_routed_ips),
  ]).choices;
  const lanMacChoices = useLanDeviceChoices('mac', parseStringList(draft.source_macs)).choices;
  const lanIpOrMacChoices = useLanDeviceChoices('ip_or_mac', parseStringList(draft.excluded_ips)).choices;
  const trafficChoices = useMemo(() => getTrafficProtocolChoices(), []);
  const clashChoices = useMemo(() => getClashModeChoices(profileChoices), [profileChoices]);
  const showKeenetic = !isKeeneticHidden() || parseStringList(draft.source_policies).length > 0;
  const showUserDomains = !NON_TUNNEL_RE.test(action) || parseStringList(draft.user_domains).length > 0;

  const condListGroups: {
    lists: Array<[string, string, string]>;
    devices: Array<[string, string, string, boolean?]>;
    net: Array<[string, string, string]>;
    extra: Array<[string, string, string]>;
  } = {
    lists: [
      ['rule_set_urls', tr('Ссылки на наборы правил', 'Rule-set URLs'), 'https://.../list.trs'],
      ['domain_ip_lists', tr('Текстовые списки доменов и IP (.lst / .txt)', 'Text domain and IP lists (.lst / .txt)'), 'https://.../list.txt'],
      ['global_rules', tr('Глобальные правила', 'Global rules'), tr('Значение условия', 'Condition value')],
    ],
    devices: [
      ['source_ip_cidr', tr('Подсети источников (CIDR)', 'Source IP CIDR'), tr('Выберите устройства (имя / IP)…', 'Select devices (name / IP)…'), true],
      ['source_macs', tr('MAC-адреса устройств-источников', 'Source device MAC addresses'), tr('Выберите устройства (имя / MAC)…', 'Select devices (name / MAC)…')],
      ['fully_routed_ips', tr('Полностью маршрутизируемые IP / хосты', 'Fully routed IPs / hosts'), tr('Выберите устройства (имя / IP)…', 'Select devices (name / IP)…'), true],
      ['excluded_ips', tr('Исключённые IP клиентов', 'Excluded client IPs'), tr('Выберите устройства (имя / IP / MAC)…', 'Select devices (name / IP / MAC)…'), true],
      ['exclude_subnets', tr('Исключённые подсети', 'Excluded subnets'), '141.0.184.86/32'],
    ],
    net: [
      ['ports', tr('Порты', 'Ports'), '443, 27015-27050'],
      ['dscp', tr('DSCP-метки (QoS)', 'DSCP tags (QoS)'), '46, 0x2e, 34'],
      ['default_interface_address', tr('Адреса интерфейса по умолчанию', 'Default interface addresses'), '192.168.1.0/24'],
      ['interface_address', tr('Адреса интерфейса', 'Interface addresses'), 'eth1=192.168.1.0/24'],
    ],
    extra: [
      ['server_domain_rules', tr('Правила доменов для серверов', 'Domain-to-server rules'), 'EE=2ip.ru, chatgpt.com'],
      ['anycast_ip_overrides', tr('Переопределения Anycast IP', 'Anycast IP overrides'), 'media.discordapp.net=162.159.135.232'],
      ['source_hostnames', tr('Имена устройств-источников', 'Source device hostnames'), 'workstation'],
    ],
  };

  const failTuningNums: Array<[string, string]> = [
    ['fail_policy_timeout', tr('Таймаут (мс)', 'Timeout (ms)')],
    ['fail_policy_threshold', tr('Порог ошибок', 'Fail threshold')],
    ['fail_policy_recover_threshold', tr('Порог восстановления', 'Recover threshold')],
    ['fail_policy_cooldown', tr('Пауза (сек)', 'Cooldown (s)')],
    ['fail_policy_check_interval', tr('Интервал проверки (сек)', 'Check interval (s)')],
    ['fail_policy_recover_interval', tr('Интервал восстановления (сек)', 'Recover interval (s)')],
  ];

  const linkedDesyncNames = useMemo(() => {
    const refs = parseStringList(draft.outbound_source_refs);
    if (!refs.length) return [];
    const byId = new Map(sources.map((s) => [entityId(s), entityLabel(s)]));
    return refs.map((id) => byId.get(id) ?? id);
  }, [draft.outbound_source_refs, sources]);

  const baseActionOpts = [
    { value: 'connection', label: tr('Подключение', 'Connection') },
    { value: 'proxy', label: tr('Прокси / Туннель', 'Proxy / Tunnel') },
    { value: 'group', label: tr('Группа секций', 'Section group') },
    { value: 'desync', label: tr('Desync (фрагментация пакетов)', 'Desync (packet fragmentation)') },
    { value: 'bypass', label: tr('Напрямую (обход без прокси)', 'Direct (no proxy)') },
    { value: 'block', label: tr('Блокировать', 'Block') },
    { value: 'dns', label: tr('Только DNS', 'DNS only') },
    { value: 'hosts', label: 'Hosts' },
    { value: 'fptn', label: 'FPTN' },
  ];
  const selectAction = action === 'direct' ? 'bypass' : action;
  const sectionActionOpts = baseActionOpts.some((o) => o.value === selectAction)
    ? baseActionOpts
    : [...baseActionOpts, { value: selectAction, label: selectAction.toUpperCase() }];

  const handleActionChange = (val: string) => {
    const desyncIds = new Set(desyncSources.map((s) => s.value));
    const curRefs = parseStringList(draft.outbound_source_refs);
    if (val === 'desync') {
      const keptDesync = curRefs.filter((id) => desyncIds.has(id));
      patch({
        action: keptDesync.length > 0 ? 'connection' : 'desync',
        connection_type: 'desync',
        outbound_source_refs: keptDesync,
        balancer_refs: [],
        outbound_group_ref: '',
        outbound_group_refs: [],
      });
      return;
    }
    const nextRefs = curRefs.filter((id) => !desyncIds.has(id));
    const nextConnType =
      val === 'connection' || val === 'proxy'
        ? (asString(draft.connection_type).toLowerCase() === 'desync' || !asString(draft.connection_type)
            ? 'proxy'
            : val === 'proxy'
              ? 'proxy'
              : asString(draft.connection_type).toLowerCase())
        : val;
    patch({
      action: val,
      connection_type: nextConnType,
      outbound_source_refs: nextRefs,
    });
  };

  const netIfaces = useNetworkInterfaces();
  const bindIfaceOpts = useMemo(() => {
    const cur = asString(draft.bind_interface).trim();
    if (!cur || netIfaces.options.some((o) => o.value === cur)) return netIfaces.options;
    return [...netIfaces.options, { value: cur, label: cur }];
  }, [draft.bind_interface, netIfaces.options]);
  const groupLevelChoices = useMemo(() => {
    const map: Record<string, string> = {};
    for (const g of groups) map[`group:${entityId(g)}`] = `${tr('Группа', 'Group')}: ${entityLabel(g)}`;
    for (const b of balancers) map[entityId(b)] = `${tr('Балансировщик', 'Balancer')}: ${entityLabel(b)}`;
    for (const s of sources) {
      map[entityId(s)] = entityLabel(s);
      const nodes = Array.isArray(s.cached_nodes) ? s.cached_nodes : [];
      for (const n of nodes) {
        const tag = typeof n === 'string' ? n : asString((n as JsonRecord)?.tag || (n as JsonRecord)?.name, '');
        if (tag && !map[tag]) map[tag] = `${entityLabel(s)} · ${tag}`;
      }
    }
    map.direct = tr('Напрямую (direct — резерв)', 'Direct (fallback)');
    return map;
  }, [groups, balancers, sources]);
  const ifaceChoicesMap = useMemo(
    () => ({ ...READY_NETWORK_INTERFACE_PRESETS, ...netIfaces.choices }),
    [netIfaces.choices],
  );
  const dashFilterMode = asString(draft.dashboard_filter_mode, '').toLowerCase();
  const showDashInc = dashFilterMode === 'include' || dashFilterMode === 'mixed';
  const showDashExc = dashFilterMode === 'exclude' || dashFilterMode === 'mixed';
  const groupLevelsList = parseStringList(draft.outbound_group_levels);

  const rowTxt = (k: string, lbl: string, ph?: string, cls = '', type = 'text', df?: string) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)}>
      <input type={type} class={`ty-input${cls ? ` ${cls}` : ''}`} data-field={df ?? k} value={asString(draft[k])} placeholder={ph} onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })} />
    </FormRow>
  );
  const rowSw = (k: string, lbl: string, def = false) => (
    <div key={k} data-field={k}>
      <SwitchRow label={lbl} desc={getFieldDesc(k)} checked={asBool(draft[k], def)} onChange={(next) => patch({ [k]: next })} />
    </div>
  );
  const rowLines = (k: string, lbl: string, rows: number, ph?: string, df?: string) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)}>
      <LinesTextarea
        className="ty-textarea mono"
        rows={rows}
        dataField={df ?? k}
        values={parseStringList(draft[k])}
        placeholder={ph}
        onChange={(next) => patch({ [k]: next })}
      />
    </FormRow>
  );
  const rowSel = (k: string, lbl: string, options: Array<{ value: string; label: string }>, def = '') => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)} dataField={k}>
      <Select value={asString(draft[k], def) || def} onChange={(val) => patch({ [k]: val })} options={options} />
    </FormRow>
  );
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
  const rowMulti = (k: string, lbl: string, choices: Array<{ value: string; label: string; badge?: string }>, ph?: string, custom = false, df?: string) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)} dataField={df}>
      <SearchableMultiSelect values={parseStringList(draft[k])} choices={choices} showChips allowCustom={custom} placeholder={ph} onChange={(next) => patch({ [k]: next })} />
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

      {tab === 'settings' && (
        <div class="ty-schema-form">
          {rowSw('enabled', tr('Включить', 'Enable'), true)}
          {rowSw('hidden', tr('Скрыть на дашборде', 'Hide on dashboard'))}
          {rowTxt('label', tr('Имя секции', 'Section name'), tr('Например: Видео и стриминг', 'e.g. Streaming'), '', 'text', 'label')}
          <FormRow label={tr('Действие', 'Action')} desc={getFieldDesc('action')}>
            <Select value={selectAction} onChange={handleActionChange} options={sectionActionOpts} />
          </FormRow>
          {rowTxt('description', tr('Описание', 'Description'), undefined, '', 'text', 'description')}
          <FormRow label={tr('Домен иконки сайта (favicon.ico)', 'Site icon domain (favicon.ico)')} desc={getFieldDesc('icon_domain')}>
            <Combobox
              value={asString(draft.icon_domain)}
              options={ICON_DOMAINS.map((d) => ({ value: d, label: d }))}
              placeholder="youtube.com"
              onChange={(val) => patch({ icon_domain: val })}
            />
          </FormRow>
          {rowTxt('prefix_text', tr('Префикс бейджа', 'Badge prefix'), 'RU / EU')}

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
                      ...detourOtherSections.map((s) => ({ value: entityId(s), label: entityLabel(s) })),
                    ]}
                  />
                </FormRow>
              )}
            </>
          )}

          {action === 'hosts' && (
            <>
              {rowSw('hosts_list_auto_update', tr('Автообновление списков hosts', 'Auto-update hosts lists'))}
              {rowTxt('hosts_list_update_interval', tr('Интервал обновления списков hosts', 'Hosts list update interval'), '24h', 'mono')}
              <FormRow label={tr('Записи hosts', 'Hosts entries')} desc={getFieldDesc('dns_hosts')}>
                <div class="ty-stack" style={{ gap: '6px' }}>
                  <textarea
                    class="ty-input mono"
                    rows={6}
                    data-field="dns_hosts"
                    value={asString(draft.dns_hosts)}
                    placeholder="1.2.3.4 example.com&#10;||ads.example.com^"
                    onInput={(e) => patch({ dns_hosts: (e.currentTarget as HTMLTextAreaElement).value })}
                  />
                  <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap', alignItems: 'center' }}>
                    <button
                      type="button"
                      class="btn btn-sm"
                      onClick={() => {
                        const lines = asString(draft.dns_hosts).split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
                        const comments = lines.filter((l) => l.startsWith('#') || l.startsWith('!'));
                        const records = lines.filter((l) => !l.startsWith('#') && !l.startsWith('!')).sort();
                        patch({ dns_hosts: [...comments, ...records].join('\n') });
                      }}
                    >
                      {tr('Сортировать', 'Sort')}
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm"
                      onClick={() => {
                        const lines = asString(draft.dns_hosts)
                          .split(/\r?\n/)
                          .map((l) => l.trim())
                          .filter((l) => l && !l.startsWith('#') && !l.startsWith('!'));
                        patch({ dns_hosts: lines.join('\n') });
                      }}
                    >
                      {tr('Убрать комментарии', 'Clean comments')}
                    </button>
                    <label class="btn btn-sm" style={{ cursor: 'pointer' }}>
                      {tr('Импорт .hosts', 'Import .hosts')}
                      <input
                        type="file"
                        accept=".hosts,.txt,.list"
                        hidden
                        onChange={(e) => {
                          const inp = e.currentTarget as HTMLInputElement;
                          const file = inp.files?.[0];
                          if (file) {
                            void file.text().then((txt) => {
                              const prev = asString(draft.dns_hosts).trim();
                              patch({ dns_hosts: prev ? `${prev}\n${txt.trim()}` : txt.trim() });
                            });
                          }
                          inp.value = '';
                        }}
                      />
                    </label>
                    <span class="ty-muted ty-tabnum" style={{ marginLeft: 'auto', fontSize: '12px' }}>
                      {tr('Записей:', 'Records:')}{' '}
                      {asString(draft.dns_hosts)
                        .split(/\r?\n/)
                        .filter((l) => {
                          const t = l.trim();
                          return Boolean(t) && !t.startsWith('#') && !t.startsWith('!');
                        }).length}
                    </span>
                  </div>
                </div>
              </FormRow>
              <FormRow label={tr('Ссылки на списки hosts', 'Hosts list URLs')} dataField="hosts_list_urls">
                <div class="ty-stack" style={{ gap: '6px' }}>
                  {parseStringList(draft.hosts_list_urls).map((url, idx) => {
                    const disabledList = parseStringList(draft.hosts_list_disabled);
                    const isOff = disabledList.includes(url);
                    return (
                      <div key={`${url}-${idx}`} class="ty-row" style={{ gap: '6px', alignItems: 'center' }}>
                        <input
                          type="checkbox"
                          checked={!isOff}
                          aria-label={tr('Включить список', 'Enable list')}
                          onChange={(e) => {
                            const checked = (e.currentTarget as HTMLInputElement).checked;
                            const nextDisabled = checked
                              ? disabledList.filter((x) => x !== url)
                              : [...disabledList, url];
                            patch({ hosts_list_disabled: nextDisabled });
                          }}
                        />
                        <span
                          class="mono"
                          style={{
                            flex: 1,
                            fontSize: '12px',
                            wordBreak: 'break-all',
                            textDecoration: isOff ? 'line-through' : 'none',
                            opacity: isOff ? 0.6 : 1,
                          }}
                        >
                          {url}
                        </span>
                        <button
                          type="button"
                          class="btn btn-sm btn-danger"
                          aria-label={tr('Удалить', 'Remove')}
                          onClick={() => {
                            const urls = parseStringList(draft.hosts_list_urls).filter((_, i) => i !== idx);
                            patch({
                              hosts_list_urls: urls,
                              hosts_list_disabled: disabledList.filter((x) => x !== url),
                            });
                          }}
                        >
                          ×
                        </button>
                      </div>
                    );
                  })}
                  <div class="ty-row" style={{ gap: '6px' }}>
                    <input
                      type="text"
                      class="ty-input mono"
                      style={{ flex: 1 }}
                      placeholder="https://raw.githubusercontent.com/.../hosts"
                      value={newHostsUrl}
                      onInput={(e) => setNewHostsUrl((e.currentTarget as HTMLInputElement).value)}
                    />
                    <button
                      type="button"
                      class="btn btn-sm"
                      onClick={() => {
                        const norm = normalizeGitHubRawUrl(newHostsUrl);
                        if (!norm) return;
                        const cur = parseStringList(draft.hosts_list_urls);
                        if (!cur.includes(norm)) patch({ hosts_list_urls: [...cur, norm] });
                        setNewHostsUrl('');
                      }}
                    >
                      +
                    </button>
                    {parseStringList(draft.hosts_list_urls).length > 0 && (
                      <button
                        type="button"
                        class="btn btn-sm"
                        disabled={hostsUpdating}
                        onClick={() => {
                          setHostsUpdating(true);
                          void endpoints.dns
                            .updateHosts()
                            .then((resp) => {
                              showToast(
                                resp.ok === false
                                  ? asString(resp.error, tr('Ошибка обновления списков', 'List update failed'))
                                  : tr('Списки hosts обновлены', 'Hosts lists updated'),
                                resp.ok === false ? 'error' : 'success',
                              );
                            })
                            .catch((err) =>
                              showToast(err instanceof Error ? err.message : String(err), 'error'),
                            )
                            .finally(() => setHostsUpdating(false));
                        }}
                      >
                        {hostsUpdating ? tr('Обновление…', 'Updating…') : tr('Обновить списки', 'Update lists')}
                      </button>
                    )}
                  </div>
                </div>
              </FormRow>
            </>
          )}

          {action === 'fptn' && (
            <>
              {rowTxt('fptn_access_token', tr('Токен доступа FPTN', 'FPTN access token'), 'fptn://...', '', 'text', 'fptn_access_token')}
              {rowTxt('fptn_sni', 'FPTN SNI', undefined, '', 'text', 'fptn_sni')}
              {rowSel('fptn_bypass_method', tr('Метод транспорта FPTN', 'FPTN transport method'), [{ value: 'obfuscation', label: tr('Обфускация', 'Obfuscation') }, { value: 'sni_reality', label: 'SNI Reality' }, { value: 'none', label: 'Direct TLS' }], 'obfuscation')}
              {rowTxt('fptn_preferred_server', tr('Предпочитаемый сервер FPTN', 'Preferred FPTN server'), undefined, 'mono')}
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
              <FormRow label={tr('Профиль Desync', 'Desync profile')} dataField="desync_profile">
                <Select
                  value={selectedDesyncSource}
                  onChange={(selectedId) => {
                    if (selectedId) {
                      patch({ outbound_source_refs: [selectedId], action: 'connection', connection_type: 'desync' });
                    } else {
                      patch({ outbound_source_refs: [], action: 'desync', connection_type: 'desync' });
                    }
                  }}
                  options={[
                    { value: '', label: tr('Встроенные параметры секции', 'Inline section parameters') },
                    ...desyncSources,
                  ]}
                />
              </FormRow>
              <DesyncFields
                draft={draft}
                patch={patch}
                ttlKey="desync_fake_ttl"
                udpFakeKey="desync_udp_fake"
                fuzzerBtnAttr
                linkedSourceNames={linkedDesyncNames}
              />
              {rowTxt('nfqws2_opt', tr('Дополнительные параметры Desync', 'Additional Desync parameters'), undefined, 'mono', 'text', 'nfqws2_opt')}
            </>
          )}

          {showServersTab && (
            <>
              {rowSel('bind_interface', tr('Исходящий интерфейс', 'Bind interface'), bindIfaceOpts)}
              {rowSw('mixed_proxy_enabled', tr('Включить смешанный прокси', 'Enable mixed proxy'))}
              {asBool(draft.mixed_proxy_enabled, false) && (
                <>
                  <FormRow label={tr('Порт смешанного прокси', 'Mixed proxy port')} desc={getFieldDesc('mixed_proxy_port')}>
                    <input type="number" min={0} max={65535} class="ty-input ty-tabnum" data-field="mixed_proxy_port" value={asNumber(draft.mixed_proxy_port, 0) || ''} onInput={(e) => patch({ mixed_proxy_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                  </FormRow>
                  {rowSw('mixed_proxy_auth_enabled', tr('Включить аутентификацию смешанного прокси', 'Enable mixed proxy authentication'))}
                  {asBool(draft.mixed_proxy_auth_enabled, false) && (
                    <>
                      {rowTxt('mixed_proxy_username', tr('Имя пользователя смешанного прокси', 'Mixed proxy username'))}
                      {rowTxt('mixed_proxy_password', tr('Пароль смешанного прокси', 'Mixed proxy password'), undefined, '', 'password')}
                    </>
                  )}
                </>
              )}
              {rowSel('fail_policy', tr('Политика отказа секции', 'Section fail policy'), [
                { value: 'keep', label: tr('Сохранить (по умолчанию)', 'Keep (default behavior)') },
                { value: 'block', label: tr('Fail-Closed (блокировать)', 'Fail-Closed (block)') },
                { value: 'direct', label: tr('Fail-Open (напрямую)', 'Fail-Open (direct)') },
              ], 'keep')}
              {(asString(draft.fail_policy) === 'block' || asString(draft.fail_policy) === 'direct') && (
                <div class="ty-stack" data-section-fail-policy-tuning style={{ paddingLeft: '12px', borderLeft: '2px solid var(--border)' }}>
                  {failTuningNums.map(([k, label]) => (
                    <FormRow key={k} label={label} desc={getFieldDesc(k)}>
                      <input type="number" min={0} class="ty-input ty-tabnum" data-field={k} value={asNumber(draft[k], 0) || ''} onInput={(e) => patch({ [k]: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                    </FormRow>
                  ))}
                  {rowTxt('fail_policy_expected_status', tr('Ожидаемые HTTP-коды ответа', 'Expected HTTP status'), '200,204', 'mono', 'text', 'fail_policy_expected_status')}
                  {rowLst('fail_policy_urls', tr('URL проверки политики отказа', 'Fail policy check URLs'), 'https://www.gstatic.com/generate_204', HEALTH_URL_MAP)}
                  {asString(draft.fail_policy) === 'direct' &&
                    rowSw('fail_policy_check_direct', tr('Проверять прямое соединение WAN', 'Check direct WAN connectivity'))}
                </div>
              )}
            </>
          )}
          {action !== 'block' && action !== 'hosts' && action !== 'dns' &&
            rowSel('ipv6_support', tr('IPv6 в секции', 'Section IPv6'), [
              { value: '', label: tr('Авто', 'Auto') },
              { value: 'true', label: tr('Включён', 'Enabled') },
              { value: 'false', label: tr('Отключён', 'Disabled') },
            ])}
          {showServersTab && (
            <>
              {rowSel('packet_encoding', tr('UDP over TCP (инкапсуляция UDP)', 'UDP over TCP (UDP encapsulation)'), [
                { value: '', label: tr('Авто', 'Auto') },
                { value: 'packetaddr', label: 'packetaddr' },
                { value: 'xudp', label: 'xudp' },
                { value: 'disabled', label: tr('Отключено', 'Disabled') },
              ])}
              {rowSw('sort_by_latency', tr('Сортировать по задержке', 'Sort by latency'))}
              {rowSw('resolve_real_ip_for_routing', tr('Разрешать реальный IP для маршрутизации', 'Resolve real IP for routing'))}
            </>
          )}
          {(FILTER_CAPABLE_RE.test(action) || action === 'fptn') && (
            <details
              data-dashboard-server-filter
              style={{ border: '1px solid var(--border)', borderRadius: 'var(--r-btn)', padding: '6px 10px' }}
            >
              <summary style={{ cursor: 'pointer', fontSize: '12.5px', fontWeight: 500 }}>
                {tr('Фильтр серверов на дашборде', 'Dashboard server filter')}
              </summary>
              <div class="ty-schema-form" style={{ marginTop: '8px' }}>
                {rowSel('dashboard_filter_mode', tr('Серверы на дашборде', 'Servers on dashboard'), [
                  { value: '', label: tr('По умолчанию (наследовать)', 'Default (inherit)') },
                  { value: 'inherit', label: tr('Наследовать', 'Inherit') },
                  { value: 'include', label: tr('Включить', 'Include') },
                  { value: 'exclude', label: tr('Исключить', 'Exclude') },
                  { value: 'mixed', label: tr('Смешанный', 'Mixed') },
                ])}
                {(showDashInc || showDashExc) &&
                  rowSel('dashboard_detect_server_country', tr('Определять страну сервера', 'Detect server country'), [
                    { value: '', label: tr('По умолчанию', 'Default') },
                    { value: 'flag_emoji', label: tr('По эмодзи флага', 'Flag emoji') },
                    { value: 'auto', label: tr('Автоматически', 'Auto') },
                    { value: 'prefix', label: tr('По префиксу', 'By prefix') },
                    { value: 'name', label: tr('По имени', 'By name') },
                    { value: 'disabled', label: tr('Отключено', 'Disabled') },
                  ])}
                {rowSw('dashboard_hide_na_servers', tr('Скрыть N/A серверы на дашборде', 'Hide N/A servers on dashboard'))}
                {showDashInc && (
                  <>
                    {rowMulti('dashboard_include_countries', tr('Включить страны (дашборд)', 'Include countries (dashboard)'), COMMON_COUNTRY_CHOICES, undefined, true)}
                    {rowMulti('dashboard_include_groups', tr('Включить группы (дашборд)', 'Include groups (dashboard)'), groupChoices, undefined, true)}
                    {rowSw('dashboard_include_proxy_parameters', tr('Фильтр параметров прокси (включение)', 'Filter proxy parameters (include)'))}
                    {asBool(draft.dashboard_include_proxy_parameters, false) && (
                      <>
                        {rowMulti('dashboard_include_protocols', tr('Включить протоколы (дашборд)', 'Include protocols (dashboard)'), PROTOCOL_FILTER_CHOICES, undefined, true)}
                        {rowLst('dashboard_include_transports', tr('Включить транспорты (дашборд)', 'Include transports (dashboard)'), 'ws, grpc')}
                        {rowLst('dashboard_include_securities', tr('Включить TLS/Security (дашборд)', 'Include security types (dashboard)'), 'tls, reality')}
                        {rowLst('dashboard_include_ports', tr('Включить порты (дашборд)', 'Include ports (dashboard)'), '443', PORT_PRESET_MAP)}
                      </>
                    )}
                    {rowLst('dashboard_include_outbounds', tr('Включить серверы (дашборд)', 'Include servers (dashboard)'), 'NL-1', poolServerChoices)}
                    {rowLst('dashboard_include_regex', tr('Включить по Regex (дашборд)', 'Include by Regex (dashboard)'), '^DE|NL')}
                  </>
                )}
                {showDashExc && (
                  <>
                    {rowMulti('dashboard_exclude_countries', tr('Исключить страны (дашборд)', 'Exclude countries (dashboard)'), COMMON_COUNTRY_CHOICES, undefined, true)}
                    {rowMulti('dashboard_exclude_groups', tr('Исключить группы (дашборд)', 'Exclude groups (dashboard)'), groupChoices, undefined, true)}
                    {rowSw('dashboard_exclude_proxy_parameters', tr('Фильтр параметров прокси (исключение)', 'Filter proxy parameters (exclude)'))}
                    {asBool(draft.dashboard_exclude_proxy_parameters, false) && (
                      <>
                        {rowMulti('dashboard_exclude_protocols', tr('Исключить протоколы (дашборд)', 'Exclude protocols (dashboard)'), PROTOCOL_FILTER_CHOICES, undefined, true)}
                        {rowLst('dashboard_exclude_transports', tr('Исключить транспорты (дашборд)', 'Exclude transports (dashboard)'), 'ws, grpc')}
                        {rowLst('dashboard_exclude_securities', tr('Исключить TLS/Security (дашборд)', 'Exclude security types (dashboard)'), 'tls, reality')}
                        {rowLst('dashboard_exclude_ports', tr('Исключить порты (дашборд)', 'Exclude ports (dashboard)'), '443', PORT_PRESET_MAP)}
                      </>
                    )}
                    {rowLst('dashboard_exclude_outbounds', tr('Исключить серверы (дашборд)', 'Exclude servers (dashboard)'), 'RU-1', poolServerChoices)}
                    {rowLst('dashboard_exclude_regex', tr('Исключить по Regex (дашборд)', 'Exclude by Regex (dashboard)'), '\\|WL\\|')}
                  </>
                )}
              </div>
            </details>
          )}
        </div>
      )}

      {tab === 'conditions' && (
        <div class="ty-schema-form">
          {rowMulti('condition_refs', tr('Условия из пула', 'Pool conditions'), conditionChoices, tr('Выберите условия…', 'Select conditions…'))}
          {rowSel('condition_operator', tr('Режим объединения условий в секции', 'Condition combination mode'), [
            { value: 'or', label: tr('ИЛИ (OR)', 'OR') },
            { value: 'and', label: tr('И (AND)', 'AND') },
            { value: 'not', label: tr('НЕ (NOT)', 'NOT') },
          ], 'or')}
          {rowTxt('condition_expression', tr('Логическая формула условий (опционально)', 'Logical condition expression (optional)'), 'cond_a AND NOT cond_b', 'mono')}
          <FormRow label={tr('Скомпилированная логика условия', 'Compiled condition logic')}>
            <div class="ty-stack" style={{ gap: '6px' }}>
              <div
                class="ty-muted mono"
                data-section-logic-preview
                style={{ fontSize: '11.5px', padding: '6px 8px', borderRadius: 'var(--r-btn)', border: '1px solid var(--border)', background: 'var(--bg)' }}
              >
                {logicPreview || tr('Нет привязанных условий', 'No linked conditions')}
              </div>
              {andConflictWarning && (
                <div
                  role="alert"
                  data-section-logic-warning
                  class="badge badge-warning"
                  style={{ whiteSpace: 'normal', fontSize: '11.5px', lineHeight: 1.35 }}
                >
                  {tr(
                    'Внимание: в режиме И (AND) одновременно активны условие источника (устройство / IP / MAC) и условие назначения (домены / подсети / списки). Правило сработает ТОЛЬКО для трафика выбранного устройства и не затронет остальных клиентов. Выберите ИЛИ (OR), чтобы маршрутизировать и устройство, и домены.',
                    'Warning: in AND mode, both a source condition (device / IP / MAC) and a destination condition (domains / subnets / lists) are active. The rule will match ONLY traffic from the selected device and will not apply to other clients. Select OR to route both.',
                  )}
                </div>
              )}
            </div>
          </FormRow>
          {action === 'dns' ? (
            <>
              {rowLines('domains', tr('Домены', 'Domains'), 5, 'example.com\nsub.example.org')}
              <FormRow label={tr('Списки сервисов сообщества', 'Community service lists')} desc={getFieldDesc('community_lists')}>
                <CommunityListPicker values={parseStringList(draft.community_lists)} onChange={(next) => patch({ community_lists: next })} />
              </FormRow>
              {rowLst('rule_set_urls', tr('Ссылки на наборы правил', 'Rule-set URLs'), 'https://.../list.trs', trsPresetMap)}
              {rowLst('domain_ip_lists', tr('Текстовые списки доменов и IP (.lst / .txt)', 'Text domain and IP lists (.lst / .txt)'), 'https://.../list.txt', lstPresetMap)}
              <FormRow label={tr('Подсети источников (CIDR)', 'Source IP CIDR')} desc={getFieldDesc('source_ip_cidr')} dataField="source_ip_cidr">
                <SearchableMultiSelect
                  values={parseStringList(draft.source_ip_cidr)}
                  choices={lanIpChoices}
                  allowCustom
                  showChips
                  placeholder={tr('Выберите устройства (имя / IP)…', 'Select devices (name / IP)…')}
                  onBeforeOpen={() => refreshLan(false)}
                  onChange={(next) => patch({ source_ip_cidr: next })}
                />
              </FormRow>
              <FormRow label={tr('Полностью маршрутизируемые IP / хосты', 'Fully routed IPs / hosts')} desc={getFieldDesc('fully_routed_ips')} dataField="fully_routed_ips">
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
            </>
          ) : (
            <>
              {action !== 'block' && action !== 'hosts' && (
                <>
                  {rowSel('geoip_mode', tr('Режим GeoIP', 'GeoIP mode'), getGeoipModeOptions(), action === 'bypass' || action === 'direct' ? 'include' : 'exclude')}
                  {rowMulti('geoip_codes', tr('Коды GeoIP', 'GeoIP codes'), GEOIP_COUNTRY_CHOICES, tr('Код страны (например: ru, us, de)', 'Country code (e.g. ru, us, de)'), true, 'geoip_codes')}
                </>
              )}
              {rowLines('domains', tr('Домены', 'Domains'), 5, 'example.com\nsub.example.org')}
              {showUserDomains && rowLines('user_domains', tr('Автоопределённые домены', 'Auto-detected domains'), 3, 'example.com')}
              {rowLines('user_subnets', tr('Подсети назначения (CIDR)', 'Destination subnets (CIDR)'), 3, '1.1.1.0/24')}
              <FormRow label={tr('Списки сервисов сообщества', 'Community service lists')} desc={getFieldDesc('community_lists')}>
                <CommunityListPicker values={parseStringList(draft.community_lists)} onChange={(next) => patch({ community_lists: next })} />
              </FormRow>
              {rowSw('community_subnets', tr('Маршрутизировать подсети из списков сообщества', 'Route subnets from community lists'), true)}
              {condListGroups.lists.map(([k, label, ph]) =>
                rowLst(
                  k,
                  label,
                  ph,
                  k === 'rule_set_urls' ? trsPresetMap : k === 'domain_ip_lists' ? lstPresetMap : k === 'global_rules' ? globalRuleChoices : undefined,
                ),
              )}
              {condListGroups.devices.map(([k, label, ph]) =>
                k === 'exclude_subnets' ? (
                  rowLst(k, label, ph)
                ) : (
                  <FormRow key={k} label={label} desc={getFieldDesc(k)} dataField={k}>
                    <SearchableMultiSelect
                      values={parseStringList(draft[k])}
                      choices={
                        k === 'source_macs'
                          ? lanMacChoices
                          : k === 'excluded_ips'
                            ? lanIpOrMacChoices
                            : lanIpChoices
                      }
                      allowCustom
                      showChips
                      placeholder={ph}
                      onBeforeOpen={() => refreshLan(false)}
                      onChange={(next) => patch({ [k]: next })}
                    />
                  </FormRow>
                ),
              )}
              {rowLines('exclude_domains', tr('Исключённые домены', 'Excluded domains'), 3, 'example.com')}
              {rowSw('match_all', tr('Маршрутизировать весь трафик (глобальное правило)', 'Route all traffic (global rule)'))}
              {showServersTab && (
                <>
                  {rowSw('routed_dns_enabled', tr('Маршрутизированный DNS', 'Routed DNS'))}
                  {asBool(draft.routed_dns_enabled, false) && (
                    <>
                      {rowSw('routed_dns_use_global', tr('Использовать глобальные DNS-серверы', 'Use global DNS servers'))}
                      {!asBool(draft.routed_dns_use_global, false) && (
                        <>
                          {rowSel('routed_dns_type', tr('Протокол маршрутизированного DNS', 'Routed DNS protocol'), mapPairs('udp:UDP;dot:DoT;doh:DoH;doq:DoQ'), 'udp')}
                          {rowLst('routed_dns_servers', tr('Серверы маршрутизированного DNS', 'Routed DNS servers'), '1.1.1.1 / https://dns.google/dns-query', routedDnsPresetMap)}
                        </>
                      )}
                    </>
                  )}
                </>
              )}
              {condListGroups.net.map(([k, label, ph]) => rowLst(k, label, ph, k === 'dscp' ? DSCP_CHOICES : k === 'ports' ? PORT_PRESET_MAP : undefined))}
              {([
                ['protocol', tr('Типы трафика', 'Traffic types'), trafficChoices, false],
                ['excluded_protocol', tr('Исключённые типы трафика', 'Excluded traffic types'), trafficChoices, false],
                ['source_inbounds', tr('Входящие серверы', 'Inbound servers'), inboundChoices, true],
                ['clash_modes', tr('Режимы Clash API', 'Clash API modes'), clashChoices, true],
              ] as const).map(([k, lbl, ch, custom]) => rowMulti(k, lbl, ch, undefined, custom, k))}
              {condListGroups.extra
                .filter(([k]) => showServersTab || k !== 'server_domain_rules')
                .map(([k, label, ph]) => rowLst(k, label, ph))}
              {showKeenetic && rowLst('source_policies', tr('Политики Keenetic', 'Keenetic policies'), 'Policy0')}
              {rowTxt('override_address', tr('Подмена адреса назначения', 'Override destination address'), '127.0.0.1', 'mono')}
              <FormRow label={tr('Подмена порта назначения', 'Override destination port')} desc={getFieldDesc('override_port')}>
                <input type="number" min={0} max={65535} class="ty-input mono ty-tabnum" placeholder="0" data-field="override_port" value={asNumber(draft.override_port, 0) || ''} onInput={(e) => patch({ override_port: Math.max(0, Math.min(65535, Math.floor(Number((e.currentTarget as HTMLInputElement).value) || 0))) })} />
              </FormRow>
              {rowTxt('udp_timeout', tr('Таймаут UDP-сессии', 'UDP session timeout'), '5m', 'mono')}
              <div class="ty-stack" style={{ gap: '6px' }} data-field="mode_overrides">
                <div style={{ fontSize: '12.5px', fontWeight: 500 }}>
                  {tr('Поведение в сценариях (Резерв / Белые списки)', 'Scenario overrides (Fallback / Allowlists)')}
                </div>
                {getFieldDesc('mode_overrides_json') && (
                  <div class="ty-form-row__desc" style={{ marginTop: 0 }}>
                    {getFieldDesc('mode_overrides_json')}
                  </div>
                )}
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
            </>
          )}
        </div>
      )}

      {showServersTab && tab === 'servers' && (
        <div class="ty-schema-form">
          {rowMulti('outbound_source_refs', tr('Подключения из пула (по порядку приоритета)', 'Pool connections (in priority order)'), poolSourceChoices, tr('Выберите источники…', 'Select sources…'), false, 'outbound_source_refs')}
          {rowMulti('balancer_refs', tr('Балансировщики (URLTest / Priority)', 'Balancers (URLTest / Priority)'), balancerChoices, tr('Выберите балансировщики…', 'Select balancers…'), false, 'balancer_refs')}
          {parseStringList(draft.balancer_refs).length > 0 && (() => {
            const balSettingsMap = parseBalancerSettingsMap(draft.balancer_settings);
            const balById = new Map(balancers.map((b) => [entityId(b), b]));
            return (
              <div class="ty-stack" data-section-balancer-settings-list style={{ gap: '6px', marginTop: '-4px' }}>
                {parseStringList(draft.balancer_refs).map((balId) => {
                  const bal = balById.get(balId);
                  const balType = asString(bal?.balancer_type, 'urltest').toUpperCase();
                  const balLabel = bal ? entityLabel(bal) : balId;
                  const summary = summarizeSectionBalancerSettings(balSettingsMap, bal, balId);
                  return (
                    <div
                      key={balId}
                      data-balancer-settings-row={balId}
                      style={{
                        display: 'flex',
                        alignItems: 'center',
                        justifyContent: 'space-between',
                        gap: '8px',
                        padding: '6px 10px',
                        borderRadius: 'var(--r-btn)',
                        border: '1px solid var(--border)',
                        background: 'var(--bg)',
                      }}
                    >
                      <div style={{ minWidth: 0, flex: '1 1 auto' }}>
                        <div style={{ fontSize: '12.5px', fontWeight: 500, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                          {`[${balType}] ${balLabel}`}
                        </div>
                        <div class="ty-muted" data-balancer-settings-summary={balId} style={{ fontSize: '11.5px' }}>
                          {summary}
                        </div>
                      </div>
                      <button
                        type="button"
                        class="btn btn-sm"
                        data-balancer-settings-btn={balId}
                        aria-label={tr('Настройки балансировщика', 'Balancer settings')}
                        title={tr(
                          'Выбрать серверы или ступени приоритета для этого балансировщика в секции',
                          'Select servers or priority tiers for this balancer in this section',
                        )}
                        onClick={() => {
                          const curMap = parseBalancerSettingsMap(draft.balancer_settings);
                          openBalancerSectionSettingsModal({
                            balId,
                            balancer: bal,
                            initialEntry: curMap[balId],
                            groupLevelChoices,
                            poolServerChoices,
                            onApply: (nextEntry) => {
                              setDraft((prev) => {
                                const nextMap = parseBalancerSettingsMap(prev.balancer_settings);
                                if (nextEntry && Object.keys(nextEntry).length > 0) {
                                  nextMap[balId] = nextEntry;
                                } else {
                                  delete nextMap[balId];
                                }
                                return {
                                  ...prev,
                                  balancer_settings:
                                    Object.keys(nextMap).length > 0 ? JSON.stringify(nextMap) : '',
                                };
                              });
                            },
                          });
                        }}
                      >
                        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                          <circle cx="12" cy="12" r="3" />
                          <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
                        </svg>
                      </button>
                    </div>
                  );
                })}
              </div>
            );
          })()}
          {rowMulti('outbound_group_refs', tr('Группы серверов из пула (опционально)', 'Pool server groups (optional)'), groupChoices, tr('Выберите группы…', 'Select groups…'), false, 'outbound_group_refs')}
          {(groupLevelsList.length > 0 || selMode === 'priority_failover') && (
            <FormRow label={tr('Ступени приоритета (группы / источники / серверы)', 'Priority tiers (groups / sources / servers)')} desc={getFieldDesc('outbound_group_levels')} dataField="outbound_group_levels">
              <div class="ty-stack" style={{ gap: '6px' }}>
                {groupLevelsList.map((lvl, idx) => (
                  <div key={`${lvl}-${idx}`} class="ty-priority-tier">
                    <span class="mono" style={{ fontSize: '12px', flex: 1 }}>{groupLevelChoices[lvl] ?? lvl}</span>
                    <button
                      type="button"
                      class="btn btn-sm"
                      disabled={idx === 0}
                      aria-label={tr('Выше', 'Move up')}
                      onClick={() => patch({ outbound_group_levels: swapListItems(groupLevelsList, idx, -1) })}
                    >
                      ↑
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm"
                      disabled={idx === groupLevelsList.length - 1}
                      aria-label={tr('Ниже', 'Move down')}
                      onClick={() => patch({ outbound_group_levels: swapListItems(groupLevelsList, idx, 1) })}
                    >
                      ↓
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm btn-danger"
                      onClick={() => patch({ outbound_group_levels: groupLevelsList.filter((_, i) => i !== idx) })}
                    >
                      ×
                    </button>
                  </div>
                ))}
                <div class="ty-row" style={{ gap: '6px' }}>
                  <div style={{ flex: '1 1 auto' }}>
                    <Combobox
                      className="mono"
                      value={newGroupLevel}
                      options={groupLevelChoices}
                      placeholder="group:grp_eu / src_sub_1 / direct"
                      onChange={setNewGroupLevel}
                    />
                  </div>
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => {
                      const v = newGroupLevel.trim();
                      if (!v || groupLevelsList.includes(v)) return;
                      patch({ outbound_group_levels: [...groupLevelsList, v] });
                      setNewGroupLevel('');
                    }}
                  >
                    + {tr('Добавить', 'Add')}
                  </button>
                </div>
              </div>
            </FormRow>
          )}
          <FormRow label={tr('Режим работы нескольких подключений в секции', 'Multi-connection selection mode')} desc={getFieldDesc('section_selection_mode')}>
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
          {(selMode === 'priority_failover' || initialHealthUrlRef.current || Boolean(asString(draft.section_health_url).trim())) && (
            <FormRow label={tr('URL проверки доступности для переключения (Failover)', 'Health check URL for failover')} desc={getFieldDesc('section_health_url')}>
              <Combobox
                value={asString(draft.section_health_url)}
                options={HEALTH_URL_MAP}
                placeholder="https://www.gstatic.com/generate_204"
                onChange={(val) => patch({ section_health_url: val })}
              />
            </FormRow>
          )}
          {rowSw('selector_auto_failover', tr('Автопереключение при сбое (в ручном выборе)', 'Auto failover on error (selector mode)'))}
          {rowSw('ignore_order_conflicts', tr('Резервная секция (игнорировать конфликты порядка)', 'Backup section (ignore order conflicts)'))}
          {showServersTab && (
            <>
              {rowSw('outbound_detour_enabled', tr('Каскадное подключение', 'Cascade connection'))}
              {asBool(draft.outbound_detour_enabled, false) && rowSel('outbound_detour_section', tr('Каскадное подключение через секцию', 'Connect via section'), [{ value: '', label: '—' }, ...detourOtherSections.map((s) => ({ value: entityId(s), label: entityLabel(s) }))])}
            </>
          )}
          {FILTER_CAPABLE_RE.test(action) && (
            <>
              <FormRow label={tr('Режим фильтрации узлов', 'Node filter mode')} desc={getFieldDesc('section_filter_mode')}>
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
                  {rowMulti('section_include_countries', tr('Страны включения', 'Include countries'), COMMON_COUNTRY_CHOICES, undefined, true)}
                  {rowLst('section_include_prefixes', tr('Префиксы включения', 'Include prefixes'), 'EU')}
                  {rowLst('section_include_regex', tr('Включить по Regex', 'Include by Regex'), '^DE|NL')}
                </>
              )}
              {showExcFilter && (
                <>
                  {rowMulti('section_exclude_countries', tr('Страны исключения', 'Exclude countries'), COMMON_COUNTRY_CHOICES, undefined, true)}
                  {rowLst('section_exclude_prefixes', tr('Префиксы исключения', 'Exclude prefixes'), 'RU')}
                  {rowLst('section_exclude_regex', tr('Исключить по Regex', 'Exclude by Regex'), '\\|WL\\| / Bypass')}
                </>
              )}
              {rowLst('interfaces', tr('Интерфейсы', 'Interfaces'), 'wg0 / awg0 / tun0', ifaceChoicesMap)}
            </>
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
