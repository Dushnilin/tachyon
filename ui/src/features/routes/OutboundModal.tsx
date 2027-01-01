import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { Combobox } from '../../components/Combobox';
import { DynamicList } from '../../components/DynamicList';
import { FormRow, SwitchRow } from '../../components/FormRow';
import { IconSparkles } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { SearchableMultiSelect } from '../../components/SearchableMultiSelect';
import { Select } from '../../components/Select';
import { tr } from '../../i18n';
import { appStore } from '../../store/appStore';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import { AmneziaPremiumPanel } from './AmneziaPremiumPanel';
import { DesyncFields } from './DesyncFields';
import { getFieldDesc } from './fieldDescs';
import { LinesTextarea } from './LinesTextarea';
/* @tachyon-full-only:start */
import { WarpAutoWizardPanel } from '../wizard/WarpAutoWizardPanel';
import { createInitialWizardDraft } from '../wizard/wizardSteps';
/* @tachyon-full-only:end */
import {
  PROTOCOL_FILTER_CHOICES,
  READY_NETWORK_INTERFACE_PRESETS,
  TEWFAI_TRANSPORT_CHOICES,
  WARP_AUTO_SERVICE_CHOICES,
  entityId,
  entityLabel,
  getSourceTypeChoices,
  getUtlsFingerprintOptions,
  isEnabled,
  makeId,
  mapPairs,
  normalizeKeepSocket,
  normalizeSourceType,
  parseLineList,
  parseStringList,
  readStoreEntities,
  sectionActionValue,
  useNetworkInterfaces,
} from './types';

const UA_PRESETS = [
  'tachyon-core',
  'Happ/4.4.0',
  'Throne/1.4.6',
  'v2rayNG/2.3.15',
  'v2rayN/7.12',
  'v2RayTun/5.18.0',
  'Incy/1.4.0',
  'NekoBox/1.3.9',
  'Karing/1.2.0',
  'Husi/1.0.0',
  'ClashMetaForAndroid/2.11.5.Meta',
  'FlClash/v0.8.72',
  'HiddifyNext/2.5.7',
  'Koala Clash/0.2.8',
  'MantaRay/1.0.0',
  'Mihomo/1.19.16',
  'Shadowrocket/2075',
];

const getJitterPresetOptions = () => [
  { value: '', label: tr('Отключено', 'Disabled') },
  { value: '15%', label: '±15%' },
  { value: '25%', label: '±25%' },
  { value: '40%', label: '±40%' },
  { value: '15m', label: '15m' },
];

const getFlowPresetOptions = () => [
  { value: '', label: tr('Не задано', 'Unset') },
  { value: 'xtls-rprx-vision', label: 'xtls-rprx-vision' },
  { value: 'xtls-rprx-vision-udp443', label: 'xtls-rprx-vision-udp443' },
];

const CIPHER_METHOD_OPTIONS = [
  '2022-blake3-aes-128-gcm',
  '2022-blake3-aes-256-gcm',
  '2022-blake3-chacha20-poly1305',
  'aes-128-gcm',
  'aes-256-gcm',
  'chacha20-ietf-poly1305',
  'auto',
  'none',
].map((m) => ({ value: m, label: m }));

function generateRandomHwid16(): string {
  const bytes = new Uint8Array(8);
  if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
    crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i += 1) bytes[i] = Math.floor(Math.random() * 256);
  }
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}

function parseWgConfToFields(text: string): JsonRecord {
  const kv: Record<string, string> = {};
  const multi = new Set(['address', 'local_address', 'ip', 'client_ip']);
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith('#') || line.startsWith(';') || /^\[[^\]]+\]$/.test(line)) continue;
    const eq = line.indexOf('=');
    if (eq <= 0) continue;
    const k = line.slice(0, eq).trim().toLowerCase();
    const rawVal = line.slice(eq + 1).trim();
    const v = rawVal.startsWith('<') ? rawVal : rawVal.replace(/[#;].*$/, '').trim();
    if (!v) continue;
    kv[k] = multi.has(k) && kv[k] ? `${kv[k]}, ${v}` : v;
  }
  const out: JsonRecord = { amnezia_conf_text: text };
  const addr = kv.address || kv.local_address || kv.ip || kv.client_ip;
  if (addr) out.wg_local_address = addr;
  if (kv.privatekey) out.wg_private_key = kv.privatekey;
  if (kv.publickey) out.wg_peer_public_key = kv.publickey;
  if (kv.presharedkey) out.wg_preshared_key = kv.presharedkey;
  if (kv.endpoint) out.wg_endpoint = kv.endpoint;
  if (kv.mtu) out.wg_mtu = Number(kv.mtu) || 1280;
  if (kv.persistentkeepalive) out.awg_keepalive = kv.persistentkeepalive;
  if (kv.reserved) {
    out.wg_reserved = kv.reserved.replace(/^\[|\]$/g, '').split(/[\s,]+/).filter(Boolean).join(',');
  }
  if (kv.headerprotectionkey) out.awg_header_protection_key = kv.headerprotectionkey;
  for (const f of 'jc jmin jmax s1 s2 s3 s4 itime'.split(' ')) {
    if (kv[f] !== undefined) out[`awg_${f}`] = Number(kv[f]) || 0;
  }
  for (const f of 'h1 h2 h3 h4 i1 i2 i3 i4 i5 j1 j2 j3'.split(' ')) {
    if (kv[f] !== undefined) out[`awg_${f}`] = kv[f];
  }
  return out;
}
const PREFIX_PRESETS: Array<[string, string, string]> = [
  ['Auto', '', ''],
  ['Blue', '#dbeafe', '#1e40af'],
  ['Green', '#dcfce7', '#166534'],
  ['Amber', '#fef3c7', '#92400e'],
  ['Red', '#fee2e2', '#991b1b'],
  ['Purple', '#f3e8ff', '#6b21a8'],
  ['Cyan', '#cffafe', '#155e75'],
  ['Pink', '#fce7f3', '#9d174d'],
  ['Dark', '#1e293b', '#f8fafc'],
];

export interface OutboundModalProps {
  initial?: JsonRecord | null;
  onClose: () => void;
  onSaved: () => void;
}

const DIRECT_PROTOCOLS = new Set('vless trojan vmess shadowsocks hysteria2 tuic anytls naive mieru snell shadowtls trusttunnel tewfai'.split(' '));
const HIDE_ADVANCED_TAB_TYPES = new Set(['desync', 'interface', 'tor', 'tailscale', 'outbound_json']);
const NON_TUNNEL_SECTION_RE = /^(block|bypass|direct|dns|desync|hosts)$/;
const isDesyncSection = (s: JsonRecord) =>
  asString(s.action).toLowerCase() === 'desync' || asString(s.connection_type).toLowerCase() === 'desync';
const isTunnelSection = (s: JsonRecord) =>
  !isDesyncSection(s) && !NON_TUNNEL_SECTION_RE.test(sectionActionValue(s));
const DROPPED_KEYS = 'awg_server_address awg_server_port awg_local_address awg_private_key awg_peer_public_key awg_preshared_key awg_mtu awg_reserved openvpn_server openvpn_server_port openvpn_username openvpn_password warp_flow_uri tewfai_pqc_enabled tewfai_handover_enabled tewfai_fec_enabled desync_fake_ttl desync_udp_fake bypass_method preferred_server csqtt_vk_endpoint'.split(' ');
const CLAMP_16_KEYS = 'server_port wg_mtu warp_mtu warp_server_port openvpn_mtu tor_socks_port masque_mtu csqtt_server_port csqtt_raw_port csqtt_wg_port csqtt_local_port csqtt_workers csqtt_mtu desync_seqovl desync_wsize desync_udplen'.split(' ');

/* @tachyon-full-only:start */
function LazyWarpAutoSlotsPanel(props: { sourceId: string }) {
  return (
    <WarpAutoWizardPanel
      sourceId={props.sourceId}
      draft={{ ...createInitialWizardDraft([]), step: 2, method: 'warp_auto', targetMode: 'pool_only' }}
      onPatch={() => undefined}
    />
  );
}
/* @tachyon-full-only:end */

interface AmneziaEntryMeta {
  name: string;
  endpoint: string;
  protocol: string;
}

