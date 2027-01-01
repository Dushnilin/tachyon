import type { ComponentChildren } from 'preact';
import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord, StoreSnapshot } from '../../api/types';
import {
  COMMUNITY_LIST_SUPERSETS,
  CommunityListPicker,
  getDomainListHint,
} from '../../components/CommunityListPicker';
import { IconCheck, IconSparkles, IconZap, TachyonLogo } from '../../components/Icons';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { appStore, isFullFeatureAvailable, useAppSelector } from '../../store/appStore';
import { draftStore } from '../../store/draftStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asRecord, asString } from '../dashboard/helpers';
import { AmneziaPremiumPanel } from '../routes/AmneziaPremiumPanel';
import { ClientHelloPreview } from '../routes/ClientHelloPreview';
/* @tachyon-full-only:start */
import { openStrategyFuzzerModal } from '../analytics/diagnostic/StrategyFuzzerModal';
import { InboundWizardSteps } from './InboundWizardSteps';
import { WarpAutoWizardPanel } from './WarpAutoWizardPanel';
/* @tachyon-full-only:end */
import { getDesyncFoolingOptions, getDesyncModes, getDesyncPresets } from '../routes/types';
import './wizard.css';
import {
  CUSTOM_PROTO_LIST,
  DESYNC_FAKE_SNI_PRESETS,
  DIRECT_BYPASS_DNS_PRESETS,
  DIRECT_BYPASS_PRESETS,
  FPTN_BYPASS_MODES,
  PROTO_DEFAULTS,
  TRAFFIC_PRESETS,
  WIZARD_GLOBAL_DNS_PRESETS,
  WIZARD_QUICK_PRESETS,
  applyGeneratedWarpToDraft,
  applyQuickInputToDraft,
  applyQuickPresetToDraft,
  buildTrsUrls,
  buildWizardPreviewPayload,
  buildWizardSourceId,
  buildWizardStorePayload,
  canMethodUseUrlTest,
  createInitialWizardDraft,
  detectQuickConnectionInput,
  getOutboundMethods,
  getPreviewInputText,
  parseOvpnProfile,
  parsePreviewResponse,
  resolveMeasuredDnsPreset,
  resolveWizardSourceName,
  resolveWizardSourceType,
  type DirectDnsPresetId,
  type DnsBenchmarkMeasurement,
  type FptnServerOption,
  type WizardDirection,
  type WizardDraft,
  type WizardMethodId,
  type WizardPreviewResult,
  type WizardSectionRef,
  type WizardStep,
} from './wizardSteps';

/* @tachyon-full-only:start */
const LazyWarpAutoPanel = WarpAutoWizardPanel;

function openFuzzerLazily(onApply: (args: string) => void): void {
  openStrategyFuzzerModal({
    onApplyStrategy: (_engine, args) => {
      onApply(args);
    },
  });
}

function LazyInboundWizardSteps(props: {
  subStep: 2 | 3;
  onSubStepChange: (s: 2 | 3) => void;
  onBackToOutbound: () => void;
  onClose: () => void;
  onApplied: () => void;
}) {
  return <InboundWizardSteps {...props} hideStepPills />;
}
/* @tachyon-full-only:end */

export interface ConnectionWizardContentProps {
  modalId: string;
  initialDirection?: WizardDirection;
  onApplied?: () => void;
}

// Compact field descriptor format: "key|label|flags|placeholderOrOpts"
// key prefix '@'=base field, '~'=switch, '!'=select, '#'=number, '*'=password, '+'=textarea
// flags: 'f'=full width, 'm'=mono, 'M'=masque attr, 'O'=ovpn, 'I'=iface
type FieldSpec = { k: string; l: string; t: string; ph?: string; opts?: Array<[string, string]>; full?: boolean; mono?: boolean; attr?: string; base?: string };

const BASE_KEYS: Record<string, string> = { server: 'Сервер', port: 'Порт', username: 'Имя пользователя', password: 'Пароль', sni: 'TLS SNI' };
function decodeFields(rows: readonly string[]): FieldSpec[] {
  return rows.map((row) => {
    const [rawKey, rawLbl = '', flags = '', extra = ''] = row.split('|');
    const c = rawKey[0];
    const k = '@~!*#+'.includes(c) ? rawKey.slice(1) : rawKey;
    const t = c === '~' ? 'switch' : c === '!' ? 'select' : c === '#' ? 'number' : c === '*' ? 'password' : c === '+' ? 'textarea' : flags.includes('O') ? 'ovpn' : flags.includes('I') ? 'iface' : 'text';
    const base = c === '@' || flags.includes('O') || flags.includes('I') || k === 'openconnect_protocol' || k === 'custom_json' ? k : undefined;
    const l = rawLbl || BASE_KEYS[k] || k;
    return {
      k, l, t, base,
      full: flags.includes('f') || t === 'switch',
      mono: flags.includes('m'),
      attr: flags.includes('M') ? 'data-custom-masque-uri' : undefined,
      ph: t === 'select' ? undefined : extra || undefined,
      opts: t === 'select' ? extra.split(',').map((item) => { const [v, lbl] = item.split('='); return [v, lbl ?? v] as [string, string]; }) : undefined,
    };
  });
}

const DESYNC_SPLIT_POS_OPTIONS: ReadonlyArray<{ value: string; ru: string; en: string }> = [
  { value: 'midsld', ru: 'midsld (середина домена 2-го уровня)', en: 'midsld (2nd-level domain midpoint)' },
  { value: 'sni', ru: 'sni (начало SNI / Host)', en: 'sni (SNI / Host start)' },
  { value: 'sniext+1', ru: 'sniext+1 (начало расширения SNI + 1)', en: 'sniext+1 (SNI extension start + 1)' },
  { value: 'host+1', ru: 'host+1 (после первого символа хоста)', en: 'host+1 (after 1st host char)' },
  { value: 'midsld-2', ru: 'midsld-2 (до середины домена)', en: 'midsld-2 (before domain midpoint)' },
  { value: 'midsld+2', ru: 'midsld+2 (после середины домена)', en: 'midsld+2 (after domain midpoint)' },
  { value: 'endhost-1', ru: 'endhost-1 (перед концом домена)', en: 'endhost-1 (before host end)' },
  { value: 'extlen', ru: 'extlen (поле длины расширений TLS)', en: 'extlen (TLS extensions length field)' },
  { value: 'sni,endhost-1', ru: 'sni,endhost-1 (HostFakeSplit: границы хоста)', en: 'sni,endhost-1 (HostFakeSplit: host bounds)' },
  { value: '1,midsld', ru: '1,midsld (мульти-разрез: байт 1 + середина домена)', en: '1,midsld (multi-split: byte 1 + midsld)' },
  { value: '1,sniext+1,midsld', ru: '1,sniext+1,midsld (3 разреза: байт 1 + SNI ext + середина)', en: '1,sniext+1,midsld (3 splits)' },
  { value: '1,sniext+1,host+1,midsld-2,midsld,midsld+2,endhost-1', ru: '7-точечный разрез (1,sniext+1,host+1,midsld-2,midsld,midsld+2,endhost-1)', en: '7-point split' },
  { value: '1', ru: 'Байт 1', en: 'Byte 1' },
  { value: '2', ru: 'Байт 2', en: 'Byte 2' },
  { value: '3', ru: 'Байт 3', en: 'Byte 3' },
];

const DESYNC_SPLIT_POS_VALUE_SET = new Set(DESYNC_SPLIT_POS_OPTIONS.map((o) => o.value));

const DIRECT_BYPASS_SUPERSETS: Readonly<Record<string, readonly string[]>> = {
  ...COMMUNITY_LIST_SUPERSETS,
  ru_whitelist: ['ru_only_inside'],
};

const H = '@server||';
const P = '@port||m';
const U = '@username||';
const W = '*password|Пароль|';
const S = '@sni|TLS SNI|';
const PROTO_SPECS: Record<string, readonly string[]> = {
  anytls: [H, P, '*password|Пароль AnyTLS', S, 'anytls_alpn|ALPN|m|h2,http/1.1', '#anytls_min_idle_session|Min idle', 'anytls_idle_session_timeout|Idle timeout|m|30s', '~tls_insecure|Allow Insecure'],
  naive: [H, P, U, W, S, '!naive_quic_congestion_control|Congestion||bbr=BBR,bbr2=BBRv2,cubic=CUBIC,reno=Reno', '#naive_insecure_concurrency|Concurrency||1', '~naive_quic|HTTP/3 QUIC', '~naive_udp_over_tcp|UoT'],
  mieru: [H, '@port|Порт|m|2012-2022', U, W, '!mieru_transport|Транспорт||TCP,UDP', '!mieru_multiplexing|Mux||MULTIPLEXING_HIGH=High,MULTIPLEXING_MIDDLE=Mid,MULTIPLEXING_LOW=Low,MULTIPLEXING_OFF=Off', '!mieru_handshake_mode|Handshake||HANDSHAKE_STANDARD=Std,HANDSHAKE_NO_WAIT=0-RTT'],
  snell: [H, P, '*password|PSK', '!snell_version|Версия||4=v4,5=v5,6=v6', '!snell_obfs|Obfs||tls=TLS,http=HTTP,=None', 'snell_obfs_host|Obfs Host||www.bing.com', '~snell_uot|UoT'],
  masque: [H, P, 'masque_public_key|Public Key|m', 'masque_local_address|IPv4 CIDR|m|172.16.0.2/32', '#masque_mtu|MTU||1280', '@sni|SNI', 'masque_uri|MASQUE URI|fmM|https://...', '~masque_vhttp|vHTTP (H3)'],
  trusttunnel: [H, P, U, W, S, '~trusttunnel_quic|HTTP/3 QUIC', '~trusttunnel_health_check|Health Check'],
  tewfai: [H, '@port|Порт|m|8443', '@username|UUID', '*password|PSK', S, 'tewfai_transport|Transports|m|quic,h2,tcp', '!tewfai_inner_cipher|PQC Cipher||=Auto,aes-256-gcm=AES-256-GCM,none=None', '!tewfai_morph_profile|Morph||auto=Auto,browsing=Web,video=Video,webrtc=WebRTC,bulk=Bulk,=Default', '~tewfai_desync_enabled|First-Flight Desync'],
  csqtt: [H, '@port|Порт|m|46000', '*password|Ключ', '!csqtt_mode|Режим||csqtt,csqtt_v1,wg,raw', '!csqtt_obfs|obfs||audio,video,unified', 'csqtt_hashes|Хеши CSQTT|m', '#csqtt_workers|Воркеры||1', '#csqtt_mtu|MTU||1350', '!csqtt_turn_transport|TURN||=Auto,auto,tcp,udp,tcp_tls,tls', 'csqtt_turn_server|Сервер TURN|m', 'csqtt_turn_urls|URL TURN|m', 'csqtt_device_id|Device ID|m', 'csqtt_turn_username|TURN User', '*csqtt_turn_password|TURN Pass', '!csqtt_vk_auth_mode|VK Auth||=Default,vkcalls,legacy,cookie,oneme,max,yandex,telemost', '*csqtt_vk_cookie|VK Cookie', 'csqtt_vk_client_ids|VK Client IDs|m', '#csqtt_wg_port|WG Port||56000', '#csqtt_local_port|Local Port', '*csqtt_wg_private_key|WG Priv|m', 'csqtt_wg_peer_public_key|WG Pub|m', 'csqtt_wg_address|WG Addr|m|10.66.0.2/32', '~csqtt_chunk1|Chunk1'],
  shadowtls: [H, P, W, '!shadowtls_version|Версия||3=v3,2=v2,1=v1', '@sni|SNI|f|www.microsoft.com'],
  openconnect: [H, P, '!openconnect_protocol|Шлюз||anyconnect=AnyConnect,gp=GlobalProtect,fortinet=Fortinet,pulse=Pulse,nc=Juniper,f5=F5,array=Array', 'openconnect_authgroup|Auth Group', U, W, 'openconnect_servercert|pin-sha256:...|fm', '~openconnect_no_dtls|No DTLS'],
  openvpn: ['openvpn_config|OpenVPN (.ovpn)|fO', H, '@port|Порт|m|1194', '!openvpn_proto|Транспорт||udp=UDP,tcp=TCP', 'openvpn_cipher|Cipher|m|AES-256-GCM', U, W],
  tailscale: ['tailscale_auth_key|Auth Key|fm|tskey-auth-...', 'tailscale_hostname|Hostname||tachyon-router', 'tailscale_control_url|Control URL|m|https://controlplane.tailscale.com', 'tailscale_exit_node|Exit Node|fm', '~tailscale_accept_routes|Accept routes', '~tailscale_accept_dns|MagicDNS', '~tailscale_ephemeral|Ephemeral'],
  tor: ['tor_socks_host|SOCKS5 хост|m|127.0.0.1', '@port|SOCKS5 порт|m|9050', 'tor_bridges|Мосты Tor|fm|obfs4 ...'],
  interface: ['interface_name|Имя интерфейса|fI|wg0, awg0, tun0'],
  outbound_json: ['+custom_json|JSON outbound|fm|{"type":"vless","server":"..."}'],
};
const BASE_MAP: Record<string, keyof WizardDraft> = {
  server: 'customServer', port: 'customPort', username: 'customUsername', password: 'customPassword',
  sni: 'customSni', interface_name: 'customInterfaceName', custom_json: 'customJson',
  openvpn_config: 'customOpenvpnConfig', openconnect_protocol: 'customOpenconnectProtocol',
};
const getProtoFields = (proto: string): FieldSpec[] => decodeFields(PROTO_SPECS[proto] ?? PROTO_SPECS.anytls);

