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
import { asBool, asNumber, asString } from '../dashboard/helpers';
import { ClientHelloPreview } from './ClientHelloPreview';
import {
  FAKE_SNI_SUGGESTIONS,
  entityId,
  entityLabel,
  getDesyncFoolingOptions,
  getDesyncModes,
  getDesyncPresets,
  makeId,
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
  const [tab, setTab] = useState<SectionTab>(
    initialTab === 'manual' ? 'awg_manual' : (initialTab ?? 'settings'),
  );
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [modeOverridesText, setModeOverridesText] = useState(() =>
    Array.isArray(initial?.mode_overrides) && initial.mode_overrides.length > 0
      ? JSON.stringify(initial.mode_overrides, null, 2)
      : '',
  );

  const [draft, setDraft] = useState<JsonRecord>(() => {
    const base: JsonRecord = initial ? { ...initial } : {};
    const id = entityId(base) || makeId('sec');
    const action = sectionActionValue(base);
    return {
      ...base,
      id,
      enabled: base.enabled === undefined ? true : asBool(base.enabled, true),
      hidden: asBool(base.hidden, false),
      label: asString(base.label || base.name, ''),
      description: asString(base.description, ''),
      icon_domain: asString(base.icon_domain, ''),
      prefix_text: asString(base.prefix_text, ''),
      connection_type: action,
      action,
      condition_refs: parseStringList(base.condition_refs),
      condition_operator: asString(base.condition_operator, 'or'),
      condition_expression: asString(base.condition_expression, ''),
      outbound_source_refs: parseStringList(base.outbound_source_refs),
      balancer_refs: parseStringList(base.balancer_refs),
      outbound_group_refs: parseStringList(base.outbound_group_refs),
      outbound_group_levels: parseStringList(base.outbound_group_levels),
      section_selection_mode: asString(base.section_selection_mode, 'selector'),
      selector_auto_failover: asBool(base.selector_auto_failover, false),
      section_health_url: asString(base.section_health_url, ''),
      fail_policy: asString(base.fail_policy, ''),
      outbound_detour_enabled: asBool(base.outbound_detour_enabled, false),
      outbound_detour_section: asString(base.outbound_detour_section, ''),
      mixed_proxy_enabled: asBool(base.mixed_proxy_enabled, false),
      mixed_proxy_port: asNumber(base.mixed_proxy_port, 0),
      routed_dns_enabled: asBool(base.routed_dns_enabled, false),
      routed_dns_use_global: asBool(base.routed_dns_use_global, false),
      routed_dns_servers: parseStringList(base.routed_dns_servers),
      dns_servers: parseStringList(base.dns_servers),
      dns_use_wan: asBool(base.dns_use_wan, false),
      domains: parseStringList(base.domains),
      ports: parseStringList(base.ports),
      disable_fakeip: asBool(base.disable_fakeip, false),
      ipv6_support: asString(base.ipv6_support, ''),
      bind_interface: asString(base.bind_interface, ''),
      desync_preset: asString(base.desync_preset, 'auto'),
      desync_mode: asString(base.desync_mode, 'fake_split'),
      desync_fooling: asString(base.desync_fooling, ''),
      desync_auto_tune:
        base.desync_auto_tune === undefined ? true : asBool(base.desync_auto_tune, true),
      desync_split_pos: asString(base.desync_split_pos, 'midsld'),
      desync_fake_ttl: asNumber(base.desync_fake_ttl, 0),
      desync_fake_sni: asString(base.desync_fake_sni, ''),
      desync_repeats: asNumber(base.desync_repeats, 0),
      desync_split_delay_ms: asNumber(base.desync_split_delay_ms, 0),
      desync_tlsrec_first: asBool(base.desync_tlsrec_first, false),
      desync_seqovl: asNumber(base.desync_seqovl, 0),
      desync_syndata: asBool(base.desync_syndata, false),
      desync_wsize: asNumber(base.desync_wsize, 0),
      desync_ipfrag: asBool(base.desync_ipfrag, false),
      desync_udp_fake:
        base.desync_udp_fake === undefined ? true : asBool(base.desync_udp_fake, true),
      desync_udp_repeats: asNumber(base.desync_udp_repeats, 0),
      desync_udp_fake_ttl: asNumber(base.desync_udp_fake_ttl, 0),
      desync_udplen: asNumber(base.desync_udplen, 0),
      nfqws2_opt: asString(base.nfqws2_opt, ''),
      nfqws_opt: asString(base.nfqws_opt, ''),
      byedpi_cmd_opts: asString(base.byedpi_cmd_opts, ''),
      fptn_access_token: asString(base.fptn_access_token, ''),
      fptn_sni: asString(base.fptn_sni, ''),
      dns_hosts: asString(base.dns_hosts, ''),
      hosts_list_urls: parseStringList(base.hosts_list_urls),
      hosts_list_auto_update: asBool(base.hosts_list_auto_update, false),
      hosts_list_update_interval: asString(base.hosts_list_update_interval, '24h'),
      dns_type: asString(base.dns_type, 'udp'),
      dns_upstream_mode: asString(base.dns_upstream_mode, 'parallel'),
      dns_detour_enabled: asBool(base.dns_detour_enabled, false),
      dns_detour_section: asString(base.dns_detour_section, ''),
      fptn_bypass_method: asString(base.fptn_bypass_method, 'obfuscation'),
      fptn_preferred_server: asString(base.fptn_preferred_server, ''),
      desync_udp_fake_payload: asString(base.desync_udp_fake_payload, ''),
      desync_udp_out_range: asString(base.desync_udp_out_range, ''),
      desync_udp_keep_socket:
        base.desync_udp_keep_socket === true || base.desync_udp_keep_socket === '1' ? '1' : '',
      desync_opts: asString(base.desync_opts, ''),
      fail_policy_urls: parseStringList(base.fail_policy_urls),
      fail_policy_timeout: asNumber(base.fail_policy_timeout, 0),
      fail_policy_threshold: asNumber(base.fail_policy_threshold, 0),
      fail_policy_recover_threshold: asNumber(base.fail_policy_recover_threshold, 0),
      fail_policy_cooldown: asNumber(base.fail_policy_cooldown, 0),
      fail_policy_check_direct:
        base.fail_policy_check_direct === undefined ? true : asBool(base.fail_policy_check_direct, true),
      fail_policy_check_interval: asNumber(base.fail_policy_check_interval, 0),
      fail_policy_recover_interval: asNumber(base.fail_policy_recover_interval, 0),
      fail_policy_expected_status: asString(base.fail_policy_expected_status, ''),
      sort_by_latency: asBool(base.sort_by_latency, false),
      packet_encoding: asString(base.packet_encoding, ''),
      resolve_real_ip_for_routing: asBool(base.resolve_real_ip_for_routing, false),
      geoip_mode: asString(base.geoip_mode, 'include'),
      geoip_codes: parseStringList(base.geoip_codes ?? base.geoip_country),
      community_lists: parseStringList(base.community_lists),
      community_subnets: base.community_subnets === undefined ? true : asBool(base.community_subnets, true),
      rule_set_urls: parseStringList(base.rule_set_urls ?? base.rule_set),
      domain_ip_lists: parseStringList(base.domain_ip_lists),
      global_rules: parseStringList(base.global_rules),
      user_domains: parseStringList(base.user_domains),
      user_subnets: parseStringList(base.user_subnets ?? base.ip_cidr),
      source_ip_cidr: parseStringList(base.source_ip_cidr),
      fully_routed_ips: parseStringList(base.fully_routed_ips ?? base.client_ips),
      excluded_ips: parseStringList(base.excluded_ips),
      exclude_subnets: parseStringList(base.exclude_subnets),
      exclude_domains: parseStringList(base.exclude_domains ?? base.excluded_domains),
      match_all: asBool(base.match_all, false),
      routed_dns_type: asString(base.routed_dns_type, 'udp'),
      dscp: parseStringList(base.dscp),
      default_interface_address: parseStringList(base.default_interface_address),
      interface_address: parseStringList(base.interface_address),
      protocol: parseStringList(base.protocol),
      excluded_protocol: parseStringList(base.excluded_protocol),
      source_inbounds: parseStringList(base.source_inbounds),
      server_domain_rules: parseStringList(base.server_domain_rules),
      anycast_ip_overrides: parseStringList(base.anycast_ip_overrides),
      source_hostnames: parseStringList(base.source_hostnames),
      source_policies: parseStringList(base.source_policies),
      clash_modes: parseStringList(base.clash_modes),
      override_address: asString(base.override_address, ''),
      override_port: asNumber(base.override_port, 0),
      udp_timeout: asString(base.udp_timeout, ''),
      section_filter_mode: asString(base.section_filter_mode, 'all'),
      section_include_prefixes: parseStringList(base.section_include_prefixes),
      section_exclude_prefixes: parseStringList(base.section_exclude_prefixes),
      section_include_countries: parseStringList(base.section_include_countries),
      section_exclude_countries: parseStringList(base.section_exclude_countries),
      section_include_regex: parseStringList(base.section_include_regex),
      section_exclude_regex: parseStringList(base.section_exclude_regex),
      interfaces: parseStringList(base.interfaces),
      mixed_proxy_auth_enabled: asBool(base.mixed_proxy_auth_enabled, false),
      mixed_proxy_username: asString(base.mixed_proxy_username, ''),
      mixed_proxy_password: asString(base.mixed_proxy_password, ''),
    };
  });

  const patch = (partial: JsonRecord) => setDraft((prev) => ({ ...prev, ...partial }));

  const action = sectionActionValue(draft);
  const isDesync = action === 'desync';
  const desyncPreset = asString(draft.desync_preset, 'auto');

  const conditionChoices = useMemo(
    () =>
      conditions.map((c) => ({
        value: entityId(c),
        label: entityLabel(c),
        badge: asString(c.condition_type, 'atomic'),
      })),
    [conditions],
  );

  const sourceChoices = useMemo(
    () =>
      sources.map((s) => ({
        value: entityId(s),
        label: entityLabel(s),
        badge: asString(s.source_type, 'subscription'),
      })),
    [sources],
  );

  const balancerChoices = useMemo(
    () =>
      balancers.map((b) => ({
        value: entityId(b),
        label: entityLabel(b),
        badge: asString(b.balancer_type, 'urltest'),
      })),
    [balancers],
  );

  const groupChoices = useMemo(
    () =>
      groups.map((g) => ({
        value: entityId(g),
        label: entityLabel(g),
      })),
    [groups],
  );

  const otherSections = useMemo(
    () => allSections.filter((s) => entityId(s) !== entityId(draft)),
    [allSections, draft],
  );

  const handleSave = async () => {
    const label = asString(draft.label).trim();
    if (!label) {
      setError(tr('Укажите название секции.', 'Section name is required.'));
      setTab('settings');
      return;
    }
    setSaving(true);
    setError('');
    try {
      let parsedModeOverrides: unknown = draft.mode_overrides;
      if (modeOverridesText.trim()) {
        try {
          const parsed = JSON.parse(modeOverridesText);
          if (!Array.isArray(parsed)) {
            setError(
              tr(
                'Переопределения режимов должны быть JSON-массивом.',
                'Mode overrides must be a JSON array.',
              ),
            );
            setSaving(false);
            return;
          }
          parsedModeOverrides = parsed;
        } catch {
          setError(
            tr(
              'Некорректный JSON в переопределениях режимов.',
              'Invalid JSON in mode overrides.',
            ),
          );
          setSaving(false);
          return;
        }
      } else {
        parsedModeOverrides = [];
      }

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
        desync_udp_keep_socket: draft.desync_udp_keep_socket === '1' || draft.desync_udp_keep_socket === true ? '1' : '',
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
      // Strip legacy alias and non-RoutingSection keys so serde never returns HTTP 400.
      for (const dropped of [
        'routed_dns_server',
        'excluded_domains',
        'dns_server',
        'mode_overrides_json',
        'rule_set',
        'geoip_country',
        'ip_cidr',
        'access_token',
        'sni',
        'bypass_method',
        'preferred_server',
        'use_inline_ruleset',
        'client_ips',
        'name',
        'action_mode',
        'source_refs',
        'dns_query_mode',
        'selected_node_tag',
        'tailscale_exit_node',
        'group_members',
        'check_interval',
        'tolerance',
        'testing_url',
        'idle_timeout',
        'interrupt_exist_connections',
        'override_priority_levels',
        'selector_amnezia_configs',
        'outbound_jsons',
        'priority_group',
        'subscription_url',
        'openvpn_config',
        'server',
        'server_port',
        'amnezia_conf_text',
        'warp_device_id',
      ]) {
        delete payload[dropped];
      }
      for (const k of Object.keys(payload)) {
        if (k.startsWith('awg_')) delete payload[k];
      }
      const resp = await endpoints.sections.save(payload);
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Не удалось сохранить секцию', 'Failed to save section')));
        return;
      }
      showToast(
        isNew
          ? tr('Секция создана', 'Section created')
          : tr('Секция сохранена', 'Section saved'),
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

  const tabs: Array<{ id: SectionTab; label: string }> = [
    { id: 'settings', label: tr('Настройки', 'Settings') },
    { id: 'conditions', label: tr('Условия', 'Conditions') },
    { id: 'servers', label: tr('Серверы', 'Servers') },
    { id: 'awg_manual', label: tr('Ручная настройка', 'Manual setup') },
  ];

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
            fontSize: '12.5px',
          }}
        >
          {error}
        </div>
      )}

      {tab === 'settings' && (
        <div class="ty-stack">
          <div style={{ display: 'flex', gap: '16px', flexWrap: 'wrap' }}>
            <Switch
              checked={asBool(draft.enabled, true)}
              label={tr('Включена', 'Enabled')}
              onChange={(next) => patch({ enabled: next })}
            />
            <Switch
              checked={asBool(draft.hidden, false)}
              label={tr('Скрыть на дашборде', 'Hide on dashboard')}
              onChange={(next) => patch({ hidden: next })}
            />
          </div>

          <div class="ty-form-grid">
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Название секции', 'Section name')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="label"
                value={asString(draft.label)}
                placeholder={tr('Например: Видео и стриминг', 'e.g. Streaming')}
                onInput={(e) => patch({ label: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>

            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Действие / тип', 'Action / Type')}</span>
              <Select
                value={action}
                onChange={(val) => patch({ connection_type: val, action: val })}
                options={[
                  { value: 'connection', label: tr('Подключение (connection)', 'Connection') },
                  { value: 'proxy', label: tr('Прокси / Туннель (proxy)', 'Proxy / Tunnel') },
                  { value: 'group', label: tr('Группа секций (group)', 'Section group') },
                  { value: 'desync', label: tr('Desync (фрагментация пакетов)', 'Desync (packet fragmentation)') },
                  { value: 'bypass', label: tr('Напрямую (bypass)', 'Bypass / Direct') },
                  { value: 'direct', label: tr('Напрямую (direct)', 'Direct') },
                  { value: 'block', label: tr('Блокировать (block)', 'Block') },
                  { value: 'dns', label: tr('Только DNS (dns)', 'DNS only') },
                  { value: 'hosts', label: 'Hosts' },
                  { value: 'awg', label: 'AmneziaWG' },
                  { value: 'warp', label: 'Cloudflare WARP' },
                  { value: 'masque', label: 'MASQUE' },
                  { value: 'naive', label: 'NaiveProxy' },
                  { value: 'anytls', label: 'AnyTLS' },
                  { value: 'snell', label: 'Snell' },
                  { value: 'mieru', label: 'Mieru' },
                  { value: 'shadowtls', label: 'ShadowTLS' },
                  { value: 'trusttunnel', label: 'TrustTunnel' },
                  { value: 'tewfai', label: 'TewFai' },
                  { value: 'csqtt', label: 'CSQTT' },
                  { value: 'wdtt', label: 'WDTT' },
                  { value: 'openconnect', label: 'OpenConnect' },
                  { value: 'openvpn', label: 'OpenVPN' },
                  { value: 'fptn', label: 'FPTN' },
                  { value: 'tailscale', label: 'Tailscale' },
                ]}
              />
            </label>

            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Домен иконки', 'Icon domain')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.icon_domain)}
                placeholder="youtube.com"
                onInput={(e) => patch({ icon_domain: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>

            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Префикс бейджа', 'Badge prefix')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.prefix_text)}
                placeholder="RU / EU"
                onInput={(e) => patch({ prefix_text: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>

          {action === 'dns' && (
            <div class="ty-stack" style={{ gap: '6px' }}>
              <div style={{ display: 'flex', gap: '14px', flexWrap: 'wrap' }}>
                <Switch
                  checked={asBool(draft.dns_use_wan, false)}
                  label={tr('DNS провайдера (WAN)', 'ISP DNS (WAN)')}
                  onChange={(next) => patch({ dns_use_wan: next })}
                />
                <Switch
                  checked={asBool(draft.dns_detour_enabled, false)}
                  label="DNS Detour"
                  onChange={(next) => patch({ dns_detour_enabled: next })}
                />
              </div>
              <div class="ty-form-grid">
                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>{tr('Тип DNS', 'DNS type')}</span>
                  <Select
                    value={asString(draft.dns_type, 'udp')}
                    onChange={(val) => patch({ dns_type: val })}
                    options={[{ value: 'udp', label: 'UDP' }, { value: 'dot', label: 'DoT' }, { value: 'doh', label: 'DoH' }, { value: 'doq', label: 'DoQ' }]}
                  />
                </label>
                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>{tr('Режим запросов DNS', 'DNS upstream mode')}</span>
                  <Select
                    value={asString(draft.dns_upstream_mode, 'parallel')}
                    onChange={(val) => patch({ dns_upstream_mode: val })}
                    options={[{ value: 'parallel', label: 'parallel' }, { value: 'sequential', label: 'sequential' }, { value: 'fastest', label: 'fastest' }]}
                  />
                </label>
                {asBool(draft.dns_detour_enabled, false) && (
                  <label class="ty-stack" style={{ gap: '4px' }}>
                    <span style={{ fontSize: '12px' }}>{tr('Секция detour для DNS', 'DNS detour section')}</span>
                    <Select
                      value={asString(draft.dns_detour_section)}
                      onChange={(val) => patch({ dns_detour_section: val })}
                      options={[{ value: '', label: '—' }, ...otherSections.map((s) => ({ value: entityId(s), label: entityLabel(s) }))]}
                    />
                  </label>
                )}
              </div>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>
                {tr('DNS-серверы секции', 'Section DNS servers')}
              </span>
              <DynamicList
                values={parseStringList(draft.dns_servers)}
                placeholder="1.1.1.1 / https://dns.google/dns-query"
                onChange={(next) => patch({ dns_servers: next })}
              />
            </div>
          )}

          {action === 'hosts' && (
            <div class="ty-stack" style={{ gap: '6px' }}>
              <div style={{ display: 'flex', gap: '12px', alignItems: 'center', flexWrap: 'wrap' }}>
                <Switch
                  checked={asBool(draft.hosts_list_auto_update, false)}
                  label={tr('Автообновление списков hosts', 'Auto-update hosts lists')}
                  onChange={(next) => patch({ hosts_list_auto_update: next })}
                />
                <input
                  type="text"
                  class="ty-input mono"
                  style={{ width: '100px' }}
                  value={asString(draft.hosts_list_update_interval, '24h')}
                  onInput={(e) => patch({ hosts_list_update_interval: (e.currentTarget as HTMLInputElement).value })}
                />
              </div>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px' }}>{tr('Записи hosts', 'Hosts entries')}</span>
                <textarea class="ty-input mono" rows={3} value={asString(draft.dns_hosts)} placeholder="1.2.3.4 example.com" onInput={(e) => patch({ dns_hosts: (e.currentTarget as HTMLTextAreaElement).value })} />
              </label>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px' }}>{tr('Ссылки на списки hosts', 'Hosts list URLs')}</span>
                <textarea class="ty-input mono" rows={2} value={parseStringList(draft.hosts_list_urls).join('\n')} onInput={(e) => patch({ hosts_list_urls: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })} />
              </label>
            </div>
          )}

          {action === 'fptn' && (
            <div class="ty-form-grid">
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px', fontWeight: 500 }}>
                  {tr('Токен доступа FPTN', 'FPTN access token')}
                </span>
                <input
                  type="text"
                  class="ty-input"
                  data-field="fptn_access_token"
                  value={asString(draft.fptn_access_token)}
                  placeholder="fptn://..."
                  onInput={(e) => patch({ fptn_access_token: (e.currentTarget as HTMLInputElement).value })}
                />
              </label>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px', fontWeight: 500 }}>FPTN SNI</span>
                <input
                  type="text"
                  class="ty-input"
                  data-field="fptn_sni"
                  value={asString(draft.fptn_sni)}
                  onInput={(e) => patch({ fptn_sni: (e.currentTarget as HTMLInputElement).value })}
                />
              </label>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px' }}>{tr('Метод транспорта FPTN', 'FPTN transport method')}</span>
                <Select
                  value={asString(draft.fptn_bypass_method, 'obfuscation')}
                  onChange={(val) => patch({ fptn_bypass_method: val })}
                  options={[{ value: 'obfuscation', label: 'Obfuscation' }, { value: 'sni_reality', label: 'SNI Reality' }, { value: 'none', label: 'Direct TLS' }]}
                />
              </label>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px' }}>{tr('Предпочитаемый сервер FPTN', 'Preferred FPTN server')}</span>
                <input type="text" class="ty-input mono" value={asString(draft.fptn_preferred_server)} onInput={(e) => patch({ fptn_preferred_server: (e.currentTarget as HTMLInputElement).value })} />
              </label>
            </div>
          )}

          {action === 'group' && (
            <div class="ty-device-card" data-section-group-info>
              <span style={{ fontSize: '12.5px', color: 'var(--text2)' }}>
                {tr(
                  'Состав группы, интервал проверки, допуск задержки и таймауты настраиваются в разделе «Балансировщики». Привяжите нужный балансировщик на вкладке «Серверы».',
                  'Group members, check interval, latency tolerance, and timeouts are configured under "Balancers". Link the balancer on the "Servers" tab.',
                )}
              </span>
            </div>
          )}

          {['awg', 'warp', 'openvpn', 'anytls', 'snell', 'mieru', 'naive', 'masque', 'shadowtls', 'trusttunnel', 'tewfai', 'csqtt', 'wdtt', 'openconnect'].includes(action) && (
            <div class="ty-device-card" data-section-inline-proto={action}>
              <strong style={{ fontSize: '12.5px' }}>{action.toUpperCase()}</strong>
              <span style={{ fontSize: '12.5px', color: 'var(--text2)' }}>
                {tr(
                  `Параметры подключения ${action.toUpperCase()} (адрес сервера, порт, ключи и конфиги .conf/.ovpn) настраиваются в разделе «Узлы и подписки». Привяжите созданный источник на вкладке «Серверы».`,
                  `${action.toUpperCase()} connection parameters (server, port, keys, and .conf/.ovpn configs) are configured under "Nodes & Subscriptions". Link the created source on the "Servers" tab.`,
                )}
              </span>
            </div>
          )}

          {isDesync && (
            <div
              class="ty-stack"
              style={{
                padding: '12px',
                borderRadius: 'var(--r-btn)',
                border: '1px solid var(--border)',
                background: 'var(--surface)',
              }}
            >
              <strong style={{ fontSize: '13px' }}>
                {tr('Параметры Desync (Adaptive 2.0 / 3.0)', 'Desync Parameters (Adaptive 2.0 / 3.0)')}
              </strong>

              <div class="ty-form-grid">
                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>{tr('Пресет Desync', 'Desync preset')}</span>
                  <Select
                    value={desyncPreset}
                    onChange={(val) => patch({ desync_preset: val })}
                    options={getDesyncPresets()}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>{tr('Режим Desync', 'Desync mode')}</span>
                  <Select
                    value={asString(draft.desync_mode, 'fake_split')}
                    onChange={(val) => patch({ desync_mode: val })}
                    options={getDesyncModes()}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>{tr('Метод fooling', 'Fooling method')}</span>
                  <Select
                    value={asString(draft.desync_fooling)}
                    onChange={(val) => patch({ desync_fooling: val })}
                    options={getDesyncFoolingOptions()}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>{tr('Позиция разделения', 'Split position')}</span>
                  <input
                    type="text"
                    class="ty-input"
                    data-field="desync_split_pos"
                    value={asString(draft.desync_split_pos, 'midsld')}
                    placeholder="midsld"
                    onInput={(e) => patch({ desync_split_pos: (e.currentTarget as HTMLInputElement).value })}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>Fake TTL</span>
                  <input
                    type="number"
                    min={0}
                    max={64}
                    class="ty-input"
                    value={asNumber(draft.desync_fake_ttl, 0) || ''}
                    placeholder="4"
                    onInput={(e) => patch({ desync_fake_ttl: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>Fake SNI</span>
                  <input
                    type="text"
                    class="ty-input"
                    list="ty-fake-sni-list"
                    value={asString(draft.desync_fake_sni)}
                    placeholder="ya.ru"
                    onInput={(e) => patch({ desync_fake_sni: (e.currentTarget as HTMLInputElement).value })}
                  />
                  <datalist id="ty-fake-sni-list">
                    {FAKE_SNI_SUGGESTIONS.map((sni) => (
                      <option key={sni} value={sni} />
                    ))}
                  </datalist>
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>{tr('Повторы fake', 'Fake repeats')}</span>
                  <input
                    type="number"
                    min={0}
                    max={20}
                    class="ty-input"
                    value={asNumber(draft.desync_repeats, 0) || ''}
                    placeholder="2"
                    onInput={(e) => patch({ desync_repeats: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Задержка split (мс)', 'Split delay (ms)')}</span>
                  <input
                    type="number"
                    min={0}
                    class="ty-input"
                    value={asNumber(draft.desync_split_delay_ms, 0) || ''}
                    placeholder="2"
                    onInput={(e) => patch({ desync_split_delay_ms: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px', fontWeight: 500 }}>seqovl (B)</span>
                  <input
                    type="number"
                    min={0}
                    max={1400}
                    class="ty-input"
                    value={asNumber(draft.desync_seqovl, 0) || ''}
                    placeholder="0"
                    onInput={(e) => patch({ desync_seqovl: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                  />
                </label>
                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>{tr('Размер окна TCP', 'TCP window size')}</span>
                  <input type="number" min={0} class="ty-input" value={asNumber(draft.desync_wsize, 0) || ''} onInput={(e) => patch({ desync_wsize: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                </label>
                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>{tr('Доп. параметры Desync', 'Extra Desync flags')}</span>
                  <input type="text" class="ty-input mono" data-field="desync_opts" value={asString(draft.desync_opts)} onInput={(e) => patch({ desync_opts: (e.currentTarget as HTMLInputElement).value })} />
                </label>
              </div>

              <div style={{ display: 'flex', flexWrap: 'wrap', gap: '14px' }}>
                <Switch
                  checked={asBool(draft.desync_auto_tune, true)}
                  label={tr('Adaptive 3.0 автообучение', 'Adaptive 3.0 auto-tune')}
                  onChange={(next) => patch({ desync_auto_tune: next })}
                />
                <Switch
                  checked={asBool(draft.desync_tlsrec_first, false)}
                  label={tr('Сначала разделение TLS Record', 'Split TLS record first')}
                  onChange={(next) => patch({ desync_tlsrec_first: next })}
                />
                <Switch
                  checked={asBool(draft.desync_syndata, false)}
                  label={tr('Данные в SYN', 'SYN data')}
                  onChange={(next) => patch({ desync_syndata: next })}
                />
                <Switch
                  checked={asBool(draft.desync_ipfrag, false)}
                  label={tr('Фрагментация IP', 'IP fragmentation')}
                  onChange={(next) => patch({ desync_ipfrag: next })}
                />
                <Switch
                  checked={asBool(draft.desync_udp_fake, true)}
                  label={tr('UDP Fake (QUIC / Voice)', 'UDP Fake (QUIC / Voice)')}
                  onChange={(next) => patch({ desync_udp_fake: next })}
                />
              </div>

              {asBool(draft.desync_udp_fake, true) && (
                <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: '10px' }}>
                  <label class="ty-stack" style={{ gap: '4px' }}>
                    <span style={{ fontSize: '12px' }}>{tr('Повторы UDP', 'UDP repeats')}</span>
                    <input
                      type="number"
                      min={0}
                      max={20}
                      class="ty-input"
                      value={asNumber(draft.desync_udp_repeats, 0) || ''}
                      onInput={(e) => patch({ desync_udp_repeats: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                    />
                  </label>
                  <label class="ty-stack" style={{ gap: '4px' }}>
                    <span style={{ fontSize: '12px' }}>{tr('UDP Fake TTL', 'UDP Fake TTL')}</span>
                    <input
                      type="number"
                      min={0}
                      max={64}
                      class="ty-input"
                      value={asNumber(draft.desync_udp_fake_ttl, 0) || ''}
                      onInput={(e) => patch({ desync_udp_fake_ttl: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                    />
                  </label>
                  <label class="ty-stack" style={{ gap: '4px' }}>
                    <span style={{ fontSize: '12px' }}>{tr('Размер udplen (Б)', 'UDP payload (B)')}</span>
                    <input
                      type="number"
                      min={0}
                      max={1472}
                      class="ty-input"
                      value={asNumber(draft.desync_udplen, 0) || ''}
                      onInput={(e) => patch({ desync_udplen: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                    />
                  </label>
                  <label class="ty-stack" style={{ gap: '4px' }}>
                    <span style={{ fontSize: '12px' }}>{tr('UDP fake-нагрузка (HEX)', 'UDP fake payload (HEX)')}</span>
                    <input type="text" class="ty-input mono" value={asString(draft.desync_udp_fake_payload)} onInput={(e) => patch({ desync_udp_fake_payload: (e.currentTarget as HTMLInputElement).value })} />
                  </label>
                  <label class="ty-stack" style={{ gap: '4px' }}>
                    <span style={{ fontSize: '12px' }}>{tr('Диапазон пакетов UDP', 'UDP packet range')}</span>
                    <input type="text" class="ty-input mono" value={asString(draft.desync_udp_out_range)} placeholder="a1-4" onInput={(e) => patch({ desync_udp_out_range: (e.currentTarget as HTMLInputElement).value })} />
                  </label>
                  <Switch
                    checked={draft.desync_udp_keep_socket === '1'}
                    label={tr('Удерживать UDP-сокет', 'Keep UDP socket')}
                    onChange={(next) => patch({ desync_udp_keep_socket: next ? '1' : '' })}
                  />
                </div>
              )}

              <ClientHelloPreview
                mode={asString(draft.desync_mode, 'fake_split')}
                splitPos={asString(draft.desync_split_pos, 'midsld')}
                seqovl={asNumber(draft.desync_seqovl, 0)}
                tlsrecFirst={asBool(draft.desync_tlsrec_first, false)}
              />
              {/* @tachyon-full-only:start */}
              <div>
                <button
                  type="button"
                  class="btn btn-sm"
                  data-section-open-fuzzer
                  onClick={() =>
                    void import('../analytics/diagnostic/StrategyFuzzerModal').then((m) =>
                      m.openStrategyFuzzerModal(),
                    )
                  }
                >
                  {tr('Открыть Strategy Fuzzer', 'Open Strategy Fuzzer')}
                </button>
              </div>
              {/* @tachyon-full-only:end */}
            </div>
          )}

          <div class="ty-form-grid">
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Политика при сбое', 'Fail policy')}</span>
              <Select
                value={asString(draft.fail_policy)}
                onChange={(val) => patch({ fail_policy: val })}
                options={[
                  { value: '', label: tr('По умолчанию', 'Default') },
                  { value: 'block', label: tr('Fail-Closed (Блокировать)', 'Fail-Closed (Block)') },
                  { value: 'direct', label: tr('Fail-Open (Напрямую)', 'Fail-Open (Direct)') },
                ]}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('IPv6 в секции', 'Section IPv6')}</span>
              <Select
                value={asString(draft.ipv6_support)}
                onChange={(val) => patch({ ipv6_support: val })}
                options={[
                  { value: '', label: tr('Авто', 'Auto') },
                  { value: 'true', label: tr('Включён', 'Enabled') },
                  { value: 'false', label: tr('Отключён', 'Disabled') },
                ]}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>
                {tr('Кодирование UDP-пакетов', 'UDP Packet Encoding')}
              </span>
              <Select
                value={asString(draft.packet_encoding)}
                onChange={(val) => patch({ packet_encoding: val })}
                options={[{ value: '', label: tr('Авто', 'Auto') }, { value: 'packetaddr', label: 'packetaddr' }, { value: 'xudp', label: 'xudp' }]}
              />
            </label>
          </div>
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: '12px' }}>
            <Switch
              checked={asBool(draft.sort_by_latency, false)}
              label={tr('Сортировать серверы по задержке', 'Sort servers by latency')}
              onChange={(next) => patch({ sort_by_latency: next })}
            />
            <Switch
              checked={asBool(draft.resolve_real_ip_for_routing, false)}
              label={tr('Определять реальный IP для маршрутизации', 'Resolve real IP for routing')}
              onChange={(next) => patch({ resolve_real_ip_for_routing: next })}
            />
          </div>
          {Boolean(asString(draft.fail_policy)) && (
            <div class="ty-device-card" data-section-fail-policy-tuning>
              <strong style={{ fontSize: '12.5px' }}>{tr('Тонкая настройка политики при сбое', 'Fail policy tuning')}</strong>
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(175px, 1fr))', gap: '10px' }}>
                {([
                  ['fail_policy_timeout', tr('Таймаут (мс)', 'Timeout (ms)')],
                  ['fail_policy_threshold', tr('Порог ошибок', 'Fail threshold')],
                  ['fail_policy_recover_threshold', tr('Порог восстановления', 'Recover threshold')],
                  ['fail_policy_cooldown', tr('Пауза (сек)', 'Cooldown (s)')],
                  ['fail_policy_check_interval', tr('Интервал проверки (сек)', 'Check interval (s)')],
                  ['fail_policy_recover_interval', tr('Интервал восстановления (сек)', 'Recover interval (s)')],
                ] as const).map(([k, label]) => (
                  <label key={k} class="ty-stack" style={{ gap: '4px', minWidth: 0 }}>
                    <span style={{ fontSize: '12px' }}>{label}</span>
                    <input type="number" min={0} class="ty-input ty-tabnum" data-field={k} value={asNumber(draft[k], 0) || ''} onInput={(e) => patch({ [k]: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                  </label>
                ))}
                <label class="ty-stack" style={{ gap: '4px', minWidth: 0 }}>
                  <span style={{ fontSize: '12px' }}>{tr('Коды ответа HTTP', 'Expected HTTP status')}</span>
                  <input type="text" class="ty-input mono" data-field="fail_policy_expected_status" placeholder="200,204" value={asString(draft.fail_policy_expected_status)} onInput={(e) => patch({ fail_policy_expected_status: (e.currentTarget as HTMLInputElement).value })} />
                </label>
              </div>
              <DynamicList values={parseStringList(draft.fail_policy_urls)} placeholder="https://www.gstatic.com/generate_204" onChange={(next) => patch({ fail_policy_urls: next })} />
              <Switch
                checked={asBool(draft.fail_policy_check_direct, false)}
                label={tr('Проверять прямое соединение WAN', 'Check direct WAN connectivity')}
                onChange={(next) => patch({ fail_policy_check_direct: next })}
              />
            </div>
          )}
        </div>
      )}

      {tab === 'conditions' && (
        <div class="ty-stack">
          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Привязанные условия', 'Linked conditions')}
            </span>
            <SearchableMultiSelect
              values={parseStringList(draft.condition_refs)}
              choices={conditionChoices}
              showChips
              placeholder={tr('Выберите условия…', 'Select conditions…')}
              onChange={(next) => patch({ condition_refs: next })}
            />
          </div>

          <div class="ty-form-grid">
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Оператор объединения', 'Combination operator')}</span>
              <Select
                value={asString(draft.condition_operator, 'or')}
                onChange={(val) => patch({ condition_operator: val })}
                options={[
                  { value: 'or', label: 'OR' },
                  { value: 'and', label: 'AND' },
                ]}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>
                {tr('Булево выражение (опционально)', 'Boolean expression (optional)')}
              </span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.condition_expression)}
                placeholder="cond_a AND NOT cond_b"
                onInput={(e) => patch({ condition_expression: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Доп. серверы / маршрутизируемый DNS', 'Routed DNS servers')}
            </span>
            <div style={{ display: 'flex', gap: '16px', flexWrap: 'wrap', marginBottom: '4px' }}>
              <Switch
                checked={asBool(draft.routed_dns_enabled, false)}
                label={tr('Отдельный DNS для секции', 'Dedicated DNS for section')}
                onChange={(next) => patch({ routed_dns_enabled: next })}
              />
              {asBool(draft.routed_dns_enabled, false) && (
                <Switch
                  checked={asBool(draft.routed_dns_use_global, false)}
                  label={tr('Использовать глобальный DNS', 'Use global DNS')}
                  onChange={(next) => patch({ routed_dns_use_global: next })}
                />
              )}
              <Switch
                checked={asBool(draft.disable_fakeip, false)}
                label={tr('Отключить FakeIP', 'Disable FakeIP')}
                onChange={(next) => patch({ disable_fakeip: next })}
              />
            </div>
            <DynamicList
              values={parseStringList(draft.routed_dns_servers)}
              placeholder="1.1.1.1 / https://dns.google/dns-query"
              onChange={(next) => patch({ routed_dns_servers: next })}
            />
          </div>

          {([
            ['domains', tr('Домены', 'Domains'), 'example.com'],
            ['ports', tr('Порты', 'Ports'), '27015-27050'],
          ] as const).map(([k, label, placeholder]) => (
            <div key={k} class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{label}</span>
              <DynamicList
                values={parseStringList(draft[k])}
                placeholder={placeholder}
                onChange={(next) => patch({ [k]: next })}
              />
            </div>
          ))}

          <div class="ty-stack" style={{ gap: '6px' }}>
            <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>
                {tr('Готовые списки (.trs)', 'Community lists (.trs)')}
              </span>
              <Switch
                checked={asBool(draft.community_subnets, true)}
                label={tr('Включать подсети списков', 'Include list subnets')}
                onChange={(next) => patch({ community_subnets: next })}
              />
            </div>
            <CommunityListPicker values={parseStringList(draft.community_lists)} onChange={(next) => patch({ community_lists: next })} />
          </div>

          <div
            class="ty-muted mono"
            data-section-logic-preview
            style={{ fontSize: '11.5px', padding: '6px 8px', borderRadius: 'var(--r-btn)', border: '1px solid var(--border)', background: 'var(--bg)' }}
          >
            {parseStringList(draft.condition_refs).length > 0
              ? `(${parseStringList(draft.condition_refs).join(` ${asString(draft.condition_operator, 'or').toUpperCase()} `)})`
              : asString(draft.condition_expression) || tr('Нет привязанных условий', 'No linked conditions')}
          </div>

          <div style={{ display: 'flex', gap: '14px', flexWrap: 'wrap' }}>
            <Switch
              checked={asBool(draft.match_all, false)}
              label={tr('Совпадение со всем трафиком', 'Match all traffic')}
              onChange={(next) => patch({ match_all: next })}
            />
          </div>

          <div class="ty-form-grid">
            <label class="ty-stack" style={{ gap: '4px', minWidth: 0 }}>
              <span style={{ fontSize: '12px' }}>{tr('Тип маршрутизируемого DNS', 'Routed DNS type')}</span>
              <Select value={asString(draft.routed_dns_type, 'udp')} onChange={(val) => patch({ routed_dns_type: val })} options={[{ value: 'udp', label: 'UDP' }, { value: 'dot', label: 'DoT' }, { value: 'doh', label: 'DoH' }, { value: 'doq', label: 'DoQ' }]} />
            </label>
            <label class="ty-stack" style={{ gap: '4px', minWidth: 0 }}>
              <span style={{ fontSize: '12px' }}>{tr('Режим GeoIP', 'GeoIP mode')}</span>
              <Select value={asString(draft.geoip_mode, 'include')} onChange={(val) => patch({ geoip_mode: val })} options={[{ value: 'include', label: tr('Включать', 'Include') }, { value: 'exclude', label: tr('Исключать', 'Exclude') }]} />
            </label>
            {([
              ['geoip_codes', tr('Коды GeoIP', 'GeoIP codes')],
              ['global_rules', tr('Глобальные правила', 'Global rules')],
              ['user_domains', tr('Пользовательские домены', 'Custom domains')],
              ['exclude_domains', tr('Исключённые домены', 'Excluded domains')],
              ['rule_set_urls', tr('Ссылки на наборы правил', 'Rule-set URLs')],
              ['domain_ip_lists', tr('Списки доменов и IP', 'Domain/IP lists')],
              ['user_subnets', tr('Пользовательские подсети', 'Custom subnets')],
              ['source_ip_cidr', tr('Подсети источников (CIDR)', 'Source IP CIDR')],
              ['fully_routed_ips', tr('IP с полной маршрутизацией', 'Fully routed client IPs')],
              ['excluded_ips', tr('Исключённые IP клиентов', 'Excluded client IPs')],
              ['exclude_subnets', tr('Исключённые подсети', 'Excluded subnets')],
              ['dscp', tr('Метки DSCP', 'DSCP tags')],
              ['protocol', tr('Протоколы', 'Protocols')],
              ['excluded_protocol', tr('Исключённые протоколы', 'Excluded protocols')],
              ['source_inbounds', tr('Входящие подключения', 'Source inbounds')],
              ['server_domain_rules', tr('Правила доменов для серверов', 'Domain-to-server rules')],
              ['anycast_ip_overrides', tr('Переопределения Anycast IP', 'Anycast IP overrides')],
              ['source_hostnames', tr('Имена хостов источников', 'Source hostnames')],
              ['source_policies', tr('Политики источников', 'Source policies')],
              ['clash_modes', tr('Режимы профилей', 'Profile modes')],
              ['default_interface_address', tr('Адреса интерфейса по умолчанию', 'Default interface addresses')],
              ['interface_address', tr('Адреса интерфейса', 'Interface addresses')],
            ] as const).map(([k, label]) => (
              <label key={k} class="ty-stack" style={{ gap: '4px', minWidth: 0 }}>
                <span style={{ fontSize: '12px' }}>{label}</span>
                <input type="text" class="ty-input mono" data-field={k} value={parseStringList(draft[k]).join(', ')} onInput={(e) => patch({ [k]: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
              </label>
            ))}
            <label class="ty-stack" style={{ gap: '4px', minWidth: 0 }}>
              <span style={{ fontSize: '12px' }}>{tr('Подмена адреса', 'Override address')}</span>
              <input type="text" class="ty-input mono" value={asString(draft.override_address)} onInput={(e) => patch({ override_address: (e.currentTarget as HTMLInputElement).value })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px', minWidth: 0 }}>
              <span style={{ fontSize: '12px' }}>{tr('Подмена порта', 'Override port')}</span>
              <input type="number" min={0} max={65535} class="ty-input mono ty-tabnum" data-field="override_port" value={asNumber(draft.override_port, 0) || ''} onInput={(e) => patch({ override_port: Math.max(0, Math.min(65535, Math.floor(Number((e.currentTarget as HTMLInputElement).value) || 0))) })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px', minWidth: 0 }}>
              <span style={{ fontSize: '12px' }}>{tr('Таймаут UDP', 'UDP timeout')}</span>
              <input type="text" class="ty-input mono" value={asString(draft.udp_timeout)} onInput={(e) => patch({ udp_timeout: (e.currentTarget as HTMLInputElement).value })} />
            </label>
          </div>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{tr('Переопределения режимов (JSON-массив)', 'Mode overrides (JSON array)')}</span>
            <textarea class="ty-input mono" rows={2} data-field="mode_overrides" value={modeOverridesText} placeholder="[]" onInput={(e) => setModeOverridesText((e.currentTarget as HTMLTextAreaElement).value)} />
          </label>
        </div>
      )}

      {tab === 'servers' && (
        <div class="ty-stack">
          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Источники узлов и подписки', 'Outbound sources')}
            </span>
            <SearchableMultiSelect
              values={parseStringList(draft.outbound_source_refs)}
              choices={sourceChoices}
              showChips
              placeholder={tr('Выберите источники…', 'Select sources…')}
              onChange={(next) => patch({ outbound_source_refs: next })}
            />
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Балансировщики', 'Balancers')}
            </span>
            <SearchableMultiSelect
              values={parseStringList(draft.balancer_refs)}
              choices={balancerChoices}
              showChips
              placeholder={tr('Выберите балансировщики…', 'Select balancers…')}
              onChange={(next) => patch({ balancer_refs: next })}
            />
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Группы узлов', 'Outbound groups')}
            </span>
            <SearchableMultiSelect
              values={parseStringList(draft.outbound_group_refs)}
              choices={groupChoices}
              showChips
              placeholder={tr('Выберите группы…', 'Select groups…')}
              onChange={(next) => patch({ outbound_group_refs: next })}
            />
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Уровни приоритета', 'Priority levels')}
            </span>
            <DynamicList
              values={parseStringList(draft.outbound_group_levels)}
              placeholder="lvl1:src_sub_1"
              onChange={(next) => patch({ outbound_group_levels: next })}
            />
          </div>

          <div class="ty-form-grid">
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Режим выбора узла', 'Selection mode')}</span>
              <Select
                value={asString(draft.section_selection_mode, 'selector')}
                onChange={(val) => patch({ section_selection_mode: val })}
                options={[
                  { value: 'selector', label: 'Selector' },
                  { value: 'urltest', label: 'URLTest' },
                  { value: 'priority', label: 'Priority' },
                ]}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Health URL секции', 'Section health URL')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.section_health_url)}
                placeholder="https://www.gstatic.com/generate_204"
                onInput={(e) => patch({ section_health_url: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>

          <div style={{ display: 'flex', flexWrap: 'wrap', gap: '14px' }}>
            <Switch
              checked={asBool(draft.selector_auto_failover, false)}
              label={tr('Автопереключение при сбое', 'Auto failover')}
              onChange={(next) => patch({ selector_auto_failover: next })}
            />
            <Switch
              checked={asBool(draft.outbound_detour_enabled, false)}
              label={tr('Каскадный detour через секцию', 'Cascade detour via section')}
              onChange={(next) => patch({ outbound_detour_enabled: next })}
            />
          </div>

          {asBool(draft.outbound_detour_enabled, false) && (
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Секция detour', 'Detour section')}</span>
              <Select
                value={asString(draft.outbound_detour_section)}
                onChange={(val) => patch({ outbound_detour_section: val })}
                options={[
                  { value: '', label: '—' },
                  ...otherSections.map((s) => ({ value: entityId(s), label: entityLabel(s) })),
                ]}
              />
            </label>
          )}
          <div class="ty-form-grid">
            <label class="ty-stack" style={{ gap: '4px', minWidth: 0 }}>
              <span style={{ fontSize: '12px' }}>{tr('Режим фильтрации узлов', 'Node filter mode')}</span>
              <Select value={asString(draft.section_filter_mode, 'all')} onChange={(val) => patch({ section_filter_mode: val })} options={[{ value: 'all', label: tr('Все узлы', 'All') }, { value: 'include', label: tr('Включать', 'Include') }, { value: 'exclude', label: tr('Исключать', 'Exclude') }, { value: 'mixed', label: tr('Смешанный', 'Mixed') }]} />
            </label>
            {([
              ['section_include_prefixes', tr('Префиксы включения', 'Include prefixes')],
              ['section_exclude_prefixes', tr('Префиксы исключения', 'Exclude prefixes')],
              ['section_include_countries', tr('Страны включения', 'Include countries')],
              ['section_exclude_countries', tr('Страны исключения', 'Exclude countries')],
              ['section_include_regex', tr('Regex включения', 'Include regex')],
              ['section_exclude_regex', tr('Regex исключения', 'Exclude regex')],
              ['interfaces', tr('Интерфейсы', 'Interfaces')],
            ] as const).map(([k, label]) => (
              <label key={k} class="ty-stack" style={{ gap: '4px', minWidth: 0 }}>
                <span style={{ fontSize: '12px' }}>{label}</span>
                <input type="text" class="ty-input mono" data-field={k} value={parseStringList(draft[k]).join(', ')} onInput={(e) => patch({ [k]: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
              </label>
            ))}
          </div>
        </div>
      )}

      {tab === 'awg_manual' && (
        <div class="ty-stack">
          <div class="ty-device-card" data-section-awg-info>
            <strong style={{ fontSize: '12.5px' }}>AmneziaWG 2.0 / 3.0 / 3.1</strong>
            <span style={{ fontSize: '12.5px', color: 'var(--text2)' }}>
              {tr(
                'Ключи и параметры обфускации AmneziaWG настраиваются в разделе «Узлы и подписки». Здесь доступны только параметры самой секции маршрутизации.',
                'AmneziaWG keys and obfuscation parameters are configured under "Nodes & Subscriptions". Only routing section fields are edited here.',
              )}
            </span>
          </div>

          <div class="ty-form-grid">
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Исходящий интерфейс', 'Bind interface')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.bind_interface)}
                placeholder="eth0 / wg0"
                onInput={(e) => patch({ bind_interface: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>

            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Локальный Mixed-прокси порт', 'Local mixed proxy port')}</span>
              <input
                type="number"
                min={0}
                max={65535}
                class="ty-input"
                value={asNumber(draft.mixed_proxy_port, 0) || ''}
                onInput={(e) => patch({ mixed_proxy_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
          </div>

          <div style={{ display: 'flex', gap: '14px', flexWrap: 'wrap' }}>
            <Switch
              checked={asBool(draft.mixed_proxy_enabled, false)}
              label={tr('Включить локальный Mixed-прокси', 'Enable local mixed proxy')}
              onChange={(next) => patch({ mixed_proxy_enabled: next })}
            />
            <Switch
              checked={asBool(draft.mixed_proxy_auth_enabled, false)}
              label={tr('Авторизация Mixed-прокси', 'Mixed proxy authentication')}
              onChange={(next) => patch({ mixed_proxy_auth_enabled: next })}
            />
          </div>
          {asBool(draft.mixed_proxy_auth_enabled, false) && (
            <div class="ty-form-grid">
              <input type="text" class="ty-input" placeholder={tr('Логин', 'Username')} value={asString(draft.mixed_proxy_username)} onInput={(e) => patch({ mixed_proxy_username: (e.currentTarget as HTMLInputElement).value })} />
              <input type="password" class="ty-input" placeholder={tr('Пароль', 'Password')} value={asString(draft.mixed_proxy_password)} onInput={(e) => patch({ mixed_proxy_password: (e.currentTarget as HTMLInputElement).value })} />
            </div>
          )}

          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Описание', 'Description')}</span>
            <input
              type="text"
              class="ty-input"
              value={asString(draft.description)}
              onInput={(e) => patch({ description: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>
                {tr('Записи hosts (по одной на строку)', 'Hosts entries (one per line)')}
              </span>
              <label class="btn btn-sm" style={{ cursor: 'pointer' }}>
                {tr('Импорт файла hosts', 'Import Hosts File')}
                <input
                  type="file"
                  accept=".txt,.hosts,text/plain"
                  hidden
                  onChange={(e) => {
                    const inp = e.currentTarget as HTMLInputElement;
                    const file = inp.files?.[0];
                    if (!file) return;
                    void file.text().then((txt) => {
                      const prev = parseLineList(asString(draft.dns_hosts));
                      const seen = new Set(prev);
                      for (const raw of txt.split(/\r?\n/)) {
                        const line = raw.replace(/#.*$/, '').trim();
                        if (!line || /^(127\.0\.0\.1|::1|0\.0\.0\.0)\s/.test(line)) continue;
                        if (!seen.has(line)) {
                          seen.add(line);
                          prev.push(line);
                        }
                      }
                      patch({ dns_hosts: prev.join('\n') });
                      showToast(tr('Записи hosts импортированы', 'Hosts entries imported'), 'success');
                    });
                    inp.value = '';
                  }}
                />
              </label>
            </div>
            <textarea
              class="ty-input"
              rows={3}
              value={asString(draft.dns_hosts)}
              placeholder="1.2.3.4 example.com"
              onInput={(e) => patch({ dns_hosts: (e.currentTarget as HTMLTextAreaElement).value })}
            />
          </div>

          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Ссылки на списки hosts', 'Hosts list URLs')}
            </span>
            <textarea
              class="ty-input"
              rows={2}
              value={parseStringList(draft.hosts_list_urls).join('\n')}
              placeholder="https://example.com/hosts.txt"
              onInput={(e) =>
                patch({ hosts_list_urls: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })
              }
            />
          </label>

          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Ручные аргументы Desync / nfqws', 'Manual Desync / nfqws flags')}
            </span>
            <input
              type="text"
              class="ty-input"
              style={{ fontFamily: 'var(--mono)' }}
              value={asString(draft.nfqws2_opt || draft.nfqws_opt || draft.byedpi_cmd_opts)}
              onInput={(e) => patch({ nfqws2_opt: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
        </div>
      )}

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