function parseAmneziaEntryMeta(raw: string, idx: number): AmneziaEntryMeta {
  const trimmed = raw.trim();
  let name = '';
  let body = trimmed;
  if (trimmed.startsWith('{')) {
    try {
      const parsed = JSON.parse(trimmed) as { name?: unknown; config?: unknown };
      if (parsed && typeof parsed === 'object') {
        if (typeof parsed.name === 'string') name = parsed.name.trim();
        if (typeof parsed.config === 'string') body = parsed.config.replace(/\\n/g, '\n').trim();
      }
    } catch {
      body = trimmed;
    }
  }
  const lower = body.toLowerCase();
  let endpoint = '';
  const epMatch = body.match(/^\s*Endpoint\s*=\s*([^\r\n#]+)/im);
  if (epMatch?.[1]) {
    endpoint = epMatch[1].trim();
  } else {
    const uriMatch = body.match(/^[a-z0-9+.-]+:\/\/(?:[^@/?#\s]+@)?(\[[^\]]+\]:\d+|[^/?#:\s]+:\d+)/i);
    if (uriMatch?.[1]) endpoint = uriMatch[1].trim();
  }
  if (!name) {
    const hashIdx = body.indexOf('#');
    if (hashIdx >= 0 && body.includes('://')) {
      try {
        name = decodeURIComponent(body.slice(hashIdx + 1).trim());
      } catch {
        name = body.slice(hashIdx + 1).trim();
      }
    }
  }
  let protocol = 'AmneziaWG';
  if (lower.startsWith('phobos://')) protocol = 'Phobos';
  else if (lower.startsWith('vpn://')) protocol = 'Amnezia VPN';
  else if (/\b(?:i1|s3|s4)\s*=/i.test(body) || /\bh[1-4]\s*=\s*\d+\s*-\s*\d+/i.test(body)) {
    protocol = 'AmneziaWG 2.0';
  } else if (/\b(?:jc|jmin|jmax|h1|s1)\s*=/i.test(body)) {
    protocol = 'AmneziaWG';
  } else if (lower.includes('[interface]') || lower.includes('[peer]')) {
    protocol = 'WireGuard';
  }
  return {
    name: name || `${tr('Конфиг', 'Config')} #${idx + 1}`,
    endpoint,
    protocol,
  };
}

function normalizeAmneziaEntriesFromText(rawText: string, defaultName: string): string[] {
  const text = rawText.replace(/\r\n?/g, '\n').trim();
  if (!text) return [];
  if (text.startsWith('{')) return [text];
  const lines = text.split('\n').map((l) => l.trim()).filter(Boolean);
  const allLinks = lines.length > 0 && lines.every((l) => /^(?:vpn|awg|wg|phobos):\/\//i.test(l));
  if (allLinks) return lines;
  return [JSON.stringify({ name: defaultName || 'AmneziaWG', config: text })];
}

export function OutboundModal({ initial, onClose, onSaved }: OutboundModalProps) {
  const isNew = !initial || !entityId(initial);
  const [modalTab, setModalTab] = useState<'general' | 'advanced'>('general');
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [warpBusy, setWarpBusy] = useState(false);
  const [fptnBusy, setFptnBusy] = useState(false);
  const [fptnServers, setFptnServers] = useState<Array<{ name: string; host: string; port: number }>>([]);
  const [benchBusy, setBenchBusy] = useState(false);
  const [benchRows, setBenchRows] = useState<Array<{ tag: string; protocol: string; latencyMs: number | null; ok: boolean; error: string }>>([]);
  const [benchError, setBenchError] = useState('');
  const [amneziaAppendMode, setAmneziaAppendMode] = useState(false);

  const [draft, setDraft] = useState<JsonRecord>(() => {
    const base: JsonRecord = initial ? { ...initial } : {};
    const st = normalizeSourceType(base.source_type);
    const out: JsonRecord = { ...base };
    for (const k of 'name subscription_update_interval user_agent hwid node_prefix amnezia_conf_text amnezia_premium_key amnezia_premium_endpoint amnezia_premium_public_key amnezia_premium_protocol wg_endpoint wg_local_address wg_private_key wg_peer_public_key wg_preshared_key awg_keepalive awg_version awg_h1 awg_h2 awg_h3 awg_h4 awg_i1 awg_i2 awg_i3 awg_i4 awg_i5 awg_j1 awg_j2 awg_j3 awg_header_protection_key warp_reserved warp_fake_packets warp_fake_packets_size warp_fake_packets_delay warp_fake_packets_mode node_prefix_bg node_prefix_color subscription_update_jitter download_via_proxy_section device_os ver_os device_model device_locale app_version accept_language urltest_idle_timeout tls_fingerprint tls_fragment_mode tcp_fragment_length tcp_fragment_delay outbound_detour_section bind_interface domain_resolver_dns_type domain_resolver_dns_server desync_fake_payload desync_udp_fake_payload desync_udp_out_range desync_opts openvpn_proto openvpn_cipher openvpn_auth openvpn_ca openvpn_cert openvpn_key openvpn_tls_auth openvpn_tls_crypt openvpn_key_direction openvpn_config warp_device_id warp_private_key warp_peer_public_key warp_server warp_local_address fptn_access_token fptn_sni fptn_preferred_server server username password uuid method flow transport transport_path transport_host sni reality_public_key reality_short_id openconnect_protocol openconnect_authgroup openconnect_servercert masque_uri masque_sni csqtt_server csqtt_password csqtt_mode csqtt_obfs csqtt_uri csqtt_turn_transport csqtt_turn_username csqtt_turn_password csqtt_vk_auth_mode csqtt_vk_cookie csqtt_device_id csqtt_wg_private_key csqtt_wg_peer_public_key csqtt_wg_address tailscale_auth_key tailscale_control_url tailscale_hostname tailscale_use_exit_node mtproto_ws_path mtproto_ws_fallback mtproto_ws_dc_ips mtproto_transport desync_preset desync_mode desync_fooling desync_split_pos desync_fake_sni interface_name custom_json'.split(' ')) out[k] = asString(base[k], '');
    for (const k of 'awg_jc awg_jmin awg_jmax awg_s1 awg_s2 awg_s3 awg_s4 awg_itime desync_repeats desync_split_delay_ms desync_seqovl desync_wsize desync_udplen desync_udp_repeats desync_udp_fake_ttl openvpn_mtu warp_server_port masque_mtu csqtt_server_port csqtt_workers csqtt_mtu'.split(' ')) out[k] = asNumber(base[k], 0);
    for (const k of 'subscription_insecure prefix_nodes awg_random_trailers awg_disable_cookies download_via_proxy_enabled download_via_proxy_strict custom_device_headers include_urltest_groups hide_urltest_group_outbounds hide_detour_outbounds tls_insecure outbound_detour_enabled hidden vpn_disable_default_resolvers domain_resolver_enabled desync_tlsrec_first desync_host_fake desync_syndata desync_ipfrag insecure openconnect_no_dtls openconnect_hip_report csqtt_chunk1'.split(' ')) out[k] = asBool(base[k], false);
    out.mtproto_telegram_ws = base.mtproto_telegram_ws === undefined ? true : asBool(base.mtproto_telegram_ws, true);
    for (const k of 'subscription_urls proxy_links merged_subscription_ids subscription_filter_include_keywords subscription_filter_exclude_keywords include_protocols exclude_protocols vpn_dns_domains outbound_jsons server_interfaces csqtt_turn_urls csqtt_vk_client_ids tor_bridges desync_sni_pool'.split(' ')) out[k] = parseStringList(base[k]);
    const quicFakeRaw = base.desync_quic_fake ?? base.desync_udp_fake;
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
      desync_auto_tune: base.desync_auto_tune === undefined ? true : asBool(base.desync_auto_tune, true),
      desync_quic_fake: quicFakeRaw === undefined ? true : asBool(quicFakeRaw, true),
      desync_fake_payload: asString(base.desync_fake_payload || base.desync_fake_tls, ''),
      desync_wscale: base.desync_wscale ?? null,
      desync_udp_keep_socket: normalizeKeepSocket(base.desync_udp_keep_socket),
      desync_ttl: asNumber(base.desync_ttl ?? base.desync_fake_ttl, 0),
      desync_preset: asString(base.desync_preset, 'auto'),
      desync_mode: asString(base.desync_mode, 'fake_split'),
      desync_split_pos: asString(base.desync_split_pos, 'midsld'),
      wg_mtu: asNumber(base.wg_mtu ?? base.awg_mtu, 1280),
      wg_local_address: asString(base.wg_local_address || base.awg_local_address, ''),
      wg_private_key: asString(base.wg_private_key || base.awg_private_key, ''),
      wg_peer_public_key: asString(base.wg_peer_public_key || base.awg_peer_public_key, ''),
      wg_preshared_key: asString(base.wg_preshared_key || base.awg_preshared_key, ''),
      wg_endpoint: asString(
        base.wg_endpoint ||
          (base.awg_server_address
            ? `${asString(base.awg_server_address)}${base.awg_server_port ? `:${asString(base.awg_server_port)}` : ''}`
            : ''),
        '',
      ),
      fptn_access_token: asString(base.fptn_access_token || base.access_token, ''),
      fptn_bypass_method: asString(base.fptn_bypass_method || base.bypass_method, ''),
      fptn_preferred_server: asString(base.fptn_preferred_server || base.preferred_server, ''),
      csqtt_uri: asString(base.csqtt_uri || base.warp_flow_uri, ''),
      tailscale_accept_routes: base.tailscale_accept_routes === undefined ? true : asBool(base.tailscale_accept_routes, true),
      tailscale_accept_dns: base.tailscale_accept_dns === undefined ? true : asBool(base.tailscale_accept_dns, true),
      warp_mtu: asNumber(base.warp_mtu, 1280),
      wg_reserved: asString(base.wg_reserved ?? base.awg_reserved, ''),
      awg_keepalive: asString(base.awg_keepalive, '25'),
      awg_version: asString(base.awg_version, '2.0'),
      node_prefix_bg: asString(base.node_prefix_bg, ''),
      node_prefix_color: asString(base.node_prefix_color, ''),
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
      amnezia_conf_text:
        (Array.isArray(base.amnezia_configs)
          ? base.amnezia_configs.some((v) => String(v ?? '').trim())
          : Boolean(asString(base.amnezia_configs, '').trim()))
          ? ''
          : asString(base.amnezia_conf_text, ''),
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
      warp_auto_awg_mtu: base.warp_auto_awg_mtu ?? '',
      warp_auto_awg_jc: base.warp_auto_awg_jc ?? '',
      warp_auto_awg_jmin: base.warp_auto_awg_jmin ?? '',
      warp_auto_awg_jmax: base.warp_auto_awg_jmax ?? '',
      warp_auto_awg_s1: base.warp_auto_awg_s1 ?? '',
      warp_auto_awg_s2: base.warp_auto_awg_s2 ?? '',
      warp_auto_awg_s3: base.warp_auto_awg_s3 ?? '',
      warp_auto_awg_s4: base.warp_auto_awg_s4 ?? '',
      warp_auto_awg_h1: asString(base.warp_auto_awg_h1, ''),
      warp_auto_awg_h2: asString(base.warp_auto_awg_h2, ''),
      warp_auto_awg_h3: asString(base.warp_auto_awg_h3, ''),
      warp_auto_awg_h4: asString(base.warp_auto_awg_h4, ''),
      warp_auto_awg_j1: asString(base.warp_auto_awg_j1, ''),
      warp_auto_awg_j2: asString(base.warp_auto_awg_j2, ''),
      warp_auto_awg_j3: asString(base.warp_auto_awg_j3, ''),
      warp_auto_awg_i1: asString(base.warp_auto_awg_i1, ''),
      warp_auto_awg_i2: asString(base.warp_auto_awg_i2, ''),
      warp_auto_awg_i3: asString(base.warp_auto_awg_i3, ''),
      warp_auto_awg_i4: asString(base.warp_auto_awg_i4, ''),
      warp_auto_awg_i5: asString(base.warp_auto_awg_i5, ''),
      /* @tachyon-full-only:end */
    };
  });

  const patch = (partial: JsonRecord) => setDraft((prev) => ({ ...prev, ...partial }));
  const sourceType = normalizeSourceType(draft.source_type);
  const isSub = sourceType === 'subscription';
  const showTlsOpts = isSub || sourceType === 'proxy_links';
  const showAdvancedTab = !HIDE_ADVANCED_TAB_TYPES.has(sourceType);
  const awgVersion = asString(draft.awg_version, '2.0');

  useEffect(() => {
    if (!showAdvancedTab && modalTab === 'advanced') {
      setModalTab('general');
    }
  }, [showAdvancedTab, modalTab]);
  const selfId = entityId(draft);
  const storeSnap = appStore.getState().store;
  const { sources: storeSources, sections: rawStoreSections, groups: rawStoreGroups } = useMemo(
    () => readStoreEntities(storeSnap),
    [storeSnap],
  );
  const mergedSubChoices = useMemo(
    () =>
      storeSources
        .filter((s) => {
          const id = entityId(s);
          return Boolean(id) && id !== selfId && normalizeSourceType(s.source_type) === 'subscription';
        })
        .map((s) => ({ value: entityId(s), label: entityLabel(s) })),
    [storeSources, selfId],
  );
  const allStoreSections = useMemo(
    () => rawStoreSections.filter((s) => Boolean(entityId(s))),
    [rawStoreSections],
  );
  const allStoreGroups = useMemo(
    () => rawStoreGroups.filter((g) => Boolean(entityId(g))),
    [rawStoreGroups],
  );
  const initialTargetSections = useMemo(
    () =>
      !isNew && selfId
        ? allStoreSections.filter((s) => parseStringList(s.outbound_source_refs).includes(selfId)).map((s) => entityId(s))
        : [],
    [allStoreSections, selfId, isNew],
  );
  const initialTargetGroups = useMemo(
    () =>
      !isNew && selfId
        ? allStoreGroups.filter((g) => parseStringList(g.source_refs).includes(selfId)).map((g) => entityId(g))
        : [],
    [allStoreGroups, selfId, isNew],
  );
  const [targetSections, setTargetSections] = useState<string[]>(initialTargetSections);
  const [targetGroups, setTargetGroups] = useState<string[]>(initialTargetGroups);
  const targetSectionChoices = useMemo(
    () =>
      allStoreSections
        .filter((s) => (sourceType === 'desync' ? isDesyncSection(s) : isTunnelSection(s)))
        .map((s) => ({ value: entityId(s), label: entityLabel(s) })),
    [allStoreSections, sourceType],
  );
  const targetGroupChoices = useMemo(
    () => allStoreGroups.map((g) => ({ value: entityId(g), label: entityLabel(g) })),
    [allStoreGroups],
  );
  const enabledTunnelSections = useMemo(
    () => allStoreSections.filter((s) => isEnabled(s) && isTunnelSection(s)),
    [allStoreSections],
  );
  const sectionOpts = useMemo(
    () => [{ value: '', label: '—' }, ...enabledTunnelSections.map((s) => ({ value: entityId(s), label: entityLabel(s) }))],
    [enabledTunnelSections],
  );
  const detourSectionOpts = useMemo(
    () => [
      { value: '', label: '—' },
      ...allStoreSections
        .filter(
          (s) =>
            isEnabled(s) &&
            (isTunnelSection(s) || isDesyncSection(s)) &&
            !parseStringList(s.outbound_source_refs).includes(selfId),
        )
        .map((s) => ({ value: entityId(s), label: entityLabel(s) })),
    ],
    [allStoreSections, selfId],
  );
  const netIfaces = useNetworkInterfaces();
  const ifaceOptsFor = (cur: string) => {
    const trimmed = cur.trim();
    if (!trimmed || netIfaces.options.some((o) => o.value === trimmed)) return netIfaces.options;
    return [...netIfaces.options, { value: trimmed, label: trimmed }];
  };

  const rowTxt = (k: string, lbl: string, ph?: string, cls = '', type = 'text', df?: string) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)}>
      <input
        type={type}
        class={`ty-input${cls ? ` ${cls}` : ''}`}
        data-field={df ?? k}
        autoComplete="off"
        placeholder={ph}
        value={asString(draft[k])}
        onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })}
      />
    </FormRow>
  );
  const rowNum = (k: string, lbl: string, max?: number, df?: string) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)}>
      <input
        type="number"
        min={0}
        max={max}
        class="ty-input ty-tabnum"
        data-field={df ?? k}
        value={asNumber(draft[k], 0) || ''}
        onInput={(e) => {
          const v = Math.max(0, Math.floor(Number((e.currentTarget as HTMLInputElement).value) || 0));
          patch({ [k]: max ? Math.min(max, v) : v });
        }}
      />
    </FormRow>
  );
  const rowLst = (k: string, lbl: string, ph?: string, choices?: Record<string, string>) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)} dataField={k}>
      <DynamicList values={parseStringList(draft[k])} choices={choices} placeholder={ph} onChange={(next) => patch({ [k]: next })} />
    </FormRow>
  );
  const rowArea = (k: string, lbl: string, rows = 3, ph?: string) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)}>
      <textarea
        class="ty-input mono"
        rows={rows}
        data-field={k}
        placeholder={ph}
        value={asString(draft[k])}
        onInput={(e) => patch({ [k]: (e.currentTarget as HTMLTextAreaElement).value })}
      />
    </FormRow>
  );
  const rowSw = (k: string, lbl: string, def = false) => (
    <div key={k} data-field={k}>
      <SwitchRow label={lbl} desc={getFieldDesc(k)} checked={asBool(draft[k], def)} onChange={(n) => patch({ [k]: n })} />
    </div>
  );
  const rowSel = (k: string, lbl: string, options: Array<{ value: string; label: string }>, def = '') => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)} dataField={k}>
      <Select value={asString(draft[k], def)} onChange={(v) => patch({ [k]: v })} options={options} />
    </FormRow>
  );
  const filePick = (lbl: string, accept: string, onText: (text: string) => void) => (
    <label class="btn btn-sm" style={{ cursor: 'pointer' }}>
      {lbl}
      <input
        type="file"
        accept={accept}
        hidden
        onChange={(e) => {
          const inp = e.currentTarget as HTMLInputElement;
          const file = inp.files?.[0];
          if (file) void file.text().then(onText);
          inp.value = '';
        }}
      />
    </label>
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
      const priv = asString(resp.private_key || resp.warp_private_key || resp.wg_private_key);
      const pub = asString(resp.peer_public_key || resp.warp_peer_public_key || resp.wg_peer_public_key);
      const localAddr = asString(resp.local_address || resp.warp_local_address || resp.wg_local_address);
      const srv = asString(resp.server || resp.warp_server);
      const port = asNumber(resp.server_port || resp.warp_server_port, 2408);
      const endpoint = asString(resp.endpoint || resp.wg_endpoint) || (srv && port ? `${srv}:${port}` : '');
      const nextPatch: JsonRecord = {
        warp_device_id: asString(resp.device_id || resp.warp_device_id || draft.warp_device_id),
        warp_private_key: priv || draft.warp_private_key,
        warp_peer_public_key: pub || draft.warp_peer_public_key,
        warp_local_address: localAddr || draft.warp_local_address,
        warp_server: srv || draft.warp_server,
        warp_server_port: port,
      };
      if (sourceType === 'awg') {
        if (priv) nextPatch.wg_private_key = priv;
        if (pub) nextPatch.wg_peer_public_key = pub;
        if (localAddr) nextPatch.wg_local_address = localAddr;
        if (srv) nextPatch.server = srv;
        if (port) nextPatch.server_port = port;
        if (endpoint) nextPatch.wg_endpoint = endpoint;
        const resv = asString(resp.reserved || resp.wg_reserved);
        if (resv) nextPatch.wg_reserved = resv;
        if (resp.mtu || resp.wg_mtu) nextPatch.wg_mtu = asNumber(resp.mtu || resp.wg_mtu, 1280);
        if (resp.awg_version) nextPatch.awg_version = asString(resp.awg_version);
        for (const f of 'jc jmin jmax s1 s2 s3 s4 itime'.split(' ')) {
          const val = resp[`awg_${f}`] ?? resp[f];
          if (val !== undefined && val !== '') nextPatch[`awg_${f}`] = Number(val) || 0;
        }
        for (const f of 'h1 h2 h3 h4 i1 i2 i3 i4 i5 j1 j2 j3 header_protection_key'.split(' ')) {
          const val = resp[`awg_${f}`] ?? resp[f];
          if (val !== undefined && val !== '') nextPatch[`awg_${f}`] = asString(val);
        }
      }
      patch(nextPatch);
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
        desync_udp_keep_socket: normalizeKeepSocket(draft.desync_udp_keep_socket),
        desync_sni_pool: parseStringList(draft.desync_sni_pool),
        desync_wscale: draft.desync_wscale === '' || draft.desync_wscale == null ? null : Math.min(14, Math.max(0, Math.floor(Number(draft.desync_wscale) || 0))),
        amnezia_premium_countries: parseStringList(draft.amnezia_premium_countries).slice(0, 3),
      };
      for (const k of CLAMP_16_KEYS) payload[k] = clamp(draft[k], 65535);
      for (const k of ['desync_ttl', 'desync_repeats', 'desync_udp_repeats', 'desync_udp_fake_ttl', 'snell_version', 'shadowtls_version'] as const) {
        payload[k] = clamp(draft[k], 255);
      }
      if (sourceType === 'amnezia_config') {
        const curConfigs = Array.isArray(draft.amnezia_configs)
          ? (draft.amnezia_configs as string[]).map((v) => String(v ?? '').trim()).filter(Boolean)
          : [];
        const pendingText = asString(draft.amnezia_conf_text).trim();
        if (pendingText) {
          const added = normalizeAmneziaEntriesFromText(pendingText, name);
          payload.amnezia_configs = amneziaAppendMode ? [...curConfigs, ...added] : added;
          payload.amnezia_conf_text = '';
        } else {
          payload.amnezia_configs = curConfigs;
        }
      }
      for (const dropped of DROPPED_KEYS) delete payload[dropped];
      if (payload.amnezia_premium_meta === null) delete payload.amnezia_premium_meta;
      /* @tachyon-full-only:start */
      for (const wk of ['warp_auto_awg_mtu', 'warp_auto_awg_jc', 'warp_auto_awg_jmin', 'warp_auto_awg_jmax', 'warp_auto_awg_s1', 'warp_auto_awg_s2', 'warp_auto_awg_s3', 'warp_auto_awg_s4']) {
        const rawVal = String(payload[wk] ?? '').trim();
        if (!rawVal) delete payload[wk];
        else payload[wk] = Math.max(0, Math.min(65535, Math.floor(Number(rawVal) || 0)));
      }
      for (const wk of ['warp_auto_awg_h1', 'warp_auto_awg_h2', 'warp_auto_awg_h3', 'warp_auto_awg_h4', 'warp_auto_awg_j1', 'warp_auto_awg_j2', 'warp_auto_awg_j3', 'warp_auto_awg_i1', 'warp_auto_awg_i2', 'warp_auto_awg_i3', 'warp_auto_awg_i4', 'warp_auto_awg_i5']) {
        if (!asString(payload[wk]).trim()) delete payload[wk];
      }
      /* @tachyon-full-only:end */
      const resp = await endpoints.sources.save(payload);
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Не удалось сохранить источник', 'Failed to save source')));
        return;
      }
      const savedSid = entityId(payload);
      const wantSec = new Set(targetSections);
      const initSec = new Set(initialTargetSections);
      if (savedSid && (wantSec.size !== initSec.size || [...wantSec].some((id) => !initSec.has(id)))) {
        for (const sec of allStoreSections) {
          const secId = entityId(sec);
          const curRefs = parseStringList(sec.outbound_source_refs);
          const has = curRefs.includes(savedSid);
          const want = wantSec.has(secId);
          if (want !== has) {
            const nextRefs = want ? [...curRefs, savedSid] : curRefs.filter((x) => x !== savedSid);
            await endpoints.sections.save({ ...sec, outbound_source_refs: nextRefs });
          }
        }
      }
      const wantGrp = new Set(targetGroups);
      const initGrp = new Set(initialTargetGroups);
      if (savedSid && (wantGrp.size !== initGrp.size || [...wantGrp].some((id) => !initGrp.has(id)))) {
        for (const grp of allStoreGroups) {
          const grpId = entityId(grp);
          const curRefs = parseStringList(grp.source_refs);
          const has = curRefs.includes(savedSid);
          const want = wantGrp.has(grpId);
          if (want !== has) {
            const nextRefs = want ? [...curRefs, savedSid] : curRefs.filter((x) => x !== savedSid);
            await endpoints.groups.save({ ...grp, source_refs: nextRefs });
          }
        }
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
        {showAdvancedTab && (
          <button
            type="button"
            role="tab"
            aria-selected={modalTab === 'advanced'}
            class={`ty-tab${modalTab === 'advanced' ? ' is-active' : ''}`}
            data-outbound-tab="advanced"
            onClick={() => setModalTab('advanced')}
          >
            {isSub
              ? tr('Дополнительные настройки и параметры подписки', 'Advanced & subscription settings')
              : tr('Дополнительные настройки', 'Advanced settings')}
          </button>
        )}
      </div>

      {error && (
        <div role="alert" class="badge badge-danger" style={{ whiteSpace: 'normal' }}>
          {error}
        </div>
      )}

      {showAdvancedTab && modalTab === 'advanced' && (
        <div class="ty-schema-form" data-outbound-advanced-tab>
          {isSub && (
            <>
              <FormRow label={tr('Объединяемые подписки', 'Merged subs')} desc={getFieldDesc('merged_subscription_ids')} dataField="merged_subscription_ids">
                <SearchableMultiSelect
                  values={parseStringList(draft.merged_subscription_ids)}
                  choices={mergedSubChoices}
                  showChips
                  placeholder={tr('Выберите подписки…', 'Select subscriptions…')}
                  onChange={(next) => patch({ merged_subscription_ids: next })}
                />
              </FormRow>
              {rowSw('subscription_update_enabled', tr('Автообновление подписки', 'Auto-update sub'), true)}
              {asBool(draft.subscription_update_enabled, true) && (
                <FormRow label={tr('Разброс обновления', 'Update jitter')} desc={getFieldDesc('subscription_update_jitter')}>
                  <Combobox
                    className="mono"
                    value={asString(draft.subscription_update_jitter)}
                    options={getJitterPresetOptions()}
                    placeholder={tr('Отключено (напр. 15%, 15m)', 'Disabled (e.g. 15%, 15m)')}
                    onChange={(val) => patch({ subscription_update_jitter: val })}
                  />
                </FormRow>
              )}
              {rowSw('auto_user_agent', tr('Автоматический User-Agent', 'Auto User-Agent'), true)}
              {!asBool(draft.auto_user_agent, true) && (
                <FormRow label="User-Agent" desc={getFieldDesc('user_agent')} dataField="user_agent">
                  <Combobox
                    id="ty-ua-input"
                    value={asString(draft.user_agent)}
                    options={UA_PRESETS.map((u) => ({ value: u, label: u }))}
                    placeholder="tachyon-core"
                    onChange={(val) => patch({ user_agent: val })}
                  />
                </FormRow>
              )}
              <FormRow label={tr('Свой HWID (x-hwid)', 'Custom HWID (x-hwid)')} desc={getFieldDesc('hwid')}>
                <div class="ty-row" style={{ gap: '6px' }}>
                  <input type="text" class="ty-input mono" style={{ flex: 1 }} value={asString(draft.hwid)} onInput={(e) => patch({ hwid: (e.currentTarget as HTMLInputElement).value })} />
                  <button type="button" class="btn btn-sm" onClick={() => patch({ hwid: generateRandomHwid16() })}>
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
              {asBool(draft.include_urltest_groups, false) && (
                <>
                  {rowSw('hide_urltest_group_outbounds', tr('Скрыть узлы групп URLTest', 'Hide URLTest nodes'))}
                  {rowTxt('urltest_idle_timeout', tr('Таймаут простоя URLTest', 'URLTest idle timeout'), '30m', 'mono')}
                </>
              )}
              {rowSw('show_dashboard_metadata', tr('Метаданные на дашборде', 'Dashboard metadata'), true)}
              {rowSw('download_via_proxy_enabled', tr('Загружать через секцию', 'Download via section'))}
              {asBool(draft.download_via_proxy_enabled, false) && (
                <>
                  {rowSel('download_via_proxy_section', tr('Секция загрузки', 'Download section'), sectionOpts)}
                  {rowSw('download_via_proxy_strict', tr('Строгий режим прокси (без прямого отката)', 'Strict proxy mode (no direct fallback)'))}
                </>
              )}
              {rowLst('subscription_filter_include_keywords', tr('Ключевые слова (вкл)', 'Include keywords'))}
              {rowLst('subscription_filter_exclude_keywords', tr('Ключевые слова (искл)', 'Exclude keywords'))}
            </>
          )}
          {showTlsOpts && (
            <>
              {rowSel('tls_fingerprint', tr('Отпечаток TLS (uTLS)', 'uTLS fingerprint'), getUtlsFingerprintOptions())}
              {rowSel('tls_fragment_mode', tr('Фрагментация TLS', 'TLS fragment'), [
                { value: '', label: tr('По умолчанию', 'Default') },
                ...mapPairs('tls_record:TLS Record (tls.record_fragment);tls_fragment:TLS Handshake (tls.fragment);tcp_fragment:TCP Segment (tcp_fragment)'),
              ])}
              {asString(draft.tls_fragment_mode) === 'tcp_fragment' && (
                <>
                  {rowTxt('tcp_fragment_length', tr('Длина фрагмента TCP', 'TCP frag len'), '20-60', 'mono')}
                  {rowTxt('tcp_fragment_delay', tr('Задержка фрагмента TCP', 'TCP frag delay'), '0-2ms', 'mono')}
                </>
              )}
              {rowSw('tls_insecure', tr('Пропускать проверку TLS', 'Allow insecure TLS'))}
            </>
          )}
          {isSub && ([
            ['include_protocols', tr('Включить протоколы', 'Include protocols')],
            ['exclude_protocols', tr('Исключить протоколы', 'Exclude protocols')],
          ] as const).map(([k, lbl]) => (
            <FormRow key={k} label={lbl} desc={getFieldDesc(k)} dataField={k}>
              <SearchableMultiSelect values={parseStringList(draft[k])} choices={PROTOCOL_FILTER_CHOICES} allowCustom showChips onChange={(next) => patch({ [k]: next })} />
            </FormRow>
          ))}
          {showTlsOpts && (
            <FormRow label={tr('Интерфейсы', 'Interfaces')} desc={getFieldDesc('server_interfaces')} dataField="server_interfaces">
              <SearchableMultiSelect
                values={parseStringList(draft.server_interfaces)}
                choices={Object.entries(netIfaces.choices).map(([value, label]) => ({ value, label: label || value }))}
                allowCustom
                showChips
                placeholder="ServerName=eth1"
                onChange={(next) => patch({ server_interfaces: next })}
              />
            </FormRow>
          )}
          {rowSel('bind_interface', tr('Исходящий интерфейс', 'Bind interface'), ifaceOptsFor(asString(draft.bind_interface)))}
          {isSub && rowSw('hide_detour_outbounds', tr('Скрыть каскадные узлы', 'Hide cascade nodes'))}
          {rowSw('outbound_detour_enabled', tr('Каскадное подключение', 'Cascade connection'))}
          {asBool(draft.outbound_detour_enabled, false) &&
            rowSel('outbound_detour_section', tr('Подключаться через', 'Connect via'), detourSectionOpts)}
          {showTlsOpts && (
            <FormRow label={tr('Проверка узлов', 'Node benchmark')}>
              <div class="ty-stack" style={{ gap: '6px' }}>
                <button
                  type="button"
                  class="btn btn-sm"
                  data-outbound-benchmark-btn
                  style={{ alignSelf: 'flex-start' }}
                  disabled={benchBusy}
                  onClick={() => {
                    setBenchBusy(true);
                    setBenchError('');
                    void endpoints.sources
                      .benchmark({ id: entityId(draft) })
                      .then((resp) => {
                        const nested = resp.data && typeof resp.data === 'object' ? (resp.data as JsonRecord) : null;
                        const rawList = Array.isArray(resp.results)
                          ? resp.results
                          : Array.isArray(resp.nodes)
                            ? resp.nodes
                            : Array.isArray(nested?.entries)
                              ? (nested.entries as unknown[])
                              : [];
                        const parsed = rawList
                          .filter((r): r is JsonRecord => Boolean(r) && typeof r === 'object')
                          .slice(0, 20)
                          .map((r) => {
                            const rawLat = r.delay_ms ?? r.rtt_ms ?? r.latency_ms;
                            return {
                              tag: asString(r.tag || r.name, '—'),
                              protocol: asString(r.type || r.protocol, '—'),
                              latencyMs: typeof rawLat === 'number' ? Math.round(rawLat) : null,
                              ok: r.ok !== false && !r.error,
                              error: asString(r.error),
                            };
                          });
                        setBenchRows(parsed);
                        if (parsed.length === 0) {
                          showToast(tr('Замер запущен', 'Benchmark started'), 'success');
                        }
                      })
                      .catch((err) => {
                        setBenchError(err instanceof Error ? err.message : tr('Ошибка замера', 'Benchmark failed'));
                        showToast(tr('Ошибка замера', 'Benchmark failed'), 'error');
                      })
                      .finally(() => setBenchBusy(false));
                  }}
                >
                  {benchBusy ? tr('Замер…', 'Benchmarking…') : tr('Замерить узлы', 'Benchmark nodes')}
                </button>
                {benchError && <span class="badge badge-danger">{benchError}</span>}
                {benchRows.length > 0 && (
                  <div style={{ maxHeight: '200px', overflowY: 'auto' }}>
                    <table class="tachyon-studio-server-table ty-tabnum">
                      <thead>
                        <tr>
                          <th>{tr('Узел', 'Node')}</th>
                          <th>{tr('Протокол', 'Type')}</th>
                          <th>{tr('Задержка', 'Latency')}</th>
                          <th>{tr('Статус', 'Status')}</th>
                        </tr>
                      </thead>
                      <tbody>
                        {benchRows.map((row, idx) => (
                          <tr key={`${row.tag}-${idx}`}>
                            <td>{row.tag}</td>
                            <td class="mono">{row.protocol}</td>
                            <td>{row.latencyMs !== null ? `${row.latencyMs} ms` : '—'}</td>
                            <td>{row.ok ? 'OK' : row.error || 'FAIL'}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </div>
            </FormRow>
          )}
          {/* @tachyon-full-only:start */}
          {sourceType === 'warp_auto' && (
            <>
              {rowLst('warp_auto_custom_targets', tr('Свои IP / CIDR / host:port', 'Custom Endpoint IPs / CIDRs'), '188.114.96.0/24:2408')}
              {!['masque', 'masque-h2', 'wg'].includes(asString(draft.warp_auto_protocol, 'auto').toLowerCase()) && (
                <details
                  data-warp-auto-awg-overrides
                  style={{ border: '1px solid var(--border)', borderRadius: 'var(--r-btn)', padding: '6px 10px' }}
                >
                <summary style={{ cursor: 'pointer', fontSize: '12.5px', fontWeight: 500 }}>
                  {tr('Переопределения AmneziaWG (WARP Auto)', 'AmneziaWG Overrides (WARP Auto)')}
                </summary>
                <div class="ty-schema-form" style={{ marginTop: '8px' }}>
                  {([
                    ['warp_auto_awg_mtu', 'MTU (AWG)', '1280'],
                    ['warp_auto_awg_jc', 'Jc', '16'],
                    ['warp_auto_awg_jmin', 'Jmin', '40'],
                    ['warp_auto_awg_jmax', 'Jmax', '120'],
                    ['warp_auto_awg_s1', 'S1', '0'],
                    ['warp_auto_awg_s2', 'S2', '0'],
                    ['warp_auto_awg_s3', 'S3 (AWG 3.1)', '0'],
                    ['warp_auto_awg_s4', 'S4 (AWG 3.1)', '0'],
                  ] as const).map(([k, lbl, ph]) => (
                    <FormRow key={k} label={lbl}>
                      <input
                        type="number"
                        min={0}
                        max={65535}
                        class="ty-input ty-tabnum"
                        placeholder={ph}
                        value={draft[k] === '' || draft[k] == null ? '' : String(draft[k])}
                        onInput={(e) => {
                          const v = (e.currentTarget as HTMLInputElement).value.trim();
                          patch({ [k]: v === '' ? '' : Math.max(0, Math.min(65535, Math.floor(Number(v) || 0))) });
                        }}
                      />
                    </FormRow>
                  ))}
                  {([
                    ['warp_auto_awg_h1', 'H1', '1'],
                    ['warp_auto_awg_h2', 'H2', '2'],
                    ['warp_auto_awg_h3', 'H3', '3'],
                    ['warp_auto_awg_h4', 'H4', '4'],
                    ['warp_auto_awg_j1', 'J1 (AWG 3.1)', '<r 16>'],
                    ['warp_auto_awg_j2', 'J2 (AWG 3.1)', '<c>'],
                    ['warp_auto_awg_j3', 'J3 (AWG 3.1)', '<t>'],
                    ['warp_auto_awg_i1', 'I1 (AWG 3.1)', ''],
                    ['warp_auto_awg_i2', 'I2 (AWG 3.1)', '<r 32>'],
                    ['warp_auto_awg_i3', 'I3 (AWG 3.1)', '<b 0x...>'],
                    ['warp_auto_awg_i4', 'I4 (AWG 3.1)', '<c>'],
                    ['warp_auto_awg_i5', 'I5 (AWG 3.1)', '<t>'],
                  ] as const).map(([k, lbl, ph]) => rowTxt(k, lbl, ph, 'mono'))}
                </div>
              </details>
              )}
            </>
          )}
          {/* @tachyon-full-only:end */}
        </div>
      )}

      {modalTab === 'general' && (
        <div class="ty-schema-form">
          {rowSw('enabled', tr('Включить', 'Enable'), true)}
          {rowSw('hidden', tr('Скрыть на дашборде', 'Hide on Dashboard'))}
          {rowTxt('name', tr('Название источника', 'Source name'), tr('Например: Основная подписка', 'e.g. Primary subscription'), '', 'text', 'name')}
          <FormRow label={tr('Тип источника', 'Source type')} desc={getFieldDesc('source_type')}>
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
          {targetSectionChoices.length > 0 && (
            <FormRow label={tr('Используется в секциях', 'Used in sections')} dataField="_target_sections">
              <SearchableMultiSelect
                values={targetSections}
                choices={targetSectionChoices}
                showChips
                placeholder={tr('Выберите секции…', 'Select sections…')}
                onChange={setTargetSections}
              />
            </FormRow>
          )}
          {!HIDE_ADVANCED_TAB_TYPES.has(sourceType) && targetGroupChoices.length > 0 && (
            <FormRow label={tr('Входит в группы серверов', 'Used in outbound groups')} dataField="_target_groups">
              <SearchableMultiSelect
                values={targetGroups}
                choices={targetGroupChoices}
                showChips
                placeholder={tr('Выберите группы…', 'Select groups…')}
                onChange={setTargetGroups}
              />
            </FormRow>
          )}
          {(isSub || sourceType === 'amnezia_premium') && (
            <>
              {rowSw('prefix_nodes', tr('Добавлять префикс к узлам', 'Prefix node names'))}
              {asBool(draft.prefix_nodes, false) && (
                <>
                  {rowTxt('node_prefix', tr('Префикс узлов', 'Node prefix'), '[EU]')}
                  {([
                    ['node_prefix_bg', tr('Цвет фона префикса узлов', 'Node prefix background color'), '#dbeafe'],
                    ['node_prefix_color', tr('Цвет текста префикса узлов', 'Node prefix text color'), '#1e40af'],
                  ] as const).map(([k, lbl, ph]) => (
                    <FormRow key={k} label={lbl} desc={getFieldDesc(k)}>
                      <div class="ty-row" style={{ gap: '6px' }}>
                        <input type="color" value={/^#[0-9a-f]{6}$/i.test(asString(draft[k])) ? asString(draft[k]) : ph} onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })} />
                        <input type="text" class="ty-input mono" style={{ flex: 1 }} placeholder={ph} value={asString(draft[k])} onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })} />
                      </div>
                    </FormRow>
                  ))}
                  <FormRow label={tr('Пресеты цветов', 'Color presets')}>
                    <div class="ty-row" style={{ gap: '5px', flexWrap: 'wrap' }}>
                      {PREFIX_PRESETS.map(([lbl, bg, col]) => (
                        <button key={lbl} type="button" class="btn btn-sm" style={bg ? { background: bg, color: col, borderColor: col } : undefined} onClick={() => patch({ node_prefix_bg: bg, node_prefix_color: col })}>
                          {lbl}
                        </button>
                      ))}
                    </div>
                  </FormRow>
                </>
              )}
            </>
          )}

          {(sourceType === 'subscription' || sourceType === 'amnezia_premium') && (
            <>
              {sourceType === 'subscription' &&
                rowLst('subscription_urls', tr('Ссылки подписок', 'Subscription URLs'), 'https://example.com/sub')}
              {asBool(draft.subscription_update_enabled, true) &&
                rowTxt('subscription_update_interval', tr('Интервал обновления', 'Update interval'))}
              {rowSw('subscription_insecure', tr('Пропускать проверку TLS', 'Allow insecure TLS'))}
              {sourceType === 'subscription' && (
                <>
                  {rowSw('auto_hwid', tr('Автоматический HWID', 'Auto HWID'), true)}
                  <div class="ty-muted" style={{ fontSize: '11.5px', marginTop: '-4px' }}>
                    {tr('Часть провайдеров проверяет x-hwid; отключение помогает при лимите устройств.', 'Some providers check x-hwid; turning this off can avoid device-limit errors.')}
                  </div>
                </>
              )}
              {sourceType === 'amnezia_premium' && (
                <>
                  {rowSw('subscription_update_enabled', tr('Автообновление подписки', 'Auto-update sub'), true)}
                  {asBool(draft.subscription_update_enabled, true) && (
                    <FormRow label={tr('Разброс обновления', 'Update jitter')} desc={getFieldDesc('subscription_update_jitter')}>
                      <Combobox
                        className="mono"
                        value={asString(draft.subscription_update_jitter)}
                        options={getJitterPresetOptions()}
                        placeholder={tr('Отключено (напр. 15%, 15m)', 'Disabled (e.g. 15%, 15m)')}
                        onChange={(val) => patch({ subscription_update_jitter: val })}
                      />
                    </FormRow>
                  )}
                  {rowSw('download_via_proxy_enabled', tr('Загружать через прокси-секцию', 'Download via proxy section'))}
                  {asBool(draft.download_via_proxy_enabled, false) &&
                    rowSel('download_via_proxy_section', tr('Секция для загрузки', 'Download section'), detourSectionOpts)}
                </>
              )}
            </>
          )}

          {sourceType === 'proxy_links' && (
            <FormRow label={tr('Ссылки прокси (по одной на строку)', 'Proxy links (one per line)')} desc={getFieldDesc('proxy_links')}>
              <LinesTextarea
                className="ty-input mono"
                rows={6}
                values={parseStringList(draft.proxy_links)}
                placeholder="vless://...&#10;hysteria2://..."
                onChange={(next) => patch({ proxy_links: next })}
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

          {sourceType === 'amnezia_config' && (() => {
            const amnConfigs = Array.isArray(draft.amnezia_configs)
              ? (draft.amnezia_configs as string[]).map((v) => String(v ?? '').trim()).filter(Boolean)
              : [];
            return (
              <>
                <FormRow label={tr('Импорт файлов .conf', 'Import .conf files')}>
                  <label class="btn btn-sm" style={{ cursor: 'pointer' }}>
                    {tr('Загрузить файлы .conf', 'Load .conf files')}
                    <input
                      type="file"
                      multiple
                      accept=".conf,.wg,.txt"
                      hidden
                      onChange={(e) => {
                        const inp = e.currentTarget as HTMLInputElement;
                        const files = Array.from(inp.files ?? []);
                        if (!files.length) return;
                        void Promise.all(
                          files.map((f) =>
                            f.text().then((txt) => {
                              const cleaned = txt.replace(/\r\n?/g, '\n').trim();
                              if (!cleaned) return '';
                              return JSON.stringify({
                                name: f.name.replace(/\.(conf|wg|txt)$/i, ''),
                                config: cleaned,
                              });
                            }),
                          ),
                        ).then((entries) => {
                          const valid = entries.filter(Boolean);
                          if (!valid.length) return;
                          const prev = Array.isArray(draft.amnezia_configs) ? (draft.amnezia_configs as string[]) : [];
                          patch({
                            amnezia_configs: amneziaAppendMode ? [...prev, ...valid] : valid,
                            amnezia_conf_text: '',
                          });
                        });
                        inp.value = '';
                      }}
                    />
                  </label>
                </FormRow>
                <FormRow label={tr('Конфигурации Amnezia / AmneziaWG', 'Amnezia / AmneziaWG configurations')} desc={getFieldDesc('amnezia_configs')}>
                  <div class="tachyon-awg-config-manager" style={{ display: 'flex', flexDirection: 'column', gap: '8px', width: '100%' }}>
                    {amnConfigs.length === 0 ? (
                      <div style={{ padding: '10px 12px', border: '1px dashed var(--border-strong)', borderRadius: '6px', fontSize: '12px', color: 'var(--text3)' }}>
                        {tr('Нет сохранённых конфигов. Вставьте текст .conf или vpn:// в поле ниже.', 'No saved configurations yet. Paste a .conf or vpn:// link below.')}
                      </div>
                    ) : (
                      <div style={{ display: 'flex', flexDirection: 'column', gap: '6px' }}>
                        {amnConfigs.map((rawItem, idx) => {
                          const meta = parseAmneziaEntryMeta(rawItem, idx);
                          const isPrimary = idx === 0;
                          return (
                            <div
                              key={`${idx}-${meta.name}-${meta.endpoint}`}
                              data-amnezia-config-card={idx}
                              style={{
                                display: 'flex',
                                flexWrap: 'wrap',
                                alignItems: 'center',
                                justifyContent: 'space-between',
                                gap: '8px',
                                padding: '8px 10px',
                                borderRadius: '6px',
                                background: 'var(--surface)',
                                border: `1px solid ${isPrimary ? 'var(--accent)' : 'var(--border-strong)'}`,
                              }}
                            >
                              <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: '6px', minWidth: 0, flex: '1 1 220px' }}>
                                <span
                                  style={{
                                    fontVariantNumeric: 'tabular-nums',
                                    fontSize: '11px',
                                    fontWeight: 600,
                                    padding: '2px 6px',
                                    borderRadius: '4px',
                                    background: isPrimary ? 'var(--accent-soft)' : 'var(--hover)',
                                    color: isPrimary ? 'var(--accent-text)' : 'var(--text3)',
                                  }}
                                >
                                  {isPrimary ? `#1 · ${tr('Активный', 'Active')}` : `#${idx + 1}`}
                                </span>
                                <span style={{ fontSize: '12px', fontWeight: 600, color: 'var(--text)', wordBreak: 'break-word' }}>
                                  {meta.name}
                                </span>
                                {meta.endpoint && (
                                  <code style={{ fontSize: '11px', fontVariantNumeric: 'tabular-nums', padding: '1px 6px', borderRadius: '4px', background: 'var(--hover)', color: 'var(--text2)' }}>
                                    {meta.endpoint}
                                  </code>
                                )}
                                <span style={{ fontSize: '11px', padding: '1px 6px', borderRadius: '4px', border: '1px solid var(--border-strong)', color: 'var(--text3)' }}>
                                  {meta.protocol}
                                </span>
                              </div>
                              <div style={{ display: 'flex', alignItems: 'center', gap: '6px', flexShrink: 0 }}>
                                {!isPrimary && (
                                  <button
                                    type="button"
                                    class="btn btn-sm"
                                    onClick={() => {
                                      const next = [amnConfigs[idx], ...amnConfigs.filter((_, i) => i !== idx)];
                                      patch({ amnezia_configs: next });
                                    }}
                                  >
                                    {tr('Сделать основным', 'Set active')}
                                  </button>
                                )}
                                <button
                                  type="button"
                                  class="btn btn-sm"
                                  onClick={() => {
                                    patch({ amnezia_configs: amnConfigs.filter((_, i) => i !== idx) });
                                  }}
                                >
                                  {tr('Удалить', 'Remove')}
                                </button>
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    )}
                    <label style={{ display: 'inline-flex', alignItems: 'center', gap: '8px', fontSize: '12px', color: 'var(--text2)', cursor: 'pointer', userSelect: 'none' }}>
                      <input
                        type="checkbox"
                        checked={amneziaAppendMode}
                        onChange={(ev) => setAmneziaAppendMode((ev.currentTarget as HTMLInputElement).checked)}
                      />
                      <span>{tr('Добавлять новые конфиги в список (не заменять текущие)', 'Append new configs to list instead of replacing')}</span>
                    </label>
                  </div>
                </FormRow>
                {rowArea('amnezia_conf_text', tr('Новый конфиг WireGuard / AmneziaWG / Phobos (.conf или vpn:// / phobos://)', 'New WireGuard / AmneziaWG / Phobos .conf or vpn:// / phobos://'), 6)}
              </>
            );
          })()}

          {(sourceType === 'awg' || sourceType === 'wireguard') && (
            <div data-outbound-awg-block>
              <FormRow label={tr('Импорт / генерация', 'Import / generate')}>
                <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                  {filePick(tr('Загрузить .conf', 'Load .conf'), '.conf,.wg,.txt', (t) => patch(parseWgConfToFields(t)))}
                  {sourceType === 'awg' && (
                    <button type="button" class="btn btn-sm" disabled={warpBusy} onClick={() => void handleWarpRegister()}>
                      {tr('Сгенерировать WARP', 'Generate WARP')}
                    </button>
                  )}
                </div>
              </FormRow>
              {([
                ['wg_endpoint', tr('Адрес и порт сервера', 'Server endpoint'), '1.2.3.4:51820', 'wg_endpoint'],
                ['wg_local_address', tr('Локальный адрес туннеля', 'Tunnel local address'), '10.0.0.2/32', 'wg_local_address'],
                ['wg_private_key', tr('Приватный ключ', 'Private key'), undefined, 'wg_private_key'],
                ['wg_peer_public_key', tr('Публичный ключ пира', 'Peer public key'), undefined, 'wg_peer_public_key'],
                ['wg_preshared_key', tr('Общий ключ (PSK)', 'PSK')],
                ['awg_keepalive', tr('Интервал Keepalive (сек)', 'Keepalive (s)'), '25'],
                ['wg_reserved', 'Reserved'],
              ] as Array<[string, string, string?, string?]>).map(([k, l, ph, df]) => rowTxt(k, l, ph, 'mono', 'text', df))}
              {rowNum('wg_mtu', 'MTU', 65535)}
              {sourceType === 'awg' && (
                <>
                  {rowSel('awg_version', tr('Версия протокола AmneziaWG', 'AmneziaWG protocol version'), ['2.0', '3.0', '3.1'].map((v) => ({ value: v, label: `AmneziaWG ${v}` })), '2.0')}
                  {awgVersion === '3.1' && (
                    <>
                      {rowSw('awg_random_trailers', tr('Случайные завершающие байты', 'Random packet trailers'))}
                      {rowSw('awg_disable_cookies', tr('Отключить обработку Cookie-пакетов', 'Disable cookie replies'))}
                    </>
                  )}
                  {(awgVersion === '3.1' ? 'jc jmin jmax s1 s2 s3 s4' : 'jc jmin jmax s1 s2')
                    .split(' ')
                    .map((f) => rowNum(`awg_${f}`, `AmneziaWG ${f.toUpperCase()}`))}
                  {'h1 h2 h3 h4 i1 i2 i3 i4 i5'.split(' ').map((f) => rowTxt(`awg_${f}`, `AmneziaWG ${f.toUpperCase()}`, undefined, 'mono'))}
                  {(awgVersion === '3.0' || awgVersion === '3.1') && (
                    <>
                      {([
                        ['awg_j1', tr('Мусорный пакет J1', 'Junk packet J1')],
                        ['awg_j2', tr('Мусорный пакет J2', 'Junk packet J2')],
                        ['awg_j3', tr('Мусорный пакет J3', 'Junk packet J3')],
                      ] as const).map(([k, l]) => rowTxt(k, l, undefined, 'mono'))}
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
              {rowTxt('warp_local_address', tr('Локальный адрес туннеля', 'Client tunnel IP / CIDR'), '172.16.0.2/32', 'mono')}
              {rowTxt('warp_private_key', tr('Приватный ключ WARP', 'WARP private key'), undefined, 'mono', 'password')}
              {rowTxt('warp_peer_public_key', tr('Публичный ключ пира WARP', 'WARP peer public key'), 'bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=', 'mono')}
              {rowTxt('warp_server', tr('Сервер', 'Server'), 'engage.cloudflareclient.com')}
              {rowNum('warp_server_port', tr('Порт', 'Port'), 65535)}
              {([
                ['warp_reserved', 'Reserved'],
                ['warp_fake_packets', tr('Подставные пакеты', 'Fake packets')],
                ['warp_fake_packets_size', tr('Размер пакетов', 'Packet size')],
                ['warp_fake_packets_delay', tr('Задержка пакетов', 'Packet delay')],
                ['warp_fake_packets_mode', tr('Режим пакетов', 'Packet mode')],
              ] as const).map(([k, l]) => rowTxt(k, l, undefined, 'mono'))}
              {rowNum('warp_mtu', 'MTU', 65535)}
            </>
          )}

          {/* @tachyon-full-only:start */}
          {sourceType === 'warp_auto' && (
            <>
              {rowSel('warp_auto_protocol', tr('Протокол WARP Auto', 'WARP Auto protocol'), [
                { value: 'auto', label: tr('Авто', 'Auto') },
                ...mapPairs('awg20:AmneziaWG 2.0;awg31:AmneziaWG 3.1;masque:MASQUE;masque-h2:MASQUE H2;wg:WireGuard;awg:AmneziaWG'),
              ], 'auto')}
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
              {rowSel('warp_auto_match_mode', tr('Режим совпадения', 'Match mode'), [
                { value: 'and', label: tr('Все сервисы', 'All services') },
                { value: 'any', label: tr('Любой сервис', 'Any service') },
              ], 'and')}
              <FormRow label={tr('Проверяемые сервисы', 'Checked services')} desc={getFieldDesc('warp_auto_services')} dataField="warp_auto_services">
                <SearchableMultiSelect values={parseStringList(draft.warp_auto_services)} choices={WARP_AUTO_SERVICE_CHOICES} allowCustom showChips onChange={(next) => patch({ warp_auto_services: next })} />
              </FormRow>
              {rowTxt('warp_auto_check_custom_url', tr('URL проверки', 'Probe URL'), 'https://www.gstatic.com/generate_204')}
              {([
                ['warp_auto_check_youtube', 'YouTube'],
                ['warp_auto_check_discord', 'Discord'],
                ['warp_auto_check_telegram', 'Telegram'],
                ['warp_auto_replace_degraded', tr('Заменять слабые слоты', 'Replace degraded')],
                ['warp_auto_conservative', tr('Консервативный режим', 'Conservative mode')],
              ] as const).map(([k, l]) => rowSw(k, l))}
              {rowSel('warp_auto_resource_tier', tr('Профиль ресурсов', 'Resource tier'), [{ value: '', label: tr('Авто', 'Auto') }, ...mapPairs('low:Low;standard:Standard;high:High')])}
              {rowSel('warp_auto_scanner', tr('Сканер', 'Scanner'), mapPairs('auto:Auto;built_in:Built-in'), 'auto')}
              {rowNum('warp_auto_min_data_kb', tr('Мин. данные (КБ)', 'Min data (KB)'))}
              {rowTxt('warp_auto_sni', 'SNI', undefined, 'mono')}
              {([
                ['warp_auto_include_colos', tr('Вкл. ЦОД (IATA)', 'Incl. colos'), 'FRA, AMS, WAW'],
                ['warp_auto_exclude_colos', tr('Искл. ЦОД (IATA)', 'Excl. colos'), 'FRA, AMS, WAW'],
                ['warp_auto_include_colo_countries', tr('Вкл. страны ЦОД', 'Incl. colo countries'), 'DE, NL, PL'],
                ['warp_auto_exclude_colo_countries', tr('Искл. страны ЦОД', 'Excl. colo countries'), 'DE, NL, PL'],
                ['warp_auto_include_exit_countries', tr('Вкл. страны выхода', 'Incl. exit countries'), 'DE, NL, PL'],
                ['warp_auto_exclude_exit_countries', tr('Искл. страны выхода', 'Excl. exit countries'), 'DE, NL, PL'],
              ] as const).map(([k, lbl, ph]) => rowLst(k, lbl, ph))}
              <div class="ty-form-row">
                <LazyWarpAutoSlotsPanel sourceId={entityId(draft)} />
              </div>
            </>
          )}
          {/* @tachyon-full-only:end */}

          {sourceType === 'fptn' && (
            <>
              <FormRow label={tr('Токен доступа FPTN (fptn://)', 'FPTN access token (fptn://)')} desc={getFieldDesc('fptn_access_token')}>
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
              {rowSel('fptn_bypass_method', tr('Метод транспорта FPTN', 'FPTN transport method'), [
                { value: 'obfuscation', label: tr('Обфускация', 'Obfuscation') },
                ...mapPairs('split:Split;plain:Plain;auto-sni:Auto SNI;reality:Reality;sni_reality:SNI Reality;none:Direct TLS'),
              ], 'obfuscation')}
              {fptnServers.length > 0 ? (
                <FormRow label={tr('Предпочитаемый сервер FPTN', 'Preferred FPTN server')} desc={getFieldDesc('fptn_preferred_server')}>
                  <Select
                    value={asString(draft.fptn_preferred_server)}
                    onChange={(val) => patch({ fptn_preferred_server: val })}
                    options={[
                      { value: '', label: tr('Авто (из токена)', 'Auto (from token)') },
                      ...fptnServers.map((srv) => ({
                        value: srv.name || srv.host,
                        label: `${srv.name} (${srv.host}:${srv.port})`,
                      })),
                    ]}
                  />
                </FormRow>
              ) : (
                rowTxt('fptn_preferred_server', tr('Предпочитаемый сервер FPTN', 'Preferred FPTN server'), undefined, 'mono')
              )}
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

          {DIRECT_PROTOCOLS.has(sourceType) && (() => {
            const isUuidProto = sourceType === 'vless' || sourceType === 'vmess' || sourceType === 'tuic';
            return (
            <>
              {rowTxt('server', tr('Сервер', 'Server'), 'example.com', '', 'text', 'server')}
              {rowNum('server_port', tr('Порт', 'Port'), 65535, 'server_port')}
              <FormRow label={isUuidProto ? tr('UUID', 'UUID') : tr('Пароль', 'Password')}>
                <input
                  type="text"
                  class="ty-input"
                  data-field={isUuidProto ? 'uuid' : 'password'}
                  value={asString(draft.uuid || draft.password)}
                  onInput={(e) =>
                    patch(
                      isUuidProto
                        ? { uuid: (e.currentTarget as HTMLInputElement).value }
                        : { password: (e.currentTarget as HTMLInputElement).value },
                    )
                  }
                />
              </FormRow>
              {['socks', 'http', 'mixed', 'mieru', 'naive', 'trojan', 'shadowtls', 'trusttunnel', 'tewfai'].includes(sourceType) &&
                rowTxt('username', tr('Логин', 'Username'), undefined, '', 'text', 'username')}
              {(sourceType === 'shadowsocks' || sourceType === 'vmess') && (
                <FormRow label={tr('Метод шифрования', 'Cipher method')} desc={getFieldDesc('method')}>
                  <Combobox
                    inputDataField="method"
                    className="mono"
                    value={asString(draft.method)}
                    options={CIPHER_METHOD_OPTIONS}
                    placeholder="2022-blake3-aes-128-gcm"
                    onChange={(val) => patch({ method: val })}
                  />
                </FormRow>
              )}
              {sourceType === 'vless' && (
                <FormRow label="Flow" desc={getFieldDesc('flow')}>
                  <Combobox
                    inputDataField="flow"
                    className="mono"
                    value={asString(draft.flow)}
                    options={getFlowPresetOptions()}
                    placeholder="xtls-rprx-vision"
                    onChange={(val) => patch({ flow: val })}
                  />
                </FormRow>
              )}
              {['vless', 'vmess', 'trojan', 'hysteria2', 'tuic', 'anytls', 'naive', 'trusttunnel', 'tewfai', 'shadowtls', 'snell'].includes(sourceType) &&
                rowTxt('sni', 'SNI', undefined, '', 'text', 'sni')}
              {['vless', 'vmess', 'trojan', 'shadowsocks'].includes(sourceType) && (
                <>
                  {rowSel('transport', tr('Транспорт', 'Transport'), mapPairs('tcp:TCP;ws:WebSocket;grpc:gRPC;httpupgrade:HTTPUpgrade;xhttp:XHTTP'), 'tcp')}
                  {asString(draft.transport, 'tcp') !== 'tcp' && (
                    <>
                      {rowTxt('transport_path', tr('Путь транспорта', 'Transport path'), undefined, '', 'text', 'transport_path')}
                      {rowTxt('transport_host', tr('Заголовок Host', 'Host header'), undefined, '', 'text', 'transport_host')}
                    </>
                  )}
                </>
              )}
              {sourceType === 'vless' && (
                <>
                  {rowTxt('reality_public_key', tr('Публичный ключ Reality', 'Reality public key'), undefined, 'mono', 'text', 'reality_public_key')}
                  {rowTxt('reality_short_id', tr('Короткий ID Reality', 'Reality short ID'), undefined, 'mono', 'text', 'reality_short_id')}
                </>
              )}
              {['vless', 'vmess', 'trojan', 'hysteria2', 'tuic', 'anytls', 'naive', 'trusttunnel', 'tewfai', 'shadowtls', 'snell'].includes(sourceType) &&
                rowSw('insecure', tr('Пропускать проверку TLS', 'Allow insecure TLS'))}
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
                  {rowSel('snell_version', tr('Версия', 'Version'), mapPairs('4;5;6'), '4')}
                  {rowSel('snell_obfs', tr('Обфускация', 'Obfuscation'), [{ value: '', label: tr('Отключено', 'Disabled') }, ...mapPairs('http:HTTP;tls:TLS')])}
                  {Boolean(asString(draft.snell_obfs) && asString(draft.snell_obfs) !== 'none') &&
                    rowTxt('snell_obfs_host', 'Host', undefined, 'mono')}
                  {rowSw('snell_uot', 'UDP over TCP (UoT)')}
                </>
              )}
              {sourceType === 'mieru' && (
                <>
                  {rowSel('mieru_transport', tr('Транспорт', 'Transport'), mapPairs('TCP;UDP'), 'TCP')}
                  {rowSel('mieru_multiplexing', tr('Мультиплексирование', 'Multiplexing'), [{ value: '', label: tr('По умолчанию', 'Default') }, ...mapPairs('MULTIPLEXING_OFF;MULTIPLEXING_LOW;MULTIPLEXING_MIDDLE;MULTIPLEXING_HIGH')])}
                  {rowSel('mieru_handshake_mode', tr('Режим рукопожатия', 'Handshake mode'), [{ value: '', label: tr('По умолчанию', 'Default') }, ...mapPairs('HANDSHAKE_STANDARD;HANDSHAKE_NO_WAIT')])}
                </>
              )}
              {sourceType === 'naive' && (
                <>
                  {rowSw('naive_quic', 'QUIC / HTTP/3')}
                  {rowSw('naive_udp_over_tcp', 'UDP over TCP')}
                  {asBool(draft.naive_quic, false) && rowSel('naive_quic_congestion_control', tr('Контроль перегрузки', 'Congestion control'), [{ value: '', label: tr('По умолчанию', 'Default') }, ...mapPairs('bbr;bbr2;cubic;reno')])}
                  {rowArea('naive_extra_headers', tr('Заголовки HTTP', 'HTTP headers'), 2)}
                  {rowNum('naive_insecure_concurrency', tr('Потоки', 'Concurrency'), undefined, 'naive_insecure_concurrency')}
                </>
              )}
              {sourceType === 'shadowtls' && rowSel('shadowtls_version', tr('Версия', 'Version'), mapPairs('3;2'), '3')}
              {sourceType === 'trusttunnel' && (
                <>
                  {rowSw('trusttunnel_quic', 'QUIC')}
                  {rowSw('trusttunnel_health_check', tr('Проверка доступности', 'Health check'))}
                </>
              )}
              {sourceType === 'tewfai' && (
                <>
                  <FormRow label={tr('Транспорт', 'Transport')} desc={getFieldDesc('tewfai_transport')} dataField="tewfai_transport">
                    <SearchableMultiSelect values={parseStringList(draft.tewfai_transport)} choices={TEWFAI_TRANSPORT_CHOICES} allowCustom showChips onChange={(next) => patch({ tewfai_transport: next })} />
                  </FormRow>
                  {rowSel('tewfai_inner_cipher', tr('Внутренний шифр', 'Inner cipher'), [{ value: '', label: tr('Авто', 'Auto') }, ...mapPairs('aes-256-gcm;none')])}
                  {rowSel('tewfai_morph_profile', tr('Профиль маскирования', 'Morph profile'), [{ value: '', label: tr('По умолчанию', 'Default') }, ...mapPairs('auto;browsing;video;webrtc;bulk')])}
                  {rowSw('tewfai_desync_enabled', 'Desync')}
                </>
              )}
            </>
            );
          })()}

          {sourceType === 'openconnect' && (
            <>
              {rowTxt('server', tr('Сервер', 'Server'), undefined, '', 'text', 'server')}
              {rowNum('server_port', tr('Порт', 'Port'), 65535)}
              {rowSel('openconnect_protocol', tr('Протокол OpenConnect', 'OpenConnect protocol'), mapPairs('anyconnect:AnyConnect;gp:GlobalProtect;globalprotect:GlobalProtect (full);nc:Juniper NC;pulse:Pulse Secure;f5:F5;fortinet:Fortinet;array:Array'), 'anyconnect')}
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
              {sourceType === 'csqtt' && (
                <>
                  {rowTxt('csqtt_server', tr('Сервер', 'Server'), undefined, '', 'text', 'csqtt_server')}
                  {rowNum('csqtt_server_port', tr('Порт', 'Port'), 65535)}
                  {rowTxt('csqtt_password', tr('Пароль', 'Password'), undefined, '', 'password')}
                  {rowSel('csqtt_mode', tr('Режим', 'Mode'), mapPairs('csqtt;csqtt_v1;wg;raw'), 'csqtt')}
                </>
              )}
              {rowSel('csqtt_obfs', tr('Обфускация', 'Obfuscation'), mapPairs('audio;video;unified'), 'audio')}
              {rowTxt('csqtt_uri', 'URI')}
              {rowNum('csqtt_workers', tr('Потоки', 'Workers'))}
              {rowNum('csqtt_mtu', 'MTU')}
              {([
                ['csqtt_raw_port', tr('Локальный RAW-порт', 'RAW port')],
                ['csqtt_wg_port', tr('Порт WireGuard', 'WireGuard port')],
                ['csqtt_local_port', tr('Локальный порт', 'Local port')],
              ] as const).map(([k, l]) => rowNum(k, l, 65535, k))}
              {rowLst('csqtt_hashes', tr('Хеши сессий', 'Session hashes'))}
              {rowTxt('csqtt_turn_server', tr('Сервер TURN', 'TURN server'), undefined, 'mono')}
              {rowSel('csqtt_turn_transport', tr('Транспорт TURN', 'TURN transport'), [{ value: '', label: tr('Авто / Нет', 'Auto / None') }, ...mapPairs('auto;tcp;udp;tcp_tls;tls')])}
              {rowSel('csqtt_vk_auth_mode', tr('Режим авторизации VK', 'VK auth mode'), [{ value: '', label: tr('По умолчанию', 'Default') }, ...mapPairs('vkcalls;legacy;cookie;oneme;max;yandex;telemost')])}
              {([
                ['csqtt_turn_username', tr('Логин TURN', 'TURN username'), 'text'],
                ['csqtt_turn_password', tr('Пароль TURN', 'TURN password'), 'password'],
                ['csqtt_vk_cookie', 'VK Cookie', 'text'],
                ['csqtt_device_id', 'Device ID', 'text'],
                ['csqtt_wg_private_key', tr('Приватный ключ', 'Private key'), 'password'],
                ['csqtt_wg_peer_public_key', tr('Публичный ключ', 'Public key'), 'text'],
                ['csqtt_wg_address', tr('Адрес туннеля WG', 'WG address'), 'text'],
              ] as const).map(([k, l, t]) => rowTxt(k, l, undefined, 'mono', t))}
              {rowLst('csqtt_turn_urls', tr('URL TURN-серверов', 'TURN URLs'), 'turn:host:3478')}
              {rowLst('csqtt_vk_client_ids', 'VK Client ID', 'client_id')}
              {rowSw('csqtt_chunk1', tr('Фрейминг Chunk1', 'Chunk1 framing'))}
            </>
          )}

          {sourceType === 'mtproto' && (
            <>
              {rowTxt('server', tr('Сервер', 'Server'), undefined, '', 'text', 'server')}
              {rowNum('server_port', tr('Порт', 'Port'), 65535)}
              {rowSw('mtproto_telegram_ws', tr('Режим Telegram WebSocket Proxy', 'Telegram WebSocket Proxy mode'), true)}
              {!asBool(draft.mtproto_telegram_ws, true) ? (
                <>
                  {rowTxt('password', tr('Секретный ключ', 'Secret'))}
                  {rowSel('mtproto_transport', tr('Транспорт MTProto', 'MTProto transport'), mapPairs('intermediate;padded_intermediate;abridged;full'), 'intermediate')}
                </>
              ) : (
                <>
                  {rowTxt('mtproto_ws_path', tr('Путь WebSocket', 'WebSocket path'), undefined, 'mono', 'text', 'mtproto_ws_path')}
                  {rowSel('mtproto_ws_fallback', tr('Резервный адрес WebSocket', 'WebSocket fallback'), [
                    { value: 'direct', label: tr('Прямой TCP (direct)', 'Direct TCP (direct)') },
                    { value: 'reject', label: tr('Отклонять (reject)', 'Reject (reject)') },
                  ], 'direct')}
                  {rowTxt('mtproto_ws_dc_ips', tr('IP-адреса дата-центров', 'Datacenter IPs'))}
                </>
              )}
            </>
          )}

          {sourceType === 'openvpn' && (
            <>
              <FormRow label={tr('Импорт файла .ovpn', 'Import .ovpn file')}>
                {filePick(tr('Загрузить .ovpn', 'Load .ovpn'), '.ovpn,.conf,.txt', (t) => patch({ openvpn_config: t }))}
              </FormRow>
              {rowTxt('server', tr('Сервер', 'Server'), undefined, 'mono')}
              {rowNum('server_port', tr('Порт', 'Port'), 65535)}
              {rowTxt('username', tr('Логин', 'Username'), undefined, 'mono')}
              {rowTxt('password', tr('Пароль', 'Password'), undefined, 'mono', 'password')}
              {rowSel('openvpn_proto', tr('Протокол OpenVPN', 'OpenVPN protocol'), mapPairs('udp:UDP;tcp:TCP'), 'udp')}
              {rowTxt('openvpn_cipher', tr('Алгоритм шифрования', 'Cipher algorithm'), undefined, 'mono')}
              {rowTxt('openvpn_auth', tr('Алгоритм HMAC', 'HMAC auth algorithm'), undefined, 'mono')}
              {rowSel('openvpn_key_direction', tr('Направление ключа TLS', 'TLS key direction'), [{ value: '', label: tr('Авто', 'Auto') }, ...mapPairs('0;1')])}
              {rowNum('openvpn_mtu', 'MTU', 65535)}
              {([
                ['openvpn_ca', 'CA (PEM)', 3],
                ['openvpn_cert', tr('Сертификат (PEM)', 'Cert (PEM)'), 3],
                ['openvpn_key', tr('Ключ (PEM)', 'Key (PEM)'), 3],
                ['openvpn_tls_auth', 'TLS Auth (PEM)', 3],
                ['openvpn_tls_crypt', 'TLS Crypt (PEM)', 3],
                ['openvpn_config', tr('Конфиг .ovpn', '.ovpn config'), 5],
              ] as const).map(([k, l, r]) => rowArea(k, l, r))}
            </>
          )}

          {(sourceType === 'openvpn' || sourceType === 'openconnect') && (
            <>
              {rowLst('vpn_dns_domains', tr('Домены корпоративного Split-DNS (VPN DNS)', 'VPN Split-DNS domains'), 'corp.local')}
              {rowSw('vpn_disable_default_resolvers', tr('Отключить DNS-резолверы, выданные туннелем', 'Ignore tunnel-pushed default resolvers'))}
            </>
          )}

          {sourceType === 'masque' && (
            <>
              <FormRow label={tr('Импорт конфигурации', 'Config import')}>
                {filePick(tr('Импорт usque JSON', 'Import usque JSON'), '.json,application/json', (t) => {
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
                })}
              </FormRow>
              {rowTxt('masque_uri', 'URI', undefined, 'mono')}
              {rowTxt('masque_sni', 'SNI', undefined, 'mono')}
              {rowSel('masque_profile', tr('Профиль', 'Profile'), mapPairs('cloudflare:Cloudflare;standard:Standard'), 'cloudflare')}
              {rowSel('masque_vhttp_mode', tr('Режим HTTP/3', 'HTTP/3 mode'), mapPairs('auto:Auto;h3:HTTP/3;h2:HTTP/2'), 'auto')}
              {([
                ['masque_private_key', tr('Приватный ключ', 'Private key')],
                ['masque_public_key', tr('Публичный ключ', 'Public key')],
                ['masque_local_address', 'IPv4'],
                ['masque_ipv6', 'IPv6'],
              ] as const).map(([k, l]) => rowTxt(k, l, undefined, 'mono'))}
              {rowNum('masque_mtu', 'MTU', 65535)}
              <FormRow label={tr('Дополнительные конфиги MASQUE', 'Additional MASQUE configs')} desc={getFieldDesc('masque_configs')}>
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
              <FormRow label={tr('Ключ авторизации', 'Auth key')} desc={getFieldDesc('tailscale_auth_key')}>
                <div class="ty-stack" style={{ gap: '4px' }}>
                  <input
                    type="text"
                    class="ty-input mono"
                    autoComplete="off"
                    placeholder="tskey-auth-..."
                    value={asString(draft.tailscale_auth_key)}
                    onInput={(e) => patch({ tailscale_auth_key: (e.currentTarget as HTMLInputElement).value })}
                  />
                  <a
                    href="https://login.tailscale.com/admin/settings/keys"
                    target="_blank"
                    rel="noopener noreferrer"
                    style={{ fontSize: '11.5px' }}
                  >
                    {tr('Создать в Tailscale Admin Console', 'Generate in Tailscale Admin Console')}
                  </a>
                </div>
              </FormRow>
              {rowTxt('tailscale_control_url', tr('URL сервера управления', 'Control server URL'), 'https://controlplane.tailscale.com', 'mono')}
              {rowTxt('tailscale_hostname', tr('Имя узла', 'Hostname'))}
              {rowTxt('tailscale_use_exit_node', tr('Выходной узел', 'Exit node'))}
              {rowSw('tailscale_accept_routes', tr('Принимать маршруты', 'Accept routes'), true)}
              {rowSw('tailscale_accept_dns', 'MagicDNS', true)}
              {rowSw('tailscale_exit_node_allow_lan_access', tr('Доступ к LAN с выходным узлом', 'LAN access with exit node'))}
              {rowSw('tailscale_ephemeral', tr('Эфемерный узел', 'Ephemeral node'))}
            </>
          )}

          {sourceType === 'tor' && (
            <>
              {rowTxt('server', tr('Адрес прокси Tor', 'Tor proxy address'), '127.0.0.1', 'mono', 'text', 'server')}
              {rowNum('tor_socks_port', tr('Порт SOCKS5', 'SOCKS5 port'), 65535)}
              {rowLst('tor_bridges', tr('Мосты Tor', 'Tor bridges'), 'obfs4 ...')}
            </>
          )}

          {sourceType === 'desync' && (
            <DesyncFields
              draft={draft}
              patch={patch}
              ttlKey="desync_ttl"
              udpFakeKey="desync_quic_fake"
            />
          )}

          {sourceType === 'interface' && (
            <>
              <FormRow label={tr('Имя интерфейса', 'Interface name')} desc={getFieldDesc('interface_name')}>
                <div class="ty-stack" style={{ gap: '6px' }}>
                  <Combobox
                    className="mono"
                    value={asString(draft.interface_name)}
                    options={[
                      ...netIfaces.ifaces.map((it) => ({ value: it.name, label: it.label || it.name })),
                      ...Object.entries(READY_NETWORK_INTERFACE_PRESETS).map(([value, label]) => ({ value, label })),
                    ]}
                    placeholder="wg0 / tun0"
                    onChange={(val) => patch({ interface_name: val })}
                  />
                  <div class="ty-row" style={{ gap: '5px', flexWrap: 'wrap' }}>
                    {Object.entries(READY_NETWORK_INTERFACE_PRESETS).map(([val, lbl]) => (
                      <button
                        key={val}
                        type="button"
                        class={`btn btn-sm${asString(draft.interface_name) === val ? ' btn-primary' : ''}`}
                        onClick={() => patch({ interface_name: val })}
                      >
                        {lbl}
                      </button>
                    ))}
                  </div>
                </div>
              </FormRow>
              {rowSw('domain_resolver_enabled', tr('Собственный DNS-резолвер для интерфейса', 'Custom domain resolver for interface'))}
              {asBool(draft.domain_resolver_enabled, false) && (
                <>
                  {rowSel('domain_resolver_dns_type', tr('Протокол резолвера', 'Resolver protocol'), mapPairs('udp:UDP;tcp:TCP;tls:DoT (TLS);https:DoH (HTTPS)'), 'udp')}
                  {rowTxt('domain_resolver_dns_server', tr('DNS-сервер резолвера', 'Resolver DNS server'), '1.1.1.1', 'mono')}
                </>
              )}
            </>
          )}

          {sourceType === 'outbound_json' && (
            <>
              {rowArea('custom_json', 'Outbound JSON', 7, '{ "type": "socks", "server": "127.0.0.1", "server_port": 1080 }')}
              {rowLst('outbound_jsons', tr('JSON-объекты аутбаундов', 'Outbound JSON objects'), '{ "type": "socks", "tag": "extra" }')}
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
