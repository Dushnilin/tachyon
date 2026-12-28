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
      group_members: parseStringList(base.group_members),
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
      interrupt_exist_connections: asBool(base.interrupt_exist_connections, false),
      check_interval: asNumber(base.check_interval, 180),
      tolerance: asNumber(base.tolerance, 50),
      testing_url: asString(base.testing_url, ''),
      idle_timeout: asString(base.idle_timeout, ''),
      dns_type: asString(base.dns_type, 'udp'),
      dns_upstream_mode: asString(base.dns_upstream_mode, 'parallel'),
      dns_detour_enabled: asBool(base.dns_detour_enabled, false),
      dns_detour_section: asString(base.dns_detour_section, ''),
      dns_server: asString(base.dns_server, ''),
      bypass_method: asString(base.bypass_method, 'obfuscation'),
      preferred_server: asString(base.preferred_server, ''),
      desync_udp_fake_payload: asString(base.desync_udp_fake_payload, ''),
      desync_udp_out_range: asString(base.desync_udp_out_range, ''),
      desync_udp_keep_socket: asBool(base.desync_udp_keep_socket, false),
      desync_opts: asString(base.desync_opts, ''),
      fail_policy_urls: parseStringList(base.fail_policy_urls),
      fail_policy_timeout: asNumber(base.fail_policy_timeout, 0),
      fail_policy_threshold: asNumber(base.fail_policy_threshold, 0),
      fail_policy_recover_threshold: asNumber(base.fail_policy_recover_threshold, 0),
      fail_policy_cooldown: asNumber(base.fail_policy_cooldown, 0),
      fail_policy_check_direct: asBool(base.fail_policy_check_direct, false),
      fail_policy_check_interval: asNumber(base.fail_policy_check_interval, 0),
      fail_policy_recover_interval: asNumber(base.fail_policy_recover_interval, 0),
      fail_policy_expected_status: asString(base.fail_policy_expected_status, ''),
      sort_by_latency: asBool(base.sort_by_latency, false),
      packet_encoding: asString(base.packet_encoding, ''),
      resolve_real_ip_for_routing: asBool(base.resolve_real_ip_for_routing, false),
      geoip_mode: asString(base.geoip_mode, 'include'),
      geoip_country: parseStringList(base.geoip_country),
      community_lists: parseStringList(base.community_lists),
      community_subnets: base.community_subnets === undefined ? true : asBool(base.community_subnets, true),
      rule_set: parseStringList(base.rule_set),
      domain_ip_lists: parseStringList(base.domain_ip_lists),
      global_rules: asBool(base.global_rules, false),
      user_domains: parseStringList(base.user_domains),
      ip_cidr: parseStringList(base.ip_cidr),
      source_ip_cidr: parseStringList(base.source_ip_cidr),
      fully_routed_ips: parseStringList(base.fully_routed_ips),
      excluded_ips: parseStringList(base.excluded_ips),
      exclude_subnets: parseStringList(base.exclude_subnets),
      excluded_domains: parseStringList(base.excluded_domains),
      match_all: asBool(base.match_all, false),
      routed_dns_type: asString(base.routed_dns_type, 'udp'),
      routed_dns_server: asString(base.routed_dns_server, ''),
      dscp: parseStringList(base.dscp),
      default_interface_address: asString(base.default_interface_address, ''),
      interface_address: asString(base.interface_address, ''),
      protocol: parseStringList(base.protocol),
      excluded_protocol: parseStringList(base.excluded_protocol),
      source_inbounds: parseStringList(base.source_inbounds),
      server_domain_rules: parseStringList(base.server_domain_rules),
      anycast_ip_overrides: parseStringList(base.anycast_ip_overrides),
      source_hostnames: parseStringList(base.source_hostnames),
      source_policies: parseStringList(base.source_policies),
      clash_modes: parseStringList(base.clash_modes),
      mode_overrides_json: asString(base.mode_overrides_json, ''),
      use_inline_ruleset: asBool(base.use_inline_ruleset, false),
      override_address: asString(base.override_address, ''),
      override_port: asString(base.override_port, ''),
      udp_timeout: asString(base.udp_timeout, ''),
      override_priority_levels: asBool(base.override_priority_levels, false),
      section_filter_mode: asString(base.section_filter_mode, 'all'),
      section_include_prefixes: parseStringList(base.section_include_prefixes),
      section_exclude_prefixes: parseStringList(base.section_exclude_prefixes),
      section_include_countries: parseStringList(base.section_include_countries),
      section_exclude_countries: parseStringList(base.section_exclude_countries),
      section_include_regex: asString(base.section_include_regex, ''),
      section_exclude_regex: asString(base.section_exclude_regex, ''),
      selector_amnezia_configs: parseStringList(base.selector_amnezia_configs),
      interfaces: parseStringList(base.interfaces),
      outbound_jsons: parseStringList(base.outbound_jsons),
      priority_group: asString(base.priority_group, ''),
      subscription_url: asString(base.subscription_url, ''),
      mixed_proxy_auth_enabled: asBool(base.mixed_proxy_auth_enabled, false),
      mixed_proxy_username: asString(base.mixed_proxy_username, ''),
      mixed_proxy_password: asString(base.mixed_proxy_password, ''),
      awg_local_address: asString(base.awg_local_address, ''),
      awg_private_key: asString(base.awg_private_key, ''),
      awg_peer_public_key: asString(base.awg_peer_public_key, ''),
      awg_server_address: asString(base.awg_server_address, ''),
      awg_server_port: asNumber(base.awg_server_port, 0),
      awg_preshared_key: asString(base.awg_preshared_key, ''),
      awg_mtu: asNumber(base.awg_mtu, 1280),
      awg_keepalive: asNumber(base.awg_keepalive, 25),
      awg_version: asString(base.awg_version, '2.0'),
      awg_jc: asNumber(base.awg_jc, 0),
      awg_jmin: asNumber(base.awg_jmin, 0),
      awg_jmax: asNumber(base.awg_jmax, 0),
      awg_s1: asNumber(base.awg_s1, 0),
      awg_s2: asNumber(base.awg_s2, 0),
      awg_s3: asNumber(base.awg_s3, 0),
      awg_s4: asNumber(base.awg_s4, 0),
      awg_h1: asString(base.awg_h1, ''),
      awg_h2: asString(base.awg_h2, ''),
      awg_h3: asString(base.awg_h3, ''),
      awg_h4: asString(base.awg_h4, ''),
      awg_i1: asString(base.awg_i1, ''),
      awg_i2: asString(base.awg_i2, ''),
      awg_i3: asString(base.awg_i3, ''),
      awg_i4: asString(base.awg_i4, ''),
      awg_i5: asString(base.awg_i5, ''),
      awg_random_trailers: asBool(base.awg_random_trailers, false),
      awg_disable_cookies: asBool(base.awg_disable_cookies, false),
      openvpn_config: asString(base.openvpn_config, ''),
      server: asString(base.server, ''),
      server_port: asNumber(base.server_port, 0),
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
      const payload: JsonRecord = {
        ...draft,
        label,
        connection_type: action,
        action,
        mixed_proxy_port: Number(draft.mixed_proxy_port) || 0,
        desync_fake_ttl: Number(draft.desync_fake_ttl) || 0,
        desync_repeats: Number(draft.desync_repeats) || 0,
        desync_split_delay_ms: Number(draft.desync_split_delay_ms) || 0,
        desync_seqovl: Number(draft.desync_seqovl) || 0,
        desync_wsize: Number(draft.desync_wsize) || 0,
        desync_udp_repeats: Number(draft.desync_udp_repeats) || 0,
        desync_udp_fake_ttl: Number(draft.desync_udp_fake_ttl) || 0,
        desync_udplen: Number(draft.desync_udplen) || 0,
      };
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
    { id: 'awg_manual', label: tr('AWG / Ручная настройка', 'AWG / Manual setup') },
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

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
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
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))', gap: '8px' }}>
                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>dns_type</span>
                  <Select
                    value={asString(draft.dns_type, 'udp')}
                    onChange={(val) => patch({ dns_type: val })}
                    options={[{ value: 'udp', label: 'UDP' }, { value: 'dot', label: 'DoT' }, { value: 'doh', label: 'DoH' }, { value: 'doq', label: 'DoQ' }]}
                  />
                </label>
                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>dns_upstream_mode</span>
                  <Select
                    value={asString(draft.dns_upstream_mode, 'parallel')}
                    onChange={(val) => patch({ dns_upstream_mode: val })}
                    options={[{ value: 'parallel', label: 'parallel' }, { value: 'sequential', label: 'sequential' }, { value: 'fastest', label: 'fastest' }]}
                  />
                </label>
                {asBool(draft.dns_detour_enabled, false) && (
                  <label class="ty-stack" style={{ gap: '4px' }}>
                    <span style={{ fontSize: '12px' }}>dns_detour_section</span>
                    <Select
                      value={asString(draft.dns_detour_section)}
                      onChange={(val) => patch({ dns_detour_section: val })}
                      options={[{ value: '', label: '—' }, ...otherSections.map((s) => ({ value: entityId(s), label: entityLabel(s) }))]}
                    />
                  </label>
                )}
              </div>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px', fontWeight: 500 }}>dns_server</span>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.dns_server)}
                  placeholder="1.1.1.1"
                  onInput={(e) => patch({ dns_server: (e.currentTarget as HTMLInputElement).value })}
                />
              </label>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>
                {tr('DNS-серверы секции (dns_servers)', 'Section DNS servers (dns_servers)')}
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
                <span style={{ fontSize: '12px' }}>dns_hosts</span>
                <textarea class="ty-input mono" rows={3} value={asString(draft.dns_hosts)} placeholder="1.2.3.4 example.com" onInput={(e) => patch({ dns_hosts: (e.currentTarget as HTMLTextAreaElement).value })} />
              </label>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px' }}>hosts_list_urls</span>
                <textarea class="ty-input mono" rows={2} value={parseStringList(draft.hosts_list_urls).join('\n')} onInput={(e) => patch({ hosts_list_urls: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })} />
              </label>
            </div>
          )}

          {action === 'fptn' && (
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px', fontWeight: 500 }}>
                  {tr('Токен доступа FPTN (fptn_access_token)', 'FPTN access token')}
                </span>
                <input
                  type="text"
                  class="ty-input"
                  data-field="fptn_access_token"
                  value={asString(draft.fptn_access_token)}
                  placeholder="fptn://..."
                  onInput={(e) => {
                    const val = (e.currentTarget as HTMLInputElement).value;
                    patch({ fptn_access_token: val, access_token: val });
                  }}
                />
              </label>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px', fontWeight: 500 }}>FPTN SNI</span>
                <input
                  type="text"
                  class="ty-input"
                  data-field="fptn_sni"
                  value={asString(draft.fptn_sni)}
                  onInput={(e) => {
                    const val = (e.currentTarget as HTMLInputElement).value;
                    patch({ fptn_sni: val, sni: val });
                  }}
                />
              </label>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px' }}>bypass_method</span>
                <Select
                  value={asString(draft.bypass_method, 'obfuscation')}
                  onChange={(val) => patch({ bypass_method: val })}
                  options={[{ value: 'obfuscation', label: 'Obfuscation' }, { value: 'sni_reality', label: 'SNI Reality' }, { value: 'none', label: 'Direct TLS' }]}
                />
              </label>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px' }}>preferred_server</span>
                <input type="text" class="ty-input mono" value={asString(draft.preferred_server)} onInput={(e) => patch({ preferred_server: (e.currentTarget as HTMLInputElement).value })} />
              </label>
            </div>
          )}

          {action === 'group' && (
            <div class="ty-stack" style={{ gap: '8px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>
                {tr('Участники группы (group_members)', 'Group members (group_members)')}
              </span>
              <SearchableMultiSelect
                values={parseStringList(draft.group_members)}
                choices={[
                  ...otherSections.map((s) => ({
                    value: entityId(s),
                    label: entityLabel(s),
                    badge: tr('секция', 'section'),
                  })),
                  ...sourceChoices,
                ]}
                showChips
                placeholder={tr('Выберите участников группы…', 'Select group members…')}
                onChange={(next) => patch({ group_members: next })}
              />
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: '8px' }}>
                <label class="ty-stack" style={{ gap: '4px' }}><span style={{ fontSize: '12px' }}>check_interval</span><input type="number" class="ty-input" value={asNumber(draft.check_interval, 180)} onInput={(e) => patch({ check_interval: Number((e.currentTarget as HTMLInputElement).value) || 0 })} /></label>
                <label class="ty-stack" style={{ gap: '4px' }}><span style={{ fontSize: '12px' }}>tolerance (ms)</span><input type="number" class="ty-input" value={asNumber(draft.tolerance, 50)} onInput={(e) => patch({ tolerance: Number((e.currentTarget as HTMLInputElement).value) || 0 })} /></label>
                <label class="ty-stack" style={{ gap: '4px' }}><span style={{ fontSize: '12px' }}>testing_url</span><input type="text" class="ty-input mono" value={asString(draft.testing_url)} onInput={(e) => patch({ testing_url: (e.currentTarget as HTMLInputElement).value })} /></label>
                <label class="ty-stack" style={{ gap: '4px' }}><span style={{ fontSize: '12px' }}>idle_timeout</span><input type="text" class="ty-input mono" value={asString(draft.idle_timeout)} onInput={(e) => patch({ idle_timeout: (e.currentTarget as HTMLInputElement).value })} /></label>
              </div>
              <Switch checked={asBool(draft.interrupt_exist_connections, false)} label="interrupt_exist_connections" onChange={(next) => patch({ interrupt_exist_connections: next })} />
            </div>
          )}

          {['awg', 'warp', 'openvpn', 'anytls', 'snell', 'mieru', 'naive', 'masque', 'shadowtls', 'trusttunnel', 'tewfai', 'csqtt', 'wdtt', 'openconnect'].includes(action) && (
            <div class="ty-device-card" data-section-inline-proto={action}>
              <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '6px' }}>
                <strong>{action.toUpperCase()}</strong>
                {(action === 'awg' || action === 'openvpn') && (
                  <label class="btn btn-sm" style={{ cursor: 'pointer' }}>
                    {action === 'awg' ? tr('Загрузить .conf', 'Load .conf') : tr('Загрузить .ovpn', 'Load .ovpn')}
                    <input
                      type="file"
                      accept=".conf,.ovpn,.txt"
                      hidden
                      onChange={(e) => {
                        const inp = e.currentTarget as HTMLInputElement;
                        const file = inp.files?.[0];
                        if (!file) return;
                        void file.text().then((txt) => patch(action === 'openvpn' ? { openvpn_config: txt } : { amnezia_conf_text: txt }));
                        inp.value = '';
                      }}
                    />
                  </label>
                )}
                {action === 'warp' && (
                  <button
                    type="button"
                    class="btn btn-sm btn-primary"
                    onClick={() =>
                      void endpoints.sources.warpRegister().then((resp) => {
                        patch({
                          warp_device_id: asString(resp.device_id || resp.warp_device_id),
                          awg_private_key: asString(resp.private_key || resp.warp_private_key),
                          awg_peer_public_key: asString(resp.peer_public_key || resp.warp_peer_public_key),
                          awg_local_address: asString(resp.local_address || resp.warp_local_address),
                        });
                        showToast(tr('WARP зарегистрирован', 'WARP registered'), 'success');
                      }).catch(() => showToast(tr('Ошибка регистрации WARP', 'WARP registration failed'), 'error'))
                    }
                  >
                    {tr('1-клик WARP', '1-click WARP')}
                  </button>
                )}
              </div>
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))', gap: '8px' }}>
                <label class="ty-stack" style={{ gap: '4px' }}><span style={{ fontSize: '12px' }}>Server</span><input type="text" class="ty-input mono" value={asString(draft.server)} onInput={(e) => patch({ server: (e.currentTarget as HTMLInputElement).value })} /></label>
                <label class="ty-stack" style={{ gap: '4px' }}><span style={{ fontSize: '12px' }}>Port</span><input type="number" class="ty-input" value={asNumber(draft.server_port, 0) || ''} onInput={(e) => patch({ server_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })} /></label>
              </div>
              {action === 'openvpn' && (
                <textarea class="ty-input mono" rows={4} value={asString(draft.openvpn_config)} placeholder="client&#10;dev tun&#10;remote ..." onInput={(e) => patch({ openvpn_config: (e.currentTarget as HTMLTextAreaElement).value })} />
              )}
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

              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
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
                  <span style={{ fontSize: '12px' }}>split_pos</span>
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
                  <span style={{ fontSize: '12px' }}>desync_wsize</span>
                  <input type="number" min={0} class="ty-input" value={asNumber(draft.desync_wsize, 0) || ''} onInput={(e) => patch({ desync_wsize: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                </label>
                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>desync_opts</span>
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
                  label="tlsrec_first"
                  onChange={(next) => patch({ desync_tlsrec_first: next })}
                />
                <Switch
                  checked={asBool(draft.desync_syndata, false)}
                  label="syndata"
                  onChange={(next) => patch({ desync_syndata: next })}
                />
                <Switch
                  checked={asBool(draft.desync_ipfrag, false)}
                  label="ipfrag"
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
                    <span style={{ fontSize: '12px' }}>udp_fake_payload (HEX)</span>
                    <input type="text" class="ty-input mono" value={asString(draft.desync_udp_fake_payload)} onInput={(e) => patch({ desync_udp_fake_payload: (e.currentTarget as HTMLInputElement).value })} />
                  </label>
                  <label class="ty-stack" style={{ gap: '4px' }}>
                    <span style={{ fontSize: '12px' }}>udp_out_range</span>
                    <input type="text" class="ty-input mono" value={asString(draft.desync_udp_out_range)} placeholder="a1-4" onInput={(e) => patch({ desync_udp_out_range: (e.currentTarget as HTMLInputElement).value })} />
                  </label>
                  <Switch checked={asBool(draft.desync_udp_keep_socket, false)} label="udp_keep_socket" onChange={(next) => patch({ desync_udp_keep_socket: next })} />
                </div>
              )}

              <ClientHelloPreview
                mode={asString(draft.desync_mode, 'fake_split')}
                splitPos={asString(draft.desync_split_pos, 'midsld')}
                seqovl={asNumber(draft.desync_seqovl, 0)}
                tlsrecFirst={asBool(draft.desync_tlsrec_first, false)}
              />
            </div>
          )}

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Политика при сбое (fail_policy)', 'Fail policy')}</span>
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
              <span style={{ fontSize: '12px' }}>packet_encoding</span>
              <Select
                value={asString(draft.packet_encoding)}
                onChange={(val) => patch({ packet_encoding: val })}
                options={[{ value: '', label: tr('Авто', 'Auto') }, { value: 'packetaddr', label: 'packetaddr' }, { value: 'xudp', label: 'xudp' }]}
              />
            </label>
          </div>
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: '12px' }}>
            <Switch checked={asBool(draft.sort_by_latency, false)} label="sort_by_latency" onChange={(next) => patch({ sort_by_latency: next })} />
            <Switch checked={asBool(draft.resolve_real_ip_for_routing, false)} label="resolve_real_ip_for_routing" onChange={(next) => patch({ resolve_real_ip_for_routing: next })} />
          </div>
          {Boolean(asString(draft.fail_policy)) && (
            <div class="ty-device-card" data-section-fail-policy-tuning>
              <strong style={{ fontSize: '12.5px' }}>{tr('Тонкая настройка политики при сбое', 'Fail policy tuning')}</strong>
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: '8px' }}>
                {(['fail_policy_timeout', 'fail_policy_threshold', 'fail_policy_recover_threshold', 'fail_policy_cooldown', 'fail_policy_check_interval', 'fail_policy_recover_interval'] as const).map((k) => (
                  <label key={k} class="ty-stack" style={{ gap: '4px' }}>
                    <span class="mono" style={{ fontSize: '11px' }}>{k}</span>
                    <input type="number" min={0} class="ty-input ty-tabnum" value={asNumber(draft[k], 0) || ''} onInput={(e) => patch({ [k]: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                  </label>
                ))}
                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span class="mono" style={{ fontSize: '11px' }}>fail_policy_expected_status</span>
                  <input type="text" class="ty-input mono" placeholder="200,204" value={asString(draft.fail_policy_expected_status)} onInput={(e) => patch({ fail_policy_expected_status: (e.currentTarget as HTMLInputElement).value })} />
                </label>
              </div>
              <DynamicList values={parseStringList(draft.fail_policy_urls)} placeholder="https://www.gstatic.com/generate_204" onChange={(next) => patch({ fail_policy_urls: next })} />
              <Switch checked={asBool(draft.fail_policy_check_direct, false)} label="fail_policy_check_direct" onChange={(next) => patch({ fail_policy_check_direct: next })} />
            </div>
          )}
        </div>
      )}

      {tab === 'conditions' && (
        <div class="ty-stack">
          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Привязанные условия (condition_refs)', 'Linked conditions (condition_refs)')}
            </span>
            <SearchableMultiSelect
              values={parseStringList(draft.condition_refs)}
              choices={conditionChoices}
              showChips
              placeholder={tr('Выберите условия…', 'Select conditions…')}
              onChange={(next) => patch({ condition_refs: next })}
            />
          </div>

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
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

          {(['domains', 'ports'] as const).map((k) => (
            <div key={k} class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{k}</span>
              <DynamicList
                values={parseStringList(draft[k])}
                placeholder={k === 'domains' ? 'example.com' : '27015-27050'}
                onChange={(next) => patch({ [k]: next })}
              />
            </div>
          ))}

          <div class="ty-stack" style={{ gap: '6px' }}>
            <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>community_lists</span>
              <Switch checked={asBool(draft.community_subnets, true)} label="community_subnets" onChange={(next) => patch({ community_subnets: next })} />
            </div>
            <CommunityListPicker values={parseStringList(draft.community_lists)} onChange={(next) => patch({ community_lists: next })} />
          </div>

          <div style={{ display: 'flex', gap: '14px', flexWrap: 'wrap' }}>
            <Switch checked={asBool(draft.global_rules, false)} label="global_rules" onChange={(next) => patch({ global_rules: next })} />
            <Switch checked={asBool(draft.match_all, false)} label="match_all" onChange={(next) => patch({ match_all: next })} />
            <Switch checked={asBool(draft.use_inline_ruleset, false)} label="use_inline_ruleset" onChange={(next) => patch({ use_inline_ruleset: next })} />
          </div>

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}><span style={{ fontSize: '12px' }}>routed_dns_type</span><Select value={asString(draft.routed_dns_type, 'udp')} onChange={(val) => patch({ routed_dns_type: val })} options={[{ value: 'udp', label: 'UDP' }, { value: 'dot', label: 'DoT' }, { value: 'doh', label: 'DoH' }, { value: 'doq', label: 'DoQ' }]} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span style={{ fontSize: '12px' }}>routed_dns_server</span><input type="text" class="ty-input mono" value={asString(draft.routed_dns_server)} onInput={(e) => patch({ routed_dns_server: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span style={{ fontSize: '12px' }}>geoip_mode</span><Select value={asString(draft.geoip_mode, 'include')} onChange={(val) => patch({ geoip_mode: val })} options={[{ value: 'include', label: 'include' }, { value: 'exclude', label: 'exclude' }]} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span style={{ fontSize: '12px' }}>geoip_country</span><input type="text" class="ty-input mono" value={parseStringList(draft.geoip_country).join(', ')} onInput={(e) => patch({ geoip_country: parseStringList((e.currentTarget as HTMLInputElement).value) })} /></label>
            {(['user_domains', 'excluded_domains', 'rule_set', 'domain_ip_lists', 'ip_cidr', 'source_ip_cidr', 'fully_routed_ips', 'excluded_ips', 'exclude_subnets', 'dscp', 'protocol', 'excluded_protocol', 'source_inbounds', 'server_domain_rules', 'anycast_ip_overrides', 'source_hostnames', 'source_policies', 'clash_modes'] as const).map((k) => (
              <label key={k} class="ty-stack" style={{ gap: '4px' }}>
                <span class="mono" style={{ fontSize: '11px' }}>{k}</span>
                <input type="text" class="ty-input mono" value={parseStringList(draft[k]).join(', ')} onInput={(e) => patch({ [k]: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
              </label>
            ))}
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>override_address</span><input type="text" class="ty-input mono" value={asString(draft.override_address)} onInput={(e) => patch({ override_address: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>override_port</span><input type="text" class="ty-input mono" value={asString(draft.override_port)} onInput={(e) => patch({ override_port: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>udp_timeout</span><input type="text" class="ty-input mono" value={asString(draft.udp_timeout)} onInput={(e) => patch({ udp_timeout: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>default_interface_address</span><input type="text" class="ty-input mono" value={asString(draft.default_interface_address)} onInput={(e) => patch({ default_interface_address: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>interface_address</span><input type="text" class="ty-input mono" value={asString(draft.interface_address)} onInput={(e) => patch({ interface_address: (e.currentTarget as HTMLInputElement).value })} /></label>
          </div>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span class="mono" style={{ fontSize: '11px' }}>mode_overrides_json</span>
            <textarea class="ty-input mono" rows={2} data-field="mode_overrides_json" value={asString(draft.mode_overrides_json)} onInput={(e) => patch({ mode_overrides_json: (e.currentTarget as HTMLTextAreaElement).value })} />
          </label>
        </div>
      )}

      {tab === 'servers' && (
        <div class="ty-stack">
          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Источники узлов и подписки (outbound_source_refs)', 'Outbound sources (outbound_source_refs)')}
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
              {tr('Балансировщики (balancer_refs)', 'Balancers (balancer_refs)')}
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
              {tr('Группы узлов (outbound_group_refs)', 'Outbound groups (outbound_group_refs)')}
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
              {tr('Уровни приоритета (outbound_group_levels)', 'Priority levels (outbound_group_levels)')}
            </span>
            <DynamicList
              values={parseStringList(draft.outbound_group_levels)}
              placeholder="lvl1:src_sub_1"
              onChange={(next) => patch({ outbound_group_levels: next })}
            />
          </div>

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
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
          <Switch checked={asBool(draft.override_priority_levels, false)} label="override_priority_levels" onChange={(next) => patch({ override_priority_levels: next })} />
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span class="mono" style={{ fontSize: '11px' }}>section_filter_mode</span>
              <Select value={asString(draft.section_filter_mode, 'all')} onChange={(val) => patch({ section_filter_mode: val })} options={[{ value: 'all', label: 'all' }, { value: 'include', label: 'include' }, { value: 'exclude', label: 'exclude' }, { value: 'mixed', label: 'mixed' }]} />
            </label>
            {(['section_include_prefixes', 'section_exclude_prefixes', 'section_include_countries', 'section_exclude_countries', 'selector_amnezia_configs', 'interfaces', 'outbound_jsons'] as const).map((k) => (
              <label key={k} class="ty-stack" style={{ gap: '4px' }}>
                <span class="mono" style={{ fontSize: '11px' }}>{k}</span>
                <input type="text" class="ty-input mono" value={parseStringList(draft[k]).join(', ')} onInput={(e) => patch({ [k]: parseStringList((e.currentTarget as HTMLInputElement).value) })} />
              </label>
            ))}
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>section_include_regex</span><input type="text" class="ty-input mono" value={asString(draft.section_include_regex)} onInput={(e) => patch({ section_include_regex: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>section_exclude_regex</span><input type="text" class="ty-input mono" value={asString(draft.section_exclude_regex)} onInput={(e) => patch({ section_exclude_regex: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>priority_group</span><input type="text" class="ty-input mono" value={asString(draft.priority_group)} onInput={(e) => patch({ priority_group: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>subscription_url</span><input type="text" class="ty-input mono" value={asString(draft.subscription_url)} onInput={(e) => patch({ subscription_url: (e.currentTarget as HTMLInputElement).value })} /></label>
          </div>
        </div>
      )}

      {tab === 'awg_manual' && (
        <div class="ty-stack">
          <div class="ty-device-card" data-section-awg-manual>
            <strong>AmneziaWG 2.0 / 3.0 / 3.1</strong>
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: '8px' }}>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px' }}>awg_version</span>
                <Select value={asString(draft.awg_version, '2.0')} onChange={(val) => patch({ awg_version: val })} options={[{ value: '2.0', label: '2.0' }, { value: '3.0', label: '3.0' }, { value: '3.1', label: '3.1' }]} />
              </label>
              {(['awg_local_address', 'awg_server_address', 'awg_private_key', 'awg_peer_public_key', 'awg_preshared_key'] as const).map((k) => (
                <label key={k} class="ty-stack" style={{ gap: '4px' }}>
                  <span class="mono" style={{ fontSize: '11px' }}>{k}</span>
                  <input type="text" class="ty-input mono" value={asString(draft[k])} onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })} />
                </label>
              ))}
              {(['awg_server_port', 'awg_mtu', 'awg_keepalive', 'awg_jc', 'awg_jmin', 'awg_jmax', 'awg_s1', 'awg_s2', 'awg_s3', 'awg_s4'] as const).map((k) => (
                <label key={k} class="ty-stack" style={{ gap: '4px' }}>
                  <span class="mono" style={{ fontSize: '11px' }}>{k}</span>
                  <input type="number" class="ty-input ty-tabnum" value={asNumber(draft[k], 0) || ''} onInput={(e) => patch({ [k]: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                </label>
              ))}
              {(['awg_h1', 'awg_h2', 'awg_h3', 'awg_h4', 'awg_i1', 'awg_i2', 'awg_i3', 'awg_i4', 'awg_i5'] as const).map((k) => (
                <label key={k} class="ty-stack" style={{ gap: '4px' }}>
                  <span class="mono" style={{ fontSize: '11px' }}>{k}</span>
                  <input type="text" class="ty-input mono" value={asString(draft[k])} onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })} />
                </label>
              ))}
            </div>
            <div style={{ display: 'flex', gap: '14px', flexWrap: 'wrap' }}>
              <Switch checked={asBool(draft.awg_random_trailers, false)} label="awg_random_trailers" onChange={(next) => patch({ awg_random_trailers: next })} />
              <Switch checked={asBool(draft.awg_disable_cookies, false)} label="awg_disable_cookies" onChange={(next) => patch({ awg_disable_cookies: next })} />
            </div>
          </div>

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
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
              label="mixed_proxy_auth_enabled"
              onChange={(next) => patch({ mixed_proxy_auth_enabled: next })}
            />
          </div>
          {asBool(draft.mixed_proxy_auth_enabled, false) && (
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))', gap: '8px' }}>
              <input type="text" class="ty-input" placeholder="Username" value={asString(draft.mixed_proxy_username)} onInput={(e) => patch({ mixed_proxy_username: (e.currentTarget as HTMLInputElement).value })} />
              <input type="password" class="ty-input" placeholder="Password" value={asString(draft.mixed_proxy_password)} onInput={(e) => patch({ mixed_proxy_password: (e.currentTarget as HTMLInputElement).value })} />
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

          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Записи hosts (по одной на строку)', 'Hosts entries (one per line)')}
            </span>
            <textarea
              class="ty-input"
              rows={3}
              value={asString(draft.dns_hosts)}
              placeholder="1.2.3.4 example.com"
              onInput={(e) => patch({ dns_hosts: (e.currentTarget as HTMLTextAreaElement).value })}
            />
          </label>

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
