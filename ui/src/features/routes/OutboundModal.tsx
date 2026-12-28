import { useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { DynamicList } from '../../components/DynamicList';
import { FormRow, SwitchRow } from '../../components/FormRow';
import { IconSparkles } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { Select } from '../../components/Select';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import { AmneziaPremiumPanel } from './AmneziaPremiumPanel';
import { ClientHelloPreview } from './ClientHelloPreview';
import {
  entityId,
  getDesyncFoolingOptions,
  getDesyncModes,
  getDesyncPresets,
  getSourceTypeChoices,
  makeId,
  normalizeSourceType,
  parseLineList,
  parseStringList,
} from './types';

export interface OutboundModalProps {
  initial?: JsonRecord | null;
  onClose: () => void;
  onSaved: () => void;
}

const DIRECT_PROTOCOLS = new Set([
  'vless',
  'trojan',
  'vmess',
  'shadowsocks',
  'hysteria2',
  'tuic',
  'anytls',
  'naive',
  'mieru',
  'snell',
  'shadowtls',
  'trusttunnel',
  'tewfai',
]);

const DROPPED_KEYS = [
  'awg_server_address',
  'awg_server_port',
  'awg_local_address',
  'awg_private_key',
  'awg_peer_public_key',
  'awg_preshared_key',
  'awg_mtu',
  'awg_reserved',
  'openvpn_server',
  'openvpn_server_port',
  'openvpn_username',
  'openvpn_password',
  'warp_flow_uri',
  'tewfai_pqc_enabled',
  'tewfai_handover_enabled',
  'tewfai_fec_enabled',
  'desync_fake_ttl',
  'bypass_method',
  'preferred_server',
  'csqtt_vk_endpoint',
] as const;

const CLAMP_16_KEYS = [
  'server_port',
  'wg_mtu',
  'warp_mtu',
  'warp_server_port',
  'openvpn_mtu',
  'tor_socks_port',
  'masque_mtu',
  'csqtt_server_port',
  'csqtt_raw_port',
  'csqtt_wg_port',
  'csqtt_local_port',
  'csqtt_workers',
  'csqtt_mtu',
  'desync_seqovl',
  'desync_wsize',
  'desync_udplen',
] as const;

/* @tachyon-full-only:start */
type WarpAutoPanelComp = typeof import('../wizard/WarpAutoWizardPanel').WarpAutoWizardPanel;

function LazyWarpAutoSlotsPanel(props: { sourceId: string }) {
  const [Comp, setComp] = useState<WarpAutoPanelComp | null>(null);
  useEffect(() => {
    let alive = true;
    import('../wizard/WarpAutoWizardPanel')
      .then((m) => {
        if (alive) setComp(() => m.WarpAutoWizardPanel);
      })
      .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, []);
  if (!Comp) return null;
  return (
    <Comp
      sourceId={props.sourceId}
      draft={{
        step: 2,
        selectedQuickPresetId: '',
        quickInputText: '',
        method: 'warp_auto',
        connName: '',
        subUrl: '',
        proxyLinksText: '',
        amneziaText: '',
        amneziaPremiumKey: '',
        amneziaPremiumEndpoint: '',
        amneziaPremiumPublicKey: '',
        amneziaPremiumProtocol: 'auto',
        amneziaPremiumCountries: [],
        amneziaPremiumMeta: null,
        warpPrivateKey: '',
        warpPeerPublicKey: '',
        warpLocalAddress: '',
        warpIpv6: '',
        warpServer: '',
        warpServerPort: '2408',
        warpReserved: '',
        warpMtu: 1280,
        warpDeviceId: '',
        warpAwgVersion: '2.0',
        warpAwgOptions: {},
        warpAutoProtocol: 'auto',
        warpAutoCount: 3,
        warpAutoServices: [],
        warpAutoMatchMode: 'all',
        fptnToken: '',
        fptnSni: '',
        fptnBypassMethod: 'obfuscation',
        fptnPreferredServer: '',
        desyncPreset: 'auto',
        desyncFakeSni: '',
        desyncMode: 'fake_split',
        desyncFooling: '',
        desyncQuicFake: true,
        customProto: 'anytls',
        customServer: '',
        customPort: '443',
        customUsername: '',
        customPassword: '',
        customSni: '',
        customInterfaceName: '',
        customJson: '',
        customMasqueUri: '',
        customOpenconnectProtocol: 'anyconnect',
        customOpenvpnConfig: '',
        targetMode: 'pool_only',
        targetExistingSection: '',
        appendListsToExisting: false,
        newSectionName: '',
        selectedLists: [],
        customDomainsText: '',
        enableAutoUrlTest: false,
        enableDirectBypass: false,
        directBypassLists: [],
        enableAdBlockSection: false,
        globalDnsPreset: 'keep',
        autotuneDnsType: '',
        autotuneDnsServers: [],
        autotuneDnsBootstrap: [],
        customGlobalDnsType: 'doh',
        customGlobalDnsServer: '',
        enableDnsDetour: false,
        ipv6Mode: 'auto',
      }}
      onPatch={() => undefined}
    />
  );
}
/* @tachyon-full-only:end */

export function OutboundModal({ initial, onClose, onSaved }: OutboundModalProps) {
  const isNew = !initial || !entityId(initial);
  const [modalTab, setModalTab] = useState<'general' | 'advanced'>('general');
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [warpBusy, setWarpBusy] = useState(false);
  const [fptnBusy, setFptnBusy] = useState(false);
  const [fptnServers, setFptnServers] = useState<Array<{ name: string; host: string; port: number }>>([]);

  const [draft, setDraft] = useState<JsonRecord>(() => {
    const base: JsonRecord = initial ? { ...initial } : {};
    const st = normalizeSourceType(base.source_type);
    const out: JsonRecord = { ...base };
    for (const k of [
      'name', 'subscription_update_interval', 'user_agent', 'hwid', 'node_prefix', 'amnezia_conf_text',
      'amnezia_premium_key', 'amnezia_premium_endpoint', 'amnezia_premium_public_key', 'amnezia_premium_protocol',
      'wg_endpoint', 'wg_local_address', 'wg_private_key', 'wg_peer_public_key', 'wg_preshared_key', 'awg_keepalive', 'awg_version',
      'awg_h1', 'awg_h2', 'awg_h3', 'awg_h4', 'awg_i1', 'awg_i2', 'awg_i3', 'awg_i4', 'awg_i5',
      'awg_j1', 'awg_j2', 'awg_j3', 'awg_header_protection_key',
      'warp_reserved', 'warp_fake_packets', 'warp_fake_packets_size', 'warp_fake_packets_delay', 'warp_fake_packets_mode',
      'node_prefix_bg', 'node_prefix_color', 'subscription_update_jitter', 'download_via_proxy_section',
      'device_os', 'ver_os', 'device_model', 'device_locale', 'app_version', 'accept_language',
      'urltest_idle_timeout', 'tls_fingerprint', 'tls_fragment_mode', 'tcp_fragment_length', 'tcp_fragment_delay',
      'outbound_detour_section', 'bind_interface', 'domain_resolver_dns_type', 'domain_resolver_dns_server',
      'desync_udp_fake_payload', 'desync_udp_out_range', 'desync_opts',
      'openvpn_proto', 'openvpn_cipher', 'openvpn_auth', 'openvpn_ca', 'openvpn_cert', 'openvpn_key',
      'openvpn_tls_auth', 'openvpn_tls_crypt', 'openvpn_key_direction', 'openvpn_config',
      'warp_device_id', 'warp_private_key', 'warp_peer_public_key', 'warp_server', 'warp_local_address',
      'fptn_access_token', 'fptn_sni', 'fptn_preferred_server',
      'server', 'username', 'password', 'uuid', 'method', 'flow', 'transport', 'transport_path', 'transport_host',
      'sni', 'reality_public_key', 'reality_short_id', 'openconnect_protocol', 'openconnect_authgroup', 'openconnect_servercert',
      'masque_uri', 'masque_sni', 'csqtt_server', 'csqtt_password', 'csqtt_mode', 'csqtt_obfs', 'csqtt_uri',
      'csqtt_turn_transport', 'csqtt_turn_username', 'csqtt_turn_password', 'csqtt_vk_auth_mode', 'csqtt_vk_cookie',
      'csqtt_device_id', 'csqtt_wg_private_key', 'csqtt_wg_peer_public_key', 'csqtt_wg_address',
      'tailscale_auth_key', 'tailscale_control_url', 'tailscale_hostname', 'tailscale_use_exit_node',
      'mtproto_ws_path', 'mtproto_ws_fallback', 'mtproto_ws_dc_ips', 'mtproto_transport',
      'desync_preset', 'desync_mode', 'desync_fooling', 'desync_split_pos', 'desync_fake_sni', 'interface_name', 'custom_json',
    ]) out[k] = asString(base[k], '');
    for (const k of [
      'awg_jc', 'awg_jmin', 'awg_jmax', 'awg_s1', 'awg_s2', 'awg_s3', 'awg_s4', 'awg_itime',
      'desync_repeats', 'desync_split_delay_ms', 'desync_seqovl', 'desync_wsize', 'desync_udplen',
      'desync_udp_repeats', 'desync_udp_fake_ttl', 'openvpn_mtu', 'warp_server_port', 'masque_mtu',
      'csqtt_server_port', 'csqtt_workers', 'csqtt_mtu',
    ]) out[k] = asNumber(base[k], 0);
    for (const k of [
      'subscription_insecure', 'prefix_nodes', 'awg_random_trailers', 'awg_disable_cookies',
      'download_via_proxy_enabled', 'custom_device_headers', 'include_urltest_groups', 'hide_urltest_group_outbounds',
      'hide_detour_outbounds', 'tls_insecure', 'outbound_detour_enabled', 'hidden', 'vpn_disable_default_resolvers',
      'domain_resolver_enabled', 'desync_tlsrec_first', 'desync_syndata', 'desync_ipfrag', 'insecure',
      'openconnect_no_dtls', 'openconnect_hip_report', 'csqtt_chunk1', 'mtproto_telegram_ws', 'desync_auto_tune',
    ]) out[k] = asBool(base[k], false);
    for (const k of [
      'subscription_urls', 'proxy_links', 'merged_subscription_ids', 'subscription_filter_include_keywords',
      'subscription_filter_exclude_keywords', 'include_protocols', 'exclude_protocols', 'vpn_dns_domains',
      'outbound_jsons', 'server_interfaces', 'csqtt_turn_urls', 'csqtt_vk_client_ids', 'tor_bridges',
    ]) out[k] = parseStringList(base[k]);
    return {
      ...out,
      id: entityId(base) || makeId('src'),
      enabled: base.enabled === undefined ? true : asBool(base.enabled, true),
      source_type: st,
      subscription_update_interval: asString(base.subscription_update_interval, '24h'),
      subscription_update_enabled: base.subscription_update_enabled === undefined ? true : asBool(base.subscription_update_enabled, true),
      auto_user_agent: base.auto_user_agent === undefined ? true : asBool(base.auto_user_agent, true),
      auto_hwid: base.auto_hwid === undefined ? true : asBool(base.auto_hwid, true),
      show_dashboard_metadata: base.show_dashboard_metadata === undefined ? true : asBool(base.show_dashboard_metadata, true),
      desync_udp_fake: base.desync_udp_fake === undefined ? true : asBool(base.desync_udp_fake, true),
      desync_udp_keep_socket: base.desync_udp_keep_socket === true || base.desync_udp_keep_socket === '1' ? '1' : '',
      desync_ttl: asNumber(base.desync_ttl ?? base.desync_fake_ttl, 0),
      desync_preset: asString(base.desync_preset, 'auto'),
      desync_mode: asString(base.desync_mode, 'fake_split'),
      desync_split_pos: asString(base.desync_split_pos, 'midsld'),
      wg_mtu: asNumber(base.wg_mtu, 1280),
      warp_mtu: asNumber(base.warp_mtu, 1280),
      wg_reserved: asString(base.wg_reserved ?? base.awg_reserved, ''),
      awg_keepalive: asString(base.awg_keepalive, '25'),
      awg_version: asString(base.awg_version, '2.0'),
      node_prefix_bg: asString(base.node_prefix_bg, '#2563eb'),
      node_prefix_color: asString(base.node_prefix_color, '#ffffff'),
      domain_resolver_dns_type: asString(base.domain_resolver_dns_type, 'udp'),
      openvpn_proto: asString(base.openvpn_proto, 'udp'),
      openconnect_protocol: asString(base.openconnect_protocol, 'anyconnect'),
      transport: asString(base.transport, 'tcp'),
      server_port: asNumber(base.server_port, 443),
      tor_socks_port: asNumber(base.tor_socks_port, 9050),
      amnezia_premium_protocol: asString(base.amnezia_premium_protocol, 'auto'),
      amnezia_premium_countries: parseStringList(base.amnezia_premium_countries).slice(0, 3),
      amnezia_premium_meta: base.amnezia_premium_meta ?? null,
      amnezia_configs: Array.isArray(base.amnezia_configs)
        ? base.amnezia_configs.map((v) => String(v ?? '').trim()).filter(Boolean)
        : parseLineList(asString(base.amnezia_configs, '')),
      masque_configs: Array.isArray(base.masque_configs)
        ? base.masque_configs.map((v) => String(v ?? '').trim()).filter(Boolean)
        : parseLineList(asString(base.masque_configs, '')),
      /* @tachyon-full-only:start */
      warp_auto_resource_tier: asString(base.warp_auto_resource_tier, ''),
      warp_auto_scanner: asString(base.warp_auto_scanner, ''),
      warp_auto_conservative: asBool(base.warp_auto_conservative, false),
      warp_auto_include_colos: parseStringList(base.warp_auto_include_colos),
      warp_auto_exclude_colos: parseStringList(base.warp_auto_exclude_colos),
      warp_auto_include_colo_countries: parseStringList(base.warp_auto_include_colo_countries),
      warp_auto_exclude_colo_countries: parseStringList(base.warp_auto_exclude_colo_countries),
      warp_auto_include_exit_countries: parseStringList(base.warp_auto_include_exit_countries),
      warp_auto_exclude_exit_countries: parseStringList(base.warp_auto_exclude_exit_countries),
      warp_auto_min_data_kb: asNumber(base.warp_auto_min_data_kb, 0),
      warp_auto_sni: asString(base.warp_auto_sni, ''),
      warp_auto_custom_targets: parseStringList(base.warp_auto_custom_targets),
      warp_auto_protocol: asString(base.warp_auto_protocol, 'auto'),
      warp_auto_count: asNumber(base.warp_auto_count, 3),
      warp_auto_interval_mins: asNumber(base.warp_auto_interval_mins, 60),
      warp_auto_services: parseStringList(base.warp_auto_services),
      warp_auto_match_mode: asString(base.warp_auto_match_mode, 'and').toLowerCase() === 'any' ? 'any' : 'and',
      warp_auto_check_youtube: asBool(base.warp_auto_check_youtube, false),
      warp_auto_check_discord: asBool(base.warp_auto_check_discord, false),
      warp_auto_check_telegram: asBool(base.warp_auto_check_telegram, false),
      warp_auto_replace_degraded: asBool(base.warp_auto_replace_degraded, false),
      warp_auto_check_custom_url: asString(base.warp_auto_check_custom_url, ''),
      /* @tachyon-full-only:end */
    };
  });

  const patch = (partial: JsonRecord) => setDraft((prev) => ({ ...prev, ...partial }));
  const sourceType = normalizeSourceType(draft.source_type);
  const isSub = sourceType === 'subscription';
  const showTlsOpts = isSub || sourceType === 'proxy_links' || DIRECT_PROTOCOLS.has(sourceType);
  const awgVersion = asString(draft.awg_version, '2.0');

  const rowTxt = (k: string, lbl: string, ph?: string, cls = '', type = 'text', df?: string) => (
    <FormRow key={k} label={lbl}>
      <input
        type={type}
        class={`ty-input${cls ? ` ${cls}` : ''}`}
        data-field={df}
        autoComplete="off"
        placeholder={ph}
        value={asString(draft[k])}
        onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })}
      />
    </FormRow>
  );
  const rowNum = (k: string, lbl: string, max?: number, df?: string) => (
    <FormRow key={k} label={lbl}>
      <input
        type="number"
        min={0}
        max={max}
        class="ty-input ty-tabnum"
        data-field={df}
        value={asNumber(draft[k], 0) || ''}
        onInput={(e) => {
          const v = Math.max(0, Math.floor(Number((e.currentTarget as HTMLInputElement).value) || 0));
          patch({ [k]: max ? Math.min(max, v) : v });
        }}
      />
    </FormRow>
  );
  const rowLst = (k: string, lbl: string, ph?: string) => (
    <FormRow key={k} label={lbl}>
      <input
        type="text"
        class="ty-input mono"
        placeholder={ph}
        value={parseStringList(draft[k]).join(', ')}
        onInput={(e) => patch({ [k]: parseStringList((e.currentTarget as HTMLInputElement).value) })}
      />
    </FormRow>
  );
  const rowArea = (k: string, lbl: string, rows = 3, ph?: string) => (
    <FormRow key={k} label={lbl}>
      <textarea
        class="ty-input mono"
        rows={rows}
        placeholder={ph}
        value={asString(draft[k])}
        onInput={(e) => patch({ [k]: (e.currentTarget as HTMLTextAreaElement).value })}
      />
    </FormRow>
  );
  const rowSw = (k: string, lbl: string, def = false) => (
    <SwitchRow key={k} label={lbl} checked={asBool(draft[k], def)} onChange={(n) => patch({ [k]: n })} />
  );

  const handleWarpRegister = async () => {
    setWarpBusy(true);
    setError('');
    try {
      const resp = await endpoints.sources.warpRegister();
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Ошибка регистрации WARP', 'WARP registration failed')));
        return;
      }
      patch({
        warp_device_id: asString(resp.device_id || resp.warp_device_id || draft.warp_device_id),
        warp_private_key: asString(resp.private_key || resp.warp_private_key || draft.warp_private_key),
        warp_peer_public_key: asString(resp.peer_public_key || resp.warp_peer_public_key || draft.warp_peer_public_key),
        warp_local_address: asString(resp.local_address || resp.warp_local_address || draft.warp_local_address),
        warp_server: asString(resp.server || resp.warp_server || draft.warp_server),
        warp_server_port: asNumber(resp.server_port || resp.warp_server_port, 2408),
      });
      showToast(tr('Аккаунт WARP зарегистрирован', 'WARP account registered'), 'success');
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setWarpBusy(false);
    }
  };

  const handleDecodeFptn = async () => {
    const token = asString(draft.fptn_access_token).trim();
    if (!token) {
      setError(tr('Введите токен fptn://', 'Enter an fptn:// token'));
      return;
    }
    setFptnBusy(true);
    setError('');
    try {
      const resp = await endpoints.sources.fptnDecode(token);
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Не удалось декодировать токен FPTN', 'Failed to decode FPTN token')));
        return;
      }
      const rawServers = Array.isArray(resp.servers) ? resp.servers : [];
      const parsed = rawServers
        .filter((item): item is JsonRecord => Boolean(item) && typeof item === 'object')
        .map((item, idx) => ({
          name: asString(item.name || item.host, `FPTN #${idx + 1}`),
          host: asString(item.host),
          port: asNumber(item.port, 443),
        }));
      setFptnServers(parsed);
      showToast(tr(`Найдено серверов FPTN: ${parsed.length}`, `Decoded FPTN servers: ${parsed.length}`), 'success');
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setFptnBusy(false);
    }
  };

  const handleSave = async () => {
    const name = asString(draft.name).trim();
    if (!name) {
      setError(tr('Укажите название источника.', 'Source name is required.'));
      return;
    }
    setSaving(true);
    setError('');
    try {
      const clamp = (v: unknown, max: number) => Math.max(0, Math.min(max, Math.floor(Number(v) || 0)));
      const payload: JsonRecord = {
        ...draft,
        name,
        source_type: sourceType,
        awg_keepalive: String(draft.awg_keepalive ?? ''),
        anytls_min_idle_session: Math.max(0, Math.floor(Number(draft.anytls_min_idle_session) || 0)),
        naive_insecure_concurrency: Math.max(0, Math.floor(Number(draft.naive_insecure_concurrency) || 0)),
        custom_device_headers: asBool(draft.custom_device_headers, false),
        desync_udp_keep_socket: draft.desync_udp_keep_socket === '1' || draft.desync_udp_keep_socket === true ? '1' : '',
        amnezia_premium_countries: parseStringList(draft.amnezia_premium_countries).slice(0, 3),
      };
      for (const k of CLAMP_16_KEYS) payload[k] = clamp(draft[k], 65535);
      for (const k of ['desync_ttl', 'desync_repeats', 'desync_udp_repeats', 'desync_udp_fake_ttl'] as const) {
        payload[k] = clamp(draft[k], 255);
      }
      for (const dropped of DROPPED_KEYS) delete payload[dropped];
      if (payload.amnezia_premium_meta === null) delete payload.amnezia_premium_meta;
      const resp = await endpoints.sources.save(payload);
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Не удалось сохранить источник', 'Failed to save source')));
        return;
      }
      showToast(isNew ? tr('Источник создан', 'Source created') : tr('Источник сохранён', 'Source saved'), 'success');
      onSaved();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="ty-stack">
      <div class="ty-tabs" role="tablist">
        <button
          type="button"
          role="tab"
          aria-selected={modalTab === 'general'}
          class={`ty-tab${modalTab === 'general' ? ' is-active' : ''}`}
          data-outbound-tab="general"
          onClick={() => setModalTab('general')}
        >
          {tr('Настройки источника', 'Source Settings')}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={modalTab === 'advanced'}
          class={`ty-tab${modalTab === 'advanced' ? ' is-active' : ''}`}
          data-outbound-tab="advanced"
          onClick={() => setModalTab('advanced')}
        >
          {tr('Дополнительные настройки и параметры подписки', 'Advanced & Subscription Settings')}
        </button>
      </div>

      {error && (
        <div role="alert" class="badge badge-danger" style={{ whiteSpace: 'normal' }}>
          {error}
        </div>
      )}

      {modalTab === 'advanced' && (
        <div class="ty-schema-form" data-outbound-advanced-tab>
          {isSub && (
            <>
              {rowLst('merged_subscription_ids', tr('Объединяемые подписки', 'Merged subs'))}
              {rowSw('subscription_update_enabled', tr('Автообновление подписки', 'Auto-update sub'), true)}
              {rowTxt('subscription_update_jitter', tr('Разброс обновления', 'Update jitter'), '15m', 'mono')}
              {rowSw('auto_user_agent', tr('Автоматический User-Agent', 'Auto User-Agent'), true)}
              {!asBool(draft.auto_user_agent, true) && rowTxt('user_agent', 'User-Agent', 'sing-box')}
              <FormRow label={tr('Свой HWID (x-hwid)', 'Custom HWID (x-hwid)')}>
                <div class="ty-row" style={{ gap: '6px' }}>
                  <input type="text" class="ty-input mono" style={{ flex: 1 }} value={asString(draft.hwid)} onInput={(e) => patch({ hwid: (e.currentTarget as HTMLInputElement).value })} />
                  <button type="button" class="btn btn-sm" onClick={() => patch({ hwid: `tachyon-${Math.random().toString(16).slice(2, 10)}` })}>
                    {tr('Сгенерировать HWID', 'Generate HWID')}
                  </button>
                </div>
              </FormRow>
              {rowSw('custom_device_headers', tr('Свои заголовки устройства', 'Custom device headers'))}
              {asBool(draft.custom_device_headers, false) && (
                <>
                  {([
                    ['device_os', tr('ОС устройства', 'Device OS')],
                    ['ver_os', tr('Версия ОС', 'OS version')],
                    ['device_model', tr('Модель устройства', 'Device model')],
                    ['device_locale', tr('Локаль устройства', 'Device locale')],
                    ['app_version', tr('Версия клиента', 'App version')],
                    ['accept_language', 'Accept-Language'],
                  ] as const).map(([k, lbl]) => rowTxt(k, lbl, undefined, 'mono', 'text', k))}
                </>
              )}
              {rowSw('include_urltest_groups', tr('Группы URLTest из подписки', 'Import URLTest groups'))}
              {rowSw('hide_urltest_group_outbounds', tr('Скрыть узлы групп URLTest', 'Hide URLTest nodes'))}
              {rowSw('show_dashboard_metadata', tr('Метаданные на дашборде', 'Dashboard metadata'), true)}
              {rowSw('download_via_proxy_enabled', tr('Загружать через секцию', 'Download via section'))}
              {asBool(draft.download_via_proxy_enabled, false) &&
                rowTxt('download_via_proxy_section', tr('Секция загрузки', 'Download section'), undefined, 'mono')}
              {rowTxt('urltest_idle_timeout', tr('Таймаут простоя URLTest', 'URLTest idle timeout'), '30m', 'mono')}
              {rowLst('subscription_filter_include_keywords', tr('Ключевые слова (вкл)', 'Include keywords'))}
              {rowLst('subscription_filter_exclude_keywords', tr('Ключевые слова (искл)', 'Exclude keywords'))}
            </>
          )}
          {asBool(draft.prefix_nodes, false) && (
            <>
              <FormRow label={tr('Цвет фона префикса узлов', 'Node prefix background color')}>
                <input type="color" value={asString(draft.node_prefix_bg, '#2563eb')} onInput={(e) => patch({ node_prefix_bg: (e.currentTarget as HTMLInputElement).value })} />
              </FormRow>
              <FormRow label={tr('Цвет текста префикса узлов', 'Node prefix text color')}>
                <input type="color" value={asString(draft.node_prefix_color, '#ffffff')} onInput={(e) => patch({ node_prefix_color: (e.currentTarget as HTMLInputElement).value })} />
              </FormRow>
            </>
          )}
          {showTlsOpts && (
            <>
              {rowTxt('tls_fingerprint', tr('Отпечаток TLS (uTLS)', 'uTLS fingerprint'), 'chrome', 'mono')}
              {rowTxt('tls_fragment_mode', tr('Фрагментация TLS', 'TLS fragment'), undefined, 'mono')}
              {rowTxt('tcp_fragment_length', tr('Длина фрагмента TCP', 'TCP frag len'), undefined, 'mono')}
              {rowTxt('tcp_fragment_delay', tr('Задержка фрагмента TCP', 'TCP frag delay'), undefined, 'mono')}
              {rowSw('tls_insecure', tr('Пропускать проверку TLS', 'Allow insecure TLS'))}
            </>
          )}
          {rowLst('include_protocols', tr('Включить протоколы', 'Include protocols'))}
          {rowLst('exclude_protocols', tr('Исключить протоколы', 'Exclude protocols'))}
          {rowLst('server_interfaces', tr('Интерфейсы', 'Interfaces'))}
          {rowTxt('bind_interface', tr('Исходящий интерфейс', 'Bind interface'), undefined, 'mono')}
          {rowSw('hide_detour_outbounds', tr('Скрыть каскадные узлы', 'Hide cascade nodes'))}
          {rowSw('outbound_detour_enabled', tr('Каскадное подключение', 'Cascade connection'))}
          {asBool(draft.outbound_detour_enabled, false) &&
            rowTxt('outbound_detour_section', tr('Подключаться через', 'Connect via'), undefined, 'mono')}
          <FormRow label={tr('Проверка узлов', 'Node benchmark')}>
            <button
              type="button"
              class="btn btn-sm"
              onClick={() =>
                void endpoints.sources
                  .benchmark({ source_id: entityId(draft) })
                  .then(() => showToast(tr('Замер запущен', 'Benchmark started'), 'success'))
                  .catch(() => showToast(tr('Ошибка замера', 'Benchmark failed'), 'error'))
              }
            >
              {tr('Замерить узлы', 'Benchmark nodes')}
            </button>
          </FormRow>
          {/* @tachyon-full-only:start */}
          {sourceType === 'warp_auto' && (
            <FormRow label={tr('Свои IP / CIDR / host:port', 'Custom Endpoint IPs / CIDRs')}>
              <DynamicList
                values={parseStringList(draft.warp_auto_custom_targets)}
                placeholder="188.114.96.0/24:2408"
                onChange={(next) => patch({ warp_auto_custom_targets: next })}
              />
            </FormRow>
          )}
          {/* @tachyon-full-only:end */}
        </div>
      )}

      {modalTab === 'general' && (
        <div class="ty-schema-form">
          {rowSw('enabled', tr('Включить', 'Enable'), true)}
          {rowSw('hidden', tr('Скрыть на дашборде', 'Hide on Dashboard'))}
          {rowTxt('name', tr('Название источника', 'Source name'), tr('Например: Основная подписка', 'e.g. Primary subscription'), '', 'text', 'name')}
          <FormRow label={tr('Тип источника', 'Source type')}>
            <select
              class="ty-select"
              data-field="source_type"
              value={sourceType}
              onChange={(e) => patch({ source_type: (e.currentTarget as HTMLSelectElement).value })}
            >
              {getSourceTypeChoices().map((choice) => (
                <option key={choice.value} value={choice.value}>{choice.label}</option>
              ))}
            </select>
          </FormRow>
          {rowSw('prefix_nodes', tr('Добавлять префикс к узлам', 'Prefix node names'))}
          {asBool(draft.prefix_nodes, false) && rowTxt('node_prefix', tr('Префикс узлов', 'Node prefix'), '[EU]')}

          {sourceType === 'subscription' && (
            <>
              <FormRow label={tr('Ссылки подписок', 'Subscription URLs')}>
                <DynamicList values={parseStringList(draft.subscription_urls)} placeholder="https://example.com/sub" onChange={(next) => patch({ subscription_urls: next })} />
              </FormRow>
              {rowTxt('subscription_update_interval', tr('Интервал обновления', 'Update interval'))}
              {rowSw('subscription_insecure', tr('Пропускать проверку TLS', 'Allow insecure TLS'))}
              {rowSw('auto_hwid', tr('Автоматический HWID', 'Auto HWID'), true)}
            </>
          )}

          {sourceType === 'proxy_links' && (
            <FormRow label={tr('Ссылки прокси (по одной на строку)', 'Proxy links (one per line)')}>
              <textarea
                class="ty-input mono"
                rows={6}
                value={parseStringList(draft.proxy_links).join('\n')}
                placeholder="vless://...&#10;hysteria2://..."
                onInput={(e) => patch({ proxy_links: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })}
              />
            </FormRow>
          )}

          {sourceType === 'amnezia_premium' && (
            <div class="ty-form-row">
              <AmneziaPremiumPanel
                sourceId={entityId(draft)}
                isExisting={!isNew}
                apiKey={asString(draft.amnezia_premium_key)}
                endpoint={asString(draft.amnezia_premium_endpoint)}
                publicKey={asString(draft.amnezia_premium_public_key)}
                protocol={asString(draft.amnezia_premium_protocol, 'auto')}
                countries={parseStringList(draft.amnezia_premium_countries)}
                metaRaw={draft.amnezia_premium_meta}
                onApiKeyChange={(val) => patch({ amnezia_premium_key: val })}
                onEndpointChange={(val) => patch({ amnezia_premium_endpoint: val })}
                onPublicKeyChange={(val) => patch({ amnezia_premium_public_key: val })}
                onProtocolChange={(val) => patch({ amnezia_premium_protocol: val })}
                onCountriesChange={(next) => patch({ amnezia_premium_countries: next.slice(0, 3) })}
                onMetaUpdate={(meta) => patch({ amnezia_premium_meta: meta })}
                onSynced={onSaved}
              />
            </div>
          )}

          {sourceType === 'amnezia_config' && (
            <>
              <FormRow label={tr('Импорт файлов .conf', 'Import .conf files')}>
                <label class="btn btn-sm" style={{ cursor: 'pointer' }}>
                  {tr('Загрузить файлы .conf', 'Load .conf files')}
                  <input
                    type="file"
                    multiple
                    accept=".conf,.txt"
                    hidden
                    onChange={(e) => {
                      const inp = e.currentTarget as HTMLInputElement;
                      const files = Array.from(inp.files ?? []);
                      if (!files.length) return;
                      void Promise.all(files.map((f) => f.text())).then((texts) => {
                        const prev = Array.isArray(draft.amnezia_configs) ? (draft.amnezia_configs as string[]) : [];
                        patch({ amnezia_configs: [...prev, ...texts.filter((t) => t.trim())] });
                      });
                      inp.value = '';
                    }}
                  />
                </label>
              </FormRow>
              {rowArea('amnezia_conf_text', tr('Конфигурация AmneziaWG / WireGuard (.conf или vpn://)', 'AmneziaWG / WireGuard config (.conf or vpn://)'), 6)}
              <FormRow label={tr('Дополнительные конфиги AmneziaWG', 'Additional AmneziaWG configs')}>
                <DynamicList
                  values={Array.isArray(draft.amnezia_configs) ? (draft.amnezia_configs as string[]) : []}
                  placeholder="vpn://... / .conf"
                  onChange={(items) => patch({ amnezia_configs: items })}
                />
              </FormRow>
            </>
          )}

          {(sourceType === 'awg' || sourceType === 'wireguard') && (
            <div data-outbound-awg-block>
              <FormRow label={tr('Импорт / генерация', 'Import / generate')}>
                <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                  <label class="btn btn-sm" style={{ cursor: 'pointer' }}>
                    {tr('Загрузить .conf', 'Load .conf')}
                    <input
                      type="file"
                      accept=".conf,.txt"
                      hidden
                      onChange={(e) => {
                        const inp = e.currentTarget as HTMLInputElement;
                        const file = inp.files?.[0];
                        if (!file) return;
                        void file.text().then((t) => patch({ amnezia_conf_text: t }));
                        inp.value = '';
                      }}
                    />
                  </label>
                  <button type="button" class="btn btn-sm" disabled={warpBusy} onClick={() => void handleWarpRegister()}>
                    {tr('Сгенерировать WARP', 'Generate WARP')}
                  </button>
                </div>
              </FormRow>
              {rowTxt('wg_endpoint', tr('Адрес и порт сервера', 'Server endpoint'), '1.2.3.4:51820', 'mono', 'text', 'wg_endpoint')}
              {rowTxt('wg_local_address', tr('Локальный адрес туннеля', 'Tunnel local address'), '10.0.0.2/32', 'mono', 'text', 'wg_local_address')}
              {rowTxt('wg_private_key', tr('Приватный ключ', 'Private key'), undefined, 'mono', 'text', 'wg_private_key')}
              {rowTxt('wg_peer_public_key', tr('Публичный ключ пира', 'Peer public key'), undefined, 'mono', 'text', 'wg_peer_public_key')}
              {rowTxt('wg_preshared_key', tr('Общий ключ (PSK)', 'PSK'), undefined, 'mono')}
              {rowTxt('awg_keepalive', tr('Интервал Keepalive (сек)', 'Keepalive (s)'), '25', 'mono')}
              {rowTxt('wg_reserved', 'Reserved', undefined, 'mono')}
              {rowNum('wg_mtu', 'MTU', 65535)}
              {sourceType === 'awg' && (
                <>
                  <FormRow label={tr('Версия протокола AmneziaWG', 'AmneziaWG protocol version')}>
                    <Select
                      value={awgVersion}
                      onChange={(v) => patch({ awg_version: v })}
                      options={[
                        { value: '2.0', label: 'AmneziaWG 2.0' },
                        { value: '3.0', label: 'AmneziaWG 3.0' },
                        { value: '3.1', label: 'AmneziaWG 3.1' },
                      ]}
                    />
                  </FormRow>
                  {rowSw('awg_random_trailers', tr('Случайные завершающие байты', 'Random packet trailers'))}
                  {rowSw('awg_disable_cookies', tr('Отключить обработку Cookie-пакетов', 'Disable cookie replies'))}
                  {(['awg_jc', 'awg_jmin', 'awg_jmax', 'awg_s1', 'awg_s2', 'awg_s3', 'awg_s4'] as const).map((f) =>
                    rowNum(f, `AmneziaWG ${f.slice(4).toUpperCase()}`),
                  )}
                  {(['awg_h1', 'awg_h2', 'awg_h3', 'awg_h4', 'awg_i1', 'awg_i2', 'awg_i3', 'awg_i4', 'awg_i5'] as const).map((f) =>
                    rowTxt(f, `AmneziaWG ${f.slice(4).toUpperCase()}`, undefined, 'mono'),
                  )}
                  {(awgVersion === '3.0' || awgVersion === '3.1') && (
                    <>
                      {rowTxt('awg_j1', tr('Мусорный пакет J1', 'Junk packet J1'), undefined, 'mono')}
                      {rowTxt('awg_j2', tr('Мусорный пакет J2', 'Junk packet J2'), undefined, 'mono')}
                      {rowTxt('awg_j3', tr('Мусорный пакет J3', 'Junk packet J3'), undefined, 'mono')}
                      {rowNum('awg_itime', tr('Интервал I-пакетов (мс)', 'I-packet interval (ms)'), 65535)}
                      {rowTxt('awg_header_protection_key', tr('Ключ защиты заголовков', 'Header protection key'), undefined, 'mono')}
                    </>
                  )}
                </>
              )}
            </div>
          )}

          {sourceType === 'warp' && (
            <>
              <FormRow label={tr('Регистрация аккаунта', 'Account registration')}>
                <button type="button" class="btn btn-primary btn-sm" disabled={warpBusy} onClick={() => void handleWarpRegister()}>
                  <IconSparkles size={13} />
                  <span>{warpBusy ? tr('Регистрация…', 'Registering…') : tr('Зарегистрировать WARP в 1 клик', '1-click WARP registration')}</span>
                </button>
              </FormRow>
              {rowTxt('warp_device_id', 'Device ID')}
              {rowTxt('warp_server', tr('Сервер', 'Server'), 'engage.cloudflareclient.com')}
              {rowNum('warp_server_port', tr('Порт', 'Port'), 65535)}
              {rowTxt('warp_reserved', 'Reserved', undefined, 'mono')}
              {rowTxt('warp_fake_packets', tr('Подставные пакеты', 'Fake packets'), undefined, 'mono')}
              {rowTxt('warp_fake_packets_size', tr('Размер пакетов', 'Packet size'), undefined, 'mono')}
              {rowTxt('warp_fake_packets_delay', tr('Задержка пакетов', 'Packet delay'), undefined, 'mono')}
              {rowTxt('warp_fake_packets_mode', tr('Режим пакетов', 'Packet mode'), undefined, 'mono')}
              {rowNum('warp_mtu', 'MTU', 65535)}
            </>
          )}

          {/* @tachyon-full-only:start */}
          {sourceType === 'warp_auto' && (
            <>
              <FormRow label={tr('Протокол WARP Auto', 'WARP Auto protocol')}>
                <Select
                  value={asString(draft.warp_auto_protocol, 'auto')}
                  onChange={(val) => patch({ warp_auto_protocol: val })}
                  options={[
                    { value: 'auto', label: tr('Авто', 'Auto') },
                    { value: 'awg', label: 'AmneziaWG' },
                    { value: 'masque', label: 'MASQUE' },
                  ]}
                />
              </FormRow>
              {rowNum('warp_auto_count', tr('Количество слотов', 'Slot count'), 10)}
              <FormRow label={tr('Интервал проверки (мин)', 'Check interval (min)')} desc={tr('0 — вручную, либо 15–10080 мин', '0 = manual, or 15–10080 min')}>
                <input
                  type="number"
                  min={0}
                  max={10080}
                  class="ty-input ty-tabnum"
                  value={asNumber(draft.warp_auto_interval_mins, 60)}
                  onInput={(e) => {
                    const raw = (e.currentTarget as HTMLInputElement).value.trim();
                    if (raw === '') {
                      patch({ warp_auto_interval_mins: 0 });
                      return;
                    }
                    const n = Math.trunc(Number(raw));
                    if (Number.isFinite(n)) patch({ warp_auto_interval_mins: Math.max(0, Math.min(10080, n)) });
                  }}
                />
              </FormRow>
              <FormRow label={tr('Режим совпадения', 'Match mode')}>
                <Select
                  value={asString(draft.warp_auto_match_mode, 'and').toLowerCase() === 'any' ? 'any' : 'and'}
                  onChange={(val) => patch({ warp_auto_match_mode: val })}
                  options={[
                    { value: 'and', label: tr('Все сервисы', 'All services') },
                    { value: 'any', label: tr('Любой сервис', 'Any service') },
                  ]}
                />
              </FormRow>
              {rowLst('warp_auto_services', tr('Проверяемые сервисы', 'Checked services'), 'youtube, discord, telegram')}
              {rowTxt('warp_auto_check_custom_url', tr('URL проверки', 'Probe URL'), 'https://www.gstatic.com/generate_204')}
              {rowSw('warp_auto_check_youtube', 'YouTube')}
              {rowSw('warp_auto_check_discord', 'Discord')}
              {rowSw('warp_auto_check_telegram', 'Telegram')}
              {rowSw('warp_auto_replace_degraded', tr('Заменять слабые слоты', 'Replace degraded'))}
              {rowSw('warp_auto_conservative', tr('Консервативный режим', 'Conservative mode'))}
              {rowTxt('warp_auto_resource_tier', tr('Профиль ресурсов', 'Resource tier'), undefined, 'mono')}
              {rowTxt('warp_auto_scanner', tr('Сканер', 'Scanner'), undefined, 'mono')}
              {rowNum('warp_auto_min_data_kb', tr('Мин. данные (КБ)', 'Min data (KB)'))}
              {rowTxt('warp_auto_sni', 'SNI', undefined, 'mono')}
              {([
                ['warp_auto_include_colos', tr('Вкл. ЦОД (IATA)', 'Incl. colos')],
                ['warp_auto_exclude_colos', tr('Искл. ЦОД (IATA)', 'Excl. colos')],
                ['warp_auto_include_colo_countries', tr('Вкл. страны ЦОД', 'Incl. colo countries')],
                ['warp_auto_exclude_colo_countries', tr('Искл. страны ЦОД', 'Excl. colo countries')],
                ['warp_auto_include_exit_countries', tr('Вкл. страны выхода', 'Incl. exit countries')],
                ['warp_auto_exclude_exit_countries', tr('Искл. страны выхода', 'Excl. exit countries')],
              ] as const).map(([k, lbl]) => rowLst(k, lbl))}
              <div class="ty-form-row">
                <LazyWarpAutoSlotsPanel sourceId={entityId(draft)} />
              </div>
            </>
          )}
          {/* @tachyon-full-only:end */}

          {sourceType === 'fptn' && (
            <>
              <FormRow label={tr('Токен доступа FPTN (fptn://)', 'FPTN access token (fptn://)')}>
                <textarea
                  class="ty-input mono"
                  data-field="fptn_access_token"
                  rows={3}
                  value={asString(draft.fptn_access_token)}
                  placeholder="fptn://..."
                  onInput={(e) => patch({ fptn_access_token: (e.currentTarget as HTMLTextAreaElement).value })}
                />
              </FormRow>
              <FormRow label={tr('Декодирование токена', 'Token decoding')}>
                <button type="button" class="btn btn-sm" disabled={fptnBusy} onClick={() => void handleDecodeFptn()}>
                  {fptnBusy ? tr('Декодирование…', 'Decoding…') : tr('Декодировать токен', 'Decode token')}
                </button>
              </FormRow>
              {rowTxt('fptn_sni', 'FPTN SNI')}
              <FormRow label={tr('Метод транспорта FPTN', 'FPTN transport method')}>
                <Select
                  value={asString(draft.fptn_bypass_method, 'obfuscation')}
                  onChange={(val) => patch({ fptn_bypass_method: val })}
                  options={[
                    { value: 'obfuscation', label: tr('Обфускация', 'Obfuscation') },
                    { value: 'sni_reality', label: 'SNI Reality' },
                    { value: 'none', label: 'Direct TLS' },
                  ]}
                />
              </FormRow>
              {rowTxt('fptn_preferred_server', tr('Предпочитаемый сервер FPTN', 'Preferred FPTN server'), undefined, 'mono')}
              {fptnServers.length > 0 && (
                <FormRow label={tr('Серверы из токена', 'Decoded servers')}>
                  <div class="ty-stack" style={{ gap: '2px', fontSize: '12px' }}>
                    {fptnServers.map((srv, idx) => (
                      <div key={`${srv.name}-${idx}`} class="mono">{srv.name} — {srv.host}:{srv.port}</div>
                    ))}
                  </div>
                </FormRow>
              )}
            </>
          )}

          {DIRECT_PROTOCOLS.has(sourceType) && (
            <>
              {rowTxt('server', tr('Сервер', 'Server'), 'example.com', '', 'text', 'server')}
              {rowNum('server_port', tr('Порт', 'Port'), 65535, 'server_port')}
              <FormRow label={tr('UUID / Пароль', 'UUID / Password')}>
                <input
                  type="text"
                  class="ty-input"
                  value={asString(draft.uuid || draft.password)}
                  onInput={(e) =>
                    patch(
                      sourceType === 'vless' || sourceType === 'vmess' || sourceType === 'tuic'
                        ? { uuid: (e.currentTarget as HTMLInputElement).value }
                        : { password: (e.currentTarget as HTMLInputElement).value },
                    )
                  }
                />
              </FormRow>
              {rowTxt('username', tr('Логин', 'Username'), undefined, '', 'text', 'username')}
              {rowTxt('method', tr('Метод шифрования', 'Cipher method'), '2022-blake3-aes-128-gcm', '', 'text', 'method')}
              {rowTxt('flow', 'Flow', 'xtls-rprx-vision', '', 'text', 'flow')}
              {rowTxt('sni', 'SNI', undefined, '', 'text', 'sni')}
              <FormRow label={tr('Транспорт', 'Transport')}>
                <Select
                  value={asString(draft.transport, 'tcp')}
                  onChange={(val) => patch({ transport: val })}
                  options={[
                    { value: 'tcp', label: 'TCP' },
                    { value: 'ws', label: 'WebSocket' },
                    { value: 'grpc', label: 'gRPC' },
                    { value: 'httpupgrade', label: 'HTTPUpgrade' },
                    { value: 'xhttp', label: 'XHTTP' },
                  ]}
                />
              </FormRow>
              {rowTxt('transport_path', tr('Путь транспорта', 'Transport path'), undefined, '', 'text', 'transport_path')}
              {rowTxt('transport_host', tr('Заголовок Host', 'Host header'), undefined, '', 'text', 'transport_host')}
              {rowTxt('reality_public_key', tr('Публичный ключ Reality', 'Reality public key'), undefined, 'mono', 'text', 'reality_public_key')}
              {rowTxt('reality_short_id', tr('Короткий ID Reality', 'Reality short ID'), undefined, 'mono', 'text', 'reality_short_id')}
              {rowSw('insecure', tr('Пропускать проверку TLS', 'Allow insecure TLS'))}
              {sourceType === 'anytls' && (
                <>
                  {rowLst('anytls_alpn', 'ALPN')}
                  {rowTxt('anytls_idle_session_check_interval', tr('Интервал проверки', 'Check interval'), undefined, 'mono')}
                  {rowTxt('anytls_idle_session_timeout', tr('Таймаут простоя', 'Idle timeout'), undefined, 'mono')}
                  {rowNum('anytls_min_idle_session', tr('Мин. сессий', 'Min idle'), undefined, 'anytls_min_idle_session')}
                </>
              )}
              {sourceType === 'snell' && (
                <>
                  {rowNum('snell_version', tr('Версия', 'Version'), 9)}
                  {rowTxt('snell_obfs', tr('Обфускация', 'Obfuscation'), undefined, 'mono')}
                  {rowTxt('snell_obfs_host', 'Host', undefined, 'mono')}
                  {rowSw('snell_uot', 'UDP over TCP (UoT)')}
                </>
              )}
              {sourceType === 'mieru' && (
                <>
                  {rowTxt('mieru_transport', tr('Транспорт', 'Transport'), undefined, 'mono')}
                  {rowTxt('mieru_multiplexing', tr('Мультиплексирование', 'Multiplexing'), undefined, 'mono')}
                  {rowTxt('mieru_handshake_mode', tr('Режим рукопожатия', 'Handshake mode'), undefined, 'mono')}
                </>
              )}
              {sourceType === 'naive' && (
                <>
                  {rowSw('naive_quic', 'QUIC / HTTP/3')}
                  {rowSw('naive_udp_over_tcp', 'UDP over TCP')}
                  {rowTxt('naive_quic_congestion_control', tr('Контроль перегрузки', 'Congestion control'), undefined, 'mono')}
                  {rowTxt('naive_extra_headers', tr('Заголовки HTTP', 'HTTP headers'), undefined, 'mono')}
                  {rowNum('naive_insecure_concurrency', tr('Потоки', 'Concurrency'), undefined, 'naive_insecure_concurrency')}
                </>
              )}
              {sourceType === 'shadowtls' && rowNum('shadowtls_version', tr('Версия', 'Version'), 9)}
              {sourceType === 'trusttunnel' && (
                <>
                  {rowSw('trusttunnel_quic', 'QUIC')}
                  {rowSw('trusttunnel_health_check', tr('Проверка доступности', 'Health check'))}
                </>
              )}
              {sourceType === 'tewfai' && (
                <>
                  {rowTxt('tewfai_transport', tr('Транспорт', 'Transport'), undefined, 'mono')}
                  {rowTxt('tewfai_inner_cipher', tr('Внутренний шифр', 'Inner cipher'), undefined, 'mono')}
                  {rowTxt('tewfai_morph_profile', tr('Профиль маскирования', 'Morph profile'), undefined, 'mono')}
                  {rowSw('tewfai_desync_enabled', 'Desync')}
                </>
              )}
            </>
          )}

          {sourceType === 'openconnect' && (
            <>
              {rowTxt('server', tr('Сервер', 'Server'), undefined, '', 'text', 'server')}
              {rowNum('server_port', tr('Порт', 'Port'), 65535)}
              <FormRow label={tr('Протокол OpenConnect', 'OpenConnect protocol')}>
                <Select
                  value={asString(draft.openconnect_protocol, 'anyconnect')}
                  onChange={(val) => patch({ openconnect_protocol: val })}
                  options={[
                    { value: 'anyconnect', label: 'AnyConnect' },
                    { value: 'gp', label: 'GlobalProtect' },
                    { value: 'nc', label: 'Juniper NC' },
                    { value: 'pulse', label: 'Pulse Secure' },
                    { value: 'f5', label: 'F5' },
                    { value: 'fortinet', label: 'Fortinet' },
                  ]}
                />
              </FormRow>
              {rowTxt('openconnect_authgroup', tr('Группа авторизации', 'Auth group'), undefined, '', 'text', 'openconnect_authgroup')}
              {rowTxt('username', tr('Логин', 'Username'))}
              {rowTxt('password', tr('Пароль', 'Password'), undefined, '', 'password')}
              {rowTxt('openconnect_servercert', tr('Отпечаток сертификата сервера', 'Server certificate pin'), undefined, 'mono', 'text', 'openconnect_servercert')}
              {rowSw('openconnect_no_dtls', tr('Отключить DTLS', 'Disable DTLS'))}
              {rowSw('openconnect_hip_report', tr('Отчёт HIP (GlobalProtect)', 'HIP report (GlobalProtect)'))}
            </>
          )}

          {(sourceType === 'csqtt' || sourceType === 'wdtt') && (
            <>
              {rowTxt('csqtt_server', tr('Сервер', 'Server'), undefined, '', 'text', 'csqtt_server')}
              {rowNum('csqtt_server_port', tr('Порт', 'Port'), 65535)}
              {rowTxt('csqtt_password', tr('Пароль', 'Password'), undefined, '', 'password')}
              {rowTxt('csqtt_mode', tr('Режим', 'Mode'))}
              {rowTxt('csqtt_obfs', tr('Обфускация', 'Obfuscation'))}
              {rowTxt('csqtt_uri', 'URI')}
              {rowNum('csqtt_workers', tr('Потоки', 'Workers'))}
              {rowNum('csqtt_mtu', 'MTU')}
              {rowNum('csqtt_raw_port', tr('Локальный RAW-порт', 'RAW port'), 65535, 'csqtt_raw_port')}
              {rowNum('csqtt_wg_port', tr('Порт WireGuard', 'WireGuard port'), 65535, 'csqtt_wg_port')}
              {rowNum('csqtt_local_port', tr('Локальный порт', 'Local port'), 65535, 'csqtt_local_port')}
              {rowLst('csqtt_hashes', tr('Хеши сессий', 'Session hashes'))}
              {rowTxt('csqtt_turn_server', tr('Сервер TURN', 'TURN server'), undefined, 'mono')}
              <FormRow label={tr('Транспорт TURN', 'TURN transport')}>
                <Select
                  value={asString(draft.csqtt_turn_transport)}
                  onChange={(v) => patch({ csqtt_turn_transport: v })}
                  options={[{ value: '', label: tr('Авто / Нет', 'Auto / None') }, ...(['auto', 'tcp', 'udp', 'tcp_tls', 'tls'] as const).map((v) => ({ value: v, label: v }))]}
                />
              </FormRow>
              <FormRow label={tr('Режим авторизации VK', 'VK auth mode')}>
                <Select
                  value={asString(draft.csqtt_vk_auth_mode)}
                  onChange={(v) => patch({ csqtt_vk_auth_mode: v })}
                  options={[{ value: '', label: tr('По умолчанию', 'Default') }, ...(['vkcalls', 'legacy', 'cookie'] as const).map((v) => ({ value: v, label: v }))]}
                />
              </FormRow>
              {rowTxt('csqtt_turn_username', tr('Логин TURN', 'TURN username'), undefined, 'mono')}
              {rowTxt('csqtt_turn_password', tr('Пароль TURN', 'TURN password'), undefined, 'mono', 'password')}
              {rowTxt('csqtt_vk_cookie', 'VK Cookie', undefined, 'mono')}
              {rowTxt('csqtt_device_id', 'Device ID', undefined, 'mono')}
              {rowTxt('csqtt_wg_private_key', tr('Приватный ключ', 'Private key'), undefined, 'mono', 'password')}
              {rowTxt('csqtt_wg_peer_public_key', tr('Публичный ключ', 'Public key'), undefined, 'mono')}
              {rowTxt('csqtt_wg_address', tr('Адрес туннеля WG', 'WG address'), undefined, 'mono')}
              <FormRow label={tr('URL TURN-серверов', 'TURN URLs')}>
                <DynamicList values={parseStringList(draft.csqtt_turn_urls)} placeholder="turn:host:3478" onChange={(v) => patch({ csqtt_turn_urls: v })} />
              </FormRow>
              <FormRow label="VK Client ID">
                <DynamicList values={parseStringList(draft.csqtt_vk_client_ids)} placeholder="client_id" onChange={(v) => patch({ csqtt_vk_client_ids: v })} />
              </FormRow>
              {rowSw('csqtt_chunk1', tr('Фрейминг Chunk1', 'Chunk1 framing'))}
            </>
          )}

          {sourceType === 'mtproto' && (
            <>
              {rowTxt('server', tr('Сервер', 'Server'), undefined, '', 'text', 'server')}
              {rowNum('server_port', tr('Порт', 'Port'), 65535)}
              {rowTxt('password', tr('Секретный ключ', 'Secret'))}
              {rowTxt('mtproto_transport', tr('Транспорт MTProto', 'MTProto transport'))}
              {rowTxt('mtproto_ws_path', tr('Путь WebSocket', 'WebSocket path'), undefined, 'mono', 'text', 'mtproto_ws_path')}
              {rowTxt('mtproto_ws_fallback', tr('Резервный адрес WebSocket', 'WebSocket fallback'))}
              {rowTxt('mtproto_ws_dc_ips', tr('IP-адреса дата-центров', 'Datacenter IPs'))}
              {rowSw('mtproto_telegram_ws', tr('Режим Telegram WebSocket Proxy', 'Telegram WebSocket Proxy mode'))}
            </>
          )}

          {sourceType === 'openvpn' && (
            <>
              <FormRow label={tr('Импорт файла .ovpn', 'Import .ovpn file')}>
                <label class="btn btn-sm" style={{ cursor: 'pointer' }}>
                  {tr('Загрузить .ovpn', 'Load .ovpn')}
                  <input
                    type="file"
                    accept=".ovpn,.conf,.txt"
                    hidden
                    onChange={(e) => {
                      const inp = e.currentTarget as HTMLInputElement;
                      const file = inp.files?.[0];
                      if (!file) return;
                      void file.text().then((t) => patch({ openvpn_config: t }));
                      inp.value = '';
                    }}
                  />
                </label>
              </FormRow>
              {rowTxt('server', tr('Сервер', 'Server'), undefined, 'mono')}
              {rowNum('server_port', tr('Порт', 'Port'), 65535)}
              {rowTxt('username', tr('Логин', 'Username'), undefined, 'mono')}
              {rowTxt('password', tr('Пароль', 'Password'), undefined, 'mono', 'password')}
              {rowTxt('openvpn_proto', tr('Протокол OpenVPN', 'OpenVPN protocol'), 'udp', 'mono')}
              {rowTxt('openvpn_cipher', tr('Алгоритм шифрования', 'Cipher algorithm'), undefined, 'mono')}
              {rowTxt('openvpn_auth', tr('Алгоритм HMAC', 'HMAC auth algorithm'), undefined, 'mono')}
              {rowTxt('openvpn_key_direction', tr('Направление ключа TLS', 'TLS key direction'), undefined, 'mono')}
              {rowNum('openvpn_mtu', 'MTU', 65535)}
              {rowArea('openvpn_ca', 'CA (PEM)', 3)}
              {rowArea('openvpn_cert', tr('Сертификат (PEM)', 'Cert (PEM)'), 3)}
              {rowArea('openvpn_key', tr('Ключ (PEM)', 'Key (PEM)'), 3)}
              {rowArea('openvpn_tls_auth', 'TLS Auth (PEM)', 3)}
              {rowArea('openvpn_tls_crypt', 'TLS Crypt (PEM)', 3)}
              {rowArea('openvpn_config', tr('Конфиг .ovpn', '.ovpn config'), 5)}
            </>
          )}

          {(sourceType === 'openvpn' || sourceType === 'openconnect') && (
            <>
              <FormRow label={tr('Домены корпоративного Split-DNS (VPN DNS)', 'VPN Split-DNS domains')}>
                <DynamicList values={parseStringList(draft.vpn_dns_domains)} placeholder="corp.local" onChange={(next) => patch({ vpn_dns_domains: next })} />
              </FormRow>
              {rowSw('vpn_disable_default_resolvers', tr('Отключить DNS-резолверы, выданные туннелем', 'Ignore tunnel-pushed default resolvers'))}
            </>
          )}

          {sourceType === 'masque' && (
            <>
              <FormRow label={tr('Импорт конфигурации', 'Config import')}>
                <label class="btn btn-sm" style={{ cursor: 'pointer' }}>
                  {tr('Импорт usque JSON', 'Import usque JSON')}
                  <input
                    type="file"
                    accept=".json,application/json"
                    hidden
                    onChange={(e) => {
                      const inp = e.currentTarget as HTMLInputElement;
                      const file = inp.files?.[0];
                      if (!file) return;
                      void file.text().then((t) => {
                        try {
                          const obj = JSON.parse(t) as Record<string, unknown>;
                          patch({
                            masque_private_key: asString(obj.private_key),
                            masque_public_key: asString(obj.endpoint_pub_key || obj.public_key),
                            masque_local_address: asString(obj.ipv4 || obj.local_address),
                            masque_ipv6: asString(obj.ipv6),
                          });
                          showToast(tr('usque JSON импортирован', 'usque JSON imported'), 'success');
                        } catch {
                          showToast(tr('Некорректный JSON', 'Invalid JSON'), 'error');
                        }
                      });
                      inp.value = '';
                    }}
                  />
                </label>
              </FormRow>
              {rowTxt('masque_uri', 'URI', undefined, 'mono')}
              {rowTxt('masque_sni', 'SNI', undefined, 'mono')}
              {rowTxt('masque_profile', tr('Профиль', 'Profile'), undefined, 'mono')}
              {rowTxt('masque_vhttp_mode', tr('Режим HTTP/3', 'HTTP/3 mode'), undefined, 'mono')}
              {rowTxt('masque_private_key', tr('Приватный ключ', 'Private key'), undefined, 'mono')}
              {rowTxt('masque_public_key', tr('Публичный ключ', 'Public key'), undefined, 'mono')}
              {rowTxt('masque_local_address', 'IPv4', undefined, 'mono')}
              {rowTxt('masque_ipv6', 'IPv6', undefined, 'mono')}
              {rowNum('masque_mtu', 'MTU', 65535)}
              <FormRow label={tr('Дополнительные конфиги MASQUE', 'Additional MASQUE configs')}>
                <DynamicList
                  values={Array.isArray(draft.masque_configs) ? (draft.masque_configs as string[]) : []}
                  placeholder="masque://..."
                  onChange={(items) => patch({ masque_configs: items })}
                />
              </FormRow>
            </>
          )}

          {sourceType === 'tailscale' && (
            <>
              {rowTxt('tailscale_auth_key', tr('Ключ авторизации', 'Auth key'))}
              {rowTxt('tailscale_hostname', tr('Имя узла', 'Hostname'))}
              {rowTxt('tailscale_use_exit_node', tr('Выходной узел', 'Exit node'))}
              {rowSw('tailscale_accept_routes', tr('Принимать маршруты', 'Accept routes'))}
              {rowSw('tailscale_accept_dns', 'MagicDNS')}
              {rowSw('tailscale_exit_node_allow_lan_access', tr('Доступ к LAN с выходным узлом', 'LAN access with exit node'))}
              {rowSw('tailscale_ephemeral', tr('Эфемерный узел', 'Ephemeral node'))}
            </>
          )}

          {sourceType === 'tor' && (
            <>
              {rowNum('tor_socks_port', tr('Порт SOCKS5', 'SOCKS5 port'), 65535)}
              <FormRow label={tr('Мосты Tor', 'Tor bridges')}>
                <DynamicList values={parseStringList(draft.tor_bridges)} placeholder="obfs4 ..." onChange={(next) => patch({ tor_bridges: next })} />
              </FormRow>
            </>
          )}

          {sourceType === 'desync' && (
            <>
              <FormRow label={tr('Пресет Desync', 'Desync preset')}>
                <Select value={asString(draft.desync_preset)} onChange={(val) => patch({ desync_preset: val })} options={getDesyncPresets()} />
              </FormRow>
              <FormRow label={tr('Режим Desync', 'Desync mode')}>
                <Select value={asString(draft.desync_mode)} onChange={(val) => patch({ desync_mode: val })} options={getDesyncModes()} />
              </FormRow>
              <FormRow label={tr('Модификация подставного пакета', 'Fake packet fooling')}>
                <Select value={asString(draft.desync_fooling)} onChange={(val) => patch({ desync_fooling: val })} options={getDesyncFoolingOptions()} />
              </FormRow>
              {rowTxt('desync_split_pos', tr('Позиция разделения', 'Split position'), 'midsld')}
              {rowNum('desync_ttl', tr('TTL подставного пакета', 'Fake packet TTL'), 64, 'desync_ttl')}
              {rowTxt('desync_fake_sni', tr('SNI подставного пакета', 'Fake packet SNI'))}
              {rowNum('desync_repeats', tr('Повторы подставного пакета', 'Fake packet repeats'))}
              {rowNum('desync_split_delay_ms', tr('Задержка разделения (мс)', 'Split delay (ms)'))}
              {rowNum('desync_seqovl', tr('Перекрытие SEQ (байт)', 'SEQ overlap (bytes)'))}
              {rowNum('desync_wsize', tr('Размер окна TCP', 'TCP window size'))}
              {rowNum('desync_udplen', tr('Дополнение длины UDP (байт)', 'UDP length padding (bytes)'))}
              {rowNum('desync_udp_repeats', tr('Повторы UDP-пакета', 'UDP packet repeats'))}
              {rowNum('desync_udp_fake_ttl', tr('TTL подставного UDP-пакета', 'Fake UDP packet TTL'))}
              {rowTxt('desync_udp_fake_payload', tr('Полезная нагрузка UDP (HEX)', 'UDP fake payload (HEX)'), undefined, 'mono')}
              {rowTxt('desync_udp_out_range', tr('Диапазон исходящих UDP-пакетов', 'Outbound UDP packet range'), undefined, 'mono')}
              {rowTxt('desync_opts', tr('Дополнительные параметры стратегии', 'Extra strategy flags'), undefined, 'mono')}
              {rowSw('desync_auto_tune', tr('Адаптивное автообучение', 'Adaptive auto-tune'))}
              {rowSw('desync_tlsrec_first', tr('Сначала фрагментация TLS-записи', 'Split TLS record first'))}
              {rowSw('desync_syndata', tr('Данные в SYN-пакете', 'Data in SYN packet'))}
              {rowSw('desync_ipfrag', tr('Фрагментация IP-пакетов', 'IP packet fragmentation'))}
              {rowSw('desync_udp_fake', tr('Подставные UDP-пакеты (QUIC / голос)', 'Fake UDP packets (QUIC / voice)'), true)}
              <SwitchRow
                label={tr('Удерживать UDP-сокет', 'Keep UDP socket')}
                checked={draft.desync_udp_keep_socket === '1'}
                onChange={(next) => patch({ desync_udp_keep_socket: next ? '1' : '' })}
              />
              <div class="ty-form-row">
                <ClientHelloPreview mode={asString(draft.desync_mode, 'fake_split')} splitPos={asString(draft.desync_split_pos, 'midsld')} seqovl={asNumber(draft.desync_seqovl, 0)} tlsrecFirst={asBool(draft.desync_tlsrec_first, false)} />
                {/* @tachyon-full-only:start */}
                <div style={{ marginTop: '6px' }}>
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => void import('../analytics/diagnostic/StrategyFuzzerModal').then((m) => m.openStrategyFuzzerModal())}
                  >
                    {tr('Открыть Strategy Fuzzer', 'Open Strategy Fuzzer')}
                  </button>
                </div>
                {/* @tachyon-full-only:end */}
              </div>
            </>
          )}

          {sourceType === 'interface' && (
            <>
              {rowTxt('interface_name', tr('Имя интерфейса', 'Interface name'), 'wg0 / tun0')}
              {rowSw('domain_resolver_enabled', tr('Собственный DNS-резолвер для интерфейса', 'Custom domain resolver for interface'))}
              {asBool(draft.domain_resolver_enabled, false) && (
                <>
                  <FormRow label={tr('Протокол резолвера', 'Resolver protocol')}>
                    <Select
                      value={asString(draft.domain_resolver_dns_type, 'udp')}
                      onChange={(v) => patch({ domain_resolver_dns_type: v })}
                      options={[
                        { value: 'udp', label: 'UDP' },
                        { value: 'tcp', label: 'TCP' },
                        { value: 'tls', label: 'DoT (TLS)' },
                        { value: 'https', label: 'DoH (HTTPS)' },
                      ]}
                    />
                  </FormRow>
                  {rowTxt('domain_resolver_dns_server', tr('DNS-сервер резолвера', 'Resolver DNS server'), '1.1.1.1', 'mono')}
                </>
              )}
            </>
          )}

          {sourceType === 'outbound_json' && (
            <>
              {rowArea('custom_json', 'Outbound JSON', 7, '{ "type": "socks", "server": "127.0.0.1", "server_port": 1080 }')}
              <FormRow label={tr('JSON-объекты аутбаундов', 'Outbound JSON objects')}>
                <DynamicList values={parseStringList(draft.outbound_jsons)} placeholder='{ "type": "socks", "tag": "extra" }' onChange={(next) => patch({ outbound_jsons: next })} />
              </FormRow>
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