function Field({ label, children, full }: { label: string; children: ComponentChildren; full?: boolean }) {
  return (
    <label class="ty-wizard__field" style={full ? { gridColumn: '1 / -1' } : undefined}>
      <span class="ty-wizard__label">{label}</span>
      {children}
    </label>
  );
}

function readExistingSections(store: StoreSnapshot | null): WizardSectionRef[] {
  const raw = Array.isArray(store?.sections) ? store.sections : [];
  return raw
    .filter((item): item is JsonRecord => Boolean(item && typeof item === 'object'))
    .map((rec) => {
      const id = asString(rec.id);
      return id ? { id, label: asString(rec.label || rec.name, id) } : null;
    })
    .filter((item): item is WizardSectionRef => item !== null);
}

export function ConnectionWizardContent({
  modalId,
  initialDirection,
  onApplied,
}: ConnectionWizardContentProps) {
  const store = useAppSelector((s) => s.store);
  const statusInfo = useAppSelector((s) => s.status ?? {});
  const sysInfo = useAppSelector((s) => s.bootstrap?.system ?? {});
  const edition = useAppSelector((s) => s.edition);
  const capabilities = useAppSelector((s) => s.capabilities);

  const existingSections = useMemo(() => readExistingSections(store), [store]);

  let warpAutoEnabled = false;
  let fuzzerEnabled = false;
  let inboundWizardEnabled = false;
  /* @tachyon-full-only:start */
  warpAutoEnabled = edition === 'full' && capabilities.warp_auto !== false && isFullFeatureAvailable('warp_auto');
  fuzzerEnabled = edition === 'full' && capabilities.fuzzer !== false && isFullFeatureAvailable('fuzzer');
  inboundWizardEnabled = edition === 'full' && capabilities.server_inbounds !== false && isFullFeatureAvailable('server_inbounds');
  /* @tachyon-full-only:end */
  void edition;
  void capabilities;
  void isFullFeatureAvailable;

  const startInbound = Boolean(initialDirection === 'inbound' && inboundWizardEnabled);
  const methods = useMemo(() => getOutboundMethods(warpAutoEnabled), [warpAutoEnabled]);
  const [direction, setDirection] = useState<WizardDirection>(startInbound ? 'inbound' : 'outbound');
  const [inboundSubStep, setInboundSubStep] = useState<2 | 3>(2);

  const [draft, setDraft] = useState<WizardDraft>(() => ({
    ...createInitialWizardDraft(existingSections),
    step: initialDirection ? 2 : 1,
  }));
  const [warpBusy, setWarpBusy] = useState(false);
  const [fptnBusy, setFptnBusy] = useState(false);
  const [fptnServers, setFptnServers] = useState<FptnServerOption[]>([]);
  const [previewBusy, setPreviewBusy] = useState(false);
  const [previewResult, setPreviewResult] = useState<WizardPreviewResult | null>(null);
  const [previewError, setPreviewError] = useState('');
  const [applyBusy, setApplyBusy] = useState(false);
  const [stepError, setStepError] = useState('');
  const [dnsBenchBusy, setDnsBenchBusy] = useState(false);
  const [dnsBenchError, setDnsBenchError] = useState('');
  const [dnsBenchProgress, setDnsBenchProgress] = useState<{ pct: number; server: string } | null>(null);
  const [dnsBenchResult, setDnsBenchResult] = useState<DnsBenchmarkMeasurement | null>(null);
  const [detectedIfaces, setDetectedIfaces] = useState<string[]>(['wg0', 'awg0', 'tun0']);
  const [ifacesLoaded, setIfacesLoaded] = useState(false);
  const [customSplitPos, setCustomSplitPos] = useState(false);
  const [showAllLists, setShowAllLists] = useState(false);
  const [directHintKey, setDirectHintKey] = useState<string | null>(null);

  const coreInstalled =
    (sysInfo as JsonRecord).tachyon_core_installed !== false &&
    (sysInfo as JsonRecord).core_installed !== false &&
    (statusInfo as JsonRecord).core_installed !== false;

  useEffect(() => {
    if (ifacesLoaded || draft.method !== 'custom_proto' || draft.customProto !== 'interface') return;
    setIfacesLoaded(true);
    void endpoints.devices
      .networkInterfaces()
      .then((resp) => {
        const list = Array.isArray(resp.interfaces) ? resp.interfaces : [];
        const names = list
          .map((item) => (typeof item === 'string' ? item : asString(asRecord(item).name || asRecord(item).device)))
          .filter(Boolean);
        if (names.length > 0) setDetectedIfaces((prev) => Array.from(new Set([...prev, ...names])));
      })
      .catch(() => null);
  }, [draft.method, draft.customProto, ifacesLoaded]);

  const patchDraft = (patch: Partial<WizardDraft>) => {
    setStepError('');
    setDraft((prev) => ({ ...prev, ...patch }));
  };

  const patchExtra = (key: string, val: string | boolean | number) => {
    setStepError('');
    setDraft((prev) => ({
      ...prev,
      customExtra: { ...(prev.customExtra ?? {}), [key]: val },
      ...(key === 'masque_uri' ? { customMasqueUri: String(val) } : {}),
    }));
  };

  const visiblePresets = useMemo(
    () => WIZARD_QUICK_PRESETS.filter((p) => p.id !== 'dpi_desync_no_vpn' || coreInstalled),
    [coreInstalled],
  );
  const quickPreset = useMemo(
    () => visiblePresets.find((p) => p.id === draft.selectedQuickPresetId) ?? visiblePresets[0],
    [visiblePresets, draft.selectedQuickPresetId],
  );
  const quickDetection = useMemo(() => detectQuickConnectionInput(draft.quickInputText), [draft.quickInputText]);

  const setStep = (next: WizardStep) => {
    setStepError('');
    setDraft((prev) => ({ ...prev, step: next }));
  };

  const selectMethod = (method: WizardMethodId) => {
    setStepError('');
    setPreviewResult(null);
    setPreviewError('');
    setDraft((prev) => ({ ...prev, method, step: 2 }));
  };

  const resolveQuick = () => {
    const applied = applyQuickInputToDraft(applyQuickPresetToDraft(draft, quickPreset.id, existingSections), quickPreset, draft.quickInputText);
    if (!applied.ok) setStepError(tr(applied.detection.summaryRu, applied.detection.summaryEn));
    return applied.ok ? applied.next : null;
  };

  const handleQuickStepThrough = () => {
    if (draft.quickInputText.trim() || !quickPreset.requiresConnection) {
      const next = resolveQuick();
      if (next) setDraft({ ...next, step: 3 });
      return;
    }
    setDraft({ ...applyQuickPresetToDraft(draft, quickPreset.id, existingSections), step: 2 });
  };

  const handlePasteClipboard = async () => {
    try {
      if (typeof navigator !== 'undefined' && navigator.clipboard?.readText) {
        const text = await navigator.clipboard.readText();
        if (text.trim()) patchDraft({ quickInputText: text.trim() });
      }
    } catch {
      // Clipboard unavailable; user can paste manually.
    }
  };

  const handleGenerateWarp = async () => {
    setWarpBusy(true);
    setStepError('');
    try {
      const resp = await endpoints.sources.warpRegister();
      if (!asBool(resp.ok, true)) {
        setStepError(asString(resp.error, tr('Ошибка генерации WARP', 'WARP keygen error')));
        return;
      }
      setDraft((prev) => applyGeneratedWarpToDraft(prev, resp));
      showToast(tr('WARP: ключи созданы', 'WARP keys ready'), 'success');
    } catch (err) {
      setStepError(err instanceof Error ? err.message : String(err));
    } finally {
      setWarpBusy(false);
    }
  };

  const handleDecodeFptn = async () => {
    const token = draft.fptnToken.trim();
    if (!token) {
      setStepError(tr('Введите токен fptn://', 'Enter an fptn:// access token'));
      return;
    }
    setFptnBusy(true);
    setStepError('');
    try {
      const resp = await endpoints.sources.fptnDecode(token);
      if (!asBool(resp.ok, false)) {
        setStepError(asString(resp.error, tr('Ошибка декодирования FPTN', 'FPTN decode error')));
        return;
      }
      const servers = (Array.isArray(resp.servers) ? resp.servers : []).map((item, idx) => {
        const rec = asRecord(item);
        return { name: asString(rec.name || rec.host, `FPTN #${idx + 1}`), host: asString(rec.host), port: asNumber(rec.port, 443) };
      });
      setFptnServers(servers);
      if (servers.length > 0 && !draft.fptnPreferredServer) patchDraft({ fptnPreferredServer: servers[0].name });
      showToast(`FPTN: ${servers.length}`, 'success');
    } catch (err) {
      setStepError(err instanceof Error ? err.message : String(err));
    } finally {
      setFptnBusy(false);
    }
  };

  const handleAmneziaFile = (ev: Event) => {
    const file = (ev.currentTarget as HTMLInputElement).files?.[0];
    if (!file) return;
    void file.text().then((text) => {
      const autoName = file.name.replace(/\.(conf|wg|txt)$/i, '');
      setDraft((prev) => ({ ...prev, amneziaText: text, connName: prev.connName.trim() ? prev.connName : autoName }));
    });
  };

  const handleOvpnFile = (ev: Event) => {
    const inp = ev.currentTarget as HTMLInputElement;
    const file = inp.files?.[0];
    if (!file) return;
    void file.text().then((text) => {
      const parsed = parseOvpnProfile(text);
      const autoName = file.name.replace(/\.(ovpn|conf|txt)$/i, '');
      setDraft((prev) => ({
        ...prev, customOpenvpnConfig: text,
        customServer: parsed.server ?? prev.customServer, customPort: parsed.port ?? prev.customPort,
        connName: prev.connName.trim() ? prev.connName : autoName,
        customExtra: { ...(prev.customExtra ?? {}), ...(parsed.proto ? { openvpn_proto: parsed.proto } : {}), ...(parsed.cipher ? { openvpn_cipher: parsed.cipher } : {}) },
      }));
    });
    inp.value = '';
  };

  const handlePreview = async () => {
    const rawInput = getPreviewInputText(draft);
    if (!rawInput) {
      setPreviewError(tr('Нет ссылки для предпросмотра', 'No link to preview'));
      return;
    }
    setPreviewBusy(true);
    setPreviewError('');
    try {
      const resp = await endpoints.wizard.preview(buildWizardPreviewPayload(rawInput));
      const parsed = parsePreviewResponse(resp);
      setPreviewResult(parsed);
      if (!parsed.ok) setPreviewError(parsed.error || tr('Не удалось распознать узлы', 'Failed to parse nodes'));
    } catch (err) {
      setPreviewError(err instanceof Error ? err.message : String(err));
      setPreviewResult(null);
    } finally {
      setPreviewBusy(false);
    }
  };

  const validateStep2 = (d: WizardDraft = draft): boolean => {
    const err =
      d.method === 'subscription' && !d.subUrl.trim() ? tr('Укажите URL', 'Enter URL')
      : d.method === 'proxy_links' && !d.proxyLinksText.trim() ? tr('Вставьте ссылки', 'Paste links')
      : d.method === 'amnezia_config' && !d.amneziaText.trim() ? tr('Вставьте .conf или vpn://', 'Paste .conf or vpn://')
      : d.method === 'amnezia_premium' && !d.amneziaPremiumKey.trim() ? tr('Введите ключ vpn://', 'Enter vpn:// key')
      : d.method === 'fptn' && !d.fptnToken.trim() ? tr('Введите токен fptn://', 'Enter fptn:// token')
      : '';
    if (err) setStepError(err);
    return !err;
  };

  const applyWizardDraft = async (nextDraft: WizardDraft, saveOnly = false) => {
    setApplyBusy(true);
    setStepError('');
    try {
      let effectiveDraft = nextDraft;
      if (effectiveDraft.method === 'warp' && !effectiveDraft.warpPrivateKey.trim()) {
        try {
          showToast(tr('Регистрация WARP...', 'Registering WARP...'), 'info');
          const reg = await endpoints.sources.warpRegister();
          if (asBool(reg.ok, true)) {
            effectiveDraft = applyGeneratedWarpToDraft(effectiveDraft, reg);
            setDraft(effectiveDraft);
          }
        } catch {
          // Proceed even if auto-registration is unreachable.
        }
      }

      let baseStore = appStore.getState().store;
      try {
        const fetched = await endpoints.store.get();
        if (fetched && typeof fetched === 'object') baseStore = fetched;
      } catch {
        // Fallback to cached bootstrap store.
      }
      const payload = buildWizardStorePayload(baseStore ?? { settings: {} }, effectiveDraft, previewResult);
      const res = saveOnly
        ? await endpoints.store.put(payload as unknown as JsonRecord)
        : await endpoints.wizard.apply(payload);
      if (res && res.ok === false) {
        setStepError(asString(res.error, tr('Не удалось применить настройки', 'Failed to apply configuration')));
        return;
      }
      const nextBootstrap = await appStore.refreshBootstrap();
      if (nextBootstrap?.store) draftStore.initBaseline(nextBootstrap.store);
      showToast(
        saveOnly ? tr('Черновик сохранён', 'Draft saved') : tr('Подключение применено', 'Connection applied'),
        'success',
      );
      onApplied?.();
      closeModal(modalId);
    } catch (err) {
      setStepError(err instanceof Error ? err.message : String(err));
    } finally {
      setApplyBusy(false);
    }
  };

  const handleQuickLaunch = async () => {
    const next = resolveQuick();
    if (!next) return;
    setDraft(next);
    await applyWizardDraft(next);
  };

  const handleRunDnsBenchmark = async () => {
    setDnsBenchBusy(true);
    setDnsBenchError('');
    setDnsBenchProgress({ pct: 0, server: '' });
    patchDraft({ globalDnsPreset: 'autotune' });
    try {
      let resp: JsonRecord | null = null;
      try {
        await endpoints.dns.benchmarkStart();
        for (let i = 0; i < 25; i++) {
          const st = await endpoints.dns.benchmarkStatus();
          setDnsBenchProgress({ pct: Math.max(0, Math.min(100, asNumber(st.progress_pct ?? st.progress, 0))), server: asString(st.current_server) });
          if (st.running === false || st.completed === true || Array.isArray(st.results)) {
            resp = st;
            break;
          }
          await new Promise((r) => window.setTimeout(r, 400));
        }
      } catch {
        resp = await endpoints.dns.benchmark();
      }
      const measured = resolveMeasuredDnsPreset(resp ?? (await endpoints.dns.benchmark()));
      if (!measured) {
        setDnsBenchError(tr('Нет доступного DNS', 'No DNS reachable'));
        return;
      }
      setDnsBenchResult(measured);
      patchDraft({
        globalDnsPreset: 'autotune',
        autotuneDnsType: measured.dnsType,
        autotuneDnsServers: measured.servers,
        autotuneDnsBootstrap: measured.bootstrap,
      });
      showToast(`DNS: ${measured.label}${measured.latencyMs > 0 ? ` (${measured.latencyMs} мс)` : ''}`, 'success');
    } catch (err) {
      setDnsBenchError(err instanceof Error ? err.message : String(err));
    } finally {
      setDnsBenchBusy(false);
      setDnsBenchProgress(null);
    }
  };

  const toggleListItem = (list: string[], key: string) =>
    list.includes(key) ? list.filter((k) => k !== key) : [...list, key];

  const stepsMeta =
    direction === 'inbound'
      ? ([
          { num: 1, label: tr('Тип', 'Type') },
          { num: 2, label: tr('Протокол сервера', 'Server Protocol') },
          { num: 3, label: tr('Параметры запуска', 'Launch Settings') },
        ] as const)
      : ([
          { num: 1, label: tr('Тип', 'Type') },
          { num: 2, label: tr('Подключение', 'Connection') },
          { num: 3, label: tr('Маршрут и списки', 'Routing & Lists') },
          { num: 4, label: tr('DNS и Игры / РФ', 'DNS & Games / Direct') },
        ] as const);

  const currentStep = direction === 'inbound' ? inboundSubStep : draft.step;
  const sourceIdPreview = buildWizardSourceId(draft);
  const trsUrlsPreview = useMemo(() => buildTrsUrls(draft.selectedLists), [draft.selectedLists]);
  const selectedDnsPreset =
    WIZARD_GLOBAL_DNS_PRESETS.find((p) => p.id === draft.globalDnsPreset) ?? WIZARD_GLOBAL_DNS_PRESETS[0];

  const renderProtoField = (spec: FieldSpec) => {
    const extra = draft.customExtra ?? {};
    const cls = `ty-input${spec.mono ? ' mono' : ''}`;
    const pDefs = PROTO_DEFAULTS[draft.customProto] ?? {};
    const baseKey = spec.base ? BASE_MAP[spec.base] : undefined;
    const readVal = () =>
      baseKey ? String(draft[baseKey] ?? '') : String(extra[spec.k] ?? pDefs[spec.k] ?? (spec.k === 'masque_uri' ? draft.customMasqueUri : ''));
    const writeVal = (val: string) => {
      if (spec.base === 'openvpn_config') {
        const parsed = parseOvpnProfile(val);
        setDraft((prev) => ({
          ...prev, customOpenvpnConfig: val,
          customServer: parsed.server ?? prev.customServer, customPort: parsed.port ?? prev.customPort,
          customExtra: { ...(prev.customExtra ?? {}), ...(parsed.proto ? { openvpn_proto: parsed.proto } : {}), ...(parsed.cipher ? { openvpn_cipher: parsed.cipher } : {}) },
        }));
      } else if (baseKey) {
        patchDraft({ [baseKey]: val } as Partial<WizardDraft>);
      } else {
        patchExtra(spec.k, val);
      }
    };

    if (spec.t === 'switch') {
      return (
        <div key={spec.k} style={spec.full ? { gridColumn: '1 / -1' } : undefined}>
          <Switch checked={Boolean(extra[spec.k] ?? pDefs[spec.k])} onChange={(next) => patchExtra(spec.k, next)} label={spec.l} />
        </div>
      );
    }
    if (spec.t === 'ovpn') {
      return (
        <div key={spec.k} class="ty-wizard__field" style={{ gridColumn: '1 / -1' }}>
          <div class="ty-wizard__bar">
            <span class="ty-wizard__label">{spec.l}</span>
            <label class="btn btn-sm" style={{ cursor: 'pointer' }}>
              {tr('Загрузить .ovpn', 'Upload .ovpn profile')}
              <input type="file" accept=".ovpn,.conf,.txt" data-wizard-ovpn-file="true" hidden onChange={handleOvpnFile} />
            </label>
          </div>
          <textarea
            class="ty-textarea mono"
            rows={4}
            data-custom-openvpn-config
            placeholder={'client\ndev tun\nproto udp\nremote ...'}
            value={draft.customOpenvpnConfig}
            onInput={(e) => writeVal((e.currentTarget as HTMLTextAreaElement).value)}
          />
        </div>
      );
    }
    if (spec.t === 'iface') {
      const selectedIfaces = draft.customInterfaceName
        .split(/[\s,]+/)
        .map((x) => x.trim())
        .filter(Boolean);
      const selectedSet = new Set(selectedIfaces);
      return (
        <div key={spec.k} class="ty-wizard__field" style={{ gridColumn: '1 / -1' }}>
          <span class="ty-wizard__label">{spec.l}</span>
          <input type="text" class={cls} placeholder={spec.ph} value={readVal()} onInput={(e) => writeVal((e.currentTarget as HTMLInputElement).value)} />
          <div class="ty-wizard__chip-grid" data-wizard-iface-chips>
            {detectedIfaces.map((name) => {
              const active = selectedSet.has(name);
              return (
                <button
                  key={name}
                  type="button"
                  data-iface-chip={name}
                  class={`btn btn-sm${active ? ' btn-primary' : ''}`}
                  onClick={() => {
                    const next = active
                      ? selectedIfaces.filter((x) => x !== name)
                      : [...selectedIfaces, name];
                    writeVal(next.join(', '));
                  }}
                >
                  {name}
                </button>
              );
            })}
          </div>
        </div>
      );
    }
    if (spec.t === 'textarea') {
      return (
        <Field key={spec.k} label={spec.l} full={spec.full}>
          <textarea class={`ty-textarea${spec.mono ? ' mono' : ''}`} rows={5} placeholder={spec.ph} value={readVal()} onInput={(e) => writeVal((e.currentTarget as HTMLTextAreaElement).value)} />
        </Field>
      );
    }
    if (spec.t === 'select') {
      return (
        <Field key={spec.k} label={spec.l} full={spec.full}>
          <select class="ty-select" value={readVal()} onChange={(e) => writeVal((e.currentTarget as HTMLSelectElement).value)}>
            {(spec.opts ?? []).map(([v, lbl]) => <option key={v} value={v}>{lbl}</option>)}
          </select>
        </Field>
      );
    }
    const inputProps = spec.attr ? { [spec.attr]: 'true' } : {};
    return (
      <Field key={spec.k} label={spec.l} full={spec.full}>
        <input
          type={spec.t ?? 'text'}
          class={cls}
          placeholder={spec.ph}
          value={readVal()}
          {...inputProps}
          onInput={(e) => writeVal((e.currentTarget as HTMLInputElement).value)}
        />
        {spec.k === 'tailscale_auth_key' && (
          <span class="ty-muted" style={{ fontSize: '11.5px', marginTop: '2px' }} data-tailscale-auth-hint>
            {tr(
              'Если оставить пустым, ссылка для входа появится в логах сервиса.',
              'If omitted, an interactive login URL is printed in the service logs.',
            )}
          </span>
        )}
      </Field>
    );
  };

  let warpAutoSlot: ComponentChildren = null;
  let fuzzerAction: ComponentChildren = null;
  let inboundWizardSlot: ComponentChildren = null;
  let inboundDirectionCard: ComponentChildren = null;
  /* @tachyon-full-only:start */
  if (warpAutoEnabled && draft.method === 'warp_auto') {
    warpAutoSlot = <LazyWarpAutoPanel sourceId={sourceIdPreview} draft={draft} onPatch={patchDraft} />;
  }
  if (fuzzerEnabled && draft.method === 'desync') {
    fuzzerAction = (
      <button
        type="button"
        class="btn btn-sm"
        data-wizard-open-fuzzer
        onClick={() => openFuzzerLazily((args) => patchDraft({ method: 'desync', desyncPreset: 'custom', desyncOpts: args }))}
      >
        <IconSparkles size={13} />
        <span>{tr('Подобрать стратегию сканером', 'Scan Strategies')}</span>
      </button>
    );
  }
  if (inboundWizardEnabled && direction === 'inbound') {
    inboundWizardSlot = (
      <LazyInboundWizardSteps
        subStep={inboundSubStep}
        onSubStepChange={setInboundSubStep}
        onBackToOutbound={() => {
          setDirection('outbound');
          setStep(1);
        }}
        onClose={() => closeModal(modalId)}
        onApplied={() => onApplied?.()}
      />
    );
  }
  if (inboundWizardEnabled) {
    inboundDirectionCard = (
      <button
        type="button"
        class={`tachyon-wizard__choice-card${direction === 'inbound' ? ' is-selected' : ''}`}
        data-direction-btn="inbound"
        onClick={() => {
          setDirection('inbound');
          setInboundSubStep(2);
        }}
      >
        <div class="tachyon-wizard__choice-head">
          <span class="ty-wizard__method-title">{tr('Входящий сервер на роутере (Инбаунд)', 'Inbound Server on Router (Host)')}</span>
          <span class="tachyon-wizard__choice-badge">INBOUND</span>
        </div>
        <span class="ty-wizard__method-desc">
          {tr('Свой VPN/прокси-сервер (VLESS, AWG, HY2, TUIC, TewFai, AnyTLS).', 'Host your own VPN/proxy server on this router.')}
        </span>
      </button>
    );
  }
  /* @tachyon-full-only:end */

  const header = (
    <div class="tachyon-wizard__header">
      <div class="tachyon-wizard__brand">
        <TachyonLogo size={42} />
        <div class="tachyon-wizard__brand-text">
          <h3 class="tachyon-wizard__title">{tr('Мастер подключения Tachyon', 'Tachyon Connection Wizard')}</h3>
          <p class="tachyon-wizard__caption">
            {direction === 'outbound'
              ? tr('Исходящий маршрут и оптимизация трафика', 'Outbound routing')
              : tr('VPN / Прокси сервер на роутере', 'Host VPN server')}
          </p>
        </div>
      </div>
      <div class="tachyon-wizard__steps" role="tablist">
        {stepsMeta.map((s) => (
          <button
            key={s.num}
            type="button"
            role="tab"
            aria-selected={currentStep === s.num}
            data-wizard-step={s.num}
            class={['tachyon-wizard__step-pill', currentStep === s.num ? 'is-active' : '', currentStep > s.num ? 'is-done' : ''].filter(Boolean).join(' ')}
            onClick={() => {
              if (direction === 'inbound') {
                if (s.num === 1) {
                  setDirection('outbound');
                  setStep(1);
                } else {
                  setInboundSubStep(s.num as 2 | 3);
                }
              } else {
                if (draft.step === 2 && s.num > 2 && !validateStep2()) return;
                setStep(s.num as WizardStep);
              }
            }}
          >
            <span class="ty-wizard__step-num">{currentStep > s.num ? <IconCheck size={11} /> : s.num}</span>
            <span class="ty-wizard__step-label">{s.label}</span>
          </button>
        ))}
      </div>
    </div>
  );

  if (inboundWizardSlot) {
    return (
      <div class="ty-wizard" data-connection-wizard data-wizard-direction="inbound">
        {header}
        {inboundWizardSlot}
      </div>
    );
  }

  const wan6Val = asString((statusInfo as JsonRecord).wan6_prefix || (statusInfo as JsonRecord).wan_ipv6 || sysInfo.wan6_ip);
  const fakeipOn = (store?.settings as JsonRecord | undefined)?.fakeip_enabled !== false && (store?.settings as JsonRecord | undefined)?.fakeip_enabled !== '0';
  const fakeipRange = asString((statusInfo as JsonRecord).fakeip_ipv6_range ?? (store?.settings as JsonRecord | undefined)?.fakeip_inet6_range, '2001:2::/48');
  const activeDnsStrategy = draft.ipv6Mode === 'off' ? 'ipv4_only' : draft.wizardDnsStrategy ?? 'prefer_ipv4';

  return (
    <div class="ty-wizard" data-connection-wizard data-wizard-direction="outbound">
      {header}

      {stepError && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{stepError}</div>}

      {draft.step === 1 && (
        <div class="ty-wizard__body">
          <div class="tachyon-wizard__quick-hero">
            <div class="tachyon-wizard__quick-hero-head">
              <div class="tachyon-wizard__quick-hero-titles">
                <div class="tachyon-wizard__quick-hero-title">
                  <IconZap size={15} />
                  <span>{tr('Быстрый старт по пресету — вставьте подписку и всё запустится', '1-Click Preset Quick Start — paste subscription & launch')}</span>
                </div>
                <p class="tachyon-wizard__quick-hero-sub">
                  {tr('Выберите сценарий и вставьте подписку или ключи.', 'Pick a preset and paste links.')}
                </p>
              </div>
            </div>

            <div class="tachyon-wizard__quick-presets-grid">
              {visiblePresets.map((preset) => {
                const selected = preset.id === quickPreset.id;
                const tags = tr('ru', 'en') === 'ru' ? preset.tagsRu : preset.tagsEn;
                return (
                  <button
                    key={preset.id}
                    type="button"
                    data-quick-preset-id={preset.id}
                    class={`tachyon-wizard__quick-preset-card${selected ? ' is-selected' : ''}`}
                    onClick={() => setDraft((prev) => applyQuickPresetToDraft(prev, preset.id, existingSections))}
                  >
                    <div class="tachyon-wizard__quick-preset-top">
                      <div class="tachyon-wizard__quick-preset-title-wrap">
                        <span class="tachyon-wizard__quick-preset-title">{tr(preset.titleRu, preset.titleEn)}</span>
                        <div class="tachyon-wizard__quick-preset-tags">
                          {tags.map((tag) => <span key={tag} class="tachyon-wizard__quick-preset-tag">{tag}</span>)}
                        </div>
                      </div>
                      <span class={`tachyon-wizard__quick-preset-badge${preset.id === 'ru_all_in_one' ? ' is-hit' : ''}`}>
                        {tr(preset.badgeRu, preset.badgeEn)}
                      </span>
                    </div>
                    <span class="tachyon-wizard__quick-preset-desc">{tr(preset.descRu, preset.descEn)}</span>
                  </button>
                );
              })}
            </div>

            <div class="tachyon-wizard__quick-input-box">
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px' }}>
                <label class="ty-wizard__label">
                  {quickPreset.requiresConnection
                    ? tr('Ссылка на подписку или ключи прокси', 'Subscription URL or links')
                    : tr('Подписка или ключи (опц. для Desync)', 'Links (optional for Desync)')}
                </label>
                <button type="button" class="btn btn-sm" onClick={() => void handlePasteClipboard()}>
                  {tr('Вставить из буфера', 'Paste from clipboard')}
                </button>
              </div>
              <textarea
                class="ty-textarea"
                rows={2}
                data-wizard-quick-input
                value={draft.quickInputText}
                placeholder="https://... | vless://... | vpn://..."
                onInput={(e) => patchDraft({ quickInputText: (e.currentTarget as HTMLTextAreaElement).value })}
              />
              <div class={['tachyon-wizard__quick-detect', !draft.quickInputText.trim() ? 'is-idle' : quickDetection.valid ? 'is-valid' : 'is-invalid'].join(' ')}>
                {!draft.quickInputText.trim() && !quickPreset.requiresConnection
                  ? tr('✓ Без подписки (Core Desync)', '✓ Core Desync')
                  : tr(quickDetection.summaryRu, quickDetection.summaryEn)}
              </div>
            </div>

            <div class="tachyon-wizard__quick-actions">
              <button type="button" class="btn btn-primary tachyon-wizard__quick-launch-btn" data-wizard-quick-launch disabled={applyBusy} onClick={() => void handleQuickLaunch()}>
                <IconZap size={14} />
                <span>{applyBusy ? tr('Запуск...', 'Launching...') : tr('Подключить и запустить в 1 клик', 'Connect & Launch in 1 Click')}</span>
              </button>
              <button type="button" class="btn" disabled={applyBusy} onClick={handleQuickStepThrough}>
                {tr('Настроить по шагам →', 'Step-by-step →')}
              </button>
            </div>
          </div>

          <div class="tachyon-wizard__manual-divider">
            {tr('Или ручная настройка по шагам', 'Or manual setup')}
          </div>

          <div class="tachyon-wizard__cards-2col">
            <button
              type="button"
              class={`tachyon-wizard__choice-card${direction === 'outbound' ? ' is-selected' : ''}`}
              data-direction-btn="outbound"
              onClick={() => {
                setDirection('outbound');
                setStep(2);
              }}
            >
              <div class="tachyon-wizard__choice-head">
                <span class="ty-wizard__method-title">{tr('Исходящее подключение (Аутбаунд)', 'Outbound Connection')}</span>
                <span class="tachyon-wizard__choice-badge">OUTBOUND</span>
              </div>
              <span class="ty-wizard__method-desc">
                {tr('Подписка, VLESS / HY2 / TUIC, AWG, WARP, Desync, OpenVPN, Tor.', 'Manual protocol and routing setup.')}
              </span>
            </button>
            {inboundDirectionCard}
          </div>
        </div>
      )}

      {draft.step === 2 && (
        <div class="ty-wizard__body">
          <div class="tachyon-wizard__methods-grid">
            {methods.map((m) => (
              <button
                key={m.id}
                type="button"
                data-wizard-method={m.id}
                class={`tachyon-wizard__choice-card${draft.method === m.id ? ' is-selected' : ''}`}
                onClick={() => selectMethod(m.id)}
              >
                <div class="tachyon-wizard__choice-head">
                  <span class="ty-wizard__method-title">{tr(m.titleRu, m.titleEn ?? m.titleRu)}</span>
                  <span class="tachyon-wizard__method-badge">{m.badge}</span>
                </div>
                <span class="ty-wizard__method-desc">{tr(m.descRu, m.descEn ?? m.descRu)}</span>
              </button>
            ))}
          </div>

          <div class="ty-wizard__panel">
            <Field label={tr('Название подключения', 'Connection name')}>
              <input type="text" class="ty-input" data-wizard-conn-name value={draft.connName} placeholder={resolveWizardSourceName(draft)} onInput={(e) => patchDraft({ connName: (e.currentTarget as HTMLInputElement).value })} />
            </Field>

            {draft.method === 'subscription' && (
              <div class="ty-stack" style={{ gap: '8px' }}>
                <Field label={tr('Ссылка на подписку (URL)', 'Subscription URL')}>
                  <input type="url" class="ty-input" data-wizard-sub-url value={draft.subUrl} placeholder="https://example.com/sub" onInput={(e) => patchDraft({ subUrl: (e.currentTarget as HTMLInputElement).value })} />
                </Field>
                <div class="ty-wizard__row-2">
                  <Field label={tr('Интервал обновления', 'Update interval')}>
                    <Select value={draft.subUpdateInterval ?? '6h'} options={['1h', '3h', '6h', '12h', '24h'].map((v) => ({ value: v, label: v }))} onChange={(val) => patchDraft({ subUpdateInterval: val })} />
                  </Field>
                  <Field label={tr('Префикс узлов (опц.)', 'Node prefix (opt.)')}>
                    <input type="text" class="ty-input" value={draft.subPrefixNodes ?? ''} placeholder="EU" onInput={(e) => patchDraft({ subPrefixNodes: (e.currentTarget as HTMLInputElement).value })} />
                  </Field>
                </div>
                <Switch checked={draft.subAutoUpdate !== false} onChange={(next) => patchDraft({ subAutoUpdate: next })} label={tr('Автообновление подписки', 'Auto-update subscription')} />
              </div>
            )}

            {draft.method === 'proxy_links' && (
              <Field label={tr('Прокси-ссылки (по одной на строку)', 'Proxy links (one per line)')}>
                <textarea class="ty-textarea" rows={6} data-wizard-proxy-links value={draft.proxyLinksText} placeholder={'vless://...\nhysteria2://...\ntuic://...'} onInput={(e) => patchDraft({ proxyLinksText: (e.currentTarget as HTMLTextAreaElement).value })} />
              </Field>
            )}

            {draft.method === 'amnezia_config' && (
              <div class="ty-wizard__field">
                <div class="ty-wizard__bar">
                  <span class="ty-wizard__label">{tr('Ключ vpn:// или содержимое файла .conf', 'vpn:// link or .conf file content')}</span>
                  <div style={{ display: 'flex', gap: '6px', flexWrap: 'wrap' }}>
                    <label class="btn btn-sm" style={{ cursor: 'pointer' }}>
                      {tr('Загрузить файл .conf', 'Upload .conf file')}
                      <input type="file" accept=".conf,.wg,.txt" data-wizard-amnezia-file="true" hidden onChange={handleAmneziaFile} />
                    </label>
                    <button type="button" class="btn btn-sm" onClick={() => patchDraft({ method: 'amnezia_premium' })}>
                      {tr('Это ключ Amnezia Premium?', 'Is this an Amnezia Premium key?')}
                    </button>
                  </div>
                </div>
                <textarea class="ty-textarea" rows={6} data-wizard-amnezia-text value={draft.amneziaText} placeholder="vpn://... или [Interface] ... [Peer] ..." onInput={(e) => patchDraft({ amneziaText: (e.currentTarget as HTMLTextAreaElement).value })} />
              </div>
            )}

            {draft.method === 'amnezia_premium' && (
              <AmneziaPremiumPanel
                sourceId={sourceIdPreview}
                isExisting={false}
                apiKey={draft.amneziaPremiumKey}
                endpoint={draft.amneziaPremiumEndpoint}
                publicKey={draft.amneziaPremiumPublicKey}
                protocol={draft.amneziaPremiumProtocol}
                countries={draft.amneziaPremiumCountries}
                metaRaw={draft.amneziaPremiumMeta}
                onApiKeyChange={(val) => patchDraft({ amneziaPremiumKey: val })}
                onEndpointChange={(val) => patchDraft({ amneziaPremiumEndpoint: val })}
                onPublicKeyChange={(val) => patchDraft({ amneziaPremiumPublicKey: val })}
                onProtocolChange={(val) => patchDraft({ amneziaPremiumProtocol: val })}
                onCountriesChange={(next) => patchDraft({ amneziaPremiumCountries: next.slice(0, 3) })}
                onMetaUpdate={(meta) => patchDraft({ amneziaPremiumMeta: meta })}
              />
            )}

            {draft.method === 'warp' && (
              <div class="ty-stack" style={{ gap: '10px' }}>
                <div>
                  <button type="button" class="btn btn-primary" disabled={warpBusy} onClick={() => void handleGenerateWarp()}>
                    {warpBusy ? tr('Регистрация ключей WARP...', 'Registering WARP keys...') : tr('Сгенерировать ключи Cloudflare WARP в 1 клик', 'Auto-generate Cloudflare WARP keys in 1 click')}
                  </button>
                </div>
                <div class="ty-wizard__row-2">
                  <Field label={tr('Приватный ключ', 'Private key')}>
                    <input type="text" class="ty-input" data-wizard-warp-priv value={draft.warpPrivateKey} onInput={(e) => patchDraft({ warpPrivateKey: (e.currentTarget as HTMLInputElement).value })} />
                  </Field>
                  <Field label={tr('Публичный ключ узла', 'Peer public key')}>
                    <input type="text" class="ty-input" data-wizard-warp-pub value={draft.warpPeerPublicKey} onInput={(e) => patchDraft({ warpPeerPublicKey: (e.currentTarget as HTMLInputElement).value })} />
                  </Field>
                  <Field label={tr('Локальный IPv4', 'Local IPv4')}>
                    <input type="text" class="ty-input" data-wizard-warp-addr value={draft.warpLocalAddress} placeholder="172.16.0.2/32" onInput={(e) => patchDraft({ warpLocalAddress: (e.currentTarget as HTMLInputElement).value })} />
                  </Field>
                  <Field label="Endpoint (host:port)">
                    <input
                      type="text"
                      class="ty-input"
                      data-wizard-warp-endpoint
                      value={`${draft.warpServer}:${draft.warpServerPort}`}
                      onInput={(e) => {
                        const val = (e.currentTarget as HTMLInputElement).value.trim();
                        const m = val.match(/^\[?([^\]]+)\]?:(\d+)$/);
                        patchDraft(m ? { warpServer: m[1], warpServerPort: m[2] } : { warpServer: val });
                      }}
                    />
                  </Field>
                  <Field label="Reserved">
                    <input type="text" class="ty-input" data-wizard-warp-reserved value={draft.warpReserved} placeholder="12,34,56" onInput={(e) => patchDraft({ warpReserved: (e.currentTarget as HTMLInputElement).value })} />
                  </Field>
                  <Field label="IPv6">
                    <input type="text" class="ty-input" value={draft.warpIpv6} onInput={(e) => patchDraft({ warpIpv6: (e.currentTarget as HTMLInputElement).value })} />
                  </Field>
                  <Field label="MTU">
                    <input type="number" class="ty-input tabnum" value={String(draft.warpMtu || 1280)} onInput={(e) => patchDraft({ warpMtu: Number((e.currentTarget as HTMLInputElement).value) || 1280 })} />
                  </Field>
                  <Field label="AWG Fake Packets">
                    <input type="text" class="ty-input mono" placeholder="5-10" value={draft.warpFakePackets ?? ''} onInput={(e) => patchDraft({ warpFakePackets: (e.currentTarget as HTMLInputElement).value })} />
                  </Field>
                </div>
              </div>
            )}

            {warpAutoSlot}

            {draft.method === 'fptn' && (
              <div class="ty-stack" style={{ gap: '10px' }}>
                <Field label={tr('Токен доступа FPTN (fptn:// или fptnb://)', 'FPTN Access Token (fptn:// or fptnb://)')}>
                  <textarea class="ty-textarea" rows={3} data-wizard-fptn-token value={draft.fptnToken} placeholder="fptn://..." onInput={(e) => patchDraft({ fptnToken: (e.currentTarget as HTMLTextAreaElement).value })} />
                </Field>
                <div class="ty-wizard__pills">
                  <button type="button" class="btn btn-sm btn-primary" disabled={fptnBusy} onClick={() => void handleDecodeFptn()}>
                    {fptnBusy ? tr('Декодирование...', 'Decoding...') : tr('Проверить токен', 'Decode token')}
                  </button>
                </div>
                <div class="ty-wizard__row-2">
                  <Field label={tr('Метод маскировки трафика', 'Traffic Masking Method')}>
                    <select class="ty-select" data-wizard-fptn-mode value={draft.fptnBypassMethod} onChange={(e) => patchDraft({ fptnBypassMethod: (e.currentTarget as HTMLSelectElement).value })}>
                      {FPTN_BYPASS_MODES.map(([v, lbl]) => <option key={v} value={v}>{lbl}</option>)}
                    </select>
                  </Field>
                  <Field label="SNI">
                    <input type="text" class="ty-input" placeholder="www.google.com" value={draft.fptnSni} onInput={(e) => patchDraft({ fptnSni: (e.currentTarget as HTMLInputElement).value })} />
                  </Field>
                </div>
                <Field label={tr('Предпочитаемый сервер FPTN', 'Preferred FPTN Server')}>
                  <input
                    type="text"
                    class="ty-input"
                    data-wizard-fptn-server
                    value={draft.fptnPreferredServer}
                    placeholder={tr('Автовыбор узла из токена', 'Auto-select node')}
                    onInput={(e) => patchDraft({ fptnPreferredServer: (e.currentTarget as HTMLInputElement).value })}
                  />
                </Field>
                {fptnServers.length > 0 && (
                  <Field label={tr('Серверы из токена', 'Decoded servers')}>
                    <select class="ty-select" value={draft.fptnPreferredServer} onChange={(e) => patchDraft({ fptnPreferredServer: (e.currentTarget as HTMLSelectElement).value })}>
                      {fptnServers.map((s) => <option key={s.name} value={s.name}>{`${s.name} (${s.host}:${s.port})`}</option>)}
                    </select>
                  </Field>
                )}
              </div>
            )}

            {draft.method === 'desync' && (
              <div class="ty-stack" style={{ gap: '10px' }}>
                <div class="ty-wizard__row-2">
                  <Field label={tr('Пресет десинхронизации', 'Desync preset')}>
                    <Select value={draft.desyncPreset} options={getDesyncPresets()} onChange={(val) => patchDraft({ desyncPreset: val })} />
                  </Field>
                  <Field label={tr('Режим фрагментации', 'Fragmentation mode')}>
                    <Select value={draft.desyncMode} options={getDesyncModes()} onChange={(val) => patchDraft({ desyncMode: val })} />
                  </Field>
                  <Field label={tr('Fake SNI домен', 'Fake SNI Domain')}>
                    {(() => {
                      const isCuratedSni = DESYNC_FAKE_SNI_PRESETS.some(([v]) => v === draft.desyncFakeSni);
                      const sniSelVal = !isCuratedSni ? '__custom__' : draft.desyncFakeSni;
                      return (
                        <div class="ty-stack" style={{ gap: '6px' }}>
                          <select
                            class="ty-select"
                            data-wizard-fake-sni-select
                            value={sniSelVal}
                            onChange={(e) => {
                              const val = (e.currentTarget as HTMLSelectElement).value;
                              if (val !== '__custom__') patchDraft({ desyncFakeSni: val });
                            }}
                          >
                            {DESYNC_FAKE_SNI_PRESETS.map(([v, lbl]) => <option key={v} value={v}>{lbl}</option>)}
                            <option value="__custom__">{tr('Другое значение (вручную)', 'Custom value')}</option>
                          </select>
                          <input
                            type="text"
                            class="ty-input"
                            data-wizard-fake-sni-input
                            value={draft.desyncFakeSni}
                            placeholder="ya.ru, max.ru, padencap, rndsni..."
                            onInput={(e) => patchDraft({ desyncFakeSni: (e.currentTarget as HTMLInputElement).value })}
                          />
                        </div>
                      );
                    })()}
                  </Field>
                  {draft.desyncPreset === 'auto' && (
                    <Field label="TTL">
                      <input type="number" class="ty-input tabnum" value={String(draft.desyncTtl ?? '')} placeholder="auto" onInput={(e) => patchDraft({ desyncTtl: Number((e.currentTarget as HTMLInputElement).value) || undefined })} />
                    </Field>
                  )}
                  {draft.desyncPreset === 'custom' && (
                    <>
                      <Field label={tr('Метод заголовков', 'Header method')}>
                        <Select value={draft.desyncFooling} options={getDesyncFoolingOptions()} onChange={(val) => patchDraft({ desyncFooling: val })} />
                      </Field>
                      <Field label="TTL">
                        <input type="number" class="ty-input tabnum" value={String(draft.desyncTtl ?? '')} placeholder="auto" onInput={(e) => patchDraft({ desyncTtl: Number((e.currentTarget as HTMLInputElement).value) || undefined })} />
                      </Field>
                      <Field label={tr('Повторы (repeats)', 'Repeats')}>
                        <input type="number" class="ty-input tabnum" value={String(draft.desyncRepeats ?? '')} placeholder="1" onInput={(e) => patchDraft({ desyncRepeats: Number((e.currentTarget as HTMLInputElement).value) || undefined })} />
                      </Field>
                      <Field label={tr('Позиция разбиения (Split Pos)', 'Split Position')}>
                        {(() => {
                          const rawPos = (draft.desyncSplitPos ?? '').trim() || '1,midsld';
                          const isCurated = DESYNC_SPLIT_POS_VALUE_SET.has(rawPos);
                          const selectVal = customSplitPos || !isCurated ? '__custom__' : rawPos;
                          return (
                            <div class="ty-stack" style={{ gap: '6px' }}>
                              <Select
                                value={selectVal}
                                options={[
                                  ...DESYNC_SPLIT_POS_OPTIONS.map((o) => ({
                                    value: o.value,
                                    label: tr(o.ru, o.en),
                                  })),
                                  {
                                    value: '__custom__',
                                    label: tr('Другое значение (вручную)', 'Custom value'),
                                  },
                                ]}
                                onChange={(val) => {
                                  if (val === '__custom__') {
                                    setCustomSplitPos(true);
                                  } else {
                                    setCustomSplitPos(false);
                                    patchDraft({ desyncSplitPos: val });
                                  }
                                }}
                              />
                              {(customSplitPos || !isCurated) && (
                                <input
                                  type="text"
                                  class="ty-input mono"
                                  data-wizard-split-pos-input
                                  value={draft.desyncSplitPos ?? ''}
                                  placeholder="1,midsld"
                                  onInput={(e) =>
                                    patchDraft({ desyncSplitPos: (e.currentTarget as HTMLInputElement).value })
                                  }
                                />
                              )}
                            </div>
                          );
                        })()}
                      </Field>
                      <Field label="SeqOvl">
                        <input type="number" class="ty-input tabnum" value={String(draft.desyncSeqovl ?? '')} placeholder="0" onInput={(e) => patchDraft({ desyncSeqovl: Number((e.currentTarget as HTMLInputElement).value) || undefined })} />
                      </Field>
                    </>
                  )}
                </div>
                {draft.desyncPreset === 'custom' && (
                  <>
                    <Field label={tr('Дополнительная CLI-строка (desync_opts)', 'Extra CLI Strategy String (desync_opts)')}>
                      <input type="text" class="ty-input mono" data-wizard-desync-opts value={draft.desyncOpts ?? ''} placeholder="mode=fake_disorder split_pos=midsld" onInput={(e) => patchDraft({ desyncOpts: (e.currentTarget as HTMLInputElement).value })} />
                    </Field>
                    <Switch checked={Boolean(draft.desyncTlsrecFirst)} onChange={(next) => patchDraft({ desyncTlsrecFirst: next })} label={tr('TLS Record Split (tlsrec_first)', 'tlsrec_first')} />
                  </>
                )}
                <ClientHelloPreview sampleHost={draft.desyncFakeSni || 'www.google.com'} mode={draft.desyncMode} splitPos={draft.desyncSplitPos || '1,midsld'} seqovl={draft.desyncSeqovl ?? 0} tlsrecFirst={Boolean(draft.desyncTlsrecFirst)} />
                <div class="ty-wizard__bar">
                  <Switch checked={draft.desyncQuicFake} onChange={(next) => patchDraft({ desyncQuicFake: next })} label={tr('QUIC Initial (UDP 443)', 'QUIC Initial')} />
                  {fuzzerAction}
                </div>
              </div>
            )}

            {draft.method === 'custom_proto' && (
              <div class="ty-stack" style={{ gap: '10px' }}>
                <Field label={tr('Протокол или источник', 'Protocol or Source')}>
                  <select
                    class="ty-select"
                    value={draft.customProto}
                    onChange={(e) => {
                      const val = (e.currentTarget as HTMLSelectElement).value;
                      const found = CUSTOM_PROTO_LIST.find((p) => p.id === val);
                      patchDraft({ customProto: val, customPort: found?.defaultPort ?? draft.customPort });
                    }}
                  >
                    {CUSTOM_PROTO_LIST.map((item) => <option key={item.id} value={item.id}>{tr(item.labelRu, item.labelEn)}</option>)}
                  </select>
                </Field>
                <div class="ty-wizard__row-2">
                  {getProtoFields(draft.customProto).map(renderProtoField)}
                </div>
              </div>
            )}
          </div>

          <div class="tachyon-wizard__step2-preset-bar" data-wizard-step2-preset-bar>
            <div class="tachyon-wizard__step2-preset-head">
              <div class="tachyon-wizard__step2-preset-title">
                <IconZap size={14} />
                <span>{tr('Пресет маршрутизации — запуск в 1 клик:', 'Quick preset — 1-click launch:')}</span>
              </div>
            </div>
            <div class="tachyon-wizard__step2-preset-controls">
              <select
                class="ty-select"
                style={{ flex: '1 1 260px' }}
                value={draft.selectedQuickPresetId}
                onChange={(e) => {
                  const nextId = (e.currentTarget as HTMLSelectElement).value;
                  setDraft((prev) => applyQuickPresetToDraft(prev, nextId, existingSections));
                }}
              >
                {WIZARD_QUICK_PRESETS.filter((p) => p.requiresConnection).map((p) => (
                  <option key={p.id} value={p.id}>{`${tr(p.titleRu, p.titleEn)} — ${tr(p.badgeRu, p.badgeEn)}`}</option>
                ))}
              </select>
              <button
                type="button"
                class="btn btn-primary tachyon-wizard__quick-launch-btn"
                disabled={applyBusy}
                data-wizard-step2-quick-apply
                onClick={() => {
                  if (!validateStep2()) return;
                  const nextDraft = applyQuickPresetToDraft(draft, draft.selectedQuickPresetId, existingSections);
                  setDraft(nextDraft);
                  void applyWizardDraft(nextDraft);
                }}
              >
                <IconZap size={14} />
                <span>{tr('Применить пресет и запустить в 1 клик', 'Apply & Launch')}</span>
              </button>
            </div>
          </div>
        </div>
      )}

      {draft.step === 3 && (
        <div class="ty-wizard__body">
          <div class="ty-wizard__panel">
            <div class="ty-wizard__section-title">{tr('1. Куда направить это подключение?', '1. Where should this connection be used?')}</div>
            <div class="ty-wizard__pills">
              {existingSections.length > 0 && (
                <button type="button" class={`btn btn-sm${draft.targetMode === 'existing' ? ' btn-primary' : ''}`} onClick={() => patchDraft({ targetMode: 'existing' })}>
                  {tr('В существующую секцию', 'Attach to existing routing section')}
                </button>
              )}
              <button type="button" class={`btn btn-sm${draft.targetMode === 'new' ? ' btn-primary' : ''}`} onClick={() => patchDraft({ targetMode: 'new' })}>
                {tr('+ Создать новую секцию маршрутизации', '+ Create new routing section')}
              </button>
              <button type="button" class={`btn btn-sm${draft.targetMode === 'pool_only' ? ' btn-primary' : ''}`} onClick={() => patchDraft({ targetMode: 'pool_only' })}>
                {tr('Только в пул подключений (без секции)', 'Add to Connections Pool only')}
              </button>
            </div>

            {draft.targetMode === 'existing' && existingSections.length > 0 && (
              <div class="ty-stack" style={{ gap: '8px' }}>
                <Field label={tr('Выберите секцию', 'Select Section')}>
                  <Select value={draft.targetExistingSection} options={existingSections.map((s) => ({ value: s.id, label: `${s.label} (${s.id})` }))} onChange={(val) => patchDraft({ targetExistingSection: val })} />
                </Field>
                <Switch checked={draft.appendListsToExisting} onChange={(next) => patchDraft({ appendListsToExisting: next })} label={tr('Дополнить секцию списками .trs', 'Append .trs lists')} />
              </div>
            )}

            {draft.targetMode === 'new' && (
              <Field label={tr('Название новой секции', 'New Section Name')}>
                <input type="text" class="ty-input" data-wizard-section-name value={draft.newSectionName} placeholder="Main" onInput={(e) => patchDraft({ newSectionName: (e.currentTarget as HTMLInputElement).value })} />
              </Field>
            )}

            {draft.targetMode !== 'pool_only' && (draft.targetMode === 'new' || draft.appendListsToExisting) && (
              <div class="ty-stack" style={{ gap: '10px' }}>
                <div class="ty-wizard__field">
                  <span class="ty-wizard__label">{tr('Быстрые категории сервисов (.trs)', 'Quick service categories (.trs)')}</span>
                  <div class="ty-wizard__chip-grid" data-wizard-traffic-presets>
                    {TRAFFIC_PRESETS.map((tp) => {
                      const allSelected = tp.lists.every((k) => draft.selectedLists.includes(k));
                      const presetTitle = tp.lists
                        .map((k) => {
                          const h = getDomainListHint(k);
                          return h ? `${k}: ${h}` : k;
                        })
                        .join('\n');
                      return (
                        <button
                          key={tp.id}
                          type="button"
                          data-traffic-preset={tp.id}
                          title={presetTitle}
                          class={`btn btn-sm${allSelected ? ' btn-primary' : ''}`}
                          aria-pressed={allSelected}
                          onClick={() =>
                            setDraft((prev) => ({
                              ...prev,
                              selectedLists: tp.lists.every((k) => prev.selectedLists.includes(k))
                                ? prev.selectedLists.filter((k) => !tp.lists.includes(k))
                                : Array.from(new Set([...prev.selectedLists, ...tp.lists])),
                            }))
                          }
                        >
                          {tr(tp.labelRu, tp.labelEn)}
                        </button>
                      );
                    })}
                  </div>
                </div>
                <div class="ty-stack" style={{ gap: '8px' }}>
                  <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
                    <span class="ty-wizard__label" style={{ margin: 0 }}>
                      {tr('Точечный выбор списков из каталога (.trs)', 'Individual lists from .trs catalog')}
                    </span>
                    <button
                      type="button"
                      class="btn btn-sm"
                      data-wizard-toggle-catalog
                      onClick={() => setShowAllLists((v) => !v)}
                    >
                      {showAllLists
                        ? tr('▲ Скрыть полный каталог списков', '▲ Hide full catalog')
                        : tr(
                            `▼ Все списки по категориям (50+)${draft.selectedLists.length > 0 ? ` · выбрано: ${draft.selectedLists.length}` : ''}`,
                            `▼ Browse all lists by category (50+)${draft.selectedLists.length > 0 ? ` · selected: ${draft.selectedLists.length}` : ''}`,
                          )}
                    </button>
                  </div>
                  {showAllLists && (
                    <CommunityListPicker values={draft.selectedLists} onChange={(next) => patchDraft({ selectedLists: next })} />
                  )}
                </div>
                <Field label={tr('Дополнительные домены', 'Extra domains')}>
                  <textarea class="ty-textarea" rows={2} value={draft.customDomainsText} placeholder="example.com" onInput={(e) => patchDraft({ customDomainsText: (e.currentTarget as HTMLTextAreaElement).value })} />
                </Field>
              </div>
            )}

            {canMethodUseUrlTest(draft.method) && (
              <Switch checked={draft.enableAutoUrlTest} onChange={(next) => patchDraft({ enableAutoUrlTest: next })} label={tr('Автовыбор узла (URLTest)', 'Auto URLTest')} />
            )}

            {(draft.method === 'subscription' ||
              draft.method === 'proxy_links' ||
              draft.method === 'amnezia_config') && (
              <div class="ty-wizard__preview-box">
                <div class="ty-wizard__bar">
                  <span class="ty-wizard__section-title">{tr('Предпросмотр подключения', 'Connection preview')}</span>
                  <button type="button" class="btn btn-sm btn-primary" disabled={previewBusy} onClick={() => void handlePreview()}>
                    {previewBusy ? tr('Проверка...', 'Checking...') : tr('Предпросмотр', 'Preview')}
                  </button>
                </div>
                {previewError && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '6px 8px' }}>{previewError}</div>}
                {previewResult && (
                  <div class="ty-stack" style={{ gap: '6px', fontSize: '12px' }}>
                    <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap', alignItems: 'center' }}>
                      <span class={`badge ${previewResult.ok ? 'badge-ok' : 'badge-warn'}`}>{tr('Принято: {n}', 'Accepted: {n}').replace('{n}', String(previewResult.accepted))}</span>
                      <span class="badge badge-off">{tr('Пропущено: {n}', 'Skipped: {n}').replace('{n}', String(previewResult.skipped))}</span>
                      {previewResult.title && <strong>{previewResult.title}</strong>}
                    </div>
                    {previewResult.countries.length > 0 && <div class="ty-wizard__chip-grid">{previewResult.countries.map((c) => <span key={c.code} class="badge badge-proto">{c.code}: {c.count}</span>)}</div>}
                    {previewResult.protocols.length > 0 && <div class="ty-wizard__chip-grid">{previewResult.protocols.map((p) => <span key={p.proto} class="badge badge-proto">{p.proto}: {p.count}</span>)}</div>}
                  </div>
                )}
                {!previewResult && !previewError && (
                  <span class="ty-muted" style={{ fontSize: '12px' }}>{tr('Проверка подписки или ссылок.', 'Preview links.')}</span>
                )}
              </div>
            )}
          </div>
        </div>
      )}

      {draft.step === 4 && (
        <div class="ty-wizard__body">
          <div class="ty-wizard__panel">
            <div class="ty-wizard__section-title">{tr('1. Основной DNS роутера', '1. Router Primary DNS')}</div>
            <div class="tachyon-wizard__dns-presets-grid">
              {WIZARD_GLOBAL_DNS_PRESETS.map((preset) => {
                const isAuto = preset.id === 'autotune';
                let desc = tr(preset.descRu, preset.descEn);
                let badge = preset.badge;
                if (isAuto) {
                  if (dnsBenchBusy) {
                    desc = dnsBenchProgress?.server ? `${dnsBenchProgress.server} (${dnsBenchProgress.pct}%)` : tr('Замер скорости DNS...', 'Benchmarking DNS...');
                    badge = dnsBenchProgress ? `${dnsBenchProgress.pct}%` : '...';
                  } else if (dnsBenchError) {
                    desc = dnsBenchError;
                    badge = tr('Ошибка', 'Error');
                  } else if (dnsBenchResult) {
                    desc = `${dnsBenchResult.dnsType.toUpperCase()}: ${dnsBenchResult.servers.join(', ')}${dnsBenchResult.latencyMs > 0 ? ` (${dnsBenchResult.latencyMs} мс)` : ''}`;
                    badge = tr('Замерить', 'Re-test');
                  }
                }
                return (
                  <button
                    key={preset.id}
                    type="button"
                    data-wizard-dns={preset.id}
                    class={`ty-wizard__dns-card${draft.globalDnsPreset === preset.id ? ' is-active' : ''}`}
                    onClick={() => {
                      if (isAuto && !dnsBenchBusy) {
                        void handleRunDnsBenchmark();
                        return;
                      }
                      patchDraft({ globalDnsPreset: preset.id });
                    }}
                  >
                    <div class="ty-wizard__bar">
                      <strong style={{ fontSize: '12px' }}>{tr(preset.shortRu, preset.shortEn)}</strong>
                      <span class="badge badge-proto">{badge}</span>
                    </div>
                    <span class="ty-muted" style={{ fontSize: '11px' }}>{desc}</span>
                  </button>
                );
              })}
            </div>

            {dnsBenchResult && (
              <div class="tachyon-wizard__dns-rec-card">
                <div style={{ fontWeight: 600, fontSize: '12.5px' }}>{tr('Рекомендованная схема DNS по замеру', 'Recommended DNS configuration')}</div>
                <div class="tachyon-wizard__dns-rec-grid">
                  {([
                    [tr('Основной', 'Primary'), dnsBenchResult.servers[0] || dnsBenchResult.label, dnsBenchResult.latencyMs > 0 ? `${dnsBenchResult.latencyMs} ms` : dnsBenchResult.dnsType.toUpperCase(), true],
                    [tr('Резервный', 'Backup'), dnsBenchResult.servers[1] || '1.1.1.1', dnsBenchResult.dnsType.toUpperCase(), false],
                    ['Bootstrap', dnsBenchResult.bootstrap.join(', ') || '77.88.8.8', 'UDP/53', false],
                  ] as const).map(([lbl, val, sub, win]) => (
                    <div key={lbl} class={`tachyon-wizard__dns-srv-chip${win ? ' is-winner' : ''}`}>
                      <span class="ty-wizard__summary-k">{lbl}</span>
                      <strong class="mono" style={{ fontSize: '11.5px' }}>{val}</strong>
                      <span class="ty-muted tabnum" style={{ fontSize: '10.5px' }}>{sub}</span>
                    </div>
                  ))}
                </div>
              </div>
            )}

            {draft.globalDnsPreset === 'custom' && (
              <div class="ty-wizard__row-2">
                <Field label={tr('Протокол DNS', 'DNS Protocol')}>
                  <select class="ty-select" value={draft.customGlobalDnsType} onChange={(e) => patchDraft({ customGlobalDnsType: (e.currentTarget as HTMLSelectElement).value as 'udp' | 'doh' | 'dot' })}>
                    <option value="udp">UDP (53)</option>
                    <option value="doh">DoH (HTTPS)</option>
                    <option value="dot">DoT (TLS)</option>
                  </select>
                </Field>
                <Field label={tr('Адрес DNS-сервера', 'DNS Server Address')}>
                  <input type="text" class="ty-input" data-wizard-custom-dns placeholder="77.88.8.8, 1.1.1.1" value={draft.customGlobalDnsServer} onInput={(e) => patchDraft({ customGlobalDnsServer: (e.currentTarget as HTMLInputElement).value })} />
                </Field>
              </div>
            )}

            {draft.targetMode !== 'pool_only' && (
              <Switch checked={draft.enableDnsDetour} onChange={(next) => patchDraft({ enableDnsDetour: next })} label={tr('DNS через туннель (DNS Detour)', 'DNS Detour')} />
            )}

            <div class="tachyon-wizard__toggle-box">
              <div class="ty-wizard__section-title">{tr('IPv6, FakeIPv6 и защита от утечек', 'IPv6, FakeIPv6 & Leak Protection')}</div>
              <div class="tachyon-ipv6-status-box">
                <span class={`tachyon-ipv6-status-pill${wan6Val ? ' tachyon-ipv6-status-pill--ok' : ''}`} data-wizard-wan6-pill>
                  {wan6Val ? `WAN6: ${wan6Val}` : tr('WAN6: не обнаружен (только IPv4)', 'WAN6: not detected (IPv4 only)')}
                </span>
                <span class={`tachyon-ipv6-status-pill${fakeipOn ? ' tachyon-ipv6-status-pill--ok' : ''}`} data-wizard-fakeipv6-pill>
                  {fakeipOn ? `FakeIPv6: ${fakeipRange}` : tr('FakeIPv6: выкл', 'FakeIPv6: off')}
                </span>
              </div>
              <div class="ty-wizard__row-2">
                <Field label={tr('Режим работы IPv6', 'IPv6 Mode')}>
                  <select class="ty-select" value={draft.ipv6Mode} onChange={(e) => patchDraft({ ipv6Mode: (e.currentTarget as HTMLSelectElement).value as WizardDraft['ipv6Mode'] })}>
                    <option value="off">{tr('Только IPv4 (выкл)', 'IPv4 only (off)')}</option>
                    <option value="auto">{tr('Авто (по наличию WAN6)', 'Auto (detect WAN6)')}</option>
                    <option value="dual_stack">{tr('Dual-Stack (IPv4 + IPv6)', 'Dual-Stack (IPv4 + IPv6)')}</option>
                    <option value="tunnel_over_v4">{tr('Туннель IPv6 поверх IPv4', 'IPv6 tunnel over IPv4')}</option>
                  </select>
                </Field>
                <Field label={tr('Приоритет DNS (IPv4 / IPv6)', 'DNS IPv4 / IPv6 Priority')}>
                  {draft.ipv6Mode === 'off' ? (
                    <div class="tachyon-ipv6-status-pill" data-wizard-dns-ipv4-locked>
                      {tr('Только DNS IPv4 (A) — фиксировано в режиме «Только IPv4»', 'IPv4 DNS only (A) — locked in IPv4 Only mode')}
                    </div>
                  ) : (
                    <select class="ty-select" value={activeDnsStrategy} onChange={(e) => patchDraft({ wizardDnsStrategy: (e.currentTarget as HTMLSelectElement).value as WizardDraft['wizardDnsStrategy'] })}>
                      <option value="prefer_ipv4">{tr('Приоритет IPv4', 'Prefer IPv4')}</option>
                      <option value="prefer_ipv6">{tr('Приоритет IPv6', 'Prefer IPv6')}</option>
                      <option value="ipv4_only">{tr('Только DNS IPv4 (A)', 'IPv4 DNS only (A)')}</option>
                      <option value="ipv6_only">{tr('Только DNS IPv6 (AAAA)', 'IPv6 DNS only (AAAA)')}</option>
                    </select>
                  )}
                </Field>
              </div>
              <Switch checked={draft.wizardIpv6LeakGuard !== false} onChange={(next) => patchDraft({ wizardIpv6LeakGuard: next })} label={tr('Защита от утечек IPv6 (IPv6 Leak Guard)', 'IPv6 Leak Protection (IPv6 Leak Guard)')} />
              {draft.ipv6Mode !== 'off' && activeDnsStrategy === 'ipv6_only' && (
                <div class="tachyon-ipv6-warning-banner" role="status" data-wizard-ipv6-only-warn>
                  {tr('Только IPv6 (AAAA): сайты без AAAA недоступны.', 'IPv6-only: no A records.')}
                </div>
              )}
            </div>

            <div class="ty-wizard__section-title">
              {tr('2. Прямой маршрут игр и РФ', '2. Direct Games & RU')}
            </div>
            <Switch
              checked={draft.enableDirectBypass}
              onChange={(next) => patchDraft({ enableDirectBypass: next })}
              label={tr('Игры и РФ напрямую (Яндекс DNS)', 'Direct games & RU')}
            />
            {draft.enableDirectBypass && (
              <div class="tachyon-wizard__toggle-box">
                <Field label={tr('DNS для прямого маршрута', 'Direct DNS')}>
                  <select class="ty-select" value={draft.directBypassDnsPreset ?? 'yandex_udp'} onChange={(e) => patchDraft({ directBypassDnsPreset: (e.currentTarget as HTMLSelectElement).value as DirectDnsPresetId })}>
                    {DIRECT_BYPASS_DNS_PRESETS.map((p) => <option key={p.id} value={p.id}>{tr(p.labelRu, p.labelEn)}</option>)}
                  </select>
                </Field>
                {draft.directBypassDnsPreset === 'custom' && (
                  <Field label={tr('IP-адрес DNS провайдера', 'ISP DNS IP address')}>
                    <input type="text" class="ty-input mono" placeholder="77.88.8.8, 77.88.8.1" value={draft.directBypassCustomDns ?? ''} onInput={(e) => patchDraft({ directBypassCustomDns: (e.currentTarget as HTMLInputElement).value })} />
                  </Field>
                )}
                {(() => {
                  const step4Subsumed = new Map<string, string[]>();
                  for (const parent of draft.directBypassLists) {
                    for (const child of DIRECT_BYPASS_SUPERSETS[parent] ?? []) {
                      const arr = step4Subsumed.get(child) ?? [];
                      if (!arr.includes(parent)) arr.push(parent);
                      step4Subsumed.set(child, arr);
                    }
                  }
                  const activeHint = directHintKey ? getDomainListHint(directHintKey) : '';
                  const activeParents = directHintKey ? step4Subsumed.get(directHintKey) : undefined;
                  return (
                    <div class="ty-stack" style={{ gap: '6px' }}>
                      {directHintKey && (activeHint || activeParents?.length) && (
                        <div class="tachyon-ruleset-picker__hint-bar" data-wizard-direct-hint-bar>
                          <div class="tachyon-ruleset-picker__hint-head">
                            <span class="tachyon-ruleset-picker__hint-title">{directHintKey}</span>
                            {activeParents?.length ? (
                              <span class="tachyon-ruleset-picker__hint-badge is-subsumed">
                                {tr(`Входит в: ${activeParents.join(', ')}`, `Included in: ${activeParents.join(', ')}`)}
                              </span>
                            ) : null}
                          </div>
                          {activeHint && <div class="tachyon-ruleset-picker__hint-desc">{activeHint}</div>}
                        </div>
                      )}
                      <div class="ty-wizard__chip-grid" data-wizard-direct-presets>
                        {DIRECT_BYPASS_PRESETS.map((item) => {
                          const parents = step4Subsumed.get(item.key);
                          const isSubsumed = Boolean(parents && parents.length > 0);
                          const active = draft.directBypassLists.includes(item.key) && !isSubsumed;
                          const itemHint = getDomainListHint(item.key);
                          const tooltip = isSubsumed
                            ? tr(
                                `[Уже входит в: ${parents!.join(', ')}] ${itemHint}`,
                                `[Already covered by: ${parents!.join(', ')}] ${itemHint}`,
                              )
                            : itemHint || tr(item.labelRu, item.labelEn);
                          return (
                            <button
                              key={item.key}
                              type="button"
                              data-direct-preset={item.key}
                              disabled={isSubsumed}
                              aria-disabled={isSubsumed ? 'true' : 'false'}
                              title={tooltip}
                              class={`btn btn-sm${active ? ' btn-primary' : ''}${isSubsumed ? ' is-subsumed' : ''}`}
                              style={{ display: 'inline-flex', alignItems: 'center', gap: '5px' }}
                              onMouseEnter={() => setDirectHintKey(item.key)}
                              onMouseLeave={() => setDirectHintKey((cur) => (cur === item.key ? null : cur))}
                              onFocus={() => setDirectHintKey(item.key)}
                              onBlur={() => setDirectHintKey((cur) => (cur === item.key ? null : cur))}
                              onClick={() => {
                                if (isSubsumed) return;
                                setDraft((prev) => {
                                  const next = toggleListItem(prev.directBypassLists, item.key);
                                  const covered = new Set<string>();
                                  for (const p of next) {
                                    for (const ch of DIRECT_BYPASS_SUPERSETS[p] ?? []) covered.add(ch);
                                  }
                                  return {
                                    ...prev,
                                    directBypassLists: next.filter((k) => !covered.has(k)),
                                  };
                                });
                              }}
                            >
                              {isSubsumed && <span data-direct-subsumed={parents![0]}>⊂</span>}
                              <span>{tr(item.labelRu, item.labelEn)}</span>
                              <span
                                role="button"
                                tabIndex={0}
                                class="tachyon-ruleset-picker__chip-info"
                                title={tooltip}
                                onClick={(ev) => {
                                  ev.preventDefault();
                                  ev.stopPropagation();
                                  setDirectHintKey(item.key);
                                }}
                                onKeyDown={(ev) => {
                                  if (ev.key === 'Enter' || ev.key === ' ') {
                                    ev.preventDefault();
                                    ev.stopPropagation();
                                    setDirectHintKey(item.key);
                                  }
                                }}
                              >
                                i
                              </span>
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  );
                })()}
                {draft.directBypassLists.includes('ru_whitelist') && draft.directBypassLists.includes('ru_only_inside') && (
                  <div class="tachyon-ipv6-warning-banner" role="status" data-wizard-subsumption-warn>
                    {tr('ru_whitelist включает ru_only_inside.', 'ru_whitelist covers ru_only_inside.')}
                  </div>
                )}
                <div class="ty-wizard__row-2">
                  <Field label={tr('Свои домены/игры напрямую', 'Custom direct domains/games')}>
                    <input type="text" class="ty-input" data-wizard-direct-domains placeholder="lesta.ru, tanki.su, vkplay.ru" value={draft.directBypassCustomDomains ?? ''} onInput={(e) => patchDraft({ directBypassCustomDomains: (e.currentTarget as HTMLInputElement).value })} />
                  </Field>
                  <Field label={tr('IP устройств в LAN для полного прямого выхода', 'LAN Device IPs for direct bypass')}>
                    <input type="text" class="ty-input mono" data-wizard-direct-ips placeholder="192.168.1.50" value={draft.directBypassSourceIps ?? ''} onInput={(e) => patchDraft({ directBypassSourceIps: (e.currentTarget as HTMLInputElement).value })} />
                  </Field>
                </div>
              </div>
            )}

            <Switch
              checked={draft.enableAdBlockSection}
              onChange={(next) => patchDraft({ enableAdBlockSection: next })}
              label={tr('Антиреклама (HaGeZi PRO + WinSpy + Xiaomi)', 'AdBlock (HaGeZi PRO)')}
            />
          </div>

          <div class="ty-wizard__panel">
            <div class="ty-wizard__section-title">{tr('Сводка перед применением', 'Summary before apply')}</div>
            <div class="ty-wizard__summary-grid">
              {([
                [tr('Подключение', 'Connection'), resolveWizardSourceName(draft)],
                [tr('Тип', 'Type'), resolveWizardSourceType(draft)],
                [tr('Маршрутизация', 'Routing target'), draft.targetMode === 'pool_only' ? tr('Только в пул', 'Pool only') : draft.targetMode === 'existing' ? draft.targetExistingSection : draft.newSectionName || 'Main'],
                ['URLTest', draft.enableAutoUrlTest && canMethodUseUrlTest(draft.method) ? tr('Включён', 'Enabled') : tr('Отключён', 'Disabled')],
                ['DNS', tr(selectedDnsPreset.shortRu, selectedDnsPreset.shortEn)],
                [tr('Узлов', 'Nodes'), previewResult ? String(previewResult.accepted) : '—'],
              ] as const).map(([k, v]) => (
                <div key={k} class="ty-wizard__summary-item">
                  <span class="ty-wizard__summary-k">{k}</span>
                  <span class="ty-wizard__summary-v">{v}</span>
                </div>
              ))}
            </div>
            {draft.targetMode !== 'pool_only' && trsUrlsPreview.length > 0 && (
              <pre class="ty-wizard__code-list">{trsUrlsPreview.join('\n')}</pre>
            )}
          </div>
        </div>
      )}

      <div class="tachyon-wizard__footer">
        <button type="button" class="btn" disabled={applyBusy} onClick={() => closeModal(modalId)}>
          {tr('Отмена', 'Cancel')}
        </button>
        <div class="tachyon-wizard__footer-right">
          {draft.step > 1 && (
            <button type="button" class="btn" disabled={applyBusy} onClick={() => setStep((draft.step - 1) as WizardStep)}>
              {tr('← Назад', '← Back')}
            </button>
          )}
          {draft.step < 4 ? (
            <button
              type="button"
              class="btn btn-primary"
              onClick={() => {
                if (draft.step === 2 && !validateStep2()) return;
                setStep((draft.step + 1) as WizardStep);
              }}
            >
              {tr('Далее →', 'Next →')}
            </button>
          ) : (
            <>
              <button
                type="button"
                class="btn"
                disabled={applyBusy}
                data-wizard-save-only="true"
                onClick={() => {
                  if (!validateStep2()) {
                    setStep(2);
                    return;
                  }
                  void applyWizardDraft(draft, true);
                }}
              >
                <IconCheck size={14} />
                <span>{tr('Создать (в черновик)', 'Create (Draft)')}</span>
              </button>
              <button
                type="button"
                class="btn btn-primary"
                disabled={applyBusy}
                onClick={() => {
                  if (!validateStep2()) {
                    setStep(2);
                    return;
                  }
                  void applyWizardDraft(draft, false);
                }}
              >
                <IconZap size={14} />
                <span>{applyBusy ? tr('Применение...', 'Applying...') : tr('Создать и применить', 'Create & Apply')}</span>
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

export function openConnectionWizardModal(opts?: {
  initialDirection?: WizardDirection;
  onApplied?: () => void;
}): void {
  const modalId = 'connection-wizard';
  openModal({
    id: modalId,
    title: tr('Мастер подключения Tachyon', 'Tachyon Connection Wizard'),
    size: 'lg',
    content: (
      <ConnectionWizardContent
        modalId={modalId}
        initialDirection={opts?.initialDirection}
        onApplied={opts?.onApplied}
      />
    ),
  });
}

export default ConnectionWizardContent;
