import { useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { DynamicList } from '../../components/DynamicList';
import { IconSparkles } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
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
    return {
      ...base,
      id: entityId(base) || makeId('src'),
      enabled: base.enabled === undefined ? true : asBool(base.enabled, true),
      name: asString(base.name, ''),
      source_type: st,
      subscription_urls: parseStringList(base.subscription_urls),
      subscription_update_interval: asString(base.subscription_update_interval, '24h'),
      subscription_insecure: asBool(base.subscription_insecure, false),
      auto_user_agent:
        base.auto_user_agent === undefined ? true : asBool(base.auto_user_agent, true),
      user_agent: asString(base.user_agent, ''),
      auto_hwid: base.auto_hwid === undefined ? true : asBool(base.auto_hwid, true),
      hwid: asString(base.hwid, ''),
      prefix_nodes: asBool(base.prefix_nodes, false),
      node_prefix: asString(base.node_prefix, ''),
      proxy_links: parseStringList(base.proxy_links),
      amnezia_conf_text: asString(base.amnezia_conf_text, ''),
      amnezia_configs: Array.isArray(base.amnezia_configs)
        ? base.amnezia_configs.map((v) => String(v ?? '').trim()).filter(Boolean)
        : parseLineList(asString(base.amnezia_configs, '')),
      amnezia_premium_key: asString(base.amnezia_premium_key, ''),
      amnezia_premium_endpoint: asString(base.amnezia_premium_endpoint, ''),
      amnezia_premium_public_key: asString(base.amnezia_premium_public_key, ''),
      amnezia_premium_protocol: asString(base.amnezia_premium_protocol, 'auto'),
      amnezia_premium_countries: parseStringList(base.amnezia_premium_countries).slice(0, 3),
      amnezia_premium_meta: base.amnezia_premium_meta ?? null,
      wg_endpoint: asString(base.wg_endpoint, ''),
      wg_local_address: asString(base.wg_local_address, ''),
      wg_private_key: asString(base.wg_private_key, ''),
      wg_peer_public_key: asString(base.wg_peer_public_key, ''),
      wg_preshared_key: asString(base.wg_preshared_key, ''),
      wg_mtu: asNumber(base.wg_mtu, 1280),
      wg_reserved: asString(base.wg_reserved ?? base.awg_reserved, ''),
      awg_keepalive: asString(base.awg_keepalive, '25'),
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
      warp_reserved: asString(base.warp_reserved, ''),
      warp_mtu: asNumber(base.warp_mtu, 1280),
      warp_fake_packets: asString(base.warp_fake_packets, ''),
      warp_fake_packets_size: asString(base.warp_fake_packets_size, ''),
      warp_fake_packets_delay: asString(base.warp_fake_packets_delay, ''),
      warp_fake_packets_mode: asString(base.warp_fake_packets_mode, ''),
      merged_subscription_ids: parseStringList(base.merged_subscription_ids),
      node_prefix_bg: asString(base.node_prefix_bg, '#2563eb'),
      node_prefix_color: asString(base.node_prefix_color, '#ffffff'),
      subscription_update_enabled: base.subscription_update_enabled === undefined ? true : asBool(base.subscription_update_enabled, true),
      subscription_update_jitter: asString(base.subscription_update_jitter, ''),
      download_via_proxy_enabled: asBool(base.download_via_proxy_enabled, false),
      download_via_proxy_section: asString(base.download_via_proxy_section, ''),
      custom_device_headers: asBool(base.custom_device_headers, false),
      device_os: asString(base.device_os, ''),
      ver_os: asString(base.ver_os, ''),
      device_model: asString(base.device_model, ''),
      device_locale: asString(base.device_locale, ''),
      app_version: asString(base.app_version, ''),
      accept_language: asString(base.accept_language, ''),
      show_dashboard_metadata: asBool(base.show_dashboard_metadata, true),
      include_urltest_groups: asBool(base.include_urltest_groups, false),
      hide_urltest_group_outbounds: asBool(base.hide_urltest_group_outbounds, false),
      urltest_idle_timeout: asString(base.urltest_idle_timeout, ''),
      hide_detour_outbounds: asBool(base.hide_detour_outbounds, false),
      tls_insecure: asBool(base.tls_insecure, false),
      tls_fingerprint: asString(base.tls_fingerprint, ''),
      tls_fragment_mode: asString(base.tls_fragment_mode, ''),
      tcp_fragment_length: asString(base.tcp_fragment_length, ''),
      tcp_fragment_delay: asString(base.tcp_fragment_delay, ''),
      subscription_filter_include_keywords: parseStringList(base.subscription_filter_include_keywords),
      subscription_filter_exclude_keywords: parseStringList(base.subscription_filter_exclude_keywords),
      include_protocols: parseStringList(base.include_protocols),
      exclude_protocols: parseStringList(base.exclude_protocols),
      outbound_detour_enabled: asBool(base.outbound_detour_enabled, false),
      outbound_detour_section: asString(base.outbound_detour_section, ''),
      bind_interface: asString(base.bind_interface, ''),
      server_interfaces: parseStringList(base.server_interfaces),
      desync_repeats: asNumber(base.desync_repeats, 0),
      desync_split_delay_ms: asNumber(base.desync_split_delay_ms, 0),
      desync_tlsrec_first: asBool(base.desync_tlsrec_first, false),
      desync_seqovl: asNumber(base.desync_seqovl, 0),
      desync_syndata: asBool(base.desync_syndata, false),
      desync_wsize: asNumber(base.desync_wsize, 0),
      desync_ipfrag: asBool(base.desync_ipfrag, false),
      desync_udplen: asNumber(base.desync_udplen, 0),
      desync_udp_fake: asBool(base.desync_udp_fake, true),
      desync_udp_repeats: asNumber(base.desync_udp_repeats, 0),
      desync_udp_fake_payload: asString(base.desync_udp_fake_payload, ''),
      desync_udp_out_range: asString(base.desync_udp_out_range, ''),
      desync_udp_keep_socket:
        base.desync_udp_keep_socket === true || base.desync_udp_keep_socket === '1' ? '1' : '',
      desync_udp_fake_ttl: asNumber(base.desync_udp_fake_ttl, 0),
      desync_opts: asString(base.desync_opts, ''),
      desync_ttl: asNumber(base.desync_ttl ?? base.desync_fake_ttl, 0),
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
      /* @tachyon-full-only:end */
      openvpn_proto: asString(base.openvpn_proto, 'udp'),
      openvpn_cipher: asString(base.openvpn_cipher, ''),
      openvpn_auth: asString(base.openvpn_auth, ''),
      openvpn_mtu: asNumber(base.openvpn_mtu, 0),
      openvpn_ca: asString(base.openvpn_ca, ''),
      openvpn_cert: asString(base.openvpn_cert, ''),
      openvpn_key: asString(base.openvpn_key, ''),
      openvpn_tls_auth: asString(base.openvpn_tls_auth, ''),
      openvpn_tls_crypt: asString(base.openvpn_tls_crypt, ''),
      openvpn_key_direction: asString(base.openvpn_key_direction, ''),
      warp_device_id: asString(base.warp_device_id, ''),
      warp_private_key: asString(base.warp_private_key, ''),
      warp_peer_public_key: asString(base.warp_peer_public_key, ''),
      warp_server: asString(base.warp_server, ''),
      warp_server_port: asNumber(base.warp_server_port, 0),
      warp_local_address: asString(base.warp_local_address, ''),
      /* @tachyon-full-only:start */
      warp_auto_protocol: asString(base.warp_auto_protocol, 'auto'),
      warp_auto_count: asNumber(base.warp_auto_count, 3),
      warp_auto_interval_mins: asNumber(base.warp_auto_interval_mins, 60),
      warp_auto_services: parseStringList(base.warp_auto_services),
      warp_auto_match_mode:
        asString(base.warp_auto_match_mode, 'and').toLowerCase() === 'any' ? 'any' : 'and',
      warp_auto_check_youtube: asBool(base.warp_auto_check_youtube, false),
      warp_auto_check_discord: asBool(base.warp_auto_check_discord, false),
      warp_auto_check_telegram: asBool(base.warp_auto_check_telegram, false),
      warp_auto_replace_degraded: asBool(base.warp_auto_replace_degraded, false),
      warp_auto_check_custom_url: asString(base.warp_auto_check_custom_url, ''),
      /* @tachyon-full-only:end */
      fptn_access_token: asString(base.fptn_access_token, ''),
      fptn_sni: asString(base.fptn_sni, ''),
      fptn_preferred_server: asString(base.fptn_preferred_server, ''),
      server: asString(base.server, ''),
      server_port: asNumber(base.server_port, 443),
      username: asString(base.username, ''),
      password: asString(base.password, ''),
      uuid: asString(base.uuid, ''),
      method: asString(base.method, ''),
      flow: asString(base.flow, ''),
      transport: asString(base.transport, 'tcp'),
      transport_path: asString(base.transport_path, ''),
      transport_host: asString(base.transport_host, ''),
      sni: asString(base.sni, ''),
      reality_public_key: asString(base.reality_public_key, ''),
      reality_short_id: asString(base.reality_short_id, ''),
      insecure: asBool(base.insecure, false),
      openvpn_config: asString(base.openvpn_config, ''),
      openconnect_protocol: asString(base.openconnect_protocol, 'anyconnect'),
      openconnect_authgroup: asString(base.openconnect_authgroup, ''),
      openconnect_servercert: asString(base.openconnect_servercert, ''),
      openconnect_no_dtls: asBool(base.openconnect_no_dtls, false),
      openconnect_hip_report: asBool(base.openconnect_hip_report, false),
      masque_uri: asString(base.masque_uri, ''),
      masque_sni: asString(base.masque_sni, ''),
      masque_mtu: asNumber(base.masque_mtu, 0),
      masque_configs: Array.isArray(base.masque_configs)
        ? base.masque_configs.map((v) => String(v ?? '').trim()).filter(Boolean)
        : parseLineList(asString(base.masque_configs, '')),
      csqtt_server: asString(base.csqtt_server, ''),
      csqtt_server_port: asNumber(base.csqtt_server_port, 0),
      csqtt_password: asString(base.csqtt_password, ''),
      csqtt_mode: asString(base.csqtt_mode, ''),
      csqtt_obfs: asString(base.csqtt_obfs, ''),
      csqtt_workers: asNumber(base.csqtt_workers, 0),
      csqtt_mtu: asNumber(base.csqtt_mtu, 0),
      csqtt_uri: asString(base.csqtt_uri, ''),
      tailscale_auth_key: asString(base.tailscale_auth_key, ''),
      tailscale_control_url: asString(base.tailscale_control_url, ''),
      tailscale_hostname: asString(base.tailscale_hostname, ''),
      tailscale_use_exit_node: asString(base.tailscale_use_exit_node, ''),
      tor_socks_port: asNumber(base.tor_socks_port, 9050),
      tor_bridges: parseStringList(base.tor_bridges),
      mtproto_telegram_ws: asBool(base.mtproto_telegram_ws, false),
      mtproto_ws_path: asString(base.mtproto_ws_path, ''),
      mtproto_ws_fallback: asString(base.mtproto_ws_fallback, ''),
      mtproto_ws_dc_ips: asString(base.mtproto_ws_dc_ips, ''),
      mtproto_transport: asString(base.mtproto_transport, ''),
      desync_preset: asString(base.desync_preset, 'auto'),
      desync_mode: asString(base.desync_mode, 'fake_split'),
      desync_fooling: asString(base.desync_fooling, ''),
      desync_auto_tune:
        base.desync_auto_tune === undefined ? false : asBool(base.desync_auto_tune, false),
      desync_split_pos: asString(base.desync_split_pos, 'midsld'),
      desync_fake_sni: asString(base.desync_fake_sni, ''),
      interface_name: asString(base.interface_name, ''),
      custom_json: asString(base.custom_json, ''),
    };
  });

  const patch = (partial: JsonRecord) => setDraft((prev) => ({ ...prev, ...partial }));
  const sourceType = normalizeSourceType(draft.source_type);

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
        warp_peer_public_key: asString(
          resp.peer_public_key || resp.warp_peer_public_key || draft.warp_peer_public_key,
        ),
        warp_local_address: asString(
          resp.local_address || resp.warp_local_address || draft.warp_local_address,
        ),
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
      showToast(
        tr(`Найдено серверов FPTN: ${parsed.length}`, `Decoded FPTN servers: ${parsed.length}`),
        'success',
      );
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
      const payload: JsonRecord = {
        ...draft,
        name,
        source_type: sourceType,
        server_port: Math.max(0, Math.min(65535, Math.floor(Number(draft.server_port) || 0))),
        wg_mtu: Math.max(0, Math.min(65535, Math.floor(Number(draft.wg_mtu) || 0))),
        awg_keepalive: String(draft.awg_keepalive ?? ''),
        warp_mtu: Math.max(0, Math.min(65535, Math.floor(Number(draft.warp_mtu) || 0))),
        warp_server_port: Math.max(0, Math.min(65535, Math.floor(Number(draft.warp_server_port) || 0))),
        openvpn_mtu: Math.max(0, Math.min(65535, Math.floor(Number(draft.openvpn_mtu) || 0))),
        tor_socks_port: Math.max(0, Math.min(65535, Math.floor(Number(draft.tor_socks_port) || 0))),
        masque_mtu: Math.max(0, Math.min(65535, Math.floor(Number(draft.masque_mtu) || 0))),
        csqtt_server_port: Math.max(0, Math.min(65535, Math.floor(Number(draft.csqtt_server_port) || 0))),
        csqtt_raw_port: Math.max(0, Math.min(65535, Math.floor(Number(draft.csqtt_raw_port) || 0))),
        csqtt_wg_port: Math.max(0, Math.min(65535, Math.floor(Number(draft.csqtt_wg_port) || 0))),
        csqtt_local_port: Math.max(0, Math.min(65535, Math.floor(Number(draft.csqtt_local_port) || 0))),
        csqtt_workers: Math.max(0, Math.min(65535, Math.floor(Number(draft.csqtt_workers) || 0))),
        csqtt_mtu: Math.max(0, Math.min(65535, Math.floor(Number(draft.csqtt_mtu) || 0))),
        anytls_min_idle_session: Math.max(0, Math.floor(Number(draft.anytls_min_idle_session) || 0)),
        naive_insecure_concurrency: Math.max(0, Math.floor(Number(draft.naive_insecure_concurrency) || 0)),
        custom_device_headers: asBool(draft.custom_device_headers, false),
        desync_ttl: Math.max(0, Math.min(255, Math.floor(Number(draft.desync_ttl) || 0))),
        desync_repeats: Math.max(0, Math.min(255, Math.floor(Number(draft.desync_repeats) || 0))),
        desync_seqovl: Math.max(0, Math.min(65535, Math.floor(Number(draft.desync_seqovl) || 0))),
        desync_wsize: Math.max(0, Math.min(65535, Math.floor(Number(draft.desync_wsize) || 0))),
        desync_udplen: Math.max(0, Math.min(65535, Math.floor(Number(draft.desync_udplen) || 0))),
        desync_udp_repeats: Math.max(0, Math.min(255, Math.floor(Number(draft.desync_udp_repeats) || 0))),
        desync_udp_fake_ttl: Math.max(0, Math.min(255, Math.floor(Number(draft.desync_udp_fake_ttl) || 0))),
        desync_udp_keep_socket: draft.desync_udp_keep_socket === '1' || draft.desync_udp_keep_socket === true ? '1' : '',
        amnezia_premium_countries: parseStringList(draft.amnezia_premium_countries).slice(0, 3),
      };
      // Strip non-OutboundSource / legacy alias keys so serde never rejects duplicate fields.
      for (const dropped of [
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
      ]) {
        delete payload[dropped];
      }
      if (payload.amnezia_premium_meta === null) {
        delete payload.amnezia_premium_meta;
      }
      const resp = await endpoints.sources.save(payload);
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Не удалось сохранить источник', 'Failed to save source')));
        return;
      }
      showToast(
        isNew ? tr('Источник создан', 'Source created') : tr('Источник сохранён', 'Source saved'),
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
          {tr('Основное', 'General')}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={modalTab === 'advanced'}
          class={`ty-tab${modalTab === 'advanced' ? ' is-active' : ''}`}
          data-outbound-tab="advanced"
          onClick={() => setModalTab('advanced')}
        >
          {tr('Расширенные и подписки', 'Advanced & Subscriptions')}
        </button>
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

      {modalTab === 'advanced' && (
        <div class="ty-stack" data-outbound-advanced-tab>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>merged_subscription_ids</span><input type="text" class="ty-input mono" value={parseStringList(draft.merged_subscription_ids).join(', ')} onInput={(e) => patch({ merged_subscription_ids: parseStringList((e.currentTarget as HTMLInputElement).value) })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>subscription_update_jitter</span><input type="text" class="ty-input mono" value={asString(draft.subscription_update_jitter)} placeholder="15m" onInput={(e) => patch({ subscription_update_jitter: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>urltest_idle_timeout</span><input type="text" class="ty-input mono" value={asString(draft.urltest_idle_timeout)} placeholder="30m" onInput={(e) => patch({ urltest_idle_timeout: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>tls_fingerprint (uTLS)</span><input type="text" class="ty-input mono" value={asString(draft.tls_fingerprint)} placeholder="chrome" onInput={(e) => patch({ tls_fingerprint: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>tls_fragment_mode</span><input type="text" class="ty-input mono" value={asString(draft.tls_fragment_mode)} onInput={(e) => patch({ tls_fragment_mode: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>tcp_fragment_length</span><input type="text" class="ty-input mono" value={asString(draft.tcp_fragment_length)} onInput={(e) => patch({ tcp_fragment_length: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>tcp_fragment_delay</span><input type="text" class="ty-input mono" value={asString(draft.tcp_fragment_delay)} onInput={(e) => patch({ tcp_fragment_delay: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>subscription_filter_include_keywords</span><input type="text" class="ty-input mono" value={parseStringList(draft.subscription_filter_include_keywords).join(', ')} onInput={(e) => patch({ subscription_filter_include_keywords: parseStringList((e.currentTarget as HTMLInputElement).value) })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>subscription_filter_exclude_keywords</span><input type="text" class="ty-input mono" value={parseStringList(draft.subscription_filter_exclude_keywords).join(', ')} onInput={(e) => patch({ subscription_filter_exclude_keywords: parseStringList((e.currentTarget as HTMLInputElement).value) })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>include_protocols</span><input type="text" class="ty-input mono" value={parseStringList(draft.include_protocols).join(', ')} onInput={(e) => patch({ include_protocols: parseStringList((e.currentTarget as HTMLInputElement).value) })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>exclude_protocols</span><input type="text" class="ty-input mono" value={parseStringList(draft.exclude_protocols).join(', ')} onInput={(e) => patch({ exclude_protocols: parseStringList((e.currentTarget as HTMLInputElement).value) })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>bind_interface</span><input type="text" class="ty-input mono" value={asString(draft.bind_interface)} onInput={(e) => patch({ bind_interface: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>server_interfaces</span><input type="text" class="ty-input mono" value={parseStringList(draft.server_interfaces).join(', ')} onInput={(e) => patch({ server_interfaces: parseStringList((e.currentTarget as HTMLInputElement).value) })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>download_via_proxy_section</span><input type="text" class="ty-input mono" value={asString(draft.download_via_proxy_section)} onInput={(e) => patch({ download_via_proxy_section: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>outbound_detour_section</span><input type="text" class="ty-input mono" value={asString(draft.outbound_detour_section)} onInput={(e) => patch({ outbound_detour_section: (e.currentTarget as HTMLInputElement).value })} /></label>
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap', alignItems: 'center' }}>
            <label class="ty-row" style={{ gap: '4px', fontSize: '12px' }}><span>node_prefix_bg</span><input type="color" value={asString(draft.node_prefix_bg, '#2563eb')} onInput={(e) => patch({ node_prefix_bg: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-row" style={{ gap: '4px', fontSize: '12px' }}><span>node_prefix_color</span><input type="color" value={asString(draft.node_prefix_color, '#ffffff')} onInput={(e) => patch({ node_prefix_color: (e.currentTarget as HTMLInputElement).value })} /></label>
            <button type="button" class="btn btn-sm" onClick={() => patch({ hwid: `tachyon-${Math.random().toString(16).slice(2, 10)}` })}>{tr('Сгенерировать HWID', 'Generate HWID')}</button>
            <button type="button" class="btn btn-sm" onClick={() => void endpoints.sources.benchmark({ source_id: entityId(draft) }).then(() => showToast(tr('Замер запущен', 'Benchmark started'), 'success')).catch(() => showToast(tr('Ошибка замера', 'Benchmark failed'), 'error'))}>{tr('Замерить узлы', 'Benchmark nodes')}</button>
          </div>
          <Switch checked={asBool(draft.custom_device_headers, false)} label="custom_device_headers" onChange={(n) => patch({ custom_device_headers: n })} />
          {asBool(draft.custom_device_headers, false) && (
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: '8px' }}>
              {(['device_os', 'ver_os', 'device_model', 'device_locale', 'app_version', 'accept_language'] as const).map((k) => (
                <label key={k} class="ty-stack" style={{ gap: '4px' }}>
                  <span class="mono" style={{ fontSize: '11px' }}>{k}</span>
                  <input type="text" class="ty-input mono" data-field={k} value={asString(draft[k])} onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })} />
                </label>
              ))}
            </div>
          )}
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: '12px' }}>
            <Switch checked={asBool(draft.subscription_update_enabled, true)} label="subscription_update_enabled" onChange={(n) => patch({ subscription_update_enabled: n })} />
            <Switch checked={asBool(draft.download_via_proxy_enabled, false)} label="download_via_proxy_enabled" onChange={(n) => patch({ download_via_proxy_enabled: n })} />
            <Switch checked={asBool(draft.show_dashboard_metadata, true)} label="show_dashboard_metadata" onChange={(n) => patch({ show_dashboard_metadata: n })} />
            <Switch checked={asBool(draft.include_urltest_groups, false)} label="include_urltest_groups" onChange={(n) => patch({ include_urltest_groups: n })} />
            <Switch checked={asBool(draft.hide_urltest_group_outbounds, false)} label="hide_urltest_group_outbounds" onChange={(n) => patch({ hide_urltest_group_outbounds: n })} />
            <Switch checked={asBool(draft.hide_detour_outbounds, false)} label="hide_detour_outbounds" onChange={(n) => patch({ hide_detour_outbounds: n })} />
            <Switch checked={asBool(draft.tls_insecure, false)} label="tls_insecure" onChange={(n) => patch({ tls_insecure: n })} />
            <Switch checked={asBool(draft.outbound_detour_enabled, false)} label="outbound_detour_enabled" onChange={(n) => patch({ outbound_detour_enabled: n })} />
          </div>
        </div>
      )}

      {modalTab === 'general' && (
        <div class="ty-stack">
      <div style={{ display: 'flex', gap: '16px', flexWrap: 'wrap' }}>
        <Switch
          checked={asBool(draft.enabled, true)}
          label={tr('Включён', 'Enabled')}
          onChange={(next) => patch({ enabled: next })}
        />
        <Switch
          checked={asBool(draft.prefix_nodes, false)}
          label={tr('Добавлять префикс к узлам', 'Prefix node names')}
          onChange={(next) => patch({ prefix_nodes: next })}
        />
      </div>

      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Название источника', 'Source name')}</span>
          <input
            type="text"
            class="ty-input"
            data-field="name"
            value={asString(draft.name)}
            placeholder={tr('Например: Основная подписка', 'e.g. Primary subscription')}
            onInput={(e) => patch({ name: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>

        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Тип источника', 'Source type')}</span>
          <select
            class="ty-select"
            data-field="source_type"
            value={sourceType}
            onChange={(e) =>
              patch({ source_type: (e.currentTarget as HTMLSelectElement).value })
            }
          >
            {getSourceTypeChoices().map((choice) => (
              <option key={choice.value} value={choice.value}>
                {choice.label}
              </option>
            ))}
          </select>
        </label>

        {asBool(draft.prefix_nodes, false) && (
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Префикс', 'Prefix')}</span>
            <input
              type="text"
              class="ty-input"
              value={asString(draft.node_prefix)}
              placeholder="[EU]"
              onInput={(e) => patch({ node_prefix: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
        )}
      </div>

      {sourceType === 'subscription' && (
        <div class="ty-stack">
          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Ссылки подписок', 'Subscription URLs')}</span>
            <DynamicList
              values={parseStringList(draft.subscription_urls)}
              placeholder="https://example.com/sub"
              onChange={(next) => patch({ subscription_urls: next })}
            />
          </div>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))', gap: '10px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Интервал обновления', 'Update interval')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.subscription_update_interval, '24h')}
                onInput={(e) => patch({ subscription_update_interval: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>User-Agent</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.user_agent)}
                placeholder={tr('Авто', 'Auto')}
                onInput={(e) => patch({ user_agent: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>
          <div style={{ display: 'flex', gap: '14px', flexWrap: 'wrap' }}>
            <Switch
              checked={asBool(draft.subscription_insecure, false)}
              label={tr('Пропускать проверку TLS', 'Allow insecure TLS')}
              onChange={(next) => patch({ subscription_insecure: next })}
            />
            <Switch
              checked={asBool(draft.auto_hwid, true)}
              label={tr('Авто HWID', 'Auto HWID')}
              onChange={(next) => patch({ auto_hwid: next })}
            />
          </div>
        </div>
      )}

      {sourceType === 'proxy_links' && (
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>
            {tr('Ссылки прокси (по одной на строку)', 'Proxy links (one per line)')}
          </span>
          <textarea
            class="ty-input"
            rows={5}
            style={{ fontFamily: 'var(--mono)' }}
            value={parseStringList(draft.proxy_links).join('\n')}
            placeholder="vless://...&#10;hysteria2://..."
            onInput={(e) => patch({ proxy_links: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })}
          />
        </label>
      )}

      {sourceType === 'amnezia_premium' && (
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
      )}

      {sourceType === 'amnezia_config' && (
        <div class="ty-stack">
          <label class="btn btn-sm" style={{ cursor: 'pointer', alignSelf: 'flex-start' }}>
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
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Конфигурация AmneziaWG / WireGuard (.conf или vpn://)', 'AmneziaWG / WireGuard config (.conf or vpn://)')}
            </span>
            <textarea
              class="ty-input"
              rows={6}
              style={{ fontFamily: 'var(--mono)' }}
              value={asString(draft.amnezia_conf_text)}
              onInput={(e) => patch({ amnezia_conf_text: (e.currentTarget as HTMLTextAreaElement).value })}
            />
          </label>
          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Дополнительные конфиги (amnezia_configs)', 'Additional configs (amnezia_configs)')}
            </span>
            <DynamicList
              values={Array.isArray(draft.amnezia_configs) ? (draft.amnezia_configs as string[]) : []}
              placeholder="vpn://... или текст .conf"
              onChange={(items) => patch({ amnezia_configs: items })}
            />
          </div>
        </div>
      )}

      {(sourceType === 'awg' || sourceType === 'wireguard') && (
        <div class="ty-stack" data-outbound-awg-block>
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
                  void file.text().then((txt) => patch({ amnezia_conf_text: txt }));
                  inp.value = '';
                }}
              />
            </label>
            <button type="button" class="btn btn-sm" disabled={warpBusy} onClick={() => void handleWarpRegister()}>
              {tr('Сгенерировать WARP', 'Generate WARP')}
            </button>
          </div>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>wg_endpoint</span>
              <input type="text" class="ty-input mono" data-field="wg_endpoint" value={asString(draft.wg_endpoint)} placeholder="1.2.3.4:51820" onInput={(e) => patch({ wg_endpoint: (e.currentTarget as HTMLInputElement).value })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>wg_local_address</span>
              <input type="text" class="ty-input mono" data-field="wg_local_address" value={asString(draft.wg_local_address)} placeholder="10.0.0.2/32" onInput={(e) => patch({ wg_local_address: (e.currentTarget as HTMLInputElement).value })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>wg_private_key</span>
              <input type="text" class="ty-input mono" data-field="wg_private_key" value={asString(draft.wg_private_key)} onInput={(e) => patch({ wg_private_key: (e.currentTarget as HTMLInputElement).value })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>wg_peer_public_key</span>
              <input type="text" class="ty-input mono" data-field="wg_peer_public_key" value={asString(draft.wg_peer_public_key)} onInput={(e) => patch({ wg_peer_public_key: (e.currentTarget as HTMLInputElement).value })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>wg_preshared_key</span>
              <input type="text" class="ty-input mono" value={asString(draft.wg_preshared_key)} onInput={(e) => patch({ wg_preshared_key: (e.currentTarget as HTMLInputElement).value })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>wg_mtu</span>
              <input type="number" class="ty-input" value={asNumber(draft.wg_mtu, 1280)} onInput={(e) => patch({ wg_mtu: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>awg_keepalive</span>
              <input type="text" class="ty-input mono" value={asString(draft.awg_keepalive, '25')} onInput={(e) => patch({ awg_keepalive: (e.currentTarget as HTMLInputElement).value })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>wg_reserved</span>
              <input type="text" class="ty-input mono" value={asString(draft.wg_reserved)} onInput={(e) => patch({ wg_reserved: (e.currentTarget as HTMLInputElement).value })} />
            </label>
          </div>
          {sourceType === 'awg' && (
            <>
              <div class="ty-row" style={{ gap: '12px', flexWrap: 'wrap', alignItems: 'center' }}>
                <Select value={asString(draft.awg_version, '2.0')} onChange={(v) => patch({ awg_version: v })} options={[{ value: '2.0', label: 'AWG 2.0' }, { value: '3.0', label: 'AWG 3.0' }, { value: '3.1', label: 'AWG 3.1' }]} />
                <Switch checked={asBool(draft.awg_random_trailers, false)} label="awg_random_trailers" onChange={(n) => patch({ awg_random_trailers: n })} />
                <Switch checked={asBool(draft.awg_disable_cookies, false)} label="awg_disable_cookies" onChange={(n) => patch({ awg_disable_cookies: n })} />
              </div>
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(100px, 1fr))', gap: '8px' }}>
                {(['awg_jc', 'awg_jmin', 'awg_jmax', 'awg_s1', 'awg_s2', 'awg_s3', 'awg_s4'] as const).map((field) => (
                  <label key={field} class="ty-stack" style={{ gap: '4px' }}>
                    <span style={{ fontSize: '11.5px' }}>{field.replace('awg_', '').toUpperCase()}</span>
                    <input type="number" class="ty-input" value={asNumber(draft[field], 0) || ''} onInput={(e) => patch({ [field]: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
                  </label>
                ))}
                {(['awg_h1', 'awg_h2', 'awg_h3', 'awg_h4', 'awg_i1', 'awg_i2', 'awg_i3', 'awg_i4', 'awg_i5'] as const).map((field) => (
                  <label key={field} class="ty-stack" style={{ gap: '4px' }}>
                    <span style={{ fontSize: '11.5px' }}>{field.replace('awg_', '').toUpperCase()}</span>
                    <input type="text" class="ty-input mono" value={asString(draft[field])} onInput={(e) => patch({ [field]: (e.currentTarget as HTMLInputElement).value })} />
                  </label>
                ))}
              </div>
            </>
          )}
        </div>
      )}

      {sourceType === 'warp' && (
        <div class="ty-stack">
          <div>
            <button
              type="button"
              class="btn btn-primary btn-sm"
              disabled={warpBusy}
              onClick={() => void handleWarpRegister()}
            >
              <IconSparkles size={13} />
              <span>
                {warpBusy
                  ? tr('Регистрация…', 'Registering…')
                  : tr('Зарегистрировать WARP в 1 клик', '1-click WARP registration')}
              </span>
            </button>
          </div>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(200px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Device ID</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.warp_device_id)}
                onInput={(e) => patch({ warp_device_id: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Server</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.warp_server)}
                placeholder="engage.cloudflareclient.com"
                onInput={(e) => patch({ warp_server: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Port</span>
              <input
                type="number"
                class="ty-input"
                value={asNumber(draft.warp_server_port, 0) || ''}
                placeholder="2408"
                onInput={(e) => patch({ warp_server_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
            {(['warp_reserved', 'warp_fake_packets', 'warp_fake_packets_size', 'warp_fake_packets_delay', 'warp_fake_packets_mode'] as const).map((k) => (
              <label key={k} class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>{k}</span><input type="text" class="ty-input mono" value={asString(draft[k])} onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })} /></label>
            ))}
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>warp_mtu</span><input type="number" class="ty-input" value={asNumber(draft.warp_mtu, 1280)} onInput={(e) => patch({ warp_mtu: Number((e.currentTarget as HTMLInputElement).value) || 0 })} /></label>
          </div>
        </div>
      )}

      {/* @tachyon-full-only:start */}
      {sourceType === 'warp_auto' && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(min(100%, 160px), 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Протокол WARP Auto', 'WARP Auto protocol')}</span>
              <Select
                value={asString(draft.warp_auto_protocol, 'auto')}
                onChange={(val) => patch({ warp_auto_protocol: val })}
                options={[
                  { value: 'auto', label: 'Auto' },
                  { value: 'awg', label: 'AmneziaWG' },
                  { value: 'masque', label: 'MASQUE' },
                ]}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Количество слотов', 'Slot count')}</span>
              <input
                type="number"
                min={1}
                max={10}
                class="ty-input"
                value={asNumber(draft.warp_auto_count, 3)}
                onInput={(e) => patch({ warp_auto_count: Number((e.currentTarget as HTMLInputElement).value) || 1 })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Интервал (мин)', 'Interval (min)')}</span>
              <input
                type="number"
                min={0}
                max={10080}
                class="ty-input"
                value={asNumber(draft.warp_auto_interval_mins, 60)}
                onInput={(e) => {
                  const raw = (e.currentTarget as HTMLInputElement).value.trim();
                  if (raw === '') {
                    patch({ warp_auto_interval_mins: 0 });
                    return;
                  }
                  const n = Math.trunc(Number(raw));
                  if (Number.isFinite(n)) {
                    patch({ warp_auto_interval_mins: Math.max(0, Math.min(10080, n)) });
                  }
                }}
              />
              <span class="ty-muted" style={{ fontSize: '11px' }}>
                {tr('0 — вручную, либо 15–10080 мин', '0 = manual, or 15–10080 min')}
              </span>
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Режим совпадения', 'Match mode')}</span>
              <Select
                value={asString(draft.warp_auto_match_mode, 'and').toLowerCase() === 'any' ? 'any' : 'and'}
                onChange={(val) => patch({ warp_auto_match_mode: val })}
                options={[
                  { value: 'and', label: tr('Все сервисы', 'All services') },
                  { value: 'any', label: tr('Любой сервис', 'Any service') },
                ]}
              />
            </label>
          </div>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(min(100%, 200px), 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Сервисы (через запятую)', 'Services (comma-separated)')}</span>
              <input
                type="text"
                class="ty-input"
                placeholder="youtube, discord, telegram"
                value={Array.isArray(draft.warp_auto_services) ? (draft.warp_auto_services as string[]).join(', ') : ''}
                onInput={(e) =>
                  patch({ warp_auto_services: parseStringList((e.currentTarget as HTMLInputElement).value) })
                }
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('URL проверки', 'Custom probe URL')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.warp_auto_check_custom_url)}
                placeholder="https://www.gstatic.com/generate_204"
                onInput={(e) => patch({ warp_auto_check_custom_url: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>
          <div class="ty-row" style={{ flexWrap: 'wrap', gap: '12px' }}>
            <Switch
              checked={asBool(draft.warp_auto_check_youtube, false)}
              label="YouTube"
              onChange={(next) => patch({ warp_auto_check_youtube: next })}
            />
            <Switch
              checked={asBool(draft.warp_auto_check_discord, false)}
              label="Discord"
              onChange={(next) => patch({ warp_auto_check_discord: next })}
            />
            <Switch
              checked={asBool(draft.warp_auto_check_telegram, false)}
              label="Telegram"
              onChange={(next) => patch({ warp_auto_check_telegram: next })}
            />
            <Switch
              checked={asBool(draft.warp_auto_replace_degraded, false)}
              label={tr('Заменять деградировавшие слоты', 'Replace degraded slots')}
              onChange={(next) => patch({ warp_auto_replace_degraded: next })}
            />
            <Switch
              checked={asBool(draft.warp_auto_conservative, false)}
              label="warp_auto_conservative"
              onChange={(next) => patch({ warp_auto_conservative: next })}
            />
          </div>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>warp_auto_resource_tier</span><input type="text" class="ty-input mono" value={asString(draft.warp_auto_resource_tier)} onInput={(e) => patch({ warp_auto_resource_tier: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>warp_auto_scanner</span><input type="text" class="ty-input mono" value={asString(draft.warp_auto_scanner)} onInput={(e) => patch({ warp_auto_scanner: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>warp_auto_min_data_kb</span><input type="number" class="ty-input" value={asNumber(draft.warp_auto_min_data_kb, 0) || ''} onInput={(e) => patch({ warp_auto_min_data_kb: Number((e.currentTarget as HTMLInputElement).value) || 0 })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>warp_auto_sni</span><input type="text" class="ty-input mono" value={asString(draft.warp_auto_sni)} onInput={(e) => patch({ warp_auto_sni: (e.currentTarget as HTMLInputElement).value })} /></label>
            {(['warp_auto_include_colos', 'warp_auto_exclude_colos', 'warp_auto_include_colo_countries', 'warp_auto_exclude_colo_countries', 'warp_auto_include_exit_countries', 'warp_auto_exclude_exit_countries'] as const).map((k) => (
              <label key={k} class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>{k}</span><input type="text" class="ty-input mono" value={parseStringList(draft[k]).join(', ')} onInput={(e) => patch({ [k]: parseStringList((e.currentTarget as HTMLInputElement).value) })} /></label>
            ))}
          </div>
          <LazyWarpAutoSlotsPanel sourceId={entityId(draft)} />
        </div>
      )}
      {/* @tachyon-full-only:end */}

      {sourceType === 'fptn' && (
        <div class="ty-stack">
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Токен доступа FPTN (fptn://)', 'FPTN access token (fptn://)')}
            </span>
            <textarea
              class="ty-input"
              data-field="fptn_access_token"
              rows={3}
              style={{ fontFamily: 'var(--mono)' }}
              value={asString(draft.fptn_access_token)}
              placeholder="fptn://..."
              onInput={(e) => patch({ fptn_access_token: (e.currentTarget as HTMLTextAreaElement).value })}
            />
          </label>
          <div style={{ display: 'flex', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
            <button
              type="button"
              class="btn btn-sm"
              disabled={fptnBusy}
              onClick={() => void handleDecodeFptn()}
            >
              {fptnBusy ? tr('Декодирование…', 'Decoding…') : tr('Декодировать токен', 'Decode token')}
            </button>
            <input
              type="text"
              class="ty-input"
              style={{ flex: '1 1 180px' }}
              placeholder={tr('SNI (необязательно)', 'SNI (optional)')}
              value={asString(draft.fptn_sni)}
              onInput={(e) => patch({ fptn_sni: (e.currentTarget as HTMLInputElement).value })}
            />
            <Select
              value={asString(draft.bypass_method || draft.fptn_bypass_method, 'obfuscation')}
              onChange={(val) => patch({ bypass_method: val, fptn_bypass_method: val })}
              options={[
                { value: 'obfuscation', label: 'Obfuscation' },
                { value: 'sni_reality', label: 'SNI Reality' },
                { value: 'none', label: 'Direct TLS' },
              ]}
            />
            <input
              type="text"
              class="ty-input mono"
              style={{ flex: '1 1 150px' }}
              placeholder="preferred_server"
              value={asString(draft.preferred_server || draft.fptn_preferred_server)}
              onInput={(e) => {
                const v = (e.currentTarget as HTMLInputElement).value;
                patch({ preferred_server: v, fptn_preferred_server: v });
              }}
            />
          </div>
          {fptnServers.length > 0 && (
            <div class="ty-stack" style={{ gap: '4px', padding: '8px 10px', borderRadius: 'var(--r-btn)', border: '1px solid var(--border)', background: 'var(--bg)' }}>
              <strong style={{ fontSize: '12px' }}>
                {tr(`Серверы из токена (${fptnServers.length})`, `Decoded servers (${fptnServers.length})`)}
              </strong>
              {fptnServers.map((srv, idx) => (
                <div key={`${srv.name}-${idx}`} style={{ fontSize: '12px', fontFamily: 'var(--mono)' }}>
                  {srv.name} — {srv.host}:{srv.port}
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {DIRECT_PROTOCOLS.has(sourceType) && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Сервер', 'Server')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="server"
                value={asString(draft.server)}
                placeholder="example.com"
                onInput={(e) => patch({ server: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Порт', 'Port')}</span>
              <input
                type="number"
                class="ty-input"
                data-field="server_port"
                value={asNumber(draft.server_port, 443)}
                onInput={(e) => patch({ server_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>UUID / Password</span>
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
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Логин (username)', 'Username')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="username"
                value={asString(draft.username)}
                onInput={(e) => patch({ username: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Метод / шифр (method)', 'Method / Cipher')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="method"
                value={asString(draft.method)}
                placeholder="2022-blake3-aes-128-gcm"
                onInput={(e) => patch({ method: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Flow</span>
              <input
                type="text"
                class="ty-input"
                data-field="flow"
                value={asString(draft.flow)}
                placeholder="xtls-rprx-vision"
                onInput={(e) => patch({ flow: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>SNI</span>
              <input
                type="text"
                class="ty-input"
                data-field="sni"
                value={asString(draft.sni)}
                onInput={(e) => patch({ sni: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Транспорт', 'Transport')}</span>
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
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Путь транспорта (path)', 'Transport path')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="transport_path"
                value={asString(draft.transport_path)}
                onInput={(e) => patch({ transport_path: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Заголовок Host (transport_host)', 'Transport host')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="transport_host"
                value={asString(draft.transport_host)}
                onInput={(e) => patch({ transport_host: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Reality Public Key</span>
              <input
                type="text"
                class="ty-input"
                data-field="reality_public_key"
                value={asString(draft.reality_public_key)}
                onInput={(e) =>
                  patch({ reality_public_key: (e.currentTarget as HTMLInputElement).value })
                }
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Reality Short ID</span>
              <input
                type="text"
                class="ty-input"
                data-field="reality_short_id"
                value={asString(draft.reality_short_id)}
                onInput={(e) =>
                  patch({ reality_short_id: (e.currentTarget as HTMLInputElement).value })
                }
              />
            </label>
          </div>
          <Switch
            checked={asBool(draft.insecure, false)}
            label={tr('Пропускать проверку TLS (insecure)', 'Allow insecure TLS')}
            onChange={(next) => patch({ insecure: next })}
          />
          {sourceType === 'anytls' && (
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))', gap: '8px' }}>
              {(['anytls_alpn', 'anytls_idle_session_check_interval', 'anytls_idle_session_timeout'] as const).map((k) => (
                <label key={k} class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>{k}</span><input type="text" class="ty-input mono" value={Array.isArray(draft[k]) ? (draft[k] as string[]).join(', ') : asString(draft[k])} onInput={(e) => patch({ [k]: k === 'anytls_alpn' ? parseStringList((e.currentTarget as HTMLInputElement).value) : (e.currentTarget as HTMLInputElement).value })} /></label>
              ))}
              <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>anytls_min_idle_session</span><input type="number" min={0} class="ty-input ty-tabnum" data-field="anytls_min_idle_session" value={asNumber(draft.anytls_min_idle_session, 0) || ''} onInput={(e) => patch({ anytls_min_idle_session: Math.max(0, Math.floor(Number((e.currentTarget as HTMLInputElement).value) || 0)) })} /></label>
            </div>
          )}
          {sourceType === 'snell' && (
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(160px, 1fr))', gap: '8px' }}>
              <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>snell_version</span><input type="number" class="ty-input" value={asNumber(draft.snell_version, 4)} onInput={(e) => patch({ snell_version: Number((e.currentTarget as HTMLInputElement).value) || 4 })} /></label>
              <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>snell_obfs</span><input type="text" class="ty-input mono" value={asString(draft.snell_obfs)} onInput={(e) => patch({ snell_obfs: (e.currentTarget as HTMLInputElement).value })} /></label>
              <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>snell_obfs_host</span><input type="text" class="ty-input mono" value={asString(draft.snell_obfs_host)} onInput={(e) => patch({ snell_obfs_host: (e.currentTarget as HTMLInputElement).value })} /></label>
              <Switch checked={asBool(draft.snell_uot, false)} label="snell_uot" onChange={(n) => patch({ snell_uot: n })} />
            </div>
          )}
          {sourceType === 'mieru' && (
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(160px, 1fr))', gap: '8px' }}>
              {(['mieru_transport', 'mieru_multiplexing', 'mieru_handshake_mode'] as const).map((k) => (
                <label key={k} class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>{k}</span><input type="text" class="ty-input mono" value={asString(draft[k])} onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })} /></label>
              ))}
            </div>
          )}
          {sourceType === 'naive' && (
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(160px, 1fr))', gap: '8px' }}>
              <Switch checked={asBool(draft.naive_quic, false)} label="naive_quic" onChange={(n) => patch({ naive_quic: n })} />
              <Switch checked={asBool(draft.naive_udp_over_tcp, false)} label="naive_udp_over_tcp" onChange={(n) => patch({ naive_udp_over_tcp: n })} />
              {(['naive_quic_congestion_control', 'naive_extra_headers'] as const).map((k) => (
                <label key={k} class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>{k}</span><input type="text" class="ty-input mono" value={asString(draft[k])} onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })} /></label>
              ))}
              <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>naive_insecure_concurrency</span><input type="number" min={0} class="ty-input ty-tabnum" data-field="naive_insecure_concurrency" value={asNumber(draft.naive_insecure_concurrency, 0) || ''} onInput={(e) => patch({ naive_insecure_concurrency: Math.max(0, Math.floor(Number((e.currentTarget as HTMLInputElement).value) || 0)) })} /></label>
            </div>
          )}
          {sourceType === 'shadowtls' && (
            <label class="ty-stack" style={{ gap: '4px', maxWidth: '160px' }}><span class="mono" style={{ fontSize: '11px' }}>shadowtls_version</span><input type="number" class="ty-input" value={asNumber(draft.shadowtls_version, 3)} onInput={(e) => patch({ shadowtls_version: Number((e.currentTarget as HTMLInputElement).value) || 3 })} /></label>
          )}
          {sourceType === 'trusttunnel' && (
            <div style={{ display: 'flex', gap: '12px', flexWrap: 'wrap' }}>
              <Switch checked={asBool(draft.trusttunnel_quic, false)} label="trusttunnel_quic" onChange={(n) => patch({ trusttunnel_quic: n })} />
              <Switch checked={asBool(draft.trusttunnel_health_check, false)} label="trusttunnel_health_check" onChange={(n) => patch({ trusttunnel_health_check: n })} />
            </div>
          )}
          {sourceType === 'tewfai' && (
            <div class="ty-stack" style={{ gap: '8px' }}>
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(160px, 1fr))', gap: '8px' }}>
                {(['tewfai_transport', 'tewfai_inner_cipher', 'tewfai_morph_profile'] as const).map((k) => (
                  <label key={k} class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>{k}</span><input type="text" class="ty-input mono" value={asString(draft[k])} onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })} /></label>
                ))}
              </div>
              <div style={{ display: 'flex', gap: '12px', flexWrap: 'wrap' }}>
                <Switch checked={asBool(draft.tewfai_desync_enabled, false)} label="tewfai_desync_enabled" onChange={(n) => patch({ tewfai_desync_enabled: n })} />
              </div>
            </div>
          )}
        </div>
      )}

      {sourceType === 'openconnect' && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Сервер', 'Server')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="server"
                value={asString(draft.server)}
                onInput={(e) => patch({ server: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Порт', 'Port')}</span>
              <input
                type="number"
                class="ty-input"
                value={asNumber(draft.server_port, 443)}
                onInput={(e) => patch({ server_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Протокол OpenConnect', 'OpenConnect protocol')}</span>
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
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Authgroup</span>
              <input
                type="text"
                class="ty-input"
                data-field="openconnect_authgroup"
                value={asString(draft.openconnect_authgroup)}
                onInput={(e) => patch({ openconnect_authgroup: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Логин', 'Username')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.username)}
                onInput={(e) => patch({ username: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Пароль', 'Password')}</span>
              <input
                type="password"
                class="ty-input"
                value={asString(draft.password)}
                onInput={(e) => patch({ password: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Servercert (pin-sha256)</span>
              <input
                type="text"
                class="ty-input"
                data-field="openconnect_servercert"
                value={asString(draft.openconnect_servercert)}
                onInput={(e) => patch({ openconnect_servercert: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>
          <div style={{ display: 'flex', gap: '14px', flexWrap: 'wrap' }}>
            <Switch
              checked={asBool(draft.openconnect_no_dtls, false)}
              label={tr('Отключить DTLS', 'Disable DTLS')}
              onChange={(next) => patch({ openconnect_no_dtls: next })}
            />
            <Switch
              checked={asBool(draft.openconnect_hip_report, false)}
              label="HIP report"
              onChange={(next) => patch({ openconnect_hip_report: next })}
            />
          </div>
        </div>
      )}

      {(sourceType === 'csqtt' || sourceType === 'wdtt') && (
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{tr('Сервер', 'Server')}</span>
            <input
              type="text"
              class="ty-input"
              data-field="csqtt_server"
              value={asString(draft.csqtt_server)}
              onInput={(e) => patch({ csqtt_server: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{tr('Порт', 'Port')}</span>
            <input
              type="number"
              class="ty-input"
              value={asNumber(draft.csqtt_server_port, 0) || ''}
              onInput={(e) => patch({ csqtt_server_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{tr('Пароль', 'Password')}</span>
            <input
              type="password"
              class="ty-input"
              value={asString(draft.csqtt_password)}
              onInput={(e) => patch({ csqtt_password: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{tr('Режим', 'Mode')}</span>
            <input
              type="text"
              class="ty-input"
              value={asString(draft.csqtt_mode)}
              onInput={(e) => patch({ csqtt_mode: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>Obfs</span>
            <input
              type="text"
              class="ty-input"
              value={asString(draft.csqtt_obfs)}
              onInput={(e) => patch({ csqtt_obfs: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>URI</span>
            <input
              type="text"
              class="ty-input"
              value={asString(draft.csqtt_uri)}
              onInput={(e) => patch({ csqtt_uri: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>Workers</span>
            <input
              type="number"
              class="ty-input"
              value={asNumber(draft.csqtt_workers, 0) || ''}
              onInput={(e) => patch({ csqtt_workers: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>MTU</span>
            <input
              type="number"
              class="ty-input"
              value={asNumber(draft.csqtt_mtu, 0) || ''}
              onInput={(e) => patch({ csqtt_mtu: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
            />
          </label>
          {(['csqtt_raw_port', 'csqtt_wg_port', 'csqtt_local_port'] as const).map((k) => (
            <label key={k} class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>{k}</span><input type="number" min={0} max={65535} class="ty-input mono ty-tabnum" data-field={k} value={asNumber(draft[k], 0) || ''} onInput={(e) => patch({ [k]: Math.max(0, Math.min(65535, Math.floor(Number((e.currentTarget as HTMLInputElement).value) || 0))) })} /></label>
          ))}
          {(['csqtt_hashes', 'csqtt_turn_server'] as const).map((k) => (
            <label key={k} class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>{k}</span><input type="text" class="ty-input mono" value={Array.isArray(draft[k]) ? (draft[k] as string[]).join(', ') : asString(draft[k])} onInput={(e) => patch({ [k]: k === 'csqtt_hashes' ? parseStringList((e.currentTarget as HTMLInputElement).value) : (e.currentTarget as HTMLInputElement).value })} /></label>
          ))}
        </div>
      )}

      {sourceType === 'mtproto' && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Сервер', 'Server')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="server"
                value={asString(draft.server)}
                onInput={(e) => patch({ server: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Порт', 'Port')}</span>
              <input
                type="number"
                class="ty-input"
                value={asNumber(draft.server_port, 443)}
                onInput={(e) => patch({ server_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Secret</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.password)}
                onInput={(e) => patch({ password: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Транспорт MTProto', 'MTProto transport')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.mtproto_transport)}
                onInput={(e) => patch({ mtproto_transport: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>WS Path</span>
              <input
                type="text"
                class="ty-input"
                data-field="mtproto_ws_path"
                value={asString(draft.mtproto_ws_path)}
                onInput={(e) => patch({ mtproto_ws_path: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>WS Fallback</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.mtproto_ws_fallback)}
                onInput={(e) => patch({ mtproto_ws_fallback: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>DC IPs</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.mtproto_ws_dc_ips)}
                onInput={(e) => patch({ mtproto_ws_dc_ips: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>
          <Switch
            checked={asBool(draft.mtproto_telegram_ws, false)}
            label={tr('Режим Telegram WebSocket Proxy', 'Telegram WebSocket Proxy mode')}
            onChange={(next) => patch({ mtproto_telegram_ws: next })}
          />
        </div>
      )}

      {sourceType === 'openvpn' && (
        <div class="ty-stack">
          <label class="btn btn-sm" style={{ cursor: 'pointer', alignSelf: 'flex-start' }}>
            {tr('Загрузить .ovpn', 'Load .ovpn')}
            <input
              type="file"
              accept=".ovpn,.conf,.txt"
              hidden
              onChange={(e) => {
                const inp = e.currentTarget as HTMLInputElement;
                const file = inp.files?.[0];
                if (!file) return;
                void file.text().then((txt) => patch({ openvpn_config: txt }));
                inp.value = '';
              }}
            />
          </label>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(160px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>server</span><input type="text" class="ty-input mono" value={asString(draft.server)} onInput={(e) => patch({ server: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>server_port</span><input type="number" min={0} max={65535} class="ty-input ty-tabnum" value={asNumber(draft.server_port, 1194)} onInput={(e) => patch({ server_port: Math.max(0, Math.min(65535, Math.floor(Number((e.currentTarget as HTMLInputElement).value) || 0))) })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>username</span><input type="text" class="ty-input mono" value={asString(draft.username)} onInput={(e) => patch({ username: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>password</span><input type="password" class="ty-input mono" value={asString(draft.password)} onInput={(e) => patch({ password: (e.currentTarget as HTMLInputElement).value })} /></label>
            {(['openvpn_proto', 'openvpn_cipher', 'openvpn_auth', 'openvpn_key_direction'] as const).map((k) => (
              <label key={k} class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>{k}</span><input type="text" class="ty-input mono" value={asString(draft[k])} onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })} /></label>
            ))}
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>openvpn_mtu</span><input type="number" class="ty-input" value={asNumber(draft.openvpn_mtu, 0) || ''} onInput={(e) => patch({ openvpn_mtu: Number((e.currentTarget as HTMLInputElement).value) || 0 })} /></label>
          </div>
          <textarea
            class="ty-input"
            rows={5}
            style={{ fontFamily: 'var(--mono)' }}
            value={asString(draft.openvpn_config)}
            onInput={(e) => patch({ openvpn_config: (e.currentTarget as HTMLTextAreaElement).value })}
          />
        </div>
      )}

      {sourceType === 'masque' && (
        <div class="ty-stack">
          <label class="btn btn-sm" style={{ cursor: 'pointer', alignSelf: 'flex-start' }}>
            {tr('Импорт usque JSON', 'Import usque JSON')}
            <input
              type="file"
              accept=".json,application/json"
              hidden
              onChange={(e) => {
                const inp = e.currentTarget as HTMLInputElement;
                const file = inp.files?.[0];
                if (!file) return;
                void file.text().then((txt) => {
                  try {
                    const obj = JSON.parse(txt) as Record<string, unknown>;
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
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
            {(['masque_uri', 'masque_sni', 'masque_profile', 'masque_vhttp_mode', 'masque_private_key', 'masque_public_key', 'masque_local_address', 'masque_ipv6'] as const).map((k) => (
              <label key={k} class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px' }} class="mono">{k}</span>
                <input type="text" class="ty-input mono" value={asString(draft[k])} onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })} />
              </label>
            ))}
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>MTU</span>
              <input type="number" class="ty-input" value={asNumber(draft.masque_mtu, 0) || ''} onInput={(e) => patch({ masque_mtu: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
            </label>
          </div>
          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{tr('Дополнительные конфиги (masque_configs)', 'Additional configs (masque_configs)')}</span>
            <DynamicList
              values={Array.isArray(draft.masque_configs) ? (draft.masque_configs as string[]) : []}
              placeholder="masque://..."
              onChange={(items) => patch({ masque_configs: items })}
            />
          </div>
        </div>
      )}

      {sourceType === 'tailscale' && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Auth Key</span>
              <input type="text" class="ty-input" value={asString(draft.tailscale_auth_key)} onInput={(e) => patch({ tailscale_auth_key: (e.currentTarget as HTMLInputElement).value })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Hostname</span>
              <input type="text" class="ty-input" value={asString(draft.tailscale_hostname)} onInput={(e) => patch({ tailscale_hostname: (e.currentTarget as HTMLInputElement).value })} />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Exit Node</span>
              <input type="text" class="ty-input" value={asString(draft.tailscale_use_exit_node)} onInput={(e) => patch({ tailscale_use_exit_node: (e.currentTarget as HTMLInputElement).value })} />
            </label>
          </div>
          <div style={{ display: 'flex', gap: '12px', flexWrap: 'wrap' }}>
            {(['tailscale_accept_routes', 'tailscale_accept_dns', 'tailscale_exit_node_allow_lan_access', 'tailscale_ephemeral'] as const).map((k) => (
              <Switch key={k} checked={asBool(draft[k], false)} label={k} onChange={(n) => patch({ [k]: n })} />
            ))}
          </div>
        </div>
      )}

      {sourceType === 'tor' && (
        <div class="ty-stack">
          <label class="ty-stack" style={{ gap: '4px', maxWidth: '180px' }}>
            <span style={{ fontSize: '12px' }}>SOCKS5 Port</span>
            <input
              type="number"
              class="ty-input"
              value={asNumber(draft.tor_socks_port, 9050)}
              onInput={(e) => patch({ tor_socks_port: Number((e.currentTarget as HTMLInputElement).value) || 9050 })}
            />
          </label>
          <DynamicList
            values={parseStringList(draft.tor_bridges)}
            placeholder="obfs4 ..."
            onChange={(next) => patch({ tor_bridges: next })}
          />
        </div>
      )}

      {sourceType === 'desync' && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Пресет Desync', 'Desync preset')}</span>
              <Select
                value={asString(draft.desync_preset, 'auto')}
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
                value={asString(draft.desync_split_pos, 'midsld')}
                onInput={(e) => patch({ desync_split_pos: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>TTL (desync_ttl)</span>
              <input
                type="number"
                min={0}
                max={64}
                class="ty-input"
                data-field="desync_ttl"
                value={asNumber(draft.desync_ttl, 0) || ''}
                onInput={(e) => patch({ desync_ttl: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Fake SNI</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.desync_fake_sni)}
                onInput={(e) => patch({ desync_fake_sni: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            {(['desync_repeats', 'desync_split_delay_ms', 'desync_seqovl', 'desync_wsize', 'desync_udplen', 'desync_udp_repeats', 'desync_udp_fake_ttl'] as const).map((k) => (
              <label key={k} class="ty-stack" style={{ gap: '4px' }}>
                <span class="mono" style={{ fontSize: '11px' }}>{k}</span>
                <input type="number" min={0} class="ty-input" value={asNumber(draft[k], 0) || ''} onInput={(e) => patch({ [k]: Number((e.currentTarget as HTMLInputElement).value) || 0 })} />
              </label>
            ))}
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>desync_udp_fake_payload</span><input type="text" class="ty-input mono" value={asString(draft.desync_udp_fake_payload)} onInput={(e) => patch({ desync_udp_fake_payload: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>desync_udp_out_range</span><input type="text" class="ty-input mono" value={asString(draft.desync_udp_out_range)} onInput={(e) => patch({ desync_udp_out_range: (e.currentTarget as HTMLInputElement).value })} /></label>
            <label class="ty-stack" style={{ gap: '4px' }}><span class="mono" style={{ fontSize: '11px' }}>desync_opts</span><input type="text" class="ty-input mono" value={asString(draft.desync_opts)} onInput={(e) => patch({ desync_opts: (e.currentTarget as HTMLInputElement).value })} /></label>
          </div>
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: '12px' }}>
            <Switch checked={asBool(draft.desync_auto_tune, false)} label={tr('Adaptive автообучение (desync_auto_tune)', 'Adaptive auto-tune')} onChange={(next) => patch({ desync_auto_tune: next })} />
            <Switch checked={asBool(draft.desync_tlsrec_first, false)} label="desync_tlsrec_first" onChange={(next) => patch({ desync_tlsrec_first: next })} />
            <Switch checked={asBool(draft.desync_syndata, false)} label="desync_syndata" onChange={(next) => patch({ desync_syndata: next })} />
            <Switch checked={asBool(draft.desync_ipfrag, false)} label="desync_ipfrag" onChange={(next) => patch({ desync_ipfrag: next })} />
            <Switch checked={asBool(draft.desync_udp_fake, true)} label="desync_udp_fake" onChange={(next) => patch({ desync_udp_fake: next })} />
            <Switch
              checked={draft.desync_udp_keep_socket === '1'}
              label="desync_udp_keep_socket"
              onChange={(next) => patch({ desync_udp_keep_socket: next ? '1' : '' })}
            />
          </div>
          <ClientHelloPreview mode={asString(draft.desync_mode, 'fake_split')} splitPos={asString(draft.desync_split_pos, 'midsld')} seqovl={asNumber(draft.desync_seqovl, 0)} tlsrecFirst={asBool(draft.desync_tlsrec_first, false)} />
          {/* @tachyon-full-only:start */}
          <div>
            <button
              type="button"
              class="btn btn-sm"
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

      {sourceType === 'interface' && (
        <label class="ty-stack" style={{ gap: '4px', maxWidth: '280px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Имя интерфейса', 'Interface name')}</span>
          <input
            type="text"
            class="ty-input"
            value={asString(draft.interface_name)}
            placeholder="wg0 / tun0"
            onInput={(e) => patch({ interface_name: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>
      )}

      {sourceType === 'outbound_json' && (
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>Outbound JSON</span>
          <textarea
            class="ty-input"
            rows={7}
            style={{ fontFamily: 'var(--mono)' }}
            value={asString(draft.custom_json)}
            placeholder='{ "type": "socks", "server": "127.0.0.1", "server_port": 1080 }'
            onInput={(e) => patch({ custom_json: (e.currentTarget as HTMLTextAreaElement).value })}
          />
        </label>
      )}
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
